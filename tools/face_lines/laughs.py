"""Finds the laughs in a voice recording: when each begins and ends, how hard the character laughs, and when each "ha" comes.

    python laughs.py FILE.wav ["the text"]            prints the laughs
    python laughs.py LIST.jsonl LINES_FOLDER          finds them again for line files that exist already

Three things tell of a laugh. The text may spell it ("Ha ha!", "Heh."), the writer may ask for it ("*chuckle*", "{Laughs}"), or the
recording has one that nobody wrote down. A network that knows 527 kinds of sound decides about the last two (Audio Spectrogram
Transformer, https://github.com/YuanGongND/ast, BSD license). The mouth of the character does not speak a laugh. It opens and stays open
(docs/FACE.md).
"""
from __future__ import annotations

import json
import re
import sys
from functools import lru_cache
from pathlib import Path
from typing import NamedTuple

import numpy as np

import speech
from words import WORD, is_note, spoken

NETWORK = "MIT/ast-finetuned-audioset-10-10-0.4593"
KINDS = ("Laughter", "Giggle", "Snicker", "Belly laugh", "Chuckle, chortle")
# How sure the network has to be of a laugh that nobody wrote down, and of one that the writer asked for somewhere in the line. In 170
# wordless stretches of ordinary lines it was never surer than the first number.
SURE, SURE_IF_ASKED = 0.1, 0.02
# Words that are a laugh, and words that are one only when they are said twice. "He... he cried" is a stammer. In both games no laugh is
# written as "he he".
LAUGH = re.compile(r"(a|b?w?a|mu?w?a)?(ha){2,}h*|ha+h*|he+h+|(he){2,}h?|(hee){2,}|(ho){2,}h?", re.I)
TWICE = {"ho", "hee"}
# What a writer notes about a laugh. Someone who only sounds amused does not laugh.
NOTE = re.compile(r"\b(laugh(s|ing|ter)?|chuckl(e|es|ing)|giggl(e|es|ing)|snicker(s|ing)?|cackl(e|es|ing)|guffaws?)\b", re.I)
# A stretch in a line with such a note is also a laugh when it has this many "ha", and each comes within so many seconds after the last.
PULSES, PULSE_S = 3, 0.4
# Someone who laughs once in a line often laughs again. A stretch in a line with a written laugh needs only the second number above when
# it has this many "ha".
AGAIN = 2
# No written laugh is shorter than this (seconds). The timing of the words has then put it beside its real place, which is the stretch at
# most so many seconds away that the network takes for a laugh most, if it is surer than the third number. Without such a stretch, a sound
# quieter than the last number (dB) is no laugh.
TOO_SHORT_S, BESIDE_S, SURE_BESIDE, TOO_QUIET_DB = 0.1, 2.0, 0.005, -25.0
# Nothing in a pause that is quieter than this (dB against the loud syllables) belongs to a laugh, and a pause of the second number
# (seconds) between two parts of it ends the laugh.
QUIET_DB, APART_S = -30.0, 0.9
SHORTEST_S = 0.12
# The timing of the words can put a written laugh beside its sound. The nearest sound then belongs to it, if it is at most this far away.
NEAR_S = 0.15
# When the writer notes another noise beside a written laugh, such as a cough, the laugh begins at most this long before its word and ends
# at most this long after it (seconds).
BESIDE_NOISE_S = (0.1, 0.45)
# One value of the loudness curve for the "ha" (seconds), how far (dB) the voice sinks between two of them, and how close they get.
STEP_S, SINKS_DB, CLOSE_S = 0.005, 2.5, 0.1
# A sound this much quieter (dB) than the loudest "ha" is a breath, and the laugh ends where the last "ha" has sunk by so much.
BREATH_DB, ENDS_DB = 15.0, 14.0
# Whether the mouth is open shows in how much weaker (dB) the bright part of the voice and its hiss are than the dark part. These are the
# parts between the two numbers (Hz). A chuckle through the nose, "hm hm hm", is hardly brighter than a hum and has no hiss. Only the
# loudest moments of a laugh count, which are at most so many dB quieter than the loudest one, and of those the brightest fifth.
BRIGHT_HZ, HISS_HZ, DARK_HZ, LOUDEST_DB, BRIGHTEST = (1300, 3500), (3500, 7000), (100, 700), 6.0, 80
# The mouth is closed in a laugh that is darker than the first number (dB) and darker than the vowels of the same speaker. Between the two
# numbers the lips are a little apart. A single puff of air shorter than the third number (seconds) also parts them. Fifteen laughs were
# judged by ear. The five closed ones lay below -22.1, those with a relaxed mouth between -22.6 and -18.9, and the open ones above -17.5.
CLOSED_DB, PARTED_DB, PUFF_S = -22.05, -18.0, 0.25
# How hard the character laughs: with one "ha", for each further one, at most from their number, and for the loudness.
HARD = (0.2, 0.1, 0.8, 0.2)


