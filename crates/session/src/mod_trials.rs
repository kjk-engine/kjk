//! Runs the code of mods for a moment, so that `kjk mod check` can say which functions use more
//! than half of the fuel that one call may use. A later version of the module host can count more
//! fuel for the same work, so a mod needs that room.
//!
//! The trials are short, and they do not know what a mod waits for. A function that does its
//! work only in a real game can use more there. The game writes the same words into its log then,
//! and the console command `mods costs` shows them.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use collision::BoxWorld;
use sim::hooks::ModHooks as _;
use sim::motion::AnimTable;
use sim::{Level, StepReason, TickInput, Universe, WorldConfig};
use sim_core::cold_cx::DeferredModEvent;
use sim_core::costs::{Heavy, heavy_calls, join_heavy};
use sim_core::events::{ENGINE, ENGINE_PRIORITY};
use sim_core::hooks::{ComponentSize, EntityKind};
use sim_core::prices::{MOST_ROWS_OF_CALL, PriceAsk, PriceRow};
use sim_core::universe::{CellFrame, CellKind, GravityField};
use sim_core::{CellId, CraftPos, DetQuat, InternId, Medium, PartInstanceId};
use sim_world::combat::sheet::factions;
use sim_world::craft::{CraftPilot, RigidState};
use vehicle_api::VehicleCatalog;

use crate::mod_campaign::{OF_SYSTEMS, TICK_MS, empty_area, no_scripts};
use crate::mod_hooks::ProfileMods;

/// The most vehicles that one trial has on each side.
const MOST_VEHICLES: usize = 8;
/// How long the vehicles of a trial fight.
const FIGHT_TICKS: u64 = 10 * 1_000 / TICK_MS as u64;
/// How far a vehicle is from its enemy at the beginning, and from the next pair, in metres.
const APART_M: f64 = 400.0;
/// A pilot of kjk, for a mod that has no pilot of its own.
const PILOT: &str = "kjk.vehicles:pilot/regular";

/// What the functions of each mod used at the most.
type ByMod = BTreeMap<String, Heavy>;

fn add(all: &mut ByMod, costs: Vec<sim::events::ModCost>) {
    for mut cost in costs {
        // `mod_campaign::tried` tells of the systems.
        (cost.heavy).retain(|function, _| !OF_SYSTEMS.contains(function));
        join_heavy(all.entry(cost.mod_id).or_default(), cost.heavy);
    }
}

fn warnings(all: &ByMod) -> Vec<String> {
    let of = |(id, heavy): (&String, &Heavy)| {
        let calls = heavy_calls(heavy).into_iter();
        calls
            .map(|text| format!("{id}: {text}"))
            .collect::<Vec<_>>()
    };
    all.iter().flat_map(of).collect()
}

/// Calls the functions of `mods` that hear events, that change prices and that work for
/// characters, in an empty area with one player. Each mod hears every event that it asks for once,
/// without the facts of the event. The player gets one row of each component for characters. A
/// store has as many goods as one call can have.
pub fn calls_tried(mods: &Arc<ProfileMods>) -> Result<Vec<String>, String> {
    let mut world = empty_area(mods)?;
    let mut input = TickInput::default();
    input.insert(sim::Seat(0), sim::Command::default());
    let mut tick = 1;
    let mut step = |world: &mut sim::SimWorld| {
        world.advance_only(tick, &input, TICK_MS, StepReason::Authority);
        tick += 1;
        tick
    };
    step(&mut world);
    let first = world.snapshot();
    let player = (first.body(sim::Seat(0)))
        .ok_or("The empty area has no player")?
        .id;

    let hooks = mods.hooks();
    let of_characters = hooks.components.iter().filter(|of| {
        let kinds = hooks.component_kinds.get(&(of.mod_index, of.local_index));
        kinds.is_none_or(|kinds| kinds.has(EntityKind::Character))
    });
    let tables = world.mod_components_mut();
    for of in of_characters {
        let bytes = match of.size {
            ComponentSize::Fixed(bytes) | ComponentSize::Variable(bytes) => usize::from(bytes),
        };
        if let Some(table) = tables.index_of(of.mod_index, of.local_index) {
            tables.set(table, player, vec![1; bytes]);
        }
    }
    step(&mut world);

    let topics = hooks.event_hooks.iter().map(|of| &of.topic_filter);
    let topics: BTreeSet<String> = topics.map(|topic| topic.replace('*', "trial")).collect();
    for topic in topics {
        let now = step(&mut world);
        world.deferred_mod_events_mut().push(DeferredModEvent {
            emitter_mod_index: ENGINE,
            emitter_priority: ENGINE_PRIORITY,
            sequence: 0,
            tick: now,
            cell: CellId::ROOT,
            actors: [Some(player), Some(player)],
            topic,
            payload: Vec::new(),
        });
    }
    step(&mut world);

    if !hooks.prices.is_empty() {
        let row = |nth: usize| PriceRow {
            template: format!("trial_{nth}"),
            cost: 100,
            count: 1,
            price: 100,
        };
        for is_buying in [true, false] {
            let ask = PriceAsk {
                store: player,
                trader: player,
                is_buying,
            };
            world.try_prices(ask, (0..MOST_ROWS_OF_CALL).map(row).collect());
        }
    }
    let mut all = ByMod::new();
    add(&mut all, world.mod_costs());
    Ok(warnings(&all))
}

