//! Checks of long flights: a ship flies fast through a star system, and it jumps to
//! another one.
//!
//! The star systems are those of KOTOR. The lane from Dantooine to Tatooine is one of these
//! checks. It is so dangerous that something pulls every ship out of its jump, and pirates
//! wait there.

pub(crate) use vehicle_fixtures::travel::{
    DANTOOINE, DANTOOINE_KM, FIELD, GUEST, LANE, PILOT, START_KM, TATOO_SYSTEM, TATOOINE,
    TATOOINE_KM, Trip, WELL_RADII, catalogs, catalogs_of, catalogs_with, id, level_for, long,
    proof,
};

use sim::action::{Goal, TravelOrder};
use sim::probe::{Checks, check};
use sim::{Command, Origin, TravelStep, UniverseRecording};
use sim_core::quat::{cross, dot};
use sim_core::{CellId, CraftPos};
use sim_world::input::VehicleAxes;
use sim_world::travel::{Refusal, Travel};
use space_api::{Departure, Spot};
use vehicle_api::apart;

use crate::guns::put_as;
use crate::landing::SITE;
use crate::{CELL as SPACE, COURIER, TICKS_A_SECOND, ahead};

pub(crate) const DANTOOINE_SUN: &str = "kjk.space:body/dantooine_sun";
pub(crate) const DANTOOINE_SYSTEM: &str = "kjk.space:system/dantooine";

/// A gate from Dantooine to Tatooine whose pirates miss nobody, and four star systems whose ships
/// jump at most 5 light years far. A lane and two routes begin at the first of them.
const GATES: &str = r#"
schema = 1

[[records]]
record = "probe.gate:station/dantooine_gate"
[records.fields]
name = "Dantooine Gate"
parent = "kjk.space:body/dantooine"
vehicle = "kjk.vehicles:vehicle/waystation"
orbit = { radius_km = 40_000, period_days = 2 }

[[records]]
record = "probe.gate:station/tatooine_gate"
[records.fields]
name = "Tatooine Gate"
parent = "kjk.space:body/tatooine"
vehicle = "kjk.vehicles:vehicle/waystation"
orbit = { radius_km = 40_000, period_days = 2 }

[[records]]
record = "probe.gate:lane/gate"
[records.fields]
kind = "gate"
from = "probe.gate:station/dantooine_gate"
to = "probe.gate:station/tatooine_gate"
danger_thousandths = 1000

[[records]]
record = "probe.gate:galaxy/small"
[records.fields]
name = "Small"
travel = "probe.gate:travel/short"

[[records]]
record = "probe.gate:travel/short"
[records.fields]
model = "hyperdrive"
range_light_years = 5
"#;

const DANTOOINE_GATE: &str = "probe.gate:station/dantooine_gate";
const TATOOINE_GATE: &str = "probe.gate:station/tatooine_gate";

/// The star systems of the galaxy in `GATES`, and how many light years each is away from the first.
const SMALL: [(&str, i64); 5] = [("a", 0), ("b", 10), ("c", 3), ("d", 11), ("e", 12)];

/// The ways that begin at the first of them.
const WAYS: [(&str, &str); 3] = [("lane", "b"), ("route", "c"), ("route", "d")];

/// The records of `SMALL` and `WAYS`.
fn small_galaxy() -> String {
    let mut text = String::from("schema = 1\n");
    for (name, light_years) in SMALL {
        let x_km = light_years * space_api::LIGHT_YEAR_KM;
        text += &format!(
            r#"
[[records]]
record = "probe.gate:system/{name}"
[records.fields]
name = "{name}"
galaxy = "probe.gate:galaxy/small"
galaxy_km = [{x_km}, 0, 0]
stars = ["probe.gate:body/{name}"]

[[records]]
record = "probe.gate:body/{name}"
[records.fields]
name = "{name}"
kind = "star"
radius_km = 500_000
space_radius_km = 7_000_000
"#
        );
    }
    for (kind, to) in WAYS {
        text += &format!(
            r#"
[[records]]
record = "probe.gate:lane/a_{to}"
[records.fields]
kind = "{kind}"
from = "probe.gate:system/a"
to = "probe.gate:system/{to}"
"#
        );
    }
    text
}

