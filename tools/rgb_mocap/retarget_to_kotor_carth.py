"""
retarget_to_kotor_carth.py — Retargets polished Mixamo (passive_marker_man) animations
directly onto KOTOR 1's canonical `s_female02` supermodel skeleton (used by vanilla Carth
`p_carthbb`/`p_carthba` + `p_carthh`), injects them bit-exact into `s_female02.glb` +
`s_female02.kjkmdl.toml`, and compiles a game-ready `s_female02.mdl`/`s_female02.mdx`
mod folder via `kjk.exe mdl pack`.

Usage (via Blender 4.5):
  blender --background --python retarget_to_kotor_carth.py -- --sample
  blender --background --python retarget_to_kotor_carth.py -- --all
"""

import argparse
import json
import math
import struct
import subprocess
import sys
import tomllib
from pathlib import Path

import bpy
import mathutils

KJK_EXE = Path(r"C:\Users\O2K\kjk\target\release\kjk.exe")
POLISHED_ROOT = Path(r"C:\RGBMoCap\library\male\pmm_polished_v1")
SFEMALE02_KIT = Path(r"C:\RGBMoCap\kotor_carth_test\sfemale02_kit")
WORK_OUT = Path(r"C:\RGBMoCap\kotor_carth_test\build_smocap")
MOD_OUT = Path(r"C:\RGBMoCap\kotor_carth_test\mod_mocap_carth")

SAMPLE_CLIPS = [
    "pause1", "walk", "run", "tlknorm", "nodyes",
    "bow", "g2w1", "g2r1", "g5r1", "forcerage", "meditate",
]

# Mixamo bone -> KOTOR s_female02 node mapping
BONE_MAP = {
    "rootdummy":  "mixamorig:Hips",
    "torso_g":    "mixamorig:Spine",
    "torsoupr_g": "mixamorig:Spine2",
    "neck_g":     "mixamorig:Neck",
    "head_g":     "mixamorig:Head",
    # Legs
    "lthigh_g":   "mixamorig:LeftUpLeg",
    "lshin_g":    "mixamorig:LeftLeg",
    "lfoot_g":    "mixamorig:LeftFoot",
    "lfoott_g":   "mixamorig:LeftToeBase",
    "rthigh_g":   "mixamorig:RightUpLeg",
    "rshin_g":    "mixamorig:RightLeg",
    "rfoot_g":    "mixamorig:RightFoot",
    "rfoott_g":   "mixamorig:RightToeBase",
    # Arms
    "lcollar_g":  "mixamorig:LeftShoulder",
    "lbicep_g":   "mixamorig:LeftArm",
    "lforearm_g": "mixamorig:LeftForeArm",
    "lhand_g":    "mixamorig:LeftHand",
    "rcollar_g":  "mixamorig:RightShoulder",
    "rbicep_g":   "mixamorig:RightArm",
    "rforearm_g": "mixamorig:RightForeArm",
    "rhand_g":    "mixamorig:RightHand",
    # Fingers (KOTOR has 2 phalanges per finger: base b_g + tip t_g)
    "lafngrb_g":  "mixamorig:LeftHandIndex1",
    "lafngrt_g":  "mixamorig:LeftHandIndex2",
    "lbfngrb_g":  "mixamorig:LeftHandMiddle1",
    "lbfngrt_g":  "mixamorig:LeftHandMiddle2",
    "lcfngrb_g":  "mixamorig:LeftHandRing1",
    "lcfngrt_g":  "mixamorig:LeftHandRing2",
    "ldfngrb_g":  "mixamorig:LeftHandPinky1",
    "ldfngrt_g":  "mixamorig:LeftHandPinky2",
    "lthumbb_g":  "mixamorig:LeftHandThumb1",
    "lthumbt_g":  "mixamorig:LeftHandThumb2",
    "rafngrb_g":  "mixamorig:RightHandIndex1",
    "rafngrt_g":  "mixamorig:RightHandIndex2",
    "rbfngrb_g":  "mixamorig:RightHandMiddle1",
    "rbfngrt_g":  "mixamorig:RightHandMiddle2",
    "rcfngrb_g":  "mixamorig:RightHandRing1",
    "rcfngrt_g":  "mixamorig:RightHandRing2",
    "rdfngrb_g":  "mixamorig:RightHandPinky1",
    "rdfngrt_g":  "mixamorig:RightHandPinky2",
    "rthumbb_g":  "mixamorig:RightHandThumb1",
    "rthumbt_g":  "mixamorig:RightHandThumb2",
}

