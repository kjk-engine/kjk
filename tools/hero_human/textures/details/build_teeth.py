"""Paints the teeth, the gums and the tongue: `python build_teeth.py`.

One set of pictures serves every head. The layout is that of the head model, and v points up:
  - The left half holds the teeth and the gums.
  - The right half holds the tongue.

The results lie in `work_mpfb/hero/textures/shared`: `teeth_color.png`, `teeth_normal.png` (OpenGL) and `teeth_rough.png`.

The teeth and the gums are painted on the finished crowns of `crowns.py`, in millimetres. So the clear edge of a tooth is as wide on a small
tooth as on a large one, and the points of gum lie between the teeth that they belong to.
"""
from __future__ import annotations

import sys
from pathlib import Path

import cv2
import numpy as np
from PIL import Image
from scipy import ndimage
from scipy.spatial import cKDTree

sys.path.insert(0, str(Path(__file__).resolve().parents[2]))
import common as c  # noqa: E402
from crowns import _teeth, crowns  # noqa: E402

from detail_utils import SHARED_DIR, ensure_dirs, height_to_opengl_normal, save_gray8_png, save_rgb_png  # noqa: E402

W, H = 4096, 2048
smoothstep = c.smoothstep
rgb = lambda *a: np.array(a, np.float32)  # noqa: E731

# The colours of enamel: over the thick yellow dentine at the neck, in the middle, and at the biting edge, which has no dentine behind it. Light
# goes through that edge, so it is a little greyer and bluer. The very last 0.2 mm catch the light again.
# Natural teeth are far from white. White paint would also be as bright as the shine on it, and the teeth would look dry.
# In sharp photographs of 11 smiling people, the front teeth are only a little less yellow than the skin above the lip.
NECK, BODY, CLEAR, HALO = rgb(0.868, 0.772, 0.655), rgb(0.905, 0.840, 0.748), rgb(0.775, 0.770, 0.745), rgb(0.910, 0.853, 0.770)
# Each kind of tooth, counted from the middle, has its own shade: how much darker and how much yellower it is. The teeth further back get less
# light, which makes them darker and warmer already. So their own paint is a little lighter.
SHADES = ((0.0, 0.0), (0.0, -0.010), (-0.020, -0.030), (-0.015, -0.020), (0.0, 0.0))
# Healthy gum is coral pink where it is tied to the bone, and redder where it is loose.
GUM, LOOSE, POINT, PALATE = rgb(0.845, 0.560, 0.525), rgb(0.745, 0.385, 0.385), rgb(0.815, 0.480, 0.455), rgb(0.72, 0.38, 0.39)


def value_noise_3d(pts: np.ndarray, scale: float, seed: int) -> np.ndarray:
    """Fast smooth trilinear 3D value noise evaluated at (N, 3) points."""
    p = pts * scale
    i0 = np.floor(p).astype(np.int64)
    f = p - i0
    f = f * f * (3.0 - 2.0 * f)

    def h3(ix, iy, iz):
        n = (
            ix * 374761393
            + iy * 668265263
            + iz * 2147483647
            + seed * 1274126177
        )
        n = (n ^ (n >> 13)) * 1274126177
        n = n ^ (n >> 16)
        return (n & 0xFFFF).astype(np.float32) / 65535.0

    ix, iy, iz = i0[..., 0], i0[..., 1], i0[..., 2]
    fx, fy, fz = f[..., 0], f[..., 1], f[..., 2]
    c000 = h3(ix, iy, iz)
    c100 = h3(ix + 1, iy, iz)
    c010 = h3(ix, iy + 1, iz)
    c110 = h3(ix + 1, iy + 1, iz)
    c001 = h3(ix, iy, iz + 1)
    c101 = h3(ix + 1, iy, iz + 1)
    c011 = h3(ix, iy + 1, iz + 1)
    c111 = h3(ix + 1, iy + 1, iz + 1)

    c00 = c000 * (1.0 - fx) + c100 * fx
    c10 = c010 * (1.0 - fx) + c110 * fx
    c01 = c001 * (1.0 - fx) + c101 * fx
    c11 = c011 * (1.0 - fx) + c111 * fx
    c0 = c00 * (1.0 - fy) + c10 * fy
    c1 = c01 * (1.0 - fy) + c11 * fy
    return (c0 * (1.0 - fz) + c1 * fz).astype(np.float32)


