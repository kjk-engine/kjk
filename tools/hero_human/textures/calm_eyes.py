"""Takes strong colour out of the irises: `python calm_eyes.py`.

The engine's film curve makes colours stronger, so an iris with the colours of a photograph looks painted in the game. The
pictures as they were first made stay in `textures/shared/sources/vivid`, and this always starts from them.
"""
from __future__ import annotations

import sys
from pathlib import Path

import numpy as np
from PIL import Image

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import common as c  # noqa: E402

# The share of the colour that stays, and what the brightness is multiplied by.
KEEP = {"blue": (0.52, 0.94), "blue_grey": (0.62, 0.95), "grey": (0.80, 0.95), "green": (0.50, 0.92), "hazel": (0.62, 0.95), "amber": (0.62, 0.82), "light_brown": (0.70, 0.90), "dark_brown": (0.72, 0.95)}
IRIS = 0.147  # The radius of the iris in shares of the picture.


def main() -> None:
    folder = c.HERO / "textures/shared"
    old = folder / "sources/vivid"
    old.mkdir(parents=True, exist_ok=True)
    for name, (keep, bright) in KEEP.items():
        f, first = folder / f"eye_{name}_color.png", old / f"eye_{name}_color.png"
        if not first.is_file():
            first.write_bytes(f.read_bytes())
        a = np.asarray(Image.open(first).convert("RGB")).astype(np.float32)
        h, w = a.shape[:2]
        y, x = np.mgrid[:h, :w].astype(np.float32)
        r = np.hypot((x + 0.5) / w - 0.5, (y + 0.5) / h - 0.5)
        m = np.clip((IRIS - r) / 0.006, 0, 1)[..., None]
        grey = (a @ np.float32([0.3, 0.59, 0.11]))[..., None]
        calm = (grey + (a - grey) * keep) * bright
        f.unlink()
        Image.fromarray(np.clip(a * (1 - m) + calm * m + 0.5, 0, 255).astype(np.uint8)).save(f)
        print(name, "done")


if __name__ == "__main__":
    main()
