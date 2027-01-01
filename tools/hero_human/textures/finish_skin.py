"""The last step for a skin from photographs: `python finish_skin.py <folder of the skin> <female|male> [--chin] [--calm 2.2]`.

1. Pictures from an image generator carry a fine, regular weave, which the projection bends into rows. In close-up it looks like
   cloth, in the colour and in the relief. This finds the regular patterns in small pieces of the picture and takes them out.
   Pores are not regular, so they stay.
2. `--chin` takes out a black shadow below the jaw (`chin_shadow.py`).
3. `--calm` takes out faint streaks of colour that look like a rash. Freckles and creases differ more from the skin around them.

The pictures as they were stay in the folder `first`, and every run starts from them. So the step can be repeated.
"""
from __future__ import annotations

import argparse
import sys
from pathlib import Path

import cv2
import numpy as np
from PIL import Image

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import chin_shadow  # noqa: E402
import common as c  # noqa: E402

PIECE, STEP = 64, 32


def unwoven(a: np.ndarray, most: float = 1.7) -> tuple[np.ndarray, float]:
    """One channel without regular patterns, and how large the patterns were.

    A regular pattern is a peak in a piece's spectrum that stands far above the other waves of the same length, in this piece
    and in the pieces around it.
    """
    n, half = PIECE, PIECE // 2
    size = a.shape[0]
    full = np.pad(a, half, mode="reflect")
    win = np.sin((np.arange(n) + 0.5) / n * np.pi).astype(np.float32)
    win = win[:, None] * win[None]
    fy, fx = np.meshgrid(np.fft.fftfreq(n) * n, np.fft.rfftfreq(n) * n, indexing="ij")
    ring = np.minimum(np.rint(np.hypot(fy, fx)).astype(int), 45)
    order = np.argsort(ring.ravel(), kind="stable")
    cuts = np.searchsorted(ring.ravel()[order], np.arange(1, 46))
    out, power = np.zeros_like(full), np.zeros_like(full)
    starts = np.arange(0, size + 1, STEP)
    view = np.lib.stride_tricks.sliding_window_view(full, (n, n))
    # Rows of pieces go through in bands, with the neighbours of each band, so that the memory stays small.
    band = 16
    for at in range(0, len(starts), band):
        lo, hi = max(at - 2, 0), min(at + band + 2, len(starts))
        pieces = view[starts[lo:hi]][:, starts].astype(np.float32)
        f = np.fft.rfft2(pieces * win).astype(np.complex64)
        p = np.abs(f) ** 2
        wide = p.transpose(2, 3, 0, 1).reshape(-1, p.shape[0], p.shape[1])
        wide = np.stack([cv2.blur(x, (5, 5), borderType=cv2.BORDER_REFLECT) for x in wide])
        flat = wide[order]
        usual = np.zeros((46,) + wide.shape[1:], np.float32)
        for r, rows in enumerate(np.split(flat, cuts)):
            if len(rows):
                usual[r] = np.median(rows, 0)
        level = usual[ring.ravel()]
        gain = np.minimum(1, np.sqrt(most * most * np.maximum(level, 0) / np.maximum(wide, 1e-12)))
        # Peaks go down below the usual level, because the pores lie beside them.
        gain = np.where(gain < 0.999, gain**1.5, 1).astype(np.float32)
        gain[ring.ravel() < 7] = 1
        g = gain.reshape(p.shape[2], p.shape[3], p.shape[0], p.shape[1]).transpose(2, 3, 0, 1)
        back = np.fft.irfft2(f * g, s=(n, n)).astype(np.float32) * win
        for k in range(at, min(at + band, len(starts))):
            y = starts[k]
            for j, x in enumerate(starts):
                out[y : y + n, x : x + n] += back[k - lo, j]
                power[y : y + n, x : x + n] += win * win
    new = (out / np.maximum(power, 1e-6))[half : half + size, half : half + size]
    return new, float(np.abs(new - a).mean())


def calmed(a: np.ndarray, noise: float) -> np.ndarray:
    out = cv2.GaussianBlur(a, (0, 0), 12)
    fine = cv2.GaussianBlur(a, (0, 0), 1.0)
    for wide, narrow in ((12, 5), (5, 2.4), (2.4, 1.0)):
        band = cv2.GaussianBlur(a, (0, 0), narrow) - cv2.GaussianBlur(a, (0, 0), wide)
        size = np.sqrt((cv2.GaussianBlur(band, (0, 0), narrow) ** 2).mean(-1, keepdims=True))
        t = np.clip((size - 0.5 * noise) / noise, 0, 1)
        out += band * (0.45 + 0.55 * t * t * (3 - 2 * t))
    return out + (a - fine) * 0.25


def read(f: Path) -> tuple[np.ndarray, float]:
    a = np.asarray(Image.open(f)) if f.suffix == ".png" else np.load(f)
    if a.dtype == np.uint16 or a.max() > 255:
        return a.astype(np.float32)[..., :3] / 257.0, 257.0
    return a.astype(np.float32)[..., :3], 1.0


def finish(folder: Path, gender: str, chin: bool, calm: float) -> None:
    first = folder / "first"
    first.mkdir(exist_ok=True)
    for n in ("color", "normal"):
        kept = first / f"face_{n}.png"
        if not kept.is_file():
            # Older versions of these steps kept the first picture beside the new one.
            old = [folder / f"face_{n}_before_{s}.png" for s in ("chin", "calm")]
            source = next((f for f in old if f.is_file()), folder / f"face_{n}.png")
            kept.write_bytes(source.read_bytes())
    color, normal = read(first / "face_color.png")[0], read(first / "face_normal.png")[0]
    moved = []
    for a, channels in ((color, 3), (normal, 2)):
        for k in range(channels):
            a[..., k], m = unwoven(a[..., k])
            moved.append(m)
    if chin:
        color = chin_shadow.without_shadow(color, normal, gender)
    if calm > 0:
        color = calmed(color, calm)
    n = normal[..., :2] / 127.5 - 1
    n[np.abs(n) < 1e-3] = 0
    z = np.sqrt(np.maximum(1 - (n * n).sum(-1), 0.01))
    normal = np.dstack([n * 127.5 + 127.5, z * 127.5 + 127.5])
    for name, a in (("color", color), ("normal", normal)):
        f = folder / f"face_{name}.png"
        f.unlink(missing_ok=True)
        Image.fromarray(np.clip(a + 0.5, 0, 255).astype(np.uint8)).save(f, compress_level=4)
    print(f"{folder.name}: patterns of {np.round(moved, 2).tolist()} steps went (red, green, blue, relief across, relief up)", flush=True)


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("folder", type=Path)
    p.add_argument("gender", choices=c.GENDERS)
    p.add_argument("--chin", action="store_true")
    p.add_argument("--calm", type=float, default=0.0)
    a = p.parse_args()
    finish(a.folder.resolve(), a.gender, a.chin, a.calm)
