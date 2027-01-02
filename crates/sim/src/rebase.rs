//! Which fields of the types in this crate are places of a cell's frame.
//!
//! A character that crosses into another cell (`universe_crossing`) and a cell
//! whose origin moves (`SimWorld::rebase`) both use this ([`Rebase`]). A
//! character's fight and motion are types of `sim_world`, which has their half.

use std::sync::Arc;

use sim_core::hooks::ComponentPlaces;
use sim_core::{Rebase, RigidXform};
use sim_world::rebase::{turn_view, turn_yaw};

use crate::components::ComponentSection;
use crate::hooks::Hooks;
use crate::inventory::{Goods, Lying};
use crate::remains::{Bag, Corpse};
use crate::remote::Remote;
use crate::script::actions::{Action, Queued, Target};
use crate::script::effects::{Applied, Effect};
use crate::script::{Cast, Delayed, SkillUse, State};
use crate::snapshot::{Departing, EntityState, Snapshot};
use crate::world::Motion;
use crate::world::ground_nav::ForceLeapArc;

impl Rebase for EntityState {
    fn rebase(&mut self, way: RigidXform) {
        way.move_metres(&mut self.position);
        way.turn_kept(&mut self.velocity);
        self.player.rebase(way);
        self.fighter.rebase(way);
        self.missile.rebase(way);
    }
}

impl Rebase for Departing {
    fn rebase(&mut self, way: RigidXform) {
        self.entity.rebase(way);
    }
}

impl Rebase for Motion {
    fn rebase(&mut self, way: RigidXform) {
        way.move_metres(&mut self.position);
        way.turn_kept(&mut self.velocity);
    }
}

impl Rebase for Lying {
    fn rebase(&mut self, way: RigidXform) {
        way.move_metres(&mut self.at);
        self.yaw = turn_yaw(way, self.yaw);
    }
}

impl Rebase for Remote {
    fn rebase(&mut self, way: RigidXform) {
        way.move_metres(&mut self.at);
        way.move_metres(&mut self.bolt_to);
        way.turn_kept(&mut self.velocity);
        [self.pitch, self.yaw, _] = turn_view(way, [self.pitch, self.yaw, 0.0]);
    }
}

impl Rebase for ForceLeapArc {
    fn rebase(&mut self, way: RigidXform) {
        way.move_units(&mut self.start_origin);
        way.move_units(&mut self.land_origin);
        self.yaw_deg = turn_yaw(way, self.yaw_deg);
    }
}

/// The rows of mod components need the mods' own word for it
/// ([`Hooks::rebase_rows`]). What the party left in other modules belongs to
/// the frames of those modules.
impl Rebase for Snapshot {
    fn rebase(&mut self, way: RigidXform) {
        self.entities.rebase(way);
        self.departing.rebase(way);
        self.remotes.rebase(way);
        self.force_leaps.rebase(way);
        for (_, goal) in &mut self.mod_nav_goals {
            goal.rebase(way);
        }
        for (_, goal) in &mut self.mod_facing_goals {
            goal.rebase(way);
        }
        for (_, link) in &mut self.link_crossings {
            link.rebase(way);
        }
        for (_, craft) in &mut self.crafts {
            craft.rebase(way);
        }
        self.shots.retain(|shot| shot.reaches(way));
        for shot in &mut self.shots {
            shot.rebase(way);
        }
        if !self.goods.floor.is_empty() {
            Arc::make_mut(&mut self.goods).rebase(way);
        }
    }
}

impl Rebase for Goods {
    fn rebase(&mut self, way: RigidXform) {
        for (_, lying) in &mut self.floor {
            lying.rebase(way);
        }
    }
}

impl Rebase for Target {
    fn rebase(&mut self, way: RigidXform) {
        if let Target::Point(at, yaw) = self {
            way.move_metres(at);
            *yaw = turn_yaw(way, *yaw);
        }
    }
}

impl Rebase for Action {
    fn rebase(&mut self, way: RigidXform) {
        match self {
            Action::Move { to: target, .. }
            | Action::Jump { to: target }
            | Action::Cast { target, .. } => target.rebase(way),
            Action::RandomWalk { from, to } => {
                for at in [from, to].into_iter().flatten() {
                    way.move_metres(at);
                }
            }
            Action::Code { .. }
            | Action::Wait { .. }
            | Action::Animate { .. }
            | Action::Door { .. }
            | Action::Lock { .. }
            | Action::UseObject { .. }
            | Action::Bash { .. }
            | Action::Attack { .. }
            | Action::Talent { .. }
            | Action::Converse { .. }
            | Action::Hold { .. }
            | Action::Pause { .. }
            | Action::SwitchWeapons
            | Action::Instant { .. }
            | Action::Surrender
            | Action::Bark { .. }
            | Action::Sound { .. }
            | Action::FollowOwner { .. }
            | Action::Follow { .. }
            | Action::PickUp { .. }
            | Action::PutDown { .. }
            | Action::EnterSeat { .. }
            | Action::LeaveSeat => {}
        }
    }
}

