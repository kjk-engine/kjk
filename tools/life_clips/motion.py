"""Clips written as keys on a body's hips, chest, head, hands and feet.

A clip's keys come from its motion sheet. Between keys the body moves
smoothly (`curve`), the chest and head follow with a spring's delay (`lag`),
and breath, sway and small irregular movements lie on top. A loop's curves,
springs and small movements all have the loop's length, so it has no seam.
"""
import numpy as np

import rig
from rig import SIDES, about, conj, euler, mul, rot, sign, slerp, unit

FPS = 30


def ease(u):
    """From 0 to 1 with no jerk at either end."""
    u = np.clip(u, 0, 1)
    return u * u * u * (10 + u * (6 * u - 15))


def curve(times, keys, period=None):
    """Through `keys`, a list of (time, value), without overshoot; with
    `period`, on around the loop."""
    keys = sorted(keys, key=lambda k: k[0])
    x = np.array([k[0] for k in keys], float)
    y = np.array([np.atleast_1d(k[1]) for k in keys], float)
    if len(x) == 1:
        return np.repeat(y, len(times), 0)
    if period:
        x = np.concatenate([x - period, x, x + period])
        y = np.concatenate([y, y, y])
    keep = np.concatenate([[True], np.diff(x) > 1e-6])
    x, y = x[keep], y[keep]
    h = np.diff(x)[:, None]
    d = np.diff(y, axis=0) / h
    m = np.zeros_like(y)
    if len(x) > 2:
        w1, w2 = 2 * h[1:] + h[:-1], h[1:] + 2 * h[:-1]
        same = d[:-1] * d[1:] > 0
        with np.errstate(divide="ignore", invalid="ignore"):
            mean = (w1 + w2) / (w1 / d[:-1] + w2 / d[1:])
        m[1:-1] = np.where(same, np.nan_to_num(mean), 0)
    t = np.clip(times, x[0], x[-1])
    i = np.clip(np.searchsorted(x, t, "right") - 1, 0, len(x) - 2)
    hi = h[i]
    u = ((t - x[i]) / hi[:, 0])[:, None]
    return ((1 + 2 * u) * (1 - u) ** 2 * y[i] + u * (1 - u) ** 2 * hi * m[i]
            + u * u * (3 - 2 * u) * y[i + 1] + u * u * (u - 1) * hi * m[i + 1])


def lag(x, hertz, damping, loop):
    """`x` followed by a spring: late, and a little past its stops when
    `damping` is under 1."""
    w = 2 * np.pi * hertz
    steps = 4
    dt = 1 / FPS / steps
    track = np.concatenate([x[:-1], x]) if loop else x
    at, speed = track[0].copy(), np.zeros_like(track[0])
    out = np.empty_like(track)
    for i, goal in enumerate(track):
        before = track[max(i - 1, 0)]
        for k in range(steps):
            to = before + (goal - before) * (k + 1) / steps
            speed = speed + dt * (w * w * (to - at) - 2 * damping * w * speed)
            at = at + dt * speed
        out[i] = at
    if loop:
        out = out[len(x) - 1:]
        out[-1] = out[0]
    return out


