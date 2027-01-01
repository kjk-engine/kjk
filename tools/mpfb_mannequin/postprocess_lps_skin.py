#!/usr/bin/env python3
"""Post-processes the baked 4K Lee Perry-Smith skin maps with NumPy/PIL:
  1. High-pass 16-bit facial pore detail (`mpfb_lps_pore_detail_4k.png`)
  2. High-pass photographic dermis mottling (`mpfb_lps_highpass_4k.png`)
  3. Seamless 1024x1024 16-bit real cheek pore tile (`lps_pore_tile_1k.png`)
  4. Softened face-scan blend mask (`mpfb_lps_mask_2k.png`)

Cross-platform (Windows 10, Linux, macOS). Uses MPFB_WORK_DIR (default: `./work_mpfb`).
"""

from __future__ import annotations

import os
from pathlib import Path

import numpy as np
from PIL import Image, ImageFilter

WORK_ROOT = Path(os.environ.get("MPFB_WORK_DIR", Path(__file__).resolve().parent / "work_mpfb")).resolve()
BAKE_DIR = WORK_ROOT / "baked_hq"
SCAN_4K = WORK_ROOT / "scan_lps_4k"


def _blur_f32(arr: np.ndarray, small_size: tuple[int, int], radius: float) -> np.ndarray:
    """Separable smooth blur via PIL GaussianBlur on float32 [0..1] 2D or 3D arrays."""
    h, w = arr.shape[:2]
    if arr.ndim == 2:
        im = Image.fromarray((np.clip(arr, 0.0, 1.0) * 255.0).astype(np.uint8), mode="L")
        im = im.resize(small_size, Image.Resampling.BILINEAR).filter(ImageFilter.GaussianBlur(radius))
        return np.array(im.resize((w, h), Image.Resampling.BILINEAR), dtype=np.float32) / 255.0
    out = np.empty_like(arr, dtype=np.float32)
    for c in range(arr.shape[2]):
        out[:, :, c] = _blur_f32(arr[:, :, c], small_size, radius)
    return out


def _normalized_lowpass(img: np.ndarray, mask: np.ndarray, small_size: tuple[int, int], radius: float) -> np.ndarray:
    """Mask-normalized Gaussian low-pass so unbaked background pixels (0.0) NEVER
    bleed a bright halo into high-pass detail near UV island borders."""
    den = np.maximum(_blur_f32(mask, small_size, radius), 1e-4)
    if img.ndim == 2:
        num = _blur_f32(img * mask, small_size, radius)
        return np.clip(num / den, 0.0, 1.0)
    num = _blur_f32(img * mask[:, :, None], small_size, radius)
    return np.clip(num / den[:, :, None], 0.0, 1.0)


def _build_head_only_mask(alb_4k: np.ndarray) -> tuple[np.ndarray, Image.Image]:
    """Builds an idempotent raw coverage mask from the canonical 4K LPS albedo bake, then
    restricts the blend mask cleanly to the MPFB2 head/face/neck UV island."""
    raw_4k = (alb_4k.max(axis=-1) > 0.03).astype(np.float32)

    sz2k = 2048
    raw_2k_im = Image.fromarray((raw_4k * 255.0).astype(np.uint8), mode="L").resize(
        (sz2k, sz2k), Image.Resampling.BILINEAR
    )
    raw_2k = (np.array(raw_2k_im, dtype=np.float32) > 127.0).astype(np.float32)

    yy, xx = np.mgrid[0:sz2k, 0:sz2k]
    uu = xx / float(sz2k)
    vv = yy / float(sz2k)
    head_roi = ((uu >= 0.635) & (vv >= 0.175) & (vv <= 0.855)).astype(np.float32)
    head_2k = raw_2k * head_roi

    eroded_im = Image.fromarray((head_2k * 255.0).astype(np.uint8), mode="L")
    for _ in range(4):
        eroded_im = eroded_im.filter(ImageFilter.MinFilter(9))
    mask_soft_2k = eroded_im.filter(ImageFilter.GaussianBlur(24.0))
    return raw_4k, mask_soft_2k


