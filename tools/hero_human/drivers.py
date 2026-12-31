"""Maps the original KOTOR face bones onto the new face controls.

The game's clips move about 20 face bones of the old heads. For each of them this module finds which mix of the new
controls gives the same movement on the new face. The result is linear, because the engine applies it as a matrix.
"""
from __future__ import annotations

import numpy as np

import common as c
import expressions as ex
import face_measures as ms

# Which controls each bone may use. The names stand for the side of the bone.
MOUTH = ["lip_corner_puller", "lip_corner_depressor", "lip_stretcher", "lip_pucker", "dimpler"]
USES = {
    "f_lmc_g": [f"{n}_l" for n in MOUTH],
    "f_rmc_g": [f"{n}_r" for n in MOUTH],
    "f_um_g": ["upper_lip_raiser_l", "upper_lip_raiser_r", "lip_funneler_lt", "lip_funneler_rt", "lip_suck_lt", "lip_suck_rt"],
    "f_llm_g": ["lower_lip_depressor_l", "lip_funneler_lb", "lip_suck_lb", "chin_raiser_b"],
    "f_rlm_g": ["lower_lip_depressor_r", "lip_funneler_rb", "lip_suck_rb", "chin_raiser_b"],
    "f_lbrw_g": ["outer_brow_raiser_l", "inner_brow_raiser_l", "brow_lowerer_l"],
    "f_rbrw_g": ["outer_brow_raiser_r", "inner_brow_raiser_r", "brow_lowerer_r"],
    "f_mdbrw_g": ["inner_brow_raiser_l", "inner_brow_raiser_r", "brow_lowerer_l", "brow_lowerer_r"],
    "f_llweye_g": ["cheek_raiser_l", "lid_tightener_l"],
    "f_rlweye_g": ["cheek_raiser_r", "lid_tightener_r"],
    "f_lns_g": ["nose_wrinkler_l", "upper_lip_raiser_l", "cheek_raiser_l"],
    "f_rns_g": ["nose_wrinkler_r", "upper_lip_raiser_r", "cheek_raiser_r"],
}
DRIVERS = [
    "f_jaw_g", "f_um_g", "f_lmc_g", "f_rmc_g", "f_llm_g", "f_rlm_g", "f_tonguetip_g", "f_lbrw_g", "f_rbrw_g", "f_mdbrw_g",
    "f_llweye_g", "f_rlweye_g", "f_lns_g", "f_rns_g", "eyela", "eyera", "eyellid", "eyerlid",
]
# The turn of the lid bones that closes the eyes in the original clips, in degrees.
LID_CLOSED = 33.0
# Largest moves that make sense for a face, in metres and radians. The engine clamps to them.
MOST_MOVE, MOST_TURN = 0.012, np.radians(45)
FLIP = np.array([-1.0, 1.0, -1.0])  # GNM and MHR axes to the model's axes

TO_FILE = np.array([[1.0, 0, 0], [0, 0, -1.0], [0, 1.0, 0]])  # glTF axes to the axes of the model file


def stock_head(gender: str) -> dict:
    """The original head's skin in its rest pose, with the bones' weights. Model axes, metres."""
    x = c.exporter()
    stem = {"female": "p_bastilah", "male": "p_carthh"}[gender]
    folder = x.REF_TMP / c.PREFIX[gender] / f"unp_{stem}"
    g, _, nodes, parents, world, ni, acc = x.load_glb(folder / f"{stem}.glb")
    nd = nodes[ni["head"]]
    pr = g["meshes"][nd["mesh"]]["primitives"][0]
    at = pr["attributes"]
    v = acc(at["POSITION"]).astype(np.float64)
    m = world[ni["head"]]
    v = v @ m[:3, :3].T + m[:3, 3]
    joints = g["skins"][nd["skin"]]["joints"]
    w = np.zeros((len(v), len(joints)))
    j, wt = acc(at["JOINTS_0"]), acc(at["WEIGHTS_0"])
    for k in range(4):
        np.add.at(w, (np.arange(len(v)), j[:, k]), wt[:, k])
    names = [nodes[i]["name"].lower() for i in joints]
    return {
        "v": v, "f": acc(pr["indices"]).reshape(-1, 3).astype(np.int32), "w": w, "bones": names,
        "place": {n["name"].lower(): world[i][:3, 3] for i, n in enumerate(nodes)},
        # A node's position is stored in its parent's axes.
        "turn": {n["name"].lower(): world[parents.get(i, 0)][:3, :3] for i, n in enumerate(nodes)},
    }


