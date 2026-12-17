"""Verify the TPC writer against synthetic images, original game TPCs, and a 4K benchmark.

The script writes all test files inside context/bastila-next-gen/work/tpc-test.
It checks PSNR across all 4 supported encodings, compares headers and mip chains
against original game TPC files, tests normal-map mip renormalisation, and times
the compression of a 4096 by 4096 texture.

Usage
    python tpc_selftest.py
"""

from __future__ import annotations

import math
import struct
import sys
import time
from pathlib import Path

import numpy as np

sys.path.insert(0, str(Path(__file__).resolve().parent))

import tpc  # noqa: E402

REPO_ROOT = Path(__file__).resolve().parents[2]
ORIGINAL_DIR = REPO_ROOT / "context" / "bastila-next-gen" / "original"
OUT_DIR = REPO_ROOT / "context" / "bastila-next-gen" / "work" / "tpc-test"


def psnr(reference: np.ndarray, test: np.ndarray) -> float:
    """Compute the Peak Signal-to-Noise Ratio in decibels between two uint8 arrays."""
    diff = reference.astype(np.float64) - test.astype(np.float64)
    mse = float(np.mean(diff * diff))
    if mse == 0.0:
        return math.inf
    return 10.0 * math.log10((255.0 * 255.0) / mse)


def format_psnr(value: float) -> str:
    """Format a PSNR value with 2 decimal places, or exact when MSE is 0."""
    if math.isinf(value):
        return "inf dB (exact)"
    return f"{value:.2f} dB"


