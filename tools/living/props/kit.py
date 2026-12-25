"""Shapes that the props are built from. Runs in Blender only.

A `Shape` is points and faces with texture coordinates in metres. A `Thing` is
a list of shapes with their surfaces (`surfaces.py`). Every length is in
metres, every angle in degrees, and Z is up."""
import functools
import math
import random

import bmesh
import bpy
import numpy as np
from mathutils import Matrix, Vector, noise

TURN = math.pi / 180
# The longest piece of a tube or a strip that stays in one piece on a sheet.
LONGEST = 0.7
# Texture coordinates of pieces that must not join lie this far apart.
APART = 50.0
# Blender moves its noise by a random step in each run, unless it has a seed.
noise.seed_set(1)


def turning(x=0, y=0, z=0):
    return np.array(Matrix.Rotation(z * TURN, 3, "Z") @ Matrix.Rotation(y * TURN, 3, "Y") @ Matrix.Rotation(x * TURN, 3, "X"))


class Shape:
    def __init__(self, points, faces, uv=None):
        self.points = np.array(points, dtype=float).reshape(-1, 3)
        self.faces = [tuple(face) for face in faces]
        self.uv = uv if uv is not None else self.boxed()
        self.pictures = {}
        self.turned_over = False

    def like(self, points):
        other = Shape.__new__(Shape)
        other.__dict__.update(self.__dict__, points=points, pictures=dict(self.pictures))
        return other

    def at(self, x=0, y=0, z=0):
        return self.like(self.points + [x, y, z])

    def rot(self, x=0, y=0, z=0):
        return self.like(np.einsum('ij,nj->ni', turning(x, y, z), self.points))

    def size(self, x=1, y=None, z=None):
        return self.like(self.points * [x, x if y is None else y, x if z is None else z])

    def back(self):
        """The same faces seen from their other side. They take the same place
        on the sheet."""
        other = self.like(self.points)
        other.faces = [face[::-1] for face in self.faces]
        other.uv = [corners[::-1] for corners in self.uv]
        other.pictures = {k: v[::-1] for k, v in self.pictures.items()}
        other.turned_over = not self.turned_over
        return other

    def normals(self):
        out = np.zeros((len(self.faces), 3))
        for n, face in enumerate(self.faces):
            p = self.points[list(face)]
            q = np.roll(p, -1, 0)
            out[n] = np.cross(p, q).sum(0)
        return out / np.maximum(np.linalg.norm(out, axis=1, keepdims=True), 1e-12)

    def boxed(self):
        """Texture coordinates from the three axes: each face takes the axis
        that it looks along most."""
        uv = []
        for face, normal in zip(self.faces, self.normals()):
            axis = int(np.argmax(np.abs(normal) + [2e-4, 1e-4, 0]))
            side = 1 if normal[axis] >= 0 else -1
            u, v = {0: (1, 2), 1: (0, 2), 2: (0, 1)}[axis]
            sign = {0: side, 1: -side, 2: side}[axis]
            p = self.points[list(face)]
            uv.append([(sign * q[u] + APART * (2 * axis + (side > 0)), q[v]) for q in p])
        return uv

    def picture(self, name, look=(0, -1, 0), up=(0, 0, 1), box=None, near=0.9):
        """Puts the picture `name` on the faces that look along `look`. It
        fills the rectangle `box` (left, bottom, right, top along the picture's
        own axes), or all of those faces."""
        look, up = np.array(look, float), np.array(up, float)
        right = np.cross(up, look)
        chosen = [n for n, normal in enumerate(self.normals()) if normal @ look > near]
        if not chosen:
            raise ValueError(f"no face for the picture {name}")
        places = {n: np.stack([self.points[list(self.faces[n])] @ right, self.points[list(self.faces[n])] @ up], 1) for n in chosen}
        every = np.concatenate(list(places.values()))
        low, high = (every.min(0), every.max(0)) if box is None else (np.array(box[:2]), np.array(box[2:]))
        for n, place in places.items():
            self.pictures[n] = [(name, *((corner - low) / (high - low))) for corner in place]
        return self

    def wrapped(self, name, bottom, top, turns=1.0, start=0.0):
        """Puts the picture `name` around the Z axis between two heights."""
        for n, (face, normal) in enumerate(zip(self.faces, self.normals())):
            p = self.points[list(face)]
            if abs(normal[2]) > 0.5:
                continue
            around = np.arctan2(p[:, 1], p[:, 0])
            around = np.where(around < around[0] - math.pi, around + 2 * math.pi, around)
            around = np.where(around > around[0] + math.pi, around - 2 * math.pi, around)
            share = (around / (2 * math.pi) + 0.5 - start) * turns
            share -= math.floor(share.mean())
            self.pictures[n] = [(name, s, (z - bottom) / (top - bottom)) for s, z in zip(share, p[:, 2])]
        return self

    def dented(self, depth, size, seed=0, keep=None):
        """Moves the points by noise. `keep(points)` says how much of it each
        point takes, from 0 to 1."""
        moved = np.array([noise.noise_vector(Vector(p / size) + Vector((seed * 7.3, seed * 3.1, seed))) for p in self.points])
        share = np.ones(len(self.points)) if keep is None else keep(self.points)
        return self.like(self.points + moved * depth * share[:, None])


