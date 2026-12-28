//! Checks of the sensors of ships: what they find, what hides a ship from them, and
//! who gets to know it.

use std::sync::Arc;

use collision::BoxWorld;
use record::{ContentRecords, parse_record_toml};
use sim::probe::{Checks, check};
use sim::{Command, StepReason, TickInput, Universe, UniverseHead, UniverseLoadPolicy};
use sim_core::universe::{CellFrame, CellKind, GravityField};
use sim_core::{InternId, Medium, SimId};
use sim_world::combat::sheet::factions;
use sim_world::contacts::{ContactLevel, MAX_CONTACTS, SensorContact};
use sim_world::craft::CraftPilot;

use crate::guns::{Fight, STATION, WHOLE, put};
use crate::{
    BIKE, CELL, COURIER, Drive, PLAYER, TICK_MS, TICKS_A_SECOND, checked, docks, vehicles,
};

const REGULAR: &str = "kjk.vehicles:pilot/regular";

/// The numbers of the rulebook and the records that the checks compare with.
pub(crate) struct Numbers {
    pub range_m: f32,
    bike: f32,
    station: f32,
    pub rules: vehicle_api::SensorNumbers,
    pub forget_ms: u64,
}

pub(crate) fn numbers() -> Result<Numbers, String> {
    let catalog = vehicles()?;
    let record = |name: &str| {
        let vehicle = catalog.vehicle(InternId::of(name));
        vehicle
            .map(|vehicle| &vehicle.record)
            .ok_or("no such vehicle")
    };
    Ok(Numbers {
        range_m: record(COURIER)?.sensors_m,
        bike: record(BIKE)?.signature,
        station: record(STATION)?.signature,
        rules: vehicle_api::SensorNumbers {
            identify_share: rules::vehicles::sensors::IDENTIFY_SHARE,
            scan_share: rules::vehicles::sensors::SCAN_SHARE,
            scan_ms: rules::vehicles::sensors::SCAN_MS,
            keep_share: rules::vehicles::sensors::KEEP_SHARE,
        },
        forget_ms: rules::vehicles::sensors::FORGET_MS,
    })
}

/// What the player's ship knows.
fn known(fight: &mut Fight) -> Result<Vec<SensorContact>, String> {
    let own = fight.drive.craft;
    Ok(fight.drive.snapshot()?.contacts.of(own).to_vec())
}

pub(crate) fn known_of(fight: &mut Fight, other: SimId) -> Result<Option<SensorContact>, String> {
    let known = known(fight)?;
    Ok(known.into_iter().find(|contact| contact.craft == other))
}

/// Moves a craft to `at` metres from the player's ship.
pub(crate) fn moved(fight: &mut Fight, craft: SimId, at: [f32; 3]) -> Result<(), String> {
    let middle = fight.middle()?;
    let place = std::array::from_fn(|axis| f64::from(middle[axis] + at[axis]));
    let place = sim_core::CraftPos::from_metres(place).ok_or("the place is out of reach")?;
    let cell = (fight.drive.universe.cell_mut(CELL)).ok_or("no cell")?;
    cell.sim_mut().change_craft(craft, |craft| {
        if let Some(body) = &mut craft.body {
            body.body.pos = place;
        }
    });
    Ok(())
}

