"""
arm_ik_solver.py (v3) — Shared, skeleton-agnostic analytical 2-bone Arm IK,
forward-aim leveling, self-contact anchor solver, canonical hip-holster choreography,
and anatomical hand presets.

Works identically across:
  - Layer 1 Mixamo (`passive_marker_man.fbx`, next-gen / UE5 parity) in `polish_pmm_library.py`
  - Layer 2 Classic KOTOR (`s_female02` / `p_carthbb`) in `retarget_to_kotor_carth.py`
  - Future MHR / UE5 humanoid skeletons (via `rig_profile`)
"""

import math
import mathutils


# Per-skeleton anatomical surface radii & landmark offsets (meters)
MIXAMO_RIG_PROFILE = {
    "name": "mixamo_pmm",
    "rib_r": 0.132,
    "rib_fwd": 0.098,          # Measured PMM left lower-rib front surface (+hand thickness = snug!)
    "chest_fwd": 0.118,        # Measured PMM torso front surface
    "neck_r": 0.060,
    "head_r": 0.102,
    "head_mouth_z": +0.064,    # Mixamo Head origin sits at jaw/neck base -> +6.4cm (+4.2cm cup = thumb at bottom lip, index between eyes!)
    "head_brow_z": +0.122,     # +12.2cm = right eyebrow
    "head_crown_z": +0.145,
    "throat_z_from_head": +0.048,  # Measured PMM narrowest mid-upper windpipe (above Head origin!)
    "throat_lerp": None,
    "throat_fwd": 0.062,
    "thigh_r": 0.082,
    "knee_r": 0.066,           # extra 8mm clearance so Mixamo thumb clears knee cleanly
    "forearm_r": 0.040,
    "hip_r": 0.172,
    "hand_thick": 0.022,
    "hilt_off": 0.105,
    "palm_len": 0.072,
}

CARTH_RIG_PROFILE = {
    "name": "kotor_carth",
    "rib_r": 0.168,
    "rib_fwd": 0.150,          # Measured Carth jacket left lower-rib front surface
    "chest_fwd": 0.162,
    "neck_r": 0.076,
    "head_r": 0.114,
    "head_mouth_z": -0.004,    # Carth head_g sits near nose/mid-face -> -0.4cm = bottom lip
    "head_brow_z": +0.062,     # +6.2cm = right eyebrow
    "head_crown_z": +0.105,
    "throat_z_from_head": None,
    "throat_lerp": 0.66,       # Approved v3 Carth choke height!
    "throat_fwd": 0.095,
    "thigh_r": 0.095,
    "knee_r": 0.076,
    "forearm_r": 0.050,
    "hip_r": 0.198,
    "hand_thick": 0.026,
    "hilt_off": 0.105,
    "palm_len": 0.075,
}


# ---------------------------------------------------------------------------
# Canonical Holster Geometry (shared by IK Solver AND Renderer -> ZERO teleport!)
# Offsets relative to hips/pelvis & true hip-line in (side_out, fwd, up) meters
# Measured against Carth's molded leather thigh holster flap & w_lghtsbr_001 Z=[-0.204,+0.132]!
# ---------------------------------------------------------------------------
def get_holster_pose(
    hips: mathutils.Vector,
    body_fwd: mathutils.Vector,
    body_right: mathutils.Vector,
    body_up: mathutils.Vector,
    rig: dict,
    holster_side: str,
    kind: str,
    cross_grip_fwd: bool = False,
    hip_line: mathutils.Vector = None,
):
    """
    Returns (pos, barrel_or_emitter_dir, up_or_spine_dir) in world space for the
    holstered weapon grip/hilt so BOTH Arm IK and weapon renderer match 100%!
      - For blaster: axis_fwd = barrel (+Y of blaster), axis_up = top/sights (+Z of blaster)
      - For saber/baton: axis_fwd = emitter (+Z of saber/baton), axis_up = outward (+X/+Y)
    """
    s_sign = +1.0 if holster_side == "R" else -1.0
    hip_r = rig["hip_r"]

    if kind == "blaster":
        if cross_grip_fwd:
            # EXACT approved v3 left-hip cross-draw holster (snug on hip/thigh, grip facing forward, barrel down-back!)
            pos = hips + body_right * (s_sign * (hip_r + 0.012)) + body_fwd * 0.095 - body_up * 0.088
            cant = math.radians(24.0)
            barrel_dir = (-body_up * math.cos(cant) - body_fwd * math.sin(cant)).normalized()
            sights_dir = (-body_fwd * math.cos(cant) + body_up * math.sin(cant)).normalized()
            return pos, barrel_dir, sights_dir
        else:
            # Standard gunfighter drop-leg / thigh holster (matches Carth's molded leather flap!)
            pos = hips + body_right * (s_sign * (hip_r + 0.014)) + body_fwd * 0.015 - body_up * 0.128
            cant = math.radians(10.0)
            barrel_dir = (-body_up * math.cos(cant) + body_fwd * math.sin(cant)).normalized()
            sights_dir = (body_fwd * math.cos(cant) + body_up * math.sin(cant)).normalized()
            return pos, barrel_dir, sights_dir
    else:
        # Canonical Star Wars belt-to-thigh clip: pommel (local Z=-0.204m) sits RIGHT AT THE BELT/WAISTLINE,
        # dangling cleanly DOWN along the upper outer thigh (NEVER up at armpit!)
        if hip_line is not None:
            belt_base = mathutils.Vector((hips.x, hips.y, hip_line.z + 0.055))
        else:
            # Fallback if hip_line not passed: Carth pelvis_g is 14cm above thighs, Mixamo Hips is at thighs
            belt_off = -0.075 if rig["name"] == "kotor_carth" else +0.055
            belt_base = hips + body_up * belt_off
        # Since emitter points DOWN (-body_up), pommel (-0.204m) is +0.204m ABOVE origin -> place origin 0.200m below belt!
        pos = belt_base + body_right * (s_sign * (hip_r + 0.018)) + body_fwd * 0.030 - body_up * 0.200
        cant = math.radians(8.0)
        emitter_dir = (-body_up * math.cos(cant) - body_fwd * math.sin(cant)).normalized()
        out_dir = (body_right * s_sign).normalized()
        return pos, emitter_dir, out_dir


# ---------------------------------------------------------------------------
# Shared Anatomical Hand Presets (degrees: MCP, PIP, DIP)
# ---------------------------------------------------------------------------
HAND_PRESETS_DEG = {
    "relaxed": {
        "Index":  (18.0, 26.0, 14.0),
        "Middle": (22.0, 32.0, 18.0),
        "Ring":   (28.0, 38.0, 22.0),
        "Pinky":  (34.0, 44.0, 26.0),
        "thumb":  (18.0, 12.0),
        "splay":  0.0,
    },
    "relaxed_open": {
        "Index":  (10.0, 14.0, 8.0),
        "Middle": (12.0, 16.0, 10.0),
        "Ring":   (15.0, 20.0, 12.0),
        "Pinky":  (18.0, 24.0, 14.0),
        "thumb":  (12.0, 8.0),
        "splay":  0.0,
    },
    "flat_salute": {
        "Index":  (0.0, 0.0, 0.0),
        "Middle": (0.0, 0.0, 0.0),
        "Ring":   (0.0, 0.0, 0.0),
        "Pinky":  (0.0, 0.0, 0.0),
        "thumb":  (22.0, 4.0),
        "splay":  0.0,
    },
    "flat_meditate": {
        "Index":  (6.0, 6.0, 4.0),
        "Middle": (6.0, 6.0, 4.0),
        "Ring":   (8.0, 8.0, 5.0),
        "Pinky":  (10.0, 10.0, 6.0),
        "thumb":  (16.0, 6.0),
        "splay":  0.0,
    },
    "point_index": {
        "Index":  (0.0, 2.0, 0.0),
        "Middle": (82.0, 95.0, 54.0),
        "Ring":   (85.0, 96.0, 56.0),
        "Pinky":  (88.0, 96.0, 56.0),
        "thumb":  (34.0, 24.0),   # compact tucked thumb (never sticks out!)
        "splay":  0.0,
    },
    "fist_tight": {
        "Index":  (80.0, 94.0, 54.0),
        "Middle": (82.0, 96.0, 56.0),
        "Ring":   (84.0, 96.0, 56.0),
        "Pinky":  (86.0, 92.0, 54.0),
        "thumb":  (52.0, 40.0),
        "splay":  0.0,
    },
    "fist_bicep": {
        "Index":  (70.0, 82.0, 46.0),
        "Middle": (74.0, 86.0, 48.0),
        "Ring":   (76.0, 88.0, 50.0),
        "Pinky":  (78.0, 84.0, 48.0),
        "thumb":  (42.0, 28.0),
        "splay":  0.0,
    },
    "cup_grip": {
        "Index":  (64.0, 72.0, 38.0),
        "Middle": (66.0, 74.0, 40.0),
        "Ring":   (68.0, 76.0, 42.0),
        "Pinky":  (70.0, 74.0, 40.0),
        "thumb":  (48.0, 34.0),
        "splay":  0.0,
    },
    "O_mudra": {
        "Index":  (48.0, 58.0, 38.0),
        "Middle": (24.0, 28.0, 16.0),
        "Ring":   (28.0, 32.0, 18.0),
        "Pinky":  (32.0, 36.0, 20.0),
        "thumb":  (38.0, 26.0),
        "splay":  0.0,
    },
    "throat_grip": {
        "Index":  (52.0, 64.0, 36.0),
        "Middle": (56.0, 68.0, 40.0),
        "Ring":   (60.0, 70.0, 42.0),
        "Pinky":  (62.0, 68.0, 40.0),
        "thumb":  (38.0, 26.0),
        "splay":  0.0,
    },
    "forearm_wrap": {
        "Index":  (68.0, 82.0, 46.0),
        "Middle": (72.0, 86.0, 48.0),
        "Ring":   (74.0, 88.0, 50.0),
        "Pinky":  (76.0, 84.0, 48.0),
        "thumb":  (46.0, 34.0),
        "splay":  0.0,
    },
    "forearm_wrap_bracer": {
        "Index":  (42.0, 48.0, 26.0),
        "Middle": (44.0, 52.0, 28.0),
        "Ring":   (48.0, 54.0, 30.0),
        "Pinky":  (50.0, 56.0, 32.0),
        "thumb":  (32.0, 22.0),
        "splay":  0.0,
    },
    "saber": {
        "Index":  (72.0, 86.0, 48.0),
        "Middle": (76.0, 92.0, 52.0),
        "Ring":   (78.0, 94.0, 54.0),
        "Pinky":  (80.0, 90.0, 52.0),
        "thumb":  (48.0, 34.0),
        "splay":  0.0,
    },
    "pistol": {
        "Index":  (32.0, 40.0, 20.0),
        "Middle": (74.0, 90.0, 50.0),
        "Ring":   (78.0, 94.0, 54.0),
        "Pinky":  (80.0, 90.0, 52.0),
        "thumb":  (44.0, 28.0),
        "splay":  0.0,
    },
}