def joined(*shapes):
    points, faces, uv, pictures, at, face_at = [], [], [], {}, 0, 0
    for n, shape in enumerate(shapes):
        points.append(shape.points)
        faces += [tuple(i + at for i in face) for face in shape.faces]
        uv += [[(u + n * 20 * APART, v) for u, v in corners] for corners in shape.uv]
        pictures |= {k + face_at: v for k, v in shape.pictures.items()}
        at += len(shape.points)
        face_at += len(shape.faces)
    out = Shape(np.concatenate(points), faces, uv)
    out.pictures = pictures
    return out


def of_mesh(bm, uv=None):
    bm.verts.ensure_lookup_table()
    bm.verts.index_update()
    shape = Shape([v.co[:] for v in bm.verts], [[v.index for v in f.verts] for f in bm.faces], uv)
    bm.free()
    return shape


def bevelled(bm, width, steps=1, angle=30):
    if width > 0:
        bm.normal_update()
        sharp = [e for e in bm.edges if len(e.link_faces) == 2 and e.calc_face_angle(0) > angle * TURN]
        bmesh.ops.bevel(bm, geom=sharp, offset=width, offset_type="OFFSET", segments=steps, profile=0.6, affect="EDGES", clamp_overlap=True)
    return bm


# ---- Shapes


def box(x, y, z, bevel=0.004, steps=1, cuts=0, taper=1.0, inset=None):
    """A box about the origin. `cuts` divides its long sides, so that it can
    be dented. `inset` is (sides, border, depth): panels sunk into the sides
    named by their letters, such as "xy" for all four walls."""
    bm = bmesh.new()
    bmesh.ops.create_cube(bm, size=1)
    for v in bm.verts:
        wide = taper if v.co.z > 0 else 1
        v.co = (v.co.x * x * wide, v.co.y * y * wide, v.co.z * z)
    if inset:
        sides, border, depth = inset
        bm.normal_update()
        named = {"x": (0, 0), "y": (1, 0), "z": (2, 1), "f": (1, -1), "b": (1, 1), "l": (0, -1), "r": (0, 1), "t": (2, 1)}
        for letter in sides:
            axis, side = named[letter]
            for f in [f for f in bm.faces if abs(f.normal[axis]) > 0.9 and (side == 0 or f.normal[axis] * side > 0) and f.calc_area() > 0.3 * max(1e-9, max(g.calc_area() for g in bm.faces if abs(g.normal[axis]) > 0.9))]:
                bmesh.ops.inset_region(bm, faces=[f], thickness=border, depth=0)
                bmesh.ops.inset_region(bm, faces=[f], thickness=depth * 0.6, depth=-depth)
    bevelled(bm, bevel, steps)
    if cuts:
        for axis, length in enumerate((x, y, z)):
            step = cuts
            for k in range(1, int(length / step)):
                where = [0.0, 0.0, 0.0]
                where[axis] = -length / 2 + k * length / int(length / step)
                normal = [0.0, 0.0, 0.0]
                normal[axis] = 1.0
                bmesh.ops.bisect_plane(bm, geom=bm.verts[:] + bm.edges[:] + bm.faces[:], plane_co=where, plane_no=normal)
    return of_mesh(bm)


