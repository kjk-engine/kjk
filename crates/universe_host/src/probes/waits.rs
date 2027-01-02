//! Sessions in which a player, or the client of a player, waits for something:
//! for a snapshot that it rebuilds, for a cell that has no place yet, or for the
//! end of a break. And sessions with a cell that is too large to be sent.

use net::probes::Probes;
use net::session::cells_client::Loads;
use net::session::cells_rows::{MAX_CREATURES, TooLarge};
use net::session::msg::Message;
use net::session::probes::conditions;
use net::session::server::ServerEvent;
use sim::action::Action;
use sim::interest::AddedInterest;
use sim::notice::{Explosion, Sound};
use sim::{CellId, Seat, SimId, Universe};

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use super::Session;
use super::rig::{Rig, Setup, begins};
use super::sessions::{A, B, C, two_and_one};
use crate::host::HostEvent;
use crate::view::{Asks, Viewer};

/// Every session of this file with its name.
pub const SESSIONS: &[Session] = &[
    ("clients that need time for a snapshot", rebuilds),
    ("a doorway beside three windows", doorway_and_windows),
    ("a host without room for another cell", full_host),
    ("a client that stays in the classic form", stays_classic),
    ("cells with too many creatures", too_many),
    ("a cell with many doorways", many_doorways),
    ("a slow link in a break with actions", slow_in_a_break),
    ("a player who leaves in a break", leaves_in_a_break),
    ("new gates in a quiet cell", new_gates),
];

/// A link of 60 ms that loses nothing.
fn clean(mut setup: Setup) -> Setup {
    setup.link = conditions(60, 0, 0, 0);
    setup
}

fn rebuilds(probes: &mut Probes) {
    for rebuild_ms in [8, 100] {
        let setup = two_and_one(1, [12, 60, 0], AddedInterest::default());
        let mut rig = Rig::new(clean(setup), |_| {});
        rig.gather(1);
        rig.guests[0].client.rebuild_us = rebuild_ms * 1_000;
        let keyframes = |rig: &Rig| {
            let cells = &rig.guests[0].client.cells.cells;
            cells.get(&B).map_or(0, |cell| cell.keyframes)
        };
        rig.wait_for("the first snapshot", |rig| keyframes(rig) > 0);
        rig.wait_live(0, B);
        let now = rig.now;
        rig.guests[0].client.cells.watch(now, B);
        rig.run(4.0);
        let once = keyframes(&rig);
        let longest = rig.guests[0].client.cells.cells[&B].longest_wait_us as f64 / 1e3;
        // The host believes a client that has nothing and does not rebuild.
        rig.guests[0].client.lose(B);
        let again = rig.wait_for("another keyframe", |rig| keyframes(rig) > once);
        // The client could not use what came before it.
        rig.guests[0].client.cells.errors.remove("no baseline");
        rig.end(
            probes,
            &format!("a client that needs {rebuild_ms} ms to rebuild its first snapshot of a cell"),
            "gets one keyframe and then a snapshot at least every 100 ms, and another keyframe within a second when it really has none",
            once == 1 && longest < 100.0 && again < 1.0,
            &format!("{once} keyframes in 4 s, the longest wait {longest:.0} ms, another one after {again:.2} s"),
        );
    }
}

fn doorway_and_windows(probes: &mut Probes) {
    let mut setup = Setup::row(1, conditions(60, 0, 0, 0), &[(2, 0); 5]);
    setup.portals.truncate(1);
    let windows = [2, 3, 4].map(CellId);
    setup.added.windows = [(Seat(0), windows.into())].into();
    let mut rig = Rig::new(setup, |_| {});
    rig.gather(1);
    rig.guests[0].goal = Some(-1_500.0);
    for window in windows {
        rig.wait_live(0, window);
    }
    let took = rig.walk(0, B);
    rig.end(
        probes,
        "a doorway beside three windows",
        "a player who sees three cells through windows still goes through a doorway",
        true,
        &format!("in the other cell after {took:.2} s"),
    );
}

fn full_host(probes: &mut Probes) {
    let mut setup = Setup::row(2, conditions(60, 0, 0, 0), &[(2, 0), (2, 0), (2, 0)]);
    setup.room = 2;
    let mut rig = Rig::new(setup, |_| {});
    rig.gather(2);
    rig.wait_live(1, B);
    rig.walk(1, B);
    // Both cells have a character, so the third one has to wait.
    rig.guests[1].goal = Some(begins(C));
    rig.run(4.0);
    let waits = rig.home(1) == Some(B) && !rig.host.active().contains(&C);
    // Now the first cell is only near, and goes.
    rig.walk(0, B);
    let took = rig.walk(1, C);
    let gone = !rig.host.active().contains(&A);
    rig.guests[0].goal = Some(begins(A));
    rig.run(4.0);
    let told: Vec<_> = (rig.host_events.iter())
        .map(|event| match event {
            HostEvent::NoRoom { seat, cell } => Some((*seat, *cell)),
            _ => None,
        })
        .collect();
    rig.end(
        probes,
        "a host without room for another cell",
        "the host says once who waits for which cell, and stores a cell that is only near as soon as there is one",
        waits && gone && told == [Some((Seat(1), C)), Some((Seat(0), A))],
        &format!("waited: {waits}; went through {took:.2} s after there was room; the first cell was stored: {gone}; events {told:?}"),
    );
}

