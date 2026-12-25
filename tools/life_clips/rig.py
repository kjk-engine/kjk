"""The author's body and the solver that poses it.

Axes: x is the character's right, y is forward, z is up, in metres. The
origin is on the ground, where the game holds the character. Turns are
quaternions (x, y, z, w). Every function works on all frames at once: an
array of places has the shape (frames, 3).

The body has the proportions of the CC0 mannequin that the previews draw.
`crates/life_clips/src/solve.rs` solves the same targets on the game's own
bodies, so a change of the method here belongs there too.
"""
import numpy as np

SIDES = ("L", "R")


def sign(side):
    """-1 for the left side, 1 for the right side."""
    return -1.0 if side == "L" else 1.0


# ---- turns ---------------------------------------------------------------

def unit(v):
    v = np.asarray(v, float)
    return v / np.maximum(np.linalg.norm(v, axis=-1, keepdims=True), 1e-9)


def mul(a, b):
    a, b = np.broadcast_arrays(a, b)
    ax, ay, az, aw = np.moveaxis(a, -1, 0)
    bx, by, bz, bw = np.moveaxis(b, -1, 0)
    return np.stack([
        aw * bx + ax * bw + ay * bz - az * by,
        aw * by - ax * bz + ay * bw + az * bx,
        aw * bz + ax * by - ay * bx + az * bw,
        aw * bw - ax * bx - ay * by - az * bz,
    ], -1)


def conj(q):
    return q * np.array([-1.0, -1.0, -1.0, 1.0])


def rot(q, v):
    q, v = np.asarray(q, float), np.asarray(v, float)
    u, w = q[..., :3], q[..., 3:]
    t = 2.0 * np.cross(u, v)
    return v + w * t + np.cross(u, t)


def about(axis, degrees):
    half = np.radians(np.asarray(degrees, float))[..., None] / 2
    return np.concatenate([np.sin(half) * np.asarray(axis, float), np.cos(half)], -1)


def euler(ypr):
    """Yaw (to the left), pitch (bends forward), roll (leans to the right)."""
    ypr = np.asarray(ypr, float)
    turn = mul(about((0, 0, 1), ypr[..., 0]), about((1, 0, 0), -ypr[..., 1]))
    return mul(turn, about((0, 1, 0), ypr[..., 2]))


def slerp(a, b, k):
    dot = np.sum(a * b, -1, keepdims=True)
    b = np.where(dot < 0, -b, b)
    dot = np.clip(np.abs(dot), 0, 1)
    angle = np.arccos(dot)
    k = np.asarray(k, float)
    k = k[..., None] if k.ndim == a.ndim - 1 and k.ndim > 0 else k
    s = np.sin(angle)
    near = s < 1e-5
    s = np.where(near, 1, s)
    wa = np.where(near, 1 - k, np.sin((1 - k) * angle) / s)
    wb = np.where(near, k, np.sin(k * angle) / s)
    q = wa * a + wb * b
    return q / np.linalg.norm(q, axis=-1, keepdims=True)


def of_axes(x, y, z):
    """The turn whose columns are the axes x, y and z."""
    m = np.stack([x, y, z], -1)
    q = np.empty(m.shape[:-2] + (4,))
    t = m[..., 0, 0] + m[..., 1, 1] + m[..., 2, 2]
    c = np.stack([t, m[..., 0, 0], m[..., 1, 1], m[..., 2, 2]], -1)
    best = np.argmax(c, -1)
    for k in range(4):
        at = best == k
        if not np.any(at):
            continue
        n = m[at]
        if k == 0:
            s = np.sqrt(1 + n[:, 0, 0] + n[:, 1, 1] + n[:, 2, 2]) * 2
            q[at] = np.stack([(n[:, 2, 1] - n[:, 1, 2]) / s, (n[:, 0, 2] - n[:, 2, 0]) / s,
                              (n[:, 1, 0] - n[:, 0, 1]) / s, s / 4], -1)
        else:
            i = k - 1
            j, l = (i + 1) % 3, (i + 2) % 3
            s = np.sqrt(1 + n[:, i, i] - n[:, j, j] - n[:, l, l]) * 2
            r = np.empty((len(n), 4))
            r[:, i] = s / 4
            r[:, j] = (n[:, j, i] + n[:, i, j]) / s
            r[:, l] = (n[:, l, i] + n[:, i, l]) / s
            r[:, 3] = (n[:, l, j] - n[:, j, l]) / s
            q[at] = r
    return q


def aimed(direction, pole):
    """The frame of a limb: its first axis along it, its second the way its
    joint bends out."""
    a = unit(direction)
    b = unit(pole - np.sum(pole * a, -1, keepdims=True) * a)
    return of_axes(a, b, np.cross(a, b))


# ---- the mannequin at rest, arms out to the sides ------------------------

J = {
    "hips": (0, 0.001, 0.932), "spine1": (0, -0.016, 1.051), "spine2": (0, 0.0, 1.174),
    "chest": (0, -0.005, 1.315), "neck": (0, -0.011, 1.488), "head": (0, 0.005, 1.569),
    "clavL": (-0.019, 0.071, 1.458), "armL": (-0.192, -0.065, 1.441),
    "elbowL": (-0.466, -0.07, 1.441), "handL": (-0.739, -0.065, 1.441),
    "thighL": (-0.089, 0.001, 0.932), "kneeL": (-0.089, -0.001, 0.532),
    "footL": (-0.089, -0.036, 0.104),
}
J = {k: np.array(v, float) for k, v in J.items()}
for name in [n for n in J if n.endswith("L")]:
    J[name[:-1] + "R"] = J[name] * np.array([-1.0, 1.0, 1.0])

