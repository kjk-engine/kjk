"""Generates a self-contained local HTML review page for Step 4 pilot review.

    python page.py --scenes-root DIR --out HTML_PATH \
        [--pilot-manifest JSON] [--catalogue CAT.json] [--sheets PATH ...] \
        [--benchmark JSON] [--blind-compare JSON] [--split-compare JSON] \
        [--gta-review MD] [--videos PATH ...]

No external CDN dependencies: all CSS and vanilla JS are embedded inline.
All untrusted text (dialogue, writer notes, scripts, markdown) is escaped with `html.escape`.
"""
from __future__ import annotations

import argparse
import html
import json
import os
import random
import re
import secrets
import sys
from collections import Counter
from datetime import datetime
from pathlib import Path
from typing import Any
from urllib.parse import quote

try:
    from show_scene import Script
except ImportError:
    from .show_scene import Script  # type: ignore[no-redef]

try:
    import viewer as viewer_mod
except ImportError:
    viewer_mod = None  # type: ignore[assignment]


SKIP_SCENE_NAMES = {
    "facts.json",
    "heard.json",
    "words.json",
    "body.json",
    "face.json",
    "camera.json",
    "viewer.json",
    "viewer_score.json",
    "listen.json",
    "place.json",
    "limits.json",
    "catalogue.json",
    "catalogue.start.json",
    "scene.schema.json",
    "blind_key.json",
}


def esc(text: Any) -> str:
    """Safely HTML-escape any value."""
    return html.escape("" if text is None else str(text), quote=True)


def slugify(text: str) -> str:
    slug = re.sub(r"[^a-zA-Z0-9_-]+", "-", text.strip()).strip("-").lower()
    return slug or "item"


def rel_media_url(target: Path, html_dir: Path) -> str:
    """Build a relative URL from `html_dir` to `target`, falling back to file:// URI."""
    try:
        rel = os.path.relpath(target.expanduser().resolve(), html_dir.expanduser().resolve())
        posix = Path(rel).as_posix()
        return quote(posix, safe="/:._-~")
    except ValueError:
        return target.expanduser().resolve().as_uri()


def is_scene_dict(data: Any) -> bool:
    return (
        isinstance(data, dict)
        and isinstance(data.get("meta"), dict)
        and isinstance(data.get("lines"), list)
        and "cast" in data
    )


def synthesize_facts(scene: dict[str, Any]) -> dict[str, Any]:
    """Build a minimal facts structure if a scene has no matching facts.json."""
    lines = []
    for line in scene.get("lines", []):
        n_words = int(line.get("words") or 0)
        dur = float(line.get("duration_s") or 0.0)
        step = dur / max(1, n_words)
        words = [[f"w{i}", round(i * step, 2), round((i + 1) * step, 2)] for i in range(n_words)]
        notes = [
            {"id": wn["id"], "kind": wn.get("kind", "acting"), "text": ""}
            for wn in line.get("writer_notes", [])
        ]
        lines.append(
            {
                "node": line["node"],
                "voice": line.get("voice"),
                "voice_kind": line.get("voice_kind", "silent"),
                "speaker": line.get("speaker", ""),
                "duration_s": dur,
                "comes_from": line.get("comes_from", []),
                "can_wait": line.get("can_wait", False),
                "text": "",
                "words": words,
                "notes": notes,
            }
        )
    return {"meta": scene.get("meta", {}), "lines": lines}


def find_facts_for_scene(scene_path: Path, scene: dict[str, Any], scenes_root: Path) -> dict[str, Any]:
    """Locate and load facts.json for a scene, or synthesize a fallback."""
    meta = scene.get("meta", {})
    game = meta.get("game", "")
    module = meta.get("module", "")
    dlg = meta.get("dlg", "")
    scene_name = meta.get("scene", scene_path.stem)

    candidates = [
        scene_path.with_name("facts.json"),
        scene_path.with_suffix(".facts.json"),
        scene_path.with_name(f"{scene_name}.facts.json"),
    ]
    if game and module and dlg and scene_name:
        candidates.append(scenes_root / "facts" / game / module / dlg / f"{scene_name}.json")
        candidates.append(scenes_root / "facts" / game / module / dlg / f"{scene_name}.facts.json")
    candidates.append(scenes_root / "facts" / f"{scene_name}.facts.json")
    candidates.append(scenes_root / "facts" / f"{scene_name}.json")
    candidates.append(scenes_root / f"{scene_path.stem}.facts.json")

    for cand in candidates:
        if cand.is_file():
            try:
                return json.loads(cand.read_text(encoding="utf8"))
            except (OSError, json.JSONDecodeError):
                pass
    return synthesize_facts(scene)


def resolve_audio_path(voice: str, scene_path: Path, scenes_root: Path, clips_dir: Path | None) -> Path:
    """Resolve the path to a line's audio clip (preferring existing file, else expected clips/<voice>.wav)."""
    search_dirs: list[Path] = []
    if clips_dir is not None:
        search_dirs.append(clips_dir)
    search_dirs.extend(
        [
            scenes_root / "clips",
            scene_path.parent / "clips",
            scene_path.parent.parent / "clips",
        ]
    )
    for folder in search_dirs:
        for ext in (".wav", ".mp3", ".ogg"):
            for name in (voice, voice.lower()):
                cand = folder / f"{name}{ext}"
                if cand.is_file():
                    return cand
    base = clips_dir if clips_dir is not None else (scenes_root / "clips")
    return base / f"{voice}.wav"


# ---------------------------------------------------------------------------
# Pure-Python safe Markdown-to-HTML renderer
# ---------------------------------------------------------------------------

def _inline_md(text: str) -> str:
    """Escape HTML and convert inline Markdown (code, bold, italic, links)."""
    # Protect inline code spans first so markers inside code are untouched.
    code_spans: list[str] = []

    def _stash_code(match: re.Match[str]) -> str:
        idx = len(code_spans)
        code_spans.append(f"<code>{match.group(1)}</code>")
        return f"\x00CODE{idx}\x00"

    escaped = esc(text)
    escaped = re.sub(r"`([^`]+)`", _stash_code, escaped)

    # Links [label](url) - allow only safe schemes or relative links
    def _link(match: re.Match[str]) -> str:
        label, href = match.group(1), match.group(2).strip()
        lower = href.lower()
        if lower.startswith(("http://", "https://", "mailto:", "/", "./", "../", "#")):
            return f'<a href="{href}" target="_blank" rel="noopener noreferrer">{label}</a>'
        return label

    escaped = re.sub(r"\[([^\]]+)\]\(([^)]+)\)", _link, escaped)
    escaped = re.sub(r"\*\*([^*]+)\*\*", r"<strong>\1</strong>", escaped)
    escaped = re.sub(r"__([^_]+)__", r"<strong>\1</strong>", escaped)
    escaped = re.sub(r"(?<!\*)\*([^*]+)\*(?!\*)", r"<em>\1</em>", escaped)
    escaped = re.sub(r"(?<!_)_([^_]+)_(?!_)", r"<em>\1</em>", escaped)

    for idx, snippet in enumerate(code_spans):
        escaped = escaped.replace(f"\x00CODE{idx}\x00", snippet)
    return escaped


def _is_table_sep(line: str) -> bool:
    stripped = line.strip()
    if "|" not in stripped:
        return False
    cells = [c.strip() for c in stripped.strip("|").split("|")]
    return bool(cells) and all(re.fullmatch(r":?-{3,}:?", c) for c in cells)


def _split_table_row(line: str) -> list[str]:
    return [c.strip() for c in line.strip().strip("|").split("|")]


def markdown_to_html(md_text: str) -> str:
    """Convert Markdown text to safe HTML using only the Python standard library."""
    lines = md_text.splitlines()
    out: list[str] = []
    i = 0
    n = len(lines)

    while i < n:
        line = lines[i]
        stripped = line.strip()

        if not stripped:
            i += 1
            continue

        # Fenced code block
        if stripped.startswith("```"):
            lang = stripped[3:].strip()
            code_lines: list[str] = []
            i += 1
            while i < n and not lines[i].strip().startswith("```"):
                code_lines.append(lines[i])
                i += 1
            if i < n:
                i += 1
            cls = f' class="lang-{slugify(lang)}"' if lang else ""
            out.append(f"<pre><code{cls}>{esc(chr(10).join(code_lines))}</code></pre>")
            continue

        # Horizontal rule
        if re.fullmatch(r"([-*_])\1{2,}", stripped.replace(" ", "")):
            out.append("<hr>")
            i += 1
            continue

        # Heading
        h_match = re.match(r"^(#{1,6})\s+(.*)$", stripped)
        if h_match:
            level = len(h_match.group(1))
            out.append(f"<h{level}>{_inline_md(h_match.group(2).strip())}</h{level}>")
            i += 1
            continue

        # Table
        if "|" in line and i + 1 < n and _is_table_sep(lines[i + 1]):
            headers = _split_table_row(line)
            i += 2
            rows: list[list[str]] = []
            while i < n and "|" in lines[i] and lines[i].strip():
                rows.append(_split_table_row(lines[i]))
                i += 1
            thead = "".join(f"<th>{_inline_md(h)}</th>" for h in headers)
            tbody_rows = []
            for row in rows:
                padded = row + [""] * max(0, len(headers) - len(row))
                tds = "".join(f"<td>{_inline_md(c)}</td>" for c in padded[: len(headers)])
                tbody_rows.append(f"<tr>{tds}</tr>")
            out.append(
                f'<div class="table-wrap"><table><thead><tr>{thead}</tr></thead>'
                f'<tbody>{"".join(tbody_rows)}</tbody></table></div>'
            )
            continue

        # Blockquote
        if stripped.startswith(">"):
            bq_lines: list[str] = []
            while i < n and lines[i].strip().startswith(">"):
                bq_lines.append(re.sub(r"^>\s?", "", lines[i].strip()))
                i += 1
            out.append(f"<blockquote>{markdown_to_html(chr(10).join(bq_lines))}</blockquote>")
            continue

        # Unordered list
        if re.match(r"^[-*+]\s+", stripped):
            items: list[str] = []
            while i < n and re.match(r"^\s*[-*+]\s+", lines[i]):
                item_text = re.sub(r"^\s*[-*+]\s+", "", lines[i]).strip()
                items.append(f"<li>{_inline_md(item_text)}</li>")
                i += 1
            out.append(f"<ul>{''.join(items)}</ul>")
            continue

        # Ordered list
        if re.match(r"^\d+\.\s+", stripped):
            items = []
            while i < n and re.match(r"^\s*\d+\.\s+", lines[i]):
                item_text = re.sub(r"^\s*\d+\.\s+", "", lines[i]).strip()
                items.append(f"<li>{_inline_md(item_text)}</li>")
                i += 1
            out.append(f"<ol>{''.join(items)}</ol>")
            continue

        # Paragraph
        para: list[str] = []
        while i < n and lines[i].strip():
            s = lines[i].strip()
            if (
                s.startswith(("```", ">", "#"))
                or re.match(r"^[-*+]\s+", s)
                or re.match(r"^\d+\.\s+", s)
                or ("|" in lines[i] and i + 1 < n and _is_table_sep(lines[i + 1]))
            ):
                break
            para.append(s)
            i += 1
        out.append(f"<p>{_inline_md(' '.join(para))}</p>")

    return "\n".join(out)


