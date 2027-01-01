//! What the checks in `vehicle_probes::passages` and in other crates begin with.

use crate::TICKS_A_SECOND;
use crate::boarding::stand_at;
use crate::docks::ABOARD;
use crate::docks::FLOOR_M;
use crate::openings::axes;
use crate::openings::middle;
use crate::openings::seen;
use crate::ports::STATION;
use crate::ports::area;
use crate::soles;
use crate::traffic::catalogs;
use crate::travel::GUEST;
use crate::travel::LevelFor;
use crate::travel::PILOT;
use crate::travel::Trip;
use crate::travel::level_for;
use collision::UNIT;
use sim::moves::view_angles;
use sim::{Command, Level, TickInput};
use sim_core::math::{Vec3, dot, length, sub};
use sim_core::universe::RigidXform;
use sim_core::{CellId, SimId};

/// The cell of an area whose airlocks are turned, so that the way through a port turns everybody.
pub const LOUNGE: CellId = CellId(25);

/// How far beside the middle of an opening people go through it, in metres. The opening is 1.6 m
/// wide, and a character is 0.76 m wide.
pub const ASIDE_M: f32 = 0.35;

/// How far a place may be from where it has to be after a crossing, in metres.
pub const OFF_M: f32 = 0.02;

pub fn lounge(space: &Level) -> Level {
    let airlocks = [
        ("wp_airlock", [10.0, 5.0], 35.0),
        ("wp_rear", [40.0, 12.0], -100.0),
    ];
    area(space, "hall", &airlocks)
}

/// A character after a tick.
#[derive(Clone, Copy)]
pub struct Now {
    pub cell: CellId,
    /// Where the soles are, in metres.
    pub at: Vec3,
    /// In metres per second.
    pub speed: Vec3,
    /// In which direction the character looks, in degrees.
    pub looks: f32,
}

/// What a crossing changed, as somebody sees it who looks through the opening.
#[derive(Clone, Copy, Debug)]
pub struct Through {
    /// How far the character came out beside the place where it went in, in metres.
    pub off_m: f32,
    /// How far it was from the middle of the opening to its side, before and after, in metres.
    pub side_m: [f32; 2],
    /// How much its speed changed, in metres per second.
    pub speed: f32,
    /// By how many degrees the direction changed in which it looks.
    pub turned: f32,
}

impl Through {
    pub fn is_smooth(&self) -> bool {
        self.off_m < OFF_M && (self.side_m[0] - self.side_m[1]).abs() < OFF_M && self.goes_on()
    }

    /// Whether the character walks and looks in the same direction as before.
    pub fn goes_on(&self) -> bool {
        self.speed < 0.2 && self.turned.abs() < 0.1
    }
}

pub fn degrees(short: i16) -> f32 {
    f32::from(short) * 360.0 / 65_536.0
}

/// `degrees` between -180 and 180.
pub fn around(degrees: f32) -> f32 {
    (degrees + 180.0).rem_euclid(360.0) - 180.0
}

pub fn heading(way: RigidXform, looks: f32) -> f32 {
    let (sin, cos) = collision::trig::sin_cos_deg(looks);
    let [x, y, _] = way.turn([cos, sin, 0.0]);
    sim::math::atan2_deg(y, x)
}

impl Trip {
    /// A courier at the front port of the station, with the area behind it.
    pub fn at_lounge(text: &str) -> Result<(Self, SimId), String> {
        Self::at_lounge_with(text, level_for)
    }

    /// The same with the levels that `levels` says.
    pub fn at_lounge_with(text: &str, levels: LevelFor) -> Result<(Self, SimId), String> {
        let away = [400.0, 0.0, 0.0];
        let (drive, universe, ship) = Self::begin_in_traffic(catalogs(text)?, away, |level| level)?;
        let mut trip = Self::with_levels(drive, universe, (ship, STATION), (true, levels))?;
        trip.stood = None;
        let (mut trip, station) = trip.beside_station()?;
        trip.docks(station)?;
        trip.opens(LOUNGE)?;
        Ok((trip, station))
    }

