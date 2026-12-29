//! Sessions in which something changes that seldom does: the origin of a cell,
//! the module, or the set of cells that a character is in. And the sessions
//! with one cell, for which nothing may change.

use std::collections::BTreeSet;

use net::probes::Probes;
use sim::interest::AddedInterest;
use sim::inventory::{Terms, Trade};
use sim::{
    CampaignIntent, Level, Seat, SimId, StepReason, TransitionRule, Universe, UniverseLoadPolicy,
};

use super::Session;
use super::rig::{Rig, Setup, open_space};
use super::sessions::{A, B, C, bad_link, hides, name_beside_rows, names_beside_rows, two_and_one};
use super::waits::hides_notices;
use crate::host::HostEvent;

/// Every session of this file with its name.
pub const SESSIONS: &[Session] = &[
    ("the origin of a cell moves", moved_origin),
    (
        "a character goes where a player does not look",
        out_of_sight,
    ),
    ("a script starts a module for everybody", new_module),
    ("a script starts a module for a group", group_move),
    ("a script starts a module where nobody can go", stays),
    ("a session with one cell", one_cell),
    ("a hidden player in a session with one cell", hidden_in_one),
];

fn moved_origin(probes: &mut Probes) {
    let mut ships = Vec::new();
    let mut setup = two_and_one(2, [3, 3, 13], AddedInterest::default());
    let steps = [[3, 0, 0], [-1, 2, 0], [0, -2, 1]];
    setup.moves = (0..)
        .zip(steps)
        .map(|(at, by)| (900 + 150 * at, C, by))
        .collect();
    let last = setup.moves[2].0;
    // An origin moves only when nothing is built in the cell.
    setup.cells[2].level = open_space();
    let mut rig = Rig::new(setup, |universe| {
        let space = universe.cell_mut(C).expect("it is active").snapshot();
        ships.extend(space.entities.iter().map(|entity| entity.id));
    });
    rig.gather(2);
    rig.add_interest(AddedInterest {
        crafts: [(Seat(0), ships[0])].into(),
        windows: [(Seat(0), vec![C])].into(),
        ..AddedInterest::default()
    });
    rig.wait_live(0, C);
    let early = rig.host.tick() < 900;
    let keyframes = |rig: &Rig| rig.guests[0].client.cells.cells[&C].keyframes;
    let before = keyframes(&rig);
    rig.wait_for("every origin moved", |rig| rig.host.tick() > last + 250);
    let more = keyframes(&rig) - before;
    let newest = rig.guests[0].client.cells.cells[&C].ring.newest();
    let frame = newest.expect("the cell is live").frame;
    let seen = rig.guests[0].sees(C);
    let around = ships.iter().filter(|ship| seen.contains(ship)).count();
    rig.end(
        probes,
        "the origin of a cell moves",
        "the pilot's client moves the cell in the same tick without a keyframe, and still has all 13 ships",
        early && frame.moved_steps == [2, 0, 1] && around == 13 && more == 0,
        &format!("moved by {:?} steps, {around} ships, {more} keyframes", frame.moved_steps),
    );
}

fn out_of_sight(probes: &mut Probes) {
    let cells = [(4, 0), (4, 500), (4, 500)];
    let mut rig = Rig::new(Setup::row(2, bad_link(), &cells), |_| {});
    rig.gather(2);
    rig.wait_live(0, B);
    rig.wait_live(1, B);
    let body = body_of(&rig, Seat(1));
    let mut gone = Vec::new();
    let mut back = Vec::new();
    for _ in 0..3 {
        rig.walk(1, B);
        let sees = |rig: &Rig| [A, B].map(|cell| rig.guests[0].sees(cell).contains(&body));
        back.push(rig.wait_for("the other player sees it", |rig| sees(rig) == [false, true]));
        rig.wait_live(1, C);
        rig.walk(1, C);
        gone.push(rig.wait_for("nobody sees it", |rig| sees(rig) == [false; 2]));
        rig.run(1.0);
    }
    let sent = rig.guests[0].seen.sent_cells.clone();
    rig.end(
        probes,
        "a character goes where a player does not look",
        "the other player gets only that it is gone from its cell, within half a second, and never the third cell",
        sent == BTreeSet::from([A, B]) && gone.iter().all(|after| *after < 0.5),
        &format!("gone after {gone:.2?} s, back after {back:.2?} s, the cells sent: {sent:?}"),
    );
}

/// The character of `seat`.
fn body_of(rig: &Rig, seat: Seat) -> SimId {
    let home = rig.home(seat.0).expect("the player has a character");
    let world = rig.world(home).expect("its cell runs");
    world.body(seat).expect("it is there").id
}

/// A script in the first cell calls `StartNewModule`.
fn starts_module(universe: &mut Universe, rule: TransitionRule) {
    universe.set_transition_rule(rule);
    let request = CampaignIntent::RequestStartNewModule {
        module: "m_next".into(),
        entry: Some("wp".into()),
    };
    assert!(universe.queue_cell_intent(A, request));
    universe.flush_pending_intents();
}

