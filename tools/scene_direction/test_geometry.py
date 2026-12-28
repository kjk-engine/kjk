"""Tests for the warnings about the room, the picture and the reactions, with the example scene."""

import copy
import json
import unittest
from pathlib import Path

import check_scene

HERE = Path(__file__).parent
read = lambda name: json.loads((HERE / name).read_text("utf8"))
SCENE, FACTS, MOVES = read("scene.example.json"), read("scene.example.facts.json"), read("catalogue.start.json")
# Tara stands at the winch and faces it. The gangway lies ahead of the crate, and behind somebody at the winch.
CLOCK = {"winch": {"winch": 12, "gangway": 6, "crate": 5, "board": 12}, "gangway": {"winch": 12, "crate": 12, "board": 3}, "crate": {"winch": 12, "gangway": 6, "board": 2}}
TARA, PLAYER = ({"kind": "actor", "id": who} for who in ("tara", "player"))


def spot(name: str) -> dict:
    return {"kind": "spot", "id": name}


def shot(kind: str, on: dict, **more) -> dict:
    return {"at": "start", "mode": "cut", "shot": kind, "on": on, **more}


def line(scene: dict, node: str, **new):
    next(each for each in scene["lines"] if each["node"] == node).update(new)


def nod(who: str, at, move: str = "nods", **more) -> dict:
    return {"who": who, "move": move, "lands_on": at, "size": 0.2, "why": "x", **more}


def everybody_stands(scene, facts):
    scene["cast"]["tara"]["begins"] = {"spot": "board", "posture": "stand", "faces": PLAYER, "holds": {}, "activity": None}
    del scene["props"]["spanner"]
    scene["props"]["arrivals_board"]["starts_at"] = {"spot": "board"}
    for each in scene["lines"]:
        each.update(actions=[], variants=[], eyes=[], camera=[{"at": "start", "mode": "keep"}])
    more = copy.deepcopy(scene["lines"][3])
    more.update(node="E4", comes_from=["E3->R4"], camera=[{"at": "start", "mode": "keep"}])
    scene["lines"].append(more)
    for waits in (each["waits"] for each in scene["lines"] if each["waits"]):
        for wait in waits.values():
            wait["looks"] = [{"kind": "dir", "value": "down"}]
    facts["lines"].append({**facts["lines"][3], "node": "E4", "comes_from": ["E3->R4"]})


def a_guard_watches_the_player(scene, facts):
    for each in (scene, facts):
        each["cast"]["guard"] = copy.deepcopy(each["cast"]["player"])
    scene["cast"]["guard"]["begins"]["faces"] = PLAYER
    for waits in (each["waits"] for each in scene["lines"] if each["waits"]):
        waits["guard"] = copy.deepcopy(waits["player"])


