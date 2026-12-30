//! Checks of the ships that a player finds at a point of interest.
//!
//! A mod adds the place of an old battle near kjk's own planet Halvane Prime. Two raiders
//! attack two traders there, and one of the traders is out of action already.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use sim::action::Goal;
use sim::probe::{Checks, check};
use sim::{Command, TravelStep, UniverseRecording};
use sim_core::{InternId, SimId};
use sim_world::craft::vehicle_buttons;
use space_api::{EncounterEngine, EncounterProvider, HOUR_MS, Visit};
use vehicle_api::records::EncounterGroup;

use crate::traffic::{PORTS, away, catalogs, catalogs_with, id, place_of, put_at};
use crate::travel::{self, Trip, level_for};
use crate::{COURIER, ahead, holding};

const BATTLE: &str = "probe.trade:poi/old_battle";
const FIGHT: &str = "probe.trade:encounter/old_battle";

const TEXT: &str = r#"
schema = 1

[[records]]
record = "probe.trade:poi/old_battle"
[records.fields]
name = "Old Battle"
parent = "kjk.space:body/halvane_prime"
what = "battle"
orbit = { radius_km = 60_000, period_days = 2 }
encounter = "probe.trade:encounter/old_battle"
again_h = 5
[records.fields.objects.capsules]
object = "kjk.vehicles:object/cargo_capsule"
count = 5
at_m = [0, 2_000, 0]
spread_m = 500
[records.fields.objects.hulk]
object = "probe.trade:object/hulk"
at_m = [0, 2_000, 1_500]
turn_deg = [90, 0, 0]

[[records]]
record = "probe.trade:object/hulk"
[records.fields]
name = "Burnt Out Hulk"
hull = [{ at = [0, 0, 0], half = [30, 12, 10] }]

[[records]]
record = "probe.trade:encounter/old_battle"
[records.fields.groups.raiders]
ship = "kjk.vehicles:vehicle/courier"
pilot = "kjk.vehicles:pilot/raider"
count = 2
at_m = [1_500, 0, 200]
hull = [1.0, 0.6]
faction = 1
attacks = "traders"
[records.fields.groups.traders]
ship = "kjk.vehicles:vehicle/courier"
pilot = "kjk.vehicles:pilot/trader"
count = 2
adrift = 1
at_m = [0, 0, 0]
hull = [0.7, 0.7]
faction = 5
[records.fields.groups.patrol]
ship = "kjk.vehicles:vehicle/courier"
pilot = "kjk.vehicles:pilot/patrol"
at_m = [-6_000, 0, 0]
facing_deg = 0
faction = 5
after_s = 40
"#;

/// The place of the battle without the objects there.
const PLACE: &str = r#"
schema = 1

[[records]]
record = "probe.trade:poi/old_battle"
[records.fields]
name = "Old Battle"
parent = "kjk.space:body/halvane_prime"
what = "battle"
orbit = { radius_km = 60_000, period_days = 2 }
encounter = "probe.trade:encounter/old_battle"
"#;

/// Three raiders against a freighter and its escort.
const CONVOY: &str = r#"
[[records]]
record = "probe.trade:encounter/old_battle"
[records.fields.groups.a_freighter]
ship = "kjk.vehicles:vehicle/freighter"
pilot = "probe.trade:pilot/captain"
at_m = [0, 0, 0]
faction = 5
[records.fields.groups.b_escort]
ship = "kjk.vehicles:vehicle/courier"
pilot = "kjk.vehicles:pilot/regular"
at_m = [0, 300, 0]
faction = 5
attacks = "c_raiders"
[records.fields.groups.c_raiders]
ship = "kjk.vehicles:vehicle/courier"
pilot = "kjk.vehicles:pilot/regular"
count = 3
at_m = [2_500, 0, 200]
faction = 1
attacks = "a_freighter"
"#;

/// The pilot of the freighter. The game goes on without this record.
const CAPTAIN: &str = r#"
[[records]]
record = "probe.trade:pilot/captain"
[records.fields]
model = "fighter"
"#;

