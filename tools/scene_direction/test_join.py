"""Takes the example apart into the three parts, joins them again and compares the result.

    python test_join.py
"""

import copy
import json
import sys
from pathlib import Path

from check_scene import check
from join import CAST, LINE, OVERRIDES, WAITS, WHOLE, Wrong, join, skeleton

HERE = Path(__file__).parent
SCENE, FACTS, MOVES = (
    json.loads((HERE / name).read_text("utf8"))
    for name in ("scene.example.json", "scene.example.facts.json", "catalogue.start.json")
)
PART_OF = {"actions": "body", "face": "face", "eyes": "face", "camera": "camera", "waits": "body"}


def take_apart() -> dict[str, dict]:
    usual = {line["node"]: line for line in skeleton(FACTS, MOVES["version"])["lines"]}
    parts = {name: {"lines": {}} for name in LINE}
    parts["body"] |= {key: SCENE[key] for key in WHOLE - {"lines", "cast"}}
    parts["body"]["cast"] = {who: {key: one[key] for key in CAST} for who, one in SCENE["cast"].items()}
    for line in SCENE["lines"]:
        for name, part in parts.items():
            new = {key: line[key] for key in LINE[name] - {"waits"} if key in line and line[key] != usual[line["node"]].get(key)}
            if line["waits"] and name in WAITS:
                new["waits"] = {who: {k: v for k, v in one.items() if k in WAITS[name]} for who, one in line["waits"].items()}
            if name in OVERRIDES:
                new["original_overrides"] = {OVERRIDES[name]: line["original_overrides"][OVERRIDES[name]]}
            part["lines"][line["node"]] = copy.deepcopy(new)
        first = parts["body"]["lines"][line["node"]]
        first["original_overrides"]["why"] = line["original_overrides"]["why"]
        first.update({key: line[key] for key in ("variants", "sure", "questions")})
        for note in first.get("writer_notes", []):
            del note["kind"], note["status"]
    return parts


def main() -> int:
    good = 0
    scene = join(FACTS, take_apart(), MOVES["version"])
    want = copy.deepcopy(SCENE)
    want["meta"]["stage"] = "joined"
    different = [k for k in want if k != "lines" and scene[k] != want[k]]
    different += [f"{b['node']} {k}" for a, b in zip(scene["lines"], want["lines"]) for k in {*a, *b} if a.get(k) != b.get(k)]
    if different or check(scene, FACTS, MOVES)[0]:
        print("the joined example is different:", different, check(scene, FACTS, MOVES)[0])
    else:
        good += 1
    # Two parts change the same person in the same case, and nobody repeats what stays as it is.
    parts, case = take_apart(), {"wearing_helmet": "player"}
    parts["body"]["lines"]["E3"].setdefault("variants", []).append({"when": case, "override": {"waits": {"tara": {"base": "stand_idle"}}}})
    parts["face"]["lines"]["E3"].setdefault("variants", []).append({"when": case, "override": {"waits": {"tara": {"feel": {"sad": 0.2}}}}})
    scene = join(FACTS, parts, MOVES["version"])
    both = next(v for line in scene["lines"] for v in line["variants"] if v["when"] == case)["override"]["waits"]["tara"]
    if both["base"] != "stand_idle" or both["feel"] != {"sad": 0.2} or not both["looks"] or check(scene, FACTS, MOVES)[0]:
        print("the joined variant is wrong:", both, check(scene, FACTS, MOVES)[0])
    else:
        good += 1
    broken = [
        ("a key of another part", lambda p: p["face"]["lines"]["E0"].update(actions=[])),
        ("an unknown line", lambda p: p["camera"]["lines"].update(E9={})),
        ("an unknown person", lambda p: p["body"]["cast"].update(nobody={})),
        ("an unknown note", lambda p: p["body"]["lines"]["E0"]["writer_notes"].append({"id": "n7", "how": "x"})),
        ("somebody who waits without a choice", lambda p: p["face"]["lines"]["E0"].update(waits={"tara": {"looks": []}})),
    ]
    for name, change in broken:
        parts = take_apart()
        change(parts)
        try:
            join(FACTS, parts, MOVES["version"])
            print("not refused:", name)
        except Wrong:
            good += 1
    print(good, "of", len(broken) + 2, "tests passed")
    return good < len(broken) + 2


if __name__ == "__main__":
    sys.exit(main())
