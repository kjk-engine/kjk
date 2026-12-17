"""The eyes of step H3: the openings in the sculpt, the eyeballs and the eyelids.

Every function works in world coordinates, with the head hung on the body's
headhook at rest. Her left eye lies at -X and her right eye at +X. The model
faces +Y, and +Z is up.

The original head has no real eye openings. Its face mesh dives into a deep
socket, a round eyeball pokes out of the socket, and a curved eyelid shell
on the node `eyeLlid` or `eyeRlid` turns down over the eyeball when the clips
turn that node about its X axis. The new head keeps the nodes and the clips,
and gets real openings shaped like the sculpt's.

The opening is measured from the eye's node. Rays go out from the node over a
grid of directions, 0.5 degrees apart. The angle across (`az`) is negative
towards her temple on both sides, and the angle up (`el`) is positive
upwards. Each ray's first hit on the sculpt is kept. Because the sculpt's eye
surface lies deeper than the lids around it, the rays through the opening
hit a smooth surface, and the rays that pass the lid margins jump outward.
"""

from __future__ import annotations

import math
from collections import deque

import bmesh
import bpy
import numpy as np
from mathutils import Matrix, Vector, interpolate
from mathutils.bvhtree import BVHTree

import head_labels

STEP = 0.5
AZ = (-110.0, 65.0)
EL = (-40.0, 40.0)
REACH = 0.05
SEED_STEP = 0.00012
SEED_SPREAD = 15.0
FIT = 0.00025
FIT_ROUNDS = 4
CORNER_FIT = 0.0012
CORNER_STEP = 0.0001
CORNER_LIGHT = 0.18
RIM_POINTS = 72
IRIS_DARK = 0.30
IRIS_BLUE = 0.03
CORNEA_RISE = 0.0003
EYE_SEGMENTS = 48
CORNEA_RINGS = 6
SCLERA_RINGS = 14
SCLERA_BACK = math.radians(160.0)


def directions(az: np.ndarray, el: np.ndarray, sign: float) -> np.ndarray:
    a, e = np.radians(az), np.radians(el)
    return np.stack([sign * np.sin(a) * np.cos(e), np.cos(a) * np.cos(e), np.sin(e)], -1)


def angles(points: np.ndarray, centre: np.ndarray, sign: float) -> tuple[np.ndarray, np.ndarray, np.ndarray]:
    """The (az, el) of each point seen from `centre`, in degrees, and its distance."""
    q = points - centre
    dist = np.linalg.norm(q, axis=-1)
    el = np.degrees(np.arcsin(np.clip(q[..., 2] / np.maximum(dist, 1e-12), -1, 1)))
    az = np.degrees(np.arctan2(sign * q[..., 0], q[..., 1]))
    return az, el, dist


class Surface:
    """The sculpt's skin as one ray tree, with its colours."""

    def __init__(self, objects: list[bpy.types.Object]):
        bm = bmesh.new()
        self.parts = []
        offset = 0
        for obj in objects:
            part = bmesh.new()
            part.from_mesh(obj.data)
            part.transform(obj.matrix_world)
            mesh = bpy.data.meshes.new("surface-tmp")
            part.to_mesh(mesh)
            part.free()
            bm.from_mesh(mesh)
            bpy.data.meshes.remove(mesh)
            world = np.array(obj.matrix_world)
            co = np.empty(len(obj.data.vertices) * 3)
            obj.data.vertices.foreach_get("co", co)
            co = co.reshape(-1, 3) @ world[:3, :3].T + world[:3, 3]
            uv = np.empty(len(obj.data.loops) * 2)
            obj.data.uv_layers.active.data.foreach_get("uv", uv)
            pixels = head_labels.image_pixels(head_labels.base_colour_image(obj))
            self.parts.append({"obj": obj, "first": offset, "co": co, "uv": uv.reshape(-1, 2), "pixels": pixels})
            offset += len(obj.data.polygons)
        self.firsts = np.array([p["first"] for p in self.parts])
        self.tree = BVHTree.FromBMesh(bm)
        bm.free()

    def colour(self, index: int, point: Vector) -> np.ndarray:
        """The base colour (sRGB, 0 to 1) at a hit point."""
        part = self.parts[int(np.searchsorted(self.firsts, index, side="right") - 1)]
        poly = part["obj"].data.polygons[index - part["first"]]
        corners = [Vector(part["co"][v]) for v in poly.vertices]
        share = interpolate.poly_3d_calc(corners, point)
        uv = sum(part["uv"][poly.loop_start + k] * s for k, s in enumerate(share))
        pixels = part["pixels"]
        h, w = pixels.shape[:2]
        x = int(np.clip(uv[0] % 1.0 * w, 0, w - 1))
        y = int(np.clip(uv[1] % 1.0 * h, 0, h - 1))
        return pixels[y, x, :3]


