"""Extracts all writer notes per character from KOTOR II (and optionally KOTOR comments).

    python notes.py [--game tsl|k1|both] [--module M] [--dlg D] [--out DIR]

Uses the exact VFS, DLG, and note classification logic from `facts.py`.
Writes `<out>/notes/<character_slug>.jsonl` and `<out>/notes/index.json`.
Never writes game text or notes into the repository.
"""
from __future__ import annotations

import argparse
import collections
import json
import re
import sys
from pathlib import Path
from typing import Any

from facts import (
    DEFAULT_K1_BASE,
    DEFAULT_K1_OVERLAY,
    DEFAULT_OUT_DIR,
    DEFAULT_TSL_BASE,
    DEFAULT_TSL_OVERLAY,
    GameVfs,
    RES_GIT,
    RES_UTC,
    RES_UTP,
    canonical_character,
    clean_spoken_text,
    extract_notes,
    make_slug,
    parse_gff,
    resolve_locstring,
)

# ---------------------------------------------------------------------------
# Note flags (CRAFT.md chapter 1: "Notes that do not show the normal character")
# ---------------------------------------------------------------------------

VALID_FLAGS = (
    "copy",
    "combat_shout",
    "vision",
    "disguise",
    "mind_control",
    "overheard",
    "fourth_wall",
)

_COMBAT_SHOUT_RE = re.compile(
    r"\b(?:combat\s+(?:shout|bark|taunt|line)|battle\s+(?:cry|shout|taunt)|"
    r"in\s+(?:combat|battle)|during\s+(?:combat|battle)|"
    r"order\s+response|party\s+select|when\s+(?:attacked|hit|injured|wounded|dying|killed|selected|ordered)|"
    r"shouting\s+in\s+(?:combat|battle)|attack\s+(?:bark|shout|cry)|war\s+cry)\b",
    re.IGNORECASE,
)

_VISION_RE = re.compile(
    r"\b(?:vision|illusion|hallucinat(?:ion|ing)|dream(?:ing)?|flashback|"
    r"phantom|apparition|force\s+vision|echo\s+of\s+|not\s+really\s+there|"
    r"memory\s+of\s+|in\s+the\s+tomb)\b",
    re.IGNORECASE,
)

_DISGUISE_RE = re.compile(
    r"\b(?:disguis(?:e|ed|ing)|impersonat(?:e|ed|ing)|pretend(?:s|ed|ing)?\s+to\s+be|"
    r"posing\s+as|playing\s+(?:a\s+role|the\s+part|dumb|along)|"
    r"undercover|masquerad(?:e|ing)|feigning|faking\s+(?:it|a|an|being)|"
    r"cover\s+identity|acting\s+as\s+if\s+he\s+is|acting\s+as\s+if\s+she\s+is)\b",
    re.IGNORECASE,
)

_MIND_CONTROL_RE = re.compile(
    r"\b(?:mind\s+control(?:led)?|possess(?:ed|ion)|brainwash(?:ed)?|"
    r"dominated\s+mind|under\s+(?:his|her|their|the|sith|dark)\s+control|"
    r"in\s+a\s+trance|hypnotiz(?:ed|ing)|force\s+persuad(?:ed|ing)|"
    r"mind\s+trick(?:ed)?|enslaved\s+mind|puppet)\b",
    re.IGNORECASE,
)

_OVERHEARD_RE = re.compile(
    r"\b(?:overheard|inner\s+thought|internal\s+(?:monologue|thought)|"
    r"thinking\s+to\s+(?:herself|himself|themselves|self)|"
    r"thought(?:s)?\s+(?:that|being|heard|read)|"
    r"mind\s+read(?:ing)?|reading\s+(?:her|his|their)\s+mind|"
    r"telepath(?:y|ic|ically)|in\s+(?:the\s+)?player'?s\s+(?:head|mind)|"
    r"under\s+(?:her|his|their)\s+breath|to\s+(?:herself|himself|themselves)|"
    r"not\s+meant\s+to\s+be\s+heard|eavesdrop)\b",
    re.IGNORECASE,
)

_FOURTH_WALL_RE = re.compile(
    r"\b(?:fourth\s+wall|4th\s+wall|easter\s+egg|out\s+of\s+character|\booc\b|"
    r"breaking\s+character|meta\s+joke|joke\s+for\s+(?:the\s+)?player|"
    r"parody|spoof|blooper|gag\s+line|just\s+for\s+laughs|"
    r"to\s+the\s+audience|at\s+the\s+camera)\b",
    re.IGNORECASE,
)

