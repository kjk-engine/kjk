//! Sessions at the limits: a hostile client, 64 players who fight, a player with
//! a highest rate, and characters that cross while many rows wait.

use collision::UNIT;
use net::codec::Check;
use net::probes::Probes;
use net::session::cells_client::CellClient;
use net::session::cells_msg::{CellAction, CellCommands, CellConfirm, CellLoaded};
use net::session::cells_rows::MAX_STATE_AGE;
use net::session::msg::{CommandRun, Message};
use net::session::probes::conditions;
use net::session::server::MAX_WAITING_ACTIONS;
use net::wire::frame;
use sim::action::Action;
use sim::interest::AddedInterest;
use sim::{CellId, Command, Seat, SimId, SimRng, Universe, buttons};

use super::Session;
use super::rig::{Rig, Setup, begins, change_world};
use super::sessions::{A, B, C, two_and_one};

/// Every session of this file with its name.
/// It needs more than 4 GB for its 64 clients, so it plays alone.
pub const CROWD: Session = ("64 players who fight", crowd);

pub const SESSIONS: &[Session] = &[
    ("a hostile client", hostile),
    ("the highest rate of a player", highest_rate),
    ("characters cross while many rows wait", many_rows),
    ("32 characters cross together", cross_together),
    ("a client that acts during a break", acts_in_a_break),
];

/// A cell and an epoch that a client can have, or not. Epoch 0 is no epoch, so
/// a message with it cannot be read.
fn any_stay(rng: &mut SimRng) -> (CellId, u16) {
    let cell = match rng.below(8) {
        0 => rng.next_u32(),
        near => near % 5,
    };
    (CellId(cell), 1 + rng.below(5) as u16)
}

fn any_bytes(rng: &mut SimRng, most: u32) -> Vec<u8> {
    (0..rng.below(most)).map(|_| rng.next_u32() as u8).collect()
}

/// An action that no client may send, or one that it may send of its own cells.
fn any_action(rng: &mut SimRng) -> Action {
    let (cell, _) = any_stay(rng);
    match rng.below(4) {
        0 => Action::CellReady { cell, ready: true },
        1 => Action::SwitchWeapons.in_cell(cell),
        2 => Action::CellReady { cell, ready: false }.in_cell(cell),
        _ => Action::SwitchWeapons,
    }
}

/// Sends what no client writes.
fn send_noise(rng: &mut SimRng, client: &mut CellClient) {
    client.send_frame(rng.below(10) as u8, &any_bytes(rng, 300));
    client.send_frame(frame::CELL_COMMANDS, &any_bytes(rng, 100));
    client.offer_bytes(&any_bytes(rng, 200));
}

/// Sends messages that can be read and are not true, after the frame of the
/// client's game. `tick` is the tick that the host steps next.
fn send_lies(rng: &mut SimRng, client: &mut CellClient, tick: u64) {
    let near = |rng: &mut SimRng| tick + u64::from(rng.below(400)) - 300;
    let mut run = CommandRun::default();
    run.push(
        near(rng) + 1_000_000 * u64::from(rng.below(2)),
        Command::default(),
        0,
    );
    let confirms = (0..rng.below(5)).map(|_| {
        let (cell, epoch) = any_stay(rng);
        CellConfirm {
            cell,
            epoch,
            tick: (rng.below(4) > 0).then(|| near(rng)),
            mask: rng.next_u32() as u8,
        }
    });
    let commands = CellCommands {
        confirms: confirms.collect(),
        crossings: u64::from(rng.next_u32()),
        cell: any_stay(rng).0,
        run,
    };
    let mut bytes = Vec::new();
    commands.put(&mut bytes);
    client.send_frame(frame::CELL_COMMANDS, &bytes);

    let (cell, epoch) = any_stay(rng);
    client.offer(&match rng.below(4) {
        0 => Message::CellLoaded(CellLoaded {
            cell,
            epoch,
            tick: near(rng),
            check: Check([rng.next_u32() as u8; _]),
        }),
        1 => Message::Resync,
        2 => Message::Action(any_action(rng)),
        _ => Message::CellAction(CellAction {
            cell,
            epoch,
            object: (rng.below(4) == 0).then(|| SimId(rng.next_u32())),
            action: any_action(rng),
        }),
    });
}

