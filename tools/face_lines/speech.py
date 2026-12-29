"""What a voice recording says about the mouth: the sounds with their times, the loudness, the pitch, and how hard the speaker tries.

    python speech.py FILE.wav ["the words"]        prints the sounds

A speech network (charsiu, https://github.com/lingjzhu/charsiu, MIT license) names the sound in every hundredth of a second. When the
words are known, the best way through those names in the order of the words gives the times.
"""
from __future__ import annotations

import os
import re
import sys
from functools import lru_cache
from typing import NamedTuple

import numpy as np

from words import VOWELS, sounds_of

os.environ.setdefault("HF_HUB_DISABLE_SYMLINKS_WARNING", "1")

NETWORK, TOKENS = "charsiu/en_w2v2_fc_10ms", "charsiu/tokenizer_en_cmu"
RATE = 16000
PAUSE = "SIL"
LIPS_SHUT = "BMP"
# A recording whose sounds fit its text worse than this says something else, such as words of an alien language.
FITS = -1.5
# What a change of the sound costs when the words are not known, so that single hundredths of a second do not flicker.
CHANGE = 4.0
# How much further the mouth opens per 10 dB of brighter vowels, and how bright an ordinary voice is. Both were fitted to CREMA-D.
EFFORT, ORDINARY = 0.432, -1.144
# These sounds hold a silence of their own, while the mouth is shut for them.
STOPS = ("P", "T", "K", "B", "D", "G", "CH", "JH")
# A sound has a silence in it when it gets this much quieter (dB) than what comes after, for this long (seconds). What is left of the
# sound is at least the third number (seconds) long. A sound that would lose less than the last number (seconds) stays as it is, because the
# mouth opens a little before the voice anyway.
SILENT_DB, SILENT_S, LEFT_S, LOSES_S = 20.0, 0.025, 0.03, 0.1
# A breath has nearly nothing below this tone (Hertz), and a voice has most of its strength there.
VOICE_HZ = 700
# A gasp after a laugh is as loud as a voice. A sound that begins this long (seconds) after a laugh at most can have one in it.
GASP_S = 0.5
# How many values of the loudness and the pitch there are in a second.
CURVE_RATE = 50


class Heard(NamedTuple):
    sounds: list  # [name, second at which it begins]
    words: list  # [word, beginning, end]
    fits: float  # how well the sounds fit the text; 0 is perfect


@lru_cache(maxsize=1)
def network():
    import torch
    from transformers import Wav2Vec2CTCTokenizer, Wav2Vec2ForCTC

    where = "cuda" if torch.cuda.is_available() else "cpu"
    names = Wav2Vec2CTCTokenizer.from_pretrained(TOKENS).get_vocab()
    return Wav2Vec2ForCTC.from_pretrained(NETWORK).eval().to(where), names, where


def load(path) -> np.ndarray:
    import librosa
    import soundfile

    wave, rate = soundfile.read(path, dtype="float32")
    wave = wave.mean(1) if wave.ndim > 1 else wave
    return wave if rate == RATE else librosa.resample(wave, orig_sr=rate, target_sr=RATE)


def chances(wave: np.ndarray) -> tuple[np.ndarray, float]:
    """How likely each sound is in each picture of the network, and how long such a picture is."""
    import torch

    net, _, where = network()
    even = (wave - wave.mean()) / (wave.std() + 1e-7)
    with torch.no_grad():
        out = net(torch.from_numpy(even)[None].to(where)).logits[0].float()
    out = torch.log_softmax(out, -1).cpu().numpy()
    return out, len(wave) / RATE / len(out)


def best_way(chance: np.ndarray, order: list[int], may_skip: list[bool]) -> tuple[np.ndarray, float]:
    """Which sound of `order` each picture belongs to. Sounds that may be skipped are pauses."""
    seen = chance[:, order]
    pictures, count = seen.shape
    skip = np.array(may_skip)
    never = -1e9
    now = np.full(count, never)
    now[0] = seen[0, 0]
    if count > 1 and skip[0]:
        now[1] = seen[0, 1]
    came = np.zeros((pictures, count), np.int8)
    for t in range(1, pictures):
        one = np.r_[2 * never, now[:-1]]
        two = np.full(count, 2 * never)
        if count > 2:
            two[2:] = np.where(skip[1:-1], now[:-2], 2 * never)
        step = np.where(one > now, 1, 0)
        value = np.maximum(now, one)
        step = np.where(two > value, 2, step)
        now = np.maximum(value, two) + seen[t]
        came[t] = step
    at = count - 2 if count > 1 and skip[-1] and now[-2] > now[-1] else count - 1
    way = [at]
    for t in range(pictures - 1, 0, -1):
        at -= int(came[t, at])
        way.append(at)
    return np.array(way[::-1]), float(now[way[0]])


