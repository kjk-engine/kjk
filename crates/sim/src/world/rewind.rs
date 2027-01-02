//! A cell of a universe goes back to how it was before a tick.
//!
//! When two cells take the same thing in one tick, the second does the tick
//! again with the campaign that the first one left (`Universe`). It has to be
//! exactly the cell that it was. Its [`Snapshot`] has the characters, the
//! objects and most of the rest. A [`RewindPoint`] keeps what no snapshot has.
//!
//! The two together are everything that a cell has. When the origin of a cell
//! moves, every place in them moves, and the cell goes back to the result
//! ([`SimWorld::rebase`]).

use std::sync::Arc;

use bevy_ecs::prelude::*;
use sim_core::{Rebase, RigidXform};
use sim_world::craft::CraftState;
use sim_world::craft_history::CraftHistory;
use sim_world::factions::Allegiances;
use sim_world::{Clock, NextId, Undo};

use super::craft_repairs::FromInside;
use super::history::History;
use super::modes::ActiveSimModes;
use super::scripts::Scripts;
use super::{Module, SimWorld, party};
use crate::campaign::CampaignState;
use crate::campaign_merge;
use crate::events::KeptEvents;
use crate::hooks::Hooks;
use crate::instance::Instances;
use crate::notice::Notices;
use crate::script::{CampaignScriptState, State};
use crate::snapshot::Snapshot;

