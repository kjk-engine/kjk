"""Fits the skin of the bodies to bones that are driven while the body moves.

A retail skeleton has one bone per limb. A clip puts the whole twist of an arm into the elbow and the wrist, and a point
between two bones cuts the corner when the joint bends. So limbs collapsed: up to 86% in the clips of KOTOR 1.

`DRIVEN` are extra bones that no clip moves. The crate `body_motion` (`drive.rs`) places them in every frame from the
bones around them: some take a part of the twist along a limb, some take half of the bend of a joint, and one per finger
bends its last joint. Without the crate they ride on their parent, and the skin looks as it did before.

`fit` finds the weights. MHR's own rig moves the skin well: it spreads the twist over many joints and adds corrections
learned from scans of people. The fit poses MHR's rig in some hundred moments of real clips and searches for the
weights of our bones that come nearest to it. A point follows at most four bones.

Everything here is in MHR's space (x left, y up, z ahead, metres) and in the pose of the mesh.
"""
from __future__ import annotations

import json
import zipfile
from pathlib import Path

import numpy as np
from scipy import sparse

FINGERS = ("thumb", "afngr", "bfngr", "cfngr", "dfngr")
MHR_FINGERS = ("thumb", "index", "middle", "ring", "pinky")
# How much the last joint of a finger bends for one degree of the joint before it, as `drive.rs` has it.
LAST_BEND = 0.55
# How much the bone in the palm that carries the little finger bends for one degree of the finger's first joint. The palm
# cups that much as the hand closes.
CUP = 0.12

# Each driven bone (without its side): the bone that carries it, and the joint it turns about.
DRIVEN = {
    "hlp_shoulder_g": ("bicep_g", "bicep_g"),  # half of the shoulder's bend, none of its twist
    "hlp_upper0_g": ("bicep_g", "bicep_g"),  # the upper arm without its twist
    "hlp_upper1_g": ("bicep_g", "bicep_g"),  # with a third of its twist
    "hlp_upper2_g": ("bicep_g", "bicep_g"),  # with two thirds
    "hlp_elbow_g": ("bicepl_g", "forearm_g"),  # half of the elbow's bend
    "hlp_fore0_g": ("forearm_g", "forearm_g"),  # the forearm without the twist that it has against the upper arm
    "hlp_fore1_g": ("forearm_g", "forearm_g"),  # with a third of the twist between the upper arm and the hand
    "hlp_fore2_g": ("forearm_g", "forearm_g"),  # with two thirds
    "hlp_fore3_g": ("forearm_g", "forearm_g"),  # with all of it
    "hlp_wrist_g": ("forearm_g", "hand_g"),  # half of the wrist's bend, with all of the twist
    "hlp_hip_g": ("thigh_g", "thigh_g"),  # half of the hip's bend, none of its twist
    "hlp_thigh0_g": ("thigh_g", "thigh_g"),  # the thigh without its twist
    "hlp_thigh1_g": ("thigh_g", "thigh_g"),  # with half of it
    "hlp_knee_g": ("thigh_g", "shin_g"),  # half of the knee's bend
    "hlp_shin1_g": ("shin_g", "shin_g"),  # the shin with the twist of the foot
    **{f"hlp_finger{i}_g": (f"{f}t_g", f"{f}t_g") for i, f in enumerate(FINGERS)},  # the last joint of each finger
}
# Three more nodes hang under each arm and carry no skin. Each holds the way from the mesh's pose to the rest pose of
# the skeleton, so that `drive.rs` can measure a bend from the pose of the mesh.
POSE_NODES = {"hlp_meshu_g": "bicepl_g", "hlp_meshf_g": "forearm_g", "hlp_meshh_g": "hand_g"}

TO_MHR = np.array([[-1.0, 0, 0], [0, 0, 1.0], [0, 1.0, 0]])  # from the game's axes


def quat_matrix(q: np.ndarray) -> np.ndarray:
    x, y, z, w = np.moveaxis(q, -1, 0)
    return np.stack([
        np.stack([1 - 2 * (y * y + z * z), 2 * (x * y - z * w), 2 * (x * z + y * w)], -1),
        np.stack([2 * (x * y + z * w), 1 - 2 * (x * x + z * z), 2 * (y * z - x * w)], -1),
        np.stack([2 * (x * z - y * w), 2 * (y * z + x * w), 1 - 2 * (x * x + y * y)], -1),
    ], -2)


def matrix_quat(m: np.ndarray) -> np.ndarray:
    """(..., 3, 3) to (..., 4), x y z w, with w >= 0."""
    t = np.stack([m[..., 0, 0] - m[..., 1, 1] - m[..., 2, 2], m[..., 1, 1] - m[..., 0, 0] - m[..., 2, 2],
                  m[..., 2, 2] - m[..., 0, 0] - m[..., 1, 1], np.trace(m, axis1=-2, axis2=-1)], -1)
    k = t.argmax(-1)
    a = np.empty(m.shape[:-2] + (4, 4))
    x, y, z = m[..., 2, 1] - m[..., 1, 2], m[..., 0, 2] - m[..., 2, 0], m[..., 1, 0] - m[..., 0, 1]
    xy, xz, yz = m[..., 0, 1] + m[..., 1, 0], m[..., 0, 2] + m[..., 2, 0], m[..., 1, 2] + m[..., 2, 1]
    a[..., 0, :] = np.stack([1 + t[..., 0], xy, xz, x], -1)
    a[..., 1, :] = np.stack([xy, 1 + t[..., 1], yz, y], -1)
    a[..., 2, :] = np.stack([xz, yz, 1 + t[..., 2], z], -1)
    a[..., 3, :] = np.stack([x, y, z, 1 + t[..., 3]], -1)
    q = np.take_along_axis(a, k[..., None, None], -2)[..., 0, :]
    q /= np.linalg.norm(q, axis=-1, keepdims=True)
    return np.where(q[..., 3:] < 0, -q, q)


