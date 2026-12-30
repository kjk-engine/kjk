//! Portals that wait until a player's client has the cell behind them, as a
//! co-op host of Milestone 5 wants it.

use sim::action::Action;
use sim::combat::Fighter;
use sim::combat::grab::Grapple;
use sim::{
    CellFrame, CellId, Command, Level, PortalSpec, Seat, SimId, StepReason, TickInput,
    TransitionRule, Universe, UniverseHead, UniverseRecording, WorldConfig,
};

use crate::{
    A, B, arenas, avatar, commoner, edit, load, move_over, origin, portal, save, shot, step,
    universe, universe_with,
};

/// Inside the doorway in A, and next to the one in B.
const IN_DOORWAY: [f32; 3] = [120.0, 0.0, 40.0];
const NEXT_TO_DOORWAY: [f32; 3] = [-85.0, 0.0, 40.0];
/// In A, next to the doorway.
const NEXT_IN_A: [f32; 3] = [90.0, 0.0, 40.0];
/// In A, so far from the doorway that nobody there fights with whoever goes
/// through it.
const FAR: [f32; 3] = [-200.0, 0.0, 40.0];

/// Two cells with a doorway, whose portals wait for the clients when `waits`.
pub fn doorway(waits: bool, seats: u8) -> Universe {
    let mut universe = universe(&arenas(&[A, B]), seats);
    universe.add_portal(portal()).unwrap();
    universe.set_portals_wait(waits);
    universe
}

/// The host's word that the client of the first seat has `cell`.
pub fn ready(cell: CellId, ready: bool) -> TickInput {
    let mut input = TickInput::default();
    input.act(Seat(0), Action::CellReady { cell, ready });
    input
}

fn stand(universe: &mut Universe, cell: CellId, id: SimId, at: [f32; 3]) {
    edit(universe, cell, |snapshot| *origin(snapshot, id) = at);
}

/// Changes how `id` fights.
fn change_fighter(
    universe: &mut Universe,
    cell: CellId,
    id: SimId,
    change: impl FnOnce(&mut Fighter),
) {
    edit(universe, cell, |snapshot| {
        let body = (snapshot.entities.iter_mut()).find(|entity| entity.id == id);
        let fighter = body.and_then(|body| body.fighter.as_mut());
        change(fighter.expect("it can fight"));
    });
}

/// Lets the first character of `pair` grab the second one.
pub fn lock(universe: &mut Universe, cell: CellId, pair: [SimId; 2]) {
    let since = universe.campaign().clock.time_ms;
    for [id, partner] in [pair, [pair[1], pair[0]]] {
        change_fighter(universe, cell, id, |fighter| {
            fighter.grapple = Some(Grapple {
                partner,
                finisher: 1,
                grabber: id == pair[0],
                since,
                ..Grapple::BLANK
            });
        });
    }
}

