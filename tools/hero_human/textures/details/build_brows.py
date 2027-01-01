"""Generates photorealistic eyebrow RGBA and 16-bit height textures (2048 x 1024).

Physical mapping:
  u in [0, 1] -> 62 mm wide (u = 0 inner/nose end, u = 1 outer/temple end)
  v in [0, 1] -> 26 mm tall (v = 0 lower edge, v = 1 upper edge; image top is v = 1)

Hair anatomy:
  - 550 to 1100 individual curved, tapered hairs per style (4 to 9 mm long, 0.03 to 0.06 mm thick).
  - A soft shade under the hairs, as thick as they are dense, stands for the shadow and the short hairs between them.
  - Rendered at 4x supersampling (8192 x 4096) and area-downsampled to 2048 x 1024.
  - Neutral grey RGB hair brightness (~0.35 to 0.75, darker at roots, per-hair variation).
  - Alpha holds hair coverage; transparent pixels carry dilated hair RGB to avoid mip halos.
  - Companion 16-bit height map `<style>_height.png`.

Run:
  python tools/hero_human/textures/details/build_brows.py
"""
from __future__ import annotations

import math
import sys
from dataclasses import dataclass
from pathlib import Path

import numpy as np
from PIL import Image
from scipy import ndimage

from detail_utils import (
    CHECKS_DIR,
    SHARED_DIR,
    ensure_dirs,
    make_contact_sheet,
    rasterize_strands_4x,
    save_height16_png,
    save_rgba_png,
)

W, H = 2048, 1024
# The numbers in the styles are for a drawing with fewer and thicker hairs. These turn them into those of a real brow.
MORE, FINER, SHORTER, SHADE = 2.2, 0.70, 0.80, 0.30
WIDTH_MM = 62.0
HEIGHT_MM = 26.0
PX_PER_MM_X = W / WIDTH_MM
PX_PER_MM_Y = H / HEIGHT_MM


@dataclass
class BrowStyle:
    name: str
    seed: int
    n_hairs: int
    n_vellus: int
    u_start: float
    u_end: float
    arch_u: float
    arch_lift_mm: float
    tail_drop_mm: float
    head_y_mm: float
    body_half_h_mm: float
    head_half_h_mm: float
    tail_half_h_mm: float
    len_min_mm: float
    len_max_mm: float
    thick_min_mm: float
    thick_max_mm: float
    bright_lo: float
    bright_hi: float
    root_darken: float
    tidy: float          # 0 = wild/bushy, 1 = very groomed
    male_straight: bool = False
    head_soft: float = 0.08  # the share of the brow's length over which its inner end fades in


