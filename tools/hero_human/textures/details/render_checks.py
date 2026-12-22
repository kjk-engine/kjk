"""Blender 5.2 Cycles OPTIX test renders for H5b detail textures.

Renders:
  1. Eyeball sphere using the exact r = 0.5 * (theta / pi)^0.7 UV layout:
     - front (0 deg) and 40 deg macro views, plus a 4-color comparison and portrait scale.
  2. Eyebrow (62x26 mm) and upper/lower eyelash (34x11 mm, 34x7 mm) strips on a curved
     skin-coloured surface at real size, both close-up macro and portrait scale.
  3. Teeth, gums, and tongue on the real GNM Head v4 mesh (closed smile + open mouth
     showing tongue and papillae, close-up macro and portrait scale).

Run:
  "C:/Program Files/Blender Foundation/Blender 5.2/blender.exe" -b --factory-startup -P tools/hero_human/textures/details/render_checks.py
"""
from __future__ import annotations

import math
import os
import sys
from pathlib import Path

import bpy
import mathutils
import numpy as np

REPO = Path(__file__).resolve().parents[4]
WORK = REPO / "tools/mpfb_mannequin/work_mpfb"
SHARED = WORK / "hero/textures/shared"
CHECKS = SHARED / "checks"
GNM_NPZ = WORK / "head_sources/cache/v4_0/gnm_head.npz"


def reset_scene(res_x: int = 1024, res_y: int = 1024, samples: int = 64) -> bpy.types.Scene:
    bpy.ops.wm.read_factory_settings(use_empty=True)
    sc = bpy.context.scene
    sc.render.engine = "CYCLES"
    prefs = bpy.context.preferences.addons["cycles"].preferences
    try:
        prefs.compute_device_type = "OPTIX"
        prefs.get_devices()
        used = False
        for d in prefs.devices:
            if d.type == "OPTIX":
                d.use = True
                used = True
            else:
                d.use = False
        sc.cycles.device = "GPU" if used else "CPU"
    except Exception:
        sc.cycles.device = "CPU"
    sc.cycles.samples = samples
    sc.cycles.use_denoising = True
    sc.cycles.max_bounces = 8
    sc.cycles.transparent_max_bounces = 12
    sc.render.resolution_x = res_x
    sc.render.resolution_y = res_y
    sc.render.image_settings.file_format = "PNG"
    sc.view_settings.view_transform = "AgX"
    try:
        sc.view_settings.look = "AgX - Medium High Contrast"
    except Exception:
        pass

    world = bpy.data.worlds.new("Studio")
    sc.world = world
    world.use_nodes = True
    bg = world.node_tree.nodes["Background"]
    bg.inputs[0].default_value = (0.14, 0.145, 0.16, 1.0)
    bg.inputs[1].default_value = 0.55
    return sc


def add_area_light(sc, name: str, loc, target, energy: float, size: float, color=(1.0, 0.98, 0.96)):
    ld = bpy.data.lights.new(name, "AREA")
    ld.energy = energy
    ld.size = size
    ld.color = color
    lo = bpy.data.objects.new(name, ld)
    lo.location = mathutils.Vector(loc)
    lo.rotation_euler = (mathutils.Vector(target) - lo.location).to_track_quat("-Z", "Y").to_euler()
    sc.collection.objects.link(lo)
    return lo


def add_camera(sc, loc, target, lens_mm: float = 85.0):
    cd = bpy.data.cameras.new("Cam")
    cd.lens = lens_mm
    cd.clip_start = 0.001
    cd.clip_end = 10.0
    co = bpy.data.objects.new("Cam", cd)
    co.location = mathutils.Vector(loc)
    co.rotation_euler = (mathutils.Vector(target) - co.location).to_track_quat("-Z", "Y").to_euler()
    sc.collection.objects.link(co)
    sc.camera = co
    return co


def load_img(path: Path, non_color: bool = False):
    im = bpy.data.images.load(str(path), check_existing=True)
    im.colorspace_settings.name = "Non-Color" if non_color else "sRGB"
    return im


