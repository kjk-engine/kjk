"""Shared utilities for Hero Character detail textures (H5b).

All textures use v pointing up (row 0 of the PNG is v = 1, bottom row is v = 0).
All normal maps use OpenGL tangent space (+X right, +Y up, +Z out).
"""
from __future__ import annotations

from pathlib import Path
import numpy as np
from PIL import Image, ImageDraw, ImageFont
from scipy import ndimage

REPO = Path(__file__).resolve().parents[4]
SHARED_DIR = REPO / "tools/mpfb_mannequin/work_mpfb/hero/textures/shared"
SOURCES_DIR = SHARED_DIR / "sources"
CHECKS_DIR = SHARED_DIR / "checks"


def ensure_dirs() -> None:
    SHARED_DIR.mkdir(parents=True, exist_ok=True)
    SOURCES_DIR.mkdir(parents=True, exist_ok=True)
    CHECKS_DIR.mkdir(parents=True, exist_ok=True)


def save_rgb_png(path: Path, rgb_f32: np.ndarray) -> None:
    """Save float32 RGB image in [0, 1] as 8-bit sRGB PNG."""
    arr = np.clip(np.rint(rgb_f32 * 255.0), 0, 255).astype(np.uint8)
    path.unlink(missing_ok=True)  # Other folders may share the old file.
    Image.fromarray(arr, mode="RGB").save(path, optimize=True)


def save_rgba_png(path: Path, rgb_f32: np.ndarray, alpha_f32: np.ndarray) -> None:
    """Save float32 RGB + Alpha in [0, 1] as 8-bit RGBA PNG with dilated edge RGB."""
    rgb_clean = dilate_rgb_over_alpha(rgb_f32, alpha_f32)
    rgba = np.empty((*alpha_f32.shape, 4), dtype=np.uint8)
    rgba[..., :3] = np.clip(np.rint(rgb_clean * 255.0), 0, 255).astype(np.uint8)
    rgba[..., 3] = np.clip(np.rint(alpha_f32 * 255.0), 0, 255).astype(np.uint8)
    path.unlink(missing_ok=True)
    Image.fromarray(rgba, mode="RGBA").save(path, optimize=True)


def save_gray8_png(path: Path, val_f32: np.ndarray) -> None:
    """Save float32 grayscale image in [0, 1] as 8-bit PNG."""
    arr = np.clip(np.rint(val_f32 * 255.0), 0, 255).astype(np.uint8)
    Image.fromarray(arr, mode="L").save(path, optimize=True)


def save_height16_png(path: Path, height_f32: np.ndarray) -> None:
    """Save float32 height in [0, 1] as 16-bit unsigned grayscale PNG."""
    clean = np.nan_to_num(height_f32, nan=0.0, posinf=1.0, neginf=0.0)
    arr = np.clip(np.rint(clean * 65535.0), 0, 65535).astype(np.uint16)
    path.unlink(missing_ok=True)
    Image.fromarray(arr).save(path)


def dilate_rgb_over_alpha(rgb: np.ndarray, alpha: np.ndarray, threshold: float = 0.04) -> np.ndarray:
    """Fill transparent pixels with the nearest opaque pixel RGB to prevent mipmap halos."""
    mask = alpha > threshold
    if not np.any(mask) or np.all(mask):
        return rgb.copy()
    _, idx = ndimage.distance_transform_edt(~mask, return_indices=True)
    return rgb[idx[0], idx[1]]


def height_to_opengl_normal(height: np.ndarray, strength: float = 1.0,
                            px_per_mm_x: float = 1.0, px_per_mm_y: float = 1.0) -> np.ndarray:
    """Convert float32 height map to OpenGL tangent-space normal RGB in [0, 1].

    Image rows increase downward (decreasing v), so dH/dv = -dH/dy_img.
    Normal points (-dH/du, -dH/dv, 1) = (-dH/dx_img, +dH/dy_img, 1).
    """
    h = height.astype(np.float32)
    # Scharr-like 3x3 gradient for smooth, rotationally accurate derivatives
    kx = np.array([[-3, 0, 3], [-10, 0, 10], [-3, 0, 3]], dtype=np.float32) / 32.0
    ky = np.array([[-3, -10, -3], [0, 0, 0], [3, 10, 3]], dtype=np.float32) / 32.0
    dh_dx = ndimage.convolve(h, kx, mode="nearest") * (strength * px_per_mm_x)
    dh_dy = ndimage.convolve(h, ky, mode="nearest") * (strength * px_per_mm_y)
    # OpenGL: +X right, +Y up (v-up -> -row), +Z out
    nx = -dh_dx
    ny = dh_dy
    nz = np.ones_like(h)
    inv_len = 1.0 / np.sqrt(nx * nx + ny * ny + nz * nz + 1e-12)
    out = np.empty((*h.shape, 3), dtype=np.float32)
    out[..., 0] = 0.5 * (nx * inv_len + 1.0)
    out[..., 1] = 0.5 * (ny * inv_len + 1.0)
    out[..., 2] = 0.5 * (nz * inv_len + 1.0)
    return out


