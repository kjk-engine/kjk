"""Collects proposed movements from directed scenes and applies librarian patches to the catalogue.

    python merge_moves.py collect --scenes-dir DIR --catalogue CAT.json --out PROPOSALS.json
    python merge_moves.py apply --patch PATCH.json [--proposals PROPOSALS.json] \\
        --catalogue CAT.json --scenes-dir DIR --facts-root FACTS_DIR [--version NEW_VER] [--dry-run]

See FORMAT.md chapter 7 and BRIEFS.md (Librarian).
"""

from __future__ import annotations

import argparse
import copy
import json
import os
import re
import sys
import tempfile
from collections import defaultdict
from pathlib import Path
from typing import Any

from jsonschema import Draft202012Validator

from check_scene import check

SCHEMA_PATH = Path(__file__).with_name("scene.schema.json")
SLUG_MAX_LEN = 48
PATCH_KEYS = {"add", "join", "improve"}


class MergeError(Exception):
    """Raised when a patch, proposal file, or catalogue update is invalid."""


def _load_json(path: Path) -> Any:
    return json.loads(path.read_text("utf8"))


def _write_json_atomic(path: Path, data: Any) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    text = json.dumps(data, ensure_ascii=False, indent=1) + "\n"
    fd, tmp_name = tempfile.mkstemp(prefix=f".{path.name}.", suffix=".tmp", dir=str(path.parent))
    try:
        with os.fdopen(fd, "w", encoding="utf8") as fh:
            fh.write(text)
        os.replace(tmp_name, path)
    except Exception:
        try:
            os.unlink(tmp_name)
        except OSError:
            pass
        raise


def _norm_does(text: str) -> str:
    return " ".join(text.strip().split())


def _is_scene_dict(data: Any) -> bool:
    return (
        isinstance(data, dict)
        and data.get("format") == 1
        and isinstance(data.get("meta"), dict)
        and isinstance(data.get("lines"), list)
        and isinstance(data.get("cast"), dict)
        and isinstance(data.get("new_moves"), list)
    )


def _is_facts_dict(data: Any) -> bool:
    return (
        isinstance(data, dict)
        and "format" not in data
        and isinstance(data.get("meta"), dict)
        and isinstance(data.get("spots"), dict)
        and isinstance(data.get("lines"), list)
        and isinstance(data.get("cast"), dict)
    )


def _scene_id(scene: dict) -> list[str]:
    meta = scene["meta"]
    return [meta.get("game", ""), meta.get("module", ""), meta.get("dlg", ""), meta.get("scene", "")]


def discover_scenes(scenes_dir: Path) -> list[tuple[Path, str, dict]]:
    """Returns sorted (abs_path, rel_posix, scene_dict) for every scene JSON under scenes_dir."""
    found: list[tuple[Path, str, dict]] = []
    for path in sorted(scenes_dir.rglob("*.json")):
        if not path.is_file():
            continue
        try:
            data = _load_json(path)
        except (OSError, json.JSONDecodeError):
            continue
        if _is_scene_dict(data):
            found.append((path, path.relative_to(scenes_dir).as_posix(), data))
    return found


def _move_def_validator() -> Draft202012Validator:
    schema = _load_json(SCHEMA_PATH)
    move_schema = {
        "$schema": schema["$schema"],
        "$defs": schema["$defs"],
        "$ref": "#/$defs/MoveDef",
    }
    return Draft202012Validator(move_schema)


def validate_move_def(move: dict) -> list[str]:
    validator = _move_def_validator()
    return [
        f"{'.'.join(map(str, err.path)) or 'move'}: {err.message}"
        for err in sorted(validator.iter_errors(move), key=lambda e: list(map(str, e.path)))
    ]


def _make_suffixed_name(base: str, taken: set[str]) -> str:
    n = 2
    while True:
        suffix = f"_{n}"
        trimmed = base[: SLUG_MAX_LEN - len(suffix)].rstrip("_")
        if not trimmed or not trimmed[0].isalpha():
            trimmed = "m" + trimmed
        candidate = f"{trimmed}{suffix}"
        if candidate not in taken:
            return candidate
        n += 1