def make_eyeball_mesh(name: str, radius: float = 0.012, n_theta: int = 72, n_phi: int = 96):
    """Build eyeball sphere with optical axis along -Y, brow along +Z, and exact H5b UV layout."""
    verts = []
    uvs_v = []
    # Pole at theta = 0 (pupil center) -> +y=-radius
    verts.append((0.0, -radius, 0.0))
    uvs_v.append((0.5, 0.5))

    # Rings from very small theta to pi - eps so pole cap stays tiny inside pupil
    thetas = np.linspace(0.004, math.pi - 0.02, n_theta)
    phis = np.linspace(0.0, 2.0 * math.pi, n_phi, endpoint=False)

    for th in thetas:
        # Subtle anatomical corneal bulge inside iris (theta < 0.514 rad)
        bulge = 0.0
        if th < 0.52:
            bulge = 0.00055 * (math.cos(0.5 * math.pi * (th / 0.52)) ** 1.6)
        r_3d = radius + bulge
        r_uv = 0.5 * ((th / math.pi) ** 0.7)
        st, ct = math.sin(th), math.cos(th)
        for ph in phis:
            cp, sp = math.cos(ph), math.sin(ph)
            x = r_3d * st * cp
            y = -r_3d * ct
            z = r_3d * st * sp
            verts.append((x, y, z))
            uvs_v.append((0.5 + r_uv * cp, 0.5 + r_uv * sp))

    # Back pole at theta = pi
    back_idx = len(verts)
    verts.append((0.0, radius, 0.0))
    uvs_v.append((0.5, 0.5))

    faces = []
    # Front cap triangles
    for j in range(n_phi):
        jn = (j + 1) % n_phi
        faces.append((0, 1 + j, 1 + jn))
    # Quad rings
    for i in range(n_theta - 1):
        r0 = 1 + i * n_phi
        r1 = 1 + (i + 1) * n_phi
        for j in range(n_phi):
            jn = (j + 1) % n_phi
            faces.append((r0 + j, r1 + j, r1 + jn, r0 + jn))
    # Back cap
    last_r = 1 + (n_theta - 1) * n_phi
    for j in range(n_phi):
        jn = (j + 1) % n_phi
        faces.append((last_r + j, back_idx, last_r + jn))

    me = bpy.data.meshes.new(name)
    me.from_pydata(verts, [], faces)
    uv_layer = me.uv_layers.new(name="UVMap")
    for poly in me.polygons:
        poly.use_smooth = True
        for li in poly.loop_indices:
            vi = me.loops[li].vertex_index
            uv_layer.data[li].uv = uvs_v[vi]
    me.update()
    return me


def make_eye_material(name: str, color_path: Path):
    mat = bpy.data.materials.new(name)
    mat.use_nodes = True
    nt = mat.node_tree
    nt.nodes.clear()

    out = nt.nodes.new("ShaderNodeOutputMaterial")
    bsdf = nt.nodes.new("ShaderNodeBsdfPrincipled")
    bsdf.inputs["Roughness"].default_value = 0.045
    bsdf.inputs["IOR"].default_value = 1.38
    if "Coat Weight" in bsdf.inputs:
        bsdf.inputs["Coat Weight"].default_value = 1.0
        bsdf.inputs["Coat Roughness"].default_value = 0.015
        bsdf.inputs["Coat IOR"].default_value = 1.376
    if "Subsurface Weight" in bsdf.inputs:
        # Keep pupil pure deep black without SSS light bleed
        bsdf.inputs["Subsurface Weight"].default_value = 0.0

    tex_c = nt.nodes.new("ShaderNodeTexImage")
    tex_c.image = load_img(color_path, non_color=False)

    tex_n = nt.nodes.new("ShaderNodeTexImage")
    tex_n.image = load_img(SHARED / "eye_normal.png", non_color=True)

    nmap = nt.nodes.new("ShaderNodeNormalMap")
    nmap.inputs["Strength"].default_value = 0.55

    nt.links.new(tex_c.outputs["Color"], bsdf.inputs["Base Color"])
    nt.links.new(tex_n.outputs["Color"], nmap.inputs["Color"])
    nt.links.new(nmap.outputs["Normal"], bsdf.inputs["Normal"])
    nt.links.new(bsdf.outputs["BSDF"], out.inputs["Surface"])
    return mat


