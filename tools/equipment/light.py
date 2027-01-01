"""Makes the light meshes of an outfit from its fine parts, and lays out the texture.

    python light.py h_m

All detail levels share one texture layout. The layout is made for the first level, and the smaller levels keep its seams.
"""
from __future__ import annotations

import sys
import time
from functools import lru_cache

import one_thread  # noqa: F401  (before numpy)

import numpy as np

import build
import charts
import layout
import parts as pt
from common import BUILD, core, save, say

LEVELS = (30000, 8000, 2000)           # the triangles of the three detail levels of a whole outfit
TUCK = 0.008             # The game moves covered skin inward by this much below the smallest mesh, in metres (`Tuck` in dressing.rs).
BEND = 0.35                            # How much the triangles around the joints count.
TOE_REACH = 0.8                       # How much of the way from the foot to the toes one triangle of a sole may take up in the largest mesh.
DENSITY = {"inner": 0.45, "suit": 0.85, "sole": 0.7}


def turns(v, f, n, moves, keep, own=None):
    """How the direction outward changes with each slider, at the points `keep`: channels x points x 3.

    With `own` the direction of each row comes only from some triangles: `own` holds numbers of triangles and the row of each of them."""
    import torch

    dev = "cuda" if torch.cuda.is_available() else "cpu"
    put = lambda a, kind: torch.as_tensor(np.asarray(a), dtype=kind, device=dev)  # noqa: E731
    # Only the triangles at these points count.
    if own is None:
        new = np.full(len(v), -1)
        new[keep] = np.arange(len(keep))
        corner = np.nonzero(new[f].ravel() >= 0)[0]
        own, n = (corner // 3, new[f].ravel()[corner]), n[keep]
    used, g = np.unique(f[own[0]], return_inverse=True)
    g = put(g.reshape(-1, 3), torch.long)
    x, old, at = put(v[used], torch.float64), put(n, torch.float64), put(own[1], torch.long)
    out = np.empty((len(moves), len(keep), 3), np.float32)
    # A graphics card adds up in any order, so two runs would differ in the last digit, and all later steps would run again.
    before = torch.are_deterministic_algorithms_enabled()
    torch.use_deterministic_algorithms(True)
    for i, m in enumerate(moves):
        p = (x + put(m[used], torch.float64))[g]
        c = torch.linalg.cross(p[:, 1] - p[:, 0], p[:, 2] - p[:, 0])
        s = torch.zeros_like(old).index_add_(0, at, c)
        out[i] = (s / s.norm(dim=1, keepdim=True).clamp_min(1e-12) - old).cpu().numpy()
    torch.use_deterministic_algorithms(before)
    return out


def patterns(weight, count: int = 14) -> np.ndarray:
    """The strongest patterns in the weights of the bones. The library takes only some numbers for each point."""
    c = weight - weight.mean(0)
    axes = np.linalg.eigh(c.T @ c)[1][:, ::-1][:, :count]
    return (weight @ axes).astype("f4")


def places(side: str, v, weight, bones: list, full: float = 0.04) -> np.ndarray:
    """A place for each bone, so that two bones lie as far from each other as they matter to a joint: bones x numbers.

    Two bones that move the points they share at least `full` metres apart in the clips lie as far apart as in a list with one number for each bone.
    Bones that move less far apart lie closer together. The helper bones of the forearm share out its twist and move only 12 to 17 mm apart,
    while the toes move 4 cm away from the foot and a thigh 35 cm away from the pelvis. The simplifier would otherwise turn its triangles
    along the forearm for the sake of a twist that nobody sees, and a bracer came through the bands around it."""
    from scipy.sparse.csgraph import shortest_path

    import clips
    import joints
    import motion as mo
    from common import GENDER

    move = joints.place(clips.moves(side, 6), mo.motion(GENDER[side]).names, bones)
    x, shared = np.c_[v, np.ones(len(v))], weight.T @ weight
    far = np.zeros_like(shared)
    for a, b in zip(*np.nonzero(np.tril(shared, -1) > 0.5)):
        s = weight[:, a] * weight[:, b]
        d = move[:, a] - move[:, b]
        way = np.einsum("fij,jk,fik->f", d, (x * s[:, None]).T @ x / s.sum(), d)
        far[a, b] = max(min(np.sqrt(np.quantile(way.clip(0), 0.95)) / full, 1.0), 1e-6)          # a 0 would mean that the two share no point
    far = np.minimum(shortest_path(far, directed=False), 1.0)
    middle = np.eye(len(far)) - 1 / len(far)
    size, axes = np.linalg.eigh(-middle @ far**2 @ middle)          # twice the usual product, because the ones of a list lie the root of 2 apart
    return axes * np.sqrt(size.clip(0))


def patterns_of_parts(weight, part, count: int = 27) -> np.ndarray:
    """The strongest patterns of each part of the garment. `part` tells the part of each point.

    The newer bodies have 40 helper bones. 14 patterns of a whole garment then lose small joints. For the armor `m_m` they kept 4 % of the
    weights of the toes, and 7 % of those of the thighs, on which its skirt hangs. The simplifier then laid long triangles over these joints, and they turned
    over in a bent foot and in the skirt.
    The parts share no points, so the same column may mean another pattern in each part. A part hangs on so few bones that `count` patterns
    hold all of its joints. The library takes 32 numbers for each point, and five of them are the direction and the place in the texture."""
    out = np.zeros((len(weight), count), "f4")
    for k in np.unique(part):
        i = np.nonzero(part == k)[0]
        own = patterns(weight[i], count)
        out[i, : own.shape[1]] = own
    return out


def bends(side: str, v, weight, bones: list, count: int = 7, full: float = 0.013) -> np.ndarray:
    """How far the points of one part leave a plane when it bends in the clips, as `count` numbers for each point.

    The patterns of the weights say where the weights stop to change evenly. Under the ball of the foot they go evenly from the foot to the toes, so
    a triangle over the whole ball costs nothing there. In a pose it cuts straight through the ball. The underside of a sole of the robe `j_f` lay
    22 mm too high while running, and the foot and the inside of the sole came out below it.
    Here the best movement that keeps planes flat is taken away in each frame. What is left is the bend. `full` metres of it count as much as a
    bone that takes over completely."""
    import clips
    import joints
    import motion as mo
    from common import GENDER

    on = np.nonzero(weight.max(0) > 0)[0]
    move = joints.place(clips.moves(side, 6), mo.motion(GENDER[side]).names, [bones[i] for i in on])
    x = np.c_[v, np.ones(len(v))]
    y = np.einsum("pb,fbij,pj->pfi", weight[:, on], move, x, optimize=True).reshape(len(v), -1)
    y -= x @ np.linalg.lstsq(x, y, rcond=None)[0]
    far = np.sqrt((y.reshape(len(v), -1, 3) ** 2).sum(2)).max(0)
    # The frames with a strong bend say how large the numbers are. The others would only make them smaller.
    y /= full * np.sqrt(max((far > 0.5 * far.max()).sum(), 1))
    return y @ np.linalg.eigh(y.T @ y)[1][:, ::-1][:, :count]


def toe_reach(f, weight, bones: list, sole) -> float:
    """The largest part of the way from the foot to the toes that one triangle of a sole takes up. `sole` tells the points of the soles."""
    toes = weight[:, [k for k, x in enumerate(bones) if x in ("lfoott_g", "rfoott_g")]].sum(1)
    return float(np.ptp(toes[f[sole[f].all(1)]], axis=1).max(initial=0))


def library():
    """The simplifier, told what kinds of numbers it takes. The Python package forgets to say so for this function."""
    import ctypes as c

    from meshoptimizer import simplifier

    whole, part, size = c.POINTER(c.c_uint), c.POINTER(c.c_float), c.c_size_t
    simplifier.lib.meshopt_simplifyWithAttributes.argtypes = [whole, whole, size, part, size, size, part, size, part, size, c.POINTER(c.c_ubyte), size, c.c_float, c.c_uint, part]
    simplifier.lib.meshopt_simplifyWithAttributes.restype = size
    return simplifier


def simplify(v, f, n, count: int, weight: float, uv=None, lock=None, options: int = 0, bend=None):
    """Takes triangles away where the form suffers least. The points that stay do not move.

    `bend` holds numbers that say how each point moves with the bones. More triangles stay where these numbers change, so that joints bend well.
    """
    mo = library()
    # The library gets only the points that the triangles use. It never moves a point that shares its place with a point without triangles.
    used, f = np.unique(f, return_inverse=True)
    f, v, n = f.reshape(-1, 3), v[used], n[used]
    uv, bend, lock = (None if q is None else q[used] for q in (uv, bend, lock))
    a = [n] + ([uv] if uv is not None else []) + ([bend] if bend is not None else [])
    w = np.concatenate([np.full(3, weight, "f4")] + ([np.full(2, 0.6 if weight else 0, "f4")] if uv is not None else []) + ([np.full(bend.shape[1], BEND, "f4")] if bend is not None else []))
    v32, a = np.ascontiguousarray(v, "f4"), np.ascontiguousarray(np.concatenate(a, 1), "f4")
    out = np.zeros(f.size, "u4")
    err = np.zeros(1, "f4")
    k = mo.simplify_with_attributes(out, np.ascontiguousarray(f.ravel(), "u4"), v32, a, w, attribute_count=a.shape[1], vertex_lock=lock, target_index_count=3 * count, target_error=1.0,
                                    options=options, result_error=err)
    return used[out[:k]].reshape(-1, 3), float(err[0]) * float(np.ptp(v, 0).max())


def labels(m: dict, v, f, of, names, side: str):
    """Which triangles share a piece of the texture. Sleeves and trouser legs become one piece each, and the trunk becomes a front and a back."""
    from register import our_joints

    from common import GENDER

    point = np.full(len(m["v"]), -1)
    point[m["f"].ravel()] = np.repeat(m["part"], 3)
    part = point[of[f[:, 0]]]
    inner = np.zeros(len(m["v"]), bool)
    inner[m["f"][m["face"] == 2].ravel()] = True
    inner = inner[of[f]].all(1)
    # The suit: the limb of each triangle by the nearest line between two joints.
    j = our_joints(GENDER[side])
    c = v[f].mean(1)
    lab = np.zeros(len(f), int)
    lines = [("upperarm_l", "forearm_l"), ("forearm_l", "hand_l"), ("thigh_l", "shin_l"), ("shin_l", "foot_l")]
    best = np.full(len(f), np.inf)
    for k, (a, b) in enumerate(lines):
        for q, sign in enumerate((1, -1)):
            a0, b0 = j[a] * [sign, 1, 1], j[b] * [sign, 1, 1]
            t = ((c - a0) @ (b0 - a0)) / ((b0 - a0) @ (b0 - a0))
            low = 0.12 if k == 0 else 0.16 if k == 2 else -0.05
            d = np.linalg.norm(c - a0 - np.clip(t, 0, 1)[:, None] * (b0 - a0), axis=1)
            ok = (t > low) & (d < 0.16) & (c[:, 0] * sign > 0)
            hit = ok & (d < best)
            best[hit] = d[hit]
            # Both halves of an arm share a piece, and so do both halves of a leg.
            lab[hit] = 10 + 10 * (k // 2) + q
    n = np.cross(v[f[:, 1]] - v[f[:, 0]], v[f[:, 2]] - v[f[:, 0]])
    trunk = lab == 0
    lab[trunk] = np.where(c[trunk, 2] > 0.0, 1, 2)
    out = np.where(part < 0, lab, 100 + 4 * part + 2 * inner)
    # Cloth that covers several limbs is cut into the same pieces as the suit. A skirt panel stays whole.
    for k in np.nonzero(m.get("cloth", np.zeros(0, bool)))[0]:
        if not names[k].startswith(("skirt", "boot", "sole", "lapel")):
            on = part == k
            out[on] = 10000 + 100 * k + 2 * lab[on] + inner[on]
    for k, name in enumerate(names):
        if name.startswith("glove"):
            sign = 1 if name.endswith("_l") else -1
            from onto_body import skin

            y = core.unit(j["middle1_l"] - j["hand_l"])
            x = j["index1_l"] - j["pinky1_l"]
            up = np.cross(y, x)
            up = core.unit(up if up[1] > 0 else -up) * [sign, 1, 1]
            on = part == k
            soft = core.normals(v, f)[f[on]].mean(1)
            out[on] += (soft @ up < -0.15).astype(int)
    # A cut is shy of places that are seen: the front, and the upper and outer sides of the arms.
    nn = core.normals(v, f)
    shy = 0.15 + np.clip(0.5 + 0.5 * nn[:, 2] + 0.3 * nn[:, 1] + 0.3 * nn[:, 0] * np.sign(v[:, 0]), 0, 1.5)
    dens = np.where(inner, DENSITY["inner"], np.where(part < 0, DENSITY["suit"], 1.0))
    for k, name in enumerate(names):
        if name.startswith("sole"):
            dens[part == k] = DENSITY["sole"]
    return out, shy, dens, walls(m, of, f)


def solid(f) -> np.ndarray:
    """The triangles that still have three points."""
    return f[(f[:, 0] != f[:, 1]) & (f[:, 1] != f[:, 2]) & (f[:, 2] != f[:, 0])]


def moved(v, f, of, to, uv, piece) -> tuple:
    """A mesh whose points `of` lie at the places `to` instead. Triangles that have no area any more are left out.

    A point that comes to the place of another point of the same piece of the texture becomes that point. The simplifier would take two
    points at one place for a seam of the texture and keep them both.
    """
    size = lambda q: np.linalg.norm(np.cross(v[q[:, 1]] - v[q[:, 0]], v[q[:, 2]] - v[q[:, 0]]), axis=1)  # noqa: E731
    new = to[of]
    go = new != of
    f = f[size(new[f]) > np.where(go[f].any(1), 0.05, -1) * size(of[f])]
    group = np.unique(new * (piece.max() + 1) + piece, return_inverse=True)[1].reshape(-1)
    there, first = np.nonzero(~go)[0], np.full(group.max() + 1, -1)
    first[group[go][::-1]] = np.nonzero(go)[0][::-1]
    same = np.where(go, first[group], np.arange(len(of)))
    d, k = core.B.cKDTree(np.c_[uv, 10.0 * group][there]).query(np.c_[uv, 10.0 * group][go])
    same[go] = np.where(d < 5, there[k], same[go])
    return solid(same[f]), new


def walls(m, of, f):
    """The triangles of the wall at the edge of a part."""
    low = np.zeros(len(m["v"]), bool)
    low[m["f"][m["face"] == 1].ravel()] = True
    if "merge" in m:
        low[m["merge"][low]] = True
    return (low[of[f]].all(1) & (m["deep"][of[f]] < 0).any(1)).astype(int)


def tall(m, least: float = 0.02) -> np.ndarray:
    """Which stiff parts have a wall higher than `least` metres. A backpack without its walls would be a thin sheet in the air, and one
    would look below it from far away."""
    v, f, out = m["v"], m["f"], np.zeros(len(m["names"]), bool)
    size = lambda g: np.linalg.norm(np.cross(v[g[:, 1]] - v[g[:, 0]], v[g[:, 2]] - v[g[:, 0]]), axis=1).sum() / 2  # noqa: E731
    for p in np.nonzero(m["hard"])[0]:
        wall, top = (f[(m["part"] == p) & (m["face"] == k)] for k in (1, 0))
        if len(wall) and len(top):
            rim = layout.rim_of(top)
            out[p] = size(wall) > least * np.linalg.norm(v[rim[:, 0]] - v[rim[:, 1]], axis=1).sum()
    return out


def make(name: str) -> dict:
    t0 = time.time()
    with np.load(BUILD / name / "parts.npz") as z:
        m = {k: z[k] for k in z.files}
    v, f = m["v"], m["f"]
    names = [str(x) for x in m["names"]]
    n = core.normals(v, f)
    v = pressed(m, names, v, n)
    with np.load(BUILD / name / "bind.npz") as z:
        weight, bones = z["weight"].astype(float), [str(x) for x in z["bones"]]
    # The largest mesh has enough triangles for all joints, and the layout of the texture hangs on it. So it keeps the patterns of the whole garment.
    bend, outfit = patterns(weight), pt.load(name)
    # At the smaller levels each part has its own patterns (`patterns_of_parts`), and a joint counts by how far its bones move apart (`places`).
    closed, fingers = patterns_of_parts(weight @ places(name[-1], v, weight, bones), point_part(m)), (outfit.get("gloves") or {}).get("fingers", 2)
    # The joints of the fingers are small, but a triangle that turns around in a closed hand is a hole in the game. So all bones of a glove count the same,
    # and they count twice as much. "gloves": {"fingers": 1} in an outfit file would count them once.
    for k in [k for k, x in enumerate(names) if x.startswith("glove")]:
        i = np.nonzero(point_part(m) == k)[0]
        closed[i] = fingers * patterns_of_parts(weight[i], np.zeros(len(i)))
    # A jacket hangs away from the body. Its long triangles would cut into the shirt below when the back bends, so a part can ask for more
    # triangles there. "bends": 3 on a part lets its patterns count three times as much in the two smaller meshes, and [3, 1] does so only in
    # the first of them.
    more = {p["name"]: np.resize(p["bends"], 2) for p in outfit["parts"] if "bends" in p}
    closed = [closed.copy() for _ in range(2)] if more else [closed] * 2
    for k, x in enumerate(names):
        for i, times in enumerate(more.get(x, more.get(x[:-2], ()))):
            closed[i][point_part(m) == k] *= times
    # A sole is thin and flat, and the two smaller meshes have to follow its bend. A part hangs on far less than 20 bones, so the last numbers of its
    # patterns are free.
    closed = [x.copy() for x in closed]
    for k in [k for k, x in enumerate(names) if x.startswith("sole")]:
        i = np.nonzero(point_part(m) == k)[0]
        own = bends(name[-1], v[i], weight[i], bones)
        for x in closed:
            x[i, -own.shape[1] :] = own
    # So do a part with "bends" and the soft part that it lies on, in the middle mesh. From the pelvis to the chest the weights change evenly, so long triangles
    # cost nothing there. A back plate and the vest below it then had triangles of 11 cm that lay differently, and they cut through each other when
    # the back bent. One of the two alone does not help. A lower part with "bends" of its own keeps what its file says.
    import bind

    bent = {}
    for k, x in enumerate(names):
        low = bind.under_part(m, names, k)
        if (x in more or x[:-2] in more) and low >= 0 and not m["hard"][low] and names[low] not in more and names[low][:-2] not in more:
            bent.setdefault(low, []).append(k)
    for k in sorted({*bent, *sum(bent.values(), [])}):
        i = np.nonzero(point_part(m) == k)[0]
        if len(i):
            own = bends(name[-1], v[i], weight[i], bones)
            closed[0][i, -own.shape[1] :] = own
    if bent:
        say(f"  follow the bend in the middle mesh: {', '.join(f'{names[k]} below ' + ', '.join(names[q] for q in on) for k, on in bent.items())}")
    # The suit of an armor can ask for the same with "suit_bends". When an arm goes up, the long triangles below the armpit of a coarse suit fold
    # over, and one looks into the suit. "suit_bends": [2.5, 1] took these holes of the armor `h_f` from 0.114 % to 0.027 % in the middle mesh.
    if "suit_bends" in outfit:
        closed = [x.copy() for x in closed]
        for x, times in zip(closed, np.resize(outfit["suit_bends"], 2)):
            x[point_part(m) < 0] *= times
    if "merge" in m:
        f = solid(m["merge"][f])
    # Garments with many thin parts tell how much each part may lose.
    lighter, pairs = simplify, None
    if "pair" in m:
        import budget

        pairs = budget.Pairs(m)
    if "worth" in m:
        import budget

        whole = point_part(m)

        def lighter(v, f, n, count, weight, uv=None, options=0, bend=None, of=None, piece=None):
            f = pairs.outer(f, of) if pairs else f
            if of is None and "grid" in m:
                # The skirt of a robe can bring the triangles of the largest mesh with it.
                own = np.isin(whole[f[:, 0]], np.unique(whole[m["grid"]]))
                g, err = budget.simplify(v, f[~own], n, count - 2 * len(m["grid"]), weight, whole[f[~own, 0]], m["worth"], BEND, uv, options, bend, pairs.parts)
                return pairs.both(np.r_[g, m["grid"]]), err
            g, err = budget.simplify(v, f, n, count, weight, (whole if of is None else whole[of])[f[:, 0]], m["worth"], BEND, uv, options, bend, pairs.parts if pairs else ())
            return (pairs.both(g, of, piece) if pairs else g), err
    elif pairs:
        # An armor with a skirt of cloth has `pair` without `worth`. Its armor loses triangles like every other armor. The skirt loses them on
        # its outer side alone and then gets the same triangles on its inner side. How many these are shows only at the end, so the number for
        # the simplifier goes down until both together fit. The smallest mesh has no inner sides and does not come here.
        def lighter(v, f, n, count, weight, uv=None, lock=None, options=0, bend=None, of=None, piece=None):
            if lock is not None:
                return simplify(v, f, n, count, weight, uv, lock, options, bend)
            f, most = pairs.outer(f, of), count
            for _ in range(6):
                g, err = simplify(v, f, n, most, weight, uv, None, options, bend)
                g = pairs.both(g, of, piece)
                if len(g) <= count:
                    break
                most -= len(g) - count
            return g, err
    # A robe has wide cloth and about a hundred small parts. It may ask for more triangles in its largest mesh, such as "largest": 34000. The
    # budget ends at 35,000.
    g, err = lighter(v, f, n, outfit.get("largest", LEVELS[0]), 0.25, bend=bend)
    # A sole follows its bend in the largest mesh too, when a triangle there reaches from the foot to the toes. In `k_m` one did, 9 cm long, and the foot
    # came through it while kneeling. Other soles keep the triangles that they have.
    soles = [k for k, x in enumerate(names) if x.startswith("sole")]
    reach = toe_reach(g, weight, bones, np.isin(point_part(m), soles))
    if reach > TOE_REACH:
        own = np.zeros((len(v), 7), "f4")
        for k in soles:
            i = np.nonzero(point_part(m) == k)[0]
            far = bends(name[-1], v[i], weight[i], bones)
            own[i, : far.shape[1]] = far
        g, err = lighter(v, f, n, outfit.get("largest", LEVELS[0]), 0.25, bend=np.c_[bend, own].astype("f4"))
        now = toe_reach(g, weight, bones, np.isin(point_part(m), soles))
        say(f"  the largest mesh follows the bend of the soles: one triangle takes up {now:.2f} of it, and {reach:.2f} before")
    say(f"  {len(f)} -> {len(g)} triangles, error {1000 * err:.2f} mm")
    used, new = np.unique(g, return_inverse=True)
    g = new.reshape(-1, 3)
    lab, shy, dens, wall = labels(m, v[used], g, used, names, name[-1])
    way = None
    if "cut" in outfit:
        import cut

        lab, dens, way = cut.panels(outfit, m, v[used], g, used, names, name[-1], lab, dens)
    h, back, uv, piece = layout.lay_out(v[used], g, lab, shy, dens, wall, way=way)
    of = used[back]
    size, area, turned = layout.stretch(v[of], h, uv, 2048)
    vis = dens > 0.5
    w = (area * vis) / (area * vis).sum()
    say(f"  {float(np.sqrt((size.prod(1) * w).sum())):.0f} texels per metre at 2048, stretched by more than 1.45: {100 * area[size[:, 0] / np.maximum(size[:, 1], 1e-9) > 1.45].sum() / area.sum():.2f} %, mirrored: {100 * area[turned].sum() / area.sum():.3f} %, "
        f"triangles that lie on others: {layout.covered_twice(uv, h, 4096).sum()}")
    levels = [(of, h, uv)]
    point_piece = np.zeros(len(of), int)
    point_piece[h.ravel()] = np.repeat(piece, 3)
    if "foot" in m:
        # The coarse meshes have no gap below a plate. Its wall goes straight into the cloth.
        h, of = moved(v, h, of, m["foot"], uv, point_piece)
    # From far away a plate must not sink into the suit when both get coarse. So the suit of the smallest mesh lies lower,
    # and the plates have no walls and no inner sides. Only at the openings, such as the neck, the walls stay. Things as deep as a
    # backpack keep their walls too.
    # The layers of a robe tell with `sink` how much lower each of them lies.
    deeper = np.append(m["sink"] if "sink" in m else stacked(m, names), 0.011)[point_part(m)]
    deeper = open_cloth(m, v, names, outfit, deeper)
    # "below": 5 on a loose part lets the suit below it lie 5 mm deeper in the smallest mesh, away from the edges of the part. Nobody sees it there.
    for p in outfit["parts"]:
        for k in [k for k, x in enumerate(names) if "below" in p and p["name"] in (x, x[:-2])]:
            i, suit = np.nonzero(point_part(m) == k)[0], np.nonzero(point_part(m) < 0)[0]
            away, near = core.B.cKDTree(v[i]).query(v[suit], distance_upper_bound=0.06)
            suit, near = suit[away < 0.06], i[near[away < 0.06]]
            deeper[suit] += core.smoothstep(0.01, 0.03, m["deep"][near]) * p["below"] / 1000
    far = v[of] - n[of] * deeper[of][:, None]
    bare, near = openings(name[-1], v, levels[0], np.asarray(m["hard"], bool)[point_part(m)[levels[0][0]][levels[0][1][:, 0]]] if "hard" in m else None)
    edges = bare[:0] if "worth" in m else bare                 # the robes choose with `worth` what they keep
    # An outfit of small pieces on bare skin asks with "edge_walls": true for all walls of its soft parts. They go down into the skin.
    keep_wall = np.append(~np.asarray(m["hard"], bool) if outfit.get("edge_walls") else np.zeros(len(names), bool), False)
    # A garment with very many parts or a skirt of plates can ask for a few more triangles in its two smaller meshes, such as "middle": 9500
    # and "smallest": 2400.
    for i, count in enumerate((outfit.get("middle", LEVELS[1]), outfit.get("smallest", LEVELS[2]))):
        if i and "flat" in m:
            # From far away nobody sees the slope at the edge of a plate, and its triangles are missing elsewhere.
            h, of = moved(v, h, of, m["flat"], uv, point_piece)
            far = v[of] - n[of] * deeper[of][:, None]
        src = h if i == 0 else h[~is_inner(m, of, h, None if "worth" in m else pairs) & ((walls(m, of, h) == 0) | (np.append(tall(m), False) | keep_wall)[point_part(m)[of[h[:, 0]]]] | at_openings(v[of[h]].mean(1), edges))]
        more = {"of": of, "piece": point_piece} if "worth" in m or pairs and not i else {"lock": rim_points(v, of, src, bare).astype(np.uint8)} if i else {}
        q, err = lighter(far if i else v[of], src, n[of], count, (0.1, 0.03)[i], uv, options=8 if i else 0, bend=closed[i][of] * (1, 0.5)[i], **more)
        q = clean(q, of)
        say(f"  {len(q)} triangles, error {1000 * err:.2f} mm")
        k, new = np.unique(q, return_inverse=True)
        levels.append((of[k], new.reshape(-1, 3), uv[k]))
    placed = v
    if "worth" in m:
        placed, good = tuck(m, v, [(a, b) for a, b, _ in levels[:2]])
        for i, k in enumerate(good):
            a, b, c = levels[i]
            on, new = np.unique(b[k], return_inverse=True)
            levels[i] = a[on], new.reshape(-1, 3), c[on]
        piece = piece[good[0]]
    else:
        placed = all_inside(name, m, names, v, n, weight, bones, levels)
    # Only these points go down. The layout of the texture and the directions outward stay, so every painting still fits.
    placed = goes_below(m, v, placed, names, outfit["goes_below"], levels) if "goes_below" in outfit else placed
    split = sides(m, v, f, levels) if "merge" in m and (m["merge"] != np.arange(len(v))).any() else None
    if split:
        levels = [q[:3] for q in split[0]] + levels[2:]
    out = {"piece": piece}
    for i, (a, b, c) in enumerate(levels):
        out.update({f"of{i}": a, f"f{i}": b, f"uv{i}": c})
    low = rims_up(m, levels[2], deeper[out["of2"]])
    out["low2"] = off_skin(name[-1], v, n, weight, bones, levels[2], low, near)
    # In a robe many layers of cloth lie on each other there, and the suit is left out. So each layer goes below the next one.
    out["low2"] = below_all(name[-1], m, placed, n, weight, bones, levels[2], out["low2"], soft_layers(name, m, names, placed, n) if "worth" in m else (-1,), "worth" in m)
    # The smallest mesh is shaded by its own form. The points at the edge of a plate look sideways in the fine form, and without the walls
    # this would darken whole plates.
    ids, same = np.unique(out["of2"], return_inverse=True)
    out["n2"] = core.normals(v[ids] - n[ids] * out["low2"][np.unique(out["of2"], return_index=True)[1]][:, None], same.reshape(-1)[out["f2"]])[same.reshape(-1)].astype(np.float32)
    # Everything the pictures, the tests and the game's files need, for the points of the light meshes alone.
    keep = np.unique(np.concatenate([a for a, _, _ in levels]))
    new = np.full(len(v), -1)
    new[keep] = np.arange(len(keep))
    out.update({f"k{i}": new[a] for i, (a, _, _) in enumerate(levels)})
    with np.load(BUILD / name / "bind.npz") as z:
        z_move = z["move"]
        out["move"] = z_move[:, keep]
        out["turn"] = turns(v, f, n, z_move, keep)
        out.update({k: z[k] for k in ("channels", "bones", "plate", "growth")})
    shown = pairs.normals(v, n, m["deep"]) if pairs else n
    way = shown[keep]
    if split:
        # The copies of the points at sharp corners come after all other points.
        for i in (0, 1):
            own = split[0][i][3]
            out[f"k{i}"] = np.where(own >= 0, len(keep) + own, out[f"k{i}"])
        out["turn"] = np.concatenate([out["turn"], turns(v, f, split[2], z_move, split[1], split[3])], 1)
        out["move"] = np.concatenate([out["move"], z_move[:, split[1]]], 1)
        keep, way = np.r_[keep, split[1]], np.r_[way, split[2]]
    middle = out["of1"], out["f1"], None
    place, own = placed[keep], skirt_inside(name, m, names, placed, n, weight, bones, middle)
    if own is None and "middle_inside" in outfit:
        own = middle_inside(name, m, names, placed, n, weight, bones, middle, outfit["middle_inside"])
    if own is not None:
        # The middle mesh gets its own copies of the points that go inward, after all other points. The other two meshes stay as they are.
        row = np.nonzero((own != placed)[out["of1"]].any(1))[0]
        ids, back = np.unique(out["k1"][row], return_inverse=True)
        out["k1"][row] = len(keep) + back.reshape(-1)
        out.update({k: np.concatenate([out[k], out[k][:, ids]], 1) for k in ("move", "turn")})
        keep, way, place = np.r_[keep, keep[ids]], np.r_[way, way[ids]], np.r_[place, own[keep[ids]]]
    out.update({"v": place.astype(np.float32), "n": way.astype(np.float32), "weight": weight[keep].astype(np.float32), "point_part": point_part(m)[keep]})
    out.update({k: m[k][keep] for k in ("zone", "deep_by", "deep", "source")})
    out.update({k: m[k] for k in ("names", "material")})
    if "grid" in m:
        g = v[m["grid"]]
        out["longest"] = np.array(1.001 * np.linalg.norm(g - np.roll(g, 1, 1), axis=2).max())
    save(BUILD / name / "light.npz", **out)
    say(f"{name}: light meshes in {time.time() - t0:.0f} s")
    return out


def clean(f, of) -> np.ndarray:
    """The triangles without those that have no area or that exist twice. The simplifier leaves a few of them at the seams of the texture,
    and the program that packs the models throws them away."""
    g = of[f]
    f = f[(g[:, 0] != g[:, 1]) & (g[:, 1] != g[:, 2]) & (g[:, 2] != g[:, 0])]
    return f[np.sort(np.unique(np.sort(f, 1), axis=0, return_index=True)[1])]


def carriers(m, names) -> dict:
    """For each plate that lies on another plate, the number of the plate below it."""
    return {k: next((names.index(x) for x in (on, on.rsplit("_", 1)[0], on + "_l") if x in names), -1) for k, on in enumerate(str(x) for x in m["on"]) if on and m["hard"][k]}


def sides(m, v, f, levels, sharp: float = 28.0) -> tuple:
    """Gives the wall, the slope and the face of a crisp part a direction of their own at the corners between them.

    One direction for all of them would shade the edge like soft clay, and the normal map is too coarse to correct that. So a point at such
    a corner gets one copy for each side. Gives the levels with the points split up, and for each copy its point in the fine mesh, its
    direction, and the fine triangles that it comes from as (numbers of triangles, number of the copy)."""
    point = point_part(m)
    crisp = np.zeros(len(m["names"]) + 1, bool)
    crisp[np.unique(point[m["merge"] != np.arange(len(point))])] = True
    crisp[-1] = False
    t = np.nonzero(crisp[point[f[:, 0]]])[0]
    c = np.cross(v[f[t, 1]] - v[f[t, 0]], v[f[t, 2]] - v[f[t, 0]])
    t, c = t[np.linalg.norm(c, axis=1) > 1e-10], c[np.linalg.norm(c, axis=1) > 1e-10]
    way = core.unit(c)
    at, tri = f[t].ravel(), np.repeat(np.arange(len(t)), 3)
    order = np.argsort(at, kind="stable")
    at, tri = at[order], tri[order]
    limit, groups = np.cos(np.radians(sharp)), {}
    for p in np.unique(np.concatenate([of[h].ravel() for of, h, _ in levels[:2]])):
        q = tri[np.searchsorted(at, p) : np.searchsorted(at, p, "right")]
        if len(q) < 2 or not crisp[point[p]]:
            continue
        # The largest triangle collects all that look nearly the same way, then the largest of the others does so. Neighbours of neighbours
        # do not count. On a round edge they would join the face, the slope and the wall, and the whole face would then be shaded sideways.
        left, first = np.linalg.norm(c[q], axis=1), np.zeros(len(q), int)
        for k in range(len(q)):
            if left.max() == 0:
                break
            mine = (way[q] @ way[q[left.argmax()]] > limit) & (left > 0)
            first[mine], left[mine] = k, 0
        if first.any():
            groups[p] = [(q[first == k], core.unit(c[q[first == k]].sum(0)[None])[0]) for k in np.unique(first)]
    out, number, copies = [], {}, []
    for of, h, uv in levels[:2]:
        flat = core.unit(np.cross(v[of[h[:, 1]]] - v[of[h[:, 0]]], v[of[h[:, 2]]] - v[of[h[:, 0]]]))
        key = np.full(h.shape, -1)
        for i, k in zip(*np.nonzero(np.isin(of[h], np.fromiter(groups, int, len(groups))))):
            p = of[h[i, k]]
            key[i, k] = number.setdefault((p, int(np.argmax([n @ flat[i] for _, n in groups[p]]))), len(number))
        pairs, new = np.unique(np.stack([h.ravel(), key.ravel()], 1), axis=0, return_inverse=True)
        out.append((of[pairs[:, 0]], new.reshape(-1, 3), uv[pairs[:, 0]], pairs[:, 1]))
    copies = [groups[p][k] for p, k in number]
    say(f"  {len(groups)} points lie at a sharp corner, and they have {len(copies)} sides")
    from_ = np.concatenate([t[q] for q, _ in copies]), np.repeat(np.arange(len(copies)), [len(q) for q, _ in copies])
    return out, np.array([p for p, _ in number]), np.array([n for _, n in copies]), from_


def pressed(m, names, v, n, by: float = 0.0025) -> np.ndarray:
    """The points, with each plate pressed `by` metres down where another plate covers it. A thin panel lies 2 to 3 mm above the plate
    that carries it. The light meshes are less exact than that, so spots of the lower plate would show on the panel."""
    from scipy.spatial import cKDTree

    out, f, part, face = v.copy(), m["f"], m["part"], m["face"]
    for k, under in carriers(m, names).items():
        top, rim = (np.unique(f[(part == k) & (face == i)]) for i in (0, 1))
        if under < 0 or not len(top) or not len(rim):
            continue
        inside = cKDTree(v[rim]).query(v[top])[0]
        low = np.unique(f[(part == under) & (face == 0)])
        far, i = cKDTree(v[top]).query(v[low], distance_upper_bound=0.012)
        low, i = low[np.isfinite(far)], i[np.isfinite(far)]
        # Only what lies straight below the panel counts, and nothing near its edge.
        way = v[top[i]] - v[low]
        height = (way * n[low]).sum(1)
        ok = (height > 0) & (np.linalg.norm(way - height[:, None] * n[low], axis=1) < 0.003)
        out[low[ok]] = v[low[ok]] - n[low[ok]] * (by * core.smoothstep(0.003, 0.009, inside[i[ok]]))[:, None]
    return out


def stacked(m, names) -> np.ndarray:
    """How much lower each part of an armor lies in the smallest mesh, in metres. A plate that carries other plates lies 4 mm lower, or
    8 mm when these carry plates too. A layer of clothing lies 3 mm lower. So they stay apart when all of them get coarse."""
    base = carriers(m, names)
    carries = lambda k: max([1 + carries(q) for q, b in base.items() if b == k], default=0)  # noqa: E731
    point, out = point_part(m), np.zeros(len(names))
    for k in range(len(names)):
        if m["hard"][k]:
            out[k] = 0.004 * min(carries(k), 2)
        elif (m["deep_by"][point == k] > -0.9).any():
            out[k] = 0.003
    return out


def open_cloth(m, v, names, outfit, low, near: float = 0.03, far: float = 0.08) -> np.ndarray:
    """The sink `low` of the smallest mesh with less of it where the suit lies open. The suit lies lower so that it stays below the plates.
    Where no part is near, that only makes the limbs thinner than the body, and straps hang in the air around them. A camera then looks
    through the garment between a leg and its strap. So the suit sinks by only 3 mm where every part except zones and straps is at least
    `far` metres away. It has the full sink up to `near` metres from a part. "open_sink" in the outfit file is another number for the 3 mm."""
    least = outfit.get("open_sink", 3) / 1000
    kind = {p["name"]: p.get("kind") for p in outfit["parts"]}
    thin = [kind.get(x[:-2] if x[-2:] in ("_l", "_r") else x) in ("zone", "strap") for x in names]
    point = point_part(m)
    plates, suit = np.nonzero(~np.append(thin, True)[point])[0], point < 0
    if not len(plates):
        return np.where(suit, least, low)
    away = core.B.cKDTree(v[plates[::5]]).query(v[suit], distance_upper_bound=1.01 * far)[0]
    out = low.copy()
    out[suit] += (least - out[suit]) * core.smoothstep(near, far, np.minimum(away, far))
    return out


def rims_up(m, level, low, up: float = 0.002) -> np.ndarray:
    """The sink `low` of the smallest mesh with less of it where the suit or a layer of clothing ends below another part. The plates of
    this mesh have no walls. If the suit also lay low there, a camera could look between the two and through the garment."""
    of, f, _ = level
    e = np.sort(np.concatenate([of[f][:, [0, 1]], of[f][:, [1, 2]], of[f][:, [2, 0]]]), 1)
    e, count = np.unique(e, axis=0, return_counts=True)
    below = np.maximum(m["cover"], m["deep_by"])[of] > 0.004
    return np.where(np.isin(of, e[count == 1]) & below, np.minimum(low, up), low)


def over(x, f, p, way, back: float = 0.02, far: float = 0.03):
    """How far each point `p` lies below the outermost surface in the direction `way`, the triangle there, and the place in it."""
    import trimesh

    mesh = trimesh.Trimesh(x, f, process=False)
    q, ray, tri = mesh.ray.intersects_location(p - back * way, way, multiple_hits=True)
    q = np.reshape(q, (-1, 3))          # without any hit the list has no columns
    d = ((q - p[ray]) * way[ray]).sum(1)
    # A surface that the direction only grazes tells nothing.
    ok = (d < far) & (np.abs((mesh.face_normals[tri] * way[ray]).sum(1)) > 0.3)
    q, ray, tri, d = q[ok], ray[ok], tri[ok], d[ok]
    order = np.argsort(d)
    room, at, hit = np.full(len(p), -np.inf), np.full(len(p), -1), np.zeros((len(p), 3))
    room[ray[order]], at[ray[order]], hit[ray[order]] = d[order], tri[order], q[order]
    return room, at, hit


def openings(side: str, v, level, hard=None):
    """The skin at the openings of a garment: the points of bare skin, and the numbers of the points below the garment up to 3 cm from
    them. `hard` tells which triangles belong to stiff parts. Where such a part stands more than 6 cm away from the skin, it covers
    nothing. The upper end of a backpack behind the neck is such a place, and the collar in front of it still needs its edge."""
    import onto_body

    skin = onto_body.skin(side)
    i = np.unique(skin.f)
    x, way = skin.v[i], core.normals(skin.v, skin.f)[i]
    f = level[1]
    if hard is not None and hard.any():
        f = f[~(hard & (core.B.cKDTree(x).query(v[level[0]])[0][f].min(1) > 0.06))]
    bare = over(v[level[0]], f, x, way, far=0.12)[0] < 0
    # Single points where a ray slips through are no opening.
    bare = bare[core.B.cKDTree(x).query(x, k=20)[1]].mean(1) > 0.6
    if not bare.any():
        return x[:0], i[:0]
    return x[bare], i[~bare & (core.B.cKDTree(x[bare]).query(x)[0] < 0.03)]


def at_openings(x, bare, far: float = 0.015) -> np.ndarray:
    """Which of the places `x` lie at an opening of the garment. The smallest mesh keeps the edges of the parts there. Without its edge a
    scarf ends 2 to 3 mm lower, and a ring of skin shows around the neck."""
    return core.B.cKDTree(bare).query(x)[0] < far if len(bare) else np.zeros(len(x), bool)


def rim_points(v, of, f, bare, step: float = 0.011, far: float = 0.02, wide: float = 0.018, deep: float = 0.04) -> np.ndarray:
    """Points that the smallest mesh keeps at the openings of the garment. Along the edge no place is farther than `step` metres from one.
    Without them the edge of a scarf becomes a triangle, and skin shows where the edge was. On the surface up to `deep` metres from the bare
    skin no place is farther than `wide` metres from one. Without them a neck that bends comes through the large triangles of a scarf."""
    lock = np.zeros(len(of), bool)
    e = np.sort(np.concatenate([of[f][:, [0, 1]], of[f][:, [1, 2]], of[f][:, [2, 0]]]), 1)
    e, count = np.unique(e, axis=0, return_counts=True)
    if not len(bare):
        return lock
    near = core.B.cKDTree(bare)
    some = []
    for ids, most, apart in ((np.unique(e[count == 1]), far, step), (np.unique(e), deep, wide)):
        ids = ids[near.query(v[ids])[0] < most]
        left = core.B.cKDTree(v[some]).query(v[ids])[0] if some else np.full(len(ids), np.inf)
        while len(ids) and left.max() > apart:
            k = int(left.argmax())
            some.append(ids[k])
            left = np.minimum(left, np.linalg.norm(v[ids] - v[ids[k]], axis=1))
    return np.isin(of, some)


def off_skin(side: str, v, n, weight, bones: list, level, low, p, clear: float = 0.002, most: float = 0.008, back: float = 0.02, far: float = 0.03) -> np.ndarray:
    """The sink `low` of the smallest mesh, changed so that the skin near the openings of the garment stays below it. A scarf of a few
    dozen triangles would cut through the neck. The points of such triangles go outward by up to `most` metres.

    `p` are the numbers of the skin points near the openings. The skin farther inside needs no room, because the game does not draw it.
    In the base pose the skin gets `clear` metres of room. In every fourth frame of the clips it may lie higher by the way that the game
    moves the skin inward below this mesh."""
    import clips
    import joints
    import motion as mo
    import onto_body
    from common import GENDER

    if not len(p):
        return low
    of, f, _ = level
    ids, same = np.unique(of, return_inverse=True)
    skin, own = onto_body.skin(side), mo.motion(GENDER[side])
    y, up = skin.v[p], core.normals(skin.v, skin.f)[p]
    # The pairs of a triangle and a skin point that lie close to each other.
    mid = v[of[f]].mean(1)
    size = np.linalg.norm(v[of[f]] - mid[:, None], axis=2).max(1)
    tri, at = np.nonzero(np.linalg.norm(mid[:, None] - y[None], axis=2) < size[:, None] + 0.04)
    moves = np.concatenate([np.tile(np.eye(3, 4), (1, len(own.names), 1, 1)), clips.moves(side, 4)])
    cloth = np.einsum("pb,fbij->fpij", weight[ids], joints.place(moves, own.names, bones), optimize=True)
    body = np.einsum("pb,fbij->fpij", own.w[p], moves, optimize=True)
    ways = core.unit(np.einsum("fpij,pj->fpi", body[..., :3], up))
    starts = np.einsum("fpij,pj->fpi", body[..., :3], y) + body[..., 3] - back * ways
    turned = np.einsum("fpij,pj->fpi", cloth[..., :3], n[ids])
    room_for = np.where(np.arange(len(moves)) == 0, clear, clear - TUCK)
    out, best, counts, left = low.copy(), low, [], np.arange(len(moves))
    for _ in range(16):
        x0, push, bad, still = v[of] - n[of] * out[:, None], np.zeros(len(ids)), 0, []
        for k in left:
            x = np.einsum("pij,pj->pi", cloth[k][same][..., :3], x0) + cloth[k][same][..., 3]
            a, ab, ac = (x[f[tri, j]] - (0 if j == 0 else x[f[tri, 0]]) for j in range(3))
            w, to = ways[k][at], starts[k][at] - a
            c, q = np.cross(w, ac), np.cross(to, ab)
            flat = (ab * c).sum(1)
            # A triangle that the direction only grazes tells nothing.
            ok = np.abs(flat) > 0.3 * np.linalg.norm(np.cross(ab, ac), axis=1).clip(1e-12)
            s, t, d = (np.where(ok, z, 0) / np.where(ok, flat, 1) for z in ((to * c).sum(1), (w * q).sum(1), (ac * q).sum(1)))
            i = np.nonzero(ok & (s >= 0) & (t >= 0) & (s + t <= 1) & (d >= 0) & (d < back + far))[0]
            i = i[np.lexsort((-d[i], at[i]))]
            i = i[np.unique(at[i], return_index=True)[1]]                      # the outermost surface over each skin point
            need = room_for[k] - (d[i] - back)
            bad += int((need > clear).sum())
            i, need = i[need > 2e-4], need[need > 2e-4]
            if not len(i):
                continue
            still.append(k)
            # Each corner goes along its own direction. It helps as much as this direction leads away from the skin.
            g = same[f[tri[i]]]
            help_ = (turned[k][g] * w[i][:, None]).sum(2).clip(0) * np.c_[1 - s[i] - t[i], s[i], t[i]].clip(0, 1)
            np.maximum.at(push, g.ravel(), (need[:, None] * help_ / np.maximum((help_**2).sum(1, keepdims=True), 0.1)).ravel())
        counts.append(bad)
        if bad < min(counts[:-1], default=np.inf):
            best = out.copy()
        if not still:
            break
        left = np.array(still)
        out = np.maximum(out - push[same], low - most)
    say(f"  skin near the openings that comes through the smallest mesh: {counts[0]} of {len(p) * len(moves)} points in {len(moves)} poses before, {min(counts)} after")
    return best


@lru_cache(maxsize=1)
def outermost():
    """Two programs that tell how far each place lies below the outermost of the triangles near it, or minus infinity where none lies above it.

    The first one takes the points and their directions, the places as three points and their shares, and the triangles, where those of place `i` are the
    ones from `first[i]` to `first[i + 1]`. The second one first takes what each point does in many poses (poses x points x 3 x 4), and gives poses x places. It
    starts its threads only once. A call for each pose took seven times as long while other programs filled the processor."""
    import numba as nb

    @nb.njit
    def cross(ax, ay, az, bx, by, bz):
        return ay * bz - az * by, az * bx - ax * bz, ax * by - ay * bx

    @nb.njit
    def mixed(x, h, u):
        return u[0] * x[h[0], 0] + u[1] * x[h[1], 0] + u[2] * x[h[2], 0], u[0] * x[h[0], 1] + u[1] * x[h[1], 1] + u[2] * x[h[2], 1], u[0] * x[h[0], 2] + u[1] * x[h[1], 2] + u[2] * x[h[2], 2]

    @nb.njit
    def some(y, way, places, one, near, first, back, far, top):
        for q in range(len(places)):
            px, py, pz = mixed(y, places[q], one[q])
            wx, wy, wz = mixed(way, places[q], one[q])
            long = (wx * wx + wy * wy + wz * wz) ** 0.5
            for j in range(first[q], first[q + 1]):
                o, a, b = near[j, 0], near[j, 1], near[j, 2]
                ox, oy, oz = y[o, 0], y[o, 1], y[o, 2]
                ax, ay, az, bx, by, bz = y[a, 0] - ox, y[a, 1] - oy, y[a, 2] - oz, y[b, 0] - ox, y[b, 1] - oy, y[b, 2] - oz
                tx, ty, tz = px - ox, py - oy, pz - oz
                cx, cy, cz = cross(wx, wy, wz, bx, by, bz)
                fx, fy, fz = cross(ax, ay, az, bx, by, bz)
                flat = ax * cx + ay * cy + az * cz
                # A triangle that the direction only grazes tells nothing.
                if abs(flat) <= 0.3 * long * (fx * fx + fy * fy + fz * fz) ** 0.5:
                    continue
                rx, ry, rz = cross(tx, ty, tz, ax, ay, az)
                s, t, d = (tx * cx + ty * cy + tz * cz) / flat, (wx * rx + wy * ry + wz * rz) / flat, long * (bx * rx + by * ry + bz * rz) / flat
                if s >= 0 and t >= 0 and s + t <= 1 and -back < d < far and d > top[q]:
                    top[q] = d

    @nb.njit
    def run(y, way, places, one, near, first, back, far):
        top = np.full(len(places), -np.inf)
        some(y, way, places, one, near, first, back, far, top)
        return top

    @nb.njit(parallel=True)
    def poses(go, x, way, places, one, near, first, back, far):
        top = np.full((len(go), len(places)), -np.inf)
        for k in nb.prange(len(go)):
            y, turned = np.empty((len(x), 3)), np.empty((len(x), 3))
            for p in range(len(x)):
                for i in range(3):
                    a = go[k, p, i]
                    turned[p, i] = a[0] * way[p, 0] + a[1] * way[p, 1] + a[2] * way[p, 2]
                    y[p, i] = a[0] * x[p, 0] + a[1] * x[p, 1] + a[2] * x[p, 2] + a[3]
            some(y, turned, places, one, near, first, back, far, top[k])
        return top

    return run, poses


def lies_above(x, way, low, high, back: float, far: float) -> bool:
    """Whether the triangles `high` lie above more corners of the triangles `low` than below them."""
    own = np.unique(low)
    lo, hi = x[high].min((0, 1)) - far, x[high].max((0, 1)) + far
    own = own[((x[own] > lo) & (x[own] < hi)).all(1)]
    if not len(own):
        return False
    mid = x[high].mean(1)
    size = np.linalg.norm(x[high] - mid[:, None], axis=2).max(1)
    close = core.B.cKDTree(mid).query_ball_point(x[own], size.max() + 0.02)
    near = np.concatenate([np.asarray(q, int) for q in close])
    if not len(near):
        return False
    top = outermost()[0](x, way, np.repeat(own[:, None], 3, 1), np.tile([1.0, 0, 0], (len(own), 1)), high[near], np.cumsum([0, *map(len, close)]), back, far)
    return (top > 0).sum() > (np.isfinite(top) & (top <= 0)).sum()


def stay_inside(side: str, m, v, n, weight, bones: list, level, layer: int = -1, clear: float = 0.0005, most: float = 0.005, back: float = 0.012, far: float = 0.03, tilt: bool = False) -> np.ndarray:
    """The points `v` with the hidden places of the suit a little deeper, where a mesh would let the suit come through the parts on it.

    The suit lies only 2 to 3 mm below a boot or below the top of a skirt. Both have triangles of up to 8 cm in the middle mesh, and they lie
    differently. When the toes or the hip bend, a corner of the one cuts through the other. So the places of the suit that lie below another
    part in the base pose are followed through every fourth frame of the clips. Where one of them comes closer to the outside than `clear` metres, the
    corners of its triangle go inward, by up to `most` metres. Corners of triangles that can be seen, whole or in part, stay where they are.
    A corner also stays `clear` metres above the skin, because the game still draws some of the skin below a skirt.

    `layer` names another soft part instead of the suit, such as a vest below a back plate. Then only the parts count that lie above it in the base
    pose. The suit lies right below the vest, and without this rule it would count as an outside that the vest has left.
    With `tilt` a hidden corner also goes inward when one of its triangles can be seen in part. In the smallest mesh nobody sees such a triangle tilt by a
    few millimetres."""
    import clips
    import joints
    import motion as mo
    import onto_body
    from common import GENDER

    of, f, _ = level
    ids, same = np.unique(of, return_inverse=True)
    g, part = same.reshape(-1)[f], point_part(m)[of[f[:, 0]]]
    x, way = v[ids], n[ids]
    a, on_it = g[part == layer], [k for k in np.unique(part) if k != layer]
    if layer >= 0 and len(a):
        # Only the outside tells this. The inner side of a boot looks at the foot, and from there the sole lies behind it.
        outside = g[(part == layer) & ~is_inner(m, of, f) & (walls(m, of, f) == 0)]
        on_it = [k for k in on_it if lies_above(x, way, outside, g[part == k], back, far)]
    b = g[np.isin(part, on_it)]                                               # the triangles of the suit are in `a`, and those of the parts on it in `b`
    if not len(a) or not len(b):
        return v
    # Six places in each triangle of the suit, or its middle in another part, three near its corners, and last the corners of all triangles.
    share = np.r_[np.random.default_rng(1).dirichlet((1, 1, 1), 6) if layer < 0 else np.full((1, 3), 1 / 3), np.eye(3) * 0.9 + 0.1 / 3]
    own = np.unique(a)
    places, one = np.r_[np.repeat(a, len(share), 0), np.repeat(own[:, None], 3, 1)], np.r_[np.tile(share, (len(a), 1)), np.tile([1.0, 0, 0], (len(own), 1))]
    mid = x[b].mean(1)
    size = np.linalg.norm(x[b] - mid[:, None], axis=2).max(1)
    close = core.B.cKDTree(np.einsum("qk,qkx->qx", one, x[places])).query_ball_point(mid, size + 0.02)
    tri, at = np.repeat(np.arange(len(b)), [len(q) for q in close]), np.concatenate([np.asarray(q, int) for q in close])
    run, poses = outermost()

    def pick(some):
        """The places `some`, with the triangles near each of them."""
        new = np.full(len(places), -1)
        new[some] = np.arange(len(some))
        k = np.nonzero(new[at] >= 0)[0]
        k = k[np.argsort(new[at[k]], kind="stable")]
        return places[some], one[some], b[tri[k]], np.searchsorted(new[at[k]], np.arange(len(some) + 1)), back, far

    top = run(x, way, *pick(np.arange(len(places))))
    can, room = np.zeros(len(ids)), np.zeros(len(ids))
    can[own] = top[-len(own) :] > 0
    if not tilt:
        can[a[(top[: -len(own)].reshape(len(a), -1) <= 0).any(1)]] = 0            # a corner of a triangle that can be seen in part stays too
    room[own] = np.clip(onto_body.surface(side).closest(x[own], way[own], 0.1)[3] - clear, 0, most)
    hidden = np.nonzero(top[: -len(own)] > 0)[0]
    below = pick(hidden)
    names = mo.motion(GENDER[side]).names
    moves = np.concatenate([np.tile(np.eye(3, 4), (1, len(names), 1, 1)), clips.moves(side, 4)])
    cloth = np.einsum("pb,fbij->fpij", weight[ids], joints.place(moves, names, bones), optimize=True)
    down, best, counts, left = np.zeros(len(ids)), np.zeros(len(ids)), [], np.arange(len(moves))
    # Only the places at corners that went down change. The others keep what the first round found: how often they come out, and in which poses they are too high.
    now, first_out, first_high = np.arange(len(hidden)), np.zeros((len(moves), len(hidden)), bool), np.zeros((len(moves), len(hidden)), bool)
    for turn in range(6):
        x0, push, bad, still = x - way * down[:, None], np.zeros(len(ids)), 0, []
        if turn:
            changed = (down[below[0]] > 0).any(1)
            now, rest = np.nonzero(changed)[0], ~changed
            some = pick(hidden[now])
        else:
            rest, some = np.zeros(len(hidden), bool), below
        tops = poses(cloth if len(left) == len(cloth) else cloth[left], x0, way, *some)
        for k, top in zip(left, tops):
            out, high = np.isfinite(top) & (top < 0), np.isfinite(top) & (top < clear - 1e-4)
            if not turn:
                first_out[k], first_high[k] = out, high
            bad += int(out.sum()) + int((first_out[k] & rest).sum())
            if not high.any() and not (first_high[k] & rest).any():
                continue
            still.append(k)
            i = np.nonzero(high)[0]
            h, u, turned = some[0][i], some[1][i], np.einsum("pij,pj->pi", cloth[k][..., :3], way)
            # Each corner goes along its own direction. It helps as much as this direction leads away from the outside.
            help_ = np.einsum("qkx,qx->qk", turned[h], core.unit(np.einsum("qk,qkx->qx", u, turned[h]))).clip(0) * u * can[h]
            np.maximum.at(push, h.ravel(), ((clear - top[i])[:, None] * help_ / np.maximum((help_**2).sum(1, keepdims=True), 0.1)).ravel())
        counts.append(bad)
        if bad < min(counts[:-1], default=np.inf):
            best = down.copy()
        if not still or not push.any():
            break
        left, down = np.array(still), np.minimum(down + push, room)
    if layer >= 0 and best.max() < 1e-4:
        return v
    say(f"  {'the suit' if layer < 0 else str(m['names'][layer])} comes through the parts on it: {counts[0]} of {len(below[0]) * len(moves)} places in {len(moves)} poses before, {min(counts)} after, "
        f"and {(best > 1e-4).sum()} points lie up to {1000 * best.max():.1f} mm deeper")
    out = v.copy()
    out[ids] -= way * best[:, None]
    return out


def all_inside(name: str, m, names, v, n, weight, bones: list, levels) -> np.ndarray:
    """`stay_inside` for the soft layers in the largest mesh and for the suit in the middle one.

    In a kick to the side a vest came a little too far out of the back plate on it, and trousers out of the pads at the hip. The outer layers
    come first, so that those below them see where they lie now. Gloves and soles lie below nothing. A skirt and the flat piece on it move by
    themselves in the game. Their two sides are paired (`pair`) and only 4 mm apart, so the outer one would go through the inner one."""
    import numba as nb

    paired = np.unique(point_part(m)[m["pair"] >= 0]) if "pair" in m else []
    soft = [k for k in soft_layers(name, m, names, v, n) if k not in paired]
    # Two garments are built at once, and other programs need the processor too.
    before = nb.get_num_threads()
    nb.set_num_threads(min(4, before))
    try:
        for k in soft:
            v = stay_inside(name[-1], m, v, n, weight, bones, levels[0], k)
        return stay_inside(name[-1], m, v, n, weight, bones, levels[1])
    finally:
        nb.set_num_threads(before)


def skirt_inside(name: str, m, names, v, n, weight, bones: list, level):
    """The points `v` with the inner side of a skirt of plates below its outer side in the middle mesh, in the base pose and in the clips.
    None for every garment without such a skirt.

    The skirt of armor M has steps and gaps on its outer side alone. So its two sides cannot have the same triangles (`budget.Pairs`), and they
    lie only a few millimetres apart. In the middle mesh the triangles are up to 6 cm long. Where the skirt bends over the hip, the inner side came out
    through the outer one and looked like a hole. Of `m_f` this was 0.144 % in a roll, and 0.015 % after this step.

    The corners go inward, first with `tuck` and then with `stay_inside`, which follows them through the clips."""
    own = [k for k, x in enumerate(names) if x.startswith("skirt")]
    low = (m["face"] == 2) & np.isin(m["part"], own)
    if "pair" in m or "worth" in m or not low.any():
        return None
    of, f, _ = level
    f = f[np.isin(point_part(m)[of[f[:, 0]]], own)]
    out, _ = tuck(m, v, [(of, f)])
    # For `stay_inside` the inner side is a part of its own that lies below the skirt, and its directions lead to the outer side.
    k = len(names)
    apart = {**m, "part": np.where(low, k, m["part"]), "face": np.where(low, 0, m["face"]), "names": np.append(names, "the inner side of the skirt")}
    inner = point_part(apart) == k
    return stay_inside(name[-1], apart, out, np.where(inner[:, None], -n, n), weight, bones, (of, f, None), k, clear=0.001, most=0.008)


def middle_inside(name: str, m, names, v, n, weight, bones: list, level, wishes: list) -> np.ndarray:
    """The points `v` with some soft layers of a robe below the layers on them in the middle mesh, in the base pose and in the clips.

    The outfit file names these layers without their side, such as `"middle_inside": ["boot"]`. The middle mesh of a robe has triangles of up to 8 cm. A knee
    bends the wide end of the trousers, but not the shaft of the boot in it, and then the boot came out behind the knee as a row of teeth. Of `n_m`
    this was 0.104 % in a kick. The corners of the named layers now go inward by up to 8 mm where another layer hides them, also when only a part of a
    triangle is hidden. Only the middle mesh changes."""
    side = lambda x: x[:-2] if x[-2:] in ("_l", "_r") else x  # noqa: E731
    lower = [k for k, x in enumerate(names) if side(x) in wishes]
    if gone := set(wishes) - {side(names[k]) for k in lower}:
        raise SystemExit(f"{name}: `middle_inside` names layers that the garment does not have: {sorted(gone)}")
    for k in lower:
        v = stay_inside(name[-1], m, v, n, weight, bones, level, k, clear=0.001, most=0.008, tilt=True)
    return v


def soft_layers(name: str, m, names, v, n) -> list:
    """The soft parts of a garment that can lie below another one. The one that is farthest from the skin comes first."""
    import onto_body

    point, skin = point_part(m), onto_body.surface(name[-1])

    def away(k):
        some = np.nonzero(point == k)[0]
        some = some[:: len(some) // 300 + 1]
        return np.median(skin.closest(v[some], n[some], 0.1)[3])

    with np.load(BUILD / name / "bind.npz") as z:
        soft = [k for k in np.nonzero(z["plate"] < 0)[0] if (point == k).any() and not names[k].startswith(("skirt", "glove", "sole"))]
    return sorted(soft, key=away, reverse=True)


def below_all(side: str, m, v, n, weight, bones: list, level, low, layers=(-1,), tilt: bool = False) -> np.ndarray:
    """The sink `low` of the smallest mesh, with `stay_inside` for its suit or for the `layers`. Its triangles are up to 7 cm long, and the foot in a boot
    came out at the edge of the sole when the toes bend. In a robe they are up to 24 cm long, and the coat of `n_m` came out through its shawl."""
    of = level[0]
    for k in layers:
        sunk = v.copy()
        sunk[of] -= n[of] * low[:, None]
        deeper = stay_inside(side, m, sunk, n, weight, bones, level, k, tilt=tilt)
        low = low + ((sunk[of] - deeper[of]) * n[of]).sum(1)
    return low


def reach(mesh, q, way, far: float = 0.012):
    """Whether the first surface above each point `q` in the direction `way` is farther away than `far`, or missing."""
    hit, ray, _ = mesh.ray.intersects_location(q + way * 1e-5, way, multiple_hits=True)
    d = np.full(len(q), np.inf)
    np.minimum.at(d, ray, np.linalg.norm(np.reshape(hit, (-1, 3)) - q[ray], axis=1))          # without any hit the list has no columns
    return d > far


def tuck(m, v, levels, rounds: int = 8, clear: float = 0.002, least: float = 0.0006, most: float = 0.006):
    """The points `v` with the inner sides back below the outer sides. The simplifier may move each side of a thin cloth by more than
    its thickness. The inner side then lies above the outer side and shows as a dark patch. `levels` holds the points and the triangles
    of each light mesh. Points of the edge and parts whose two sides have the same triangles (`budget.Pairs`) stay where they are.

    The sides get `clear` metres between them, because a heavy or strong body bends them against each other.

    Also tells for each light mesh which triangles to keep. An inner triangle that still lies above the outer side, or less than `least`
    below it, because its corners are on the edge, is left out. Nobody can look through there, since the outer side is behind it."""
    import trimesh

    below, above = np.zeros(len(v), bool), np.zeros(len(v), bool)
    below[m["f"][m["face"] == 2].ravel()] = True
    above[m["f"][m["face"] != 2].ravel()] = True
    loose = m["pair"] < 0 if "pair" in m else np.ones(len(v), bool)
    free = below & ~above & loose
    part, start, out = point_part(m), v, v.copy()
    share = np.random.default_rng(1).dirichlet((1, 1, 1), 16)
    share = np.r_[share, np.eye(3) * 0.94 + 0.02]
    first = last = 0
    for step in range(rounds):
        push, wrong = np.zeros_like(out), 0
        size = np.zeros(len(out))
        good = [np.ones(len(f), bool) for _, f in levels]
        for (of, f), keep in zip(levels, good):
            g = of[f]
            low = below[g].all(1)
            for p in np.unique(part[g[low & loose[g].all(1), 0]]):
                mine = part[g[:, 0]] == p
                a, b = g[mine & ~low], g[mine & low & loose[g].all(1)]
                if not len(a):
                    continue
                outer = trimesh.Trimesh(out, a, process=False)
                q = np.einsum("sk,tkx->tsx", share, out[b])
                near, far, at = trimesh.proximity.closest_point(outer, q.reshape(-1, 3))
                n = outer.face_normals[at]
                up = ((q.reshape(-1, 3) - near) * n).sum(1)
                # Only places over the outer side, and not those next to its edge.
                need = np.where((np.abs(up) > 0.7 * far) & (far < 0.006) & (up > -clear), up + clear, 0)
                # Where two sheets cross over each other, the inner side of the upper one has its own outer side above it.
                high = np.nonzero(need > clear)[0]
                if len(high):
                    need[high[~reach(outer, q.reshape(-1, 3)[high], n[high])]] = 0
                need = need.reshape(len(b), -1)
                # The simplifier can pull the outer side over the edge. Such a triangle has all its corners on the inner side of the edge but
                # looks outward. It belongs to the outer side, and without it the cloth has a hole.
                face = np.cross(out[b[:, 1]] - out[b[:, 0]], out[b[:, 2]] - out[b[:, 0]])
                need[np.einsum("tk,tsk->t", face, n.reshape(len(b), -1, 3)) > 0] = 0
                wrong += int((need > clear).sum())
                keep[np.nonzero(mine & low & loose[g].all(1))[0][(need > clear - least).any(1)]] = False
                n = n.reshape(len(b), -1, 3)
                can = free[b]
                # Each corner that may move takes the push of the samples, by its share in them.
                give = need[:, :, None] * share[None] * can[:, None] / np.maximum(((share[None] * can[:, None]) ** 2).sum(-1, keepdims=True), 0.05)
                worst = give.argmax(1)
                for k in range(3):
                    row = np.arange(len(b))
                    amount, way = give[row, worst[:, k], k], n[row, worst[:, k]]
                    for i in np.argsort(amount):
                        if amount[i] > size[b[i, k]]:
                            size[b[i, k]], push[b[i, k]] = amount[i], -way[i] * amount[i]
        first, last = (wrong if step == 0 else first), wrong
        if not size.any() or step == rounds - 1:
            break
        out += push
        d = out - start
        long = np.linalg.norm(d, axis=1)
        out = np.where((long > most)[:, None], start + d * (most / np.maximum(long, 1e-9))[:, None], out)
    say(f"  inner sides above their outer sides: {first} places before, {last} after, {[int((~k).sum()) for k in good]} triangles left out")
    return out, good


def goes_below(m, v, placed, names, wishes, levels) -> np.ndarray:
    """The points `placed` of the light meshes, with the ridge of a layer below the upper edge of the piece that it hides behind.

    A tunic hangs over its belt as a roll. Below the roll the cloth runs inward and then turns down behind the belt. In this inner corner it
    has a small ridge that faces upward. The camera of the game looks down a little, so it sees the ridge over the belt. The light meshes
    have few points there, and the ridge becomes a row of teeth.

    The field stands in the outfit file, such as `"goes_below": {"belt_cord": {"layers": ["tunic", "lapel"]}}`. The name is the piece on top
    of the belt, and `layers` are the layers behind it. Everything else comes from the shape itself:
    - The upper edge and the inner edge of the piece are measured in 72 directions around it.
    - A camera that looks down by `look` (5) degrees sees the cloth behind the piece down to a certain depth. The farther the cloth lies
      behind the piece, the deeper it is.
    - The ridge is all cloth behind the piece that faces upward, that this camera sees, and that lies at most `high` (10) millimetres above the
      upper edge. Each place of it goes down to where the camera no longer sees it.
    - The cloth around the ridge goes with it, and this runs out to zero over `run` (13) millimetres, or over twice the way down where that
      is more. So the cloth is never pressed together by more than three quarters.
    - Cloth that lies over the piece itself may come down onto it, and not into it."""
    point, out = point_part(m), placed.copy()
    n = core.normals(v, m["f"])
    short = lambda x: x[:-2] if x[-2:] in ("_l", "_r") else x  # noqa: E731
    used = np.unique(np.concatenate([of for of, _, _ in levels]))
    outer = np.zeros(len(v), bool)
    outer[m["f"][m["face"] != 2].ravel()] = True
    for piece, p in wishes.items():
        high, run, look = p.get("high", 10) / 1000, p.get("run", 13) / 1000, np.tan(np.radians(p.get("look", 5)))
        c = v[np.isin(point, [k for k, x in enumerate(names) if short(x) == piece])]
        mine = np.isin(point, [k for k, x in enumerate(names) if short(x) in p["layers"]])
        if not len(c) or not mine.any():
            raise SystemExit(f"goes_below: there is no {piece} or none of the layers {p['layers']}")
        mid = (c.min(0) + c.max(0)) / 2

        def around(x):
            return ((np.degrees(np.arctan2(x[:, 0] - mid[0], x[:, 2] - mid[2])) + 180) / 5).astype(int) % 72, np.hypot(x[:, 0] - mid[0], x[:, 2] - mid[2])

        side, r = around(c)
        if len(np.unique(side)) < 72:
            raise SystemExit(f"goes_below: {piece} does not go all the way around")
        top, inner = np.array([c[side == k, 1].max() for k in range(72)]), np.array([r[side == k].min() for k in range(72)])

        def place(x):
            """How far points lie above the upper edge of the piece, and how far behind its inner edge."""
            k, far = around(x)
            return x[:, 1] - top[k], inner[k] - far

        i = np.nonzero(mine & outer & (n[:, 1] > 0.3))[0]
        tall, behind = place(v[i])
        under = 0.0007 + look * behind
        on = (behind > 0) & (tall > -under) & (tall < high)
        ridge, down = v[i[on]], (tall + under)[on]
        k = used[mine[used]]
        tall, behind = place(placed[k])
        near = (np.abs(tall) < 0.05) & (behind > -0.03)          # not the sleeves that hang beside the belt
        k, tall, behind = k[near], tall[near], behind[near]
        if not len(ridge) or not len(k):
            say(f"  goes_below: no ridge behind {piece}")
            continue
        far = np.linalg.norm(placed[k][:, None] - ridge[None], axis=2)
        wide = np.maximum(run, 2 * down)
        way = (down * (1 - core.smoothstep(0.1, 1.0, far / wide))).max(1)
        way *= core.smoothstep(-0.008, 0.002, behind)
        way = np.where(behind < 0, np.minimum(way, np.maximum(tall - 0.0003, 0)), way)
        # No triangle may turn over. Where one does, its corners go down less.
        less, turned = np.ones(len(v)), []
        for step in range(30):
            out[k, 1] = placed[k, 1] - way * less[k]
            turned = []
            for of, f, _ in levels:
                g = of[f]
                g = g[np.isin(g, k).any(1)]
                a, b = (np.cross(x[g[:, 1]] - x[g[:, 0]], x[g[:, 2]] - x[g[:, 0]]) for x in (placed, out))
                over = (a * b).sum(1) < 0.17 * np.linalg.norm(a, axis=1) * np.linalg.norm(b, axis=1)
                turned.append(int(over.sum()))
                less[np.unique(g[over])] *= 0.93
            if not sum(turned):
                break
        say(f"  goes_below: {len(ridge)} places of the ridge behind {piece}, {int((way > 1e-5).sum())} points go down, by {1000 * np.median(down):.1f} mm at half of the ridge and {1000 * (way * less[k]).max():.1f} mm at most, {int((less[k] < 1).sum())} of them less far so that no triangle turns over (left: {turned})")
    return out


def point_part(m):
    point = np.full(len(m["v"]), -1)
    point[m["f"].ravel()] = np.repeat(m["part"], 3)
    return point


def is_inner(m, of, f, pairs=None):
    """Which triangles belong to an inner side. The two sides of the parts in `pairs` share the points of their rim. A triangle with three
    points of the rim, at the corner of a skirt, belongs to the outer side."""
    inner = np.zeros(len(m["v"]), bool)
    inner[m["f"][m["face"] == 2].ravel()] = True
    out = inner[of[f]].all(1)
    return np.where(pairs.on[of[f]].all(1), pairs.inner[of[f]].any(1), out) if pairs else out


def look(name: str, side: str, path) -> None:
    from render import Mesh, renderer, sheet

    with np.load(BUILD / name / "parts.npz") as z:
        m = {k: z[k] for k in z.files}
    with np.load(BUILD / name / "light.npz") as z:
        l = {k: z[k] for k in z.files}
    r = renderer()
    n = core.normals(m["v"], m["f"])
    paint = np.array([build.COLOURS.get(k, build.COLOURS["cloth"])[0] for k in m["material"]] + [build.COLOURS["suit"][0]])
    point = np.full(len(m["v"]), -1)
    point[m["f"].ravel()] = np.repeat(m["part"], 3)
    rows = []
    for i in range(3):
        of, f = l[f"of{i}"], l[f"f{i}"]
        c = paint[point[of]]
        x = m["v"][of] - (n[of] * l["low2"][:, None] if i == 2 else 0)
        nn = n[of]
        if i == 2:
            _, a, b = np.unique(np.round(x, 6), axis=0, return_index=True, return_inverse=True)
            nn = core.normals(x[a], b.ravel()[f])[b.ravel()]
        rows.append([r.look([Mesh(x, f, nn, colour=c, rough=0.4)], *q, size=(860, 860)) for q in ((20, 6, (0, 0.85, 0), 1.75), (20, 8, (0, 1.3, 0), 0.8), (200, 8, (0, 1.3, 0), 0.8))])
    uv, f = l["uv0"], l["f0"]
    rng = np.random.default_rng(1).uniform(0.25, 1, (l["piece"].max() + 1, 3))
    c = np.zeros((len(uv), 3))
    c[f.ravel()] = np.repeat(rng[l["piece"]], 3, axis=0)
    # A checked cloth on the mesh shows stretched places.
    x = np.indices((2048, 2048)).sum(0) if False else (np.indices((2048, 2048)) // 32).sum(0) % 2
    check = np.repeat((0.35 + 0.5 * x)[..., None], 3, 2)
    of = l["of0"]
    rows.append([r.look([Mesh(np.c_[uv, 0 * uv[:, 0]], f, colour=c, plain=True)], 0, 0, (0.5, 0.5, 0), 1.0, (1290, 1290), ground=(0, 0, 0)),
                 r.look([Mesh(m["v"][of], f, n[of], uv=uv, texture=check, rough=0.7)], 20, 6, (0, 0.85, 0), 1.75, (1290, 1290))])
    sheet(rows, path)


if __name__ == "__main__":
    name = sys.argv[1]
    make(name)
    look(name, name[-1], BUILD / name / "light.png")
