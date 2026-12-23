#!/usr/bin/env python3
"""Compare two visual-baseline capture labels using `kjk compare-pictures`."""

from __future__ import annotations

import argparse
import json
import re
import subprocess
import sys
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parents[2]
LARGEST_RE = re.compile(r"largest difference:\s*(\d+)\s+of 255", re.MULTILINE)
MEAN_RE = re.compile(r"mean difference:\s*([0-9.]+)\s+of 255", re.MULTILINE)
CHANGED_RE = re.compile(r"pixels differing by more than \d+:\s*(\d+)\s+of\s+(\d+)\s+\(([0-9.]+)%\)", re.MULTILINE)


def resolve_dir(label_or_path: str) -> Path:
    candidate = Path(label_or_path).expanduser()
    if candidate.is_dir():
        return candidate.resolve()
    return (REPO_ROOT / "target" / "visual-baseline" / label_or_path).resolve()


def find_exe(explicit: str | None) -> Path:
    if explicit:
        return Path(explicit).expanduser().resolve()
    names = ("kjk.exe", "kjk") if sys.platform == "win32" else ("kjk",)
    for profile in ("release", "debug"):
        for name in names:
            candidate = REPO_ROOT / "target" / profile / name
            if candidate.exists():
                return candidate
    return REPO_ROOT / "target" / "release" / names[0]


def _box_blur(img, radius: int):
    import numpy as np

    k = 2 * radius + 1
    pad = np.pad(img, ((radius, radius), (radius, radius)), mode="reflect")
    cs = np.cumsum(pad, axis=0)
    v = (cs[k:, :] - cs[:-k, :]) / k
    # Keep first row cleanly via zero-padded cumsum.
    pad0 = np.pad(img, ((radius + 1, radius), (radius + 1, radius)), mode="reflect")
    pad0[0, :] = 0.0
    pad0[:, 0] = 0.0
    c0 = np.cumsum(pad0, axis=0)
    v = (c0[k:, 1:] - c0[:-k, 1:]) / k
    c1 = np.cumsum(np.pad(v, ((0, 0), (1, 0)), mode="constant"), axis=1)
    return (c1[:, k:] - c1[:, :-k]) / k