def prism(outline, depth, bevel=0.003, steps=1, holes=()):
    """An outline of (x, z) points, `depth` thick along Y."""
    bm = bmesh.new()
    if holes:
        curve = bpy.data.curves.new("outline", "CURVE")
        curve.dimensions, curve.fill_mode, curve.extrude = "2D", "BOTH", depth / 2
        for ring in (outline, *holes):
            line = curve.splines.new("POLY")
            line.points.add(len(ring) - 1)
            for point, (px, pz) in zip(line.points, ring):
                point.co = (px, pz, 0, 1)
            line.use_cyclic_u = True
        o = bpy.data.objects.new("outline", curve)
        mesh = o.to_mesh()
        bm.from_mesh(mesh)
        o.to_mesh_clear()
        bpy.data.objects.remove(o)
        bpy.data.curves.remove(curve)
        bmesh.ops.remove_doubles(bm, verts=bm.verts, dist=1e-5)
        bmesh.ops.dissolve_limit(bm, angle_limit=0.01, verts=bm.verts, edges=bm.edges)
        for v in bm.verts:
            v.co = (v.co.x, -v.co.z, v.co.y)
    else:
        # Blender's own extrusion orders its points differently in each run.
        front, behind = ([bm.verts.new((px, y, pz)) for px, pz in outline] for y in (-depth / 2, depth / 2))
        for corners in (front, behind[::-1], *zip(front, behind, [*behind[1:], behind[0]], [*front[1:], front[0]])):
            bm.faces.new(corners)
    bmesh.ops.recalc_face_normals(bm, faces=bm.faces)
    bevelled(bm, bevel, steps)
    return of_mesh(bm)


def lathe(profile, sides=24, round_from=0.0):
    """Turns (radius, height) points around Z, from the bottom of the outside
    to the top. A radius of 0 closes it."""
    points, faces, uv, rows = [], [], [], []
    for r, z in profile:
        rows.append(len(points))
        ring = 1 if r < 1e-6 else sides
        points += [(r * math.cos((k + round_from) * 2 * math.pi / sides), r * math.sin((k + round_from) * 2 * math.pi / sides), z) for k in range(ring)]
    # Walls are rolled off, and flat rings are seen from above. Each run of
    # one kind is a piece of the sheet.
    runs, along = [], 0.0
    for (r0, z0), (r1, z1) in zip(profile, profile[1:]):
        flat = abs(z1 - z0) < 0.8 * abs(r1 - r0)
        if not runs or runs[-1][0] != flat or (flat and (z1 - z0) * (r1 - r0) * runs[-1][2] < 0):
            runs.append([flat, [], (z1 - z0) * (r1 - r0)])
        runs[-1][1].append((max(r0, r1), math.hypot(r1 - r0, z1 - z0)))
    sizes = {id(run): max(r for r, _ in run[1]) for run in runs}
    segment = iter([(n, run) for n, run in enumerate(runs) for _ in run[1]])
    for (r0, z0), (r1, z1), a, b in zip(profile, profile[1:], rows, rows[1:]):
        n, run = next(segment)
        length = math.hypot(r1 - r0, z1 - z0)
        for k in range(sides):
            corner = []
            for r, base, step, height in ((r0, a, k, along), (r0, a, k + 1, along), (r1, b, k + 1, along + length), (r1, b, k, along + length)):
                angle = (step + round_from) * 2 * math.pi / sides
                index = base if r < 1e-6 else base + step % sides
                way = 1 if r1 < r0 or run[2] < 0 else -1
                flat_uv = (APART * (n + 1) + r * math.cos(angle) * way, r * math.sin(angle))
                corner.append((index, flat_uv if run[0] else (APART * (n + 1) + step * 2 * math.pi * sizes[id(run)] / sides, height)))
            kept = [c for i, c in enumerate(corner) if c[0] != corner[i - 1][0]]
            if len(kept) > 2:
                faces.append([i for i, _ in kept])
                uv.append([t for _, t in kept])
        along += length
    return Shape(points, faces, uv)