class Stretch(NamedTuple):
    begin: float
    end: float
    asked: bool  # the writer asks for a laugh somewhere in the line


def is_laugh(words: list, at: int) -> bool:
    word = words[at][0].lower()
    if word in TWICE:
        return any(0 <= n < len(words) and words[n][0].lower() == word for n in (at - 1, at + 1))
    return LAUGH.fullmatch(word) is not None


def asked(text: str) -> tuple[set[int], bool, set[int]]:
    """Before which words the writer asks for a laugh, whether any note does, and before which words the writer notes another noise."""
    places, whole, noises = set(), False, set()
    for note in re.finditer(r"\{[^}]*\}|\[[^\]]*\]|<[^>]*>|\*[^*]{1,60}\*", text):
        before = len(re.findall(WORD, spoken(text[: note.start()])))
        if NOTE.search(note[0]):
            if note[0][0] in "*[":
                places.add(before)
            whole = True
        elif note[0][0] == "*" and is_note(note[0]):
            noises.add(before)
    return places, whole, noises


def stretches(line: dict, text: str) -> tuple[list[Stretch], list[Stretch]]:
    """The parts of the recording that are a laugh for sure, and those that the network has to hear."""
    words, length = line["words"], line["length"]
    places, whole, noises = asked(text)
    loud = np.array(line["loudness"])
    times = np.arange(len(loud)) / line["rate"]
    laughs = [is_laugh(words, at) for at in range(len(words))]
    said = [at for at, laugh in enumerate(laughs) if not laugh]
    sure, others = [], []
    # Between two words that are no laugh, everything that sounds is one stretch.
    for before, after in zip([-1, *said], [*said, len(words)]):
        begin = words[before][2] if before >= 0 else 0.0
        end = words[after][1] if after < len(words) else length
        spelled = after - before > 1
        inside = (times >= begin) & (times <= end) & (loud > QUIET_DB)
        if spelled:
            inside |= (times >= words[before + 1][1]) & (times <= words[after - 1][2])
        heard = times[inside]
        if not len(heard):
            continue
        parts = np.split(heard, np.nonzero(np.diff(heard) > APART_S)[0] + 1)
        edges = [(max(begin, part[0] - 0.02), min(end, part[-1] + 0.03)) for part in parts]
        away = [max(a - words[after - 1][2], words[before + 1][1] - b, 0.0) if spelled else 1.0 for a, b in edges]
        for (a, b), far in zip(edges, away):
            holds = far == 0 or (far == min(away) and far <= NEAR_S)
            if holds and before + 1 in noises:
                a = max(a, words[before + 1][1] - BESIDE_NOISE_S[0])
            if holds and after in noises:
                b = min(b, words[after - 1][2] + BESIDE_NOISE_S[1])
            if b - a < SHORTEST_S and not holds:
                continue
            known = holds or (after in places and b - a > 2 * SHORTEST_S)
            (sure if known else others).append(Stretch(float(a), float(b), whole))
    return sure, others


@lru_cache(maxsize=1)
def network():
    import torch
    from transformers import ASTFeatureExtractor, ASTForAudioClassification

    where = "cuda" if torch.cuda.is_available() else "cpu"
    net = ASTForAudioClassification.from_pretrained(NETWORK).eval().to(where)
    kinds = [at for at, name in net.config.id2label.items() if name in KINDS]
    return net, ASTFeatureExtractor.from_pretrained(NETWORK), kinds, where


def sureness(parts: list[np.ndarray]) -> list[float]:
    """How sure the network is that each part of a recording is a laugh."""
    import torch

    if not parts:
        return []
    net, prepare, kinds, where = network()
    even = [np.pad(part, (0, max(0, 2400 - len(part)))) for part in parts]
    even = [0.5 * part / (np.abs(part).max() + 1e-6) for part in even]
    with torch.no_grad():
        out = net(prepare(even, sampling_rate=speech.RATE, return_tensors="pt")["input_values"].to(where)).logits
    return torch.sigmoid(out.float())[:, kinds].max(1).values.cpu().tolist()


