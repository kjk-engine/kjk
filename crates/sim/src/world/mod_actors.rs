//! Runs the functions of mods for the characters that have one of their components
//! (`sim_core::interact::ActorHook`), such as the state of a character in the middle of a move.
//!
//! They run once a tick on the authority, in real-time combat and in Classic combat alike. While
//! no character has such a component, nothing runs. The rows follow from the tables of the
//! components, so nothing about them has to be saved.

use std::collections::BTreeMap;

use bevy_ecs::prelude::{Resource, World};
use sim_core::craft::{CraftTally, ModHook};
use sim_core::interact::{
    ActorHook, ActorRow, MOST_ACTORS_OF_CALL, MOST_FUEL_OF_ACTORS, actor_state,
};
use sim_world::combat::sheet::flags;
use sim_world::components::ModComponentTables;
use sim_world::creature_model;

use super::mod_calls::Calls;
use super::mod_campaign::{Reader, Stores};
use super::{Clock, Fighting, Id, Object, PlayerSheet, SeatsHeld, mod_systems, sheet_of, state};
use crate::hooks::{Hooks, ModNoticeSink};
use crate::notice::{Notice, Notices};

/// What the hooks of each mod for characters missed, and what went wrong with them, by the number
/// of the mod. It is in no snapshot and in no save.
#[derive(Resource, Debug, Clone, Default)]
pub struct ActorTallies(pub BTreeMap<u32, CraftTally>);

/// Lets the mods work for the characters that have one of their components. While a pause or a
/// conversation stops the world, nothing runs.
pub(super) fn run(world: &mut World) {
    let clock = *world.resource::<Clock>();
    let hooks = &world.resource::<Hooks>().actors;
    if hooks.is_empty() || clock.msec == 0 || mod_systems::is_held(world) {
        return;
    }
    let hooks = hooks.clone();
    let turns: Vec<Vec<ActorRow>> = hooks.iter().map(|of| rows_of(world, of)).collect();
    if turns.iter().all(Vec::is_empty) {
        return;
    }
    let moment = state::moment(world);
    let mut stores = Stores::taken_from(world);
    let mut tallies = std::mem::take(&mut *world.resource_mut::<ActorTallies>());
    let mut sink = ModNoticeSink::new();
    {
        let reader = Reader::new(vec![&*world]);
        let mut calls = Calls {
            campaign: &reader,
            stores: &mut stores,
            tallies: &mut tallies.0,
            sink: &mut sink,
            moment,
            seats: world.resource::<SeatsHeld>().0,
            fuel: 0,
            most_fuel: MOST_FUEL_OF_ACTORS,
        };
        // Another mod is the first one in the next tick, so all of them have turns when the fuel
        // does not last for everybody.
        let first = usize::try_from(clock.tick).unwrap_or(0) % hooks.len();
        for nth in (first..hooks.len()).chain(0..first) {
            calls.each(
                &hooks[nth],
                (&turns[nth], MOST_ACTORS_OF_CALL),
                |hook, rows, cx| hook.on_actors(clock.msec, rows, cx),
            );
        }
    }
    stores.put_back(world);
    *world.resource_mut::<ActorTallies>() = tallies;
    let mut out = world.resource_mut::<Notices>();
    for (seat, notice) in sink.drain() {
        out.0.push((seat, Notice::Mod(notice)));
    }
}

/// The characters here that have a component which the hook wants, sorted by their numbers.
fn rows_of(world: &World, of: &ModHook<dyn ActorHook>) -> Vec<ActorRow> {
    let tables = world.resource::<ModComponentTables>();
    let mut wanted: Vec<(u32, u32)> = Vec::new();
    for component in of.hook.components() {
        let rows = tables
            .index_of(of.mod_index, *component)
            .and_then(|table| tables.table_rows(table));
        let rows = rows.unwrap_or(&[]).iter();
        wanted.extend(rows.map(|(who, _)| (who.0, u32::from(*component))));
    }
    if wanted.is_empty() {
        return Vec::new();
    }
    wanted.sort_unstable();
    let now = world.resource::<Clock>().time_ms;
    let Some(mut people) =
        world.try_query::<(&Id, &Fighting, Option<&PlayerSheet>, Option<&Object>)>()
    else {
        return Vec::new();
    };
    let states = people.iter(world).filter_map(|(id, of, sheet, object)| {
        let nth = wanted.partition_point(|(who, _)| *who < id.0.0);
        let is_wanted = wanted.get(nth).is_some_and(|(who, _)| *who == id.0.0);
        is_wanted.then(|| (id.0.0, state_of(&of.0, (sheet, object), now)))
    });
    let states: BTreeMap<u32, u32> = states.collect();
    // A component of a door or of a ship is no character.
    let rows = wanted.into_iter().filter_map(|(who, component)| {
        Some(ActorRow {
            who,
            component,
            state: *states.get(&who)?,
            reserved: 0,
        })
    });
    rows.collect()
}

/// How a character is, as `sim_core::interact::actor_state` says it.
pub(super) fn state_of(
    fighter: &sim_world::Fighter,
    (sheet, object): (Option<&PlayerSheet>, Option<&Object>),
    now: u64,
) -> u32 {
    let of_sheet = sheet_of(sheet, object).flags;
    let bits = [
        (fighter.alive(), actor_state::ALIVE),
        (fighter.unconscious(), actor_state::UNCONSCIOUS),
        (fighter.is_held(), actor_state::HELD),
        (fighter.covert.stealth, actor_state::STEALTH),
        (fighter.combat_until > now, actor_state::IN_COMBAT),
        (of_sheet & flags::KEPT != 0, actor_state::PROTECTED),
        (of_sheet & flags::DROID != 0, actor_state::DROID),
        (creature_model(object), actor_state::BEAST),
    ];
    let set = bits.iter().filter(|(is_so, _)| *is_so);
    set.fold(0, |all, (_, bit)| all | bit)
}
