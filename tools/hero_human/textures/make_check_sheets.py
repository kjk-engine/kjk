"""Composes labeled contact sheets from Blender skin check renders, 4K skin maps, and 2K layers.

Usage:
  python make_check_sheets.py <tex_dir> <checks_dir>
"""
from __future__ import annotations

import sys
from pathlib import Path

import cv2
import numpy as np


def tile_grid(items: list[tuple[str, Path]], cols: int, cell: int = 512) -> np.ndarray | None:
    present = [(lbl, p) for lbl, p in items if p.is_file()]
    if not present:
        return None
    rows = (len(present) + cols - 1) // cols
    canvas = np.full((rows * cell, cols * cell, 3), 24, dtype=np.uint8)
    for i, (lbl, p) in enumerate(present):
        r, c_ = divmod(i, cols)
        im = cv2.imread(str(p), cv2.IMREAD_UNCHANGED)
        if im is None:
            continue
        if im.dtype == np.uint16:
            # Stretch 16-bit height visually around mid-gray so micro-pores are crisp in preview.
            f = (im.astype(np.float32) - 32768.0) * 6.0 + 32768.0
            im = np.clip(f / 256.0, 0, 255).astype(np.uint8)
        if im.ndim == 2:
            im = cv2.cvtColor(im, cv2.COLOR_GRAY2BGR)
        elif im.shape[2] == 4:
            im = im[:, :, :3]
        thumb = cv2.resize(im, (cell, cell), interpolation=cv2.INTER_AREA)
        cv2.rectangle(thumb, (6, 6), (min(cell - 6, 12 + 11 * len(lbl)), 34), (16, 16, 16), -1)
        cv2.putText(thumb, lbl, (12, 27), cv2.FONT_HERSHEY_SIMPLEX, 0.62, (235, 235, 235), 1, cv2.LINE_AA)
        canvas[r * cell : (r + 1) * cell, c_ * cell : (c_ + 1) * cell] = thumb
    return canvas


def main() -> None:
    tex_dir = Path(sys.argv[1]).resolve()
    checks_dir = Path(sys.argv[2]).resolve()
    checks_dir.mkdir(parents=True, exist_ok=True)

    soft = tile_grid(
        [
            ("Soft Front", checks_dir / "soft_front.png"),
            ("Soft Left 45", checks_dir / "soft_left45.png"),
            ("Soft Right 45", checks_dir / "soft_right45.png"),
            ("Soft Left 90", checks_dir / "soft_left90.png"),
            ("Soft Below", checks_dir / "soft_below.png"),
            ("Soft Back", checks_dir / "soft_back.png"),
        ],
        cols=3,
        cell=512,
    )
    if soft is not None:
        cv2.imwrite(str(checks_dir / "sheet_soft.png"), soft)

    hard = tile_grid(
        [
            ("Hard Front", checks_dir / "hard_front.png"),
            ("Hard Left 45", checks_dir / "hard_left45.png"),
            ("Hard Right 45", checks_dir / "hard_right45.png"),
            ("Hard Left 90", checks_dir / "hard_left90.png"),
        ],
        cols=2,
        cell=640,
    )
    if hard is not None:
        cv2.imwrite(str(checks_dir / "sheet_hard.png"), hard)

    closeups = tile_grid(
        [
            ("Hard Eyes", checks_dir / "hard_cu_eyes.png"),
            ("Hard Mouth", checks_dir / "hard_cu_mouth.png"),
            ("Hard Nose", checks_dir / "hard_cu_nose.png"),
            ("Hard Cheek", checks_dir / "hard_cu_cheek.png"),
            ("Hard Ear", checks_dir / "hard_cu_ear.png"),
            ("Soft Eyes", checks_dir / "soft_cu_eyes.png"),
            ("Soft Mouth", checks_dir / "soft_cu_mouth.png"),
            ("Soft Nose", checks_dir / "soft_cu_nose.png"),
        ],
        cols=4,
        cell=512,
    )
    if closeups is not None:
        cv2.imwrite(str(checks_dir / "sheet_closeups.png"), closeups)

    maps = tile_grid(
        [
            ("face_color", tex_dir / "face_color.png"),
            ("face_normal", tex_dir / "face_normal.png"),
            ("face_height (6x)", tex_dir / "face_height.png"),
            ("face_rough", tex_dir / "face_rough.png"),
            ("face_cavity", tex_dir / "face_cavity.png"),
            ("face_thin", tex_dir / "face_thin.png"),
        ],
        cols=3,
        cell=512,
    )
    if maps is not None:
        cv2.imwrite(str(checks_dir / "sheet_maps.png"), maps)

    layer_names = [
        "freckles", "moles", "redness", "blush", "lipstick", "eyeshadow", "eyeliner",
        "eye_socket_dark", "stubble", "scalp_hair", "wrinkles_forehead", "wrinkles_eyes",
        "wrinkles_mouth", "scar_brow",
    ]
    layers = tile_grid([(n, tex_dir / "layers" / f"{n}.png") for n in layer_names], cols=5, cell=384)
    if layers is not None:
        cv2.imwrite(str(checks_dir / "sheet_layers.png"), layers)

    # Optional side-by-side comparison sheet with original 2003 game views (and optional target reference).
    if len(sys.argv) >= 4:
        orig_dir = Path(sys.argv[3]).resolve()
        extra_ref = Path(sys.argv[4]).resolve() if len(sys.argv) >= 5 else None
        items = [
            ("Orig Front", orig_dir / "view0.png"),
            ("Orig Left 45", orig_dir / "view2.png"),
            ("Orig Right 45", orig_dir / "view1.png"),
            ("Orig Left 90", orig_dir / "view4.png"),
        ]
        row2 = [
            ("Remaster Front", checks_dir / "soft_front.png"),
            ("Remaster Left 45", checks_dir / "soft_left45.png"),
            ("Remaster Right 45", checks_dir / "soft_right45.png"),
            ("Remaster Left 90", checks_dir / "soft_left90.png"),
        ]
        if extra_ref is not None and extra_ref.is_file():
            items.append(("Target Ref", extra_ref))
            row2.append(("Remaster Hard Front", checks_dir / "hard_front.png"))
        cols = len(items)
        comp = tile_grid(items + row2, cols=cols, cell=512)
        if comp is not None:
            cv2.imwrite(str(checks_dir / "compare_original.png"), comp)

    print("Composed check sheets in", checks_dir, flush=True)


if __name__ == "__main__":
    main()
