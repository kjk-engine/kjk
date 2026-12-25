"""Standing near somebody dangerous for as long as the danger is there: open
hands that ask for calm, arms drawn in with fright, and the wide stance of
somebody who does not give way. Sheet: sheets/stances.md."""
import rig
from clips_leaning import HIPS, WALL, wall_prop
from clips_moving import turnings
from clips_reactions import Clip, alive, at_ease, loose, palm_out, rest, step, step_home, tracks, tremble
from clips_sitting import EDGE, SEAT, crate, hand_on_thigh
from poses import crossed, hang, on_wall, stand_feet
from rig import SIDES, sign

# A fright is there at once, and the way out of it is slow. The loops are also
# begun without their start, by somebody who has just stepped back.
BLEND = 0.15
BLENDS = {**dict.fromkeys((f"{name}_{part}" for name in ("guard", "frozen", "braced") for part in ("loop", "end")), 0.35),
          **dict.fromkeys(("guard_back", "guard_turn_l", "guard_turn_r"), 0.25)}


class Stance:
    """A pose that somebody goes into, keeps and leaves. `pose` has the value
    of each track, `feet` x, y and yaw of each foot, and `hand(clip, side, t,
    **moved)` puts a hand into its place."""

    def __init__(self, name, seed, hand, feet, **pose):
        self.name, self.seed, self.hand, self.feet, self.pose = name, seed, hand, feet, pose

    def put(self, clip, t, hands=True):
        for s in SIDES:
            x, y, yaw = self.feet[s]
            clip.foot(s, t, x, y, yaw=yaw)
            if hands:
                self.hand(clip, s, t)

    def start(self, length, steps, there, **fright):
        """From standing at ease through the `fright` into the pose, which is
        reached at `there`. `steps` has when each foot leaves and lands."""
        clip = Clip(self.name + "_start", length, seed=self.seed)
        self.into(clip, there, **{t: [(0, rest(t)), *fright.get(t, ())] for t in self.pose})
        at_ease(clip, 0)
        for s, (leaves, lands) in steps.items():
            x, y, yaw = self.feet[s]
            step(clip, s, leaves, lands, x, y, yaw=yaw, roll=6, arc=0.035)
            clip.sound(lands, "step")
        self.put(clip, length)
        return clip

    def loop(self, length, **keys):
        """The pose for as long as it lasts. `keys` has, for each track, times
        and what is added to the pose then."""
        clip = Clip(self.name + "_loop", length, loop=True, seed=self.seed + 1)
        for track, value in self.pose.items():
            moved = keys.get(track, ())
            tracks(clip, **{track: [(0, value), *((t, plus(value, more)) for t, more in moved)]})
        self.put(clip, 0)
        return clip

    def into(self, clip, there, **before):
        """`clip` ends in the pose, which its body reaches at `there` after
        what `before` has for each track."""
        tracks(clip, **{t: [*before.get(t, ()), (there, v), (clip.length, v)] for t, v in self.pose.items()})
        return clip

    def end(self, length, steps, eased, **relief):
        clip = Clip(self.name + "_end", length, seed=self.seed + 2)
        tracks(clip, **{t: [(0, v), *relief.get(t, ()), (eased, rest(t)), (length, rest(t))] for t, v in self.pose.items()})
        self.put(clip, 0)
        for s, (leaves, lands) in steps.items():
            step_home(clip, s, leaves, lands, arc=0.035)
        stand_feet(clip, length)
        return clip


def plus(value, more):
    if isinstance(value, tuple):
        return tuple(v + m for v, m in zip(value, more))
    return value + more


def down(clip, **times):
    """The hands hang from the times given for each side to the end."""
    for s, t in times.items():
        hang(clip, s, t)
        hang(clip, s, clip.length)
    return clip


# ---- open hands ----------------------------------------------------------------

def open_hand(clip, side, t, up=0.0, out=0.0, ahead=0.0, tilt=0.1, **how):
    """An open palm in front of the ribs, the left one lower and nearer."""
    x, y, z = (0.155, 0.34, -0.1) if side == "R" else (0.265, 0.28, -0.15)
    palm_out(clip, side, t, (x + out, y + ahead, z + up), tilt=tilt, **how)


