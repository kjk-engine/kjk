#!/usr/bin/env python3
"""Windowed Frame Generation, VSync, Low Latency, and Bypass benchmark suite.

Launches `kjk` in windowed mode across controlled FG and latency configurations,
captures `DumpFacts["frame_gen"]`, `DumpFacts["latency"]`, `DumpFacts["vitals"]`,
and `DumpFacts["gpu"]`, and optionally ingests a PresentMon CSV to verify
display-side pacing and latency invariants.
"""

from __future__ import annotations

import argparse
import csv
import json
import os
import re
import statistics
import subprocess
import sys
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parents[1]
RUN_FOLDER_RE = re.compile(r"^run folder:\s*(.+)$", re.MULTILINE)
FG_PASS_RE = re.compile(r"fsr_fg own passes ([0-9.]+) ms, first start to last end ([0-9.]+) ms")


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


def percentile(values: list[float], pct: float) -> float | None:
    if not values:
        return None
    ordered = sorted(values)
    idx = min(len(ordered) - 1, max(0, int(round((pct / 100.0) * (len(ordered) - 1)))))
    return ordered[idx]


def parse_presentmon_csv(path: Path) -> dict:
    """Summarize PresentMon CSV (v1 or v2 columns) display-side intervals and latency."""
    display_ms: list[float] = []
    present_ms: list[float] = []
    latency_ms: list[float] = []
    gpu_busy_ms: list[float] = []
    total_rows = 0
    dropped = 0
    with path.open("r", encoding="utf-8-sig", errors="replace", newline="") as fh:
        reader = csv.DictReader(fh)
        has_kjk = False
        rows = list(reader)
        for row in rows:
            if (row.get("Application") or "").lower() == "kjk.exe":
                has_kjk = True
                break
        for row in rows:
            app = (row.get("Application") or "").lower()
            if has_kjk and app != "kjk.exe":
                continue
            total_rows += 1
            raw_disp = row.get("DisplayedTime") or row.get("MsBetweenDisplayChange") or row.get("msBetweenDisplayChange")
            if raw_disp in (None, "", "NA"):
                dropped += 1
            for cols, dest in (
                (("DisplayedTime", "MsBetweenDisplayChange", "msBetweenDisplayChange"), display_ms),
                (("FrameTime", "MsBetweenPresents", "msBetweenPresents"), present_ms),
                (("DisplayLatency", "MsUntilDisplayed", "msUntilDisplayed"), latency_ms),
                (("GPUBusy", "MsGPUBusy", "msGPUActive"), gpu_busy_ms),
            ):
                raw = next((row.get(c) for c in cols if row.get(c) not in (None, "", "NA")), None)
                if raw is None:
                    continue
                try:
                    val = float(raw)
                except ValueError:
                    continue
                if val > 0.0:
                    dest.append(val)
    p50 = percentile(display_ms, 50)
    p99 = percentile(display_ms, 99)
    ratio = (p99 / p50) if (p50 and p99 and p50 > 0) else None
    low_1pct_fps = None
    if display_ms:
        ordered = sorted(display_ms)
        tail = max(1, int(round(len(ordered) * 0.01)))
        mean_tail = sum(ordered[-tail:]) / tail
        if mean_tail > 0:
            low_1pct_fps = 1000.0 / mean_tail
    return {
        "rows": total_rows,
        "samples": len(display_ms),
        "dropped": dropped,
        "displayed_fps_mean": (1000.0 / statistics.mean(display_ms)) if display_ms else None,
        "low_1pct_fps": low_1pct_fps,
        "display_p50_ms": p50,
        "display_p95_ms": percentile(display_ms, 95),
        "display_p99_ms": p99,
        "display_max_ms": max(display_ms) if display_ms else None,
        "display_cadence_ratio": ratio,
        "present_p50_ms": percentile(present_ms, 50),
        "display_latency_p50_ms": percentile(latency_ms, 50),
        "gpu_busy_p50_ms": percentile(gpu_busy_ms, 50),
    }


