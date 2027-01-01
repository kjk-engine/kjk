//! Keeps a hilt on the belt outside of the clothes of one body in the game
//! (`StandOff`). The calculation is in `loose_wear::hilt::stand_off`.

use bevy::prelude::*;
use loose_wear::hilt::stand_off;

use super::clothes::ClothesMount;
use crate::hilt_stow::hang::Pose;
use crate::hilt_stow::{HiltStowShape, HipRig, fit};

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
        let near = stand_off::near(mount.clothes, shape, fit::of(rig, shape, side).top);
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
        match self.mount.posed(&self.near, local) {
            Some(points) => stand_off::clear(shape, pose, self.mount.clothes.out, points),
            None => pose,
        }
    }
}

/// A wall as the clothes at the right hip, and a hilt that hangs before it. The
/// wall moves out by 4 cm and then by 20 cm.
#[cfg(feature = "probes")]
pub(super) fn stands_off() -> Result<String, String> {
    use loose_wear::hilt::clothes::{Clothes, Part};
    use stand_off::{CELL, MOST, SIZE};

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
