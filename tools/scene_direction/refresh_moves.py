"""Reads the scripts of existing facts again and corrects whom they move.

    python refresh_moves.py [--root ~/kjk-scenes] [--apply] [--also JOB ...] [--list FILE]

It changes nothing else in the facts, because a new extraction can cut a conversation into other scenes. Without
--apply it only counts. With --apply it writes the facts of scenes whose job has not begun. It never changes the
facts of a scene that is finished or being written, and names those that would change in the file of --list. The jobs of
--also are the exception. Their writers must be told what changed.
"""

from __future__ import annotations

import argparse
import collections
import json
import math
import sqlite3
from multiprocessing import Pool
from pathlib import Path

import facts
from script_moves import moves_of, settle

GAMES = {"k1": (facts.DEFAULT_K1_BASE, facts.DEFAULT_K1_OVERLAY), "tsl": (facts.DEFAULT_TSL_BASE, facts.DEFAULT_TSL_OVERLAY)}
OPEN_STATES = ("waiting", "ready")
MORE_MARKS = 8  # so many places that are reached only under a condition are added to a scene
ROOM = {"affordances": ["stand"], "room_for_more": True}  # what facts.py gives a mark on the floor
_vfs: dict[str, facts.GameVfs] = {}


def vfs_of(game: str) -> facts.GameVfs:
    if game not in _vfs:
        _vfs[game] = facts.GameVfs(game, *GAMES[game])
    return _vfs[game]


def people_of(scene: dict) -> tuple[dict[str, str], str | None]:
    """The names of the people by their tags in small letters, and the owner of the conversation."""
    people, owner = {}, None
    for who, someone in scene["cast"].items():
        tags = {someone["binding"].get("tag"), scene.get("cast_info", {}).get(who, {}).get("tag")}
        if someone["binding"]["kind"] == "player":
            continue
        people.update({tag.lower(): who for tag in tags if tag})
        if someone["binding"]["kind"] == "owner":
            owner = who
    return people, owner


def points_of(scene: dict, place: dict, names: list[str]) -> dict[str, tuple[float, float, float]] | None:
    """Where these places are. The facts do not say around which place the invented ones lie, but their distances tell it."""
    known = {name: (at["x"], at["y"], at["yaw"]) for name, at in (place.get("spot_coords") or {}).items()}
    missing = set(names) - set(known)
    if not missing:
        return {name: known[name] for name in names}
    pairs = [(key.split("|"), far) for key, far in scene["distances_m"].items() if missing & set(key.split("|"))]
    for anchor in [*(name for name in names if name in known), *known]:
        points = known | facts.invented_spots(*known[anchor][:2])
        if missing <= set(points) and all(abs(math.dist(points[a][:2], points[b][:2]) - far) < 0.02 for (a, b), far in pairs):
            return {name: points[name] for name in names}
    return None


def add_spots(scene: dict, place: dict, wanted: set[str]) -> set[str]:
    """Puts new places into the scene when all its places are known in the area. Gives back what is there afterwards."""
    names = [*scene["spots"], *sorted(wanted - set(scene["spots"]))]
    if len(names) == len(scene["spots"]) or place.get("portable"):
        return set(scene["spots"])
    points = points_of(scene, place, names)
    if points is None:
        return set(scene["spots"])
    distances, detours, clocks, _ = facts.compute_distances_and_clocks(points, place.get("obstacles"))
    old = set(scene["spots"])
    fresh = lambda key: not set(key.split("|")) <= old
    scene["distances_m"].update({key: far for key, far in distances.items() if fresh(key)})
    scene["detour_m"].update({key: far for key, far in detours.items() if fresh(key)})
    for name in names:
        scene["clock_from"].setdefault(name, {}).update({to: hour for to, hour in clocks[name].items() if name not in old or to not in old})
        scene["spots"].setdefault(name, (place.get("all_spots") or {}).get(name, ROOM))
    return set(scene["spots"])


