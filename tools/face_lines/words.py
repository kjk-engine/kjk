"""What a speaker says and with which sounds: takes the notes of the writers out of a text, cuts it into words, and looks up their sounds.

    python words.py "the text"        prints the words with their sounds

The dictionary of the Carnegie Mellon University knows English. `words.txt` has the names and the noises of the two games, which it does not
know. Some words can be said in several ways, such as "250" or "read". `sounds_of` then gives all of them, and `speech.align` keeps the one
that the recording fits best.
"""
from __future__ import annotations

import re
import sys
import unicodedata
from functools import lru_cache
from pathlib import Path

# Noises that a writer puts between stars or round brackets. Every other word between stars is a word that the speaker stresses.
NOISES = set(
    "ahem beep blaster chuckle chuckles click cough coughs cries gasp gasps groan groans growl grumble grumbles grunt grunts gulp hic hushed "
    "laugh laughs laughter moan pause rattle scoff shock shrug sigh sighs snarl sniff snort sob sobs wheeze whisper whispers whistle wink "
    "yawn yawns zzzt".split()
)
NOTE = r"\*[^*]{1,60}\*|\([^()]{1,40}\)"
# "Jedi", "Bastila's", "HK", "47", "1,000", "2.3", "98%".
WORD = r"\d{1,3}(?:,\d{3})+%?|\d+\.\d+%?|[^\W_]+(?:'[^\W_]+)*%?"
VOWELS = {"AA", "AE", "AH", "AO", "AW", "AY", "EH", "ER", "EY", "IH", "IY", "OW", "OY", "UH", "UW"}
HISS, SOFT = {"S", "Z", "SH", "ZH", "CH", "JH"}, {"P", "T", "K", "F", "TH"}
# "Nobody'll" and "Jedi've".
ENDINGS = {"'ll": ["AH", "L"], "'d": ["D"], "'ve": ["AH", "V"], "'re": ["ER"]}
# More ways to say a word than this are not tried.
MOST_WAYS = 8

ONES = (
    "zero one two three four five six seven eight nine ten eleven twelve thirteen fourteen fifteen sixteen seventeen eighteen nineteen".split()
)
TENS = "twenty thirty forty fifty sixty seventy eighty ninety".split()


def is_note(inside: str) -> bool:
    """Whether the text between two stars or brackets is a noise and not something that the speaker says."""
    return any(word in NOISES for word in re.findall(r"[a-z]+", inside.lower()))


def spoken(text: str) -> str:
    """The words that the speaker says, without the directions of the writer."""
    text = unicodedata.normalize("NFKD", text.replace("\u2019", "'"))
    text = "".join(c for c in text if not unicodedata.combining(c))
    # A direction can stand inside another one.
    before = None
    while before != text:
        before, text = text, re.sub(r"\{[^{}]*\}|\[[^\[\]]*\]|<[^<>]*>", " ", text)

    def noted(match):
        inside = match[0][1:-1]
        return " " if is_note(inside) else inside if match[0][0] == "*" else match[0]

    return " ".join(re.sub(NOTE, noted, text).split())


def cut(text: str) -> list[str]:
    """Each word of a text together with everything up to the next one."""
    begins = [match.start() for match in re.finditer(WORD, text)]
    return [text[a:b] for a, b in zip(begins, [*begins[1:], len(text)])]


@lru_cache(maxsize=1)
def dictionary():
    from g2p_en import G2p

    return G2p()


@lru_cache(maxsize=1)
def table() -> dict[str, list[str]]:
    """`words.txt`: a word, and the ways to say it with `|` between them. A way is either sounds or, after `=`, other words."""
    out = {}
    for row in (Path(__file__).parent / "words.txt").read_text(encoding="utf8").splitlines():
        if row and row[0] != "#":
            word, _, ways = row.partition(" ")
            out[word] = [way.strip() for way in ways.split("|")]
    return out


def plain(sounds: list[str]) -> list[str]:
    return [re.sub(r"\d", "", sound) for sound in sounds if sound.strip() and sound[0].isalpha()]


def known(word: str) -> list[list[str]]:
    """The ways to say a word that one of the two dictionaries has."""
    if word in table():
        out = []
        for way in table()[word]:
            if way[0] == "=":
                out.append([sound for part in way[1:].split() for sound in ways(part)[0]])
            else:
                out.append(way.split())
        return out
    book = dictionary()
    if word in book.homograph2features:
        return [plain(way) for way in book.cmu.get(word, [])] or [plain(book(word))]
    return [plain(book.cmu[word][0])] if word in book.cmu else []


def with_s(way: list[str]) -> list[str]:
    return [*way, *(["IH", "Z"] if way[-1] in HISS else ["S"] if way[-1] in SOFT else ["Z"])]


