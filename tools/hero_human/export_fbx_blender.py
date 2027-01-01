"""Run by `export_gltf.py --fbx` inside Blender: turns the .glb file into an .fbx file for Unreal and other tools."""
import sys
from pathlib import Path

import bpy

path = Path(sys.argv[sys.argv.index("--") + 1])
bpy.ops.wm.read_factory_settings(use_empty=True)
bpy.ops.import_scene.gltf(filepath=str(path), bone_heuristic="TEMPERANCE")
for o in list(bpy.data.objects):
    # The importer draws bones with a helper shape, which is not part of the character.
    if o.type == "MESH" and not o.vertex_groups:
        bpy.data.objects.remove(o)
    elif o.type == "ARMATURE":
        o.name = "Armature"
bpy.ops.export_scene.fbx(filepath=str(path.with_suffix(".fbx")), add_leaf_bones=False, mesh_smooth_type="FACE", use_tspace=True, bake_anim=False, path_mode="RELATIVE")