# ---------------------------------------------------------------------------
# Log parsing & benchmark computation
# ---------------------------------------------------------------------------

def _parse_timestamp(raw: str) -> datetime | None:
    cleaned = raw.strip().replace("T", " ").rstrip("Z")
    for fmt in ("%Y-%m-%d %H:%M:%S", "%Y-%m-%d %H:%M", "%H:%M:%S", "%H:%M"):
        try:
            return datetime.strptime(cleaned, fmt)
        except ValueError:
            continue
    return None


def parse_log_md(text: str) -> dict[str, Any]:
    """Parse step timings, places wait times, and failures from a job's log.md."""
    starts: dict[str, datetime] = {}
    steps: dict[str, float] = {}
    places_wait_s = 0.0
    failures = 0

    for raw_line in text.splitlines():
        line = raw_line.strip()
        if not line:
            continue
        low = line.lower()

        # Places wait time patterns: "places_wait_s: 12.5", "waited 15s for places", "places wait: 1.5m"
        wait_m = re.search(
            r"(?:places[_\s]+wait(?:[_\s]+(?:s|sec|min))?[:=\s]+|waited\s+)(\d+(?:\.\d+)?)\s*(s|sec|seconds|m|min|minutes)?",
            low,
        )
        if wait_m and ("place" in low or "wait" in low):
            val = float(wait_m.group(1))
            unit = wait_m.group(2) or "s"
            places_wait_s += val * 60.0 if unit.startswith("m") else val

        if re.search(r"\b(failed|failure|error|crashed)\b", low) and "0 fail" not in low and "no fail" not in low:
            failures += 1

        # Pattern 1: "YYYY-MM-DD HH:MM:SS START <step>" / "END <step>"
        se_match = re.match(
            r"^[-*]?\s*\[?(\d{4}-\d{2}-\d{2}[T ]\d{2}:\d{2}:\d{2}|\d{2}:\d{2}:\d{2})\]?\s+(START|BEGIN|END|DONE|FINISH)\s*:?\s*(.+)$",
            line,
            re.IGNORECASE,
        )
        if se_match:
            ts = _parse_timestamp(se_match.group(1))
            kind = se_match.group(2).upper()
            step_name = se_match.group(3).strip().rstrip(".")
            if ts is not None:
                if kind in ("START", "BEGIN"):
                    starts[step_name] = ts
                elif step_name in starts:
                    delta_min = max(0.0, (ts - starts.pop(step_name)).total_seconds() / 60.0)
                    steps[step_name] = steps.get(step_name, 0.0) + delta_min
            continue

        # Pattern 2: "[14:00:00 - 14:03:12] Step name" or "Step name: 14:00:00 - 14:03:12"
        range_match = re.search(
            r"(\d{2}:\d{2}:\d{2})\s*[-–]\s*(\d{2}:\d{2}:\d{2})",
            line,
        )
        if range_match:
            t1, t2 = _parse_timestamp(range_match.group(1)), _parse_timestamp(range_match.group(2))
            if t1 and t2:
                delta_min = max(0.0, (t2 - t1).total_seconds() / 60.0)
                name = re.sub(r"\[?\d{2}:\d{2}:\d{2}\s*[-–]\s*\d{2}:\d{2}:\d{2}\]?", "", line)
                name = re.sub(r"\(\s*\d+(?:\.\d+)?\s*[ms]\w*\s*\)", "", name)
                name = name.lstrip("-* ").strip(" :|") or "step"
                steps[name] = steps.get(name, 0.0) + delta_min
            continue

        # Pattern 3: Markdown table "| Step name | 3.2 |" or "step_name: 2.5 min"
        dur_match = re.match(
            r"^[-*]?\s*([A-Za-z][^:|]{1,48}?)\s*[:|]\s*(\d+(?:\.\d+)?)\s*(m|min|minutes|s|sec|seconds)\b",
            line,
            re.IGNORECASE,
        )
        if dur_match and "wait" not in dur_match.group(1).lower():
            step_name = dur_match.group(1).strip()
            val = float(dur_match.group(2))
            unit = dur_match.group(3).lower()
            mins = val if unit.startswith("m") else val / 60.0
            steps[step_name] = steps.get(step_name, 0.0) + mins

    return {
        "steps": steps,
        "total_min": round(sum(steps.values()), 2),
        "places_wait_min": round(places_wait_s / 60.0, 2),
        "failures": failures,
    }


def dir_size_mb(path: Path) -> float:
    total = 0
    for f in path.rglob("*"):
        if f.is_file():
            try:
                total += f.stat().st_size
            except OSError:
                pass
    return round(total / (1024 * 1024), 3)


def score_silent_viewer(
    scene: dict[str, Any],
    viewer: dict[str, Any] | None,
    explicit_score: dict[str, Any] | None = None,
    facts: dict[str, Any] | None = None,
    key_data: dict[str, Any] | None = None,
) -> dict[str, Any]:
    """Compare silent viewer JSON answers against the scene (using viewer.py when available)."""
    raw_score = explicit_score
    if raw_score is None and viewer and viewer_mod is not None:
        effective_key = key_data
        if effective_key is None and "expected_description" in viewer:
            effective_key = {"answer": viewer["expected_description"]}
        raw_score = viewer_mod.score_one(viewer, scene, facts, effective_key)

    # Normalize viewer.py's score_one output into our display dict
    if raw_score and "score" in raw_score and "expected" in raw_score and "got" in raw_score:
        exp = raw_score["expected"]
        got = raw_score["got"]
        checks_raw = raw_score.get("checks", {})
        checks: dict[str, Any] = {
            "leads_at_start": {
                "expected": exp.get("leads_at_start") or "none",
                "got": got.get("leads_at_start") or "none",
                "correct": bool(checks_raw.get("leads_at_start")),
            },
            "leads_at_end": {
                "expected": exp.get("leads_at_end") or "none",
                "got": got.get("leads_at_end") or "none",
                "correct": bool(checks_raw.get("leads_at_end")),
            },
            "turn": {
                "expected": exp.get("turn") or "",
                "got": got.get("turn") or "",
                "correct": bool(checks_raw.get("turn_exact") or checks_raw.get("turn_near")),
            },
        }
        if checks_raw.get("description") is not None:
            checks["description"] = {
                "expected": exp.get("description"),
                "got": got.get("description"),
                "correct": bool(checks_raw.get("description")),
            }
        total = len(checks)
        passed = sum(1 for c in checks.values() if c["correct"])
        return {
            "passed": passed,
            "total": total,
            "accuracy": round(float(raw_score["score"]), 3),
            "checks": checks,
            "summary": raw_score.get("summary", ""),
        }

    if raw_score:
        return raw_score
    if not viewer:
        return {}

    order = sorted(
        scene.get("cast", {}),
        key=lambda who: scene["cast"][who].get("binding", {}).get("kind") == "player",
    )
    letter_of = {who: chr(65 + i) for i, who in enumerate(order)}

    beats = scene.get("beats", [])
    exp_start = letter_of.get(beats[0]["leads"]) if beats and beats[0].get("leads") else None
    exp_end = letter_of.get(beats[-1]["leads"]) if beats and beats[-1].get("leads") else None
    exp_turn = scene.get("turn")

    def _norm(val: Any) -> str:
        s = str(val or "").strip().upper()
        if s.startswith("PERSON "):
            s = s[7:].strip()
        return s

    got_start = _norm(viewer.get("leads_at_start"))
    got_end = _norm(viewer.get("leads_at_end"))
    got_turn = str(viewer.get("turn") or "").strip()

    checks = {
        "leads_at_start": {
            "expected": exp_start or "none",
            "got": got_start or "none",
            "correct": (got_start == (exp_start or "").upper()) if exp_start else (got_start in ("", "NONE", "NOBODY")),
        },
        "leads_at_end": {
            "expected": exp_end or "none",
            "got": got_end or "none",
            "correct": (got_end == (exp_end or "").upper()) if exp_end else (got_end in ("", "NONE", "NOBODY")),
        },
        "turn": {
            "expected": exp_turn or "",
            "got": got_turn,
            "correct": bool(exp_turn and got_turn.upper() == str(exp_turn).upper()),
        },
    }
    exp_desc = key_data.get("answer") if isinstance(key_data, dict) and "answer" in key_data else viewer.get("expected_description")
    if exp_desc is not None:
        checks["description"] = {
            "expected": exp_desc,
            "got": viewer.get("description"),
            "correct": viewer.get("description") == exp_desc,
        }

    total = len(checks)
    passed = sum(1 for c in checks.values() if c["correct"])
    return {
        "passed": passed,
        "total": total,
        "accuracy": round(passed / total, 3) if total else 0.0,
        "checks": checks,
    }


# ---------------------------------------------------------------------------
# Scene & Catalogue loading
# ---------------------------------------------------------------------------

