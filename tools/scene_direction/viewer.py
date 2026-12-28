"""Compares silent-viewer answers (BRIEFS.md) with a directed scene.

    python viewer.py check <viewer.json> <scene.json> <facts.json> [--key viewer_key.json] [--json]
    python viewer.py summary <jobs_dir> [--json]
"""

from __future__ import annotations

import argparse
import json
import re
import sys
from pathlib import Path
from typing import Any

NONE_WORDS = frozenset({"", "none", "nobody", "no one", "no-one", "noone", "neither", "null"})


def cast_letters(scene: dict) -> dict[str, str]:
    """Maps cast slugs to silent-viewer letters identically to show_scene.py.

    Person A is never the player, because nobody decides who the player is.
    """
    order = sorted(scene["cast"], key=lambda who: scene["cast"][who]["binding"]["kind"] == "player")
    return {who: chr(65 + i) for i, who in enumerate(order)}


def normalize_person(value: Any) -> str | None:
    """Normalizes answers like 'Person A' or 'A' to 'A', and 'nobody'/None to None.

    Unrecognized non-empty strings (e.g. 'I cannot see it') are returned as
    stripped lowercase text so they do not accidentally match None or a letter.
    """
    if value is None:
        return None
    if not isinstance(value, str):
        return str(value).strip()
    text = value.strip()
    low = text.lower().rstrip(".")
    if low in NONE_WORDS:
        return None
    match = re.fullmatch(r"\(?\s*(?:person\s+)?([a-z])\s*\)?\.?", low)
    if match:
        return match.group(1).upper()
    return low


def normalize_node(value: Any) -> str | None:
    """Normalizes a line node reference such as 'E12' or 'Line E12 (turn)' to 'E12'."""
    if value is None:
        return None
    if not isinstance(value, str):
        return str(value).strip()
    text = value.strip()
    low = text.lower().rstrip(".")
    if low in NONE_WORDS or low in {"no turn", "none / no turn"}:
        return None
    match = re.search(r"\b(e\d+)\b", text, re.IGNORECASE)
    if match:
        return match.group(1).upper()
    return low


def normalize_description(value: Any) -> int | None:
    """Normalizes a 1-based description choice (e.g. 3, '3', 'Description 3') to int."""
    if value is None or isinstance(value, bool):
        return None
    if isinstance(value, int):
        return value
    if isinstance(value, str):
        text = value.strip()
        if text.lower().rstrip(".") in NONE_WORDS:
            return None
        match = re.fullmatch(r"(?:description\s*|option\s*|#)?(\d+)\.?", text, re.IGNORECASE)
        if match:
            return int(match.group(1))
    return None


def _fmt_val(value: Any) -> str:
    return "none" if value is None else str(value)


