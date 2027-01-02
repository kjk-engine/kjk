//! Checks of simple detail, which the crafts of a large battle have that no player can see
//! well.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Debug;
use std::sync::Arc;

use sim::fight_groups::Terms;
use sim::probe::{Checks, check};
use sim::{Command, Snapshot, StepReason, TickInput, Universe, UniverseHead, UniverseLoadPolicy};
use sim_core::{InternId, SimId};
use sim_world::combat::sheet::factions;
use sim_world::craft::{ControlFrame, CraftPilot};
use vehicle_api::{Detail, DetailLook, DetailNumbers, DetailPolicy};

use crate::battle::line_up;
use crate::guns::{Fight, STATION, WHOLE, put};
use crate::matchups::{self, LONGEST_S, MATCHUPS, Summary};
use crate::{CELL, COURIER, PLAYER, TICK_MS, TICKS_A_SECOND, length};

/// How far away from the player a large battle is, in metres.
pub(crate) const FAR_M: f32 = 9_000.0;

/// A ship that is closer to the player than this is near, in metres (`near_m` in
/// `data/rules/vehicles.toml`).
const NEAR_M: f32 = 3_000.0;

/// So many ships have full detail in the battles of these checks. The rule says 300, and a battle
/// with more ships than that would take long.
const DETAILED: i32 = 64;

/// How many stations are in the battle of [`among_stations`].
const STATIONS: u8 = 6;

/// How many shots of a simple ship fly as one (`volley` in the same file).
pub(crate) const VOLLEY: u8 = 4;

/// Lets only [`DETAILED`] ships have full detail, and returns the rules.
pub(crate) fn fewer(fight: &mut Fight) -> Result<Arc<rules::RuleBook>, String> {
    (fight.drive).change_rules(|rules| rules.vehicles.detail.crafts = DETAILED)
}

/// The shots of a battle.
#[derive(Debug, Default)]
pub(crate) struct Shots {
    /// How often a gun near the player fired so many shots as one.
    pub near: BTreeMap<u8, usize>,
    /// The same for the guns that are far away.
    pub far: BTreeMap<u8, usize>,
    /// How many other shots there were.
    others: usize,
}

/// Lets a battle go on for `seconds` and looks at every shot once. Ships that attack the
/// player do not count, and those between near and far do not either.
pub(crate) fn watch(fight: &mut Fight, seconds: u64) -> Result<Shots, String> {
    let mut shots = Shots::default();
    let mut known: BTreeSet<(SimId, u8, u64)> = BTreeSet::new();
    let own = fight.drive.craft;
    for _ in 0..seconds * TICKS_A_SECOND {
        fight.drive.step(Command::default(), None);
        let now = fight.drive.snapshot()?;
        let place = |id: SimId| {
            let craft = now.crafts.iter().find(|(other, _)| *other == id);
            let (_, craft) = craft?;
            let is_ours = craft.pilot.is_some_and(|pilot| pilot.target == Some(own));
            (!is_ours).then_some(craft.body?.body.pos)
        };
        let player = place(own).ok_or("the player's ship is gone")?;
        for shot in &now.shots {
            if !known.insert((shot.shooter, shot.gun, shot.start_ms)) {
                continue;
            }
            let Some(at) = place(shot.shooter) else {
                shots.others += 1;
                continue;
            };
            let far = length(at.minus(player));
            if far < NEAR_M - 200.0 {
                *shots.near.entry(shot.count).or_default() += 1;
            } else if far > NEAR_M + 200.0 {
                *shots.far.entry(shot.count).or_default() += 1;
            } else {
                shots.others += 1;
            }
        }
    }
    Ok(shots)
}

/// Three ships fight against three others close to the player. They face each other within the
/// range of their guns, and the player is farther away from each of them.
pub(crate) fn skirmish(fight: &mut Fight) -> Result<(), String> {
    let pairs = [-150.0, 0.0, 150.0];
    let ships = pairs.map(|up| [(-350.0, up, 0.0, true), (350.0, up, 180.0, false)]);
    for (x, up, yaw, party) in ships.into_iter().flatten() {
        let pilot = CraftPilot {
            party,
            ..CraftPilot::new(
                InternId::of("kjk.vehicles:pilot/regular"),
                factions::HOSTILE_1,
            )
        };
        let middle = fight.middle()?;
        let at = [middle[0] + x, middle[1] + 1_600.0, middle[2] + up];
        let way = (yaw, [0.0; 3]);
        put(&mut fight.drive, COURIER, at, way, (WHOLE, Some(pilot)))?;
    }
    Ok(())
}

