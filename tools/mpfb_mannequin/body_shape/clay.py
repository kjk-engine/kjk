"""Draws many bodies in one picture with Blender's Workbench. It is a quick look before the real pictures from Studio.

  blender -b --factory-startup -P clay.py -- <shapes.npz> <out.png> [yaw,yaw,...] [row width] [low,high]

`shapes.npz` holds V (bodies, points, 3), F, U (bodies, cloth points, 3), UF and names. The cloth is always drawn.
With C (bodies, points, 3) the skin gets those colours, for example from stretch_map.py.
"""
import math
import sys

import bpy
import mathutils
import numpy as np

a = sys.argv[sys.argv.index("--") + 1:]
d = np.load(a[0])
import os
out = os.path.abspath(a[1])
yaws = [float(x) for x in (a[2] if len(a) > 2 else "0,90,180").split(",")]
per_row = int(a[3]) if len(a) > 3 else 6
low, high = (float(x) for x in (a[4] if len(a) > 4 else "0,1.78").split(","))
names = [str(n) for n in d["names"]]
bpy.ops.wm.read_factory_settings(use_empty=True)
sc = bpy.context.scene
W, H = (1.0 if high - low > 1.2 else 0.62), (high - low) + 0.05
cells = [(i, y) for i in range(len(names)) for y in yaws]
cols = per_row * len(yaws)
rows = math.ceil(len(cells) / cols)


def mesh(name, v, f, colour, tint=None):
    if high - low <= 1.2:
        c = v[f].mean(1)
        f = f[(c[:, 1] > low) & (c[:, 1] < high) & (np.abs(c[:, 0]) < 0.29)]
    m = bpy.data.meshes.new(name)
    m.from_pydata(np.stack([v[:, 0], -v[:, 2], v[:, 1]], 1).tolist(), [], f.tolist())
    m.polygons.foreach_set("use_smooth", np.ones(len(f), bool))
    if "C" in d:
        t = np.ones((len(v), 4), np.float32)
        t[:, :3] = colour[:3] if tint is None else tint
        m.color_attributes.new("c", "FLOAT_COLOR", "POINT").data.foreach_set("color", t.ravel())
    o = bpy.data.objects.new(name, m)
    o.color = colour
    return o


for i, n in enumerate(names):
    parts = [mesh(n, d["V"][i], d["F"], (0.72, 0.56, 0.47, 1), d["C"][i] if "C" in d else None), mesh(n + "u", d["U"][i], d["UF"], (0.10, 0.12, 0.16, 1))]
    for k, y in enumerate(yaws):
        c = i * len(yaws) + k
        at = mathutils.Vector(((c % cols) * W, 0, -(c // cols) * H))
        for p in parts:
            o = bpy.data.objects.new(p.name, p.data)
            o.color = p.color
            # Yaw 0 is the front and 180 is the back, as in Studio.
            o.rotation_euler = (0, 0, math.radians(-y))
            o.location = at
            sc.collection.objects.link(o)
    t = bpy.data.curves.new("t", "FONT")
    t.body, t.size = n, 0.05
    o = bpy.data.objects.new("t", t)
    o.location = (((i * len(yaws)) % cols) * W - 0.45 * W, -2, -((i * len(yaws)) // cols) * H + low - 0.035)
    o.rotation_euler = (math.pi / 2, 0, 0)
    o.color = (1, 1, 1, 1)
    sc.collection.objects.link(o)
cam = bpy.data.cameras.new("c")
cam.type = "ORTHO"
co = bpy.data.objects.new("c", cam)
sc.collection.objects.link(co)
sc.camera = co
w, h = cols * W, rows * H
co.location = ((cols - 1) * W / 2, -20, high + 0.03 - h / 2)
co.rotation_euler = (math.pi / 2, 0, 0)
cam.clip_end = 60
px = min(2000 / w, 2000 / h)
sc.render.resolution_x, sc.render.resolution_y = int(w * px), int(h * px)
cam.ortho_scale = max(w, h)
sc.render.engine = "BLENDER_WORKBENCH"
s = sc.display.shading
s.light, s.color_type, s.show_cavity, s.cavity_type = "STUDIO", "VERTEX" if "C" in d else "OBJECT", True, "BOTH"
s.show_shadows = False
sc.display.render_aa = "8"
sc.world = bpy.data.worlds.new("w")
sc.world.color = (0.05, 0.055, 0.065)
sc.render.filepath = out
bpy.ops.render.render(write_still=True)