def multiply(a: np.ndarray, b: np.ndarray) -> np.ndarray:
    av, aw, bv, bw = a[..., :3], a[..., 3:], b[..., :3], b[..., 3:]
    return np.concatenate([aw * bv + bw * av + np.cross(av, bv), aw * bw - (av * bv).sum(-1, keepdims=True)], -1)


def split(r: np.ndarray, axis: np.ndarray) -> tuple[np.ndarray, np.ndarray]:
    """A turn (matrices) as a bend of `axis` (quaternion) after a twist about it (radians, -pi to pi)."""
    q = matrix_quat(r)
    twist = 2.0 * np.arctan2(q[..., :3] @ axis, q[..., 3])
    twist = (twist + np.pi) % (2 * np.pi) - np.pi
    back = np.concatenate([-np.sin(twist / 2)[..., None] * axis, np.cos(twist / 2)[..., None]], -1)
    return multiply(q, back), twist


def about(axis: np.ndarray, angle: np.ndarray) -> np.ndarray:
    return quat_matrix(np.concatenate([np.sin(angle / 2)[..., None] * axis, np.cos(angle / 2)[..., None]], -1))


def half(q: np.ndarray, share: float = 0.5) -> np.ndarray:
    q = np.where(q[..., 3:] < 0, -q, q)
    angle = 2 * np.arccos(np.clip(q[..., 3], -1, 1))
    axis = q[..., :3] / np.maximum(np.linalg.norm(q[..., :3], axis=-1, keepdims=True), 1e-9)
    return quat_matrix(np.concatenate([np.sin(share * angle / 2)[..., None] * axis, np.cos(share * angle / 2)[..., None]], -1))


class Rig:
    """The skin transforms (turn and shift) of the clips' bones, and of the driven ones, in some moments.

    `rest` holds the turns of the clips' bones in the rest pose of the skeleton. A finger's last joint bends from there.
    """

    def __init__(self, places: dict[str, np.ndarray], turn: dict[str, np.ndarray], shift: dict[str, np.ndarray], rest: dict[str, np.ndarray]):
        self.at, self.turn, self.shift, self.rest = places, dict(turn), dict(shift), rest
        self.bend: dict[str, np.ndarray] = {}
        self.twist: dict[str, np.ndarray] = {}
        for s in "lr":
            self._drive(s)

    def _axis(self, a: str, b: str) -> np.ndarray:
        d = self.at[b] - self.at[a]
        return d / np.linalg.norm(d)

    def _put(self, name: str, turn: np.ndarray, joint: str, like: str):
        """A bone that turns by `turn` about `joint`, which is where the bone `like` has it."""
        p = self.at[joint]
        self.turn[name] = turn
        self.shift[name] = np.einsum("kij,j->ki", self.turn[like] - turn, p) + self.shift[like]

    def _drive(self, s: str):
        S = self.turn

        def parts(name: str, joint: str, under: str, axis: np.ndarray):
            q, twist = split(np.swapaxes(S[under], 1, 2) @ S[s + joint], axis)
            self.bend[s + name], self.twist[s + name] = q, twist
            return q, twist

        upper, fore = self._axis(s + "bicep_g", s + "forearm_g"), self._axis(s + "forearm_g", s + "hand_g")
        bend, twist = parts("shoulder", "bicepl_g", s + "collar_g", upper)
        arm = S[s + "collar_g"] @ quat_matrix(bend)
        self._put(s + "hlp_shoulder_g", S[s + "collar_g"] @ half(bend), s + "bicep_g", s + "bicep_g")
        for i in range(3):
            self._put(s + f"hlp_upper{i}_g", arm @ about(upper, twist * i / 3), s + "bicep_g", s + "bicep_g")
        bend, at_elbow = parts("elbow", "forearm_g", s + "bicepl_g", fore)
        self._put(s + "hlp_elbow_g", S[s + "bicepl_g"] @ half(bend), s + "forearm_g", s + "forearm_g")
        low = S[s + "bicepl_g"] @ quat_matrix(bend)
        bend, at_wrist = parts("wrist", "hand_g", s + "forearm_g", fore)
        # Both together may be more than half a turn, and the short way round is the one that skin takes.
        whole = (at_elbow + at_wrist + np.pi) % (2 * np.pi) - np.pi
        self.twist[s + "fore"] = whole
        self.low = getattr(self, "low", {}) | {s: low}
        for i in range(4):
            self._put(s + f"hlp_fore{i}_g", low @ about(fore, whole * i / 3), s + "forearm_g", s + "forearm_g")
        # The hand's bend happens after the twist, so it is taken against the forearm that has all of it.
        q = matrix_quat(np.swapaxes(S[s + "hlp_fore3_g"], 1, 2) @ S[s + "hand_g"])
        self.bend[s + "wrist"] = q
        self._put(s + "hlp_wrist_g", S[s + "hlp_fore3_g"] @ half(q), s + "hand_g", s + "hand_g")

        thigh, shin = self._axis(s + "thigh_g", s + "shin_g"), self._axis(s + "shin_g", s + "foot_g")
        bend, twist = parts("hip", "thigh_g", "pelvis_g", thigh)
        leg = S["pelvis_g"] @ quat_matrix(bend)
        self._put(s + "hlp_hip_g", S["pelvis_g"] @ half(bend), s + "thigh_g", s + "thigh_g")
        self._put(s + "hlp_thigh0_g", leg, s + "thigh_g", s + "thigh_g")
        self._put(s + "hlp_thigh1_g", leg @ about(thigh, 0.5 * twist), s + "thigh_g", s + "thigh_g")
        q = matrix_quat(np.swapaxes(S[s + "thigh_g"], 1, 2) @ S[s + "shin_g"])
        self.bend[s + "knee"] = q
        self._put(s + "hlp_knee_g", S[s + "thigh_g"] @ half(q), s + "shin_g", s + "shin_g")
        _, twist = parts("ankle", "foot_g", s + "shin_g", shin)
        self._put(s + "hlp_shin1_g", S[s + "shin_g"] @ about(shin, twist), s + "shin_g", s + "shin_g")
        for i, f in enumerate(FINGERS):
            low, high = (S[f"{s}{f}{j}_g"] @ self.rest[f"{s}{f}{j}_g"].T for j in "bt")
            q = matrix_quat(np.swapaxes(low, 1, 2) @ high)
            self._put(f"{s}hlp_finger{i}_g", high @ half(q, LAST_BEND) @ self.rest[f"{s}{f}t_g"], f"{s}{f}d", f"{s}{f}t_g")


