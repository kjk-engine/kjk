"""Tests film.py decoding, job film generation, deduplication, --no-words, clips, and from-list modes.

    python test_film.py
"""

from __future__ import annotations

import json
import os
import subprocess
import sys
import tempfile
import wave
from pathlib import Path

import numpy as np
from PIL import Image

import film

HERE = Path(__file__).resolve().parent
EXAMPLE_FACTS = HERE / "scene.example.facts.json"


def _make_sine_wav(path: Path, duration_s: float, freq_hz: float, rate: int = 24000, channels: int = 1) -> None:
    n = int(round(duration_s * rate))
    t = np.arange(n, dtype=np.float64) / rate
    sig = (0.35 * 32767.0 * np.sin(2.0 * np.pi * freq_hz * t)).astype("<i2")
    if channels == 2:
        sig = np.repeat(sig[:, None], 2, axis=1).reshape(-1)
    with wave.open(str(path), "wb") as wf:
        wf.setnchannels(channels)
        wf.setsampwidth(2)
        wf.setframerate(rate)
        wf.writeframes(sig.tobytes())


def _make_mp3_bytes(duration_s: float, freq_hz: float) -> bytes:
    with tempfile.TemporaryDirectory() as tmp:
        src = Path(tmp) / "src.wav"
        dst = Path(tmp) / "src.mp3"
        _make_sine_wav(src, duration_s, freq_hz, rate=24000, channels=1)
        subprocess.run(
            ["ffmpeg", "-v", "error", "-y", "-i", str(src), "-c:a", "libmp3lame", "-b:a", "64k", str(dst)],
            check=True,
        )
        return dst.read_bytes()


def _make_fake_riff50_mp3(path: Path, duration_s: float, freq_hz: float) -> None:
    mp3_bytes = _make_mp3_bytes(duration_s, freq_hz)
    # KOTOR's 58-byte fake RIFF size-50 header: "RIFF" + uint32(50) + 50 dummy bytes.
    fake_header = b"RIFF" + (50).to_bytes(4, "little") + b"WAVE" + b"\x00" * 46
    assert len(fake_header) == 58
    path.write_bytes(fake_header + mp3_bytes)


def _make_fake_470_mp3(path: Path, duration_s: float, freq_hz: float) -> None:
    mp3_bytes = _make_mp3_bytes(duration_s, freq_hz)
    # KOTOR's 470-byte fake MP3 header beginning with \xff\xf3\x60\xc4.
    fake_header = b"\xff\xf3\x60\xc4" + b"\x00" * 466
    assert len(fake_header) == 470
    path.write_bytes(fake_header + mp3_bytes)


def _ffprobe(path: Path) -> dict:
    proc = subprocess.run(
        ["ffprobe", "-v", "error", "-show_format", "-show_streams", "-print_format", "json", str(path)],
        capture_output=True,
        text=True,
        check=True,
    )
    return json.loads(proc.stdout)


def _extract_frame(mp4_path: Path, at_s: float, dst_png: Path) -> Image.Image:
    subprocess.run(
        ["ffmpeg", "-v", "error", "-y", "-ss", f"{at_s:.3f}", "-i", str(mp4_path), "-frames:v", "1", str(dst_png)],
        check=True,
    )
    return Image.open(dst_png).convert("RGB")


def _extract_audio_pcm(mp4_path: Path) -> np.ndarray:
    proc = subprocess.run(
        ["ffmpeg", "-v", "error", "-i", str(mp4_path), "-ac", "1", "-ar", str(film.SAMPLE_RATE), "-f", "s16le", "pipe:1"],
        capture_output=True,
        check=True,
    )
    return np.frombuffer(proc.stdout, dtype="<i2").astype(np.float64)


def _run_cli(*args: str) -> subprocess.CompletedProcess[str]:
    return subprocess.run(
        [sys.executable, str(HERE / "film.py"), *args],
        capture_output=True,
        text=True,
        check=True,
    )