impl Rebase for Queued {
    fn rebase(&mut self, way: RigidXform) {
        self.action.rebase(way);
    }
}

impl Rebase for Effect {
    fn rebase(&mut self, way: RigidXform) {
        match self {
            Effect::Pushed { from: Some(at) } => way.move_metres(at),
            Effect::Linked(parts) => parts.rebase(way),
            Effect::Marked(_, effect) => effect.rebase(way),
            _ => {}
        }
    }
}

impl Rebase for Applied {
    fn rebase(&mut self, way: RigidXform) {
        self.effect.rebase(way);
        if let Some(at) = &mut self.at {
            way.move_metres(at);
        }
    }
}

impl Rebase for Bag {
    fn rebase(&mut self, way: RigidXform) {
        way.move_metres(&mut self.at);
    }
}

impl Rebase for Corpse {
    fn rebase(&mut self, way: RigidXform) {
        self.bag.rebase(way);
    }
}

impl Rebase for SkillUse {
    fn rebase(&mut self, way: RigidXform) {
        way.move_metres(&mut self.from);
    }
}

impl Rebase for Cast {
    fn rebase(&mut self, way: RigidXform) {
        way.move_metres(&mut self.at);
    }
}

impl Rebase for Delayed {
    fn rebase(&mut self, way: RigidXform) {
        self.spell.rebase(way);
    }
}

/// The cell's half of the state. The location globals (`State::places`) are the
/// campaign's, and each names its own cell (`Universe::rebase_frame`).
impl Rebase for State {
    fn rebase(&mut self, way: RigidXform) {
        for goal in self.goals.values_mut() {
            goal.rebase(way);
        }
        for corpse in self.corpses.values_mut() {
            corpse.rebase(way);
        }
        for queue in self.actions.values_mut() {
            queue.rebase(way);
        }
        for (at, facing) in &mut self.locations {
            way.move_metres(at);
            *facing = turn_yaw(way, *facing);
        }
        for skill_use in self.skill_uses.values_mut() {
            skill_use.rebase(way);
        }
        for (_, lying) in self.floor.values_mut() {
            lying.rebase(way);
        }
        self.delayed.rebase(way);
        self.effects.rebase(way);
        self.applied.rebase(way);
    }
}

impl Hooks {
    /// Where the rows of `section` store places.
    fn places_in(&self, section: &ComponentSection) -> &ComponentPlaces {
        (self.components.iter())
            .find(|known| {
                known.mod_id == section.mod_id && known.component_id == section.component_id
            })
            .and_then(|known| {
                self.component_places
                    .get(&(known.mod_index, known.local_index))
            })
            .unwrap_or(&ComponentPlaces::Unknown)
    }

    /// Moves the places in all rows of `sections` along `way`. The error names
    /// the first component with a row that cannot move. The rows before it have
    /// moved by then.
    pub(crate) fn rebase_rows(
        &self,
        sections: &mut [ComponentSection],
        way: RigidXform,
    ) -> Result<(), String> {
        for section in sections {
            let places = self.places_in(section);
            for (_, row) in &mut section.rows {
                places.rebase(row, way).map_err(|why| {
                    let (mod_id, component_id) = (&section.mod_id, &section.component_id);
                    format!("the rows of the component {mod_id}:{component_id} cannot move: {why}")
                })?;
            }
        }
        Ok(())
    }

    /// Moves the places in the rows of a character that crosses into another
    /// cell along `way`. A component that does not declare its places keeps its
    /// rows as they are. A row with a place that does not fit into it any more
    /// is dropped, and the character starts without it.
    pub(crate) fn rebase_crossing_rows(&self, sections: &mut [ComponentSection], way: RigidXform) {
        for section in sections {
            let places = self.places_in(section);
            if *places != ComponentPlaces::Unknown {
                (section.rows).retain_mut(|(_, row)| places.rebase(row, way).is_ok());
            }
        }
    }
}
