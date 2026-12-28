"""Generates agent brief files from BRIEFS.md with exact paths, task rotation, before.md, and silent-viewer keys.

    python brief.py job <job_id> --scenes-root DIR --tools-dir DIR --python BIN [--manifest PATH] [--state-db PATH] [--overused PATH] [--important] [--mode legacy|pass1]
    python brief.py qa <job_id> --target-tier 1|2|3 --scenes-root DIR --tools-dir DIR --python BIN [--manifest PATH] [--state-db PATH]
    python brief.py sheet --kind story|place|character|sheet_critic|pair --target ID --scenes-root DIR --tools-dir DIR --out PATH [--extra ...]
    python brief.py listening-leader --jobs J1,J2,... --name NAME --scenes-root DIR --tools-dir DIR --python BIN --out PATH [--state-db PATH]
    python brief.py librarian --proposals PATH --catalogue PATH --out PATH --tools-dir DIR [--patch-out PATH]
    python brief.py audience --pairs PATH --out PATH --tools-dir DIR [--report-out PATH]

All role prose is parsed directly from BRIEFS.md so briefs never drift from the master specification.
"""

from __future__ import annotations

import argparse
import itertools
import json
import random
import re
import sys
import zlib
from collections import Counter
from pathlib import Path

import state as state_mod

ALL_TASKS = ("A", "B", "C", "D", "E")

WORK_RE = re.compile(
    r"\b(work(?:s|ing|bench)?|repair(?:s|ing)?|fix(?:es|ing)?|weld(?:s|ing)?|winch|wrench|spanner|tinker(?:s|ing)?|maintenance|busy with)\b",
    re.IGNORECASE,
)
FIGHT_RE = re.compile(
    r"\b(fight(?:s|ing)?|combat|attack(?:s|ing)?|battle|duel(?:s|ing)?|brawl|ambush|draws?\s+(?:a\s+)?(?:weapon|blaster|blade|lightsaber)|shoots?|strikes?)\b",
    re.IGNORECASE,
)
COMEDY_RE = re.compile(
    r"\b(comedy|comic|joke(?:s|ing)?|joking|funny|humorous|banter|prank|ridiculous|absurd|farce|slapstick)\b",
    re.IGNORECASE,
)

# Two-sentence nameless physical/behavioral descriptions used only when character sheets are absent or fewer than 3 distractors exist.
FALLBACK_DESCRIPTIONS = (
    "This person moves with measured economy and keeps their hands still unless they are making a deliberate point. They treat conversation as a test, waiting a beat longer than expected before answering.",
    "This person leans into the space of others with restless energy and uses quick, sharp gestures to deflect attention. They laugh or shrug too early whenever a subject gets close to the bone.",
    "This person stays rooted to one spot with squared shoulders and faces others straight on as if holding a line. They waste no motion and answer pressure by growing quieter and more rigid.",
    "This person angles their body slightly away, keeping one eye on exits and nearby hands rather than the speaker's face. They speak in short, guarded bursts and pull back the instant someone steps closer.",
    "This person keeps their posture loose and informal, shifting weight often and fiddling with nearby objects while talking. They try to put others at ease with small nods, but their gaze darts away under scrutiny.",
    "This person carries themselves with formal stillness, chin level and elbows close, letting silence do the work of persuasion. They turn only their eyes before their head, making others step into their space.",
    "This person works with practical focus, letting their hands stay occupied so they do not have to hold eye contact. They look up only when a remark forces a decision, then return straight to what is in front of them.",
    "This person crowds close when pressing an argument and backs away dramatically when feigning innocence. Their chin and eyebrows do half the talking before a word leaves their mouth.",
    "This person keeps their head slightly bowed and movements soft, yielding space without ever fully retreating. When contradicted, they go completely motionless and hold an unwavering stare.",
    "This person paces in short arcs and gestures outward as though addressing an audience larger than the room. They cut off hesitation with sudden pivots and decisive hand drops.",
    "This person holds their arms folded or braced against surfaces, leaning back to signal they have all the time in the world. They treat urgency as weakness and take a slow breath before replying.",
    "This person hovers near the edge of the group with light, ready footing, always poised to intervene or leave. They watch the listener more than the speaker and react with tiny, clipped tilts of the head.",
)


def _strip_blockquotes(lines: list[str]) -> str:
    """Extract blockquote text from a list of markdown lines, preserving paragraph breaks."""
    blocks: list[str] = []
    cur: list[str] = []
    for line in lines:
        s = line.rstrip()
        if s.startswith(">"):
            body = s[1:]
            if body.startswith(" "):
                body = body[1:]
            cur.append(body)
        else:
            if cur:
                blocks.append("\n".join(cur).strip())
                cur = []
    if cur:
        blocks.append("\n".join(cur).strip())
    return "\n\n".join(b for b in blocks if b)


def _clean_mixed_section(lines: list[str]) -> str:
    """Clean a section that mixes normal prose and blockquote lines (e.g. shared Critics header)."""
    out: list[str] = []
    for line in lines:
        s = line.rstrip()
        if s.startswith(">"):
            body = s[1:]
            if body.startswith(" "):
                body = body[1:]
            out.append(body)
        else:
            out.append(s)
    return "\n".join(out).strip()


def parse_briefs_md(briefs_path: Path) -> dict:
    """Parse BRIEFS.md into structured role prose without hardcoding any brief text."""
    text = briefs_path.read_text("utf8")
    sections: dict[str, list[str]] = {}
    current_key: str | None = None

    for line in text.splitlines():
        m2 = re.match(r"^##\s+(.+?)\s*$", line)
        m3 = re.match(r"^###\s+(.+?)\s*$", line)
        if m2:
            current_key = f"h2:{m2.group(1)}"
            sections[current_key] = []
        elif m3:
            current_key = f"h3:{m3.group(1)}"
            sections[current_key] = []
        elif current_key is not None:
            sections[current_key].append(line)

    def req_quote(key: str) -> str:
        if key not in sections:
            raise ValueError(f"BRIEFS.md missing expected section {key!r}")
        body = _strip_blockquotes(sections[key])
        if not body:
            raise ValueError(f"BRIEFS.md section {key!r} has no blockquote content")
        return body

    # Parse Director general prose vs tasks A..E.
    if "h3:Director" not in sections:
        raise ValueError("BRIEFS.md missing expected section 'h3:Director'")
    dir_lines = sections["h3:Director"]
    dir_general_lines: list[str] = []
    tasks: dict[str, str] = {}
    in_tasks = False
    last_task: str | None = None
    for line in dir_lines:
        task_m = re.match(r"^>\s*\*\*([A-E])\.\s*(.+)$", line.strip())
        if task_m:
            in_tasks = True
            last_task = task_m.group(1)
            tasks[last_task] = f"**{last_task}. {task_m.group(2)}"
        elif in_tasks and last_task and line.strip().startswith(">"):
            extra = line.strip()[1:].strip()
            if extra:
                tasks[last_task] += "\n" + extra
        elif not in_tasks:
            dir_general_lines.append(line)
    if set(tasks.keys()) != set(ALL_TASKS):
        raise ValueError(f"BRIEFS.md Director section missing tasks: expected {ALL_TASKS}, got {sorted(tasks)}")

    if "h2:The critics" not in sections:
        raise ValueError("BRIEFS.md missing expected section 'h2:The critics'")

    def opt_quote(key: str, default: str = "") -> str:
        if key not in sections:
            return default
        return _strip_blockquotes(sections[key]) or default

    return {
        "common": req_quote("h2:The common part"),
        "story": req_quote("h3:Story"),
        "character": req_quote("h3:Character sheet"),
        "sheet_critic": req_quote("h3:Critic of the sheet"),
        "pair": req_quote("h3:Pair"),
        "place": req_quote("h3:Place"),
        "listening_leader": req_quote("h3:Listening leader"),
        "listener": req_quote("h3:Listener"),
        "leader": req_quote("h2:The scene leader"),
        "table_reading": req_quote("h3:Table reading"),
        "director": _strip_blockquotes(dir_general_lines),
        "director_tasks": tasks,
        "body": req_quote("h3:Body director"),
        "face": req_quote("h3:Face director"),
        "camera": req_quote("h3:Camera director"),
        "specialist": req_quote("h3:All three parts"),
        "critics_shared": _clean_mixed_section(sections["h2:The critics"]),
        "critic_voice": req_quote("h3:Critic of the voice and the notes"),
        "critic_acting": req_quote("h3:Critic of the acting and the staging"),
        "critic_both": req_quote("h3:Both critics at once"),
        "silent_viewer": req_quote("h3:Silent viewer"),
        "small_director": req_quote("h3:Director of small scenes"),
        "small_critic": req_quote("h3:Critic of small scenes"),
        "direct_writer_pass1": opt_quote("h3:Direct writer (Pass 1)", req_quote("h3:Director of small scenes")),
        "qa_leader": opt_quote("h3:Pass 2 QA leader"),
        "librarian": req_quote("h3:Librarian"),
        "audience": req_quote("h3:Audience"),
    }


def person_a_for_facts(facts: dict) -> str:
    """Return Person A slug using the exact show_scene.py ordering: sorted(cast, key=player)."""
    cast = facts.get("cast", {})
    if not cast:
        raise ValueError("facts.json has an empty cast")
    order = sorted(cast, key=lambda who: cast[who].get("binding", {}).get("kind") == "player")
    return order[0]


def _should_exclude_task_c(facts_list: list[dict]) -> bool:
    """Exclude Task C when any scene involves work, fight, comedy, or >3 speakers."""
    for facts in facts_list:
        meta = facts.get("meta", {})
        if meta.get("exclude_c") is True:
            return True

        speakers = {ln.get("speaker") for ln in facts.get("lines", []) if ln.get("speaker")}
        if len(speakers) > 3:
            return True

        # Check spot affordances for work stations.
        for spot in facts.get("spots", {}).values():
            if "work_surface" in spot.get("affordances", []):
                return True

        # Check explicit tags/tone/kind in meta.
        meta_texts: list[str] = []
        for k in ("tags", "tone", "kind", "genre", "scene_type"):
            val = meta.get(k)
            if isinstance(val, str):
                meta_texts.append(val)
            elif isinstance(val, list):
                meta_texts.extend(str(v) for v in val)

        # Check writer notes and script descriptions on lines.
        note_texts: list[str] = []
        for ln in facts.get("lines", []):
            for n in ln.get("notes", []):
                if isinstance(n, dict) and n.get("text"):
                    note_texts.append(str(n["text"]))
                elif isinstance(n, str):
                    note_texts.append(n)
            for sc in ln.get("scripts", []):
                if isinstance(sc, dict):
                    note_texts.append(" ".join(str(v) for v in sc.values()))
                elif isinstance(sc, str):
                    note_texts.append(sc)

        blob = "\n".join(meta_texts + note_texts)
        if WORK_RE.search(blob) or FIGHT_RE.search(blob) or COMEDY_RE.search(blob):
            return True
    return False