_VISION_MODULES = {"711kor"}
_COMBAT_DLG_HINTS = ("_bat", "combat", "shout", "bark", "ssf_")


def detect_note_flags(
    note_text: str,
    *,
    module: str = "",
    dlg: str = "",
    voice: str | None = None,
    is_copy: bool = False,
) -> list[str]:
    """Classify CRAFT.md chapter 1 exception flags for a writer note."""
    flags: list[str] = []
    if is_copy:
        flags.append("copy")
    low_dlg = dlg.lower()
    low_voice = (voice or "").lower()
    if _COMBAT_SHOUT_RE.search(note_text) or any(h in low_dlg for h in _COMBAT_DLG_HINTS) or "_bat" in low_voice:
        flags.append("combat_shout")
    if module.lower() in _VISION_MODULES or _VISION_RE.search(note_text) or "vision" in low_dlg or "tomb" in low_dlg:
        flags.append("vision")
    if _DISGUISE_RE.search(note_text):
        flags.append("disguise")
    if _MIND_CONTROL_RE.search(note_text):
        flags.append("mind_control")
    if _OVERHEARD_RE.search(note_text):
        flags.append("overheard")
    if _FOURTH_WALL_RE.search(note_text):
        flags.append("fourth_wall")
    return flags


# ---------------------------------------------------------------------------
# Lightweight per-module owner & speaker lookup
# ---------------------------------------------------------------------------


def _build_module_speaker_maps(
    vfs: GameVfs,
    module: str,
) -> tuple[dict[str, tuple[str, str, str]], dict[str, tuple[str, str, str]]]:
    """Return (dlg_to_owner, tag_to_info) where info is (tag, display_name, template)."""
    dlg_to_owner: dict[str, tuple[str, str, str]] = {}
    tag_to_info: dict[str, tuple[str, str, str]] = {}
    if module == "global" or module not in vfs.modules:
        return dlg_to_owner, tag_to_info
    mod_res = vfs.module_resources(module)
    git_raw = next((raw for (_, kind), raw in mod_res.items() if kind == RES_GIT), None)
    if not git_raw:
        return dlg_to_owner, tag_to_info
    try:
        git = parse_gff(git_raw)
    except Exception:
        return dlg_to_owner, tag_to_info

    for c in git.get("Creature List") or []:
        tmpl = str(c.get("TemplateResRef") or "").lower()
        if not tmpl:
            continue
        utc_raw = vfs.get_resource(tmpl, RES_UTC, module)
        if not utc_raw:
            continue
        try:
            utc = parse_gff(utc_raw)
            tag = str(utc.get("Tag") or tmpl)
            fn, _ = resolve_locstring(utc.get("FirstName"), vfs.tlk)
            ln, _ = resolve_locstring(utc.get("LastName"), vfs.tlk)
            name = " ".join(p for p in (fn.strip(), ln.strip()) if p).strip()
            conv = str(utc.get("Conversation") or "").lower()
            info = (tag, name, tmpl)
            if tag:
                tag_to_info.setdefault(tag.lower(), info)
            if conv:
                dlg_to_owner.setdefault(conv, info)
        except Exception:
            continue

    for p in git.get("Placeable List") or []:
        tmpl = str(p.get("TemplateResRef") or "").lower()
        if not tmpl:
            continue
        utp_raw = vfs.get_resource(tmpl, RES_UTP, module)
        if not utp_raw:
            continue
        try:
            utp = parse_gff(utp_raw)
            tag = str(utp.get("Tag") or tmpl)
            name, _ = resolve_locstring(utp.get("LocName"), vfs.tlk)
            conv = str(utp.get("Conversation") or "").lower()
            info = (tag, name.strip(), tmpl)
            if tag:
                tag_to_info.setdefault(tag.lower(), info)
            if conv:
                dlg_to_owner.setdefault(conv, info)
        except Exception:
            continue

    return dlg_to_owner, tag_to_info


