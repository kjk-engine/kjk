"""Check Astra's material labels (step 1.4) and split them into one mask per material.

A label image paints every region of a painted view in one flat colour from a
fixed palette (`PALETTE`). The background is transparent. This script checks
each label image against the painted view it labels.

- The label image is a square PNG with an alpha channel.
- Astra makes square images of 2000 by 2000 pixels. The painted views that the
  check compares against are the 2048 by 2048 copies that `outline_check.py`
  saves. A square label image of another size is scaled to the painted view's
  size with nearest-pixel sampling, so that no blended colours appear between
  two labels, and the report notes it. The masks then line up with the guides.
- Its outline overlaps the painted view's outline by at least 98%.
- At least 98% of its visible pixels are within `TOLERANCE` of a palette colour.
  Edge pixels that blend two colours are allowed up to that limit.

Each visible pixel is then given the nearest palette colour, and the script
writes one black-and-white mask per material that the view uses, named
`<label>-<material>.png`, beside a JSON report.

Usage:
    python label_check.py --pairs labels-front.png:front.png labels-left.png:left.png --out masks/
"""

from __future__ import annotations

import argparse
import json
import re
import sys
from pathlib import Path

import numpy as np
from PIL import Image

# The colours the brief gives Astra. The last three are for materials that
# Astra names itself, and its legend says which material each one means.
PALETTE = {
    "skin": (255, 0, 0),
    "hair": (128, 64, 0),
    "cloth": (0, 0, 255),
    "quilted-cloth": (0, 255, 255),
    "leather": (255, 128, 0),
    "metal": (160, 160, 160),
    "extra-1": (0, 255, 0),
    "extra-2": (255, 255, 0),
    "extra-3": (128, 0, 255),
}
TOLERANCE = 40.0
MIN_ON_PALETTE = 0.98
MIN_OVERLAP = 0.98


def opaque(image: Image.Image, name: str) -> tuple[np.ndarray, np.ndarray]:
    if image.mode != "RGBA":
        raise ValueError(f"{name} has no alpha channel (mode {image.mode})")
    pixels = np.asarray(image, dtype=np.float32)
    return pixels[..., :3], pixels[..., 3] >= 128


def check(label_path: Path, painted_path: Path, out: Path) -> dict:
    report: dict = {"label": str(label_path), "painted": str(painted_path), "problems": [], "notes": []}
    label_image = Image.open(label_path)
    painted_image = Image.open(painted_path)
    if label_image.format != "PNG":
        report["problems"].append("the label image is not a PNG file")
    if label_image.size != painted_image.size:
        width, height = label_image.size
        if width != height or painted_image.size[0] != painted_image.size[1]:
            report["problems"].append(f"the label image is {label_image.size}, the painted view is {painted_image.size}")
            return report
        label_image = label_image.resize(painted_image.size, Image.NEAREST)
        report["notes"].append(
            f"the label image is {width} by {height} pixels, so it was scaled to "
            f"{painted_image.size[0]} by {painted_image.size[1]} with nearest-pixel sampling"
        )
    colours, inside = opaque(label_image, label_path.name)
    _, painted_inside = opaque(painted_image, painted_path.name)
    union = np.logical_or(inside, painted_inside).sum()
    overlap = float(np.logical_and(inside, painted_inside).sum() / union) if union else 0.0
    report["overlap"] = round(overlap, 4)
    if overlap < MIN_OVERLAP:
        report["problems"].append(f"the outline overlaps the painted view by {overlap:.1%}, under {MIN_OVERLAP:.0%}")
    names = list(PALETTE)
    palette = np.array([PALETTE[name] for name in names], dtype=np.float32)
    visible = colours[inside]
    distance = np.linalg.norm(visible[:, None, :] - palette[None, :, :], axis=2)
    nearest = distance.argmin(axis=1)
    on_palette = float((distance.min(axis=1) <= TOLERANCE).mean()) if len(visible) else 0.0
    report["on_palette"] = round(on_palette, 4)
    if on_palette < MIN_ON_PALETTE:
        report["problems"].append(f"{on_palette:.1%} of the visible pixels are palette colours, under {MIN_ON_PALETTE:.0%}")
    share = {}
    index = np.full(inside.shape, -1, dtype=np.int32)
    index[inside] = nearest
    out.mkdir(parents=True, exist_ok=True)
    for number, name in enumerate(names):
        mask = index == number
        count = int(mask.sum())
        if count == 0:
            continue
        share[name] = round(count / max(int(inside.sum()), 1), 4)
        Image.fromarray((mask * 255).astype(np.uint8)).save(out / f"{label_path.stem}-{name}.png")
    report["share"] = share
    report["passed"] = not report["problems"]
    return report


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("--pairs", nargs="+", required=True, help="label.png:painted.png pairs")
    parser.add_argument("--out", required=True, help="the folder for the masks and labels.json")
    args = parser.parse_args()
    out = Path(args.out)
    reports = []
    for pair in args.pairs:
        # A colon that starts a Windows path, as in "C:/", does not split a pair.
        parts = re.split(r":(?![\\/])", pair, maxsplit=1)
        if len(parts) != 2:
            print(f"not a label:painted pair: {pair}", file=sys.stderr)
            return 2
        report = check(Path(parts[0]), Path(parts[1]), out)
        reports.append(report)
        verdict = "PASS" if report.get("passed") else "FAIL"
        print(f"{verdict} {parts[0]}: overlap {report.get('overlap', 0):.1%}, on palette {report.get('on_palette', 0):.1%}")
        for problem in report["problems"]:
            print(f"  {problem}")
        for note in report.get("notes", []):
            print(f"  note: {note}")
        for name, value in report.get("share", {}).items():
            print(f"  {name}: {value:.1%}")
    (out / "labels.json").write_text(json.dumps(reports, indent=2), encoding="utf-8")
    return 0 if all(r.get("passed") for r in reports) else 1


if __name__ == "__main__":
    sys.exit(main())
