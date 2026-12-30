//! Sessions at the limits: 64 players who fight, a player with a highest rate,
//! characters that cross while many rows wait, and a client that acts during a
//! break.

use std::fmt;

use collision::UNIT;
use net::probes::Probes;
use net::session::cells_rows::MAX_STATE_AGE;
use net::session::msg::Message;
use net::session::probes::conditions;
use net::session::server::MAX_WAITING_ACTIONS;
use sim::action::Action;
use sim::interest::AddedInterest;
use sim::{Seat, SimId, Universe, buttons};

use super::Session;
use super::rig::{Rig, Setup, begins, change_world};
use super::sessions::{A, B, two_and_one};

/// It needs 3 GB for its 64 clients, so it plays alone.
pub const CROWD: Session = ("64 players who fight", crowd);

/// It has as many clients as [`CROWD`], so it plays alone too.
pub const FULL_AREA: Session = ("64 players see a full area through a doorway", full_area);

/// The other sessions of this file, with their names.
pub const SESSIONS: &[Session] = &[
    ("the highest rate of a player", highest_rate),
    ("characters cross while many rows wait", many_rows),
    ("32 characters cross together", cross_together),
    ("a client that acts during a break", acts_in_a_break),
];

fn acts_in_a_break(probes: &mut Probes) {
    let mut rig = Rig::new(two_and_one(2, [8, 8, 0], AddedInterest::default()), |_| {});
    rig.gather(2);
    rig.wait_live(1, B);
    // In the second break the world takes a tick for one action of every
    // round. Then the others wait at the host, and not at the server.
    let breaks = [false, true].map(|passes| {
        rig.guests[0].client.send(&Message::Action(Action::Break));
        rig.wait_for("everybody holds", |rig| {
            rig.guests.iter().all(|guest| guest.client.held.is_some())
        });
        let before = rig.host.tick();
        let mut most = [0; 2];
        for _ in 0..40 {
            for _ in 0..20 {
                rig.guests[1].client.act(Action::Holster);
            }
            if passes {
                rig.guests[1].client.act(Action::SwitchWeapons);
            }
            rig.run(0.2);
            let waiting = [rig.server.waiting().len(), rig.host.waiting()];
            most = [0, 1].map(|at| most[at].max(waiting[at]));
        }
        // A lost packet makes the actions of the last round late.
        rig.run(0.5);
        let ticks = rig.host.tick() - before;
        rig.guests[1].client.send(&Message::Action(Action::Resume));
        rig.wait_for("everybody goes on", |rig| {
            rig.guests.iter().all(|guest| guest.client.held.is_none())
        });
        rig.run(1.0);
        (ticks, most, rig.server.waiting().len() + rig.host.waiting())
    });
    let [(stood, [server, _], _), (went, [_, host], _)] = breaks;
    rig.end(
        probes,
        "a client that acts during a break",
        "the host keeps at most 320 of its actions until this client ends the break, and then everybody goes on",
        stood == 0
            && went >= 40
            && [server, host] == [MAX_WAITING_ACTIONS; 2]
            && breaks.iter().all(|(.., left)| *left == 0),
        &format!("800 actions in each of two breaks; ticks taken in the break, the most that waited at the server and at the host, and what was left afterwards: {breaks:?}"),
    );
}

/// Puts the characters of the first cell into rows of 8, a metre apart.
fn in_rows(universe: &mut Universe) {
    change_world(universe, A, |snapshot| {
        let entities = snapshot.entities.iter_mut();
        let players = entities.filter_map(|one| one.player.as_mut());
        for (place, player) in players.enumerate() {
            let (row, column) = (place / 8, place % 8);
            player.origin[0] = -40.0 - row as f32 / UNIT;
            player.origin[1] = (column as f32 - 3.5) / UNIT;
        }
    });
}

