//! What the players of a session with several active cells are sent.

use std::collections::BTreeSet;
use std::sync::Arc;

use net::netem::Conditions;
use net::probes::Probes;
use net::session::cells_client::Loads;
use net::session::msg::Message;
use net::session::probes::conditions;
use sim::action::Action;
use sim::combat::fighter::Visual;
use sim::interest::AddedInterest;
use sim::visuals::OnObject;
use sim::{CellId, Seat, SimId, Universe};

use super::Session;
use super::rig::{Rig, Setup, change_world};
use super::waits::hides_notices;

pub const A: CellId = CellId(0);
pub const B: CellId = CellId(1);
pub const C: CellId = CellId(2);
/// The middle of the doorway in the first cell, in sim units along x.
pub const DOOR: f32 = 122.0;

/// Every session with its name.
pub const SESSIONS: &[Session] = &[
    ("4 players in 2 cells", four_seats),
    ("a pilot in an interior cell", pilot),
    ("6 hidden entities", hidden),
    ("a player joins later", joins_late),
    ("a client that never reports a cell", never_loads),
    (
        "a client that reports a cell with a wrong check",
        wrong_checks,
    ),
    ("a cell leaves the set", leaves),
    ("a break", breaks),
    ("the solo mode of the first player", solo),
    ("another module", installs),
    ("loads on a bad link", loads_on_a_bad_link),
];

/// A link that delays, loses, doubles and reorders packets.
pub fn bad_link() -> Conditions {
    Conditions {
        dup_ppm: 10_000,
        reorder_ppm: 20_000,
        ..conditions(60, 20, 5, 2)
    }
}

/// A session whose first cell has a doorway to the second. The third has none.
/// The host can run the others after 4 seconds, so everybody begins in the
/// classic form.
pub fn two_and_one(seats: u8, wanderers: [u32; 3], added: AddedInterest) -> Setup {
    let mut setup = Setup::row(seats, bad_link(), &wanderers.map(|count| (count, 500)));
    setup.portals.pop();
    setup.added = added;
    setup
}

fn four_seats(probes: &mut Probes) {
    let added = AddedInterest {
        windows: [(Seat(3), vec![C])].into(),
        ..AddedInterest::default()
    };
    let mut rig = Rig::new(two_and_one(4, [12, 12, 6], added), |_| {});
    rig.gather(4);
    let classic = rig.guests.iter().all(|guest| !guest.client.switched);
    for seat in 0..4 {
        rig.wait_live(seat, B);
    }
    rig.wait_live(3, C);
    rig.walk(0, B);
    rig.walk(1, B);
    rig.walk(2, B);
    rig.walk(0, A);
    rig.walk(3, B);
    rig.walk(3, A);
    rig.run(2.0);
    let homes: Vec<Option<CellId>> = (0..4).map(|seat| rig.home(seat)).collect();
    let mut sets = Vec::new();
    let mut same = true;
    for (seat, guest) in (0..).zip(&rig.guests) {
        let on_host: BTreeSet<CellId> = rig.cells_of(seat).iter().map(|cell| cell.cell).collect();
        let on_client: BTreeSet<CellId> = guest.client.cells.cells.keys().copied().collect();
        let expected = match seat {
            3 => BTreeSet::from([A, B, C]),
            _ => BTreeSet::from([A, B]),
        };
        same &= on_host == expected && on_client == expected && guest.seen.sent_cells == expected;
        sets.push(on_client.len());
    }
    let crossings = rig.crossings;
    rig.end(
        probes,
        "4 players in 2 cells",
        "each client has only the cells of its set, and every snapshot is the host's",
        classic && same && homes == [Some(A), Some(B), Some(B), Some(A)] && crossings == 6,
        &format!("everybody began in the classic form: {classic}; the clients have {sets:?} cells; {crossings} crossings"),
    );
}

