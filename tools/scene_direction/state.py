"""SQLite job state, scheduling, verification, and staleness tracking for scene direction.

    python state.py state.db init <jobs_manifest.json>
    python state.py state.db next <N> [--game tsl|k1] [--ignore-heard] [--scenes-root DIR] [--json]
    python state.py state.db start <job_id> <child_id>
    python state.py state.db step <job_id> [<step_name>] [--from-log PATH | --scenes-root DIR]
    python state.py state.db heard <job_id> <pending|running|done|failed>
    python state.py state.db finish <job_id> --scenes-root DIR [--catalogue PATH] [--qa-tier 0|1|2|3] [--copied-from SRC]
    python state.py state.db fail <job_id> --kind provider|work --reason TEXT
    python state.py state.db stale --scenes-root DIR [--json]
    python state.py state.db summary [--scenes-root DIR] [--json]
    python state.py state.db qa-summary [--scenes-root DIR] [--out PATH] [--json]
    python state.py state.db next-qa <N> [--max-tier 0|1|2] [--important-only] [--team full|middle|small] [--game tsl|k1] [--scenes-root DIR] [--json]
    python state.py state.db set-qa <job_id> <tier> [--notes TEXT]

Shares state.db in WAL mode (timeout=60) with places.py without disturbing the places, queue, or place_cap tables.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import re
import shutil
import sqlite3
import sys
import time
from contextlib import contextmanager
from pathlib import Path

import check_scene
import places

DEFAULT_DB = Path.home() / "kjk-scenes" / "state.db"
DEFAULT_CATALOGUE = Path(__file__).with_name("catalogue.start.json")
SUBCOMMANDS = ("init", "next", "start", "step", "heard", "finish", "fail", "stale", "summary", "qa-summary", "next-qa", "set-qa")

VALID_STATES = ("waiting", "ready", "running", "done", "failed")
VALID_TEAMS = ("full", "middle", "small")
VALID_HEARD_STATES = ("pending", "running", "done", "failed")
VALID_QA_TIERS = (0, 1, 2, 3)

FULL_SCENE_FILES = (
    "body.json",
    "face.json",
    "camera.json",
    "scene.json",
    "printed.txt",
    "silent.txt",
    "viewer.json",
    "refused.md",
)
PASS1_SCENE_FILES = (
    "body.json",
    "face.json",
    "camera.json",
    "scene.json",
    "printed.txt",
    "silent.txt",
)
SMALL_SCENE_FILES = (
    "body.json",
    "face.json",
    "camera.json",
    "scene.json",
)
NON_EMPTY_FILES = {"printed.txt", "silent.txt"}
JSON_FILES = {"body.json", "face.json", "camera.json", "scene.json", "viewer.json"}

SCHEMA_SQL = """
create table if not exists jobs (
    job_id text primary key,
    game text not null,
    module text not null,
    scenes_json text not null,
    state text not null default 'waiting' check (state in ('waiting', 'ready', 'running', 'done', 'failed')),
    team text not null default 'middle' check (team in ('full', 'middle', 'small')),
    important integer not null default 0,
    order_index integer not null default 0,
    characters_json text not null default '[]',
    depends_on_json text not null default '[]',
    step text,
    child_id text,
    started_at real,
    finished_at real,
    inputs_digest text,
    tries integer not null default 0,
    heard_state text not null default 'pending' check (heard_state in ('pending', 'running', 'done', 'failed')),
    last_error text,
    qa_tier integer not null default 0,
    qa_updated_at real,
    qa_notes text,
    copied_from text
);

create table if not exists scene_inputs (
    scene_key text primary key,
    job_id text not null,
    facts_path text not null,
    facts_digest text not null,
    sheet_paths_json text not null default '[]',
    sheet_digests_json text not null default '{}',
    updated_at real not null,
    warnings integer not null default 0,
    lowest_sure real,
    qa_tier integer not null default 0,
    copied_from text
);

