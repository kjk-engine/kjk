"""Convert a PNG or TGA image into a KOTOR TPC texture file.

The script reads a top-down PNG or TGA image and writes a TPC file with a
128-byte header and an optional full mip chain down to 1 by 1 pixels.

Usage
    python tpc_write.py IN.png OUT.tpc --encoding dxt5
    python tpc_write.py IN.tga OUT.tpc --encoding dxt1 --normal-map
    python tpc_write.py IN.png OUT.tpc --encoding rgba8 --no-mips
    python tpc_write.py hair.png hair.tpc --encoding dxt5 --txi "blending punchthrough"

A TXI text given with --txi is stored after the pixels, as KOTOR's own TPC
files store it. Each line of the text is one TXI command. A semicolon in
the text starts a new line.
"""

from __future__ import annotations

import argparse
import sys
import time
from pathlib import Path

import numpy as np

sys.path.insert(0, str(Path(__file__).resolve().parent))

import tpc  # noqa: E402


def load_image(path: Path) -> np.ndarray:
    """Read a TGA or Pillow-supported image as a top-down uint8 RGBA array."""
    if path.suffix.lower() == ".tga":
        return tpc.read_tga(path)
    try:
        from PIL import Image
    except ImportError as exc:
        raise SystemExit(
            "Pillow is required to read non-TGA images. Install Pillow or pass a TGA file."
        ) from exc
    with Image.open(path) as img:
        return np.asarray(img.convert("RGBA"), dtype=np.uint8)


def parse_args(argv: list[str] | None = None) -> argparse.Namespace:
    """Parse command-line arguments for the TPC writer."""
    parser = argparse.ArgumentParser(
        description="Write a KOTOR TPC texture from a PNG or TGA image."
    )
    parser.add_argument("input", type=Path, help="Path to the source PNG or TGA image.")
    parser.add_argument("output", type=Path, help="Path to the output TPC file.")
    parser.add_argument(
        "--encoding",
        required=True,
        choices=["dxt1", "dxt5", "rgba8", "rgb8"],
        help="Pixel encoding to write into the TPC file.",
    )
    parser.add_argument(
        "--normal-map",
        action="store_true",
        help="Renormalise tangent-space normal vectors in every downsampled mip level.",
    )
    parser.add_argument(
        "--txi",
        default="",
        help="TXI commands to store in the file, such as \"blending punchthrough\". A semicolon starts a new line.",
    )
    parser.add_argument(
        "--no-mips",
        action="store_true",
        help="Write only the top mip level instead of a full mip chain.",
    )
    return parser.parse_args(argv)


def main(argv: list[str] | None = None) -> int:
    """Load the input image, write the TPC texture, and print a short summary."""
    args = parse_args(argv)
    rgba = load_image(args.input)
    height, width = rgba.shape[:2]
    mips = not args.no_mips
    mip_count = max(width, height).bit_length() if mips else 1

    args.output.parent.mkdir(parents=True, exist_ok=True)
    start = time.perf_counter()
    tpc.write_tpc(
        args.output,
        rgba,
        args.encoding,
        mips=mips,
        normal_map=args.normal_map,
        txi="".join(f"{line.strip()}\r\n" for line in args.txi.split(";") if line.strip()),
    )
    elapsed = time.perf_counter() - start
    size = args.output.stat().st_size

    mip_word = "mip level" if mip_count == 1 else "mip levels"
    print(
        f"Wrote {args.output} as {width} by {height} {args.encoding} with "
        f"{mip_count} {mip_word} and {size} bytes in {elapsed:.2f} seconds."
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
