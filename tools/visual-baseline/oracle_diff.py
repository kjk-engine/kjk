#!/usr/bin/env python3
"""Frame-by-frame differential oracle harness for culling, overdraw, and shadow checks.

Compares matching PNG frame sequences between a reference directory and a
candidate directory, checking per-frame L1 delta, P99.9 delta, largest
contiguous 4-connected error cluster (% of screen area) to catch 1-frame
pop-in or ghost shadows, and temporal edge shimmer ratio.

Pure stdlib Python (zero external dependencies).
"""

from __future__ import annotations

import argparse
import json
import sys
import tempfile
from collections import deque
from pathlib import Path

from overdraw import decode_png_rgb, encode_png_rgb


def _max_cluster_pct(
    width: int, height: int, mask: bytearray
) -> tuple[int, float]:
    """Return `(largest_cluster_pixels, pct_of_frame)` for 4-connected nonzero mask."""
    visited = bytearray(len(mask))
    best = 0
    total = width * height
    for idx, val in enumerate(mask):
        if not val or visited[idx]:
            continue
        visited[idx] = 1
        q = deque([idx])
        size = 0
        while q:
            cur = q.popleft()
            size += 1
            x = cur % width
            y = cur // width
            if x > 0:
                n = cur - 1
                if mask[n] and not visited[n]:
                    visited[n] = 1
                    q.append(n)
            if x + 1 < width:
                n = cur + 1
                if mask[n] and not visited[n]:
                    visited[n] = 1
                    q.append(n)
            if y > 0:
                n = cur - width
                if mask[n] and not visited[n]:
                    visited[n] = 1
                    q.append(n)
            if y + 1 < height:
                n = cur + width
                if mask[n] and not visited[n]:
                    visited[n] = 1
                    q.append(n)
        if size > best:
            best = size
    return best, (100.0 * best / total) if total else 0.0


def _frame_edge_energy(width: int, height: int, rgb_a: bytearray, rgb_b: bytearray) -> float:
    """Measure frame-to-frame high-frequency temporal energy along spatial edges."""
    if width < 3 or height < 3:
        return 0.0
    total = 0.0
    weight = 0
    for y in range(1, height - 1):
        row = y * width * 3
        for x in range(1, width - 1):
            i = row + x * 3
            # Luma proxy of spatial gradient in current frame
            gx = abs(rgb_b[i + 3] - rgb_b[i - 3]) + abs(rgb_b[i + 4] - rgb_b[i - 2]) + abs(rgb_b[i + 5] - rgb_b[i - 1])
            gy = (
                abs(rgb_b[i + width * 3] - rgb_b[i - width * 3])
                + abs(rgb_b[i + width * 3 + 1] - rgb_b[i - width * 3 + 1])
                + abs(rgb_b[i + width * 3 + 2] - rgb_b[i - width * 3 + 2])
            )
            if gx + gy > 48:
                dt = abs(rgb_b[i] - rgb_a[i]) + abs(rgb_b[i + 1] - rgb_a[i + 1]) + abs(rgb_b[i + 2] - rgb_a[i + 2])
                total += dt / 3.0
                weight += 1
    return (total / weight) if weight else 0.0