def render_eyes() -> None:
    # 1. Single hero eye (blue_grey) front (0 deg) and 40 deg macro
    for view_name, yaw_deg, dist, res in [
        ("render_eye_front.png", 0.0, 0.085, 1024),
        ("render_eye_40deg.png", 40.0, 0.088, 1024),
        ("render_eye_portrait_scale.png", 12.0, 0.24, 1024),
    ]:
        sc = reset_scene(res, res, samples=64)
        me = make_eyeball_mesh("Eye")
        me.materials.append(make_eye_material("EyeMat", SHARED / "eye_blue_grey_color.png"))
        ob = bpy.data.objects.new("Eye", me)
        sc.collection.objects.link(ob)

        # Realistic softbox portrait lighting (keep catchlights cleanly off the center of the pupil at 0 and 40 deg)
        add_area_light(sc, "Key", (0.14, -0.16, 0.16), (0, 0, 0), energy=1.6, size=0.10, color=(1.0, 0.98, 0.95))
        add_area_light(sc, "Fill", (-0.22, -0.04, 0.10), (0, 0, 0), energy=0.55, size=0.16, color=(0.90, 0.94, 1.0))
        add_area_light(sc, "Rim", (0.04, 0.10, 0.14), (0, 0, 0), energy=0.45, size=0.10, color=(1.0, 0.99, 0.98))

        ang = math.radians(yaw_deg)
        cam_loc = (dist * math.sin(ang), -dist * math.cos(ang), 0.002)
        add_camera(sc, cam_loc, (0.0, 0.0, 0.0), lens_mm=85.0)
        sc.render.filepath = str(CHECKS / view_name)
        bpy.ops.render.render(write_still=True)

    # 2. Four eye colours side-by-side on spheres (blue_grey, green, hazel, dark_brown)
    sc = reset_scene(1600, 480, samples=56)
    colors = ["blue_grey", "green", "hazel", "dark_brown"]
    spacing = 0.028
    for idx, cname in enumerate(colors):
        x = (idx - 1.5) * spacing
        me = make_eyeball_mesh(f"Eye_{cname}")
        me.materials.append(make_eye_material(f"EyeMat_{cname}", SHARED / f"eye_{cname}_color.png"))
        ob = bpy.data.objects.new(f"Eye_{cname}", me)
        ob.location = (x, 0.0, 0.0)
        ob.rotation_euler = (0.0, 0.0, math.radians(-14.0))
        sc.collection.objects.link(ob)

    add_area_light(sc, "Key", (0.16, -0.20, 0.18), (0, 0, 0), energy=2.2, size=0.12, color=(1.0, 0.98, 0.95))
    add_area_light(sc, "Fill", (-0.24, -0.06, 0.12), (0, 0, 0), energy=0.75, size=0.20, color=(0.90, 0.94, 1.0))
    add_camera(sc, (0.0, -0.22, 0.004), (0.0, 0.0, 0.0), lens_mm=68.0)
    sc.render.filepath = str(CHECKS / "render_eyes_quad.png")
    bpy.ops.render.render(write_still=True)


def make_curved_strip(
    name: str,
    width_m: float,
    height_m: float,
    u_range=(0.0, 1.0),
    v_range=(0.0, 1.0),
    curve_x_r: float = 0.085,
    curl_z_fn=None,
    offset_y: float = 0.0,
    z_base: float = 0.0,
    nx: int = 40,
    ny: int = 16,
):
    """Build a smoothly curved strip in real-world metres facing -Y (camera)."""
    verts = []
    uvs_v = []
    faces = []
    for iy in range(ny + 1):
        fv = iy / ny
        v_uv = v_range[0] + fv * (v_range[1] - v_range[0])
        for ix in range(nx + 1):
            fu = ix / nx
            u_uv = u_range[0] + fu * (u_range[1] - u_range[0])
            x_flat = (fu - 0.5) * width_m
            # Wrap gently around brow/face horizontal cylinder of radius curve_x_r
            ang = x_flat / curve_x_r
            x = curve_x_r * math.sin(ang)
            y = curve_x_r * (1.0 - math.cos(ang)) + offset_y
            z = z_base + fv * height_m
            if curl_z_fn is not None:
                dy_c, dz_c = curl_z_fn(fu, fv)
                y += dy_c
                z += dz_c
            verts.append((x, y, z))
            uvs_v.append((u_uv, v_uv))

    for iy in range(ny):
        for ix in range(nx):
            a = iy * (nx + 1) + ix
            b = a + 1
            c_i = a + (nx + 1) + 1
            d = a + (nx + 1)
            faces.append((a, b, c_i, d))

    me = bpy.data.meshes.new(name)
    me.from_pydata(verts, [], faces)
    uv_layer = me.uv_layers.new(name="UVMap")
    for poly in me.polygons:
        poly.use_smooth = True
        for li in poly.loop_indices:
            uv_layer.data[li].uv = uvs_v[me.loops[li].vertex_index]
    me.update()
    return me