# Per-clip hand preset schedule
CLIP_HAND_PRESETS = {
    "pause3":           [{"hands": ("Left", "Right"), "preset": "fist_bicep",   "strength": 0.92, "win": None}],
    "point":            [{"hands": ("Right",),        "preset": "point_index",  "strength": 0.98, "win": (0.24, 0.34, 1.0, 1.0)}],
    "pointloop":        [{"hands": ("Right",),        "preset": "point_index",  "strength": 0.98, "win": None}],
    "pointdown":        [{"hands": ("Right",),        "preset": "point_index",  "strength": 0.98, "win": (0.08, 0.20, 0.76, 0.88)}],
    "uppoint":          [{"hands": ("Right",),        "preset": "point_index",  "strength": 0.98, "win": (0.04, 0.13, 0.88, 0.97)}],
    "kdtlkangry":       [{"hands": ("Left",),         "preset": "relaxed_open", "strength": 0.92, "win": None}],
    # kdtlksad: relaxed separated defeated hands hanging low (no crossing!)
    "kdtlksad":         [{"hands": ("Left", "Right"), "preset": "relaxed",      "strength": 0.90, "win": None}],
    "salute":           [{"hands": ("Right",),        "preset": "flat_salute",  "strength": 0.98, "win": (0.18, 0.30, 0.72, 0.84)}],
    "choke":            [{"hands": ("Left", "Right"), "preset": "throat_grip",  "strength": 0.92, "win": None}],
    "lhandchop":        [{"hands": ("Right",),        "preset": "forearm_wrap", "strength": 0.96, "win": (0.03, 0.07, 1.0, 1.0)},
                         {"hands": ("Left",),         "preset": "relaxed",      "strength": 0.85, "win": None}],
    "inject":           [{"hands": ("Left",),         "preset": "fist_tight",   "strength": 0.90, "win": (0.12, 0.25, 0.78, 0.90)}],
    "meditatestand":    [{"hands": ("Left", "Right"), "preset": "flat_meditate","strength": 0.92, "win": None}],
    "meditate":         [{"hands": ("Left", "Right"), "preset": "O_mudra",      "strength": 0.92, "win": None}],
    "animloop01":       [{"hands": ("Left", "Right"), "preset": "relaxed_open", "strength": 0.90, "win": None}],
    "animloop01_front": [{"hands": ("Left", "Right"), "preset": "relaxed_open", "strength": 0.90, "win": None}],
    # animloop02: Left hand relaxes on thigh, closes on mug at table (0.14..0.24), drinks, sets down & opens (0.88..0.96)!
    "animloop02":       [{"hands": ("Left",),         "preset": "cup_grip",     "strength": 0.95, "win": (0.14, 0.24, 0.86, 0.95)},
                         {"hands": ("Right",),        "preset": "relaxed_open", "strength": 0.85, "win": None}],
    # b11a3: TRUE raw take has LEFT arm firing wrist rocket (tight fist!) & RIGHT hand tapping button (point_index!)
    "b11a3":            [{"hands": ("Left",),         "preset": "fist_tight",   "strength": 0.96, "win": (0.20, 0.30, 1.0, 1.0)},
                         {"hands": ("Right",),        "preset": "point_index",  "strength": 0.95, "win": (0.58, 0.68, 0.92, 0.99)}],
    "g8r1":             [{"hands": ("Left", "Right"), "preset": "fist_tight",   "strength": 0.96, "win": None}],
    # Weapon grips
    "g1r1":             [{"hands": ("Right",),        "preset": "saber",        "strength": 0.92, "win": None}],
    "g2r1":             [{"hands": ("Left", "Right"), "preset": "saber",        "strength": 0.92, "win": None}],
    "g4r1":             [{"hands": ("Left", "Right"), "preset": "saber",        "strength": 0.92, "win": None}],
    "g5r1":             [{"hands": ("Right",),        "preset": "pistol",       "strength": 0.92, "win": None}],
    "g6r1":             [{"hands": ("Left", "Right"), "preset": "pistol",       "strength": 0.92, "win": None}],
    "g1w1":             [{"hands": ("Right",),        "preset": "saber",        "strength": 0.92, "win": (0.16, 0.24, 1.0, 1.0)}],
    # g2w1 & g4w1: Smooth finger close as Force-pulled saber flies into palm (<=12 deg/f!)
    "g2w1":             [{"hands": ("Right",),        "preset": "saber",        "strength": 0.94, "win": (0.17, 0.29, 1.0, 1.0)},
                         {"hands": ("Left",),         "preset": "saber",        "strength": 0.94, "win": (0.31, 0.43, 1.0, 1.0)}],
    "g4w1":             [{"hands": ("Left", "Right"), "preset": "relaxed_open", "strength": 0.94, "win": (0.00, 0.00, 0.16, 0.23)},
                         {"hands": ("Left", "Right"), "preset": "saber",        "strength": 0.94, "win": (0.23, 0.36, 1.0, 1.0)}],
    "g5w1":             [{"hands": ("Right",),        "preset": "pistol",       "strength": 0.92, "win": (0.16, 0.25, 1.0, 1.0)}],
    "g5w1_cross":       [{"hands": ("Right",),        "preset": "pistol",       "strength": 0.92, "win": (0.42, 0.54, 1.0, 1.0)}],
    "g6w1":             [{"hands": ("Left", "Right"), "preset": "pistol",       "strength": 0.92, "win": (0.00, 0.08, 1.0, 1.0)}],
}


# ---------------------------------------------------------------------------
# Smooth Window & Math Utilities
# ---------------------------------------------------------------------------
def cos_step(u: float) -> float:
    u = max(0.0, min(1.0, u))
    return 0.5 * (1.0 - math.cos(math.pi * u))


def eval_window_frac(k: int, n: int, win) -> float:
    if win is None:
        return 1.0
    if n <= 1:
        return 1.0
    f = k / float(n - 1)
    in0, in1, out0, out1 = win
    if f <= in0 or f >= out1:
        if in0 == 0.0 and f == 0.0 and in1 == 0.0:
            return 1.0
        if out1 == 1.0 and f == 1.0 and out0 == 1.0:
            return 1.0
        return 0.0
    w_in = 1.0 if in1 <= in0 else cos_step((f - in0) / (in1 - in0))
    w_out = 1.0 if out1 <= out0 else 1.0 - cos_step((f - out0) / (out1 - out0))
    return w_in * w_out


def shortest_arc_mat3(u: mathutils.Vector, v: mathutils.Vector) -> mathutils.Matrix:
    u_len = u.length
    v_len = v.length
    if u_len < 1e-7 or v_len < 1e-7:
        return mathutils.Matrix.Identity(3)
    un = u / u_len
    vn = v / v_len
    dot = max(-1.0, min(1.0, un.dot(vn)))
    if dot > 0.999999:
        return mathutils.Matrix.Identity(3)
    if dot < -0.999999:
        ortho = mathutils.Vector((1.0, 0.0, 0.0)) if abs(un.x) < 0.9 else mathutils.Vector((0.0, 1.0, 0.0))
        axis = un.cross(ortho).normalized()
        return mathutils.Quaternion(axis, math.pi).to_matrix()
    return un.rotation_difference(vn).to_matrix()


def slerp_mat3(R1: mathutils.Matrix, R2: mathutils.Matrix, t: float) -> mathutils.Matrix:
    t = max(0.0, min(1.0, t))
    if t <= 1e-6:
        return R1.copy()
    if t >= 1.0 - 1e-6:
        return R2.copy()
    q1 = R1.to_quaternion().normalized()
    q2 = R2.to_quaternion().normalized()
    if q1.dot(q2) < 0.0:
        q2 = -q2
    return q1.slerp(q2, t).normalized().to_matrix()


def build_frame_mat3(fwd: mathutils.Vector, up_hint: mathutils.Vector) -> mathutils.Matrix:
    """Builds an orthonormal basis where col0=right, col1=fwd, col2=up (blaster local coords!)."""
    y = fwd.normalized()
    x = y.cross(up_hint)
    if x.length < 1e-5:
        ortho = mathutils.Vector((1.0, 0.0, 0.0)) if abs(y.x) < 0.9 else mathutils.Vector((0.0, 0.0, 1.0))
        x = y.cross(ortho)
    x.normalize()
    z = x.cross(y).normalized()
    return mathutils.Matrix((
        (x.x, y.x, z.x),
        (x.y, y.y, z.y),
        (x.z, y.z, z.z),
    ))


def build_wrist_rot_for_socket(
    R_wr_w: mathutils.Matrix,
    cur_fwd: mathutils.Vector,
    cur_up: mathutils.Vector,
    tgt_fwd: mathutils.Vector,
    tgt_up: mathutils.Vector,
) -> mathutils.Matrix:
    """
    Exact, branch-cut-free world wrist rotation that maps (cur_fwd, cur_up) -> (tgt_fwd, tgt_up)!
    Immune to 180-deg roll flips because it builds two full orthonormal frames and maps F_cur -> F_tgt directly!
    """
    F_cur = build_frame_mat3(cur_fwd, cur_up)
    F_tgt = build_frame_mat3(tgt_fwd, tgt_up)
    Q_world = (F_tgt @ F_cur.transposed()).normalized()
    return (Q_world @ R_wr_w).normalized()


def get_hand_preset_weight(clip_name: str, side: str, k: int, n: int):
    specs = CLIP_HAND_PRESETS.get(clip_name)
    if not specs:
        return None, 0.0
    for sp in specs:
        if side in sp["hands"]:
            w = float(sp["strength"]) * eval_window_frac(k, n, sp.get("win"))
            if w > 1e-4:
                return sp["preset"], w
    return None, 0.0


