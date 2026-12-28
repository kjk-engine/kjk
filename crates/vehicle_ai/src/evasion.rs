//! How a pilot gets out of the line of fire.
//!
//! An enemy that is behind the ship and points its nose at it is about to fire. A pilot whose
//! record has a pattern leaves its target then for some time. It flies on, and its way swings
//! around the straight line. The swing follows from the time of the cell and the number of the
//! craft alone, so a client that runs ahead of the host flies the same way.

use collision::trig::sin_cos_deg;
use sim_core::SimId;
use sim_core::math::{Vec3, add, dot, scale};
use sim_core::quat::cross;
use sim_core::rng::mix64;
use vehicle_api::PilotView;

use crate::flying::length;

/// The words of the key `evade`.
pub(crate) const PATTERNS: [&str; 4] = ["none", "weave", "spiral", "jink"];

/// The places of the patterns in [`PATTERNS`].
const SPIRAL: usize = 2;
const JINK: usize = 3;

/// The cosine of the angle in front of the pilot in which an enemy does not count as behind it.
const IN_FRONT: f32 = 0.5;

/// How a pilot evades.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Evasion {
    /// The place in [`PATTERNS`].
    pub pattern: usize,
    /// How close an enemy has to be.
    pub reach_m: f32,
    /// How far the nose of the enemy can point past the ship, in degrees.
    pub angle_deg: f32,
    /// How far the way swings, in degrees.
    pub turn_deg: f32,
    /// How long one swing takes.
    pub swing_ms: u64,
}

impl Evasion {
    /// Whether an enemy is behind the pilot and points its nose at it.
    pub fn is_needed(&self, view: &PilotView<'_>) -> bool {
        let own = &view.own.body;
        let nose = own.rot.turn_f32([1.0, 0.0, 0.0]);
        let least = sin_cos_deg(self.angle_deg).1;
        let foes = view.others.iter();
        foes.filter(|craft| craft.is_foe && !craft.is_disabled)
            .any(|foe| {
                let way = own.pos.minus(foe.body.pos);
                let far = length(way);
                let theirs = foe.body.rot.turn_f32([1.0, 0.0, 0.0]);
                far <= self.reach_m
                    && dot(theirs, way) >= least * far
                    && -dot(nose, way) < IN_FRONT * far
            })
    }

    /// The direction `way` as the craft `id` flies it at `now_ms`.
    pub fn swung(&self, way: Vec3, id: SimId, now_ms: u64) -> Vec3 {
        let far = length(way);
        if far <= f32::MIN_POSITIVE {
            return way;
        }
        let ahead = scale(way, 1.0 / far);
        let level = [ahead[1], -ahead[0], 0.0];
        let wide = length(level);
        // Who flies straight up has no side that is level.
        let side = match wide > 0.01 {
            true => scale(level, 1.0 / wide),
            false => [1.0, 0.0, 0.0],
        };
        let up = cross(side.map(f64::from), ahead.map(f64::from)).map(|part| part as f32);
        // Ships that fly together do not all swing to the same side.
        let now = now_ms + mix64(u64::from(id.0)) % self.swing_ms;
        let [across, high] = match self.pattern {
            JINK => {
                let step = now / (self.swing_ms / 2).max(1);
                let turn = mix64(step ^ (u64::from(id.0) << 32)) % 360;
                let (sin, cos) = sin_cos_deg(turn as f32);
                [sin, cos]
            }
            pattern => {
                let share = (now % self.swing_ms) as f32 / self.swing_ms as f32;
                let (sin, cos) = sin_cos_deg(360.0 * share);
                [sin, if pattern == SPIRAL { cos } else { 0.0 }]
            }
        };
        let (sin, cos) = sin_cos_deg(self.turn_deg);
        let off = add(scale(side, across), scale(up, high));
        scale(add(scale(ahead, cos), scale(off, sin)), far)
    }
}
