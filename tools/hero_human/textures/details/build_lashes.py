"""Generates photorealistic eyelash RGBA textures (2048 x 1024).

UV layout (v points up, image top is v = 1):
  - Upper half (v in [0.5, 1.0]): upper lash row (34 mm lid width x 11 mm lash length).
  - Lower half (v in [0.0, 0.5]): lower lash row (34 mm lid width x 7 mm lash length).
  - u = 0 is inner eye corner, u = 1 is outer eye corner.
  - In both halves the root sits near the lower v edge and the tips grow toward higher v.

Run:
  python tools/hero_human/textures/details/build_lashes.py
"""
from __future__ import annotations

import math
from dataclasses import dataclass

import numpy as np
from PIL import Image

from detail_utils import (
    CHECKS_DIR,
    SHARED_DIR,
    ensure_dirs,
    make_contact_sheet,
    rasterize_strands_4x,
    save_rgba_png,
)

W, H = 2048, 1024
HALF_H = H // 2
LID_W_MM = 34.0
UPPER_H_MM = 11.0
LOWER_H_MM = 7.0
PX_PER_MM_X = W / LID_W_MM
PX_PER_MM_Y_UP = HALF_H / UPPER_H_MM
PX_PER_MM_Y_LO = HALF_H / LOWER_H_MM


@dataclass
class LashStyle:
    name: str
    seed: int
    n_upper: int
    n_lower: int
    up_max_mm: float
    lo_max_mm: float
    up_thick_mm: tuple[float, float]
    lo_thick_mm: tuple[float, float]
    clump_strength: float   # 0..1 how tightly small groups lean toward a shared tip
    group_size: tuple[int, int]
    rgb_root: tuple[float, float, float]
    rgb_tip: tuple[float, float, float]
    sweep_deg: float        # max outward lean near outer corner
    opac_range: tuple[float, float]


STYLES: list[LashStyle] = [
    LashStyle(
        name="lash_natural", seed=1101, n_upper=124, n_lower=64,
        up_max_mm=8.8, lo_max_mm=4.6,
        up_thick_mm=(0.095, 0.135), lo_thick_mm=(0.055, 0.078),
        clump_strength=0.38, group_size=(2, 4),
        rgb_root=(0.095, 0.072, 0.060), rgb_tip=(0.155, 0.120, 0.098),
        sweep_deg=27.0, opac_range=(0.86, 0.98),
    ),
    LashStyle(
        name="lash_full", seed=2202, n_upper=148, n_lower=78,
        up_max_mm=9.6, lo_max_mm=5.0,
        up_thick_mm=(0.110, 0.155), lo_thick_mm=(0.062, 0.088),
        clump_strength=0.48, group_size=(2, 5),
        rgb_root=(0.078, 0.058, 0.048), rgb_tip=(0.130, 0.100, 0.082),
        sweep_deg=29.0, opac_range=(0.90, 1.00),
    ),
    LashStyle(
        # For Bastila with mascara: longer, darker, defined outer-third sweep & mascara clusters
        name="lash_long_dark", seed=3303, n_upper=142, n_lower=74,
        up_max_mm=10.3, lo_max_mm=5.2,
        up_thick_mm=(0.125, 0.175), lo_thick_mm=(0.070, 0.100),
        clump_strength=0.72, group_size=(2, 4),
        rgb_root=(0.030, 0.025, 0.024), rgb_tip=(0.050, 0.042, 0.040),
        sweep_deg=30.0, opac_range=(0.94, 1.00),
    ),
    LashStyle(
        # For men: shorter, less dramatic curl, subtler clumping, natural dark brown
        name="lash_short", seed=4404, n_upper=106, n_lower=52,
        up_max_mm=6.7, lo_max_mm=3.6,
        up_thick_mm=(0.066, 0.092), lo_thick_mm=(0.036, 0.050),
        clump_strength=0.26, group_size=(2, 3),
        rgb_root=(0.100, 0.078, 0.066), rgb_tip=(0.165, 0.132, 0.110),
        sweep_deg=26.0, opac_range=(0.82, 0.96),
    ),
]


