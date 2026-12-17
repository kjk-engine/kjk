"""Render the 8 hair cards for Bastila's head.

The sheet measures 2048 by 1024 pixels. Each card is 256 pixels wide.
The roots start at the top. Six strands in ten start a little below the
top, within the first 12% of the card, so that a card's root end is
ragged instead of straight. The preview shows all 8 cards at half size
above the last 512 rows of cards 2, 5, 6 and 8 at full size.

Run this script from tools/character_remaster.
    python run_blender.py hair_strands.py -- --out strands --detail head-75-3-detail.blend --seed 7
"""

from __future__ import annotations

import argparse
import json
import sys
import tempfile
import time
from pathlib import Path

sys.dont_write_bytecode = True
sys.path.insert(0, str(Path(__file__).resolve().parent))

import bpy
import numpy as np

import game_bake
import head_labels
import kb_common
from head_texture import to_linear, to_srgb

CARD = 256
WIDTH = CARD * 8
HEIGHT = 1024
SAMPLES = 64
SCALE = 2
BATCH = 2
POINTS = 49
PALETTE_SAMPLES = 200_000
STRANDS = (160, 164, 158, 162, 134, 140, 38, 40)
# The share of strands that start below the card's root edge, at a random point within ROOT_SPREAD of the
# card's length, so that a card's root end is ragged instead of straight.
ROOT_SPREAD_SHARE = 0.6
ROOT_SPREAD = 0.12


def sample_palette(detail: Path, rng: np.random.Generator) -> np.ndarray:
    """Link the hair without adding it to the render scene or saving the sculpt."""
    with bpy.data.libraries.load(str(detail), link=True) as (_, target):
        target.objects = ["head-75-3-hair"]
    hair = target.objects[0]
    image = head_labels.base_colour_image(hair)
    if Path(image.filepath).name != "texture_0_clean.png" or tuple(image.size) != (4096, 4096):
        raise ValueError(f"Check the hair texture at {image.filepath}. Its size is {tuple(image.size)}.")

    mesh = hair.data
    mesh.calc_loop_triangles()
    triangles = mesh.loop_triangles
    area = np.empty(len(triangles), np.float32)
    triangles.foreach_get("area", area)
    cumulative = np.cumsum(area, dtype=np.float64)
    chosen = np.searchsorted(cumulative, rng.random(PALETTE_SAMPLES) * cumulative[-1])
    loops = np.empty((len(triangles), 3), np.int32)
    triangles.foreach_get("loops", loops.ravel())
    uv = np.empty((len(mesh.loops), 2), np.float32)
    mesh.uv_layers["UVMap"].data.foreach_get("uv", uv.ravel())

    # Fold the upper half of the unit square into the triangle.
    a, b = rng.random((2, PALETTE_SAMPLES))
    flip = a + b > 1
    a[flip], b[flip] = 1 - a[flip], 1 - b[flip]
    weights = np.stack((a, b, 1 - a - b), axis=1)
    coords = np.einsum("ni,nij->nj", weights, uv[loops[chosen]])
    x, y = ((coords % 1) * image.size[:]).astype(int).T
    colours = head_labels.image_pixels(image)[y, x, :3]
    brightness = colours @ [0.2126, 0.7152, 0.0722]
    order = np.argsort(brightness)
    ranks = np.rint(np.array([0.1, 0.5, 0.9]) * (len(order) - 1)).astype(int)
    return colours[order[ranks]]


def smooth(t):
    x = np.clip(t, 0, 1)
    return x * x * (3 - 2 * x)


