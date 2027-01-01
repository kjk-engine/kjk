"""Paints the picture of the strands: colour, coverage, depth and direction of every hair.

Each card holds locks, each lock holds smaller locks, and each of those holds single hairs. Every hair is a curve with a
height, and the highest hair covers the ones under it. The gaps between the locks are deep, so they get little light.

The picture has two rows. The root of a strand is at the lower edge of its row and the tip at the upper edge.
"""
from __future__ import annotations

from pathlib import Path

import cv2
import numpy as np
import torch
import torch.nn.functional as F
from PIL import Image

SIZE = 4096
ROW = SIZE // 2
FINE = 3  # The hairs are drawn this many times finer across, and then averaged.
DEVICE = "cuda" if torch.cuda.is_available() else "cpu"
GUTTER = 5

# name: (row, first column, last column, width in mm, length in mm, settings). Columns from 3277 on belong to the loose part.
CARDS: dict[str, tuple] = {}


def _cards() -> None:
    for row in (0, 1):
        CARDS[f"shell{row}"] = (row, 0, 1088, 136, 200, dict(locks=17, solid=True, seed=row))
    kinds = [("root", 0, dict(locks=4, start=0.06, end=0.16, narrow=0.62)), ("free", 1, dict(locks=4, start=0.20, end=0.24, narrow=0.62))]
    for name, row, o in kinds:
        for k in range(7):
            a = 1092 + 312 * k
            more = dict(o, seed=10 + 10 * row + k)
            if k >= 5:  # thin pieces of two or three strands
                more.update(locks=3, share=0.34, loose=0.10, end=0.36, narrow=0.45)
            elif k >= 3:
                more.update(locks=5, share=0.72, loose=0.06, end=0.28)
            CARDS[f"{name}{k}"] = (row, a, a + 312, 34, 190, more)
    # Loose hairs. The skin shows between them, so each hair is alone.
    for k in range(2):
        CARDS[f"edge{k}"] = (0, 3282 + 200 * k, 3482 + 200 * k, 11, 34, dict(singles=30 - 6 * k, start=0.42, end=0.30, bend=0.9, width=0.105, seed=40 + k))
    CARDS["lock0"] = (0, 3684, 3884, 9, 200, dict(singles=46, start=0.05, end=0.42, bend=1.1, width=0.15, narrow=0.30, seed=43))
    CARDS["lock1"] = (0, 3884, 4090, 9, 200, dict(singles=20, start=0.07, end=0.45, bend=1.7, width=0.14, narrow=0.42, seed=44))
    CARDS["baby"] = (1, 3922, 4080, 7, 26, dict(singles=11, start=0.30, end=0.50, bend=1.5, width=0.075, tone=1.12, seed=54))
    for k, n in enumerate((1, 2, 3, 4)):
        CARDS[f"fly{k}"] = (1, 3282 + 160 * k, 3440 + 160 * k, 7, 70, dict(singles=n, start=0.10, end=0.45, bend=1.9, width=0.21, seed=50 + k))


_cards()
SHELLS = [n for n in CARDS if n.startswith("shell")]


def curve_basis(knots: int, rows: int) -> torch.Tensor:
    """The weights of `knots` evenly spaced numbers in a smooth curve with `rows` places."""
    t = torch.linspace(0, knots - 3 - 1e-4, rows, device=DEVICE)
    i = t.floor().long()
    x = t - i
    w = torch.stack([(1 - x) ** 3, 3 * x**3 - 6 * x**2 + 4, -3 * x**3 + 3 * x**2 + 3 * x + 1, x**3], 1) / 6
    return torch.zeros(rows, knots, device=DEVICE).scatter_(1, i[:, None] + torch.arange(4, device=DEVICE), w)


class Rand:
    def __init__(self, seed: int) -> None:
        self.g = torch.Generator(DEVICE).manual_seed(9000 + seed)

    def flat(self, *shape) -> torch.Tensor:
        return torch.rand(*shape, generator=self.g, device=DEVICE)

    def bell(self, *shape) -> torch.Tensor:
        return torch.randn(*shape, generator=self.g, device=DEVICE)

    def wander(self, n: int, knots: int, rows: int) -> torch.Tensor:
        """`n` smooth random curves around zero, one in each column."""
        return curve_basis(knots, rows) @ self.bell(knots, n) * 1.4


def ramp(a: float, b: float, x):
    t = ((x - a) / (b - a)).clamp(0, 1)
    return t * t * (3 - 2 * t)


