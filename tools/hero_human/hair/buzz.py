"""Cropped hair of 3 to 5 mm. The paint on the scalp shows the density, and short strips of hair stand on top of it.

The strips are planted on the scalp of the base head, so no hair mesh of another author is used. Each strip follows the way that hair
grows there: away from the whorl on the crown, forwards over the top, and down at the sides and at the nape.
"""
from __future__ import annotations

import json

import cv2
import numpy as np
from PIL import Image
from scipy.spatial import cKDTree

import mesh
import scalp
import strands
from mesh import Hair, c, load_head, project, unit

ramp = c.smoothstep

# The pictures of the strips. The first six are for the whole head. The others have few hairs that start at uneven heights, for the edge.
CARDS: dict[str, tuple] = {}
for _k in range(6):
    CARDS[f"crop{_k}"] = (0, 408 * _k, 408 * _k + 404, 8, 7.5, dict(singles=40 - 2 * _k, start=0.40, end=0.55, bend=0.55 + 0.08 * _k, width=0.165, narrow=0.92, mix=0.12, seed=400 + _k,
                                                                tone=(0.95, 0.90, 0.98, 0.93, 0.88, 0.96)[_k]))
    CARDS[f"thin{_k}"] = (1, 408 * _k, 408 * _k + 404, 8, 7.5, dict(singles=15 - 2 * _k, start=0.60, end=0.60, bend=0.6 + 0.08 * _k, width=0.135, narrow=0.95, mix=0.12, seed=420 + _k, tone=0.90))

# The height of the hairline for places around the head, from the forehead (0 degrees) to the nape (180 degrees).
HAIRLINE = {
    "male": ([0, 6, 14, 22, 29, 36, 43, 49, 55, 62, 69, 76, 82, 90, 102, 112, 128, 150, 180], [58, 58.5, 60, 62, 61.5, 56, 46, 36, 28, 18, 6, -3, -6, 2, -4, -33, -61, -76, -79]),
    "female": ([0, 6, 14, 24, 32, 41, 49, 56, 63, 69, 75, 85, 97, 104, 112, 130, 180], [58, 58.5, 60, 59, 55, 44, 34, 25, 17, 12, 4, 6, 3, -8, -34, -57, -80]),
}
WHORL = np.array([9.0, 108.0, -44.0])


def inside(p: np.ndarray, gender: str) -> np.ndarray:
    """How many millimetres a place lies inside the hairline. The line wanders a little, and it is not the same on both sides."""
    x, y, z = np.moveaxis(p, -1, 0)
    angle = np.degrees(np.arctan2(x, z - 20))
    line = np.interp(np.abs(angle), *HAIRLINE[gender])
    wander = 1.3 * np.sin(angle * 0.31 + 0.6) + 0.9 * np.sin(angle * 0.83 + 2.1) + 0.6 * np.sin(angle * 2.3 + 0.4) + 0.35 * np.sin(angle * 5.9 + 1.7)
    d = y - line + wander * ramp(150, 90, np.abs(angle))
    # At the temples the line is steep, so the distance to it is shorter than the height above it.
    slope = np.abs(np.interp(np.abs(angle) + 2, *HAIRLINE[gender]) - np.interp(np.abs(angle) - 2, *HAIRLINE[gender])) / 4  # mm for each degree
    d = d / np.sqrt(1 + np.square(slope / 1.55))
    # The ear and the skin around it are free.
    ear = np.sqrt(np.square((y + 18) / 31) + np.square((z - 8) / 23)) - 1
    d = np.where(np.abs(x) > 60, np.minimum(d, ear * 26 - 1.0), d)
    return np.where(np.abs(x) > 60, np.where((z > 26) & (y < -4), np.minimum(d, 47 - z - 0.3 * np.maximum(0, -4 - y)), d), d)


def way(p: np.ndarray, n: np.ndarray) -> np.ndarray:
    """The direction in which the hair grows."""
    x, y, z = np.moveaxis(p, -1, 0)
    off = p - WHORL
    out = unit(off)
    turn = unit(np.cross(n, out))
    far = np.linalg.norm(off, axis=-1, keepdims=True)
    w = out + 0.9 * np.exp(-far / 26) * turn
    # Over the forehead the hair points forwards and a little to the side. At the sides and the nape it points down.
    side = ramp(45, 72, np.abs(x))[..., None]
    w = unit(w) * (1 - 0.6 * side) + side * np.array([0, -0.75, 0.30])
    w = w + ramp(10, -30, y)[..., None] * np.array([0, -0.8, 0])
    return unit(w - n * project(w, n)[..., None])


