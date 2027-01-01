"""Settles a face around the shared rig, so that no expression breaks it. `build_head.Head` and `check_emotions.py` use it.

The rig's bones and shares were solved on the average head. This module fits the lids, moves the teeth down where the upper lip hides
them, moves them back where the lips are thin, tucks the lining of the mouth behind the cheeks, and changes the bones' shares a little
where the skin of this one face turns over. Where that is not enough, the control that folds the skin gets a little weaker on this face. A
face that has none of these faults keeps the shared rig and its own shape.
"""
from __future__ import annotations

import copy
from typing import NamedTuple

import numpy as np
from scipy.optimize import minimize
from scipy.sparse import coo_matrix, diags

import check_mouth
import check_smile
import common as c
import expressions as ex
import lids_meet
import teeth_fit
import turned
from rig_fit import RIG, Rig

# How far a point goes towards its neighbours in one round of a `Smoother`.
STEP = 0.6
# How often the shares around the folds change, how often those of the lids' edges may change as well, and how often a control then
# loses a tenth of its strength.
EVEN, EDGES, WEAKER = 8, 12, 12
# A closed eye that stays open by more than this or lids that overlap by more than this (metres) are a fault, as bad as LIDS triangles.
SHUT, DEEP, LIDS = 0.00005, 0.0005, 10
# How much of its area a triangle keeps, and how dear a change of one millimetre is in one pose.
KEEP, DEAR = 0.1, 0.01
# How far behind the skin (mm) a point of the lining goes that has come out.
BEHIND = 0.5


class Settled(NamedTuple):
    rig: Rig
    rest: np.ndarray
    matrices: np.ndarray
    meet: np.ndarray  # the movements `lids_meet.NAMES`
    back: np.ndarray  # how far in metres the upper and the lower teeth moved back
    left: int  # how many triangles still turn over, counted over all emotions


def beside(ids: np.ndarray, rest: np.ndarray):
    """For each point of the skin, how much each neighbour counts. Nearer neighbours count more. `rest` is in millimetres."""
    row = np.full(len(c.gnm().template), -1)
    row[ids] = np.arange(len(ids))
    q = row[c.gnm().quads]
    q = q[(q >= 0).all(1)]
    e = np.unique(np.sort(np.concatenate([q[:, [i, (i + 1) % 4]] for i in range(4)]), 1), axis=0)
    e = np.concatenate([e, e[:, ::-1]])
    near = 1 / np.maximum(np.linalg.norm(rest[e[:, 0]] - rest[e[:, 1]], axis=1), 0.15)
    return coo_matrix((near, (e[:, 0], e[:, 1])), shape=(len(rest), len(rest))).tocsr()


class Smoother:
    """Moves the shares `w` of some points of the skin towards those of their neighbours."""

    def __init__(self, ids: np.ndarray, rest: np.ndarray) -> None:
        a = beside(ids, rest)
        self.mean, self.touches = diags(1 / np.asarray(a.sum(1)).ravel()) @ a, (a > 0).astype(float)

    def step(self, w: np.ndarray, hit: np.ndarray) -> None:
        near = hit | (self.touches @ hit > 0)
        w[near] = (1 - STEP) * w[near] + STEP * (self.mean @ w)[near]
        # A point follows four bones. All of them lose as much as the fifth one has, so that nothing jumps.
        x = np.maximum(w[near] - np.sort(w[near], 1)[:, -5][:, None], 0)
        w[near] = x / x.sum(1, keepdims=True)


def _emotions(names: list[str]) -> np.ndarray:
    return np.stack([ex.both_sides(w, names) for w in check_smile.emotions().values()])


def settle(rig: Rig, rest: np.ndarray, eyes: np.ndarray) -> Settled:
    """The face `rest` with its rig, in the head model's own space."""
    key = (*c.code("settle", "teeth_fit", "crowns", "check_mouth", "turned", "lids_meet", "expressions", "face_bones", "rig_fit"), RIG, rig.m)
    key += (*([c.LINING] if c.LINING.is_file() else []), rest, eyes, _emotions(rig.names))
    own, *found = c.kept("settle", key, lambda: _settle(rig, rest, eyes))
    if own is not None:
        rig = copy.copy(rig)
        rig.w = own
    return Settled(rig, *found)


def _settle(rig: Rig, rest: np.ndarray, eyes: np.ndarray):
    m = rig.fit(rest, eyes)
    down = teeth_fit.lowering(rig, rest, eyes, m)
    if down > 5e-5:
        rest = rest + teeth_fit.lowered(rest, down)
        m = rig.fit(rest, eyes)
    back = np.zeros(2)
    # The jaw's joint follows the teeth, so the second round repairs what the first one changed.
    for _ in range(2):
        more = np.asarray(teeth_fit.setback(rig, rest, eyes, m))
        if more.max() < 5e-5:
            break
        back += more
        rest = rest + teeth_fit.moved(rest, more)
        m = rig.fit(rest, eyes)
    rest = _tuck(rig, rest, eyes, m)
    fold = _Folds(rig, rest, eyes, m)
    fold.mend()
    return None if fold.w is rig.w else fold.w, rest, fold.m, fold.meet, back, fold.left