# Child node used to determine each KOTOR bone's rest axis direction for fine alignment
KOTOR_DIR_CHILD = {
    "lthigh_g": "lshin_g", "lshin_g": "lfoot_g", "lfoot_g": "lfoott_g",
    "rthigh_g": "rshin_g", "rshin_g": "rfoot_g", "rfoot_g": "rfoott_g",
    "lcollar_g": "lbicep_g", "lbicep_g": "lbicepl_g", "lforearm_g": "lhand_g",
    "rcollar_g": "rbicep_g", "rbicep_g": "rbicepl_g", "rforearm_g": "rhand_g",
    "lhand_g": "lbfngrb_g", "rhand_g": "rbfngrb_g",
    "lafngrb_g": "lafngrt_g", "lbfngrb_g": "lbfngrt_g", "lcfngrb_g": "lcfngrt_g", "ldfngrb_g": "ldfngrt_g", "lthumbb_g": "lthumbt_g",
    "rafngrb_g": "rafngrt_g", "rbfngrb_g": "rbfngrt_g", "rcfngrb_g": "rcfngrt_g", "rdfngrb_g": "rdfngrt_g", "rthumbb_g": "rthumbt_g",
}

LEFT_ARM_BONES = {
    "mixamorig:LeftShoulder", "mixamorig:LeftArm", "mixamorig:LeftForeArm", "mixamorig:LeftHand",
    "mixamorig:LeftHandIndex1", "mixamorig:LeftHandIndex2", "mixamorig:LeftHandMiddle1", "mixamorig:LeftHandMiddle2",
    "mixamorig:LeftHandRing1", "mixamorig:LeftHandRing2", "mixamorig:LeftHandPinky1", "mixamorig:LeftHandPinky2",
    "mixamorig:LeftHandThumb1", "mixamorig:LeftHandThumb2",
}
RIGHT_ARM_BONES = {
    "mixamorig:RightShoulder", "mixamorig:RightArm", "mixamorig:RightForeArm", "mixamorig:RightHand",
    "mixamorig:RightHandIndex1", "mixamorig:RightHandIndex2", "mixamorig:RightHandMiddle1", "mixamorig:RightHandMiddle2",
    "mixamorig:RightHandRing1", "mixamorig:RightHandRing2", "mixamorig:RightHandPinky1", "mixamorig:RightHandPinky2",
    "mixamorig:RightHandThumb1", "mixamorig:RightHandThumb2",
}

# Blender canonical (-Y fwd, +Z up) -> KOTOR (+Y fwd, +Z up) is pure 180 deg around Z
R_B2K = mathutils.Matrix.Rotation(math.pi, 3, "Z")


def kotor_to_gltf_vec3(v):
    """Exact match to crates/odyssey_mdl/src/coord.rs: (x, y, z) -> (x, z, -y)."""
    return [float(v[0]), float(v[2]), float(-v[1])]


def kotor_wxyz_to_gltf_xyzw(q_wxyz):
    """Exact match to crates/odyssey_mdl/src/coord.rs."""
    q = mathutils.Quaternion(q_wxyz).normalized()
    vx, vy, vz = kotor_to_gltf_vec3((q.x, q.y, q.z))
    return [vx, vy, vz, float(q.w)]


def shortest_arc_mat3(u: mathutils.Vector, v: mathutils.Vector) -> mathutils.Matrix:
    u = u.normalized()
    v = v.normalized()
    dot = max(-1.0, min(1.0, u.dot(v)))
    if dot > 0.999999:
        return mathutils.Matrix.Identity(3)
    if dot < -0.999999:
        ortho = mathutils.Vector((1, 0, 0)) if abs(u.x) < 0.9 else mathutils.Vector((0, 1, 0))
        axis = u.cross(ortho).normalized()
        return mathutils.Quaternion(axis, math.pi).to_matrix()
    return u.rotation_difference(v).to_matrix()