def ray_map(surface: Surface, centre: np.ndarray, sign: float) -> dict:
    az = np.arange(AZ[0], AZ[1] + 1e-9, STEP)
    el = np.arange(EL[0], EL[1] + 1e-9, STEP)
    grid_az, grid_el = np.meshgrid(az, el)
    dirs = directions(grid_az, grid_el, sign)
    dist = np.full(grid_az.shape, np.nan)
    colour = np.zeros(grid_az.shape + (3,))
    origin = Vector(centre)
    for i in range(len(el)):
        for j in range(len(az)):
            hit = surface.tree.ray_cast(origin, Vector(dirs[i, j]), REACH)
            if hit[0] is not None:
                dist[i, j] = hit[3]
                colour[i, j] = surface.colour(hit[2], hit[0])
    return {"az": az, "el": el, "dist": dist, "colour": colour, "dirs": dirs}


def grow(ok: np.ndarray, seed: tuple[int, int]) -> np.ndarray:
    seen = np.zeros(ok.shape, bool)
    if not ok[seed]:
        return seen
    queue = deque([seed])
    seen[seed] = True
    while queue:
        i, j = queue.popleft()
        for di, dj in ((0, 1), (1, 0), (0, -1), (-1, 0)):
            a, b = i + di, j + dj
            if 0 <= a < ok.shape[0] and 0 <= b < ok.shape[1] and not seen[a, b] and ok[a, b]:
                seen[a, b] = True
                queue.append((a, b))
    return seen


def erode(mask: np.ndarray, steps: int) -> np.ndarray:
    for _ in range(steps):
        mask = mask & np.roll(mask, 1, 0) & np.roll(mask, -1, 0) & np.roll(mask, 1, 1) & np.roll(mask, -1, 1)
    return mask


def dilate(mask: np.ndarray, steps: int) -> np.ndarray:
    for _ in range(steps):
        mask = mask | np.roll(mask, 1, 0) | np.roll(mask, -1, 0) | np.roll(mask, 1, 1) | np.roll(mask, -1, 1)
    return mask


def largest_step(dist: np.ndarray) -> np.ndarray:
    step = np.zeros_like(dist)
    for shift in ((0, 1), (1, 0), (0, -1), (-1, 0)):
        step = np.fmax(step, np.abs(np.roll(dist, shift, (0, 1)) - dist))
    step[~np.isfinite(dist)] = np.inf
    return step


