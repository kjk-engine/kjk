//! Bevy transform adapter for [`session::odyssey_anim`] (PR 5.4).
//!
//! Re-exports the complete JA-optional Odyssey-native animation runtime and
//! provides direct Bevy [`Transforms`] capture/blend helpers for `cast.rs`.

use bevy::prelude::{Entity, Quat, Vec3};
use sim::SimId;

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
    runtime.begin_actor_pose_transition(id, prev_mode, next_mode, now_ms, from_pose);
}

/// Applies an actor's active 0.15 s cross-fade onto live Bevy [`Transforms`].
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
    if cf.finish_if_complete(now_ms) {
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
