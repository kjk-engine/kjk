//! The parts of crafts: how they share the power, how hot they get, and what the
//! effects do that their keys start.
//!
//! `VehicleCatalog::supply` says which parts work. A client that runs ahead of the
//! host does the same for the crafts with somebody in them, because the speed of the
//! own craft depends on it. Only the host charges the shields and decides which
//! missiles chaff and jammers lead astray.

use crate::kept::KeepsQueries as _;
use bevy_ecs::prelude::{DetectChangesMut, World};
use sim_core::SimId;
use sim_core::math::{fmax, fmin};
use sim_world::craft::{
    Attached, Cargo, CraftBody, CraftMissile, CraftPilot, CraftStats, CraftSystems, Seats,
    triggers, vehicle_buttons,
};
use sim_world::{Clock, Id};
use vehicle_api::{Channel, Effect, PartRules, SensorNumbers, Supply, VehicleCatalog, VehicleDef};

use super::craft_fittings::Fittings;
use super::{Object, PlayerSheet, RuleBookRes, Static, StepReason, Streams, craft_sky, sheet_of};
use rules::RuleBook;

/// The channel of a seat that shares the power.
const POWER: &str = "power";

/// The channel of a seat that uses the parts with effects besides the pilot.
pub(super) const SYSTEMS: &str = "systems";

/// The keys of a pilot that a seat with the channel [`SYSTEMS`] has too.
pub(super) const OF_SYSTEMS: u16 = vehicle_buttons::COUNTERMEASURES | vehicle_buttons::SPECIAL;

/// What the rulebook says about sensors, for the rules that find crafts.
pub(crate) fn sensor_numbers(book: &RuleBook) -> SensorNumbers {
    let rules = &book.vehicles.sensors;
    SensorNumbers {
        identify_share: rules.identify_share,
        scan_share: rules.scan_share,
        scan_ms: rules.scan_ms,
        keep_share: rules.keep_share,
    }
}

/// The numbers of `book` about the parts of crafts.
pub fn part_rules(book: &RuleBook) -> PartRules {
    let power = &book.vehicles.power;
    let heat = &book.vehicles.heat;
    let effects = &book.vehicles.effects;
    PartRules {
        worn_at: book.vehicles.guns.worn_at,
        worn_jump: book.vehicles.guns.worn_jump,
        gain: [
            power.engine_gain,
            power.shield_gain,
            power.weapon_gain,
            power.sensor_gain,
        ],
        favoured: power.favoured_pips,
        cool_per_s: heat.cool_per_s,
        cooled_at: heat.cooled_at,
        burst: [effects.burst_speed, effects.burst_push],
        overcharge: effects.overcharge,
        cloaked: effects.cloaked,
        turn_lost: power.turn_lost,
        pull: power.lopsided_pull,
    }
}

/// How many times as long a gun needs between two shots because of the power of the
/// weapons.
pub(super) fn slower_guns(supply: &Supply, rules: &PartRules) -> f32 {
    // Without any power the guns do not work at all.
    1.0 / fmax(supply.boosted(Channel::Weapons, rules), 0.1)
}

/// The parts of every craft do their work for one tick, and what each craft can do
/// is worked out anew.
pub(super) fn run(world: &mut World) {
    let predicts = world.resource::<Clock>().reason == StepReason::Predict;
    let rules = part_rules(&world.resource::<RuleBookRes>().0);
    let started = parts(world, &rules, predicts);
    if !predicts {
        lead_astray(world, &started);
        shields(world, &rules);
    }
    stats(world, &rules, predicts);
}

/// The channel of the power that the crew of a craft wants to go first.
fn asked(vehicle: &VehicleDef, seats: &Seats) -> Option<usize> {
    let has_power = (vehicle.seats.iter().zip(&seats.0))
        .position(|(seat, state)| seat.controls(POWER) && state.occupant.is_some());
    let seat = seats.0[has_power.or_else(|| vehicle.steering(seats))?];
    (triggers::POWER.iter()).position(|bit| seat.fires & bit != 0)
}

/// The crafts that did something against missiles in this tick, by rising number.
#[derive(Default)]
struct Started {
    /// They dropped chaff.
    chaff: Vec<SimId>,
    /// They switched a jammer on.
    jammers: Vec<SimId>,
}

/// The crew shares the power, effects start and end, and parts get hot and cool
/// down.
fn parts(world: &mut World, rules: &PartRules, predicts: bool) -> Started {
    let level = world.resource::<Static>().0.clone();
    let catalog = level.vehicles();
    let clock = world.resource::<Clock>();
    let tick = (clock.time_ms, clock.msec);
    let mut started = Started::default();
    let mut crafts = world.kept::<(&Id, &CraftBody, &mut CraftSystems, Option<&Seats>)>();
    for (id, craft, mut systems, seats) in crafts.iter_mut(world) {
        let has_none = systems.parts.is_empty() && systems.effects.is_empty();
        if has_none || predicts && !has_crew(seats) {
            continue;
        }
        let Some(vehicle) = catalog.vehicle(craft.class) else {
            continue;
        };
        // Whether the parts changed is known only afterwards.
        let own = systems.bypass_change_detection();
        let mut changed = own.end_effects(tick.0);
        if let Some(first) = seats.and_then(|seats| asked(vehicle, seats)) {
            own.pips = VehicleCatalog::favoured(own.pips, first, rules);
            changed = true;
        }
        let ran = catalog.run_parts(own, &craft.control, tick, rules);
        if changed || ran.changed {
            systems.set_changed();
        }
        if ran.started.contains(&Effect::Chaff) {
            started.chaff.push(id.0);
        }
        if ran.started.contains(&Effect::Ecm) {
            started.jammers.push(id.0);
        }
    }
    started.chaff.sort_unstable();
    started.jammers.sort_unstable();
    started
}

