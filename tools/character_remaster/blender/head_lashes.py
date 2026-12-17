"""Finish Bastila's H4 head before game_export. All design distances below are mm.

The lash roots, tapered liner and fibres are part of each rigid eyelid mesh.
The first 27 x 12 vertices retain the H3 blink grid and its texture island.
Write the UV projections for head_makeup.py alongside the new blend.
"""
import argparse
import sys
from pathlib import Path

import bpy
import numpy as np

sys.path.insert(0, str(Path(__file__).resolve().parent))
import head_bake as bake
import head_game_mesh as game
import head_finish
import kb_common
import uv_raster


def positions(obj):
    return game.world_points(obj) * 1000


def blank_patch():
    """Find a blank 64-pixel square for the black mascara in any H3 packing."""
    occupied = np.zeros((64, 64), bool)
    for obj in bpy.data.objects:
        if obj.type != "MESH" or not obj.kb.render or obj.kb.bitmap.lower() != "p_bastilah04":
            continue
        uv = bake.loop_uvs(obj)[bake.triangles(obj)[0]] * 64
        for (x, y), (a, b) in zip(uv.min(1).astype(int), uv.max(1).astype(int)):
            occupied[y:b+1, x:a+1] = True
    y, x = np.argwhere(~occupied)[0]
    return np.array([x + .5, y + .5]) / 64


def project(obj, data, key, values, keep=None):
    """Rasterise vertex attributes at texel centres in the original islands."""
    loops, faces = bake.triangles(obj)
    if keep is not None:
        loops = loops[keep[faces]]
    uv = bake.loop_uvs(obj)[loops]
    indices = np.array([l.vertex_index for l in obj.data.loops])
    samples = list(uv_raster.rasterize(4096, uv, values[indices[loops]]))
    data[key] = np.concatenate([np.column_stack((y, x, v)) for _, y, x, v in samples])


def smoothstep(t):
    t = np.clip(t, 0, 1)
    return t * t * (3 - 2 * t)


def finish_skin(head, data):
    kinds = bake.face_kinds(head)
    def vertices(kind):
        return {i for p in head.data.polygons if kinds[p.index] == kind for i in p.vertices}
    lining = vertices(4)
    rim = vertices(3) & lining
    # Extend the two lining rings to meet the recessed sclera, preserving the rim.
    for i in lining - rim:
        head.data.vertices[i].co.y -= .00125
    xyz = positions(head)
    for side, sign in (("L", -1), ("R", 1)):
        edge = xyz[sorted(rim)]
        edge = edge[edge[:, 0] * sign > 0] * (sign, 1, 1)
        edge = edge[edge[:, 0].argsort()]
        upper = edge[edge[:, 2] > 141.5]
        if len(upper) < 30:
            raise ValueError("Expected the H3 upper rim on the unhung head")
        data["rim" + side] = upper
        data["lower" + side] = edge[edge[:, 2] <= 141.5]
    project(head, data, "skin", xyz, kinds == 3)
    project(head, data, "lining", xyz, kinds == 4)


