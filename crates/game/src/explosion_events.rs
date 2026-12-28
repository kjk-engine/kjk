//! Visual event bus connecting KOTOR's script/mine explosions to the next-gen
//! procedural explosion renderer (`crates/game_effects`).
//!
//! Under Enhanced or Baked lighting, `script_fx` and `made::exploded` enqueue
//! an [`ExplosionEvent`] here and suppress the legacy 2003 flat explosion model
//! (while keeping all original sounds, camera shake, and sim behavior). Under
//! Classic lighting, nothing is enqueued and KOTOR's original models play
//! untouched.

use bevy::prelude::*;

/// Every grenade, mine, and explosion archetype remastered by the next-gen
/// explosion system.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ExplosionKind {
    Frag,
    ThermalDetonator,
    Plasma,
    CryoBan,
    Ion,
    ConcussionStun,
    Sonic,
    PoisonGas,
    Adhesive,
    AdhesiveTarget,
    DroidExplosionSmall,
    DroidExplosionLarge,
    SpaceLaser,
    GravityPulse,
    RockFall,
    RancorDeath,
    TerentatekDeath,
    ScorchMark,
}

impl ExplosionKind {
    /// Maps a `visualeffects.2da` row number to its next-gen explosion kind.
    pub fn from_vfx_row(row: u16) -> Option<Self> {
        match row {
            3003 | 3019 => Some(Self::Frag),
            3004 => Some(Self::ConcussionStun),
            3005 => Some(Self::ThermalDetonator),
            3006 => Some(Self::PoisonGas),
            3007 => Some(Self::Sonic),
            3008 => Some(Self::Adhesive),
            1038 => Some(Self::AdhesiveTarget),
            3009 => Some(Self::CryoBan),
            3010 => Some(Self::Plasma),
            3011 => Some(Self::Ion),
            3013 | 3018 => Some(Self::GravityPulse),
            3014 | 3015 => Some(Self::RockFall),
            3016 => Some(Self::SpaceLaser),
            3017 => Some(Self::TerentatekDeath),
            1044 => Some(Self::ScorchMark),
            1045 => Some(Self::RancorDeath),
            4034 => Some(Self::DroidExplosionSmall),
            4035 => Some(Self::DroidExplosionLarge),
            _ => None,
        }
    }

    /// Maps a `traps.2da` mine model name and sound resref to its explosion kind.
    pub fn from_trap_model(model: &str, sound: &str) -> Option<Self> {
        let m = model.to_ascii_lowercase();
        if m.contains("mnfrag") {
            Some(Self::Frag)
        } else if m.contains("mnplasma") {
            Some(Self::Plasma)
        } else if m.contains("mngas") {
            Some(Self::PoisonGas)
        } else if m.contains("mnstun") {
            if sound.eq_ignore_ascii_case("cb_gr_sonic") {
                Some(Self::Sonic)
            } else {
                Some(Self::ConcussionStun)
            }
        } else if m.contains("mndeadfall") {
            Some(Self::RockFall)
        } else {
            None
        }
    }
}

/// One explosion detonation queued for the next-gen explosion renderer.
#[derive(Clone, Copy, Debug)]
pub struct ExplosionEvent {
    pub id: u64,
    pub kind: ExplosionKind,
    /// Detonation origin in KOTOR game space (metres, +Z up).
    pub origin_game: Vec3,
    /// Scale multiplier (1.0 for standard grenades/mines, larger for heavy blasts).
    pub scale: f32,
    /// Simulation timestamp in milliseconds when the blast began.
    pub start_ms: u64,
    /// Deterministic per-event random seed.
    pub seed: u32,
}

/// Queue of freshly triggered explosions drained each frame by `game_effects`.
#[derive(Resource, Default)]
pub struct ExplosionQueue {
    pub events: Vec<ExplosionEvent>,
    next_id: u64,
}

impl ExplosionQueue {
    pub fn push(&mut self, kind: ExplosionKind, origin_game: Vec3, scale: f32, start_ms: u64) {
        self.next_id = self.next_id.wrapping_add(1);
        let id = self.next_id;
        let seed = (id as u32).wrapping_mul(0x9e37_79b9)
            ^ (start_ms as u32)
            ^ origin_game.x.to_bits()
            ^ origin_game.y.to_bits().rotate_left(11);
        self.events.push(ExplosionEvent {
            id,
            kind,
            origin_game,
            scale,
            start_ms,
            seed,
        });
    }
}
