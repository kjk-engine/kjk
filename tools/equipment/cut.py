"""The cut of the cloth: where the panels of a garment end, which way their threads run, and which parts get a finer texture.

The game lays its small picture of threads along the texture. So a panel shows straight threads only when its piece of the texture is
turned that way. An outfit file can ask for it with the field "cut". Garments without this field keep their layout as it is.

    "cut": {"armhole": ["tunic"], "sewn": ["tunic"], "turn": {"tunic": 0, "tunic/sleeve": 0, "skirt": 0}, "dense": {"belt": 2}}

`armhole` names the layers whose sleeves are sewn in at the shoulder. Without it, the piece of a sleeve runs some centimetres onto the ribs.
`sewn`    names the layers that show the seams between their panels, with a line of stitches on both sides. The seams run around the armholes,
          down the sides and over the shoulders. Other looks of the garment get them too.
`thread`  gives the colour of these stitches, as `colour` does in `maps.py`. Without it they take "cloth", which looks grey on strong colours.
`calm`    evens out the surface up to this many millimetres beside the seams of the layers in `sewn`, and draws the seam as a clean, narrow line.
          It is for layers with panels of their own. The groove in their shape runs along the triangles of the fine mesh and looks torn from near.
`turn`    names the parts whose threads follow the cut. They run upright on the trunk and along the limb on arms and legs, and the number turns
          them from there, in degrees. "/front", "/back", "/sleeve" and "/leg" name one panel of a layer. "suit" is the suit itself.
`dense`   gives a part more dots of the texture. The number says how many times more along each side. "/inside" names the inner side of a part
          alone. Inner sides get 0.45 times the dots of the outer side (`light.DENSITY`), so {"skirt/inside": 2.2} makes both equally fine.
          All parts share one texture, so only an inner side that one sees is worth it. {"skirt/inside": [2.2, 90, 270]} takes only the back
          half: the two angles go around the body, with 0 in front, 90 at the character's left and 180 behind.

`parts.npz` can hold panels of its own, from the shape of the garment: `panel` has a number for each triangle of the fine mesh, or -1. They go
before `armhole`. The threads of such a panel run upright, or along the limb when most of the panel lies on an arm or a leg. The field
`panel_way` can give each panel another direction in space at rest.
"""
from __future__ import annotations

import numpy as np

from common import GENDER, core

PANELS = {1: "front", 2: "back", 10: "sleeve", 11: "sleeve", 20: "leg", 21: "leg"}


def armpit(side: str, v, n):
    """The highest place below the left arm, on the points `v` of a layer with the directions `n`. A layer without sleeves has none."""
    from register import our_joints

    a = our_joints(GENDER[side])["upperarm_l"]
    near = (np.abs(v[:, 2] - a[2]) < 0.03) & (v[:, 0] > a[0] - 0.02) & (v[:, 0] < a[0] + 0.07) & (n[:, 1] < -0.6) & (v[:, 1] < a[1] - 0.04)
    return v[near][v[near][:, 1].argmax()] if near.any() else None


def sleeves(side: str, c, h, lab, pit) -> np.ndarray:
    """The labels of a layer whose sleeves are sewn in. The seam goes from the armpit up to the shoulder, and it leans a little to the neck on
    its way. `c` holds the middle of each triangle and `h` its points."""
    from scipy.sparse import coo_matrix
    from scipy.sparse.csgraph import connected_components

    from register import our_joints

    a = our_joints(GENDER[side])["upperarm_l"]
    if pit is None:
        return lab
    line = np.interp(c[:, 1], [pit[1], a[1] + 0.05], [pit[0], min(a[0], pit[0]) - 0.008])
    arm = np.abs(c[:, 0]) > line
    # The skirt of a coat can be wider than the armpits. It belongs to the trunk, because it does not reach up to the armhole.
    i = np.nonzero(arm)[0]
    e = np.concatenate([h[i][:, [0, 1]], h[i][:, [1, 2]]])
    piece = connected_components(coo_matrix((np.ones(len(e)), e.T), (h.max() + 1,) * 2), directed=False)[1][h[i, 0]]
    top = np.full(piece.max(initial=0) + 1, -np.inf)
    np.maximum.at(top, piece, c[i, 1])
    arm[i] = top[piece] > pit[1]
    return np.where(arm, 10 + (c[:, 0] < 0), np.where(c[:, 2] > sides(c[~arm], pit)(c[:, 1]), 1, 2))


