//! The live wave field (`water_waves.wesl`, `kjk_game::water_field::WATER_WAVES`).
//!
//! An area's sea (`water_files::Sea`) gives a JONSWAP spectrum of wind
//! waves (Hasselmann and others, 1973), with the TMA factor that damps it
//! in water of the sea's depth (Bouws and others, 1985) and a directional
//! spread of `cos^2s` around the wind (Mitsuyasu, 1975). Its modes are cut
//! into three bands, each a tile of 256 by 256 waves of its own size, so
//! long and short waves are held at their own scales and each mode is held
//! once. Each mode moves by the dispersion of water waves at the sea's
//! depth, so long and short waves travel at their own speeds.
//!
//! WGSL has no 64-bit floats, so each mode's angular frequency is rounded to
//! a whole number of turns in the game's shader clock, which wraps every
//! hour. The phases then never drift and the waves have no jump when the
//! clock wraps. The starting spectrum is made once per area on the
//! processor, and each frame the graphics card moves it and runs the
//! inverse FFT (`water_waves.wesl`).

use std::sync::Arc;

use bevy::math::Vec2;

use kjk_game::water_field::{WAVE_BANDS, WAVE_SIZE};
use kjk_game::water_files::Sea;

/// The side of each band's tile, in metres. Their ratios are not whole, so
/// the bands' repeats never line up.
pub const TILES_M: [f32; WAVE_BANDS] = [97.0, 23.3, 6.1];
/// The wave number at which each band hands over to the next, in rad/m.
const CUTS: [f32; WAVE_BANDS - 1] = [1.62, 6.18];
/// The period in seconds after which the shader's clock wraps (Bevy's
/// `Time::elapsed_secs_wrapped`, one hour).
pub const CLOCK_WRAP_S: f32 = 3600.0;
const G: f32 = 9.81;

/// A sea's starting spectrum, per band and texel, as the shader reads it.
#[derive(Clone)]
pub struct Spectrum {
    /// `h0(k)` in xy and `conj(h0(-k))` in zw.
    pub start: Vec<[f32; 4]>,
    /// `kx`, `kz`, the angular frequency and `1/|k|`.
    pub numbers: Vec<[f32; 4]>,
    /// How choppy the surface's displacement is, for the foam.
    pub chop: f32,
}

/// The JONSWAP spectrum's energy at angular frequency `omega`, in m²·s, for
/// wind `u` m/s blowing over `fetch` m.
fn jonswap(omega: f32, u: f32, fetch: f32) -> f32 {
    let u = u.max(0.5);
    let x = (G * fetch / (u * u)).max(1.0);
    let alpha = 0.076 * x.powf(-0.22);
    let peak = 22.0 * (G * G / (u * fetch)).powf(1.0 / 3.0);
    let sigma = if omega <= peak { 0.07 } else { 0.09 };
    let r = (-((omega - peak).powi(2)) / (2.0 * sigma * sigma * peak * peak)).exp();
    alpha * G * G / omega.powi(5) * (-1.25 * (peak / omega).powi(4)).exp() * 3.3f32.powf(r)
}

/// The TMA factor of water `depth` m deep at angular frequency `omega`.
fn tma(omega: f32, depth: f32) -> f32 {
    let w = omega * (depth / G).sqrt();
    if w <= 1.0 {
        0.5 * w * w
    } else if w < 2.0 {
        1.0 - 0.5 * (2.0 - w).powi(2)
    } else {
        1.0
    }
}

/// A small, fixed random number generator, so a sea always looks the same.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> f32 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        ((self.0 >> 40) as f32 + 0.5) / (1u64 << 24) as f32
    }

    /// A normal number, by Box and Muller.
    fn gauss(&mut self) -> f32 {
        let a = self.next();
        let b = self.next();
        (-2.0 * a.ln()).sqrt() * (std::f32::consts::TAU * b).cos()
    }
}