GUARD = Stance("guard", 201, open_hand, {"L": (-0.12, 0.07, 6), "R": (0.14, -0.2, -28)},
               hips=(0.012, -0.075, 0.889), hips_r=(-12, 2, 0), chest_r=(-7, 7, 0), head_r=(0, 5, -2), shrugL=(9, 5), shrugR=(10, 6),
               curlL=0.16, curlR=0.12, jaw=0.08)


def guard():
    start = GUARD.start(
        0.95, {"R": (0.14, 0.4)}, 0.7,
        hips=[(0.1, (0, -0.02, 0.905)), (0.26, (0.005, -0.075, 0.878))],
        hips_r=[(0.24, (-5, -2, 0))],
        chest_r=[(0.09, (0, -10, 0)), (0.3, (-5, -4, 0))],
        head_r=[(0.08, (0, -9, 0)), (0.3, (2, 4, 0))],
        shrugL=[(0.09, (17, 4)), (0.35, (14, 6))], shrugR=[(0.09, (18, 4)), (0.35, (15, 6))],
        curlL=[(0.2, 0.05)], curlR=[(0.2, 0.05)], jaw=[(0.12, 0.35)])
    open_hand(start, "R", 0.28, up=0.07, ahead=0.02, arc=(0.02, 0.06, 0))
    open_hand(start, "R", 0.55, up=0.01, tilt=0.2)
    open_hand(start, "L", 0.36, up=0.06, arc=(-0.02, 0.06, 0))
    open_hand(start, "L", 0.65, tilt=0.2)
    yield alive(start, 0.3)

    # The weight goes over the hind foot and comes back, both hands ask for
    # calm twice, and the eyes leave the danger only to look for a way out.
    loop = GUARD.loop(
        12.6,
        hips=[(1.1, (0, 0.008, -0.004)), (2.6, (0.02, -0.03, -0.008)), (4.4, (0.026, -0.035, -0.006)), (5.6, (0.004, 0.012, 0.002)),
              (7.5, (-0.01, 0.02, 0.0)), (9.0, (0.016, -0.035, -0.016)), (10.6, (0.018, -0.028, -0.01))],
        hips_r=[(2.6, (-3, 1, 1)), (4.4, (-4, 1, 1)), (6.0, (2, 0, 0)), (9.0, (-4, 2, 1)), (11.0, (-2, 1, 0))],
        chest_r=[(1.0, (1, 3, 0)), (1.35, (1, 5, 0)), (2.6, (-3, -2, 1)), (4.2, (-9, -1, 1)), (5.2, (0, 1, 0)), (6.9, (2, 4, 0)),
                 (7.25, (3, 6, 0)), (7.7, (2, 3, 0)), (9.0, (-2, -5, 0)), (10.6, (-1, -1, 0))],
        head_r=[(0.9, (0, -1, 0)), (1.3, (0, 3, 0)), (1.7, (0, -1, 1)), (3.6, (1, 2, 3)), (3.86, (-38, 0, 2)), (4.3, (-43, -2, 3)),
                (4.52, (1, 3, 1)), (6.7, (1, 0, 4)), (7.2, (3, 5, 6)), (7.6, (-1, 0, 4)), (7.95, (2, 1, 4)), (9.0, (0, 1, 0)),
                (10.2, (-2, 4, -2)), (11.4, (0, 1, 0))],
        shrugL=[(2.6, (3, 1)), (5.5, (-2, 0)), (9.0, (6, 2)), (10.8, (2, 0))], shrugR=[(2.4, (3, 1)), (5.5, (-3, 0)), (9.1, (5, 1)), (11, (1, 0))],
        curlL=[(3.0, 0.12), (6.6, -0.06), (9.0, -0.08), (10.5, 0.1)], curlR=[(2.2, 0.1), (5.6, 0.04), (9.0, -0.06), (11, 0.06)],
        jaw=[(0.9, 0.12), (1.2, 0.0), (1.5, 0.14), (2.1, -0.04), (6.9, 0.14), (7.2, 0.02), (7.5, 0.14), (8.2, -0.02)])
    # Each `calm` is a palm pressed down in the air.
    for t, up, ahead, tilt in ((0.75, 0.02, 0.02, 0.15), (1.02, -0.045, 0.05, 0.45), (1.32, 0.01, 0.03, 0.2), (1.6, -0.04, 0.045, 0.42),
                               (2.3, -0.005, 0.0, 0.15), (4.2, -0.02, -0.02, 0.1), (6.6, 0.015, 0.03, 0.2), (7.0, -0.05, 0.06, 0.5),
                               (7.5, 0.0, 0.03, 0.2), (9.0, 0.06, -0.03, 0.0), (10.4, 0.01, -0.01, 0.1)):
        open_hand(loop, "R", t, up=up, ahead=ahead, tilt=tilt)
    for t, up, ahead, tilt in ((0.8, 0.02, 0.02, 0.15), (1.1, -0.03, 0.04, 0.4), (1.9, -0.005, 0.01, 0.15), (3.4, -0.035, -0.02, 0.15),
                               (5.4, -0.05, -0.03, 0.2), (6.75, 0.02, 0.02, 0.2), (7.12, -0.03, 0.05, 0.45), (8.0, -0.01, 0.01, 0.2),
                               (9.08, 0.06, -0.02, 0.0), (10.8, 0.0, 0.0, 0.1)):
        open_hand(loop, "L", t, up=up, ahead=ahead, tilt=tilt, out=0.01 * (t > 5))
    # A short step back, and the foot comes up again later.
    x, y, yaw = GUARD.feet["R"]
    step(loop, "R", 8.72, 8.98, x + 0.012, y - 0.05, yaw=yaw - 3, roll=8, arc=0.03).sound(8.98, "step")
    step(loop, "R", 11.55, 11.85, x, y, yaw=yaw, roll=8, arc=0.03)
    tremble(loop, "chest_r", (0.22, 0.22, 0.2), (0, 0.3), (2.0, 0.6), (4.5, 1.0), (6.5, 0.3), (9.1, 1.2), (11, 0.6), low=3, high=5)
    yield loop.alive(sway=0, look=0.7, breath=1.5)

    end = GUARD.end(
        1.7, {"R": (0.62, 0.95)}, 1.35,
        hips=[(0.45, (0.0, -0.05, 0.9)), (0.95, (0, 0.0, 0.915))], hips_r=[(0.95, (-2, 1, 0))],
        chest_r=[(0.45, (-5, 9, 0)), (0.9, (-2, 7, 0))], head_r=[(0.4, (0, 9, 0)), (0.9, (-3, 6, 0))],
        shrugL=[(0.3, (12, 4)), (0.8, (0, 3))], shrugR=[(0.3, (12, 4)), (0.85, (0, 3))], curlL=[(0.7, 0.3)], curlR=[(0.7, 0.3)], jaw=[(0.4, 0.2)])
    for s, late in (("L", 0.0), ("R", 0.12)):
        open_hand(end, s, 0.22 + late, up=-0.02, tilt=0.3)
        loose(end, s, 0.66 + late, 0.12, 0.2, 0.42, fingers=(0, 0.7, -1))
    yield alive(down(end, L=1.05, R=1.2), 0.5)


