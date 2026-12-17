"""Before and after sheets of a character's picture sets, for a review (step A8).

Each tile puts the picture from the "before" folder above the picture with the
same name from the "after" folder. Each picture is cropped to the character
first. The sheets are PNG files, one per set, and the motion set is split over
two sheets of 12 tiles each.

The face poses of the head (step H5) come from kjk's model viewer, which draws
the head alone on black. With `--poses`, each pose becomes one row: the
original from the front and from the front left, then the new head from the
same two directions. Each pair of pictures is cropped to the box that holds
the head in both, and three poses go on each sheet, `faces-1.png`,
`faces-2.png` and so on.

Usage:
    python compare_sheets.py --before pictures/before --after pictures/after-a --out astra/A8-body-review/send
        [--sets turntable closeups classic torso motion]
    python compare_sheets.py --before pictures/before-h --after pictures/after-h --out pictures/sheets-h --sets
        --poses talk-open laugh-jaw laugh-lids talk-blink eye-turn listen
"""

from __future__ import annotations

import argparse
from pathlib import Path

from PIL import Image, ImageDraw, ImageFont

# Each set's crop box in a 1920 by 1080 picture, and the scale of each tile.
CROPS = {
    "turntable": ((700, 120, 1220, 980), 1.0),
    "classic": ((700, 120, 1220, 980), 1.0),
    "closeups": ((380, 0, 1220, 1080), 0.6),
    "torso": ((560, 0, 1260, 1080), 0.7),
    "motion": ((520, 0, 1400, 1080), 0.5),
}
ANGLES = {
    "000": "front", "045": "front left", "090": "left", "135": "back left",
    "180": "back", "225": "back right", "270": "right", "315": "front right",
}
BAR = 40
# The face pose sheets: the two directions, the height of each picture, the poses on one sheet, and the
# brightness above which a pixel belongs to the head rather than the black background.
POSE_ANGLES = ("000", "045")
POSE_HEIGHT = 420
POSES_PER_SHEET = 3
POSE_BACKGROUND = 12


def banner(width: int, text: str, font) -> Image.Image:
    bar = Image.new("RGB", (width, BAR), (0, 0, 0))
    ImageDraw.Draw(bar).text((10, 5), text, fill=(255, 255, 255), font=font)
    return bar


def sheet(path: Path, pairs: list[tuple[str, Path, Path]], crop: tuple, scale: float, columns: int, font) -> None:
    tiles = []
    for title, before, after in pairs:
        b = Image.open(before).convert("RGB").crop(crop)
        a = Image.open(after).convert("RGB").crop(crop)
        size = (int(b.width * scale), int(b.height * scale))
        b, a = b.resize(size), a.resize(size)
        tile = Image.new("RGB", (size[0], size[1] * 2 + BAR * 2), (30, 30, 30))
        tile.paste(banner(size[0], f"{title} original", font), (0, 0))
        tile.paste(b, (0, BAR))
        tile.paste(banner(size[0], f"{title} new", font), (0, size[1] + BAR))
        tile.paste(a, (0, size[1] + BAR * 2))
        tiles.append(tile)
    width, height = tiles[0].size
    columns = min(columns, len(tiles))
    rows = (len(tiles) + columns - 1) // columns
    out = Image.new("RGB", (width * columns, height * rows), (30, 30, 30))
    for i, tile in enumerate(tiles):
        out.paste(tile, ((i % columns) * width, (i // columns) * height))
    out.save(path)
    print(f"{path.name}: {len(tiles)} tiles, {out.width} by {out.height} pixels")


def head_box(*pictures: Image.Image) -> tuple[int, int, int, int]:
    """The box that holds every pixel brighter than the background in all the pictures."""
    boxes = [p.convert("L").point(lambda v: 255 if v > POSE_BACKGROUND else 0).getbbox() for p in pictures]
    boxes = [b for b in boxes if b]
    return (min(b[0] for b in boxes), min(b[1] for b in boxes), max(b[2] for b in boxes), max(b[3] for b in boxes))


def pose_sheets(before: Path, after: Path, out: Path, poses: list[str], font) -> None:
    small = ImageFont.load_default(size=20)
    rows = []
    for pose in poses:
        cells = []
        for label, folder in (("original", before), ("new", after)):
            for angle in POSE_ANGLES:
                cells.append((f"{label}, {ANGLES[angle]}", Image.open(folder / pose / f"{pose}-{angle}.png").convert("RGB")))
        box = head_box(*(c[1] for c in cells))
        tiles = []
        for title, picture in cells:
            crop = picture.crop(box)
            crop = crop.resize((int(crop.width * POSE_HEIGHT / crop.height), POSE_HEIGHT))
            tile = Image.new("RGB", (crop.width, POSE_HEIGHT + BAR), (30, 30, 30))
            tile.paste(banner(crop.width, title, small), (0, 0))
            tile.paste(crop, (0, BAR))
            tiles.append(tile)
        width = sum(t.width for t in tiles)
        row = Image.new("RGB", (width, POSE_HEIGHT + BAR * 2), (30, 30, 30))
        row.paste(banner(width, pose, font), (0, 0))
        x = 0
        for tile in tiles:
            row.paste(tile, (x, BAR))
            x += tile.width
        rows.append(row)
    for start in range(0, len(rows), POSES_PER_SHEET):
        group = rows[start:start + POSES_PER_SHEET]
        page = Image.new("RGB", (max(r.width for r in group), sum(r.height for r in group)), (30, 30, 30))
        y = 0
        for row in group:
            page.paste(row, (0, y))
            y += row.height
        path = out / f"faces-{start // POSES_PER_SHEET + 1}.png"
        page.save(path)
        print(f"{path.name}: {len(group)} poses, {page.width} by {page.height} pixels")


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--before", required=True)
    parser.add_argument("--after", required=True)
    parser.add_argument("--out", required=True)
    parser.add_argument("--sets", nargs="*", default=list(CROPS))
    parser.add_argument("--poses", nargs="*", default=[], help="face pose folders of the head, for step H5")
    args = parser.parse_args()
    before, after, out = Path(args.before), Path(args.after), Path(args.out)
    out.mkdir(parents=True, exist_ok=True)
    font = ImageFont.load_default(size=28)
    for name in args.sets:
        crop, scale = CROPS[name]
        if name == "motion":
            files = sorted((after / "motion").glob("motion-*.png"))
            pairs = [(f.stem.replace("motion-", ""), before / "motion" / f.name, f) for f in files]
            half = (len(pairs) + 1) // 2
            sheet(out / "motion-1.png", pairs[:half], crop, scale, 6, font)
            sheet(out / "motion-2.png", pairs[half:], crop, scale, 6, font)
            continue
        pairs = [(ANGLES[a], before / name / f"{name}-{a}.png", after / name / f"{name}-{a}.png") for a in ANGLES]
        sheet(out / f"{name}.png", pairs, crop, scale, 4, font)
    if args.poses:
        pose_sheets(before, after, out, args.poses, font)


if __name__ == "__main__":
    main()