def refresh(scene: dict, vfs: facts.GameVfs, place: dict) -> list[tuple[str, dict, dict]]:
    """Corrects one scene in place. Gives back the lines whose people end up somewhere else than the old facts said."""
    module, (people, owner) = scene["meta"]["module"], people_of(scene)
    marks, found, wanted = place.get("spot_tags") or {}, {}, {}
    entries = facts.parse_gff(vfs.get_resource(scene["meta"]["dlg"], facts.RES_DLG, module))["EntryList"]
    for line in scene["lines"]:
        state = {}
        given = facts.scripts_of(entries[int(line["node"][1:])]) if line.get("scripts") else []
        for script, (name, _, numbers) in zip(line.get("scripts", []), given, strict=True):
            if name != script["name"]:
                raise ValueError(f"{scene['meta']['scene']} {line['node']}: {script['name']} is not the script of the line")
            if any(numbers):
                script["params"] = numbers
            raw = vfs.get_resource(script["name"], facts.RES_NCS, module)
            if raw is None:
                continue
            moves, whole = moves_of(raw, vfs.get_routines(), script.get("param_str", ""), numbers)
            after, told = settle(moves, people, marks, owner)
            for move in moves:  # a mark is also worth knowing when only a condition leads somebody of the scene there
                who = {"self": owner, "player": "player"}.get(move["who"], people.get((move["who"] or "")[4:]))
                mark = marks.get((move["to"] or "")[4:])
                if who in scene["cast"] and mark and mark not in people.values():
                    wanted[mark] = True
            for key, value in (("moves", told), ("unread", not whole)):
                script.pop(key, None)
                if value:
                    script[key] = value
            state.update({who: spot for who, spot in after.items() if who in scene["cast"]})
        found[line["node"]] = state
    sure = {spot["spot"] for state in found.values() for spot in state.values()}
    known = add_spots(scene, place, sure | set(list(wanted)[:MORE_MARKS]))
    changed = []
    for line in scene["lines"]:
        old = line.pop("script_state", {})
        new = {who: spot for who, spot in found[line["node"]].items() if spot["spot"] in known}
        if new:
            line["script_state"] = new
        if new != old:
            changed.append((line["node"], old, new))
    scene["meta"].pop("facts_digest", None)
    scene["meta"]["facts_digest"] = facts.compute_facts_digest(scene)
    return changed


def one_module(task: tuple[str, str, list[tuple[Path, bool]], bool]) -> list[tuple[str, bool, list]]:
    game, module, paths, apply = task
    vfs = vfs_of(game)
    place, out = facts.build_place(vfs, module) if module != "global" else facts.portable_place(game, module), []
    for path, is_open in paths:
        scene = json.loads(path.read_text("utf8"))
        if not any(line.get("scripts") for line in scene["lines"]):
            continue
        changed = refresh(scene, vfs, place)
        if apply and is_open:
            path.write_text(json.dumps(scene, ensure_ascii=False, indent=1) + "\n", "utf8")  # as facts.py writes it
        if changed:
            out.append((str(path), is_open, changed))
    return out


def main():
    ask = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ask.add_argument("--root", type=Path, default=facts.DEFAULT_OUT_DIR)
    ask.add_argument("--apply", action="store_true")
    ask.add_argument("--also", nargs="*", default=[], help="Jobs whose facts change although they have begun")
    ask.add_argument("--list", type=Path)
    args = ask.parse_args()
    root = args.root.resolve()
    base = sqlite3.connect(f"file:{root / 'state.db'}?mode=ro", uri=True)
    groups = collections.defaultdict(list)
    for job, state, scenes in base.execute("select job_id, state, scenes_json from jobs"):
        for scene in json.loads(scenes):
            path = root / scene["facts_path"]
            if path.exists():
                groups[scene["game"], scene["module"]].append((path, state in OPEN_STATES or job in args.also))
    tasks = sorted(((*key, paths, args.apply) for key, paths in groups.items()), key=lambda task: -len(task[2]))
    with Pool(6) as pool:
        changed = [each for part in pool.imap_unordered(one_module, tasks) for each in part]
    for is_open, name in ((True, "not begun"), (False, "finished or running")):
        some = [lines for _, state, lines in changed if state == is_open]
        print(f"{name}: {len(some)} scenes with {sum(map(len, some))} lines change")
    if args.list:
        args.list.write_text(json.dumps(sorted((path, lines) for path, is_open, lines in changed if not is_open), indent=1), "utf8")


if __name__ == "__main__":
    main()
