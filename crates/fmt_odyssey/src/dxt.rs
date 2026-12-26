//! DXT1 (BC1), DXT5 (BC3), BC5 and BC7 block decoding to RGBA8. Used for PNG exports
//! and checks, and by the renderer only where it cannot upload the blocks
//! as they are (no BC support, cube maps, odd sizes, DXT1 holes).

use std::sync::atomic::{AtomicBool, Ordering};

fn rgb565(value: u16) -> [u8; 3] {
    let r = ((value >> 11) & 0x1f) as u32;
    let g = ((value >> 5) & 0x3f) as u32;
    let b = (value & 0x1f) as u32;
    [
        ((r * 255 + 15) / 31) as u8,
        ((g * 255 + 31) / 63) as u8,
        ((b * 255 + 15) / 31) as u8,
    ]
}

/// The four colours of a colour block, and whether it uses 1-bit alpha.
fn palette(block: &[u8], allow_alpha: bool) -> [[u8; 4]; 4] {
    let c0 = u16::from_le_bytes([block[0], block[1]]);
    let c1 = u16::from_le_bytes([block[2], block[3]]);
    let (a, b) = (rgb565(c0), rgb565(c1));
    let mix = |x: u8, y: u8, wx: u32, wy: u32| {
        ((u32::from(x) * wx + u32::from(y) * wy) / (wx + wy)) as u8
    };
    let mut colours = [[0u8; 4]; 4];
    colours[0] = [a[0], a[1], a[2], 255];
    colours[1] = [b[0], b[1], b[2], 255];
    if c0 > c1 || !allow_alpha {
        colours[2] = [
            mix(a[0], b[0], 2, 1),
            mix(a[1], b[1], 2, 1),
            mix(a[2], b[2], 2, 1),
            255,
        ];
        colours[3] = [
            mix(a[0], b[0], 1, 2),
            mix(a[1], b[1], 1, 2),
            mix(a[2], b[2], 1, 2),
            255,
        ];
    } else {
        colours[2] = [
            mix(a[0], b[0], 1, 1),
            mix(a[1], b[1], 1, 1),
            mix(a[2], b[2], 1, 1),
            255,
        ];
        colours[3] = [0, 0, 0, 0];
    }
    colours
}

fn alpha_palette(a0: u8, a1: u8) -> [u8; 8] {
    let (x, y) = (u32::from(a0), u32::from(a1));
    let mut values = [a0, a1, 0, 0, 0, 0, 0, 0];
    if a0 > a1 {
        for i in 1..7u32 {
            values[i as usize + 1] = (((7 - i) * x + i * y) / 7) as u8;
        }
    } else {
        for i in 1..5u32 {
            values[i as usize + 1] = (((5 - i) * x + i * y) / 5) as u8;
        }
        values[6] = 0;
        values[7] = 255;
    }
    values
}

/// Decodes `data` holding `width` × `height` pixels of DXT1 (`dxt5 = false`)
/// or DXT5 blocks into RGBA8, row by row from the top.
pub fn decode(data: &[u8], width: usize, height: usize, dxt5: bool) -> Option<Vec<u8>> {
    let block_size = if dxt5 { 16 } else { 8 };
    let blocks_x = width.div_ceil(4);
    let blocks_y = height.div_ceil(4);
    if data.len() < blocks_x * blocks_y * block_size {
        return None;
    }
    let mut out = vec![0u8; width * height * 4];
    for by in 0..blocks_y {
        for bx in 0..blocks_x {
            let block = &data[(by * blocks_x + bx) * block_size..][..block_size];
            let (alpha, colour) = if dxt5 {
                (Some(&block[..8]), &block[8..])
            } else {
                (None, block)
            };
            let colours = palette(colour, !dxt5);
            let indices = u32::from_le_bytes([colour[4], colour[5], colour[6], colour[7]]);
            let alphas = alpha.map(|a| {
                let bits = a[2..8]
                    .iter()
                    .enumerate()
                    .fold(0u64, |acc, (i, &byte)| acc | (u64::from(byte) << (8 * i)));
                (alpha_palette(a[0], a[1]), bits)
            });
            for py in 0..4 {
                for px in 0..4 {
                    let (x, y) = (bx * 4 + px, by * 4 + py);
                    if x >= width || y >= height {
                        continue;
                    }
                    let i = py * 4 + px;
                    let mut pixel = colours[((indices >> (2 * i)) & 3) as usize];
                    if let Some((values, bits)) = alphas {
                        pixel[3] = values[((bits >> (3 * i)) & 7) as usize];
                    }
                    out[(y * width + x) * 4..][..4].copy_from_slice(&pixel);
                }
            }
        }
    }
    Some(out)
}

