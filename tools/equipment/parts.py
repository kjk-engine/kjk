"""Reads an outfit file and turns its drawings into parts on the charts.

An outfit file lists parts from the inside to the outside. Each part has these fields:

    name       its name
    on         the chart it is drawn on, see charts.py
    outline    places on that chart, in order around the part; or
    line       places along a strap, with "width" in millimetres
    kind       plate, box, strap, cloth, layer, pad or zone; the kind gives the usual numbers of `KINDS`
    side       "both" mirrors the part (the usual case), "left" and "right" make one side only
    lift       millimetres between the suit and the inner side of the part
    thick      millimetres of thickness
    round      millimetres of the rounded edge. At a hard part it is the width of the slope between the wall and the face, at most 2.5
    edge       "crisp" or "round". Hard parts have a crisp edge without this key, and soft parts have a round one. A few hard parts are really
               round in the original, and a belt of thick leather has a crisp edge although it is soft
    apart      millimetres; two hard parts that lie beside each other keep a gap of this width between them, even when their outlines touch.
               Parts that lie on top of or `over` each other, and outlines that cover each other by more than 12 mm, are left alone
    stiff      millimetres; a hard part is drawn as a sheet with few bends, and it moves by at most this much from the form of the
               original for that. 0 keeps the form of the original
    corner     millimetres of the rounded corners of the outline
    material   the name of the material
    on_top_of  the part that it lies on; its lift is then measured from the outside of that part
    over       names of parts that lie partly below this one, which lift it there
    taut       millimetres; a belt is pulled tight over the parts below it, so it bridges gaps of this size between them
    drape      true for a soft part that hangs over the rounded edge of the part it lies on, such as the flap of a pocket
    fair       millimetres; bends smaller than this are taken out of the form that the part gets from the original
    snug       millimetres; the cloth lies this far above the skin here, although the original is wider. A sleeve needs it at the elbow, where
               a wide sleeve would stand off like a fin when the arm bends. In a zone it pulls the suit
    taper      two places along the limb, for a part with `snug`. The part keeps its width at the first place and closes on the skin at
               the second, such as a cuff that comes out from a wide guard and ends at the glove
    inside     millimetres; makes the inner side of the part this far in from its edge, for a part that stands off so that one looks into it
    bone       the bone that it follows; without it the bone with the largest share in the original
    halves     true splits a closed ring into a front and a back half
    open       true for a plate that lifts off when the body moves, such as a shoulder plate. A camera can look under it then, so the suit
               is not left out below it
    outer      true for a part that the original has as a loose sheet over other clothes, such as a shoulder shell over a sleeve. The part then
               takes its form from the outermost sheet alone
    also       more outlines on other charts, [{"on": "trunk", "outline": [...]}]. Trousers reach from the leg over the hip that way.
               The outlines of one part should overlap by 4 cm or more

The file itself can say `"loose": false`. Then pieces of the original that do not hang together with the rest are left out, such as
a strap around a sleeve. That helps when the outfit makes them as parts of their own.
The file itself can say `"mirror": "right"`. Then the right half of the original is used for both sides of the body, which helps when the
original is torn on the other side. The parts are not mirrored by this.
The file itself can say `"patch_folds": true`. Then the suit gets new cloth where the original folds over itself, such as at a hem, in the
crotch or below a shoulder pad (`build.patch_folds`). New garments should say it. Garments without it keep their form.

A part of the trunk whose outline crosses the middle line is mirrored into one single part. An outline that goes around a limb by
360 degrees or more is a closed ring.

A `zone` has no thickness. It is a place on the suit with its own material. A zone with a `fair` above 0 also smooths the form of the original
there before any part is made. It takes away things that the original has as bumps and that become parts of their own, such as
a belt or pockets, and creases where the original is broken.

A zone with a `line` and `"stripe": true` is a stripe that is sewn along a limb, such as on trousers. Its lines on several charts are joined
into one curve, so it keeps its width over the hip, the knee and the elbow. The width is the one of the first line.

Other files can be used with `"like": "<name>"`. The outfit then has all parts of that file, and only what differs is written again.
`"like": ["<name>", "<name>", ...]` takes the first file with everything that it is like itself, and then the changes of the other files.
The parts that several outfits have in common lie in files such as `crew_man.json`, which are no outfits of their own. Their materials and
details lie in the field `"shared"`, and every look of the outfit gets them.

A `layer` is a large piece of clothing over the suit, such as a vest or trousers. Plates lie on it, and it is left out below them.
A `pad` is a soft thing that is sewn on another part, such as a pocket. It moves with the part that it lies on.
"""
from __future__ import annotations

