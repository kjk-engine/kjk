"""Reads an outfit file and turns its drawings into parts on the charts.

An outfit file lists parts from the inside to the outside. Each part has these fields:

    name       its name
    on         the chart it is drawn on, see charts.py
    outline    places on that chart, in order around the part; or
    line       places along a strap, with "width" in millimetres
    kind       plate, box, strap, cloth, layer, pad, zone or solid; the kind gives the usual numbers of `KINDS`
    side       "both" mirrors the part (the usual case), "left" and "right" make one side only
    across     true for a part of the trunk that crosses the middle line and has another form on each side, such as one cord of a lacing.
               Without it, such a part is drawn on one half and mirrored into one piece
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
    clears     millimetres, for a part with `drape`. The part stays above the real outside of the part below it, such as a lid on a pouch. The
               bumps over these edges are evened out over this distance, and 2 is a good number. Without this field the form below is evened
               out over 4 mm, so the sharp edge of a pouch comes through its lid
    fair       millimetres; bends smaller than this are taken out of the form that the part gets from the original
    snug       millimetres; the cloth lies this far above the skin here, although the original is wider. A sleeve needs it at the elbow, where
               a wide sleeve would stand off like a fin when the arm bends. In a zone it pulls the suit
    rides      true for a soft part around the neck, such as a collar. It moves with the skin below it, like a part with `snug`, but it keeps
               the form of the original. Without it, bare skin shows behind the collar when the neck bends
    taper      two places along the limb, for a part with `snug`. The part keeps its width at the first place and closes on the skin at
               the second, such as a cuff that comes out from a wide guard and ends at the glove
    inside     millimetres; makes the inner side of the part this far in from its edge, for a part that stands off so that one looks into it
    bone       the bone that it follows; without it the bone with the largest share in the original
    stays      false lets the suit end below this part, as it does below a plate. A zone with `snug` needs it where it lies partly below another
               part, such as at an elbow below a ribbed sleeve. Without this field the suit of such a zone stays whole, because one looks into
               a wide cuff there. A `layer` needs it where a plate slides far above both the layer and the suit, such as a knee plate above
               trousers. The suit then ends 14 mm inside the edge of the layer there too
    seal       millimetres, for a `layer`. The suit ends this far inside its edge, also where it slides in the clips. Two layers that overlap by
               only a centimetre or two need it, such as the trousers and the boot at a knee. A narrow ring of the suit would stay between them
               and come through the boot when the knee bends far. A hard plate above such a place needs `open`, because the layers are left out
               below a plate and nothing would close the gap
    held       a strap and a distance in millimetres, such as ["knee_strap", 60], for a `layer`. The cloth moves with the strap from the upper
               edge of the strap downward, and it takes on this movement over the distance above it. A strap needs this when it lies above
               the knee joint but hangs on the shin, because the knee would come out through it in a bent leg
    hang       bones of the left side with their shares, such as {"pelvis_g": 0.3}, for a plate. It moves with these bones as well, for a plate
               whose lower end cuts into the body when somebody rolls up. The right plate takes the bones of the right side
    joint      millimetres, for a plate over a joint that bends far, such as a knee guard. The plate gets a helper joint between the bones around
               it (joints.py), so it turns half as far as the knee and stays on it. On one bone it would stand off like an open hoop. The number
               tells how far below the middle of the plate its fixed place lies. 0 is the usual number, and a larger one keeps the plate farther
               out in a bent knee. `hang` changes the shares of the bones
    shelter    true for a belt or another strap. The cloth below the strap counts as covered then, like the cloth below a plate. A stomach plate
               that ends just above the belt needs it. Without it, the cloth comes out through the lower end of the plate when the body bends
               With "outward" instead of true, the strap also covers the cloth from which the way straight outward meets the strap. A plate that
               stands far off the body needs this, because a strip of cloth between the plate and the belt lies straight below neither of them
    grips      millimetres, for a stiff part on a strap with `snug`, such as a buckle on a belt. The strap moves with the buckle below and around it,
               and goes over to the movement of the body within this distance. Without it, the belt slides away from its buckle in a somersault
    halves     true splits a closed ring into a front and a back half
    open       true for a plate that lifts off when the body moves, such as a shoulder plate. A camera can look under it then, so the suit
               is not left out below it. "tied" also ties this suit to the plate, so that it does not come out through the plate
    outer      true for a part that the original has as a loose sheet over other clothes, such as a shoulder shell over a sleeve. The part then
               takes its form from the outermost sheet alone
    also       more outlines on other charts, [{"on": "trunk", "outline": [...]}]. Trousers reach from the leg over the hip that way.
               The outlines of one part should overlap by 4 cm or more. An outline on `top` ends at the place 90 of the trunk, because the hips
               lie below the shoulders in that view. The armhole of a vest belongs on the chart `upperarm`, because the chart of the trunk
               ends at the shoulder joint with a ragged border
    onto_arm   how far an outline on the trunk may go down the upper arm, as a place on that chart, such as 30. The cap of a shoulder needs it.
               It does not help below the arm, where the side of the chest has the same places as the arm

The file itself can say `"loose": false`. Then pieces of the original that do not hang together with the rest are left out, such as
a strap around a sleeve. That helps when the outfit makes them as parts of their own.
The file itself can say `"mirror": "right"`. Then the right half of the original is used for both sides of the body, which helps when the
original is torn on the other side. The parts are not mirrored by this.
The file itself can say `"patch_folds": true`. Then the suit gets new cloth where the original folds over itself, such as at a hem, in the
crotch or below a shoulder pad (`build.patch_folds`). New garments should say it. Garments without it keep their form.
The file itself can say `"hidden_below": 50`. Then a sheet of the suit that reaches more than 50 mm into the body stays there. The cover of a
hole below a shoulder cap is such a sheet, and nobody sees it. Without the field it is lifted out through the skin, and it can come out through
the vest below the arm as a jagged edge.
The file itself can have `windows`, a list of places at the back where the original has several sheets on top of each other. A plate of the
original can end in a pocket there, and a strap that lies across the pocket gets a dent. `"windows": [[6, 96.2, 102.2]]` replaces the cloth
of the suit from 96.2 to 102.2 cm above the floor by one smooth sheet. The sheet reaches 6 cm to both sides of the middle (`build.mended`).
The file itself can say `"sew_slits": true`. Many originals have a slit around the arm below the shoulder, and its edge often passes one point
twice. With this field such a slit is sewn together. Without it, the slit gets a cover like a hole, and the suit is torn there when it is
lifted off the skin. New garments should say it. Garments without it keep their form. A slit may be up to 12 mm wide. A number in place of
`true` is another width in millimetres. When the build log says "closed a hole" of 40 cm or more at an upper arm, this field is missing or too small.
The file itself can say `"open_sink"`. In the smallest mesh the suit lies 11 mm lower, so that it stays below the plates. Where no plate, pad or
layer is near, it lies only 3 mm lower, so that a bare trouser leg keeps its width and a strap does not hang in the air around it. This field
is another number for these 3 mm. No garment has needed it yet.
The field `"smallest"` is the number of triangles in the smallest mesh. The usual number is 2,000, and 2,500 is the limit. A garment with very
many parts, or with a skirt of plates, may need more than 2,000 so that no gaps open between its parts.
The field `"middle"` is the number of triangles in the middle mesh. The usual number is 8,000, and 10,000 is the limit. With more than 100 parts,
a few triangles get too large, and the cloth below comes through them in a bent joint. The woman's armor F has 9,500.
The field `"largest"` is the number of triangles in the largest mesh. The usual number is 30,000, and 35,000 is the limit. A robe has wide
cloth and about a hundred small parts, and its round chest shows corners when the cloth gets too few of the triangles.
The field `"clearance"` is a distance in millimetres, such as 5. It tells how far the cloth stays below the stiff plates in the test clips.
Without the field, the cloth stays 1.5 mm below them, and the long triangles of the two smaller meshes can still come through. Where the cloth
lies close to a plate in the base pose, it keeps 70 % of that distance instead. The cloth beside a plate then moves by
a few millimetres at most, and the plates stay where they are.
The field `"one_waist"` is a number of millimetres, such as 20. All soft layers at the waist then get the same weights, evened out over this
distance, and bend together (`bind.one_waist`). It helps where a band is sewn around a loose vest, as on the armor K, whose vest came out of the
band in a high kick to the side. Without the field the layers keep their own weights. That is better for the armors G and BM.
The field `"arms_out"` is a number of degrees, such as 4. The upper arms are turned outward by this much while the outfit is worn, because
the arms of thick clothes otherwise go into the belt, the tunic and the hip in calm movements. The turn is whole while an upper arm hangs down.
It goes away when the arm is raised, when the hands come together, and when a hand follows a blade or aims a gun (`arms_out.py`). Without the
field, the arms stay as the clips of the games have them.
The field `gloves` can say `"fingers"`. It tells how much the joints of the fingers count in the two smaller meshes. The usual value is 2, so
that a closed hand has no holes.
The file itself can have `neck_fill`, which is a line like `neck`. It helps when a hood or a wide collar of the original stands far away from
the neck of our body. The original is cut along that line, and the opening gets a smooth cover. The cover is then cut where it comes
`neck_gap` millimetres near the skin of the neck (default 4). The line `neck` still cuts as before, so it can stay far up where the cover ends.

A part of the trunk whose outline crosses the middle line is mirrored into one single part. An outline that goes around a limb by
360 degrees or more is a closed ring.

A `zone` has no thickness. It is a place on the suit with its own material. A zone with a `fair` above 0 also smooths the form of the original
there before any part is made. It takes away things that the original has as bumps and that become parts of their own, such as
a belt or pockets, and creases where the original is broken.
Where the smoothing comes too near to the skin, the build lifts the cloth again. With `"keep_off": false`, a zone goes without this lift.
An armpit needs this when the lid of a hole lies deep inside the body there, because the lift would bring it out in patches.

A zone with `form` forgets the form of the original there. The surface is laid smoothly over our body before any part is made, and all parts
lie on it. The field holds rows with a place along the limb and the distance to the skin in millimetres, such as [[20, 8], [38, 17], [112, 12]].
It helps where the original has ledges, such as the hem of a jacket, or torn places. The cloth goes straight over the hollows of the body.
The file itself can then say `"surface": ["k1", "pmbdm"]`. The parts lie on the surface of that garment, which has to be whole, and the zones
with `form` give it the distances of the garment that is remade. The pictures of the original and the places in the game stay those of `model`.

A zone with a `line` and `"stripe": true` is a stripe that is sewn along a limb, such as on trousers. Its lines on several charts are joined
into one curve, so it keeps its width over the hip, the knee and the elbow. The width is the one of the first line.

Other files can be used with `"like": "<name>"`. The outfit then has all parts of that file, and only what differs is written again.
`"like": ["<name>", "<name>", ...]` takes the first file with everything that it is like itself, and then the changes of the other files.
The parts that several outfits have in common lie in files such as `crew_man.json`, which are no outfits of their own. Their materials and
details lie in the field `"shared"`, and every look of the outfit gets them.

A `layer` is a large piece of clothing over the suit, such as a vest or trousers. Plates lie on it, and it is left out below them.
A `pad` is a soft thing that is sewn on another part, such as a pocket. It moves with the part that it lies on.
A `solid` is a thing with a form of its own, such as a backpack, a canister or a metal ring. It has no outline on a chart, and `solids.py`
describes its fields. It names its `bone`, or with `on_top_of` the hard part that carries it.
"""
from __future__ import annotations

