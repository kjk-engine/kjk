//! The sounds of engines that kjk makes itself.
//!
//! The games have few sounds of engines that can play without an end. So kjk works out a clip of
//! four seconds for each kind of engine. A clip has some tones and some noise. Each tone has a
//! whole number of waves in the clip, and the noise goes on at the start as it stops at the end, so
//! nobody hears where the clip begins again.

use std::f32::consts::TAU;

use audio::Clip;

/// Samples per second.
const RATE: u32 = 22_050;
const SECONDS: u32 = 4;
const SAMPLES: usize = (RATE * SECONDS) as usize;
/// The loudest sample of a clip.
const PEAK: f32 = 0.8;

/// An engine of kjk.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Engine {
    /// The name in records.
    pub name: &'static str,
    /// The tones, each in hertz and with its loudness.
    tones: &'static [(f32, f32)],
    /// The noise, each band with its lowest and its highest notes in hertz and its loudness.
    noise: &'static [(f32, f32, f32)],
    /// How often in a second the engine becomes louder and softer, and by which share.
    beat: (f32, f32),
}

/// A ship: a deep rumble with a hiss over it.
const ION: Engine = Engine {
    name: "ion",
    tones: &[(48.0, 0.3), (72.5, 0.2), (97.0, 0.16), (146.0, 0.08)],
    noise: &[(60.0, 320.0, 1.6), (500.0, 1_200.0, 0.35)],
    beat: (0.75, 0.15),
};

/// A vehicle that floats over the ground: a hum.
const REPULSOR: Engine = Engine {
    name: "repulsor",
    tones: &[
        (118.0, 0.3),
        (119.5, 0.2),
        (236.0, 0.16),
        (354.5, 0.1),
        (590.0, 0.04),
    ],
    noise: &[(300.0, 1_400.0, 0.3)],
    beat: (6.0, 0.12),
};

/// A vehicle on wheels or legs: a motor that knocks.
const MOTOR: Engine = Engine {
    name: "motor",
    tones: &[
        (31.0, 0.35),
        (62.0, 0.3),
        (93.0, 0.2),
        (124.0, 0.12),
        (186.0, 0.08),
    ],
    noise: &[(80.0, 700.0, 0.6)],
    beat: (31.0, 0.35),
};

pub(super) const ALL: [Engine; 3] = [ION, REPULSOR, MOTOR];

/// The engine of kjk with this name.
pub(super) fn named(name: &str) -> Option<Engine> {
    ALL.into_iter().find(|engine| engine.name == name)
}

/// The engine that a vehicle with the handling model `model` has when its record names none.
pub(super) fn usual(model: &str) -> &'static str {
    match model {
        "space" | "atmosphere" => ION.name,
        "hover" | "rail" => REPULSOR.name,
        _ => MOTOR.name,
    }
}

impl Engine {
    pub fn clip(&self) -> Clip {
        let samples = self.samples();
        Clip::from_stereo(RATE, samples.into_iter().map(|one| [one, one]).collect())
    }

    pub fn samples(&self) -> Vec<f32> {
        let mut mixed = vec![0.0; SAMPLES];
        for (hertz, loud) in self.tones {
            let step = TAU * whole(*hertz) / SAMPLES as f32;
            for (nth, sample) in mixed.iter_mut().enumerate() {
                *sample += (step * nth as f32).sin() * loud;
            }
        }
        for (nth, (low, high, loud)) in self.noise.iter().enumerate() {
            let noise = band(*low, *high, 0x9e37_79b9 ^ nth as u32);
            for (sample, noise) in mixed.iter_mut().zip(noise) {
                *sample += noise * loud;
            }
        }
        let (hertz, share) = self.beat;
        let step = TAU * whole(hertz) / SAMPLES as f32;
        for (nth, sample) in mixed.iter_mut().enumerate() {
            *sample *= 1.0 - share * (0.5 + 0.5 * (step * nth as f32).sin());
        }
        let most = (mixed.iter()).fold(f32::MIN_POSITIVE, |most, sample| most.max(sample.abs()));
        for sample in &mut mixed {
            *sample *= PEAK / most;
        }
        mixed
    }
}

/// The number of waves of a tone in the clip. It is a whole number.
fn whole(hertz: f32) -> f32 {
    (hertz * SECONDS as f32).round()
}

/// Noise with the notes from `low` to `high`, in hertz.
fn band(low: f32, high: f32, seed: u32) -> Vec<f32> {
    let mut state = seed | 1;
    let white: Vec<f32> = (0..SAMPLES)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            state as f32 / u32::MAX as f32 * 2.0 - 1.0
        })
        .collect();
    let share = |hertz: f32| 1.0 - (-TAU * hertz / RATE as f32).exp();
    let (fast, slow) = (share(high), share(low));
    let (mut over, mut under) = (0.0, 0.0);
    let mut noise = Vec::with_capacity(SAMPLES);
    // The first time round, the filters only come to where they are at the end of the clip.
    for round in 0..2 {
        for sample in &white {
            over += (sample - over) * fast;
            under += (sample - under) * slow;
            if round == 1 {
                noise.push(over - under);
            }
        }
    }
    noise
}