fn dxt5_block_alphas(block: &[u8; 16]) -> impl Iterator<Item = u8> {
    let values = alpha_palette(block[0], block[1]);
    let bits = (block[2..8].iter().enumerate())
        .fold(0u64, |acc, (i, &byte)| acc | (u64::from(byte) << (8 * i)));
    (0..16).map(move |i| values[((bits >> (3 * i)) & 7) as usize])
}

/// Whether any texel of the DXT5 blocks in `data` is less than opaque.
pub fn dxt5_see_through(data: &[u8]) -> bool {
    data.as_chunks::<16>()
        .0
        .iter()
        .any(|block| dxt5_block_alphas(block).any(|alpha| alpha < 255))
}

/// Whether every texel of the DXT5 blocks in `data` is completely transparent.
pub fn dxt5_all_transparent(data: &[u8]) -> bool {
    let blocks = data.as_chunks::<16>().0;
    !blocks.is_empty()
        && blocks
            .iter()
            .all(|block| dxt5_block_alphas(block).all(|alpha| alpha == 0))
}

/// Whether any DXT1 block in `data` uses its transparent texel: a block
/// whose first colour is not above its second has three colours and
/// transparent black, and a texel indexing 3 picks the latter. The games
/// draw DXT1 as RGB, so such a texel is opaque black, which the GPU's BC1
/// would sample as transparent instead.
pub fn has_holes(data: &[u8]) -> bool {
    data.as_chunks::<8>().0.iter().any(|block| {
        let c0 = u16::from_le_bytes([block[0], block[1]]);
        let c1 = u16::from_le_bytes([block[2], block[3]]);
        let indices = u32::from_le_bytes([block[4], block[5], block[6], block[7]]);
        // Both bits of some 2-bit index set: index 3.
        c0 <= c1 && indices & (indices >> 1) & 0x5555_5555 != 0
    })
}

/// The values of one BC5 channel's 8 bytes, each from 0 to 255 and not
/// rounded.
fn bc5_channel(block: &[u8]) -> [f32; 16] {
    let (a, b) = (f32::from(block[0]), f32::from(block[1]));
    let mut values = [a, b, 0.0, 0.0, 0.0, 0.0, 0.0, 255.0];
    if block[0] > block[1] {
        for i in 1..7u8 {
            values[usize::from(i) + 1] = (f32::from(7 - i) * a + f32::from(i) * b) / 7.0;
        }
    } else {
        for i in 1..5u8 {
            values[usize::from(i) + 1] = (f32::from(5 - i) * a + f32::from(i) * b) / 5.0;
        }
    }
    let bits = (block[2..8].iter().enumerate())
        .fold(0u64, |acc, (i, &byte)| acc | (u64::from(byte) << (8 * i)));
    std::array::from_fn(|i| values[((bits >> (3 * i)) & 7) as usize])
}

/// Decodes a level of 16-byte blocks with `decode`, which turns one block into
/// 16 RGBA texels. A large level is split over several threads. `None` when
/// `data` is too short.
fn decode_blocks(
    data: &[u8],
    width: usize,
    height: usize,
    decode: impl Fn(&[u8; 16]) -> [u8; 64] + Copy + Send,
) -> Option<Vec<u8>> {
    let (across, down) = (width.div_ceil(4), height.div_ceil(4));
    let blocks = data.as_chunks::<16>().0.get(..across * down)?;
    let mut out = vec![0u8; width * height * 4];
    if out.is_empty() {
        return Some(out);
    }
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get().min(8));
    let rows_each = down.div_ceil(threads).max(64);
    let row = width * 4;
    let work = move |out: &mut [u8], blocks: &[[u8; 16]]| {
        for (lines, blocks) in out.chunks_mut(row * 4).zip(blocks.chunks(across)) {
            for (bx, block) in blocks.iter().enumerate() {
                let texels = decode(block);
                let wide = (row - bx * 16).min(16);
                for (y, line) in lines.chunks_mut(row).enumerate() {
                    line[bx * 16..bx * 16 + wide].copy_from_slice(&texels[y * 16..y * 16 + wide]);
                }
            }
        }
    };
    std::thread::scope(|scope| {
        for (out, blocks) in out
            .chunks_mut(row * 4 * rows_each)
            .zip(blocks.chunks(across * rows_each))
        {
            scope.spawn(move || work(out, blocks));
        }
    });
    Some(out)
}

/// Decodes BC5 blocks of a normal map into RGBA8. Red and green are stored.
/// Blue is the third part of a normal of length 1, as the shader works it out
/// (`stored_normal` in `odyssey_helpers.wesl`), and it always points out of the
/// surface. Alpha is 0, as the shader has it: a BC5 normal map holds no mask.
pub fn decode_bc5(data: &[u8], width: usize, height: usize) -> Option<Vec<u8>> {
    decode_blocks(data, width, height, bc5_block)
}