def places(glb_bones: list[str], joints: np.ndarray) -> dict[str, np.ndarray]:
    """Where every joint is, by the retail name of its bone. `lafngrd` is the last joint of a finger."""
    at = {name: joints[i] for i, name in enumerate(glb_bones)}
    for s in "lr":
        for mine, his in zip(FINGERS, MHR_FINGERS):
            for joint, name in zip("btd", (f"{s}{mine}b_g", f"{s}{mine}t_g", f"{s}{mine}d")):
                at[name] = at[f"{s}{his}_{joint}_g"]
    return at


def own_weights(glb_bones: list[str], glb_idx: np.ndarray, glb_w: np.ndarray, mhr: Path) -> tuple[list[str], np.ndarray]:
    """MHR's bones and their weights (points, bones), with the bone in the palm that carries the little finger.

    The exported mesh counts that bone (`pinky0`) as part of the finger. The heel of the palm then turned with the finger
    and came out inside out as the hand closed. Here it is a bone of its own, `lpinky_m_g`.
    """
    W = np.zeros((len(glb_idx), len(glb_bones) + 2))
    np.add.at(W, (np.arange(len(W))[:, None], glb_idx), glb_w)
    W /= W.sum(1, keepdims=True)
    names = [str(n) for n in np.load(mhr / "rig.npz", allow_pickle=True)["joint_names"]]
    skin = np.load(mhr / "lod1.npz")
    full = np.zeros((len(W), len(names)))
    np.add.at(full, (np.arange(len(W))[:, None], skin["skin_indices"]), skin["skin_weights"])
    for k, s in enumerate("lr"):
        palm, finger = full[:, names.index(f"{s}_pinky0")], full[:, names.index(f"{s}_pinky1")]
        share = np.divide(palm, palm + finger, out=np.zeros(len(W)), where=palm + finger > 1e-6)
        base = glb_bones.index(f"{s}pinky_b_g")
        W[:, len(glb_bones) + k] = W[:, base] * share
        W[:, base] *= 1.0 - share
    return [*glb_bones, "lpinky_m_g", "rpinky_m_g"], W


def rest_frames(at: dict[str, np.ndarray], moves: dict[str, np.ndarray]) -> dict[str, tuple[str, np.ndarray, np.ndarray]]:
    """The rest of the driven bones and of the pose nodes: carrier, place in the model, and way from the mesh's pose.

    `moves` holds the way from the mesh's pose to the rest pose for the bones that have one, in the axes of glTF. So
    are the results. The axes of a driven bone are those of the mesh, which makes its bind matrix a plain shift.
    """
    axes = np.diag([-1.0, 1.0, -1.0])  # from MHR's space to glTF's, and back
    turn, shift = {}, {}
    names = ["pelvis_g", "torso_g", "torsoupr_g"] + [
        s + b for s in "lr" for b in ["collar_g", "bicep_g", "bicepl_g", "forearm_g", "hand_g", "thigh_g", "shin_g", "foot_g"]
        + [f + j for f in FINGERS for j in ("b_g", "t_g")]
    ]
    for name in names:
        move = moves.get(name, np.eye(4))
        turn[name], shift[name] = (axes @ move[:3, :3] @ axes)[None], (axes @ move[:3, 3])[None]
    rig = Rig(at, turn, shift, {n: t[0] for n, t in turn.items()})
    frames = {}
    for s in "lr":
        for bone, (carrier, joint) in DRIVEN.items():
            pivot = at[f"{s}{joint[:-3]}d" if bone.startswith("hlp_finger") else s + joint]
            way = np.eye(4)
            way[:3, :3], way[:3, 3] = axes @ rig.turn[s + bone][0] @ axes, axes @ rig.shift[s + bone][0]
            frame = way.copy()
            frame[:3, 3] = way[:3, :3] @ (axes @ pivot) + way[:3, 3]
            frames[s + bone] = (s + carrier, frame, way)
        for node, bone in POSE_NODES.items():
            frame = moves[s + bone].copy()
            frame[:3, 3] = frame[:3, :3] @ (axes @ at[s + {"bicepl_g": "bicep_g"}.get(bone, bone)]) + frame[:3, 3]
            frames[s + node] = (s + bone, frame, moves[s + bone])
    return frames