def iter_scene_move_uses(scene: dict) -> list[tuple[str, str, str]]:
    """Yields (unit_key, actor_who, move_name) for every movement reference in a scene.

    unit_key is a line node ID (e.g. 'E2'), or '__begins__' for cast.*.begins.activity.
    """
    uses: list[tuple[str, str, str]] = []
    for who, actor in scene.get("cast", {}).items():
        activity = (actor.get("begins") or {}).get("activity")
        if isinstance(activity, str) and activity:
            uses.append(("__begins__", who, activity))

    for line in scene.get("lines", []):
        node = line["node"]
        for who, reset in (line.get("resets") or {}).items():
            activity = reset.get("activity")
            if isinstance(activity, str) and activity:
                uses.append((node, who, activity))
        for act in line.get("actions", []):
            uses.append((node, act["who"], act["move"]))
            st_act = (act.get("state") or {}).get("activity")
            if isinstance(st_act, str) and st_act:
                uses.append((node, act["who"], st_act))
        for who, wait in (line.get("waits") or {}).items():
            if wait.get("base"):
                uses.append((node, who, wait["base"]))
            fidget = wait.get("fidget")
            if isinstance(fidget, dict) and fidget.get("move"):
                uses.append((node, who, fidget["move"]))
        for variant in line.get("variants", []):
            override = variant.get("override") or {}
            for act in override.get("add_actions", []):
                uses.append((node, act["who"], act["move"]))
                st_act = (act.get("state") or {}).get("activity")
                if isinstance(st_act, str) and st_act:
                    uses.append((node, act["who"], st_act))
            for who, wait in (override.get("waits") or {}).items():
                if wait.get("base"):
                    uses.append((node, who, wait["base"]))
                fidget = wait.get("fidget")
                if isinstance(fidget, dict) and fidget.get("move"):
                    uses.append((node, who, fidget["move"]))
    return uses


def rename_moves_in_scene(scene: dict, rename_map: dict[str, str]) -> int:
    """Rewrites every move reference matching rename_map in place. Returns count of rewrites."""
    if not rename_map:
        return 0
    changed = 0

    def swap(name: str | None) -> tuple[str | None, bool]:
        if isinstance(name, str) and name in rename_map and rename_map[name] != name:
            return rename_map[name], True
        return name, False

    for actor in scene.get("cast", {}).values():
        begins = actor.get("begins")
        if isinstance(begins, dict):
            new_val, did = swap(begins.get("activity"))
            if did:
                begins["activity"] = new_val
                changed += 1

    for line in scene.get("lines", []):
        for reset in (line.get("resets") or {}).values():
            new_val, did = swap(reset.get("activity"))
            if did:
                reset["activity"] = new_val
                changed += 1

        for act in line.get("actions", []):
            new_val, did = swap(act.get("move"))
            if did:
                act["move"] = new_val
                changed += 1
            state = act.get("state")
            if isinstance(state, dict) and "activity" in state:
                new_val, did = swap(state.get("activity"))
                if did:
                    state["activity"] = new_val
                    changed += 1

        for wait in (line.get("waits") or {}).values():
            new_val, did = swap(wait.get("base"))
            if did:
                wait["base"] = new_val
                changed += 1
            fidget = wait.get("fidget")
            if isinstance(fidget, dict):
                new_val, did = swap(fidget.get("move"))
                if did:
                    fidget["move"] = new_val
                    changed += 1

        for variant in line.get("variants", []):
            override = variant.get("override") or {}
            for act in override.get("add_actions", []):
                new_val, did = swap(act.get("move"))
                if did:
                    act["move"] = new_val
                    changed += 1
                state = act.get("state")
                if isinstance(state, dict) and "activity" in state:
                    new_val, did = swap(state.get("activity"))
                    if did:
                        state["activity"] = new_val
                        changed += 1
            for wait in (override.get("waits") or {}).values():
                new_val, did = swap(wait.get("base"))
                if did:
                    wait["base"] = new_val
                    changed += 1
                fidget = wait.get("fidget")
                if isinstance(fidget, dict):
                    new_val, did = swap(fidget.get("move"))
                    if did:
                        fidget["move"] = new_val
                        changed += 1

    return changed


