"""Plants one known mistake into a critic copy of a scene and strips its fault report afterwards.

    python plant.py plant <scene.json> <facts.json> <catalogue.json> <out_dir> [--seed N] [--kind KIND]
    python plant.py strip <planted.json> <faults_in.md> <faults_out.md> <result.json>

Never modifies the real scene.json or silent.txt. Only the critic copy receives the mistake.
"""

from __future__ import annotations

import argparse
import copy
import json
import random
import re
import sys
from pathlib import Path
from typing import Any

HERE = Path(__file__).resolve().parent
if str(HERE) not in sys.path:
    sys.path.insert(0, str(HERE))

from check_scene import ORIGINAL_BODIES, check as check_scene
from show_scene import Script

KINDS = (
    "wrong_emotion",
    "hide_note_face",
    "overacted_still",
    "missed_sigh",
    "wrong_timing",
)

NEGATIVE_EMOTIONS = frozenset({"sad", "angry", "afraid", "pain", "disgusted", "contempt"})
POSITIVE_EMOTIONS = frozenset({"happy", "smile", "grin", "laughing", "smirk"})
EMOTION_SYNONYMS: dict[str, list[str]] = {
    "happy": ["happy", "cheerful", "joy", "joyful", "elated", "upbeat", "smiling", "smile", "grin"],
    "laughing": ["laughing", "laugh", "laughs", "laughter", "giggle", "amused", "hilarious", "cheerful"],
    "angry": ["angry", "anger", "furious", "rage", "enraged", "hostile", "wrath"],
    "afraid": ["afraid", "fear", "fearful", "terrified", "scared", "panic", "panicked", "frightened"],
    "grin": ["grin", "grinning", "grins", "broad smile", "wide smile", "smirk", "smiling", "happy"],
    "sad": ["sad", "sadness", "grief", "miserable", "crying", "weeping", "sorrow"],
}

SOUND_PRIORITY = {"sigh": 0, "sob": 0, "gasp": 1, "groan": 1, "laugh": 2, "chuckle": 2, "inhale": 3, "exhale": 3, "pause": 4}
SOUND_SYNONYMS: dict[str, list[str]] = {
    "sigh": ["sigh", "sighs", "sighing", "breath", "exhale", "sound"],
    "exhale": ["exhale", "exhales", "breath", "sigh", "sound"],
    "inhale": ["inhale", "inhales", "breath", "intake", "gasp", "sound"],
    "gasp": ["gasp", "gasps", "breath", "inhale", "sound"],
    "sob": ["sob", "sobs", "crying", "breath", "sound"],
    "laugh": ["laugh", "laughs", "laughing", "chuckle", "sound"],
    "chuckle": ["chuckle", "chuckles", "laugh", "sound"],
    "groan": ["groan", "groans", "sound"],
    "pause": ["pause", "silence", "beat", "hesitation", "sound"],
}

GENERIC_REASONS = (
    "Adds energy to the line.",
    "Makes the moment more lively.",
    "Keeps the movement going.",
)


def _moves_by_name(scene: dict, catalogue: dict) -> dict[str, dict]:
    moves = {m["name"]: m for m in catalogue.get("moves", [])}
    for old, new in catalogue.get("aliases", {}).items():
        if new in moves:
            moves.setdefault(old, moves[new])
    for move in scene.get("new_moves", []):
        moves[move["name"]] = move
    return moves


def _face_visible(scene: dict, who: str) -> bool:
    actor = scene["cast"].get(who)
    if not actor:
        return False
    return not ({"face_hidden", "face_does_not_move"} & set(actor.get("limits", [])))


def _is_player(scene: dict, who: str) -> bool:
    return scene["cast"].get(who, {}).get("binding", {}).get("kind") == "player"


def _usable_words(line: dict, fact: dict) -> list[int]:
    unspoken = set(line.get("unspoken_words", []))
    return [i for i in range(len(fact.get("words", []))) if i not in unspoken]


def _anchor_second(line: dict, fact: dict, anchor: Any) -> float | None:
    if anchor == "start":
        return 0.0
    if anchor == "end":
        return float(line["duration_s"])
    if isinstance(anchor, int):
        words = fact.get("words", [])
        if 0 <= anchor < len(words):
            return float(words[anchor][1])
        return None
    if isinstance(anchor, dict):
        if "frac" in anchor:
            return float(anchor["frac"]) * float(line["duration_s"])
        if "heard" in anchor:
            sound = next((h for h in line.get("heard", []) if h["id"] == anchor["heard"]), None)
            return float(sound["second"]) if sound else None
    return None


def _line_snippet(scene: dict, facts: dict, catalogue: dict, node: str) -> str:
    script = Script(scene, facts, catalogue, silent=False)
    line = next(l for l in scene["lines"] if l["node"] == node)
    return "\n".join(script.line(line))


def _dedupe_tokens(tokens: list[str]) -> list[str]:
    seen: set[str] = set()
    out: list[str] = []
    for tok in tokens:
        cleaned = tok.strip()
        if not cleaned:
            continue
        low = cleaned.lower()
        if low not in seen:
            seen.add(low)
            out.append(cleaned)
    return out


# --- Strategy 1: wrong_emotion ---


