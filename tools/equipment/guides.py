"""Makes the simple sheets that the game simulates for the loose parts of an outfit.

    python guides.py i_m

The skirt of a robe gets one sheet, the guide. It goes around the hips like a ring, is held at the belt, ends at the hem and is
open at the slit. A skirt of one panel that wraps around the hips is open from the second row of points down, in the middle of
the place where its two ends lie on each other. The engine treats fine points that lie less than 2.6 mm apart as one point, and just below
the belt the two ends lie that close together, so there they move as one. All panels of the skirt follow the same guide, so two panels that lie on each other can never pass through
each other. `docs/EQUIPMENT-BUILD.md` describes the format under `cloth`.

The outfit file says in `layers.skirt.guide` how the guide looks:

    columns   the number of points around the hips
    rows      the number of points from the belt down to the hem
    first     how much longer the gap below the belt is than the next ones. A thigh that rises above the belt pushes the first row
              away from the held points, and a longer gap gives way more easily
    ease      how much wider the guide is than the cloth, in millimetres of the radius from 10 cm below the belt down
    seat      the same for the back. The seat gets longer when a leg goes forward, so the skirt needs more width there
    slip      three numbers. The skirt may slip under the belt over the thighs, between these two angles on both sides. The third number
              tells how firmly the belt holds it there, from 0 to 1. A thigh that rises above the belt then pulls the skirt out a
              little instead of stretching it
    soft      over how many millimetres below the belt the points of the light meshes go over from the bones to the guide
    fold      how firmly the cloth keeps itself flat, from 0 to 1. Without this key it is soft wool with 0.06. Leather that lies on
              a raised heel crumples below about 0.35
    test_gap  the distance between two test points of the cloth, in metres. Without this key it is 0.052, and 0.070 for a coat over a
              skirt. Fewer test points save time, about 0.33 ms per frame for each 100, but a leg comes through sooner. The part of a
              skirt that a coat hides has 0.080 or this distance, whichever is larger. Try it with `cloth-check`
    arm       true when the arms are obstacles like any other for a skirt that a flip or a fall has turned over the waist. Without
              this key they press it against the body, and they come through it then
    crease    true when the drawn cloth comes all the way out of the crease between two parts of the body that meet, such as the
              calf and the seat of a kneeling character
    hilt      true when a skirt that falls down over a hilt or a blade lies on it like a tent
    spread    true when a skirt stays open where a leg would gather it below the belt. Without this key, a soft skirt with a few wide
              columns folds shut there and comes through itself. Some skirts get worse with it, so try it with `cloth-check`
    web       true when cloth in front of the legs may not get behind them between the two legs, and cloth behind them not in front.
              The front flaps of an open coat blow back there otherwise, and a leg then comes down on their outer side
    lap       true when the drawn cloth of a skirt comes out of the belly and the hips as the thighs come up to the chest, as in a
              flip. It takes more time for a skirt that lies close to the body, so measure the time with `cloth-check`
"""
from __future__ import annotations

import sys

import numpy as np

import onto_body
import parts as pt
from common import BUILD, core, save, say

STEP = core.smoothstep
ABOVE = -1               # The share of a point that lies on the cloth. The bones carry it, as with the share 0.
MOST = 250               # The game allows this many points for one outfit.
RULES = ("arm", "crease", "hilt", "spread", "web", "lap")  # The rules of the solver that a garment can ask for.
NUMBERS = ("fold", "test_gap")               # The numbers of the solver that a garment can set.


def wool(g: dict) -> dict:
    """The keys in `NUMBERS` and `RULES` that a guide has, for its file. Every program that writes a guide adds them."""
    return {k: np.array(g[k], np.float32) for k in NUMBERS if k in g} | {k: np.array(True) for k in RULES if g.get(k)}


