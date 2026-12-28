"""Tests for merge_moves.py using scene.example.json, scene.example.facts.json, and catalogue.start.json.

    python test_merge_moves.py
"""

from __future__ import annotations

import copy
import json
import sys
import tempfile
import unittest
from pathlib import Path

from check_scene import check
import merge_moves

HERE = Path(__file__).parent
EXAMPLE_SCENE = json.loads((HERE / "scene.example.json").read_text("utf8"))
EXAMPLE_FACTS = json.loads((HERE / "scene.example.facts.json").read_text("utf8"))
START_CAT = json.loads((HERE / "catalogue.start.json").read_text("utf8"))


def _write_json(path: Path, data: dict) -> Path:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps(data, ensure_ascii=False, indent=1) + "\n", "utf8")
    return path


def _make_gesture(name: str, does: str, **overrides) -> dict:
    move = {
        "name": name,
        "does": does,
        "kind": "gesture",
        "layers": ["head"],
        "loops": False,
        "paired": False,
        "contact": "none",
        "timing": {"prepare_s": 0.1, "peak_s": 0.25, "hold_s": [0, 0.2], "settle_s": 0.25},
        "requires": {},
        "fits": ["humanoid", "droid_biped"],
        "params": ["size", "quality"],
        "interruptible": "blend_out",
        "stand_in": "nodyes",
    }
    move.update(overrides)
    return move


def _make_activity(name: str, does: str, **overrides) -> dict:
    move = {
        "name": name,
        "does": does,
        "kind": "activity",
        "layers": ["legs", "hips", "torso"],
        "loops": True,
        "paired": False,
        "contact": "none",
        "timing": {"prepare_s": 0.3, "peak_s": 1.0, "hold_s": [0, 0], "settle_s": 0.3},
        "requires": {"postures": ["stand"]},
        "fits": ["humanoid", "droid_biped"],
        "params": ["size", "quality"],
        "interruptible": "blend_out",
        "stand_in": "pause1",
    }
    move.update(overrides)
    return move


def _clone_scene_and_facts(scene_name: str, module: str = "dock_01"):
    scene = copy.deepcopy(EXAMPLE_SCENE)
    facts = copy.deepcopy(EXAMPLE_FACTS)
    for doc in (scene, facts):
        doc["meta"]["module"] = module
        doc["meta"]["scene"] = scene_name
    return scene, facts