STYLES: list[BrowStyle] = [
    BrowStyle(
        name="brow_natural", seed=101, n_hairs=410, n_vellus=55,
        u_start=0.10, u_end=0.90, arch_u=0.66, arch_lift_mm=3.5, tail_drop_mm=1.8,
        head_y_mm=11.4, body_half_h_mm=4.1, head_half_h_mm=4.2, tail_half_h_mm=1.0,
        len_min_mm=5.4, len_max_mm=10.2, thick_min_mm=0.056, thick_max_mm=0.076,
        bright_lo=0.40, bright_hi=0.72, root_darken=0.74, tidy=0.70,
    ),
    BrowStyle(
        # For Bastila: straight, fairly full, dark, tidy, thin tail
        name="brow_straight_dark", seed=202, n_hairs=475, n_vellus=35,
        u_start=0.10, u_end=0.89, arch_u=0.70, arch_lift_mm=1.6, tail_drop_mm=1.1,
        head_y_mm=12.4, body_half_h_mm=4.2, head_half_h_mm=4.2, tail_half_h_mm=0.70,
        len_min_mm=5.6, len_max_mm=10.4, thick_min_mm=0.060, thick_max_mm=0.080,
        bright_lo=0.33, bright_hi=0.56, root_darken=0.72, tidy=0.88,
    ),
    BrowStyle(
        name="brow_arched", seed=303, n_hairs=380, n_vellus=45,
        u_start=0.10, u_end=0.90, arch_u=0.65, arch_lift_mm=5.2, tail_drop_mm=2.5,
        head_y_mm=10.6, body_half_h_mm=3.6, head_half_h_mm=3.8, tail_half_h_mm=0.80,
        len_min_mm=5.2, len_max_mm=9.6, thick_min_mm=0.054, thick_max_mm=0.074,
        bright_lo=0.39, bright_hi=0.72, root_darken=0.75, tidy=0.82,
    ),
    BrowStyle(
        name="brow_thin", seed=404, n_hairs=285, n_vellus=30,
        u_start=0.11, u_end=0.89, arch_u=0.67, arch_lift_mm=3.7, tail_drop_mm=1.7,
        head_y_mm=11.4, body_half_h_mm=2.4, head_half_h_mm=2.6, tail_half_h_mm=0.60,
        len_min_mm=5.0, len_max_mm=8.6, thick_min_mm=0.050, thick_max_mm=0.068,
        bright_lo=0.40, bright_hi=0.72, root_darken=0.76, tidy=0.88,
    ),
    BrowStyle(
        name="brow_full", seed=505, n_hairs=495, n_vellus=70,
        u_start=0.09, u_end=0.91, arch_u=0.66, arch_lift_mm=3.2, tail_drop_mm=1.6,
        head_y_mm=11.6, body_half_h_mm=5.2, head_half_h_mm=5.3, tail_half_h_mm=1.55,
        len_min_mm=5.8, len_max_mm=11.4, thick_min_mm=0.058, thick_max_mm=0.080,
        bright_lo=0.38, bright_hi=0.71, root_darken=0.72, tidy=0.60,
    ),
    BrowStyle(
        name="brow_male", seed=606, n_hairs=455, n_vellus=65,
        u_start=0.09, u_end=0.91, arch_u=0.70, arch_lift_mm=1.3, tail_drop_mm=1.2,
        head_y_mm=12.4, body_half_h_mm=4.7, head_half_h_mm=4.8, tail_half_h_mm=1.9,
        len_min_mm=5.8, len_max_mm=11.4, thick_min_mm=0.060, thick_max_mm=0.080,
        bright_lo=0.37, bright_hi=0.70, root_darken=0.72, tidy=0.52, male_straight=True,
    ),
    BrowStyle(
        name="brow_male_heavy", seed=707, n_hairs=500, n_vellus=80,
        u_start=0.08, u_end=0.92, arch_u=0.70, arch_lift_mm=1.1, tail_drop_mm=1.4,
        head_y_mm=12.5, body_half_h_mm=5.7, head_half_h_mm=5.8, tail_half_h_mm=2.4,
        len_min_mm=6.2, len_max_mm=11.8, thick_min_mm=0.062, thick_max_mm=0.082,
        bright_lo=0.35, bright_hi=0.68, root_darken=0.70, tidy=0.38, male_straight=True,
    ),
    BrowStyle(
        name="brow_sparse", seed=808, n_hairs=260, n_vellus=45,
        u_start=0.11, u_end=0.88, arch_u=0.65, arch_lift_mm=2.9, tail_drop_mm=1.7,
        head_y_mm=11.8, body_half_h_mm=3.7, head_half_h_mm=3.9, tail_half_h_mm=0.95,
        len_min_mm=5.0, len_max_mm=9.0, thick_min_mm=0.050, thick_max_mm=0.066,
        bright_lo=0.42, bright_hi=0.75, root_darken=0.76, tidy=0.62,
    ),
    BrowStyle(
        # For Bastila: slim, with an inner end that fades out softly and an arch far out
        name="brow_soft", seed=909, n_hairs=350, n_vellus=60,
        u_start=0.10, u_end=0.92, arch_u=0.68, arch_lift_mm=3.6, tail_drop_mm=1.6,
        head_y_mm=11.5, body_half_h_mm=3.0, head_half_h_mm=2.9, tail_half_h_mm=0.55,
        len_min_mm=4.8, len_max_mm=8.8, thick_min_mm=0.052, thick_max_mm=0.072,
        bright_lo=0.36, bright_hi=0.62, root_darken=0.74, tidy=0.84, head_soft=0.34,
    ),
    BrowStyle(
        # For Bastila 2.0: a full, groomed brow that rises to a clear arch and ends in a fine tail
        name="brow_lifted", seed=911, n_hairs=640, n_vellus=40,
        u_start=0.11, u_end=0.91, arch_u=0.61, arch_lift_mm=5.2, tail_drop_mm=2.9,
        head_y_mm=11.4, body_half_h_mm=3.8, head_half_h_mm=3.8, tail_half_h_mm=0.50,
        len_min_mm=5.0, len_max_mm=9.2, thick_min_mm=0.054, thick_max_mm=0.074,
        bright_lo=0.40, bright_hi=0.66, root_darken=0.78, tidy=0.92, head_soft=0.27,
    ),
]


