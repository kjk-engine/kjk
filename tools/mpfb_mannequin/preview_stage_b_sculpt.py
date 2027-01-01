#!/usr/bin/env python3
"""Fast (~10s GPU OPTIX) Reference Board & Sculpt Iteration Previewer for Stage B Female Bust & Nipples.
  --make-ref : Renders `bust_sculpt_reference_sheet.png` comparing Current Stage B v5 vs
               CC0 MPFB2 Artist-Sculpted Young Athletic Perky Female (clay Front/45/Side/Nipple Macro)
               + CC0 natural areola texture swatches + exact mm sagittal curve comparison plot.
  --preview  : Renders `sculpt_iter_preview.png` (2x4 sheet: Clay Front/45/Side/Nipple-Macro +
               4K Skin Oblique/Side + A-Cup -58 Clay + DD-Cup Side Clay) from `v2/female_stage_b_refined.npz`
               and `v2/skin_4k/female_v3_b/` for rapid visual sculpt iteration.
"""

from __future__ import annotations

import argparse
import gzip
import json
import math
import subprocess
import tempfile
from pathlib import Path
import numpy as np
from PIL import Image, ImageDraw, ImageFont

SCRIPT_DIR = Path(__file__).resolve().parent
WORK_DIR = SCRIPT_DIR / "work_mpfb"
V2_DIR = WORK_DIR / "mhr_body_killtest" / "v2"
MPFB_DATA = WORK_DIR / "mpfb2" / "src" / "mpfb" / "data"
USER_SKINS = WORK_DIR / "mpfb_user_data" / "skins"
OUT_DIR = WORK_DIR / "mhr_stage_b_breasts_verify"
BLENDER_BIN = Path(r"C:\Program Files\Blender Foundation\Blender 5.2\blender.exe")

REF_NPZ = V2_DIR / "female_stage_b_refined.npz"
SKIN_DIR = V2_DIR / "skin_4k" / "female_v3_b"


def load_font(size: int):
    for p in (r"C:\Windows\Fonts\segoeui.ttf", r"C:\Windows\Fonts\arial.ttf"):
        if Path(p).exists():
            return ImageFont.truetype(p, size)
    return ImageFont.load_default()


def compose_sheet(out_path: Path, title: str, tiles: list[tuple[str, Image.Image]], ncols: int = 4, tw: int = 512, th: int = 512):
    nrows = (len(tiles) + ncols - 1) // ncols
    top_h, cap_h, pad = 62, 32, 8
    W = ncols * tw + (ncols + 1) * pad
    H = top_h + nrows * (th + cap_h + pad) + pad
    canvas = Image.new("RGB", (W, H), (20, 22, 27))
    dr = ImageDraw.Draw(canvas)
    f_t, f_c = load_font(20), load_font(14)
    dr.text((16, 18), title, fill=(240, 243, 248), font=f_t)
    dr.line([(12, top_h - 6), (W - 12, top_h - 6)], fill=(54, 60, 70), width=2)
    for idx, (label, im) in enumerate(tiles):
        r, c = divmod(idx, ncols)
        x0 = pad + c * (tw + pad)
        y0 = top_h + pad + r * (th + cap_h + pad)
        dr.rectangle([x0, y0, x0 + tw, y0 + cap_h], fill=(32, 36, 44))
        dr.text((x0 + 8, y0 + 7), label, fill=(232, 236, 242), font=f_c)
        canvas.paste(im.convert("RGB").resize((tw, th), Image.Resampling.LANCZOS), (x0, y0 + cap_h))
        dr.rectangle([x0, y0, x0 + tw - 1, y0 + cap_h + th - 1], outline=(56, 61, 72), width=1)
    canvas.save(out_path, optimize=True)
    print(f"[SHEET] {out_path} ({W}x{H})", flush=True)