def opening(rays: dict) -> dict:
    """The rays that see the sculpt's eye surface through the opening.

    1. The seed is the nearest hit within 30 degrees across and 20 degrees up
       or down of straight ahead, because the eye surface lies deepest.
    2. A first patch grows from the seed over neighbours whose distances
       differ by less than 0.12 mm, out to 15 degrees.
    3. A smooth surface (distance as a quadratic in az and el) is fitted to
       the patch. The opening is the region around the seed whose rays lie
       less than 0.25 mm beyond that surface, or in front of it. The fit and
       the region are refined 4 times.
    4. The fitted surface bends away from the real one near the outer
       corner. The region then also grows into rays up to 1.2 mm beyond the
       fit, as long as each ray differs from its neighbours by less than
       0.1 mm and its colour is not dark (lash lines and liner are dark).
    5. Spikes 2 rays wide are removed, and holes are filled.
    """
    az, el, dist, colour = rays["az"], rays["el"], rays["dist"], rays["colour"]
    grid_az, grid_el = np.meshgrid(az, el)
    near = (np.abs(grid_az) < 30) & (np.abs(grid_el) < 20) & np.isfinite(dist)
    seed = np.unravel_index(np.argmin(np.where(near, dist, np.inf)), dist.shape)
    step = largest_step(dist)
    spread = (np.abs(grid_az - az[seed[1]]) < SEED_SPREAD) & (np.abs(grid_el - el[seed[0]]) < SEED_SPREAD)
    core = grow((step < SEED_STEP) & spread, seed)
    for _ in range(FIT_ROUNDS):
        a, e = grid_az[core], grid_el[core]
        basis = np.c_[np.ones(len(a)), a, e, a * a, a * e, e * e]
        coef = np.linalg.lstsq(basis, dist[core], rcond=None)[0]
        fitted = (coef[0] + coef[1] * grid_az + coef[2] * grid_el + coef[3] * grid_az ** 2
                  + coef[4] * grid_az * grid_el + coef[5] * grid_el ** 2)
        residual = dist - fitted
        region = grow(np.isfinite(dist) & (residual < FIT) & (residual > -0.004), seed)
        core = erode(region, 3)
    light = colour.mean(-1)
    corner = np.isfinite(dist) & (residual < CORNER_FIT) & (light > CORNER_LIGHT) & (step < CORNER_STEP)
    region = grow(region | corner, seed)
    region = grow(dilate(erode(region, 2), 2), seed)
    region = ~grow(~region, (0, 0))
    return {"mask": region, "seed": seed, "fit_rms_mm": float(np.sqrt(np.mean(residual[core] ** 2)) * 1000)}


def outline(rays: dict, mask: np.ndarray, count: int = RIM_POINTS) -> dict:
    """The opening's edge as `count` directions around its middle.

    Each direction is found by walking out from the middle of the opening,
    in steps of 0.05 degrees, until the walk leaves the opening. The radius
    of each point is then averaged with its two neighbours.
    """
    az, el, dist = rays["az"], rays["el"], rays["dist"]
    grid_az, grid_el = np.meshgrid(az, el)
    middle = np.array([grid_az[mask].mean(), grid_el[mask].mean()])
    turns = np.linspace(0, 2 * np.pi, count, endpoint=False)
    radius = np.zeros(count)
    for k, t in enumerate(turns):
        way = np.array([math.cos(t), math.sin(t)])
        r = 0.0
        while True:
            a, e = middle + way * (r + 0.05)
            j = int(round((a - az[0]) / STEP))
            i = int(round((e - el[0]) / STEP))
            if not (0 <= i < len(el) and 0 <= j < len(az)) or not mask[i, j]:
                break
            r += 0.05
        radius[k] = r
    radius = (np.roll(radius, 1) + radius + np.roll(radius, -1)) / 3
    points = middle + radius[:, None] * np.stack([np.cos(turns), np.sin(turns)], 1)
    rim_dist = np.zeros(count)
    for k, (a, e) in enumerate(points):
        j = int(np.clip(round((a - az[0]) / STEP), 0, len(az) - 1))
        i = int(np.clip(round((e - el[0]) / STEP), 0, len(el) - 1))
        # The distance of the nearest ray inside the opening.
        lo_i, hi_i, lo_j, hi_j = max(0, i - 4), i + 5, max(0, j - 4), j + 5
        window = np.where(mask[lo_i:hi_i, lo_j:hi_j], dist[lo_i:hi_i, lo_j:hi_j], np.nan)
        rim_dist[k] = np.nanmedian(window)
    return {"middle": middle, "turns": turns, "radius": radius, "az": points[:, 0], "el": points[:, 1], "dist": rim_dist}