def downsample_box(arr: np.ndarray, factor: int) -> np.ndarray:
    """Exact area-average downsampling by an integer factor (memory-friendly)."""
    if factor == 1:
        return arr
    h, w = arr.shape[:2]
    nh, nw = h // factor, w // factor
    if arr.ndim == 2:
        return arr[:nh * factor, :nw * factor].reshape(nh, factor, nw, factor).mean(axis=(1, 3))
    c = arr.shape[2]
    return arr[:nh * factor, :nw * factor, :].reshape(nh, factor, nw, factor, c).mean(axis=(1, 3))


def rasterize_strands_4x(
    out_w: int,
    out_h: int,
    strands: list[dict],
    ss: int = 4,
    rgb_is_gray: bool = False,
) -> tuple[np.ndarray, np.ndarray, np.ndarray]:
    """Rasterize tapered curved hairs at `ss`x supersampling and box-downsample to (out_h, out_w).

    Each strand dict contains:
      pts_px: (N, 2) float32 array of polyline points in 1x pixel coords (x right, y down)
      r_px:   (N,) float32 radius at each point in 1x pixels
      col:    (N, 3) float32 RGB color in [0, 1] along the strand (or scalar/1D if gray)
      h_prof: (N,) float32 height profile in [0, 1] along the strand
      opac:   float scalar opacity multiplier (default 1.0)
      z_bias: float scalar layer height bias for overlapping strands

    Returns (rgb_f32 [H,W,3], alpha_f32 [H,W], height_f32 [H,W]).
    Uses bounding-box splatting so memory stays well under 500 MB even at 8192x4096.
    """
    hw, hh = out_w * ss, out_h * ss
    # Premultiplied color accumulation + alpha + height at supersampled resolution
    # For gray brows we only need 1 luminance channel at 4x -> saves 256 MB!
    ch = 1 if rgb_is_gray else 3
    accum_rgb = np.zeros((hh, hw, ch), dtype=np.float32)
    accum_a = np.zeros((hh, hw), dtype=np.float32)
    accum_h = np.zeros((hh, hw), dtype=np.float32)

    # Sort strands slightly by z_bias so upper strands paint cleanly over deeper ones
    ordered = sorted(strands, key=lambda s: s.get("z_bias", 0.0))

    for st in ordered:
        pts = np.asarray(st["pts_px"], dtype=np.float32) * ss
        rad = np.asarray(st["r_px"], dtype=np.float32) * ss
        h_prof = np.asarray(st["h_prof"], dtype=np.float32)
        opac = float(st.get("opac", 1.0))
        z_bias = float(st.get("z_bias", 0.5))
        col = np.asarray(st["col"], dtype=np.float32)
        if rgb_is_gray and col.ndim == 2:
            col = col[:, :1]
        elif rgb_is_gray and col.ndim == 1:
            col = col[:, None]

        max_r = float(rad.max()) + 1.5
        x0 = max(0, int(np.floor(pts[:, 0].min() - max_r)))
        x1 = min(hw, int(np.ceil(pts[:, 0].max() + max_r)) + 1)
        y0 = max(0, int(np.floor(pts[:, 1].min() - max_r)))
        y1 = min(hh, int(np.ceil(pts[:, 1].max() + max_r)) + 1)
        if x1 <= x0 or y1 <= y0:
            continue

        # Local grid for this strand's bounding box
        gx = np.arange(x0, x1, dtype=np.float32)[None, :] + 0.5
        gy = np.arange(y0, y1, dtype=np.float32)[:, None] + 0.5

        best_norm_d = np.full((y1 - y0, x1 - x0), 10.0, dtype=np.float32)
        best_cov = np.zeros((y1 - y0, x1 - x0), dtype=np.float32)
        best_t_idx = np.zeros((y1 - y0, x1 - x0), dtype=np.float32)

        n_seg = len(pts) - 1
        for i in range(n_seg):
            ax, ay = pts[i, 0], pts[i, 1]
            bx, by = pts[i + 1, 0], pts[i + 1, 1]
            vx, vy = bx - ax, by - ay
            len2 = vx * vx + vy * vy + 1e-8
            r_a, r_b = rad[i], rad[i + 1]
            r_seg = max(r_a, r_b) + 1.5

            # Sub-bbox for this segment inside local grid
            sx0 = max(x0, int(np.floor(min(ax, bx) - r_seg))) - x0
            sx1 = min(x1, int(np.ceil(max(ax, bx) + r_seg)) + 1) - x0
            sy0 = max(y0, int(np.floor(min(ay, by) - r_seg))) - y0
            sy1 = min(y1, int(np.ceil(max(ay, by) + r_seg)) + 1) - y0
            if sx1 <= sx0 or sy1 <= sy0:
                continue

            lx = gx[:, sx0:sx1]
            ly = gy[sy0:sy1, :]
            t = np.clip(((lx - ax) * vx + (ly - ay) * vy) / len2, 0.0, 1.0)
            dx = lx - (ax + t * vx)
            dy = ly - (ay + t * vy)
            dist = np.sqrt(dx * dx + dy * dy + 1e-12)
            r_here = r_a + t * (r_b - r_a)
            # Soft anti-aliased coverage across 1.1 supersampled pixels
            cov = np.clip((r_here + 0.55 - dist) / 1.1, 0.0, 1.0)
            norm_d = dist / np.maximum(r_here, 0.25)

            sub_cov = best_cov[sy0:sy1, sx0:sx1]
            better = cov > sub_cov
            if np.any(better):
                sub_cov[better] = cov[better]
                best_norm_d[sy0:sy1, sx0:sx1][better] = norm_d[better]
                best_t_idx[sy0:sy1, sx0:sx1][better] = (i + t)[better]

        hit = best_cov > 1e-4
        if not np.any(hit):
            continue

        # Interpolate color and height along strand parameter
        hy, hx = np.nonzero(hit)
        u_param = best_t_idx[hy, hx]
        idx0 = np.clip(u_param.astype(np.int32), 0, n_seg - 1)
        frac = u_param - idx0

        c_here = col[idx0] * (1.0 - frac[:, None]) + col[idx0 + 1] * frac[:, None]
        h_along = h_prof[idx0] * (1.0 - frac) + h_prof[idx0 + 1] * frac

        # Cylindrical cross-section profile for height and subtle strand shading
        nd = np.clip(best_norm_d[hy, hx], 0.0, 1.0)
        cyl = np.sqrt(np.maximum(0.0, 1.0 - nd * nd))
        # Subtle roundness shading across hair diameter (keeps center slightly brighter)
        c_here = c_here * (0.90 + 0.14 * cyl[:, None])

        a_src = best_cov[hy, hx] * opac
        # Standard Porter-Duff "over" compositing in premultiplied space
        yy = y0 + hy
        xx = x0 + hx
        a_dst = accum_a[yy, xx]
        one_minus_a = 1.0 - a_src
        accum_rgb[yy, xx] = c_here * a_src[:, None] + accum_rgb[yy, xx] * one_minus_a[:, None]
        accum_a[yy, xx] = a_src + a_dst * one_minus_a

        # Height: cylindrical cross section scaled by along-strand arch and subtle layer bias
        h_val = np.clip(h_along * (0.28 + 0.72 * cyl) * (0.72 + 0.28 * z_bias), 0.0, 1.0) * np.minimum(1.0, a_src * 1.25)
        accum_h[yy, xx] = np.maximum(accum_h[yy, xx], h_val)

    # Downsample premultiplied RGB, alpha, and height cleanly by box average
    ds_a = downsample_box(accum_a, ss)
    ds_rgb_pre = downsample_box(accum_rgb, ss)
    ds_h = downsample_box(accum_h, ss)

    # Un-premultiply safely
    safe_a = np.maximum(ds_a, 1e-5)
    ds_rgb = np.where(ds_a[..., None] > 1e-4, ds_rgb_pre / safe_a[..., None], 0.0)
    ds_rgb = np.clip(ds_rgb, 0.0, 1.0)
    if rgb_is_gray:
        ds_rgb = np.repeat(ds_rgb, 3, axis=2)

    return ds_rgb, np.clip(ds_a, 0.0, 1.0), np.clip(ds_h, 0.0, 1.0)