def load_pilot_scenes(
    scenes_root: Path,
    manifest_path: Path | None,
    videos: list[Path],
) -> tuple[list[dict[str, Any]], list[dict[str, Any]], list[Path]]:
    """Discover scenes, job logs, and unmatched videos."""
    scenes_root = scenes_root.expanduser().resolve()
    clips_dir: Path | None = None
    records: list[dict[str, Any]] = []
    seen_ids: set[str] = set()
    used_videos: set[Path] = set()

    def _match_video(scene_id: str, dlg: str, explicit_video: str | None) -> Path | None:
        if explicit_video:
            vp = Path(explicit_video)
            if not vp.is_absolute():
                vp = (scenes_root / vp).resolve()
            used_videos.add(vp)
            return vp
        needles = [n.lower() for n in (scene_id, dlg) if n]
        for v in videos:
            stem = v.stem.lower()
            if any(needle and needle in stem for needle in needles):
                used_videos.add(v)
                return v
        return None

    def _add_scene(
        scene_path: Path,
        facts_path: Path | None = None,
        viewer_path: Path | None = None,
        viewer_score_path: Path | None = None,
        team: str = "",
        title: str = "",
        job_name: str = "",
        explicit_video: str | None = None,
        inline_viewer: dict[str, Any] | None = None,
        inline_score: dict[str, Any] | None = None,
    ) -> None:
        scene = json.loads(scene_path.read_text(encoding="utf8"))
        if not is_scene_dict(scene):
            return
        meta = scene.get("meta", {})
        key = f"{meta.get('game', '')}/{meta.get('module', '')}/{meta.get('dlg', '')}/{meta.get('scene', scene_path.stem)}"
        if key in seen_ids:
            return
        seen_ids.add(key)

        if facts_path and facts_path.is_file():
            facts = json.loads(facts_path.read_text(encoding="utf8"))
        else:
            facts = find_facts_for_scene(scene_path, scene, scenes_root)

        viewer = inline_viewer
        if viewer is None:
            vp = viewer_path or scene_path.with_name("viewer.json")
            if vp.is_file():
                try:
                    viewer = json.loads(vp.read_text(encoding="utf8"))
                except (OSError, json.JSONDecodeError):
                    viewer = None

        v_score = inline_score
        if v_score is None:
            sp = viewer_score_path or scene_path.with_name("viewer_score.json")
            if sp.is_file():
                try:
                    v_score = json.loads(sp.read_text(encoding="utf8"))
                except (OSError, json.JSONDecodeError):
                    v_score = None
        key_data = None
        for kp in (scene_path.with_name("viewer_key.json"), scene_path.parent / "briefs" / "viewer_key.json"):
            if kp.is_file():
                try:
                    key_data = json.loads(kp.read_text(encoding="utf8"))
                    break
                except (OSError, json.JSONDecodeError):
                    pass
        v_score = score_silent_viewer(scene, viewer, v_score, facts=facts, key_data=key_data)

        scene_id = meta.get("scene", scene_path.stem)
        dlg = meta.get("dlg", "")
        video = _match_video(scene_id, dlg, explicit_video)

        records.append(
            {
                "id": scene_id,
                "slug": slugify(f"{meta.get('game', '')}-{scene_id}-{len(records)}"),
                "title": title or scene_id,
                "team": team or meta.get("team", ""),
                "job": job_name,
                "scene_path": scene_path,
                "scene": scene,
                "facts": facts,
                "viewer": viewer,
                "viewer_score": v_score,
                "video": video,
                "clips_dir": clips_dir,
            }
        )

    # 1. Pilot manifest entries if provided
    if manifest_path is not None and manifest_path.is_file():
        raw_manifest = json.loads(manifest_path.read_text(encoding="utf8"))
        entries = raw_manifest.get("scenes", []) if isinstance(raw_manifest, dict) else raw_manifest
        if isinstance(raw_manifest, dict) and raw_manifest.get("clips_dir"):
            c = Path(raw_manifest["clips_dir"])
            clips_dir = c if c.is_absolute() else (manifest_path.parent / c).resolve()
        for entry in entries:
            if isinstance(entry, str):
                p = Path(entry)
                if not p.is_absolute():
                    p = (scenes_root / p).resolve()
                if p.is_file():
                    _add_scene(p)
            elif isinstance(entry, dict):
                raw_sp = entry.get("scene_path") or entry.get("scene") or entry.get("path")
                if not raw_sp:
                    continue
                sp = Path(raw_sp)
                if not sp.is_absolute():
                    sp = (scenes_root / sp).resolve()
                if not sp.is_file():
                    continue
                fp_raw = entry.get("facts_path") or entry.get("facts")
                fp = (Path(fp_raw) if Path(fp_raw).is_absolute() else (scenes_root / fp_raw).resolve()) if fp_raw else None
                vp_raw = entry.get("viewer_path")
                vp = (Path(vp_raw) if Path(vp_raw).is_absolute() else (scenes_root / vp_raw).resolve()) if vp_raw else None
                vsp_raw = entry.get("viewer_score_path")
                vsp = (Path(vsp_raw) if Path(vsp_raw).is_absolute() else (scenes_root / vsp_raw).resolve()) if vsp_raw else None
                _add_scene(
                    sp,
                    facts_path=fp,
                    viewer_path=vp,
                    viewer_score_path=vsp,
                    team=entry.get("team", ""),
                    title=entry.get("title", ""),
                    job_name=entry.get("job", ""),
                    explicit_video=entry.get("video"),
                    inline_viewer=entry.get("viewer") if isinstance(entry.get("viewer"), dict) else None,
                    inline_score=entry.get("viewer_score") if isinstance(entry.get("viewer_score"), dict) else None,
                )

    # 2. Scan jobs/ and direction/ (or scenes_root directly)
    jobs_dir = scenes_root / "jobs"
    parsed_logs: list[dict[str, Any]] = []
    if jobs_dir.is_dir():
        for job_dir in sorted(p for p in jobs_dir.iterdir() if p.is_dir()):
            log_file = job_dir / "log.md"
            if log_file.is_file():
                parsed = parse_log_md(log_file.read_text(encoding="utf8"))
                parsed["job"] = job_dir.name
                parsed["disk_mb"] = dir_size_mb(job_dir)
                parsed_logs.append(parsed)
            for scene_file in sorted(job_dir.rglob("scene.json")):
                _add_scene(scene_file, job_name=job_dir.name)

    direction_dir = scenes_root / "direction"
    if direction_dir.is_dir():
        for cand in sorted(direction_dir.rglob("*.json")):
            if cand.name in SKIP_SCENE_NAMES or cand.name.endswith(".facts.json"):
                continue
            try:
                _add_scene(cand)
            except (OSError, json.JSONDecodeError):
                continue

    if not records and scenes_root.is_dir():
        for cand in sorted(scenes_root.rglob("*.json")):
            if cand.name in SKIP_SCENE_NAMES or cand.name.endswith(".facts.json"):
                continue
            try:
                _add_scene(cand)
            except (OSError, json.JSONDecodeError):
                continue

    unmatched_videos = [v for v in videos if v not in used_videos]
    return records, parsed_logs, unmatched_videos


def build_benchmark_summary(
    scenes: list[dict[str, Any]],
    parsed_logs: list[dict[str, Any]],
    benchmark_path: Path | None,
) -> dict[str, Any]:
    """Combine parsed job log.md stats, loaded scene metrics, and optional --benchmark JSON."""
    bench_data: dict[str, Any] = {}
    if benchmark_path is not None and benchmark_path.is_file():
        bench_data = json.loads(benchmark_path.read_text(encoding="utf8"))

    # Aggregate step timings from logs unless overridden
    step_samples: dict[str, list[float]] = {}
    job_rows: list[dict[str, Any]] = []
    for entry in parsed_logs:
        job_rows.append(entry)
        for s_name, mins in entry.get("steps", {}).items():
            step_samples.setdefault(s_name, []).append(float(mins))

    if isinstance(bench_data.get("jobs"), list):
        job_rows = bench_data["jobs"]
        for entry in job_rows:
            for s_name, mins in (entry.get("steps") or {}).items():
                step_samples.setdefault(s_name, []).append(float(mins))

    steps_table: list[dict[str, Any]] = []
    if isinstance(bench_data.get("steps"), list):
        steps_table = bench_data["steps"]
    elif isinstance(bench_data.get("steps"), dict):
        for name, val in bench_data["steps"].items():
            steps_table.append({"name": name, "avg_min": float(val), "count": len(job_rows) or 1})
    else:
        for name, vals in step_samples.items():
            steps_table.append(
                {
                    "name": name,
                    "avg_min": round(sum(vals) / len(vals), 2),
                    "min_min": round(min(vals), 2),
                    "max_min": round(max(vals), 2),
                    "count": len(vals),
                }
            )

    avg_job_min = bench_data.get("avg_job_min")
    if avg_job_min is None:
        totals = [float(j.get("total_min", 0.0)) for j in job_rows if j.get("total_min")]
        if totals:
            avg_job_min = round(sum(totals) / len(totals), 2)
        elif steps_table:
            avg_job_min = round(sum(float(s.get("avg_min", 0.0)) for s in steps_table), 2)
        else:
            avg_job_min = 0.0

    places_wait_avg = bench_data.get("places_wait_avg_min")
    if places_wait_avg is None:
        waits = [float(j.get("places_wait_min", 0.0)) for j in job_rows]
        places_wait_avg = round(sum(waits) / len(waits), 2) if waits else 0.0

    failure_count = bench_data.get("failure_count")
    if failure_count is None:
        failure_count = sum(int(j.get("failures", 1 if j.get("failed") else 0)) for j in job_rows)

    avg_disk_mb = bench_data.get("avg_disk_mb")
    if avg_disk_mb is None:
        disks = [float(j.get("disk_mb", 0.0)) for j in job_rows if j.get("disk_mb") is not None]
        avg_disk_mb = round(sum(disks) / len(disks), 2) if disks else 0.0

    prod_jobs = int(bench_data.get("production_jobs", 1250))
    # Default effective parallelism for 16 agent cap (approx 8-10 concurrent leaders per MASTER-PROMPT.md)
    concurrency = float(bench_data.get("effective_parallel_jobs", 8.0))
    extrapolated_hours = bench_data.get("extrapolated_hours")
    if extrapolated_hours is None and avg_job_min > 0:
        extrapolated_hours = round((avg_job_min * prod_jobs) / (60.0 * max(1.0, concurrency)), 1)

    # Quality metrics
    weight_counts: Counter[str] = Counter()
    total_lines = 0
    for rec in scenes:
        for line in rec["scene"].get("lines", []):
            w = line.get("weight")
            if w in ("still", "small", "large"):
                weight_counts[w] += 1
                total_lines += 1

    computed_ratios = (
        {k: round(weight_counts[k] / total_lines, 3) for k in ("still", "small", "large")}
        if total_lines
        else {"still": 0.0, "small": 0.0, "large": 0.0}
    )

    viewer_scores = [r["viewer_score"]["accuracy"] for r in scenes if r.get("viewer_score")]
    computed_viewer_acc = round(sum(viewer_scores) / len(viewer_scores), 3) if viewer_scores else None

    q_in = bench_data.get("quality") or {}
    quality = {
        "first_try_pass_rate": q_in.get("first_try_pass_rate"),
        "silent_viewer_accuracy": q_in.get("silent_viewer_accuracy", computed_viewer_acc),
        "planted_fault_catch_rate": q_in.get("planted_fault_catch_rate"),
        "weight_ratios": q_in.get("weight_ratios") or computed_ratios,
        "weight_counts": dict(weight_counts),
        "total_lines": total_lines,
    }

    return {
        "steps": steps_table,
        "jobs": job_rows,
        "avg_job_min": avg_job_min,
        "places_wait_avg_min": places_wait_avg,
        "failure_count": failure_count,
        "avg_disk_mb": avg_disk_mb,
        "production_jobs": prod_jobs,
        "effective_parallel_jobs": concurrency,
        "extrapolated_hours": extrapolated_hours,
        "quality": quality,
    }


