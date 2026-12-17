"""One comparison sheet per candidate sculpt, for a blind choice by Astra (steps 2.2 and H2).

The sheet has up to four rows of tiles, and every row has one tile per camera.
- The reference row shows the approved paintings. A "-" in its list leaves that
  tile empty, for a camera that no painting covers.
- The flat row shows the candidate in its own colours with flat light.
- The clay row shows the candidate in plain grey under studio light.
- The detail row is optional. It shows a closer crop of the given pictures,
  for example the face, so that small shapes can be judged.

All pictures must be the same size, and pictures with an alpha channel are put
on a grey background. Every tile of the first three rows is cut with the same
box, which is the union of the visible pixels of all the pictures plus a
margin. That keeps the scale the same in every tile.

Usage:
    python -I choice_sheets.py --out send/result-A.png --title "Result A"
        --labels front three-quarter left back right
        --reference ref-000.png ref-045.png ref-090.png - -
        --flat a-000.png a-045.png a-090.png a-180.png a-270.png
        --clay a-clay-000.png a-clay-045.png a-clay-090.png a-clay-180.png a-clay-270.png
        [--detail a-000.png a-clay-000.png a-clay-090.png --detail-box 700 500 1350 1250]

--detail-box takes 4 numbers (left, top, right, bottom) for one box that every
detail picture shares, or 4 numbers for each detail picture.
        [--tile 560]
"""

from __future__ import annotations

import argparse
from pathlib import Path

from PIL import Image, ImageDraw, ImageFont

BAR = 44
BACKGROUND = (64, 64, 64)
MARGIN = 24


def load(path: str) -> Image.Image | None:
    if path == "-":
        return None
    image = Image.open(path).convert("RGBA")
    base = Image.new("RGBA", image.size, BACKGROUND + (255,))
    base.alpha_composite(image)
    base.info["alpha_box"] = image.getchannel("A").point(lambda v: 255 if v > 8 else 0).getbbox()
    return base


def union_box(images: list[Image.Image | None]) -> tuple[int, int, int, int]:
    boxes = [im.info["alpha_box"] for im in images if im is not None and im.info.get("alpha_box")]
    if not boxes:
        raise ValueError("no picture has visible pixels")
    left = min(b[0] for b in boxes) - MARGIN
    top = min(b[1] for b in boxes) - MARGIN
    right = max(b[2] for b in boxes) + MARGIN
    bottom = max(b[3] for b in boxes) + MARGIN
    size = max(right - left, bottom - top)
    cx, cy = (left + right) // 2, (top + bottom) // 2
    return cx - size // 2, cy - size // 2, cx - size // 2 + size, cy - size // 2 + size


def banner(width: int, text: str, font) -> Image.Image:
    bar = Image.new("RGB", (width, BAR), (0, 0, 0))
    ImageDraw.Draw(bar).text((12, 8), text, fill=(255, 255, 255), font=font)
    return bar


def row(images: list[Image.Image | None], labels: list[str], name: str, boxes, tile: int, font) -> Image.Image:
    strip = Image.new("RGB", (tile * len(images), tile + BAR), BACKGROUND)
    for i, (image, label, box) in enumerate(zip(images, labels, boxes)):
        strip.paste(banner(tile, f"{name}, {label}", font), (i * tile, 0))
        if image is None:
            ImageDraw.Draw(strip).text((i * tile + 20, BAR + tile // 2), "not painted", fill=(200, 200, 200), font=font)
            continue
        cut = Image.new("RGBA", (box[2] - box[0], box[3] - box[1]), BACKGROUND + (255,))
        cut.paste(image.crop(box), (0, 0))
        strip.paste(cut.convert("RGB").resize((tile, tile), Image.LANCZOS), (i * tile, BAR))
    return strip


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--out", required=True)
    parser.add_argument("--title", required=True)
    parser.add_argument("--labels", nargs="+", required=True)
    parser.add_argument("--reference", nargs="+", required=True)
    parser.add_argument("--flat", nargs="+", required=True)
    parser.add_argument("--clay", nargs="+", required=True)
    parser.add_argument("--detail", nargs="+", default=[])
    parser.add_argument("--detail-box", nargs="+", type=int)
    parser.add_argument("--detail-labels", nargs="+", default=[])
    parser.add_argument("--tile", type=int, default=560)
    args = parser.parse_args()
    count = len(args.labels)
    for name in ("reference", "flat", "clay"):
        if len(getattr(args, name)) != count:
            raise SystemExit(f"--{name} needs {count} pictures, one per label")
    try:
        font = ImageFont.truetype("arial.ttf", 26)
    except OSError:
        font = ImageFont.load_default()
    reference = [load(p) for p in args.reference]
    flat = [load(p) for p in args.flat]
    clay = [load(p) for p in args.clay]
    box = union_box(reference + flat + clay)
    boxes = [box] * count
    rows = [
        row(reference, args.labels, "painting", boxes, args.tile, font),
        row(flat, args.labels, f"{args.title} colour", boxes, args.tile, font),
        row(clay, args.labels, f"{args.title} grey", boxes, args.tile, font),
    ]
    if args.detail:
        if not args.detail_box:
            raise SystemExit("--detail needs --detail-box")
        detail = [load(p) for p in args.detail]
        numbers = args.detail_box
        if len(numbers) == 4:
            numbers = numbers * len(detail)
        if len(numbers) != 4 * len(detail):
            raise SystemExit("--detail-box needs 4 numbers, or 4 numbers for each detail picture")
        detail_boxes = [tuple(numbers[i:i + 4]) for i in range(0, len(numbers), 4)]
        labels = args.detail_labels or [Path(p).stem for p in args.detail]
        width = args.tile * count // len(detail)
        strip = row(detail, labels, f"{args.title} close", detail_boxes, width, font)
        rows.append(strip)
    sheet = Image.new("RGB", (max(r.width for r in rows), sum(r.height for r in rows)), BACKGROUND)
    y = 0
    for strip in rows:
        sheet.paste(strip, (0, y))
        y += strip.height
    out = Path(args.out)
    out.parent.mkdir(parents=True, exist_ok=True)
    sheet.save(out)
    print(f"[choice_sheets] {out} {sheet.size[0]}x{sheet.size[1]}")


if __name__ == "__main__":
    main()
