"""Makes the pictures of an outfit: colour, normal map, and the map of roughness, metal and hollows.

    python maps.py h_m [look]

It writes build/<name>/maps/<look>/<level>_{colour,rm,normal,glow}.png. The files have the pictures' first row at the top,
and green points up the picture in the normal map, as the game wants it. `relief_test.py` tests this.

The details of a look stand in the outfit's .json file, in the numbers of the charts and in millimetres:

    {"in": "chest", "do": "groove", "line": [[0, 97], [0, 70]], "width": 2.5, "depth": 1.2}

`in` names a part, or "suit" together with "on" and the name of a limb. `outline` draws a closed line and `line` an open one.
`inset` draws a line that runs inside the edge of the part all around, at this distance. A detail of a part that both sides of the
body have is drawn on both, unless `side` is "l" or "r".

A bag has a flat front, but the chart of the body below it is bent. `seen` draws a detail as in a photo of the part instead: it has the
angle that one looks from (0 is the front, 90 the left side of the body, 270 the right side) and a point in metres. The numbers of the
detail are then millimetres to the right of this point and above it. Only the faces that this photo shows get the detail.

    groove   the gap between two panels, at least 2.4 mm wide; the game draws it from distances (`fine_gaps`), so it is always sharp
    step     the inside of an outline is raised by `height`; it can get another `material`
    slot     a deep hole with a dark ground; `material` can name what lies in it, such as "webbing" behind a buckle
    bolt     a countersunk screw with a socket, at the place `at`, with the diameter `size`
    ribs     waves with the distance `pitch` inside an outline, or on the whole part; `way` is u or t
    lamp     a small glass dome that glows in the colour `glow`
    paint    the inside gets another colour; `dyed` is for cloth, whose colour does not chip off, and `soft` is the width of its border
    stitch   a line of stitches
    seam     a flat sewn seam: a strip of doubled cloth, `width` wide, with stitches along both sides
    fray     loose threads at the edge of cloth, about `width` wide
    hem      an edge that is folded over and sewn down, `width` wide. `height` is how far it stands up. The fold is worn to the colour `colour`,
             and `thread` is the colour of its stitches
    rivet    the round head of a rivet at the place `at`, with the diameter `size`

A detail with `looks`, such as "looks": ["k1_03", "tsl_09"], is only drawn in these looks. It is for a thing that only some of the originals
have, such as a belt that runs over a plate. In the other details `looks.py` finds out which looks have them.

The layers of a robe, such as "skirt" or "lapel", have no chart of their own. They take `inset` alone, or `on` with the name of a limb.
A layer can consist of two kinds of cloth, such as a tunic with other sleeves. `only` keeps a detail on some limbs, so an outline around the
arm does not reach the chest: {"in": "tunic", "on": "upperarm", "only": ["upperarm", "forearm", "hand"], "do": "step", "height": 0, "material":
"sleeve", "outline": ...}. In the other looks this material gets its own colour.

With "along": "hem" the `inset` of a layer runs only beside the open edges that lie level, so a thread leaves out the edges of a slit.

With "along": "panels" the `inset` of a layer runs beside the seams between its panels (`cut.py`), on both sides. A layer without panels is left out.

The `inset` of a layer runs along the real edge of its cloth. This also holds for a layer that has an entry in `parts` with an `outline`, such
as the tunic of b_m. Its outline is only a place for the tools that build it, so no hem is drawn along it.

The `colour` of a stitch or a seam is the colour of the thread. "cloth" takes the colour of the cloth below it, a little closer to grey. "dye" takes a
thread in the same dye: a little paler on dark things and a little darker on pale ones. Narrow things with a strong colour keep it that way.
"""
from __future__ import annotations

import sys
import time

import numpy as np
import torch
from PIL import Image

import cut
import materials
import outlines
import parts as pt
import solids
from canvas import DEV, Canvas, Dots, T, distance, drawn_flat, ramp, spread, unit
from common import BUILD, say

