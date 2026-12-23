"""Drafts an outfit file for one gender from the finished file of the other gender.

    python transfer.py e_m e_f pfbem pfbe01          writes outfits/e_f.json as a draft
    python transfer.py --test h_m h_f                compares such a draft with the finished file h_f.json

The originals of man and woman show the same clothes, but their parts lie at other places. So each chart of the first original is bent
until its colours and borders lie on the chart of the other one. First the whole chart is bent smoothly, from large steps to small ones.
Then each part looks for the best place around its new place. The outlines and the details of the outfit file make the same moves.

The result is a draft. Large plates usually lie within a few millimetres of the right place. Small parts, and parts that only one
gender has, need a look. This command draws all outlines with their names over the charts of the original:

    python transfer.py --draw e_f <folder> [charts]
"""
from __future__ import annotations

import json
import sys
from copy import deepcopy

import numpy as np

import charts
import fine
import originals
import outfit_file
import parts
import regions
from common import core, say

CELL = 1.0 / 600                 # metres for each cell of the grids
OVER = 0.05                      # metres that a grid goes on beyond a closed limb
STEPS = (24, 400), (12, 400), (6, 300), (3, 300)          # cells between the handles of the bending, and rounds


class Field:
    """One chart of an original as an even grid of colours and borders. `u` and `t` are the chart places of its columns and rows."""

    def __init__(self, ch, values, like: "Field | None" = None) -> None:
        plain = ch.limb in charts.VIEW
        (lo_u, lo_t), (hi_u, hi_t) = ch.low
        self.ch, self.half = ch, ch.limb in ("trunk", "top")
        k = np.array([ch.length, ch.length]) if plain else np.array([np.radians(1) * ch.radius, ch.length / 100])
        if like is None:
            du, dt = CELL / k
            more = 0 if plain else OVER / k[0]
            self.u = np.arange(lo_u - (more if ch.limb != "top" else OVER / k[0]), hi_u + more + du, du)
            self.t = np.arange(lo_t, hi_t + dt, dt)
        else:
            self.u, self.t = like.u, like.t
        i = np.nonzero(ch.on & ((ch.u >= 0) if self.half else True))[0]
        p, v = ch.metres(ch.u[i], ch.t[i]), values[i]
        turn = 0 if plain else 2 * np.pi * ch.radius
        if self.half:
            # Only one half is looked at. It goes on beyond the middle line as its own mirror image.
            m = p * [-1, 1]
            p, v = np.concatenate([p, m] + ([m + [turn, 0]] if turn else [])), np.concatenate([v] * (3 if turn else 2))
        elif turn:
            p, v = np.concatenate([p, p + [turn, 0], p - [turn, 0]]), np.concatenate([v] * 3)
        uu, tt = np.meshgrid(self.u, self.t)
        d, k = core.B.cKDTree(p).query(ch.metres(uu.ravel(), tt.ravel()), k=4)
        q = 1 / (d + 1e-4) ** 2
        self.v = (v[k] * (q / q.sum(1, keepdims=True))[..., None]).sum(1).reshape(*uu.shape, -1).astype(np.float32)
        self.on = (d[:, 0] < 0.012).reshape(uu.shape).astype(np.float32)

    def cells(self, q) -> np.ndarray:
        """Chart places as columns and rows of the grid."""
        q = np.asarray(q, float)
        return np.stack([(q[:, 0] - self.u[0]) / (self.u[1] - self.u[0]), (q[:, 1] - self.t[0]) / (self.t[1] - self.t[0])], 1)

    def places(self, c) -> np.ndarray:
        return np.stack([self.u[0] + c[:, 0] * (self.u[1] - self.u[0]), self.t[0] + c[:, 1] * (self.t[1] - self.t[0])], 1)


def soft(x, m, r: int):
    """A picture without details smaller than `r` cells. Empty places do not count."""
    import torch
    import torch.nn.functional as F

    k = torch.exp(-torch.arange(-3 * r, 3 * r + 1, device=x.device, dtype=torch.float32) ** 2 / (2 * r * r))
    k = k / k.sum()

    def go(z):
        c = z.shape[1]
        z = F.conv2d(F.pad(z, (3 * r, 3 * r, 0, 0), "replicate"), k.view(1, 1, 1, -1).expand(c, 1, 1, -1), groups=c)
        return F.conv2d(F.pad(z, (0, 0, 3 * r, 3 * r), "replicate"), k.view(1, 1, -1, 1).expand(c, 1, -1, 1), groups=c)

    return go(x * m) / (go(m) + 1e-3)


