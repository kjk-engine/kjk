"""Lists every voiced line in the conversations of KOTOR or KOTOR II.

    python games.py GAME_FOLDER OUT.jsonl

Each row of OUT.jsonl is one recording: where it is, who speaks, the text, the line that was said before it, and the direction that the
writer left in the text or in the comment. The script only reads the game's folder. OUT.jsonl holds text from the game, so it must not go
into the repository.
"""
from __future__ import annotations

import collections
import json
import os
import struct
import sys
from pathlib import Path
from typing import Iterator

# The number that the game's archives give a conversation file.
DLG = 2029
SOUND_FOLDERS = ("streamwaves", "streamvoice", "streamsounds")


def text_of(raw: bytes) -> str:
    return raw.split(b"\0")[0].decode("latin1")


class Texts:
    """The texts of `dialog.tlk`, each with the name of its recording."""

    def __init__(self, game: Path):
        self.raw = (game / "dialog.tlk").read_bytes()
        self.count, self.start = struct.unpack_from("<II", self.raw, 12)

    def __getitem__(self, number) -> tuple[str, str]:
        if not isinstance(number, int) or not 0 <= number < self.count:
            return "", ""
        _, sound, _, _, start, length, _ = struct.unpack_from("<I16sIIIIf", self.raw, 20 + 40 * number)
        start += self.start
        return self.raw[start : start + length].decode("cp1252", "replace"), text_of(sound).lower()


def gff(raw: bytes) -> dict:
    """What a GFF file holds, as dictionaries and lists."""
    structs, _, fields, _, labels, label_count, data, _, indices, _, lists, _ = struct.unpack_from("<12I", raw, 8)
    names = [text_of(raw[labels + 16 * i : labels + 16 * i + 16]) for i in range(label_count)]

    def numbers(at: int, count: int):
        return struct.unpack_from(f"<{count}I", raw, at)

    def field(i: int):
        kind, label, value = struct.unpack_from("<III", raw, fields + 12 * i)
        at = data + value
        if kind in (1, 3, 5):
            value = struct.unpack("<i", struct.pack("<I", value))[0]
        elif kind == 8:
            value = struct.unpack("<f", struct.pack("<I", value))[0]
        elif kind == 10:
            value = raw[at + 4 : at + 4 + numbers(at, 1)[0]].decode("cp1252", "replace")
        elif kind == 11:
            value = raw[at + 1 : at + 1 + raw[at]].decode("latin1")
        elif kind == 12:
            value = struct.unpack_from("<i", raw, at + 4)[0]
        elif kind == 14:
            value = whole(value)
        elif kind == 15:
            at = lists + value
            value = [whole(k) for k in numbers(at + 4, numbers(at, 1)[0])]
        elif kind not in (0, 2, 4):
            value = None
        return names[label], value

    def whole(i: int) -> dict:
        _, at, count = numbers(structs + 12 * i, 3)
        return dict(field(k) for k in ([at] if count == 1 else numbers(indices + at, count)))

    return whole(0)


def in_module(path: Path) -> Iterator[tuple[str, int, bytes]]:
    """The name, the kind and the bytes of each file in an ERF, MOD or RIM archive."""
    raw = path.read_bytes()
    if raw[:4] == b"RIM ":
        count, start = struct.unpack_from("<II", raw, 12)
        for i in range(count):
            name, kind, _, at, length = struct.unpack_from("<16sIIII", raw, start + 32 * i)
            yield text_of(name).lower(), kind & 0xFFFF, raw[at : at + length]
    elif raw[:4] in (b"ERF ", b"MOD "):
        count = struct.unpack_from("<I", raw, 16)[0]
        names, places = struct.unpack_from("<II", raw, 24)
        for i in range(count):
            name, _, kind, _ = struct.unpack_from("<16sIHH", raw, names + 24 * i)
            at, length = struct.unpack_from("<II", raw, places + 8 * i)
            yield text_of(name).lower(), kind, raw[at : at + length]


def in_game(game: Path) -> Iterator[tuple[str, bytes]]:
    """The conversations in the game's own archives, which `chitin.key` lists."""
    raw = (game / "chitin.key").read_bytes()
    archives, count, files, keys = struct.unpack_from("<IIII", raw, 8)
    names = []
    for i in range(archives):
        _, at, length, _ = struct.unpack_from("<IIHH", raw, files + 12 * i)
        names.append(text_of(raw[at : at + length]).replace("\\", "/"))
    wanted = collections.defaultdict(list)
    for i in range(count):
        name, kind, place = struct.unpack_from("<16sHI", raw, keys + 22 * i)
        if kind == DLG:
            wanted[place >> 20].append((text_of(name).lower(), place & 0xFFFFF))
    for archive, inside in wanted.items():
        raw = (game / names[archive]).read_bytes()
        table = struct.unpack_from("<I", raw, 16)[0]
        for name, i in inside:
            _, at, length, _ = struct.unpack_from("<IIII", raw, table + 16 * i)
            yield name, raw[at : at + length]


def recordings(game: Path) -> dict[str, str]:
    found = {}
    for folder in game.iterdir():
        if folder.name.lower() in SOUND_FOLDERS:
            for at, _, files in os.walk(folder):
                for name in files:
                    if name.lower().endswith(".wav"):
                        found.setdefault(name[:-4].lower(), f"{at}/{name}".replace("\\", "/"))
    return found


def conversations(game: Path) -> dict[str, bytes]:
    found = dict(in_game(game))
    modules = next((f for f in game.iterdir() if f.name.lower() == "modules"), None)
    for path in sorted(modules.iterdir()) if modules else []:
        if path.suffix.lower() not in (".rim", ".mod", ".erf"):
            continue
        area = path.name.split("_")[0].split(".")[0].lower()
        for name, kind, raw in in_module(path):
            if kind == DLG:
                found[f"{area}:{name}"] = raw
    return found


def lines(game: Path) -> Iterator[dict]:
    texts, sounds, seen = Texts(game), recordings(game), set()
    for name, raw in conversations(game).items():
        try:
            talk = gff(raw)
        except (struct.error, IndexError) as error:
            print("cannot read", name, error)
            continue
        entries, replies = talk.get("EntryList") or [], talk.get("ReplyList") or []
        # The answer of the player that leads to each line.
        before = {}
        for reply in replies:
            for link in reply.get("EntriesList") or []:
                before.setdefault(link.get("Index"), texts[reply.get("Text")][0])
        for i, entry in enumerate(entries):
            text, sound = texts[entry.get("Text")]
            voice = (entry.get("VO_ResRef") or entry.get("Sound") or sound or "").lower()
            if voice in seen or voice not in sounds or not text.strip():
                continue
            seen.add(voice)
            yield {
                "voice": voice,
                "wav": sounds[voice],
                "talk": name,
                "speaker": entry.get("Speaker") or "",
                "text": " ".join(text.split()),
                "before": " ".join(before.get(i, "").split())[:300],
                "comment": entry.get("Comment") or "",
            }


if __name__ == "__main__":
    game, out = Path(sys.argv[1]), Path(sys.argv[2])
    count = 0
    with out.open("w", encoding="utf8") as file:
        for line in lines(game):
            file.write(json.dumps(line, ensure_ascii=False) + "\n")
            count += 1
    print(count, "recordings of conversations")
