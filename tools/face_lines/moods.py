"""How the parts of many lines are meant, asked from agents in batches.

    python moods.py ask LIST.jsonl LINES_FOLDER ROOM [--per 120]     writes ROOM/task.md and ROOM/batch_NN.txt
    python moods.py read LINES_FOLDER ROOM                           puts ROOM/answer_NN.txt into the line files as `moods`
    python moods.py score LIST.jsonl ROOM [ROOM]                     compares the answers with the directions of the writers

An agent reads the text of a line, what was said before it, and how loud, how high and how quick each phrase is spoken. It answers with
the feelings of each phrase. `--hide` leaves out the directions of the writers, so that `score` can use them as a test.
"""
from __future__ import annotations

import argparse
import collections
import json
import re
from pathlib import Path
from typing import NamedTuple

import numpy as np

FEELINGS = (
    "smile polite shy smirk happy grin laughing sad angry afraid surprised disgusted contempt pain".split()
)
WAYS = "recalls hesitates orders threatens confides mocks formal".split()
# Phrases are parts of a line between pauses of at least this many seconds. A shorter phrase than the second number belongs to the one
# before it, unless that one is longer than the third.
PAUSE_S, SHORT_S, LONG_S = 0.16, 0.5, 3.0
# How much louder (dB), higher (semitones), quicker and slower (words a second) than usual a phrase has to be for a note about it.
LOUD, HIGH, QUICK, SLOW = 2.5, 1.4, 4.6, 2.2
# The usual loudness of a phrase against the loudest syllables of its recording, in dB.
USUAL_LOUD = -9
# A speaker with fewer lines than this has no usual voice yet.
KNOWN = 5

TASK = """# How are these lines meant?

You read lines of dialogue from a role-playing game. Each `batch_NN.txt` has one line of dialogue per row. For every row you decide what the face of the speaker shows, phrase by phrase, like a director who prepares an actor.

A row looks like this:

`ID | speaker | what was said before | [0 loud+2 high+3] First words, [6 loud-9 high-2 slow] next words.`

The number in brackets is the number of the word with which that phrase begins. Then comes what was measured in the voice: how much louder (dB) and higher (semitones) than usual for this speaker, and whether it is quick or slow. A `{note}` is a direction of the writer. It counts more than your own guess.

For every row write one row into `answer_NN.txt`:

`ID | 0 sad .4 recalls ; 6 angry .5`

- Each part begins with a word number from the brackets (always one for 0). Add another part only where the feeling clearly changes. Most rows need one or two parts, and long rows up to four.
- Then one or two feelings with a strength from .1 to 1. The feelings are: smile (warm), polite (a small smile out of politeness, and only if the voice is friendly), shy, smirk (teases or enjoys an own joke), happy, grin, laughing, sad, angry, afraid (also worried, nervous), surprised, disgusted, contempt (openly looks down on someone), pain. Write `calm` with no number for a neutral, matter-of-fact phrase.
- Strengths: .2 a hint, .4 clearly there, .6 strong, .8 very strong, 1 at the limit. Real people hold back. Most dialogue lies between .2 and .5. Loud, high and quick phrases are stronger, and quiet, low and slow ones are weaker or sad.
- Then, only if it fits, one way: recalls (sees something of the past again), hesitates (searches for words, is unsure), orders, threatens, confides (quiet, secret or intimate), mocks, formal (keeps a serious face, as most guards, officers, officials and droids do on duty).
- The program hears a laugh in the recording and plays it by itself. For words such as "ha ha" or "heh", write the feeling behind the laugh, for example happy, contempt or sad.
- Being polite does not mean smiling. Someone who is polite only because it is their duty is `calm formal`. Most guards are like this, and a smile is never their usual face. A guard whose voice is friendly may smile. Such a line has `smile` or `polite` and not `formal`.
- A smirk and contempt lift one side of the mouth. They look like a caricature when they come often. Use them only where the voice clearly has them. A cool, dry or bored phrase is `calm`, or a weak `angry` if it is hostile.

Answer every row and invent no others. Read the rows yourself and judge by their meaning. Do not write a program that guesses from single words. Write only the files `answer_NN.txt` in this folder.
"""


class Phrase(NamedTuple):
    word: int
    loud: float
    high: float
    quick: float
    long: float


def read_list(path: Path) -> list[dict]:
    return [json.loads(row) for row in path.open(encoding="utf8")]


