"""Builds the parts of a head from its joined shape: skin, eyeballs, wet line, teeth, lashes and brows.

Every part is a list of points with texture places, triangles and bone weights. Each point also remembers how it
depends on the head's own points, so that a slider or a new character moves all parts together.
"""
from __future__ import annotations

from dataclasses import dataclass

import numpy as np

import common as c
import expressions as ex
import face_measures as ms
from finer import Finer, below_mouth

IRIS_RADIUS = 0.0059
EYE_TEXTURE_IRIS = 0.514  # the iris edge in the eye texture, as an angle in radians
WET_ROOM = 0.15  # the share of each half of the wet line's picture that stays free at its top and at its bottom


@dataclass
class Part:
    name: str
    texture: str
    v: np.ndarray
    uv: np.ndarray
    f: np.ndarray
    source: np.ndarray  # the head point that gives the bone weights, for every point
    n: np.ndarray | None = None
    shadow: bool = True
    clear: bool = False


def c_unit(a: np.ndarray) -> np.ndarray:
    return a / np.maximum(np.linalg.norm(a, axis=1, keepdims=True), 1e-9)


def split_corners(ids: np.ndarray, uv: np.ndarray):
    """Points of `ids` (faces, corners) that differ in texture place become separate points."""
    key = np.round(np.c_[ids.reshape(-1), uv.reshape(-1, 2) * 1e5]).astype(np.int64)
    _, first, inv = np.unique(key, axis=0, return_index=True, return_inverse=True)
    return ids.reshape(-1)[first], uv.reshape(-1, 2)[first], inv.reshape(ids.shape)


def triangles(quads: np.ndarray, uvs: np.ndarray, v: np.ndarray):
    """Cuts every quad along the diagonal that bends less."""
    p = v[quads]

    def bend(a, b, c_, d):
        n1, n2 = np.cross(b - a, c_ - a), np.cross(c_ - a, d - a)
        return (n1 * n2).sum(-1) / np.maximum(np.linalg.norm(n1, axis=-1) * np.linalg.norm(n2, axis=-1), 1e-20)

    first = bend(p[:, 0], p[:, 1], p[:, 2], p[:, 3])
    second = bend(p[:, 1], p[:, 2], p[:, 3], p[:, 0])
    use = second > first + 1e-3
    a = np.where(use[:, None, None], np.array([[1, 2, 3], [1, 3, 0]])[None], np.array([[0, 1, 2], [0, 2, 3]])[None])
    k = np.arange(len(quads))[:, None, None]
    return quads[k, a].reshape(-1, 3), uvs[k, a].reshape(-1, 3, 2)


def teeth_quads() -> tuple[np.ndarray, np.ndarray]:
    """Marks the quads of the teeth, the gums and the tongue, and gives the places of their corners in the picture of the teeth.

    The teeth and the gums use the left half of the picture, and the tongue uses the right half.
    """
    g = c.gnm()
    m = g.group("teeth") | g.group("gums") | g.group("tongue")
    keep = np.all(m[g.quads], axis=1)
    uv = g.quad_uvs[keep].copy()
    uv -= np.floor(uv.mean(1))[:, None]
    uv[..., 0] = uv[..., 0] * 0.5 + np.where(np.all(g.group("tongue")[g.quads[keep]], axis=1), 0.5, 0.0)[:, None]
    return keep, uv


