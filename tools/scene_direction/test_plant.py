"""Tests for plant.py using scene.example.json, scene.example.facts.json, and catalogue.start.json.

    python test_plant.py
"""

from __future__ import annotations

import copy
import json
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

HERE = Path(__file__).resolve().parent
if str(HERE) not in sys.path:
    sys.path.insert(0, str(HERE))

from check_scene import check as check_scene
from plant import KINDS, applicable_kinds, parse_fault_entries, plant_mistake, strip_faults
from show_scene import Script

SCENE = json.loads((HERE / "scene.example.json").read_text("utf8"))
FACTS = json.loads((HERE / "scene.example.facts.json").read_text("utf8"))
CATALOGUE = json.loads((HERE / "catalogue.start.json").read_text("utf8"))


class TestPlantStrategies(unittest.TestCase):
    def test_all_five_strategies_applicable_to_example(self):
        avail = applicable_kinds(SCENE, FACTS, CATALOGUE)
        self.assertEqual(set(avail), set(KINDS))

    def test_each_strategy_produces_valid_critic_scene_and_preserves_original(self):
        original_snapshot = copy.deepcopy(SCENE)
        for kind in KINDS:
            with self.subTest(kind=kind):
                critic_scene, printed, planted = plant_mistake(SCENE, FACTS, CATALOGUE, seed=7, kind=kind)
                # Original input dict must never be mutated.
                self.assertEqual(SCENE, original_snapshot)
                self.assertNotEqual(critic_scene, SCENE)

                # Planted metadata schema
                for key in ("node", "kind", "summary", "match_tokens", "before_snippet", "after_snippet"):
                    self.assertIn(key, planted)
                self.assertEqual(planted["kind"], kind)
                self.assertNotEqual(planted["before_snippet"], planted["after_snippet"])
                self.assertTrue(planted["match_tokens"])

                # Printed text matches show_scene.Script(..., silent=False).whole()
                expected_printed = Script(critic_scene, FACTS, CATALOGUE, silent=False).whole()
                self.assertEqual(printed, expected_printed)

                # Every planted scene must remain schema-valid and free of hard check_scene faults.
                faults, warnings = check_scene(critic_scene, FACTS, CATALOGUE)
                self.assertEqual(faults, [], f"{kind} introduced hard faults: {faults}")

                if kind == "hide_note_face":
                    self.assertTrue(
                        any("camera never shows this face" in w for _, w in warnings),
                        f"Expected hidden-face warning, got: {warnings}",
                    )
                elif kind == "overacted_still":
                    still_line = next(l for l in critic_scene["lines"] if l["node"] == planted["node"])
                    orig_line = next(l for l in SCENE["lines"] if l["node"] == planted["node"])
                    self.assertEqual(len(still_line["actions"]), len(orig_line["actions"]) + 3)
                    self.assertTrue(
                        any("is still" in w for _, w in warnings),
                        f"Expected still-line overacting warning, got: {warnings}",
                    )

    def test_seed_reproducibility(self):
        c1, p1, m1 = plant_mistake(SCENE, FACTS, CATALOGUE, seed=42)
        c2, p2, m2 = plant_mistake(SCENE, FACTS, CATALOGUE, seed=42)
        self.assertEqual(c1, c2)
        self.assertEqual(p1, p2)
        self.assertEqual(m1, m2)

    def test_missed_sigh_both_grin_and_delete_modes(self):
        # Scene where a cue is anchored directly to the heard sigh on E3
        scene = copy.deepcopy(SCENE)
        scene["lines"][3]["eyes"].append(
            {"who": "tara", "at": {"heard": "h1"}, "to": {"kind": "dir", "value": "down"}}
        )
        modes_seen = set()
        for seed in range(20):
            critic_scene, _, planted = plant_mistake(scene, FACTS, CATALOGUE, seed=seed, kind="missed_sigh")
            faults, _ = check_scene(critic_scene, FACTS, CATALOGUE)
            self.assertEqual(faults, [])
            if "grin 0.9" in planted["summary"]:
                modes_seen.add("grin")
            elif "deleted" in planted["summary"]:
                modes_seen.add("delete")
        self.assertEqual(modes_seen, {"grin", "delete"})

    def test_wrong_timing_both_shift_and_simultaneous_modes(self):
        modes_seen = set()
        for seed in range(20):
            critic_scene, _, planted = plant_mistake(SCENE, FACTS, CATALOGUE, seed=seed, kind="wrong_timing")
            faults, warnings = check_scene(critic_scene, FACTS, CATALOGUE)
            self.assertEqual(faults, [])
            if "simultaneous" in planted["summary"]:
                modes_seen.add("simultaneous")
                self.assertTrue(any("move on the same word" in w for _, w in warnings))
            elif "shifted" in planted["summary"]:
                modes_seen.add("shift")
        self.assertEqual(modes_seen, {"shift", "simultaneous"})

    def test_staged_mode_filters_out_body_and_camera_strategies(self):
        scene, facts = copy.deepcopy((SCENE, FACTS))
        scene["meta"]["staging_mode"] = "staged"
        facts["meta"]["staging_mode"] = "staged"
        avail = applicable_kinds(scene, facts, CATALOGUE)
        self.assertNotIn("hide_note_face", avail)
        self.assertNotIn("overacted_still", avail)
        self.assertIn("wrong_emotion", avail)
        self.assertIn("missed_sigh", avail)
        with self.assertRaises(ValueError):
            plant_mistake(scene, facts, CATALOGUE, kind="hide_note_face")