/// With 80 ships, those that are far away fire volleys, and the six near the player do not.
/// With 40 ships nobody does.
fn far_ships_are_simple() -> Result<String, String> {
    let mut found = Vec::new();
    for ships in [80, 40] {
        let mut fight = Fight::new()?;
        fewer(&mut fight)?;
        line_up(&mut fight, ships, FAR_M)?;
        skirmish(&mut fight)?;
        found.push(watch(&mut fight, 25)?);
    }
    let [large, small] = &found[..] else {
        return Err("two battles have to be there".into());
    };
    let only = |shots: &BTreeMap<u8, usize>, count: u8| {
        shots.keys().copied().eq([count]) && shots[&count] >= 10
    };
    check(
        only(&large.near, 1)
            && only(&large.far, VOLLEY)
            && only(&small.near, 1)
            && only(&small.far, 1),
        format!("with 80 ships: {large:?}. With 40 ships: {small:?}"),
    )
}

/// Full detail is important for no ship that is only near.
struct Nobody;

impl DetailPolicy for Nobody {
    fn rank(&self, _: &DetailLook, _: &DetailNumbers) -> f32 {
        f32::INFINITY
    }
}

/// Another crate can decide who has full detail.
fn another_policy() -> Result<String, String> {
    let mut models = vehicle_builtin::models();
    models.details = Some(Arc::new(Nobody));
    let catalog = vehicle_builtin::catalog(&vehicle_builtin::records()?, &models)
        .map_err(|problems| record::list_problems(&problems))?;
    let mut fight = Fight::among_vehicles(catalog)?;
    fewer(&mut fight)?;
    line_up(&mut fight, 80, FAR_M)?;
    skirmish(&mut fight)?;
    let shots = watch(&mut fight, 25)?;
    check(
        shots.near.get(&VOLLEY).is_some_and(|count| *count >= 10),
        format!("the ships near the player fired {:?}", shots.near),
    )
}

/// A large battle goes on in the same way after it was saved.
fn goes_on() -> Result<String, String> {
    let mut fight = Fight::new()?;
    let rules = fewer(&mut fight)?;
    line_up(&mut fight, 80, FAR_M)?;
    let before = watch(&mut fight, 16)?;
    let head = fight.drive.universe.to_head().encode();
    let level = fight.drive.level.clone();
    let head = UniverseHead::decode(&head).map_err(|error| error.to_string())?;
    let policy = UniverseLoadPolicy::default();
    let mut saved = Universe::from_head_with_rules(&head, |_| level.clone(), policy, rules)
        .map_err(|error| error.to_string())?
        .universe;
    let mut input = TickInput::default();
    input.insert(PLAYER, Command::default());
    for _ in 0..8 * TICKS_A_SECOND {
        let own = fight.drive.step(Command::default(), None);
        let tick = fight.drive.tick;
        let step = saved.step(tick, &input, TICK_MS, StepReason::Authority);
        if step.universe_hash() != own.universe_hash() {
            return Err(format!("the loaded battle differs in tick {tick}"));
        }
    }
    let shots = fight.shots()?.len();
    check(
        before.far.contains_key(&VOLLEY) && shots > 0,
        format!("the same for 8 s, with {shots} shots in the air at the end"),
    )
}

/// The first line in which two values differ, as Rust prints them, after the lines around it.
fn first_difference(once: &impl Debug, again: &impl Debug) -> String {
    let (once, again) = (format!("{once:#?}"), format!("{again:#?}"));
    let mut around: Vec<&str> = Vec::new();
    for (once, again) in once.lines().zip(again.lines()) {
        let depth = (once.len() - once.trim_start().len()) / 4;
        around.truncate(depth);
        if once != again {
            let (around, once, again) = (around.join(" "), once.trim(), again.trim());
            return format!("{around} has {once} the first time and {again} the second time");
        }
        around.push(once.trim());
    }
    "one of the two has more than the other".into()
}

/// What differs between two snapshots of the same tick, if anything does.
fn difference(once: &Snapshot, again: &Snapshot) -> Option<String> {
    let crafts = || once.crafts.iter().zip(&again.crafts);
    if let Some(((id, once), (_, again))) = crafts().find(|(once, again)| once != again) {
        return Some(format!("craft {}: {}", id.0, first_difference(once, again)));
    }
    (once != again).then(|| first_difference(once, again))
}

