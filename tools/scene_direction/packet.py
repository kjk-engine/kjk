"""Puts everything that one writer needs for a job into one file, so that the agent reads once and writes once.

    python packet.py <job> --root ~/kjk-scenes --out <folder> [--python python]

It writes `packet.md` and `job.json` into the folder. `draft.py` reads `job.json`. The facts and the listening report
are printed line by line, and only the parts of the sheets and lists that belong to this job are taken. The packet holds
text of the games, so the folder has to lie outside the repository.
"""

import argparse
import json
import re
import sqlite3
import sys
from collections import Counter
from pathlib import Path

import brief
from draft import by_voice

HERE = Path(__file__).parent
CRAFT = ("1. The notes of the writers", "2. Rules that never change", "4. How a scene finds its form", "5. The craft")
NOT_FOR_WRITERS = ("### Notes that do not show the normal character",)
MOST_USED = 12  # so many movements that everybody uses too much are named
NEAR = 8  # so many other spots are named for each spot, the nearest ones
SPEAKS = 2  # from so many lines on somebody gets the whole character sheet
SILENT = r"## .*(\bbody\b|never do|description without)"  # the chapters for somebody who hardly speaks
PAUSE = 0.2  # seconds between two words that are worth a mark


def read(path: Path):
    return json.loads(path.read_text("utf8"))


def chapter(text: str, title: str) -> str:
    """One chapter with its title, up to the next one of the same rank."""
    rank = title.split(" ")[0] if title.startswith("#") else "##"
    head = title if title.startswith("#") else f"## {title}"
    found = re.search(rf"^{re.escape(head)}\n.*?(?=^#{{1,{len(rank)}}} |\Z)", text, re.M | re.S)
    if not found:
        raise ValueError(f"there is no chapter {title}")
    return found[0].strip()


def craft() -> str:
    text = "\n\n".join(chapter((HERE / "CRAFT.md").read_text("utf8"), title) for title in CRAFT)
    for title in NOT_FOR_WRITERS:
        text = text.replace(chapter(text, title), "")
    return text


# The lists


def movement(move: dict) -> str:
    """One movement in one line. A key that has its usual value is left out."""
    needs, told = move["requires"], []
    if move["loops"]:
        told.append("GOES ON")
    if move["interruptible"] == "commit_state":
        told.append("COMMIT")
    told.append("+".join(move["layers"]))
    if needs.get("postures"):
        told.append("posture " + "/".join(needs["postures"]))
    if needs.get("free_hands", "none") != "none":
        told.append(f"empty hands {needs['free_hands']}")
    if needs.get("held_prop_kinds"):
        told.append("holds " + "/".join(needs["held_prop_kinds"]))
    if needs.get("spot_affordances"):
        told.append("spot with " + "/".join(needs["spot_affordances"]))
    if needs.get("active_activity"):
        told.append("interrupts an activity")
    if move["paired"]:
        told.append(f"with a partner within {needs['max_partner_dist_m']} m")
    time = move["timing"]
    if not move["loops"]:
        told.append(f"{time['prepare_s'] + time['peak_s'] + time['hold_s'][0] + time['settle_s']:.1f} s")
    return f"- `{move['name']}` {move['does']} ({', '.join(told)})"


def catalogue(moves: list[dict], bodies: set[str]) -> str:
    out = []
    for body in sorted(bodies):
        fits = [m for m in moves if body in m["fits"]]
        new = [m for m in fits if not any(b in m["fits"] for b in bodies if b < body)]
        shared = [m["name"] for m in fits if m not in new]
        out += [f"### For a body of the kind {body}", *map(movement, new)]
        out += [f"Also from above: {', '.join(shared)}"] if shared else []
    return "\n".join(out)


def overused(report: dict, cast: list[str]) -> str:
    moves = report["overused_moves"]
    out = ["Everybody uses these too much: " + ", ".join(m["name"] for m in moves[:MOST_USED]) + "."]
    for who in cast:
        own = sorted(((m["by_character"].get(who, 0), m["name"]) for m in moves), reverse=True)
        own = [f"{name} in {count} lines" for count, name in own[:6] if count >= 5]
        out += [f"{who} already does: {', '.join(own)}."] if own and who != "player" else []
    return "\n".join(out)


def story(text: str, module: str) -> str:
    """The section of this area. A title names the area in backticks."""
    found = re.search(rf"^(#+) [^\n]*`[^`\n]*{re.escape(module)}`[^\n]*\n.*?(?=^#{{1,4}} |\Z)", text, re.M | re.S)
    return found[0].strip() if found else ""


# The facts


def words(line: dict) -> str:
    """The numbered words, with the second at the start, after each pause and now and then."""
    out, last, marked = [], 0.0, -9
    for number, (word, begin, end) in enumerate(line["words"]):
        if number == 0 or begin - last >= PAUSE or number - marked >= 8:
            out.append(f"[{begin:.1f}s]")
            marked = number
        out.append(f"{number}:{word}")
        last = end
    return " ".join(out)


def feeling(feel: dict) -> str:
    return " ".join(f"{name} {strength}" for name, strength in feel.items()) or "calm"


