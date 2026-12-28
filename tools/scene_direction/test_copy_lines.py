"""Tests for copy_lines.py using scene.example.json, scene.example.facts.json, and catalogue.start.json.

    python test_copy_lines.py
"""

from __future__ import annotations

import copy
import json
import tempfile
import unittest
from pathlib import Path

from check_scene import check
import copy_lines
from join import join

HERE = Path(__file__).parent
EXAMPLE_SCENE = json.loads((HERE / "scene.example.json").read_text("utf8"))
EXAMPLE_FACTS = json.loads((HERE / "scene.example.facts.json").read_text("utf8"))
START_CAT = json.loads((HERE / "catalogue.start.json").read_text("utf8"))


def _write_json(path: Path, data: dict) -> Path:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps(data, ensure_ascii=False, indent=1) + "\n", "utf8")
    return path


def _make_later_facts(
    module: str = "dock_02",
    scene_name: str = "dock_tara_01",
    node_renames: dict[str, str] | None = None,
    same_as_nodes: set[str] | None = None,
) -> dict:
    """Builds a later-version facts.json referencing EXAMPLE_SCENE via `same_as`."""
    facts = copy.deepcopy(EXAMPLE_FACTS)
    facts["meta"]["module"] = module
    facts["meta"]["scene"] = scene_name
    facts["meta"]["facts_digest"] = "sha256:bbbb7e21d08b55f19c2041aa6e7b9999"

    renames = node_renames or {l["node"]: l["node"] for l in facts["lines"]}
    include = same_as_nodes if same_as_nodes is not None else set(renames)

    for line in facts["lines"]:
        orig = line["node"]
        line["node"] = renames[orig]
        new_comes = []
        for edge in line["comes_from"]:
            if edge == "start":
                new_comes.append("start")
            elif "->" in edge:
                p, r = edge.split("->", 1)
                new_comes.append(f"{renames.get(p, p)}->{r}")
            else:
                new_comes.append(renames.get(edge, edge))
        line["comes_from"] = new_comes
        if orig in include:
            line["same_as"] = {
                "module": EXAMPLE_FACTS["meta"]["module"],
                "dlg": EXAMPLE_FACTS["meta"]["dlg"],
                "scene": EXAMPLE_FACTS["meta"]["scene"],
                "node": orig,
            }
    return facts


