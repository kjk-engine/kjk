"""Close pictures of an outfit: python closeup.py h_m out.png pose x y z width [level]   (pose -1 is the base pose)"""
import sys

import numpy as np

import bound
from render import renderer, sheet

name, out, pose = sys.argv[1], sys.argv[2], int(sys.argv[3])
a, wide = np.array([float(x) for x in sys.argv[4:7]]), float(sys.argv[7])
b = bound.Bound(name, int(sys.argv[8]) if len(sys.argv) > 8 else None)
x, y = b.shape([])
k = np.linalg.norm(x - a, axis=1).argmin()
if pose >= 0:
    x, y = b.pose(x, y, b.mo.bones(pose))
    a = x[k]
r = renderer()
sheet([[r.look(b.meshes(x, y, posed=pose >= 0), yaw, p, a, wide, (800, 800)) for yaw, p in row] for row in (((180, 0), (150, -30), (60, -40)), ((0, 0), (45, 20), (90, 10)))], out)
