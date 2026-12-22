"""Makes a garment follow the body sliders: for every channel of the body, how each point of the garment moves.

1. The smooth warp of the body around the garment carries it along. Small muscles stay below the cloth.
2. Hard parts move as one piece.
3. Loose cloth hangs down from the widest part above it, for example from the belly, and does not go back in below it.
4. Where the skin would still come through, the channel gets a smooth lift.
5. Many sliders together can bring the skin closer than each one alone. That is tried on heavy stacks and random bodies,
   and the missing distance is shared by the channels that caused it.
6. The heavy stacks are also tried in all poses, and what is missing there is shared in the same way.
"""
from __future__ import annotations

import time

import numpy as np

import core as c
import motion as mo
import pose_fit
import warp
from contact import tensor, torch
from underwear import underwear

MOST = 0.03          # the largest lift of one step
POSED = 0.6           # the part of the room for poses in `pose_fit.py` that the sliders may use up once more
HANG = 0.35          # how fast hanging cloth goes back to the body: metres inward for each metre down


def shapes(skin, fit_bodies: int = 60, seed: int = 101) -> list:
    """The bodies that the last step is tried on: the heavy stacks and random characters."""
    from checks import STACKS, random_body

    from pictures import STACKS as MORE, ends

    have = skin.moves()
    out = [[(n, 1.0) for n in s if n in have] for s in STACKS.values()]
    more = [[(n, w) for k, v in s.items() for n, w in ends(skin.gender, k, v) if n in have] for s in MORE.values() if s]
    out += [s for s in more if set(s) not in [set(x) for x in out]]
    sliders = sorted({k.rsplit(":", 1)[0] for k in have if not k.startswith("corr:")})
    rng = np.random.default_rng(seed)
    out += [[(n, w) for n, w in random_body(sliders, rng) if n in have] for _ in range(fit_bodies)]
    return [c.with_corrections(p, have) for p in out]