def iris(rays: dict, mask: np.ndarray, centre: np.ndarray, sign: float) -> dict:
    """The painted iris: its middle on the sculpt and its radius.

    An iris ray lies inside the opening and has a dark, grey or blue colour
    (lightness under 0.30 and blue at least red minus 0.03). The rays at the
    iris's left and right ends in each row, where the iris meets the white of
    the eye, are points on the iris's edge. A circle is fitted to those
    points, seen from the front. The upper lid covers the top of the iris,
    so its rows are not used for the fit when they touch the opening's edge.
    """
    az, el, dist, colour = rays["az"], rays["el"], rays["dist"], rays["colour"]
    light = colour @ np.array([0.2126, 0.7152, 0.0722])
    dark = mask & (light < IRIS_DARK) & (colour[..., 2] >= colour[..., 0] - IRIS_BLUE)
    inner = erode(mask, 2)
    edge_points = []
    for i in range(len(el)):
        cols = np.nonzero(dark[i])[0]
        if len(cols) < 4:
            continue
        for j, outward in ((cols.min(), -1), (cols.max(), 1)):
            beyond = j + outward * 2
            if 0 <= beyond < len(az) and inner[i, beyond] and not dark[i, beyond]:
                edge_points.append((i, j))
    pts = np.array([centre + rays["dirs"][i, j] * dist[i, j] for i, j in edge_points])
    x, z = pts[:, 0], pts[:, 2]
    basis = np.c_[2 * x, 2 * z, np.ones(len(x))]
    cx, cz, k = np.linalg.lstsq(basis, x * x + z * z, rcond=None)[0]
    radius = math.sqrt(k + cx * cx + cz * cz)
    inside = np.argwhere(mask)
    seen = np.array([centre + rays["dirs"][i, j] * dist[i, j] for i, j in inside])
    best = np.argmin((seen[:, 0] - cx) ** 2 + (seen[:, 2] - cz) ** 2)
    front = seen[best]
    return {"middle_front": front, "radius": radius, "edge_points": len(edge_points)}


