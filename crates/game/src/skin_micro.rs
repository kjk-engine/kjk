//! Startup-generated tileable 2D procedural skin micro-relief texture (`SKIN_MICRO`).
//!
//! Generates a deterministic `512×512` `Rgba8Unorm` seamless skin micro-detail
//! map once at startup (with full 10-level LEADR mipmap chain, ~1.4 MB VRAM):
//! - `R`: tangent-space X slope (`dh/dx`, `0.5` = flat)
//! - `G`: tangent-space Y slope (`dh/dy`, `0.5` = flat)
//! - `B`: micro-cavity / pore ambient occlusion (`0.72..1.0`)
//! - `A`: LEADR / Toksvig slope variance (`E[sx^2 + sy^2] - |E[s]|^2`) for
//!        distance-stable roughness widening in `odyssey_skin.wesl`
//!
//! Two-scale periodic Voronoi sulci-cutis skin furrow network + oriented pore
//! pits with raised rims adapted from `azakhary/humanoit` `scripts/skin/micro.mjs`
//! (MIT License). Zero scanned assets or external binary data.

use bevy::asset::{RenderAssetUsages, uuid_handle};
use bevy::image::{ImageAddressMode, ImageFilterMode, ImageSampler, ImageSamplerDescriptor};
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};

pub const SKIN_MICRO: Handle<Image> = uuid_handle!("3f7c2a91-8b4d-4e52-91c7-6d2a0f5b8e13");

const N: usize = 512;
const MIPS: u32 = 10; // 512 -> 256 -> ... -> 1

#[inline]
fn hash2(ix: i32, iy: i32, seed: u32) -> (f32, f32) {
    let mut h1 = (ix as u32)
        .wrapping_mul(0x27d4_eb2d)
        .wrapping_add((iy as u32).wrapping_mul(0x1656_67b1))
        .wrapping_add(seed.wrapping_mul(0x9e37_79b9));
    h1 ^= h1 >> 15;
    h1 = h1.wrapping_mul(0x85eb_ca6b);
    h1 ^= h1 >> 13;
    h1 = h1.wrapping_mul(0xc2b2_ae35);
    h1 ^= h1 >> 16;

    let mut h2 = h1.wrapping_add(0x9e37_79b9);
    h2 ^= h2 >> 15;
    h2 = h2.wrapping_mul(0x85eb_ca6b);
    h2 ^= h2 >> 13;
    h2 = h2.wrapping_mul(0xc2b2_ae35);
    h2 ^= h2 >> 16;

    let rx = ((h1 >> 8) as f32) * (1.0 / 16_777_216.0);
    let ry = ((h2 >> 8) as f32) * (1.0 / 16_777_216.0);
    (rx, ry)
}

#[inline]
fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Periodic 2D Voronoi `f2 - f1` edge distance and nearest-site distance (`f1`).
fn periodic_voronoi(u: f32, v: f32, cells: i32, jitter: f32, seed: u32) -> (f32, f32) {
    let fx = u * cells as f32;
    let fy = v * cells as f32;
    let cx = fx.floor() as i32;
    let cy = fy.floor() as i32;

    let mut d1 = f32::MAX;
    let mut d2 = f32::MAX;
    let margin = 0.5 * (1.0 - jitter);

    for dy in -1..=1 {
        for dx in -1..=1 {
            let nx = (cx + dx).rem_euclid(cells);
            let ny = (cy + dy).rem_euclid(cells);
            let (rx, ry) = hash2(nx, ny, seed);
            let px = (cx + dx) as f32 + margin + rx * jitter;
            let py = (cy + dy) as f32 + margin + ry * jitter;
            let ex = px - fx;
            let ey = py - fy;
            let dist = (ex * ex + ey * ey).sqrt();
            if dist < d1 {
                d2 = d1;
                d1 = dist;
            } else if dist < d2 {
                d2 = dist;
            }
        }
    }
    (d2 - d1, d1)
}

