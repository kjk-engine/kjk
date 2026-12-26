"""Builds all 8 photorealistic 2048x2048 eyeball color maps, 16-bit height, and OpenGL normal.

Eyeball UV layout (v points up, image top is v = 1, pointing to brow):
  - Centered at (0.5, 0.5) on the pupil.
  - Angle theta (radians) from optical axis maps to radius r = 0.5 * (theta / pi)^0.7.
  - Iris outer edge lies at r = 0.141 (theta = 0.514 rad -> 577.5 px diameter).
  - Pupil radius is 0.33 * 0.141 = 0.04653 (190.6 px diameter).
  - Sclera extends from r = 0.141 out to theta = 1.6 rad (r = 0.3118); plain color beyond.

Sources:
  Reads flat cross-polarized macro iris source images from:
    work_mpfb/hero/textures/shared/sources/iris_src_{blue_grey,green,amber,dark_brown}.png

Outputs in work_mpfb/hero/textures/shared/:
  eye_blue_grey_color.png, eye_blue_color.png, eye_green_color.png, eye_hazel_color.png,
  eye_light_brown_color.png, eye_dark_brown_color.png, eye_grey_color.png, eye_grey_green_color.png, eye_amber_color.png,
  eye_height.png (16-bit), eye_normal.png (OpenGL).

Run:
  python tools/hero_human/textures/details/build_eyes.py
"""
from __future__ import annotations

import math
from pathlib import Path

import numpy as np
from PIL import Image
from scipy import ndimage

from detail_utils import (
    CHECKS_DIR,
    SHARED_DIR,
    SOURCES_DIR,
    ensure_dirs,
    height_to_opengl_normal,
    make_contact_sheet,
    save_height16_png,
    save_rgb_png,
)

SIZE = 2048
R_IRIS = 0.141
R_PUPIL = 0.33 * R_IRIS  # 0.04653
THETA_IRIS = math.pi * ((2.0 * R_IRIS) ** (1.0 / 0.7))  # ~0.514 rad
THETA_PLAIN = 1.6
R_PLAIN = 0.5 * ((THETA_PLAIN / math.pi) ** 0.7)  # ~0.3118


def smoothstep(a: float, b: float, x: np.ndarray) -> np.ndarray:
    t = np.clip((x - a) / (b - a), 0.0, 1.0)
    return t * t * (3.0 - 2.0 * t)


def fbm_noise(h: int, w: int, seed: int, octaves: list[tuple[int, float]]) -> np.ndarray:
    """Memory-friendly multi-scale smooth value noise in [0, 1]."""
    rng = np.random.default_rng(seed)
    out = np.zeros((h, w), dtype=np.float32)
    w_sum = 0.0
    for grid, weight in octaves:
        low = rng.random((grid, grid), dtype=np.float32)
        im = Image.fromarray((low * 255.0).astype(np.uint8), mode="L").resize(
            (w, h), Image.Resampling.BICUBIC
        )
        out += (np.asarray(im, dtype=np.float32) / 255.0) * weight
        w_sum += weight
    return out / max(w_sum, 1e-6)


def detect_iris_and_pupil(img_rgb: np.ndarray) -> tuple[float, float, float, float]:
    """Detect exact (cx, cy, r_pupil, r_outer) of a centered macro iris on bright background."""
    h, w, _ = img_rgb.shape
    lum = 0.299 * img_rgb[..., 0] + 0.587 * img_rgb[..., 1] + 0.114 * img_rgb[..., 2]

    # Iris mask: noticeably darker than the neutral off-white background
    bg_lum = float(np.percentile(lum[:20, :], 80))
    iris_mask = lum < (bg_lum - 0.12)
    # Keep largest connected component
    labeled, n_cc = ndimage.label(iris_mask)
    if n_cc > 1:
        sizes = ndimage.sum(iris_mask, labeled, range(1, n_cc + 1))
        iris_mask = labeled == (int(np.argmax(sizes)) + 1)
    iris_mask = ndimage.binary_fill_holes(iris_mask)

    yy, xx = np.nonzero(iris_mask)
    cy_iris = float(yy.mean())
    cx_iris = float(xx.mean())
    r_outer = math.sqrt(float(iris_mask.sum()) / math.pi)

    # Pupil mask: very dark core near the center
    y_grid, x_grid = np.mgrid[0:h, 0:w].astype(np.float32)
    dist_c = np.sqrt((x_grid - cx_iris) ** 2 + (y_grid - cy_iris) ** 2)
    pupil_mask = (lum < 0.085) & (dist_c < 0.50 * r_outer)
    pupil_mask = ndimage.binary_fill_holes(pupil_mask)
    if pupil_mask.sum() > 100:
        py, px = np.nonzero(pupil_mask)
        cy = 0.5 * (cy_iris + float(py.mean()))
        cx = 0.5 * (cx_iris + float(px.mean()))
        r_pupil = math.sqrt(float(pupil_mask.sum()) / math.pi)
    else:
        cx, cy = cx_iris, cy_iris
        r_pupil = 0.33 * r_outer

    return cx, cy, r_pupil, r_outer