def _tuck(rig: Rig, rest: np.ndarray, eyes: np.ndarray, m: np.ndarray) -> np.ndarray:
    """`rest` with the lining of the mouth and the gums behind the cheeks in every emotion."""
    k, g = check_mouth.Check(), c.gnm()
    soft = k.sock | (g.group("gums") & ~g.group("teeth"))
    lining, poses = soft[k.inner], _emotions(rig.names)
    q = g.quads[np.all(soft[g.quads], axis=1)]
    e = np.concatenate([q[:, [i, (i + 1) % 4]] for i in range(4)])
    e = np.concatenate([e, e[:, ::-1]])
    near = coo_matrix((np.ones(len(e)), (e[:, 0], e[:, 1])), shape=(len(rest), len(rest))).tocsr()
    near.data[:] = 1
    count = np.maximum(np.asarray(near.sum(1)).ravel(), 1)
    fixed = ~np.isin(np.arange(len(rest)), k.inner[lining])
    for _ in range(4):
        out = np.max([k.outside(rig.pose(rest, eyes, m, w)) for w in poses], axis=0)
        out = np.where(lining & (out > 0.02), out + BEHIND, 0)
        if not out.any():
            break
        least = np.zeros(len(rest))
        least[k.inner] = out
        amount = least
        # The neighbours follow, so that the lining stays smooth.
        for _ in range(6):
            amount = np.maximum(least, near @ amount / count)
            amount[fixed] = 0
        rest = rest.copy()
        rest[:, 2] -= amount * 1e-3
    return rest