def load_poses(files: list[Path]) -> tuple[list[str], np.ndarray, np.ndarray, np.ndarray]:
    """The skin transforms of every bone in every moment, in MHR's space, and the turns of the rest pose."""
    turns, shifts, names, rest = [], [], None, None
    for file in files:
        t = json.loads(file.read_text())
        keep = [i for i, b in enumerate(t["binds"]) if b is not None]
        names = [t["names"][i] for i in keep]
        binds = np.array([t["binds"][i] for i in keep]).reshape(-1, 4, 3)
        turn_b, at_b = np.swapaxes(binds[:, :3], 1, 2), binds[:, 3]
        m = np.array(t["moments"])[:, keep]
        r = quat_matrix(m[..., 3:])
        turn = r @ turn_b
        shift = np.einsum("knij,nj->kni", r, at_b) + m[..., :3]
        turns.append(TO_MHR @ turn @ TO_MHR.T)
        shifts.append(shift @ TO_MHR.T)
        rest = TO_MHR @ quat_matrix(np.array(t["rest"])[keep, 3:]) @ turn_b @ TO_MHR.T
    return names, np.concatenate(turns), np.concatenate(shifts), rest


def choose(features: np.ndarray, spread: int, usual: int, seed: int = 7) -> np.ndarray:
    """`spread` moments that lie far apart, and `usual` ones at random."""
    rng = np.random.default_rng(seed)
    picked = [int(rng.integers(len(features)))]
    far = np.linalg.norm(features - features[picked[0]], axis=1)
    for _ in range(spread - 1):
        picked.append(int(far.argmax()))
        far = np.minimum(far, np.linalg.norm(features - features[picked[-1]], axis=1))
    rest = np.setdiff1d(np.arange(len(features)), picked)
    return np.concatenate([picked, rng.choice(rest, usual, replace=False)])


def corrections(mhr: Path, rig: Rig, count: int) -> np.ndarray:
    """MHR's own movement of every point before the bones move it, by moment (moments, points, 3), in metres."""
    data = np.load(mhr / "rig.npz", allow_pickle=True)
    names = [str(n) for n in data["joint_names"]]
    rest = [np.eye(3)] * len(names)
    for i in range(len(names)):
        p = int(data["joint_parents"][i])
        rest[i] = (rest[p] if p >= 0 else np.eye(3)) @ quat_matrix(data["joint_prerotations"][i].astype(np.float64))
    read = np.zeros((count, 750), np.float32)

    def tell(joint: str, turn: np.ndarray):
        """`turn` is the joint's turn against its parent, along MHR's axes."""
        j = names.index(joint)
        own = rest[j].T @ turn @ rest[j]
        at = (j - 2) * 6
        read[:, at:at + 3] = own[:, :, 0] - [1, 0, 0]
        read[:, at + 3:at + 6] = own[:, :, 1] - [0, 1, 0]

    S = rig.turn
    for s in "lr":
        upper, fore = rig._axis(s + "bicep_g", s + "forearm_g"), rig._axis(s + "forearm_g", s + "hand_g")
        thigh, shin = rig._axis(s + "thigh_g", s + "shin_g"), rig._axis(s + "shin_g", s + "foot_g")
        under = lambda a, b: np.swapaxes(S[a], 1, 2) @ S[b]
        tell(f"{s}_uparm", under(s + "collar_g", s + "bicepl_g"))
        for i in range(4):
            tell(f"{s}_uparm_twist{i}_proc", about(upper, -(1 - i / 4) * rig.twist[s + "shoulder"]))
        tell(f"{s}_lowarm", np.swapaxes(S[s + "bicepl_g"], 1, 2) @ rig.low[s])
        for i in range(1, 5):
            tell(f"{s}_lowarm_twist{i}_proc", about(fore, i / 5 * rig.twist[s + "fore"]))
        tell(f"{s}_wrist_twist", about(fore, rig.twist[s + "fore"]))
        tell(f"{s}_wrist", quat_matrix(rig.bend[s + "wrist"]))
        for i, (mine, his) in enumerate(zip(FINGERS, MHR_FINGERS)):
            first = 1 if his != "thumb" else 1
            tell(f"{s}_{his}{first}", under(s + "hand_g", f"{s}{mine}b_g"))
            tell(f"{s}_{his}{first + 1}", under(f"{s}{mine}b_g", f"{s}{mine}t_g"))
            tell(f"{s}_{his}{first + 2}", under(f"{s}{mine}t_g", f"{s}hlp_finger{i}_g"))
        tell(f"{s}_upleg", under("pelvis_g", s + "thigh_g"))
        for i in range(4):
            tell(f"{s}_upleg_twist{i}_proc", about(thigh, -(1 - i / 4) * rig.twist[s + "hip"]))
        tell(f"{s}_lowleg", under(s + "thigh_g", s + "shin_g"))
        tell(f"{s}_foot", under(s + "shin_g", s + "foot_g"))
        for i in range(1, 5):
            tell(f"{s}_lowleg_twist{i}_proc", about(shin, i / 5 * rig.twist[s + "ankle"]))
    row, col = data["0.sparse_indices"]
    active = np.zeros((count, 3000), np.float32)
    np.add.at(active.T, row, data["0.sparse_weight"][:, None] * read.T[col])
    active = np.maximum(active, 0.0)
    with zipfile.ZipFile(mhr / "lod1.npz") as z, z.open("corrective_blendshapes.npy") as h:
        np.lib.format.read_magic(h)
        (shapes, points, _), _, kind = np.lib.format.read_array_header_1_0(h)
        total = np.zeros((count, points * 3), np.float32)
        for start in range(0, shapes, 100):
            n = min(100, shapes - start)
            block = np.frombuffer(h.read(points * 12 * n), kind).reshape(n, -1)
            total += active[:, start:start + n] @ block
    return total.reshape(count, points, 3) / 100.0