class Follow:
    def __init__(self, fit, hollows=None, start=None, w=None, motion=None, log=True) -> None:
        """`w` holds the skin weights of the garment. Without them, the poses are left out."""
        self.fit, self.skin = fit, fit.skin
        self.hollows, self.start = hollows, start
        self.names = list(self.skin.moves())
        self.at = {n: i for i, n in enumerate(self.names)}
        self.body = tensor(np.stack([self.skin.moves()[n] for n in self.names]))          # channels x body points x 3
        self.base = tensor(self.skin.v)
        self.keep = np.minimum(fit.gap, 0.85 * np.maximum(fit.want, 0.3 * fit.clear))
        t = time.time()
        self.d = self.carried()
        # What is still missing on the base body cannot be given there. The sliders must not try it again, each one for itself.
        self.spare = 0.0
        self.spare = np.maximum(self.lack([])[0], 0)
        first = self.gaps_of_channels()
        self.lift_channels()
        second = self.gaps_of_channels()
        self.share_stacks(log)
        if w is not None:
            self.share_poses(w, motion, log)
            self.share_stacks(log, 1)
        self.d = self.fit.rigid.hold(self.d)
        if log:
            c.say(f"  {len(self.names)} channels: least distance to the skin {1000 * first:.1f} mm after the warp, {1000 * second:.1f} mm after the lift ({time.time() - t:.0f} s)")

    # ------------------------------------------------ the warp

    def carried(self) -> np.ndarray:
        fit = self.fit
        a = warp.anchors_near(self.skin.v, fit.x)
        m = tensor(warp.Warp(self.skin.v[a], soft=4e-3).matrix(fit.x))
        d = torch.einsum("pa,cax->cpx", m, self.body[:, torch.as_tensor(a, device=m.device)]).cpu().numpy().astype(np.float64)
        d = self.hang(fit.rigid.hold(d))
        return d if self.hollows is None else self.hollows.on_channels(d, self.start)

    def hang(self, d: np.ndarray) -> np.ndarray:
        fit = self.fit
        k = len(fit.x)
        loose = c.smoothstep(0.010, 0.030, fit.gap[:k]) * fit.settings.get("hang", 1.0)
        loose = np.where(fit.hard >= 0, 0, loose)
        if not (loose > 0.01).any():
            return d
        flat = fit.out * [1, 0, 1]
        side = np.linalg.norm(flat, axis=1)
        flat = c.unit(flat)
        out = np.einsum("cpx,px->cp", d, flat)
        far = out.copy()
        near = c.adjacency(fit.f, k)
        y = fit.x[:, 1]
        for p in np.argsort(-y):
            q = near.indices[near.indptr[p] : near.indptr[p + 1]]
            q = q[y[q] > y[p]]
            if len(q):
                same = (flat[q] @ flat[p]) > 0.5
                if same.any():
                    q = q[same]
                    far[:, p] = np.maximum(far[:, p], (far[:, q] - HANG * (y[q] - y[p]) * np.minimum(1, np.abs(far[:, q]) / 0.02)).max(1))
        more = np.maximum(far - out, 0) * loose * c.smoothstep(0.3, 0.8, side)
        more = np.maximum(fit.lift.smooth(more.T).T, 0)
        # Corrections only repair the sum of two channels, so nothing hangs from them.
        more[[n.startswith("corr:") for n in self.names]] = 0
        return d + more[..., None] * flat

    # ------------------------------------------------ clearance

    def state(self, parts):
        """The garment and the skin for a list of (channel, weight)."""
        i = [self.at[n] for n, _ in parts]
        w = np.array([x for _, x in parts])
        g = self.fit.x + np.tensordot(w, self.d[i], 1)
        b = self.base + torch.tensordot(tensor(w), self.body[i], 1)
        return g, b

    def alone(self, name: str) -> list:
        """A channel by itself. A correction only ever comes together with its two channels."""
        import bank

        return c.with_corrections([(n, 1.0) for n in bank.corr_parts(name)], self.names) if name.startswith("corr:") else [(name, 1.0)]

    def lack(self, parts):
        """The lift that each point needs on one body, and the least distance to the skin there."""
        fit = self.fit
        x, b = self.state(parts)
        gap, n, tri, share = fit.contact.measure(fit.watched(x), b, True)
        # The underwear stands further off the skin on some bodies, for example between large breasts.
        under = (share * underwear(self.skin.gender).thickness(parts)[self.skin.f[tri]]).sum(1) + 0.3 * fit.clear
        keep = np.where((self.keep > 0) & (fit.want > 0), np.maximum(self.keep, under), self.keep)
        way = np.concatenate([fit.out, fit.out[fit.f].mean(1)])
        slope = (n * way).sum(1)
        # In a narrow fold the way outward is not clear, and a push would only make it worse.
        need = np.where(slope > 0.25, np.minimum((keep - gap) / np.maximum(slope, 0.45), MOST), -1)
        need = fit.to_points(need)
        if fit.below:
            fit.layers.put_low(fit.below.on(parts), fit.below.out)
        return np.maximum(need, fit.layers.need(x, fit.out)) - self.spare, float(gap.min())

    def gaps_of_channels(self) -> float:
        return min(self.lack(self.alone(n))[1] for n in self.names)

    def lift_channels(self, rounds: int = 2) -> None:
        plain = [n for n in self.names if not n.startswith("corr:")]
        for group in (plain, [n for n in self.names if n.startswith("corr:")]):
            for _ in range(rounds):
                need = np.stack([self.lack(self.alone(n))[0] for n in group], 1) if group else np.zeros((len(self.fit.x), 0))
                on = np.nonzero(need.max(0) > 2e-4)[0] if group else []
                if not len(on):
                    break
                s = self.fit.lift.solve(need[:, on], 24)
                for j, k in enumerate(on):
                    self.d[self.at[group[k]]] += self._step(s[:, j])

    def _step(self, s):
        step = s[:, None] * self.fit.out
        return self.fit.rigid.hold(step) if self.fit.around else step

    def share_stacks(self, log, rounds: int = 3) -> None:
        bodies = shapes(self.skin)
        size = np.stack([np.linalg.norm(x, axis=1) for x in self.d]) + 1e-4       # channels x points
        for r in range(rounds):
            got = [self.lack(p) for p in bodies]
            need = np.stack([g[0] for g in got])
            if log:
                c.say(f"  stacks, round {r + 1}: least distance to the skin {1000 * min(g[1] for g in got):.1f} mm, largest lift needed {1000 * need.max():.1f} mm")
            if need.max() < 4e-4:
                break
            self.share(bodies, need, size)

    def share(self, bodies, need, size) -> None:
        """Gives every channel its part of the lift that `need` asks for on each of the bodies."""
        extra = np.zeros((len(self.names), len(self.fit.x)))
        for _ in range(4):
            for j in np.argsort(-need.max(1)):
                i = np.array([self.at[n] for n, _ in bodies[j]])
                w = np.array([x for _, x in bodies[j]])
                miss = np.maximum(need[j] - w @ extra[i], 0)
                if miss.max() < 1e-5:
                    continue
                share = w[:, None] * size[i]
                extra[i] += miss * share / np.maximum(w @ share, 1e-9)
        on = np.nonzero(extra.max(1) > 5e-5)[0]
        s = self.fit.lift.solve(extra[on].T, 20)
        for j, k in enumerate(on):
            self.d[k] += self._step(s[:, j])

    def share_poses(self, weights, motion, log, rounds: int = 2) -> None:
        """Tries the heavy stacks in every pose. The base body keeps what it lacks there, see `pose_fit.py`."""
        fit, bodies = self.fit, shapes(self.skin, 0)
        size = np.stack([np.linalg.norm(x, axis=1) for x in self.d]) + 1e-4
        poses = range(len(motion.poses))
        spare = [np.maximum(pose_fit.need_in_pose(fit, weights, motion, motion.bones(p), fit.x, self.skin.v, fit.close)[0], 0) for p in poses]
        most = POSED * pose_fit.limit(fit)
        given = np.zeros((len(bodies), len(fit.x)))
        for r in range(rounds):
            need = np.full((len(bodies), len(fit.x)), -1.0)
            for j, parts in enumerate(bodies):
                x, b = self.state(parts)
                joints = mo.joints_of(self.skin.gender, parts)
                low = fit.below.on(parts) if fit.below else None
                for p in poses:
                    more = pose_fit.need_in_pose(fit, weights, motion, motion.bones(p, joints), x, b, fit.close, low)[0]
                    # A place that needs more than it may get, or that lacks room even on the base body, lies in a fold.
                    # Half a lift would crumple the cloth there and cure nothing.
                    fold = (more > most - given[j]) | (spare[p] > 5e-4)
                    need[j] = np.maximum(need[j], np.where(fold, -1, more))
            if log:
                c.say(f"  stacks in poses, round {r + 1}: largest lift needed {1000 * need.max():.1f} mm, at {100 * (need.max(0) > 5e-4).mean():.1f} % of the points")
            if need.max() < 4e-4:
                break
            given += np.maximum(need, 0)
            self.share(bodies, need, size)