def build_cc0_mpfb2_perky_ref(out_npz: Path) -> dict:
    """Builds a 100% CC0 MPFB2 artist-sculpted young athletic perky female reference mesh
    scaled to exact MHR Female height (1723.6 mm) and saves to `out_npz`."""
    verts, body_faces, cur_g = [], [], ""
    for line in (MPFB_DATA / "3dobjs" / "base.obj").read_text(encoding="utf-8").splitlines():
        if line.startswith("v "):
            p = line.split()
            verts.append((float(p[1]), float(p[2]), float(p[3])))
        elif line.startswith("g "):
            cur_g = line[2:].strip()
        elif line.startswith("f ") and cur_g == "body":
            toks = [int(t.split("/")[0]) - 1 for t in line.split()[1:]]
            if len(toks) == 4:
                body_faces.append((toks[0], toks[1], toks[2]))
                body_faces.append((toks[0], toks[2], toks[3]))
            elif len(toks) == 3:
                body_faces.append(tuple(toks))

    V_all = np.array(verts, dtype=np.float64) * 0.1
    F_body = np.array(body_faces, dtype=np.int32)
    is_body = np.zeros(len(V_all), dtype=bool)
    is_body[np.unique(F_body)] = True

    def load_t(p: Path) -> np.ndarray:
        d = np.zeros_like(V_all)
        with gzip.open(p, "rt", encoding="utf-8") as f:
            for ln in f:
                ln = ln.strip()
                if not ln or ln.startswith("#"):
                    continue
                sp = ln.split()
                vi = int(sp[0])
                if 0 <= vi < len(V_all):
                    d[vi] = (float(sp[1]) * 0.1, float(sp[2]) * 0.1, float(sp[3]) * 0.1)
        return d

    md = MPFB_DATA / "targets" / "macrodetails"
    bd = MPFB_DATA / "targets" / "breast"
    # Athletic young female + artist-sculpted high firmness + subtle vertical lift + crisp natural nipples
    V = (
        V_all
        + load_t(md / "caucasian-female-young.target.gz")
        + 0.55 * load_t(md / "universal-female-young-averagemuscle-averageweight.target.gz")
        + 0.45 * load_t(md / "universal-female-young-maxmuscle-minweight.target.gz")
        + 0.85 * load_t(bd / "female-young-averagemuscle-averageweight-averagecup-maxfirmness.target.gz")
        + 0.40 * load_t(bd / "breast-volume-vert-up.target.gz")
        + 0.35 * load_t(bd / "breast-trans-up.target.gz")
        + 0.65 * load_t(bd / "nipple-point-incr.target.gz")
        + 0.25 * load_t(bd / "nipple-size-incr.target.gz")
    )
    V[:, 1] -= V[is_body, 1].min()
    scale = 1.7236 / float(V[is_body, 1].max())
    V *= scale
    # Align MPFB2 torso center Z to match MHR torso center Z at waist/chest (~0.00 m)
    chest_z = float(np.median(V[is_body & (V[:, 1] > 1.15) & (V[:, 1] < 1.35), 2]))
    V[:, 2] -= (chest_z - 0.020)

    # Compact to body vertices only
    used = np.unique(F_body)
    remap = np.full(len(V_all), -1, dtype=np.int32)
    remap[used] = np.arange(len(used), dtype=np.int32)
    Vb = V[used].astype(np.float32)
    Fb = remap[F_body].astype(np.int32)
    np.savez(out_npz, V=Vb, F=Fb)

    # Compute bust metrics on CC0 reference
    Vmm = Vb.astype(np.float64) * 1000.0
    v0, v1, v2 = Vmm[Fb[:, 0]], Vmm[Fb[:, 1]], Vmm[Fb[:, 2]]
    fn = np.cross(v1 - v0, v2 - v0)
    vn = np.zeros_like(Vmm)
    np.add.at(vn, Fb[:, 0], fn); np.add.at(vn, Fb[:, 1], fn); np.add.at(vn, Fb[:, 2], fn)
    vn /= np.maximum(np.linalg.norm(vn, axis=1, keepdims=True), 1e-12)
    m = (Vmm[:, 0] > 45) & (Vmm[:, 1] > 1210) & (Vmm[:, 1] < 1330) & (Vmm[:, 2] > 90)
    ap = int(np.where(m)[0][np.argmax(Vmm[m, 2])])
    r = np.linalg.norm(Vmm[:, :2] - Vmm[ap, :2], axis=1)
    nm = vn[(r < 8.0) & (Vmm[:, 2] > 100)].mean(axis=0); nm /= np.linalg.norm(nm)
    pitch = float(np.degrees(np.arcsin(np.clip(nm[1], -1.0, 1.0))))
    return {"apex_mm": Vmm[ap].round(1).tolist(), "pitch_deg": round(pitch, 1)}


def compute_bust_metrics(npz_path: Path) -> dict:
    d = np.load(npz_path)
    V = d["V_nat"].astype(np.float64) * 1000.0
    V0 = d["V_ref_base"].astype(np.float64) * 1000.0
    N = d["N_nat"].astype(np.float64)
    F = d["F_ref"].astype(np.int32)
    m = (V[:, 0] > 45) & (V[:, 1] > 1200) & (V[:, 1] < 1320) & (V[:, 2] > 115)
    ap = int(np.where(m)[0][np.argmax(V[m, 2])])
    r = np.linalg.norm(V[:, :2] - V[ap, :2], axis=1)
    nm = N[(r < 8.0) & (V[:, 2] > 120)].mean(axis=0); nm /= np.linalg.norm(nm)
    pitch = float(np.degrees(np.arcsin(np.clip(nm[1], -1.0, 1.0))))
    # Estimate vertical span where projection above rib > 5mm at x=75..85
    sl = (V[:, 0] > 74) & (V[:, 0] < 85) & (V[:, 1] > 1185) & (V[:, 1] < 1375) & (V[:, 2] > 60)
    ys = V[sl, 1]
    zs = V[sl, 2]
    # Rib baseline approx linear between y=1195 (z~101) and y=1355 (z~85)
    z_rib_est = 101.0 + (85.0 - 101.0) * np.clip((ys - 1195.0) / 160.0, 0.0, 1.0)
    above = ys[(zs - z_rib_est) > 6.0]
    y_lo = float(above.min()) if len(above) else 1200.0
    y_hi = float(above.max()) if len(above) else 1350.0
    span = y_hi - y_lo
    upper = y_hi - float(V[ap, 1])
    lower = float(V[ap, 1]) - y_lo
    ratio_up = 100.0 * upper / max(span, 1.0)
    return {
        "apex_mm": [round(float(x), 1) for x in V[ap]],
        "pitch_deg": round(pitch, 1),
        "span_mm": round(span, 1),
        "y_range_mm": [round(y_lo, 1), round(y_hi, 1)],
        "upper_lower_pct": f"{ratio_up:.0f}:{100.0 - ratio_up:.0f}",
    }