def lower_edge(p: dict, u):
    """The height of the hem at the angles `u` in degrees, from -180 to 180. Where two panels lie on each other, the lower one counts."""
    out = np.full(len(u), 9.0)
    for side in ("whole",) if "whole" in p else ("left", "right"):
        q = np.array([a[:2] for a in p[side]], float)
        if side == "whole":
            # The outline of a whole panel starts at an upper corner. Its hem runs from the second point to the one with the largest angle.
            q = q[1 : q[:, 0].argmax() + 1]
        for turn in (-360, 0, 360):
            on = (u + turn >= q[0, 0]) & (u + turn <= q[-1, 0])
            out[on] = np.minimum(out[on], np.interp(u[on] + turn, q[:, 0], q[:, 1] / 100))
    return out


def belt_low(o: dict) -> float:
    """The height of the lower edge of the belt."""
    import charts
    import fine

    s = fine.load(o["game"], o["model"], o["side"])
    trunk = charts.every(s, o["side"])["trunk", 1]
    return onto_body.skin(o["side"]).crotch + trunk.length / 100 * min(a[1] for p in o["parts"] if p["name"] == "belt" for a in p["outline"])


def on_cloth(o: dict) -> set:
    """The parts that lie on the skirt: the belt that covers its top, and everything else on the same map."""
    maps = {p["on"] for p in o["parts"] if "skirt" in p.get("covers", [])}
    return {p["name"] for p in o["parts"] if p.get("on") in maps and ("form" not in p or p.get("kind") == "solid")}


