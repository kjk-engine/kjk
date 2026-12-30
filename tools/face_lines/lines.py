"""Makes the line files of many recordings.

    python lines.py LIST.jsonl LINES_FOLDER [--from N] [--count N]

LIST.jsonl comes from `games.py`. Each recording gets LINES_FOLDER/<voice>.json with its text, sounds, words, laughs, loudness and
pitch, as docs/FACE.md describes it. A line that has a file already keeps its `moods` and its `acting`. One process does about 65 lines a minute.
Several can share the work with `--from` and `--count`.
"""
from __future__ import annotations

import argparse
import io
import json
import subprocess
import time
from difflib import SequenceMatcher
from pathlib import Path

import numpy as np

import laughs
import speech
from words import spoken

def decode(path: Path) -> np.ndarray:
    """The games keep an MP3 behind a short WAV header, or a false beginning in front of the real sound."""
    raw = path.read_bytes()
    if raw[:4] == b"\xff\xf3\x60\xc4":
        raw = raw[470:]
    if raw[:4] == b"RIFF" and int.from_bytes(raw[4:8], "little") == 50:
        raw = raw[58:]
    command = ["ffmpeg", "-v", "error", "-i", "-", "-ac", "1", "-ar", str(speech.RATE), "-f", "wav", "-"]
    return speech.load(io.BytesIO(subprocess.run(command, input=raw, capture_output=True, check=True).stdout))


def line(wave: np.ndarray, written: str) -> dict:
    """The line file of a recording. `written` is its text with the directions of the writer."""
    length, text = len(wave) / speech.RATE, spoken(written)
    heard = speech.listen(wave, text)
    loud, pitch, middle = speech.curves(wave)
    made = {
        "text": text,
        "length": round(length, 3),
        "sounds": [[name, round(begin, 3)] for name, begin in heard.sounds],
        "words": [[word, round(begin, 3), round(end, 3)] for word, begin, end in heard.words],
        "effort": round(speech.effort(heard.sounds, length, wave), 3),
        "rate": speech.CURVE_RATE,
        "loudness": [round(float(v), 1) for v in loud],
        "pitch": [round(float(v), 2) for v in pitch],
        # The engine does not read these. `moods.py` compares them with the other lines of the same speaker.
        "fits": round(heard.fits, 2),
        "hz": round(middle, 1),
        "level": round(float(20 * np.log10(np.percentile(np.abs(wave), 98) + 1e-6)), 1),
    }
    made["laughs"] = laughs.find(wave, made, written)
    return made


def kept(moods: list[dict], before: list[list], after: list[list]) -> list[dict]:
    """The moods of an older line file, each at the same word as before. The words can have other numbers now."""
    old, new = ([word[0].lower() for word in words] for words in (before, after))
    places = {a + k: b + k for a, b, many in SequenceMatcher(None, old, new, False).get_matching_blocks() for k in range(many)}
    found = [max((at for at in places if at <= mood["at"]), default=None) for mood in moods]
    return [{**mood, "at": 0 if at is None else places[at]} for mood, at in zip(moods, found)]


def main():
    ask = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ask.add_argument("list", type=Path)
    ask.add_argument("out", type=Path)
    ask.add_argument("--from", dest="first", type=int, default=0)
    ask.add_argument("--count", type=int)
    given = ask.parse_args()
    given.out.mkdir(parents=True, exist_ok=True)
    rows = [json.loads(row) for row in given.list.open(encoding="utf8")][given.first :][: given.count]
    began, minutes, strange, failed = time.time(), 0.0, 0, 0
    for i, row in enumerate(rows, 1):
        out = given.out / f"{row['voice']}.json"
        try:
            made = line(decode(Path(row["wav"])), row["text"])
        except (subprocess.CalledProcessError, ValueError, RuntimeError) as error:
            print(row["voice"], repr(error)[:160], flush=True)
            failed += 1
            continue
        if out.exists():
            old = json.loads(out.read_text(encoding="utf8"))
            made.update({key: old[key] for key in ("moods", "acting") if key in old})
            if "moods" in made:
                made["moods"] = kept(made["moods"], old["words"], made["words"])
        out.write_text(json.dumps(made), encoding="utf8")
        minutes += made["length"] / 60
        strange += made["fits"] < speech.FITS
        if i % 100 == 0 or i == len(rows):
            print(f"{i} of {len(rows)} lines, {time.time() - began:.0f} s, {minutes:.1f} minutes of speech,", end=" ")
            print(f"{strange} do not fit their text, {failed} failed", flush=True)


if __name__ == "__main__":
    main()