/// The sensors find a ship in their range, a bike only from closer up and a station
/// from further away. Then they identify it, and from close up they scan it.
fn ranges() -> Result<String, String> {
    let numbers = numbers()?;
    let mut fight = Fight::new()?;
    let mut said = Vec::new();
    for (vehicle, signature) in [
        (COURIER, 1.0),
        (BIKE, numbers.bike),
        (STATION, numbers.station),
    ] {
        let reach = numbers.range_m * signature;
        let craft = fight.target(vehicle, [0.0, reach + 60.0, 0.0], 0.0, [0.0; 3])?;
        fight.wait(0.2);
        let outside = known_of(&mut fight, craft)?;
        moved(&mut fight, craft, [0.0, reach - 60.0, 0.0])?;
        fight.wait(0.2);
        let edge = known_of(&mut fight, craft)?.map(|contact| contact.level);
        // Past the edge again, and then past the wider edge for known ships.
        moved(&mut fight, craft, [0.0, reach + 60.0, 0.0])?;
        fight.wait(numbers.forget_ms as f32 / 1_000.0 + 0.5);
        let kept = known_of(&mut fight, craft)?.is_some();
        let far = reach * numbers.rules.keep_share + 60.0;
        moved(&mut fight, craft, [0.0, far, 0.0])?;
        fight.wait(numbers.forget_ms as f32 / 1_000.0 - 0.3);
        let remembered = known_of(&mut fight, craft)?.is_some();
        fight.wait(0.6);
        let lost = known_of(&mut fight, craft)?.is_none();
        moved(
            &mut fight,
            craft,
            [0.0, reach * numbers.rules.identify_share - 60.0, 0.0],
        )?;
        fight.wait(0.2);
        let close = known_of(&mut fight, craft)?.map(|contact| contact.level);
        moved(
            &mut fight,
            craft,
            [0.0, reach * numbers.rules.scan_share - 60.0, 0.0],
        )?;
        let scan_s = numbers.rules.scan_ms as f32 / 1_000.0;
        fight.wait(scan_s - 0.3);
        let nearly = known_of(&mut fight, craft)?.map(|contact| contact.level);
        fight.wait(0.6);
        let scanned = known_of(&mut fight, craft)?.map(|contact| contact.level);
        let is_right = outside.is_none()
            && edge == Some(ContactLevel::Detected)
            && [kept, remembered, lost] == [true; 3]
            && [close, nearly] == [Some(ContactLevel::Identified); 2]
            && scanned == Some(ContactLevel::Scanned);
        if !is_right {
            return Err(format!(
                "`{vehicle}` with a range of {reach:.0} m: {outside:?} outside, {edge:?} at the edge, kept {kept}, remembered {remembered}, lost {lost}, {close:?} closer up, {nearly:?} before the end of the scan and {scanned:?} after it"
            ));
        }
        said.push(format!("{reach:.0} m"));
        moved(&mut fight, craft, [0.0, 0.0, 60_000.0])?;
    }
    Ok(format!(
        "a courier is found from {}, a bike from {} and a station from {} on",
        said[0], said[1], said[2]
    ))
}

/// A station hides a ship behind it, and the sensors forget that ship after a
/// while. The station itself is seen.
fn station_hides() -> Result<String, String> {
    let numbers = numbers()?;
    let mut fight = Fight::new()?;
    let station = fight.target(STATION, [600.0, 0.0, 0.0], 0.0, [0.0; 3])?;
    let craft = fight.target(COURIER, [1_200.0, 0.0, 0.0], 0.0, [0.0; 3])?;
    fight.wait(0.2);
    let hidden = known_of(&mut fight, craft)?.is_none();
    let sees_station = known_of(&mut fight, station)?.is_some();
    moved(&mut fight, craft, [1_200.0, 200.0, 0.0])?;
    fight.wait(0.2);
    let seen = known_of(&mut fight, craft)?.is_some();
    moved(&mut fight, craft, [1_200.0, 0.0, 0.0])?;
    fight.wait(numbers.forget_ms as f32 / 1_000.0 + 0.3);
    let gone = known_of(&mut fight, craft)?.is_none();
    check(
        [hidden, sees_station, seen, gone] == [true; 4],
        format!(
            "hidden behind the station {hidden}, the station found {sees_station}, seen beside it {seen}, forgotten behind it {gone}"
        ),
    )
}

/// A planet hides a ship on its other side.
fn planet_hides() -> Result<String, String> {
    const RADIUS_M: u32 = 1_000;
    let catalog = Arc::new(vehicles()?);
    let level = docks::level_of("orbit", BoxWorld::new(), &catalog);
    let mut frame = CellFrame::root(CELL).of_kind(CellKind::Space);
    frame.gravity = GravityField::Radial {
        thousandths: 0,
        radius_m: RADIUS_M,
    };
    frame.medium = Medium::Vacuum;
    let mut fight = Fight::with(Drive::in_frame(level, frame, 1)?, WHOLE)?;
    let own = fight.drive.craft;
    let place = |fight: &mut Fight, craft: SimId, to: [f32; 3]| -> Result<(), String> {
        let middle = fight.middle()?;
        moved(
            fight,
            craft,
            std::array::from_fn(|axis| to[axis] - middle[axis]),
        )
    };
    place(&mut fight, own, [1_200.0, 0.0, 0.0])?;
    let craft = fight.target(COURIER, [0.0, 500.0, 0.0], 0.0, [0.0; 3])?;
    let mut seen = Vec::new();
    for to in [
        [1_200.0, 500.0, 0.0],
        [-1_200.0, 0.0, 0.0],
        [0.0, 1_200.0, 0.0],
        [600.0, 1_200.0, 0.0],
    ] {
        place(&mut fight, craft, to)?;
        fight.wait(numbers()?.forget_ms as f32 / 1_000.0 + 0.3);
        seen.push(known_of(&mut fight, craft)?.is_some());
    }
    check(
        seen == [true, false, false, true],
        format!(
            "on this side {}, on the other side {}, a quarter around {}, and past the edge {}",
            seen[0], seen[1], seen[2], seen[3]
        ),
    )
}