def make_sagittal_plot(ref_mpfb_npz: Path, cur_npz: Path, size: int = 512) -> Image.Image:
    """Renders a crisp mm-accurate sagittal side-profile chart comparing Current vs CC0 MPFB2 vs Mallucci 45:55."""
    im = Image.new("RGB", (size, size), (24, 27, 34))
    dr = ImageDraw.Draw(im)
    f_sm = load_font(13)
    f_md = load_font(15)

    # Coordinate frame: Z (forward) 70..185 mm -> X px 56..480; Y (height) 1175..1375 mm -> Y px 460..54
    def to_px(z_mm: float, y_mm: float) -> tuple[int, int]:
        px = int(56 + (z_mm - 70.0) / 115.0 * (size - 84))
        py = int(462 - (y_mm - 1175.0) / 200.0 * 408)
        return px, py

    # Grid lines
    for y_g in range(1180, 1380, 20):
        _, py = to_px(70, y_g)
        dr.line([(56, py), (size - 24, py)], fill=(42, 47, 58), width=1)
        dr.text((8, py - 7), f"{y_g}", fill=(135, 145, 165), font=f_sm)
    for z_g in range(80, 185, 20):
        px, _ = to_px(z_g, 1175)
        dr.line([(px, 54), (px, 462)], fill=(42, 47, 58), width=1)
        dr.text((px - 12, 468), f"{z_g}", fill=(135, 145, 165), font=f_sm)

    def extract_slice(Vmm: np.ndarray, x_c: float, band: float = 5.5):
        m = (np.abs(Vmm[:, 0] - x_c) < band) & (Vmm[:, 1] >= 1175) & (Vmm[:, 1] <= 1375) & (Vmm[:, 2] > 70)
        pts = Vmm[m]
        if len(pts) < 4:
            return []
        # Bin by y every 4mm taking max Z (anterior silhouette)
        out = []
        for y0 in range(1176, 1374, 4):
            sub = pts[(pts[:, 1] >= y0) & (pts[:, 1] < y0 + 5)]
            if len(sub):
                j = int(np.argmax(sub[:, 2]))
                out.append((float(sub[j, 2]), float(sub[j, 1])))
        return out

    # 1. Rib baseline approx
    rib_pts = [(100.5, 1200.0), (96.0, 1250.0), (91.0, 1300.0), (85.6, 1355.0)]
    dr.line([to_px(z, y) for z, y in rib_pts], fill=(95, 105, 120), width=2)

    # 2. Current Stage B curve (RED)
    dc = np.load(cur_npz)
    Vc = dc["V_nat"].astype(np.float64) * 1000.0
    sc = extract_slice(Vc, 80.0)
    if len(sc) > 1:
        dr.line([to_px(z, y) for z, y in sc], fill=(235, 95, 95), width=3)

    # 3. CC0 MPFB2 Young Perky curve (CYAN)
    dm = np.load(ref_mpfb_npz)
    Vm = dm["V"].astype(np.float64) * 1000.0
    m_ap = (Vm[:, 0] > 45) & (Vm[:, 1] > 1210) & (Vm[:, 1] < 1330) & (Vm[:, 2] > 90)
    x_m = float(Vm[np.where(m_ap)[0][np.argmax(Vm[m_ap, 2])], 0])
    sm = extract_slice(Vm, x_m)
    if len(sm) > 1:
        # Align rib at y=1200 to z=101 for direct shape comparison
        z_ref_lo = min(z for z, y in sm if y < 1215) if any(y < 1215 for _, y in sm) else 101.0
        dz_al = 101.0 - z_ref_lo
        dr.line([to_px(z + dz_al, y) for z, y in sm], fill=(75, 210, 235), width=3)

    # 4. Target Mallucci 45:55 Compact Perky Guide (GREEN)
    mallucci = [
        (100.5, 1202), (118.0, 1208), (133.5, 1219), (144.5, 1235),
        (149.0, 1254), (147.8, 1264), (138.0, 1280), (120.5, 1298),
        (103.5, 1316), (92.0, 1334), (86.0, 1354),
    ]
    dr.line([to_px(z, y) for z, y in mallucci], fill=(95, 225, 125), width=3)
    # Mark target nipple arrow (+9 deg upward!)
    nx, ny = to_px(149.0, 1256.0)
    dr.ellipse([nx - 4, ny - 4, nx + 4, ny + 4], fill=(95, 225, 125))
    dr.line([(nx, ny), (nx + 28, ny - 5)], fill=(95, 225, 125), width=2)

    m_c = compute_bust_metrics(cur_npz)
    dr.text((64, 12), "Sagittal Profile Overlay (mm, Z-fwd vs Y-up)", fill=(235, 238, 245), font=f_md)
    dr.text((225, 62), f"RED: Evaluated ({m_c['upper_lower_pct']}, {m_c['pitch_deg']:+.1f} deg)", fill=(235, 95, 95), font=f_sm)
    dr.text((225, 80), "CYAN: CC0 MPFB2 Young Perky", fill=(75, 210, 235), font=f_sm)
    dr.text((225, 98), "GREEN: Mallucci 45:55 (+9 deg UP)", fill=(95, 225, 125), font=f_sm)
    dr.text((225, 116), "GREY: Locked Ribcage Wall", fill=(135, 145, 165), font=f_sm)
    return im


