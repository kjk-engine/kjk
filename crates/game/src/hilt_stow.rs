//! How the game hangs a holstered lightsaber from its belt loop on the hip.
//! This is the view alone: nothing here reaches the sim.
//!
//! `loose_wear::hilt` measures the hilt and the body and works out how the
//! hilt hangs and swings. `cloth_check` uses it too. This module reads the
//! hilt's blades and the nodes of the body from the game. `KJK_HILT_SWAY=off`
//! (`SWAY_VAR`) keeps every hilt at its resting pose.

use asset_odyssey::model::ModelIr;
use bevy::prelude::*;
pub(crate) use loose_wear::hilt::skin::BodySkin;
#[cfg(feature = "probes")]
pub(crate) use loose_wear::hilt::skin::{self, Bound};
pub use loose_wear::hilt::{
    Closest, HiltKind, HiltStowShape, HipRig, Tapered, closest_between_tapered, hang, swing,
};

use crate::viewer::BladeSpec;

pub mod fit;

/// The shape of hilt model `ir` (its blade planes already gone), whose
/// blades are `blades` (main blades first, then side blades) and which
/// `short` says is a short lightsaber's.
pub fn shape(ir: &ModelIr, blades: &[BladeSpec], short: bool) -> HiltStowShape {
    let blades: Vec<_> = (blades.iter())
        .map(|blade| loose_wear::hilt::Blade {
            origin: blade.origin,
            dir: blade.dir,
            side: blade.follows.is_some(),
        })
        .collect();
    HiltStowShape::of(ir, &blades, short)
}

/// The body around a hilt of `shape` on `side`, with the thigh at `thigh`
/// under the pelvis and the shin at `shin` under the thigh
/// (`hang::Around::of`).
pub fn around(
    rig: &HipRig,
    shape: &HiltStowShape,
    side: usize,
    (thigh, shin): (Transform, Transform),
    down: Vec3,
) -> hang::Around {
    let shin = thigh * shin;
    let legs: [&dyn Fn(Vec3) -> Vec3; 2] =
        [&|p| thigh.transform_point(p), &|p| shin.transform_point(p)];
    let fit = fit::of(rig, shape, side);
    hang::Around::of(rig, shape, (side, fit), legs, down)
}

/// The place of the hilt model under the pelvis node, hung as `pose` says.
pub fn placed(pose: &hang::Pose, shape: &HiltStowShape, rig: &HipRig) -> Transform {
    let place = pose.place(shape, rig);
    Transform::from_translation(place.translation).with_rotation(place.rotation)
}

#[cfg(feature = "probes")]
pub(crate) use {probes::plain_sabers, skin::Gridded};

#[cfg(feature = "probes")]
pub use probes::probes;

#[cfg(feature = "probes")]
mod probes;
#[cfg(feature = "probes")]
mod rest_probes;
#[cfg(feature = "probes")]
mod swing_probes;

/// The developers' switch that turns the swing off (`KJK_HILT_SWAY=off`):
/// a hilt then stays at its resting pose, to compare the two.
pub const SWAY_VAR: &str = "KJK_HILT_SWAY";

/// Whether hilts swing on their loops (`SWAY_VAR`), read once.
pub fn sways() -> bool {
    static SWAYS: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *SWAYS.get_or_init(|| {
        std::env::var(SWAY_VAR)
            .ok()
            .is_none_or(|value| !value.eq_ignore_ascii_case("off"))
    })
}

/// Where a body hangs lightsaber hilts from its belt: its rig and the
/// entities of the nodes the rig names (`HipRig`).
#[derive(Clone, Copy, Debug)]
pub struct HipMount {
    pub rig: &'static HipRig,
    pub pelvis: Entity,
    pub thighs: [Entity; 2],
    pub shins: [Entity; 2],
}

impl HipMount {
    /// The mount of `rig` on a body whose nodes are `nodes` (by model node
    /// index), if the body has them all.
    pub fn of(rig: &'static HipRig, nodes: &[Entity]) -> Option<HipMount> {
        let node = |index: usize| nodes.get(index).copied();
        Some(HipMount {
            rig,
            pelvis: node(rig.pelvis)?,
            thighs: [node(rig.thighs[0])?, node(rig.thighs[1])?],
            shins: [node(rig.shins[0])?, node(rig.shins[1])?],
        })
    }

    /// The body around a hilt of `shape` on `side`, as `transforms` pose it
    /// now, with the world's down at `down` in the hip frame.
    pub fn around(
        &self,
        shape: &HiltStowShape,
        side: usize,
        transforms: &Query<&mut Transform>,
        down: Vec3,
    ) -> Option<hang::Around> {
        let thigh = *transforms.get(self.thighs[side]).ok()?;
        let shin = *transforms.get(self.shins[side]).ok()?;
        Some(around(self.rig, shape, side, (thigh, shin), down))
    }

    /// The world's down (`world_down`, Bevy's space) in the hip frame,
    /// for a pelvis turned by `pelvis` in the world.
    pub fn down(&self, pelvis: Quat, world_down: Vec3) -> Vec3 {
        ((pelvis * self.rig.turn).inverse() * world_down)
            .try_normalize()
            .unwrap_or(Vec3::NEG_Z)
    }
}
