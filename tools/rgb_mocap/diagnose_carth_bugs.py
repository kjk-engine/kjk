import json, math, struct, tomllib
from pathlib import Path
import bpy, mathutils

def load_glb(p):
    raw = Path(p).read_bytes()
    jl = struct.unpack("<I", raw[12:16])[0]
    g = json.loads(raw[20:20+jl])
    bo = 20 + jl
    bl = struct.unpack("<I", raw[bo:bo+4])[0]
    bb = raw[bo+8:bo+8+bl]
    def ra(i):
        a = g["accessors"][i]
        bv = g["bufferViews"][a["bufferView"]]
        off = bv.get("byteOffset", 0) + a.get("byteOffset", 0)
        nc = {"SCALAR": 1, "VEC3": 3, "VEC4": 4}[a["type"]]
        v = struct.unpack_from(f"<{a['count']*nc}f", bb, off)
        return list(v) if nc == 1 else [v[k:k+nc] for k in range(0, len(v), nc)]
    rp = {n["name"]: mathutils.Vector((n.get("translation",[0,0,0])[0], -n.get("translation",[0,0,0])[2], n.get("translation",[0,0,0])[1])) for n in g["nodes"]}
    anims = {}
    for a in g["animations"]:
        tr = {}
        for c in a["channels"]:
            ni = c["target"].get("node")
            if ni is None: continue
            nm = g["nodes"][ni]["name"]
            pa = c["target"]["path"]
            v = ra(a["samplers"][c["sampler"]]["output"])
            if pa == "rotation":
                tr[(nm, "rot")] = [mathutils.Quaternion((q[3], q[0], -q[2], q[1])).normalized() for q in v]
            elif pa == "translation":
                tr[(nm, "pos")] = [mathutils.Vector((t[0], -t[2], t[1])) for t in v]
        anims[a["name"]] = tr
    return rp, anims

d_cb = tomllib.loads(Path(r"C:\RGBMoCap\kotor_carth_test\carth_jacket_kit\p_carthbb.kjkmdl.toml").read_text())
ns_cb = {n["name"]: n for n in d_cb["nodes"]}
ascale = float(d_cb["model"]["anim_scale"])
s_rp, anims = load_glb(r"C:\RGBMoCap\kotor_carth_test\build_smocap\s_female02.glb")

# Also check Mixamo rest T-pose right upper arm direction vs s_female02!
R180 = mathutils.Matrix.Rotation(math.pi, 3, "Z")

for clip in ["point", "forcecrush", "g6r1", "offhood", "salute", "choke", "animloop02", "b11a3", "meditate", "animloop01"]:
    bpy.ops.wm.read_factory_settings(use_empty=True)
    p = Path(rf"C:\RGBMoCap\library\male\pmm_polished_v1\in_place\{clip}.fbx")
    if not p.exists():
        p = Path(rf"C:\RGBMoCap\library\male\pmm_polished_v1\root_motion\{clip}.fbx")
    bpy.ops.import_scene.fbx(filepath=str(p))
    arm = [o for o in bpy.data.objects if o.type == "ARMATURE"][0]
    f0, f1 = int(round(arm.animation_data.action.frame_range[0])), int(round(arm.animation_data.action.frame_range[1]))
    k = (f1 - f0) // 2
    bpy.context.scene.frame_set(f0 + k); bpy.context.view_layer.update()
    mw = arm.matrix_world
    m_ua = (R180 @ ((mw @ arm.pose.bones["mixamorig:RightForeArm"].head) - (mw @ arm.pose.bones["mixamorig:RightArm"].head))).normalized()
    m_fa = (R180 @ ((mw @ arm.pose.bones["mixamorig:RightHand"].head) - (mw @ arm.pose.bones["mixamorig:RightForeArm"].head))).normalized()
    m_rh = R180 @ (mw @ arm.pose.bones["mixamorig:RightHand"].head)
    m_hd = R180 @ (mw @ arm.pose.bones["mixamorig:Head"].head)
    m_ft = min((mw @ arm.pose.bones["mixamorig:LeftToeBase"].head).z, (mw @ arm.pose.bones["mixamorig:RightToeBase"].head).z)

    tr = anims[clip]
    wp, wr = {}, {}
    def ev(nm):
        if nm in wp: return
        n = ns_cb[nm]; pa = n.get("parent")
        lp = mathutils.Vector(n["position"])
        if (nm, "pos") in tr:
            lp = lp + (tr[(nm, "pos")][k] - s_rp["rootdummy"]) * ascale
        lr = tr[(nm, "rot")][k].to_matrix() if (nm, "rot") in tr else mathutils.Quaternion(n["orientation"]).normalized().to_matrix()
        if pa and pa in ns_cb:
            ev(pa); wp[nm] = wp[pa] + wr[pa] @ lp; wr[nm] = (wr[pa] @ lr).normalized()
        else:
            wp[nm] = lp; wr[nm] = lr
    for nm in ns_cb: ev(nm)

    c_ua = (wp["rforearm_g"] - wp["rbicep_g"]).normalized()
    c_fa = (wp["rhand_g"] - wp["rforearm_g"]).normalized()
    c_ft = min(wp["lfoott_g"].z, wp["rfoott_g"].z)
    print(
        f"{clip:11s} | UA elev M={math.degrees(math.asin(m_ua.z)):+5.1f} C={math.degrees(math.asin(c_ua.z)):+5.1f} (d={math.degrees(math.asin(c_ua.z))-math.degrees(math.asin(m_ua.z)):+5.1f}) "
        f"| FA elev M={math.degrees(math.asin(m_fa.z)):+5.1f} C={math.degrees(math.asin(c_fa.z)):+5.1f} (d={math.degrees(math.asin(c_fa.z))-math.degrees(math.asin(m_fa.z)):+5.1f}) "
        f"| RHand-Head dZ M={m_rh.z-m_hd.z:+.2f} C={wp['rhand_g'].z-wp['headhook'].z:+.2f} | toeZ M={m_ft:+.3f} C={c_ft:+.3f}"
    )