def beats(wave: np.ndarray, begin: float, end: float) -> tuple[list[list[float]], float]:
    """When each "ha" between the two moments begins, how strong it is against the strongest one, and when the last one has ended."""
    from scipy.ndimage import gaussian_filter1d
    from scipy.signal import find_peaks

    part = wave[max(0, int(begin * speech.RATE)) : int(end * speech.RATE)].astype(float)
    hop = int(STEP_S * speech.RATE)
    count = len(part) // hop
    if count < 6:
        return [[begin, 1.0]], end
    power = np.array([np.mean(part[max(0, (n - 1) * hop) : (n + 2) * hop] ** 2) for n in range(count)])
    curve = gaussian_filter1d(10 * np.log10(power + 1e-10), 0.016 / STEP_S)
    most = curve.max()
    # The stretch begins and ends in silence, so that a "ha" at its edge is a peak too.
    curve = np.r_[most - 60, np.maximum(curve, most - 45), most - 60]
    peaks, _ = find_peaks(curve, prominence=SINKS_DB, distance=max(1, int(CLOSE_S / STEP_S)), height=most - BREATH_DB)
    out = []
    for n, peak in enumerate(peaks):
        floor = peaks[n - 1] if n else 0
        low = floor + int(np.argmin(curve[floor : peak + 1]))
        # It begins where the voice has come up halfway.
        up = low + int(np.argmax(curve[low : peak + 1] >= max(0.5 * (curve[low] + curve[peak]), curve[peak] - 9)))
        out.append([begin + (up - 1) * STEP_S, float(np.clip(1 + (curve[peak] - most) / 18, 0.1, 1))])
    if not out:
        return [[begin, 1.0]], end
    sunk = np.nonzero(curve[peaks[-1] :] < curve[peaks[-1]] - ENDS_DB)[0]
    return out, min(end, begin + (peaks[-1] + int(sunk[0])) * STEP_S + 0.03)


