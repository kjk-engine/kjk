//! Checks of what AI pilots do about a fight as a whole: that they flee, throw their cargo
//! away, surrender and call for help, and that the others act on it.
//!
//! The ships are 20 km from the player, who sees and does nothing.

use sim::Command;
use sim::fight_groups::{self, Fate, Group, Terms};
use sim::probe::{Checks, check};
use sim::{StepReason, TickInput, Universe, UniverseHead, UniverseLoadPolicy};
use sim_core::{InternId, SimId};
use sim_world::combat::sheet::factions;
use sim_world::craft::{Cargo, Choice, CraftPilot, Order, RigidState};
use vehicle_api::Detail;

use crate::guns::{Fight, Hull, WHOLE, put};
use crate::parts::change_of;
use crate::{COURIER, PLAYER, TICK_MS, TICKS_A_SECOND, length};

const FREIGHTER: &str = "kjk.vehicles:vehicle/freighter";
const TRADER: &str = "kjk.vehicles:pilot/trader";
const PATROL: &str = "kjk.vehicles:pilot/patrol";
const RAIDER: &str = "kjk.vehicles:pilot/raider";

/// Where the ships of the checks are, seen from the player's ship, in metres.
const THERE: [f32; 3] = [20_000.0, 0.0, 0.0];

/// A ship with `hull` points and the pilot `pilot`, `at` metres from [`THERE`]. The traders
/// and patrols are on the side of the players.
fn ship(
    fight: &mut Fight,
    (vehicle, pilot, cargo): (&str, &str, Cargo),
    at: [f32; 3],
    yaw: f32,
    hull: Hull,
) -> Result<SimId, String> {
    let middle = fight.middle()?;
    let at = std::array::from_fn(|axis| middle[axis] + THERE[axis] + at[axis]);
    let faction = match pilot {
        RAIDER => factions::HOSTILE_1,
        _ => factions::NEUTRAL,
    };
    let pilot = CraftPilot {
        party: pilot != RAIDER,
        cargo,
        ..CraftPilot::new(InternId::of(pilot), faction)
    };
    let way = (yaw, [0.0; 3]);
    put(&mut fight.drive, vehicle, at, way, (hull, Some(pilot)))
}

fn pilot(fight: &mut Fight, craft: SimId) -> Result<CraftPilot, String> {
    let state = fight.drive.universe.craft(craft).ok_or("a ship is gone")?;
    state.pilot.ok_or("a ship has no pilot".into())
}

fn body(fight: &mut Fight, craft: SimId) -> Result<RigidState, String> {
    let craft = fight.drive.universe.craft(craft);
    let body = craft.and_then(|craft| craft.body);
    Ok(body.ok_or("a ship is gone")?.body)
}

fn apart(fight: &mut Fight, a: SimId, b: SimId) -> Result<f32, String> {
    Ok(length(body(fight, a)?.pos.minus(body(fight, b)?.pos)))
}

/// A trader fights while it has enough hull points. Then it throws its cargo away and flees.
fn drops_and_flees() -> Result<String, String> {
    let mut fight = Fight::new()?;
    let trader = (COURIER, TRADER, Cargo::Own);
    let trader = ship(&mut fight, trader, [0.0; 3], 0.0, WHOLE)?;
    let raider = (COURIER, RAIDER, Cargo::None);
    let raider = ship(&mut fight, raider, [1_500.0, 0.0, 0.0], 180.0, WHOLE)?;
    fight.wait(0.5);
    let whole = pilot(&mut fight, trader)?;
    change_of(&mut fight, trader, |systems| systems.hull = 800)?;
    fight.wait(0.1);
    let hit = pilot(&mut fight, trader)?;
    fight.wait(0.5);
    let flees = pilot(&mut fight, trader)?;
    let before = apart(&mut fight, trader, raider)?;
    fight.wait(20.0);
    let after = apart(&mut fight, trader, raider)?;
    check(
        (whole.choice, whole.cargo, whole.target) == (Choice::Fight, Cargo::Own, Some(raider))
            && (hit.choice, hit.cargo) == (Choice::DropCargo, Cargo::Dropped)
            && (flees.choice, flees.target) == (Choice::Flee, None)
            && after > before,
        format!(
            "a whole ship chose {:?}. With 44% of the hull it chose {:?} and then {:?}. The raider was {before:.0} m away, and {after:.0} m after 20 s",
            whole.choice, hit.choice, flees.choice
        ),
    )
}

