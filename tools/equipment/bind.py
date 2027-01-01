"""Ties an outfit to the body: how every point moves with each body slider, and which bones carry it.

    python bind.py h_m

A plate is stiff. For each slider it can move, turn, and grow along its own three axes, and it can do nothing else. Moves
of several sliders add up, and a sum of such moves is again such a move, so a plate never bends on any body. No body makes a
plate more than 25 % larger or smaller along one of its axes.

A plate hangs on one bone, or on a fixed mix of a few bones that is the same for all of its points. A shoulder plate is an
example: it goes partly with the collar bone and partly with the upper arm. The mix is the one that keeps the plate closest to
the skin below it in all test clips. A mix makes a plate a little smaller while its bones are turned against each other, so
the mix is only as strong as `SQUEEZE` allows. A plate over a joint that bends far, such as a knee guard, asks for `"joint"`
in the outfit file. It then hangs on a helper joint of its own, which never makes it smaller, see joints.py. A plate on a soft
part gets one by itself where the skin below it hangs on several bones, see `JOINED`.

The newer bodies have helper bones between the ordinary ones, and their skin hangs on them. There, each plate takes the bone that fits the
skin below it best over all clips as its main bone, see `best_bone`. The shares that an outfit file asks for with `"hang"` go
from a limb bone to the helper bones that carry its skin, see `carried`.

The suit below a plate moves exactly as the plate does, up to a few millimetres outside its edge. From there it goes over to
the movement of the body. So no gap opens at the edge of a plate, whatever the body does.
"""
from __future__ import annotations

import sys
import time

import one_thread  # noqa: F401  (before numpy)

import numpy as np
import scipy.sparse as sp

import joints
import onto_body
import parts as pt
from common import BUILD, GENDER, core, save, say, solver

GROWTH = 0.245          # The limit is 25 %. The rest is room for rounding.
HELPER = "hlp_"         # The names of the helper bones of the newer bodies hold this.
HOLD = 0.006            # The suit follows a plate up to this far outside its edge, in metres.
FADE = 0.025            # From there the plate's hold on the suit gets weaker over about this distance.
JOINT = 0.010           # The same distance for the bones. Two plates near a joint hang on bones that are not neighbours, such as the
                        # chest and the upper arm. The suit between them has to follow the bone in the middle.
CLOSER = 1.25           # A plate leaves the bone that follows the skin best when the body fits this much better below it with another bone.
LIMBS = {                # The helper bones along each limb bone and at its two ends, such as `lhlp_upper0_g`.
    "bicep_g": ("shoulder", "upper", "elbow"), "forearm_g": ("elbow", "fore", "wrist"), "thigh_g": ("hip", "thigh", "knee"), "shin_g": ("knee", "shin", "ankle"),
}
JOINED = 0.6            # A plate on a soft part gets a helper joint when less than this share of the skin below it hangs on its own bones.
STEADY = 25.0           # A helper joint may turn by this many degrees more from one frame to the next than the bones around it.
AGREE = (0.30, 0.70)     # A plate has no hold on the bones of the suit where less than the first share of the body hangs on the plate's own
                        # bones, and the full hold from the second share on.
SQUEEZE = 0.95           # A plate on a mix of bones keeps at least this share of its size along every direction, in every frame of the clips.
                        # So only bones that turn little against each other share a plate, such as the pelvis and the belly. A thigh
                        # plate that hangs partly on the pelvis slides off the thigh when somebody sits down.
BELOW = 30.0            # How much worse it is when a plate lies below the body than when it stands off.


def bodies(side: str, count: int = 200, seed: int = 7) -> list:
    """All bodies of the tests as lists of (channel, weight): the base body, every slider end, 7 heavy bodies and random ones."""
    from checks import random_body

    from pictures import STACKS, ends

    skin = onto_body.skin(side)
    have = skin.moves()
    g = GENDER[side]
    out = [("base body", [])] + [(n, [(n, 1.0)]) for n in have if not n.startswith("corr:")]
    for k, s in STACKS.items():
        if s:
            out.append((f"heavy: {k}", [(n, w) for q, v in s.items() for n, w in ends(g, q, v) if n in have]))
    sliders = sorted({k.rsplit(":", 1)[0] for k in have if not k.startswith("corr:")})
    rng = np.random.default_rng(seed)
    out += [(f"random {i + 1}", [(n, w) for n, w in random_body(sliders, rng) if n in have]) for i in range(count)]
    return [(n, core.with_corrections(p, have)) for n, p in out]


def table(side: str, names: list, count: int = 200) -> tuple[list, np.ndarray]:
    """The bodies of the tests as a matrix: bodies x channels."""
    got = bodies(side, count)
    at = {n: i for i, n in enumerate(names)}
    w = np.zeros((len(got), len(names)))
    for i, (_, p) in enumerate(got):
        for n, x in p:
            w[i, at[n]] += x
    return [n for n, _ in got], w