class Eyeball:
    """A sclera sphere with a low cornea bump over the iris.

    The sculpt's eye surface is a sphere to within a few hundredths of a
    millimetre, so the eyeball is that sphere. The cornea is a smooth bump
    over the iris. Its height is `rise` at the middle of the iris and falls
    to nothing at the iris's edge, so the lids, which lie close to the
    eyeball, still clear it.
    """

    def __init__(self, centre: np.ndarray, sclera: float, iris: float, axis: np.ndarray, rise: float = CORNEA_RISE):
        self.centre = np.array(centre, dtype=float)
        self.sclera = float(sclera)
        self.iris = float(iris)
        self.axis = np.array(axis, dtype=float) / np.linalg.norm(axis)
        self.rise = float(rise)
        self.limbus_sin = min(self.iris / self.sclera, 0.99)
        up = np.array([0.0, 0.0, 1.0])
        self.up = up - self.axis * (up @ self.axis)
        self.up /= np.linalg.norm(self.up)
        self.side = np.cross(self.axis, self.up)

    def bump(self, cos_polar: np.ndarray) -> np.ndarray:
        sin_polar = np.sqrt(np.clip(1.0 - cos_polar ** 2, 0.0, 1.0))
        share = np.clip(1.0 - (sin_polar / self.limbus_sin) ** 2, 0.0, 1.0)
        return np.where(cos_polar > 0, self.rise * share ** 2, 0.0)

    def radius_towards(self, way: np.ndarray) -> np.ndarray:
        """How far the eyeball's surface lies from its centre along each unit direction."""
        return self.sclera + self.bump(np.clip(way @ self.axis, -1.0, 1.0))

    def clearance(self, points: np.ndarray) -> np.ndarray:
        """How far each point lies outside the eyeball, along the line from its centre."""
        q = points - self.centre
        dist = np.linalg.norm(q, axis=-1)
        return dist - self.radius_towards(q / dist[..., None])

    def hit(self, start: np.ndarray, way: np.ndarray, miss: float | None = None) -> np.ndarray:
        """How far along each unit direction `way` from `start` the ray leaves the eyeball.

        A ray that passes the eyeball gives `miss` if it is set, and otherwise
        the distance to the ray's point nearest the centre.
        """
        way = np.atleast_2d(way)
        start = np.broadcast_to(np.asarray(start, dtype=float), way.shape)
        q = self.centre - start
        b = np.einsum("ij,ij->i", way, q)
        qq = np.einsum("ij,ij->i", q, q)
        radius = np.full(len(way), self.sclera)
        missed = b * b - qq + radius ** 2 < 0
        for _ in range(3):
            s = b + np.sqrt(np.maximum(b * b - qq + radius ** 2, 0.0))
            point = start + way * s[:, None]
            radius = self.radius_towards((point - self.centre) / np.linalg.norm(point - self.centre, axis=1)[:, None])
        if miss is not None:
            s = np.where(missed, miss, s)
        return s

    def turned(self, pivot: np.ndarray, axis: np.ndarray, angle: float) -> "Eyeball":
        """The eyeball turned by `angle` radians about a line through `pivot` along `axis`."""
        turn = np.array(Matrix.Rotation(angle, 3, Vector(axis)))
        return Eyeball(pivot + turn @ (self.centre - pivot), self.sclera, self.iris, turn @ self.axis, self.rise)

    def rotated(self, pivot: np.ndarray, turn: np.ndarray) -> "Eyeball":
        """The eyeball turned by the 3 by 3 rotation `turn` about `pivot`."""
        return Eyeball(pivot + turn @ (self.centre - pivot), self.sclera, self.iris, turn @ self.axis, self.rise)

    def samples(self, step: float = 1.0) -> np.ndarray:
        """Points on the front of the eyeball (out to 120 degrees from the front), `step` degrees apart."""
        polar = np.radians(np.arange(0.0, 120.0 + 1e-9, step))
        turn = np.radians(np.arange(0.0, 360.0, step))
        p, t = np.meshgrid(polar, turn)
        local = np.stack([np.sin(p) * np.cos(t), np.cos(p), np.sin(p) * np.sin(t)], -1).reshape(-1, 3)
        way = np.outer(local[:, 0], self.side) + np.outer(local[:, 1], self.axis) + np.outer(local[:, 2], self.up)
        return self.centre + way * self.radius_towards(way)[:, None]

    def mesh(self) -> tuple[np.ndarray, list[list[int]], np.ndarray]:
        """Vertices (world), faces and texture coordinates.

        The texture coordinates are a front view along the eyeball's axis.
        The iris fills the middle of the square, with its edge at 0.30 of the
        square's width from the middle.
        """
        limbus = math.asin(self.limbus_sin)
        polar = [limbus * k / CORNEA_RINGS for k in range(1, CORNEA_RINGS + 1)]
        polar += [limbus + (SCLERA_BACK - limbus) * (k / SCLERA_RINGS) ** 1.3 for k in range(1, SCLERA_RINGS + 1)]
        turns = np.linspace(0, 2 * np.pi, EYE_SEGMENTS, endpoint=False)
        local = [[0.0, 1.0, 0.0]]
        for p in polar:
            for t in turns:
                local.append([math.sin(p) * math.cos(t), math.cos(p), math.sin(p) * math.sin(t)])
        local.append([0.0, -1.0, 0.0])
        local = np.array(local)
        way = np.outer(local[:, 0], self.side) + np.outer(local[:, 1], self.axis) + np.outer(local[:, 2], self.up)
        radius = self.radius_towards(way)
        verts = self.centre + way * radius[:, None]
        n = EYE_SEGMENTS
        rings = len(polar)
        faces = [[0, 1 + s, 1 + (s + 1) % n] for s in range(n)]
        for r in range(rings - 1):
            a, b = 1 + r * n, 1 + (r + 1) * n
            for s in range(n):
                faces.append([a + s, b + s, b + (s + 1) % n, a + (s + 1) % n])
        last = 1 + (rings - 1) * n
        back = len(local) - 1
        faces += [[last + s, back, last + (s + 1) % n] for s in range(n)]
        # The faces must point outward.
        p = verts[faces[0]]
        if np.cross(p[1] - p[0], p[2] - p[0]) @ self.axis < 0:
            faces = [f[::-1] for f in faces]
        flat = local[:, [0, 2]] * radius[:, None]
        uv = 0.5 + flat / self.iris * 0.30
        return verts, faces, np.clip(uv, 0.0, 1.0)