class _Folds:
    """Finds the skin of one face that turns over in an emotion, or in a blink in it, and mends it."""

    def __init__(self, rig: Rig, rest: np.ndarray, eyes: np.ndarray, plain: np.ndarray) -> None:
        self.rig, self.rest, self.eyes, self.plain = copy.copy(rig), rest, eyes, plain
        # Every emotion with open, half closed and closed eyes, as the engine shows it.
        self.poses = np.array([np.concatenate(lids_meet.closing(rig.names, w, blink)) for w in _emotions(rig.names) for blink in (0.0, 0.5, 1.0)])
        self.ids, self.bones, self.skin = rig._bones().ids, rig.skin_bones, turned.triangles()[1]
        self.w, self.plain = rig.w, None
        self.folded, self.rounds = np.zeros(len(self.skin), bool), 0
        self.edge, self.rims = lids_meet.points(), False
        self._take(rig.w, plain)

    def _take(self, w: np.ndarray, plain: np.ndarray) -> None:
        # The lids need a new fit only when something about them changed.
        same = plain is self.plain and np.array_equal(w[self.edge], self.w[self.edge])
        self.w = self.rig.w = w
        self.plain = plain
        if not same:
            self.m, self.meet = lids_meet.fit(self.rig, self.rest, self.eyes, plain)

    def _look(self, some) -> dict[int, np.ndarray]:
        """The turned triangles of the poses `some` that have any."""
        out = {}
        for i in some:
            over = turned.turned(self.rig.pose(self.rest, self.eyes, np.concatenate([self.m, self.meet], 2), self.poses[i]), self.rest)
            if over.any():
                out[i] = over
        return out

    def _faults(self, found) -> int:
        """How many triangles are turned, and LIDS more for each eye that does not close well in a pose."""
        lids = lids_meet._Lids(self.rig, self.rest, self.eyes)
        m = np.concatenate([self.m, self.meet], 2)
        bad = 0
        for i, w in enumerate(self.poses):
            gap = lids.gaps(m, w)
            bad += int(((-gap.min(1) > DEEP) | ((i % 3 == 2) & (gap.max(1) > SHUT))).sum())
        return sum(int(x.sum()) for x in found.values()) + LIDS * bad

    def mend(self) -> None:
        every = range(len(self.poses))
        found = self._look(every)
        if not found:
            self.left = 0
            return
        some, best = set(found), (self._faults(found), self.w, self.plain)
        # Each way starts from the best shares so far. The lids keep their fit while their edges keep their shares.
        for way, rims, times in ((self._even, False, EVEN), (self._even, True, EDGES), (self._weaken, True, WEAKER)):
            self.rims, self.rounds = rims, 0
            self._take(*best[1:])
            last, same = None, 0
            for _ in range(times):
                found = self._look(sorted(some)) or self._look(every)
                some |= set(found)
                if not found:
                    break
                way(found)
                found = self._look(sorted(some)) or self._look(every)
                some |= set(found)
                n = self._faults(found)
                if n < best[0]:
                    best = n, self.w, self.plain
                # Three rounds with the same folds mean that new shares lead no further.
                now = [(i, *np.where(found[i])[0]) for i in sorted(found)]
                last, same = now, same + 1 if now == last else 0
                if same == 2 and way == self._even:
                    break
            if not best[0]:
                break
        self._take(*best[1:])
        self.left = sum(int(x.sum()) for x in self._look(every).values())

    def _even(self, found) -> None:
        """New shares for the points of the folds and for those around them, as few and as small changes as it takes.

        A pose moves a point by the sum of its shares times what each bone does to it. So this looks at all the poses at once. Every
        triangle that ever folded has to keep some of its area in all of them, and no other triangle may get smaller than that.
        The points that the fit of the lids looks at keep their shares, unless `rims` is set and a fold touches them.
        """
        self.rounds += 1
        self.folded = np.any([self.folded, *found.values()], axis=0)
        near = np.isin(self.skin, np.unique(self.skin[self.folded])).any(1)
        free = np.intersect1d(np.unique(self.skin[near]), self.ids)
        if not (self.rims and np.isin(self.skin[np.any([*found.values()], axis=0)], self.edge).any()):
            free = np.setdiff1d(free, self.edge)
        around = np.isin(self.skin, free).any(1)
        tris, folded = self.skin[around], self.folded[around]
        points = np.unique(tris)
        at = np.full(len(self.rest), -1)
        at[points] = np.arange(len(points))
        t, own = at[tris], at[free]
        rest = self.rest * 1000
        x = np.concatenate([self.m, self.meet], 2) @ self.poses.T
        turn = ex.rotation(np.moveaxis(x[:, 3:], 1, 2))  # bones, poses, 3, 3
        pivot, slide = self.rig.pivots(self.rest, self.eyes)[:, None, None] * 1000, x[:, :3].transpose(0, 2, 1)[:, :, None] * 1000
        # Where every bone alone would put every point: bones, poses, points, 3.
        put = (rest[points] - pivot) @ np.swapaxes(turn, -1, -2) + pivot + slide
        v = np.einsum("pb,bjpk->jpk", self.w[points], put)
        room = turned.Room(rest[points], t)
        least = np.where(folded, KEEP, np.minimum(room.left(*room.corners(v), folded)[0], KEEP))
        e = np.concatenate([tris[:, [0, 1]], tris[:, [1, 2]], tris[:, [2, 0]]])
        links = coo_matrix((np.ones(2 * len(e)), (at[np.r_[e[:, 0], e[:, 1]]], at[np.r_[e[:, 1], e[:, 0]]])), (len(points),) * 2).tocsr()
        w = self.w[free][:, : self.bones]
        reach = w + 1e-3 * (links @ self.w[points][:, : self.bones])[own]
        hard = 10.0 * 3.0**self.rounds
        # A point follows four bones. The first pass finds the best four of six, and the second one their shares.
        for count in (6, 4):
            some = np.argsort(-reach, 1)[:, :count]
            bones = put[some.T, :, own].transpose(2, 0, 1, 3)  # poses, bones of a point, points, 3

            def cost(z):
                z = z.reshape(count, -1)
                total = (z**2).sum(0)
                share = z**2 / total
                y = v.copy()
                y[:, own] = (share[None, :, :, None] * bones).sum(1)
                three = room.corners(y)
                left, slope = room.left(*three, folded)
                lack = np.maximum(least - left, 0)
                g = np.zeros_like(y)
                for k, part in enumerate(room.pull(*three, slope * (-2 * hard * lack)[..., None])):
                    np.add.at(g, (slice(None), t[:, k]), part)
                off = y - v
                g = ((g + 2 * DEAR * off)[:, None, own] * bones).sum((0, 3))
                return hard * (lack**2).sum() + DEAR * (off**2).sum(), (2 * z / total * (g - (g * share).sum(0))).ravel()

            start = np.sqrt(np.maximum(np.take_along_axis(w, some, 1), 1e-4)).T
            z = minimize(cost, start.ravel(), jac=True, method="L-BFGS-B", options={"maxiter": 150}).x.reshape(count, -1) ** 2
            w = np.zeros_like(w)
            np.put_along_axis(w, some, (z / z.sum(0)).T, 1)
            reach = w
        out = self.w.copy()
        out[free[:, None], np.arange(self.bones)] = w
        self._take(out, self.plain)

    def _weaken(self, found) -> None:
        """The control that turns most of the skin loses a tenth of its strength on this face, on both sides alike."""
        names = self.rig.names
        groups = {}
        for i, n in enumerate(names):
            groups.setdefault(n.rsplit("_", 1)[0] if n.rsplit("_", 1)[-1] in ("l", "r", "lb", "lt", "rb", "rt") else n, []).append(i)
        m, plain = self.m, self.plain
        used = np.any([self.poses[i][: len(names)] > 0 for i in found], axis=0)
        best = None
        for ids in groups.values():
            if not used[ids].any() or names[ids[0]].startswith(("eyes_closed", "eyes_look")):
                continue
            self.m = m.copy()
            self.m[..., ids] *= 0.8
            n = sum(int(x.sum()) for x in self._look(sorted(found)).values())
            if best is None or n < best[0]:
                best = n, ids
        plain = plain.copy()
        plain[..., best[1]] *= 0.9
        self._take(self.w, plain)