/// The companions follow the first player. Nobody else can tell them to stay behind.
fn solo(probes: &mut Probes) {
    let mut rig = Rig::new(two_and_one(2, [3, 3, 0], AddedInterest::default()), |_| {});
    rig.gather(2);
    for seat in 0..2 {
        rig.wait_live(seat, B);
    }
    rig.walk(1, B);
    let mut found = Vec::new();
    for (seat, on) in [(1, true), (0, true), (1, false), (0, false)] {
        rig.guests[seat].client.act(Action::Solo(on));
        rig.run(1.0);
        found.push([A, B].map(|cell| rig.world(cell).map(|world| world.solo)));
    }
    let asked = rig
        .recording()
        .ticks
        .iter()
        .flat_map(|tick| tick.input.actions());
    let asked = asked
        .filter(|(_, action)| matches!(action.bare(), Action::Solo(_)))
        .count();
    let expected = [false, true, true, false].map(|on| [Some(on); 2]);
    rig.end(
        probes,
        "the solo mode of the first player",
        "the second player turns it on and nothing changes, the first one turns it on in every cell, the second one cannot turn it off, and the first one can",
        found == expected && asked == 4,
        &format!("{asked} requests reached the world; the solo mode in the two cells after each of them: {found:?}"),
    );
}

fn pilot(probes: &mut Probes) {
    let mut ships = Vec::new();
    let mut rig = Rig::new(
        two_and_one(2, [3, 3, 13], AddedInterest::default()),
        |universe| {
            let space = universe.cell_mut(C).expect("it is active").snapshot();
            ships.extend(space.entities.iter().map(|entity| entity.id));
        },
    );
    rig.gather(2);
    let added = AddedInterest {
        crafts: [(Seat(0), ships[0])].into(),
        windows: [(Seat(0), vec![C])].into(),
        ..AddedInterest::default()
    };
    rig.add_interest(added);
    let live = rig.wait_live(0, C);
    rig.run(5.0);
    let seen = rig.guests[0].sees(C);
    let around = ships[1..].iter().filter(|ship| seen.contains(ship)).count();
    let craft = seen.contains(&ships[0]);
    let other = rig.guests[1].seen.sent_cells.contains(&C);
    rig.end(
        probes,
        "a pilot in an interior cell",
        "gets the craft and the 12 creatures that stand for ships around it, and nobody else does",
        craft && around == 12 && !other,
        &format!("the cell was live after {live:.2} s; craft {craft}, {around} ships, the other player got the cell: {other}"),
    );
}

/// The host tells the player in `seat` nothing of `secret`.
pub fn hides(seat: Seat, secret: &BTreeSet<SimId>) -> AddedInterest {
    AddedInterest {
        hidden: [(seat, Arc::new(secret.clone()))].into(),
        ..AddedInterest::default()
    }
}

/// Puts a visual effect without an end on every entity of `secret`, in the list
/// of effects of `cell`. So the tail of each of the cell's snapshots names them.
pub fn name_beside_rows(universe: &mut Universe, cell: CellId, secret: &BTreeSet<SimId>) {
    change_world(universe, cell, |world| {
        let effect = |(id, on): (u32, &SimId)| OnObject {
            id,
            on: *on,
            by: *on,
            visual: Visual {
                ms: u32::MAX,
                ..Visual::BLANK
            },
            since: 0,
        };
        world.visuals = (1..).zip(secret).map(effect).collect();
    });
}

/// Whether the host's newest world of `cell` still has what
/// `name_beside_rows` wrote.
pub fn names_beside_rows(rig: &Rig, cell: CellId, secret: &BTreeSet<SimId>) -> bool {
    let world = rig.world(cell).expect("the cell runs");
    world.visuals.iter().map(|effect| &effect.on).eq(secret)
}

