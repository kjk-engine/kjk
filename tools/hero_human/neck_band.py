"""Makes the lowest part of the neck in a head's skin pictures run into the body's skin without a line.

The pictures of the head are painted from the front, so its lowest rows of polygons get stretched or hard-edged paint. This
replaces the lowest 26 mm: the soft colour runs from the neck's own colour to the body's colour at the ring, and the fine
grain comes from a clean part of the neck. The body's pictures are about five times coarser than the head's, so the finest
relief fades out towards the ring. Without that the skin above the ring spreads a lamp's reflection and the skin below does not.
"""
from __future__ import annotations

from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

import cv2
import numpy as np
from PIL import Image
from scipy.ndimage import distance_transform_edt

import common as c

SIZE = 4096
# Millimetres above the ring: below FULL everything is new, and above GONE nothing is. The neck's own colour is read from OWN.
FULL, GONE = 26.0, 42.0
OWN = (36.0, 52.0)
BINS = 360
# The width of the body's relief in the game (`stage.SIZES`).
BODY = 2048


def places(gender: str) -> tuple[np.ndarray, np.ndarray]:
    """For each texel of the head's picture its height above the ring in millimetres, and its direction around the neck."""
    from neck import NeckJoin

    kept = c.HERO / f"neck_band_{gender}.npz"
    base = c.HERO / f"base_{gender}.npz"
    if kept.is_file() and kept.stat().st_mtime > max(base.stat().st_mtime, Path(__file__).with_name("neck.py").stat().st_mtime, Path(__file__).stat().st_mtime):
        d = np.load(kept)
        return d["height"].astype(np.float32), d["way"].astype(np.float32)
    placed = np.load(base)["placed"]
    join = NeckJoin(gender, placed)
    full = join.blend(placed, join.body["v"])
    ring = join.body["v"][join.loop]
    p = np.concatenate([full, ring])
    idx = np.r_[join.cut, len(full) + np.arange(len(ring))]
    q, u = join.quads, join.uvs
    f = np.concatenate([q[:, [0, 1, 2]], q[:, [0, 2, 3]], idx[join.strip]])
    uv = np.concatenate([u[:, [0, 1, 2]], u[:, [0, 2, 3]], join.strip_uv])
    way = np.arctan2(p[:, 0] - join.centre[0], p[:, 2] - join.centre[2])
    ra = np.arctan2(ring[:, 0] - join.centre[0], ring[:, 2] - join.centre[2])
    o = np.argsort(ra)
    high = (p[:, 1] - np.interp(way, ra[o], ring[o, 1], period=2 * np.pi)) * 1000
    # The mouth and the sockets lie high above the ring, so the height alone keeps them out.
    use = (high[f].min(1) < GONE + 60) & ~np.any(np.isin(f, np.nonzero(c.gnm().group("mouth_sock"))[0]), axis=1)
    f, uv = f[use], uv[use]
    turn = way[f]
    turn = turn[:, :1] + (turn - turn[:, :1] + np.pi) % (2 * np.pi) - np.pi
    xy = uv * [SIZE, -SIZE] + [-0.5, SIZE - 0.5]
    height, side = np.full((SIZE, SIZE), 1e3, np.float32), np.zeros((SIZE, SIZE), np.float32)
    for t, h, w in zip(xy, high[f], turn):
        # One more texel on every side, so that filtering at the edge of the skin reads the same colours.
        lo, hi = np.maximum(np.floor(t.min(0)).astype(int) - 2, 0), np.minimum(np.ceil(t.max(0)).astype(int) + 3, SIZE)
        m = np.stack([t[1] - t[0], t[2] - t[0]], 1)
        det = np.linalg.det(m)
        if abs(det) < 1e-6:
            continue
        yy, xx = np.mgrid[lo[1] : hi[1], lo[0] : hi[0]]
        b = np.stack([xx - t[0, 0], yy - t[0, 1]], -1) @ np.linalg.inv(m).T
        a = 1 - b.sum(-1)
        low = np.minimum(np.minimum(b[..., 0], b[..., 1]), a)
        slack = 1.5 * max(np.linalg.norm(t[1] - t[2]), np.linalg.norm(t[0] - t[1]), np.linalg.norm(t[0] - t[2])) / abs(det)
        box = height[lo[1] : hi[1], lo[0] : hi[0]]
        hit = (low >= -1e-4) | ((low > -slack) & (box > 999))
        box[hit] = (a * h[0] + b @ h[1:])[hit]
        side[lo[1] : hi[1], lo[0] : hi[0]][hit] = (a * w[0] + b @ w[1:])[hit]
    # The empty space below the ring gets the values of the nearest skin, because the smaller copies of a picture mix it in.
    empty = height > 999
    far, near = distance_transform_edt(empty, return_indices=True)
    grow = empty & (far < 48) & (height[tuple(near)] < 4)
    height[grow], side[grow] = height[tuple(near)][grow], side[tuple(near)][grow]
    side = (side + np.pi) % (2 * np.pi) - np.pi
    np.savez_compressed(kept, height=height.astype(np.float16), way=side.astype(np.float16))
    return height, side