/// Three groups of twelve ships that are no enemies.
const CROWD: &str = r#"
[[records]]
record = "probe.trade:encounter/old_battle"
[records.fields.groups.a]
ship = "kjk.vehicles:vehicle/courier"
pilot = "kjk.vehicles:pilot/trader"
count = 12
at_m = [0, 0, 0]
faction = 5
[records.fields.groups.b]
ship = "kjk.vehicles:vehicle/courier"
pilot = "kjk.vehicles:pilot/trader"
count = 12
at_m = [0, 0, 800]
faction = 5
[records.fields.groups.c]
ship = "kjk.vehicles:vehicle/courier"
pilot = "kjk.vehicles:pilot/trader"
count = 12
at_m = [0, 0, -800]
faction = 5
"#;

fn near_battle(away_m: [f64; 3]) -> Result<Trip, String> {
    Trip::in_traffic(catalogs(TEXT)?, BATTLE, away_m)
}

/// The ships of the battle that are crafts.
fn real(trip: &Trip) -> BTreeSet<SimId> {
    let crafts = trip.drive.universe.encounter_crafts();
    crafts.map(|(_, craft)| craft).collect()
}

/// A ship of the battle.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Found {
    vehicle: InternId,
    at: [f64; 3],
    hull: i32,
    faction: Option<u8>,
    target: Option<SimId>,
}

fn found(trip: &mut Trip) -> Result<BTreeMap<SimId, Found>, String> {
    let ids = real(trip);
    (ids.into_iter())
        .map(|id| {
            let at = place_of(trip, id)?;
            let craft = trip.drive.universe.craft(id).ok_or("no such ship")?;
            let found = Found {
                vehicle: craft.body.map_or(InternId::NONE, |body| body.class),
                at,
                hull: craft.systems.map_or(0, |systems| systems.hull),
                faction: craft.pilot.map(|pilot| pilot.faction),
                target: craft.pilot.and_then(|pilot| pilot.target),
            };
            Ok((id, found))
        })
        .collect()
}

/// The hull points that all ships have together.
fn points(ships: &BTreeMap<SimId, Found>) -> i32 {
    ships.values().map(|ship| ship.hull).sum()
}

const FAR: [f64; 3] = [0.0, 25_000.0, 0.0];
const NEAR: [f64; 3] = [0.0, 3_000.0, 1_000.0];

/// A player flies into a fight that goes on already, leaves it and comes back.
fn goes_on() -> Result<String, String> {
    let mut trip = near_battle(FAR)?;
    trip.fly(Command::default(), 3.0)?;
    let far = real(&trip).len();
    let whole = trip.drive.universe.encounter_ships(id(BATTLE));
    put_at(&mut trip, NEAR)?;
    trip.fly(Command::default(), 1.1)?;
    let first = found(&mut trip)?;
    let of = |faction: Option<u8>| {
        let ships = first
            .iter()
            .filter(move |(_, ship)| ship.faction == faction);
        ships.map(|(id, ship)| (*id, *ship)).collect::<Vec<_>>()
    };
    let (raiders, traders, wrecks) = (of(Some(1)), of(Some(5)), of(None));
    let hulls = |ships: &[(SimId, Found)]| ships.iter().map(|(_, ship)| ship.hull).collect();
    let hulls: [Vec<i32>; 3] = [hulls(&raiders), hulls(&traders), hulls(&wrecks)];
    let aims = traders.first().is_some_and(|(trader, _)| {
        raiders
            .iter()
            .all(|(_, raider)| raider.target == Some(*trader))
    });
    // The patrol comes 40 seconds after the first player.
    trip.fly(Command::default(), 45.0)?;
    let later = found(&mut trip)?;
    let came = later.keys().filter(|id| !first.contains_key(id)).count();
    let hurt = points(&first) - points(&later).min(points(&first));
    let fought =
        (first.iter()).any(|(id, ship)| later.get(id).is_none_or(|now| now.hull < ship.hull));
    // Everybody is far away now. The next second counts.
    put_at(&mut trip, FAR)?;
    let before = found(&mut trip)?;
    trip.fly(Command::default(), 1.1)?;
    let gone = real(&trip).len();
    let kept = trip.drive.universe.encounter_ships(id(BATTLE));
    // The fight goes on without a player, also after a load. It would still be the same fight
    // when nobody had loaded.
    trip.fly(Command::default(), 30.0)?;
    trip.reload()?;
    trip.fly(Command::default(), 30.0)?;
    put_at(&mut trip, NEAR)?;
    trip.fly(Command::default(), 1.1)?;
    let back = found(&mut trip)?;
    let mut moved: f64 = 0.0;
    for own in back.values() {
        let nearest = (before.values())
            .map(|other| away(own.at, other.at))
            .fold(f64::MAX, f64::min);
        moved = moved.max(nearest);
    }
    let lost = points(&before) - points(&back);
    let can_fight = |ships: &BTreeMap<SimId, Found>, is_raider: bool| {
        let mut ships = ships.values().filter(|ship| ship.hull > 0);
        ships.any(|ship| ship.faction.is_some_and(|own| (own == 1) == is_raider))
    };
    let goes_on = can_fight(&before, true) && can_fight(&before, false);
    let ended = !can_fight(&back, true) || !can_fight(&back, false);
    check(
        far == 0
            && whole == Some(5)
            && hulls == [vec![1_800, 1_080], vec![1_260], vec![0]]
            && aims
            && came == 1
            && fought
            && gone == 0
            && kept == Some(before.len())
            && back.len() <= before.len()
            && moved < 700.0
            && if goes_on {
                lost > 0 || ended
            } else {
                lost.abs() < 200
            },
        format!(
            "{far} of {whole:?} ships were real while the player was 25 km away. Close to the battle the raiders had {:?} hull points, the traders {:?} and the wreck {:?}, and the raiders attacked the trader {aims}. After 45 s {came} ship more was there, and somebody was hit {fought} ({hurt} points less). When the player had left, {gone} crafts were there and {kept:?} ships were kept. The fight was not over then {goes_on}. A minute and a load later {} of {} ships were there again, at most {moved:.0} m from where they had been, with {lost} hull points less, and one side could not fight any longer {ended}",
            hulls[0],
            hulls[1],
            hulls[2],
            back.len(),
            before.len(),
        ),
    )
}

