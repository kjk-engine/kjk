//! Linear HDR `.klm` lightmaps (`KJK2` mip-0 byte-shuffled deflate, plus
//! backwards-compatible `KJK1` per-mip LZ4; `Rgba16Float` pixels with
//! island-aware seam dilation).

use std::io;

use crate::texture::{Encoding, TextureFacts, TextureIr};

/// 4-byte file header magic for legacy multi-mip LZ4 `.klm` lightmaps.
pub const KLM_MAGIC: [u8; 4] = *b"KJK1";

/// 4-byte file header magic for compact mip-0 byte-shuffled deflate `.klm` lightmaps.
pub const KLM_MAGIC_V2: [u8; 4] = *b"KJK2";

/// Maximum finite positive IEEE 754 `binary16` value.
const F16_MAX: f32 = 65504.0;

/// Converts an `f32` to IEEE 754 `binary16` with round-to-nearest-even.
pub fn f32_to_f16(value: f32) -> u16 {
    let bits = value.to_bits();
    let sign = ((bits >> 16) & 0x8000) as u16;
    let exp = ((bits >> 23) & 0xff) as i32;
    let frac = bits & ((1 << 23) - 1);
    if exp == 0xff {
        return sign
            | 0x7c00
            | if frac != 0 {
                ((frac >> 13) as u16).max(1)
            } else {
                0
            };
    }
    let unbiased = exp - 127;
    if unbiased > 15 {
        return sign | 0x7c00;
    }
    if unbiased >= -14 {
        let h_exp = (unbiased + 15) as u32;
        let round_bit = 1u32 << 12;
        let sticky = (frac & (round_bit - 1)) != 0;
        let lsb = (frac >> 13) & 1;
        let mut h_frac = frac >> 13;
        if (frac & round_bit) != 0 && (sticky || lsb != 0) {
            h_frac += 1;
            if h_frac == 0x400 {
                return sign | (((h_exp + 1) << 10) as u16);
            }
        }
        return sign | ((h_exp << 10) as u16) | (h_frac as u16);
    }
    if unbiased >= -25 {
        let mant = (1 << 23) | frac;
        let shift = (-14 - unbiased) + 13;
        let round_bit = 1u32 << (shift - 1);
        let sticky = (mant & (round_bit - 1)) != 0;
        let lsb = (mant >> shift) & 1;
        let mut h_frac = mant >> shift;
        if (mant & round_bit) != 0 && (sticky || lsb != 0) {
            h_frac += 1;
        }
        return sign | (h_frac as u16);
    }
    sign
}

/// Converts IEEE 754 `binary16` bits to `f32`.
pub fn f16_to_f32(half: u16) -> f32 {
    let sign = u32::from(half & 0x8000) << 16;
    let exp = (half >> 10) & 0x1f;
    let frac = u32::from(half & 0x03ff);
    if exp == 0 {
        if frac == 0 {
            return f32::from_bits(sign);
        }
        let mut e = -14i32;
        let mut m = frac;
        while (m & 0x0400) == 0 {
            m <<= 1;
            e -= 1;
        }
        m &= 0x03ff;
        let f_exp = ((e + 127) as u32) << 23;
        return f32::from_bits(sign | f_exp | (m << 13));
    }
    if exp == 0x1f {
        let f_frac = if frac != 0 {
            (frac << 13) | (1 << 22)
        } else {
            0
        };
        return f32::from_bits(sign | 0x7f80_0000 | f_frac);
    }
    let f_exp = ((i32::from(exp) - 15 + 127) as u32) << 23;
    f32::from_bits(sign | f_exp | (frac << 13))
}

/// Clamps an HDR lightmap texel into finite non-negative `binary16` range
/// (and sunlit visibility alpha into `[0.0, 1.0]`) and packs 8 LE bytes.
pub fn pack_texel(rgba: [f32; 4]) -> [u8; 8] {
    let r = if rgba[0].is_finite() {
        rgba[0].clamp(0.0, F16_MAX)
    } else {
        0.0
    };
    let g = if rgba[1].is_finite() {
        rgba[1].clamp(0.0, F16_MAX)
    } else {
        0.0
    };
    let b = if rgba[2].is_finite() {
        rgba[2].clamp(0.0, F16_MAX)
    } else {
        0.0
    };
    let a = if rgba[3].is_finite() {
        rgba[3].clamp(0.0, 1.0)
    } else {
        1.0
    };
    let mut out = [0u8; 8];
    for (i, ch) in [r, g, b, a].into_iter().enumerate() {
        let bytes = f32_to_f16(ch).to_le_bytes();
        out[i * 2] = bytes[0];
        out[i * 2 + 1] = bytes[1];
    }
    out
}