def front_hit(v: np.ndarray, f: np.ndarray, xy: np.ndarray):
    """The first triangle that a line from the front meets at every `xy`, and the place inside it. The last result marks hits."""
    a, b, d = (v[f[:, k]] for k in range(3))
    area = (b[:, 0] - a[:, 0]) * (d[:, 1] - a[:, 1]) - (b[:, 1] - a[:, 1]) * (d[:, 0] - a[:, 0])
    tri, bary, met = np.empty(len(xy), int), np.empty((len(xy), 3)), np.empty(len(xy), bool)
    for k in range(0, len(xy), 512):
        q = xy[k : k + 512, None]
        w1 = ((q[..., 0] - a[:, 0]) * (d[:, 1] - a[:, 1]) - (q[..., 1] - a[:, 1]) * (d[:, 0] - a[:, 0])) / area
        w2 = ((b[:, 0] - a[:, 0]) * (q[..., 1] - a[:, 1]) - (b[:, 1] - a[:, 1]) * (q[..., 0] - a[:, 0])) / area
        w = np.stack([1 - w1 - w2, w1, w2], -1)
        low = w.min(-1)
        z = (w * np.stack([a[:, 2], b[:, 2], d[:, 2]], -1)).sum(-1)
        hit = np.where(low > -1e-6, z, -np.inf)
        best = hit.argmax(1)
        met[k : k + 512] = np.isfinite(hit.max(1))
        tri[k : k + 512] = best
        bary[k : k + 512] = np.clip(w[np.arange(len(best)), best], 0, 1)
    return tri, bary, met