def plant(hair: Hair, rng, gap: float, gender: str) -> tuple[np.ndarray, np.ndarray, np.ndarray]:
    """Places on the scalp about `gap` millimetres apart, their normals, and how far inside the hairline they lie."""
    v, f = hair.skin.v, hair.skin.f
    a, b, d = v[f].transpose(1, 0, 2)
    here = (inside(v, gender)[f].max(1) > -4) & (v[f][:, :, 1].max(1) > -95)
    area = np.linalg.norm(np.cross(b - a, d - a), axis=1) * here
    n = int(area.sum() / gap**2 * 6)
    t = rng.choice(len(f), n, p=area / area.sum())
    s, u = np.sqrt(rng.random(n)), rng.random(n)
    p = (1 - s)[:, None] * a[t] + (s * (1 - u))[:, None] * b[t] + (s * u)[:, None] * d[t]
    k = inside(p, gender)
    # The edge gets thinner over the last centimetre.
    stay = rng.random(n) < ramp(-2.5, 7, k) * 0.94 + 0.06 * (k > -3.0)
    p, k = p[stay], k[stay]
    taken = np.zeros(len(p), bool)
    keep = []
    tree = cKDTree(p)
    for i in range(len(p)):
        if not taken[i]:
            keep.append(i)
            taken[tree.query_ball_point(p[i], gap * 0.80)] = True
    p, k = p[keep], k[keep]
    d, q, normal = hair.closest(p)
    return q, normal, k


def strips(hair: Hair, rng, gap: float, gender: str, wide: float, long: tuple[float, float]) -> None:
    p, n, k = plant(hair, rng, gap, gender)
    w = way(p, n)
    angle = rng.normal(0, 0.20, len(p))[:, None]
    side = np.cross(w, n)
    w = w * np.cos(angle) + side * np.sin(angle)
    # The sides and the nape are cut shorter than the top.
    top = ramp(20, 75, p[:, 1])
    size = rng.uniform(*long, len(p)) * (0.68 + 0.32 * top) * (0.55 + 0.45 * ramp(-2, 9, k))
    rise = np.radians(rng.normal(27, 6, len(p)) + 9 * top - 12 * ramp(6, -2, k))[:, None]
    tip = p + (w * np.cos(rise) + n * np.sin(rise)) * size[:, None]
    lean = rng.normal(0, 0.30, len(p))[:, None]
    side = unit(np.cross(tip - p, n))
    side = side * np.cos(lean) + n * np.sin(lean)
    half = 0.5 * wide * rng.uniform(0.8, 1.2, len(p))[:, None]
    root = p - (tip - p) * 0.10
    v = np.stack([root - side * half, root + side * half, tip - side * half, tip + side * half], 1)
    # The two lower corners stand on the skin.
    d, q, m = hair.closest(v[:, :2])
    v[:, :2] = q + m * 0.18
    d, q, m = hair.closest(v[:, 2:])
    v[:, 2:] += m * np.maximum(0.7 - d, 0)[..., None]
    thin = rng.random(len(p)) > ramp(3, 15, k)
    names = [f"{'thin' if t else 'crop'}{rng.integers(0, 6)}" for t in thin]
    flip = np.where(rng.random(len(p)) < 0.5, 1, -1)
    # A strip that is narrower than its picture shows a part of it, so that all hairs are equally thick.
    share = np.minimum(1, 2 * half[:, 0] / 8)
    left = (1 - share) * rng.random(len(p))
    x = np.array([-1.0, 1.0])
    uv = np.stack([np.concatenate([strands.place(name, a + b * (1 + s * x) / 2, np.full(2, t), CARDS) for t in (0.0, 1.0)]) for name, a, b, s in zip(names, left, share, flip)])
    normal = unit(np.repeat(n[:, None], 4, 1) + 0.18 * np.array([-1, 1, -1, 1])[None, :, None] * side[:, None] + 0.15 * w[:, None])
    f = (np.array([[0, 1, 2], [1, 3, 2]])[None] + 4 * np.arange(len(p))[:, None, None]).reshape(-1, 3)
    a, b, d = (v.reshape(-1, 3)[f[:, i]] for i in range(3))
    back = project(np.cross(b - a, d - a), normal.reshape(-1, 3)[f].mean(1)) < 0
    f[back] = f[back][:, ::-1]
    count = len(p)
    hair.items.append(dict(v=v.reshape(-1, 3), uv=uv.reshape(-1, 2), n=normal.reshape(-1, 3), part=np.zeros(len(f), np.uint8), f=f, depth=np.full(4 * count, 0.9),
                           strand=np.tile([0.0, 0, 1, 1], count), swing=np.zeros(4 * count)))