create table if not exists meta_kv (
    key text primary key,
    value text not null
);
"""


def _migrate_schema(conn: sqlite3.Connection) -> None:
    """Idempotently add Option F QA-tracking columns to existing databases."""
    job_cols = {r[1] for r in conn.execute("pragma table_info(jobs)").fetchall()}
    for col, ddl in (
        ("qa_tier", "integer not null default 0"),
        ("qa_updated_at", "real"),
        ("qa_notes", "text"),
        ("copied_from", "text"),
    ):
        if col not in job_cols:
            conn.execute(f"alter table jobs add column {col} {ddl}")

    si_cols = {r[1] for r in conn.execute("pragma table_info(scene_inputs)").fetchall()}
    for col, ddl in (
        ("warnings", "integer not null default 0"),
        ("lowest_sure", "real"),
        ("qa_tier", "integer not null default 0"),
        ("copied_from", "text"),
    ):
        if col not in si_cols:
            conn.execute(f"alter table scene_inputs add column {col} {ddl}")


def opened(path: Path) -> sqlite3.Connection:
    """Open state.db in WAL mode (timeout=60), initializing both places and state tables."""
    path.parent.mkdir(parents=True, exist_ok=True)
    conn = places.opened(path)
    conn.row_factory = sqlite3.Row
    for stmt in SCHEMA_SQL.strip().split(";"):
        stmt = stmt.strip()
        if stmt:
            conn.execute(stmt)
    _migrate_schema(conn)
    return conn


@contextmanager
def transaction(conn: sqlite3.Connection):
    conn.execute("begin immediate")
    try:
        yield
        conn.execute("commit")
    except BaseException:
        conn.execute("rollback")
        raise


def sha256_file(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as fh:
        for chunk in iter(lambda: fh.read(65536), b""):
            h.update(chunk)
    return f"sha256:{h.hexdigest()}"


def get_meta(conn: sqlite3.Connection, key: str, default: str | None = None) -> str | None:
    row = conn.execute("select value from meta_kv where key = ?", (key,)).fetchone()
    return row["value"] if row else default


def set_meta(conn: sqlite3.Connection, key: str, value: str) -> None:
    conn.execute(
        "insert into meta_kv (key, value) values (?, ?) on conflict(key) do update set value = excluded.value",
        (key, value),
    )


def parse_scenes(scenes_json: str) -> list[dict]:
    """Normalize scenes_json entries (strings or dicts) into dicts with at least 'scene'."""
    raw = json.loads(scenes_json)
    out = []
    for item in raw:
        if isinstance(item, str):
            parts = item.split("/")
            if len(parts) == 2:
                out.append({"dlg": parts[0], "scene": parts[1]})
            else:
                out.append({"scene": parts[-1]})
        elif isinstance(item, dict):
            scene_id = item.get("scene") or item.get("id") or item.get("name")
            if not scene_id:
                raise ValueError(f"scene entry missing 'scene' key: {item!r}")
            entry = dict(item)
            entry["scene"] = scene_id
            out.append(entry)
        else:
            raise ValueError(f"unexpected scene entry: {item!r}")
    return out


def discover_sheets(scenes_root: Path, game: str, module: str, characters: list[str]) -> dict[str, list[Path]]:
    """Find all existing sheet files relevant to a scene or job without failing if any are missing."""
    sheets_dir = scenes_root / "sheets"
    found: dict[str, list[Path]] = {
        "story": [],
        "places": [],
        "characters": [],
        "pairs": [],
        "limits": [],
    }
    if not sheets_dir.exists():
        return found

    def add_unique(bucket: str, candidates: list[Path]) -> None:
        seen = {p.resolve() for p in found[bucket]}
        for p in candidates:
            if p.is_file():
                rp = p.resolve()
                if rp not in seen:
                    seen.add(rp)
                    found[bucket].append(p)

    add_unique(
        "story",
        [
            sheets_dir / "story" / f"{game}.md",
            sheets_dir / "story" / f"story_{game}.md",
            sheets_dir / "story" / f"timeline_{game}.md",
        ],
    )
    add_unique(
        "places",
        [
            sheets_dir / "places" / game / f"{module}.md",
            sheets_dir / "places" / f"{module}.md",
            sheets_dir / "places" / f"{game}_{module}.md",
        ],
    )

    non_player = []
    seen_chars: set[str] = set()
    for ch in characters:
        slug = ch.strip()
        if slug and slug.lower() != "player" and slug not in seen_chars:
            seen_chars.add(slug)
            non_player.append(slug)

    for ch in non_player:
        add_unique(
            "characters",
            [
                sheets_dir / "characters" / game / f"{ch}.md",
                sheets_dir / "characters" / f"{ch}.md",
            ],
        )

    pair_actors = list(non_player)
    if any(ch.lower() == "player" for ch in characters):
        pair_actors.append("player")
    for i, a in enumerate(pair_actors):
        for b in pair_actors[i + 1 :]:
            add_unique(
                "pairs",
                [
                    sheets_dir / "pairs" / game / f"{a}_{b}.md",
                    sheets_dir / "pairs" / game / f"{b}_{a}.md",
                    sheets_dir / "pairs" / f"{a}_{b}.md",
                    sheets_dir / "pairs" / f"{b}_{a}.md",
                    sheets_dir / "pairs" / f"{a}-{b}.md",
                    sheets_dir / "pairs" / f"{b}-{a}.md",
                ],
            )

    add_unique("limits", [sheets_dir / "limits.json"])
    return found


def all_sheet_paths(sheets: dict[str, list[Path]]) -> list[Path]:
    out: list[Path] = []
    for key in ("story", "places", "characters", "pairs", "limits"):
        out.extend(sheets.get(key, []))
    return out


def _deps_done(conn: sqlite3.Connection, depends_on: list[str], done_ids: set[str] | None = None) -> bool:
    if not depends_on:
        return True
    if done_ids is None:
        done_ids = {r["job_id"] for r in conn.execute("select job_id from jobs where state = 'done'")}
    return all(dep in done_ids for dep in depends_on)


def promote_waiting(conn: sqlite3.Connection) -> list[str]:
    """Promote waiting jobs whose dependencies and heard_state are both satisfied."""
    done_ids = {r["job_id"] for r in conn.execute("select job_id from jobs where state = 'done'")}
    promoted: list[str] = []
    rows = conn.execute("select job_id, depends_on_json, heard_state from jobs where state = 'waiting'").fetchall()
    for row in rows:
        if row["heard_state"] != "done":
            continue
        deps = json.loads(row["depends_on_json"])
        if _deps_done(conn, deps, done_ids):
            conn.execute("update jobs set state = 'ready' where job_id = ?", (row["job_id"],))
            promoted.append(row["job_id"])
    return promoted


def _normalize_manifest(data) -> list[dict]:
    if isinstance(data, list):
        return data
    if isinstance(data, dict) and isinstance(data.get("jobs"), list):
        return data["jobs"]
    raise ValueError("manifest must be a JSON list of jobs or an object with a 'jobs' list")


def init_jobs(conn: sqlite3.Connection, manifest_path: Path) -> dict[str, int]:
    """Load/update jobs from a manifest JSON, preserving existing done/running jobs."""
    entries = _normalize_manifest(json.loads(manifest_path.read_text("utf8")))
    voiced_map: dict[str, int] = json.loads(get_meta(conn, "voiced_lines_by_job", "{}") or "{}")
    inserted = 0
    updated = 0
    preserved = 0

    with transaction(conn):
        for idx, entry in enumerate(entries):
            job_id = entry.get("job_id") or entry.get("job") or entry.get("id")
            if not job_id:
                raise ValueError(f"manifest entry {idx} missing 'job_id'")
            game = entry.get("game", "")
            module = entry.get("module", "global")
            scenes = entry.get("scenes", [])
            team = entry.get("team", "middle")
            if team not in VALID_TEAMS:
                raise ValueError(f"job {job_id}: invalid team {team!r}")
            important = 1 if entry.get("important") else 0
            order_index = int(entry.get("order_index", idx))
            characters = entry.get("characters", [])
            depends_on = entry.get("depends_on", [])
            heard_state = entry.get("heard_state", "pending")
            if heard_state not in VALID_HEARD_STATES:
                raise ValueError(f"job {job_id}: invalid heard_state {heard_state!r}")

            if "voiced_lines" in entry and entry["voiced_lines"] is not None:
                voiced_map[job_id] = int(entry["voiced_lines"])
            else:
                scene_sum = sum(int(s["voiced_lines"]) for s in scenes if isinstance(s, dict) and "voiced_lines" in s)
                if scene_sum > 0 or any(isinstance(s, dict) and "voiced_lines" in s for s in scenes):
                    voiced_map[job_id] = scene_sum

            scenes_json = json.dumps(scenes, ensure_ascii=False)
            characters_json = json.dumps(characters, ensure_ascii=False)
            depends_on_json = json.dumps(depends_on, ensure_ascii=False)

            existing = conn.execute("select state, heard_state from jobs where job_id = ?", (job_id,)).fetchone()
            if existing is None:
                conn.execute(
                    """
                    insert into jobs (
                        job_id, game, module, scenes_json, state, team, important,
                        order_index, characters_json, depends_on_json, heard_state
                    ) values (?, ?, ?, ?, 'waiting', ?, ?, ?, ?, ?, ?)
                    """,
                    (
                        job_id,
                        game,
                        module,
                        scenes_json,
                        team,
                        important,
                        order_index,
                        characters_json,
                        depends_on_json,
                        heard_state,
                    ),
                )
                inserted += 1
            elif existing["state"] in ("done", "running"):
                preserved += 1
            else:
                conn.execute(
                    """
                    update jobs set
                        game = ?, module = ?, scenes_json = ?, team = ?,
                        important = ?, order_index = ?, characters_json = ?, depends_on_json = ?
                    where job_id = ?
                    """,
                    (
                        game,
                        module,
                        scenes_json,
                        team,
                        important,
                        order_index,
                        characters_json,
                        depends_on_json,
                        job_id,
                    ),
                )
                updated += 1

        set_meta(conn, "voiced_lines_by_job", json.dumps(voiced_map, ensure_ascii=False, sort_keys=True))
        promoted = promote_waiting(conn)

    return {"inserted": inserted, "updated": updated, "preserved": preserved, "promoted": len(promoted)}


def _build_char_positions(conn: sqlite3.Connection) -> dict[tuple[str, str], dict[str, int]]:
    """Map (game, character) -> {job_id: position_in_story_order} across all jobs."""
    rows = conn.execute(
        "select job_id, game, order_index, characters_json from jobs order by game, order_index, job_id"
    ).fetchall()
    by_char: dict[tuple[str, str], list[str]] = {}
    for row in rows:
        for ch in json.loads(row["characters_json"]):
            if not isinstance(ch, str) or not ch.strip() or ch.strip().lower() == "player":
                continue
            by_char.setdefault((row["game"], ch.strip()), []).append(row["job_id"])
    return {key: {jid: pos for pos, jid in enumerate(jids)} for key, jids in by_char.items()}


def select_next(
    conn: sqlite3.Connection,
    limit: int,
    game: str | None = None,
    ignore_heard: bool = False,
    scenes_root: Path | None = None,
) -> list[dict]:
    """Select up to `limit` ready jobs respecting dependencies, heard_state, and consecutive-character conflicts."""
    if limit <= 0:
        return []

    promote_waiting(conn)
    done_ids = {r["job_id"] for r in conn.execute("select job_id from jobs where state = 'done'")}
    running_rows = conn.execute("select job_id, game, characters_json from jobs where state = 'running'").fetchall()
    char_pos = _build_char_positions(conn)

    active: list[tuple[str, str, set[str]]] = [
        (
            r["job_id"],
            r["game"],
            {c.strip() for c in json.loads(r["characters_json"]) if isinstance(c, str) and c.strip().lower() != "player"},
        )
        for r in running_rows
    ]

    states_filter = ("ready", "waiting") if ignore_heard else ("ready",)
    placeholders = ",".join("?" for _ in states_filter)
    params: list = list(states_filter)
    query = f"select * from jobs where state in ({placeholders})"
    if game:
        query += " and game = ?"
        params.append(game)
    query += " order by order_index asc, job_id asc"

    selected: list[dict] = []
    for row in conn.execute(query, params).fetchall():
        if len(selected) >= limit:
            break
        if not ignore_heard and row["heard_state"] != "done":
            continue
        deps = json.loads(row["depends_on_json"])
        if not _deps_done(conn, deps, done_ids):
            continue

        cand_chars = {
            c.strip()
            for c in json.loads(row["characters_json"])
            if isinstance(c, str) and c.strip() and c.strip().lower() != "player"
        }
        cand_id = row["job_id"]
        cand_game = row["game"]

        conflict = False
        for act_id, act_game, act_chars in active:
            if act_game != cand_game:
                continue
            shared = cand_chars & act_chars
            for ch in shared:
                pos_map = char_pos.get((cand_game, ch), {})
                if cand_id in pos_map and act_id in pos_map and abs(pos_map[cand_id] - pos_map[act_id]) == 1:
                    conflict = True
                    break
            if conflict:
                break
        if conflict:
            continue

        brief_rel = Path("jobs") / cand_id / "briefs" / "leader.md"
        brief_path = str(scenes_root / brief_rel) if scenes_root else str(brief_rel)
        selected.append(
            {
                "job_id": cand_id,
                "game": cand_game,
                "module": row["module"],
                "team": row["team"],
                "important": bool(row["important"]),
                "order_index": row["order_index"],
                "brief": brief_path,
            }
        )
        active.append((cand_id, cand_game, cand_chars))

    return selected


def start_job(conn: sqlite3.Connection, job_id: str, child_id: str) -> None:
    with transaction(conn):
        row = conn.execute("select state from jobs where job_id = ?", (job_id,)).fetchone()
        if row is None:
            raise KeyError(f"unknown job_id: {job_id}")
        conn.execute(
            "update jobs set state = 'running', child_id = ?, started_at = ? where job_id = ?",
            (child_id, time.time(), job_id),
        )


def parse_step_from_log(log_text: str) -> str | None:
    """Extract the most recent step label from a job's log.md."""
    last_step: str | None = None
    for raw_line in log_text.splitlines():
        line = raw_line.strip()
        if not line or line.startswith("<!--"):
            continue
        heading = re.match(r"^#{1,6}\s+(.+)$", line)
        if heading:
            candidate = heading.group(1).strip()
            if not re.fullmatch(r"log|job\s+log", candidate, re.IGNORECASE):
                last_step = candidate
            continue
        step_match = re.search(r"\bstep\s*(\d+[a-z]?)(?:\s*[:\-–—]\s*([^|]+))?", line, re.IGNORECASE)
        if step_match:
            num = step_match.group(1)
            desc = (step_match.group(2) or "").strip()
            last_step = f"step {num}: {desc}" if desc else f"step {num}"
            continue
        bullet = re.match(r"^[-*]\s+(?:\d{1,2}:\d{2}(?::\d{2})?\s+)?(.+)$", line)
        if bullet:
            last_step = bullet.group(1).strip()
    return last_step