def assign_director_tasks(
    job_id: str,
    team: str,
    important: bool,
    facts_list: list[dict],
    state_db: Path | None = None,
    order_index: int | None = None,
    pass1: bool = False,
) -> list[str]:
    """Assign director tasks A..E in balanced rotation, persisting counters in state.db meta_kv when available."""
    if pass1:
        if important:
            k = 3
            pool_team = "pass1_important"
        elif team == "full":
            k = 2
            pool_team = "pass1_full"
        else:
            return []
    else:
        if important:
            return list(ALL_TASKS)
        if team == "small":
            return []
        k = 3 if team == "full" else 2
        pool_team = team

    exclude_c = _should_exclude_task_c(facts_list)
    avail = tuple(t for t in ALL_TASKS if not (exclude_c and t == "C"))
    combos = list(itertools.combinations(avail, k))

    if state_db is not None:
        conn = state_mod.opened(state_db)
        try:
            with state_mod.transaction(conn):
                pool_key = f"director_rotation:{pool_team}:{'no_c' if exclude_c else 'with_c'}"
                job_key = f"director_tasks:{'pass1:' if pass1 else ''}{job_id}"
                existing = state_mod.get_meta(conn, job_key)
                if existing:
                    stored = json.loads(existing)
                    if len(stored) == k and (not exclude_c or "C" not in stored):
                        return stored
                idx = int(state_mod.get_meta(conn, pool_key, "0") or "0")
                chosen = list(combos[idx % len(combos)])
                state_mod.set_meta(conn, pool_key, str(idx + 1))
                state_mod.set_meta(conn, job_key, json.dumps(chosen))
                return chosen
        finally:
            conn.close()

    seed_idx = order_index if order_index is not None else zlib.crc32(job_id.encode("utf8"))
    return list(combos[seed_idx % len(combos)])


def extract_nameless_description(sheet_text: str) -> str | None:
    """Extract the two-sentence nameless description section from a character sheet markdown file."""
    lines = sheet_text.splitlines()
    patterns = (
        r"^#{1,6}\s+.*description\s+without\s+a\s+name.*$",
        r"^#{1,6}\s+.*nameless\s+description.*$",
        r"^#{1,6}\s+.*silent\s+viewer\s+description.*$",
        r"^[-*]?\s*\*\*A?\s*description\s+without\s+a\s+name[^*]*\*\*[:.\s-]*(.*)$",
        r"^[-*]?\s*\*\*Nameless\s+description[^*]*\*\*[:.\s-]*(.*)$",
    )
    for i, raw in enumerate(lines):
        stripped = raw.strip()
        for pat in patterns:
            m = re.match(pat, stripped, re.IGNORECASE)
            if not m:
                continue
            inline = m.group(1).strip() if m.lastindex else ""
            collected: list[str] = []
            if inline and not re.match(r"^in\s+two\s+sentences", inline, re.IGNORECASE):
                collected.append(inline)
            j = i + 1
            while j < len(lines):
                nxt = lines[j].strip()
                if not nxt:
                    if collected:
                        break
                    j += 1
                    continue
                if re.match(r"^#{1,6}\s+", nxt) or re.match(r"^[-*]\s+\*\*", nxt):
                    break
                if nxt.startswith(">"):
                    nxt = nxt[1:].strip()
                collected.append(nxt)
                j += 1
            result = " ".join(collected).strip()
            if result:
                return result
    return None


def _extract_place_minor_descriptions(place_text: str) -> dict[str, str]:
    """Extract minor-speaker nameless descriptions from a place sheet's `### ...` blocks."""
    out: dict[str, str] = {}
    blocks = re.split(r"(?m)^###\s+", place_text)
    for blk in blocks[1:]:
        lines = blk.splitlines()
        if not lines:
            continue
        header = lines[0].strip()
        body = "\n".join(lines[1:]).strip()
        if not body:
            continue
        slugs = re.findall(r"`([a-z][a-z0-9_]{1,47})`", header)
        if not slugs:
            continue
        desc: str | None = None
        m_label = re.search(
            r"(?:\*\*)?(?:A\s+)?(?:Description\s+without\s+a\s+name|Without\s+a\s+name|Nameless\s+description)[^:\n]*:?(?:\*\*)?[:\s-]*(.+?)(?=\n\n|\Z)",
            body,
            re.IGNORECASE | re.DOTALL,
        )
        if m_label:
            desc = " ".join(m_label.group(1).split()).strip()
        else:
            m_lim = re.search(
                r"(?:\*\*)?Limits(?:\*\*)?\s*:?\s*(?:`[^`]+`(?:,\s*`[^`]+`)*|[^\n.]+)(?:\([^)]*\))?\.?\s*(.+?)(?=\n\n|\Z)",
                body,
                re.IGNORECASE | re.DOTALL,
            )
            if m_lim:
                cand = " ".join(m_lim.group(1).split()).strip()
                if len(cand) >= 40:
                    desc = cand
        if desc:
            for slug in slugs:
                if slug not in out:
                    out[slug] = desc
    return out


def _collect_character_descriptions(scenes_root: Path, game: str) -> dict[str, str]:
    """Scan sheets/characters and sheets/places for nameless descriptions keyed by character slug."""
    char_dir = scenes_root / "sheets" / "characters"
    out: dict[str, str] = {}
    if char_dir.exists():
        search_dirs = [char_dir / game, char_dir] if game else [char_dir]
        for d in search_dirs:
            if not d.is_dir():
                continue
            for md in sorted(d.glob("*.md")):
                slug = md.stem
                if slug in out:
                    continue
                desc = extract_nameless_description(md.read_text("utf8"))
                if desc:
                    out[slug] = desc
    place_dir = scenes_root / "sheets" / "places"
    if place_dir.exists():
        pdirs = [place_dir / game, place_dir] if game else [place_dir]
        for d in pdirs:
            if not d.is_dir():
                continue
            for md in sorted(d.glob("*.md")):
                if game and not md.name.startswith(f"{game}_") and d == place_dir:
                    continue
                for slug, desc in _extract_place_minor_descriptions(md.read_text("utf8")).items():
                    if slug not in out:
                        out[slug] = desc
    return out


def build_viewer_choices(
    job_id: str,
    scene_id: str,
    facts: dict,
    scenes_root: Path,
) -> dict:
    """Build 4 numbered 2-sentence nameless descriptions (1 true for Person A + 3 distractors)."""
    person_a = person_a_for_facts(facts)
    game = facts.get("meta", {}).get("game", "")
    cast_slugs = set(facts.get("cast", {}).keys())
    sheet_descs = _collect_character_descriptions(scenes_root, game)

    rng = random.Random(f"silent-viewer:{job_id}:{scene_id}")

    true_desc = sheet_descs.get(person_a)
    used_fallbacks: set[str] = set()
    if not true_desc:
        idx = zlib.crc32(f"person:{person_a}".encode("utf8")) % len(FALLBACK_DESCRIPTIONS)
        true_desc = FALLBACK_DESCRIPTIONS[idx]
        used_fallbacks.add(true_desc)

    distractors: list[str] = []
    other_sheet_slugs = [s for s in sorted(sheet_descs) if s not in cast_slugs and sheet_descs[s] != true_desc]
    rng.shuffle(other_sheet_slugs)
    for slug in other_sheet_slugs:
        d = sheet_descs[slug]
        if d not in distractors:
            distractors.append(d)
        if len(distractors) == 3:
            break

    if len(distractors) < 3:
        pool = [d for d in FALLBACK_DESCRIPTIONS if d != true_desc and d not in used_fallbacks and d not in distractors]
        rng.shuffle(pool)
        distractors.extend(pool[: 3 - len(distractors)])

    options = [(True, true_desc)] + [(False, d) for d in distractors[:3]]
    rng.shuffle(options)

    choices: dict[str, str] = {}
    answer = 1
    for i, (is_true, text) in enumerate(options, start=1):
        choices[str(i)] = text
        if is_true:
            answer = i

    return {
        "person_a": person_a,
        "answer": answer,
        "choices": choices,
    }


def _scene_motifs(scene: dict, who: str) -> str:
    """Summarize recurring moves, props, and character wants/hides for before.md."""
    moves = Counter(act["move"] for ln in scene.get("lines", []) for act in ln.get("actions", []) if act.get("who") == who)
    top_moves = [m for m, _ in moves.most_common(4)]
    cast_entry = scene.get("cast", {}).get(who, {})
    activity = (cast_entry.get("begins") or {}).get("activity")
    if activity and activity not in top_moves:
        top_moves.insert(0, activity)
    parts: list[str] = []
    if scene.get("motifs"):
        motifs = scene["motifs"]
        parts.append(", ".join(motifs) if isinstance(motifs, list) else str(motifs))
    if top_moves:
        parts.append("moves: " + ", ".join(top_moves))
    if cast_entry.get("wants"):
        parts.append(f"wanted: {cast_entry['wants']}")
    if cast_entry.get("hides"):
        parts.append(f"hid: {cast_entry['hides']}")
    return "; ".join(parts) if parts else "none recorded"


