//! Checks of the ramps between the inside of a ship and the ground that it stands on.
//!
//! The courier has a door on its left side that leads to the foot of its ramp. In these
//! checks it also has stairs on its right side, and the stairs are a part of its inside.

use std::sync::Arc;

use collision::Solid;
use sim::action::{Goal, TravelOrder};
use sim::math::atan2_deg;
use sim::moves::view_angles;
use sim::probe::{Checks, check};
use sim::{Command, Level, Seat, TickInput, TravelStep, UniverseRecording};
use sim_core::CellId;
use sim_core::universe::CellFrame;
use sim_world::craft::Contact;
use sim_world::motion::MotionState;

use crate::docks::{ABOARD, level_of};
use crate::guns::put_as;
use crate::travel::{GUEST, PILOT, Trip, catalogs_with, id, level_for};
use crate::{CELL as FIELD, COURIER, Drive, TICKS_A_SECOND, ground, soles};

/// The stairs of the courier.
pub(crate) const STAIRS: &str = r#"
schema = 1
record = "kjk.vehicles:vehicle/courier"

[fields.hardpoints.stairs]
order = 14
kinds = ["ramp"]
at = [1.0, -5.4, -0.9]
turn_deg = [-90.0, 0.0, 0.0]
"#;

/// Where the ship stands in the area.
const SHIP_AT: [f32; 2] = [20.0, 0.0];

/// In front of the door and of the stairs, in the ship.
pub(crate) const AT_DOOR: [f32; 2] = [3.0, 0.5];
const AT_STAIRS: [f32; 2] = [1.0, -1.0];

/// Behind the doorways, for somebody who walks out of the ship.
pub(crate) const THROUGH_DOOR: [f32; 2] = [3.0, 4.0];
const DOWN_STAIRS: [f32; 2] = [1.0, -6.0];

/// Where somebody waits outside, in front of the ramp and of the stairs.
const BESIDE_RAMP: [f32; 2] = [23.0, 9.0];
const BESIDE_STAIRS: [f32; 2] = [21.0, -9.0];

/// The way around the nose of the ship.
const AROUND: [[f32; 2]; 2] = [[33.0, 9.0], [33.0, -9.0]];

/// How deep the floor of the ship is under its middle, and the ground, in metres.
const FLOOR_M: f32 = -1.0;
const GROUND_M: f32 = -2.15;

const SITE: &str = "probe.lane:site/field";

/// Where the second player is: the cell, and the soles in metres.
pub(crate) type Place = (CellId, [f32; 3]);

impl Trip {
    /// Two players in a ship that floats a little above the ground until its pilot sets it
    /// down. The second player may walk about.
    pub(crate) fn landed(area: Level) -> Result<Self, String> {
        let mut trip = Self::in_level(area)?;
        trip.stood = None;
        let floating = trip.ramps();
        let down = Command {
            up: -127,
            ..Command::default()
        };
        trip.fly(down, 1.5)?;
        trip.fly(Command::default(), 0.5)?;
        match (floating, trip.ramps()) {
            (0, 2) => Ok(trip),
            other => Err(format!(
                "{other:?} ramps before and after the ship was set down"
            )),
        }
    }

    fn now(&mut self, seat: Seat) -> Result<(CellId, MotionState), String> {
        let universe = &mut self.drive.universe;
        let home = (universe.seat_cell(seat)).ok_or("the player is in no cell")?;
        let cell = universe.cell_mut(home).ok_or("no cell")?;
        let state = cell.snapshot().body(seat).and_then(|body| body.player);
        Ok((home, state.ok_or("the player has no body")?))
    }

    pub(crate) fn guest_place(&mut self) -> Result<Place, String> {
        let (cell, state) = self.now(GUEST)?;
        Ok((cell, soles(&state)))
    }

    /// The second player walks to `goal` in their cell, or until they are in another one.
    pub(crate) fn walks(&mut self, goal: [f32; 2]) -> Result<Place, String> {
        self.walks_as(GUEST, goal)
    }

    /// The same for the player in `seat`.
    pub(crate) fn walks_as(&mut self, seat: Seat, goal: [f32; 2]) -> Result<Place, String> {
        let (start, _) = self.now(seat)?;
        for _ in 0..60 * TICKS_A_SECOND {
            let (cell, state) = self.now(seat)?;
            let at = soles(&state);
            let way = [goal[0] - at[0], goal[1] - at[1]];
            if cell != start || way[0].hypot(way[1]) < 0.2 {
                return Ok((cell, at));
            }
            let mut angles = view_angles(0.0, atan2_deg(way[1], way[0]));
            angles[1] = angles[1].wrapping_sub(state.view_offset[1]);
            let mut input = TickInput::default();
            input.insert(PILOT, Command::default());
            let forward = 127;
            input.insert(
                seat,
                Command {
                    angles,
                    forward,
                    ..Command::default()
                },
            );
            self.tick(&input)?;
        }
        let (cell, state) = self.now(seat)?;
        Err(format!(
            "the player in the seat {} stops at {:.2?} in {cell:?} and not at {goal:?}. {}",
            seat.0,
            soles(&state),
            self.around(seat)
        ))
    }