/// Runs multi-pass 8-neighbor dilation over invalid texels so UV chart gutters
/// never bleed black or stale texels into valid island edges across mips.
pub fn dilate_invalid(
    pixels: &mut [[f32; 4]],
    mask: &mut [bool],
    width: usize,
    height: usize,
    passes: usize,
) {
    if width == 0 || height == 0 || passes == 0 {
        return;
    }
    let mut next_pixels = pixels.to_vec();
    let mut next_mask = mask.to_vec();
    for _ in 0..passes {
        let mut changed = false;
        for y in 0..height {
            for x in 0..width {
                let idx = y * width + x;
                if mask[idx] {
                    continue;
                }
                let mut sum = [0.0f32; 4];
                let mut count = 0.0f32;
                let y0 = y.saturating_sub(1);
                let y1 = (y + 1).min(height - 1);
                let x0 = x.saturating_sub(1);
                let x1 = (x + 1).min(width - 1);
                for ny in y0..=y1 {
                    for nx in x0..=x1 {
                        let nidx = ny * width + nx;
                        if mask[nidx] {
                            let p = pixels[nidx];
                            sum[0] += p[0];
                            sum[1] += p[1];
                            sum[2] += p[2];
                            sum[3] += p[3];
                            count += 1.0;
                        }
                    }
                }
                if count > 0.0 {
                    next_pixels[idx] = [
                        sum[0] / count,
                        sum[1] / count,
                        sum[2] / count,
                        sum[3] / count,
                    ];
                    next_mask[idx] = true;
                    changed = true;
                }
            }
        }
        if !changed {
            break;
        }
        pixels.copy_from_slice(&next_pixels);
        mask.copy_from_slice(&next_mask);
    }
}

/// Splits `n` 8-byte `Rgba16Float` texels into 8 separate byte planes and
/// delta-encodes each plane horizontally so deflate compresses exponent and
/// smooth spatial gradients tightly.
fn shuffle_delta_8(raw: &[u8]) -> Vec<u8> {
    let n = raw.len() / 8;
    let mut planes = vec![0u8; raw.len()];
    for plane in 0..8 {
        let mut prev = 0u8;
        let base = plane * n;
        for idx in 0..n {
            let v = raw[idx * 8 + plane];
            planes[base + idx] = v.wrapping_sub(prev);
            prev = v;
        }
    }
    planes
}

/// Reverses `shuffle_delta_8`, reconstructing interleaved 8-byte `Rgba16Float` texels.
fn unshuffle_delta_8(planes: &[u8]) -> Vec<u8> {
    let n = planes.len() / 8;
    let mut raw = vec![0u8; planes.len()];
    for plane in 0..8 {
        let mut acc = 0u8;
        let base = plane * n;
        for idx in 0..n {
            acc = acc.wrapping_add(planes[base + idx]);
            raw[idx * 8 + plane] = acc;
        }
    }
    raw
}

/// Rounds each finite `binary16` value to 8 mantissa bits (~0.2% relative
/// precision) by clearing the bottom 2 noisy Monte Carlo bits, cutting
/// compressed `.klm` size ~20-25% with zero visible difference.
fn quantize_f16_2lsb(raw: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(raw.len());
    for &pair in raw.as_chunks::<2>().0 {
        let mut h = u16::from_le_bytes(pair);
        if (h & 0x7c00) != 0x7c00 {
            h = h.saturating_add(2) & !3;
            // Avoid rounding finite max into Inf.
            if (h & 0x7c00) == 0x7c00 {
                h = (h & 0x8000) | 0x7bfc;
            }
        }
        out.extend_from_slice(&h.to_le_bytes());
    }
    out
}

/// Encodes already-packed mip-0 `Rgba16Float` bytes (`w * h * 8`) into a
/// compact `KJK2` `.klm` container (2-bit FP16 mantissa rounding +
/// byte-shuffled horizontal delta + deflate).
pub fn encode_klm_mip0_bytes(width: u32, height: u32, raw_mip0: &[u8]) -> io::Result<Vec<u8>> {
    encode_klm_mip0_bytes_at(width, height, raw_mip0, KLM_DEFLATE)
}

/// The deflate level of a shipped `.klm`.
pub const KLM_DEFLATE: u8 = 6;
/// The fastest deflate level, for a `.klm` that is read once and thrown
/// away, such as the editor's bake while a person edits the lights. It
/// holds the same texels as one at `KLM_DEFLATE` and takes more room.
pub const KLM_DEFLATE_FAST: u8 = 1;

/// `encode_klm_mip0_bytes` at deflate `level` (0 to 10).
pub fn encode_klm_mip0_bytes_at(
    width: u32,
    height: u32,
    raw_mip0: &[u8],
    level: u8,
) -> io::Result<Vec<u8>> {
    let expected = (width as usize)
        .checked_mul(height as usize)
        .and_then(|n| n.checked_mul(8))
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "klm dimensions overflow"))?;
    if width == 0 || height == 0 || raw_mip0.len() != expected {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid klm dimensions or mip-0 byte length",
        ));
    }
    let quantized = quantize_f16_2lsb(raw_mip0);
    let shuffled = shuffle_delta_8(&quantized);
    let compressed = miniz_oxide::deflate::compress_to_vec(&shuffled, level);
    let mut out = Vec::with_capacity(16 + compressed.len());
    out.extend_from_slice(&KLM_MAGIC_V2);
    out.extend_from_slice(&width.to_le_bytes());
    out.extend_from_slice(&height.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&compressed);
    Ok(out)
}

/// Encodes linear HDR `[r, g, b, sunlit]` texels into a compact `KJK2` `.klm`
/// container (mip 0 with island-aware seam dilation, byte-shuffled delta,
/// deflate-compressed; mips 1..N are generated on load).
pub fn encode_klm(
    width: u32,
    height: u32,
    pixels: &[[f32; 4]],
    valid: Option<&[bool]>,
) -> io::Result<Vec<u8>> {
    encode_klm_at(width, height, pixels, valid, KLM_DEFLATE)
}