def extract_polar_iris(
    src_path: Path,
    n_rad: int = 360,
    n_ang: int = 1440,
) -> np.ndarray:
    """Warp a flat macro iris source into a clean, evenly lit, circularly seamless polar strip.

    Returns float32 array of shape (n_rad, n_ang, 3) where:
      row 0 is right at the pupil edge (rho_norm = 0)
      row n_rad-1 is slightly past the outer limbal ring (rho_norm = 1.03)
      columns span phi in [0, 2*pi) seamlessly.
    """
    im = Image.open(src_path).convert("RGB")
    img = np.asarray(im, dtype=np.float32) / 255.0
    cx, cy, r_pupil, r_outer = detect_iris_and_pupil(img)

    # Slightly inset r_outer by 1.5% so we don't pull the white background inside the limbus
    r_outer_clean = r_outer * 0.985
    r_pupil_clean = r_pupil * 1.02

    # Build polar sampling coordinates
    rhos = np.linspace(r_pupil_clean, r_outer_clean, n_rad, dtype=np.float32)
    phis = np.linspace(0.0, 2.0 * math.pi, n_ang, endpoint=False, dtype=np.float32)
    rr, pp = np.meshgrid(rhos, phis, indexing="ij")
    sx = cx + rr * np.cos(pp)
    sy = cy - rr * np.sin(pp)  # v-up convention (phi=pi/2 is top/brow)

    polar = np.empty((n_rad, n_ang, 3), dtype=np.float32)
    for c in range(3):
        polar[..., c] = ndimage.map_coordinates(
            img[..., c], [sy, sx], order=3, mode="nearest"
        )
    polar = np.clip(polar, 0.0, 1.0)

    # 1. Highlight spike removal: suppress any localized bright glare relative to angular median
    lum = 0.299 * polar[..., 0] + 0.587 * polar[..., 1] + 0.114 * polar[..., 2]
    pad_a = 14
    lum_pad = np.concatenate([lum[:, -pad_a:], lum, lum[:, :pad_a]], axis=1)
    local_med = ndimage.median_filter(lum_pad, size=(5, 25), mode="nearest")[:, pad_a:-pad_a]
    spike = np.maximum(0.0, lum - (local_med + 0.14))
    if np.any(spike > 0):
        scale = np.where(lum > 1e-4, (lum - 0.85 * spike) / np.maximum(lum, 1e-4), 1.0)
        polar = np.clip(polar * scale[..., None], 0.0, 1.0)
        lum = 0.299 * polar[..., 0] + 0.587 * polar[..., 1] + 0.114 * polar[..., 2]

    # 2. Even lighting around 360 degrees: remove low-frequency directional shading (k=1,2 harmonics)
    #    while preserving radial color variation and all fiber/crypt detail.
    row_mean = np.maximum(lum.mean(axis=1, keepdims=True), 0.04)
    # Periodic low-pass filter along angle (sigma = n_ang / 6 ~ 60 deg)
    ang_low = ndimage.gaussian_filter1d(lum, sigma=n_ang / 6.0, axis=1, mode="wrap")
    ratio = row_mean / np.maximum(ang_low, 0.04)
    # Apply 80% correction clamped safely so we flatten directional lighting without over-normalizing
    corr = np.clip(1.0 + 0.80 * (ratio - 1.0), 0.78, 1.28)
    polar = np.clip(polar * corr[..., None], 0.0, 1.0)

    # 3. Mild crispness enhancement (unsharp mask on fine stromal fibers)
    blur = np.empty_like(polar)
    for c in range(3):
        blur[..., c] = ndimage.gaussian_filter(polar[..., c], sigma=(1.2, 2.2), mode=("nearest", "wrap"))
    polar = np.clip(polar + 0.22 * (polar - blur), 0.0, 1.0)

    return polar


def shift_polar(polar: np.ndarray, deg: float, flip_ang: bool = False) -> np.ndarray:
    """Rotate (and optionally mirror) a periodic polar iris strip seamlessly."""
    out = polar[:, ::-1, :].copy() if flip_ang else polar.copy()
    shift_cols = int(round((deg / 360.0) * out.shape[1]))
    return np.roll(out, shift_cols, axis=1)


def rgb_to_hsv(rgb: np.ndarray) -> np.ndarray:
    r, g, b = rgb[..., 0], rgb[..., 1], rgb[..., 2]
    mx = np.maximum(np.maximum(r, g), b)
    mn = np.minimum(np.minimum(r, g), b)
    df = mx - mn
    h = np.zeros_like(mx)
    nz = df > 1e-6
    mr = nz & (mx == r)
    mg = nz & (mx == g) & ~mr
    mb = nz & ~mr & ~mg
    h[mr] = ((g[mr] - b[mr]) / df[mr]) % 6.0
    h[mg] = ((b[mg] - r[mg]) / df[mg]) + 2.0
    h[mb] = ((r[mb] - g[mb]) / df[mb]) + 4.0
    h /= 6.0
    s = np.where(mx > 1e-6, df / mx, 0.0)
    return np.stack([h, s, mx], axis=-1)