def strand_shape(card, index, count, rng):
    """Place each curve in image pixels. The camera looks down the Z axis."""
    sparse = card >= 6
    clumps = {4: 2, 5: 3}.get(card)
    if sparse and index % 5 == 0:
        start = rng.uniform(0.03, 0.18)
    elif rng.random() < ROOT_SPREAD_SHARE:
        # A card that lies on the head would otherwise begin with a straight edge, which shows as a square patch.
        start = rng.uniform(0.0, ROOT_SPREAD)
    else:
        start = -0.006
    end = rng.uniform(0.83 if sparse else 0.85, 0.999)
    t = np.linspace(0, 1, POINTS)
    y = start + (end - start) * t
    root = 2 * (index + rng.random()) / count - 1
    phase = rng.uniform(0, 2 * np.pi)
    wave = np.sin(y * rng.uniform(5, 10) + phase)
    drift = rng.uniform(-1, 1) * (y - 0.35)
    sweep = np.sin(y * (4.1 + card * 0.3) + card * 1.8)
    width = rng.uniform(3.15 if sparse else 2.0, 4.0)
    if clumps:
        group = index * clumps // count
        centre = 2 * group / (clumps - 1) - 1
        base = 105 * root + rng.uniform(-8, 8)
        tip = 23 * centre + rng.uniform(-7, 7)
        gather = smooth((y - rng.uniform(0, 0.18)) / 0.75)
        x = base * (1 - gather) + tip * gather
        x += 6 * sweep + 3 * wave + 7 * drift + 5 * np.sin(y * 6 + group) * (1 - gather)
    elif sparse:
        x = 104 * root + 10 * wave + 27 * drift + 12 * sweep
    else:
        # The 24 pixels of scatter make the last 48 pixels on each side thinner.
        x = 94 * root + rng.uniform(-24, 24) + 4 * wave + 12 * drift + 5 * sweep

    # Bend the outer strands back gradually before they reach the 4 clear columns.
    x = np.sign(x) * (np.minimum(abs(x), 102) + 18 * np.tanh(np.maximum(abs(x) - 102, 0) / 18))
    z = rng.uniform(-18, 18) + 2 * np.cos(7 * y + phase)
    position = np.column_stack((x + (card + 0.5) * CARD, HEIGHT * (1 - y), z))
    taper = 0.15 if sparse else 0.20
    radius = width * 0.5 * (1 - 0.22 * t) * (0.01 + 0.99 * smooth((1 - t) / taper))
    if start > 0:
        radius *= smooth(t / 0.08)
    return position, radius


def strand_material():
    """Cycles writes the unlit colour and roughness in two passes."""
    mat = bpy.data.materials.new("Hair")
    tree = mat.node_tree
    tree.nodes.clear()
    colour = tree.nodes.new("ShaderNodeAttribute")
    colour.attribute_name = "auburn"
    emission = tree.nodes.new("ShaderNodeEmission")
    output = tree.nodes.new("ShaderNodeOutputMaterial")
    tree.links.new(colour.outputs["Color"], emission.inputs["Color"])
    tree.links.new(emission.outputs[0], output.inputs["Surface"])
    roughness = tree.nodes.new("ShaderNodeAttribute")
    roughness.attribute_name = "strand_roughness"
    aov = tree.nodes.new("ShaderNodeOutputAOV")
    aov.aov_name = "Roughness"
    tree.links.new(roughness.outputs["Fac"], aov.inputs["Value"])
    return mat


def create_strands(scene, palette, rng):
    hair = bpy.data.hair_curves.new("Strands")
    hair.add_curves([POINTS] * sum(STRANDS))
    hair.materials.append(strand_material())
    positions, radii, colours, roughness = [], [], [], []
    t = np.linspace(0, 1, POINTS)
    shade = 0.85 + 0.15 * smooth((t - 0.26) / 0.17) + 0.07 * smooth((t - 0.72) / 0.28)
    for card, count in enumerate(STRANDS):
        for index in range(count):
            position, radius = strand_shape(card, index, count, rng)
            positions.append(position)
            radii.append(radius)
            value = rng.uniform(0, 2)
            lo = int(value)
            colour = palette[lo] + (value - lo) * (palette[lo + 1] - palette[lo])
            colours.append(to_linear(shade[:, None] * colour))
            roughness.append(rng.uniform(0.35, 0.50))

    hair.position_data.foreach_set("vector", np.asarray(positions, np.float32).ravel())
    hair.attributes.new("radius", "FLOAT", "POINT").data.foreach_set("value", np.asarray(radii, np.float32).ravel())
    rgb = hair.attributes.new("auburn", "FLOAT_VECTOR", "POINT")
    rgb.data.foreach_set("vector", np.asarray(colours, np.float32).ravel())
    rough = hair.attributes.new("strand_roughness", "FLOAT", "CURVE")
    rough.data.foreach_set("value", np.asarray(roughness, np.float32))
    scene.collection.objects.link(bpy.data.objects.new("Strands", hair))