    /// What decides where the second player can go: the seat, the cells that run and what each of
    /// them follows, the ways out of the player's cell, and the areas that the universe asks for.
    pub(crate) fn around_guest(&mut self) -> String {
        self.around(GUEST)
    }

    fn around(&mut self, who: Seat) -> String {
        let told = self.drive.notices();
        let Ok((home, state)) = self.now(who) else {
            return "The player is in no cell".into();
        };
        let universe = &mut self.drive.universe;
        let body = (universe.cell_mut(home)).and_then(|cell| Some(cell.snapshot().body(who)?.id));
        let seat = body.and_then(|body| universe.craft(body)?.attached);
        let cells: Vec<String> = (universe.active_cell_ids().into_iter())
            .map(|id| {
                let name = universe.cell(id).map(|cell| cell.sim().level().name());
                let frame = universe.frames().get(&id);
                let follows = frame.map(|frame| (frame.kind, frame.parent, frame.motion));
                format!("{} {name:?} {follows:?}", id.0)
            })
            .collect();
        let ways: Vec<String> = (universe.portals().iter())
            .filter(|portal| portal.joins(home))
            .map(|portal| {
                let units = portal.middle(home).unwrap_or([f32::NAN; 3]);
                // Whoever stands in a way and is still here found no room on the other side.
                let stands_in = portal.crossing_target(home, state.origin).is_some();
                format!(
                    "{:#x} to {:?} at {:.2?}, open: {}, the player stands in it: {stands_in}",
                    portal.spec.id,
                    portal.other_side(home),
                    units.map(|part| part * collision::UNIT),
                    portal.spec.open
                )
            })
            .collect();
        format!(
            "The seat: {seat:?}. The cells: {cells:?}. The ways out: {ways:?}. Wanted: {:?} and {} sites. The players were told {told:?}",
            universe.wanted_modules(),
            universe.wanted_sites().len(),
        )
    }

    /// The same over all of `goals`.
    pub(crate) fn walks_over(&mut self, goals: &[[f32; 2]]) -> Result<Place, String> {
        for goal in goals {
            self.walks(*goal)?;
        }
        self.guest_place()
    }

    fn ramps(&self) -> usize {
        self.drive.universe.portals().len()
    }

    /// The second player walks down the ramp, up the stairs, down the stairs and up the
    /// ramp. The answer is where they come out each time.
    fn goes_round(
        &mut self,
        between: impl Fn(&mut Self) -> Result<(), String>,
    ) -> Result<[Place; 4], String> {
        let [front, back] = AROUND;
        self.walks(AT_DOOR)?;
        let down_ramp = self.walks(THROUGH_DOOR)?;
        between(self)?;
        self.walks_over(&[BESIDE_RAMP, front, back, BESIDE_STAIRS])?;
        between(self)?;
        let up_stairs = self.walks([BESIDE_STAIRS[0], -4.5])?;
        between(self)?;
        self.walks_over(&[AT_STAIRS, AT_DOOR, AT_STAIRS])?;
        let down_stairs = self.walks(DOWN_STAIRS)?;
        between(self)?;
        self.walks_over(&[BESIDE_STAIRS, back, front, BESIDE_RAMP])?;
        let up_ramp = self.walks([BESIDE_RAMP[0], 3.5])?;
        between(self)?;
        self.walks([1.0, 0.0])?;
        Ok([down_ramp, up_stairs, down_stairs, up_ramp])
    }
}

pub(crate) fn field() -> Result<Level, String> {
    Trip::area("field", ground())
}

/// Whether two places are the same to within 60 cm. The players walk with some speed, and the
/// steps of the stairs are 60 cm long.
pub(crate) fn is_at((cell, at): Place, wanted: Place) -> bool {
    let off: [f32; 3] = std::array::from_fn(|axis| at[axis] - wanted.1[axis]);
    cell == wanted.0 && crate::length(off) < 0.6
}