class TestCopyLines(unittest.TestCase):
    def test_complete_copy_with_remapped_nodes_turn_beats_and_came_from(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            node_map = {"E0": "E10", "E1": "E11", "E2": "E12", "E3": "E13"}
            tgt_facts = _make_later_facts(module="dock_02", node_renames=node_map)
            # Change reply ID on E10->R0 to E10->R9 to verify single-parent edge remapping too.
            tgt_facts["lines"][1]["comes_from"] = ["E10->R9"]

            src_path = _write_json(root / "src.json", EXAMPLE_SCENE)
            tgt_path = _write_json(root / "tgt.facts.json", tgt_facts)
            out_path = root / "out/dock_tara_01.json"

            rc = copy_lines.main(
                [
                    "copy",
                    "--source-scene",
                    str(src_path),
                    "--target-facts",
                    str(tgt_path),
                    "--out",
                    str(out_path),
                    "--catalogue",
                    str(HERE / "catalogue.start.json"),
                ]
            )
            self.assertEqual(rc, 0)
            self.assertTrue(out_path.is_file())
            report_path = out_path.parent / "copy_report.json"
            self.assertTrue(report_path.is_file())

            report = json.loads(report_path.read_text("utf8"))
            self.assertEqual(report["copy_status"], "complete")
            self.assertEqual(report["copied_nodes"], ["E10", "E11", "E12", "E13"])
            self.assertEqual(report["new_nodes"], [])
            self.assertEqual(report["unmapped_spots"], [])
            self.assertEqual(report["faults"], [])

            copied = json.loads(out_path.read_text("utf8"))
            self.assertEqual(copied["meta"]["module"], "dock_02")
            self.assertEqual(copied["meta"]["facts_digest"], tgt_facts["meta"]["facts_digest"])
            self.assertEqual(copied["turn"], "E12")
            self.assertEqual([b["from"] for b in copied["beats"]], ["E10", "E11", "E12", "E13"])
            self.assertEqual(copied["lines"][1]["comes_from"], ["E10->R9"])
            # Variant `came_from` remapped from E2->R3 to E12->R3.
            when_any = copied["lines"][3]["variants"][0]["when"]["any"]
            self.assertEqual(when_any[0], {"came_from": "E12->R3"})

            # Passes check_scene with 0 faults!
            faults, _ = check(copied, tgt_facts, START_CAT)
            self.assertEqual(faults, [])

    def test_complete_copy_drops_new_moves_already_in_catalogue(self):
        cat_with_bolt = copy.deepcopy(START_CAT)
        cat_with_bolt["version"] = "v1"
        cat_with_bolt["moves"].append(copy.deepcopy(EXAMPLE_SCENE["new_moves"][0]))

        tgt_facts = _make_later_facts(module="dock_02")
        sources = copy_lines.SourceIndex(primary_scene=EXAMPLE_SCENE)
        res = copy_lines.copy_scene(tgt_facts, sources, cat_with_bolt)
        self.assertEqual(res["copy_status"], "complete")
        self.assertEqual(res["scene"]["new_moves"], [])
        self.assertEqual(res["scene"]["meta"]["catalogue_version"], "v1")
        self.assertEqual(check(res["scene"], tgt_facts, cat_with_bolt)[0], [])

    def test_missing_spot_produces_partial_bundle_and_report(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            tgt_facts = _make_later_facts(module="dock_03")
            del tgt_facts["spots"]["crate"]

            sources = copy_lines.SourceIndex(primary_scene=EXAMPLE_SCENE)
            res = copy_lines.copy_scene(tgt_facts, sources, START_CAT)
            self.assertEqual(res["copy_status"], "partial")
            unmapped = {u["spot"]: u for u in res["report"]["unmapped_spots"]}
            self.assertIn("crate", unmapped)
            self.assertEqual(unmapped["crate"]["reason"], "missing_spot")
            self.assertTrue(len(unmapped["crate"]["referenced_by"]) > 0)

            out_file = root / "out/scene.json"
            written = copy_lines.write_copy_output(res, out_file)
            # Must NOT write a broken final scene.json.
            self.assertFalse(out_file.exists())
            for key in ("body", "face", "camera", "draft", "report"):
                self.assertTrue(written[key].is_file())

    def test_missing_spot_affordance_detected(self):
        tgt_facts = _make_later_facts(module="dock_04")
        # winch exists, but no longer has work_surface or prop_surface!
        tgt_facts["spots"]["winch"]["affordances"] = ["stand"]

        sources = copy_lines.SourceIndex(primary_scene=EXAMPLE_SCENE)
        res = copy_lines.copy_scene(tgt_facts, sources, START_CAT)
        self.assertEqual(res["copy_status"], "partial")
        unmapped = {u["spot"]: u for u in res["report"]["unmapped_spots"]}
        self.assertIn("winch", unmapped)
        self.assertEqual(unmapped["winch"]["reason"], "missing_affordances")
        moves_flagged = {issue["move"] for issue in unmapped["winch"]["affordance_issues"]}
        self.assertIn("tightens_bolt", moves_flagged)
        self.assertIn("puts_down", moves_flagged)

    def test_partial_new_lines_outputs_joinable_parts(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            # Only E0 and E1 are same_as; E2 and E3 are brand-new lines.
            tgt_facts = _make_later_facts(module="dock_05", same_as_nodes={"E0", "E1"})
            sources = copy_lines.SourceIndex(primary_scene=EXAMPLE_SCENE)
            res = copy_lines.copy_scene(tgt_facts, sources, START_CAT)

            self.assertEqual(res["copy_status"], "partial")
            self.assertEqual(res["report"]["copied_nodes"], ["E0", "E1"])
            self.assertEqual(res["report"]["new_nodes"], ["E2", "E3"])
            self.assertEqual(res["report"]["unmapped_spots"], [])

            out_dir = root / "draft"
            written = copy_lines.write_copy_output(res, out_dir)
            parts = {name: json.loads(written[name].read_text("utf8")) for name in ("body", "face", "camera")}

            # Draft parts must only contain copied nodes and must join cleanly via join.py!
            self.assertEqual(set(parts["body"]["lines"].keys()), {"E0", "E1"})
            self.assertEqual(set(parts["face"]["lines"].keys()), {"E0", "E1"})
            self.assertEqual(set(parts["camera"]["lines"].keys()), {"E0", "E1"})

            joined_draft = join(tgt_facts, parts, START_CAT["version"])
            self.assertEqual(len(joined_draft["lines"]), 4)
            # Copied line E0 retains its exact directed face/eyes/camera/meaning.
            self.assertEqual(joined_draft["lines"][0]["meaning"], EXAMPLE_SCENE["lines"][0]["meaning"])
            self.assertEqual(joined_draft["lines"][0]["camera"], EXAMPLE_SCENE["lines"][0]["camera"])
            self.assertEqual(joined_draft["lines"][0]["face"], EXAMPLE_SCENE["lines"][0]["face"])

    def test_walk_distance_fault_prevents_false_complete_and_can_wait_preserved(self):
        tgt_facts = _make_later_facts(module="dock_06")
        tgt_facts["distances_m"]["crate|gangway"] = 9.0
        tgt_facts["lines"][2]["can_wait"] = False

        sources = copy_lines.SourceIndex(primary_scene=EXAMPLE_SCENE)
        res = copy_lines.copy_scene(tgt_facts, sources, START_CAT)
        self.assertEqual(res["copy_status"], "partial")
        self.assertIsNone(res["scene"]["lines"][2]["waits"])
        self.assertTrue(any("to walk to crate" in f["what"] for f in res["report"]["faults"]))

    def test_multi_source_copy_with_all_sources(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            direction_dir = root / "direction"

            src_a = copy.deepcopy(EXAMPLE_SCENE)
            src_b = copy.deepcopy(EXAMPLE_SCENE)
            src_b["meta"]["module"] = "dock_alt"
            src_b["meta"]["scene"] = "dock_tara_alt"

            _write_json(direction_dir / "example/dock_01/dock_tara/dock_tara_01.json", src_a)
            _write_json(direction_dir / "example/dock_alt/dock_tara/dock_tara_alt.json", src_b)

            tgt_facts = _make_later_facts(module="dock_multi")
            # Point E2 and E3 to src_b instead of src_a.
            for idx in (2, 3):
                tgt_facts["lines"][idx]["same_as"]["module"] = "dock_alt"
                tgt_facts["lines"][idx]["same_as"]["scene"] = "dock_tara_alt"

            sources = copy_lines.SourceIndex(direction_dir=direction_dir)
            res = copy_lines.copy_scene(tgt_facts, sources, START_CAT)
            self.assertEqual(res["copy_status"], "complete")
            self.assertEqual(len(res["report"]["sources_used"]), 2)
            self.assertEqual(check(res["scene"], tgt_facts, START_CAT)[0], [])

    def test_scan_batch_mode(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            facts_root = root / "facts"
            direction_dir = root / "direction"
            out_dir = root / "out"

            # Canonical finished scene.
            _write_json(direction_dir / "example/dock_01/dock_tara/dock_tara_01.json", EXAMPLE_SCENE)
            _write_json(facts_root / "example/dock_01/dock_tara/dock_tara_01.json", EXAMPLE_FACTS)

            # 1. Eligible complete later version.
            f_complete = _make_later_facts(module="dock_02", scene_name="dock_tara_01")
            _write_json(facts_root / "example/dock_02/dock_tara/dock_tara_01.json", f_complete)

            # 2. Eligible partial later version (new lines + missing spot).
            f_partial = _make_later_facts(module="dock_03", scene_name="dock_tara_01", same_as_nodes={"E0", "E1"})
            del f_partial["spots"]["crate"]
            _write_json(facts_root / "example/dock_03/dock_tara/dock_tara_01.json", f_partial)

            # 3. Waiting for unfinished source scene.
            f_waiting = _make_later_facts(module="dock_04", scene_name="dock_tara_01")
            for line in f_waiting["lines"]:
                line["same_as"]["module"] = "unbuilt_mod"
            _write_json(facts_root / "example/dock_04/dock_tara/dock_tara_01.json", f_waiting)

            # 4. Already finished in direction_dir -> should be skipped.
            f_existing = _make_later_facts(module="dock_05", scene_name="dock_tara_01")
            s_existing = copy.deepcopy(EXAMPLE_SCENE)
            s_existing["meta"]["module"] = "dock_05"
            _write_json(facts_root / "example/dock_05/dock_tara/dock_tara_01.json", f_existing)
            _write_json(direction_dir / "example/dock_05/dock_tara/dock_tara_01.json", s_existing)

            rc = copy_lines.main(
                [
                    "scan",
                    "--facts-root",
                    str(facts_root),
                    "--direction-dir",
                    str(direction_dir),
                    "--out-dir",
                    str(out_dir),
                    "--catalogue",
                    str(HERE / "catalogue.start.json"),
                ]
            )
            self.assertEqual(rc, 0)

            summary = json.loads((out_dir / "scan_report.json").read_text("utf8"))
            self.assertEqual(summary["counts"]["complete"], 1)
            self.assertEqual(summary["counts"]["partial"], 1)
            self.assertEqual(summary["counts"]["waiting_for_source"], 1)
            self.assertEqual(summary["counts"]["skipped_existing"], 1)

            complete_file = out_dir / "example/dock_02/dock_tara/dock_tara_01.json"
            self.assertTrue(complete_file.is_file())
            self.assertEqual(check(json.loads(complete_file.read_text("utf8")), f_complete, START_CAT)[0], [])

            draft_dir = out_dir / "drafts/example/dock_03/dock_tara/dock_tara_01"
            for fname in ("body.json", "face.json", "camera.json", "copied_draft.json", "copy_report.json"):
                self.assertTrue((draft_dir / fname).is_file())

    def test_by_content_cross_module_spot_remap_and_no_same_as(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            tgt_facts = copy.deepcopy(EXAMPLE_FACTS)
            tgt_facts["meta"]["module"] = "other_planet"
            tgt_facts["meta"]["dlg"] = "other_tara"
            tgt_facts["meta"]["scene"] = "other_tara_01"
            # Completely different spot names (stand-only!) and no same_as anywhere.
            tgt_facts["spots"] = {
                "planet_entry": {"affordances": ["stand"]},
                "planet_rock": {"affordances": ["stand", "prop_surface", "work_surface"]},
                "planet_side": {"affordances": ["stand"]},
            }
            tgt_facts["distances_m"] = {
                "planet_entry|planet_rock": 2.0,
                "planet_entry|planet_side": 2.0,
                "planet_rock|planet_side": 2.0,
            }
            for ln in tgt_facts["lines"]:
                ln.pop("same_as", None)

            src_path = _write_json(root / "src.json", EXAMPLE_SCENE)
            tgt_path = _write_json(root / "tgt.facts.json", tgt_facts)
            out_path = root / "out/other_tara_01.json"

            rc = copy_lines.main(
                [
                    "copy",
                    "--source-scene",
                    str(src_path),
                    "--target-facts",
                    str(tgt_path),
                    "--out",
                    str(out_path),
                    "--catalogue",
                    str(HERE / "catalogue.start.json"),
                    "--by-content",
                ]
            )
            self.assertEqual(rc, 0)
            self.assertTrue(out_path.is_file())
            report = json.loads((out_path.parent / "copy_report.json").read_text("utf8"))
            self.assertEqual(report["copy_status"], "complete")
            self.assertEqual(report["faults"], [])
            self.assertEqual(report["unmapped_spots"], [])
            copied = json.loads(out_path.read_text("utf8"))
            self.assertEqual(check(copied, tgt_facts, START_CAT)[0], [])


if __name__ == "__main__":
    unittest.main()
