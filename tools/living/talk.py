"""Makes conversations (DLGs of KOTOR II) from a file of lines and answers
(`talks`), and from the lines that people say in passing (`remarks`).

`spoken` names the conversations, each with the row of `alienvo.2da` whose
speech is heard in it. `start` names the lines it can begin with. A
`[line.<name>]` has its `text`, how it `sounds` (a row of `emotion.2da`), how
the speaker `moves` (a row of `dialoganimations.2da`), the `answers` to choose from and what it `does`, an `[answer.<name>]` the lines
it leads `to`, of which the first that may be said is. `if` and `unless` name
a script that decides whether an answer or a line may be said.
"""
import tomllib

import gff

NOBODY = 0xFFFFFFFF
MOVES = {"talks": 10038, "insists": 10040, "nods": 10466, "points": 10468}
EMOTIONS = {"angry": 1, "angry_short": 2, "comment_long": 3, "comment": 4}


def asks(entry):
    script, number = entry.get("if") or entry.get("unless") or ("", 0)
    return [("Active", "resref", script), ("Param1", "int", number), ("Not", "byte", int("unless" in entry))]


def links(names, numbers, of):
    """The way to each of `names`, which are names or `{line = name, ...}`."""
    found = []
    for name in names:
        entry = name if isinstance(name, dict) else {"line": name}
        asked = entry if "if" in entry else of[entry["line"]]
        found.append((len(found), [("Index", "dword", numbers[entry["line"]]), *asks(asked), ("IsChild", "byte", 0)]))
    return found


def node(number, entry, way, to):
    does = [("", 0)] * 2
    for at, call in enumerate(entry.get("does", [])):
        does[at] = call
    return (number, [
        ("Speaker", "string", ""),
        ("Listener", "string", ""),
        ("Text", "text", entry["text"]),
        ("VO_ResRef", "resref", entry.get("voice", "")),
        ("Sound", "resref", ""),
        ("Script", "resref", does[0][0]),
        ("ActionParam1", "int", does[0][1]),
        ("Script2", "resref", does[1][0]),
        ("ActionParam1b", "int", does[1][1]),
        ("Delay", "dword", NOBODY),
        ("WaitFlags", "dword", 0),
        ("CameraAngle", "dword", 0),
        ("AnimList", "list", [(0, [("Participant", "string", "OWNER"), ("Animation", "word", MOVES[move])])
                              for move in [entry.get("moves")] if move]),
        ("Emotion", "int", EMOTIONS.get(entry.get("sounds"), 0)),
        (way, "list", to),
    ])


def conversation(race, said, replied, start):
    return gff.write("DLG ", [
        ("DelayEntry", "dword", 0),
        ("DelayReply", "dword", 0),
        ("ConversationType", "int", 0),
        ("AlienRaceOwner", "int", race),
        ("Skippable", "byte", 1),
        ("EndConversation", "resref", ""),
        ("EndConverAbort", "resref", ""),
        ("EntryList", "list", said),
        ("ReplyList", "list", replied),
        ("StartingList", "list", start),
    ])


def talks(source):
    """The conversations of `source`, by name."""
    with open(source, "rb") as file:
        plan = tomllib.load(file)
    lines, answers = plan["line"], plan["answer"]
    line_at, answer_at = ({name: at for at, name in enumerate(of)} for of in (lines, answers))
    said = [node(at, line, "RepliesList", links(line.get("answers", []), answer_at, answers))
            for at, line in enumerate(lines.values())]
    replied = [node(at, answer, "EntriesList", links(answer["to"], line_at, lines))
               for at, answer in enumerate(answers.values())]
    return {name: conversation(race, said, replied, links(plan["start"], line_at, lines))
            for name, race in plan["spoken"].items()}


def remarks(lines):
    """The conversation that has the `lines` of `remarks.toml`, each of which
    is said by itself."""
    said = [node(at, {"text": line["says"], **line}, "RepliesList", []) for at, line in enumerate(lines)]
    return conversation(0, said, [], links(range(len(lines)), range(len(lines)), lines))


def remarks_of(lines, tongue, voice, temper):
    """The numbers of those of the `lines` that somebody says, by what they
    are said on: one with a `tongue` of `voices.toml` (and the `voice` it has
    there) and a `temper`."""
    own = [(at, line) for at, line in enumerate(lines)
           if temper in line["tempers"] and (line["tongue"] == tongue if "voice" in line else "remark" in voice)]
    return {on: [at for at, line in own if on in line["on"]] for on in sorted({on for _, line in own for on in line["on"]})}
