"""Makes the pictures of an outfit: colour, normal map, and the map of roughness, metal and hollows.

    python maps.py h_m [look]

It writes build/<name>/maps/<look>/<level>_{colour,rm,normal,glow}.png. The files have the pictures' first row at the top,
and green points up in the normal map. The export turns green around, because the game wants it to point down.

The details of a look stand in the outfit's .json file, in the numbers of the charts and in millimetres:

    {"in": "chest", "do": "groove", "line": [[0, 97], [0, 70]], "width": 2.5, "depth": 1.2}

`in` names a part, or "suit" together with "on" and the name of a limb. `outline` draws a closed line and `line` an open one.
`inset` draws a line that runs inside the edge of the part all around, at this distance. A detail of a part that both sides of the
body have is drawn on both, unless `side` is "l" or "r".

    groove   an engraved line; a depth below 0 raises it
    step     the inside of an outline is raised by `height`; it can get another `material`
    slot     a deep black hole
    bolt     a round head at the place `at`, with the diameter `size`
    ribs     waves with the distance `pitch` inside an outline, or on the whole part; `way` is u or t
    lamp     a small light of the colour `glow`
    paint    the inside gets another colour
    stitch   a line of stitches
"""
from __future__ import annotations

import sys
import time

import numpy as np
import torch
from PIL import Image

import materials
import outlines
import parts as pt
from canvas import DEV, Canvas, Dots, T, distance, ramp, spread, unit
from common import BUILD, say

SIZES = {0: (2048, 1024), 1: (1024, 512), 2: (512, 0)}      # the colour and the other maps of each detail level
FINER = 2                # Everything is painted this many times larger and then made smaller, so that no edge has steps.


def look_of(o: dict, name: str | None) -> dict:
    looks = o["looks"]
    return next(x for x in looks if name in (None, x["name"]))


def drawn(c: Canvas, d: dict):
    """The dots that a detail can touch, once for each side of the body: dots, places, distance to its line, and the turn into metres."""
    if d["in"] == "suit":
        names = ["trunk"] if d["on"] == "trunk" else [f"{d['on']}_l", f"{d['on']}_r"]
        import charts

        for n in names:
            limb = charts.LIMBS.index(d["on"]) + (len(charts.LIMBS) if n.endswith("_r") else 0)
            i = torch.nonzero((c.part < 0) & (c.limb == limb))[:, 0]
            yield n, i, *c.place(n, i, d["on"])
        return
    names = [n for n in (d["in"], d["in"] + "_l", d["in"] + "_r") if n in c.parts and not ("side" in d and n.endswith(("_l", "_r")) and n[-1] != d["side"])]
    if not names:
        raise SystemExit(f"{c.name}: there is no part {d['in']}")
    for n in names:
        i = c.zones[n][0][c.zones[n][1] > 0] if n in c.zones else torch.nonzero(c.part == c.parts[n][0])[:, 0]
        yield n, i, *c.place(n, i)


def soft_line(q: np.ndarray, closed: bool, times: int) -> np.ndarray:
    """Cuts the corners of a line a few times, so that it becomes a curve."""
    for _ in range(times):
        a, b = (q, np.roll(q, -1, 0)) if closed else (q[:-1], q[1:])
        r = np.stack([0.75 * a + 0.25 * b, 0.25 * a + 0.75 * b], 1).reshape(-1, 2)
        q = r if closed else np.concatenate([q[:1], r[1:-1], q[-1:]])
    return q


