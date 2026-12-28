"""Makes a scene file (FORMAT.md) from the facts and the parts of the specialists.

    python join.py facts.json body.json face.json camera.json scene.json [--catalogue catalogue.json]

Everything that the facts say comes from the facts, so nobody has to write it. A part leaves out every key that has
nothing to say, and this program fills in the usual value. It refuses a key that belongs to another part.
"""

import argparse
import copy
import json
import sys
from pathlib import Path

# Which part may write which keys.
WHOLE = {"idea", "image", "turn", "beats", "cast", "props", "new_moves", "lines"}
CAST = {"wants", "hides", "begins"}
LINE = {
    "body": {"weight", "meaning", "rule", "writer_notes", "actions", "world", "resets", "pacing", "mode", "waits"},
    "face": {"face", "eyes", "stress", "heard", "unspoken_words", "waits"},
    "camera": {"camera"},
}
ALL = {"sure", "questions", "variants", "original_overrides"}
WAITS = {"body": {"base", "fidget"}, "face": {"looks", "feel"}}
OVERRIDES = {"body": "anim_list", "camera": "camera"}
FROM_FACTS = ("node", "voice", "voice_kind", "speaker", "duration_s", "comes_from", "can_wait")


class Wrong(Exception):
    pass


def skeleton(facts: dict, version: str) -> dict:
    """The scene with everything that a program knows, and the usual value for the rest."""
    calm = {"wants": "", "hides": "", "begins": None}
    lines = [
        {
            **{key: line[key] for key in FROM_FACTS},
            "words": len(line["words"]),
            "writer_notes": [],
            "weight": "still",
            "original_overrides": {"anim_list": "replace", "camera": "replace"},
            "face": [],
            "stress": [],
            "heard": [],
            "eyes": [],
            "actions": [],
            "camera": [{"at": "start", "mode": "keep"}],
            "waits": {} if line["can_wait"] else None,
            "variants": [],
            "sure": 1.0,
            "questions": [],
        }
        for line in facts["lines"]
    ]
    return {
        "format": 1,
        "meta": {**facts["meta"], "catalogue_version": version, "stage": "joined", "edited_by": "agent"},
        "idea": "",
        "image": "",
        "turn": None,
        "beats": [],
        "cast": {who: {**fact, **calm} for who, fact in facts["cast"].items()},
        "props": {},
        "lines": lines,
        "new_moves": [],
    }


def only(place: str, given: dict, allowed: set):
    if extra := set(given) - allowed:
        raise Wrong(f"{place}: {', '.join(sorted(extra))} does not belong here")


def add_line(line: dict, new: dict, part: str, notes: dict):
    place = f"{part} {line['node']}"
    only(place, new, LINE[part] | ALL | {"node"})
    for key in LINE[part] - {"waits", "writer_notes"} & set(new):
        line[key] = new[key]
    # The kind of a note is in the facts, and `used` is the usual status.
    for note in new.get("writer_notes", []):
        if note.get("id") not in notes:
            raise Wrong(f"{place}: the facts have no note {note.get('id')}")
        line["writer_notes"].append({"kind": notes[note["id"]], "status": "used", **note})
    for who, wait in (new.get("waits") or {}).items():
        only(f"{place} waits {who}", wait, WAITS[part])
        if line["waits"] is None:
            raise Wrong(f"{place}: nobody waits here, because the player has no choice")
        line["waits"].setdefault(who, {}).update(wait)
    if "original_overrides" in new:
        over = new["original_overrides"]
        only(f"{place} original_overrides", over, {OVERRIDES.get(part, "why"), "why"})
        why = " ".join(filter(None, (line["original_overrides"].get("why"), over.get("why"))))
        line["original_overrides"].update(over, **({"why": why} if why else {}))
    for variant in copy.deepcopy(new.get("variants", [])):
        for who, wait in (variant["override"].get("waits") or {}).items():
            only(f"{place} variants waits {who}", wait, WAITS.get(part, set()))
        same = next((v for v in line["variants"] if v["when"] == variant["when"]), None)
        if same is None:
            line["variants"].append(variant)
        elif both := (set(same["override"]) & set(variant["override"])) - {"waits"}:
            raise Wrong(f"{place}: two parts change {', '.join(sorted(both))} in the same variant")
        else:
            for who, wait in (variant["override"].get("waits") or {}).items():
                same["override"].setdefault("waits", {}).setdefault(who, {}).update(wait)
            same["override"].update({key: value for key, value in variant["override"].items() if key != "waits"})
    line["sure"] = min(line["sure"], new.get("sure", 1.0))
    line["questions"] += new.get("questions", [])


def finish(scene: dict):
    """Fills in what somebody has to do and what nobody wrote down."""
    for line in scene["lines"]:
        for who, wait in (line["waits"] or {}).items():
            wait.setdefault("base", "stand_idle")
            other = next((o for o in scene["cast"] if o != who), who)
            wait.setdefault("looks", [{"kind": "actor", "id": other, "part": "face"}])
        # A variant names only what is different, so the rest comes from the line.
        for variant in line["variants"]:
            for who, wait in (variant["override"].get("waits") or {}).items():
                other = next((o for o in scene["cast"] if o != who), who)
                usual = {"base": "stand_idle", "looks": [{"kind": "actor", "id": other, "part": "face"}]}
                variant["override"]["waits"][who] = {**usual, **(line["waits"] or {}).get(who, {}), **wait}
        if line["actions"] == [] and line["camera"][0].get("mode") == "original":
            line["original_overrides"]["camera"] = "keep"
        line["camera"].sort(key=lambda cue: cue["at"] != "start")


def join(facts: dict, parts: dict[str, dict], version: str) -> dict:
    scene = skeleton(facts, version)
    lines = {line["node"]: line for line in scene["lines"]}
    notes = {line["node"]: {n["id"]: n["kind"] for n in line.get("notes", [])} for line in facts["lines"]}
    body = parts["body"]
    only("body", body, WHOLE)
    for key in WHOLE - {"lines", "cast"} & set(body):
        scene[key] = body[key]
    for who, own in body.get("cast", {}).items():
        if who not in scene["cast"]:
            raise Wrong(f"body: the facts do not know {who}")
        only(f"body cast {who}", own, CAST)
        scene["cast"][who].update(own)
    for name, part in parts.items():
        if name != "body":
            only(name, part, {"lines"})
        given = part["lines"]
        # A part may be a list with `node` in each line, or an object with the node as the key.
        for new in given if isinstance(given, list) else [{"node": node, **line} for node, line in given.items()]:
            if new.get("node") not in lines:
                raise Wrong(f"{name}: the facts have no line {new.get('node')}")
            add_line(lines[new["node"]], new, name, notes[new["node"]])
    finish(scene)
    return scene


def main() -> int:
    ask = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    for name in ("facts", "body", "face", "camera", "scene"):
        ask.add_argument(name, type=Path)
    ask.add_argument("--catalogue", type=Path, default=Path(__file__).with_name("catalogue.start.json"))
    given = ask.parse_args()
    read = lambda path: json.loads(path.read_text("utf8"))
    try:
        parts = {name: read(getattr(given, name)) for name in LINE}
        scene = join(read(given.facts), parts, read(given.catalogue)["version"])
    except (Wrong, json.JSONDecodeError) as wrong:
        print("fault:", wrong)
        return 1
    given.scene.write_text(json.dumps(scene, ensure_ascii=False, indent=1) + "\n", "utf8")
    print("joined", len(scene["lines"]), "lines")
    return 0


if __name__ == "__main__":
    sys.exit(main())
