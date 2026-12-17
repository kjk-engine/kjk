"""Trace kjk's camera rays through a saved head and hair, the way the game draws them.

A full chain of export, pictures and sheets takes about an hour. This probe answers in a minute or two what the game
shows at one spot of one picture, and which faces make it up.

The probe reads the blend that `head_hair.py` saves, with the head unhung. Its cameras are those of
`view_pictures.py`'s head rig: 8 cameras on a ring of radius 0.72 m at a height of 0.16 m, pitched down by 2.386
degrees, with a vertical field of view of 35 degrees, for pictures of 1920 by 1080 pixels. A spot is given as
`angle:x:y:label`, where the angle is one of 000, 045, 090, 135, 180, 225, 270 and 315, and x and y are pixels of
that camera's picture.

kjk culls back faces, so the probe skips every face that a ray meets from behind. The hair's texture is cut out
where its alpha is at most 0.35, as kjk's punch-through test does. The probe reads the alpha from a copy of the hair
texture of 1024 by 1024 pixels, the size of the mip level the game reads at that distance.

For each spot the probe writes `probe-<label>.png`. On the left is the game's own picture of that spot, when a
folder of `rest-<angle>.png` pictures is given. On the right are the traced parts. The background is blue, the skin
pink, the eyes white, the solid part of the hair grey, each card in its own colour and the back copies red. A pixel
whose ray first passed through a cut-out texel is drawn lighter. With `--skin-texture`, the right side shows the
textures instead, with a simple light. The probe also prints which faces the rays near the spot's centre met. For
each face it gives the number of rays, the point where one of them met it, and the texture coordinates there.

Usage:
    python run_blender.py game_probe.py -- --blend <head-hair.blend> --report <head-hair.json> \\
        --hair-texture <p_..._hr.png> --out <folder> [--pictures <rest folder>] [--skin-texture <head.png>] \\
        [--half 50] [--step 1] [--scale 4] [--mark skirt] [--camera-z 0.16 --pitch -2.386] \\
        090:965:558:ear 000:822:413:temple

`--camera-z` and `--pitch` move every camera, for a view that the rest pictures do not have, such as the closeups'
lower view under the hair's edge. The game's picture beside the probe then no longer matches it.
"""
from __future__ import annotations

import argparse
import colorsys
import json
import math
import sys
from pathlib import Path

import bpy  # noqa: E402
import numpy as np  # noqa: E402
from mathutils import Vector  # noqa: E402
from mathutils.bvhtree import BVHTree  # noqa: E402

sys.path.insert(0, str(Path(__file__).resolve().parent))
import kb_common  # noqa: E402

# The head rig of view_pictures.py: the camera's place on the ring (x, y) and the direction it looks (degrees).
RIGS = {"000": (0.0, 0.72, 270.0), "045": (-0.5091, 0.5091, 315.0), "090": (-0.72, 0.0, 0.0),
        "135": (-0.5091, -0.5091, 45.0), "180": (0.0, -0.72, 90.0), "225": (0.5091, -0.5091, 135.0),
        "270": (0.72, 0.0, 180.0), "315": (0.5091, 0.5091, 225.0)}
CAMERA_Z = 0.16
PITCH = -2.386
FOV = 35.0
WIDTH, HEIGHT = 1920, 1080
# kjk's punch-through test, and the size of the texture copy that the alpha is read from.
CUT = 0.35
MIP = 1024
# With --sides, the solid part of the hair on her left side (-x) and on her right side (+x), so that the two tails
# can be told apart where they overlap in a profile view. The cards take a lighter shade of their side's colour.
SIDE_COLOURS = ((0.25, 0.55, 0.30), (0.60, 0.42, 0.25))
# A part's faces drawn in this colour with --mark.
MARK_COLOUR = (0.9, 0.1, 0.9)