def configure_scene(scene, seed):
    scene.render.engine = "CYCLES"
    scene.cycles_curves.shape = "THICK"
    scene.cycles.samples = SAMPLES // SCALE ** 2
    scene.cycles.use_sample_subset = True
    scene.cycles.sample_subset_length = BATCH
    scene.render.use_persistent_data = True
    scene.cycles.seed = seed
    scene.cycles.use_denoising = False
    scene.cycles.use_adaptive_sampling = False
    scene.cycles.pixel_filter_type = "BOX"
    scene.cycles.max_bounces = 0
    scene.render.resolution_x = WIDTH
    scene.render.resolution_y = HEIGHT
    scene.render.resolution_percentage = SCALE * 100
    scene.render.film_transparent = True
    camera = bpy.data.cameras.new("Card camera")
    camera.type = "ORTHO"
    camera.ortho_scale = WIDTH
    camera.clip_end = 2000
    scene.camera = bpy.data.objects.new("Card camera", camera)
    scene.collection.objects.link(scene.camera)
    scene.camera.location = (WIDTH / 2, HEIGHT / 2, 500)
    layer = scene.view_layers[0]
    layer.use_pass_normal = True
    rough = layer.aovs.add()
    rough.name = "Roughness"
    rough.type = "VALUE"
    layer.update_render_passes()
    return game_bake.use_gpu()


def render(scene, folder):
    """Keep the linear colour and signed normals in temporary OpenEXR files."""
    tree = bpy.data.node_groups.new("Card passes", "CompositorNodeTree")
    scene.compositing_node_group = tree
    layers = tree.nodes.new("CompositorNodeRLayers")
    output = tree.nodes.new("CompositorNodeOutputFile")
    output.directory = folder
    output.file_name = ""
    output.format.media_type = "IMAGE"
    output.format.file_format = "OPEN_EXR"
    output.format.color_depth = "32"
    output.format.color_mode = "RGBA"
    output.format.exr_codec = "NONE"
    output.save_as_render = False
    names = ("Image", "Normal", "Roughness")
    for name in names:
        output.file_output_items.new("RGBA", name)
        tree.links.new(layers.outputs[name], output.inputs[name])
    # The GPU can add 64 samples in a different order each time.
    # A sum of 2 samples gives the same answer in either order. Add each
    # pair in sequence and average each 2 by 2 block for 64 samples per pixel.
    passes = [np.zeros((HEIGHT, WIDTH, 4), np.float32) for _ in names]
    for offset in range(0, scene.cycles.samples, BATCH):
        scene.cycles.sample_offset = offset
        bpy.ops.render.render()
        for name, result in zip(names, passes):
            image = bpy.data.images.load(str(Path(folder) / f"{name}.exr"))
            image.colorspace_settings.name = "Non-Color"
            pixels = head_labels.image_pixels(image)
            bpy.data.images.remove(image)
            result += pixels.reshape(HEIGHT, SCALE, WIDTH, SCALE, 4).mean(axis=(1, 3))
    return [result * (BATCH / scene.cycles.samples) for result in passes]


def write_png(path, pixels, colour=False):
    """Keep the RGB values in clear pixels when Blender writes the 8-bit PNG."""
    image = bpy.data.images.new(path.stem, WIDTH, HEIGHT, alpha=True, float_buffer=False)
    image.colorspace_settings.name = "sRGB" if colour else "Non-Color"
    image.alpha_mode = "CHANNEL_PACKED"
    image.pixels.foreach_set(np.clip(pixels, 0, 1).astype(np.float32).ravel())
    image.filepath_raw = str(path)
    image.file_format = "PNG"
    image.save()
    bpy.data.images.remove(image)