def hsv_to_rgb(hsv: np.ndarray) -> np.ndarray:
    h, s, v = hsv[..., 0] * 6.0, hsv[..., 1], hsv[..., 2]
    i = np.floor(h).astype(np.int32) % 6
    f = h - np.floor(h)
    p = v * (1.0 - s)
    q = v * (1.0 - f * s)
    t = v * (1.0 - (1.0 - f) * s)
    r = np.select([i == 0, i == 1, i == 2, i == 3, i == 4, i == 5], [v, q, p, p, t, v])
    g = np.select([i == 0, i == 1, i == 2, i == 3, i == 4, i == 5], [t, v, v, q, p, p])
    b = np.select([i == 0, i == 1, i == 2, i == 3, i == 4, i == 5], [p, p, t, v, v, q])
    return np.stack([r, g, b], axis=-1)


def grade_polar(
    polar: np.ndarray,
    rgb_mul: tuple[float, float, float] = (1.0, 1.0, 1.0),
    sat_mul: float = 1.0,
    val_gamma: float = 1.0,
    val_mul: float = 1.0,
    limbal_darken: float = 0.0,
    limbal_tint: tuple[float, float, float] | None = None,
    collarette_warm: float = 0.0,
) -> np.ndarray:
    """Physically tasteful radial + chromatic grading of a polar iris strip."""
    n_rad = polar.shape[0]
    rho = np.linspace(0.0, 1.0, n_rad, dtype=np.float32)[:, None]

    out = np.clip(polar, 1e-5, 1.0) ** val_gamma
    out = out * np.array(rgb_mul, dtype=np.float32)[None, None, :] * val_mul

    if sat_mul != 1.0:
        hsv = rgb_to_hsv(np.clip(out, 0.0, 1.0))
        hsv[..., 1] = np.clip(hsv[..., 1] * sat_mul, 0.0, 0.92)
        out = hsv_to_rgb(hsv)

    # Optional subtle warm golden-amber glow around inner collarette (rho ~ 0.10..0.42)
    if collarette_warm > 0.0:
        w_col = np.exp(-(((rho - 0.24) / 0.18) ** 2)) * collarette_warm
        warm = np.array([1.14, 0.96, 0.72], dtype=np.float32)[None, None, :]
        out = out * (1.0 - w_col[..., None] + w_col[..., None] * warm)

    # Soft dark limbal ring near outer edge (rho ~ 0.80..1.00)
    if limbal_darken > 0.0:
        w_lim = smoothstep(0.76, 0.98, rho)
        out = out * (1.0 - limbal_darken * w_lim[..., None])
        if limbal_tint is not None:
            lt = np.array(limbal_tint, dtype=np.float32)[None, None, :]
            out = out * (1.0 - 0.35 * w_lim[..., None]) + lt * (0.35 * w_lim[..., None])

    return np.clip(out, 0.0, 1.0)