def main() -> int:
    passed = 0
    total = 6

    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as root_str:
        root = Path(root_str)
        raw_dir = root / "raw"
        raw_dir.mkdir()

        # 1. Generate synthetic sources: standard stereo 44.1kHz WAV, fake 58-byte RIFF-50 MP3, fake 470-byte MP3.
        src_01 = raw_dir / "dock_tara_01.wav"
        src_02 = raw_dir / "dock_tara_02.wav"
        src_03 = raw_dir / "dock_tara_03.wav"
        _make_sine_wav(src_01, 3.6, 440.0, rate=44100, channels=2)
        _make_fake_riff50_mp3(src_02, 4.6, 523.25)
        _make_fake_470_mp3(src_03, 3.8, 659.25)

        rec_jsonl = root / "recordings.jsonl"
        rec_rows = [
            {"voice": "dock_tara_01", "wav": str(src_01)},
            {"voice": "dock_tara_02", "wav": str(src_02)},
            {"voice": "dock_tara_03", "wav": str(src_03)},
        ]
        rec_jsonl.write_text("\n".join(json.dumps(r) for r in rec_rows) + "\n", encoding="utf-8")

        # Test 1: decode_to_wav on all three formats + reuse & force behavior.
        clips_dir = root / "clips"
        for name, src, expected_dur in (
            ("dock_tara_01", src_01, 3.6),
            ("dock_tara_02", src_02, 4.6),
            ("dock_tara_03", src_03, 3.8),
        ):
            dst = clips_dir / f"{name}.wav"
            film.decode_to_wav(src, dst)
            assert dst.exists(), f"missing {dst}"
            with wave.open(str(dst), "rb") as wf:
                assert wf.getnchannels() == 1, f"expected mono, got {wf.getnchannels()}"
                assert wf.getframerate() == 24000, f"expected 24kHz, got {wf.getframerate()}"
                assert wf.getsampwidth() == 2, f"expected 16-bit, got {wf.getsampwidth()}"
                dur = wf.getnframes() / wf.getframerate()
                assert abs(dur - expected_dur) < 0.15, f"{name} duration {dur} != ~{expected_dur}"

        # Reuse without force preserves mtime; force=True rewrites.
        dst_01 = clips_dir / "dock_tara_01.wav"
        old_mtime = dst_01.stat().st_mtime - 10.0
        os.utime(dst_01, (old_mtime, old_mtime))
        film.decode_to_wav(src_01, dst_01, force=False)
        assert abs(dst_01.stat().st_mtime - old_mtime) < 0.01, "expected existing clip reuse"
        film.decode_to_wav(src_01, dst_01, force=True)
        assert dst_01.stat().st_mtime > old_mtime + 1.0, "expected --force to rewrite clip"
        passed += 1

        # Test 2: CLI `film.py job` with scene.example.facts.json + verify ffprobe, listen.json, words.json, and marker tone.
        job_dir = root / "job_normal"
        _run_cli(
            "job",
            "--facts",
            str(EXAMPLE_FACTS),
            "--recordings",
            str(rec_jsonl),
            "--clips",
            str(clips_dir),
            "--out",
            str(job_dir),
        )
        mp4_path = job_dir / "listen.mp4"
        listen_path = job_dir / "listen.json"
        words_path = job_dir / "words.json"
        assert mp4_path.exists() and listen_path.exists() and words_path.exists()

        listen = json.loads(listen_path.read_text(encoding="utf-8"))
        words = json.loads(words_path.read_text(encoding="utf-8"))
        assert len(listen) == 3, f"expected 3 voiced recordings (silent E1 skipped), got {len(listen)}"
        assert len(words) == 3

        expected_listen_keys = {"index", "voice", "scene", "nodes", "start_s", "end_s", "duration_s"}
        for idx, row in enumerate(listen, start=1):
            assert set(row.keys()) == expected_listen_keys, f"unexpected keys: {row.keys()}"
            assert row["index"] == idx
            assert row["scene"] == "dock_tara_01"
            assert row["duration_s"] > 3.0
        assert [r["voice"] for r in listen] == ["dock_tara_01", "dock_tara_02", "dock_tara_03"]
        assert [r["nodes"] for r in listen] == [["E0"], ["E2"], ["E3"]]

        # Verify 1.0 s gap between recordings.
        for i in range(len(listen) - 1):
            gap = listen[i + 1]["start_s"] - listen[i]["end_s"]
            assert abs(gap - 1.0) < 0.01, f"expected 1.0 s gap, got {gap}"

        # listen.json MUST contain NO dialogue text and NO writer notes.
        listen_raw = listen_path.read_text(encoding="utf-8").lower()
        for forbidden in ("clamp", "lantern", "winch", "light, busy", "puts the tool down", "afraid"):
            assert forbidden not in listen_raw, f"forbidden string {forbidden!r} leaked into listen.json"

        # words.json has numbered words and NO writer notes.
        words_raw = words_path.read_text(encoding="utf-8").lower()
        for forbidden_note in ("light, busy", "puts the tool down", "afraid, sounds like an order", "arrivals board"):
            assert forbidden_note not in words_raw, f"writer note {forbidden_note!r} leaked into words.json"
        assert words[0]["words"][0] == [0, "You", 0.1, 0.36]
        assert words[0]["words"][3] == [3, "time", 1.03, 1.29]
        assert len(words[1]["words"]) == 10
        assert len(words[2]["words"]) == 9

        # ffprobe verification of streams & duration.
        probe = _ffprobe(mp4_path)
        streams = {s["codec_type"]: s for s in probe["streams"]}
        assert "video" in streams and "audio" in streams, f"missing stream: {streams.keys()}"
        v = streams["video"]
        a = streams["audio"]
        assert v["width"] == 1280 and v["height"] == 720
        assert int(a["sample_rate"]) == 24000 and int(a["channels"]) == 1
        expected_total_s = listen[-1]["end_s"]
        actual_total_s = float(probe["format"]["duration"])
        assert abs(actual_total_s - expected_total_s) < 0.25, f"duration {actual_total_s} != ~{expected_total_s}"

        # Verify marker tone exists inside the 1.0 s gap (between clip 1 and clip 2).
        pcm = _extract_audio_pcm(mp4_path)
        g_start = int(round(listen[0]["end_s"] * film.SAMPLE_RATE))
        # Quiet edges (0.10..0.30s into gap) vs active center (0.45..0.55s into gap).
        edge_slice = pcm[g_start + int(0.10 * film.SAMPLE_RATE) : g_start + int(0.30 * film.SAMPLE_RATE)]
        mid_slice = pcm[g_start + int(0.45 * film.SAMPLE_RATE) : g_start + int(0.55 * film.SAMPLE_RATE)]
        edge_rms = float(np.sqrt(np.mean(edge_slice**2)))
        mid_rms = float(np.sqrt(np.mean(mid_slice**2)))
        assert mid_rms > 1500.0, f"expected audible marker tone in gap center, got rms={mid_rms:.1f}"
        assert edge_rms < mid_rms * 0.1, f"expected quiet gap edges, got edge_rms={edge_rms:.1f} vs mid_rms={mid_rms:.1f}"
        passed += 1

        # Test 3: Deduplication of repeated recording across multiple lines in one job.
        dup_facts = json.loads(EXAMPLE_FACTS.read_text(encoding="utf-8"))
        dup_facts["lines"].append(
            {
                "node": "E4",
                "voice": "dock_tara_01",
                "voice_kind": "spoken",
                "speaker": "tara",
                "duration_s": 3.6,
                "comes_from": ["E3->R4"],
                "can_wait": False,
                "text": "You took your time. The clamp still sticks every morning.",
                "words": dup_facts["lines"][0]["words"],
                "notes": [],
            }
        )
        dup_facts_path = root / "dup_facts.json"
        dup_facts_path.write_text(json.dumps(dup_facts), encoding="utf-8")
        dup_out = root / "job_dup"
        film.build_job_film([dup_facts_path], film.load_sounds_map([rec_jsonl]), clips_dir, dup_out)
        dup_listen = json.loads((dup_out / "listen.json").read_text(encoding="utf-8"))
        assert len(dup_listen) == 3, f"duplicate recording should only be heard once, got {len(dup_listen)}"
        assert dup_listen[0]["nodes"] == ["E0", "E4"], f"expected merged nodes ['E0', 'E4'], got {dup_listen[0]['nodes']}"
        passed += 1

        # Test 4: `--no-words` mode produces valid video visibly different from normal mode (no words in main area).
        blind_dir = root / "job_blind"
        _run_cli(
            "job",
            "--facts",
            str(EXAMPLE_FACTS),
            "--recordings",
            str(rec_jsonl),
            "--clips",
            str(clips_dir),
            "--out",
            str(blind_dir),
            "--no-words",
        )
        blind_mp4 = blind_dir / "listen.mp4"
        blind_probe = _ffprobe(blind_mp4)
        blind_streams = {s["codec_type"]: s for s in blind_probe["streams"]}
        assert "video" in blind_streams and "audio" in blind_streams
        assert abs(float(blind_probe["format"]["duration"]) - expected_total_s) < 0.25

        f_normal = _extract_frame(mp4_path, 0.4, root / "normal.png")
        f_blind = _extract_frame(blind_mp4, 0.4, root / "blind.png")
        diff = np.abs(np.asarray(f_normal, dtype=np.int16) - np.asarray(f_blind, dtype=np.int16)).mean()
        assert diff > 2.0, f"expected normal and --no-words frames to differ, mean diff={diff:.2f}"
        # Top header bar (y < 100) has header text in normal mode, plain dark background in --no-words mode.
        blind_top = np.asarray(f_blind, dtype=np.int16)[:100, :, :]
        assert np.abs(blind_top - np.array(film.CANVAS_RGB)).mean() < 2.0, "expected clean background at top of --no-words frame"
        passed += 1

        # Test 5: CLI `film.py clips --voices dock_tara_01,dock_tara_02`.
        sub_clips = root / "sub_clips"
        _run_cli("clips", "--recordings", str(rec_jsonl), "--clips", str(sub_clips), "--voices", "dock_tara_01,dock_tara_02")
        assert (sub_clips / "dock_tara_01.wav").exists()
        assert (sub_clips / "dock_tara_02.wav").exists()
        assert not (sub_clips / "dock_tara_03.wav").exists()
        passed += 1

        # Test 6: CLI `film.py from-list` with mixed timed words, untimed text containing writer notes, and blank text.
        custom_list = root / "items.jsonl"
        list_rows = [
            {
                "voice": "dock_tara_01",
                "wav": str(src_01),
                "scene": "custom_test",
                "node": "E0",
                "text": "You took your time.",
                "words": [["You", 0.1, 0.36], ["took", 0.41, 0.67], ["your", 0.72, 0.98], ["time", 1.03, 1.29]],
            },
            {
                "voice": "dock_tara_02",
                "wav": str(src_02),
                "scene": "custom_test",
                "node": "E2",
                "text": "{whispering} [GP: steps back] *sigh* Hello there.",
                "words": [],
            },
            {
                "voice": "dock_tara_03",
                "wav": str(src_03),
                "scene": "custom_test",
                "node": "E3",
                "text": "",
                "words": [],
            },
        ]
        custom_list.write_text("\n".join(json.dumps(r) for r in list_rows) + "\n", encoding="utf-8")
        list_out = root / "from_list_out"
        _run_cli("from-list", "--list", str(custom_list), "--clips", str(root / "list_clips"), "--out", str(list_out))

        list_listen = json.loads((list_out / "listen.json").read_text(encoding="utf-8"))
        list_words = json.loads((list_out / "words.json").read_text(encoding="utf-8"))
        assert len(list_listen) == 3
        assert "whispering" not in (list_out / "listen.json").read_text(encoding="utf-8").lower()
        assert "hello" not in (list_out / "listen.json").read_text(encoding="utf-8").lower()
        # Writer notes and starred noises stripped from untimed fallback text in words.json.
        assert list_words[1]["words"] == [[0, "Hello", None, None], [1, "there.", None, None]]
        assert list_words[2]["words"] == []
        list_probe = _ffprobe(list_out / "listen.mp4")
        assert len(list_probe["streams"]) == 2
        passed += 1

    print(f"{passed} of {total} tests passed")
    return 0 if passed == total else 1


if __name__ == "__main__":
    sys.exit(main())
