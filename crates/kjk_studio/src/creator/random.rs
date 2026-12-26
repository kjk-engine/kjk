//! Random faces. The same number always gives the same face.

use std::collections::BTreeSet;

use super::bank::Bank;
use super::file::Weights;

/// How wide the random values spread, and how far they may go.
const SPREAD: f32 = 0.35;
const LIMIT: f32 = 0.9;

/// A small random number generator (SplitMix64). It gives the same numbers on
/// every computer.
#[derive(Debug, Clone)]
pub(crate) struct Random(u64);

impl Random {
    pub(crate) fn new(seed: u64) -> Self {
        Self(seed)
    }

    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    /// A number from 0 up to 1.
    pub(crate) fn share(&mut self) -> f32 {
        (self.next() >> 40) as f32 / (1u64 << 24) as f32
    }

    /// A whole number from 0 up to `end`.
    pub(crate) fn number(&mut self, end: u64) -> u64 {
        self.next() % end.max(1)
    }

    /// A number from a normal distribution around 0 with the spread 1.
    pub(crate) fn normal(&mut self) -> f32 {
        let far = (1.0 - self.share()).ln();
        (-2.0 * far).sqrt() * (std::f32::consts::TAU * self.share()).cos()
    }
}

/// The random number of a slider. It depends on the seed and on the slider's
/// name, so a face keeps its nose when another group is locked or when the
/// bank gets more sliders.
fn of_slider(seed: u64, id: &str) -> Random {
    let hash = (id.bytes()).fold(0xcbf2_9ce4_8422_2325u64, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    });
    Random::new(seed.wrapping_mul(0x2545_f491_4f6c_dd1d) ^ hash)
}

/// Gives every slider of `tab` a random value. `strength` 1 is the normal
/// spread. The groups in `locked` keep their values.
pub(crate) fn face(
    bank: &Bank,
    tab: &str,
    seed: u64,
    strength: f32,
    locked: &BTreeSet<String>,
    values: &mut Weights,
) {
    for slider in &bank.sliders {
        if slider.tab != tab || locked.contains(&slider.group) {
            continue;
        }
        let drawn = (of_slider(seed, &slider.id).normal() * SPREAD * strength).clamp(-LIMIT, LIMIT);
        let value = slider.default
            + if drawn >= 0.0 {
                drawn * (slider.max - slider.default)
            } else {
                drawn * (slider.default - slider.min)
            };
        if value.abs() < 0.005 {
            values.remove(&slider.id);
        } else {
            // Two decimals are enough, and they keep files and repro lines
            // short.
            values.insert(slider.id.clone(), (value * 100.0).round() / 100.0);
        }
    }
}
