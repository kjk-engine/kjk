"""Moves the word numbers of directed scenes to new line files, after a rule for words in tools/face_lines has changed.

    python renumber.py LINES [--root ~/kjk-scenes] [--apply]

LINES holds the new line files, as `<voice>.json` or `<game>/<voice>.json`. A scene names the words of its facts file by
number. The program compares these words with the new ones. Where they differ, it moves every number in the scene, its
draft, its three parts and the listening report to the same word as before. The facts get the new words with their times.

Without --apply it only counts. With --apply it keeps the old files in `before_renumber`, and it refuses to start while
a job runs. It tells `state.db` about the new facts, so no scene counts as out of date. A second run changes nothing.
"""

import argparse
import hashlib
import json
import re
import sqlite3
import sys
import unicodedata
from difflib import SequenceMatcher
from pathlib import Path
from typing import NamedTuple

from check_scene import check

MOMENTS = ("at", "until", "lands_on", "hold_until", "from", "to")
LISTS = ("stress", "unspoken_words")
PARTS = ("draft.json", "body.json", "face.json", "camera.json", "scene.json")
BACKUP = "before_renumber"


class Change(NamedTuple):
    """What happens to the words of one line."""

    before: int  # how many words the line had
    words: list  # the new ones with their times
    same: dict[int, int]  # the new number of each word that is still there
    near: dict[int, int]  # for every other word, the number of the one that is nearest to it


def plain(word: str) -> str:
    """The letters and digits alone. The old rules kept the apostrophe of "goin'", and the new ones take accents away."""
    return "".join(c for c in unicodedata.normalize("NFKD", word.lower()) if c.isalnum())


def change(old: list, new: list) -> Change | None:
    """`old` and `new` are the words of a line with their times. Without a difference there is nothing to do."""
    a, b = [plain(word[0]) for word in old], [plain(word[0]) for word in new]
    if a == b or not new:
        return None
    same = {i + k: j + k for i, j, many in SequenceMatcher(None, a, b, autojunk=False).get_matching_blocks() for k in range(many)}
    near, whole = {}, dict(same)
    for i in range(len(old)):
        if i in same:
            continue
        first = max((j for k, j in whole.items() if k < i), default=-1) + 1
        last = min((j for k, j in same.items() if k > i), default=len(new))
        away = lambda j: abs(new[j][1] - old[i][1])
        # The old rules left out digits, so "T3" was "T" and "4D4" was "D".
        longer = [j for j in range(first, last) if a[i] and a[i] in b[j] and re.search(r"\d", b[j])]
        if longer:
            whole[i] = min(longer, key=away)
        else:
            near[i] = min(range(max(first - 1, 0), min(last + 1, len(new))), key=away)
    # A word that is still there keeps its spelling, because the facts have its accents.
    spelled = {j: old[i][0] for i, j in same.items()}
    return Change(len(old), [[spelled.get(j, word[0]), word[1], word[2]] for j, word in enumerate(new)], whole, near)


class Moved:
    """Gives every number in a part of a file its new value, and counts them."""

    def __init__(self):
        self.cues, self.lost = 0, []

    def number(self, at: int, to: Change, place: str) -> int:
        self.cues += 1
        if at in to.same:
            return to.same[at]
        self.lost.append(f"{place}: word {at} is not there any more")
        return to.near.get(at, len(to.words) - 1)

    def walk(self, part, to: Change, place: str):
        if isinstance(part, list):
            for each in part:
                self.walk(each, to, place)
        if not isinstance(part, dict):
            return
        for key, value in part.items():
            if key in LISTS and isinstance(value, list):
                # Nobody can stress a word that is not there, or leave it out.
                part[key] = list(dict.fromkeys(to.same[at] for at in value if at in to.same))
                self.cues += len(value)
                self.lost += [f"{place} {key}: word {at} is not there any more" for at in value if at not in to.same]
            elif key in MOMENTS and type(value) is int:
                part[key] = self.number(value, to, f"{place} {key}")
            elif key == "changes" and isinstance(value, list):
                for each in value:
                    if type(each.get("word")) is int:
                        each["word"] = self.number(each["word"], to, f"{place} {key}")
            else:
                self.walk(value, to, place)


def digest(facts: dict) -> str:
    """As facts.py counts it."""
    bare = {**facts, "meta": {key: value for key, value in facts["meta"].items() if key != "facts_digest"}}
    text = json.dumps(bare, sort_keys=True, ensure_ascii=False, separators=(",", ":"))
    return "sha256:" + hashlib.sha256(text.encode("utf8")).hexdigest()[:32]


def sha(raw: bytes) -> str:
    return "sha256:" + hashlib.sha256(raw).hexdigest()


