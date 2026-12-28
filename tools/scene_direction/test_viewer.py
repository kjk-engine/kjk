"""Tests for viewer.py using scene.example.json and scene.example.facts.json.

    python test_viewer.py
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

from show_scene import Script
from viewer import cast_letters, normalize_description, normalize_node, normalize_person, score_one, summarize_jobs

SCENE = json.loads((HERE / "scene.example.json").read_text("utf8"))
FACTS = json.loads((HERE / "scene.example.facts.json").read_text("utf8"))
CATALOGUE = json.loads((HERE / "catalogue.start.json").read_text("utf8"))


class TestViewerMappingAndNormalization(unittest.TestCase):
    def test_cast_letters_matches_show_scene_example(self):
        script = Script(SCENE, FACTS, CATALOGUE, silent=True)
        letters = cast_letters(SCENE)
        self.assertEqual(letters, {"tara": "A", "player": "B"})
        for slug, letter in letters.items():
            self.assertEqual(script.names[slug], f"Person {letter}")

    def test_cast_letters_player_always_last(self):
        scene = copy.deepcopy(SCENE)
        # Put player first in dict insertion order and add a third character.
        scene["cast"] = {
            "player": SCENE["cast"]["player"],
            "atton": copy.deepcopy(SCENE["cast"]["tara"]),
            "kreia": copy.deepcopy(SCENE["cast"]["tara"]),
        }
        script = Script(scene, FACTS, CATALOGUE, silent=True)
        letters = cast_letters(scene)
        self.assertEqual(letters, {"atton": "A", "kreia": "B", "player": "C"})
        for slug, letter in letters.items():
            self.assertEqual(script.names[slug], f"Person {letter}")

    def test_normalize_person(self):
        self.assertEqual(normalize_person("A"), "A")
        self.assertEqual(normalize_person("a"), "A")
        self.assertEqual(normalize_person("Person A"), "A")
        self.assertEqual(normalize_person("person b."), "B")
        self.assertEqual(normalize_person(" (C) "), "C")
        self.assertIsNone(normalize_person(None))
        self.assertIsNone(normalize_person("nobody"))
        self.assertIsNone(normalize_person("Nobody"))
        self.assertIsNone(normalize_person("no one"))
        self.assertIsNone(normalize_person("none"))
        self.assertIsNone(normalize_person("neither"))
        # "I cannot see it" must NOT normalize to None (which means "nobody leads").
        self.assertIsNotNone(normalize_person("I cannot see it"))

    def test_normalize_node(self):
        self.assertEqual(normalize_node("E2"), "E2")
        self.assertEqual(normalize_node("e12"), "E12")
        self.assertEqual(normalize_node("Line E2, when she drops the tool"), "E2")
        self.assertIsNone(normalize_node(None))
        self.assertIsNone(normalize_node("none"))
        self.assertIsNone(normalize_node("no turn"))

    def test_normalize_description(self):
        self.assertEqual(normalize_description(3), 3)
        self.assertEqual(normalize_description("3"), 3)
        self.assertEqual(normalize_description("Description 2"), 2)
        self.assertEqual(normalize_description("#4"), 4)
        self.assertIsNone(normalize_description(None))
        self.assertIsNone(normalize_description("I cannot see it"))


class TestScoreOne(unittest.TestCase):
    def test_perfect_score_with_key_and_person_prefixes(self):
        viewer_data = {
            "leads_at_start": "Person A",
            "leads_at_end": "B",
            "turn": "E2",
            "description": 3,
        }
        key_data = {"answer": 3}
        res = score_one(viewer_data, SCENE, FACTS, key_data=key_data)
        self.assertTrue(res["leads_at_start_ok"])
        self.assertTrue(res["leads_at_end_ok"])
        self.assertTrue(res["turn_exact"])
        self.assertTrue(res["turn_near"])
        self.assertTrue(res["description_ok"])
        self.assertEqual(res["turn_distance"], 0)
        self.assertEqual(res["score"], 1.0)
        self.assertIn("dock_tara_01", res["summary"])
        self.assertEqual(res["expected"], {"leads_at_start": "A", "leads_at_end": "B", "turn": "E2", "description": 3})
        self.assertEqual(res["got"], {"leads_at_start": "A", "leads_at_end": "B", "turn": "E2", "description": 3})

    def test_turn_near_within_one_line(self):
        for near_node in ("E1", "E3"):
            viewer_data = {"leads_at_start": "A", "leads_at_end": "B", "turn": near_node}
            res = score_one(viewer_data, SCENE, FACTS)
            self.assertFalse(res["turn_exact"])
            self.assertTrue(res["turn_near"])
            self.assertEqual(res["turn_distance"], 1)
            self.assertIsNone(res["description_ok"])
            self.assertAlmostEqual(res["score"], round(2.5 / 3, 4))

        far = score_one({"leads_at_start": "A", "leads_at_end": "B", "turn": "E0"}, SCENE, FACTS)
        self.assertFalse(far["turn_exact"])
        self.assertFalse(far["turn_near"])
        self.assertEqual(far["turn_distance"], 2)
        self.assertAlmostEqual(far["score"], round(2.0 / 3, 4))

    def test_nobody_leads_and_null_turn(self):
        scene = copy.deepcopy(SCENE)
        scene["beats"][0]["leads"] = None
        scene["beats"][-1]["leads"] = None
        scene["turn"] = None

        good = score_one({"leads_at_start": "nobody", "leads_at_end": None, "turn": None}, scene, FACTS)
        self.assertTrue(good["leads_at_start_ok"])
        self.assertTrue(good["leads_at_end_ok"])
        self.assertTrue(good["turn_exact"])
        self.assertTrue(good["turn_near"])
        self.assertEqual(good["score"], 1.0)

        unclear = score_one({"leads_at_start": "I cannot see it", "leads_at_end": "A", "turn": "E1"}, scene, FACTS)
        self.assertFalse(unclear["leads_at_start_ok"])
        self.assertFalse(unclear["leads_at_end_ok"])
        self.assertFalse(unclear["turn_exact"])
        self.assertFalse(unclear["turn_near"])
        self.assertEqual(unclear["score"], 0.0)

    def test_wrong_description_with_key(self):
        viewer_data = {"leads_at_start": "A", "leads_at_end": "B", "turn": "E2", "description": 1}
        res = score_one(viewer_data, SCENE, FACTS, key_data={"answer": 4})
        self.assertFalse(res["description_ok"])
        self.assertEqual(res["score"], 0.75)


class TestViewerCLIAndSummary(unittest.TestCase):
    def test_cli_check_and_summary(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            # Job 1: perfect with key
            j1 = root / "job_001" / "dock_tara_01"
            j1.mkdir(parents=True)
            (j1 / "scene.json").write_text(json.dumps(SCENE), "utf8")
            (j1 / "facts.json").write_text(json.dumps(FACTS), "utf8")
            (j1 / "viewer.json").write_text(
                json.dumps({"leads_at_start": "Person A", "leads_at_end": "Person B", "turn": "E2", "description": 2}),
                "utf8",
            )
            (j1 / "viewer_key.json").write_text(json.dumps({"answer": 2}), "utf8")

            # Job 2: near turn, wrong end, wrong description
            j2 = root / "job_002" / "dock_tara_01"
            j2.mkdir(parents=True)
            (j2 / "scene.json").write_text(json.dumps(SCENE), "utf8")
            (j2 / "facts.json").write_text(json.dumps(FACTS), "utf8")
            (j2 / "viewer.json").write_text(
                json.dumps({"leads_at_start": "A", "leads_at_end": "A", "turn": "E3", "description": 1}),
                "utf8",
            )
            (j2 / "viewer_key.json").write_text(json.dumps({"answer": 3}), "utf8")

            # Job 3: no viewer.json yet (should be ignored)
            j3 = root / "job_003" / "dock_tara_01"
            j3.mkdir(parents=True)
            (j3 / "scene.json").write_text(json.dumps(SCENE), "utf8")

            # Run CLI check --json
            proc_check = subprocess.run(
                [
                    sys.executable,
                    str(HERE / "viewer.py"),
                    "check",
                    str(j1 / "viewer.json"),
                    str(j1 / "scene.json"),
                    str(j1 / "facts.json"),
                    "--key",
                    str(j1 / "viewer_key.json"),
                    "--json",
                ],
                capture_output=True,
                text=True,
                check=True,
            )
            checked = json.loads(proc_check.stdout)
            self.assertEqual(checked["score"], 1.0)
            self.assertTrue(checked["description_ok"])

            # Run CLI check human-readable
            proc_text = subprocess.run(
                [
                    sys.executable,
                    str(HERE / "viewer.py"),
                    "check",
                    str(j1 / "viewer.json"),
                    str(j1 / "scene.json"),
                    str(j1 / "facts.json"),
                ],
                capture_output=True,
                text=True,
                check=True,
            )
            self.assertIn("Score: 1.00", proc_text.stdout)

            # Run CLI summary --json
            proc_sum = subprocess.run(
                [sys.executable, str(HERE / "viewer.py"), "summary", str(root), "--json"],
                capture_output=True,
                text=True,
                check=True,
            )
            summary = json.loads(proc_sum.stdout)
            self.assertEqual(summary["total_scenes"], 2)
            self.assertEqual(summary["skipped_count"], 0)
            self.assertEqual(summary["rates"]["leads_at_start"]["rate"], 1.0)
            self.assertEqual(summary["rates"]["leads_at_end"]["rate"], 0.5)
            self.assertEqual(summary["rates"]["turn_exact"]["rate"], 0.5)
            self.assertEqual(summary["rates"]["turn_near"]["rate"], 1.0)
            self.assertEqual(summary["rates"]["description"]["rate"], 0.5)

            # Also verify empty jobs_dir works cleanly
            empty_dir = root / "empty"
            empty_dir.mkdir()
            empty_summary = summarize_jobs(empty_dir)
            self.assertEqual(empty_summary["total_scenes"], 0)
            self.assertIsNone(empty_summary["mean_score"])


if __name__ == "__main__":
    unittest.main()
