//! Binary TPC texture writer with mipmap generation (including normal-map
//! renormalization), pure-Rust DXT1 (BC1) / DXT5 (BC3) block compression,
//! uncompressed formats, and appended ASCII TXI footers.
//!
//! Mirrors [`crate::texture::Texture::parse_tpc`] and [`crate::dxt::decode`]
//! with zero external image or GPU dependencies.

use crate::FormatError;
use crate::texture::PixelFormat;

const FORMAT: &str = "TPC";
const TPC_HEADER_LEN: usize = 128;

/// Options controlling binary `.tpc` serialization.
#[derive(Debug, Clone)]
pub struct TpcWriteOptions {
    pub format: PixelFormat,
    /// Generate a full mipmap chain down to `1x1` (if `false`, writes mip 0 only).
    pub mipmaps: bool,
    /// Treat RGB channels as tangent-space normal vectors: average in `[-1, 1]`
    /// and renormalize every generated mip level to unit length.
    pub normal_map: bool,
    /// Optional ASCII TXI metadata appended after the pixel/mip bytes.
    pub txi: Option<String>,
    /// Override the 4-byte `header_key` float at header offset `4..8`.
    /// When `None`, computed from the mean alpha of mip 0 (`1.0` for opaque formats).
    pub header_key: Option<f32>,
}

impl TpcWriteOptions {
    pub fn new(format: PixelFormat) -> Self {
        Self {
            format,
            mipmaps: true,
            normal_map: false,
            txi: None,
            header_key: None,
        }
    }
}

fn unsupported(what: String) -> FormatError {
    FormatError::Unsupported {
        format: FORMAT,
        what,
    }
}

/// Encodes a top-down RGBA8 image (`width * height * 4` bytes) into a binary `.tpc`.
pub fn write_tpc(
    width: usize,
    height: usize,
    rgba_top_down: &[u8],
    options: &TpcWriteOptions,
) -> Result<Vec<u8>, FormatError> {
    if width == 0 || height == 0 {
        return Err(unsupported(format!("{width}x{height} image")));
    }
    if width > usize::from(u16::MAX) || height > usize::from(u16::MAX) {
        return Err(unsupported(format!(
            "{width}x{height} exceeds u16 TPC dimensions"
        )));
    }
    let expected = width
        .checked_mul(height)
        .and_then(|n| n.checked_mul(4))
        .ok_or_else(|| unsupported("image dimensions overflow".into()))?;
    if rgba_top_down.len() != expected {
        return Err(unsupported(format!(
            "RGBA buffer length {} != expected {} ({width}x{height}x4)",
            rgba_top_down.len(),
            expected
        )));
    }

    let header_key = options
        .header_key
        .unwrap_or_else(|| compute_header_key(rgba_top_down, options.format));

    // Build top-down RGBA mip chain.
    let mut mips: Vec<(usize, usize, Vec<u8>)> = Vec::new();
    let mip0 = if options.normal_map {
        renormalize_normal_rgba(rgba_top_down)
    } else {
        rgba_top_down.to_vec()
    };
    mips.push((width, height, mip0));

    if options.mipmaps {
        while let Some(&(w, h, _)) = mips.last() {
            if w == 1 && h == 1 {
                break;
            }
            let nw = (w / 2).max(1);
            let nh = (h / 2).max(1);
            let prev = &mips.last().expect("non-empty").2;
            let next = downsample_rgba(prev, w, h, nw, nh, options.normal_map);
            mips.push((nw, nh, next));
            if mips.len() == 255 {
                break;
            }
        }
    }

    let mip_count = mips.len();
    let compressed = matches!(options.format, PixelFormat::Dxt1 | PixelFormat::Dxt5);
    let encoding: u8 = match options.format {
        PixelFormat::Grey8 => 1,
        PixelFormat::Rgb8 | PixelFormat::Dxt1 => 2,
        PixelFormat::Rgba8 | PixelFormat::Dxt5 => 4,
    };
    let first_size = if compressed {
        options.format.size(width, height) as u32
    } else {
        0
    };

    // Encode each mip in TPC's bottom-up row order.
    let mut pixel_data = Vec::new();
    for (mw, mh, top_down) in &mips {
        let bottom_up = flip_vertical(top_down, *mw, *mh);
        match options.format {
            PixelFormat::Grey8 => {
                pixel_data.reserve(mw * mh);
                for px in bottom_up.as_chunks::<4>().0 {
                    let luma = (u32::from(px[0]) * 77
                        + u32::from(px[1]) * 150
                        + u32::from(px[2]) * 29
                        + 128)
                        >> 8;
                    pixel_data.push(luma as u8);
                }
            }
            PixelFormat::Rgb8 => {
                pixel_data.reserve(mw * mh * 3);
                for px in bottom_up.as_chunks::<4>().0 {
                    pixel_data.extend_from_slice(&px[..3]);
                }
            }
            PixelFormat::Rgba8 => {
                pixel_data.extend_from_slice(&bottom_up);
            }
            PixelFormat::Dxt1 => {
                encode_dxt1_into(&bottom_up, *mw, *mh, &mut pixel_data);
            }
            PixelFormat::Dxt5 => {
                encode_dxt5_into(&bottom_up, *mw, *mh, &mut pixel_data);
            }
        }
    }

    let txi_bytes = options.txi.as_deref().map(str::as_bytes).unwrap_or(&[]);
    let mut out = Vec::with_capacity(TPC_HEADER_LEN + pixel_data.len() + txi_bytes.len());
    let mut header = [0u8; TPC_HEADER_LEN];
    header[0..4].copy_from_slice(&first_size.to_le_bytes());
    header[4..8].copy_from_slice(&header_key.to_le_bytes());
    header[8..10].copy_from_slice(&(width as u16).to_le_bytes());
    header[10..12].copy_from_slice(&(height as u16).to_le_bytes());
    header[12] = encoding;
    header[13] = mip_count as u8;
    out.extend_from_slice(&header);
    out.extend_from_slice(&pixel_data);
    out.extend_from_slice(txi_bytes);

    Ok(out)
}