def load_kotor_skeleton(toml_path: Path):
    data = tomllib.loads(toml_path.read_text(encoding="utf-8"))
    nodes = {}
    order = []
    for n in data["nodes"]:
        name = n["name"]
        nodes[name] = {
            "name": name,
            "parent": n.get("parent"),
            "pos": mathutils.Vector(n["position"]),
            "rot_local": mathutils.Quaternion(n["orientation"]).normalized().to_matrix(),
            "q_local": mathutils.Quaternion(n["orientation"]).normalized(),
        }
        order.append(name)

    # Topological order (parent before child)
    world_pos = {}
    world_rot = {}

    def resolve(name):
        if name in world_pos:
            return
        nd = nodes[name]
        p = nd["parent"]
        if p and p in nodes:
            resolve(p)
            world_pos[name] = world_pos[p] + (world_rot[p] @ nd["pos"])
            world_rot[name] = (world_rot[p] @ nd["rot_local"]).normalized()
        else:
            world_pos[name] = nd["pos"].copy()
            world_rot[name] = nd["rot_local"].copy()

    for name in order:
        resolve(name)

    # Compute topological traversal list
    topo = []
    visited = set()
    def visit(name):
        if name in visited:
            return
        p = nodes[name]["parent"]
        if p and p in nodes:
            visit(p)
        visited.add(name)
        topo.append(name)
    for name in order:
        visit(name)

    return data, nodes, topo, world_pos, world_rot


def build_mixamo_reference_in_kotor(kotor_world_pos):
    """
    Loads passive_marker_man.fbx rest pose, converts to KOTOR world space via R_B2K,
    rotates T-pose arms down into s_female02's ~33 deg A-pose (preserving anatomical
    palm-inward / thumb-forward roll), and fine-aligns each mapped bone's rest axis
    to s_female02's exact rest bone direction.
    """
    bpy.ops.wm.read_factory_settings(use_empty=True)
    bpy.ops.import_scene.fbx(filepath=r"C:\RGBMoCap\characters\passive_marker_man.fbx")
    arm = [o for o in bpy.data.objects if o.type == "ARMATURE"][0]
    bpy.context.view_layer.update()
    mw = arm.matrix_world

    # Arm drop around KOTOR +Y (forward): Left drops by -57 deg, Right drops by +57 deg
    R_drop_L = mathutils.Matrix.Rotation(math.radians(-57.0), 3, "Y")
    R_drop_R = mathutils.Matrix.Rotation(math.radians(+57.0), 3, "Y")
    # Collar drops slightly less (~32 deg)
    R_col_L = mathutils.Matrix.Rotation(math.radians(-30.0), 3, "Y")
    R_col_R = mathutils.Matrix.Rotation(math.radians(+30.0), 3, "Y")

    mix_ref_world = {}
    for k_name, m_name in BONE_MAP.items():
        pb = arm.pose.bones[m_name]
        R_m_k = (R_B2K @ (mw @ pb.matrix).to_3x3().normalized())
        dir_m_k = (R_B2K @ ((mw @ pb.tail) - (mw @ pb.head))).normalized()

        if m_name == "mixamorig:LeftShoulder":
            R_base = R_col_L @ R_m_k
            dir_base = R_col_L @ dir_m_k
        elif m_name == "mixamorig:RightShoulder":
            R_base = R_col_R @ R_m_k
            dir_base = R_col_R @ dir_m_k
        elif m_name in LEFT_ARM_BONES:
            R_base = R_drop_L @ R_m_k
            dir_base = R_drop_L @ dir_m_k
        elif m_name in RIGHT_ARM_BONES:
            R_base = R_drop_R @ R_m_k
            dir_base = R_drop_R @ dir_m_k
        else:
            R_base = R_m_k
            dir_base = dir_m_k

        # Fine-align exact bone direction for limbs & hand (skip fingers so pre-curled KOTOR rest doesn't invert curl!)
        if k_name in KOTOR_DIR_CHILD and "fngr" not in k_name and "thumb" not in k_name:
            ch = KOTOR_DIR_CHILD[k_name]
            if k_name in kotor_world_pos and ch in kotor_world_pos:
                k_dir = (kotor_world_pos[ch] - kotor_world_pos[k_name]).normalized()
                # Clamp fine alignment to small corrective arc (avoid distorting wrist/foot roll)
                Q_corr = shortest_arc_mat3(dir_base, k_dir)
                R_base = Q_corr @ R_base

        mix_ref_world[m_name] = R_base

    # Measure Mixamo standing hips height from polished pause1
    bpy.ops.wm.read_factory_settings(use_empty=True)
    bpy.ops.import_scene.fbx(filepath=str(POLISHED_ROOT / "root_motion" / "pause1.fbx"))
    p_arm = [o for o in bpy.data.objects if o.type == "ARMATURE"][0]
    bpy.context.scene.frame_set(2)
    bpy.context.view_layer.update()
    mix_stand_hips_z = (p_arm.matrix_world @ p_arm.pose.bones["mixamorig:Hips"].head).z
    return mix_ref_world, mix_stand_hips_z