def brightness(wave: np.ndarray, begin: float, end: float) -> tuple[np.ndarray, np.ndarray]:
    """How bright the voice is between the two moments and how much hiss it has, and how loud it is (dB), every 5 milliseconds."""
    size, hop = int(0.02 * speech.RATE), int(STEP_S * speech.RATE)
    part = np.r_[np.zeros(size), wave, np.zeros(size)][int(begin * speech.RATE) + size // 2 : int(end * speech.RATE) + 2 * size].astype(float)
    cut = np.stack([part[at : at + size] for at in range(0, max(1, len(part) - size), hop)]) * np.hanning(size)
    power, tones = np.abs(np.fft.rfft(cut, 1024, axis=1)) ** 2, np.fft.rfftfreq(1024, 1 / speech.RATE)
    bands = (BRIGHT_HZ, HISS_HZ, DARK_HZ, (80, 7000))
    bright, hiss, dark, all_of_it = (power[:, (tones >= low) & (tones < high)].sum(1) + 1e-9 for low, high in bands)
    return 10 * np.log10(np.stack([bright, hiss]) / dark), 10 * np.log10(all_of_it)


def openness(wave: np.ndarray, begin: float, end: float) -> float:
    """How open the mouth sounds between the two moments (dB). A hum lies near -25 and an open "ha" above -15."""
    bright, loud = brightness(wave, begin, end)
    return float(np.percentile(bright[:, loud > loud.max() - LOUDEST_DB], BRIGHTEST, axis=1).mean())


def mouth_of(wave: np.ndarray, begin: float, end: float, line: dict) -> str:
    """How far the mouth is open in the laugh between the two moments: "open", "parted" or "closed"."""
    laugh = openness(wave, begin, end)
    if laugh > PARTED_DB:
        return "open"
    if laugh > CLOSED_DB or end - begin < PUFF_S:
        return "parted"
    # Somebody behind a mask sounds dark in every word.
    ends = [*[at for _, at in line["sounds"][1:]], line["length"]]
    vowels = [(at, over) for (name, at), over in zip(line["sounds"], ends) if name in speech.VOWELS and over - at > 0.03]
    each = [openness(wave, at + 0.25 * (over - at), at + 0.75 * (over - at)) for at, over in vowels]
    return "closed" if len(each) < 3 or laugh < np.median(each) else "parted"


def pulses(found: list[list[float]]) -> bool:
    """Whether the beats follow each other like those of a laugh."""
    return len(found) >= PULSES and all(b[0] - a[0] < PULSE_S for a, b in zip(found, found[1:]))


def real_places(laughs: list[Stretch], others: list[tuple[Stretch, float]], line: dict) -> list[Stretch]:
    """The laughs, with each one that is too short to be real moved to where the character does laugh. `others` has the other stretches and
    how sure the network is of each."""
    loud, out = np.array(line["loudness"]), []
    for laugh in laughs:
        if laugh.end - laugh.begin < TOO_SHORT_S:
            beside = [(sure, s) for s, sure in others if max(s.begin - laugh.end, laugh.begin - s.end) < BESIDE_S and sure > SURE_BESIDE]
            if beside:
                laugh = max(beside)[1]
            elif loud[int(laugh.begin * line["rate"]) : int(laugh.end * line["rate"]) + 1].max(initial=-99.0) < TOO_QUIET_DB:
                continue
        out.append(laugh)
    return out


def find(wave: np.ndarray, line: dict, text: str) -> list[dict]:
    """The laughs of a line file, as docs/FACE.md describes them. `text` has the notes of the writer. Every sound of `line` that is a
    laugh becomes a pause."""
    bare = [[word, 0.0, line["length"]] for word in re.findall(WORD, spoken(text))]
    if not line["words"] and not (bare and all(is_laugh(bare, at) for at in range(len(bare)))):
        # The recording does not say its text, so nobody knows where the speech is.
        return []
    laughs, others = stretches(line if line["words"] else {**line, "words": bare}, text)
    parts = [wave[int(s.begin * speech.RATE) : int(s.end * speech.RATE)] for s in others]
    judged = list(zip(others, sureness(parts)))
    written = any(is_laugh(line["words"], at) for at in range(len(line["words"])))
    laughs = real_places(laughs, judged, line)
    for stretch, sure in judged:
        found = beats(wave, stretch.begin, stretch.end)[0]
        likely = stretch.asked or (written and len(found) >= AGAIN)
        if sure > (SURE_IF_ASKED if likely else SURE) or (stretch.asked and pulses(found)):
            laughs.append(stretch)
    # A stretch can be there twice, as the real place of a written laugh and as one that the network heard.
    laughs = list(dict.fromkeys(laughs))
    loud = np.array(line["loudness"])
    ends = [*[begin for _, begin in line["sounds"][1:]], line["length"]]
    out = []
    for begin, end, _ in sorted(laughs):
        for sound, over in zip(line["sounds"], ends):
            if begin <= (sound[1] + over) / 2 <= end:
                sound[0] = speech.PAUSE
        found, over = beats(wave, begin, end)
        level = float(np.percentile(loud[int(begin * line["rate"]) : int(over * line["rate"]) + 2], 85))
        one, more, most, louder = HARD
        by = min(one + more * (len(found) - 1), most) + louder * float(np.clip((level + 6) / 6, -1, 1))
        out.append(
            {
                "from": round(max(begin, found[0][0] - 0.05), 3),
                "to": round(float(min(over, line["length"])), 3),
                "by": round(min(max(by, 0.1), 1.0), 2),
                "beats": [[round(at, 3), round(size, 2)] for at, size in found],
                "mouth": mouth_of(wave, max(begin, found[0][0] - 0.05), min(over, line["length"]), line),
            }
        )
    if out:
        # Two pauses in a row are one.
        sounds = line["sounds"]
        line["sounds"] = [s for n, s in enumerate(sounds) if not n or s[0] != speech.PAUSE or sounds[n - 1][0] != speech.PAUSE]
        heard = speech.Heard(line["sounds"], line["words"], line["fits"])
        line["sounds"], line["words"], _ = speech.after_breath(heard, wave, tuple(laugh["to"] for laugh in out))
    return out


def again(rows: list[dict], folder: Path):
    """Finds the laughs of line files that exist already."""
    import lines

    count = lines_with = 0
    for row in rows:
        path = folder / f"{row['voice']}.json"
        if not path.exists():
            continue
        line = json.loads(path.read_text(encoding="utf8"))
        line["laughs"] = find(lines.decode(Path(row["wav"])), line, row["text"])
        path.write_text(json.dumps(line), encoding="utf8")
        count += 1
        lines_with += bool(line["laughs"])
    print(lines_with, "of", count, "lines have a laugh")


if __name__ == "__main__":
    if sys.argv[1].endswith(".jsonl"):
        again([json.loads(row) for row in open(sys.argv[1], encoding="utf8")], Path(sys.argv[2]))
    else:
        import lines

        said = " ".join(sys.argv[2:])
        for laugh in lines.line(speech.load(sys.argv[1]), said)["laughs"]:
            print(laugh)
