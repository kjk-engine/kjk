"""Step A4b: paint the baked maps so that they match the original's colours.

The bake of step A4 copies the colours of the sculpt. The sculpt's cloth is
brighter, yellower and more even than the original texture, and its leather
is redder. The design list that the owner approved takes its colours from the
original texture, so this step brings the broad colours of the bake back to
the original's, and keeps the sculpt's fine detail. It reads the two guide
maps and the surface map that `game_bake.py` draws.

The script does six things.

1. It matches the broad colours. It blurs the baked colour and the original
   colour laid onto the new sheet (`<texture>_orig.png`). The ratio of the
   two blurred colours, in linear light and for each of red, green and
   blue, gives a gain for each texel. The baked colour is multiplied by that
   gain. A stripe or a stud keeps its contrast with the cloth around it, and
   the cloth takes the original's colour. The gain is held between 0.25 and
   3.

   The blur is done on the body, not on the texture sheet, and it only
   mixes texels of a similar colour in the sculpt. The script reads each
   texel's position on the body from `<texture>_surface.npz`. It gives each
   texel two tone numbers from its baked colour. The first is its
   brightness, and the second is how much redder than green it is, both on
   a log scale. The colours are added into a grid with five axes. Three
   axes are the position, in cells of 1.5 cm. Two axes are the tone
   numbers, in steps of 0.6. The grid is blurred with three passes of a box
   3 cells wide along every axis, and the blurred colours are read back at
   each texel's position and tone. The blur is about 4 cm wide on the body.

   The torso and both arms share one grid, and each other mesh has its own
   grid. A seam between two texture islands gets the same gain on both
   sides. The cloth, the leather, the dark burgundy and the pale stitching
   each take their gain from their own kind, so a light area in the
   original cannot spill across the edge of a different material in the
   sculpt. The first version blurred each texture island on its own, about
   1.2 cm wide, and that left sharp lines in the colour. One line crossed
   each shoulder cap where the light back panel of the original texture
   ends.
2. It cleans the hems of the short over-sleeves. In the original, the dark
   over-sleeve runs down to the line where the torso mesh meets the arm
   mesh, so its hem stays clean when the arm moves. The sculpt's hem sits
   5 to 8 mm higher, and the bake left a ring of orange cloth on the torso
   side of that line. Below the armpits it also left dark streaks on the
   orange cloth. When the arm rises, these texels stretch and show as orange
   gaps and dark streaks. The script looks at every texel within 2.5 cm of
   the line between the torso and the arms. It calls a texel dark if its
   lightly blurred brightness is below 0.06 in linear light, in both the
   painted colour and the original colour. Where the two disagree, the
   texel takes the colour that the painted texels of the right kind have
   nearby, blurred over about 5 mm. Where no such texel is near, it takes
   the original colour. The edge of each change is softened over about
   2 px.
3. It paints the flap linings plain dark leather, `#130605`, as the design
   list asks. The sculpt has the outer design on both faces of some flaps,
   and the bake copied it onto the linings. The lining keeps a little of its
   baked grain as light and dark, its normal map is made flat, and its
   roughness is 0.6.
4. It gives the boot soles the original texture's colours, with the ochre
   rectangle under the heel. The sculpt's soles are plain black.
5. It softens the cavity in the blue channel of the `_rm` map. kjk
   multiplies all diffuse light by the cavity, so a baked value of 0.25 shows
   as a black patch. The game's own lighting already darkens large hollows
   such as the armpits. The cavity is first raised to at least 0.5, and then
   only 60% of its darkening is kept, so no texel is darker than 0.7.
6. It grows every map outward again by 16 pixels from the covered texels,
   because the painted texels changed.

Usage:
    python game_paint.py --bake <folder with the maps of step A4> --out <folder> [--texture p_bastilabb01]
"""

from __future__ import annotations

import argparse
import json
import time
from pathlib import Path

import numpy as np
from PIL import Image

FLAG_LINING, FLAG_SOLE, FLAG_FLAP, FLAG_HAND = 1, 2, 4, 8
PASSES = 3
CELL = 0.015
TONE_STEP = 0.6
RADIUS = 1
GUIDE_BLUR = 8
SHARED = ("torso", "ArmL", "ArmR")
CHUNK = 1 << 20
GAIN_LOW, GAIN_HIGH = 0.25, 3.0
LINING = (0x13, 0x06, 0x05)
LINING_GRAIN = 0.6
LINING_ROUGHNESS = 0.6
CAVITY_FLOOR = 0.5
CAVITY_KEEP = 0.6
GROW = 16
HEM_REACH = 0.025
HEM_CELL = 0.005
HEM_DARK = 0.06
HEM_FILL = 12
HEM_FEATHER = 2
LUMINANCE = np.array([0.2126, 0.7152, 0.0722], dtype=np.float32)


