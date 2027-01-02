//! Sessions in which players go to another module while the universe runs on
//! (`Universe::set_moves_players`), and one in which the caller holds the game.

use std::collections::BTreeSet;
use std::sync::Arc;

use net::probes::Probes;
use sim::action::Action;
use sim::{CampaignIntent, CellId, Seat, TransitionRule, Universe};

use super::Session;
use super::modules::{NEUTRAL, creature, module, plain};
use super::rig::{Rig, Setup};
use super::sessions::{A, B, C, bad_link};
use crate::host::HostEvent;

/// Every session of this file with its name.
pub const SESSIONS: &[Session] = &[
    ("everybody goes to another module", everybody),
    ("the players of one cell go to another module", one_cell),
    ("a group goes to another module", one_group),
    ("a module that the game does not have", no_module),
    ("a held game", held),
];

/// Three modules that are far apart, for `seats` players who begin in the first one. Nothing
/// leads from one to another.
fn modules(seats: u8) -> Setup {
    let mut setup = Setup::row(seats, bad_link(), &[(0, 0), (0, 0), (0, 0)]);
    setup.portals.clear();
    for (nth, cell) in setup.cells.iter_mut().enumerate() {
        let someone = creature("someone", 41, NEUTRAL, [20.0, 20.0, 0.0]);
        let floor = ([-50.0; 2], [50.0; 2], 0.0);
        cell.level = module(plain(0.0), &name(CellId(nth as u32)), floor, vec![someone]);
    }
    setup
}

fn name(cell: CellId) -> String {
    format!("m_{}", cell.0)
}

/// A script in the cell `from` calls `StartNewModule`. It is a fault when the cell does not run.
fn asks(rig: &mut Rig, from: CellId, rule: TransitionRule, module: &str) {
    let request = CampaignIntent::RequestStartNewModule {
        module: module.into(),
        entry: None,
    };
    let asked = rig.change(|universe| {
        universe.set_transition_rule(rule);
        let asked = universe.queue_cell_intent(from, request);
        universe.flush_pending_intents();
        asked
    });
    if !asked {
        let active = rig.host.active().clone();
        rig.fault(format!(
            "no script of {from:?} can ask for {module}, because only {active:?} run"
        ));
    }
}

fn begun(seats: u8) -> Rig {
    let mut rig = Rig::new(modules(seats), |universe| universe.set_moves_players(true));
    rig.gather(seats.into());
    rig
}

fn homes(rig: &Rig) -> Vec<Option<CellId>> {
    (0..rig.guests.len() as u8)
        .map(|seat| rig.home(seat))
        .collect()
}

/// Waits until the players in `movers` are in `to`, and gives how many ticks the universe took and
/// how many seconds passed until then. When they do not come, the session says why they wait.
fn go(rig: &mut Rig, movers: &[u8], to: CellId) -> (u64, f64) {
    let from = rig.host.tick();
    let are_there = |rig: &Rig| movers.iter().all(|seat| rig.home(*seat) == Some(to));
    let took = rig.wait_for("they are in the other module", are_there);
    let ticks = rig.host.tick() - from;
    if !are_there(rig) {
        let (wait, wanted) = rig.change(|universe| {
            let wait: Vec<String> = (universe.module_transitions().iter())
                .map(|waiting| format!("{waiting:?} of {:?}", universe.movers(waiting)))
                .collect();
            (wait, universe.wanted_modules())
        });
        let active = rig.host.active().clone();
        let have: Vec<u8> = (movers.iter().copied())
            .filter(|seat| rig.is_live(*seat, to))
            .collect();
        let homes = homes(rig);
        rig.fault(format!(
            "the players {movers:?} should be in {to:?} and are in {homes:?}. {active:?} run. They wait for {wait:?}, the universe wants {wanted:?}, and the clients of {have:?} have the cell"
        ));
    }
    (ticks, took)
}