fn compute_header_key(rgba: &[u8], format: PixelFormat) -> f32 {
    if !matches!(format, PixelFormat::Rgba8 | PixelFormat::Dxt5) {
        return 1.0;
    }
    let count = rgba.len() / 4;
    if count == 0 {
        return 1.0;
    }
    let sum: u64 = rgba
        .as_chunks::<4>()
        .0
        .iter()
        .map(|px| u64::from(px[3]))
        .sum();
    (sum as f64 / (count as f64 * 255.0)) as f32
}

fn flip_vertical(rgba: &[u8], width: usize, height: usize) -> Vec<u8> {
    let row = width * 4;
    let mut out = Vec::with_capacity(rgba.len());
    for y in (0..height).rev() {
        out.extend_from_slice(&rgba[y * row..(y + 1) * row]);
    }
    out
}

fn renormalize_normal_rgba(rgba: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(rgba.len());
    for px in rgba.as_chunks::<4>().0 {
        let nx = f32::from(px[0]) * (2.0 / 255.0) - 1.0;
        let ny = f32::from(px[1]) * (2.0 / 255.0) - 1.0;
        let nz = f32::from(px[2]) * (2.0 / 255.0) - 1.0;
        let len = (nx * nx + ny * ny + nz * nz).sqrt();
        let (rx, ry, rz) = if len > 1e-6 {
            (nx / len, ny / len, nz / len)
        } else {
            (0.0, 0.0, 1.0)
        };
        out.push(((rx * 0.5 + 0.5).clamp(0.0, 1.0) * 255.0).round() as u8);
        out.push(((ry * 0.5 + 0.5).clamp(0.0, 1.0) * 255.0).round() as u8);
        out.push(((rz * 0.5 + 0.5).clamp(0.0, 1.0) * 255.0).round() as u8);
        out.push(px[3]);
    }
    out
}

