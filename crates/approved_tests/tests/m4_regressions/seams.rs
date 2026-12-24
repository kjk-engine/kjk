//! A fight in a doorway between two cells, as the client of the player expects
//! it and as the host decides it.

use std::collections::VecDeque;
use std::sync::Arc;

use collision::{BoxWorld, Solid, UNIT};
use sim::combat::fighter::{Fighter, Life};
use sim::combat::sheet::{Sheet, factions};
use sim::determinism::ground_point;
use sim::interest::{Doors, goes_through};
use sim::module::{ObjectData, ObjectKind, Placement};
use sim::motion::AnimTable;
use sim::{
    CellFrame, CellId, Command, EntityState, Kind, Level, PortalSpec, Seat, SimId, SimWorld,
    StepReason, TickInput, Universe, WorldConfig, buttons,
};

use crate::{A, B, at_war, avatar, edit, origin, portal, shot, universe_of};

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

/// Flat ground. With `wall`, a wall without a door goes along the whole way of
/// the player, between the player and the enemy.
fn ground(wall: bool) -> Level {
    let mut world = BoxWorld::floor(100.0, 0.0, 1.0);
    if wall {
        let [near, far] = [18.0, 22.0].map(|y| y * UNIT);
        world = world.with(Solid::level([-50.0, near, 0.0], [50.0, far, 10.0]));
    }
    Level::new("ground", Arc::new(world), Arc::new(AnimTable::stand_in()))
}

/// The universe of a player with a lightsaber in A, which has the level `level`.
fn jedi_in(level: Level) -> Universe {
    let config = WorldConfig {
        sheet: Sheet::dev_jedi(),
        ..WorldConfig::one_seat()
    };
    let frame = |id, place: usize| CellFrame::at_units(id, [APART * place as i32, 0, 0]);
    universe_of(&[(A, level), (B, Level::arena())], config, frame)
}