SIZES = {0: (2048, 1024), 1: (1024, 512), 2: (512, 0)}      # the colour and the other maps of each detail level
FINER = 2                # Everything is painted this many times larger and then made smaller, so that no edge has steps.
GAPS = 0.006             # The distance to a gap between black and white in the alpha of the colour, in metres. Middle grey is its edge.
GAP = 2.4                # The narrowest panel gap in millimetres. It is two dots of the colour wide, so its edges stay straight.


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
            xy, to = c.place(n, i, d["on"])
            if n == "trunk":
                # The trunk has one chart for both sides, with the right side below 0.
                xy[:, 0] = {"l": xy[:, 0], "r": -xy[:, 0]}.get(d.get("side"), xy[:, 0].abs())
            yield n, i, xy, to
        return
    names = [n for n in (d["in"], d["in"] + "_l", d["in"] + "_r") if (n in c.parts or n in c.names) and not ("side" in d and n.endswith(("_l", "_r")) and n[-1] != d["side"])]
    if not names:
        raise SystemExit(f"{c.name}: there is no part {d['in']}")
    for n in names:
        if n not in c.parts:
            i = torch.nonzero(c.part == c.names.index(n))[:, 0]
            if "only" in d:
                import charts

                i = i[torch.isin(torch.where(c.limb[i] < 0, -1, c.limb[i] % len(charts.LIMBS)), T([-1 if x == "hand" else charts.LIMBS.index(x) for x in d["only"]], torch.long))]
            if "on" in d and d["on"] not in pt.FLAT and d["on"] != "trunk" and not n.endswith(("_l", "_r")):
                # One layer covers both arms or both legs, such as a tunic. The detail is drawn on each of the two.
                for s, sign in (("_l", 1), ("_r", -1)):
                    j = i[c.source[i][:, 0] * sign > 0]
                    yield n, j, *c.place(n + s, j, d["on"])
                continue
            yield n, i, *(c.place(n, i, d["on"]) if "on" in d else (c.xy[i], None))
            continue
        i = c.zones[n][0][c.zones[n][1] > 0] if n in c.zones else torch.nonzero(c.part == c.parts[n][0])[:, 0]
        if "seen" in d:
            turn, middle = np.radians(d["seen"][0]), T(d["seen"][1:])
            i = i[c.nor[i] @ T([np.sin(turn), 0.0, np.cos(turn)]) > 0.2]
            away = c.pos[i] - middle
            yield n, i, torch.stack([away @ T([np.cos(turn), 0.0, -np.sin(turn)]), away[:, 1]], 1), lambda q: q / 1000
            continue
        yield n, i, *c.place(n, i)


def soft_line(q: np.ndarray, closed: bool, times: int) -> np.ndarray:
    """Cuts the corners of a line a few times, so that it becomes a curve."""
    for _ in range(times):
        a, b = (q, np.roll(q, -1, 0)) if closed else (q[:-1], q[1:])
        r = np.stack([0.75 * a + 0.25 * b, 0.25 * a + 0.75 * b], 1).reshape(-1, 2)
        q = r if closed else np.concatenate([q[:1], r[1:-1], q[-1:]])
    return q