def collect_catalogue_rows(
    catalogue_path: Path | None,
    scenes_root: Path,
    scenes: list[dict[str, Any]],
) -> tuple[dict[str, Any], list[dict[str, Any]]]:
    """Load catalogue, fold in scene new_moves, and count usage across loaded scenes."""
    cat: dict[str, Any] = {"version": "none", "aliases": {}, "moves": []}
    cand = catalogue_path
    if cand is None:
        fallback = scenes_root / "catalogue.json"
        if fallback.is_file():
            cand = fallback
    if cand is not None and cand.is_file():
        cat = json.loads(cand.read_text(encoding="utf8"))

    aliases: dict[str, str] = dict(cat.get("aliases") or {})
    moves_by_name: dict[str, dict[str, Any]] = {}
    for m in cat.get("moves") or []:
        entry = dict(m)
        entry["is_new"] = bool(m.get("is_new", False))
        moves_by_name[m["name"]] = entry

    for rec in scenes:
        for nm in rec["scene"].get("new_moves") or []:
            name = nm["name"]
            if name not in moves_by_name:
                entry = dict(nm)
                entry["is_new"] = True
                moves_by_name[name] = entry
            else:
                moves_by_name[name]["is_new"] = True

    usage: Counter[str] = Counter()

    def _count(move_name: str | None) -> None:
        if not move_name:
            return
        canonical = aliases.get(move_name, move_name)
        usage[canonical] += 1

    for rec in scenes:
        sc = rec["scene"]
        for person in (sc.get("cast") or {}).values():
            _count((person.get("begins") or {}).get("activity"))
        for line in sc.get("lines") or []:
            for act in line.get("actions") or []:
                _count(act.get("move"))
            for wait in (line.get("waits") or {}).values():
                _count(wait.get("base"))
                fidget = wait.get("fidget")
                if isinstance(fidget, dict):
                    _count(fidget.get("move"))
            for var in line.get("variants") or []:
                ov = var.get("override") or {}
                for act in ov.get("add_actions") or []:
                    _count(act.get("move"))
                for wait in (ov.get("waits") or {}).values():
                    _count(wait.get("base"))

    rows: list[dict[str, Any]] = []
    for name, m in moves_by_name.items():
        rows.append(
            {
                "name": name,
                "count": usage.get(name, 0),
                "kind": m.get("kind", ""),
                "stand_in": m.get("stand_in", "none"),
                "does": m.get("does", ""),
                "layers": ", ".join(m.get("layers") or []),
                "fits": ", ".join(m.get("fits") or []),
                "is_new": bool(m.get("is_new", False)),
            }
        )
    # Include any move referenced in scenes but absent from catalogue
    for name, count in usage.items():
        if name not in moves_by_name:
            rows.append(
                {
                    "name": name,
                    "count": count,
                    "kind": "unknown",
                    "stand_in": "none",
                    "does": "",
                    "layers": "",
                    "fits": "",
                    "is_new": True,
                }
            )
    rows.sort(key=lambda r: (-r["count"], not r["is_new"], r["name"]))
    return cat, rows


# ---------------------------------------------------------------------------
# HTML section renderers
# ---------------------------------------------------------------------------

def render_printed_script_html(scene: dict[str, Any], facts: dict[str, Any], catalogue: dict[str, Any]) -> str:
    """Render `show_scene.Script` output with highlighted writer_notes and voice_disagrees."""
    raw_script = Script(scene, facts, catalogue, silent=False).whole()
    html_lines: list[str] = []
    for line in raw_script.splitlines():
        safe = esc(line)
        if re.match(r"^\s*(used|omitted)\s+n\d+:", line):
            cls = "script-note-used" if line.lstrip().startswith("used") else "script-note-omitted"
            if "The voice disagrees." in line:
                safe = safe.replace(
                    "The voice disagrees.",
                    '<span class="badge badge-disagree">The voice disagrees.</span>',
                )
                cls += " script-note-disagree"
            html_lines.append(f'<span class="{cls}">{safe}</span>')
        elif re.match(r"^\s*note\s+n\d+\s*\(", line):
            html_lines.append(f'<span class="script-fact-note">{safe}</span>')
        elif re.match(r"^[A-Z]\d+\s+", line):
            html_lines.append(f'<span class="script-line-head">{safe}</span>')
        else:
            html_lines.append(safe)
    return "\n".join(html_lines)


def _fmt_pct(val: float | None) -> str:
    if val is None:
        return "—"
    return f"{val * 100:.1f}%" if val <= 1.0 else f"{val:.1f}%"


def render_overview_section(bench: dict[str, Any], scene_count: int) -> str:
    q = bench["quality"]
    ratios = q["weight_ratios"]
    ext_h = f"{bench['extrapolated_hours']} h" if bench["extrapolated_hours"] is not None else "—"

    kpis = f"""
    <div class="kpi-grid">
      <div class="kpi-card"><div class="kpi-label">Pilot Scenes</div><div class="kpi-value">{scene_count}</div><div class="kpi-sub">{q['total_lines']} lines total</div></div>
      <div class="kpi-card"><div class="kpi-label">Avg Job Time</div><div class="kpi-value">{esc(bench['avg_job_min'])} m</div><div class="kpi-sub">Places wait avg: {esc(bench['places_wait_avg_min'])} m</div></div>
      <div class="kpi-card"><div class="kpi-label">Est. Production (~{esc(bench['production_jobs'])} jobs)</div><div class="kpi-value">{esc(ext_h)}</div><div class="kpi-sub">At ~{esc(bench['effective_parallel_jobs'])} parallel jobs</div></div>
      <div class="kpi-card"><div class="kpi-label">Failures / Disk</div><div class="kpi-value">{esc(bench['failure_count'])} fails</div><div class="kpi-sub">Avg {esc(bench['avg_disk_mb'])} MB / job</div></div>
    </div>
    """

    quality_html = f"""
    <div class="subpanel">
      <h3>Quality Metrics</h3>
      <div class="kpi-grid compact">
        <div class="kpi-card"><div class="kpi-label">First-Try Check Pass</div><div class="kpi-value">{esc(_fmt_pct(q.get('first_try_pass_rate')))}</div></div>
        <div class="kpi-card"><div class="kpi-label">Silent Viewer Accuracy</div><div class="kpi-value">{esc(_fmt_pct(q.get('silent_viewer_accuracy')))}</div></div>
        <div class="kpi-card"><div class="kpi-label">Planted Fault Catch</div><div class="kpi-value">{esc(_fmt_pct(q.get('planted_fault_catch_rate')))}</div></div>
        <div class="kpi-card">
          <div class="kpi-label">Still / Small / Large</div>
          <div class="kpi-value small-val">{esc(_fmt_pct(ratios.get('still', 0)))} / {esc(_fmt_pct(ratios.get('small', 0)))} / {esc(_fmt_pct(ratios.get('large', 0)))}</div>
          <div class="kpi-sub">{esc(q['weight_counts'].get('still', 0))} / {esc(q['weight_counts'].get('small', 0))} / {esc(q['weight_counts'].get('large', 0))} lines</div>
        </div>
      </div>
    </div>
    """

    steps_rows = []
    for s in bench["steps"]:
        steps_rows.append(
            f"<tr><td>{esc(s.get('name', ''))}</td>"
            f"<td>{esc(s.get('avg_min', '—'))}</td>"
            f"<td>{esc(s.get('min_min', '—'))}</td>"
            f"<td>{esc(s.get('max_min', '—'))}</td>"
            f"<td>{esc(s.get('count', '—'))}</td></tr>"
        )
    steps_table = (
        f'<div class="subpanel"><h3>Step Timings (minutes)</h3><div class="table-wrap"><table>'
        f"<thead><tr><th>Step</th><th>Avg (min)</th><th>Min</th><th>Max</th><th>Samples</th></tr></thead>"
        f"<tbody>{''.join(steps_rows)}</tbody></table></div></div>"
        if steps_rows
        else '<div class="subpanel"><p class="muted">No job log timings or benchmark steps provided yet.</p></div>'
    )

    jobs_rows = []
    for j in bench["jobs"]:
        jobs_rows.append(
            f"<tr><td>{esc(j.get('job', ''))}</td>"
            f"<td>{esc(j.get('team', '—'))}</td>"
            f"<td>{esc(j.get('total_min', '—'))}</td>"
            f"<td>{esc(j.get('places_wait_min', '—'))}</td>"
            f"<td>{esc(j.get('failures', 1 if j.get('failed') else 0))}</td>"
            f"<td>{esc(j.get('disk_mb', '—'))}</td></tr>"
        )
    jobs_table = (
        f'<div class="subpanel"><h3>Per-Job Measurements</h3><div class="table-wrap"><table>'
        f"<thead><tr><th>Job</th><th>Team</th><th>Total (min)</th><th>Places Wait (min)</th><th>Failures</th><th>Disk (MB)</th></tr></thead>"
        f"<tbody>{''.join(jobs_rows)}</tbody></table></div></div>"
        if jobs_rows
        else ""
    )

    return f"""
    <section id="sec-overview" class="section">
      <h2>Overview &amp; Benchmark</h2>
      {kpis}
      {quality_html}
      {steps_table}
      {jobs_table}
    </section>
    """


