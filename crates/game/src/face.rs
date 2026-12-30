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
    /// Goes on where `before` was, the same face in the scene before a step
    /// through a doorway. The entities of its nodes go into `twins`.
    pub(crate) fn go_on(&mut self, before: &Face, twins: &mut crate::doorways::Twins) {
        self.phase = before.phase;
        if before.rest.len() == self.rest.len() {
            let entities = |face: &Face| -> Vec<Entity> {
                face.rest.iter().map(|(entity, ..)| *entity).collect()
            };
            twins.pair(entities(before), entities(self));
        }
    }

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
        rigid: &crate::viewer::HeadRigid,
        phase: f32,
    ) -> Option<Face> {
        let rest: Vec<(Entity, Vec3, Quat)> = (head.ir.nodes.iter().zip(nodes))
            .filter(|(node, _)| node.animated)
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
        let safe = |clip: &AnimationIr| {
            (rigid.unsafe_nodes.as_deref())
                .is_none_or(|nodes| asset_odyssey::anim::clip_avoids_nodes(clip, nodes))
        };
        let shared_nodes: Arc<[Entity]> = Arc::from(nodes);
        let bind = |clip: &Arc<AnimationIr>| {
            let held = crate::viewer::held_at_rest(clip, rigid.rest_turns.as_deref());
            safe(&held)
                .then(|| {
                    crate::scene::animator_shared(
                        head,
                        &crate::model_file::lids(&held, &head.ir, rigid.lids),
                        &shared_nodes,
                    )
                })
                .flatten()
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