def retarget_clip(clip_name: str, is_loop: bool, mix_ref_world: dict, mix_stand_hips_z: float,
                  k_nodes: dict, k_topo: list, k_world_pos: dict, k_world_rot: dict):
    """Returns dict {name, length, times, root_trans_gltf, bone_quats_gltf}."""
    ip_path = POLISHED_ROOT / "in_place" / f"{clip_name}.fbx"
    rm_path = POLISHED_ROOT / "root_motion" / f"{clip_name}.fbx"
    fbx_path = ip_path if (is_loop and ip_path.exists()) else rm_path

    bpy.ops.wm.read_factory_settings(use_empty=True)
    bpy.ops.import_scene.fbx(filepath=str(fbx_path))
    arm = [o for o in bpy.data.objects if o.type == "ARMATURE"][0]
    act = arm.animation_data.action
    f0, f1 = int(round(act.frame_range[0])), int(round(act.frame_range[1]))
    frames = list(range(f0, f1 + 1))
    # For half-open loops, append closing frame f0 at t = N/30 so KOTOR loops seamlessly!
    if is_loop and len(frames) >= 4:
        eval_frames = frames + [f0]
    else:
        eval_frames = frames

    n_k = len(eval_frames)
    times = [k / 30.0 for k in range(n_k)]
    mw = arm.matrix_world

    # Scale factor from Mixamo leg height to s_female02 rootdummy height (1.063 m)
    k_root_rest = k_world_pos["rootdummy"]
    scale_h = k_root_rest.z / max(0.5, mix_stand_hips_z)

    # Measure Mixamo start planar hips in KOTOR space
    bpy.context.scene.frame_set(eval_frames[0])
    bpy.context.view_layer.update()
    hips0_k = R_B2K @ (mw @ arm.pose.bones["mixamorig:Hips"].head)

    root_trans_gltf = []
    # Collect local quaternions in glTF XYZW for every animated bone in BONE_MAP
    bone_quats_gltf = {k_name: [] for k_name in BONE_MAP}
    prev_k_q = {}

    for fr in eval_frames:
        bpy.context.scene.frame_set(fr)
        bpy.context.view_layer.update()

        # Root translation in KOTOR space relative to s_female02 rootdummy rest
        hips_k = R_B2K @ (mw @ arm.pose.bones["mixamorig:Hips"].head)
        dx = scale_h * (hips_k.x - hips0_k.x)
        dy = scale_h * (hips_k.y - hips0_k.y)
        dz = scale_h * (hips_k.z - mix_stand_hips_z)
        # Note: rootdummy's parent is cutscenedummy (identity rotation, pos ~0), so rootdummy local pos == KOTOR world pos!
        root_local_k = mathutils.Vector((k_root_rest.x + dx, k_root_rest.y + dy, k_root_rest.z + dz))
        root_trans_gltf.append(kotor_to_gltf_vec3(root_local_k))

        # Top-down world -> local rotation solve across KOTOR skeleton
        cur_world_rot = {}
        for k_name in k_topo:
            nd = k_nodes[k_name]
            p_name = nd["parent"]
            R_parent_w = cur_world_rot[p_name] if (p_name and p_name in cur_world_rot) else mathutils.Matrix.Identity(3)

            if k_name in BONE_MAP:
                m_name = BONE_MAP[k_name]
                R_mix_w_k = R_B2K @ (mw @ arm.pose.bones[m_name].matrix).to_3x3().normalized()
                D_world = R_mix_w_k @ mix_ref_world[m_name].transposed()
                R_target_w = (D_world @ k_world_rot[k_name]).normalized()
                R_local = R_parent_w.transposed() @ R_target_w
                q_local = R_local.to_quaternion().normalized()
                # Hemisphere continuity
                if k_name in prev_k_q and q_local.dot(prev_k_q[k_name]) < 0.0:
                    q_local = -q_local
                prev_k_q[k_name] = q_local.copy()
                cur_world_rot[k_name] = R_target_w
                bone_quats_gltf[k_name].append(kotor_wxyz_to_gltf_xyzw(q_local))
            else:
                cur_world_rot[k_name] = (R_parent_w @ nd["rot_local"]).normalized()

    return {
        "name": clip_name,
        "length": times[-1],
        "times": times,
        "root_trans_gltf": root_trans_gltf,
        "bone_quats_gltf": bone_quats_gltf,
    }