def texture(path: Path) -> np.ndarray:
    """A texture as an array of MIP by MIP pixels with 4 channels, row 0 at the bottom, as Blender stores it."""
    image = bpy.data.images.load(str(path))
    w, h = image.size
    pixels = np.empty(w * h * 4, dtype=np.float32)
    image.pixels.foreach_get(pixels)
    bpy.data.images.remove(image)
    return pixels.reshape(h, w, 4).reshape(MIP, h // MIP, MIP, w // MIP, 4).mean(axis=(1, 3))


def barycentric(p: Vector, a: Vector, b: Vector, c: Vector) -> tuple[float, float, float]:
    v0, v1, v2 = b - a, c - a, p - a
    d00, d01, d11 = v0.dot(v0), v0.dot(v1), v1.dot(v1)
    d20, d21 = v2.dot(v0), v2.dot(v1)
    den = d00 * d11 - d01 * d01
    if den == 0:
        return 1.0, 0.0, 0.0
    v = (d11 * d20 - d01 * d21) / den
    w = (d00 * d21 - d01 * d20) / den
    return 1 - v - w, v, w


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--blend", required=True, help="the blend that head_hair.py saved")
    parser.add_argument("--report", required=True, help="the JSON report that head_hair.py wrote with it")
    parser.add_argument("--hair-texture", required=True)
    parser.add_argument("--out", required=True)
    parser.add_argument("--pictures", help="a folder of the game's rest-<angle>.png pictures")
    parser.add_argument("--skin-texture", help="draw the textures instead of the parts, with this head texture")
    parser.add_argument("--half", type=int, default=50, help="half the side of the probed square, in pixels")
    parser.add_argument("--step", type=int, default=1, help="trace every step-th pixel")
    parser.add_argument("--scale", type=int, default=4, help="enlarge the written picture this many times")
    parser.add_argument("--mark", help="draw this part of the hair's solid faces in magenta, as named in the "
                                       "report's face_ranges, such as skirt, cap, ears or gold")
    parser.add_argument("--sides", action="store_true",
                        help="draw the hair green on her left side and brown on her right, the cards lighter")
    parser.add_argument("--camera-z", type=float, default=CAMERA_Z,
                        help="the cameras' height in the unhung blend (m), lower to look under the hair's edge")
    parser.add_argument("--pitch", type=float, default=PITCH, help="the cameras' pitch in degrees, negative is down")
    parser.add_argument("spots", nargs="+", help="angle:x:y:label")
    args = parser.parse_args(kb_common.script_args())
    out = Path(args.out).resolve()
    out.mkdir(parents=True, exist_ok=True)
    report = json.loads(Path(args.report).read_text(encoding="utf-8"))
    ranges = report["face_ranges"]
    solid = ranges["gold"][1]
    backs = report["back_faces"]["solid_faces"] + report["back_faces"]["card_faces"]
    mark = ranges[args.mark] if args.mark else None
    bpy.ops.wm.open_mainfile(filepath=str(Path(args.blend).resolve()))

    hair_tex = texture(Path(args.hair_texture).resolve())
    alpha = hair_tex[..., 3]
    skin_tex = texture(Path(args.skin_texture).resolve()) if args.skin_texture else None

    # Every drawn triangle, with what it is.
    hair = bpy.data.objects["HAIR"]
    card_end = len(hair.data.polygons) - backs
    verts, tris, kinds, uvs = [], [], [], []
    for obj in bpy.context.scene.objects:
        if obj.type != "MESH" or obj.hide_render or obj.name not in ("HAIR", "head", "eyeLA", "eyeRA"):
            continue
        me = obj.data
        base = len(verts)
        verts.extend([obj.matrix_world @ v.co for v in me.vertices])
        layer = me.uv_layers.active.data if me.uv_layers.active else None
        for poly in me.polygons:
            if obj.name == "HAIR":
                kind = "solid" if poly.index < solid else ("card" if poly.index < card_end else "back")
            else:
                kind = "skin" if obj.name == "head" else "eye"
            loops = list(poly.loop_indices)
            for k in range(1, len(loops) - 1):
                corner = (loops[0], loops[k], loops[k + 1])
                tris.append(tuple(base + me.loops[c].vertex_index for c in corner))
                kinds.append((kind, obj.name, poly.index))
                uvs.append([tuple(layer[c].uv) for c in corner] if layer else None)
    tree = BVHTree.FromPolygons(verts, tris)

    # The cards that share vertices form one piece, and each piece gets its own colour.
    parent: dict[int, int] = {}

    def find(a: int) -> int:
        while parent.setdefault(a, a) != a:
            parent[a] = parent[parent[a]]
            a = parent[a]
        return a

    owner: dict[int, int] = {}
    for f in range(solid, card_end):
        for v in hair.data.polygons[f].vertices:
            if v in owner:
                ra, rb = find(owner[v]), find(f)
                if ra != rb:
                    parent[ra] = rb
            else:
                owner[v] = f
    rng = np.random.default_rng(3)
    card_colour: dict[int, tuple] = {}

    def part_colour(kind: str, poly: int) -> tuple:
        if kind == "skin":
            return (0.95, 0.6, 0.55)
        if kind == "eye":
            return (0.9, 0.9, 0.9)
        if kind == "back":
            return (0.9, 0.05, 0.05)
        if kind == "solid":
            return MARK_COLOUR if mark and mark[0] <= poly < mark[1] else (0.45, 0.42, 0.40)
        r = find(poly)
        if r not in card_colour:
            card_colour[r] = colorsys.hsv_to_rgb(rng.random(), 0.8, 0.95)
        return card_colour[r]

    def uv_at(idx: int, loc: Vector, a: Vector, b: Vector, c: Vector) -> tuple[float, float]:
        w = barycentric(loc, a, b, c)
        return (sum(wk * t[0] for wk, t in zip(w, uvs[idx])), sum(wk * t[1] for wk, t in zip(w, uvs[idx])))

    def texel(idx: int, loc: Vector, a: Vector, b: Vector, c: Vector) -> tuple[int, int]:
        u, v = uv_at(idx, loc, a, b, c)
        return min(MIP - 1, max(0, int(v * MIP))), min(MIP - 1, max(0, int(u * MIP)))

    def trace(origin: Vector, d: Vector) -> tuple:
        cut = False
        o = origin.copy()
        for _ in range(40):
            loc, _, idx, _ = tree.ray_cast(o, d, 5.0)
            if loc is None:
                return (0.05, 0.15, 0.9), cut, None
            a, b, c = (verts[i] for i in tris[idx])
            n = (b - a).cross(c - a)
            kind, name, poly = kinds[idx]
            if n.dot(d) >= 0:
                o = loc + d * 1e-5
                continue
            if name == "HAIR":
                row, col = texel(idx, loc, a, b, c)
                if alpha[row, col] <= CUT:
                    cut = True
                    o = loc + d * 1e-5
                    continue
            uv = uv_at(idx, loc, a, b, c) if uvs[idx] else (0.0, 0.0)
            hit = (kind, poly, tuple(round(t, 4) for t in loc), tuple(round(t, 4) for t in uv))
            if skin_tex is not None and kind != "eye":
                row, col = texel(idx, loc, a, b, c)
                rgb = (skin_tex if kind == "skin" else hair_tex)[row, col, :3]
                shade = 0.45 + 0.75 * max(0.0, -n.normalized().dot(d))
                return tuple(np.clip(rgb * shade, 0, 1)), False, hit
            if args.sides and kind in ("solid", "back", "card"):
                side = np.array(SIDE_COLOURS[0] if loc.x < 0 else SIDE_COLOURS[1])
                return tuple(side if kind != "card" else 0.45 * side + 0.55), cut, hit
            return part_colour(kind, poly), cut, hit
        return (0.0, 0.0, 0.0), cut, None

    pictures = {}
    half, step, scale = args.half, args.step, args.scale
    for spot in args.spots:
        angle, cx, cy, label = spot.split(":")
        cx, cy = int(cx), int(cy)
        x0, y0, yaw = RIGS[angle]
        yaw, pitch = math.radians(yaw), math.radians(args.pitch)
        forward = Vector((math.cos(pitch) * math.cos(yaw), math.cos(pitch) * math.sin(yaw), math.sin(pitch)))
        right = forward.cross(Vector((0, 0, 1))).normalized()
        up = right.cross(forward)
        t = math.tan(math.radians(FOV) / 2)
        origin = Vector((x0, y0, args.camera_z))
        size = 2 * half // step
        probe = np.zeros((size, size, 3), dtype=np.float32)
        centre_hits: dict[str, list] = {}
        for j in range(size):
            for i in range(size):
                px, py = cx - half + i * step, cy - half + j * step
                nx = (px + 0.5) / WIDTH * 2 - 1
                ny = 1 - (py + 0.5) / HEIGHT * 2
                d = (forward + right * (nx * t * WIDTH / HEIGHT) + up * (ny * t)).normalized()
                colour, cut, hit = trace(origin, d)
                colour = np.array(colour)
                if cut:
                    colour = 0.6 * colour + 0.4
                probe[j, i] = colour
                if abs(i - size // 2) <= 3 and abs(j - size // 2) <= 3 and hit:
                    centre_hits.setdefault(f"{hit[0]}:{hit[1]}", [0, hit[2], hit[3]])[0] += 1
        game = np.zeros_like(probe)
        if args.pictures:
            if angle not in pictures:
                image = bpy.data.images.load(str(Path(args.pictures).resolve() / f"rest-{angle}.png"))
                pixels = np.empty(WIDTH * HEIGHT * 4, dtype=np.float32)
                image.pixels.foreach_get(pixels)
                bpy.data.images.remove(image)
                pictures[angle] = pixels.reshape(HEIGHT, WIDTH, 4)[::-1, :, :3]
            crop = pictures[angle][max(cy - half, 0):cy + half:step, max(cx - half, 0):cx + half:step]
            game[:crop.shape[0], :crop.shape[1]] = crop[:size, :size]
        both = np.concatenate([game, np.full((size, 4, 3), 1.0), probe], axis=1)
        both = np.repeat(np.repeat(both, scale, axis=0), scale, axis=1)
        hh, ww = both.shape[:2]
        # A green cross marks the spot on both halves.
        c = size // 2 * scale
        for off in (0, (size + 4) * scale):
            both[c - 1:c + 1, off + c - 8:off + c + 8] = (0, 1, 0)
            both[c - 8:c + 8, off + c - 1:off + c + 1] = (0, 1, 0)
        image = bpy.data.images.new(label, ww, hh)
        rgba = np.concatenate([both[::-1], np.ones((hh, ww, 1), dtype=np.float32)], axis=2)
        image.pixels.foreach_set(rgba.astype(np.float32).ravel())
        image.filepath_raw = str(out / f"probe-{label}.png")
        image.file_format = "PNG"
        image.save()
        print(f"[game_probe] {label} {json.dumps(centre_hits)}", flush=True)


if __name__ == "__main__":
    main()
