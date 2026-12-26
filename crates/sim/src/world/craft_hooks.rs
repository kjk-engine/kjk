//! The functions of mods that have turns for crafts: those that work for parts and those that
//! plan for AI pilots.
//!
//! All of them run at the end of the tick, on the authority only, and share the fuel
//! [`MOST_FUEL_OF_CRAFTS`]. When something has its turn follows from the tick and the number of
//! the craft, so nothing about it has to be saved.

use bevy_ecs::prelude::{Resource, World};
use sim_core::craft::{CraftTally, MOST_FUEL_OF_CRAFTS};

use super::craft_systems::part_rules;
use super::mod_calls::Calls;
use super::mod_campaign::{Reader, Stores};
use super::{Clock, RuleBookRes, SeatsHeld, Static, craft_parts, craft_plans, state};
use crate::hooks::{Hooks, ModNoticeSink};
use crate::notice::{Notice, Notices};

/// What went wrong with the hooks of each mod for vehicles, by the number of the mod. It is in
/// no snapshot and in no save.
#[derive(Resource, Debug, Clone, Default)]
pub struct CraftTallies(pub std::collections::BTreeMap<u32, CraftTally>);

/// Lets the mods work for the parts and the pilots that have a turn. It is called on the authority
/// only, after the crafts did everything else in this tick.
pub(super) fn run(world: &mut World) {
    let clock = *world.resource::<Clock>();
    let level = world.resource::<Static>().0.clone();
    let catalog = &**level.vehicles();
    let hooks = world.resource::<Hooks>();
    let has_parts = !hooks.craft_parts.is_empty() && catalog.has_part_hooks();
    let has_plans = !hooks.craft_planners.is_empty() && catalog.has_planners();
    if clock.msec == 0 || !has_parts && !has_plans {
        return;
    }
    let (parts, planners) = (hooks.craft_parts.clone(), hooks.craft_planners.clone());
    let turns = match has_parts {
        true => {
            let rules = part_rules(&world.resource::<RuleBookRes>().0);
            craft_parts::due(world, catalog, &rules, clock)
        }
        false => Vec::new(),
    };
    let asked = match has_plans {
        true => craft_plans::due(world, catalog, clock),
        false => Vec::new(),
    };
    if turns.is_empty() && asked.is_empty() {
        return;
    }
    let moment = state::moment(world);
    let mut stores = Stores::taken_from(world);
    let mut tallies = std::mem::take(&mut *world.resource_mut::<CraftTallies>());
    let mut sink = ModNoticeSink::new();
    let plans = {
        let reader = Reader::new(vec![&*world]);
        let mut calls = Calls {
            campaign: &reader,
            stores: &mut stores,
            tallies: &mut tallies.0,
            sink: &mut sink,
            moment,
            seats: world.resource::<SeatsHeld>().0,
            fuel: 0,
            most_fuel: MOST_FUEL_OF_CRAFTS,
        };
        craft_parts::work(&mut calls, &parts, &turns);
        craft_plans::work(&mut calls, &planners, &asked)
    };
    stores.put_back(world);
    *world.resource_mut::<CraftTallies>() = tallies;
    craft_plans::settle(world, &plans);
    let mut out = world.resource_mut::<Notices>();
    for (seat, notice) in sink.drain() {
        out.0.push((seat, Notice::Mod(notice)));
    }
}
