//! Which fields of the types in this crate are places of a cell's frame.
//!
//! A character that crosses into another cell and a cell whose origin moves both
//! use this ([`Rebase`]). A type whose place is private has its `Rebase` beside
//! it instead.
//!
//! The inside of a ship turns with the ship. Who crosses between two cells with
//! different axes keeps its direction in the universe, so directions, velocities
//! and the angles of views turn too. A character stays upright in the cell that
//! it enters.

use collision::Body;
use collision::trig::{angle_vectors, atan2_deg};
use sim_core::{Rebase, RigidXform};

use crate::combat::ai::{Mind, YieldStep};
use crate::combat::fighter::Event;
use crate::combat::force::{ForceState, PendingCast};
use crate::combat::idle::Rest;
use crate::combat::pace::Pace;
use crate::combat::troop::Troop;
use crate::combat::{Fighter, Hit, Hits, Missile};
use crate::ground_nav::{FacingGoalEntry, Goal, NavGoalEntry};
use crate::history::{Fence, Stand};
use crate::math::Vec3;
use crate::motion::MotionState;
use crate::notice::Notice;
use crate::saber::blades::{Sweep, Trail};
use crate::saber::grace::Held;
use crate::saber::sweep::{Contact, Swing};
use crate::saber::{Blades, SaberState, Thrown};
use crate::skeleton::Blade;
use crate::step::Placed;
use crate::universe_views::{CampaignIntent, CampaignOverlay};
use crate::walk::{LinkCrossing, Walker};
use crate::world::{Casts, SpellCast};

/// The angles `view` (pitch, yaw and roll, in degrees) of somebody who looks the
/// same way in the frame that `way` leads to. The roll stays, because the
/// character is upright in both.
pub fn turn_view(way: RigidXform, view: Vec3) -> Vec3 {
    if !way.turns() {
        return view;
    }
    let (forward, _, up) = angle_vectors([view[0], view[1], 0.0]);
    let [x, y, z] = way.turn(forward);
    let flat = (x * x + y * y).sqrt();
    // Who looks straight up or down there has the top of the head to go by.
    let [x, y] = match flat > STRAIGHT {
        true => [x, y],
        false => {
            let up = way.turn(up);
            let sign = if z > 0.0 { -1.0 } else { 1.0 };
            [sign * up[0], sign * up[1]]
        }
    };
    [-atan2_deg(z, flat), atan2_deg(y, x), view[2]]
}

/// The heading `yaw`, in degrees from the X axis, in the frame that `way` leads
/// to.
pub fn turn_yaw(way: RigidXform, yaw: f32) -> f32 {
    turn_view(way, [0.0, yaw, 0.0])[1]
}

/// Who looks closer to straight up or down than this has no heading. It is the
/// sine of the angle.
const STRAIGHT: f32 = 1e-3;

impl Rebase for MotionState {
    fn rebase(&mut self, way: RigidXform) {
        // Zero means that there was no jump.
        if self.takeoff_z != 0.0 {
            self.take_off_at(way.apply_z_units(self.origin, self.takeoff_z));
        }
        way.move_units(&mut self.origin);
        way.turn_kept(&mut self.velocity);
        if way.turns() {
            // In `ground_nav` the body turns apart from the heading of its
            // commands (`MotionState::heading`), so each turns by itself.
            let view = turn_view(way, self.view);
            self.set_view(turn_view(way, self.heading()));
            self.view = view;
        }
    }
}

impl Rebase for Placed {
    fn rebase(&mut self, way: RigidXform) {
        way.move_metres(&mut self.0);
    }
}

impl Rebase for Missile {
    fn rebase(&mut self, way: RigidXform) {
        way.move_units(&mut self.base);
        way.turn_kept(&mut self.velocity);
    }
}

impl Rebase for Fighter {
    fn rebase(&mut self, way: RigidXform) {
        self.mind.rebase(way);
        self.saber.rebase(way);
        self.swing.rebase(way);
        self.trails.rebase(way);
        self.grace.rebase(way);
        self.events.rebase(way);
        self.force.rebase(way);
        self.rest.rebase(way);
    }
}

impl Rebase for Rest {
    fn rebase(&mut self, way: RigidXform) {
        self.view = turn_view(way, self.view);
    }
}

impl Rebase for SaberState {
    fn rebase(&mut self, way: RigidXform) {
        self.thrown.rebase(way);
    }
}

impl Rebase for ForceState {
    fn rebase(&mut self, way: RigidXform) {
        self.pending_cast.rebase(way);
    }
}

impl Rebase for Swing {
    fn rebase(&mut self, way: RigidXform) {
        self.contacts.rebase(way);
    }
}

impl Rebase for Contact {
    fn rebase(&mut self, way: RigidXform) {
        way.move_units(&mut self.point);
        way.turn_kept(&mut self.direction);
    }
}

impl Rebase for Mind {
    fn rebase(&mut self, way: RigidXform) {
        self.walker.rebase(way);
        self.yield_step.rebase(way);
        if let Some((at, _)) = &mut self.last_seen {
            way.move_units(at);
        }
        self.pace.rebase(way);
        self.troop.rebase(way);
    }
}

impl Rebase for YieldStep {
    fn rebase(&mut self, way: RigidXform) {
        way.move_units(&mut self.to);
    }
}

impl Rebase for Pace {
    fn rebase(&mut self, way: RigidXform) {
        if let Some(at) = &mut self.hide_at {
            way.move_units(at);
        }
    }
}

