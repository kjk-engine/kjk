"""Puts makeup, freckles, wrinkles and a skin tone on a face skin.

A recipe is a dictionary, and the same recipe works in the build scripts and in Studio:
    {"tone": [r, g, b], "layers": {"lipstick": {"color": [r, g, b], "amount": 0.6, "rough": -0.1}}}
Colours are picture values from 0 to 1. `tone` multiplies the skin. A layer's colour goes over the skin and keeps its pores.
The wrinkles have no colour. Their pictures are normal maps, and `height` says how much of their relief the skin gets.
`pores` says how deep the pores and fine lines are. 1 is the painted skin as it is, and 0 is smooth skin.
A layer with `stain` tints the skin instead of covering it, so the fine light and dark places of the skin below stay. 1 keeps them as they are, and more
than 1 makes them stronger. Lips need this. A covering colour makes them look like plastic.
"""
from __future__ import annotations

from pathlib import Path

import numpy as np
from PIL import Image, ImageFilter

import common as c

Image.MAX_IMAGE_PIXELS = None

# What a layer does when the recipe gives only an amount.
DEFAULTS = {
    "redness": {"color": (0.74, 0.40, 0.34), "amount": 0.35},
    "foundation": {"color": (0.80, 0.65, 0.58), "amount": 0.4},
    "blush": {"color": (0.80, 0.42, 0.40), "amount": 0.3},
    "lipstick": {"color": (0.62, 0.30, 0.29), "amount": 0.6, "rough": -0.08},
    "eyeshadow": {"color": (0.34, 0.22, 0.22), "amount": 0.5},
    "smoky_eye": {"color": (0.17, 0.12, 0.12), "amount": 0.6},
    "eyeliner": {"color": (0.07, 0.05, 0.05), "amount": 0.9},
    # These nine are painted on the shape of one face (`textures/makeup_look.py`).
    "contour": {"color": (0.55, 0.36, 0.28), "amount": 0.2},
    "conceal": {"color": (0.95, 0.76, 0.66), "amount": 0.3},
    "glow": {"color": (0.98, 0.84, 0.74), "amount": 0.2, "rough": -0.06},
    "cheek_color": {"color": (0.80, 0.45, 0.40), "amount": 0.2},
    "lid_shade": {"color": (0.30, 0.17, 0.20), "amount": 0.7},
    "lid_deep": {"color": (0.13, 0.07, 0.09), "amount": 0.7},
    "wing": {"color": (0.05, 0.035, 0.035), "amount": 0.95},
    "lip_color": {"color": (0.70, 0.38, 0.33), "amount": 0.7, "rough": 0.13, "stain": 1.3},
    "lip_shade": {"color": (0.36, 0.15, 0.13), "amount": 0.4},
    "eye_socket_dark": {"color": (0.50, 0.32, 0.30), "amount": 0.25},
    "freckles": {"color": (0.60, 0.35, 0.19), "amount": 0.4},
    "moles": {"color": (0.24, 0.13, 0.10), "amount": 0.8},
    "stubble": {"color": (0.23, 0.18, 0.16), "amount": 0.5, "rough": 0.05},
    "scalp_hair": {"color": (0.13, 0.09, 0.07), "amount": 0.8, "rough": 0.10},
    "scar_brow": {"color": (0.84, 0.62, 0.55), "amount": 0.7, "rough": -0.05},
    "wrinkles_forehead": {"height": 1.0},
    "wrinkles_eyes": {"height": 1.0},
    "wrinkles_mouth": {"height": 1.0},
}
ORDER = list(DEFAULTS)
# The colour of these layers is meant for the fairest skin, and the skin's tone changes it too.
ON_TONE = {"foundation"}


def picture(path: Path, size: int, mode: str = "L") -> np.ndarray:
    i = Image.open(path).convert(mode)
    if i.width != size:
        i = i.resize((size, size), Image.LANCZOS)
    return np.asarray(i).astype(np.float32) / 255


