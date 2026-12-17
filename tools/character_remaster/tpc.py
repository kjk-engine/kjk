"""Read and write KOTOR's TPC textures, and write plain TGA files.

A TPC file starts with a 128-byte header:
- the size of the first mip level's data when it is compressed (0 when it is not);
- the alpha test value (a float);
- the width and the height (16 bits each);
- the pixel encoding (1 grey, 2 RGB or DXT1, 4 RGBA or DXT5, 12 BGRA);
- the number of mip levels.
The pixel data of every mip level follows, largest first, and then the TXI
text, if the texture has one.

numpy does the block decoding. Pillow is not needed.
"""

from __future__ import annotations

import struct
from dataclasses import dataclass
from pathlib import Path

import numpy as np

GREY = 1
RGB = 2
RGBA = 4
BGRA = 12


@dataclass
class Texture:
    width: int
    height: int
    format: str  # "dxt1", "dxt5", "grey", "rgb", "rgba" or "bgra"
    mip_count: int
    alpha_test: float
    rgba: np.ndarray  # height x width x 4, uint8, first mip level, rows as stored
    txi: str


def _dxt_colors(block: np.ndarray) -> np.ndarray:
    """The 4 colours of each DXT colour block, as an (n, 4, 3) float array."""
    c0 = block[:, 0].astype(np.uint32) | (block[:, 1].astype(np.uint32) << 8)
    c1 = block[:, 2].astype(np.uint32) | (block[:, 3].astype(np.uint32) << 8)

    def expand(c):
        r = ((c >> 11) & 31) * 255.0 / 31.0
        g = ((c >> 5) & 63) * 255.0 / 63.0
        b = (c & 31) * 255.0 / 31.0
        return np.stack([r, g, b], axis=-1)

    e0, e1 = expand(c0), expand(c1)
    opaque = (c0 > c1)[:, None]
    third = np.where(opaque, (2 * e0 + e1) / 3.0, (e0 + e1) / 2.0)
    fourth = np.where(opaque, (e0 + 2 * e1) / 3.0, 0.0)
    return np.stack([e0, e1, third, fourth], axis=1), (c0 > c1)


