"""Tests the moving cloth of finished garments with the test program of the engine.

    python cloth_check.py i_m i_f                    the garments in the mod of the remade equipment
    python cloth_check.py i_m --mod <mod folder>     the garments in another mod
    python cloth_check.py i_m --slider weight=1      another body. This only shows the numbers and does not write them down

Run it after `to_game.py`. The cloth plays all clips of clips.json at 30, 60 and 144 pictures per second. The numbers go to
build/<name>/cloth_check.json, where `finish.py` reads them. The garment passes when every clip keeps the limits below, which are
the limits of docs/EQUIPMENT-BUILD.md. This document also tells how to build the program and what its numbers mean.
"""
from __future__ import annotations

import argparse
import subprocess
import tempfile
from pathlib import Path

from common import BUILD, GENDER, HERE, REPO, read_json, say, write_json

PROGRAM = REPO / "target/cloth/release/cloth-check.exe"
FPS = 30, 60, 144
JOBS = "2"             # clips at once. Several agents share this PC, so the check must not fill the processor.
# What is measured, the largest value that passes, and how it is told to people.
LIMITS = {"guide_stretch": (5.0, "% stretch"), "rest_s": (2.0, "s until the cloth rests"), "shake_mm": (0.1, "mm of shaking at rest"), "ms_median": (1.2, "ms for a picture")}


def measure(name: str, mod: Path, sliders: list, fps=FPS) -> list:
    with tempfile.TemporaryDirectory() as folder:
        path = Path(folder) / "numbers.json"
        r = subprocess.run([str(PROGRAM), "--mod", str(mod), "--body", GENDER[name[-1]], "--outfit", f"kotor_{name}", "--clips", str(HERE / "clips.json"), "--fps", ",".join(map(str, fps)), "--jobs", JOBS,
                            *(a for s in sliders for a in ("--slider", s)), "--json", str(path)], capture_output=True, text=True, encoding="utf-8")
        if r.returncode:
            raise SystemExit(f"{name}: {(r.stdout + r.stderr)[-600:]}")
        return read_json(path)["clips"]


def judge(rows: list) -> dict:
    """The worst numbers of each frame rate, and every clip that breaks a limit."""
    out = {"passed": True, "wrong": []}
    for fps in sorted({r["fps"] for r in rows}):
        mine = [r for r in rows if r["fps"] == fps]
        out[f"{fps} pictures per second"] = {
            "clips": len(mine), "largest stretch in percent": round(max(r["guide_stretch"] for r in mine), 1), "stretch of 99.9 % of all edges in percent": round(max(r["guide_stretch_999"] for r in mine), 1),
            "seconds until rest": round(max(r["rest_s"] for r in mine), 2), "shaking at rest in mm": round(max(r["shake_mm"] for r in mine), 3), "deepest in the floor in mm": round(max(r["floor_mm"] for r in mine), 1),
            "deepest in the body in mm": round(max(r["body"]["deepest_mm"] for r in mine)), "ms for a picture in the slowest clip": round(max(r["ms_median"] for r in mine), 2)}
        for r in mine:
            out["wrong"] += [f"{r['clip']} at {fps}: {r[k]:.1f} {words}" for k, (most, words) in LIMITS.items() if r[k] > most]
    out["passed"] = not out["wrong"]
    return out


def main() -> None:
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("names", nargs="+")
    p.add_argument("--mod", type=Path, default=BUILD.parent / "mod_remade")
    p.add_argument("--slider", action="append", default=[])
    p.add_argument("--fps", type=lambda s: [int(x) for x in s.split(",")], default=FPS)
    a = p.parse_args()
    for name in a.names:
        got = judge(measure(name, a.mod, a.slider, a.fps))
        if not a.slider and tuple(a.fps) == FPS:
            write_json(BUILD / name / "cloth_check.json", got)
        for k, v in got.items():
            if isinstance(v, dict):
                say(f"{name}, {k}: " + ", ".join(f"{n} {x}" for n, x in v.items()))
        say(f"{name}: the moving cloth " + ("passes" if got["passed"] else f"breaks {len(got['wrong'])} limits. " + "; ".join(got["wrong"])))


if __name__ == "__main__":
    main()
