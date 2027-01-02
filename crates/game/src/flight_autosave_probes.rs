//! Checks of the moments in a flight after which the game makes an autosave, and of those in which
//! it waits.

use std::sync::{Arc, Mutex, PoisonError};

use sim::craft::{Contact, CraftPilot};
use sim::probe::{Checks, check};
use sim::travel::{Cruise, Descent, Goal, Jump};

use super::*;

const PILOT: Seat = Seat(0);

fn stay(system: &str, near: &str) -> Stay {
    Stay {
        ship: Some(SimId(7)),
        system: Some(InternId::of(system)),
        near: (!near.is_empty()).then(|| InternId::of(near)),
        is_held: false,
    }
}

/// What a flight owes that goes through `places`. Each has the number of areas that the player has
/// come into.
fn owed(places: &[(Whereabouts, usize)]) -> Vec<Option<Moment>> {
    let mut flight = Flight::default();
    let observe = |(at, areas): &(Whereabouts, usize)| flight.observe(*at, *areas);
    places.iter().map(observe).collect()
}

/// Each moment of a flight owes one autosave, and what is no such moment owes none.
fn moments() -> Result<String, String> {
    use Whereabouts::{Ground, OnWay, Space};
    let aboard = Ground { is_aboard: true };
    let on_foot = Ground { is_aboard: false };
    let home = stay("home", "planet");
    let held = Stay {
        is_held: true,
        ..home
    };
    let between = Stay {
        system: None,
        near: None,
        ..home
    };
    let (moon, away) = (stay("home", "moon"), stay("home", ""));
    let there = stay("there", "world");
    let station = Stay {
        ship: Some(SimId(9)),
        ..home
    };
    let (launched, arrived) = (Some(Moment::Launched), Some(Moment::Arrived));
    let (docked, landed) = (Some(Moment::Docked), Some(Moment::Landed));
    // Each line is a flight, and what is owed after each look.
    let flights: [(&str, &[_], &[_]); 12] = [
        (
            "a launch",
            &[(on_foot, 1), (aboard, 1), (OnWay, 1), (Space(home), 1)],
            &[None, None, None, launched],
        ),
        (
            "a session that begins in space",
            &[(Space(home), 0), (Space(home), 0)],
            &[None, None],
        ),
        (
            "a session that begins in a jump",
            &[(OnWay, 0), (Space(there), 0), (Space(there), 0)],
            &[None, arrived, None],
        ),
        (
            "a jump",
            &[(Space(home), 0), (OnWay, 0), (Space(there), 0)],
            &[None, None, arrived],
        ),
        (
            "a jump that ends between the stars first",
            &[
                (Space(home), 0),
                (OnWay, 0),
                (Space(between), 0),
                (OnWay, 0),
                (Space(there), 0),
            ],
            &[None, None, None, None, arrived],
        ),
        (
            "a fast flight to a moon",
            &[(Space(home), 0), (OnWay, 0), (Space(moon), 0)],
            &[None, None, arrived],
        ),
        (
            "a fast flight into the empty space and back",
            &[
                (Space(home), 0),
                (OnWay, 0),
                (Space(away), 0),
                (OnWay, 0),
                (Space(home), 0),
            ],
            &[None; 5],
        ),
        (
            "a slow flight past a moon",
            &[(Space(home), 0), (Space(moon), 0), (Space(home), 0)],
            &[None; 3],
        ),
        (
            "a dock port",
            &[(Space(home), 0), (Space(held), 0), (Space(home), 0)],
            &[None, docked, None],
        ),
        (
            "a walk through a station and back",
            &[
                (Space(held), 0),
                (Space(station), 0),
                (Space(held), 0),
                (on_foot, 1),
                (Space(held), 1),
            ],
            &[None; 5],
        ),
        (
            "a landing where no area begins",
            &[(Space(home), 1), (OnWay, 1), (aboard, 1), (aboard, 1)],
            &[None, None, landed, None],
        ),
        (
            "a landing in another area",
            &[(Space(home), 1), (OnWay, 1), (aboard, 2), (on_foot, 2)],
            &[None; 4],
        ),
    ];
    let wrong: Vec<String> = (flights.iter())
        .map(|(what, places, wanted)| (what, owed(places), wanted))
        .filter(|(_, got, wanted)| got != *wanted)
        .map(|(what, got, wanted)| format!("{what} owes {got:?} and not {wanted:?}"))
        .collect();
    check(
        wrong.is_empty(),
        match wrong.is_empty() {
            true => format!("{} flights owe what they should", flights.len()),
            false => wrong.join(". "),
        },
    )
}