/// `encode_klm` at deflate `level` (`KLM_DEFLATE` or `KLM_DEFLATE_FAST`).
pub fn encode_klm_at(
    width: u32,
    height: u32,
    pixels: &[[f32; 4]],
    valid: Option<&[bool]>,
    level: u8,
) -> io::Result<Vec<u8>> {
    let w = width as usize;
    let h = height as usize;
    if w == 0 || h == 0 || pixels.len() != w * h {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid klm dimensions or pixel buffer length",
        ));
    }
    let mut level_pixels = std::borrow::Cow::Borrowed(pixels);
    if let Some(mask) = valid {
        if mask.len() != w * h {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid klm valid-texel mask length",
            ));
        }
        let mut level_mask = mask.to_vec();
        dilate_invalid(level_pixels.to_mut(), &mut level_mask, w, h, 8);
    }
    let mut raw = Vec::with_capacity(w * h * 8);
    for &px in level_pixels.iter() {
        raw.extend_from_slice(&pack_texel(px));
    }
    encode_klm_mip0_bytes_at(width, height, &raw, level)
}

/// Decodes raw `Rgba16Float` bytes (`w * h * 8`) into `[r, g, b, a]` `f32` texels.
pub fn decode_rgba16f_f32(data: &[u8], width: usize, height: usize) -> Option<Vec<[f32; 4]>> {
    let expected = width.checked_mul(height)?.checked_mul(8)?;
    if data.len() < expected || width == 0 || height == 0 {
        return None;
    }
    let mut out = Vec::with_capacity(width * height);
    for chunk in data[..expected].as_chunks::<8>().0 {
        let r = f16_to_f32(u16::from_le_bytes([chunk[0], chunk[1]]));
        let g = f16_to_f32(u16::from_le_bytes([chunk[2], chunk[3]]));
        let b = f16_to_f32(u16::from_le_bytes([chunk[4], chunk[5]]));
        let a = f16_to_f32(u16::from_le_bytes([chunk[6], chunk[7]]));
        out.push([r, g, b, a]);
    }
    Some(out)
}

/// Decodes raw `Rgba16Float` bytes into 8-bit gamma-encoded RGBA bytes for CPU
/// consumers that only accept `u8` RGBA (clamping HDR highlights above 1.0).
pub fn decode_rgba16f(data: &[u8], width: usize, height: usize) -> Option<Vec<u8>> {
    let expected = width.checked_mul(height)?.checked_mul(8)?;
    if data.len() < expected || width == 0 || height == 0 {
        return None;
    }
    let [colour, alpha] = &*LEVEL_OF_HALF;
    let mut out = Vec::with_capacity(expected / 2);
    for texel in data[..expected].as_chunks::<8>().0 {
        let half = |k: usize| usize::from(u16::from_le_bytes([texel[k], texel[k + 1]]));
        out.extend_from_slice(&[colour[half(0)], colour[half(2)], colour[half(4)], alpha[half(6)]]);
    }
    Some(out)
}

/// The 8-bit level of every half float, as a colour and as an alpha.
static LEVEL_OF_HALF: std::sync::LazyLock<[Vec<u8>; 2]> = std::sync::LazyLock::new(|| {
    let colour = |half: u16| {
        let r4 = f16_to_f32(half).clamp(0.0, 1.0).sqrt().sqrt();
        let r8 = r4.sqrt();
        let r16 = r8.sqrt();
        let r64 = r16.sqrt().sqrt();
        let gamma = r4 * r8 * r16 * r64;
        (gamma * 255.0).round().clamp(0.0, 255.0) as u8
    };
    let alpha =
        |half: u16| (f16_to_f32(half).clamp(0.0, 1.0) * 255.0).round().clamp(0.0, 255.0) as u8;
    [
        (0..=u16::MAX).map(colour).collect(),
        (0..=u16::MAX).map(alpha).collect(),
    ]
});

/// Halves raw `Rgba16Float` bytes by box-filtering 2x2 blocks in linear `f32`
/// directly from the source byte slice without allocating an intermediate `f32` buffer.
pub fn halve_rgba16f(data: &[u8], width: usize, height: usize) -> Vec<u8> {
    let Some(expected) = width.checked_mul(height).and_then(|n| n.checked_mul(8)) else {
        return Vec::new();
    };
    if data.len() < expected || width == 0 || height == 0 {
        return Vec::new();
    }
    let read_px = |x: usize, y: usize| -> [f32; 4] {
        let off = (y * width + x) * 8;
        [
            f16_to_f32(u16::from_le_bytes([data[off], data[off + 1]])),
            f16_to_f32(u16::from_le_bytes([data[off + 2], data[off + 3]])),
            f16_to_f32(u16::from_le_bytes([data[off + 4], data[off + 5]])),
            f16_to_f32(u16::from_le_bytes([data[off + 6], data[off + 7]])),
        ]
    };
    let nw = (width / 2).max(1);
    let nh = (height / 2).max(1);
    let mut out = Vec::with_capacity(nw * nh * 8);
    for y in 0..nh {
        let sy0 = (y * 2).min(height - 1);
        let sy1 = (y * 2 + 1).min(height - 1);
        for x in 0..nw {
            let sx0 = (x * 2).min(width - 1);
            let sx1 = (x * 2 + 1).min(width - 1);
            let p00 = read_px(sx0, sy0);
            let p10 = read_px(sx1, sy0);
            let p01 = read_px(sx0, sy1);
            let p11 = read_px(sx1, sy1);
            let avg = [
                (p00[0] + p10[0] + p01[0] + p11[0]) * 0.25,
                (p00[1] + p10[1] + p01[1] + p11[1]) * 0.25,
                (p00[2] + p10[2] + p01[2] + p11[2]) * 0.25,
                (p00[3] + p10[3] + p01[3] + p11[3]) * 0.25,
            ];
            out.extend_from_slice(&pack_texel(avg));
        }
    }
    out
}

