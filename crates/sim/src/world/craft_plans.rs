//! The functions of mods that plan for AI pilots (`sim_core::craft::PlanHook`).
//!
//! The record of a pilot names its planner. The planner says what the pilot does until its next
//! turn, in the same words as an order. The pilot keeps that in `CraftPilot::planned`, beside the
//! order that somebody gave it. How it flies there and fights is up to its own model as always.

use crate::kept::KeepsQueries as _;
use std::collections::BTreeSet;

use bevy_ecs::prelude::World;
use sim_core::craft::{MOST_PLANS_OF_CALL, ModHook, Plan, PlanHook, PlanRow, plan, plan_state};
use sim_core::hooks::NO_ID;
use sim_core::{CraftPos, InternId, SimId};
use sim_world::Id;
use sim_world::craft::{
    Cargo, Choice, CraftBody, CraftMissile, CraftPilot, CraftSystems, Helm, Order, Presence, Seats,
};
use vehicle_api::VehicleCatalog;

use super::Clock;
use super::mod_calls::Calls;

/// A pilot whose turn it is.
pub(super) struct Turn {
    /// The id of the mod that plans for it.
    of: InternId,
    row: PlanRow,
}

/// What a pilot does now: what its planner wants, or else what it was told.
pub(super) fn doing(catalog: &VehicleCatalog, pilot: &CraftPilot) -> Order {
    let Some(planned) = pilot.planned else {
        return pilot.order;
    };
    // The mod can be gone since the game was saved.
    let skill = catalog.pilot(pilot.skill);
    match skill.is_some_and(|skill| skill.planner.is_some()) {
        true => planned,
        false => pilot.order,
    }
}

/// The words and the arguments of an order: what it is, a craft and a place.
fn told(order: Order) -> (u32, u32, [f32; 3]) {
    use sim_core::craft::order;
    match order {
        Order::Free => (order::FREE, NO_ID, [0.0; 3]),
        Order::Follow => (order::FOLLOW, NO_ID, [0.0; 3]),
        Order::Attack(target) => (order::ATTACK, target.0, [0.0; 3]),
        Order::Hold(at) => (order::HOLD, NO_ID, at.metres_f32()),
        Order::Go(at) => (order::GO, NO_ID, at.metres_f32()),
    }
}

/// The number of a plan that the pilot has.
fn number(planned: Option<Order>) -> u32 {
    match planned {
        None => plan::AS_TOLD,
        Some(Order::Free) => plan::FREE,
        Some(Order::Follow) => plan::FOLLOW,
        Some(Order::Attack(_)) => plan::ATTACK,
        Some(Order::Hold(_)) => plan::HOLD,
        Some(Order::Go(_)) => plan::GO,
    }
}

/// The pilots that have a turn in this tick, by the number of their crafts. A pilot has one only
/// while it flies its craft and has not surrendered.
pub(super) fn due(world: &mut World, catalog: &VehicleCatalog, clock: Clock) -> Vec<Turn> {
    let mut turns = Vec::new();
    let mut pilots = world.kept::<(
        &Id,
        &CraftBody,
        &CraftPilot,
        Option<&CraftSystems>,
        Option<&Seats>,
        Option<&Helm>,
    )>();
    for (id, craft, pilot, systems, seats, helm) in pilots.iter(world) {
        let skill = catalog.pilot(pilot.skill);
        let Some(planner) = skill.and_then(|skill| skill.planner.as_ref()) else {
            continue;
        };
        let period = u64::from((planner.every_ms / clock.msec).max(1));
        // Not all pilots have their turn in the same tick.
        if !(clock.tick + u64::from(id.0.0)).is_multiple_of(period) {
            continue;
        }
        let Some(vehicle) = catalog.vehicle(craft.class) else {
            continue;
        };
        let has_player = seats.is_some_and(|seats| {
            let seat = vehicle.steering(seats).and_then(|nth| seats.0.get(nth));
            seat.is_some_and(|seat| matches!(seat.player, Presence::Here))
        });
        let is_free = !vehicle.is_disabled(systems) && craft.contact.craft().is_none();
        if has_player || !is_free || helm.is_some() || pilot.choice == Choice::Surrender {
            continue;
        }
        let (order, order_target, order_at) = told(pilot.order);
        let states = [
            (
                matches!(pilot.choice, Choice::Flee | Choice::DropCargo),
                plan_state::FLEES,
            ),
            (pilot.has_called, plan_state::CALLED),
            (pilot.cargo == Cargo::Own, plan_state::CARGO),
            (pilot.cargo == Cargo::Loot, plan_state::LOOT),
            (pilot.party, plan_state::PARTY),
        ];
        let whole = vehicle.record.hull_points;
        turns.push(Turn {
            of: planner.of,
            row: PlanRow {
                pilot: pilot.skill.0,
                craft: id.0.0,
                planner: planner.number,
                order,
                order_target,
                order_at,
                leader: pilot.wing.map_or(NO_ID, |wing| wing.leader.0),
                target: pilot.target.map_or(NO_ID, |target| target.0),
                state: (states.iter().filter(|(is, _)| *is)).fold(0, |bits, (_, bit)| bits | bit),
                hull: match systems {
                    Some(systems) if whole > 0 => systems.hull as f32 / whole as f32,
                    _ => 1.0,
                },
                strength: systems.map_or(0.0, |systems| catalog.strength(systems)),
                plan: number(pilot.planned),
                since_ms: period as u32 * clock.msec,
            },
        });
    }
    if turns.is_empty() {
        return turns;
    }
    let mut missiles = world.kept::<&CraftMissile>();
    let hunted: BTreeSet<u32> = (missiles.iter(world))
        .filter_map(|missile| Some(missile.target?.0))
        .collect();
    for turn in &mut turns {
        if hunted.contains(&turn.row.craft) {
            turn.row.state |= plan_state::HUNTED;
        }
    }
    turns.sort_by_key(|turn| turn.row.craft);
    turns
}

