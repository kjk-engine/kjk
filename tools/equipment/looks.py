"""Finds the colours of the other looks of an outfit in their original textures.

    python looks.py h_m          writes outfits/looks/h_m.json

An outfit file holds one look that somebody has written by hand. The other looks have the same parts and another texture. For each part and
each material this tool reads the middle colour of the original texture at the same place. The first look tells where to read: only places
where its texture has the colour that somebody wrote down for this part. So a vest does not take the colour of the plate that covers it. The
first look also tells how much lighter our colours are than the painted textures of the game. A look gets at least 0.8 and at most 1.6 times
the brightness of its texture. A material can name another lower limit with "least_light", such as a black suit that looks too grey in the game.
This darkening fades away on looks whose suit is much brighter than the black one, so that a red or a grey suit keeps its light.
No channel of a colour gets below 0.004 of linear light, which turns dark olive and navy grey. A material can name less with "darkest".
The field `others` below can set both limits for the other looks alone.

The panel lines, stripes and signs of a look are not written down at all. A painter paints them (`overpaint.py views h_m k1_02`), and the
colour of a plate then comes from the painting. The details of the first look stay only where the original texture shows the same thing at
this place, as on a belt that is the same in all looks. `outfit_file.py` puts all of this together.

The first look can have six more fields for this tool:
- `"colour_of": {"pocket/tab": "pocket/pocket"}` gives the material `tab` on the pocket the colour of the pocket in all other looks. It is for
  small things whose colour cannot be read, such as a tab, the slot of a buckle or a strap beside a bright plate.
- `"by_hand": {"k1_06": {"thigh_strap/yellow": [0.25, 0.19, 0.14]}}` writes down a colour of one look that this tool reads wrongly, because
  another part lies over this place in the original. It also counts more than `colour_of`.
- `"always": ["placket", "ribs"]` names parts whose details stay in all looks, such as a zip or the ribs of a sleeve. They are part of the form.
- `"others": {"quilt": {"like": "plate", "weave": null}}` changes a material in all other looks, and `null` takes a field away. Plates take their
  whole colour from the painting, and cloth and leather only take lines and signs from it. `"suit": {"weave": "fine"}` gives dark leather the
  soft shine of cloth. The game lets leather mirror white light, and on dark olive or navy leather this grey light covers the colour.
- `"layers_hang": true` is for clothes with loose layers, such as a skirt over trousers. The original only has one sheet there, and it shows the
  skirt. Places of the trousers below the skirt then do not count for the colour of the trousers.
- `"seen_in": {"trousers": [[-0.3, 0.44, 0.02], [0.3, 0.62, 0.3]]}` names a box around the places of a part where the original shows it, as its
  lowest and its highest corner in metres (to the left, upwards and to the front). The colour of the part is read only inside the box. The old
  robes show their trousers only at the front of the knees. Their backs are painted almost black, and a dark round shape hangs between the
  halves of the skirt, where our garment has trousers.

A detail with the field `only` (see `maps.py`) and a `material` is a piece of another cloth, such as the sleeves of a tunic. It stays in all
looks and gets a colour of its own, which is read at its own places.

A detail with the field `looks` stays in the looks that it names and in no other one. The colour of its material can stand in `by_hand`.

Details with the same `group`, such as `"group": "straps"`, stay together. The straps and buckles of a boot have many small details, and a look
would otherwise keep one buckle without its strap. A look keeps all of them when more than 12 % of them show in its texture, and else none.

The games paint a look almost alike on the man and on the woman, but stripes can move the middle colour of a plate. A painting of the man's
plates also has to fit on the woman's plates (`overpaint.py`). So the woman takes the man's colour for a part wherever the average colours of
the two original textures are nearly the same. Run this tool for the man first.
"""
from __future__ import annotations

import json
import os
import sys

import numpy as np
import torch

import maps
import onto_body
import originals
import outfit_file
from canvas import Canvas, T
from common import EQ, core, say

SAME = 0.6               # Two textures show the same thing at a place when their brightness goes together at least this well.
TOGETHER = 0.12          # All details of one group stay in a look when more than this share of them shows there.
FEW = 120                # A part with fewer dots than this takes the colour of its material.
MATCH = 0.55             # A place of the first texture shows a material when its colour is this close to the written one (`apart`).
PLACES = 80              # So many places of the original are enough to tell the colour of a part.
DYED = "leather", "worn_leather", "webbing", "cloth", "woven", "rubber", "ribbed", "scarf", "glove"          # Steel and dark slots look the same in all looks.
PALE = 0.05              # A colour whose logarithms differ less than this in their squares counts as grey, and then a strap on it takes the whole change (`follow`).
NEAR = 0.35              # The average colours of the man's and the woman's plate count as the same up to this logarithm of their ratio, and those of cloth up to half of it.