def hearing(told: dict | None) -> list[str]:
    if not told or told.get("heard") is False:
        return ["voice: nobody could hear it"] if told else []
    out = [f"voice: {told.get('first_hearing') or ''}"]
    if told.get("changes"):
        out.append("  changes: " + "; ".join(f"word {c['word']} {c['what']}" for c in told["changes"] if "word" in c))
    marks = [f"stress on {', '.join(map(str, told['stress']))}"] if told.get("stress") else []
    marks += [f"{s['id']} {s['kind']} at {s['second']}s ({s['strength']})" for s in told.get("sounds") or []]
    marks += [f"not spoken: {told['unspoken_words']}"] if told.get("unspoken_words") else []
    out += ["  " + "; ".join(marks)] if marks else []
    if told.get("feels"):
        out.append("  feels: " + ", ".join(f"from {f['at']} {feeling(f['feel'])}" for f in told["feels"]))
    if told.get("hides"):
        out.append(f"  hides: {told['hides']}")
    if told.get("note_fits") in ("partly", "no"):
        out.append(f"  the voice fits the note: {told['note_fits']}")
    return out


def line(fact: dict, heard: dict) -> str:
    marks = [name for name, on in (("WAIT", fact["can_wait"]), ("RESET", fact.get("may_reset"))) if on]
    head = f"#### {fact['node']}, {fact['speaker']} to {fact.get('listener') or 'nobody'}, {fact['duration_s']:.1f} s, {fact['voice_kind']}"
    out = [", ".join([head, *marks]), "from " + ", ".join(fact["comes_from"])]
    out.append(words(fact) if fact["words"] else f"text: {fact.get('text') or 'none'}")
    out += [f"note {n['id']} ({n['kind']}): {n['text']}" for n in fact.get("notes") or []]
    out += hearing(heard.get(fact.get("voice"))) if fact.get("voice") else []
    for script in fact.get("scripts") or []:
        names = [s for s in script.get("strings") or [] if isinstance(s, str)][:5]
        out.append(f"script {script['name']}: {', '.join(script.get('summary') or ['unknown'])}" + (f" ({', '.join(names)})" if names else ""))
        out += [f"  {move}" for move in script.get("moves") or []]
        if script.get("unread"):
            out.append("  this script has too many conditions, so it can move more people than the facts say")
    if fact.get("script_state"):
        out.append(f"after the script: {json.dumps(fact['script_state'])}")
    old = {k: v for k, v in (fact.get("original") or {}).items() if k in ("camera_id", "camera_animation", "anims", "fade")}
    out += [f"original game: {json.dumps(old, ensure_ascii=False)}"] if old else []
    for reply in fact.get("replies") or []:
        if reply.get("text"):
            asks = f" when {', '.join(map(str, reply['conditions']))}" if reply.get("conditions") else ""
            out.append(f"reply {reply['reply']}: {reply['text']} > {', '.join(reply['next']) or 'the end'}{asks}")
    return "\n".join(out)


def floor(facts: dict) -> str:
    """Every spot with what one can do there, and where the others lie for a person who uses it."""
    spots, far, clock = facts["spots"], facts["distances_m"], facts.get("clock_from", {})
    out = []
    for name, spot in spots.items():
        near = []
        for other in spots:
            metres = far.get(f"{name}|{other}", far.get(f"{other}|{name}"))
            if other != name and metres is not None:
                hour = clock.get(name, {}).get(other)
                near.append((metres, f"{other} {metres:.1f}" + (f"@{hour}" if hour else "")))
        room = "" if spot.get("room_for_more") else ", room for one"
        out.append(f"- **{name}** ({', '.join(spot.get('affordances') or [])}{room}): {', '.join(text for _, text in sorted(near)[:NEAR]) or 'nothing near'}")
    return "\n".join(out)


def scene(name: str, facts: dict, heard: dict, table: str | None = None) -> str:
    """One scene. `table` replaces the table of spots when an earlier scene has the same one."""
    meta, info = facts["meta"], facts.get("cast_info", {})
    out = [f"## Scene {name}", "", f"Staging: {meta['staging_mode']}. Free floor: {facts.get('free_floor_m2', 'unknown')} square metres.", "", "### Cast"]
    for who, someone in facts["cast"].items():
        told = f"- **{who}** ({info.get(who, {}).get('display_name', who)}), {someone['presence']}, {someone['body_type']}"
        out.append(told + (f", limits: {', '.join(someone['limits'])}" if someone["limits"] else ""))
    before = {part["scene"]: part["edges"] for part in meta.get("continues_from") or []}
    out += [f"It continues {name} from {', '.join(edges)}." for name, edges in before.items()]
    if facts.get("starts"):
        out.append("When the scene begins, scripts of earlier lines have put " + " and ".join(f"{who} at {spot}" for who, spot in facts["starts"].items()) + ".")
    if facts.get("conditions"):
        out.append("Conditions: " + ", ".join(facts["conditions"]))
    out += ["", "### Spots", "Each entry gives the distance in metres and the direction as an hour, with 12 straight ahead.", floor(facts)] if table is None else ["", table]
    out += ["", "### Lines", ""]
    return "\n".join(out) + "\n\n".join(line(fact, heard) for fact in facts["lines"])


