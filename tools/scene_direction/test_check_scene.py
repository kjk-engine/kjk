"""Breaks the example in many ways and makes sure that check_scene.py finds each fault.

    python test_check_scene.py
"""

import copy
import json
import sys
import unittest
from pathlib import Path

from check_scene import Check, check

HERE = Path(__file__).parent
SCENE, FACTS, MOVES = (
    json.loads((HERE / name).read_text("utf8"))
    for name in ("scene.example.json", "scene.example.facts.json", "catalogue.start.json")
)
E0, E1, E2, E3 = range(4)



# What is broken, how, and a part of the fault that has to be found.
BROKEN = [
    ("a list as a calm face", lambda s, f: s["lines"][E0]["face"][0].update(feel=[]), "not of type 'object'"),
    ("an unknown feeling", lambda s, f: s["lines"][E0]["face"][0].update(feel={"tired": 0.3}), "tired"),
    ("a key with a mistake in it", lambda s, f: s["lines"][E0].update(camra=[]), "camra"),
    ("a missing line", lambda s, f: s["lines"].pop(E1), "the line is missing"),
    ("a word that does not exist", lambda s, f: s["lines"][E0]["stress"].append(10), "word 10 does not exist"),
    ("a word on a silent line", lambda s, f: s["lines"][E1]["face"][0].update(at=2), "no words that can be timed"),
    ("a word that nobody says", lambda s, f: s["lines"][E0].update(unspoken_words=[7]), "word 7 is not spoken"),
    ("a share on a spoken line", lambda s, f: s["lines"][E0]["eyes"][0].update(at={"frac": 0.5}), "share of the length"),
    ("a sound that nobody heard", lambda s, f: s["lines"][E2]["eyes"][0].update(at={"heard": "h9"}), "h9 is not in heard"),
    ("a note without an answer", lambda s, f: s["lines"][E2]["writer_notes"].pop(), "not every note"),
    ("a changed fact", lambda s, f: s["lines"][E2].update(speaker="player"), "speaker is not what the facts say"),
    ("a quoted line", lambda s, f: s.update(idea="She says that the clamp still sticks every morning."), "repeats the words"),
    ("a quoted note", lambda s, f: s["lines"][E1].update(meaning="She sees that the ship is missing."), "repeats the words"),
    ("an unknown movement", lambda s, f: s["lines"][E2]["actions"][1].update(move="jumps"), "not in the catalogue"),
    ("an unknown spot", lambda s, f: s["lines"][E1]["actions"][1]["state"].update(spot="roof"), "roof does not exist"),
    ("a walk that is too fast", lambda s, f: f["distances_m"].update({"crate|gangway": 9.0}), "to walk to crate"),
    ("a touch over a distance", lambda s, f: s["lines"][E3].update(variants=[]), "too far away from player"),
    ("a full hand", lambda s, f: s["lines"][E3]["actions"][0].update(side="right") or s["lines"][E2]["actions"].pop(0), "which holds spanner"),
    ("a missing hand", lambda s, f: [c["cast"]["tara"].update(limits=["left_hand_missing"]) for c in (s, f)], "left hand, which is missing"),
    ("a hidden face", lambda s, f: [c["cast"]["tara"].update(limits=["face_hidden"]) for c in (s, f)], "nobody can see the face"),
    ("nothing to interrupt", lambda s, f: s["cast"]["tara"]["begins"].update(activity=None), "there is none"),
    ("a wrong posture", lambda s, f: s["lines"][E2]["actions"].pop(1), "but the posture is bent_over"),
    ("two movements of one arm", lambda s, f: s["lines"][E2]["actions"][0].update(blend="layer") or s["lines"][E2]["actions"].insert(0, {"who": "tara", "move": "opens_palm", "from": 0, "to": 4, "side": "right", "size": 0.2, "why": "x"}), "right"),
    ("a player who must react", lambda s, f: s["lines"][E1]["actions"][1].pop("optional"), "has to be optional"),
    ("nobody waits", lambda s, f: s["lines"][E3]["waits"].pop("player"), "player has nothing to do"),
    ("waiting with a single movement", lambda s, f: s["lines"][E3]["waits"]["tara"].update(base="nods"), "not a movement that can go on"),
    ("a line without a way", lambda s, f: [c["lines"][E1].update(comes_from=["E3->R9"]) for c in (s, f)], "no way leads to this line"),
    ("a reset that is not allowed", lambda s, f: s["lines"][E3].update(resets={"tara": s["cast"]["tara"]["begins"]}), "do not allow a reset"),
    ("a variant without its action", lambda s, f: s["lines"][E3]["variants"][0]["override"].update(drop_action_ids=["hug"]), "no action hug"),
    ("a movement where the original game moves the bodies", lambda s, f: [c["meta"].update(staging_mode="staged") for c in (s, f)], "direct only faces and eyes"),
    ("a script that puts somebody far away", lambda s, f: f["lines"][E3].update(script_state={"player": {"spot": "gangway"}}) or s["lines"][E3].update(variants=[]), "too far away from player"),
    ("a line that is not still and has no rule", lambda s, f: s["lines"][E3].update(weight="small") or s["lines"][E3].pop("rule"), "'rule' is a required property"),
    ("a serious person who smiles", lambda s, f: s["lines"][E0]["face"][0].update(way="formal"), "smiles and is formal"),
    ("a smirk that lasts for minutes", lambda s, f: s["lines"][E3]["waits"]["tara"].update(feel={"smirk": 0.2}), "holds smirk while the player chooses"),
    ("a prop in two places", lambda s, f: s["props"]["spanner"].update(starts_at={"spot": "crate"}), "does not begin there"),
]


