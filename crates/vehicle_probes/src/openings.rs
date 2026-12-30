//! Checks of the openings through which a player looks into another cell.
//!
//! The game draws the other cell behind a doorway from these numbers alone. So both players at one
//! doorway have to see the same opening, one from each side.

use collision::UNIT;
use sim::probe::{Checks, check};
use sim::{Opening, Universe, opening, shut_opening};
use sim_core::CellId;
use sim_core::math::{Vec3, length, sub};

use crate::docks::{ABOARD, FLOOR_M, INSIDE, Voyage};
use crate::ports::{AIRLOCK_AT, HALL};
use crate::ramps::field;
use crate::travel::Trip;

/// How far two places of the same point may be apart, in metres.
const SAME_M: f32 = 0.002;

/// The openings that somebody in `cell` sees.
pub(crate) fn seen(universe: &Universe, cell: CellId) -> Vec<Opening> {
    let frames = universe.frames();
    (universe.portals().iter())
        .filter_map(|portal| opening(portal, frames, cell))
        .collect()
}

/// The directions of an opening: through it, to its side and up.
pub(crate) fn axes(opening: &Opening) -> [Vec3; 3] {
    [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]].map(|axis| opening.at.turn(axis))
}

/// The middle of an opening, in metres.
pub(crate) fn middle(opening: &Opening) -> Vec3 {
    opening.at.apply_metres([0.0; 3])
}

fn apart(a: Vec3, b: Vec3) -> f32 {
    length(sub(a, b))
}

/// How far the openings of `universe` are apart when they are seen from their two sides. The first
/// number is the most between the middles in metres, and the second one is the most between the
/// directions. Each opening has to be seen from both sides.
fn both_sides(universe: &Universe) -> Result<(usize, [f32; 2]), String> {
    let mut most = [0.0_f32; 2];
    let mut pairs = 0;
    for cell in universe.active_cell_ids() {
        for here in seen(universe, cell) {
            let there = (seen(universe, here.cell).into_iter())
                .find(|there| there.portal == here.portal && there.cell == cell)
                .ok_or_else(|| format!("{:#x} is open to one side only", here.portal))?;
            if here.half != there.half || here.half.iter().any(|half| *half <= 0.1) {
                return Err(format!(
                    "the sizes are {:?} and {:?}",
                    here.half, there.half
                ));
            }
            let [through, side, up] = axes(&here);
            let [back, other_side, other_up] = axes(&there).map(|axis| here.way.turn(axis));
            let turned = |axis: Vec3| axis.map(|part| -part);
            let off = here.way.apply_metres(middle(&there));
            most[0] = most[0].max(apart(off, middle(&here)));
            for (axis, other) in [
                (through, turned(back)),
                (side, turned(other_side)),
                (up, other_up),
            ] {
                most[1] = most[1].max(apart(axis, other));
            }
            pairs += 1;
        }
    }
    Ok((pairs, most))
}

/// The two sides of `universe` fit together, and there are `wanted` sides in all.
fn fits(universe: &Universe, wanted: usize) -> Result<(bool, String), String> {
    let (sides, [middles, directions]) = both_sides(universe)?;
    Ok((
        sides == wanted && middles < SAME_M && directions < SAME_M,
        format!(
            "{sides} sides, at most {middles:.4} m between the two middles and {directions:.4} between the directions"
        ),
    ))
}

/// Two ships at each other, a ship at the port of a hall, and a ship on its ramp and its stairs.
fn from_both_sides() -> Result<String, String> {
    let mut docked = Voyage::new(crate::docks::GAP_M, 0.0)?.with_insides()?;
    let apart = seen(&docked.drive.universe, ABOARD).len();
    docked.dock()?;
    let ships = fits(&docked.drive.universe, 2)?;
    let (mut trip, station) = Trip::at_station_with(crate::traffic::catalogs(crate::ports::TEXT)?)?;
    trip.docks(station)?;
    let closed = seen(&trip.drive.universe, ABOARD).len();
    trip.opens_hall()?;
    let hall = fits(&trip.drive.universe, 2)?;
    let landed = fits(&Trip::landed(field()?)?.drive.universe, 4)?;
    let all = [&ships, &hall, &landed];
    check(
        [apart, closed] == [0, 0] && all.iter().all(|(is_right, _)| *is_right),
        format!(
            "{apart} openings before the ships have docked and {closed} before the hall runs. Two ships: {}. A hall: {}. A ramp and stairs: {}",
            ships.1, hall.1, landed.1
        ),
    )
}