@lru_cache(maxsize=None)
def ways(word: str) -> list[list[str]]:
    """The ways to say one word, each as a list of sounds."""
    low = word.lower()
    if re.search(r"\d", low):
        return number(low)[:MOST_WAYS]
    if word.isupper() and word in table():
        # "ID" is not "id".
        return [way.split() for way in table()[word]]
    found = known(low)
    if not found and re.search(r"(.)\1\1", low):
        # "Nooooo" and "Shhhh".
        found = known(re.sub(r"(.)\1\1+", r"\1\1", low)) or known(re.sub(r"(.)\1\1+", r"\1", low))
    ending = low[low.find("'") :] if "'" in low else ""
    if not found and ending in ENDINGS:
        found = [[*way, *ENDINGS[ending]] for way in known(low[: -len(ending)])]
    if not found and re.search(r"[^s]'?s$", low):
        found = [with_s(way) for way in known(re.sub(r"'?s$", "", low))]
    if not found:
        # "Hyperspace" is "hyper" and "space".
        halves = [(low[:at], low[at:]) for at in range(4, len(low) - 3)]
        found = next(([[*known(a)[0], *known(b)[0]]] for a, b in halves if known(a) and known(b)), [])
    return (found or [plain(dictionary()(low))])[:MOST_WAYS]


def say(number: int) -> list[str]:
    """The usual words for a number."""
    if number < 20:
        return [ONES[number]]
    if number < 100:
        return [TENS[number // 10 - 2], *([ONES[number % 10]] if number % 10 else [])]
    for size, name in ((1_000_000, "million"), (1000, "thousand"), (100, "hundred")):
        if number >= size:
            return [*say(number // size), name, *(say(number % size) if number % size else [])]
    raise ValueError(number)


def readings(digits: str) -> list[list[str]]:
    """The ways to read a row of digits aloud."""
    one_by_one = [ONES[int(digit)] for digit in digits]
    if digits[0] == "0":
        return [one_by_one, ["oh" if word == "zero" else word for word in one_by_one]]
    value = int(digits)
    out = [say(value)]
    if 100 <= value < 1000 or (value >= 1000 and out[0][0] == "one" and value % 1000 == 0):
        if out[0][0] == "one":
            out.append(["a", *out[0][1:]])
        if value % 100 and value < 1000:
            out.append([*say(value // 100), "hundred", "and", *say(value % 100)])
    if len(digits) == 3 and value % 100:
        # "One twenty-six" and "three oh five".
        rest = say(value % 100)
        out.append([ONES[value // 100], *(["oh"] if value % 100 < 10 else []), *rest])
    if len(digits) == 4 and value % 1000:
        rest = say(value % 100) if value % 100 else ["hundred"]
        out.append([*say(value // 100), *rest])
    if len(digits) > 1:
        out.append(one_by_one)
    return out


def number(word: str) -> list[list[str]]:
    """The ways to say a word with digits, such as "47", "1,000", "2.3", "98%", "T3's" or "4D4"."""
    last = ["percent"] if word.endswith("%") else []
    owner = re.search(r"'s$", word)
    word = re.sub(r"'s$|%$|,", "", word)
    said = [[]]
    for part in re.findall(r"\d+|[a-z]+|\.", word):
        if part == ".":
            more = [["point"]]
        elif part.isdigit():
            more = readings(part)
        else:
            more = [["ay" if letter == "a" else letter for letter in part]]
        said = [[*a, *b] for a in said for b in more]
    out = [[sound for each in [*row, *last] for sound in ways(each)[0]] for row in said]
    return [with_s(way) for way in out] if owner else out


def stammers(text: str, found: list[re.Match], n: int) -> bool:
    """Whether a word is a stammer, such as the first "W" of "W-w-wait". The "on" of "one-on-one" is not."""
    word, after = found[n][0].lower(), found[n + 1] if n + 1 < len(found) else None
    if not (after and word.isalpha() and len(word) < 3 and text[found[n].end() : after.start()] == "-"):
        return False
    joined = n and text[found[n - 1].end() : found[n].start()] == "-"
    # Nor is "Ha-ha".
    begins = after[0].lower().startswith(word) and (len(word) == 1 or after[0].lower() != word)
    return begins and (not joined or word.startswith(found[n - 1][0].lower()))


def sounds_of(text: str) -> list[tuple[str | None, list[list[str]]]]:
    """The words of a text with the ways to say them. Punctuation is a word without sounds."""
    found = list(re.finditer(rf"{WORD}|[.,!?;:]+", text))
    out = []
    for n, match in enumerate(found):
        word = match[0]
        if not word[0].isalnum():
            out.append((None, []))
            continue
        if stammers(text, found, n):
            # The beginning of the word that follows, alone or with a short vowel ("nuh-nothing").
            whole = next(k for k in range(n + 1, len(found)) if not stammers(text, found, k))
            first = ways(found[whole][0])[0]
            until = next((k for k, sound in enumerate(first) if sound in VOWELS), len(first))
            out.append((word, [first[:until], [*first[:until], "AH"]] if until else [first[:1]]))
        else:
            # "'em" and "goin'" have an entry of their own.
            low = word.lower()
            clipped = [f"'{low}"] if text[: match.start()].endswith("'") else []
            clipped += [f"{low}'"] if text[match.end() :].startswith("'") else []
            out.append((word, next((known(name) for name in clipped if name in dictionary().cmu), None) or ways(word)))
    return out


if __name__ == "__main__":
    for word, said in sounds_of(spoken(" ".join(sys.argv[1:]))):
        if word:
            print(f"{word:16}", " | ".join(" ".join(way) for way in said))