def level(c: Canvas, i: torch.Tensor, e: torch.Tensor, metres: float) -> torch.Tensor:
    """Smooths a value of the dots `i` over `metres`, also at the border of a piece of the texture.

    At a border all neighbours lie on one side. Their average belongs to a place farther inside, so a line would jump there by up to
    `metres`. So a flat plane is fitted to the neighbours, and its value at the dot itself counts. Far from a border both are the same.
    A piece that is only a few dots wide does not say how the plane is tilted. The value stays as it is there."""
    dots = metres * c.per_metre()
    r = max(1, int(np.ceil(2.5 * dots)))
    y, x = (q[i] for q in torch.nonzero(c.index >= 0, as_tuple=True))
    y, x = y - y.min(), x - x.min()
    a = torch.arange(-r, r + 1, device=DEV) / max(dots, 1e-3)
    k = torch.exp(-0.5 * a**2)
    k = k / k.sum()
    there = torch.zeros(int(y.max()) + 1, int(x.max()) + 1, device=DEV)
    full = there.clone()
    there[y, x], full[y, x] = 1.0, e.float()

    def sums(image, most: int) -> dict:
        """The sums over the neighbours, each times the distance to the right and downward to the powers of its name."""
        out = {}
        for p in range(most + 1):
            row = torch.nn.functional.conv2d(image[None, None], (k * a**p)[None, None, None, :], padding=(0, r))
            for q in range(most + 1 - p):
                out[p, q] = torch.nn.functional.conv2d(row, (k * a**q)[None, None, :, None], padding=(r, 0))[0, 0][y, x]
        return out

    m, v = sums(there, 2), sums(full, 1)
    n = m[0, 0].clamp_min(1e-4)
    mx, my, z = m[1, 0] / n, m[0, 1] / n, v[0, 0] / n
    xx, yy, xy = m[2, 0] / n - mx**2, m[0, 2] / n - my**2, m[1, 1] / n - mx * my
    zx, zy, wide = v[1, 0] / n - z * mx, v[0, 1] / n - z * my, xx * yy - xy**2
    safe = wide.clamp_min(1e-6)
    plane = z - (zx * yy - zy * xy) / safe * mx - (zy * xx - zx * xy) / safe * my
    sure = ((wide - 0.01) / 0.03).clamp(0, 1)
    return sure * plane + (1 - sure) * e


def level_rim(c: Canvas, name: str) -> np.ndarray:
    """The open edges of a layer that run level, such as the hem of a skirt, without the edges of a slit."""
    import layout

    m = c.mesh
    e = layout.rim_of(m["f"][(m["part"] == c.names.index(name)) & (m["face"] == 0)])
    e = e[(np.abs(m["deep"][e]) < 1e-4).all(1)]
    way = m["v"][e[:, 1]] - m["v"][e[:, 0]]
    return e[np.abs(way[:, 1]) < 0.7 * np.linalg.norm(way, axis=1)]