fn crowd(probes: &mut Probes) {
    const SEATS: u8 = 64;
    const CUT: usize = 8;
    let setup = Setup::row(SEATS, conditions(40, 5, 1, 1), &[(0, 0), (4, 250)]);
    let mut rig = Rig::new(setup, in_rows);
    rig.gather(usize::from(SEATS));
    for guest in &mut rig.guests {
        guest.held.buttons = buttons::ATTACK;
    }
    for seat in 0..SEATS {
        rig.wait_live(seat, B);
    }
    rig.run(0.5);
    let world = rig.world(A).expect("the first cell runs");
    let fighters = world.entities.iter().filter_map(|one| one.fighter.as_ref());
    let fight = fighters
        .filter(|one| one.combat_until > world.time_ms)
        .count();
    let keyframes = |rig: &Rig| -> Vec<u64> {
        let of_seat = |seat| rig.connection(seat).map_or(0, |view| view.stats.keyframes);
        (0..SEATS).map(of_seat).collect()
    };
    let before = keyframes(&rig);
    for guest in &mut rig.guests[..CUT] {
        guest.line.cut = true;
    }
    rig.run(3.0);
    for guest in &mut rig.guests[..CUT] {
        guest.line.cut = false;
    }
    let is_back = |rig: &Rig, guest: usize| {
        let cells = &rig.guests[guest].client.cells.cells;
        let newest = cells.get(&A).and_then(|cell| cell.ring.newest());
        newest.is_some_and(|made| made.state.tick + 60 > rig.host.tick())
    };
    let again = rig.wait_for("the interrupted players are back", |rig| {
        (0..CUT).all(|guest| is_back(rig, guest))
    });
    rig.run(0.5);
    let all = (0..usize::from(SEATS))
        .filter(|guest| is_back(&rig, *guest))
        .count();
    // The host sends differences to a keyframe before the client has it.
    for guest in &mut rig.guests[..CUT] {
        guest.client.cells.errors.remove("no baseline");
    }
    let oldest = rig.guests[CUT..].iter().map(|guest| guest.seen.oldest);
    let oldest = oldest.max();
    let after = keyframes(&rig);
    let more: Vec<u64> = before.iter().zip(&after).map(|(a, b)| b - a).collect();
    let (cut, others) = more.split_at(CUT);
    let detail = format!(
        "{fight} fight; back after {again:.2} s; keyframes since the interruption {cut:?}, of the others {}; {all} players have a snapshot of the last half second; the oldest row was {oldest:?} ticks old; {}",
        others.iter().sum::<u64>(),
        rig.times()
    );
    let pass = fight == usize::from(SEATS)
        && again < 2.5
        && cut.iter().all(|more| (1..=4).contains(more))
        && oldest <= Some(MAX_STATE_AGE)
        && all == usize::from(SEATS);
    rig.end(
        probes,
        "64 players who fight",
        "8 of them get nothing for 3 seconds, and then new keyframes, because their bases have left the ring; they play on within 2.5 seconds",
        pass,
        &detail,
    );
}

/// What the players of a session are sent.
#[derive(Clone, Copy)]
struct Sent {
    /// The mean of all players and the most of one, in bytes in a second.
    mean: u64,
    most: u64,
    /// How often a player is sent the state of the world in a second.
    times: u64,
    /// How long it takes until every player has the area, in seconds, and how many bytes the
    /// player with the most is sent in this time.
    begins: (f64, u64),
}

impl fmt::Display for Sent {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (seconds, bytes) = self.begins;
        write!(
            f,
            "{} bytes in a second and at most {} for one player, {} times in a second, and {bytes} bytes in the first {seconds:.2} s",
            self.mean, self.most, self.times
        )
    }
}

