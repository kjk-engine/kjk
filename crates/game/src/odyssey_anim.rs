//! Bevy transform adapter for [`session::odyssey_anim`] (PR 5.4).
//!
//! Re-exports the complete JA-optional Odyssey-native animation runtime and
//! provides direct Bevy [`Transforms`] capture/blend helpers for `cast.rs`.

use bevy::prelude::{Entity, Quat, Vec3};
use sim::SimId;
use sim::combat::saber::{Getup, SaberState};

use crate::acting::Bound;
use crate::cast::one_shot_weight;
use crate::scene::Animator;
use crate::transforms::Transforms;

pub use session::odyssey_anim::*;

/// Snapshots the outgoing bone transforms from live Bevy [`Transforms`] and
/// begins a 0.15 s cross-fade from `prev_mode` to `next_mode` at `now_ms`.
pub(crate) fn begin_actor_transition(
    runtime: &mut OdysseyAnimRuntime,
    id: SimId,
    prev_mode: AnimationRigMode,
    next_mode: AnimationRigMode,
    now_ms: f64,
    nodes: &[Entity],
    transforms: &impl Transforms,
) {
    let mut from_pose = Vec::with_capacity(nodes.len());
    for &entity in nodes {
        let (t, r) = transforms
            .read(entity)
            .map_or(([0.0; 3], QUAT_IDENTITY), |tr| {
                (
                    tr.translation.to_array(),
                    safe_normalize(tr.rotation.to_array()),
                )
            });
        from_pose.push((t, r));
    }
    let from = (body_of(nodes), from_pose);
    runtime.begin_actor_pose_transition(id, prev_mode, next_mode, now_ms, from);
}

/// An id for the body that has `nodes`. It is the id of the body's first node.
/// A body's nodes are spawned with it, so no other body has the same id.
fn body_of(nodes: &[Entity]) -> Option<u64> {
    nodes.first().map(|node| node.to_bits())
}

/// Applies an actor's active 0.15 s cross-fade onto live Bevy [`Transforms`].
///
/// The fade ends at once when the actor has another body than the one the fade
/// began on. This happens when the player loads a save made in the other combat
/// mode. Loading it starts a fade, and the character is then dressed in the
/// clothes from the save. The captured pose is a list by bone number, and the
/// new body's bones have other numbers. Its `headhook` would take the place of
/// another bone. No standing clip moves `headhook` back, so the head would float
/// over the body.
pub(crate) fn apply_cross_fade(
    runtime: &mut OdysseyAnimRuntime,
    id: SimId,
    nodes: &[Entity],
    now_ms: f64,
    transforms: &mut impl Transforms,
) {
    let Some(cf) = runtime.cross_fade_existing_mut(id) else {
        return;
    };
    if cf.finish_if_complete(now_ms) || cf.end_on_other_body(body_of(nodes)) {
        return;
    }
    let weight = cf.blend_weight(now_ms);
    let from_pose = cf.from_pose();
    if from_pose.is_empty() {
        return;
    }
    let count = nodes.len().min(from_pose.len());
    for i in 0..count {
        let (from_t, from_r) = from_pose[i];
        transforms.set(nodes[i], |tr| {
            let mut next = *tr;
            let to_t = if tr.translation.is_finite() {
                tr.translation.to_array()
            } else {
                from_t
            };
            let to_r = safe_normalize(tr.rotation.to_array());
            next.translation = Vec3::from_array(vec3_lerp(from_t, to_t, weight));
            next.rotation = Quat::from_array(quat_slerp(from_r, to_r, weight));
            next
        });
    }
}

/// A character that is knocked down in the Classic mode, and how long (s) it
/// still takes to get up: none while it lies and has not begun to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Fall {
    left_s: Option<f32>,
}

impl Fall {
    /// The fall of a character with `saber` at `ms`, if it is down.
    pub(crate) fn of(saber: &SaberState, ms: f64) -> Option<Fall> {
        saber.floored().then(|| Fall {
            left_s: (saber.getup != Getup::Down)
                .then(|| ((saber.hand_until as f64 - ms) / 1000.0).max(0.0) as f32),
        })
    }

    /// The clips of `bound` that show the fall (`knocked_down_clips`), the
    /// lowest first. Each comes with how far into it the character is (s) and
    /// how strongly it shows. They are timed back from the moment the
    /// character is up again. None for a body that has no clips of a fall.
    pub(crate) fn layers(self, bound: &Bound) -> Option<Vec<(&Animator, f32, f32)>> {
        let clip = |name: &str| {
            let mut clips = bound.iter().map(|(_, clip)| clip);
            clips.find(|clip| clip.name().eq_ignore_ascii_case(name))
        };
        let names = knocked_down_clips(|name| clip(name).is_some())?;
        let [pushed, drop, rise] = names.map(clip);
        let (pushed, drop, rise) = (pushed?, drop?, rise?);
        let lying = (drop, drop.length(), 1.0);
        let Some(left_s) = self.left_s else {
            return Some(vec![lying]);
        };
        let rising_s = rise.length() - left_s;
        let dropping_s = rising_s + drop.length();
        let moved = (pushed, dropping_s.rem_euclid(pushed.length()), 1.0);
        let weight = |clip: &Animator, seconds, ends| {
            one_shot_weight(clip.length(), clip.transition(), seconds, ends)
        };
        // The clip before shows under the next one only until that one is in.
        // The last one fades out over the clip the character stands in.
        Some(if rising_s >= 0.0 {
            let shown = weight(rise, rising_s, Some(rise.length()));
            let under = (rising_s < rise.transition()).then_some(lying);
            under.into_iter().chain([(rise, rising_s, shown)]).collect()
        } else if dropping_s >= 0.0 {
            vec![moved, (drop, dropping_s, weight(drop, dropping_s, None))]
        } else {
            vec![moved]
        })
    }
}