def relief(c: Canvas, details: list) -> list:
    """Cuts the details into the height, and gives the places that need another colour later."""
    later = []
    for d in details:
        mm = lambda k, x, d=d: d.get(k, x) / 1000  # noqa: E731
        for n, i, xy, to in drawn(c, d):
            if not len(i):
                continue
            do = d["do"]
            top = c.face_top[i]
            i, xy, run = i[top], xy[top], None
            if "inset" in d:
                part = c.parts[n][1]
                e, run = (T(x) for x in part.rim(pt.chart_of(part, c.charts), c.source[i].cpu().numpy().astype(float)))
                e = e - mm("inset", 0)
            elif "outline" in d or "line" in d:
                closed = "outline" in d
                q = to(np.array(d.get("outline") or d["line"], float))
                q = outlines.rounded(q, mm("corner", 2)) if closed else soft_line(q, False, d.get("round", 0))
                box = torch.nonzero(((xy > T(q.min(0) - 0.02)) & (xy < T(q.max(0) + 0.02))).all(1))[:, 0]
                i, xy = i[box], xy[box]
                if not len(i):
                    continue
                e = distance(xy, q, closed)
            elif "at" in d:
                at = T(to(np.array([d["at"]], float))[0])
                e = mm("size", 6) / 2 - (xy - at).norm(dim=1)
            else:
                e = torch.full((len(i),), 1.0, device=DEV)
            s = mm("soft", 1.0)
            if do == "groove":
                w = mm("width", 2.2) / 2
                m = ramp(e.abs(), w + s / 2, max(w - s / 2, 0))
                c.height[i] -= mm("depth", 1.2) * m
                later.append(("groove", i, m, d))
            elif do in ("step", "slot", "paint"):
                m = ramp(e, -s / 2, s / 2) if do != "slot" else ramp(e, 0, s)
                high = {"step": mm("height", 1.2), "slot": -mm("depth", 3.0), "paint": mm("height", 0.05)}[do]
                c.height[i] += high * m
                kind = d.get("material", "dark" if do == "slot" else None)
                if kind:
                    c.kind[i[e > 0]] = c.add_kind(kind)
                if do == "paint":
                    later.append(("paint", i, m, d))
            elif do == "bolt":
                r = mm("size", 6) / 2
                m = ramp(e, 0, s)
                c.height[i] += mm("height", 0.9) * m - mm("height", 0.9) * 1.4 * ramp(e, r * 0.62, r * 0.80)
                c.height[i] -= 0.0004 * ramp((e + 0.0008).abs(), 0.0010, 0.0002)
                c.kind[i[e > 0]] = c.add_kind(d.get("material", "steel"))
            elif do == "ribs":
                x = xy[:, 0 if d.get("way", "t") == "u" else 1]
                a = np.radians(d.get("angle", 0))
                if a:
                    x = np.cos(a) * xy[:, 1] + np.sin(a) * xy[:, 0]
                wave = 0.5 + 0.5 * torch.cos(x / mm("pitch", 6) * 2 * np.pi)
                m = ramp(e, 0, 2 * s)
                c.height[i] += mm("depth", 1.4) * (wave**0.6 - 1) * m
                later.append(("groove", i, (1 - wave) ** 3 * m * 0.6, d))
            elif do == "lamp":
                m = ramp(e, 0, s)
                c.height[i] += 0.0006 * m
                c.kind[i[e > 0]] = c.add_kind("glass")
                later.append(("lamp", i, m, d))
            elif do == "stitch":
                near = torch.nonzero(e.abs() < 0.004)[:, 0]
                if not len(near):
                    continue
                # Where along the line each dot lies.
                best, where = (T(x) for x in outlines.along(xy[near].cpu().numpy(), q, closed)) if run is None else (e[near].abs(), run[near])
                j, pitch = i[near], mm("pitch", 5)
                there = ramp(((where / pitch) % 1 - 0.5).abs(), 0.36, 0.28) * ramp(best, 0.0012, 0.0006)
                c.height[j] += 0.0004 * there - 0.0005 * ramp(best, 0.0030, 0.0010) * (1 - there)
                later.append(("stitch", j, there, d))
            else:
                raise SystemExit(f"unknown detail {do}")
    return later


