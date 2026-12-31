//! Helper joints for stiff plates that lie over a joint of the body, such as
//! a knee guard.
//!
//! A plate that hangs on the thigh alone stands off when the knee bends far.
//! On a normal mix of the thigh and the shin it would shrink, because the mix
//! of two turned bones is smaller than each of them. A helper joint is one
//! more bone of the outfit. No clip moves it. It is worked out from ordinary
//! bones after these have their places.
//!
//! `M` is the mix of what the bones do to the body at rest, `R` is the pure
//! rotation that lies nearest to it, and `c` is a fixed place on the plate.
//! The joint moves a point `x` to `R (x - c) + M(c)`. The plate keeps its size,
//! and it goes where the skin below its middle goes. The shares of the bones
//! decide how far it turns. `tools/equipment/joints.py` does the same for the
//! tools that make the outfits.

use std::collections::BTreeMap;
use std::ops::Range;

use asset_odyssey::model::{ModelIr, NodeIr, SkinIr};
use glam::{Affine3A, Mat3A, Mat4, Vec3A};
use serde::Deserialize;

use crate::dressing::{self, to_mat4};

/// A helper joint as the file of an outfit has it.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct JointHead {
    /// The node of the outfit's model that is the joint.
    pub node: String,
    /// The plate that hangs on it.
    #[serde(default)]
    pub part: String,
    /// The ordinary bones that it follows, and the share of each one.
    pub bones: Vec<(String, f32)>,
    /// The fixed place `c` on the base body in metres. X goes to the
    /// character's left, Y up and Z to the front.
    pub at: [f32; 3],
}

/// A bone that a helper joint follows.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Followed {
    /// Its number among the nodes of the body.
    pub node: usize,
    /// The shares of all bones of a joint add up to 1.
    pub share: f32,
    /// Takes a point of the body at rest, in the space of the model, into the
    /// space of the bone.
    pub bind: Affine3A,
}

/// A helper joint on a dressed body.
#[derive(Debug, Clone, PartialEq)]
pub struct HelperJoint {
    /// Its number among the nodes of the body.
    pub node: usize,
    /// The bones that it follows. The one with the largest share comes first,
    /// and the joint hangs on it.
    pub bones: Vec<Followed>,
    /// The fixed place `c` in the space of the model.
    pub middle: Vec3A,
    /// Takes a point in the space of the joint to its place at rest in the
    /// space of the model.
    pub to_rest: Affine3A,
}

impl HelperJoint {
    /// The bone with the largest share. The joint belongs to its limb.
    pub fn main(&self) -> usize {
        self.bones[0].node
    }

    /// Whether every bone that the joint follows is one that `has` accepts.
    pub fn is_on(&self, has: impl Fn(usize) -> bool) -> bool {
        self.bones.iter().all(|bone| has(bone.node))
    }

    /// The place of the joint, from the places of the bones that it follows.
    /// `place` gets the position of a bone in `bones`. None when a bone has no
    /// place.
    pub fn follow(&self, place: impl Fn(usize) -> Option<Affine3A>) -> Option<Affine3A> {
        let main = place(0)? * self.bones[0].bind;
        // Seen from the largest bone, the mix has no scale of the whole body.
        // The numbers stay small too, so a place far from the middle of an
        // area costs no accuracy.
        let back = main.inverse();
        let (mut mix, mut shift) = (Mat3A::ZERO, Vec3A::ZERO);
        for (number, bone) in self.bones.iter().enumerate() {
            let does = match number {
                0 => Affine3A::IDENTITY,
                _ => back * place(number)? * bone.bind,
            };
            mix += does.matrix3 * bone.share;
            shift += does.translation * bone.share;
        }
        let turn = nearest_rotation(mix);
        let own = Affine3A {
            matrix3: turn,
            translation: mix * self.middle + shift - turn * self.middle,
        };
        Some(main * own * self.to_rest)
    }

    /// Sets the place of the joint in `worlds`, the places of all nodes of
    /// the body.
    pub fn pose(&self, worlds: &mut [Mat4]) {
        let place = |bone: usize| {
            let world = worlds.get(self.bones[bone].node)?;
            Some(Affine3A::from_mat4(*world))
        };
        if let Some(own) = self.follow(place)
            && let Some(world) = worlds.get_mut(self.node)
        {
            *world = own.into();
        }
    }
}

