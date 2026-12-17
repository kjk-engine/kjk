"""Colour labels for a head sculpt's texture (steps H2 and H3).

Meshy's head texture is cut into many small islands, so the parts of the head
cannot be found by their place in the texture. This module sorts each colour
into one of five labels instead. The rules use sRGB values between 0 and 1,
as Blender's image pixels give them for an 8-bit PNG file.

- Skin is a light, warm colour: red is at least as high as green, red is more
  than 0.10 above blue, the brightness is above 0.42, and the hue number is
  below 0.6.
- Lips are a deep red that is not skin: red is more than 0.18 above blue, the
  hue number is below 0.32, and the brightness is above 0.22.
- Gold is a yellow that is not skin: the hue number is at least 0.55, red is
  more than 0.15 above blue, and the brightness is above 0.35.
- Eye covers the blue-grey irises and the whites: blue is at least as high as
  red minus 0.02, and the brightness is above 0.25.
- Hair is every other colour. It also takes the dark eyelid makeup and the
  lash line, which are not skin for the purpose of a fit.

The brightness is 0.2126 red + 0.7152 green + 0.0722 blue. The hue number is
(green - blue) / (red - blue). It is near 0 for a pure red, near 0.35 for skin
and brown hair, and near 0.6 for gold.
"""

from __future__ import annotations

import numpy as np

HAIR, SKIN, LIPS, GOLD, EYE = 0, 1, 2, 3, 4
NAMES = {HAIR: "hair", SKIN: "skin", LIPS: "lips", GOLD: "gold", EYE: "eye"}
COLOURS = {HAIR: (0.43, 0.24, 0.08), SKIN: (0.94, 0.75, 0.63), LIPS: (0.86, 0.16, 0.24),
           GOLD: (0.94, 0.82, 0.0), EYE: (0.24, 0.47, 1.0)}


def classify(rgb: np.ndarray) -> np.ndarray:
    """One label per colour. rgb has shape (n, 3) with sRGB values between 0 and 1."""
    r, g, b = rgb[:, 0], rgb[:, 1], rgb[:, 2]
    brightness = 0.2126 * r + 0.7152 * g + 0.0722 * b
    hue = (g - b) / np.maximum(r - b, 1e-3)
    skin = (r >= g) & (r - b > 0.10) & (brightness > 0.42) & (hue < 0.6)
    lips = (r - b > 0.18) & (hue < 0.32) & (brightness > 0.22) & ~skin
    gold = (hue >= 0.55) & (r - b > 0.15) & (brightness > 0.35) & ~skin
    eye = (b >= r - 0.02) & (brightness > 0.25)
    labels = np.full(len(rgb), HAIR, np.int8)
    labels[skin] = SKIN
    labels[lips] = LIPS
    labels[gold] = GOLD
    labels[eye] = EYE
    return labels


def base_colour_image(obj):
    """The image that feeds the Base Color of the object's first Principled material."""
    for slot in obj.material_slots:
        material = slot.material
        if material is None or not material.use_nodes:
            continue
        for node in material.node_tree.nodes:
            if node.type == "BSDF_PRINCIPLED":
                links = node.inputs["Base Color"].links
                if links and links[0].from_node.type == "TEX_IMAGE":
                    return links[0].from_node.image
    raise RuntimeError(f"{obj.name} has no base colour texture")


def image_pixels(image) -> np.ndarray:
    """The image's pixels as an array of shape (height, width, 4). Row 0 is the bottom row."""
    width, height = image.size
    pixels = np.empty(width * height * 4, np.float32)
    image.pixels.foreach_get(pixels)
    return pixels.reshape(height, width, 4)


def loop_colours(obj, pixels: np.ndarray) -> tuple[np.ndarray, np.ndarray]:
    """The texture colour under every face corner, and the vertex of that corner."""
    mesh = obj.data
    height, width = pixels.shape[:2]
    uv = np.empty(len(mesh.loops) * 2)
    mesh.uv_layers.active.data.foreach_get("uv", uv)
    uv = uv.reshape(-1, 2)
    vertex = np.empty(len(mesh.loops), np.int64)
    mesh.loops.foreach_get("vertex_index", vertex)
    x = np.clip((uv[:, 0] % 1.0) * width, 0, width - 1).astype(np.int64)
    y = np.clip((uv[:, 1] % 1.0) * height, 0, height - 1).astype(np.int64)
    return pixels[y, x, :3], vertex


def vertex_labels(obj) -> np.ndarray:
    """One colour label per vertex of the object, from its base colour texture."""
    colours, vertex = loop_colours(obj, image_pixels(base_colour_image(obj)))
    labels = np.full(len(obj.data.vertices), HAIR, np.int8)
    labels[vertex] = classify(colours)
    return labels