# ---------------------------------------------------------------------------
# Analytical 2-Bone Arm IK Solver
# ---------------------------------------------------------------------------
def solve_two_bone_arm_ik(
    p_sh: mathutils.Vector,
    p_el: mathutils.Vector,
    p_wr: mathutils.Vector,
    target_wr: mathutils.Vector,
    R_sh_w: mathutils.Matrix,
    R_el_w: mathutils.Matrix,
    R_wr_w: mathutils.Matrix,
    pole_hint: mathutils.Vector = None,
    pole_hint_w: float = 0.28,
    weight: float = 1.0,
    max_reach_frac: float = 0.985,
    wrist_delta_world: mathutils.Matrix = None,
    wrist_align_from: mathutils.Vector = None,
    wrist_align_to: mathutils.Vector = None,
    wrist_align_w: float = 0.0,
    wrist_up_from: mathutils.Vector = None,
    wrist_up_to: mathutils.Vector = None,
    wrist_up_w: float = 0.0,
    target_wr_rot: mathutils.Matrix = None,
    target_wr_rot_w: float = 0.0,
):
    """
    Analytical 2-bone IK preserving exact upper-arm & forearm lengths and natural elbow bend.
    Supports branch-cut-free explicit `target_wr_rot` SLERP for silky weapon draws!
    """
    weight = max(0.0, min(1.0, float(weight)))
    if weight <= 1e-5 and wrist_delta_world is None and wrist_align_w <= 1e-5 and target_wr_rot_w <= 1e-5:
        return R_sh_w.copy(), R_el_w.copy(), R_wr_w.copy(), p_el.copy(), p_wr.copy()

    u_orig = p_el - p_sh
    f_orig = p_wr - p_el
    L1 = u_orig.length
    L2 = f_orig.length
    if L1 < 1e-4 or L2 < 1e-4:
        return R_sh_w.copy(), R_el_w.copy(), R_wr_w.copy(), p_el.copy(), p_wr.copy()

    tgt = p_wr.lerp(target_wr, weight) if target_wr is not None else p_wr.copy()
    d_vec = tgt - p_sh
    d_len = d_vec.length
    max_r = max_reach_frac * (L1 + L2)
    min_r = max(0.06, abs(L1 - L2) + 0.03)
    if d_len < 1e-5:
        d_dir = (p_wr - p_sh).normalized() if (p_wr - p_sh).length > 1e-5 else mathutils.Vector((0.0, 0.0, -1.0))
        d_len = min_r
    else:
        d_dir = d_vec / d_len
        if d_len > max_r:
            d_len = max_r
        elif d_len < min_r:
            d_len = min_r

    proj_el = u_orig - d_dir * u_orig.dot(d_dir)
    if proj_el.length > 1e-4:
        bend_dir = proj_el.normalized()
    else:
        bend_dir = pole_hint.normalized() if (pole_hint is not None and pole_hint.length > 1e-4) else mathutils.Vector((0.0, 0.0, -1.0))

    if pole_hint is not None and pole_hint.length > 1e-4:
        ph_perp = pole_hint - d_dir * pole_hint.dot(d_dir)
        if ph_perp.length > 1e-4:
            ph_perp.normalize()
            blended = bend_dir * (1.0 - pole_hint_w * weight) + ph_perp * (pole_hint_w * weight)
            if blended.length > 1e-4:
                bend_dir = blended.normalized()

    bend_dir = bend_dir - d_dir * bend_dir.dot(d_dir)
    if bend_dir.length < 1e-5:
        ortho = mathutils.Vector((0.0, 0.0, -1.0)) if abs(d_dir.z) < 0.9 else mathutils.Vector((1.0, 0.0, 0.0))
        bend_dir = (ortho - d_dir * ortho.dot(d_dir)).normalized()
    else:
        bend_dir.normalize()

    cos_a = max(-1.0, min(1.0, (L1 * L1 + d_len * d_len - L2 * L2) / (2.0 * L1 * d_len)))
    sin_a = math.sqrt(max(0.0, 1.0 - cos_a * cos_a))
    p_el_new = p_sh + d_dir * (L1 * cos_a) + bend_dir * (L1 * sin_a)
    p_wr_new = p_sh + d_dir * d_len

    u_new = p_el_new - p_sh
    Q_sh = shortest_arc_mat3(u_orig, u_new)
    R_sh_out = (Q_sh @ R_sh_w).normalized()

    f_after_sh = Q_sh @ f_orig
    f_new = p_wr_new - p_el_new
    Q_el = shortest_arc_mat3(f_after_sh, f_new)
    R_el_out = (Q_el @ Q_sh @ R_el_w).normalized()

    R_wr_out = (Q_el @ Q_sh @ R_wr_w).normalized()

    # Branch-cut-free explicit target wrist orientation SLERP (preferred for draws & aims!)
    if target_wr_rot is not None and target_wr_rot_w > 1e-4:
        R_wr_out = slerp_mat3(R_wr_out, target_wr_rot, target_wr_rot_w)
    elif wrist_align_from is not None and wrist_align_to is not None and wrist_align_w > 1e-4:
        cur_axis = (Q_el @ Q_sh @ wrist_align_from).normalized()
        tgt_axis = wrist_align_to.normalized()
        if wrist_up_from is not None and wrist_up_to is not None and wrist_up_w > 1e-4:
            cur_up = (Q_el @ Q_sh @ wrist_up_from).normalized()
            R_wr_aligned = build_wrist_rot_for_socket(R_wr_out, cur_axis, cur_up, tgt_axis, wrist_up_to)
        else:
            Q_align = shortest_arc_mat3(cur_axis, tgt_axis)
            R_wr_aligned = (Q_align @ R_wr_out).normalized()
        R_wr_out = slerp_mat3(R_wr_out, R_wr_aligned, wrist_align_w)

    if wrist_delta_world is not None:
        R_wr_out = (wrist_delta_world @ R_wr_out).normalized()

    return R_sh_out, R_el_out, R_wr_out, p_el_new, p_wr_new