def renamed(scene, facts, moves):
    """The movement `nods` was joined with a new one, and the scene still uses the old name."""
    next(m for m in moves["moves"] if m["name"] == "nods")["name"] = "nods_once"
    moves["aliases"] = {"nods": "nods_once"}


def later_part(scene, facts, moves):
    for one in (scene, facts):
        one["lines"][E0]["comes_from"] = ["E90->R4"]
        one["meta"]["continues_from"] = [{"scene": "dock_tara_00", "edges": ["E90->R4"]}]


def works_while_waiting(scene, facts, moves):
    """The tool is in the hand, and a waiting movement has no side."""
    base = next(m for m in moves["moves"] + scene["new_moves"] if m["loops"] and "held_prop_kinds" in m["requires"])["name"]
    for one in (scene, facts):
        one["lines"][E0]["can_wait"] = True
    looks = [{"kind": "prop", "id": "winch"}] if "winch" in scene["props"] else [{"kind": "actor", "id": "player", "part": "face"}]
    scene["lines"][E0]["waits"] = {who: {"base": base if who == "tara" else "stand_idle", "looks": looks} for who in scene["cast"]}


# What has to be accepted.
RIGHT = [
    ("an old name of a movement", renamed),
    ("the second part of a long conversation", later_part),
    ("work with a tool while the player chooses", works_while_waiting),
    ("a serious person with a calm face", lambda s, f, m: s["lines"][E0]["face"][0].update(feel={}, way="formal")),
    ("a still line without a rule", lambda s, f, m: s["lines"][E3].update(weight="still") or s["lines"][E3].pop("rule")),
    ("a variant in which only one person waits differently", lambda s, f, m: s["lines"][E3]["variants"][0]["override"].update(waits={"tara": s["lines"][E3]["waits"]["tara"]})),
]


def _make_eight_line_scene():
    """Clone the example scene/facts into a valid 8-line linear scene (0 faults, 0 warnings)."""
    scene, facts = copy.deepcopy((SCENE, FACTS))
    # Remove E3 from base and rebuild E0..E7 cleanly from E0/E2 patterns.
    base_line_s = copy.deepcopy(scene["lines"][E0])
    base_line_f = copy.deepcopy(facts["lines"][E0])
    # Start Tara standing at winch with empty hands so gestures/waits are easy to configure.
    scene["cast"]["tara"]["begins"].update(posture="stand", holds={}, activity=None)
    scene["props"]["spanner"]["starts_at"] = {"spot": "winch"}
    lines_s, lines_f = [], []
    for i in range(8):
        ls = copy.deepcopy(base_line_s)
        lf = copy.deepcopy(base_line_f)
        node = f"E{i}"
        comes = ["start"] if i == 0 else [f"E{i - 1}->R{i - 1}"]
        ls["node"] = lf["node"] = node
        ls["comes_from"] = lf["comes_from"] = comes
        ls["writer_notes"] = []
        lf["notes"] = []
        ls["weight"] = "still"
        ls.pop("rule", None)
        ls["face"] = [{"who": "tara", "at": "start", "feel": {"polite": 0.2}}] if i == 0 else []
        ls["eyes"] = []
        ls["actions"] = []
        ls["stress"] = []
        ls["heard"] = []
        ls["can_wait"] = lf["can_wait"] = False
        ls["waits"] = None
        if i == 0:
            ls["camera"] = [
                {"at": "start", "mode": "cut", "shot": "medium", "on": {"kind": "actor", "id": "tara"}, "why": "opening"}
            ]
        else:
            ls["camera"] = [{"at": "start", "mode": "keep"}]
        lines_s.append(ls)
        lines_f.append(lf)
    scene["lines"] = lines_s
    facts["lines"] = lines_f
    scene["turn"] = None
    scene["beats"] = [{"from": "E0", "leads": "tara", "does": {"tara": "speaks", "player": "listens"}}]
    return scene, facts