/// Defines a struct with one field for each of some resources of a world.
macro_rules! resources {
    ($(#[$meta:meta])* $name:ident { $($field:ident: $resource:ty,)+ }) => {
        $(#[$meta])*
        pub(super) struct $name {
            $($field: $resource,)+
        }

        impl $name {
            fn of(world: &World) -> Self {
                Self { $($field: world.resource::<$resource>().clone(),)+ }
            }

            pub(super) fn put_into(self, world: &mut World) {
                $(world.insert_resource(self.$field);)+
            }
        }
    };
}

resources! {
    /// What a snapshot does not have: the lists that one system leaves for
    /// another, and what the mods have yet to tell the host. A world made from
    /// a snapshot starts with the defaults. What a universe puts into a cell
    /// before each run of a tick is in [`Views`].
    #[derive(Default)]
    Beside {
        weapon_sets: super::sim_v7::ModWeaponSets,
        combat_log: super::sim_v7::ModCombatLogBuffer,
        feedback: super::sim_v7::ModFloatingFeedbackBuffer,
        exchanges: super::sim_v7::ModCombatExchangeBuffer,
        classic: sim_world::ClassicStepView,
        overlay: sim_world::CampaignOverlay,
        inputs: super::Inputs,
        seat_inputs: sim_world::SeatInputs,
        seat_actions: sim_world::SeatActions,
        bumped: super::Bumped,
        holster_keys: super::GrenadeHolsterKeys,
        driven: super::Driven,
        torsos: sim_world::TorsoSent,
        hits: super::Hits,
        heals: sim_world::Heals,
        helped: sim_world::Helped,
        blades: sim_world::Blades,
        casts: sim_world::Casts,
        opened: super::scripts::Opened,
        blocked: super::scripts::Blocked,
        closed: super::scripts::Closed,
        clicked: super::scripts::Clicked,
        used: super::scripts::Used,
        spells_at: super::scripts::SpellsAt,
        script_casts: super::scripts::Casts,
        shaped_casts: super::scripts::ShapedCasts,
        stand_ins: super::scripts::StandIns,
        let_go: super::scripts::LetGo,
        ordered: super::scripts::Ordered,
        spent: super::scripts::Spent,
        item_talents: super::scripts::ItemTalents,
        feat_talents: super::scripts::FeatTalents,
        weapon_swaps: super::scripts::WeaponSwaps,
        rounds: super::scripts::Rounds,
        states_ended: super::scripts::StatesEnded,
        move_meter: super::scripts::MoveMeter,
        containers: super::containers::Containers,
        locks: super::locks::Locks,
        battering: super::objects::Battering,
        battered: super::objects::Battered,
        shot_traps: super::traps::Shot,
        struck: super::minigame::Struck,
        presses: super::covert::Presses,
        launched: super::remote::Launched,
        reviving: super::falls::Reviving,
        embattled: party::Embattled,
        asked: party::Asked,
        refused: party::Refused,
        leaving: party::Leaving,
        phantoms: super::drivers::Phantoms,
        door_shut: super::shut_in::DoorShut,
        craft_history: CraftHistory,
    }
}

impl Rebase for Beside {
    fn rebase(&mut self, way: RigidXform) {
        self.overlay.rebase(way);
        self.hits.rebase(way);
        self.blades.rebase(way);
        self.casts.rebase(way);
        self.script_casts.0.rebase(way);
        self.shaped_casts.0.rebase(way);
        self.craft_history.rebase(way);
        self.stand_ins.0.rebase(way);
        for (_, at) in &mut self.launched.0 {
            way.move_metres(at);
        }
    }
}

resources! {
    /// What a world made from a snapshot works out again, or has only in part.
    Exact {
        clock: Clock,
        ids: NextId,
        modes: ActiveSimModes,
        party: party::PartyState,
        held: super::scene::Held,
        hold: sim_world::ConversationHold,
        leader: sim_world::PartyLeader,
        reputation: sim_world::FactionReputation,
        regard: sim_world::BashableRegard,
        mines: sim_world::ShootableMines,
        strikes: sim_world::SceneStrikes,
    }
}

resources! {
    /// What a universe tells a cell before each run of a tick. A world made from a
    /// snapshot has the defaults, such as the gravity and the air of its level in
    /// place of those of its cell. A tick only reads all of this, apart from the
    /// repairs, which it takes. So a cell that goes back keeps what it has.
    Views {
        people: sim_world::UniversePartyView,
        neighbors: sim_world::PortalNeighborView,
        physics: sim_world::craft::CellPhysics,
        insides: super::craft_seats::Insides,
        late: super::craft_seats::Late,
        place: super::craft_facts::CellPlace,
        own_ship: super::craft_facts::OwnShip,
        repairs: FromInside,
    }
}

/// A cell as it was before a tick ([`crate::CellWorld::rewind_point`]).
pub struct RewindPoint {
    snapshot: Arc<Snapshot>,
    /// The area's objects. The snapshot only has the names of their templates,
    /// and the cell's level lacks those of a character from another module.
    instances: Instances,
    /// Without the campaign's half of the state.
    scripts: Scripts,
    /// What the campaign's half has of this cell alone.
    allegiances: Option<Arc<Allegiances>>,
    exact: Exact,
    beside: Beside,
    /// The only one of the [`Views`] that a tick changes.
    repairs: FromInside,
    /// How many notices waited for the host.
    notices: usize,
    /// How many events of mods waited for the host ([`KeptEvents`]).
    kept_events: usize,
    /// The poses that the tick writes over.
    poses: Undo,
}

impl SimWorld {
    /// This world as it is before `tick`, its next one. `snapshot` was taken of
    /// it as it is now.
    pub(crate) fn rewind_point(&mut self, tick: u64, snapshot: Arc<Snapshot>) -> RewindPoint {
        let world = &mut self.world;
        let known = &world.resource::<Scripts>().state.reputation;
        let allegiances = known.allegiances.clone();
        let scripts = world.resource_mut::<Scripts>().without_campaign();
        RewindPoint {
            snapshot,
            allegiances,
            instances: world.resource::<Module>().instances.clone(),
            scripts,
            exact: Exact::of(world),
            beside: Beside::of(world),
            repairs: world.resource::<FromInside>().clone(),
            notices: world.resource::<Notices>().0.len(),
            kept_events: (world.resource::<KeptEvents>().0.as_ref()).map_or(0, Vec::len),
            poses: world.resource::<History>().before(tick),
        }
    }

    /// Takes the last tick back. The campaign was `had` before that tick, and
    /// this world needs the one it goes on with next ([`Self::go_on_with`]). The
    /// scripts' report still tells of the tick, because it is no state. What
    /// happened as the world loaded stays as well, and so does what the universe
    /// told the world.
    pub(crate) fn put_back(&mut self, point: RewindPoint, had: &CampaignScriptState) {
        let views = Views {
            repairs: point.repairs.clone(),
            ..Views::of(&self.world)
        };
        self.put_back_without_views(point, had);
        views.put_into(&mut self.world);
    }

    /// [`Self::put_back`] for a world that the universe has yet to tell about its cell.
    fn put_back_without_views(&mut self, point: RewindPoint, had: &CampaignScriptState) {
        let mut history = (self.world.remove_resource::<History>()).expect("a world has a history");
        let mut notices = std::mem::take(&mut self.world.resource_mut::<Notices>().0);
        let report = std::mem::take(&mut self.world.resource_mut::<Scripts>().report);
        let arrival = std::mem::take(&mut self.world.resource_mut::<Module>().arrival);
        let level = self.level().clone();
        self.restore_with(&point.snapshot, &level, &point.instances);
        self.world.resource_mut::<Module>().arrival = arrival;

        history.undo(point.poses);
        // A tick only adds notices and events.
        notices.truncate(point.notices);
        if let Some(kept) = &mut self.world.resource_mut::<KeptEvents>().0 {
            kept.truncate(point.kept_events);
        }
        let mut scripts = point.scripts;
        let (_, cell) = std::mem::take(&mut scripts.state).split_campaign_cell();
        scripts.state = State::join_campaign_cell(had.clone(), cell);
        if point.allegiances.is_some() {
            let known = scripts.state.reputation.with_allegiances(point.allegiances);
            scripts.state.reputation = Arc::new(known);
        }
        scripts.report = report;
        point.exact.put_into(&mut self.world);
        point.beside.put_into(&mut self.world);
        self.world.insert_resource(history);
        self.world.insert_resource(Notices(notices));
        self.world.insert_resource(scripts);
    }

    /// Puts the campaign into this world, which has done a tick less than the
    /// campaign has.
    pub(crate) fn go_on_with(&mut self, campaign: &CampaignState) {
        let clock = *self.world.resource::<Clock>();
        campaign_merge::publish(campaign, &mut self.world);
        self.world.insert_resource(clock);
    }

    /// Moves every place of this world along `way`, because the origin of its
    /// cell moved. Those of the `campaign` have moved already. An error says
    /// which row of a mod component cannot move, and then nothing has changed.
    pub(crate) fn rebase(
        &mut self,
        way: RigidXform,
        campaign: &CampaignState,
    ) -> Result<(), String> {
        let mut snapshot = self.snapshot();
        let lost = |craft: &CraftState| craft.body.is_some_and(|body| !body.reaches(way));
        if let Some((id, _)) = snapshot.crafts.iter().find(|(_, craft)| lost(craft)) {
            return Err(format!("the craft {} would be too far away", id.0));
        }
        let hooks = self.world.resource::<Hooks>();
        let sections = [
            &mut snapshot.mod_components,
            &mut snapshot.authority_components,
        ];
        for sections in sections.into_iter().filter(|rows| !rows.is_empty()) {
            hooks.rebase_rows(sections, way)?;
        }
        snapshot.rebase(way);
        self.world.resource_mut::<History>().rebase(way);
        let next = self.world.resource::<Clock>().tick + 1;
        let mut point = self.rewind_point(next, Arc::new(snapshot));
        point.scripts.state.rebase(way);
        point.beside.rebase(way);
        // The views have places from before the move. The universe makes new ones
        // before the next tick.
        self.put_back_without_views(point, &campaign.scripts);
        self.go_on_with(campaign);
        for (_, notice) in &mut self.world.resource_mut::<Notices>().0 {
            notice.rebase(way);
        }
        Ok(())
    }
}