def make_skin_material(name: str = "Skin"):
    mat = bpy.data.materials.new(name)
    mat.use_nodes = True
    bsdf = mat.node_tree.nodes["Principled BSDF"]
    bsdf.inputs["Base Color"].default_value = (0.56, 0.34, 0.25, 1.0)
    bsdf.inputs["Roughness"].default_value = 0.48
    if "Subsurface Weight" in bsdf.inputs:
        bsdf.inputs["Subsurface Weight"].default_value = 0.25
        bsdf.inputs["Subsurface Scale"].default_value = 0.004
    return mat


def make_brow_material(name: str, color_path: Path, height_path: Path, tint=(0.14, 0.095, 0.070)):
    mat = bpy.data.materials.new(name)
    mat.use_nodes = True
    nt = mat.node_tree
    nt.nodes.clear()

    out = nt.nodes.new("ShaderNodeOutputMaterial")
    bsdf = nt.nodes.new("ShaderNodeBsdfPrincipled")
    bsdf.inputs["Roughness"].default_value = 0.38
    if "Specular IOR Level" in bsdf.inputs:
        bsdf.inputs["Specular IOR Level"].default_value = 0.45

    tex_c = nt.nodes.new("ShaderNodeTexImage")
    tex_c.image = load_img(color_path, non_color=False)

    # Tint the grayscale brow brightness by natural hair color
    mix_mul = nt.nodes.new("ShaderNodeMix")
    mix_mul.data_type = "RGBA"
    mix_mul.blend_type = "MULTIPLY"
    mix_mul.inputs["Factor"].default_value = 1.0
    mix_mul.inputs["B"].default_value = (*tint, 1.0)

    tex_h = nt.nodes.new("ShaderNodeTexImage")
    tex_h.image = load_img(height_path, non_color=True)
    bump = nt.nodes.new("ShaderNodeBump")
    bump.inputs["Strength"].default_value = 0.35
    bump.inputs["Distance"].default_value = 0.0005

    nt.links.new(tex_c.outputs["Color"], mix_mul.inputs["A"])
    nt.links.new(mix_mul.outputs["Result"], bsdf.inputs["Base Color"])
    nt.links.new(tex_c.outputs["Alpha"], bsdf.inputs["Alpha"])
    nt.links.new(tex_h.outputs["Color"], bump.inputs["Height"])
    nt.links.new(bump.outputs["Normal"], bsdf.inputs["Normal"])
    nt.links.new(bsdf.outputs["BSDF"], out.inputs["Surface"])
    return mat


def make_lash_material(name: str, color_path: Path):
    mat = bpy.data.materials.new(name)
    mat.use_nodes = True
    nt = mat.node_tree
    nt.nodes.clear()

    out = nt.nodes.new("ShaderNodeOutputMaterial")
    bsdf = nt.nodes.new("ShaderNodeBsdfPrincipled")
    bsdf.inputs["Roughness"].default_value = 0.32

    tex_c = nt.nodes.new("ShaderNodeTexImage")
    tex_c.image = load_img(color_path, non_color=False)

    nt.links.new(tex_c.outputs["Color"], bsdf.inputs["Base Color"])
    nt.links.new(tex_c.outputs["Alpha"], bsdf.inputs["Alpha"])
    nt.links.new(bsdf.outputs["BSDF"], out.inputs["Surface"])
    return mat


