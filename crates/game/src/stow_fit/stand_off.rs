//! Keeps a hilt on the belt outside of the clothes (`StandOff`).
//!
//! `hilt_stow` hangs the hilt from a fixed point of the belt and turns it away
//! from the legs. It measures the legs as smooth capsules. The plates of an armor
//! stand out over such a capsule, and a thigh that comes up in a roll or on one
//! knee brings them to the hilt. So the hilt here moves straight out from the hip
//! by as much as the clothes ask for in this frame.

use bevy::prelude::*;

use super::clothes::{Clothes, ClothesMount, Part};
use crate::hilt_stow::hang::Pose;
use crate::hilt_stow::{HiltStowShape, HipRig, fit};

/// The part of the clothes that is kept on each side, in the hip frame
/// (`HipRig`): how far to the front and the back, down and up, and the side of a
/// cell, in metres.
const SIZE: (f32, f32, f32) = (0.30, 0.70, 0.20);
pub(super) const CELL: f32 = 0.025;

/// A point of the clothes that lies up to this far from the hilt's place in the
/// rest pose can come under the hilt, in metres.
const REACH: f32 = 0.18;

/// How far the hilt may sink into the clothes, in metres. The fit in the rest
/// pose (`hilt_stow::fit`) lets it sink by 2 mm.
const SUNK_BY: f32 = 0.003;

/// The hilt moves out by this much at the most, in metres.
const MOST: f32 = 0.07;

/// A point beside the hilt counts for this much less for each metre that lies
/// between them. The clothes then push the hilt out slowly while they come under
/// it.
const BESIDE: f32 = 2.0;

/// The clothes on the hip of `side`, with the points of the whole body in
/// `points` and the pelvis in the rest pose at `pelvis`.
pub(super) fn clothes(
    rig: &HipRig,
    side: usize,
    parents: &[Option<usize>],
    points: &[(Vec3, crate::hilt_stow::Bound)],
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

/// Keeps one hilt on the belt outside of the clothes of one body.
#[derive(Debug, Clone)]
pub struct StandOff {
    mount: ClothesMount,
    /// The points of the clothes that can come under the hilt, by their place in
    /// `Clothes::points`.
    near: Vec<u16>,
}

impl StandOff {
    /// For the hilt `shape` on `side` of the body with `rig`. `mount` is the
    /// clothes on that side (`Rests::hip`).
    pub fn new(mount: ClothesMount, rig: &HipRig, shape: &HiltStowShape, side: usize) -> Self {
        let top = fit::of(rig, shape, side).top;
        let (high, low) = (top.z + shape.d_above, top.z - shape.below());
        let near = (mount.clothes.points.iter().enumerate())
            .filter(|(_, (at, _))| {
                let nearest = Vec2::new(top.y, at.z.clamp(low, high));
                nearest.distance(at.yz()) <= REACH
            })
            .map(|(at, _)| at as u16)
            .collect();
        Self { mount, near }
    }

    /// `pose` moved out from the hip until the hilt is clear of the clothes, with
    /// the body posed as `local` says (`ClothesMount::posed`).
    pub fn clear(
        &self,
        shape: &HiltStowShape,
        pose: Pose,
        local: impl Fn(Entity, usize) -> Option<Transform>,
    ) -> Pose {
        let out = self.mount.clothes.out;
        let (from, to) = pose.ends(shape);
        let (start, way) = (from.yz(), to.yz() - from.yz());
        let long = way.length_squared().max(1e-6);
        let Some(points) = self.mount.posed(&self.near, local) else {
            return pose;
        };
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
}

/// A wall as the clothes at the right hip, and a hilt that hangs before it. The
/// wall moves out by 4 cm and then by 20 cm.
#[cfg(feature = "probes")]
pub(super) fn stands_off() -> Result<String, String> {
    let nothing = (0, 0.0, Vec3::ZERO);
    let points: Vec<_> = (-10..=10)
        .flat_map(|y| (-25..=5).map(move |z| Vec3::new(0.18, y as f32 * 0.02, z as f32 * 0.02)))
        .map(|at| {
            let by = [(1, 1.0, at), nothing, nothing, nothing];
            (at, crate::hilt_stow::Bound { by })
        })
        .collect();
    let part = Part {
        out: Vec3::X,
        across: Vec3::Y,
        size: SIZE,
        cell: CELL,
        around: None,
    };
    let same = Mat4::IDENTITY;
    let clothes = Clothes::new(&[None, Some(0)], &points, 0, (same, same), part)
        .ok_or("no clothes were made")?;
    let near = (0..clothes.points.len() as u16).collect();
    let mount = ClothesMount::of(Box::leak(Box::new(clothes)), &[Entity::PLACEHOLDER; 2])
        .ok_or("the hip has no nodes")?;
    let hilt = StandOff { mount, near };
    let shape = HiltStowShape {
        kind: crate::hilt_stow::HiltKind::Single,
        axis: Vec2::ZERO,
        z_top: -0.14,
        z_bot: 0.14,
        length: 0.28,
        radius: 0.02,
        collar_radius: 0.02,
        d_above: 0.03,
        percussion: 0.17,
        roll: 0.0,
        fallback: false,
    };
    let pose = Pose::about(Vec3::new(0.20, 0.0, -0.05), Vec3::NEG_Z, Vec3::X);
    // How far the hilt moved out.
    let moved = |wall: f32| {
        let local = |_, node| {
            let out = if node == 1 { wall } else { 0.0 };
            Some(Transform::from_xyz(out, 0.0, 0.0))
        };
        hilt.clear(&shape, pose, local).top.x - pose.top.x
    };
    let (rest, near, far) = (moved(0.0), moved(0.04), moved(0.20));
    crate::probe_kit::check(
        rest == 0.0 && (0.036..0.040).contains(&near) && (far - MOST).abs() < 1e-4,
        format!("way out in metres at rest {rest}, clothes 4 cm out {near}, 20 cm out {far}"),
    )
}