class Ring:
    """The guide of a skirt on its map: columns of points from the belt to the hem, open below the slit."""

    def __init__(self, p: dict, top: float) -> None:
        g = p.get("guide", {})
        n, rows = g.get("columns", 24), g.get("rows", 9)
        self.p, self.top, self.axis, self.mean = p, top, np.array([0, 0, p.get("middle", -8) / 1000]), p.get("radius", 170) / 1000
        # Behind, the panels end at a slit. Its upper end is where the edges of the two panels cross. A whole panel is open below
        # its first free row, and not behind. The angles of the ring start at `turn` on the body, so that the ring still ends at -180 and 180.
        whole, self.turn = "whole" in p, 0.0
        if whole:
            edge = np.array([a[0] for a in p["whole"]], float)
            self.open, self.slit, self.turn = 0.0, top, (edge.min() + edge.max()) / 2
        else:
            edge = np.array([a[:2] for a in p["left"]], float)
            self.open = 180 - edge[edge[:, 0] < 180][-2, 0]
            self.slit = float(np.interp(181.5, edge[:, 0], edge[:, 1])) / 100
        # More columns stand where the hem runs up or down.
        u = np.linspace(-180 + self.open, 180 - self.open, 4001)
        h = lower_edge(p, u + self.turn)
        way = np.r_[0, np.cumsum(np.radians(np.diff(u)) * self.mean + 0.35 * np.abs(np.diff(h)))]
        self.u = np.interp(np.linspace(0, way[-1], n), way, u)
        # The notch in front is a corner of the hem.
        if not whole:
            self.u[np.abs(self.u).argmin()] = 0
            self.u = (self.u - self.u[::-1]) / 2
        self.h = lower_edge(p, self.u + self.turn)
        # One row lies at the upper end of the slit, so that the cloth above it is whole and the cloth below it is open.
        end = 1.0 if whole else (top - self.slit) / (top - self.h[0])
        above = rows - 1 if whole else int(np.clip(round(end * (rows - 1)), 1, rows - 2))
        gap = np.r_[g.get("first", 1), np.ones(above - 1)]
        self.s = np.r_[0, np.cumsum(gap) / gap.sum() * end, np.linspace(end, 1, rows - above)[1:]]
        above = 1 if whole else above
        y = top - self.s[None] * (top - self.h[:, None])                                   # columns x rows
        self.id = np.arange(n * rows).reshape(n, rows)
        # Above the slit the first and the last column are the same points.
        same = np.arange(rows) <= above
        self.id[-1, same] = self.id[0, same]
        used, back = np.unique(self.id, return_inverse=True)
        self.id = back.reshape(n, rows)
        uu = np.repeat(self.u[:, None], rows, 1)
        uu[0, same] = -180
        on_body = (self.u + self.turn + 180) % 360 - 180 if whole else self.u
        uu = (uu + self.turn + 180) % 360 - 180 if whole else uu
        self.flat = np.stack([uu.ravel(), y.ravel()], 1)[used]
        self.held = np.isin(np.arange(len(used)), self.id[:, 0]).astype(np.float32)
        if "slip" in g:
            near, far, much = g["slip"]
            self.held[np.unique(self.id[(np.abs(on_body) >= near) & (np.abs(on_body) <= far), 0])] = much
        a, b, c, d = self.id[:-1, :-1], self.id[1:, :-1], self.id[:-1, 1:], self.id[1:, 1:]
        # The two halves have mirrored diagonals, so that the cloth moves in the same way on both sides.
        left = (self.u[:-1] + self.u[1:] > 0)[:, None] & np.ones_like(a, bool)
        one = np.where(left[..., None, None], np.stack([np.stack([a, c, d], -1), np.stack([a, d, b], -1)], 2), np.stack([np.stack([a, c, b], -1), np.stack([b, c, d], -1)], 2))
        self.f = one.reshape(-1, 3)
        gap = np.nonzero(same)[0]
        if len(self.f) and len(used) > MOST:
            raise SystemExit(f"The guide has {len(used)} points, and the game allows {MOST}.")
        self.closed = len(gap)

    def polar(self, x):
        q = x - self.axis
        return np.degrees(np.arctan2(q[:, 0], q[:, 2])), np.hypot(q[:, 0], q[:, 2]), x[:, 1]

    def links(self, x, side, angle=None):
        """The four guide points of each place, and how much each one carries. `side` is 1 for the panel that ends at the character's
        left of the slit, -1 for the other one and 0 for everything else. Below the upper end of the slit, a panel stays on its side.
        `angle` tells for a whole panel where each place lies on it (`along_panel`)."""
        u, _, y = self.polar(x)
        if angle is not None:
            u, side = angle - self.turn, np.zeros(len(x))
        low = y < self.slit
        u = np.where(low & (side > 0) & (u < -90), u + 360, np.where(low & (side < 0) & (u > 90), u - 360, u))
        # Between the last column and the first one there is a cell only above the slit. Its places belong to the nearer column.
        u = np.clip(u, self.u[0], self.u[-1])
        k = np.clip(np.searchsorted(self.u, u) - 1, 0, len(self.u) - 2)
        t = np.clip((u - self.u[k]) / (self.u[k + 1] - self.u[k]), 0, 1)
        h = self.h[k] * (1 - t) + self.h[k + 1] * t
        s = np.clip((self.top - y) / np.maximum(self.top - h, 1e-3), 0, 1)
        r = np.clip(np.searchsorted(self.s, s, side="right") - 1, 0, len(self.s) - 2)
        q = (s - self.s[r]) / (self.s[r + 1] - self.s[r])
        return np.stack([self.id[k, r], self.id[k + 1, r], self.id[k, r + 1], self.id[k + 1, r + 1]], 1), np.stack([(1 - t) * (1 - q), t * (1 - q), (1 - t) * q, t * q], 1)


def along_panel(ring: Ring, x, f, where):
    """The angle of the places `where` on a whole panel. The two ends of the panel lie on each other, so the angle around the body does not
    tell them apart. This goes from point to point along the panel, with the points `x` and the triangles `f`, and counts on beyond 180."""
    from scipy.sparse import coo_matrix
    from scipy.sparse.csgraph import breadth_first_order

    ids, g = np.unique(f, return_inverse=True)
    g, u = g.reshape(-1, 3), ring.polar(x[ids])[0]
    e = np.concatenate([g[:, [0, 1]], g[:, [1, 2]], g[:, [2, 0]]])
    order, before = breadth_first_order(coo_matrix((np.ones(len(e)), (e[:, 0], e[:, 1])), (len(ids),) * 2), 0, directed=False)
    if len(order) < len(ids):
        raise SystemExit("The skirt is one panel, but its mesh has more than one piece.")
    out = u.copy()
    for k in order[1:]:
        out[k] = out[before[k]] + (u[k] - u[before[k]] + 180) % 360 - 180
    out += 360 * np.round((ring.turn - (out.min() + out.max()) / 2) / 360)
    return out[core.B.cKDTree(x[ids]).query(where)[1]]