# ---------------------------------------------------------------------------
# Unified Per-Clip Contact & Aim Constraints (v3 — Parity on Mixamo/UE5 + KOTOR)
# ---------------------------------------------------------------------------
def compute_clip_arm_constraints(
    clip_name: str,
    k: int,
    n: int,
    pts: dict,
    body_fwd: mathutils.Vector,
    body_right: mathutils.Vector,
    body_up: mathutils.Vector,
    rig: dict,
    R_r_wr_w: mathutils.Matrix = None,
    R_l_wr_w: mathutils.Matrix = None,
    r_weapon_fwd: mathutils.Vector = None,
    l_weapon_fwd: mathutils.Vector = None,
    r_hilt_down: mathutils.Vector = None,
    r_forearm_axis: mathutils.Vector = None,
    l_forearm_axis: mathutils.Vector = None,
    r_hand_dir: mathutils.Vector = None,
    l_hand_dir: mathutils.Vector = None,
    r_hand_up: mathutils.Vector = None,
    l_hand_up: mathutils.Vector = None,
    r_palm_vec: mathutils.Vector = None,
    l_palm_vec: mathutils.Vector = None,
    apply_additive_twirl: bool = True,
):
    out = {}
    hips = pts["hips"]
    spine = pts["spine"]
    chest = pts["chest"]
    neck = pts["neck"]
    head = pts["head"]
    l_sh, l_el, l_wr = pts["l_sh"], pts["l_el"], pts["l_wr"]
    r_sh, r_el, r_wr = pts["r_sh"], pts["r_el"], pts["r_wr"]
    l_th, l_kn = pts["l_thigh"], pts["l_knee"]
    r_th, r_kn = pts["r_thigh"], pts["r_knee"]

    L_arm_r = (r_el - r_sh).length + (r_wr - r_el).length
    L_arm_l = (l_el - l_sh).length + (l_wr - l_el).length

    rib_r = rig["rib_r"]
    chest_fwd = rig["chest_fwd"]
    neck_r = rig["neck_r"]
    head_r = rig["head_r"]
    thigh_r = rig["thigh_r"]
    knee_r = rig["knee_r"]
    forearm_r = rig["forearm_r"]
    hip_r = rig["hip_r"]
    hand_t = rig["hand_thick"]
    palm_len = rig["palm_len"]

    f_prog = k / max(1.0, float(n - 1))

    def leveled_aim_target(p_sh, p_wr, L_arm, elev_deg, yaw_deg=0.0, reach_frac=None):
        cur_d = (p_wr - p_sh).length
        reach = (L_arm * reach_frac) if reach_frac is not None else min(cur_d, L_arm * 0.94)
        yr = math.radians(yaw_deg)
        er = math.radians(elev_deg)
        horiz = (body_fwd * math.cos(yr) + body_right * math.sin(yr)).normalized()
        aim_dir = (horiz * math.cos(er) + body_up * math.sin(er)).normalized()
        return p_sh + aim_dir * reach

    # Helper to compute exact wrist target position given desired palm/socket pos & desired wrist orientation
    def palm_to_wrist_target(palm_pos, R_wr_orig, R_wr_tgt, palm_vec):
        if R_wr_orig is not None and R_wr_tgt is not None and palm_vec is not None:
            Q_w = R_wr_tgt @ R_wr_orig.transposed()
            return palm_pos - (Q_w @ palm_vec)
        return palm_pos

    # 1. Injured ribs clasp (walkinj, runinj, pauseinj):
    #    - Mixamo: keeps exact approved v4 snug rib palm!
    #    - Carth:  restores exact approved v3 natural lower-rib wrap (NO flattening/lifting)!
    if clip_name in ("walkinj", "runinj", "pauseinj"):
        if rig["name"] == "kotor_carth":
            rib_anchor = hips.lerp(chest, 0.50) - body_right * (rib_r * 0.62) + body_fwd * (chest_fwd * 0.96)
            out["Right"] = {
                "target_wr": rib_anchor,
                "weight": 0.92,
                "pole_hint": body_right * 0.85 - body_up * 0.45 - body_fwd * 0.15,
                "pole_hint_w": 0.30,
            }
        else:
            rib_fwd = rig.get("rib_fwd", chest_fwd * 0.92)
            rib_palm_pt = hips.lerp(chest, 0.46) - body_right * (rib_r * 0.56) + body_fwd * (rib_fwd + hand_t * 0.40)
            rib_fing_dir = (-body_right * 0.84 - body_fwd * 0.52 + body_up * 0.14).normalized()
            rib_up_dir = (body_up * 0.96 - body_fwd * 0.25).normalized()
            c = {
                "target_wr": rib_palm_pt - rib_fing_dir * (palm_len * 0.72),
                "weight": 0.94,
                "pole_hint": body_right * 0.82 - body_up * 0.50 - body_fwd * 0.22,
                "pole_hint_w": 0.42,
            }
            if R_r_wr_w is not None and r_hand_dir is not None and r_hand_up is not None:
                R_rib = build_wrist_rot_for_socket(R_r_wr_w, r_hand_dir, r_hand_up, rib_fing_dir, rib_up_dir)
                c["target_wr_rot"] = R_rib
                c["target_wr_rot_w"] = 0.86
                c["target_wr"] = palm_to_wrist_target(rib_palm_pt, R_r_wr_w, R_rib, r_palm_vec)
            out["Right"] = c

    # 2. Pointing forward (point, pointloop) + Pointing DOWNWARD (pointdown)!
    elif clip_name == "point":
        w = 0.94 * eval_window_frac(k, n, (0.26, 0.40, 0.94, 1.0))
        if w > 1e-4:
            tgt = leveled_aim_target(r_sh, r_wr, L_arm_r, elev_deg=-5.5, yaw_deg=0.0, reach_frac=0.92)
            c = {
                "target_wr": tgt,
                "weight": w,
                "pole_hint": body_right * 0.50 - body_up * 0.85,
                "pole_hint_w": 0.28,
            }
            if r_hand_dir is not None:
                c["wrist_align_from"] = r_hand_dir
                c["wrist_align_to"] = (body_fwd - body_up * 0.04).normalized()
                c["wrist_align_w"] = 0.82 * w
            out["Right"] = c

    elif clip_name == "pointloop":
        tgt = leveled_aim_target(r_sh, r_wr, L_arm_r, elev_deg=-5.5, yaw_deg=0.0, reach_frac=0.92)
        c = {
            "target_wr": tgt,
            "weight": 0.94,
            "pole_hint": body_right * 0.50 - body_up * 0.85,
            "pole_hint_w": 0.28,
        }
        if r_hand_dir is not None:
            c["wrist_align_from"] = r_hand_dir
            c["wrist_align_to"] = (body_fwd - body_up * 0.04).normalized()
            c["wrist_align_w"] = 0.82
        out["Right"] = c

    elif clip_name == "pointdown":
        # Preserve raw arm position & lively downward shaking cadence! ONLY flex the WRIST downward cleanly:
        # Index + hand point DOWN-FORWARD (-58 deg), KNUCKLES face FORWARD (+fwd), THUMB points PERPENDICULARLY LEFT (-right)!
        w = 0.94 * eval_window_frac(k, n, (0.08, 0.19, 0.76, 0.88))
        if w > 1e-4 and R_r_wr_w is not None and r_hand_dir is not None and r_hand_up is not None:
            fing_down = (-body_up * 0.84 + body_fwd * 0.54).normalized()
            thumb_left = (-body_right).normalized()
            out["Right"] = {
                "target_wr": None,
                "weight": 0.0,
                "target_wr_rot": build_wrist_rot_for_socket(R_r_wr_w, r_hand_dir, r_hand_up, fing_down, thumb_left),
                "target_wr_rot_w": 0.92 * w,
            }

    # 3. Kneeling angry defiant talk: clean knee clearance on Carth + chest-close right hand (verified good!)
    elif clip_name == "kdtlkangry":
        l_tgt = l_kn + body_up * (knee_r + 0.042) - body_right * 0.028 + body_fwd * 0.012
        out["Left"] = {
            "target_wr": l_tgt,
            "weight": 0.82,
            "pole_hint": -body_right * 0.75 - body_up * 0.45 - body_fwd * 0.30,
            "pole_hint_w": 0.25,
        }
        r_mid = chest + body_fwd * (chest_fwd + 0.05) + body_right * 0.05 - body_up * 0.05
        out["Right"] = {
            "target_wr": r_wr.lerp(r_mid, 0.35),
            "weight": 0.55,
            "pole_hint": body_right * 0.70 - body_up * 0.60,
            "pole_hint_w": 0.15,
        }

    # 4. Kneeling sad defeated talk: hands cleanly SEPARATED & hanging low/relaxed (ZERO crossing!)
    elif clip_name == "kdtlksad":
        center = 0.5 * (l_wr + r_wr)
        # Keep natural gentle breathing/sway from center, hang lower & cleanly separated ~20cm apart!
        base_pt = center + body_fwd * 0.020 - body_up * 0.055
        # Clamp safely above floor (Z >= 0.20m)
        if base_pt.z < 0.20:
            base_pt = mathutils.Vector((base_pt.x, base_pt.y, 0.20))
        l_tgt = base_pt - body_right * 0.105
        r_tgt = base_pt + body_right * 0.105
        cl = {
            "target_wr": l_tgt,
            "weight": 0.90,
            "pole_hint": -body_right * 0.75 - body_up * 0.62 - body_fwd * 0.15,
            "pole_hint_w": 0.38,
        }
        cr = {
            "target_wr": r_tgt,
            "weight": 0.90,
            "pole_hint": body_right * 0.75 - body_up * 0.62 - body_fwd * 0.15,
            "pole_hint_w": 0.38,
        }
        if l_hand_dir is not None:
            cl["wrist_align_from"] = l_hand_dir
            cl["wrist_align_to"] = (body_right * 0.22 + body_fwd * 0.38 - body_up * 0.88).normalized()
            cl["wrist_align_w"] = 0.78
        if r_hand_dir is not None:
            cr["wrist_align_from"] = r_hand_dir
            cr["wrist_align_to"] = (-body_right * 0.22 + body_fwd * 0.38 - body_up * 0.88).normalized()
            cr["wrist_align_w"] = 0.78
        out["Left"] = cl
        out["Right"] = cr

    # 5. Hood off / Hood on
    elif clip_name in ("offhood", "onhood"):
        win = (0.10, 0.24, 0.56, 0.72) if clip_name == "offhood" else (0.14, 0.26, 0.68, 0.80)
        w = 0.88 * eval_window_frac(k, n, win)
        if w > 1e-4:
            if clip_name == "offhood":
                fwd_off = (0.04 - 0.10 * cos_step((f_prog - 0.18) / 0.40))
            else:
                fwd_off = (-0.07 + 0.12 * cos_step((f_prog - 0.22) / 0.45))
            l_tgt = head + body_up * rig["head_crown_z"] - body_right * (head_r * 1.05) + body_fwd * fwd_off
            r_tgt = head + body_up * rig["head_crown_z"] + body_right * (head_r * 1.05) + body_fwd * fwd_off
            out["Left"] = {
                "target_wr": l_tgt,
                "weight": w,
                "pole_hint": -body_right * 0.9 + body_fwd * 0.35 - body_up * 0.2,
                "pole_hint_w": 0.25,
            }
            out["Right"] = {
                "target_wr": r_tgt,
                "weight": w,
                "pole_hint": body_right * 0.9 + body_fwd * 0.35 - body_up * 0.2,
                "pole_hint_w": 0.25,
            }

    # 6. Military Salute: rig-calibrated eyebrow landmark (fixed Mixamo head_brow_z=+0.122 + fixed thumb!)
    elif clip_name == "salute":
        w = 0.95 * eval_window_frac(k, n, (0.22, 0.36, 0.66, 0.78))
        if w > 1e-4:
            brow_pt = head + body_up * rig["head_brow_z"] + body_right * (head_r * 0.82) + body_fwd * (head_r * 0.82)
            r_tgt = head + body_up * (rig["head_brow_z"] - 0.022) + body_right * (head_r * 1.62) + body_fwd * (head_r * 0.58)
            c = {
                "target_wr": r_tgt,
                "weight": w,
                "pole_hint": body_right * 0.95 + body_fwd * 0.25 - body_up * 0.15,
                "pole_hint_w": 0.38,
            }
            if r_hand_dir is not None:
                c["wrist_align_from"] = r_hand_dir
                c["wrist_align_to"] = (brow_pt - r_tgt).normalized()
                c["wrist_align_w"] = 0.85 * w
            out["Right"] = c

    # 7. Fear / Cowering Recoil (horror): LIVE head_top tracking so BOTH hands shield tilted/turned head with ZERO clip!
    elif clip_name == "horror":
        head_top = pts.get("head_top")
        if head_top is not None and (head_top - head).length > 0.04:
            h_ax = (head_top - head).normalized()
            # Head center sits ~55% along head->crown (tracks ~90-deg forward pitch AND left yaw automatically!)
            head_center = head.lerp(head_top, 0.56)
        else:
            h_ax = body_fwd.copy()
            head_center = head + body_fwd * (head_r * 1.15)
        # Orthonormal head-local lateral axis (strictly outside BOTH ears/temples even when head turns left!)
        h_right = h_ax.cross(body_up)
        if h_right.length < 0.25:
            h_right = body_right.copy()
        else:
            h_right.normalize()
            if h_right.dot(body_right) < 0.0:
                h_right = -h_right
        # Place wrists cleanly OUTSIDE ears/temples (+6.5cm clearance beyond head_r!) and slightly below crown
        l_tgt = head_center - h_right * (head_r + 0.068) - body_up * 0.025 + h_ax * 0.015
        r_tgt = head_center + h_right * (head_r + 0.068) - body_up * 0.025 + h_ax * 0.015
        crown_in = head_center + h_ax * (head_r * 0.85) + body_up * (head_r * 0.78)
        cl = {
            "target_wr": l_tgt,
            "weight": 0.92,
            "pole_hint": -body_right * 0.65 + body_fwd * 0.60 - body_up * 0.45,
            "pole_hint_w": 0.55,
        }
        cr = {
            "target_wr": r_tgt,
            "weight": 0.92,
            "pole_hint": body_right * 0.65 + body_fwd * 0.60 - body_up * 0.45,
            "pole_hint_w": 0.55,
        }
        # Shield sides & top of head: palms face INWARD toward temples, fingers curve over crown!
        if R_l_wr_w is not None and l_hand_dir is not None and l_hand_up is not None:
            l_fd = (crown_in - l_tgt).normalized()
            l_up = (-h_ax * 0.75 + body_up * 0.65).normalized()
            cl["target_wr_rot"] = build_wrist_rot_for_socket(R_l_wr_w, l_hand_dir, l_hand_up, l_fd, l_up)
            cl["target_wr_rot_w"] = 0.82
        elif l_hand_dir is not None:
            cl["wrist_align_from"] = l_hand_dir
            cl["wrist_align_to"] = (crown_in - l_tgt).normalized()
            cl["wrist_align_w"] = 0.78
        if R_r_wr_w is not None and r_hand_dir is not None and r_hand_up is not None:
            r_fd = (crown_in - r_tgt).normalized()
            r_up = (-h_ax * 0.75 + body_up * 0.65).normalized()
            cr["target_wr_rot"] = build_wrist_rot_for_socket(R_r_wr_w, r_hand_dir, r_hand_up, r_fd, r_up)
            cr["target_wr_rot_w"] = 0.82
        elif r_hand_dir is not None:
            cr["wrist_align_from"] = r_hand_dir
            cr["wrist_align_to"] = (crown_in - r_tgt).normalized()
            cr["wrist_align_w"] = 0.78
        out["Left"] = cl
        out["Right"] = cr

    # 8. Force Choke:
    #    - Mixamo: keeps exact approved v4 height & grip!
    #    - Carth:  tighter/closer grip hugging his actual neck (no wide giant-neck gap)!
    elif clip_name == "choke":
        if rig.get("throat_z_from_head") is not None:
            throat_pt = head + body_up * rig["throat_z_from_head"]
            lat_off = neck_r + 0.036
            fwd_off = neck_r + rig["throat_fwd"]
            min_sh_fwd = 0.115
        else:
            throat_pt = neck.lerp(head, rig["throat_lerp"])
            lat_off = neck_r * 0.90   # tight 6.8cm lateral offset (down from 11.2cm!) -> hugs Carth's actual neck!
            fwd_off = neck_r + 0.036  # 11.2cm fwd (down from 17.1cm!) -> fingertips close tightly around windpipe!
            min_sh_fwd = 0.072
        l_tgt = throat_pt - body_right * lat_off + body_fwd * fwd_off
        r_tgt = throat_pt + body_right * lat_off + body_fwd * fwd_off
        sh_mid_fwd = 0.5 * (l_sh + r_sh).dot(body_fwd)
        if l_tgt.dot(body_fwd) < sh_mid_fwd + min_sh_fwd:
            l_tgt = l_tgt + body_fwd * (sh_mid_fwd + min_sh_fwd - l_tgt.dot(body_fwd))
        if r_tgt.dot(body_fwd) < sh_mid_fwd + min_sh_fwd:
            r_tgt = r_tgt + body_fwd * (sh_mid_fwd + min_sh_fwd - r_tgt.dot(body_fwd))
        cl = {
            "target_wr": l_tgt,
            "weight": 0.94,
            "pole_hint": -body_right * 0.92 - body_up * 0.38 + body_fwd * 0.18,
            "pole_hint_w": 0.72,
        }
        cr = {
            "target_wr": r_tgt,
            "weight": 0.94,
            "pole_hint": body_right * 0.92 - body_up * 0.38 + body_fwd * 0.18,
            "pole_hint_w": 0.72,
        }
        l_in = ((throat_pt + body_fwd * 0.015) - l_tgt).normalized()
        r_in = ((throat_pt + body_fwd * 0.015) - r_tgt).normalized()
        if R_l_wr_w is not None and l_hand_dir is not None and l_hand_up is not None:
            cl["target_wr_rot"] = build_wrist_rot_for_socket(R_l_wr_w, l_hand_dir, l_hand_up, l_in, body_up)
            cl["target_wr_rot_w"] = 0.88
        elif l_hand_dir is not None:
            cl["wrist_align_from"] = l_hand_dir
            cl["wrist_align_to"] = l_in
            cl["wrist_align_w"] = 0.85
        if R_r_wr_w is not None and r_hand_dir is not None and r_hand_up is not None:
            cr["target_wr_rot"] = build_wrist_rot_for_socket(R_r_wr_w, r_hand_dir, r_hand_up, r_in, body_up)
            cr["target_wr_rot_w"] = 0.88
        elif r_hand_dir is not None:
            cr["wrist_align_from"] = r_hand_dir
            cr["wrist_align_to"] = r_in
            cr["wrist_align_w"] = 0.85
        out["Left"] = cl
        out["Right"] = cr

    # 9. Left Hand Chop: UNDERSIDE SUPPORT CRADLE (knuckles DOWN, palm cradles underside, fingers wrap UP behind wrist!)
    #    - Mixamo: keeps exact approved v5 wrap!
    #    - Carth:  clears Carth's thick 5cm leather bracer cleanly (true palm surface outside cuff, ZERO bracer clipping!)
    elif clip_name == "lhandchop":
        w = 0.95 * eval_window_frac(k, n, (0.03, 0.06, 1.0, 1.0))
        if w > 1e-4:
            l_axis = (l_wr - l_el).normalized()
            up_perp = body_up - l_axis * body_up.dot(l_axis)
            up_perp = up_perp.normalized() if up_perp.length > 1e-4 else body_fwd.copy()
            left_perp = up_perp.cross(l_axis).normalized()
            thumb_dir = l_axis.copy()
            if rig["name"] == "kotor_carth":
                # Carth's right arm is 54.7cm long while raw left wrist hangs 60.3cm away -> gently pull Left wrist inward +11.5cm & +4.5cm up (order=0),
                # then cradle the solved left wrist cuff from underneath with Right arm (order=1) at comfortable ~46cm reach (ZERO bracer clipping!)
                l_inward = l_wr + body_right * 0.115 + body_up * 0.045
                out["Left"] = {
                    "target_wr": l_inward,
                    "weight": 0.90 * w,
                    "pole_hint": -body_right * 0.65 - body_up * 0.65 + body_fwd * 0.25,
                    "pole_hint_w": 0.35,
                    "order": 0,
                }
                out["Right"] = {
                    "dynamic": "l_wrist_cradle_carth",
                    "weight": w,
                    "pole_hint": body_right * 0.68 - body_up * 0.70 - body_fwd * 0.18,
                    "pole_hint_w": 0.52,
                    "order": 1,
                }
                return out
            else:
                l_fa_pt = l_el.lerp(l_wr, 0.74)
                fing_wrap = (left_perp * 0.92 + up_perp * 0.39).normalized()
                palm_contact = l_fa_pt - up_perp * (forearm_r * 0.82 + hand_t * 0.30) + left_perp * 0.012
                c = {
                    "target_wr": palm_contact - fing_wrap * (palm_len * 0.78),
                    "weight": w,
                    "pole_hint": body_right * 0.72 - body_up * 0.68 - body_fwd * 0.12,
                    "pole_hint_w": 0.52,
                }
                if R_r_wr_w is not None and r_hand_dir is not None and r_hand_up is not None:
                    R_clasp = build_wrist_rot_for_socket(R_r_wr_w, r_hand_dir, r_hand_up, fing_wrap, thumb_dir)
                    c["target_wr_rot"] = R_clasp
                    c["target_wr_rot_w"] = 0.95 * w
                    c["target_wr"] = palm_to_wrist_target(palm_contact, R_r_wr_w, R_clasp, r_palm_vec)
            out["Right"] = c

    # 10. Inject Medpac Stim (verified good!)
    elif clip_name == "inject":
        w = 0.94 * eval_window_frac(k, n, (0.34, 0.43, 0.66, 0.76))
        if w > 1e-4:
            lt_mid = l_th.lerp(l_kn, 0.44)
            l_tgt = lt_mid - body_right * (thigh_r + 0.012) + body_fwd * (thigh_r * 0.30) + body_up * 0.015
            out["Left"] = {
                "target_wr": l_tgt,
                "weight": w,
                "pole_hint": -body_right * 0.85 - body_fwd * 0.45 + body_up * 0.15,
                "pole_hint_w": 0.30,
            }

    # 11. Standing Meditation: RELAXED LOW ARMS + DOWNWARD-POINTING HANDS (palms facing each other, knuckles OUT, fingertips lightly touching, ZERO clip!)
    elif clip_name == "meditatestand":
        hip_line_z = 0.5 * (l_th.z + r_th.z)
        # Carth (17cm hand) is 10/10 at lat=0.102/up=0.148; Mixamo (19.5cm hand) uses lat=0.124/up=0.164 so tips meet identically with ZERO X-overlap!
        if rig["name"] == "kotor_carth":
            wr_lat, wr_up, tip_gap = 0.102, 0.148, 0.012
        else:
            wr_lat, wr_up, tip_gap = 0.124, 0.164, 0.018
        tip_meet = mathutils.Vector((hips.x, hips.y, hip_line_z - 0.095)) + body_fwd * (chest_fwd + 0.098)
        l_tgt = tip_meet - body_right * wr_lat + body_up * wr_up - body_fwd * 0.018
        r_tgt = tip_meet + body_right * wr_lat + body_up * wr_up - body_fwd * 0.018
        l_tip = tip_meet - body_right * tip_gap
        r_tip = tip_meet + body_right * tip_gap

        # Fingers (+Y) point steeply DOWN & INWARD to lightly touch at tip_meet;
        # Thumbs (+Z) point FORWARD-UP -> Left PALM (+X) faces RIGHT (+right), Right PALM (-X) faces LEFT (-right), KNUCKLES face OUTWARD!
        l_fing = (l_tip - l_tgt).normalized()
        r_fing = (r_tip - r_tgt).normalized()
        thumb_fwd_up = (body_fwd * 0.86 + body_up * 0.50).normalized()

        cl = {
            "target_wr": l_tgt,
            "weight": 0.95,
            "pole_hint": -body_right * 0.72 - body_up * 0.65 - body_fwd * 0.22,
            "pole_hint_w": 0.55,
        }
        cr = {
            "target_wr": r_tgt,
            "weight": 0.95,
            "pole_hint": body_right * 0.72 - body_up * 0.65 - body_fwd * 0.22,
            "pole_hint_w": 0.55,
        }
        if R_l_wr_w is not None and l_hand_dir is not None and l_hand_up is not None:
            cl["target_wr_rot"] = build_wrist_rot_for_socket(R_l_wr_w, l_hand_dir, l_hand_up, l_fing, thumb_fwd_up)
            cl["target_wr_rot_w"] = 0.94
        if R_r_wr_w is not None and r_hand_dir is not None and r_hand_up is not None:
            cr["target_wr_rot"] = build_wrist_rot_for_socket(R_r_wr_w, r_hand_dir, r_hand_up, r_fing, thumb_fwd_up)
            cr["target_wr_rot_w"] = 0.94
        out["Left"] = cl
        out["Right"] = cr

    # 12. Seated Meditation: wrists resting squarely on top of knees + O-mudra!
    elif clip_name == "meditate":
        l_tgt = l_kn + body_up * (knee_r + 0.022) - body_right * 0.012 + body_fwd * 0.010
        r_tgt = r_kn + body_up * (knee_r + 0.022) + body_right * 0.012 + body_fwd * 0.010
        out["Left"] = {
            "target_wr": l_tgt,
            "weight": 0.94,
            "pole_hint": -body_right * 0.80 - body_up * 0.55 - body_fwd * 0.20,
            "pole_hint_w": 0.28,
        }
        out["Right"] = {
            "target_wr": r_tgt,
            "weight": 0.94,
            "pole_hint": body_right * 0.80 - body_up * 0.55 - body_fwd * 0.20,
            "pole_hint_w": 0.28,
        }

    # 13. Seated Neutral (animloop01 & animloop01_front): palms cleanly on top of thighs/knees (thumb clears knee!)
    elif clip_name in ("animloop01", "animloop01_front"):
        l_tgt = l_th.lerp(l_kn, 0.70) + body_up * (knee_r + 0.042) - body_right * 0.032
        r_tgt = r_th.lerp(r_kn, 0.70) + body_up * (knee_r + 0.042) + body_right * 0.032
        out["Left"] = {
            "target_wr": l_tgt,
            "weight": 0.92,
            "pole_hint": -body_right * 0.80 - body_up * 0.50 - body_fwd * 0.25,
            "pole_hint_w": 0.25,
        }
        out["Right"] = {
            "target_wr": r_tgt,
            "weight": 0.92,
            "pole_hint": body_right * 0.80 - body_up * 0.50 - body_fwd * 0.25,
            "pole_hint_w": 0.25,
        }

    # 14. Seated Drinking (animloop02): FULL TABLE REACH (no thigh rubber-band!) + HIGHER CUP TILT (thumb at bottom lip, index near eyes!)
    elif clip_name == "animloop02":
        w_drink = 0.96 * eval_window_frac(k, n, (0.44, 0.56, 0.70, 0.82))
        if w_drink > 1e-4:
            # Place cup rim high & centered: thumb sits at bottom lip, curled index rises toward nose/between eyes!
            lip_pt = head + body_fwd * (head_r + 0.062) + body_up * (rig["head_mouth_z"] + 0.042)
            mouth_wr_tgt = lip_pt - body_right * 0.068 + body_fwd * 0.018 + body_up * 0.008
            cup_fing = (body_right * 0.66 + body_up * 0.66 + body_fwd * 0.35).normalized()
            cup_thumb = (-body_fwd * 0.76 + body_up * 0.64).normalized()
            cl = {
                "target_wr": mouth_wr_tgt,
                "weight": w_drink,
                "pole_hint": -body_right * 0.82 - body_up * 0.45 + body_fwd * 0.32,
                "pole_hint_w": 0.42,
            }
            if R_l_wr_w is not None and l_hand_dir is not None and l_hand_up is not None:
                cl["target_wr_rot"] = build_wrist_rot_for_socket(R_l_wr_w, l_hand_dir, l_hand_up, cup_fing, cup_thumb)
                cl["target_wr_rot_w"] = 0.88 * w_drink
            elif l_hand_dir is not None and l_hand_up is not None:
                cl["wrist_align_from"] = l_hand_dir
                cl["wrist_align_to"] = cup_fing
                cl["wrist_align_w"] = 0.88 * w_drink
                cl["wrist_up_from"] = l_hand_up
                cl["wrist_up_to"] = cup_thumb
                cl["wrist_up_w"] = 0.84 * w_drink
            out["Left"] = cl
        else:
            # Pure one-sided thigh non-penetration clearance ONLY (never pulls hand backward away from reaching table!)
            l_th_seg = l_th.lerp(l_kn, 0.62)
            horiz_dist = math.hypot(l_wr.x - l_th_seg.x, l_wr.y - l_th_seg.y)
            min_clear_z = l_th_seg.z + knee_r + 0.048
            if horiz_dist < 0.19 and l_wr.z < min_clear_z:
                prox = cos_step((0.19 - horiz_dist) / 0.09)
                l_lift = mathutils.Vector((l_wr.x, l_wr.y, min_clear_z))
                out["Left"] = {
                    "target_wr": l_lift,
                    "weight": 0.90 * prox,
                    "pole_hint": -body_right * 0.75 - body_up * 0.58 - body_fwd * 0.20,
                    "pole_hint_w": 0.25,
                }
        r_rest = r_th.lerp(r_kn, 0.68) + body_up * (knee_r + 0.048) + body_right * 0.032
        out["Right"] = {
            "target_wr": r_rest,
            "weight": 0.88,
            "pole_hint": body_right * 0.80 - body_up * 0.50 - body_fwd * 0.25,
            "pole_hint_w": 0.22,
        }

    # 15. Seated Pazaak (animloop03): ONE draw from left deck (NO bogus return-to-left-hand w2!) + clean right-thigh rest!
    elif clip_name == "animloop03":
        w1 = 0.88 * eval_window_frac(k, n, (0.24, 0.32, 0.40, 0.48))
        w_th = 0.90 * (1.0 - eval_window_frac(k, n, (0.14, 0.24, 0.74, 0.86)))
        if w1 > 1e-4:
            deck_tgt = l_wr + body_right * 0.142 + body_up * 0.068 + body_fwd * 0.032
            cr = {
                "target_wr": deck_tgt,
                "weight": w1,
                "pole_hint": body_right * 0.82 - body_up * 0.50,
                "pole_hint_w": 0.25,
                "order": 1,
            }
            if r_hand_dir is not None:
                cr["wrist_align_from"] = r_hand_dir
                cr["wrist_align_to"] = (-body_right * 0.85 - body_up * 0.45 + body_fwd * 0.15).normalized()
                cr["wrist_align_w"] = 0.72 * w1
            out["Right"] = cr
        elif w_th > 1e-4:
            # Clean right-thigh rest before drawing & straight after placing card (ZERO Carth thigh clipping!)
            r_rest = r_th.lerp(r_kn, 0.68) + body_up * (knee_r + 0.056) + body_right * 0.038
            out["Right"] = {
                "target_wr": r_rest,
                "weight": w_th,
                "pole_hint": body_right * 0.80 - body_up * 0.52 - body_fwd * 0.22,
                "pole_hint_w": 0.28,
            }

    # 16. Force Crush (verified good!)
    elif clip_name == "forcecrush":
        w = 0.90 * eval_window_frac(k, n, (0.14, 0.25, 0.68, 0.84))
        if w > 1e-4:
            tgt = leveled_aim_target(r_sh, r_wr, L_arm_r, elev_deg=-4.5, yaw_deg=0.0, reach_frac=0.90)
            out["Right"] = {
                "target_wr": tgt,
                "weight": w,
                "pole_hint": body_right * 0.55 - body_up * 0.80,
                "pole_hint_w": 0.25,
            }

    # 17. Wrist Rocket (b11a3): LEFT ARM extends at clean chest height (-14 deg), RIGHT INDEX taps LEFT FOREARM!
    elif clip_name == "b11a3":
        w_aim = 0.92 * eval_window_frac(k, n, (0.22, 0.34, 1.0, 1.0))
        if w_aim > 1e-4:
            tgt_l = leveled_aim_target(l_sh, l_wr, L_arm_l, elev_deg=-14.0, yaw_deg=+4.0, reach_frac=0.86)
            out["Left"] = {
                "target_wr": tgt_l,
                "weight": w_aim,
                "pole_hint": -body_right * 0.45 - body_up * 0.88,
                "pole_hint_w": 0.38,
                "order": 0,
            }
        # Right hand reaches across below face level and presses launcher button squarely on LEFT forearm!
        w_tap = 0.95 * eval_window_frac(k, n, (0.60, 0.69, 0.85, 0.94))
        if w_tap > 1e-4:
            out["Right"] = {
                "dynamic": "l_forearm_tap",
                "weight": w_tap,
                "pole_hint": body_right * 0.55 - body_up * 0.85 + body_fwd * 0.15,
                "pole_hint_w": 0.52,
                "order": 1,
            }

    # 18. Stun Baton Cross-Draw (g1w1): exact zero-teleport left-hip belt grab
    elif clip_name == "g1w1":
        hip_line = 0.5 * (l_th + r_th)
        w_grab = 0.94 * eval_window_frac(k, n, (0.11, 0.18, 0.23, 0.31))
        if w_grab > 1e-4:
            h_pos, _, _ = get_holster_pose(hips, body_fwd, body_right, body_up, rig, "L", "baton", False, hip_line=hip_line)
            r_tgt = h_pos - (r_palm_vec if r_palm_vec is not None else mathutils.Vector((0, 0, 0)))
            out["Right"] = {
                "target_wr": r_tgt,
                "weight": w_grab,
                "pole_hint": body_right * 0.65 - body_up * 0.70 + body_fwd * 0.25,
                "pole_hint_w": 0.25,
            }

    # 19. Single Lightsaber Guard (g2r1): upright hilt orientation + locked colinear 2-hand grip on BOTH skeletons!
    elif clip_name == "g2r1":
        hilt_up_tgt = (body_up * 0.93 + body_fwd * 0.32 - body_right * 0.14).normalized()
        r_fing_raw = body_fwd * 0.72 - body_right * 0.68
        r_fing_tgt = (r_fing_raw - hilt_up_tgt * r_fing_raw.dot(hilt_up_tgt)).normalized()
        if R_r_wr_w is not None and r_hand_dir is not None and r_hand_up is not None:
            out["Right"] = {
                "target_wr": None,
                "weight": 0.0,
                "target_wr_rot": build_wrist_rot_for_socket(R_r_wr_w, r_hand_dir, r_hand_up, r_fing_tgt, hilt_up_tgt),
                "target_wr_rot_w": 0.78,
                "order": 0,
            }
        out["Left"] = {
            "dynamic": "r_saber_lower_hilt",
            "weight": 0.94,
            "pole_hint": -body_right * 0.75 - body_up * 0.60,
            "pole_hint_w": 0.32,
            "order": 1,
        }

    # 20. Single Lightsaber Draw (g2w1): Force-Pull from belt-to-thigh clip into right hand (ZERO snap!) + vertical colinear 2-hand guard!
    elif clip_name == "g2w1":
        # Natural Force-summon reach: right hand sweeps cleanly in front of left waist/hip to catch the flying hilt (NO 150-deg twist!)
        w_catch = 0.78 * eval_window_frac(k, n, (0.10, 0.19, 0.27, 0.36))
        w_guard = eval_window_frac(k, n, (0.27, 0.40, 1.0, 1.0))
        cr = None
        if w_catch > 1e-4:
            hip_line = 0.5 * (l_th + r_th)
            catch_pt = mathutils.Vector((hips.x, hips.y, hip_line.z + 0.10)) - body_right * 0.08 + body_fwd * (chest_fwd + 0.14)
            cr = {
                "target_wr": catch_pt,
                "weight": w_catch,
                "pole_hint": body_right * 0.62 - body_up * 0.72 + body_fwd * 0.28,
                "pole_hint_w": 0.55,
                "order": 0,
            }
        if w_guard > 1e-4 and R_r_wr_w is not None and r_hand_dir is not None and r_hand_up is not None:
            hilt_up_tgt = (body_up * 0.93 + body_fwd * 0.32 - body_right * 0.14).normalized()
            r_fing_raw = body_fwd * 0.72 - body_right * 0.68
            r_fing_tgt = (r_fing_raw - hilt_up_tgt * r_fing_raw.dot(hilt_up_tgt)).normalized()
            if cr is None:
                cr = {"target_wr": None, "weight": 0.0, "order": 0}
            cr["target_wr_rot"] = build_wrist_rot_for_socket(R_r_wr_w, r_hand_dir, r_hand_up, r_fing_tgt, hilt_up_tgt)
            cr["target_wr_rot_w"] = 0.80 * w_guard
        if cr is not None:
            out["Right"] = cr

        w_join = 0.95 * eval_window_frac(k, n, (0.33, 0.44, 1.0, 1.0))
        if w_join > 1e-4:
            out["Left"] = {
                "dynamic": "r_saber_lower_hilt",
                "weight": w_join,
                "pole_hint": -body_right * 0.75 - body_up * 0.60,
                "pole_hint_w": 0.35,
                "order": 1,
            }

    # 21. Dual Lightsaber Draw (g4w1): Retain 100% raw mocap cross-draw, sweeping uncross, & exact ready stance!
    #     Open hands catch Force-pulled hilts from opposite hips (0.04..0.17), clutch closed (0.17..0.30),
    #     and execute ONE smooth 360-deg outboard forward flourish DURING the uncrossing sweep into ready stance!
    elif clip_name == "g4w1":
        # Apply ONE smooth 360-deg outboard wheel spin ONLY in Layer 1 (Carth retargets 1:1 -> zero 720-deg doubling!)
        # and end at 360 deg == 0 deg so BOTH characters finish in the 100% exact raw mocap ready stance!
        if apply_additive_twirl:
            # Right arm uncrosses earlier (0.32..0.68); Left arm sweeps its high mocap arc slightly later (0.40..0.76)
            if 0.32 < f_prog < 0.68:
                u_r = cos_step((f_prog - 0.32) / 0.36)
                ang_r = 2.0 * math.pi * u_r
                r_ax = (-body_right * 0.94 - body_fwd * 0.30 + body_up * 0.12).normalized()
                out["Right"] = {
                    "target_wr": None,
                    "weight": 0.0,
                    "wrist_delta_world": mathutils.Quaternion(r_ax, ang_r).to_matrix(),
                }
            if 0.40 < f_prog < 0.76:
                u_l = cos_step((f_prog - 0.40) / 0.36)
                ang_l = 2.0 * math.pi * u_l
                l_ax = (-body_right * 0.90 + body_fwd * 0.42 - body_up * 0.10).normalized()
                out["Left"] = {
                    "target_wr": None,
                    "weight": 0.0,
                    "wrist_delta_world": mathutils.Quaternion(l_ax, ang_l).to_matrix(),
                }

    # 22. Single Blaster Ready Aim (g5r1)
    elif clip_name == "g5r1":
        tgt = leveled_aim_target(r_sh, r_wr, L_arm_r, elev_deg=-4.0, yaw_deg=-2.0, reach_frac=0.87)
        c = {
            "target_wr": tgt,
            "weight": 0.94,
            "pole_hint": body_right * 0.55 - body_up * 0.82,
            "pole_hint_w": 0.32,
        }
        if R_r_wr_w is not None and r_weapon_fwd is not None and r_hand_up is not None:
            R_aim = build_wrist_rot_for_socket(R_r_wr_w, r_weapon_fwd, r_hand_up, (body_fwd - body_up * 0.04).normalized(), body_up)
            c["target_wr_rot"] = R_aim
            c["target_wr_rot_w"] = 0.94
        out["Right"] = c

    # 23. Single Blaster Same-Side Thigh Holster Draw (g5w1 — verified good, now with continuous pole!)
    elif clip_name == "g5w1":
        h_pos, h_bar, h_up = get_holster_pose(hips, body_fwd, body_right, body_up, rig, "R", "blaster", False)
        aim_tgt = leveled_aim_target(r_sh, r_wr, L_arm_r, elev_deg=-3.5, yaw_deg=-1.5, reach_frac=0.88)

        R_hol = build_wrist_rot_for_socket(R_r_wr_w, r_weapon_fwd, r_hand_up, h_bar, h_up) if (R_r_wr_w and r_weapon_fwd and r_hand_up) else None
        R_aim = build_wrist_rot_for_socket(R_r_wr_w, r_weapon_fwd, r_hand_up, (body_fwd - body_up * 0.03).normalized(), body_up) if (R_r_wr_w and r_weapon_fwd and r_hand_up) else None

        pole_hol = (body_right * 0.35 - body_fwd * 0.72 - body_up * 0.60).normalized()
        pole_aim = (body_right * 0.38 - body_fwd * 0.38 - body_up * 0.84).normalized()

        if f_prog <= 0.24:
            w_g = 0.98 * cos_step((f_prog - 0.06) / 0.14) if f_prog > 0.06 else 0.0
            if w_g > 1e-4:
                wr_hol_pos = palm_to_wrist_target(h_pos, R_r_wr_w, R_hol, r_palm_vec)
                c = {"target_wr": wr_hol_pos, "weight": w_g, "pole_hint": pole_hol, "pole_hint_w": 0.75}
                if R_hol is not None:
                    c["target_wr_rot"] = R_hol
                    c["target_wr_rot_w"] = 0.96 * w_g
                out["Right"] = c
        elif f_prog < 0.56:
            u = cos_step((f_prog - 0.24) / 0.32)
            wr_hol_pos = palm_to_wrist_target(h_pos, R_r_wr_w, R_hol, r_palm_vec)
            clear_pt = wr_hol_pos + body_up * 0.17 + body_fwd * 0.06
            p_sweep = (1.0 - u) ** 2 * wr_hol_pos + 2.0 * (1.0 - u) * u * clear_pt + (u ** 2) * aim_tgt
            c = {"target_wr": p_sweep, "weight": 0.96, "pole_hint": pole_hol.lerp(pole_aim, u).normalized(), "pole_hint_w": 0.78}
            if R_hol is not None and R_aim is not None:
                c["target_wr_rot"] = slerp_mat3(R_hol, R_aim, u)
                c["target_wr_rot_w"] = 0.96
            out["Right"] = c
        else:
            c = {"target_wr": aim_tgt, "weight": 0.95, "pole_hint": pole_aim, "pole_hint_w": 0.75}
            if R_aim is not None:
                c["target_wr_rot"] = R_aim
                c["target_wr_rot_w"] = 0.95
            out["Right"] = c

    # 24. Single Blaster Cross-Draw (g5w1_cross):
    #     ONE single continuous fluid motion (0.52..0.94) with ZERO midpoint pause:
    #     - Cubic Bezier pulls forward & upward outside left thigh first (ZERO hip/thigh clipping),
    #       then sweeps continuously upward & right into aim_tgt without stopping.
    #     - Wrist clockwise upward-knuckle fold (R_hol -> R_mid -> R_aim) begins smoothly right as
    #       muzzle clears thigh (t=0.12) and progresses in lockstep with forearm/shoulder rise to aim!
    elif clip_name == "g5w1_cross":
        h_pos, h_bar, h_up = get_holster_pose(hips, body_fwd, body_right, body_up, rig, "L", "blaster", True)
        aim_tgt = leveled_aim_target(r_sh, r_wr, L_arm_r, elev_deg=-3.5, yaw_deg=-1.5, reach_frac=0.88)

        R_hol = build_wrist_rot_for_socket(R_r_wr_w, r_weapon_fwd, r_hand_up, h_bar, h_up) if (R_r_wr_w and r_weapon_fwd and r_hand_up) else None
        R_aim = build_wrist_rot_for_socket(R_r_wr_w, r_weapon_fwd, r_hand_up, (body_fwd - body_up * 0.03).normalized(), body_up) if (R_r_wr_w and r_weapon_fwd and r_hand_up) else None
        # Anatomical upward-knuckle fold midpoint: barrel points FORWARD-DOWN, sights point LEFT (-body_right), KNUCKLES face STRAIGHT UP (+body_up)!
        mid_bar = (body_fwd * 0.92 - body_up * 0.34 - body_right * 0.14).normalized()
        mid_up = (-body_right * 0.96 + body_up * 0.28).normalized()
        R_mid = build_wrist_rot_for_socket(R_r_wr_w, r_weapon_fwd, r_hand_up, mid_bar, mid_up) if (R_r_wr_w and r_weapon_fwd and r_hand_up) else None
        wr_hol_pos = palm_to_wrist_target(h_pos, R_r_wr_w, R_hol, r_palm_vec)

        # Cubic Bezier control points:
        # P1 leaves holster straight FORWARD & UP outside left thigh/hip (ZERO inward hip clipping!)
        # P2 arcs smoothly forward & upward across front of chest directly into aim_tgt with zero pause!
        p1_ctrl = wr_hol_pos + body_fwd * 0.34 + body_up * 0.24
        p2_ctrl = aim_tgt - body_right * 0.14 + body_fwd * 0.08 - body_up * 0.05

        pole_hol = (body_right * 0.58 - body_up * 0.76 + body_fwd * 0.26).normalized()
        pole_aim = (body_right * 0.42 - body_up * 0.84 - body_fwd * 0.30).normalized()

        if f_prog <= 0.52:
            w_g = 0.98 * cos_step((f_prog - 0.30) / 0.19) if f_prog > 0.30 else 0.0
            if w_g > 1e-4:
                c = {"target_wr": wr_hol_pos, "weight": w_g, "pole_hint": pole_hol, "pole_hint_w": 0.84}
                if R_hol is not None:
                    c["target_wr_rot"] = R_hol
                    c["target_wr_rot_w"] = 0.96 * w_g
                out["Right"] = c
        elif f_prog < 0.94:
            # Single fluid sweep: arm/forearm/shoulder rise continuously while wrist folds clockwise in unison!
            t = (f_prog - 0.52) / 0.42
            u_pos = cos_step(t)
            u_rot = cos_step(max(0.0, (t - 0.12) / 0.88))
            omt = 1.0 - u_pos
            p_cur = (
                (omt ** 3) * wr_hol_pos
                + 3.0 * (omt ** 2) * u_pos * p1_ctrl
                + 3.0 * omt * (u_pos ** 2) * p2_ctrl
                + (u_pos ** 3) * aim_tgt
            )
            c = {"target_wr": p_cur, "weight": 0.96, "pole_hint": pole_hol.lerp(pole_aim, u_pos).normalized(), "pole_hint_w": 0.86}
            if R_hol is not None and R_mid is not None and R_aim is not None:
                R_a = slerp_mat3(R_hol, R_mid, u_rot)
                R_b = slerp_mat3(R_mid, R_aim, u_rot)
                c["target_wr_rot"] = slerp_mat3(R_a, R_b, u_rot)
                c["target_wr_rot_w"] = 0.96
            out["Right"] = c
        else:
            c = {"target_wr": aim_tgt, "weight": 0.95, "pole_hint": pole_aim, "pole_hint_w": 0.84}
            if R_aim is not None:
                c["target_wr_rot"] = R_aim
                c["target_wr_rot_w"] = 0.95
            out["Right"] = c

    # 25. Dual Blaster Ready Aim (g6r1)
    elif clip_name == "g6r1":
        tgt_r = leveled_aim_target(r_sh, r_wr, L_arm_r, elev_deg=-5.0, yaw_deg=-2.0, reach_frac=0.86)
        tgt_l = leveled_aim_target(l_sh, l_wr, L_arm_l, elev_deg=-5.0, yaw_deg=+2.0, reach_frac=0.86)
        cr = {"target_wr": tgt_r, "weight": 0.92, "pole_hint": body_right * 0.42 - body_up * 0.84 - body_fwd * 0.32, "pole_hint_w": 0.78}
        cl = {"target_wr": tgt_l, "weight": 0.92, "pole_hint": -body_right * 0.42 - body_up * 0.84 - body_fwd * 0.32, "pole_hint_w": 0.78}
        if R_r_wr_w and r_weapon_fwd and r_hand_up:
            cr["target_wr_rot"] = build_wrist_rot_for_socket(R_r_wr_w, r_weapon_fwd, r_hand_up, (body_fwd - body_up * 0.04).normalized(), body_up)
            cr["target_wr_rot_w"] = 0.92
        if R_l_wr_w and l_weapon_fwd and l_hand_up:
            cl["target_wr_rot"] = build_wrist_rot_for_socket(R_l_wr_w, l_weapon_fwd, l_hand_up, (body_fwd - body_up * 0.04).normalized(), body_up)
            cl["target_wr_rot_w"] = 0.92
        out["Right"] = cr
        out["Left"] = cl

    # 26. Dual Blaster Holster Draw (g6w1) — 100% CONTINUOUS DETERMINISTIC ELBOW POLE (ZERO elbow pop, ZERO 360-deg orbit!)
    elif clip_name == "g6w1":
        rh_pos, rh_bar, rh_up = get_holster_pose(hips, body_fwd, body_right, body_up, rig, "R", "blaster", False)
        lh_pos, lh_bar, lh_up = get_holster_pose(hips, body_fwd, body_right, body_up, rig, "L", "blaster", False)
        aim_r = leveled_aim_target(r_sh, r_wr, L_arm_r, elev_deg=-4.5, yaw_deg=-2.0, reach_frac=0.87)
        aim_l = leveled_aim_target(l_sh, l_wr, L_arm_l, elev_deg=-4.5, yaw_deg=+2.0, reach_frac=0.87)

        R_r_hol = build_wrist_rot_for_socket(R_r_wr_w, r_weapon_fwd, r_hand_up, rh_bar, rh_up) if (R_r_wr_w and r_weapon_fwd and r_hand_up) else None
        R_l_hol = build_wrist_rot_for_socket(R_l_wr_w, l_weapon_fwd, l_hand_up, lh_bar, lh_up) if (R_l_wr_w and l_weapon_fwd and l_hand_up) else None
        R_r_aim = build_wrist_rot_for_socket(R_r_wr_w, r_weapon_fwd, r_hand_up, (body_fwd - body_up * 0.04).normalized(), body_up) if (R_r_wr_w and r_weapon_fwd and r_hand_up) else None
        R_l_aim = build_wrist_rot_for_socket(R_l_wr_w, l_weapon_fwd, l_hand_up, (body_fwd - body_up * 0.04).normalized(), body_up) if (R_l_wr_w and l_weapon_fwd and l_hand_up) else None

        wr_r_hol = palm_to_wrist_target(rh_pos, R_r_wr_w, R_r_hol, r_palm_vec)
        wr_l_hol = palm_to_wrist_target(lh_pos, R_l_wr_w, R_l_hol, l_palm_vec)

        # Strictly BEHIND & BELOW shoulder-to-wrist line the ENTIRE draw (pole_hint_w=0.96 overrides flipping raw mocap elbow!)
        pole_r_hol = (body_right * 0.24 - body_fwd * 0.72 - body_up * 0.65).normalized()
        pole_l_hol = (-body_right * 0.24 - body_fwd * 0.72 - body_up * 0.65).normalized()
        pole_r_aim = (body_right * 0.30 - body_fwd * 0.42 - body_up * 0.85).normalized()
        pole_l_aim = (-body_right * 0.30 - body_fwd * 0.42 - body_up * 0.85).normalized()

        if f_prog <= 0.06:
            cr = {"target_wr": wr_r_hol, "weight": 0.96, "pole_hint": pole_r_hol, "pole_hint_w": 0.96}
            cl = {"target_wr": wr_l_hol, "weight": 0.96, "pole_hint": pole_l_hol, "pole_hint_w": 0.96}
            if R_r_hol: cr["target_wr_rot"] = R_r_hol; cr["target_wr_rot_w"] = 0.96
            if R_l_hol: cl["target_wr_rot"] = R_l_hol; cl["target_wr_rot_w"] = 0.96
            out["Right"] = cr; out["Left"] = cl
        elif f_prog < 0.34:
            # Smooth continuous 0.06..0.34 pull-out (gentler upward clear + continuous pole -> ZERO elbow pop & ZERO orbit!)
            u = cos_step((f_prog - 0.06) / 0.28)
            clr_r = wr_r_hol + body_up * 0.14 + body_fwd * 0.14 + body_right * 0.02
            clr_l = wr_l_hol + body_up * 0.14 + body_fwd * 0.14 - body_right * 0.02
            pr = (1.0 - u) ** 2 * wr_r_hol + 2.0 * (1.0 - u) * u * clr_r + (u ** 2) * aim_r
            pl = (1.0 - u) ** 2 * wr_l_hol + 2.0 * (1.0 - u) * u * clr_l + (u ** 2) * aim_l
            cr = {"target_wr": pr, "weight": 0.96, "pole_hint": pole_r_hol.lerp(pole_r_aim, u).normalized(), "pole_hint_w": 0.96}
            cl = {"target_wr": pl, "weight": 0.96, "pole_hint": pole_l_hol.lerp(pole_l_aim, u).normalized(), "pole_hint_w": 0.96}
            if R_r_hol and R_r_aim: cr["target_wr_rot"] = slerp_mat3(R_r_hol, R_r_aim, u); cr["target_wr_rot_w"] = 0.96
            if R_l_hol and R_l_aim: cl["target_wr_rot"] = slerp_mat3(R_l_hol, R_l_aim, u); cl["target_wr_rot_w"] = 0.96
            out["Right"] = cr; out["Left"] = cl
        else:
            cr = {"target_wr": aim_r, "weight": 0.95, "pole_hint": pole_r_aim, "pole_hint_w": 0.94}
            cl = {"target_wr": aim_l, "weight": 0.95, "pole_hint": pole_l_aim, "pole_hint_w": 0.94}
            if R_r_aim: cr["target_wr_rot"] = R_r_aim; cr["target_wr_rot_w"] = 0.95
            if R_l_aim: cl["target_wr_rot"] = R_l_aim; cl["target_wr_rot_w"] = 0.95
            out["Right"] = cr; out["Left"] = cl

    return out