/// The largest width or height a `.klm` file may declare. The baker writes a
/// lightmap at up to 4x its stored side (1024 -> 4096), so 4096 x 4096
/// (128 MiB raw mip 0) is the ceiling.
const KLM_MAX_SIDE: u32 = 4096;

/// One byte of an LZ4 block decodes to at most about 255 bytes of output.
/// If a block's length times this ratio, plus this ratio again as a margin,
/// is still smaller than the size the block must decode to, the block cannot
/// be valid. The decoder rejects it before it allocates the output.
const LZ4_MAX_RATIO: usize = 255;

/// The width, the height and the whole size's `Rgba16Float` texels of a `KJK2`
/// `.klm` file. `None` for any other file and for a malformed one.
pub fn decode_klm_level0(bytes: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    if bytes.get(..4)? != KLM_MAGIC_V2 {
        return None;
    }
    let number = |at: usize| -> Option<u32> {
        Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
    };
    let (width, height, flags) = (number(4)?, number(8)?, number(12)?);
    let sides = 1..=KLM_MAX_SIDE;
    if flags != 0 || !sides.contains(&width) || !sides.contains(&height) {
        return None;
    }
    let expected = width as usize * height as usize * 8;
    let payload = bytes.get(16..).filter(|payload| !payload.is_empty())?;
    let inflated = miniz_oxide::inflate::decompress_to_vec_with_limit(payload, expected).ok()?;
    (inflated.len() == expected).then(|| (width, height, unshuffle_delta_8(&inflated)))
}

/// Every mip level of the `Rgba16Float` texels `level0`, the whole size first.
pub fn with_mips_rgba16f(level0: Vec<u8>, width: u32, height: u32) -> Option<Vec<Vec<u8>>> {
    let levels = (width.max(height).max(1).ilog2() + 1) as usize;
    let (mut w, mut h) = (width as usize, height as usize);
    let mut mips = Vec::with_capacity(levels);
    mips.push(level0);
    for _ in 1..levels {
        let next = halve_rgba16f(mips.last()?, w, h);
        if next.is_empty() {
            return None;
        }
        (w, h) = ((w / 2).max(1), (h / 2).max(1));
        mips.push(next);
    }
    Some(mips)
}

/// Decodes a `.klm` file buffer (`KJK2` mip-0 byte-shuffled deflate or legacy
/// `KJK1` per-mip LZ4) into a `TextureIr` (`Encoding::Rgba16Float`) with a full
/// mipmap chain. The buffer is untrusted, so every size is checked before
/// anything is allocated, and a malformed file returns `None` instead of
/// panicking.
pub fn decode_klm(bytes: &[u8]) -> Option<TextureIr> {
    let magic = bytes.get(..4)?;
    let read_u32 = |at: usize| -> Option<u32> {
        Some(u32::from_le_bytes(
            bytes.get(at..at.checked_add(4)?)?.try_into().ok()?,
        ))
    };
    let width = read_u32(4)?;
    let height = read_u32(8)?;
    if width == 0 || height == 0 || width > KLM_MAX_SIDE || height > KLM_MAX_SIDE {
        return None;
    }
    // A full mip chain halves the larger side down to one texel, so it has
    // ilog2(max side) + 1 levels. More levels than that would make wgpu reject
    // the texture.
    let max_mips = (width.max(height).ilog2() + 1) as usize;

    let mips = if magic == KLM_MAGIC_V2 {
        let (_, _, level0) = decode_klm_level0(bytes)?;
        with_mips_rgba16f(level0, width, height)?
    } else if magic == KLM_MAGIC {
        let mip_count = read_u32(12)? as usize;
        if mip_count == 0 || mip_count > max_mips {
            return None;
        }
        let mut cursor = 16usize;
        let mut mips = Vec::with_capacity(mip_count);
        for level in 0..mip_count {
            let comp_len = read_u32(cursor)? as usize;
            cursor = cursor.checked_add(4)?;
            let data_end = cursor.checked_add(comp_len)?;
            let compressed = bytes.get(cursor..data_end)?;
            cursor = data_end;
            let mw = ((width as usize) >> level).max(1);
            let mh = ((height as usize) >> level).max(1);
            let expected_raw = mw.checked_mul(mh)?.checked_mul(8)?;
            let max_raw = comp_len
                .checked_mul(LZ4_MAX_RATIO)?
                .checked_add(LZ4_MAX_RATIO)?;
            if expected_raw > max_raw {
                return None;
            }
            let raw = lz4_flex::decompress(compressed, expected_raw).ok()?;
            if raw.len() != expected_raw {
                return None;
            }
            mips.push(raw);
        }
        mips
    } else {
        return None;
    };

    let mut facts = TextureFacts::from_txi(&fmt_odyssey::txi::Txi::default(), true);
    facts.clamp = true;
    Some(TextureIr {
        width,
        height,
        encoding: Encoding::Rgba16Float,
        mips,
        cube: false,
        frames: 1,
        facts,
        faces: Vec::new(),
        frame_mips: Vec::new(),
    })
}

