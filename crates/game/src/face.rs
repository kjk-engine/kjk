//! A head that is a model of its own, hung on its body at `headhook`
//! (KOTOR's humans), plays its body's clips: the clip's tracks pose the
//! head's nodes at and under the head model's animation root (its neck,
//! face, jaw, brows and eyelids; the copy of the spine above stays at rest),
//! as reone plays a creature's clip on its attached head. So the head
//! sleeps, dies and wakes with its eyes as the clip keys its lids (`sleep`,
//! `dead`, a cutscene's stunt clips) and blinks where it does (`pause1`,
//! `listen`, `tlknorm`).

use std::sync::Arc;

use asset_odyssey::anim::AnimationIr;
use bevy::prelude::*;

use crate::scene::Animator;
use crate::transforms::Transforms;
use crate::viewer::Placed;

/// The model hung on body `body` (scene index) with a place of its own:
/// its head (a weapon hangs by a hand bolt instead).
pub fn hung_head(models: &[Placed], body: usize) -> Option<usize> {
    models
        .iter()
        .position(|placed| placed.attach.is_some() && placed.hook.map(|(on, _)| on) == Some(body))
}

/// The clips of a body on the head `head` that hangs on it, before the head is
/// spawned. None for a clip that the head does not play, because the clip would
/// turn a rigid node of the head too far (`viewer::HeadRigid`).
pub(crate) fn matcher<'a>(
    head: &'a asset_odyssey::model::ModelIr,
    rigid: &'a crate::viewer::HeadRigid,
) -> impl Fn(&Arc<AnimationIr>) -> Option<Arc<crate::scene::Unbound>> + 'a {
    move |clip| {
        let held = crate::viewer::held_at_rest(clip, rigid.rest_turns.as_deref());
        let is_safe = (rigid.unsafe_nodes.as_deref())
            .is_none_or(|nodes| asset_odyssey::anim::clip_avoids_nodes(&held, nodes));
        if !is_safe || held.length <= 0.0 {
            return None;
        }
        let held = crate::model_file::lids(&held, head, rigid.lids);
        crate::scene::unbound(head, &held).map(Arc::new)
    }
}

/// The models hung on body `body` with a place of their own, in order.
pub fn hung(models: &[Placed], body: usize) -> impl Iterator<Item = usize> + '_ {
    models
        .iter()
        .enumerate()
        .filter(move |(_, placed)| {
            placed.attach.is_some() && placed.hook.map(|(on, _)| on) == Some(body)
        })
        .map(|(index, _)| index)
}

/// A body's hung head: its animated nodes at rest, its body's clips bound
/// on them, and the clips it plays where the body plays none of KOTOR's (a
/// JA pose or a ragdoll has no face): standing, and dead (the lids shut).
pub struct Face {
    rest: Vec<(Entity, Vec3, Quat)>,
    /// Each body clip bound on the head, by the body's clip it follows: the
    /// same clip, or a copy that holds some rigid nodes at the head's rest
    /// (`rigid` in `new`).
    clips: Vec<(Arc<AnimationIr>, Animator)>,
    idle: [Option<Animator>; 2],
    /// Where in its idle loop it is (0 to 1), so heads do not blink as one.
    phase: f32,
}

impl Face {
    /// The face of `head` with its body's `clips` and its standing and dead
    /// clips (`idle`) bound; none when the head has no animated node. When a
    /// clip keys a node of `rigid.rest_turns` only at the rest of the model the
    /// clip comes from, the head holds that node at its own rest instead
    /// (`viewer::held_at_rest`). This keeps the teeth of a head under
    /// `S_Male02` inside the mouth (https://github.com/kjk-engine/kjk/issues/1099).
    /// Then any clip that still turns a node in `rigid.unsafe_nodes` (rigid head
    /// meshes whose rest frame diverges from the body's supermodel) is
    /// skipped on the head. Every bound clip stays found by `Arc::ptr_eq`
    /// on the body's clip.
    pub fn new<'a>(
        (head, nodes): (&Placed, &[Entity]),
        clips: impl IntoIterator<Item = &'a Arc<AnimationIr>>,
        idle: [Option<&Arc<AnimationIr>>; 2],
        (rigid, ahead): (
            &crate::viewer::HeadRigid,
            Option<&crate::clips_ahead::Matched>,
        ),
        phase: f32,
    ) -> Option<Face> {
        let rest: Vec<(Entity, Vec3, Quat)> = (head.ir.nodes.iter().zip(nodes))
            // The face bones that `face_rig` computes are not reset here.
            .filter(|(node, _)| {
                node.animated
                    && (head.ir.face.as_ref())
                        .is_none_or(|face| !face.file.bones.contains(&node.name.to_ascii_lowercase()))
            })
            .map(|(node, &entity)| {
                let [x, y, z, w] = node.rotation;
                (
                    entity,
                    Vec3::from_array(node.translation),
                    Quat::from_xyzw(x, y, z, w),
                )
            })
            .collect();
        if rest.is_empty() {
            return None;
        }
        let entities: Arc<[Entity]> = nodes.into();
        let on_head = matcher(&head.ir, rigid);
        let bind =
            |clip: &Arc<AnimationIr>| match ahead.and_then(|ahead| ahead.on_head(&head.ir, clip)) {
                Some(known) => known.as_ref()?.bind_shared(&entities),
                None => on_head(clip)?.bind_shared(&entities),
            };
        let mut seen = std::collections::HashSet::new();
        let mut bound: Vec<(Arc<AnimationIr>, Animator)> = Vec::new();
        for clip in clips {
            if seen.insert(Arc::as_ptr(clip) as usize)
                && let Some(animator) = bind(clip)
            {
                bound.push((Arc::clone(clip), animator));
            }
        }
        Some(Face {
            rest,
            clips: bound,
            idle: idle.map(|clip| clip.and_then(&bind)),
            phase,
        })
    }

    /// The face as it is under no clip of the body's: its standing clip
    /// (`alive`) or its dead one looped on the clock (`ms`), else its rest.
    pub fn stand(&self, (ms, alive): (f64, bool), transforms: &mut impl Transforms) {
        for &(entity, translation, rotation) in &self.rest {
            if let Some(t) = transforms.write(entity) {
                t.translation = translation;
                t.rotation = rotation;
            }
        }
        if let Some(idle) = &self.idle[usize::from(!alive)] {
            let length = idle.length();
            let at = (ms as f32 / 1000.0 + self.phase * length).rem_euclid(length);
            idle.pose(at, transforms);
        }
    }

    /// The body's clip `shown` laid over the face `weight` of the way,
    /// `seconds` in, as it is over the body.
    pub fn follow(
        &self,
        shown: &Animator,
        (seconds, weight): (f32, f32),
        transforms: &mut impl Transforms,
    ) {
        if let Some((_, clip)) =
            (self.clips.iter()).find(|(body, _)| Arc::ptr_eq(body, shown.clip()))
        {
            clip.pose_over(seconds, weight, transforms);
        }
    }
}