fn stays_classic(probes: &mut Probes) {
    let mut setup = clean(two_and_one(2, [0, 0, 12], AddedInterest::default()));
    setup.portals.clear();
    // Nothing moves in this level.
    setup.cells[0].level = sim::determinism::proving_ground();
    setup.added.windows = [(Seat(0), vec![C])].into();
    let mut rig = Rig::new(setup, |_| {});
    rig.gather(2);
    // The host takes the first commands of the cell form as the client's word
    // that it uses that form.
    rig.guests[1].client.silent = true;
    rig.wait_live(0, C);
    rig.run(3.0);
    let now = rig.now;
    rig.guests[0].client.cells.watch(now, C);
    let rebuilt = |rig: &Rig| rig.guests[0].client.cells.cells[&C].rebuilt;
    let before = rebuilt(&rig);
    rig.run(10.0);
    let rate = f64::from(rebuilt(&rig) - before) / 10.0;
    let longest = rig.guests[0].client.cells.cells[&C].longest_wait_us as f64 / 1e3;
    let silent = &mut rig.guests[1].client;
    let mut cells = silent.cells.cells.values();
    let classic = cells.all(|cell| cell.rebuilt == 0) && silent.newest_classic().is_some();
    // It confirms nothing, so it has forgotten the old base that the host uses.
    silent.cells.errors.remove("no baseline");
    let classic = classic && rig.connection(1).is_some();
    rig.end(
        probes,
        "a client that stays in the classic form",
        "in a cell where nothing happens does not change how often another player gets a busy cell, which is 62.5 times in a second",
        classic && rate > 60.0 && longest < 40.0,
        &format!("it stays in the classic form: {classic}; {rate:.1} snapshots in a second, the longest wait {longest:.0} ms"),
    );
}

/// Puts one creature more into `cell` than a cell can have.
fn crowd(universe: &mut Universe, cell: CellId) {
    for at in 0..=MAX_CREATURES {
        let [column, row] = [at % 20, at / 20].map(|at| at as f32 * 60.0);
        let place = [column - 600.0, row + 400.0, 40.0];
        let id = universe.spawn_npc_in_cell(cell, "CROWD", "n_crowd", place, 50, 0);
        id.expect("ids are left");
    }
}

fn too_many(probes: &mut Probes) {
    let added = AddedInterest {
        windows: [(Seat(0), vec![C])].into(),
        ..AddedInterest::default()
    };
    // The player has a body in the first cell only.
    let setup = clean(two_and_one(1, [2; 3], added));
    let mut rig = Rig::new(setup, |universe| crowd(universe, C));
    rig.gather(1);
    rig.wait_live(0, B);
    rig.run(2.0);
    let refused: Vec<_> = (rig.server_events.iter())
        .filter_map(|event| match event {
            ServerEvent::CellRefused { cell, why } => Some((*cell, *why)),
            _ => None,
        })
        .collect();
    let why = TooLarge::Creatures(MAX_CREATURES + 1);
    let is_refused = refused == [(C, why)] && !rig.is_live(0, C);

    // The player's own cell gets too many later, and then a new portal.
    rig.change(|universe| crowd(universe, A));
    rig.run(1.0);
    rig.change(|universe| {
        let mut spec = universe.portals()[0].spec.clone();
        (spec.id, spec.open) = (9, false);
        universe.add_portal(spec).expect("it is allowed");
    });
    rig.run(1.0);
    let rebuilt = |rig: &Rig| {
        let cells = &rig.guests[0].client.cells.cells;
        cells.get(&A).map_or(0, |cell| cell.rebuilt)
    };
    let before = rebuilt(&rig);
    rig.run(1.0);
    let more = rebuilt(&rig) - before;
    rig.end(
        probes,
        "cells with too many creatures",
        "one with 201 creatures is refused when it begins to run, and one that gets them later is still sent after its portals changed",
        is_refused && more > 30,
        &format!("refused: {refused:?}; {more} snapshots of the own cell in a second"),
    );
}

