"""Decodes KOTOR recordings and builds job listening films (`listen.mp4`, `listen.json`, `words.json`).

    python film.py job --facts FACTS.json [FACTS2.json ...] --recordings RECORDINGS.jsonl --clips CLIPS_DIR --out JOB_DIR [--no-words] [--force]
    python film.py clips --recordings RECORDINGS.jsonl --clips CLIPS_DIR [--voices v1,v2] [--force]
    python film.py from-list --list ITEMS.jsonl --clips CLIPS_DIR --out OUT_DIR [--no-words] [--force]

Each film concatenates the unique recordings of a job with a 1.0 s pause containing a short marker tone
between every two recordings, paired with a clean 1280x720 picture showing the scene, node(s), recording ID,
numbered words (with active-word highlight when timings exist), and a running clock starting at 0.0 s for
each recording. Pass `--no-words` for blind ASR / hearing tests (recording number + running clock only).
"""

from __future__ import annotations

import argparse
import json
import math
import os
import re
import subprocess
import sys
import wave
from dataclasses import dataclass
from pathlib import Path
from typing import Mapping, Sequence

import numpy as np
from PIL import Image, ImageDraw, ImageFont

SAMPLE_RATE = 24000
DEFAULT_FPS = 5
DEFAULT_WIDTH = 1280
DEFAULT_HEIGHT = 720
DEFAULT_GAP_S = 1.0
DEFAULT_TONE_HZ = 660.0
DEFAULT_TONE_S = 0.15
DEFAULT_TONE_DB = -18.0

# Same noise list as tools/face_lines/lines.py so writer stage noises never leak into words.json.
NOISES = set(
    "ahem beep chuckle chuckles click cough coughs cries gasp gasps groan groans growl grunt grunts gulp hic laugh laughs moan pause "
    "scoff shock shrug sigh sighs sniff snort sob sobs wheeze whisper whispers whistle yawn yawns".split()
)

# Color palette (high-contrast dark slate theme).
CANVAS_RGB = (18, 22, 30)
HEADER_BG = (28, 34, 46)
DIVIDER_COLOR = (64, 76, 98)
TEXT_PRIMARY = (245, 248, 255)
TEXT_ACCENT = (155, 215, 255)
TEXT_MUTED = (175, 188, 208)
INDEX_COLOR = (125, 165, 215)
CLOCK_COLOR = (255, 228, 120)
HIGHLIGHT_BG = (255, 200, 50)
HIGHLIGHT_TEXT = (18, 22, 30)
PROGRESS_BG = (42, 50, 66)
PROGRESS_FG = (110, 185, 255)
GAP_BG = (12, 14, 20)

_FONT_CACHE: dict[tuple[int, bool, bool], ImageFont.FreeTypeFont | ImageFont.ImageFont] = {}


def spoken_text(text: str) -> str:
    """Returns spoken words without bracketed/braced writer notes or starred stage noises."""
    cleaned = re.sub(r"\{[^}]*\}|\[[^\]]*\]|<[^>]*>", " ", text)

    def _starred(match: re.Match[str]) -> str:
        first = match.group(1).strip().lower().split()[:1]
        return " " if not first or first[0] in NOISES else match.group(1)

    return " ".join(re.sub(r"\*([^*]{1,40})\*", _starred, cleaned).split())


def normalize_words(raw_words: Sequence | None, fallback_text: str = "") -> list[list]:
    """Normalizes words into [[index, word, start_s, end_s], ...] without any writer notes."""
    out: list[list] = []
    if raw_words:
        for idx, entry in enumerate(raw_words):
            if isinstance(entry, str):
                word = entry.strip()
                if word:
                    out.append([len(out), word, None, None])
            elif isinstance(entry, (list, tuple)):
                if len(entry) == 3:
                    word, start, end = entry[0], entry[1], entry[2]
                elif len(entry) >= 4:
                    word, start, end = entry[1], entry[2], entry[3]
                elif len(entry) >= 1:
                    word, start, end = entry[0], None, None
                else:
                    continue
                word_str = str(word).strip()
                if not word_str:
                    continue
                s_val = round(float(start), 3) if start is not None else None
                e_val = round(float(end), 3) if end is not None else None
                out.append([len(out), word_str, s_val, e_val])
    elif fallback_text:
        tokens = spoken_text(fallback_text).split()
        for idx, tok in enumerate(tokens):
            out.append([idx, tok, None, None])
    return out


def strip_kotor_header(raw: bytes) -> bytes:
    """Strips KOTOR's 470-byte fake MP3 header and/or 58-byte fake RIFF size-50 header."""
    if raw[:4] == b"\xff\xf3\x60\xc4":
        raw = raw[470:]
    if raw[:4] == b"RIFF" and len(raw) >= 58 and int.from_bytes(raw[4:8], "little") == 50:
        raw = raw[58:]
    return raw