def build_before_md(
    job_id: str,
    game: str,
    characters: list[str],
    current_scene_ids: set[str],
    scenes_root: Path,
    state_db: Path | None = None,
) -> str:
    """Scan finished scenes in <scenes_root>/direction/ and summarize the last 3 for each main character."""
    direction_dir = scenes_root / "direction"
    order_lookup: dict[str, tuple[int, float]] = {}
    if state_db is not None and state_db.is_file():
        conn = state_mod.opened(state_db)
        try:
            rows = conn.execute(
                """
                select si.scene_key, j.order_index, coalesce(j.finished_at, si.updated_at, 0.0) as fin
                from scene_inputs si
                join jobs j on j.job_id = si.job_id
                where j.state = 'done'
                """
            ).fetchall()
            for r in rows:
                order_lookup[r["scene_key"]] = (int(r["order_index"]), float(r["fin"]))
        finally:
            conn.close()

    finished: list[tuple[tuple, dict]] = []
    if direction_dir.exists():
        for path in sorted(direction_dir.rglob("*.json")):
            try:
                scene = json.loads(path.read_text("utf8"))
            except (OSError, json.JSONDecodeError):
                continue
            meta = scene.get("meta", {})
            if game and meta.get("game") and meta.get("game") != game:
                continue
            sid = meta.get("scene") or path.stem
            if sid in current_scene_ids:
                continue
            scene_key = f"{meta.get('game', '')}/{meta.get('module', '')}/{meta.get('dlg', '')}/{sid}"
            mtime = path.stat().st_mtime
            if scene_key in order_lookup:
                ord_idx, fin = order_lookup[scene_key]
                sort_key = (0, ord_idx, fin, str(path))
            else:
                sort_key = (1, 0, mtime, str(path))
            finished.append((sort_key, scene))

    finished.sort(key=lambda pair: pair[0])

    main_chars = [c for c in dict.fromkeys(characters) if c and c.lower() != "player"]
    lines = [f"# Earlier finished scenes for {job_id}", ""]
    if not main_chars:
        lines.append("_No non-player main characters listed for this job._")
        return "\n".join(lines) + "\n"

    for ch in main_chars:
        lines.append(f"## {ch}")
        matching = [sc for _, sc in finished if ch in sc.get("cast", {})]
        recent = matching[-3:]
        if not recent:
            lines.append("_No earlier finished scenes yet._")
            lines.append("")
            continue
        for sc in recent:
            meta = sc.get("meta", {})
            sid = meta.get("scene", "unknown")
            mod = meta.get("module", "")
            turn = sc.get("turn") or "none"
            turn_note = ""
            for b in sc.get("beats", []):
                if b.get("from") == turn:
                    does = b.get("does", {}).get(ch)
                    if does:
                        turn_note = f" ({does})"
                    break
            lines.append(f"### {sid} ({mod})")
            lines.append(f"- **Idea:** {sc.get('idea', '')}")
            lines.append(f"- **Image:** {sc.get('image', '')}")
            lines.append(f"- **Turn:** {turn}{turn_note}")
            lines.append(f"- **Motifs:** {_scene_motifs(sc, ch)}")
            lines.append("")

    return "\n".join(lines).rstrip() + "\n"


def _load_job_info(
    job_id: str,
    scenes_root: Path,
    manifest_path: Path | None,
    state_db: Path | None,
    important_flag: bool,
) -> dict:
    """Resolve job metadata from state.db, manifest JSON, or job directory scan."""
    info: dict | None = None

    if state_db is not None and state_db.is_file():
        conn = state_mod.opened(state_db)
        try:
            row = conn.execute("select * from jobs where job_id = ?", (job_id,)).fetchone()
            if row is not None:
                info = {
                    "job_id": row["job_id"],
                    "game": row["game"],
                    "module": row["module"],
                    "scenes": state_mod.parse_scenes(row["scenes_json"]),
                    "team": row["team"],
                    "important": bool(row["important"]),
                    "order_index": row["order_index"],
                    "characters": json.loads(row["characters_json"]),
                }
        finally:
            conn.close()

    if info is None and manifest_path is not None and manifest_path.is_file():
        raw = json.loads(manifest_path.read_text("utf8"))
        entries = raw["jobs"] if isinstance(raw, dict) and "jobs" in raw else raw
        for idx, entry in enumerate(entries):
            eid = entry.get("job_id") or entry.get("job") or entry.get("id")
            if eid == job_id:
                info = {
                    "job_id": job_id,
                    "game": entry.get("game", ""),
                    "module": entry.get("module", "global"),
                    "scenes": state_mod.parse_scenes(json.dumps(entry.get("scenes", []))),
                    "team": entry.get("team", "middle"),
                    "important": bool(entry.get("important")),
                    "order_index": int(entry.get("order_index", idx)),
                    "characters": entry.get("characters", []),
                }
                break

    job_dir = scenes_root / "jobs" / job_id
    if info is None:
        scene_entries: list[dict] = []
        game, module = "", "global"
        if job_dir.is_dir():
            for facts_file in sorted(job_dir.glob("*/facts.json")):
                fdata = json.loads(facts_file.read_text("utf8"))
                meta = fdata.get("meta", {})
                game = game or meta.get("game", "")
                module = meta.get("module", module)
                scene_entries.append({"scene": facts_file.parent.name, "dlg": meta.get("dlg")})
        if not scene_entries:
            raise FileNotFoundError(f"job {job_id!r} not found in state.db, manifest, or {job_dir}")
        info = {
            "job_id": job_id,
            "game": game,
            "module": module,
            "scenes": scene_entries,
            "team": "full",
            "important": False,
            "order_index": None,
            "characters": [],
        }

    if important_flag:
        info["important"] = True
    return info


def _format_paths_section(title: str, items: list[tuple[str, Path | str]]) -> str:
    lines = [f"## {title}", ""]
    for label, path in items:
        lines.append(f"- **{label}:** `{path}`")
    return "\n".join(lines)


def _format_sheet_bullets(sheets: dict[str, list[Path]]) -> list[tuple[str, Path]]:
    out: list[tuple[str, Path]] = []
    labels = (
        ("story", "Story sheet"),
        ("places", "Place sheet"),
        ("characters", "Character sheet"),
        ("pairs", "Pair sheet"),
        ("limits", "Body limits"),
    )
    for key, label in labels:
        for p in sheets.get(key, []):
            out.append((f"{label} ({p.stem})", p))
    return out