def control_mix(gender: str, face: ex.Face, log=False) -> np.ndarray:
    """The control weights for each driver's six numbers: `(68, drivers * 6)`, in the drivers' rest axes."""
    s = stock_head(gender)
    names, _, _ = ms.places()
    at = {n: k for k, n in enumerate(names)}
    p = ms.place_matrix(face.rest)
    pair = {
        "eyela": face.eyes[0], "eyera": face.eyes[1], "f_lmc_g": p[at["l54"]], "f_rmc_g": p[at["l48"]], "f_um_g": p[at["l51"]],
        "f_llm_g": 0.5 * (p[at["l56"]] + p[at["l57"]]), "f_rlm_g": 0.5 * (p[at["l57"]] + p[at["l58"]]),
    }
    src = np.stack([s["place"][n] for n in pair])
    dst = np.stack(list(pair.values())) * FLIP
    k, r, t = c.similarity(src, dst)
    old = k * s["v"] @ r.T + t
    surf = c.Surface(old, s["f"], 40)
    g = c.gnm()
    ids = np.nonzero(g.group("hockey_mask") & g.group("skin_exterior"))[0]
    _, tri, bary = surf.closest(face.rest[ids] * FLIP)
    w = (s["w"][s["f"][tri]] * bary[..., None]).sum(1)
    out = np.zeros((len(face.names), len(DRIVERS), 6))
    basis = face.basis[:, ids]
    for d, name in enumerate(DRIVERS):
        if name not in USES or name not in s["bones"]:
            continue
        share = w[:, s["bones"].index(name)]
        use = [face.at[n] for n in USES[name]]
        a = basis[use].reshape(len(use), -1).T
        turn = s["turn"][name]
        for axis in range(3):
            # A move of one metre of the old bone. The new face is `k` times larger.
            u = (share[:, None] * (r @ turn[:, axis]) * k) * FLIP
            x = np.linalg.solve(a.T @ a + 0.05 * np.trace(a.T @ a) / len(use) * np.eye(len(use)), a.T @ u.ravel())
            out[use, d, axis] = x
        if log:
            print(name, "10 mm up:", {face.names[i]: round(float(out[i, d, 1] * 0.01), 2) for i in use})
    # Turns that have a direct meaning. The model's x axis points to the character's right.
    jaw = np.linalg.norm(face.jaw["jaw_drop"][0])
    side = np.linalg.norm(face.jaw["jaw_sideways_left"][0])
    d = DRIVERS.index("f_jaw_g")
    out[face.at["jaw_drop"], d, 3] = -1 / jaw
    out[face.at["jaw_sideways_left"], d, 4] = -0.5 / side
    out[face.at["jaw_sideways_right"], d, 4] = 0.5 / side
    out[face.at["jaw_thrust"], d, 2] = -1 / 0.0065
    d = DRIVERS.index("f_tonguetip_g")
    out[face.at["tongue_up"], d, 3] = 0.6 / np.radians(25)
    for bone, lid, x in (("eyela", "eyellid", "l"), ("eyera", "eyerlid", "r")):
        d = DRIVERS.index(bone)
        # Looking down turns the eye the same way as closing the lid does. The lids follow both up and down.
        out[face.at[f"eyes_look_down_{x}"], d, 3] = -1 / np.radians(30)
        out[face.at[f"eyes_look_left_{x}"], d, 4] = 0.5 / np.radians(30)
        out[face.at[f"eyes_look_right_{x}"], d, 4] = -0.5 / np.radians(30)
        out[face.at[f"eyes_closed_{x}"], DRIVERS.index(lid), 3] = -1 / np.radians(LID_CLOSED)
    # Up to here the axes are those of glTF. The engine reads the axes of the model file.
    out[..., :3], out[..., 3:] = out[..., :3] @ TO_FILE.T, out[..., 3:] @ TO_FILE.T
    return out.reshape(len(face.names), -1)


def calm_brows(mix: np.ndarray, pull: float) -> np.ndarray:
    """`control_mix` with only a share of the sideways movement of the two brow bones.

    The clips of Bastila's head hold her brow bones 3 to 7 mm nearer to the nose than at rest, for as long as she stands, listens or talks, and up to
    3.5 mm lower. On the new faces this is the movement of a frown, so she looked stern all the time. `limits` takes care of the height.
    """
    out = mix.copy()
    out[:, [6 * DRIVERS.index(n) for n in ("f_lbrw_g", "f_rbrw_g")]] *= pull
    return out


def lift_brows(control: np.ndarray, names: list, lift: float) -> np.ndarray:
    """The movement of every control, with `lift` times the way of the inner ends of the brows.

    Brows that are drawn low beside the nose are only level when they go up as far as on other faces, and then a sad face does not look sad.
    The parts that keep the lids shut go up with them.
    """
    out = control.copy()
    out[:, [i for i, n in enumerate(names) if "inner_brow_raiser" in n]] *= lift
    return out


def limits(brow_pull: float = 1.0) -> list:
    """The lowest and highest allowed state of each driver. `brow_pull` is how far the clips may push the brows below their place at rest."""
    out = []
    for n in DRIVERS:
        lo, hi = [-MOST_MOVE] * 3 + [-MOST_TURN] * 3, [MOST_MOVE] * 3 + [MOST_TURN] * 3
        if n in ("eyellid", "eyerlid"):
            lo[3], hi[3] = -np.radians(LID_CLOSED), np.radians(8)
        if n in ("f_lbrw_g", "f_rbrw_g", "f_mdbrw_g"):
            lo[2] = lo[2] * brow_pull + 0.0
        if n == "f_jaw_g":
            lo[3], hi[3] = -np.radians(24), np.radians(1.5)
        out.append([lo, hi])
    return out


if __name__ == "__main__":
    f = ex.mean_face()
    for gd in c.GENDERS:
        print(gd)
        m = control_mix(gd, f, log=True)
        print("largest", np.abs(m).max())