def fit_sphere(points: np.ndarray) -> tuple[np.ndarray, float, float]:
    """The sphere nearest to the points: centre, radius and the root mean square of the distances."""
    basis = np.c_[2 * points, np.ones(len(points))]
    sol = np.linalg.lstsq(basis, (points ** 2).sum(1), rcond=None)[0]
    centre = sol[:3]
    radius = math.sqrt(sol[3] + centre @ centre)
    for _ in range(50):
        v = points - centre
        dist = np.linalg.norm(v, axis=1)
        unit = v / dist[:, None]
        jac = np.c_[-unit, -np.ones(len(points))]
        step = np.linalg.lstsq(jac, -(dist - radius), rcond=None)[0]
        centre = centre + step[:3]
        radius += step[3]
        if np.linalg.norm(step) < 1e-10:
            break
    rms = float(np.sqrt(np.mean((np.linalg.norm(points - centre, axis=1) - radius) ** 2)))
    return centre, radius, rms


def fit_eyeball(eye_points: np.ndarray, iris_middle: np.ndarray, iris_radius: float,
                pivot: np.ndarray | None = None) -> tuple[Eyeball, dict]:
    """The eyeball: the sphere through the sculpt's eye surface, looking at the painted iris.

    The sphere is fitted to every ray hit inside the opening. With `pivot`
    set, the sphere's centre is the pivot, and only its radius is fitted.
    The eyeball's axis runs from the sphere's centre through the middle of
    the painted iris.
    """
    if pivot is None:
        centre, radius, rms = fit_sphere(eye_points)
    else:
        centre = np.array(pivot, dtype=float)
        dist = np.linalg.norm(eye_points - centre, axis=1)
        radius = float(dist.mean())
        rms = float(np.sqrt(np.mean((dist - radius) ** 2)))
    axis = iris_middle - centre
    axis /= np.linalg.norm(axis)
    ball = Eyeball(centre, radius, iris_radius, axis)
    gap = ball.clearance(eye_points)
    info = {"sclera_mm": round(radius * 1000, 2), "fit_rms_mm": round(rms * 1000, 3),
            "iris_mm": round(iris_radius * 1000, 2), "cornea_rise_mm": round(ball.rise * 1000, 2),
            "axis_out_deg": round(math.degrees(math.atan2(axis[0] * np.sign(centre[0]), axis[1])), 1),
            "axis_up_deg": round(math.degrees(math.asin(axis[2])), 1),
            "sculpt_minus_ball_mm": [round(float(np.percentile(gap, q)) * 1000, 2) for q in (1, 50, 99)]}
    return ball, info


def ring_tree(verts: np.ndarray, faces: list[list[int]]) -> BVHTree:
    return BVHTree.FromPolygons([Vector(v) for v in verts], faces)


class LidFrame:
    """Coordinates about an eyelid node's turning axis.

    `x` runs along the axis, and a point's distance from the axis (`rho`)
    and its angle about the axis (`theta`, 0 straight ahead, positive up)
    stay the same while the node turns, except that theta drops by the
    turn's angle.
    """

    def __init__(self, pivot: np.ndarray, axis: np.ndarray):
        self.pivot = np.array(pivot)
        self.axis = np.array(axis) / np.linalg.norm(axis)
        up = np.array([0.0, 0.0, 1.0])
        self.up = up - self.axis * (up @ self.axis)
        self.up /= np.linalg.norm(self.up)
        self.ahead = np.cross(self.up, self.axis)
        if self.ahead[1] < 0:
            self.ahead = -self.ahead

    def to_local(self, points: np.ndarray) -> tuple[np.ndarray, np.ndarray, np.ndarray]:
        q = points - self.pivot
        x = q @ self.axis
        y = q @ self.ahead
        z = q @ self.up
        return x, np.hypot(y, z), np.arctan2(z, y)

    def to_world(self, x: np.ndarray, rho: np.ndarray, theta: np.ndarray) -> np.ndarray:
        return (self.pivot + np.multiply.outer(x, self.axis) + np.multiply.outer(rho * np.cos(theta), self.ahead)
                + np.multiply.outer(rho * np.sin(theta), self.up))