def run_blender_renders(jobs: list[dict], tmp_dir: Path):
    """Renders clay & 4K skin shots quickly in a single Blender OPTIX process (~8-12s total!)."""
    cfg_path = tmp_dir / "render_jobs.json"
    cfg_path.write_text(json.dumps(jobs, indent=2), encoding="utf-8")
    script = tmp_dir / "render_sculpt_preview.py"
    script.write_text(
        f"""
import bpy, json, math, numpy as np
from mathutils import Vector
from pathlib import Path

jobs = json.loads(Path(r"{cfg_path}").read_text(encoding="utf-8"))

bpy.ops.wm.read_factory_settings(use_empty=True)
sc = bpy.context.scene
sc.render.engine = "CYCLES"
prefs = bpy.context.preferences.addons["cycles"].preferences
prefs.compute_device_type = "OPTIX"
prefs.get_devices()
for d in prefs.devices:
    d.use = d.type in ("OPTIX", "CUDA")
sc.cycles.device = "GPU"
sc.cycles.samples = 24
sc.cycles.use_denoising = True
sc.render.resolution_x = 512
sc.render.resolution_y = 512
sc.render.image_settings.file_format = "PNG"
sc.view_settings.view_transform = "AgX"
sc.view_settings.look = "AgX - Punchy"
sc.view_settings.exposure = 0.0

# Neutral studio world + 3-point sculptural lighting (clear raking rim + soft key so nipple & slopes read crisply!)
world = bpy.data.worlds.new("W")
sc.world = world
world.use_nodes = True
bg = world.node_tree.nodes["Background"]
bg.inputs[0].default_value = (0.045, 0.050, 0.062, 1.0)
bg.inputs[1].default_value = 0.45

def add_light(name, loc, target, energy, size, color=(1.0, 0.98, 0.96)):
    ld = bpy.data.lights.new(name, type="AREA")
    ld.energy = energy; ld.size = size; ld.color = color
    ob = bpy.data.objects.new(name, ld)
    bpy.context.collection.objects.link(ob)
    ob.location = loc
    direction = Vector(target) - Vector(loc)
    ob.rotation_euler = direction.to_track_quat("-Z", "Y").to_euler()
    return ob

# Blender coords: X=left, Y=-Z_mhr (front is -Y!), Z=Y_mhr (up is +Z!)
add_light("Key",  (-0.95, -1.25, 1.85), (0.0, -0.05, 1.24), 160.0, 0.75, (1.0, 0.97, 0.94))
add_light("Fill", ( 1.20, -1.10, 1.35), (0.0, -0.05, 1.24),  55.0, 1.10, (0.86, 0.92, 1.0))
add_light("Rim",  ( 0.75,  0.95, 1.65), (0.0, -0.05, 1.24), 110.0, 0.65, (0.94, 0.96, 1.0))

cam_data = bpy.data.cameras.new("Cam")
cam_data.lens = 75.0
cam = bpy.data.objects.new("Cam", cam_data)
bpy.context.collection.objects.link(cam)
sc.camera = cam

# Shared materials
mat_clay = bpy.data.materials.new("Clay")
mat_clay.use_nodes = True
bsdf_c = mat_clay.node_tree.nodes["Principled BSDF"]
bsdf_c.inputs["Base Color"].default_value = (0.58, 0.56, 0.54, 1.0)
bsdf_c.inputs["Roughness"].default_value = 0.48

def make_skin_mat(skin_dir):
    m = bpy.data.materials.new("Skin4K")
    m.use_nodes = True
    nt = m.node_tree
    bsdf = nt.nodes["Principled BSDF"]
    sd = Path(skin_dir)
    alb = nt.nodes.new("ShaderNodeTexImage")
    alb.image = bpy.data.images.load(str(sd / "female_albedo_4k.png"))
    nt.links.new(alb.outputs["Color"], bsdf.inputs["Base Color"])

    rm = nt.nodes.new("ShaderNodeTexImage")
    rm.image = bpy.data.images.load(str(sd / "female_rm_rgba_4k.png"))
    rm.image.colorspace_settings.name = "Non-Color"
    sep = nt.nodes.new("ShaderNodeSeparateColor")
    nt.links.new(rm.outputs["Color"], sep.inputs["Color"])
    nt.links.new(sep.outputs["Red"], bsdf.inputs["Roughness"])

    nrm_t = nt.nodes.new("ShaderNodeTexImage")
    nrm_t.image = bpy.data.images.load(str(sd / "female_normal_dx_rgba_4k.png"))
    nrm_t.image.colorspace_settings.name = "Non-Color"
    # DirectX (-Y) -> OpenGL (+Y) for Blender NormalMap node!
    sepn = nt.nodes.new("ShaderNodeSeparateColor")
    invg = nt.nodes.new("ShaderNodeMath"); invg.operation = "SUBTRACT"; invg.inputs[0].default_value = 1.0
    combn = nt.nodes.new("ShaderNodeCombineColor")
    nrm_map = nt.nodes.new("ShaderNodeNormalMap"); nrm_map.inputs["Strength"].default_value = 1.0
    nt.links.new(nrm_t.outputs["Color"], sepn.inputs["Color"])
    nt.links.new(sepn.outputs["Red"], combn.inputs["Red"])
    nt.links.new(sepn.outputs["Green"], invg.inputs[1])
    nt.links.new(invg.outputs["Value"], combn.inputs["Green"])
    nt.links.new(sepn.outputs["Blue"], combn.inputs["Blue"])
    nt.links.new(combn.outputs["Color"], nrm_map.inputs["Color"])
    nt.links.new(nrm_map.outputs["Normal"], bsdf.inputs["Normal"])
    bsdf.inputs["Subsurface Weight"].default_value = 0.25
    bsdf.inputs["Subsurface Scale"].default_value = 0.008
    return m

def mhr_to_bl(V):
    out = np.empty_like(V, dtype=np.float64)
    out[:, 0] = V[:, 0]; out[:, 1] = -V[:, 2]; out[:, 2] = V[:, 1]
    return out

mesh_cache = {{}}
skin_mat_cache = {{}}

def get_mesh_obj(spec):
    key = (spec["npz"], spec["v_key"], spec.get("delta_key", ""), spec["mode"])
    if key in mesh_cache:
        return mesh_cache[key]
    d = np.load(spec["npz"])
    V = d[spec["v_key"]].astype(np.float64)
    if spec.get("delta_key"):
        V = V + d[spec["delta_key"]].astype(np.float64)
    F = d[spec["f_key"]].astype(np.int32)
    me = bpy.data.meshes.new(f"M_{{len(mesh_cache)}}")
    me.from_pydata(mhr_to_bl(V).tolist(), [], F.tolist())
    me.polygons.foreach_set("use_smooth", [True] * len(F))
    if spec["mode"] == "skin" and "tc_ref" in d:
        tc, tcf = d["tc_ref"].astype(np.float32), d["tcf_ref"].astype(np.int32)
        uvl = me.uv_layers.new(name="UVMap")
        uvs = np.empty((len(F) * 3, 2), dtype=np.float32)
        fi = tcf.reshape(-1)
        uvs[:, 0] = tc[fi, 0]; uvs[:, 1] = 1.0 - tc[fi, 1]
        uvl.data.foreach_set("uv", uvs.reshape(-1))
    me.update()
    ob = bpy.data.objects.new(f"Obj_{{len(mesh_cache)}}", me)
    bpy.context.collection.objects.link(ob)
    if spec["mode"] == "skin":
        sd = spec["skin_dir"]
        if sd not in skin_mat_cache:
            skin_mat_cache[sd] = make_skin_mat(sd)
        ob.data.materials.append(skin_mat_cache[sd])
    else:
        ob.data.materials.append(mat_clay)
    ob.hide_render = True
    mesh_cache[key] = ob
    return ob

for job in jobs:
    for ob in mesh_cache.values():
        ob.hide_render = True
    ob = get_mesh_obj(job)
    ob.hide_render = False
    tx, ty, tz = job["target"]  # MHR (x, y_up, z_fwd) -> Blender (x, -z_fwd, y_up)
    tgt = Vector((tx, -tz, ty))
    az = math.radians(job["yaw_deg"])  # 0 = Front (-Y in Blender), 90 = Right Side (+X)
    el = math.radians(job.get("pitch_deg", 2.0))
    dist = job["dist"]
    h = dist * math.cos(el)
    cam.location = tgt + Vector((h * math.sin(az), -h * math.cos(az), dist * math.sin(el)))
    cam.rotation_euler = (tgt - cam.location).to_track_quat("-Z", "Y").to_euler()
    cam_data.lens = job.get("lens", 75.0)
    sc.render.filepath = job["out"]
    bpy.ops.render.render(write_still=True)
print("[BLENDER PREVIEW DONE]", flush=True)
""",
        encoding="utf-8",
    )
    res = subprocess.run([str(BLENDER_BIN), "--background", "--python", str(script)], capture_output=True, text=True)
    if res.returncode != 0:
        raise RuntimeError(f"Blender preview failed:\n{res.stdout}\n{res.stderr}")