fn downsample_rgba(
    src: &[u8],
    sw: usize,
    sh: usize,
    dw: usize,
    dh: usize,
    normal_map: bool,
) -> Vec<u8> {
    let mut dst = vec![0u8; dw * dh * 4];
    for dy in 0..dh {
        let y0 = (dy * sh) / dh;
        let y1 = (((dy + 1) * sh) / dh).max(y0 + 1).min(sh);
        for dx in 0..dw {
            let x0 = (dx * sw) / dw;
            let x1 = (((dx + 1) * sw) / dw).max(x0 + 1).min(sw);
            let out_idx = (dy * dw + dx) * 4;
            if normal_map {
                let mut nx = 0.0f32;
                let mut ny = 0.0f32;
                let mut nz = 0.0f32;
                let mut a_sum = 0u32;
                let mut count = 0u32;
                for sy in y0..y1 {
                    for sx in x0..x1 {
                        let i = (sy * sw + sx) * 4;
                        nx += f32::from(src[i]) * (2.0 / 255.0) - 1.0;
                        ny += f32::from(src[i + 1]) * (2.0 / 255.0) - 1.0;
                        nz += f32::from(src[i + 2]) * (2.0 / 255.0) - 1.0;
                        a_sum += u32::from(src[i + 3]);
                        count += 1;
                    }
                }
                let len = (nx * nx + ny * ny + nz * nz).sqrt();
                let (rx, ry, rz) = if len > 1e-6 {
                    (nx / len, ny / len, nz / len)
                } else {
                    (0.0, 0.0, 1.0)
                };
                dst[out_idx] = ((rx * 0.5 + 0.5).clamp(0.0, 1.0) * 255.0).round() as u8;
                dst[out_idx + 1] = ((ry * 0.5 + 0.5).clamp(0.0, 1.0) * 255.0).round() as u8;
                dst[out_idx + 2] = ((rz * 0.5 + 0.5).clamp(0.0, 1.0) * 255.0).round() as u8;
                dst[out_idx + 3] = ((a_sum + count / 2) / count.max(1)) as u8;
            } else {
                let mut sum = [0u32; 4];
                let mut count = 0u32;
                for sy in y0..y1 {
                    for sx in x0..x1 {
                        let i = (sy * sw + sx) * 4;
                        sum[0] += u32::from(src[i]);
                        sum[1] += u32::from(src[i + 1]);
                        sum[2] += u32::from(src[i + 2]);
                        sum[3] += u32::from(src[i + 3]);
                        count += 1;
                    }
                }
                let half = count / 2;
                let denom = count.max(1);
                for c in 0..4 {
                    dst[out_idx + c] = ((sum[c] + half) / denom) as u8;
                }
            }
        }
    }
    dst
}

/// Encodes an RGBA8 buffer (`width * height * 4` bytes) into DXT1 (BC1) 4-color
/// opaque blocks (never emitting transparent-hole index 3).
pub fn encode_dxt1(rgba: &[u8], width: usize, height: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(PixelFormat::Dxt1.size(width, height));
    encode_dxt1_into(rgba, width, height, &mut out);
    out
}

/// Encodes an RGBA8 buffer (`width * height * 4` bytes) into DXT5 (BC3) blocks.
pub fn encode_dxt5(rgba: &[u8], width: usize, height: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(PixelFormat::Dxt5.size(width, height));
    encode_dxt5_into(rgba, width, height, &mut out);
    out
}

fn encode_dxt1_into(rgba: &[u8], width: usize, height: usize, out: &mut Vec<u8>) {
    let blocks_x = width.div_ceil(4);
    let blocks_y = height.div_ceil(4);
    out.reserve(blocks_x * blocks_y * 8);
    let mut block_px = [[0u8; 4]; 16];
    for by in 0..blocks_y {
        for bx in 0..blocks_x {
            extract_block(rgba, width, height, bx, by, &mut block_px);
            out.extend_from_slice(&encode_color_block(&block_px));
        }
    }
}

