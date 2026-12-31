//! Checks of ships that another server cannot take at once. Its seats have the characters of
//! players who are gone, or they are kept for such players. It does not know the ship or does not
//! run, or somebody on board does not let the ship leave. The seats of the crew are for nobody else
//! meanwhile.

use net::NetTime;
use net::session::SeatKey;
use net::session::server::RECONNECT_US;
use net::wire::frame;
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

/// Gives a character in open space to the seat `seat` of `rig`.
fn add_character(rig: &mut Rig, seat: Seat) -> Result<SimId, String> {
    let new = NewCharacter {
        cell: SPACE,
        at: [0.0, 40.0 * f32::from(seat.0), 0.0],
        yaw: 0.0,
        sheet: WorldConfig::one_seat().sheet,
        persona: None,
    };
    rig.change(|universe| universe.add_character(seat, &new))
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
    let add = |seat| add_character(&mut servers.rigs[1], seat);
    let left: Result<Vec<SimId>, String> = [PILOT, GUEST].into_iter().map(add).collect();
    let mut left = left?;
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
    left.sort_unstable();
    stored.sort_unstable();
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

/// The last save of the second server has a player who leaves after it. The crew of a ship gets the
/// seat of this player, and the server stops before its next save. After the start this player is
/// the first one who comes back, and gets neither the seat nor the character of the crew.
fn an_old_player_in_the_save() -> Result<String, String> {
    let mut servers = Servers::begin(true)?;
    let before = servers.characters(0);
    let at = servers.rigs[1].join();
    let has_seat = |servers: &Servers| servers.rigs[1].guests[at].client.seat.is_some();
    servers.until("the old player has a seat", 10.0, has_seat)?;
    let seat = (servers.rigs[1].guests[at].client.seat).ok_or("no seat")?;
    let own = add_character(&mut servers.rigs[1], seat)?;
    servers.until("the old player has a character", 10.0, |servers| {
        servers.players(1) == 1
    })?;
    // The server is saved at least once a second.
    for rig in &mut servers.rigs {
        rig.run(3.0);
    }
    servers.breaks_database(1, true);
    servers.rigs[1].leave(at);
    let old = servers.rigs[1].let_go(at).client.token;
    // Nobody else gets the seat before that.
    let free_at = servers.rigs[1].now.plus(RECONNECT_US);
    servers.until("the seat of the old player is free", 90.0, |servers| {
        servers.rigs[1].now > free_at
    })?;
    servers.jump();
    servers.until("the answer is on the disk", 40.0, |servers| {
        servers.has_file(".answer")
    })?;
    let came = servers.passages(1);
    let claim = Arc::clone(&servers.databases[1]).claim(1);
    let in_save = claim.map_err(|why| why.to_string())?.guests.len();
    servers.breaks_database(1, false);
    let lost = servers.restart(1)?;
    servers.rigs[1].join_with(old);
    let is_there = |servers: &Servers| {
        let here = servers.characters(1);
        before
            .iter()
            .all(|(token, own)| here.get(token) == Some(own))
    };
    let there_s = servers.until("the crew has its characters again", 40.0, is_there)?;
    let got = servers.characters(1).get(&old).copied().flatten();
    let stored = servers.rigs[1].change(|universe| stored_in(universe))?;
    let of_old = |guest: &universe_host::probes::rig::Guest| guest.client.token == old;
    if let Some(at) = servers.rigs[1].guests.iter().position(of_old) {
        servers.rigs[1].let_go(at);
    }
    let (is_right, detail) = servers.judge();
    check(
        is_right
            && matches!(came[..], [Passage::Arrived { .. }])
            && in_save == 1
            && lost > 0
            && got.is_none()
            && stored == [own],
        format!(
            "the save has {in_save} player with the character {own:?} in {seat:?}, and the server lost {lost} ticks. The crew had its characters again {there_s:.2} s after the start. The old player came first and got the character {got:?}, and {stored:?} are stored. {detail}"
        ),
    )
}

/// The passenger of a ship leaves the game on purpose, before the jump or while the ship is on its
/// way. The second server turns the ship down. Meanwhile nobody else gets the seat, so the ship can
/// come back.
fn a_passenger_who_leaves(is_away: bool) -> Result<String, String> {
    let mut servers = Servers::begin(false)?;
    let before = servers.characters(0);
    let guest = usize::from(GUEST.0);
    if !is_away {
        servers.rigs[0].leave(guest);
        servers.rigs[0].let_go(guest);
    }
    servers.jump();
    servers.until("the other server can see the ship", 30.0, |servers| {
        servers.has_file(".ship")
    })?;
    let first = &mut servers.rigs[0];
    if is_away {
        // The host has no turn between this packet and the next one.
        let mut leaves = first.let_go(guest);
        leaves.client.send_frame(frame::DISCONNECT, &[]);
        while let Some(bytes) = leaves.client.poll_transmit(first.now) {
            first.server.receive(first.now, leaves.line.peer, &bytes);
        }
    }
    let is_gone = first.connection(GUEST.0).is_none();
    let open = first.server.open_seats();
    let new = first.join();
    for rig in &mut servers.rigs {
        rig.run(2.0);
    }
    let got = servers.rigs[0].guests[new].client.seat;
    if let Some(seat) = got {
        add_character(&mut servers.rigs[0], seat)?;
    }
    let back_s = servers.until("the ship is back", 60.0, |servers| {
        servers.passages(0).contains(&Passage::Returned)
    })?;
    servers.rigs[0].let_go(new);
    servers.until("the pilot sees the ship again", 10.0, |servers| {
        servers.players(0) == 1
    })?;
    let after = servers.characters(0);
    let has_own = after
        .iter()
        .all(|(token, own)| before.get(token) == Some(own));
    let (is_right, detail) = servers.judge();
    check(
        is_right && is_gone && open.is_empty() && got.is_none() && has_own && after.len() == 1,
        format!(
            "the passenger was gone: {is_gone}, and the seats {open:?} were free. A new player got the seat {got:?}. The ship was back {back_s:.1} s later, and the pilot had the own character: {has_own}. {detail}"
        ),
    )
}

/// The second server does not run, so nobody knows its address. The time counts all the same, and
/// the ship comes out of its jump on its own server.
fn a_server_that_does_not_run() -> Result<String, String> {
    let mut servers = impatient(true)?;
    servers.rigs[0].host.set_addresses(BTreeMap::new());
    servers.jump();
    let gave_up_s = until_it_gives_up(&mut servers)?;
    let passages = servers.passages(0);
    let (is_right, detail) = servers.judge();
    let waited = passages.split_last().is_some_and(|(_, waited)| {
        !waited.is_empty()
            && waited
                .iter()
                .all(|one| *one == Passage::NoAddress { to: 1 })
    });
    check(
        is_right && waited && servers.files() == 0,
        format!(
            "the ship came out of its jump {gave_up_s:.1} s after the order: {passages:?}. {detail}"
        ),
    )
}

/// The characters belong to their players for good, as on `kjk-server`. A player who leaves on
/// purpose keeps the seat, also on a server that waits for ships.
fn a_player_who_keeps_the_seat() -> Result<String, String> {
    let mut servers = Servers::begin_with(true, true, false)?;
    let first = &mut servers.rigs[0];
    first.leave(usize::from(GUEST.0));
    first.let_go(usize::from(GUEST.0));
    let open = first.server.open_seats();
    first.run(2.0);
    let later = first.server.open_seats();
    let (is_right, detail) = servers.judge();
    check(
        is_right && open.is_empty() && later.is_empty(),
        format!(
            "the seats {open:?} were free after the player had left, and {later:?} two seconds later. {detail}"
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
    // The other server does not have the inside of the ship. It says so at once, so the ship leaves
    // again after each rest.
    let is_over = matches!(passages.last(), Some(Passage::GaveUp { .. }));
    let tries = passages[..passages.len() - usize::from(is_over)].chunks(2);
    let is_back = tries.len() > 0 && { tries }
        .all(|tried| matches!(tried, [Passage::Left { .. }, Passage::Returned]));
    check(
        is_right && is_over && is_back,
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
            "two servers and an old player in the save",
            an_old_player_in_the_save(),
        ),
        (
            "two servers and a passenger who left before the jump",
            a_passenger_who_leaves(false),
        ),
        (
            "two servers and a passenger who leaves during the jump",
            a_passenger_who_leaves(true),
        ),
        (
            "two servers and a server that does not run",
            a_server_that_does_not_run(),
        ),
        (
            "two servers and a player who keeps the seat",
            a_player_who_keeps_the_seat(),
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
