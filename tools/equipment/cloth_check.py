"""Tests the moving cloth of finished garments with the test program of the engine.

    python cloth_check.py i_m i_f                    the garments in the mod of the remade equipment
    python cloth_check.py i_m --mod <mod folder>     the garments in another mod
    python cloth_check.py i_m --slider weight=1      another body. This only shows the numbers and does not write them down

Run it after `to_game.py`. The cloth plays all clips of cloth_clips.json at 30, 60 and 144 pictures per second. The numbers go to
build/<name>/cloth_check.json, where `finish.py` reads them. The garment passes when every clip keeps the limits below, which are
the limits of docs/EQUIPMENT-BUILD.md. This document also tells how to build the program and what its numbers mean.

The program runs twice. The first run measures the cloth, and the second one only the time. The second run has one core of the processor for
itself and counts the time that its own thread works there. Other programs on the PC change this time by about 5 % from run to run. On a PC
that is busy on all cores, everything still takes up to a fifth longer than on a quiet one. When a clip is over the limit, the second run is
therefore repeated up to two times, and the round with the shortest time counts for each clip. Other programs only ever add time. The second
run plays the clips at 30 pictures per second, because a picture takes longest there.
"""
from __future__ import annotations

import argparse
import subprocess
import tempfile
from pathlib import Path

from common import BUILD, GENDER, HERE, REPO, read_json, say, write_json
from only_one import one_of

PROGRAM = REPO / "tools/mpfb_mannequin/work_mpfb/equipment/bin/cloth-check.exe"
FPS = 30, 60, 144
JOBS = "2"             # clips at once. Several agents share this PC, so the check must not fill the processor.
# What is measured, the largest value that passes, and how it is told to people.
LIMITS = {"guide_stretch": (5.0, "% stretch"), "rest_s": (2.0, "s until the cloth rests"), "shake_mm": (0.1, "mm of shaking at rest")}
# The largest part of the garment's picture that may show something coming through the cloth, in percent: for a fault that lasts 0.1 seconds or
# longer, and for a shorter one. The program leaves out the places where the clip puts one part of the body into another one.
SEEN = {"long": 0.1, "brief": 0.4}
# The clips in which the project owner accepted what comes through the cloth of a garment, and the largest part of the picture for each of them,
# in percent. Only the owner adds a clip here.
ACCEPTED = HERE / "cloth_accepted.json"
MS = 1.2               # the longest time for a picture in any clip, in milliseconds
TIME_FPS, RUNS, ROUNDS = 30, 5, 3
WAY = f"processor time of the thread, alone on one core, the middle of {RUNS} runs at {TIME_FPS} pictures per second, in the quietest of up to {ROUNDS} rounds"


def play(name: str, mod: Path, sliders: list, *how: str) -> list:
    """The numbers of every clip, from one run of the program."""
    with tempfile.TemporaryDirectory() as folder:
        path = Path(folder) / "numbers.json"
        r = subprocess.run([str(PROGRAM), "--mod", str(mod), "--body", GENDER[name[-1]], "--outfit", f"kotor_{name}", "--clips", str(HERE / "cloth_clips.json"), *how,
                            *(a for s in sliders for a in ("--slider", s)), "--json", str(path)], capture_output=True, text=True, encoding="utf-8")
        if r.returncode:
            raise SystemExit(f"{name}: {(r.stdout + r.stderr)[-600:]}")
        rows = read_json(path)["clips"]
        if "long" not in rows[0]["seen"]:
            raise SystemExit(f"{PROGRAM} is older than the rule about the time of a fault. Build it again as docs/EQUIPMENT-BUILD.md tells.")
        return rows


def measure(name: str, mod: Path, sliders: list, fps=FPS) -> tuple[list, list]:
    """The numbers of the cloth, and the times."""
    rows = play(name, mod, sliders, "--fps", ",".join(map(str, fps)), "--jobs", JOBS, "--no-time")
    return rows, clock(name, mod, sliders)


def clock(name: str, mod: Path, sliders: list) -> list:
    """The time of every clip."""
    best = {}
    for _ in range(ROUNDS):
        with one_of(1, "cloth-time"):          # all these runs use the same core
            for r in play(name, mod, sliders, "--fps", str(TIME_FPS), "--jobs", "1", "--time", "--alone", "--runs", str(RUNS)):
                best[r["clip"]] = min(best.get(r["clip"], r), r, key=lambda x: x["cpu_median"])
        if all(r["cpu_median"] <= MS for r in best.values()):
            break
    return list(best.values())