def score_one(
    viewer_data: dict,
    scene: dict,
    facts: dict | None = None,
    key_data: dict | None = None,
) -> dict:
    """Compares silent viewer answers against a scene (and optional description key)."""
    letters = cast_letters(scene)
    beats = scene.get("beats") or []
    start_slug = beats[0]["leads"] if beats else None
    end_slug = beats[-1]["leads"] if beats else None

    expected_start = letters.get(start_slug) if start_slug is not None else None
    expected_end = letters.get(end_slug) if end_slug is not None else None
    expected_turn = scene.get("turn")

    got_start = normalize_person(viewer_data.get("leads_at_start"))
    got_end = normalize_person(viewer_data.get("leads_at_end"))
    got_turn = normalize_node(viewer_data.get("turn"))
    got_desc = normalize_description(viewer_data.get("description"))

    leads_at_start_ok = got_start == expected_start
    leads_at_end_ok = got_end == expected_end
    turn_exact = got_turn == expected_turn

    line_order = [line["node"] for line in scene.get("lines", [])]
    if not line_order and facts:
        line_order = [line["node"] for line in facts.get("lines", [])]
    node_index = {node: idx for idx, node in enumerate(line_order)}

    turn_distance: int | None
    if turn_exact:
        turn_near = True
        turn_distance = 0
    elif expected_turn is not None and got_turn is not None and expected_turn in node_index and got_turn in node_index:
        turn_distance = abs(node_index[got_turn] - node_index[expected_turn])
        turn_near = turn_distance <= 1
    else:
        turn_distance = None
        turn_near = False

    has_key = key_data is not None and "answer" in key_data and key_data["answer"] is not None
    expected_desc = normalize_description(key_data["answer"]) if has_key else None
    description_ok: bool | None = (got_desc == expected_desc) if has_key else None

    points = [
        1.0 if leads_at_start_ok else 0.0,
        1.0 if leads_at_end_ok else 0.0,
        1.0 if turn_exact else (0.5 if turn_near else 0.0),
    ]
    if description_ok is not None:
        points.append(1.0 if description_ok else 0.0)
    score = round(sum(points) / len(points), 4)

    scene_id = scene.get("meta", {}).get("scene", "unknown")
    parts = [
        f"start={'OK' if leads_at_start_ok else 'MISS'}({_fmt_val(got_start)}/{_fmt_val(expected_start)})",
        f"end={'OK' if leads_at_end_ok else 'MISS'}({_fmt_val(got_end)}/{_fmt_val(expected_end)})",
        f"turn={'EXACT' if turn_exact else ('NEAR' if turn_near else 'MISS')}({_fmt_val(got_turn)}/{_fmt_val(expected_turn)})",
    ]
    if description_ok is not None:
        parts.append(f"desc={'OK' if description_ok else 'MISS'}({_fmt_val(got_desc)}/{_fmt_val(expected_desc)})")
    summary = f"{scene_id}: score={score:.2f} | " + ", ".join(parts)

    return {
        "scene": scene_id,
        "cast_letters": letters,
        "expected": {
            "leads_at_start": expected_start,
            "leads_at_end": expected_end,
            "turn": expected_turn,
            "description": expected_desc,
        },
        "got": {
            "leads_at_start": got_start,
            "leads_at_end": got_end,
            "turn": got_turn,
            "description": got_desc,
        },
        "checks": {
            "leads_at_start": leads_at_start_ok,
            "leads_at_end": leads_at_end_ok,
            "turn_exact": turn_exact,
            "turn_near": turn_near,
            "description": description_ok,
        },
        "leads_at_start_ok": leads_at_start_ok,
        "leads_at_end_ok": leads_at_end_ok,
        "turn_exact": turn_exact,
        "turn_near": turn_near,
        "description_ok": description_ok,
        "turn_distance": turn_distance,
        "score": score,
        "summary": summary,
    }


def _find_key_file(scene_dir: Path) -> Path | None:
    for candidate in (scene_dir / "viewer_key.json", scene_dir / "briefs" / "viewer_key.json"):
        if candidate.is_file():
            return candidate
    return None


def summarize_jobs(jobs_dir: Path) -> dict:
    """Aggregates silent viewer pass rates across all jobs containing viewer.json."""
    jobs_root = Path(jobs_dir)
    results: list[dict] = []
    skipped: list[dict] = []

    for viewer_path in sorted(jobs_root.rglob("viewer.json")):
        scene_dir = viewer_path.parent
        rel_path = str(viewer_path.relative_to(jobs_root))
        scene_path = scene_dir / "scene.json"
        facts_path = scene_dir / "facts.json"
        if not scene_path.is_file():
            skipped.append({"path": rel_path, "reason": "missing scene.json"})
            continue
        try:
            viewer_data = json.loads(viewer_path.read_text("utf8"))
            scene_data = json.loads(scene_path.read_text("utf8"))
            facts_data = json.loads(facts_path.read_text("utf8")) if facts_path.is_file() else None
            key_path = _find_key_file(scene_dir)
            key_data = json.loads(key_path.read_text("utf8")) if key_path else None
            scored = score_one(viewer_data, scene_data, facts_data, key_data)
            scored["path"] = rel_path
            results.append(scored)
        except (OSError, json.JSONDecodeError, KeyError, TypeError) as exc:
            skipped.append({"path": rel_path, "reason": str(exc)})

    total = len(results)

    def rate(hits: int, denom: int) -> dict:
        return {
            "hits": hits,
            "total": denom,
            "rate": round(hits / denom, 4) if denom else None,
        }

    desc_scored = [r for r in results if r["description_ok"] is not None]
    mean_score = round(sum(r["score"] for r in results) / total, 4) if total else None

    return {
        "jobs_dir": str(jobs_root),
        "total_scenes": total,
        "skipped_count": len(skipped),
        "skipped": skipped,
        "mean_score": mean_score,
        "rates": {
            "leads_at_start": rate(sum(1 for r in results if r["leads_at_start_ok"]), total),
            "leads_at_end": rate(sum(1 for r in results if r["leads_at_end_ok"]), total),
            "turn_exact": rate(sum(1 for r in results if r["turn_exact"]), total),
            "turn_near": rate(sum(1 for r in results if r["turn_near"]), total),
            "description": rate(sum(1 for r in desc_scored if r["description_ok"]), len(desc_scored)),
        },
        "scenes": results,
    }


