//! Checks of the ships that a player finds at a point of interest.
//!
//! A mod adds the place of an old battle near kjk's own planet Halvane Prime. Two raiders
//! attack two traders there, and one of the traders is out of action already.

use std::collections::{BTreeMap, BTreeSet};

use sim::action::Goal;
use sim::probe::{Checks, check};
use sim::{Command, TravelStep, UniverseRecording};
use sim_core::SimId;
use space_api::{EncounterEngine, EncounterProvider, HOUR_MS, Visit};
use vehicle_api::records::EncounterGroup;

use crate::ahead;
use crate::traffic::{PORTS, away, catalogs, catalogs_with, id, place_of, put_at};
use crate::travel::{Trip, level_for};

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
    trip.fly(Command::default(), 60.0)?;
    trip.reload()?;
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
    check(
        far == 0
            && whole == Some(5)
            && hulls == [vec![1_800, 1_080], vec![1_260], vec![0]]
            && aims
            && came == 1
            && fought
            && gone == 0
            && kept == Some(before.len())
            && back.len() == before.len()
            && moved < 700.0
            && lost.abs() < 200,
        format!(
            "{far} of {whole:?} ships were real while the player was 25 km away. Close to the battle the raiders had {:?} hull points, the traders {:?} and the wreck {:?}, and the raiders attacked the trader {aims}. After 45 s {came} ship more was there, and somebody was hit {fought} ({hurt} points less). When the player had left, {gone} crafts were there and {kept:?} ships were kept. A minute and a load later {} of {} ships were there again, at most {moved:.0} m from where they had been, with {lost} hull points less",
            hulls[0],
            hulls[1],
            hulls[2],
            back.len(),
            before.len(),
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
    let refused = twice.err().unwrap_or_default();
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
    // The fast flight is over, so the ship goes where the pilot looks.
    let mut nearest_km = far_km;
    let command = trip.toward(BATTLE)?;
    let is_close = trip.until(command, 120.0, |trip| {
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
    let why = replayed.as_ref().err().cloned().unwrap_or_default();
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
        ("everything is there again", again()),
        ("a provider of another crate", provided()),
        ("a flight to the place and back", flies_there()),
        (
            "a fight that is saved, turned round and replayed",
            repeats(),
        ),
    ]
}