def generate_job_briefs(
    job_id: str,
    scenes_root: Path,
    tools_dir: Path,
    python_bin: str,
    manifest_path: Path | None = None,
    state_db: Path | None = None,
    overused_path: Path | None = None,
    important: bool = False,
    mode: str = "legacy",
) -> dict:
    """Generate before.md, viewer_key.json(s), and all role briefs into jobs/<job>/briefs/."""
    if mode not in ("legacy", "pass1"):
        raise ValueError(f"unsupported brief mode: {mode!r}")
    is_pass1 = mode == "pass1"
    briefs_md = parse_briefs_md(tools_dir / "BRIEFS.md")
    db_path = state_db if state_db is not None else (scenes_root / "state.db")
    db_for_lookup = db_path if db_path.is_file() else state_db

    info = _load_job_info(job_id, scenes_root, manifest_path, db_for_lookup, important)
    team = info["team"]
    is_important = bool(info["important"])
    game = info["game"]
    module = info["module"]

    job_dir = scenes_root / "jobs" / job_id
    briefs_dir = job_dir / "briefs"
    briefs_dir.mkdir(parents=True, exist_ok=True)

    # Load all scene facts for this job.
    scene_records: list[dict] = []
    all_cast_order: list[str] = []
    for entry in info["scenes"]:
        sid = entry["scene"]
        fpath, canonical = state_mod._resolve_facts_path(scenes_root, job_dir, game, module, entry)
        if fpath is None or not fpath.is_file():
            raise FileNotFoundError(f"missing facts.json for scene {sid!r} in job {job_id!r}")
        facts = json.loads(fpath.read_text("utf8"))
        meta = facts.get("meta", {})
        game = game or meta.get("game", "")
        if module == "global" and meta.get("module"):
            module = meta["module"]
        for who in facts.get("cast", {}):
            if who not in all_cast_order:
                all_cast_order.append(who)
        scene_dir = job_dir / sid
        scene_dir.mkdir(parents=True, exist_ok=True)
        scene_records.append(
            {
                "scene_id": sid,
                "scene_dir": scene_dir,
                "facts_path": fpath,
                "facts": facts,
            }
        )

    for ch in info["characters"]:
        if ch not in all_cast_order:
            all_cast_order.append(ch)
    non_player_cast = [c for c in all_cast_order if c.lower() != "player"]

    sheets = state_mod.discover_sheets(scenes_root, game, module, all_cast_order)
    sheet_items = _format_sheet_bullets(sheets)

    # Overused list (optional).
    if overused_path is None:
        for cand in (scenes_root / "overused.md", scenes_root / "overused.txt"):
            if cand.is_file():
                overused_path = cand
                break
    elif not overused_path.is_file():
        overused_path = None

    # Catalogue path.
    cat_path = scenes_root / "catalogue.json"
    if not cat_path.is_file():
        cat_path = tools_dir / "catalogue.start.json"

    # Write before.md.
    before_path = job_dir / "before.md"
    before_text = build_before_md(
        job_id=job_id,
        game=game,
        characters=non_player_cast,
        current_scene_ids={rec["scene_id"] for rec in scene_records},
        scenes_root=scenes_root,
        state_db=db_for_lookup,
    )
    before_path.write_text(before_text, "utf8")

    # Shared tool & job paths.
    craft_path = tools_dir / "CRAFT.md"
    format_path = tools_dir / "FORMAT.md"
    briefs_spec_path = tools_dir / "BRIEFS.md"
    schema_path = tools_dir / "scene.schema.json"
    example_path = tools_dir / "scene.example.json"
    listen_mp4 = job_dir / "listen.mp4"
    listen_json = job_dir / "listen.json"
    words_json = job_dir / "words.json"
    heard_json = job_dir / "heard.json"
    log_md = job_dir / "log.md"

    written: list[Path] = []

    def write_brief(filename: str, content: str) -> Path:
        p = briefs_dir / filename
        p.write_text(content.rstrip() + "\n", "utf8")
        written.append(p)
        return p

    # 1. Listener brief (always written for every job).
    listen_m4a = job_dir / "listen.m4a"
    listener_inputs: list[tuple[str, Path | str]] = [
        ("FORMAT.md (chapter 3)", format_path),
        ("Step 1 (AUDIO ONLY first — NO video/text!)", listen_m4a),
        ("Recording timestamps (no text)", listen_json),
        ("Step 2 (open ONLY AFTER saving first_hearing and first_feel)", words_json),
        ("Step 2 film with numbered words (open ONLY AFTER saving first_hearing)", listen_mp4),
    ]
    for rec in scene_records:
        listener_inputs.append((f"Step 3 facts with notes ({rec['scene_id']}) — open LAST", rec["facts_path"]))
    for ch_sheet in sheets.get("characters", []):
        listener_inputs.append((f"Character sheet ({ch_sheet.stem}, for calm voice reference)", ch_sheet))

    listener_content = "\n\n".join(
        [
            f"# Listener brief — {job_id}",
            briefs_md["common"],
            "## Role",
            briefs_md["listener"],
            "## Strict reading order",
            (
                "1. Open `listen.m4a` (**audio layer ONLY** — NO video pictures yet) and `listen.json` "
                "(or open `listen.mp4` with its `audio` content layer only if `listen.m4a` is absent). "
                "Do NOT open `words.json`, `listen.mp4`, or `facts.json` yet.\n"
                "2. Write `first_hearing` and `first_feel` for every recording to `heard.json` and save.\n"
                "3. Only then open `words.json` and `listen.mp4` with video pictures to mark stress, sounds, and unspoken words.\n"
                "4. Only after that open `facts.json` to compare with the writer notes."
            ),
            _format_paths_section("Files", listener_inputs),
            _format_paths_section("Output", [("Listening report", heard_json)]),
        ]
    )
    listener_path = write_brief("listener.md", listener_content)

    helper_brief_paths: list[tuple[str, Path]] = [("Listener", listener_path)]
    assigned_tasks: list[str] = []
    viewer_keys: list[Path] = []

    if is_pass1 and team in ("middle", "small") and not is_important:
        # Option F Pass-1 1-Agent Direct Writer: leader.md IS the complete single-agent brief (no subagents).
        dw_inputs: list[tuple[str, Path | str]] = [
            ("CRAFT.md", craft_path),
            ("FORMAT.md (chapters 4, 5, 6, 7)", format_path),
            ("Scene schema", schema_path),
            ("Scene example", example_path),
            ("Catalogue", cat_path),
            ("Listening report", heard_json),
            ("Earlier scenes", before_path),
        ]
        if listen_mp4.is_file():
            dw_inputs.append(("Film", listen_mp4))
        if listen_m4a.is_file():
            dw_inputs.append(("Audio", listen_m4a))
        if listen_json.is_file():
            dw_inputs.append(("Timestamps", listen_json))
        if words_json.is_file():
            dw_inputs.append(("Numbered words", words_json))
        if overused_path:
            dw_inputs.append(("Overused movements", overused_path))
        dw_inputs.extend(sheet_items)

        dw_outputs: list[tuple[str, Path | str]] = [("Job log", log_md)]
        scene_cmds: list[str] = []
        for rec in scene_records:
            sid, sdir = rec["scene_id"], rec["scene_dir"]
            dw_inputs.append((f"Facts ({sid})", rec["facts_path"]))
            dw_outputs.extend(
                [
                    (f"Treatment ({sid})", sdir / "treatment.md"),
                    (f"Body ({sid})", sdir / "body.json"),
                    (f"Face ({sid})", sdir / "face.json"),
                    (f"Camera ({sid})", sdir / "camera.json"),
                    (f"Joined scene ({sid})", sdir / "scene.json"),
                    (f"Printed scene ({sid})", sdir / "printed.txt"),
                    (f"Silent script ({sid})", sdir / "silent.txt"),
                ]
            )
            scene_cmds.extend(
                [
                    f"### {sid}",
                    f"- Join: `{python_bin} {tools_dir / 'join.py'} {rec['facts_path']} {sdir / 'body.json'} {sdir / 'face.json'} {sdir / 'camera.json'} {sdir / 'scene.json'} --catalogue {cat_path}`",
                    f"- Check: `{python_bin} {tools_dir / 'check_scene.py'} {sdir / 'scene.json'} {rec['facts_path']} {cat_path}`",
                    f"- Print: `{python_bin} {tools_dir / 'show_scene.py'} {sdir / 'scene.json'} {rec['facts_path']} {cat_path} > {sdir / 'printed.txt'}`",
                    f"- Silent: `{python_bin} {tools_dir / 'show_scene.py'} {sdir / 'scene.json'} {rec['facts_path']} {cat_path} --silent > {sdir / 'silent.txt'}`",
                ]
            )

        places_cmds = [
            f"`{python_bin} {tools_dir / 'places.py'} {db_path} take {job_id} 1` (at start)",
            f"`{python_bin} {tools_dir / 'places.py'} {db_path} give {job_id}` (at the very end)",
        ]
        leader_content = "\n\n".join(
            [
                f"# Direct writer brief (Pass 1) — {job_id}",
                f"**Team mode:** `pass1:{team}` (1-Agent Direct Writer — DO NOT launch subagents; complete all {len(scene_records)} scene(s) yourself and stop once `check_scene.py` reports 0 faults; no inline Critics or Silent Viewer).",
                briefs_md["common"],
                "## Role",
                briefs_md["direct_writer_pass1"],
                _format_paths_section("Files to read", dw_inputs),
                _format_paths_section("Outputs", dw_outputs),
                "## Places commands\n\n" + "\n".join(f"- {c}" for c in places_cmds),
                "## Scene pipeline commands\n\n" + "\n".join(scene_cmds),
            ]
        )
        leader_path = write_brief("leader.md", leader_content)
        return {
            "job_id": job_id,
            "team": team,
            "important": is_important,
            "mode": mode,
            "tasks": [],
            "before_md": str(before_path),
            "leader_md": str(leader_path),
            "briefs": [str(p) for p in written],
            "viewer_keys": [],
        }

    if team == "small" and not is_important:
        # Small-team briefs: small_director.md and small_critic.md.
        small_dir_inputs: list[tuple[str, Path | str]] = [
            ("CRAFT.md", craft_path),
            ("FORMAT.md", format_path),
            ("Scene schema", schema_path),
            ("Scene example", example_path),
            ("Catalogue", cat_path),
            ("Listening report", heard_json),
            ("Film", listen_mp4),
            ("Timestamps", listen_json),
            ("Earlier scenes", before_path),
        ]
        if overused_path:
            small_dir_inputs.append(("Overused movements", overused_path))
        small_dir_inputs.extend(sheet_items)
        small_dir_outputs: list[tuple[str, Path | str]] = []
        small_cmds: list[str] = []
        for rec in scene_records:
            sid, sdir = rec["scene_id"], rec["scene_dir"]
            small_dir_inputs.append((f"Facts ({sid})", rec["facts_path"]))
            small_dir_outputs.extend(
                [
                    (f"Treatment ({sid})", sdir / "treatment.md"),
                    (f"Body ({sid})", sdir / "body.json"),
                    (f"Face ({sid})", sdir / "face.json"),
                    (f"Camera ({sid})", sdir / "camera.json"),
                    (f"Joined scene ({sid})", sdir / "scene.json"),
                ]
            )
            small_cmds.append(
                f"`{python_bin} {tools_dir / 'join.py'} {rec['facts_path']} {sdir / 'body.json'} "
                f"{sdir / 'face.json'} {sdir / 'camera.json'} {sdir / 'scene.json'} --catalogue {cat_path}`"
            )
            small_cmds.append(
                f"`{python_bin} {tools_dir / 'check_scene.py'} {sdir / 'scene.json'} {rec['facts_path']} {cat_path}`"
            )

        small_director_path = write_brief(
            "small_director.md",
            "\n\n".join(
                [
                    f"# Director of small scenes — {job_id}",
                    briefs_md["common"],
                    "## Role",
                    briefs_md["small_director"],
                    _format_paths_section("Files", small_dir_inputs),
                    _format_paths_section("Outputs", small_dir_outputs),
                    "## Commands\n\n" + "\n".join(f"- {c}" for c in small_cmds),
                ]
            ),
        )
        helper_brief_paths.append(("Director of small scenes", small_director_path))

        small_critic_inputs: list[tuple[str, Path | str]] = [
            ("CRAFT.md", craft_path),
            ("FORMAT.md", format_path),
            ("Catalogue", cat_path),
            ("Listening report", heard_json),
            ("Film", listen_mp4),
            ("Timestamps", listen_json),
        ]
        small_critic_inputs.extend(sheet_items)
        for rec in scene_records:
            sid, sdir = rec["scene_id"], rec["scene_dir"]
            small_critic_inputs.extend(
                [
                    (f"Facts ({sid})", rec["facts_path"]),
                    (f"Body ({sid})", sdir / "body.json"),
                    (f"Face ({sid})", sdir / "face.json"),
                    (f"Camera ({sid})", sdir / "camera.json"),
                    (f"Scene ({sid})", sdir / "scene.json"),
                ]
            )
        small_critic_path = write_brief(
            "small_critic.md",
            "\n\n".join(
                [
                    f"# Critic of small scenes — {job_id}",
                    briefs_md["common"],
                    "## Role",
                    briefs_md["small_critic"],
                    _format_paths_section("Files", small_critic_inputs),
                    "## Commands\n\n" + "\n".join(f"- {c}" for c in small_cmds),
                ]
            ),
        )
        helper_brief_paths.append(("Critic of small scenes", small_critic_path))
    else:
        # Full, middle, or important team.
        # Table readings for important scenes (legacy mode only; Pass 1 skips table readings).
        table_output_paths: list[tuple[str, Path]] = []
        if is_important and not is_pass1:
            for ch in non_player_cast:
                ch_inputs: list[tuple[str, Path | str]] = [
                    ("CRAFT.md", craft_path),
                    ("FORMAT.md", format_path),
                ]
                for rec in scene_records:
                    if ch in rec["facts"].get("cast", {}):
                        ch_inputs.append((f"Facts ({rec['scene_id']})", rec["facts_path"]))
                for p in sheets.get("characters", []):
                    if p.stem == ch:
                        ch_inputs.append((f"Character sheet ({ch})", p))
                ch_outputs: list[tuple[str, Path | str]] = []
                for rec in scene_records:
                    if ch in rec["facts"].get("cast", {}):
                        out_p = rec["scene_dir"] / f"table_{ch}.md"
                        ch_outputs.append((f"Table reading ({rec['scene_id']})", out_p))
                        table_output_paths.append((f"Table reading {ch} ({rec['scene_id']})", out_p))
                if not ch_outputs:
                    out_p = scene_records[0]["scene_dir"] / f"table_{ch}.md"
                    ch_outputs.append((f"Table reading ({scene_records[0]['scene_id']})", out_p))
                    table_output_paths.append((f"Table reading {ch}", out_p))

                tb_path = write_brief(
                    f"table_{ch}.md",
                    "\n\n".join(
                        [
                            f"# Table reading ({ch}) — {job_id}",
                            briefs_md["common"],
                            "## Role",
                            f"You play **{ch}**.",
                            briefs_md["table_reading"],
                            _format_paths_section("Files", ch_inputs),
                            _format_paths_section("Outputs", ch_outputs),
                        ]
                    ),
                )
                helper_brief_paths.append((f"Table reading ({ch})", tb_path))

        # Directors.
        assigned_tasks = assign_director_tasks(
            job_id=job_id,
            team=team,
            important=is_important,
            facts_list=[r["facts"] for r in scene_records],
            state_db=db_for_lookup,
            order_index=info.get("order_index"),
            pass1=is_pass1,
        )
        for task_letter in assigned_tasks:
            dir_inputs: list[tuple[str, Path | str]] = [
                ("CRAFT.md", craft_path),
                ("FORMAT.md (chapter 4)", format_path),
                ("Listening report", heard_json),
                ("Film", listen_mp4),
                ("Timestamps", listen_json),
                ("Earlier scenes", before_path),
            ]
            if overused_path:
                dir_inputs.append(("Overused movements", overused_path))
            dir_inputs.extend(sheet_items)
            dir_inputs.extend(table_output_paths)
            dir_outputs: list[tuple[str, Path | str]] = []
            for rec in scene_records:
                dir_inputs.append((f"Facts ({rec['scene_id']})", rec["facts_path"]))
                dir_outputs.append((f"Pitch {task_letter} ({rec['scene_id']})", rec["scene_dir"] / f"pitch_{task_letter}.md"))

            dp = write_brief(
                f"director_{task_letter}.md",
                "\n\n".join(
                    [
                        f"# Director (Task {task_letter}) — {job_id}",
                        briefs_md["common"],
                        "## Role",
                        briefs_md["director"],
                        "## Your task",
                        briefs_md["director_tasks"][task_letter],
                        _format_paths_section("Files", dir_inputs),
                        _format_paths_section("Outputs", dir_outputs),
                    ]
                ),
            )
            helper_brief_paths.append((f"Director {task_letter}", dp))

        # Specialists.
        use_combined_specialist = (team == "middle" and not is_important) or (is_pass1 and team == "full" and not is_important)
        if use_combined_specialist:
            spec_inputs: list[tuple[str, Path | str]] = [
                ("CRAFT.md", craft_path),
                ("FORMAT.md (chapters 5, 6, 7)", format_path),
                ("BRIEFS.md (body, face, camera roles)", briefs_spec_path),
                ("Scene schema", schema_path),
                ("Scene example", example_path),
                ("Catalogue", cat_path),
                ("Listening report", heard_json),
                ("Film", listen_mp4),
                ("Timestamps", listen_json),
            ]
            spec_inputs.extend(sheet_items)
            spec_outputs: list[tuple[str, Path | str]] = []
            for rec in scene_records:
                sid, sdir = rec["scene_id"], rec["scene_dir"]
                spec_inputs.append((f"Facts ({sid})", rec["facts_path"]))
                spec_inputs.append((f"Treatment ({sid})", sdir / "treatment.md"))
                spec_outputs.extend(
                    [
                        (f"Body ({sid})", sdir / "body.json"),
                        (f"Face ({sid})", sdir / "face.json"),
                        (f"Camera ({sid})", sdir / "camera.json"),
                    ]
                )
            sp = write_brief(
                "specialist.md",
                "\n\n".join(
                    [
                        f"# Specialist (body, face, camera) — {job_id}",
                        briefs_md["common"],
                        "## Role",
                        briefs_md["specialist"],
                        _format_paths_section("Files", spec_inputs),
                        _format_paths_section("Outputs", spec_outputs),
                    ]
                ),
            )
            helper_brief_paths.append(("Specialist (all three parts)", sp))
        else:
            # Body director
            body_inputs: list[tuple[str, Path | str]] = [
                ("CRAFT.md", craft_path),
                ("FORMAT.md (chapters 5, 6, 7)", format_path),
                ("Scene schema", schema_path),
                ("Scene example", example_path),
                ("Catalogue", cat_path),
            ]
            body_inputs.extend(sheet_items)
            body_outputs: list[tuple[str, Path | str]] = []
            for rec in scene_records:
                sid, sdir = rec["scene_id"], rec["scene_dir"]
                body_inputs.append((f"Facts ({sid})", rec["facts_path"]))
                body_inputs.append((f"Treatment ({sid})", sdir / "treatment.md"))
                body_outputs.append((f"Body ({sid})", sdir / "body.json"))
            bp = write_brief(
                "body.md",
                "\n\n".join(
                    [
                        f"# Body director — {job_id}",
                        briefs_md["common"],
                        "## Role",
                        briefs_md["body"],
                        _format_paths_section("Files", body_inputs),
                        _format_paths_section("Outputs", body_outputs),
                    ]
                ),
            )
            helper_brief_paths.append(("Body director", bp))

            # Face director
            face_inputs: list[tuple[str, Path | str]] = [
                ("CRAFT.md", craft_path),
                ("FORMAT.md (chapters 5, 6)", format_path),
                ("Scene schema", schema_path),
                ("Scene example", example_path),
                ("Listening report", heard_json),
                ("Film", listen_mp4),
                ("Timestamps", listen_json),
            ]
            face_inputs.extend(sheet_items)
            face_outputs: list[tuple[str, Path | str]] = []
            for rec in scene_records:
                sid, sdir = rec["scene_id"], rec["scene_dir"]
                face_inputs.append((f"Facts ({sid})", rec["facts_path"]))
                face_inputs.append((f"Treatment ({sid})", sdir / "treatment.md"))
                face_inputs.append((f"Body ({sid})", sdir / "body.json"))
                face_outputs.append((f"Face ({sid})", sdir / "face.json"))
            fp = write_brief(
                "face.md",
                "\n\n".join(
                    [
                        f"# Face director — {job_id}",
                        briefs_md["common"],
                        "## Role",
                        briefs_md["face"],
                        _format_paths_section("Files", face_inputs),
                        _format_paths_section("Outputs", face_outputs),
                    ]
                ),
            )
            helper_brief_paths.append(("Face director", fp))

            # Camera director
            cam_inputs: list[tuple[str, Path | str]] = [
                ("CRAFT.md", craft_path),
                ("FORMAT.md (chapters 5, 6)", format_path),
                ("Scene schema", schema_path),
                ("Scene example", example_path),
            ]
            cam_inputs.extend(sheet_items)
            cam_outputs: list[tuple[str, Path | str]] = []
            for rec in scene_records:
                sid, sdir = rec["scene_id"], rec["scene_dir"]
                cam_inputs.append((f"Facts ({sid})", rec["facts_path"]))
                cam_inputs.append((f"Treatment ({sid})", sdir / "treatment.md"))
                cam_inputs.append((f"Body ({sid})", sdir / "body.json"))
                cam_outputs.append((f"Camera ({sid})", sdir / "camera.json"))
            cp = write_brief(
                "camera.md",
                "\n\n".join(
                    [
                        f"# Camera director — {job_id}",
                        briefs_md["common"],
                        "## Role",
                        briefs_md["camera"],
                        _format_paths_section("Files", cam_inputs),
                        _format_paths_section("Outputs", cam_outputs),
                    ]
                ),
            )
            helper_brief_paths.append(("Camera director", cp))

        # Critics & Silent Viewer (legacy mode only; Pass 1 stops cleanly after Step 5).
        if not is_pass1:
            if team == "middle" and not is_important:
                cb_inputs: list[tuple[str, Path | str]] = [
                    ("CRAFT.md", craft_path),
                    ("FORMAT.md (chapter 6)", format_path),
                    ("BRIEFS.md (both critics)", briefs_spec_path),
                    ("Listening report", heard_json),
                    ("Film", listen_mp4),
                    ("Timestamps", listen_json),
                ]
                cb_inputs.extend(sheet_items)
                cb_outputs: list[tuple[str, Path | str]] = []
                for rec in scene_records:
                    sid, sdir = rec["scene_id"], rec["scene_dir"]
                    cb_inputs.extend(
                        [
                            (f"Facts ({sid})", rec["facts_path"]),
                            (f"Printed scene ({sid})", sdir / "printed.txt"),
                            (f"Joined scene ({sid})", sdir / "scene.json"),
                        ]
                    )
                    cb_outputs.append((f"Faults ({sid})", sdir / "faults_both.md"))
                cbp = write_brief(
                    "critic_both.md",
                    "\n\n".join(
                        [
                            f"# Critic (voice, notes, acting, staging) — {job_id}",
                            briefs_md["common"],
                            "## Critic rules",
                            briefs_md["critics_shared"],
                            "## Role",
                            briefs_md["critic_both"],
                            _format_paths_section("Files", cb_inputs),
                            _format_paths_section("Outputs", cb_outputs),
                        ]
                    ),
                )
                helper_brief_paths.append(("Critic (both)", cbp))
            else:
                cv_inputs: list[tuple[str, Path | str]] = [
                    ("CRAFT.md", craft_path),
                    ("FORMAT.md (chapter 6)", format_path),
                    ("Listening report", heard_json),
                    ("Film", listen_mp4),
                    ("Timestamps", listen_json),
                ]
                cv_inputs.extend(sheet_items)
                cv_outputs: list[tuple[str, Path | str]] = []
                for rec in scene_records:
                    sid, sdir = rec["scene_id"], rec["scene_dir"]
                    cv_inputs.extend(
                        [
                            (f"Facts ({sid})", rec["facts_path"]),
                            (f"Printed scene ({sid})", sdir / "printed.txt"),
                            (f"Joined scene ({sid})", sdir / "scene.json"),
                        ]
                    )
                    cv_outputs.append((f"Voice faults ({sid})", sdir / "faults_voice.md"))
                cvp = write_brief(
                    "critic_voice.md",
                    "\n\n".join(
                        [
                            f"# Critic of voice and notes — {job_id}",
                            briefs_md["common"],
                            "## Critic rules",
                            briefs_md["critics_shared"],
                            "## Role",
                            briefs_md["critic_voice"],
                            _format_paths_section("Files", cv_inputs),
                            _format_paths_section("Outputs", cv_outputs),
                        ]
                    ),
                )
                helper_brief_paths.append(("Critic (voice and notes)", cvp))

                ca_inputs: list[tuple[str, Path | str]] = [
                    ("CRAFT.md", craft_path),
                    ("FORMAT.md (chapter 6)", format_path),
                ]
                ca_inputs.extend(sheet_items)
                ca_outputs: list[tuple[str, Path | str]] = []
                for rec in scene_records:
                    sid, sdir = rec["scene_id"], rec["scene_dir"]
                    ca_inputs.extend(
                        [
                            (f"Facts ({sid})", rec["facts_path"]),
                            (f"Printed scene ({sid})", sdir / "printed.txt"),
                            (f"Joined scene ({sid})", sdir / "scene.json"),
                        ]
                    )
                    ca_outputs.append((f"Acting faults ({sid})", sdir / "faults_acting.md"))
                cap = write_brief(
                    "critic_acting.md",
                    "\n\n".join(
                        [
                            f"# Critic of acting and staging — {job_id}",
                            briefs_md["common"],
                            "## Critic rules",
                            briefs_md["critics_shared"],
                            "## Role",
                            briefs_md["critic_acting"],
                            _format_paths_section("Files", ca_inputs),
                            _format_paths_section("Outputs", ca_outputs),
                        ]
                    ),
                )
                helper_brief_paths.append(("Critic (acting and staging)", cap))

            # Silent viewer brief: NO common part, NO CRAFT.md, NO FORMAT.md, NO facts, NO sheets!
            sv_sections = [
                "# Silent viewer",
                briefs_md["silent_viewer"],
            ]
            for idx, rec in enumerate(scene_records, start=1):
                sid, sdir = rec["scene_id"], rec["scene_dir"]
                vkey = build_viewer_choices(job_id, sid, rec["facts"], scenes_root)
                vkey_path = sdir / "viewer_key.json"
                vkey_path.write_text(json.dumps(vkey, ensure_ascii=False, indent=2) + "\n", "utf8")
                viewer_keys.append(vkey_path)

                if len(scene_records) > 1:
                    sv_sections.append(f"## Scene {idx}")
                sv_sections.append(f"Silent script to read: `{sdir / 'silent.txt'}`")
                desc_lines = ["## Four descriptions (one fits Person A)", ""]
                for num in ("1", "2", "3", "4"):
                    desc_lines.append(f"{num}. {vkey['choices'][num]}")
                sv_sections.append("\n".join(desc_lines))
                sv_sections.append(f"Write your JSON answer to: `{sdir / 'viewer.json'}`")

            svp = write_brief("silent_viewer.md", "\n\n".join(sv_sections))
            helper_brief_paths.append(("Silent viewer", svp))

    # Leader brief (written last so it lists every generated helper brief path).
    team_label = "important" if is_important else team
    if is_pass1:
        team_notes = {
            "important": (
                "**Team mode:** `pass1:important` (**Pass 1 — STOP cleanly after Step 5!** "
                "3 rotating directors, Body then Face+Camera specialists, `join.py` + `check_scene.py` + `show_scene.py` normal & `--silent`, "
                "self-fix all faults and avoidable warnings; **DO NOT run table readings, pitch expansion, Step 6 Critics, Silent Viewer, or Step 7–8 QA** — those run in Pass 2)."
            ),
            "full": (
                "**Team mode:** `pass1:full` (**Pass 1 — STOP cleanly after Step 5!** "
                "2 rotating directors, 1 combined specialist (`specialist.md`) for body+face+camera, `join.py` + `check_scene.py` + `show_scene.py` normal & `--silent`, "
                "self-fix all faults and avoidable warnings; **DO NOT run Step 6 Critics, Silent Viewer, or Step 7–8 QA** — those run in Pass 2)."
            ),
        }[team_label]
    else:
        team_notes = {
            "important": (
                "**Team mode:** `important` (full team + table reading + all 5 directors A–E + "
                "two best pitches expand to full treatments before you choose + second round of critics after repairs; "
                "use `thought_level: xhigh` for yourself)."
            ),
            "full": "**Team mode:** `full` (3 directors, 3 specialists: body then face+camera, 2 critics + silent viewer).",
            "middle": "**Team mode:** `middle` (2 directors, 1 specialist for all three parts, 1 combined critic + silent viewer).",
            "small": "**Team mode:** `small` (Director of small scenes, then Critic of small scenes; no silent viewer).",
        }[team_label]

    leader_inputs: list[tuple[str, Path | str]] = [
        ("CRAFT.md", craft_path),
        ("FORMAT.md", format_path),
        ("BRIEFS.md", briefs_spec_path),
        ("Scene schema", schema_path),
        ("Scene example", example_path),
        ("Catalogue", cat_path),
        ("Listening report", heard_json),
        ("Film", listen_mp4),
        ("Timestamps", listen_json),
        ("Numbered words", words_json),
        ("Earlier scenes", before_path),
    ]
    if overused_path:
        leader_inputs.append(("Overused movements", overused_path))
    leader_inputs.extend(sheet_items)
    for rec in scene_records:
        leader_inputs.append((f"Facts ({rec['scene_id']})", rec["facts_path"]))

    leader_outputs: list[tuple[str, Path | str]] = [("Job log", log_md)]
    for rec in scene_records:
        sid, sdir = rec["scene_id"], rec["scene_dir"]
        leader_outputs.append((f"Treatment ({sid})", sdir / "treatment.md"))
        leader_outputs.append((f"Joined scene ({sid})", sdir / "scene.json"))
        if is_pass1:
            leader_outputs.extend(
                [
                    (f"Printed scene ({sid})", sdir / "printed.txt"),
                    (f"Silent script ({sid})", sdir / "silent.txt"),
                ]
            )
        elif team != "small" or is_important:
            leader_outputs.extend(
                [
                    (f"Printed scene ({sid})", sdir / "printed.txt"),
                    (f"Silent script ({sid})", sdir / "silent.txt"),
                    (f"Viewer answers ({sid})", sdir / "viewer.json"),
                    (f"Refused faults ({sid})", sdir / "refused.md"),
                ]
            )

    places_cmds = [
        f"`{python_bin} {tools_dir / 'places.py'} {db_path} take {job_id} <N>` (before each step; use N = active agents in that step)",
        f"`{python_bin} {tools_dir / 'places.py'} {db_path} give {job_id}` (at the very end of the job)",
    ]
    scene_cmds: list[str] = []
    for rec in scene_records:
        sid, sdir = rec["scene_id"], rec["scene_dir"]
        scene_cmds.extend(
            [
                f"### {sid}",
                f"- Join: `{python_bin} {tools_dir / 'join.py'} {rec['facts_path']} {sdir / 'body.json'} {sdir / 'face.json'} {sdir / 'camera.json'} {sdir / 'scene.json'} --catalogue {cat_path}`",
                f"- Check: `{python_bin} {tools_dir / 'check_scene.py'} {sdir / 'scene.json'} {rec['facts_path']} {cat_path}`",
                f"- Print: `{python_bin} {tools_dir / 'show_scene.py'} {sdir / 'scene.json'} {rec['facts_path']} {cat_path} > {sdir / 'printed.txt'}`",
                f"- Silent: `{python_bin} {tools_dir / 'show_scene.py'} {sdir / 'scene.json'} {rec['facts_path']} {cat_path} --silent > {sdir / 'silent.txt'}`",
            ]
        )

    leader_content = "\n\n".join(
        [
            f"# Scene leader brief — {job_id}",
            team_notes,
            briefs_md["common"],
            "## Role",
            briefs_md["leader"],
            _format_paths_section("Files to read", leader_inputs),
            _format_paths_section("Helper briefs (pass ONLY the file path to each helper)", helper_brief_paths),
            _format_paths_section("Job outputs", leader_outputs),
            "## Places commands\n\n" + "\n".join(f"- {c}" for c in places_cmds),
            "## Scene pipeline commands\n\n" + "\n".join(scene_cmds),
        ]
    )
    leader_path = write_brief("leader.md", leader_content)

    return {
        "job_id": job_id,
        "team": team,
        "important": is_important,
        "mode": mode,
        "tasks": assigned_tasks,
        "before_md": str(before_path),
        "leader_md": str(leader_path),
        "briefs": [str(p) for p in written],
        "viewer_keys": [str(p) for p in viewer_keys],
    }