def render_scene_card(
    rec: dict[str, Any],
    catalogue: dict[str, Any],
    scenes_root: Path,
    html_dir: Path,
) -> str:
    scene = rec["scene"]
    facts = rec["facts"]
    meta = scene.get("meta", {})
    facts_by_node = {fl["node"]: fl for fl in facts.get("lines", [])}

    lines = scene.get("lines", [])
    min_sure = min((float(ln.get("sure", 1.0)) for ln in lines), default=1.0)
    team_badge = f'<span class="badge badge-team">{esc(rec["team"])}</span>' if rec.get("team") else ""

    # Beats list
    beats_items = []
    for b in scene.get("beats", []):
        leads = b.get("leads") or "nobody"
        does_parts = ", ".join(f"<strong>{esc(k)}</strong>: {esc(v)}" for k, v in (b.get("does") or {}).items())
        beats_items.append(
            f"<li><span class=\"mono\">{esc(b.get('from', ''))}</span> — <em>{esc(leads)} leads</em>. {does_parts}</li>"
        )
    beats_html = f'<ul class="beats-list">{"".join(beats_items)}</ul>' if beats_items else ""

    # Left column: lines with game text, writer notes, and audio
    left_blocks = []
    for line in lines:
        node = line["node"]
        fact = facts_by_node.get(node, {})
        text = fact.get("text", "")
        voice = line.get("voice")
        speaker = line.get("speaker", "")
        dur = line.get("duration_s", 0)
        weight = line.get("weight", "")
        wn_map = {wn["id"]: wn for wn in line.get("writer_notes", [])}

        notes_html_parts = []
        for fn in fact.get("notes", []):
            nid = fn["id"]
            wn = wn_map.get(nid, {})
            status = wn.get("status", "unaddressed")
            disagree = bool(wn.get("voice_disagrees"))
            status_cls = "badge-used" if status == "used" else "badge-omitted"
            disagree_badge = ' <span class="badge badge-disagree">VOICE DISAGREES</span>' if disagree else ""
            how_txt = wn.get("how") or wn.get("omit_reason") or ""
            notes_html_parts.append(
                f'<div class="writer-note{" note-disagree" if disagree else ""}">'
                f'<span class="mono">{esc(nid)}</span> '
                f'<span class="badge">{esc(fn.get("kind", ""))}</span> '
                f'<span class="badge {status_cls}">{esc(status)}</span>{disagree_badge}'
                f'<div class="note-text">{esc(fn.get("text", ""))}</div>'
                + (f'<div class="note-how">Direction: {esc(how_txt)}</div>' if how_txt else "")
                + "</div>"
            )

        replies_parts = []
        for rep in fact.get("replies", []):
            if isinstance(rep, dict):
                replies_parts.append(f'<li><span class="mono">{esc(rep.get("edge", ""))}</span> {esc(rep.get("text", ""))}</li>')
            else:
                replies_parts.append(f"<li>{esc(rep)}</li>")
        replies_html = f'<ul class="replies-list">{"".join(replies_parts)}</ul>' if replies_parts else ""

        audio_html = ""
        if voice:
            audio_path = resolve_audio_path(voice, rec["scene_path"], scenes_root, rec.get("clips_dir"))
            audio_src = rel_media_url(audio_path, html_dir)
            audio_html = (
                f'<div class="audio-row">'
                f'<audio controls preload="none" src="{esc(audio_src)}"></audio>'
                f'<span class="mono clip-name">{esc(voice)}</span>'
                f"</div>"
            )
        else:
            audio_html = '<div class="muted small-txt">Silent / unvoiced line</div>'

        left_blocks.append(
            f'<div class="line-item">'
            f'<div class="line-meta">'
            f'<span class="mono node-tag">{esc(node)}</span> '
            f'<strong>{esc(speaker)}</strong> '
            f'<span class="badge badge-weight-{slugify(weight)}">{esc(weight)}</span> '
            f'<span class="muted">{esc(dur)}s</span>'
            f"</div>"
            + (f'<p class="dialogue-text">“{esc(text)}”</p>' if text else '<p class="dialogue-text muted">(no spoken text)</p>')
            + audio_html
            + "".join(notes_html_parts)
            + replies_html
            + "</div>"
        )

    # Right column: full printed script from show_scene.py
    printed_html = render_printed_script_html(scene, facts, catalogue)

    # Silent viewer box
    viewer_html = ""
    if rec.get("viewer") or rec.get("viewer_score"):
        v = rec.get("viewer") or {}
        vs = rec.get("viewer_score") or {}
        score_badges = []
        for key, chk in (vs.get("checks") or {}).items():
            ok = chk.get("correct")
            cls = "badge-used" if ok else "badge-disagree"
            score_badges.append(
                f'<span class="badge {cls}">{esc(key)}: {esc(chk.get("got"))} (expected {esc(chk.get("expected"))})</span>'
            )
        score_summary = (
            f'<div class="viewer-score-bar"><strong>Viewer Score:</strong> '
            f'{esc(vs.get("passed", 0))}/{esc(vs.get("total", 0))} '
            f'({esc(_fmt_pct(vs.get("accuracy")))}) '
            + " ".join(score_badges)
            + "</div>"
            if vs
            else ""
        )
        wants_str = (
            ", ".join(f"{k}: {val}" for k, val in v["wants"].items())
            if isinstance(v.get("wants"), dict)
            else str(v.get("wants", ""))
        )
        viewer_rows = [
            ("Leads at start / end", f"{v.get('leads_at_start', '—')} → {v.get('leads_at_end', '—')}"),
            ("Turn", v.get("turn", "—")),
            ("Wants", wants_str or "—"),
            ("Hides", v.get("hides", "—")),
            ("Description choice", v.get("description", "—")),
            ("Picture remembered", v.get("picture", "—")),
            ("Bored", v.get("bored", "—")),
            ("Too much", v.get("too_much", "—")),
        ]
        dl_items = "".join(f"<dt>{esc(k)}</dt><dd>{esc(val)}</dd>" for k, val in viewer_rows)
        viewer_html = (
            f'<div class="viewer-box"><h4>Silent Viewer</h4>'
            f'{score_summary}<dl class="viewer-dl">{dl_items}</dl></div>'
        )

    # Embedded video if present
    video_html = ""
    if rec.get("video"):
        v_src = rel_media_url(rec["video"], html_dir)
        video_html = (
            f'<div class="video-box"><h4>Rendered Engine Face Film</h4>'
            f'<video controls preload="metadata" src="{esc(v_src)}"></video>'
            f'<div class="muted small-txt mono">{esc(rec["video"].name)}</div></div>'
        )

    return f"""
    <details id="scene-{esc(rec['slug'])}" class="scene-card" open>
      <summary class="scene-summary">
        <div class="scene-title-row">
          <span class="scene-title">{esc(rec['title'])}</span>
          <span class="badge">{esc(meta.get('game', ''))}</span>
          <span class="badge mono">{esc(meta.get('module', ''))}</span>
          <span class="badge mono">{esc(meta.get('dlg', ''))}</span>
          {team_badge}
          <span class="badge">{len(lines)} lines</span>
          <span class="badge">min sure {min_sure:.2f}</span>
        </div>
      </summary>
      <div class="scene-body">
        <div class="scene-meta-grid">
          <div><strong>Idea:</strong> {esc(scene.get('idea', ''))}</div>
          <div><strong>Image:</strong> {esc(scene.get('image', ''))}</div>
          <div><strong>Turn:</strong> <span class="mono">{esc(scene.get('turn', ''))}</span></div>
          {beats_html}
        </div>
        {video_html}
        <div class="two-col">
          <div class="col-left">
            <h4>Game Text, Notes &amp; Recordings</h4>
            {''.join(left_blocks)}
          </div>
          <div class="col-right">
            <h4>Printed Script (show_scene.py)</h4>
            <pre class="script-pre">{printed_html}</pre>
          </div>
        </div>
        {viewer_html}
      </div>
    </details>
    """


def _load_scene_or_text(
    ref: Any,
    base_dir: Path,
    facts: dict[str, Any] | None,
    catalogue: dict[str, Any],
) -> tuple[dict[str, Any] | None, str]:
    """Load a scene dict or pre-rendered text for comparison sections."""
    if isinstance(ref, dict):
        if is_scene_dict(ref):
            f = facts or synthesize_facts(ref)
            return ref, render_printed_script_html(ref, f, catalogue)
        if "text" in ref:
            return None, esc(ref["text"])
    if isinstance(ref, str):
        p = Path(ref)
        if not p.is_absolute():
            p = (base_dir / p).resolve()
        if p.is_file() and p.suffix == ".json":
            sc = json.loads(p.read_text(encoding="utf8"))
            f = facts or find_facts_for_scene(p, sc, base_dir)
            return sc, render_printed_script_html(sc, f, catalogue)
        if p.is_file():
            return None, esc(p.read_text(encoding="utf8"))
        return None, esc(ref)
    return None, ""


def render_blind_compare_section(
    blind_path: Path,
    out_html_path: Path,
    catalogue: dict[str, Any],
) -> tuple[str, Path]:
    """Render blind comparison pairs labeled strictly Version A / Version B and write blind_key.json."""
    raw = json.loads(blind_path.read_text(encoding="utf8"))
    base_dir = blind_path.parent
    if isinstance(raw, list):
        pairs = raw
        seed = secrets.randbits(32)
    else:
        pairs = raw.get("pairs", [])
        seed = raw.get("seed", secrets.randbits(32))

    rng = random.Random(seed)
    key_entries: list[dict[str, Any]] = []
    cards_html: list[str] = []

    for idx, pair in enumerate(pairs, 1):
        pair_id = str(pair.get("id") or f"pair_{idx}")
        title = str(pair.get("title") or f"Comparison {idx}")

        facts_obj = None
        if pair.get("facts"):
            fp = Path(pair["facts"])
            if not fp.is_absolute():
                fp = (base_dir / fp).resolve()
            if fp.is_file():
                facts_obj = json.loads(fp.read_text(encoding="utf8"))

        options = [("full", pair["full"]), ("middle", pair["middle"])]
        rng.shuffle(options)
        label_a_origin, ref_a = options[0]
        label_b_origin, ref_b = options[1]

        key_entries.append(
            {
                "id": pair_id,
                "title": title,
                "A": label_a_origin,
                "B": label_b_origin,
            }
        )

        sc_a, html_a = _load_scene_or_text(ref_a, base_dir, facts_obj, catalogue)
        sc_b, html_b = _load_scene_or_text(ref_b, base_dir, facts_obj, catalogue)

        def _summary_bits(sc: dict[str, Any] | None) -> str:
            if not sc:
                return ""
            return (
                f'<div class="blind-meta"><div><strong>Idea:</strong> {esc(sc.get("idea", ""))}</div>'
                f'<div><strong>Image:</strong> {esc(sc.get("image", ""))}</div>'
                f'<div><strong>Turn:</strong> <span class="mono">{esc(sc.get("turn", ""))}</span></div></div>'
            )

        cards_html.append(
            f'<details class="scene-card" open>'
            f'<summary class="scene-summary"><div class="scene-title-row">'
            f'<span class="scene-title">Pair {idx}: {esc(title)}</span>'
            f'<span class="badge">Blind Choice</span></div></summary>'
            f'<div class="scene-body">'
            f'<div class="two-col">'
            f'<div class="col-blind"><h4>Version A</h4>{_summary_bits(sc_a)}<pre class="script-pre">{html_a}</pre></div>'
            f'<div class="col-blind"><h4>Version B</h4>{_summary_bits(sc_b)}<pre class="script-pre">{html_b}</pre></div>'
            f"</div>"
            f'<div class="choice-bar" data-pair="{esc(pair_id)}">'
            f'<strong>Preference:</strong> '
            f'<label><input type="radio" name="blind_{idx}" value="A"> Version A</label>'
            f'<label><input type="radio" name="blind_{idx}" value="B"> Version B</label>'
            f'<label><input type="radio" name="blind_{idx}" value="tie"> No clear difference</label>'
            f"</div>"
            f"</div></details>"
        )

    key_path = out_html_path.with_name("blind_key.json")
    key_payload = {
        "generated_for": out_html_path.name,
        "pairs": key_entries,
    }
    key_path.write_text(json.dumps(key_payload, indent=2, ensure_ascii=False) + "\n", encoding="utf8")

    section = f"""
    <section id="sec-blind" class="section">
      <h2>Blind Comparison</h2>
      <p class="muted">Compare Version A and Version B for each scene without knowing which team produced which. The answer key is stored separately in <span class="mono">{esc(key_path.name)}</span>.</p>
      {''.join(cards_html)}
    </section>
    """
    return section, key_path


