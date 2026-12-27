//! The body below a laughing head. A laugh comes from the chest, so the trunk
//! swings and shakes, and the shoulders go up and down with every "ha".

use asset_odyssey::hooks;
use asset_odyssey::model::ModelIr;
use bevy::prelude::*;

use super::gaze::Axes;
use crate::active_scenes::ActiveScenes;
use crate::scene::SceneModel;
use crate::transforms::Transforms;

/// The nodes that carry the left and the right arm.
const COLLARS: [&str; 2] = ["lcollar_g", "rcollar_g"];
/// How much of the trunk's movement the waist does. The upper back does the
/// rest.
const WAIST: f32 = 0.4;

/// A node and what it does in a laugh.
struct Joint {
    node: Entity,
    /// The body's up and right in the space of the node's parent.
    axes: Axes,
    /// The share of the trunk's turn, and of the way up of each shoulder.
    turns: f32,
    rises: [f32; 2],
    /// The pose that the body's clip gave the node in this frame.
    was: Option<Transform>,
}

/// The nodes of a body that a laugh moves.
pub(super) struct Trunk(Vec<Joint>);

impl Trunk {
    /// The trunk of `ir`, whose nodes are the entities `nodes`. None for a
    /// model without shoulders. A head has none, though it has a spine of its
    /// own that carries nothing but the head.
    fn of(ir: &ModelIr, nodes: &[Entity]) -> Option<Trunk> {
        let joint = |name: &str, turns: f32, rises: [f32; 2]| {
            let at = ir.node_index(name)?;
            let parent = ir.nodes[at].parent.map_or(Quat::IDENTITY, |parent| {
                let world = crate::scene::to_mat4(&ir.nodes[parent].world);
                world.to_scale_rotation_translation().1
            });
            Some(Joint {
                node: *nodes.get(at)?,
                axes: Axes {
                    up: parent.inverse() * Vec3::Z,
                    right: parent.inverse() * Vec3::X,
                },
                turns,
                rises,
                was: None,
            })
        };
        let mut joints = vec![
            joint(COLLARS[0], 0.0, [1.0, 0.0])?,
            joint(COLLARS[1], 0.0, [0.0, 1.0])?,
            joint(hooks::UPPER_TORSO, 1.0 - WAIST, [0.0; 2])?,
        ];
        joints.extend(joint(hooks::TORSO, WAIST, [0.0; 2]));
        Some(Trunk(joints))
    }

    /// The trunk that the model `root` sits on, or its own.
    pub(super) fn under(
        root: Entity,
        parents: &Query<&ChildOf>,
        models: &Query<&SceneModel>,
        scenes: &ActiveScenes,
    ) -> Option<Trunk> {
        std::iter::once(root)
            .chain(parents.iter_ancestors(root))
            .filter_map(|entity| models.get(entity).ok())
            .find_map(|model| {
                let placed = scenes.scene_of(model.cell)?.models.get(model.index)?;
                Trunk::of(&placed.ir, &model.nodes)
            })
    }

    /// Whether the body is still there.
    pub(super) fn stands(&self, transforms: &impl Transforms) -> bool {
        (self.0.iter()).all(|joint| transforms.read(joint.node).is_some())
    }

    /// Turns the trunk by `turn` (degrees to the left, up, and tilted to the
    /// left) from the clip's pose, and lifts the left and the right shoulder by
    /// `up` metres.
    pub(super) fn shake(&mut self, turn: [f32; 3], up: [f32; 2], transforms: &mut impl Transforms) {
        for joint in &mut self.0 {
            let Some(was) = joint.was.or_else(|| transforms.read(joint.node).copied()) else {
                continue;
            };
            joint.was = Some(was);
            let by = joint.axes.turn(turn.map(|angle| angle * joint.turns));
            let rises = joint.axes.up * (up[0] * joint.rises[0] + up[1] * joint.rises[1]);
            transforms.set(joint.node, |now| Transform {
                translation: was.translation + rises,
                rotation: (by * was.rotation).normalize(),
                ..*now
            });
        }
    }

    /// Gives the nodes the clip's pose again, once the frame is drawn. The
    /// next frame then starts from the clip's pose, also when no clip moves
    /// the body.
    pub(super) fn rest(&mut self, transforms: &mut impl Transforms) {
        for joint in &mut self.0 {
            if let Some(was) = joint.was.take() {
                transforms.set(joint.node, |_| was);
            }
        }
    }
}
