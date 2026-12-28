"""Tests for listen.py with made-up recordings."""

import json
import unittest
from pathlib import Path
from tempfile import TemporaryDirectory

import listen

BATCH = [{"n": 1, "voice": "a_01", "speaker": "tara", "words": 4, "duration_s": 2.0, "notes": ["x"], "jobs": ["one", "two"]}]
FIRST, REPORT = {"n": 1, "hearing": "Quiet.", "feel": {"sad": 0.2}}, {"n": 1, "stress": [3], "sounds": [["sigh", 1.5, 0.3]]}


class ListenTest(unittest.TestCase):
    def setUp(self):
        self.temporary = TemporaryDirectory()
        self.addCleanup(self.temporary.cleanup)
        self.folder = Path(self.temporary.name)

    def write(self, first: dict | None = None, report: dict | None = None):
        for name, data in (("batch", BATCH), ("first", [{**FIRST, **(first or {})}]), ("report", [{**REPORT, **(report or {})}])):
            (self.folder / f"{name}.json").write_text(json.dumps(data), "utf8")

    def test_faults(self):
        cases = {
            "nothing": ({}, {}, None),
            "a word that does not exist": ({}, {"stress": [4]}, "word 4 does not exist"),
            "a sound after the end": ({}, {"sounds": [["sigh", 9.0, 0.3]]}, "lies outside"),
            "an unknown sound": ({}, {"sounds": [["yawn", 1.0, 0.3]]}, "yawn is not a sound"),
            "an unknown feeling": ({"feel": {"proud": 0.3}}, {}, "is not a feeling"),
            "no hearing": ({"hearing": ""}, {}, "has no hearing"),
            "a missing entry": ({"n": 2}, {}, "is missing in first.json"),
            "not heard": ({"heard": False, "hearing": ""}, {}, None),
        }
        for name, (first, report, expected) in cases.items():
            with self.subTest(name):
                self.write(first, report)
                found = listen.faults(self.folder)
                self.assertEqual(found, []) if expected is None else self.assertIn(expected, " ".join(found))

    def test_each_job_gets_its_report(self):
        self.write()
        self.assertEqual(listen.split(self.folder, self.folder, self.folder / "jobs"), 0)
        for job in ("one", "two"):
            entry = json.loads((self.folder / "jobs" / job / "heard.json").read_text("utf8"))[0]
            self.assertEqual((entry["voice"], entry["heard"], entry["sounds"][0]["id"], entry["feels"]), ("a_01", True, "h1", [{"at": 0, "feel": {"sad": 0.2}}]))


if __name__ == "__main__":
    unittest.main()