def update_step(conn: sqlite3.Connection, job_id: str, step_name: str) -> None:
    with transaction(conn):
        row = conn.execute("select 1 from jobs where job_id = ?", (job_id,)).fetchone()
        if row is None:
            raise KeyError(f"unknown job_id: {job_id}")
        conn.execute("update jobs set step = ? where job_id = ?", (step_name, job_id))


def update_heard(conn: sqlite3.Connection, job_id: str, status: str) -> list[str]:
    if status not in VALID_HEARD_STATES:
        raise ValueError(f"invalid heard status: {status!r}")
    with transaction(conn):
        row = conn.execute("select state from jobs where job_id = ?", (job_id,)).fetchone()
        if row is None:
            raise KeyError(f"unknown job_id: {job_id}")
        conn.execute("update jobs set heard_state = ? where job_id = ?", (status, job_id))
        if status != "done" and row["state"] == "ready":
            conn.execute("update jobs set state = 'waiting' where job_id = ?", (job_id,))
        return promote_waiting(conn)


def _resolve_facts_path(scenes_root: Path, job_dir: Path, game: str, module: str, scene_entry: dict) -> tuple[Path | None, Path | None]:
    """Return (job_facts_path, canonical_facts_path_if_exists)."""
    scene_id = scene_entry["scene"]
    job_facts = job_dir / scene_id / "facts.json"
    canonical: Path | None = None
    if scene_entry.get("facts_path"):
        p = Path(scene_entry["facts_path"])
        canonical = p if p.is_absolute() else (scenes_root / p)
        if not canonical.is_file():
            canonical = None
    if canonical is None and scene_entry.get("dlg"):
        cand = scenes_root / "facts" / game / module / scene_entry["dlg"] / f"{scene_id}.json"
        if cand.is_file():
            canonical = cand
    if canonical is None and job_facts.is_file():
        try:
            meta = json.loads(job_facts.read_text("utf8")).get("meta", {})
            dlg = meta.get("dlg")
            g = meta.get("game", game)
            m = meta.get("module", module)
            if dlg:
                cand = scenes_root / "facts" / g / m / dlg / f"{scene_id}.json"
                if cand.is_file():
                    canonical = cand
        except (OSError, json.JSONDecodeError):
            pass
    return (job_facts if job_facts.is_file() else canonical), canonical