def generate_sclera_and_veins(size: int) -> tuple[np.ndarray, np.ndarray]:
    """Generate realistic off-white sclera RGB and subtle vein density/height mask.

    - Off-white near iris: sRGB ~(225, 214, 208) = (0.882, 0.839, 0.816).
    - Slightly pink toward the back and at the inner/outer horizontal corners.
    - Fine, soft branching episcleral veins that become denser away from the iris.
    - Clean plain pinkish off-white beyond theta = 1.6.
    """
    coords = (np.arange(size, dtype=np.float32) + 0.5) / size
    u_g, v_g = np.meshgrid(coords, 1.0 - coords)  # v=1 at top, v=0 at bottom
    du = u_g - 0.5
    dv = v_g - 0.5
    r = np.sqrt(du * du + dv * dv)
    phi = np.arctan2(dv, du)
    theta = math.pi * np.power(np.clip(2.0 * r, 0.0, 1.0), 1.0 / 0.7)

    # The white of a healthy eye is a nearly neutral light grey. Only its corners are pink and slightly yellow.
    base_white = np.array([222.0 / 255.0, 218.0 / 255.0, 214.0 / 255.0], dtype=np.float32)
    # Slightly pinker toward back & corners (healthy conjunctiva, NOT bloodshot)
    pink_back = np.array([214.0 / 255.0, 172.0 / 255.0, 162.0 / 255.0], dtype=np.float32)
    pink_corner = np.array([220.0 / 255.0, 180.0 / 255.0, 168.0 / 255.0], dtype=np.float32)

    # Smooth radial pink shift from iris (theta=0.72) to back (theta=1.55) so visible white stays clean off-white
    t_back = smoothstep(0.92, 1.45, theta)
    # Horizontal corner warmth (strongest along horizontal midline cos^2(phi) at theta 0.78..1.48)
    horiz_lobe = (np.cos(phi) ** 2) ** 1.65
    inner_boost = 0.85 + 0.30 * smoothstep(-0.3, 0.8, np.cos(phi))
    t_corner = horiz_lobe * inner_boost * smoothstep(0.78, 1.16, theta) * (1.0 - 0.35 * smoothstep(1.45, 1.65, theta))

    sclera = base_white[None, None, :] * (1.0 - t_back[..., None]) + pink_back[None, None, :] * t_back[..., None]
    sclera = sclera * (1.0 - 0.62 * t_corner[..., None]) + pink_corner[None, None, :] * (0.62 * t_corner[..., None])

    # Subtle biological collagen / episcleral color variation (fades out cleanly before theta=1.6)
    active_mask = 1.0 - smoothstep(1.48, 1.60, theta)
    mottle = fbm_noise(size, size, seed=4201, octaves=[(16, 0.45), (48, 0.35), (128, 0.20)])
    sclera_var = (mottle - 0.5) * 0.032 * active_mask
    sclera[..., 0] += sclera_var * 0.85
    sclera[..., 1] += sclera_var * 1.05
    sclera[..., 2] += sclera_var * 1.15

    # Faint cool bluish-grey translucency right at the limbal transition (r in 0.141..0.165)
    limbal_halo = np.exp(-(((r - (R_IRIS + 0.005)) / 0.011) ** 2)) * (r >= R_IRIS * 0.96)
    cool_tint = np.array([0.78, 0.80, 0.83], dtype=np.float32)
    sclera = sclera * (1.0 - 0.20 * limbal_halo[..., None]) + cool_tint[None, None, :] * (0.20 * limbal_halo[..., None])

    # Procedural fine, soft, branching episcleral veins (denser away from iris, fading before limbus & theta=1.6)
    vein_canvas = np.zeros((size, size), dtype=np.float32)
    rng = np.random.default_rng(7712)

    def draw_vein_branch(
        x0: float, y0: float, angle: float, length_px: float,
        width_px: float, intensity: float, depth: int
    ) -> None:
        steps = max(14, int(length_px / 3.0))
        step_len = length_px / steps
        x, y, ang = x0, y0, angle
        w_cur = width_px
        int_cur = intensity
        # Gentle meandering curvature
        turn_bias = float(rng.normal(0.0, 0.025))
        for s in range(steps):
            frac = s / max(steps - 1, 1)
            # Check distance from center
            dx_c = (x / size) - 0.5
            dy_c = (1.0 - y / size) - 0.5
            r_here = math.hypot(dx_c, dy_c)
            if r_here < R_IRIS * 1.04 or r_here > R_PLAIN * 1.02:
                break

            # Slight organic wiggle (real conjunctival capillaries are subtly tortuous)
            ang += turn_bias + float(rng.normal(0.0, 0.13))
            # Gently steer inward toward the iris region without pointing straight radially
            inward_ang = math.atan2(-dy_c, -dx_c)
            diff = (inward_ang - ang + math.pi) % (2.0 * math.pi) - math.pi
            ang += 0.055 * diff

            nx = x + step_len * math.cos(ang)
            ny = y - step_len * math.sin(ang)

            # Fade smoothly as vein approaches the iris or nears its tip
            iris_fade = float(np.clip((r_here - R_IRIS * 1.05) / 0.045, 0.0, 1.0))
            outer_fade = float(np.clip((R_PLAIN * 0.99 - r_here) / 0.025, 0.0, 1.0))
            tip_fade = 1.0 - 0.72 * (frac ** 1.3)
            val = int_cur * iris_fade * outer_fade * tip_fade
            rad = max(0.55, w_cur * (1.0 - 0.58 * frac))

            # Rasterize short segment into local bbox
            pad = int(math.ceil(rad + 2.0))
            bx0 = max(0, int(min(x, nx)) - pad)
            bx1 = min(size, int(max(x, nx)) + pad + 1)
            by0 = max(0, int(min(y, ny)) - pad)
            by1 = min(size, int(max(y, ny)) + pad + 1)
            if bx1 > bx0 and by1 > by0:
                gx = np.arange(bx0, bx1, dtype=np.float32)[None, :] + 0.5
                gy = np.arange(by0, by1, dtype=np.float32)[:, None] + 0.5
                vx, vy = nx - x, ny - y
                l2 = vx * vx + vy * vy + 1e-6
                t = np.clip(((gx - x) * vx + (gy - y) * vy) / l2, 0.0, 1.0)
                dist = np.sqrt((gx - (x + t * vx)) ** 2 + (gy - (y + t * vy)) ** 2 + 1e-12)
                cov = np.exp(-0.5 * ((dist / max(rad, 0.45)) ** 2)) * val
                vein_canvas[by0:by1, bx0:bx1] = np.maximum(vein_canvas[by0:by1, bx0:bx1], cov)

            # Spawn delicate child branches
            if depth < 3 and 0.16 < frac < 0.82 and rng.random() < (0.14 if depth == 0 else 0.09):
                side = 1.0 if rng.random() < 0.5 else -1.0
                child_ang = ang + side * float(rng.uniform(0.32, 0.78))
                draw_vein_branch(
                    nx, ny, child_ang,
                    length_px * float(rng.uniform(0.38, 0.65)),
                    w_cur * float(rng.uniform(0.58, 0.75)),
                    int_cur * float(rng.uniform(0.62, 0.80)),
                    depth + 1,
                )

            x, y = nx, ny

    # Seed main episcleral trunks originating primarily from nasal & temporal horizontal quadrants
    # (real human eyes have vessels sweeping in from inner/outer corners, very sparse directly above/below iris)
    n_trunks = 48
    for i in range(n_trunks):
        side = 0.0 if (i % 2 == 0) else math.pi
        if i < 42:
            ang_pos = side + float(rng.normal(0.0, 0.44))
        else:
            # Sparse fine vessels tucked far back in upper/lower regions
            ang_pos = side + float(rng.normal(0.0, 0.85))

        theta0 = float(rng.uniform(1.00, 1.45))
        r0 = 0.5 * ((theta0 / math.pi) ** 0.7)
        x0 = (0.5 + r0 * math.cos(ang_pos)) * size
        y0 = (0.5 - r0 * math.sin(ang_pos)) * size
        start_dir = ang_pos + math.pi + float(rng.normal(0.0, 0.42))
        length = float(rng.uniform(170.0, 400.0))
        width = float(rng.uniform(0.80, 1.45))
        inten = float(rng.uniform(0.35, 0.95))
        draw_vein_branch(x0, y0, start_dir, length, width, inten, depth=0)

    # Extra fine feathery capillary tufts further away from iris (theta ~ 1.12..1.52) along horizontal corners
    for _ in range(64):
        side = 0.0 if rng.random() < 0.5 else math.pi
        ang_pos = side + float(rng.normal(0.0, 0.52))
        theta0 = float(rng.uniform(0.80, 1.45))
        r0 = 0.5 * ((theta0 / math.pi) ** 0.7)
        x0 = (0.5 + r0 * math.cos(ang_pos)) * size
        y0 = (0.5 - r0 * math.sin(ang_pos)) * size
        start_dir = ang_pos + math.pi + float(rng.normal(0.0, 0.58))
        draw_vein_branch(
            x0, y0, start_dir,
            float(rng.uniform(70.0, 175.0)),
            float(rng.uniform(0.60, 1.05)),
            float(rng.uniform(0.24, 0.48)),
            depth=1,
        )

    # Soften veins slightly for subsurface conjunctival look (fine core + delicate scatter halo)
    vein_sharp = ndimage.gaussian_filter(vein_canvas, sigma=0.75)
    vein_soft = ndimage.gaussian_filter(vein_canvas, sigma=2.6)
    vein_mix = np.clip(0.62 * vein_sharp + 0.40 * vein_soft, 0.0, 1.0)
    # Increase density/visibility smoothly away from the iris, zero beyond theta = 1.6
    radial_density = smoothstep(0.54, 0.98, theta) * (1.0 - smoothstep(1.48, 1.60, theta))
    vein_vis = np.clip(vein_mix * radial_density * 0.62, 0.0, 0.46)

    # Muted healthy episcleral vessel tint (soft rosy-coral, never harsh red)
    vein_col = np.array([0.72, 0.33, 0.30], dtype=np.float32)[None, None, :]
    sclera = sclera * (1.0 - vein_vis[..., None]) + vein_col * vein_vis[..., None]

    # Clean plain color beyond theta = 1.6
    plain_blend = smoothstep(1.54, 1.62, theta)
    sclera = sclera * (1.0 - plain_blend[..., None]) + pink_back[None, None, :] * plain_blend[..., None]

    # Subtle sclera height unevenness (collagen micro-wave + tiny vessel relief)
    sclera_h = (
        0.50
        + (mottle - 0.5) * 0.06 * active_mask
        + vein_sharp * radial_density * 0.05
    ).astype(np.float32)

    return np.clip(sclera, 0.0, 1.0), sclera_h