class Clip:
    """One clip. `seat` is the height of what it sits on (0 for the ground),
    `wall` how far behind the origin (a negative y) what its back leans on
    is and `top` how high that is when it ends below the shoulders, such as a
    counter, `side` how far to the side (x) what its shoulder leans on is. An
    `upper` clip moves the upper body alone, over the game's walk or run."""

    def __init__(self, name, length, loop=False, seat=None, wall=None, top=None, side=None, upper=False,
                 seed=1, rate=None):
        self.name, self.loop, self.seat, self.wall = name, loop, seat, wall
        self.top, self.side, self.upper, self.holds = top, side, upper, []
        self.frames = int(round(length * FPS)) + 1
        self.length = (self.frames - 1) / FPS
        self.t = np.arange(self.frames) / FPS
        self.rate = rate or (15 if loop else 30)
        self.random = np.random.default_rng(seed)
        self.tracks = {}
        self.added = {}
        self.foot_keys = {s: [] for s in SIDES}
        self.hand_keys = {s: [] for s in SIDES}
        self.events, self.props = [], []
        # How fast (degrees a second, to the left) the body turns meanwhile.
        # The feet are then written in a ground that stands still.
        self.turns = 0.0
        # How long (s) one goes over into it from what one did before.
        self.blend = 0.3
        self.middle, self.far = (0, -0.15, 0.85), 4.6
        self.key("hips", (0, (0, 0, rig.STAND)))
        for name in ("hips_r", "chest_r", "head_r"):
            self.key(name, (0, (0, 0, 0)))
        for s in SIDES:
            self.key("shrug" + s, (0, (0, 0)))
            self.key("curl" + s, (0, 0.35)).key("index" + s, (0, 0))
            self.key("knee" + s, (0, 0))
        self.key("jaw", (0, 0))
        self.kneeling, self.knee_down = {}, {}

    # ---- writing ---------------------------------------------------------

    def key(self, track, *keys):
        """Keys (time, value) of `hips` (metres), `hips_r` and `chest_r`
        (yaw, pitch, roll; the chest's from the hips), `head_r` (from the
        character's facing), `shrugL` (up, forward), `curlL` (0 open to 1 a
        fist), `indexL` (1 keeps the index finger straight, to point) or `kneeL` (degrees out to the side)."""
        self.tracks[track] = list(keys)
        return self

    def add(self, track, *keys):
        """Keys laid on top of a track."""
        self.added.setdefault(track, []).append(
            curve(self.t, list(keys), self.length if self.loop else None))
        return self

    def kneel(self, side, x, y, *weight):
        """The knee of `side` on the ground at x, y while its weight, keys
        (time, 0 to 1), is up. The hips swing about it."""
        self.kneeling[side] = ((x, y), list(weight))
        return self

    def hold(self, side, thing, kept=False):
        """A thing in the hand (`stage.HELD`): the game draws its model. It
        is there from the clip's `take` to its `put` when the clip has these
        events, or all the time when it is `kept`."""
        self.holds.append({"side": side, "thing": thing, **({"kept": True} if kept else {})})
        return self

    def slower(self, start, stop, by):
        """What the keys so far say for `start` to `stop` takes `by` times as
        long, and the clip lasts that much longer. It comes before `alive`,
        `noise` and `talk`."""
        assert not self.added
        more = round((stop - start) * (by - 1) * FPS) / FPS

        def later(keys):
            return [(k[0] + more * min(max((k[0] - start) / (stop - start), 0), 1), *k[1:]) for k in keys]
        for table in (self.tracks, self.foot_keys, self.hand_keys):
            for name, keys in table.items():
                table[name] = later(keys)
        self.kneeling = {side: (at, later(weight)) for side, (at, weight) in self.kneeling.items()}
        self.events = later(self.events)
        self.frames += int(round(more * FPS))
        self.length = (self.frames - 1) / FPS
        self.t = np.arange(self.frames) / FPS
        return self

    def sound(self, t, name):
        """The sound `name` is heard at `t` (the area's file says which of
        the game's sounds each name is)."""
        self.events.append((round(float(t), 3), name))
        return self

    def talk(self, *spans, loud=1.0):
        """The mouth moves in each span (from, to), in words with small
        pauses."""
        open_ = np.zeros(self.frames)
        for start, stop in spans:
            t = start
            while t < stop:
                word = self.random.uniform(0.11, 0.24)
                peak = self.random.uniform(0.35, 1.0) * loud
                u = np.clip((self.t - t) / word, 0, 1)
                open_ = np.maximum(open_, peak * np.sin(np.pi * u))
                t += word * 0.85 + (self.random.uniform(0.12, 0.4) if self.random.random() < 0.18 else 0)
        self.added.setdefault("jaw", []).append(open_[:, None])
        return self

    def foot(self, side, t, x, y, yaw=0.0, heel=0.0, lift=0.0, arc=0.06, wall=False):
        """The foot stands at x, y, its heel raised by `heel` degrees about
        its ball. A step to another place rises by `arc`."""
        self.foot_keys[side].append((t, x, y, yaw, heel, lift, arc, wall))
        return self

    def hand(self, side, t, space, at, fingers, palm, elbow=None, arc=(0, 0, 0), touch=False):
        """The wrist at `at` in `space` (`world`, `free` from the shoulder
        joint, or a joint's name, along the axes the body has at rest), with
        the way the fingers point and the palm faces, and the elbow's way
        from the chest."""
        out = elbow or (sign(side) * 0.6, -0.8, -0.35)
        self.hand_keys[side].append((t, space, at, fingers, palm, out, arc, touch))
        return self

    def noise(self, track, amount, top=0.7, seed_shift=0):
        """Small irregular movement, `amount` its usual size, up to `top`
        hertz."""
        amount = np.atleast_1d(np.asarray(amount, float))
        span = self.length if self.loop else max(self.length, 8.0)
        count = max(1, int(top * span))
        out = np.zeros((self.frames, len(amount)))
        for k in range(1, count + 1):
            size = 1 / k ** 0.6
            phase = self.random.uniform(0, 2 * np.pi, len(amount))
            strong = self.random.normal(0, size, len(amount))
            out += strong * np.sin(2 * np.pi * k * self.t[:, None] / span + phase)
        out /= np.maximum(out.std(0), 1e-6)
        self.added.setdefault(track, []).append(np.clip(out, -2.2, 2.2) * amount)
        return self

    def breathe(self, depth=1.0, seconds=3.7):
        """In over 40 percent of a breath, out over the rest."""
        count = max(1, round(self.length / seconds)) if self.loop else self.length / seconds
        u = (self.t / self.length * count) % 1.0
        full = np.where(u < 0.4, ease(u / 0.4), 1 - ease((u - 0.4) / 0.6)) - 0.45
        full = full[:, None] * depth
        self.added.setdefault("chest_r", []).append(full * np.array([0, -1.5, 0]))
        self.added.setdefault("head_r", []).append(full * np.array([0, -0.5, 0]))
        self.added.setdefault("hips", []).append(full * np.array([0, 0, 0.0015]))
        for s in SIDES:
            self.added.setdefault("shrug" + s, []).append(full * np.array([1.6, 0]))
        return self

    def alive(self, sway=0.006, look=1.6, breath=1.0):
        """Breath, a standing body's sway and a head that is never still."""
        self.breathe(breath)
        self.noise("hips", (sway, sway * 0.6, 0), 0.35)
        self.noise("hips_r", (0.7, 0.4, 0.5), 0.4)
        self.noise("chest_r", (0.8, 0.6, 0.5), 0.5)
        return self.noise("head_r", (look, look * 0.7, look * 0.4), 0.7)

    # ---- posing ----------------------------------------------------------

    def value(self, track):
        out = curve(self.t, self.tracks[track], self.length if self.loop else None)
        for more in self.added.get(track, []):
            out = out + more
        return out

    def spans(self, keys):
        """Each frame's two keys and how far it is from the one to the
        other."""
        keys = sorted(keys, key=lambda k: k[0])
        if self.loop and keys[-1][0] < self.length - 1e-6:
            keys = keys + [(self.length,) + tuple(keys[0][1:])]
        x = np.array([k[0] for k in keys], float)
        i = np.clip(np.searchsorted(x, self.t, "right") - 1, 0, max(len(x) - 2, 0))
        j = np.minimum(i + 1, len(x) - 1)
        gap = np.maximum(x[j] - x[i], 1e-6)
        u = np.clip((self.t - x[i]) / gap, 0, 1)
        return keys, i, j, u

    def feet(self):
        out, planted = {}, {}
        ball = np.array([0.0, 0.149, -(rig.ANKLE - 0.015)])
        for side in SIDES:
            keys, i, j, u = self.spans(self.foot_keys[side])
            table = np.array([k[1:7] for k in keys], float)
            walls = np.array([k[7] for k in keys])
            a, b = table[i], table[j]
            still = np.all(np.abs(a[:, :2] - b[:, :2]) < 1e-6, -1) & (np.abs(a[:, 4] - b[:, 4]) < 1e-6)
            w = ease(u)[:, None]
            v = a + (b - a) * w
            hop = np.where(still, 0, 4 * u * (1 - u) * b[:, 5])
            turn = mul(about((0, 0, 1), v[:, 2]), about((1, 0, 0), -v[:, 3]))
            flat = about((0, 0, 1), v[:, 2])
            place = np.stack([v[:, 0], v[:, 1], np.full(len(v), rig.ANKLE)], -1)
            place = place + rot(flat, ball) - rot(turn, ball)
            place[:, 2] += v[:, 4] + hop
            if self.turns:
                back = about((0, 0, 1), -self.turns * self.t)
                place, turn = rot(back, place), mul(back, turn)
            out[side] = (place, turn)
            planted[side] = np.where(still & (np.abs(v[:, 4]) < 1e-6), 1.0, 0.0)
            on_wall = still & walls[i] & walls[j]
            planted[side] = np.where(on_wall, 2.0, planted[side])
        return out, planted

    def heel(self, side):
        """How far (degrees) the heel is up in each frame."""
        keys, i, j, u = self.spans(self.foot_keys[side])
        heels = np.array([k[4] for k in keys], float)
        return heels[i] + (heels[j] - heels[i]) * ease(u)

    def spot(self, body, side, space, at):
        """A place in `space` as the character sees it, and the space's
        turn."""
        if space == "world":
            return np.broadcast_to(np.asarray(at, float), (self.frames, 3)), None
        if space == "free":
            return body.at["arm" + side] + np.asarray(at, float), None
        place, turn = body.frame(space)
        return place + rot(turn, at), turn

    def pose(self):
        """The solved body, with the targets the export writes."""
        hips, hips_r = self.value("hips"), self.value("hips_r")
        chest_r = lag(self.value("chest_r"), 3.2, 0.9, self.loop)
        head_r = lag(self.value("head_r"), 2.6, 0.85, self.loop)
        shrug = {s: self.value("shrug" + s) for s in SIDES}
        hips_turn = euler(hips_r)
        chest = mul(hips_turn, euler(chest_r))
        head = euler(head_r)
        feet, planted = self.feet()
        knees = {}
        for s in SIDES:
            out = self.value("knee" + s)[:, 0]
            yaw = 0.5 * hips_r[:, 0] - sign(s) * out
            knees[s] = rot(about((0, 0, 1), yaw), np.array([[0.0, 1.0, 0.05]]))
        for s, ((x, y), weight) in self.kneeling.items():
            on = curve(self.t, weight, self.length if self.loop else None)
            hip = hips + rot(hips_turn, rig.J["thigh" + s] - rig.J["hips"])
            away = (hip[:, 0] - x) ** 2 + (hip[:, 1] - y) ** 2
            up = rig.KNEE + np.sqrt(np.maximum((rig.THIGH * 0.999) ** 2 - away, 0))
            hips = hips + np.stack([0 * up, 0 * up, (up - hip[:, 2]) * on[:, 0]], -1)
            self.knee_down = {s: (np.array([x, y, rig.KNEE]), on[:, 0])}
        # A planted foot out of the leg's reach lowers the hips.
        for _ in range(4):
            low = np.zeros(self.frames)
            for s in SIDES:
                hip = hips + rot(hips_turn, rig.J["thigh" + s] - rig.J["hips"])
                to = feet[s][0] - hip
                flat = np.linalg.norm(to[:, :2], axis=-1)
                most = np.sqrt(np.maximum((rig.LEG * 0.998) ** 2 - flat ** 2, 0.01))
                low = np.maximum(low, np.where(planted[s] > 0, -to[:, 2] - most, 0))
            if low.max() < 1e-4:
                break
            hips = hips - np.stack([0 * low, 0 * low, low], -1)
        body = rig.torso(hips, hips_turn, chest, head, shrug)
        rig.legs(body, feet, knees)
        self.targets = {"feet": (feet, knees, planted), "hands": {}}
        # A hand that touches the other one is solved after it.
        order = sorted(SIDES, key=lambda s: any(k[1].startswith("hand") for k in self.hand_keys[s]))
        for s in order:
            self.reach(body, s)
        self.body = body
        return body

    def reach(self, body, side):
        keys, i, j, u = self.spans(self.hand_keys[side])
        w = ease(u)
        chest = body.turn["chest"]
        ends = []
        for pick in (i, j):
            place = np.empty((self.frames, 3))
            turn = np.empty((self.frames, 4))
            pole = np.empty((self.frames, 3))
            for n, key in enumerate(keys):
                here = pick == n
                if not here.any():
                    continue
                _, space, at, fingers, palm, elbow, _, _ = key
                spot, frame = self.spot(body, side, space, at)
                hand = rig.hand_axes(np.asarray([fingers], float), np.asarray([palm], float))
                hand = np.broadcast_to(hand, (self.frames, 4))
                if frame is not None:
                    hand = mul(frame, hand)
                place[here], turn[here] = spot[here], hand[here]
                pole[here] = rot(chest, np.asarray(elbow, float))[here]
            ends.append((place, turn, pole))
        (pa, ta, ea), (pb, tb, eb) = ends
        arc = np.array([k[6] for k in keys], float)[j]
        place = pa + (pb - pa) * w[:, None] + arc * (4 * u * (1 - u))[:, None]
        turn = slerp(ta, tb, w)
        pole = ea + (eb - ea) * w[:, None]
        touch = np.array([k[7] for k in keys])
        held = touch[i] & touch[j] & np.array(
            [keys[a][1] == keys[b][1] and np.allclose(keys[a][2], keys[b][2]) for a, b in zip(i, j)])
        # A free hand follows with a spring; one that touches stays put.
        near = np.minimum(1, np.minimum(ease(1 - w) * touch[i], 1) + ease(w) * touch[j])
        soft = lag(place, 4.5, 0.85, self.loop)
        place = place + (soft - place) * (1 - near)[:, None]
        spaces = [k[1] for k in keys]
        self.targets["hands"][side] = (place, turn, pole, [spaces[n] for n in i], [spaces[n] for n in j], w, held)
        rig.arm(body, side, place, turn, pole)

    # ---- writing out -----------------------------------------------------

    def export(self):
        """The clip as `crates/life_clips` reads it."""
        body = self.body
        step = FPS // self.rate
        pick = np.arange(0, self.frames, step)
        if pick[-1] != self.frames - 1:
            pick = np.append(pick, self.frames - 1)

        def table(array, digits=4):
            return [round(float(v), digits) + 0.0 for v in np.asarray(array)[pick].reshape(-1)]

        feet, knees, planted = self.targets["feet"]
        out = {
            "name": self.name, "loops": self.loop, "length": round(self.length, 4),
            "times": [round(float(self.t[k]), 4) for k in pick],
            "blend": self.blend, "turns": self.turns,
            "seat": self.seat, "wall": self.wall, "top": self.top, "side": self.side, "upper": self.upper,
            "events": self.events, "holds": self.holds, "jaw": table(self.value("jaw"), 2),
            "kneel": [{"side": s, "at": [round(float(v), 4) for v in at], "on": table(on, 3)}
                      for s, (at, on) in self.knee_down.items()],
            "hips": table(body.at["hips"]), "hips_turn": table(body.turn["hips"], 5),
            "chest": table(body.turn["chest"], 5), "head": table(body.turn["head"], 5),
        }
        for s in SIDES:
            place, turn = feet[s]
            out["foot" + s] = {"at": table(place), "turn": table(turn, 5), "knee": table(knees[s], 3),
                               "on": [int(planted[s][k]) for k in pick]}
            at, turn, pole, first, second, w, held = self.targets["hands"][s]
            local = {}
            for which, names in (("a", first), ("b", second)):
                spot = np.empty((self.frames, 3))
                hand = np.empty((self.frames, 4))
                for space in set(names):
                    here = np.array([n == space for n in names])
                    if space == "world":
                        spot[here], hand[here] = at[here], turn[here]
                    elif space == "free":
                        spot[here], hand[here] = (at - body.at["arm" + s])[here], turn[here]
                    else:
                        origin, frame = body.frame(space)
                        spot[here] = rot(conj(frame), at - origin)[here]
                        hand[here] = mul(conj(frame), turn)[here]
                local[which] = {"in": [names[k] for k in pick], "at": table(spot), "turn": table(hand, 5)}
            out["hand" + s] = {**local, "to_b": table(w), "elbow": table(pole, 3),
                               "touch": [int(held[k]) for k in pick],
                               "curl": table(self.value("curl" + s), 2), "index": table(self.value("index" + s), 2),
                               "shrug": table(self.value("shrug" + s), 2)}
        return out