CASES = {
    "the camera stands behind her back": (lambda s, f: line(s, "E0", camera=[shot("medium", TARA, over=spot("gangway"))]), "stands behind the back of tara"),
    "what she faces cannot be behind her": (lambda s, f: line(s, "E0", camera=[shot("medium", TARA, second=spot("board"))]), "cannot be behind tara"),
    "she looks backwards without a turn": (lambda s, f: line(s, "E0", eyes=[{"who": "tara", "at": 4, "to": spot("gangway")}]), "lies behind"),
    "a movement outside the picture": (lambda s, f: line(s, "E0", camera=[shot("close", PLAYER)], actions=[nod("tara", 5, "lifts_chin")]), "is outside the picture"),
    "a hand in a close picture": (lambda s, f: line(s, "E0", camera=[shot("close", TARA)], actions=[nod("tara", 5, "opens_palm", side="left")]), "moves an arm"),
    "two people who are far apart": (lambda s, f: (f["distances_m"].update({"winch|gangway": 9.0}), line(s, "E0", camera=[shot("two", TARA, second=PLAYER)])), "9 m apart"),
    "a listener who is too early": (lambda s, f: line(s, "E0", actions=[nod("player", 0, optional=True)]), "before the words can be understood"),
    "everything on one word": (
        lambda s, f: line(s, "E0", face=[{"who": "tara", "at": 5, "feel": {"sad": 0.2}}], eyes=[{"who": "tara", "at": 5, "to": spot("winch")}], actions=[nod("tara", 5)]),
        "eyes, face and body of tara",
    ),
    "a blind person who moves the eyes": (
        lambda s, f: (s["cast"]["tara"]["limits"].append("blind"), f["cast"]["tara"]["limits"].append("blind"), line(s, "E0", eyes=[{"who": "tara", "at": 4, "to": spot("winch"), "head_follow": 0.3}])),
        "has to turn the whole head",
    ),
    "a look outside the picture": (
        lambda s, f: line(s, "E0", camera=[shot("close", TARA)], eyes=[{"who": "player", "at": 4, "to": spot("winch"), "optional": True}]),
        "player looks somewhere, but the picture shows only tara",
    ),
    "a cut that a skipped line loses": (
        lambda s, f: (line(s, "E0", camera=[shot("close", TARA), {**shot("close", PLAYER), "at": 5}]), line(s, "E1", camera=[{"at": "start", "mode": "keep"}])),
        "it would still show tara",
    ),
    "a jump when branches meet": (
        lambda s, f: (
            next(each for each in f["lines"] if each["node"] == "E3").update(may_reset=True),
            line(s, "E3", camera=[shot("medium", TARA)], actions=[], variants=[], resets={"player": {"spot": "gangway", "posture": "stand", "faces": TARA, "holds": {}, "activity": None}}),
        ),
        "player jumps to stand at gangway",
    ),
    "a look that changes nothing": (
        lambda s, f: line(s, "E0", eyes=[{"who": "tara", "at": at, "to": spot("board")} for at in ("start", 5)]),
        "tara looks at board, but does that already",
    ),
    "the same direction again and again": (
        lambda s, f: [each.update(eyes=[{"who": "tara", "at": "start", "to": {"kind": "dir", "value": "aside"}}]) for each in s["lines"]],
        "tara looks aside in",
    ),
    "a way in from another scene": (
        lambda s, f: (line(s, "E1", camera=[{"at": "start", "mode": "keep"}]), [line(each, "E1", comes_from=["E0->R1", "E99->R1"]) for each in (s, f)]),
        "another scene leads here too",
    ),
    "a listener who looks at the wrong person": (a_guard_watches_the_player, "guard still looks at player while somebody else speaks"),
    "two people on a spot for one": (lambda s, f: s["cast"]["player"]["begins"].update(spot="winch"), "where there is room for one"),
    "nobody uses the room": (everybody_stands, "everybody stands on open floor"),
}


class GeometryTest(unittest.TestCase):
    def warnings(self, change=lambda scene, facts: None) -> list[str]:
        scene, facts = copy.deepcopy((SCENE, FACTS))
        facts["clock_from"] = copy.deepcopy(CLOCK)
        change(scene, facts)
        faults, warnings = check_scene.check(scene, facts, MOVES)
        self.assertEqual(faults, [])
        return [what for _, what in warnings]

    def test_each_one_is_found(self):
        usual = self.warnings()
        for name, (change, expected) in CASES.items():
            with self.subTest(name):
                told = [what for what in self.warnings(change) if what not in usual]
                self.assertTrue(any(expected in what for what in told), told)

    def test_the_eyes_may_go_before_a_turn(self):
        def looks_back(scene, facts, **turn):
            facts["clock_from"]["gangway"]["crate"] = 6
            line(scene, "E0", eyes=[{"who": "player", "at": 4, "to": spot("crate"), "optional": True}], actions=[turn] if turn else [])

        turn = {"who": "player", "move": "turns_to", "from": 5, "to": 7, "target": spot("crate"), "size": 0.5, "why": "x", "optional": True}
        for more, expected in (({}, True), (turn, False)):
            told = self.warnings(lambda s, f: looks_back(s, f, **more))
            self.assertEqual(any("player looks at crate, which lies behind" in what for what in told), expected, told)


if __name__ == "__main__":
    unittest.main()