def guard_back():
    """Over the game's walk to the rear: the same open hands, held a little
    higher, and the head goes round for the way at uneven times."""
    loop = Clip("guard_back", 9.6, loop=True, upper=True, seed=206)
    tracks(loop,
           chest_r=[(0, (-5, 9, 0)), (1.6, (-3, 6, 1)), (2.2, (-14, 8, 1)), (3.0, (-15, 8, 1)), (3.5, (-3, 10, 0)), (5.6, (-1, 7, -1)), (7.0, (6, 8, 0)),
                    (7.5, (7, 9, 0)), (8.0, (-3, 9, 0))],
           head_r=[(0, (0, 5, 0)), (1.9, (1, 4, 2)), (2.25, (-62, 7, 0)), (2.85, (-70, 10, 0)), (3.2, (0, 5, 1)), (5.2, (2, 7, -2)), (6.8, (3, 5, 0)),
                   (7.05, (44, 8, 0)), (7.4, (50, 9, 0)), (7.7, (0, 5, 0))],
           shrugL=[(0, (12, 5)), (3, (15, 5)), (6, (10, 5))], shrugR=[(0, (13, 6)), (2.6, (15, 8)), (6.2, (11, 5))],
           curlL=[(0, 0.12), (4, 0.2)], curlR=[(0, 0.1), (5, 0.18)], jaw=[(0, 0.1), (4, 0.2), (4.6, 0.05)])
    for s, moves in (("R", ((0, 0.02, 0.0, 0.1), (1.7, 0.0, 0.02, 0.2), (2.6, 0.03, -0.02, 0.0), (4.0, 0.0, 0.03, 0.3), (4.4, -0.03, 0.05, 0.45),
                            (4.9, 0.02, 0.02, 0.15), (7.3, 0.03, -0.01, 0.0))),
                     ("L", ((0, 0.03, 0.0, 0.1), (2.2, 0.0, 0.0, 0.2), (3.1, -0.04, 0.0, 0.3), (4.1, 0.02, 0.03, 0.25), (4.55, -0.02, 0.05, 0.4),
                            (5.4, 0.03, 0.01, 0.1), (7.6, -0.02, 0.0, 0.2)))):
        for t, up, ahead, tilt in moves:
            open_hand(loop, s, t, up=up + 0.02, ahead=ahead, tilt=tilt)
    stand_feet(loop, 0)
    loop.breathe(1.4, 1.9)
    yield loop.noise("head_r", (1.0, 0.9, 0.7), 1.1).noise("chest_r", (0.9, 0.8, 0.7), 0.9)