def render_brow_and_lash() -> None:
    # Real-size curved skin patch (90 x 65 mm) with 62x26 mm brow strip above and 34x11 / 34x7 mm lashes below
    configs = [
        ("render_brow_lash_bastila_macro.png", "brow_straight_dark", "lash_long_dark", (0.11, 0.075, 0.055), 0.20, 1024),
        ("render_brow_lash_natural_macro.png", "brow_natural", "lash_natural", (0.18, 0.125, 0.090), 0.20, 1024),
        ("render_brow_lash_male_macro.png", "brow_male_heavy", "lash_short", (0.14, 0.10, 0.075), 0.20, 1024),
        ("render_brow_lash_portrait.png", "brow_straight_dark", "lash_long_dark", (0.11, 0.075, 0.055), 0.48, 1024),
    ]

    for out_name, brow_st, lash_st, hair_tint, cam_dist, res in configs:
        sc = reset_scene(res, res, samples=64)

        # Curved skin surface representing supraorbital brow ridge & eyelids
        skin_me = make_curved_strip(
            "SkinBase", width_m=0.092, height_m=0.068,
            curve_x_r=0.082, offset_y=0.0, z_base=-0.032, nx=48, ny=32,
        )
        skin_me.materials.append(make_skin_material())
        sc.collection.objects.link(bpy.data.objects.new("SkinBase", skin_me))

        # Brow card at exact physical size: 62 mm x 26 mm hovering 0.25 mm off skin
        brow_me = make_curved_strip(
            "BrowCard", width_m=0.062, height_m=0.026,
            curve_x_r=0.082, offset_y=-0.00028, z_base=0.004, nx=48, ny=20,
        )
        brow_me.materials.append(make_brow_material(
            "BrowMat", SHARED / f"{brow_st}.png", SHARED / f"{brow_st}_height.png", tint=hair_tint
        ))
        sc.collection.objects.link(bpy.data.objects.new("BrowCard", brow_me))

        # Upper lash strip: exact 34 mm wide x 11 mm lash length (v in [0.5, 1.0]), curving outward & up
        def upper_curl(fu, fv):
            # Lashes emerge forward (-y) and curl gently upward (+z) along an arched upper lid
            lid_arch = 0.0045 * math.sin(math.pi * fu)
            dy = -0.0075 * math.sin(0.65 * math.pi * fv)
            dz = lid_arch - 0.0025 * (1.0 - math.cos(0.55 * math.pi * fv))
            return dy, dz

        up_lash_me = make_curved_strip(
            "UpperLash", width_m=0.034, height_m=0.011,
            u_range=(0.0, 1.0), v_range=(0.5, 1.0),
            curve_x_r=0.082, curl_z_fn=upper_curl, offset_y=-0.0004, z_base=-0.014, nx=40, ny=12,
        )
        up_lash_me.materials.append(make_lash_material("LashMat", SHARED / f"{lash_st}.png"))
        sc.collection.objects.link(bpy.data.objects.new("UpperLash", up_lash_me))

        # Lower lash strip: exact 34 mm wide x 7 mm lash length (v in [0.0, 0.5]), curving outward & down
        def lower_curl(fu, fv):
            lid_dip = -0.0032 * math.sin(math.pi * fu)
            dy = -0.0052 * math.sin(0.60 * math.pi * fv)
            # Flip height direction so lower lashes grow downward from the lower lid margin
            dz = lid_dip - 2.0 * fv * 0.007
            return dy, dz

        lo_lash_me = make_curved_strip(
            "LowerLash", width_m=0.034, height_m=0.007,
            u_range=(0.0, 1.0), v_range=(0.0, 0.5),
            curve_x_r=0.082, curl_z_fn=lower_curl, offset_y=-0.0004, z_base=-0.019, nx=40, ny=10,
        )
        lo_lash_me.materials.append(up_lash_me.materials[0])
        sc.collection.objects.link(bpy.data.objects.new("LowerLash", lo_lash_me))

        # Studio portrait lighting
        add_area_light(sc, "Key", (0.16, -0.22, 0.18), (0, 0, 0), energy=3.2, size=0.18, color=(1.0, 0.98, 0.95))
        add_area_light(sc, "Fill", (-0.18, -0.18, 0.02), (0, 0, 0), energy=1.1, size=0.24, color=(0.92, 0.95, 1.0))
        add_area_light(sc, "Rim", (0.0, 0.12, 0.16), (0, 0, 0), energy=0.6, size=0.14)

        add_camera(sc, (0.015, -cam_dist, -0.002), (0.0, 0.0, -0.001), lens_mm=85.0)
        sc.render.filepath = str(CHECKS / out_name)
        bpy.ops.render.render(write_still=True)


