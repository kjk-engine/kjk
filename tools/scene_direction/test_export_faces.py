"""Tests for export_faces.py using scene.example.json and scene.example.facts.json.

    python test_export_faces.py
"""
from __future__ import annotations

import copy
import json
import sys
import tempfile
from pathlib import Path

from export_faces import anchor_to_word_index, build_line_moods, export_faces, main as cli_main

HERE = Path(__file__).parent
EXAMPLE_SCENE = json.loads((HERE / "scene.example.json").read_text("utf8"))
EXAMPLE_FACTS = json.loads((HERE / "scene.example.facts.json").read_text("utf8"))


def make_line_file(path: Path, fact_line: dict) -> None:
    """Write a realistic lines.py output file with extra metadata to test preservation."""
    payload = {
        "text": fact_line["text"],
        "length": fact_line["duration_s"],
        "sounds": [["SIL", 0.0], ["Y", 0.1], ["UW", 0.2]],
        "words": fact_line["words"],
        "rate": 100,
        "loudness": [-12.4, -4.6, -8.2],
        "pitch": [0.14, 1.56, -0.88],
        "effort": 1.05,
        "lead": 0.6,
        "acting": [],
        "hz": 185.0,
        "level": -16.2,
    }
    path.write_text(json.dumps(payload, indent=1), encoding="utf8")


def test_anchor_conversions() -> None:
    e0_words = EXAMPLE_FACTS["lines"][0]["words"]
    e0_heard = EXAMPLE_SCENE["lines"][0]["heard"]  # h1 at 1.5s
    e3_words = EXAMPLE_FACTS["lines"][3]["words"]
    e3_heard = EXAMPLE_SCENE["lines"][3]["heard"]  # h1 at 3.5s (after last word start 3.09)

    assert anchor_to_word_index("start", e0_words, e0_heard, 3.6) == 0
    assert anchor_to_word_index("end", e0_words, e0_heard, 3.6) == 9
    assert anchor_to_word_index("end", e3_words, e3_heard, 3.8) == 8
    assert anchor_to_word_index(3, e0_words, e0_heard, 3.6) == 3
    # Clamping out-of-range int
    assert anchor_to_word_index(99, e0_words, e0_heard, 3.6) == 9
    assert anchor_to_word_index(-2, e0_words, e0_heard, 3.6) == 0
    # Heard anchor: 1.5s -> first word with start_s >= 1.5 is word 4 ("The", 1.59)
    assert anchor_to_word_index({"heard": "h1"}, e0_words, e0_heard, 3.6) == 4
    # Heard anchor after all words: 3.5s -> last word 8 ("winch", 3.09)
    assert anchor_to_word_index({"heard": "h1"}, e3_words, e3_heard, 3.8) == 8
    # Frac anchor: 0.5 * 3.6 = 1.8s -> nearest word midpoint is word 4 ("The", mid=1.72 vs word 5 mid=2.03)
    assert anchor_to_word_index({"frac": 0.5}, e0_words, e0_heard, 3.6) == 4
    # Frac anchor near start/end
    assert anchor_to_word_index({"frac": 0.0}, e0_words, e0_heard, 3.6) == 0
    assert anchor_to_word_index({"frac": 1.0}, e0_words, e0_heard, 3.6) == 9


def test_filter_dedup_sort_and_omit_stress() -> None:
    e0_words = EXAMPLE_FACTS["lines"][0]["words"]
    line = copy.deepcopy(EXAMPLE_SCENE["lines"][0])
    # Mix of listener cue, out-of-order cues, and colliding anchors on word 0 & word 4
    line["face"] = [
        {"who": "player", "at": 2, "feel": {"surprised": 0.7}},  # non-speaker -> ignored
        {"who": "tara", "at": 4, "feel": {"sad": 0.3}, "nuance": "should be omitted"},
        {"who": "tara", "at": "start", "feel": {"polite": 0.2}, "way": "mocks"},
        {"who": "tara", "at": 0, "feel": {"smirk": 0.4}},  # collides with "start" -> later cue wins
        {"who": "tara", "at": {"heard": "h1"}, "feel": {"angry": 0.5}, "way": "orders"},  # lands on 4 -> later cue wins
    ]
    moods = build_line_moods(line, e0_words, duration_s=3.6)
    assert moods == [
        {"at": 0, "feel": {"smirk": 0.4}},
        {"at": 4, "feel": {"angry": 0.5}, "way": "orders"},
    ], f"unexpected moods: {moods}"
    for m in moods:
        assert "stress" not in m
        assert "nuance" not in m
        assert "who" not in m