fn has_crew(seats: Option<&Seats>) -> bool {
    seats.is_some_and(|seats| seats.0.iter().any(|seat| seat.occupant.is_some()))
}

/// Missiles can lose a craft that dropped chaff, and one that is close to a jammer of its own
/// side that was switched on. How likely that is stands in the guidance record of the missile.
fn lead_astray(world: &mut World, started: &Started) {
    if started.chaff.is_empty() && started.jammers.is_empty() {
        return;
    }
    let level = world.resource::<Static>().0.clone();
    let catalog = level.vehicles();
    let protected = match started.jammers.is_empty() {
        true => Vec::new(),
        false => {
            let mut fittings = Fittings::default();
            craft_sky::flight_now(world, catalog, &mut fittings).protected(&started.jammers)
        }
    };
    let mut missiles = world.kept::<(&Id, &CraftBody, &CraftMissile)>();
    let mut fooled: Vec<(SimId, u32)> = (missiles.iter(world))
        .filter_map(|(id, craft, missile)| {
            let target = missile.target?;
            let is_in = |list: &[SimId]| list.binary_search(&target).is_ok();
            let (by_chaff, by_jammer) = (is_in(&started.chaff), is_in(&protected));
            if !by_chaff && !by_jammer {
                return None;
            }
            let guidance = catalog.guidance(catalog.shot(craft.class)?)?;
            let keeps = |by: bool, chance: u16| if by { 1_000 - u32::from(chance) } else { 1_000 };
            // The missile has to get past both.
            let keeps = keeps(by_chaff, guidance.decoyed_thousandths)
                * keeps(by_jammer, guidance.jammed_thousandths)
                / 1_000;
            Some((id.0, 1_000 - keeps))
        })
        .collect();
    fooled.sort_unstable();
    let dice = &mut world.resource_mut::<Streams>().authority;
    fooled.retain(|(_, chance)| dice.below(1_000) < *chance);
    let mut missiles = world.kept::<(&Id, &mut CraftMissile)>();
    for (id, mut missile) in missiles.iter_mut(world) {
        if fooled.binary_search_by_key(&id.0, |(id, _)| *id).is_ok() {
            (missile.target, missile.part) = (None, None);
        }
    }
}

fn shields(world: &mut World, rules: &PartRules) {
    let level = world.resource::<Static>().0.clone();
    let clock = world.resource::<Clock>();
    let tick = (clock.time_ms, clock.msec);
    let catalog = level.vehicles();
    let mut crafts = world.kept::<(&CraftBody, &mut CraftSystems)>();
    for (craft, mut systems) in crafts.iter_mut(world) {
        let Some(vehicle) = catalog.vehicle(craft.class) else {
            continue;
        };
        let (points, wait_ms) = catalog.charged(vehicle, &systems, tick, rules);
        if (points, wait_ms) != (systems.shields, systems.shield_wait_ms) {
            (systems.shields, systems.shield_wait_ms) = (points, wait_ms);
        }
    }
}

/// How many times as fast a vehicle turns because of the skills of the character who sits in
/// it, by the rising number of the character.
fn pilots(world: &mut World) -> Vec<(SimId, f32)> {
    let mut people = world.kept::<(&Id, &Attached, Option<&PlayerSheet>, Option<&Object>)>();
    if people.iter(world).next().is_none() {
        return Vec::new();
    }
    let book = std::sync::Arc::clone(&world.resource::<RuleBookRes>().0);
    let crew = &book.vehicles.crew;
    let mut pilots: Vec<(SimId, f32)> = (people.iter(world))
        .filter(|(_, on, ..)| on.slot.seat().is_some())
        .map(|(id, _, sheet, object)| {
            let points = craft_sky::hand(&sheet_of(sheet, object), &book).max(0) as f32;
            (
                id.0,
                1.0 + fmin(points * crew.turn_per_point, crew.turn_most),
            )
        })
        .collect();
    pilots.sort_unstable_by_key(|(id, _)| *id);
    pilots
}

fn stats(world: &mut World, rules: &PartRules, predicts: bool) {
    let level = world.resource::<Static>().0.clone();
    // A client does not know the sheets of others. The host has said what they do.
    let pilots = if predicts { Vec::new() } else { pilots(world) };
    let skill = |craft: &CraftBody, seats: &Seats| {
        let vehicle = level.vehicles().vehicle(craft.class)?;
        let pilot = seats.0.get(vehicle.steering(seats)?)?.occupant?;
        let at = pilots.binary_search_by_key(&pilot, |(id, _)| *id).ok()?;
        Some(pilots[at].1)
    };
    let mut crafts = world.kept::<(
        &CraftBody,
        Option<&CraftSystems>,
        Option<&Seats>,
        Option<&CraftPilot>,
        &mut CraftStats,
    )>();
    for (craft, systems, seats, pilot, mut stats) in crafts.iter_mut(world) {
        if predicts && !has_crew(seats) {
            continue;
        }
        let mut load = stats.load;
        if !predicts {
            load.crew = seats.and_then(|seats| skill(craft, seats)).unwrap_or(1.0);
            // The pilot has thrown it away.
            if pilot.is_some_and(|pilot| pilot.cargo == Cargo::Dropped) {
                load.cargo_kg = 0.0;
            }
        }
        if let Some(now) = level.vehicles().stats(craft, systems, load, rules) {
            stats.set_if_neq(now);
        }
    }
}