def paint(c: Canvas, look: dict) -> None:
    """All materials of a look, from the relief to the wear."""
    colours = look["materials"]
    later = relief(c, look.get("details", []))
    c.settle()
    for k, kind in enumerate(c.kinds):
        i = torch.nonzero(c.kind == k)[:, 0]
        if not len(i):
            continue
        # Markings are painted before the wear, so the wear goes over both.
        p = colours.get(kind, {})
        if "colour" not in p and p.get("like", kind) not in ("dark", "steel", "glass"):
            raise SystemExit(f"{c.name}, {look['name']}: the material {kind} has no colour")
        materials.KINDS[p.get("like", kind)](c, i, p)
        c.family[i] = materials.family(p.get("like", kind), p)
    for what, i, m, d in later:
        if what == "groove" and d.get("dark", 0.55):
            c.mix(i, m * d.get("dark", 0.55), materials.GRIME, 0.75, 0.0)
        elif what == "paint":
            old = c.base[i].mean(1)
            flat = T(materials.lin(d["colour"]))
            kind = colours.get(d.get("over", "plate"), {}).get("colour", (0.8, 0.8, 0.8))
            wear = (old / float(materials.lin(kind).mean())).clamp(0.15, 1.15)
            keep = m * ramp(c.noise(i, 0.012, 91, 4) + 0.35 * (c.noise(i, 0.0035, 92, 2) - 0.5), 0.10, 0.22) * (1 - c.metal[i])
            c.mix(i, keep, flat[None] * wear[:, None], None, None)
        elif what == "lamp":
            c.glow[i] = torch.maximum(c.glow[i], m[:, None] * T(materials.lin(d.get("glow", (1, 0.1, 0.05)))) * d.get("strength", 1.0))
        elif what == "stitch":
            c.mix(i, m * 0.8, materials.lin(d.get("colour", (0.35, 0.32, 0.27))), 0.8, 0.0)


def smaller(img: torch.Tensor, seen: torch.Tensor, size: int):
    """Shrinks a picture without mixing in the empty space."""
    k = img.shape[0] // size
    if k == 1:
        return img, seen
    pool = lambda a: torch.nn.functional.avg_pool2d(a.permute(2, 0, 1)[None], k)[0].permute(1, 2, 0)  # noqa: E731
    w = pool(seen[..., None].float())
    return pool(img * seen[..., None]) / w.clamp_min(1e-6), w[..., 0] > 0.01


def families(c: Canvas, seen: torch.Tensor, size: int) -> torch.Tensor:
    """What the game draws over each dot. A dot takes the material that fills the most of it, because a number between two materials
    would name a third one."""
    every = [materials.HARD, materials.GRAIN, materials.FINE_CLOTH, materials.COARSE_CLOTH]
    parts = [smaller(c.image(((c.family - x).abs() < 0.01).float()[:, None]), seen, size)[0][..., 0] for x in every]
    return T(every)[torch.stack(parts).argmax(0)]


def pictures(c: Canvas, size: int, small: int, own: Dots | None = None) -> dict:
    """The finished pictures: colour at `size` dots, and the other maps at `small` dots. They are numbers from 0 to 1.

    `own` holds the dots of a smaller detail level. All levels share one layout, so their pictures are this one made smaller. Only the
    normal map is made anew, because its axes belong to the triangles of the level."""
    seen = c.index >= 0
    base, have = smaller(c.image(c.base.clamp(0, 1)), seen, size)
    out = {"colour": (base.clamp(0, 1) ** (1 / 2.2), have)}
    if small:
        n, have = smaller(c.image(c.normals()), seen, small)
        long = n.norm(dim=-1, keepdim=True)
        away = long
        if own:
            want, there = smaller(c.image(c.wanted()), seen, own.size)
            here = own.index >= 0
            want = torch.where(there[here][:, None], want[here], own.nor)
            n, own_have = smaller(own.image(own.turned(unit(want))), here, small)
            away = n.norm(dim=-1, keepdim=True)
            out["normal"] = n / away.clamp_min(1e-6) * 0.5 + 0.5, own_have
        # Bumps that are lost in the smaller picture make the surface rougher. That keeps the highlights calm.
        lost = (1 - long).clamp(0, 0.4)
        rm, _ = smaller(c.image(torch.stack([c.rough, c.metal, (c.near * c.shade).clamp(0.02, 1), c.family], 1)), seen, small)
        rm[..., 3] = families(c, seen, small)
        rm[..., 0] = (rm[..., 0] ** 4 + 0.7 * lost[..., 0]).clamp(0, 1) ** 0.25
        out["rm"] = rm, have
        out.setdefault("normal", (n / away.clamp_min(1e-6) * 0.5 + 0.5, have))
    if bool((c.glow > 0).any()):
        out["glow"] = smaller(c.image(c.glow.clamp(0, 1) ** (1 / 2.2)), seen, max(small, 256))
    return {k: spread(v.cpu().numpy(), s.cpu().numpy()) for k, (v, s) in out.items()}