class Production:
    def __init__(self, root: Path, lines: Path):
        self.root, self.lines = root, lines
        self.files: dict[Path, bytes] = {}  # the new content of each file that changes
        self.facts: list[tuple[str, str]] = []  # the digests of each facts file, before and after
        self.moved, self.odd, self.count, self.scenes = Moved(), [], 0, 0

    def write(self, path: Path, data):
        old = path.read_text("utf8")
        indent = re.match(r"[\[{]\n( *)", old)
        self.files[path] = (json.dumps(data, ensure_ascii=False, indent=len(indent[1]) if indent else None) + "\n").encode("utf8")

    def new_words(self, game: str, voice: str) -> list:
        for path in (self.lines / game / f"{voice}.json", self.lines / f"{voice}.json"):
            if path.is_file():
                return json.loads(path.read_text("utf8"))["words"]
        return []

    def change_facts(self, path: Path, counted: bool) -> tuple[dict[str, Change], dict[str, Change], tuple[str, str]]:
        """The changes of a facts file by the number of the line and by recording, and its own digest before and after."""
        raw = path.read_bytes()
        facts, nodes, voices = json.loads(raw), {}, {}
        for line in facts["lines"]:
            if line.get("voice") and line["voice_kind"] == "spoken" and line["words"]:
                if to := change(line["words"], self.new_words(facts["meta"]["game"], line["voice"])):
                    nodes[line["node"]] = voices[line["voice"]] = to
                    line["words"] = to.words
        before = facts["meta"].get("facts_digest")
        if nodes:
            facts["meta"]["facts_digest"] = digest(facts)
            self.write(path, facts)
            if counted:
                self.facts.append((sha(raw), sha(self.files[path])))
                self.count += len(nodes)
                self.scenes += 1
        return nodes, voices, (before, facts["meta"].get("facts_digest"))

    def change_scene(self, path: Path, nodes: dict[str, Change], digests: tuple[str, str]):
        """A scene has a list of lines, and a draft and the three parts have an object with the lines by their number."""
        scene = json.loads(path.read_text("utf8"))
        lines = scene.get("lines", {})
        lines = lines if isinstance(lines, dict) else {line["node"]: line for line in lines}
        place = path.relative_to(self.root).as_posix()
        if any(lines[node].get("words", to.before) != to.before for node, to in nodes.items() if node in lines):
            self.odd.append(f"{place} was made from other facts and stays as it is")
            return
        for node, to in nodes.items():
            if node in lines:
                self.moved.walk(lines[node], to, f"{place} {node}")
                if "words" in lines[node]:
                    lines[node]["words"] = len(to.words)
        meta = scene.get("meta", {})
        if meta.get("facts_digest") == digests[0] and "facts_digest" in meta:
            meta["facts_digest"] = digests[1]
        self.write(path, scene)

    def job(self, name: str, scenes: list[dict]):
        folder, voices = self.root / "jobs" / name, {}
        for scene in scenes:
            path = self.root / scene["facts_path"]
            if not path.is_file():
                continue
            nodes, heard, digests = self.change_facts(path, True)
            voices |= heard
            finished = self.root / "direction" / path.relative_to(self.root / "facts")
            if nodes and finished.is_file():
                self.change_scene(finished, nodes, digests)
            own = folder / scene["scene"] / "facts.json"
            if own.is_file():
                nodes, heard, digests = self.change_facts(own, False)
                voices |= heard
            for part in PARTS:
                if nodes and (own.parent / part).is_file():
                    self.change_scene(own.parent / part, nodes, digests)
        report = folder / "heard.json"
        if voices and report.is_file():
            told = json.loads(report.read_text("utf8"))
            for entry in told:
                if to := voices.get(entry["voice"]):
                    self.moved.walk(entry, to, f"jobs/{name}/heard.json {entry['voice']}")
            self.write(report, told)

    def new_faults(self) -> list[str]:
        """What the check of a finished scene finds now and did not find before."""
        catalogue, found = json.loads((self.root / "catalogue.json").read_text("utf8")), []
        for path in self.files:
            if self.root / "direction" not in path.parents:
                continue
            facts = self.root / "facts" / path.relative_to(self.root / "direction")
            old = check(*(json.loads(each.read_text("utf8")) for each in (path, facts)), catalogue)[0]
            new = check(*(json.loads(self.files.get(each) or each.read_bytes()) for each in (path, facts)), catalogue)[0]
            found += [f"{path.stem} {place}: {what}" for place, what in new if (place, what) not in old]
        return found

    def apply(self, base: sqlite3.Connection):
        for path in self.files:
            kept = self.root / BACKUP / path.relative_to(self.root)
            if not kept.exists():
                kept.parent.mkdir(parents=True, exist_ok=True)
                kept.write_bytes(path.read_bytes())
        # Everything is ready beside its place before the first file changes, so a full disk leaves nothing half done.
        for path, raw in self.files.items():
            path.with_name(path.name + ".new").write_bytes(raw)
        for path in self.files:
            path.with_name(path.name + ".new").replace(path)
        with base:
            base.executemany("update scene_inputs set facts_digest = ? where facts_digest = ?", [(new, old) for old, new in self.facts])


def main() -> int:
    ask = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ask.add_argument("lines", type=Path)
    ask.add_argument("--root", type=Path, default=Path.home() / "kjk-scenes")
    ask.add_argument("--apply", action="store_true")
    given = ask.parse_args()
    root = given.root.resolve()
    base = sqlite3.connect(root / "state.db")
    jobs = base.execute("select job_id, state, scenes_json from jobs order by job_id").fetchall()
    running = [name for name, state, _ in jobs if state == "running"]
    if running and given.apply:
        print(f"{len(running)} jobs run now, such as {running[0]}. Wait until they are finished.")
        return 1
    all_of_it = Production(root, given.lines.resolve())
    for name, _, scenes in jobs:
        all_of_it.job(name, json.loads(scenes))
    moved, faults = all_of_it.moved, all_of_it.new_faults()
    print(f"{all_of_it.count} lines in {all_of_it.scenes} scenes have other words. {moved.cues} numbers in {len(all_of_it.files)} files move.")
    for title, rows in (("numbers without their word", moved.lost), ("files from other facts", all_of_it.odd), ("new faults of finished scenes", faults)):
        print(f"{len(rows)} {title}", *rows, sep="\n  ")
    if given.apply:
        all_of_it.apply(base)
        print(f"done, and the old files are in {root / BACKUP}")
    base.close()
    return 0


if __name__ == "__main__":
    sys.exit(main())
