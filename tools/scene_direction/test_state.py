"""Tests for state.py using scene.example.facts.json and scene.example.json.

    python test_state.py
"""

from __future__ import annotations

import copy
import json
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

import places
import state

HERE = Path(__file__).parent
EXAMPLE_FACTS = json.loads((HERE / "scene.example.facts.json").read_text("utf8"))
EXAMPLE_SCENE = json.loads((HERE / "scene.example.json").read_text("utf8"))
CATALOGUE = HERE / "catalogue.start.json"


def run_cli(*args: str) -> subprocess.CompletedProcess:
    return subprocess.run(
        [sys.executable, str(HERE / "state.py"), *args],
        capture_output=True,
        text=True,
    )


def populate_job_outputs(
    scenes_root: Path,
    job_id: str,
    scene_id: str = "dock_tara_01",
    facts: dict | None = None,
    scene: dict | None = None,
    small: bool = False,
    also_canonical_facts: bool = False,
) -> Path:
    facts_data = copy.deepcopy(facts or EXAMPLE_FACTS)
    scene_data = copy.deepcopy(scene or EXAMPLE_SCENE)
    job_dir = scenes_root / "jobs" / job_id
    sdir = job_dir / scene_id
    sdir.mkdir(parents=True, exist_ok=True)

    (job_dir / "log.md").write_text(
        "# Log\n- 10:00 step 1: directors\n- 10:15 step 8: check and print\n",
        "utf8",
    )
    (sdir / "facts.json").write_text(json.dumps(facts_data, indent=1), "utf8")
    if also_canonical_facts:
        meta = facts_data["meta"]
        cf = scenes_root / "facts" / meta["game"] / meta["module"] / meta["dlg"] / f"{meta['scene']}.json"
        cf.parent.mkdir(parents=True, exist_ok=True)
        cf.write_text(json.dumps(facts_data, indent=1), "utf8")

    (sdir / "body.json").write_text(json.dumps({"lines": {}}), "utf8")
    (sdir / "face.json").write_text(json.dumps({"lines": {}}), "utf8")
    (sdir / "camera.json").write_text(json.dumps({"lines": {}}), "utf8")
    (sdir / "scene.json").write_text(json.dumps(scene_data, indent=1), "utf8")
    if not small:
        (sdir / "printed.txt").write_text("E0 tara speaks\n", "utf8")
        (sdir / "silent.txt").write_text("E0 Person A speaks\n", "utf8")
        (sdir / "viewer.json").write_text(json.dumps({"leads_at_start": "A", "description": 1}), "utf8")
        (sdir / "refused.md").write_text("none\n", "utf8")
    return sdir


class StateTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.root = Path(self.tmp.name)
        self.db = self.root / "state.db"

    def tearDown(self):
        self.tmp.cleanup()

    def write_manifest(self, jobs: list[dict], name: str = "manifest.json") -> Path:
        p = self.root / name
        p.write_text(json.dumps({"jobs": jobs}, indent=2), "utf8")
        return p

    def test_wal_and_places_coexistence(self):
        pconn = places.opened(self.db)
        self.assertTrue(places.take(pconn, "existing_job", 3, 5, 0.01))
        self.assertEqual(places.busy(pconn), 3)
        pconn.close()

        conn = state.opened(self.db)
        try:
            mode = conn.execute("pragma journal_mode").fetchone()[0]
            self.assertEqual(mode.lower(), "wal")
            tables = {r[0] for r in conn.execute("select name from sqlite_master where type='table'")}
            for expected in ("places", "queue", "place_cap", "jobs", "scene_inputs", "meta_kv"):
                self.assertIn(expected, tables)
            # places table data was not disturbed.
            self.assertEqual(places.busy(conn), 3)
        finally:
            conn.close()

    def test_init_preserves_done_and_running(self):
        manifest = self.write_manifest(
            [
                {"job_id": "j1", "game": "tsl", "module": "003ebo", "scenes": ["s1"], "team": "full", "order_index": 1, "voiced_lines": 10},
                {"job_id": "j2", "game": "tsl", "module": "003ebo", "scenes": ["s2"], "team": "middle", "order_index": 2, "voiced_lines": 8},
                {"job_id": "j3", "game": "k1", "module": "tar_m02aa", "scenes": ["s3"], "team": "small", "order_index": 3, "voiced_lines": 3},
            ]
        )
        res = run_cli(str(self.db), "init", str(manifest))
        self.assertEqual(res.returncode, 0, res.stderr)

        conn = state.opened(self.db)
        conn.execute("update jobs set state = 'done', finished_at = 123.0 where job_id = 'j1'")
        conn.execute("update jobs set state = 'running', child_id = 'child-9' where job_id = 'j2'")
        conn.close()

        manifest2 = self.write_manifest(
            [
                {"job_id": "j1", "game": "tsl", "module": "changed", "scenes": ["s1"], "team": "small", "order_index": 99, "voiced_lines": 10},
                {"job_id": "j2", "game": "tsl", "module": "changed", "scenes": ["s2"], "team": "small", "order_index": 98, "voiced_lines": 8},
                {"job_id": "j3", "game": "k1", "module": "tar_m03aa", "scenes": ["s3"], "team": "full", "order_index": 30, "voiced_lines": 5},
                {"job_id": "j4", "game": "k1", "module": "tar_m03aa", "scenes": ["s4"], "team": "middle", "order_index": 40, "voiced_lines": 12},
            ],
            name="manifest2.json",
        )
        res2 = run_cli(str(self.db), "init", str(manifest2))
        self.assertEqual(res2.returncode, 0, res2.stderr)
        self.assertIn("preserved=2", res2.stdout)
        self.assertIn("updated=1", res2.stdout)
        self.assertIn("inserted=1", res2.stdout)

        conn = state.opened(self.db)
        try:
            j1 = conn.execute("select * from jobs where job_id = 'j1'").fetchone()
            j2 = conn.execute("select * from jobs where job_id = 'j2'").fetchone()
            j3 = conn.execute("select * from jobs where job_id = 'j3'").fetchone()
            self.assertEqual(j1["state"], "done")
            self.assertEqual(j1["module"], "003ebo")
            self.assertEqual(j2["state"], "running")
            self.assertEqual(j2["child_id"], "child-9")
            self.assertEqual(j3["module"], "tar_m03aa")
            self.assertEqual(j3["team"], "full")
        finally:
            conn.close()

    def test_heard_deps_and_consecutive_character_scheduling(self):
        manifest = self.write_manifest(
            [
                {"job_id": "k_1", "game": "tsl", "module": "001ebo", "scenes": ["s1"], "team": "full", "important": True, "order_index": 1, "characters": ["kreia", "player"]},
                {"job_id": "a_1", "game": "tsl", "module": "001ebo", "scenes": ["s2"], "team": "middle", "order_index": 2, "characters": ["atton", "player"]},
                {"job_id": "k_2", "game": "tsl", "module": "002ebo", "scenes": ["s3"], "team": "full", "order_index": 3, "characters": ["kreia", "player"]},
                {"job_id": "k_3", "game": "tsl", "module": "003ebo", "scenes": ["s4"], "team": "middle", "order_index": 4, "characters": ["kreia", "player"]},
                {"job_id": "dep_job", "game": "tsl", "module": "004ebo", "scenes": ["s5"], "team": "middle", "order_index": 5, "characters": ["visas"], "depends_on": ["k_1"]},
                {"job_id": "k1_job", "game": "k1", "module": "tar_m02aa", "scenes": ["s6"], "team": "full", "order_index": 1, "characters": ["carth"]},
            ]
        )
        self.assertEqual(run_cli(str(self.db), "init", str(manifest)).returncode, 0)

        # Nothing is ready while heard_state == 'pending'.
        out = run_cli(str(self.db), "next", "5", "--json")
        self.assertEqual(out.returncode, 0)
        self.assertEqual(json.loads(out.stdout), [])

        # With --ignore-heard, k_1 and a_1 are picked; k_2 is skipped (directly follows k_1 for kreia!);
        # k_3 is picked (pos 2 vs pos 0 for kreia); dep_job is skipped (depends_on k_1 not done); k1_job is picked.
        out = run_cli(str(self.db), "next", "10", "--ignore-heard", "--scenes-root", str(self.root), "--json")
        self.assertEqual(out.returncode, 0, out.stderr)
        picked = [j["job_id"] for j in json.loads(out.stdout)]
        self.assertEqual(picked, ["k1_job", "k_1", "a_1", "k_3"])

        # --game filter works.
        out_tsl = run_cli(str(self.db), "next", "10", "--game", "tsl", "--ignore-heard", "--json")
        self.assertEqual([j["job_id"] for j in json.loads(out_tsl.stdout)], ["k_1", "a_1", "k_3"])

        # Mark heard done on all tsl jobs; dep_job must stay waiting because k_1 isn't done.
        for jid in ("k_1", "a_1", "k_2", "k_3", "dep_job"):
            self.assertEqual(run_cli(str(self.db), "heard", jid, "done").returncode, 0)
        conn = state.opened(self.db)
        self.assertEqual(conn.execute("select state from jobs where job_id='dep_job'").fetchone()["state"], "waiting")
        self.assertEqual(conn.execute("select state from jobs where job_id='k_1'").fetchone()["state"], "ready")
        conn.close()

        # Start k_1 -> now k_2 must NOT be selected because it directly follows running k_1 for kreia!
        self.assertEqual(run_cli(str(self.db), "start", "k_1", "child-101").returncode, 0)
        out_after_start = run_cli(str(self.db), "next", "5", "--game", "tsl", "--json")
        self.assertEqual([j["job_id"] for j in json.loads(out_after_start.stdout)], ["a_1", "k_3"])

        # Text output includes job_id, team, important, and leader.md path.
        out_txt = run_cli(str(self.db), "next", "5", "--game", "tsl", "--scenes-root", str(self.root))
        self.assertIn("a_1\tmiddle\tnormal", out_txt.stdout)
        self.assertIn(str(self.root / "jobs" / "a_1" / "briefs" / "leader.md"), out_txt.stdout)

    def test_step_direct_and_from_log(self):
        manifest = self.write_manifest(
            [{"job_id": "j1", "game": "example", "module": "dock_01", "scenes": ["dock_tara_01"], "team": "full", "order_index": 1}]
        )
        run_cli(str(self.db), "init", str(manifest))
        run_cli(str(self.db), "start", "j1", "c-1")

        self.assertEqual(run_cli(str(self.db), "step", "j1", "step 3: body").returncode, 0)
        conn = state.opened(self.db)
        self.assertEqual(conn.execute("select step from jobs where job_id='j1'").fetchone()["step"], "step 3: body")
        conn.close()

        log_path = self.root / "jobs" / "j1" / "log.md"
        log_path.parent.mkdir(parents=True, exist_ok=True)
        log_path.write_text("# Log\n- 12:00 step 3: body\n- 12:07 step 4: face and camera\n", "utf8")
        self.assertEqual(run_cli(str(self.db), "step", "j1", "--from-log", str(log_path)).returncode, 0)
        conn = state.opened(self.db)
        self.assertEqual(conn.execute("select step from jobs where job_id='j1'").fetchone()["step"], "step 4: face and camera")
        conn.close()

    def test_finish_verifies_files_and_check_scene_and_promotes(self):
        # Add character sheet so scene_inputs tracks it.
        char_sheet = self.root / "sheets" / "characters" / "tara.md"
        char_sheet.parent.mkdir(parents=True, exist_ok=True)
        char_sheet.write_text("# Tara\nWorks on the winch.\n", "utf8")

        manifest = self.write_manifest(
            [
                {
                    "job_id": "tara_job",
                    "game": "example",
                    "module": "dock_01",
                    "scenes": [{"scene": "dock_tara_01", "dlg": "dock_tara", "voiced_lines": 3}],
                    "team": "full",
                    "order_index": 1,
                    "characters": ["tara"],
                    "heard_state": "done",
                },
                {
                    "job_id": "after_tara",
                    "game": "example",
                    "module": "dock_01",
                    "scenes": ["dock_tara_02"],
                    "team": "middle",
                    "order_index": 2,
                    "characters": ["tara"],
                    "depends_on": ["tara_job"],
                    "heard_state": "done",
                },
            ]
        )
        self.assertEqual(run_cli(str(self.db), "init", str(manifest)).returncode, 0)
        self.assertEqual(run_cli(str(self.db), "start", "tara_job", "child-tara").returncode, 0)

        sdir = populate_job_outputs(self.root, "tara_job", also_canonical_facts=True)

        # 1. Missing refused.md must fail!
        (sdir / "refused.md").unlink()
        fail_res = run_cli(str(self.db), "finish", "tara_job", "--scenes-root", str(self.root), "--catalogue", str(CATALOGUE))
        self.assertNotEqual(fail_res.returncode, 0)
        self.assertIn("refused.md", fail_res.stderr)
        (sdir / "refused.md").write_text("none\n", "utf8")

        # 2. Broken scene (missing line) must fail check_scene + line count!
        bad_scene = copy.deepcopy(EXAMPLE_SCENE)
        bad_scene["lines"].pop()
        (sdir / "scene.json").write_text(json.dumps(bad_scene), "utf8")
        fail_lines = run_cli(str(self.db), "finish", "tara_job", "--scenes-root", str(self.root), "--catalogue", str(CATALOGUE))
        self.assertNotEqual(fail_lines.returncode, 0)
        self.assertIn("line count mismatch", fail_lines.stderr)

        # 3. Restore valid scene -> must succeed, publish, record scene_inputs, and promote after_tara!
        (sdir / "scene.json").write_text(json.dumps(EXAMPLE_SCENE, indent=1), "utf8")
        ok = run_cli(str(self.db), "finish", "tara_job", "--scenes-root", str(self.root), "--catalogue", str(CATALOGUE))
        self.assertEqual(ok.returncode, 0, ok.stderr)

        published = self.root / "direction" / "example" / "dock_01" / "dock_tara" / "dock_tara_01.json"
        self.assertTrue(published.is_file())
        self.assertEqual(json.loads(published.read_text("utf8"))["idea"], EXAMPLE_SCENE["idea"])

        conn = state.opened(self.db)
        try:
            row = conn.execute("select * from jobs where job_id='tara_job'").fetchone()
            self.assertEqual(row["state"], "done")
            self.assertIsNotNone(row["finished_at"])
            self.assertTrue(row["inputs_digest"].startswith("sha256:"))

            after = conn.execute("select state from jobs where job_id='after_tara'").fetchone()
            self.assertEqual(after["state"], "ready")

            si = conn.execute("select * from scene_inputs where job_id='tara_job'").fetchone()
            self.assertEqual(si["scene_key"], "example/dock_01/dock_tara/dock_tara_01")
            self.assertIn(str(char_sheet), json.loads(si["sheet_paths_json"]))
        finally:
            conn.close()

        # 4. Stale detection: clean right now.
        stale0 = run_cli(str(self.db), "stale", "--scenes-root", str(self.root), "--json")
        self.assertEqual(stale0.returncode, 0)
        self.assertEqual(json.loads(stale0.stdout), [])

        # Modify character sheet -> stale!
        char_sheet.write_text("# Tara\nUpdated character rule.\n", "utf8")
        stale1 = run_cli(str(self.db), "stale", "--scenes-root", str(self.root), "--json")
        items1 = json.loads(stale1.stdout)
        self.assertEqual(len(items1), 1)
        self.assertTrue(any("sheet changed" in r for r in items1[0]["reasons"]))

        # Modify canonical facts -> also flagged!
        cf = self.root / "facts" / "example" / "dock_01" / "dock_tara" / "dock_tara_01.json"
        cf.write_text(cf.read_text("utf8") + "\n", "utf8")
        stale2 = run_cli(str(self.db), "stale", "--scenes-root", str(self.root), "--json")
        items2 = json.loads(stale2.stdout)
        self.assertTrue(any("facts changed" in r for r in items2[0]["reasons"]))

        # Add a brand-new place sheet -> detected as new sheet added!
        place_sheet = self.root / "sheets" / "places" / "dock_01.md"
        place_sheet.parent.mkdir(parents=True, exist_ok=True)
        place_sheet.write_text("# Dock 01\nCold sea wind.\n", "utf8")
        stale3 = run_cli(str(self.db), "stale", "--scenes-root", str(self.root), "--json")
        items3 = json.loads(stale3.stdout)
        self.assertTrue(any("new sheet added" in r for r in items3[0]["reasons"]))

    def test_finish_small_team(self):
        manifest = self.write_manifest(
            [
                {
                    "job_id": "small_job",
                    "game": "example",
                    "module": "dock_01",
                    "scenes": ["dock_tara_01"],
                    "team": "small",
                    "order_index": 1,
                    "heard_state": "done",
                }
            ]
        )
        self.assertEqual(run_cli(str(self.db), "init", str(manifest)).returncode, 0)
        populate_job_outputs(self.root, "small_job", small=True)
        ok = run_cli(str(self.db), "finish", "small_job", "--scenes-root", str(self.root), "--catalogue", str(CATALOGUE))
        self.assertEqual(ok.returncode, 0, ok.stderr)

    def test_fail_provider_and_work(self):
        manifest = self.write_manifest(
            [
                {"job_id": "j_fail", "game": "tsl", "module": "003ebo", "scenes": ["s1"], "team": "full", "order_index": 1, "heard_state": "done"}
            ]
        )
        run_cli(str(self.db), "init", str(manifest))
        run_cli(str(self.db), "start", "j_fail", "child-1")

        pconn = places.opened(self.db)
        self.assertTrue(places.take(pconn, "j_fail", 4, 5, 0.01))
        self.assertEqual(places.busy(pconn), 4)
        pconn.close()

        # Provider failure: resets to ready, tries stays 0, releases places!
        r_prov = run_cli(str(self.db), "fail", "j_fail", "--kind", "provider", "--reason", "quota exhausted")
        self.assertEqual(r_prov.returncode, 0, r_prov.stderr)
        conn = state.opened(self.db)
        row = conn.execute("select state, tries, last_error from jobs where job_id='j_fail'").fetchone()
        self.assertEqual(row["state"], "ready")
        self.assertEqual(row["tries"], 0)
        self.assertEqual(places.busy(conn), 0)
        conn.close()

        # First work failure: tries -> 1, stays ready with last_error.
        run_cli(str(self.db), "start", "j_fail", "child-2")
        r_w1 = run_cli(str(self.db), "fail", "j_fail", "--kind", "work", "--reason", "schema error")
        self.assertEqual(r_w1.returncode, 0)
        conn = state.opened(self.db)
        row = conn.execute("select state, tries, last_error from jobs where job_id='j_fail'").fetchone()
        self.assertEqual(row["state"], "ready")
        self.assertEqual(row["tries"], 1)
        self.assertEqual(row["last_error"], "schema error")
        conn.close()

        # Second work failure: tries -> 2, state -> failed!
        run_cli(str(self.db), "start", "j_fail", "child-3")
        r_w2 = run_cli(str(self.db), "fail", "j_fail", "--kind", "work", "--reason", "still invalid")
        self.assertEqual(r_w2.returncode, 0)
        conn = state.opened(self.db)
        row = conn.execute("select state, tries, last_error from jobs where job_id='j_fail'").fetchone()
        self.assertEqual(row["state"], "failed")
        self.assertEqual(row["tries"], 2)
        self.assertEqual(row["last_error"], "still invalid")
        conn.close()

    def test_summary(self):
        manifest = self.write_manifest(
            [
                {"job_id": "a", "game": "tsl", "module": "001ebo", "scenes": ["s1"], "team": "full", "order_index": 1, "voiced_lines": 15, "heard_state": "done"},
                {"job_id": "b", "game": "tsl", "module": "002ebo", "scenes": ["s2"], "team": "middle", "order_index": 2, "voiced_lines": 10, "heard_state": "done"},
                {"job_id": "c", "game": "k1", "module": "tar_m02aa", "scenes": ["s3"], "team": "small", "order_index": 3, "voiced_lines": 3, "heard_state": "pending"},
            ]
        )
        run_cli(str(self.db), "init", str(manifest))
        conn = state.opened(self.db)
        conn.execute("update jobs set state='done' where job_id='a'")
        conn.close()
        run_cli(str(self.db), "start", "b", "child-b")
        run_cli(str(self.db), "step", "b", "body")

        res_json = run_cli(str(self.db), "summary", "--json")
        self.assertEqual(res_json.returncode, 0)
        data = json.loads(res_json.stdout)
        self.assertEqual(data["by_state"]["done"], 1)
        self.assertEqual(data["by_state"]["running"], 1)
        self.assertEqual(data["by_state"]["waiting"], 1)
        self.assertEqual(data["voiced_lines"], {"done": 15, "remaining": 13, "total": 28})
        self.assertEqual(len(data["running"]), 1)
        self.assertEqual(data["running"][0]["job_id"], "b")
        self.assertEqual(data["running"][0]["step"], "body")

        res_txt = run_cli(str(self.db), "summary")
        self.assertEqual(res_txt.returncode, 0)
        self.assertIn("Voiced lines: 15 done, 13 remaining (28 total)", res_txt.stdout)
        self.assertIn("child=child-b", res_txt.stdout)

    def test_option_f_pass1_finish_migration_and_qa_tracking(self):
        # 1. Simulate a pre-Option-F DB lacking qa_tier/copied_from columns and verify idempotent migration.
        import sqlite3
        raw_conn = sqlite3.connect(self.db)
        raw_conn.execute(
            """
            create table jobs (
                job_id text primary key, game text not null, module text not null,
                scenes_json text not null, state text not null default 'waiting',
                team text not null default 'middle', important integer not null default 0,
                order_index integer not null default 0, characters_json text not null default '[]',
                depends_on_json text not null default '[]', step text, child_id text,
                started_at real, finished_at real, inputs_digest text,
                tries integer not null default 0, heard_state text not null default 'pending',
                last_error text
            )
            """
        )
        raw_conn.execute(
            """
            create table scene_inputs (
                scene_key text primary key, job_id text not null, facts_path text not null,
                facts_digest text not null, sheet_paths_json text not null default '[]',
                sheet_digests_json text not null default '{}', updated_at real not null
            )
            """
        )
        raw_conn.commit()
        raw_conn.close()

        manifest = self.write_manifest(
            [
                {"job_id": "j_imp", "game": "example", "module": "dock_01", "scenes": [{"scene": "dock_tara_01", "dlg": "dock_tara", "voiced_lines": 3}], "team": "full", "important": True, "order_index": 1, "heard_state": "done"},
                {"job_id": "j_mid", "game": "example", "module": "dock_01", "scenes": [{"scene": "dock_tara_01", "dlg": "dock_tara", "voiced_lines": 3}], "team": "middle", "order_index": 2, "heard_state": "done"},
                {"job_id": "j_dup", "game": "example", "module": "dock_01", "scenes": [{"scene": "dock_tara_01", "dlg": "dock_tara", "voiced_lines": 3}], "team": "middle", "order_index": 3, "heard_state": "done"},
            ]
        )
        self.assertEqual(run_cli(str(self.db), "init", str(manifest)).returncode, 0)

        # Pass-1 finish (qa_tier=0) must SUCCEED without viewer.json or refused.md, but STILL require printed.txt & silent.txt.
        sdir = populate_job_outputs(self.root, "j_imp", also_canonical_facts=True)
        (sdir / "viewer.json").unlink()
        (sdir / "refused.md").unlink()
        (sdir / "silent.txt").unlink()
        fail_p1 = run_cli(str(self.db), "finish", "j_imp", "--scenes-root", str(self.root), "--catalogue", str(CATALOGUE), "--qa-tier", "0")
        self.assertNotEqual(fail_p1.returncode, 0)
        self.assertIn("silent.txt", fail_p1.stderr)

        (sdir / "silent.txt").write_text("E0 Person A speaks\n", "utf8")
        ok_p1 = run_cli(str(self.db), "finish", "j_imp", "--scenes-root", str(self.root), "--catalogue", str(CATALOGUE), "--qa-tier", "0")
        self.assertEqual(ok_p1.returncode, 0, ok_p1.stderr)
        self.assertIn("qa_tier=0", ok_p1.stdout)

        # Finish j_mid as pass1 qa_tier=0 and j_dup as copied-from j_imp.
        sdir2 = populate_job_outputs(self.root, "j_mid", also_canonical_facts=True)
        (sdir2 / "viewer.json").unlink()
        (sdir2 / "refused.md").unlink()
        self.assertEqual(run_cli(str(self.db), "finish", "j_mid", "--scenes-root", str(self.root), "--catalogue", str(CATALOGUE), "--qa-tier", "0").returncode, 0)

        ok_dup = run_cli(str(self.db), "finish", "j_dup", "--scenes-root", str(self.root), "--catalogue", str(CATALOGUE), "--qa-tier", "0", "--copied-from", "j_imp")
        self.assertEqual(ok_dup.returncode, 0, ok_dup.stderr)

        # next-qa must prioritize important first and exclude copied jobs!
        nqa = run_cli(str(self.db), "next-qa", "5", "--max-tier", "0", "--scenes-root", str(self.root), "--json")
        self.assertEqual(nqa.returncode, 0, nqa.stderr)
        nqa_list = json.loads(nqa.stdout)
        self.assertEqual([x["job_id"] for x in nqa_list], ["j_imp", "j_mid"])
        self.assertEqual(nqa_list[0]["target_tier"], 3)
        self.assertEqual(nqa_list[1]["target_tier"], 1)

        # set-qa upgrades j_imp to tier 3; next-qa --max-tier 0 now returns only j_mid.
        self.assertEqual(run_cli(str(self.db), "set-qa", "j_imp", "3", "--notes", "Gold QA pass").returncode, 0)
        nqa2 = json.loads(run_cli(str(self.db), "next-qa", "5", "--max-tier", "0", "--json").stdout)
        self.assertEqual([x["job_id"] for x in nqa2], ["j_mid"])

        # qa-summary writes qa_index.json cleanly.
        qs = run_cli(str(self.db), "qa-summary", "--scenes-root", str(self.root), "--json")
        self.assertEqual(qs.returncode, 0, qs.stderr)
        idx_path = self.root / "qa_index.json"
        self.assertTrue(idx_path.is_file())
        qdata = json.loads(idx_path.read_text("utf8"))
        self.assertEqual(qdata["total_done_jobs"], 3)
        self.assertIn("example/dock_01/dock_tara/dock_tara_01", qdata["scenes"])


if __name__ == "__main__":
    unittest.main()