def resolve_alias(name: str, aliases: dict[str, str]) -> str:
    seen: set[str] = set()
    cur = name
    while cur in aliases:
        if cur in seen:
            raise MergeError(f"alias cycle involving {cur}")
        seen.add(cur)
        cur = aliases[cur]
    return cur


def flatten_aliases(aliases: dict[str, str]) -> dict[str, str]:
    flat: dict[str, str] = {}
    for old in list(aliases):
        target = resolve_alias(old, aliases)
        if target == old:
            raise MergeError(f"alias cycle involving {old}")
        flat[old] = target
    return flat


def next_version(current: str) -> str:
    if current == "start":
        return "v1"
    if match := re.fullmatch(r"v(\d+)", current):
        return f"v{int(match.group(1)) + 1}"
    if match := re.fullmatch(r"(\d+)", current):
        return str(int(match.group(1)) + 1)
    if match := re.fullmatch(r"(.+?)(\d+)", current):
        prefix, num = match.group(1), int(match.group(2)) + 1
        return f"{prefix}{num}"[:32]
    return f"{current[:29]}_v2"


def compute_usage(
    scenes: list[tuple[Path, str, dict]],
    catalogue: dict,
    scene_name_maps: dict[str, dict[str, str]] | None = None,
) -> tuple[dict[str, dict[str, Any]], int]:
    """Counts line usage per move across scenes, resolving aliases and optional per-scene proposal names.

    Returns (usage_by_move, total_acted_lines).
    """
    aliases = catalogue.get("aliases", {})
    move_units: dict[str, set[tuple[str, str]]] = defaultdict(set)
    move_scenes: dict[str, set[str]] = defaultdict(set)
    move_char_units: dict[str, dict[str, set[tuple[str, str]]]] = defaultdict(lambda: defaultdict(set))
    total_acted_lines = 0

    for _, rel_path, scene in scenes:
        total_acted_lines += sum(1 for line in scene.get("lines", []) if line.get("voice_kind") != "not_acted")
        local_map = (scene_name_maps or {}).get(rel_path, {})
        for unit, who, raw_name in iter_scene_move_uses(scene):
            mapped = local_map.get(raw_name, raw_name)
            canonical = resolve_alias(mapped, aliases) if mapped in aliases else mapped
            move_units[canonical].add((rel_path, unit))
            move_scenes[canonical].add(rel_path)
            move_char_units[canonical][who].add((rel_path, unit))

    usage: dict[str, dict[str, Any]] = {}
    all_names = {m["name"] for m in catalogue.get("moves", [])} | set(move_units)
    for name in sorted(all_names):
        units = move_units.get(name, set())
        by_char = {
            who: len(c_units)
            for who, c_units in sorted(
                move_char_units.get(name, {}).items(),
                key=lambda kv: (-len(kv[1]), kv[0]),
            )
        }
        usage[name] = {
            "line_count": len(units),
            "scene_count": len(move_scenes.get(name, set())),
            "by_character": by_char,
        }
    return usage, total_acted_lines