fn hidden(probes: &mut Probes) {
    let mut secret = BTreeSet::new();
    let mut rig = Rig::new(
        two_and_one(2, [12, 12, 0], AddedInterest::default()),
        |universe| {
            for (cell, count) in [(A, 3), (B, 2)] {
                let snapshot = universe.cell_mut(cell).expect("it is active").snapshot();
                let creatures = snapshot
                    .entities
                    .iter()
                    .filter(|entity| entity.player.is_none());
                secret.extend(creatures.map(|entity| entity.id).take(count));
            }
            // The other player's character is the sixth.
            let first = universe.cell_mut(A).expect("it is active").snapshot();
            secret.extend(first.body(Seat(1)).map(|body| body.id));
            for cell in [A, B] {
                name_beside_rows(universe, cell, &secret);
            }
        },
    );
    rig.add_interest(hides(Seat(0), &secret));
    rig.join();
    rig.guests[0].seen.hidden = secret.clone();
    rig.gather(1);
    rig.wait_live(0, B);
    rig.wait_live(1, B);
    rig.walk(1, B);
    rig.walk(0, B);
    rig.walk(1, A);
    rig.walk(0, A);
    rig.run(2.0);
    let all = |guest: usize| -> BTreeSet<SimId> {
        let guest = &rig.guests[guest];
        [A, B].iter().flat_map(|cell| guest.sees(*cell)).collect()
    };
    let (mine, others) = (all(0), all(1));
    let kept_back: BTreeSet<SimId> = others.difference(&mine).copied().collect();
    let commands = rig.guests[0].client.saw_commands_of(Seat(1));
    let named = [A, B].map(|cell| names_beside_rows(&rig, cell, &secret));
    let quiet = hides_notices(&mut rig, A, &secret);
    rig.end(
        probes,
        "6 hidden entities",
        "their ids are in no row, no other part and no crossing of any snapshot, no command of a hidden character is sent, and none of their sounds and explosions",
        secret.len() == 6 && kept_back == secret && !commands && named == [true; 2] && quiet,
        &format!("the other player sees {} entities, this one {}; commands of the hidden character: {commands}; the host's worlds name them beside their rows: {named:?}; only the other player hears them: {quiet}", others.len(), mine.len()),
    );
}

fn joins_late(probes: &mut Probes) {
    let mut rig = Rig::new(two_and_one(3, [6, 6, 0], AddedInterest::default()), |_| {});
    rig.gather(2);
    rig.wait_live(0, B);
    rig.walk(0, B);
    let third = rig.join();
    let begun = rig.now;
    rig.wait_live(2, A);
    let took = rig.now.since(begun) as f64 / 1e6;
    let classic = rig.guests[third].client.had_classic();
    rig.wait_live(2, B);
    rig.walk(2, B);
    // It leaves in the second cell, and another player gets its seat. Neither
    // cell is ready for the character of that player before its client has it.
    rig.leave(third);
    let asked = rig.recording().ticks.len();
    let next = rig.join();
    rig.guests.swap(third, next);
    rig.wait_live(2, B);
    rig.wait_live(2, A);
    let same_seat = rig.guests[third].client.seat == Some(Seat(2));
    let ready: Vec<_> = (rig.recording().ticks[asked..].iter())
        .flat_map(|tick| tick.input.actions())
        .filter_map(|(seat, action)| match action {
            Action::CellReady { cell, ready } if *seat == Seat(2) => Some((*cell, *ready)),
            _ => None,
        })
        .collect();
    let in_order = ready.starts_with(&[(B, false), (A, false), (B, true)]);
    let home = rig.home(2);
    rig.walk(2, A);
    rig.end(
        probes,
        "a player joins later",
        "begins in the cell form with a keyframe, and plays; the next player in the seat does the same, and its character waits for its own client",
        !classic && same_seat && in_order && home == Some(B),
        &format!("had the cell of its character after {took:.2} s; a snapshot of the classic form: {classic}; the next player has the same seat: {same_seat}, begins in {home:?}, and its cells were ready as {ready:?}"),
    );
}

fn never_loads(probes: &mut Probes) {
    const SECONDS: f64 = 600.0;
    let mut rig = Rig::new(two_and_one(2, [2, 2, 0], AddedInterest::default()), |_| {});
    rig.gather(2);
    rig.guests[0].client.loads = Loads::Only(A);
    rig.wait_live(1, B);
    rig.guests[0].goal = Some(DOOR);
    rig.run(SECONDS);
    let home = rig.home(0);
    let at = rig.guests[0].along().unwrap_or(0.0);
    let there = rig.connection(0).is_some();
    let stats = rig.connection(0).map(|view| view.stats);
    rig.end(
        probes,
        "a client that never reports a cell",
        "its character stays on its side for 10 minutes, and the player is not removed",
        home == Some(A) && there && at > 105.0,
        &format!("in cell {home:?} at {at:.0} units, connected: {there}, {stats:?}"),
    );
}

