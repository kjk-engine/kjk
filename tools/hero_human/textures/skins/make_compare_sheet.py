"""Composes a side-by-side comparison sheet placing a new skin alongside chars/carth and chars/bastila.

Usage:
  python make_compare_sheet.py <skin_name> <skin_checks_dir> <out_path>
"""
from __future__ import annotations

import sys
from pathlib import Path

import cv2
import numpy as np

REF_CHECKS = Path(__file__).resolve().parents[4] / "tools/mpfb_mannequin/work_mpfb/hero/textures/_skin/checks"


def load_tile(path: Path, label: str, cell: int = 512) -> np.ndarray:
    if path.is_file():
        im = cv2.imread(str(path))
        if im is not None:
            thumb = cv2.resize(im, (cell, cell), interpolation=cv2.INTER_AREA)
        else:
            thumb = np.full((cell, cell, 3), 24, dtype=np.uint8)
    else:
        thumb = np.full((cell, cell, 3), 24, dtype=np.uint8)
    cv2.rectangle(thumb, (6, 6), (min(cell - 6, 12 + 11 * len(label)), 34), (16, 16, 16), -1)
    cv2.putText(thumb, label, (12, 27), cv2.FONT_HERSHEY_SIMPLEX, 0.60, (235, 235, 235), 1, cv2.LINE_AA)
    return thumb


def main() -> None:
    skin_name = sys.argv[1]
    skin_dir = Path(sys.argv[2]).resolve()
    out_path = Path(sys.argv[3]).resolve()
    cell = 512

    shots = [
        ("soft_front.png", "Soft Front"),
        ("hard_front.png", "Hard Front"),
        ("soft_cu_eyes.png", "Soft Eyes"),
        ("soft_cu_mouth.png", "Soft Mouth"),
        ("hard_cu_cheek.png", "Hard Cheek"),
    ]
    rows = []
    for title, folder in [
        (skin_name, skin_dir),
        ("carth", REF_CHECKS / "carth"),
        ("bastila", REF_CHECKS / "bastila"),
    ]:
        row = np.hstack([load_tile(folder / fn, f"{title}: {lbl}", cell) for fn, lbl in shots])
        rows.append(row)
    canvas = np.vstack(rows)
    out_path.parent.mkdir(parents=True, exist_ok=True)
    cv2.imwrite(str(out_path), canvas)
    print("Wrote comparison sheet:", out_path, flush=True)


if __name__ == "__main__":
    main()
