"""Tests for page.py using scene.example.json, scene.example.facts.json, and catalogue.start.json.

    python test_page.py
"""
from __future__ import annotations

import copy
import json
import re
import sys
import tempfile
from pathlib import Path

from page import generate_page, main as cli_main, markdown_to_html, parse_log_md

HERE = Path(__file__).parent
EXAMPLE_SCENE = json.loads((HERE / "scene.example.json").read_text("utf8"))
EXAMPLE_FACTS = json.loads((HERE / "scene.example.facts.json").read_text("utf8"))
CATALOGUE_PATH = HERE / "catalogue.start.json"


def test_parse_log_md() -> None:
    sample_log = """
    # Job log
    2026-12-25 14:00:00 START pitches
    2026-12-25 14:03:00 END pitches
    [14:03:00 - 14:09:30] body
    face_and_camera: 6.5 min
    waited 45s for places
    places_wait_s: 15
    ERROR: critic timeout, retried
    """
    parsed = parse_log_md(sample_log)
    assert parsed["steps"]["pitches"] == 3.0
    assert parsed["steps"]["body"] == 6.5
    assert parsed["steps"]["face_and_camera"] == 6.5
    assert parsed["total_min"] == 16.0
    assert parsed["places_wait_min"] == 1.0
    assert parsed["failures"] == 1


def test_markdown_to_html_and_xss_safety() -> None:
    md = """# Kreia

**Rule KREIA-R1.** Never wastes a gesture; keeps *stillness* before `<script>alert(1)</script>`.

> "Apathy is death." — <img src=x onerror=alert(2)>

- Holds hands inside sleeves
- Speaks `quietly` when furious

| State | Voice |
|---|---|
| Calm | Low & measured |

[Bad](javascript:alert(3)) and [Good](https://example.com)
"""
    rendered = markdown_to_html(md)
    assert "<h1>Kreia</h1>" in rendered
    assert "<strong>Rule KREIA-R1.</strong>" in rendered
    assert "<em>stillness</em>" in rendered
    assert "<code>quietly</code>" in rendered
    assert "<blockquote>" in rendered
    assert "<table>" in rendered
    assert "<script>" not in rendered
    assert "<img " not in rendered
    assert "javascript:" not in rendered
    assert "&lt;script&gt;alert(1)&lt;/script&gt;" in rendered
    assert 'href="https://example.com"' in rendered