def relief(c: Canvas, details: list) -> list:
    """Cuts the details into the height, and gives the places that need another colour later."""
    later = []

    def gap(i, away, deep: float, dark: float = 0.8) -> None:
        """Cuts a gap, whose edge lies where `away` is zero. The game draws it (`fine_gaps`), so the normal map leaves it out."""
        m = ramp(away, 0.0003, -0.0003)
        c.height[i] -= torch.clamp(deep * m - c.cut[i], min=0)
        c.cut[i] = torch.maximum(c.cut[i], deep * m)
        c.gap[i] = torch.minimum(c.gap[i], away)
        c.line[i] = torch.maximum(c.line[i], dark * m)

    def even(i, e, metres: float):
        """Takes the wobble out of a distance to a line. The numbers of a chart run unevenly where the surface is bent, but a panel line
        has a clean course there too. The flat numbers of `seen` have no wobble."""
        if "seen" in d:
            return e
        return level(c, i, e, metres)

    for d in details:
        mm = lambda k, x, d=d: d.get(k, x) / 1000  # noqa: E731
        lined = d["do"] in ("groove", "seam", "step", "paint")
        for n, i, xy, to in drawn(c, d):
            if not len(i):
                continue
            do = d["do"]
            top = c.face_top[i]
            i, xy, run = i[top], xy[top], None
            if "inset" in d and (n not in c.parts or c.parts[n][1].p.get("form") == "layer"):          # drawn as a layer, so its outline says nothing
                if d.get("along") == "panels":
                    lines = cut.seams(c, n)
                    if not len(lines[0]):
                        continue
                elif d.get("along") == "hem":
                    lines = [level_rim(c, n)]
                e, run = c.rim(n, i, *lines) if "along" in d else c.rim(n, i)
                e = e - mm("inset", 0)
            elif "inset" in d:
                part, at = c.parts[n][1], c.source[i].cpu().numpy().astype(float)
                e, run = (T(x) for x in (solids.rim(part.p, part.sign, at) if drawn_flat(part) else part.rim(pt.chart_of(part, c.charts), at)))
                e = (c.deep[n][i] if n in c.deep else even(i, e, 0.003)) - mm("inset", 0)
            elif "outline" in d or "line" in d:
                closed = "outline" in d
                q = to(np.array(d.get("outline") or d["line"], float))
                q = outlines.rounded(q, mm("corner", 2)) if closed else soft_line(q, False, d.get("round", 0))
                room = max(0.02, mm("soft", 1.0) / 2)
                box = torch.nonzero(((xy > T(q.min(0) - room)) & (xy < T(q.max(0) + room))).all(1))[:, 0]
                i, xy = i[box], xy[box]
                if not len(i):
                    continue
                size = np.ptp(q, axis=0)
                if closed:
                    e = distance(xy, q, closed)
                    e = even(i, e, float(np.clip(size.min() / 12, 0.001, 0.005))) if lined or do == "slot" else e
                elif lined:
                    e, beyond = (T(x) for x in outlines.beside(xy.cpu().numpy(), q))
                    if "seen" not in d and np.abs(np.abs(np.array(d["line"], float)[:, 0] - 90) - 90).max() < 0.5 and not n.endswith(("_l", "_r")):
                        # The chart of the trunk folds along its middle line, so both sides would be above 0 and smoothing would lift the line.
                        e = e.abs() * torch.where(c.pos[i][:, 0] < 0, -1.0, 1.0)
                    e = torch.where(beyond > 0.5, e.abs(), even(i, e, float(np.clip(np.linalg.norm(size) / 12, 0.001, 0.005))))
                else:
                    e = distance(xy, q, closed)
            elif "at" in d:
                at = T(to(np.array([d["at"]], float))[0])
                if not len(i):
                    continue
                # Measured in space, so that a screw is round where the chart is stretched too. A part that crosses the middle line has
                # the screw on both sides.
                spot, r = c.pos[i[(xy - at).norm(dim=1).argmin()]], mm("size", 6) / 2
                e = r - (c.pos[i] - spot).norm(dim=1)
                if n in c.parts and c.parts[n][1].joined and spot[0].abs() > r:
                    other = r - (c.pos[i] - spot * T([-1.0, 1.0, 1.0])).norm(dim=1)
                    one = {"l": spot[0] > 0, "r": spot[0] < 0}.get(d.get("side"))          # `side` picks one of the two
                    e = torch.maximum(e, other) if one is None else e if one else other
            else:
                e = torch.full((len(i),), 1.0, device=DEV)
            if "line" in d and "width" in d and do in ("step", "paint", "slot", "ribs"):
                # A band along a line, such as a placket or a zip. Down the middle of the trunk the plane between the two sides of the body
                # is the line, because the numbers of the chart run unevenly between the breasts.
                if np.abs(np.array(d["line"], float)[:, 0]).max() < 0.5 and not n.endswith(("_l", "_r")):
                    e = torch.hypot(c.pos[i][:, 0], (torch.maximum(T(q[:, 1].min()) - xy[:, 1], xy[:, 1] - T(q[:, 1].max()))).clamp_min(0))
                e = mm("width", 6) / 2 - e.abs()
            s = mm("soft", 1.0)
            if do == "groove":
                gap(i, e.abs() - max(mm("width", GAP), GAP / 1000) / 2, max(mm("depth", 1.2), 0.0012), d.get("dark", 0.8))
            elif do == "seam":
                # A flat sewn seam: a strip of doubled cloth with a line of stitches along both sides.
                w, near = mm("width", 9) / 2, torch.nonzero(e.abs() < mm("width", 9) / 2 + 0.006)[:, 0]
                if not len(near):
                    continue
                far, where = (T(x) for x in outlines.along(xy[near].cpu().numpy(), q, closed)) if run is None else (e[near].abs(), run[near])
                j, side = i[near], e[near]
                flat = ramp(side.abs(), w + 0.0004, w - 0.0004)
                pucker = 0.5 + 0.5 * torch.cos(where / 0.009 * 2 * np.pi + 5 * c.noise(j, 0.02, 95, 2))
                c.height[j] += 0.0007 * flat - 0.0006 * ramp((side.abs() - w).abs(), 0.0012, 0.0002) - 0.0005 * pucker * ramp((side.abs() - w).abs(), 0.005, 0.001) * (1 - flat)
                line, pitch = (side.abs() - (w - 0.0014)).abs(), mm("pitch", 3.2)
                there = ramp(((where / pitch) % 1 - 0.5).abs(), 0.38, 0.30) * ramp(line, 0.0006, 0.0003)
                c.height[j] += 0.0004 * there - 0.0005 * ramp(line, 0.0014, 0.0005) * (1 - there)
                gap(j, (side.abs() - w).abs() - 0.0009, 0.0004, 0.45)
                later.append(("stitch", j, there, d))
            elif do == "slot":
                gap(i, -e, mm("depth", 3.0), 1.0 if mm("depth", 3.0) >= 0.0019 else 0.3)
                c.kind[i[e > 0]] = c.add_kind(d.get("material", "dark"))
            elif do in ("step", "paint"):
                m = ramp(e, -s / 2, s / 2)
                c.height[i] += (mm("height", 1.2) if do == "step" else mm("height", 0.05)) * m
                kind = d.get("material")
                if kind:
                    c.kind[i[e > 0]] = c.add_kind(kind)
                if do == "paint":
                    later.append(("paint", i, m, d))
            elif do == "bolt":
                # A countersunk screw with a socket head.
                r = mm("size", 6) / 2
                gap(i, (e + 0.0006).abs() - 0.0008, 0.0008, 0.7)
                gap(i, (r - e) - max(0.45 * r, 0.0012), 0.0014, 0.9)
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
                # A dome of coloured glass in a dark ring. Its light is strongest around the lamp behind it.
                r = mm("size", 6) / 2
                m, round_ = ramp(e, 0, 0.0006), (1 - ((r - e) / r).clamp(0, 1) ** 2).sqrt()
                c.height[i] += 0.55 * r * round_ * (e > 0)
                c.gap[i] = torch.maximum(c.gap[i], e)                      # The glass is a surface inside its slot.
                c.kind[i[e > 0]] = c.add_kind("glass")
                later.append(("lamp", i, m * (0.30 + 0.70 * round_**2), d))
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
            elif do == "fray":
                thread = c.noise(i, 0.0011, 71, 2)
                m = ramp(e, mm("width", 6) * (0.4 + 0.9 * c.noise(i, 0.011, 72, 2)), 0)
                c.height[i] += 0.0012 * (thread - 0.5) * m
                later.append(("stitch", i, m * (0.25 + 0.75 * thread), d))
            elif do == "hem":
                import worn

                later.append(("hem", i, worn.hem(c, i, e, run, d), d))
            elif do == "rivet":
                r = mm("size", 5) / 2
                gap(i, (e + 0.0002).abs() - 0.0005, 0.0005, 0.7)
                c.height[i] += mm("height", 1.1) * (1 - ((r - e) / r).clamp(0, 1) ** 2).sqrt() * (e > 0)
                c.kind[i[e > 0]] = c.add_kind(d.get("material", "steel"))
            else:
                raise SystemExit(f"unknown detail {do}")
    return later