/// Encodes a Bevy-space unit direction and directionality strength `[0, 1]`
/// into an RGBA8 pixel (`RGB = dir * 0.5 + 0.5`, `A = strength`).
pub fn encode_dir_pixel(dir: [f32; 3], strength: f32) -> [u8; 4] {
    let len2 = dir[0] * dir[0] + dir[1] * dir[1] + dir[2] * dir[2];
    let n = if len2 > 1e-12 {
        let inv = len2.sqrt().recip();
        [dir[0] * inv, dir[1] * inv, dir[2] * inv]
    } else {
        [0.0, 1.0, 0.0]
    };
    let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    [
        byte(n[0] * 0.5 + 0.5),
        byte(n[1] * 0.5 + 0.5),
        byte(n[2] * 0.5 + 0.5),
        byte(strength),
    ]
}

/// Decodes an RGBA8 directional lightmap pixel back into `(bevy_unit_dir, strength)`.
pub fn decode_dir_pixel(pixel: [u8; 4]) -> ([f32; 3], f32) {
    let raw = [
        pixel[0] as f32 / 255.0 * 2.0 - 1.0,
        pixel[1] as f32 / 255.0 * 2.0 - 1.0,
        pixel[2] as f32 / 255.0 * 2.0 - 1.0,
    ];
    let len2 = raw[0] * raw[0] + raw[1] * raw[1] + raw[2] * raw[2];
    let dir = if len2 > 1e-12 {
        let inv = len2.sqrt().recip();
        [raw[0] * inv, raw[1] * inv, raw[2] * inv]
    } else {
        [0.0, 1.0, 0.0]
    };
    (dir, pixel[3] as f32 / 255.0)
}

/// 4-byte file header magic for compact binary hybrid 3D probes (`probes-hybrid.bin`).
pub const HYBRID_PROBES_MAGIC: [u8; 4] = *b"KJP1";

/// Serialized size of one `HybridProbeRecord` inside a `KJP1` payload:
/// `room_idx(2) + at(12) + direct_scale(2) + sun1_vis(2) + sun2_vis(2) + indirect(36) + map_idx(2) + texel(4)`.
const HYBRID_PROBE_BYTES: usize = 62;

/// One indirect-only 3D hybrid probe record stored in `probes-hybrid.bin`.
#[derive(Debug, Clone)]
pub struct HybridProbeRecord {
    pub room_idx: u16,
    pub at: [f32; 3],
    pub direct_scale: f32,
    pub sun1_vis: f32,
    pub sun2_vis: f32,
    pub indirect: [[f32; 3]; 6],
    pub stored_ref: Option<(u16, u32)>,
}

/// Decoded contents of a `probes-hybrid.bin` file.
#[derive(Debug, Clone)]
pub struct HybridProbeSet {
    pub format: u32,
    pub sun1: Option<([f32; 3], [f32; 3])>,
    pub sun2: Option<([f32; 3], [f32; 3])>,
    pub rooms: Vec<String>,
    pub maps: Vec<(String, usize, usize)>,
    pub probes: Vec<HybridProbeRecord>,
}

/// Encodes a `HybridProbeSet` into a compact deflate-compressed `KJP1` binary buffer.
pub fn encode_hybrid_probes(set: &HybridProbeSet) -> io::Result<Vec<u8>> {
    encode_hybrid_probes_at(set, KLM_DEFLATE)
}

/// `encode_hybrid_probes` at deflate `level` (`KLM_DEFLATE` or
/// `KLM_DEFLATE_FAST`). The file holds the same probes at any level.
pub fn encode_hybrid_probes_at(set: &HybridProbeSet, level: u8) -> io::Result<Vec<u8>> {
    let mut raw = Vec::with_capacity(64 + set.probes.len() * HYBRID_PROBE_BYTES);
    let sun_flags = u8::from(set.sun1.is_some()) | (u8::from(set.sun2.is_some()) << 1);
    raw.push(sun_flags);
    if let Some((way, col)) = set.sun1 {
        for v in way.into_iter().chain(col) {
            raw.extend_from_slice(&v.to_le_bytes());
        }
    }
    if let Some((way, col)) = set.sun2 {
        for v in way.into_iter().chain(col) {
            raw.extend_from_slice(&v.to_le_bytes());
        }
    }
    let room_count = u16::try_from(set.rooms.len())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "too many rooms in probes"))?;
    raw.extend_from_slice(&room_count.to_le_bytes());
    for room in &set.rooms {
        let bytes = room.as_bytes();
        let len = u8::try_from(bytes.len())
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "room name too long"))?;
        raw.push(len);
        raw.extend_from_slice(bytes);
    }
    let map_count = u16::try_from(set.maps.len())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "too many maps in probes"))?;
    raw.extend_from_slice(&map_count.to_le_bytes());
    for (name, w, h) in &set.maps {
        let bytes = name.as_bytes();
        let len = u8::try_from(bytes.len())
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "map name too long"))?;
        let wu = u16::try_from(*w)
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "map width overflow"))?;
        let hu = u16::try_from(*h)
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "map height overflow"))?;
        raw.push(len);
        raw.extend_from_slice(bytes);
        raw.extend_from_slice(&wu.to_le_bytes());
        raw.extend_from_slice(&hu.to_le_bytes());
    }
    let probe_count = u32::try_from(set.probes.len())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "too many probes"))?;
    raw.extend_from_slice(&probe_count.to_le_bytes());
    let f16_nonneg = |v: f32| -> u16 {
        f32_to_f16(if v.is_finite() {
            v.clamp(0.0, F16_MAX)
        } else {
            0.0
        })
    };
    for p in &set.probes {
        raw.extend_from_slice(&p.room_idx.to_le_bytes());
        for c in p.at {
            raw.extend_from_slice(&c.to_le_bytes());
        }
        raw.extend_from_slice(&f16_nonneg(p.direct_scale).to_le_bytes());
        raw.extend_from_slice(&f16_nonneg(p.sun1_vis).to_le_bytes());
        raw.extend_from_slice(&f16_nonneg(p.sun2_vis).to_le_bytes());
        for side in &p.indirect {
            for &ch in side {
                raw.extend_from_slice(&f16_nonneg(ch).to_le_bytes());
            }
        }
        let (map_idx, texel) = p.stored_ref.unwrap_or((u16::MAX, 0));
        raw.extend_from_slice(&map_idx.to_le_bytes());
        raw.extend_from_slice(&texel.to_le_bytes());
    }
    let compressed = miniz_oxide::deflate::compress_to_vec(&raw, level);
    let mut out = Vec::with_capacity(8 + compressed.len());
    out.extend_from_slice(&HYBRID_PROBES_MAGIC);
    out.extend_from_slice(&set.format.to_le_bytes());
    out.extend_from_slice(&compressed);
    Ok(out)
}