def build_gnm_mouth_object(name: str, open_jaw: bool = False):
    """Build Blender mesh of GNM Head v4 teeth, gums, and tongue with H5b 2048x1024 UVs."""
    d = np.load(GNM_NPZ, allow_pickle=True)
    v = d["template_vertex_positions"].astype(np.float64).copy()
    if open_jaw:
        # Use GNM's real jawOpen expression if present so we inspect the tongue & inner arch cleanly
        exp_names = [str(n) for n in d["expression_names"]]
        exp_basis = d["expression_basis"]
        applied = False
        for cand in ("jawOpen", "jaw_open", "JawOpen", "mouthOpen"):
            if cand in exp_names:
                idx = exp_names.index(cand)
                v += 0.85 * exp_basis[idx]
                applied = True
                break
        if not applied:
            # Fallback: open lower teeth & tongue cleanly around condyle pivot
            groups_tmp = {str(n): g > 0.5 for n, g in zip(d["vertex_group_names"], d["vertex_groups"])}
            m_lo = groups_tmp["lower_teeth_and_gums"]
            m_to = groups_tmp["tongue"]
            pivot = np.array([0.0, 0.255, 0.040])
            for mask, ang_deg in ((m_lo, 24.0), (m_to, 16.0)):
                a = math.radians(ang_deg)
                p = v[mask] - pivot
                y_new = p[:, 1] * math.cos(a) - p[:, 2] * math.sin(a)
                z_new = p[:, 1] * math.sin(a) + p[:, 2] * math.cos(a)
                v[mask, 1] = pivot[1] + y_new
                v[mask, 2] = pivot[2] + z_new

    quads = d["quads"].astype(np.int32)
    quad_uvs = d["quad_uvs"].astype(np.float64)
    groups = {str(n): g > 0.5 for n, g in zip(d["vertex_group_names"], d["vertex_groups"])}

    m_tg = groups["teeth"] | groups["gums"]
    m_to = groups["tongue"]

    q_tg = m_tg[quads].all(axis=1)
    q_to = m_to[quads].all(axis=1)
    sel_q_idx = np.concatenate([np.nonzero(q_tg)[0], np.nonzero(q_to)[0]])
    is_tongue_q = np.concatenate([np.zeros(q_tg.sum(), dtype=bool), np.ones(q_to.sum(), dtype=bool)])

    # Compact vertices used by selected quads
    sel_quads = quads[sel_q_idx]
    used_v, inv = np.unique(sel_quads, return_inverse=True)
    remapped_quads = inv.reshape(-1, 4)

    # Convert GNM (X left, Y up, +Z forward) -> Blender (X left, -Z -> Y back, Y -> Z up)
    v_sub = v[used_v]
    v_bl = np.stack([v_sub[:, 0], -v_sub[:, 2], v_sub[:, 1]], axis=1)
    # Center around mouth centroid for clean camera framing
    center = v_bl.mean(axis=0)
    v_bl = v_bl - center

    me = bpy.data.meshes.new(name)
    me.from_pydata(v_bl.tolist(), [], remapped_quads.tolist())

    uv_layer = me.uv_layers.new(name="UVMap")
    for p_i, poly in enumerate(me.polygons):
        poly.use_smooth = True
        qi = sel_q_idx[p_i]
        u_off = 0.5 if is_tongue_q[p_i] else 0.0
        for corner_i, li in enumerate(poly.loop_indices):
            u, vv = quad_uvs[qi, corner_i]
            uv_layer.data[li].uv = (u_off + 0.5 * u, vv)
    me.update()

    mat = bpy.data.materials.new(f"{name}_Mat")
    mat.use_nodes = True
    nt = mat.node_tree
    nt.nodes.clear()
    out = nt.nodes.new("ShaderNodeOutputMaterial")
    bsdf = nt.nodes.new("ShaderNodeBsdfPrincipled")
    if "Coat Weight" in bsdf.inputs:
        bsdf.inputs["Coat Weight"].default_value = 0.65
        bsdf.inputs["Coat Roughness"].default_value = 0.06
    if "Subsurface Weight" in bsdf.inputs:
        bsdf.inputs["Subsurface Weight"].default_value = 0.18
        bsdf.inputs["Subsurface Scale"].default_value = 0.0025

    tex_c = nt.nodes.new("ShaderNodeTexImage")
    tex_c.image = load_img(SHARED / "teeth_color.png", non_color=False)
    tex_r = nt.nodes.new("ShaderNodeTexImage")
    tex_r.image = load_img(SHARED / "teeth_rough.png", non_color=True)
    tex_n = nt.nodes.new("ShaderNodeTexImage")
    tex_n.image = load_img(SHARED / "teeth_normal.png", non_color=True)
    nmap = nt.nodes.new("ShaderNodeNormalMap")
    nmap.inputs["Strength"].default_value = 0.85

    nt.links.new(tex_c.outputs["Color"], bsdf.inputs["Base Color"])
    nt.links.new(tex_r.outputs["Color"], bsdf.inputs["Roughness"])
    nt.links.new(tex_n.outputs["Color"], nmap.inputs["Color"])
    nt.links.new(nmap.outputs["Normal"], bsdf.inputs["Normal"])
    nt.links.new(bsdf.outputs["BSDF"], out.inputs["Surface"])

    me.materials.append(mat)
    ob = bpy.data.objects.new(name, me)
    sub = ob.modifiers.new("Subsurf", "SUBSURF")
    sub.levels = sub.render_levels = 1
    return ob