def cylinder(r, z, sides=16, bevel=0.003, top=None):
    """A solid cylinder about the origin, or a cone with the top's radius."""
    top = r if top is None else top
    b = min(bevel, r / 2, z / 3)
    return lathe([(0, -z / 2), (r - b, -z / 2), (r, -z / 2 + b), (top, z / 2 - b), (max(top - b, 0), z / 2), (0, z / 2)], sides)


def pipe(r, z, wall=0.003, sides=16):
    """An open pipe about the origin."""
    return lathe([(r - wall, z / 2), (r - wall, -z / 2), (r, -z / 2), (r, z / 2), (r - wall, z / 2)], sides)


def smooth_path(points, steps=6):
    """A soft curve through the points (Catmull-Rom)."""
    p = [np.array(q, float) for q in points]
    p = [2 * p[0] - p[1], *p, 2 * p[-1] - p[-2]]
    out = []
    for a, b, c, d in zip(p, p[1:], p[2:], p[3:]):
        for t in np.arange(steps) / steps:
            out.append(0.5 * (2 * b + (c - a) * t + (2 * a - 5 * b + 4 * c - d) * t ** 2 + (3 * b - a - 3 * c + d) * t ** 3))
    return [*out, p[-2]]


def hanging(a, b, sag, steps=10):
    """The points of a rope from a to b that hangs `sag` lower in its middle."""
    a, b = np.array(a, float), np.array(b, float)
    return [a + (b - a) * t - [0, 0, 4 * sag * t * (1 - t)] for t in np.linspace(0, 1, steps + 1)]


def tube(path, r, sides=8, ends=True, flat=1.0):
    """A round bar along a path. `r` is one radius or one for each point, and
    `flat` squeezes it from above."""
    p = np.array(path, float)
    radii = np.broadcast_to(np.asarray(r, float), len(p))
    way = np.gradient(p, axis=0)
    way /= np.maximum(np.linalg.norm(way, axis=1, keepdims=True), 1e-9)
    side = np.cross(way[0], (0, 0, 1) if abs(way[0][2]) < 0.9 else (0, 1, 0))
    points, faces, uv = [], [], []
    along = np.concatenate([[0], np.cumsum(np.linalg.norm(np.diff(p, axis=0), axis=1))])
    round_m = 2 * math.pi * float(radii.max())
    for n in range(len(p)):
        side = side - way[n] * (side @ way[n])
        side /= np.linalg.norm(side)
        over = np.cross(side, way[n])
        for k in range(sides):
            angle = 2 * math.pi * (k + 0.5) / sides
            points.append(p[n] + radii[n] * (side * math.cos(angle) + over * math.sin(angle) * flat))
    piece, start = 0, 0.0
    for n in range(len(p) - 1):
        if along[n + 1] - start > LONGEST and n:
            piece, start = piece + 1, along[n]
        for k in range(sides):
            faces.append((n * sides + k, n * sides + (k + 1) % sides, (n + 1) * sides + (k + 1) % sides, (n + 1) * sides + k))
            u = [APART * piece + round_m * j / sides for j in (k, k + 1)]
            uv.append([(u[0], along[n]), (u[1], along[n]), (u[1], along[n + 1]), (u[0], along[n + 1])])
    if ends:
        for base, turned in ((0, True), ((len(p) - 1) * sides, False)):
            face = [base + k for k in range(sides)]
            flat_uv = [(radii[0] * math.cos(2 * math.pi * k / sides) - APART * (1 + turned), radii[0] * math.sin(2 * math.pi * k / sides)) for k in range(sides)]
            faces.append(face[::-1] if turned else face)
            uv.append(flat_uv[::-1] if turned else flat_uv)
    shape = Shape(points, faces, uv)
    # A path that turns the ring inside out would show its inside.
    middle = shape.points[list(faces[0])].mean(0)
    if shape.normals()[0] @ (middle - (p[0] + p[1]) / 2) < 0:
        shape.faces = [f[::-1] for f in shape.faces]
        shape.uv = [c[::-1] for c in shape.uv]
    return shape