/// One BC5 block as 16 RGBA texels (`decode_bc5`).
fn bc5_block(block: &[u8; 16]) -> [u8; 64] {
    let (red, green) = (bc5_channel(&block[..8]), bc5_channel(&block[8..]));
    let mut texels = [0u8; 64];
    let normals = red.into_iter().zip(green);
    for (texel, (r, g)) in texels.as_chunks_mut::<4>().0.iter_mut().zip(normals) {
        let (x, y) = (r / 127.5 - 1.0, g / 127.5 - 1.0);
        let z = crate::fmax(1.0 - x * x - y * y, 0.0).sqrt();
        *texel = [r, g, (z + 1.0) * 127.5, 0.0].map(|value| value.round() as u8);
    }
    texels
}

/// Decodes BC7 blocks into RGBA8.
pub fn decode_bc7(data: &[u8], width: usize, height: usize) -> Option<Vec<u8>> {
    decode_blocks(data, width, height, bc7_block)
}

/// One BC7 block as 16 RGBA texels.
pub fn bc7_block(block: &[u8; 16]) -> [u8; 64] {
    let mut texels = [0u8; 64];
    bcdec_rs::bc7(block, &mut texels, 16);
    texels
}

/// Whether a BC7 block is one of the modes 0 to 3, which have no alpha: every
/// texel is opaque. The mode is the place of the lowest bit that is set.
fn bc7_opaque_mode(block: &[u8; 16]) -> bool {
    block[0] & 0x0f != 0
}

/// The alphas of a block's 16 texels.
fn bc7_alphas(block: &[u8; 16]) -> [u8; 16] {
    if bc7_opaque_mode(block) {
        return [255; 16];
    }
    let texels = bc7_block(block);
    std::array::from_fn(|i| texels[i * 4 + 3])
}

/// Whether `holds` is true of every block in `data`. A large level is split
/// over several threads. They all stop soon after the first block that fails.
fn every_block(data: &[u8], holds: impl Fn(&[u8; 16]) -> bool + Sync) -> bool {
    let blocks = data.as_chunks::<16>().0;
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get().min(8));
    let failed = AtomicBool::new(false);
    let check = |part: &[[u8; 16]]| {
        for some in part.chunks(256) {
            if failed.load(Ordering::Relaxed) {
                return;
            }
            if !some.iter().all(&holds) {
                failed.store(true, Ordering::Relaxed);
            }
        }
    };
    if blocks.len() < 16_384 || threads < 2 {
        check(blocks);
    } else {
        std::thread::scope(|scope| {
            for part in blocks.chunks(blocks.len().div_ceil(threads)) {
                scope.spawn(|| check(part));
            }
        });
    }
    !failed.into_inner()
}

/// Whether any texel of the BC7 blocks in `data` is less than opaque.
pub fn bc7_see_through(data: &[u8]) -> bool {
    !every_block(data, |block| bc7_alphas(block) == [255; 16])
}

/// Whether every texel of the BC7 blocks in `data` is completely transparent.
pub fn bc7_all_transparent(data: &[u8]) -> bool {
    data.len() >= 16 && every_block(data, |block| bc7_alphas(block) == [0; 16])
}

/// Whether the blue of every texel of the BC7 blocks in `data` is 0.
pub fn bc7_without_blue(data: &[u8]) -> bool {
    every_block(data, |block| {
        bc7_block(block)
            .as_chunks::<4>()
            .0
            .iter()
            .all(|t| t[2] == 0)
    })
}

/// How many texels of a BC7 level have each alpha.
pub fn bc7_alpha_histogram(data: &[u8], width: usize, height: usize) -> Option<[usize; 256]> {
    let (across, down) = (width.div_ceil(4), height.div_ceil(4));
    let blocks = data.as_chunks::<16>().0.get(..across * down)?;
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get().min(8));
    let rows_each = down.div_ceil(threads).max(64);
    let count = |part: usize, blocks: &[[u8; 16]]| {
        let mut histogram = [0usize; 256];
        for (at, block) in blocks.iter().enumerate() {
            let (bx, by) = (at % across, part * rows_each + at / across);
            let (wide, high) = ((width - bx * 4).min(4), (height - by * 4).min(4));
            let alphas = bc7_alphas(block);
            for y in 0..high {
                for x in 0..wide {
                    histogram[usize::from(alphas[y * 4 + x])] += 1;
                }
            }
        }
        histogram
    };
    let mut total = [0usize; 256];
    std::thread::scope(|scope| {
        let parts: Vec<_> = (blocks.chunks((across * rows_each).max(1)).enumerate())
            .map(|(part, blocks)| scope.spawn(move || count(part, blocks)))
            .collect();
        for part in parts {
            let part = part.join().expect("counting alphas does not panic");
            total.iter_mut().zip(part).for_each(|(sum, n)| *sum += n);
        }
    });
    Some(total)
}