def inject_animations_into_glb_and_toml(base_glb: Path, base_toml: Path, anim_records: list,
                                        out_glb: Path, out_toml: Path):
    """Losslessly injects new/overridden animations into s_female02.glb and s_female02.kjkmdl.toml."""
    raw = base_glb.read_bytes()
    magic, version, total_len = struct.unpack("<4sII", raw[:12])
    assert magic == b"glTF"
    j_len, j_type = struct.unpack("<II", raw[12:20])
    assert j_type == 0x4E4F534A
    gltf = json.loads(raw[20:20 + j_len].decode("utf-8"))
    b_off = 20 + j_len
    b_len, b_type = struct.unpack("<II", raw[b_off:b_off + 8])
    assert b_type == 0x004E4942
    bin_buf = bytearray(raw[b_off + 8:b_off + 8 + b_len])

    node_idx_by_name = {n["name"]: i for i, n in enumerate(gltf["nodes"]) if "name" in n}

    def append_buffer_data(raw_bytes: bytes, comp_type: int, acc_type: str, count: int,
                           min_vals=None, max_vals=None) -> int:
        # 4-byte align
        while len(bin_buf) % 4 != 0:
            bin_buf.append(0)
        offset = len(bin_buf)
        bin_buf.extend(raw_bytes)
        bv_idx = len(gltf["bufferViews"])
        gltf["bufferViews"].append({
            "buffer": 0,
            "byteOffset": offset,
            "byteLength": len(raw_bytes),
        })
        acc = {
            "bufferView": bv_idx,
            "componentType": comp_type,
            "count": count,
            "type": acc_type,
        }
        if min_vals is not None:
            acc["min"] = min_vals
        if max_vals is not None:
            acc["max"] = max_vals
        acc_idx = len(gltf["accessors"])
        gltf["accessors"].append(acc)
        return acc_idx

    # Remove any existing glTF animations whose name we are replacing
    replace_names = {a["name"].lower() for a in anim_records}
    existing_anims = [a for a in gltf.get("animations", []) if a.get("name", "").lower() not in replace_names]

    for rec in anim_records:
        times = rec["times"]
        n_t = len(times)
        t_bytes = struct.pack(f"<{n_t}f", *times)
        t_acc = append_buffer_data(t_bytes, 5126, "SCALAR", n_t, [float(times[0])], [float(times[-1])])

        channels = []
        samplers = []

        # Root translation channel
        if "rootdummy" in node_idx_by_name:
            flat_t = [c for v in rec["root_trans_gltf"] for c in v]
            v_bytes = struct.pack(f"<{len(flat_t)}f", *flat_t)
            v_acc = append_buffer_data(v_bytes, 5126, "VEC3", n_t)
            s_idx = len(samplers)
            samplers.append({"input": t_acc, "interpolation": "LINEAR", "output": v_acc})
            channels.append({
                "sampler": s_idx,
                "target": {"node": node_idx_by_name["rootdummy"], "path": "translation"},
            })

        # Bone rotation channels
        for k_name, quats in rec["bone_quats_gltf"].items():
            if k_name not in node_idx_by_name:
                continue
            flat_q = [c for q in quats for c in q]
            q_bytes = struct.pack(f"<{len(flat_q)}f", *flat_q)
            q_acc = append_buffer_data(q_bytes, 5126, "VEC4", n_t)
            s_idx = len(samplers)
            samplers.append({"input": t_acc, "interpolation": "LINEAR", "output": q_acc})
            channels.append({
                "sampler": s_idx,
                "target": {"node": node_idx_by_name[k_name], "path": "rotation"},
            })

        existing_anims.append({
            "name": rec["name"],
            "channels": channels,
            "samplers": samplers,
        })

    gltf["animations"] = existing_anims
    while len(bin_buf) % 4 != 0:
        bin_buf.append(0)
    gltf["buffers"][0]["byteLength"] = len(bin_buf)

    j_bytes = json.dumps(gltf, separators=(",", ":")).encode("utf-8")
    while len(j_bytes) % 4 != 0:
        j_bytes += b" "

    total_out = 12 + 8 + len(j_bytes) + 8 + len(bin_buf)
    out_glb.parent.mkdir(parents=True, exist_ok=True)
    with out_glb.open("wb") as f:
        f.write(struct.pack("<4sII", b"glTF", 2, total_out))
        f.write(struct.pack("<II", len(j_bytes), 0x4E4F534A))
        f.write(j_bytes)
        f.write(struct.pack("<II", len(bin_buf), 0x004E4942))
        f.write(bin_buf)

    # Update TOML sidecar: preserve all existing sections, replace/append [[animations]] entries
    toml_text = base_toml.read_text(encoding="utf-8")
    # Strip existing [[animations]] entries whose name is in replace_names, then append our entries cleanly
    lines = toml_text.splitlines()
    kept_lines = []
    i = 0
    while i < len(lines):
        if lines[i].strip() == "[[animations]]":
            block = [lines[i]]
            i += 1
            anim_n = ""
            while i < len(lines) and not lines[i].strip().startswith("[[") and not lines[i].strip().startswith("["):
                block.append(lines[i])
                if lines[i].strip().startswith("name = "):
                    anim_n = lines[i].split("=", 1)[1].strip().strip('"').lower()
                i += 1
            if anim_n not in replace_names:
                kept_lines.extend(block)
        else:
            kept_lines.append(lines[i])
            i += 1

    for rec in anim_records:
        kept_lines.extend([
            "",
            "[[animations]]",
            f'name = "{rec["name"]}"',
            f'length = {rec["length"]:.6f}',
            "transition_time = 0.25",
            'root_name = "s_female02"',
        ])

    out_toml.write_text("\n".join(kept_lines) + "\n", encoding="utf-8")