def brow_spine_y(t: float, st: BrowStyle) -> float:
    """Central spine height (mm, v-up) as a function of normalized brow length t in [0, 1]."""
    peak_t = (st.arch_u - st.u_start) / (st.u_end - st.u_start)
    if t <= peak_t:
        s = t / max(peak_t, 1e-4)
        # Smooth S-rise toward arch peak
        rise = st.arch_lift_mm * (0.5 - 0.5 * math.cos(math.pi * (s ** 0.92)))
        return st.head_y_mm + rise
    else:
        s = (t - peak_t) / max(1.0 - peak_t, 1e-4)
        drop = (st.arch_lift_mm + st.tail_drop_mm) * (s ** 1.45)
        return st.head_y_mm + st.arch_lift_mm - drop


def brow_half_height(t: float, st: BrowStyle) -> tuple[float, float]:
    """Return (lower_half_mm, upper_half_mm) around the spine at normalized t in [0, 1]."""
    peak_t = (st.arch_u - st.u_start) / (st.u_end - st.u_start)
    if t < 0.16:
        s = t / 0.16
        # Soft tapered head start
        lead = 0.65 + 0.35 * math.sin(0.5 * math.pi * s)
        h = (st.head_half_h_mm * (1.0 - 0.5 * s) + st.body_half_h_mm * (0.5 * s)) * lead
    elif t <= peak_t:
        s = (t - 0.16) / max(peak_t - 0.16, 1e-4)
        h = st.body_half_h_mm * (1.0 - 0.18 * (s ** 1.3))
    else:
        s = (t - peak_t) / max(1.0 - peak_t, 1e-4)
        h = st.body_half_h_mm * 0.82 * ((1.0 - s) ** 0.85) + st.tail_half_h_mm * (s ** 0.85)
        if t > 0.92:
            tip_fade = max(0.25, 1.0 - ((t - 0.92) / 0.08) * 0.72)
            h *= tip_fade
    # Lower edge lifts slightly more cleanly under arch; upper edge is slightly fuller in body
    lower_h = h * (0.92 if not st.male_straight else 0.98)
    upper_h = h * (1.08 if not st.male_straight else 1.04)
    return lower_h, upper_h


def spine_slope_angle(t: float, st: BrowStyle) -> float:
    """Tangent angle (radians) of the brow spine at t."""
    eps = 0.01
    t0 = max(0.0, t - eps)
    t1 = min(1.0, t + eps)
    dx = (t1 - t0) * (st.u_end - st.u_start) * WIDTH_MM
    dy = brow_spine_y(t1, st) - brow_spine_y(t0, st)
    return math.atan2(dy, dx)