    /// The second player. `command` is what they do now.
    pub fn guest_as(&mut self, command: Command) -> Result<Now, String> {
        let universe = &mut self.drive.universe;
        let cell = (universe.seat_cell(GUEST)).ok_or("the second player is in no cell")?;
        let world = universe.cell_mut(cell).ok_or("no cell")?;
        let state = world.snapshot().body(GUEST).and_then(|body| body.player);
        let state = state.ok_or("the second player has no body")?;
        Ok(Now {
            cell,
            at: soles(&state),
            speed: state.velocity.map(|units| units * UNIT),
            looks: degrees(command.angles[1].wrapping_add(state.view_offset[1])),
        })
    }

    /// Puts the second player on the way to the opening from `cell` to `other`: `back` metres in
    /// front of it and `aside` metres to its side. The answer is the direction to the opening.
    pub fn puts_before_opening(
        &mut self,
        (cell, other): (CellId, CellId),
        [back, aside]: [f32; 2],
    ) -> Result<f32, String> {
        let opening = seen(&self.drive.universe, cell);
        let opening = opening.into_iter().find(|one| one.cell == other);
        let opening = opening.ok_or("there is no opening")?;
        let [x, y, _] = opening.at.apply_metres([-back, aside, 0.0]);
        let floor = if cell == LOUNGE { 0.0 } else { FLOOR_M };
        stand_at(&mut self.drive, GUEST, (cell, [x, y, floor]))?;
        let [out_x, out_y, _] = axes(&opening)[0];
        Ok(sim::math::atan2_deg(out_y, out_x))
    }

    /// The second player holds the same keys and does not turn the mouse, until they are in
    /// another cell and for half a second after that. `between` runs after each tick.
    pub fn goes_straight(
        &mut self,
        looks: f32,
        between: &mut dyn FnMut(&mut Self) -> Result<(), String>,
    ) -> Result<Through, String> {
        let offset = {
            let now = self.guest_as(Command::default())?;
            (now.looks / 360.0 * 65_536.0).round() as i32 as i16
        };
        let mut angles = view_angles(0.0, looks);
        angles[1] = angles[1].wrapping_sub(offset);
        let command = Command {
            angles,
            forward: 127,
            ..Command::default()
        };
        let mut input = TickInput::default();
        input.insert(PILOT, Command::default());
        input.insert(GUEST, command);
        let mut before = self.guest_as(command)?;
        let mut through = None;
        for _ in 0..4 * TICKS_A_SECOND {
            self.tick(&input)?;
            between(self)?;
            let now = self.guest_as(command)?;
            if now.cell != before.cell {
                through = Some(self.compares(before, now)?);
                break;
            }
            before = now;
        }
        let through = through.ok_or_else(|| {
            format!(
                "the second player stops at {:.2?} in {:?}. {}",
                before.at,
                before.cell,
                self.around_guest()
            )
        })?;
        for _ in 0..TICKS_A_SECOND / 2 {
            self.tick(&input)?;
            between(self)?;
        }
        Ok(through)
    }

    /// Compares the character before and after the tick in which it went through an opening.
    pub fn compares(&self, before: Now, after: Now) -> Result<Through, String> {
        let openings = seen(&self.drive.universe, after.cell);
        let here = openings.into_iter().find(|one| one.cell == before.cell);
        let here = here.ok_or("the opening is gone")?;
        // One tick later the character would be a little further on its way.
        let tick_s = 1.0 / TICKS_A_SECOND as f32;
        let went = std::array::from_fn(|axis| before.at[axis] + before.speed[axis] * tick_s);
        let expected = here.way.apply_metres(went);
        let side = axes(&here)[1];
        let aside = |at: Vec3| dot(sub(at, middle(&here)), side);
        Ok(Through {
            off_m: length(sub(after.at, expected)),
            side_m: [aside(here.way.apply_metres(before.at)), aside(after.at)],
            speed: length(sub(after.speed, here.way.turn(before.speed))),
            turned: around(after.looks - heading(here.way, before.looks)),
        })
    }

    /// The second player walks into the area at one side of the opening, and back at the other
    /// side of it.
    pub fn goes_there_and_back(
        &mut self,
        between: &mut dyn FnMut(&mut Self) -> Result<(), String>,
    ) -> Result<[Through; 2], String> {
        let out = self.puts_before_opening((ABOARD, LOUNGE), [1.5, ASIDE_M])?;
        let there = self.goes_straight(out, between)?;
        let out = self.puts_before_opening((LOUNGE, ABOARD), [1.5, ASIDE_M])?;
        let back = self.goes_straight(out, between)?;
        Ok([there, back])
    }
}