def generate_qa_briefs(
    job_id: str,
    target_tier: int,
    scenes_root: Path,
    tools_dir: Path,
    python_bin: str,
    manifest_path: Path | None = None,
    state_db: Path | None = None,
) -> dict:
    """Generate Pass-2 QA upgrade briefs (Critics + Silent Viewer + QA Leader) into jobs/<job>/briefs_qa/."""
    if target_tier not in (1, 2, 3):
        raise ValueError(f"target_tier must be 1, 2, or 3, got {target_tier!r}")
    briefs_md = parse_briefs_md(tools_dir / "BRIEFS.md")
    db_path = state_db if state_db is not None else (scenes_root / "state.db")
    db_for_lookup = db_path if db_path.is_file() else state_db
    info = _load_job_info(job_id, scenes_root, manifest_path, db_for_lookup, False)
    game = info["game"]
    module = info["module"]

    job_dir = scenes_root / "jobs" / job_id
    briefs_dir = job_dir / "briefs_qa"
    briefs_dir.mkdir(parents=True, exist_ok=True)

    scene_records: list[dict] = []
    all_cast_order: list[str] = []
    for entry in info["scenes"]:
        sid = entry["scene"]
        fpath, _ = state_mod._resolve_facts_path(scenes_root, job_dir, game, module, entry)
        if fpath is None or not fpath.is_file():
            raise FileNotFoundError(f"missing facts.json for scene {sid!r} in job {job_id!r}")
        facts = json.loads(fpath.read_text("utf8"))
        meta = facts.get("meta", {})
        game = game or meta.get("game", "")
        if module == "global" and meta.get("module"):
            module = meta["module"]
        for who in facts.get("cast", {}):
            if who not in all_cast_order:
                all_cast_order.append(who)
        sdir = job_dir / sid
        sdir.mkdir(parents=True, exist_ok=True)
        scene_records.append({"scene_id": sid, "scene_dir": sdir, "facts_path": fpath, "facts": facts})

    for ch in info["characters"]:
        if ch not in all_cast_order:
            all_cast_order.append(ch)
    sheets = state_mod.discover_sheets(scenes_root, game, module, all_cast_order)
    sheet_items = _format_sheet_bullets(sheets)

    cat_path = scenes_root / "catalogue.json"
    if not cat_path.is_file():
        cat_path = tools_dir / "catalogue.start.json"

    craft_path = tools_dir / "CRAFT.md"
    format_path = tools_dir / "FORMAT.md"
    briefs_spec_path = tools_dir / "BRIEFS.md"
    heard_json = job_dir / "heard.json"
    listen_mp4 = job_dir / "listen.mp4"
    listen_json = job_dir / "listen.json"
    log_md = job_dir / "log.md"

    written: list[Path] = []
    helper_brief_paths: list[tuple[str, Path]] = []
    viewer_keys: list[Path] = []

    def write_brief(filename: str, content: str) -> Path:
        p = briefs_dir / filename
        p.write_text(content.rstrip() + "\n", "utf8")
        written.append(p)
        return p

    if target_tier == 1:
        cb_inputs: list[tuple[str, Path | str]] = [
            ("CRAFT.md", craft_path),
            ("FORMAT.md (chapter 6)", format_path),
            ("BRIEFS.md (both critics)", briefs_spec_path),
            ("Listening report", heard_json),
        ]
        if listen_mp4.is_file():
            cb_inputs.append(("Film", listen_mp4))
        if listen_json.is_file():
            cb_inputs.append(("Timestamps", listen_json))
        cb_inputs.extend(sheet_items)
        cb_outputs: list[tuple[str, Path | str]] = []
        for rec in scene_records:
            sid, sdir = rec["scene_id"], rec["scene_dir"]
            cb_inputs.extend(
                [
                    (f"Facts ({sid})", rec["facts_path"]),
                    (f"Printed scene ({sid})", sdir / "printed.txt"),
                    (f"Joined scene ({sid})", sdir / "scene.json"),
                ]
            )
            cb_outputs.append((f"Faults ({sid})", sdir / "faults_both.md"))
        cbp = write_brief(
            "critic_both.md",
            "\n\n".join(
                [
                    f"# Critic (voice, notes, acting, staging) — {job_id}",
                    briefs_md["common"],
                    "## Critic rules",
                    briefs_md["critics_shared"],
                    "## Role",
                    briefs_md["critic_both"],
                    _format_paths_section("Files", cb_inputs),
                    _format_paths_section("Outputs", cb_outputs),
                ]
            ),
        )
        helper_brief_paths.append(("Critic (both)", cbp))
    else:
        cv_inputs: list[tuple[str, Path | str]] = [
            ("CRAFT.md", craft_path),
            ("FORMAT.md (chapter 6)", format_path),
            ("Listening report", heard_json),
        ]
        if listen_mp4.is_file():
            cv_inputs.append(("Film", listen_mp4))
        if listen_json.is_file():
            cv_inputs.append(("Timestamps", listen_json))
        cv_inputs.extend(sheet_items)
        cv_outputs: list[tuple[str, Path | str]] = []
        for rec in scene_records:
            sid, sdir = rec["scene_id"], rec["scene_dir"]
            cv_inputs.extend(
                [
                    (f"Facts ({sid})", rec["facts_path"]),
                    (f"Printed scene ({sid})", sdir / "printed.txt"),
                    (f"Joined scene ({sid})", sdir / "scene.json"),
                ]
            )
            cv_outputs.append((f"Voice faults ({sid})", sdir / "faults_voice.md"))
        cvp = write_brief(
            "critic_voice.md",
            "\n\n".join(
                [
                    f"# Critic of voice and notes — {job_id}",
                    briefs_md["common"],
                    "## Critic rules",
                    briefs_md["critics_shared"],
                    "## Role",
                    briefs_md["critic_voice"],
                    _format_paths_section("Files", cv_inputs),
                    _format_paths_section("Outputs", cv_outputs),
                ]
            ),
        )
        helper_brief_paths.append(("Critic (voice and notes)", cvp))

        ca_inputs: list[tuple[str, Path | str]] = [
            ("CRAFT.md", craft_path),
            ("FORMAT.md (chapter 6)", format_path),
        ]
        ca_inputs.extend(sheet_items)
        ca_outputs: list[tuple[str, Path | str]] = []
        for rec in scene_records:
            sid, sdir = rec["scene_id"], rec["scene_dir"]
            ca_inputs.extend(
                [
                    (f"Facts ({sid})", rec["facts_path"]),
                    (f"Printed scene ({sid})", sdir / "printed.txt"),
                    (f"Joined scene ({sid})", sdir / "scene.json"),
                ]
            )
            ca_outputs.append((f"Acting faults ({sid})", sdir / "faults_acting.md"))
        cap = write_brief(
            "critic_acting.md",
            "\n\n".join(
                [
                    f"# Critic of acting and staging — {job_id}",
                    briefs_md["common"],
                    "## Critic rules",
                    briefs_md["critics_shared"],
                    "## Role",
                    briefs_md["critic_acting"],
                    _format_paths_section("Files", ca_inputs),
                    _format_paths_section("Outputs", ca_outputs),
                ]
            ),
        )
        helper_brief_paths.append(("Critic (acting and staging)", cap))

    sv_sections = ["# Silent viewer", briefs_md["silent_viewer"]]
    for idx, rec in enumerate(scene_records, start=1):
        sid, sdir = rec["scene_id"], rec["scene_dir"]
        vkey = build_viewer_choices(job_id, sid, rec["facts"], scenes_root)
        vkey_path = sdir / "viewer_key.json"
        vkey_path.write_text(json.dumps(vkey, ensure_ascii=False, indent=2) + "\n", "utf8")
        viewer_keys.append(vkey_path)
        if len(scene_records) > 1:
            sv_sections.append(f"## Scene {idx}")
        sv_sections.append(f"Silent script to read: `{sdir / 'silent.txt'}`")
        desc_lines = ["## Four descriptions (one fits Person A)", ""]
        for num in ("1", "2", "3", "4"):
            desc_lines.append(f"{num}. {vkey['choices'][num]}")
        sv_sections.append("\n".join(desc_lines))
        sv_sections.append(f"Write your JSON answer to: `{sdir / 'viewer.json'}`")
    svp = write_brief("silent_viewer.md", "\n\n".join(sv_sections))
    helper_brief_paths.append(("Silent viewer", svp))

    qa_inputs: list[tuple[str, Path | str]] = [
        ("CRAFT.md", craft_path),
        ("FORMAT.md", format_path),
        ("Catalogue", cat_path),
        ("Listening report", heard_json),
    ]
    if listen_mp4.is_file():
        qa_inputs.append(("Film", listen_mp4))
    if listen_json.is_file():
        qa_inputs.append(("Timestamps", listen_json))
    qa_inputs.extend(sheet_items)
    qa_outputs: list[tuple[str, Path | str]] = [("Job log", log_md)]
    scene_cmds: list[str] = []
    for rec in scene_records:
        sid, sdir = rec["scene_id"], rec["scene_dir"]
        qa_inputs.extend(
            [
                (f"Facts ({sid})", rec["facts_path"]),
                (f"Body ({sid})", sdir / "body.json"),
                (f"Face ({sid})", sdir / "face.json"),
                (f"Camera ({sid})", sdir / "camera.json"),
                (f"Scene ({sid})", sdir / "scene.json"),
                (f"Printed ({sid})", sdir / "printed.txt"),
                (f"Silent ({sid})", sdir / "silent.txt"),
            ]
        )
        qa_outputs.extend(
            [
                (f"Repaired scene ({sid})", sdir / "scene.json"),
                (f"Viewer answers ({sid})", sdir / "viewer.json"),
                (f"Refused faults ({sid})", sdir / "refused.md"),
            ]
        )
        scene_cmds.extend(
            [
                f"### {sid}",
                f"- Join: `{python_bin} {tools_dir / 'join.py'} {rec['facts_path']} {sdir / 'body.json'} {sdir / 'face.json'} {sdir / 'camera.json'} {sdir / 'scene.json'} --catalogue {cat_path}`",
                f"- Check: `{python_bin} {tools_dir / 'check_scene.py'} {sdir / 'scene.json'} {rec['facts_path']} {cat_path}`",
                f"- Print: `{python_bin} {tools_dir / 'show_scene.py'} {sdir / 'scene.json'} {rec['facts_path']} {cat_path} > {sdir / 'printed.txt'}`",
                f"- Silent: `{python_bin} {tools_dir / 'show_scene.py'} {sdir / 'scene.json'} {rec['facts_path']} {cat_path} --silent > {sdir / 'silent.txt'}`",
            ]
        )

    places_cmds = [
        f"`{python_bin} {tools_dir / 'places.py'} {db_path} take {job_id} <N>`",
        f"`{python_bin} {tools_dir / 'places.py'} {db_path} give {job_id}`",
    ]
    tier_note = {
        1: "**Pass 2 QA target:** `qa_tier = 1` (1 combined Critic + Silent Viewer + Repairs).",
        2: "**Pass 2 QA target:** `qa_tier = 2` (2 Critics: voice & acting + Silent Viewer + Repairs).",
        3: "**Pass 2 QA target:** `qa_tier = 3` (Gold: Round 1 Critics + Silent Viewer + Repairs -> archive `*_r1.*` -> Round 2 Critics + Silent Viewer + final Repairs).",
    }[target_tier]

    leader_path = write_brief(
        "leader.md",
        "\n\n".join(
            [
                f"# Pass 2 QA leader brief — {job_id}",
                tier_note,
                briefs_md["common"],
                "## Role",
                briefs_md["qa_leader"],
                _format_paths_section("Files to read", qa_inputs),
                _format_paths_section("Helper briefs", helper_brief_paths),
                _format_paths_section("Outputs", qa_outputs),
                "## Places commands\n\n" + "\n".join(f"- {c}" for c in places_cmds),
                "## Scene pipeline commands\n\n" + "\n".join(scene_cmds),
            ]
        ),
    )
    return {
        "job_id": job_id,
        "target_tier": target_tier,
        "leader_md": str(leader_path),
        "briefs": [str(p) for p in written],
        "viewer_keys": [str(p) for p in viewer_keys],
    }