/// Whether the host was told of no module that it has to install, and of none that is missing.
fn is_quiet(rig: &Rig) -> bool {
    rig.host_events.is_empty()
}

fn everybody(probes: &mut Probes) {
    let mut rig = begun(3);
    asks(&mut rig, A, TransitionRule::Everybody, "m_1");
    let (ticks, there) = go(&mut rig, &[0, 1, 2], B);
    rig.run(2.0);
    // They come back into the module that was stored meanwhile.
    let stored = rig.wait_for("the first module is stored", |rig| {
        !rig.host.active().contains(&A)
    });
    asks(&mut rig, B, TransitionRule::Everybody, "M_0");
    let (_, back) = go(&mut rig, &[0, 1, 2], A);
    rig.run(2.0);
    let quiet = is_quiet(&rig);
    let live = (0..3).all(|seat| rig.is_live(seat, A));
    // A tick takes 8 ms. The players wait for their clients, and the universe does not.
    let went_on = ticks as f64 >= there * 100.0;
    rig.end(
        probes,
        "everybody goes to another module",
        "the three players change into the module and later back into the first one, the universe does not stand still, and no module is installed",
        quiet && live && went_on,
        &format!("there after {there:.2} s and {ticks} ticks; stored after {stored:.2} s; back after {back:.2} s; nothing for the host: {quiet}"),
    );
}

fn one_cell(probes: &mut Probes) {
    let mut rig = begun(3);
    asks(&mut rig, A, TransitionRule::Everybody, "m_1");
    go(&mut rig, &[0, 1, 2], B);
    // The first group goes on to the third module. Then the cells ask at the same time.
    group(&mut rig, B, &[1, 2]);
    asks(&mut rig, B, TransitionRule::CallersGroup, "m_2");
    rig.run(6.0);
    let apart = homes(&rig);
    let first = rig.home(0).unwrap_or(B);
    asks(&mut rig, first, TransitionRule::CallersCell, "m_0");
    let gone: Vec<u8> = (0..3)
        .filter(|seat| apart[usize::from(*seat)] == Some(first))
        .collect();
    go(&mut rig, &gone, A);
    rig.run(2.0);
    let now = homes(&rig);
    let stay = (0..3).filter(|seat| !gone.contains(seat));
    let stayed = stay.into_iter().all(|seat| {
        let seat = usize::from(seat);
        now[seat] == apart[seat] && apart[seat] != Some(first)
    });
    let quiet = is_quiet(&rig);
    rig.end(
        probes,
        "the players of one cell go to another module",
        "only the players in the cell of the script go, and the others stay in their module",
        stayed && quiet && !gone.is_empty() && gone.len() < 3,
        &format!("before: {apart:?}, those who went: {gone:?}, after: {now:?}; nothing for the host: {quiet}"),
    );
}

/// The players in `seats`, who are in `cell`, are one group. It is a fault when one of them is
/// not there.
fn group(rig: &mut Rig, cell: CellId, seats: &[u8]) {
    let grouped = rig.change(|universe| join_in_group(universe, cell, seats));
    if let Err(why) = grouped {
        let homes = homes(rig);
        rig.fault(format!(
            "{seats:?} cannot be a group in {cell:?}: {why}. The players are in {homes:?}"
        ));
    }
}

fn join_in_group(universe: &mut Universe, cell: CellId, seats: &[u8]) -> Result<(), String> {
    let world = universe.cell_mut(cell).ok_or("the cell does not run")?;
    let world = world.snapshot();
    let bodies: Vec<u32> = (seats.iter())
        .map(|seat| {
            let body = world.body(Seat(*seat)).map(|body| body.id.0);
            body.ok_or_else(|| format!("the player {seat} has no body there"))
        })
        .collect::<Result<_, _>>()?;
    universe.with_cell_script_state_mut(cell, |state| {
        let groups = &mut Arc::make_mut(&mut state.mods.factions).groups;
        groups.extend(bodies.into_iter().map(|body| (body, 7)));
    });
    Ok(())
}