def collect(
    scenes_dir: Path,
    catalogue: dict,
    top_overused: int = 20,
) -> dict[str, Any]:
    """Scans scenes_dir, collects new_moves (disambiguating conflicting descriptions), and counts usage."""
    scenes = discover_scenes(scenes_dir)
    cat_moves = {m["name"]: m for m in catalogue.get("moves", [])}
    cat_aliases = catalogue.get("aliases", {})
    taken_names: set[str] = set(cat_moves) | set(cat_aliases)

    # Track proposals grouped by (original_name, normalized_does, kind, loops).
    # Within an original_name, first variant keeps original_name (unless already in catalogue with different does),
    # subsequent conflicting variants get original_name_2, original_name_3, ...
    by_original: dict[str, list[dict[str, Any]]] = defaultdict(list)
    scene_name_maps: dict[str, dict[str, str]] = defaultdict(dict)

    for _, rel_path, scene in scenes:
        sid = _scene_id(scene)
        for raw_move in scene.get("new_moves", []):
            orig_name = raw_move["name"]
            sig = (_norm_does(raw_move.get("does", "")), raw_move.get("kind"), raw_move.get("loops"))

            matched = None
            for existing in by_original[orig_name]:
                if existing["_sig"] == sig:
                    matched = existing
                    break

            if matched is not None:
                if rel_path not in matched["scenes"]:
                    matched["scenes"].append(rel_path)
                    matched["scene_ids"].append(sid)
                scene_name_maps[rel_path][orig_name] = matched["name"]
                continue

            # Determine proposal name for this variant.
            in_catalogue = orig_name in cat_moves or orig_name in cat_aliases
            if not by_original[orig_name] and orig_name not in taken_names:
                prop_name = orig_name
            elif not by_original[orig_name] and in_catalogue:
                # Same name as an existing catalogue move: if does differs, suffix it so librarian sees conflict.
                cat_target = cat_moves.get(resolve_alias(orig_name, cat_aliases))
                if cat_target and _norm_does(cat_target.get("does", "")) == sig[0]:
                    prop_name = orig_name
                else:
                    prop_name = _make_suffixed_name(orig_name, taken_names)
            else:
                prop_name = _make_suffixed_name(orig_name, taken_names)

            taken_names.add(prop_name)
            move_copy = copy.deepcopy(raw_move)
            move_copy["name"] = prop_name
            entry = {
                "_sig": sig,
                "name": prop_name,
                "original_name": orig_name,
                "in_catalogue": in_catalogue,
                "move": move_copy,
                "scenes": [rel_path],
                "scene_ids": [sid],
            }
            by_original[orig_name].append(entry)
            scene_name_maps[rel_path][orig_name] = prop_name

    usage, total_acted_lines = compute_usage(scenes, catalogue, scene_name_maps)

    proposals_list: list[dict[str, Any]] = []
    conflicts: dict[str, list[str]] = {}
    move_kinds: dict[str, str] = {m["name"]: m.get("kind", "") for m in catalogue.get("moves", [])}

    for orig_name in sorted(by_original):
        variants = by_original[orig_name]
        is_conflict = len(variants) > 1 or any(v["name"] != orig_name for v in variants)
        if is_conflict:
            conflicts[orig_name] = [v["name"] for v in variants]
        for v in variants:
            u = usage.get(v["name"], {"line_count": 0, "scene_count": 0, "by_character": {}})
            move_kinds[v["name"]] = v["move"].get("kind", "")
            proposals_list.append(
                {
                    "name": v["name"],
                    "original_name": v["original_name"],
                    "conflict": is_conflict,
                    "in_catalogue": v["in_catalogue"],
                    "move": v["move"],
                    "scenes": v["scenes"],
                    "scene_ids": v["scene_ids"],
                    "line_count": u["line_count"],
                    "scene_count": u["scene_count"],
                    "by_character": u["by_character"],
                }
            )

    proposals_list.sort(key=lambda p: (-p["line_count"], p["name"]))

    overused_moves = []
    for name, u in sorted(usage.items(), key=lambda kv: (-kv[1]["line_count"], kv[0])):
        if u["line_count"] <= 0:
            continue
        overused_moves.append(
            {
                "name": name,
                "kind": move_kinds.get(name, "unknown"),
                "line_count": u["line_count"],
                "scene_count": u["scene_count"],
                "share": round(u["line_count"] / total_acted_lines, 4) if total_acted_lines else 0.0,
                "by_character": u["by_character"],
            }
        )
        if len(overused_moves) >= top_overused:
            break

    return {
        "catalogue_version": catalogue.get("version", ""),
        "scenes_scanned": len(scenes),
        "total_acted_lines": total_acted_lines,
        "proposals": proposals_list,
        "conflicts": conflicts,
        "usage": usage,
        "overused_moves": overused_moves,
    }