from copy import copy
from dataclasses import dataclass, field

import numpy as np

import outlines
from outfit_file import load  # noqa: F401

FLAT = ("trunk", "top", "shoulder", "hand")          # charts that do not go around a limb

KINDS = {
    "plate": {"lift": 2.0, "thick": 6.0, "round": 2.5, "corner": 4.0, "fair": 35.0, "stiff": 4.0, "apart": 3.5, "material": "plate", "hard": True},
    "box": {"lift": 0.0, "thick": 8.0, "round": 2.2, "corner": 3.0, "fair": 40.0, "stiff": 3.0, "apart": 3.5, "material": "plate", "hard": True},
    "strap": {"lift": 0.3, "thick": 2.6, "round": 1.0, "corner": 2.0, "fair": 10.0, "material": "leather", "hard": False},
    "cloth": {"lift": 0.6, "thick": 2.4, "round": 1.2, "corner": 5.0, "fair": 8.0, "material": "cloth", "hard": False},
    "layer": {"lift": 0.6, "thick": 2.6, "round": 1.3, "corner": 5.0, "fair": 8.0, "material": "leather", "hard": False, "layer": True},
    "pad": {"lift": 0.0, "thick": 8.0, "round": 4.0, "corner": 6.0, "fair": 8.0, "material": "leather", "hard": False},
    "zone": {"lift": 0.0, "thick": 0.0, "round": 0.0, "corner": 4.0, "fair": 0.0, "material": "cloth", "hard": False},
}


@dataclass
class Part:
    name: str
    kind: str
    limb: str
    sign: int
    line: np.ndarray          # the outline in metres on the chart
    joined: bool              # drawn on one half and mirrored into one piece
    p: dict
    more: list = field(default_factory=list)          # the other outlines of the part, as (chart, part)
    ring: float | None = None                         # the middle of a closed ring in degrees
    whole: object = None                              # the chart of a part with several outlines, see `chart_of`
    beside: list = field(default_factory=list)        # the hard parts beside it on the same chart, see `keep_apart`

    def places(self, ch) -> np.ndarray:
        """The places of all points of the surface on this part's chart, in metres."""
        return self.metres(ch, ch.u, ch.t)

    def metres(self, ch, u, t) -> np.ndarray:
        u = np.asarray(u, float)
        if self.limb == "trunk":
            u = np.abs(u) if self.joined else u * self.sign
        elif self.limb == "top":
            u = np.abs(u) if self.joined else u * self.sign
        elif self.limb not in ("shoulder", "hand"):
            middle = np.degrees(self.line[:, 0].mean() / ch.radius) if self.ring is None else self.ring
            u = middle + (u - middle + 180) % 360 - 180
        return ch.metres(u, t)

    def inside(self, ch, u=None, t=None) -> np.ndarray:
        """How far each point lies inside the outline, in metres. Points outside have negative numbers.

        Between two parts that lie beside each other, the line in the middle of their outlines is the border, less half of the gap."""
        d = own = self.alone(ch, u, t)
        for other in self.beside:
            d = np.minimum(d, (own - other.alone(ch, u, t) - self.p["apart"] / 1000) / 2)
        return d

    def alone(self, ch, u=None, t=None) -> np.ndarray:
        """`inside` for the outline as it is written in the outfit file."""
        p = self.places(ch) if u is None else self.metres(ch, u, t)
        d = outlines.distance(p, self.line)
        if self.joined:
            # Beyond the middle line lies the mirrored half and not a border.
            axis = 0.0 if self.line[:, 0].min() < 0 else np.pi * ch.radius
            far = np.abs(p[:, 0] - axis)
            near = outlines.distance(p, self._open(ch))
            d = np.where(far < 0.1, near, d)
        return d

    def depth(self, ch, q) -> np.ndarray:
        """How far places in space lie inside the part, with all of its outlines."""
        d = self.inside(ch, *ch.place(q))
        for c, other in self.more:
            d = np.maximum(d, other.depth(c, q))
        return d

    def rim(self, ch, q) -> tuple:
        """How far places in space lie inside the part, and where along its edge the nearest point of the edge lies."""
        u, t = ch.place(q)
        d, r = self.inside(ch, u, t), outlines.along(self.metres(ch, u, t), self._open(ch) if self.joined else self.line)[1]
        for c, other in self.more:
            d2, r2 = other.rim(c, q)
            d, r = np.maximum(d, d2), np.where(d2 > d, r2, r)
        return d, r

    def _open(self, ch) -> np.ndarray:
        """The outline with its ends far beyond the middle line, so that this line is no border."""
        q = self.line.copy()
        if q[:, 0].min() < 0:
            q[q[:, 0] < 0, 0] = -0.3
        end = np.pi * ch.radius
        if self.limb != "top" and q[:, 0].max() > end:
            q[q[:, 0] > end, 0] = end + 0.3
        return q