def _resolve_character_for_entry(
    vfs: GameVfs,
    module: str,
    dlg_name: str,
    raw_speaker: str,
    dlg_to_owner: dict[str, tuple[str, str, str]],
    tag_to_info: dict[str, tuple[str, str, str]],
    utc_cache: dict[str, tuple[str, str, str]],
) -> tuple[str, str]:
    """Return (raw_speaker_label, canonical_character_slug)."""
    spk = raw_speaker.strip()
    if spk:
        low = spk.lower()
        info = tag_to_info.get(low)
        if info is None and low not in utc_cache:
            found = ("", "", "")
            for cand in (low, f"p_{low}", f"n_{low}"):
                utc_raw = vfs.get_resource(cand, RES_UTC, module)
                if utc_raw:
                    try:
                        utc = parse_gff(utc_raw)
                        fn, _ = resolve_locstring(utc.get("FirstName"), vfs.tlk)
                        ln, _ = resolve_locstring(utc.get("LastName"), vfs.tlk)
                        nm = " ".join(p for p in (fn.strip(), ln.strip()) if p).strip()
                        found = (str(utc.get("Tag") or spk), nm, cand)
                        break
                    except Exception:
                        pass
            utc_cache[low] = found
            info = found
        elif info is None:
            info = utc_cache[low]
        tag, dname, tmpl = info
        char = canonical_character(
            tag=tag or spk,
            display_name=dname,
            template=tmpl,
            game=vfs.game,
        )
        return spk, char

    # Empty Speaker -> owner of the DLG
    owner = dlg_to_owner.get(dlg_name.lower())
    if owner is None:
        key = f"owner:{dlg_name.lower()}"
        if key not in utc_cache:
            found = ("", "", "")
            utc_raw = vfs.get_resource(dlg_name.lower(), RES_UTC, module)
            if utc_raw:
                try:
                    utc = parse_gff(utc_raw)
                    fn, _ = resolve_locstring(utc.get("FirstName"), vfs.tlk)
                    ln, _ = resolve_locstring(utc.get("LastName"), vfs.tlk)
                    nm = " ".join(p for p in (fn.strip(), ln.strip()) if p).strip()
                    found = (str(utc.get("Tag") or dlg_name), nm, dlg_name.lower())
                except Exception:
                    pass
            utc_cache[key] = found
        owner = utc_cache[key]
    tag, dname, tmpl = owner
    char = canonical_character(
        tag=tag,
        display_name=dname,
        dlg_name=dlg_name,
        template=tmpl,
        game=vfs.game,
    )
    return tag or f"owner:{dlg_name}", char


def _compute_before_text(dlg: dict[str, Any], vfs: GameVfs) -> dict[int, str]:
    """For each EntryList index, compute the clean preceding line text (reply or prior entry)."""
    entries = dlg.get("EntryList") or []
    replies = dlg.get("ReplyList") or []
    entry_clean: dict[int, str] = {}
    for ei, e in enumerate(entries):
        raw, _ = resolve_locstring(e.get("Text"), vfs.tlk, allow_inline=True)
        entry_clean[ei] = clean_spoken_text(raw)

    reply_clean: dict[int, str] = {}
    for ri, r in enumerate(replies):
        raw, _ = resolve_locstring(r.get("Text"), vfs.tlk, allow_inline=True)
        reply_clean[ri] = clean_spoken_text(raw)

    # Map reply -> first entry leading to it (fallback when reply is silent/empty)
    reply_parent_text: dict[int, str] = {}
    for ei, e in enumerate(entries):
        for rlink in e.get("RepliesList") or []:
            ri = rlink.get("Index")
            if isinstance(ri, int) and ri not in reply_parent_text and entry_clean.get(ei):
                reply_parent_text[ri] = entry_clean[ei]

    before: dict[int, str] = {}
    for ri, r in enumerate(replies):
        txt = reply_clean.get(ri) or reply_parent_text.get(ri, "")
        for elink in r.get("EntriesList") or []:
            tei = elink.get("Index")
            if isinstance(tei, int) and tei not in before and txt:
                before[tei] = txt[:300]
    return before


# ---------------------------------------------------------------------------
# Main extraction logic for notes.py
# ---------------------------------------------------------------------------