/// The game is saved while the ships fight without a player. It goes on with records in which the
/// pilot of the freighter is missing, so that ship takes no part in the fight. What happened to
/// its escort must not happen to the freighter.
fn changed_fight() -> Result<String, String> {
    let convoy = [PLACE, CONVOY, CAPTAIN].concat();
    let mut trip = Trip::in_traffic(catalogs(&convoy)?, BATTLE, NEAR)?;
    trip.fly(Command::default(), 1.1)?;
    let first = found(&mut trip)?;
    // The hull points of the freighter and of the courier beside it.
    let hulls = |ships: &BTreeMap<SimId, Found>| -> [Option<i32>; 2] {
        ["kjk.vehicles:vehicle/freighter", COURIER].map(|vehicle| {
            let mut own = ships.values().filter(|ship| ship.faction != Some(1));
            let ship = own.find(|ship| ship.vehicle == id(vehicle));
            ship.map(|ship| ship.hull)
        })
    };
    let before = hulls(&first);
    put_at(&mut trip, FAR)?;
    trip.fly(Command::default(), 2.1)?;
    let gone = real(&trip).len();
    // The catalog refuses an encounter that names a missing pilot. So the encounter names another
    // one now, but the freighter in the save still has the old one.
    let other = CONVOY.replacen("probe.trade:pilot/captain", "kjk.vehicles:pilot/regular", 1);
    let (vehicles, universe) = catalogs(&[PLACE, other.as_str()].concat())?;
    let (vehicles, universe) = (Arc::new(vehicles), Arc::new(universe));
    trip.catalog = Arc::clone(&universe);
    let level = trip.drive.level.clone();
    trip.drive.level = level.with_vehicles(vehicles).with_universe(universe);
    trip.reload()?;
    let now = trip.drive.universe.galaxy_ms();
    trip.drive.universe.set_galaxy_ms(now + HOUR_MS);
    trip.fly(Command::default(), 1.1)?;
    put_at(&mut trip, NEAR)?;
    trip.fly(Command::default(), 1.1)?;
    let after = found(&mut trip)?;
    let points = hulls(&after);
    check(
        before == [Some(4_000), Some(1_800)]
            && gone == 0
            && points[0] == Some(4_000)
            && points[1].is_none_or(|hull| hull < 1_800),
        format!(
            "the freighter and its escort had {before:?} hull points, and {gone} ships were real when the player had left. An hour after a load without the pilot of the freighter they had {points:?}, and {} of {} ships were there",
            after.len(),
            first.len()
        ),
    )
}