from copy import copy
from dataclasses import dataclass, field

import numpy as np

import outlines
from outfit_file import load  # noqa: F401

FLAT = ("trunk", "top", "shoulder", "hand")          # charts that do not go around a limb
FLOOR = {"top": 90, "upperarm": 60}          # the place on the trunk where a further outline on this chart ends

KINDS = {
    "plate": {"lift": 2.0, "thick": 6.0, "round": 2.5, "corner": 4.0, "fair": 35.0, "stiff": 4.0, "apart": 3.5, "material": "plate", "hard": True},
    "box": {"lift": 0.0, "thick": 8.0, "round": 2.2, "corner": 3.0, "fair": 40.0, "stiff": 3.0, "apart": 3.5, "material": "plate", "hard": True},
    "strap": {"lift": 0.3, "thick": 2.6, "round": 1.0, "corner": 2.0, "fair": 10.0, "material": "leather", "hard": False},
    "cloth": {"lift": 0.6, "thick": 2.4, "round": 1.2, "corner": 5.0, "fair": 8.0, "material": "cloth", "hard": False},
    "layer": {"lift": 0.6, "thick": 2.6, "round": 1.3, "corner": 5.0, "fair": 8.0, "material": "leather", "hard": False, "layer": True},
    "pad": {"lift": 0.0, "thick": 8.0, "round": 4.0, "corner": 6.0, "fair": 8.0, "material": "leather", "hard": False},
    "solid": {"lift": 0.0, "thick": 5.0, "round": 2.0, "corner": 4.0, "fair": 0.0, "apart": 0.0, "material": "steel", "hard": True},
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
    floor: float = -9.0                               # the height in metres where a further outline ends, see `FLOOR`

    def places(self, ch) -> np.ndarray:
        """The places of all points of the surface on this part's chart, in metres."""
        return self.metres(ch, ch.u, ch.t)

    def metres(self, ch, u, t) -> np.ndarray:
        u = np.asarray(u, float)
        if self.limb == "trunk":
            u = np.abs(u) if self.joined else u * self.sign
            if self.p.get("across"):
                middle = np.degrees(self.line[:, 0].mean() / ch.radius)
                u = middle + (u - middle + 180) % 360 - 180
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
            d = np.maximum(d, np.minimum(other.depth(c, q), q[:, 1] - other.floor))
        return d

    def rim(self, ch, q) -> tuple:
        """How far places in space lie inside the part, and where along its edge the nearest point of the edge lies."""
        u, t = ch.place(q)
        d, r = self.inside(ch, u, t), outlines.along(self.metres(ch, u, t), self._open(ch) if self.joined else self.line)[1]
        for c, other in self.more:
            d2, r2 = other.rim(c, q)
            d2 = np.minimum(d2, q[:, 1] - other.floor)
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
    return q, ring, not d.get("across") and limb in ("trunk", "top") and (raw[:, 0].min() < 0 or limb == "trunk" and raw[:, 0].max() > 180)


def make(outfit: dict, charts: dict) -> list[Part]:
    out = []
    for d in outfit["parts"]:
        if "form" in d and d.get("kind") != "solid" and not ("outline" in d or "line" in d):
            continue          # `costume.py` makes cords, studs and beads without a drawing on a chart
        kind = d.get("kind", "plate")
        p = {**KINDS[kind], **{k: v for k, v in d.items() if k not in ("outline", "line")}}
        limb, side = d.get("on", "trunk") if kind == "solid" else d["on"], d.get("side", "both")
        # A solid thing has no outline. It lies on no place of the chart, and it is made once, unless `side` asks for a pair.
        q, ring, whole = (np.full((3, 2), 99.0) + np.eye(3, 2), None, "side" not in d) if kind == "solid" else drawing(d, p, charts)
        signs = (1,) if whole or side == "left" else (-1,) if side == "right" else (1, -1)
        for s in signs:
            tag = "" if whole else "_l" if s > 0 else "_r"
            out.append(Part(d["name"] + tag, kind, limb, s, q, whole, p, ring=ring))
            # A single piece of the trunk, such as a vest, has the outline of its armhole on both arms.
            for e, way in [(e, q) for e in d.get("also", []) if kind != "solid" for q in ((1, -1) if whole and e["on"] not in ("trunk", "top") else (s,))]:
                line, turn, both = drawing(e, p, charts)
                other = Part(out[-1].name, kind, e["on"], way, line, both, p, ring=turn)
                if e["on"] in FLOOR:
                    # The view from above also meets the hips below the shoulders, and they are no place of this outline.
                    low, high = charts["trunk", 1].place(np.array([[0, 0, 0], [0, 1.0, 0]]))[1]
                    other.floor = (FLOOR[e["on"]] - low) / (high - low)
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
    """The chart that a part is drawn on. When the part has more outlines on other charts or reaches onto the arm, it also covers those places."""
    arm = part.p.get("onto_arm") if part.limb == "trunk" else None
    if part.more or arm is not None:
        if part.whole is None:
            own = charts[part.limb, 1 if part.limb in ("trunk", "top") else part.sign]
            part.whole = copy(own)
            part.whole.edge, part.whole.on = None, own.on.copy()
            for c, other in part.more:
                i = np.nonzero(c.on & ~own.on)[0]
                part.whole.on[i[other.inside(c, c.u[i], c.t[i]) > -0.03]] = True
            for way in ((1, -1) if part.joined else (part.sign,)) if arm is not None else ():
                part.whole.on |= charts["upperarm", way].on & (charts["upperarm", way].t < arm)
        return part.whole
    return charts[part.limb, 1 if part.limb in ("trunk", "top") else part.sign]