def length_envelope(u: float, is_upper: bool) -> float:
    """Natural lash length curve along u in [0, 1] (longest at outer third u ~ 0.72-0.78)."""
    peak_u = 0.74 if is_upper else 0.70
    if u < peak_u:
        s = np.clip((u - 0.03) / max(peak_u - 0.03, 1e-4), 0.0, 1.0)
        # Short inner corner smoothly rising to outer third peak
        return float(0.32 + 0.68 * (math.sin(0.5 * math.pi * (s ** 0.78)) ** 1.1))
    else:
        s = np.clip((u - peak_u) / max(0.97 - peak_u, 1e-4), 0.0, 1.0)
        return float(1.0 - 0.36 * (s ** 1.5))


def build_row_strands(
    st: LashStyle,
    is_upper: bool,
    rng: np.random.Generator,
) -> list[dict]:
    n_target = st.n_upper if is_upper else st.n_lower
    max_mm = st.up_max_mm if is_upper else st.lo_max_mm
    thick_lo, thick_hi = st.up_thick_mm if is_upper else st.lo_thick_mm
    row_h_mm = UPPER_H_MM if is_upper else LOWER_H_MM
    px_per_mm_y = PX_PER_MM_Y_UP if is_upper else PX_PER_MM_Y_LO
    # In PNG coordinates (y down):
    #   upper half covers y in [0, 512), root at bottom of upper half (y = 512) -> grows up (y decreases)
    #   lower half covers y in [512, 1024), root at bottom of lower half (y = 1024) -> grows up (y decreases)
    y_base_px = float(HALF_H if is_upper else H)
    y_min_px = 4.0 if is_upper else float(HALF_H + 4)

    # Partition hairs into natural small groups (2-5 hairs per cluster)
    groups: list[int] = []
    remaining = n_target
    g_lo, g_hi = st.group_size
    while remaining > 0:
        gs = int(rng.integers(g_lo, g_hi + 1))
        gs = min(gs, remaining)
        groups.append(gs)
        remaining -= gs

    n_groups = len(groups)
    # Distribute cluster centers smoothly along u in [0.05, 0.88] so outer sweeping tips never clip u=1.0
    g_us = np.linspace(0.055, 0.875, n_groups) + rng.normal(0.0, 0.005, size=n_groups)
    g_us = np.clip(g_us, 0.045, 0.885)

    strands: list[dict] = []
    px_per_mm_avg = 0.5 * (PX_PER_MM_X + px_per_mm_y)

    for gu, g_count in zip(g_us, groups):
        env = length_envelope(float(gu), is_upper)
        # Graceful outward fan: near-vertical at inner corner, smoothly sweeping outward toward outer corner
        outward_deg = -7.0 * max(0.0, 1.0 - gu / 0.22) + st.sweep_deg * (max(0.0, (gu - 0.12) / 0.78) ** 1.12)
        if not is_upper:
            outward_deg *= 0.78
        cluster_ang = math.radians(90.0 - outward_deg * 0.72) + float(rng.normal(0.0, math.radians(3.5)))
        cluster_len = max_mm * env * float(rng.uniform(0.88, 1.02))
        cluster_x_mm = float(gu) * LID_W_MM
        tip_curve_ang = cluster_ang - math.radians(outward_deg * 0.52 + rng.normal(0.0, 3.0))
        cluster_tip_x = cluster_x_mm + cluster_len * math.cos(0.5 * (cluster_ang + tip_curve_ang))
        cluster_tip_y = 0.30 + cluster_len * math.sin(0.5 * (cluster_ang + tip_curve_ang))

        # Wider root spread across lid margin eliminates bald gaps while tips still gather softly into clusters
        spread_mm = 0.68 if is_upper else 0.85

        for k in range(g_count):
            rel = (k - 0.5 * (g_count - 1)) / max(g_count - 1, 1) if g_count > 1 else 0.0
            rx_mm = cluster_x_mm + rel * spread_mm + float(rng.normal(0.0, 0.16))
            rx_mm = float(np.clip(rx_mm, 1.0, LID_W_MM - 3.2))
            # Staggered follicle rows along the lid margin
            ry_mm = float(rng.uniform(0.14, 0.52 if is_upper else 0.36))

            len_scale = float(rng.uniform(0.72, 1.04))
            if k == 0 and g_count >= 3:
                len_scale = float(rng.uniform(0.94, 1.06))
            h_len = min(row_h_mm - ry_mm - 0.30, cluster_len * len_scale)
            h_len = max(1.6, h_len)

            indiv_ang = cluster_ang + float(rng.normal(0.0, math.radians(5.0 * (1.0 - 0.40 * st.clump_strength))))
            to_tip_ang = math.atan2(cluster_tip_y - ry_mm, cluster_tip_x - rx_mm)
            start_ang = indiv_ang * (1.0 - 0.30 * st.clump_strength) + to_tip_ang * (0.30 * st.clump_strength)

            # Graceful curved sweep (more realistic curved arc rather than straight spikes)
            end_outward = math.radians(14.0 + outward_deg * 0.55)
            end_ang = start_ang - end_outward * float(rng.uniform(0.70, 1.20))
            if st.clump_strength > 0.1:
                end_ang = end_ang * (1.0 - 0.50 * st.clump_strength) + (to_tip_ang - end_outward * 0.45) * (0.50 * st.clump_strength)

            n_pts = 13
            s_vals = np.linspace(0.0, 1.0, n_pts, dtype=np.float32)
            ds = h_len / (n_pts - 1)
            xs = np.empty(n_pts, dtype=np.float32)
            ys = np.empty(n_pts, dtype=np.float32)
            xs[0], ys[0] = rx_mm, ry_mm
            for i in range(1, n_pts):
                si = (i - 0.5) / (n_pts - 1)
                ang = start_ang + (end_ang - start_ang) * (si ** 1.18)
                xs[i] = xs[i - 1] + ds * math.cos(ang)
                ys[i] = ys[i - 1] + ds * math.sin(ang)

            if st.clump_strength > 0.25 and g_count > 1:
                pull = st.clump_strength * 0.44 * (s_vals ** 1.7)
                target_x = rx_mm + (cluster_tip_x - rx_mm) * (h_len / max(cluster_len, 1e-4))
                xs = xs * (1.0 - pull) + target_x * pull

            # Keep cleanly inside margins so no lash ever hits the right border
            px_x = np.clip(xs * PX_PER_MM_X, 4.0, W - 4.0)
            px_y = np.clip(y_base_px - ys * px_per_mm_y, y_min_px, y_base_px - 2.0)
            pts_px = np.stack([px_x, px_y], axis=1).astype(np.float32)

            # Radius taper: soft natural emergence at follicle -> full base -> whisper-fine tip
            thick_mm = float(rng.uniform(thick_lo, thick_hi)) * (0.86 + 0.20 * env)
            r0 = 0.5 * thick_mm * px_per_mm_avg
            taper_pow = 0.82 if st.clump_strength < 0.6 else 0.70
            # A lash comes out of the skin thin, is widest at a sixth of its length and ends in a fine tip.
            taper = np.power(np.maximum(0.0, 1.0 - np.maximum(0.0, (s_vals - 0.05) / 0.95)), taper_pow) * (0.55 + 0.45 * np.clip(s_vals / 0.16, 0, 1))
            r_px = np.maximum(r0 * taper, 0.10).astype(np.float32)

            # Color: near black-brown, darker at root, slightly warmer/lighter near tip
            c0 = np.array(st.rgb_root, dtype=np.float32) * float(rng.uniform(0.85, 1.15))
            c1 = np.array(st.rgb_tip, dtype=np.float32) * float(rng.uniform(0.85, 1.15))
            col = c0[None, :] * (1.0 - s_vals[:, None]) + c1[None, :] * s_vals[:, None]
            col = np.clip(col, 0.015, 0.26).astype(np.float32)

            h_prof = (1.0 - 0.6 * s_vals).astype(np.float32)
            opac = float(rng.uniform(*st.opac_range))
            if gu < 0.10:
                opac *= 0.78 + 0.22 * (gu / 0.10)

            strands.append({
                "pts_px": pts_px,
                "r_px": r_px,
                "col": col,
                "h_prof": h_prof,
                "opac": opac,
                "z_bias": float(rng.uniform(0.0, 1.0)),
            })

    return strands