def clean(look: dict) -> dict:
    """The look as if it was new, with only a little dirt. A painter paints the wear over it."""
    return {**look, "name": look["name"] + "_clean", "materials": {k: {**p, "wear": 0, "dirt": 0.3 * p.get("dirt", 1.0)} for k, p in look["materials"].items()}}


def calm(look: dict) -> dict:
    """The look with half of its wear, for the places between paintings. Painted wear is finer, and the two have to go together."""
    return {**look, "materials": {k: {**p, "wear": 0.5 * p.get("wear", 0.5)} for k, p in look["materials"].items()}}


def make(name: str, look: str | None = None, levels=(0, 1, 2), canvases: dict | None = None, new: bool = False) -> dict:
    """Paints one look on all detail levels. `canvases` can hold a prepared canvas, so that the next look is quick. With `new` it paints
    the look without wear, for a painter."""
    import overpaint

    out, t = {}, time.time()
    canvases = {} if canvases is None else canvases
    c = canvases[0].fresh() if 0 in canvases else Canvas(name, 0, SIZES[0][0] * FINER)
    canvases[0] = c
    d = look_of(c.o, look)
    if new:
        d = clean(d)
    paint(c, calm(d) if not new and overpaint.painted(name, d) else d)
    if not new:
        overpaint.lay_on(c, d)
    folder = BUILD / name / "maps" / d["name"]
    for level in levels:
        if level and SIZES[level][1] and level not in canvases:
            canvases[level] = Dots(name, level, SIZES[level][0] * FINER)
        out[level] = pictures(c, *SIZES[level], canvases[level] if level in canvases and level else None)
        folder.mkdir(parents=True, exist_ok=True)
        for k, a in out[level].items():
            Image.fromarray((a.clip(0, 1) * 255 + 0.5).astype(np.uint8)).save(folder / f"{level}_{k}.png", compress_level=1)
        say(f"  {name}, {d['name']}, level {level}: {time.time() - t:.0f} s")
        t = time.time()
    return out


def draw(name: str, look: str, path, views, level: int = 0, size=(900, 900), gain: float = 1.0) -> None:
    """Pictures of the finished outfit on the base body."""
    from render import Mesh, renderer, sheet

    import onto_body

    folder = BUILD / name / "maps" / look
    read = lambda k: np.asarray(Image.open(folder / f"{level}_{k}.png")) if (folder / f"{level}_{k}.png").is_file() else None  # noqa: E731
    with np.load(BUILD / name / "light.npz") as z:
        at = z[f"k{level}"]
        v, n, f, uv = z["v"][at], z["n"][at], z[f"f{level}"], z[f"uv{level}"]
    rm = read("rm")
    mesh = Mesh(v, f, n, uv, (1, 1, 1), texture=read("colour"), rm=None if rm is None else rm[..., :3], normal=read("normal"))
    skin = onto_body.skin(name[-1])
    head = Mesh(skin.v, skin.f[(skin.v[:, 1] > (1.44 if name[-1] == "f" else 1.52))[skin.f].all(1)], colour=(0.62, 0.45, 0.36), rough=0.55)
    r = renderer()
    sheet([[r.look([mesh, head], v_[0], v_[1], tuple(v_[2:5]), v_[5], size, gain=gain) for v_ in row] for row in views], path)


if __name__ == "__main__":
    # Without the name of a look it paints all looks of the outfit.
    ready: dict = {}
    for one in [sys.argv[2]] if len(sys.argv) > 2 else [x["name"] for x in pt.load(sys.argv[1])["looks"]]:
        make(sys.argv[1], one, canvases=ready)
