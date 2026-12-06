#!/usr/bin/env python3
"""Decode PNG screenshots captured under `KJK_OVERDRAW_DEBUG=1` or `2`.

Each fragment draw adds `1 / scale` (default `scale = 32`) into one of three
additive RGB buckets:
  - R: opaque / env-masked / punch-through cutout surfaces
  - G: alpha-blended-opaque (`OpaqueAlpha`) and grass surfaces
  - B: true transparent / particle / additive surfaces

Pure stdlib Python (zero external dependencies).
"""

from __future__ import annotations

import argparse
import io
import json
import struct
import sys
import zlib
from pathlib import Path

PNG_SIG = b"\x89PNG\r\n\x1a\n"


def _paeth(a: int, b: int, c: int) -> int:
    p = a + b - c
    pa = abs(p - a)
    pb = abs(p - b)
    pc = abs(p - c)
    if pa <= pb and pa <= pc:
        return a
    if pb <= pc:
        return b
    return c


def decode_png_rgb(data: bytes) -> tuple[int, int, bytearray]:
    """Decode an 8-bit RGB or RGBA PNG into `(width, height, rgb_bytes)`."""
    if not data.startswith(PNG_SIG):
        raise ValueError("not a valid PNG signature")
    pos = 8
    width = height = bit_depth = color_type = 0
    idat = bytearray()
    while pos + 8 <= len(data):
        length, tag = struct.unpack(">I4s", data[pos : pos + 8])
        pos += 8
        payload = data[pos : pos + length]
        pos += length + 4  # skip CRC
        if tag == b"IHDR":
            width, height, bit_depth, color_type, comp, flt, interlace = struct.unpack(
                ">IIBBBBB", payload
            )
            if bit_depth != 8 or color_type not in (2, 6) or comp != 0 or flt != 0 or interlace != 0:
                raise ValueError(
                    f"unsupported PNG format (depth={bit_depth}, color={color_type}, interlace={interlace})"
                )
        elif tag == b"IDAT":
            idat.extend(payload)
        elif tag == b"IEND":
            break
    if width == 0 or height == 0:
        raise ValueError("missing IHDR dimensions")

    channels = 3 if color_type == 2 else 4
    stride = width * channels
    raw = zlib.decompress(bytes(idat))
    expected = (stride + 1) * height
    if len(raw) != expected:
        raise ValueError(f"unexpected raw scanline length {len(raw)} != {expected}")

    prev = bytearray(stride)
    rgb = bytearray(width * height * 3)
    out_idx = 0
    for y in range(height):
        row_start = y * (stride + 1)
        ftype = raw[row_start]
        row = bytearray(raw[row_start + 1 : row_start + 1 + stride])
        if ftype == 1:
            for i in range(channels, stride):
                row[i] = (row[i] + row[i - channels]) & 0xFF
        elif ftype == 2:
            for i in range(stride):
                row[i] = (row[i] + prev[i]) & 0xFF
        elif ftype == 3:
            for i in range(stride):
                left = row[i - channels] if i >= channels else 0
                row[i] = (row[i] + ((left + prev[i]) >> 1)) & 0xFF
        elif ftype == 4:
            for i in range(stride):
                left = row[i - channels] if i >= channels else 0
                up = prev[i]
                up_left = prev[i - channels] if i >= channels else 0
                row[i] = (row[i] + _paeth(left, up, up_left)) & 0xFF
        elif ftype != 0:
            raise ValueError(f"unknown PNG filter type {ftype}")
        prev = row
        if channels == 3:
            rgb[out_idx : out_idx + width * 3] = row
            out_idx += width * 3
        else:
            for x in range(width):
                s = x * 4
                rgb[out_idx] = row[s]
                rgb[out_idx + 1] = row[s + 1]
                rgb[out_idx + 2] = row[s + 2]
                out_idx += 3
    return width, height, rgb