def to_linear(c: np.ndarray) -> np.ndarray:
    return np.where(c <= 0.04045, c / 12.92, ((c + 0.055) / 1.055) ** 2.4)


def to_srgb(c: np.ndarray) -> np.ndarray:
    c = np.clip(c, 0.0, 1.0)
    return np.where(c <= 0.0031308, c * 12.92, 1.055 * c ** (1 / 2.4) - 0.055)


def box(a: np.ndarray, r: int, axis: int) -> np.ndarray:
    """A box blur of radius r along one axis, with the edges held."""
    pad = [(0, 0)] * a.ndim
    pad[axis] = (r + 1, r)
    s = np.cumsum(np.pad(a, pad, mode="edge"), axis=axis, dtype=np.float64)
    n = a.shape[axis]
    hi = np.take(s, np.arange(2 * r + 1, 2 * r + 1 + n), axis=axis)
    lo = np.take(s, np.arange(0, n), axis=axis)
    return ((hi - lo) / (2 * r + 1)).astype(np.float32)


def blur(a: np.ndarray, r: int) -> np.ndarray:
    for _ in range(PASSES):
        a = box(box(a, r, 0), r, 1)
    return a


def masked_blur(values: np.ndarray, mask: np.ndarray, r: int) -> np.ndarray:
    """The blur of `values` over the texels in `mask` only."""
    m = mask.astype(np.float32)
    weight = blur(m, r)
    out = blur(values * m[..., None], r) / np.maximum(weight, 1e-6)[..., None]
    return out


def blur_grid(grid: np.ndarray) -> np.ndarray:
    """Three passes of a box blur along every axis of a grid."""
    for _ in range(PASSES):
        for axis in range(grid.ndim):
            grid = box(grid, RADIUS, axis)
    return grid


def tone(linear: np.ndarray) -> np.ndarray:
    """Two tone numbers for each colour: log brightness, and log red over green."""
    logs = np.log(linear + 0.005)
    return np.stack([logs.mean(axis=1), logs[:, 0] - logs[:, 1]], axis=1)


def read_grid(grids: list, dims: np.ndarray, u: np.ndarray) -> list:
    """Read several grids at fractional cell coordinates u (N, axes), multilinearly."""
    axes = len(dims)
    strides = np.array([int(np.prod(dims[i + 1:])) for i in range(axes)], dtype=np.int64)
    v = u - 0.5
    base = np.clip(np.floor(v).astype(np.int64), 0, dims - 2)
    f = np.clip(v - base, 0.0, 1.0).astype(np.float32)
    first = base @ strides
    flat = [g.reshape(-1) for g in grids]
    out = [np.zeros(len(u), dtype=np.float32) for _ in grids]
    for corner in range(1 << axes):
        step = np.array([(corner >> (axes - 1 - i)) & 1 for i in range(axes)])
        w = np.prod(np.where(step[None, :] == 1, f, 1.0 - f), axis=1)
        index = first + int(step @ strides)
        for o, g in zip(out, flat):
            o += w * g[index]
    return out