fn encode_dxt5_into(rgba: &[u8], width: usize, height: usize, out: &mut Vec<u8>) {
    let blocks_x = width.div_ceil(4);
    let blocks_y = height.div_ceil(4);
    out.reserve(blocks_x * blocks_y * 16);
    let mut block_px = [[0u8; 4]; 16];
    let mut alphas = [0u8; 16];
    for by in 0..blocks_y {
        for bx in 0..blocks_x {
            extract_block(rgba, width, height, bx, by, &mut block_px);
            for (dst, px) in alphas.iter_mut().zip(&block_px) {
                *dst = px[3];
            }
            out.extend_from_slice(&encode_alpha_block(&alphas));
            out.extend_from_slice(&encode_color_block(&block_px));
        }
    }
}

fn extract_block(
    rgba: &[u8],
    width: usize,
    height: usize,
    bx: usize,
    by: usize,
    out: &mut [[u8; 4]; 16],
) {
    for py in 0..4 {
        let sy = (by * 4 + py).min(height - 1);
        for px in 0..4 {
            let sx = (bx * 4 + px).min(width - 1);
            let idx = (sy * width + sx) * 4;
            out[py * 4 + px] = [rgba[idx], rgba[idx + 1], rgba[idx + 2], rgba[idx + 3]];
        }
    }
}

fn pack_rgb565(r: f32, g: f32, b: f32) -> u16 {
    let r5 = ((r.clamp(0.0, 255.0) * (31.0 / 255.0)).round() as u16).min(31);
    let g6 = ((g.clamp(0.0, 255.0) * (63.0 / 255.0)).round() as u16).min(63);
    let b5 = ((b.clamp(0.0, 255.0) * (31.0 / 255.0)).round() as u16).min(31);
    (r5 << 11) | (g6 << 5) | b5
}

fn unpack_rgb565(value: u16) -> [i32; 3] {
    let r = i32::from((value >> 11) & 0x1f);
    let g = i32::from((value >> 5) & 0x3f);
    let b = i32::from(value & 0x1f);
    [
        (r * 255 + 15) / 31,
        (g * 255 + 31) / 63,
        (b * 255 + 15) / 31,
    ]
}

fn color_palette_4(c0: u16, c1: u16) -> [[i32; 3]; 4] {
    let a = unpack_rgb565(c0);
    let b = unpack_rgb565(c1);
    [
        a,
        b,
        [
            (2 * a[0] + b[0]) / 3,
            (2 * a[1] + b[1]) / 3,
            (2 * a[2] + b[2]) / 3,
        ],
        [
            (a[0] + 2 * b[0]) / 3,
            (a[1] + 2 * b[1]) / 3,
            (a[2] + 2 * b[2]) / 3,
        ],
    ]
}

fn match_color_indices(block: &[[u8; 4]; 16], mut c0: u16, mut c1: u16) -> (u16, u16, u32, u64) {
    if c0 == c1 {
        let col = unpack_rgb565(c0);
        let mut err = 0u64;
        for px in block {
            let dr = i32::from(px[0]) - col[0];
            let dg = i32::from(px[1]) - col[1];
            let db = i32::from(px[2]) - col[2];
            err += (dr * dr + dg * dg + db * db) as u64;
        }
        // Index 0 for all 16 texels (never triggers DXT1 hole index 3).
        return (c0, c1, 0, err);
    }
    if c0 < c1 {
        std::mem::swap(&mut c0, &mut c1);
    }
    let pal = color_palette_4(c0, c1);
    let mut indices = 0u32;
    let mut total_err = 0u64;
    for (i, px) in block.iter().enumerate() {
        let r = i32::from(px[0]);
        let g = i32::from(px[1]);
        let b = i32::from(px[2]);
        let mut best_idx = 0u32;
        let mut best_dist = i32::MAX;
        for (pi, p) in pal.iter().enumerate() {
            let dr = r - p[0];
            let dg = g - p[1];
            let db = b - p[2];
            let dist = dr * dr + dg * dg + db * db;
            if dist < best_dist {
                best_dist = dist;
                best_idx = pi as u32;
            }
        }
        indices |= best_idx << (2 * i);
        total_err += best_dist as u64;
    }
    (c0, c1, indices, total_err)
}