impl Rebase for Troop {
    fn rebase(&mut self, way: RigidXform) {
        if let Some(at) = &mut self.spot {
            way.move_units(at);
        }
    }
}

impl Rebase for Walker {
    fn rebase(&mut self, way: RigidXform) {
        // Its height is not kept. It was about as high as the goal.
        if let Some((_, [x, y])) = &mut self.bumped {
            [*x, *y, _] = way.apply_units([*x, *y, self.goal[2]]);
        }
        way.move_units(&mut self.goal);
        for at in [&mut self.waypoint, &mut self.next].into_iter().flatten() {
            way.move_units(at);
        }
        self.link.rebase(way);
    }
}

impl Rebase for LinkCrossing {
    fn rebase(&mut self, way: RigidXform) {
        self.arc_apex_units = way.apply_z_units(self.arc_start, self.arc_apex_units);
        for at in [&mut self.leave, &mut self.land, &mut self.arc_start] {
            way.move_units(at);
        }
    }
}

impl Rebase for Thrown {
    fn rebase(&mut self, way: RigidXform) {
        way.move_units(&mut self.at);
        way.turn_kept(&mut self.velocity);
    }
}

impl Rebase for Trail {
    fn rebase(&mut self, way: RigidXform) {
        way.move_units(&mut self.muzzle);
        way.turn_kept(&mut self.direction);
    }
}

impl Rebase for Held {
    fn rebase(&mut self, way: RigidXform) {
        way.move_units(&mut self.point);
        way.turn_kept(&mut self.direction);
    }
}

impl Rebase for Event {
    fn rebase(&mut self, way: RigidXform) {
        self.at = self.point().map(|at| Event::units(way.apply_units(at)));
    }
}

impl Rebase for PendingCast {
    fn rebase(&mut self, way: RigidXform) {
        self.at_bits = way.apply_metres(self.at()).map(f32::to_bits);
    }
}

impl Rebase for Goal {
    fn rebase(&mut self, way: RigidXform) {
        way.move_units(&mut self.point);
    }
}

impl Rebase for NavGoalEntry {
    fn rebase(&mut self, way: RigidXform) {
        self.goal.rebase(way);
    }
}

impl Rebase for FacingGoalEntry {
    fn rebase(&mut self, way: RigidXform) {
        self.yaw_deg = turn_yaw(way, self.yaw_deg);
    }
}

impl Rebase for Hit {
    fn rebase(&mut self, way: RigidXform) {
        if let Some(at) = &mut self.point {
            way.move_units(at);
        }
        if let Some(direction) = &mut self.direction {
            way.turn_kept(direction);
        }
    }
}

impl Rebase for Hits {
    fn rebase(&mut self, way: RigidXform) {
        self.0.rebase(way);
    }
}

impl Rebase for SpellCast {
    fn rebase(&mut self, way: RigidXform) {
        way.move_metres(&mut self.at);
    }
}

impl Rebase for Casts {
    fn rebase(&mut self, way: RigidXform) {
        self.0.rebase(way);
    }
}

impl Rebase for Blades {
    fn rebase(&mut self, way: RigidXform) {
        for (_, min, max) in &mut self.0 {
            [*min, *max] = way.enclose_units([*min, *max]);
        }
    }
}

impl Rebase for Blade {
    fn rebase(&mut self, way: RigidXform) {
        way.move_units(&mut self.muzzle);
        way.move_units(&mut self.tip);
        way.turn_kept(&mut self.direction);
    }
}

impl Rebase for Sweep {
    fn rebase(&mut self, way: RigidXform) {
        self.before.rebase(way);
        self.now.rebase(way);
    }
}

impl Rebase for Fence {
    fn rebase(&mut self, way: RigidXform) {
        self.blades.rebase(way);
        self.guard.rebase(way);
    }
}

/// A cell only asks the campaign to remember its own places.
impl Rebase for CampaignIntent {
    fn rebase(&mut self, way: RigidXform) {
        if let CampaignIntent::SetGlobalLocation { pos, facing, .. } = self {
            way.move_metres(pos);
            *facing = turn_yaw(way, *facing);
        }
    }
}

impl Rebase for CampaignOverlay {
    fn rebase(&mut self, way: RigidXform) {
        self.intents.rebase(way);
    }
}

impl Rebase for Stand {
    fn rebase(&mut self, way: RigidXform) {
        way.move_units(&mut self.origin);
        self.yaw = turn_yaw(way, self.yaw);
    }
}

impl Rebase for Notice {
    fn rebase(&mut self, way: RigidXform) {
        if let Notice::Explosion(explosion) = self {
            explosion.rebase(way);
        }
    }
}

/// Moves a body that shots and blades meet. It is a type of the collision
/// crate, which knows no frames. A character is as tall and as wide in another
/// frame, because it is upright there too.
pub(crate) fn rebase_body(body: &mut Body, way: RigidXform) {
    if !way.turns() {
        way.move_metres(&mut body.min);
        way.move_metres(&mut body.max);
        return;
    }
    let half: Vec3 = std::array::from_fn(|axis| 0.5 * (body.max[axis] - body.min[axis]));
    let middle = way.apply_metres(std::array::from_fn(|axis| body.min[axis] + half[axis]));
    body.min = std::array::from_fn(|axis| middle[axis] - half[axis]);
    body.max = std::array::from_fn(|axis| middle[axis] + half[axis]);
}