/// 64 players stand in front of a doorway, and `creatures` creatures walk about in the area behind
/// it. The doorway is open or shut.
fn sent_at_doorway(creatures: u32, is_open: bool) -> (Sent, Rig) {
    const SEATS: u8 = 64;
    const SECONDS: u64 = 6;
    /// The area runs from this tick on. All players are there before that.
    const FROM: u64 = 1_000;
    let mut setup = Setup::row(SEATS, conditions(20, 2, 0, 1), &[(0, 0), (creatures, FROM)]);
    setup.portals[0].open = is_open;
    let mut rig = Rig::new(setup, in_rows);
    rig.gather(usize::from(SEATS));
    let counts = |rig: &Rig| -> Vec<[u64; 2]> {
        let of_seat = |seat| {
            let view = rig.connection(seat);
            view.map_or([0; 2], |view| [view.link.bytes_sent, view.stats.snapshots])
        };
        (0..SEATS).map(of_seat).collect()
    };
    let since = |rig: &Rig, before: &[[u64; 2]]| -> Vec<[u64; 2]> {
        let both = counts(rig).into_iter().zip(before);
        both.map(|(now, then)| [now[0] - then[0], now[1] - then[1]])
            .collect()
    };
    let is_early = |rig: &Rig| rig.host.tick() + 20 < FROM;
    assert!(is_early(&rig), "the area runs before the players are there");
    while is_early(&rig) {
        rig.run(0.1);
    }
    let before = counts(&rig);
    let begins = match is_open {
        true => rig.wait_for("everybody has the area", |rig| {
            (0..SEATS).all(|seat| rig.is_live(seat, B))
        }),
        false => 0.0,
    };
    let first = since(&rig, &before).into_iter().map(|[bytes, _]| bytes);
    let first = first.max().unwrap_or(0);
    // The creatures come one after the other, so the rate is not even at once.
    rig.run(3.0);
    let before = counts(&rig);
    rig.run(SECONDS as f64);
    let each = since(&rig, &before);
    let of_all = |nth: usize| each.iter().map(|counts| counts[nth]).sum::<u64>();
    let sent = Sent {
        mean: of_all(0) / u64::from(SEATS) / SECONDS,
        most: each.iter().map(|counts| counts[0]).max().unwrap_or(0) / SECONDS,
        times: of_all(1) / u64::from(SEATS) / SECONDS,
        begins: (begins, first),
    };
    (sent, rig)
}

fn full_area(probes: &mut Probes) {
    /// So many creatures are in the area. No cell can have more than the second number.
    const CREATURES: [u32; 2] = [60, 200];
    /// So many bytes more a player may be sent each time, without the list of the creatures that
    /// wait. 300 of them are for the changed creatures of another cell (`cells_rows`). The others
    /// are for the head of the cell. The list has 1 byte for each creature.
    const MORE: u64 = 400;
    let (shut, _) = sent_at_doorway(60, false);
    let (some, _) = sent_at_doorway(CREATURES[0], true);
    let (many, rig) = sent_at_doorway(CREATURES[1], true);
    let oldest = rig.guests.iter().map(|guest| guest.seen.oldest).max();
    let more = [some, many].map(|sent| sent.mean.saturating_sub(shut.mean));
    let is_little = [some, many]
        .iter()
        .zip(more)
        .zip(CREATURES)
        .all(|((sent, more), creatures)| more <= (MORE + u64::from(creatures)) * sent.times);
    rig.end(
        probes,
        FULL_AREA.0,
        "each time that a player is sent the world, the area behind the doorway adds at most 400 bytes and 1 byte for each creature in it",
        is_little && oldest <= Some(MAX_STATE_AGE),
        &format!(
            "with the doorway shut: {shut}; with 60 creatures behind it: {some}, which are {} more bytes in a second; with 200 creatures: {many}, which are {} more; the oldest row was {oldest:?} ticks old",
            more[0], more[1]
        ),
    );
}