def _scene_lowest_sure(scene_data: dict) -> float | None:
    vals = [
        float(ln["sure"])
        for ln in scene_data.get("lines", [])
        if isinstance(ln.get("sure"), (int, float))
    ]
    return min(vals) if vals else None


def finish_job(
    conn: sqlite3.Connection,
    job_id: str,
    scenes_root: Path,
    catalogue_path: Path | None = None,
    qa_tier: int | None = None,
    copied_from: str | None = None,
) -> dict:
    """Verify every required file and check_scene rule for a job, publish scenes, and mark done."""
    row = conn.execute("select * from jobs where job_id = ?", (job_id,)).fetchone()
    if row is None:
        raise KeyError(f"unknown job_id: {job_id}")
    if qa_tier is not None and qa_tier not in VALID_QA_TIERS:
        raise ValueError(f"invalid qa_tier: {qa_tier!r} (expected one of {VALID_QA_TIERS})")

    job_dir = scenes_root / "jobs" / job_id
    team = row["team"]
    is_important = bool(row["important"])
    scenes = parse_scenes(row["scenes_json"])
    if not scenes:
        raise ValueError(f"job {job_id} has no scenes")

    if catalogue_path is None:
        root_cat = scenes_root / "catalogue.json"
        catalogue_path = root_cat if root_cat.is_file() else DEFAULT_CATALOGUE
    if not catalogue_path.is_file():
        raise FileNotFoundError(f"catalogue not found: {catalogue_path}")
    catalogue = json.loads(catalogue_path.read_text("utf8"))

    errors: list[str] = []
    warnings_total = 0

    log_path = job_dir / "log.md"
    if copied_from is None:
        if not log_path.is_file() or not log_path.read_text("utf8").strip():
            errors.append(f"missing or empty job log: {log_path}")

    if copied_from is not None:
        required_files: tuple[str, ...] = ()
    elif qa_tier == 0:
        required_files = PASS1_SCENE_FILES
    elif qa_tier is not None:
        required_files = SMALL_SCENE_FILES if (team == "small" and not is_important and qa_tier == 1) else FULL_SCENE_FILES
    else:
        required_files = SMALL_SCENE_FILES if team == "small" else FULL_SCENE_FILES

    effective_qa_tier = qa_tier
    if effective_qa_tier is None:
        if copied_from is not None:
            effective_qa_tier = 0
        elif is_important:
            effective_qa_tier = 3
        elif team == "full":
            effective_qa_tier = 2
        else:
            effective_qa_tier = 1

    verified_scenes: list[dict] = []

    for scene_entry in scenes:
        scene_id = scene_entry["scene"]
        scene_dir = job_dir / scene_id

        facts_path, canonical_facts = _resolve_facts_path(scenes_root, job_dir, row["game"], row["module"], scene_entry)
        if facts_path is None or not facts_path.is_file():
            errors.append(f"{scene_id}: missing facts.json (looked in {scene_dir / 'facts.json'})")
            continue

        try:
            facts = json.loads(facts_path.read_text("utf8"))
        except json.JSONDecodeError as exc:
            errors.append(f"{scene_id}: invalid JSON in {facts_path}: {exc}")
            continue

        missing_or_bad = False
        for fname in required_files:
            fpath = scene_dir / fname
            if not fpath.is_file():
                errors.append(f"{scene_id}: missing required file {fname}")
                missing_or_bad = True
                continue
            if fname in NON_EMPTY_FILES and not fpath.read_text("utf8").strip():
                errors.append(f"{scene_id}: required file {fname} is empty")
                missing_or_bad = True
            elif fname in JSON_FILES:
                try:
                    json.loads(fpath.read_text("utf8"))
                except json.JSONDecodeError as exc:
                    errors.append(f"{scene_id}: invalid JSON in {fname}: {exc}")
                    missing_or_bad = True

        if missing_or_bad:
            continue

        meta = facts.get("meta", {})
        g = meta.get("game") or row["game"]
        m = meta.get("module") or row["module"]
        dlg = meta.get("dlg") or scene_entry.get("dlg") or scene_id
        s_name = meta.get("scene") or scene_id
        dst_scene = scenes_root / "direction" / g / m / dlg / f"{s_name}.json"

        scene_path = scene_dir / "scene.json"
        if copied_from is not None and not scene_path.is_file():
            scene_path = dst_scene
        if not scene_path.is_file():
            errors.append(f"{scene_id}: missing scene.json (looked in {scene_path})")
            continue
        try:
            scene_data = json.loads(scene_path.read_text("utf8"))
        except json.JSONDecodeError as exc:
            errors.append(f"{scene_id}: invalid JSON in {scene_path}: {exc}")
            continue

        fact_lines = facts.get("lines", [])
        scene_lines = scene_data.get("lines", [])
        if len(scene_lines) != len(fact_lines):
            errors.append(
                f"{scene_id}: line count mismatch (scene.json has {len(scene_lines)}, facts.json has {len(fact_lines)})"
            )

        faults, warnings = check_scene.check(scene_data, facts, catalogue)
        warnings_total += len(warnings)
        for place, what in faults:
            errors.append(f"{scene_id}: check_scene fault [{place}]: {what}")

        if not faults and len(scene_lines) == len(fact_lines):
            tracked_facts = canonical_facts if canonical_facts is not None else facts_path
            cast_chars = list(facts.get("cast", {}).keys())
            job_chars = json.loads(row["characters_json"])
            sheets_by_kind = discover_sheets(scenes_root, g, m, list(dict.fromkeys(cast_chars + job_chars)))
            sheet_paths = all_sheet_paths(sheets_by_kind)

            verified_scenes.append(
                {
                    "scene_id": scene_id,
                    "scene_key": f"{g}/{m}/{dlg}/{s_name}",
                    "src_scene": scene_path,
                    "dst_scene": dst_scene,
                    "tracked_facts": tracked_facts,
                    "facts_digest": sha256_file(tracked_facts),
                    "sheet_paths": [str(p) for p in sheet_paths],
                    "sheet_digests": {str(p): sha256_file(p) for p in sheet_paths},
                    "voiced_lines": sum(1 for ln in fact_lines if ln.get("voice")),
                    "warnings": len(warnings),
                    "lowest_sure": _scene_lowest_sure(scene_data),
                }
            )

    if errors:
        raise RuntimeError("verification failed:\n" + "\n".join(f"  - {e}" for e in errors))

    digest_hasher = hashlib.sha256()
    for item in sorted(verified_scenes, key=lambda x: x["scene_key"]):
        item["dst_scene"].parent.mkdir(parents=True, exist_ok=True)
        if item["src_scene"].resolve() != item["dst_scene"].resolve():
            shutil.copy2(item["src_scene"], item["dst_scene"])
        digest_hasher.update(item["scene_key"].encode("utf8"))
        digest_hasher.update(item["facts_digest"].encode("utf8"))
        for sp in sorted(item["sheet_digests"]):
            digest_hasher.update(sp.encode("utf8"))
            digest_hasher.update(item["sheet_digests"][sp].encode("utf8"))

    inputs_digest = f"sha256:{digest_hasher.hexdigest()}"
    now = time.time()
    step_from_log = parse_step_from_log(log_path.read_text("utf8")) if log_path.is_file() else ("copied" if copied_from else None)

    with transaction(conn):
        for item in verified_scenes:
            conn.execute(
                """
                insert into scene_inputs (
                    scene_key, job_id, facts_path, facts_digest,
                    sheet_paths_json, sheet_digests_json, updated_at,
                    warnings, lowest_sure, qa_tier, copied_from
                ) values (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
                on conflict(scene_key) do update set
                    job_id = excluded.job_id,
                    facts_path = excluded.facts_path,
                    facts_digest = excluded.facts_digest,
                    sheet_paths_json = excluded.sheet_paths_json,
                    sheet_digests_json = excluded.sheet_digests_json,
                    updated_at = excluded.updated_at,
                    warnings = excluded.warnings,
                    lowest_sure = excluded.lowest_sure,
                    qa_tier = excluded.qa_tier,
                    copied_from = excluded.copied_from
                """,
                (
                    item["scene_key"],
                    job_id,
                    str(item["tracked_facts"]),
                    item["facts_digest"],
                    json.dumps(item["sheet_paths"], ensure_ascii=False),
                    json.dumps(item["sheet_digests"], ensure_ascii=False, sort_keys=True),
                    now,
                    item["warnings"],
                    item["lowest_sure"],
                    effective_qa_tier,
                    copied_from,
                ),
            )

        voiced_map: dict[str, int] = json.loads(get_meta(conn, "voiced_lines_by_job", "{}") or "{}")
        voiced_map[job_id] = sum(item["voiced_lines"] for item in verified_scenes)
        set_meta(conn, "voiced_lines_by_job", json.dumps(voiced_map, ensure_ascii=False, sort_keys=True))

        conn.execute(
            """
            update jobs set
                state = 'done',
                finished_at = ?,
                inputs_digest = ?,
                last_error = null,
                step = coalesce(?, step),
                qa_tier = ?,
                qa_updated_at = ?,
                copied_from = coalesce(?, copied_from)
            where job_id = ?
            """,
            (now, inputs_digest, step_from_log, effective_qa_tier, now, copied_from, job_id),
        )
        promoted = promote_waiting(conn)

    places.give(conn, job_id)
    return {
        "job_id": job_id,
        "scenes": [item["scene_key"] for item in verified_scenes],
        "published": [str(item["dst_scene"]) for item in verified_scenes],
        "inputs_digest": inputs_digest,
        "warnings": warnings_total,
        "qa_tier": effective_qa_tier,
        "copied_from": copied_from,
        "promoted": promoted,
    }