def worley_bumps_3d(pts: np.ndarray, freq: float, seed: int) -> tuple[np.ndarray, np.ndarray]:
    """Fast 3D cellular bump field (F1 distance and cell ID hash) for tongue papillae."""
    p = pts * freq
    cell = np.floor(p).astype(np.int64)
    frac = p - cell

    best_d2 = np.full(p.shape[:-1], 1e9, dtype=np.float32)
    best_id = np.zeros(p.shape[:-1], dtype=np.float32)

    def hash3(ix, iy, iz, salt):
        n = ix * 374761393 + iy * 668265263 + iz * 2147483647 + (seed + salt) * 1597334677
        n = (n ^ (n >> 13)) * 1274126177
        n = n ^ (n >> 16)
        return (n & 0xFFFF).astype(np.float32) / 65535.0

    for dx in (-1, 0, 1):
        for dy in (-1, 0, 1):
            for dz in (-1, 0, 1):
                cx = cell[..., 0] + dx
                cy = cell[..., 1] + dy
                cz = cell[..., 2] + dz
                jx = dx + 0.15 + 0.70 * hash3(cx, cy, cz, 1) - frac[..., 0]
                jy = dy + 0.15 + 0.70 * hash3(cx, cy, cz, 2) - frac[..., 1]
                jz = dz + 0.15 + 0.70 * hash3(cx, cy, cz, 3) - frac[..., 2]
                d2 = jx * jx + jy * jy + jz * jz
                better = d2 < best_d2
                best_d2 = np.where(better, d2, best_d2)
                cid = hash3(cx, cy, cz, 4)
                best_id = np.where(better, cid, best_id)

    return np.sqrt(best_d2), best_id


