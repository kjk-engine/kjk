"""Cuts the long triangles of moving cloth into shorter ones.

    python shorter.py i_m i_f ...      proves for finished garments that the cut changes nothing at rest, and writes no file

`light.py` keeps few triangles where a garment is flat at rest, so some triangles of a skirt are 8 to 12 cm long. In the game the same cloth
goes around a knee, a heel or the seat. A flat triangle of this length then goes up to 1 cm deep into the body between its corners, although
all of its corners lie outside. So `to_game.py` cuts every edge of the moving cloth that is longer than `SHORT`. When the outfit would then
have more than `BUDGET` triangles, it leaves edges that are a little longer, until the outfit fits.

Each new point lies in the middle of an old edge, with the mean of everything that the two ends have. The garment therefore looks the same
at rest, and its pictures fit without any change. Only the files of the game get the new points.
"""
from __future__ import annotations

import sys

import numpy as np

from common import BUILD, core, say

SHORT = 0.035            # No edge of the moving cloth is longer than this, in metres, when the budget allows it.
STEP = 0.005             # Otherwise the edges may be this much longer, and so on.
BUDGET = 35000           # The largest number of triangles of an outfit at the largest level.
SIDES = 0.006            # The two sides of a piece of cloth lie this close together, in metres. They are cut in the same places.
ROUNDS = 6               # Each round halves the edges that are still too long.
CORNERS = np.array([[0, 1], [1, 2], [2, 0]])


def fit(m: dict, sheets: list) -> tuple[dict, list]:
    """Cuts the full model of an outfit as short as its budget allows. `m` is its light.npz, and `sheets` are its guides as `guides.py`
    makes them. The answer is the same two with the new points. Without room for new triangles, nothing changes."""
    # A skirt with a grid of its own (`Gown.grid`) has even triangles already, so its edges may be as long as they are there.
    before, most = len(m["f0"]), max(SHORT, float(m.get("longest", 0)))
    first = got = cut(m, sheets, most)
    while len(got[0]["f0"]) > max(before, BUDGET):
        most += STEP
        got = cut(m, sheets, most)
    now = len(got[0]["f0"])
    say(f"  the moving cloth has no edge over {1000 * most:.0f} mm now, with {now} triangles in all instead of {before}")
    if most > SHORT:
        say(f"  {1000 * SHORT:.0f} mm would need {len(first[0]['f0'])} triangles, which are {len(first[0]['f0']) - BUDGET} more than the budget of {BUDGET}")
    return got


def four(ids, w) -> tuple:
    """The four links that count most, from rows of links that may name the same point twice."""
    out, much = np.zeros((len(ids), 4), ids.dtype), np.zeros((len(ids), 4), w.dtype)
    for k, (row, parts) in enumerate(zip(ids, w)):
        own, at = np.unique(row[parts > 0], return_inverse=True)
        whole = np.bincount(at, parts[parts > 0], len(own))
        best = np.argsort(-whole, kind="stable")[:4]
        out[k, : len(best)], much[k, : len(best)] = own[best], whole[best] / whole[best].sum()
    return out, much


def moving(share, f) -> np.ndarray:
    """The triangles that move with the cloth. A triangle with a corner on something that lies on the cloth does not count."""
    return (share[f] > 0).any(1) & (share[f] >= 0).all(1)


def chosen(v, e, on, most) -> np.ndarray:
    """The edges that get a new point, from pairs of points `e`. `on` marks the edges of the moving cloth."""
    a, b = v[e[:, 0]], v[e[:, 1]]
    long = on & (np.linalg.norm(a - b, axis=1) > most)
    if not long.any():
        return long
    # The edges on the other side of the cloth are cut in the same places.
    mid, half = (a + b) / 2, (a - b) / 2
    tree = core.B.cKDTree(np.r_[np.c_[mid, half][long], np.c_[mid, -half][long]])
    long |= on & (tree.query(np.c_[mid, half], distance_upper_bound=SIDES)[0] < SIDES)
    # An edge at the border of two pieces of the picture, or of two parts, is there twice. Both get the point, so no gap opens between them.
    spot = np.unique(v, axis=0, return_inverse=True)[1].reshape(-1)
    same = np.unique(np.sort(spot[e], 1), axis=0, return_inverse=True)[1].reshape(-1)
    return np.bincount(same, long)[same] > 0