def target_bones(glb_bones: list[str], rig: Rig) -> tuple[np.ndarray, np.ndarray]:
    """The transforms of MHR's own bones (`glb_bones`) in every moment: (moments, bones, 3, 3) and (.., 3)."""
    count = len(rig.turn["pelvis_g"])
    S, T = rig.turn, rig.shift
    turn = np.zeros((count, len(glb_bones), 3, 3))
    shift = np.zeros((count, len(glb_bones), 3))
    extra = Rig.__new__(Rig)
    extra.at, extra.turn, extra.shift = rig.at, S, T

    def put(i: int, name: str):
        turn[:, i], shift[:, i] = S[name], T[name]

    for i, name in enumerate(glb_bones):
        s = name[0]
        body = name[1:]
        if name in ("pelvis_g", "torso_g", "torsoupr_g"):
            put(i, name)
        elif name.startswith(("neck", "head", "f_jaw", "hturn")):
            put(i, "torsoupr_g")
        elif body in ("collar_g", "hand_g", "foot_g", "shin_g"):
            put(i, name)
        elif body == "toe_g":
            put(i, s + "foot_g")
        elif body.startswith("bicep"):
            share = float(body[8]) / 4 if "_tw" in body else 1.0
            axis = rig._axis(s + "bicep_g", s + "forearm_g")
            extra._put("x", S[s + "hlp_upper0_g"] @ about(axis, share * rig.twist[s + "shoulder"]), s + "bicep_g", s + "bicep_g")
            put(i, "x")
        elif body.startswith("forearm"):
            share = float(body[10]) / 5 if "_tw" in body else 0.0
            axis = rig._axis(s + "forearm_g", s + "hand_g")
            extra._put("x", S[s + "hlp_fore0_g"] @ about(axis, share * rig.twist[s + "fore"]), s + "forearm_g", s + "forearm_g")
            put(i, "x")
        elif body.startswith("thigh"):
            share = {"1": 0.09, "2": 0.35, "3": 0.66}[body[8]] if "_tw" in body else 1.0
            axis = rig._axis(s + "thigh_g", s + "shin_g")
            extra._put("x", S[s + "hlp_thigh0_g"] @ about(axis, share * rig.twist[s + "hip"]), s + "thigh_g", s + "thigh_g")
            put(i, "x")
        elif body.startswith("shin_tw"):
            axis = rig._axis(s + "shin_g", s + "foot_g")
            extra._put("x", S[s + "shin_g"] @ about(axis, float(body[7]) / 5 * rig.twist[s + "ankle"]), s + "shin_g", s + "shin_g")
            put(i, "x")
        elif body == "pinky_m_g":
            first = matrix_quat(np.swapaxes(S[s + "hand_g"], 1, 2) @ S[s + "dfngrb_g"])
            extra.at["x"] = rig.at[s + "hand_g"] + 0.25 * (rig.at[s + "dfngrb_g"] - rig.at[s + "hand_g"])
            extra._put("x", S[s + "hand_g"] @ half(first, CUP), "x", s + "hand_g")
            extra.at.pop("x")
            put(i, "x")
        else:
            finger, joint = body.split("_")[:2]
            k = MHR_FINGERS.index(finger)
            put(i, f"{s}hlp_finger{k}_g" if joint == "d" else f"{s}{FINGERS[k]}{joint}_g")
    S.pop("x", None), T.pop("x", None)
    return turn, shift


# The bones that may move the skin where MHR's bone on the left moves it.
MAY = {
    "pelvis_g": ["pelvis_g", "torso_g", "@hlp_hip_g"],
    "torso_g": ["torso_g", "pelvis_g", "torsoupr_g"],
    "torsoupr_g": ["torsoupr_g", "torso_g"],
    "collar_g": ["collar_g", "torsoupr_g", "hlp_shoulder_g"],
    "bicep_tw0_g": ["hlp_shoulder_g", "hlp_upper0_g", "collar_g", "torsoupr_g"],
    "bicep_tw1_g": ["hlp_upper1_g", "hlp_upper0_g", "hlp_shoulder_g"],
    "bicep_tw2_g": ["hlp_upper1_g", "hlp_upper2_g", "bicepl_g"],
    "bicep_tw3_g": ["hlp_upper2_g", "bicepl_g"],
    "bicep_g": ["bicepl_g", "hlp_elbow_g"],
    "forearm_g": ["hlp_fore0_g", "hlp_elbow_g", "bicepl_g"],
    "forearm_tw1_g": ["hlp_fore0_g", "hlp_fore1_g", "hlp_elbow_g"],
    "forearm_tw2_g": ["hlp_fore1_g", "hlp_fore0_g", "hlp_fore2_g"],
    "forearm_tw3_g": ["hlp_fore2_g", "hlp_fore1_g"],
    "forearm_tw4_g": ["hlp_fore2_g", "hlp_fore3_g"],
    "forearm_tw5_g": ["hlp_fore3_g", "hlp_wrist_g", "hand_g"],
    "hand_g": ["hand_g", "hlp_wrist_g"],
    "thigh_tw1_g": ["hlp_thigh0_g", "hlp_hip_g", "=pelvis_g", "hlp_thigh1_g"],
    "thigh_tw2_g": ["hlp_thigh1_g", "hlp_thigh0_g", "thigh_g"],
    "thigh_tw3_g": ["thigh_g", "hlp_thigh1_g"],
    "thigh_g": ["thigh_g", "hlp_knee_g"],
    "shin_g": ["shin_g", "hlp_knee_g"],
    "shin_tw1_g": ["shin_g", "hlp_shin1_g"],
    "shin_tw2_g": ["shin_g", "hlp_shin1_g"],
    "shin_tw3_g": ["hlp_shin1_g", "shin_g"],
    "shin_tw4_g": ["hlp_shin1_g", "shin_g"],
    "foot_g": ["foot_g", "hlp_shin1_g"],
    "toe_g": ["foot_g"],
}


