//! Checks of ships that another server cannot take at once. Its seats have the characters of
//! players who are gone, or they are kept for such players. It does not know the ship, or somebody
//! on board does not let the ship leave.

use net::NetTime;
use net::session::SeatKey;
use net::session::server::RECONNECT_US;
use sim::{NewCharacter, Seat};
use universe_host::probes::rig::change_world;

use super::*;

/// How long a ship tries to leave in these checks. By the usual rules it tries for longer, and
/// then the pirates on the way would end the jump first, 28 s after the order.
const TRIES_MS: u64 = 12_000;
const PIRATES_S: f64 = 28.0;

/// Two servers whose ships try to leave for [`TRIES_MS`].
fn impatient(knows_ships: bool) -> Result<Servers, String> {
    let mut servers = Servers::begin(knows_ships)?;
    let mut book = RuleBook::defaults();
    book.space.cells.leave_wait_ms = TRIES_MS;
    let book = Arc::new(book);
    servers.rigs[0].change(|universe| {
        for cell in universe.active_cell_ids() {
            if let Some(cell) = universe.cell_mut(cell) {
                cell.sim_mut().set_rules(Arc::clone(&book));
            }
        }
    });
    Ok(servers)
}

/// Runs both servers until the ship of the first one gives up. The answer is how many seconds
/// after the order that is.
fn until_it_gives_up(servers: &mut Servers) -> Result<f64, String> {
    let gave_up_s = servers.until("the ship gives up", PIRATES_S, |servers| {
        servers.passages(0).last() == Some(&Passage::GaveUp { to: 1 })
    })?;
    servers.until("the players see the ship out of its jump", 5.0, |servers| {
        servers.is_in_jump(0) == Some(false) && servers.players(0) == 2
    })?;
    Ok(gave_up_s)
}

/// The characters in the stored cells of `universe`.
fn stored_in(universe: &Universe) -> Result<Vec<SimId>, String> {
    let mut stored = Vec::new();
    for entry in universe.stashed_cells().values() {
        let state = entry.decompress().map_err(|why| why.to_string())?;
        stored.extend(state.snapshot.entities.iter().map(|one| one.id));
    }
    Ok(stored)
}

/// Every seat of the second server has the character of a player who is gone. The crew of a ship
/// gets these seats all the same, also after the server has started again.
fn takes_the_seats_of_others() -> Result<String, String> {
    let mut servers = Servers::begin(true)?;
    servers.jump();
    servers.until("the ship leaves", 30.0, |servers| {
        !servers.passages(0).is_empty()
    })?;
    let mut left: Vec<SimId> = servers.rigs[1].change(|universe| {
        let new = |seat: &Seat| NewCharacter {
            cell: SPACE,
            at: [0.0, 40.0 * f32::from(seat.0), 0.0],
            yaw: 0.0,
            sheet: WorldConfig::one_seat().sheet,
            persona: None,
        };
        let add = |seat: Seat| universe.add_character(seat, &new(&seat));
        [PILOT, GUEST]
            .into_iter()
            .map(add)
            .collect::<Result<_, _>>()
    })?;
    let there_s = servers.until("the players are on the other server", 60.0, |servers| {
        servers.players(1) == 2 && servers.rigs[0].guests.is_empty()
    })?;
    servers.until("both servers forget the handoff", 10.0, |servers| {
        servers.files() == 0
    })?;
    let came = servers.passages(1);
    let (is_right, detail) = servers.judge();
    let lost = servers.restart(1)?;
    servers.until("the players are back after a restart", 20.0, |servers| {
        servers.players(1) == 2
    })?;
    let mut stored = servers.rigs[1].change(|universe| stored_in(universe))?;
    (left.sort_unstable(), stored.sort_unstable());
    check(
        is_right
            && matches!(came[..], [Passage::Arrived { .. }])
            && stored == left
            && servers.is_in_jump(1).is_some(),
        format!(
            "both players were on the second server {there_s:.2} s after the ship had left, and again after a restart that lost {lost} ticks. The characters {left:?} had their seats before, and {stored:?} are stored. {detail}"
        ),
    )
}

/// Both seats of the second server are kept for good for players who have been away for more than
/// a minute, as on `kjk-server`. The crew of a ship gets these seats.
fn takes_kept_seats() -> Result<String, String> {
    let mut servers = Servers::begin_with(true, true, false)?;
    for (nth, seat) in [(1, PILOT), (2, GUEST)] {
        let server = &mut servers.rigs[1].server;
        if !server.reserve(seat, SeatKey([nth; 16]), FOR_GOOD) {
            return Err(format!("{seat:?} is not free at the beginning"));
        }
    }
    servers.until("the players are away for a minute", 90.0, |servers| {
        servers.rigs[1].now > NetTime(RECONNECT_US)
    })?;
    servers.jump();
    let there_s = servers.until("the players are on the other server", 60.0, |servers| {
        servers.players(1) == 2 && servers.rigs[0].guests.is_empty()
    })?;
    let (is_right, detail) = servers.judge();
    check(
        is_right && servers.is_in_jump(1).is_some(),
        format!(
            "both players were on the second server {there_s:.2} s after the order, in the seats of two players who were gone. {detail}"
        ),
    )
}

/// The guest attacks without an end while the ship jumps. After a while the ship comes out of the
/// jump on its own server.
fn a_passenger_who_fights() -> Result<String, String> {
    let mut servers = impatient(true)?;
    let fights = servers.rigs[0].change(|universe| {
        let mut fights = false;
        change_world(universe, ABOARD, |snapshot| {
            let own = (snapshot.entities.iter_mut())
                .find(|entity| entity.kind == sim::snapshot::Kind::Avatar(GUEST));
            if let Some(fighter) = own.and_then(|own| own.fighter.as_mut()) {
                fighter.swung_at = snapshot.time_ms + 3_600_000;
                fights = true;
            }
        });
        fights
    });
    servers.jump();
    let gave_up_s = until_it_gives_up(&mut servers)?;
    let passages = servers.passages(0);
    let (is_right, detail) = servers.judge();
    let stays = servers.rigs[1].guests.is_empty() && servers.passages(1).is_empty();
    check(
        is_right && fights && stays && passages.len() == 1,
        format!(
            "the guest fought: {fights}. The ship came out of its jump {gave_up_s:.1} s after the order: {passages:?}. The other server never heard of it: {stays}. {detail}"
        ),
    )
}

/// The second server turns the ship down. The time that this took counts too, so the ship does not
/// try it a second time but comes out of its jump on its own server.
fn a_ship_that_nobody_takes() -> Result<String, String> {
    let mut servers = impatient(false)?;
    servers.jump();
    let gave_up_s = until_it_gives_up(&mut servers)?;
    let passages = servers.passages(0);
    let (is_right, detail) = servers.judge();
    let is_once = matches!(
        passages[..],
        [
            Passage::Left { .. },
            Passage::Returned,
            Passage::GaveUp { .. }
        ]
    );
    check(
        is_right && is_once,
        format!(
            "the ship came out of its jump {gave_up_s:.1} s after the order: {passages:?}. {detail}"
        ),
    )
}

pub(super) fn probes() -> Checks {
    vec![
        (
            "two servers and seats whose players are gone",
            takes_the_seats_of_others(),
        ),
        (
            "two servers and seats that are kept for others",
            takes_kept_seats(),
        ),
        (
            "two servers and a passenger who fights",
            a_passenger_who_fights(),
        ),
        (
            "two servers and a ship that nobody takes",
            a_ship_that_nobody_takes(),
        ),
    ]
}