def preview(rgba):
    result = np.ones_like(rgba)
    for i, grey in enumerate((128 / 255, 0)):
        a = rgba[..., 3:]
        rgb = rgba[..., :3] * a + grey * (1 - a)
        half = result[:, i * 1024:(i + 1) * 1024, :3]
        half[512:] = rgb.reshape(512, 2, 1024, 2, 3).mean(axis=(1, 3))
        half[:512] = np.concatenate([rgb[:512, j * CARD:(j + 1) * CARD] for j in (1, 4, 5, 7)], axis=1)
    return result


def write_maps(out, combined, normal, roughness):
    alpha = combined[..., 3]
    covered = alpha > 0
    # The colour and roughness passes include each pixel's coverage.
    divisor = np.where(covered, alpha, 1)
    rgb = to_srgb(combined[..., :3] / divisor[..., None])
    rgba = np.dstack((rgb, covered.astype(np.float32)))
    rgba = game_bake.grow(rgba, 16)
    rgba[..., 3] = alpha
    write_png(out / "hair_strands.png", rgba, True)
    write_png(out / "hair_strands_preview.png", preview(rgba), True)

    # World X points right. World Y points up toward the roots. World Z faces the camera.
    xyz = normal[..., :3]
    length = np.linalg.norm(xyz, axis=2)
    valid = covered & (length > 1e-6)
    xyz[valid] /= length[valid, None]
    xyz[~valid] = (0, 0, 1)
    normal[..., :3] = xyz * 0.5 + 0.5
    normal[..., 3] = 1
    write_png(out / "hair_strands_n.png", normal)

    # Measure coverage across 17 pixels. A single 4 pixel strand stays fully open.
    total = np.cumsum(np.pad(alpha, ((0, 0), (9, 8))), axis=1, dtype=np.float64)
    density = (total[:, 17:] - total[:, :-17]) / 17
    rm = np.ones_like(combined)
    rm[..., 0] = np.where(covered, np.clip(roughness[..., 0] / divisor, 0.35, 0.50), 0.425)
    rm[..., 1] = 0
    rm[..., 2] = 1 - 0.4 * smooth((density - 0.24) / 0.72)
    write_png(out / "hair_strands_rm.png", rm)
    return np.rint(alpha * 255) / 255


def coverage(alpha):
    strips = []
    for i, card in enumerate(np.split(alpha, 8, axis=1)):
        if card[:, :4].any() or card[:, -4:].any():
            raise ValueError(f"Card {i + 1} has colour in its 4 clear columns.")
        strips.append({"strip": i + 1, "strands": STRANDS[i],
                       "coverage": round(float(card.mean()), 5),
                       "middle_128x512": round(float(card[256:768, 64:192].mean()), 5),
                       "top_row": round(float(card[-1].mean()), 5)})
    return strips


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--detail", type=Path, required=True)
    parser.add_argument("--seed", type=int, default=7)
    args = parser.parse_args(kb_common.script_args())
    started = time.perf_counter()
    out = args.out.resolve()
    out.mkdir(parents=True, exist_ok=True)
    rng = np.random.default_rng(args.seed)
    bpy.ops.wm.read_factory_settings(use_empty=True)
    scene = bpy.context.scene
    palette = sample_palette(args.detail.resolve(), rng)
    device = configure_scene(scene, args.seed)
    create_strands(scene, palette, rng)
    with tempfile.TemporaryDirectory(dir=out) as folder:
        alpha = write_maps(out, *render(scene, folder))
    report = {"arguments": kb_common.script_args(), "out": str(out), "detail": str(args.detail.resolve()), "seed": args.seed,
              "device": device, "samples": SAMPLES, "palette_samples": PALETTE_SAMPLES,
              "palette_srgb_8bit": dict(zip(("p10", "p50", "p90"), np.rint(palette * 255).astype(int).tolist())),
              "strips": coverage(alpha), "seconds": round(time.perf_counter() - started, 2)}
    summary = json.dumps(report, indent=2)
    (out / "hair_strands.json").write_text(summary + "\n", encoding="utf-8")
    print(summary)


if __name__ == "__main__":
    main()