def extract_notes_for_game(
    vfs: GameVfs,
    *,
    module_filter: str | None = None,
    dlg_filter: str | None = None,
    include_unvoiced: bool = True,
) -> tuple[dict[str, list[dict[str, Any]]], dict[str, dict[str, Any]]]:
    """Extract all writer notes grouped by character slug, plus per-character stats."""
    dlgs = vfs.load_all_dlgs(module_filter=module_filter, dlg_filter=dlg_filter)
    by_mod: dict[str, list[tuple[str, bytes, list[str]]]] = collections.defaultdict(list)
    for mod, dlg_name, raw, also_in in dlgs:
        by_mod[mod].append((dlg_name, raw, also_in))

    include_comment = vfs.game == "k1"
    rows_by_char: dict[str, list[dict[str, Any]]] = collections.defaultdict(list)
    char_stats: dict[str, dict[str, Any]] = collections.defaultdict(
        lambda: {
            "character": "",
            "notes_total": 0,
            "voiced_lines_with_note": 0,
            "unique_recordings_with_note": set(),
            "unique_recordings_all": set(),
            "unvoiced_lines_with_note": 0,
            "kinds": collections.Counter(),
            "flags": collections.Counter(),
        }
    )

    seen_voiced_notes: set[tuple[str, str]] = set()
    seen_dlg_names: set[str] = set()
    utc_cache: dict[str, tuple[str, str, str]] = {}

    for mod in sorted(by_mod):
        dlg_to_owner, tag_to_info = _build_module_speaker_maps(vfs, mod)
        for dlg_name, raw, _ in by_mod[mod]:
            is_later_dlg = dlg_name in seen_dlg_names
            seen_dlg_names.add(dlg_name)
            try:
                dlg = parse_gff(raw)
            except Exception:
                continue
            entries = dlg.get("EntryList") or []
            before_map = _compute_before_text(dlg, vfs)

            for ei, entry in enumerate(entries):
                raw_text, tlk_snd = resolve_locstring(entry.get("Text"), vfs.tlk, allow_inline=True)
                comment = (entry.get("Comment") or "").strip()
                raw_vo = (entry.get("VO_ResRef") or entry.get("Sound") or tlk_snd or "").lower()
                voice = raw_vo if (raw_vo and raw_vo in vfs.sounds_all) else None
                clean_text = clean_spoken_text(raw_text)

                speaker_label, char_slug = _resolve_character_for_entry(
                    vfs, mod, dlg_name, str(entry.get("Speaker") or ""), dlg_to_owner, tag_to_info, utc_cache
                )
                char_slug = make_slug(char_slug, "c")
                st = char_stats[char_slug]
                st["character"] = char_slug

                if voice and (clean_text.strip() or raw_text.strip() or comment):
                    st["unique_recordings_all"].add(voice)

                notes = extract_notes(raw_text, comment=comment, include_comment=include_comment)
                if not notes:
                    continue
                if not voice and not include_unvoiced:
                    continue

                if voice:
                    st["voiced_lines_with_note"] += 1
                    st["unique_recordings_with_note"].add(voice)
                else:
                    st["unvoiced_lines_with_note"] += 1

                for n in notes:
                    sig = (voice or "", n["text"].lower())
                    is_copy = bool(voice and sig in seen_voiced_notes) or is_later_dlg
                    if voice:
                        seen_voiced_notes.add(sig)
                    flags = detect_note_flags(
                        n["text"],
                        module=mod,
                        dlg=dlg_name,
                        voice=voice,
                        is_copy=is_copy,
                    )
                    row = {
                        "game": vfs.game,
                        "module": mod,
                        "dlg": dlg_name,
                        "node": f"E{ei}",
                        "voice": voice,
                        "speaker": speaker_label,
                        "character": char_slug,
                        "text": clean_text,
                        "before": before_map.get(ei, ""),
                        "note_id": n["id"],
                        "kind": n["kind"],
                        "note": n["text"],
                        "flags": flags,
                    }
                    rows_by_char[char_slug].append(row)
                    st["notes_total"] += 1
                    st["kinds"][n["kind"]] += 1
                    for fl in flags:
                        st["flags"][fl] += 1

        vfs.evict_module_cache(mod)

    # Finalize serializable index stats
    index_stats: dict[str, dict[str, Any]] = {}
    for slug, st in char_stats.items():
        if st["notes_total"] == 0:
            continue
        index_stats[slug] = {
            "character": slug,
            "notes_total": st["notes_total"],
            "voiced_lines_with_note": st["voiced_lines_with_note"],
            "unique_recordings_with_note": len(st["unique_recordings_with_note"]),
            "unique_recordings_all": len(st["unique_recordings_all"]),
            "unvoiced_lines_with_note": st["unvoiced_lines_with_note"],
            "kinds": dict(st["kinds"]),
            "flags": dict(st["flags"]),
        }
    return dict(rows_by_char), index_stats