def cushion(x, y, z, sides=16, rows=7, square=0.45):
    """A stuffed bag or pillow about the origin. `square` 1 is an egg, and
    near 0 it is a box."""
    def bent(value):
        return np.sign(value) * np.abs(value) ** square

    wide = max(x, y) / 2
    turns = np.linspace(-math.pi / 2, math.pi / 2, rows)
    egg = lathe([(0 if n in (0, rows - 1) else wide * float(bent(math.cos(t))), z / 2 * float(bent(math.sin(t)))) for n, t in enumerate(turns)], sides)
    far = np.maximum(np.hypot(egg.points[:, 0], egg.points[:, 1]), 1e-9)
    return egg.like(np.stack([bent(egg.points[:, 0] / far) * far * x / 2 / wide, bent(egg.points[:, 1] / far) * far * y / 2 / wide, egg.points[:, 2]], 1))


def loft(sections, ends=True):
    """A skin over rings of points. Every ring has the same number of points,
    in the same order, and the rings follow each other along the shape."""
    rings = np.array(sections, float)
    rows, count = rings.shape[:2]
    points = rings.reshape(-1, 3)
    around = np.concatenate([[0], np.cumsum(np.linalg.norm(np.diff(rings, axis=1, append=rings[:, :1]), axis=2).mean(0))])
    along = np.concatenate([[0], np.cumsum(np.linalg.norm(np.diff(rings.mean(1), axis=0), axis=1))])
    faces = [(n * count + k, n * count + (k + 1) % count, (n + 1) * count + (k + 1) % count, (n + 1) * count + k) for n in range(rows - 1) for k in range(count)]
    piece, start, apart = 0, 0.0, []
    for n in range(rows - 1):
        if along[n + 1] - start > LONGEST and along[n] > start:
            piece, start = piece + 1, along[n]
        apart.append(APART * piece)
    uv = [[(apart[n] + around[k + i], along[n + j]) for i, j in ((0, 0), (1, 0), (1, 1), (0, 1))] for n in range(rows - 1) for k in range(count)]
    skin = Shape(points, faces, uv)
    middle = points.mean(0)
    outward = np.sum([(skin.points[list(f)].mean(0) - middle) @ n for f, n in zip(faces, skin.normals())])
    if outward < 0:
        skin.faces, skin.uv = [f[::-1] for f in skin.faces], [c[::-1] for c in skin.uv]
    if not ends:
        return skin
    caps = []
    for ring_, inside in ((rings[0], rings[1]), (rings[-1], rings[-2])):
        cap = Shape(ring_, [tuple(range(count))])
        if cap.normals()[0] @ (ring_.mean(0) - inside.mean(0)) < 0:
            cap = Shape(ring_, [tuple(range(count))[::-1]])
        caps.append(cap)
    return joined(skin, *caps)


def rounded(wide, high, corner, steps=2):
    """The outline of a rectangle with round corners, as (across, up) points."""
    out = []
    for n, (cx, cz) in enumerate(((1, 1), (-1, 1), (-1, -1), (1, -1))):
        for k in range(steps + 1):
            a = (n + k / steps) * math.pi / 2
            out.append((cx * (wide / 2 - corner) + corner * math.cos(a), cz * (high / 2 - corner) + corner * math.sin(a)))
    return out


def ring(radius, r, sides=24, around=8):
    """A round bar bent into a ring about Z."""
    path = [(radius * math.cos(a), radius * math.sin(a), 0) for a in np.linspace(0, 2 * math.pi, sides + 1)]
    return tube(path, r, around, ends=False)