def generate_sheet_brief(
    kind: str,
    target: str,
    scenes_root: Path,
    tools_dir: Path,
    out_path: Path,
    extra: list[str] | None = None,
) -> Path:
    """Write a Step 3 sheet brief (story, place, character, sheet_critic, pair)."""
    briefs_md = parse_briefs_md(tools_dir / "BRIEFS.md")
    if kind not in ("story", "place", "character", "sheet_critic", "pair"):
        raise ValueError(f"unsupported sheet kind: {kind!r}")

    craft_path = tools_dir / "CRAFT.md"
    format_path = tools_dir / "FORMAT.md"
    schema_path = tools_dir / "scene.schema.json"

    files: list[tuple[str, Path | str]] = [("CRAFT.md", craft_path), ("FORMAT.md", format_path)]
    outputs: list[tuple[str, Path | str]] = []

    if kind == "story":
        facts_dir = scenes_root / "facts" / target
        if facts_dir.exists():
            files.append((f"Game facts ({target})", facts_dir))
        outputs.append((f"Story sheet ({target})", scenes_root / "sheets" / "story" / f"{target}.md"))
    elif kind == "place":
        parts = target.split("/", 1)
        if len(parts) == 2:
            g, mod = parts
            place_json = scenes_root / "facts" / g / mod / "place.json"
            area_dir = scenes_root / "facts" / g / mod
            sheet_dst = scenes_root / "sheets" / "places" / g / f"{mod}.md"
        else:
            mod = target
            place_json = None
            area_dir = None
            for cand in sorted((scenes_root / "facts").glob(f"*/{mod}/place.json")):
                place_json = cand
                area_dir = cand.parent
                break
            sheet_dst = scenes_root / "sheets" / "places" / f"{mod}.md"
        if place_json and place_json.is_file():
            files.append(("Area place.json", place_json))
        if area_dir and area_dir.is_dir():
            files.append(("Area facts folder", area_dir))
        outputs.append((f"Place sheet ({target})", sheet_dst))
    elif kind == "character":
        files.append(("Scene schema (for limits names)", schema_path))
        notes_file = scenes_root / "notes" / f"{target}.jsonl"
        if notes_file.is_file():
            files.append((f"Writer notes ({target})", notes_file))
        outputs.append((f"Character sheet ({target})", scenes_root / "sheets" / "characters" / f"{target}.md"))
    elif kind == "sheet_critic":
        notes_file = scenes_root / "notes" / f"{target}.jsonl"
        if notes_file.is_file():
            files.append((f"Writer notes ({target})", notes_file))
        for cand in (
            scenes_root / "sheets" / "characters" / f"{target}.md",
            scenes_root / "sheets" / "characters" / "tsl" / f"{target}.md",
            scenes_root / "sheets" / "characters" / "k1" / f"{target}.md",
        ):
            if cand.is_file():
                files.append((f"Character sheet under review ({target})", cand))
                break
        outputs.append(("Fault list", scenes_root / "sheets" / "characters" / f"{target}.critic.md"))
    elif kind == "pair":
        for sep in ("_", "-"):
            if sep in target:
                a, b = target.split(sep, 1)
                for slug in (a, b):
                    for cand in (
                        scenes_root / "sheets" / "characters" / f"{slug}.md",
                        scenes_root / "sheets" / "characters" / "tsl" / f"{slug}.md",
                        scenes_root / "sheets" / "characters" / "k1" / f"{slug}.md",
                    ):
                        if cand.is_file():
                            files.append((f"Character sheet ({slug})", cand))
                            break
                break
        outputs.append((f"Pair sheet ({target})", scenes_root / "sheets" / "pairs" / f"{target}.md"))

    sections = [
        f"# Sheet brief ({kind}) — {target}",
        briefs_md["common"],
        "## Role",
        briefs_md[kind],
        _format_paths_section("Files", files),
        _format_paths_section("Expected output", outputs),
    ]
    if extra:
        extra_lines = ["## Additional inputs and instructions", ""] + [f"- {item}" for item in extra]
        sections.append("\n".join(extra_lines))

    out_path.parent.mkdir(parents=True, exist_ok=True)
    out_path.write_text("\n\n".join(sections).rstrip() + "\n", "utf8")
    return out_path


