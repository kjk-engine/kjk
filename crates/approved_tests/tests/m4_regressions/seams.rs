//! A fight in a doorway between two cells, as the client of the player expects
//! it and as the host decides it.

use std::collections::VecDeque;
use std::sync::Arc;

use sim::combat::sheet::Sheet;
use sim::interest::{Doors, goes_through};
use sim::{
    CellFrame, CellId, Command, PortalSpec, Seat, SimId, SimWorld, StepReason, TickInput, Universe,
    WorldConfig, buttons,
};

use crate::{A, B, arenas, avatar, edit, origin, portal, shot, universe_of};

/// How long the fight takes: 20 seconds.
const FIGHT: u64 = 2_500;
/// The host sends a snapshot every 4 ticks, and the client steps its character
/// 12 ticks ahead of it.
const SENT_EVERY: u64 = 4;
const AHEAD: u64 = 12;
/// A place that is this far off is a correction that the player sees, in sim
/// units.
const OFF: f32 = 2.0;
/// B begins so many units after A along x.
const APART: i32 = 200;

/// The player's command in a tick. Both walk to the doorway and back.
type Plays = fn(u64) -> Command;

fn walks(tick: u64, buttons: u16) -> Command {
    Command {
        angles: sim::moves::view_angles(0.0, if tick % 250 < 125 { 0.0 } else { 180.0 }),
        forward: 60,
        buttons,
        ..Command::default()
    }
}

fn input(plays: Plays, tick: u64) -> TickInput {
    let mut input = TickInput::default();
    input.insert(Seat(0), plays(tick));
    input
}

/// A player with a lightsaber at x = 60 in A, and an enemy at `enemy` there. The
/// doorway to B begins at x = 105. Without the doorway the same fight is
/// somewhere else.
fn at_the_doorway(open: bool, enemy: f32) -> (Universe, SimId) {
    let config = WorldConfig {
        sheet: Sheet::dev_jedi(),
        ..WorldConfig::one_seat()
    };
    let frame = |id, place: usize| CellFrame::at_units(id, [APART * place as i32, 0, 0]);
    let mut universe = universe_of(&arenas(&[A, B]), config, frame);
    universe
        .add_portal(PortalSpec { open, ..portal() })
        .unwrap();
    let player = avatar(&mut universe, Seat(0));
    edit(&mut universe, A, |cell| {
        *origin(cell, player) = [60.0, 0.0, 40.0];
    });
    let at = [enemy, 40.0, 40.0];
    let made = universe.spawn_npc_in_cell(A, "ENEMY", "n_enemy", at, 60_000, 1);
    assert!(made.is_some(), "the cell has ids left");
    (universe, player)
}

/// A place along x in the units of A.
fn along(cell: CellId, x: f32) -> f32 {
    x + (APART * cell.0 as i32) as f32
}

/// Where the client expects the character to be `AHEAD` ticks from now. It steps
/// the cell that the character is in. Once the character is in a doorway whose
/// gate is open, the client expects it on the other side, unless it attacks.
fn expected(universe: &mut Universe, player: SimId, plays: Plays) -> (CellId, f32) {
    let cell = universe.seat_cell(Seat(0)).expect("it plays");
    let snapshots = (universe.active_cell_ids().into_iter())
        .map(|id| (id, Arc::new(crate::snapshot(universe, id))))
        .collect();
    let gates = Doors::of(universe).gates(Seat(0), &snapshots);
    let level = universe.cell(cell).expect("active").sim().level().clone();
    let start = &snapshots[&cell];
    let mut world = SimWorld::from_snapshot(start, level.clone()).expect("a world");
    let portal = &universe.portals()[0];
    let (mut there, mut x) = (cell, 0.0);
    for tick in start.tick + 1..=start.tick + AHEAD {
        world.advance_only(tick, &input(plays, tick), 8, StepReason::Predict);
        let body = world.snapshot();
        let own = body.get(player).expect("it is there");
        x = own.player.as_ref().expect("it walks").origin[0];
        if there == cell && gates.contains(&portal.spec.id) {
            let frames = universe.frames();
            let through = goes_through(portal, frames, &level, cell, own, body.time_ms);
            there = through.unwrap_or(cell);
        }
    }
    (there, along(cell, x))
}

#[derive(Debug, Default)]
struct Fight {
    crossings: usize,
    /// In how many ticks the character had an attack.
    attacks: usize,
    /// How often the client expected the character in the wrong cell.
    wrong_cell: usize,
    /// How often it expected the character at another place.
    off: usize,
}