/// A client says once that it has loaded a cell, and names the snapshot that it
/// had then. When the packet is lost, the message arrives after the client has
/// confirmed newer snapshots.
fn loads_on_a_bad_link(probes: &mut Probes) {
    const JOINS: u64 = 100;
    let is_live = |seed: &u64| {
        let mut setup = two_and_one(1, [6, 6, 1], AddedInterest::default());
        setup.link.seed = *seed;
        let mut rig = Rig::new(setup, |_| {});
        rig.compares = false;
        rig.gather(1);
        rig.until(30.0, |rig| rig.is_live(0, B)).is_some()
    };
    let live = (0..JOINS).filter(is_live).count();
    probes.check(
        "100 players load a cell on a bad link",
        "the cell is live for each of them",
        live == JOINS as usize,
        format!("live for {live} of {JOINS}"),
    );
}

fn wrong_checks(probes: &mut Probes) {
    let mut rig = Rig::new(
        two_and_one(2, [12, 12, 0], AddedInterest::default()),
        |_| {},
    );
    rig.gather(2);
    rig.guests[0].client.loads = Loads::WrongEpoch;
    rig.wait_live(1, B);
    rig.guests[0].goal = Some(DOOR);
    rig.run(5.0);
    let refused = !rig.is_live(0, B);
    rig.guests[0].client.loads = Loads::WrongCheck;
    let before = rig.connection(0).map_or(0, |view| view.stats.keyframes);
    rig.run(20.0);
    let keyframes = rig.connection(0).map_or(0, |view| view.stats.keyframes) - before;
    let home = rig.home(0);
    rig.guests[0].client.loads = Loads::After(0);
    let live = rig.wait_live(0, B);
    let there = rig.wait_for("the character is through", |rig| rig.home(0) == Some(B));
    rig.end(
        probes,
        "a client that reports a cell with a wrong check",
        "gets a new keyframe at most every 2 seconds, and its character waits until the check is right; a report with the epoch of another stay changes nothing",
        home == Some(A) && refused && (2..=10).contains(&keyframes),
        &format!("the wrong epoch was refused: {refused}; {keyframes} keyframes in 20 s; with a right check the cell was live after {live:.2} s and the character through after {there:.2} s more"),
    );
}

fn leaves(probes: &mut Probes) {
    let mut rig = Rig::new(two_and_one(2, [4, 4, 4], AddedInterest::default()), |_| {});
    rig.gather(2);
    rig.wait_live(0, B);
    let window = |cells: Vec<CellId>| AddedInterest {
        windows: [(Seat(0), cells)].into(),
        ..AddedInterest::default()
    };
    let has = |rig: &Rig| rig.guests[0].client.cells.cells.contains_key(&C);
    let mut epochs = Vec::new();
    let mut away = Vec::new();
    for _ in 0..3 {
        rig.add_interest(window(vec![C]));
        rig.wait_live(0, C);
        epochs.push(rig.guests[0].client.cells.cells[&C].ring.epoch());
        rig.add_interest(window(vec![]));
        away.push(rig.wait_for("the cell is gone", |rig| !has(rig)));
        rig.wait_for("the host stored the cell", |rig| {
            !rig.host.active().contains(&C)
        });
    }
    // A short look away changes nothing.
    rig.add_interest(window(vec![C]));
    rig.wait_live(0, C);
    rig.add_interest(window(vec![]));
    rig.run(3.0);
    rig.add_interest(window(vec![C]));
    let gone = rig.guests[0].client.gone.len();
    rig.run(8.0);
    let stays = rig.guests[0].client.gone.len() == gone && has(&rig);
    let in_time = away.iter().all(|away| (5.0..5.5).contains(away));
    rig.end(
        probes,
        "a cell leaves the set",
        "5 seconds after its reason ended; the next stay has a later epoch; a reason that comes back in time keeps the cell",
        in_time && stays && epochs.is_sorted_by(|a, b| a < b),
        &format!("gone after {away:.2?} s; epochs {epochs:?}; kept after a short look away: {stays}"),
    );
}

