"""Paints the make-up of a character on the shape of its own face: `python makeup_look.py <character.json> <skin folder>`.

The layers of `build_layers.py` were drawn on the average face. A wing of the eyeliner or the corner of the lips then lies a few millimetres beside
its place on a face with other eyes or a wider mouth. This tool measures everything from the lids, the lips and the cheekbones of the face itself.
It writes these pictures into `layers` of the skin folder, and `skin_layers.py` puts them on:

    lid_shade    colour on the upper lid up to the fold, stronger at the outer corner, and a thin smudge under the eye
    lid_deep     the darkest part of it, close to the lashes and in the outer corner
    wing         a line at the roots of the upper lashes that leaves the outer corner upward
    lip_color    the whole red of the lips from corner to corner. Its border is soft and a little uneven, as on bare lips
    lip_shade    soft shade where the lips meet and in the corners of the mouth
    contour      soft shade under the cheekbones, at the temples, beside the nose and under the jaw
    glow         soft light on the cheekbones, the bridge of the nose, the bow of the lips and the chin
    cheek_color  blush from the cheek up to the cheekbone
    conceal      light skin beside the root of the nose and under the inner half of the eye
"""
from __future__ import annotations

import json
import sys
from pathlib import Path

import cv2
import numpy as np

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import common as c  # noqa: E402
import expressions as ex  # noqa: E402
import face_measures as ms  # noqa: E402

SIZE = 2048
step = c.smoothstep


def texels(v: np.ndarray, size: int = SIZE) -> tuple[np.ndarray, np.ndarray, np.ndarray]:
    """For every texel of the head's picture that shows skin: its number, and its triangle's points with their shares."""
    g = c.gnm()
    skin = g.group("skin")
    keep = np.all(skin[g.quads], axis=1)
    q, uv = g.quads[keep], g.quad_uvs[keep]
    f = np.concatenate([q[:, [0, 1, 2]], q[:, [0, 2, 3]]])
    t = np.concatenate([uv[:, [0, 1, 2]], uv[:, [0, 2, 3]]]).astype(np.float64)
    t = np.stack([t[..., 0] * size - 0.5, (1 - t[..., 1]) * size - 0.5], -1)
    a, b, d = t[:, 0], t[:, 1], t[:, 2]
    area = (b[:, 0] - a[:, 0]) * (d[:, 1] - a[:, 1]) - (b[:, 1] - a[:, 1]) * (d[:, 0] - a[:, 0])
    low, high = np.maximum(np.floor(t.min(1)), 0).astype(int), np.minimum(np.ceil(t.max(1)), size - 1).astype(int)
    n = np.maximum(high - low + 1, 0)
    k = np.nonzero(n.prod(1) * (np.abs(area) > 1e-9))[0]
    out = []
    many = np.cumsum(n[k].prod(1))
    for part in np.split(k, np.searchsorted(many, np.arange(2_000_000, many[-1], 2_000_000))):
        if not len(part):
            continue
        m = n[part].prod(1)
        j = np.repeat(part, m)
        r = np.arange(len(j)) - np.repeat(np.cumsum(m) - m, m)
        x, y = low[j, 0] + r % n[j, 0], low[j, 1] + r // n[j, 0]
        w1 = ((x - a[j, 0]) * (d[j, 1] - a[j, 1]) - (y - a[j, 1]) * (d[j, 0] - a[j, 0])) / area[j]
        w2 = ((b[j, 0] - a[j, 0]) * (y - a[j, 1]) - (b[j, 1] - a[j, 1]) * (x - a[j, 0])) / area[j]
        inside = (w1 > -1e-6) & (w2 > -1e-6) & (w1 + w2 < 1 + 1e-6)
        out.append((y[inside] * size + x[inside], f[j[inside]], np.stack([1 - w1 - w2, w1, w2], 1)[inside]))
    at, tri, w = (np.concatenate(o) for o in zip(*out))
    at, first = np.unique(at, return_index=True)
    return at, tri[first], w[first]


def curve(p: np.ndarray, n: int = 160) -> np.ndarray:
    """A smooth line through a few points."""
    from scipy.interpolate import PchipInterpolator

    s = np.r_[0, np.cumsum(np.linalg.norm(np.diff(p, axis=0), axis=1))]
    return PchipInterpolator(s, p)(np.linspace(0, s[-1], n))