def encode_png_rgb(width: int, height: int, rgb: bytes) -> bytes:
    """Encode 8-bit RGB bytes into a valid PNG (used for self-tests)."""
    stride = width * 3
    raw = bytearray((stride + 1) * height)
    for y in range(height):
        raw[y * (stride + 1)] = 0
        raw[y * (stride + 1) + 1 : (y + 1) * (stride + 1)] = rgb[y * stride : (y + 1) * stride]

    def chunk(tag: bytes, payload: bytes) -> bytes:
        return (
            struct.pack(">I", len(payload))
            + tag
            + payload
            + struct.pack(">I", zlib.crc32(tag + payload) & 0xFFFFFFFF)
        )

    ihdr = struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0)
    return (
        PNG_SIG
        + chunk(b"IHDR", ihdr)
        + chunk(b"IDAT", zlib.compress(bytes(raw), level=6))
        + chunk(b"IEND", b"")
    )


def _srgb_to_linear(u: float) -> float:
    if u <= 0.04045:
        return u / 12.92
    return ((u + 0.055) / 1.055) ** 2.4


def _linear_to_srgb(u: float) -> float:
    if u <= 0.0031308:
        return 12.92 * u
    return 1.055 * (u ** (1.0 / 2.4)) - 0.055


def analyze_overdraw(
    width: int, height: int, rgb: bytearray, scale: float = 32.0, srgb: bool = False
) -> dict:
    pixels = width * height
    if pixels == 0:
        raise ValueError("empty image")

    # Byte-level lookup tables avoid per-pixel floating point work at 4K.
    if srgb:
        ch_lut = [round(_srgb_to_linear(b / 255.0) * scale) for b in range(256)]
    else:
        ch_lut = [round(b * scale / 255.0) for b in range(256)]
    r_hist: dict[int, int] = {}
    g_hist: dict[int, int] = {}
    b_hist: dict[int, int] = {}
    t_hist: dict[int, int] = {}

    r_sum = g_sum = b_sum = t_sum = 0
    over4 = over8 = 0
    r_max = g_max = b_max = t_max = 0

    for i in range(0, len(rgb), 3):
        r = ch_lut[rgb[i]]
        g = ch_lut[rgb[i + 1]]
        b = ch_lut[rgb[i + 2]]
        tot = r + g + b
        r_sum += r
        g_sum += g
        b_sum += b
        t_sum += tot
        if r > r_max:
            r_max = r
        if g > g_max:
            g_max = g
        if b > b_max:
            b_max = b
        if tot > t_max:
            t_max = tot
        if tot > 4:
            over4 += 1
        if tot > 8:
            over8 += 1
        r_hist[r] = r_hist.get(r, 0) + 1
        g_hist[g] = g_hist.get(g, 0) + 1
        b_hist[b] = b_hist.get(b, 0) + 1
        t_hist[tot] = t_hist.get(tot, 0) + 1

    def p95_from_hist(hist: dict[int, int]) -> int:
        target = int(0.95 * pixels)
        acc = 0
        for k in sorted(hist):
            acc += hist[k]
            if acc >= target:
                return k
        return 0

    return {
        "width": width,
        "height": height,
        "pixels": pixels,
        "scale": scale,
        "srgb": srgb,
        "opaque": {
            "mean": round(r_sum / pixels, 4),
            "p95": p95_from_hist(r_hist),
            "max": r_max,
        },
        "cutout_grass": {
            "mean": round(g_sum / pixels, 4),
            "p95": p95_from_hist(g_hist),
            "max": g_max,
        },
        "transparent": {
            "mean": round(b_sum / pixels, 4),
            "p95": p95_from_hist(b_hist),
            "max": b_max,
        },
        "total": {
            "mean": round(t_sum / pixels, 4),
            "p95": p95_from_hist(t_hist),
            "max": t_max,
            "pct_over_4": round(100.0 * over4 / pixels, 3),
            "pct_over_8": round(100.0 * over8 / pixels, 3),
        },
    }


