"""Tests for draft.py and packet.py with the example scene, which holds no text of the games."""

import copy
import json
import unittest
from pathlib import Path
from tempfile import TemporaryDirectory

import draft
import packet

HERE = Path(__file__).parent
read = lambda name: json.loads((HERE / name).read_text("utf8"))
SCENE, FACTS, CATALOGUE = read("scene.example.json"), read("scene.example.facts.json"), read("catalogue.start.json")
HEARD = {line["voice"]: {"voice": line["voice"], "heard": True, "sounds": line["heard"], "stress": line["stress"]} for line in SCENE["lines"] if line["voice"]}


def short(to: dict) -> str:
    return to["value"] if to["kind"] == "dir" else to["id"] + (f".{to['part']}" if "part" in to else "")


def shorten(cue: dict) -> dict:
    """The short forms of DRAFT.md for one entry of the finished example."""
    new = {k: short(v) if isinstance(v, dict) and "kind" in v else v for k, v in cue.items() if k != "optional"}
    for key in draft.ANCHORS:
        if isinstance(new.get(key), dict):
            new[key] = new[key].get("heard") or f"{new[key]['frac'] * 100:g}%"
    if "faces" in new.get("state", {}):
        new["state"] = {**new["state"], "faces": short(new["state"]["faces"])}
    return new


def example() -> dict:
    """The example scene as a writer would hand it in."""
    lines = {}
    for line in SCENE["lines"]:
        new = {k: line[k] for k in ("weight", "meaning", "rule", "variants", "sure") if k in line}
        new["writer_notes"] = {n["id"]: n["how"] for n in line["writer_notes"]}
        for key in ("face", "eyes", "actions", "world"):
            new[key] = [shorten(cue) for cue in line.get(key, [])]
        new["camera"] = [{k: v for k, v in shorten(cue).items() if k != "mode"} for cue in line["camera"]]
        if line["waits"]:
            new["waits"] = {who: {**wait, "looks": [short(look) for look in wait["looks"]]} for who, wait in line["waits"].items()}
        lines[line["node"]] = new
    cast = {who: {"wants": c["wants"], "hides": c["hides"], "begins": {**c["begins"], "faces": short(c["begins"]["faces"])}} for who, c in SCENE["cast"].items()}
    return {**{k: copy.deepcopy(SCENE[k]) for k in ("idea", "image", "turn", "beats", "props", "new_moves")}, "floor": "At the winch.", "cast": cast, "lines": lines}


def make(given: dict, heard: dict = HEARD) -> tuple[list, list, dict | None]:
    with TemporaryDirectory() as name:
        folder = Path(name)
        (folder / "draft.json").write_text(json.dumps(given), "utf8")
        faults, warnings = draft.make(folder, FACTS, CATALOGUE, heard)
        made = folder / "scene.json"
        return faults, warnings, json.loads(made.read_text("utf8")) if made.is_file() else None