def make_contact_sheet(
    tiles: list[tuple[str, Image.Image]],
    cols: int,
    tile_w: int,
    tile_h: int,
    bg_color: tuple[int, int, int] = (28, 30, 34),
    label_h: int = 36,
    pad: int = 12,
) -> Image.Image:
    """Arrange labeled PIL images into a crisp contact sheet."""
    rows = (len(tiles) + cols - 1) // cols
    sheet_w = pad + cols * (tile_w + pad)
    sheet_h = pad + rows * (tile_h + label_h + pad)
    sheet = Image.new("RGB", (sheet_w, sheet_h), bg_color)
    draw = ImageDraw.Draw(sheet)
    try:
        font = ImageFont.truetype("arial.ttf", 22)
    except Exception:
        font = ImageFont.load_default()

    for idx, (label, im) in enumerate(tiles):
        r, c = divmod(idx, cols)
        x = pad + c * (tile_w + pad)
        y = pad + r * (tile_h + label_h + pad)
        resized = im.resize((tile_w, tile_h), Image.Resampling.LANCZOS)
        if resized.mode == "RGBA":
            bg = Image.new("RGB", (tile_w, tile_h), (210, 178, 156))
            bg.paste(resized, (0, 0), resized)
            resized = bg
        elif resized.mode != "RGB":
            resized = resized.convert("RGB")
        sheet.paste(resized, (x, y))
        draw.text((x + 6, y + tile_h + 6), label, fill=(235, 238, 242), font=font)
    return sheet