/// Encodes one 4×4 RGB block using principal-axis initialization + 2 passes of
/// exact closed-form least-squares endpoint refinement, always using 4-color
/// opaque mode (`c0 > c1`, or `c0 == c1` with all-zero indices).
fn encode_color_block(block: &[[u8; 4]; 16]) -> [u8; 8] {
    let mut min_c = [255u8; 3];
    let mut max_c = [0u8; 3];
    let mut mean = [0.0f32; 3];
    for px in block {
        for c in 0..3 {
            min_c[c] = min_c[c].min(px[c]);
            max_c[c] = max_c[c].max(px[c]);
            mean[c] += f32::from(px[c]);
        }
    }
    for m in &mut mean {
        *m /= 16.0;
    }

    // Constant color fast path.
    if min_c == max_c {
        let c = pack_rgb565(
            f32::from(min_c[0]),
            f32::from(min_c[1]),
            f32::from(min_c[2]),
        );
        let bytes = c.to_le_bytes();
        return [bytes[0], bytes[1], bytes[0], bytes[1], 0, 0, 0, 0];
    }

    // Principal axis via 3x3 symmetric covariance + power iteration.
    let mut cov = [0.0f32; 6]; // xx, xy, xz, yy, yz, zz
    for px in block {
        let dx = f32::from(px[0]) - mean[0];
        let dy = f32::from(px[1]) - mean[1];
        let dz = f32::from(px[2]) - mean[2];
        cov[0] += dx * dx;
        cov[1] += dx * dy;
        cov[2] += dx * dz;
        cov[3] += dy * dy;
        cov[4] += dy * dz;
        cov[5] += dz * dz;
    }
    let mut axis = [
        f32::from(max_c[0]) - f32::from(min_c[0]),
        f32::from(max_c[1]) - f32::from(min_c[1]),
        f32::from(max_c[2]) - f32::from(min_c[2]),
    ];
    for _ in 0..4 {
        let nx = cov[0] * axis[0] + cov[1] * axis[1] + cov[2] * axis[2];
        let ny = cov[1] * axis[0] + cov[3] * axis[1] + cov[4] * axis[2];
        let nz = cov[2] * axis[0] + cov[4] * axis[1] + cov[5] * axis[2];
        let len = (nx * nx + ny * ny + nz * nz).sqrt();
        if len > 1e-6 {
            axis = [nx / len, ny / len, nz / len];
        } else {
            break;
        }
    }

    let mut min_proj = f32::INFINITY;
    let mut max_proj = f32::NEG_INFINITY;
    let mut p_min = [0.0f32; 3];
    let mut p_max = [0.0f32; 3];
    for px in block {
        let p = [f32::from(px[0]), f32::from(px[1]), f32::from(px[2])];
        let proj =
            (p[0] - mean[0]) * axis[0] + (p[1] - mean[1]) * axis[1] + (p[2] - mean[2]) * axis[2];
        if proj < min_proj {
            min_proj = proj;
            p_min = p;
        }
        if proj > max_proj {
            max_proj = proj;
            p_max = p;
        }
    }

    let init_c0 = pack_rgb565(p_max[0], p_max[1], p_max[2]);
    let init_c1 = pack_rgb565(p_min[0], p_min[1], p_min[2]);
    let mut best = match_color_indices(block, init_c0, init_c1);

    // Also try inset bounding-box endpoints as an alternative seed.
    let inset = [
        (f32::from(max_c[0]) - f32::from(min_c[0])) / 16.0,
        (f32::from(max_c[1]) - f32::from(min_c[1])) / 16.0,
        (f32::from(max_c[2]) - f32::from(min_c[2])) / 16.0,
    ];
    let bbox_c0 = pack_rgb565(
        f32::from(max_c[0]) - inset[0],
        f32::from(max_c[1]) - inset[1],
        f32::from(max_c[2]) - inset[2],
    );
    let bbox_c1 = pack_rgb565(
        f32::from(min_c[0]) + inset[0],
        f32::from(min_c[1]) + inset[1],
        f32::from(min_c[2]) + inset[2],
    );
    let cand = match_color_indices(block, bbox_c0, bbox_c1);
    if cand.3 < best.3 {
        best = cand;
    }

    // Two iterations of exact least-squares endpoint optimization.
    // DXT1 4-color weights: index 0 -> (1, 0), 1 -> (0, 1), 2 -> (2/3, 1/3), 3 -> (1/3, 2/3).
    const WEIGHT_A: [f32; 4] = [1.0, 0.0, 2.0 / 3.0, 1.0 / 3.0];
    const WEIGHT_B: [f32; 4] = [0.0, 1.0, 1.0 / 3.0, 2.0 / 3.0];
    for _ in 0..2 {
        let indices = best.2;
        let mut aa = 0.0f32;
        let mut bb = 0.0f32;
        let mut ab = 0.0f32;
        let mut ax = [0.0f32; 3];
        let mut bx = [0.0f32; 3];
        for (i, px) in block.iter().enumerate() {
            let idx = ((indices >> (2 * i)) & 3) as usize;
            let wa = WEIGHT_A[idx];
            let wb = WEIGHT_B[idx];
            aa += wa * wa;
            bb += wb * wb;
            ab += wa * wb;
            for c in 0..3 {
                let v = f32::from(px[c]);
                ax[c] += wa * v;
                bx[c] += wb * v;
            }
        }
        let det = aa * bb - ab * ab;
        if det.abs() < 1e-6 {
            break;
        }
        let inv_det = 1.0 / det;
        let a_opt = [
            (bb * ax[0] - ab * bx[0]) * inv_det,
            (bb * ax[1] - ab * bx[1]) * inv_det,
            (bb * ax[2] - ab * bx[2]) * inv_det,
        ];
        let b_opt = [
            (aa * bx[0] - ab * ax[0]) * inv_det,
            (aa * bx[1] - ab * ax[1]) * inv_det,
            (aa * bx[2] - ab * ax[2]) * inv_det,
        ];
        let nc0 = pack_rgb565(a_opt[0], a_opt[1], a_opt[2]);
        let nc1 = pack_rgb565(b_opt[0], b_opt[1], b_opt[2]);
        let refined = match_color_indices(block, nc0, nc1);
        if refined.3 < best.3 {
            best = refined;
        } else {
            break;
        }
    }

    let mut out = [0u8; 8];
    out[0..2].copy_from_slice(&best.0.to_le_bytes());
    out[2..4].copy_from_slice(&best.1.to_le_bytes());
    out[4..8].copy_from_slice(&best.2.to_le_bytes());
    out
}