def candidates(name: str) -> list[str]:
    if name in ("pelvis_g", "torso_g", "torsoupr_g"):
        return [n for m in MAY[name] for n in (["l" + m[1:], "r" + m[1:]] if m[0] == "@" else [m])]
    if name.startswith(("neck", "head", "f_jaw", "hturn")):
        return ["torsoupr_g"]
    s, body = name[0], name[1:]
    if body in MAY:
        return [n[1:] if n[0] == "=" else n if n == "torsoupr_g" else s + n for n in MAY[body]]
    if body == "pinky_m_g":
        return [s + "hand_g", s + "dfngrb_g"]
    finger, joint = body.split("_")[:2]
    k = MHR_FINGERS.index(finger)
    chain = [s + "hand_g", f"{s}{FINGERS[k]}b_g", f"{s}{FINGERS[k]}t_g", f"{s}hlp_finger{k}_g"]
    at = "btd".index(joint) + 1
    return [chain[at], chain[at - 1]]


def simplex(w: np.ndarray, may: np.ndarray) -> np.ndarray:
    """The nearest weights that are not negative, add up to one and use only the bones that a point may follow."""
    x = np.where(may, w, -1e9)
    order = -np.sort(-x, axis=1)
    total = np.cumsum(np.where(order > -1e8, order, 0.0), axis=1) - 1.0
    k = np.arange(1, x.shape[1] + 1)
    ok = (order - total / k > 0) & (order > -1e8)
    last = ok.shape[1] - 1 - np.argmax(ok[:, ::-1], axis=1)
    theta = total[np.arange(len(x)), last] / (last + 1)
    return np.where(may, np.maximum(x - theta[:, None], 0.0), 0.0)


def shared(W: np.ndarray, near, rounds: int = 3, steep: float = 3.0) -> np.ndarray:
    """The most that each bone may count at each point (points, bones), so that four bones are enough.

    These are the four that count most in the neighbourhood (`near`, the mean over the neighbours). A bone that comes
    close to being the fifth fades out, and another one can take over without a step in the skin.
    """
    for _ in range(rounds):
        W = 0.5 * W + 0.5 * (near @ W)
    fifth = np.partition(W, -5, axis=1)[:, -5:-4]
    most = np.where(W > fifth, np.clip(steep * (W - fifth), 0.0, 1.0), 0.0)
    most[np.arange(len(W)), W.argmax(1)] = 1.0
    return most


def capped(w: np.ndarray, most: np.ndarray) -> np.ndarray:
    """The nearest weights that are not negative, add up to one and stay under `most`, which adds up to one at least."""
    low, high = (w - most).min(1) - 1.0, w.max(1)
    for _ in range(40):
        middle = 0.5 * (low + high)
        big = np.clip(w - middle[:, None], 0.0, most).sum(1) > 1.0
        low, high = np.where(big, middle, low), np.where(big, high, middle)
    x = np.clip(w - (0.5 * (low + high))[:, None], 0.0, most)
    return x / x.sum(1, keepdims=True)


def turned_over(X: np.ndarray, V: np.ndarray, faces: np.ndarray, turn: np.ndarray) -> np.ndarray:
    """Which triangles of the poses `X` show their inside (moments, triangles). `turn` holds the turn of every point."""
    normal = lambda P: np.cross(P[..., faces[:, 1], :] - P[..., faces[:, 0], :], P[..., faces[:, 2], :] - P[..., faces[:, 0], :])
    out = np.zeros((len(X), len(faces)), bool)
    rest = normal(V)
    for k in range(len(X)):
        out[k] = np.einsum("fi,fij,fj->f", normal(X[k]), turn[k][faces].mean(1), rest) < 0.0
    return out


def smooth_folds(X: np.ndarray, V: np.ndarray, faces: np.ndarray, turn: np.ndarray, rounds: int = 12) -> np.ndarray:
    """The poses `X` with softer creases where the skin goes through itself.

    There every point moves to the middle of its neighbours, and what the skin rises over that middle at rest is put
    back on. Elsewhere nothing changes.
    """
    n = len(V)
    e = np.concatenate([faces[:, [0, 1]], faces[:, [1, 2]], faces[:, [2, 0]]])
    near = sparse.csr_matrix((np.ones(2 * len(e)), (np.r_[e[:, 0], e[:, 1]], np.r_[e[:, 1], e[:, 0]])), shape=(n, n))
    near.data[:] = 1.0
    near = sparse.diags(1.0 / np.maximum(np.asarray(near.sum(1)).ravel(), 1.0)) @ near
    out = X.copy()
    even = V.copy()
    for _ in range(rounds):
        even = 0.5 * even + 0.5 * (near @ even)
    rise = V - even
    for k, over in enumerate(turned_over(X, V, faces, turn)):
        share = np.zeros(n)
        share[faces[over].ravel()] = 1.0
        for _ in range(3):
            share = np.maximum(share, (near @ share > 0) * 1.0)
        for _ in range(4):
            share = near @ share
        P = X[k]
        for _ in range(rounds):
            P = 0.5 * P + 0.5 * (near @ P)
        out[k] = X[k] + share[:, None] * (P + np.einsum("nij,nj->ni", turn[k], rise) - X[k])
    return out