def _decode_dxt(data: bytes, width: int, height: int, dxt5: bool) -> np.ndarray:
    bw, bh = max(1, (width + 3) // 4), max(1, (height + 3) // 4)
    size = 16 if dxt5 else 8
    raw = np.frombuffer(data[: bw * bh * size], dtype=np.uint8).reshape(bw * bh, size)
    color_block = raw[:, 8:16] if dxt5 else raw[:, 0:8]
    colors, opaque = _dxt_colors(color_block)
    codes = color_block[:, 4:8].astype(np.uint32)
    bits = codes[:, 0] | (codes[:, 1] << 8) | (codes[:, 2] << 16) | (codes[:, 3] << 24)
    index = np.stack([(bits >> (2 * i)) & 3 for i in range(16)], axis=1)  # (n, 16)
    rgb = np.take_along_axis(colors, index[:, :, None].repeat(3, axis=2), axis=1)
    if dxt5:
        a0 = raw[:, 0].astype(np.float64)
        a1 = raw[:, 1].astype(np.float64)
        abits = np.zeros(len(raw), dtype=np.uint64)
        for i in range(6):
            abits |= raw[:, 2 + i].astype(np.uint64) << np.uint64(8 * i)
        aindex = np.stack([(abits >> np.uint64(3 * i)) & np.uint64(7) for i in range(16)], axis=1).astype(np.int64)
        eight = a0 > a1
        table = np.zeros((len(raw), 8))
        table[:, 0] = a0
        table[:, 1] = a1
        for i in range(1, 7):
            table[:, 1 + i] = np.where(eight, ((7 - i) * a0 + i * a1) / 7.0, 0)
        for i in range(1, 5):
            table[:, 1 + i] = np.where(eight, table[:, 1 + i], ((5 - i) * a0 + i * a1) / 5.0)
        table[:, 6] = np.where(eight, table[:, 6], 0.0)
        table[:, 7] = np.where(eight, table[:, 7], 255.0)
        alpha = np.take_along_axis(table, aindex, axis=1)
    else:
        alpha = np.where((~opaque)[:, None] & (index == 3), 0.0, 255.0)
    pixels = np.concatenate([rgb, alpha[:, :, None]], axis=2)  # (n, 16, 4)
    pixels = np.clip(np.rint(pixels), 0, 255).astype(np.uint8)
    pixels = pixels.reshape(bh, bw, 4, 4, 4).transpose(0, 2, 1, 3, 4).reshape(bh * 4, bw * 4, 4)
    return pixels[:height, :width]


def read_tpc(path: Path | str) -> Texture:
    data = Path(path).read_bytes()
    data_size, alpha_test = struct.unpack_from("<If", data, 0)
    width, height = struct.unpack_from("<HH", data, 8)
    encoding, mips = data[12], data[13]
    body = data[128:]
    if data_size:
        if encoding == RGB:
            fmt, rgba = "dxt1", _decode_dxt(body, width, height, False)
        elif encoding == RGBA:
            fmt, rgba = "dxt5", _decode_dxt(body, width, height, True)
        else:
            raise ValueError(f"{path}: compressed encoding {encoding}")
        consumed = _mip_chain_size(width, height, mips, 8 if fmt == "dxt1" else 16)
    else:
        count = width * height
        if encoding == GREY:
            grey = np.frombuffer(body[:count], dtype=np.uint8).reshape(height, width)
            fmt, rgba = "grey", np.dstack([grey, grey, grey, np.full_like(grey, 255)])
            bpp = 1
        elif encoding == RGB:
            pix = np.frombuffer(body[: count * 3], dtype=np.uint8).reshape(height, width, 3)
            fmt, rgba = "rgb", np.dstack([pix, np.full((height, width), 255, np.uint8)])
            bpp = 3
        elif encoding == RGBA:
            fmt, rgba = "rgba", np.frombuffer(body[: count * 4], dtype=np.uint8).reshape(height, width, 4).copy()
            bpp = 4
        elif encoding == BGRA:
            pix = np.frombuffer(body[: count * 4], dtype=np.uint8).reshape(height, width, 4)
            fmt, rgba = "bgra", pix[:, :, [2, 1, 0, 3]].copy()
            bpp = 4
        else:
            raise ValueError(f"{path}: encoding {encoding}")
        consumed = sum(max(1, width >> i) * max(1, height >> i) * bpp for i in range(max(1, mips)))
    txi = body[consumed:].split(b"\0", 1)[0].decode("ascii", "replace") if len(body) > consumed else ""
    return Texture(width, height, fmt, mips, alpha_test, rgba, txi)


def _mip_chain_size(width: int, height: int, mips: int, block: int) -> int:
    total = 0
    for i in range(max(1, mips)):
        w, h = max(1, width >> i), max(1, height >> i)
        total += max(1, (w + 3) // 4) * max(1, (h + 3) // 4) * block
    return total


_DXT_CHUNK_BLOCKS = 65536
_DXT_CODE_4 = np.array([0, 2, 3, 1], dtype=np.uint32)
_DXT_CODE_3 = np.array([0, 2, 1], dtype=np.uint32)
_DXT5_ALPHA_LUT = np.array([0, 2, 3, 4, 5, 6, 7, 1], dtype=np.uint64)


def _pack_rgb565(rgb: np.ndarray) -> np.ndarray:
    """Convert float RGB values in the range 0 to 255 into uint16 RGB565 codes."""
    r = np.clip(np.rint(rgb[..., 0] * (31.0 / 255.0)), 0.0, 31.0).astype(np.uint16)
    g = np.clip(np.rint(rgb[..., 1] * (63.0 / 255.0)), 0.0, 63.0).astype(np.uint16)
    b = np.clip(np.rint(rgb[..., 2] * (31.0 / 255.0)), 0.0, 31.0).astype(np.uint16)
    return (r << np.uint16(11)) | (g << np.uint16(5)) | b


def _unpack_rgb565(codes: np.ndarray) -> np.ndarray:
    """Expand uint16 RGB565 codes into float32 RGB values in the range 0 to 255."""
    r = ((codes >> np.uint16(11)) & np.uint16(31)).astype(np.float32) * (255.0 / 31.0)
    g = ((codes >> np.uint16(5)) & np.uint16(63)).astype(np.float32) * (255.0 / 63.0)
    b = (codes & np.uint16(31)).astype(np.float32) * (255.0 / 31.0)
    return np.stack([r, g, b], axis=-1)


def _encode_dxt_color_4_chunk(pixels: np.ndarray, refine_rounds: int = 4) -> np.ndarray:
    """Encode opaque 4 by 4 RGB blocks in 4-colour DXT mode.

    Each block starts from principal-axis endpoints found by 4 power iterations on
    its 3 by 3 colour covariance matrix. The encoder then runs least-squares
    endpoint refinement and keeps the lowest-error RGB565 endpoint pair. Every
    output block satisfies color0 > color1.
    """
    n = len(pixels)
    sum_p = pixels.sum(axis=1)
    sum_p2 = np.sum(pixels * pixels, axis=(1, 2), dtype=np.float64)
    mean = sum_p * (1.0 / 16.0)
    centered = pixels - mean[:, None, :]

    # Start power iteration from the pixel furthest from the block mean.
    # That pixel is non-zero for every block that is not completely flat.
    dist2 = np.sum(centered * centered, axis=2)
    far_idx = np.argmax(dist2, axis=1)
    axis = centered[np.arange(n), far_idx]

    cov = np.matmul(centered.transpose(0, 2, 1), centered)
    for _ in range(4):
        axis = np.matmul(cov, axis[:, :, None])[:, :, 0]
        norm = np.sqrt(np.sum(axis * axis, axis=1, keepdims=True))
        axis = np.where(norm > 1e-6, axis / np.maximum(norm, 1e-6), axis)

    norm = np.sqrt(np.sum(axis * axis, axis=1, keepdims=True))
    unit_axis = np.where(norm > 1e-6, axis / np.maximum(norm, 1e-6), 0.0)
    proj = np.matmul(centered, unit_axis[:, :, None])[:, :, 0]
    t_min = proj.min(axis=1, keepdims=True)
    t_max = proj.max(axis=1, keepdims=True)
    p0 = np.clip(mean + t_min * unit_axis, 0.0, 255.0)
    p1 = np.clip(mean + t_max * unit_axis, 0.0, 255.0)

    def eval_pair(ca0: np.ndarray, ca1: np.ndarray) -> tuple[np.ndarray, np.ndarray]:
        e0 = _unpack_rgb565(ca0)
        e1 = _unpack_rgb565(ca1)
        d = e1 - e0
        d2 = np.sum(d * d, axis=1)
        p_dot_d = np.matmul(pixels, d[:, :, None])[:, :, 0]
        e0_dot_d = np.sum(e0 * d, axis=1, keepdims=True)
        dot = p_dot_d - e0_dot_d
        t = np.where(d2[:, None] > 1e-6, dot / np.maximum(d2[:, None], 1e-6), 0.0)
        q = np.clip(np.rint(t * 3.0), 0.0, 3.0)
        w = q * (1.0 / 3.0)
        e0_norm2 = np.sum(e0 * e0, axis=1, dtype=np.float64)
        sum_p_dot_e0 = np.sum(sum_p * e0, axis=1, dtype=np.float64)
        base_sq = sum_p2 - 2.0 * sum_p_dot_e0 + 16.0 * e0_norm2
        w_dot = np.sum(w * dot, axis=1, dtype=np.float64)
        w2 = np.sum(w * w, axis=1, dtype=np.float64)
        err = base_sq - 2.0 * w_dot + d2.astype(np.float64) * w2
        return err, q

    best_c0 = _pack_rgb565(p0)
    best_c1 = _pack_rgb565(p1)
    best_err, q = eval_pair(best_c0, best_c1)

    # Refine the RGB565 endpoints by solving the 2 by 2 linear least-squares system.
    for _ in range(refine_rounds):
        w = q * (1.0 / 3.0)
        bb = np.sum(w * w, axis=1)
        sw = np.sum(w, axis=1)
        ab = sw - bb
        aa = 16.0 - 2.0 * sw + bb
        det = aa * bb - ab * ab
        pb = np.matmul(w[:, None, :], pixels)[:, 0, :]
        pa = sum_p - pb
        valid = det > 1e-4
        safe_det = np.where(valid, det, 1.0)[:, None]
        a_new = np.clip((bb[:, None] * pa - ab[:, None] * pb) / safe_det, 0.0, 255.0)
        b_new = np.clip((aa[:, None] * pb - ab[:, None] * pa) / safe_det, 0.0, 255.0)
        cand_c0 = np.where(valid, _pack_rgb565(a_new), best_c0)
        cand_c1 = np.where(valid, _pack_rgb565(b_new), best_c1)
        cand_err, cand_q = eval_pair(cand_c0, cand_c1)
        better = valid & (cand_err < best_err)
        best_c0 = np.where(better, cand_c0, best_c0)
        best_c1 = np.where(better, cand_c1, best_c1)
        best_err = np.where(better, cand_err, best_err)
        q = np.where(better[:, None], cand_q, q)

    # Test a floor-and-ceiling RGB565 bracket around each block mean.
    # That bracket cuts quantisation error on flat and slowly varying gradients.
    r_lo = np.clip(np.floor(mean[:, 0] * (31.0 / 255.0)), 0.0, 31.0).astype(np.uint16)
    g_lo = np.clip(np.floor(mean[:, 1] * (63.0 / 255.0)), 0.0, 63.0).astype(np.uint16)
    b_lo = np.clip(np.floor(mean[:, 2] * (31.0 / 255.0)), 0.0, 31.0).astype(np.uint16)
    r_hi = np.clip(np.ceil(mean[:, 0] * (31.0 / 255.0)), 0.0, 31.0).astype(np.uint16)
    g_hi = np.clip(np.ceil(mean[:, 1] * (63.0 / 255.0)), 0.0, 63.0).astype(np.uint16)
    b_hi = np.clip(np.ceil(mean[:, 2] * (31.0 / 255.0)), 0.0, 31.0).astype(np.uint16)
    br_lo = (r_lo << np.uint16(11)) | (g_lo << np.uint16(5)) | b_lo
    br_hi = (r_hi << np.uint16(11)) | (g_hi << np.uint16(5)) | b_hi
    br_err, br_q = eval_pair(br_hi, br_lo)
    better = br_err < best_err
    best_c0 = np.where(better, br_hi, best_c0)
    best_c1 = np.where(better, br_lo, best_c1)
    q = np.where(better[:, None], br_q, q)

    # Put the larger RGB565 code in color0 so the decoder uses 4-colour opaque mode.
    swap = best_c0 < best_c1
    c0 = np.where(swap, best_c1, best_c0)
    c1 = np.where(swap, best_c0, best_c1)
    q_int = np.where(swap[:, None], 3 - q.astype(np.int32), q.astype(np.int32))
    codes = _DXT_CODE_4[q_int]

    # Separate equal endpoints by 1 so color0 > color1 holds even for flat blocks.
    same = c0 == c1
    zero = same & (c0 == 0)
    nonzero = same & (c0 > 0)
    c0 = np.where(zero, np.uint16(1), c0)
    c1 = np.where(nonzero, (np.maximum(c0, np.uint16(1)) - np.uint16(1)).astype(np.uint16), c1)
    codes = np.where(zero[:, None], np.uint32(1), np.where(nonzero[:, None], np.uint32(0), codes))

    return _pack_dxt_color_bytes(c0, c1, codes)


def _encode_dxt_color_3_chunk(pixels: np.ndarray, alpha: np.ndarray, refine_rounds: int = 4) -> np.ndarray:
    """Encode 4 by 4 RGBA blocks with 1-bit transparency in 3-colour DXT1 mode.

    Pixels with alpha below 128 receive index 3 and decode as transparent black.
    Opaque pixels receive indices 0, 1, or 2 from the 3-colour palette with
    color0 <= color1.
    """
    n = len(pixels)
    opaque = alpha >= 128
    mask = opaque.astype(np.float32)
    count = mask.sum(axis=1)
    safe_count = np.maximum(count, 1.0)
    sum_p = np.sum(pixels * mask[:, :, None], axis=1)
    mean = sum_p / safe_count[:, None]
    centered = (pixels - mean[:, None, :]) * mask[:, :, None]

    dist2 = np.sum(centered * centered, axis=2)
    far_idx = np.argmax(dist2, axis=1)
    axis = centered[np.arange(n), far_idx]

    cov = np.matmul(centered.transpose(0, 2, 1), centered)
    for _ in range(4):
        axis = np.matmul(cov, axis[:, :, None])[:, :, 0]
        norm = np.sqrt(np.sum(axis * axis, axis=1, keepdims=True))
        axis = np.where(norm > 1e-6, axis / np.maximum(norm, 1e-6), axis)

    norm = np.sqrt(np.sum(axis * axis, axis=1, keepdims=True))
    unit_axis = np.where(norm > 1e-6, axis / np.maximum(norm, 1e-6), 0.0)
    proj = np.matmul(centered, unit_axis[:, :, None])[:, :, 0]
    t_min = np.where(opaque, proj, np.inf).min(axis=1)
    t_max = np.where(opaque, proj, -np.inf).max(axis=1)
    t_min = np.where(count > 0.0, t_min, 0.0)[:, None]
    t_max = np.where(count > 0.0, t_max, 0.0)[:, None]
    p0 = np.clip(mean + t_min * unit_axis, 0.0, 255.0)
    p1 = np.clip(mean + t_max * unit_axis, 0.0, 255.0)

    def eval_pair(ca0: np.ndarray, ca1: np.ndarray) -> tuple[np.ndarray, np.ndarray]:
        e0 = _unpack_rgb565(ca0)
        e1 = _unpack_rgb565(ca1)
        d = e1 - e0
        d2 = np.sum(d * d, axis=1, keepdims=True)
        dot = np.sum((pixels - e0[:, None, :]) * d[:, None, :], axis=2)
        t = np.where(d2 > 1e-6, dot / np.maximum(d2, 1e-6), 0.0)
        q = np.clip(np.rint(t * 2.0), 0.0, 2.0)
        w = q * 0.5
        recon = e0[:, None, :] + w[:, :, None] * d[:, None, :]
        diff = (pixels - recon) * mask[:, :, None]
        err = np.sum(diff * diff, axis=(1, 2), dtype=np.float64)
        return err, q

    best_c0 = _pack_rgb565(p0)
    best_c1 = _pack_rgb565(p1)
    best_err, q = eval_pair(best_c0, best_c1)

    for _ in range(refine_rounds):
        w = q * 0.5
        mw = mask * w
        ma = mask * (1.0 - w)
        aa = np.sum(ma * ma, axis=1)
        bb = np.sum(mw * mw, axis=1)
        ab = np.sum(ma * mw, axis=1)
        det = aa * bb - ab * ab
        pa = np.matmul(ma[:, None, :], pixels)[:, 0, :]
        pb = np.matmul(mw[:, None, :], pixels)[:, 0, :]
        valid = (count > 1.0) & (det > 1e-4)
        safe_det = np.where(valid, det, 1.0)[:, None]
        a_new = np.clip((bb[:, None] * pa - ab[:, None] * pb) / safe_det, 0.0, 255.0)
        b_new = np.clip((aa[:, None] * pb - ab[:, None] * pa) / safe_det, 0.0, 255.0)
        cand_c0 = np.where(valid, _pack_rgb565(a_new), best_c0)
        cand_c1 = np.where(valid, _pack_rgb565(b_new), best_c1)
        cand_err, cand_q = eval_pair(cand_c0, cand_c1)
        better = valid & (cand_err < best_err)
        best_c0 = np.where(better, cand_c0, best_c0)
        best_c1 = np.where(better, cand_c1, best_c1)
        best_err = np.where(better, cand_err, best_err)
        q = np.where(better[:, None], cand_q, q)

    # Put the smaller RGB565 code in color0 so color0 <= color1 selects 3-colour mode.
    swap = best_c0 > best_c1
    c0 = np.where(swap, best_c1, best_c0)
    c1 = np.where(swap, best_c0, best_c1)
    q_int = np.where(swap[:, None], 2 - q.astype(np.int32), q.astype(np.int32))
    codes = _DXT_CODE_3[q_int]
    codes = np.where((c0 == c1)[:, None], np.uint32(0), codes)
    codes = np.where(opaque, codes, np.uint32(3))

    all_trans = count == 0.0
    c0 = np.where(all_trans, np.uint16(0), c0)
    c1 = np.where(all_trans, np.uint16(0), c1)
    return _pack_dxt_color_bytes(c0, c1, codes)


def _pack_dxt_color_bytes(c0: np.ndarray, c1: np.ndarray, codes: np.ndarray) -> np.ndarray:
    """Pack uint16 endpoint pairs and sixteen 2-bit pixel codes into 8-byte DXT blocks."""
    n = len(c0)
    bits = np.zeros(n, dtype=np.uint32)
    for i in range(16):
        bits |= codes[:, i] << np.uint32(2 * i)
    out = np.empty((n, 8), dtype=np.uint8)
    out[:, 0] = (c0 & np.uint16(0xFF)).astype(np.uint8)
    out[:, 1] = (c0 >> np.uint16(8)).astype(np.uint8)
    out[:, 2] = (c1 & np.uint16(0xFF)).astype(np.uint8)
    out[:, 3] = (c1 >> np.uint16(8)).astype(np.uint8)
    out[:, 4] = (bits & np.uint32(0xFF)).astype(np.uint8)
    out[:, 5] = ((bits >> np.uint32(8)) & np.uint32(0xFF)).astype(np.uint8)
    out[:, 6] = ((bits >> np.uint32(16)) & np.uint32(0xFF)).astype(np.uint8)
    out[:, 7] = ((bits >> np.uint32(24)) & np.uint32(0xFF)).astype(np.uint8)
    return out


def _encode_dxt5_alpha_chunk(alpha: np.ndarray) -> np.ndarray:
    """Encode 4 by 4 uint8 alpha blocks as 8-value interpolated DXT5 alpha blocks.

    Every output block satisfies alpha0 > alpha1 so the decoder interpolates
    6 evenly spaced values between the 2 endpoints.
    """
    n = len(alpha)
    a0 = alpha.max(axis=1)
    a1 = alpha.min(axis=1)
    alpha_f = alpha.astype(np.float32)

    same = a0 == a1
    zero = same & (a0 == 0)
    nonzero = same & (a0 > 0)
    a0 = np.where(zero, np.uint8(1), a0)
    a1 = np.where(nonzero, (np.maximum(a0, np.uint8(1)) - np.uint8(1)).astype(np.uint8), a1)

    def eval_alpha(ca0: np.ndarray, ca1: np.ndarray) -> tuple[np.ndarray, np.ndarray]:
        f0 = ca0.astype(np.float32)
        f1 = ca1.astype(np.float32)
        span = np.maximum(f0 - f1, 1.0)
        k = np.clip(np.rint((f0[:, None] - alpha_f) * (7.0 / span[:, None])), 0.0, 7.0)
        recon = f0[:, None] - k * (span[:, None] * (1.0 / 7.0))
        diff = alpha_f - recon
        err = np.sum(diff * diff, axis=1)
        return err, k

    best_a0 = a0
    best_a1 = a1
    best_err, k = eval_alpha(a0, a1)

    # Refine varying alpha endpoints with 2 rounds of 1D least-squares fitting.
    sum_a = np.sum(alpha_f, axis=1)
    for _ in range(2):
        w = k * (1.0 / 7.0)
        bb = np.sum(w * w, axis=1)
        sw = np.sum(w, axis=1)
        ab = sw - bb
        aa = 16.0 - 2.0 * sw + bb
        det = aa * bb - ab * ab
        pb = np.sum(w * alpha_f, axis=1)
        pa = sum_a - pb
        valid = (~same) & (det > 1e-4)
        safe_det = np.where(valid, det, 1.0)
        na0 = np.clip(np.rint((bb * pa - ab * pb) / safe_det), 0.0, 255.0)
        na1 = np.clip(np.rint((aa * pb - ab * pa) / safe_det), 0.0, 255.0)
        cand_hi = np.maximum(na0, na1).astype(np.uint8)
        cand_lo = np.minimum(na0, na1).astype(np.uint8)
        ok = valid & (cand_hi > cand_lo)
        cand_a0 = np.where(ok, cand_hi, best_a0)
        cand_a1 = np.where(ok, cand_lo, best_a1)
        cand_err, cand_k = eval_alpha(cand_a0, cand_a1)
        better = ok & (cand_err < best_err)
        best_a0 = np.where(better, cand_a0, best_a0)
        best_a1 = np.where(better, cand_a1, best_a1)
        best_err = np.where(better, cand_err, best_err)
        k = np.where(better[:, None], cand_k, k)

    idx = _DXT5_ALPHA_LUT[k.astype(np.int32)]
    idx = np.where(zero[:, None], np.uint64(1), np.where(nonzero[:, None], np.uint64(0), idx))

    abits = np.zeros(n, dtype=np.uint64)
    for i in range(16):
        abits |= idx[:, i] << np.uint64(3 * i)

    out = np.empty((n, 8), dtype=np.uint8)
    out[:, 0] = best_a0
    out[:, 1] = best_a1
    for b in range(6):
        out[:, 2 + b] = ((abits >> np.uint64(8 * b)) & np.uint64(0xFF)).astype(np.uint8)
    return out


def _encode_dxt(rgba: np.ndarray, dxt5: bool) -> bytes:
    """Compress one bottom-up RGBA uint8 mip level into DXT1 or DXT5 block bytes."""
    height, width = rgba.shape[:2]
    bw = max(1, (width + 3) // 4)
    bh = max(1, (height + 3) // 4)
    pad_h = bh * 4 - height
    pad_w = bw * 4 - width
    if pad_h > 0 or pad_w > 0:
        padded = np.pad(rgba, ((0, pad_h), (0, pad_w), (0, 0)), mode="edge")
    else:
        padded = rgba

    blocks = (
        padded.reshape(bh, 4, bw, 4, 4)
        .transpose(0, 2, 1, 3, 4)
        .reshape(bh * bw, 16, 4)
    )
    total = len(blocks)
    block_size = 16 if dxt5 else 8
    out = np.empty((total, block_size), dtype=np.uint8)

    for start in range(0, total, _DXT_CHUNK_BLOCKS):
        end = min(start + _DXT_CHUNK_BLOCKS, total)
        chunk = blocks[start:end]
        rgb_f = chunk[:, :, :3].astype(np.float32)
        alpha = chunk[:, :, 3]
        if dxt5:
            out[start:end, 0:8] = _encode_dxt5_alpha_chunk(alpha)
            out[start:end, 8:16] = _encode_dxt_color_4_chunk(rgb_f)
        else:
            has_trans = np.any(alpha < 128, axis=1)
            if not np.any(has_trans):
                out[start:end] = _encode_dxt_color_4_chunk(rgb_f)
            elif np.all(has_trans):
                out[start:end] = _encode_dxt_color_3_chunk(rgb_f, alpha)
            else:
                opaque_idx = np.flatnonzero(~has_trans)
                trans_idx = np.flatnonzero(has_trans)
                chunk_out = np.empty((end - start, 8), dtype=np.uint8)
                chunk_out[opaque_idx] = _encode_dxt_color_4_chunk(rgb_f[opaque_idx])
                chunk_out[trans_idx] = _encode_dxt_color_3_chunk(rgb_f[trans_idx], alpha[trans_idx])
                out[start:end] = chunk_out

    return out.tobytes()


def _downsample_box(level: np.ndarray, normal_map: bool) -> np.ndarray:
    """Shrink a float32 RGBA image by a factor of 2 in each axis with a box filter.

    When normal_map is True, the RGB channels of the downsampled level are
    mapped from [0, 255] to [-1, 1], renormalised to unit length, and mapped
    back to [0, 255].
    """
    h, w = level.shape[:2]
    nh = max(1, h // 2)
    nw = max(1, w // 2)

    if h >= 2:
        if h % 2 == 0:
            rows = level.reshape(nh, 2, w, 4).mean(axis=1)
        else:
            # Blend odd-height levels across every source row with exact box weights.
            edges = np.linspace(0.0, float(h), nh + 1)
            rows = np.empty((nh, w, 4), dtype=np.float32)
            for y in range(nh):
                y0, y1 = edges[y], edges[y + 1]
                i0 = int(np.floor(y0))
                i1 = min(h, int(np.ceil(y1)))
                acc = np.zeros((w, 4), dtype=np.float32)
                wsum = 0.0
                for i in range(i0, i1):
                    weight = min(y1, float(i + 1)) - max(y0, float(i))
                    acc += level[i] * weight
                    wsum += weight
                rows[y] = acc / wsum
    else:
        rows = level

    if w >= 2:
        if w % 2 == 0:
            nxt = rows.reshape(nh, nw, 2, 4).mean(axis=2)
        else:
            edges = np.linspace(0.0, float(w), nw + 1)
            nxt = np.empty((nh, nw, 4), dtype=np.float32)
            for x in range(nw):
                x0, x1 = edges[x], edges[x + 1]
                j0 = int(np.floor(x0))
                j1 = min(w, int(np.ceil(x1)))
                acc = np.zeros((nh, 4), dtype=np.float32)
                wsum = 0.0
                for j in range(j0, j1):
                    weight = min(x1, float(j + 1)) - max(x0, float(j))
                    acc += rows[:, j, :] * weight
                    wsum += weight
                nxt[:, x, :] = acc / wsum
    else:
        nxt = rows

    if normal_map:
        vec = nxt[:, :, :3] * (2.0 / 255.0) - 1.0
        length = np.sqrt(np.sum(vec * vec, axis=2, keepdims=True))
        neutral = np.array([0.0, 0.0, 1.0], dtype=np.float32)
        unit = np.where(length > 1e-6, vec / np.maximum(length, 1e-6), neutral)
        nxt = nxt.copy()
        nxt[:, :, :3] = (unit * 0.5 + 0.5) * 255.0

    return nxt


def _normalize_rgba(rgba: np.ndarray) -> np.ndarray:
    """Validate an H by W by 3 or 4 uint8 image and return an H by W by 4 uint8 array."""
    arr = np.asarray(rgba)
    if arr.ndim != 3 or arr.shape[2] not in (3, 4):
        raise ValueError(f"Expected an H by W by 3 or 4 array, got shape {arr.shape}")
    if arr.dtype != np.uint8:
        raise ValueError(f"Expected uint8 pixels, got dtype {arr.dtype}")
    if arr.shape[2] == 3:
        alpha = np.full(arr.shape[:2] + (1,), 255, dtype=np.uint8)
        return np.concatenate([arr, alpha], axis=2)
    return arr


def write_tpc(
    path: Path | str,
    rgba: np.ndarray,
    encoding: str,
    mips: bool = True,
    normal_map: bool = False,
    txi: str = "",
    alpha_test: float | None = None,
) -> None:
    """Write a KOTOR TPC texture file from a top-down uint8 RGB or RGBA image.

    The image rows are flipped to bottom-up order before encoding because KOTOR
    stores TPC rows from the bottom of the texture up. The encoding argument
    accepts dxt1, dxt5, rgba8, or rgb8. When mips is True, the writer builds
    every mip level down to 1 by 1 with a 2 by 2 box filter. When normal_map is
    True, each downsampled mip level has its tangent-space normals renormalised.
    """
    fmt = encoding.lower()
    if fmt not in ("dxt1", "dxt5", "rgba8", "rgb8"):
        raise ValueError(f"Unsupported TPC encoding {encoding!r}")

    img = _normalize_rgba(rgba)
    height, width = img.shape[:2]
    if width < 1 or width > 65535 or height < 1 or height > 65535:
        raise ValueError(f"TPC dimensions must be between 1 and 65535, got {width} by {height}")

    if fmt in ("dxt1", "rgb8"):
        header_enc = RGB
    else:
        header_enc = RGBA

    compressed = fmt in ("dxt1", "dxt5")
    mip_count = max(width, height).bit_length() if mips else 1
    if mip_count > 255:
        raise ValueError(f"Mip count {mip_count} exceeds the 1-byte TPC header field")

    if alpha_test is None:
        if fmt == "rgb8":
            header_alpha_test = 1.0
        else:
            header_alpha_test = float(np.mean(img[:, :, 3]) / 255.0)
    else:
        header_alpha_test = float(alpha_test)

    # Build mip levels top-down, then flip each level to bottom-up order for TPC storage.
    mip_payloads: list[bytes] = []
    current_f = img.astype(np.float32)
    for level_idx in range(mip_count):
        if level_idx == 0:
            level_u8 = img
        else:
            current_f = _downsample_box(current_f, normal_map=normal_map)
            level_u8 = np.clip(np.rint(current_f), 0.0, 255.0).astype(np.uint8)

        bottom_up = np.ascontiguousarray(level_u8[::-1])
        if fmt == "dxt1":
            mip_payloads.append(_encode_dxt(bottom_up, dxt5=False))
        elif fmt == "dxt5":
            mip_payloads.append(_encode_dxt(bottom_up, dxt5=True))
        elif fmt == "rgba8":
            mip_payloads.append(bottom_up.tobytes())
        else:
            mip_payloads.append(np.ascontiguousarray(bottom_up[:, :, :3]).tobytes())

    data_size = len(mip_payloads[0]) if compressed else 0
    header = struct.pack(
        "<IfHHBB114s",
        data_size,
        header_alpha_test,
        width,
        height,
        header_enc,
        mip_count,
        b"\x00" * 114,
    )
    txi_bytes = txi.encode("ascii") if txi else b""
    out_path = Path(path)
    out_path.write_bytes(header + b"".join(mip_payloads) + txi_bytes)


def write_tga(path: Path | str, rgba: np.ndarray, alpha: bool = True, top_down: bool = True) -> None:
    """Write an uncompressed TGA file, 32 bits with alpha or 24 bits without.

    `top_down` says that the first row of `rgba` is the top of the picture.
    """
    height, width = rgba.shape[:2]
    channels = [2, 1, 0, 3] if alpha else [2, 1, 0]
    pixels = np.ascontiguousarray(rgba[:, :, channels])
    if top_down:
        pixels = pixels[::-1]  # TGA rows go from the bottom up by default
    descriptor = 8 if alpha else 0
    header = struct.pack("<BBBHHBHHHHBB", 0, 0, 2, 0, 0, 0, 0, 0, width, height, 32 if alpha else 24, descriptor)
    Path(path).write_bytes(header + pixels.tobytes())


def read_tga(path: Path | str) -> np.ndarray:
    """Read an uncompressed or RLE TGA file as rows from the top down, RGBA."""
    data = Path(path).read_bytes()
    id_len, _cmap, kind = data[0], data[1], data[2]
    width, height = struct.unpack_from("<HH", data, 12)
    bpp, descriptor = data[16], data[17]
    at = 18 + id_len
    channels = bpp // 8
    count = width * height
    if kind in (2, 3):
        pix = np.frombuffer(data[at : at + count * channels], dtype=np.uint8).reshape(height, width, channels)
    elif kind in (10, 11):
        out = bytearray()
        while len(out) < count * channels:
            head = data[at]
            at += 1
            run = (head & 0x7F) + 1
            if head & 0x80:
                out += data[at : at + channels] * run
                at += channels
            else:
                out += data[at : at + run * channels]
                at += run * channels
        pix = np.frombuffer(bytes(out[: count * channels]), dtype=np.uint8).reshape(height, width, channels)
    else:
        raise ValueError(f"{path}: TGA image type {kind}")
    if channels == 1:
        rgba = np.dstack([pix[:, :, 0]] * 3 + [np.full((height, width), 255, np.uint8)])
    elif channels == 3:
        rgba = np.dstack([pix[:, :, 2], pix[:, :, 1], pix[:, :, 0], np.full((height, width), 255, np.uint8)])
    else:
        rgba = pix[:, :, [2, 1, 0, 3]].copy()
    if not descriptor & 0x20:
        rgba = rgba[::-1]
    return np.ascontiguousarray(rgba)