fn highest_rate(probes: &mut Probes) {
    const MOST: u64 = 15_000;
    let mut rig = Rig::new(
        two_and_one(2, [60, 60, 0], AddedInterest::default()),
        |_| {},
    );
    rig.gather(2);
    rig.wait_live(0, B);
    rig.wait_live(1, B);
    let sent =
        |rig: &Rig| [0, 1].map(|seat| rig.connection(seat).map_or(0, |view| view.link.bytes_sent));
    let per_second = |rig: &mut Rig| {
        rig.run(1.0);
        let before = sent(rig);
        rig.run(10.0);
        let after = sent(rig);
        [0, 1].map(|at| (after[at] - before[at]) / 10)
    };
    let free = per_second(&mut rig);
    rig.server.set_highest_rate(Seat(0), Some(MOST));
    let limited = per_second(&mut rig);
    rig.walk(0, B);
    rig.walk(0, A);
    rig.server.set_highest_rate(Seat(0), None);
    let again = per_second(&mut rig);
    let near = |a: u64, b: u64| a.abs_diff(b) * 5 < b;
    rig.end(
        probes,
        "the highest rate of a player",
        "no more bytes go to the player, the other player gets as many as before, and both see the host's world",
        free[0] > MOST * 5 / 4 && limited[0] <= MOST * 101 / 100 && near(limited[1], free[1]) && near(again[0], free[0]),
        &format!("bytes per second for the two players: {free:?} without a limit, {limited:?} with {MOST} for the first, {again:?} without it again"),
    );
}

/// From now on each client checks that it has every character once.
fn watch_everybody(rig: &mut Rig) {
    let world = rig.world(A).expect("the first cell runs");
    let bodies = world.entities.iter().filter(|one| one.player.is_some());
    let bodies: Vec<SimId> = bodies.map(|one| one.id).collect();
    for guest in &mut rig.guests {
        guest.watched.clone_from(&bodies);
        guest.seen.waited = 0;
        guest.seen.compared = 0;
    }
}

fn cross_together(probes: &mut Probes) {
    const SEATS: u8 = 32;
    let setup = Setup::row(SEATS, conditions(40, 5, 1, 1), &[(0, 0), (0, 0)]);
    let mut rig = Rig::new(setup, in_rows);
    rig.gather(usize::from(SEATS));
    for seat in 0..SEATS {
        rig.wait_live(seat, B);
    }
    watch_everybody(&mut rig);
    let mut most = 0;
    for cell in [B, A, B] {
        for guest in &mut rig.guests {
            guest.goal = Some(begins(cell));
        }
        let before = rig.crossings;
        rig.wait_for("somebody crosses", |rig| rig.crossings > before);
        rig.run(0.2);
        most = most.max(rig.crossings - before);
        rig.wait_for("everybody is in the other cell", |rig| {
            (0..SEATS).all(|seat| rig.home(seat) == Some(cell))
        });
    }
    let crossings = rig.crossings;
    rig.end(
        probes,
        "32 characters cross together",
        "each of them is in exactly one cell of every client at every tick, though more rows are new than fit into one snapshot",
        most >= 8,
        &format!("{crossings} crossings, up to {most} of them in 0.2 s"),
    );
}

fn many_rows(probes: &mut Probes) {
    // With more than 4 seats a player gets fewer changed rows of its own cell.
    let mut rig = Rig::new(
        two_and_one(5, [150, 150, 0], AddedInterest::default()),
        |_| {},
    );
    rig.gather(2);
    rig.wait_live(0, B);
    rig.wait_live(1, B);
    watch_everybody(&mut rig);
    for _ in 0..4 {
        rig.walk(1, B);
        rig.walk(0, B);
        rig.walk(1, A);
        rig.walk(0, A);
    }
    let seen = || rig.guests.iter().map(|guest| &guest.seen);
    let waited: Vec<String> = seen()
        .map(|seen| format!("{} of {}", seen.waited, seen.compared))
        .collect();
    let full = seen().all(|seen| seen.waited * 10 > seen.compared * 9);
    let crossings = rig.crossings;
    rig.end(
        probes,
        "characters cross while many rows wait",
        "a character that crossed is in exactly one cell of every client at every tick, though the limit of changed rows is full",
        full && crossings == 16,
        &format!("{crossings} crossings; rows waited in {waited:?} snapshots"),
    );
}