/// The starting spectrum of `sea`.
pub fn spectrum(sea: &Sea) -> Arc<Spectrum> {
    let n = WAVE_SIZE as usize;
    // The waves run along the field's +x. The shader turns them to the
    // sea's one direction, the swell's (`WaterParams::wind`), so the wind
    // waves, the swell and the surf all run the same way. The wave pass
    // moves each wave against its wave number (its phase is k x + w t), so
    // the spectrum's wind points along -x. Measured on Manaan, a wind along
    // +x had sent the waves the other way.
    let wind = Vec2::NEG_X;
    let fetch = sea.fetch_km.max(0.1) * 1000.0;
    let depth = sea.depth_m.max(0.5);
    let s = sea.spread.max(0.5);
    // The spread's normalising factor, summed over a turn.
    let norm = {
        let steps = 720;
        let sum: f32 = (0..steps)
            .map(|i| {
                let a =
                    (i as f32 + 0.5) / steps as f32 * std::f32::consts::TAU - std::f32::consts::PI;
                (a * 0.5).cos().abs().powf(2.0 * s)
            })
            .sum();
        1.0 / (sum * std::f32::consts::TAU / steps as f32)
    };
    let step_omega = std::f32::consts::TAU / CLOCK_WRAP_S;
    let mut rng = Rng(0x5EA_5EA_5EA);
    let mut start = vec![[0.0f32; 4]; WAVE_BANDS * n * n];
    let mut numbers = vec![[0.0f32; 4]; WAVE_BANDS * n * n];
    let mut amplitude = vec![[0.0f32; 2]; n * n];
    for band in 0..WAVE_BANDS {
        let tile = TILES_M[band];
        let dk = std::f32::consts::TAU / tile;
        let lo = if band == 0 { 0.0 } else { CUTS[band - 1] };
        let hi = if band + 1 == WAVE_BANDS {
            f32::MAX
        } else {
            CUTS[band]
        };
        for z in 0..n {
            for x in 0..n {
                let ix = if x < n / 2 {
                    x as i32
                } else {
                    x as i32 - n as i32
                };
                let iz = if z < n / 2 {
                    z as i32
                } else {
                    z as i32 - n as i32
                };
                let k = Vec2::new(ix as f32, iz as f32) * dk;
                let len = k.length();
                let cell = z * n + x;
                let g1 = rng.gauss();
                let g2 = rng.gauss();
                if len < 1e-6 || len < lo || len >= hi {
                    amplitude[cell] = [0.0, 0.0];
                    numbers[band * n * n + cell] = [k.x, k.y, 0.0, 0.0];
                    continue;
                }
                let omega_raw = (G * len * (len * depth).tanh()).sqrt();
                // d(omega)/dk of the dispersion at this depth.
                let t = (len * depth).tanh();
                let domega = G * (t + len * depth * (1.0 - t * t)) / (2.0 * omega_raw);
                let angle = k.y.atan2(k.x) - wind.y.atan2(wind.x);
                let spread = norm * (angle * 0.5).cos().abs().powf(2.0 * s);
                let energy = jonswap(omega_raw, sea.wind_speed, fetch)
                    * tma(omega_raw, depth)
                    * spread
                    * domega
                    / len;
                let a =
                    (energy * dk * dk * 0.5).max(0.0).sqrt() * sea.wave_scale * sea.band_gain[band];
                amplitude[cell] = [
                    g1 * a * std::f32::consts::FRAC_1_SQRT_2,
                    g2 * a * std::f32::consts::FRAC_1_SQRT_2,
                ];
                let omega = (omega_raw * sea.wave_speed / step_omega).round() * step_omega;
                numbers[band * n * n + cell] = [k.x, k.y, omega, 1.0 / len];
            }
        }
        for z in 0..n {
            for x in 0..n {
                let cell = z * n + x;
                let mirror = ((n - z) % n) * n + (n - x) % n;
                let h = amplitude[cell];
                let m = amplitude[mirror];
                start[band * n * n + cell] = [h[0], h[1], m[0], -m[1]];
            }
        }
    }
    // Choppier for a stronger wind, as the crests sharpen.
    let chop = (0.6 + 0.06 * sea.wind_speed).clamp(0.6, 1.6);
    Arc::new(Spectrum {
        start,
        numbers,
        chop,
    })
}