def test_export_example_in_place_out_moods_and_pack() -> None:
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        scenes_dir = root / "direction" / "example" / "dock_01" / "dock_tara"
        facts_dir = root / "facts" / "example" / "dock_01" / "dock_tara"
        lines_dir = root / "lines"
        out_moods = root / "moods_out"
        mod_dir = root / "mod_out"

        scenes_dir.mkdir(parents=True)
        facts_dir.mkdir(parents=True)
        lines_dir.mkdir(parents=True)

        # Add an alien non-spoken voiced line to ensure voice_kind != "spoken" is skipped
        scene_copy = copy.deepcopy(EXAMPLE_SCENE)
        alien_line = copy.deepcopy(EXAMPLE_SCENE["lines"][0])
        alien_line["node"] = "E4"
        alien_line["voice"] = "dock_alien_01"
        alien_line["voice_kind"] = "alien"
        scene_copy["lines"].append(alien_line)

        (scenes_dir / "dock_tara_01.json").write_text(json.dumps(scene_copy, indent=1), encoding="utf8")
        (facts_dir / "dock_tara_01.json").write_text(json.dumps(EXAMPLE_FACTS, indent=1), encoding="utf8")

        # Create line files for E0 and E2, intentionally omit E3 to test graceful missing-file handling
        make_line_file(lines_dir / "dock_tara_01.json", EXAMPLE_FACTS["lines"][0])
        make_line_file(lines_dir / "dock_tara_02.json", EXAMPLE_FACTS["lines"][2])

        res = export_faces(
            scene_paths=[root / "direction"],
            facts_root=root / "facts",
            lines_dir=lines_dir,
            out_moods=out_moods,
            pack_dir=mod_dir,
        )

        assert res["scenes_processed"] == 1
        assert res["updated"] == ["dock_tara_01", "dock_tara_02"]
        assert res["missing_line_files"] == ["dock_tara_03"]
        assert res["skipped_lines"] == 2  # E1 (silent) + E4 (alien)
        assert sorted(res["moods_written"]) == ["dock_tara_01", "dock_tara_02", "dock_tara_03"]
        assert res["packed_count"] == 2

        # Verify in-place preservation + exact moods on dock_tara_01
        d1 = json.loads((lines_dir / "dock_tara_01.json").read_text("utf8"))
        assert d1["text"] == EXAMPLE_FACTS["lines"][0]["text"]
        assert d1["effort"] == 1.05
        assert d1["rate"] == 100
        assert d1["hz"] == 185.0
        assert d1["acting"] == []
        assert d1["moods"] == [{"at": 0, "feel": {"polite": 0.2}}]

        # Verify dock_tara_02 moods including `way`
        d2 = json.loads((lines_dir / "dock_tara_02.json").read_text("utf8"))
        assert d2["moods"] == [
            {"at": 0, "feel": {"afraid": 0.3}},
            {"at": 3, "feel": {"angry": 0.25, "afraid": 0.3}, "way": "orders"},
        ]

        # Verify standalone out-moods written even for missing line file dock_tara_03
        m3 = json.loads((out_moods / "dock_tara_03.json").read_text("utf8"))
        assert m3["voice"] == "dock_tara_03"
        assert m3["moods"] == [
            {"at": 0, "feel": {"sad": 0.4}, "way": "confides"},
            {"at": 8, "feel": {"sad": 0.3}},
        ]

        # Verify pack.py output (.kjkline files)
        k1 = json.loads((mod_dir / "lines" / "dock_tara_01.kjkline").read_text("utf8"))
        k2 = json.loads((mod_dir / "lines" / "dock_tara_02.kjkline").read_text("utf8"))
        assert k1["moods"] == [{"at": 0, "feel": {"polite": 0.2}}]
        assert k1["loudness"] == [-12, -5, -8]
        assert k1["pitch"] == [0.1, 1.6, -0.9]
        assert "hz" not in k1  # stripped by pack.py
        assert k2["moods"][1]["way"] == "orders"


def test_cli_single_scene_with_sibling_facts() -> None:
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        lines_dir = root / "lines"
        lines_dir.mkdir()
        for idx in (0, 2, 3):
            fl = EXAMPLE_FACTS["lines"][idx]
            make_line_file(lines_dir / f"{fl['voice']}.json", fl)

        rc = cli_main(
            [
                "--scenes",
                str(HERE / "scene.example.json"),
                "--facts-root",
                str(HERE),
                "--lines-dir",
                str(lines_dir),
            ]
        )
        assert rc == 0
        d3 = json.loads((lines_dir / "dock_tara_03.json").read_text("utf8"))
        assert d3["moods"] == [
            {"at": 0, "feel": {"sad": 0.4}, "way": "confides"},
            {"at": 8, "feel": {"sad": 0.3}},
        ]


def main() -> int:
    tests = [
        test_anchor_conversions,
        test_filter_dedup_sort_and_omit_stress,
        test_export_example_in_place_out_moods_and_pack,
        test_cli_single_scene_with_sibling_facts,
    ]
    for fn in tests:
        fn()
    print(f"{len(tests)} of {len(tests)} tests passed")
    return 0


if __name__ == "__main__":
    sys.exit(main())
