//! Which fields of the types in this crate are places of a cell's frame.
//!
//! A character that crosses into another cell and a cell whose origin moves both
//! use this ([`Rebase`]). A type whose place is private has its `Rebase` beside
//! it instead.

use collision::Body;
use sim_core::{Rebase, RigidXform};

use crate::combat::ai::{Mind, YieldStep};
use crate::combat::fighter::Event;
use crate::combat::force::{ForceState, PendingCast};
use crate::combat::pace::Pace;
use crate::combat::troop::Troop;
use crate::combat::{Fighter, Hit, Hits, Missile};
use crate::ground_nav::{Goal, NavGoalEntry};
use crate::history::{Fence, Stand};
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

impl Rebase for MotionState {
    fn rebase(&mut self, way: RigidXform) {
        way.move_units(&mut self.origin);
        // Zero means that there was no jump.
        if self.takeoff_z != 0.0 {
            self.take_off_at(way.apply_z_units(self.takeoff_z));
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
        way.move_units(&mut self.goal);
        for at in [&mut self.waypoint, &mut self.next].into_iter().flatten() {
            way.move_units(at);
        }
        if let Some((_, [x, y])) = &mut self.bumped {
            [*x, *y, _] = way.apply_units([*x, *y, 0.0]);
        }
        self.link.rebase(way);
    }
}

impl Rebase for LinkCrossing {
    fn rebase(&mut self, way: RigidXform) {
        for at in [&mut self.leave, &mut self.land, &mut self.arc_start] {
            way.move_units(at);
        }
        self.arc_apex_units = way.apply_z_units(self.arc_apex_units);
    }
}

impl Rebase for Thrown {
    fn rebase(&mut self, way: RigidXform) {
        way.move_units(&mut self.at);
    }
}

impl Rebase for Trail {
    fn rebase(&mut self, way: RigidXform) {
        way.move_units(&mut self.muzzle);
    }
}

impl Rebase for Held {
    fn rebase(&mut self, way: RigidXform) {
        way.move_units(&mut self.point);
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

impl Rebase for Hit {
    fn rebase(&mut self, way: RigidXform) {
        if let Some(at) = &mut self.point {
            way.move_units(at);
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
            way.move_units(min);
            way.move_units(max);
        }
    }
}

impl Rebase for Blade {
    fn rebase(&mut self, way: RigidXform) {
        way.move_units(&mut self.muzzle);
        way.move_units(&mut self.tip);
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
        if let CampaignIntent::SetGlobalLocation { pos, .. } = self {
            way.move_metres(pos);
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
/// crate, which knows no frames.
pub(crate) fn rebase_body(body: &mut Body, way: RigidXform) {
    way.move_metres(&mut body.min);
    way.move_metres(&mut body.max);
}