fn breaks(probes: &mut Probes) {
    let mut rig = Rig::new(
        two_and_one(2, [12, 12, 6], AddedInterest::default()),
        |_| {},
    );
    rig.gather(2);
    rig.wait_live(0, B);
    rig.wait_live(1, B);
    rig.walk(1, B);
    let (mut all, mut stood) = (true, true);
    let mut takes = Vec::new();
    for round in 0..4 {
        // The character walks, so something changes in every tick.
        rig.guests[1].goal = Some(if round % 2 == 0 { 0.0 } else { 200.0 });
        rig.run(0.3);
        rig.guests[0].client.send(&Message::Action(Action::Break));
        takes.push(rig.wait_for("everybody holds", |rig| {
            rig.guests.iter().all(|guest| guest.client.held.is_some())
        }));
        let tick = rig.host.tick();
        all &= has_all(&rig, tick);
        rig.run(1.0);
        stood &= rig.host.tick() == tick;
        // A break lets this one through. The world takes one tick for it.
        rig.guests[1].client.act(Action::SwitchWeapons);
        rig.run(1.0);
        stood &= rig.host.tick() == tick + 1;
        all &= has_all(&rig, tick + 1);
        rig.guests[0].client.send(&Message::Action(Action::Resume));
        rig.wait_for("everybody goes on", |rig| {
            rig.guests.iter().all(|guest| guest.client.held.is_none())
        });
        rig.run(0.5);
        stood &= rig.host.tick() > tick + 20;
    }
    rig.end(
        probes,
        "a break",
        "every client has the last state of all its cells before it holds, and again after an action that a break lets through",
        all && stood,
        &format!("the last state everywhere: {all}; the world stood still: {stood}; held after {takes:.2?} s"),
    );
}

/// Whether every client holds after `tick` and has the host's whole worlds.
fn has_all(rig: &Rig, tick: u64) -> bool {
    rig.guests.iter().all(|guest| {
        guest.client.held == Some(tick)
            && guest
                .client
                .cells
                .cells
                .keys()
                .all(|cell| (rig.world(*cell)).is_some_and(|world| guest.has_all_of(*cell, world)))
    })
}

fn installs(probes: &mut Probes) {
    let mut rig = Rig::new(
        two_and_one(2, [12, 12, 0], AddedInterest::default()),
        |_| {},
    );
    rig.gather(2);
    rig.wait_live(0, B);
    rig.wait_live(1, B);
    rig.walk(1, B);
    // The first one does not come.
    rig.begin_install();
    rig.run(1.0);
    let stood = rig.host.tick();
    rig.server.abandon_install(rig.now);
    rig.run(1.0);
    let went_on = rig.host.tick() > stood + 100 && rig.cells_of(0).len() == 2;
    rig.walk(1, A);
    rig.walk(1, B);

    rig.begin_install();
    rig.run(0.5);
    let tick = rig.host.tick();
    let mut second = two_and_one(2, [6, 6, 0], AddedInterest::default());
    // The new module's characters begin far from the doorway.
    let window = |seat| (Seat(seat), vec![B]);
    second.added.windows = [window(0), window(1)].into();
    second.cells[0].level = sim::determinism::proving_ground();
    for cell in &mut second.cells[1..] {
        cell.from = tick + 500;
    }
    rig.install(second);
    let classic = rig.wait_for("everybody plays in the classic form", |rig| {
        rig.guests
            .iter()
            .all(|guest| guest.client.plays() && !guest.client.switched)
    });
    let ended = !rig.server.in_cell_form() && rig.cells_of(0).is_empty();
    rig.wait_live(0, B);
    rig.wait_live(1, B);
    rig.run(3.0);
    rig.end(
        probes,
        "another module",
        "an install that is abandoned changes nothing; one that comes ends the cell form, and a second cell starts it again",
        went_on && ended,
        &format!("went on after the abandoned one: {went_on}; the classic form after {classic:.2} s: {ended}"),
    );
}
