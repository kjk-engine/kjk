//! What an AI pilot does about a fight as a whole.
//!
//! A pilot can fight on, flee, leave the cargo behind, surrender or call for help. The
//! simulation asks [`crate::PilotModel::decide`] with a [`Situation`], and so does the quick
//! calculation of fights that no player sees. Both therefore choose in the same way.

use sim_world::craft::{Cargo, Choice, CraftSystems};

use crate::catalog::VehicleCatalog;

/// How a fight stands for one ship.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Situation {
    /// The share of its hull points that is left, from 0 to 1.
    pub hull: f32,
    /// How strong its own side is, as a share of both sides together. With 0.5 both are
    /// equally strong. Without an enemy it is 1.
    pub odds: f32,
    /// How fast it is with its boost, compared with the fastest enemy. With 1 both are
    /// equally fast.
    pub speed: f32,
    pub cargo: Cargo,
    /// Whether somebody could come to help who attacks nobody yet.
    pub has_friends: bool,
    /// Whether it has called for help in this fight.
    pub has_called: bool,
    /// What it chose last.
    pub now: Choice,
}

impl VehicleCatalog {
    /// How strong a craft is: the square root of the damage that its guns can do in a
    /// second times the points that it can lose. The strengths of the ships of a group can
    /// be added. A group of two then stands up to a single ship that has twice the damage
    /// and twice the points of each of them.
    pub fn strength(&self, systems: &CraftSystems) -> f32 {
        let guns = (systems.parts.iter())
            .filter(|part| part.integrity > 0)
            .filter_map(|part| self.gun(part.part));
        let per_s: f32 = guns
            .map(|gun| {
                f32::from(gun.shot.record.damage) * 1_000.0 / f32::from(gun.interval_ms.max(1))
            })
            .sum();
        let shields: i32 = systems.shields.iter().sum();
        let points = systems.hull.saturating_add(shields).max(0) as f32;
        (per_s * points).sqrt()
    }
}
