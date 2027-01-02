//! What the checks in `vehicle_probes::boarding` and in other crates begin with.

use crate::Drive;
use crate::docks::ABOARD;
use crate::docks::FLOOR_M;
use collision::UNIT;
use sim::Seat;
use sim_core::CellId;

/// Puts the character of `seat` on the deck of the ship.
pub fn stand_in(drive: &mut Drive, seat: Seat, place: [f32; 2]) -> Result<(), String> {
    stand_at(drive, seat, (ABOARD, [place[0], place[1], FLOOR_M]))
}

/// Puts a player into the cell `to`, with the soles at `place`, in metres.
pub fn stand_at(
    drive: &mut Drive,
    seat: Seat,
    (to, place): (CellId, [f32; 3]),
) -> Result<(), String> {
    let universe = &mut drive.universe;
    let from = universe.seat_cell(seat).ok_or("a player is in no cell")?;
    let body = (universe.cell_mut(from)).and_then(|cell| Some(cell.snapshot().body(seat)?.id));
    let body = body.ok_or("a player is gone")?;
    if from != to && !universe.rehome_entity(body, from, to) {
        return Err(format!("{seat:?} does not get into {to:?}"));
    }
    let mut origin = place.map(|metres| metres / UNIT);
    origin[2] -= sim::motion::SOLE_Z;
    let cell = universe.cell_mut(to).ok_or("the cell does not run")?;
    let is_there = cell.sim_mut().put_character(body, origin);
    (is_there.then_some(())).ok_or(format!("{seat:?} is not in {to:?}"))
}