/// Over the ramp and the stairs of a ship that has landed, in both directions.
fn out_and_in() -> Result<String, String> {
    let mut trip = Trip::landed(field()?)?;
    let ramps = trip.ramps();
    let found = trip.goes_round(|_| Ok(()))?;
    trip.is_steered()?;
    let [x, y] = SHIP_AT;
    let wanted = [
        (FIELD, [x + 3.0, y + 4.3, 0.0]),
        (ABOARD, [1.0, -5.3, GROUND_M]),
        (FIELD, [x + 1.0, y - 5.5, 0.0]),
        (ABOARD, [3.0, 2.9, FLOOR_M]),
    ];
    let end = trip.guest_place()?;
    let right = (found.iter().zip(wanted)).all(|(found, wanted)| is_at(*found, wanted));
    check(
        ramps == 2 && right && end.0 == ABOARD,
        format!(
            "{ramps} ramps are down. The second player came out at {}, and stands at {:.2?} in the end",
            found
                .map(|(cell, at)| format!("{at:.2?} in {}", cell.0))
                .join(", at "),
            end.1
        ),
    )
}

/// The ramp is up as soon as the ship gets ready to leave. Who is outside stays there and
/// gets in again when the ship has come back.
fn left_behind() -> Result<String, String> {
    let mut trip = Trip::landed(field()?)?;
    trip.walks(AT_DOOR)?;
    trip.walks(THROUGH_DOOR)?;
    trip.goes(Goal::Launch)?;
    trip.fly(Command::default(), 0.5)?;
    let ready = trip.ramps();
    // It is up, so nobody gets in.
    let shut_out = trip.walks_over(&[BESIDE_RAMP]).is_ok() && trip.walks([23.0, 3.6])?.0 == FIELD;
    trip.order(TravelOrder::Stop)?;
    trip.fly(Command::default(), 0.5)?;
    let stopped = trip.ramps();
    let (back_in, _) = trip.guest_place()?;
    if back_in == ABOARD {
        trip.walks(AT_DOOR)?;
        trip.walks(THROUGH_DOOR)?;
    }
    trip.walks(BESIDE_RAMP)?;
    trip.goes(Goal::Launch)?;
    trip.until_told(12.0, TravelStep::Risen(id(crate::travel::DANTOOINE)))?;
    let away = trip.ramps();
    let (alone, _) = trip.guest_place()?;
    trip.goes(Goal::Land(id(SITE)))?;
    trip.until_told(15.0, TravelStep::Landed(id(SITE)))?;
    trip.fly(Command::default(), 2.0)?;
    let landed = trip.ramps();
    // To the foot of the ramp at the landing place, which is at -60, -60.
    let (home, at) = trip.walks_over(&[[-40.0, -40.0], [-57.0, -51.0], [-57.0, -56.6]])?;
    trip.is_steered()?;
    check(
        [ready, stopped, away, landed] == [0, 2, 0, 2]
            && shut_out
            && back_in == ABOARD
            && alone == FIELD
            && home == ABOARD,
        format!(
            "{ready} ramps are down while the ship gets ready, {stopped} after the order was taken back, {away} in space and {landed} after the landing. Nobody got in over a ramp that is up: {shut_out}. The second player got in when it came down again: {}. They stayed in the area when the ship left: {}, and then got in at {at:.2?}: {}",
            back_in == ABOARD,
            alone == FIELD,
            home == ABOARD
        ),
    )
}

/// Another ship stands in front of the ramp, or the ground there is higher than it should be.
fn no_room() -> Result<String, String> {
    let mut blocked = Trip::landed(field()?)?;
    put_as(
        &mut blocked.drive,
        COURIER,
        [23.0, 13.5, 2.2],
        (-90.0, [0.0; 3]),
        |_| {},
    )?;
    blocked.fly(Command::default(), 0.5)?;
    blocked.walks(AT_DOOR)?;
    let (stays, at) = blocked.walks([3.0, 3.9])?;

    let terrace = Solid::level([22.0, 3.6, 0.0], [27.0, 9.0, 0.7]);
    let mut high = Trip::landed(Trip::area("terrace", ground().with(terrace))?)?;
    high.walks(AT_DOOR)?;
    let (out, on) = high.walks(THROUGH_DOOR)?;
    let (back, inside) = high.walks([23.0, 3.7])?;
    check(
        stays == ABOARD
            && out == FIELD
            && (on[2] - 0.7).abs() < 0.05
            && back == ABOARD
            && (inside[2] - FLOOR_M).abs() < 0.05,
        format!(
            "with a ship in front of the ramp the second player stays inside at {at:.2?}: {}. On higher ground they come out at {on:.2?} and go back in to {inside:.2?}",
            stays == ABOARD
        ),
    )
}