def make(name: str) -> dict | None:
    """Writes cloth.npz for an outfit with a skirt."""
    o = pt.load(name)
    p = o.get("layers", {}).get("skirt")
    if not p:
        return None
    with np.load(BUILD / name / "parts.npz") as z:
        m = {k: z[k] for k in ("source", "point_part", "names", "deep", "f", "part")}
    with np.load(BUILD / name / "bind.npz") as z:
        b = {k: z[k] for k in z.files}
    top = belt_low(o) + 0.004
    ring = Ring(p, top)
    mine = [k for k, n in enumerate(m["names"]) if str(n).startswith("skirt")]
    ids = np.nonzero(np.isin(m["point_part"], mine))[0]
    u, r, y = ring.polar(m["source"][ids])
    # The guide lies in the middle of the panels.
    flat = lambda u, y: np.c_[np.sin(np.radians(u)) * ring.mean, np.cos(np.radians(u)) * ring.mean, y]  # noqa: E731
    d, i = core.B.cKDTree(flat(u, y)).query(flat(*ring.flat.T), k=24)
    w = 1 / (d + 0.003) ** 2
    w /= w.sum(1, keepdims=True)
    rr, a = (r[i] * w).sum(1), np.radians(ring.flat[:, 0])
    # The guide is wider than the cloth, so that a leg has room to swing.
    g = p.get("guide", {})
    behind = STEP(90, 140, np.abs(ring.flat[:, 0]))
    rr = rr + (g.get("ease", 0) * (1 - behind) + g.get("seat", g.get("ease", 0)) * behind) / 1000 * STEP(0, 0.1, top - ring.flat[:, 1])
    v = ring.axis * [1, 0, 1] + np.c_[np.sin(a) * rr, ring.flat[:, 1], np.cos(a) * rr]
    n = core.normals(v, ring.f)
    if ((v - ring.axis) * n)[:, [0, 2]].sum() < 0:
        ring.f = ring.f[:, ::-1]
    move = np.einsum("pk,cpki->cpi", w, b["move"][:, ids[i]])
    weight = np.einsum("pk,pkb->pb", w, b["weight"][ids[i]])
    out = {"name": np.array("skirt"), "kind": np.array("skirt"), "points": v.astype("f4"), "triangles": ring.f.astype("u4"), "held": ring.held, "bones": b["bones"], "weight": weight.astype("f4"),
           "channels": b["channels"], "moves": move.astype("f4"), "thickness": np.array(p["thick"] / 2000)}
    out.update(wool(g))
    # ---- the points of the light meshes that follow the guide
    with np.load(BUILD / name / "light.npz") as z:
        x, part = z["source"].astype(float), z["point_part"]
    on = np.isin(part, mine)
    names = np.array([str(n) for n in m["names"]])
    angle = None
    if "whole" in p:
        angle = ring.polar(x)[0] + 360 * (ring.polar(x)[0] < ring.turn - 180)
        angle[on] = along_panel(ring, m["source"].astype(float), m["f"][np.isin(m["part"], mine)], x[on])
    links, much = ring.links(x, ((names == "skirt_l") * 1 - (names == "skirt_r") * 1)[part], angle)
    share = np.where(on, STEP(0.0, p.get("guide", {}).get("soft", 45) / 1000, top - x[:, 1]), 0)
    # The engine takes every point with the share 0 as something below the cloth, and it lays the cloth on top of it. The belt, all
    # that stands on it and the top of the skirt lie above the cloth, and the share -1 says so.
    lying = on_cloth(o)
    above = np.array([str(n).startswith("skirt") or str(n).removesuffix("_l").removesuffix("_r") in lying for n in m["names"]])[part]
    # The cloth above the belt bulges over it. It is not below the skirt either.
    above |= (x[:, 1] > top) & (x[:, 1] < top + 0.15) & (np.hypot(x[:, 0], x[:, 2]) < 0.25)
    above &= share <= 0
    share[above] = ABOVE
    out.update(links=links.astype("u4"), link_weights=much.astype("f4"), share=share.astype("f4"))
    save(BUILD / name / "cloth.npz", **out)
    e = np.unique(np.sort(np.concatenate([ring.f[:, [0, 1]], ring.f[:, [1, 2]], ring.f[:, [2, 0]]]), 1), axis=0)
    long = np.linalg.norm(v[e[:, 0]] - v[e[:, 1]], axis=1) * 100
    say(f"{name}: the guide of the skirt has {len(v)} points and {len(ring.f)} triangles, with {long.min():.1f} to {long.max():.1f} cm between points, and {int((share > 0).sum())} points of the light meshes follow it")
    return out