def drawing(d: dict, p: dict, charts: dict) -> tuple:
    """The outline of a part in metres, the middle of a closed ring, and whether it is drawn on one half and mirrored into one piece."""
    limb = d["on"]
    ch = charts[limb, 1]
    raw = np.array(d.get("outline") or d["line"], float)
    q = ch.metres(raw[:, 0], raw[:, 1])
    if "line" in d:
        q = outlines.band(q, d["width"] / 1000)
    ring = None
    if limb not in FLAT and np.ptp(raw[:, 0]) >= 360:
        # A closed ring has no ends. Its outline goes on far enough beyond both of them.
        ring = float(raw[:, 0].min() + raw[:, 0].max()) / 2
        q = outlines.endless(q, 2 * np.pi * ch.radius, np.radians(ring) * ch.radius)
    q = outlines.rounded(q, p["corner"] / 1000)
    return q, ring, limb in ("trunk", "top") and (raw[:, 0].min() < 0 or limb == "trunk" and raw[:, 0].max() > 180)


def make(outfit: dict, charts: dict) -> list[Part]:
    out = []
    for d in outfit["parts"]:
        kind = d.get("kind", "plate")
        p = {**KINDS[kind], **{k: v for k, v in d.items() if k not in ("outline", "line")}}
        limb, side = d["on"], d.get("side", "both")
        q, ring, whole = drawing(d, p, charts)
        signs = (1,) if whole or side == "left" else (-1,) if side == "right" else (1, -1)
        for s in signs:
            tag = "" if whole else "_l" if s > 0 else "_r"
            out.append(Part(d["name"] + tag, kind, limb, s, q, whole, p, ring=ring))
            for e in d.get("also", []):
                line, turn, both = drawing(e, p, charts)
                other = Part(out[-1].name, kind, e["on"], s, line, both, p, ring=turn)
                out[-1].more.append((chart_of(other, charts), other))
    keep_apart(out, charts)
    return out


def keep_apart(ps: list, charts: dict) -> None:
    """Finds the hard parts that lie beside each other, so that `Part.inside` leaves a gap between them."""
    known = {p.p["name"]: p.p for p in ps}

    def down(p) -> list:
        """The part and all parts that it stands on."""
        out = [p.p["name"]]
        while known[out[-1]].get("on_top_of"):
            out.append(known[out[-1]]["on_top_of"])
        return out

    def lies_on(a, b) -> bool:
        return b.p["name"] in down(a) or any(q in known[k].get("over", []) for k in down(a) for q in down(b))

    hard = [p for p in ps if p.p["hard"] and p.p.get("apart", 0) > 0 and p.limb != "hand"]
    own = lambda p: charts[p.limb, 1 if p.limb in ("trunk", "top") else p.sign]  # noqa: E731
    # Every fourth point of the surface is enough to see where two outlines meet.
    depths = [p.alone(ch, ch.u[ch.on][::4], ch.t[ch.on][::4]) for p, ch in ((p, own(p)) for p in hard)]
    for i, a in enumerate(hard):
        for j, b in enumerate(hard[:i]):
            ch = own(a)
            if a.limb != b.limb or a.name == b.name or ch.limb not in ("trunk", "top") and a.sign != b.sign or lies_on(a, b) or lies_on(b, a):
                continue
            deep = np.minimum(depths[i], depths[j]).max()
            if -0.006 < deep < 0.012:
                a.beside.append(b)
                b.beside.append(a)


def chart_of(part: Part, charts: dict):
    """The chart that a part is drawn on. When the part has more outlines on other charts, the chart also covers their places."""
    if part.more:
        if part.whole is None:
            own = charts[part.limb, part.sign]
            part.whole = copy(own)
            part.whole.edge, part.whole.on = None, own.on.copy()
            for c, other in part.more:
                i = np.nonzero(c.on & ~own.on)[0]
                part.whole.on[i[other.inside(c, c.u[i], c.t[i]) > -0.03]] = True
        return part.whole
    return charts[part.limb, 1 if part.limb in ("trunk", "top") else part.sign]