def generate_listening_leader_brief(
    jobs: list[str],
    name: str,
    scenes_root: Path,
    tools_dir: Path,
    python_bin: str,
    out_path: Path,
    state_db: Path | None = None,
) -> Path:
    """Write a Listening leader brief managing a batch of listener jobs."""
    briefs_md = parse_briefs_md(tools_dir / "BRIEFS.md")
    db_path = state_db if state_db is not None else (scenes_root / "state.db")

    job_lines = ["## Jobs to hear", ""]
    for jid in jobs:
        jdir = scenes_root / "jobs" / jid
        job_lines.append(
            f"- **{jid}**: brief `{jdir / 'briefs' / 'listener.md'}` | "
            f"film `{jdir / 'listen.mp4'}` | timestamps `{jdir / 'listen.json'}` | "
            f"words `{jdir / 'words.json'}` | output `{jdir / 'heard.json'}`"
        )

    places_lines = [
        "## Places commands",
        "",
        f"- Take 4 places: `{python_bin} {tools_dir / 'places.py'} {db_path} take {name} 4`",
        f"- Give places back: `{python_bin} {tools_dir / 'places.py'} {db_path} give {name}`",
    ]

    content = "\n\n".join(
        [
            f"# Listening leader brief — {name}",
            briefs_md["common"],
            "## Role",
            briefs_md["listening_leader"],
            f"Use `{name}` as your places name in `places.py`.",
            "\n".join(places_lines),
            "\n".join(job_lines),
        ]
    )
    out_path.parent.mkdir(parents=True, exist_ok=True)
    out_path.write_text(content.rstrip() + "\n", "utf8")
    return out_path