fn one_group(probes: &mut Probes) {
    let mut rig = begun(4);
    // The characters stand beside each other along x. A script that belongs to nobody is about
    // the player who is closest to it, and otherwise about the first one.
    group(&mut rig, A, &[0, 2]);
    rig.run(0.5);
    asks(&mut rig, A, TransitionRule::CallersGroup, "m_1");
    let (ticks, took) = go(&mut rig, &[0, 2], B);
    rig.run(2.0);
    let apart = homes(&rig);
    // Those who stayed have no group, so one of them goes alone.
    asks(&mut rig, A, TransitionRule::CallersGroup, "m_2");
    go(&mut rig, &[1], C);
    rig.run(2.0);
    let alone = homes(&rig);
    let quiet = is_quiet(&rig);
    rig.end(
        probes,
        "a group goes to another module",
        "a script moves the two players of the caller's group, the two others stay, and a player without a group goes alone",
        apart == [Some(B), Some(A), Some(B), Some(A)]
            && alone == [Some(B), Some(C), Some(B), Some(A)]
            && quiet,
        &format!("after {took:.2} s and {ticks} ticks: {apart:?}; then: {alone:?}; nothing for the host: {quiet}"),
    );
}

fn no_module(probes: &mut Probes) {
    let mut rig = begun(2);
    let from = rig.host.tick();
    asks(&mut rig, A, TransitionRule::Everybody, "m_missing");
    rig.run(2.0);
    let went_on = rig.host.tick() - from;
    // The host hears who waited, because it tells them why they stay.
    let told = |event: &HostEvent| {
        let waited = [Seat(0), Seat(1)];
        matches!(event, HostEvent::NoModule { module, seats } if module == "m_missing" && *seats == waited)
    };
    let told = rig.host_events.iter().filter(|event| told(event)).count();
    let stayed = homes(&rig) == [Some(A), Some(A)];
    // The players can walk again, and another module still works.
    let before = rig.guests[0].along().unwrap_or(0.0);
    rig.guests[0].goal = Some(before + 60.0);
    rig.run(2.0);
    let walked = rig.guests[0].along().unwrap_or(0.0) - before;
    asks(&mut rig, A, TransitionRule::Everybody, "m_1");
    go(&mut rig, &[0, 1], B);
    let only = rig.host_events.len() == 1;
    rig.end(
        probes,
        "a module that the game does not have",
        "the host is told once which two players waited, both stay and can walk, and the next module works",
        told == 1 && only && stayed && walked > 30.0 && went_on > 200,
        &format!(
            "told {told} times, {went_on} ticks in 2 s, stayed: {stayed}, walked {walked:.0} units"
        ),
    );
}

fn held(probes: &mut Probes) {
    let mut rig = begun(1);
    let hold = |rig: &mut Rig, holds| rig.host.hold(rig.now, &mut rig.server, holds);
    hold(&mut rig, true);
    rig.run(0.2);
    let stood = rig.host.tick();
    rig.run(1.0);
    let still = rig.host.tick() - stood;
    rig.guests[0].client.act(Action::Holster);
    rig.run(1.0);
    let answered = rig.host.tick() - stood - still;
    let steps: BTreeSet<u64> = rig.recording().ticks.iter().map(|tick| tick.tick).collect();
    let every = steps.len() as u64 == steps.last().unwrap_or(&0) + 1 - steps.first().unwrap_or(&0);
    hold(&mut rig, false);
    let from = rig.host.tick();
    rig.run(1.0);
    let after = rig.host.tick() - from;
    rig.end(
        probes,
        "a held game",
        "the universe takes no tick while it is held, 4 ticks after an action of the player, and 125 in the first second after that",
        still == 0 && (4..=8).contains(&answered) && (115..=130).contains(&after) && every,
        &format!("{still} ticks in 1 s, {answered} after an action, {after} in 1 s after the hold; no tick is missing: {every}"),
    );
}