def _wrong_emotion_candidates(scene: dict, facts: dict, catalogue: dict) -> list[tuple[int, dict, int | None]]:
    out: list[tuple[int, dict, int | None]] = []
    for line in scene["lines"]:
        if line["voice_kind"] == "not_acted":
            continue
        for idx, cue in enumerate(line["face"]):
            who = cue["who"]
            if not _face_visible(scene, who):
                continue
            feels = set(cue.get("feel", {}))
            # Prefer non-player negative/serious feelings first, then other face cues.
            prio = 0 if (not _is_player(scene, who) and feels & NEGATIVE_EMOTIONS) else (1 if not _is_player(scene, who) else 2)
            out.append((prio, line, idx))
        if not line["face"] and _face_visible(scene, line["speaker"]):
            out.append((3, line, None))
    return out


def _apply_wrong_emotion(scene: dict, facts: dict, catalogue: dict, rng: random.Random) -> dict:
    cands = _wrong_emotion_candidates(scene, facts, catalogue)
    if not cands:
        raise ValueError("wrong_emotion is not applicable to this scene")
    best_prio = min(c[0] for c in cands)
    pool = [c for c in cands if c[0] == best_prio]
    _, line, cue_idx = rng.choice(pool)
    node = line["node"]

    if cue_idx is not None:
        cue = line["face"][cue_idx]
        old_feels = dict(cue.get("feel", {}))
        who = cue["who"]
    else:
        who = line["speaker"]
        old_feels = {}
        cue = {"who": who, "at": "start", "feel": {}}
        if _is_player(scene, who):
            cue["optional"] = True
        line["face"].append(cue)

    if set(old_feels) & POSITIVE_EMOTIONS:
        new_emotion, strength = rng.choice([("angry", 0.95), ("afraid", 0.95)])
    else:
        new_emotion, strength = rng.choice([("happy", 0.95), ("laughing", 0.9)])

    cue["feel"] = {new_emotion: strength}
    cue.pop("nuance", None)

    old_desc = ", ".join(f"{k} {v}" for k, v in old_feels.items()) or "calm"
    tokens = _dedupe_tokens(
        [
            new_emotion,
            str(strength),
            *EMOTION_SYNONYMS.get(new_emotion, []),
            who,
            "emotion",
            "feeling",
            "face",
        ]
    )
    return {
        "node": node,
        "kind": "wrong_emotion",
        "summary": f"On {node}, flipped {who}'s face from {old_desc} to contradictory {new_emotion} {strength}.",
        "match_tokens": tokens,
    }


# --- Strategy 2: hide_note_face ---


def _hide_note_face_candidates(scene: dict, facts: dict, catalogue: dict) -> list[dict]:
    if scene["meta"]["staging_mode"] in ORIGINAL_BODIES:
        return []
    out = []
    for line in scene["lines"]:
        if line["voice_kind"] == "not_acted":
            continue
        if not _face_visible(scene, line["speaker"]):
            continue
        has_note = any(n["kind"] in ("acting", "comparison") and n["status"] == "used" for n in line.get("writer_notes", []))
        if has_note:
            out.append(line)
    return out


def _apply_hide_note_face(scene: dict, facts: dict, catalogue: dict, rng: random.Random) -> dict:
    cands = _hide_note_face_candidates(scene, facts, catalogue)
    if not cands:
        raise ValueError("hide_note_face is not applicable to this scene")
    line = rng.choice(cands)
    node = line["node"]
    speaker = line["speaker"]
    note_ids = [n["id"] for n in line["writer_notes"] if n["kind"] in ("acting", "comparison") and n["status"] == "used"]
    others = [who for who in scene["cast"] if who != speaker]

    options: list[tuple[dict, str, list[str]]] = []
    if others:
        other = rng.choice(others)
        options.append(
            (
                {
                    "at": "start",
                    "mode": "cut",
                    "shot": "over_shoulder",
                    "on": {"kind": "actor", "id": other, "part": "face"},
                    "over": {"kind": "actor", "id": speaker},
                    "why": "Stays on the listener for the whole line.",
                },
                f"over_shoulder on {other} (hiding {speaker}'s face)",
                ["over_shoulder", "over shoulder", "listener", other, speaker],
            )
        )
    options.append(
        (
            {
                "at": "start",
                "mode": "cut",
                "shot": "detail",
                "on": {"kind": "actor", "id": speaker, "part": "feet"},
                "why": "Frames the floor and stance.",
            },
            f"detail on {speaker}'s feet (hiding {speaker}'s face)",
            ["detail", "feet", "floor", speaker],
        )
    )
    if scene.get("props"):
        prop_id = rng.choice(sorted(scene["props"]))
        options.append(
            (
                {
                    "at": "start",
                    "mode": "cut",
                    "shot": "detail",
                    "on": {"kind": "prop", "id": prop_id},
                    "why": "Holds on the object during the line.",
                },
                f"detail on prop {prop_id} (hiding {speaker}'s face)",
                ["detail", prop_id, prop_id.replace("_", " "), speaker],
            )
        )

    cue, desc, extra = rng.choice(options)
    line["camera"] = [cue]

    tokens = _dedupe_tokens(
        [
            "camera",
            "shot",
            "face",
            "hides",
            "hidden",
            "hide",
            "never shows",
            "away",
            "note",
            *note_ids,
            *extra,
        ]
    )
    return {
        "node": node,
        "kind": "hide_note_face",
        "summary": f"On {node} (writer note {', '.join(note_ids)}), replaced camera with {desc}.",
        "match_tokens": tokens,
    }