def lower_row(st: LashStyle, rng: np.random.Generator) -> list[dict]:
    """Lashes of the lower lid. They are short, thin and uneven, stand in loose groups of one to three, and leave gaps."""
    n_pts = 13
    t = np.linspace(0.0, 1.0, n_pts, dtype=np.float32)
    px_per_mm = 0.5 * (PX_PER_MM_X + PX_PER_MM_Y_LO)
    out, u = [], 0.10
    step = 0.86 / st.n_lower
    while u < 0.955:
        count = int(rng.choice([1, 2, 3], p=[0.45, 0.35, 0.20]))
        # Few and short near the nose, longest at three quarters of the lid.
        env = 0.42 + 0.58 * float(np.clip((u - 0.06) / 0.62, 0, 1)) ** 0.8 - 0.20 * float(np.clip((u - 0.80) / 0.16, 0, 1))
        tip = u * LID_W_MM + st.lo_max_mm * env * math.tan(math.radians(-6 + 34 * u + rng.normal(0, 5)))
        for k in range(count):
            root = (u + step * (k + float(rng.uniform(-0.35, 0.35)))) * LID_W_MM
            length = st.lo_max_mm * env * float(np.clip(rng.normal(0.82, 0.16), 0.40, 1.12))
            to = tip + float(rng.normal(0.0, 0.42))
            # The lash bends away from the nose toward its tip.
            x = root + (to - root) * t**1.35 + 0.10 * float(rng.normal()) * np.sin(np.pi * t)
            y = 0.10 + 0.30 * float(rng.uniform(0, 1)) + length * (t - 0.10 * t * t)
            wide = 0.5 * float(rng.uniform(*st.lo_thick_mm)) * px_per_mm * (0.75 + 0.35 * env)
            shape = (0.45 + 0.55 * np.clip(t / 0.18, 0, 1)) * np.maximum(1.0 - np.maximum(0.0, (t - 0.18) / 0.82), 0.0) ** 0.75
            c0, c1 = np.float32(st.rgb_root) * float(rng.uniform(0.85, 1.2)), np.float32(st.rgb_tip) * float(rng.uniform(0.9, 1.25))
            out.append({
                "pts_px": np.stack([np.clip(x * PX_PER_MM_X, 4.0, W - 4.0), np.clip(H - y * PX_PER_MM_Y_LO, HALF_H + 4, H - 2.0)], 1).astype(np.float32),
                "r_px": np.maximum(wide * shape, 0.10).astype(np.float32),
                "col": np.clip(c0[None] * (1 - t[:, None]) + c1[None] * t[:, None], 0.02, 0.26).astype(np.float32),
                "h_prof": (1.0 - 0.6 * t).astype(np.float32),
                "opac": float(rng.uniform(0.70, 0.95)) * (0.55 + 0.45 * min(1.0, u / 0.35)),
                "z_bias": float(rng.uniform(0.0, 1.0)),
            })
        u += step * count * float(rng.uniform(0.75, 1.35)) + (step * float(rng.uniform(0.6, 1.6)) if rng.random() < 0.22 else 0.0)
    return out