def to_line(p: np.ndarray, line: np.ndarray, far: float = 16.0) -> tuple[np.ndarray, np.ndarray]:
    """The distance of each point to a line of points, and how far along the line the nearest place is (0 to 1).

    Points more than `far` outside of the line's box count as far away, which saves nearly all of the work.
    """
    from scipy.spatial import cKDTree

    dense = np.stack([np.interp(np.linspace(0, len(line) - 1, 1500), np.arange(len(line)), line[:, i]) for i in range(line.shape[1])], 1)
    k = np.nonzero(np.all((p > dense.min(0) - far) & (p < dense.max(0) + far), axis=1))[0]
    d, i = np.full(len(p), 1e3), np.zeros(len(p))
    if len(k):
        d[k], n = cKDTree(dense).query(p[k])
        i[k] = n / (len(dense) - 1)
    return d, i


def to_segment(p: np.ndarray, a: np.ndarray, b: np.ndarray) -> tuple[np.ndarray, np.ndarray]:
    """The same for one straight line."""
    s = np.clip((p - a) @ (b - a) / ((b - a) @ (b - a)), 0, 1)
    return np.linalg.norm(p - a - s[:, None] * (b - a), axis=1), s


def _grain(x: np.ndarray, y: np.ndarray, wide: float, high: float, seed: int) -> np.ndarray:
    """Smooth random numbers from -1 to 1 whose grains are `wide` times `high` millimetres."""
    r = np.random.default_rng(seed).uniform(-1, 1, (256, 256)).astype(np.float32)
    a, b = x / wide % 256, y / high % 256
    i, j = np.floor(a).astype(int), np.floor(b).astype(int)
    s, t = step(0, 1, a - i), step(0, 1, b - j)
    at = lambda m, n: r[(j + n) % 256, (i + m) % 256]  # noqa: E731
    return (at(0, 0) * (1 - s) + at(1, 0) * s) * (1 - t) + (at(0, 1) * (1 - s) + at(1, 1) * s) * t