def render_teeth() -> None:
    views = [
        ("render_teeth_front_macro.png", False, (0.0, -0.17, 0.004), (0.0, 0.0, 0.0), 85.0),
        ("render_teeth_angle_macro.png", False, (0.10, -0.14, 0.015), (0.0, 0.0, 0.0), 85.0),
        ("render_teeth_open_tongue.png", True, (0.03, -0.16, 0.045), (0.0, 0.004, -0.005), 85.0),
        ("render_teeth_portrait_scale.png", False, (0.02, -0.42, 0.008), (0.0, 0.0, 0.0), 85.0),
    ]
    for fname, open_jaw, cam_loc, target, lens in views:
        sc = reset_scene(1024, 1024, samples=64)
        ob = build_gnm_mouth_object("GNM_Mouth", open_jaw=open_jaw)
        sc.collection.objects.link(ob)

        add_area_light(sc, "Key", (0.14, -0.22, 0.16), (0, 0, 0), energy=2.5, size=0.22, color=(1.0, 0.98, 0.95))
        add_area_light(sc, "Fill", (-0.18, -0.18, -0.02), (0, 0, 0), energy=0.95, size=0.24, color=(0.94, 0.96, 1.0))
        add_area_light(sc, "Top", (0.0, -0.10, 0.24), (0, 0, 0), energy=0.75, size=0.18)

        add_camera(sc, cam_loc, target, lens_mm=lens)
        sc.render.filepath = str(CHECKS / fname)
        bpy.ops.render.render(write_still=True)


def main() -> None:
    CHECKS.mkdir(parents=True, exist_ok=True)
    only = set(sys.argv[sys.argv.index("--") + 1:]) if "--" in sys.argv else {"eyes", "brows", "teeth"}
    if "eyes" in only:
        print("Rendering eye checks...")
        render_eyes()
    if "brows" in only:
        print("Rendering brow and lash checks...")
        render_brow_and_lash()
    if "teeth" in only:
        print("Rendering GNM teeth, gums and tongue checks...")
        render_teeth()
    print("All Blender 5.2 test renders complete.")


if __name__ == "__main__":
    main()