def in_a_row(words: list[list[str]]) -> tuple[list[int], list[tuple], list[bool]]:
    """The sounds of several words as `best_way` wants them, with a pause around each word that may be skipped. The second list names the
    word and the sound."""
    _, names, _ = network()
    order, owner, skip = [names["[SIL]"]], [(None, PAUSE)], [True]
    for k, inside in enumerate(words):
        for sound in inside:
            order.append(names[sound])
            owner.append((k, sound))
            skip.append(False)
        if inside:
            order.append(names["[SIL]"])
            owner.append((None, PAUSE))
            skip.append(True)
    return order, owner, skip


def as_said(chance: np.ndarray, words: list[list[list[str]]]) -> list[list[str]]:
    """The way in which the speaker says each word, of all the ways in which one can say it. A word is compared together with the words
    before and after it, because its edges move with its sounds."""
    said = [ways[0] if ways else [] for ways in words]
    order, owner, skip = in_a_row(said)
    if len(order) > len(chance):
        return said
    way, _ = best_way(chance, order, skip)
    at = np.array([-1 if owner[n][0] is None else owner[n][0] for n in way])
    real = [k for k, ways in enumerate(words) if ways]
    for n, k in enumerate(real):
        if len(words[k]) < 2:
            continue
        before, after = real[n - 1] if n else None, real[n + 1] if n + 1 < len(real) else None
        begin = 0 if before is None else np.nonzero(at == before)[0][0]
        end = len(chance) if after is None else np.nonzero(at == after)[0][-1] + 1
        fits = []
        for one in words[k]:
            row, _, free = in_a_row([*([] if before is None else [said[before]]), one, *([] if after is None else [said[after]])])
            fits.append(best_way(chance[begin:end], row, free)[1] if len(row) <= end - begin else -np.inf)
        said[k] = words[k][int(np.argmax(fits))]
    return said


def align(wave: np.ndarray, text: str) -> Heard | None:
    """The sounds of a known text. None when the recording is too short for it."""
    chance, step = chances(wave)
    words = sounds_of(text)
    order, owner, skip = in_a_row(as_said(chance, [ways for _, ways in words]))
    if not 3 <= len(order) <= len(chance):
        return None
    way, _ = best_way(chance, order, skip)
    fits = np.mean([chance[t, order[n]] - chance[t].max() for t, n in enumerate(way) if owner[n][1] != PAUSE])
    found = []
    for n, (word, sound) in enumerate(owner):
        t = np.nonzero(way == n)[0]
        if len(t):
            found.append((sound, float(t[0] * step), float((t[-1] + 1) * step), word))
    spoken = []
    for k, (word, _) in enumerate(words):
        own = [f for f in found if f[3] == k]
        if own:
            spoken.append([word, own[0][1], own[-1][2]])
    return Heard([[f[0], f[1]] for f in found], spoken, float(fits))


def hear(wave: np.ndarray) -> Heard:
    """The most likely sounds of a recording whose words nobody knows."""
    chance, step = chances(wave)
    _, names, _ = network()
    called = {number: name for name, number in names.items()}
    pictures, count = chance.shape
    now = chance[0].copy()
    came = np.zeros((pictures, count), int)
    for t in range(1, pictures):
        best = int(now.argmax())
        stays = now >= now[best] - CHANGE
        came[t] = np.where(stays, np.arange(count), best)
        now = np.where(stays, now, now[best] - CHANGE) + chance[t]
    way = [int(now.argmax())]
    for t in range(pictures - 1, 0, -1):
        way.append(came[t, way[-1]])
    way = way[::-1]
    sounds = []
    for t in range(pictures):
        if t == 0 or way[t] != way[t - 1]:
            name = called[way[t]]
            sounds.append([PAUSE if name.startswith("[") else name, float(t * step)])
    return Heard(sounds, [], 0.0)