def process_skin_maps():
    # --- Canonical full-body UV outputs ---
    alb_im = Image.open(BAKE_DIR / "mpfb_lps_albedo_4k.png").convert("RGB")
    alb = np.array(alb_im, dtype=np.float32) / 255.0
    raw_mask_4k, mask_soft_2k = _build_head_only_mask(alb)
    mask_soft_2k.save(BAKE_DIR / "mpfb_lps_mask_2k.png")
    m4k = np.array(mask_soft_2k.resize(alb_im.size, Image.Resampling.BILINEAR), dtype=np.float32) / 255.0

    # 1. 16-bit high-pass facial pore detail from mpfb_lps_bump_4k.png (mask-normalized)
    im_b = Image.open(BAKE_DIR / "mpfb_lps_bump_4k.png")
    arr16 = np.array(im_b, dtype=np.float32)
    if arr16.ndim == 3:
        arr16 = arr16[:, :, 0]
    norm = arr16 / (65535.0 if arr16.max() > 256.0 else 255.0)
    lo = _normalized_lowpass(norm, raw_mask_4k, (512, 512), 3.5)
    hp = np.clip(0.5 + (norm - lo) * 2.2, 0.0, 1.0)
    hp = hp * m4k + 0.5 * (1.0 - m4k)
    Image.fromarray((hp * 65535.0).astype(np.uint16)).save(BAKE_DIR / "mpfb_lps_pore_detail_4k.png")
    print("[skin] wrote mpfb_lps_pore_detail_4k.png", flush=True)

    # 2. Photographic dermis high-pass mottling from mpfb_lps_albedo_4k.png (mask-normalized)
    lo_a = _normalized_lowpass(alb, raw_mask_4k, (512, 512), 6.0)
    hp_a = np.clip(0.5 + (alb - lo_a) * 1.45, 0.0, 1.0)
    hp_a = hp_a * m4k[:, :, None] + 0.5 * (1.0 - m4k[:, :, None])
    Image.fromarray((hp_a * 255.0).astype(np.uint8), mode="RGB").save(BAKE_DIR / "mpfb_lps_highpass_4k.png")
    print("[skin] wrote mpfb_lps_highpass_4k.png", flush=True)

    # 3. Seamless 1024x1024 16-bit cheek pore tile from raw 6000x6000 bump.png
    raw_b = Image.open(SCAN_4K / "bump.png")
    w, h = raw_b.size
    crop = raw_b.crop((int(w * 0.24), int(h * 0.42), int(w * 0.24) + 1024, int(h * 0.42) + 1024))
    c_arr = np.array(crop, dtype=np.float32)
    if c_arr.ndim == 3:
        c_arr = c_arr[:, :, 0]
    c_norm = c_arr / (65535.0 if c_arr.max() > 256.0 else 255.0)
    c_lo = Image.fromarray((np.clip(c_norm, 0.0, 1.0) * 255.0).astype(np.uint8), mode="L")
    c_lo = c_lo.resize((256, 256), Image.Resampling.BILINEAR).filter(ImageFilter.GaussianBlur(3.0))
    c_lo_arr = np.array(c_lo.resize((1024, 1024), Image.Resampling.BILINEAR), dtype=np.float32) / 255.0
    tile = c_norm - c_lo_arr
    rolled = np.roll(np.roll(tile, 512, axis=0), 512, axis=1)
    yy, xx = np.mgrid[0:1024, 0:1024]
    wx = 0.5 - 0.5 * np.cos(2.0 * np.pi * xx / 1024.0)
    wy = 0.5 - 0.5 * np.cos(2.0 * np.pi * yy / 1024.0)
    w2d = wx * wy
    seamless = np.clip(0.5 + (tile * w2d + rolled * (1.0 - w2d)) * 2.4, 0.0, 1.0)
    Image.fromarray((seamless * 65535.0).astype(np.uint16)).save(BAKE_DIR / "lps_pore_tile_1k.png")
    print("[skin] wrote lps_pore_tile_1k.png", flush=True)


if __name__ == "__main__":
    process_skin_maps()