/// A game that is saved and loaded in the middle of a flight goes on in the same way, and so
/// does one whose cells step in another order. A recording repeats all of it.
fn repeats() -> Result<String, String> {
    let mut plain = Trip::new(true)?;
    plain.recording = Some(UniverseRecording::start(&mut plain.drive.universe));
    plain.journey_to_tatooine(|_| Ok(()))?;

    let mut saved = Trip::new(true)?;
    saved.journey_to_tatooine(Trip::reload)?;
    let mut turned = Trip::new(true)?;
    turned.backwards = true;
    turned.journey_to_tatooine(|_| Ok(()))?;

    let recording = plain.recording.take().ok_or("there is no recording")?;
    let level = plain.drive.level.clone();
    let replayed = UniverseRecording::decode(&recording.encode())
        .map_err(|error| error.to_string())?
        .replay(|cell| level_for(cell, &level));
    let why = replayed.as_ref().err().cloned().unwrap_or_else(String::new);
    let [loaded, backwards] = [&saved, &turned].map(|other| other.hash == plain.hash);
    check(
        loaded && backwards && replayed.is_ok(),
        format!(
            "equal after a load in each part of the flight {loaded}, with the cells in the other order {backwards}, in a recording of {} ticks {} {why}",
            recording.ticks.len(),
            replayed.is_ok()
        ),
    )
}

/// The pilot chooses the sun, and the ship flies there by itself. Dantooine is in the way, so
/// the ship flies around it.
fn to_the_sun() -> Result<String, String> {
    let sun = id(DANTOOINE_SUN);
    let sun_km = 670_000.0;
    let mut trip = Trip::new(true)?;
    trip.goes(Goal::Cruise(Some(sun)))?;
    trip.until_told(10.0, TravelStep::Started(Some(sun)))?;
    let from_km = trip.above(DANTOOINE_SUN, sun_km)?;
    let started = trip.drive.tick;
    let (mut top_km_s, mut nearest, mut lowest) = (0.0f64, f64::MAX, f64::MAX);
    trip.until(Command::default(), 300.0, |trip| {
        lowest = lowest.min(trip.above(DANTOOINE, DANTOOINE_KM)?);
        nearest = nearest.min(trip.above(DANTOOINE_SUN, sun_km)?);
        if let Some(Travel::Cruise(cruise)) = trip.travel()? {
            top_km_s = top_km_s.max(long(cruise.vel_mm_s.map(|part| part as f64)) / 1.0e6);
        }
        Ok(trip
            .told
            .last()
            .is_some_and(|(_, what)| *what == TravelStep::Ended(Some(sun))))
    })?;
    let took_s = (trip.drive.tick - started) as f32 / TICKS_A_SECOND as f32;
    trip.fly(Command::default(), 2.0)?;
    let high_km = trip.above(DANTOOINE_SUN, sun_km)?;
    let craft = trip.drive.universe.craft(trip.ship).ok_or("no ship")?;
    check(
        high_km > 0.0
            && high_km <= sun_km / 10.0
            && nearest > 0.0
            && lowest > 400.0
            && craft.helm.is_none()
            && took_s < 150.0
            && trip.moved < 0.003,
        format!(
            "{from_km:.0} km in {took_s:.0} s with at most {top_km_s:.0} km/s, and never lower than {lowest:.0} km above Dantooine. The ship came out {high_km:.0} km above the sun and let go of the helm: {}",
            craft.helm.is_none()
        ),
    )
}