fn hostile(probes: &mut Probes) {
    const SECONDS: u32 = 25;
    /// Then it also sends bytes that are no message.
    const LIES: u32 = 20;
    /// A window of reliable messages, and one message that is put together.
    const MOST_BYTES: usize = 5 << 20;
    let mut rig = Rig::new(two_and_one(3, [8, 8, 8], AddedInterest::default()), |_| {});
    rig.gather(3);
    for seat in 0..3 {
        rig.wait_live(seat, B);
    }
    let begun = rig.recording().ticks.len();
    let mut rng = SimRng::new(7, 1);
    let mut ran_c = false;
    let mut most = [0; 3];
    let (mut was_there, mut refused) = (true, None);
    for turn in 0..125 * SECONDS {
        let tick = rig.host.tick();
        let client = &mut rig.guests[1].client;
        send_lies(&mut rng, client, tick);
        if turn >= 125 * LIES {
            send_noise(&mut rng, client);
        } else {
            refused = rig.connection(1).map(|view| view.stats.actions_dropped);
            was_there &= refused.is_some();
        }
        // The others play.
        let goal = [0.0, 200.0][(turn as usize / 400) % 2];
        rig.guests[0].goal = Some(goal);
        rig.guests[2].goal = Some(200.0 - goal);
        rig.run(0.008);
        ran_c |= rig.host.active().contains(&C);
        let view = rig.connection(1);
        let now = view.map_or([0; 3], |view| {
            [
                view.window_bytes + view.held_bytes,
                view.control_queued,
                view.cells.len(),
            ]
        });
        most = [0, 1, 2].map(|at| most[at].max(now[at]));
    }
    // What the host stepped of it.
    let mut wrong = 0;
    let mut taken = 0;
    for tick in &rig.recording().ticks[begun..] {
        let of_it = tick.input.actions().iter();
        for (_, action) in of_it.filter(|(seat, _)| *seat == Seat(1)) {
            let ok = match action {
                Action::CellReady { cell, .. } => [A, B].contains(cell),
                Action::InCell { cell, action } => {
                    taken += 1;
                    [A, B].contains(cell) && **action == Action::SwitchWeapons
                }
                _ => false,
            };
            wrong += u32::from(!ok);
        }
    }
    let ended = rig.connection(1).is_none();

    // What its own client makes of the lies is not looked at.
    rig.guests[1].seen.faults.clear();
    rig.guests[1].client.cells.errors.clear();
    let crossed = rig.crossings;
    rig.end(
        probes,
        "a hostile client",
        "the other players see nothing of it, the world takes only what a client may ask of its own cells, what the host keeps for it stays small, and bytes that are no message end its connection",
        wrong == 0
            && taken > 0
            && refused > Some(100)
            && was_there
            && ended
            && !ran_c
            && crossed >= 8
            && most[0] < MOST_BYTES
            && most[1] <= 64
            && most[2] <= 2,
        &format!(
            "{LIES} s of lies: {taken} actions taken, {refused:?} refused, {wrong} wrong ones stepped; at most {} bytes, {} messages and {} cells for it; connection ended by noise: {ended}; {crossed} crossings of the others",
            most[0], most[1], most[2]
        ),
    );
}

fn acts_in_a_break(probes: &mut Probes) {
    let mut rig = Rig::new(two_and_one(2, [8, 8, 0], AddedInterest::default()), |_| {});
    rig.gather(2);
    rig.wait_live(1, B);
    rig.guests[0].client.send(&Message::Action(Action::Break));
    let holds = |rig: &Rig| rig.guests.iter().all(|guest| guest.client.held.is_some());
    rig.wait_for("everybody holds", holds);
    let before = rig.host.tick();
    let (mut sent, mut most) = (0, 0);
    for _ in 0..40 {
        // The world takes a tick for the last one, and the others wait.
        for _ in 0..20 {
            rig.guests[1].client.act(Action::Holster);
        }
        rig.guests[1].client.act(Action::SwitchWeapons);
        sent += 20;
        rig.run(0.2);
        most = most.max(rig.host.waiting());
    }
    let ticks = rig.host.tick() - before;
    rig.guests[0].client.send(&Message::Action(Action::Resume));
    rig.wait_for("everybody goes on", |rig| {
        rig.guests.iter().all(|guest| guest.client.held.is_none())
    });
    rig.run(1.0);
    let left = rig.host.waiting();
    rig.end(
        probes,
        "a client that acts during a break",
        "the host keeps at most 320 of its actions until the break ends, and then everybody goes on",
        ticks >= 40 && most == MAX_WAITING_ACTIONS && left == 0,
        &format!("{sent} actions sent and {ticks} ticks taken in the break; at most {most} waited"),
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
