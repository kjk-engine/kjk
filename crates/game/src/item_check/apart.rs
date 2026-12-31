//! How the nodes of a dressed body move when its loose pieces fall apart after a
//! cut, worked out as the game does it but without a ragdoll.

use bevy::math::{Affine3A, Quat, Vec3};
use character_gen::helper_joints::HelperJoint;
use ragdoll::slice::{NodeDriver, moved_by};
use ragdoll::{Frame, Side, Template};

/// How the loose piece `island` on `side` falls. Every piece gets another way,
/// about as far as a real one falls.
pub(super) fn fall(side: Side, island: u8) -> Affine3A {
    if island == 0 {
        return Affine3A::IDENTITY;
    }
    let number = f32::from(island) * 2.0 + f32::from(u8::from(side == Side::Pos));
    let way = Vec3::new(number.sin(), number.cos(), 0.5);
    let axis = Vec3::new((number * 2.0).cos(), 0.4, (number * 2.0).sin()).normalize();
    Affine3A::from_rotation_translation(Quat::from_axis_angle(axis, 0.8), way * 0.5)
}

/// How far each joint of a piece bends when `nodes` bends it, in radians.
const BEND: f32 = 0.4;

/// The places of all nodes on `side` after each piece fell. `pose` has their
/// places before, `drivers` the piece that each one belongs to, and `parents`
/// the node above each one. With `bends`, every joint of a piece bends too. Only the
/// parts of the ragdoll `template` have such a joint. The small bones between
/// them keep their place.
pub(super) fn nodes(
    pose: &[Frame],
    (template, drivers, parents): (&Template, &[NodeDriver], &[Option<usize>]),
    joints: &[HelperJoint],
    (side, bends): (Side, bool),
) -> Vec<Affine3A> {
    let island = |node: usize| moved_by(drivers, parents, node, side);
    let place = |node: usize| {
        let at: Frame = pose[node];
        Affine3A::from_rotation_translation(at.rotation, at.translation)
    };
    let mut out: Vec<Affine3A> = Vec::with_capacity(pose.len());
    for node in 0..pose.len() {
        let own = place(node);
        // A node without a body keeps its place under the node above it, and so
        // does the joint between two bodies of one piece.
        let above = parents[node].filter(|above| *above < node && island(*above) == island(node));
        let is_part = template.parts.iter().any(|part| part.node == node);
        let has_body =
            is_part && drivers[node].on(side) && above.is_some_and(|above| drivers[above].on(side));
        out.push(match above {
            Some(above) if bends => {
                let axis = Vec3::new((node as f32).sin(), (node as f32).cos(), 0.3).normalize();
                let turn = Quat::from_axis_angle(axis, if has_body { BEND } else { 0.0 });
                out[above] * place(above).inverse() * own * Affine3A::from_quat(turn)
            }
            _ => fall(side, island(node)) * own,
        });
    }
    let bones = out.clone();
    for joint in joints {
        if joint.is_on(|bone| island(bone) == island(joint.node))
            && let Some(own) = joint.follow(|bone| bones.get(joint.bones[bone].node).copied())
        {
            out[joint.node] = own;
        }
    }
    out
}