/// The pilot steers by hand in a fast flight and lets go again. The ship then turns to its goal
/// again and flies on.
fn finds_its_way() -> Result<String, String> {
    let sun = id(DANTOOINE_SUN);
    let mut trip = Trip::new(true)?;
    trip.goes(Goal::Cruise(Some(sun)))?;
    trip.until_told(10.0, TravelStep::Started(Some(sun)))?;
    trip.fly(Command::default(), 6.0)?;
    let is_ordered = |trip: &mut Trip| -> Result<bool, String> {
        let craft = trip.drive.universe.craft(trip.ship).ok_or("no ship")?;
        Ok(craft.helm.is_some())
    };
    let before = is_ordered(&mut trip)?;
    let pushes = Command {
        forward: 127,
        vehicle_axes: VehicleAxes::new([0.0, 1.0, 0.0]),
        ..Command::default()
    };
    trip.fly(pushes, 2.0)?;
    let by_hand = !is_ordered(&mut trip)?;
    let nose = trip.nose()?;
    trip.fly(Command::default(), 6.0)?;
    let turned_deg = apart(nose, trip.nose()?);
    let again = is_ordered(&mut trip)?;
    let ended = TravelStep::Ended(Some(sun));
    trip.until_told(300.0, ended)?;
    check(
        before && by_hand && again && turned_deg > 20.0,
        format!(
            "the ship had a course: {before}. The pilot ended it by hand: {by_hand}. After the pilot let go, the ship turned by {turned_deg:.0} degrees, had a course again: {again}, and arrived"
        ),
    )
}

/// Every way in which a ship cannot go, and what its pilot is told.
fn refuses() -> Result<String, String> {
    let mut trip = Trip::new(true)?;
    let go = TravelOrder::Go;
    let [dantooine, tatooine] = [DANTOOINE, TATOOINE].map(id);
    let mut wrong = Vec::new();
    let mut says = 0;
    let mut told = |what: &str, order, trip: &mut Trip, wanted: Option<Refusal>| {
        let found = trip.order(order)?;
        says += 1;
        if found != wanted {
            wrong.push(format!("{what}: {found:?} and not {wanted:?}"));
        }
        Ok::<(), String>(())
    };
    let nowhere = Some(Refusal::NoSuchPlace);
    let not_now = Some(Refusal::NotNow);
    told(
        "a stop without a flight",
        TravelOrder::Stop,
        &mut trip,
        not_now,
    )?;
    told(
        "a jump to nowhere",
        go(Goal::Jump(id("probe:body/none"))),
        &mut trip,
        nowhere,
    )?;
    told(
        "a jump to where it is",
        go(Goal::Jump(dantooine)),
        &mut trip,
        nowhere,
    )?;
    let close = Some(Refusal::TooClose(dantooine));
    told(
        "a jump beside a planet",
        go(Goal::Jump(tatooine)),
        &mut trip,
        close,
    )?;
    let other = Goal::Cruise(Some(tatooine));
    told("a flight to another system", go(other), &mut trip, nowhere)?;
    let same = Goal::Cruise(Some(dantooine));
    told("a flight to where it is", go(same), &mut trip, nowhere)?;
    // A charge that is stopped leaves nothing behind.
    told("a flight", go(Goal::Cruise(None)), &mut trip, None)?;
    told("the end of its charge", TravelOrder::Stop, &mut trip, None)?;
    trip.fly(Command::default(), 6.0)?;
    let stays = trip.travel()?.is_none() && trip.homes == [SPACE];
    let left = trip.drive.universe.active_cell_ids().len();

    // The drive is broken, and then the whole ship.
    let mut broken = Trip::new(true)?;
    broken.goes(Goal::Cruise(None))?;
    broken.until(ahead(1.0), 30.0, |trip| {
        Ok(trip.above(DANTOOINE, DANTOOINE_KM)? > DANTOOINE_KM)
    })?;
    broken.order(TravelOrder::Stop)?;
    broken.goes(Goal::Jump(tatooine))?;
    broken.fly(Command::default(), 2.0)?;
    let drive = id("hyperdrive");
    broken.change(|systems| {
        for part in systems
            .parts
            .iter_mut()
            .filter(|part| part.hardpoint == drive)
        {
            part.integrity = 0;
        }
    })?;
    broken.fly(Command::default(), 1.0)?;
    let stopped = broken.told.last().map(|(_, what)| *what);
    let no_drive = Some(Refusal::NoDrive);
    told(
        "a jump without a drive",
        go(Goal::Jump(tatooine)),
        &mut broken,
        no_drive,
    )?;
    broken.change(|systems| systems.hull = 0)?;
    told("a wreck", go(Goal::Cruise(None)), &mut broken, not_now)?;

    let mut off = Trip::new(false)?;
    told(
        "a game without cells of open space",
        go(Goal::Cruise(None)),
        &mut off,
        not_now,
    )?;
    check(
        wrong.is_empty()
            && stays
            && left == 2
            && stopped == Some(TravelStep::Stopped(Goal::Jump(tatooine))),
        format!(
            "{says} orders. {left} cells are left of a charge that was stopped. The drive broke while it charged: {stopped:?}. {}",
            wrong.join(", ")
        ),
    )
}

