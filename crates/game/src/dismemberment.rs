//! A dismemberment as data, which the cut's drawing (`severing`, and its
//! sparks and sounds in `sever_fx`) carries out: the edge that cuts and the
//! rolls that decide a cut (`edge`, `roll_percent`), a cut owed to the scene
//! (`Sever`, `Owed`, `Cuts`), the effects a cut asks for (`EFFECTS`), the
//! camera's punch when the main character cuts (`DismemberPunch`), and the
//! sets the other views order themselves against (`CutsUndone`, `Severed`).

use std::sync::Arc;

use bevy::prelude::*;
use ragdoll::slice::{Side, SlicePlane};
use ragdoll::{Frame, SliceResult};
use sim::SimId;
use sim::combat::fighter::Event;
use sim::combat::sheet::damage_types;
use sim::combat::{Delivery, Sheet};

use crate::ragdolls::Doll;
use crate::scene::game_to_bevy;

/// JA particle effects requested by severing (`combat_fx`).
pub const PUFF: &str = "saber/saber_cut";
pub const SMOULDER: &str = "volumetric/black_smoke";
pub const EFFECTS: [&str; 2] = [PUFF, SMOULDER];

/// What cut: a lightsaber, seared and smoking, or a blade's edge (a sword,
/// a vibroblade), raw.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Edge {
    Saber,
    Blade,
}

/// The edge a killing `hit` struck with, if one that cuts.
pub fn edge(hit: &Event, striker: Option<&Sheet>) -> Option<Edge> {
    let edged = damage_types::SLASHING | damage_types::PIERCING;
    match hit.weapon? {
        Delivery::Saber(_) => Some(Edge::Saber),
        Delivery::Melee => striker?
            .weapons
            .iter()
            .flatten()
            .any(|w| w.delivery == Delivery::Melee && w.damage_types & edged != 0)
            .then_some(Edge::Blade),
        _ => None,
    }
}

/// Deterministic roll in `0..100` from character id and hit tick.
pub fn roll_percent(id: SimId, tick: u64, salt: u64) -> u64 {
    roll(id, tick, salt) % 100
}

pub fn roll(id: SimId, tick: u64, salt: u64) -> u64 {
    crate::view_rng::mix64(
        u64::from(id.0)
            .wrapping_mul(crate::view_rng::GOLDEN_64)
            .wrapping_add(tick.wrapping_mul(0xD1B5_4A32_D192_ED03))
            .wrapping_add(salt),
    )
}

/// A planar dismemberment queued from `ragdolls::update` for `severing::apply`.
pub struct Sever {
    pub victim: SimId,
    pub doll: Arc<Doll>,
    pub plane: SlicePlane,
    pub blade_axis: Vec3,
    pub swing_vel: Vec3,
    pub edge: Edge,
    /// Pre-step Game Z-up body root and model-space node poses (exact pose at cut).
    pub cut_root: Frame,
    pub cut_pose: Vec<Frame>,
    /// Dual-half ragdoll partition returned by `ragdoll::World::slice`.
    pub slice_result: SliceResult,
    /// Optional part allow-list for scoped cuts (e.g. vibroblade limb/head-only
    /// dismemberment); `None` means full-body planar dismemberment (lightsabers).
    pub part_mask: Option<Vec<bool>>,
    /// Post-step world frames of all live bodies (`(orig_part, side, frame)`)
    /// so `+`-side sibling bones initialize on frame 0 with zero snap.
    pub post_body_frames: Vec<(usize, Side, Frame)>,
    /// Post-step world frames of template riders (`(orig_part, side, frame)`).
    pub post_rider_frames: Vec<(usize, Side, Frame)>,
    pub floor_z: f32,
    pub hit_tick: u64,
    pub ms: f64,
    pub own_player: bool,
    pub wants_hitstop: bool,
    pub hitstop_s: f64,
    pub heavy_bisection: bool,
}

/// A cut the scene owes: `(body_root, body_nodes, sever)`.
pub type Owed = (Entity, Vec<Entity>, Sever);

/// The cuts the scene owes.
#[derive(Resource, Default)]
pub struct Cuts(pub Vec<Owed>);

/// System set marking completion of `severing::apply` (ordered before
/// `going_view::fade`, `stealth_view::cloaks`, `holo_view::draw`, and
/// `TransformSystems::Propagate`).
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct Severed;

/// The set of `severing::uncut`, which undoes every cut when the world
/// starts over. The play view's drawing runs after it.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct CutsUndone;

/// Real-time directional camera micro-punch on player-delivered dismemberments.
#[derive(Resource, Default)]
pub struct DismemberPunch {
    started_s: Option<f64>,
    duration_s: f64,
    /// Swing direction in Bevy world space (unit vector).
    dir_bevy: Vec3,
    /// Peak angular kick in radians (~0.014 rad ≈ 0.8°).
    strength: f32,
}

impl DismemberPunch {
    pub fn trigger(&mut self, swing_game: Vec3, heavy: bool, real_s: f64) {
        let dir = (game_to_bevy() * swing_game).normalize_or_zero();
        if dir == Vec3::ZERO {
            return;
        }
        self.started_s = Some(real_s);
        self.duration_s = if heavy { 0.145 } else { 0.115 };
        self.dir_bevy = dir;
        self.strength = if heavy { 0.016 } else { 0.011 };
    }

    /// Returns `(yaw_kick, pitch_kick)` in radians for the current real-time second.
    pub fn angles(&mut self, camera_right: Vec3, camera_up: Vec3, real_s: f64) -> (f32, f32) {
        let Some(started) = self.started_s else {
            return (0.0, 0.0);
        };
        let elapsed = real_s - started;
        if elapsed < 0.0 || elapsed >= self.duration_s {
            self.started_s = None;
            return (0.0, 0.0);
        }
        let t = (elapsed / self.duration_s) as f32;
        // Fast attack over first 18%, smooth damped bounce-back over remainder.
        let env = if t < 0.18 {
            t / 0.18
        } else {
            let decay = ((t - 0.18) / 0.82).clamp(0.0, 1.0);
            (1.0 - decay) * (1.0 - decay) * (decay * std::f32::consts::PI * 1.5).cos()
        };
        let yaw = self.dir_bevy.dot(camera_right) * self.strength * env;
        let pitch = self.dir_bevy.dot(camera_up) * self.strength * env;
        (yaw, pitch)
    }

    pub fn clear(&mut self) {
        self.started_s = None;
    }
}