def hairs(r: Rand, rows: int, width: float, o: dict) -> dict:
    """The place, height and look of every hair of a card in millimetres. Curves have one row for each picture row."""
    v = ((torch.arange(rows, device=DEVICE) + 0.5) / rows)[:, None]
    start, end = o.get("start", 0.0), o.get("end", 0.0)
    if "singles" in o:
        n = o["singles"]
        edge = 0.9 if n > 1 else width / 2
        x0 = edge + (width - 2 * edge) * ((torch.arange(n, device=DEVICE) + 0.5 + 0.8 * (r.flat(n) - 0.5)) / n)
        pull = 1 - (1 - o.get("narrow", 0.8)) * ramp(0.0, 0.9, v)
        x = width / 2 + (x0 - width / 2) * pull + o["bend"] * (r.wander(n, 5, rows) * 0.42 + 0.12 * r.wander(n, 10, rows)) * ramp(0, 0.5, v)
        s0, s1 = start * r.flat(n) ** 1.3, 1 - end * r.flat(n)
        size = o["width"] * (0.75 + 0.5 * r.flat(n)) / 2
        return dict(x=x, z=r.flat(n)[None] + 0 * x, s0=s0, s1=s1, size=size, tone=(o.get("tone", 0.88) + o.get("mix", 0.10) * r.bell(n)).clamp(min=0.15), warm=0.6 * r.bell(n), v=v, tip=0.35)
    locks = o["locks"]
    solid = o.get("solid", False)
    pitch = width / locks
    lx = (torch.arange(locks, device=DEVICE) + 0.5 + 0.55 * (r.flat(locks) - 0.5)) * pitch
    lw = pitch * (0.50 + 0.42 * r.flat(locks)) * (1.12 if solid else 0.86)
    lz = 1.5 * r.flat(locks)
    streak = o.get("streak", 0.0)
    ltone, lend = (0.03 + 0.12 * streak) * r.bell(locks), r.flat(locks)
    lwander = r.wander(locks, 6, rows)
    subs = 5
    ns = locks * subs
    sl = torch.arange(locks, device=DEVICE).repeat_interleave(subs)
    so = ((torch.arange(ns, device=DEVICE) % subs + 0.5) / subs * 2 - 1) * 0.86 + 0.30 * (r.flat(ns) - 0.5)
    sw = lw[sl] / subs * (0.9 + 1.1 * r.flat(ns))
    swander, sz, sbell = r.wander(ns, 7, rows), r.flat(ns), r.bell(ns).clamp(-1.8, 1.8)
    stone = (0.025 + 0.16 * streak) * sbell
    each = max(int(o.get("share", 1.0) * width / ns / 0.15 * 3.1), 2)
    n = ns * each
    hs = torch.arange(ns, device=DEVICE).repeat_interleave(each)
    ho = (r.bell(n) * 0.52).clamp(-1.25, 1.25)
    hl = sl[hs]
    # At the root the hairs stand evenly side by side. Farther along they gather in their locks.
    even = torch.arange(n, device=DEVICE)[torch.argsort(torch.argsort(lx[hl] + lw[hl] * so[hs] + sw[hs] * ho))].float()
    even = (even + 0.5) / n * width * (1 if solid else 0.90) + (0 if solid else 0.05 * width)
    gather = ramp(0.0, 0.30, v)
    narrow = 1 if solid else 1 - (1 - o.get("narrow", 0.7)) * ramp(0.35, 1.0, v)
    lock_x = lx + pitch * 0.30 * lwander * ramp(0, 0.4, v)
    lock_x = width / 2 + (lock_x - width / 2) * (1 if solid else 1 - 0.30 * ramp(0.2, 1.0, v))
    w = lw * narrow * (1 + 0.16 * r.wander(locks, 6, rows))
    side = so[None, :] + 0.20 * swander
    x = lock_x[:, hl] + w[:, hl] * side[:, hs] + sw[hs] * narrow * ho * (0.72 + 0.28 * torch.cos(6 * v + ho * 3))
    x = x * gather + even * (1 - gather) + 0.10 * r.wander(n, 9, rows) * ramp(0, 0.15, v)
    z = lz[hl] + 0.62 * lw[hl] * (1 - side[:, hs] ** 2) + 0.55 * sw[hs] * (1 - ho**2) + 0.5 * sz[hs] + 0.22 * r.flat(n)
    z = z + 0.35 * r.wander(ns, 6, rows)[:, hs]
    z = z * (0.35 + 0.65 * gather)
    # Hairs that lie side by side share a tone in wisps of a third of a millimetre. The wisps differ only a little, or the hair looks striped.
    wisp = torch.argsort(torch.argsort(ho + 10.0 * hs)) // 3
    wtone = r.bell(int(wisp.max()) + 1)
    tone = 1 + ltone[hl] + stone[hs] + 0.085 * wtone[wisp] + 0.08 * r.bell(n)
    if streak:  # Each small lock is also lighter in some places along its way and darker in others.
        tone = (tone + 0.11 * streak * r.wander(ns, 6, rows)[:, hs]).clamp(min=0.36)
    away = r.flat(n) < o.get("loose", 0.035)
    # A few hairs leave their lock and cross over the others.
    x = x + away * (0.55 * pitch * r.wander(n, 5, rows)) * ramp(0.05, 0.35, v)
    z = z + away * 1.3
    if solid:
        s0, s1 = torch.zeros(n, device=DEVICE), torch.ones(n, device=DEVICE)
    else:
        s0 = start * r.flat(n)
        s1 = 1 - end * (0.42 * lend[hl] + 0.58 * r.flat(n) ** 1.6)
    size = (0.052 + 0.042 * r.flat(n)) * (1 - 0.25 * away.float())
    if not solid:
        inside = (x > 0.5) & (x < width - 0.5)
        size = size * inside
    number = 0.5 + 0.12 * wtone[wisp] + 0.10 * r.bell(n) + 0.03 * (ltone / (0.03 + 0.12 * streak))[hl] + 0.16 * streak * sbell[hs]
    return dict(x=x, z=z, s0=s0, s1=s1, size=size, tone=tone, warm=r.bell(n), number=number, v=v, tip=0.45)