def open_hands(clip):
    """Both open hands all the time, for somebody who turns on the spot."""
    for s in SIDES:
        for t, up in ((0, 0.02), (0.6, 0.0), (1.3, 0.03)):
            open_hand(clip, s, t, up=up)


def guard_turns():
    yield from turnings(207, "guard_turn", 7, open_hands)


def jump_up():
    """Up from a seat in one movement, into the open hands."""
    x, y, z = 0, EDGE - 0.14, SEAT + rig.SEAT
    clip = crate(Clip("jump_up", 1.15, seat=SEAT, seed=209))
    GUARD.into(
        clip, 0.98,
        hips=[(0, (x, y, z)), (0.12, (x, y - 0.015, z - 0.004)), (0.33, (x, y + 0.08, z + 0.03)), (0.55, (x, -0.22, 0.76)), (0.77, (0.005, -0.1, 0.872))],
        hips_r=[(0, (0, 0, 0)), (0.12, (0, -4, 0)), (0.32, (0, 30, 0)), (0.5, (-2, 28, 0)), (0.78, (-9, 6, 0))],
        chest_r=[(0, (0, 14, 0)), (0.12, (0, -7, 0)), (0.32, (0, 24, 0)), (0.55, (-3, 22, 0)), (0.82, (-6, 3, 0))],
        head_r=[(0, (0, 10, 0)), (0.1, (0, -9, 0)), (0.34, (0, 4, 0)), (0.6, (0, 3, 0))],
        shrugL=[(0, (2, 4)), (0.1, (16, 6)), (0.5, (12, 6))], shrugR=[(0, (2, 4)), (0.1, (17, 6)), (0.5, (12, 6))],
        curlL=[(0, 0.35), (0.12, 0.1)], curlR=[(0, 0.35), (0.12, 0.1)], jaw=[(0, 0.0), (0.12, 0.4)])
    for s in SIDES:
        clip.key("knee" + s, (0, 12), (0.8, 0))
        late = 0.05 * (s == "L")
        hand_on_thigh(clip, s, 0, down=-0.22)
        palm_out(clip, s, 0.17 + late, (0.2, 0.27, 0.0), arc=(0, 0.05, 0))
        loose(clip, s, 0.44 + late, 0.2, 0.3, 0.24, fingers=(0.3, 1, 0.2), palm=(-0.2, 0.3, -1))
        open_hand(clip, s, 0.78 + late, up=0.05)
        clip.foot(s, 0, 0.17 * sign(s), -0.17 if s == "L" else -0.12, yaw=-13 * sign(s))
    step(clip, "R", 0.1, 0.27, 0.14, -0.2, yaw=-28, roll=8, arc=0.03).sound(0.27, "step")
    step(clip, "L", 0.3, 0.42, -0.13, -0.19, yaw=10, roll=8, arc=0.03)
    step(clip, "L", 0.6, 0.82, -0.12, 0.07, yaw=6, roll=14, arc=0.05).sound(0.82, "step")
    GUARD.put(clip, clip.length)
    yield alive(clip, 0.3)