def build_reference_board():
    OUT_DIR.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="stage_b_ref_") as td:
        tmp = Path(td)
        mpfb_npz = tmp / "cc0_mpfb2_perky.npz"
        m_mpfb = build_cc0_mpfb2_perky_ref(mpfb_npz)
        m_cur = compute_bust_metrics(REF_NPZ)
        print("Current Stage B metrics:", m_cur)
        print("CC0 MPFB2 Young Perky ref:", m_mpfb)

        jobs = [
            # Row 1: Current Stage B v5 (Clay Front/45/Side/Macro)
            {"npz": str(REF_NPZ), "v_key": "V_nat", "f_key": "F_ref", "mode": "clay", "target": [0.0, 1.255, 0.08], "yaw_deg": 0.0, "dist": 0.95, "out": str(tmp / "cur_0.png")},
            {"npz": str(REF_NPZ), "v_key": "V_nat", "f_key": "F_ref", "mode": "clay", "target": [0.0, 1.255, 0.08], "yaw_deg": 45.0, "dist": 0.95, "out": str(tmp / "cur_45.png")},
            {"npz": str(REF_NPZ), "v_key": "V_nat", "f_key": "F_ref", "mode": "clay", "target": [0.0, 1.255, 0.08], "yaw_deg": 90.0, "dist": 0.95, "out": str(tmp / "cur_90.png")},
            {"npz": str(REF_NPZ), "v_key": "V_nat", "f_key": "F_ref", "mode": "skin", "skin_dir": str(SKIN_DIR), "target": [0.065, 1.24, 0.12], "yaw_deg": 42.0, "dist": 0.42, "out": str(tmp / "cur_macro.png")},
            # Row 2: CC0 MPFB2 Young Athletic Perky Artist Reference (Clay Front/45/Side/Macro)
            {"npz": str(mpfb_npz), "v_key": "V", "f_key": "F", "mode": "clay", "target": [0.0, 1.255, 0.08], "yaw_deg": 0.0, "dist": 0.95, "out": str(tmp / "ref_0.png")},
            {"npz": str(mpfb_npz), "v_key": "V", "f_key": "F", "mode": "clay", "target": [0.0, 1.255, 0.08], "yaw_deg": 45.0, "dist": 0.95, "out": str(tmp / "ref_45.png")},
            {"npz": str(mpfb_npz), "v_key": "V", "f_key": "F", "mode": "clay", "target": [0.0, 1.255, 0.08], "yaw_deg": 90.0, "dist": 0.95, "out": str(tmp / "ref_90.png")},
            {"npz": str(mpfb_npz), "v_key": "V", "f_key": "F", "mode": "clay", "target": [0.075, 1.26, 0.11], "yaw_deg": 42.0, "dist": 0.42, "out": str(tmp / "ref_macro.png")},
        ]
        run_blender_renders(jobs, tmp)

        # Row 3: Live Studio current Front/Side + CC0 natural skin areola swatch + mm Sagittal Profile Plot
        live_45 = Image.open(OUT_DIR / "02_bare_nat_oblique45.png")
        live_90 = Image.open(OUT_DIR / "03_bare_nat_side90.png")
        # Crop real CC0 female skin diffuse chest/areola reference from young_caucasian_female2!
        cc0_skin_p = USER_SKINS / "young_caucasian_female2" / "young_lightskinned_female_diffuse2.png"
        cc0_crop = Image.open(cc0_skin_p).convert("RGB")
        W_s, H_s = cc0_crop.size
        # MPFB2 MakeHuman standard UV torso/chest region is around u=0.05..0.55, v=0.35..0.75
        # Crop central chest region for organic texture & coloration reference
        cc0_crop = cc0_crop.crop((int(0.08 * W_s), int(0.28 * H_s), int(0.48 * W_s), int(0.68 * H_s)))
        plot_im = make_sagittal_plot(mpfb_npz, REF_NPZ)

        tiles = [
            (f"CURRENT v5 Front | y_ap={m_cur['apex_mm'][1]}mm span={m_cur['span_mm']}mm", Image.open(tmp / "cur_0.png")),
            (f"CURRENT v5 45° | upper:lower={m_cur['upper_lower_pct']}", Image.open(tmp / "cur_45.png")),
            (f"CURRENT v5 Side 90° | nip pitch={m_cur['pitch_deg']:+.1f}° (DOWN!)", Image.open(tmp / "cur_90.png")),
            ("CURRENT v5 Bust/Nipple Close-Up (Skin)", Image.open(tmp / "cur_macro.png")),
            (f"CC0 MPFB2 Young Perky Ref Front | y_ap={m_mpfb['apex_mm'][1]}mm", Image.open(tmp / "ref_0.png")),
            ("CC0 MPFB2 Young Perky Ref 45°", Image.open(tmp / "ref_45.png")),
            (f"CC0 MPFB2 Young Perky Ref Side 90° | pitch={m_mpfb['pitch_deg']:+.1f}°", Image.open(tmp / "ref_90.png")),
            ("CC0 MPFB2 Artist-Sculpted Nipple/Bust Macro", Image.open(tmp / "ref_macro.png")),
            ("LIVE Studio Current 45° (User Critique Target)", live_45),
            ("LIVE Studio Current Side 90° (Too Long / Droopy)", live_90),
            ("CC0 Female Skin Texture Ref (Organic Areola/Pores)", cc0_crop),
            ("Sagittal Profile Overlay (Current vs CC0 vs Mallucci 45:55)", plot_im),
        ]
        compose_sheet(
            OUT_DIR / "bust_sculpt_reference_sheet.png",
            "Bust & Nipple Sculpt Reference Board — Current v5 vs CC0 MPFB2 Young Perky & Mallucci 45:55",
            tiles,
            ncols=4,
            tw=480,
            th=480,
        )