/// A ship that is too slow to flee surrenders. Nobody attacks it any longer, and it keeps to
/// this after a repair.
fn gives_up() -> Result<String, String> {
    let mut fight = Fight::new()?;
    let trader = (FREIGHTER, TRADER, Cargo::None);
    let trader = ship(&mut fight, trader, [0.0; 3], 0.0, Some(1_200))?;
    let raider = (COURIER, RAIDER, Cargo::None);
    let raider = ship(&mut fight, raider, [1_000.0, 0.0, 0.0], 180.0, WHOLE)?;
    fight.wait(0.5);
    let gave = pilot(&mut fight, trader)?.choice;
    // The shots that were in the air arrive.
    fight.wait(3.0);
    let hull = fight.hull(trader)?;
    let mut fired = 0;
    for _ in 0..15 * TICKS_A_SECOND {
        fight.drive.step(Command::default(), None);
        fired += fight.shots()?.len();
    }
    let kept = fight.hull(trader)?;
    let target = pilot(&mut fight, raider)?.target;
    let speed = length(body(&mut fight, trader)?.vel);
    change_of(&mut fight, trader, |systems| systems.hull = 4_000)?;
    fight.wait(1.0);
    let whole = pilot(&mut fight, trader)?.choice;
    check(
        gave == Choice::Surrender
            && hull == kept
            && fired == 0
            && target.is_none()
            && speed < 1.0
            && whole == Choice::Surrender,
        format!(
            "it chose {gave:?} with {hull} points and had {kept} after 15 s, in which {fired} shots flew. It stood still at {speed:.2} m/s, and a repair did not change its mind"
        ),
    )
}

/// A trader calls for help. An idle patrol 12 km away comes, and one that is farther away
/// does not hear it. When the enemy is out of action, everybody goes back to what they did.
fn calls_for_help() -> Result<String, String> {
    let mut fight = Fight::new()?;
    let trader = (COURIER, TRADER, Cargo::None);
    let trader = ship(&mut fight, trader, [0.0; 3], 0.0, Some(800))?;
    let raider = (COURIER, RAIDER, Cargo::None);
    let raider = ship(&mut fight, raider, [1_500.0, 0.0, 0.0], 180.0, WHOLE)?;
    let guard = (COURIER, PATROL, Cargo::None);
    let near = ship(&mut fight, guard, [0.0, 12_000.0, 0.0], 0.0, WHOLE)?;
    let far = ship(&mut fight, guard, [0.0, -17_000.0, 0.0], 0.0, WHOLE)?;
    fight.wait(0.5);
    let called = pilot(&mut fight, trader)?;
    let orders = [
        pilot(&mut fight, near)?.order,
        pilot(&mut fight, far)?.order,
    ];
    let mut closest = f32::MAX;
    let mut came_s = 0;
    for second in 1..=90 {
        fight.wait(1.0);
        closest = closest.min(apart(&mut fight, near, raider)?);
        if closest < 1_500.0 {
            came_s = second;
            break;
        }
    }
    change_of(&mut fight, raider, |systems| systems.hull = 0)?;
    fight.wait(0.5);
    let after = pilot(&mut fight, trader)?;
    let order = pilot(&mut fight, near)?.order;
    check(
        called.has_called
            && orders == [Order::Attack(raider), Order::Free]
            && came_s > 0
            && order == Order::Free
            && (after.choice, after.has_called) == (Choice::Fight, false),
        format!(
            "the trader called {}. The patrols have the orders {orders:?}. The near one was {closest:.0} m from the enemy after {came_s} s. Then it had the order {order:?}, and the trader chose {:?}",
            called.has_called, after.choice
        ),
    )
}

/// A raider that has taken cargo flies away with it, although its ship is whole.
fn keeps_its_loot() -> Result<String, String> {
    let mut fight = Fight::new()?;
    let guard = (FREIGHTER, PATROL, Cargo::None);
    let guard = ship(&mut fight, guard, [0.0; 3], 0.0, WHOLE)?;
    let mut apart_m = Vec::new();
    let mut chose = Vec::new();
    for (cargo, aside) in [(Cargo::None, 300.0), (Cargo::Loot, -300.0)] {
        let raider = (COURIER, RAIDER, cargo);
        let raider = ship(&mut fight, raider, [2_000.0, aside, 0.0], 180.0, WHOLE)?;
        fight.wait(0.2);
        chose.push(pilot(&mut fight, raider)?.choice);
        fight.wait(30.0);
        apart_m.push(apart(&mut fight, guard, raider)?);
        change_of(&mut fight, raider, |systems| systems.hull = 0)?;
        fight.wait(0.2);
    }
    check(
        chose == [Choice::Fight, Choice::Flee] && apart_m[1] > 4_000.0,
        format!(
            "without loot it chose {:?}, and with loot {:?}. After 30 s it was {:.0} m away",
            chose[0], chose[1], apart_m[1]
        ),
    )
}

