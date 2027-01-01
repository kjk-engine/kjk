"""Performs every line of a folder without a picture and looks for lines that went wrong.

    python check.py LINES_FOLDER [--out REPORT.json]

It runs the program `face_act` (`cargo build -p face_act`) on every line file, measures the performance, and prints how each number is
spread and which lines lie outside its limits. The limits come from the tests of the living faces and from films of real people.
"""
from __future__ import annotations

import argparse
import json
import subprocess
import tempfile
from pathlib import Path

import numpy as np

REPOSITORY = Path(__file__).resolve().parents[2]
TOGETHER = 30

# name: (what it is, the least, the most)
LIMITS = {
    "closed": ("share of the B, M, P, F and V on which the lips close or the lip meets the teeth", 0.999, 1.0),
    "late": ("how far the middle of a closure lies from its sound, in seconds (95% of them)", 0.0, 0.08),
    "turn": ("how far the head turns, nods or tilts during the words, in degrees", 1.5, 60.0),
    "speed": ("how fast the head moves, in degrees a second (95% of the time)", 0.0, 45.0),
    "still": ("the longest time without any movement of the head, in seconds", 0.0, 1.0),
    "blinks": ("blinks a minute, in lines of at least 4 seconds", 4.0, 45.0),
    "jump": ("the largest step of a control between two pictures", 0.0, 0.22),
    "open": ("how far the jaw opens (95% of the time)", 0.03, 0.6),
    "ends_open": ("how far the jaw is open at the very end", 0.0, 0.3),
}


def measure(line: dict, take: dict) -> dict | None:
    sounds = [*line["sounds"], ["SIL", line["length"]]]
    spoken = [i for i, (name, _) in enumerate(line["sounds"]) if name != "SIL"]
    if not spoken:
        return None
    rate = take["rate"]
    head = np.array(take["head"])
    times = np.arange(len(head)) / rate - take["lead"]
    talks = (times >= sounds[spoken[0]][1]) & (times <= sounds[spoken[-1] + 1][1])
    closed, late = [], []
    for (name, begin), (_, end) in zip(sounds, sounds[1:]):
        if name not in ("B", "M", "P", "F", "V"):
            continue
        near = (times >= begin - 0.09) & (times <= end + 0.09)
        curve = np.array(take["seal" if name in "BMP" else "tuck"]) * near
        closed.append(curve.max() > 0.9)
        held = curve > 0.9 * curve.max() if curve.max() > 0 else near
        late.append(abs(times[held].mean() - (begin + end) / 2) if held.any() else 1.0)
    speed = np.linalg.norm(np.gradient(head, 1 / rate, axis=0), axis=1)
    longest = run = 0
    for slow in speed[talks] < 1.2:
        run = run + 1 if slow else 0
        longest = max(longest, run)
    lids = np.array(take["lids"])
    blinks = int(((lids[1:] > 0.5) & (lids[:-1] <= 0.5)).sum())
    controls = np.array(list(take["controls"].values()))
    jaw = np.array(take["controls"].get("jaw_drop", np.zeros(len(head))))
    seconds = len(head) / rate
    return {
        "closed": float(np.mean(closed)) if closed else 1.0,
        "late": float(np.percentile(late, 95)) if late else 0.0,
        "turn": float(np.ptp(head[talks], 0).max()) if talks.sum() > 2 else 0.0,
        "speed": float(np.percentile(speed[talks], 95)) if talks.any() else 0.0,
        "still": longest / rate,
        "blinks": blinks / seconds * 60 if seconds >= 4 else None,
        "jump": float(np.abs(np.diff(controls, axis=1)).max()),
        "open": float(np.percentile(jaw, 95)),
        "ends_open": float(jaw[-1]),
    }


def perform(program: Path, paths: list[Path]) -> dict[str, dict | None]:
    found = {}
    with tempfile.TemporaryDirectory() as folder:
        for first in range(0, len(paths), TOGETHER):
            some = paths[first : first + TOGETHER]
            takes = [Path(folder) / f"{path.stem}.take.json" for path in some]
            command = [str(program), *(str(p) for pair in zip(some, takes) for p in pair)]
            subprocess.run(command, check=True)
            for path, take in zip(some, takes):
                line = json.loads(path.read_text(encoding="utf8"))
                found[path.stem] = measure(line, json.loads(take.read_text(encoding="utf8")))
                take.unlink()
    return found


def main():
    ask = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ask.add_argument("lines", type=Path)
    ask.add_argument("--out", type=Path)
    ask.add_argument("--program", type=Path, default=REPOSITORY / "target/debug/face_act.exe")
    given = ask.parse_args()
    found = perform(given.program, sorted(given.lines.glob("*.json")))
    lines = {voice: numbers for voice, numbers in found.items() if numbers}
    print(len(lines), "lines performed,", len(found) - len(lines), "recordings without a sound")
    wrong: dict[str, dict] = {}
    for name, (what, least, most) in LIMITS.items():
        values = {voice: numbers[name] for voice, numbers in lines.items() if numbers[name] is not None}
        if not values:
            continue
        low, middle, high = np.percentile(list(values.values()), [5, 50, 95])
        outside = {voice: value for voice, value in values.items() if not least <= value <= most}
        print(f"\n{name}: {what}. Limit {least:g} to {most:g}.")
        print(f"  5% {low:.2f}, middle {middle:.2f}, 95% {high:.2f}. Outside: {len(outside)}", end=" ")
        print(" ".join(f"{voice}={value:.2f}" for voice, value in list(outside.items())[:6]))
        for voice, value in outside.items():
            wrong.setdefault(voice, {})[name] = round(value, 3)
    print(f"\n{len(wrong)} of {len(lines)} lines have a number outside its limits.")
    if given.out:
        given.out.write_text(json.dumps(wrong, indent=1), encoding="utf8")


if __name__ == "__main__":
    main()