fn alpha_palette_8(a0: u8, a1: u8) -> [u8; 8] {
    let (x, y) = (u32::from(a0), u32::from(a1));
    let mut vals = [a0, a1, 0, 0, 0, 0, 0, 0];
    if a0 > a1 {
        for i in 1..7u32 {
            vals[i as usize + 1] = (((7 - i) * x + i * y) / 7) as u8;
        }
    } else {
        for i in 1..5u32 {
            vals[i as usize + 1] = (((5 - i) * x + i * y) / 5) as u8;
        }
        vals[6] = 0;
        vals[7] = 255;
    }
    vals
}

fn match_alpha(alphas: &[u8; 16], a0: u8, a1: u8) -> ([u8; 8], u64) {
    let pal = alpha_palette_8(a0, a1);
    let mut bits = 0u64;
    let mut total_err = 0u64;
    for (i, &a) in alphas.iter().enumerate() {
        let mut best_idx = 0u64;
        let mut best_err = i32::MAX;
        for (pi, &p) in pal.iter().enumerate() {
            let d = i32::from(a) - i32::from(p);
            let err = d * d;
            if err < best_err {
                best_err = err;
                best_idx = pi as u64;
            }
        }
        bits |= best_idx << (3 * i);
        total_err += best_err as u64;
    }
    let mut out = [0u8; 8];
    out[0] = a0;
    out[1] = a1;
    for (i, dst) in out[2..8].iter_mut().enumerate() {
        *dst = ((bits >> (8 * i)) & 0xff) as u8;
    }
    (out, total_err)
}