ANKLE = J["footL"][2]
UPPER, FORE = (np.linalg.norm(J["elbowL"] - J["armL"]), np.linalg.norm(J["handL"] - J["elbowL"]))
THIGH, SHIN = (np.linalg.norm(J["kneeL"] - J["thighL"]), np.linalg.norm(J["footL"] - J["kneeL"]))
ARM, LEG = UPPER + FORE, THIGH + SHIN
# From the hip joints down to what sits on a seat, from their middle back
# to what leans on a wall, from the chest joint back to the same, and from
# a knee to the ground it kneels on.
SEAT, BACK, CHEST_BACK, KNEE = 0.095, 0.135, 0.125, 0.055
STAND = J["hips"][2]


def hand_axes(fingers, palm):
    """A hand's turn from where its fingers point and where its palm faces."""
    f = unit(fingers)
    p = unit(palm - np.sum(palm * f, -1, keepdims=True) * f)
    return of_axes(f, p, np.cross(f, p))


def rest_hand(side):
    return hand_axes(np.array([[sign(side), 0, 0]]), np.array([[0.0, 0, -1]]))


def bent(bone, way, pole):
    """`aimed` for a bone of a limb that reaches along `way` and bends out
    toward `pole`. The axis it bends about stays the same however far the
    limb folds, where `pole` itself can lie along a bone."""
    return aimed(bone, np.cross(np.cross(way, pole), bone))


def ik(root, target, pole, a, b):
    """Two bones from `root` to `target`: the middle joint, the end, and by
    how many metres the target was out of reach."""
    to = target - root
    far = np.linalg.norm(to, axis=-1, keepdims=True)
    d = np.clip(far, abs(a - b) + 1e-3, (a + b) * 0.9995)
    way = to / np.maximum(far, 1e-9)
    out = unit(pole - np.sum(pole * way, -1, keepdims=True) * way)
    cos = (a * a + d * d - b * b) / (2 * a * d)
    middle = root + way * a * cos + out * a * np.sqrt(np.maximum(0, 1 - cos * cos))
    return middle, root + way * d, (far - d)[..., 0]


class Body:
    """The joints' places and turns (from rest) of every frame."""

    def __init__(self):
        self.at, self.turn = {}, {}
        self.short = {}

    def frame(self, joint):
        return self.at[joint], self.turn[joint]


def torso(hips, hips_turn, chest_turn, head_turn, shrug):
    """The hips, spine, head and shoulders. `shrug` is, for each side, how
    many degrees the shoulder is up and forward."""
    body = Body()
    body.at["hips"], body.turn["hips"] = hips, hips_turn
    at = hips
    before, turn = "hips", hips_turn
    for joint, share in (("spine1", 0.3), ("spine2", 0.7), ("chest", 1.0)):
        at = at + rot(turn, J[joint] - J[before])
        turn = slerp(hips_turn, chest_turn, share)
        body.at[joint], body.turn[joint] = at, turn
        before = joint
    neck = at + rot(turn, J["neck"] - J["chest"])
    neck_turn = slerp(chest_turn, head_turn, 0.45)
    body.at["neck"], body.turn["neck"] = neck, neck_turn
    body.at["head"] = neck + rot(neck_turn, J["head"] - J["neck"])
    body.turn["head"] = head_turn
    for side in SIDES:
        s = sign(side)
        up, forward = shrug[side][:, 0], shrug[side][:, 1]
        clav = mul(chest_turn, mul(about((0, 1, 0), -s * up), about((0, 0, 1), s * forward)))
        root = at + rot(chest_turn, J["clav" + side] - J["chest"])
        body.at["clav" + side], body.turn["clav" + side] = root, clav
        body.at["arm" + side] = root + rot(clav, J["arm" + side] - J["clav" + side])
        body.at["thigh" + side] = hips + rot(hips_turn, J["thigh" + side] - J["hips"])
    return body


def legs(body, feet, knees):
    """`feet[side]` is the ankle's place and the foot's turn, `knees[side]`
    the way the knee points."""
    for side in SIDES:
        place, turn = feet[side]
        knee, foot, short = ik(body.at["thigh" + side], place, knees[side], THIGH, SHIN)
        ahead = np.array([[0.0, 1.0, 0.0]])
        for joint, start, end in (("thigh", body.at["thigh" + side], knee), ("knee", knee, foot)):
            child = {"thigh": "knee", "knee": "foot"}[joint] + side
            rest = aimed((J[child] - J[joint + side])[None], ahead)
            body.turn[joint + side] = mul(bent(end - start, foot - body.at["thigh" + side], knees[side]), conj(rest))
        body.at["knee" + side], body.at["foot" + side] = knee, foot
        body.turn["foot" + side] = turn
        body.short["foot" + side] = short


def arm(body, side, place, turn, pole):
    """The arm to the wrist's `place`, the hand's `turn` (`hand_axes`) and
    the way the elbow points."""
    elbow, hand, short = ik(body.at["arm" + side], place, pole, UPPER, FORE)
    back = np.array([[0.0, -1.0, 0.0]])
    along = np.array([[sign(side), 0.0, 0.0]])
    rest = conj(aimed(along, back))
    way = hand - body.at["arm" + side]
    body.turn["arm" + side] = mul(bent(elbow - body.at["arm" + side], way, pole), rest)
    body.turn["elbow" + side] = mul(bent(hand - elbow, way, pole), rest)
    body.at["elbow" + side], body.at["hand" + side] = elbow, hand
    body.turn["hand" + side] = mul(turn, conj(rest_hand(side)))
    body.short["hand" + side] = short
