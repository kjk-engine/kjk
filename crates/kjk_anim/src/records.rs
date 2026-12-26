//! The records of animations, in the form that a mod writes them.

use std::collections::BTreeMap;

use record_types::{FromRecord, Shape, record};

/// The kind in the id of an animation's record (`my_mod:anim/grab`).
pub const ANIM: &str = "anim";

/// The kinds of records that this crate reads, each with its schema.
pub fn schemas() -> [(&'static str, Shape); 1] {
    [(ANIM, AnimRecord::shape())]
}

record! {
    /// An animation of a character. The movement stands in the record itself (`bones`), or it
    /// comes from a model (`model` and `clip`).
    pub struct AnimRecord {
        /// How long the movement is, in seconds. It is only for an animation with `bones`.
        length_s: Option<f32> = None,
        /// The animation starts again at its end. Without it the character stays in the last
        /// pose until the end of what it does.
        loops: bool = false,
        /// How long the character needs to go from its pose into the animation, and out of it
        /// again, in seconds. Without it the time is 0.25 seconds, or the time of the clip.
        fade_s: Option<f32> = None,
        /// The bones that move, by their names in the model of the character. The other bones
        /// keep the pose that they have.
        bones: BTreeMap<String, Vec<KeyRecord>> = BTreeMap::new(),
        /// The model that has the movement. It is a model of the game or of a mod.
        model: Option<String> = None,
        /// The name of the animation in the model.
        clip: Option<String> = None,
    }
}

record! {
    /// Where a bone is at one moment of an animation.
    pub struct KeyRecord {
        /// The moment, in seconds from the start.
        at_s: f32,
        /// How far the bone turns away from its rest pose, in degrees. The three numbers turn it
        /// around the axis that points to the right of the character, then around the one that
        /// points forward, then around the one that points up. The turns of the bones above it
        /// come on top.
        turn_deg: Option<[f32; 3]> = None,
        /// The direction from the joint of the bone to the next joint, such as from the elbow to
        /// the wrist: how far to the right of the character, forward and up. The turns of the
        /// bones above it make no difference. A bone has either `turn_deg` or `points`.
        points: Option<[f32; 3]> = None,
        /// How far the bone moves away from its rest pose, in metres: to the right, forward and
        /// up. Without it the key does not say anything about the place.
        move_m: Option<[f32; 3]> = None,
    }
}
