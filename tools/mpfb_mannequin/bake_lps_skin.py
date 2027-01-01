#!/usr/bin/env python3
"""Bakes the Lee Perry-Smith 4K head scan (CC-BY 3.0) onto MPFB2's canonical UV layout.

Outputs (inside $MPFB_WORK_DIR/baked_hq):
  - mpfb_lps_bump_4k.png   (16-bit displacement/pore height)
  - mpfb_lps_albedo_4k.png (photographic albedo for high-pass dermis mottling)
  - mpfb_lps_spec_2k.png   (cross-polarized facial specular/oil map)
  - mpfb_lps_mask_2k.png   (face-scan coverage mask)

Cross-platform (Windows 10, Linux, macOS). Set MPFB_WORK_DIR to the folder containing
`mpfb2/`, `mpfb_user_data/`, `scan_lps_4k/`, and `scan_lps/` (defaults to `./work_mpfb`).
"""

from __future__ import annotations

import os
import shutil
import sys
import traceback
from pathlib import Path

import bpy
import numpy as np
from mathutils import Vector

WORK_ROOT = Path(os.environ.get("MPFB_WORK_DIR", Path(__file__).resolve().parent / "work_mpfb")).resolve()
MPFB_PARENT = WORK_ROOT / "mpfb2" / "src"
USER_DATA = WORK_ROOT / "mpfb_user_data"
SCAN_4K = WORK_ROOT / "scan_lps_4k"
SCAN_1K = WORK_ROOT / "scan_lps"
BAKE_DIR = WORK_ROOT / "baked_hq"
BAKE_DIR.mkdir(parents=True, exist_ok=True)


def init_mpfb():
    ext_dir = Path(bpy.utils.user_resource("EXTENSIONS", path="user_default", create=True))
    dst = ext_dir / "mpfb"
    src = MPFB_PARENT / "mpfb"
    if not dst.exists():
        try:
            os.symlink(str(src), str(dst), target_is_directory=True)
        except OSError:
            shutil.copytree(src, dst)
    import addon_utils

    addon_utils.enable("bl_ext.user_default.mpfb", default_set=True, persistent=False)
    from bl_ext.user_default.mpfb.services.locationservice import LocationService

    LocationService._user_data = str(USER_DATA)
    LocationService._user_home = str(USER_DATA)
    LocationService.ensure_user_data_exists = lambda *a, **kw: None


def clear_scene():
    for obj in list(bpy.data.objects):
        bpy.data.objects.remove(obj, do_unlink=True)
    for col in (bpy.data.meshes, bpy.data.materials, bpy.data.lights, bpy.data.cameras, bpy.data.worlds, bpy.data.images):
        for item in list(col):
            if item.users == 0:
                col.remove(item)


def setup_cycles_bake():
    scene = bpy.context.scene
    scene.render.engine = "CYCLES"
    scene.cycles.device = "CPU"
    scene.cycles.samples = 4
    scene.cycles.use_denoising = False
    scene.render.bake.use_selected_to_active = True
    scene.render.bake.cage_extrusion = 0.045
    scene.render.bake.max_ray_distance = 0.085
    scene.render.bake.margin = 16
    scene.render.bake.margin_type = "EXTEND"


