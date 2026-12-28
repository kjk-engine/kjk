"""Prepares one batch of recordings for a listener who works on several jobs, and turns the answer into the reports.

    python listen.py make <folder> --root ~/kjk-scenes --jobs <job> [<job> ...]
    python listen.py check <folder>
    python listen.py split <folder> --root ~/kjk-scenes [--into <folder>]

`make` writes `listen.m4a`, `times.txt`, `words.txt`, `batch.json` and `brief.md`. The listener writes `first.json` and
`report.json` (LISTENER.md). `check` looks for gaps. `split` writes a `heard.json` (FORMAT.md chapter 3) for each job.
"""

import argparse
import json
import sqlite3
import subprocess
import sys
from pathlib import Path

HERE = Path(__file__).parent
GAP = 1.0  # seconds of silence between two recordings
SOUNDS = {"inhale", "exhale", "sigh", "gasp", "laugh", "chuckle", "sob", "cough", "throat_clear", "snort", "groan", "pause"}
FEELINGS = {"smile", "polite", "shy", "smirk", "happy", "grin", "laughing", "sad", "angry", "afraid", "surprised", "disgusted", "contempt", "pain"}
FITS = {"yes", "partly", "no"}

read = lambda path: json.loads(Path(path).read_text("utf8"))


def recordings(root: Path, jobs: list[str]) -> list[dict]:
    """Each spoken recording of these jobs once, sorted so that the recordings of one person follow each other."""
    base, found = sqlite3.connect(root / "state.db"), {}
    for job in jobs:
        scenes = json.loads(base.execute("select scenes_json from jobs where job_id = ?", (job,)).fetchone()[0])
        for scene in scenes:
            for line in read(root / scene["facts_path"])["lines"]:
                if not line.get("voice") or line["voice_kind"] != "spoken":
                    continue
                entry = found.setdefault(line["voice"], {**{k: line[k] for k in ("voice", "speaker", "words", "duration_s")}, "notes": [], "jobs": []})
                entry["notes"] += [n["text"] for n in line.get("notes") or [] if n["text"] not in entry["notes"]]
                entry["jobs"] += [job] if job not in entry["jobs"] else []
    base.close()
    return sorted(found.values(), key=lambda entry: entry["speaker"])


def sound(entries: list[dict], root: Path, out: Path):
    """One sound file with every recording. It writes the beginning of each one into its entry."""
    import numpy
    import film

    maps = film.load_sounds_map([path for path in (root / "tsl_recordings.jsonl", root / "k1_recordings.jsonl") if path.is_file()])
    parts, at = [], 0
    for entry in entries:
        clip = root / "clips" / f"{entry['voice']}.wav"
        if not clip.is_file():
            film.decode_to_wav(Path(maps[entry["voice"]]), clip)
        samples = film.read_pcm_mono_24k(clip)
        silence = numpy.zeros(int(GAP * film.SAMPLE_RATE), samples.dtype)
        entry["start_s"], entry["end_s"] = round(at / film.SAMPLE_RATE, 2), round((at + len(samples)) / film.SAMPLE_RATE, 2)
        parts += [samples, silence]
        at += len(samples) + len(silence)
    film.write_pcm_wav(out / "listen.wav", numpy.concatenate(parts))
    subprocess.run(["ffmpeg", "-y", "-v", "error", "-i", str(out / "listen.wav"), "-c:a", "aac", "-b:a", "96k", str(out / "listen.m4a")], check=True)
    (out / "listen.wav").unlink()


def make(root: Path, jobs: list[str], out: Path) -> int:
    out.mkdir(parents=True, exist_ok=True)
    entries = recordings(root, jobs)
    sound(entries, root, out)
    times, words = [], []
    for n, entry in enumerate(entries, 1):
        entry["n"] = n
        clock = f"{int(entry['start_s'] // 60)}:{entry['start_s'] % 60:05.2f}"
        times.append(f"{n}. {clock} ({entry['start_s']} s to {entry['end_s']} s) {entry['speaker']}")
        words.append(f"{n}. {entry['speaker']}: " + " ".join(f"{i}:{w[0]}" for i, w in enumerate(entry["words"])))
        words += [f"   note: {note}" for note in entry["notes"]]
    (out / "times.txt").write_text("\n".join(times) + "\n", "utf8")
    (out / "words.txt").write_text("\n".join(words) + "\n", "utf8")
    (out / "batch.json").write_text(json.dumps([{**e, "words": len(e["words"])} for e in entries], ensure_ascii=False, indent=1) + "\n", "utf8")
    command = f"Your folder is `{out}`. The check command is `{sys.executable} {HERE / 'listen.py'} check {out}`."
    (out / "brief.md").write_text((HERE / "LISTENER.md").read_text("utf8") + "\n" + command + "\n", "utf8")
    print(f"{len(entries)} recordings, {entries[-1]['end_s'] / 60:.1f} minutes")
    return 0