/// A player with a lightsaber at x = 60 in A, and an enemy at `enemy` there,
/// behind a wall or not. The doorway to B begins at x = 105. Without the doorway
/// the same fight is somewhere else.
fn at_the_doorway(open: bool, (enemy, wall): (f32, bool)) -> (Universe, SimId) {
    let mut universe = jedi_in(ground(wall));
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

fn fight(open: bool, enemy: (f32, bool), plays: Plays) -> Fight {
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
/// enemy the character stays in one cell, unless a wall is between the two. The
/// client is as seldom wrong about where the character is as in the fight without
/// a doorway.
#[test]
fn a_fight_at_a_doorway_needs_no_corrections() {
    let armed: Plays = |tick| walks(tick, buttons::ATTACK);
    let calm: Plays = |tick| walks(tick, 0);
    for (enemy, near) in [
        ((120.0, false), true),
        ((60.0, false), true),
        ((-200.0, false), false),
        ((120.0, true), false),
    ] {
        for (plays, attacks) in [(armed, true), (calm, false)] {
            let [there, elsewhere] = [true, false].map(|open| fight(open, enemy, plays));
            let case = format!("enemy at {enemy:?}, attacks {attacks}: {there:?}, {elsewhere:?}");
            assert_eq!(there.attacks > 0, attacks, "{case}");
            assert!(!near || there.crossings == 0, "{case}");
            assert!(near || there.crossings > 0, "{case}");
            assert!(there.wrong_cell + there.off <= elsewhere.off, "{case}");
        }
    }
}

/// A character that a fight kept in its cell can walk on through the doorway. It
/// goes over once, when the enemy is too far away to matter, and it stays there.
/// An enemy behind a wall does not keep it.
#[test]
fn whoever_walks_on_goes_over() {
    let runs: Plays = |_| Command {
        forward: 127,
        ..Command::default()
    };
    for (enemy, wall, kept) in [
        (60.0, false, true),
        (-200.0, false, false),
        (60.0, true, false),
        (120.0, true, false),
    ] {
        let (mut universe, player) = at_the_doorway(true, (enemy, wall));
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
        let case = format!("enemy at {enemy}, wall {wall}");
        let [(cell, x)] = crossed[..] else {
            panic!("{case}: it goes over once, and not {crossed:?}");
        };
        assert_eq!(cell, B);
        // The box of the doorway ends at 140.
        assert_eq!(x > 140.0, kept, "{case}: it went over at {x}");
        assert_eq!(universe.seat_cell(Seat(0)), Some(B));
    }
}

/// A character that was kept can leave the doorway on the far side at an angle.
/// It still goes over there, as far as 8 m behind the doorway and 8 m beside it.
/// The doorway goes from 105 to 140 along x and from -120 to 120 along y.
#[test]
fn whoever_turns_behind_the_doorway_goes_over() {
    const FAR: f32 = 320.0;
    for (at, goes) in [
        ([140.0 + 100.0, 0.0], true),
        ([140.0 + 100.0, 120.0 + 100.0], true),
        ([140.0 + 100.0, -120.0 - FAR + 5.0], true),
        ([140.0 + 100.0, 120.0 + FAR + 5.0], false),
        ([140.0 + FAR + 5.0, 0.0], false),
        // In front of the doorway, and beside it but not behind it.
        ([105.0 - 20.0, 0.0], false),
        ([120.0, 120.0 + 100.0], false),
    ] {
        let (mut universe, player) = at_the_doorway(true, (-200.0, false));
        edit(&mut universe, A, |cell| {
            *origin(cell, player) = [at[0], at[1], 40.0];
        });
        crate::step(&mut universe, 1);
        let expected = if goes { B } else { A };
        assert_eq!(universe.seat_cell(Seat(0)), Some(expected), "at {at:?}");
    }
}

/// A portal whose two boxes are at the same place lets nobody through, because it
/// has no direction. A universe refuses it as soon as it knows both cells.
#[test]
fn a_portal_without_a_direction_is_refused() {
    let in_b = |[x, y, z]: [f32; 3]| [x - APART as f32, y, z];
    let same_place = |id: u32, cell_b: CellId| PortalSpec {
        id,
        cell_b,
        b_to_a_min_units: in_b(portal().a_to_b_min_units),
        b_to_a_max_units: in_b(portal().a_to_b_max_units),
        ..portal()
    };
    let mut universe = jedi_in(ground(false));
    assert!(universe.add_portal(same_place(1, B)).is_err());
    assert!(universe.portals().is_empty());
    // The universe does not know yet where this cell is.
    assert!(universe.add_portal(same_place(2, crate::C)).is_ok());
    assert!(universe.add_portal(portal()).is_ok());
}

/// A doorway in a box of 20 units around `own` in A, where the player goes. The
/// box in B is 100 units before the one in A.
fn doorway_around(universe: &mut Universe, own: [f32; 3]) -> SimId {
    let corner = |half: f32, x: f32| [own[0] + x + half, own[1] + half, own[2] + half];
    let [here, there] = [0.0, -100.0 - APART as f32];
    universe
        .add_portal(PortalSpec {
            a_to_b_min_units: corner(-20.0, here),
            a_to_b_max_units: corner(20.0, here),
            b_to_a_min_units: corner(-20.0, there),
            b_to_a_max_units: corner(20.0, there),
            ..portal()
        })
        .unwrap();
    let player = avatar(universe, Seat(0));
    edit(universe, A, |cell| *origin(cell, player) = own);
    player
}

/// Whether an enemy keeps the player in the doorway in which it stands. The
/// client is told the same as the host decides.
fn is_kept(universe: &mut Universe, case: &str) -> bool {
    let snapshots = [A, B].map(|id| (id, Arc::new(crate::snapshot(universe, id))));
    let gates = Doors::of(universe).gates(Seat(0), &snapshots.into());
    crate::step(universe, 1);
    let kept = universe.seat_cell(Seat(0)) == Some(A);
    assert_eq!(gates.is_empty(), kept, "the gates, {case}");
    kept
}

/// The proving ground with a creature of the faction `own`, where the faction
/// `hostile` fights the players.
fn with_foe(hostile: u8, own: u8) -> Level {
    crate::with_module(&at_war(hostile), |module| {
        module.placements.push(Placement::Own(ObjectData {
            kind: ObjectKind::Creature,
            sheet: Some(Sheet {
                faction: own,
                max_hp: 70,
                ..Sheet::commoner()
            }),
            ..ObjectData::unknown("foe", ground_point(-6.0, 0.0, 0.0), 0.0)
        }));
    })
}

/// Changes the creature of `with_foe` in A, and returns its id and its place.
fn edit_foe(universe: &mut Universe, change: impl FnOnce(&mut Fighter)) -> (SimId, [f32; 3]) {
    let mut found = None;
    edit(universe, A, |cell| {
        let creature =
            |one: &&mut EntityState| matches!(one.kind, Kind::Object(ObjectKind::Creature, _));
        let foe = cell.entities.iter_mut().find(creature);
        let foe = foe.expect("the creature");
        change(foe.fighter.as_mut().expect("it can fight"));
        found = Some((foe.id, foe.player.expect("it has a body").origin));
    });
    found.expect("the cell was changed")
}

/// The mods of a cell read a character of the next cell as it is there.
#[test]
fn mods_read_who_is_next_door() {
    for life in [Life::Alive, Life::Downed, Life::Dead] {
        let mut universe = jedi_in(with_foe(factions::HOSTILE_2, factions::HOSTILE_2));
        universe.add_portal(portal()).unwrap();
        let (foe, _) = edit_foe(&mut universe, |fighter| {
            (fighter.hp, fighter.life) = (1_200, life);
        });
        crate::step(&mut universe, 1);
        let (_, read) = universe.next_door(B, foe).expect("B sees the creature");
        let is = (
            read.life,
            read.hp,
            read.max_hp,
            read.side.faction,
            read.side.party,
        );
        assert_eq!(is, (life, 1_200, 7_000, factions::HOSTILE_2, false));
    }
}

/// The module and the scripts decide who is an enemy at a doorway, as they do in
/// every other fight.
#[test]
fn the_module_decides_who_is_an_enemy_at_a_doorway() {
    use factions::{FRIENDLY_1, HOSTILE_1, HOSTILE_2};
    // The faction at war with the players, that of the creature in the module,
    // and that which a script gave it.
    for (hostile, own, given, kept) in [
        (HOSTILE_1, HOSTILE_1, None, true),
        (HOSTILE_2, HOSTILE_2, None, true),
        (HOSTILE_1, FRIENDLY_1, None, false),
        (HOSTILE_1, HOSTILE_2, None, false),
        (HOSTILE_1, FRIENDLY_1, Some(HOSTILE_1), true),
        (HOSTILE_1, HOSTILE_1, Some(FRIENDLY_1), false),
    ] {
        let mut universe = jedi_in(with_foe(hostile, own));
        let (_, foe) = edit_foe(&mut universe, |fighter| fighter.faction = given);
        doorway_around(&mut universe, [foe[0] + 60.0, foe[1], foe[2]]);
        let case = format!("war with {hostile}, a creature of {own}, then of {given:?}");
        assert_eq!(is_kept(&mut universe, &case), kept, "{case}");
    }
}

/// An enemy behind a closed door does not keep a character in a doorway, and one
/// behind an open door does.
#[test]
fn a_closed_door_ends_a_fight_at_a_doorway() {
    for is_open in [false, true] {
        let level = at_war(factions::HOSTILE_1);
        let module = level.module().expect("a module");
        let entry = module.entry.position;
        let door = module.object(0).expect("the door").position;
        // 1.6 m on each side of the door, which is 4 m from the entry.
        let beside = |side: f32| -> [f32; 3] {
            let at = |axis: usize| (door[axis] + side * 0.4 * (entry[axis] - door[axis])) / UNIT;
            [at(0), at(1), at(2) + 25.0]
        };
        let (own, enemy) = (beside(1.0), beside(-1.0));
        let mut universe = jedi_in(level);
        doorway_around(&mut universe, own);
        let made = universe.spawn_npc_in_cell(A, "ENEMY", "n_enemy", enemy, 60_000, 1);
        assert!(made.is_some(), "the cell has ids left");
        edit(&mut universe, A, |cell| {
            let mut objects = cell
                .entities
                .iter_mut()
                .filter_map(|one| one.object.as_mut());
            objects.next().expect("the door").state = u8::from(is_open);
        });
        let case = format!("door open {is_open}");
        assert_eq!(is_kept(&mut universe, &case), is_open, "{case}");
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
        let (mut universe, player) = at_the_doorway(true, (-200.0, false));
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