def bake_lps_to_mpfb_uv():
    clear_scene()
    setup_cycles_bake()

    from bl_ext.user_default.mpfb.services.humanservice import HumanService
    from bl_ext.user_default.mpfb.services.targetservice import TargetService

    macro = TargetService.get_default_macro_info_dict()
    macro["gender"] = 0.85
    macro["age"] = 0.55
    macro["muscle"] = 0.55
    macro["weight"] = 0.52
    mpfb_obj = HumanService.create_human(
        mask_helpers=True,
        detailed_helpers=True,
        extra_vertex_groups=True,
        feet_on_ground=True,
        scale=0.1,
        macro_detail_dict=macro,
    )
    bpy.context.view_layer.update()
    deps = bpy.context.evaluated_depsgraph_get()
    ev = mpfb_obj.evaluated_get(deps)
    mesh_baked = bpy.data.meshes.new_from_object(ev)
    target = bpy.data.objects.new("MPFB_BakeTarget", mesh_baked)
    bpy.context.scene.collection.objects.link(target)
    bpy.data.objects.remove(mpfb_obj, do_unlink=True)

    tv = np.array([v.co[:] for v in target.data.vertices])
    mpfb_crown_z = float(tv[:, 2].max())
    hv = tv[tv[:, 2] > (mpfb_crown_z - 0.24)]
    mpfb_nose = hv[int(hv[:, 1].argmin())]

    head_obj = SCAN_4K / "head.OBJ"
    if not head_obj.exists():
        head_obj = SCAN_4K / "head.obj"
    bpy.ops.wm.obj_import(filepath=str(head_obj))
    lps = [o for o in bpy.context.selected_objects if o.type == "MESH"][0]
    lps.name = "LPS_Scan"
    bpy.ops.object.transform_apply(location=True, rotation=True, scale=True)

    lv = np.array([(lps.matrix_world @ v.co)[:] for v in lps.data.vertices])
    lps_crown_z = float(lv[:, 2].max())
    lps_head = lv[lv[:, 2] > (lps_crown_z - 0.22)]
    lps_nose = lps_head[int(lps_head[:, 1].argmin())]

    scale = (mpfb_crown_z - mpfb_nose[2]) / max(lps_crown_z - lps_nose[2], 1e-4)
    lps.scale = (scale, scale, scale)
    bpy.context.view_layer.update()
    lps.location = Vector(mpfb_nose - lps_nose * scale)
    bpy.context.view_layer.update()
    for p in lps.data.polygons:
        p.use_smooth = True

    def run_emit_bake(src_img_path: Path, out_path: Path, res: int, is_non_color: bool, bit16: bool = False):
        lps.data.materials.clear()
        smat = bpy.data.materials.new("LPS_Emit")
        smat.use_nodes = True
        snt = smat.node_tree
        snt.nodes.clear()
        out_n = snt.nodes.new("ShaderNodeOutputMaterial")
        emit_n = snt.nodes.new("ShaderNodeEmission")
        tex_n = snt.nodes.new("ShaderNodeTexImage")
        img_in = bpy.data.images.load(str(src_img_path), check_existing=True)
        if is_non_color:
            img_in.colorspace_settings.name = "Non-Color"
        tex_n.image = img_in
        snt.links.new(tex_n.outputs["Color"], emit_n.inputs["Color"])
        snt.links.new(emit_n.outputs["Emission"], out_n.inputs["Surface"])
        lps.data.materials.append(smat)

        target.data.materials.clear()
        tmat = bpy.data.materials.new("MPFB_BakeDst")
        tmat.use_nodes = True
        tnt = tmat.node_tree
        tnt.nodes.clear()
        tout = tnt.nodes.new("ShaderNodeOutputMaterial")
        tbsdf = tnt.nodes.new("ShaderNodeBsdfPrincipled")
        tnt.links.new(tbsdf.outputs["BSDF"], tout.inputs["Surface"])
        bimg = bpy.data.images.new(
            out_path.name, width=res, height=res, alpha=False, float_buffer=bit16
        )
        if is_non_color:
            bimg.colorspace_settings.name = "Non-Color"
        bimg.generated_color = (0.5, 0.5, 0.5, 1.0) if is_non_color else (0.0, 0.0, 0.0, 1.0)
        bnode = tnt.nodes.new("ShaderNodeTexImage")
        bnode.image = bimg
        tnt.nodes.active = bnode
        target.data.materials.append(tmat)

        bpy.ops.object.select_all(action="DESELECT")
        lps.select_set(True)
        target.select_set(True)
        bpy.context.view_layer.objects.active = target
        bpy.ops.object.bake(type="EMIT")

        scene = bpy.context.scene
        scene.render.image_settings.file_format = "PNG"
        scene.render.image_settings.color_mode = "RGB"
        scene.render.image_settings.color_depth = "16" if bit16 else "8"
        bimg.save_render(str(out_path), scene=scene)
        print(f"[bake] wrote {out_path} ({res}x{res}, 16bit={bit16})", flush=True)

    run_emit_bake(SCAN_4K / "bump.png", BAKE_DIR / "mpfb_lps_bump_4k.png", 4096, True, True)
    run_emit_bake(SCAN_4K / "lambertian.jpg", BAKE_DIR / "mpfb_lps_albedo_4k.png", 4096, False, False)
    run_emit_bake(SCAN_1K / "Map-SPEC.jpg", BAKE_DIR / "mpfb_lps_spec_2k.png", 2048, True, False)

    white_tmp = BAKE_DIR / "_white.png"
    wimg = bpy.data.images.new("_white", width=64, height=64, alpha=False)
    wimg.pixels[:] = [1.0] * (64 * 64 * 4)
    wimg.filepath_raw = str(white_tmp)
    wimg.file_format = "PNG"
    wimg.save()
    run_emit_bake(white_tmp, BAKE_DIR / "mpfb_lps_mask_2k.png", 2048, True, False)


if __name__ == "__main__":
    try:
        init_mpfb()
        bake_lps_to_mpfb_uv()
        print("[bake] DONE", flush=True)
    except Exception:
        traceback.print_exc()
        sys.exit(1)