def build_iter_preview(out_name: str = "sculpt_iter_preview.png"):
    OUT_DIR.mkdir(parents=True, exist_ok=True)
    m_cur = compute_bust_metrics(REF_NPZ)
    print("[PREVIEW METRICS]", json.dumps(m_cur), flush=True)
    with tempfile.TemporaryDirectory(prefix="stage_b_prev_") as td:
        tmp = Path(td)
        ap_y = m_cur["apex_mm"][1] * 1e-3
        ap_x = m_cur["apex_mm"][0] * 1e-3
        ap_z = m_cur["apex_mm"][2] * 1e-3
        jobs = [
            {"npz": str(REF_NPZ), "v_key": "V_nat", "f_key": "F_ref", "mode": "clay", "target": [0.0, 1.255, 0.08], "yaw_deg": 0.0, "dist": 0.92, "out": str(tmp / "p0.png")},
            {"npz": str(REF_NPZ), "v_key": "V_nat", "f_key": "F_ref", "mode": "clay", "target": [0.0, 1.255, 0.08], "yaw_deg": 45.0, "dist": 0.92, "out": str(tmp / "p1.png")},
            {"npz": str(REF_NPZ), "v_key": "V_nat", "f_key": "F_ref", "mode": "clay", "target": [0.0, 1.255, 0.08], "yaw_deg": 90.0, "dist": 0.92, "out": str(tmp / "p2.png")},
            {"npz": str(REF_NPZ), "v_key": "V_nat", "f_key": "F_ref", "mode": "clay", "target": [ap_x, ap_y, ap_z - 0.02], "yaw_deg": 52.0, "dist": 0.36, "out": str(tmp / "p3.png")},
            {"npz": str(REF_NPZ), "v_key": "V_nat", "f_key": "F_ref", "mode": "skin", "skin_dir": str(SKIN_DIR), "target": [ap_x, ap_y, ap_z - 0.02], "yaw_deg": 42.0, "dist": 0.42, "out": str(tmp / "p4.png")},
            {"npz": str(REF_NPZ), "v_key": "V_nat", "f_key": "F_ref", "mode": "skin", "skin_dir": str(SKIN_DIR), "target": [0.0, 1.255, 0.08], "yaw_deg": 90.0, "dist": 0.92, "out": str(tmp / "p5.png")},
            {"npz": str(REF_NPZ), "v_key": "V_nat", "delta_key": "d_cup_min", "f_key": "F_ref", "mode": "clay", "target": [0.0, 1.255, 0.08], "yaw_deg": 58.0, "dist": 0.92, "out": str(tmp / "p6.png")},
            {"npz": str(REF_NPZ), "v_key": "V_nat", "delta_key": "d_cup_max", "f_key": "F_ref", "mode": "clay", "target": [0.0, 1.255, 0.08], "yaw_deg": 90.0, "dist": 0.92, "out": str(tmp / "p7.png")},
        ]
        run_blender_renders(jobs, tmp)
        tiles = [
            (f"Natural Clay Front 0° | y_ap={m_cur['apex_mm'][1]}mm", Image.open(tmp / "p0.png")),
            (f"Natural Clay 45° | span={m_cur['span_mm']}mm ({m_cur['upper_lower_pct']})", Image.open(tmp / "p1.png")),
            (f"Natural Clay Side 90° | nip pitch={m_cur['pitch_deg']:+.1f}°", Image.open(tmp / "p2.png")),
            ("Nipple & Bust Close-Up Macro (Clay)", Image.open(tmp / "p3.png")),
            ("Bust & Nipple Close-Up Macro (4K Skin)", Image.open(tmp / "p4.png")),
            ("Natural Side 90° (4K Skin)", Image.open(tmp / "p5.png")),
            ("A-Cup (cupsize=0.0) Clear 58° Clay", Image.open(tmp / "p6.png")),
            ("DD-Cup (cupsize=1.0) Side 90° Clay", Image.open(tmp / "p7.png")),
        ]
        compose_sheet(
            OUT_DIR / out_name,
            f"Stage B Sculpt Preview | apex={m_cur['apex_mm']} span={m_cur['span_mm']}mm pitch={m_cur['pitch_deg']:+.1f}°",
            tiles,
            ncols=4,
            tw=480,
            th=480,
        )