def fail_job(conn: sqlite3.Connection, job_id: str, kind: str, reason: str) -> dict:
    if kind not in ("provider", "work"):
        raise ValueError(f"invalid failure kind: {kind!r}")
    with transaction(conn):
        row = conn.execute("select tries, state from jobs where job_id = ?", (job_id,)).fetchone()
        if row is None:
            raise KeyError(f"unknown job_id: {job_id}")
        if kind == "provider":
            new_tries = row["tries"]
            new_state = "ready"
            conn.execute(
                """
                update jobs set
                    state = 'ready',
                    child_id = null,
                    started_at = null,
                    last_error = ?
                where job_id = ?
                """,
                (reason, job_id),
            )
        else:
            new_tries = row["tries"] + 1
            new_state = "ready" if new_tries < 2 else "failed"
            finished = None if new_state == "ready" else time.time()
            conn.execute(
                """
                update jobs set
                    state = ?,
                    tries = ?,
                    child_id = null,
                    started_at = null,
                    finished_at = ?,
                    last_error = ?
                where job_id = ?
                """,
                (new_state, new_tries, finished, reason, job_id),
            )
    released = places.give(conn, job_id)
    return {"job_id": job_id, "kind": kind, "state": new_state, "tries": new_tries, "places_released": released}


def find_stale(conn: sqlite3.Connection, scenes_root: Path) -> list[dict]:
    """Check every done job's recorded scene_inputs against current disk digests of facts and sheets."""
    rows = conn.execute(
        """
        select si.*, j.game, j.module, j.characters_json
        from scene_inputs si
        join jobs j on j.job_id = si.job_id
        where j.state = 'done'
        order by j.order_index, si.scene_key
        """
    ).fetchall()

    stale_items: list[dict] = []
    for row in rows:
        reasons: list[str] = []
        facts_path = Path(row["facts_path"])
        if not facts_path.is_file():
            reasons.append(f"facts missing: {facts_path}")
        else:
            current_facts_digest = sha256_file(facts_path)
            if current_facts_digest != row["facts_digest"]:
                reasons.append(f"facts changed: {facts_path}")

        recorded_sheets: list[str] = json.loads(row["sheet_paths_json"])
        recorded_digests: dict[str, str] = json.loads(row["sheet_digests_json"])
        for sp_str in recorded_sheets:
            sp = Path(sp_str)
            if not sp.is_file():
                reasons.append(f"sheet missing: {sp}")
            else:
                cur = sha256_file(sp)
                if cur != recorded_digests.get(sp_str):
                    reasons.append(f"sheet changed: {sp}")

        # Also detect newly added relevant sheets that did not exist when this scene was finished.
        chars = list(json.loads(row["characters_json"]))
        if facts_path.is_file():
            try:
                f_cast = list(json.loads(facts_path.read_text("utf8")).get("cast", {}).keys())
                chars = list(dict.fromkeys(f_cast + chars))
            except (OSError, json.JSONDecodeError):
                pass
        current_sheets = all_sheet_paths(discover_sheets(scenes_root, row["game"], row["module"], chars))
        recorded_resolved = {Path(p).resolve() for p in recorded_sheets}
        for sp in current_sheets:
            if sp.resolve() not in recorded_resolved:
                reasons.append(f"new sheet added: {sp}")

        if reasons:
            stale_items.append(
                {
                    "job_id": row["job_id"],
                    "scene_key": row["scene_key"],
                    "reasons": reasons,
                }
            )
    return stale_items