def resolve_dynamic_target(
    dyn_tag: str,
    p_prim_el: mathutils.Vector,
    p_prim_wr: mathutils.Vector,
    body_up: mathutils.Vector,
    body_right: mathutils.Vector,
    r_hilt_down: mathutils.Vector,
    rig: dict,
    p_prim_palm: mathutils.Vector = None,
    sec_palm_vec: mathutils.Vector = None,
):
    """Computes secondary arm IK targets after primary arm IK has solved."""
    if dyn_tag == "l_forearm_tap":
        # b11a3: RIGHT index fingertip taps squarely on top of LEFT forearm wrist-rocket launcher!
        tap_pt = p_prim_el.lerp(p_prim_wr, 0.56) + body_up * (rig["forearm_r"] + 0.015)
        # Back right wrist up-right by ~9.5cm (palm + straight index finger length) so index tip presses button cleanly!
        return tap_pt + body_right * 0.088 + body_up * 0.042
    if dyn_tag == "r_saber_lower_hilt":
        axis = r_hilt_down.normalized() if (r_hilt_down is not None and r_hilt_down.length > 1e-4) else (-body_up)
        hilt_origin = p_prim_palm if p_prim_palm is not None else p_prim_wr
        hilt_grab_pt = hilt_origin + axis * rig["hilt_off"]
        if sec_palm_vec is not None:
            return hilt_grab_pt - sec_palm_vec
        return hilt_grab_pt
    return None