/// Where the opening of a port is in the hall and in the ship. The floors on both sides are at the
/// same height.
fn where_the_port_is() -> Result<String, String> {
    let (mut trip, station) = Trip::at_station_with(crate::traffic::catalogs(crate::ports::TEXT)?)?;
    trip.docks(station)?;
    trip.opens_hall()?;
    let universe = &trip.drive.universe;
    let [hall, ship] = [HALL, ABOARD].map(|cell| seen(universe, cell).first().copied());
    let (hall, ship) = (
        hall.ok_or("no opening in the hall")?,
        ship.ok_or("none in the ship")?,
    );
    let [x, y] = AIRLOCK_AT;
    let (at, in_ship) = (middle(&hall), middle(&ship));
    // People come out of the airlock along the Y axis, so the way into the ship is the other one.
    let looks = apart(axes(&hall)[0], [0.0, -1.0, 0.0]);
    let beside = (at[0] - x).hypot(at[1] - y);
    let floor = hall.way.apply_metres([in_ship[0], in_ship[1], FLOOR_M]);
    let step = (floor[2]).abs();
    let is_known = [hall.cell, ship.cell] == [ABOARD, HALL];
    check(
        is_known
            && looks < SAME_M
            && beside < SAME_M
            && step < SAME_M
            && hall.half[1] < at[2] + 0.01,
        format!(
            "the opening in the hall is at {at:.3?} and looks into the ship: {}. It is {beside:.4} m beside the airlock. The floor of the ship is {step:.4} m away from that of the hall. The opening is {:.2} m wide and {:.2} m high",
            looks < SAME_M,
            2.0 * hall.half[0],
            2.0 * hall.half[1]
        ),
    )
}

/// The opening of two ships is where their portal is, also while the station turns.
fn along_with_a_ship() -> Result<String, String> {
    let mut docked = Voyage::new(crate::docks::GAP_M, 0.0)?.with_insides()?;
    docked.dock()?;
    let mut most = 0.0_f32;
    for _ in 0..5 {
        for _ in 0..60 {
            docked.drive.step(sim::Command::default(), None);
        }
        let universe = &docked.drive.universe;
        for cell in [ABOARD, INSIDE] {
            let opening = *seen(universe, cell).first().ok_or("the doorway is gone")?;
            let portal = (universe.portals().iter()).find(|one| one.spec.id == opening.portal);
            let near = portal.and_then(|portal| {
                portal.nearest(cell, middle(&opening).map(|metres| metres / UNIT))
            });
            let near = near.ok_or("no portal")?.map(|units| units * UNIT);
            most = most.max(apart(near, middle(&opening)));
        }
    }
    // The box of the portal begins 10 cm behind the opening.
    check(
        most < 0.11,
        format!("the opening is at most {most:.3} m away from the box behind it"),
    )
}

/// An opening whose door is shut is in the other list, at the same place.
fn with_a_shut_door() -> Result<String, String> {
    let mut docked = Voyage::new(crate::docks::GAP_M, 0.0)?.with_insides()?;
    docked.dock()?;
    let universe = &docked.drive.universe;
    let (portals, frames) = (universe.portals(), universe.frames());
    let open = portals.first().ok_or("there is no doorway")?;
    let mut shut = open.clone();
    shut.spec.open = false;
    let of = |portal| {
        [ABOARD, INSIDE].map(|cell| {
            (
                opening(portal, frames, cell),
                shut_opening(portal, frames, cell),
            )
        })
    };
    let (open, shut) = (of(open), of(&shut));
    let is_right = (open.iter().zip(&shut)).all(|(open, shut)| {
        open.0.is_some() && open.1.is_none() && shut.0.is_none() && shut.1 == open.0
    });
    let places = |lists: &[(Option<Opening>, Option<Opening>); 2]| {
        lists.map(|(seen, heard)| [seen, heard].map(|one| one.map(|one| middle(&one))))
    };
    check(
        is_right,
        format!(
            "the open doorway is at {:.2?} in the two lists from both sides, and the shut one is at {:.2?}",
            places(&open),
            places(&shut)
        ),
    )
}

pub fn probes() -> Checks {
    vec![
        (
            "both players at a doorway see the same opening",
            from_both_sides(),
        ),
        ("the opening of a port in an area", where_the_port_is()),
        (
            "the opening between two ships that turn",
            along_with_a_ship(),
        ),
        ("a doorway whose door is shut", with_a_shut_door()),
    ]
}
