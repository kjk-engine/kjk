"""Check that a painted view keeps the outline of its pose guide (steps 0.6 and 1.3).

The painter, Astra, paints over a pose guide and returns a PNG with a
transparent background. The painted figure must keep the guide's exact pose
and outline. This script compares the painted image's alpha channel with the
guide's silhouette mask.

- The overlap is the area that both cover, divided by the area that either
  covers. A view passes when the overlap is at least 95%.
- The script also reports the share of the guide's silhouette that the paint
  leaves uncovered, and the share of the paint that falls outside the
  silhouette, so that a failure says which way the outline moved.
- It checks the format too. The image must be a square PNG with an alpha
  channel, and with a transparent background in all four corners.
- Astra makes square images of 2000 by 2000 pixels, while the guides are 2048
  by 2048 pixels. A square image of another size is scaled to the guide's size
  before the comparison, and the report notes it. The scaled copy is saved
  beside the painting as `<name>-<size>.png`, for example `front-2048.png`.
  The later steps use that copy, so that it lines up with the guide and its
  camera. An image that is not square fails.

Usage:
    python outline_check.py painted.png guide-mask.png [--json report.json] [--diff diff.png]
    python outline_check.py --pairs painted-000.png:body-000-mask.png painted-090.png:body-090-mask.png ...
"""

from __future__ import annotations

import argparse
import re
import json
import sys
from pathlib import Path

import numpy as np
from PIL import Image

PASS_OVERLAP = 0.95
# Alpha above this counts as painted. Soft edges below it count as background.
ALPHA_CUT = 128


def check(painted_path: Path, mask_path: Path, diff_path: Path | None = None) -> dict:
    report = {"painted": str(painted_path), "mask": str(mask_path), "problems": [], "notes": []}
    painted = Image.open(painted_path)
    mask_image = Image.open(mask_path).convert("L")
    report["format"] = painted.format
    report["mode"] = painted.mode
    report["size"] = list(painted.size)
    if painted.format != "PNG":
        report["problems"].append(f"the file is {painted.format}, not PNG")
    has_alpha = painted.mode in ("RGBA", "LA") or (painted.mode == "P" and "transparency" in painted.info)
    if not has_alpha:
        report["problems"].append("the image has no alpha channel, so its background is not transparent")
        report["passed"] = False
        return report
    if painted.size != mask_image.size:
        width, height = painted.size
        if width != height:
            report["problems"].append(f"the image is {width} by {height} pixels, so it is not square")
            report["passed"] = False
            return report
        # Pillow scales RGBA images with premultiplied alpha, so the soft
        # edge keeps its colour.
        painted = painted.convert("RGBA").resize(mask_image.size, Image.LANCZOS)
        fitted = painted_path.with_name(f"{painted_path.stem}-{mask_image.size[0]}.png")
        painted.save(fitted)
        report["fitted"] = str(fitted)
        report["notes"].append(
            f"the image is {width} by {height} pixels, so it was scaled to {mask_image.size[0]} by "
            f"{mask_image.size[1]} and saved as {fitted.name}"
        )
    alpha = np.asarray(painted.convert("RGBA"))[..., 3]
    corners = [alpha[0, 0], alpha[0, -1], alpha[-1, 0], alpha[-1, -1]]
    if max(corners) >= ALPHA_CUT:
        report["problems"].append("at least one corner of the image is not transparent")
    paint = alpha >= ALPHA_CUT
    guide = np.asarray(mask_image) >= 128
    both = np.logical_and(paint, guide).sum()
    either = np.logical_or(paint, guide).sum()
    overlap = float(both / either) if either else 0.0
    report["overlap"] = round(overlap, 4)
    report["silhouette_left_bare"] = round(float(np.logical_and(guide, ~paint).sum() / max(guide.sum(), 1)), 4)
    report["paint_outside_silhouette"] = round(float(np.logical_and(paint, ~guide).sum() / max(paint.sum(), 1)), 4)
    if overlap < PASS_OVERLAP:
        report["problems"].append(f"the outline overlaps the guide's by {overlap:.1%}, under {PASS_OVERLAP:.0%}")
    report["passed"] = not report["problems"]
    if diff_path is not None:
        # Grey where both agree, red where the paint leaves the silhouette bare,
        # blue where the paint spills outside it.
        out = np.zeros(guide.shape + (3,), dtype=np.uint8)
        out[np.logical_and(paint, guide)] = (160, 160, 160)
        out[np.logical_and(guide, ~paint)] = (230, 40, 40)
        out[np.logical_and(paint, ~guide)] = (40, 90, 230)
        Image.fromarray(out).save(diff_path)
        report["diff"] = str(diff_path)
    return report


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("painted", nargs="?")
    parser.add_argument("mask", nargs="?")
    parser.add_argument("--pairs", nargs="*", help="painted:mask pairs")
    parser.add_argument("--json")
    parser.add_argument("--diff", help="one pair: where to write a picture of where the outlines differ")
    args = parser.parse_args()
    # A colon that starts a Windows path, as in "C:/", does not split a pair.
    pairs = [tuple(re.split(r":(?![\\/])", p, maxsplit=1)) for p in args.pairs or []]
    if args.painted and args.mask:
        pairs.append((args.painted, args.mask))
    if not pairs:
        parser.error("give a painted image and its mask, or --pairs")
    reports = []
    for painted, mask in pairs:
        diff = Path(args.diff) if args.diff and len(pairs) == 1 else Path(painted).with_name(Path(painted).stem + "-outline.png")
        report = check(Path(painted), Path(mask), diff)
        reports.append(report)
        verdict = "PASS" if report["passed"] else "FAIL"
        print(f"{verdict} {painted}: overlap {report.get('overlap', 0):.1%}")
        for problem in report["problems"]:
            print(f"    {problem}")
        for note in report.get("notes", []):
            print(f"    note: {note}")
    if args.json:
        Path(args.json).write_text(json.dumps(reports, indent=2), encoding="utf-8")
    return 0 if all(r["passed"] for r in reports) else 1


if __name__ == "__main__":
    sys.exit(main())