def neighbours(n: int, edges: np.ndarray) -> sparse.csr_matrix:
    """The mean over the neighbours of each point, as a matrix."""
    near = sparse.csr_matrix((np.ones(2 * len(edges)), (np.r_[edges[:, 0], edges[:, 1]], np.r_[edges[:, 1], edges[:, 0]])), shape=(n, n))
    return sparse.diags(1.0 / np.maximum(np.asarray(near.sum(1)).ravel(), 1.0)) @ near


def rises(X: np.ndarray, faces: np.ndarray, near) -> tuple[np.ndarray, np.ndarray]:
    """How far each point rises over the middle of its neighbours, and the way out of the skin there."""
    a, b, c = (X[faces[:, i]] for i in range(3))
    flat = np.cross(b - a, c - a)
    out = np.stack([sum(np.bincount(faces[:, i], flat[:, k], len(X)) for i in range(3)) for k in range(3)], 1)
    out /= np.maximum(np.linalg.norm(out, axis=1, keepdims=True), 1e-12)
    return ((X - near @ X) * out).sum(1), out


def corners(X: np.ndarray, rest: np.ndarray, faces: np.ndarray, near) -> tuple[np.ndarray, np.ndarray]:
    """How much more each point of one pose stands out of its neighbourhood than at rest (`rest`, from `rises`), beyond
    what its neighbours do, and the way out of the skin. An evenly bent limb has about 0."""
    now, out = rises(X, faces, near)
    more = now - rest
    return more - near @ more, out


def rounded(X: np.ndarray, V: np.ndarray, faces: np.ndarray, near, rounds: int = 6, share: float = 0.6) -> np.ndarray:
    """The poses `X` without single points that stand out."""
    rest = rises(V, faces, near)[0]
    out = X.copy()
    for k in range(len(out)):
        for _ in range(rounds):
            corner, way = corners(out[k], rest, faces, near)
            out[k] -= share * corner[:, None] * way
    return out