def compare_pair(
    ref_rgb: bytearray,
    cand_rgb: bytearray,
    width: int,
    height: int,
    cluster_threshold: int = 15,
    changed_threshold: int = 2,
) -> dict:
    pixels = width * height
    hist = [0] * 256
    l1_sum = 0
    max_diff = 0
    changed = 0
    mask = bytearray(pixels)
    for p in range(pixels):
        i = p * 3
        d0 = abs(ref_rgb[i] - cand_rgb[i])
        d1 = abs(ref_rgb[i + 1] - cand_rgb[i + 1])
        d2 = abs(ref_rgb[i + 2] - cand_rgb[i + 2])
        d = d0 if d0 >= d1 and d0 >= d2 else (d1 if d1 >= d2 else d2)
        l1_sum += d0 + d1 + d2
        hist[d] += 1
        if d > max_diff:
            max_diff = d
        if d > changed_threshold:
            changed += 1
        if d > cluster_threshold:
            mask[p] = 1

    target_p999 = int(0.999 * pixels)
    acc = 0
    p999 = 0
    for val, count in enumerate(hist):
        acc += count
        if acc >= target_p999:
            p999 = val
            break

    cluster_px, cluster_pct = _max_cluster_pct(width, height, mask)
    return {
        "mean_l1": round(l1_sum / (3.0 * pixels), 4),
        "p999_diff": p999,
        "max_diff": max_diff,
        "changed_pct": round(100.0 * changed / pixels, 4),
        "max_cluster_px": cluster_px,
        "max_cluster_pct": round(cluster_pct, 4),
    }


def compare_sequences(
    ref_dir: Path,
    cand_dir: Path,
    cluster_threshold: int = 15,
    changed_threshold: int = 2,
) -> dict:
    ref_files = {p.name: p for p in sorted(ref_dir.glob("*.png"))}
    cand_files = {p.name: p for p in sorted(cand_dir.glob("*.png"))}
    common = sorted(set(ref_files) & set(cand_files))
    if not common:
        raise ValueError(f"no matching *.png frames found between {ref_dir} and {cand_dir}")

    frames: list[dict] = []
    prev_ref: tuple[int, int, bytearray] | None = None
    prev_cand: tuple[int, int, bytearray] | None = None
    ref_shimmer_sum = 0.0
    cand_shimmer_sum = 0.0
    shimmer_steps = 0

    for name in common:
        rw, rh, ref_rgb = decode_png_rgb(ref_files[name].read_bytes())
        cw, ch, cand_rgb = decode_png_rgb(cand_files[name].read_bytes())
        if (rw, rh) != (cw, ch):
            raise ValueError(f"dimension mismatch on {name}: {(rw, rh)} vs {(cw, ch)}")
        metrics = compare_pair(
            ref_rgb,
            cand_rgb,
            rw,
            rh,
            cluster_threshold=cluster_threshold,
            changed_threshold=changed_threshold,
        )
        metrics["frame"] = name
        frames.append(metrics)

        if prev_ref is not None and prev_cand is not None:
            ref_shimmer_sum += _frame_edge_energy(rw, rh, prev_ref[2], ref_rgb)
            cand_shimmer_sum += _frame_edge_energy(cw, ch, prev_cand[2], cand_rgb)
            shimmer_steps += 1
        prev_ref = (rw, rh, ref_rgb)
        prev_cand = (cw, ch, cand_rgb)

    shimmer_ratio = 1.0
    if shimmer_steps > 0:
        mean_ref_shimmer = ref_shimmer_sum / shimmer_steps
        mean_cand_shimmer = cand_shimmer_sum / shimmer_steps
        if mean_ref_shimmer > 1e-4:
            shimmer_ratio = mean_cand_shimmer / mean_ref_shimmer
        elif mean_cand_shimmer > 0.5:
            shimmer_ratio = 999.0

    return {
        "frame_count": len(frames),
        "worst_mean_l1": max(f["mean_l1"] for f in frames),
        "worst_p999_diff": max(f["p999_diff"] for f in frames),
        "worst_max_diff": max(f["max_diff"] for f in frames),
        "worst_cluster_pct": max(f["max_cluster_pct"] for f in frames),
        "shimmer_ratio": round(shimmer_ratio, 4),
        "frames": frames,
    }