fn new_module(probes: &mut Probes) {
    let mut rig = Rig::new(two_and_one(2, [6, 6, 0], AddedInterest::default()), |_| {});
    rig.gather(2);
    rig.wait_live(1, B);
    rig.walk(1, B);
    rig.change(|universe| starts_module(universe, TransitionRule::Everybody));
    let mut stood = true;
    rig.wait_for("the host hears of it", |rig| {
        let starts = |event: &HostEvent| matches!(event, HostEvent::NewModule { module, .. } if module == "m_next");
        rig.host_events.iter().any(starts)
    });
    let tick = rig.host.tick();
    rig.run(1.0);
    stood &= rig.host.tick() == tick;
    rig.begin_install();
    let mut second = two_and_one(2, [6, 6, 0], AddedInterest::default());
    second.cells[0].level = sim::determinism::proving_ground();
    rig.install(second);
    rig.wait_for("everybody is in the new module", |rig| {
        rig.guests.iter().all(|guest| guest.client.plays())
    });
    rig.run(2.0);
    let went_on = rig.host.tick() > tick + 200;
    let told = rig.host_events.len();
    rig.end(
        probes,
        "a script starts a module for everybody",
        "the universe stands still, the host is told once, and both players go on in the new module",
        stood && went_on && told == 1,
        &format!("stood still: {stood}; went on: {went_on}; told {told} times"),
    );
}

fn group_move(probes: &mut Probes) {
    let mut rig = Rig::new(two_and_one(2, [6, 6, 0], AddedInterest::default()), |_| {});
    rig.gather(2);
    rig.wait_live(0, B);
    rig.wait_live(1, B);
    rig.walk(1, B);
    for guest in &mut rig.guests {
        for cell in guest.client.cells.cells.values_mut() {
            cell.longest_wait_us = 0;
        }
    }
    let begun = rig.host.tick();
    rig.change(|universe| starts_module(universe, TransitionRule::CallersCell));
    rig.run(4.0);
    let went_on = rig.host.tick() - begun;
    let refused = |rig: &Rig| {
        let is_refused = |event: &HostEvent| {
            matches!(event, HostEvent::Refused { module, why }
                if module == "m_next" && why.movers == [Seat(0)] && why.stay == [Seat(1)])
        };
        let all = rig.host_events.iter().all(is_refused);
        all.then_some(rig.host_events.len())
    };
    let once = refused(&rig) == Some(1);
    let waits = (rig.guests.iter()).flat_map(|guest| guest.client.cells.cells.values());
    let longest = waits.map(|cell| cell.longest_wait_us).max().unwrap_or(0) as f64 / 1e3;

    // Nobody hears of the request again. A trade that begins now goes on.
    let trades = |universe: &mut Universe| {
        universe.with_cell_script_state_mut(A, |state| state.trades.len())
    };
    rig.change(|universe| {
        let trade = Trade {
            store: 0,
            terms: Terms {
                markup: 100,
                markdown: 100,
                sells: true,
                buys: true,
            },
        };
        universe.with_cell_script_state_mut(A, |state| state.trades.insert(0, trade));
    });
    rig.walk(1, A);
    let there = rig.host.tick();
    rig.run(2.0);
    let forgotten =
        refused(&rig) == Some(1) && rig.host.tick() > there + 200 && rig.change(trades) == Some(1);

    // The script asks again, before and after the other player is gone.
    rig.walk(1, B);
    rig.change(|universe| starts_module(universe, TransitionRule::CallersCell));
    rig.run(1.0);
    let again = refused(&rig) == Some(2);
    rig.guests[1].line.cut = true;
    rig.wait_for("the other player is gone", |rig| {
        rig.connection(1).is_none()
    });
    rig.run(1.0);
    let still = refused(&rig) == Some(2);
    rig.change(|universe| starts_module(universe, TransitionRule::CallersCell));
    rig.run(1.0);
    let goes = matches!(rig.host_events.last(), Some(HostEvent::NewModule { .. }));
    let events = std::mem::take(&mut rig.host_events);
    rig.end(
        probes,
        "a script starts a module for a group",
        "the host gets a clear error for each request, all players stay, nobody waits longer than 200 ms for a snapshot, and only a request that is made when the other player is gone moves the group",
        once && (498..=502).contains(&went_on) && longest < 200.0 && forgotten && again && still && goes,
        &format!("{went_on} ticks in 4 s; the longest wait for a snapshot {longest:.0} ms; once: {once}, forgotten: {forgotten}, again: {again}, nothing when the other player left: {still}, a new module after that: {goes}; {events:?}"),
    );
}