def masks(v: np.ndarray) -> dict[str, np.ndarray]:
    """The layers for the head points `v` in the space of the head model, in millimetres."""
    g = c.gnm()
    names, _, _ = ms.places()
    place = dict(zip(names, ms.place_matrix(v)))
    left = lambda n: 0.5 * (place[n + "_l"] + place[n + "_r"] * [-1, 1, 1])  # noqa: E731
    both = lambda a, b: 0.5 * (place[f"l{a}"] + place[f"l{b}"] * [-1, 1, 1])  # noqa: E731
    at, tri, w = texels(v)
    p = (v[tri] * w[..., None]).sum(1)
    part = lambda name: (g.group(name)[tri] * w).sum(1)  # noqa: E731
    normal = c.smooth_normals(v, np.concatenate([g.quads[:, [0, 1, 2]], g.quads[:, [0, 2, 3]]]))
    n = (normal[tri] * w[..., None]).sum(1)
    x, y, z = np.abs(p[:, 0]), p[:, 1], p[:, 2]
    p = np.stack([x, y, z], 1)
    sock, outer = part("mouth_sock"), 1 - step(0.55, 0.95, part("eye_sockets"))
    out = {}

    # The lids. The rim runs once around the opening of the left eye.
    ring = ex.lid_ring("l")
    rim = v[ring]
    lo, hi = sorted(np.argsort(rim[:, 0])[[0, -1]])
    halves = [rim[lo : hi + 1], np.concatenate([rim[hi:], rim[: lo + 1]])]
    halves.sort(key=lambda r: r[:, 1].mean())
    lower, upper = (h if h[0, 0] < h[-1, 0] else h[::-1] for h in halves)
    corner = upper[-1]
    d_up, s_up = to_line(p, upper)
    d_low, s_low = to_line(p, lower)
    beyond = x - corner[0]
    # Above the upper lid, or outside of the corner and above the line that goes on from the lower lid.
    line = np.interp(x, lower[:, 0], lower[:, 1]) + np.clip(beyond, 0, None) * 0.42
    above = step(-0.6, 1.2, y - np.where(beyond > 0, line, np.interp(x, upper[:, 0], upper[:, 1]) - 1.5))
    near = np.minimum(d_up, 1e3)
    reach = 5.6 + 3.4 * step(0.0, 0.70, s_up)
    side = step(-0.25, 0.45, s_up)
    shade = np.exp(-((near / reach) ** 1.9)) * above * (0.62 + 0.38 * side) * (1 - step(5.0, 12.0, beyond))
    # The lower lashes grow about 2 mm away from the eyeball. The smudge starts there. The wet rim gets only some of it, and more at
    # the outer corner, where the smudge meets the wing.
    root = np.maximum(d_low - 1.9, 0)
    wet = 0.25 + 0.65 * step(0.55, 1.0, s_low)
    dry = wet + (1 - wet) * step(0.8, 1.9, d_low)
    under = np.exp(-((root / (1.3 + 1.7 * s_low)) ** 1.7)) * dry * (0.45 + 0.50 * step(0.10, 0.75, s_low)) * (1 - above) * (1 - step(1.0, 5.0, beyond))
    out["lid_shade"] = np.maximum(shade, under) * outer
    deep = np.exp(-((near / (2.4 + 4.0 * step(0.20, 0.95, s_up))) ** 1.8)) * above * (0.50 + 0.50 * step(0.10, 0.75, s_up)) * (1 - step(3.0, 8.5, beyond))
    out["lid_deep"] = np.maximum(deep, 0.60 * np.exp(-((root / 0.8) ** 2)) * dry * (1 - above) * (0.30 + 0.70 * step(0.15, 0.70, s_low)) * (1 - step(0.3, 2.0, beyond))) * outer
    # The liner is a band at the roots of the lashes. Its tail leaves the corner and gets thinner.
    tail = corner + np.linspace(0, 1, 40)[:, None] * [6.0, 2.9, 0] + np.linspace(0, 1, 40)[:, None] ** 2 * [0, 0.5, 0]
    flat = p[:, :2]
    d_tail, s_tail = to_line(flat, tail[:, :2])
    front = step(corner[2] - 24, corner[2] - 14, z)
    thick = 0.30 + 0.85 * step(0.1, 1.0, s_up)
    band = (1 - step(thick - 0.12, thick + 0.35, near)) * above * step(0.02, 0.16, s_up)
    wide = 1.05 * (1 - s_tail) ** 0.8 + 0.06
    wing = (1 - step(wide - 0.12, wide + 0.30, d_tail)) * step(-1.5, 0.0, beyond) * front
    out["wing"] = np.maximum(band, wing) * outer

    # The red of the lips, inside the line through its twelve landmarks in the front view.
    top = curve(np.array([(place["l51"] * [0, 1, 1])[:2], both(52, 50)[:2], both(53, 49)[:2], both(54, 48)[:2]]))
    bottom = curve(np.array([(place["l57"] * [0, 1, 1])[:2], both(56, 58)[:2], both(55, 59)[:2], both(54, 48)[:2]]))
    end = top[-1]
    up_edge, low_edge = np.interp(x, top[:, 0], top[:, 1]), np.interp(x, bottom[:, 0], bottom[:, 1])
    room = np.minimum(up_edge + 0.35 - y, y - low_edge + 0.35)
    room = np.minimum(room, end[0] - x + 0.2)
    front = step(place["l54"][2] - 12, place["l54"][2] - 5, z)
    lips = step(-0.55, 0.95, room) * front
    inside_mouth = step(0.2, 0.7, sock)
    # The colour ends within about 1.5 mm, along the fine creases of the lips and not on a line.
    across = p[:, 0] * np.sign(v[tri[:, 0], 0] + 1e-9)
    uneven = 0.22 * _grain(across, y, 0.55, 2.4, 1) + 0.18 * _grain(across, y, 1.7, 2.8, 2)
    soft_room = room + uneven
    out["lip_color"] = step(-0.7, 1.15, soft_room) * front * (1 - inside_mouth)
    meet = np.array([0.5 * (place["l62"] + place["l66"]) * [0, 1, 1], 0.5 * (both(63, 61) + both(65, 67)), both(64, 60), [end[0], end[1], 0]])
    seam = np.interp(x, meet[:, 0], meet[:, 1])
    corner_shade = np.exp(-(np.linalg.norm((p[:, :2] - [end[0] - 0.4, end[1]]) / [2.6, 1.0], axis=1) ** 2))
    out["lip_shade"] = np.maximum(np.exp(-(((y - seam) / 1.4) ** 2)) * step(-0.5, 1.0, room), 0.6 * corner_shade) * front

    # Shade and light that follow the bones.
    def spot(a, b, wide_a, wide_b, low=0.0):
        d, s = to_segment(p, np.asarray(a, float), np.asarray(b, float))
        return np.exp(-((d / (wide_a + (wide_b - wide_a) * s)) ** 2)) * (1 - (1 - low) * step(0.55, 1.0, s))

    face = 1 - step(0.3, 0.7, part("ears"))
    bone, zygion, hollow, jaw = left("cheekbone_f"), left("zygion"), left("hollow"), left("jaw_mid")
    under_bone = spot(zygion + [-3, -14, 8], hollow + [-9, 4, 14], 9.0, 6.5, 0.15)
    nose = place["rhinion"]
    beside = np.exp(-(((x - 8.5) / 2.6) ** 2)) * step(place["pronasale"][1] - 2, nose[1], y) * (1 - step(place["nasion"][1] - 4, place["nasion"][1] + 8, y)) * step(bone[2] - 2, bone[2] + 10, z)
    temple = np.exp(-(np.linalg.norm((p - left("temple") - [0, 6, 6]) / [1, 1.3, 1], axis=1) / 15) ** 2)
    below_jaw = step(0.15, 0.75, -n[:, 1]) * (1 - step(jaw[1] - 2, jaw[1] + 14, y)) * step(-10, 30, z)
    out["contour"] = np.clip(0.95 * under_bone + 0.12 * beside + 0.45 * temple + 0.30 * below_jaw, 0, 1) * face * (1 - lips)
    top_bone = spot(bone + [3, 7, 0], zygion + [-7, 8, 16], 5.0, 6.0, 0.35)
    bridge = np.exp(-((x / 2.6) ** 2)) * step(place["pronasale"][1] - 1, nose[1] - 6, y) * (1 - step(place["nasion"][1] - 2, place["nasion"][1] + 6, y)) * step(bone[2], bone[2] + 12, z)
    tip = np.exp(-(np.linalg.norm(p - place["pronasale"] * [0, 1, 1] - [0, 1.5, 0], axis=1) / 3.2) ** 2)
    bow = np.exp(-(((y - np.interp(x, top[:, 0], top[:, 1]) - 1.3) / 1.0) ** 2)) * (1 - step(6, 13, x)) * step(bone[2], bone[2] + 10, z)
    chin = np.exp(-(np.linalg.norm(p - place["pogonion"] * [0, 1, 1] - [0, 3, 0], axis=1) / 7) ** 2)
    brow_bone = spot(both(24, 19) + [2, -5.5, 0], both(26, 17) + [-1, -4.5, 0], 2.2, 2.4, 0.5)
    middle = np.exp(-(((x) / 11) ** 2)) * step(place["glabella"][1] + 2, place["glabella"][1] + 14, y) * (1 - step(place["forehead"][1], place["trichion"][1] - 2, y))
    out["glow"] = np.clip(0.95 * top_bone + 0.75 * bridge + 0.55 * tip + 0.55 * bow + 0.35 * chin + 0.45 * brow_bone + 0.30 * middle, 0, 1) * face * (1 - lips) * outer
    out["cheek_color"] = spot(left("cheek_f") + [0, 16, 0], zygion + [-9, -1, 14], 11.0, 8.0, 0.25) * face

    inner, under_eye = upper[0], lower[len(lower) // 2]
    out["conceal"] = np.maximum(spot(inner + [-5, 3, 3], inner + [-4, -7, 2], 4.0, 5.0, 0.6), 0.8 * spot(inner + [-1, -7, 1], under_eye + [0, -8, 1], 4.5, 5.5, 0.3)) * face * outer
    done = {}
    for name, m in out.items():
        a, seen = np.zeros(SIZE * SIZE, np.float32), np.zeros(SIZE * SIZE, np.float32)
        a[at], seen[at] = np.clip(m, 0, 1), 1
        a, seen = a.reshape(SIZE, SIZE), seen.reshape(SIZE, SIZE)
        soft = {"contour": 7.0, "glow": 5.0, "cheek_color": 8.0, "conceal": 5.0, "lid_shade": 2.5, "lid_deep": 1.6}.get(name, 0.6)
        # The blur counts only texels that show skin, and it also fills the room beside the seams.
        a, much = cv2.GaussianBlur(a, (0, 0), soft), cv2.GaussianBlur(seen, (0, 0), soft)
        done[name] = np.where(much > 1e-3, a / np.maximum(much, 1e-3), 0)
    return done


def main() -> None:
    import character

    path, folder = Path(sys.argv[1]), Path(sys.argv[2])
    v = character.points(json.loads(path.read_text(encoding="utf8")), path.parent)
    (folder / "layers").mkdir(parents=True, exist_ok=True)
    for name, m in masks(v * 1000).items():
        c.save_picture(folder / "layers" / f"{name}.png", (m * 255 + 0.5).astype(np.uint8))
        print(f"{name}: {100 * (m > 0.02).mean():.1f}% of the picture")


if __name__ == "__main__":
    main()