def fit(V, faces, glb_bones, glb_idx, glb_w, at, poses, bones, mhr: Path, fixed, spread=170, usual=230, tie=2e-4, even=40.0, alone=(300, 200), rounds=(400, 300), tell=print):
    """The weights (points, bones) of `bones`.

    `tie` holds the weights of neighbours together. `even` holds a point's way off its target near that of its
    neighbours: without it a point can stand 2 cm out of the skin, because its bones pull it a little differently.
    `alone` and `rounds` hold the solver's steps without and with that term, for any number of bones and for four.

    `at` holds the joints' places (`places`), `poses` the files of `motion_audit turns`. The second result is for
    pictures and tests: MHR's own skin and ours in the moments of the fit. Points in `fixed` keep MHR's plain weights, because they belong to the seam of the neck.
    """
    names, turn, shift, rest = load_poses(poses)
    index = {n: i for i, n in enumerate(names)}

    def under(a, b):
        return matrix_quat(np.swapaxes(turn[:, index[a]], 1, 2) @ turn[:, index[b]])

    joints = [(a, s + b) for s in "lr" for a, b in (("torsoupr_g", "collar_g"), (s + "collar_g", "bicepl_g"), (s + "bicepl_g", "forearm_g"), (s + "forearm_g", "hand_g"), ("pelvis_g", "thigh_g"), (s + "thigh_g", "shin_g"), (s + "shin_g", "foot_g"))]
    joints.append(("torso_g", "pelvis_g"))
    features = np.concatenate([under(a, b) for a, b in joints], 1)
    pick = choose(features, spread, usual)
    rig = Rig(at, {n: turn[pick, i] for n, i in index.items()}, {n: shift[pick, i] for n, i in index.items()}, {n: rest[i] for n, i in index.items()})
    count = len(pick)
    move = corrections(mhr, rig, count)
    size = np.linalg.norm(move, axis=2)
    tell(f"corrections: middle {np.median(size.max(0)) * 1000:.1f} mm, largest {size.max() * 1000:.0f} mm")
    # A pose beyond what the scans hold makes MHR's network guess.
    move *= np.minimum(1.0, 0.035 / np.maximum(size, 1e-9))[..., None]

    n = len(V)
    glb_bones, W = own_weights(glb_bones, glb_idx, glb_w, mhr)
    bt, bs = target_bones(glb_bones, rig)
    Q = V[None] + move  # (k, n, 3)
    want = np.zeros((count, n, 3))
    for b in range(len(glb_bones)):
        use = np.nonzero(W[:, b] > 0)[0]
        want[:, use] += W[use, b][None, :, None] * (Q[:, use] @ np.swapaxes(bt[:, b], 1, 2) + bs[:, b][:, None])
    turned = np.einsum("nb,kbij->knij", W.astype(np.float32), bt.astype(np.float32), optimize=True)
    softer = smooth_folds(want, V, faces, turned)
    tell(f"skin inside out: {turned_over(want, V, faces, turned).sum(1).mean():.0f} triangles in a moment, after the smoothing {turned_over(softer, V, faces, turned).sum(1).mean():.0f}")
    edges = np.concatenate([faces[:, [0, 1]], faces[:, [1, 2]], faces[:, [2, 0]]])
    edges = np.unique(np.sort(edges, 1), axis=0)
    near = neighbours(n, edges)
    want = rounded(softer, V, faces, near)
    del Q, move, size, turned, softer
    # What each point may follow: what its own bones and those of its neighbours allow.
    has = W > 0.004
    for _ in range(2):
        grown = has.copy()
        np.logical_or.at(grown, edges[:, 0], has[edges[:, 1]])
        np.logical_or.at(grown, edges[:, 1], has[edges[:, 0]])
        has = grown
    col = {b: i for i, b in enumerate(bones)}
    may = np.zeros((n, len(bones)), bool)
    start = np.zeros((n, len(bones)))
    for g, name in enumerate(glb_bones):
        list_ = [c for c in candidates(name) if c in col]
        may[np.ix_(has[:, g], [col[c] for c in list_])] = True
        start[:, col[list_[0]]] += W[:, g]
    may |= start > 0
    may[fixed] = start[fixed] > 0
    # Each point sees only its own few bones, so the matrices stay small.
    most = may.sum(1).max()
    slot = np.argsort(~may, axis=1, kind="stable")[:, :most]
    allowed = np.take_along_axis(may, slot, 1)
    tell(f"{count} moments, up to {most} bones for a point")
    off = np.zeros((n, most, count, 3), np.float32)
    still = {b: rig.turn.get(b, rig.turn["torsoupr_g"]) for b in bones}  # the neck and the toes get no points here
    turns = np.stack([still[b] for b in bones], 1)
    shifts = np.stack([rig.shift.get(b, rig.shift["torsoupr_g"]) for b in bones], 1)
    for c in range(len(bones)):
        use, place = np.nonzero((slot == c) & allowed)
        if len(use):
            p = V[use] @ np.swapaxes(turns[:, c], 1, 2) + shifts[:, c][:, None]
            off[use, place] = np.swapaxes(p, 0, 1)
    # Moments far from the usual count less.
    weight = np.concatenate([np.full(spread, 0.6), np.full(usual, 1.0)])
    weight /= weight.sum()
    root = np.sqrt(weight).astype(np.float32)[:, None]
    ref = np.swapaxes(want, 0, 1).astype(np.float32)
    # The weights add up to one, so the target can be taken off every bone's part first. This happens in place,
    # because the table is the largest one here.
    for part in np.array_split(np.arange(n), 40):
        off[part] = (off[part] - ref[part][:, None]) * root
    off[~allowed] = 0.0
    off = off.reshape(n, most, -1)
    H = np.zeros((n, most, most))
    for part in np.array_split(np.arange(n), 40):
        H[part] = off[part].astype(np.float64) @ np.swapaxes(off[part], 1, 2).astype(np.float64)
    # What each pair of points within two steps of each other costs when one is off its target in another way.
    single = sparse.identity(n, format="csr") - near
    pairs = (single.T @ single).tocsr()
    pairs.sort_indices()
    one, other = np.repeat(np.arange(n), np.diff(pairs.indptr)), pairs.indices
    blocks = np.empty((len(one), most, most), np.float32)
    for part in np.array_split(np.arange(len(one)), len(one) // 6000 + 1):
        blocks[part] = pairs.data[part][:, None, None] * (off[one[part]] @ np.swapaxes(off[other[part]], 1, 2))
    apart = sparse.bsr_matrix((blocks, other, pairs.indptr), shape=(n * most, n * most)).astype(np.float64)
    del blocks
    # Neighbours are compared bone by bone, so the smoothing runs in the full width.
    x = np.take_along_axis(start, slot, 1)
    full = np.zeros((n, len(bones)))

    def widen(a):
        full[:] = 0.0
        np.put_along_axis(full, slot, np.where(allowed, a, 0.0), 1)
        return full

    def misses(a):
        return np.einsum("ni,nij->nj", a, off).reshape(n, count, 3) / root

    def errors(a):
        return np.linalg.norm(misses(a), axis=2)

    def run(x, allowed, stage):
        """`allowed` says which bones a point may follow, or how much at the most."""
        # The term that compares neighbours allows only small steps, and with it a knee takes very long to get its
        # width. So each point is brought to its target alone first.
        return steps(steps(x, allowed, alone[stage], 0.0), allowed, rounds[stage], even)

    def steps(x, allowed, rounds, even):
        nbr = np.bincount(edges.ravel(), minlength=n)[:, None]
        top = np.linalg.eigvalsh(H)[:, -1:]
        step = 1.0 / (top * (1.0 + 5.0 * even) + 2.0 * tie * nbr + 1e-9)
        y, t = x.copy(), 1.0
        for _ in range(rounds):
            w = widen(y)
            pull = nbr * (near @ w)
            grad = np.einsum("nij,nj->ni", H, y) + (even * (apart @ y.ravel()).reshape(n, most) if even else 0.0) + tie * (nbr * y - np.take_along_axis(pull, slot, 1))
            w = y - step * grad
            new = simplex(w, allowed) if allowed.dtype == bool else capped(w, allowed)
            # The run-up starts again when it leads uphill.
            if np.sum((y - new) * (new - x)) > 0.0:
                t = 1.0
            t2 = (1 + np.sqrt(1 + 4 * t * t)) / 2
            y = new + (t - 1) / t2 * (new - x)
            x, t = new, t2
        return x

    before = errors(x)
    x = run(x, allowed, 0)
    free = errors(x)
    # Four bones at most, the same ones for a whole neighbourhood.
    most_ = np.where(allowed, np.take_along_axis(shared(widen(x).copy(), near), slot, 1), 0.0)
    most_[np.arange(n), np.where(allowed, x, -1.0).argmax(1)] = 1.0
    x = run(capped(x, most_), most_, 1)
    after = errors(x)
    for text, e in (("MHR's weights on the bones", before), ("any number of bones", free), ("four bones", after)):
        tell(f"{text}: middle {np.sqrt((e ** 2).mean()) * 1000:.2f} mm, worst point {np.sqrt((e ** 2).mean(1)).max() * 1000:.1f} mm, worst moment {e.max() * 1000:.0f} mm")
    return widen(x).copy(), {"rig": rig, "want": want, "error": after, "pick": pick, "got": np.swapaxes(misses(x) + ref, 0, 1)}