def write_settings(
    path: Path,
    size: str,
    mode: str,
    vsync: bool,
    fg: str,
    low_latency: str,
    aa: str,
    shadows: str,
) -> None:
    payload = {
        "display.mode": mode,
        "display.size": size,
        "display.vsync": "true" if vsync else "false",
        "display.frame_gen": fg,
        "display.low_latency": low_latency,
        "display.lighting": "baked",
        "display.msaa": aa,
        "display.shadows": shadows,
        "display.rt_direct": "auto",
        "display.rt_gi": "true",
        "display.rt_reflections": "true",
        "display.ssr": "full",
        "display.volumetrics": "high",
        "display.ambient_occlusion": "high",
        "display.contact_shadows": "true",
        "display.pbr": "true",
        "display.revision": "1",
        "game.autosave": "false",
        "feedback.tutorials": "false",
    }
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps(payload, indent=2) + "\n", encoding="utf-8")


def run_case(
    exe: Path,
    scratch: Path,
    case: dict,
    stage: str,
    size: str,
    mode: str,
    aa: str,
    shadows: str,
    warmup_s: int,
    measure_s: int,
    timeout_s: int,
) -> dict:
    name = case["name"]
    settings_path = scratch / f"settings-{name}.json"
    saves_dir = scratch / "saves"
    saves_dir.mkdir(parents=True, exist_ok=True)
    write_settings(
        settings_path,
        size=size,
        mode=mode,
        vsync=case["vsync"],
        fg=case["fg"],
        low_latency=case["low_latency"],
        aa=aa,
        shadows=shadows,
    )
    if case.get("bypass_menu"):
        cmds = f"wait {warmup_s}s; dump {name}_start; wait {measure_s}s; dump {name}_end; quit"
        args = [str(exe), "--cmds", cmds]
    else:
        cmds = f"wait world; wait {warmup_s}s; dump {name}_start; wait {measure_s}s; dump {name}_end; quit"
        args = [str(exe), "play", "--stage", stage, "--cmds", cmds]

    env = os.environ.copy()
    env["KJK_SETTINGS"] = str(settings_path)
    env["KJK_SAVES"] = str(saves_dir)
    env["KJK_MUTE"] = "1"
    env["KJK_PASS_TIMES"] = "1"
    env["KJK_LATENCY_LOG"] = "1"
    for k, v in case.get("env", {}).items():
        env[k] = v

    proc = subprocess.run(
        args,
        cwd=REPO_ROOT,
        env=env,
        capture_output=True,
        text=True,
        timeout=timeout_s,
        check=False,
    )
    output = proc.stdout + "\n" + proc.stderr
    match = RUN_FOLDER_RE.search(output)
    run_dir = Path(match.group(1).strip()) if match else None

    result: dict = {
        "name": name,
        "exit_code": proc.returncode,
        "run_dir": str(run_dir) if run_dir else None,
        "config": case,
    }
    if run_dir and run_dir.is_dir():
        log_file = run_dir / "kjk.log"
        if log_file.exists():
            fg_pass_matches = FG_PASS_RE.findall(log_file.read_text(encoding="utf-8", errors="replace"))
            if fg_pass_matches:
                own_vals = [float(o) for o, _ in fg_pass_matches]
                span_vals = [float(s) for _, s in fg_pass_matches]
                result["fg_gpu_own_ms"] = statistics.median(own_vals)
                result["fg_gpu_span_ms"] = statistics.median(span_vals)
        for tag in ("start", "end"):
            dump_file = run_dir / f"{name}_{tag}.json"
            if dump_file.exists():
                result[f"dump_{tag}"] = json.loads(dump_file.read_text(encoding="utf-8"))
        end_dump = result.get("dump_end") or {}
        start_dump = result.get("dump_start") or {}
        facts = end_dump.get("facts") or {}
        result["vitals"] = facts.get("vitals")
        result["gpu"] = facts.get("gpu")
        result["frame_gen"] = facts.get("frame_gen")
        result["latency"] = facts.get("latency")
        result["pipelines"] = facts.get("pipelines")
        df = (end_dump.get("frame") or 0) - (start_dump.get("frame") or 0)
        dt_ms = (end_dump.get("elapsed_ms") or 0) - (start_dump.get("elapsed_ms") or 0)
        if df > 0 and dt_ms > 0:
            result["measured_real_ms"] = dt_ms / df
            result["measured_real_fps"] = 1000.0 * df / dt_ms

    return result


