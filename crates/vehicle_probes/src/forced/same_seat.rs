//! Checks of seats that two people want in the same tick, and of somebody in space who has lost
//! the seat.
//!
//! The owner and the mate are aboard of a courier that flies in open space. Its inside is a cell of
//! its own, so whoever sits down goes from there into the cell in which the ship flies. Nobody may
//! be left in that cell without a seat, because the ship flies away.

use sim::action::{Action, HostOrder};
use sim::probe::{Checks, check};
use sim::{Command, Seat, TickInput, buttons};
use sim_core::{CellId, InternId, SimId};
use sim_world::notice::Notice;

use super::{BOARDER, MATE, OWNER, RAIDER, Raid};
use crate::CELL as SPACE;
use crate::docks::ABOARD;

/// The mate stands behind the two seats at the front of the ship.
const BEHIND_SEATS: [f32; 2] = [5.6, -0.6];

/// Where a player is after such a tick.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Whereabouts {
    /// In the seat of a craft.
    Sits(SimId, u8),
    /// On foot in a cell.
    Stands(CellId),
}

use Whereabouts::{Sits, Stands};

fn sit(vehicle: SimId, seat: u8) -> Action {
    Action::EnterSeat { vehicle, seat }
}

/// One tick with `actions`, and some more after it.
fn acts(raid: &mut Raid, actions: Vec<(Seat, Action)>) -> Vec<(Seat, Notice)> {
    raid.told();
    let mut input = TickInput::default();
    for (seat, action) in actions {
        input.act(seat, action);
    }
    raid.tick(&input);
    let told = raid.told();
    raid.run(TickInput::default(), 0.5);
    told
}

fn where_is(raid: &mut Raid, seat: Seat) -> Result<Whereabouts, String> {
    let who = raid.who[usize::from(seat.0)];
    let on = raid.drive.universe.craft(who).and_then(|own| own.attached);
    let Some(on) = on else {
        return Ok(Stands(raid.place(seat)?.0));
    };
    let nth = on.slot.seat().ok_or("a player rides in no seat")?;
    raid.sits(seat, on.parent, usize::from(nth))?;
    Ok(Sits(on.parent, nth))
}

/// The two players aboard, the owner first.
fn crew(raid: &mut Raid) -> Result<[Whereabouts; 2], String> {
    Ok([where_is(raid, OWNER)?, where_is(raid, MATE)?])
}

/// Both players stand in the ship and want the seat of the pilot in the same tick.
fn both_from_the_room() -> Result<String, String> {
    let mut raid = Raid::with_mate(BEHIND_SEATS)?;
    let ship = raid.ship;
    let leave = Command {
        buttons: buttons::USE,
        ..Command::default()
    };
    raid.press(&[(OWNER, leave)]);
    raid.run(TickInput::default(), 0.5);
    let before = crew(&mut raid)?;
    let told = acts(&mut raid, vec![(OWNER, sit(ship, 0)), (MATE, sit(ship, 0))]);
    let after = crew(&mut raid)?;
    check(
        before == [Stands(ABOARD); 2]
            && after == [Sits(ship, 0), Stands(ABOARD)]
            && told == [(MATE, Notice::CannotUse)],
        format!("the owner and the mate were at {before:?} and then at {after:?}. {told:?}"),
    )
}

/// The owner changes from the seat of the pilot to the one beside it. The mate wants that seat too.
fn change_of_seats() -> Result<String, String> {
    let mut raid = Raid::with_mate(BEHIND_SEATS)?;
    let ship = raid.ship;
    let told = acts(&mut raid, vec![(OWNER, sit(ship, 1)), (MATE, sit(ship, 1))]);
    let after = crew(&mut raid)?;
    check(
        after == [Sits(ship, 0), Sits(ship, 1)] && told == [(OWNER, Notice::CannotUse)],
        format!("the owner and the mate were at {after:?}. {told:?}"),
    )
}