class Mouth:
    """The place of each texel on the teeth, the gums and the tongue, in millimetres."""

    def __init__(self) -> None:
        g, k = c.gnm(), crowns()
        v = k.points(g.template) * 1000
        n = c.smooth_normals(v, k.f)
        tooth_of = np.full(len(g.template), -1)
        self.kind, self.upper, names = [], [], 0
        for up, row in _teeth(g):
            for i, ids in enumerate(row):
                tooth_of[ids] = names
                half = len(row) // 2
                self.kind.append(half - 1 - i if i < half else i - half)
                self.upper.append(up)
                names += 1
        self.kind, self.upper = np.array(self.kind), np.array(self.upper)
        f, part = k.f, k.part
        # A triangle of a tooth belongs to the tooth that most of its corners have.
        own = tooth_of[k.source][f]
        own = np.where(part == 1, own.max(1), -1)
        ring = np.intersect1d(f[part == 1], f[part == 0])
        inside = v[f[part == 1]].reshape(-1, 3)
        back = np.array([0.0, inside[:, 1].mean(), inside[:, 2].min() - 15.0])
        out = (v - back) * [1, 0, 1]
        out /= np.maximum(np.linalg.norm(out, axis=1, keepdims=True), 1e-9)
        # Along the row of teeth, to the side where x grows.
        self.along, self.middle, self.bite, self.tall = (np.zeros((names, 3)), np.zeros((names, 3)), np.zeros(names), np.zeros(names))
        across, high, side = np.zeros((len(f), 3)), np.zeros((len(f), 3)), np.full((len(f), 3), 9.0)
        for t in range(names):
            of = own == t
            p = v[np.unique(f[of])]
            o = (out[np.unique(f[of])]).mean(0)
            along = np.array([o[2], 0, -o[0]]) / np.hypot(o[0], o[2])
            down = -1.0 if self.upper[t] else 1.0
            level = p[:, 1] * down
            self.along[t], self.middle[t], self.bite[t], self.tall[t] = along, p.mean(0), level.max(), np.ptp(level)
            a, h = (p - p.mean(0)) @ along, level.max() - level
            steps = np.linspace(0, h.max(), 24)
            wide = np.array([[(a[np.abs(h - s) < 0.09 * h.max()] * q).max(initial=0.4) for s in steps] for q in (-1, 1)])
            q = v[f[of]]
            a, h = (q - p.mean(0)) @ along, level.max() - q[..., 1] * down
            half = np.where(a < 0, np.interp(h, steps, wide[0]), np.interp(h, steps, wide[1]))
            across[of], high[of], side[of] = a / half, h, half - np.abs(a)
        facing = (n * out).sum(1)[f]
        self.image = np.full((H, W), -1, np.int32)
        xy = k.uv * [W, -H] + [-0.5, H - 0.5]
        for i, poly in enumerate(np.ascontiguousarray(np.rint(xy * 16), np.int32)):
            cv2.fillConvexPoly(self.image, poly, i, shift=4)
        self.at = np.nonzero(self.image.ravel() >= 0)[0]
        t = self.image.ravel()[self.at]
        inv = np.linalg.inv(xy[:, 1:] - xy[:, :1])
        pixel = np.stack([self.at % W, self.at // W], 1) - xy[t, 0]
        s = np.clip((pixel[:, None] @ inv[t])[:, 0], -0.05, 1.05)
        spread = lambda a: a[t, 0] + s[:, :1].reshape(-1, *[1] * (a.ndim - 2)) * (a[t, 1] - a[t, 0]) + s[:, 1:].reshape(-1, *[1] * (a.ndim - 2)) * (a[t, 2] - a[t, 0])  # noqa: E731
        self.p, self.n = spread(v[f]).astype(np.float32), spread(n[f]).astype(np.float32)
        self.part, self.own = part[t], own[t]
        self.across, self.high, self.side, self.facing = spread(across), spread(high), spread(side), spread(facing)
        self.from_gum = cKDTree(self._dense(v, f, part)).query(self.p, workers=-1)[0]
        # How many millimetres one texel is, along the picture's two directions.
        d = inv @ (v[f][:, 1:] - v[f][:, :1])
        self.texel = np.linalg.norm(d, axis=2)[t]
        self.ring = v[ring]

    @staticmethod
    def _dense(v, f, part) -> np.ndarray:
        """Points close together along the line where the gums meet the teeth."""
        e = np.sort(np.concatenate([f[:, [0, 1]], f[:, [1, 2]], f[:, [2, 0]]]), 1)
        kind = np.tile(part, 3)
        of = lambda x: {tuple(a) for a in e[kind == x]}  # noqa: E731
        line = np.array(sorted(of(0) & of(1)))
        s = np.linspace(0, 1, 9)[:, None, None]
        return (v[line[:, 0]] * (1 - s) + v[line[:, 1]] * s).reshape(-1, 3)

    def slopes(self, height: np.ndarray, blur: float = 0.6) -> np.ndarray:
        """The OpenGL normal of each texel from the relief in millimetres."""
        full, some = np.zeros(H * W, np.float32), np.zeros(H * W, np.float32)
        full[self.at], some[self.at] = height, 1
        _, near = ndimage.distance_transform_edt(some.reshape(H, W) < 0.5, return_indices=True)
        full = cv2.GaussianBlur(full.reshape(H, W)[near[0], near[1]], (0, 0), blur)
        dy, dx = np.gradient(full)
        nx, ny = -dx.ravel()[self.at] / self.texel[:, 0], dy.ravel()[self.at] / self.texel[:, 1]
        a = np.stack([nx, ny, np.ones_like(nx)], 1)
        steep = np.maximum(np.hypot(nx, ny) / 0.7, 1)
        a[:, :2] /= steep[:, None]
        return 0.5 + 0.5 * a / np.linalg.norm(a, axis=1, keepdims=True)


def paint_teeth(m: Mouth, t: np.ndarray) -> tuple[np.ndarray, np.ndarray, np.ndarray]:
    """The colour, the roughness and the relief in mm of the texels `t`, which lie on teeth."""
    p, own, across, high, side = m.p[t], m.own[t], m.across[t], m.high[t], m.side[t]
    kind, up, gum = m.kind[own], m.upper[own], m.from_gum[t]
    noise = lambda size, seed, squash=(1, 1, 1): value_noise_3d(p * np.float32(squash), 1 / size, seed) * 2 - 1  # noqa: E731
    # Each tooth gets its own noise, so no pattern runs on from one tooth to the next.
    p = p + np.random.default_rng(5).uniform(0, 90, (len(m.kind), 3)).astype(np.float32)[own]
    front = smoothstep(0.1, 0.5, m.facing[t])
    cuts = np.where(kind < 3, 1.0, 0.0)
    patch, fine = noise(2.4, 11), noise(0.8, 12)
    threads = noise(0.30, 13, (1, 0.09, 1))

    # From the neck to the body, and to the clear edge. The dentine ends in three soft fingers behind the edge of a front tooth.
    body = smoothstep(0.2, 0.42 * m.tall[own], gum + 0.5 * patch)
    fingers = 0.32 * np.cos(2 * np.pi * 1.45 * across + 0.6 * patch) + 0.22 * patch + 0.10 * threads
    reach = np.where(up, 1.7, 1.25)
    clear = (1 - smoothstep(0.25 * reach, 1.35 * reach, high + 0.5 * fingers)) * cuts
    # The sides of a tooth are thin enamel too.
    clear = np.maximum(clear, 0.40 * (1 - smoothstep(0.1, 0.9, side)) * smoothstep(0.8, 2.5, gum) * cuts)
    halo = np.exp(-(((high - 0.10 - 0.05 * fine) / 0.13) ** 2)) * cuts * front
    colour = NECK + (BODY - NECK) * body[:, None]
    colour = colour + (CLEAR - colour) * (0.85 * clear)[:, None]
    colour = colour + (HALO - colour) * (0.45 * halo)[:, None]
    shade = np.array(SHADES + (SHADES[-1],) * 6)[kind]
    # No two teeth of a person have quite the same colour.
    each = np.random.default_rng(8).uniform(-1, 1, (len(m.kind), 2)).astype(np.float32)[own]
    colour = colour * (1 - shade[:, 0] + 0.020 * each[:, 0])[:, None] * (1 - (shade[:, 1:] + 0.022 * each[:, 1:]) * rgb(0.0, 0.35, 1.0))
    # Enamel is never even: faint white clouds, and threads from the neck to the edge.
    clouds = smoothstep(0.35, 0.9, noise(1.7, 14) + 0.4 * fine) * front
    colour = colour * (1 + 0.026 * patch + 0.020 * threads)[:, None] + rgb(0.028, 0.034, 0.044) * clouds[:, None]
    # Light goes through enamel from the sides, so the line between two teeth is only a little darker and warmer than they are.
    seam = 0.05 * (1 - smoothstep(0.0, 0.45, side)) * front + 0.16 * (1 - smoothstep(0.0, 0.35, gum))
    grooves = np.where(kind >= 3, smoothstep(0.45, 0.85, np.abs(m.n[t][:, 1])), 0) * np.clip((1 - np.abs(noise(2.1, 9)) - 0.74) / 0.26, 0, 1) ** 2
    dark = np.clip(seam + 0.32 * grooves, 0, 0.4)[:, None]
    colour = colour * (1 - dark) + rgb(0.68, 0.53, 0.44) * dark

    # A front tooth has two shallow furrows from the neck to the edge, and a canine has a ridge between them. Fine waves run across the neck.
    lobes = np.exp(-(((np.abs(across) - 0.36) / 0.17) ** 2)) * smoothstep(0.8, 3.0, gum) * smoothstep(0.4, 2.2, high)
    ridge = np.where(kind == 2, np.exp(-((across / 0.30) ** 2)), 0.25 * np.exp(-((across / 0.22) ** 2)))
    waves = np.sin(2 * np.pi * (p[:, 1] + 0.25 * patch) / 0.42) * (1 - smoothstep(2.0, 6.0, gum))
    relief = front * cuts * (-0.050 * lobes + 0.045 * ridge * smoothstep(0.5, 2.5, high) + 0.0006 * waves)
    relief += front * (0.034 * patch + 0.0085 * fine + 0.0012 * threads) - 0.06 * grooves
    rough = 0.15 + 0.03 * fine + 0.10 * (1 - smoothstep(0.0, 0.3, gum)) + 0.08 * grooves
    return colour, rough, relief


def paint_gums(m: Mouth, t: np.ndarray) -> tuple[np.ndarray, np.ndarray, np.ndarray]:
    """The same for the gums."""
    p, gum, up = m.p[t], m.from_gum[t], m.p[t][:, 1] > m.p[m.part == 1][:, 1].mean()
    noise = lambda size, seed, squash=(1, 1, 1): value_noise_3d(p * np.float32(squash), 1 / size, seed) * 2 - 1  # noqa: E731
    front = smoothstep(0.0, 0.4, m.facing[t])
    # The two teeth that are nearest to a place, seen from above, say whether it lies over a root or between two.
    over = np.zeros(len(p), np.float32)
    for of in (True, False):
        some = up == of
        middle = m.middle[m.upper == of]
        d = cKDTree(middle[:, [0, 2]]).query(p[some][:, [0, 2]], 2)[0]
        over[some] = d[:, 0] / np.maximum(d.sum(1), 1e-6)
    between = smoothstep(0.30, 0.48, over)
    patch, fine = noise(3.0, 21), noise(0.9, 22)
    # The line between tied and loose gum rises over the roots.
    loose = smoothstep(3.6, 6.2, gum + 0.9 * patch + 0.8 * between)
    palate = (1 - front) * smoothstep(2.0, 5.5, gum)
    colour = GUM + (LOOSE - GUM) * loose[:, None]
    colour = colour + (PALATE - colour) * (0.6 * palate)[:, None]
    point = between * (1 - smoothstep(0.6, 2.6, gum))
    colour = colour + (POINT - colour) * (0.55 * point)[:, None]
    # The skin over a root is stretched and paler. The last half millimetre beside a tooth is thin and red.
    colour = colour * (1 + 0.035 * (1 - between) * (1 - loose) * smoothstep(0.8, 2.0, gum))[:, None]
    edge = (1 - smoothstep(0.0, 0.55, gum))[:, None]
    colour = colour * (1 - edge * rgb(0.05, 0.15, 0.13))
    colour = colour * (1 + (0.045 * patch + 0.02 * fine)[:, None] * rgb(0.5, 1.0, 1.0))
    ways = p + 0.9 * np.stack([noise(3.4, 31), noise(3.4, 32), noise(3.4, 33)], 1).astype(np.float32)
    vein = np.clip((1 - np.abs(value_noise_3d(ways, 1 / 3.2, 34) * 2 - 1) - 0.86) / 0.14, 0, 1) ** 1.5 * smoothstep(3.5, 7.0, gum)
    colour = colour * (1 - 0.28 * vein[:, None] * rgb(0.45, 1.0, 0.8))
    far = np.clip((m.p[m.part == 1][:, 2].max() - p[:, 2]) / 45.0, 0, 1)
    colour = colour * (1 - 0.18 * far)[:, None]

    # The gum ends in a round roll beside a tooth. Tied gum has small dents like the peel of an orange.
    dents = np.clip(1.0 - worley_bumps_3d(p, 1 / 0.62, 41)[0] * 1.7, 0, 1) ** 1.5 * smoothstep(0.9, 1.7, gum) * (1 - loose) * front
    roll = np.exp(-(((gum - 0.45) / 0.42) ** 2))
    folds = np.sin(2 * np.pi * (p[:, 2] + 0.8 * patch) / 3.0) * palate * up
    relief = 0.11 * roll + 0.16 * (1 - between) * smoothstep(0.8, 3.0, gum) - 0.030 * dents + 0.035 * patch + 0.006 * fine + 0.02 * vein + 0.12 * folds
    rough = 0.20 + 0.03 * fine + 0.05 * dents
    return colour, rough, relief


def paint_tongue(m: Mouth, t: np.ndarray) -> tuple[np.ndarray, np.ndarray, np.ndarray]:
    """The colour, the roughness and the height from 0 to 1 of the tongue: small bumps, and a line along the middle."""
    o_pts, o_nrm = m.p[t] / 1000, m.n[t]
    # Tongue local normalized coordinates from 3D mesh extents
    o_x = o_pts[:, 0] * 1000.0  # mm, 0 is exact centre line!
    o_z = o_pts[:, 2] * 1000.0
    o_z_min, o_z_max = float(o_z.min()), float(o_z.max())
    z_norm = np.clip((o_z - o_z_min) / max(o_z_max - o_z_min, 1.0), 0.0, 1.0)  # 0=back, 1=tip
    x_abs = np.abs(o_x)
    x_max = float(np.percentile(x_abs, 98)) + 1e-4
    x_norm = np.clip(x_abs / x_max, 0.0, 1.0)

    # Top dorsum vs underside (ventral) from 3D normal Y
    is_top = smoothstep(-0.15, 0.35, o_nrm[:, 1])

    # Median sulcus (anatomical centre line down the middle of the tongue dorsum)
    sulcus_z = smoothstep(0.08, 0.25, z_norm) * (1.0 - smoothstep(0.84, 0.96, z_norm))
    sulcus = np.exp(-((x_abs / 1.45) ** 2)) * is_top * sulcus_z

    # Multi-scale 3D papillae bumps (zero UV stretching!)
    # 1) Fine dense filiform papillae (~0.65 mm cells) across dorsum
    f1_fine, id_fine = worley_bumps_3d(o_pts, freq=1450.0, seed=5001)
    bump_fine = np.clip(1.0 - f1_fine * 1.45, 0.0, 1.0) ** 1.35

    # 2) Slightly larger scattered rounded fungiform papillae (~1.5 mm cells, rosier dots near tip/edges)
    f1_med, id_med = worley_bumps_3d(o_pts, freq=620.0, seed=5002)
    fungiform_keep = (id_med > 0.62).astype(np.float32)
    bump_fungi = (np.clip(1.0 - f1_med * 1.65, 0.0, 1.0) ** 1.5) * fungiform_keep

    # 3) Slightly larger circumvallate papillae near the very back of the tongue
    f1_back, _ = worley_bumps_3d(o_pts, freq=320.0, seed=5003)
    bump_back = (np.clip(1.0 - f1_back * 1.55, 0.0, 1.0) ** 1.4) * (1.0 - smoothstep(0.10, 0.28, z_norm))

    o_mottle = value_noise_3d(o_pts, 110.0, seed=5004)
    # Subtle transverse micro-creases radiating slightly from the centre line
    o_crease = value_noise_3d(np.stack([o_pts[:, 0] * 160.0, o_pts[:, 1] * 220.0, o_pts[:, 2] * 520.0], axis=-1), 1.0, seed=5005)

    # Healthy moist pink-red tongue color palette
    col_tip_side = np.array([0.74, 0.34, 0.36], dtype=np.float32)    # healthy rose pink-red
    col_mid_base = np.array([0.67, 0.30, 0.33], dtype=np.float32)    # deeper moist pink-red
    col_coating = np.array([0.80, 0.56, 0.54], dtype=np.float32)     # subtle pale keratin tips on mid-dorsum
    col_sulcus = np.array([0.48, 0.16, 0.20], dtype=np.float32)      # deeper crimson centre line
    col_fungi = np.array([0.80, 0.33, 0.36], dtype=np.float32)       # slightly brighter rosy fungiform bumps
    col_under = np.array([0.62, 0.28, 0.34], dtype=np.float32)       # smoother slightly purplish underside

    # Tip and lateral edges are cleaner pink-red; central dorsum has delicate pale papillae crests
    edge_tip = np.clip(smoothstep(0.68, 0.96, z_norm) + 0.65 * smoothstep(0.55, 0.92, x_norm), 0.0, 1.0)
    t_col = col_mid_base[None, :] * (1.0 - edge_tip[:, None]) + col_tip_side[None, :] * edge_tip[:, None]
    t_col *= (0.92 + 0.16 * o_mottle[:, None])

    # Delicate pale pinkish-white tips on filiform papillae across mid-dorsum (adds real macro realism!)
    coat_zone = is_top * (1.0 - 0.78 * edge_tip) * smoothstep(0.08, 0.35, z_norm) * (1.0 - 0.85 * sulcus)
    coat_w = np.clip(bump_fine * (0.32 + 0.28 * o_mottle) * coat_zone, 0.0, 0.52)
    t_col = t_col * (1.0 - coat_w[:, None]) + col_coating[None, :] * coat_w[:, None]

    # Rosy fungiform bumps pop subtly against the dorsum
    fungi_w = np.clip(bump_fungi * is_top * 0.52, 0.0, 0.55)
    t_col = t_col * (1.0 - fungi_w[:, None]) + col_fungi[None, :] * fungi_w[:, None]

    # Darken slightly in the tiny valleys between papillae
    valley = (1.0 - bump_fine) * is_top * 0.16
    t_col *= (1.0 - valley[:, None])

    # Blend median sulcus (centre line)
    t_col = t_col * (1.0 - 0.62 * sulcus[:, None]) + col_sulcus[None, :] * (0.62 * sulcus[:, None])

    # Underside of tongue (smoother, slightly deeper vascular pink)
    t_col = t_col * is_top[:, None] + col_under[None, :] * (1.0 - is_top[:, None])

    # Gentle back-of-tongue shadow
    t_col *= (0.72 + 0.28 * smoothstep(0.0, 0.42, z_norm))[:, None]


    # Tongue roughness: wet saliva sheen on papillae crests (~0.24-0.32), rougher in micro-valleys (~0.42)
    rough = np.clip(
        0.38 - 0.13 * bump_fine * is_top - 0.08 * bump_fungi * is_top - 0.10 * (1.0 - is_top) + 0.06 * sulcus,
        0.18, 0.48,
    )

    # Tongue height: crisp papillae bumps + indented median sulcus + subtle transverse micro-creases
    height = np.clip(
        0.48
        + (0.24 * bump_fine + 0.16 * bump_fungi + 0.16 * bump_back) * is_top
        + 0.05 * (o_crease - 0.5) * is_top
        - 0.30 * sulcus,
        0.05, 0.98,
    )
    return t_col, rough, height


def main() -> None:
    ensure_dirs()
    m = Mouth()
    colour, rough, normal = np.zeros((len(m.at), 3), np.float32), np.zeros(len(m.at), np.float32), np.zeros((len(m.at), 3), np.float32)
    relief = np.zeros(len(m.at), np.float32)
    for part, paint in ((1, paint_teeth), (0, paint_gums)):
        t = np.nonzero(m.part == part)[0]
        colour[t], rough[t], relief[t] = paint(m, t)
    normal[:] = m.slopes(relief)
    t = np.nonzero(m.part == 2)[0]
    colour[t], rough[t], high = paint_tongue(m, t)
    some = np.zeros((H, W), np.float32)
    some.ravel()[m.at[t]] = high
    normal[t] = height_to_opengl_normal(cv2.GaussianBlur(some, (0, 0), 1.0), strength=7.0).reshape(-1, 3)[m.at[t]]
    # The colour of the nearest texel fills the empty places, so no dark line shows where a small copy of the picture mixes texels.
    full = np.zeros((H, W), bool)
    full.ravel()[m.at] = True
    _, near = ndimage.distance_transform_edt(~full, return_indices=True)

    def picture(a: np.ndarray) -> np.ndarray:
        out = np.zeros((H * W,) + a.shape[1:], np.float32)
        out[m.at] = a
        return out.reshape((H, W) + a.shape[1:])[near[0], near[1]]

    save_rgb_png(SHARED_DIR / "teeth_color.png", np.clip(picture(colour), 0, 1))
    save_rgb_png(SHARED_DIR / "teeth_normal.png", picture(normal))
    (SHARED_DIR / "teeth_rough.png").unlink(missing_ok=True)
    save_gray8_png(SHARED_DIR / "teeth_rough.png", np.clip(picture(rough), 0.05, 1))
    print("wrote the teeth, the gums and the tongue", Image.open(SHARED_DIR / "teeth_color.png").size)


if __name__ == "__main__":
    main()