def _format_check(result: dict) -> str:
    lines = [
        f"Scene: {result['scene']}",
        "Cast: " + ", ".join(f"{letter}={who}" for who, letter in result["cast_letters"].items()),
        f"  leads_at_start : expected={_fmt_val(result['expected']['leads_at_start'])}  got={_fmt_val(result['got']['leads_at_start'])}  [{'PASS' if result['leads_at_start_ok'] else 'FAIL'}]",
        f"  leads_at_end   : expected={_fmt_val(result['expected']['leads_at_end'])}  got={_fmt_val(result['got']['leads_at_end'])}  [{'PASS' if result['leads_at_end_ok'] else 'FAIL'}]",
        f"  turn           : expected={_fmt_val(result['expected']['turn'])}  got={_fmt_val(result['got']['turn'])}  [{'EXACT' if result['turn_exact'] else ('NEAR' if result['turn_near'] else 'FAIL')}]",
    ]
    if result["description_ok"] is not None:
        lines.append(
            f"  description    : expected={_fmt_val(result['expected']['description'])}  got={_fmt_val(result['got']['description'])}  [{'PASS' if result['description_ok'] else 'FAIL'}]"
        )
    lines.append(f"Score: {result['score']:.2f}")
    lines.append(result["summary"])
    return "\n".join(lines)


def _format_summary(report: dict) -> str:
    def pct(entry: dict) -> str:
        if entry["total"] == 0 or entry["rate"] is None:
            return "n/a (0/0)"
        return f"{entry['rate'] * 100:.1f}% ({entry['hits']}/{entry['total']})"

    rates = report["rates"]
    mean_str = f"{report['mean_score']:.2f}" if report["mean_score"] is not None else "n/a"
    lines = [
        f"Silent viewer summary: {report['jobs_dir']}",
        f"Scenes scored: {report['total_scenes']} (skipped: {report['skipped_count']})",
        f"Mean score   : {mean_str}",
        f"  leads_at_start : {pct(rates['leads_at_start'])}",
        f"  leads_at_end   : {pct(rates['leads_at_end'])}",
        f"  turn_exact     : {pct(rates['turn_exact'])}",
        f"  turn_near (±1) : {pct(rates['turn_near'])}",
        f"  description    : {pct(rates['description'])}",
    ]
    if report["scenes"]:
        lines.append("")
        for item in report["scenes"]:
            lines.append(f"  {item['summary']}")
    return "\n".join(lines)


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Score silent viewer answers against directed scenes.")
    sub = parser.add_subparsers(dest="command", required=True)

    p_check = sub.add_parser("check", help="Compare one viewer.json against scene.json and facts.json.")
    p_check.add_argument("viewer_json", type=Path)
    p_check.add_argument("scene_json", type=Path)
    p_check.add_argument("facts_json", type=Path)
    p_check.add_argument("--key", type=Path, default=None, help="Optional viewer_key.json with expected description.")
    p_check.add_argument("--json", action="store_true", dest="as_json", help="Print JSON output.")

    p_summary = sub.add_parser("summary", help="Aggregate silent viewer pass rates across a jobs directory.")
    p_summary.add_argument("jobs_dir", type=Path)
    p_summary.add_argument("--json", action="store_true", dest="as_json", help="Print JSON output.")

    args = parser.parse_args(argv)

    if args.command == "check":
        viewer_data = json.loads(args.viewer_json.read_text("utf8"))
        scene_data = json.loads(args.scene_json.read_text("utf8"))
        facts_data = json.loads(args.facts_json.read_text("utf8"))
        key_data = json.loads(args.key.read_text("utf8")) if args.key else None
        result = score_one(viewer_data, scene_data, facts_data, key_data)
        if args.as_json:
            print(json.dumps(result, indent=2))
        else:
            print(_format_check(result))
        return 0

    if args.command == "summary":
        report = summarize_jobs(args.jobs_dir)
        if args.as_json:
            print(json.dumps(report, indent=2))
        else:
            print(_format_summary(report))
        return 0

    return 1


if __name__ == "__main__":
    sys.exit(main())
