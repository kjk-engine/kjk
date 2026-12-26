//! What the AI pilots do about a fight as a whole: fight on, flee, throw the cargo away,
//! surrender or call for help.
//!
//! Here the simulation finds out how the fight stands for a ship. The pilot's model then
//! chooses (`vehicle_api::PilotModel::decide`), or a function of a mod does that the record of the
//! pilot names (`vehicle_api::ChoiceModel`).

use rules::RuleBook;
use sim_core::SimId;
use sim_core::math::{dot, fmax};
use sim_world::contacts::Contacts;
use sim_world::craft::{Cargo, Choice, CraftPilot, Order};
use vehicle_api::{ChoiceAsk, PilotRules, Situation, VehicleCatalog, choices};

use super::craft_plans::doing;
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
        skill.is_some_and(|skill| skill.has_choice())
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
    book: &RuleBook,
) -> Vec<(SimId, CraftPilot)> {
    let choosing = choosing(flight, catalog, is_due);
    if choosing.is_empty() {
        return Vec::new();
    }
    let mut strengths = vec![0.0; flight.list.len()];
    for (id, _, _, systems, ..) in crafts.iter() {
        if let Some((at, systems)) = flight.place_of(id.0).zip(systems) {
            strengths[at] = catalog.strength(&systems);
        }
    }
    // The pilots with a function of a mod choose first and all at once.
    let of_mods = |nth: &usize| {
        let pilot = flight.list[*nth].pilot.as_ref();
        let skill = pilot.and_then(|pilot| catalog.pilot(pilot.skill));
        skill.is_some_and(|skill| skill.choices.is_some())
    };
    let (of_mods, others): (Vec<usize>, Vec<usize>) = choosing.into_iter().partition(of_mods);
    let mut changed = Vec::new();
    let mut groups = vec![of_mods];
    groups.extend(others.into_iter().map(|nth| vec![nth]));
    for group in groups {
        let fights: Vec<(usize, Option<Fight>)> = (group.into_iter())
            .map(|nth| {
                (
                    nth,
                    look((flight, contacts), catalog, &strengths, nth, book),
                )
            })
            .collect();
        let asked = (fights.iter()).filter_map(|(nth, fight)| {
            let pilot = flight.list[*nth].pilot.as_ref()?;
            Some(ChoiceAsk {
                pilot: catalog.pilot(pilot.skill)?,
                now: fight.as_ref()?.now,
            })
        });
        let asked: Vec<ChoiceAsk<'_>> = asked.collect();
        let mut chosen = choices(&asked, &PilotRules::of(book)).into_iter();
        for (nth, fight) in fights {
            let told = match fight {
                Some(fight) => chosen
                    .next()
                    .map(|choice| follow(flight, nth, fight, choice)),
                None => at_peace(flight, nth),
            };
            for (at, pilot) in told.unwrap_or_else(Vec::new) {
                flight.list[at].has_given_up = pilot.choice == Choice::Surrender;
                flight.list[at].pilot = Some(pilot);
                changed.push((flight.list[at].seen.id, pilot));
            }
        }
    }
    changed
}

/// What a pilot sees who chooses while it knows an enemy.
struct Fight {
    now: Situation,
    /// The enemy that is closest.
    foe: SimId,
    /// The places in the list of the ships that could come to help.
    helpers: Vec<usize>,
}

/// The pilot of the ship with the place `nth` in the list has no enemy, so the fight is over for
/// it. Who surrendered waits for what the others do.
fn at_peace(flight: &Flight<'_>, nth: usize) -> Option<Vec<(usize, CraftPilot)>> {
    let before = flight.list[nth].pilot?;
    let mut pilot = before;
    if before.choice != Choice::Surrender {
        (pilot.choice, pilot.has_called) = (Choice::Fight, false);
    }
    (pilot != before).then(|| vec![(nth, pilot)])
}

/// The pilot of the ship with the place `nth` in the list has chosen `choice`. Returns the pilots
/// that change, which are the pilot itself and those that it called.
fn follow(
    flight: &Flight<'_>,
    nth: usize,
    fight: Fight,
    choice: Choice,
) -> Vec<(usize, CraftPilot)> {
    let Some(before) = flight.list[nth].pilot else {
        return Vec::new();
    };
    let mut pilot = CraftPilot { choice, ..before };
    let mut told = Vec::new();
    match choice {
        Choice::DropCargo => pilot.cargo = Cargo::Dropped,
        Choice::CallForHelp => {
            pilot.has_called = true;
            // The caller says who attacks it, and the leader of each group goes there.
            told.extend(fight.helpers.into_iter().filter_map(|at| {
                let helper = flight.list[at].pilot?;
                let order = Order::Attack(fight.foe);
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

/// How the fight stands for the ship with the place `nth` in the list. There is no fight while its
/// pilot knows no enemy.
fn look(
    (flight, contacts): (&Flight<'_>, &Contacts),
    catalog: &VehicleCatalog,
    strengths: &[f32],
    nth: usize,
    book: &RuleBook,
) -> Option<Fight> {
    let own = &flight.list[nth];
    let before = own.pilot?;
    let mut known = Vec::new();
    Known::by(contacts, own).all(flight, &mut known);
    let foes: Vec<usize> = (0..flight.list.len())
        .filter(|at| known[*at])
        .filter(|at| {
            let other = &flight.list[*at];
            !other.seen.is_disabled && flight.attacks(own, other)
        })
        .collect();
    let nearest = foes
        .iter()
        .map(|at| (far(own, &flight.list[*at]), *at))
        .reduce(|a, b| if b.0 < a.0 { b } else { a });
    let (_, nearest) = nearest?;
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
        .filter(|at| within(**at, book.vehicles.choices.friends_m))
        .map(|at| strengths[*at])
        .sum::<f32>()
        + strengths[nth];
    let theirs: f32 = foes.iter().map(|at| strengths[*at]).sum();
    let speed = |craft: &Flown<'_>| craft.stats.map_or(0.0, |stats| stats.boost_speed);
    let fastest = (foes.iter()).fold(0.0, |most, at| fmax(most, speed(&flight.list[*at])));
    let is_idle = |at: &usize| {
        let pilot = flight.list[*at].pilot;
        within(*at, book.vehicles.choices.call_m)
            && pilot.is_some_and(|pilot| {
                let is_free = doing(catalog, &pilot).is_free();
                pilot.target.is_none() && is_free && pilot.wing.is_none()
            })
    };
    let helpers: Vec<usize> = friends.iter().copied().filter(is_idle).collect();
    Some(Fight {
        now: Situation {
            hull: own.fitting.hull_share,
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
        foe: foe.seen.id,
        helpers,
    })
}
