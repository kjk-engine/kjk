"""Puts short scenes together into bigger jobs, because each job reads the same rules again.

    python pack.py --root ~/kjk-scenes [--lines 45] [--scenes 10] [--apply]

It takes only jobs of the team `middle` that nobody has started and that are not important. Scenes of one area stay
together, and so do scenes of one conversation. Jobs that somebody has listened to never mix with the others. Without
`--apply` it only counts. With it, it copies `state.db` first, and then replaces the old jobs with the new ones.
"""

import argparse
import json
import sqlite3
from collections import defaultdict
from datetime import datetime
from pathlib import Path

import state

OPEN = "state in ('ready', 'waiting') and team = 'middle' and important = 0 and heard_state in ('done', 'pending')"


def together(scenes: list[dict], lines: int, most: int) -> list[list[dict]]:
    """Fills the packs in the order of the story. A scene goes first to a pack that has the same conversation."""
    packs = []
    for scene in scenes:
        fits = [p for p in packs if len(p) < most and sum(s["voiced_lines"] for s in p) + scene["voiced_lines"] <= lines]
        same = [p for p in fits if any(s["dlg"] == scene["dlg"] for s in p)]
        pack = (same or fits or [None])[0]
        if pack is None:
            packs.append([scene])
        else:
            pack.append(scene)
    return packs


def plan(base: sqlite3.Connection, lines: int, most: int) -> tuple[list[dict], list[dict]]:
    """The old jobs that go away, and the new ones. A pack that is the same as an old job stays that job."""
    areas, old = defaultdict(list), {}
    for row in base.execute(f"select * from jobs where {OPEN} order by order_index, job_id"):
        job = {**dict(row), "scenes": json.loads(row["scenes_json"])}
        old[job["job_id"]] = job
        areas[job["game"], job["module"], job["heard_state"]] += [{**scene, "job": job["job_id"]} for scene in job["scenes"]]
    taken, new, kept = {row[0] for row in base.execute("select job_id from jobs")}, [], set()
    for (game, module, heard), scenes in areas.items():
        number = 0
        for pack in together(scenes, lines, most):
            from_jobs = list(dict.fromkeys(scene["job"] for scene in pack))
            if len(from_jobs) == 1 and len(pack) == len(old[from_jobs[0]]["scenes"]):
                kept.add(from_jobs[0])
                continue
            while (name := f"{game}_{module}_p2pack_{(number := number + 1):03}") in taken:
                pass
            taken.add(name)
            first = old[from_jobs[0]]
            new.append(
                {
                    "job_id": name,
                    "from": from_jobs,
                    "game": game,
                    "module": module,
                    "scenes": [{key: value for key, value in scene.items() if key != "job"} for scene in pack],
                    "order_index": first["order_index"],
                    "state": first["state"],
                    "heard_state": heard,
                }
            )
    return [job for name, job in old.items() if name not in kept], new


def apply(base: sqlite3.Connection, root: Path, gone: list[dict], new: list[dict]):
    people = {job["job_id"]: sorted({who for scene in job["scenes"] for who in json.loads((root / scene["facts_path"]).read_text("utf8"))["cast"]} - {"player"}) for job in new}
    for job in new:
        if job["heard_state"] == "done":
            reports = [json.loads((root / "jobs" / name / "heard.json").read_text("utf8")) for name in job["from"]]
            voices = {entry["voice"]: entry for report in reports for entry in (report["recordings"] if isinstance(report, dict) else report)}
            (root / "jobs" / job["job_id"]).mkdir(parents=True, exist_ok=True)
            (root / "jobs" / job["job_id"] / "heard.json").write_text(json.dumps(list(voices.values()), ensure_ascii=False, indent=1) + "\n", "utf8")
    with state.transaction(base):
        counts = json.loads(state.get_meta(base, "voiced_lines_by_job", "{}"))
        for job in gone:
            base.execute("delete from jobs where job_id = ?", (job["job_id"],))
            counts.pop(job["job_id"], None)
        for job in new:
            base.execute(
                "insert into jobs (job_id, game, module, scenes_json, state, team, order_index, characters_json, heard_state) values (?, ?, ?, ?, ?, 'middle', ?, ?, ?)",
                (*(job[key] for key in ("job_id", "game", "module")), json.dumps(job["scenes"], ensure_ascii=False), job["state"], job["order_index"], json.dumps(people[job["job_id"]]), job["heard_state"]),
            )
            counts[job["job_id"]] = sum(scene["voiced_lines"] for scene in job["scenes"])
        state.set_meta(base, "voiced_lines_by_job", json.dumps(counts, ensure_ascii=False, sort_keys=True))


def main() -> int:
    ask = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ask.add_argument("--root", type=Path, required=True)
    ask.add_argument("--lines", type=int, default=45)
    ask.add_argument("--scenes", type=int, default=10)
    ask.add_argument("--apply", action="store_true")
    given = ask.parse_args()
    root = given.root.resolve()
    base = state.opened(root / "state.db")
    before = base.execute(f"select count(*), sum(json_array_length(scenes_json)) from jobs where {OPEN}").fetchone()
    gone, new = plan(base, given.lines, given.scenes)
    print(f"{before[0]} jobs with {before[1]} scenes become {before[0] - len(gone) + len(new)} jobs")
    if given.apply and new:
        copy = root / f"state.db.before-pack-{datetime.now():%Y%m%d-%H%M%S}"
        with sqlite3.connect(copy) as safe:
            base.backup(safe)
        apply(base, root, gone, new)
        after = base.execute(f"select count(*), sum(json_array_length(scenes_json)) from jobs where {OPEN}").fetchone()
        print(f"now {after[0]} jobs with {after[1]} scenes, and the old state is in {copy}")
    base.close()
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