/// A place with more ships than one cell may have.
fn crowded() -> Result<String, String> {
    let catalogs = catalogs(&[PLACE, CROWD].concat())?;
    let mut trip = Trip::in_traffic(catalogs, BATTLE, NEAR)?;
    let most = rules::RuleBook::defaults().space.traffic.most as usize;
    let mut seen = Vec::new();
    for _ in 0..6 {
        trip.fly(Command::default(), 1.0)?;
        seen.push(real(&trip).len());
    }
    let all = trip.drive.universe.encounter_ships(id(BATTLE));
    check(
        all == Some(36) && seen.last() == Some(&most) && seen.iter().all(|real| *real <= most),
        format!(
            "{all:?} ships are at the place, and at most {most} may be real. In each of 6 seconds {seen:?} were real"
        ),
    )
}

/// The objects of the place that are real, each with its place.
fn things(trip: &mut Trip) -> Result<BTreeMap<SimId, [f64; 3]>, String> {
    let objects = trip.drive.universe.encounter_objects();
    let ids: Vec<SimId> = objects.map(|(_, craft)| craft).collect();
    (ids.into_iter())
        .map(|id| Ok((id, place_of(trip, id)?)))
        .collect()
}

/// A pilot takes a capsule at the place on board. The others stay where they are, also when
/// nobody is there.
fn capsules() -> Result<String, String> {
    let mut trip = near_battle(FAR)?;
    trip.fly(Command::default(), 1.1)?;
    let far = things(&mut trip)?.len();
    put_at(&mut trip, NEAR)?;
    trip.fly(Command::default(), 1.1)?;
    let first = things(&mut trip)?;
    let ships = trip.drive.universe.encounter_ships(id(BATTLE));
    let is_capsule = |trip: &mut Trip, id: SimId| {
        let craft = trip.drive.universe.craft(id);
        craft.is_some_and(|craft| craft.systems.is_some())
    };
    let ids: Vec<SimId> = first.keys().copied().collect();
    let own = ids.iter().copied().filter(|id| is_capsule(&mut trip, *id));
    let own: Vec<SimId> = own.collect();
    let taken = *own.first().ok_or("there is no capsule")?;
    let [x, y, z] = first[&taken];
    let is_near = own.iter().filter(|id| away(first[id], [x, y, z]) < 60.0);
    if is_near.count() > 1 {
        return Err("two capsules are close to each other, so the check says nothing".into());
    }
    put_at(&mut trip, [x, y, z + 20.0])?;
    trip.fly(
        holding(Command::default(), vehicle_buttons::USE_OBJECT),
        0.1,
    )?;
    // The universe looks at the place once a second.
    trip.fly(Command::default(), 1.1)?;
    let after = things(&mut trip)?;
    let is_taken = !after.contains_key(&taken) && after.len() + 1 == first.len();
    // Nobody is there, and the game is loaded.
    put_at(&mut trip, FAR)?;
    trip.fly(Command::default(), 1.1)?;
    let gone = things(&mut trip)?.len();
    trip.fly(Command::default(), 20.0)?;
    trip.reload()?;
    put_at(&mut trip, NEAR)?;
    trip.fly(Command::default(), 1.1)?;
    let back = things(&mut trip)?;
    let moved = (back.values())
        .map(|at| (after.values().map(|other| away(*at, *other))).fold(f64::MAX, f64::min))
        .fold(0.0, f64::max);
    // The time in the record is over.
    put_at(&mut trip, [0.0, 80_000.0, 0.0])?;
    trip.fly(Command::default(), 2.0)?;
    let now = trip.drive.universe.galaxy_ms();
    trip.drive.universe.set_galaxy_ms(now + 6 * HOUR_MS);
    trip.fly(Command::default(), 2.0)?;
    put_at(&mut trip, NEAR)?;
    trip.fly(Command::default(), 1.1)?;
    let again = things(&mut trip)?.len();
    check(
        far == 0
            && first.len() == 6
            && own.len() == 5
            && ships == Some(5)
            && is_taken
            && gone == 0
            && back.len() == 5
            && moved < 0.5
            && again == 6,
        format!(
            "{far} objects were real 25 km away and {} close by, {} of them capsules. {ships:?} ships were counted. The pilot took one: {is_taken}. When nobody was there {gone} were real, and later {} again, at most {moved:.2} m from where they had been. After 6 hours there were {again}",
            first.len(),
            own.len(),
            back.len(),
        ),
    )
}