fn encode_alpha_block(alphas: &[u8; 16]) -> [u8; 8] {
    let mut min_all = 255u8;
    let mut max_all = 0u8;
    let mut min_inner = 255u8;
    let mut max_inner = 0u8;
    let mut has_extreme = false;
    let mut has_inner = false;
    for &a in alphas {
        min_all = min_all.min(a);
        max_all = max_all.max(a);
        if a == 0 || a == 255 {
            has_extreme = true;
        } else {
            min_inner = min_inner.min(a);
            max_inner = max_inner.max(a);
            has_inner = true;
        }
    }
    if min_all == max_all {
        return [min_all, min_all, 0, 0, 0, 0, 0, 0];
    }

    // Mode 1: 8-value ramp (a0 > a1).
    let (mut best_block, mut best_err) = match_alpha(alphas, max_all, min_all);

    // Mode 2: 6-value ramp + exact 0 & 255 (a0 <= a1), useful when extremes appear.
    if has_extreme {
        let (a0, a1) = if has_inner {
            (min_inner, max_inner)
        } else {
            (0, 255)
        };
        let (cand_block, cand_err) = match_alpha(alphas, a0, a1);
        if cand_err < best_err {
            best_block = cand_block;
            best_err = cand_err;
        }
    }
    let _ = best_err;
    best_block
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dxt;
    use crate::texture::Texture;

    fn gradient_rgba(w: usize, h: usize) -> Vec<u8> {
        let mut rgba = Vec::with_capacity(w * h * 4);
        for y in 0..h {
            for x in 0..w {
                let r = ((x * 255) / (w - 1).max(1)) as u8;
                let g = ((y * 255) / (h - 1).max(1)) as u8;
                let b = (((x + y) * 127) / (w + h - 2).max(1)) as u8;
                let a = ((x * 255) / (w - 1).max(1)) as u8;
                rgba.extend_from_slice(&[r, g, b, a]);
            }
        }
        rgba
    }

    fn psnr_rgb(a: &[u8], b: &[u8]) -> f64 {
        let mut mse = 0.0f64;
        let count = a.len() / 4;
        for (pa, pb) in a.as_chunks::<4>().0.iter().zip(b.as_chunks::<4>().0.iter()) {
            for c in 0..3 {
                let d = f64::from(pa[c]) - f64::from(pb[c]);
                mse += d * d;
            }
        }
        mse /= (count * 3) as f64;
        if mse <= 1e-12 {
            return 99.0;
        }
        10.0 * (255.0 * 255.0 / mse).log10()
    }

    #[test]
    fn tpc_roundtrip_all_formats_and_txi() {
        let (w, h) = (64, 64);
        let src = gradient_rgba(w, h);
        for format in [
            PixelFormat::Dxt1,
            PixelFormat::Dxt5,
            PixelFormat::Rgb8,
            PixelFormat::Rgba8,
            PixelFormat::Grey8,
        ] {
            let mut opts = TpcWriteOptions::new(format);
            opts.txi = Some("blending punchthrough\nclamp 3\n".into());
            let bytes = write_tpc(w, h, &src, &opts).expect("write_tpc");
            let tex = Texture::parse_tpc(&bytes).expect("parse_tpc");
            assert_eq!(tex.format, format);
            assert_eq!(tex.width(), w);
            assert_eq!(tex.height(), h);
            assert_eq!(tex.layers.len(), 1);
            assert_eq!(tex.layers[0].len(), 7); // 64, 32, 16, 8, 4, 2, 1
            assert_eq!(
                tex.txi.get("blending").map(|v| v.join(" ")),
                Some("punchthrough".into())
            );
            assert_eq!(tex.txi.number("clamp"), Some(3.0));

            let decoded = tex.rgba(0, 0).expect("rgba decode");
            match format {
                PixelFormat::Rgba8 => assert_eq!(decoded, src),
                PixelFormat::Rgb8 => {
                    for (a, b) in decoded
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .zip(src.as_chunks::<4>().0.iter())
                    {
                        assert_eq!(&a[..3], &b[..3]);
                    }
                }
                PixelFormat::Dxt1 => {
                    assert!(!dxt::has_holes(&tex.layers[0][0].data));
                    let p = psnr_rgb(&src, &decoded);
                    assert!(p > 35.0, "DXT1 PSNR too low: {p:.2} dB");
                }
                PixelFormat::Dxt5 => {
                    let p = psnr_rgb(&src, &decoded);
                    assert!(p > 35.0, "DXT5 PSNR too low: {p:.2} dB");
                    // Verify alpha accuracy too.
                    let max_a_err = src
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .zip(decoded.as_chunks::<4>().0.iter())
                        .map(|(a, b)| (i32::from(a[3]) - i32::from(b[3])).abs())
                        .max()
                        .unwrap_or(0);
                    assert!(max_a_err <= 8, "DXT5 alpha max error too high: {max_a_err}");
                }
                PixelFormat::Grey8 => {
                    assert_eq!(decoded.len(), src.len());
                }
            }
        }
    }

    #[test]
    fn normal_map_mips_are_unit_length() {
        // Checkerboard of tilted normals (+X/+Z and -X/+Z) whose naive average would shrink to (0,0,0.707).
        let (w, h) = (16, 16);
        let mut rgba = Vec::with_capacity(w * h * 4);
        let pos_x = ((std::f32::consts::FRAC_1_SQRT_2 * 0.5 + 0.5) * 255.0).round() as u8;
        let neg_x = ((-std::f32::consts::FRAC_1_SQRT_2 * 0.5 + 0.5) * 255.0).round() as u8;
        let pos_z = pos_x;
        for y in 0..h {
            for x in 0..w {
                let r = if (x + y) % 2 == 0 { pos_x } else { neg_x };
                rgba.extend_from_slice(&[r, 128, pos_z, 255]);
            }
        }
        let mut opts = TpcWriteOptions::new(PixelFormat::Rgb8);
        opts.normal_map = true;
        let bytes = write_tpc(w, h, &rgba, &opts).expect("write_tpc");
        let tex = Texture::parse_tpc(&bytes).expect("parse_tpc");
        // Mip 1 (8x8) should be renormalized back to ~(128, 128, 255), NOT (128, 128, 218).
        let mip1 = tex.rgba(0, 1).expect("mip 1");
        for px in mip1.as_chunks::<4>().0 {
            let nx = f32::from(px[0]) * (2.0 / 255.0) - 1.0;
            let ny = f32::from(px[1]) * (2.0 / 255.0) - 1.0;
            let nz = f32::from(px[2]) * (2.0 / 255.0) - 1.0;
            let len = (nx * nx + ny * ny + nz * nz).sqrt();
            assert!(
                (len - 1.0).abs() < 0.03,
                "mip 1 normal not unit length: {:?} len={len}",
                px
            );
        }
    }
}
