#!/usr/bin/env python3
"""Frame Generation visual oracle.

Compares FSR 3.1 interpolated frames captured through `KJK_FG_DUMP_DIR` against
ground-truth midpoint frames or against their adjacent real frames, checking
luminance SSIM, perceptual FLIP error, and border artifacts.
"""

from __future__ import annotations

import argparse
import json
import sys
from pathlib import Path

from compare import compute_perceptual_metrics


def load_dump_pairs(dump_dir: Path) -> list[tuple[int, Path, Path]]:
    """Find matching `(frame_id, interpolated_png, real_png)` pairs in a dump directory."""
    interps = {}
    reals = {}
    for png in sorted(dump_dir.glob("*.png")):
        stem = png.stem
        if stem.endswith("_interp"):
            interps[stem[:-7]] = png
        elif stem.endswith("_gen"):
            interps[stem[:-4]] = png
        elif stem.endswith("_real"):
            reals[stem[:-5]] = png
    pairs = []
    for idx, key in enumerate(sorted(set(interps) & set(reals))):
        pairs.append((idx, interps[key], reals[key]))
    return pairs


def check_border_artifacts(interp_path: Path, ref_path: Path, border_px: int = 12) -> float | None:
    """Measure mean luminance delta in the outer border strip (catches motion-vector edge tearing)."""
    try:
        import numpy as np
        from PIL import Image
    except ImportError:
        return None
    with Image.open(interp_path) as ia, Image.open(ref_path) as ib:
        a = np.asarray(ia.convert("RGB"), dtype=np.float32) / 255.0
        b = np.asarray(ib.convert("RGB"), dtype=np.float32) / 255.0
    if a.shape != b.shape:
        return None
    diff = np.abs(a - b)
    mask = np.zeros(a.shape[:2], dtype=bool)
    mask[:border_px, :] = True
    mask[-border_px:, :] = True
    mask[:, :border_px] = True
    mask[:, -border_px:] = True
    return float(np.mean(diff[mask]))


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("fg_dump_dir", help="Directory containing *_interp.png and *_real.png from KJK_FG_DUMP_DIR")
    parser.add_argument(
        "--ground-truth-dir",
        default=None,
        help="Optional directory of 120 Hz ground-truth odd frames (frame_XXXX.png) matched in order",
    )
    parser.add_argument("--min-ssim", type=float, default=0.92, help="Minimum SSIM for interpolated frames")
    parser.add_argument("--max-flip", type=float, default=0.06, help="Maximum mean perceptual FLIP error")
    parser.add_argument("--max-border", type=float, default=0.08, help="Maximum outer-border mean RGB error")
    parser.add_argument("--out", default=None, help="Output directory for heatmaps and JSON report")
    args = parser.parse_args()

    dump_dir = Path(args.fg_dump_dir).expanduser().resolve()
    if not dump_dir.is_dir():
        raise SystemExit(f"FG dump directory does not exist: {dump_dir}")

    pairs = load_dump_pairs(dump_dir)
    if not pairs:
        raise SystemExit(f"No *_interp.png / *_real.png pairs found in {dump_dir}")

    gt_frames: list[Path] = []
    if args.ground_truth_dir:
        gt_dir = Path(args.ground_truth_dir).expanduser().resolve()
        gt_frames = sorted(gt_dir.glob("*.png"))

    out_dir = Path(args.out).resolve() if args.out else dump_dir / "oracle"
    out_dir.mkdir(parents=True, exist_ok=True)

    rows = []
    failures = []
    print("| Pair | Reference | SSIM | FLIP mean | FLIP p95 | Border err |")
    print("|---|---|---:|---:|---:|---:|")
    for idx, interp_png, real_png in pairs:
        ref_png = gt_frames[idx] if idx < len(gt_frames) else real_png
        heat = out_dir / f"pair_{idx:03d}_flip.png"
        m = compute_perceptual_metrics(interp_png, ref_png, heat)
        border = check_border_artifacts(interp_png, ref_png)
        row = {
            "pair": idx,
            "interp": str(interp_png),
            "reference": str(ref_png),
            "ssim": m["ssim"],
            "flip_mean": m["flip_mean"],
            "flip_p95": m["flip_p95"],
            "border_err": border,
        }
        rows.append(row)
        ssim_s = f"{row['ssim']:.5f}" if row["ssim"] is not None else "n/a"
        fm_s = f"{row['flip_mean']:.5f}" if row["flip_mean"] is not None else "n/a"
        fp_s = f"{row['flip_p95']:.5f}" if row["flip_p95"] is not None else "n/a"
        b_s = f"{border:.5f}" if border is not None else "n/a"
        print(f"| {idx} | {ref_png.name} | {ssim_s} | {fm_s} | {fp_s} | {b_s} |")

        if row["ssim"] is None or row["ssim"] < args.min_ssim:
            failures.append(f"pair {idx}: SSIM {row['ssim']} < {args.min_ssim}")
        if row["flip_mean"] is None or row["flip_mean"] > args.max_flip:
            failures.append(f"pair {idx}: FLIP mean {row['flip_mean']} > {args.max_flip}")
        if border is not None and border > args.max_border:
            failures.append(f"pair {idx}: border error {border:.4f} > {args.max_border}")

    (out_dir / "oracle.json").write_text(json.dumps(rows, indent=2) + "\n", encoding="utf-8")
    if failures:
        print("\nFG oracle failures:", file=sys.stderr)
        for msg in failures:
            print(f"  - {msg}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