def generate_librarian_brief(
    proposals_path: Path,
    catalogue_path: Path,
    out_path: Path,
    tools_dir: Path,
    patch_out: Path | None = None,
) -> Path:
    """Write a Librarian brief comparing proposed new movements against the catalogue."""
    briefs_md = parse_briefs_md(tools_dir / "BRIEFS.md")
    files: list[tuple[str, Path | str]] = [
        ("CRAFT.md (chapter 7)", tools_dir / "CRAFT.md"),
        ("FORMAT.md (chapter 7)", tools_dir / "FORMAT.md"),
        ("Proposed new movements", proposals_path),
        ("Current catalogue", catalogue_path),
    ]
    outputs: list[tuple[str, Path | str]] = [
        ("Patch JSON", patch_out if patch_out else proposals_path.with_name("catalogue_patch.json")),
    ]
    content = "\n\n".join(
        [
            "# Librarian brief",
            briefs_md["common"],
            "## Role",
            briefs_md["librarian"],
            _format_paths_section("Files", files),
            _format_paths_section("Output", outputs),
        ]
    )
    out_path.parent.mkdir(parents=True, exist_ok=True)
    out_path.write_text(content.rstrip() + "\n", "utf8")
    return out_path


def generate_audience_brief(
    pairs_path: Path,
    out_path: Path,
    tools_dir: Path,
    report_out: Path | None = None,
) -> Path:
    """Write an Audience brief comparing blind pairs of recent scenes vs pilot scenes."""
    briefs_md = parse_briefs_md(tools_dir / "BRIEFS.md")
    files: list[tuple[str, Path | str]] = [
        ("Scene pairs to compare", pairs_path),
    ]
    outputs: list[tuple[str, Path | str]] = [
        ("Audience report", report_out if report_out else pairs_path.with_name("audience_report.md")),
    ]
    content = "\n\n".join(
        [
            "# Audience brief",
            briefs_md["common"],
            "## Role",
            briefs_md["audience"],
            _format_paths_section("Files", files),
            _format_paths_section("Output", outputs),
        ]
    )
    out_path.parent.mkdir(parents=True, exist_ok=True)
    out_path.write_text(content.rstrip() + "\n", "utf8")
    return out_path


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(
        prog="brief.py",
        description=__doc__,
        formatter_class=argparse.RawDescriptionHelpFormatter,
    )
    sub = parser.add_subparsers(dest="cmd", required=True)

    p_job = sub.add_parser("job", help="Generate before.md and all role briefs for a job")
    p_job.add_argument("job_id")
    p_job.add_argument("--scenes-root", type=Path, required=True)
    p_job.add_argument("--tools-dir", type=Path, required=True)
    p_job.add_argument("--python", dest="python_bin", required=True)
    p_job.add_argument("--manifest", type=Path, default=None)
    p_job.add_argument("--state-db", type=Path, default=None)
    p_job.add_argument("--overused", type=Path, default=None)
    p_job.add_argument("--important", action="store_true")
    p_job.add_argument("--mode", choices=("legacy", "pass1"), default="legacy")

    p_qa = sub.add_parser("qa", help="Generate Pass-2 QA upgrade briefs for an existing finished job")
    p_qa.add_argument("job_id")
    p_qa.add_argument("--target-tier", type=int, choices=(1, 2, 3), required=True)
    p_qa.add_argument("--scenes-root", type=Path, required=True)
    p_qa.add_argument("--tools-dir", type=Path, required=True)
    p_qa.add_argument("--python", dest="python_bin", required=True)
    p_qa.add_argument("--manifest", type=Path, default=None)
    p_qa.add_argument("--state-db", type=Path, default=None)

    p_sheet = sub.add_parser("sheet", help="Generate a Step 3 sheet brief")
    p_sheet.add_argument("--kind", choices=("story", "place", "character", "sheet_critic", "pair"), required=True)
    p_sheet.add_argument("--target", required=True)
    p_sheet.add_argument("--scenes-root", type=Path, required=True)
    p_sheet.add_argument("--tools-dir", type=Path, required=True)
    p_sheet.add_argument("--out", type=Path, required=True)
    p_sheet.add_argument("--extra", nargs="+", action="extend", default=[])

    p_ll = sub.add_parser("listening-leader", help="Generate a Listening leader brief")
    p_ll.add_argument("--jobs", required=True, help="Comma-separated list of job IDs")
    p_ll.add_argument("--name", required=True)
    p_ll.add_argument("--scenes-root", type=Path, required=True)
    p_ll.add_argument("--tools-dir", type=Path, required=True)
    p_ll.add_argument("--python", dest="python_bin", required=True)
    p_ll.add_argument("--out", type=Path, required=True)
    p_ll.add_argument("--state-db", type=Path, default=None)

    p_lib = sub.add_parser("librarian", help="Generate a Librarian brief")
    p_lib.add_argument("--proposals", type=Path, required=True)
    p_lib.add_argument("--catalogue", type=Path, required=True)
    p_lib.add_argument("--out", type=Path, required=True)
    p_lib.add_argument("--tools-dir", type=Path, required=True)
    p_lib.add_argument("--patch-out", type=Path, default=None)

    p_aud = sub.add_parser("audience", help="Generate an Audience brief")
    p_aud.add_argument("--pairs", type=Path, required=True)
    p_aud.add_argument("--out", type=Path, required=True)
    p_aud.add_argument("--tools-dir", type=Path, required=True)
    p_aud.add_argument("--report-out", type=Path, default=None)

    return parser


def main(argv: list[str] | None = None) -> int:
    parser = build_parser()
    args = parser.parse_args(argv)
    try:
        if args.cmd == "job":
            res = generate_job_briefs(
                job_id=args.job_id,
                scenes_root=args.scenes_root,
                tools_dir=args.tools_dir,
                python_bin=args.python_bin,
                manifest_path=args.manifest,
                state_db=args.state_db,
                overused_path=args.overused,
                important=args.important,
                mode=args.mode,
            )
            print(
                f"briefs written for {res['job_id']} (mode={res['mode']}, team={'important' if res['important'] else res['team']}, "
                f"tasks={','.join(res['tasks']) or 'none'}): {len(res['briefs'])} files -> {res['leader_md']}"
            )
            return 0

        if args.cmd == "qa":
            res = generate_qa_briefs(
                job_id=args.job_id,
                target_tier=args.target_tier,
                scenes_root=args.scenes_root,
                tools_dir=args.tools_dir,
                python_bin=args.python_bin,
                manifest_path=args.manifest,
                state_db=args.state_db,
            )
            print(f"qa briefs written for {res['job_id']} (target_tier={res['target_tier']}): {len(res['briefs'])} files -> {res['leader_md']}")
            return 0

        if args.cmd == "sheet":
            out = generate_sheet_brief(
                kind=args.kind,
                target=args.target,
                scenes_root=args.scenes_root,
                tools_dir=args.tools_dir,
                out_path=args.out,
                extra=args.extra,
            )
            print(f"wrote {out}")
            return 0

        if args.cmd == "listening-leader":
            job_ids = [j.strip() for j in args.jobs.split(",") if j.strip()]
            out = generate_listening_leader_brief(
                jobs=job_ids,
                name=args.name,
                scenes_root=args.scenes_root,
                tools_dir=args.tools_dir,
                python_bin=args.python_bin,
                out_path=args.out,
                state_db=args.state_db,
            )
            print(f"wrote {out}")
            return 0

        if args.cmd == "librarian":
            out = generate_librarian_brief(
                proposals_path=args.proposals,
                catalogue_path=args.catalogue,
                out_path=args.out,
                tools_dir=args.tools_dir,
                patch_out=args.patch_out,
            )
            print(f"wrote {out}")
            return 0

        if args.cmd == "audience":
            out = generate_audience_brief(
                pairs_path=args.pairs,
                out_path=args.out,
                tools_dir=args.tools_dir,
                report_out=args.report_out,
            )
            print(f"wrote {out}")
            return 0

        return 1
    except (ValueError, KeyError, FileNotFoundError) as exc:
        print(f"error: {exc}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    sys.exit(main())