def make_synthetic_image(size: int = 1024) -> np.ndarray:
    """Create a square RGBA uint8 test image with 4 distinct test quadrants.

    The top-left quadrant holds smooth opaque RGB gradients. The top-right
    quadrant holds opaque textured noise over a base gradient. The bottom-left
    quadrant holds opaque hard edges and geometric bars. The bottom-right
    quadrant holds a colour gradient with a smooth alpha ramp from 0 to 255 and
    a bottom cutout band with alpha 0 and 255.
    """
    half = size // 2
    img = np.zeros((size, size, 4), dtype=np.uint8)
    y = np.linspace(0.0, 1.0, half, dtype=np.float32)[:, None]
    x = np.linspace(0.0, 1.0, half, dtype=np.float32)[None, :]

    # Fill the top-left quadrant with smooth multi-channel colour gradients.
    r0 = 255.0 * x
    g0 = 255.0 * y
    b0 = 127.5 + 127.5 * np.sin(2.0 * math.pi * (x + y))
    img[:half, :half, 0] = np.clip(np.rint(r0), 0, 255).astype(np.uint8)
    img[:half, :half, 1] = np.clip(np.rint(g0), 0, 255).astype(np.uint8)
    img[:half, :half, 2] = np.clip(np.rint(b0), 0, 255).astype(np.uint8)
    img[:half, :half, 3] = 255

    # Fill the top-right quadrant with multi-scale textured noise over a colour gradient.
    rng = np.random.default_rng(42)
    coarse = rng.normal(0.0, 22.0, (half // 8, half // 8, 3)).astype(np.float32)
    coarse = np.repeat(np.repeat(coarse, 8, axis=0), 8, axis=1)
    mid = rng.normal(0.0, 10.0, (half // 2, half // 2, 3)).astype(np.float32)
    mid = np.repeat(np.repeat(mid, 2, axis=0), 2, axis=1)
    fine = rng.normal(0.0, 5.0, (half, half, 3)).astype(np.float32)
    base = np.stack(
        [
            40.0 + 175.0 * x + 0.0 * y,
            50.0 + 155.0 * (1.0 - y) + 0.0 * x,
            60.0 + 135.0 * (0.5 * x + 0.5 * y),
        ],
        axis=-1,
    )
    noisy = np.clip(np.rint(base + coarse + mid + fine), 0, 255).astype(np.uint8)
    img[:half, half:, :3] = noisy
    img[:half, half:, 3] = 255

    # Fill the bottom-left quadrant with hard edges, stripes, checkers, and a disc.
    yy, xx = np.mgrid[0:half, 0:half]
    checker = (((xx // 32) + (yy // 32)) % 2) == 0
    r2 = np.where(checker, 235, 30)
    g2 = np.where((xx % 64) < 32, 220, 45)
    b2 = np.where((yy % 48) < 24, 240, 25)
    disc = ((xx - half * 0.5) ** 2 + (yy - half * 0.5) ** 2) < (half * 0.28) ** 2
    r2 = np.where(disc, 250, r2)
    g2 = np.where(disc, 180, g2)
    b2 = np.where(disc, 40, b2)
    img[half:, :half, 0] = r2.astype(np.uint8)
    img[half:, :half, 1] = g2.astype(np.uint8)
    img[half:, :half, 2] = b2.astype(np.uint8)
    img[half:, :half, 3] = 255

    # Fill the bottom-right quadrant with a smooth alpha ramp and a bottom cutout strip.
    r3 = 255.0 * (1.0 - x)
    g3 = 255.0 * (0.5 * x + 0.5 * y)
    b3 = 255.0 * y
    alpha3 = np.clip(np.rint(255.0 * x), 0, 255).astype(np.uint8)
    alpha3 = np.broadcast_to(alpha3, (half, half)).copy()
    cutout_rows = max(16, half // 8)
    alpha3[-cutout_rows:, :] = np.where(((xx[-cutout_rows:, :] // 16) % 2) == 0, 0, 255).astype(np.uint8)
    img[half:, half:, 0] = np.clip(np.rint(r3), 0, 255).astype(np.uint8)
    img[half:, half:, 1] = np.clip(np.rint(g3), 0, 255).astype(np.uint8)
    img[half:, half:, 2] = np.clip(np.rint(b3), 0, 255).astype(np.uint8)
    img[half:, half:, 3] = alpha3

    return img


def parse_raw_header(data: bytes) -> dict[str, object]:
    """Unpack the 128-byte TPC header into a dictionary of fields."""
    data_size, alpha_test, width, height, encoding, mips = struct.unpack_from("<IfHHBB", data, 0)
    reserved_nonzero = sum(1 for b in data[14:128] if b != 0)
    return {
        "data_size": data_size,
        "alpha_test": alpha_test,
        "width": width,
        "height": height,
        "encoding": encoding,
        "mip_count": mips,
        "reserved_nonzero": reserved_nonzero,
    }


def mip_sizes_for_header(header: dict[str, object]) -> list[int]:
    """Compute the byte size of each mip level declared by a TPC header."""
    width = int(header["width"])
    height = int(header["height"])
    mips = max(1, int(header["mip_count"]))
    encoding = int(header["encoding"])
    compressed = int(header["data_size"]) != 0

    sizes: list[int] = []
    for level in range(mips):
        w = max(1, width >> level)
        h = max(1, height >> level)
        if compressed:
            block = 8 if encoding == tpc.RGB else 16
            sizes.append(max(1, (w + 3) // 4) * max(1, (h + 3) // 4) * block)
        else:
            bpp = {tpc.GREY: 1, tpc.RGB: 3, tpc.RGBA: 4, tpc.BGRA: 4}[encoding]
            sizes.append(w * h * bpp)
    return sizes


def check_dxt_block_modes(path: Path, expected_dxt5: bool, rgba_top_down: np.ndarray) -> None:
    """Verify DXT1 4-colour versus 3-colour mode selection and DXT5 8-value alpha headers."""
    data = path.read_bytes()
    h, w = rgba_top_down.shape[:2]
    bw, bh = w // 4, h // 4
    block_size = 16 if expected_dxt5 else 8
    raw = np.frombuffer(data[128 : 128 + bw * bh * block_size], dtype=np.uint8).reshape(bw * bh, block_size)

    if expected_dxt5:
        a0 = raw[:, 0]
        a1 = raw[:, 1]
        if not np.all(a0 > a1):
            raise AssertionError("DXT5 alpha block violated alpha0 > alpha1 for 8-value mode.")
        cb = raw[:, 8:16]
        c0 = cb[:, 0].astype(np.uint16) | (cb[:, 1].astype(np.uint16) << 8)
        c1 = cb[:, 2].astype(np.uint16) | (cb[:, 3].astype(np.uint16) << 8)
        if not np.all(c0 > c1):
            raise AssertionError("DXT5 colour block violated color0 > color1 for 4-colour mode.")
    else:
        bottom_up = rgba_top_down[::-1]
        alpha_blocks = (
            bottom_up[:, :, 3]
            .reshape(bh, 4, bw, 4)
            .transpose(0, 2, 1, 3)
            .reshape(bw * bh, 16)
        )
        has_trans = np.any(alpha_blocks < 128, axis=1)
        c0 = raw[:, 0].astype(np.uint16) | (raw[:, 1].astype(np.uint16) << 8)
        c1 = raw[:, 2].astype(np.uint16) | (raw[:, 3].astype(np.uint16) << 8)
        if not np.all(c0[~has_trans] > c1[~has_trans]):
            raise AssertionError("Opaque DXT1 block did not use 4-colour mode with color0 > color1.")
        if not np.all(c0[has_trans] <= c1[has_trans]):
            raise AssertionError("Transparent DXT1 block did not use 3-colour mode with color0 <= color1.")


def test_synthetic(out_dir: Path) -> None:
    """Test all 4 encodings on a 1024 by 1024 synthetic image and check PSNR targets."""
    print("Part A. Synthetic 1024 by 1024 test image.")
    img = make_synthetic_image(1024)
    half = 512
    expected_fmt = {
        "dxt1": "dxt1",
        "dxt5": "dxt5",
        "rgba8": "rgba",
        "rgb8": "rgb",
    }

    for enc in ("dxt1", "dxt5", "rgba8", "rgb8"):
        out_path = out_dir / f"synthetic_1024_{enc}.tpc"
        t0 = time.perf_counter()
        tpc.write_tpc(out_path, img, enc, mips=True)
        elapsed = time.perf_counter() - t0

        tex = tpc.read_tpc(out_path)
        if tex.width != 1024 or tex.height != 1024:
            raise AssertionError(f"Expected 1024 by 1024 for {enc}, got {tex.width} by {tex.height}.")
        if tex.format != expected_fmt[enc]:
            raise AssertionError(f"Expected format {expected_fmt[enc]}, got {tex.format}.")
        if tex.mip_count != 11:
            raise AssertionError(f"Expected 11 mip levels for 1024 by 1024, got {tex.mip_count}.")

        # read_tpc returns stored bottom-up rows, so flip vertically to compare top-down.
        decoded = tex.rgba[::-1]
        rgb_all = psnr(img[:, :, :3], decoded[:, :, :3])
        rgb_grad_noise = psnr(img[:half, :, :3], decoded[:half, :, :3])
        rgb_grad = psnr(img[:half, :half, :3], decoded[:half, :half, :3])
        rgb_noise = psnr(img[:half, half:, :3], decoded[:half, half:, :3])
        rgb_edges = psnr(img[half:, :half, :3], decoded[half:, :half, :3])
        alpha_all = psnr(img[:, :, 3], decoded[:, :, 3])
        alpha_ramp = psnr(img[half:, half:, 3], decoded[half:, half:, 3])

        print(
            f"  {enc.upper()} wrote {out_path.stat().st_size} bytes in {elapsed:.2f} seconds. "
            f"Opaque gradients and noise RGB PSNR is {format_psnr(rgb_grad_noise)}. "
            f"Gradients RGB PSNR is {format_psnr(rgb_grad)}. "
            f"Noise RGB PSNR is {format_psnr(rgb_noise)}. "
            f"Hard edges RGB PSNR is {format_psnr(rgb_edges)}. "
            f"Full-image RGB PSNR is {format_psnr(rgb_all)}. "
            f"Alpha ramp PSNR is {format_psnr(alpha_ramp)} and full-image alpha PSNR is {format_psnr(alpha_all)}."
        )

        if enc == "dxt1":
            check_dxt_block_modes(out_path, expected_dxt5=False, rgba_top_down=img)
            if rgb_grad_noise < 32.0:
                raise AssertionError(
                    f"DXT1 opaque gradients and noise PSNR {rgb_grad_noise:.2f} dB is below the 32.00 dB target."
                )
        elif enc == "dxt5":
            check_dxt_block_modes(out_path, expected_dxt5=True, rgba_top_down=img)
            if rgb_grad_noise < 32.0:
                raise AssertionError(
                    f"DXT5 opaque gradients and noise PSNR {rgb_grad_noise:.2f} dB is below the 32.00 dB target."
                )
        elif enc == "rgba8":
            if not np.array_equal(img, decoded):
                raise AssertionError("RGBA8 round-trip did not match the input pixels.")
        elif enc == "rgb8":
            if not np.array_equal(img[:, :, :3], decoded[:, :, :3]):
                raise AssertionError("RGB8 round-trip did not match the input RGB pixels.")

    # Verify 3-channel input and mips=False work without error.
    rgb3_path = out_dir / "synthetic_rgb3_nomips.tpc"
    tpc.write_tpc(rgb3_path, img[:128, :128, :3], "dxt1", mips=False)
    tex3 = tpc.read_tpc(rgb3_path)
    if tex3.mip_count != 1 or tex3.width != 128 or tex3.height != 128:
        raise AssertionError("3-channel no-mips TPC did not round-trip cleanly.")


def test_normal_map_mips(out_dir: Path) -> None:
    """Verify normal_map=True renormalises downsampled mip levels."""
    print("Part A2. Normal-map mip renormalisation check.")
    size = 256
    yy, xx = np.mgrid[0:size, 0:size]
    # Build alternating high-slope opposing normals whose raw box average shrinks below unit length.
    nx = np.where((xx % 2) == 0, 0.85, -0.85).astype(np.float32)
    ny = np.where((yy % 2) == 0, 0.40, -0.40).astype(np.float32)
    nz = np.sqrt(np.maximum(0.0, 1.0 - nx * nx - ny * ny)).astype(np.float32)
    nmap = np.empty((size, size, 4), dtype=np.uint8)
    nmap[:, :, 0] = np.clip(np.rint((nx * 0.5 + 0.5) * 255.0), 0, 255).astype(np.uint8)
    nmap[:, :, 1] = np.clip(np.rint((ny * 0.5 + 0.5) * 255.0), 0, 255).astype(np.uint8)
    nmap[:, :, 2] = np.clip(np.rint((nz * 0.5 + 0.5) * 255.0), 0, 255).astype(np.uint8)
    nmap[:, :, 3] = 255

    raw_path = out_dir / "normal_map_rgba8.tpc"
    tpc.write_tpc(raw_path, nmap, "rgba8", mips=True, normal_map=True)
    data = raw_path.read_bytes()
    # Mip 1 starts right after the 128-byte header and the 256 by 256 by 4 top mip.
    mip1_offset = 128 + size * size * 4
    mip1_size = (size // 2) * (size // 2) * 4
    mip1 = np.frombuffer(data[mip1_offset : mip1_offset + mip1_size], dtype=np.uint8).reshape(
        size // 2, size // 2, 4
    )
    vec = mip1[:, :, :3].astype(np.float32) * (2.0 / 255.0) - 1.0
    lengths = np.sqrt(np.sum(vec * vec, axis=2))
    min_len = float(lengths.min())
    max_len = float(lengths.max())
    if min_len < 0.98 or max_len > 1.02:
        raise AssertionError(
            f"Renormalised normal-map mip 1 lengths fell outside 0.98 to 1.02 (got {min_len:.4f} to {max_len:.4f})."
        )

    dxt5_path = out_dir / "normal_map_dxt5.tpc"
    tpc.write_tpc(dxt5_path, nmap, "dxt5", mips=True, normal_map=True)
    tex = tpc.read_tpc(dxt5_path)
    if tex.mip_count != 9:
        raise AssertionError(f"Expected 9 mip levels for 256 by 256 normal map, got {tex.mip_count}.")
    print(
        f"  Normal-map mip 1 vector lengths range from {min_len:.4f} to {max_len:.4f}. "
        f"DXT5 normal map read back with {tex.mip_count} mip levels."
    )


def test_original_tpcs(out_dir: Path) -> None:
    """Re-encode original game TPC files and confirm header and mip layouts match."""
    print("Part B. Original game TPC header and mip comparison.")
    originals = sorted(ORIGINAL_DIR.glob("*.tpc"))
    if not originals:
        raise FileNotFoundError(f"No original TPC files found in {ORIGINAL_DIR}.")

    for orig_path in originals:
        orig_bytes = orig_path.read_bytes()
        orig_hdr = parse_raw_header(orig_bytes)
        orig_mips = mip_sizes_for_header(orig_hdr)
        orig_tex = tpc.read_tpc(orig_path)

        out_path = out_dir / f"reencoded_{orig_path.name}"
        # orig_tex.rgba is stored bottom-up, so flip it to top-down for write_tpc.
        tpc.write_tpc(out_path, orig_tex.rgba[::-1], orig_tex.format, mips=True, txi=orig_tex.txi)

        new_bytes = out_path.read_bytes()
        new_hdr = parse_raw_header(new_bytes)
        new_mips = mip_sizes_for_header(new_hdr)
        new_tex = tpc.read_tpc(out_path)

        for field in ("data_size", "width", "height", "encoding", "mip_count", "reserved_nonzero"):
            if orig_hdr[field] != new_hdr[field]:
                raise AssertionError(
                    f"{orig_path.name} header field {field} mismatch: "
                    f"original has {orig_hdr[field]}, written has {new_hdr[field]}."
                )
        if orig_mips != new_mips:
            raise AssertionError(
                f"{orig_path.name} mip sizes mismatch: original {orig_mips}, written {new_mips}."
            )
        if len(orig_bytes) != len(new_bytes):
            raise AssertionError(
                f"{orig_path.name} total size mismatch: original {len(orig_bytes)}, written {len(new_bytes)}."
            )
        if orig_tex.txi != new_tex.txi:
            raise AssertionError(
                f"{orig_path.name} TXI mismatch: original {orig_tex.txi!r}, written {new_tex.txi!r}."
            )

        rgb_psnr = psnr(orig_tex.rgba[:, :, :3], new_tex.rgba[:, :, :3])
        alpha_psnr = psnr(orig_tex.rgba[:, :, 3], new_tex.rgba[:, :, 3])
        print(
            f"  {orig_path.name} ({orig_hdr['width']} by {orig_hdr['height']}, {orig_tex.format}, "
            f"{orig_hdr['mip_count']} mips, data_size {orig_hdr['data_size']}, {len(new_bytes)} bytes) "
            f"matched all header fields, all {len(new_mips)} mip sizes, and total file size. "
            f"Original alpha_test is {orig_hdr['alpha_test']:.6f} and written alpha_test is {new_hdr['alpha_test']:.6f}. "
            f"Re-encode RGB PSNR is {format_psnr(rgb_psnr)} and alpha PSNR is {format_psnr(alpha_psnr)}."
        )


def test_4k_timing(out_dir: Path) -> None:
    """Time compression of a 4096 by 4096 RGBA image to DXT5 and DXT1 with full mip chains."""
    print("Part C. 4096 by 4096 compression benchmark.")
    img = make_synthetic_image(4096)

    for enc, block_size in (("dxt5", 16), ("dxt1", 8)):
        out_path = out_dir / f"bench_4096_{enc}.tpc"
        t0 = time.perf_counter()
        tpc.write_tpc(out_path, img, enc, mips=True)
        elapsed = time.perf_counter() - t0

        tex = tpc.read_tpc(out_path)
        expected_size = 128 + tpc._mip_chain_size(4096, 4096, 13, block_size)
        actual_size = out_path.stat().st_size
        if tex.width != 4096 or tex.height != 4096 or tex.mip_count != 13:
            raise AssertionError(f"4096 by 4096 {enc} readback metadata did not match.")
        if actual_size != expected_size:
            raise AssertionError(
                f"4096 by 4096 {enc} file size was {actual_size} bytes instead of {expected_size} bytes."
            )
        decoded = tex.rgba[::-1]
        rgb_grad_noise = psnr(img[:2048, :, :3], decoded[:2048, :, :3])
        print(
            f"  4096 by 4096 {enc.upper()} with 13 mip levels wrote {actual_size} bytes in {elapsed:.2f} seconds. "
            f"Opaque gradients and noise RGB PSNR is {format_psnr(rgb_grad_noise)}."
        )
        if enc == "dxt5" and elapsed >= 60.0:
            raise AssertionError(
                f"4096 by 4096 DXT5 compression took {elapsed:.2f} seconds, which exceeds the 60.00 second target."
            )


def main() -> int:
    """Run all TPC writer checks and print results."""
    OUT_DIR.mkdir(parents=True, exist_ok=True)
    test_synthetic(OUT_DIR)
    test_normal_map_mips(OUT_DIR)
    test_original_tpcs(OUT_DIR)
    test_4k_timing(OUT_DIR)
    print("All TPC self-tests passed.")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
