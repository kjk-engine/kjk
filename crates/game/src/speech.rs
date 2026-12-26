//! Opt-in presentation for heads built around the human 16-frame talk clip.
//! No feedback integrator: seeking, replaying or dropping a frame samples
//! exactly the same motion at a given line time.
use std::sync::{Arc, OnceLock};

use asset_odyssey::{anim::AnimationIr, face::FaceFile, model::ModelIr};
use bevy::prelude::*;
use fmt_odyssey::lip::{Lip, SHAPES};

use crate::transforms::Transforms;

const N: usize = SHAPES as usize;

/// Shares the bank's decoded samples. Analyse only voices that actually
/// meet an opted-in rig, including a voice already cached by a previous line.
pub(crate) struct Voice {
    pub name: String,
    clip: audio::Clip,
    envelope: OnceLock<Envelope>,
}

impl Voice {
    pub fn new(name: String, clip: &audio::Clip) -> Self {
        Self {
            name,
            clip: clip.clone(),
            envelope: OnceLock::new(),
        }
    }

    pub fn envelope(&self) -> &Envelope {
        self.envelope.get_or_init(|| Envelope::new(&self.clip))
    }
}

/// Decodes a KOTOR `.wav` byte buffer into a speech amplitude envelope.
pub fn envelope_from_kotor_wav(bytes: &[u8]) -> Option<Envelope> {
    let clip = audio::Clip::kotor(bytes).ok()?;
    Some(Envelope::new(&clip))
}

pub struct Envelope(Vec<f32>);

impl Envelope {
    pub fn new(clip: &audio::Clip) -> Self {
        let mut bins = clip.rms_10ms();
        // Compare with a loud syllable, ignoring isolated sample peaks.
        let mut sorted = bins.clone();
        let rank = sorted.len() * 95 / 100;
        let reference = if sorted.is_empty() {
            1.0
        } else {
            (*sorted.select_nth_unstable_by(rank, f32::total_cmp).1).max(0.001)
        };
        for bin in &mut bins {
            *bin = ((*bin / reference - 0.015).max(0.0) * 1.1).sqrt().min(1.0);
        }
        Self(bins)
    }

    pub fn at(&self, seconds: f32) -> f32 {
        // Slight anticipation, with a broader tail on release. Smooth
        // between bins so the sampling frequency never becomes visible.
        let t = seconds * 100.0 - 0.5;
        let sample = |i: i32| self.0.get(i as usize).copied().unwrap_or(0.0);
        let mut sum = 0.0;
        let mut total = 0.0;
        for offset in -7i32..=6 {
            let i = t.floor() as i32 + offset;
            let w = (1.0 - (offset as f32 / 8.0).powi(2)).powi(2);
            sum += w * sample(i).lerp(sample(i + 1), t - t.floor());
            total += w;
        }
        sum / total
    }
}

