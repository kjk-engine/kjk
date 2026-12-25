"""Puts finished line files into a mod, where the game finds them.

    python pack.py LINES_FOLDER MOD_FOLDER

Each LINES_FOLDER/<voice>.json becomes MOD_FOLDER/lines/<voice>.kjkline without the numbers that only `moods.py` needs. The files hold
text and timings of the game's recordings, so a mod with them is for its owner's own copy of the game.
"""
from __future__ import annotations

import json
import sys
from pathlib import Path

ENGINE_READS = "text length sounds words rate loudness pitch lead effort acting moods".split()


def main(lines: Path, mod: Path):
    out = mod / "lines"
    out.mkdir(parents=True, exist_ok=True)
    count = size = 0
    for path in sorted(lines.glob("*.json")):
        line = json.loads(path.read_text(encoding="utf8"))
        line = {key: line[key] for key in ENGINE_READS if key in line}
        # A tenth of a semitone and a whole decibel are finer than the head shows.
        line["loudness"] = [round(value) for value in line["loudness"]]
        line["pitch"] = [round(value, 1) for value in line["pitch"]]
        raw = json.dumps(line, separators=(",", ":")).encode()
        (out / f"{path.stem.lower()}.kjkline").write_bytes(raw)
        count, size = count + 1, size + len(raw)
    print(f"{count} lines, {size / 1e6:.1f} MB")


if __name__ == "__main__":
    main(Path(sys.argv[1]), Path(sys.argv[2]))