def decode_to_wav(src_path: Path, dst_wav: Path, force: bool = False) -> Path:
    """Decodes a KOTOR (or standard) audio file to a 24 kHz 16-bit mono PCM WAV."""
    src_path = Path(src_path)
    dst_wav = Path(dst_wav)
    if not force and dst_wav.exists() and dst_wav.stat().st_size > 44:
        return dst_wav
    if not src_path.exists():
        raise FileNotFoundError(f"Source audio file not found: {src_path}")

    raw = strip_kotor_header(src_path.read_bytes())
    dst_wav.parent.mkdir(parents=True, exist_ok=True)
    tmp_wav = dst_wav.with_name(f".{dst_wav.name}.{os.getpid()}.tmp")
    cmd = [
        "ffmpeg",
        "-v",
        "error",
        "-y",
        "-i",
        "pipe:0",
        "-ac",
        "1",
        "-ar",
        str(SAMPLE_RATE),
        "-c:a",
        "pcm_s16le",
        "-f",
        "wav",
        str(tmp_wav),
    ]
    try:
        proc = subprocess.run(cmd, input=raw, capture_output=True)
        if proc.returncode != 0:
            err = proc.stderr.decode("utf-8", "replace").strip()
            raise RuntimeError(f"ffmpeg failed decoding {src_path}: {err}")
        tmp_wav.replace(dst_wav)
    except BaseException:
        if tmp_wav.exists():
            tmp_wav.unlink(missing_ok=True)
        raise
    return dst_wav


def read_pcm_mono_24k(wav_path: Path) -> np.ndarray:
    """Reads a WAV file as int16 mono PCM at SAMPLE_RATE (resampling via ffmpeg if needed)."""
    wav_path = Path(wav_path)
    try:
        with wave.open(str(wav_path), "rb") as wf:
            if wf.getframerate() == SAMPLE_RATE and wf.getnchannels() == 1 and wf.getsampwidth() == 2:
                frames = wf.readframes(wf.getnframes())
                return np.frombuffer(frames, dtype="<i2").copy()
    except wave.Error:
        pass

    # Fallback: resample/convert via ffmpeg to raw s16le mono 24 kHz.
    cmd = [
        "ffmpeg",
        "-v",
        "error",
        "-i",
        str(wav_path),
        "-ac",
        "1",
        "-ar",
        str(SAMPLE_RATE),
        "-f",
        "s16le",
        "pipe:1",
    ]
    proc = subprocess.run(cmd, capture_output=True)
    if proc.returncode != 0:
        err = proc.stderr.decode("utf-8", "replace").strip()
        raise RuntimeError(f"ffmpeg failed reading {wav_path}: {err}")
    return np.frombuffer(proc.stdout, dtype="<i2").copy()


def write_pcm_wav(wav_path: Path, samples: np.ndarray, sample_rate: int = SAMPLE_RATE) -> None:
    """Writes int16 mono PCM samples to a standard WAV file."""
    pcm = np.asarray(samples, dtype="<i2")
    with wave.open(str(wav_path), "wb") as wf:
        wf.setnchannels(1)
        wf.setsampwidth(2)
        wf.setframerate(sample_rate)
        wf.writeframes(pcm.tobytes())