def _soft_warning_checks() -> list[tuple[str, bool, str]]:
    """Run all Step 4 soft-warning checks and return (name, passed, detail) tuples."""
    results: list[tuple[str, bool, str]] = []

    # 1. cuts > stays in scenes with >= 8 lines (warns when cuts > stays, clean when stays >= cuts)
    s_ok, f_ok = _make_eight_line_scene()
    faults, warnings = check(s_ok, f_ok, MOVES)
    results.append(
        (
            "8-line scene with stays >= cuts has no camera warning",
            not faults and not any("cuts outnumber" in w for _, w in warnings),
            f"faults={faults} warnings={warnings}",
        )
    )
    s_cut, f_cut = _make_eight_line_scene()
    for i in range(5):
        s_cut["lines"][i]["camera"] = [
            {"at": "start", "mode": "cut", "shot": "medium", "on": {"kind": "actor", "id": "tara"}, "why": "cut"}
        ]
    faults, warnings = check(s_cut, f_cut, MOVES)
    results.append(
        (
            "8-line scene with cuts > stays warns without failing",
            not faults and any("5 cuts outnumber 3 stays" in w for _, w in warnings),
            f"faults={faults} warnings={warnings}",
        )
    )

    # 2. >= 4 facial cues on one actor inside a single line
    s_face3 = copy.deepcopy(SCENE)
    s_face3["lines"][E0]["face"] = [
        {"who": "tara", "at": "start", "feel": {"polite": 0.2}},
        {"who": "tara", "at": 2, "feel": {"sad": 0.2}},
        {"who": "tara", "at": 5, "feel": {"sad": 0.3}},
    ]
    faults, warnings = check(s_face3, FACTS, MOVES)
    results.append(
        (
            "3 face changes in one line does not trigger face-churn warning",
            not faults and not any("face changes in one line" in w for _, w in warnings),
            f"faults={faults} warnings={warnings}",
        )
    )
    s_face4 = copy.deepcopy(s_face3)
    s_face4["lines"][E0]["face"].append({"who": "tara", "at": 8, "feel": {"sad": 0.4}})
    faults, warnings = check(s_face4, FACTS, MOVES)
    results.append(
        (
            "4 face changes on one actor in one line warns without failing",
            not faults and any("tara has 4 face changes in one line" in w for _, w in warnings),
            f"faults={faults} warnings={warnings}",
        )
    )

    # 3. > 25% of body actions firing on start/word 0 (in scenes with >= 8 body actions)
    s_w0, f_w0 = _make_eight_line_scene()
    for i in range(8):
        s_w0["lines"][i]["weight"] = "small"
        s_w0["lines"][i]["rule"] = "TARA-R1"
        if i == 0:
            s_w0["lines"][i]["actions"] = [
                {"who": "tara", "move": "nods", "from": "start", "to": 2, "size": 0.2, "why": "reacts"}
            ]
        else:
            at = 0 if i in (1, 2) else 4
            s_w0["lines"][i]["actions"] = [
                {"who": "tara", "move": "nods", "lands_on": at, "size": 0.2, "why": "reacts"}
            ]
    faults, warnings = check(s_w0, f_w0, MOVES)
    results.append(
        (
            "3 of 8 body actions on start/word 0 warns (>25%)",
            not faults and any("3 of 8 body actions start on start/word 0" in w for _, w in warnings),
            f"faults={faults} warnings={warnings}",
        )
    )
    # Only 2 of 8 (25%, not >25%) -> no warning
    s_w0["lines"][2]["actions"][0]["lands_on"] = 4
    faults, warnings = check(s_w0, f_w0, MOVES)
    results.append(
        (
            "2 of 8 body actions on start/word 0 does not warn (<=25%)",
            not faults and not any("body actions start on start/word 0" in w for _, w in warnings),
            f"faults={faults} warnings={warnings}",
        )
    )

    # 4. > 60% of waits using stand_idle/stand_straight when props/furniture exist (>= 4 wait entries)
    s_wait = copy.deepcopy(SCENE)
    s_wait["lines"][E2]["waits"]["tara"]["base"] = "stand_straight"
    faults, warnings = check(s_wait, FACTS, MOVES)
    results.append(
        (
            "3 of 4 waits using stand_idle/stand_straight warns when props/furniture exist",
            not faults and any("3 of 4 waits use stand_idle/stand_straight" in w for _, w in warnings),
            f"faults={faults} warnings={warnings}",
        )
    )
    # Without props or furniture spots -> no stock-wait warning
    s_bare, f_bare = _make_eight_line_scene()
    s_bare["props"] = {}
    f_bare["spots"] = {"winch": {"affordances": ["stand"]}, "gangway": {"affordances": ["stand"]}}
    f_bare["distances_m"] = {"winch|gangway": 2.0}
    for i in (0, 1):
        s_bare["lines"][i]["can_wait"] = f_bare["lines"][i]["can_wait"] = True
        s_bare["lines"][i]["waits"] = {
            "tara": {"base": "stand_idle", "looks": [{"kind": "actor", "id": "player", "part": "face"}]},
            "player": {"base": "stand_straight", "looks": [{"kind": "actor", "id": "tara", "part": "face"}]},
        }
    faults, warnings = check(s_bare, f_bare, MOVES)
    results.append(
        (
            "stock waits without props/furniture do not trigger waits warning",
            not faults and not any("stand_idle/stand_straight" in w for _, w in warnings),
            f"faults={faults} warnings={warnings}",
        )
    )

    # 5. straightens_spine on droid, Hutt/non-humanoid, or anatomy-limited actor
    s_droid, f_droid = _make_eight_line_scene()
    s_droid["cast"]["tara"]["body_type"] = f_droid["cast"]["tara"]["body_type"] = "droid_biped"
    s_droid["lines"][0]["face"] = []
    s_droid["lines"][0]["weight"] = "small"
    s_droid["lines"][0]["rule"] = "DROID-R1"
    s_droid["lines"][0]["actions"] = [
        {"who": "tara", "move": "straightens_spine", "lands_on": 4, "size": 0.3, "why": "stiffens"}
    ]
    faults, warnings = check(s_droid, f_droid, MOVES)
    results.append(
        (
            "straightens_spine on droid_biped warns without failing",
            not faults and any("body_type=droid_biped" in w for _, w in warnings),
            f"faults={faults} warnings={warnings}",
        )
    )

    s_hutt, f_hutt = _make_eight_line_scene()
    s_hutt["cast"]["tara"]["body_type"] = f_hutt["cast"]["tara"]["body_type"] = "alien_nonhuman"
    s_hutt["cast"]["tara"]["limits"] = f_hutt["cast"]["tara"]["limits"] = ["no_legs"]
    s_hutt["lines"][0]["face"] = []
    s_hutt["lines"][0]["weight"] = "small"
    s_hutt["lines"][0]["rule"] = "HUTT-R1"
    s_hutt["lines"][0]["actions"] = [
        {"who": "tara", "move": "straightens_spine", "lands_on": 4, "size": 0.3, "why": "looms"}
    ]
    faults, warnings = check(s_hutt, f_hutt, MOVES)
    results.append(
        (
            "straightens_spine on alien_nonhuman with no_legs warns without failing",
            not faults and any("body_type=alien_nonhuman; limits=no_legs" in w for _, w in warnings),
            f"faults={faults} warnings={warnings}",
        )
    )

    # Direct Check test for custom limits no_arms / fixed_in_place
    s_lim, f_lim = _make_eight_line_scene()
    s_lim["cast"]["tara"]["limits"] = f_lim["cast"]["tara"]["limits"] = ["no_arms", "fixed_in_place"]
    s_lim["lines"][0]["weight"] = "small"
    s_lim["lines"][0]["rule"] = "LIM-R1"
    s_lim["lines"][0]["actions"] = [
        {"who": "tara", "move": "straightens_spine", "lands_on": 4, "size": 0.3, "why": "holds firm"}
    ]
    chk = Check(s_lim, f_lim, MOVES)
    chk.run()
    results.append(
        (
            "straightens_spine with no_arms/fixed_in_place limits warns",
            not chk.faults and any("fixed_in_place,no_arms" in w for _, w in chk.warnings),
            f"faults={chk.faults} warnings={chk.warnings}",
        )
    )

    # Ordinary humanoid using straightens_spine once should NOT warn
    s_hum, f_hum = _make_eight_line_scene()
    s_hum["lines"][0]["weight"] = "small"
    s_hum["lines"][0]["rule"] = "TARA-R1"
    s_hum["lines"][0]["actions"] = [
        {"who": "tara", "move": "straightens_spine", "lands_on": 4, "size": 0.3, "why": "gathers resolve"}
    ]
    faults, warnings = check(s_hum, f_hum, MOVES)
    results.append(
        (
            "straightens_spine on ordinary humanoid does not warn",
            not faults and not any("human spine move" in w for _, w in warnings),
            f"faults={faults} warnings={warnings}",
        )
    )

    return results