def _self_test() -> int:
    w, h = 40, 40
    solid = bytes([64, 64, 64] * (w * h))
    # Edge pattern for shimmer check
    striped = bytearray()
    for y in range(h):
        for x in range(w):
            v = 200 if (x // 4) % 2 == 0 else 40
            striped.extend((v, v, v))
    pop_in = bytearray(solid)
    for y in range(10, 20):
        for x in range(10, 20):
            i = (y * w + x) * 3
            pop_in[i : i + 3] = b"\xff\xff\xff"  # 10x10 = 100 px = 6.25% cluster

    with tempfile.TemporaryDirectory() as tmp:
        ref = Path(tmp) / "ref"
        good = Path(tmp) / "good"
        bad = Path(tmp) / "bad"
        ref.mkdir()
        good.mkdir()
        bad.mkdir()
        (ref / "0001.png").write_bytes(encode_png_rgb(w, h, solid))
        (ref / "0002.png").write_bytes(encode_png_rgb(w, h, bytes(striped)))
        (good / "0001.png").write_bytes(encode_png_rgb(w, h, solid))
        (good / "0002.png").write_bytes(encode_png_rgb(w, h, bytes(striped)))
        (bad / "0001.png").write_bytes(encode_png_rgb(w, h, bytes(pop_in)))
        (bad / "0002.png").write_bytes(encode_png_rgb(w, h, bytes(striped)))

        ok_rep = compare_sequences(ref, good)
        assert ok_rep["worst_cluster_pct"] == 0.0, ok_rep
        assert ok_rep["worst_mean_l1"] == 0.0, ok_rep
        assert ok_rep["shimmer_ratio"] == 1.0, ok_rep

        bad_rep = compare_sequences(ref, bad)
        assert abs(bad_rep["worst_cluster_pct"] - 6.25) < 1e-3, bad_rep
    print("oracle_diff.py --self-test: PASS")
    return 0


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("ref_dir", nargs="?", help="Reference PNG sequence directory")
    parser.add_argument("cand_dir", nargs="?", help="Candidate PNG sequence directory")
    parser.add_argument("--cluster-threshold", type=int, default=15, help="Channel diff threshold (0..255) for error cluster")
    parser.add_argument("--max-cluster-pct", type=float, default=0.1, help="Fail if contiguous error cluster exceeds this %%")
    parser.add_argument("--max-mean", type=float, default=2.0, help="Fail if worst frame mean L1 exceeds this")
    parser.add_argument("--max-shimmer-ratio", type=float, default=1.02, help="Fail if temporal edge shimmer ratio exceeds this")
    parser.add_argument("--out", default=None, help="Optional JSON report path")
    parser.add_argument("--self-test", action="store_true", help="Run internal self-test")
    args = parser.parse_args()

    if args.self_test:
        return _self_test()
    if not args.ref_dir or not args.cand_dir:
        parser.error("provide ref_dir and cand_dir or --self-test")

    report = compare_sequences(
        Path(args.ref_dir),
        Path(args.cand_dir),
        cluster_threshold=args.cluster_threshold,
    )
    if args.out:
        Path(args.out).write_text(json.dumps(report, indent=2))

    print(
        f"frames={report['frame_count']} "
        f"worst_mean={report['worst_mean_l1']:.4f} "
        f"worst_p999={report['worst_p999_diff']} "
        f"worst_cluster={report['worst_cluster_pct']:.4f}% "
        f"shimmer_ratio={report['shimmer_ratio']:.4f}"
    )

    failures = []
    if report["worst_cluster_pct"] > args.max_cluster_pct:
        failures.append(
            f"cluster {report['worst_cluster_pct']:.4f}% > {args.max_cluster_pct:.4f}%"
        )
    if report["worst_mean_l1"] > args.max_mean:
        failures.append(f"mean {report['worst_mean_l1']:.4f} > {args.max_mean:.4f}")
    if report["shimmer_ratio"] > args.max_shimmer_ratio:
        failures.append(
            f"shimmer_ratio {report['shimmer_ratio']:.4f} > {args.max_shimmer_ratio:.4f}"
        )
    if failures:
        print("FAIL:", "; ".join(failures), file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