def make_horizontal_girth_plot(cur_npz: Path, size: int = 512) -> Image.Image:
    """Renders a crisp mm-accurate horizontal transverse slice `z(x)` at `y_apex` comparing
    Natural vs DD-cup vs A-cup so girth/roundness vs forward length is immediately legible."""
    im = Image.new("RGB", (size, size), (24, 27, 34))
    dr = ImageDraw.Draw(im)
    f_sm, f_md = load_font(13), load_font(15)
    # X: 0..140 mm -> px 52..486; Z: 30..180 mm -> py 462..54
    def to_px(x_mm: float, z_mm: float) -> tuple[int, int]:
        px = int(52 + (x_mm / 140.0) * (size - 72))
        py = int(462 - ((z_mm - 30.0) / 150.0) * 408)
        return px, py

    for z_g in range(40, 185, 20):
        _, py = to_px(0, z_g)
        dr.line([(52, py), (size - 20, py)], fill=(42, 47, 58), width=1)
        dr.text((8, py - 7), f"{z_g}", fill=(135, 145, 165), font=f_sm)
    for x_g in range(0, 145, 20):
        px, _ = to_px(x_g, 30)
        dr.line([(px, 54), (px, 462)], fill=(42, 47, 58), width=1)
        dr.text((px - 8, 468), f"{x_g}", fill=(135, 145, 165), font=f_sm)

    dc = np.load(cur_npz)
    Vn = dc["V_nat"].astype(np.float64) * 1000.0
    Vdd = (dc["V_nat"] + dc["d_cup_max"]).astype(np.float64) * 1000.0
    Vaa = (dc["V_nat"] + dc["d_cup_min"]).astype(np.float64) * 1000.0
    ap_i = int(dc["apex_vert_idx"][0])
    y_ap = float(Vn[ap_i, 1])

    def h_slice(Vmm: np.ndarray):
        pts = []
        for x0 in range(0, 134, 4):
            m = (Vmm[:, 0] >= x0) & (Vmm[:, 0] < x0 + 6) & (np.abs(Vmm[:, 1] - y_ap) < 6.0) & (Vmm[:, 2] > 25)
            if m.any():
                pts.append((x0 + 3.0, float(np.percentile(Vmm[m, 2], 85))))
        return pts

    for col, Vm in (((135, 145, 165), Vaa), ((235, 95, 95), Vn), ((245, 190, 75), Vdd)):
        sl = h_slice(Vm)
        if len(sl) > 1:
            dr.line([to_px(x, z) for x, z in sl], fill=col, width=3)

    dr.text((58, 12), f"Horizontal Girth Slice z(x) at y={y_ap:.0f}mm", fill=(235, 238, 245), font=f_md)
    dr.text((260, 62), "RED: Natural (C)", fill=(235, 95, 95), font=f_sm)
    dr.text((260, 80), "GOLD: DD-Cup (Girth)", fill=(245, 190, 75), font=f_sm)
    dr.text((260, 98), "GREY: A-Cup", fill=(135, 145, 165), font=f_sm)
    return im