def read(b, at):
    """The picture `b` at places in cells."""
    import torch
    import torch.nn.functional as F

    h, w = b.shape[2:]
    g = torch.stack([2 * at[..., 0] / (w - 1) - 1, 2 * at[..., 1] / (h - 1) - 1], -1)
    return F.grid_sample(b, g.view(1, -1, 1, 2) if g.dim() == 2 else g[None], align_corners=True, padding_mode="border")


def tensors(*fields):
    import torch

    dev = "cuda" if torch.cuda.is_available() else "cpu"
    return [x for a in fields for x in (torch.as_tensor(a.v, device=dev).permute(2, 0, 1)[None], torch.as_tensor(a.on, device=dev)[None, None])]


def bend(old: Field, new: Field, stiff: float = 1.0) -> np.ndarray:
    """For each cell of the old chart the way in cells to the same thing on the new chart."""
    import torch
    import torch.nn.functional as F

    a, am, b, bm = tensors(old, new)
    h, w = a.shape[2:]
    ys, xs = torch.meshgrid(torch.arange(h, device=a.device, dtype=torch.float32), torch.arange(w, device=a.device, dtype=torch.float32), indexing="ij")
    way = torch.zeros(1, 2, h, w, device=a.device)
    for step, rounds in STEPS:
        r = max(step // 3, 1)
        a1, b1 = soft(a, am, r), soft(b, bm, r)
        c = torch.zeros(1, 2, h // step + 3, w // step + 3, device=a.device, requires_grad=True)
        opt = torch.optim.Adam([c], lr=0.08 * step)
        base = way.detach()
        for _ in range(rounds):
            q = base + F.interpolate(c, (h, w), mode="bicubic", align_corners=True)
            at = torch.stack([xs + q[0, 0], ys + q[0, 1]], -1)
            m = am * read(bm, at)
            e = (torch.sqrt(((read(b1, at) - a1) ** 2).sum(1, keepdim=True) + 1e-2) * m).sum() / m.sum()
            gx, gy = q[..., 1:] - q[..., :-1], q[..., 1:, :] - q[..., :-1, :]
            hx, hy = gx[..., 1:] - gx[..., :-1], gy[..., 1:, :] - gy[..., :-1, :]
            loss = e + stiff * (0.6 * ((gx**2).mean() + (gy**2).mean()) + 6 * ((hx**2).mean() + (hy**2).mean()))
            opt.zero_grad(); loss.backward(); opt.step()
        way = q.detach()
    return way[0].cpu().numpy()


def follow(way: np.ndarray, c: np.ndarray) -> np.ndarray:
    """Where places in cells go."""
    from scipy.ndimage import map_coordinates

    return c + np.stack([map_coordinates(x, [c[:, 1], c[:, 0]], order=1, mode="nearest") for x in way], 1)


def search(old: Field, new: Field, way: np.ndarray, line: np.ndarray, reach: float = 0.024, dear: float = 0.25) -> tuple:
    """Looks around the new place of a part for the shift and the size with which it fits best. The answer is a middle, a shift and two sizes.
    `line` holds the outline in cells of the old chart."""
    import torch
    from matplotlib.path import Path

    a, am, b, bm = tensors(old, new)
    a1, b1 = soft(a, am, 1), soft(b, bm, 1)
    edge = 0.008 / CELL
    lo, hi = line.min(0) - edge, line.max(0) + edge
    n = np.maximum(((hi - lo) / max(1.0, np.sqrt(np.prod(hi - lo) / 2500))).astype(int), 4)
    x, y = (g.ravel() for g in np.meshgrid(np.linspace(lo[0], hi[0], n[0]), np.linspace(lo[1], hi[1], n[1])))
    p = np.stack([x, y], 1)
    # The places near the border of the part count most.
    inside = Path(line).contains_points(p, radius=edge) | Path(line).contains_points(p, radius=-edge)
    p = p[inside]
    to = follow(way, p)
    mid = follow(way, line).mean(0)
    T = lambda z: torch.as_tensor(z, dtype=torch.float32, device=a.device)  # noqa: E731
    want, there = read(a1, T(p))[0, :, :, 0], read(am, T(p))[0, 0, :, 0]
    best = (np.inf, None)
    s = np.arange(-reach, reach + 1e-6, 0.002) / CELL
    shifts = np.stack(np.meshgrid(s, s), -1).reshape(-1, 2)
    for kx in (0.8, 0.9, 1.0, 1.12, 1.25):
        for ky in (0.8, 0.9, 1.0, 1.12, 1.25):
            q = mid + (to - mid) * [kx, ky]
            at = T(q)[None] + T(shifts)[:, None]
            got = read(b1, at)[0]                                                    # channels x shifts x places
            m = there[None] * read(bm, at)[0, 0]
            e = (torch.sqrt(((got - want[:, None]) ** 2).sum(0) + 1e-2) * m).sum(1) / m.sum(1).clamp_min(1)
            e = e + 9 * (m.sum(1) < 0.6 * len(p))
            e = e + dear * (T(shifts).norm(dim=1) * CELL / reach) ** 2 + dear * (abs(np.log(kx)) + abs(np.log(ky)))
            k = int(e.argmin())
            if float(e[k]) < best[0]:
                best = float(e[k]), (mid, shifts[k], np.array([kx, ky]))
    return best[1]


def features(s, colour) -> np.ndarray:
    edge, c = regions.border(s, colour)
    return np.c_[c[:, 0] / 18, c[:, 1] / 9, c[:, 2] / 9, np.clip(edge, 0, 40) / 14]


class Mover:
    """Moves drawings from the charts of one original to the charts of another one."""

    def __init__(self, old: dict, new: dict, stiff: float = 1.0, near: bool = True) -> None:
        self.stiff, self.near, self.known, self.ways = stiff, near, {}, {}
        self.all = []
        for o in (old, new):
            s = fine.load(o["game"], o["model"], o["side"])
            self.all.append((charts.every(s, o["side"]), features(s, fine.at_points(s, originals.picture(o["game"], o["texture"])))))

    def chart(self, limb: str) -> tuple:
        if limb not in self.known:
            (ca, fa), (cb, fb) = self.all
            sign = 1
            a = Field(ca[limb, sign], fa)
            b = Field(cb[limb, sign], fb, a)
            self.known[limb] = a, b, bend(a, b, self.stiff)
        return self.known[limb]

    def go(self, limb: str, q, key: str | None = None, line=None) -> np.ndarray:
        """New places for the places `q` of a chart. With `key`, they also make the extra move of the part of this name. Its outline is `line`."""
        a, b, way = self.chart(limb)
        q = np.asarray(q, float)
        turn = np.zeros(len(q))
        if limb not in parts.FLAT:
            turn = np.round(q[:, 0] / 360) * 360
        x = follow(way, a.cells(q - np.c_[turn, 0 * turn]))
        if key and self.near:
            if (limb, key) not in self.ways and line is not None:
                z = np.asarray(line, float)
                if limb not in parts.FLAT and np.ptp(z[:, 0]) > 300:
                    self.ways[limb, key] = None                                     # a closed ring stays with the chart
                else:
                    z = z - ([np.round(z[:, 0].mean() / 360) * 360, 0] if limb not in parts.FLAT else [0, 0])
                    self.ways[limb, key] = search(a, b, way, a.cells(z))
            m = self.ways.get((limb, key))
            if m:
                x = m[0] + (x - m[0]) * m[2] + m[1]
        return b.places(x) + np.c_[turn, 0 * turn]


def tidy(limb: str, q, old) -> list:
    """Rounded numbers. Places on the middle line, and the ends of a closed ring, stay where they are."""
    out = []
    for (u, t), (u0, t0) in zip(q, old):
        if limb in ("trunk", "top") and (u0 <= 0 or limb == "trunk" and u0 >= 180) or limb not in parts.FLAT and abs(u0) >= 180:
            u = u0
        if abs(t0) >= 150:
            t = t0
        out.append([round(float(u), 1), round(float(t), 1)])
    return out


def draft(old: dict, new: dict, **options) -> dict:
    """The outfit `old` with all outlines and details moved to the original of `new`."""
    m = Mover(old, new, **options)
    o = deepcopy(old)
    form = {}
    for p in o["parts"]:
        for d in [p, *p.get("also", [])]:
            k = "outline" if "outline" in d else "line"
            line = d[k]
            ring = d["on"] not in parts.FLAT and np.ptp(np.array(line)[:, 0]) > 300
            key = None if k == "line" or ring or d is not p or p.get("kind") == "zone" else p["name"]
            form[p["name"], d["on"]] = key, line
            d[k] = tidy(d["on"], m.go(d["on"], line, key, line), line)
    where = {p["name"]: p["on"] for p in old["parts"]}
    for look in o.get("looks", []):
        for d in look.get("details", []):
            names = d["in"] if isinstance(d["in"], list) else [d["in"]]
            limb = d.get("on") or where.get(names[0])
            if limb is None:
                continue
            key = form.get((names[0], limb), (None, None))[0]
            for k in ("outline", "line"):
                if k in d:
                    d[k] = tidy(limb, m.go(limb, d[k], key), d[k])
            if "at" in d:
                d["at"] = tidy(limb, m.go(limb, [d["at"]], key), [d["at"]])[0]
    for k in ("neck",):
        if k in o:
            o[k] = tidy("trunk", m.go("trunk", o[k]), o[k])
            for a, b in zip(o[k], old[k]):
                a[0] = b[0]
    return {**o, **{k: v for k, v in new.items() if k not in ("parts", "looks")}}


def mask(field: Field, d: dict) -> np.ndarray:
    from matplotlib.path import Path

    uu, tt = np.meshgrid(field.u, field.t)
    m = np.zeros(uu.shape, bool)
    if "line" in d:
        return m
    for k in (0,) if d["on"] in parts.FLAT else (-360, 0, 360):
        m |= Path(d["outline"]).contains_points(np.c_[uu.ravel() + k, tt.ravel()]).reshape(uu.shape)
    return m & (field.on > 0)


def test(old: str, new: str, **options) -> float:
    a, b = outfit_file.load(old), outfit_file.load(new)
    got = draft(a, {k: b[k] for k in ("name", "game", "model", "side", "texture")}, **options)
    true, first = {p["name"]: p for p in b["parts"]}, {p["name"]: p for p in a["parts"]}
    s = fine.load(b["game"], b["model"], b["side"])
    ch, seen, rows = charts.every(s, b["side"]), {}, []
    for p in got["parts"]:
        q = true.get(p["name"])
        if not q or q["on"] != p["on"] or "outline" not in q or "outline" not in p or q["outline"] == first[p["name"]]["outline"]:
            continue
        f = seen.setdefault(p["on"], None) or Field(ch[p["on"], 1], np.zeros((len(s.v), 1)))
        seen[p["on"]] = f
        want = mask(f, q)
        share = [(want & x).sum() / max((want | x).sum(), 1) for x in (mask(f, first[p["name"]]), mask(f, p))]
        rows.append((p["name"], want.sum(), *share))
    n, size, before, after = (np.array(x) for x in zip(*rows))
    big = size > np.median(size)
    say(f"{old} to {new} {options}: {after.mean():.3f} of the outlines agree (with the man's numbers {before.mean():.3f}), large parts {after[big].mean():.3f}, small parts {after[~big].mean():.3f}, by area {(after * size).sum() / size.sum():.3f}")
    say("  " + " ".join(f"{x}:{q:.2f}" for x, q in zip(n, after)))
    return float(after.mean())


def draw(name: str, folder: str, limbs=()) -> None:
    """The outlines of an outfit file over the charts of its original, one picture for each chart."""
    from pathlib import Path as Folder

    from PIL import Image, ImageFont

    o = outfit_file.load(name)
    s = fine.load(o["game"], o["model"], o["side"])
    colour, every = fine.at_points(s, originals.picture(o["game"], o["texture"])), charts.every(s, o["side"])
    font = ImageFont.truetype("arial.ttf", 14)
    inks = (255, 80, 80), (80, 255, 80), (90, 140, 255), (255, 120, 255), (255, 170, 60), (120, 255, 255)
    Folder(folder).mkdir(parents=True, exist_ok=True)
    for (limb, sign), ch in every.items():
        if sign < 0 or limbs and limb not in limbs:
            continue
        mine = [(p["name"], d) for p in o["parts"] for d in [p, *p.get("also", [])] if d["on"] == limb]

        def put(at, d, mine=mine, ch=ch):
            for i, (n, q) in enumerate(mine):
                line = np.array(q.get("outline") or q["line"], float)
                x, y = at(line[:, 0], line[:, 1])
                dots = list(zip(x.tolist(), y.tolist()))
                d.line(dots + dots[:1] if "outline" in q else dots, fill=inks[i % 6] + (255,), width=3)
                d.text((float(np.clip(x.mean(), 40, d.im.size[0] - 40)), float(np.clip(y.mean(), 10, d.im.size[1] - 10))), n, fill=inks[i % 6], font=font, anchor="mm", stroke_width=2, stroke_fill=(0, 0, 0))

        if mine:
            Image.fromarray(charts.picture(s, colour, ch, 1700 if limb == "trunk" else 1100, put)).save(f"{folder}/{name}_{limb}.png")
    say(f"{name}: the drawings are in {folder}")


if __name__ == "__main__":
    if sys.argv[1] == "--draw":
        draw(sys.argv[2], sys.argv[3], sys.argv[4:])
    elif sys.argv[1] == "--test":
        test(*sys.argv[2:4], **({"stiff": float(sys.argv[4]), "near": sys.argv[5] == "1"} if len(sys.argv) > 5 else {}))
    else:
        old, new, model, texture = sys.argv[1:5]
        a = outfit_file.load(old)
        o = draft(a, {"side": new[-1], "model": model, "texture": texture})
        for look in o.get("looks", []):
            look["texture"] = look["texture"].replace(a["texture"][:4], texture[:4])
        path = outfit_file.FOLDER / f"{new}.json"
        if path.is_file():
            raise SystemExit(f"{path} is there already")
        path.write_text(json.dumps(o), encoding="utf-8", newline="\n")
        say(f"wrote the draft {path}")