def phrases(line: dict) -> list[Phrase]:
    """The phrases of a line that begin at different words, and how each is spoken."""
    ends = [*line["sounds"], ["SIL", line["length"]]]
    spans: list[list[float]] = []
    for (name, begin), (_, end) in zip(ends, ends[1:]):
        if name == "SIL":
            continue
        if spans and begin - spans[-1][1] < PAUSE_S:
            spans[-1][1] = end
        else:
            spans.append([begin, end])
    times = np.arange(len(line["loudness"])) / line["rate"]
    middles = [(begin + end) / 2 for _, begin, end in line["words"]]
    out: list[Phrase] = []
    for begin, end in spans:
        word = next((i for i, at in enumerate(middles) if at >= begin - 0.02), None)
        inside = (times >= begin) & (times <= end)
        if word is None or not inside.any() or (out and word <= out[-1].word):
            continue
        said = sum(begin <= at <= end for at in middles)
        loud, high = (float(np.median(np.array(line[key])[inside])) for key in ("loudness", "pitch"))
        found = Phrase(word, loud, high, said / max(end - begin, 0.2), end - begin)
        if out and found.long < SHORT_S and out[-1].long < LONG_S:
            out[-1] = out[-1]._replace(long=out[-1].long + found.long)
        else:
            out.append(found)
    return [out[0]._replace(word=0), *out[1:]] if out else []


def speaker(row: dict) -> str:
    """Whose voice it is. The recordings of KOTOR name the speaker after the module, and those of KOTOR II before the number."""
    voice = row["voice"]
    named = re.match(r"n(?:m\d\d[a-z]{2}|glob[a-z])([a-z0-9]{4})", voice)
    named = named or re.match(r"(?:\d{3}|glo|gbl)\d*([a-z]\w*?)_?\d{2,4}$", voice)
    return named[1] if named else (row["speaker"] or row["talk"].split(":")[-1]).lower()


def directions(text: str) -> list[str]:
    return re.findall(r"\{([^}]*)\}", text) + re.findall(r"\*(\w+)\*", text)


def ask(rows: list[dict], lines: Path, room: Path, per: int, hide: bool):
    room.mkdir(parents=True, exist_ok=True)
    have = {}
    usual = collections.defaultdict(list)
    for row in rows:
        path = lines / f"{row['voice']}.json"
        if path.exists():
            line = have[row["voice"]] = json.loads(path.read_text(encoding="utf8"))
            usual[speaker(row)].append((line["hz"], line["level"]))
    out = []
    for row in rows:
        line = have.get(row["voice"])
        parts = phrases(line) if line and line["words"] else []
        if not parts:
            continue
        louder = higher = 0.0
        known = usual[speaker(row)]
        if len(known) >= KNOWN:
            hz, level = np.median(np.array(known), 0)
            higher = 12 * np.log2(max(line["hz"], 60) / max(hz, 60))
            louder = line["level"] - level
        words = re.findall(r"[A-Za-z']+[^A-Za-z']*", line["text"])
        if len(words) != len(line["words"]):
            words = [f"{word[0]} " for word in line["words"]]
        said = ""
        for part, after in zip(parts, [*[p.word for p in parts[1:]], len(words)]):
            loud, high = part.loud - USUAL_LOUD + louder, part.high + higher
            note = f" loud{loud:+.0f}" if abs(loud) > LOUD else ""
            note += f" high{high:+.0f}" if abs(high) > HIGH else ""
            note += " quick" if part.quick > QUICK else " slow" if part.quick < SLOW else ""
            said += f"[{part.word}{note}] {''.join(words[part.word : after]).strip()} "
        notes = "" if hide else "".join(f"{{{note}}} " for note in directions(row["text"]))
        who = row["speaker"] or row["talk"].split(":")[-1]
        out.append(f"{row['voice']} | {who} | {row['before'][:110]} | {notes}{said.strip()}")
    (room / "task.md").write_text(TASK, encoding="utf8")
    batches = range(0, len(out), per)
    for number, first in enumerate(batches, 1):
        (room / f"batch_{number:03d}.txt").write_text("\n".join(out[first : first + per]) + "\n", encoding="utf8")
    print(len(out), "rows in", len(batches), "batches")


def answers(room: Path) -> tuple[dict[str, list[dict]], int]:
    """What the agents answered for each recording, and how many parts nobody can read."""
    out, unread = {}, 0
    for path in sorted(room.glob("answer_*.txt")):
        for row in path.read_text(encoding="utf8").splitlines():
            voice, bar, parts = row.partition("|")
            moods = []
            for part in parts.split(";") if bar else []:
                said = part.replace(",", " ").split()
                if not said or not said[0].isdigit():
                    unread += 1
                    continue
                mood: dict = {"at": int(said[0]), "feel": {}}
                for name, after in zip(said[1:], [*said[2:], ""]):
                    if name in FEELINGS:
                        strength = float(after) if re.fullmatch(r"\d*\.?\d+", after) else 0.4
                        mood["feel"][name] = round(min(1.0, max(0.1, strength)), 2)
                    elif name in WAYS:
                        mood["way"] = name
                moods.append(mood)
            if moods:
                out[voice.strip().strip("`")] = moods
    return out, unread