class TestStripFaults(unittest.TestCase):
    def test_parse_multiple_markdown_formats(self):
        md = (
            "## Faults\n\n"
            "- **E0, word 2.** First fault.\n"
            "  Continuation line.\n"
            "* E2, start. Second fault.\n"
            "1. E3, word 5: Third fault.\n\n"
            "Best moment: E2 when she lays down the spanner.\n"
        )
        entries = parse_fault_entries(md)
        self.assertEqual(len(entries), 5)
        self.assertTrue(entries[0]["is_heading"])
        self.assertEqual(entries[1]["primary_node"], "E0")
        self.assertIn("Continuation line.", entries[1]["text"])
        self.assertEqual(entries[2]["primary_node"], "E2")
        self.assertEqual(entries[3]["primary_node"], "E3")
        self.assertTrue(entries[4]["is_best_moment"])

    def test_strip_catches_planted_and_preserves_unrelated_fault_on_same_node(self):
        # Plant hide_note_face on E2 (seed chosen to target E2 or force via a scene with acting note only on E2)
        scene = copy.deepcopy(SCENE)
        scene["lines"][0]["writer_notes"][0]["kind"] = "situation"
        _, _, planted = plant_mistake(scene, FACTS, CATALOGUE, seed=0, kind="hide_note_face")
        self.assertEqual(planted["node"], "E2")

        faults_md = (
            "E2, start. The camera hides Tara's face during note n2 by cutting away instead of showing her reaction. "
            "Cut to a close shot of Tara.\n"
            "E2, word 4. Tara rises from work slightly before putting the spanner down. Delay rises_from_work to word 5.\n"
            "E0, word 7. Stress feels understated in the voice. Lower polite strength.\n"
        )
        cleaned, res = strip_faults(planted, faults_md)
        self.assertTrue(res["caught"])
        self.assertEqual(res["node"], "E2")
        self.assertEqual(res["kind"], "hide_note_face")
        self.assertEqual(len(res["stripped_entries"]), 1)
        self.assertIn("hides Tara's face", res["stripped_entries"][0])
        self.assertEqual(res["remaining_count"], 2)
        self.assertNotIn("hides Tara's face", cleaned)
        self.assertIn("rises from work", cleaned)
        self.assertIn("E0, word 7", cleaned)

    def test_strip_wrong_emotion_preserves_unrelated_face_fault_on_same_node(self):
        # Only E3 has sad emotion; plant wrong_emotion -> happy or laughing on E3
        scene = copy.deepcopy(SCENE)
        scene["lines"][1]["face"] = []
        scene["lines"][2]["face"] = []
        _, _, planted = plant_mistake(scene, FACTS, CATALOGUE, seed=1, kind="wrong_emotion")
        self.assertEqual(planted["node"], "E3")
        planted_word = planted["match_tokens"][0]

        faults_md = (
            f"- E3, start. Tara looks {planted_word} (0.95) on a grieving line, contradicting the voice. Restore sad 0.4.\n"
            "- E3, word 1. Tara's touch on forearm happens too briskly for a quiet goodbye. Increase hold_s.\n"
            "- E3, word 2. Tara's eye avert to the spanner happens before she finishes 'Thank you'. Move eye cue.\n"
        )
        cleaned, res = strip_faults(planted, faults_md)
        self.assertTrue(res["caught"])
        self.assertEqual(len(res["stripped_entries"]), 1)
        self.assertEqual(res["remaining_count"], 2)
        self.assertNotIn(planted_word, cleaned)
        self.assertIn("touch on forearm", cleaned)
        self.assertIn("eye avert", cleaned)

    def test_strip_overacted_still_writes_none_when_only_planted_fault_present(self):
        _, _, planted = plant_mistake(SCENE, FACTS, CATALOGUE, seed=3, kind="overacted_still")
        self.assertEqual(planted["node"], "E3")
        faults_md = (
            "1. E3, word 1. Tara shrugs, points, and lifts_chin on a still line with weak generic reasons. "
            "Remove the three unnecessary gestures.\n"
        )
        cleaned, res = strip_faults(planted, faults_md)
        self.assertTrue(res["caught"])
        self.assertEqual(res["remaining_count"], 0)
        self.assertEqual(cleaned.strip(), "none")

    def test_strip_missed_sigh_and_wrong_timing_and_uncaught_none(self):
        # Missed sigh (grin)
        _, _, planted_sigh = plant_mistake(SCENE, FACTS, CATALOGUE, seed=0, kind="missed_sigh")
        node = planted_sigh["node"]
        faults_md = (
            f"On {node}, there is an absurd broad grin (0.9) right on the sigh at 3.5 s, which clashes with the sad voice.\n\n"
            f"On {node}, the camera detail shot on the spanner cuts a half-second early.\n"
        )
        cleaned, res = strip_faults(planted_sigh, faults_md)
        self.assertTrue(res["caught"])
        self.assertEqual(res["remaining_count"], 1)
        self.assertIn("detail shot", cleaned)

        # Critic writes 'none' -> missed the planted mistake
        cleaned_none, res_none = strip_faults(planted_sigh, "none\n")
        self.assertFalse(res_none["caught"])
        self.assertEqual(res_none["stripped_entries"], [])
        self.assertEqual(res_none["remaining_count"], 0)
        self.assertEqual(cleaned_none.strip(), "none")

        # Wrong timing (simultaneous or shifted)
        for seed in range(10):
            _, _, p_time = plant_mistake(SCENE, FACTS, CATALOGUE, seed=seed, kind="wrong_timing")
            if "simultaneous" in p_time["summary"]:
                tnode = p_time["node"]
                md = (
                    f"{tnode}, word 7. Tara and player both nod on the same word; a reaction needs a moment.\n"
                    f"{tnode}, start. Camera lens feels slightly tight.\n"
                )
                c_out, r_out = strip_faults(p_time, md)
                self.assertTrue(r_out["caught"])
                self.assertEqual(r_out["remaining_count"], 1)
                self.assertIn("Camera lens", c_out)
                break
        else:
            self.fail("Did not exercise simultaneous wrong_timing mode")

    def test_strip_does_not_strip_other_node_that_references_planted_node(self):
        _, _, planted = plant_mistake(SCENE, FACTS, CATALOGUE, seed=3, kind="overacted_still")
        self.assertEqual(planted["node"], "E3")
        # Fault is about E2, only casually mentions E3
        md = "E2, word 5. Unlike the still line E3, Tara gestures too lightly here.\n"
        cleaned, res = strip_faults(planted, md)
        self.assertFalse(res["caught"])
        self.assertEqual(res["remaining_count"], 1)
        self.assertIn("E2, word 5", cleaned)