def _slice_last_third(scene: dict[str, Any], nodes: list[str] | None) -> dict[str, Any]:
    lines = scene.get("lines", [])
    if nodes:
        node_set = set(nodes)
        sliced = [ln for ln in lines if ln["node"] in node_set]
    else:
        k = max(1, round(len(lines) / 3))
        sliced = lines[-k:]
    out = dict(scene)
    out["lines"] = sliced
    return out


def render_split_compare_section(split_path: Path, catalogue: dict[str, Any]) -> str:
    """Render 1-job vs 3-job split comparison of the last third of a long conversation."""
    data = json.loads(split_path.read_text(encoding="utf8"))
    base_dir = split_path.parent
    title = data.get("title") or "Long Conversation (60–80 lines) — Last Third"
    notes = data.get("notes") or ""
    last_nodes = data.get("last_third_nodes")

    facts_obj = None
    if data.get("facts"):
        fp = Path(data["facts"])
        if not fp.is_absolute():
            fp = (base_dir / fp).resolve()
        if fp.is_file():
            facts_obj = json.loads(fp.read_text(encoding="utf8"))

    def _load_side(ref: Any, slice_it: bool) -> tuple[dict[str, Any] | None, str]:
        if isinstance(ref, list) and ref:
            ref = ref[-1]
        if isinstance(ref, str):
            p = Path(ref)
            if not p.is_absolute():
                p = (base_dir / p).resolve()
            if p.is_file() and p.suffix == ".json":
                sc = json.loads(p.read_text(encoding="utf8"))
                f = facts_obj or find_facts_for_scene(p, sc, base_dir)
                shown = _slice_last_third(sc, last_nodes) if slice_it else sc
                return shown, render_printed_script_html(shown, f, catalogue)
            if p.is_file():
                return None, esc(p.read_text(encoding="utf8"))
            return None, esc(ref)
        if isinstance(ref, dict) and is_scene_dict(ref):
            f = facts_obj or synthesize_facts(ref)
            shown = _slice_last_third(ref, last_nodes) if slice_it else ref
            return shown, render_printed_script_html(shown, f, catalogue)
        return None, ""

    sc_one, html_one = _load_side(data.get("one_job"), slice_it=True)
    three_ref = data.get("three_job") if "three_job" in data else data.get("three_jobs")
    sc_three, html_three = _load_side(three_ref, slice_it=bool(last_nodes))

    def _side_stats(sc: dict[str, Any] | None) -> str:
        if not sc:
            return ""
        lns = sc.get("lines", [])
        moves = {a.get("move") for ln in lns for a in ln.get("actions", [])}
        avg_sure = round(sum(float(ln.get("sure", 1.0)) for ln in lns) / max(1, len(lns)), 2)
        weights = Counter(ln.get("weight", "") for ln in lns)
        return (
            f'<div class="blind-meta">'
            f'<span class="badge">{len(lns)} lines</span> '
            f'<span class="badge">{len(moves)} distinct moves</span> '
            f'<span class="badge">avg sure {avg_sure:.2f}</span> '
            f'<span class="badge">still {weights["still"]} / small {weights["small"]} / large {weights["large"]}</span>'
            f"</div>"
        )

    return f"""
    <section id="sec-split" class="section">
      <h2>1-Job vs 3-Job Split Comparison</h2>
      <p><strong>{esc(title)}</strong>{f' — {esc(notes)}' if notes else ''}</p>
      <div class="two-col">
        <div class="col-blind">
          <h4>1-Job Run (Last Third)</h4>
          {_side_stats(sc_one)}
          <pre class="script-pre">{html_one}</pre>
        </div>
        <div class="col-blind">
          <h4>3-Job Split (Part 3 / Last Third)</h4>
          {_side_stats(sc_three)}
          <pre class="script-pre">{html_three}</pre>
        </div>
      </div>
    </section>
    """


def render_catalogue_section(cat: dict[str, Any], rows: list[dict[str, Any]]) -> str:
    kinds = sorted({r["kind"] for r in rows if r["kind"]})
    kind_opts = "".join(f'<option value="{esc(k)}">{esc(k)}</option>' for k in kinds)
    new_count = sum(1 for r in rows if r["is_new"])

    tr_html = []
    for r in rows:
        new_badge = ' <span class="badge badge-new">NEW</span>' if r["is_new"] else ""
        row_cls = "row-new" if r["is_new"] else ""
        tr_html.append(
            f'<tr class="{row_cls}" data-kind="{esc(r["kind"])}" data-new="{1 if r["is_new"] else 0}" '
            f'data-name="{esc(r["name"].lower())}" data-count="{r["count"]}">'
            f'<td class="mono">{esc(r["name"])}{new_badge}</td>'
            f'<td class="num">{r["count"]}</td>'
            f'<td><span class="badge">{esc(r["kind"])}</span></td>'
            f'<td class="mono">{esc(r["stand_in"])}</td>'
            f'<td>{esc(r["does"])}</td>'
            f'<td class="small-txt muted">{esc(r["layers"])}</td>'
            f"</tr>"
        )

    return f"""
    <section id="sec-catalogue" class="section">
      <h2>Movement Catalogue</h2>
      <p class="muted">Version: <span class="mono">{esc(cat.get('version', ''))}</span> — {len(rows)} movements ({new_count} newly invented).</p>
      <div class="cat-controls">
        <input id="cat-search" type="search" placeholder="Filter movements by name, description, stand-in..." aria-label="Search movements">
        <select id="cat-kind" aria-label="Filter by kind">
          <option value="">All kinds</option>
          {kind_opts}
        </select>
        <label class="check-label"><input id="cat-only-new" type="checkbox"> Only new moves</label>
        <span id="cat-shown-count" class="muted small-txt">{len(rows)} shown</span>
      </div>
      <div class="table-wrap">
        <table id="cat-table">
          <thead>
            <tr>
              <th data-sort="name" class="sortable">Movement</th>
              <th data-sort="count" class="sortable num">Uses</th>
              <th data-sort="kind" class="sortable">Kind</th>
              <th data-sort="stand_in" class="sortable">Stand-in</th>
              <th>Does</th>
              <th>Layers</th>
            </tr>
          </thead>
          <tbody>{''.join(tr_html)}</tbody>
        </table>
      </div>
    </section>
    """


def render_sheets_section(sheet_paths: list[Path]) -> str:
    cards = []
    for p in sheet_paths:
        if not p.is_file():
            continue
        md = p.read_text(encoding="utf8")
        cards.append(
            f'<details class="scene-card" open>'
            f'<summary class="scene-summary"><div class="scene-title-row">'
            f'<span class="scene-title">{esc(p.stem.replace("_", " ").title())}</span>'
            f'<span class="badge mono">{esc(p.name)}</span></div></summary>'
            f'<div class="scene-body md-content">{markdown_to_html(md)}</div>'
            f"</details>"
        )
    if not cards:
        return ""
    return f"""
    <section id="sec-sheets" class="section">
      <h2>Featured Character Sheets</h2>
      {''.join(cards)}
    </section>
    """


def render_gta_section(gta_path: Path) -> str:
    md = gta_path.read_text(encoding="utf8")
    return f"""
    <section id="sec-gta" class="section">
      <h2>GTA VI Comparison</h2>
      <div class="subpanel md-content">{markdown_to_html(md)}</div>
    </section>
    """


def render_unmatched_videos_section(videos: list[Path], html_dir: Path) -> str:
    if not videos:
        return ""
    cards = []
    for vp in videos:
        src = rel_media_url(vp, html_dir)
        cards.append(
            f'<div class="video-box"><h4>{esc(vp.stem)}</h4>'
            f'<video controls preload="metadata" src="{esc(src)}"></video></div>'
        )
    return f"""
    <section id="sec-videos" class="section">
      <h2>Rendered Engine Face Films</h2>
      <div class="video-grid">{''.join(cards)}</div>
    </section>
    """


# ---------------------------------------------------------------------------
# Full HTML assembly
# ---------------------------------------------------------------------------