def evaluate_gates(results: list[dict]) -> list[str]:
    failures: list[str] = []
    by_name = {r["name"]: r for r in results}

    for r in results:
        if r.get("exit_code") != 0:
            failures.append(f"{r['name']}: process exited with {r.get('exit_code')}")
            continue
        lat = r.get("latency") or {}
        in_flight = lat.get("in_flight")
        if r["config"]["fg"] != "off" and r["config"]["low_latency"] != "off":
            if in_flight is not None and in_flight > 1:
                failures.append(f"{r['name']}: GPU queue depth in_flight={in_flight} > 1")
        pipes = r.get("pipelines") or {}
        late = pipes.get("late")
        if late is not None and late > 0:
            failures.append(f"{r['name']}: late_pipelines={late} > 0")

    base = by_name.get("fg_off_vsync_off")
    fg_qpres = by_name.get("fg_on_vsync_off")
    if base and fg_qpres:
        t_base = base.get("measured_real_ms")
        t_fg = fg_qpres.get("measured_real_ms")
        t_own = fg_qpres.get("fg_gpu_own_ms", 2.0)
        fg_info = fg_qpres.get("frame_gen") or {}
        disp_fps = fg_info.get("presented_fps") or 0.0
        base_fps = base.get("measured_real_fps") or 0.0
        real_fps = fg_qpres.get("measured_real_fps") or 0.0
        p50 = fg_info.get("present_p50_ms")
        p99 = fg_info.get("present_p99_ms")
        # If baseline is already near a display/driver refresh ceiling, FG doubles
        # half-refresh to hit that ceiling (`presented_fps >= 0.98 * base_fps` and
        # `presented_fps >= 1.95 * real_fps`), so check cadence instead of raw delta.
        ceiling_locked = base_fps > 0 and disp_fps >= 0.98 * base_fps and disp_fps >= 1.95 * real_fps
        if ceiling_locked:
            if p50 and p99 and (p99 / p50) > 1.25:
                failures.append(f"fg_on_vsync_off ceiling cadence p99/p50={p99 / p50:.2f} > 1.25")
        elif t_base and t_fg:
            delta = t_fg - t_base
            budget = t_own + 0.5
            if delta > budget:
                failures.append(
                    f"FG real-frame tax delta={delta:.2f}ms exceeds fsr_fg_own({t_own:.2f}ms)+0.5ms={budget:.2f}ms"
                )
    return failures


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--exe", default=None, help="Path to kjk binary")
    parser.add_argument("--stage", default="danm14aa", help="Module to benchmark (default: danm14aa)")
    parser.add_argument("--size", default="1920x1080", help="Window resolution WxH (default: 1920x1080)")
    parser.add_argument("--mode", default="window", help="display.mode value: window or borderless (default: window)")
    parser.add_argument("--aa", default="fsr_native", help="display.msaa value (default: fsr_native)")
    parser.add_argument("--shadows", default="ultra", help="display.shadows value (default: ultra)")
    parser.add_argument("--warmup", type=int, default=6, help="Warmup seconds before first dump")
    parser.add_argument("--measure", type=int, default=8, help="Measurement seconds between dumps")
    parser.add_argument("--timeout", type=int, default=180, help="Per-case timeout seconds")
    parser.add_argument("--presentmon", default=None, help="Optional PresentMon CSV file to summarize")
    parser.add_argument("--out", default=None, help="Output JSON report path")
    parser.add_argument("--dry-run", action="store_true", help="Print planned matrix without launching kjk")
    args = parser.parse_args()

    if args.presentmon:
        summary = parse_presentmon_csv(Path(args.presentmon).expanduser().resolve())
        print(json.dumps(summary, indent=2))
        return 0

    exe = find_exe(args.exe)
    cases = [
        {
            "name": "fg_off_vsync_off",
            "vsync": False,
            "fg": "off",
            "low_latency": "boost",
            "env": {"KJK_UNCAPPED": "1"},
        },
        {
            "name": "fg_on_vsync_off",
            "vsync": False,
            "fg": "fsr3",
            "low_latency": "boost",
            "env": {"KJK_UNCAPPED": "1"},
        },
        {
            "name": "fg_on_vsync_on",
            "vsync": True,
            "fg": "fsr3",
            "low_latency": "boost",
            "env": {"KJK_UNCAPPED": "1"},
        },
        {
            "name": "fg_on_single_queue_ab",
            "vsync": False,
            "fg": "fsr3",
            "low_latency": "boost",
            "env": {"KJK_FG_MULTI_QUEUE": "0", "KJK_UNCAPPED": "1"},
        },
        {
            "name": "fg_on_menu_bypass",
            "vsync": False,
            "fg": "fsr3",
            "low_latency": "boost",
            "bypass_menu": True,
        },
    ]

    if args.dry_run:
        print(json.dumps({"exe": str(exe), "stage": args.stage, "size": args.size, "cases": cases}, indent=2))
        return 0

    if not exe.exists():
        raise SystemExit(f"kjk binary not found at {exe}; build with `cargo build --release -p launcher --features probes,fsr`")

    scratch = REPO_ROOT / "target" / "perf-fg-suite"
    scratch.mkdir(parents=True, exist_ok=True)
    results = []
    for case in cases:
        print(f"Running {case['name']}...", flush=True)
        res = run_case(
            exe,
            scratch,
            case,
            args.stage,
            args.size,
            args.mode,
            args.aa,
            args.shadows,
            args.warmup,
            args.measure,
            args.timeout,
        )
        results.append(res)

    print("\n| Case | Real ms | Real FPS | Presented FPS | FG state | FG own ms | in_flight | Present p50 ms | Driver ms |")
    print("|---|---:|---:|---:|---|---:|---:|---:|---:|")
    for r in results:
        real_ms = f"{r['measured_real_ms']:.2f}" if r.get("measured_real_ms") else "n/a"
        real_fps = f"{r['measured_real_fps']:.1f}" if r.get("measured_real_fps") else "n/a"
        fg = r.get("frame_gen") or {}
        disp_fps = f"{fg['presented_fps']:.1f}" if fg.get("presented_fps") else "n/a"
        fg_state = str(fg.get("state", "n/a"))
        fg_own = f"{r['fg_gpu_own_ms']:.2f}" if r.get("fg_gpu_own_ms") else "n/a"
        lat = r.get("latency") or {}
        inflight = str(lat.get("in_flight", "n/a"))
        pres = lat.get("present_fg_on") or lat.get("present_fg_off") or {}
        lat_p50 = f"{pres['p50']:.1f}" if pres.get("p50") is not None else "n/a"
        drv = lat.get("driver_ms")
        drv_s = f"{drv[0]:.1f}/{drv[1]:.1f}" if isinstance(drv, list) and len(drv) == 2 else "n/a"
        print(f"| {r['name']} | {real_ms} | {real_fps} | {disp_fps} | {fg_state} | {fg_own} | {inflight} | {lat_p50} | {drv_s} |")

    out_path = Path(args.out).resolve() if args.out else scratch / "report.json"
    out_path.write_text(json.dumps(results, indent=2) + "\n", encoding="utf-8")
    print(f"\nWrote FG benchmark report: {out_path}")

    failures = evaluate_gates(results)
    if failures:
        print("\nFG gate failures:", file=sys.stderr)
        for f in failures:
            print(f"  - {f}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