def sheets(name: str) -> list:
    """The guides of an outfit, made anew, so that they always belong to the light meshes of today. `coat.py`, `gown.py` and `scales.py` put
    their own function in the place of `make`, and the one of `coat.py` gives a list."""
    got = make(name)
    return got if isinstance(got, list) else [got] if got else []


def entry(name: str, c: dict, rows: list, joints: dict, gear) -> dict:
    """One guide in the field `cloth` of the outfit's file. `rows` are the meshes of the full model, as `to_game.models` gives them, and
    `joints` the numbers of the bones in the packed model.

    A mesh gets its place in `meshes` when one of its points hangs on the guide or lies on the cloth. The belt is often in a mesh of its own.
    Without the mark -1 the game takes it for the body and lays the cloth on top of it. The meshes with hanging points come first, because
    the game takes the first of two points at the same place."""
    from to_game import four

    j, w = four(c["weight"].astype(float), [str(x) for x in c["bones"]], joints, name)
    meshes = []
    for mesh, count, _, at in sorted(rows, key=lambda row: not (c["share"][row[3]] > 0).any()):
        if (c["share"][at] != 0).any():
            meshes.append({"mesh": mesh, "points": count, "links": gear.add(c["links"][at], "<u4"), "weights": gear.add(c["link_weights"][at], "<f4"), "share": gear.add(c["share"][at], "<f4")})
    return {"name": str(c["name"]), "kind": str(c["kind"]), "points": gear.add(c["points"], "<f4"), "triangles": gear.add(c["triangles"], "<u4"), "held": gear.add(c["held"], "<f4"),
            "bones": sorted(joints, key=joints.get), "joints": gear.add(j, "<u4"), "weights": gear.add(w, "<f4"), "channels": [str(x) for x in c["channels"]],
            "moves": gear.add(c["moves"], "<f4"), "thickness": float(c["thickness"]), **{k: float(c[k]) for k in NUMBERS if k in c}, **{k: True for k in RULES if k in c}, "meshes": meshes}


def lost(head: dict, gear, sheets: list, rows: list) -> list:
    """What each guide says about the points of the garment and the outfit's file does not, as a list of sentences. `head` and `gear` are what
    goes into the file, and `sheets` are the guides."""
    raw, out = b"".join(gear.raw), []
    for c, one in zip(sheets, head["cloth"], strict=True):
        there = {x["mesh"]: np.frombuffer(raw, "<f4", x["points"], x["share"]["at"]) for x in one["meshes"]}
        for mesh, count, _, at in rows:
            share = c["share"][at].astype("f4")
            got = there.get(mesh, np.zeros(count, "f4"))
            for what, on in (("lie on the cloth", share < 0), ("hang on the guide", share > 0)):
                if gone := int((got[on] != share[on]).sum()):
                    out.append(f"{one['name']}: {gone} of {int(on.sum())} points of {mesh} that {what} have no such mark in the file")
    return out


if __name__ == "__main__":
    make(sys.argv[1])