def generate_brow_strands(st: BrowStyle) -> list[dict]:
    rng = np.random.default_rng(st.seed)
    strands: list[dict] = []

    brow_len_mm = (st.u_end - st.u_start) * WIDTH_MM
    u0_mm = st.u_start * WIDTH_MM

    # Stratified sampling along t for natural density (sparser at inner head and outer tip, denser in body)
    total_main = int(st.n_hairs * MORE)
    ts_base = np.linspace(0.0, 1.0, total_main)
    # Slight non-uniform warp: denser in t in [0.14, 0.72]
    ts = np.clip(ts_base + rng.normal(0.0, 0.018, size=total_main), 0.0, 1.0)
    # Rejection-like density shaping at very ends so head is feathery and tail tapers cleanly
    keep_ts = []
    for t in ts:
        if t < 0.12 and rng.random() > (0.42 + 0.58 * (t / 0.12)):
            t = rng.uniform(0.15, 0.72)
        elif t > 0.86 and rng.random() > (1.0 - 0.55 * ((t - 0.86) / 0.14)):
            t = rng.uniform(0.25, 0.80)
        keep_ts.append(float(t))

    def flow_angle_at(x_mm: float, y_mm: float) -> float:
        """Completely smooth continuous eyebrow hair-flow vector field (zero discontinuities!).

        - Inner head (t near 0): upward-outward fan (~72 deg at inner lower edge, ~46 deg at upper edge)
        - Body (t in 0.18..0.68): lower hairs sweep up-outward toward spine, upper hairs lean down-outward
        - Outer tail (t > 0.68): all hairs sweep gracefully outward and slightly down along the tail spine
        """
        t_here = float(np.clip((x_mm - u0_mm) / brow_len_mm, 0.0, 1.0))
        sp_y = brow_spine_y(t_here, st)
        lo_h, hi_h = brow_half_height(t_here, st)
        v_here = (y_mm - sp_y) / max(hi_h if y_mm >= sp_y else lo_h, 0.8)
        v_here = float(np.clip(v_here, -1.25, 1.25))

        sp_ang = spine_slope_angle(t_here, st)
        # Smooth head weight: 1.0 at t=0, smoothly decays to 0 by t~0.28 with C-infinity smoothness
        head_w = math.exp(-((t_here / 0.22) ** 1.5))

        # Body convergence toward central ridge: lower hairs (+26 deg), upper hairs (-26 deg)
        tail_calm = max(0.30, 1.0 - 1.45 * max(0.0, t_here - 0.62))
        if v_here < 0.0:
            conv = math.radians(21.0 + 9.0 * (1.0 - t_here)) * (-v_here) * tail_calm
        else:
            conv = -math.radians(20.0 + 5.0 * (1.0 - t_here)) * v_here * tail_calm
        body_ang = sp_ang + conv

        # Smooth upward-outward head fan (lower head hairs point higher ~74 deg, upper head hairs lean outward ~42 deg)
        head_ang = math.radians(66.0 - 20.0 * max(0.0, v_here) + 10.0 * max(0.0, -v_here))
        return body_ang * (1.0 - head_w) + head_ang * head_w

    def make_one_hair(t: float, is_vellus: bool) -> dict:
        spine_y = brow_spine_y(t, st)
        lo_h, hi_h = brow_half_height(t, st)

        # Vertical placement v_rel in [-1, 1] (-1 = bottom edge, +1 = top edge)
        if is_vellus:
            v_rel = float(rng.uniform(-1.12, 1.12))
        else:
            if rng.random() < 0.68:
                v_rel = float(np.clip(rng.normal(0.0, 0.50), -1.00, 1.00))
            else:
                v_rel = float(rng.uniform(-0.92, 0.92))
            v_rel *= (1.04 - 0.16 * st.tidy)

        # In the inner head (t < 0.18), place roots slightly lower in the envelope so upward-sweeping
        # hairs fill the brow height cleanly without sticking way above the upper brow contour!
        head_shift = -0.34 * math.exp(-((t / 0.14) ** 2.0))
        v_eff = float(np.clip(v_rel + head_shift, -1.05, 0.85))
        y_off = v_eff * (hi_h if v_eff >= 0 else lo_h)

        edge_jitter = (1.0 - st.tidy) * (0.85 if not is_vellus else 1.05)
        root_x = u0_mm + t * brow_len_mm + rng.normal(0.0, 0.40)
        root_y = spine_y + y_off + rng.normal(0.0, edge_jitter * 0.40)

        # Hair length (mm): shorter at head & outer tail so head hairs nest neatly inside the brow silhouette
        end_scale = 1.0
        if t < 0.18:
            end_scale = 0.52 + 0.48 * (t / 0.18)
        elif t > 0.70:
            end_scale = max(0.44, 1.0 - 0.56 * ((t - 0.70) / 0.30))
        if v_eff > 0.35:
            end_scale *= (0.90 - 0.18 * (v_eff - 0.35))

        if is_vellus:
            length_mm = float(rng.uniform(2.6, 4.8)) * end_scale
        else:
            # Hairs at the lower and upper edge are the shortest, so the edge is soft.
            length_mm = float(rng.uniform(st.len_min_mm, st.len_max_mm)) * end_scale * SHORTER * (1.0 - 0.30 * abs(v_rel) ** 2)

        # Integrate hair along the smooth continuous flow field!
        # This makes EVERY hair curve naturally into the brow stream with ZERO gaps or stiff bristles!
        n_pts = 11
        s_vals = np.linspace(0.0, 1.0, n_pts, dtype=np.float32)
        ds = length_mm / (n_pts - 1)
        xs = np.empty(n_pts, dtype=np.float32)
        ys = np.empty(n_pts, dtype=np.float32)
        xs[0], ys[0] = root_x, root_y

        ang_sigma = math.radians(3.8 + 7.5 * (1.0 - st.tidy))
        if is_vellus:
            ang_sigma *= 1.3
        ang_bias = float(rng.normal(0.0, ang_sigma))
        droop_bias = float(rng.normal(-math.radians(3.5), math.radians(4.5)))
        wave_amp = float(rng.normal(0.0, math.radians(2.2 * (1.2 - 0.5 * st.tidy))))

        cur_ang = flow_angle_at(root_x, root_y) + ang_bias
        for k in range(1, n_pts):
            sk = (k - 0.5) / (n_pts - 1)
            field_ang = flow_angle_at(float(xs[k - 1]), float(ys[k - 1]))
            # Smoothly steer each strand into the local stream (stronger on tidy brows!)
            steer = 0.24 + 0.20 * st.tidy
            cur_ang = cur_ang * (1.0 - steer) + (field_ang + ang_bias * (1.0 - 0.55 * sk)) * steer
            step_ang = cur_ang + droop_bias * (sk ** 1.3) + wave_amp * math.sin(math.pi * sk)
            xs[k] = xs[k - 1] + ds * math.cos(step_ang)
            ys[k] = ys[k - 1] + ds * math.sin(step_ang)

        # Convert mm -> 1x pixel coords (v points up -> pixel y = H - y_mm * PX_PER_MM_Y)
        pts_px = np.stack([xs * PX_PER_MM_X, H - ys * PX_PER_MM_Y], axis=1)

        # Thickness (radius in 1x pixels)
        px_per_mm = 0.5 * (PX_PER_MM_X + PX_PER_MM_Y)
        if is_vellus:
            thick_mm = float(rng.uniform(0.038, 0.050))
        else:
            thick_mm = float(rng.uniform(st.thick_min_mm * 0.75, st.thick_max_mm)) * FINER * (1.0 - 0.22 * abs(v_rel))
            if t < 0.12 or t > 0.80:
                thick_mm *= 0.88
        r0 = 0.5 * thick_mm * px_per_mm
        taper = np.where(
            s_vals < 0.08,
            0.45 + 0.55 * (s_vals / 0.08),
            np.power(np.maximum(0.0, 1.0 - np.maximum(0.0, (s_vals - 0.22) / 0.78)), 0.68),
        )
        r_px = np.maximum(r0 * taper, 0.14).astype(np.float32)

        # Neutral grey brightness: 0.35 to 0.75, varying hair-to-hair, darker at root
        base_b = float(rng.uniform(st.bright_lo, st.bright_hi))
        b_prof = base_b * (
            st.root_darken + (1.0 - st.root_darken) * np.minimum(1.0, s_vals / 0.30)
        )
        b_prof = b_prof * (0.96 + 0.08 * np.sin(math.pi * s_vals))
        b_prof = np.clip(b_prof, 0.25, 0.82).astype(np.float32)

        h_prof = (np.maximum(0.0, np.sin(math.pi * np.power(s_vals, 0.72))) ** 0.78).astype(np.float32)

        opac = float(rng.uniform(0.48, 0.72) if is_vellus else rng.uniform(0.70, 0.98))
        if t < st.head_soft:
            opac *= 0.76 + 0.24 * (t / st.head_soft) if st.head_soft <= 0.08 else 0.22 + 0.78 * (t / st.head_soft) ** 0.8

        return {
            "pts_px": pts_px,
            "r_px": r_px,
            "col": b_prof,
            "h_prof": h_prof,
            "opac": opac,
            "z_bias": float(rng.uniform(0.0, 1.0)) * (0.5 if is_vellus else 1.0),
        }

    for t in keep_ts:
        strands.append(make_one_hair(t, is_vellus=False))
    for _ in range(st.n_vellus):
        t = float(rng.uniform(0.0, 1.0))
        strands.append(make_one_hair(t, is_vellus=True))

    return strands