def sides(c, pit):
    """The depth of the side seam for each height. The seam starts at the armpit and follows the places that stick out most to the side, so it
    stays on the side of a hollow back. It keeps away from the front edge of an open coat, because it never lies further forward than 60 % of
    the depth. `c` holds the middles of the triangles of the trunk."""
    from scipy.ndimage import gaussian_filter1d

    step = 0.02
    at = np.arange(pit[1], c[:, 1].min() - step, -step)
    z = np.full(len(at), pit[2])
    for i, y in enumerate(at[1:], 1):
        near = c[np.abs(c[:, 1] - y) < step]
        if len(near) < 20:
            z[i] = z[i - 1]
            continue
        x = np.abs(near[:, 0])
        back, front = np.quantile(near[:, 2], [0.02, 0.98])
        z[i] = min(np.median(near[x > x.max() - 0.006, 2]), back + 0.6 * (front - back))
    z = gaussian_filter1d(z, 3, mode="nearest")
    z += (pit[2] - z[0]) * np.exp(-np.arange(len(z)) / 4)
    return lambda y: np.interp(y, at[::-1], z[::-1])


def ways(side: str, lab, count: int) -> np.ndarray:
    """The usual direction of the threads for each label of `light.labels`."""
    from register import our_joints

    j = our_joints(GENDER[side])
    out = np.tile([0.0, 1.0, 0.0], (count, 1))
    for q, sign in enumerate((1, -1)):
        out[lab == 10 + q] = core.unit(j["upperarm_l"] - j["hand_l"]) * [sign, 1, 1]
        out[lab == 20 + q] = core.unit(j["thigh_l"] - j["foot_l"]) * [sign, 1, 1]
    return out