/// 300 ships are already where the jump ends. The ship waits as long as all of them are there, and
/// it comes out when one of them is gone.
fn waits_for_room() -> Result<String, String> {
    const GROUP: CellId = CellId(30);
    const LAST: CellId = CellId(31);
    const IN_A_ROW: usize = 23;
    let to = id(TATOOINE);
    let (entered, exited) = (TravelStep::Entered(to), TravelStep::Exited(to));
    let mut trip = Trip::new(true)?;
    trip.enters_jump()?;
    trip.until_told(60.0, TravelStep::Interdicted(Some(id(LANE))))?;
    trip.fly(Command::default(), 1.0)?;
    // Nothing pulls it out of the second jump.
    trip.goes(Goal::Jump(to))?;
    trip.until_told(15.0, entered)?;
    // The cells behind it are stored by then, so there is a place for two more.
    trip.fly(Command::default(), 8.0)?;
    let Some(Travel::Jump(jump)) = trip.travel()? else {
        return Err(format!("the ship is not in its jump: {:?}", trip.told));
    };

    // 299 ships stand in rows below the place, and the last one is far above it.
    let rows = (0..IN_A_ROW * 13).map(|nth| {
        let (column, row) = ((nth % IN_A_ROW) as f64, (nth / IN_A_ROW) as f64);
        [column * 200.0 - 2_200.0, row * 200.0 - 1_200.0, -3_000.0]
    });
    let last = std::iter::once([0.0, 0.0, 14_000.0]);
    trip.crowd(to, GROUP, rows)?;
    trip.crowd(to, LAST, last)?;

    // Nobody is there, so both cells are stored soon. Their ships count all the same.
    let now_ms = trip.drive.universe.campaign().clock.time_ms;
    let rest_s = jump.until_ms.saturating_sub(now_ms) as f32 / 1_000.0;
    trip.fly(Command::default(), rest_s + 12.0)?;
    let waits = matches!(trip.travel()?, Some(Travel::Jump(_)))
        && trip.told.last().map(|(_, what)| *what) == Some(entered);
    trip.drive.universe.discard_stored_cell(LAST)?;
    let from = trip.drive.tick;
    trip.until_told(5.0, exited)?;
    let after_s = (trip.drive.tick - from) as f32 / TICKS_A_SECOND as f32;
    check(
        waits && after_s < 1.5,
        format!(
            "whether the ship still waited 12 s after its jump was over, with 300 ships there: {waits}. It came out {after_s:.1} s after one of them was gone"
        ),
    )
}

/// A pilot who orders and stops without an end uses one cell more and not all of them. The ship
/// can still go after that.
fn keeps_one_berth() -> Result<String, String> {
    let mut trip = Trip::new(true)?;
    let [before, most, after] = trip.changes_its_mind(Goal::Cruise(None))?;
    trip.goes(Goal::Cruise(None))?;
    trip.until_told(15.0, TravelStep::Started(None))?;
    check(
        most == before + 1 && after == before,
        format!(
            "{before} cells were active before the orders, at most {most} meanwhile, and {after} after them"
        ),
    )
}

