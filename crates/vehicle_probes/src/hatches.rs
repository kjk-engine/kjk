//! Checks of what a player in a pod sees through its port.
//!
//! A pod has no inside, so no portal leads out of it. The host tells the player's computer where
//! the port of the pod leads, and the game draws the area or the rooms behind it from this alone.

use std::collections::BTreeMap;
use std::sync::Arc;

use sim::interest::{AddedInterest, Doors};
use sim::probe::{Checks, check};
use sim::{Command, CraftAtPort, Level, Opening, Seat, Snapshot, Universe};
use sim_core::math::{Vec3, length, sub};
use sim_core::universe::frame_xform;
use sim_core::{CellId, SimId};
use sim_world::craft::CraftBody;
use sim_world::notice::Notice;

use crate::CELL as SPACE;
use crate::docks::{ABOARD, DOCK_FRONT, Locks, port_of};
use crate::forced::{RAIDER, Raid};
use crate::openings::middle;
use crate::pods::POD;
use crate::ports::{AIRLOCK_AT, COLLAR, HALL, STATION, TEXT};
use crate::traffic::catalogs;
use crate::travel::{PILOT, Trip};

/// How far two places of the same point may be apart, in metres.
const SAME_M: f32 = 0.005;

/// The checks look at a place so far behind the port and so far to the left, in metres.
const BEHIND_M: f32 = 2.0;
const LEFT_M: f32 = 0.5;

/// A mod that can shut the port of the pod.
const LOCKED_POD: &str = r#"
[[records]]
record = "kjk.vehicles:vehicle/escape_pod"
[records.fields.hardpoints.collar]
shut_by = "probe.locks:hatch"
"#;

/// What the host tells the players in open space about crafts at ports.
fn told(universe: &mut Universe) -> Vec<CraftAtPort> {
    (universe.crafts_at_ports().remove(&SPACE)).unwrap_or_else(Vec::new)
}

fn body_of(universe: &mut Universe, craft: SimId) -> Result<CraftBody, String> {
    let body = universe.craft(craft).and_then(|craft| craft.body);
    body.ok_or_else(|| "the craft is gone".into())
}

/// What the player in the seat of `craft` sees through its port, in the cell with the craft.
fn seen_from(universe: &mut Universe, craft: SimId) -> Result<Opening, String> {
    let told = told(universe);
    let own = told.iter().find(|told| told.craft == craft);
    let own = own.and_then(CraftAtPort::looks_out);
    let own = own.ok_or_else(|| format!("the host tells only {told:?}"))?;
    let body = body_of(universe, craft)?.body;
    own.seen_with(&body)
        .ok_or_else(|| "the opening is too far away".into())
}

/// The cells that the player `seat` is sent, each with the place that the player looks from.
pub(crate) fn sent(universe: &mut Universe, seat: Seat) -> BTreeMap<CellId, Vec3> {
    let mut snapshots: BTreeMap<CellId, Arc<Snapshot>> = BTreeMap::new();
    for cell in universe.active_cell_ids() {
        let world = universe.cell_mut(cell);
        snapshots.extend(world.map(|world| (cell, Arc::new(world.snapshot()))));
    }
    let doors = Doors::of(universe);
    let interest = doors.interest(seat, &snapshots, &AddedInterest::default());
    (interest.cells.iter())
        .map(|has| (has.cell, has.eye.at))
        .collect()
}

/// A player in the seat of a pod that is at the port of a station, and what the player's computer
/// has of it.
pub struct InPod {
    pub level: Level,
    pub snapshot: Arc<Snapshot>,
    /// What the host tells about crafts at ports.
    pub told: Arc<[CraftAtPort]>,
    pub pod: SimId,
    /// The character of the player.
    pub player: SimId,
    /// The cell behind the port.
    pub hall: CellId,
}