fn fight(open: bool, enemy: f32, plays: Plays) -> Fight {
    let (mut universe, player) = at_the_doorway(open, enemy);
    let mut fight = Fight::default();
    let mut guesses = VecDeque::new();
    for tick in 1..=FIGHT {
        if tick % SENT_EVERY == 1 {
            let guess = expected(&mut universe, player, plays);
            guesses.push_back((tick - 1 + AHEAD, guess));
        }
        let step = universe.step(tick, &input(plays, tick), 8, StepReason::Authority);
        let own = step.crossings.iter().filter(|one| one.sim_id == player);
        fight.crossings += own.count();
        let cell = universe.seat_cell(Seat(0)).expect("it plays");
        let body = *step.snapshots[&cell].get(player).expect("it is there");
        let fighter = body.fighter.expect("it can fight");
        fight.attacks += usize::from(!fighter.saber.current_move.idle());
        if let Some((_, (there, x))) = guesses.pop_front_if(|(at, _)| *at == tick) {
            let is = along(cell, body.player.expect("it walks").origin[0]);
            fight.wrong_cell += usize::from(there != cell);
            fight.off += usize::from((is - x).abs() > OFF);
        }
    }
    fight
}

/// Fights at a doorway, and fights with the same commands somewhere else. Near an
/// enemy the character stays in one cell. The client is as seldom wrong about
/// where the character is as in the fight without a doorway.
#[test]
fn a_fight_at_a_doorway_needs_no_corrections() {
    let armed: Plays = |tick| walks(tick, buttons::ATTACK);
    let calm: Plays = |tick| walks(tick, 0);
    for (enemy, near) in [(120.0, true), (60.0, true), (-200.0, false)] {
        for (plays, attacks) in [(armed, true), (calm, false)] {
            let [there, elsewhere] = [true, false].map(|open| fight(open, enemy, plays));
            let case = format!("enemy at {enemy}, attacks {attacks}: {there:?}, {elsewhere:?}");
            assert_eq!(there.attacks > 0, attacks, "{case}");
            assert!(!near || there.crossings == 0, "{case}");
            assert!(near || there.crossings > 0, "{case}");
            assert!(there.wrong_cell + there.off <= elsewhere.off, "{case}");
        }
    }
}

/// A character that a fight kept in its cell can walk on through the doorway. It
/// goes over once, when the enemy is too far away to matter, and it stays there.
#[test]
fn whoever_walks_on_goes_over() {
    let runs: Plays = |_| Command {
        forward: 127,
        ..Command::default()
    };
    for (enemy, kept) in [(60.0, true), (-200.0, false)] {
        let (mut universe, player) = at_the_doorway(true, enemy);
        let mut crossed = Vec::new();
        for tick in 1..=250 {
            // The enemy stays where it is.
            edit(&mut universe, A, |cell| {
                let foes = cell.entities.iter_mut().filter(|one| one.id != player);
                for foe in foes.filter_map(|foe| foe.player.as_mut()) {
                    foe.origin = [enemy, 40.0, 40.0];
                }
            });
            let step = universe.step(tick, &input(runs, tick), 8, StepReason::Authority);
            let cell = universe.seat_cell(Seat(0)).expect("it plays");
            if step.crossings.iter().any(|one| one.sim_id == player) {
                let at = *origin(&mut crate::snapshot(&mut universe, cell), player);
                crossed.push((cell, along(cell, at[0])));
            }
        }
        let [(cell, x)] = crossed[..] else {
            panic!("enemy at {enemy}: it goes over once, and not {crossed:?}");
        };
        assert_eq!(cell, B);
        // The box of the doorway ends at 140.
        assert_eq!(x > 140.0, kept, "enemy at {enemy}: it went over at {x}");
        assert_eq!(universe.seat_cell(Seat(0)), Some(B));
    }
}

/// A bolt goes through a doorway when it flies towards the other cell, and not
/// when somebody in the doorway shoots back into the own cell.
#[test]
fn a_bolt_goes_where_it_flies() {
    for (from, speed, goes) in [
        (90.0, 400.0, true),
        (120.0, 400.0, true),
        (120.0, -400.0, false),
    ] {
        let (mut universe, player) = at_the_doorway(true, -200.0);
        let shot = shot(player, [from, 60.0, 40.0], [speed, 0.0, 0.0]);
        let bolt = universe.spawn_bolt_in_cell(A, shot);
        let bolt = bolt.expect("the cell has ids left");
        for tick in 1..=12 {
            crate::step(&mut universe, tick);
        }
        let expected = if goes { B } else { A };
        assert_eq!(universe.entity_cell(bolt), Some(expected), "{from} {speed}");
    }
}