# The packet


def without_sources(text: str) -> str:
    """A sheet without the places in the games that prove its sentences. A writer does not look them up."""
    return re.sub(r" ?\(`[^)]*`\)", "", text)


def silent_part(sheet: str) -> str:
    """What a sheet says about somebody who is only there: the body, what they never do, and how they look."""
    chapters = re.split(r"^(?=## )", sheet, flags=re.M)
    return "".join(each for each in chapters if re.match(SILENT, each, re.I)).strip()


def sheets(root: Path, game: str, module: str, cast: list[str], speakers: set[str]) -> list[tuple[str, str]]:
    """The sheets for a job. Only `speakers` get their whole sheet, and only a pair of speakers gets a pair sheet."""
    found, base = [], root / "sheets"
    text = story((base / "story" / f"{game}.md").read_text("utf8"), module) if (base / "story" / f"{game}.md").is_file() else ""
    found += [("The story in this area", text)] if text else []
    place = base / "places" / f"{game}_{module}.md"
    found += [("The place", place.read_text("utf8"))] if place.is_file() else []
    for who in cast:
        path = base / "characters" / f"{who}.md"
        if path.is_file():
            whole = path.read_text("utf8")
            found.append((f"Character sheet of {who}", whole) if who in speakers else (f"The body of {who}, who hardly speaks here", silent_part(whole)))
    for path in sorted((base / "pairs").glob("*-*.md")):
        if set(path.stem.split("-")) <= speakers:
            found.append((f"Pair sheet of {path.stem}", path.read_text("utf8")))
    return [(title, without_sources(text)) for title, text in found]


def deeper(text: str) -> str:
    """Moves the titles of a sheet two ranks down, so that they stay below the title of their chapter."""
    return re.sub(r"^(#{1,4}) ", r"##\1 ", text.strip(), flags=re.M)


def build(root: Path, job: str, out: Path, python: str) -> str:
    base = sqlite3.connect(root / "state.db")
    row = base.execute("select game, module, scenes_json from jobs where job_id = ?", (job,)).fetchone()
    base.close()
    if row is None:
        raise KeyError(f"there is no job {job}")
    game, module, scenes = row[0], row[1], json.loads(row[2])
    facts = {s["scene"]: read(root / s["facts_path"]) for s in scenes}
    cast = list(dict.fromkeys(who for f in facts.values() for who in f["cast"]))
    lines = Counter(each["speaker"] for f in facts.values() for each in f["lines"] if each["voice_kind"] != "not_acted")
    speakers = {who for who, count in lines.items() if count >= SPEAKS}
    bodies = {c["body_type"] for f in facts.values() for c in f["cast"].values()}
    report = root / "jobs" / job / "heard.json"
    heard = by_voice(read(report)) if report.is_file() else {}
    moves = read(root / "catalogue.json")
    earlier = brief.build_before_md(job, game, cast, set(facts), root, root / "state.db")

    out.mkdir(parents=True, exist_ok=True)
    for name in facts:
        (out / name).mkdir(exist_ok=True)
    told = {"job": job, "catalogue": str(root / "catalogue.json"), "scenes": {s["scene"]: str(root / s["facts_path"]) for s in scenes}}
    told |= {"heard": str(report)} if report.is_file() else {}
    (out / "job.json").write_text(json.dumps(told, indent=1) + "\n", "utf8")

    told_scenes, tables = [], {}
    for name, f in facts.items():
        first = tables.setdefault(floor(f), name)
        told_scenes.append(scene(name, f, heard, None if first == name else f"### Spots\nThey are the same as in {first}."))

    files = "\n".join(f"- `{out / name / 'draft.json'}`" for name in facts)
    chapters = [
        (HERE / "WRITER.md").read_text("utf8").strip(),
        craft(),
        (HERE / "DRAFT.md").read_text("utf8").strip(),
        "# The catalogue of movements\n\nLook here before you invent one.\n\n" + catalogue(moves["moves"], bodies),
        f"# This job, {job}\n\nWrite these files:\n\n{files}\n\nCheck them with this command:\n\n`{python} {HERE / 'draft.py'} {out / 'job.json'}`",
        "## Movements that come too often\n\n" + overused(read(root / "overused.md"), cast),
        *(f"## {title}\n\n{deeper(text)}" for title, text in sheets(root, game, module, cast, speakers)),
        "## Scenes that are finished already\n\n" + deeper(earlier),
        *told_scenes,
    ]
    text = "\n\n".join(chapters) + "\n"
    (out / "packet.md").write_text(text, "utf8")
    return text


def main() -> int:
    ask = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ask.add_argument("job")
    ask.add_argument("--root", type=Path, required=True)
    ask.add_argument("--out", type=Path, required=True)
    ask.add_argument("--python", default=sys.executable)
    given = ask.parse_args()
    text = build(given.root.resolve(), given.job, given.out.resolve(), given.python)
    print(f"{given.job}: {len(text.encode()) / 1000:.0f} KB, {text.count(chr(10))} lines")
    return 0


if __name__ == "__main__":
    sys.exit(main())