/// Lets `id` follow the first player as a companion.
fn follow(universe: &mut Universe, cell: CellId, id: SimId) {
    let leader = Some(Seat(0));
    change_fighter(universe, cell, id, |fighter| fighter.mind.leader = leader);
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Who {
    Player,
    Creature,
    Companion,
}

/// A player's character goes through a doorway only when the player's client has
/// the cell behind it, and so does a companion that follows the character. A
/// creature without a player never waits, and nobody does when the host did not
/// ask for it.
#[test]
fn a_character_waits_until_its_client_has_the_cell() {
    for (waits, is_ready, who, goes) in [
        (false, false, Who::Player, true),
        (false, false, Who::Companion, true),
        (true, false, Who::Player, false),
        (true, true, Who::Player, true),
        (true, false, Who::Companion, false),
        (true, true, Who::Companion, true),
        (true, false, Who::Creature, true),
    ] {
        let mut universe = doorway(waits, 1);
        let player = avatar(&mut universe, Seat(0));
        let creature = commoner(&mut universe, A);
        if who == Who::Companion {
            follow(&mut universe, A, creature);
        }
        let (id, other) = match who {
            Who::Player => (player, creature),
            Who::Creature | Who::Companion => (creature, player),
        };
        stand(&mut universe, A, other, FAR);
        universe.step(1, &ready(B, is_ready), 8, StepReason::Authority);
        assert_eq!(universe.entity_cell(id), Some(A));
        stand(&mut universe, A, id, IN_DOORWAY);
        let crossings = step(&mut universe, 2).crossings;
        let case = format!("waits {waits}, ready {is_ready}, {who:?}");
        assert_eq!(
            universe.entity_cell(id),
            Some(if goes { B } else { A }),
            "{case}"
        );
        assert_eq!(crossings.len(), usize::from(goes), "{case}");
    }
}

/// A companion that stayed behind goes after its player's character, also when
/// the client has lost the cell again. And a character that waits is let through
/// as soon as the client has the cell.
#[test]
fn whoever_waits_goes_on_later() {
    let mut universe = doorway(true, 1);
    let player = avatar(&mut universe, Seat(0));
    let companion = commoner(&mut universe, A);
    follow(&mut universe, A, companion);
    for tick in 1..50 {
        stand(&mut universe, A, player, IN_DOORWAY);
        stand(&mut universe, A, companion, FAR);
        step(&mut universe, tick);
        assert_eq!(universe.seat_cell(Seat(0)), Some(A), "tick {tick}");
    }
    universe.step(50, &ready(B, true), 8, StepReason::Authority);
    assert_eq!(universe.seat_cell(Seat(0)), Some(B));
    stand(&mut universe, A, companion, IN_DOORWAY);
    universe.step(51, &ready(B, false), 8, StepReason::Authority);
    assert_eq!(universe.entity_cell(companion), Some(B));
}

/// A character that waits in a doorway loses as much health to shots as one that
/// stands in a closed doorway. A shot reaches the second place only when it
/// first flies through a part of the doorway's box.
#[test]
fn a_character_that_waits_can_be_hurt() {
    let lost = |open: bool, x: f32| {
        let mut universe = universe(&arenas(&[A, B]), 1);
        universe
            .add_portal(PortalSpec { open, ..portal() })
            .unwrap();
        universe.set_portals_wait(true);
        let player = avatar(&mut universe, Seat(0));
        let enemy = commoner(&mut universe, A);
        stand(&mut universe, A, player, [x, 0.0, 40.0]);
        // A shot stops only on an enemy or on the target of whoever shot.
        let target = Some(player);
        change_fighter(&mut universe, A, enemy, |fighter| fighter.target = target);
        for nearer in 0..8 {
            let base = [60.0 + 4.0 * nearer as f32, 0.0, 40.0];
            let shot = shot(enemy, base, [400.0, 0.0, 0.0]);
            assert!(universe.spawn_bolt_in_cell(A, shot).is_some());
        }
        let health = |universe: &mut Universe| {
            assert_eq!(universe.seat_cell(Seat(0)), Some(A));
            let snapshot = crate::snapshot(universe, A);
            let fighter = snapshot.get(player).and_then(|body| body.fighter.as_ref());
            fighter.expect("it can fight").hp
        };
        let before = health(&mut universe);
        for tick in 1..=50 {
            step(&mut universe, tick);
        }
        before - health(&mut universe)
    };
    for x in [IN_DOORWAY[0], 137.0] {
        assert!(lost(true, x) > 0, "at {x}");
        assert_eq!(lost(true, x), lost(false, x), "at {x}");
    }
}

/// A universe with one cell has no portals. Whether it waits for clients, and
/// what the clients have, changes nothing in it.
#[test]
fn one_cell_never_waits() {
    let run = |waits: bool, input: &TickInput| {
        approved_tests::init_stage_plugins();
        let one = Universe::new_single_cell(WorldConfig::one_seat(), Level::arena());
        let mut universe = one.expect("the cell");
        universe.set_portals_wait(waits);
        let step = universe.step(1, input, 8, StepReason::Authority);
        (step.universe_hash(), crate::snapshot(&mut universe, A))
    };
    let expected = run(false, &TickInput::default());
    for waits in [false, true] {
        for is_ready in [false, true] {
            assert_eq!(
                run(waits, &ready(A, is_ready)),
                expected,
                "{waits} {is_ready}"
            );
        }
    }
}

/// A fight at a doorway is moved into one of the two cells. A character whose
/// client does not have that cell stays, and so does whoever is locked together
/// with it.
#[test]
fn a_fight_at_a_doorway_waits_too() {
    for is_ready in [false, true] {
        let mut universe = doorway(true, 1);
        let player = avatar(&mut universe, Seat(0));
        move_over(&mut universe, player, A, B);
        let other = commoner(&mut universe, B);
        let enemy = commoner(&mut universe, A);
        stand(&mut universe, A, enemy, NEXT_IN_A);
        universe.step(1, &ready(A, is_ready), 8, StepReason::Authority);
        for id in [player, other] {
            stand(&mut universe, B, id, NEXT_TO_DOORWAY);
        }
        lock(&mut universe, B, [player, other]);
        let crossings = step(&mut universe, 2).crossings;
        let expected = Some(if is_ready { A } else { B });
        let cells = [player, other].map(|id| universe.entity_cell(id));
        assert_eq!(cells, [expected; 2], "ready {is_ready}");
        assert_eq!(crossings.len(), if is_ready { 2 } else { 0 });
    }
}

/// A save has which cells the clients had. A game that is loaded has no clients
/// yet, so nobody waits in it until its host asks for that again. The hash of the
/// universe covers what the clients have, but only when portals wait.
#[test]
fn a_loaded_game_waits_only_for_its_host() {
    let hash_after = |waits: bool, cell_ready: bool| {
        let mut universe = doorway(waits, 1);
        let step = universe.step(1, &ready(B, cell_ready), 8, StepReason::Authority);
        (universe, step.universe_hash())
    };
    assert_eq!(hash_after(false, true).1, hash_after(false, false).1);
    assert_ne!(hash_after(true, true).1, hash_after(true, false).1);

    let (mut universe, _) = hash_after(true, true);
    assert!(universe.lets_through(Seat(0), B));
    let head = save(&mut universe);
    assert_eq!(head.waits.ready.len(), 1);
    for has_host in [false, true] {
        let mut loaded = load(&head, &sim::Level::arena());
        assert!(!loaded.portals_wait() && loaded.ready_cells().is_empty());
        if has_host {
            loaded.set_portals_wait(true);
        }
        let player = avatar(&mut loaded, Seat(0));
        stand(&mut loaded, A, player, IN_DOORWAY);
        step(&mut loaded, 2);
        let expected = if has_host { A } else { B };
        let cell = loaded.seat_cell(Seat(0));
        assert_eq!(cell, Some(expected), "with a host: {has_host}");
    }

    // Only active cells are ready, so the list cannot grow without an end.
    universe.step(2, &ready(CellId(77), true), 8, StepReason::Authority);
    assert_eq!(universe.ready_cells().len(), 1);
    universe.demote_cell(B).expect("nobody is there");
    assert!(universe.ready_cells().is_empty());
}

/// Two players always walk to the doorway while their clients get and lose the
/// cells 200 times. The recording has all of it, so it replays to the same
/// hashes without a host. The floors of the two cells are at the same height.
#[test]
fn a_recording_needs_no_host() {
    const OPENINGS: u64 = 200;
    let level_with = |id, place: usize| CellFrame::at_units(id, [200 * place as i32, 0, 0]);
    let mut universe = universe_with(&arenas(&[A, B]), 2, level_with);
    universe.add_portal(portal()).unwrap();
    universe.set_portals_wait(true);
    let mut recording = UniverseRecording::start(&mut universe);
    let (mut crossings, mut waited) = (0, 0);
    for tick in 1..=OPENINGS * 16 {
        let mut input = TickInput::default();
        for seat in [Seat(0), Seat(1)] {
            let cell = universe.seat_cell(seat).expect("everybody plays");
            let id = avatar(&mut universe, seat);
            let at = *origin(&mut crate::snapshot(&mut universe, cell), id);
            let portal = &universe.portals()[0];
            waited += usize::from(portal.crossing_target(cell, at).is_some());
            let door = portal.middle(cell).expect("a doorway of the cell");
            let walk = Command {
                angles: sim::moves::view_angles(0.0, if at[0] > door[0] { 180.0 } else { 0.0 }),
                forward: 127,
                ..Command::default()
            };
            input.insert(seat, walk);
        }
        // Each client has a cell for 48 ticks, and then not for 48 ticks.
        if tick % 8 == 0 {
            let turn = tick / 8;
            let (seat, cell) = (Seat((turn % 2) as u8), [A, B][(turn / 2 % 2) as usize]);
            let ready = (turn / 12) % 2 == 0;
            input.act(seat, Action::CellReady { cell, ready });
        }
        let step = universe.step(tick, &input, 8, StepReason::Authority);
        crossings += step.crossings.len();
        recording.push_tick(tick, 8, input, Vec::new(), &step);
    }
    assert!(crossings >= 8, "{crossings} crossings");
    assert!(waited >= 50, "{waited} ticks in a doorway that waits");
    let recording = UniverseRecording::decode(&recording.encode()).expect("it reads back");
    if let Err(error) = recording.replay(|_| sim::Level::arena()) {
        panic!("{error}");
    }
}

/// A rule that moves only a group of players is reserved. No universe can carry
/// it out, so a save with its number is refused.
#[test]
fn a_rule_for_groups_is_refused() {
    let bytes_with = |rule| {
        let mut universe = doorway(false, 1);
        universe.set_transition_rule(rule);
        universe.to_head().encode()
    };
    let everybody = bytes_with(TransitionRule::Everybody);
    let one_cell = bytes_with(TransitionRule::CallersCell);
    let differ: Vec<usize> = (0..everybody.len())
        .filter(|at| everybody[*at] != one_cell[*at])
        .collect();
    let [at] = differ[..] else {
        panic!("the rule is in one byte, not in {differ:?}");
    };
    for (number, is_read) in [
        (TransitionRule::CallersCell as u8, true),
        (TransitionRule::CALLERS_GROUP, false),
    ] {
        let mut bytes = everybody.clone();
        bytes[at] = number;
        assert_eq!(UniverseHead::decode(&bytes).is_ok(), is_read, "{number}");
    }
}
