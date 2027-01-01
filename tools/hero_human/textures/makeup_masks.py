"""Paints the masks of two makeup layers: `python makeup_masks.py <female|male> <guides folder> <layers folder>`.

`foundation` covers the skin of the face up to the ears and down to the jaw. Its colour evens out spots and redness, and the pores stay.
`smoky_eye` runs around the whole eye. It is darkest at the roots of the lashes, wide on the upper lid and narrow below the eye.
"""
from __future__ import annotations

import sys
from pathlib import Path

import cv2
import numpy as np

from build_layers import LSIZE, dilate_gutter, rasterize_fields, smoothstep, symmetrize_main_island


def masks(gender: str, guides: Path) -> dict[str, np.ndarray]:
    f, lm = rasterize_fields(gender, guides)
    x, y, z, valid = np.abs(f["x"]), f["y"], f["z"], f["valid"]
    yy, xx = np.mgrid[0:LSIZE, 0:LSIZE].astype(np.float32) / LSIZE
    mouth = cv2.dilate(((f["mouth_sock"] > 0.05) & (xx > 0.84) & (yy < 0.12)).astype(np.uint8), np.ones((7, 7), np.uint8)) > 0
    face = valid & ~mouth
    skin = smoothstep(0.3, 0.8, f["skin_exterior"]) * face
    open_eye = smoothstep(0.35, 0.85, f["eye_sockets"])
    lips = smoothstep(0.15, 0.65, np.clip(f["upper_lip"] + f["lower_lip"], 0, 1) * face)
    ear_z = float(lm["ear_l"][2])
    foundation = skin * (1 - open_eye) * (1 - cv2.GaussianBlur(lips.astype(np.float32), (0, 0), 3))
    foundation *= 1 - smoothstep(0.02, 0.4, cv2.GaussianBlur(f["ears"], (0, 0), 6))
    # It fades out under the jaw, in front of the ears and above the forehead.
    foundation *= smoothstep(lm["chin_y"] - 32, lm["chin_y"] - 6, y) * smoothstep(ear_z + 2, ear_z + 34, z) * smoothstep(lm["forehead_top"] + 12, lm["forehead_top"] - 18, y)
    foundation = cv2.GaussianBlur(foundation.astype(np.float32), (0, 0), 4)

    hole = ((f["eye_sockets"] > 0.5) & face).astype(np.uint8)
    far = cv2.distanceTransform(1 - hole, cv2.DIST_L2, 5) * cv2.GaussianBlur(f["mm_per_px"], (0, 0), 6)
    eye_x, eye_y = abs(float(lm["eye_l"][0])), lm["eye_y"]
    # The outer corner carries more paint than the inner one.
    side = smoothstep(eye_x - 17, eye_x + 7, x)
    up = smoothstep(eye_y - 3, eye_y + 3, y)
    wide = up * (3.6 + 2.2 * side) + (1 - up) * (1.3 + 1.0 * side)
    soft = np.exp(-((far / wide) ** 2)) * (0.45 + 0.55 * side) * (0.62 + 0.38 * up)
    root = np.exp(-((far / 0.75) ** 2)) * (0.55 + 0.45 * side)
    smoky = np.maximum(soft, root) * skin * (1 - smoothstep(0.55, 0.95, f["eye_sockets"]))
    smoky = cv2.GaussianBlur(smoky.astype(np.float32), (0, 0), 1.6)
    return {n: dilate_gutter(symmetrize_main_island(np.clip(m, 0, 1), face), valid, iters=20) * ~mouth for n, m in (("foundation", foundation), ("smoky_eye", smoky))}


if __name__ == "__main__":
    for name, m in masks(sys.argv[1], Path(sys.argv[2])).items():
        cv2.imwrite(str(Path(sys.argv[3]) / f"{name}.png"), (m * 255 + 0.5).astype(np.uint8))
        print(name, f"{100 * (m > 0.02).mean():.1f}% of the picture")