/// Periodic pore height with gentle anisotropic elongation and subtle raised rim.
fn periodic_pores(u: f32, v: f32, cells: i32, seed: u32) -> f32 {
    let fx = u * cells as f32;
    let fy = v * cells as f32;
    let cx = fx.floor() as i32;
    let cy = fy.floor() as i32;

    let mut sum = 0.0_f32;
    for dy in -1..=1 {
        for dx in -1..=1 {
            let nx = (cx + dx).rem_euclid(cells);
            let ny = (cy + dy).rem_euclid(cells);
            let (rx, ry) = hash2(nx, ny, seed);
            let (r_size, r_keep) = hash2(nx, ny, seed ^ 0x51a7);
            // ~55% of cells carry a visible pore so distribution reads organic, not gridded.
            if r_keep > 0.55 {
                continue;
            }
            let px = (cx + dx) as f32 + 0.12 + rx * 0.76;
            let py = (cy + dy) as f32 + 0.12 + ry * 0.76;
            let ex = px - fx;
            let ey = (py - fy) * 1.18; // subtle vertical skin tension anisotropy
            let r2 = ex * ex + ey * ey;
            let radius = 0.14 + 0.10 * r_size;
            let r_pit2 = radius * radius;
            let r_rim2 = (radius * 2.1) * (radius * 2.1);
            if r2 < r_rim2 * 3.5 {
                let pit = (-r2 / r_pit2).exp();
                let rim = (-r2 / r_rim2).exp();
                sum += 0.24 * rim - 0.82 * pit;
            }
        }
    }
    sum
}

fn skin_sampler() -> ImageSampler {
    ImageSampler::Descriptor(ImageSamplerDescriptor {
        address_mode_u: ImageAddressMode::Repeat,
        address_mode_v: ImageAddressMode::Repeat,
        address_mode_w: ImageAddressMode::Repeat,
        mag_filter: ImageFilterMode::Linear,
        min_filter: ImageFilterMode::Linear,
        mipmap_filter: ImageFilterMode::Linear,
        anisotropy_clamp: 8,
        ..default()
    })
}