/// Decodes a `KJP1` compact binary `probes-hybrid.bin` buffer.
pub fn decode_hybrid_probes(bytes: &[u8]) -> Option<HybridProbeSet> {
    if bytes.get(..4)? != HYBRID_PROBES_MAGIC {
        return None;
    }
    let format = u32::from_le_bytes(bytes.get(4..8)?.try_into().ok()?);
    let payload = bytes.get(8..)?;
    if payload.is_empty() {
        return None;
    }
    // Cap inflated size at 128 MiB to reject malformed inputs safely.
    let raw =
        miniz_oxide::inflate::decompress_to_vec_with_limit(payload, 128 * 1024 * 1024).ok()?;
    let mut cur = 0usize;
    let take = |cur: &mut usize, n: usize| -> Option<&[u8]> {
        let end = cur.checked_add(n)?;
        let slice = raw.get(*cur..end)?;
        *cur = end;
        Some(slice)
    };
    let read_u8 = |cur: &mut usize| -> Option<u8> { Some(take(cur, 1)?[0]) };
    let read_u16 = |cur: &mut usize| -> Option<u16> {
        Some(u16::from_le_bytes(take(cur, 2)?.try_into().ok()?))
    };
    let read_u32 = |cur: &mut usize| -> Option<u32> {
        Some(u32::from_le_bytes(take(cur, 4)?.try_into().ok()?))
    };
    let read_f32 = |cur: &mut usize| -> Option<f32> {
        let v = f32::from_le_bytes(take(cur, 4)?.try_into().ok()?);
        v.is_finite().then_some(v)
    };
    let read_f16 = |cur: &mut usize| -> Option<f32> {
        let v = f16_to_f32(read_u16(cur)?);
        v.is_finite().then_some(v)
    };
    let read_vec3 = |cur: &mut usize| -> Option<[f32; 3]> {
        Some([read_f32(cur)?, read_f32(cur)?, read_f32(cur)?])
    };

    let sun_flags = read_u8(&mut cur)?;
    if (sun_flags & !0b11) != 0 {
        return None;
    }
    let sun1 = if (sun_flags & 1) != 0 {
        Some((read_vec3(&mut cur)?, read_vec3(&mut cur)?))
    } else {
        None
    };
    let sun2 = if (sun_flags & 2) != 0 {
        Some((read_vec3(&mut cur)?, read_vec3(&mut cur)?))
    } else {
        None
    };
    let room_count = usize::from(read_u16(&mut cur)?);
    let mut rooms = Vec::with_capacity(room_count);
    for _ in 0..room_count {
        let len = usize::from(read_u8(&mut cur)?);
        let s = std::str::from_utf8(take(&mut cur, len)?).ok()?.to_string();
        rooms.push(s);
    }
    let map_count = usize::from(read_u16(&mut cur)?);
    let mut maps = Vec::with_capacity(map_count);
    for _ in 0..map_count {
        let len = usize::from(read_u8(&mut cur)?);
        let name = std::str::from_utf8(take(&mut cur, len)?).ok()?.to_string();
        let w = usize::from(read_u16(&mut cur)?);
        let h = usize::from(read_u16(&mut cur)?);
        maps.push((name, w, h));
    }
    let probe_count = read_u32(&mut cur)? as usize;
    if raw.len().saturating_sub(cur) != probe_count.checked_mul(HYBRID_PROBE_BYTES)? {
        return None;
    }
    let mut probes = Vec::with_capacity(probe_count);
    for _ in 0..probe_count {
        let room_idx = read_u16(&mut cur)?;
        let at = read_vec3(&mut cur)?;
        let direct_scale = read_f16(&mut cur)?;
        let sun1_vis = read_f16(&mut cur)?;
        let sun2_vis = read_f16(&mut cur)?;
        let mut indirect = [[0.0f32; 3]; 6];
        for side in &mut indirect {
            side[0] = read_f16(&mut cur)?;
            side[1] = read_f16(&mut cur)?;
            side[2] = read_f16(&mut cur)?;
        }
        let map_idx = read_u16(&mut cur)?;
        let texel = read_u32(&mut cur)?;
        let stored_ref = if map_idx == u16::MAX {
            None
        } else {
            Some((map_idx, texel))
        };
        probes.push(HybridProbeRecord {
            room_idx,
            at,
            direct_scale,
            sun1_vis,
            sun2_vis,
            indirect,
            stored_ref,
        });
    }
    if cur != raw.len() {
        return None;
    }
    Some(HybridProbeSet {
        format,
        sun1,
        sun2,
        rooms,
        maps,
        probes,
    })
}