def paint(hair: Hair, rng, gender: str, folder, size=4096) -> None:
    """Paints the scalp: a soft shade under the hair, and one short line for each root. The lines go on beyond the shade, one by one."""
    low = size // 4
    pos = scalp.places(hair, low)
    known = np.sum(pos * pos, axis=-1) > 40**2
    k = np.full((low, low), -99.0, np.float32)
    k[known] = inside(pos[known], gender)
    noise = cv2.GaussianBlur(rng.standard_normal((low, low)).astype("float32"), (0, 0), 1.6) * 5.5
    tuft = cv2.GaussianBlur(rng.standard_normal((low, low)).astype("float32"), (0, 0), 5) * 8
    mask = ramp(-5.0, 9.0, k + 1.6 * noise + 1.4 * tuft) * (0.96 + 0.02 * noise)
    mask[~known] = 0
    hole = ~known & (cv2.dilate(mask.astype("float32"), np.ones((13, 13), np.uint8)) > 0)
    mask[hole] = cv2.dilate(mask.astype("float32"), np.ones((13, 13), np.uint8))[hole]
    mask = cv2.resize(mask.astype("float32"), (size, size), interpolation=cv2.INTER_LINEAR)
    p, n, k = plant(hair, rng, 0.95, gender)
    w = way(p, n)
    angle = rng.normal(0, 0.30, len(p))[:, None]
    w = w * np.cos(angle) + np.cross(w, n) * np.sin(angle)
    long = rng.uniform(1.6, 3.4, len(p)) * (0.6 + 0.4 * ramp(-2, 6, k))
    steps = np.linspace(0, 1, 4)
    pts = p[:, None] + w[:, None] * (long[:, None] * steps)[..., None]
    _, tri, bary = hair.skin.closest(pts.reshape(-1, 3))
    uv = ((hair.face["uv"][hair.face["f"][tri]] * bary[..., None]).sum(1) * [1, -1] + [0, 1]) * size - 0.5
    uv = uv.reshape(len(p), len(steps), 2)
    joined = np.linalg.norm(np.diff(uv, axis=1), axis=2).max(1) < 40
    at = np.round(uv * 16).astype(np.int32)
    lines = np.zeros((size, size), np.uint8)
    level = rng.uniform(0.30, 0.90, len(p)) * (0.55 + 0.45 * ramp(-3, 5, k))
    for i in np.nonzero(joined)[0]:
        for j in range(3):
            cv2.line(lines, tuple(at[i, j]), tuple(at[i, j + 1]), int(255 * level[i] * (1 - 0.25 * j)), 1, cv2.LINE_AA, 4)
    out = 1 - (1 - np.clip(mask, 0, 1)) * (1 - lines.astype("float32") / 255)
    Image.fromarray(np.round(np.clip(out, 0, 1) * 255).astype("uint8")).save(folder / "scalp_hair.png", compress_level=2)


def build(name: str, refresh: bool) -> None:
    gender = "male" if name == "buzz" else "female"
    base = load_head(gender, gender, refresh)
    folder = mesh.ROOT / name
    folder.mkdir(exist_ok=True)
    long = (4.6, 6.2) if gender == "male" else (4.8, 6.6)
    levels = []
    # The strips of the far version stand farther apart and are wider.
    for level, gap, wide in ((0, 1.95, 4.4), (1, 4.0, 8.0)):
        while True:
            hair = Hair(name, gender, base, [0, 1647 if gender == "male" else 1616, 0])
            strips(hair, np.random.default_rng(108 + level), gap, gender, wide, long)
            m = hair.combine()
            more = len(m["f"]) / (mesh.COUNT or 45000)
            if more <= 1:
                break
            # Fewer strips that are wider cover the same skin.
            gap, wide = gap * more**0.5 * 1.004, wide * more**0.5
        m["v"] = (m["v"] + hair.origin) * 0.001
        m = {k: q if k == "part" else q.astype(np.int32 if k == "f" else np.float32) for k, q in m.items()}
        hair.clear_faces(m)
        levels.append(m)
    paint(hair, np.random.default_rng(77), gender, folder)
    assert len(levels[0]["f"]) <= 45000 and len(levels[1]["f"]) < 12000, [len(m["f"]) for m in levels]
    np.savez_compressed(folder / "hair.npz", **levels[0])
    np.savez_compressed(folder / "hair_lod1.npz", **levels[1])
    changes = "The strips, the painted scalp, the UVs and the pictures are original work. No hair mesh of another author is used."
    data = dict(name=name, label="Buzz cut", gender=gender, head=gender, sources=[], changes=changes, triangles=len(levels[0]["f"]), triangles_lod1=len(levels[1]["f"]), parts=["hair"],
                swing="The hair does not swing.", uv="V rises from root to tip. The images use straight alpha.", hair_n="Red and green hold the direction of the strands. Use hair_flow 1.",
                scalp="scalp_hair.png")
    print(data)
    (folder / "hair.json").write_text(json.dumps(data, indent=2) + "\n", encoding="utf8")
    (folder / "NOTICE.txt").write_text("The buzz cut is original work. It uses no hair mesh of another author.\n", encoding="utf8")
    (folder / "hair_rm.txi").write_text("hair_shader 1\nhair_rough 0.55\nhair_shine 0.6\nhair_root 0.15\nhair_inside 1.0\nhair_vary 0.6\nhair_flow 1\nhair_tint 0.50 0.45 0.41\n", encoding="ascii")


def pictures(folder) -> None:
    strands.make(folder, cards=CARDS, size=2048)
