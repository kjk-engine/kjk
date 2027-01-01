"""Gives the example scene other words, moves its numbers, and looks whether each one still names the same word.

    python test_renumber.py
"""

import copy
import json
import sqlite3
import subprocess
import sys
import tempfile
from pathlib import Path

from check_scene import check
from renumber import change, digest, sha

HERE = Path(__file__).parent
SCENE, FACTS, MOVES = (
    json.loads((HERE / name).read_text("utf8"))
    for name in ("scene.example.json", "scene.example.facts.json", "catalogue.start.json")
)
DOCK = Path("example/dock_01/dock_tara/dock_tara_01.json")
HEARD = [
    {"voice": "dock_tara_01", "heard": True, "stress": [7], "unspoken_words": [], "changes": [{"word": 5, "what": "slower"}], "feels": [{"at": 4, "feel": {}}], "sounds": []},
    {"voice": "dock_tara_02", "heard": False},
]


def write(path: Path, data):
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps(data, ensure_ascii=False, indent=1) + "\n", "utf8")


def production(root: Path, state: str):
    """A small production with the example as its only job, and new line files in which E0 has two more words."""
    facts = copy.deepcopy(FACTS)
    facts["meta"]["facts_digest"] = digest(facts)
    scene = copy.deepcopy(SCENE)
    scene["lines"][0] |= {"stress": [7], "face": [{"who": "tara", "at": "start", "feel": {}}, {"who": "tara", "at": 4, "feel": {"angry": 0.2}}]}
    scene["meta"]["facts_digest"] = facts["meta"]["facts_digest"]
    write(root / "facts" / DOCK, facts)
    write(root / "direction" / DOCK, scene)
    write(root / "catalogue.json", MOVES)
    write(root / "jobs/dock/dock_tara_01/scene.json", scene)
    write(root / "jobs/dock/dock_tara_01/face.json", {"lines": {line["node"]: {"face": line["face"], "stress": line["stress"]} for line in scene["lines"]}})
    write(root / "jobs/dock/heard.json", HEARD)
    for line in facts["lines"]:
        words = copy.deepcopy(line["words"])
        if line["node"] == "E0":
            words[4:4] = [["47", 1.4, 1.5], ["3,000", 1.5, 1.58]]
        if line["voice"]:
            write(root / "lines" / f"{line['voice']}.json", {"words": words})
    base = sqlite3.connect(root / "state.db")
    base.execute("create table jobs (job_id text, state text, scenes_json text)")
    base.execute("create table scene_inputs (scene_key text, facts_digest text)")
    place = {"scene": "dock_tara_01", "facts_path": (Path("facts") / DOCK).as_posix()}
    base.execute("insert into jobs values ('dock', ?, ?)", (state, json.dumps([place])))
    base.execute("insert into scene_inputs values ('dock_tara_01', ?)", (sha((root / "facts" / DOCK).read_bytes()),))
    base.commit()
    base.close()


def run(root: Path, *more: str) -> tuple[int, str]:
    done = subprocess.run([sys.executable, HERE / "renumber.py", root / "lines", "--root", root, *more], capture_output=True, text=True, encoding="utf8")
    assert not done.stderr, done.stderr
    return done.returncode, done.stdout


def main():
    # A word that got a digit is the same word, and a noise that is gone leads to its neighbour.
    timed = lambda text: [[word, n / 2, n / 2 + 0.4] for n, word in enumerate(text.split())]
    to = change(timed("Ask T M about Naïve cough goin' home"), timed("Ask T3 M4 about Naive goin home now"))
    assert to.same == {0: 0, 1: 1, 2: 2, 3: 3, 4: 4, 6: 5, 7: 6} and to.near == {5: 5}, to
    assert [word[0] for word in to.words] == ["Ask", "T3", "M4", "about", "Naïve", "goin'", "home", "now"]
    assert change(timed("the same words"), timed("The same words")) is None

    with tempfile.TemporaryDirectory() as folder:
        root = Path(folder)
        production(root, "running")
        old = {path: path.read_bytes() for path in root.rglob("*.json")}
        assert "1 lines in 1 scenes" in run(root)[1] and run(root, "--apply")[0] == 1
        assert all(path.read_bytes() == raw for path, raw in old.items()), "nothing may change yet"

        (root / "state.db").unlink()
        production(root, "done")
        code, told = run(root, "--apply")
        assert code == 0 and "0 new faults" in told and "0 numbers without" in told, told
        read = lambda path: json.loads((root / path).read_text("utf8"))
        scene, facts, heard = read("direction" / DOCK), read("facts" / DOCK), read("jobs/dock/heard.json")
        first = scene["lines"][0]
        assert (first["words"], first["stress"], [cue["at"] for cue in first["face"]]) == (12, [9], ["start", 6])
        assert facts["lines"][0]["words"][9][0] == FACTS["lines"][0]["words"][7][0]
        assert scene["lines"][1:] == SCENE["lines"][1:], "the other lines stay"
        assert scene["meta"]["facts_digest"] == facts["meta"]["facts_digest"] == digest(facts)
        assert not check(scene, facts, MOVES)[0]
        assert read("jobs/dock/dock_tara_01/scene.json")["lines"] == scene["lines"]
        assert read("jobs/dock/dock_tara_01/face.json")["lines"]["E0"]["stress"] == [9]
        assert (heard[0]["stress"], heard[0]["changes"][0]["word"], heard[0]["feels"][0]["at"]) == ([9], 7, 6)
        base = sqlite3.connect(root / "state.db")
        assert base.execute("select facts_digest from scene_inputs").fetchone()[0] == sha((root / "facts" / DOCK).read_bytes())
        base.close()
        kept = root / "before_renumber"
        assert all((kept / path.relative_to(root)).read_bytes() == raw for path, raw in old.items() if (kept / path.relative_to(root)).exists())
        assert (kept / "direction" / DOCK).exists()
        assert "0 lines in 0 scenes" in run(root, "--apply")[1], "a second run changes nothing"
    print("the numbers move with their words")


if __name__ == "__main__":
    main()
