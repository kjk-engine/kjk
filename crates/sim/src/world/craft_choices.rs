//! What the AI pilots do about a fight as a whole: fight on, flee, throw the cargo away,
//! surrender or call for help.
//!
//! Here the simulation finds out how the fight stands for a ship. The pilot's model then
//! chooses (`vehicle_api::PilotModel::decide`).

use rules::VehiclesChoicesRules;
use sim_core::SimId;
use sim_core::math::{dot, fmax};
use sim_world::contacts::Contacts;
use sim_world::craft::{Cargo, Choice, CraftPilot, Order};
use vehicle_api::{Situation, VehicleCatalog};

use super::craft_sky::{Crafts, Flight, Flown, Known};

/// The places in the list of the ships whose pilots choose now.
fn choosing(
    flight: &Flight<'_>,
    catalog: &VehicleCatalog,
    is_due: impl Fn(SimId) -> bool,
) -> Vec<usize> {
    let chooses = |craft: &Flown<'_>| {
        let skill = (craft.pilot.filter(|_| craft.helm.is_none()))
            .filter(|_| is_due(craft.seen.id))
            .and_then(|pilot| catalog.pilot(pilot.skill));
        skill.is_some_and(|skill| skill.model.has_choice(&skill.numbers))
    };
    (flight.list.iter().enumerate())
        .filter(|(_, craft)| chooses(craft))
        .map(|(nth, _)| nth)
        .collect()
}

/// How far `a` is from `b`, in metres, squared.
fn far(a: &Flown<'_>, b: &Flown<'_>) -> f32 {
    let way = a.seen.body.pos.minus(b.seen.body.pos);
    dot(way, way)
}

/// Lets the pilots choose whose turn it is. Returns the pilots that changed.
pub(super) fn choose(
    (flight, contacts): (&mut Flight<'_>, &Contacts),
    catalog: &VehicleCatalog,
    crafts: &Crafts<'_, '_>,
    is_due: impl Fn(SimId) -> bool,
    rules: &VehiclesChoicesRules,
) -> Vec<(SimId, CraftPilot)> {
    let choosing = choosing(flight, catalog, is_due);
    if choosing.is_empty() {
        return Vec::new();
    }
    let mut strengths = vec![0.0; flight.list.len()];
    for (id, _, _, systems, ..) in crafts.iter() {
        if let Some((at, systems)) = flight.place_of(id.0).zip(systems) {
            strengths[at] = catalog.strength(systems);
        }
    }
    let mut changed = Vec::new();
    for nth in choosing {
        let told = decide((flight, contacts), catalog, &strengths, nth, rules);
        for (at, pilot) in told {
            flight.list[at].has_given_up = pilot.choice == Choice::Surrender;
            flight.list[at].pilot = Some(pilot);
            changed.push((flight.list[at].seen.id, pilot));
        }
    }
    changed
}

/// What the pilot of the ship with the place `nth` in the list chooses, and what the ships do
/// that it called.
fn decide(
    (flight, contacts): (&Flight<'_>, &Contacts),
    catalog: &VehicleCatalog,
    strengths: &[f32],
    nth: usize,
    rules: &VehiclesChoicesRules,
) -> Vec<(usize, CraftPilot)> {
    let own = &flight.list[nth];
    let Some(before) = own.pilot else {
        return Vec::new();
    };
    let Some(skill) = catalog.pilot(before.skill) else {
        return Vec::new();
    };
    let mut known = Vec::new();
    Known::by(contacts, own).all(flight, &mut known);
    let foes: Vec<usize> = (0..flight.list.len())
        .filter(|at| known[*at])
        .filter(|at| {
            let other = &flight.list[*at];
            !other.seen.is_disabled && flight.attacks(own, other)
        })
        .collect();
    let mut pilot = before;
    let nearest = foes
        .iter()
        .map(|at| (far(own, &flight.list[*at]), *at))
        .reduce(|a, b| if b.0 < a.0 { b } else { a });
    let Some((_, nearest)) = nearest else {
        // The fight is over for it. Who surrendered waits for what the others do.
        if before.choice != Choice::Surrender {
            (pilot.choice, pilot.has_called) = (Choice::Fight, false);
        }
        return match pilot == before {
            true => Vec::new(),
            false => vec![(nth, pilot)],
        };
    };
    let foe = &flight.list[nearest];
    // Whoever attacks the enemy and not the pilot is a friend.
    let is_friend = |at: usize| {
        let other = &flight.list[at];
        at != nth
            && !other.seen.is_disabled
            && !other.has_given_up
            && flight.is_against(other, foe)
            && !flight.is_against(other, own)
            && !flight.is_against(own, other)
    };
    let within = |at: usize, metres: f32| far(own, &flight.list[at]) <= metres * metres;
    let friends: Vec<usize> = (0..flight.list.len()).filter(|at| is_friend(*at)).collect();
    let ours: f32 = (friends.iter())
        .filter(|at| within(**at, rules.friends_m))
        .map(|at| strengths[*at])
        .sum::<f32>()
        + strengths[nth];
    let theirs: f32 = foes.iter().map(|at| strengths[*at]).sum();
    let speed = |craft: &Flown<'_>| craft.stats.map_or(0.0, |stats| stats.boost_speed);
    let fastest = (foes.iter()).fold(0.0, |most, at| fmax(most, speed(&flight.list[*at])));
    let is_idle = |at: &usize| {
        let pilot = flight.list[*at].pilot;
        within(*at, rules.call_m)
            && pilot.is_some_and(|pilot| {
                pilot.target.is_none() && pilot.order.is_free() && pilot.wing.is_none()
            })
    };
    let helpers: Vec<usize> = friends.iter().copied().filter(is_idle).collect();
    pilot.choice = skill.model.decide(
        &skill.numbers,
        &Situation {
            hull: own.hull_share,
            odds: match ours + theirs > 0.0 {
                true => ours / (ours + theirs),
                false => 1.0,
            },
            speed: speed(own) / fmax(fastest, 1.0),
            cargo: before.cargo,
            has_friends: !helpers.is_empty(),
            has_called: before.has_called,
            now: before.choice,
        },
    );
    let mut told = Vec::new();
    match pilot.choice {
        Choice::DropCargo => pilot.cargo = Cargo::Dropped,
        Choice::CallForHelp => {
            pilot.has_called = true;
            // The caller says who attacks it, and the leader of each group goes there.
            let target = foe.seen.id;
            told.extend(helpers.into_iter().filter_map(|at| {
                let helper = flight.list[at].pilot?;
                let order = Order::Attack(target);
                Some((at, CraftPilot { order, ..helper }))
            }));
        }
        _ => {}
    }
    if pilot != before {
        told.push((nth, pilot));
    }
    told
}