def build_all_lashes() -> None:
    ensure_dirs()
    sheet_tiles: list[tuple[str, Image.Image]] = []

    for st in STYLES:
        rng = np.random.default_rng(st.seed)
        strands = build_row_strands(st, is_upper=True, rng=rng) + lower_row(st, rng)
        rgb, alpha, _ = rasterize_strands_4x(W, H, strands, ss=4, rgb_is_gray=False)

        out_path = SHARED_DIR / f"{st.name}.png"
        save_rgba_png(out_path, rgb, alpha)

        # Preview on bright neutral light skin so every lash hair is crystal clear
        bg = np.array([0.84, 0.74, 0.68], dtype=np.float32)[None, None, :]
        comp = rgb * alpha[..., None] + bg * (1.0 - alpha[..., None])
        # Draw faint horizontal divider line at v = 0.5 on preview only
        comp[HALF_H - 1:HALF_H + 1, :, :] = np.array([0.45, 0.55, 0.70], dtype=np.float32)
        sheet_tiles.append((f"{st.name} (up={st.n_upper}, lo={st.n_lower})", Image.fromarray((comp * 255).astype(np.uint8))))
        print(f"Wrote {out_path.name} (alpha_max={alpha.max():.3f}, cov={(alpha > 0.05).mean()*100:.1f}%)")

    sheet = make_contact_sheet(sheet_tiles, cols=2, tile_w=960, tile_h=480)
    sheet.save(CHECKS_DIR / "check_lashes.png", optimize=True)
    print(f"Wrote check sheet: {CHECKS_DIR / 'check_lashes.png'}")


if __name__ == "__main__":
    build_all_lashes()
