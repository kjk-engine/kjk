"""Splits people of existing facts whom facts.py took for one person, such as three HK-50 droids.

    python split_people.py [--root ~/kjk-scenes] [--apply] [--also JOB ...]

It changes the facts of jobs that have not begun, and of the jobs behind --also. It prints every scene in which people
are one person by mistake, also the finished ones. A new extraction would cut the conversations into other scenes.
"""

from __future__ import annotations

import argparse
import collections
import copy
import json
import sqlite3
from pathlib import Path

import facts
from refresh_moves import OPEN_STATES, refresh, vfs_of


def tags_of(line: dict, entries: list, owner_tag: str) -> dict[str, str]:
    """The tags that the game writes for the speaker and the listener of a line."""
    entry = entries[int(line["node"][1:])]
    return {"speaker": str(entry.get("Speaker") or owner_tag), "listener": str(entry.get("Listener") or "")}


def split(scene: dict, entries: list, vfs: facts.GameVfs, place: dict) -> dict[str, str]:
    """Gives each body its own entry in the cast. Gives back the new people with their tags."""
    cast, info, new, names = scene["cast"], scene["cast_info"], {}, {}
    companions = facts.TSL_COMPANIONS if vfs.game == "tsl" else facts.K1_COMPANIONS
    owner_tag = next((info[who].get("tag") or "" for who, one in cast.items() if one["binding"]["kind"] == "owner"), "")
    for line in scene["lines"]:
        for role, tag in tags_of(line, entries, owner_tag).items():
            who = line.get(role)
            if who not in cast or who == "player" or info[who].get("canonical_character") in companions:
                continue
            if not facts.has_own_body(tag, info[who].get("tag") or "", place):
                continue
            if tag.lower() not in names:
                name = next(f"{who}_{n}" for n in range(2, 99) if f"{who}_{n}" not in cast)
                found = facts._lookup_tag_creature(tag, place, vfs, scene["meta"]["module"])
                cast[name] = copy.deepcopy(cast[who]) | {"binding": {"kind": "tag", "tag": tag[:32]}}
                info[name] = info[who] | {"display_name": found.get("name") or tag, "tag": tag, "template": found.get("template", "")}
                for key in ("appearance_row", "appearance_label"):
                    if found.get("template"):
                        info[name][key] = found.get(key, info[who].get(key))
                names[tag.lower()], new[name] = name, tag
            line[role] = names[tag.lower()]
    if new:
        refresh(scene, vfs, place)
    return new


def main():
    ask = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ask.add_argument("--root", type=Path, default=facts.DEFAULT_OUT_DIR)
    ask.add_argument("--apply", action="store_true")
    ask.add_argument("--also", nargs="*", default=[])
    args = ask.parse_args()
    root, places, count = args.root.resolve(), {}, collections.Counter()
    base = sqlite3.connect(f"file:{root / 'state.db'}?mode=ro", uri=True)
    for job, state, scenes in base.execute("select job_id, state, scenes_json from jobs order by state, job_id"):
        for one in json.loads(scenes):
            path, key = root / one["facts_path"], (one["game"], one["module"])
            scene, vfs = json.loads(path.read_text("utf8")), vfs_of(one["game"])
            if key not in places:
                places[key] = facts.build_place(vfs, key[1])
            raw = vfs.get_resource(scene["meta"]["dlg"], facts.RES_DLG, key[1])
            new = split(scene, facts.parse_gff(raw)["EntryList"], vfs, places[key]) if raw else {}
            if not new:
                continue
            count[state] += 1
            print(state, job, path.stem, new)
            if args.apply and (state in OPEN_STATES or job in args.also):
                path.write_text(json.dumps(scene, ensure_ascii=False, indent=1) + "\n", "utf8")  # as facts.py writes it
    print(dict(count))


if __name__ == "__main__":
    main()