class FactsFinder:
    """Locates the matching facts.json for a scene under facts_root."""

    def __init__(self, facts_root: Path):
        self.facts_root = facts_root
        self._index: dict[tuple[str, str, str, str], Path] | None = None

    def _build_index(self) -> dict[tuple[str, str, str, str], Path]:
        idx: dict[tuple[str, str, str, str], Path] = {}
        if self.facts_root.exists():
            for path in sorted(self.facts_root.rglob("*.json")):
                if not path.is_file():
                    continue
                try:
                    data = _load_json(path)
                except (OSError, json.JSONDecodeError):
                    continue
                if _is_facts_dict(data):
                    meta = data["meta"]
                    key = (
                        meta.get("game", ""),
                        meta.get("module", ""),
                        meta.get("dlg", ""),
                        meta.get("scene", ""),
                    )
                    idx.setdefault(key, path)
        self._index = idx
        return idx

    def find(self, scene: dict, rel_scene_path: str) -> dict | None:
        meta = scene["meta"]
        game, mod, dlg, name = meta.get("game", ""), meta.get("module", ""), meta.get("dlg", ""), meta.get("scene", "")
        rel = Path(rel_scene_path)
        candidates = [
            self.facts_root / game / mod / dlg / f"{name}.json",
            self.facts_root / game / mod / dlg / f"{name}.facts.json",
            self.facts_root / rel,
            self.facts_root / rel.with_suffix(".facts.json"),
            self.facts_root / f"{name}.facts.json",
            self.facts_root / f"{name}.json",
        ]
        for cand in candidates:
            if cand.is_file():
                try:
                    data = _load_json(cand)
                except (OSError, json.JSONDecodeError):
                    continue
                if _is_facts_dict(data):
                    m = data["meta"]
                    if (m.get("game"), m.get("module"), m.get("dlg"), m.get("scene")) == (game, mod, dlg, name):
                        return data
        idx = self._index if self._index is not None else self._build_index()
        hit = idx.get((game, mod, dlg, name))
        return _load_json(hit) if hit else None