/// Lets the vehicles that `is_own` names fight for a moment, in space and over flat ground. Each
/// one has an enemy of the same kind. The pilots are those that `is_own` names, or a pilot of kjk.
/// It calls the functions for handling, parts, hits, pilots, turrets, missiles and sensors.
pub fn vehicles_tried(
    mods: &Arc<ProfileMods>,
    catalog: &Arc<VehicleCatalog>,
    is_own: impl Fn(&str) -> bool,
) -> Result<Vec<String>, String> {
    let own = catalog.pilots().filter(|pilot| is_own(&pilot.name));
    let mut pilots: Vec<InternId> = own.map(|pilot| pilot.id).collect();
    if pilots.is_empty() {
        pilots.push(InternId::of(PILOT));
    }
    // A vehicle belongs to the trial when the mod changed it, its handling or its parts.
    let vehicles = catalog.vehicles().filter(|def| {
        let tunings = def.record.tuning.of_media();
        let tunings = tunings.into_iter().filter_map(|(.., name)| name);
        std::iter::once(def.name.as_str())
            .chain(tunings)
            .chain(def.record.loadout.values().map(String::as_str))
            .any(&is_own)
    });
    let vehicles = vehicles.map(|def| def.id);
    let loadouts = catalog.loadouts().filter(|of| is_own(&of.name));
    let names: Vec<InternId> = vehicles.chain(loadouts.map(|of| of.id)).collect();

    let mut all = ByMod::new();
    for medium in [Medium::Vacuum, Medium::Air] {
        let flies = |id: &&InternId| {
            let def = catalog.named(**id).map(|(def, _)| def);
            def.is_some_and(|def| !def.is_fixed() && def.tuning(medium) != InternId::NONE)
        };
        let flown = names.iter().filter(flies).take(MOST_VEHICLES);
        let flown: Vec<InternId> = flown.copied().collect();
        if !flown.is_empty() {
            fight(mods, catalog, medium, (&flown, &pilots), &mut all)?;
        }
    }
    Ok(warnings(&all))
}

/// Lets two of each of the `vehicles` fight each other. The `pilots` take turns.
fn fight(
    mods: &Arc<ProfileMods>,
    catalog: &Arc<VehicleCatalog>,
    medium: Medium,
    (vehicles, pilots): (&[InternId], &[InternId]),
    all: &mut ByMod,
) -> Result<(), String> {
    const CELL: CellId = CellId::ROOT;
    let is_space = medium == Medium::Vacuum;
    let solids = match is_space {
        true => BoxWorld::new(),
        false => BoxWorld::floor(10_000.0, 0.0, 1.0),
    };
    let ground = sim::determinism::proving_ground();
    let mut module = (**ground.module().ok_or("the ground has no module")?).clone();
    module.placements.clear();
    let level = Level::new("trial", Arc::new(solids), Arc::new(AnimTable::stand_in()))
        .with_stage_plugins(Vec::new())
        .with_module(module)
        .with_scripts(no_scripts()?)
        .with_vehicles(Arc::clone(catalog))
        .with_mods(Some(mods.clone()));
    let mut frame = CellFrame::root(CELL);
    if is_space {
        frame = frame.of_kind(CellKind::Space);
        (frame.gravity, frame.medium) = (GravityField::ZeroG, Medium::Vacuum);
    }
    let mut universe = Universe::new_multi_cell(1, CELL, frame, WorldConfig::one_seat(), level)
        .map_err(|why| format!("The vehicles of the mods cannot be tried: {why}"))?;
    let mut parts = 0;
    let mut pilots = pilots.iter().cycle();
    for (nth, id) in vehicles.iter().enumerate() {
        let Some((def, fitted)) = catalog.named(*id) else {
            continue;
        };
        for party in [true, false] {
            let side = if party { -1.0 } else { 1.0 };
            let across = (nth as f64 + 0.5) * APART_M;
            let up = match is_space {
                true => 0.0,
                false => f64::from(def.rest_height),
            };
            let at = CraftPos::from_metres([side * APART_M / 2.0, across, up]);
            let at = at.ok_or("The place of the trial is out of reach")?;
            // Both look at each other. Half a turn about the upright axis has the half sine 1.
            let look = match party {
                true => DetQuat::IDENTITY,
                false => DetQuat::about([0.0, 0.0, 1.0], 1.0, 0.0),
            };
            let body = RigidState::at(at, look);
            let mut craft = catalog.craft_with((def, fitted), body, medium, || {
                parts += 1;
                PartInstanceId(parts)
            });
            craft.pilot = pilots.next().map(|pilot| CraftPilot {
                party,
                ..CraftPilot::new(*pilot, factions::HOSTILE_1)
            });
            universe.spawn_craft_in_cell(CELL, &craft);
        }
    }
    let mut input = TickInput::default();
    input.insert(sim::Seat(0), sim::Command::default());
    for tick in 1..=FIGHT_TICKS {
        universe.step(tick, &input, TICK_MS, StepReason::Authority);
    }
    let cell = universe.cell(CELL).ok_or("The area of the trial is gone")?;
    add(all, cell.sim().mod_costs());
    Ok(())
}