fn many_doorways(probes: &mut Probes) {
    let setup = clean(two_and_one(1, [2; 3], AddedInterest::default()));
    let mut rig = Rig::new(setup, |_| {});
    rig.gather(1);
    rig.wait_live(0, B);
    let (all, told) = rig.change(|universe| {
        let way = universe.portals()[0].spec.clone();
        for nth in 0..12_u8 {
            // Closed doorways, one behind the other, and all of them far from the player.
            let mut spec = way.clone();
            (spec.id, spec.open) = (100 + u32::from(nth), false);
            for place in [
                &mut spec.a_to_b_min_units,
                &mut spec.a_to_b_max_units,
                &mut spec.b_to_a_min_units,
                &mut spec.b_to_a_max_units,
            ] {
                place[1] += 1_000.0 + 300.0 * f32::from(nth);
            }
            universe.add_portal(spec).expect("it is allowed");
        }
        let cells = universe.active_cell_ids().into_iter();
        let snapshots: BTreeMap<_, _> = cells
            .filter_map(|cell| Some((cell, Arc::new(universe.cell_mut(cell)?.snapshot()))))
            .collect();
        let asks = Asks {
            seats: vec![Seat(0)],
            ..Asks::default()
        };
        let view = Viewer::default().look(universe, &snapshots, false, &asks);
        let told: Vec<u32> = view.portals.iter().map(|portal| portal.spec.id).collect();
        (universe.portals().len(), told)
    });
    rig.run(1.0);
    let is_refused =
        (rig.server_events.iter()).any(|event| matches!(event, ServerEvent::CellRefused { .. }));
    rig.walk(0, B);
    rig.walk(0, A);
    let closest: Vec<u32> = [1].into_iter().chain(100..107).collect();
    rig.end(
        probes,
        "a cell with many doorways",
        "the player is told the 8 that are closest to the character, and goes through the doorway as before",
        all == 13 && told == closest && !is_refused,
        &format!("the cell has {all} doorways, and the player is told {told:?}; the cell was refused: {is_refused}"),
    );
}

/// The first player asks for a break, and everybody holds.
fn begin_break(rig: &mut Rig) {
    rig.guests[0].client.send(&Message::Action(Action::Break));
    rig.wait_for("everybody holds", |rig| {
        rig.guests.iter().all(|guest| guest.client.held.is_some())
    });
}

/// The first player ends the break, and everybody goes on.
fn end_break(rig: &mut Rig) {
    rig.guests[0].client.send(&Message::Action(Action::Resume));
    rig.wait_for("everybody goes on", |rig| {
        let mut guests = rig.guests.iter().filter(|guest| !guest.line.cut);
        guests.all(|guest| guest.client.held.is_none())
    });
}

fn slow_in_a_break(probes: &mut Probes) {
    const ROUNDS: u32 = 50;
    let setup = clean(two_and_one(2, [80, 0, 0], AddedInterest::default()));
    let mut rig = Rig::new(setup, |_| {});
    rig.gather(1);
    // The second player has a slow link.
    rig.link.rate_bps = Some(200_000);
    rig.join();
    rig.wait_live(1, B);
    // The host sends differences to a keyframe before the client has it.
    rig.guests[1].client.cells.errors.remove("no baseline");
    begin_break(&mut rig);
    // Each action that a break lets through is one more tick.
    let newest = |rig: &Rig| {
        let cell = rig.guests[1].client.cells.cells.get(&A);
        cell.and_then(|cell| Some(cell.ring.newest()?.state.tick))
    };
    let mut states = BTreeSet::new();
    let begun = rig.host.tick();
    for _ in 0..ROUNDS {
        rig.guests[0].client.act(Action::SwitchWeapons);
        rig.run(0.1);
        states.extend(newest(&rig).filter(|tick| *tick > begun));
    }
    let tick = rig.host.tick();
    let took = rig.wait_for("the last state", |rig| {
        rig.guests[1].client.held == Some(tick) && newest(rig) == Some(tick)
    });
    end_break(&mut rig);
    rig.end(
        probes,
        "a slow link in a break with actions",
        "the client still gets new states while another player asks for something 10 times in a second, and the last one soon after that",
        tick == begun + u64::from(ROUNDS) && states.len() >= 20 && took < 1.0,
        &format!("{} ticks in the break, {} new states during them, the last one after {took:.2} s", tick - begun, states.len()),
    );
}