/// A large battle does every tick twice, as a cell does when another cell took the same thing. The
/// crews of the simple ships press the same both times. The level is an area with air and gravity,
/// and only the universe knows that the cell is open space. The cell still knows it after it went
/// back.
fn is_done_again() -> Result<String, String> {
    let mut fight = Fight::new()?;
    fewer(&mut fight)?;
    line_up(&mut fight, 80, FAR_M)?;
    let before = watch(&mut fight, 16)?;
    let first = fight.drive.tick + 1;
    let cell = fight.drive.universe.cell_mut(CELL).ok_or("no cell")?;
    let mut input = TickInput::default();
    input.insert(PLAYER, Command::default());
    for tick in first..first + TICKS_A_SECOND {
        let campaign = cell.extract_campaign();
        let point = cell.rewind_point(tick);
        let once = cell.step(tick, &input, TICK_MS, StepReason::Authority);
        cell.rewind(point, &campaign, &campaign);
        let again = cell.step(tick, &input, TICK_MS, StepReason::Authority);
        if let Some(what) = difference(&once, &again) {
            return Err(format!("the battle differs in tick {tick}, {what}"));
        }
    }
    check(
        before.far.contains_key(&VOLLEY),
        "the same for 1 s in which every tick was done twice".into(),
    )
}

/// The crews of simple ships keep to what they pressed in the last tick, also when it takes
/// stations to make the battle a large one. Nobody can sit in such a station.
fn among_stations() -> Result<String, String> {
    let mut fight = Fight::new()?;
    fewer(&mut fight)?;
    let own = fight.drive.craft;
    // Together with the ship of the player these are as many as can have full detail.
    let ships = usize::try_from(DETAILED - 1).map_err(|error| error.to_string())?;
    line_up(&mut fight, ships, FAR_M)?;
    for nth in 0..STATIONS {
        let at = [-6_000.0, 0.0, nth as f32 * 1_000.0];
        put(
            &mut fight.drive,
            STATION,
            at,
            (0.0, [0.0; 3]),
            (WHOLE, None),
        )?;
    }
    fight.drive.run(Command::default(), 2.0);
    let (mut idle, mut all) = (0, 0);
    for _ in 0..TICKS_A_SECOND {
        fight.drive.step(Command::default(), None);
        let now = fight.drive.snapshot()?;
        let flown = (now.crafts.iter())
            .filter(|(id, craft)| *id != own && craft.pilot.is_some())
            .filter_map(|(_, craft)| craft.body);
        for craft in flown {
            all += 1;
            idle += usize::from(craft.control == ControlFrame::default());
        }
    }
    check(
        all > 0 && idle == 0,
        format!(
            "with {STATIONS} stations the pilots of {ships} ships let go of the controls {idle} times in {all}"
        ),
    )
}

/// Ships with simple detail take about as many points away from each other as others do, and
/// about as many fights end the same way.
fn as_strong() -> Result<String, String> {
    // With both kinds of detail these are 80 fights. They take most of the time of this group.
    const FIGHTS: u64 = 40;
    let catalog = matchups::catalog()?;
    let threads = std::thread::available_parallelism().map_or(1, |count| count.get() as u64);
    let run = |detail: Detail| {
        let courses = matchups::many(&catalog, &MATCHUPS[1], (1, FIGHTS), threads, detail)?;
        let strikes = courses.iter().flat_map(|course| &course.strikes);
        let points: f64 = strikes.map(|strike| f64::from(strike.damage)).sum();
        let seconds: f64 = courses.iter().map(|course| f64::from(course.seconds)).sum();
        Ok::<_, String>((Summary::of(&courses), points / seconds))
    };
    let (full, full_points) = run(Detail::Full)?;
    let (simple, simple_points) = run(Detail::Simple)?;
    let ratio = simple_points / full_points;
    check(
        (0.75..1.33).contains(&ratio) && (full.won[0] - simple.won[0]).abs() < 0.2,
        format!(
            "simple ships took {ratio:.2} times as many points away in a second. The better pilots won {:.0}% of the fights, and {:.0}% with full detail",
            simple.won[0] * 100.0,
            full.won[0] * 100.0
        ),
    )
}

/// The same fight with simple detail is the same fight again.
fn is_repeated() -> Result<String, String> {
    let catalog = matchups::catalog()?;
    let groups = matchups::groups(&MATCHUPS[0]);
    let run = |detail: Detail| {
        let terms = Terms {
            seed: 7,
            most_s: LONGEST_S,
            detail,
        };
        sim::fight_groups::run(&catalog, &groups, terms)
    };
    let (first, second, full) = (
        run(Detail::Simple)?,
        run(Detail::Simple)?,
        run(Detail::Full)?,
    );
    check(
        first == second && first != full,
        format!(
            "it took {:.0} s both times, and {:.0} s with full detail",
            first.seconds, full.seconds
        ),
    )
}

/// The probe group `simple detail`.
pub fn probes() -> Checks {
    vec![
        ("only far ships are simple", far_ships_are_simple()),
        ("another policy", another_policy()),
        ("a saved battle goes on", goes_on()),
        ("a battle whose ticks are done again", is_done_again()),
        ("a battle among stations", among_stations()),
        ("the same fight twice", is_repeated()),
        ("simple ships are as strong", as_strong()),
    ]
}