def inside(label) -> np.ndarray:
    """Which triangles lie on the inner side of their part. `light.labels` adds 1 for it to cloth that is cut like the suit, and 2 to other parts."""
    return np.where(label >= 10000, label % 2, (label >= 100) * (label % 4 // 2)) == 1


def panels(outfit: dict, m: dict, v, f, of, names: list, side: str, label, dens):
    """The labels and the density of the triangles `f` with the cut, and the direction of the threads for each one (0 where it has none)."""
    from scipy.spatial.transform import Rotation

    cut, label, dens = outfit["cut"], label.copy(), dens.copy()
    point = np.full(len(m["v"]), -1)
    point[m["f"].ravel()] = np.repeat(m["part"], 3)
    part = point[of[f[:, 0]]]
    way, c, n = np.zeros((len(f), 3)), v[f].mean(1), core.unit(np.cross(v[f[:, 1]] - v[f[:, 0]], v[f[:, 2]] - v[f[:, 0]]))
    short = lambda x: x[:-2] if x[-2:] in ("_l", "_r") else x  # noqa: E731
    for k, name in [*enumerate(names), (-1, "suit")]:
        on = np.nonzero(part == k)[0]
        if not len(on):
            continue
        times = cut.get("dense", {}).get(short(name))
        if times:
            dens[on] *= times
        within = cut.get("dense", {}).get(short(name) + "/inside")
        if within:
            times, *arc = np.atleast_1d(within)
            i = on[inside(label[on])]
            if arc:
                around = np.degrees(np.arctan2(c[i, 0], c[i, 2] - np.median(c[on, 2]))) % 360
                i = i[(around > arc[0]) & (around < arc[1])]
            dens[i] *= times
        cloth = k >= 0 and 10000 + 100 * k <= label[on].min() and label[on].max() < 10100 + 100 * k
        lab = (label[on] - 10000 - 100 * k) // 2 if cloth else np.where(label[on] >= 100, 0, label[on])
        if cloth and name in cut.get("armhole", ()):
            at = np.unique(f[on])
            lab = sleeves(side, c[on], of[f[on]], lab, armpit(side, v[at], core.normals(v, f)[at]))
            label[on] = 10000 + 100 * k + 2 * lab + label[on] % 2
        turn = cut.get("turn", {})
        if short(name) not in turn and not any(x.startswith(short(name) + "/") for x in turn):
            continue
        way[on] = ways(side, lab, len(on))
        by = np.zeros(len(on))
        for x in np.unique(lab):
            by[lab == x] = turn.get(f"{short(name)}/{PANELS.get(int(x), '')}", turn.get(short(name), 0))
        way[on] = Rotation.from_rotvec(n[on] * np.radians(by)[:, None]).apply(way[on])
    if "panel" in m and (m["panel"] >= 0).any():
        i = np.nonzero(m["panel"] >= 0)[0]
        tree = core.B.cKDTree(np.c_[m["v"][m["f"][i]].mean(1), 10.0 * m["part"][i]])
        on = np.nonzero(np.isin(part, np.unique(m["part"][i])))[0]
        own = m["panel"][i][tree.query(np.c_[c[on], 10.0 * part[on]])[1]].astype(int)
        lab = np.where(label[on] >= 10000, (label[on] % 100) // 2, 0)
        for k in np.unique(own):
            lab[own == k] = np.bincount(lab[own == k]).argmax()
        # Without its mark the inner side would share a piece of the texture with the outer one. Such a piece is closed and cannot be laid flat.
        label[on] = 1000000 + 4 * own + inside(label[on])
        way[on] = m["panel_way"][own] if "panel_way" in m else ways(side, lab, len(on))
    return label, dens, way


def seams(c, name: str) -> tuple:
    """The seams between the panels of the layer `name`: pairs of points of the fine mesh, and the places of all points. The canvas `c` belongs
    to the garment. A garment that knows its panels has the seams in its shape. For the others they follow from the armpit and the sides."""
    from common import BUILD

    with np.load(BUILD / c.name / "parts.npz") as z:
        k = c.names.index(name)
        on = (z["part"] == k) & (z["face"] == 0)
        own = "panel" in z.files and bool((z["panel"][on] >= 0).any())
        if own:
            on &= z["panel"] >= 0
        v, f, panel = z["v"].astype(float), z["f"][on], z["panel"][on].astype(int) if own else None
        mesh = {} if own else {x: z[x] for x in z.files if x not in ("by", "deep_by")}
    if not own:
        import light

        used, h = np.unique(f, return_inverse=True)
        h, x = h.reshape(-1, 3), v[used]
        lab = light.labels(mesh, x, h, used, c.names, c.side)[0]
        pit = armpit(c.side, x, core.normals(x, h))
        if lab.min() < 10000 or pit is None:
            return np.zeros((0, 2), int), v
        panel = sleeves(c.side, x[h].mean(1), h, (lab - 10000 - 100 * k) // 2, pit)
    e = np.concatenate([f[:, [0, 1]], f[:, [1, 2]], f[:, [2, 0]]])
    p, key = np.tile(panel, 3), np.sort(e, 1) @ [f.max() + 1, 1]
    order = np.lexsort((p, key))
    a, b = order[:-1], order[1:]
    e = e[a[(key[a] == key[b]) & (p[a] != p[b])]]
    if not own and len(e):
        # These seams run along the edges of triangles. Their small corners are evened out.
        at, h = np.unique(e, return_inverse=True)
        h, x = h.reshape(-1, 2), v[at]
        many = np.bincount(h.ravel(), minlength=len(at))
        for _ in range(25):
            s = np.zeros_like(x)
            np.add.at(s, h[:, 0], x[h[:, 1]])
            np.add.at(s, h[:, 1], x[h[:, 0]])
            x = np.where((many == 2)[:, None], 0.5 * x + 0.5 * s / many[:, None], x)
        v[at] = x
    return e, v


def knows_panels(c, name: str) -> bool:
    """Whether the shape of the layer `name` has panels of its own."""
    from common import BUILD

    with np.load(BUILD / c.name / "parts.npz") as z:
        return "panel" in z.files and bool((z["panel"][z["part"] == c.names.index(name)] >= 0).any())


def sewn(c) -> list:
    """The details that draw the seams of the layers in `sewn`."""
    out = []
    for name in c.o.get("cut", {}).get("sewn", ()):
        if name in c.names:
            if c.o["cut"].get("calm") or not knows_panels(c, name):          # the others have the groove in their shape
                out.append({"in": name, "do": "groove", "along": "panels", "inset": 0, "width": 0.7, "dark": 0.5})
            out.append({"in": name, "do": "stitch", "along": "panels", "inset": 5.5, "pitch": 3.6, "colour": c.o["cut"].get("thread", "cloth")})
    return out


def along(t, x, h, way):
    """Turns a flat piece `t` until its threads run up or across the texture. `x` holds its points in space and `way` their direction."""
    a, b = x[h[:, 1]] - x[h[:, 0]], x[h[:, 2]] - x[h[:, 0]]
    n = np.cross(a, b)
    size = np.maximum((n * n).sum(1), 1e-20)
    s, r = (np.cross(way, b) * n).sum(1) / size, (np.cross(a, way) * n).sum(1) / size
    d = ((s[:, None] * (t[h[:, 1]] - t[h[:, 0]]) + r[:, None] * (t[h[:, 2]] - t[h[:, 0]])) * np.sqrt(size)[:, None]).sum(0)
    angle = np.pi / 2 - np.arctan2(d[1], d[0])
    for more in (0.0, np.pi / 2):
        co, si = np.cos(angle + more), np.sin(angle + more)
        q = t @ np.array([[co, -si], [si, co]]).T
        w, high = np.ptp(q, 0)
        if high >= w:          # the packer fills the picture best when the long side is up, and both sets of threads look the same
            break
    return q