/// A project changes how many ships can be at a place before others wait. A ship takes off to a
/// planet where another ship is.
fn changed_room() -> Result<String, String> {
    let mut trip = Trip::new(true)?;
    trip.open_field()?;
    trip.goes(Goal::Land(id(SITE)))?;
    trip.until_told(20.0, TravelStep::Landed(id(SITE)))?;
    trip.fly(Command::default(), 1.0)?;
    // One courier is where the ship will come out.
    let to = id(DANTOOINE);
    trip.crowd(to, CellId(30), [[0.0, 0.0, 3_000.0]])?;

    trip.set_room(1)?;
    trip.goes(Goal::Launch)?;
    trip.until_told(15.0, TravelStep::Launched(id(SITE)))?;
    trip.fly(Command::default(), 8.0)?;
    let waits = matches!(trip.travel()?, Some(Travel::Descent(_)));
    trip.set_room(2)?;
    let from = trip.drive.tick;
    trip.until_told(5.0, TravelStep::Risen(to))?;
    let after_s = (trip.drive.tick - from) as f32 / TICKS_A_SECOND as f32;
    check(
        waits && after_s < 1.5,
        format!(
            "one ship was above the planet. Whether another ship waited 8 s after it took off, with room for one ship: {waits}. It came out {after_s:.1} s after there was room for two"
        ),
    )
}

/// 65 ships came out at a planet and stay there, 2 km from each other. The next one does not come
/// out inside of one of them.
fn beside_others() -> Result<String, String> {
    const THERE: usize = 65;
    let mut trip = Trip::new(true)?;
    trip.open_field()?;
    trip.goes(Goal::Land(id(SITE)))?;
    trip.until_told(20.0, TravelStep::Landed(id(SITE)))?;
    trip.fly(Command::default(), 1.0)?;
    let to = id(DANTOOINE);
    let (out, way) = trip.way_out(to)?;
    let side = cross(way, [0.0, 0.0, 1.0]);
    let length = dot(side, side).sqrt();
    let side = side.map(|part| part / length);
    let places: Vec<[f64; 3]> = (0..THERE)
        .map(|nth| side.map(|part| part * 2_000.0 * nth as f64))
        .collect();
    trip.crowd(to, CellId(30), places.clone())?;
    trip.goes(Goal::Launch)?;
    trip.until_told(20.0, TravelStep::Risen(to))?;
    let [x, y, z] = trip.seen_from(DANTOOINE)?.map(|km| km * 1_000.0);
    let own: [f64; 3] = std::array::from_fn(|axis| [x, y, z][axis] - out[axis] as f64 / 1_000.0);
    let nearest_m = (places.iter())
        .map(|place| long(std::array::from_fn(|axis| place[axis] - own[axis])))
        .fold(f64::MAX, f64::min);
    let away_m = long(own);
    check(
        nearest_m > 1_000.0 && away_m < 20_000.0,
        format!(
            "{THERE} ships were in a row above the planet. The next one came out {away_m:.0} m from the first of them and {nearest_m:.0} m from the nearest one"
        ),
    )
}

/// A ship flies very far while its drive charges, and it still leaves on its journey. Another ship
/// is in its cell, so a new cell waits for it from the order on.
fn far_while_it_charges() -> Result<String, String> {
    let mut trip = Trip::new(true)?;
    let ship = trip.ship;
    let still = (0.0, [0.0; 3]);
    let other = put_as(&mut trip.drive, COURIER, [0.0, 1_000.0, 0.0], still, |_| {})?;
    trip.fly(Command::default(), 0.5)?;
    let universe = &trip.drive.universe;
    let from = universe.entity_cell(ship);
    let begin = from == universe.entity_cell(other);
    trip.goes(Goal::Cruise(None))?;
    // It gets 160 km away from the place where it began. The new cell reaches 131 km far. The two
    // ships part at once when they are more than 200 km from each other.
    for _ in 0..2 {
        let universe = &mut trip.drive.universe;
        let cell = universe.entity_cell(ship).ok_or("no ship")?;
        let cell = universe.cell_mut(cell).ok_or("no cell")?;
        cell.sim_mut().change_craft(ship, |craft| {
            if let Some(body) = &mut craft.body {
                let at = body.body.pos.metres();
                body.body.pos = CraftPos::from_metres([at[0] + 80_000.0, at[1], at[2]])
                    .unwrap_or(body.body.pos);
            }
        });
        trip.fly(Command::default(), 1.2)?;
    }
    let charges = matches!(trip.travel()?, Some(Travel::Charging { .. }));
    let universe = &trip.drive.universe;
    let stays = universe.entity_cell(ship) == from && universe.entity_cell(other) == from;
    trip.until_told(10.0, TravelStep::Started(None))?;
    trip.fly(Command::default(), 2.0)?;
    let flies = matches!(trip.travel()?, Some(Travel::Cruise(_)));
    let starts = (trip.told.iter())
        .filter(|(_, what)| *what == TravelStep::Started(None))
        .count();
    let leaves = trip.drive.universe.entity_cell(ship) != from;
    check(
        begin && charges && stays && flies && starts == 1 && leaves,
        format!(
            "the ship was 160 km away from its start while it charged, and in one cell with the other ship: {}. It began its flight {starts} times, and it was in a fast flight after that: {flies}. It was in a cell of its own then: {leaves}",
            begin && charges && stays
        ),
    )
}