def test_full_page_generation_all_sections_and_escaping() -> None:
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        scenes_root = root / "kjk-scenes"
        job_dir = scenes_root / "jobs" / "job_001"
        scene_dir = job_dir / "dock_tara_01"
        clips_dir = scenes_root / "clips"
        pages_dir = scenes_root / "pages"
        sheets_dir = scenes_root / "sheets" / "characters"
        videos_dir = scenes_root / "videos"

        for d in (scene_dir, clips_dir, pages_dir, sheets_dir, videos_dir):
            d.mkdir(parents=True)

        # Customize scene & facts to include voice_disagrees + XSS payloads
        scene = copy.deepcopy(EXAMPLE_SCENE)
        scene["idea"] += ' <script>alert("idea")</script>'
        scene["lines"][0]["writer_notes"][0]["voice_disagrees"] = True
        facts = copy.deepcopy(EXAMPLE_FACTS)
        facts["lines"][0]["text"] = 'You took your time. <b>"The clamp"</b> & <script>x</script>'
        facts["lines"][0]["notes"][0]["text"] = 'light, busy <img src=x onerror=alert(9)>'

        (scene_dir / "scene.json").write_text(json.dumps(scene, indent=1), encoding="utf8")
        (scene_dir / "facts.json").write_text(json.dumps(facts, indent=1), encoding="utf8")

        # Silent viewer answers
        viewer = {
            "leads_at_start": "A",
            "leads_at_end": "B",
            "turn": "E2",
            "wants": {"A": "Keep working", "B": "Deliver bad news"},
            "hides": "She already fears the worst <script>v</script>",
            "description": 2,
            "expected_description": 2,
            "picture": "The spanner resting straight on the winch.",
            "bored": "nowhere",
            "too_much": "nowhere",
        }
        (scene_dir / "viewer.json").write_text(json.dumps(viewer, indent=1), encoding="utf8")

        # Job log.md
        (job_dir / "log.md").write_text(
            "2026-12-25 10:00:00 START pitches\n"
            "2026-12-25 10:03:00 END pitches\n"
            "2026-12-25 10:03:00 START body\n"
            "2026-12-25 10:09:00 END body\n"
            "places_wait_s: 30\n",
            encoding="utf8",
        )

        # Dummy audio clips and video file
        (clips_dir / "dock_tara_01.wav").write_bytes(b"RIFF")
        (clips_dir / "dock_tara_02.wav").write_bytes(b"RIFF")
        (clips_dir / "dock_tara_03.wav").write_bytes(b"RIFF")
        video_path = videos_dir / "dock_tara_01_face.mp4"
        video_path.write_bytes(b"\x00\x00\x00\x18ftypmp42")

        # Pilot manifest
        manifest_path = root / "pilot_manifest.json"
        manifest_path.write_text(
            json.dumps(
                {
                    "scenes": [
                        {
                            "title": "Dock Tara (Quiet Confession)",
                            "team": "full",
                            "job": "job_001",
                            "scene_path": str(scene_dir / "scene.json"),
                            "facts_path": str(scene_dir / "facts.json"),
                        }
                    ]
                }
            ),
            encoding="utf8",
        )

        # Benchmark JSON
        bench_path = root / "benchmark.json"
        bench_path.write_text(
            json.dumps(
                {
                    "production_jobs": 1250,
                    "effective_parallel_jobs": 8,
                    "quality": {
                        "first_try_pass_rate": 0.917,
                        "planted_fault_catch_rate": 0.85,
                    },
                }
            ),
            encoding="utf8",
        )

        # Blind compare JSON (4 pairs)
        full_v = copy.deepcopy(EXAMPLE_SCENE)
        full_v["idea"] = "Version with distinct framing around the winch."
        mid_v = copy.deepcopy(EXAMPLE_SCENE)
        mid_v["idea"] = "Version with quieter stillness around the winch."
        blind_path = root / "blind_compare.json"
        blind_path.write_text(
            json.dumps(
                {
                    "seed": 12345,
                    "pairs": [
                        {"id": f"pair_{i}", "title": f"Blind Scene {i}", "facts": str(scene_dir / "facts.json"), "full": full_v, "middle": mid_v}
                        for i in range(1, 5)
                    ],
                }
            ),
            encoding="utf8",
        )

        # 1-job vs 3-job split comparison
        split_path = root / "split_compare.json"
        split_path.write_text(
            json.dumps(
                {
                    "title": "Long Kreia Conversation (66 lines)",
                    "notes": "Comparing the final third of single-job vs 3-part split.",
                    "facts": str(scene_dir / "facts.json"),
                    "one_job": EXAMPLE_SCENE,
                    "three_job": EXAMPLE_SCENE,
                }
            ),
            encoding="utf8",
        )

        # Character sheets & GTA VI review
        kreia_md = sheets_dir / "kreia.md"
        kreia_md.write_text("# Kreia\n\n**KREIA-R1:** Stillness as control.\n", encoding="utf8")
        atton_md = sheets_dir / "atton.md"
        atton_md.write_text("# Atton\n\n**ATTON-R1:** Deflects with motion.\n", encoding="utf8")
        gta_md = root / "gta_review.md"
        gta_md.write_text("# GTA VI Comparison\n\n- Characters shift weight naturally while leaning.\n", encoding="utf8")

        out_html = pages_dir / "pilot.html"
        rc = cli_main(
            [
                "--scenes-root",
                str(scenes_root),
                "--out",
                str(out_html),
                "--pilot-manifest",
                str(manifest_path),
                "--catalogue",
                str(CATALOGUE_PATH),
                "--sheets",
                str(kreia_md),
                str(atton_md),
                "--benchmark",
                str(bench_path),
                "--blind-compare",
                str(blind_path),
                "--split-compare",
                str(split_path),
                "--gta-review",
                str(gta_md),
                "--videos",
                str(video_path),
            ]
        )
        assert rc == 0
        assert out_html.is_file()

        content = out_html.read_text("utf8")

        # 1. No external CDN dependencies in script/link tags
        assert not re.search(r"<link\b[^>]*https?://", content, re.IGNORECASE)
        assert not re.search(r"<script\b[^>]*src=", content, re.IGNORECASE)

        # 2. Overview & benchmark present
        assert "Overview &amp; Benchmark" in content
        assert "1250 jobs" in content
        assert "91.7%" in content  # first-try pass
        assert "85.0%" in content  # planted fault catch
        assert "100.0%" in content  # silent viewer 4/4 accuracy

        # 3. Pilot scene content: two columns, audio, printed script, voice_disagrees, silent viewer, video
        assert "Dock Tara (Quiet Confession)" in content
        assert "<audio controls preload=\"none\" src=\"../clips/dock_tara_01.wav\"></audio>" in content
        assert "VOICE DISAGREES" in content
        assert "The voice disagrees." in content
        assert "Silent Viewer" in content
        assert "4/4" in content
        assert "<video controls preload=\"metadata\" src=\"../videos/dock_tara_01_face.mp4\"></video>" in content

        # 4. Blind comparison: strictly Version A / Version B, NO leakage of full/middle in #sec-blind chrome/attributes!
        blind_match = re.search(r'<section id="sec-blind".*?</section>', content, re.DOTALL)
        assert blind_match is not None
        blind_section = blind_match.group(0)
        assert "Version A" in blind_section
        assert "Version B" in blind_section
        blind_chrome = re.sub(r'<pre class="script-pre">.*?</pre>', "", blind_section, flags=re.DOTALL)
        assert not re.search(r"\b(full|middle)\b", blind_chrome, re.IGNORECASE), (
            f"Blind comparison leaked team label in chrome: {blind_chrome}"
        )
        key_path = out_html.with_name("blind_key.json")
        assert key_path.is_file()
        key_data = json.loads(key_path.read_text("utf8"))
        assert len(key_data["pairs"]) == 4
        for entry in key_data["pairs"]:
            assert {entry["A"], entry["B"]} == {"full", "middle"}

        # 5. Split comparison section
        assert 'id="sec-split"' in content
        assert "1-Job vs 3-Job Split Comparison" in content
        assert "Long Kreia Conversation" in content

        # 6. Catalogue section: 51 base moves + 1 newly invented move (tightens_bolt)
        assert 'id="sec-catalogue"' in content
        assert "tightens_bolt" in content
        assert "badge-new" in content
        assert 'id="cat-search"' in content

        # 7. Character sheets & GTA VI section
        assert 'id="sec-sheets"' in content
        assert "KREIA-R1" in content
        assert "ATTON-R1" in content
        assert 'id="sec-gta"' in content
        assert "Characters shift weight naturally" in content

        # 8. XSS safety across all injected untrusted fields
        assert '<script>alert("idea")</script>' not in content
        assert "<script>x</script>" not in content
        assert "<script>v</script>" not in content
        assert "<img src=x" not in content
        assert '&lt;script&gt;alert(&quot;idea&quot;)&lt;/script&gt;' in content
        assert "&lt;script&gt;x&lt;/script&gt;" in content


def test_minimal_run_without_optional_flags() -> None:
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        (root / "scene.example.json").write_text((HERE / "scene.example.json").read_text("utf8"), encoding="utf8")
        (root / "scene.example.facts.json").write_text((HERE / "scene.example.facts.json").read_text("utf8"), encoding="utf8")
        out_html = root / "out" / "minimal.html"
        res = generate_page(scenes_root=root, out_path=out_html, catalogue_path=CATALOGUE_PATH)
        assert res["scenes_count"] == 1
        assert res["catalogue_count"] == 52  # 51 start + 1 new_move (tightens_bolt)
        assert res["blind_key"] is None
        assert out_html.is_file()


def main() -> int:
    tests = [
        test_parse_log_md,
        test_markdown_to_html_and_xss_safety,
        test_full_page_generation_all_sections_and_escaping,
        test_minimal_run_without_optional_flags,
    ]
    for fn in tests:
        fn()
    print(f"{len(tests)} of {len(tests)} tests passed")
    return 0


if __name__ == "__main__":
    sys.exit(main())
