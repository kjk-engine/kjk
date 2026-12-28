"""Tests for pack.py with a small state of invented jobs."""

import json
import unittest
from pathlib import Path
from tempfile import TemporaryDirectory

import pack
import state

JOBS = [  # name, area, heard, important, state, scenes as (conversation, lines)
    ("a1", "one", "pending", 0, "waiting", [("x", 20), ("y", 5)]),
    ("a2", "one", "pending", 0, "waiting", [("z", 30)]),
    ("a3", "one", "pending", 0, "waiting", [("x", 10), ("z", 10)]),
    ("b1", "two", "pending", 0, "waiting", [("x", 3)]),
    ("c1", "one", "done", 0, "ready", [("q", 4)]),
    ("c2", "one", "done", 0, "ready", [("q", 5)]),
    ("d1", "one", "done", 1, "ready", [("q", 5)]),
    ("e1", "one", "done", 0, "done", [("q", 5)]),
]


class PackTest(unittest.TestCase):
    def setUp(self):
        folder = TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.root = Path(folder.name)
        self.base = state.opened(self.root / "state.db")
        self.addCleanup(self.base.close)
        for order, (name, area, heard, important, now, scenes) in enumerate(JOBS):
            entries = []
            for number, (dlg, lines) in enumerate(scenes):
                facts = self.root / f"{name}_{number}.json"
                facts.write_text(json.dumps({"cast": {"player": {}, dlg: {}}}), "utf8")
                entries.append({"dlg": dlg, "scene": f"{name}_{number}", "facts_path": facts.name, "voiced_lines": lines})
            self.base.execute(
                "insert into jobs (job_id, game, module, scenes_json, state, team, important, order_index, heard_state) values (?, 'k1', ?, ?, ?, 'middle', ?, ?, ?)",
                (name, area, json.dumps(entries), now, important, order, heard),
            )
            if heard == "done":
                (self.root / "jobs" / name).mkdir(parents=True)
                (self.root / "jobs" / name / "heard.json").write_text(json.dumps([{"voice": name}]), "utf8")

    def test_scenes_stay_with_their_conversation_and_area(self):
        gone, new = pack.plan(self.base, 45, 10)
        self.assertEqual({job["job_id"] for job in gone}, {"a1", "a2", "a3", "c1", "c2"})
        self.assertEqual([[s["scene"] for s in job["scenes"]] for job in new], [["a1_0", "a1_1", "a3_0"], ["a2_0", "a3_1"], ["c1_0", "c2_0"]])

    def test_no_pack_is_too_big(self):
        for lines, most in ((30, 10), (45, 2)):
            with self.subTest(lines=lines, most=most):
                for job in pack.plan(self.base, lines, most)[1]:
                    self.assertLessEqual(len(job["scenes"]), most)
                    self.assertLessEqual(sum(s["voiced_lines"] for s in job["scenes"]), lines)

    def test_the_new_jobs_replace_the_old_ones(self):
        count = "select count(*) from jobs, json_each(scenes_json)"
        before = self.base.execute(count).fetchone()[0]
        pack.apply(self.base, self.root, *pack.plan(self.base, 45, 10))
        self.assertEqual(self.base.execute(count).fetchone()[0], before)
        self.assertEqual({row[0] for row in self.base.execute("select job_id from jobs where job_id not like '%p2pack%'")}, {"b1", "d1", "e1"})
        heard = self.base.execute("select job_id, state, characters_json from jobs where job_id like '%p2pack%' and heard_state = 'done'").fetchone()
        self.assertEqual((heard["state"], json.loads(heard["characters_json"])), ("ready", ["q"]))
        report = json.loads((self.root / "jobs" / heard["job_id"] / "heard.json").read_text("utf8"))
        self.assertEqual([entry["voice"] for entry in report], ["c1", "c2"])
        self.assertEqual(pack.plan(self.base, 45, 10), ([], []))


if __name__ == "__main__":
    unittest.main()