def composite_eye(
    polar_iris: np.ndarray,
    sclera_rgb: np.ndarray,
    r_grid: np.ndarray,
    phi_grid: np.ndarray,
) -> np.ndarray:
    """Map polar iris strip onto the exact disc (r_pupil..r_iris) and blend seamlessly with sclera."""
    n_rad, n_ang, _ = polar_iris.shape

    # Map r in [R_PUPIL, R_IRIS] -> polar row in [0, n_rad - 1]
    rho_norm = (r_grid - R_PUPIL) / (R_IRIS - R_PUPIL)
    rad_coord = np.clip(rho_norm, 0.0, 1.0) * (n_rad - 1)
    ang_coord = ((phi_grid % (2.0 * math.pi)) / (2.0 * math.pi)) * n_ang

    # Only evaluate polar sampling inside bounding box of iris disc (+ margin) for speed & low memory
    half = SIZE // 2
    rad_px = int(math.ceil((R_IRIS + 0.015) * SIZE)) + 4
    y0, y1 = half - rad_px, half + rad_px
    x0, x1 = half - rad_px, half + rad_px

    sub_rad = rad_coord[y0:y1, x0:x1]
    sub_ang = ang_coord[y0:y1, x0:x1]
    sub_r = r_grid[y0:y1, x0:x1]

    # Wrap columns cleanly by appending 2 wrap columns on each side
    padded = np.concatenate([polar_iris[:, -2:, :], polar_iris, polar_iris[:, :2, :]], axis=1)
    iris_patch = np.empty((y1 - y0, x1 - x0, 3), dtype=np.float32)
    for c in range(3):
        iris_patch[..., c] = ndimage.map_coordinates(
            padded[..., c], [sub_rad, sub_ang + 2.0], order=3, mode="nearest"
        )
    iris_patch = np.clip(iris_patch, 0.0, 1.0)

    # Pure deep dark pupil inside R_PUPIL with a crisp-yet-organic 2.5 px antialiased ruff edge
    pupil_col = np.array([0.010, 0.010, 0.012], dtype=np.float32)[None, None, :]
    w_pupil = 1.0 - smoothstep(R_PUPIL * 0.965, R_PUPIL * 1.025, sub_r)
    iris_patch = iris_patch * (1.0 - w_pupil[..., None]) + pupil_col * w_pupil[..., None]

    # Soft realistic limbal edge blend into the sclera (centers right at R_IRIS = 0.141)
    w_iris = 1.0 - smoothstep(R_IRIS - 0.0045, R_IRIS + 0.0055, sub_r)

    out = sclera_rgb.copy()
    out[y0:y1, x0:x1] = (
        iris_patch * w_iris[..., None]
        + out[y0:y1, x0:x1] * (1.0 - w_iris[..., None])
    )
    return np.clip(out, 0.0, 1.0)