def build_all_brows(names: tuple[str, ...] = ()) -> None:
    ensure_dirs()
    sheet_tiles: list[tuple[str, Image.Image]] = []
    height_tiles: list[tuple[str, Image.Image]] = []

    for st in [st for st in STYLES if not names or st.name in names]:
        strands = generate_brow_strands(st)
        rgb, alpha, height = rasterize_strands_4x(W, H, strands, ss=4, rgb_is_gray=True)
        near = ndimage.gaussian_filter(alpha, 16)
        shade = SHADE * np.clip(near / 0.55, 0, 1) ** 1.3 * np.clip(0.85 + 0.6 * ndimage.gaussian_filter(np.random.default_rng(st.seed).normal(size=alpha.shape).astype(np.float32), 5) * 9, 0.4, 1.3)
        dark = 0.80 * float(np.average(rgb[..., 0], weights=alpha))
        both = alpha + shade * (1 - alpha)
        rgb = (rgb * alpha[..., None] + dark * (shade * (1 - alpha))[..., None]) / np.maximum(both, 1e-4)[..., None]
        alpha = both

        # Normalize height slightly so peak sits cleanly around 0.92 while preserving relative thickness
        h_max = float(height.max())
        if h_max > 1e-4:
            height = np.clip(height / max(h_max, 0.75) * 0.94, 0.0, 1.0)

        col_path = SHARED_DIR / f"{st.name}.png"
        h_path = SHARED_DIR / f"{st.name}_height.png"
        save_rgba_png(col_path, rgb, alpha)
        save_height16_png(h_path, height)

        # Composite onto warm neutral skin for the visual check sheet (tinted dark brown so strands read clearly)
        skin = np.array([0.78, 0.61, 0.51], dtype=np.float32)[None, None, :]
        # Multiply neutral gray brow by a natural medium-dark hair tint for preview legibility
        tint = np.array([0.36, 0.26, 0.20], dtype=np.float32)[None, None, :]
        hair_tinted = np.clip(rgb * tint * 1.45, 0.0, 1.0)
        comp = hair_tinted * alpha[..., None] + skin * (1.0 - alpha[..., None])
        sheet_tiles.append((f"{st.name} ({st.n_hairs} hairs)", Image.fromarray((comp * 255).astype(np.uint8))))

        h_vis = Image.fromarray((np.clip(height * 255.0, 0, 255)).astype(np.uint8), mode="L").convert("RGB")
        height_tiles.append((f"{st.name}_height", h_vis))

        print(f"Wrote {col_path.name} and {h_path.name} (alpha_max={alpha.max():.3f}, cov={(alpha > 0.05).mean()*100:.1f}%)")

    sheet = make_contact_sheet(sheet_tiles, cols=2, tile_w=960, tile_h=480)
    sheet.save(CHECKS_DIR / "check_brows.png", optimize=True)
    h_sheet = make_contact_sheet(height_tiles, cols=2, tile_w=960, tile_h=480)
    h_sheet.save(CHECKS_DIR / "check_brows_height.png", optimize=True)
    print(f"Wrote check sheet: {CHECKS_DIR / 'check_brows.png'}")


if __name__ == "__main__":
    build_all_brows(tuple(sys.argv[1:]))