def body_gain(new: np.ndarray, old: np.ndarray, guide: np.ndarray, source: np.ndarray,
              target: np.ndarray, surface) -> tuple[np.ndarray, list]:
    """The gain old/new for each texel in `target`, from a blur on the body.

    The sums come from the texels in `source`. A texel's place in the grid is
    its position on the body and the tone of its colour in `guide`, which is
    `new` slightly blurred. Meshes named in SHARED share one grid, and every
    other mesh has a grid of its own.
    """
    position = surface["position"]
    mesh = surface["mesh"]
    names = [str(n) for n in surface["names"]]
    shared = [names.index(n) for n in SHARED if n in names]
    groups = [shared] + [[i] for i in range(len(names)) if i not in shared]
    gain = np.ones_like(new)
    report = []
    scale = np.array([CELL] * 3 + [TONE_STEP] * 2, dtype=np.float32)
    for members in groups:
        here = np.isin(mesh, members)
        use, put = source & here, target & here
        if use.sum() < 16 or not put.any():
            continue
        place = np.concatenate([position[use].astype(np.float32), tone(guide[use])], axis=1)
        lo = place.min(axis=0)
        dims = np.maximum(np.ceil((place.max(axis=0) - lo) / scale).astype(np.int64) + 1, 2)
        cells = np.ravel_multi_index(np.floor((place - lo) / scale).astype(np.int64).T, dims)
        del place
        size = int(np.prod(dims))
        grids = [blur_grid(np.bincount(cells, minlength=size).astype(np.float32).reshape(dims))]
        for values in (new[use], old[use]):
            for c in range(3):
                grids.append(blur_grid(np.bincount(cells, values[:, c], size)
                                       .astype(np.float32).reshape(dims)))
        rows, cols = np.nonzero(put)
        for start in range(0, len(rows), CHUNK):
            r, c = rows[start:start + CHUNK], cols[start:start + CHUNK]
            u = np.concatenate([position[r, c].astype(np.float32), tone(guide[r, c])], axis=1)
            count, *sums = read_grid(grids, dims, (u - lo) / scale)
            eps = 1e-4 * count + 1e-12
            for ch in range(3):
                g = (sums[3 + ch] + eps) / (sums[ch] + eps)
                gain[r, c, ch] = np.clip(g, GAIN_LOW, GAIN_HIGH)
        report.append({
            "meshes": [names[i] for i in members],
            "grid": [int(d) for d in dims],
            "texels": int(put.sum()),
            "mean_gain_rgb": [round(float(g), 3) for g in gain[put].mean(axis=0)],
        })
    return gain, report


def near(position: np.ndarray, here: np.ndarray, other: np.ndarray, reach: float) -> np.ndarray:
    """True for the texels in `here` that lie within `reach` of a texel in `other`."""
    mine = position[here].astype(np.float32)
    theirs = position[other].astype(np.float32)
    lo = np.minimum(mine.min(axis=0), theirs.min(axis=0)) - reach
    hi = np.maximum(mine.max(axis=0), theirs.max(axis=0)) + reach
    dims = np.ceil((hi - lo) / HEM_CELL).astype(np.int64) + 1
    grid = np.zeros(int(np.prod(dims)), dtype=np.float32)
    grid[np.ravel_multi_index(np.floor((theirs - lo) / HEM_CELL).astype(np.int64).T, dims)] = 1.0
    grid = grid.reshape(dims)
    for axis in range(3):
        grid = box(grid, int(round(reach / HEM_CELL)), axis)
    cells = np.ravel_multi_index(np.floor((mine - lo) / HEM_CELL).astype(np.int64).T, dims)
    out = np.zeros(here.shape, dtype=bool)
    out[here] = grid.reshape(-1)[cells] > 1e-6
    return out


def clean_hems(painted: np.ndarray, orig: np.ndarray, has_orig: np.ndarray,
               matched: np.ndarray, surface) -> tuple[np.ndarray, dict]:
    """Move the over-sleeve hems to the line between the torso and the arms."""
    mesh, position = surface["mesh"], surface["position"]
    names = [str(n) for n in surface["names"]]
    if "torso" not in names:
        return painted, {}
    torso = matched & (mesh == names.index("torso"))
    arms = matched & np.isin(mesh, [names.index(n) for n in ("ArmL", "ArmR") if n in names])
    if not arms.any():
        return painted, {}
    band = (near(position, torso, arms, HEM_REACH) | near(position, arms, torso, HEM_REACH)) & has_orig
    dark_new = masked_blur(painted, matched, 3) @ LUMINANCE < HEM_DARK
    dark_old = masked_blur(orig, matched & has_orig, 3) @ LUMINANCE < HEM_DARK
    wrong = band & (dark_new != dark_old)
    target = painted.copy()
    for want_dark in (True, False):
        kind = band & (dark_old == want_dark)
        good = (kind & (dark_new == want_dark)).astype(np.float32)
        weight = blur(good, HEM_FILL)
        fill = blur(painted * good[..., None], HEM_FILL) / np.maximum(weight, 1e-6)[..., None]
        colour = np.where((weight > 0.05)[..., None], fill, orig)
        target[kind] = colour[kind]
    mix = np.clip(blur(wrong.astype(np.float32), HEM_FEATHER) * 2.0, 0.0, 1.0)
    mix[wrong] = 1.0
    mix[~band] = 0.0
    painted = painted + (target - painted) * mix[..., None]
    return painted, {
        "band_texels": int(band.sum()),
        "orange_made_dark": int((wrong & dark_old).sum()),
        "dark_made_orange": int((wrong & ~dark_old).sum()),
    }