def _job_voiced_lines(row: sqlite3.Row, voiced_map: dict[str, int], scenes_root: Path | None) -> int:
    job_id = row["job_id"]
    if job_id in voiced_map:
        return int(voiced_map[job_id])
    scenes = parse_scenes(row["scenes_json"])
    if any("voiced_lines" in s for s in scenes):
        return sum(int(s.get("voiced_lines", 0)) for s in scenes)
    if scenes_root is not None:
        total = 0
        job_dir = scenes_root / "jobs" / job_id
        for s in scenes:
            fpath, _ = _resolve_facts_path(scenes_root, job_dir, row["game"], row["module"], s)
            if fpath and fpath.is_file():
                try:
                    fdata = json.loads(fpath.read_text("utf8"))
                    total += sum(1 for ln in fdata.get("lines", []) if ln.get("voice"))
                except (OSError, json.JSONDecodeError):
                    pass
        return total
    return 0


def build_summary(conn: sqlite3.Connection, scenes_root: Path | None = None) -> dict:
    rows = conn.execute("select * from jobs order by order_index, job_id").fetchall()
    voiced_map: dict[str, int] = json.loads(get_meta(conn, "voiced_lines_by_job", "{}") or "{}")

    by_state = {s: 0 for s in VALID_STATES}
    by_team = {t: 0 for t in VALID_TEAMS}
    by_heard = {h: 0 for h in VALID_HEARD_STATES}
    by_qa_tier = {str(t): 0 for t in VALID_QA_TIERS}
    copied_done = 0
    by_game: dict[str, dict[str, int]] = {}
    voiced_done = 0
    voiced_remaining = 0
    running_jobs: list[dict] = []
    now = time.time()

    for r in rows:
        st = r["state"]
        by_state[st] = by_state.get(st, 0) + 1
        by_team[r["team"]] = by_team.get(r["team"], 0) + 1
        by_heard[r["heard_state"]] = by_heard.get(r["heard_state"], 0) + 1
        if st == "done":
            qt = str(r["qa_tier"] if r["qa_tier"] is not None else 0)
            by_qa_tier[qt] = by_qa_tier.get(qt, 0) + 1
            if r["copied_from"]:
                copied_done += 1
        g = by_game.setdefault(r["game"], {"total": 0, "done": 0, "running": 0, "ready": 0, "waiting": 0, "failed": 0})
        g["total"] += 1
        g[st] = g.get(st, 0) + 1

        vl = _job_voiced_lines(r, voiced_map, scenes_root)
        if st == "done":
            voiced_done += vl
        else:
            voiced_remaining += vl

        if st == "running":
            elapsed = round(now - r["started_at"], 1) if r["started_at"] else None
            running_jobs.append(
                {
                    "job_id": r["job_id"],
                    "game": r["game"],
                    "team": r["team"],
                    "child_id": r["child_id"],
                    "step": r["step"],
                    "elapsed_s": elapsed,
                }
            )

    return {
        "total_jobs": len(rows),
        "by_state": by_state,
        "by_game": by_game,
        "by_team": by_team,
        "by_heard": by_heard,
        "by_qa_tier": by_qa_tier,
        "copied_done": copied_done,
        "voiced_lines": {
            "done": voiced_done,
            "remaining": voiced_remaining,
            "total": voiced_done + voiced_remaining,
        },
        "running": running_jobs,
    }


def set_qa_tier(conn: sqlite3.Connection, job_id: str, tier: int, notes: str | None = None) -> dict:
    if tier not in VALID_QA_TIERS:
        raise ValueError(f"invalid qa_tier: {tier!r} (expected one of {VALID_QA_TIERS})")
    now = time.time()
    with transaction(conn):
        row = conn.execute("select job_id, state from jobs where job_id = ?", (job_id,)).fetchone()
        if row is None:
            raise KeyError(f"unknown job_id: {job_id}")
        if notes is not None:
            conn.execute(
                "update jobs set qa_tier = ?, qa_updated_at = ?, qa_notes = ? where job_id = ?",
                (tier, now, notes, job_id),
            )
        else:
            conn.execute(
                "update jobs set qa_tier = ?, qa_updated_at = ? where job_id = ?",
                (tier, now, job_id),
            )
        conn.execute("update scene_inputs set qa_tier = ?, updated_at = ? where job_id = ?", (tier, now, job_id))
    return {"job_id": job_id, "qa_tier": tier, "notes": notes}


def select_next_qa(
    conn: sqlite3.Connection,
    limit: int,
    max_tier: int = 0,
    important_only: bool = False,
    team: str | None = None,
    game: str | None = None,
    scenes_root: Path | None = None,
) -> list[dict]:
    """Select up to `limit` done non-copied jobs with qa_tier <= max_tier in QA upgrade priority order."""
    if limit <= 0:
        return []
    params: list = [max_tier]
    clauses = ["state = 'done'", "qa_tier <= ?", "(copied_from is null or copied_from = '')"]
    if important_only:
        clauses.append("important = 1")
    if team:
        clauses.append("team = ?")
        params.append(team)
    if game:
        clauses.append("game = ?")
        params.append(game)
    query = (
        "select * from jobs where "
        + " and ".join(clauses)
        + " order by important desc, case team when 'full' then 0 when 'middle' then 1 else 2 end asc, "
        "qa_tier asc, order_index asc, job_id asc limit ?"
    )
    params.append(limit)
    out: list[dict] = []
    for r in conn.execute(query, params).fetchall():
        target_tier = 3 if r["important"] else (2 if r["team"] == "full" else 1)
        qa_rel = Path("jobs") / r["job_id"] / "briefs_qa" / "leader.md"
        out.append(
            {
                "job_id": r["job_id"],
                "game": r["game"],
                "module": r["module"],
                "team": r["team"],
                "important": bool(r["important"]),
                "qa_tier": int(r["qa_tier"] or 0),
                "target_tier": target_tier,
                "order_index": r["order_index"],
                "brief": str(scenes_root / qa_rel) if scenes_root else str(qa_rel),
            }
        )
    return out