def pieces(t, mid, v) -> list:
    """The triangles that take the place of `t`. `mid` has the new point on each of its edges, or -1."""
    count = sum(x >= 0 for x in mid)
    if count == 3:
        return [(t[0], mid[0], mid[2]), (mid[0], t[1], mid[1]), (mid[2], mid[1], t[2]), (mid[0], mid[1], mid[2])]
    # The first edge is cut. When a second one is cut, it is the next one.
    first = next(k for k in range(3) if mid[k] >= 0 and (count == 1 or mid[(k + 1) % 3] >= 0))
    a, b, c = (t[(first + k) % 3] for k in range(3))
    x, y = mid[first], mid[(first + 1) % 3]
    if count == 1:
        return [(a, x, c), (x, b, c)]
    if np.linalg.norm(v[x] - v[c]) < np.linalg.norm(v[a] - v[y]):
        return [(x, b, y), (a, x, c), (x, y, c)]
    return [(x, b, y), (a, x, y), (a, y, c)]


def cut(m: dict, sheets: list, most: float) -> tuple[dict, list]:
    """Cuts every edge of the moving cloth that is longer than `most`."""
    m, sheets = dict(m), [dict(c) for c in sheets]
    for _ in range(ROUNDS):
        at, f, uv, v = m["k0"], m["f0"], m["uv0"], m["v"].astype(float)
        cloth = np.any([moving(c["share"], at[f]) for c in sheets], 0)
        # `e` are the edges between points of the picture. Two of them can be the same edge of the form.
        e, of = np.unique(np.sort(f[:, CORNERS].reshape(-1, 2), 1), axis=0, return_inverse=True)
        of = of.reshape(-1, 3)
        on = np.zeros(len(e), bool)
        on[of[cloth]] = True
        long = chosen(v, at[e], on, most)
        if not long.any():
            break
        # Points of the picture with the same place share one point of the form.
        pair, new = np.unique(np.sort(at[e[long]], 1), axis=0, return_inverse=True)
        name = np.full(len(e), -1)
        name[long] = len(at) + np.arange(long.sum())
        m["k0"], m["uv0"] = np.r_[at, len(v) + new.reshape(-1)], np.r_[uv, uv[e[long]].mean(1)]
        place = np.r_[v[at], v[at[e[long]]].mean(1)]
        due = (name[of] >= 0).any(1)
        m["f0"] = np.r_[f[~due], np.array([x for t, mid in zip(f[due], name[of[due]]) for x in pieces(t, mid, place)], f.dtype)]
        mean = lambda x, axis=0: np.take(x, pair, axis).mean(axis + 1).astype(x.dtype)  # noqa: E731
        way = mean(m["n"].astype(float))
        way /= np.maximum(np.linalg.norm(way, axis=1, keepdims=True), 1e-9)
        # The game knows four bones for each point.
        w = mean(m["weight"])
        w[w < np.sort(w, 1)[:, -4:-3]] = 0
        m["weight"] = np.r_[m["weight"], w / w.sum(1, keepdims=True)]
        m["n"], m["v"] = np.r_[m["n"], way.astype(m["n"].dtype)], np.r_[m["v"], mean(m["v"])]
        for k in ("move", "turn"):
            m[k] = np.concatenate([m[k], mean(m[k], 1)], 1)
        for c in sheets:
            # The bones carry a point with the share 0, so its links do not count.
            share = c["share"]
            much = c["link_weights"][pair] * (share[pair] > 0)[:, :, None]
            none = much.sum((1, 2)) <= 0
            much[none] = c["link_weights"][pair[none]]
            links, much = four(c["links"][pair].reshape(-1, 8), much.reshape(-1, 8))
            c["links"], c["link_weights"] = np.r_[c["links"], links], np.r_[c["link_weights"], much]
            # A point at the edge of what lies on the cloth lies on it too.
            half = np.where((share[pair] < 0).any(1), share[pair].min(1), share[pair].mean(1))
            c["share"] = np.r_[share, half.astype(share.dtype)]
    return m, sheets


# ------------------------------------------------ the proof


def open_edges(v, f) -> float:
    """The length of all edges that belong to an odd number of triangles, in metres. A gap would add to it."""
    spot, at = np.unique(v, axis=0, return_inverse=True)
    f = at.reshape(-1)[f]
    f = f[(f != np.roll(f, 1, 1)).all(1)]
    e, count = np.unique(np.sort(f[:, CORNERS].reshape(-1, 2), 1), axis=0, return_counts=True)
    e = e[count % 2 == 1]
    return float(np.linalg.norm(spot[e[:, 0]] - spot[e[:, 1]], axis=1).sum())


