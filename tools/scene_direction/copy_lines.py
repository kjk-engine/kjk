"""Copies finished scene direction onto later versions of a conversation marked with `same_as`.

    python copy_lines.py copy --source-scene SRC_SCENE.json --target-facts TGT_FACTS.json \\
        --out TGT_OUT.json [--catalogue CAT.json] [--all-sources DIRECTION_DIR]
    python copy_lines.py scan --facts-root DIR --direction-dir DIR --out-dir DIR --catalogue CAT.json

See FORMAT.md chapter 2 and MASTER-PROMPT.md Step 1.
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

from check_scene import check
from join import CAST, FROM_FACTS, LINE, OVERRIDES, WAITS, WHOLE, skeleton

DEFAULT_CATALOGUE = Path(__file__).with_name("catalogue.start.json")
SceneKey = tuple[str, str, str, str]


class CopyError(Exception):
    """Raised when required inputs for copying lines are missing or invalid."""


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


def _is_scene_dict(data: Any) -> bool:
    return (
        isinstance(data, dict)
        and data.get("format") == 1
        and isinstance(data.get("meta"), dict)
        and isinstance(data.get("lines"), list)
        and isinstance(data.get("cast"), dict)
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


def _scene_key_from_meta(meta: dict) -> SceneKey:
    return (
        meta.get("game", ""),
        meta.get("module", ""),
        meta.get("dlg", ""),
        meta.get("scene", ""),
    )


def _same_as_key(same_as: dict, default_game: str, default_meta: dict | None = None) -> tuple[SceneKey, str]:
    fallback = default_meta or {}
    key: SceneKey = (
        same_as.get("game", default_game or fallback.get("game", "")),
        same_as.get("module", fallback.get("module", "")),
        same_as.get("dlg", fallback.get("dlg", "")),
        same_as.get("scene", fallback.get("scene", "")),
    )
    return key, same_as["node"]


def _norm_text(text: str | None) -> str:
    return re.sub(r"\s+", " ", (text or "").strip())


class SourceIndex:
    """Loads finished canonical scenes on demand from a primary scene and/or a direction tree."""

    def __init__(self, primary_scene: dict | None = None, direction_dir: Path | None = None):
        self.primary_scene = primary_scene
        self.direction_dir = direction_dir
        self._by_key: dict[SceneKey, dict] = {}
        self._dir_paths: dict[SceneKey, Path] | None = None
        self._content_index: dict[tuple[str, str, str], list[tuple[SceneKey, dict, dict]]] | None = None
        self._unvoiced_index: dict[tuple[str, str, str], list[tuple[SceneKey, dict, dict]]] | None = None
        if primary_scene is not None:
            self._by_key[_scene_key_from_meta(primary_scene["meta"])] = primary_scene

    def _index_scene_lines(
        self,
        skey: SceneKey,
        scene: dict,
        voiced_idx: dict[tuple[str, str, int], list[tuple[SceneKey, dict, dict]]],
        voiced_any_idx: dict[tuple[str, str], list[tuple[SceneKey, dict, dict]]],
        unvoiced_idx: dict[tuple[str, str, int], list[tuple[SceneKey, dict, dict]]],
    ) -> None:
        game = scene.get("meta", {}).get("game", "") or skey[0]
        for ln in scene.get("lines", []):
            voice = (ln.get("voice") or "").strip().lower()
            spk = (ln.get("speaker") or "").strip().lower()
            wraw = ln.get("words")
            wcount = len(wraw) if isinstance(wraw, list) else int(wraw or 0)
            if voice:
                voiced_idx[(game, voice, wcount)].append((skey, scene, ln))
                voiced_any_idx[(game, voice)].append((skey, scene, ln))
            else:
                unvoiced_idx[(game, spk, wcount)].append((skey, scene, ln))

    def _ensure_content_index(self) -> None:
        if self._content_index is not None:
            return
        voiced_idx: dict[tuple[str, str, int], list[tuple[SceneKey, dict, dict]]] = defaultdict(list)
        voiced_any_idx: dict[tuple[str, str], list[tuple[SceneKey, dict, dict]]] = defaultdict(list)
        unvoiced_idx: dict[tuple[str, str, int], list[tuple[SceneKey, dict, dict]]] = defaultdict(list)
        loaded_keys: set[SceneKey] = set()
        if self.primary_scene is not None:
            pk = _scene_key_from_meta(self.primary_scene["meta"])
            loaded_keys.add(pk)
            self._index_scene_lines(pk, self.primary_scene, voiced_idx, voiced_any_idx, unvoiced_idx)
        for skey, sc in list(self._by_key.items()):
            if skey not in loaded_keys:
                loaded_keys.add(skey)
                self._index_scene_lines(skey, sc, voiced_idx, voiced_any_idx, unvoiced_idx)
        if self.direction_dir and self.direction_dir.exists():
            paths = self._dir_paths if self._dir_paths is not None else self._scan_dir()
            for skey, path in sorted(paths.items()):
                if skey in loaded_keys:
                    continue
                sc = self.get(skey)
                if sc is not None:
                    loaded_keys.add(skey)
                    self._index_scene_lines(skey, sc, voiced_idx, voiced_any_idx, unvoiced_idx)
        self._content_index = voiced_idx
        self._voiced_any_index = voiced_any_idx
        self._unvoiced_index = unvoiced_idx

    def find_by_content(
        self,
        game: str,
        speaker: str,
        voice: str | None,
        word_count: int,
        prefer_key: SceneKey | None = None,
        target_node: str | None = None,
        note_kinds: tuple[str, ...] = (),
    ) -> tuple[SceneKey, dict, dict] | None:
        self._ensure_content_index()
        assert self._content_index is not None and self._unvoiced_index is not None
        spk_l = (speaker or "").strip().lower()
        v_l = (voice or "").strip().lower()
        if v_l:
            candidates = self._content_index.get((game, v_l, word_count)) or self._voiced_any_index.get((game, v_l), [])
        else:
            candidates = [
                c for c in self._unvoiced_index.get((game, spk_l, word_count), [])
                if prefer_key is not None and c[0] == prefer_key
            ]
        if not candidates:
            return None

        def score(item: tuple[SceneKey, dict, dict]) -> tuple[int, int, int, int, SceneKey]:
            skey, _, ln = item
            is_pref = 0 if (prefer_key is not None and skey == prefer_key) else 1
            same_node = 0 if (target_node is not None and ln.get("node") == target_node) else 1
            ln_kinds = tuple(sorted(n.get("kind", "") for n in ln.get("writer_notes", [])))
            same_notes = 0 if ln_kinds == note_kinds else 1
            same_spk = 0 if (ln.get("speaker") or "").strip().lower() == spk_l else 1
            return (is_pref, same_node, same_notes, same_spk, skey)

        return min(candidates, key=score)

    def _scan_dir(self) -> dict[SceneKey, Path]:
        idx: dict[SceneKey, Path] = {}
        if self.direction_dir and self.direction_dir.exists():
            for path in sorted(self.direction_dir.rglob("*.json")):
                if not path.is_file():
                    continue
                try:
                    data = _load_json(path)
                except (OSError, json.JSONDecodeError):
                    continue
                if _is_scene_dict(data):
                    idx[_scene_key_from_meta(data["meta"])] = path
        self._dir_paths = idx
        return idx

    def has_key(self, key: SceneKey) -> bool:
        return self.get(key) is not None

    def get(self, key: SceneKey) -> dict | None:
        if key in self._by_key:
            return self._by_key[key]
        game, mod, dlg, scene = key
        if self.direction_dir:
            direct = self.direction_dir / game / mod / dlg / f"{scene}.json"
            if direct.is_file():
                try:
                    data = _load_json(direct)
                except (OSError, json.JSONDecodeError):
                    data = None
                if _is_scene_dict(data) and _scene_key_from_meta(data["meta"]) == key:
                    self._by_key[key] = data
                    return data
            paths = self._dir_paths if self._dir_paths is not None else self._scan_dir()
            hit = paths.get(key)
            if hit is not None:
                data = _load_json(hit)
                self._by_key[key] = data
                return data
        return None


def _remap_edge(
    edge: str,
    src_to_tgt: dict[str, str],
    valid_comes_from: list[str],
) -> tuple[str, bool]:
    """Maps a source `came_from` edge to a target edge in valid_comes_from."""
    if edge == "start":
        return "start", "start" in valid_comes_from
    if "->" in edge:
        parent, reply = edge.split("->", 1)
        mapped_parent = src_to_tgt.get(parent)
        if mapped_parent is not None:
            exact = f"{mapped_parent}->{reply}"
            if exact in valid_comes_from:
                return exact, True
            same_parent = [e for e in valid_comes_from if e.startswith(f"{mapped_parent}->")]
            if len(same_parent) == 1:
                return same_parent[0], True
        if edge in valid_comes_from:
            return edge, True
        return f"{mapped_parent}->{reply}" if mapped_parent else edge, False
    mapped = src_to_tgt.get(edge)
    if mapped is not None and mapped in valid_comes_from:
        return mapped, True
    if edge in valid_comes_from:
        return edge, True
    return mapped or edge, False


def _remap_condition(
    cond: dict,
    src_to_tgt: dict[str, str],
    valid_comes_from: list[str],
    unmapped_conditions: list[dict],
    node: str,
) -> dict:
    kind, value = next(iter(cond.items()))
    if kind in ("all", "any"):
        return {
            kind: [
                _remap_condition(part, src_to_tgt, valid_comes_from, unmapped_conditions, node)
                for part in value
            ]
        }
    if kind == "not":
        return {"not": _remap_condition(value, src_to_tgt, valid_comes_from, unmapped_conditions, node)}
    if kind == "came_from":
        remapped, ok = _remap_edge(value, src_to_tgt, valid_comes_from)
        if not ok:
            unmapped_conditions.append({"node": node, "came_from": value, "remapped": remapped})
        return {"came_from": remapped}
    return copy.deepcopy(cond)


def _collect_spot_refs_in_condition(cond: dict, where: str, refs: dict[str, list[str]]) -> None:
    kind, value = next(iter(cond.items()))
    if kind in ("all", "any"):
        for part in value:
            _collect_spot_refs_in_condition(part, where, refs)
    elif kind == "not":
        _collect_spot_refs_in_condition(value, where, refs)
    elif kind == "actor_at_spot":
        spot = value.get("spot")
        if spot and spot != "off_camera":
            refs[spot].append(where)


def _collect_spot_ref_target(target: Any, where: str, refs: dict[str, list[str]]) -> None:
    if isinstance(target, dict) and target.get("kind") == "spot":
        spot = target.get("id")
        if spot and spot != "off_camera":
            refs[spot].append(where)


def _collect_action_spot_refs(act: dict, where: str, refs: dict[str, list[str]]) -> None:
    _collect_spot_ref_target(act.get("target"), f"{where}.target", refs)
    state = act.get("state") or {}
    if isinstance(state, dict):
        spot = state.get("spot")
        if spot and spot != "off_camera":
            refs[spot].append(f"{where}.state.spot")
        _collect_spot_ref_target(state.get("faces"), f"{where}.state.faces", refs)
        put_down = state.get("put_down")
        if isinstance(put_down, dict) and put_down.get("at_spot"):
            refs[put_down["at_spot"]].append(f"{where}.state.put_down")


def _collect_wait_spot_refs(waits: dict | None, where: str, refs: dict[str, list[str]]) -> None:
    for who, wait in (waits or {}).items():
        for look in wait.get("looks", []):
            _collect_spot_ref_target(look, f"{where}.{who}.looks", refs)


def _lookup_moves(catalogue: dict, new_moves: list[dict]) -> dict[str, dict]:
    moves = {m["name"]: m for m in catalogue.get("moves", [])}
    for old, new in catalogue.get("aliases", {}).items():
        if new in moves:
            moves.setdefault(old, moves[new])
    for move in new_moves:
        moves[move["name"]] = move
    return moves


def inspect_spots(scene: dict, target_facts: dict, catalogue: dict, copied_nodes: set[str]) -> list[dict[str, Any]]:
    """Checks all spots referenced by cast, props, and copied lines against target_facts['spots']."""
    tgt_spots = target_facts.get("spots", {})
    refs: dict[str, list[str]] = defaultdict(list)

    for who, actor in scene.get("cast", {}).items():
        begins = actor.get("begins")
        if isinstance(begins, dict):
            spot = begins.get("spot")
            if spot and spot != "off_camera":
                refs[spot].append(f"cast.{who}.begins.spot")
            _collect_spot_ref_target(begins.get("faces"), f"cast.{who}.begins.faces", refs)

    for prop_name, prop in scene.get("props", {}).items():
        starts = prop.get("starts_at") or {}
        if isinstance(starts, dict) and starts.get("spot"):
            refs[starts["spot"]].append(f"props.{prop_name}.starts_at")

    for line in scene.get("lines", []):
        node = line["node"]
        if node not in copied_nodes:
            continue
        for cue in line.get("eyes", []):
            _collect_spot_ref_target(cue.get("to"), f"{node}.eyes", refs)
            _collect_spot_ref_target(cue.get("return_to"), f"{node}.eyes.return_to", refs)
        for cue in line.get("camera", []):
            for key in ("on", "second", "over"):
                _collect_spot_ref_target(cue.get(key), f"{node}.camera.{key}", refs)
        for act in line.get("actions", []):
            _collect_action_spot_refs(act, f"{node}.actions.{act.get('move', '')}", refs)
        for who, reset in (line.get("resets") or {}).items():
            spot = reset.get("spot")
            if spot and spot != "off_camera":
                refs[spot].append(f"{node}.resets.{who}.spot")
            _collect_spot_ref_target(reset.get("faces"), f"{node}.resets.{who}.faces", refs)
        _collect_wait_spot_refs(line.get("waits"), f"{node}.waits", refs)
        for variant in line.get("variants", []):
            _collect_spot_refs_in_condition(variant["when"], f"{node}.variants.when", refs)
            override = variant.get("override") or {}
            for cue in override.get("eyes", []):
                _collect_spot_ref_target(cue.get("to"), f"{node}.variants.eyes", refs)
                _collect_spot_ref_target(cue.get("return_to"), f"{node}.variants.eyes.return_to", refs)
            for cue in override.get("camera", []):
                for key in ("on", "second", "over"):
                    _collect_spot_ref_target(cue.get(key), f"{node}.variants.camera.{key}", refs)
            for act in override.get("add_actions", []):
                _collect_action_spot_refs(act, f"{node}.variants.add_actions.{act.get('move', '')}", refs)
            _collect_wait_spot_refs(override.get("waits"), f"{node}.variants.waits", refs)

    # Track required spot affordances per spot by following actor spots through cast begins & copied lines.
    moves = _lookup_moves(catalogue, scene.get("new_moves", []))
    actor_spot: dict[str, str] = {}
    required_affs: dict[str, list[dict[str, Any]]] = defaultdict(list)

    def check_move_aff(who: str, move_name: str | None, where: str) -> None:
        if not move_name:
            return
        spot = actor_spot.get(who)
        if not spot or spot == "off_camera":
            return
        move = moves.get(move_name)
        if not move:
            return
        need = move.get("requires", {}).get("spot_affordances")
        if not need:
            return
        have = set(tgt_spots.get(spot, {}).get("affordances", []))
        if spot in tgt_spots and not (set(need) & have):
            required_affs[spot].append(
                {
                    "where": where,
                    "move": move_name,
                    "needs_any_of": list(need),
                    "target_has": sorted(have),
                }
            )

    for who, actor in scene.get("cast", {}).items():
        begins = actor.get("begins")
        if isinstance(begins, dict) and begins.get("spot"):
            actor_spot[who] = begins["spot"]
            check_move_aff(who, begins.get("activity"), f"cast.{who}.begins.activity")

    fact_lines_by_node = {fl["node"]: fl for fl in target_facts.get("lines", [])}
    for line in scene.get("lines", []):
        node = line["node"]
        if node not in copied_nodes:
            continue
        for who, reset in (line.get("resets") or {}).items():
            if reset.get("spot"):
                actor_spot[who] = reset["spot"]
                check_move_aff(who, reset.get("activity"), f"{node}.resets.{who}.activity")
        for who, st in (fact_lines_by_node.get(node, {}).get("script_state") or {}).items():
            if st.get("spot"):
                actor_spot[who] = st["spot"]
        for act in line.get("actions", []):
            who = act["who"]
            check_move_aff(who, act.get("move"), f"{node}.actions.{act.get('move')}")
            state = act.get("state") or {}
            if isinstance(state, dict):
                if state.get("spot"):
                    actor_spot[who] = state["spot"]
                if state.get("activity"):
                    check_move_aff(who, state.get("activity"), f"{node}.actions.{act.get('move')}.state.activity")
        for who, wait in (line.get("waits") or {}).items():
            check_move_aff(who, wait.get("base"), f"{node}.waits.{who}.base")
            fidget = wait.get("fidget")
            if isinstance(fidget, dict):
                check_move_aff(who, fidget.get("move"), f"{node}.waits.{who}.fidget")
        for variant in line.get("variants", []):
            ov = variant.get("override") or {}
            for act in ov.get("add_actions", []):
                check_move_aff(act["who"], act.get("move"), f"{node}.variants.add_actions.{act.get('move')}")
                st = act.get("state") or {}
                if isinstance(st, dict) and st.get("activity"):
                    check_move_aff(act["who"], st.get("activity"), f"{node}.variants.add_actions.{act.get('move')}.state.activity")
            for who, wait in (ov.get("waits") or {}).items():
                check_move_aff(who, wait.get("base"), f"{node}.variants.waits.{who}.base")
                fidget = wait.get("fidget")
                if isinstance(fidget, dict):
                    check_move_aff(who, fidget.get("move"), f"{node}.variants.waits.{who}.fidget")

    unmapped: list[dict[str, Any]] = []
    for spot in sorted(set(refs) | set(required_affs)):
        if spot not in tgt_spots:
            unmapped.append(
                {
                    "spot": spot,
                    "reason": "missing_spot",
                    "referenced_by": sorted(set(refs[spot])),
                }
            )
        elif spot in required_affs:
            unmapped.append(
                {
                    "spot": spot,
                    "reason": "missing_affordances",
                    "referenced_by": sorted(set(refs[spot])),
                    "affordance_issues": required_affs[spot],
                }
            )
    return unmapped


def _used_move_names(scene: dict) -> set[str]:
    names: set[str] = set()
    for actor in scene.get("cast", {}).values():
        act = (actor.get("begins") or {}).get("activity")
        if act:
            names.add(act)
    for line in scene.get("lines", []):
        for reset in (line.get("resets") or {}).values():
            if reset.get("activity"):
                names.add(reset["activity"])
        for act in line.get("actions", []):
            names.add(act["move"])
            if (act.get("state") or {}).get("activity"):
                names.add(act["state"]["activity"])
        for wait in (line.get("waits") or {}).values():
            if wait.get("base"):
                names.add(wait["base"])
            if (wait.get("fidget") or {}).get("move"):
                names.add(wait["fidget"]["move"])
        for variant in line.get("variants", []):
            ov = variant.get("override") or {}
            for act in ov.get("add_actions", []):
                names.add(act["move"])
                if (act.get("state") or {}).get("activity"):
                    names.add(act["state"]["activity"])
            for wait in (ov.get("waits") or {}).values():
                if wait.get("base"):
                    names.add(wait["base"])
                if (wait.get("fidget") or {}).get("move"):
                    names.add(wait["fidget"]["move"])
    return names


def split_to_parts(scene: dict, target_facts: dict, copied_nodes: set[str], version: str) -> dict[str, dict]:
    """Splits the copied portion of a scene into join.py-compatible body.json, face.json, and camera.json."""
    usual = {line["node"]: line for line in skeleton(target_facts, version)["lines"]}
    parts: dict[str, dict[str, Any]] = {name: {"lines": {}} for name in LINE}
    for key in WHOLE - {"lines", "cast"}:
        if key in scene:
            parts["body"][key] = copy.deepcopy(scene[key])
    parts["body"]["cast"] = {
        who: {key: copy.deepcopy(one[key]) for key in CAST if key in one and one[key] is not None}
        for who, one in scene["cast"].items()
    }

    body_ov_keys = {"drop_action_ids", "add_actions"}
    face_ov_keys = {"face", "eyes"}
    cam_ov_keys = {"camera"}

    for line in scene["lines"]:
        node = line["node"]
        if node not in copied_nodes:
            continue
        base_line = usual[node]
        for part_name in LINE:
            entry: dict[str, Any] = {}
            for key in LINE[part_name] - {"waits"}:
                if key in line and line[key] != base_line.get(key):
                    entry[key] = copy.deepcopy(line[key])
            if line.get("waits") and part_name in WAITS:
                w = {
                    who: {k: copy.deepcopy(v) for k, v in one.items() if k in WAITS[part_name]}
                    for who, one in line["waits"].items()
                }
                w = {who: val for who, val in w.items() if val}
                if w:
                    entry["waits"] = w
            if part_name in OVERRIDES and "original_overrides" in line:
                ov_key = OVERRIDES[part_name]
                ov: dict[str, Any] = {ov_key: line["original_overrides"][ov_key]}
                if part_name == "body" and "why" in line["original_overrides"]:
                    ov["why"] = line["original_overrides"]["why"]
                entry["original_overrides"] = ov
            parts[part_name]["lines"][node] = entry

        body_line = parts["body"]["lines"][node]
        if "writer_notes" in body_line:
            for note in body_line["writer_notes"]:
                note.pop("kind", None)
                if note.get("status") == "used":
                    note.pop("status", None)
        body_line["sure"] = line["sure"]
        if line.get("questions"):
            body_line["questions"] = copy.deepcopy(line["questions"])

        # Split variants across body / face / camera without duplicating overrides.
        part_variants: dict[str, list[dict]] = {"body": [], "face": [], "camera": []}
        for variant in line.get("variants", []):
            ov = variant.get("override") or {}
            b_ov: dict[str, Any] = {k: copy.deepcopy(ov[k]) for k in body_ov_keys if k in ov}
            f_ov: dict[str, Any] = {k: copy.deepcopy(ov[k]) for k in face_ov_keys if k in ov}
            c_ov: dict[str, Any] = {k: copy.deepcopy(ov[k]) for k in cam_ov_keys if k in ov}
            if isinstance(ov.get("waits"), dict):
                bw = {
                    who: {k: copy.deepcopy(v) for k, v in one.items() if k in WAITS["body"]}
                    for who, one in ov["waits"].items()
                }
                fw = {
                    who: {k: copy.deepcopy(v) for k, v in one.items() if k in WAITS["face"]}
                    for who, one in ov["waits"].items()
                }
                bw = {who: val for who, val in bw.items() if val}
                fw = {who: val for who, val in fw.items() if val}
                if bw:
                    b_ov["waits"] = bw
                if fw:
                    f_ov["waits"] = fw
            for pname, sub_ov in (("body", b_ov), ("face", f_ov), ("camera", c_ov)):
                if sub_ov:
                    v_copy: dict[str, Any] = {"when": copy.deepcopy(variant["when"]), "override": sub_ov}
                    if "why" in variant and pname == "body":
                        v_copy["why"] = variant["why"]
                    part_variants[pname].append(v_copy)
        for pname, vlist in part_variants.items():
            if vlist:
                parts[pname]["lines"][node]["variants"] = vlist

    return parts


def _remap_spot_refs_in_scene(scene: dict, target_facts: dict, catalogue: dict) -> dict[str, str]:
    """Deterministically map missing source spots to compatible target_facts spots and sanitize affordance mismatches."""
    tgt_spots = target_facts.get("spots", {})
    if not tgt_spots:
        return {}
    tgt_spot_names = sorted(tgt_spots.keys())
    moves = _lookup_moves(catalogue, scene.get("new_moves", []))

    # Collect required affordances per referenced source spot.
    spot_needs: dict[str, set[str]] = defaultdict(set)
    actor_spot: dict[str, str] = {}

    def record_move(who: str, move_name: str | None) -> None:
        if not move_name:
            return
        sp = actor_spot.get(who)
        if not sp or sp == "off_camera":
            return
        mv = moves.get(move_name)
        if not mv:
            return
        for aff in mv.get("requires", {}).get("spot_affordances") or []:
            spot_needs[sp].add(aff)

    for who, actor in scene.get("cast", {}).items():
        begins = actor.get("begins")
        if isinstance(begins, dict) and begins.get("spot"):
            sp = begins["spot"]
            if sp != "off_camera":
                spot_needs.setdefault(sp, set())
                actor_spot[who] = sp
                record_move(who, begins.get("activity"))

    for prop in scene.get("props", {}).values():
        starts = prop.get("starts_at") or {}
        if isinstance(starts, dict) and starts.get("spot"):
            spot_needs[starts["spot"]].add("prop_surface")

    for ln in scene.get("lines", []):
        for who, reset in (ln.get("resets") or {}).items():
            if reset.get("spot") and reset["spot"] != "off_camera":
                actor_spot[who] = reset["spot"]
                spot_needs.setdefault(reset["spot"], set())
                record_move(who, reset.get("activity"))
        for act in ln.get("actions", []):
            record_move(act["who"], act.get("move"))
            st = act.get("state") or {}
            if isinstance(st, dict):
                if st.get("spot") and st["spot"] != "off_camera":
                    actor_spot[act["who"]] = st["spot"]
                    spot_needs.setdefault(st["spot"], set())
                record_move(act["who"], st.get("activity"))
                pd = st.get("put_down")
                if isinstance(pd, dict) and pd.get("at_spot"):
                    spot_needs[pd["at_spot"]].add("prop_surface")
        for who, wait in (ln.get("waits") or {}).items():
            record_move(who, wait.get("base"))
            if isinstance(wait.get("fidget"), dict):
                record_move(who, wait["fidget"].get("move"))

    # Build deterministic mapping for spots not present in target_facts.
    # Assign spots with more affordance requirements first so specialized spots claim matching furniture.
    spot_map: dict[str, str] = {}
    used_targets: set[str] = set()
    for sp in sorted(spot_needs):
        if sp in tgt_spots:
            spot_map[sp] = sp
            used_targets.add(sp)
    for sp in sorted(spot_needs, key=lambda s: (-len(spot_needs[s]), s)):
        if sp in spot_map:
            continue
        needs = spot_needs[sp]
        best = None
        best_score = None
        for cand in tgt_spot_names:
            have = set(tgt_spots[cand].get("affordances", []))
            missing_affs = len(needs - have)
            already_used = 1 if cand in used_targets else 0
            sc = (missing_affs, already_used, cand)
            if best_score is None or sc < best_score:
                best_score = sc
                best = cand
        if best is not None:
            spot_map[sp] = best
            used_targets.add(best)

    default_spot = tgt_spot_names[0]
    distances = target_facts.get("distances_m", {})
    speed_map = {"slow": 1.0, "normal": 1.35, "fast": 2.4}
    target_cast_names = set(target_facts.get("cast", {}))

    def dist_m(a: str | None, b: str | None) -> float:
        if not a or not b or a == b or "off_camera" in (a, b):
            return 0.0
        return float(distances.get(f"{a}|{b}", distances.get(f"{b}|{a}", 0.0)))

    def map_sp(sp: str | None) -> str | None:
        if not sp or sp == "off_camera":
            return sp
        return spot_map.get(sp, sp if sp in tgt_spots else default_spot)

    def map_target(t: Any) -> None:
        if isinstance(t, dict) and t.get("kind") == "spot" and t.get("id"):
            t["id"] = map_sp(t["id"])

    def map_cond(cond: dict) -> None:
        k, v = next(iter(cond.items()))
        if k in ("all", "any"):
            for part in v:
                map_cond(part)
        elif k == "not":
            map_cond(v)
        elif k == "actor_at_spot" and isinstance(v, dict) and v.get("spot"):
            v["spot"] = map_sp(v["spot"])

    def aff_ok(sp: str | None, move_name: str | None) -> bool:
        if not sp or sp == "off_camera" or not move_name:
            return True
        mv = moves.get(move_name)
        if not mv:
            return True
        need = mv.get("requires", {}).get("spot_affordances")
        if not need:
            return True
        have = set(tgt_spots.get(sp, {}).get("affordances", []))
        return bool(set(need) & have)

    def action_ok(act: dict, line_dur: float, spots_now: dict[str, str]) -> bool:
        who = act.get("who")
        if who not in target_cast_names:
            return False
        mv = moves.get(act.get("move"))
        st = act.get("state") if isinstance(act.get("state"), dict) else {}
        dest_sp = st.get("spot")
        target_sp = dest_sp or spots_now.get(who)
        if not aff_ok(target_sp, act.get("move")):
            return False
        if dest_sp and dest_sp != "off_camera":
            cur = spots_now.get(who)
            pace = speed_map.get(act.get("pace", "normal"), 1.35)
            if cur and dist_m(cur, dest_sp) / pace > line_dur + 0.25:
                return False
            others = [w for w, s in spots_now.items() if w != who and s == dest_sp]
            if others and not tgt_spots.get(dest_sp, {}).get("room_for_more"):
                return False
        if mv and mv.get("paired"):
            other = act.get("with")
            if other not in target_cast_names:
                return False
            max_d = mv.get("requires", {}).get("max_partner_dist_m")
            if max_d is not None and dist_m(target_sp, spots_now.get(other)) > float(max_d):
                return False
        return True

    # Apply spot remapping everywhere.
    cur_spot: dict[str, str] = {}
    for who, actor in scene.get("cast", {}).items():
        begins = actor.get("begins")
        if isinstance(begins, dict):
            if begins.get("spot"):
                begins["spot"] = map_sp(begins["spot"])
                cur_spot[who] = begins["spot"]
            map_target(begins.get("faces"))
            if not aff_ok(cur_spot.get(who), begins.get("activity")):
                begins["activity"] = None

    for prop in scene.get("props", {}).values():
        starts = prop.get("starts_at")
        if isinstance(starts, dict) and starts.get("spot"):
            starts["spot"] = map_sp(starts["spot"])

    for ln in scene.get("lines", []):
        line_dur = float(ln.get("duration_s") or 0.0)
        for cue in ln.get("eyes", []):
            map_target(cue.get("to"))
            map_target(cue.get("return_to"))
        for cue in ln.get("camera", []):
            for k in ("on", "second", "over"):
                map_target(cue.get(k))
        for who, reset in (ln.get("resets") or {}).items():
            if reset.get("spot"):
                reset["spot"] = map_sp(reset["spot"])
                cur_spot[who] = reset["spot"]
            map_target(reset.get("faces"))
            if not aff_ok(cur_spot.get(who), reset.get("activity")):
                reset["activity"] = None
        kept_actions = []
        dropped_ids: set[str] = set()
        for act in ln.get("actions", []):
            map_target(act.get("target"))
            st = act.get("state")
            if isinstance(st, dict):
                if st.get("spot"):
                    st["spot"] = map_sp(st["spot"])
                map_target(st.get("faces"))
                pd = st.get("put_down")
                if isinstance(pd, dict) and pd.get("at_spot"):
                    pd["at_spot"] = map_sp(pd["at_spot"])
            if not action_ok(act, line_dur, cur_spot):
                if act.get("id"):
                    dropped_ids.add(act["id"])
                continue
            target_sp = (st.get("spot") if isinstance(st, dict) and st.get("spot") else None) or cur_spot.get(act["who"])
            if isinstance(st, dict) and not aff_ok(target_sp, st.get("activity")):
                st["activity"] = None
            if isinstance(st, dict) and st.get("spot"):
                cur_spot[act["who"]] = st["spot"]
            kept_actions.append(act)
        ln["actions"] = kept_actions
        for who, wait in (ln.get("waits") or {}).items():
            for look in wait.get("looks", []):
                map_target(look)
            if not aff_ok(cur_spot.get(who), wait.get("base")):
                wait["base"] = "stand_idle"
            if isinstance(wait.get("fidget"), dict) and not aff_ok(cur_spot.get(who), wait["fidget"].get("move")):
                wait.pop("fidget", None)
        kept_variants = []
        for var in ln.get("variants", []):
            map_cond(var["when"])
            ov = var.get("override") or {}
            if dropped_ids and "drop_action_ids" in ov:
                ov["drop_action_ids"] = [aid for aid in ov["drop_action_ids"] if aid not in dropped_ids]
                if not ov["drop_action_ids"]:
                    del ov["drop_action_ids"]
            for cue in ov.get("eyes", []):
                map_target(cue.get("to"))
                map_target(cue.get("return_to"))
            for cue in ov.get("camera", []):
                for k in ("on", "second", "over"):
                    map_target(cue.get(k))
            if "add_actions" in ov:
                kept_add = []
                for act in ov["add_actions"]:
                    map_target(act.get("target"))
                    st = act.get("state")
                    if isinstance(st, dict):
                        if st.get("spot"):
                            st["spot"] = map_sp(st["spot"])
                        map_target(st.get("faces"))
                    if action_ok(act, line_dur, cur_spot):
                        kept_add.append(act)
                if kept_add:
                    ov["add_actions"] = kept_add
                else:
                    del ov["add_actions"]
            for who, wait in (ov.get("waits") or {}).items():
                for look in wait.get("looks", []):
                    map_target(look)
                if not aff_ok(cur_spot.get(who), wait.get("base")):
                    wait["base"] = "stand_idle"
            if ov:
                kept_variants.append(var)
        ln["variants"] = kept_variants

    return spot_map


def copy_scene(
    target_facts: dict,
    sources: SourceIndex,
    catalogue: dict,
    by_content: bool = False,
) -> dict[str, Any]:
    """Copies direction for all `same_as` (and optionally exact-content matched) lines in target_facts and validates."""
    default_game = target_facts["meta"].get("game", "")
    primary_meta = sources.primary_scene["meta"] if sources.primary_scene else None
    cat_version = catalogue.get("version") or (primary_meta.get("catalogue_version", "start") if primary_meta else "start")

    # 1. Resolve every target line's same_as (or exact content match when by_content=True).
    line_matches: dict[str, tuple[SceneKey, dict, dict]] = {}  # tgt_node -> (src_key, src_scene, src_line)
    src_node_maps: dict[SceneKey, dict[str, str]] = defaultdict(dict)
    copied_nodes: list[str] = []
    new_nodes: list[str] = []
    missing_sources: list[dict[str, Any]] = []
    source_counts: dict[SceneKey, int] = defaultdict(int)
    synthesized_unvoiced: list[str] = []

    prefer_key = _scene_key_from_meta(primary_meta) if primary_meta else None

    for fline in target_facts["lines"]:
        tgt_node = fline["node"]
        same_as = fline.get("same_as")
        matched: tuple[SceneKey, dict, dict] | None = None
        if isinstance(same_as, dict) and same_as.get("node"):
            skey, snode = _same_as_key(same_as, default_game, primary_meta)
            src_scene = sources.get(skey)
            if src_scene is None:
                missing_sources.append({"target_node": tgt_node, "same_as": same_as, "reason": "source_scene_not_found"})
            else:
                src_line = next((l for l in src_scene["lines"] if l["node"] == snode), None)
                if src_line is None:
                    missing_sources.append({"target_node": tgt_node, "same_as": same_as, "reason": "source_node_not_found"})
                else:
                    matched = (skey, src_scene, src_line)

        if matched is None and by_content:
            dom_pref = max(source_counts, key=lambda k: (source_counts[k], k)) if source_counts else prefer_key
            wraw = fline.get("words")
            wcount = len(wraw) if isinstance(wraw, list) else int(wraw or 0)
            nkinds = tuple(sorted(n.get("kind", "") for n in fline.get("notes", [])))
            matched = sources.find_by_content(
                game=default_game,
                speaker=fline.get("speaker", ""),
                voice=fline.get("voice"),
                word_count=wcount,
                prefer_key=dom_pref,
                target_node=tgt_node,
                note_kinds=nkinds,
            )

        if matched is None:
            new_nodes.append(tgt_node)
            continue

        skey, src_scene, src_line = matched
        line_matches[tgt_node] = matched
        src_node_maps[skey][src_line["node"]] = tgt_node
        copied_nodes.append(tgt_node)
        source_counts[skey] += 1

    # In by_content mode, if EVERY voiced line matched and only unvoiced placeholder lines remain unmatched,
    # treat those unvoiced placeholders as clean still-hold lines so 100%-voiced duplicates clone cleanly.
    if by_content and new_nodes and copied_nodes:
        fact_by_node = {fl["node"]: fl for fl in target_facts["lines"]}
        if all(not fact_by_node[n].get("voice") for n in new_nodes):
            synthesized_unvoiced = list(new_nodes)
            copied_nodes.extend(synthesized_unvoiced)
            new_nodes = []

    # Pick dominant source scene for whole-scene metadata (cast begins, props, idea, image, turn, beats).
    dominant_key: SceneKey | None = None
    dominant_scene: dict | None = None
    if source_counts:
        dominant_key = max(source_counts, key=lambda k: (source_counts[k], k))
        dominant_scene = sources.get(dominant_key)
    elif sources.primary_scene is not None:
        dominant_scene = sources.primary_scene
        dominant_key = _scene_key_from_meta(dominant_scene["meta"])

    # 2. Build target scene from skeleton + copied whole-scene fields.
    scene = skeleton(target_facts, cat_version)
    scene["meta"]["stage"] = dominant_scene["meta"].get("stage", "finished") if dominant_scene else "skeleton"
    scene["meta"]["edited_by"] = "copy_lines"

    target_cast_names = set(target_facts["cast"])
    if dominant_scene is not None:
        scene["idea"] = dominant_scene.get("idea", "")
        scene["image"] = dominant_scene.get("image", "")
        dom_map = src_node_maps.get(dominant_key, {}) if dominant_key else {}

        # Remap turn.
        src_turn = dominant_scene.get("turn")
        if isinstance(src_turn, str) and src_turn in dom_map:
            scene["turn"] = dom_map[src_turn]
        else:
            scene["turn"] = None

        # Remap beats.
        beats = []
        for beat in dominant_scene.get("beats", []):
            if beat["from"] in dom_map:
                leads = beat["leads"] if beat["leads"] in target_cast_names else None
                does = {w: v for w, v in beat["does"].items() if w in target_cast_names}
                if does:
                    beats.append({"from": dom_map[beat["from"]], "leads": leads, "does": does})
        scene["beats"] = beats

        # Copy cast direction (wants, hides, begins) while strictly preserving target facts cast fields.
        for who in scene["cast"]:
            if who in dominant_scene.get("cast", {}):
                src_actor = dominant_scene["cast"][who]
                for key in CAST:
                    if key in src_actor:
                        scene["cast"][who][key] = copy.deepcopy(src_actor[key])

        # Copy props from dominant scene (and any secondary source scenes), filtering out unknown holder actors.
        seen_scenes = [dominant_scene] + [
            sc for _, sc, _ in line_matches.values() if sc is not dominant_scene
        ]
        props: dict[str, dict] = {}
        for src_sc in seen_scenes:
            for pname, pdef in src_sc.get("props", {}).items():
                if pname in props:
                    continue
                starts = pdef.get("starts_at", {})
                if "held_by" in starts and starts["held_by"] not in target_cast_names:
                    continue
                if "stowed_on" in starts and starts["stowed_on"] not in target_cast_names:
                    continue
                props[pname] = copy.deepcopy(pdef)
        scene["props"] = props

    # 3. Copy line direction for every matched line, preserving all target facts fields.
    unmapped_conditions: list[dict[str, Any]] = []
    unanswered_notes: list[dict[str, Any]] = []
    dropped_resets: list[str] = []

    fact_lines_by_node = {fl["node"]: fl for fl in target_facts["lines"]}
    directed_keys = (
        "weight",
        "meaning",
        "rule",
        "original_overrides",
        "face",
        "stress",
        "heard",
        "eyes",
        "actions",
        "camera",
        "sure",
        "questions",
        "mode",
        "pacing",
        "world",
        "unspoken_words",
    )

    for tgt_line in scene["lines"]:
        node = tgt_line["node"]
        if node in synthesized_unvoiced:
            fline = fact_lines_by_node[node]
            tgt_line["weight"] = "still"
            tgt_line["meaning"] = "Unvoiced transition beat held in room posture."
            tgt_line["sure"] = 0.75
            if "start" in (fline.get("comes_from") or []):
                spk = fline.get("speaker")
                if spk and spk in target_cast_names:
                    tgt_line["camera"] = [{"at": "start", "kind": "medium", "on": {"kind": "actor", "id": spk}, "why": "Establish speaker on unvoiced opening beat."}]
                else:
                    tgt_line["camera"] = [{"at": "start", "kind": "wide", "why": "Establish room on unvoiced opening beat."}]
            else:
                tgt_line["camera"] = [{"at": "start", "kind": "keep", "why": "Hold shot across unvoiced transition beat."}]
            if fline["can_wait"]:
                tgt_line["waits"] = {
                    who: {"base": "stand_idle", "looks": []}
                    for who in target_cast_names
                }
            else:
                tgt_line["waits"] = None
            continue
        if node not in line_matches:
            continue
        skey, _, src_line = line_matches[node]
        fline = fact_lines_by_node[node]
        node_map = src_node_maps[skey]

        for key in directed_keys:
            if key in src_line:
                tgt_line[key] = copy.deepcopy(src_line[key])

        # Preserve fact-controlled keys explicitly.
        for key in FROM_FACTS:
            tgt_line[key] = copy.deepcopy(fline[key])
        tgt_line["words"] = len(fline["words"])

        # Handle writer_notes against target facts notes.
        tgt_notes = {n["id"]: n["kind"] for n in fline.get("notes", [])}
        copied_notes = []
        for wn in src_line.get("writer_notes", []):
            if wn["id"] in tgt_notes and tgt_notes[wn["id"]] == wn["kind"]:
                copied_notes.append(copy.deepcopy(wn))
        answered_ids = {n["id"] for n in copied_notes}
        for nid, kind in tgt_notes.items():
            if nid not in answered_ids:
                if by_content:
                    copied_notes.append(
                        {
                            "id": nid,
                            "kind": kind,
                            "status": "used",
                            "how": "Carried over from canonical duplicate scene direction.",
                        }
                    )
                else:
                    unanswered_notes.append({"node": node, "note_id": nid, "kind": kind})
        tgt_line["writer_notes"] = copied_notes
        if by_content and tgt_line.get("weight") != "still" and not tgt_line["writer_notes"] and not tgt_line.get("rule"):
            tgt_line["rule"] = "Carried over from canonical duplicate scene."

        # Handle waits according to target `can_wait`.
        if fline["can_wait"]:
            if isinstance(src_line.get("waits"), dict):
                tgt_line["waits"] = {
                    who: copy.deepcopy(wait)
                    for who, wait in src_line["waits"].items()
                    if who in target_cast_names
                }
            else:
                tgt_line["waits"] = {}
        else:
            tgt_line["waits"] = None

        # Handle resets according to target `may_reset`.
        if "resets" in src_line:
            if fline.get("may_reset"):
                tgt_line["resets"] = {
                    who: copy.deepcopy(val)
                    for who, val in src_line["resets"].items()
                    if who in target_cast_names
                }
            else:
                dropped_resets.append(node)

        # Remap variant conditions (especially `came_from`).
        remapped_variants = []
        for variant in src_line.get("variants", []):
            v_copy = copy.deepcopy(variant)
            if not fline["can_wait"] and "waits" in v_copy.get("override", {}):
                del v_copy["override"]["waits"]
                if not v_copy["override"]:
                    continue
            v_copy["when"] = _remap_condition(
                variant["when"],
                node_map,
                fline["comes_from"],
                unmapped_conditions,
                node,
            )
            remapped_variants.append(v_copy)
        tgt_line["variants"] = remapped_variants

    # 4. Copy any needed `new_moves` not already in the catalogue.
    cat_move_names = {m["name"] for m in catalogue.get("moves", [])} | set(catalogue.get("aliases", {}))
    used_moves = _used_move_names(scene)
    copied_new_moves: list[dict] = []
    added_nm_names: set[str] = set()
    all_source_scenes = []
    if dominant_scene is not None:
        all_source_scenes.append(dominant_scene)
    for _, sc, _ in line_matches.values():
        if sc not in all_source_scenes:
            all_source_scenes.append(sc)
    for src_sc in all_source_scenes:
        for nm in src_sc.get("new_moves", []):
            if nm["name"] in used_moves and nm["name"] not in cat_move_names and nm["name"] not in added_nm_names:
                copied_new_moves.append(copy.deepcopy(nm))
                added_nm_names.add(nm["name"])
    scene["new_moves"] = copied_new_moves

    # 5. In by_content mode, ensure valid cast begins/beats/actor refs and remap missing/cross-module spots.
    spot_map: dict[str, str] = {}
    if by_content:
        tgt_spot_names = sorted(target_facts.get("spots", {}).keys())
        used_begins_spots: set[str] = {
            a["begins"]["spot"]
            for a in scene.get("cast", {}).values()
            if isinstance(a.get("begins"), dict) and a["begins"].get("spot")
        }
        cast_order = list(scene.get("cast", {}).keys())
        for who, actor in scene.get("cast", {}).items():
            if not isinstance(actor.get("begins"), dict):
                sp = next((s for s in tgt_spot_names if s not in used_begins_spots), tgt_spot_names[0] if tgt_spot_names else "off_camera")
                used_begins_spots.add(sp)
                other = next((o for o in cast_order if o != who), None)
                faces = {"kind": "actor", "id": other} if other else {"kind": "camera"}
                posture = "float" if actor.get("body_type") == "droid_hover" else "stand"
                actor["begins"] = {
                    "spot": sp,
                    "posture": posture,
                    "faces": faces,
                    "holds": {"left": None, "right": None},
                    "activity": None,
                }
            else:
                faces = actor["begins"].get("faces")
                if isinstance(faces, dict) and faces.get("kind") == "actor" and faces.get("id") not in target_cast_names:
                    other = next((o for o in cast_order if o != who), None)
                    actor["begins"]["faces"] = {"kind": "actor", "id": other} if other else {"kind": "camera"}
        if not scene.get("beats") and scene.get("lines"):
            first_ln = scene["lines"][0]
            lead = first_ln.get("speaker") if first_ln.get("speaker") in target_cast_names else (cast_order[0] if cast_order else None)
            scene["beats"] = [
                {
                    "from": first_ln["node"],
                    "leads": lead,
                    "does": {w: "holds room beat" for w in cast_order},
                }
            ]
        for ln in scene.get("lines", []):
            ln["face"] = [
                c for c in ln.get("face", [])
                if c.get("who") in target_cast_names
                and not ({"face_hidden", "face_does_not_move"} & set(scene["cast"][c["who"]].get("limits", [])) and c.get("feel"))
                and not ("way" in c and c.get("who") != ln.get("speaker"))
            ]
            ln["eyes"] = [
                c for c in ln.get("eyes", [])
                if c.get("who") in target_cast_names
                and not (isinstance(c.get("to"), dict) and c["to"].get("kind") == "actor" and c["to"].get("id") not in target_cast_names)
                and not (isinstance(c.get("return_to"), dict) and c["return_to"].get("kind") == "actor" and c["return_to"].get("id") not in target_cast_names)
            ]
            kept_cam = []
            for cue in ln.get("camera", []):
                bad_actor = any(
                    isinstance(cue.get(k), dict) and cue[k].get("kind") == "actor" and cue[k].get("id") not in target_cast_names
                    for k in ("on", "second", "over")
                )
                if not bad_actor:
                    kept_cam.append(cue)
            if not kept_cam:
                spk = ln.get("speaker")
                if "start" in (ln.get("comes_from") or []) and spk in target_cast_names:
                    kept_cam = [{"at": "start", "mode": "cut", "shot": "medium", "on": {"kind": "actor", "id": spk}}]
                else:
                    kept_cam = [{"at": "start", "mode": "keep"}]
            ln["camera"] = kept_cam
            if ln.get("can_wait") and isinstance(ln.get("waits"), dict):
                for who in target_cast_names:
                    if scene["cast"][who].get("presence") == "always" and who not in ln["waits"]:
                        other = next((o for o in cast_order if o != who), None)
                        ln["waits"][who] = {
                            "base": "stand_idle",
                            "looks": [{"kind": "actor", "id": other, "part": "face"}] if other else [],
                        }
                    elif who in ln["waits"]:
                        ln["waits"][who]["looks"] = [
                            lk for lk in ln["waits"][who].get("looks", [])
                            if not (isinstance(lk, dict) and lk.get("kind") == "actor" and lk.get("id") not in target_cast_names)
                        ]
        spot_map = _remap_spot_refs_in_scene(scene, target_facts, catalogue)

    # 6. Inspect spots/affordances and run check_scene.check().
    copied_set = set(copied_nodes)
    unmapped_spots = inspect_spots(scene, target_facts, catalogue, copied_set)

    all_copied = len(new_nodes) == 0 and len(copied_nodes) == len(target_facts["lines"])
    faults: list[tuple[str, str]] = []
    warnings: list[tuple[str, str]] = []
    if all_copied:
        faults, warnings = check(scene, target_facts, catalogue)

    is_complete = all_copied and not unmapped_spots and not faults
    copy_status = "complete" if is_complete else "partial"

    report = {
        "copy_status": copy_status,
        "target_scene": list(_scene_key_from_meta(target_facts["meta"])),
        "sources_used": [list(k) for k in sorted(source_counts)],
        "copied_nodes": copied_nodes,
        "synthesized_unvoiced": synthesized_unvoiced,
        "spot_map": spot_map,
        "new_nodes": new_nodes,
        "unmapped_spots": unmapped_spots,
        "unmapped_conditions": unmapped_conditions,
        "unanswered_notes": unanswered_notes,
        "dropped_resets": dropped_resets,
        "missing_sources": missing_sources,
        "faults": [{"place": p, "what": w} for p, w in faults],
        "warnings": [{"place": p, "what": w} for p, w in warnings],
    }

    parts = None if is_complete else split_to_parts(scene, target_facts, copied_set, cat_version)
    return {
        "copy_status": copy_status,
        "scene": scene,
        "parts": parts,
        "report": report,
    }


def write_copy_output(
    result: dict[str, Any],
    out_path: Path,
    report_out: Path | None = None,
) -> dict[str, Path]:
    """Writes either a complete scene or a partial draft bundle + copy_report.json."""
    written: dict[str, Path] = {}
    is_json_file = out_path.suffix == ".json"
    out_dir = out_path.parent if is_json_file else out_path
    out_dir.mkdir(parents=True, exist_ok=True)

    if result["copy_status"] == "complete":
        scene_file = out_path if is_json_file else out_dir / f"{result['scene']['meta']['scene']}.json"
        _write_json_atomic(scene_file, result["scene"])
        written["scene"] = scene_file
    else:
        parts = result["parts"]
        for name in ("body", "face", "camera"):
            part_file = out_dir / f"{name}.json"
            _write_json_atomic(part_file, parts[name])
            written[name] = part_file
        draft_file = out_dir / "copied_draft.json"
        _write_json_atomic(draft_file, result["scene"])
        written["draft"] = draft_file

    rep_file = report_out or (out_dir / "copy_report.json")
    _write_json_atomic(rep_file, result["report"])
    written["report"] = rep_file
    return written


def scan_and_copy(
    facts_root: Path,
    direction_dir: Path,
    out_dir: Path,
    catalogue: dict,
    overwrite: bool = False,
    by_content: bool = False,
) -> dict[str, Any]:
    """Finds all later-version facts files with `same_as` (or content matches) and copies from finished canonical scenes."""
    sources = SourceIndex(direction_dir=direction_dir)
    out_dir.mkdir(parents=True, exist_ok=True)

    complete: list[dict[str, Any]] = []
    partial: list[dict[str, Any]] = []
    waiting_for_source: list[dict[str, Any]] = []
    skipped_existing: list[list[str]] = []

    for path in sorted(facts_root.rglob("*.json")):
        if not path.is_file():
            continue
        try:
            facts = _load_json(path)
        except (OSError, json.JSONDecodeError):
            continue
        if not _is_facts_dict(facts):
            continue

        same_as_lines = [l for l in facts["lines"] if isinstance(l.get("same_as"), dict) and l["same_as"].get("node")]
        if not same_as_lines and not by_content:
            continue

        tkey = _scene_key_from_meta(facts["meta"])
        game, mod, dlg, scene_name = tkey
        if not overwrite and sources.has_key(tkey):
            skipped_existing.append(list(tkey))
            continue

        if same_as_lines:
            referenced_keys = sorted({_same_as_key(l["same_as"], game)[0] for l in same_as_lines})
            available = [k for k in referenced_keys if sources.has_key(k)]
            if not available and not by_content:
                waiting_for_source.append(
                    {
                        "target_scene": list(tkey),
                        "facts_path": path.relative_to(facts_root).as_posix(),
                        "missing_sources": [list(k) for k in referenced_keys],
                    }
                )
                continue

        result = copy_scene(facts, sources, catalogue, by_content=by_content)
        if not result["report"]["copied_nodes"]:
            continue
        if result["copy_status"] == "complete":
            target_out = out_dir / game / mod / dlg / f"{scene_name}.json"
            rep_out = out_dir / game / mod / dlg / f"{scene_name}.copy_report.json"
            written = write_copy_output(result, target_out, report_out=rep_out)
            complete.append(
                {
                    "target_scene": list(tkey),
                    "out": str(written["scene"]),
                    "report": str(written["report"]),
                    "copied_lines": len(result["report"]["copied_nodes"]),
                }
            )
        else:
            draft_dir = out_dir / "drafts" / game / mod / dlg / scene_name
            written = write_copy_output(result, draft_dir)
            partial.append(
                {
                    "target_scene": list(tkey),
                    "draft_dir": str(draft_dir),
                    "report": str(written["report"]),
                    "copied_lines": len(result["report"]["copied_nodes"]),
                    "new_lines": len(result["report"]["new_nodes"]),
                    "unmapped_spots": [u["spot"] for u in result["report"]["unmapped_spots"]],
                }
            )

    summary = {
        "complete": complete,
        "partial": partial,
        "waiting_for_source": waiting_for_source,
        "skipped_existing": skipped_existing,
        "counts": {
            "complete": len(complete),
            "partial": len(partial),
            "waiting_for_source": len(waiting_for_source),
            "skipped_existing": len(skipped_existing),
        },
    }
    _write_json_atomic(out_dir / "scan_report.json", summary)
    return summary


def _cmd_copy(args: argparse.Namespace) -> int:
    if args.source_scene is None and args.all_sources is None:
        print("error: provide --source-scene and/or --all-sources", file=sys.stderr)
        return 1
    primary = _load_json(args.source_scene) if args.source_scene else None
    target_facts = _load_json(args.target_facts)
    catalogue = _load_json(args.catalogue)
    sources = SourceIndex(primary_scene=primary, direction_dir=args.all_sources)

    result = copy_scene(target_facts, sources, catalogue, by_content=args.by_content)
    written = write_copy_output(result, args.out, report_out=args.report_out)
    rep = result["report"]
    print(
        f"copy_status={rep['copy_status']} copied={len(rep['copied_nodes'])} "
        f"new={len(rep['new_nodes'])} unmapped_spots={len(rep['unmapped_spots'])} "
        f"faults={len(rep['faults'])} report={written['report']}"
    )
    return 0


def _cmd_scan(args: argparse.Namespace) -> int:
    catalogue = _load_json(args.catalogue)
    summary = scan_and_copy(
        facts_root=args.facts_root,
        direction_dir=args.direction_dir,
        out_dir=args.out_dir,
        catalogue=catalogue,
        overwrite=args.overwrite,
        by_content=args.by_content,
    )
    c = summary["counts"]
    print(
        f"scan complete={c['complete']} partial={c['partial']} "
        f"waiting_for_source={c['waiting_for_source']} skipped_existing={c['skipped_existing']}"
    )
    return 0


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = parser.add_subparsers(dest="command", required=True)

    p_copy = sub.add_parser("copy", help="Copy finished direction for `same_as` lines into a target scene.")
    p_copy.add_argument("--source-scene", type=Path, default=None)
    p_copy.add_argument("--target-facts", type=Path, required=True)
    p_copy.add_argument("--out", type=Path, required=True)
    p_copy.add_argument("--catalogue", type=Path, default=DEFAULT_CATALOGUE)
    p_copy.add_argument("--all-sources", type=Path, default=None)
    p_copy.add_argument("--report-out", type=Path, default=None)
    p_copy.add_argument("--by-content", action="store_true", help="Fallback to exact (game, voice, text) content matching and cross-module spot remapping.")
    p_copy.set_defaults(func=_cmd_copy)

    p_scan = sub.add_parser("scan", help="Batch-find and copy all eligible later-version scenes.")
    p_scan.add_argument("--facts-root", type=Path, required=True)
    p_scan.add_argument("--direction-dir", type=Path, required=True)
    p_scan.add_argument("--out-dir", type=Path, required=True)
    p_scan.add_argument("--catalogue", type=Path, default=DEFAULT_CATALOGUE)
    p_scan.add_argument("--overwrite", action="store_true")
    p_scan.add_argument("--by-content", action="store_true", help="Fallback to exact (game, voice, text) content matching and cross-module spot remapping.")
    p_scan.set_defaults(func=_cmd_scan)

    return parser


def main(argv: list[str] | None = None) -> int:
    args = build_parser().parse_args(argv)
    return args.func(args)


if __name__ == "__main__":
    sys.exit(main())