def _self_test() -> int:
    # 100 pixels: 90 with (1 opaque, 0 cutout, 0 transparent) => total 1
    # 6 with (1 opaque, 2 cutout, 2 transparent) => total 5 (>4)
    # 4 with (1 opaque, 0 cutout, 9 transparent) => total 10 (>8)
    scale = 32.0
    to_byte = lambda cnt: min(255, round(cnt * 255.0 / scale))
    buf = bytearray()
    for _ in range(90):
        buf.extend((to_byte(1), 0, 0))
    for _ in range(6):
        buf.extend((to_byte(1), to_byte(2), to_byte(2)))
    for _ in range(4):
        buf.extend((to_byte(1), 0, to_byte(9)))
    png = encode_png_rgb(10, 10, bytes(buf))
    w, h, decoded = decode_png_rgb(png)
    stats = analyze_overdraw(w, h, decoded, scale=scale)
    assert stats["opaque"]["mean"] == 1.0, stats
    assert stats["total"]["max"] == 10, stats
    assert stats["total"]["p95"] == 5, stats
    assert abs(stats["total"]["pct_over_4"] - 10.0) < 1e-3, stats
    assert abs(stats["total"]["pct_over_8"] - 4.0) < 1e-3, stats

    # Verify linear and sRGB encoding/decoding across low, mid, and near-saturation counts.
    for test_scale, counts in [
        (32.0, [1, 2, 16, 31, 32]),
        (64.0, [1, 2, 16, 32, 60, 64]),
        (128.0, [1, 2, 16, 32, 60, 120]),
    ]:
        lin_buf = bytearray()
        srgb_buf = bytearray()
        for c in counts:
            lin_buf.extend((min(255, round(c * 255.0 / test_scale)), 0, 0))
            srgb_buf.extend((min(255, round(_linear_to_srgb(min(1.0, c / test_scale)) * 255.0)), 0, 0))
        lin_stats = analyze_overdraw(len(counts), 1, lin_buf, scale=test_scale, srgb=False)
        srgb_stats = analyze_overdraw(len(counts), 1, srgb_buf, scale=test_scale, srgb=True)
        expected_mean = round(sum(counts) / len(counts), 4)
        assert abs(lin_stats["opaque"]["mean"] - expected_mean) <= 1e-3, (test_scale, lin_stats)
        assert abs(srgb_stats["opaque"]["mean"] - expected_mean) <= (1.0 if test_scale == 128.0 else 1e-3), (
            test_scale,
            srgb_stats,
        )

    print("overdraw.py --self-test: PASS")
    return 0


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("png", nargs="*", help="Overdraw debug PNG file(s)")
    parser.add_argument("--scale", type=float, default=32.0, help="Count divisor used by shader (default: 32)")
    parser.add_argument("--srgb", action="store_true", help="Decode 8-bit sRGB PNG channels to linear before scaling")
    parser.add_argument("--json", action="store_true", help="Emit JSON output")
    parser.add_argument("--self-test", action="store_true", help="Run internal self-test")
    args = parser.parse_args()

    if args.self_test:
        return _self_test()
    if not args.png:
        parser.error("provide at least one PNG path or --self-test")

    results = []
    for path_str in args.png:
        path = Path(path_str)
        w, h, rgb = decode_png_rgb(path.read_bytes())
        row = analyze_overdraw(w, h, rgb, scale=args.scale, srgb=args.srgb)
        row["file"] = str(path)
        results.append(row)

    if args.json:
        print(json.dumps(results, indent=2))
    else:
        for r in results:
            t = r["total"]
            print(
                f"{r['file']} ({r['width']}x{r['height']}): "
                f"total mean={t['mean']:.2f} p95={t['p95']} max={t['max']} "
                f">4={t['pct_over_4']:.2f}% >8={t['pct_over_8']:.2f}% | "
                f"R(opaque)={r['opaque']['mean']:.2f} "
                f"G(cutout/grass)={r['cutout_grass']['mean']:.2f} "
                f"B(blend)={r['transparent']['mean']:.2f}"
            )
    return 0


if __name__ == "__main__":
    sys.exit(main())