fn smooth(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Mixture of the authored shapes. The heavier jaw integrates a wider
/// interval than the lips. Blend across adjacent transitions even when
/// syllables arrive faster than one camera frame.
pub fn weights(lip: &Lip, at: f32, jaw: bool) -> [f32; N] {
    let mut result = [0.0; N];
    let step = if jaw { 0.029 } else { 0.017 };
    for (offset, weight) in [(-2., 0.07), (-1., 0.24), (0., 0.38), (1., 0.24), (2., 0.07)] {
        let (a, b, t) = lip.shapes_at(at + offset * step);
        let mix = smooth(t);
        let index = |s: u8| if s < SHAPES { s as usize } else { 0 };
        result[index(a)] += weight * (1.0 - mix);
        result[index(b)] += weight * mix;
    }
    // A closure has finite duration. Neither a neighbouring vowel nor
    // high volume can pry the lips apart on B/M/P.
    let next = lip.keys.partition_point(|&(time, _)| time <= at);
    let mut seal: f32 = 0.0;
    for &(time, shape) in &lip.keys[next.saturating_sub(1)..(next + 1).min(lip.keys.len())] {
        if shape == 11 {
            seal = seal.max(smooth((0.075 - (at - time).abs()) / 0.052));
        }
    }
    for w in &mut result {
        *w *= 1.0 - seal;
    }
    result[11] += seal;
    result
}

/// The loudness taken for a line without a voice.
const SPOKEN: f32 = 0.72;

/// How strongly speech shapes the mouth `seconds` into a line `length` long:
/// it comes in and lets go within a few hundredths of a second.
fn edge(seconds: f32, length: f32) -> f32 {
    smooth(seconds / 0.045) * smooth((length - seconds) / 0.065)
}

/// The mouth shapes of a head with a face file: how strong each control is
/// in each shape (docs/FACE.md). Such a head speaks with its controls, and
/// the bones of the `talk` clip stay where the body's clip has them.
#[derive(Debug, Clone)]
pub struct Visemes {
    file: Arc<FaceFile>,
    /// The controls that move the jaw.
    jaw: Vec<bool>,
}

impl Visemes {
    /// None when the file has no mouth shapes.
    pub fn new(file: &Arc<FaceFile>) -> Option<Visemes> {
        file.viseme(0)?;
        Some(Visemes {
            file: file.clone(),
            jaw: (file.controls.iter())
                .map(|name| name.starts_with("jaw_"))
                .collect(),
        })
    }

    /// Writes the strength of every control for `lip` at `seconds` to `out`,
    /// as loud as `voice` is then. Gives how far the lips are held shut for
    /// a B, M or P (0 to 1).
    pub fn controls(
        &self,
        lip: &Lip,
        seconds: f32,
        voice: Option<&Envelope>,
        out: &mut [f32],
    ) -> f32 {
        let t = seconds + 0.018;
        let jaw = weights(lip, t, true);
        let lips = weights(lip, t, false);
        let energy = voice.map_or(SPOKEN, |v| v.at(t));
        let edge = edge(seconds, lip.length);
        // As in `Rig::pose`, but 1 at the loudness `SPOKEN`, because the
        // file's shapes are how the mouth looks in ordinary speech.
        let opening = (0.25 + 0.78 * energy) / (0.25 + 0.78 * SPOKEN);
        let width = (0.64 + 0.36 * energy) / (0.64 + 0.36 * SPOKEN);
        out.fill(0.0);
        for shape in 0..N {
            let Some(row) = self.file.viseme(shape) else {
                break;
            };
            if jaw[shape] == 0.0 && lips[shape] == 0.0 {
                continue;
            }
            // Lips that must touch do so in a whisper too. F and V keep the
            // lower lip at the teeth.
            let (opening, width) = match shape {
                11 => (1.0, 1.0),
                8 => (opening.max(0.9), width.max(0.9)),
                _ => (opening, width),
            };
            let (jaw, lips) = (edge * jaw[shape] * opening, edge * lips[shape] * width);
            for ((out, weight), of_jaw) in out.iter_mut().zip(row).zip(&self.jaw) {
                *out += weight * if *of_jaw { jaw } else { lips };
            }
        }
        lips[11] * edge
    }
}

struct Muscle {
    node: Entity,
    origin: Vec3,
    rest: Quat,
    // Rest-relative position and axis-angle in the joint's local frame.
    poses: [(Vec3, Vec3); N],
    jaw: bool,
}

struct Nasolabial {
    node: Entity,
    origin: Vec3,
    rest: Quat,
    side: f32,
}

pub struct Rig {
    muscles: Vec<Muscle>,
    nasolabial: Vec<Nasolabial>,
}

impl Rig {
    pub fn bind(model: &ModelIr, nodes: &[Entity], clip: &AnimationIr) -> Option<Self> {
        let mut muscles = Vec::new();
        let mut nasolabial = Vec::new();
        for (i, node) in model.nodes.iter().enumerate() {
            let name = node.name.to_ascii_lowercase();
            let side = match name.as_str() {
                "f_lns_g" => -1.0,
                "f_rns_g" => 1.0,
                _ => continue,
            };
            if let Some(&entity) = nodes.get(i) {
                nasolabial.push(Nasolabial {
                    node: entity,
                    origin: Vec3::from_array(node.translation),
                    rest: Quat::from_array(node.rotation),
                    side,
                });
            }
        }
        for (i, track) in clip.bind(model).into_iter().enumerate() {
            let Some(track) = track else { continue };
            let node = &model.nodes[i];
            let name = node.name.to_ascii_lowercase();
            let jaw = name == "f_jaw_g";
            let side = match name.as_str() {
                "f_lmc_g" => -1.,
                "f_rmc_g" => 1.,
                "f_llm_g" | "f_rlm_g" | "f_um_g" | "f_tonguetip_g" | "f_jaw_g" => 0.,
                _ => continue,
            };
            let origin = Vec3::from_array(node.translation);
            let rest = Quat::from_array(node.rotation);
            let poses = std::array::from_fn(|s| {
                // Both endpoints are authored frames, hence N-1 intervals.
                if s == 0 || s == 11 {
                    return (Vec3::ZERO, Vec3::ZERO);
                }
                let time = clip.length * s as f32 / (N - 1) as f32;
                let (p, r) = clip.local(
                    Some(track),
                    (node.translation, node.rotation),
                    model.animation_scale,
                    time,
                );
                let mut offset = Vec3::from_array(p) - origin;
                let turn = rest.inverse() * Quat::from_array(r);
                let mut rotation = (if turn.w < 0.0 { -turn } else { turn }).to_scaled_axis();
                // The inherited R duplicates UW. Retain rounding without
                // stretching the cheeks into the full UW funnel. E and I
                // spread, while F/V bring the lower lip up to the incisors.
                if side != 0.0 {
                    let round = matches!(s, 4 | 5 | 7);
                    let gain = if round { 0.78 } else { 0.46 };
                    offset *= gain;
                    rotation *= gain;
                    let spread = match s {
                        1 => 2.6,
                        2 => 2.1,
                        3 => 1.7,
                        6 | 8 | 10 => 1.0,
                        _ => 0.,
                    };
                    offset.x += side * spread * 0.001;
                    offset.z += spread * 0.00055;
                } else if name == "f_um_g" {
                    offset.z += match s {
                        1 | 6 | 8 => 0.0016,
                        2 | 3 | 10 => 0.0009,
                        _ => 0.0,
                    };
                    if matches!(s, 4 | 5 | 7 | 13) {
                        offset.y += 0.002;
                    }
                } else if matches!(name.as_str(), "f_llm_g" | "f_rlm_g") && s == 8 {
                    offset.y -= 0.001;
                    offset.z += 0.002;
                } else if name == "f_tonguetip_g" {
                    // Keep the tongue behind the incisors on T/TH and L/N
                    // instead of protruding out between the lips.
                    offset *= 0.50;
                    rotation *= 0.50;
                    if offset.y > 0.0 {
                        offset.y = (offset.y - 0.0012).max(0.0);
                    }
                }
                (offset, rotation)
            });
            muscles.push(Muscle {
                node: *nodes.get(i)?,
                origin,
                rest,
                poses,
                jaw,
            });
        }
        (muscles.len() == 7).then_some(Self {
            muscles,
            nasolabial,
        })
    }

    pub fn rest(&self, transforms: &mut impl Transforms) {
        for cheek in &self.nasolabial {
            transforms.set(cheek.node, |now| Transform {
                translation: cheek.origin,
                rotation: cheek.rest,
                ..*now
            });
        }
    }

    pub fn pose(
        &self,
        lip: &Lip,
        seconds: f32,
        voice: Option<&Envelope>,
        transforms: &mut impl Transforms,
    ) {
        let t = seconds + 0.018;
        let jaw = weights(lip, t, true);
        let lips = weights(lip, t, false);
        let energy = voice.map_or(SPOKEN, |v| v.at(t));
        // Keep quiet consonants legible, allow pauses to settle and put
        // the strongest response on jaw excursion, not lip width.
        let edge = edge(seconds, lip.length);
        for muscle in &self.muscles {
            let mut delta = Vec3::ZERO;
            let mut turn = Vec3::ZERO;
            let mix = if muscle.jaw { &jaw } else { &lips };
            for (s, &weight) in mix.iter().enumerate() {
                if weight == 0.0 {
                    continue;
                }
                let articulation = if muscle.jaw {
                    let aperture = match s {
                        5 | 13 => 0.66,
                        4 | 9 | 10 | 12 => 0.78,
                        8 => 0.45,
                        _ => 0.95,
                    };
                    aperture * (0.25 + 0.78 * energy)
                } else {
                    0.64 + 0.36 * energy
                };
                let w = edge * weight * articulation;
                delta += muscle.poses[s].0 * w;
                turn += muscle.poses[s].1 * w;
            }
            transforms.set(muscle.node, |now| Transform {
                translation: muscle.origin + delta,
                rotation: muscle.rest * Quat::from_scaled_axis(turn),
                ..*now
            });
        }
        // Subtle mid-face nasolabial lift coupled to wide/open vowels and
        // stressed syllables so the upper cheeks stay alive during speech.
        let spread =
            lips[1] * 1.0 + lips[2] * 0.8 + lips[3] * 0.75 + lips[8] * 0.45 + lips[14] * 0.7;
        let lift = edge * spread * (0.35 + 0.65 * energy);
        for cheek in &self.nasolabial {
            let delta = Vec3::new(cheek.side * 0.00035 * lift, 0.0, 0.00075 * lift);
            transforms.set(cheek.node, |now| Transform {
                translation: cheek.origin + delta,
                rotation: cheek.rest,
                ..*now
            });
        }
    }
}