class Field:
    """How the space around the body moves with each slider."""

    def __init__(self, side: str, near: np.ndarray) -> None:
        import warp
        from contact import DEVICE, tensor, torch

        skin = onto_body.skin(side)
        self.names = list(skin.moves())
        self.a = warp.anchors_near(skin.v, near[:: max(1, len(near) // 20000)], 1800)
        w = warp.Warp(skin.v[self.a], soft=4e-3)
        self.at, self.inv, self.middle = tensor(w.a - w.middle), torch.as_tensor(w.inv, dtype=torch.float64, device=DEVICE), w.middle
        self.body = torch.as_tensor(np.stack([skin.moves()[n][self.a] for n in self.names]), dtype=torch.float64, device=DEVICE)      # channels x anchors x 3
        c, n = self.body.shape[0], self.body.shape[1]
        self.push = (self.inv @ self.body.permute(1, 0, 2).reshape(n, -1)).float()                # (anchors + 4) x (channels * 3)
        self.count = c

    def moves(self, x: np.ndarray) -> np.ndarray:
        """channels x points x 3"""
        from contact import tensor, torch

        out = []
        for i in range(0, len(x), 8192):
            q = tensor(x[i : i + 8192] - self.middle)
            k = torch.cat([-torch.cdist(q, self.at), torch.ones(len(q), 1, device=q.device), q], 1)
            out.append((k @ self.push).cpu().numpy())
        return np.concatenate(out).reshape(len(x), self.count, 3).transpose(1, 0, 2)


def stiff_fit(x, d, n, area, axes, middle, total, fixed=None):
    """The best stiff move of one plate for every channel. `total` holds the tested bodies, bodies x channels.

    Gives move, turn and growth for each channel: channels x 3 each. `n` is the direction outward at each point.
    """
    r = (x - middle)
    q = r @ axes                                    # in the plate's own axes
    m = len(x)
    # The unknowns are the move, the turn and the growth along the three axes.
    a = np.zeros((m, 3, 9))
    a[:, :, 0:3] = np.eye(3)
    a[:, 0, 4], a[:, 0, 5] = r[:, 2], -r[:, 1]
    a[:, 1, 3], a[:, 1, 5] = -r[:, 2], r[:, 0]
    a[:, 2, 3], a[:, 2, 4] = r[:, 1], -r[:, 0]
    a[:, :, 6:9] = q[:, None, :] * axes[None]
    w = area / area.sum()
    an = np.einsum("mi,mik->mk", n, a)              # the movement outward
    size = np.maximum(np.sqrt((w[:, None] * r * r).sum(0)).max(), 0.01)
    ridge = np.diag(np.r_[np.full(3, 1e-6), np.full(3, 1e-3 * size**2), np.full(3, 2e-2 * size**2)])
    free = np.arange(9) if fixed is None else np.arange(6)
    c = len(d)
    y = np.zeros((c, 9))
    if fixed is not None:
        y[:, 6:] = fixed
    rest = d - (0 if fixed is None else np.einsum("mik,ck->cmi", a[:, :, 6:], y[:, 6:]))
    full = np.einsum("m,mik,mij->kj", w, a, a)[np.ix_(free, free)] + ridge[np.ix_(free, free)]
    right = np.einsum("m,mik,cmi->ck", w, a, rest)[:, free]
    dn = np.einsum("mi,cmi->cm", n, rest)
    z = np.linalg.solve(full, right.T).T
    for _ in range(14):
        short = dn - z @ an[:, free].T > 0          # the body would come above the plate here
        h = w * BELOW * short
        left = full + np.einsum("cm,mk,mj->ckj", h, an[:, free], an[:, free])
        new = np.linalg.solve(left, (right + np.einsum("cm,cm,mk->ck", h, dn, an[:, free]))[..., None])[..., 0]
        if np.abs(new - z).max() < 1e-7:
            z = new
            break
        z = new
    y[:, free] = z
    return y[:, 0:3], y[:, 3:6], y[:, 6:9]


def grown(turn, growth, axes, total):
    """The growth along the plate's axes on each body: bodies x 3. A turn is counted too, because sums of small turns stretch a little."""
    t, s = total @ turn, total @ growth
    m = np.zeros((len(total), 3, 3))
    m[:, 0, 1], m[:, 0, 2], m[:, 1, 0], m[:, 1, 2], m[:, 2, 0], m[:, 2, 1] = -t[:, 2], t[:, 1], t[:, 2], -t[:, 0], -t[:, 1], t[:, 0]
    m += np.eye(3) + np.einsum("ik,bk,jk->bij", axes, s, axes)
    return np.linalg.norm(m @ axes, axis=1) - 1


def groups(m: dict) -> dict:
    """Hard parts that lie on other hard parts move with them. Gives the lowest part of each hard part."""
    names = [str(x) for x in m["names"]]
    out = {}
    for k, name in enumerate(names):
        if m["hard"][k]:
            q = k
            while str(m["on"][q]):
                on = str(m["on"][q])
                j = next((names.index(x) for x in (on, on.rsplit("_", 1)[0], on + "_l") if x in names), None)
                if j is None or not m["hard"][j]:
                    break
                q = j
            out[k] = q
    return out


def mirrored(bones: list) -> np.ndarray:
    """The number of the bone on the other side of the body, for each bone."""
    at = {b: i for i, b in enumerate(bones)}
    return np.array([at.get({"l": "r", "r": "l"}.get(b[0], "") + b[1:], i) for i, b in enumerate(bones)])


def hang(side: str, bones: list, plates: list, least: float = SQUEEZE) -> tuple[np.ndarray, float]:
    """The mix of bones for a plate, and the smallest size that the plate gets in the clips.

    `plates` holds one plate, or the left and the right plate of a pair, which get the same mix. For each plate it has the
    points, the weights of the skin below each point, and the bone of the outfit file. The mix has the bones of the first plate.
    With the mix the plate keeps at least the share `least` of its size.
    """
    import clips
    from scipy.optimize import nnls

    move, other = clips.moves(side, 3), mirrored(bones)                             # frames x bones x 3 x 4
    main = plates[0][2]
    some = np.array(sorted({main} | set(np.nonzero(plates[0][1].mean(0) > 0.04)[0])))
    alone = np.zeros(len(bones))
    alone[main] = 1
    if len(some) == 1:
        return alone, 1.0
    k = int(np.nonzero(some == main)[0][0])
    left, right, turns = 0, 0, []
    for i, (x, w, _) in enumerate(plates):
        q, mine = np.c_[x, np.ones(len(x))], some if i == 0 else other[some]
        to = np.einsum("fbij,pb,pj->fpi", move, w, q, optimize=True)                # where the skin below takes each point
        by = np.einsum("fbij,pj->bfpi", move[:, mine], q)
        a, b = by - by[k], to - by[k]
        left, right = left + np.einsum("afpi,bfpi->ab", a, a) / len(x), right + np.einsum("afpi,fpi->a", a, b) / len(x)
        turns.append(move[:, mine, :, :3])
    left = left + np.eye(len(some)) * 1e-3 * np.trace(left)
    # Shares of at least 0 that add up to 1. The last row, with its large numbers, holds the sum.
    root, heavy = np.linalg.cholesky(left).T, 1e3 * np.sqrt(np.trace(left))
    row = np.full((1, len(some) + 1), heavy)
    mix = nnls(np.r_[np.c_[root, np.zeros(len(some))], row], np.r_[np.linalg.solve(root.T, right), heavy])[0][:-1]
    mix[k] = 0
    mix[mix < 0.05] = 0
    turns = np.concatenate(turns)
    size = lambda s: np.linalg.svd(np.einsum("fbij,b->fij", turns, np.where(np.arange(len(some)) == k, 1 - s * mix.sum(), s * mix)), compute_uv=False)[:, 2].min()  # noqa: E731
    s = next(s for s in np.arange(1, -0.01, -0.05) if s <= 0.001 or size(s) >= least)
    out = np.zeros(len(bones))
    out[some] = np.where(s * mix < 0.03, 0, s * mix)
    out[main] += 1 - out.sum()
    return out, float(size(s))


def best_bone(side: str, bones: list, plates: list, outside: list = ()) -> int:
    """The bone that moves a plate most like the skin below it, over all clips: the bone of the outfit file or a helper bone of the body.

    The skin of the newer bodies hangs on helper bones between the ordinary ones. They bend and turn only a part of the way, and the suit
    follows them. `plates` is the same list as in `hang`. A body without helper bones keeps the bone of the outfit file.

    Skin that only slides along below a plate counts there too, but nobody sees it. What can be seen is a plate that stands off the body, and a
    body that comes out through it. A shoulder plate went best with the shoulder joint, and in a raised arm the upper arm came out through
    its lower end. So another bone wins when the body stays closer below the plate with it, by the factor `CLOSER`. `outside` holds the
    points and the directions of the outer side for each plate.
    """
    import clips

    main, other, move = plates[0][2], mirrored(bones), clips.moves(side, 3)
    some = [main] + [b for b in np.nonzero(plates[0][1].mean(0) > 0.04)[0] if HELPER in bones[b] and b != main]
    if len(some) == 1:
        return main
    miss = np.zeros(len(some))
    for i, (x, w, _) in enumerate(plates):
        q = np.c_[x, np.ones(len(x))]
        to = np.einsum("fbij,pb,pj->fpi", move, w, q, optimize=True)
        for k, b in enumerate(some):
            miss[k] += ((np.einsum("fij,pj->fpi", move[:, b if i == 0 else other[b]], q) - to) ** 2).sum(2).mean()
    best = int(miss.argmin())
    if outside:
        far = np.zeros(len(some))
        for i, (x, n) in enumerate(outside):
            far += gaps(side, x, n, clips.moves(side, 9)[:, [b if i == 0 else other[b] for b in some]])
        if far[best] > CLOSER**2 * far.min():
            best = int(far.argmin())
    return int(some[best])


def carried(side: str, bones: list, x, n, have, mix, more, joint) -> np.ndarray:
    """The shares `more` of the outfit file, where a limb bone gives its share to a helper bone that carries more of the skin below.

    The shares were chosen for bodies without helper bones. There the skin of the upper arm hung on `lbicep_g`. On the newer bodies it hangs on
    `lhlp_upper0_g` to `lhlp_upper2_g`, so a shoulder plate with 84 % of `lbicep_g` went another way than the arm below it. Of the limb bone and the
    helper bones beside it that carry more of the skin below the plate, it takes the one with which the body fits best, see `gaps`. `have` holds the
    shares of the bones in this skin. A knee plate would otherwise take the helper bone at the hip, and the trousers came out through it."""
    import clips

    move, centre, more = clips.moves(side, 9), x.mean(0) - core.unit(n.mean(0)) * (joint or 0) / 1000, more.copy()
    for b in np.nonzero(more)[0]:
        kin = tuple(f"{bones[b][0]}hlp_{x}" for x in LIMBS.get(bones[b][1:], ()))
        some = [b, *(k for k, a in enumerate(bones) if a.startswith(kin) and have[k] > have[b])] if kin else [b]
        if len(some) == 1:
            continue
        tries = np.tile(more, (len(some), 1))
        tries[:, b] = 0
        tries[np.arange(len(some)), some] += more[b]
        ways = [joints.one(move, s, centre) if joint is not None else np.einsum("fbij,b->fij", move, s) for s in (1 - more.sum()) * mix + tries]
        more = tries[int(gaps(side, x, n, np.stack(ways, 1)).argmin())]
    return more


def gaps(side: str, x, n, ways, near: float = 0.12, deep: float = 0.008) -> np.ndarray:
    """How badly the body fits below a plate in the clips with each of the movements in `ways` (every 9th frame x movements x 3 x 4), in square metres.

    It counts how much further a point of the plate stands off the skin than on the base body, and how much closer it comes to the skin than
    `deep` metres, or than on the base body where that is less. `x` and `n` are the points and the directions of the outer side of the plate."""
    import clips
    import motion as mo
    import onto_body

    move, v = clips.moves(side, 9), onto_body.skin(side).v
    on = np.nonzero(core.B.cKDTree(x).query(v, distance_upper_bound=near)[0] < near)[0]
    if not len(on):
        return np.zeros(ways.shape[1])
    y = np.einsum("pb,fbij,pj->fpi", np.asarray(mo.motion(GENDER[side]).w)[on], move, np.c_[v[on], np.ones(len(on))], optimize=True)
    rest, i = core.B.cKDTree(v[on]).query(x)
    room, out = np.minimum(((x - v[on][i]) * n).sum(1), deep), np.zeros(ways.shape[1])
    for frame, skin in enumerate(y):
        tree = core.B.cKDTree(skin)
        for k, a in enumerate(ways[frame]):
            p = x @ a[:, :3].T + a[:, 3]
            d, i = tree.query(p)
            up = np.where(((p - skin[i]) * (n @ a[:, :3].T)).sum(1) > 0, d, -d)
            out[k] += (np.maximum(up - rest, 0) ** 2 + np.maximum(room - up, 0) ** 2).mean() / len(y)
    return out


def cotan(v, f):
    """The stiffness and the area matrix of a surface."""
    n = len(v)
    rows, cols, vals = [], [], []
    for k in range(3):
        i, j, l = f[:, (k + 1) % 3], f[:, (k + 2) % 3], f[:, k]
        a, b = v[i] - v[l], v[j] - v[l]
        c = np.clip((a * b).sum(1) / np.maximum(np.linalg.norm(np.cross(a, b), axis=1), 1e-12), 0.02, 20) / 2
        rows += [i, j, i, j]; cols += [j, i, i, j]; vals += [-c, -c, c, c]
    area = np.linalg.norm(np.cross(v[f[:, 1]] - v[f[:, 0]], v[f[:, 2]] - v[f[:, 0]]), axis=1) / 6
    return sp.coo_matrix((np.concatenate(vals), (np.concatenate(rows), np.concatenate(cols))), (n, n)).tocsr(), np.bincount(f.ravel(), np.repeat(area, 3), n)


class Blend:
    """Lets the soft parts go over smoothly from what a plate does to what the body does.

    Every point wants to do what the body does there, and points at a plate want to do what the plate does. Neighbours want
    to do the same. The result is the best compromise, so it is smooth everywhere.
    """

    def __init__(self, v, f, sure, hold, reach: float) -> None:
        k, a = cotan(v, f)
        a = np.maximum(a, 1e-12)
        self.body, self.plate = a * sure, a * hold
        self.solve = solver(sp.diags(self.body + self.plate) + reach**2 * k)

    def __call__(self, body: np.ndarray, plate: np.ndarray) -> np.ndarray:
        return self.solve.solve(self.body[:, None] * body + self.plate[:, None] * plate)


def ride(side: str, x, n, f, reach: float = 0.004, clear: float = 0.002, rounds: int = 4) -> np.ndarray:
    """The weights with which a scarf stays above the skin in the clips.

    Every point wants to keep its place above the skin below it: the same distance, in the direction in which the skin faces now. The
    weights are the ones that come closest to this in every second frame, and neighbours want to have the same ones over about `reach`
    metres. A point that comes closer to the skin than `clear` metres in a frame counts four times as much there in the next round.
    The weights of the nearest skin alone would let a neck that bends far come through the scarf."""
    import clips
    import motion as mo

    skin = onto_body.skin(side)
    _, tri, share, d = onto_body.surface(side).closest(x, n, 0.1)
    own = mo.motion(GENDER[side]).w
    first = np.einsum("pk,pkb->pb", share, own[skin.f[tri]])
    some = np.nonzero(first.max(0) > 0.02)[0]
    first = first[:, some] / first[:, some].sum(1, keepdims=True)
    move = clips.moves(side, 2)
    # ---- where each point wants to be in each frame
    ids = np.unique(skin.f[tri])
    g = skin.f[np.isin(skin.f, ids).any(1)]
    ids = np.unique(g)
    g, at = np.searchsorted(ids, g), np.searchsorted(ids, skin.f[tri])
    y = np.einsum("pb,fbij,pj->fpi", own[ids], move, np.c_[skin.v[ids], np.ones(len(ids))], optimize=True)
    up = np.stack([core.normals(q, g) for q in y])
    up = core.unit(np.einsum("pk,fpki->fpi", share, up[:, at]))
    goal = np.einsum("pk,fpki->fpi", share, y[:, at]) + up * d[:, None]
    # ---- the best weights. The shares of a point add up to 1, so `off` times the shares is the way from the goal in metres.
    off = np.einsum("fbij,pj->fpib", move[:, some], np.c_[x, np.ones(len(x))], optimize=True) - goal[..., None]
    stiff, area = cotan(x, f)
    area, b, one = np.maximum(area, 1e-12)[:, None], len(some), np.eye(len(some))
    row = np.arange(len(x))[:, None, None] * b + np.arange(b)[:, None]
    row, col = np.broadcast_to(row, (len(x), b, b)).ravel(), np.broadcast_to(row.transpose(0, 2, 1), (len(x), b, b)).ravel()
    stiff = reach**2 * sp.kron(stiff, sp.eye(b)).tocsr()
    count = np.ones(off.shape[:2])
    for _ in range(rounds):
        # A way of 1 cm counts as 1. The small part keeps the weights of the nearest skin where the clips do not tell.
        near = np.einsum("fp,fpib,fpic->pbc", count, off, off, optimize=True) / count.sum(0)[:, None, None] * 1e4 + 0.02 * one + 1e3
        low = np.zeros_like(first, bool)
        for _ in range(4):
            m = near + 1e4 * low[..., None] * one
            w = solver(sp.coo_matrix(((area[..., None] * m).ravel(), (row, col)), stiff.shape).tocsr() + stiff).solve((area * (0.02 * first + 1e3)).ravel()).reshape(-1, b)
            if not (w < -1e-4)[~low].any():
                break
            low |= w < -1e-4
        w = np.clip(w, 0, None)
        w /= w.sum(1, keepdims=True)
        high = np.einsum("fpib,pb,fpi->fp", off, w, up, optimize=True) + d
        count = np.minimum(count * np.where(high < clear, 4, 1), 256)
    say(f"  the scarf rides on the skin: in the clips {100 * (high < 0).mean():.2f} % of its points lie below the skin, and at most {100 * (high < 0).mean(1).max():.0f} % in one frame")
    out = np.zeros((len(x), own.shape[1]))
    out[:, some] = w
    return out


def make(name: str) -> dict:
    t0 = time.time()
    with np.load(BUILD / name / "parts.npz") as z:
        m = {k: z[k] for k in z.files}
    side = pt.load(name)["side"]
    v, f, part = m["v"], m["f"], m["part"]
    names = [str(x) for x in m["names"]]
    point = np.full(len(v), -1)
    point[f.ravel()] = np.repeat(part, 3)
    field = Field(side, v)
    label, total = table(side, field.names)
    c = len(field.names)
    say(f"  {c} channels, {len(total)} bodies")
    normal = core.normals(v, f)
    layers = np.zeros(len(v), bool)                 # the outer side of the cloth layers, which straps lie on
    if "cloth" in m:
        layers[np.unique(f[(m["face"] == 0) & m["cloth"].astype(bool)[part]])] = True
    # The inner side of a part looks for the skin in the same direction as the outer side.
    outward = normal.copy()
    outward[np.unique(f[m["face"] == 2])] *= -1
    move = np.zeros((c, len(v), 3), np.float32)
    # ---- the plates
    low = groups(m)
    plates = {}
    area = cotan(v, f)[1]
    for root in sorted(set(low.values())):
        mine = np.isin(point, [k for k, r in low.items() if r == root])
        own = np.nonzero(point == root)[0]
        some = own[:: max(1, len(own) // 900)]
        x = v[own]
        # A part that crosses the middle of the body keeps the body's axes, so that it stays the same on both sides.
        if abs(x[:, 0].mean()) < 1e-3:
            axes = np.eye(3)
        else:
            axes = np.linalg.svd(x - x.mean(0), full_matrices=False)[2].T
            axes *= np.sign(np.linalg.det(axes))
        middle = x.mean(0)
        d = field.moves(m["source"][some])
        n = normal[some]
        got = stiff_fit(v[some], d, n, np.maximum(area[some], 1e-9), axes, middle, total)
        g = grown(got[1], got[2], axes, total)
        # A plate that also turns far, such as a buckle on the hip of a heavy body, comes down to the limit slowly.
        for _ in range(60):
            most = np.abs(g).max(0)
            if (most <= GROWTH).all():
                break
            fixed = got[2] * np.minimum(1, GROWTH / np.maximum(most, 1e-9)) * np.where(most > GROWTH, 0.995, 1)
            got = stiff_fit(v[some], d, n, np.maximum(area[some], 1e-9), axes, middle, total, fixed)
            g = grown(got[1], got[2], axes, total)
        r = v[mine] - middle
        move[:, mine] = got[0][:, None] + np.cross(got[1][:, None], r[None]) + np.einsum("pk,ck,ik->cpi", r @ axes, got[2], axes)
        plates[root] = (got, axes, middle, float(np.abs(g).max()))
    say("  growth of the plates: " + ", ".join(f"{names[k]} {100 * p[3]:.0f} %" for k, p in sorted(plates.items(), key=lambda q: -q[1][3])[:8]))
    # ---- the soft parts
    import clips
    import motion as mo

    bones = list(mo.motion(GENDER[side]).names)          # a list of its own, because the helper joints are added to it
    weight = np.zeros((len(v), len(bones)), np.float32)
    mix, other, chosen = {}, mirrored(bones), {}          # `chosen` holds the main bone of each plate
    joint = {root: d for root in plates if (d := joint_of(name, names[root])) is not None}      # how far the middle of its helper joint lies below a plate

    def below(root):
        own = np.nonzero(point == root)[0]
        own = own[:: max(1, len(own) // 300)]
        return v[own], body_weights(side, v[own], normal[own])[0], bones.index(str(m["bone"][root]))

    def outside(root):
        own = np.unique(f[(part == root) & (m["face"] == 0)])
        own = own[:: max(1, len(own) // 250)]
        return v[own], normal[own]

    # A belt and all that sits on it are one stiff ring with one mix of bones. Otherwise the belt sinks between its stiff buckles when the body bends.
    ring, one_ring = [k for k in range(len(names)) if pt_field(name, names[k], "ring")], None
    if ring:
        own = np.nonzero(np.isin(point, ring))[0]
        own = own[:: max(1, len(own) // 900)]
        one_ring, small = hang(side, bones, [(v[own], body_weights(side, v[own], outward[own])[0], bones.index("pelvis_g"))])
        say("  the belt hangs on " + ", ".join(f"{bones[b]} {100 * one_ring[b]:.0f} %" for b in np.argsort(-one_ring) if one_ring[b] > 0) + f", and keeps {100 * small:.0f} % of its size")
        mix.update({root: one_ring for root in plates if under_part(m, names, root) in ring})
    for root in plates:
        if root in mix:
            continue
        twin = next((r for r in plates if names[root].endswith("_l") and names[r] == names[root][:-2] + "_r"), None)
        pair = [below(r) for r in (root, twin) if r is not None]
        if twin is not None and pair[1][2] != other[pair[0][2]]:
            raise SystemExit(f"{names[root]} and {names[twin]} hang on bones that are no pair")
        # The soft part below a buckle follows it, so for a plate on a soft part the space between the plate and the body says nothing.
        base = under_part(m, names, root)
        turned, sits = root in joint, base >= 0 and base not in low
        good = best_bone(side, bones, pair, [] if turned or sits else [outside(r) for r in (root, twin) if r is not None])
        pair = [(x, w, k) for (x, w, _), k in zip(pair, (good, other[good]))]
        chosen.update({r: k for r, (_, _, k) in zip((root, twin), pair) if r is not None})
        mix[root], small = hang(side, bones, pair, 0.0 if turned else SQUEEZE)
        more = asked(name, names[root], bones, other)
        if more.any():
            more = carried(side, bones, *outside(root), pair[0][1].mean(0), mix[root], more, joint.get(root))
            mix[root] = (1 - more.sum()) * mix[root] + more
            small = float(np.linalg.svd(np.einsum("fbij,b->fij", clips.moves(side, 3)[:, :, :, :3], mix[root]), compute_uv=False)[:, 2].min())
            if small < SQUEEZE and not turned:
                raise SystemExit(f"{names[root]} would keep only {100 * small:.0f} % of its size with the bones that the outfit file asks for")
        if sits and not turned and not more.any() and not (m["bone"][base] and pt_field(name, names[base], "bone")):
            # The soft part below follows the plate only where the skin hangs on the same bones, see `AGREE`. A slide on a strap over the hip had
            # to choose between the pelvis and the thigh, and the strap went between the two. The slide stood off it by 44 mm.
            free = hang(side, bones, pair, 0.0)[0]
            now, then = (np.mean([agreement(w, s if i == 0 else s[other]) for i, (_, w, _) in enumerate(pair)]) for s in (mix[root], free))
            if now < JOINED < then and jump(side, bones, joints.name(names[root], shares_of(bones, free), pair[0][0].mean(0)))[0] <= STEADY:
                mix[root], turned = free, True
                joint.update({r: 0 for r in (root, twin) if r is not None})
        if twin is not None:
            mix[twin] = mix[root][other]
        if turned:
            say(f"  {names[root]} has a helper joint between " + ", ".join(f"{bones[b]} {100 * mix[root][b]:.0f} %" for b in np.argsort(-mix[root]) if mix[root][b] > 0))
        elif mix[root].max() < 0.999:
            say(f"  {names[root]} hangs on " + ", ".join(f"{bones[b]} {100 * mix[root][b]:.0f} %" for b in np.argsort(-mix[root]) if mix[root][b] > 0) + f", and keeps {100 * small:.0f} % of its size")
    # ---- the helper joints. Each one is a bone more, and its plate hangs on it alone. `real` keeps the mix of ordinary bones.
    real, have, moves = mix, list(bones), clips.moves
    turned = [root for root in plates if root in joint and (mix[root] > 0).sum() > 1]
    wide = lambda w: w  # noqa: E731
    if turned:
        real = {root: np.r_[one, np.zeros(len(turned))] for root, one in mix.items()}
        mix = dict(real)
        for i, root in enumerate(turned):
            own = np.nonzero((point == root) & (m["deep"] >= 0))[0] if "deep" in m else np.nonzero(point == root)[0]
            centre = v[own].mean(0) - core.unit(normal[own].mean(0)) * joint[root] / 1000
            bones.append(joints.name(names[root], shares_of(bones, real[root]), centre))
            steady(side, have, bones[-1], names[root])
            mix[root] = np.eye(len(real[root]))[len(have) + i]
        partner = [next((len(have) + k for k, r in enumerate(turned) if names[r] == names[root][:-2] + {"_l": "_r", "_r": "_l"}.get(names[root][-2:], "")), len(have) + i) for i, root in enumerate(turned)]
        other = np.r_[other, partner].astype(int)
        one_ring = None if one_ring is None else np.r_[one_ring, np.zeros(len(turned))]
        weight = np.zeros((len(v), len(bones)), np.float32)
        wide = lambda w: np.pad(w, ((0, 0), (0, len(bones) - w.shape[1])))  # noqa: E731
        moves = lambda side, step=1: joints.place(clips.moves(side, step), have, bones)  # noqa: E731
    for k in low:
        weight[point == k] = mix[low[k]]
    by = np.array([low.get(int(b), -1) for b in range(len(names))] + [-1])[m["by"]]
    # `"open": "tied"` keeps the suit whole below a plate and still ties the cloth to it.
    whole = [root for root in plates if any(p.get("open", False) not in (False, "tied") for p in pt.load(name)["parts"] if names[root] in (p["name"], p["name"] + "_l", p["name"] + "_r"))]
    airy = []                                       # the layers that hang away from the body, such as a vest
    tied = [k for k in range(len(names)) if m["bone"][k] and pt_field(name, names[k], "bone")]
    for k in range(-1, len(names)):
        if k in low or not (point == k).any():
            continue
        on = np.nonzero(point == k)[0]
        g = np.full(len(v), -1)
        g[on] = np.arange(len(on))
        h = g[f[part == k]]
        w, sure = body_weights(side, v[on], outward[on])
        w = wide(w)
        if k >= 0 and "cloth" in m and not m["cloth"][k] and not names[k].startswith(("sole", "glove")):
            # A strap on cloth moves like the cloth below it. Otherwise the cloth would come through it at a bent joint.
            under = np.nonzero(layers & (weight.sum(1) > 0.5))[0]
            if len(under):
                far, i = core.B.cKDTree(v[under]).query(v[on], k=8, distance_upper_bound=0.05)
                near = np.where(np.isfinite(far), 1 / (np.minimum(far, 1) + 0.002) ** 2, 0)
                q = near.sum(1) > 0
                w[q] = np.einsum("pk,pkb->pb", near[q] / near[q].sum(1, keepdims=True), weight[under[np.minimum(i[q], len(under) - 1)]])
                sure = np.where(q, 1.0, sure)
        d = field.moves(m["source"][on])
        away = np.full(len(on), 1.0)                    # how far each point lies outside the edge of its plate
        to = np.full(len(on), -1)
        if k < 0:
            away, to = -m["deep_by"][on], by[on]
        elif (m["deep_by"][on] > -0.9).any():
            # A layer of clothing knows the plates above it, as the suit does.
            away, to = -m["deep_by"][on], by[on]
        elif not names[k].startswith(("sole", "glove")) and not ("cloth" in m and m["cloth"][k]):
            # A strap or a scarf holds on to the plates above and below it.
            away, to = near_plates(v[on], v, point, low)
        away = np.where(to < 0, 1.0, away)
        if "thighs" in m and np.isfinite(m["thighs"][on]).all():
            # A skirt hangs from the pelvis and follows both thighs. The nearest skin would tear it between the legs.
            w, sure = np.zeros_like(w), np.ones_like(sure)
            for q, b in enumerate(("lthigh_g", "rthigh_g")):
                w[:, bones.index(b)] = m["thighs"][on, q]
            w[:, bones.index("pelvis_g")] = 1 - m["thighs"][on].sum(1)
        bone = str(m["bone"][k]) if k >= 0 and pt_field(name, names[k], "bone") else ""
        if bone:
            w = np.zeros_like(w)
            w[:, bones.index(bone)] = 1
        # The loops of a belt name the bone of the belt. The belt itself hangs on a mix of bones, and they have to go with it.
        if k in ring or bone and under_part(m, names, k) in ring:
            w, sure = np.tile(one_ring, (len(on), 1)), np.ones_like(sure)
        hold = 500.0 * (1 - core.smoothstep(0.5 * HOLD, 2 * HOLD, away))
        free = 0.02 + 0.98 * core.smoothstep(HOLD, HOLD + 1.6 * FADE, away)
        want, one, plain = np.zeros((len(on), c, 3)), np.zeros((len(on), len(bones))), np.zeros((len(on), len(bones)))
        for root in np.unique(to[hold > 0]):
            q = (to == root) & (hold > 0)
            (t, turn, grow), axes, middle, _ = plates[root]
            r = v[on][q] - middle
            want[q] = (t[:, None] + np.cross(turn[:, None], r[None]) + np.einsum("pk,ck,ik->cpi", r @ axes, grow, axes)).transpose(1, 0, 2)
            one[q], plain[q] = mix[root], real[root]
        reach = 0.018 if k < 0 or (m["deep_by"][on] > -0.9).any() else 0.003 if names[k].startswith("glove") else 0.010
        if hold.any():
            d = Blend(v[on], h, free, hold, reach)(d.transpose(1, 0, 2).reshape(len(on), -1), want.reshape(len(on), -1)).reshape(len(on), c, 3).transpose(1, 0, 2)
        if k >= 0 and on_skin(name, names[k]):
            # A scarf lies on the neck. If the stiff plates around it held it, a neck that bends would come through it.
            w = gripped(name, m, names, v, point, on, wide(ride(side, v[on], outward[on], h)), mix, k)
        elif not bone:
            # Where the body hangs on other bones than the plate, the soft part goes with the body and slides below the plate.
            agree = core.smoothstep(*AGREE, 1 - np.abs(w - plain).sum(1) / 2)
            # The suit is whole below an `open` plate. It would fold over at the edge if the stiff plate held it.
            agree[np.isin(to, whole)] = 0
            loose = np.maximum(1 - agree, 0.02 + 0.98 * core.smoothstep(0.5 * HOLD, HOLD + JOINT, away))
            w = np.clip(Blend(v[on], h, sure * loose, hold * agree, min(reach, 0.010))(w, one), 0, None)
            w /= w.sum(1, keepdims=True)
        if k >= 0 and "cloth" not in m and not bone and not on_skin(name, names[k]) and (m["deep_by"][on] > -0.9).any():
            w = loosen(side, v[on], outward[on], h, w)
            airy.append(k)
        # A layer of a robe asks for it. "loose": [4, 60] evens out over 4 times the distance from the skin, and over 60 mm at most.
        far = next((p["loose"] for p in pt.load(name)["parts"] if k >= 0 and "cloth" in m and p["name"] == names[k] and "loose" in p), None)
        if far:
            w = loosen(side, v[on], outward[on], h, w, much=far[0], most=far[1] / 1000)
        move[:, on] = d
        weight[on] = w
    # What each bone does in the clips, and the points of the stiff plates, for the cut to four bones.
    ways, firm = moves(side, 4), np.isin(point, list(low))
    if "cloth" not in m:
        sewn = {k: under_part(m, names, k) for k in range(len(names)) if k not in low and (point == k).any()}
        sewn = {k: b for k, b in sewn.items() if b >= 0 and b not in low}
        soft = [k for k in range(-1, len(names)) if k not in low and k not in tied and (k < 0 or not on_skin(name, names[k]) and (m["deep_by"][point == k] > -0.9).any())]
        straps = {k: p["shelter"] for k, x in enumerate(names) for p in pt.load(name)["parts"] if k not in low and p.get("shelter") and p["name"] in (x, x[:-2])}
        clear = pt.load(name).get("clearance", 0) / 1000
        stay_below(side, m, point, soft, weight, low, mix, whole, straps, clear, moves=moves)
        # A pad that lies below a plate has to stay there too. A pad that is sewn on another part goes with that part.
        kind = {p["name"]: p.get("kind") for p in pt.load(name)["parts"]}
        pads = [k for k in range(len(names)) if k not in low and k not in sewn and k not in soft and k not in tied and (point == k).any() and (kind.get(names[k]) or kind.get(names[k].rsplit("_", 1)[0])) == "pad"]
        # The pad hangs further down than the suit, so it may go along up to 3.5 cm, like the cloth below a plate that is mounted on it.
        if pads and mix:
            stay_below(side, m, point, pads, weight, low, mix, whole, straps, clear, most=0.035, moves=moves)
        # So does a boot that goes up below a greave. Its upper end came out at the back of the greave when the foot points down.
        boots = [k for k in range(len(names)) if names[k].rsplit("_", 1)[0] == "boot" and k not in low and k not in sewn and k not in soft and k not in tied and (point == k).any()]
        if boots and mix:
            stay_below(side, m, point, boots, weight, low, mix, whole, straps, clear, moves=moves)
        # ---- layers that lie on each other
        lie_together(m, names, point, sorted(k for k in low if (point == k).any()), move, root=low)
        lie_together(m, names, point, [k for k in range(-1, len(names)) if k not in low and k not in sewn and (point == k).any()], move, weight, loose=airy, tied=tied)
        # ---- cloth that a strap holds, such as trousers that are strapped below the knee
        for p in pt.load(name)["parts"]:
            for k in [k for k, x in enumerate(names) if p.get("held") and p["name"] in (x, x[:-2]) and (point == k).any()]:
                strapped(names, v, point, weight, k, *p["held"])
        # ---- soft things that are sewn on other soft parts, such as pockets. They come last, because what they are sewn on moves with the parts above it.
        # The parts below them get their four bones first, so that the sewn things go with what the game shows.
        under = np.nonzero(~firm & ~np.isin(point, list(sewn)))[0]
        weight[under] = four_bones(v[under], weight[under], ways)
        for k, base in sewn.items():
            on, below_ = np.nonzero(point == k)[0], np.nonzero((point == base) & (m["deep"] >= 0))[0]
            d, i = core.B.cKDTree(m["source"][below_]).query(m["source"][on], k=4)
            w = 1 / (d + 5e-4) ** 2
            w /= w.sum(1, keepdims=True)
            move[:, on] = np.einsum("pk,cpki->cpi", w, move[:, below_[i]])
            weight[on] = np.einsum("pk,pkb->pb", w, weight[below_[i]])
        # An outfit asks for it with "one_waist": 20. That many millimetres even out the weights.
        if pt.load(name).get("one_waist"):
            weight[:] = one_waist(side, v, outward, weight, ~firm, pt.load(name)["one_waist"] / 1000)

        # ---- stiff things on these sewn parts, such as a buckle on a strap. The strap goes with the cloth now, so the buckle takes the bones of the strap
        # below it, as far as it keeps its size with them. A buckle with a helper joint of its own keeps it, because the strap already follows this joint.
        turns = moves(side, 3)[:, :, :, :3]

        def seat(root):
            on, below_ = np.nonzero(point == root)[0], np.nonzero((point == under_part(m, names, root)) & (m["deep"] >= 0))[0]
            d, i = core.B.cKDTree(v[below_]).query(v[on], k=4)
            w = 1 / (d + 5e-4) ** 2
            w = np.einsum("pk,pkb->b", w / w.sum(1, keepdims=True), weight[below_[i]])
            return np.where(w < 0.01 * w.sum(), 0, w)

        seated = [root for root in plates if under_part(m, names, root) in sewn and root not in turned]
        for root in seated:
            pair = [r for r in seated if names[r][:-2] == names[root][:-2] and names[root][-2:] in ("_l", "_r") and names[r][-2:] in ("_l", "_r")] or [root]
            want = sum(seat(r) if r == root else seat(r)[other] for r in pair)
            alone = np.eye(len(bones))[chosen.get(root, bones.index(str(m["bone"][root])))]
            go = lambda s: s * want / want.sum() + (1 - s) * alone  # noqa: B023, E731
            small = lambda s: np.linalg.svd(np.einsum("fbij,b->fij", turns, go(s)), compute_uv=False)[:, 2].min()  # noqa: B023, E731
            mix[root] = go(next(s for s in np.arange(1, -0.01, -0.05) if s <= 0.001 or small(s) >= SQUEEZE))
        for k in low:
            if low[k] in seated:
                weight[point == k] = mix[low[k]]
    if "cloth" in m:
        cinch(m, names, v, f, point, weight, move, ring)
        wide = pt.load(name).get("layers", {}).get("tunic", {}).get("bend_wide")
        if wide and ring:
            for k in [k for k in range(len(names)) if names[k].rsplit("_", 1)[0] in ("tunic", "lapel")]:
                bend_wide(v, point, weight, k, ring, wide / 1000)
        # The hidden ends of a robe's layers lie in the boots and below the tunic. The skirt moves on its own, so it takes no part.
        kinds = "shirt", "trousers", "tunic", "boot"
        ends = [k for k in np.nonzero(m["cloth"])[0].tolist() if names[k].rsplit("_", 1)[0] in kinds and (point == k).any()]
        lie_together(m, names, point, ends, move, weight, tied=tied)
        if "costume" in pt.load(name):
            # Here the pieces lie on the skin, and a stiff thing that names no part below it lies on soft ones, such as the frame of the stones on the toes and the
            # ring between the cups of `l_f`. What is hidden below it goes with it. The boot came out at the end of the frame in every step.
            was = move.copy(), weight.copy()
            cords = [k for k, x in enumerate(names) for p in pt.load(name)["parts"] if p.get("form") == "cord" and p["name"] in (x, x[:-2])]
            wide = [k for k in range(len(names)) if k not in low and k not in cords and not names[k].startswith(("sole", "skirt")) and (point == k).any()]
            for root in [r for r in mix if under_part(m, names, r) < 0]:
                tree = core.B.cKDTree(v[np.isin(point, [k for k in low if low[k] == root])])
                for k in wide:
                    if (tree.query(v[point == k], distance_upper_bound=0.01)[0] < 0.01).sum() > 20:
                        lie_together(m, names, point, [*(q for q in low if low[q] == root and (point == q).any()), k], move, weight, root=low)
            # The stiff things stay stiff. A cord goes along with what it lies on. By itself, the strip on the boot folded over at the edge of the frame.
            move[:, firm], weight[firm] = was[0][:, firm], was[1][firm]
            on, below_ = np.nonzero(np.isin(point, cords))[0], np.nonzero(np.isin(point, wide))[0]
            d, i = core.B.cKDTree(v[below_]).query(v[on], k=4)
            c = 1 / (d + 5e-4) ** 2
            c *= (1 - core.smoothstep(0.005, 0.01, d[:, :1])) / c.sum(1, keepdims=True)
            move[:, on] += np.einsum("pk,cpki->cpi", c, (move - was[0])[:, below_[i]])
            weight[on] = np.clip(weight[on] + np.einsum("pk,pkb->pb", c, (weight - was[1])[below_[i]]), 0, None)
            weight[on] /= weight[on].sum(1, keepdims=True)
        elif wound := [k for k in range(len(names)) if k not in low and not m["cloth"][k] and not names[k].startswith(("glove", "sole")) and on_suit(m, point, k)]:
            # Robe J shows the suit between the straps around its arms. The suit came out over the first one at the armpit when an arm goes up.
            lie_together(m, names, point, [-1, *wound], move, weight, tied=tied)
    from weights import strongest

    # A stiff plate has the same bones in all of its points, so it stays stiff with a simple cut.
    weight[~firm] = four_bones(v[~firm], weight[~firm], ways)
    weight[firm] = strongest(weight[firm])
    if "pair" in m:
        # The inner side of a cloth goes with its outer side. The two are only 2 to 3 mm apart. With weights of its own the inner side came out
        # through the outer one when the body turns far.
        import budget

        twin = budget.Pairs(m).twin
        up = np.nonzero((twin >= 0) & (twin != np.arange(len(v))))[0]
        move[:, twin[up]], weight[twin[up]] = move[:, up], weight[up]
    used = np.nonzero(weight.sum(0))[0]
    out = {"channels": np.array(field.names), "move": move, "bones": np.array(bones)[used], "weight": weight[:, used].astype(np.float32), "plate": np.array([low.get(k, -1) for k in range(len(names))]),
           "growth": np.array([plates[low[k]][3] if k in low else 0 for k in range(len(names))])}
    save(BUILD / name / "bind.npz", **out)
    say(f"{name}: bound in {time.time() - t0:.0f} s")
    return out


def stay_below(side: str, m: dict, point, soft: list, weight, low: dict, mix: dict, whole: list, straps: dict | tuple = (), clear: float = 0.0, reach: float = 0.045, room: float = 0.0015, most: float = 0.015, deeper: float = 7.0, moves=None) -> None:
    """Keeps the soft parts below the plates in the clips.

    A belly bulges when the body bends, and the suit on it would come out through the lower end of a stomach plate. So in every third
    frame each point near a plate is looked up on that plate. A point that comes closer to the outside than `room` metres, or that lies
    above it, gets a share of the plate's own movement. It is the smallest of six shares with which the point stays below in all
    frames. From 1.5 cm to `reach` metres away from the plate the share runs out, so an arm can still lie in front of a chest plate.
    A point follows only the plate that is nearest to it. The suit between a stomach plate and a belt would otherwise go with one
    of them and slip out from under the other one.

    The point gets no more than it needs, so a higher plate alone does not help. In the worst frame the point is still `room` metres below
    the outside, and the long triangles of the light meshes come through there. With `clear` it stays that many metres below, or 70 % of the
    distance that it has on the base body where this is less.
    """
    import clips

    v, f, move = m["v"], m["f"], (moves or clips.moves)(side, 3)
    on = np.nonzero(np.isin(point, soft))[0]
    g = np.full(len(v), -1)
    g[on] = np.arange(len(on))
    h = g[f[np.isin(m["part"], soft)]]
    # One point in each cell of 6 mm is looked up. The other points take their share from there.
    some = on[np.unique(np.floor(v[on] / 0.006).astype(int), axis=0, return_index=True)[1]]
    tree, x = core.B.cKDTree(v[some]), v[some]
    far, near = tree.query(v[on], k=3)
    near_share = 1 / (far + 1e-4) ** 2
    near_share /= near_share.sum(1, keepdims=True)
    long = float(np.median(np.linalg.norm(v[on][h[:, 0]] - v[on][h[:, 1]], axis=1)))
    solve = solver(sp.eye(len(on)) + (0.02 / long) ** 2 / 6 * core.edge_laplacian(v[on], h)).solve
    got, total, said = np.zeros((len(on), weight.shape[1]), np.float32), np.zeros(len(on)), []
    outside = {root: f[np.isin(m["part"], [k for k, r in low.items() if r == root]) & (m["face"] == 0)] for root in mix}
    away = {root: np.minimum(core.B.cKDTree(v[np.unique(t)]).query(x, distance_upper_bound=2 * reach)[0], 2 * reach) for root, t in outside.items() if len(t)}
    # A buckle on such a strap has no hold on the cloth below the strap.
    away = {root: d for root, d in away.items() if under_part(m, [str(n) for n in m["names"]], root) not in straps}
    # The suit can only be seen beside the plates. `inside` tells for each place below a plate how far it is to the nearest place that no
    # plate covers. A strap with `"shelter": true` covers the cloth below it as well. A stomach plate often ends just above the belt, and
    # without the belt a strip of the suit would stay free there and come out through the lower end of the plate.
    # With `"shelter": "outward"` the strap also covers a place when the way straight outward from there meets the strap. A strap and a plate
    # that stand 3 cm off the suit do not face the same way, so a strip between them lies straight below neither of them. Such a strap is
    # no open place itself.
    hidden, wide = np.zeros(len(x), bool), [k for k in straps if straps[k] == "outward"]
    out = core.normals(v, f)[some] if wide else None
    for root, d in away.items():
        i = np.nonzero(d < reach)[0]
        if len(i) and root not in whole:
            used, new = np.unique(outside[root], return_inverse=True)
            plate = core.B.Surface(v[used], new.reshape(-1, 3), 8)
            q, tri, _, _ = plate.closest(x[i])
            up = ((x[i] - q) * plate.fn[tri]).sum(1)
            hidden[i] |= (up < 0) & (((x[i] - q) ** 2).sum(1) - up**2 < 0.003**2)
    for k in straps:
        t = f[(m["part"] == k) & (m["face"] == 0)]
        i = np.nonzero((point[some] != k) & (np.abs(x - v[t].mean((0, 1))) < np.ptp(v[t], (0, 1)) / 2 + 0.1).all(1))[0] if len(t) else []
        if len(i):
            used, new = np.unique(t, return_inverse=True)
            strap = core.B.Surface(v[used], new.reshape(-1, 3), 8)
            q, tri, _, _ = strap.closest(x[i])
            up = ((x[i] - q) * strap.fn[tri]).sum(1)
            hidden[i] |= (up < 0) & (up > -0.04) & (((x[i] - q) ** 2).sum(1) - up**2 < 0.003**2)
            if k in wide:
                way = x[i][:, None] + np.arange(0.002, 0.041, 0.004)[:, None] * out[i][:, None]
                hidden[i] |= (np.linalg.norm(way - strap.closest(way.reshape(-1, 3))[0].reshape(way.shape), axis=2) < 0.003).any(1)
    own = np.isin(point[some], wide)
    inside = np.where(own, 0, core.B.cKDTree(x[~hidden & ~own]).query(x)[0]) if hidden.any() else np.zeros(len(x))
    for root, one in mix.items():
        # The rule holds for an `open` plate too. The suit below it stays whole and goes with the body, but it may not come out through the plate.
        if root not in away:
            continue
        d = away[root]
        # Parts that lie on the suit are about 1 cm thick, so a point below a plate is that far from its outside.
        others = [np.maximum(a - 0.01, 0) for r, a in away.items() if np.abs(mix[r] - one).sum() > 0.1]
        mine = np.maximum(d - 0.01, 0) + 0.001
        mine = 1 - core.smoothstep(0.3, 0.5, mine / (mine + np.min(others, 0) + 0.001)) if others else np.ones(len(d))
        i = np.nonzero((d < reach) & (mine > 0))[0]
        if not len(i):
            continue
        used, new = np.unique(outside[root], return_inverse=True)
        plate = core.B.Surface(v[used], new.reshape(-1, 3), 8)

        def comes_out(y, room=room):
            """Which places lie on or above the outside of the plate, seen straight from above."""
            q, tri, _, _ = plate.closest(y)
            up = ((y - q) * plate.fn[tri]).sum(1)
            return (up > -room) & (((y - q) ** 2).sum(1) - up**2 < 0.002**2)

        i = i[~comes_out(x[i])]
        gap = np.full(len(i), room)
        if clear > room:
            q, tri, _, _ = plate.closest(x[i])
            gap = np.maximum(gap, np.minimum(clear, -0.7 * ((x[i] - q) * plate.fn[tri]).sum(1)))
        w = weight[some[i]]
        b = np.nonzero(w.max(0) > 0)[0]
        # Where the point lies in each frame, as the plate sees it.
        a = np.einsum("fbij,b->fij", move, one)
        y = np.einsum("pb,fbij,pj->fpi", w[:, b], move[:, b], np.c_[x[i], np.ones(len(i))], optimize=True)
        y = np.einsum("fij,fpj->fpi", np.linalg.inv(a[:, :, :3]), y - a[:, None, :, 3])
        share, live = np.zeros(len(i)), np.arange(len(i))
        for s in (0.0, 0.2, 0.4, 0.6, 0.8):
            z = (1 - s) * y[:, live] + s * x[i[live]]
            # A point that moves less than its distance to the outside of the plate can not come out.
            fr, p = np.nonzero(((z - x[i[live]]) ** 2).sum(2) > np.maximum(d[i[live]] - gap[live] - 0.001, 0.001) ** 2)
            live = live[np.unique(p[comes_out(z[fr, p], gap[live[p]])])] if len(p) else live[:0]
            share[live] = s + 0.2
            if not len(live):
                break
        # The rule takes back a bulge of about a centimetre. A sleeve at the armpit goes much further away from the chest plate when the arm
        # reaches far, and it would tear if the plate held it. So no point is moved by more than `most` metres in any frame.
        # A plate that is mounted on a layer of clothing, such as a back plate on a vest, takes the cloth along up to 3.5 cm.
        base = under_part(m, [str(n) for n in m["names"]], root)
        # Far below a plate nobody sees how much the cloth stretches, so there it may go along much further. A stomach plate hangs on the
        # upper spine, and the suit behind it on the pelvis. They move up to 25 cm apart when the body kneels.
        cap = (0.035 if base >= 0 and base not in low else most) + deeper * np.maximum(inside[i] - 0.01, 0)
        share = np.minimum(share, cap / np.maximum(np.sqrt(((y - x[i]) ** 2).sum(2).max(0)), cap))
        share *= (1 - core.smoothstep(0.015, reach, d[i])) * mine[i]
        if share.max() < 0.05:
            continue
        said.append((int((share > 0.05).sum()), root))
        want = np.zeros(len(some))
        want[i] = share
        want = (want[near] * near_share).sum(1)
        # Smoothing lowers the peaks, so they are made higher until the smooth shares reach them again.
        up = want.copy()
        for _ in range(8):
            smooth = np.clip(solve(up), 0, 1)
            up += np.maximum(want - smooth, 0)
        got += smooth[:, None] * one
        total += smooth
    much = np.maximum(total, 1)[:, None]
    weight[on] = (1 - np.minimum(total, 1))[:, None] * weight[on] + got / much
    names = [str(n) for n in m["names"]]
    say("  the cloth was tied closer to these plates, so that it stays below them: " + (", ".join(names[r] for _, r in sorted(said, reverse=True)[:12]) or "none"))


def loosen(side: str, v, n, f, weight, much: float = 2.0, free: float = 0.006, most: float = 0.025) -> np.ndarray:
    """Weights of a loose layer, such as a vest, that change over a longer way.

    Cloth that hangs away from the body bends in wider curves than the body. With the weights of the skin below it, a vest folds over
    itself at the waist when the upper body turns far, and the suit comes out of the fold. So the weights are evened out over a length of
    `much` times the distance from the skin, less `free` metres. An edge that lies on the skin keeps its weights.
    """
    far = np.abs(onto_body.surface(side).closest(v, n, 0.1)[3])
    length = np.minimum(much * np.maximum(far - free, 0), most)
    k, area = cotan(v, f)
    k = k.tocoo()
    q = k.row != k.col
    row, col = k.row[q], k.col[q]
    k = sp.coo_matrix((k.data[q] * (length[row] ** 2 + length[col] ** 2) / 2, (row, col)), k.shape).tocsr()
    k -= sp.diags(np.asarray(k.sum(1)).ravel())
    area = np.maximum(area, 1e-12)
    w = np.clip(solver(sp.diags(area) + k).solve(area[:, None] * weight), 0, None)
    return w / w.sum(1, keepdims=True)


def one_waist(side: str, v, n, weight, soft, much: float, cell: float = 0.005) -> np.ndarray:
    """The weights with one common bend for all soft layers at the waist. `soft` tells which points belong to soft layers.

    The skin goes over from the pelvis to the chest within about 5 cm. In a high kick to the side, the clothes on it are pushed together there
    until they fold over, and each layer folds in its own way. The vest of the armor K then came out of the knitted band around it. So the
    weights of all soft layers are evened out together, over `much` metres, and all layers of a place get the same weights. Above and below
    the waist they run out into the weights that they had.

    Only an outfit that asks for it gets this, because it does not help everywhere. In the same kick the armors `g_m` and `bm_m` went from
    0.084 % and 0.090 % to 0.139 % and 0.188 %."""
    import motion as mo

    names = list(mo.motion(GENDER[side]).names)
    on = np.nonzero(soft)[0]
    w = body_weights(side, v[on], n[on])[0]
    low, high = w[:, names.index("pelvis_g")], w[:, [names.index("torso_g"), names.index("torsoupr_g")]].sum(1)
    trunk = low + high > 0.7
    on, share = on[trunk], core.smoothstep(0, 0.1, np.minimum(low, high)[trunk])
    if not (share > 0).any():
        return weight
    # The layers have many more points than this needs. So the mean of each small cube stands for its points.
    reach = 2.5 * much
    box = v[on][share > 0]
    near = on[((v[on] > box.min(0) - reach) & (v[on] < box.max(0) + reach)).all(1)]
    _, at, count = np.unique(np.floor(v[near] / cell).astype(int), axis=0, return_inverse=True, return_counts=True)
    gather = sp.csr_matrix((1 / count[at.reshape(-1)], (at.reshape(-1), np.arange(len(near)))), (len(count), len(near)))
    mid, mean = gather @ v[near], gather @ weight[near]
    tree = core.B.cKDTree(mid)
    pair = tree.sparse_distance_matrix(tree, reach, output_type="coo_matrix")
    a = sp.csr_matrix((np.exp(-((pair.data / much) ** 2)), (pair.row, pair.col)), pair.shape)
    even = (a @ mean) / np.asarray(a.sum(1))
    on, share = on[share > 0], share[share > 0][:, None]
    d, i = tree.query(v[on], k=8)
    a = np.exp(-((d / cell) ** 2)) + 1e-9
    out = weight.copy()
    out[on] = (1 - share) * weight[on] + share * np.einsum("pk,pkb->pb", a / a.sum(1, keepdims=True), even[i])
    return out


def lie_together(m: dict, names: list, point, parts: list, move, weight=None, root: dict | None = None, fade: float = 0.02, room: float = 0.025, loose=(), wide: float = 0.045, tied=()) -> None:
    """Lets the hidden edge of a part move like the part that lies on it.

    Two layers that move on their own cut through each other at a bent joint or on another body. So a point that lies up to `room` metres
    below the outside of another part takes the movement of the place above it. From there on this share runs out over `fade` metres,
    so nearly all that can be seen keeps its movement. The `loose` parts hang further away, so a point counts up to `wide` metres below them
    when its own surface looks the same way. A point that far below could also belong to the other side of an arm.

    `parts` are the parts that take part in it. Stiff plates come without `weight`, because they only take the shape of the body from each
    other, and each of them stays stiff in the clips. The `tied` parts, such as a strap below the knee, hang on one bone and only take the shape too. Parts with the same number in `root` are one piece and never follow each other.
    """
    v, f, part, count = m["v"], m["f"], m["part"], len(names) + 1
    height, tri_of, share_of, above = np.full(len(v), np.inf), np.zeros((len(v), 3), int), np.zeros((len(v), 3)), np.zeros(len(v), bool)
    pairs, found, root, way = np.zeros((count, count), int), {}, root or {}, core.normals(v, f)
    votes = np.zeros((count, count), int)
    outer = np.zeros(len(v), bool)                  # A pad has an inner side in the suit, which says nothing about what lies on top.
    outer[np.unique(f[m["face"] == 0])] = True
    for j in parts:
        t = f[(part == j) & (m["face"] == 0)]
        if not len(t):
            continue
        x = v[np.unique(t)]
        others = [k for k in parts if k != j and (k not in root or root[k] != root.get(j))]
        near = np.nonzero(np.isin(point, others) & (v > x.min(0) - wide).all(1) & (v < x.max(0) + wide).all(1))[0]
        if not len(near):
            continue
        used, new = np.unique(t, return_inverse=True)
        top = core.B.Surface(v[used], new.reshape(-1, 3), 8)
        q, tri, share, _ = top.closest(v[near])
        up = ((q - v[near]) * top.fn[tri]).sum(1)
        same = (top.fn[tri] * way[near]).sum(1) > 0.5
        beside = ((q - v[near]) ** 2).sum(1) - up**2 < 0.002**2
        ok = (up > 0) & (up < (np.where(same, wide, room) if j in loose else room)) & beside
        found[j] = near[ok], up[ok], t[tri[ok]], share[ok]
        most = lambda q: np.bincount(point[near[q]][outer[near[q]]] + 1, minlength=count)  # noqa: E731
        pairs[:, j + 1] = most(ok)
        votes[:, j + 1] = pairs[:, j + 1] - most(beside & (up < 0) & (up > -room))
    # A part lies below another one when more places of both say so than the opposite. The edge of a pad dips into the suit, so the few
    # points of the pad that lie below the suit do not count against all the others.
    over = {k: {j for j in found if pairs[k + 1, j + 1] > 20 and votes[k + 1, j + 1] > votes[j + 1, k + 1]} for k in parts}
    for j, (i, up, t, share) in found.items():
        q = np.array([j in over[k] for k in point[i]], bool) & (up < height[i])
        height[i[q]], tri_of[i[q]], share_of[i[q]], above[i[q]] = up[q], t[q], share[q], True
    # The outer parts come first, so that a part between two others already moves like the outermost one.
    left, told = list(parts), []
    while left:
        k = min(left, key=lambda k: len(over[k] & set(left)))
        left.remove(k)
        on = np.nonzero(point == k)[0]
        u = on[above[on]]
        if len(u) < 20:
            continue
        d, i = core.B.cKDTree(v[u]).query(v[on], k=4)
        c = 1 / (d + 1e-4) ** 2
        c /= c.sum(1, keepdims=True)
        s = 1 - core.smoothstep(0, fade, d[:, 0])
        q = s > 0
        on, s, c, i = on[q], s[q], c[q], i[q]
        take = lambda x: np.einsum("pk,pk...->p...", c, np.einsum("pk,pk...->p...", share_of[u], x[tri_of[u]])[i])  # noqa: E731
        if weight is not None and k not in tied:
            weight[on] = (1 - s)[:, None] * weight[on] + s[:, None] * take(weight)
        for a in move:
            a[on] = (1 - s)[:, None] * a[on] + s[:, None] * take(a)
        told.append(f"{names[k] if k >= 0 else 'suit'} below {', '.join(names[j] if j >= 0 else 'suit' for j in sorted(over[k], key=lambda j: -pairs[k + 1, j + 1])[:3])}")
    say("  the hidden edges follow the part above them: " + ("; ".join(told) or "none"))


def cinch(m: dict, names: list, v, f, point, weight, move, ring=(), near: float = 0.014, far: float = 0.035) -> None:
    """A belt or a strap holds the cloth below it. So the cloth moves like the strap there, and from `far` metres on by itself.
    This also counts for the sliders. A belt grows less than a heavy body, and the top of a skirt would otherwise come out through it.
    An undershirt lies on the body, and no strap holds it.

    A coat hangs over the belt, up to 4 cm away from it. In a high kick to the side the belt then came through the side of the coat. So a layer
    above a stiff ring goes with the ring as far out as it lies (`over_ring`), and is by itself 2 cm farther."""
    strap = np.nonzero([not c and not n.startswith(("sole", "glove")) for c, n in zip(m["cloth"], names)])[0]
    ids = np.nonzero(np.isin(point, strap))[0]
    tree, was = core.B.cKDTree(v[ids]), weight[ids].copy()
    for k in np.nonzero(m["cloth"])[0]:
        if names[k] == "shirt":
            continue
        on = np.nonzero(point == k)[0]
        high = over_ring(m, v, f, point, k, ring)
        d, i = tree.query(v[on], k=6, distance_upper_bound=max(far, high + 0.02))
        q = np.isfinite(d[:, 0])
        if not q.any():
            continue
        w, plate = weight[on], weight[on].copy()
        c = np.where(np.isfinite(d[q]), 1 / (np.minimum(d[q], 1) + 0.001) ** 2, 0)
        plate[q] = np.einsum("pk,pkb->pb", c / c.sum(1, keepdims=True), was[np.minimum(i[q], len(ids) - 1)])
        # A strap on another limb, such as a wrist next to the hip, holds nothing. A stiff ring always holds the cloth.
        agree, round_ = core.smoothstep(*AGREE, 1 - np.abs(w - plate).sum(1) / 2), np.zeros(len(on), bool)
        round_[q] = np.isin(point[ids[i[q, 0]]], ring)
        agree[round_] = 1
        start, end = np.where(round_, max(near, high), near), np.where(round_, max(far, high + 0.02), far)
        one = agree * np.where(q, 1 - core.smoothstep(0, 1, (np.minimum(d[:, 0], 1) - start) / (end - start)), 0)
        g = np.full(len(v), -1)
        g[on] = np.arange(len(on))
        blend = Blend(v[on], g[f[m["part"] == k]], 0.02 + 0.98 * (1 - one), 50.0 * one**2, 0.006)
        w = np.clip(blend(w, plate), 0, None)
        weight[on] = w / w.sum(1, keepdims=True)
        own = move[:, on].transpose(1, 0, 2)
        held = own.copy()
        held[q] = np.einsum("pk,cpki->pci", c / c.sum(1, keepdims=True), move[:, ids[np.minimum(i[q], len(ids) - 1)]])
        move[:, on] = blend(own.reshape(len(on), -1), held.reshape(len(on), -1)).reshape(own.shape).transpose(1, 0, 2)


def on_suit(m: dict, point, k: int, near: float = 0.006, least: int = 50) -> bool:
    """Whether the part `k` lies right on the suit, with at least `least` points of the suit up to `near` metres below it."""
    v, f = m["v"], m["f"]
    t = f[(m["part"] == k) & (m["face"] == 0)]
    if not len(t):
        return False
    used, new = np.unique(t, return_inverse=True)
    some = np.nonzero((point == -1) & (v > v[used].min(0) - near).all(1) & (v < v[used].max(0) + near).all(1))[0]
    if len(some) < least:
        return False
    top = core.B.Surface(v[used], new.reshape(-1, 3), 8)
    q, tri, _, _ = top.closest(v[some])
    up = ((q - v[some]) * top.fn[tri]).sum(1)
    beside = ((q - v[some]) ** 2).sum(1) - up**2 < 0.002**2
    same = (top.fn[tri] * core.normals(v, f)[some]).sum(1) > 0.5
    return bool((beside & same & (up > 0) & (up < near)).sum() >= least)


def over_ring(m: dict, v, f, point, k: int, ring, most: float = 0.06) -> float:
    """How far the layer `k` lies above the stiff `ring` of a belt, in metres, or 0 when it does not lie above it. A tenth of the ring may lie deeper."""
    x = np.unique(f[np.isin(m["part"], ring) & (m["face"] == 0)])
    t = f[(m["part"] == k) & (m["face"] == 0)]
    if not len(x) or not len(t):
        return 0.0
    used, new = np.unique(t, return_inverse=True)
    q, tri, _, _ = core.B.Surface(v[used], new.reshape(-1, 3), 8).closest(v[x])
    way = core.normals(v[used], new.reshape(-1, 3))[new.reshape(-1, 3)[tri]].mean(1)
    up = ((q - v[x]) * way).sum(1)
    below = (up > 0) & (up < most) & (((q - v[x]) ** 2).sum(1) - up**2 < 0.005**2)
    return float(np.quantile(up[below], 0.9)) if below.mean() > 0.2 else 0.0


def bend_wide(v, point, weight, k: int, ring: list, far: float, near: float = 0.014) -> None:
    """Spreads the bend above a belt over `far` metres of cloth. `cinch` lets go of the cloth within two centimetres. That is right for a belt
    on the hips, but a belt in the waist sits where the body bends, and the cloth then folded over right above it in a hard ledge. The
    sliders are not changed, so the cloth still grows with the body."""
    on, ids = np.nonzero(point == k)[0], np.nonzero(np.isin(point, ring))[0]
    if len(on):
        d, i = core.B.cKDTree(v[ids]).query(v[on])
        share = (1 - core.smoothstep(near, far, d))[:, None]
        weight[on] = share * weight[ids[i]] + (1 - share) * weight[on]


def on_skin(name: str, part: str) -> bool:
    """Whether a part goes with the skin below it, such as a scarf. `snug` also lays it on the skin, and `rides` keeps its form."""
    return bool(pt_field(name, part, "snug") or pt_field(name, part, "rides"))


def gripped(name: str, m: dict, names: list, v, point, on, weight, mix: dict, k: int, near: float = 0.008):
    """The weights of a strap that rides on the skin, with the bones of the stiff things that hold it, such as a buckle with `"grips": 25`.

    The strap goes with the body, and a stiff buckle cannot bend with it. In a somersault a belt slid a centimetre away from its buckle. So the
    strap takes the bones of the buckle up to `near` metres from it, and gives them up over the millimetres that the outfit file names."""
    for p in pt.load(name)["parts"]:
        for root in [r for r in mix if p.get("grips") and names[r] in (p["name"], p["name"] + "_l", p["name"] + "_r") and under_part(m, names, r) == k]:
            much = 1 - core.smoothstep(near, near + p["grips"] / 1000, core.B.cKDTree(v[point == root]).query(v[on])[0])[:, None]
            weight = much * mix[root] + (1 - much) * weight
    return weight


def strapped(names: list, v, point, weight, k: int, strap: str, fade: float) -> None:
    """The cloth of part `k` moves with the strap from the upper edge of the strap downward, on all sides. It takes on this movement over
    `fade` millimetres above the strap. A strap that lies above the knee joint but hangs on the shin turns around the knee. Trousers that go
    with the thigh there would come out through the strap and the knee plate."""
    ring = next(j for j, x in enumerate(names) if x in (strap, strap + names[k][-2:]) and (point == j).any())
    on, at = np.nonzero(point == k)[0], np.nonzero(point == ring)[0]
    top = v[at][:, 1].max()
    much = 1 - core.smoothstep(top, top + fade / 1000, v[on][:, 1])[:, None]
    weight[on] = (1 - much) * weight[on] + much * weight[at].mean(0)


def under_part(m: dict, names: list, k: int) -> int:
    """The number of the part that part `k` is mounted or sewn on, or -1."""
    on = str(m["on"][k]) if "on" in m else ""
    return next((names.index(x) for x in (on, on.rsplit("_", 1)[0], on + "_l") if x in names), -1) if on else -1


def four_bones(v, weight, moves, most: int = 4, least: float = 0.004, calm: float = 0.002) -> np.ndarray:
    """The weights with at most four bones for each point, as the game needs them, so that each point moves as it did with all of its bones.

    `strongest` takes the share of the fifth bone away from all others. A point near the armpit hangs on up to nine bones since the bodies have
    helper bones. It then lost the chest completely while its neighbour kept it, and in a raised arm the suit folded over there.
    Here a bone goes when the others can do its work best. They get the shares with which the point stays closest to its way in the
    clips, and `calm` metres of that way count as much as a changed share does. `moves` holds what each bone does: frames x bones x 3 x 4."""
    w = np.where(weight < least, 0, weight).astype(float)
    w /= w.sum(1, keepdims=True)
    count = (w > 0).sum(1)
    for many in range(int(count.max()), most, -1):
        for on in np.array_split(np.nonzero(count == many)[0], max(1, (count == many).sum() // 4000)):
            if not len(on):
                continue
            b = np.sort(np.argsort(-w[on], axis=1)[:, :many], axis=1)
            old = np.take_along_axis(w[on], b, 1)
            # The way of the point with each bone alone, seen from its place with all of them.
            x = np.c_[v[on], np.ones(len(on))]
            way = np.stack([np.einsum("pfij,pj->pfi", moves[:, b[:, k]].transpose(1, 0, 2, 3), x) for k in range(many)], 1)
            way -= np.einsum("pk,pkfi->pfi", old, way)[:, None]
            far = np.einsum("pkfi,plfi->pkl", way, way, optimize=True) / len(moves)
            chosen, shares = b, old
            while chosen.shape[1] > most:
                n, tries = chosen.shape[1], []
                for out in range(n):
                    keep = np.delete(np.arange(n), out)
                    a = far[:, keep][:, :, keep] + calm**2 * np.eye(n - 1)
                    one, own = np.linalg.solve(a, np.ones((len(on), n - 1, 1)))[..., 0], np.linalg.solve(a, calm**2 * shares[:, keep, None])[..., 0]
                    new = (own + one * ((1 - own.sum(1)) / one.sum(1))[:, None]).clip(0)
                    new /= new.sum(1, keepdims=True)
                    tries.append((np.einsum("pk,pkl,pl->p", new, far[:, keep][:, :, keep], new), new))
                best = np.argmin([t[0] for t in tries], 0)
                keep = np.array([np.delete(np.arange(n), k) for k in range(n)])[best]
                shares = np.stack([t[1] for t in tries])[best, np.arange(len(on))]
                chosen = np.take_along_axis(chosen, keep, 1)
                far = np.take_along_axis(np.take_along_axis(far, keep[:, :, None], 1), keep[:, None, :], 2)
            full = np.zeros((len(on), w.shape[1]))
            np.put_along_axis(full, chosen, shares, 1)
            w[on] = full
    return w


def asked(name: str, part: str, bones: list, other) -> np.ndarray:
    """The shares of bones that the outfit file gives a plate, such as `"hang": {"pelvis_g": 0.3}`. It names the bones of the left side.

    `hang` fits the skin below the whole plate. It does not see that the lower end of a back plate cuts into the body when somebody rolls up.
    """
    out = np.zeros(len(bones))
    for p in pt.load(name)["parts"]:
        if part in (p["name"], p["name"] + "_l", p["name"] + "_r"):
            for bone, share in p.get("hang", {}).items():
                out[bones.index(bone)] = share
    return out[other] if part.endswith("_r") else out


def agreement(w, mix) -> float:
    """The share of the skin weights `w` that a plate with the shares in `mix` agrees with, from 0 to 1, as the middle over its points."""
    return float(1 - np.abs(w - mix).sum(1).mean() / 2)


def shares_of(bones: list, mix) -> dict:
    """The bones of a mix with their shares, the largest first."""
    return {bones[b]: mix[b] for b in np.argsort(-mix) if mix[b] > 0}


def steady(side: str, have: list, joint: str, part: str) -> None:
    """Stops the build when a helper joint jumps."""
    most, frame = jump(side, have, joint)
    if most > STEADY:
        raise SystemExit(f"The helper joint of {part} jumps by {most:.0f} degrees more than the bones around it in {frame}. Give the largest bone a larger share with `hang`.")


def jump(side: str, have: list, joint: str) -> tuple[float, str]:
    """How many degrees a helper joint turns more from one frame to the next than the bones around it, and the frame.

    The nearest pure rotation is not certain when the bones around the joint look in nearly opposite directions, such as the collar and the
    upper arm in a high kick. The plate would then turn over from one frame to the next."""
    import clips

    turn = lambda a: np.degrees(np.arccos(np.clip((np.einsum("fij,fij->f", a[1:, :, :3], a[:-1, :, :3]) - 1) / 2, -1, 1)))  # noqa: E731
    moves, frames = clips.moves(side), [f"{c} {p.split('@')[1]}" for c, p in clips.frames(side)]
    around = np.max([turn(moves[:, have.index(b)]) for b in joints.read(joint)[1]], 0)
    beyond = (turn(joints.place(moves, have, [joint])[:, 0]) - around) * [a.split()[0] == b.split()[0] for a, b in zip(frames, frames[1:])]
    return float(beyond.max()), frames[beyond.argmax() + 1]


def joint_of(name: str, part: str):
    """How many millimetres the middle of a plate's helper joint lies below the plate, or None for a plate without such a joint."""
    return next((p.get("joint") for p in pt.load(name)["parts"] if part in (p["name"], p["name"] + "_l", p["name"] + "_r")), None)


def pt_field(name: str, part: str, field: str) -> bool:
    """Whether the outfit file gives this part a field, such as `bone`, which ties a soft part to one bone."""
    for p in pt.load(name)["parts"]:
        if part in (p["name"], p["name"] + "_l", p["name"] + "_r"):
            return bool(p.get(field))
    return False


def near_plates(x, v, point, low, reach: float = 0.05):
    """The nearest plate to each point of a strap, and how far away it is. The plates that lie on the strap count too."""
    ids = np.nonzero(np.isin(point, list(low)))[0]
    d, i = core.B.cKDTree(v[ids]).query(x, distance_upper_bound=reach)
    ok = np.isfinite(d)
    to = np.full(len(x), -1)
    to[ok] = [low[int(p)] for p in point[ids[i[ok]]]]
    return np.where(ok, d, 1.0), to


def body_weights(side: str, x, n) -> tuple[np.ndarray, np.ndarray]:
    """The weights of the skin below each point, and how sure they are.

    In a fold such as the armpit the nearest skin can belong to another limb. Such points count little, and get what the
    surface around them has.
    """
    import motion as mo

    skin, mot, s = onto_body.skin(side), mo.motion(GENDER[side]), onto_body.surface(side)
    _, tri, share, d = s.closest(x, n, 0.1)
    w = np.einsum("pk,pkj->pj", share, mot.w[skin.f[tri]])
    face = (s.fn[tri] * n).sum(1)
    return w, np.clip((face - 0.3) / 0.5, 0.003, 1) * np.clip(1.6 - np.abs(d) / 0.025, 0.02, 1)


if __name__ == "__main__":
    make(sys.argv[1])