CSS = """
:root {
  --bg: #f6f7f9;
  --surface: #ffffff;
  --surface-2: #f0f2f6;
  --border: #d8dee9;
  --text: #161b22;
  --muted: #57606a;
  --accent: #0969da;
  --accent-soft: #ddf4ff;
  --used-bg: #dafbe1;
  --used-fg: #116329;
  --omit-bg: #fff8c5;
  --omit-fg: #7d4e00;
  --disagree-bg: #ffebe9;
  --disagree-fg: #cf222e;
  --new-bg: #fbefff;
  --new-fg: #8250df;
  --mono: ui-monospace, SFMono-Regular, Menlo, Monaco, Consolas, monospace;
  --sans: -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, Inter, Helvetica, Arial, sans-serif;
}
[data-theme="dark"] {
  --bg: #0d1117;
  --surface: #161b22;
  --surface-2: #21262d;
  --border: #30363d;
  --text: #e6edf3;
  --muted: #8b949e;
  --accent: #58a6ff;
  --accent-soft: #1f334d;
  --used-bg: #12331f;
  --used-fg: #56d364;
  --omit-bg: #3b2c06;
  --omit-fg: #e3b341;
  --disagree-bg: #49161b;
  --disagree-fg: #ff7b72;
  --new-bg: #2e1d4a;
  --new-fg: #d2a8ff;
}
@media (prefers-color-scheme: dark) {
  :root:not([data-theme="light"]) {
    --bg: #0d1117;
    --surface: #161b22;
    --surface-2: #21262d;
    --border: #30363d;
    --text: #e6edf3;
    --muted: #8b949e;
    --accent: #58a6ff;
    --accent-soft: #1f334d;
    --used-bg: #12331f;
    --used-fg: #56d364;
    --omit-bg: #3b2c06;
    --omit-fg: #e3b341;
    --disagree-bg: #49161b;
    --disagree-fg: #ff7b72;
    --new-bg: #2e1d4a;
    --new-fg: #d2a8ff;
  }
}
* { box-sizing: border-box; }
html { scroll-behavior: smooth; }
body {
  margin: 0;
  font-family: var(--sans);
  background: var(--bg);
  color: var(--text);
  line-height: 1.5;
  display: flex;
  min-height: 100vh;
}
.sidebar {
  width: 260px;
  flex: 0 0 260px;
  background: var(--surface);
  border-right: 1px solid var(--border);
  padding: 1rem;
  position: sticky;
  top: 0;
  height: 100vh;
  overflow-y: auto;
  display: flex;
  flex-direction: column;
  gap: 0.75rem;
}
.brand { font-weight: 700; font-size: 1.05rem; letter-spacing: -0.01em; }
.nav-group { display: flex; flex-direction: column; gap: 0.25rem; }
.nav-heading {
  font-size: 0.72rem;
  text-transform: uppercase;
  letter-spacing: 0.06em;
  color: var(--muted);
  margin-top: 0.5rem;
}
.sidebar a {
  color: var(--text);
  text-decoration: none;
  padding: 0.35rem 0.55rem;
  border-radius: 6px;
  font-size: 0.88rem;
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}
.sidebar a:hover { background: var(--surface-2); color: var(--accent); }
.sidebar-actions { display: flex; gap: 0.4rem; flex-wrap: wrap; }
button.btn {
  background: var(--surface-2);
  color: var(--text);
  border: 1px solid var(--border);
  border-radius: 6px;
  padding: 0.35rem 0.6rem;
  font-size: 0.8rem;
  cursor: pointer;
}
button.btn:hover { border-color: var(--accent); color: var(--accent); }
main {
  flex: 1;
  min-width: 0;
  padding: 1.5rem 2rem 4rem;
  max-width: 1520px;
}
h1, h2, h3, h4 { margin-top: 0; line-height: 1.25; }
h2 {
  font-size: 1.45rem;
  border-bottom: 1px solid var(--border);
  padding-bottom: 0.4rem;
  margin-bottom: 1rem;
}
.section { margin-bottom: 2.5rem; }
.mono { font-family: var(--mono); }
.muted { color: var(--muted); }
.small-txt { font-size: 0.82rem; }
.kpi-grid {
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(210px, 1fr));
  gap: 0.85rem;
  margin-bottom: 1rem;
}
.kpi-card {
  background: var(--surface);
  border: 1px solid var(--border);
  border-radius: 10px;
  padding: 0.9rem 1rem;
}
.kpi-label { font-size: 0.78rem; color: var(--muted); text-transform: uppercase; letter-spacing: 0.04em; }
.kpi-value { font-size: 1.5rem; font-weight: 700; margin-top: 0.2rem; }
.kpi-value.small-val { font-size: 1.15rem; }
.kpi-sub { font-size: 0.8rem; color: var(--muted); margin-top: 0.15rem; }
.subpanel {
  background: var(--surface);
  border: 1px solid var(--border);
  border-radius: 10px;
  padding: 1rem 1.2rem;
  margin-bottom: 1rem;
}
.scene-card {
  background: var(--surface);
  border: 1px solid var(--border);
  border-radius: 10px;
  margin-bottom: 1.25rem;
  overflow: hidden;
}
.scene-summary {
  padding: 0.85rem 1.1rem;
  background: var(--surface-2);
  cursor: pointer;
  list-style: none;
  user-select: none;
}
.scene-summary::-webkit-details-marker { display: none; }
.scene-title-row { display: flex; flex-wrap: wrap; align-items: center; gap: 0.45rem; }
.scene-title { font-weight: 700; font-size: 1.05rem; margin-right: 0.25rem; }
.scene-body { padding: 1.1rem; }
.scene-meta-grid {
  background: var(--surface-2);
  border-radius: 8px;
  padding: 0.8rem 1rem;
  margin-bottom: 1rem;
  display: flex;
  flex-direction: column;
  gap: 0.35rem;
}
.beats-list { margin: 0.25rem 0 0 1.2rem; padding: 0; font-size: 0.9rem; }
.two-col {
  display: grid;
  grid-template-columns: minmax(320px, 1fr) minmax(360px, 1.15fr);
  gap: 1.2rem;
  align-items: start;
}
@media (max-width: 960px) {
  body { flex-direction: column; }
  .sidebar { width: 100%; height: auto; position: static; border-right: none; border-bottom: 1px solid var(--border); }
  .two-col { grid-template-columns: 1fr; }
}
.line-item {
  border: 1px solid var(--border);
  border-radius: 8px;
  padding: 0.75rem 0.9rem;
  margin-bottom: 0.75rem;
  background: var(--bg);
}
.line-meta { display: flex; flex-wrap: wrap; align-items: center; gap: 0.4rem; margin-bottom: 0.35rem; }
.node-tag { font-weight: 700; color: var(--accent); }
.dialogue-text { margin: 0.25rem 0 0.5rem; font-size: 0.97rem; }
.audio-row { display: flex; flex-wrap: wrap; align-items: center; gap: 0.5rem; margin: 0.35rem 0; }
.audio-row audio { height: 34px; max-width: 100%; }
.clip-name { font-size: 0.78rem; color: var(--muted); }
.writer-note {
  margin-top: 0.45rem;
  padding: 0.45rem 0.65rem;
  border-left: 3px solid var(--border);
  background: var(--surface);
  border-radius: 0 6px 6px 0;
  font-size: 0.86rem;
}
.writer-note.note-disagree { border-left-color: var(--disagree-fg); background: var(--disagree-bg); }
.note-text { margin-top: 0.2rem; }
.note-how { margin-top: 0.15rem; color: var(--muted); font-style: italic; }
.replies-list { margin: 0.4rem 0 0 1.1rem; padding: 0; font-size: 0.84rem; color: var(--muted); }
.script-pre {
  background: var(--bg);
  border: 1px solid var(--border);
  border-radius: 8px;
  padding: 0.9rem 1rem;
  overflow-x: auto;
  font-family: var(--mono);
  font-size: 0.82rem;
  line-height: 1.52;
  white-space: pre-wrap;
  word-break: break-word;
  margin: 0;
}
.script-line-head { font-weight: 700; color: var(--accent); }
.script-fact-note { color: var(--muted); }
.script-note-used { background: var(--used-bg); color: var(--used-fg); padding: 0 3px; border-radius: 3px; }
.script-note-omitted { background: var(--omit-bg); color: var(--omit-fg); padding: 0 3px; border-radius: 3px; }
.script-note-disagree { background: var(--disagree-bg); color: var(--disagree-fg); font-weight: 600; }
.badge {
  display: inline-block;
  padding: 0.12rem 0.48rem;
  border-radius: 999px;
  font-size: 0.74rem;
  font-weight: 600;
  background: var(--surface-2);
  border: 1px solid var(--border);
  color: var(--text);
}
.badge-team { background: var(--accent-soft); color: var(--accent); border-color: transparent; }
.badge-used { background: var(--used-bg); color: var(--used-fg); border-color: transparent; }
.badge-omitted { background: var(--omit-bg); color: var(--omit-fg); border-color: transparent; }
.badge-disagree { background: var(--disagree-bg); color: var(--disagree-fg); border-color: transparent; }
.badge-new { background: var(--new-bg); color: var(--new-fg); border-color: transparent; }
.viewer-box, .video-box {
  margin-top: 1rem;
  padding: 0.85rem 1rem;
  border: 1px solid var(--border);
  border-radius: 8px;
  background: var(--bg);
}
.viewer-score-bar { margin-bottom: 0.6rem; display: flex; flex-wrap: wrap; gap: 0.4rem; align-items: center; }
.viewer-dl { display: grid; grid-template-columns: 165px 1fr; gap: 0.3rem 0.8rem; margin: 0; font-size: 0.88rem; }
.viewer-dl dt { font-weight: 600; color: var(--muted); }
.viewer-dl dd { margin: 0; }
.video-box video { width: 100%; max-width: 720px; border-radius: 6px; background: #000; }
.video-grid { display: grid; grid-template-columns: repeat(auto-fit, minmax(320px, 1fr)); gap: 1rem; }
.blind-meta { margin-bottom: 0.6rem; font-size: 0.86rem; background: var(--surface-2); padding: 0.55rem 0.75rem; border-radius: 6px; }
.choice-bar {
  margin-top: 0.85rem;
  padding: 0.65rem 0.9rem;
  background: var(--surface-2);
  border-radius: 8px;
  display: flex;
  flex-wrap: wrap;
  gap: 1rem;
  align-items: center;
}
.cat-controls { display: flex; flex-wrap: wrap; gap: 0.65rem; align-items: center; margin-bottom: 0.8rem; }
.cat-controls input[type="search"], .cat-controls select {
  background: var(--surface);
  color: var(--text);
  border: 1px solid var(--border);
  border-radius: 6px;
  padding: 0.42rem 0.65rem;
  font-size: 0.88rem;
}
.cat-controls input[type="search"] { min-width: 260px; flex: 1; max-width: 420px; }
.check-label { font-size: 0.88rem; display: inline-flex; align-items: center; gap: 0.35rem; cursor: pointer; }
.table-wrap { overflow-x: auto; }
table { width: 100%; border-collapse: collapse; font-size: 0.88rem; background: var(--surface); }
th, td { text-align: left; padding: 0.55rem 0.7rem; border-bottom: 1px solid var(--border); vertical-align: top; }
th { background: var(--surface-2); font-weight: 600; }
th.sortable { cursor: pointer; user-select: none; }
th.sortable:hover { color: var(--accent); }
td.num, th.num { text-align: right; font-variant-numeric: tabular-nums; }
tr.row-new { background: color-mix(in srgb, var(--new-bg) 45%, var(--surface)); }
.md-content h1 { font-size: 1.35rem; }
.md-content h2 { font-size: 1.15rem; margin-top: 1.1rem; }
.md-content h3 { font-size: 1rem; margin-top: 0.9rem; }
.md-content blockquote {
  margin: 0.6rem 0;
  padding: 0.4rem 0.9rem;
  border-left: 3px solid var(--accent);
  background: var(--surface-2);
  border-radius: 0 6px 6px 0;
}
.md-content pre { background: var(--bg); padding: 0.75rem; border-radius: 6px; overflow-x: auto; border: 1px solid var(--border); }
.md-content code { font-family: var(--mono); font-size: 0.86em; background: var(--surface-2); padding: 0.1rem 0.3rem; border-radius: 4px; }
.md-content pre code { background: none; padding: 0; }
"""