/// A ship lands, takes off and jumps in the real simulation. The game looks at it once in each
/// second, as it does in a session.
fn journey_in_the_sim() -> Result<String, String> {
    #[derive(Default)]
    struct Kept {
        flight: Flight,
        owed: Vec<Moment>,
        waits: Vec<&'static str>,
    }
    let kept = Arc::new(Mutex::new(Kept::default()));
    let own = Arc::clone(&kept);
    vehicle_fixtures::landing::on_a_journey(move |universe| {
        let mut own = own.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(seen) = look(universe, PILOT) {
            let moment = own.flight.observe(seen.at, 0);
            own.owed.extend(moment);
        }
        if let Some(why) = refusal(universe, PILOT)
            && own.waits.last() != Some(&why)
        {
            own.waits.push(why);
        }
    })?;
    let kept = kept.lock().unwrap_or_else(PoisonError::into_inner);
    let wanted = [Moment::Landed, Moment::Launched, Moment::Arrived];
    // The ship lands and takes off again, which is the same reason twice in a row.
    let ways = [LANDS, JUMPS, FIGHTS, JUMPS];
    check(
        kept.owed == wanted && kept.waits == ways,
        format!(
            "the flight owes {:?}. An autosave waits for these reasons, in this order: {:?}",
            kept.owed, kept.waits
        ),
    )
}

/// An autosave waits during a jump, a landing and a fight of ships, and not in a fast flight or
/// while the engines charge.
fn waits() -> Result<String, String> {
    let (mut universe, home) = vehicle_fixtures::landing::in_space()?;
    let ship = own_ship(&mut universe, PILOT).ok_or("the player is in no ship")?;
    let place = InternId::of("place");
    let mut with = |travel| {
        let cell = universe.cell_mut(home).ok_or("no cell")?;
        (cell.sim_mut()).change_craft(ship, |craft| craft.travel = travel);
        Ok::<_, String>(refusal(&mut universe, PILOT))
    };
    let jump = with(Some(Travel::Jump(Jump {
        to: place,
        from: place,
        from_km: [0; 3],
        since_ms: 0,
        until_ms: 1,
        stages: 0,
        passed: 0,
    })))?;
    let lands = with(Some(Travel::Descent(Descent {
        site: place,
        is_up: false,
        until_ms: 1,
    })))?;
    let others = [
        with(Some(Travel::Charging {
            goal: Goal::Jump(place),
            since_ms: 0,
            until_ms: 1,
        }))?,
        with(Some(Travel::Cruise(Cruise {
            system: place,
            at_mm: [0; 3],
            vel_mm_s: [0; 3],
            target: None,
        })))?,
        with(Some(Travel::Moored(place)))?,
        with(None)?,
    ];
    let mut other = universe.craft(ship).ok_or("no ship")?;
    if let Some(body) = &mut other.body {
        body.body.pos = sim::CraftPos::from_metres([500.0, 0.0, 0.0]).ok_or("too far")?;
    }
    other.seats = None;
    let spawn = |universe: &mut Universe, craft: &CraftState| {
        (universe.spawn_craft_in_cell(home, craft)).ok_or("no other ship")
    };
    let [enemy, friend] = [spawn(&mut universe, &other)?, spawn(&mut universe, &other)?];
    let mut fight = |attacker, target, party| {
        let sim = universe.cell_mut(home).ok_or("no cell")?.sim_mut();
        for id in [enemy, friend] {
            sim.change_craft(id, |craft| {
                craft.pilot = Some(CraftPilot {
                    target: (id == attacker).then_some(target),
                    party: party && id == friend,
                    ..CraftPilot::default()
                });
            });
        }
        Ok::<_, String>(refusal(&mut universe, PILOT))
    };
    let attacked = fight(enemy, ship, false)?;
    let friend_attacked = fight(enemy, friend, true)?;
    let friend_attacks = fight(friend, enemy, true)?;
    let of_others = fight(enemy, friend, false)?;
    let after = fight(ship, enemy, true)?;
    let fights = [attacked, friend_attacked, friend_attacks];
    check(
        jump == Some(JUMPS)
            && lands == Some(LANDS)
            && others == [None; 4]
            && fights == [Some(FIGHTS); 3]
            && [of_others, after] == [None; 2],
        format!(
            "in a jump: {jump:?}. On the way down: {lands:?}. Charging, in a fast flight, at a place of the story and in open space: {others:?}. When somebody attacks the ship or one that fights for the party, or this one attacks: {fights:?}. While others fight: {of_others:?}. After the fight: {after:?}"
        ),
    )
}