def build_qa_summary(
    conn: sqlite3.Connection,
    scenes_root: Path | None = None,
    out_path: Path | None = None,
) -> dict:
    """Summarize jobs and scenes by (game, team, important, qa_tier) and optionally write qa_index.json."""
    job_rows = conn.execute("select * from jobs order by order_index, job_id").fetchall()
    si_rows = conn.execute(
        """
        select si.*, j.game, j.module, j.team, j.important, j.qa_tier as job_qa_tier, j.copied_from as job_copied_from
        from scene_inputs si
        join jobs j on j.job_id = si.job_id
        order by si.scene_key
        """
    ).fetchall()

    jobs_by_bucket: dict[str, dict[str, int]] = {}
    for r in job_rows:
        if r["state"] != "done":
            continue
        tier = int(r["qa_tier"] or 0)
        bkey = f"{r['game']}:{r['team']}:{'imp' if r['important'] else 'std'}"
        bucket = jobs_by_bucket.setdefault(bkey, {"total": 0, "t0": 0, "t1": 0, "t2": 0, "t3": 0, "copied": 0})
        bucket["total"] += 1
        bucket[f"t{tier}"] += 1
        if r["copied_from"]:
            bucket["copied"] += 1

    scenes_by_bucket: dict[str, dict[str, int]] = {}
    scenes_index: dict[str, dict] = {}
    for r in si_rows:
        tier = int(r["qa_tier"] if r["qa_tier"] is not None else (r["job_qa_tier"] or 0))
        copied = r["copied_from"] or r["job_copied_from"]
        bkey = f"{r['game']}:{r['team']}:{'imp' if r['important'] else 'std'}"
        bucket = scenes_by_bucket.setdefault(bkey, {"total": 0, "t0": 0, "t1": 0, "t2": 0, "t3": 0, "copied": 0})
        bucket["total"] += 1
        bucket[f"t{tier}"] += 1
        if copied:
            bucket["copied"] += 1
        scenes_index[r["scene_key"]] = {
            "scene_key": r["scene_key"],
            "job_id": r["job_id"],
            "game": r["game"],
            "module": r["module"],
            "team": r["team"],
            "important": bool(r["important"]),
            "qa_tier": tier,
            "copied_from": copied,
            "warnings": int(r["warnings"] or 0),
            "lowest_sure": r["lowest_sure"],
            "updated_at": r["updated_at"],
        }

    result = {
        "generated_at": time.time(),
        "jobs_done_by_bucket": jobs_by_bucket,
        "scenes_done_by_bucket": scenes_by_bucket,
        "total_done_jobs": sum(b["total"] for b in jobs_by_bucket.values()),
        "total_done_scenes": len(scenes_index),
        "scenes": scenes_index,
    }

    target_out = out_path if out_path is not None else (scenes_root / "qa_index.json" if scenes_root is not None else None)
    if target_out is not None:
        target_out.parent.mkdir(parents=True, exist_ok=True)
        target_out.write_text(json.dumps(result, ensure_ascii=False, indent=2) + "\n", "utf8")
        result["index_path"] = str(target_out)
    return result


def format_qa_summary(qa_data: dict) -> str:
    lines = [f"Done jobs: {qa_data['total_done_jobs']} | Done scenes: {qa_data['total_done_scenes']}"]
    for bkey, c in sorted(qa_data["jobs_done_by_bucket"].items()):
        lines.append(
            f"  jobs   {bkey}: total={c['total']} t0={c['t0']} t1={c['t1']} t2={c['t2']} t3={c['t3']} copied={c['copied']}"
        )
    for bkey, c in sorted(qa_data["scenes_done_by_bucket"].items()):
        lines.append(
            f"  scenes {bkey}: total={c['total']} t0={c['t0']} t1={c['t1']} t2={c['t2']} t3={c['t3']} copied={c['copied']}"
        )
    if qa_data.get("index_path"):
        lines.append(f"Wrote index: {qa_data['index_path']}")
    return "\n".join(lines)


def format_summary(summary: dict) -> str:
    lines = [f"Jobs: {summary['total_jobs']}"]
    lines.append("By state: " + ", ".join(f"{k}={summary['by_state'].get(k, 0)}" for k in VALID_STATES))
    if summary["by_game"]:
        game_parts = [
            f"{g} (total={c['total']}, done={c['done']}, running={c['running']}, ready={c['ready']}, waiting={c['waiting']}, failed={c['failed']})"
            for g, c in sorted(summary["by_game"].items())
        ]
        lines.append("By game: " + "; ".join(game_parts))
    lines.append("By team: " + ", ".join(f"{k}={summary['by_team'].get(k, 0)}" for k in VALID_TEAMS))
    lines.append("By heard: " + ", ".join(f"{k}={summary['by_heard'].get(k, 0)}" for k in VALID_HEARD_STATES))
    if "by_qa_tier" in summary:
        qa_str = ", ".join(f"t{k}={summary['by_qa_tier'].get(str(k), 0)}" for k in VALID_QA_TIERS)
        lines.append(f"By qa_tier (done): {qa_str} (copied={summary.get('copied_done', 0)})")
    vl = summary["voiced_lines"]
    lines.append(f"Voiced lines: {vl['done']} done, {vl['remaining']} remaining ({vl['total']} total)")
    if summary["running"]:
        lines.append("Active running jobs:")
        for job in summary["running"]:
            elapsed = f"{job['elapsed_s']:.0f}s" if job["elapsed_s"] is not None else "?"
            lines.append(
                f"  - {job['job_id']} ({job['game']}, {job['team']}) child={job['child_id']} step={job['step'] or '-'} elapsed={elapsed}"
            )
    else:
        lines.append("Active running jobs: none")
    return "\n".join(lines)


def _extract_db_and_rest(argv: list[str]) -> tuple[Path, list[str]]:
    """Support `state.py state.db <cmd> ...`, `state.py --db state.db <cmd> ...`, or default DB."""
    if not argv:
        return DEFAULT_DB, argv
    if argv[0] in ("-h", "--help"):
        return DEFAULT_DB, argv
    if argv[0] == "--db" and len(argv) >= 2:
        return Path(argv[1]), argv[2:]
    if argv[0].startswith("--db="):
        return Path(argv[0].split("=", 1)[1]), argv[1:]
    if argv[0] not in SUBCOMMANDS and not argv[0].startswith("-"):
        return Path(argv[0]), argv[1:]
    return DEFAULT_DB, argv


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(
        prog="state.py",
        description=__doc__,
        formatter_class=argparse.RawDescriptionHelpFormatter,
    )
    parser.add_argument("--db", type=Path, default=None, help="Path to state.db (or pass as first positional argument)")
    sub = parser.add_subparsers(dest="cmd", required=True)

    p_init = sub.add_parser("init", help="Populate/update jobs table from manifest JSON")
    p_init.add_argument("manifest", type=Path)

    p_next = sub.add_parser("next", help="Return next N ready jobs in order_index order")
    p_next.add_argument("count", type=int)
    p_next.add_argument("--game", default=None)
    p_next.add_argument("--ignore-heard", action="store_true")
    p_next.add_argument("--scenes-root", type=Path, default=None)
    p_next.add_argument("--json", action="store_true", dest="as_json")

    p_start = sub.add_parser("start", help="Mark a job as running with child_id")
    p_start.add_argument("job_id")
    p_start.add_argument("child_id")

    p_step = sub.add_parser("step", help="Update current step for a job (or parse from log.md)")
    p_step.add_argument("job_id")
    p_step.add_argument("step_name", nargs="?", default=None)
    p_step.add_argument("--from-log", type=Path, default=None)
    p_step.add_argument("--scenes-root", type=Path, default=None)

    p_heard = sub.add_parser("heard", help="Update heard_state and promote waiting->ready when unblocked")
    p_heard.add_argument("job_id")
    p_heard.add_argument("status", choices=VALID_HEARD_STATES)

    p_finish = sub.add_parser("finish", help="Verify all outputs and check_scene, publish, and mark done")
    p_finish.add_argument("job_id")
    p_finish.add_argument("--scenes-root", type=Path, required=True)
    p_finish.add_argument("--catalogue", type=Path, default=None)
    p_finish.add_argument("--qa-tier", type=int, choices=VALID_QA_TIERS, default=None)
    p_finish.add_argument("--copied-from", default=None)

    p_fail = sub.add_parser("fail", help="Record a provider or work failure for a job")
    p_fail.add_argument("job_id")
    p_fail.add_argument("--kind", choices=("provider", "work"), required=True)
    p_fail.add_argument("--reason", required=True)

    p_stale = sub.add_parser("stale", help="List done scenes whose facts or sheets changed on disk")
    p_stale.add_argument("--scenes-root", type=Path, required=True)
    p_stale.add_argument("--json", action="store_true", dest="as_json")

    p_summary = sub.add_parser("summary", help="Print counts by state, game, team, heard_state, and voiced lines")
    p_summary.add_argument("--scenes-root", type=Path, default=None)
    p_summary.add_argument("--json", action="store_true", dest="as_json")

    p_qa_sum = sub.add_parser("qa-summary", help="Summarize done jobs/scenes by QA tier and write qa_index.json")
    p_qa_sum.add_argument("--scenes-root", type=Path, default=None)
    p_qa_sum.add_argument("--out", type=Path, default=None)
    p_qa_sum.add_argument("--json", action="store_true", dest="as_json")

    p_next_qa = sub.add_parser("next-qa", help="Select next N done jobs eligible for Pass 2 QA upgrade")
    p_next_qa.add_argument("count", type=int)
    p_next_qa.add_argument("--max-tier", type=int, choices=(0, 1, 2), default=0)
    p_next_qa.add_argument("--important-only", action="store_true")
    p_next_qa.add_argument("--team", choices=VALID_TEAMS, default=None)
    p_next_qa.add_argument("--game", default=None)
    p_next_qa.add_argument("--scenes-root", type=Path, default=None)
    p_next_qa.add_argument("--json", action="store_true", dest="as_json")

    p_set_qa = sub.add_parser("set-qa", help="Update qa_tier and optional notes for a job")
    p_set_qa.add_argument("job_id")
    p_set_qa.add_argument("tier", type=int, choices=VALID_QA_TIERS)
    p_set_qa.add_argument("--notes", default=None)

    return parser