def draw(card: tuple) -> np.ndarray:
    """One card of the list `CARDS`: red, green, blue, coverage, roughness, strand number, openness, place on the strand, and the direction."""
    row, a, b, width, length, o = card
    r = Rand(o["seed"])
    rows, px = ROW, b - a
    h = hairs(r, rows, width, o)
    solid, single = o.get("solid", False), "singles" in o
    scale = px * FINE / width
    n = h["x"].shape[1]
    s = ((h["v"] - h["s0"]) / (h["s1"] - h["s0"])).clamp(0, 1)
    on = (h["v"] >= h["s0"]) & (h["v"] <= h["s1"])
    if solid:
        on[:] = True
    thin = torch.minimum(s / 0.02, torch.ones_like(s)) * (1 - (1 - h["tip"] * 0.4) * ramp(0.72, 1.0, s))
    size = h["size"] * thin * scale
    lean = torch.gradient(h["x"], dim=0)[0] * rows / length  # mm across for each mm along
    x = h["x"] * scale
    tall = px * FINE
    seen = torch.full((rows * tall,), -1, device=DEVICE, dtype=torch.int64)
    key = ((h["z"] + 8).clamp(0, 60) * 4096).long() * 2**26
    # Each hair keeps a width of one fine texel, or it would break up into dots.
    reach = int(np.ceil(float(size.max()))) + 1
    line = (torch.arange(rows, device=DEVICE) * tall)[:, None]
    ident = torch.arange(rows * n, device=DEVICE).view(rows, n)
    for d in range(-reach, reach + 1):
        k = x.round() + d
        hit = on & ((k - x).abs() <= size.clamp(min=0.5)) & (size > 0)
        if solid:
            k = k % tall
        hit &= (k >= GUTTER * FINE * (not solid)) & (k < tall - GUTTER * FINE * (not solid))
        seen.scatter_reduce_(0, (line + k.long())[hit], (key + ident)[hit], "amax")
    got = seen >= 0
    who = torch.where(got, seen % 2**26, 0)
    hair = who % n
    take = lambda q: q.reshape(-1)[who]  # noqa: E731
    here = torch.arange(rows * tall, device=DEVICE) % tall
    off = (here - take(x.contiguous()) + tall / 2) % tall - tall / 2 if solid else here - take(x.contiguous())
    across = (off / take(size.contiguous()).clamp(min=0.5)).clamp(-1, 1)
    z = torch.where(got, take(h["z"].contiguous()), torch.zeros_like(across))
    # The gaps between the locks lie deeper than the hairs around them, so less light gets in.
    zz = z.view(1, 1, rows, tall)
    near = int(0.8 * scale) // 2 * 2 + 1
    top = F.max_pool2d(zz, (1, near), 1, (0, near // 2))
    top = F.avg_pool2d(F.pad(top, (near // 2,) * 2 + (6, 6), mode="replicate"), (13, near), 1)
    opened = torch.exp(-((top - zz).clamp(min=0) - 0.25).clamp(min=0) / 1.40).view(-1)
    if single:
        opened = torch.ones_like(opened)
    tone = (h["tone"][hair] if h["tone"].dim() == 1 else take(h["tone"].contiguous())) * (1 + 0.05 * torch.sin(9 * take(s) + h["warm"][hair] * 3)) * (1 - 0.30 * across**2)
    warm = h["warm"][hair]
    colour = torch.stack([tone, tone * (0.805 - 0.010 * warm), tone * (0.670 - 0.014 * warm)], 1) * 109
    number = (h["number"][hair] if "number" in h else 0.5 + 0.25 * torch.sin(hair * 12.9898)).clamp(0, 1) * 255
    place = take(s) if not o.get("start", 0) > 0.1 or single else 0.35 + 0.65 * take(s)
    lean = take(lean)
    steep = torch.sqrt(1 + lean * lean)
    data = torch.stack([colour[:, 0], colour[:, 1], colour[:, 2], got * 255.0, 128 + 22 * (torch.sin(hair * 78.233) * 0.5), number,
                        30 + 225 * opened, place * 255, 127.5 + 127.5 * lean / steep, 127.5 - 127.5 / steep], 1)
    if solid:
        # Nothing shows through the lowest layer. Its gaps are dark hair.
        dark = torch.tensor([58, 46, 38, 255, 140, 90, 30, 0, 127.5, 0], device=DEVICE, dtype=data.dtype).repeat(len(data), 1)
        dark[:, 7] = (torch.arange(rows, device=DEVICE) / rows * 255).repeat_interleave(tall)
        data = torch.where(got[:, None], data, dark)
        got = torch.ones_like(got)
    # Averages only over the texels with hair, so that no background colour gets into the edges.
    weight = got.float()[:, None]
    grid = lambda q: F.avg_pool2d(q.view(rows, tall, -1).permute(2, 0, 1)[None], (1, FINE))[0].permute(1, 2, 0)  # noqa: E731
    cover = grid(weight)
    out = grid(data * weight) / cover.clamp(min=1e-4)
    out[..., 3] = cover[..., 0] * 255
    out = out.cpu().numpy()
    gap = out[..., 3] < 1
    if gap.any():
        _, labels = cv2.distanceTransformWithLabels(gap.astype("uint8"), cv2.DIST_L2, 5, labelType=cv2.DIST_LABEL_PIXEL)
        alpha = out[..., 3].copy()
        out[gap] = out[~gap][labels[gap] - 1]
        out[..., 3] = np.where(gap, 0, alpha)
    return out


def make(folder: Path, tint=(1.0, 1.0, 1.0), cards=None, size=SIZE, streak=0.0) -> None:
    """Writes `hair.png`, `hair_rm.png` and `hair_n.png`. `tint` changes the colour of the hair, which is a neutral brown without it.

    `cards` is another list like `CARDS`, and `size` is the width of the finished pictures. With `streak` 1 the small locks, which are
    about 2 millimetres wide, clearly differ in brightness and shine. Without it the hair has one even colour."""
    cards = CARDS if cards is None else cards
    sheet = np.zeros((SIZE, SIZE, 10), np.float32)
    sheet[..., :3], sheet[..., 4:] = (70, 56, 46), (128, 128, 200, 128, 127.5, 0)
    for card in cards.values():
        row, a, b = card[:3]
        sheet[row * ROW : (row + 1) * ROW, a:b] = draw((*card[:5], dict(card[5], streak=streak)))
    sheet[..., :3] *= tint
    # The rows meet in the middle. A clear seam keeps the tips of one row out of the roots of the other.
    for name, (row, a, b, *_) in cards.items():
        if name not in SHELLS:
            sheet[row * ROW : row * ROW + 2, a:b, 3] = sheet[(row + 1) * ROW - 2 : (row + 1) * ROW, a:b, 3] = 0
    if size != SIZE:
        # The colour of a smaller texel is the average of the hairs in it, without the empty places between them.
        k = SIZE // size
        cover = sheet[..., 3:4].reshape(size, k, size, k, 1).mean((1, 3))
        weight = sheet[..., 3:4] + 1e-3
        small = (sheet * weight).reshape(size, k, size, k, 10).mean((1, 3)) / weight.reshape(size, k, size, k, 1).mean((1, 3))
        small[..., 3:4] = cover
        sheet = small
    out = np.clip(sheet[::-1] + 0.5, 0, 255).astype(np.uint8)
    for name, k in (("hair", [0, 1, 2, 3]), ("hair_rm", [4, 5, 6, 7])):
        Image.fromarray(out[..., k]).save(folder / f"{name}.png", compress_level=1)
    flat = np.full((size, size), 128, np.uint8)
    Image.fromarray(np.dstack([out[..., 8], out[..., 9], flat])).save(folder / "hair_n.png", compress_level=1)


def place(name: str, u, t, cards=None):
    """The texture coordinates of a card. `u` runs across it and `t` from the root to the tip, both from 0 to 1."""
    row, a, b, *_ = (cards or CARDS)[name]
    edge = 0.5 if name in SHELLS else 1.0
    u = (a + edge + np.clip(u, 0, 1) * (b - a - 2 * edge)) / SIZE
    v = (row * ROW + 1.5 + np.clip(t, 0, 1) * (ROW - 3)) / SIZE
    return np.stack(np.broadcast_arrays(u, v), -1)


if __name__ == "__main__":
    import sys

    make(Path(sys.argv[1]), *[tuple(float(x) for x in a.split(",")) for a in sys.argv[2:3]])
