//! Plays a performance (`face_act::Take`) on the face of a head.

use std::sync::Arc;

use asset_odyssey::face::FaceFile;
use face_act::take::{Take, sample, sample_all};

use super::file::control_name;

/// How long (seconds) the face takes to let go of a take after its end.
const FALL_S: f32 = 0.5;

/// How long (seconds) a take that takes over from another one, or begins in
/// its middle, takes to have the whole face.
const RISE_S: f32 = 0.2;

/// What the lips do for a B, M or P besides meeting. They press only a little
/// and stay full, as those of filmed speakers do.
const SHUT_SHAPE: [(&str, f32); 1] = [("lip_pressor", 0.08)];
/// How far the upper lip lifts off the teeth for an F or V. The lower lip
/// rolls in as far as the head needs (`FaceFile::tuck`).
const TUCK_LIFTS: f32 = 0.28;

/// A take that a face plays.
#[derive(Debug, Clone)]
pub(super) struct Playing {
    pub take: Arc<Take>,
    /// The place of each control that moves in the face file, and its curve.
    curves: Vec<(usize, String)>,
    /// How far (seconds) it has come.
    pub at: f32,
    /// Where it began, if the face takes it up softly.
    from: Option<f32>,
    /// Where the face begins to let go of it.
    end: f32,
}

/// The controls of the file that `name` stands for. A name without its side
/// is the left and the right control, and one without its quarter is all of
/// them (`lip_funneler_l` is `lip_funneler_lb` and `lip_funneler_lt`).
fn places(file: &FaceFile, name: &str) -> Vec<usize> {
    let name = control_name(name);
    if let Some(place) = file.control_named(&name) {
        return vec![place];
    }
    let of = |ends: &[&str]| -> Vec<usize> {
        (ends.iter())
            .filter_map(|end| file.control_named(&format!("{name}{end}")))
            .collect()
    };
    let sides = of(&["_l", "_r", "_lb", "_lt", "_rb", "_rt"]);
    if sides.is_empty() {
        of(&["b", "t"])
    } else {
        sides
    }
}

impl Playing {
    /// `take` from `at` on. A `soft` one takes over from what the face shows.
    pub fn new(take: Arc<Take>, file: &FaceFile, at: f32, soft: bool) -> Playing {
        let mut curves = Vec::new();
        for name in take.controls.keys() {
            let places = places(file, name);
            if places.is_empty() {
                bevy::log::debug!("the take moves {name}, which this face does not have");
            }
            curves.extend(places.into_iter().map(|place| (place, name.clone())));
        }
        Playing {
            end: take.length(),
            take,
            curves,
            at,
            from: soft.then_some(at),
        }
    }

    /// Lets `seconds` pass. False once it is over.
    pub fn advance(&mut self, seconds: f32) -> bool {
        self.at += seconds;
        self.at < self.end + FALL_S
    }

    /// Lets go of it from here on.
    pub fn let_go(self) -> Playing {
        Playing {
            end: self.end.min(self.at),
            ..self
        }
    }

    /// How much of the face it has: all of it until its end.
    pub fn share(&self) -> f32 {
        let rise = (self.from).map_or(1.0, |from| super::smooth((self.at - from) / RISE_S));
        rise * (1.0 - super::smooth((self.at - self.end) / FALL_S))
    }

    /// Lays its controls over `weights`.
    pub fn mix(&self, weights: &mut [f32]) {
        let (share, at) = (self.share(), self.at * self.take.rate);
        for weight in weights.iter_mut() {
            *weight *= 1.0 - share;
        }
        for (place, name) in &self.curves {
            if let (Some(weight), Some(curve)) =
                (weights.get_mut(*place), self.take.controls.get(name))
            {
                *weight += sample(curve, at) * share;
            }
        }
    }

    /// How far the lips are held shut for a B, M or P, and how far the lower
    /// lip is held against the teeth for an F or V.
    pub fn held(&self) -> (f32, f32) {
        let (share, at) = (self.share(), self.at * self.take.rate);
        (
            sample(&self.take.seal, at) * share,
            sample(&self.take.tuck, at) * share,
        )
    }

    /// How far blinks close the eyes.
    pub fn lids(&self) -> f32 {
        sample(&self.take.lids, self.at * self.take.rate) * self.share()
    }

    /// The pose of the head, if it has one.
    pub fn head(&self) -> Option<[f32; 3]> {
        sample_all(&self.take.head, self.at * self.take.rate)
    }

    /// Where the eyes point, if it says so.
    pub fn gaze(&self) -> Option<[f32; 2]> {
        sample_all(&self.take.gaze, self.at * self.take.rate)
    }
}

/// How strong each control is while the lips are shut for a B, M or P, and
/// while the lower lip is at the teeth for an F or V. None for a control that
/// a held mouth leaves as it is.
#[derive(Debug, Clone)]
pub(super) struct Holds([Vec<Option<f32>>; 2]);

impl Holds {
    /// `concerns` tells the controls that open or shut the mouth, and `jaw`
    /// is the one that stays as it is although it opens it.
    pub fn new(file: &FaceFile, concerns: impl Fn(&str) -> bool, jaw: Option<usize>) -> Holds {
        let tuck = [
            ("lip_suck_lb", file.tuck.suck),
            ("lip_suck_rb", file.tuck.suck),
            ("upper_lip_raiser", TUCK_LIFTS),
        ];
        let shapes: [&[(&str, f32)]; 2] = [&SHUT_SHAPE, &tuck];
        Holds(shapes.map(|shape| {
            (file.controls.iter().enumerate())
                .map(|(at, name)| {
                    let whole = name.strip_suffix("_l").or(name.strip_suffix("_r"));
                    let told = (shape.iter())
                        .find(|(of, _)| of == name || Some(*of) == whole)
                        .map(|(_, to)| *to);
                    told.or((Some(at) != jaw && concerns(name)).then_some(0.0))
                })
                .collect()
        }))
    }

    /// Brings the mouth to these shapes as far as `held` says.
    pub fn hold(&self, held: (f32, f32), weights: &mut [f32]) {
        let [shut, tuck] = &self.0;
        for (weight, to) in weights.iter_mut().zip(shut) {
            *weight += to.map_or(0.0, |to| (to - *weight) * held.0);
        }
        for (weight, to) in weights.iter_mut().zip(tuck) {
            // An upper lip that a feeling lifts further stays there.
            let to = to.map(|to| if to > 0.0 { to.max(*weight) } else { to });
            *weight += to.map_or(0.0, |to| (to - *weight) * held.1);
        }
    }
}