class HeadParts:
    """The parts' topology, found once per gender on the base face. `build` then makes them for any shape."""

    def __init__(self, join, base: np.ndarray) -> None:
        g = c.gnm()
        self.join = join
        # The skin without the deep part of the eye sockets, which nobody can see.
        deep = self._deep_sockets()
        keep = ~np.any(deep[join.quads], axis=1)
        n = len(g.template)
        # The strip down to the body. Ring points are numbered after the head's own points.
        idx = np.concatenate([join.cut, n + np.arange(len(join.loop))])
        ids, strip_uv = idx[join.strip], join.strip_uv
        tri, uv = triangles(join.quads[keep], join.uvs[keep], base)
        # The mesh of the head model itself. Hair and beards are fitted to it.
        self.skin_ids, self.skin_uv, self.skin_f = split_corners(np.concatenate([tri, ids]), np.concatenate([uv, strip_uv]))
        # The packed skin has more points on the chin and the jaw. They are numbered after the ring.
        self.low_skin = below_mouth(base)
        self.finer = Finer(join.quads, base, self.low_skin, n + len(join.loop))
        quads, uvs, joint, joint_uv = self.finer.mesh(join.uvs)
        keep = ~np.any(np.concatenate([deep, np.zeros(len(join.loop) + self.finer.count, bool)])[quads], axis=1)
        tri, uv = triangles(quads[keep], uvs[keep], np.concatenate([base, np.zeros((len(join.loop), 3)), self.finer.s @ base]))
        # The strip to the body's ring meets the new points of the lowest row.
        fans = [self.finer.fan(t, u) for t, u in zip(ids.tolist(), strip_uv)]
        ids, strip_uv = np.array([t for f, _ in fans for t in f]), np.array([u for _, f in fans for u in f])
        self.packed_ids, self.packed_uv, self.packed_f = split_corners(np.concatenate([tri, joint, ids]), np.concatenate([uv, joint_uv, strip_uv]))
        self.brow = c.kept("brow", (*c.code("head_parts", "face_measures"), base), lambda: self._brow_frame(base))

    @staticmethod
    def _deep_sockets() -> np.ndarray:
        g = c.gnm()
        out = g.group("eye_sockets").copy()
        for s in "lr":
            keep = set(ex.lid_ring(s).tolist())
            for _ in range(3):
                q = g.quads[np.any(np.isin(g.quads, list(keep)), axis=1)]
                keep |= set(q.ravel().tolist())
            out[list(keep)] = False
        return out

    def _brow_frame(self, base):
        """Places of the brow patches on the skin, found on the base face."""
        g = c.gnm()
        p = ms.place_matrix(base)
        names, _, _ = ms.places()
        at = {n: k for k, n in enumerate(names)}
        ids = np.nonzero(g.group("skin_exterior") & ~g.group("ears") & (base[:, 1] > p[at["l28"]][1]))[0]
        f = np.concatenate([g.quads[:, [0, 1, 2]], g.quads[:, [0, 2, 3]]])
        f = f[np.all(np.isin(f, ids), axis=1)]
        f = f[np.cross(base[f[:, 1]] - base[f[:, 0]], base[f[:, 2]] - base[f[:, 0]])[:, 2] > 0]
        out = {}
        nu, nv = 41, 15
        for side, inner, outer in (("l", "l22", "l26"), ("r", "l21", "l17")):
            a, b = p[at[inner]], p[at[outer]]
            tex_a, tex_b = np.array([0.13, 0.47]), np.array([0.90, 0.40])
            rise = 0.026
            u, v = np.linspace(0, 1, nu), np.linspace(0.12, 0.88, nv)
            # Every row runs straight in the front view. Its columns are spaced along the skin, so the hairs keep their length
            # where the brow turns to the side of the head.
            t = np.linspace(-0.4, 1.35, 351)
            x = a[0] + t * (b[0] - a[0])
            y = a[1] + t * (b[1] - a[1]) + (v[:, None] - tex_a[1] - t * (tex_b[1] - tex_a[1])) * rise
            xy = np.stack([np.broadcast_to(x, y.shape), y], -1).reshape(-1, 2)
            tri, bary, met = front_hit(base, f, xy)
            # The lowest rows can reach the opening of the eye. They show nothing, so they repeat the row above.
            tri, bary, met = tri.reshape(nv, -1), bary.reshape(nv, -1, 3), met.reshape(nv, -1)
            for r in range(nv - 2, -1, -1):
                miss = ~met[r]
                tri[r, miss], bary[r, miss] = tri[r + 1, miss], bary[r + 1, miss]
            tri, bary = tri.ravel(), bary.reshape(-1, 3)
            hit = (base[f[tri]] * bary[..., None]).sum(1).reshape(nv, len(t), 3)
            mid = hit[nv // 2]
            s = np.r_[0, np.cumsum(np.linalg.norm(np.diff(mid, axis=0), axis=1))]
            s0, s1 = np.interp([0.0, 1.0], t, s)
            want = s0 + (u - tex_a[0]) / (tex_b[0] - tex_a[0]) * (s1 - s0)
            col = np.clip(np.searchsorted(s, want), 0, len(t) - 1)
            pick = (np.arange(nv)[None] * len(t) + col[:, None]).ravel()
            i = np.arange(nu * nv).reshape(nu, nv)
            quad = np.stack([i[:-1, :-1], i[1:, :-1], i[1:, 1:], i[:-1, 1:]], -1).reshape(-1, 4)
            if side == "r":
                quad = quad[:, ::-1]
            uu, vv = np.meshgrid(u, v, indexing="ij")
            out[side] = {"tri": f[tri[pick]], "bary": bary[pick], "uv": np.c_[uu.ravel(), vv.ravel()], "f": np.concatenate([quad[:, [0, 1, 2]], quad[:, [0, 2, 3]]])}
        return out

    def build(self, full: np.ndarray, eyes: np.ndarray, scale: float, ring: np.ndarray, ring_n: np.ndarray, texture: str) -> list[Part]:
        """`full` are the head's joined points, `eyes` the eyeball centres and `scale` the head's size against the model's own."""
        g = c.gnm()
        normal = self.normals(full, ring, ring_n)
        parts = []
        every = np.concatenate([full, ring, self.finer.s @ full])
        normal_all = np.concatenate([normal, ring_n, c_unit(self.finer.s @ normal)])
        # A source of -1 is a point of the body's ring. The points of the finer skin follow those of the head model.
        n, r = len(full), len(ring)
        src = np.where(self.packed_ids < n, self.packed_ids, np.where(self.packed_ids < n + r, -1, self.packed_ids - r))
        parts.append(Part("hd_face", f"{texture}_face", every[self.packed_ids], self.packed_uv, self.packed_f, src, normal_all[self.packed_ids]))
        parts.append(self._eyes(full, eyes, scale, texture))
        parts.append(self._teeth(full, texture))
        parts += self._lids(full, eyes, scale, texture)
        parts.append(self._brows(full, normal, scale, texture))
        return parts

    # Points of the lids and how their normals are turned, see `lid_normals.py`.
    lid_turn = None

    def normals(self, full, ring, ring_n):
        n = len(full)
        f = self.skin_ids[self.skin_f]
        v = np.concatenate([full, ring])
        out = c.smooth_normals(v, f)
        out[n:] = ring_n
        if self.lid_turn is not None:
            ids, turn = self.lid_turn
            out[ids] = c_unit(np.einsum("vij,vj->vi", turn, out[ids]))
        return out[:n]

    def _eyes(self, full, eyes, scale, texture):
        g = c.gnm()
        v, uv, f, src = [], [], [], []
        base = 0
        for name, centre in (("left_eye", eyes[0]), ("right_eye", eyes[1])):
            ids = np.nonzero(g.group(name) & g.group("eye_exteriors"))[0]
            q = g.quads[np.all(np.isin(g.quads, ids), axis=1)]
            at = np.full(len(full), -1)
            at[ids] = np.arange(len(ids))
            # The eyeball itself is a ball. Only its place and its size come from the head's shape.
            d = full[ids] - centre
            r = np.linalg.norm(d, axis=1)
            d = d / r[:, None]
            size = np.median(r)
            theta = np.arccos(np.clip(d[:, 2], -1, 1))
            p = centre + d * (size * 0.996 + ex.eye_bulge(theta) * scale)[:, None]
            # The iris keeps its real size, whatever the eyeball's size is.
            edge = np.arcsin(min(IRIS_RADIUS / size, 0.9))
            t = np.where(theta < edge, theta / edge * EYE_TEXTURE_IRIS, EYE_TEXTURE_IRIS + (theta - edge) / (np.pi - edge) * (np.pi - EYE_TEXTURE_IRIS))
            rho = 0.5 * (t / np.pi) ** 0.7
            phi = np.arctan2(d[:, 1], d[:, 0])
            uv.append(np.c_[0.5 + rho * np.cos(phi), 0.5 + rho * np.sin(phi)])
            tri = np.concatenate([at[q[:, [0, 1, 2]]], at[q[:, [0, 2, 3]]]])
            v.append(p)
            f.append(tri + base)
            src.append(ids)
            base += len(ids)
        v = np.concatenate(v)
        f = np.concatenate(f)
        n = c.smooth_normals(v, f)
        return Part("hd_eyes", f"{texture}_eye", v, np.concatenate(uv), f, np.concatenate(src), n, shadow=False)

    def _teeth(self, full, texture):
        from crowns import crowns

        k = crowns()
        v = k.points(full)
        ids, uv, f = split_corners(k.f, k.uv)
        n = k.lit(c.smooth_normals(v, k.f))
        return Part("hd_teeth", f"{texture}_teeth", v[ids], uv, f, k.source[ids], n[ids], shadow=False)

    def _lids(self, full, eyes, scale, texture):
        """The lashes and the wet line. Both start at the lid edges and move with them."""
        wet_v, wet_uv, wet_f, wet_s = [], [], [], []
        la_v, la_uv, la_f, la_s, la_n = [], [], [], [], []
        g = c.gnm()
        for side, centre in zip("lr", eyes):
            ring = ex.lid_ring(side)
            p = full[ring] - centre
            size = np.median(np.linalg.norm(full[g.group("left_eye" if side == "l" else "right_eye") & g.group("eye_exteriors")] - centre, axis=1))
            lo, hi = sorted(np.argsort(c.gnm().template[ring][:, 0])[[0, -1]])
            # The lashes grow at the outer edge of the rim, between the second and the third line around the opening.
            lines = [ex.lid_line(side, step) for step in (2, 3)]
            edge = np.mean([(full[a] * w[..., None]).sum(1) for a, w in lines], 0) - centre
            n = np.arange(len(ring))
            holds = lines[1][0][n, lines[1][1].argmax(1)]
            halves = [n[lo : hi + 1], np.r_[n[hi:], n[: lo + 1]]]
            halves.sort(key=lambda k: g.template[ring[k]][:, 1].mean())
            for upper, k in ((False, halves[0]), (True, halves[1])):
                x = g.template[ring[k]][:, 0]
                # From the nose outward.
                if (abs(x[0]) > abs(x[-1])):
                    k = k[::-1]
                ids = ring[k]
                e = p[k]
                along = np.r_[0, np.cumsum(np.linalg.norm(np.diff(e, axis=0), axis=1))]
                s = along / along[-1]
                self._wet(wet_v, wet_uv, wet_f, wet_s, e, s, ids, centre, size, scale, upper)
                e = edge[k]
                along = np.r_[0, np.cumsum(np.linalg.norm(np.diff(e, axis=0), axis=1))]
                self._lash(la_v, la_uv, la_f, la_s, la_n, e, along / along[-1], holds[k], centre, scale, upper, side)
        wet = Part("hd_eyewet", f"{texture}_wet", np.concatenate(wet_v), np.concatenate(wet_uv), np.concatenate(wet_f), np.concatenate(wet_s), shadow=False, clear=True)
        d = wet.v - np.where(wet.v[:, :1] > 0, eyes[0], eyes[1])
        wet.n = d / np.linalg.norm(d, axis=1, keepdims=True)
        lash = Part("hd_lash", f"{texture}_lash", np.concatenate(la_v), np.concatenate(la_uv), np.concatenate(la_f), np.concatenate(la_s), np.concatenate(la_n), shadow=False, clear=True)
        return [wet, lash]

    @staticmethod
    def _wet(out_v, out_uv, out_f, out_s, e, s, ids, centre, size, scale, upper):
        """A thin band on the eyeball along the lid edge: a line of tears below, a soft shadow above."""
        r = np.linalg.norm(e, axis=1, keepdims=True)
        d = e / r
        # Into the opening: down from the upper lid, up from the lower lid.
        steps = (0.0, 0.0012, 0.0028, 0.0050) if upper else (0.0, 0.0003, 0.0006, 0.0010)
        rows = []
        for q in steps:
            turn = np.arcsin(np.clip(d[:, 1], -1, 1)) + (-1 if upper else 1) * q * scale / size * np.sin(np.pi * np.clip(s, 0.02, 0.98)) ** 0.5
            az = np.arctan2(d[:, 0], d[:, 2])
            b = np.stack([np.cos(turn) * np.sin(az), np.sin(turn), np.cos(turn) * np.cos(az)], 1)
            theta = np.arccos(np.clip(b[:, 2], -1, 1))
            lift = 0.00035 if q == 0 and not upper else (0.00016 if not upper else 0.00006)
            rows.append(centre + b * (size + ex.eye_bulge(theta) * scale + lift * scale)[:, None])
        v = np.stack(rows, 1).reshape(-1, 3)
        n, m = len(s), len(steps)
        cross = np.linspace(1.0, 0.0, m)
        uv = np.stack([np.repeat(s, m), 0.5 * (WET_ROOM + (1 - 2 * WET_ROOM) * np.tile(cross, n)) + (0.5 if upper else 0.0)], 1)
        i = np.arange(n * m).reshape(n, m)
        quad = np.stack([i[:-1, :-1], i[1:, :-1], i[1:, 1:], i[:-1, 1:]], -1).reshape(-1, 4)
        f = np.concatenate([quad[:, [0, 1, 2]], quad[:, [0, 2, 3]]])
        nrm = np.cross(v[f[:, 1]] - v[f[:, 0]], v[f[:, 2]] - v[f[:, 0]])
        if (nrm * (v[f].mean(1) - centre)).sum() < 0:
            f = f[:, ::-1]
        out_f.append(f + sum(len(x) for x in out_v))
        out_v.append(v)
        out_uv.append(uv)
        out_s.append(np.repeat(ids, m))

    @staticmethod
    def _lash(out_v, out_uv, out_f, out_s, out_n, e, s, ids, centre, scale, upper, side):
        """Two curved sheets of lashes that grow from the outer edge `e` of the lid's rim."""
        # The lower lashes stop before the corners, where the lid turns and would push them into a knot. The upper lashes begin where
        # they do on a real lid, a sixth of its length away from the nose. Nearer to it they would come out of the skin of a wide eye.
        k = np.linspace(0.16, 0.985, 34) if upper else np.linspace(0.07, 0.93, 34)
        root = np.stack([np.interp(k, s, e[:, i]) for i in range(3)], 1)
        near = ids[np.abs(k[:, None] - s[None]).argmin(1)]
        d = root / np.linalg.norm(root, axis=1, keepdims=True)
        sign = 1.0 if side == "l" else -1.0
        fan = (k - 0.42)
        for layer, (push, curl, more) in enumerate(((-0.0002, 1.0, 1.0), (0.0002, 0.82, 0.9))):
            if upper:
                size = 0.0098 * scale * more * (0.50 + 0.50 * np.sin(np.pi * np.clip(k * 0.86 + 0.10, 0, 1)) ** 0.8) * (0.80 + 0.35 * k)
                start, rise = -0.30, 1.62 * curl
            else:
                # They leave the lid forward and down, and their tips turn up a little.
                size = 0.0056 * scale * more * (0.55 + 0.45 * np.sin(np.pi * np.clip(k * 0.9 + 0.06, 0, 1)) ** 0.8) * (0.80 + 0.30 * k)
                start, rise = -0.85, 0.55 * curl
            t = np.linspace(0, 1, 7)
            out = np.stack([d[:, 0], d[:, 1] * 0.4, d[:, 2]], 1)
            out /= np.linalg.norm(out, axis=1, keepdims=True)
            sidew = np.stack([out[:, 2], np.zeros(len(k)), -out[:, 0]], 1) * sign
            up = np.array([0, 1.0, 0])
            rows = [root + centre + d * push * scale]
            for a, b in zip(t[:-1], t[1:]):
                bend = start + rise * (0.5 * (a + b)) ** 0.8
                go = out * np.cos(bend) + up * np.sin(bend) + sidew * (fan * (0.70 if upper else 0.8))[:, None]
                go /= np.linalg.norm(go, axis=1, keepdims=True)
                rows.append(rows[-1] + go * (size * (b - a))[:, None])
            v = np.stack(rows, 1).reshape(-1, 3)
            n, m = len(k), len(t)
            # The second sheet shows other lashes of the same picture.
            u = k if layer == 0 else np.clip(k * 0.94 + 0.045, 0, 1)
            uv = np.stack([np.repeat(u, m), 0.5 * np.tile(t, n) + (0.5 if upper else 0.0)], 1)
            i = np.arange(n * m).reshape(n, m)
            quad = np.stack([i[:-1, :-1], i[1:, :-1], i[1:, 1:], i[:-1, 1:]], -1).reshape(-1, 4)
            f = np.concatenate([quad[:, [0, 1, 2]], quad[:, [0, 2, 3]]])
            at = sum(len(x) for x in out_v)
            nr = c.smooth_normals(v, f)
            if (nr[:, 1].mean() < 0) == upper:
                f, nr = f[:, ::-1], -nr
            # The hair shader draws both sides, so one sheet is enough.
            out_f.append(f + at)
            out_v.append(v)
            out_uv.append(uv)
            out_s.append(np.repeat(near, m))
            out_n.append(nr)

    def _brows(self, full, normal, scale, texture):
        v, uv, f, s, n = [], [], [], [], []
        for side in "lr":
            b = self.brow[side]
            p = (full[b["tri"]] * b["bary"][..., None]).sum(1)
            nr = (normal[b["tri"]] * b["bary"][..., None]).sum(1)
            nr /= np.linalg.norm(nr, axis=1, keepdims=True)
            # The patch follows the skin's own triangles only roughly, so it must float above their edges.
            for lift in (0.0005, 0.0010):
                f.append(b["f"] + sum(len(x) for x in v))
                v.append(p + nr * lift * scale)
                uv.append(b["uv"])
                n.append(nr)
                s.append(b["tri"][np.arange(len(p)), b["bary"].argmax(1)])
        return Part("hd_brow", f"{texture}_brow", np.concatenate(v), np.concatenate(uv), np.concatenate(f), np.concatenate(s), np.concatenate(n), shadow=False, clear=True)