def build_eye_height_and_normal(
    polar_ref: np.ndarray,
    sclera_h: np.ndarray,
    r_grid: np.ndarray,
    phi_grid: np.ndarray,
) -> tuple[np.ndarray, np.ndarray]:
    """Build 16-bit iris + sclera height map and OpenGL tangent-space normal map."""
    n_rad, n_ang, _ = polar_ref.shape
    lum = 0.299 * polar_ref[..., 0] + 0.587 * polar_ref[..., 1] + 0.114 * polar_ref[..., 2]

    # Extract multi-scale trabecular fiber & collarette relief from iris luminance
    low = ndimage.gaussian_filter(lum, sigma=(16.0, 36.0), mode=("nearest", "wrap"))
    mid = ndimage.gaussian_filter(lum, sigma=(3.0, 5.0), mode=("nearest", "wrap"))
    fine = lum - mid
    fibers = (mid - low) * 0.70 + fine * 1.15

    # Normalize fiber relief into [-0.36, +0.36] around 0.50, tapering cleanly at pupil & limbus
    p98 = float(np.percentile(np.abs(fibers), 98)) + 1e-5
    fibers = np.clip(fibers / p98, -1.2, 1.2) * 0.30

    rho = np.linspace(0.0, 1.0, n_rad, dtype=np.float32)[:, None]
    # Subtle anatomical iris bowl + raised collarette ring (rho ~ 0.28)
    collarette_ridge = 0.08 * np.exp(-(((rho - 0.27) / 0.09) ** 2))
    iris_env = smoothstep(0.02, 0.12, rho) * (1.0 - smoothstep(0.84, 0.98, rho))
    polar_h = np.clip(0.50 + (fibers + collarette_ridge) * iris_env, 0.05, 0.95).astype(np.float32)

    # Map polar height into the iris disc
    half = SIZE // 2
    rad_px = int(math.ceil((R_IRIS + 0.015) * SIZE)) + 4
    y0, y1 = half - rad_px, half + rad_px
    x0, x1 = half - rad_px, half + rad_px

    sub_r = r_grid[y0:y1, x0:x1]
    sub_rad = np.clip((sub_r - R_PUPIL) / (R_IRIS - R_PUPIL), 0.0, 1.0) * (n_rad - 1)
    sub_ang = ((phi_grid[y0:y1, x0:x1] % (2.0 * math.pi)) / (2.0 * math.pi)) * n_ang

    padded = np.concatenate([polar_h[:, -2:], polar_h, polar_h[:, :2]], axis=1)
    iris_h_patch = ndimage.map_coordinates(padded, [sub_rad, sub_ang + 2.0], order=3, mode="nearest")

    # Pupil sits slightly recessed and flat
    w_pupil = 1.0 - smoothstep(R_PUPIL * 0.95, R_PUPIL * 1.04, sub_r)
    iris_h_patch = iris_h_patch * (1.0 - w_pupil) + 0.42 * w_pupil

    w_iris = 1.0 - smoothstep(R_IRIS - 0.005, R_IRIS + 0.006, sub_r)
    height = sclera_h.copy()
    height[y0:y1, x0:x1] = iris_h_patch * w_iris + height[y0:y1, x0:x1] * (1.0 - w_iris)
    height = np.clip(height, 0.0, 1.0).astype(np.float32)

    # OpenGL normal map: stronger in iris for tactile stromal fibers, delicate on sclera
    n_iris = height_to_opengl_normal(height, strength=4.2)
    n_sclera = height_to_opengl_normal(height, strength=1.4)
    iris_mask_full = (1.0 - smoothstep(R_IRIS - 0.004, R_IRIS + 0.008, r_grid))[..., None]
    normal = n_iris * iris_mask_full + n_sclera * (1.0 - iris_mask_full)
    # Re-normalize blended normal vectors
    v = normal * 2.0 - 1.0
    v /= np.maximum(np.linalg.norm(v, axis=-1, keepdims=True), 1e-8)
    normal = 0.5 * (v + 1.0)

    return height, normal.astype(np.float32)