/// Builds the deterministic `512×512` tileable skin micro-relief image with
/// 10-level LEADR variance mip pyramid.
pub fn build_skin_micro_image() -> Image {
    let mut height = vec![0.0_f32; N * N];
    let inv_n = 1.0 / (N as f32);

    // Synthesize periodic height field: two-scale sulci-cutis furrows + pores.
    for y in 0..N {
        let v = (y as f32 + 0.5) * inv_n;
        for x in 0..N {
            let u = (x as f32 + 0.5) * inv_n;
            // Coarse primary sulci-cutis creases (Voronoi edge valleys).
            let (e_coarse, _) = periodic_voronoi(u, v, 18, 0.86, 101);
            let furrow_coarse = 1.0 - smoothstep(0.015, 0.14, e_coarse);

            // Fine secondary cross-hatched micro-creases.
            let (e_fine, _) = periodic_voronoi(u + 0.37, v + 0.19, 44, 0.88, 211);
            let furrow_fine = 1.0 - smoothstep(0.012, 0.13, e_fine);

            // Oriented pore pits with subtly raised rims.
            let pores = periodic_pores(u, v, 56, 307);

            // Subtle high-frequency epidermal grain so flat ridges aren't sterile.
            let (e_grain, _) = periodic_voronoi(u + 0.11, v + 0.63, 96, 0.90, 409);
            let grain = (0.5 - smoothstep(0.0, 0.35, e_grain)) * 0.08;

            let h = -0.34 * furrow_coarse - 0.18 * furrow_fine + 0.42 * pores + grain;
            height[y * N + x] = h;
        }
    }

    // Level 0 LEADR moments: (sx, sy, sx^2 + sy^2, cavity).
    // Normalize slopes so the 98th-percentile pore/furrow gradient reaches ~0.58,
    // giving crisp close-up micro-specular breakup while LEADR variance keeps
    // mid/far distances 100% shimmer-free.
    let mut raw_slopes: Vec<(f32, f32)> = Vec::with_capacity(N * N);
    let mut mags: Vec<f32> = Vec::with_capacity(N * N);
    for y in 0..N {
        let ym = (y + N - 1) % N;
        let yp = (y + 1) % N;
        for x in 0..N {
            let xm = (x + N - 1) % N;
            let xp = (x + 1) % N;
            let gx = (height[y * N + xp] - height[y * N + xm]) * 0.5;
            let gy = (height[yp * N + x] - height[ym * N + x]) * 0.5;
            raw_slopes.push((gx, gy));
            mags.push((gx * gx + gy * gy).sqrt());
        }
    }
    mags.sort_by(|a, b| a.total_cmp(b));
    let p98 = mags[(mags.len() * 98) / 100].max(1e-4);
    let slope_scale = 0.58 / p98;

    let mut level: Vec<[f32; 4]> = vec![[0.0; 4]; N * N];
    for i in 0..(N * N) {
        let (gx, gy) = raw_slopes[i];
        let sx = (gx * slope_scale).clamp(-1.0, 1.0);
        let sy = (gy * slope_scale).clamp(-1.0, 1.0);
        let s2 = sx * sx + sy * sy;
        let h = height[i];
        let cavity = (1.0 - (-h).max(0.0) * 0.48).clamp(0.68, 1.0);
        level[i] = [sx, sy, s2, cavity];
    }

    let expected_bytes: usize = (0..MIPS).map(|m| (N >> m) * (N >> m) * 4).sum();
    let mut data = Vec::with_capacity(expected_bytes);

    let mut cur_w = N;
    for mip in 0..MIPS {
        for &[sx, sy, s2, cavity] in &level {
            let var = if mip == 0 {
                0.0
            } else {
                (s2 - (sx * sx + sy * sy)).max(0.0)
            };
            let r = ((sx * 0.5 + 0.5).clamp(0.0, 1.0) * 255.0).round() as u8;
            let g = ((sy * 0.5 + 0.5).clamp(0.0, 1.0) * 255.0).round() as u8;
            let b = (cavity.clamp(0.0, 1.0) * 255.0).round() as u8;
            // Encode variance scaled by 1.5 so small sub-pixel pore variances
            // keep full 8-bit precision; shader divides by 1.5 on decode.
            let a = ((var * 1.5).clamp(0.0, 1.0) * 255.0).round() as u8;
            data.extend_from_slice(&[r, g, b, a]);
        }

        if cur_w == 1 {
            break;
        }
        let next_w = cur_w / 2;
        let mut next = vec![[0.0_f32; 4]; next_w * next_w];
        for y in 0..next_w {
            for x in 0..next_w {
                let p00 = level[(2 * y) * cur_w + (2 * x)];
                let p10 = level[(2 * y) * cur_w + (2 * x + 1)];
                let p01 = level[(2 * y + 1) * cur_w + (2 * x)];
                let p11 = level[(2 * y + 1) * cur_w + (2 * x + 1)];
                next[y * next_w + x] = [
                    0.25 * (p00[0] + p10[0] + p01[0] + p11[0]),
                    0.25 * (p00[1] + p10[1] + p01[1] + p11[1]),
                    0.25 * (p00[2] + p10[2] + p01[2] + p11[2]),
                    0.25 * (p00[3] + p10[3] + p01[3] + p11[3]),
                ];
            }
        }
        level = next;
        cur_w = next_w;
    }

    let size = Extent3d {
        width: N as u32,
        height: N as u32,
        depth_or_array_layers: 1,
    };
    let mut image = Image::new_uninit(
        size,
        TextureDimension::D2,
        TextureFormat::Rgba8Unorm,
        RenderAssetUsages::default(),
    );
    image.data = Some(data);
    image.texture_descriptor.mip_level_count = MIPS;
    image.sampler = skin_sampler();
    image
}

/// Loads the deterministic `SKIN_MICRO` mip chain from `store` when cached,
/// or builds and caches it on first run.
pub fn load_or_build_skin_micro_image() -> Image {
    let expected_bytes: usize = (0..MIPS).map(|m| (N >> m) * (N >> m) * 4).sum();
    let store = store::Store::open();
    let key = store::Key::of("skin-micro-512-v2", &[]);
    if let Some(store) = &store
        && let Some(bytes) = store.get("cache/skin-textures-v1", &key)
        && bytes.len() == expected_bytes
    {
        let size = Extent3d {
            width: N as u32,
            height: N as u32,
            depth_or_array_layers: 1,
        };
        let mut image = Image::new_uninit(
            size,
            TextureDimension::D2,
            TextureFormat::Rgba8Unorm,
            RenderAssetUsages::default(),
        );
        image.data = Some(bytes);
        image.texture_descriptor.mip_level_count = MIPS;
        image.sampler = skin_sampler();
        return image;
    }
    let image = build_skin_micro_image();
    if let (Some(store), Some(data)) = (&store, image.data.as_deref()) {
        let _ = store.put("cache/skin-textures-v1", &key, data);
    }
    image
}