def push_off():
    """Off the wall that somebody leans against, into the open hands."""
    clip = wall_prop(Clip("push_off", 0.95, wall=WALL, seed=210))
    y, z = HIPS[1:]
    GUARD.into(
        clip, 0.76,
        hips=[(0, HIPS), (0.1, (0, y, z - 0.004)), (0.3, (0, y + 0.09, 0.9)), (0.52, (0.008, -0.11, 0.895))],
        hips_r=[(0, (0, -4, 1.5)), (0.3, (0, 7, 0)), (0.5, (-7, 6, 0))],
        chest_r=[(0, (0, 1, -1)), (0.09, (0, -3, 0)), (0.3, (0, 13, 0)), (0.52, (-5, 3, 0))],
        head_r=[(0, (8, 3, 0)), (0.09, (3, -4, 0)), (0.3, (0, 6, 0)), (0.5, (0, 3, 0))],
        shrugL=[(0, (2, 8)), (0.1, (16, 4))], shrugR=[(0, (2, 8)), (0.1, (17, 4))], curlL=[(0, 0.4), (0.2, 0.08)], curlR=[(0, 0.4), (0.2, 0.08)],
        jaw=[(0, 0.0), (0.12, 0.35)])
    crossed(clip, 0)
    for s in SIDES:
        open_hand(clip, s, 0.38 if s == "R" else 0.45, up=0.08, arc=(0.05 * sign(s), 0.06, 0))
        open_hand(clip, s, 0.66, up=0.01, tilt=0.2)
    on_wall(clip, "R", 0, WALL, 0.09, 0.3)
    on_wall(clip, "R", 0.07, WALL, 0.09, 0.3)
    clip.foot("R", 0.3, 0.14, -0.2, yaw=-28, arc=0.02).sound(0.3, "step")
    clip.foot("L", 0, -0.07, 0.02, yaw=10)
    step(clip, "L", 0.42, 0.6, -0.12, 0.07, yaw=6, roll=8, arc=0.03).sound(0.6, "step")
    GUARD.put(clip, clip.length)
    yield alive(clip, 0.3)


# ---- frozen ----------------------------------------------------------------------

def drawn_in(clip, side, t, up=0.0, out=0.0, ahead=0.0, turn=0.0, **how):
    """A half-closed hand under the chin, the elbow at the ribs."""
    x = sign(side)
    place = (0.045, 0.175, 0.0) if side == "R" else (0.075, 0.15, -0.055)
    clip.hand(side, t, "chest", ((place[0] + out) * x, place[1] + ahead, place[2] + up), (-0.45 * x, 0.12 + turn, 1), (-0.75 * x, -0.55, -0.25),
              (0.3 * x, -0.35, -1), **how)


FROZEN = Stance("frozen", 211, drawn_in, {"L": (-0.1, -0.03, 2), "R": (0.115, -0.15, -20)},
                hips=(0.008, -0.105, 0.868), hips_r=(-8, 6, 0), chest_r=(-7, 17, 0), head_r=(3, 9, 5), shrugL=(22, 13), shrugR=(24, 14),
                curlL=0.62, curlR=0.55, jaw=0.16, kneeL=-8, kneeR=-4)