fn leaves_in_a_break(probes: &mut Probes) {
    let setup = clean(two_and_one(2, [6, 6, 0], AddedInterest::default()));
    let mut rig = Rig::new(setup, |_| {});
    rig.gather(2);
    rig.wait_live(1, B);
    begin_break(&mut rig);
    let holster = |rig: &mut Rig| {
        for _ in 0..5 {
            rig.guests[1].client.act(Action::Holster);
        }
    };
    // The world takes a tick for the last one, so the others wait at the host's
    // loop. What comes later waits at the server.
    holster(&mut rig);
    rig.guests[1].client.act(Action::SwitchWeapons);
    rig.run(0.5);
    let at_the_host = rig.host.waiting();
    holster(&mut rig);
    rig.run(0.5);
    let begun = rig.recording().ticks.len();
    rig.leave(1);
    let next = rig.join();
    rig.wait_for("the next player has the seat", |rig| {
        rig.guests[next].client.seat == Some(Seat(1))
    });
    end_break(&mut rig);
    rig.wait_live(1, B);
    rig.guests[next].client.act(Action::SwitchWeapons);
    rig.run(1.0);
    let made: Vec<&Action> = (rig.recording().ticks[begun..].iter())
        .flat_map(|tick| tick.input.actions())
        .filter(|(seat, _)| *seat == Seat(1))
        .map(|(_, action)| match action {
            Action::InCell { action, .. } => action,
            other => other,
        })
        .collect();
    let count = |what: Action| made.iter().filter(|action| ***action == what).count();
    let (old, new) = (count(Action::Holster), count(Action::SwitchWeapons));
    rig.end(
        probes,
        "a player who leaves in a break",
        "nothing that this player still asked for is done by the next player in the seat, whose own actions are done",
        at_the_host == 5 && old == 0 && new == 1,
        &format!("{at_the_host} actions waited at the host and 5 at the server; the next player did {old} of them and {new} own"),
    );
}

fn new_gates(probes: &mut Probes) {
    let mut setup = clean(two_and_one(1, [0; 3], AddedInterest::default()));
    // Nothing moves in this level.
    for cell in &mut setup.cells[..2] {
        cell.level = sim::determinism::proving_ground();
    }
    let mut rig = Rig::new(setup, |_| {});
    rig.gather(1);
    let window = |cells: Vec<CellId>| AddedInterest {
        windows: [(Seat(0), cells)].into(),
        ..AddedInterest::default()
    };
    let gates = |rig: &Rig| rig.guests[0].client.universe.gates.len();
    let mut waits = Vec::new();
    for round in 0..6 {
        // The client has the other cell when nothing happens there any more. So
        // only the gate is new. Each round comes at another place among the
        // sends, which go every 16 ms.
        rig.guests[0].client.loads = Loads::After(1_000_000 + round * 16_000);
        rig.add_interest(window(vec![B]));
        rig.wait_live(0, B);
        waits.push(rig.wait_for("the gate opens", |rig| gates(rig) == 1));
        rig.add_interest(window(vec![]));
        rig.wait_for("the gate closes", |rig| gates(rig) == 0);
    }
    let longest = waits.iter().copied().fold(0.0, f64::max);
    rig.end(
        probes,
        "new gates in a quiet cell",
        "the client knows within 100 ms on a link of 60 ms that its character can go through a doorway",
        longest < 0.1,
        &format!("after {waits:.3?} s"),
    );
}

/// Tells the first two players of a sound and an explosion of every entity in
/// `secret`, and of a sound of the first player's character. Returns whether
/// the first player hears only the last one, and the second player everything.
pub fn hides_notices(rig: &mut Rig, cell: CellId, secret: &BTreeSet<SimId>) -> bool {
    let world = rig.world(cell).expect("the cell runs");
    let own = world.body(Seat(0)).expect("it is there").id;
    let before: Vec<usize> = (rig.guests.iter())
        .map(|guest| guest.client.notices.len())
        .collect();
    for seat in [0, 1].map(Seat) {
        for id in secret.iter().chain([&own]) {
            let sound = Sound::new(id.0, "a_sound");
            rig.server.tell_in_cell(seat, cell, Message::Sound(sound));
            rig.run(0.05);
        }
        for id in secret {
            let explosion = Explosion::new(id.0, 0, [0.0; 3]);
            rig.server.explosion(seat, explosion);
            rig.run(0.05);
        }
    }
    rig.run(0.5);
    let heard = |guest: usize, id: SimId| {
        let new = rig.guests[guest].client.notices[before[guest]..].iter();
        new.filter(|(.., told)| is_about(told, id)).count()
    };
    let of_secret = |guest| {
        let heard = secret.iter().map(|id| heard(guest, *id));
        heard.collect::<Vec<_>>()
    };
    let both = vec![2; secret.len()];
    of_secret(0).iter().all(|times| *times == 0)
        && of_secret(1) == both
        && [0, 1].map(|guest| heard(guest, own)) == [1, 1]
}

/// Whether the notice `told` of a client is about the entity `id`.
pub fn is_about(told: &str, SimId(id): SimId) -> bool {
    let names = [format!("object: {id},"), format!("mine: {id},")];
    names.iter().any(|name| told.contains(name))
}
