"""Exports speaker face cues from directed scene files into engine line files.

    python export_faces.py --scenes PATH [PATH ...] --facts-root DIR --lines-dir DIR [--out-moods DIR] [--pack MOD_DIR]

Per FORMAT.md ch. 8 and docs/FACE.md ("Lines without a handwritten script"):
- Reads directed scene.json files and matching facts.json files.
- For each spoken voiced line (voice != null and voice_kind == "spoken"), converts
  speaker face cues into integer-word-indexed `moods` entries (omitting `stress`).
- Updates `<lines_dir>/<voice>.json` in place, preserving all measured voice data.
- Optionally writes standalone moods JSON files to `--out-moods DIR`.
- Optionally packs `<lines_dir>` into `<mod_dir>/lines/<voice>.kjkline` via `tools/face_lines/pack.py`.
"""
from __future__ import annotations

import argparse
import importlib.util
import json
import logging
import sys
from pathlib import Path
from typing import Any

log = logging.getLogger("export_faces")

SKIP_JSON_NAMES = {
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


def is_scene_dict(data: Any) -> bool:
    """Return True if parsed JSON looks like a directed scene file."""
    return (
        isinstance(data, dict)
        and isinstance(data.get("meta"), dict)
        and isinstance(data.get("lines"), list)
        and "format" in data
        and "cast" in data
    )


def discover_scene_files(scene_paths: list[Path]) -> list[Path]:
    """Expand files and directories into a sorted, deduplicated list of scene JSON paths."""
    found: list[Path] = []
    seen: set[Path] = set()
    for raw in scene_paths:
        path = raw.expanduser().resolve()
        if path.is_file():
            if path not in seen:
                seen.add(path)
                found.append(path)
        elif path.is_dir():
            for candidate in sorted(path.rglob("*.json")):
                if candidate.name in SKIP_JSON_NAMES or candidate.name.endswith(".facts.json"):
                    continue
                if candidate.resolve() in seen:
                    continue
                try:
                    data = json.loads(candidate.read_text(encoding="utf8"))
                except (OSError, json.JSONDecodeError):
                    continue
                if is_scene_dict(data):
                    seen.add(candidate.resolve())
                    found.append(candidate.resolve())
        else:
            log.warning("Scene path does not exist: %s", raw)
    return found


def find_facts_file(scene_path: Path, scene: dict[str, Any], facts_root: Path | None) -> Path | None:
    """Locate the matching facts.json for a directed scene."""
    meta = scene.get("meta", {})
    game = meta.get("game", "")
    module = meta.get("module", "")
    dlg = meta.get("dlg", "")
    scene_name = meta.get("scene", scene_path.stem)

    candidates: list[Path] = []
    if facts_root is not None:
        root = facts_root.expanduser().resolve()
        if root.is_file():
            candidates.append(root)
        else:
            if game and module and dlg and scene_name:
                candidates.append(root / game / module / dlg / f"{scene_name}.json")
                candidates.append(root / game / module / dlg / f"{scene_name}.facts.json")
            if scene_name:
                candidates.append(root / f"{scene_name}.facts.json")
                candidates.append(root / f"{scene_name}.json")
            candidates.append(root / f"{scene_path.stem}.facts.json")
            candidates.append(root / "facts.json")

    # Sibling conventions (jobs/<job>/<scene>/scene.json -> facts.json, or scene.example.json -> scene.example.facts.json)
    candidates.append(scene_path.with_name("facts.json"))
    candidates.append(scene_path.with_suffix(".facts.json"))
    if scene_name:
        candidates.append(scene_path.with_name(f"{scene_name}.facts.json"))

    for cand in candidates:
        if cand.is_file():
            return cand
    return None


def anchor_to_word_index(
    at: Any,
    words: list[list[Any]],
    heard: list[dict[str, Any]],
    duration_s: float,
) -> int | None:
    """Convert a FORMAT.md moment anchor into a 0-based integer word index.

    Rules:
    - int -> `at` (clamped to valid word range when words exist)
    - "start" -> 0
    - "end" -> max(0, len(words) - 1)
    - {"heard": id} -> first word with start_s >= second (or last word if after all words)
    - {"frac": f} -> word nearest to f * duration_s
    """
    n_words = len(words)
    last_idx = max(0, n_words - 1)

    if isinstance(at, int) and not isinstance(at, bool):
        if n_words == 0:
            return max(0, at)
        return max(0, min(at, last_idx))

    if isinstance(at, str):
        if at == "start":
            return 0
        if at == "end":
            return last_idx
        log.warning("Unknown string anchor %r", at)
        return None

    if isinstance(at, dict):
        if "heard" in at:
            heard_id = at["heard"]
            match = next((h for h in heard if h.get("id") == heard_id), None)
            if match is None:
                log.warning("Heard anchor %r not found in line['heard']", heard_id)
                return None
            second = float(match["second"])
            if n_words == 0:
                return 0
            for idx, word in enumerate(words):
                start_s = float(word[1])
                if start_s >= second:
                    return idx
            return last_idx

        if "frac" in at:
            frac = float(at["frac"])
            if n_words == 0:
                return 0
            target_s = frac * float(duration_s)
            best_idx = 0
            best_dist = float("inf")
            for idx, word in enumerate(words):
                start_s = float(word[1])
                end_s = float(word[2]) if len(word) > 2 else start_s
                mid_s = 0.5 * (start_s + end_s)
                dist = abs(mid_s - target_s)
                if dist < best_dist:
                    best_dist = dist
                    best_idx = idx
            return best_idx

    log.warning("Unsupported anchor %r", at)
    return None


def build_line_moods(
    line: dict[str, Any],
    words: list[list[Any]],
    duration_s: float | None = None,
) -> list[dict[str, Any]]:
    """Extract sorted, deduplicated speaker `moods` entries for one scene line.

    - Filters `line["face"]` to cues where `cue["who"] == line["speaker"]`.
    - Omits `stress`, `nuance`, and `who`.
    - Later cue wins when multiple cues map to the same word index.
    """
    speaker = line.get("speaker")
    heard = line.get("heard") or []
    dur = float(duration_s if duration_s is not None else line.get("duration_s", 0.0))

    by_word: dict[int, dict[str, Any]] = {}
    for cue in line.get("face") or []:
        if cue.get("who") != speaker:
            continue
        word_idx = anchor_to_word_index(cue.get("at"), words, heard, dur)
        if word_idx is None:
            continue
        entry: dict[str, Any] = {
            "at": word_idx,
            "feel": {k: float(v) for k, v in (cue.get("feel") or {}).items()},
        }
        if cue.get("way"):
            entry["way"] = cue["way"]
        by_word[word_idx] = entry

    return [by_word[idx] for idx in sorted(by_word)]


def resolve_line_file(lines_dir: Path, voice: str) -> Path | None:
    """Find `<lines_dir>/<voice>.json` (checking exact case then lowercase)."""
    exact = lines_dir / f"{voice}.json"
    if exact.is_file():
        return exact
    lower = lines_dir / f"{voice.lower()}.json"
    if lower.is_file():
        return lower
    return None


def load_pack_module() -> Any:
    """Import `tools/face_lines/pack.py` cleanly without mutating sys.path."""
    pack_path = Path(__file__).resolve().parent.parent / "face_lines" / "pack.py"
    if not pack_path.is_file():
        raise FileNotFoundError(f"pack.py not found at {pack_path}")
    spec = importlib.util.spec_from_file_location("kjk_face_lines_pack", pack_path)
    if spec is None or spec.loader is None:
        raise ImportError(f"Could not load spec for {pack_path}")
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod


def export_faces(
    scene_paths: list[Path],
    facts_root: Path | None,
    lines_dir: Path,
    out_moods: Path | None = None,
    pack_dir: Path | None = None,
) -> dict[str, Any]:
    """Export speaker face cues from directed scenes into engine line files.

    Returns a summary dictionary with counts and lists of processed/missing voices.
    """
    lines_dir = lines_dir.expanduser().resolve()
    if out_moods is not None:
        out_moods = out_moods.expanduser().resolve()
        out_moods.mkdir(parents=True, exist_ok=True)

    discovered = discover_scene_files(scene_paths)
    updated: list[str] = []
    missing_line_files: list[str] = []
    moods_written: list[str] = []
    exported_moods: dict[str, list[dict[str, Any]]] = {}
    warnings: list[str] = []
    skipped_lines = 0

    for scene_path in discovered:
        scene = json.loads(scene_path.read_text(encoding="utf8"))
        facts_path = find_facts_file(scene_path, scene, facts_root)
        facts_by_node: dict[str, dict[str, Any]] = {}
        if facts_path is not None:
            facts = json.loads(facts_path.read_text(encoding="utf8"))
            facts_by_node = {fl["node"]: fl for fl in facts.get("lines", [])}
        else:
            msg = f"No facts file found for scene {scene_path}"
            log.warning(msg)
            warnings.append(msg)

        scene_id = scene.get("meta", {}).get("scene", scene_path.stem)

        for line in scene.get("lines", []):
            voice = line.get("voice")
            voice_kind = line.get("voice_kind")
            if not voice or voice_kind != "spoken":
                skipped_lines += 1
                continue

            fact_line = facts_by_node.get(line.get("node", ""))
            line_file = resolve_line_file(lines_dir, voice)
            existing_data: dict[str, Any] | None = None
            if line_file is not None:
                existing_data = json.loads(line_file.read_text(encoding="utf8"))

            words: list[list[Any]] = []
            if fact_line and fact_line.get("words"):
                words = fact_line["words"]
            elif existing_data and existing_data.get("words"):
                words = existing_data["words"]

            duration_s = line.get("duration_s")
            if duration_s is None and fact_line:
                duration_s = fact_line.get("duration_s")
            if duration_s is None and existing_data:
                duration_s = existing_data.get("length")
            if duration_s is None:
                duration_s = float(words[-1][2]) if words and len(words[-1]) > 2 else 0.0

            moods = build_line_moods(line, words, duration_s=float(duration_s))

            if voice in exported_moods and exported_moods[voice] != moods:
                msg = f"Voice {voice!r} appears in multiple lines with different moods (latest from {scene_id}:{line.get('node')})"
                log.warning(msg)
                warnings.append(msg)
            exported_moods[voice] = moods

            if line_file is not None and existing_data is not None:
                existing_data["moods"] = moods
                line_file.write_text(
                    json.dumps(existing_data, indent=1, ensure_ascii=False) + "\n",
                    encoding="utf8",
                )
                updated.append(voice)
            else:
                msg = f"Line file not found for voice {voice!r} in {lines_dir}"
                log.warning(msg)
                warnings.append(msg)
                missing_line_files.append(voice)

            if out_moods is not None:
                mood_path = out_moods / f"{voice}.json"
                payload = {
                    "voice": voice,
                    "scene": scene_id,
                    "node": line.get("node"),
                    "moods": moods,
                }
                mood_path.write_text(
                    json.dumps(payload, indent=1, ensure_ascii=False) + "\n",
                    encoding="utf8",
                )
                moods_written.append(voice)

    packed_count = 0
    if pack_dir is not None:
        pack_dir = pack_dir.expanduser().resolve()
        pack_mod = load_pack_module()
        pack_mod.main(lines_dir, pack_dir)
        out_lines = pack_dir / "lines"
        if out_lines.is_dir():
            packed_count = len(list(out_lines.glob("*.kjkline")))

    return {
        "scenes_processed": len(discovered),
        "updated": updated,
        "missing_line_files": missing_line_files,
        "moods_written": moods_written,
        "skipped_lines": skipped_lines,
        "packed_count": packed_count,
        "warnings": warnings,
        "exported_moods": exported_moods,
    }


def parse_args(argv: list[str] | None = None) -> argparse.Namespace:
    parser = argparse.ArgumentParser(
        description="Export directed speaker face cues into engine line files (moods)."
    )
    parser.add_argument(
        "--scenes",
        type=Path,
        nargs="+",
        required=True,
        help="Directed scene JSON files or directories to scan recursively.",
    )
    parser.add_argument(
        "--facts-root",
        type=Path,
        default=None,
        help="Root directory of facts JSON files (or a single facts file).",
    )
    parser.add_argument(
        "--lines-dir",
        type=Path,
        required=True,
        help="Directory containing <voice>.json line files to update in place.",
    )
    parser.add_argument(
        "--out-moods",
        type=Path,
        default=None,
        help="Optional directory to write standalone <voice>.json moods files.",
    )
    parser.add_argument(
        "--pack",
        type=Path,
        default=None,
        help="Optional mod output directory to pack lines/<voice>.kjkline via tools/face_lines/pack.py.",
    )
    return parser.parse_args(argv)


def main(argv: list[str] | None = None) -> int:
    logging.basicConfig(level=logging.INFO, format="%(levelname)s: %(message)s")
    args = parse_args(argv)
    summary = export_faces(
        scene_paths=args.scenes,
        facts_root=args.facts_root,
        lines_dir=args.lines_dir,
        out_moods=args.out_moods,
        pack_dir=args.pack,
    )
    print(
        f"Exported faces from {summary['scenes_processed']} scene(s): "
        f"{len(summary['updated'])} line file(s) updated, "
        f"{len(summary['missing_line_files'])} missing, "
        f"{summary['skipped_lines']} non-spoken/silent line(s) skipped."
    )
    if args.pack is not None:
        print(f"Packed {summary['packed_count']} .kjkline file(s) into {args.pack / 'lines'}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