def faults(out: Path) -> list[str]:
    batch = read(out / "batch.json")
    try:
        first, report = ({e["n"]: e for e in read(out / name)} for name in ("first.json", "report.json"))
    except (OSError, ValueError, KeyError, TypeError) as wrong:
        return [f"first.json or report.json cannot be read: {wrong}"]
    found = []
    for entry in batch:
        n, a, b = entry["n"], first.get(entry["n"]), report.get(entry["n"])
        if not a or not b:
            found.append(f"{n}: is missing in {'first.json' if not a else 'report.json'}")
            continue
        if a.get("heard") is False or b.get("heard") is False:
            continue
        if not a.get("hearing"):
            found.append(f"{n}: has no hearing")
        numbers = [*b.get("stress", []), *b.get("unspoken", []), *(c[0] for c in b.get("changes", [])), *(f[0] for f in b.get("feels", []))]
        found += [f"{n}: word {w} does not exist, the last one is {entry['words'] - 1}" for w in numbers if not isinstance(w, int) or not 0 <= w < max(entry["words"], 1)]
        for kind, second, _ in b.get("sounds", []):
            if kind not in SOUNDS:
                found.append(f"{n}: {kind} is not a sound of the list")
            if not 0 <= second <= entry["duration_s"] + 0.05:
                found.append(f"{n}: {second} s lies outside the recording of {entry['duration_s']:.1f} s")
        for feel in [a.get("feel", {}), *(f[1] for f in b.get("feels", []))]:
            if set(feel) - FEELINGS or len(feel) > 2:
                found.append(f"{n}: {feel} is not a feeling of the list, or more than two")
        if b.get("fit", "yes") not in FITS:
            found.append(f"{n}: fit is {b['fit']}")
    return found


def full(entry: dict, first: dict, report: dict) -> dict:
    """One entry in the long form of FORMAT.md."""
    if first.get("heard") is False or report.get("heard") is False:
        return {"voice": entry["voice"], "heard": False}
    feel = first.get("feel", {})
    return {
        "voice": entry["voice"],
        "first_hearing": first["hearing"],
        "first_feel": feel,
        "actual_words": "same as the text" if not report.get("unspoken") else "some words are not spoken",
        "changes": [{"word": word, "what": what} for word, what in report.get("changes", [])],
        "stress": report.get("stress", [])[:3],
        "sounds": [{"id": f"h{i}", "second": s, "kind": kind, "strength": min(max(how, 0.1), 1)} for i, (kind, s, how) in enumerate(report.get("sounds", []), 1)],
        "unspoken_words": report.get("unspoken", []),
        "feels": [{"at": at, "feel": f} for at, f in report.get("feels") or [[0, feel]]],
        "hides": report.get("hides", ""),
        "note_fits": report.get("fit", "yes") if entry["notes"] else "no note",
        "heard": True,
    }


def split(root: Path, out: Path, into: Path | None) -> int:
    if found := faults(out):
        print("\n".join(found))
        return 1
    first, report = ({e["n"]: e for e in read(out / name)} for name in ("first.json", "report.json"))
    jobs = {}
    for entry in read(out / "batch.json"):
        for job in entry["jobs"]:
            jobs.setdefault(job, []).append(full(entry, first[entry["n"]], report[entry["n"]]))
    for job, entries in jobs.items():
        folder = (into or root / "jobs") / job
        folder.mkdir(parents=True, exist_ok=True)
        (folder / "heard.json").write_text(json.dumps(entries, ensure_ascii=False, indent=1) + "\n", "utf8")
        print(f"{job}: {len(entries)} recordings, {sum(not e['heard'] for e in entries)} not heard")
    return 0


def main() -> int:
    ask = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ask.add_argument("do", choices=("make", "check", "split"))
    ask.add_argument("folder", type=Path)
    ask.add_argument("--root", type=Path)
    ask.add_argument("--jobs", nargs="+", default=[])
    ask.add_argument("--into", type=Path)
    given = ask.parse_args()
    out = given.folder.resolve()
    if given.do == "make":
        return make(given.root.resolve(), given.jobs, out)
    if given.do == "split":
        return split(given.root.resolve(), out, given.into)
    found = faults(out)
    print("\n".join(found) or "everything is there")
    return bool(found)


if __name__ == "__main__":
    sys.exit(main())