/// The rotation that lies nearest to `m`, which is the rotation in its polar
/// decomposition. `m` mixes rotations of which the first one is no turn at
/// all. A mix that has no nearest rotation gives no turn.
fn nearest_rotation(m: Mat3A) -> Mat3A {
    /// Bones that turn a joint by 170 degrees need eight rounds.
    const ROUNDS: usize = 12;
    let mut turn = m;
    for _ in 0..ROUNDS {
        if turn.determinant() < 1e-6 {
            return Mat3A::IDENTITY;
        }
        let next = (turn + turn.inverse().transpose()) * 0.5;
        let still = next.abs_diff_eq(turn, 1e-6);
        turn = next;
        if still {
            break;
        }
    }
    turn
}

/// Puts the outfit `outfit` on `body` as `dressing::add_outfit` does, together
/// with its helper joints. Returns the places of the new meshes and the joints.
pub fn add_outfit(
    body: &mut ModelIr,
    outfit: &ModelIr,
    heads: &[JointHead],
) -> Result<(Range<usize>, Vec<HelperJoint>), String> {
    let mut joints = Vec::with_capacity(heads.len());
    for head in heads {
        joints.push(add(body, head).map_err(|why| {
            format!(
                "The joint {} of the clothes {} cannot be used. {why}",
                head.node, outfit.name
            )
        })?);
    }
    let at = dressing::add_outfit(body, outfit)?;
    settle(body, &mut joints);
    Ok((at, joints))
}

/// Adds the node of one joint to the body.
fn add(body: &mut ModelIr, head: &JointHead) -> Result<HelperJoint, String> {
    if body.node_index(&head.node).is_some() {
        return Err("The body already has a node with this name.".into());
    }
    let total: f32 = head.bones.iter().map(|(_, share)| share).sum();
    let fair = (head.bones.iter()).all(|(_, share)| share.is_finite() && *share > 0.0);
    if head.bones.is_empty() || !fair || !head.at.iter().all(|x| x.is_finite()) {
        return Err("Its numbers are wrong.".into());
    }
    let mut bones = (head.bones.iter())
        .map(|(name, share)| {
            let node = (body.node_index(name))
                .ok_or_else(|| format!("The body does not have the bone {name}."))?;
            Ok(Followed {
                node,
                share: share / total,
                bind: Affine3A::IDENTITY,
            })
        })
        .collect::<Result<Vec<_>, String>>()?;
    bones.sort_by(|a, b| b.share.total_cmp(&a.share));
    let [x, y, z] = head.at;
    // The game has the character's right on X, the front on Y and Z up.
    let middle = Vec3A::new(-x, z, y);
    let node = body.nodes.len();
    body.nodes.push(NodeIr {
        name: head.node.clone(),
        parent: Some(bones[0].node),
        translation: [0.0; 3],
        rotation: [0.0, 0.0, 0.0, 1.0],
        world: body.nodes[bones[0].node].world,
        animated: false,
    });
    Ok(HelperJoint {
        node,
        bones,
        middle,
        to_rest: Affine3A::from_translation(middle.into()),
    })
}

/// Takes the bind matrices of the joints from the meshes of `ir`, and puts the
/// nodes of the joints at their places at rest. This has to follow each change
/// of the bones, such as one by the sliders. The body must still have all of
/// its meshes.
pub fn settle(ir: &mut ModelIr, joints: &mut [HelperJoint]) {
    if joints.is_empty() {
        return;
    }
    let binds = binds_of(ir);
    for joint in joints {
        for bone in &mut joint.bones {
            bone.bind = binds.get(&bone.node).copied().unwrap_or_else(|| {
                Affine3A::from_mat4(to_mat4(&ir.nodes[bone.node].world)).inverse()
            });
        }
        if let Some(own) = binds.get(&joint.node) {
            joint.to_rest = own.inverse();
        }
        let main = joint.bones[0];
        let local = main.bind * joint.to_rest;
        let (_, turn, place) = local.to_scale_rotation_translation();
        let above = to_mat4(&ir.nodes[main.node].world);
        let node = &mut ir.nodes[joint.node];
        node.translation = place.to_array();
        node.rotation = turn.to_array();
        let world = above * Mat4::from_rotation_translation(turn, place);
        node.world = world.transpose().to_cols_array_2d();
    }
}

