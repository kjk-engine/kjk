//! Startup-generated tileable 2D procedural skin micro-relief texture (`SKIN_MICRO`).
//!
//! Generates a deterministic `512×512` `Rgba8Unorm` seamless skin micro-detail
//! map once at startup (with full 10-level LEADR mipmap chain, ~1.4 MB VRAM):
//! - `R`: tangent-space X slope (`dh/dx`, `0.5` = flat)
//! - `G`: tangent-space Y slope (`dh/dy`, `0.5` = flat)
//! - `B`: gentle pore-center micro-cavity (`0.90..1.0`)
//! - `A`: LEADR / Toksvig slope variance (`E[sx^2 + sy^2] - |E[s]|^2`) for
//!   distance-stable roughness widening in `odyssey_skin.wesl`
//!
//! Synthesizes MetaHuman-style fine organic human skin micro-topography from
//! two-scale periodic organic pore pits (soft round/slightly-elliptical dimples
//! with subtle rims) layered over domain-warped multi-octave C² periodic
//! gradient FBM micro-undulation and epidermal micro-grain. Zero Voronoi crack
//! webs, zero scanned assets, and zero external binary data.

use bevy::asset::{RenderAssetUsages, uuid_handle};
use bevy::image::{ImageAddressMode, ImageFilterMode, ImageSampler, ImageSamplerDescriptor};
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};

pub const SKIN_MICRO: Handle<Image> = uuid_handle!("3f7c2a91-8b4d-4e52-91c7-6d2a0f5b8e13");

const N: usize = 512;
const MIPS: u32 = 10; // 512 -> 256 -> ... -> 1
const SKIN_MICRO_CACHE_KEY: &str = "skin-micro-512-v3";

// 16 evenly-spaced unit gradient vectors on the unit circle (22.5° intervals)
// for fast, isotropic, C²-smooth periodic 2D gradient noise.
const C22: f32 = 0.923_879_5;
const S22: f32 = 0.382_683_43;
const SQRT_HALF: f32 = std::f32::consts::FRAC_1_SQRT_2;
const GRADS: [(f32, f32); 16] = [
    (1.0, 0.0),
    (C22, S22),
    (SQRT_HALF, SQRT_HALF),
    (S22, C22),
    (0.0, 1.0),
    (-S22, C22),
    (-SQRT_HALF, SQRT_HALF),
    (-C22, S22),
    (-1.0, 0.0),
    (-C22, -S22),
    (-SQRT_HALF, -SQRT_HALF),
    (-S22, -C22),
    (0.0, -1.0),
    (S22, -C22),
    (SQRT_HALF, -SQRT_HALF),
    (C22, -S22),
];

#[inline]
fn hash_u32(ix: i32, iy: i32, seed: u32) -> u32 {
    let mut h = (ix as u32)
        .wrapping_mul(0x27d4_eb2d)
        .wrapping_add((iy as u32).wrapping_mul(0x1656_67b1))
        .wrapping_add(seed.wrapping_mul(0x9e37_79b9));
    h ^= h >> 15;
    h = h.wrapping_mul(0x85eb_ca6b);
    h ^= h >> 13;
    h = h.wrapping_mul(0xc2b2_ae35);
    h ^= h >> 16;
    h
}