def main():
    argv = sys.argv[sys.argv.index("--") + 1:] if "--" in sys.argv else []
    ap = argparse.ArgumentParser()
    ap.add_argument("--sample", action="store_true", help="Retarget 11 key clips for fast visual test")
    ap.add_argument("--all", action="store_true", help="Retarget all 87 polished clips")
    ap.add_argument("--clips", nargs="*")
    args = ap.parse_args(argv)

    qa_87 = json.loads((POLISHED_ROOT / "qa_report_87.json").read_text(encoding="utf-8"))
    qa_map = {r["clip"]: r for r in qa_87}

    if args.clips:
        clips = args.clips
    elif args.all:
        clips = [r["clip"] for r in qa_87]
    else:
        clips = SAMPLE_CLIPS

    base_glb = SFEMALE02_KIT / "s_female02.glb"
    base_toml = SFEMALE02_KIT / "s_female02.kjkmdl.toml"
    ref_mdl = SFEMALE02_KIT / "reference" / "s_female02.mdl"

    _, k_nodes, k_topo, k_world_pos, k_world_rot = load_kotor_skeleton(base_toml)
    mix_ref_world, mix_stand_hips_z = build_mixamo_reference_in_kotor(k_world_pos)

    anim_records = []
    for idx, c in enumerate(clips, 1):
        is_loop = bool(qa_map.get(c, {}).get("is_loop"))
        rec = retarget_clip(c, is_loop, mix_ref_world, mix_stand_hips_z, k_nodes, k_topo, k_world_pos, k_world_rot)
        anim_records.append(rec)
        print(f"RETARGETED [{idx:02d}/{len(clips)}] {c:16s} ({len(rec['times']):3d}k, {rec['length']:.2f}s, loop={is_loop})", flush=True)

    WORK_OUT.mkdir(parents=True, exist_ok=True)
    out_glb = WORK_OUT / "s_female02.glb"
    out_toml = WORK_OUT / "s_female02.kjkmdl.toml"
    inject_animations_into_glb_and_toml(base_glb, base_toml, anim_records, out_glb, out_toml)
    print(f"INJECTED {len(anim_records)} clips -> {out_glb} ({out_glb.stat().st_size/1e6:.2f} MB)", flush=True)

    MOD_OUT.mkdir(parents=True, exist_ok=True)
    cmd = [
        str(KJK_EXE), "mdl", "pack",
        str(out_glb),
        "--meta", str(out_toml),
        "--reference", str(ref_mdl),
        "--out", str(MOD_OUT),
        "--json",
    ]
    res = subprocess.run(cmd, capture_output=True, text=True)
    print("KJK MDL PACK RC:", res.returncode, flush=True)
    if res.stdout:
        print(res.stdout[:2000], flush=True)
    if res.stderr:
        print(res.stderr[:2000], flush=True)
    res.check_returncode()


if __name__ == "__main__":
    main()