def even(color: np.ndarray, amount: float) -> np.ndarray:
    """Evens out blotches of about 1 to 15 mm. The grain of the skin stays, and so does everything near the lips, the lids and the nostrils."""
    import cv2

    size = color.shape[0]
    soft = lambda a, share: cv2.GaussianBlur(a, (0, 0), size * share)  # noqa: E731
    d = soft(color, 1 / 800) - soft(color, 1 / 45)
    strong = soft(np.abs(d).max(-1), 1 / 90)
    return color - d * (amount * np.exp(-((strong / 0.045) ** 4)))[..., None]


def compose(face: Path, recipe: dict, size: int | None = None, masks: dict | None = None) -> dict:
    """Returns `color` (0 to 1), `rough` (0 to 1) and `normal` (0 to 1, +Y up) of the finished skin.

    `masks` gives other pictures for some layers, such as the scalp mask of a hair style.
    """
    size = size or Image.open(face / "face_color.png").width
    color = picture(face / "face_color.png", size, "RGB").copy()
    rough = picture(face / "face_rough.png", size).copy()
    normal = picture(face / "face_normal.png", size, "RGB").copy()
    if recipe.get("even"):
        color = even(color, recipe["even"])
    color *= np.asarray(recipe.get("tone", (1, 1, 1)), np.float32)
    if recipe.get("pores", 1) != 1:
        n = normal * 2 - 1
        n[..., :2] *= recipe["pores"]
        normal = n / np.maximum(np.linalg.norm(n, axis=-1, keepdims=True), 1e-6) * 0.5 + 0.5
    lum = color @ np.array([0.3, 0.59, 0.11], np.float32)
    detail = None
    slopes = np.zeros((size, size, 2), np.float32)
    layers = recipe.get("layers", {})
    unknown = set(layers) - set(ORDER)
    if unknown:
        raise ValueError(f"unknown skin layers: {sorted(unknown)}")
    for name in ORDER:
        if name not in layers:
            continue
        given = layers[name]
        given = {"amount": given} if isinstance(given, (int, float)) else given
        o = {**DEFAULTS[name], **given}
        if "height" in o:
            relief = picture(face / "layers" / f"{name}_n.png", size, "RGB") * 255 - 128
            slopes += relief[..., :2] / 127 * o["height"] * o.get("amount", 1.0)
            continue
        mask = picture((masks or {}).get(name) or face / "layers" / f"{name}.png", size)
        if detail is None:
            small = Image.fromarray((np.clip(lum, 0, 1) * 255).astype(np.uint8)).filter(ImageFilter.GaussianBlur(size / 400))
            detail = np.clip(lum / np.maximum(np.asarray(small).astype(np.float32) / 255, 0.05), 0.5, 1.6)[..., None]
        m = np.clip(mask * o["amount"], 0, 1)[..., None]
        paint = np.asarray(o["color"], np.float32)
        if name in ON_TONE:
            paint = paint * np.asarray(recipe.get("tone", (1, 1, 1)), np.float32)
        if "stain" in o:
            # Little of the broad differences stays, or the colour would fade where the lips of the picture end.
            import cv2

            broad = cv2.GaussianBlur(color, (0, 0), size / 300)
            usual = (color * mask[..., None] ** 2).sum((0, 1)) / max(float((mask**2).sum()), 1e-6)
            fine = np.clip(color / np.maximum(broad, 0.02), 0.4, 1.8) ** o["stain"]
            paint = paint * fine * np.clip(broad / np.maximum(usual, 0.02), 0.3, 1.5) ** 0.25
        else:
            paint = paint * detail
        color = color * (1 - m) + paint * m
        rough += mask * o["amount"] * o.get("rough", 0.0)
    if slopes.any():
        n = normal * 2 - 1
        n[..., :2] += slopes * n[..., 2:]
        n /= np.linalg.norm(n, axis=-1, keepdims=True)
        normal = n * 0.5 + 0.5
    return {"color": np.clip(color, 0, 1), "rough": np.clip(rough, 0.05, 1), "normal": np.clip(normal, 0, 1)}


def save(folder: Path, maps: dict) -> None:
    folder.mkdir(parents=True, exist_ok=True)
    for name, a in maps.items():
        c.save_picture(folder / f"face_{name}.png", (a * 255 + 0.5).astype(np.uint8))