def bar(a, b, wide, thick=None, bevel=0.003, up=(0, 0, 1)):
    """A square bar from a to b."""
    a, b = Vector(a), Vector(b)
    way = b - a
    shape = box(wide, thick or wide, way.length, bevel)
    turn = way.to_track_quat("Z", "Y").to_matrix()
    if thick:
        z = way.normalized()
        x = Vector(up).cross(z).normalized()
        turn = Matrix((x, z.cross(x), z)).transposed()
    return shape.like(shape.points @ np.array(turn).T + np.array((a + b) / 2))


def between(shape, a, b):
    """Turns a shape that stands along Z so that it lies from a to b."""
    a, b = Vector(a), Vector(b)
    turn = (b - a).to_track_quat("Z", "Y").to_matrix()
    return shape.like(shape.points @ np.array(turn).T + np.array((a + b) / 2))


def cloth(points, thick=0.004):
    """Both sides of a cloth from a grid of points (rows, columns, 3), with
    its texture coordinates as it lies flat."""
    grid = np.asarray(points, float)
    rows, columns = grid.shape[:2]
    across = np.concatenate([[0], np.cumsum(np.linalg.norm(np.diff(grid, axis=1), axis=2).mean(0))])
    down = np.concatenate([[0], np.cumsum(np.linalg.norm(np.diff(grid, axis=0), axis=2).mean(1))])
    faces = []
    for j in range(rows - 1):
        for i in range(columns - 1):
            a, b, c, d = j * columns + i, j * columns + i + 1, (j + 1) * columns + i + 1, (j + 1) * columns + i
            # Both sides, and a patch that lies on them, bend along the same
            # line, so they never cut through each other.
            falling = np.linalg.norm(grid[j, i] - grid[j + 1, i + 1]) < np.linalg.norm(grid[j, i + 1] - grid[j + 1, i]) + 1e-5
            faces += [(a, b, c), (a, c, d)] if falling else [(a, b, d), (b, c, d)]
    uv = [[(across[k % columns], down[k // columns]) for k in face] for face in faces]
    middle = Shape(grid.reshape(-1, 3), faces, uv)
    normal = np.zeros_like(middle.points)
    for face, n in zip(middle.faces, middle.normals()):
        normal[list(face)] += n
    normal /= np.maximum(np.linalg.norm(normal, axis=1, keepdims=True), 1e-9)
    # The two sides meet at the edge.
    rim = np.zeros((rows, columns), bool)
    rim[[0, -1]] = rim[:, [0, -1]] = True
    off = np.where(rim.reshape(-1, 1), 0.0, thick / 2) * normal
    return middle.like(middle.points + off), middle.like(middle.points - off).back()


def pictured(front, name, *box):
    """Lays the picture `name` on a cloth. `box` is the picture's rectangle on
    the flat cloth in metres, or all of the cloth."""
    flat = np.array([c for corners in front.uv for c in corners])
    low, high = (np.array(box[:2]), np.array(box[2:])) if box else (flat.min(0), flat.max(0))
    front.pictures = {n: [(name, *((np.array(c) - low) / (high - low))) for c in corners] for n, corners in enumerate(front.uv)}
    return front


def grid(rows, columns, place):
    """The points `place(u, v)` for u and v from 0 to 1."""
    return np.array([[place(u, v) for u in np.linspace(0, 1, columns)] for v in np.linspace(0, 1, rows)], float)


def draped(points, held, solids=(), frames=40, stiff=8.0, shrink=0.0, weight=0.3, blow=None):
    """Lets a grid of points fall as cloth with Blender's own cloth physics.
    `held(row, column)` names the points that stay. `solids` are shapes that
    the cloth lies on."""
    grid_points = np.asarray(points, float)
    rows, columns = grid_points.shape[:2]
    scene = bpy.context.scene
    mesh = bpy.data.meshes.new("cloth")
    mesh.from_pydata([tuple(p) for p in grid_points.reshape(-1, 3)], [], [(j * columns + i, j * columns + i + 1, (j + 1) * columns + i + 1, (j + 1) * columns + i) for j in range(rows - 1) for i in range(columns - 1)])
    o = bpy.data.objects.new("cloth", mesh)
    scene.collection.objects.link(o)
    pins = o.vertex_groups.new(name="pins")
    pins.add([j * columns + i for j in range(rows) for i in range(columns) if held(j, i)], 1.0, "REPLACE")
    made = [o]
    for solid in solids:
        s = bpy.data.objects.new("solid", bpy.data.meshes.new("solid"))
        s.data.from_pydata([tuple(p) for p in solid.points], [], solid.faces)
        scene.collection.objects.link(s)
        s.modifiers.new("hit", "COLLISION")
        s.collision.thickness_outer, s.collision.cloth_friction = 0.012, 20
        made.append(s)
    m = o.modifiers.new("fall", "CLOTH")
    m.settings.quality = 10
    m.settings.mass = weight
    m.settings.tension_stiffness = m.settings.compression_stiffness = m.settings.shear_stiffness = stiff
    m.settings.bending_stiffness = 0.4
    m.settings.shrink_min = shrink
    m.settings.vertex_group_mass = "pins"
    m.collision_settings.distance_min = 0.008
    m.collision_settings.use_self_collision = False
    m.point_cache.frame_start, m.point_cache.frame_end = 1, frames
    if blow:
        force = bpy.data.objects.new("wind", None)
        scene.collection.objects.link(force)
        force.field.type, force.field.strength, force.field.flow = "WIND", blow[3], 0
        force.rotation_euler = Vector(blow[:3]).to_track_quat("Z", "Y").to_euler()
        made.append(force)
    scene.frame_start, scene.frame_end = 1, frames
    for frame in range(1, frames + 1):
        scene.frame_set(frame)
    seen = o.evaluated_get(bpy.context.evaluated_depsgraph_get()).to_mesh()
    out = np.array([v.co[:] for v in seen.vertices]).reshape(rows, columns, 3)
    for one in made:
        bpy.data.objects.remove(one)
    scene.frame_set(1)
    return out


# ---- Things


class Part:
    """One shape with its surface. Parts with one `key` share their place on
    the sheet, and so their paint."""

    def __init__(self, shape, surface, key=None, **look):
        self.shape, self.surface, self.key, self.look = shape, surface, key, look

    def moved(self, change):
        return Part(change(self.shape), self.surface, self.key, **self.look)


class Thing(list):
    def add(self, surface, *shapes, key=None, **look):
        self.extend(Part(shape, surface, key, **look) for shape in shapes)
        return self

    def cloth(self, points, thick=0.004, **look):
        """Both sides of a cloth (`cloth`). They share their paint."""
        self.sheets = getattr(self, "sheets", 0) + 1
        front, behind = cloth(points, thick)
        picture = look.pop("picture", None)
        if picture:
            front = pictured(front, *picture)
            behind = front.like(behind.points).back()
        return self.add("cloth", front, behind, key=f"cloth{look.pop('name', '')}{self.sheets}", **look)

    def put(self, *things):
        for thing in things:
            self.extend(thing)
        return self

    def each(self, change):
        return Thing(part.moved(change) for part in self)

    def at(self, x=0, y=0, z=0):
        return self.each(lambda s: s.at(x, y, z))

    def rot(self, x=0, y=0, z=0):
        return self.each(lambda s: s.rot(x, y, z))

    def size(self, *by):
        return self.each(lambda s: s.size(*by))

    def lie(self, a, b):
        return self.each(lambda s: between(s, a, b))


def shared(build):
    """A thing that stands in many places and is painted once: its builder runs
    once for each set of arguments."""

    @functools.lru_cache(maxsize=None)
    def once(*args, **kwargs):
        name = f"{build.__name__}{args}{sorted(kwargs.items())}"
        return Thing(Part(p.shape, p.surface, p.key if p.key and p.key[0] == "@" else f"@{name}/{p.key or n}", **p.look) for n, p in enumerate(build(*args, **kwargs)))

    return functools.wraps(build)(lambda *args, **kwargs: Thing(once(*args, **kwargs)))


def dice(seed):
    return random.Random(seed)