def main(argv: list[str] | None = None) -> int:
    raw_argv = list(sys.argv[1:] if argv is None else argv)
    db_path, rest = _extract_db_and_rest(raw_argv)
    parser = build_parser()
    args = parser.parse_args(rest)
    if args.db is not None:
        db_path = args.db

    conn = opened(db_path)
    try:
        if args.cmd == "init":
            res = init_jobs(conn, args.manifest)
            print(
                f"init: inserted={res['inserted']} updated={res['updated']} "
                f"preserved={res['preserved']} promoted={res['promoted']}"
            )
            return 0

        if args.cmd == "next":
            jobs = select_next(
                conn,
                args.count,
                game=args.game,
                ignore_heard=args.ignore_heard,
                scenes_root=args.scenes_root,
            )
            if args.as_json:
                print(json.dumps(jobs, ensure_ascii=False, indent=2))
            else:
                for j in jobs:
                    imp = "important" if j["important"] else "normal"
                    print(f"{j['job_id']}\t{j['team']}\t{imp}\t{j['brief']}")
            return 0

        if args.cmd == "start":
            start_job(conn, args.job_id, args.child_id)
            print(f"started {args.job_id} child={args.child_id}")
            return 0

        if args.cmd == "step":
            step_name = args.step_name
            log_path = args.from_log
            if log_path is None and step_name is None and args.scenes_root is not None:
                log_path = args.scenes_root / "jobs" / args.job_id / "log.md"
            elif log_path is None and step_name is not None and Path(step_name).is_file() and step_name.endswith(".md"):
                log_path = Path(step_name)
                step_name = None
            if log_path is not None:
                if not log_path.is_file():
                    print(f"error: log file not found: {log_path}", file=sys.stderr)
                    return 1
                step_name = parse_step_from_log(log_path.read_text("utf8"))
                if not step_name:
                    print(f"error: could not parse step from {log_path}", file=sys.stderr)
                    return 1
            if not step_name:
                print("error: provide a step name or --from-log / --scenes-root", file=sys.stderr)
                return 1
            update_step(conn, args.job_id, step_name)
            print(f"step {args.job_id}: {step_name}")
            return 0

        if args.cmd == "heard":
            promoted = update_heard(conn, args.job_id, args.status)
            msg = f"heard {args.job_id}: {args.status}"
            if promoted:
                msg += f" (promoted: {', '.join(promoted)})"
            print(msg)
            return 0

        if args.cmd == "finish":
            res = finish_job(
                conn,
                args.job_id,
                args.scenes_root,
                args.catalogue,
                qa_tier=args.qa_tier,
                copied_from=args.copied_from,
            )
            print(
                f"finished {res['job_id']}: {len(res['scenes'])} scene(s) published, "
                f"{res['warnings']} warning(s), qa_tier={res['qa_tier']}, promoted={len(res['promoted'])}"
            )
            return 0

        if args.cmd == "fail":
            res = fail_job(conn, args.job_id, args.kind, args.reason)
            print(
                f"failed ({res['kind']}) {res['job_id']}: state={res['state']} "
                f"tries={res['tries']} places_released={res['places_released']}"
            )
            return 0

        if args.cmd == "stale":
            stale = find_stale(conn, args.scenes_root)
            if args.as_json:
                print(json.dumps(stale, ensure_ascii=False, indent=2))
            else:
                if not stale:
                    print("no stale scenes")
                else:
                    for item in stale:
                        print(f"{item['job_id']}\t{item['scene_key']}\t{'; '.join(item['reasons'])}")
            return 0

        if args.cmd == "summary":
            summary = build_summary(conn, args.scenes_root)
            if args.as_json:
                print(json.dumps(summary, ensure_ascii=False, indent=2))
            else:
                print(format_summary(summary))
            return 0

        if args.cmd == "qa-summary":
            qa_data = build_qa_summary(conn, scenes_root=args.scenes_root, out_path=args.out)
            if args.as_json:
                print(json.dumps(qa_data, ensure_ascii=False, indent=2))
            else:
                print(format_qa_summary(qa_data))
            return 0

        if args.cmd == "next-qa":
            jobs = select_next_qa(
                conn,
                args.count,
                max_tier=args.max_tier,
                important_only=args.important_only,
                team=args.team,
                game=args.game,
                scenes_root=args.scenes_root,
            )
            if args.as_json:
                print(json.dumps(jobs, ensure_ascii=False, indent=2))
            else:
                for j in jobs:
                    imp = "important" if j["important"] else "normal"
                    print(f"{j['job_id']}\t{j['team']}\t{imp}\tt{j['qa_tier']}->t{j['target_tier']}\t{j['brief']}")
            return 0

        if args.cmd == "set-qa":
            res = set_qa_tier(conn, args.job_id, args.tier, notes=args.notes)
            print(f"set-qa {res['job_id']}: qa_tier={res['qa_tier']}")
            return 0

        return 1
    except (KeyError, ValueError, FileNotFoundError, RuntimeError) as exc:
        print(f"error: {exc}", file=sys.stderr)
        return 1
    finally:
        conn.close()


if __name__ == "__main__":
    sys.exit(main())