def judge(rows: list, times: list, accepted: dict | None = None) -> dict:
    """The worst numbers of each frame rate, what shows through the cloth, the time, and every clip that breaks a limit. `accepted` has the
    clips of this garment in `ACCEPTED`."""
    accepted = accepted or {}

    def over(row: dict) -> list:
        """The faults of a clip that are above their limit, as the program tells them."""
        return [row["seen"][k] for k, most in SEEN.items() if row["seen"][k]["worst"] > most]

    def through(row: dict) -> list:
        """The same without the faults that the owner accepted."""
        return [f for f in over(row) if f["worst"] > accepted.get(row["clip"], 0)]

    out = {"passed": True, "wrong": []}
    for fps in sorted({r["fps"] for r in rows}):
        mine = [r for r in rows if r["fps"] == fps]
        out[f"{fps} pictures per second"] = {
            "clips": len(mine), "largest stretch in percent": round(max(r["guide_stretch"] for r in mine), 1), "stretch of 99.9 % of all edges in percent": round(max(r["guide_stretch_999"] for r in mine), 1),
            "seconds until rest": round(max(r["rest_s"] for r in mine), 2), "shaking at rest in mm": round(max(r["shake_mm"] for r in mine), 3), "deepest in the floor in mm": round(max(r["floor_mm"] for r in mine), 1),
            "deepest in the body in mm": round(max(r["body"]["deepest_mm"] for r in mine)), "something through the cloth for 0.1 seconds or longer in percent": round(max(r["seen"]["long"]["worst"] for r in mine), 2),
            "for a shorter time": round(max(r["seen"]["brief"]["worst"] for r in mine), 2), "clips over these limits": sum(bool(through(r)) for r in mine)}
        for r in mine:
            out["wrong"] += [f"{r['clip']} at {fps}: {r[k]:.1f} {words}" for k, (most, words) in LIMITS.items() if r[k] > most]
            out["wrong"] += [f"{r['clip']} at {fps}: {f['worst']:.2f} % of the picture shows {f['what']} for {f['lasts']:.2f} s from {f['from']:.2f} s" for f in through(r)]
    out["through the cloth"] = {"clips over the limits": len({r["clip"] for r in rows if through(r)}), "of": len({r["clip"] for r in rows})}
    for k, words in (("long", "for 0.1 seconds or longer"), ("brief", "for a shorter time")):
        worst = max(rows, key=lambda r: r["seen"][k]["worst"])
        fault = worst["seen"][k]
        out["through the cloth"] |= {f"{words}, in percent": round(fault["worst"], 2), f"limit {words}": SEEN[k]}
        if fault["worst"]:
            out["through the cloth"][f"clip {words}"] = f"{worst['clip']} at {worst['fps']}, {fault['what']} for {fault['lasts']:.2f} s"
    out["accepted by the owner"] = {f"{r['clip']} at {r['fps']}": f"{f['worst']:.2f} % of the picture shows {f['what']} for {f['lasts']:.2f} s, and {accepted[r['clip']]} % is accepted"
                                    for r in rows for f in over(r) if f not in through(r)}
    holes = max(rows, key=lambda r: r["seen"]["folds"])
    out["only for information"] = {"worst frame with the overlaps of the body in percent": round(max(r["seen"]["worst"] for r in rows), 2), "the same without the skin below the floor": round(max(r["seen"]["worst_above_floor"] for r in rows), 2),
                                   "through the cloth, when the body above a skirt counts like an arm": round(max(r["seen"]["second"] for r in rows), 2), "cloth over a belt in percent": round(max(r["seen"]["belt"] for r in rows), 2),
                                   "holes where the cloth comes through itself in percent": round(holes["seen"]["folds"], 2), "clip with the holes": f"{holes['clip']} at {holes['fps']}",
                                   "longest time with holes in seconds": round(max(r["seen"]["folds_longest_s"] for r in rows), 2)}
    slow = max(times, key=lambda r: r["cpu_median"])
    out["time"] = {"ms for a picture in the slowest clip": round(slow["cpu_median"], 2), "clip": slow["clip"], "ms in walk": next((round(r["cpu_median"], 2) for r in times if r["clip"] == "walk"), None),
                   "limit": MS, "clips over the limit": sum(r["cpu_median"] > MS for r in times), "way": WAY}
    out["wrong"] += [f"{r['clip']}: {r['cpu_median']:.2f} ms for a picture" for r in times if r["cpu_median"] > MS]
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
        got = judge(*measure(name, a.mod, a.slider, a.fps), read_json(ACCEPTED).get(name))
        if not a.slider and tuple(a.fps) == FPS:
            write_json(BUILD / name / "cloth_check.json", got)
        for k, v in got.items():
            if isinstance(v, dict):
                say(f"{name}, {k}: " + ", ".join(f"{n} {x}" for n, x in v.items()))
        say(f"{name}: the moving cloth " + ("passes" if got["passed"] else f"breaks {len(got['wrong'])} limits. " + "; ".join(got["wrong"])))


if __name__ == "__main__":
    main()