def read(lines: Path, room: Path):
    found, unread = answers(room)
    count = 0
    for voice, moods in found.items():
        path = lines / f"{voice}.json"
        if path.exists():
            line = json.loads(path.read_text(encoding="utf8"))
            line["moods"] = [mood for mood in moods if mood["at"] < max(1, len(line["words"]))]
            path.write_text(json.dumps(line), encoding="utf8")
            count += 1
    print(count, "lines have moods,", unread, "parts could not be read")


# The directions of the writers as families of feelings, for `score`.
FAMILIES = {
    "warm": ("smile", "polite", "shy", "happy", "grin", "laughing"),
    "dry": ("smirk", "contempt"),
    "angry": ("angry", "disgusted"),
    "sad": ("sad", "pain"),
    "afraid": ("afraid",),
    "surprised": ("surprised",),
}
DIRECTED = {
    "warm": r"warm|happy|cheer|friendl|\bkind(?! of)|gentl|smil|excit|glad|proud|grateful|laugh|chuckl|sooth|polite",
    "dry": r"sarcas|scoff|dismiss|amus|teas|smirk|sneer|contempt|disdain|mock|smug|\bdry|wry|ironic|condescend|joking|scorn",
    "angry": r"pissed|angr|anger|irritat|annoy|furious|rage|harsh|bitter|frustrat|disgust|hiss|hostile|outrage|snap",
    "sad": r"\bsad|sorrow|regret|grie|tear|\bcr(y|ies|ying)\b|\bsob|mourn|depress|pain|hurt|weary|dying|weak",
    "afraid": r"afraid|scare|nervous|worri|panic|fright|fear|anxious|concern|terrif|uneasy",
    "surprised": r"surpris|shock|disbelie|stunned|amaz|startl",
}


def families(moods: list[dict], least=0.15) -> tuple[set[str], str | None]:
    """The families that an answer names, and the strongest one."""
    most: dict[str, float] = {}
    for mood in moods:
        for name, strength in mood["feel"].items():
            family = next(key for key, names in FAMILIES.items() if name in names)
            most[family] = max(most.get(family, 0.0), strength)
    named = {family for family, strength in most.items() if strength >= least}
    return named, max(most, key=most.__getitem__, default=None)


def score(rows: list[dict], rooms: list[Path]):
    noted = {}
    for row in rows:
        said = " ".join(re.findall(r"\{([^}]*)\}", row["text"])).lower()
        found = {family for family, pattern in DIRECTED.items() if re.search(pattern, said)}
        if found:
            noted[row["voice"]] = found
    given = [{voice: families(moods) for voice, moods in answers(room)[0].items()} for room in rooms]
    for room, answer in zip(rooms, given):
        both = [voice for voice in answer if voice in noted]
        if not both:
            print(room.name, "has no line with a direction about a feeling")
            continue
        among = np.mean([bool(noted[voice] & answer[voice][0]) for voice in both])
        strongest = np.mean([answer[voice][1] in noted[voice] for voice in both])
        chance = np.mean([[bool(noted[voice] & other[0]) for other in answer.values()] for voice in both])
        print(f"{room.name}: {len(answer)} answers, {len(both)} lines with a direction about a feeling.")
        print(f"  The answer names it in {among:.0%} and has it as the strongest feeling in {strongest:.0%}.", end=" ")
        print(f"The answers of other lines name it in {chance:.0%}.")
    if len(given) > 1:
        both = given[0].keys() & given[1].keys()
        same = np.mean([given[0][voice][1] == given[1][voice][1] for voice in both])
        print(f"Both rooms name the same strongest feeling in {same:.0%} of {len(both)} lines.")


if __name__ == "__main__":
    asks = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    does = asks.add_subparsers(dest="do", required=True)
    one = does.add_parser("ask")
    one.add_argument("list", type=Path)
    one.add_argument("lines", type=Path)
    one.add_argument("room", type=Path)
    one.add_argument("--per", type=int, default=120)
    one.add_argument("--hide", action="store_true")
    one = does.add_parser("read")
    one.add_argument("lines", type=Path)
    one.add_argument("room", type=Path)
    one = does.add_parser("score")
    one.add_argument("list", type=Path)
    one.add_argument("rooms", type=Path, nargs="+")
    given = asks.parse_args()
    if given.do == "ask":
        ask(read_list(given.list), given.lines, given.room, given.per, given.hide)
    elif given.do == "read":
        read(given.lines, given.room)
    else:
        score(read_list(given.list), given.rooms)