def make_gap_pcm(
    gap_s: float = DEFAULT_GAP_S,
    tone_hz: float = DEFAULT_TONE_HZ,
    tone_s: float = DEFAULT_TONE_S,
    tone_db: float = DEFAULT_TONE_DB,
    sample_rate: int = SAMPLE_RATE,
) -> np.ndarray:
    """Generates a pause containing a centered, smoothly faded sine marker tone."""
    gap_n = max(1, int(round(gap_s * sample_rate)))
    buf = np.zeros(gap_n, dtype=np.float64)
    tone_n = min(gap_n, max(0, int(round(tone_s * sample_rate))))
    if tone_n > 0 and tone_hz > 0:
        t = np.arange(tone_n, dtype=np.float64) / sample_rate
        amp = 32767.0 * (10.0 ** (tone_db / 20.0))
        wave_tone = np.sin(2.0 * np.pi * tone_hz * t) * amp
        fade_n = min(tone_n // 2, int(round(0.01 * sample_rate)))
        if fade_n > 0:
            ramp = 0.5 * (1.0 - np.cos(np.linspace(0.0, np.pi, fade_n)))
            wave_tone[:fade_n] *= ramp
            wave_tone[-fade_n:] *= ramp[::-1]
        offset = (gap_n - tone_n) // 2
        buf[offset : offset + tone_n] = wave_tone
    return np.clip(np.round(buf), -32768, 32767).astype("<i2")


def load_font(size: int, bold: bool = False, mono: bool = False) -> ImageFont.FreeTypeFont | ImageFont.ImageFont:
    """Loads a crisp system font on macOS/Linux with safe PIL default fallback."""
    key = (size, bold, mono)
    if key in _FONT_CACHE:
        return _FONT_CACHE[key]

    if mono:
        candidates: list[tuple[str, int]] = [
            ("/System/Library/Fonts/Menlo.ttc", 1 if bold else 0),
            ("/System/Library/Fonts/Menlo.ttc", 0),
            ("/System/Library/Fonts/Supplemental/Courier New Bold.ttf" if bold else "/System/Library/Fonts/Supplemental/Courier New.ttf", 0),
            ("/usr/share/fonts/truetype/dejavu/DejaVuSansMono-Bold.ttf" if bold else "/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf", 0),
        ]
    else:
        candidates = [
            ("/System/Library/Fonts/Helvetica.ttc", 1 if bold else 0),
            ("/System/Library/Fonts/Helvetica.ttc", 0),
            ("/System/Library/Fonts/Supplemental/Arial Bold.ttf" if bold else "/System/Library/Fonts/Supplemental/Arial.ttf", 0),
            ("/System/Library/Fonts/Supplemental/Arial.ttf", 0),
            ("/System/Library/Fonts/SFNS.ttf", 0),
            ("/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf" if bold else "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf", 0),
        ]

    font: ImageFont.FreeTypeFont | ImageFont.ImageFont | None = None
    for path, index in candidates:
        if os.path.exists(path):
            try:
                font = ImageFont.truetype(path, size=size, index=index)
                break
            except OSError:
                continue

    if font is None:
        try:
            font = ImageFont.load_default(size=size)
        except TypeError:
            font = ImageFont.load_default()

    _FONT_CACHE[key] = font
    return font


def load_sounds_map(paths: Sequence[Path]) -> dict[str, Path]:
    """Loads voice -> source audio path mapping from one or more JSONL (or JSON) files."""
    sounds: dict[str, Path] = {}
    for path in paths:
        path = Path(path)
        text = path.read_text(encoding="utf-8").strip()
        if not text:
            continue
        if text.startswith("{") and "\n" not in text:
            # Could be a single-line JSONL object or a plain mapping.
            obj = json.loads(text)
            if "voice" in obj and ("wav" in obj or "path" in obj or "src" in obj):
                src = obj.get("wav") or obj.get("path") or obj.get("src")
                if src:
                    sounds[str(obj["voice"]).lower()] = Path(src)
            else:
                for k, v in obj.items():
                    if v:
                        sounds[str(k).lower()] = Path(v)
            continue

        # Try JSONL first; fall back to full JSON dict/list.
        parsed_jsonl = True
        for raw_line in text.splitlines():
            line = raw_line.strip()
            if not line:
                continue
            try:
                row = json.loads(line)
            except json.JSONDecodeError:
                parsed_jsonl = False
                break
            if isinstance(row, dict) and "voice" in row:
                src = row.get("wav") or row.get("path") or row.get("src") or row.get("audio")
                if src:
                    sounds[str(row["voice"]).lower()] = Path(src)
            else:
                parsed_jsonl = False
                break
        if not parsed_jsonl:
            data = json.loads(text)
            if isinstance(data, dict):
                for k, v in data.items():
                    if v:
                        sounds[str(k).lower()] = Path(v)
            elif isinstance(data, list):
                for row in data:
                    if isinstance(row, dict) and "voice" in row:
                        src = row.get("wav") or row.get("path") or row.get("src") or row.get("audio")
                        if src:
                            sounds[str(row["voice"]).lower()] = Path(src)
    return sounds


@dataclass
class FilmItem:
    index: int
    voice: str
    scene: str
    nodes: list[str]
    words: list[list]  # [[i, word, start_s, end_s], ...]
    wav_path: Path | None = None
    start_s: float = 0.0
    end_s: float = 0.0
    duration_s: float = 0.0


@dataclass
class _WordBox:
    idx: int
    prefix: str
    word: str
    x: int
    y: int
    prefix_w: int
    word_w: int
    h: int
    start_s: float | None
    end_s: float | None


def _text_size(draw: ImageDraw.ImageDraw, text: str, font: ImageFont.FreeTypeFont | ImageFont.ImageFont) -> tuple[int, int]:
    bbox = draw.textbbox((0, 0), text, font=font)
    return int(bbox[2] - bbox[0]), int(bbox[3] - bbox[1])


def _layout_words(
    draw: ImageDraw.ImageDraw,
    words: list[list],
    left: int,
    top: int,
    max_width: int,
    max_height: int,
) -> tuple[ImageFont.FreeTypeFont | ImageFont.ImageFont, list[_WordBox]]:
    """Chooses the largest crisp font size that fits all numbered words cleanly in the canvas."""
    candidate_sizes = (46, 40, 36, 32, 28, 24, 20, 17, 14)
    best_font = load_font(candidate_sizes[-1], bold=False)
    best_boxes: list[_WordBox] = []

    for size in candidate_sizes:
        font = load_font(size, bold=False)
        line_h = int(round(size * 1.55))
        word_gap = max(14, int(round(size * 0.55)))
        x = left
        y = top
        boxes: list[_WordBox] = []

        for entry in words:
            idx, word, s_val, e_val = entry[0], str(entry[1]), entry[2], entry[3]
            prefix = f"{idx}:"
            pw, ph = _text_size(draw, prefix, font)
            ww, wh = _text_size(draw, word, font)
            tok_w = pw + ww
            if x > left and x + tok_w > left + max_width:
                x = left
                y += line_h
            boxes.append(
                _WordBox(
                    idx=idx,
                    prefix=prefix,
                    word=word,
                    x=x,
                    y=y,
                    prefix_w=pw,
                    word_w=ww,
                    h=max(ph, wh, size),
                    start_s=s_val,
                    end_s=e_val,
                )
            )
            x += tok_w + word_gap

        total_h = (y + line_h) - top if boxes else 0
        best_font = font
        best_boxes = boxes
        if total_h <= max_height:
            break

    return best_font, best_boxes


def _render_separator_bytes(next_index: int, total_items: int, width: int, height: int) -> bytes:
    """Renders the clean separator frame displayed during the 1.0 s pause between recordings."""
    img = Image.new("RGB", (width, height), GAP_BG)
    draw = ImageDraw.Draw(img)
    title_font = load_font(54, bold=True)
    sub_font = load_font(32, bold=False)

    title = "Next recording"
    tw, th = _text_size(draw, title, title_font)
    draw.text(((width - tw) // 2, height // 2 - th - 12), title, font=title_font, fill=(195, 205, 222))

    sub = f"#{next_index} / {total_items}"
    sw, _ = _text_size(draw, sub, sub_font)
    draw.text(((width - sw) // 2, height // 2 + 16), sub, font=sub_font, fill=(125, 140, 165))
    return img.tobytes()


class _RecordingRenderer:
    """Pre-renders static layout for one recording so per-frame updates are fast."""

    def __init__(self, item: FilmItem, total_items: int, width: int, height: int, no_words: bool):
        self.item = item
        self.total_items = total_items
        self.width = width
        self.height = height
        self.no_words = no_words
        self.header_h = 134

        self.base = Image.new("RGB", (width, height), CANVAS_RGB)
        draw = ImageDraw.Draw(self.base)

        if no_words:
            self.clock_font = load_font(96, bold=True, mono=True)
            title_font = load_font(56, bold=True)
            title = f"Recording {item.index} / {total_items}"
            tw, th = _text_size(draw, title, title_font)
            draw.text(((width - tw) // 2, height // 2 - th - 64), title, font=title_font, fill=TEXT_PRIMARY)
            self.word_font = None
            self.word_boxes: list[_WordBox] = []
        else:
            self.clock_font = load_font(62, bold=True, mono=True)
            draw.rectangle([0, 0, width, self.header_h], fill=HEADER_BG)
            draw.line([0, self.header_h, width, self.header_h], fill=DIVIDER_COLOR, width=2)

            meta_font = load_font(29, bold=True)
            sub_font = load_font(25, bold=False)

            nodes_str = ", ".join(item.nodes) if item.nodes else "-"
            node_label = "nodes" if len(item.nodes) > 1 else "node"
            scene_part = f"   scene: {item.scene}" if item.scene else ""
            row1 = f"#{item.index} / {total_items}{scene_part}   {node_label}: {nodes_str}"
            row2 = f"voice: {item.voice}"

            # Truncate row1 safely if extremely long so it never collides with the clock.
            max_header_text_w = width - 340
            while len(row1) > 16 and _text_size(draw, row1, meta_font)[0] > max_header_text_w:
                row1 = row1[:-4] + "..."

            draw.text((40, 26), row1, font=meta_font, fill=TEXT_ACCENT)
            draw.text((40, 74), row2, font=sub_font, fill=TEXT_MUTED)

            main_top = self.header_h + 38
            main_left = 48
            main_w = width - 96
            main_h = height - main_top - 40

            if item.words:
                self.word_font, self.word_boxes = _layout_words(draw, item.words, main_left, main_top, main_w, main_h)
                for box in self.word_boxes:
                    draw.text((box.x, box.y), box.prefix, font=self.word_font, fill=INDEX_COLOR)
                    draw.text((box.x + box.prefix_w, box.y), box.word, font=self.word_font, fill=TEXT_PRIMARY)
            else:
                self.word_font = load_font(32, bold=False)
                self.word_boxes = []
                msg = "(no words)"
                mw, mh = _text_size(draw, msg, self.word_font)
                draw.text(((width - mw) // 2, main_top + (main_h - mh) // 2), msg, font=self.word_font, fill=TEXT_MUTED)

    def _active_word_index(self, rel_t: float, frame_step: float) -> int | None:
        if not self.word_boxes:
            return None
        mid = rel_t + 0.5 * frame_step
        for i, box in enumerate(self.word_boxes):
            if box.start_s is not None and box.end_s is not None:
                if box.start_s <= mid <= box.end_s:
                    return i
        # Secondary check: short word fully inside this frame window.
        win_end = rel_t + frame_step
        for i, box in enumerate(self.word_boxes):
            if box.start_s is not None and box.end_s is not None:
                if box.start_s < win_end and box.end_s > rel_t:
                    return i
        return None

    def render_bytes(self, rel_t: float, frame_step: float) -> bytes:
        img = self.base.copy()
        draw = ImageDraw.Draw(img)
        clock_str = f"{max(0.0, rel_t):.1f} s"
        frac = min(1.0, max(0.0, rel_t / self.item.duration_s)) if self.item.duration_s > 0 else 0.0

        if self.no_words:
            cw, ch = _text_size(draw, clock_str, self.clock_font)
            draw.text(((self.width - cw) // 2, self.height // 2 - 10), clock_str, font=self.clock_font, fill=CLOCK_COLOR)
            bar_w = int(self.width * 0.5)
            bar_x = (self.width - bar_w) // 2
            bar_y = self.height // 2 + ch + 46
            draw.rectangle([bar_x, bar_y, bar_x + bar_w, bar_y + 8], fill=PROGRESS_BG)
            if frac > 0:
                draw.rectangle([bar_x, bar_y, bar_x + int(bar_w * frac), bar_y + 8], fill=PROGRESS_FG)
        else:
            cw, ch = _text_size(draw, clock_str, self.clock_font)
            draw.text((self.width - cw - 40, (self.header_h - ch) // 2 - 4), clock_str, font=self.clock_font, fill=CLOCK_COLOR)
            # Progress bar along the bottom edge of the header.
            bar_y = self.header_h - 4
            draw.rectangle([0, bar_y, self.width, self.header_h], fill=PROGRESS_BG)
            if frac > 0:
                draw.rectangle([0, bar_y, int(self.width * frac), self.header_h], fill=PROGRESS_FG)

            active_idx = self._active_word_index(rel_t, frame_step)
            if active_idx is not None and self.word_font is not None:
                box = self.word_boxes[active_idx]
                pad_x, pad_y = 8, 5
                x0 = box.x - pad_x
                y0 = box.y - pad_y
                x1 = box.x + box.prefix_w + box.word_w + pad_x
                y1 = box.y + box.h + pad_y
                draw.rounded_rectangle([x0, y0, x1, y1], radius=8, fill=HIGHLIGHT_BG)
                draw.text((box.x, box.y), box.prefix, font=self.word_font, fill=(75, 58, 12))
                draw.text((box.x + box.prefix_w, box.y), box.word, font=self.word_font, fill=HIGHLIGHT_TEXT)

        return img.tobytes()


def collect_job_items(
    facts_paths: Sequence[Path],
    sounds_map: Mapping[str, Path | str] | None = None,
) -> list[FilmItem]:
    """Collects unique voiced recordings across one or more scene facts JSON files."""
    norm_map = {k.lower(): Path(v) for k, v in (sounds_map or {}).items()}
    seen: dict[str, FilmItem] = {}
    items: list[FilmItem] = []

    for facts_path in facts_paths:
        facts_path = Path(facts_path)
        facts = json.loads(facts_path.read_text(encoding="utf-8"))
        scene_name = str(facts.get("meta", {}).get("scene") or facts_path.stem)

        for line in facts.get("lines") or []:
            voice = line.get("voice")
            if not voice:
                continue
            voice_str = str(voice).strip()
            if not voice_str:
                continue
            vkey = voice_str.lower()
            node = str(line.get("node") or "").strip()

            if vkey in seen:
                existing = seen[vkey]
                node_label = node if (not node or scene_name == existing.scene) else f"{scene_name}:{node}"
                if node_label and node_label not in existing.nodes:
                    existing.nodes.append(node_label)
                if not existing.words:
                    existing.words = normalize_words(line.get("words"), str(line.get("text") or ""))
                continue

            words = normalize_words(line.get("words"), str(line.get("text") or ""))
            item = FilmItem(
                index=len(items) + 1,
                voice=voice_str,
                scene=scene_name,
                nodes=[node] if node else [],
                words=words,
                wav_path=norm_map.get(vkey),
            )
            seen[vkey] = item
            items.append(item)

    return items


def build_film_from_items(
    items: Sequence[FilmItem],
    clips_dir: Path,
    out_dir: Path,
    *,
    no_words: bool = False,
    force: bool = False,
    fps: int = DEFAULT_FPS,
    gap_s: float = DEFAULT_GAP_S,
    tone_hz: float = DEFAULT_TONE_HZ,
    tone_s: float = DEFAULT_TONE_S,
    tone_db: float = DEFAULT_TONE_DB,
    width: int = DEFAULT_WIDTH,
    height: int = DEFAULT_HEIGHT,
) -> dict[str, Path]:
    """Decodes clips, renders listen.mp4, and writes listen.json and words.json."""
    if not items:
        raise ValueError("No voiced recordings provided to build film.")

    clips_dir = Path(clips_dir)
    out_dir = Path(out_dir)
    clips_dir.mkdir(parents=True, exist_ok=True)
    out_dir.mkdir(parents=True, exist_ok=True)

    gap_pcm = make_gap_pcm(gap_s=gap_s, tone_hz=tone_hz, tone_s=tone_s, tone_db=tone_db, sample_rate=SAMPLE_RATE)
    audio_chunks: list[np.ndarray] = []
    # Segments: ("clip", item_idx, start_s, end_s) or ("gap", next_item_index, start_s, end_s)
    segments: list[tuple[str, int, float, float]] = []

    cursor_samples = 0
    resolved_items: list[FilmItem] = []
    for idx, item in enumerate(items, start=1):
        clip_wav = clips_dir / f"{item.voice}.wav"
        if item.wav_path is not None:
            decode_to_wav(item.wav_path, clip_wav, force=force)
        elif not clip_wav.exists() or clip_wav.stat().st_size <= 44:
            raise FileNotFoundError(f"Missing audio source for voice '{item.voice}' (not in clips_dir and no source path)")

        pcm = read_pcm_mono_24k(clip_wav)
        if len(pcm) == 0:
            raise ValueError(f"Decoded clip for '{item.voice}' is empty: {clip_wav}")

        start_s = cursor_samples / SAMPLE_RATE
        dur_s = len(pcm) / SAMPLE_RATE
        end_s = (cursor_samples + len(pcm)) / SAMPLE_RATE

        resolved = FilmItem(
            index=idx,
            voice=item.voice,
            scene=item.scene,
            nodes=list(item.nodes),
            words=item.words,
            wav_path=clip_wav,
            start_s=round(start_s, 3),
            end_s=round(end_s, 3),
            duration_s=round(dur_s, 3),
        )
        resolved_items.append(resolved)
        audio_chunks.append(pcm)
        segments.append(("clip", idx - 1, start_s, end_s))
        cursor_samples += len(pcm)

        if idx < len(items):
            gap_start_s = cursor_samples / SAMPLE_RATE
            audio_chunks.append(gap_pcm)
            cursor_samples += len(gap_pcm)
            gap_end_s = cursor_samples / SAMPLE_RATE
            segments.append(("gap", idx + 1, gap_start_s, gap_end_s))

    full_audio = np.concatenate(audio_chunks)
    total_s = len(full_audio) / SAMPLE_RATE

    tmp_audio = out_dir / f".listen_audio.{os.getpid()}.tmp.wav"
    tmp_mp4 = out_dir / f".listen.{os.getpid()}.tmp.mp4"
    out_mp4 = out_dir / "listen.mp4"
    out_listen = out_dir / "listen.json"
    out_words = out_dir / "words.json"

    write_pcm_wav(tmp_audio, full_audio, SAMPLE_RATE)

    cmd = [
        "ffmpeg",
        "-v",
        "error",
        "-y",
        "-f",
        "rawvideo",
        "-pix_fmt",
        "rgb24",
        "-s",
        f"{width}x{height}",
        "-r",
        str(fps),
        "-i",
        "pipe:0",
        "-i",
        str(tmp_audio),
        "-c:v",
        "libx264",
        "-preset",
        "ultrafast",
        "-tune",
        "stillimage",
        "-crf",
        "26",
        "-pix_fmt",
        "yuv420p",
        "-c:a",
        "aac",
        "-b:a",
        "96k",
        "-ar",
        str(SAMPLE_RATE),
        "-ac",
        "1",
        "-movflags",
        "+faststart",
        str(tmp_mp4),
    ]

    n_frames = max(1, int(math.ceil(total_s * fps)))
    frame_step = 1.0 / fps
    total_items = len(resolved_items)

    renderers: dict[int, _RecordingRenderer] = {}
    sep_cache: dict[int, bytes] = {}
    seg_idx = 0

    try:
        proc = subprocess.Popen(cmd, stdin=subprocess.PIPE, stderr=subprocess.PIPE)
        assert proc.stdin is not None
        try:
            for f in range(n_frames):
                t = f * frame_step
                t_mid = (f + 0.5) * frame_step
                while seg_idx + 1 < len(segments) and t_mid >= segments[seg_idx][3]:
                    seg_idx += 1

                kind, ref, seg_start, _seg_end = segments[seg_idx]
                if kind == "clip":
                    renderer = renderers.get(ref)
                    if renderer is None:
                        renderer = _RecordingRenderer(resolved_items[ref], total_items, width, height, no_words)
                        renderers[ref] = renderer
                    rel_t = max(0.0, t - seg_start)
                    frame_bytes = renderer.render_bytes(rel_t, frame_step)
                else:
                    frame_bytes = sep_cache.get(ref)
                    if frame_bytes is None:
                        frame_bytes = _render_separator_bytes(ref, total_items, width, height)
                        sep_cache[ref] = frame_bytes

                proc.stdin.write(frame_bytes)
        finally:
            proc.stdin.close()

        stderr_bytes = proc.stderr.read() if proc.stderr is not None else b""
        ret = proc.wait()
        if ret != 0:
            err = stderr_bytes.decode("utf-8", "replace").strip()
            raise RuntimeError(f"ffmpeg failed encoding {out_mp4}: {err}")

        tmp_mp4.replace(out_mp4)
    except BaseException:
        tmp_mp4.unlink(missing_ok=True)
        raise
    finally:
        tmp_audio.unlink(missing_ok=True)

    # Also write an audio-only copy (`listen.m4a`) so listeners can do a blind first hearing without seeing video words.
    out_m4a = out_dir / "listen.m4a"
    tmp_m4a = out_dir / ".listen.m4a.tmp.m4a"
    try:
        res_m4a = subprocess.run(
            ["ffmpeg", "-y", "-v", "error", "-i", str(out_mp4), "-vn", "-c:a", "copy", str(tmp_m4a)],
            capture_output=True,
        )
        if res_m4a.returncode != 0:
            err = res_m4a.stderr.decode("utf-8", "replace").strip()
            raise RuntimeError(f"ffmpeg failed extracting audio track {out_m4a}: {err}")
        tmp_m4a.replace(out_m4a)
    except BaseException:
        tmp_m4a.unlink(missing_ok=True)
        raise

    # listen.json: strictly NO text and NO writer notes.
    listen_rows = [
        {
            "index": item.index,
            "voice": item.voice,
            "scene": item.scene,
            "nodes": item.nodes,
            "start_s": item.start_s,
            "end_s": item.end_s,
            "duration_s": item.duration_s,
        }
        for item in resolved_items
    ]
    out_listen.write_text(json.dumps(listen_rows, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")

    # words.json: numbered words WITHOUT any writer notes.
    words_rows = [
        {
            "index": item.index,
            "voice": item.voice,
            "scene": item.scene,
            "nodes": item.nodes,
            "words": item.words,
        }
        for item in resolved_items
    ]
    out_words.write_text(json.dumps(words_rows, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")

    return {"mp4": out_mp4, "m4a": out_m4a, "listen": out_listen, "words": out_words}


def build_job_film(
    facts_paths: Sequence[Path],
    sounds_map: Mapping[str, Path | str] | None,
    clips_dir: Path,
    out_dir: Path,
    *,
    no_words: bool = False,
    force: bool = False,
    fps: int = DEFAULT_FPS,
    gap_s: float = DEFAULT_GAP_S,
    tone_hz: float = DEFAULT_TONE_HZ,
    tone_s: float = DEFAULT_TONE_S,
    tone_db: float = DEFAULT_TONE_DB,
    width: int = DEFAULT_WIDTH,
    height: int = DEFAULT_HEIGHT,
) -> dict[str, Path]:
    """Collects unique recordings from facts JSONs and builds the job's listening film."""
    items = collect_job_items(facts_paths, sounds_map)
    return build_film_from_items(
        items,
        clips_dir=clips_dir,
        out_dir=out_dir,
        no_words=no_words,
        force=force,
        fps=fps,
        gap_s=gap_s,
        tone_hz=tone_hz,
        tone_s=tone_s,
        tone_db=tone_db,
        width=width,
        height=height,
    )


def load_list_items(list_path: Path) -> list[FilmItem]:
    """Loads custom items from a JSONL file ({voice, wav, scene, node, text, words})."""
    items: list[FilmItem] = []
    for raw_line in Path(list_path).read_text(encoding="utf-8").splitlines():
        line = raw_line.strip()
        if not line:
            continue
        row = json.loads(line)
        voice = str(row["voice"]).strip()
        wav = row.get("wav") or row.get("path") or row.get("src")
        scene = str(row.get("scene") or "")
        if "nodes" in row and isinstance(row["nodes"], list):
            nodes = [str(n) for n in row["nodes"] if str(n)]
        else:
            node = str(row.get("node") or "").strip()
            nodes = [node] if node else []
        words = normalize_words(row.get("words"), str(row.get("text") or ""))
        items.append(
            FilmItem(
                index=len(items) + 1,
                voice=voice,
                scene=scene,
                nodes=nodes,
                words=words,
                wav_path=Path(wav) if wav else None,
            )
        )
    return items


def _cmd_job(args: argparse.Namespace) -> int:
    sounds_map = load_sounds_map(args.recordings) if args.recordings else {}
    outputs = build_job_film(
        args.facts,
        sounds_map,
        args.clips,
        args.out,
        no_words=args.no_words,
        force=args.force,
        fps=args.fps,
        gap_s=args.gap,
    )
    listen = json.loads(outputs["listen"].read_text(encoding="utf-8"))
    total_s = listen[-1]["end_s"] if listen else 0.0
    print(f"wrote {outputs['mp4']} ({len(listen)} recordings, {total_s:.1f} s)")
    return 0


def _cmd_clips(args: argparse.Namespace) -> int:
    sounds_map = load_sounds_map(args.recordings)
    wanted: list[str]
    if args.voices:
        wanted = []
        for chunk in args.voices:
            for name in chunk.split(","):
                name = name.strip().lower()
                if name:
                    wanted.append(name)
    else:
        wanted = list(sounds_map.keys())

    decoded = 0
    reused = 0
    failed = 0
    args.clips.mkdir(parents=True, exist_ok=True)
    for voice in wanted:
        src = sounds_map.get(voice)
        if src is None:
            print(f"missing source for {voice}", file=sys.stderr)
            failed += 1
            continue
        dst = args.clips / f"{voice}.wav"
        existed = dst.exists() and dst.stat().st_size > 44
        try:
            decode_to_wav(src, dst, force=args.force)
            if existed and not args.force:
                reused += 1
            else:
                decoded += 1
        except Exception as exc:
            print(f"failed {voice}: {exc}", file=sys.stderr)
            failed += 1

    print(f"clips: {decoded} decoded, {reused} reused, {failed} failed")
    return 1 if failed else 0


def _cmd_from_list(args: argparse.Namespace) -> int:
    items = load_list_items(args.list)
    clips_dir = args.clips if args.clips is not None else (args.out / "clips")
    outputs = build_film_from_items(
        items,
        clips_dir=clips_dir,
        out_dir=args.out,
        no_words=args.no_words,
        force=args.force,
        fps=args.fps,
        gap_s=args.gap,
    )
    listen = json.loads(outputs["listen"].read_text(encoding="utf-8"))
    total_s = listen[-1]["end_s"] if listen else 0.0
    print(f"wrote {outputs['mp4']} ({len(listen)} recordings, {total_s:.1f} s)")
    return 0


def _build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = parser.add_subparsers(dest="command", required=True)

    p_job = sub.add_parser("job", help="Build listen.mp4, listen.json, and words.json for a job from facts JSON files.")
    p_job.add_argument("--facts", nargs="+", type=Path, required=True, help="One or more scene facts JSON files.")
    p_job.add_argument("--recordings", nargs="+", type=Path, default=[], help="RECORDINGS.jsonl mapping voice -> wav path.")
    p_job.add_argument("--clips", type=Path, required=True, help="Directory for decoded <voice>.wav clips.")
    p_job.add_argument("--out", type=Path, required=True, help="Output job directory.")
    p_job.add_argument("--no-words", action="store_true", help="Render blind video with recording number and clock only.")
    p_job.add_argument("--force", action="store_true", help="Re-decode WAV clips even if already present.")
    p_job.add_argument("--fps", type=int, default=DEFAULT_FPS, help=f"Video frame rate (default {DEFAULT_FPS}).")
    p_job.add_argument("--gap", type=float, default=DEFAULT_GAP_S, help=f"Pause between recordings in seconds (default {DEFAULT_GAP_S}).")
    p_job.set_defaults(func=_cmd_job)

    p_clips = sub.add_parser("clips", help="Batch-decode KOTOR recordings into standard 24 kHz mono WAVs.")
    p_clips.add_argument("--recordings", nargs="+", type=Path, required=True, help="RECORDINGS.jsonl mapping voice -> wav path.")
    p_clips.add_argument("--clips", type=Path, required=True, help="Destination directory for <voice>.wav files.")
    p_clips.add_argument("--voices", nargs="+", help="Optional comma-separated voice IDs to decode.")
    p_clips.add_argument("--force", action="store_true", help="Re-decode WAV clips even if already present.")
    p_clips.set_defaults(func=_cmd_clips)

    p_list = sub.add_parser("from-list", help="Build listen.mp4, listen.json, and words.json from a custom JSONL list.")
    p_list.add_argument("--list", type=Path, required=True, help="JSONL of {voice, wav, scene, node, text, words}.")
    p_list.add_argument("--clips", type=Path, default=None, help="Directory for decoded <voice>.wav clips.")
    p_list.add_argument("--out", type=Path, required=True, help="Output directory.")
    p_list.add_argument("--no-words", action="store_true", help="Render blind video with recording number and clock only.")
    p_list.add_argument("--force", action="store_true", help="Re-decode WAV clips even if already present.")
    p_list.add_argument("--fps", type=int, default=DEFAULT_FPS, help=f"Video frame rate (default {DEFAULT_FPS}).")
    p_list.add_argument("--gap", type=float, default=DEFAULT_GAP_S, help=f"Pause between recordings in seconds (default {DEFAULT_GAP_S}).")
    p_list.set_defaults(func=_cmd_from_list)

    return parser


def main(argv: Sequence[str] | None = None) -> int:
    parser = _build_parser()
    args = parser.parse_args(argv)
    return args.func(args)


if __name__ == "__main__":
    sys.exit(main())