def compute_perceptual_metrics(path_a: Path, path_b: Path, heatmap_out: Path | None) -> dict:
    """Compute windowed luminance SSIM and CIE Lab perceptual error (FLIP-style)."""
    try:
        import numpy as np
        from PIL import Image
    except ImportError:
        return {"ssim": None, "flip_mean": None, "flip_p95": None}

    with Image.open(path_a) as ia, Image.open(path_b) as ib:
        a = np.asarray(ia.convert("RGB"), dtype=np.float32) / 255.0
        b = np.asarray(ib.convert("RGB"), dtype=np.float32) / 255.0
    if a.shape != b.shape:
        return {"ssim": None, "flip_mean": None, "flip_p95": None}

    # Windowed luminance SSIM (11x11 box approximation, C1/C2 per Wang et al.).
    ya = 0.2126 * a[:, :, 0] + 0.7152 * a[:, :, 1] + 0.0722 * a[:, :, 2]
    yb = 0.2126 * b[:, :, 0] + 0.7152 * b[:, :, 1] + 0.0722 * b[:, :, 2]
    mu_a = _box_blur(ya, 5)
    mu_b = _box_blur(yb, 5)
    mu_a2 = mu_a * mu_a
    mu_b2 = mu_b * mu_b
    mu_ab = mu_a * mu_b
    sig_a2 = np.maximum(_box_blur(ya * ya, 5) - mu_a2, 0.0)
    sig_b2 = np.maximum(_box_blur(yb * yb, 5) - mu_b2, 0.0)
    sig_ab = _box_blur(ya * yb, 5) - mu_ab
    c1 = 0.01 * 0.01
    c2 = 0.03 * 0.03
    ssim_map = ((2.0 * mu_ab + c1) * (2.0 * sig_ab + c2)) / (
        (mu_a2 + mu_b2 + c1) * (sig_a2 + sig_b2 + c2)
    )
    ssim_val = float(np.mean(ssim_map))

    # Perceptual Lab color + local contrast difference (FLIP-style proxy, 0..1).
    def srgb_to_lab(rgb):
        lin = np.where(rgb <= 0.04045, rgb / 12.92, ((rgb + 0.055) / 1.055) ** 2.4)
        x = (0.4124564 * lin[:, :, 0] + 0.3575761 * lin[:, :, 1] + 0.1804375 * lin[:, :, 2]) / 0.95047
        y = 0.2126729 * lin[:, :, 0] + 0.7151522 * lin[:, :, 1] + 0.0721750 * lin[:, :, 2]
        z = (0.0193339 * lin[:, :, 0] + 0.1191920 * lin[:, :, 1] + 0.9503041 * lin[:, :, 2]) / 1.08883
        eps = 216.0 / 24389.0
        kappa = 24389.0 / 27.0
        fx = np.where(x > eps, np.cbrt(np.maximum(x, 0.0)), (kappa * x + 16.0) / 116.0)
        fy = np.where(y > eps, np.cbrt(np.maximum(y, 0.0)), (kappa * y + 16.0) / 116.0)
        fz = np.where(z > eps, np.cbrt(np.maximum(z, 0.0)), (kappa * z + 16.0) / 116.0)
        l_ch = 116.0 * fy - 16.0
        a_ch = 500.0 * (fx - fy)
        b_ch = 200.0 * (fy - fz)
        return l_ch, a_ch, b_ch

    la, aa, ba = srgb_to_lab(a)
    lb, ab, bb = srgb_to_lab(b)
    delta_e = np.sqrt((la - lb) ** 2 + (aa - ab) ** 2 + (ba - bb) ** 2)
    # Normalize CIE76 DeltaE against a 100-unit scale and blend with edge-contrast error.
    color_err = np.clip(delta_e / 100.0, 0.0, 1.0)
    gx_a = np.abs(np.diff(ya, axis=1, prepend=ya[:, :1]))
    gx_b = np.abs(np.diff(yb, axis=1, prepend=yb[:, :1]))
    gy_a = np.abs(np.diff(ya, axis=0, prepend=ya[:1, :]))
    gy_b = np.abs(np.diff(yb, axis=0, prepend=yb[:1, :]))
    edge_err = np.clip(np.abs((gx_a + gy_a) - (gx_b + gy_b)), 0.0, 1.0)
    flip_map = np.clip(np.maximum(color_err, edge_err * 0.5 + color_err * 0.5), 0.0, 1.0)
    flip_mean = float(np.mean(flip_map))
    flip_p95 = float(np.percentile(flip_map, 95))

    if heatmap_out is not None:
        # Amplify perceptual error 4x into a false-color heatmap for fast human triage.
        v = np.clip(flip_map * 4.0, 0.0, 1.0)
        r = np.clip(v * 2.0, 0.0, 1.0)
        g = np.clip(v * 2.0 - 0.7, 0.0, 1.0)
        bl = np.clip(0.25 - v * 0.5, 0.0, 1.0)
        heat = np.stack([r, g, bl], axis=-1)
        Image.fromarray((heat * 255.0).astype(np.uint8)).save(heatmap_out)

    return {"ssim": ssim_val, "flip_mean": flip_mean, "flip_p95": flip_p95}