def bands(wave: np.ndarray, step=0.002, window=0.008):
    """How loud the high and the low part of the voice are, every 2 milliseconds."""
    size, hop = int(window * RATE), int(step * RATE)
    wave = wave.astype(float)
    edge = np.append(wave[0], wave[1:] - 0.95 * wave[:-1])
    edge = np.r_[np.zeros(size // 2), edge, np.zeros(size)]
    count = (len(edge) - size) // hop
    tones = np.fft.rfftfreq(size, 1 / RATE)
    cut = np.stack([edge[i * hop : i * hop + size] for i in range(count)]) * np.hanning(size)
    power = np.abs(np.fft.rfft(cut, axis=1)) ** 2

    def loud(low, high):
        return 10 * np.log10(power[:, (tones >= low) & (tones < high)].sum(1) + 1e-9)

    return np.arange(count) * step, loud(1200, 7000), loud(80, 600)


def shut_lips(sounds: list, length: float, wave: np.ndarray, early=0.05, late=0.03) -> list:
    """Moves the edges of B, M and P to where the lips close and open in the recording.

    While the lips are shut, the high part of the voice is gone. The network also counts the puff of air after a P as P, although the
    lips are open by then.
    """
    t, high, low = bands(wave)
    loudest = np.percentile(low, 97)
    out = [list(sound) for sound in sounds] + [[PAUSE, length]]
    i = 0
    while i < len(out) - 1:
        if out[i][0] not in LIPS_SHUT:
            i += 1
            continue
        j = i + 1
        while out[j][0] in LIPS_SHUT and j < len(out) - 1:
            j += 1
        first, i = i, j
        begin, end = out[first][1], out[j][1]
        before = out[first - 1] if first else [PAUSE, 0]
        after = out[j + 1][1] if j + 1 < len(out) else length
        near = (t >= max(before[1] + 0.015, begin - early)) & (t <= min(after - 0.015, end + late))
        inside = (t >= begin - 0.01) & (t <= end + 0.005)
        if near.sum() < 8:
            continue
        hums = all(sound[0] == "M" for sound in out[first:j])
        if hums:
            # An M hums. The silence of a pause, or of a T or K before it, does not count.
            voiced = low > loudest - 28
            voiced &= np.convolve(voiced, np.ones(7), "same") > 5
            if (inside & voiced).sum() >= 6:
                inside &= voiced
                near &= voiced | (t > t[np.nonzero(inside)[0][0]])
        core = t[inside][np.argmin(np.convolve(high, np.ones(7) / 7, "same")[inside])]
        floor = np.percentile(high[near & (np.abs(t - core) < 0.02)], 50)
        top = np.percentile(high[near], 92)
        if top - floor < 8:
            continue
        limit = floor + 0.42 * (top - floor)
        left = right = int(np.argmin(np.abs(t - core)))
        places = np.nonzero(near)[0]
        while left > places[0] and high[left - 1] < limit:
            left -= 1
        while right < places[-1] and high[right + 1] < limit:
            right += 1
        shuts, opens = t[left], t[right] + 0.002
        if before[0] == PAUSE and not hums:
            # After a pause nobody hears the lips close. The voice of a B begins later.
            shuts = max(begin, opens - 0.09)
        if out[j][0] == PAUSE:
            opens = end if out[j - 1][0] != "M" else min(end, opens)
        if opens - shuts >= 0.022:
            for sound in out[first:j]:
                along = (sound[1] - begin) / max(end - begin, 0.01)
                sound[1] = float(shuts + along * (opens - shuts))
            out[j][1] = float(opens)
    return out[:-1]


def after_breath(heard: Heard, wave: np.ndarray, laughs: tuple[float, ...] = ()) -> Heard:
    """Lets each sound after a pause begin with the voice and not with the breath before it.

    The network has no name for a breath. A loud one before "an" becomes a part of the A, and the mouth then stands wide open until the
    character says the N. But there is a short silence between the breath and the voice, and no sound besides a stop has a silence in it.
    What comes before the silence can also be a voice, as in "oh ho". The sound then stays as it is, unless it follows one of the
    `laughs`, which are the moments at which a laugh ends.
    """
    from scipy.signal import butter, sosfiltfilt

    hop = int(0.005 * RATE)
    deep = sosfiltfilt(butter(4, VOICE_HZ, fs=RATE, output="sos"), wave.astype(float))
    loud, low = (10 * np.log10(np.convolve(part**2, np.ones(2 * hop) / (2 * hop), "same")[::hop] + 1e-10) for part in (wave.astype(float), deep))
    voiced = np.percentile(low, 90)
    sounds, moved = [list(sound) for sound in heard.sounds], {}
    ends = [*[begin for _, begin in sounds[1:]], len(wave) / RATE]
    for n, (name, begin) in enumerate(sounds):
        if name == PAUSE or name in STOPS or (n and sounds[n - 1][0] != PAUSE):
            continue
        first, last = int(begin / 0.005), int((ends[n] - LEFT_S) / 0.005)
        least = first + int(LOSES_S / 0.005)
        gasps = any(abs(begin - end) < GASP_S for end in laughs)
        # A stop after it is silent too, so only the sound itself counts.
        voice = loud[first : int(ends[n] / 0.005) + 1]
        for at in range(last, least, -1):
            part = loud[max(first, at - int(SILENT_S / 0.005)) : at]
            if len(part) * 0.005 >= SILENT_S and part.max() < voice[at - first :].max() - SILENT_DB:
                if gasps or low[first:at].max() < voiced - SILENT_DB:
                    moved[begin] = sounds[n][1] = round(at * 0.005, 3)
                break
    words = [[word, moved.get(begin, begin), end] for word, begin, end in heard.words]
    return heard._replace(sounds=sounds, words=words)


def curves(wave: np.ndarray) -> tuple[np.ndarray, np.ndarray, float]:
    """The loudness (dB against the loud syllables), the pitch (semitones around its middle), and the middle pitch in Hertz."""
    import parselmouth
    from scipy.ndimage import gaussian_filter1d, median_filter

    count = int(len(wave) / RATE * CURVE_RATE) + 1
    hop = RATE / CURVE_RATE
    parts = [wave[max(0, int((i - 0.5) * hop)) : int((i + 0.5) * hop) + 1] for i in range(count)]
    loud = 20 * np.log10(np.sqrt([np.mean(part**2) for part in parts]) + 1e-6)
    loud = np.clip(loud - np.percentile(gaussian_filter1d(loud, 1), 95), -60, 6)
    track = parselmouth.Sound(wave.astype(float), RATE).to_pitch_ac(0.01, 75, voicing_threshold=0.5, pitch_ceiling=550)
    tone = np.array([track.get_value_at_time(i / CURVE_RATE) for i in range(count)])
    voiced = np.isfinite(tone)
    if voiced.sum() <= 5:
        return loud, np.zeros(count), 0.0
    middle = float(np.median(tone[voiced]))
    with np.errstate(invalid="ignore"):
        steps = 12 * np.log2(tone / middle)
        steps[np.abs(steps) > 11] = np.nan
    voiced = np.isfinite(steps)
    steps = np.interp(np.arange(count), np.nonzero(voiced)[0], median_filter(steps[voiced], 3))
    return loud, gaussian_filter1d(steps, 1.5), middle


def effort(sounds: list, length: float, wave: np.ndarray) -> float:
    """How much further the mouth opens than in an ordinary voice. The vowels of a speaker who raises the voice are brighter."""
    size = 512
    tones = np.fft.rfftfreq(size, 1 / RATE)
    bright = []
    for (name, begin), (_, end) in zip(sounds, [*sounds[1:], [PAUSE, length]]):
        middle = int((begin + end) / 2 * RATE)
        part = wave[max(0, middle - size // 2) : middle + size // 2]
        if name in VOWELS and len(part) == size:
            power = np.abs(np.fft.rfft(part * np.hanning(size))) ** 2
            high = power[(tones > 1000) & (tones < 4000)].sum()
            low = power[(tones > 80) & (tones < 1000)].sum()
            bright.append(np.log10(high / (low + 1e-12) + 1e-9))
    return float(np.exp(np.clip(EFFORT * (np.median(bright) - ORDINARY), -0.5, 0.7))) if bright else 1.0


def listen(wave: np.ndarray, text: str = "") -> Heard:
    """The sounds of a recording, from its text where that fits, and from the recording alone where it does not."""
    heard = align(wave, text) if text else None
    if heard is None or heard.fits < FITS:
        fits = heard.fits if heard else 0.0
        heard = hear(wave)._replace(fits=fits)
    heard = after_breath(heard, wave)
    return heard._replace(sounds=shut_lips(heard.sounds, len(wave) / RATE, wave))


if __name__ == "__main__":
    result = listen(load(sys.argv[1]), " ".join(sys.argv[2:]))
    print(" ".join(f"{name}@{begin:.2f}" for name, begin in result.sounds))
    print(" ".join(f"{word}@{begin:.2f}-{end:.2f}" for word, begin, end in result.words), f"fits {result.fits:.2f}")