JS = """
(function() {
  const root = document.documentElement;
  const savedTheme = localStorage.getItem('kjk-review-theme');
  if (savedTheme) root.setAttribute('data-theme', savedTheme);

  const themeBtn = document.getElementById('btn-theme');
  if (themeBtn) {
    themeBtn.addEventListener('click', () => {
      const cur = root.getAttribute('data-theme');
      const next = cur === 'dark' ? 'light' : 'dark';
      root.setAttribute('data-theme', next);
      localStorage.setItem('kjk-review-theme', next);
    });
  }

  const expandBtn = document.getElementById('btn-expand');
  const collapseBtn = document.getElementById('btn-collapse');
  if (expandBtn) {
    expandBtn.addEventListener('click', () => {
      document.querySelectorAll('details.scene-card').forEach(d => { d.open = true; });
    });
  }
  if (collapseBtn) {
    collapseBtn.addEventListener('click', () => {
      document.querySelectorAll('details.scene-card').forEach(d => { d.open = false; });
    });
  }

  // Catalogue search, filter, and sort
  const table = document.getElementById('cat-table');
  if (table) {
    const tbody = table.querySelector('tbody');
    const search = document.getElementById('cat-search');
    const kindSel = document.getElementById('cat-kind');
    const onlyNew = document.getElementById('cat-only-new');
    const shownEl = document.getElementById('cat-shown-count');
    let sortKey = 'count';
    let sortAsc = false;

    const applyFilter = () => {
      const q = (search.value || '').trim().toLowerCase();
      const k = kindSel.value;
      const n = onlyNew.checked;
      let shown = 0;
      Array.from(tbody.rows).forEach(row => {
        const text = row.textContent.toLowerCase();
        const ok = (!q || text.includes(q)) && (!k || row.dataset.kind === k) && (!n || row.dataset.new === '1');
        row.style.display = ok ? '' : 'none';
        if (ok) shown++;
      });
      if (shownEl) shownEl.textContent = shown + ' shown';
    };

    const applySort = (key) => {
      if (sortKey === key) sortAsc = !sortAsc;
      else { sortKey = key; sortAsc = key !== 'count'; }
      const rows = Array.from(tbody.rows);
      rows.sort((a, b) => {
        if (key === 'count') {
          const diff = Number(a.dataset.count) - Number(b.dataset.count);
          return sortAsc ? diff : -diff;
        }
        const colIdx = { name: 0, kind: 2, stand_in: 3 }[key] || 0;
        const va = a.cells[colIdx].textContent.trim().toLowerCase();
        const vb = b.cells[colIdx].textContent.trim().toLowerCase();
        return sortAsc ? va.localeCompare(vb) : vb.localeCompare(va);
      });
      rows.forEach(r => tbody.appendChild(r));
    };

    [search, kindSel, onlyNew].forEach(el => {
      if (el) el.addEventListener('input', applyFilter);
      if (el) el.addEventListener('change', applyFilter);
    });
    table.querySelectorAll('th.sortable').forEach(th => {
      th.addEventListener('click', () => applySort(th.dataset.sort));
    });
  }

  // Persist blind choices in localStorage
  document.querySelectorAll('.choice-bar').forEach(bar => {
    const key = 'kjk-blind-' + bar.dataset.pair;
    const saved = localStorage.getItem(key);
    if (saved) {
      const input = bar.querySelector('input[value="' + saved + '"]');
      if (input) input.checked = true;
    }
    bar.addEventListener('change', e => {
      if (e.target && e.target.name) localStorage.setItem(key, e.target.value);
    });
  });
})();
"""


def generate_page(
    scenes_root: Path,
    out_path: Path,
    pilot_manifest: Path | None = None,
    catalogue_path: Path | None = None,
    sheets: list[Path] | None = None,
    benchmark_path: Path | None = None,
    blind_compare: Path | None = None,
    split_compare: Path | None = None,
    gta_review: Path | None = None,
    videos: list[Path] | None = None,
) -> dict[str, Any]:
    """Build and write the complete self-contained HTML review page."""
    out_path = out_path.expanduser().resolve()
    out_path.parent.mkdir(parents=True, exist_ok=True)
    html_dir = out_path.parent

    video_paths = [p.expanduser().resolve() for p in (videos or []) if p.expanduser().exists()]
    scenes, parsed_logs, unmatched_videos = load_pilot_scenes(scenes_root, pilot_manifest, video_paths)
    bench = build_benchmark_summary(scenes, parsed_logs, benchmark_path)
    cat, cat_rows = collect_catalogue_rows(catalogue_path, scenes_root, scenes)

    nav_links: list[str] = [
        '<a href="#sec-overview">Overview &amp; Benchmark</a>',
        f'<a href="#sec-scenes">Pilot Scenes ({len(scenes)})</a>',
    ]

    sections: list[str] = [render_overview_section(bench, len(scenes))]

    # Pilot scenes section
    scene_cards = [render_scene_card(rec, cat, scenes_root, html_dir) for rec in scenes]
    sections.append(
        f'<section id="sec-scenes" class="section">'
        f"<h2>Pilot Scenes</h2>"
        + ("".join(scene_cards) if scene_cards else '<p class="muted">No pilot scenes found.</p>')
        + "</section>"
    )

    blind_key_path: Path | None = None
    if blind_compare is not None and blind_compare.is_file():
        nav_links.append('<a href="#sec-blind">Blind Comparison</a>')
        blind_html, blind_key_path = render_blind_compare_section(blind_compare, out_path, cat)
        sections.append(blind_html)

    if split_compare is not None and split_compare.is_file():
        nav_links.append('<a href="#sec-split">1-Job vs 3-Job Split</a>')
        sections.append(render_split_compare_section(split_compare, cat))

    nav_links.append(f'<a href="#sec-catalogue">Catalogue ({len(cat_rows)})</a>')
    sections.append(render_catalogue_section(cat, cat_rows))

    sheet_paths = [p.expanduser().resolve() for p in (sheets or []) if p.expanduser().is_file()]
    if sheet_paths:
        nav_links.append(f'<a href="#sec-sheets">Character Sheets ({len(sheet_paths)})</a>')
        sections.append(render_sheets_section(sheet_paths))

    if gta_review is not None and gta_review.is_file():
        nav_links.append('<a href="#sec-gta">GTA VI Comparison</a>')
        sections.append(render_gta_section(gta_review))

    if unmatched_videos:
        nav_links.append(f'<a href="#sec-videos">Face Films ({len(unmatched_videos)})</a>')
        sections.append(render_unmatched_videos_section(unmatched_videos, html_dir))

    scene_nav_links = [
        f'<a href="#scene-{esc(rec["slug"])}" title="{esc(rec["title"])}">{esc(rec["title"])}</a>'
        for rec in scenes
    ]

    page_title = f"Scene Direction Pilot Review — {out_path.stem}"
    full_html = f"""<!DOCTYPE html>
<html lang="en">
<head>
  <meta charset="utf-8">
  <meta name="viewport" content="width=device-width, initial-scale=1">
  <title>{esc(page_title)}</title>
  <style>{CSS}</style>
</head>
<body>
  <aside class="sidebar">
    <div class="brand">KJK Scene Direction</div>
    <div class="sidebar-actions">
      <button id="btn-theme" class="btn" type="button">Toggle Theme</button>
      <button id="btn-expand" class="btn" type="button">Expand All</button>
      <button id="btn-collapse" class="btn" type="button">Collapse All</button>
    </div>
    <nav class="nav-group" aria-label="Sections">
      <div class="nav-heading">Sections</div>
      {''.join(nav_links)}
    </nav>
    <nav class="nav-group" aria-label="Pilot Scenes">
      <div class="nav-heading">Scenes ({len(scenes)})</div>
      {''.join(scene_nav_links)}
    </nav>
  </aside>
  <main>
    <h1>{esc(page_title)}</h1>
    {''.join(sections)}
  </main>
  <script>{JS}</script>
</body>
</html>
"""
    out_path.write_text(full_html, encoding="utf8")

    return {
        "out": out_path,
        "scenes_count": len(scenes),
        "catalogue_count": len(cat_rows),
        "sheets_count": len(sheet_paths),
        "blind_key": blind_key_path,
    }


def parse_args(argv: list[str] | None = None) -> argparse.Namespace:
    parser = argparse.ArgumentParser(
        description="Generate a self-contained local HTML review page for pilot scenes."
    )
    parser.add_argument("--scenes-root", type=Path, required=True, help="Root directory of scenes / jobs / clips.")
    parser.add_argument("--out", type=Path, required=True, help="Output HTML file path.")
    parser.add_argument("--pilot-manifest", type=Path, default=None, help="Optional pilot manifest JSON.")
    parser.add_argument("--catalogue", type=Path, default=None, help="Catalogue JSON file.")
    parser.add_argument("--sheets", type=Path, nargs="*", default=[], help="Character sheet Markdown files.")
    parser.add_argument("--benchmark", type=Path, default=None, help="Optional benchmark JSON file.")
    parser.add_argument("--blind-compare", type=Path, default=None, help="Optional blind comparison JSON.")
    parser.add_argument("--split-compare", type=Path, default=None, help="Optional 1-job vs 3-job comparison JSON.")
    parser.add_argument("--gta-review", type=Path, default=None, help="Optional GTA VI comparison Markdown file.")
    parser.add_argument("--videos", type=Path, nargs="*", default=[], help="Optional rendered engine face film videos.")
    return parser.parse_args(argv)


def main(argv: list[str] | None = None) -> int:
    args = parse_args(argv)
    res = generate_page(
        scenes_root=args.scenes_root,
        out_path=args.out,
        pilot_manifest=args.pilot_manifest,
        catalogue_path=args.catalogue,
        sheets=args.sheets,
        benchmark_path=args.benchmark,
        blind_compare=args.blind_compare,
        split_compare=args.split_compare,
        gta_review=args.gta_review,
        videos=args.videos,
    )
    print(
        f"Wrote {res['out']} ({res['scenes_count']} scene(s), "
        f"{res['catalogue_count']} catalogue moves, {res['sheets_count']} sheet(s))"
    )
    if res["blind_key"]:
        print(f"Wrote blind answer key to {res['blind_key']}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
