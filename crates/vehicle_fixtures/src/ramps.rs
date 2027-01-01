//! What the checks in `vehicle_probes::ramps` and in other crates begin with.

use crate::CELL as FIELD;
use crate::Drive;
use crate::TICKS_A_SECOND;
use crate::guns::put_as;
use crate::soles;
use crate::travel::GUEST;
use crate::travel::PILOT;
use crate::travel::Trip;
use sim::math::atan2_deg;
use sim::moves::view_angles;
use sim::{Command, Level, Seat, TickInput};
use sim_core::CellId;
use sim_core::universe::CellFrame;
use sim_world::craft::Contact;
use sim_world::motion::MotionState;

/// The stairs of the courier.
pub const STAIRS: &str = r#"
schema = 1
record = "kjk.vehicles:vehicle/courier"

[fields.hardpoints.stairs]
order = 14
kinds = ["ramp"]
at = [1.0, -5.4, -0.9]
turn_deg = [-90.0, 0.0, 0.0]
"#;

/// In front of the door and of the stairs, in the ship.
pub const AT_DOOR: [f32; 2] = [3.0, 0.5];

pub const AT_STAIRS: [f32; 2] = [1.0, -1.0];

/// Behind the doorways, for somebody who walks out of the ship.
pub const THROUGH_DOOR: [f32; 2] = [3.0, 4.0];

pub const DOWN_STAIRS: [f32; 2] = [1.0, -6.0];

/// Where somebody waits outside, in front of the ramp and of the stairs.
pub const BESIDE_RAMP: [f32; 2] = [23.0, 9.0];

pub const BESIDE_STAIRS: [f32; 2] = [21.0, -9.0];

/// The way around the nose of the ship.
pub const AROUND: [[f32; 2]; 2] = [[33.0, 9.0], [33.0, -9.0]];

/// Where the second player is: the cell, and the soles in metres.
pub type Place = (CellId, [f32; 3]);

impl Trip {
    /// Two players in a ship that floats a little above the ground until its pilot sets it
    /// down. The second player may walk about.
    pub fn landed(area: Level) -> Result<Self, String> {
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

    pub fn now(&mut self, seat: Seat) -> Result<(CellId, MotionState), String> {
        let universe = &mut self.drive.universe;
        let home = (universe.seat_cell(seat)).ok_or("the player is in no cell")?;
        let cell = universe.cell_mut(home).ok_or("no cell")?;
        let state = cell.snapshot().body(seat).and_then(|body| body.player);
        Ok((home, state.ok_or("the player has no body")?))
    }

    pub fn guest_place(&mut self) -> Result<Place, String> {
        let (cell, state) = self.now(GUEST)?;
        Ok((cell, soles(&state)))
    }

    /// The second player walks to `goal` in their cell, or until they are in another one.
    pub fn walks(&mut self, goal: [f32; 2]) -> Result<Place, String> {
        self.walks_as(GUEST, goal)
    }

    /// The same for the player in `seat`.
    pub fn walks_as(&mut self, seat: Seat, goal: [f32; 2]) -> Result<Place, String> {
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
    pub fn around_guest(&mut self) -> String {
        self.around(GUEST)
    }

    pub fn around(&mut self, who: Seat) -> String {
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
    pub fn walks_over(&mut self, goals: &[[f32; 2]]) -> Result<Place, String> {
        for goal in goals {
            self.walks(*goal)?;
        }
        self.guest_place()
    }

    pub fn ramps(&self) -> usize {
        self.drive.universe.portals().len()
    }

    /// The second player walks down the ramp, up the stairs, down the stairs and up the
    /// ramp. The answer is where they come out each time.
    pub fn goes_round(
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