/// The program that runs the world puts the owner into the seat that the mate wants.
fn put_there_by_the_host() -> Result<String, String> {
    let mut raid = Raid::with_mate(BEHIND_SEATS)?;
    let ship = raid.ship;
    let seats = raid
        .drive
        .level
        .vehicles()
        .vehicle(InternId::of(crate::COURIER));
    let seat = seats.and_then(|ship| Some(InternId::of(&ship.seats.get(1)?.name)));
    let order = HostOrder::Seat {
        who: raid.who[usize::from(OWNER.0)],
        craft: ship,
        seat: seat.ok_or("the ship has no second seat")?,
    };
    let order = Action::Host(Box::new(order)).in_cell(SPACE);
    acts(&mut raid, vec![(OWNER, order), (MATE, sit(ship, 1))]);
    let after = crew(&mut raid)?;
    let has_lost = after.iter().any(|at| *at == Stands(SPACE));
    check(
        !has_lost && after.iter().filter(|at| **at == Sits(ship, 1)).count() == 1,
        format!("the owner and the mate were at {after:?}"),
    )
}

/// The owner stops the game in the tick in which the mate sits down.
fn while_the_game_stops() -> Result<String, String> {
    let mut raid = Raid::with_mate(BEHIND_SEATS)?;
    let ship = raid.ship;
    let told = acts(
        &mut raid,
        vec![(OWNER, Action::Break), (MATE, sit(ship, 1))],
    );
    let stopped = raid.drive.universe.campaign().paused_by;
    let during = crew(&mut raid)?;
    acts(&mut raid, vec![(OWNER, Action::Resume)]);
    let after = crew(&mut raid)?;
    let wanted = [Sits(ship, 0), Sits(ship, 1)];
    check(
        stopped == Some(OWNER) && during == wanted && after == wanted && told.is_empty(),
        format!(
            "{stopped:?} stopped the game. The owner and the mate were at {during:?} during the break and at {after:?} after it. {told:?}"
        ),
    )
}

/// Both boarders want the first seat of their pod, which is at the hull of the ship.
fn pod_at_a_port() -> Result<String, String> {
    let mut raid = Raid::with_mate(BEHIND_SEATS)?;
    let pod = raid.pod;
    raid.breaks_in()?;
    raid.climb_in()?;
    let told = acts(
        &mut raid,
        vec![(RAIDER, sit(pod, 0)), (BOARDER, sit(pod, 0))],
    );
    let after = [where_is(&mut raid, RAIDER)?, where_is(&mut raid, BOARDER)?];
    check(
        after == [Sits(pod, 0), Stands(ABOARD)] && told == [(BOARDER, Notice::CannotUse)],
        format!("the two boarders were at {after:?}. {told:?}"),
    )
}

/// Something takes the owner's seat away. Nothing in the game does this, so the check changes the
/// ship itself. The owner has to be in the room of the ship then, and can sit down again.
fn lost_seat() -> Result<String, String> {
    let mut raid = Raid::with_mate(BEHIND_SEATS)?;
    let ship = raid.ship;
    let empties = |craft: &mut sim_world::craft::CraftState| {
        if let Some(seat) = craft.seats.iter_mut().flat_map(|seats| &mut seats.0).next() {
            seat.occupant = None;
        }
    };
    raid.change(ship, empties)?;
    raid.tick(&TickInput::default());
    let at_once = crew(&mut raid)?;
    raid.run(TickInput::default(), 1.0);
    let (_, soles) = raid.place(OWNER)?;
    acts(&mut raid, vec![(OWNER, sit(ship, 0))]);
    let after = crew(&mut raid)?;
    let is_near = (soles[0] - 6.5).hypot(soles[1] - 0.6) < 2.0;
    check(
        at_once == [Stands(ABOARD); 2] && is_near && after == [Sits(ship, 0), Stands(ABOARD)],
        format!(
            "without the seat the owner was at {:?}, with the soles at {soles:.1?} m, and at {:?} after sitting down again",
            at_once[0], after[0]
        ),
    )
}

pub(super) fn probes() -> Checks {
    vec![
        (
            "two players want the same seat of a ship",
            both_from_the_room(),
        ),
        (
            "a player changes to the seat that another one takes",
            change_of_seats(),
        ),
        (
            "the host fills the seat that a player takes",
            put_there_by_the_host(),
        ),
        (
            "the game stops while a player sits down",
            while_the_game_stops(),
        ),
        (
            "two players want the same seat of a pod at a port",
            pod_at_a_port(),
        ),
        ("a player in space who has lost the seat", lost_seat()),
    ]
}