/// The player leaves in the middle of the fight and comes back after a long time. The fight has
/// ended by itself, and only one side can still fight. Nothing more happens afterwards.
fn ends_alone() -> Result<String, String> {
    let armed = |ships: &BTreeMap<SimId, Found>, is_raider: bool| {
        let mut ships = ships.values().filter(|ship| ship.hull > 0);
        ships.any(|ship| ship.faction.is_some_and(|own| (own == 1) == is_raider))
    };
    let mut trip = near_battle(NEAR)?;
    trip.fly(Command::default(), 2.0)?;
    let at_first = found(&mut trip)?;
    let both_fight = armed(&at_first, true) && armed(&at_first, false);
    put_at(&mut trip, FAR)?;
    trip.fly(Command::default(), 1.1)?;
    let left = trip.drive.universe.encounter_ships(id(BATTLE));
    let mut seen = Vec::new();
    for minutes in [120, 60] {
        let now = trip.drive.universe.galaxy_ms();
        (trip.drive.universe).set_galaxy_ms(now + minutes * 60_000);
        trip.fly(Command::default(), 1.1)?;
        let there = trip.drive.universe.encounter_ships(id(BATTLE));
        let crafts = real(&trip).len();
        seen.push((there, crafts));
    }
    put_at(&mut trip, NEAR)?;
    trip.fly(Command::default(), 1.1)?;
    let back = found(&mut trip)?;
    let (raiders, others) = (armed(&back, true), armed(&back, false));
    check(
        // A ship can be destroyed before the player leaves.
        both_fight
            && left.is_some_and(|ships| (2..=5).contains(&ships))
            && seen[0] == seen[1]
            && seen[0].1 == 0
            && seen[0].0 == Some(back.len())
            && !(raiders && others),
        format!(
            "{left:?} ships were at the place when the player left after 2 s, and both sides could still fight: {both_fight}. Two hours later there were {:?}, and an hour after that {:?}. Raiders who can fight are there {raiders}, and others who can fight {others}",
            seen[0].0, seen[1].0
        ),
    )
}

/// After the time in the record everything is as it was at first.
fn again() -> Result<String, String> {
    let mut trip = near_battle(NEAR)?;
    trip.fly(Command::default(), 2.0)?;
    // The raider that was whole gets damaged.
    let first = found(&mut trip)?;
    let raider = (first.iter()).find_map(|(id, ship)| (ship.hull > 1_500).then_some(*id));
    let raider = raider.ok_or("no raider is whole")?;
    let universe = &mut trip.drive.universe;
    let cell = (universe.entity_cell(raider)).ok_or("the raider is in no cell")?;
    let cell = universe.cell_mut(cell).ok_or("the cell does not run")?;
    cell.sim_mut().change_craft(raider, |craft| {
        if let Some(systems) = &mut craft.systems {
            systems.hull = 600;
        }
    });
    let mut most = Vec::new();
    for hours in [2, 6] {
        put_at(&mut trip, [0.0, 80_000.0, 0.0])?;
        trip.fly(Command::default(), 2.0)?;
        let now = trip.drive.universe.galaxy_ms();
        trip.drive.universe.set_galaxy_ms(now + hours * HOUR_MS);
        trip.fly(Command::default(), 2.0)?;
        put_at(&mut trip, NEAR)?;
        trip.fly(Command::default(), 1.1)?;
        let raiders = found(&mut trip)?;
        let hulls = raiders.values().filter(|ship| ship.faction == Some(1));
        most.push(hulls.map(|ship| ship.hull).max());
    }
    check(
        most[0].is_some_and(|hull| hull < 1_200) && most[1].is_some_and(|hull| hull > 1_500),
        format!(
            "a raider was damaged. The best hull of the raiders had {:?} points 2 hours later, and {:?} after 6 hours more without a visitor",
            most[0], most[1]
        ),
    )
}

/// A provider that puts the ships of a battle everywhere, one more at each visit.
struct More;

impl EncounterProvider for More {
    fn create(&self, visit: &Visit<'_>) -> Option<BTreeMap<String, EncounterGroup>> {
        if visit.poi.record.what != "battle" {
            return None;
        }
        let fight = visit.vehicles.encounter(id(FIGHT))?;
        let mut groups = fight.record.groups.clone();
        groups.retain(|name, _| name == "traders");
        let traders = groups.get_mut("traders")?;
        traders.count = 3 + u8::try_from(visit.times).ok()?;
        (traders.adrift, traders.attacks) = (0, None);
        Some(groups)
    }
}