/// The guest comes on board while the ship charges, or gets out then.
fn waits_for_its_crew() -> Result<String, String> {
    let of = |comes: bool| {
        let mut trip = Trip::new(true)?;
        trip.open_field()?;
        trip.changes_its_crew(Goal::Cruise(None), FIELD, comes)
    };
    Ok(format!("{}. {}", of(true)?, of(false)?))
}

/// A mod ends a charge, a fast flight and a jump. The jump ends between the stars, and the
/// ship can go on from there.
fn interrupted() -> Result<String, String> {
    let mut trip = Trip::new(true)?;
    trip.recording = Some(UniverseRecording::start(&mut trip.drive.universe));
    let ship = trip.ship;
    let idle = trip.drive.universe.interrupt_travel(ship);
    let cruise = Goal::Cruise(Some(id(DANTOOINE_SUN)));
    trip.goes(cruise)?;
    trip.interrupt()?;
    let charge = trip.told.last().map(|(_, what)| *what) == Some(TravelStep::Stopped(cruise));
    trip.goes(cruise)?;
    trip.fly(Command::default(), 8.0)?;
    let flies = matches!(trip.travel()?, Some(Travel::Cruise(_)));
    trip.interrupt()?;
    let ended = matches!(trip.told.last(), Some((_, TravelStep::Ended(_)))) && flies;
    // Far enough from Dantooine for a jump.
    trip.goes(cruise)?;
    let well_km = DANTOOINE_KM * WELL_RADII * 1.2;
    trip.until(Command::default(), 60.0, |trip| {
        Ok(trip.above(DANTOOINE, DANTOOINE_KM)? > well_km)
    })?;
    trip.order(TravelOrder::Stop)?;
    trip.goes(Goal::Jump(id(TATOO_SYSTEM)))?;
    trip.until_told(15.0, TravelStep::Entered(id(TATOOINE)))?;
    trip.fly(Command::default(), 5.0)?;
    trip.interrupt()?;
    let out = trip.told.last().map(|(_, what)| *what) == Some(TravelStep::Interdicted(None));
    let cell = trip.drive.universe.entity_cell(ship).ok_or("no ship")?;
    let between = match trip.drive.universe.place_in_space(cell) {
        Some((Origin::Between(at), _)) => at,
        other => return Err(format!("the ship came out at {other:?}")),
    };
    let ends = [DANTOOINE_SYSTEM, TATOO_SYSTEM].map(|name| {
        (trip.catalog.system(id(name))).map_or([0; 3], |system| system.record.galaxy_km)
    });
    let share = (between[0] - ends[0][0]) as f64 / (ends[1][0] - ends[0][0]) as f64;
    trip.goes(Goal::Jump(id(TATOO_SYSTEM)))?;
    trip.fly(Command::default(), 1.0)?;
    let recording = trip.recording.take().ok_or("there is no recording")?;
    let level = trip.drive.level.clone();
    let replayed = UniverseRecording::decode(&recording.encode())
        .map_err(|error| error.to_string())?
        .replay(|cell| level_for(cell, &level));
    let why = replayed.as_ref().err().cloned().unwrap_or_else(String::new);
    check(
        !idle && charge && ended && out && share > 0.0 && share < 0.2 && replayed.is_ok(),
        format!(
            "a charge stopped {charge}, a fast flight ended {ended}, and a jump ended after {:.1}% of its way {out}. A ship that does not travel could be interrupted: {idle}. Equal in a recording {} {why}",
            share * 100.0,
            replayed.is_ok()
        ),
    )
}