def by_colour(c: Canvas, kind: str, i: torch.Tensor, p: dict, look: dict):
    """The dots of a material, once for each colour. A look from `looks.py` has a colour of its own for each part (`colours`)."""
    own = look.get("colours")
    if own:
        short = lambda n: n[:-2] if n[-2:] in ("_l", "_r") else n  # noqa: E731
        for n, dots in c.stripes():
            mine = torch.isin(i, dots) if f"{short(n)}/{kind}" in own else None
            if mine is not None and bool(mine.any()):
                yield i[mine], {**p, "colour": own[f"{short(n)}/{kind}"]}
                i = i[~mine]
        names = [short(n) for n in c.names] + ["suit"]
        for k in torch.unique(c.part[i]).tolist():
            colour = own.get(f"{names[k]}/{kind}")
            if colour:
                yield i[c.part[i] == k], {**p, "colour": colour}
                i = i[c.part[i] != k]
    if len(i):
        yield i, p


def paint(c: Canvas, look: dict) -> None:
    """All materials of a look, from the relief to the wear."""
    colours = look["materials"]
    here = look["name"].removesuffix("_clean")
    c.flush(look)
    later = relief(c, [d for d in look.get("details", []) if here in d.get("looks", [here])] + cut.sewn(c))
    c.settle()
    for k, kind in enumerate(c.kinds):
        i = torch.nonzero(c.kind == k)[:, 0]
        if not len(i):
            continue
        # Markings are painted before the wear, so the wear goes over both.
        p = colours.get(kind, {})
        if "use" in look:
            p = {**p, "use": look["use"]}
        if "colour" not in p and p.get("like", kind) not in ("dark", "steel", "glass", "worn_steel"):
            raise SystemExit(f"{c.name}, {look['name']}: the material {kind} has no colour")
        for j, q in by_colour(c, kind, i, p, look):
            materials.KINDS[q.get("like", kind)](c, j, q)
            if q.get("thin") and q.get("like", kind) != "woven":
                import worn

                worn.pressed(c, j, q)
        c.family[i] = materials.family(p.get("like", kind), p)
    for what, i, m, d in later:
        if what == "groove" and d.get("dark", 0.55):
            c.mix(i, m * d.get("dark", 0.55), materials.GRIME, 0.75, 0.0)
        elif what == "paint":
            old = c.base[i].mean(1)
            flat = T(materials.lin(d["colour"]))
            over = d.get("over", "plate")          # The material below, or its colour on one part, such as `trousers/trousers`.
            kind = look.get("colours", {}).get(over) or colours.get(over, {}).get("colour", (0.8, 0.8, 0.8))
            wear = (old / float(materials.lin(kind).mean())).clamp(0.15, 1.15)
            keep = m * ramp(c.noise(i, 0.012, 91, 4) + 0.35 * (c.noise(i, 0.0035, 92, 2) - 0.5), 0.10, 0.22) * (1 - c.metal[i])
            keep = m if d.get("dyed") else keep          # Dye in cloth does not chip off as lacquer does.
            c.mix(i, keep, flat[None] * wear[:, None], None, None)
        elif what == "lamp":
            c.glow[i] = torch.maximum(c.glow[i], m[:, None] * T(materials.lin(d.get("glow", (1, 0.1, 0.05)))) * d.get("strength", 1.0))
        elif what == "hem":
            import worn

            worn.hem_colour(c, i, m, d, look)
        elif what == "stitch":
            if d.get("colour") == "dye":
                thread = c.base[i] * (1.6 - 0.95 * ramp(c.base[i].mean(1, keepdim=True), 0.04, 0.12))
            else:
                thread = c.base[i] * 0.7 + 0.05 if d.get("colour") == "cloth" else materials.lin(d.get("colour", (0.35, 0.32, 0.27)))
            c.mix(i, m * 0.8, thread, 0.8, 0.0)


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
    # On the first level the game darkens the ground of the gaps too, as much as in a shallow groove. An opening gets the rest here. The
    # smaller levels only have the painted ground.
    line = c.line[:, None]
    ground = 1 - (0.35 * line.clamp(max=0.8) + 2.0 * (line - 0.8).clamp(min=0) if size == SIZES[0][0] else 0.75 * line)
    base, have = smaller(c.image((c.base * ground).clamp(0, 1)), seen, size)
    colour = base.clamp(0, 1) ** (1 / 2.2)
    if size == SIZES[0][0]:
        away = smaller(c.image((c.gap / GAPS + 128 / 255).clamp(0, 1)[:, None], 1.0), seen, size)[0]
        colour = torch.cat([colour, away], 2)
    out = {"colour": (colour, have)}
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
        # Some light still reaches the bottom of a fold, because the two sides of the cloth throw it at each other. The game multiplies all
        # light with this number, so a fold without this limit looks like a black hole.
        least = torch.where(c.family == materials.HARD, 0.02, 0.22)
        rm, _ = smaller(c.image(torch.stack([c.rough, c.metal, torch.maximum(c.near * c.shade, least).clamp(max=1), c.family], 1)), seen, small)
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
    # Without the name of a look it paints all looks of the outfit that are ready for it.
    import outfit_file

    shared: dict = {}
    for one in [sys.argv[2]] if len(sys.argv) > 2 else [x["name"] for x in outfit_file.ready(sys.argv[1])["looks"]]:
        make(sys.argv[1], one, canvases=shared)