class TestMergeMoves(unittest.TestCase):
    def test_collect_example_scene_usage_and_proposals(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            scenes_dir = root / "scenes"
            _write_json(scenes_dir / "example/dock_01/dock_tara/dock_tara_01.json", EXAMPLE_SCENE)
            # Non-scene JSON should be ignored cleanly.
            _write_json(scenes_dir / "example/dock_01/dock_tara/dock_tara_01.facts.json", EXAMPLE_FACTS)

            proposals = merge_moves.collect(scenes_dir, START_CAT)
            self.assertEqual(proposals["scenes_scanned"], 1)
            self.assertEqual(proposals["total_acted_lines"], 4)
            self.assertEqual(proposals["conflicts"], {})

            self.assertEqual(len(proposals["proposals"]), 1)
            p = proposals["proposals"][0]
            self.assertEqual(p["name"], "tightens_bolt")
            self.assertEqual(p["original_name"], "tightens_bolt")
            self.assertFalse(p["conflict"])
            self.assertEqual(p["line_count"], 1)
            self.assertEqual(p["by_character"], {"tara": 1})
            self.assertEqual(p["scenes"], ["example/dock_01/dock_tara/dock_tara_01.json"])

            # Verify catalogue move usage counts and character breakdowns.
            self.assertEqual(proposals["usage"]["stand_idle"]["line_count"], 2)
            self.assertEqual(proposals["usage"]["stand_idle"]["by_character"], {"player": 2})
            self.assertEqual(proposals["usage"]["stand_tense"]["line_count"], 2)
            self.assertEqual(proposals["usage"]["stand_tense"]["by_character"], {"tara": 2})
            self.assertEqual(proposals["usage"]["walks_to"]["line_count"], 1)
            self.assertEqual(proposals["usage"]["walks_to"]["by_character"], {"player": 1})
            self.assertEqual(proposals["usage"]["nods"]["line_count"], 1)
            self.assertTrue(len(proposals["overused_moves"]) > 0)
            self.assertEqual(proposals["overused_moves"][0]["line_count"], 2)

    def test_collect_conflicting_names_assigns_numbered_suffixes(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            scenes_dir = root / "scenes"

            s1, _ = _clone_scene_and_facts("dock_a")
            s1["new_moves"].append(_make_gesture("checks_collar", "Tugs the collar lightly with two fingers."))
            s1["lines"][0]["actions"].append(
                {"who": "tara", "move": "checks_collar", "lands_on": 2, "size": 0.2, "why": "Habit."}
            )

            s2, _ = _clone_scene_and_facts("dock_b")
            s2["new_moves"].append(_make_gesture("checks_collar", "Runs a thumb around the inside of the neckband."))
            s2["lines"][0]["actions"].append(
                {"who": "tara", "move": "checks_collar", "lands_on": 2, "size": 0.2, "why": "Heat."}
            )

            s3, _ = _clone_scene_and_facts("dock_c")
            s3["new_moves"].append(_make_gesture("checks_collar", "Straightens the lapels with both hands."))
            s3["lines"][0]["actions"].append(
                {"who": "tara", "move": "checks_collar", "lands_on": 2, "size": 0.2, "why": "Formal."}
            )

            # Same description as s2 (different spacing) should group with checks_collar_2.
            s4, _ = _clone_scene_and_facts("dock_d")
            s4["new_moves"].append(
                _make_gesture("checks_collar", "  Runs a thumb   around the inside of the neckband. ")
            )
            s4["lines"][0]["actions"].append(
                {"who": "tara", "move": "checks_collar", "lands_on": 2, "size": 0.2, "why": "Nervous."}
            )

            _write_json(scenes_dir / "s1.json", s1)
            _write_json(scenes_dir / "s2.json", s2)
            _write_json(scenes_dir / "s3.json", s3)
            _write_json(scenes_dir / "s4.json", s4)

            proposals = merge_moves.collect(scenes_dir, START_CAT)
            self.assertIn("checks_collar", proposals["conflicts"])
            self.assertEqual(
                proposals["conflicts"]["checks_collar"],
                ["checks_collar", "checks_collar_2", "checks_collar_3"],
            )
            by_name = {p["name"]: p for p in proposals["proposals"]}
            self.assertEqual(by_name["checks_collar"]["scenes"], ["s1.json"])
            self.assertEqual(by_name["checks_collar_2"]["scenes"], ["s2.json", "s4.json"])
            self.assertEqual(by_name["checks_collar_2"]["line_count"], 2)
            self.assertEqual(by_name["checks_collar_3"]["scenes"], ["s3.json"])
            # Identical tightens_bolt across all 4 scenes should NOT conflict.
            self.assertNotIn("tightens_bolt", proposals["conflicts"])
            self.assertFalse(by_name["tightens_bolt"]["conflict"])
            self.assertEqual(len(by_name["tightens_bolt"]["scenes"]), 4)

    def test_apply_add_improve_sort_and_clean_catalogue(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            scenes_dir = root / "scenes"
            facts_root = root / "facts"
            cat_path = _write_json(root / "catalogue.json", START_CAT)
            scene_path = _write_json(scenes_dir / "example/dock_01/dock_tara/dock_tara_01.json", EXAMPLE_SCENE)
            _write_json(facts_root / "example/dock_01/dock_tara/dock_tara_01.json", EXAMPLE_FACTS)

            proposals = merge_moves.collect(scenes_dir, START_CAT)
            extra_move = _make_gesture("dips_head", "Lowers the brow slightly in quiet acknowledgement.")
            patch = {
                "add": ["tightens_bolt", extra_move],
                "join": [],
                "improve": [{"name": "leans_on", "does": "Rests shoulder or hip lightly against a solid edge."}],
            }

            res = merge_moves.apply_patch(
                patch=patch,
                catalogue=START_CAT,
                scenes_dir=scenes_dir,
                facts_root=facts_root,
                proposals=proposals,
                catalogue_out=cat_path,
            )
            self.assertEqual(res["faults"], {})
            self.assertTrue(res["wrote_files"])
            self.assertEqual(res["version"], "v1")

            new_cat = json.loads(cat_path.read_text("utf8"))
            self.assertEqual(set(new_cat.keys()), {"version", "aliases", "moves"})
            self.assertEqual(new_cat["version"], "v1")
            move_names = [m["name"] for m in new_cat["moves"]]
            self.assertIn("tightens_bolt", move_names)
            self.assertIn("dips_head", move_names)
            # Top used moves (stand_idle, stand_tense with count 2) must come before count-1 and count-0 moves.
            self.assertEqual(move_names[:2], ["stand_idle", "stand_tense"])
            # Improved description took effect.
            leans = next(m for m in new_cat["moves"] if m["name"] == "leans_on")
            self.assertEqual(leans["does"], "Rests shoulder or hip lightly against a solid edge.")
            # Usage file written separately.
            usage_path = root / "catalogue.usage.json"
            self.assertTrue(usage_path.is_file())
            usage_doc = json.loads(usage_path.read_text("utf8"))
            self.assertEqual(usage_doc["moves"][0]["name"], "stand_idle")
            self.assertEqual(usage_doc["moves"][0]["line_count"], 2)

            # Updated scene has empty new_moves, updated catalogue_version, and passes check_scene.
            updated_scene = json.loads(scene_path.read_text("utf8"))
            self.assertEqual(updated_scene["new_moves"], [])
            self.assertEqual(updated_scene["meta"]["catalogue_version"], "v1")
            faults, _ = check(updated_scene, EXAMPLE_FACTS, new_cat)
            self.assertEqual(faults, [])

    def test_apply_renames_every_move_location(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            scenes_dir = root / "scenes"
            facts_root = root / "facts"
            cat_path = _write_json(root / "catalogue.json", START_CAT)

            scene, facts = _clone_scene_and_facts("dock_all_locs")
            facts["lines"][3]["may_reset"] = True

            # Propose custom moves covering all 10 locations.
            custom_act = _make_activity("old_begins_act", "Working at a clamp.", requires={"postures": ["bent_over"]})
            custom_reset_act = _make_activity("old_reset_act", "Resting posture loop.")
            custom_action = _make_gesture("old_action_move", "Small chin dip.")
            custom_state_act = _make_activity("old_state_act", "Calm standing loop.")
            custom_wait_base = _make_activity("old_wait_base", "Tense standing loop.")
            custom_wait_fidget = _make_gesture("old_wait_fidget", "Tiny head tilt.")
            custom_var_act = _make_gesture("old_var_move", "Small variant nod.")
            custom_var_state_act = _make_activity("old_var_state_act", "Variant standing loop.")
            custom_var_wait_base = _make_activity("old_var_wait_base", "Variant wait loop.")
            custom_var_wait_fidget = _make_gesture("old_var_wait_fidget", "Variant fidget.")
            scene["new_moves"].extend(
                [
                    custom_act,
                    custom_reset_act,
                    custom_action,
                    custom_state_act,
                    custom_wait_base,
                    custom_wait_fidget,
                    custom_var_act,
                    custom_var_state_act,
                    custom_var_wait_base,
                    custom_var_wait_fidget,
                ]
            )

            # 1. cast.*.begins.activity
            scene["cast"]["tara"]["begins"]["activity"] = "old_begins_act"
            # 2. lines.*.actions.*.move
            scene["lines"][0]["actions"].append(
                {"id": "a0", "who": "tara", "move": "old_action_move", "lands_on": 2, "size": 0.2, "why": "Habit."}
            )
            # 3. lines.*.actions.*.state.activity (rises_from_work is commit_state)
            scene["lines"][2]["actions"][1]["state"]["activity"] = "old_state_act"
            # 4 & 5. lines.*.waits.*.base & fidget.move
            scene["lines"][2]["waits"]["tara"]["base"] = "old_wait_base"
            scene["lines"][2]["waits"]["tara"]["fidget"] = {"move": "old_wait_fidget", "every_s": [3.0, 6.0]}
            # 6. lines.*.resets.*.activity (needs cut at start)
            scene["lines"][3]["camera"][0] = {
                "at": "start",
                "mode": "cut",
                "shot": "medium",
                "on": {"kind": "actor", "id": "tara"},
                "why": "Reset.",
            }
            scene["lines"][3]["resets"] = {
                "tara": {
                    "spot": "winch",
                    "posture": "stand",
                    "faces": {"kind": "actor", "id": "player"},
                    "holds": {},
                    "activity": "old_reset_act",
                }
            }
            # 7, 8, 9, 10. lines.*.variants.*.override.{add_actions.*.move, add_actions.*.state.activity, waits.*.base, waits.*.fidget.move}
            scene["lines"][3]["variants"][0]["override"]["add_actions"] = [
                {"id": "v_nod", "who": "tara", "move": "old_var_move", "lands_on": 1, "size": 0.15, "why": "Short."},
                {
                    "id": "v_turn",
                    "who": "tara",
                    "move": "turns_to",
                    "from": 3,
                    "to": 5,
                    "size": 0.3,
                    "target": {"kind": "actor", "id": "player"},
                    "state": {"activity": "old_var_state_act"},
                    "why": "Faces visitor.",
                },
            ]
            scene["lines"][3]["variants"][0]["override"]["waits"] = {
                "tara": {
                    "base": "old_var_wait_base",
                    "fidget": {"move": "old_var_wait_fidget", "every_s": [4.0, 8.0]},
                    "looks": [{"kind": "actor", "id": "player", "part": "face"}],
                }
            }

            # Verify pre-patch scene passes check_scene!
            pre_faults, _ = check(scene, facts, START_CAT)
            self.assertEqual(pre_faults, [])

            scene_path = _write_json(scenes_dir / "dock_all_locs.json", scene)
            _write_json(facts_root / "dock_all_locs.facts.json", facts)

            proposals = merge_moves.collect(scenes_dir, START_CAT)
            patch = {
                "add": ["tightens_bolt"],
                "join": [
                    {"old": "old_begins_act", "into": "tightens_bolt"},
                    {"old": "old_reset_act", "into": "stand_idle"},
                    {"old": "old_action_move", "into": "nods"},
                    {"old": "old_state_act", "into": "stand_idle"},
                    {"old": "old_wait_base", "into": "stand_tense"},
                    {"old": "old_wait_fidget", "into": "tilts_head"},
                    {"old": "old_var_move", "into": "nods"},
                    {"old": "old_var_state_act", "into": "stand_tense"},
                    {"old": "old_var_wait_base", "into": "stand_straight"},
                    {"old": "old_var_wait_fidget", "into": "lowers_chin"},
                ],
                "improve": [],
            }
            res = merge_moves.apply_patch(
                patch=patch,
                catalogue=START_CAT,
                scenes_dir=scenes_dir,
                facts_root=facts_root,
                proposals=proposals,
                version="v2",
                catalogue_out=cat_path,
            )
            self.assertEqual(res["faults"], {})
            self.assertTrue(res["wrote_files"])

            updated = json.loads(scene_path.read_text("utf8"))
            self.assertEqual(updated["cast"]["tara"]["begins"]["activity"], "tightens_bolt")
            self.assertEqual(updated["lines"][0]["actions"][0]["move"], "nods")
            self.assertEqual(updated["lines"][2]["actions"][1]["state"]["activity"], "stand_idle")
            self.assertEqual(updated["lines"][2]["waits"]["tara"]["base"], "stand_tense")
            self.assertEqual(updated["lines"][2]["waits"]["tara"]["fidget"]["move"], "tilts_head")
            self.assertEqual(updated["lines"][3]["resets"]["tara"]["activity"], "stand_idle")
            ov = updated["lines"][3]["variants"][0]["override"]
            self.assertEqual(ov["add_actions"][0]["move"], "nods")
            self.assertEqual(ov["add_actions"][1]["state"]["activity"], "stand_tense")
            self.assertEqual(ov["waits"]["tara"]["base"], "stand_straight")
            self.assertEqual(ov["waits"]["tara"]["fidget"]["move"], "lowers_chin")
            self.assertEqual(updated["new_moves"], [])

            new_cat = json.loads(cat_path.read_text("utf8"))
            self.assertEqual(check(updated, facts, new_cat)[0], [])

    def test_apply_conflict_variants_keep_separate_and_unpatched_isolation(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            scenes_dir = root / "scenes"
            facts_root = root / "facts"
            cat_path = _write_json(root / "catalogue.json", START_CAT)

            s1, f1 = _clone_scene_and_facts("dock_c1")
            s1["new_moves"].append(_make_gesture("taps_bolt", "Taps once with index finger."))
            s1["lines"][0]["actions"].append(
                {"who": "tara", "move": "taps_bolt", "lands_on": 2, "size": 0.2, "why": "Checks fit."}
            )
            s2, f2 = _clone_scene_and_facts("dock_c2")
            s2["new_moves"].append(_make_gesture("taps_bolt", "Raps twice with knuckles."))
            s2["lines"][0]["actions"].append(
                {"who": "tara", "move": "taps_bolt", "lands_on": 2, "size": 0.2, "why": "Tests sound."}
            )

            p1 = _write_json(scenes_dir / "dock_c1.json", s1)
            p2 = _write_json(scenes_dir / "dock_c2.json", s2)
            _write_json(facts_root / "dock_c1.facts.json", f1)
            _write_json(facts_root / "dock_c2.facts.json", f2)

            proposals = merge_moves.collect(scenes_dir, START_CAT)
            # Keep both separate!
            patch = {"add": ["tightens_bolt", "taps_bolt", "taps_bolt_2"], "join": [], "improve": []}
            res = merge_moves.apply_patch(
                patch=patch,
                catalogue=START_CAT,
                scenes_dir=scenes_dir,
                facts_root=facts_root,
                proposals=proposals,
                catalogue_out=cat_path,
            )
            self.assertEqual(res["faults"], {})
            u1 = json.loads(p1.read_text("utf8"))
            u2 = json.loads(p2.read_text("utf8"))
            self.assertEqual(u1["lines"][0]["actions"][0]["move"], "taps_bolt")
            self.assertEqual(u2["lines"][0]["actions"][0]["move"], "taps_bolt_2")
            self.assertEqual(u1["new_moves"], [])
            self.assertEqual(u2["new_moves"], [])

    def test_apply_unpatched_conflict_variant_not_clobbered(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            scenes_dir = root / "scenes"
            facts_root = root / "facts"
            cat_path = _write_json(root / "catalogue.json", START_CAT)

            s1, f1 = _clone_scene_and_facts("dock_u1")
            s1["new_moves"].append(_make_gesture("taps_bolt", "Taps once with index finger."))
            s1["lines"][0]["actions"].append(
                {"who": "tara", "move": "taps_bolt", "lands_on": 2, "size": 0.2, "why": "Checks fit."}
            )
            s2, f2 = _clone_scene_and_facts("dock_u2")
            s2["new_moves"].append(_make_gesture("taps_bolt", "Raps twice with knuckles."))
            s2["lines"][0]["actions"].append(
                {"who": "tara", "move": "taps_bolt", "lands_on": 2, "size": 0.2, "why": "Tests sound."}
            )
            p1 = _write_json(scenes_dir / "dock_u1.json", s1)
            p2 = _write_json(scenes_dir / "dock_u2.json", s2)
            _write_json(facts_root / "dock_u1.facts.json", f1)
            _write_json(facts_root / "dock_u2.facts.json", f2)

            proposals = merge_moves.collect(scenes_dir, START_CAT)
            # Only join taps_bolt -> nods; leave taps_bolt_2 untouched.
            patch = {"add": [], "join": [{"old": "taps_bolt", "into": "nods"}], "improve": []}
            res = merge_moves.apply_patch(
                patch=patch,
                catalogue=START_CAT,
                scenes_dir=scenes_dir,
                facts_root=facts_root,
                proposals=proposals,
                catalogue_out=cat_path,
            )
            self.assertEqual(res["faults"], {})
            u1 = json.loads(p1.read_text("utf8"))
            u2 = json.loads(p2.read_text("utf8"))
            self.assertEqual(u1["lines"][0]["actions"][0]["move"], "nods")
            # Scene 2's distinct variant must NOT be overwritten to nods!
            self.assertEqual(u2["lines"][0]["actions"][0]["move"], "taps_bolt")
            self.assertEqual([m["name"] for m in u2["new_moves"]], ["tightens_bolt", "taps_bolt"])

    def test_transitive_aliases_cycle_and_duplicate_rejection(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            scenes_dir = root / "scenes"
            facts_root = root / "facts"
            _write_json(scenes_dir / "dock_tara_01.json", EXAMPLE_SCENE)
            _write_json(facts_root / "dock_tara_01.facts.json", EXAMPLE_FACTS)

            cat = copy.deepcopy(START_CAT)
            cat["aliases"] = {"legacy_nod": "nods"}
            nods_once = _make_gesture("nods_once", "Lowers the chin once cleanly.")
            cat_path = _write_json(root / "catalogue.json", cat)

            patch = {
                "add": [nods_once],
                "join": [
                    {"old": "nods", "into": "nods_once"},
                    {"old": "tiny_nod", "into": "legacy_nod"},
                ],
                "improve": [],
            }
            res = merge_moves.apply_patch(
                patch=patch,
                catalogue=cat,
                scenes_dir=scenes_dir,
                facts_root=facts_root,
                catalogue_out=cat_path,
            )
            self.assertEqual(res["faults"], {})
            new_cat = json.loads(cat_path.read_text("utf8"))
            self.assertEqual(new_cat["aliases"]["legacy_nod"], "nods_once")
            self.assertEqual(new_cat["aliases"]["nods"], "nods_once")
            self.assertEqual(new_cat["aliases"]["tiny_nod"], "nods_once")
            self.assertNotIn("nods", {m["name"] for m in new_cat["moves"]})
            self.assertIn("nods_once", {m["name"] for m in new_cat["moves"]})

            # Cycle must raise MergeError.
            with self.assertRaises(merge_moves.MergeError):
                merge_moves.apply_patch(
                    patch={"join": [{"old": "nods", "into": "shrugs"}, {"old": "shrugs", "into": "nods"}]},
                    catalogue=START_CAT,
                    scenes_dir=scenes_dir,
                    facts_root=facts_root,
                )

            # Duplicate add must raise MergeError.
            with self.assertRaises(merge_moves.MergeError):
                merge_moves.apply_patch(
                    patch={"add": [_make_gesture("nods", "Duplicate move.")]},
                    catalogue=START_CAT,
                    scenes_dir=scenes_dir,
                    facts_root=facts_root,
                )

    def test_atomic_rollback_on_check_scene_failure_and_dry_run(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            scenes_dir = root / "scenes"
            facts_root = root / "facts"
            cat_path = _write_json(root / "catalogue.json", START_CAT)

            s_good, f_good = _clone_scene_and_facts("dock_good")
            s_good["new_moves"].append(_make_gesture("good_nod", "Small polite dip."))
            s_good["lines"][0]["actions"].append(
                {"who": "tara", "move": "good_nod", "lands_on": 2, "size": 0.2, "why": "Polite."}
            )
            s_bad, f_bad = _clone_scene_and_facts("dock_bad")

            p_good = _write_json(scenes_dir / "dock_good.json", s_good)
            p_bad = _write_json(scenes_dir / "dock_bad.json", s_bad)
            _write_json(facts_root / "dock_good.facts.json", f_good)
            _write_json(facts_root / "dock_bad.facts.json", f_bad)

            orig_cat_text = cat_path.read_text("utf8")
            orig_good_text = p_good.read_text("utf8")
            orig_bad_text = p_bad.read_text("utf8")

            # Joining looping activity `tightens_bolt` into non-looping `nods` causes check_scene fault!
            bad_patch = {
                "add": [],
                "join": [
                    {"old": "good_nod", "into": "nods"},
                    {"old": "tightens_bolt", "into": "nods"},
                ],
                "improve": [],
            }
            res = merge_moves.apply_patch(
                patch=bad_patch,
                catalogue=START_CAT,
                scenes_dir=scenes_dir,
                facts_root=facts_root,
                catalogue_out=cat_path,
            )
            self.assertTrue(res["faults"])
            self.assertFalse(res["wrote_files"])
            # Nothing on disk was modified!
            self.assertEqual(cat_path.read_text("utf8"), orig_cat_text)
            self.assertEqual(p_good.read_text("utf8"), orig_good_text)
            self.assertEqual(p_bad.read_text("utf8"), orig_bad_text)

            # Dry-run on a valid patch also writes nothing.
            proposals = merge_moves.collect(scenes_dir, START_CAT)
            good_patch = {"add": ["tightens_bolt"], "join": [{"old": "good_nod", "into": "nods"}], "improve": []}
            dry_res = merge_moves.apply_patch(
                patch=good_patch,
                catalogue=START_CAT,
                scenes_dir=scenes_dir,
                facts_root=facts_root,
                proposals=proposals,
                dry_run=True,
                catalogue_out=cat_path,
            )
            self.assertEqual(dry_res["faults"], {})
            self.assertFalse(dry_res["wrote_files"])
            self.assertEqual(cat_path.read_text("utf8"), orig_cat_text)
            self.assertEqual(p_good.read_text("utf8"), orig_good_text)

    def test_cli_collect_and_apply_end_to_end(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            scenes_dir = root / "scenes"
            facts_root = root / "facts"
            cat_path = _write_json(root / "catalogue.json", START_CAT)
            prop_path = root / "proposals.json"
            patch_path = _write_json(root / "patch.json", {"add": ["tightens_bolt"], "join": [], "improve": []})

            _write_json(scenes_dir / "example/dock_01/dock_tara/dock_tara_01.json", EXAMPLE_SCENE)
            _write_json(facts_root / "example/dock_01/dock_tara/dock_tara_01.json", EXAMPLE_FACTS)

            rc1 = merge_moves.main(
                [
                    "collect",
                    "--scenes-dir",
                    str(scenes_dir),
                    "--catalogue",
                    str(cat_path),
                    "--out",
                    str(prop_path),
                ]
            )
            self.assertEqual(rc1, 0)
            self.assertTrue(prop_path.is_file())

            rc2 = merge_moves.main(
                [
                    "apply",
                    "--patch",
                    str(patch_path),
                    "--proposals",
                    str(prop_path),
                    "--catalogue",
                    str(cat_path),
                    "--scenes-dir",
                    str(scenes_dir),
                    "--facts-root",
                    str(facts_root),
                ]
            )
            self.assertEqual(rc2, 0)
            updated_cat = json.loads(cat_path.read_text("utf8"))
            self.assertEqual(updated_cat["version"], "v1")
            self.assertIn("tightens_bolt", {m["name"] for m in updated_cat["moves"]})


if __name__ == "__main__":
    unittest.main()