def ring_colours(gender: str, picture: np.ndarray) -> np.ndarray:
    """The values of a body picture along the ring, for every direction around the neck."""
    lod = np.load(c.WORK / "mhr_v122/lod1.npz")
    uv = lod["texcoords"][lod["texcoord_faces"]]
    b = c.body(gender)
    edge = {}
    out = ~b["head_faces"]
    for f, t in zip(b["f"][out], uv[out]):
        for i in range(3):
            edge[f[i], f[i - 1]] = (t[i], t[i - 1])
    ring = b["v"][b["loop"]]
    mid = ring.mean(0)
    # A soft picture stands for the body's colour. Its grain is not wanted here.
    soft = cv2.GaussianBlur(picture.astype(np.float32), (0, 0), 14)
    way, col = [], []
    for k in range(len(ring)):
        a, z = b["loop"][k], b["loop"][(k + 1) % len(ring)]
        ta, tz = edge[a, z] if (a, z) in edge else edge[z, a][::-1]
        s = np.linspace(0, 1, 12, endpoint=False)[:, None]
        p = b["v"][a] + (b["v"][z] - b["v"][a]) * s
        t = np.float32(ta + (tz - ta) * s) * picture.shape[0] - 0.5
        way.append(np.arctan2(p[:, 0] - mid[0], p[:, 2] - mid[2]))
        col.append(cv2.remap(soft, t[:, None], None, cv2.INTER_LINEAR).reshape(len(s), -1))
    way, col = np.concatenate(way), np.concatenate(col)
    o = np.argsort(way)
    x = (np.arange(BINS) + 0.5) / BINS * 2 * np.pi - np.pi
    return around(np.stack([np.interp(x, way[o], col[o, i], period=2 * np.pi) for i in range(col.shape[1])], 1), 3)


def around(table: np.ndarray, wide: float) -> np.ndarray:
    """Smooths a table along the circle."""
    k = np.exp(-0.5 * (np.arange(-60, 61) / wide) ** 2)
    k /= k.sum()
    return np.stack([np.convolve(np.r_[t[-60:], t, t[:60]], k, "valid") for t in table.T], 1)


def look_up(table: np.ndarray, way: np.ndarray) -> np.ndarray:
    x = (way + np.pi) / (2 * np.pi) * BINS - 0.5
    i = np.floor(x).astype(int)
    f = (x - i)[:, None]
    return table[i % BINS] * (1 - f) + table[(i + 1) % BINS] * f


BORDER = 60  # texels around a patch that its blur reads


def coarser(height: np.ndarray, corners: np.ndarray, uv: np.ndarray) -> float:
    """How many texels of the head lie on the skin that one texel of the body covers. `corners` and `uv` are triangles of the body near the ring."""
    up = np.hypot(*np.gradient(height))[(height > 2) & (height < FULL)]
    skin = np.linalg.norm(np.cross(corners[:, 1] - corners[:, 0], corners[:, 2] - corners[:, 0]), axis=1)
    e, g = uv[:, 1] - uv[:, 0], uv[:, 2] - uv[:, 0]
    drawn = np.abs(e[:, 0] * g[:, 1] - e[:, 1] * g[:, 0])
    return float(np.median(1000 * np.sqrt(skin / np.maximum(drawn, 1e-12)) / BODY) / np.median(up))