def game_of(o: dict, look: dict) -> str:
    return look.get("game", o["game"])


def rows(o: dict) -> list[dict]:
    """The rows of the list of all items that belong to this design."""
    every = json.loads((EQ / "list.json").read_text(encoding="utf-8"))
    return [r for r in every if r["kind"] == "garment" and r["design"] == o["name"]]


class Original:
    """Where each dot of our garment lies on the texture of the original."""

    def __init__(self, c: Canvas, count: int = 150000) -> None:
        o = c.o
        g = originals.garment(o["game"], o["model"])
        x = onto_body.carry(c.side, g.v)
        x = onto_body.centre_legs(c.side, x, g.f) if o.get("centre_legs") else x
        # Places all over the original, for a part that lies higher or lower on our body, such as a collar.
        rng, (p, q, r) = np.random.default_rng(1), (x[g.f[:, k]] for k in range(3))
        size = np.linalg.norm(np.cross(q - p, r - p), axis=1)
        t, a = rng.choice(len(g.f), count, p=size / size.sum()), rng.random((count, 2))
        a = np.where(a.sum(1, keepdims=True) > 1, 1 - a, a)
        a = np.c_[1 - a.sum(1), a][..., None]
        self.all_pos, self.all_uv = (x[g.f[t]] * a).sum(1), (g.uv[g.fuv[t]] * a).sum(1)
        near, dots = core.B.Surface(x, g.f, 24), c.pos.cpu().numpy().astype(float)
        at, tri, w = (np.concatenate(q) for q in zip(*(near.closest(dots[i:i + 60000])[:3] for i in range(0, len(dots), 60000))))
        self.at, self.far = at, np.linalg.norm(at - c.pos.cpu().numpy(), axis=1)
        self.deep = ((at - dots) * core.normals(x, g.f)[g.f[tri]].mean(1)).sum(1)          # how far a dot lies below the original
        self.uv = (g.uv[g.fuv[tri]] * w[..., None]).sum(1)
        # A plate must not take the colour of the cloth on the other side of it, and what lies below something else was never painted.
        self.good = (c.uncovered().cpu().numpy() > 0.5) & (self.far < 0.03) & ((core.normals(x, g.f)[g.f[tri]].mean(1) * c.nor.cpu().numpy()).sum(1) > 0.3)

    def hanging(self, part: np.ndarray, reach: float = 0.006, more: float = 0.006) -> np.ndarray:
        """Which dots lie below another layer that hangs away from them, such as trousers below a skirt. A camera sees these trousers
        from below, so they are not covered. The original only has one sheet there, and that sheet shows the skirt. It is a dot of a deeper
        layer when a dot of another part belongs to the same place of the original, lies further out and lies closer to the original."""
        some = np.nonzero(self.far < 0.03)[0][::4]
        d, i = core.B.cKDTree(self.at[some]).query(self.at, k=16, distance_upper_bound=reach)
        i = some[np.minimum(i, len(some) - 1)]
        out = (self.deep[i] < self.deep[:, None] - more) & (self.far[i] < self.far[:, None] - more)
        return ((d < reach) & (part[i] != part[:, None]) & out).any(1)

    def read(self, game: str, texture: str, uv: np.ndarray | None = None) -> np.ndarray:
        """The colour at each dot, in linear light."""
        uv = self.uv if uv is None else uv
        a = originals.picture(game, texture)[..., :3]
        h, w = a.shape[:2]
        x, y = np.floor(uv[:, 0] % 1 * w).astype(int).clip(0, w - 1), np.floor((1 - uv[:, 1] % 1) * h).astype(int).clip(0, h - 1)          # the first row of a picture is its top
        return a[y, x] ** 2.2


def shared(name: str) -> str:
    """Left and right have the same colour."""
    return name[:-2] if name[-2:] in ("_l", "_r") else name


def groups(c: Canvas) -> dict:
    """The dots of each part and material, with both sides of the body together."""
    out: dict = {}
    names = [shared(n) for n in c.names] + ["suit"]
    for p in np.unique(c.part.cpu().numpy()):
        for k in torch.unique(c.kind[c.part == int(p)]).tolist():
            out.setdefault(f"{names[p]}/{c.kinds[k]}", []).append(torch.nonzero((c.part == int(p)) & (c.kind == k))[:, 0])
    # The piping on the arms can have another colour than the piping on the legs. So each sewn stripe also counts on its own.
    for n, i in c.stripes():
        for k in torch.unique(c.kind[i]).tolist():
            out.setdefault(f"{shared(n)}/{c.kinds[k]}", []).append(i[c.kind[i] == k])
    return {k: torch.cat(v).cpu().numpy() for k, v in out.items()}