def build_all_eyes() -> None:
    ensure_dirs()
    required = {
        "blue_grey": SOURCES_DIR / "iris_src_blue_grey.png",
        "green": SOURCES_DIR / "iris_src_green.png",
        "amber": SOURCES_DIR / "iris_src_amber.png",
        "dark_brown": SOURCES_DIR / "iris_src_dark_brown.png",
    }
    for k, p in required.items():
        if not p.is_file():
            raise FileNotFoundError(f"Missing iris source for {k}: {p}")

    # Extract clean, de-lit, seamless polar strips from the 4 macro sources
    p_bg = extract_polar_iris(required["blue_grey"])
    p_gr = extract_polar_iris(required["green"])
    p_am = extract_polar_iris(required["amber"])
    p_db = extract_polar_iris(required["dark_brown"])

    # Build the iris variants with real stromal diversity and authentic radial color shifts
    n_rad = p_bg.shape[0]
    rho = np.linspace(0.0, 1.0, n_rad, dtype=np.float32)[:, None, None]

    # Hazel: warm olive-brown collarette smoothly radiating into mossy green outer stroma
    w_hazel_outer = smoothstep(0.24, 0.68, rho)
    # Real hazel is an olive brown. The game's tone curve makes colours stronger, so a full green would glow.
    olive = shift_polar(p_gr, 64.0, flip_ang=True)
    olive = (0.45 * olive + 0.55 * olive.mean(-1, keepdims=True)) * np.array([1.06, 0.94, 0.72], dtype=np.float32)
    p_hazel_mix = (
        shift_polar(p_am, -48.0) * (1.0 - w_hazel_outer) * np.array([0.88, 0.86, 0.80], dtype=np.float32)
        + olive * w_hazel_outer
    )

    # Grey-green, Bastila's colour: a cool grey-green iris with a little amber around the pupil and a dark ring around it all.
    grey = shift_polar(p_bg, 40.0)
    green = shift_polar(p_gr, 150.0, flip_ang=True)
    p_grey_green = 0.62 * (0.30 * grey + 0.70 * grey.mean(-1, keepdims=True)) + 0.38 * (0.75 * green + 0.25 * green.mean(-1, keepdims=True))

    # Light brown: rich warm honey-caramel stroma blending amber fibers with chestnut depth
    p_lbrown_mix = 0.66 * shift_polar(p_am, 112.0, flip_ang=True) + 0.34 * shift_polar(p_db, -35.0)

    variants: dict[str, np.ndarray] = {
        # For Bastila: cool grey-blue with a slightly darker soft limbal ring
        "blue_grey": grade_polar(
            p_bg, rgb_mul=(0.94, 0.99, 1.06), sat_mul=0.92, val_gamma=1.02, val_mul=1.00,
            limbal_darken=0.22, limbal_tint=(0.14, 0.19, 0.25),
        ),
        "blue": grade_polar(
            shift_polar(p_bg, 95.0, flip_ang=True),
            rgb_mul=(0.82, 0.99, 1.18), sat_mul=1.14, val_gamma=0.96, val_mul=1.04,
            limbal_darken=0.20, limbal_tint=(0.11, 0.19, 0.32),
        ),
        "green": grade_polar(
            p_gr, rgb_mul=(0.92, 1.05, 0.90), sat_mul=1.04, val_gamma=1.00, val_mul=1.01,
            limbal_darken=0.16, limbal_tint=(0.12, 0.18, 0.14),
        ),
        "hazel": grade_polar(
            p_hazel_mix, rgb_mul=(0.98, 0.97, 0.86), sat_mul=0.90, val_gamma=1.02, val_mul=1.00,
            limbal_darken=0.18, limbal_tint=(0.14, 0.16, 0.11), collarette_warm=0.10,
        ),
        "light_brown": grade_polar(
            p_lbrown_mix, rgb_mul=(1.02, 0.92, 0.82), sat_mul=0.90, val_gamma=1.08, val_mul=0.96,
            limbal_darken=0.16, limbal_tint=(0.14, 0.09, 0.06),
        ),
        "dark_brown": grade_polar(
            p_db, rgb_mul=(1.04, 0.95, 0.88), sat_mul=0.94, val_gamma=0.94, val_mul=1.08,
            limbal_darken=0.14, limbal_tint=(0.08, 0.05, 0.04),
        ),
        "grey": grade_polar(
            shift_polar(p_bg, -125.0),
            rgb_mul=(0.98, 1.00, 1.03), sat_mul=0.34, val_gamma=0.98, val_mul=1.06,
            limbal_darken=0.24, limbal_tint=(0.17, 0.19, 0.21),
        ),
        "grey_green": grade_polar(
            p_grey_green, rgb_mul=(0.98, 1.02, 1.01), sat_mul=0.5, val_gamma=1.12, val_mul=1.12,
            limbal_darken=0.62, limbal_tint=(0.10, 0.13, 0.13), collarette_warm=0.42,
        ),
        "amber": grade_polar(
            p_am, rgb_mul=(1.02, 0.99, 0.82), sat_mul=0.92, val_gamma=0.98, val_mul=1.03,
            limbal_darken=0.18, limbal_tint=(0.18, 0.13, 0.07), collarette_warm=0.06,
        ),
    }

    # Build shared coordinate grids and sclera once
    coords = (np.arange(SIZE, dtype=np.float32) + 0.5) / SIZE
    u_g, v_g = np.meshgrid(coords, 1.0 - coords)
    du, dv = u_g - 0.5, v_g - 0.5
    r_grid = np.sqrt(du * du + dv * dv)
    phi_grid = np.arctan2(dv, du)

    sclera_rgb, sclera_h = generate_sclera_and_veins(SIZE)

    sheet_tiles: list[tuple[str, Image.Image]] = []
    macro_tiles: list[tuple[str, Image.Image]] = []

    for name, polar in variants.items():
        eye_rgb = composite_eye(polar, sclera_rgb, r_grid, phi_grid)
        out_path = SHARED_DIR / f"eye_{name}_color.png"
        save_rgb_png(out_path, eye_rgb)

        im_full = Image.fromarray(np.clip(np.rint(eye_rgb * 255.0), 0, 255).astype(np.uint8))
        # Crop central visible region (covering theta up to ~1.45) for crisp inspection
        c0, c1 = SIZE // 2 - 640, SIZE // 2 + 640
        sheet_tiles.append((f"eye_{name}_color", im_full.crop((c0, c0, c1, c1))))
        # Tight iris macro crop (768x768 around the 577 px iris)
        m0, m1 = SIZE // 2 - 384, SIZE // 2 + 384
        macro_tiles.append((f"{name} (iris macro)", im_full.crop((m0, m0, m1, m1))))
        print(f"Wrote {out_path.name}")

    # Build 16-bit height and OpenGL normal maps
    height, normal = build_eye_height_and_normal(p_bg, sclera_h, r_grid, phi_grid)
    save_height16_png(SHARED_DIR / "eye_height.png", height)
    save_rgb_png(SHARED_DIR / "eye_normal.png", normal)
    print("Wrote eye_height.png (16-bit) and eye_normal.png (OpenGL)")

    # Add height & normal tiles to check sheet
    c0, c1 = SIZE // 2 - 640, SIZE // 2 + 640
    h_im = Image.fromarray(np.clip(np.rint(height * 255.0), 0, 255).astype(np.uint8), mode="L").convert("RGB")
    n_im = Image.fromarray(np.clip(np.rint(normal * 255.0), 0, 255).astype(np.uint8))
    sheet_tiles.append(("eye_height (16-bit vis)", h_im.crop((c0, c0, c1, c1))))
    sheet_tiles.append(("eye_normal (OpenGL)", n_im.crop((c0, c0, c1, c1))))

    sheet = make_contact_sheet(sheet_tiles, cols=5, tile_w=512, tile_h=512)
    sheet.save(CHECKS_DIR / "check_eyes.png", optimize=True)
    macro_sheet = make_contact_sheet(macro_tiles, cols=4, tile_w=512, tile_h=512)
    macro_sheet.save(CHECKS_DIR / "check_eyes_macro.png", optimize=True)
    print(f"Wrote check sheets: {CHECKS_DIR / 'check_eyes.png'} and {CHECKS_DIR / 'check_eyes_macro.png'}")


if __name__ == "__main__":
    build_all_eyes()