def grow(rgb: np.ndarray, known: np.ndarray, rounds: int) -> np.ndarray:
    """Spread the known texels outward into the unknown ones."""
    rgb = rgb.copy()
    known = known.copy()
    for _ in range(rounds):
        total = np.zeros_like(rgb)
        hits = np.zeros(known.shape, dtype=np.float32)
        for dy, dx in ((1, 0), (-1, 0), (0, 1), (0, -1), (1, 1), (1, -1), (-1, 1), (-1, -1)):
            k = np.roll(np.roll(known, dy, 0), dx, 1)
            total += np.roll(np.roll(rgb, dy, 0), dx, 1) * k[..., None]
            hits += k
        fill = ~known & (hits > 0)
        rgb[fill] = total[fill] / hits[fill, None]
        known |= fill
    return rgb


def load(path: Path) -> np.ndarray:
    return np.asarray(Image.open(path).convert("RGBA")).astype(np.float32) / 255.0


def save(path: Path, rgba: np.ndarray) -> None:
    Image.fromarray(np.clip(np.round(rgba * 255.0), 0, 255).astype(np.uint8), "RGBA").save(path)


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--bake", required=True)
    parser.add_argument("--out", required=True)
    parser.add_argument("--texture", default="p_bastilabb01")
    args = parser.parse_args()
    bake, out, stem = Path(args.bake), Path(args.out), args.texture
    out.mkdir(parents=True, exist_ok=True)
    started = time.time()
    colour = load(bake / f"{stem}.png")
    normal = load(bake / f"{stem}_n.png")
    rm = load(bake / f"{stem}_rm.png")
    orig = load(bake / f"{stem}_orig.png")
    ids = np.asarray(Image.open(bake / f"{stem}_ids.png").convert("RGBA")).astype(np.int64)
    surface = dict(np.load(bake / f"{stem}_surface.npz"))
    covered = ids[..., 3] > 0
    flags = ids[..., 1]
    lining = covered & ((flags & FLAG_LINING) > 0)
    sole = covered & ((flags & FLAG_SOLE) > 0)
    has_orig = orig[..., 3] > 0.5

    linear = to_linear(colour[..., :3])
    orig_linear = to_linear(orig[..., :3])
    painted = linear.copy()
    report: dict = {}

    # 1. Broad colours, from a blur on the body.
    matched = covered & ~lining & (surface["mesh"] != 255)
    source = matched & has_orig
    guide = masked_blur(linear, matched, GUIDE_BLUR)
    gain, report["grids"] = body_gain(linear, orig_linear, guide, source, matched, surface)
    del guide
    painted[matched] = linear[matched] * gain[matched]

    # 2. The over-sleeve hems.
    painted, report["hems"] = clean_hems(painted, orig_linear, has_orig, matched, surface)

    # 3. Linings.
    luminance = linear @ np.array([0.2126, 0.7152, 0.0722], dtype=np.float32)
    local = masked_blur(luminance[..., None], lining, 6)[..., 0]
    grain = np.clip(1.0 + LINING_GRAIN * (luminance / np.maximum(local, 1e-4) - 1.0), 0.6, 1.4)
    base = to_linear(np.array(LINING, dtype=np.float32) / 255.0)
    painted[lining] = base[None, :] * grain[lining][:, None]
    normal[lining, 0] = 0.5
    normal[lining, 1] = 0.5
    normal[lining, 2] = 1.0
    rm[lining, 0] = LINING_ROUGHNESS
    rm[lining, 1] = 0.0

    # 4. Soles.
    keep = sole & has_orig
    painted[keep] = orig_linear[keep]

    # 5. A softer cavity.
    rm[..., 2] = 1.0 - CAVITY_KEEP * (1.0 - np.maximum(rm[..., 2], CAVITY_FLOOR))

    # 6. Grow the maps again from the covered texels.
    result = colour.copy()
    result[..., :3] = grow(to_srgb(painted), covered, GROW)
    normal[..., :3] = grow(normal[..., :3], covered, GROW)
    rm[..., :3] = grow(rm[..., :3], covered, GROW)
    rm[..., 3] = 1.0
    save(out / f"{stem}.png", result)
    save(out / f"{stem}_n.png", normal)
    save(out / f"{stem}_rm.png", rm)
    report.update({
        "lining_texels": int(lining.sum()),
        "sole_texels": int(keep.sum()),
        "seconds": round(time.time() - started, 1),
    })
    (out / f"{stem}-paint.json").write_text(json.dumps(report, indent=2), encoding="utf-8")
    print(f"[game_paint] done in {report['seconds']} s: {len(report['grids'])} grids, "
          f"{report['lining_texels']} lining texels, {report['sole_texels']} sole texels", flush=True)


if __name__ == "__main__":
    main()