/// Only the provider of another crate says what is there.
fn provided() -> Result<String, String> {
    let catalogs = catalogs_with(TEXT, |engine| engine.encounter_provider(More))?;
    let mut trip = Trip::in_traffic(catalogs, BATTLE, NEAR)?;
    trip.fly(Command::default(), 2.0)?;
    let first = found(&mut trip)?;
    let twice = catalogs_with(TEXT, |engine| {
        engine.encounter_provider(More)?;
        engine.encounter_provider(More)
    });
    let refused = twice.err().unwrap_or_else(String::new);
    check(
        first.len() == 3
            && first.values().all(|ship| ship.faction == Some(5))
            && refused.contains("encounter provider"),
        format!(
            "{} traders were there. A second provider: {refused}",
            first.len()
        ),
    )
}

/// A ship flies fast from a station to the place, and from there back.
fn flies_there() -> Result<String, String> {
    let mut trip = Trip::in_traffic(catalogs(TEXT)?, PORTS[0], [6_000.0, 0.0, 0.0])?;
    trip.goes(Goal::Cruise(Some(id(BATTLE))))?;
    trip.until_told(200.0, TravelStep::Ended(Some(id(BATTLE))))?;
    let [x, y, z] = trip.seen_from(BATTLE)?;
    let far_km = (x * x + y * y + z * z).sqrt();
    let there = trip.drive.universe.encounter_ships(id(BATTLE));
    trip.fly(Command::default(), 1.0)?;
    let known = trip.drive.universe.encounter_ships(id(BATTLE));
    // The fast flight is over, so the pilot steers by hand.
    let mut nearest_km = far_km;
    let is_close = trip.flies_toward(BATTLE, 120.0, |trip| {
        let [x, y, z] = trip.seen_from(BATTLE)?;
        nearest_km = nearest_km.min((x * x + y * y + z * z).sqrt());
        Ok(!real(trip).is_empty())
    });
    is_close.map_err(|error| {
        format!(
            "the ship came out {far_km:.1} km from the battle and never was closer than {nearest_km:.1} km ({there:?}, then {known:?} ships were known): {error}"
        )
    })?;
    let ships = real(&trip).len();
    trip.goes(Goal::Cruise(Some(id(PORTS[0]))))?;
    trip.until_told(200.0, TravelStep::Ended(Some(id(PORTS[0]))))?;
    trip.fly(Command::default(), 2.0)?;
    let left = real(&trip).len();
    check(
        far_km < 20.0 && known == Some(5) && ships >= 4 && left == 0,
        format!(
            "the ship came out {far_km:.1} km from the battle ({there:?}, then {known:?} ships were known). Closer to it {ships} were real, and {left} after the flight back"
        ),
    )
}

/// The star system, the patrol and the pirates of the sample mod `customs`.
const CUSTOMS: [(&str, &str); 2] = [
    (
        "patrol.rec.toml",
        include_str!("../../../samples/mods/customs/records/patrol.rec.toml"),
    ),
    (
        "varn.rec.toml",
        include_str!("../../../samples/mods/customs/records/varn.rec.toml"),
    ),
];