def as_coarse(fine: np.ndarray, wide: float) -> np.ndarray:
    """What is left of a fine picture when each texel covers `wide` texels of it."""
    return cv2.GaussianBlur(fine, (0, 0), 0.5 * wide).reshape(fine.shape)


class Grain:
    """A clean patch of the neck's fine detail, laid out as many small overlapping pieces from random places of the patch."""

    def __init__(self, height: np.ndarray, guide: np.ndarray, others: list[np.ndarray], side: int = 288, piece: int = 96) -> None:
        """`guide` is one channel of the relief. `others` are pictures that must not have a spot or a line in the patch either."""
        soft = cv2.GaussianBlur(guide, (0, 0), 6)
        fine = guide - soft
        edge = np.abs(fine)
        good = ((height > OWN[0]) & (height < GONE + 58)).astype(np.float32)
        box = lambda a: cv2.boxFilter(a, -1, (side, side), normalize=True)  # noqa: E731
        inside = box(good) > 0.999
        # The whole patch must lie on the picture, with a border on the left and at the top for the blur in `detail`.
        half = side // 2
        near = np.ones_like(inside)
        near[half + BORDER : len(height) - half, half + BORDER : height.shape[1] - half] = False
        inside &= ~near
        if not inside.any():
            raise ValueError("the neck has no clean patch of this size")
        # The patch has as much grain as most of the neck, no lines or spots in it, and no direction in which all of it runs.
        mean, rough = box(edge), np.sqrt(np.maximum(box(edge * edge), 0))
        big = box((edge > 4 * np.median(edge[good > 0])).astype(np.float32))
        gx, gy = cv2.Sobel(fine, -1, 1, 0), cv2.Sobel(fine, -1, 0, 1)
        xx, yy, xy = box(gx * gx), box(gy * gy), box(gx * gy)
        runs = np.sqrt((xx - yy) ** 2 + 4 * xy * xy) / np.maximum(xx + yy, 1e-9)
        cost = np.where(inside, np.abs(np.log(np.maximum(mean, 1e-6) / np.median(mean[inside]))) + 0.3 * rough / np.maximum(mean, 1e-6) + 60 * big + 3 * runs, np.inf)
        # The pieces would repeat a single hair, a mole or a painted crease of the patch all around the neck.
        for o in others:
            line = np.abs(cv2.GaussianBlur(o, (0, 0), 2) - cv2.GaussianBlur(o, (0, 0), 8))
            usual = np.median(line[good > 0])
            cost = cost + 60 * box((line > 4 * usual).astype(np.float32)) + 0.5 * box(line) / max(usual, 1e-6)
        y, x = np.unravel_index(cost.argmin(), cost.shape)
        self.y, self.x, self.side, self.piece = y - side // 2, x - side // 2, side, piece
        rows = np.nonzero((height < GONE + 1).any(1))[0]
        self.top, self.low = max(rows[0] - piece, 0), min(rows[-1] + piece, len(height))

    def detail(self, a: np.ndarray, sigma: float) -> np.ndarray:
        """The fine part of a picture for every texel of the band. Every call lays the pieces in the same way, so all maps agree."""
        s, n, half = BORDER, self.piece, self.piece // 2
        cut = a[self.y - s : self.y + self.side + s, self.x - s : self.x + self.side + s].astype(np.float32)
        fine = (cut - cv2.GaussianBlur(cut, (0, 0), sigma).reshape(cut.shape))[s : s + self.side, s : s + self.side]
        # No single dark or light spot, because the pieces would repeat it.
        lim = 3 * fine.std(axis=(0, 1))
        fine = np.clip(fine, -lim, lim)
        ramp = np.sin((np.arange(n) + 0.5) / n * np.pi) ** 2
        win = (ramp[:, None] * ramp[None])[..., None].astype(np.float32)
        out, power = np.zeros(a.shape, np.float32), np.zeros(a.shape[:2] + (1,), np.float32)
        rng = np.random.default_rng(3)
        for y in range(self.top, self.low - n, half):
            for x in range(0, SIZE - half, half):
                v, u = rng.integers(0, self.side - n, 2)
                m = min(n, SIZE - x)
                out[y : y + n, x : x + m] += fine[v : v + n, u : u + m] * win[:, :m]
                power[y : y + n, x : x + m] += win[:, :m] ** 2
        # Pieces that do not match cancel each other out a little. Dividing by the root of the power keeps the strength.
        return out / np.sqrt(np.maximum(power, 1e-6))


