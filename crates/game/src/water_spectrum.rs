//! Startup-generated tileable 2D Phillips ocean wave spectrum (`WATER_SPECTRUM`).
//!
//! Generates a deterministic `256×256` `Rgba8Unorm` seamless ocean field via 2D IFFT
//! once at startup (with full 9-level mipmap chain):
//! - `R`: encoded X slope (`dh/dx`, `0.5` = flat)
//! - `G`: encoded Z slope (`dh/dz`, `0.5` = flat)
//! - `B`: normalized wave elevation (`0..1`)
//! - `A`: crest curvature / pinch sharpness (`0..1`)

use std::f32::consts::PI;

use bevy::asset::{RenderAssetUsages, uuid_handle};
use bevy::image::{ImageAddressMode, ImageFilterMode, ImageSampler, ImageSamplerDescriptor};
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};

pub const WATER_SPECTRUM: Handle<Image> = uuid_handle!("7c4e9b21-3d8a-4f10-a6c2-5e8b1d9f3a04");

const N: usize = 256;
const PATCH_METRES: f32 = 32.0;

#[derive(Clone, Copy, Default)]
struct C32 {
    re: f32,
    im: f32,
}

impl C32 {
    #[inline]
    fn new(re: f32, im: f32) -> Self {
        Self { re, im }
    }
    #[inline]
    fn add(self, o: Self) -> Self {
        Self::new(self.re + o.re, self.im + o.im)
    }
    #[inline]
    fn sub(self, o: Self) -> Self {
        Self::new(self.re - o.re, self.im - o.im)
    }
    #[inline]
    fn mul(self, o: Self) -> Self {
        Self::new(
            self.re * o.re - self.im * o.im,
            self.re * o.im + self.im * o.re,
        )
    }
}

