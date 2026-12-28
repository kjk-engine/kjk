//! Keeps a hilt on the belt outside of the clothes (`clear`).
//!
//! `super::swing` hangs the hilt from a fixed point of the belt and turns it away
//! from the legs. It measures the legs as smooth capsules. The plates of an armor
//! stand out over such a capsule, and a thigh that comes up in a roll or on one
//! knee brings them to the hilt. So the hilt here moves straight out from the hip
//! by as much as the clothes ask for in this frame.

use glam::{Mat4, Vec2, Vec3, Vec3Swizzles};

use super::clothes::{Clothes, Part};
use super::hang::Pose;
use super::skin::Bound;
use super::{HiltStowShape, HipRig};

/// The part of the clothes that is kept on each side, in the hip frame
/// (`HipRig`): how far to the front and the back, down and up, and the side of a
/// cell, in metres.
pub const SIZE: (f32, f32, f32) = (0.30, 0.70, 0.20);
pub const CELL: f32 = 0.025;

/// A point of the clothes that lies up to this far from the hilt's place in the
/// rest pose can come under the hilt, in metres.
const REACH: f32 = 0.18;

/// How far the hilt may sink into the clothes, in metres. The fit in the rest
/// pose (`super::fit`) lets it sink by 2 mm.
pub const SUNK_BY: f32 = 0.003;

/// The hilt moves out by this much at the most, in metres.
pub const MOST: f32 = 0.07;

/// A point beside the hilt counts for this much less for each metre that lies
/// between them. The clothes then push the hilt out slowly while they come under
/// it.
const BESIDE: f32 = 2.0;

/// The clothes on the hip of `side`, with the points of the whole body in
/// `points` and the pelvis in the rest pose at `pelvis`.
pub fn clothes(
    rig: &HipRig,
    side: usize,
    parents: &[Option<usize>],
    points: &[(Vec3, Bound)],
    pelvis: Mat4,
) -> Option<Clothes> {
    let into = Mat4::from_quat(rig.turn.inverse());
    let part = Part {
        out: Vec3::X * rig.out[side],
        across: Vec3::Y,
        size: SIZE,
        cell: CELL,
        around: None,
    };
    let to_map = into * pelvis.inverse();
    Clothes::new(parents, points, rig.pelvis, (to_map, into), part)
}

/// The points of `clothes` (`clothes()`) that can come under the hilt `shape`, by their
/// place in `Clothes::points`. The hilt hangs from `top` in the rest pose (`Fit::top`).
pub fn near(clothes: &Clothes, shape: &HiltStowShape, top: Vec3) -> Vec<u16> {
    let (high, low) = (top.z + shape.d_above, top.z - shape.below());
    (clothes.points.iter().enumerate())
        .filter(|(_, (at, _))| {
            let nearest = Vec2::new(top.y, at.z.clamp(low, high));
            nearest.distance(at.yz()) <= REACH
        })
        .map(|(at, _)| at as u16)
        .collect()
}

/// `pose` moved out from the hip along `out` until the hilt is clear of the clothes at
/// `points` (`Clothes::posed`).
pub fn clear(
    shape: &HiltStowShape,
    pose: Pose,
    out: Vec3,
    points: impl Iterator<Item = Vec3>,
) -> Pose {
    let (from, to) = pose.ends(shape);
    let (start, way) = (from.yz(), to.yz() - from.yz());
    let long = way.length_squared().max(1e-6);
    // How far each point stands out over the side of the hilt that faces the
    // body.
    let most = points
        .map(|point| {
            let along = ((point.yz() - start).dot(way) / long).clamp(0.0, 1.0);
            let axis = from.lerp(to, along);
            let beside = point.yz().distance(axis.yz());
            let half = (shape.radius.powi(2) - beside.powi(2)).max(0.0).sqrt();
            let apart = (beside - shape.radius).max(0.0);
            (point - axis).dot(out) + half - apart * BESIDE
        })
        .fold(0.0, f32::max);
    Pose {
        top: pose.top + out * (most - SUNK_BY).clamp(0.0, MOST),
        ..pose
    }
}