def clean(face: Path, out: Path, gender: str, factor=(1.0, 1.0, 1.0)) -> Path:
    """Writes new `face_color`, `face_normal`, `face_cavity` and `face_rough` pictures to `out`.

    `factor` is what the engine multiplies the body's colour by, divided by the same for the head. The engine
    multiplies the stored colours, not linear light.
    """
    names = ("color", "normal", "cavity", "rough")
    body = c.HERO / "textures" / c.PREFIX[gender]
    note = out / "neck_band.txt"
    seen = [face / f"face_{n}.png" for n in names] + [body / f"body_{n}.png" for n in ("color", "rm", "normal")] + [Path(__file__)]
    mark = repr([(str(p), p.stat().st_mtime_ns, p.stat().st_size) for p in seen if p.is_file()] + [[round(float(x), 4) for x in factor]])
    if note.is_file() and note.read_text(encoding="utf8") == mark:
        return out
    out.mkdir(parents=True, exist_ok=True)
    note.unlink(missing_ok=True)
    height, way = places(gender)
    # Only the rows around the neck matter, so all of the work below leaves out the others.
    used = np.nonzero((height < GONE + 60).any(1))[0]
    rows = slice(max(int(used[0]) - 160, 0), min(int(used[-1]) + 160, SIZE))
    height, way = height[rows], way[rows]
    band = height < GONE
    h, w = np.maximum(height[band], 0), way[band]
    new = 1 - c.smoothstep(FULL, GONE, h)[:, None]
    near = 1 - c.smoothstep(2.0, FULL + 4, h)[:, None]

    def load(p: Path) -> tuple[np.ndarray, np.ndarray]:
        """The whole picture, and its rows around the neck with values from 0 to 255."""
        a = np.asarray(Image.open(p))
        a = a[..., None] if a.ndim == 2 else a[..., :3]
        if a.dtype != np.uint8:
            a = np.clip(a / 257.0 + 0.5, 0, 255).astype(np.uint8) if a.max() > 255 else a.astype(np.uint8)
        if a.shape[0] != SIZE:
            a = cv2.resize(a, (SIZE, SIZE), interpolation=cv2.INTER_LINEAR)
            a = a[..., None] if a.ndim == 2 else a
        return a, a[rows].astype(np.float32)

    def own(a: np.ndarray) -> np.ndarray:
        """The mean value of the neck just above the band, for each direction. Medians keep single hairs out."""
        m = (height > OWN[0]) & (height < OWN[1])
        k = np.clip(((way[m] + np.pi) / (2 * np.pi) * BINS).astype(int), 0, BINS - 1)
        o = np.argsort(k)
        parts = np.split(a[m][o], np.searchsorted(k[o], np.arange(1, BINS)))
        t = np.array([np.median(p, 0) if len(p) else np.full(a.shape[2], np.nan) for p in parts], np.float64)
        x = np.arange(BINS)
        if a.shape[2] == 3:
            # Hair that reaches down the nape is not the colour of the neck.
            light = t.mean(1)
            t[light < 0.85 * np.nanmedian(light)] = np.nan
        for i in range(t.shape[1]):
            ok = np.isfinite(t[:, i])
            t[:, i] = np.interp(x, x[ok], t[ok, i], period=BINS)
        return around(t, 9)

    writer, open_ = ThreadPoolExecutor(4), []

    def write(whole: np.ndarray, part: np.ndarray, name: str) -> None:
        a = np.concatenate([whole[: rows.start], np.clip(part + 0.5, 0, 255).astype(np.uint8), whole[rows.stop :]])
        open_.append(writer.submit(c.save_picture, out / f"face_{name}.png", a))

    lod = np.load(c.WORK / "mhr_v122/lod1.npz")
    b = c.body(gender)
    corners = b["v"][b["f"][~b["head_faces"]]]
    by_ring = np.linalg.norm(corners.mean(1) - b["v"][b["loop"]].mean(0), axis=1) < 0.09
    corners, uv = corners[by_ring], lod["texcoords"][lod["texcoord_faces"]][~b["head_faces"]][by_ring]
    wide = coarser(height, corners, uv)

    def grown(a: np.ndarray) -> np.ndarray:
        """The grain of the band. Towards the ring it loses what the body's coarser pictures cannot show."""
        fine = grain.detail(a, 8)
        return fine[band] * (1 - near) + as_coarse(fine, wide)[band] * near

    whole_normal, normal = load(face / "face_normal.png")
    whole, color = load(face / "face_color.png")
    grain = Grain(height, normal[..., 0], [color.mean(-1), load(face / "face_rough.png")[1][..., 0]])
    rm = np.asarray(Image.open(body / "body_rm.png").convert("RGBA"))

    ring = ring_colours(gender, np.asarray(Image.open(body / "body_color.png").convert("RGB"))) * np.asarray(factor)
    flat = look_up(ring, w) * near + look_up(own(color), w) * (1 - near)
    jump = float(np.abs(own(color).mean(0) - ring.mean(0)).max())
    color[band] = color[band] * (1 - new) + (flat + grown(color)) * new
    write(whole, color, "color")

    # The relief of the band is grain alone. At the ring it is as strong as the body's.
    bn = np.asarray(Image.open(body / "body_normal.png").convert("RGB")).astype(np.float32) if (body / "body_normal.png").is_file() else None
    fine = coarse = grain.detail(normal, 8)[..., :2]
    much = 1.0
    if bn is not None:
        coarse = as_coarse(fine, wide)
        # The body is read at the size it has in the game, and its waves are as long as those of the head's grain.
        bn = cv2.resize(bn, (BODY, BODY), interpolation=cv2.INTER_AREA)
        at = np.clip((uv.reshape(-1, 2) * BODY).astype(int), 40, BODY - 41)
        there = np.concatenate([(lambda p: (p - cv2.GaussianBlur(p, (0, 0), 8 / wide)).reshape(-1, 3))(bn[y - 40 : y + 40, x - 40 : x + 40]) for x, y in at[::6]])
        much = float(np.clip(there[:, :2].std() / max(float(coarse[band].std()), 1e-3), 0.2, 3.0))
    n = normal[band, :2] - 127.5
    n = n * (1 - new) + (fine[band] * (1 - near) + coarse[band] * much * near) * new
    z = np.sqrt(np.maximum(1 - (n / 127.5).__pow__(2).sum(1), 0.01))
    normal[band] = np.c_[n + 127.5, z * 127.5 + 127.5]
    write(whole_normal, normal, "normal")

    for name, channel in (("cavity", 2), ("rough", 0)):
        whole, a = (x[..., :1] for x in load(face / f"face_{name}.png"))
        r = ring_colours(gender, rm[..., channel])
        flat = look_up(r, w) * near + look_up(own(a), w) * (1 - near)
        a[band] = a[band] * (1 - new) + (flat + grown(a)) * new
        write(whole, a, name)
    for w in open_:
        w.result()
    writer.shutdown()
    note.write_text(mark, encoding="utf8")
    print(f"{face.name}: neck cleaned, patch at {grain.x} {grain.y}, body {wide:.1f} times coarser, coarse grain of the body {much:.2f} times the head's, colours were {jump:.1f} steps apart", flush=True)
    return out


if __name__ == "__main__":
    import sys

    for g in sys.argv[1:] or c.GENDERS:
        clean(c.HERO / "textures" / c.PREFIX[g], c.HERO / "textures" / "neck" / c.PREFIX[g], g)