/// A pod at the port of a station whose area runs.
pub fn at_the_port() -> Result<InPod, String> {
    let (mut trip, station) = Trip::in_a_pod(TEXT)?;
    trip.docks(station)?;
    trip.opens_hall()?;
    let told = told(&mut trip.drive.universe).into();
    Ok(InPod {
        level: trip.drive.level().clone(),
        snapshot: Arc::new(trip.drive.snapshot()?),
        told,
        pod: trip.ship,
        player: trip.drive.player(),
        hall: HALL,
    })
}

/// A pod at the port of a station. The player looks into the hall from the moment on at which the
/// hall runs, and until the player gets out or the pod leaves.
fn into_an_area() -> Result<String, String> {
    let (mut trip, station) = Trip::in_a_pod(TEXT)?;
    let pod = trip.ship;
    trip.docks(station)?;
    let before = told(&mut trip.drive.universe).len();
    trip.opens_hall()?;
    let universe = &mut trip.drive.universe;
    let opening = seen_from(universe, pod)?;
    let (body, eyes) = (body_of(universe, pod)?, sent(universe, PILOT));
    let vehicles = Arc::clone(trip.drive.level.vehicles());
    let (port, out) = port_of(&vehicles, &body, COLLAR)?;
    let collar = (vehicles.vehicle(body.class)).and_then(|pod| pod.dock(COLLAR));
    let half_high = collar.ok_or("the pod has no port")?.half[2];
    let left = body.body.rot.turn([0.0, 1.0, 0.0]);
    let up = body.body.rot.turn([0.0, 0.0, 1.0]);
    let wanted: Vec3 = std::array::from_fn(|axis| {
        let ahead = f64::from(BEHIND_M) * out[axis] + f64::from(LEFT_M) * left[axis];
        (port[axis] + ahead - f64::from(half_high) * up[axis]) as f32
    });
    // Whoever comes out of the port looks along the Y axis of the hall.
    let [x, y] = AIRLOCK_AT;
    let in_hall = [x - LEFT_M, y + BEHIND_M, 0.0];
    let off = length(sub(opening.way.apply_metres(in_hall), wanted));
    let beside = length(sub(middle(&opening), port.map(|metres| metres as f32)));
    let eye = eyes.get(&HALL).map(|eye| length(sub(*eye, [x, y, 0.0])));
    let doors = trip.doors();
    let out = trip.gets_out()?;
    let on_foot = told(&mut trip.drive.universe).len();
    trip.pilot_sits_down()?;
    trip.fly(Command::default(), 0.2)?;
    let back = told(&mut trip.drive.universe).len();
    trip.presses_dock()?;
    trip.fly(Command::default(), 0.2)?;
    let away = told(&mut trip.drive.universe).len();
    check(
        [before, on_foot, back, away] == [0, 0, 1, 0]
            && doors == 0
            && out == HALL
            && opening.cell == HALL
            && off < SAME_M
            && beside < SAME_M
            && eye.is_some_and(|away| away < 1.0),
        format!(
            "the player in the pod sees the hall {off:.4} m from its place, through an opening that is {beside:.4} m away from the port. There are {doors} portals. The people in the hall are sent as seen from {eye:.2?} m away from the airlock. The host tells of {before} pods before the hall runs, of {on_foot} when the player is out, of {back} when the player is back in the seat, and of {away} after the pod has left"
        ),
    )
}

/// A boarding pod that broke into a courier. The rooms of the courier are where the courier is, so
/// the way through the port has to say the same as the frames of the two cells.
fn into_a_ship() -> Result<String, String> {
    let mut raid = Raid::new()?;
    let before = told(&mut raid.drive.universe).len();
    raid.breaks_in()?;
    let pod = raid.pod;
    let universe = &mut raid.drive.universe;
    let opening = seen_from(universe, pod)?;
    let way = frame_xform(universe.frames(), ABOARD, SPACE).ok_or("no way to the rooms")?;
    let mut most = 0.0_f32;
    for place in [[0.0; 3], [3.0, 1.0, -0.5], [-4.0, -1.5, 0.5]] {
        let [seen, is] = [opening.way, way].map(|way| way.apply_metres(place));
        most = most.max(length(sub(seen, is)));
    }
    let is_sent = sent(universe, RAIDER).contains_key(&ABOARD);
    check(
        before == 0 && opening.cell == ABOARD && most < SAME_M && is_sent,
        format!(
            "the player in the pod sees the rooms of the courier at most {most:.4} m from their place, and gets the people in them: {is_sent}. The host told of {before} pods before that"
        ),
    )
}