def finish_lid(obj, side, sign, data):
    if len(obj.data.vertices) != 324 or len(obj.data.polygons) != 286:
        raise ValueError(f"{obj.name} must be the original H3 grid, before the lash pass")
    grid = positions(obj).reshape(27, 12, 3)
    # The edge climbs slightly inside the fold. The dark rolled margin returns
    # to the opening. Only that margin and its fibres emerge at rest.
    grid[:, :, 2] += .28 * np.linspace(1, 0, 12)
    # Let the upper rows clear the cornea at the maximum upward glance.
    tuck = smoothstep((abs(grid[:, 0, 0]) - 20) / 5) * smoothstep((42 - abs(grid[:, 0, 0])) / 5)
    grid[:, :, 1] += .80 * tuck[:, None] * smoothstep((np.arange(12) - 1) / 5)
    edge = grid[::sign, 0] * (sign, 1, 1)
    arc = np.linalg.norm(np.diff(grid, axis=1), axis=2).cumsum(axis=1)
    project(obj, data, "sheet" + side, np.column_stack((
        abs(grid[:, :, 0].ravel()), np.c_[np.zeros(27), arc].ravel())))
    verts = list(grid.reshape(-1, 3))
    faces = [list(p.vertices) for p in obj.data.polygons]
    uv = np.zeros((len(verts), 2))
    uv[[l.vertex_index for l in obj.data.loops]] = bake.loop_uvs(obj)
    uv = list(uv)
    swatch = data["swatch"]
    def strip(rows):
        # Independent backs keep the two sets of normals from cancelling.
        for back in (False, True):
            first = len(verts)
            for j, row in enumerate(rows):
                for i, point in enumerate(row):
                    verts.append(point * (sign, 1, 1))
                    # Flecks at the tips are softer than the dense roots.
                    tone = 23 * j / 3 - 10 if len(rows) == 4 else -10 + 3*j/len(rows)
                    uv.append(swatch + np.array(((i - .5) * 6, tone)) / 4096)
                if j:
                    v = first + 2 * j
                    poly = [v-2, v-1, v+1, v] if len(row) == 2 else [v-2, v-1, v]
                    faces.append(poly[::-1] if back else poly)

    rim = data["rim" + side]
    def margin(x):
        z = np.interp(x, rim[:, 0], rim[:, 2])
        y = np.interp(x, rim[:, 0], rim[:, 1])
        u = np.clip((x - 20) / 23, 0, 1)
        end = smoothstep((x - 20) / 4) * smoothstep((43 - x) / 2)
        depth = .26 + .72 * end + .38 * np.exp(-((x - 22.0) / 1.7)**2)
        width = .08 + (.76 + .53 * smoothstep((u - .5) / .4)) * end
        corner = smoothstep((x - 41.7) / 1.8)
        depth += .76 * corner + .53 * np.exp(-((x - 42.96) / .74)**2)
        z -= .15 + .54 * smoothstep((x - 37) / 5) + .52 * corner
        width += 1.24 * corner + .78 * np.exp(-((x - 42.96) / .83)**2)
        z -= .26 * np.exp(-((x - 26.0) / 3.3)**2)
        return np.array([x, y + depth, z]), width

    xs = np.linspace(21.3, 43.54, 48)
    base = [margin(x)[0] for x in xs]
    top = [a + [0, -.16, margin(x)[1]] for x, a in zip(xs, base)]
    inner = [np.array([x, *[np.interp(x, edge[:, 0], c) for c in edge.T[1:]]]) for x in xs]
    for a, b in ((inner, base), (base, top), (top, inner)):
        strip(list(zip(a, b)))

    # Close the temple end. Otherwise an oblique view looks through it.
    # Carry the outer end under the corner skin. In profile the rim
    # rolls away sharply here, exposing the pale globe behind the wing.
    corner = np.array([43.88, 63.18, 141.48])
    strip([[inner[-1], base[-1]], [top[-1]]])
    strip([[base[-1], top[-1]], [corner, corner + [0, 0, 1.45]]])

    # Clusters have a long central fibre with shorter, slightly crossing
    # neighbours. Curl rises most strongly in the last third of each fibre.
    rng = np.random.default_rng(128 if side == "L" else 129)
    for centre in np.linspace(22.1, 42.2, 24):
        centre += rng.uniform(-.19, .19)
        sweep = rng.uniform(-.64, .64)
        for offset in (-1, 0, 1):
            x = centre + offset * .25 + rng.uniform(-.07, .07)
            p, width = margin(x)
            p += [0, -.10, .45 * width]
            u = np.clip((x - 22) / 20, 0, 1)
            scale = (.38 + .62 * smoothstep(u * 2.4)) * rng.uniform(.74, 1.16)
            if offset:
                scale *= rng.uniform(.60, .95)
            lean = -.87 + 5.6 * u**1.5 + sweep - offset * rng.uniform(.06, .48)
            length = 2.36 + .95 * u
            height = 3.08 + 1.05 * u - 1.1 * smoothstep((u - .77) / .23)
            rows = []
            for t in (0, .35, .72, 1):
                q = p + scale * np.array([lean*t, length*(1.55*t-.55*t*t), height*(.24*t+.76*t*t)])
                half = (.052 + .068 * scale) * (1 - t**1.55)
                r = np.array([half, 0, -.27 * lean * half])
                rows.append([q-r, q+r] if t < 1 else [q])
            strip(rows)
    # A few long outer lashes sweep across the liner wing.
    for j in range(6):
        x = 40.30 + .35*j
        p, width = margin(x)
        p += [0, -.10, .38 * width]
        rows = []
        for t in (0, .35, .72, 1):
            q = p + np.array([(3.7 + .19*j)*t, t*(1.9-.18*j), t*(1.35-.32*j) + 1.22*t*t])
            r = np.array([0, .04, .135]) * (1 - t**1.4)
            rows.append([q-r, q+r] if t < 1 else [q])
        strip(rows)
    game.set_world_mesh(obj, np.array(verts) / 1000, faces, np.array(uv))
    obj.data.uv_layers.active.name = "UVMap"


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--head", required=True, type=Path)
    parser.add_argument("--out", required=True, type=Path)
    args = parser.parse_args(kb_common.script_args())
    args.out.mkdir(parents=True, exist_ok=True)
    kb_common.enable_kotorblender()
    bpy.ops.wm.open_mainfile(filepath=str(args.head.resolve()))
    data = {"swatch": blank_patch()}
    head = bpy.data.objects["head"]
    finish_skin(head, data)
    for side, sign in (("L", -1), ("R", 1)):
        # In a laugh the off-axis sphere rotates through the lid. Set back
        # only its vertices, leaving its node and the lid pivot untouched.
        ball = bpy.data.objects["eye" + side + "A"]
        eye = bake.eye_geometry(ball)
        xyz = positions(ball)
        offset = xyz - xyz[0]
        radius = np.linalg.norm(offset - np.outer(offset @ eye["axis"], eye["axis"]), axis=1)
        front = (xyz - eye["centre"] * 1000) @ eye["axis"] > 0
        project(ball, data, "ball" + side, radius[:, None],
                np.array([front[list(p.vertices)].any() for p in ball.data.polygons]))
        for v in ball.data.vertices:
            v.co.y -= .00105
        finish_lid(bpy.data.objects["eye" + side + "lid"], side, sign, data)
    head_finish.finish(head, data, args.out)
    np.savez(args.out / "eye-texels.npz", **data)
    bpy.ops.wm.save_as_mainfile(filepath=str((args.out / "head-eyes.blend").resolve()))


if __name__ == "__main__":
    main()