class DraftTest(unittest.TestCase):
    def test_the_example_comes_back(self):
        faults, _, scene = make(example())
        self.assertEqual(faults, [])
        for line, wanted in zip(scene["lines"], SCENE["lines"]):
            for key in ("weight", "face", "eyes", "camera", "waits", "stress"):
                self.assertEqual(line[key], wanted[key], f"{line['node']} {key}")
            self.assertEqual([a["move"] for a in line["actions"]], [a["move"] for a in wanted["actions"]])
            self.assertEqual([h["id"] for h in line["heard"]], [h["id"] for h in wanted["heard"]])

    def test_rest_is_used_while_the_player_chooses(self):
        given = example()
        given["cast"]["tara"]["rest"] = "stand_tense"
        del given["lines"]["E3"]["waits"]
        faults, _, scene = make(given)
        self.assertEqual(faults, [])
        self.assertEqual(scene["lines"][3]["waits"]["tara"]["base"], "stand_tense")
        self.assertIn("player", scene["lines"][3]["waits"])

    def test_a_new_movement_in_the_short_form(self):
        given = example()
        given["new_moves"] = [
            {"name": "tightens_bolt", "does": "Turns a tool.", "layers": ["torso", "active_arm"], "goes_on": True, "posture": "bent_over", "holds": ["tool"], "stand_in": "no_such_clip"},
            {"name": "taps_sleeve", "does": "Taps a sleeve once.", "layers": ["active_arm"], "partner_within_m": 1.5, "touches": "forearm", "seconds": 0.8},
        ]
        given["lines"]["E3"]["actions"][0].update(move="taps_sleeve")
        faults, _, scene = make(given)
        self.assertEqual(faults, [])
        self.assertEqual([(m["loops"], m["fits"], m["stand_in"]) for m in scene["new_moves"]], [(True, ["humanoid"], "none"), (False, ["humanoid"], "none")])

    def test_a_line_without_a_first_face_gets_a_warning(self):
        for face, wanted in (([{"at": "start", "feel": {}}], False), ([], True), ([{"at": 2, "feel": {}}], True)):
            with self.subTest(face=face):
                given = example()
                given["lines"]["E3"]["face"] = face
                told = [place for place, what in make(given)[1] if "no face at the start" in what]
                self.assertEqual(any("E3" in place.split(", ") for place in told), wanted)

    def test_a_sound_of_an_older_report_gets_the_nearest_kind(self):
        for kind, wanted in (("growl", "groan"), ("scoff", "snort"), ("sigh", "sigh")):
            with self.subTest(kind):
                heard = copy.deepcopy(HEARD)
                heard[SCENE["lines"][0]["voice"]]["sounds"][0]["kind"] = kind
                faults, _, scene = make(example(), heard)
                self.assertEqual((faults, scene["lines"][0]["heard"][0]["kind"]), ([], wanted))

    def test_a_sound_note_keeps_two_words_of_a_quotation(self):
        words = next(line["text"] for line in FACTS["lines"] if line["node"] == SCENE["lines"][0]["node"])
        first, second = words.split()[:2]
        heard = copy.deepcopy(HEARD)
        heard[SCENE["lines"][0]["voice"]]["sounds"][0]["note"] = f"beat before '{words}', then quiet"
        faults, _, scene = make(example(), heard)
        self.assertEqual(faults, [])
        self.assertRegex(scene["lines"][0]["heard"][0]["note"], f"^beat before '{first} {second}….*, then quiet$")

    def test_wrong_drafts_are_refused(self):
        def change(node, **new):
            given = example()
            given["lines"].setdefault(node, {}).update(new)
            return given

        cases = {
            "unknown target": (change("E0", eyes=[{"at": 1, "to": "nobody_here"}]), "nobody_here"),
            "unknown key": (change("E0", mood="glad"), "mood"),
            "unknown line": (change("E99", weight="small"), "do not know"),
            "waits without a choice": (change("E0", waits={"tara": {"base": "stand_tense"}}), "no choice"),
            "unknown key of a movement": ({**example(), "new_moves": [{"name": "x", "does": "x", "layers": ["head"], "mood": 1}]}, "mood"),
            "unknown key of the scene": ({**example(), "motto": "x"}, "motto"),
        }
        for name, (given, told) in cases.items():
            with self.subTest(name):
                faults, _, _ = make(given)
                self.assertTrue(any(told in f"{place} {what}" for place, what in faults), faults)

    def test_a_recording_that_nobody_heard_adds_nothing(self):
        silent = {voice: {**entry, "heard": False} for voice, entry in HEARD.items()}
        given = example()
        _, _, scene = make(given, silent)
        self.assertEqual(scene["lines"][0]["heard"], [])


class PacketTest(unittest.TestCase):
    def test_words_are_numbered_and_pauses_have_a_time(self):
        self.assertEqual(packet.words({"words": [["Go", 0.1, 0.3], ["on", 0.3, 0.5], ["now", 1.5, 1.8]]}), "[0.1s] 0:Go 1:on [1.5s] 2:now")

    def test_story_takes_only_the_section_of_the_area(self):
        text = "# All\n\n### `aa_01` — One\nfirst\n\n### `aa_02` — Two\nsecond\n"
        self.assertEqual(packet.story(text, "aa_01"), "### `aa_01` — One\nfirst")
        self.assertEqual(packet.story(text, "aa_03"), "")

    def test_only_speakers_get_their_whole_sheet(self):
        sheet = "# Name\n\n## Core\nproud (`x/y/E1`)\n\n## What the body cannot do\nrun\n\n## What she never does\nbeg\n"
        with TemporaryDirectory() as folder:
            for name in ("characters/ada", "characters/bo", "pairs/ada-bo"):
                path = Path(folder, "sheets", f"{name}.md")
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_text(sheet, "utf8")
            both, one = (packet.sheets(Path(folder), "k1", "aa_01", ["ada", "bo"], speakers) for speakers in ({"ada", "bo"}, {"ada"}))
        whole = "# Name\n\n## Core\nproud\n\n## What the body cannot do\nrun\n\n## What she never does\nbeg\n"
        self.assertEqual([text for _, text in both], [whole] * 3)
        self.assertEqual([text for _, text in one], [whole, "## What the body cannot do\nrun\n\n## What she never does\nbeg"])

    def test_every_line_and_spot_is_in_the_scene(self):
        text = packet.scene("example", FACTS, HEARD)
        for name in [*(line["node"] + "," for line in FACTS["lines"]), *FACTS["spots"], *FACTS["cast"]]:
            self.assertIn(name, text)

    def test_the_chapters_of_craft_exist(self):
        text = packet.craft()
        self.assertIn("## 5. The craft", text)
        self.assertNotIn("## 3. The core of a character", text)

    def test_the_catalogue_names_only_movements_that_fit(self):
        text = packet.catalogue(CATALOGUE["moves"], {"droid_hover"})
        for move in CATALOGUE["moves"]:
            self.assertEqual(f"`{move['name']}`" in text, "droid_hover" in move["fits"], move["name"])


if __name__ == "__main__":
    unittest.main()