/// A ship comes down on uneven ground. A flat rock is under its middle, so its hull stands on the
/// rock and is 30 cm above the rest of the ground. The ramp comes down there too, and people walk
/// out and back in.
fn on_a_rock() -> Result<String, String> {
    let [x, y] = SHIP_AT;
    let rock = Solid::level([x - 1.0, y - 1.0, 0.0], [x + 1.0, y + 1.0, 0.3]);
    let mut trip = Trip::landed(Trip::area("rock", ground().with(rock))?)?;
    trip.walks(AT_DOOR)?;
    let (out, on) = trip.walks(THROUGH_DOOR)?;
    trip.walks(BESIDE_RAMP)?;
    let (back, inside) = trip.walks([BESIDE_RAMP[0], 3.5])?;
    check(
        out == FIELD && on[2].abs() < 0.05 && back == ABOARD,
        format!(
            "the second player comes out at {on:.2?} in {} and goes back in to {inside:.2?} in {}",
            out.0, back.0
        ),
    )
}

/// Whether the ship `vehicle` stands on the ground of `level` half a second after its middle was at
/// `at`, looking along `facing_deg`. Only such a ship lets down its ramp.
pub fn stands(
    level: &Level,
    vehicle: &str,
    (at, facing_deg): ([f32; 3], f32),
) -> Result<bool, String> {
    let mut drive = Drive::among_cells(1, level.clone(), CellFrame::root(FIELD), 1)?;
    let ship = put_as(&mut drive, vehicle, at, (facing_deg, [0.0; 3]), |_| {})?;
    drive.run(Command::default(), 0.5);
    let craft = drive.universe.craft(ship).and_then(|craft| craft.body);
    Ok(craft.ok_or("the ship is gone")?.contact == Contact::Ground)
}

/// The same walk is the same after loads, with the cells in the other order, and in a
/// recording.
fn repeats() -> Result<String, String> {
    let mut plain = Trip::landed(field()?)?;
    plain.recording = Some(UniverseRecording::start(&mut plain.drive.universe));
    plain.goes_round(|_| Ok(()))?;
    let mut saved = Trip::landed(field()?)?;
    saved.goes_round(Trip::reload)?;
    let mut turned = Trip::landed(field()?)?;
    turned.backwards = true;
    turned.goes_round(|_| Ok(()))?;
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
            "equal after loads {loaded}, with the cells in the other order {backwards}, in a recording of {} ticks {} {why}",
            recording.ticks.len(),
            replayed.is_ok()
        ),
    )
}

/// A courier that is removed when its pilot loses the connection.
const SHORT_STAY: &str = r#"
schema = 1
record = "kjk.vehicles:vehicle/courier"
[fields]
on_disconnect = "despawn"
despawn_after_s = 2
"#;

/// The pilot of a landed ship loses the connection while the second player is inside. The ship
/// stays, and the second player can walk out of it.
fn stays_for_people() -> Result<String, String> {
    let own = [
        ("sites.rec.toml", crate::landing::SITES),
        ("stairs.rec.toml", STAIRS),
        ("short_stay.rec.toml", SHORT_STAY),
    ];
    let (vehicles, universe) = catalogs_with("probe.lane", &own)?;
    let area = level_of("field", ground(), &Arc::new(vehicles));
    let mut trip = Trip::landed(area.with_universe(Arc::new(universe)))?;
    let mut input = TickInput::default();
    input.insert(GUEST, Command::default());
    for _ in 0..4 * TICKS_A_SECOND {
        trip.tick(&input)?;
    }
    let craft = trip.drive.universe.craft(trip.ship);
    let is_there = craft.is_some_and(|craft| craft.body.is_some());
    let inside = trip.guest_place()?.0;
    trip.walks(AT_DOOR)?;
    let (outside, _) = trip.walks(THROUGH_DOOR)?;
    check(
        is_there && inside == ABOARD && outside == FIELD,
        format!(
            "4 s after the pilot was gone the ship was there: {is_there}. The second player walked from the cell {} into the cell {}",
            inside.0, outside.0
        ),
    )
}

pub fn probes() -> Checks {
    vec![
        ("people walk out of a landed ship and back in", out_and_in()),
        (
            "a ship leaves somebody behind and comes back",
            left_behind(),
        ),
        ("a ramp without room at its foot", no_room()),
        ("the ramp of a ship on uneven ground", on_a_rock()),
        ("a ship whose pilot is gone", stays_for_people()),
        (
            "a walk over ramps that is saved, turned round and replayed",
            repeats(),
        ),
    ]
}