class TestPlantCLI(unittest.TestCase):
    def test_cli_plant_and_strip_end_to_end(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            scene_path = root / "scene.json"
            facts_path = root / "facts.json"
            cat_path = root / "catalogue.json"
            out_dir = root / "critic_copy"

            orig_scene_text = (HERE / "scene.example.json").read_text("utf8")
            scene_path.write_text(orig_scene_text, "utf8")
            facts_path.write_text((HERE / "scene.example.facts.json").read_text("utf8"), "utf8")
            cat_path.write_text((HERE / "catalogue.start.json").read_text("utf8"), "utf8")

            subprocess.run(
                [
                    sys.executable,
                    str(HERE / "plant.py"),
                    "plant",
                    str(scene_path),
                    str(facts_path),
                    str(cat_path),
                    str(out_dir),
                    "--seed",
                    "11",
                    "--kind",
                    "overacted_still",
                ],
                capture_output=True,
                text=True,
                check=True,
            )

            # Real scene.json untouched; no silent.txt created
            self.assertEqual(scene_path.read_text("utf8"), orig_scene_text)
            self.assertFalse((out_dir / "silent.txt").exists())
            self.assertTrue((out_dir / "critic_scene.json").is_file())
            self.assertTrue((out_dir / "critic_printed.txt").is_file())
            self.assertTrue((out_dir / "planted.json").is_file())

            planted = json.loads((out_dir / "planted.json").read_text("utf8"))
            self.assertEqual(planted["kind"], "overacted_still")
            self.assertEqual(planted["node"], "E3")

            faults_in = root / "faults_acting.md"
            faults_out = root / "faults_acting_clean.md"
            result_json = root / "plant_result.json"
            faults_in.write_text(
                "E3, word 1. Tara shrugs, points, and lifts chin on a still line. Too many gestures. Cut them.\n"
                "E1, 0.45. Tara's eye avert back to the winch could hold slightly longer.\n",
                "utf8",
            )

            subprocess.run(
                [
                    sys.executable,
                    str(HERE / "plant.py"),
                    "strip",
                    str(out_dir / "planted.json"),
                    str(faults_in),
                    str(faults_out),
                    str(result_json),
                ],
                capture_output=True,
                text=True,
                check=True,
            )

            result = json.loads(result_json.read_text("utf8"))
            self.assertTrue(result["caught"])
            self.assertEqual(result["node"], "E3")
            self.assertEqual(result["kind"], "overacted_still")
            self.assertEqual(len(result["stripped_entries"]), 1)
            self.assertEqual(result["remaining_count"], 1)

            cleaned = faults_out.read_text("utf8")
            self.assertNotIn("shrugs", cleaned)
            self.assertIn("E1, 0.45", cleaned)


if __name__ == "__main__":
    unittest.main()