/// The host says where the ship is, also when it is at a dock port. During a fast flight the save
/// has the name of the planet or of the star system there.
fn places() -> Result<String, String> {
    let (mut universe, home) = vehicle_fixtures::landing::in_space()?;
    let ship = own_ship(&mut universe, PILOT).ok_or("the player is in no ship")?;
    let mut with = |change: &dyn Fn(&mut CraftState)| {
        let cell = universe.cell_mut(home).ok_or("no cell")?;
        cell.sim_mut().change_craft(ship, |craft| change(craft));
        let seen = look(&mut universe, PILOT).ok_or("no answer")?;
        let level = universe.cell(home).ok_or("no cell")?.sim().level().clone();
        let at = place(&mut universe, PILOT);
        let title = crate::campaign_host::title_in_space(&level, at.as_ref(), None);
        Ok::<_, String>((seen.at, title))
    };
    let (free, _) = with(&|_| {})?;
    let (held, _) = with(&|craft| {
        if let Some(body) = &mut craft.body {
            body.contact = Contact::Docked(SimId(9_999), 0);
        }
    })?;
    // The planets of KOTOR have their names in the files of the game. This system has its own.
    let system = InternId::of("kjk.space:system/halvane");
    let (fast, title) = with(&|craft| {
        if let Some(body) = &mut craft.body {
            body.contact = Contact::Free;
        }
        craft.travel = Some(Travel::Cruise(Cruise {
            system,
            at_mm: [1_000_000_000_000_000, 0, 0],
            vel_mm_s: [0; 3],
            target: None,
        }));
    })?;
    let Whereabouts::Space(in_space) = free else {
        return Err(format!("the ship is {free:?}"));
    };
    let wanted = Whereabouts::Space(Stay {
        is_held: true,
        ..in_space
    });
    check(
        in_space.ship == Some(ship)
            && in_space.system.is_some()
            && in_space.near.is_some()
            && !in_space.is_held
            && held == wanted
            && fast == Whereabouts::OnWay
            && title.as_deref() == Some("Halvane - Space"),
        format!(
            "after a launch the ship is {free:?}, at a dock port it is {held:?}, and in a fast flight {fast:?}. A save there is called {title:?}"
        ),
    )
}

pub fn probes() -> Checks {
    vec![
        ("the moments of a flight that owe an autosave", moments()),
        ("a flight in the simulation", journey_in_the_sim()),
        ("an autosave waits", waits()),
        ("where the ship is", places()),
    ]
}