def apply_patch(
    patch: dict[str, Any],
    catalogue: dict[str, Any],
    scenes_dir: Path,
    facts_root: Path,
    proposals: dict[str, Any] | None = None,
    version: str | None = None,
    dry_run: bool = False,
    allow_faults: bool = False,
    catalogue_out: Path | None = None,
    usage_out: Path | None = None,
) -> dict[str, Any]:
    """Applies a librarian patch to catalogue + scenes, re-checking every changed scene atomically."""
    if not isinstance(patch, dict):
        raise MergeError("patch must be a JSON object")
    if extra := set(patch) - PATCH_KEYS:
        raise MergeError(f"unknown patch keys: {', '.join(sorted(extra))}")

    updated_cat = copy.deepcopy(catalogue)
    updated_cat.setdefault("aliases", {})
    updated_cat.setdefault("moves", [])
    moves_by_name: dict[str, dict] = {}
    for move in updated_cat["moves"]:
        if move["name"] in moves_by_name:
            raise MergeError(f"catalogue already contains duplicate move {move['name']}")
        moves_by_name[move["name"]] = move

    proposals_by_name: dict[str, dict] = {}
    # Map (scene_rel_or_id, original_name) -> proposal_name so conflict variants resolve per scene.
    scene_orig_to_prop_by_rel: dict[str, dict[str, str]] = defaultdict(dict)
    scene_orig_to_prop_by_id: dict[tuple[str, str, str, str], dict[str, str]] = defaultdict(dict)
    if proposals:
        for entry in proposals.get("proposals", []):
            pname = entry["name"]
            proposals_by_name[pname] = entry
            orig = entry.get("original_name", pname)
            for rel in entry.get("scenes", []):
                scene_orig_to_prop_by_rel[rel][orig] = pname
            for sid in entry.get("scene_ids", []):
                scene_orig_to_prop_by_id[tuple(sid)][orig] = pname

    # 1. Add new MoveDefs.
    added_names: list[str] = []
    for item in patch.get("add", []):
        if isinstance(item, str):
            if item not in proposals_by_name:
                raise MergeError(f"add: proposed move '{item}' not found in proposals")
            move_def = copy.deepcopy(proposals_by_name[item]["move"])
            move_def["name"] = item
        elif isinstance(item, dict):
            move_def = copy.deepcopy(item)
            if "name" not in move_def or not isinstance(move_def["name"], str):
                raise MergeError("add: MoveDef dict is missing a string 'name'")
        else:
            raise MergeError(f"add: expected move name string or MoveDef dict, got {type(item).__name__}")

        errs = validate_move_def(move_def)
        if errs:
            raise MergeError(f"add: invalid MoveDef '{move_def.get('name')}': {'; '.join(errs)}")
        name = move_def["name"]
        if name in moves_by_name:
            raise MergeError(f"add: duplicate move '{name}' already exists in catalogue")
        if name in updated_cat["aliases"]:
            raise MergeError(f"add: move '{name}' collides with existing alias -> '{updated_cat['aliases'][name]}'")
        moves_by_name[name] = move_def
        added_names.append(name)

    # 2. Apply joins and flatten transitive aliases.
    aliases: dict[str, str] = dict(updated_cat["aliases"])
    joined_pairs: list[tuple[str, str]] = []
    for item in patch.get("join", []):
        if not isinstance(item, dict) or "old" not in item or "into" not in item:
            raise MergeError(f"join: entry must have 'old' and 'into': {item!r}")
        old, into = item["old"], item["into"]
        if not isinstance(old, str) or not isinstance(into, str):
            raise MergeError(f"join: 'old' and 'into' must be strings: {item!r}")
        if old == into:
            raise MergeError(f"join: cannot join '{old}' into itself")
        aliases[old] = into
        joined_pairs.append((old, into))

    aliases = flatten_aliases(aliases)

    # Remove any joined 'old' moves from moves_by_name and verify every alias target exists.
    for old, target in aliases.items():
        if old in moves_by_name:
            del moves_by_name[old]
        if target not in moves_by_name:
            raise MergeError(f"join: target move '{target}' (for '{old}') does not exist in catalogue")

    # 3. Apply improvements.
    improved_names: list[str] = []
    semantic_improved: set[str] = set()
    for item in patch.get("improve", []):
        if not isinstance(item, dict) or "name" not in item:
            raise MergeError(f"improve: entry must be an object with 'name': {item!r}")
        raw_name = item["name"]
        target_name = aliases.get(raw_name, raw_name)
        if target_name not in moves_by_name:
            raise MergeError(f"improve: move '{raw_name}' does not exist in catalogue")
        updated_move = copy.deepcopy(moves_by_name[target_name])
        changed_fields = {k for k in item if k != "name"}
        for key, value in item.items():
            if key != "name":
                updated_move[key] = copy.deepcopy(value)
        errs = validate_move_def(updated_move)
        if errs:
            raise MergeError(f"improve: invalid MoveDef '{target_name}': {'; '.join(errs)}")
        moves_by_name[target_name] = updated_move
        improved_names.append(target_name)
        if changed_fields - {"does", "seen_in"}:
            semantic_improved.add(target_name)

    # 4. Update catalogue version.
    new_ver = version if version is not None else next_version(str(updated_cat.get("version", "start")))
    updated_cat["version"] = new_ver
    updated_cat["aliases"] = dict(sorted(aliases.items()))
    updated_cat["moves"] = list(moves_by_name.values())

    # 5. Update scenes in memory.
    scenes = discover_scenes(scenes_dir)
    patched_names = set(added_names) | {old for old, _ in joined_pairs}
    updated_scenes: list[tuple[Path, str, dict]] = []
    changed_scenes: list[tuple[Path, str, dict]] = []
    scenes_to_check: list[tuple[Path, str, dict]] = []

    for abs_path, rel_path, orig_scene in scenes:
        scene = copy.deepcopy(orig_scene)
        sid = tuple(_scene_id(scene))
        orig_to_prop = scene_orig_to_prop_by_rel.get(rel_path) or scene_orig_to_prop_by_id.get(sid) or {}

        # Build scene-specific rename map:
        # - Every globally joined/aliased move maps to its flattened canonical target.
        # - For each new_move in this scene, look up its proposal_name (if proposals exist):
        #   * If proposal_name was joined -> orig_name maps to aliases[proposal_name].
        #   * If proposal_name was added with a different name (e.g. conflict suffix _2) -> orig_name maps to proposal_name.
        rename_map: dict[str, str] = {old: target for old, target in aliases.items() if old != target}
        remove_new_moves: set[str] = set()

        for nm in scene.get("new_moves", []):
            orig_nm = nm["name"]
            prop_name = orig_to_prop.get(orig_nm, orig_nm)
            if prop_name in aliases:
                rename_map[orig_nm] = aliases[prop_name]
                remove_new_moves.add(orig_nm)
            elif prop_name in added_names:
                if prop_name != orig_nm:
                    rename_map[orig_nm] = prop_name
                else:
                    rename_map.pop(orig_nm, None)
                remove_new_moves.add(orig_nm)
            elif prop_name != orig_nm:
                # This scene's variant had a distinct proposal name that was not patched;
                # do not let a global alias for orig_nm clobber this unpatched variant.
                rename_map.pop(orig_nm, None)
            elif orig_nm in patched_names and orig_nm not in orig_to_prop:
                remove_new_moves.add(orig_nm)

        rewrites = rename_moves_in_scene(scene, rename_map)
        before_nm_len = len(scene.get("new_moves", []))
        if remove_new_moves:
            scene["new_moves"] = [m for m in scene["new_moves"] if m["name"] not in remove_new_moves]
        removed_count = before_nm_len - len(scene["new_moves"])

        scene_changed = rewrites > 0 or removed_count > 0
        if scene_changed:
            scene["meta"]["catalogue_version"] = new_ver
            changed_scenes.append((abs_path, rel_path, scene))
            scenes_to_check.append((abs_path, rel_path, scene))
        elif semantic_improved:
            used_here = {name for _, _, name in iter_scene_move_uses(scene)}
            if used_here & semantic_improved:
                scenes_to_check.append((abs_path, rel_path, scene))

        updated_scenes.append((abs_path, rel_path, scene))

    # 6. Compute usage across all scenes (post-update) and sort catalogue moves by usage desc, name asc.
    usage, total_acted_lines = compute_usage(updated_scenes, updated_cat)
    updated_cat["moves"] = sorted(
        moves_by_name.values(),
        key=lambda m: (-usage.get(m["name"], {}).get("line_count", 0), m["name"]),
    )

    usage_report = {
        "version": new_ver,
        "scenes_scanned": len(updated_scenes),
        "total_acted_lines": total_acted_lines,
        "moves": [
            {
                "name": m["name"],
                "kind": m.get("kind", ""),
                "line_count": usage.get(m["name"], {}).get("line_count", 0),
                "scene_count": usage.get(m["name"], {}).get("scene_count", 0),
                "by_character": usage.get(m["name"], {}).get("by_character", {}),
            }
            for m in updated_cat["moves"]
        ],
    }

    # 7. Re-check every changed scene (and any scene affected by semantic improvements).
    finder = FactsFinder(facts_root)
    faults_by_scene: dict[str, list[tuple[str, str]]] = {}
    warnings_by_scene: dict[str, list[tuple[str, str]]] = {}
    for _, rel_path, scene in scenes_to_check:
        facts = finder.find(scene, rel_path)
        if facts is None:
            faults_by_scene[rel_path] = [("facts", f"no matching facts.json found under {facts_root}")]
            continue
        faults, warnings = check(scene, facts, updated_cat)
        if faults:
            faults_by_scene[rel_path] = faults
        if warnings:
            warnings_by_scene[rel_path] = warnings

    has_faults = bool(faults_by_scene)
    wrote_files = False
    if not dry_run and (not has_faults or allow_faults):
        if catalogue_out is not None:
            _write_json_atomic(catalogue_out, updated_cat)
            target_usage = usage_out or catalogue_out.with_name(f"{catalogue_out.stem}.usage.json")
            _write_json_atomic(target_usage, usage_report)
        for abs_path, _, scene in changed_scenes:
            _write_json_atomic(abs_path, scene)
        wrote_files = True

    return {
        "version": new_ver,
        "added": added_names,
        "joined": [{"old": o, "into": aliases[o]} for o, _ in joined_pairs],
        "improved": improved_names,
        "changed_scenes": [rel for _, rel, _ in changed_scenes],
        "checked_scenes": [rel for _, rel, _ in scenes_to_check],
        "faults": faults_by_scene,
        "warnings": warnings_by_scene,
        "wrote_files": wrote_files,
        "catalogue": updated_cat,
        "usage_report": usage_report,
    }