/// An AI pilot attacks nobody whom the sensors of the ship have not found. The
/// pilot of a ship without sensors sees as far as the pilot's record says.
fn guides_pilots() -> Result<String, String> {
    let run = |sensors: Option<f32>| -> Result<bool, String> {
        let text = format!(
            "schema = 1\n[[records]]\nrecord = \"{COURIER}\"\n[records.fields]\nsensors_m = {:.1}\n",
            sensors.unwrap_or(0.0)
        );
        let own = [(
            "probe.sensors".to_string(),
            parse_record_toml(&text, "probe.rec.toml")?,
        )];
        let records: ContentRecords = vehicle_builtin::records()?.with(&own)?;
        let drive = Drive::on_foot(BoxWorld::new(), checked(&records)?, true)?;
        let mut fight = Fight::with(drive, WHOLE)?;
        let middle = fight.middle()?;
        let at = [middle[0] + 3_000.0, middle[1], middle[2]];
        let pilot = CraftPilot::new(InternId::of(REGULAR), factions::HOSTILE_1);
        let start = (180.0, [0.0; 3]);
        let hunter = put(&mut fight.drive, COURIER, at, start, (WHOLE, Some(pilot)))?;
        fight.wait(1.0);
        let craft = fight
            .drive
            .universe
            .craft(hunter)
            .ok_or("the ship is gone")?;
        Ok(craft.pilot.and_then(|pilot| pilot.target) == Some(fight.drive.craft))
    };
    let (none, short, long) = (run(None)?, run(Some(2_500.0))?, run(Some(3_500.0))?);
    check(
        none && !short && long,
        format!(
            "the pilot attacks a ship 3 km away without sensors {none}, with sensors for 2.5 km {short} and with sensors for 3.5 km {long}"
        ),
    )
}

/// A ship keeps the nearest contacts when there are too many.
fn keeps_the_nearest() -> Result<String, String> {
    let mut fight = Fight::new()?;
    let mut crafts = Vec::new();
    for nth in 0..MAX_CONTACTS + 6 {
        // The first ones are the furthest away.
        let at = [0.0, 6_000.0 - 60.0 * nth as f32, 0.0];
        crafts.push(fight.target(COURIER, at, 0.0, [0.0; 3])?);
    }
    fight.wait(0.2);
    let known: Vec<SimId> = known(&mut fight)?
        .iter()
        .map(|contact| contact.craft)
        .collect();
    check(
        known == crafts[6..],
        format!("{} of {} ships are known", known.len(), crafts.len()),
    )
}

/// No client gets the contacts, and a loaded game has the same ones.
fn stays_with_the_host() -> Result<String, String> {
    let mut fight = Fight::new()?;
    let craft = fight.target(COURIER, [900.0, 0.0, 0.0], 0.0, [30.0, 0.0, 0.0])?;
    fight.wait(1.0);
    let snapshot = fight.drive.snapshot()?;
    let mut without = snapshot.clone();
    without.contacts.clear();
    let is_secret = snapshot.hash() == without.hash()
        && snapshot.authority_hash() != without.authority_hash()
        && snapshot.split().hash() == snapshot.hash();
    let joined = sim::Snapshot::join(&snapshot.split()).map_err(|error| error.to_string())?;
    let is_whole = joined.contacts == snapshot.contacts && !snapshot.contacts.is_empty();
    let head = fight.drive.universe.to_head().encode();
    let level = fight.drive.level.clone();
    let head = UniverseHead::decode(&head).map_err(|error| error.to_string())?;
    let mut saved = Universe::from_head(&head, |_| level.clone(), UniverseLoadPolicy::default())
        .map_err(|error| error.to_string())?
        .universe;
    let mut input = TickInput::default();
    input.insert(PLAYER, Command::default());
    for _ in 0..6 * TICKS_A_SECOND {
        fight.drive.step(Command::default(), None);
        saved.step(fight.drive.tick, &input, TICK_MS, StepReason::Authority);
        let own = fight.drive.snapshot()?.contacts;
        let other = saved.cell_mut(CELL).ok_or("no cell")?.snapshot().contacts;
        if own != other {
            return Err(format!(
                "the loaded game differs in tick {}",
                fight.drive.tick
            ));
        }
    }
    let level = known_of(&mut fight, craft)?.map(|contact| contact.level);
    check(
        is_secret && is_whole && level == Some(ContactLevel::Scanned),
        format!(
            "secret {is_secret}, whole after a checkpoint {is_whole}, and the same for 6 s after loading, until {level:?}"
        ),
    )
}

/// The probe group `sensors`.
pub fn probes() -> Checks {
    vec![
        ("sensors find ships by their range", ranges()),
        ("a station hides a ship", station_hides()),
        ("a planet hides a ship", planet_hides()),
        ("an AI pilot attacks what the sensors find", guides_pilots()),
        ("the nearest contacts count", keeps_the_nearest()),
        ("only the host knows the contacts", stays_with_the_host()),
    ]
}