def parse_compare_output(text: str) -> dict:
    largest = LARGEST_RE.search(text)
    mean = MEAN_RE.search(text)
    changed = CHANGED_RE.search(text)
    return {
        "largest": int(largest.group(1)) if largest else None,
        "mean": float(mean.group(1)) if mean else None,
        "changed_pixels": int(changed.group(1)) if changed else None,
        "total_pixels": int(changed.group(2)) if changed else None,
        "changed_pct": float(changed.group(3)) if changed else None,
    }


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("baseline_a", help="First label under target/visual-baseline/ or directory path")
    parser.add_argument("baseline_b", help="Second label under target/visual-baseline/ or directory path")
    parser.add_argument("--modes", default=None, help="Comma-separated modes to compare (default: common modes)")
    parser.add_argument("--up-to", type=int, default=255, help="Compare channels at or below this value (0..255)")
    parser.add_argument("--exe", default=None, help="Path to kjk binary")
    parser.add_argument("--out", default=None, help="Folder for diff PNGs and comparison report")
    parser.add_argument("--max-mean", type=float, default=None, help="Fail if any scene's mean difference (0..255) exceeds this value")
    parser.add_argument("--max-largest", type=int, default=None, help="Fail if any scene's largest difference (0..255) exceeds this value")
    parser.add_argument("--max-changed-pct", type=float, default=None, help="Fail if any scene's changed-pixel percentage exceeds this value")
    parser.add_argument("--min-ssim", type=float, default=None, help="Fail if any scene's luminance SSIM falls below this value")
    parser.add_argument("--max-flip", type=float, default=None, help="Fail if any scene's mean perceptual FLIP error exceeds this value")
    parser.add_argument("--dry-run", action="store_true", help="Print planned compare-pictures calls without running kjk")
    args = parser.parse_args()

    dir_a = resolve_dir(args.baseline_a)
    dir_b = resolve_dir(args.baseline_b)
    exe = find_exe(args.exe)

    if args.modes:
        modes = [m.strip() for m in args.modes.split(",") if m.strip()]
    elif dir_a.is_dir() and dir_b.is_dir():
        modes_a = {p.name for p in dir_a.iterdir() if p.is_dir() and not p.name.startswith("_")}
        modes_b = {p.name for p in dir_b.iterdir() if p.is_dir() and not p.name.startswith("_")}
        modes = sorted(modes_a & modes_b)
    else:
        modes = ["classic", "enhanced"]

    if args.dry_run:
        print(f"compare {dir_a} vs {dir_b} (modes={modes}, exe={exe})")
        return 0

    if not dir_a.is_dir() or not dir_b.is_dir():
        raise SystemExit(f"both baseline folders must exist: {dir_a}, {dir_b}")
    if not exe.exists():
        raise SystemExit(f"kjk binary not found at {exe}; build it first or pass --exe")

    out_dir = Path(args.out).resolve() if args.out else (
        REPO_ROOT / "target" / "visual-baseline" / f"diff-{dir_a.name}-vs-{dir_b.name}"
    )
    out_dir.mkdir(parents=True, exist_ok=True)

    rows: list[dict] = []
    for mode in modes:
        pngs_a = {p.stem: p for p in (dir_a / mode).glob("*.png")}
        pngs_b = {p.stem: p for p in (dir_b / mode).glob("*.png")}
        for scene in sorted(set(pngs_a) & set(pngs_b)):
            diff_png = out_dir / mode / f"{scene}-diff.png"
            diff_png.parent.mkdir(parents=True, exist_ok=True)
            cmd = [
                str(exe),
                "compare-pictures",
                str(pngs_a[scene]),
                str(pngs_b[scene]),
                "--up-to",
                str(args.up_to),
                "--out",
                str(diff_png),
            ]
            proc = subprocess.run(cmd, capture_output=True, text=True, check=False)
            metrics = parse_compare_output(proc.stdout)
            heat_png = out_dir / mode / f"{scene}-flip.png"
            metrics.update(compute_perceptual_metrics(pngs_a[scene], pngs_b[scene], heat_png))
            metrics["mode"] = mode
            metrics["scene"] = scene
            metrics["exit_code"] = proc.returncode
            metrics["diff_png"] = str(diff_png)
            metrics["flip_png"] = str(heat_png)
            rows.append(metrics)

    print("| Mode | Scene | Mean / 255 | Max / 255 | Changed >2 (%) | SSIM | FLIP mean | FLIP p95 |")
    print("|---|---|---:|---:|---:|---:|---:|---:|")
    for row in rows:
        mean = f"{row['mean']:.3f}" if row["mean"] is not None else "n/a"
        largest = str(row["largest"]) if row["largest"] is not None else "n/a"
        pct = f"{row['changed_pct']:.3f}%" if row["changed_pct"] is not None else "n/a"
        ssim = f"{row['ssim']:.5f}" if row.get("ssim") is not None else "n/a"
        flip_m = f"{row['flip_mean']:.5f}" if row.get("flip_mean") is not None else "n/a"
        flip_p = f"{row['flip_p95']:.5f}" if row.get("flip_p95") is not None else "n/a"
        print(f"| {row['mode']} | {row['scene']} | {mean} | {largest} | {pct} | {ssim} | {flip_m} | {flip_p} |")

    failures: list[str] = []
    for row in rows:
        label = f"{row['mode']}/{row['scene']}"
        if row["exit_code"] != 0:
            failures.append(f"{label}: compare-pictures exited with {row['exit_code']}")
        if args.max_mean is not None and (row["mean"] is None or row["mean"] > args.max_mean):
            failures.append(f"{label}: mean {row['mean']} > {args.max_mean}")
        if args.max_largest is not None and (row["largest"] is None or row["largest"] > args.max_largest):
            failures.append(f"{label}: largest {row['largest']} > {args.max_largest}")
        if args.max_changed_pct is not None and (row["changed_pct"] is None or row["changed_pct"] > args.max_changed_pct):
            failures.append(f"{label}: changed_pct {row['changed_pct']} > {args.max_changed_pct}")
        if args.min_ssim is not None and (row.get("ssim") is None or row["ssim"] < args.min_ssim):
            failures.append(f"{label}: ssim {row.get('ssim')} < {args.min_ssim}")
        if args.max_flip is not None and (row.get("flip_mean") is None or row["flip_mean"] > args.max_flip):
            failures.append(f"{label}: flip_mean {row.get('flip_mean')} > {args.max_flip}")

    (out_dir / "compare.json").write_text(json.dumps(rows, indent=2) + "\n", encoding="utf-8")
    if failures:
        print("\nThreshold failures:", file=sys.stderr)
        for msg in failures:
            print(f"  - {msg}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