/// The host of a server lets nobody go (`UniverseHost::stay`), whomever the script would move.
fn stays(probes: &mut Probes) {
    for (rule, whom) in [
        (TransitionRule::Everybody, "everybody"),
        (TransitionRule::CallersGroup, "the caller's group"),
    ] {
        let mut rig = Rig::new(two_and_one(1, [6, 6, 0], AddedInterest::default()), |_| {});
        rig.host = rig.host.stay();
        rig.gather(1);
        let begun = rig.host.tick();
        rig.change(|universe| starts_module(universe, rule));
        rig.run(2.0);
        let went_on = rig.host.tick() - begun;
        let waits = rig.change(|universe| universe.module_transitions().len());
        let is_over = rig.host.is_over();
        let events = std::mem::take(&mut rig.host_events);
        let is_refused =
            matches!(&events[..], [HostEvent::Refused { module, .. }] if module == "m_next");
        rig.end(
            probes,
            &format!("a script starts a module for {whom} where nobody can go"),
            "the only player stays, the universe goes on at its usual speed, the host refuses the module once, and nobody waits for it any longer",
            went_on > 240 && waits == 0 && is_refused && !is_over,
            &format!("{went_on} ticks in 2 s; {waits} requests wait; the host has ended: {is_over}; {events:?}"),
        );
    }
}

fn one_cell(probes: &mut Probes) {
    let mut rig = Rig::new(Setup::row(3, bad_link(), &[(24, 0)]), |_| {});
    rig.gather(2);
    for goal in [100.0, -150.0, 150.0, -60.0] {
        for guest in &mut rig.guests {
            guest.goal = Some(goal);
        }
        rig.run(2.5);
    }
    rig.gather(1);
    rig.run(3.0);
    let classic = (rig.guests.iter())
        .all(|guest| !guest.client.switched && guest.client.cells.cells.is_empty());

    // The same inputs in a universe of one cell without a host.
    let recording = rig.recording();
    let head = &recording.initial_head;
    let loaded = Universe::from_head(head, |_| Level::arena(), UniverseLoadPolicy::default());
    let mut plain = loaded.expect("it loads").universe;
    plain.set_portals_wait(false);
    let differ = (recording.ticks.iter())
        .filter(|then| {
            let step = plain.step(then.tick, &then.input, then.msec, StepReason::Authority);
            step.universe_hash() != then.universe_hash
        })
        .count();
    let own = (recording.ticks.iter()).any(|then| {
        let ready = |action: &(Seat, sim::action::Action)| {
            matches!(action.1, sim::action::Action::CellReady { .. })
        };
        then.input.actions().iter().any(ready)
    });
    rig.end(
        probes,
        "a session with one cell",
        "every packet is the one of `stepped_shared`, every tick has the hash of a universe without a host, and no `CellReady` is stepped",
        classic && differ == 0 && !own,
        &format!("only the classic form: {classic}; {differ} other hashes; a `CellReady`: {own}"),
    );
}

fn hidden_in_one(probes: &mut Probes) {
    let mut secret = BTreeSet::new();
    let mut rig = Rig::new(Setup::row(2, bad_link(), &[(12, 0)]), |universe| {
        let first = universe.cell_mut(A).expect("it is active").snapshot();
        let creature = first.entities.iter().find(|entity| entity.player.is_none());
        secret.extend(creature.map(|entity| entity.id));
        secret.extend(first.body(Seat(1)).map(|body| body.id));
        name_beside_rows(universe, A, &secret);
    });
    // The two servers are not told the same.
    rig.mirror = None;
    rig.add_interest(hides(Seat(0), &secret));
    rig.join();
    rig.guests[0].seen.hidden = secret.clone();
    rig.gather(1);
    for goal in [100.0, -150.0, 60.0] {
        for guest in &mut rig.guests {
            guest.goal = Some(goal);
        }
        rig.run(2.5);
    }
    let seen = |guest: usize| -> BTreeSet<SimId> {
        let newest = rig.guests[guest].client.newest_classic();
        let entities = newest.iter().flat_map(|snapshot| &snapshot.entities);
        entities.map(|entity| entity.id).collect()
    };
    let (mine, others) = (seen(0), seen(1));
    let kept_back: BTreeSet<SimId> = others.difference(&mine).copied().collect();
    let commands = rig.guests[0].client.saw_commands_of(Seat(1));
    let moves = rig.guests[0].along().is_some();
    let named = names_beside_rows(&rig, A, &secret);
    let quiet = hides_notices(&mut rig, A, &secret);
    rig.end(
        probes,
        "a hidden player in a session with one cell",
        "the other character and a creature are in no part of any snapshot, and neither are the other's commands, and none of their sounds and explosions is sent",
        secret.len() == 2 && kept_back == secret && !commands && moves && named && quiet,
        &format!("the other player sees {} entities, this one {}; commands of the hidden character: {commands}; the host's world names them beside their rows: {named}; only the other player hears them: {quiet}", others.len(), mine.len()),
    );
}