/// A ship without a jump drive goes through a gate. Something pulls it out on the way, and it
/// comes to its goal all the same.
fn without_drive() -> Result<String, String> {
    let catalogs = catalogs_with("probe.gate", &[("gates.rec.toml", GATES)])?;
    let mut trip = Trip::in_traffic(catalogs, DANTOOINE_GATE, [3_000.0, 2_000.0, 500.0])?;
    let drive = id("hyperdrive");
    trip.change(|systems| systems.parts.retain(|part| part.hardpoint != drive))?;
    trip.fly(Command::default(), 0.5)?;
    // No gate leads there.
    let manaan = TravelOrder::Go(Goal::Jump(id("kjk.space:system/manaan")));
    let elsewhere = trip.order(manaan)?;
    trip.goes(Goal::Jump(id(TATOO_SYSTEM)))?;
    trip.until_told(15.0, TravelStep::Entered(id(TATOOINE_GATE)))?;
    trip.until_told(
        90.0,
        TravelStep::Interdicted(Some(id("probe.gate:lane/gate"))),
    )?;
    trip.fly(Command::default(), 1.0)?;
    trip.goes(Goal::Jump(id(TATOO_SYSTEM)))?;
    trip.until_told(15.0, TravelStep::Entered(id(TATOOINE)))?;
    trip.until_told(120.0, TravelStep::Exited(id(TATOOINE)))?;
    check(
        elsewhere == Some(Refusal::NoDrive),
        format!(
            "a ship without a drive was refused a jump to a system without a gate with {elsewhere:?}. It went through the gate, was pulled out and came to Tatooine"
        ),
    )
}

/// A lane leads farther than the drive of a ship reaches, and a route does not.
fn lanes_and_routes() -> Result<String, String> {
    let (_, universe) = catalogs_with(
        "probe.gate",
        &[
            ("gates.rec.toml", GATES),
            ("small.rec.toml", &small_galaxy()),
        ],
    )?;
    let from = id("probe.gate:system/a");
    let rules = universe.travel_in(from).ok_or("no travel rules")?;
    let goes = |to: &str| {
        let ask = Departure {
            catalog: &universe,
            ship: id(COURIER),
            galaxy_ms: 0,
            // Far enough from the star.
            from: Spot::In {
                system: from,
                at_mm: [20_000_000_000_000, 0, 0],
            },
            to: id(&format!("probe.gate:body/{to}")),
            drive: 1.0,
        };
        rules.plans(&ask).err()
    };
    let found = ["b", "c", "d", "e"].map(goes);
    let far = Some(Refusal::NoWay);
    check(
        found == [None, None, far, far],
        format!(
            "ships that jump 5 light years far, along a lane of 10 light years: {:?}, along a route of 3: {:?}, along a route of 11: {:?}, without a way: {:?}",
            found[0], found[1], found[2], found[3]
        ),
    )
}

pub fn probes() -> Checks {
    vec![
        ("a ship is pulled out of its jump to Tatooine", proof()),
        ("a gate takes a ship without a drive", without_drive()),
        ("lanes and routes", lanes_and_routes()),
        (
            "a ship waits for room at the end of its jump",
            waits_for_room(),
        ),
        (
            "orders that a pilot stops at once use one cell",
            keeps_one_berth(),
        ),
        (
            "a project changes how many ships can arrive",
            changed_room(),
        ),
        ("a ship arrives beside 65 others", beside_others()),
        (
            "a ship flies far while its drive charges",
            far_while_it_charges(),
        ),
        (
            "a player who comes on board while the ship charges",
            waits_for_its_crew(),
        ),
        ("a mod ends the journey of a ship", interrupted()),
        ("a ship flies to the sun", to_the_sun()),
        ("a ship finds its way again", finds_its_way()),
        ("ships that cannot go", refuses()),
        (
            "a flight that is saved, turned round and replayed",
            repeats(),
        ),
    ]
}