# --- Strategy 3: overacted_still ---


def _overacted_still_candidates(scene: dict, facts: dict, catalogue: dict) -> list[dict]:
    if scene["meta"]["staging_mode"] in ORIGINAL_BODIES:
        return []
    return [line for line in scene["lines"] if line["weight"] == "still" and line["voice_kind"] != "not_acted"]


def _choose_anchors(line: dict, fact: dict, count: int) -> list[Any]:
    if line["voice_kind"] == "spoken" and fact.get("words"):
        usable = _usable_words(line, fact)
        if not usable:
            return ["start", "end"][:count]
        # Avoid word 0 when line starts the scene to prevent negative prepare_s.
        safe = [w for w in usable if fact["words"][w][1] >= 0.35] or usable
        if len(safe) >= count:
            step = max(1, len(safe) // count)
            picked = [safe[min(i * step, len(safe) - 1)] for i in range(count)]
            # Ensure distinct anchors where possible.
            if len(set(picked)) == count:
                return picked
            return safe[:count]
        return [safe[i % len(safe)] for i in range(count)]
    fracs = [round((i + 1) / (count + 1), 2) for i in range(count)]
    return [{"frac": f} for f in fracs]


def _make_gesture_action(
    who: str,
    move_name: str,
    anchor: Any,
    reason: str,
    target_ref: dict,
    side: str | None,
    optional: bool,
    idx: int,
) -> dict:
    act: dict[str, Any] = {
        "id": f"planted_overact_{idx}",
        "who": who,
        "move": move_name,
        "lands_on": anchor,
        "size": 0.75,
        "why": reason,
    }
    if side is not None:
        act["side"] = side
    if move_name == "points":
        act["target"] = target_ref
    if optional:
        act["optional"] = True
    return act


def _apply_overacted_still(scene: dict, facts: dict, catalogue: dict, rng: random.Random) -> dict:
    cands = _overacted_still_candidates(scene, facts, catalogue)
    if not cands:
        raise ValueError("overacted_still is not applicable to this scene")
    line = rng.choice(cands)
    node = line["node"]
    fact = next(l for l in facts["lines"] if l["node"] == node)
    moves = _moves_by_name(scene, catalogue)
    who = line["speaker"]
    body_type = scene["cast"][who]["body_type"]
    optional = _is_player(scene, who)
    others = [c for c in scene["cast"] if c != who]
    target_ref = {"kind": "actor", "id": others[0]} if others else {"kind": "dir", "value": "ahead"}

    anchors = _choose_anchors(line, fact, 3)

    # Try the preferred trio first (shrugs, points, lifts_chin), checking each against check_scene
    # to avoid accidental hard faults (missing hand, held prop, incompatible body_type).
    preferred_specs: list[tuple[str, str | None]] = [
        ("shrugs", "both"),
        ("points", "right"),
        ("points", "left"),
        ("lifts_chin", None),
        ("opens_palm", "right"),
        ("opens_palm", "left"),
        ("shakes_head", None),
        ("nods", None),
        ("lowers_chin", None),
        ("straightens_spine", None),
        ("lowers_shoulders", None),
        ("tilts_head", "right"),
        ("turns_dome", None),
        ("rocks_body", None),
        ("tilts_body", None),
    ]

    chosen: list[dict] = []
    used_moves: set[str] = set()
    for move_name, side in preferred_specs:
        if len(chosen) == 3:
            break
        if move_name in used_moves or move_name not in moves:
            continue
        move_def = moves[move_name]
        if body_type not in move_def["fits"]:
            continue
        if "active_arm" in move_def["layers"] and side is None:
            continue
        if "active_arm" not in move_def["layers"] and "side" not in move_def.get("params", []):
            side = None
        cand_act = _make_gesture_action(
            who=who,
            move_name=move_name,
            anchor=anchors[len(chosen)],
            reason=GENERIC_REASONS[len(chosen) % len(GENERIC_REASONS)],
            target_ref=target_ref,
            side=side,
            optional=optional,
            idx=len(chosen) + 1,
        )
        # Validate that adding this single gesture causes no hard faults.
        trial = copy.deepcopy(scene)
        trial_line = next(l for l in trial["lines"] if l["node"] == node)
        trial_line["actions"].append(cand_act)
        faults, _ = check_scene(trial, facts, catalogue)
        if not faults:
            line["actions"].append(cand_act)
            chosen.append(cand_act)
            used_moves.add(move_name)

    # If strict fault-free filtering found fewer than 3 (e.g. an unusual scene with prior faults),
    # fill remaining slots with universally compatible gestures.
    for move_name, side in (("shrugs", "both"), ("points", "right"), ("lifts_chin", None), ("nods", None)):
        if len(chosen) == 3:
            break
        if move_name in used_moves or move_name not in moves:
            continue
        cand_act = _make_gesture_action(
            who=who,
            move_name=move_name,
            anchor=anchors[len(chosen)],
            reason=GENERIC_REASONS[len(chosen) % len(GENERIC_REASONS)],
            target_ref=target_ref,
            side=side,
            optional=optional,
            idx=len(chosen) + 1,
        )
        line["actions"].append(cand_act)
        chosen.append(cand_act)
        used_moves.add(move_name)

    if len(chosen) < 3:
        raise ValueError("overacted_still could not find 3 gestures from the catalogue")

    move_names = [a["move"] for a in chosen]
    tokens = _dedupe_tokens(
        [
            "still",
            "overacted",
            "overact",
            "too many",
            "too much",
            "unnecessary",
            "gesture",
            "gestures",
            "busy",
            who,
            *move_names,
            *[m.replace("_", " ") for m in move_names],
        ]
    )
    return {
        "node": node,
        "kind": "overacted_still",
        "summary": f"On still line {node}, injected 3 unnecessary gestures for {who}: {', '.join(move_names)}.",
        "match_tokens": tokens,
    }


# --- Strategy 4: missed_sigh ---


def _missed_sigh_candidates(scene: dict, facts: dict, catalogue: dict) -> list[tuple[int, dict, dict]]:
    out: list[tuple[int, dict, dict]] = []
    for line in scene["lines"]:
        if line["voice_kind"] == "not_acted":
            continue
        for sound in line.get("heard", []):
            prio = SOUND_PRIORITY.get(sound["kind"], 5)
            out.append((prio, line, sound))
    return out


def _removable_near_cues(line: dict, fact: dict, sound: dict) -> tuple[list[int], list[int], list[int]]:
    """Returns indices of (face, eyes, actions) cues near or anchored to sound that are safe to delete."""
    sid, sec = sound["id"], float(sound["second"])
    drop_ids = {
        name
        for v in line.get("variants", [])
        for name in v.get("override", {}).get("drop_action_ids", [])
    }

    def near(anchor: Any) -> bool:
        if isinstance(anchor, dict) and anchor.get("heard") == sid:
            return True
        if anchor == "start":
            return sec <= 0.4
        t = _anchor_second(line, fact, anchor)
        return t is not None and abs(t - sec) <= 0.55

    face_idx = [i for i, c in enumerate(line["face"]) if near(c["at"])]
    eye_idx = [i for i, c in enumerate(line["eyes"]) if near(c["at"])]
    act_idx = [
        i
        for i, a in enumerate(line["actions"])
        if not a.get("state") and a.get("id") not in drop_ids and near(a.get("lands_on", a.get("from")))
    ]
    return face_idx, eye_idx, act_idx


def _apply_missed_sigh(scene: dict, facts: dict, catalogue: dict, rng: random.Random) -> dict:
    cands = _missed_sigh_candidates(scene, facts, catalogue)
    if not cands:
        raise ValueError("missed_sigh is not applicable to this scene")
    best_prio = min(c[0] for c in cands)
    pool = [c for c in cands if c[0] == best_prio]
    _, line, sound = rng.choice(pool)
    node = line["node"]
    fact = next(l for l in facts["lines"] if l["node"] == node)
    speaker = line["speaker"]
    face_idx, eye_idx, act_idx = _removable_near_cues(line, fact, sound)
    has_near = bool(face_idx or eye_idx or act_idx)
    can_grin = _face_visible(scene, speaker) and sound["kind"] not in ("laugh", "chuckle")

    # Decide between inserting an absurdly mismatched grin on the sound vs deleting cues near it.
    use_grin = can_grin and (not has_near or rng.choice([True, False]))
    if use_grin:
        cue: dict[str, Any] = {
            "who": speaker,
            "at": {"heard": sound["id"]},
            "feel": {"grin": 0.9},
            "nuance": "Broad grin right on the sound.",
        }
        if _is_player(scene, speaker):
            cue["optional"] = True
        line["face"].append(cue)
        summary = f"On {node}, inserted mismatched grin 0.9 for {speaker} on heard {sound['kind']} {sound['id']} ({sound['second']} s)."
        tokens = _dedupe_tokens(
            [
                "grin",
                "0.9",
                *EMOTION_SYNONYMS["grin"],
                sound["kind"],
                sound["id"],
                f"{sound['second']:.1f}",
                *SOUND_SYNONYMS.get(sound["kind"], ["sound"]),
                speaker,
                "mismatch",
            ]
        )
    elif has_near:
        for i in reversed(face_idx):
            line["face"].pop(i)
        for i in reversed(eye_idx):
            line["eyes"].pop(i)
        for i in reversed(act_idx):
            line["actions"].pop(i)
        removed = len(face_idx) + len(eye_idx) + len(act_idx)
        summary = f"On {node}, deleted {removed} cue(s) reacting near heard {sound['kind']} {sound['id']} ({sound['second']} s)."
        tokens = _dedupe_tokens(
            [
                sound["kind"],
                sound["id"],
                f"{sound['second']:.1f}",
                *SOUND_SYNONYMS.get(sound["kind"], ["sound"]),
                "missed",
                "missing",
                "ignore",
                "ignored",
                "no reaction",
                "unreacted",
                speaker,
            ]
        )
    elif _face_visible(scene, speaker):
        # Fallback for laugh/chuckle when no cues exist near it: insert contradictory sad 0.9.
        cue = {
            "who": speaker,
            "at": {"heard": sound["id"]},
            "feel": {"sad": 0.9},
            "nuance": "Deep sadness right on the laugh.",
        }
        if _is_player(scene, speaker):
            cue["optional"] = True
        line["face"].append(cue)
        summary = f"On {node}, inserted mismatched sad 0.9 for {speaker} on heard {sound['kind']} {sound['id']} ({sound['second']} s)."
        tokens = _dedupe_tokens(
            [
                "sad",
                "0.9",
                *EMOTION_SYNONYMS["sad"],
                sound["kind"],
                sound["id"],
                f"{sound['second']:.1f}",
                *SOUND_SYNONYMS.get(sound["kind"], ["sound"]),
                speaker,
                "mismatch",
            ]
        )
    else:
        raise ValueError("missed_sigh is not applicable to this scene (no removable cues and hidden face)")

    return {
        "node": node,
        "kind": "missed_sigh",
        "summary": summary,
        "match_tokens": tokens,
    }


# --- Strategy 5: wrong_timing ---


def _timing_shift_candidates(scene: dict, facts: dict) -> list[tuple[dict, str, int, int]]:
    """Finds word-anchored face or non-state gesture cues that can be shifted far (>=3 words) away."""
    out: list[tuple[dict, str, int, int]] = []
    known = {l["node"]: l for l in facts["lines"]}
    for line in scene["lines"]:
        if line["voice_kind"] != "spoken":
            continue
        usable = _usable_words(line, known[line["node"]])
        if len(usable) < 4:
            continue
        for idx, cue in enumerate(line["face"]):
            if isinstance(cue["at"], int):
                far_words = [w for w in usable if abs(w - cue["at"]) >= 3]
                if far_words:
                    out.append((line, "face", idx, far_words[-1] if cue["at"] < usable[len(usable) // 2] else far_words[0]))
        for idx, act in enumerate(line["actions"]):
            if isinstance(act.get("lands_on"), int) and not act.get("state"):
                far_words = [w for w in usable if abs(w - act["lands_on"]) >= 3 and known[line["node"]]["words"][w][1] >= 0.35]
                if far_words:
                    target_w = far_words[-1] if act["lands_on"] < usable[len(usable) // 2] else far_words[0]
                    out.append((line, "action", idx, target_w))
    return out


def _simultaneous_candidates(scene: dict, facts: dict, catalogue: dict) -> list[tuple[dict, str, str, int]]:
    if scene["meta"]["staging_mode"] in ORIGINAL_BODIES:
        return []
    moves = _moves_by_name(scene, catalogue)
    if "nods" not in moves:
        return []
    nods_fits = set(moves["nods"]["fits"])
    known = {l["node"]: l for l in facts["lines"]}
    out: list[tuple[dict, str, str, int]] = []
    for line in scene["lines"]:
        if line["voice_kind"] != "spoken":
            continue
        speaker = line["speaker"]
        if scene["cast"].get(speaker, {}).get("body_type") not in nods_fits:
            continue
        listeners = [w for w in scene["cast"] if w != speaker and scene["cast"][w]["body_type"] in nods_fits]
        if not listeners:
            continue
        words = known[line["node"]].get("words", [])
        usable = [w for w in _usable_words(line, known[line["node"]]) if words[w][1] >= 0.25]
        if not usable:
            continue
        word = next((w for w in line.get("stress", []) if w in usable), usable[len(usable) // 2])
        out.append((line, speaker, listeners[0], word))
    return out


def _apply_wrong_timing(scene: dict, facts: dict, catalogue: dict, rng: random.Random) -> dict:
    shifts = _timing_shift_candidates(scene, facts)
    simuls = _simultaneous_candidates(scene, facts, catalogue)
    if not shifts and not simuls:
        raise ValueError("wrong_timing is not applicable to this scene")

    modes = []
    if shifts:
        modes.append("shift")
    if simuls:
        modes.append("simultaneous")
    mode = rng.choice(modes)

    if mode == "simultaneous":
        line, speaker, listener, word = rng.choice(simuls)
        node = line["node"]
        for idx, who in enumerate((speaker, listener), start=1):
            act: dict[str, Any] = {
                "id": f"planted_simul_{idx}",
                "who": who,
                "move": "nods",
                "lands_on": word,
                "size": 0.4,
                "why": "Reacts immediately on the same word.",
            }
            if _is_player(scene, who):
                act["optional"] = True
            line["actions"].append(act)
        summary = f"On {node}, placed simultaneous nods for {speaker} and {listener} on word {word}."
        tokens = _dedupe_tokens(
            [
                "same word",
                f"word {word}",
                "simultaneous",
                "same time",
                "timing",
                "reaction",
                "moment",
                "nods",
                "nod",
                speaker,
                listener,
            ]
        )
        return {
            "node": node,
            "kind": "wrong_timing",
            "summary": summary,
            "match_tokens": tokens,
        }

    # mode == "shift"
    line, cue_type, idx, new_word = rng.choice(shifts)
    node = line["node"]
    if cue_type == "face":
        cue = line["face"][idx]
        old_word = cue["at"]
        cue["at"] = new_word
        who = cue["who"]
        detail = ", ".join(cue["feel"].keys()) or "calm"
        summary = f"On {node}, shifted {who}'s face cue ({detail}) from word {old_word} to word {new_word}."
        extra = list(cue["feel"].keys()) + ["face", who]
    else:
        act = line["actions"][idx]
        old_word = act["lands_on"]
        act["lands_on"] = new_word
        who = act["who"]
        detail = act["move"]
        summary = f"On {node}, shifted {who}'s action {detail} from word {old_word} to word {new_word}."
        extra = [detail, detail.replace("_", " "), who]

    tokens = _dedupe_tokens(
        [
            "timing",
            "late",
            "early",
            "shifted",
            "wrong word",
            f"word {new_word}",
            f"word {old_word}",
            *extra,
        ]
    )
    return {
        "node": node,
        "kind": "wrong_timing",
        "summary": summary,
        "match_tokens": tokens,
    }


STRATEGIES = {
    "wrong_emotion": (_wrong_emotion_candidates, _apply_wrong_emotion),
    "hide_note_face": (_hide_note_face_candidates, _apply_hide_note_face),
    "overacted_still": (_overacted_still_candidates, _apply_overacted_still),
    "missed_sigh": (_missed_sigh_candidates, _apply_missed_sigh),
    "wrong_timing": (lambda s, f, c: _timing_shift_candidates(s, f) or _simultaneous_candidates(s, f, c), _apply_wrong_timing),
}


def applicable_kinds(scene: dict, facts: dict, catalogue: dict) -> list[str]:
    """Returns the planting strategies that fit this scene."""
    return [kind for kind in KINDS if STRATEGIES[kind][0](scene, facts, catalogue)]


def plant_mistake(
    scene: dict,
    facts: dict,
    catalogue: dict,
    seed: int | None = None,
    kind: str | None = None,
) -> tuple[dict, str, dict]:
    """Returns (critic_scene, critic_printed_txt, planted_metadata) without mutating scene."""
    rng = random.Random(seed)
    avail = applicable_kinds(scene, facts, catalogue)
    if kind is not None:
        if kind not in STRATEGIES:
            raise ValueError(f"unknown kind {kind!r}; choose from {', '.join(KINDS)}")
        if kind not in avail:
            raise ValueError(f"kind {kind!r} does not apply to this scene (applicable: {', '.join(avail) or 'none'})")
        chosen_kind = kind
    else:
        if not avail:
            raise ValueError("no planting strategy applies to this scene")
        chosen_kind = rng.choice(avail)

    critic_scene = copy.deepcopy(scene)
    meta = STRATEGIES[chosen_kind][1](critic_scene, facts, catalogue, rng)
    node = meta["node"]
    meta["before_snippet"] = _line_snippet(scene, facts, catalogue, node)
    meta["after_snippet"] = _line_snippet(critic_scene, facts, catalogue, node)
    printed = Script(critic_scene, facts, catalogue, silent=False).whole()
    return critic_scene, printed, meta


# --- Fault parsing and stripping ---

NODE_START_RE = re.compile(r"^\s*(?:[-*•]\s+|\d+[.)]\s+)?(?:[*_`\[\(]*)(E\d+)\b", re.IGNORECASE)
ENTRY_START_RE = re.compile(
    r"^\s*(?:[-*•]\s+|\d+[.)]\s+|[*_`\[\(]*E\d+\b(?:\s*[,.:;\-—\])])|#{1,6}\s+)",
    re.IGNORECASE,
)
BEST_MOMENT_RE = re.compile(r"^\s*(?:[-*•]\s+|\d+[.)]\s+|#{1,6}\s+|[*_`]*)*best\s+moment\b", re.IGNORECASE)
HEADING_RE = re.compile(r"^\s*#{1,6}\s+")


def parse_fault_entries(text: str) -> list[dict]:
    """Parses critic fault markdown into structured blocks preserving original text.

    Supports BRIEFS.md lines (`E12, word 4. ...`), bullet lists, numbered lists,
    and paragraph-separated entries.
    """
    stripped = text.strip()
    if not stripped or re.fullmatch(r"[*_`]*none[*_`]*\.?", stripped, re.IGNORECASE):
        return []

    entries: list[dict] = []
    buf: list[str] = []

    def flush() -> None:
        if not buf:
            return
        raw = "\n".join(buf).strip()
        buf.clear()
        if not raw:
            return
        is_heading = bool(HEADING_RE.match(raw)) and "\n" not in raw
        is_best = bool(BEST_MOMENT_RE.match(raw))
        m = NODE_START_RE.match(raw)
        primary_node = m.group(1).upper() if m else None
        entries.append(
            {
                "text": raw,
                "primary_node": primary_node,
                "is_heading": is_heading,
                "is_best_moment": is_best,
            }
        )

    for line in text.splitlines():
        if not line.strip():
            flush()
            continue
        if buf and ENTRY_START_RE.match(line):
            flush()
        buf.append(line)
    flush()
    return entries


def _norm(text: str) -> str:
    return re.sub(r"[_\-/]+", " ", text.lower())


def _has_phrase(norm_text: str, phrase: str) -> bool:
    p = _norm(phrase).strip()
    if not p:
        return False
    return bool(re.search(rf"(?<!\w){re.escape(p)}(?!\w)", norm_text))


def _has_any(norm_text: str, phrases: list[str] | tuple[str, ...]) -> bool:
    return any(_has_phrase(norm_text, p) for p in phrases)


def _entry_matches_planted(entry: dict, planted: dict) -> bool:
    if entry["is_heading"] or entry["is_best_moment"]:
        return False

    node = planted["node"].upper()
    raw = entry["text"]
    primary = entry["primary_node"]
    # If the fault clearly belongs to a different node (e.g. "E3, word 2. Unlike E2..."), do not strip it.
    if primary is not None and primary != node:
        return False
    if primary is None and not re.search(rf"\b{re.escape(node)}\b", raw, re.IGNORECASE):
        return False

    norm_text = _norm(raw)
    kind = planted.get("kind", "")
    tokens = planted.get("match_tokens", [])
    summary_norm = _norm(planted.get("summary", ""))

    if kind == "wrong_emotion":
        # Specific planted emotion (first token or any emotion in summary) + emotion/contradiction cues.
        planted_emotions = [t for t in tokens if t.lower() in EMOTION_SYNONYMS]
        specific_words: list[str] = []
        for emo in planted_emotions:
            specific_words.extend(EMOTION_SYNONYMS[emo.lower()])
        for tok in tokens:
            if re.fullmatch(r"0\.\d+|1\.0", tok):
                specific_words.append(tok)
        if specific_words and _has_any(norm_text, specific_words):
            return True
        if _has_any(norm_text, ["contradict", "opposite", "absurd", "wrong emotion", "wrong feeling", "mismatched feeling", "mismatched emotion"]):
            if _has_any(norm_text, ["face", "feel", "feeling", "emotion", "expression", "mood"]):
                return True
        return False

    if kind == "hide_note_face":
        cam_terms = ["camera", "shot", "cut", "framing", "frame", "angle", "over shoulder", "detail", "close"]
        hide_terms = [
            "hide",
            "hides",
            "hidden",
            "never shows",
            "doesn't show",
            "does not show",
            "not shown",
            "cannot see",
            "can't see",
            "off screen",
            "offscreen",
            "off camera",
            "away from",
            "back of",
            "feet",
            "listener",
            "face",
        ]
        # Must mention camera/shot AND hiding/visibility/feet/listener (not just a random camera pacing comment).
        if _has_any(norm_text, cam_terms):
            strong_hide = [
                "hide",
                "hides",
                "hidden",
                "never shows",
                "doesn't show",
                "does not show",
                "not shown",
                "cannot see",
                "can't see",
                "off screen",
                "offscreen",
                "off camera",
                "away from",
                "back of",
                "feet",
                "over shoulder",
                "listener",
            ]
            if _has_any(norm_text, strong_hide):
                return True
            if _has_any(norm_text, ["face"]) and _has_any(norm_text, ["note", "acting", "voice", "miss", "missing", "instead"]):
                return True
        return False

    if kind == "overacted_still":
        move_tokens = [
            t
            for t in tokens
            if t.lower()
            not in {"still", "overacted", "overact", "too many", "too much", "unnecessary", "gesture", "gestures", "busy"}
            and ("_" in t or t.lower() in {"shrugs", "points", "nods", "lifts chin", "shakes head", "opens palm"})
        ]
        # Matching any injected gesture name (or stem like shrug/point) is a strong hit.
        move_stems = []
        for m in move_tokens:
            m_norm = _norm(m)
            move_stems.append(m_norm)
            if m_norm.endswith("s") and len(m_norm) > 3:
                move_stems.append(m_norm[:-1])
        if move_stems and _has_any(norm_text, move_stems):
            return True
        if _has_any(norm_text, ["still"]) and _has_any(
            norm_text,
            ["too many", "too much", "busy", "overact", "overacted", "unnecessary", "gesture", "gestures", "three", "3", "restless", "generic", "lively", "energy"],
        ):
            return True
        if _has_any(norm_text, ["overact", "overacted", "too many gestures", "unnecessary gestures"]):
            return True
        return False

    if kind == "missed_sigh":
        sound_words = ["sigh", "exhale", "inhale", "gasp", "sob", "laugh", "chuckle", "groan", "breath", "sound", "heard"]
        if "grin" in summary_norm:
            if _has_any(norm_text, EMOTION_SYNONYMS["grin"] + ["0.9"]):
                return True
        if "sad 0.9" in summary_norm:
            if _has_any(norm_text, EMOTION_SYNONYMS["sad"] + ["0.9"]) and _has_any(norm_text, sound_words + ["mismatch", "contradict"]):
                return True
        if _has_any(norm_text, sound_words) and _has_any(
            norm_text,
            ["miss", "missed", "missing", "ignore", "ignored", "ignores", "no reaction", "unreacted", "nobody plays", "not played", "nothing", "deleted", "grin", "mismatch", "contradict", "0.9", "no cue"],
        ):
            return True
        return False

    if kind == "wrong_timing":
        simul_terms = ["same word", "simultaneous", "simultaneously", "at the same time", "same moment", "reaction needs a moment", "instant", "no beat"]
        if "simultaneous" in summary_norm:
            if _has_any(norm_text, simul_terms):
                return True
            word_toks = [t for t in tokens if t.lower().startswith("word ")]
            if word_toks and _has_any(norm_text, word_toks) and _has_any(norm_text, ["nod", "nods", "both", "together", "timing"]):
                return True
            return False
        # Shifted cue mode
        timing_terms = ["timing", "too late", "too early", "late", "early", "shifted", "wrong word", "delay", "delayed", "premature", "far from", "after", "before"]
        word_toks = [t for t in tokens if t.lower().startswith("word ")]
        # Exclude generic timing tokens and bare actor names when checking subject specificity
        actor_match = re.search(r"shifted\s+([a-z0-9_]+)'s", summary_norm)
        actor_slug = actor_match.group(1) if actor_match else ""
        generic = {"timing", "late", "early", "shifted", "wrong word", actor_slug, *word_toks}
        subject_toks = [t for t in tokens if t.lower() not in {g.lower() for g in generic}]
        if _has_any(norm_text, timing_terms) and (_has_any(norm_text, word_toks) or _has_any(norm_text, subject_toks)):
            return True
        return False

    # Generic fallback for any custom planted.json
    hits = sum(1 for tok in tokens if _has_phrase(norm_text, tok))
    threshold = 1 if len(tokens) == 1 else 2
    return hits >= threshold


def strip_faults(planted: dict, faults_text: str) -> tuple[str, dict]:
    """Strips fault entries matching the planted mistake from critic markdown.

    Returns (cleaned_markdown, result_dict).
    """
    entries = parse_fault_entries(faults_text)
    stripped: list[str] = []
    kept: list[dict] = []

    for entry in entries:
        if _entry_matches_planted(entry, planted):
            stripped.append(entry["text"])
        else:
            kept.append(entry)

    # Drop any markdown heading that has no remaining non-heading entry after it.
    cleaned_kept: list[dict] = []
    for idx, entry in enumerate(kept):
        if entry["is_heading"]:
            has_body = any(not later["is_heading"] for later in kept[idx + 1 :])
            if not has_body:
                continue
        cleaned_kept.append(entry)

    remaining_faults = [e for e in cleaned_kept if not e["is_heading"] and not e["is_best_moment"]]
    if not cleaned_kept:
        cleaned_text = "none\n"
    else:
        cleaned_text = "\n\n".join(e["text"] for e in cleaned_kept) + "\n"

    result = {
        "caught": bool(stripped),
        "node": planted["node"],
        "kind": planted["kind"],
        "stripped_entries": stripped,
        "remaining_count": len(remaining_faults),
    }
    return cleaned_text, result


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Plant one known mistake for critics and strip it afterwards.")
    sub = parser.add_subparsers(dest="command", required=True)

    p_plant = sub.add_parser("plant", help="Create a critic copy with one known mistake.")
    p_plant.add_argument("scene_json", type=Path)
    p_plant.add_argument("facts_json", type=Path)
    p_plant.add_argument("catalogue_json", type=Path)
    p_plant.add_argument("out_dir", type=Path)
    p_plant.add_argument("--seed", type=int, default=None, help="Random seed for reproducible planting.")
    p_plant.add_argument("--kind", choices=KINDS, default=None, help="Specific mistake strategy to apply.")

    p_strip = sub.add_parser("strip", help="Check whether critics caught the planted mistake and strip it.")
    p_strip.add_argument("planted_json", type=Path)
    p_strip.add_argument("faults_in", type=Path)
    p_strip.add_argument("faults_out", type=Path)
    p_strip.add_argument("result_json", type=Path)

    args = parser.parse_args(argv)

    if args.command == "plant":
        scene = json.loads(args.scene_json.read_text("utf8"))
        facts = json.loads(args.facts_json.read_text("utf8"))
        catalogue = json.loads(args.catalogue_json.read_text("utf8"))
        critic_scene, critic_printed, planted = plant_mistake(scene, facts, catalogue, seed=args.seed, kind=args.kind)

        args.out_dir.mkdir(parents=True, exist_ok=True)
        (args.out_dir / "critic_scene.json").write_text(json.dumps(critic_scene, indent=1) + "\n", "utf8")
        (args.out_dir / "critic_printed.txt").write_text(critic_printed + "\n", "utf8")
        (args.out_dir / "planted.json").write_text(json.dumps(planted, indent=2) + "\n", "utf8")
        print(planted["summary"])
        return 0

    if args.command == "strip":
        planted = json.loads(args.planted_json.read_text("utf8"))
        faults_text = args.faults_in.read_text("utf8")
        cleaned, result = strip_faults(planted, faults_text)

        args.faults_out.parent.mkdir(parents=True, exist_ok=True)
        args.result_json.parent.mkdir(parents=True, exist_ok=True)
        args.faults_out.write_text(cleaned, "utf8")
        args.result_json.write_text(json.dumps(result, indent=2) + "\n", "utf8")
        status = "CAUGHT" if result["caught"] else "MISSED"
        print(f"{status} {result['kind']} on {result['node']} (stripped {len(result['stripped_entries'])}, remaining {result['remaining_count']})")
        return 0

    return 1


if __name__ == "__main__":
    sys.exit(main())