/// For each bone that a mesh of `ir` uses, the matrix that takes a point at
/// rest in the space of the model into the space of the bone.
fn binds_of(ir: &ModelIr) -> BTreeMap<usize, Affine3A> {
    let mut binds = BTreeMap::new();
    for mesh in &ir.meshes {
        let Some(skin) = &mesh.skin else { continue };
        let back = to_mat4(&ir.nodes[mesh.node].world).inverse();
        for (joint, bind) in skin.joints.iter().zip(&skin.inverse_binds) {
            (binds.entry(*joint)).or_insert_with(|| Affine3A::from_mat4(to_mat4(bind) * back));
        }
    }
    binds
}

/// Hangs the plates on the largest bones of their joints and takes the nodes
/// of the joints out of the model. A model file has no place for a helper
/// joint, so a model that is written as a file needs this. The nodes of the
/// body lie before the joints and keep their numbers.
pub fn fold(ir: &mut ModelIr, joints: &[HelperJoint]) {
    let main: BTreeMap<usize, usize> = (joints.iter())
        .map(|joint| (joint.node, joint.main()))
        .collect();
    if main.is_empty() {
        return;
    }
    let binds = binds_of(ir);
    let kept = |node: usize| node - main.range(..node).count();
    for mesh in &mut ir.meshes {
        let host = to_mat4(&ir.nodes[mesh.node].world);
        mesh.node = kept(mesh.node);
        let Some(skin) = &mut mesh.skin else { continue };
        for slot in 0..skin.joints.len() {
            let Some(&bone) = main.get(&skin.joints[slot]) else {
                continue;
            };
            let bind = match binds.get(&bone) {
                Some(bind) => Mat4::from(*bind) * host,
                None => to_mat4(&ir.nodes[bone].world).inverse() * host,
            };
            skin.joints[slot] = bone;
            skin.inverse_binds[slot] = bind.transpose().to_cols_array_2d();
            if let Some(rest) = skin.rest_inverse_binds.get_mut(slot) {
                *rest = bind.transpose().to_cols_array_2d();
            }
        }
        once(skin);
        for joint in &mut skin.joints {
            *joint = kept(*joint);
        }
    }
    let mut at = 0;
    ir.nodes.retain(|_| {
        at += 1;
        !main.contains_key(&(at - 1))
    });
    for node in &mut ir.nodes {
        node.parent = node.parent.map(kept);
    }
}

/// Gives each bone one place in the list of a skin. The first place of a bone
/// stays, and the weights of its other places go there.
fn once(skin: &mut SkinIr) {
    let mut first: Vec<usize> = Vec::with_capacity(skin.joints.len());
    let places: Vec<u16> = (skin.joints.iter().enumerate())
        .map(|(slot, joint)| {
            let known = (first.iter()).position(|&other| skin.joints[other] == *joint);
            known.unwrap_or_else(|| {
                first.push(slot);
                first.len() - 1
            }) as u16
        })
        .collect();
    if first.len() == skin.joints.len() {
        return;
    }
    skin.joints = first.iter().map(|&slot| skin.joints[slot]).collect();
    for binds in [&mut skin.inverse_binds, &mut skin.rest_inverse_binds] {
        *binds = (first.iter())
            .filter_map(|&slot| binds.get(slot).copied())
            .collect();
    }
    for (joints, weights) in (skin.vertex_joints.iter_mut()).zip(&mut skin.vertex_weights) {
        *joints = joints.map(|slot| places.get(usize::from(slot)).copied().unwrap_or(0));
        for later in 1..4 {
            if let Some(before) = (0..later).find(|&before| joints[before] == joints[later]) {
                weights[before] += std::mem::take(&mut weights[later]);
            }
        }
    }
}