/// Asks the planners. Returns the plan of each pilot that got an answer, by the number of its
/// craft. After a call that failed its pilots carry out their orders.
pub(super) fn work(
    calls: &mut Calls<'_>,
    planners: &[ModHook<dyn PlanHook>],
    turns: &[Turn],
) -> Vec<(SimId, Plan)> {
    let mut plans = Vec::new();
    for of in planners {
        let id = InternId::of(&of.mod_id);
        let own = turns.iter().filter(|turn| turn.of == id);
        let rows: Vec<PlanRow> = own.map(|turn| turn.row).collect();
        let answers = calls.each(of, (&rows, MOST_PLANS_OF_CALL), |hook, rows, cx| {
            let mut plans = vec![Plan::AS_TOLD; rows.len()];
            hook.on_plans(rows, &mut plans, cx)?;
            // One wrong plan makes the whole call fail, as with the other functions for pilots.
            for (row, plan) in rows.iter().zip(&plans) {
                if let Some(why) = wrong(plan) {
                    return Err(format!("the plan for the vehicle {} {why}", row.craft));
                }
            }
            Ok(plans)
        });
        for (rows, answer) in answers {
            let answer = answer.unwrap_or_else(|| vec![Plan::AS_TOLD; rows.len()]);
            let crafts = rows.iter().map(|row| SimId(row.craft));
            plans.extend(crafts.zip(answer));
        }
    }
    // Each planner answers in the order of the crafts, but the planners of several mods follow
    // each other.
    plans.sort_unstable_by_key(|(id, _)| *id);
    plans
}

/// What is wrong with a plan. A target that is gone is no mistake, because it can be destroyed at
/// any time.
fn wrong(plan: &Plan) -> Option<String> {
    let needs_place = matches!(plan.plan, plan::HOLD | plan::GO);
    if plan.plan > plan::GO {
        return Some(format!(
            "has the number {}, and there is no such plan",
            plan.plan
        ));
    }
    (needs_place && place(plan.at).is_none())
        .then(|| format!("names the place {:?}, which is out of reach", plan.at))
}

fn place(at: [f32; 3]) -> Option<CraftPos> {
    let is_number = at.iter().all(|part| part.is_finite());
    is_number.then(|| CraftPos::from_metres(at.map(f64::from)))?
}

/// The pilots keep their new plans. One that names a craft which is not here, or a squad that the
/// pilot does not have, counts as none.
pub(super) fn settle(world: &mut World, plans: &[(SimId, Plan)]) {
    if plans.is_empty() {
        return;
    }
    let mut crafts = world.kept_filtered::<&Id, bevy_ecs::prelude::With<CraftSystems>>();
    let here: BTreeSet<SimId> = crafts.iter(world).map(|id| id.0).collect();
    let mut pilots = world.kept::<(&Id, &mut CraftPilot)>();
    for (id, mut pilot) in pilots.iter_mut(world) {
        let Ok(at) = plans.binary_search_by_key(&id.0, |(id, _)| *id) else {
            continue;
        };
        let plan = plans[at].1;
        let planned = match plan.plan {
            plan::FREE => Some(Order::Free),
            plan::FOLLOW => pilot.wing.map(|_| Order::Follow),
            plan::ATTACK => Some(SimId(plan.target))
                .filter(|target| *target != id.0 && here.contains(target))
                .map(Order::Attack),
            plan::HOLD => place(plan.at).map(Order::Hold),
            plan::GO => place(plan.at).map(Order::Go),
            _ => None,
        };
        if pilot.planned != planned {
            pilot.planned = planned;
            // The pilot thinks again at once.
            pilot.until_ms = 0;
        }
    }
}