def frozen():
    start = FROZEN.start(
        0.8, {"R": (0.09, 0.27)}, 0.55,
        hips=[(0.07, (0, -0.012, 0.9)), (0.2, (0.006, -0.085, 0.85))],
        hips_r=[(0.2, (-4, 8, 0))],
        chest_r=[(0.08, (-6, 12, -1)), (0.22, (-14, 22, -3))],
        head_r=[(0.06, (-4, 14, 3)), (0.18, (-16, 24, 9)), (0.34, (2, 12, 6))],
        shrugL=[(0.07, (24, 10)), (0.24, (28, 15))], shrugR=[(0.07, (24, 10)), (0.24, (30, 15))],
        curlL=[(0.12, 0.08)], curlR=[(0.12, 0.05)], jaw=[(0.1, 0.5)], kneeL=[(0.2, -8)], kneeR=[(0.2, -4)])
    palm_out(start, "R", 0.17, (0.12, 0.25, 0.14), arc=(0.03, 0.07, 0))
    palm_out(start, "L", 0.2, (0.15, 0.22, 0.05), arc=(-0.03, 0.07, 0))
    for s, t in (("R", 0.42), ("L", 0.5)):
        drawn_in(start, s, t, up=0.02)
    tremble(start, "chest_r", (0.5, 0.6, 0.4), (0, 0), (0.25, 0.3), (0.5, 1), (0.8, 0))
    yield alive(start, 0.2)

    # Quick breaths high in the chest, the eyes on the danger. The hands press
    # each other, one goes to the mouth, and the knees give once.
    loop = FROZEN.loop(
        11.8,
        hips=[(1.6, (0.004, -0.004, -0.004)), (3.2, (-0.01, -0.01, 0.0)), (5.0, (-0.012, -0.012, -0.002)), (6.25, (0.0, -0.02, -0.03)),
              (6.7, (0.002, -0.014, -0.014)), (8.6, (0.012, -0.004, 0.002)), (10.4, (0.006, 0.0, 0.0))],
        hips_r=[(3.2, (2, 0, -1)), (6.25, (-2, 4, 0)), (8.6, (-1, 0, 1))],
        chest_r=[(1.8, (1, 2, 1)), (3.0, (5, 0, 0)), (4.4, (4, 2, -1)), (6.2, (-5, 9, 0)), (6.9, (-3, 6, 0)), (8.4, (2, -1, 1)), (10.2, (1, 1, 0))],
        head_r=[(1.7, (-1, 2, 0)), (2.7, (-2, 1, 1)), (2.95, (30, 1, 2)), (3.3, (34, 0, 2)), (3.52, (-2, 3, -1)), (5.0, (0, 0, -3)),
                (6.15, (-12, 13, 2)), (6.55, (-14, 11, 2)), (6.95, (-2, 2, -3)), (8.8, (0, 3, -7)), (10.6, (0, -1, -2))],
        shrugL=[(2.0, (-3, -1)), (4.4, (1, 0)), (6.2, (6, 3)), (8.4, (-3, -2)), (10.4, (-1, 0))],
        shrugR=[(2.0, (-3, 0)), (4.6, (-1, -1)), (6.25, (5, 3)), (8.6, (-4, -2)), (10.6, (-1, 0))],
        curlL=[(2.4, 0.12), (4.6, -0.05), (6.3, 0.16), (8.8, 0.0)], curlR=[(2.2, 0.15), (3.8, 0.0), (4.5, -0.25), (8.0, -0.2), (9.2, 0.05)],
        jaw=[(1.4, -0.06), (2.6, 0.05), (4.6, -0.1), (6.2, 0.14), (8.0, -0.02), (10, 0.05)])
    for t, up, out, ahead in ((1.9, 0.0, 0.0, -0.005), (3.7, 0.006, -0.005, 0.0), (9.2, -0.006, 0.0, 0.004), (10.6, 0.004, 0.0, 0.0)):
        drawn_in(loop, "R", t, up=up, out=out, ahead=ahead)
    # The knuckles of the right hand against the mouth.
    mouth = {"at": (0.05, 0.122, -0.09), "fingers": (-0.62, 0.05, 0.8), "palm": (-0.4, -0.9, -0.25), "elbow": (0.35, -0.2, -1)}
    for t in (4.5, 5.9, 8.2):
        loop.hand("R", t, "head", mouth["at"], mouth["fingers"], mouth["palm"], mouth["elbow"], **({"arc": (0.0, 0.03, 0)} if t == 4.5 else {}))
    for t, up, out, ahead in ((1.4, -0.01, -0.006, 0.0), (3.0, 0.004, 0.0, 0.004), (4.7, -0.012, 0.01, -0.01), (6.2, 0.012, 0.0, -0.012),
                              (8.6, -0.012, 0.008, 0.0), (10.4, 0.0, 0.0, 0.0)):
        drawn_in(loop, "L", t, up=up, out=out, ahead=ahead)
    shakes = [(0, 0.6), (1.2, 1.0), (2.8, 0.5), (4.4, 0.9), (6.2, 1.6), (7.4, 0.9), (9.0, 0.5), (10.6, 0.8)]
    tremble(loop, "chest_r", (0.4, 0.4, 0.35), *shakes)
    tremble(loop, "head_r", (0.5, 0.45, 0.4), *shakes)
    yield loop.alive(sway=0, look=0.8, breath=2.0)

    end = FROZEN.end(
        2.1, {"R": (0.95, 1.28)}, 1.75,
        hips=[(0.6, (0.004, -0.09, 0.88)), (1.2, (0, -0.02, 0.912))], hips_r=[(1.2, (-2, 3, 0))],
        chest_r=[(0.35, (-6, 13, 0)), (0.7, (-4, 19, 0)), (1.25, (-1, 9, 0))],
        head_r=[(0.35, (2, 4, 2)), (0.55, (-26, 6, 0)), (0.85, (-28, 7, 0)), (1.15, (6, 12, 0))],
        shrugL=[(0.35, (24, 11)), (0.75, (8, 6))], shrugR=[(0.35, (25, 12)), (0.8, (8, 6))], curlL=[(1.0, 0.4)], curlR=[(1.0, 0.4)],
        jaw=[(0.35, 0.05), (0.7, 0.3)], kneeL=[(1.0, -3)], kneeR=[(1.0, -2)])
    for s, late in (("L", 0.0), ("R", 0.16)):
        drawn_in(end, s, 0.55 + late, up=-0.015)
        loose(end, s, 1.02 + late, 0.1, 0.18, 0.4, fingers=(-0.1, 0.7, -1))
    tremble(end, "chest_r", (0.4, 0.4, 0.35), (0, 0.6), (0.5, 0.8), (1.2, 0), (2.1, 0))
    yield alive(down(end, L=1.45, R=1.6), 0.5)