class TestCheckScene(unittest.TestCase):
    def test_example_and_regression_suite(self):
        self.assertEqual(main(), 0)

    def test_soft_warnings_individually(self):
        for name, ok, detail in _soft_warning_checks():
            with self.subTest(name=name):
                self.assertTrue(ok, f"{name}: {detail}")


def main() -> int:
    bad = 0
    faults, warnings = check(SCENE, FACTS, MOVES)
    if faults or warnings:
        print("the example has faults:", faults, warnings)
        bad += 1
    # A conversation that comes back to an earlier line has to end too.
    scene, facts = copy.deepcopy((SCENE, FACTS))
    for one in (scene, facts):
        one["lines"][E3]["comes_from"].append("E3->R4")
    faults, _ = check(scene, facts, MOVES)
    if faults:
        print("the loop has faults:", faults)
        bad += 1
    # A still line in which somebody changes four times gives a warning.
    scene = copy.deepcopy(SCENE)
    scene["lines"][E3]["eyes"] += [dict(scene["lines"][E3]["eyes"][0], at=at) for at in (4, 6)]
    faults, warnings = check(scene, FACTS, MOVES)
    if faults or not any("is still, but tara changes 5 times" in what for _, what in warnings):
        print("no warning about a still line:", faults, warnings)
        bad += 1
    # The writers asked for fear in the voice, and the camera looks at the other person.
    scene = copy.deepcopy(SCENE)
    away = {"at": "start", "mode": "cut", "shot": "over_shoulder", "on": {"kind": "actor", "id": "player", "part": "face"}, "over": {"kind": "actor", "id": "tara"}, "why": "x"}
    scene["lines"][E2]["camera"] = [away]
    faults, warnings = check(scene, FACTS, MOVES)
    if faults or not any("the camera never shows this face" in what for _, what in warnings):
        print("no warning about a hidden face:", faults, warnings)
        bad += 1
    # Somebody points in the middle of a walk, and the listener moves on the same word as the speaker.
    scene, warnings = copy.deepcopy(SCENE), []
    walk = next(a for a in scene["lines"][E1]["actions"] if "spot" in a.get("state", {}))
    scene["lines"][E1]["actions"].append({"who": walk["who"], "move": "opens_palm", "lands_on": {"frac": 0.3}, "side": "left", "size": 0.2, "optional": True, "why": "x"})
    scene["lines"][E0]["actions"] += [{"who": who, "move": "nods", "lands_on": 5, "size": 0.2, "optional": True, "why": "x"} for who in ("tara", "player")]
    _, warnings = check(scene, FACTS, MOVES)
    for part in ("still walking", "player and tara move on the same word 5"):
        if not any(part in what for _, what in warnings):
            print("no warning about the rhythm:", part, warnings)
            bad += 1
    soft = _soft_warning_checks()
    for name, ok, detail in soft:
        if not ok:
            print(f"soft warning failed: {name}. {detail}")
            bad += 1
    # One side of the mouth rises in two lines, and twice in one of them.
    scene = copy.deepcopy(SCENE)
    for line in (E0, E2):
        scene["lines"][line]["face"] = [{"who": "tara", "at": "start", "feel": {"contempt": 0.3}}]
    scene["lines"][E2]["face"].append({"who": "tara", "at": 3, "feel": {"angry": 0.2}, "way": "mocks"})
    faults, warnings = check(scene, FACTS, MOVES)
    for part in ("has smirk, contempt or mocks in 2 lines", "lifts one side of the mouth 2 times"):
        if faults or not any(part in what for _, what in warnings):
            print("no warning about the mouth:", part, faults, warnings)
            bad += 1
    for name, change in RIGHT:
        scene, facts, moves = copy.deepcopy((SCENE, FACTS, MOVES))
        change(scene, facts, moves)
        faults, _ = check(scene, facts, moves)
        if faults:
            print(f"wrongly refused: {name}. The faults were {faults}")
            bad += 1
    for name, change, expected in BROKEN:
        scene, facts = copy.deepcopy((SCENE, FACTS))
        change(scene, facts)
        faults, _ = check(scene, facts, MOVES)
        if not any(expected in what for _, what in faults):
            print(f"not found: {name}. The faults were {faults}")
            bad += 1
    count = len(BROKEN) + len(RIGHT) + 8 + len(soft)
    print(count - bad, "of", count, "tests passed")
    return bool(bad)


if __name__ == "__main__":
    sys.exit(main())
