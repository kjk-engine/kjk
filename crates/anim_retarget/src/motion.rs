//! A clip on the skeleton that it came with.

use body_motion::pose::Joint;
use glam::{Quat, Vec3};

/// A joint of the clip's skeleton.
#[derive(Debug, Clone)]
pub struct Bone {
    pub name: String,
    pub parent: Option<usize>,
    /// Where it is at rest, in the file's own space.
    pub rest: Joint,
}

/// The joints of a skeleton over time, all in the file's own space.
#[derive(Debug, Clone)]
pub struct Motion {
    pub name: String,
    /// Seconds from one frame to the next.
    pub step: f32,
    pub bones: Vec<Bone>,
    /// Whether the file says how the skeleton rests. Else `rest` is only the
    /// pose that the file was saved in.
    pub rested: bool,
    pub frames: Vec<Vec<Joint>>,
}

impl Motion {
    pub fn length(&self) -> f32 {
        self.frames.len().saturating_sub(1) as f32 * self.step
    }

    /// Every joint at `time` seconds.
    pub fn at(&self, time: f32) -> Vec<Joint> {
        let last = self.frames.len().saturating_sub(1);
        let place = (time / self.step.max(1e-6)).clamp(0.0, last as f32);
        let from = (place.floor() as usize).min(last);
        let (a, b, t) = (
            &self.frames[from],
            &self.frames[(from + 1).min(last)],
            place - from as f32,
        );
        a.iter()
            .zip(b)
            .map(|(a, b)| Joint {
                at: a.at.lerp(b.at, t),
                turn: near(a.turn, b.turn, t),
            })
            .collect()
    }

    /// Takes the rest from `other`, which has the same skeleton.
    pub fn rest_as(&mut self, other: &Motion) {
        for bone in &mut self.bones {
            if let Some(as_there) = other.bones.iter().find(|b| b.name == bone.name) {
                bone.rest = as_there.rest;
            }
        }
        self.rested = other.rested;
    }

    /// The clip as a mirror shows it: what the left hand did, the right one
    /// does. `right` is the way from the left side to the right one.
    pub fn mirrored(mut self, right: Vec3) -> Motion {
        let flip = |v: Vec3| v - 2.0 * v.dot(right) * right;
        let mirror = |joint: &mut Joint| {
            joint.at = flip(joint.at);
            let axis = -flip(joint.turn.xyz());
            joint.turn = Quat::from_xyzw(axis.x, axis.y, axis.z, joint.turn.w);
        };
        for bone in &mut self.bones {
            bone.name = crate::human::other_side(&bone.name);
            mirror(&mut bone.rest);
        }
        self.frames.iter_mut().flatten().for_each(mirror);
        self
    }

    /// The part from `from` to `to` (seconds).
    pub fn cut(mut self, from: f32, to: f32) -> Motion {
        let index = |time: f32| (time / self.step.max(1e-6)).round().max(0.0) as usize;
        let (a, b) = (
            index(from).min(self.frames.len() - 1),
            index(to).min(self.frames.len() - 1),
        );
        self.frames = self.frames[a..=b.max(a)].to_vec();
        self
    }
}

/// From `a` to `b` the short way.
pub fn near(a: Quat, b: Quat, t: f32) -> Quat {
    let b = if a.dot(b) < 0.0 { -b } else { b };
    a.slerp(b, t).normalize()
}

/// The place and the turn of a matrix that may also scale.
pub(crate) fn joint(m: glam::Affine3A) -> Joint {
    let [x, y, z] = [m.matrix3.x_axis, m.matrix3.y_axis, m.matrix3.z_axis]
        .map(|a| Vec3::from(a).normalize_or_zero());
    let turn = if x == Vec3::ZERO || y == Vec3::ZERO || z == Vec3::ZERO {
        Quat::IDENTITY
    } else {
        // A mirrored joint has no turn. Its third way is made from the others.
        let z = if x.cross(y).dot(z) < 0.0 { -z } else { z };
        Quat::from_mat3(&glam::Mat3::from_cols(x, y, z)).normalize()
    };
    Joint {
        at: m.translation.into(),
        turn,
    }
}