/// A saved game goes on in the same way while one ship flees and another one comes to help.
fn goes_on() -> Result<String, String> {
    let mut fight = Fight::new()?;
    let trader = (COURIER, TRADER, Cargo::Own);
    let trader = ship(&mut fight, trader, [0.0; 3], 0.0, Some(800))?;
    let raider = (COURIER, RAIDER, Cargo::None);
    ship(&mut fight, raider, [1_500.0, 0.0, 0.0], 180.0, WHOLE)?;
    let guard = (COURIER, PATROL, Cargo::None);
    ship(&mut fight, guard, [0.0, 9_000.0, 0.0], 0.0, WHOLE)?;
    fight.wait(3.0);
    let then = pilot(&mut fight, trader)?;
    let head = fight.drive.universe.to_head().encode();
    let level = fight.drive.level.clone();
    let head = UniverseHead::decode(&head).map_err(|error| error.to_string())?;
    let mut saved = Universe::from_head(&head, |_| level.clone(), UniverseLoadPolicy::default())
        .map_err(|error| error.to_string())?
        .universe;
    let mut input = TickInput::default();
    input.insert(PLAYER, Command::default());
    for _ in 0..12 * TICKS_A_SECOND {
        let own = fight.drive.step(Command::default(), None);
        let tick = fight.drive.tick;
        let step = saved.step(tick, &input, TICK_MS, StepReason::Authority);
        if step.universe_hash() != own.universe_hash() {
            return Err(format!("the loaded game differs in tick {tick}"));
        }
    }
    check(
        then.has_called && then.cargo == Cargo::Dropped && then.choice == Choice::Flee,
        format!(
            "the same for 12 s. When it was saved, the trader had called {}, its cargo was {:?} and it chose {:?}",
            then.has_called, then.cargo, then.choice
        ),
    )
}

/// Whole fights without a game: the same seed gives the same fight, and a trader against
/// three raiders loses its cargo and gets away while they take it.
fn whole_fights() -> Result<String, String> {
    let catalog = crate::matchups::catalog()?;
    let group = |pilot: &str, count: u8, cargo: Cargo| Group {
        ship: InternId::of(COURIER),
        pilot: InternId::of(pilot),
        count,
        cargo,
    };
    let groups = [group(TRADER, 1, Cargo::Own), group(RAIDER, 3, Cargo::None)];
    let run = |seed: u64| {
        let terms = Terms {
            seed,
            most_s: 600,
            detail: Detail::Full,
        };
        fight_groups::run(&catalog, &groups, terms)
    };
    let first = run(1)?;
    let is_same = first == run(1)?;
    let mut courses = vec![first];
    for seed in 2..=6 {
        courses.push(run(seed)?);
    }
    let traders = courses.iter().map(|course| course.ships[0][0]);
    let dropped = traders.clone().filter(|ship| ship.has_dropped).count();
    let fates: Vec<(Fate, u32)> = traders
        .map(|ship| (ship.fate, ship.until_s.round() as u32))
        .collect();
    let is_other = courses[1..].iter().any(|course| *course != courses[0]);
    check(
        is_same
            && is_other
            && dropped == 6
            && fates
                .iter()
                .all(|(fate, _)| matches!(fate, Fate::Fled | Fate::Fights)),
        format!(
            "{dropped} of 6 traders dropped the cargo. The fights ended after so many seconds: {fates:?}"
        ),
    )
}

/// The probe group `choices of pilots`.
pub fn probes() -> Checks {
    vec![
        ("a trader drops its cargo and flees", drops_and_flees()),
        ("a slow ship surrenders", gives_up()),
        ("a patrol comes when a trader calls", calls_for_help()),
        ("a raider keeps its loot", keeps_its_loot()),
        ("a saved game goes on while a ship flees", goes_on()),
        ("whole fights without a game", whole_fights()),
    ]
}