def build_clay_mannequin_sheet(out_name: str = "clay_mannequin_bust_compare.png"):
    """Renders a 100% pure matte grey clay mannequin 3x4 sheet (Natural Front/45/90 + Sagittal Plot,
    DD-Cup Front/45/90 + Horizontal Girth Plot, A-Cup 58° / Soft 90° / Perky 90° / IMF Close-up 45°)
    so Astra can evaluate and sculpt round girth, short projection, crisp IMF resting fold, and sliders."""
    OUT_DIR.mkdir(parents=True, exist_ok=True)
    m_cur = compute_bust_metrics(REF_NPZ)
    print("[CLAY MANNEQUIN METRICS]", json.dumps(m_cur), flush=True)
    with tempfile.TemporaryDirectory(prefix="stage_b_clay_") as td:
        tmp = Path(td)
        mpfb_npz = tmp / "cc0_mpfb2_perky.npz"
        build_cc0_mpfb2_perky_ref(mpfb_npz)
        plot_sag = make_sagittal_plot(mpfb_npz, REF_NPZ)
        plot_gir = make_horizontal_girth_plot(REF_NPZ)
        jobs = [
            {"npz": str(REF_NPZ), "v_key": "V_nat", "f_key": "F_ref", "mode": "clay", "target": [0.0, 1.250, 0.08], "yaw_deg": 0.0, "dist": 0.90, "out": str(tmp / "c0.png")},
            {"npz": str(REF_NPZ), "v_key": "V_nat", "f_key": "F_ref", "mode": "clay", "target": [0.0, 1.250, 0.08], "yaw_deg": 45.0, "dist": 0.90, "out": str(tmp / "c1.png")},
            {"npz": str(REF_NPZ), "v_key": "V_nat", "f_key": "F_ref", "mode": "clay", "target": [0.0, 1.250, 0.08], "yaw_deg": 90.0, "dist": 0.90, "out": str(tmp / "c2.png")},
            {"npz": str(REF_NPZ), "v_key": "V_nat", "delta_key": "d_cup_max", "f_key": "F_ref", "mode": "clay", "target": [0.0, 1.250, 0.08], "yaw_deg": 0.0, "dist": 0.90, "out": str(tmp / "c3.png")},
            {"npz": str(REF_NPZ), "v_key": "V_nat", "delta_key": "d_cup_max", "f_key": "F_ref", "mode": "clay", "target": [0.0, 1.250, 0.08], "yaw_deg": 45.0, "dist": 0.90, "out": str(tmp / "c4.png")},
            {"npz": str(REF_NPZ), "v_key": "V_nat", "delta_key": "d_cup_max", "f_key": "F_ref", "mode": "clay", "target": [0.0, 1.250, 0.08], "yaw_deg": 90.0, "dist": 0.90, "out": str(tmp / "c5.png")},
            {"npz": str(REF_NPZ), "v_key": "V_nat", "delta_key": "d_cup_min", "f_key": "F_ref", "mode": "clay", "target": [0.0, 1.250, 0.08], "yaw_deg": 58.0, "dist": 0.90, "out": str(tmp / "c6.png")},
            {"npz": str(REF_NPZ), "v_key": "V_nat", "delta_key": "d_firm_min", "f_key": "F_ref", "mode": "clay", "target": [0.0, 1.250, 0.08], "yaw_deg": 90.0, "dist": 0.90, "out": str(tmp / "c7.png")},
            {"npz": str(REF_NPZ), "v_key": "V_nat", "delta_key": "d_firm_max", "f_key": "F_ref", "mode": "clay", "target": [0.0, 1.250, 0.08], "yaw_deg": 90.0, "dist": 0.90, "out": str(tmp / "c8.png")},
            {"npz": str(REF_NPZ), "v_key": "V_nat", "f_key": "F_ref", "mode": "clay", "target": [0.05, 1.228, 0.11], "yaw_deg": 40.0, "dist": 0.48, "out": str(tmp / "c9.png")},
        ]
        run_blender_renders(jobs, tmp)
        tiles = [
            (f"Natural Clay Front 0° | y_ap={m_cur['apex_mm'][1]}mm", Image.open(tmp / "c0.png")),
            (f"Natural Clay 45° | span={m_cur['span_mm']}mm ({m_cur['upper_lower_pct']})", Image.open(tmp / "c1.png")),
            (f"Natural Clay Side 90° | pitch={m_cur['pitch_deg']:+.1f}°", Image.open(tmp / "c2.png")),
            ("Sagittal Profile Overlay (RED=New vs CYAN=MPFB2)", plot_sag),
            ("DD-Cup (cupsize=1.0) Front 0° Clay", Image.open(tmp / "c3.png")),
            ("DD-Cup (cupsize=1.0) Oblique 45° Clay", Image.open(tmp / "c4.png")),
            ("DD-Cup (cupsize=1.0) Side 90° Clay", Image.open(tmp / "c5.png")),
            ("Horizontal Girth Slice z(x) (Natural vs DD vs A)", plot_gir),
            ("A-Cup (cupsize=0.0) Clear 58° Clay", Image.open(tmp / "c6.png")),
            ("Soft (firmness=0.0) Side 90° Clay", Image.open(tmp / "c7.png")),
            ("Perky (firmness=1.0) Side 90° Clay", Image.open(tmp / "c8.png")),
            ("Natural Lower-Pole & IMF Fold Close-Up 40° Clay", Image.open(tmp / "c9.png")),
        ]
        compose_sheet(
            OUT_DIR / out_name,
            f"Clay Mannequin Bust Silhouette | apex={m_cur['apex_mm']} span={m_cur['span_mm']}mm pitch={m_cur['pitch_deg']:+.1f}°",
            tiles,
            ncols=4,
            tw=480,
            th=480,
        )


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--make-ref", action="store_true")
    ap.add_argument("--clay-only", action="store_true")
    ap.add_argument("--out", default="sculpt_iter_preview.png")
    args = ap.parse_args()
    if args.make_ref:
        build_reference_board()
    elif args.clay_only:
        build_clay_mannequin_sheet(args.out if args.out != "sculpt_iter_preview.png" else "clay_mannequin_bust_compare.png")
    else:
        build_iter_preview(args.out)


if __name__ == "__main__":
    main()