#[inline]
pub(crate) fn hash2(ix: i32, iy: i32, seed: u32) -> (f32, f32) {
    let h1 = hash_u32(ix, iy, seed);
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
pub(crate) fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[inline]
fn quintic(t: f32) -> f32 {
    t * t * t * (t * (t * 6.0 - 15.0) + 10.0)
}

#[inline]
fn grad_dot(ix: i32, iy: i32, dx: f32, dy: f32, seed: u32) -> f32 {
    let (gx, gy) = GRADS[(hash_u32(ix, iy, seed) >> 28) as usize];
    gx * dx + gy * dy
}

/// Seamless C² periodic 2D gradient noise on `[0, 1)^2` with integer lattice
/// periods `(period_x, period_y)`. Output is zero-mean in roughly `[-0.71, 0.71]`.
pub(crate) fn periodic_grad_noise(u: f32, v: f32, period_x: i32, period_y: i32, seed: u32) -> f32 {
    let fx = u * period_x as f32;
    let fy = v * period_y as f32;
    let x0 = fx.floor() as i32;
    let y0 = fy.floor() as i32;
    let tx = fx - x0 as f32;
    let ty = fy - y0 as f32;

    let ix0 = x0.rem_euclid(period_x);
    let ix1 = (x0 + 1).rem_euclid(period_x);
    let iy0 = y0.rem_euclid(period_y);
    let iy1 = (y0 + 1).rem_euclid(period_y);

    let d00 = grad_dot(ix0, iy0, tx, ty, seed);
    let d10 = grad_dot(ix1, iy0, tx - 1.0, ty, seed);
    let d01 = grad_dot(ix0, iy1, tx, ty - 1.0, seed);
    let d11 = grad_dot(ix1, iy1, tx - 1.0, ty - 1.0, seed);

    let sx = quintic(tx);
    let sy = quintic(ty);
    let top = d00 + (d10 - d00) * sx;
    let bot = d01 + (d11 - d01) * sx;
    top + (bot - top) * sy
}

/// Periodic organic skin pores: round to gently elliptical soft pits with very
/// subtle raised rims and smooth compact support (zero hard cell borders).
fn periodic_pores(
    u: f32,
    v: f32,
    cells: i32,
    keep_prob: f32,
    min_radius: f32,
    radius_span: f32,
    seed: u32,
) -> f32 {
    let fx = u * cells as f32;
    let fy = v * cells as f32;
    let cx = fx.floor() as i32;
    let cy = fy.floor() as i32;

    let mut sum = 0.0_f32;
    for dy in -1..=1 {
        for dx in -1..=1 {
            let nx = (cx + dx).rem_euclid(cells);
            let ny = (cy + dy).rem_euclid(cells);
            let (r_size, r_keep) = hash2(nx, ny, seed ^ 0x51a7);
            if r_keep > keep_prob {
                continue;
            }
            let (rx, ry) = hash2(nx, ny, seed);
            let px = (cx + dx) as f32 + 0.14 + rx * 0.72;
            let py = (cy + dy) as f32 + 0.14 + ry * 0.72;
            let ex = px - fx;
            let ey = py - fy;
            let dist2 = ex * ex + ey * ey;
            if dist2 >= 1.0 {
                continue;
            }
            let radius = min_radius + radius_span * r_size;
            let r_pit2 = radius * radius;
            let r_rim2 = (radius * 1.9) * (radius * 1.9);
            if dist2 < r_rim2 * 4.5 {
                let (r_depth, r_angle) = hash2(nx, ny, seed ^ 0x9e37);
                let (sin_a, cos_a) = (r_angle * std::f32::consts::PI).sin_cos();
                let rx_e = ex * cos_a + ey * sin_a;
                let ry_e = (-ex * sin_a + ey * cos_a) * 1.14;
                let r2 = rx_e * rx_e + ry_e * ry_e;
                let pit = (-r2 / r_pit2).exp();
                let rim = (-r2 / r_rim2).exp();
                let depth = 0.62 + 0.38 * r_depth;
                let window = 1.0 - smoothstep(0.68, 1.0, dist2.sqrt());
                sum += depth * window * (0.14 * rim - 0.86 * pit);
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
    let mut pore_pit = vec![0.0_f32; N * N];
    let inv_n = 1.0 / (N as f32);

    // Synthesize periodic MetaHuman-style organic skin height field:
    // two-scale natural pore pits + smooth multi-octave periodic gradient FBM
    // undulation & dermal micro-grain (no Voronoi crack webs).
    for y in 0..N {
        let v = (y as f32 + 0.5) * inv_n;
        for x in 0..N {
            let u = (x as f32 + 0.5) * inv_n;

            // Primary and fine secondary organic skin pores.
            let pores_primary = periodic_pores(u, v, 42, 0.52, 0.13, 0.09, 307);
            let pores_fine = periodic_pores(u + 0.37, v + 0.19, 78, 0.46, 0.15, 0.08, 419);
            let pores = 0.58 * pores_primary + 0.34 * pores_fine;

            // Gentle periodic domain warp so dermal undulations flow organically.
            let wx = periodic_grad_noise(u, v, 10, 10, 503) * 0.016;
            let wy = periodic_grad_noise(u, v, 10, 10, 607) * 0.016;

            // Smooth multi-octave periodic gradient FBM: soft dermal micro-undulation,
            // gentle 45°-oriented dermal micro-creases (exact [0,1)^2 periodicity),
            // and fine epidermal micro-grain.
            let undul_broad = periodic_grad_noise(u + wx, v + wy, 14, 14, 701);
            let undul_mid = periodic_grad_noise(u + wx * 0.7, v + wy * 0.7, 28, 28, 809);
            let crease_a = periodic_grad_noise(u + v + wx, u - v + wy, 18, 32, 853);
            let crease_b = periodic_grad_noise(u - v - wx * 0.8, u + v + wy * 0.8, 22, 38, 887);
            let grain_fine = periodic_grad_noise(u, v, 64, 64, 907);
            let grain_micro = periodic_grad_noise(u + 0.13, v + 0.41, 118, 118, 1009);

            let fbm = 0.14 * undul_broad
                + 0.095 * undul_mid
                + 0.055 * crease_a
                + 0.045 * crease_b
                + 0.055 * grain_fine
                + 0.028 * grain_micro;

            let idx = y * N + x;
            height[idx] = pores + fbm;
            pore_pit[idx] = (-pores).max(0.0);
        }
    }

    // Level 0 LEADR moments: (sx, sy, sx^2 + sy^2, cavity).
    // Normalize slopes so the 98th-percentile pore/micro-grain gradient reaches ~0.42,
    // giving crisp, refined close-up micro-specular breakup without sparkling or
    // looking scaly while LEADR variance keeps mid/far distances shimmer-free.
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
    let slope_scale = 0.42 / p98;

    let mut level: Vec<[f32; 4]> = vec![[0.0; 4]; N * N];
    for i in 0..(N * N) {
        let (gx, gy) = raw_slopes[i];
        let sx = (gx * slope_scale).clamp(-1.0, 1.0);
        let sy = (gy * slope_scale).clamp(-1.0, 1.0);
        let s2 = sx * sx + sy * sy;
        // Subtle pore-center cavity only (`0.90..1.0`), leaving surrounding skin
        // at `1.0` so diffuse skin albedo is never darkened or muddied.
        let cavity = (1.0 - pore_pit[i] * 0.28).clamp(0.90, 1.0);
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
    let key = store::Key::of(SKIN_MICRO_CACHE_KEY, &[]);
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

#[cfg(feature = "probes")]
pub mod probes {
    use super::*;

    pub const CACHE_KEY: &str = SKIN_MICRO_CACHE_KEY;
    pub const SIZE: usize = N;
    pub const MIP_COUNT: u32 = MIPS;

    pub fn periodic_grad_noise(u: f32, v: f32, period_x: i32, period_y: i32, seed: u32) -> f32 {
        super::periodic_grad_noise(u, v, period_x, period_y, seed)
    }

    pub fn periodic_pores(
        u: f32,
        v: f32,
        cells: i32,
        keep_prob: f32,
        min_radius: f32,
        radius_span: f32,
        seed: u32,
    ) -> f32 {
        super::periodic_pores(u, v, cells, keep_prob, min_radius, radius_span, seed)
    }
}