def _cmd_collect(args: argparse.Namespace) -> int:
    catalogue = _load_json(args.catalogue)
    result = collect(args.scenes_dir, catalogue, top_overused=args.top_overused)
    _write_json_atomic(args.out, result)
    if args.overused_out:
        _write_json_atomic(
            args.overused_out,
            {
                "catalogue_version": result["catalogue_version"],
                "scenes_scanned": result["scenes_scanned"],
                "total_acted_lines": result["total_acted_lines"],
                "overused_moves": result["overused_moves"],
            },
        )
    print(
        f"collected {len(result['proposals'])} proposals "
        f"({len(result['conflicts'])} conflicts) from {result['scenes_scanned']} scenes"
    )
    return 0


def _cmd_apply(args: argparse.Namespace) -> int:
    patch = _load_json(args.patch)
    catalogue = _load_json(args.catalogue)
    proposals = _load_json(args.proposals) if args.proposals else None
    try:
        result = apply_patch(
            patch=patch,
            catalogue=catalogue,
            scenes_dir=args.scenes_dir,
            facts_root=args.facts_root,
            proposals=proposals,
            version=args.version,
            dry_run=args.dry_run,
            allow_faults=args.allow_faults,
            catalogue_out=args.catalogue,
            usage_out=args.usage_out,
        )
    except MergeError as err:
        print(f"error: {err}", file=sys.stderr)
        return 1

    for rel, warns in result["warnings"].items():
        for place, what in warns:
            print(f"warning: {rel}: {place}: {what}")
    for rel, faults in result["faults"].items():
        for place, what in faults:
            print(f"fault: {rel}: {place}: {what}")

    total_faults = sum(len(f) for f in result["faults"].values())
    status = "dry-run" if args.dry_run else ("wrote" if result["wrote_files"] else "aborted")
    print(
        f"{status}: version={result['version']} added={len(result['added'])} "
        f"joined={len(result['joined'])} improved={len(result['improved'])} "
        f"changed_scenes={len(result['changed_scenes'])} faults={total_faults}"
    )
    return 1 if total_faults and not args.allow_faults else 0


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = parser.add_subparsers(dest="command", required=True)

    p_collect = sub.add_parser("collect", help="Collect proposed new_moves and usage stats from scenes.")
    p_collect.add_argument("--scenes-dir", type=Path, required=True)
    p_collect.add_argument("--catalogue", type=Path, required=True)
    p_collect.add_argument("--out", type=Path, required=True)
    p_collect.add_argument("--top-overused", type=int, default=20)
    p_collect.add_argument("--overused-out", type=Path, default=None)
    p_collect.set_defaults(func=_cmd_collect)

    p_apply = sub.add_parser("apply", help="Apply a librarian patch to the catalogue and scenes.")
    p_apply.add_argument("--patch", type=Path, required=True)
    p_apply.add_argument("--proposals", type=Path, default=None)
    p_apply.add_argument("--catalogue", type=Path, required=True)
    p_apply.add_argument("--scenes-dir", type=Path, required=True)
    p_apply.add_argument("--facts-root", type=Path, required=True)
    p_apply.add_argument("--version", type=str, default=None)
    p_apply.add_argument("--dry-run", action="store_true")
    p_apply.add_argument("--allow-faults", action="store_true")
    p_apply.add_argument("--usage-out", type=Path, default=None)
    p_apply.set_defaults(func=_cmd_apply)

    return parser


def main(argv: list[str] | None = None) -> int:
    args = build_parser().parse_args(argv)
    return args.func(args)


if __name__ == "__main__":
    sys.exit(main())