/// Deterministic probes covering `f16` conversion, `.klm` encode/decode round-trip,
/// HDR >1.0 preservation, and island-aware seam dilation.
pub fn probes() -> Vec<(&'static str, bool)> {
    let mut results = Vec::new();

    // f16 round-trip across HDR range and tiny subnormals.
    let f16_ok = [0.0f32, 0.0005, 0.125, 1.0, 2.5, 12.75, 128.0, 1024.0]
        .into_iter()
        .all(|v| {
            let decoded = f16_to_f32(f32_to_f16(v));
            (decoded - v).abs() <= v * 0.01 + 1e-4
        });
    results.push((
        "f16 round-trip preserves HDR and near-black precision",
        f16_ok,
    ));

    // Island-aware padded mipmaps: 4x4 with top-left 2x2 valid bright HDR and rest invalid 0.
    let mut pixels = vec![[0.0, 0.0, 0.0, 0.0]; 16];
    let mut valid = vec![false; 16];
    for y in 0..2 {
        for x in 0..2 {
            pixels[y * 4 + x] = [6.5, 2.25, 0.5, 0.75];
            valid[y * 4 + x] = true;
        }
    }
    let encoded = encode_klm(4, 4, &pixels, Some(&valid)).unwrap_or(Vec::new());
    let klm_ok = decode_klm(&encoded).is_some_and(|ir| {
        if ir.width != 4
            || ir.height != 4
            || ir.encoding != Encoding::Rgba16Float
            || ir.mips.len() != 3
        {
            return false;
        }
        let (Some(m0), Some(m1), Some(m2)) = (
            decode_rgba16f_f32(&ir.mips[0], 4, 4),
            decode_rgba16f_f32(&ir.mips[1], 2, 2),
            decode_rgba16f_f32(&ir.mips[2], 1, 1),
        ) else {
            return false;
        };
        // Valid texels and padded neighbors preserve HDR [6.5, 2.25, 0.5, 0.75] without black bleed.
        m0.len() == 16
            && m1.len() == 4
            && m2.len() == 1
            && (m0[0][0] - 6.5).abs() < 0.02
            && (m0[3][0] - 6.5).abs() < 0.02
            && (m1[3][0] - 6.5).abs() < 0.02
            && (m2[0][0] - 6.5).abs() < 0.02
            && (m2[0][3] - 0.75).abs() < 0.01
    });
    results.push((
        "klm encode/decode preserves HDR > 1.0 and island seam dilation",
        klm_ok,
    ));

    // Legacy KJK1 multi-mip LZ4 round-trip.
    let kjk1_m0: Vec<u8> = pixels.iter().flat_map(|&px| pack_texel(px)).collect();
    let kjk1_m1 = halve_rgba16f(&kjk1_m0, 4, 4);
    let kjk1_m2 = halve_rgba16f(&kjk1_m1, 2, 2);
    let mut kjk1_buf = KLM_MAGIC.to_vec();
    for v in [4u32, 4, 3] {
        kjk1_buf.extend_from_slice(&v.to_le_bytes());
    }
    for raw_mip in [&kjk1_m0, &kjk1_m1, &kjk1_m2] {
        let comp = lz4_flex::compress(raw_mip);
        kjk1_buf.extend_from_slice(&(comp.len() as u32).to_le_bytes());
        kjk1_buf.extend_from_slice(&comp);
    }
    let kjk1_ok = decode_klm(&kjk1_buf).is_some_and(|ir| {
        ir.width == 4
            && ir.height == 4
            && ir.mips.len() == 3
            && decode_rgba16f_f32(&ir.mips[0], 4, 4).is_some_and(|m0| (m0[0][0] - 6.5).abs() < 0.02)
    });
    results.push(("klm KJK1 legacy multi-mip LZ4 round-trip", kjk1_ok));

    // Malformed `.klm` files (both KJK1 and KJK2) must all be rejected without
    // panicking or allocating the size their header claims.
    let header = |w: u32, h: u32, mips: u32| -> Vec<u8> {
        let mut out = KLM_MAGIC.to_vec();
        for v in [w, h, mips] {
            out.extend_from_slice(&v.to_le_bytes());
        }
        out
    };
    let header_v2 = |w: u32, h: u32, flags: u32, payload: &[u8]| -> Vec<u8> {
        let mut out = KLM_MAGIC_V2.to_vec();
        for v in [w, h, flags] {
            out.extend_from_slice(&v.to_le_bytes());
        }
        out.extend_from_slice(payload);
        out
    };
    let with_mip = |mut head: Vec<u8>, comp_len: u32, data: &[u8]| -> Vec<u8> {
        head.extend_from_slice(&comp_len.to_le_bytes());
        head.extend_from_slice(data);
        head
    };
    let too_many_mips = with_mip(header(4, 4, 16), 4, &[0; 4]);
    let mut v2_bad_flags = encoded.clone();
    if v2_bad_flags.len() >= 16 {
        v2_bad_flags[12..16].copy_from_slice(&1u32.to_le_bytes());
    }
    let short_mip = lz4_flex::compress(&[0u8; 64]);
    let short_deflate = miniz_oxide::deflate::compress_to_vec(&[0u8; 16], 1);
    let malformed: [(&str, Vec<u8>); 12] = [
        (
            "oversized dimensions",
            with_mip(header(1 << 20, 1 << 20, 1), 4, &[0; 4]),
        ),
        (
            "v2 oversized dimensions",
            header_v2(KLM_MAX_SIDE + 1, 4, 0, &short_deflate),
        ),
        ("too many mips for the size", too_many_mips),
        ("v2 non-zero flags", v2_bad_flags),
        ("v2 empty payload", header_v2(4, 4, 0, &[])),
        (
            "v2 corrupt deflate",
            header_v2(4, 4, 0, &[0xff, 0xfe, 0xfd]),
        ),
        (
            "v2 wrong inflated length",
            header_v2(4, 4, 0, &short_deflate),
        ),
        (
            "truncated header",
            encoded[..encoded.len().min(10)].to_vec(),
        ),
        (
            "truncated mip",
            encoded[..encoded.len().saturating_sub(3)].to_vec(),
        ),
        (
            "compressed length beyond the file",
            with_mip(header(4, 4, 1), u32::MAX, &[0; 8]),
        ),
        (
            "compressed block too short for its size",
            with_mip(header(KLM_MAX_SIDE, KLM_MAX_SIDE, 1), 1, &[0]),
        ),
        (
            "mip decodes to the wrong size",
            with_mip(header(4, 4, 1), short_mip.len() as u32, &short_mip),
        ),
    ];
    let all_rejected = malformed
        .iter()
        .all(|(_case, bytes)| decode_klm(bytes).is_none());
    results.push((
        "klm decoder rejects malformed files without panicking",
        !encoded.is_empty() && all_rejected,
    ));

    // KJP1 hybrid probes round-trip + malformed rejection.
    let probe_set = HybridProbeSet {
        format: 3,
        sun1: Some(([0.0, 1.0, 0.0], [1.5, 1.2, 0.9])),
        sun2: None,
        rooms: vec!["room_a".to_string()],
        maps: vec![("lm0".to_string(), 64, 64)],
        probes: vec![HybridProbeRecord {
            room_idx: 0,
            at: [1.0, 2.0, 3.0],
            direct_scale: 1.25,
            sun1_vis: 0.75,
            sun2_vis: 0.0,
            indirect: [[0.5, 0.25, 0.125]; 6],
            stored_ref: Some((0, 42)),
        }],
    };
    let kjp_encoded = encode_hybrid_probes(&probe_set).unwrap_or(Vec::new());
    let kjp_ok = decode_hybrid_probes(&kjp_encoded).is_some_and(|dec| {
        dec.format == 3
            && dec.sun1.is_some()
            && dec.sun2.is_none()
            && dec.rooms == probe_set.rooms
            && dec.maps == probe_set.maps
            && dec.probes.len() == 1
            && dec.probes[0].stored_ref == Some((0, 42))
            && (dec.probes[0].direct_scale - 1.25).abs() < 0.01
    });
    results.push(("kjp1 hybrid probes round-trip", kjp_ok));

    let wrap_kjp = |raw_payload: &[u8]| -> Vec<u8> {
        let mut out = HYBRID_PROBES_MAGIC.to_vec();
        out.extend_from_slice(&3u32.to_le_bytes());
        out.extend_from_slice(&miniz_oxide::deflate::compress_to_vec(raw_payload, 1));
        out
    };
    // Unknown sun_flags bit (0b100).
    let bad_flags = wrap_kjp(&[0b100, 0, 0, 0, 0, 0, 0, 0, 0]);
    // Trailing byte after valid payload.
    let mut raw_with_trailing =
        miniz_oxide::inflate::decompress_to_vec(&kjp_encoded[8..]).unwrap_or(Vec::new());
    raw_with_trailing.push(0xAA);
    let trailing = wrap_kjp(&raw_with_trailing);
    // Non-finite f32 in sun1 direction.
    let mut raw_nan = vec![1u8];
    raw_nan.extend_from_slice(&f32::NAN.to_le_bytes());
    raw_nan.extend_from_slice(&[0u8; 32]);
    let nan_sun = wrap_kjp(&raw_nan);
    // Truncated record.
    let mut raw_trunc =
        miniz_oxide::inflate::decompress_to_vec(&kjp_encoded[8..]).unwrap_or(Vec::new());
    raw_trunc.pop();
    let trunc_rec = wrap_kjp(&raw_trunc);
    let kjp_malformed_ok = [
        bad_flags,
        trailing,
        nan_sun,
        trunc_rec,
        b"NOPE1234".to_vec(),
    ]
    .iter()
    .all(|b| decode_hybrid_probes(b).is_none());
    results.push(("kjp1 decoder rejects malformed files", kjp_malformed_ok));

    results
}

#[cfg(test)]
mod level_tests {
    use super::*;

    #[test]
    fn every_half_float_has_the_level_its_light_gives() {
        let data: Vec<u8> = (0..=u16::MAX)
            .flat_map(|half| [half, half, half, half])
            .flat_map(u16::to_le_bytes)
            .collect();
        let levels = decode_rgba16f(&data, 256, 256).expect("levels");
        let lights = decode_rgba16f_f32(&data, 256, 256).expect("lights");
        for (level, light) in levels.as_chunks::<4>().0.iter().zip(lights) {
            let r4 = light[0].clamp(0.0, 1.0).sqrt().sqrt();
            let (r8, r16) = (r4.sqrt(), r4.sqrt().sqrt());
            let gamma = r4 * r8 * r16 * r16.sqrt().sqrt();
            assert_eq!(level[0], (gamma * 255.0).round() as u8, "{light:?}");
            assert_eq!(level[0], level[1]);
            assert_eq!(level[0], level[2]);
            assert_eq!(level[3], (light[3].clamp(0.0, 1.0) * 255.0).round() as u8);
        }
    }
}