fn splitmix64(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

fn uniform_01(state: &mut u64) -> f32 {
    let bits = splitmix64(state) >> 40;
    ((bits as f32) + 0.5) / ((1u32 << 24) as f32)
}

fn fft_1d(buf: &mut [C32], inverse: bool) {
    let n = buf.len();
    let mut j = 0usize;
    for i in 1..n {
        let mut bit = n >> 1;
        while (j & bit) != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j ^= bit;
        if i < j {
            buf.swap(i, j);
        }
    }
    let sign = if inverse { 1.0f32 } else { -1.0f32 };
    let mut len = 2usize;
    while len <= n {
        let half = len >> 1;
        let ang = sign * 2.0 * PI / (len as f32);
        let wlen = C32::new(ang.cos(), ang.sin());
        for start in (0..n).step_by(len) {
            let mut w = C32::new(1.0, 0.0);
            for k in 0..half {
                let u = buf[start + k];
                let v = buf[start + k + half].mul(w);
                buf[start + k] = u.add(v);
                buf[start + k + half] = u.sub(v);
                w = w.mul(wlen);
            }
        }
        len <<= 1;
    }
    if inverse {
        let inv = 1.0 / (n as f32);
        for c in buf.iter_mut() {
            c.re *= inv;
            c.im *= inv;
        }
    }
}

fn fft_2d(grid: &mut [C32], inverse: bool) {
    let mut scratch = vec![C32::default(); N];
    for y in 0..N {
        let row = &mut grid[y * N..(y + 1) * N];
        fft_1d(row, inverse);
    }
    for x in 0..N {
        for y in 0..N {
            scratch[y] = grid[y * N + x];
        }
        fft_1d(&mut scratch, inverse);
        for y in 0..N {
            grid[y * N + x] = scratch[y];
        }
    }
}

fn wave_k(idx: usize) -> f32 {
    let signed = if idx < N / 2 {
        idx as f32
    } else {
        (idx as isize - N as isize) as f32
    };
    2.0 * PI * signed / PATCH_METRES
}

fn box_downsample(src: &[u8], width: usize, height: usize) -> (Vec<u8>, usize, usize) {
    let nw = (width / 2).max(1);
    let nh = (height / 2).max(1);
    let mut dst = vec![0u8; nw * nh * 4];
    for y in 0..nh {
        let y0 = (y * 2).min(height - 1);
        let y1 = (y * 2 + 1).min(height - 1);
        for x in 0..nw {
            let x0 = (x * 2).min(width - 1);
            let x1 = (x * 2 + 1).min(width - 1);
            let i00 = (y0 * width + x0) * 4;
            let i10 = (y0 * width + x1) * 4;
            let i01 = (y1 * width + x0) * 4;
            let i11 = (y1 * width + x1) * 4;
            let o = (y * nw + x) * 4;
            for c in 0..4 {
                let sum = u16::from(src[i00 + c])
                    + u16::from(src[i10 + c])
                    + u16::from(src[i01 + c])
                    + u16::from(src[i11 + c]);
                dst[o + c] = ((sum + 2) / 4) as u8;
            }
        }
    }
    (dst, nw, nh)
}

/// Builds the seamless `256×256` multi-scale ocean spectrum texture (`Rgba8Unorm`, 9 mips).
pub fn build_ocean_spectrum_image() -> Image {
    // 1. Seed pure-real Gaussian white noise -> forward FFT guarantees exact Hermitian symmetry.
    let mut seed = 0x517C_C1B7_2722_0A95u64;
    let mut spec = vec![C32::default(); N * N];
    for y in 0..N {
        for x in 0..N {
            let u1 = uniform_01(&mut seed).max(1e-6);
            let u2 = uniform_01(&mut seed);
            let g0 = (-2.0 * u1.ln()).sqrt() * (2.0 * PI * u2).cos();
            spec[y * N + x] = C32::new(g0, 0.0);
        }
    }
    fft_2d(&mut spec, false);

    // 2. Apply even Phillips spectrum P(k) and build two packed Hermitian-safe complex IFFT buffers:
    //    - slope_buf: IFFT -> (dh/dx, dh/dz)
    //    - elev_buf:  IFFT -> (height, crest_sharpness)
    let wind_dir = Vec2::new(0.84, 0.54).normalize();
    let wind_speed = 11.5f32;
    let grav = 9.81f32;
    let l_max = wind_speed * wind_speed / grav;
    let l_small = 0.085f32;

    let mut slope_buf = vec![C32::default(); N * N];
    let mut elev_buf = vec![C32::default(); N * N];

    for ky_i in 0..N {
        let ky = wave_k(ky_i);
        for kx_i in 0..N {
            let kx = wave_k(kx_i);
            let k2 = kx * kx + ky * ky;
            if k2 < 1e-8 {
                continue;
            }
            let k_len = k2.sqrt();
            let k_dot_w = (kx * wind_dir.x + ky * wind_dir.y) / k_len;
            // Even function P(-k) == P(k) keeps Hermitian symmetry intact.
            let dir_factor = 0.24 + 0.76 * (k_dot_w * k_dot_w);
            let damping = (-1.0 / (k2 * l_max * l_max) - k2 * l_small * l_small).exp();
            let ph_amp = (0.004 * damping * dir_factor / (k2 * k2)).sqrt();

            let h = spec[ky_i * N + kx_i];
            let hk = C32::new(h.re * ph_amp, h.im * ph_amp);

            // i*kx*H + i*(i*ky*H) = (-ky*H.re - kx*H.im) + i*(kx*H.re - ky*H.im)
            slope_buf[ky_i * N + kx_i] =
                C32::new(-ky * hk.re - kx * hk.im, kx * hk.re - ky * hk.im);
            // H + i*(-k_len*H) = (H.re + k_len*H.im) + i*(H.im - k_len*H.re)
            elev_buf[ky_i * N + kx_i] = C32::new(hk.re + k_len * hk.im, hk.im - k_len * hk.re);
        }
    }

    fft_2d(&mut slope_buf, true);
    fft_2d(&mut elev_buf, true);

    // 3. Normalize statistics smoothly into [0..255].
    let count = (N * N) as f32;
    let mut s_sq = 0.0f32;
    let mut h_mean = 0.0f32;
    let mut c_mean = 0.0f32;
    for i in 0..(N * N) {
        s_sq += slope_buf[i].re * slope_buf[i].re + slope_buf[i].im * slope_buf[i].im;
        h_mean += elev_buf[i].re;
        c_mean += elev_buf[i].im;
    }
    h_mean /= count;
    c_mean /= count;
    let slope_rms = (s_sq / (2.0 * count)).sqrt().max(1e-5);
    let slope_scale = slope_rms * 2.6;

    let mut h_var = 0.0f32;
    let mut c_var = 0.0f32;
    for e in &elev_buf {
        let dh = e.re - h_mean;
        let dc = e.im - c_mean;
        h_var += dh * dh;
        c_var += dc * dc;
    }
    let h_std = (h_var / count).sqrt().max(1e-5);
    let c_std = (c_var / count).sqrt().max(1e-5);

    let mut mip0 = vec![0u8; N * N * 4];
    for i in 0..(N * N) {
        let sx = (slope_buf[i].re / slope_scale).clamp(-1.0, 1.0) * 0.5 + 0.5;
        let sz = (slope_buf[i].im / slope_scale).clamp(-1.0, 1.0) * 0.5 + 0.5;
        let h_norm = ((elev_buf[i].re - h_mean) / (h_std * 4.4) + 0.5).clamp(0.0, 1.0);
        let c_norm = ((elev_buf[i].im - c_mean) / (c_std * 4.0) + 0.5).clamp(0.0, 1.0);
        let o = i * 4;
        mip0[o] = (sx * 255.0).round() as u8;
        mip0[o + 1] = (sz * 255.0).round() as u8;
        mip0[o + 2] = (h_norm * 255.0).round() as u8;
        mip0[o + 3] = (c_norm * 255.0).round() as u8;
    }

    // 4. Build full 9-level mipmap chain (256 -> 128 -> ... -> 1).
    let mut all_mips = Vec::with_capacity(N * N * 4 * 4 / 3 + 16);
    let mut cur = mip0;
    let (mut cw, mut ch) = (N, N);
    let mut mip_count = 0u32;
    loop {
        all_mips.extend_from_slice(&cur);
        mip_count += 1;
        if cw == 1 && ch == 1 {
            break;
        }
        let (next, nw, nh) = box_downsample(&cur, cw, ch);
        cur = next;
        cw = nw;
        ch = nh;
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
    image.data = Some(all_mips);
    image.texture_descriptor.mip_level_count = mip_count;
    image.sampler = spectrum_sampler();
    image
}

fn spectrum_sampler() -> ImageSampler {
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

/// Loads the deterministic `WATER_SPECTRUM` mip chain from `store` when
/// cached, or builds and caches it on first run.
pub fn load_or_build_ocean_spectrum_image() -> Image {
    let expected_bytes: usize = (0..9).map(|m| (N >> m) * (N >> m) * 4).sum();
    let store = store::Store::open();
    let key = store::Key::of("water-spectrum-256-v1", &[]);
    if let Some(store) = &store
        && let Some(bytes) = store.get("cache/water-textures-v1", &key)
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
        image.texture_descriptor.mip_level_count = 9;
        image.sampler = spectrum_sampler();
        return image;
    }
    let image = build_ocean_spectrum_image();
    if let (Some(store), Some(data)) = (&store, image.data.as_deref()) {
        let _ = store.put("cache/water-textures-v1", &key, data);
    }
    image
}

#[cfg(feature = "probes")]
pub fn probes() -> sim::probe::Checks {
    let img = build_ocean_spectrum_image();
    let expected_bytes: usize = (0..9).map(|m| (256usize >> m) * (256usize >> m) * 4).sum();
    let data = img.data.as_deref().unwrap_or(&[]);
    let dims_ok = img.texture_descriptor.size.width == 256
        && img.texture_descriptor.size.height == 256
        && img.texture_descriptor.mip_level_count == 9
        && data.len() == expected_bytes;
    let mut spread_ok = false;
    let mut wrap_ok = false;
    let mut detail = String::new();
    if data.len() >= 256 * 256 * 4 {
        let mip0 = &data[..256 * 256 * 4];
        let (mut min_sx, mut max_sx) = (u8::MAX, u8::MIN);
        let (mut min_h, mut max_h) = (u8::MAX, u8::MIN);
        for px in mip0.as_chunks::<4>().0 {
            min_sx = min_sx.min(px[0]);
            max_sx = max_sx.max(px[0]);
            min_h = min_h.min(px[2]);
            max_h = max_h.max(px[2]);
        }
        spread_ok = min_sx < 75 && max_sx > 180 && min_h < 70 && max_h > 185;
        let mut edge_diff = 0u32;
        for y in 0..256 {
            let a = mip0[(y * 256) * 4 + 2];
            let b = mip0[(y * 256 + 255) * 4 + 2];
            edge_diff += u32::from(a.abs_diff(b));
        }
        let avg_edge = edge_diff as f32 / 256.0;
        wrap_ok = avg_edge < 16.0;
        detail = format!("sx={min_sx}..{max_sx}, h={min_h}..{max_h}, edge={avg_edge:.2}");
    }
    vec![(
        "water ocean spectrum image builds clean tileable mips",
        sim::probe::check(dims_ok && spread_ok && wrap_ok, detail),
    )]
}
