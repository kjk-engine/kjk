"""Tests for brief.py using scene.example.facts.json and scene.example.json.

    python test_brief.py
"""

from __future__ import annotations

import copy
import json
import os
import shutil
import subprocess
import sys
import tempfile
import unittest
from collections import Counter
from pathlib import Path

import brief
import state

HERE = Path(__file__).parent
EXAMPLE_FACTS = json.loads((HERE / "scene.example.facts.json").read_text("utf8"))
EXAMPLE_SCENE = json.loads((HERE / "scene.example.json").read_text("utf8"))


def run_cli(*args: str) -> subprocess.CompletedProcess:
    return subprocess.run(
        [sys.executable, str(HERE / "brief.py"), *args],
        capture_output=True,
        text=True,
    )


def make_quiet_facts(scene_id: str = "quiet_01", speaker: str = "tara", extra_cast: dict | None = None) -> dict:
    """Create a facts dict without work_surface, combat, comedy, or >3 speakers so Task C is eligible."""
    facts = copy.deepcopy(EXAMPLE_FACTS)
    facts["meta"]["scene"] = scene_id
    facts["spots"] = {
        "alcove": {"affordances": ["stand"]},
        "window": {"affordances": ["stand", "lean_rail"]},
    }
    facts["distances_m"] = {"alcove|window": 2.0}
    if extra_cast is not None:
        facts["cast"] = extra_cast
    for ln in facts["lines"]:
        ln["speaker"] = speaker
        ln["notes"] = [{"id": "n1", "kind": "acting", "text": "quiet, restrained"}]
    return facts


class BriefTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.root = Path(self.tmp.name)
        self.db = self.root / "state.db"
        self.py = sys.executable

    def tearDown(self):
        self.tmp.cleanup()

    def write_job_facts(self, job_id: str, facts: dict, scene_id: str | None = None) -> Path:
        sid = scene_id or facts["meta"]["scene"]
        p = self.root / "jobs" / job_id / sid / "facts.json"
        p.parent.mkdir(parents=True, exist_ok=True)
        p.write_text(json.dumps(facts, indent=1), "utf8")
        return p

    def test_parses_briefs_md_dynamically(self):
        # Copy tools_dir BRIEFS.md to a temp folder and tweak a marker phrase to prove nothing is hardcoded.
        custom_tools = self.root / "tools_copy"
        custom_tools.mkdir()
        raw = (HERE / "BRIEFS.md").read_text("utf8")
        marker = "DYNAMIC_MARKER_FROM_BRIEFS_MD"
        patched = raw.replace("Your goal is a scene", f"Your goal is a {marker} scene")
        (custom_tools / "BRIEFS.md").write_text(patched, "utf8")
        (custom_tools / "catalogue.start.json").write_text((HERE / "catalogue.start.json").read_text("utf8"), "utf8")

        self.write_job_facts("j_dyn", EXAMPLE_FACTS)
        res = run_cli(
            "job",
            "j_dyn",
            "--scenes-root",
            str(self.root),
            "--tools-dir",
            str(custom_tools),
            "--python",
            self.py,
        )
        self.assertEqual(res.returncode, 0, res.stderr)
        leader = (self.root / "jobs" / "j_dyn" / "briefs" / "leader.md").read_text("utf8")
        self.assertIn(marker, leader)
        # Silent viewer MUST NOT get the common part marker!
        sv = (self.root / "jobs" / "j_dyn" / "briefs" / "silent_viewer.md").read_text("utf8")
        self.assertNotIn(marker, sv)

    def test_full_team_briefs_and_listener_audio_only(self):
        # Put only a subset of sheets (missing pairs & story should not fail).
        tara_sheet = self.root / "sheets" / "characters" / "tara.md"
        tara_sheet.parent.mkdir(parents=True, exist_ok=True)
        tara_sheet.write_text(
            "# Tara\n\n## Rules\nTARA-R1: Keeps her hands busy when avoiding grief.\n\n"
            "## A description without a name\n"
            "This dock worker stays bent over tools so nobody sees her face. She sets objects down straight before giving an order.\n",
            "utf8",
        )
        place_sheet = self.root / "sheets" / "places" / "dock_01.md"
        place_sheet.parent.mkdir(parents=True, exist_ok=True)
        place_sheet.write_text("# Dock 01\nSalt air and clanking cranes.\n", "utf8")

        self.write_job_facts("j_full", EXAMPLE_FACTS)
        manifest = self.root / "manifest.json"
        manifest.write_text(
            json.dumps([{"job_id": "j_full", "game": "example", "module": "dock_01", "scenes": ["dock_tara_01"], "team": "full", "order_index": 1, "characters": ["tara"]}]),
            "utf8",
        )
        state.init_jobs(state.opened(self.db), manifest)

        res = run_cli(
            "job",
            "j_full",
            "--scenes-root",
            str(self.root),
            "--tools-dir",
            str(HERE),
            "--python",
            self.py,
            "--state-db",
            str(self.db),
        )
        self.assertEqual(res.returncode, 0, res.stderr)

        bdir = self.root / "jobs" / "j_full" / "briefs"
        self.assertTrue((bdir / "leader.md").is_file())
        self.assertTrue((bdir / "listener.md").is_file())
        self.assertTrue((bdir / "body.md").is_file())
        self.assertTrue((bdir / "face.md").is_file())
        self.assertTrue((bdir / "camera.md").is_file())
        self.assertTrue((bdir / "critic_voice.md").is_file())
        self.assertTrue((bdir / "critic_acting.md").is_file())
        self.assertTrue((bdir / "silent_viewer.md").is_file())
        self.assertFalse((bdir / "specialist.md").is_file())
        self.assertFalse((bdir / "critic_both.md").is_file())

        # Exactly 3 directors, and Task C excluded because EXAMPLE_FACTS has work_surface!
        dir_files = sorted(p.name for p in bdir.glob("director_*.md"))
        self.assertEqual(len(dir_files), 3)
        self.assertNotIn("director_C.md", dir_files)

        leader = (bdir / "leader.md").read_text("utf8")
        self.assertIn("**Team mode:** `full`", leader)
        self.assertIn(str(HERE / "CRAFT.md"), leader)
        self.assertIn(str(HERE / "FORMAT.md"), leader)
        self.assertIn(str(HERE / "BRIEFS.md"), leader)
        self.assertIn(str(tara_sheet), leader)
        self.assertIn(str(place_sheet), leader)
        self.assertNotIn("sheets/story", leader)
        self.assertIn(f"{self.py} {HERE / 'places.py'}", leader)
        self.assertIn(f"{self.py} {HERE / 'join.py'}", leader)
        self.assertIn(f"{self.py} {HERE / 'check_scene.py'}", leader)
        self.assertIn(f"{self.py} {HERE / 'show_scene.py'}", leader)
        self.assertIn(str(self.root / "jobs" / "j_full" / "heard.json"), leader)
        self.assertIn(str(self.root / "jobs" / "j_full" / "before.md"), leader)

        listener = (bdir / "listener.md").read_text("utf8")
        self.assertIn("audio layer ONLY", listener)
        self.assertIn("listen.mp4", listener)
        self.assertIn("words.json", listener)
        self.assertIn("facts.json", listener)

    def test_middle_small_and_important_teams(self):
        # Middle team -> 2 directors, specialist.md, critic_both.md, silent_viewer.md.
        qfacts = make_quiet_facts("q_mid")
        self.write_job_facts("j_mid", qfacts)
        manifest = self.root / "manifest.json"
        manifest.write_text(
            json.dumps(
                [
                    {"job_id": "j_mid", "game": "example", "module": "dock_01", "scenes": ["q_mid"], "team": "middle", "order_index": 1},
                    {"job_id": "j_small", "game": "example", "module": "dock_01", "scenes": ["q_small"], "team": "small", "order_index": 2},
                    {"job_id": "j_imp", "game": "example", "module": "dock_01", "scenes": ["q_imp"], "team": "full", "important": True, "order_index": 3},
                ]
            ),
            "utf8",
        )
        self.write_job_facts("j_small", make_quiet_facts("q_small"))
        imp_facts = make_quiet_facts(
            "q_imp",
            extra_cast={
                "player": {"binding": {"kind": "player"}, "presence": "always", "body_type": "humanoid", "limits": []},
                "kreia": {"binding": {"kind": "owner"}, "presence": "always", "body_type": "humanoid", "limits": ["blind"]},
                "atton": {"binding": {"kind": "companion"}, "presence": "always", "body_type": "humanoid", "limits": []},
            },
        )
        self.write_job_facts("j_imp", imp_facts)
        conn = state.opened(self.db)
        state.init_jobs(conn, manifest)
        conn.close()

        # Middle
        res_mid = run_cli("job", "j_mid", "--scenes-root", str(self.root), "--tools-dir", str(HERE), "--python", self.py, "--state-db", str(self.db))
        self.assertEqual(res_mid.returncode, 0, res_mid.stderr)
        b_mid = self.root / "jobs" / "j_mid" / "briefs"
        self.assertEqual(len(list(b_mid.glob("director_*.md"))), 2)
        self.assertTrue((b_mid / "specialist.md").is_file())
        self.assertTrue((b_mid / "critic_both.md").is_file())
        self.assertTrue((b_mid / "silent_viewer.md").is_file())
        self.assertFalse((b_mid / "body.md").is_file())
        self.assertIn("**Team mode:** `middle`", (b_mid / "leader.md").read_text("utf8"))

        # Small
        res_sm = run_cli("job", "j_small", "--scenes-root", str(self.root), "--tools-dir", str(HERE), "--python", self.py, "--state-db", str(self.db))
        self.assertEqual(res_sm.returncode, 0, res_sm.stderr)
        b_sm = self.root / "jobs" / "j_small" / "briefs"
        self.assertTrue((b_sm / "small_director.md").is_file())
        self.assertTrue((b_sm / "small_critic.md").is_file())
        self.assertTrue((b_sm / "listener.md").is_file())
        self.assertFalse((b_sm / "silent_viewer.md").is_file())
        self.assertEqual(list(b_sm.glob("director_*.md")), [])
        self.assertIn("**Team mode:** `small`", (b_sm / "leader.md").read_text("utf8"))

        # Important -> all 5 directors A..E + table_<char>.md for each non-player cast member!
        res_imp = run_cli("job", "j_imp", "--scenes-root", str(self.root), "--tools-dir", str(HERE), "--python", self.py, "--state-db", str(self.db))
        self.assertEqual(res_imp.returncode, 0, res_imp.stderr)
        b_imp = self.root / "jobs" / "j_imp" / "briefs"
        self.assertEqual(sorted(p.name for p in b_imp.glob("director_*.md")), [f"director_{t}.md" for t in "ABCDE"])
        self.assertTrue((b_imp / "table_kreia.md").is_file())
        self.assertTrue((b_imp / "table_atton.md").is_file())
        self.assertFalse((b_imp / "table_player.md").is_file())
        self.assertIn("**Team mode:** `important`", (b_imp / "leader.md").read_text("utf8"))

    def test_balanced_director_rotation_and_task_c_exclusions(self):
        # Across 10 clean full jobs, all 10 combinations of 3 from A..E appear once each!
        qfacts = make_quiet_facts()
        seen_combos = []
        counts: Counter[str] = Counter()
        for i in range(10):
            tasks = brief.assign_director_tasks(f"clean_{i}", "full", False, [qfacts], state_db=self.db)
            self.assertEqual(len(tasks), 3)
            seen_combos.append(tuple(tasks))
            counts.update(tasks)
        self.assertEqual(len(set(seen_combos)), 10)
        for t in "ABCDE":
            self.assertEqual(counts[t], 6)

        # Task C excluded for: (1) fight note, (2) comedy note, (3) >3 speakers, (4) work_surface.
        fight_facts = make_quiet_facts("fight_1")
        fight_facts["lines"][0]["notes"] = [{"id": "n1", "kind": "staging", "text": "draws blaster and prepares to fight"}]
        comedy_facts = make_quiet_facts("comedy_1")
        comedy_facts["lines"][0]["notes"] = [{"id": "n1", "kind": "acting", "text": "joking, comic deadpan"}]
        crowd_facts = make_quiet_facts("crowd_1")
        for i, sp in enumerate(("alice", "bob", "carol", "dave")):
            crowd_facts["lines"][i]["speaker"] = sp

        for idx, (label, f) in enumerate(
            [("work", EXAMPLE_FACTS), ("fight", fight_facts), ("comedy", comedy_facts), ("crowd", crowd_facts)]
        ):
            for k in range(4):
                tasks = brief.assign_director_tasks(f"excl_{label}_{k}", "full", False, [f], state_db=self.db)
                self.assertEqual(len(tasks), 3)
                self.assertNotIn("C", tasks, f"Task C should be excluded for {label}")

    def test_silent_viewer_isolation_and_person_a_order(self):
        # Put 'player' FIRST in facts['cast'] to verify exact show_scene.py ordering:
        # sorted(cast, key=lambda who: cast[who]['binding']['kind'] == 'player') -> 'zara' (NOT 'player'!)
        cast_order = {
            "player": {"binding": {"kind": "player"}, "presence": "always", "body_type": "humanoid", "limits": []},
            "zara": {"binding": {"kind": "owner"}, "presence": "always", "body_type": "humanoid", "limits": []},
            "atton": {"binding": {"kind": "companion"}, "presence": "always", "body_type": "humanoid", "limits": []},
        }
        facts = make_quiet_facts("order_test", speaker="zara", extra_cast=cast_order)
        self.write_job_facts("j_sv", facts, "order_test")

        # Write sheets for zara + 3 non-scene characters as distractors.
        sheets_dir = self.root / "sheets" / "characters"
        sheets_dir.mkdir(parents=True, exist_ok=True)
        zara_desc = "Moves with crisp precision and never crosses their arms. Watches the other person's hands before answering."
        (sheets_dir / "zara.md").write_text(f"# Zara\n\n## A description without a name\n{zara_desc}\n", "utf8")
        for slug, text in (
            ("canderous", "Stands wide-legged and leans forward when challenged. Answers tension with a slow nod and a quiet grin."),
            ("visas", "Keeps their chin tilted slightly down and moves without sound. Never steps back when someone crowds close."),
            ("bao_dur", "Speaks gently while keeping one shoulder angled away. Looks down at their tools before delivering bad news."),
        ):
            (sheets_dir / f"{slug}.md").write_text(f"# {slug}\n\n- **A description without a name:** {text}\n", "utf8")

        res = run_cli("job", "j_sv", "--scenes-root", str(self.root), "--tools-dir", str(HERE), "--python", self.py)
        self.assertEqual(res.returncode, 0, res.stderr)

        sv_text = (self.root / "jobs" / "j_sv" / "briefs" / "silent_viewer.md").read_text("utf8")
        # Strict isolation checks!
        self.assertNotIn("CRAFT.md", sv_text)
        self.assertNotIn("FORMAT.md", sv_text)
        self.assertNotIn("facts.json", sv_text)
        self.assertNotIn("sheets/", sv_text)
        self.assertNotIn("Your goal is a scene", sv_text)
        self.assertNotIn("zara", sv_text.lower())
        self.assertIn("silent.txt", sv_text)
        self.assertIn("viewer.json", sv_text)
        for num in ("1.", "2.", "3.", "4."):
            self.assertIn(num, sv_text)

        vkey_path = self.root / "jobs" / "j_sv" / "order_test" / "viewer_key.json"
        self.assertTrue(vkey_path.is_file())
        vkey = json.loads(vkey_path.read_text("utf8"))
        self.assertEqual(vkey["person_a"], "zara")
        self.assertIn(vkey["answer"], (1, 2, 3, 4))
        self.assertEqual(len(vkey["choices"]), 4)
        self.assertEqual(vkey["choices"][str(vkey["answer"])], zara_desc)

    def test_before_md_last_three_finished_scenes(self):
        # Write 4 finished scenes with tara (different mtimes) + 1 without tara.
        dir_root = self.root / "direction" / "example" / "dock_01" / "dlg"
        dir_root.mkdir(parents=True, exist_ok=True)
        for i in range(1, 5):
            sc = copy.deepcopy(EXAMPLE_SCENE)
            sc["meta"]["scene"] = f"tara_prev_{i}"
            sc["idea"] = f"Idea number {i} for Tara."
            sc["image"] = f"Image number {i}."
            sc["turn"] = "E2"
            p = dir_root / f"tara_prev_{i}.json"
            p.write_text(json.dumps(sc), "utf8")
            os.utime(p, (1000 + i * 10, 1000 + i * 10))

        other = copy.deepcopy(EXAMPLE_SCENE)
        other["meta"]["scene"] = "other_only"
        other["cast"] = {"bob": other["cast"]["tara"], "player": other["cast"]["player"]}
        other["idea"] = "Unrelated Bob scene."
        (dir_root / "other_only.json").write_text(json.dumps(other), "utf8")

        self.write_job_facts("j_cur", EXAMPLE_FACTS)
        res = run_cli("job", "j_cur", "--scenes-root", str(self.root), "--tools-dir", str(HERE), "--python", self.py)
        self.assertEqual(res.returncode, 0, res.stderr)

        before = (self.root / "jobs" / "j_cur" / "before.md").read_text("utf8")
        self.assertIn("## tara", before)
        self.assertNotIn("tara_prev_1", before)
        self.assertIn("tara_prev_2", before)
        self.assertIn("tara_prev_3", before)
        self.assertIn("tara_prev_4", before)
        self.assertIn("Idea number 4 for Tara.", before)
        self.assertIn("Image number 4.", before)
        self.assertIn("**Turn:** E2", before)
        self.assertIn("**Motifs:**", before)
        self.assertNotIn("Unrelated Bob scene.", before)

    def test_helper_subcommands(self):
        # 1. sheet (all 5 kinds)
        notes_file = self.root / "notes" / "kreia.jsonl"
        notes_file.parent.mkdir(parents=True, exist_ok=True)
        notes_file.write_text('{"line": "E0"}\n', "utf8")
        place_file = self.root / "facts" / "tsl" / "003ebo" / "place.json"
        place_file.parent.mkdir(parents=True, exist_ok=True)
        place_file.write_text("{}\n", "utf8")

        for kind, target in (
            ("story", "tsl"),
            ("place", "tsl/003ebo"),
            ("character", "kreia"),
            ("sheet_critic", "kreia"),
            ("pair", "kreia_atton"),
        ):
            out = self.root / "out" / f"sheet_{kind}.md"
            r = run_cli(
                "sheet",
                "--kind",
                kind,
                "--target",
                target,
                "--scenes-root",
                str(self.root),
                "--tools-dir",
                str(HERE),
                "--out",
                str(out),
                "--extra",
                "compare:atton,visas",
            )
            self.assertEqual(r.returncode, 0, r.stderr)
            txt = out.read_text("utf8")
            self.assertIn("compare:atton,visas", txt)
            self.assertIn(str(HERE / "CRAFT.md"), txt)

        # 2. listening-leader
        ll_out = self.root / "out" / "ll.md"
        r_ll = run_cli(
            "listening-leader",
            "--jobs",
            "j1,j2,j3",
            "--name",
            "hearing_alpha",
            "--scenes-root",
            str(self.root),
            "--tools-dir",
            str(HERE),
            "--python",
            self.py,
            "--out",
            str(ll_out),
        )
        self.assertEqual(r_ll.returncode, 0, r_ll.stderr)
        ll_txt = ll_out.read_text("utf8")
        self.assertIn("take hearing_alpha 4", ll_txt)
        self.assertIn("give hearing_alpha", ll_txt)
        for j in ("j1", "j2", "j3"):
            self.assertIn(str(self.root / "jobs" / j / "briefs" / "listener.md"), ll_txt)

        # 3. librarian
        lib_out = self.root / "out" / "librarian.md"
        prop = self.root / "proposals.json"
        prop.write_text("[]\n", "utf8")
        r_lib = run_cli(
            "librarian",
            "--proposals",
            str(prop),
            "--catalogue",
            str(HERE / "catalogue.start.json"),
            "--out",
            str(lib_out),
            "--tools-dir",
            str(HERE),
        )
        self.assertEqual(r_lib.returncode, 0, r_lib.stderr)
        lib_txt = lib_out.read_text("utf8")
        self.assertIn(str(prop), lib_txt)
        self.assertIn("catalogue.start.json", lib_txt)

        # 4. audience
        aud_out = self.root / "out" / "audience.md"
        pairs = self.root / "pairs.md"
        pairs.write_text("# Pairs\n", "utf8")
        r_aud = run_cli(
            "audience",
            "--pairs",
            str(pairs),
            "--out",
            str(aud_out),
            "--tools-dir",
            str(HERE),
        )
        self.assertEqual(r_aud.returncode, 0, r_aud.stderr)
        self.assertIn(str(pairs), aud_out.read_text("utf8"))

    def test_pass1_modes_and_qa_upgrade_briefs(self):
        qfacts = make_quiet_facts("q_scene")
        for jid in ("p1_imp", "p1_full", "p1_mid"):
            self.write_job_facts(jid, qfacts, "q_scene")
        manifest = self.root / "manifest_p1.json"
        manifest.write_text(
            json.dumps(
                [
                    {"job_id": "p1_imp", "game": "example", "module": "dock_01", "scenes": ["q_scene"], "team": "full", "important": True, "order_index": 1},
                    {"job_id": "p1_full", "game": "example", "module": "dock_01", "scenes": ["q_scene"], "team": "full", "order_index": 2},
                    {"job_id": "p1_mid", "game": "example", "module": "dock_01", "scenes": ["q_scene"], "team": "middle", "order_index": 3},
                ]
            ),
            "utf8",
        )
        conn = state.opened(self.db)
        state.init_jobs(conn, manifest)
        conn.close()

        # 1. pass1 important -> 3 directors, body+face+camera, NO table readings, NO critics/silent_viewer.
        r_imp = run_cli("job", "p1_imp", "--mode", "pass1", "--scenes-root", str(self.root), "--tools-dir", str(HERE), "--python", self.py, "--state-db", str(self.db))
        self.assertEqual(r_imp.returncode, 0, r_imp.stderr)
        b_imp = self.root / "jobs" / "p1_imp" / "briefs"
        self.assertEqual(len(list(b_imp.glob("director_*.md"))), 3)
        self.assertTrue((b_imp / "body.md").is_file())
        self.assertTrue((b_imp / "face.md").is_file())
        self.assertTrue((b_imp / "camera.md").is_file())
        self.assertEqual(list(b_imp.glob("table_*.md")), [])
        self.assertFalse((b_imp / "critic_voice.md").is_file())
        self.assertFalse((b_imp / "silent_viewer.md").is_file())
        self.assertIn("pass1:important", (b_imp / "leader.md").read_text("utf8"))

        # 2. pass1 full -> 2 directors, 1 combined specialist, NO critics/silent_viewer.
        r_full = run_cli("job", "p1_full", "--mode", "pass1", "--scenes-root", str(self.root), "--tools-dir", str(HERE), "--python", self.py, "--state-db", str(self.db))
        self.assertEqual(r_full.returncode, 0, r_full.stderr)
        b_full = self.root / "jobs" / "p1_full" / "briefs"
        self.assertEqual(len(list(b_full.glob("director_*.md"))), 2)
        self.assertTrue((b_full / "specialist.md").is_file())
        self.assertFalse((b_full / "body.md").is_file())
        self.assertFalse((b_full / "critic_voice.md").is_file())
        self.assertIn("pass1:full", (b_full / "leader.md").read_text("utf8"))

        # 3. pass1 middle -> 1-Agent Direct Writer in leader.md only (+ listener.md), NO subagents.
        r_mid = run_cli("job", "p1_mid", "--mode", "pass1", "--scenes-root", str(self.root), "--tools-dir", str(HERE), "--python", self.py, "--state-db", str(self.db))
        self.assertEqual(r_mid.returncode, 0, r_mid.stderr)
        b_mid = self.root / "jobs" / "p1_mid" / "briefs"
        self.assertEqual(sorted(p.name for p in b_mid.glob("*.md")), ["leader.md", "listener.md"])
        mid_txt = (b_mid / "leader.md").read_text("utf8")
        self.assertIn("pass1:middle", mid_txt)
        self.assertIn("DO NOT launch subagents", mid_txt)
        self.assertIn("show_scene.py", mid_txt)

        # 4. Pass-2 QA brief generator (tier 1 vs tier 3).
        r_qa1 = run_cli("qa", "p1_mid", "--target-tier", "1", "--scenes-root", str(self.root), "--tools-dir", str(HERE), "--python", self.py, "--state-db", str(self.db))
        self.assertEqual(r_qa1.returncode, 0, r_qa1.stderr)
        q1_dir = self.root / "jobs" / "p1_mid" / "briefs_qa"
        self.assertTrue((q1_dir / "leader.md").is_file())
        self.assertTrue((q1_dir / "critic_both.md").is_file())
        self.assertTrue((q1_dir / "silent_viewer.md").is_file())

        r_qa3 = run_cli("qa", "p1_imp", "--target-tier", "3", "--scenes-root", str(self.root), "--tools-dir", str(HERE), "--python", self.py, "--state-db", str(self.db))
        self.assertEqual(r_qa3.returncode, 0, r_qa3.stderr)
        q3_dir = self.root / "jobs" / "p1_imp" / "briefs_qa"
        self.assertTrue((q3_dir / "critic_voice.md").is_file())
        self.assertTrue((q3_dir / "critic_acting.md").is_file())
        self.assertTrue((q3_dir / "silent_viewer.md").is_file())


if __name__ == "__main__":
    unittest.main()