/// A ship jumps from Halvane to the star system of the mod, flies fast to the checkpoint and goes on
/// ahead, as in the trial `customs`. Its nose points to the checkpoint when the flight ends, and
/// the two ships of the patrol are there when it comes near.
fn meets_patrol() -> Result<String, String> {
    const CHECKPOINT: &str = "customs:poi/checkpoint";
    let (varn, checkpoint) = (id("customs:body/varn"), id(CHECKPOINT));
    // These checks do not run the module of the mod, which the scanner of the patrol names.
    let texts = CUSTOMS.map(|(file, text)| (file, text.replace("hook = \"customs:scanner\"", "")));
    let files = texts.each_ref().map(|(file, text)| (*file, text.as_str()));
    let catalogs = travel::catalogs_with("customs", &files)?;
    let mut trip = Trip::in_traffic(
        catalogs,
        "kjk.space:body/halvane_prime",
        [200_000_000.0, 0.0, 0.0],
    )?;
    let mut pulled_out = 0;
    loop {
        trip.goes(Goal::Jump(id("customs:system/corsin")))?;
        let before = trip.told.len();
        trip.until(Command::default(), 600.0, |trip| {
            let new = &trip.told[before..];
            Ok((new.iter()).any(|(_, step)| {
                matches!(step, TravelStep::Exited(_) | TravelStep::Interdicted(_))
            }))
        })?;
        if (trip.told[before..].iter()).any(|(_, step)| *step == TravelStep::Exited(varn)) {
            break;
        }
        // The pirates wait on this way.
        pulled_out += 1;
        trip.fly(Command::default(), 1.0)?;
    }
    trip.fly(Command::default(), 2.0)?;
    trip.goes(Goal::Cruise(Some(checkpoint)))?;
    trip.until_told(300.0, TravelStep::Ended(Some(checkpoint)))?;
    let far_km = |trip: &mut Trip| -> Result<f64, String> {
        let at = trip.seen_from(CHECKPOINT)?;
        Ok(at.iter().map(|part| part * part).sum::<f64>().sqrt())
    };
    let out_km = far_km(&mut trip)?;
    let (nose, at) = (trip.nose()?, trip.seen_from(CHECKPOINT)?);
    let to_place = (0..3).map(|axis| -at[axis] * f64::from(nose[axis]));
    let off_deg = (to_place.sum::<f64>() / out_km).clamp(-1.0, 1.0).acos();
    let off_deg = off_deg.to_degrees();
    let mut nearest_km = out_km;
    let met = trip.until(ahead(1.0), 120.0, |trip| {
        nearest_km = nearest_km.min(far_km(trip)?);
        Ok(trip.drive.universe.encounter_crafts().count() == 2)
    });
    check(
        met.is_ok() && off_deg < 30.0,
        format!(
            "pirates stopped the ship {pulled_out} times. It came out {out_km:.1} km from the checkpoint with its nose {off_deg:.0} degrees beside it, and was {nearest_km:.1} km away at the closest. {} ships of the patrol are there",
            trip.drive.universe.encounter_crafts().count(),
        ),
    )
}

/// The same is the same after loads, with the cells in the other order, and in a recording.
fn repeats() -> Result<String, String> {
    let run = |saves: bool, backwards: bool, records: bool| -> Result<Trip, String> {
        let mut trip = near_battle([-12_000.0, 1_000.0, 1_000.0])?;
        trip.backwards = backwards;
        if records {
            trip.recording = Some(UniverseRecording::start(&mut trip.drive.universe));
        }
        for part in 0..5 {
            let command = match part {
                0 | 1 => ahead(1.0),
                _ => Command::default(),
            };
            trip.fly(command, 12.0)?;
            if saves {
                trip.reload()?;
            }
        }
        Ok(trip)
    };
    let mut plain = run(false, false, true)?;
    let (saved, turned) = (run(true, false, false)?, run(false, true, false)?);
    let recording = plain.recording.take().ok_or("there is no recording")?;
    let level = plain.drive.level.clone();
    let replayed = UniverseRecording::decode(&recording.encode())
        .map_err(|error| error.to_string())?
        .replay(|cell| level_for(cell, &level));
    let why = replayed.as_ref().err().cloned().unwrap_or_else(String::new);
    let ships = real(&plain).len();
    check(
        plain.hash == saved.hash && plain.hash == turned.hash && replayed.is_ok() && ships > 0,
        format!(
            "{ships} ships were real at the end. Equal after loads {}, with the cells in the other order {}, in a recording {} {why}",
            plain.hash == saved.hash,
            plain.hash == turned.hash,
            replayed.is_ok()
        ),
    )
}

/// The probe group `points of interest`.
pub fn probes() -> Checks {
    vec![
        ("a fight that goes on already", goes_on()),
        ("a fight ends without a player", ends_alone()),
        ("a fight that ends with other records", changed_fight()),
        ("more ships at a place than a cell may have", crowded()),
        ("capsules at the place", capsules()),
        ("everything is there again", again()),
        ("a provider of another crate", provided()),
        ("a flight to the place and back", flies_there()),
        ("a patrol waits at the end of a flight", meets_patrol()),
        (
            "a fight that is saved, turned round and replayed",
            repeats(),
        ),
    ]
}