def write_notes(
    out_dir: Path,
    rows_by_char: dict[str, list[dict[str, Any]]],
    index_stats: dict[str, dict[str, Any]],
    games: list[str],
) -> Path:
    """Write <out>/notes/<character_slug>.jsonl and <out>/notes/index.json."""
    notes_dir = out_dir / "notes"
    notes_dir.mkdir(parents=True, exist_ok=True)
    for char_slug, rows in sorted(rows_by_char.items()):
        p = notes_dir / f"{char_slug}.jsonl"
        with p.open("w", encoding="utf8") as f:
            for row in rows:
                f.write(json.dumps(row, ensure_ascii=False) + "\n")

    ranked = sorted(
        index_stats.values(),
        key=lambda x: (-x["unique_recordings_with_note"], -x["notes_total"], x["character"]),
    )
    index_doc = {
        "games": games,
        "total_characters": len(ranked),
        "total_notes": sum(x["notes_total"] for x in ranked),
        "total_unique_recordings_with_note": sum(x["unique_recordings_with_note"] for x in ranked),
        "characters": ranked,
    }
    index_path = notes_dir / "index.json"
    index_path.write_text(json.dumps(index_doc, ensure_ascii=False, indent=1) + "\n", "utf8")
    return index_path


# ---------------------------------------------------------------------------
# CLI
# ---------------------------------------------------------------------------


def build_arg_parser() -> argparse.ArgumentParser:
    p = argparse.ArgumentParser(
        description=__doc__,
        formatter_class=argparse.RawDescriptionHelpFormatter,
    )
    p.add_argument("--game", choices=("tsl", "k1", "both"), default="tsl")
    p.add_argument("--module", default=None)
    p.add_argument("--dlg", default=None)
    p.add_argument("--out", type=Path, default=DEFAULT_OUT_DIR)
    p.add_argument("--k1-base", type=Path, default=DEFAULT_K1_BASE)
    p.add_argument("--k1-overlay", type=Path, default=DEFAULT_K1_OVERLAY)
    p.add_argument("--tsl-base", type=Path, default=DEFAULT_TSL_BASE)
    p.add_argument("--tsl-overlay", type=Path, default=DEFAULT_TSL_OVERLAY)
    return p


def main(argv: list[str] | None = None) -> int:
    args = build_arg_parser().parse_args(argv)
    games = ["tsl", "k1"] if args.game == "both" else [args.game]

    merged_rows: dict[str, list[dict[str, Any]]] = collections.defaultdict(list)
    merged_stats: dict[str, dict[str, Any]] = {}

    for game in games:
        if game == "k1":
            vfs = GameVfs("k1", args.k1_base, args.k1_overlay if args.k1_overlay.exists() else None)
        else:
            vfs = GameVfs("tsl", args.tsl_base, args.tsl_overlay if args.tsl_overlay.exists() else None)
        rows_by_char, stats = extract_notes_for_game(
            vfs,
            module_filter=args.module,
            dlg_filter=args.dlg,
        )
        for char_slug, rows in rows_by_char.items():
            merged_rows[char_slug].extend(rows)
        for char_slug, st in stats.items():
            if char_slug not in merged_stats:
                merged_stats[char_slug] = dict(st)
                merged_stats[char_slug]["kinds"] = dict(st["kinds"])
                merged_stats[char_slug]["flags"] = dict(st["flags"])
            else:
                cur = merged_stats[char_slug]
                for k in ("notes_total", "voiced_lines_with_note", "unique_recordings_with_note", "unique_recordings_all", "unvoiced_lines_with_note"):
                    cur[k] += st[k]
                for k, v in st["kinds"].items():
                    cur["kinds"][k] = cur["kinds"].get(k, 0) + v
                for k, v in st["flags"].items():
                    cur["flags"][k] = cur["flags"].get(k, 0) + v

    index_path = write_notes(args.out, dict(merged_rows), merged_stats, games)
    idx = json.loads(index_path.read_text("utf8"))
    print(
        f"Wrote {idx['total_notes']} notes across {idx['total_characters']} characters "
        f"({idx['total_unique_recordings_with_note']} voiced recordings with notes) -> {index_path}"
    )
    for entry in idx["characters"][:15]:
        print(
            f"  {entry['character']:16s} rec_with_note={entry['unique_recordings_with_note']:4d} "
            f"all_rec={entry['unique_recordings_all']:4d} total_notes={entry['notes_total']:4d}"
        )
    return 0


if __name__ == "__main__":
    sys.exit(main())