def apart(a: np.ndarray, b) -> np.ndarray:
    """How different two colours are. The hue counts fully and the brightness at a third, because the games paint light and shade."""
    d = np.log(a + 0.012) - np.log(np.asarray(b) + 0.012)
    grey = d.mean(-1, keepdims=True)
    return np.sqrt(((d - grey) ** 2).sum(-1) + (grey[..., 0] / 3) ** 2)


def middle(a: np.ndarray, cloth: bool = False) -> np.ndarray:
    """The usual colour, without the dark painted lines.

    Cloth and leather can be black in one place of a look and brown in another. The middle of all places would then be a colour that nobody
    painted. So `cloth` takes the place that has the most places of nearly its own colour, and only counts those. Plates have too many
    painted black lines for that."""
    if cloth:
        a, few = a[:: max(1, len(a) // 3000)], a[:: max(1, len(a) // 300)]
        a = a[apart(a, few[np.argmax([(apart(a, x) < 0.2).sum() for x in few])]) < 0.3]
    grey = a.mean(1)
    return np.median(a[grey >= np.quantile(grey, 0.25)], 0)


def follow(own: np.ndarray, was: np.ndarray, now: np.ndarray) -> np.ndarray:
    """The colour of a small strap when the original changes from `was` to `now` around it.

    The strap gets lighter and darker with the original. Its hue only changes by the share that it has in common with `was`. A pale strap on
    a red bag is then still pale when the bag is grey. It would turn turquoise if each of its three channels changed as much as the bag."""
    own, was, now = (np.log(np.asarray(x, float) + 0.004) for x in (own, was, now))
    a, b, c = (x - x.mean() for x in (own, was, now))
    share = np.clip((a @ b + PALE) / (b @ b + PALE), 0, 1)
    return np.exp(own + np.clip(now.mean() - was.mean(), np.log(0.2), np.log(5)) + share * (c - b)) - 0.004


def written_as(light: np.ndarray, darkest: float = 0.004) -> list:
    """A colour as the outfit files hold it. A colour that is too bright gets darker as a whole. If each of its three channels were
    held on its own, cream would turn into white. `darkest` is the least light of a channel."""
    return [round(float(x), 3) for x in np.maximum(light * min(1.0, 0.72 / max(light.max(), 1e-6)), darkest) ** (1 / 2.2)]


def hard(materials: dict, kind: str) -> bool:
    """Whether a material is a painted plate, or one that was made from it."""
    while kind not in ("plate", "paint") and materials.get(kind, {}).get("like", kind) != kind:
        kind = materials[kind]["like"]
    return kind in ("plate", "paint")


def sources(c: Canvas, to: Original, i: np.ndarray, written: np.ndarray, old: np.ndarray, old_all: np.ndarray) -> tuple[np.ndarray, bool]:
    """Where the original shows this material of this part: numbers of our dots, or (True) numbers of the places all over the original."""
    good = i[to.good[i]]
    here = good[apart(old[good], written) < MATCH]
    if len(here) >= max(FEW, 0.12 * len(good)):
        return here, False
    pos = c.pos.cpu().numpy()[i[:: max(1, len(i) // 3000)]]
    far = core.B.cKDTree(pos).query(to.all_pos, distance_upper_bound=0.12)[0]
    close = np.nonzero(far < 0.12)[0]
    close = close[apart(old_all[close], written) < MATCH]
    # The nearest places first. A belt that lies 2 cm off its original would else take the colour of a stripe that looks alike in one look.
    for most in 0.02, 0.035, 0.05, 0.08, 0.12:
        if (far[close] < most).sum() >= PLACES:
            return close[far[close] < most], True
    return good, False


def places(c: Canvas, d: dict) -> np.ndarray:
    """The dots at and around a detail."""
    out = []
    for _, i, xy, to in maps.drawn(c, d):
        if "outline" in d or "line" in d or "at" in d:
            q = to(np.array(d.get("outline") or d.get("line") or [d["at"]], float))
            i = i[((xy > T(q.min(0) - 0.012)) & (xy < T(q.max(0) + 0.012))).all(1)]
        out.append(i)
    return torch.cat(out).cpu().numpy() if out else np.zeros(0, int)


def file_of(name: str):
    return outfit_file.FOLDER / "looks" / f"{name}.json"


def of_the_man(name: str) -> dict:
    """What the man's file of the same design says about each look, for a woman's garment."""
    path = file_of(name[:-1] + "m")
    return {x["name"]: x for x in json.loads(path.read_text(encoding="utf-8"))} if name.endswith("_f") and path.is_file() else {}


def of_side(texture: str, side: str) -> bool:
    """Whether a texture belongs to the man (m) or to the woman (f). The second letter says it, such as in pmbh01. In the names of
    common people, such as n_commf01, it is the seventh letter."""
    return texture[6 if texture.startswith("n_comm") else 1] == side


def side_of(o: dict) -> str:
    """The body whose textures an outfit wears. That is its own body, but the men of design N wear the woman's textures, and the woman of
    design J wears the man's. The texture of the first look tells it."""
    first = o["looks"][0].get("texture") or ""
    return o["side"] if not first or of_side(first, o["side"]) else {"m": "f", "f": "m"}[o["side"]]


def make(name: str) -> list:
    path, man = file_of(name), of_the_man(name)
    # The old file may belong to other details, and then nobody can read the outfit. A file that still fits stays until the new one is
    # ready, because the woman's garment may be painted at the same time, and she takes the paintings of the man's looks.
    try:
        outfit_file.load(name, more=True)
    except (SystemExit, ValueError):
        path.unlink(missing_ok=True)
    o = outfit_file.load(name)
    first = o["looks"][0]
    c = Canvas(name, 0, 1024)
    to, all_of = Original(c), groups(c)
    if first.get("layers_hang"):
        to.good &= ~to.hanging(c.part.cpu().numpy())
    old, old_all = (to.read(game_of(o, first), first["texture"], uv) for uv in (None, to.all_uv))
    lin = lambda x: np.asarray(x, float) ** 2.2  # noqa: E731
    found: dict = {}
    details = first.get("details", [])
    at = [places(c, d) for d in details]
    here = set(all_of)
    for d, i in zip(details, at):
        # A detail with `only` is a piece of another cloth, such as the sleeves of a tunic. The rest of the layer has its own colour.
        for key in [k for k in all_of if "only" in d and "material" in d and k.split("/")[0] == shared(d["in"])]:
            all_of[key] = np.setdiff1d(all_of[key], i)
    for part, (low, high) in first.get("seen_in", {}).items():
        inside = ((c.pos >= T(low)) & (c.pos <= T(high))).all(1).cpu().numpy()
        for key in [k for k in all_of if k.split("/")[0] == part]:
            all_of[key] = all_of[key][inside[all_of[key]]]
    # The first look can say that a material is another one in the other looks, such as quilts on the chest that are painted plates there.
    others = {k: {**m, **({"stained": 0} if m.get("stained") else {}), **first.get("others", {}).get(k, {})} for k, m in first["materials"].items()}
    others = {k: {a: b for a, b in m.items() if b is not None} for k, m in others.items()}
    out = []
    for r in rows(o):
        game, number = r["places"][0]
        if [game, number] in first["items"]:
            continue
        alike = 0
        texture = next((t.split(":")[1] for t in r["textures"] if t.startswith(game + ":") and of_side(t.split(":")[1], side_of(o))), None)
        if texture is None:
            say(f"  {r['row']} has no texture for this body")
            continue
        new, new_all, colours, average = to.read(game, texture), to.read(game, texture, to.all_uv), {}, {}
        his = man.get(f"{game}_{number:02}", {})
        for key, i in all_of.items():
            part, kind = key.split("/")
            p = first["materials"].get(kind, {})
            if "colour" not in p or len(i) < FEW:
                continue
            i, everywhere = found[key] = found.get(key) or sources(c, to, i, lin(p["colour"]), old, old_all)
            if len(i) < 60:
                continue
            was, now = (old_all[i], new_all[i]) if everywhere else (old[i], new[i])
            cloth, soft = (not hard(m, kind) for m in (first["materials"], others))
            before, after = max(middle(was, cloth).mean(), 0.004), middle(now, cloth).mean()
            light = np.clip(lin(p["colour"]).mean() / before, others.get(kind, p).get("least_light", 0.8), 1.6)
            if light < 1:
                # A black suit is darker than its texture, because black looks grey in the game. A red or a grey suit has to keep its light.
                light += (1 - light) * np.clip((after / before - 1.3) / 1.2, 0, 1)
            colours[key] = written_as(middle(now, cloth) * light, others.get(kind, p).get("darkest", 0.004))
            average[key] = [round(float(x), 4) for x in now.mean(0)]
            if key in his.get("average", {}) and key in his["colours"]:
                other = np.log((np.array(average[key]) + 0.004) / (np.array(his["average"][key]) + 0.004))
                most = np.abs(other).max()
                if soft and most < NEAR / 2:
                    colours[key] = his["colours"][key]
                    alike += 1
                elif not soft:
                    # The plates of the woman get the painting of the man's look, and a painting only fits the colour that it was painted
                    # on. So her plate has his colour, changed by the difference of the two textures. A small difference counts nothing.
                    much = np.clip((most - NEAR) / 0.5, 0, 1)
                    colours[key] = written_as(lin(his["colours"][key]) * np.exp(much * other))
                    alike += much == 0
        for p in o["parts"]:
            # A narrow strap is hard to find in a texture. Its outfit file can name a part of the same cloth, such as `"colour_of": "belt"`.
            mine, other = (f"{shared(x)}/{p.get('material', '')}" for x in (p["name"], p.get("colour_of", "")))
            if other in colours:
                colours[mine], average[mine] = colours[other], average[other]
        sewn: dict = {}
        for d, i in zip(details, at):
            sewn.setdefault((d["in"], d.get("material")), []).append(i[to.good[i]])
        for (part, kind), i in sewn.items():
            p, i, key = first["materials"].get(kind, {}), np.concatenate(i), f"{shared(part)}/{kind}"
            if "colour" in p and p.get("like", kind) in DYED and key not in colours and len(i) >= 60:
                # A small strap on a pocket is too narrow to read its colour. It changes as much as the original does around this place.
                colours[key] = written_as(follow(lin(p["colour"]), middle(old[i], True), middle(new[i], True)))
        # Another part can cover a strap in the original, and then its colour cannot be read either. Somebody has written it down for this look.
        colours.update({k: x for k, x in first.get("by_hand", {}).get(f"{game}_{number:02}", {}).items() if k in colours})
        for key, other in first.get("colour_of", {}).items():
            # A tab or the slot of a buckle is too narrow to read its colour. The first look can name a part whose colour it has in all other looks.
            if other in colours:
                colours[key] = colours[other]
                average.update({key: average[other]} if other in average else {})          # a detail has no average
        # What somebody has written down for one look counts more than the rule for all looks. A plate that is only drawn, such as the front of
        # a belt, has no colour from the original, so it takes what is written down. The same goes for a small clip, and for a tunic that the pieces
        # of several looks cover completely.
        known = {*colours, *here, *(f"{shared(part)}/{kind}" for part, kind in sewn)}
        colours.update({k: x for k, x in first.get("by_hand", {}).get(f"{game}_{number:02}", {}).items() if k in known})
        keep, seen = [], {}
        for k, (d, i) in enumerate(zip(details, at)):
            i = i[to.good[i]]
            if "looks" in d:
                keep += [k] if f"{game}_{number:02}" in d["looks"] else []
                continue
            if d["do"] == "lamp" and len(i) and apart(np.median(new[i], 0), np.median(old[i], 0)) > MATCH:
                continue          # this look has no lamp there
            a, b = old[i].mean(1) ** 0.45, new[i].mean(1) ** 0.45
            same = len(i) > 30 and a.std() > 0.01 and b.std() > 0.01 and np.corrcoef(a, b)[0, 1] > SAME
            if "group" in d:
                seen.setdefault(d["group"], []).append(same)
            if d["in"] == "suit" or "only" in d or shared(d["in"]) in first.get("always", ()) or same:
                keep.append(k)
        keep = [k for k, d in enumerate(details) if (np.mean(seen[d["group"]]) > TOGETHER if d.get("group") in seen else k in keep)]
        out.append({"name": f"{game}_{number:02}", "label": f"Look {number}", "items": r["places"], "game": game, "texture": texture, "of": first["name"], "details": len(details), "keep": keep, "colours": colours, "average": average,
                    **({"materials": others} if "others" in first else {})})
        say(f"  {r['row']}: {len(colours)} colours, {alike} of them are those of the man, {len(keep)} of {len(details)} details stay")
    path.parent.mkdir(exist_ok=True)
    new = path.with_suffix(".new")
    new.write_text("[\n" + ",\n".join(json.dumps(x) for x in out) + "\n]\n", encoding="utf-8", newline="\n")
    os.replace(new, path)
    say(f"{name}: {len(out)} more looks in {path.name}")
    return out


if __name__ == "__main__":
    make(sys.argv[1])