/// A port that a mod has shut. The player sees nothing through it until the mod opens it.
fn shut_by_a_mod() -> Result<String, String> {
    let text = [TEXT, LOCKED_POD].concat();
    let place = (STATION, [400.0, 0.0, 0.0]);
    let locked = |level: Level| level.with_mods(Some(Arc::new(Locks)));
    let mut trip = Trip::flies_a(POD, catalogs(&text)?, place, locked)?;
    let pod = trip.ship;
    let station = trip.puts_before(pod, (STATION, DOCK_FRONT), (COLLAR, 180.0))?;
    trip.docks(station)?;
    trip.opens_hall()?;
    let mut seen = Vec::new();
    for state in [0, 1, 0] {
        let cell = trip.drive.universe.cell_mut(SPACE).ok_or("no space")?;
        (cell.sim_mut().mod_components_mut()).set(0, pod, vec![state]);
        trip.fly(Command::default(), 0.1)?;
        seen.push(told(&mut trip.drive.universe).len());
    }
    check(
        seen == [1, 0, 1],
        format!(
            "the host tells of {} pods while the port is open, of {} while the mod has shut it, and of {} after that",
            seen[0], seen[1], seen[2]
        ),
    )
}

/// A port that a mod has shut lets nobody out of a pod and nobody into it. The player is told why
/// each time.
fn shut_for_both() -> Result<String, String> {
    let text = [TEXT, LOCKED_POD].concat();
    let place = (STATION, [400.0, 0.0, 0.0]);
    let locked = |level: Level| level.with_mods(Some(Arc::new(Locks)));
    let mut trip = Trip::flies_a(POD, catalogs(&text)?, place, locked)?;
    let pod = trip.ship;
    let station = trip.puts_before(pod, (STATION, DOCK_FRONT), (COLLAR, 180.0))?;
    trip.docks(station)?;
    trip.opens_hall()?;
    let shuts = |trip: &mut Trip, state: u8| -> Result<(), String> {
        let cell = trip.drive.universe.cell_mut(SPACE).ok_or("no space")?;
        (cell.sim_mut().mod_components_mut()).set(0, pod, vec![state]);
        trip.fly(Command::default(), 0.1)?;
        trip.heard.clear();
        Ok(())
    };
    let told = |trip: &mut Trip| std::mem::take(&mut trip.heard);
    shuts(&mut trip, 1)?;
    let stays = (trip.gets_out()?, told(&mut trip));
    trip.is_steered()?;
    shuts(&mut trip, 0)?;
    let out = (trip.gets_out()?, told(&mut trip));
    shuts(&mut trip, 1)?;
    trip.pilot_sits_down()?;
    let waits = (trip.pilot_cell()?, told(&mut trip));
    shuts(&mut trip, 0)?;
    trip.pilot_sits_down()?;
    let back = (trip.pilot_cell()?, told(&mut trip));
    let locked = vec![(PILOT, Notice::PortLocked)];
    check(
        stays == (SPACE, locked.clone())
            && out == (HALL, vec![])
            && waits == (HALL, locked)
            && back == (SPACE, vec![]),
        format!(
            "at the shut port the player in the pod was in {stays:?}, and after the mod opened it in {out:?}. The player in the hall was in {waits:?} at the shut port, and then in {back:?}"
        ),
    )
}

pub fn probes() -> Checks {
    vec![
        (
            "a player in a pod looks into the area behind a port",
            into_an_area(),
        ),
        (
            "a player in a boarding pod looks into the ship",
            into_a_ship(),
        ),
        (
            "nobody looks through a port that a mod has shut",
            shut_by_a_mod(),
        ),
        (
            "nobody gets through a port that a mod has shut",
            shut_for_both(),
        ),
    ]
}