# ---- braced ----------------------------------------------------------------------

def ready(clip, side, t, up=0.0, out=0.0, ahead=0.0, turn=0.0, **how):
    """The left hand open and low ahead of the body, the right one a loose
    fist behind the hip."""
    if side == "L":
        loose(clip, "L", t, 0.13 + out, 0.31 + ahead, 0.31 - up, fingers=(0.0, 1, 0.3 + turn), palm=(-0.75, 0.25, -0.65), elbow=(-0.7, -0.6, -0.9), **how)
    else:
        loose(clip, "R", t, 0.15 + out, -0.1 + ahead, 0.42 - up, fingers=(-0.1, 0.75 + turn, -0.75), palm=(-1, -0.1, -0.1), elbow=(0.55, -1, 0.0), **how)


BRACED = Stance("braced", 221, ready, {"L": (-0.13, 0.15, 2), "R": (0.17, -0.22, -52)},
                hips=(0.02, -0.055, 0.873), hips_r=(-30, 1, 0), chest_r=(-27, 6, 0), head_r=(-1, 8, 0), shrugL=(4, 8), shrugR=(4, -4),
                curlL=0.3, curlR=0.8, jaw=0.0)


def braced():
    start = BRACED.start(
        1.0, {"R": (0.16, 0.44), "L": (0.46, 0.68)}, 0.78,
        hips=[(0.1, (0, -0.01, 0.915)), (0.32, (0.03, -0.09, 0.885))], hips_r=[(0.3, (-14, 0, 0))],
        chest_r=[(0.1, (-2, -5, 0)), (0.32, (-16, 2, 0))], head_r=[(0.09, (0, -4, 0)), (0.4, (0, 5, 0))],
        shrugL=[(0.12, (8, 4))], shrugR=[(0.12, (8, 2))], curlL=[(0.25, 0.15)], curlR=[(0.3, 0.3)])
    loose(start, "L", 0.3, 0.16, 0.2, 0.4, fingers=(0.1, 1, -0.3), palm=(-0.8, 0.1, -0.5))
    loose(start, "R", 0.34, 0.16, 0.04, 0.46)
    ready(start, "L", 0.62, up=0.03)
    ready(start, "R", 0.7)
    yield alive(start, 0.3)

    loop = BRACED.loop(
        12.2,
        hips=[(1.8, (0.012, -0.02, -0.004)), (4.0, (0.016, -0.024, 0.002)), (4.9, (-0.012, 0.025, -0.008)), (6.6, (-0.014, 0.03, -0.004)),
              (8.4, (0.0, 0.0, 0.004)), (10.2, (0.012, -0.018, -0.002))],
        hips_r=[(1.8, (-3, 0, 1)), (4.9, (4, 1, 0)), (6.6, (5, 1, 0)), (10.2, (-2, 0, 1))],
        chest_r=[(1.6, (-3, -1, 0)), (3.8, (-4, -2, 1)), (4.8, (6, 3, 0)), (6.4, (7, 2, 0)), (8.4, (1, -1, 0)), (10.2, (-2, 0, 0))],
        head_r=[(1.4, (0, 1, 0)), (2.3, (0, -1, 3)), (3.4, (1, 0, 5)), (4.7, (0, 3, 1)), (5.6, (0, -4, 0)), (6.0, (0, 1, 0)), (7.6, (1, 1, -2)),
                (7.9, (32, -1, 0)), (8.35, (35, 0, 0)), (8.6, (0, 1, -1)), (10.4, (0, -1, 2))],
        shrugL=[(3.6, (-2, 0)), (4.9, (2, 3)), (8.4, (-2, -2))], shrugR=[(2.0, (3, 0)), (2.7, (0, 0)), (6.0, (2, 0))],
        curlL=[(2.0, 0.1), (3.0, -0.12), (4.8, -0.15), (6.8, 0.1)], curlR=[(1.7, 0.0), (2.1, -0.4), (2.6, 0.12), (6.2, 0.0), (9.0, -0.3), (9.5, 0.1)],
        jaw=[(5.4, 0.0), (5.6, 0.14), (5.9, 0.0)])
    for t, up, out, ahead, turn in ((1.6, -0.02, 0.01, -0.02, 0.0), (3.7, -0.05, 0.02, -0.05, -0.1), (4.85, 0.04, 0.0, 0.03, 0.4), (5.3, 0.02, 0.0, 0.05, 0.6),
                                    (5.65, 0.05, 0.0, 0.03, 0.45), (6.7, 0.0, 0.0, 0.01, 0.1), (9.0, -0.02, 0.02, -0.02, 0.0), (10.8, 0.0, 0.0, 0.0, 0.0)):
        ready(loop, "L", t, up=up, out=out, ahead=ahead, turn=turn)
    for t, up, out, ahead, turn in ((2.1, 0.01, 0.01, 0.01, 0.1), (2.6, 0.02, 0.0, 0.0, 0.0), (4.9, 0.03, 0.01, 0.03, 0.2), (7.0, 0.01, 0.01, 0.02, 0.1),
                                    (9.3, 0.0, 0.0, -0.01, 0.0)):
        ready(loop, "R", t, up=up, out=out, ahead=ahead, turn=turn)
    yield loop.alive(sway=0, look=0.7, breath=1.1)

    end = BRACED.end(
        1.7, {"L": (0.4, 0.68), "R": (0.72, 1.05)}, 1.4,
        hips=[(0.5, (0.02, -0.06, 0.89)), (1.0, (0.0, 0.0, 0.915))], hips_r=[(0.95, (-8, 0, 0))],
        chest_r=[(0.35, (-24, 0, 0)), (0.95, (-6, 2, 0))], head_r=[(0.35, (0, 2, 0)), (0.95, (3, 2, 0))],
        shrugL=[(0.35, (6, 0))], shrugR=[(0.35, (6, 0))], curlR=[(0.7, 0.4)])
    loose(end, "L", 0.5, 0.12, 0.2, 0.42, fingers=(0.0, 0.8, -0.8))
    loose(end, "R", 0.7, 0.12, 0.0, 0.5)
    yield alive(down(end, L=1.0, R=1.2), 0.5)


CLIPS = (guard, guard_back, guard_turns, jump_up, push_off, frozen, braced)
