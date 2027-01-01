"""Run by `occlusion.py` inside Blender: how much of the surroundings each place of the face can see, as a picture."""
import sys

import bpy
import numpy as np

source, out, size, reach = sys.argv[sys.argv.index("--") + 1 :][:4]
d = np.load(source)
bpy.ops.wm.read_factory_settings(use_empty=True)
sc = bpy.context.scene
sc.render.engine = "CYCLES"
prefs = bpy.context.preferences.addons["cycles"].preferences
prefs.compute_device_type = "OPTIX"
prefs.get_devices()
for dev in prefs.devices:
    dev.use = dev.type == "OPTIX"
sc.cycles.device = "GPU"
sc.cycles.samples = 512
sc.world = bpy.data.worlds.new("w")
sc.world.light_settings.distance = float(reach)


def mesh(name, v, f, uv=None):
    me = bpy.data.meshes.new(name)
    me.from_pydata(v.tolist(), [], f.tolist())
    me.polygons.foreach_set("use_smooth", np.ones(len(f), bool))
    if uv is not None:
        me.uv_layers.new(name="uv").data.foreach_set("uv", uv.reshape(-1).astype(np.float32))
    o = bpy.data.objects.new(name, me)
    sc.collection.objects.link(o)
    return o


skin = mesh("skin", d["v"], d["skin"], d["uv"])
mesh("rest", d["v"], d["rest"])
img = bpy.data.images.new("ao", int(size), int(size), float_buffer=True)
img.colorspace_settings.name = "Non-Color"
mat = bpy.data.materials.new("m")
mat.use_nodes = True
node = mat.node_tree.nodes.new("ShaderNodeTexImage")
node.image = img
mat.node_tree.nodes.active = node
skin.data.materials.append(mat)
bpy.context.view_layer.objects.active = skin
skin.select_set(True)
bpy.ops.object.bake(type="AO", margin=16, use_clear=True)
a = np.empty(int(size) ** 2 * 4, np.float32)
img.pixels.foreach_get(a)
np.save(out, a.reshape(int(size), int(size), 4)[::-1, :, 0])