def proof(name: str) -> list:
    """Compares the model before and after the cut. Every value of the middle of each new triangle has to be the one that the old triangle has
    at the same place. The answer is a list of what is wrong."""
    with np.load(BUILD / name / "light.npz") as z:
        old = {k: z[k] for k in z.files}
    sheets = []
    for p in sorted((BUILD / name).glob("cloth*.npz")):
        with np.load(p) as z:
            sheets.append({k: z[k] for k in z.files})
    if not sheets or any(len(c["share"]) != len(old["v"]) for c in sheets):
        raise SystemExit(f"{name}: the guides do not belong to the light meshes. Run the step `guides` first.")
    say(f"{name}:")
    new, longer = fit(old, sheets)
    wrong, count = [], len(old["v"])

    def check(label, value, limit, unit=""):
        say(f"  {label}: {value:.5f} {unit}".rstrip() + f" (limit {limit})")
        if not value <= limit:
            wrong.append(f"{name}: {label} is {value:.5f} {unit}".rstrip())

    # ---- what was there stays, and the other levels do not change
    kept = [k for k in old if k not in ("k0", "uv0", "f0", "v", "n", "weight", "move", "turn")]
    same = all(new[k] is old[k] for k in kept) and all(np.array_equal(new[k][: len(old[k])], old[k]) for k in ("k0", "uv0", "v", "n", "weight"))
    same &= all(np.array_equal(new[k][:, :count], old[k]) for k in ("move", "turn"))
    same &= all(np.array_equal(b[k][:count], a[k]) for a, b in zip(sheets, longer) for k in ("links", "link_weights", "share"))
    if not same:
        wrong.append(f"{name}: an old point has changed")
    # ---- the form at rest, on the base body and at the ends of the two sliders that move the cloth most
    f0, f1 = old["k0"][old["f0"]], new["k0"][new["f0"]]
    cloth = np.unique(f0[np.any([moving(c["share"], f0) for c in sheets], 0)])
    most = np.argsort(-np.linalg.norm(old["move"][:, cloth], axis=2).mean(1))[:2]
    v0, v1 = old["v"].astype(float), new["v"].astype(float)
    fresh, changed = np.arange(count, len(v1)), (f1 >= count).any(1)
    still = {tuple(x) for x in new["f0"][~changed]}
    if still - {tuple(x) for x in old["f0"]}:
        wrong.append(f"{name}: a triangle without a new point is not an old one")
    gone = old["f0"][[tuple(x) not in still for x in old["f0"]]]             # the old triangles that new ones replace
    f1, corners, g0 = f1[changed], new["f0"][changed], old["k0"][gone]
    fn = core.B.unit(np.cross(v1[f1[:, 1]] - v1[f1[:, 0]], v1[f1[:, 2]] - v1[f1[:, 0]]))
    # Many triangles can lie nearer to a place than the middle of the long triangle that it is on.
    near = 600
    _, t, bary, _ = core.B.Surface(v0, g0, near).closest(v1[f1].mean(1), fn, 0.9)
    for label, a, b in [("the base body", v0, v1)] + [(str(old["channels"][k]), v0 + old["move"][k], v1 + new["move"][k]) for k in most]:
        s = core.B.Surface(a, g0, near)
        far = max(np.abs(s.closest(b[fresh])[3]).max(), np.abs(s.closest(b[f1].mean(1))[3]).max()) if len(fresh) else 0.0
        check(f"largest distance to the old surface with {label}", 1000 * far, 0.01, "mm")
    # ---- everything that a triangle carries. Its middle has the mean of the three corners
    at = lambda x, of: (x[of] * bary.reshape(bary.shape + (1,) * (x.ndim - 1))).sum(1)  # noqa: E731
    check("largest difference in the picture", float(np.abs(at(old["uv0"], gone[t]) - new["uv0"][corners].mean(1)).max()), 1e-5)
    check("largest difference of a slider", 1000 * float(max(np.abs(at(x, g0[t]) - y[f1].mean(1)).max() for x, y in zip(old["move"], new["move"]))), 0.01, "mm")
    whole, part = at(old["weight"], g0[t]), new["weight"][f1].mean(1)
    lost = np.abs(whole - part).max(1)
    check("largest difference of a bone where four bones are enough", float(lost[((whole > 0).sum(1) <= 4)].max(initial=0)), 1e-5)
    check("largest difference of a bone where more than four meet", float(lost.max()), 0.02)
    if ((new["weight"] > 0).sum(1) > 4).any():
        wrong.append(f"{name}: a point has more than four bones")
    # ---- gaps, and the borders in the picture
    check("length of the open edges that came in addition", 1000 * abs(open_edges(v1, new["k0"][new["f0"]]) - open_edges(v0, f0)), 0.01, "mm")
    twice = np.bincount(np.bincount(new["k0"][len(old["k0"]) :], minlength=len(v1))[count:], minlength=3)
    say(f"  {len(fresh)} new points, and {twice[2:].sum()} of them lie on a border in the picture and have a place on both sides")
    return wrong


if __name__ == "__main__":
    if bad := [x for name in sys.argv[1:] for x in proof(name)]:
        raise SystemExit("\n".join(bad))
