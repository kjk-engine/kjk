//! The origin of a cell of open space moves. Everything stays where it is, and
//! nobody in the cell can tell.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use combat_rtwp_types::{ActorState, PendingItem, Slot, kind, rebase_actor_row, to_dm};
use sim::combat::{FriendlyFire, Life, Sheet};
use sim::hooks::NO_ID;
use sim::hooks::{ComponentLifetime, ComponentPlaces};
use sim::motion::MotionState;
use sim::rng::SimRng;
use sim::{
    CellFrame, CellId, CellKind, Command, EntityState, FRAME_STEP_MM, FrameMotion, FramePos, Level,
    MAX_ORIGIN_MM, Rebase, RecordedCellLifecycle, RigidXform, Seat, SimId, Snapshot, StepReason,
    TickInput, Universe, UniverseRecording, WorldConfig, buttons, frame_xform, holds,
};

use crate::crossing::{keep_places, kept_places};
use crate::{
    A, B, C, Declares, avatar, close, commoner, edit, frame, load, origin, portal, rows, save,
    snapshot, step, universe, write_row,
};

/// One step of an origin on each axis, and the way back.
const AWAY: [i32; 3] = [1, -1, 1];
const BACK: [i32; 3] = [-1, 1, -1];
/// How far one move of the origin shifts a thing at most when it rounds its
/// place. A place 1,016 m away has steps of 0.1 mm in units and of 0.06 mm in
/// metres, and is rounded to the nearest.
const ROUNDS_MM: f64 = 0.0625;

/// Who fights, and how its sheet is made.
type Side = (&'static str, fn() -> Sheet);
/// The Jedi fight with lightsabers and the soldiers with blasters.
const SIDES: [Side; 2] = [("Jedi", Sheet::dev_jedi), ("soldiers", Sheet::dev_soldier)];

/// Open space, where nothing is built and the players can hurt each other.
pub(crate) fn space() -> Level {
    approved_tests::init_stage_plugins();
    let anims = Arc::clone(sim::timing::crowd(4, true, 0).0.anims());
    Level::new("space", Arc::new(collision::BoxWorld::new()), anims)
        .with_friendly_fire(FriendlyFire::Full)
}

/// A universe whose cell A is of the kind `Space` and has the players.
pub(crate) fn outside(level: Level, seats: u8, sheet: Sheet) -> Universe {
    let config = WorldConfig {
        seats,
        sheet: Sheet {
            max_hp: 20_000,
            ..sheet
        },
        ..WorldConfig::one_seat()
    };
    let frame = frame(A, 0).of_kind(CellKind::Space);
    let mut universe = Universe::new_multi_cell(3, A, frame, config, level).expect("cell A");
    step(&mut universe, 1);
    universe
}

/// Two players in open space, one metre apart. They fly up for 8 s and then
/// fall for as long, so they stay within 700 m of the origin.
fn duel(sheet: Sheet) -> Universe {
    let mut universe = outside(space(), 2, sheet);
    let bodies = [0, 1].map(|seat| avatar(&mut universe, Seat(seat)));
    edit(&mut universe, A, |snapshot| {
        for (body, x) in bodies.into_iter().zip([-20.0, 20.0]) {
            let body = (snapshot.entities.iter_mut()).find(|entity| entity.id == body);
            let player = body.and_then(|body| body.player.as_mut());
            let player = player.expect("the player has a body");
            (player.origin, player.velocity) = ([x, 0.0, 0.0], [0.0, 0.0, 6_400.0]);
        }
    });
    universe
}

/// What the players of a duel do in `tick`. By turns one attacks for 2 s, and
/// the other one looks away, because a saber parries nothing from behind. The
/// second one saw the world 96 ms late, so its hits are tested against where
/// the other was then.
fn keys(tick: u64) -> TickInput {
    let mut input = TickInput::default();
    for (seat, ahead) in [(0, 0.0), (1, 180.0)] {
        let attacks = tick / 250 % 2 == u64::from(seat);
        let held = &mut SimRng::new(tick / 48, 20 + u64::from(seat));
        let strikes = [buttons::ATTACK, buttons::ATTACK, buttons::ALT_ATTACK, 0];
        let (yaw, buttons) = match attacks {
            true => (ahead, strikes[held.below(4) as usize]),
            false => (ahead + 180.0, 0),
        };
        let command = Command {
            angles: sim::moves::view_angles(0.0, yaw),
            forward: if attacks { 127 } else { 0 },
            buttons,
            holds: [holds::BLOCK, 0, 0][held.below(3) as usize],
            ..Command::default()
        };
        input.insert(Seat(seat), command);
    }
    input.set_view_lag(Seat(1), 96);
    input
}

fn fight(universe: &mut Universe, tick: u64) -> Snapshot {
    let step = universe.step(tick, &keys(tick), 8, StepReason::Authority);
    Snapshot::clone(&step.snapshots[&A])
}

fn there_and_back(universe: &mut Universe) {
    for steps in [AWAY, BACK] {
        universe.rebase_frame(A, steps).expect("nothing is built");
    }
}

/// A character's health, Force points and state of life. A shot has none.
type Health = Option<(i32, i32, Life)>;

/// Every character and shot of a snapshot, with what a fight changes in it.
fn fighters(snapshot: &Snapshot) -> BTreeMap<SimId, Health> {
    let state = |entity: &EntityState| {
        let fighter = entity.fighter.as_ref()?;
        Some((fighter.hp, fighter.fp, fighter.life))
    };
    (snapshot.entities.iter())
        .map(|entity| (entity.id, state(entity)))
        .collect()
}

/// Where something is, in millimetres from the origin of its cell.
pub(crate) fn millimetres(entity: &EntityState) -> [f64; 3] {
    match &entity.player {
        Some(player) => player.origin.map(|units| f64::from(units) * 25.4),
        None => entity.position.map(|metres| f64::from(metres) * 1_000.0),
    }
}

/// How far the things in `one` are from those in `other` in millimetres, on the
/// axis where it is most. `way` leads from the frame of `other` to that of
/// `one`.
fn apart_mm(one: &Snapshot, other: &Snapshot, way: RigidXform) -> f64 {
    let mut most: f64 = 0.0;
    for (one, other) in one.entities.iter().zip(&other.entities) {
        let (one, other) = (millimetres(one), millimetres(other));
        for axis in 0..3 {
            let there = other[axis] + way.delta_mm[axis] as f64;
            most = most.max((one[axis] - there).abs());
        }
    }
    most
}

/// Two fights with the same keys have the same shots and wounds in the same
/// ticks, also when the origin of one moves away and back all the time.
#[test]
fn a_fight_goes_on_while_the_origin_moves() {
    // With 0 the origin moves away and back at once, before every tick.
    let stays = [0, 1, 25];
    for ((who, sheet), stays) in SIDES
        .iter()
        .flat_map(|side| stays.map(|stays| (side, stays)))
    {
        let (mut still, mut moving) = (duel(sheet()), duel(sheet()));
        let (mut away, mut most, mut moves) = (false, 0.0_f64, 0);
        let (mut shots, mut wounds) = (BTreeSet::new(), 0);
        let mut before = fighters(&snapshot(&mut still, A));
        for tick in 2..2_000_u64 {
            if stays == 0 {
                there_and_back(&mut moving);
                moves += 2;
            } else if tick.is_multiple_of(stays) {
                let steps = if away { BACK } else { AWAY };
                moving.rebase_frame(A, steps).expect("nothing is built");
                away = !away;
                moves += 1;
            }
            let [one, other] = [&mut still, &mut moving].map(|duel| fight(duel, tick));
            let now = fighters(&one);
            assert_eq!(
                now,
                fighters(&other),
                "{who}, {stays} ticks away, tick {tick}"
            );
            let way = moving.frames()[&A].since([0; 3]).inverse();
            most = most.max(apart_mm(&one, &other, way));
            wounds += now
                .iter()
                .filter(|(id, state)| before.get(id) != Some(state) && state.is_some())
                .count();
            shots.extend(
                now.iter()
                    .filter(|(_, state)| state.is_none())
                    .map(|(id, _)| *id),
            );
            before = now;
        }
        let shots = shots.len();
        println!(
            "{who}, {stays} ticks away: {moves} moves, {most:.4} mm apart, {shots} shots, {wounds} wounds"
        );
        assert!(wounds >= 4, "they fight");
        assert!(most <= f64::from(moves) * ROUNDS_MM, "{most} mm apart");
    }
}

/// Away and back rounds each place once. After that nothing is left to round,
/// so going away and back again changes nothing at all.
#[test]
fn there_and_back_changes_nothing() {
    for (who, sheet) in SIDES {
        let (mut once, mut often) = (duel(sheet()), duel(sheet()));
        for tick in 2..300 {
            for duel in [&mut once, &mut often] {
                fight(duel, tick);
            }
        }
        let before = snapshot(&mut once, A);
        there_and_back(&mut once);
        let after = snapshot(&mut once, A);
        assert_eq!(fighters(&before), fighters(&after));
        let rounded = apart_mm(&before, &after, RigidXform::IDENTITY);
        println!("{who}: {rounded:.4} mm");
        assert!(rounded <= ROUNDS_MM, "{rounded} mm");
        for _ in 0..3 {
            there_and_back(&mut often);
        }
        for tick in 300..800 {
            let hashes = [&mut once, &mut often].map(|duel| fight(duel, tick).hash());
            assert_eq!(hashes[0], hashes[1], "{who}, tick {tick}");
        }
        assert_ne!(fighters(&after), fighters(&snapshot(&mut once, A)));
    }
}

/// What scripts keep, a cell whose frame hangs on this one, and a portal stay
/// where they are. Other cells' own places do not move.
#[test]
fn everything_measured_from_the_origin_moves_along() {
    let mut universe = outside(space(), 1, Sheet::dev_jedi());
    let mut child = frame(C, 2);
    child.parent = Some(A);
    for frame in [frame(B, 1), child] {
        (universe.activate_cell(frame.id, frame, Level::arena(), WorldConfig::one_seat()))
            .expect("room for it");
    }
    universe
        .add_portal(portal())
        .expect("a portal within the limits");
    let walker = commoner(&mut universe, A);
    let places = [[1.0, 2.0, 3.0], [4.0, 5.0, 6.0], [7.0, 8.0, 9.0]];
    keep_places(&mut universe, walker, places);
    let here = [10.0, 11.0, 12.0];
    for (cell, name) in [(A, "k_a"), (B, "k_b")] {
        universe.with_cell_script_state_mut(cell, |state| {
            state.places.insert(name.into(), (here, 90.0));
            state.place_cells.insert(name.into(), cell);
        });
    }
    let other = commoner(&mut universe, B);
    universe.with_cell_script_state_mut(A, |state| {
        let sandbox = state.sandbox.get_or_insert_with(Default::default);
        sandbox.flying.insert(walker.0, here);
        sandbox.flying.insert(other.0, here);
    });
    let door = |universe: &Universe| {
        let middle = universe.portals()[0].middle(A).expect("it leads out of A");
        (middle, universe.portals()[0].middle(B))
    };
    let (frames, (old_door, other_door)) = (universe.frames().clone(), door(&universe));

    universe.rebase_frame(A, AWAY).expect("nothing is built");
    let way = universe.frames()[&A].since([0; 3]);
    assert_eq!(
        way.delta_mm,
        BACK.map(|steps| i64::from(steps) * FRAME_STEP_MM)
    );
    let state = universe.cell_script_state(A).expect("cell A");
    let flying = &state.sandbox.as_ref().expect("flight recovery").flying;
    assert_eq!(flying[&walker.0], way.apply_units(here));
    assert_eq!(flying[&other.0], here);
    for (now, was) in kept_places(state, walker).into_iter().zip(places) {
        assert!(close(now, way.apply_metres(was)), "{was:?} is at {now:?}");
    }
    for cell in [A, B, C] {
        let globals = &universe
            .cell_script_state(cell)
            .expect("active cell")
            .places;
        assert_eq!(globals["k_a"], (way.apply_metres(here), 90.0), "{cell:?}");
        assert_eq!(globals["k_b"], (here, 90.0), "{cell:?}");
    }
    for (one, other) in [(A, B), (C, B), (A, C)] {
        let before = frame_xform(&frames, one, other).expect("known cells");
        let place = FramePos::new(&frames[&one], here);
        let now = place
            .seen_from(universe.frames(), other)
            .expect("known cells");
        assert!(
            close(now, before.apply_metres(here)),
            "{one:?} from {other:?}"
        );
    }
    let (new_door, same_door) = door(&universe);
    assert_eq!(
        (new_door, same_door),
        (way.apply_units(old_door), other_door)
    );
    let reached = |at| universe.portals()[0].crossing_target(A, at);
    assert_eq!((reached(new_door), reached(old_door)), (Some(B), None));
}

/// A row with a place in metres.
fn plain_row(at: [f32; 3]) -> Vec<u8> {
    at.into_iter().flat_map(f32::to_le_bytes).collect()
}

/// The row of a character in Classic mode who walks somewhere and is about to
/// throw a grenade there.
fn classic_row(at: [f32; 3]) -> Vec<u8> {
    let mut actor = ActorState::new(0);
    actor.move_to(to_dm(at));
    actor.pending_item = Some(PendingItem {
        due_ms: 60_000,
        target: 1,
        item_id: 1,
        spell_row: 87,
        item_kind: 1,
        at_bits: at.map(f32::to_bits),
    });
    actor.encode_bytes().as_ref().to_vec()
}

/// What happens to a row.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Fate {
    Moves,
    Stays,
    /// It has a place that cannot move.
    Fails,
}

/// A row moves with its cell's origin and with its character into another cell,
/// if the mod declares where the places are. An origin does not move when a row
/// cannot. A character that crosses goes without a row that cannot move, and
/// takes one that says nothing about places as it is.
#[test]
fn rows_of_mods_move_as_declared() {
    let at = ComponentPlaces::At(vec![0]);
    let classic = ComponentPlaces::Native(rebase_actor_row);
    // Four steps are more decimetres than Classic mode's rows have room for.
    let far = [4, 0, 0];
    type Row = fn([f32; 3]) -> Vec<u8>;
    for (places, row, steps, with_origin, in_crossing) in [
        (at, plain_row as Row, AWAY, Fate::Moves, Fate::Moves),
        (classic.clone(), classic_row, AWAY, Fate::Moves, Fate::Moves),
        (classic, classic_row, far, Fate::Fails, Fate::Fails),
        (
            ComponentPlaces::NONE,
            plain_row,
            AWAY,
            Fate::Stays,
            Fate::Stays,
        ),
        (
            ComponentPlaces::Unknown,
            plain_row,
            AWAY,
            Fate::Fails,
            Fate::Stays,
        ),
    ] {
        let here = [1.5, -2.0, 4.0];
        for (crosses, fate) in [(false, with_origin), (true, in_crossing)] {
            let case = format!("{places:?}, {steps:?}, crosses: {crosses}");
            let declared = ("placed", ComponentLifetime::Entity, places.clone());
            let level = Declares(vec![declared]).in_level(space());
            let mut universe = outside(level.clone(), 1, Sheet::dev_jedi());
            let there = CellFrame::at_mm(B, steps.map(|steps| i64::from(steps) * FRAME_STEP_MM));
            (universe.activate_cell(B, there, level, WorldConfig::one_seat()))
                .expect("room for it");
            let way = frame_xform(universe.frames(), A, B).expect("known cells");
            let body = avatar(&mut universe, Seat(0));
            write_row(&mut universe, A, "placed", body, Some(row(here)));
            universe.flush_pending_intents();

            let before = universe.to_head().encode();
            let cell = if crosses {
                assert!(universe.rehome_entity(body, A, B), "{case}");
                B
            } else {
                let moved = universe.rebase_frame(A, steps);
                assert_eq!(moved.is_err(), fate == Fate::Fails, "{case}: {moved:?}");
                A
            };
            let expected = match fate {
                Fate::Moves => Some(row(way.apply_metres(here))),
                Fate::Fails if crosses => None,
                Fate::Stays | Fate::Fails => Some(row(here)),
            };
            let expected = expected.map(|row| vec![(body, row)]);
            assert_eq!(rows(&mut universe, cell, "placed"), expected, "{case}");
            if fate == Fate::Fails && !crosses {
                assert!(universe.to_head().encode() == before, "{case}: it changed");
            }
        }
    }
}

/// A number that says "none" when it is zero is not mistaken for a place that is
/// exactly at the origin, and a place that comes to the origin does not read as
/// none.
#[test]
fn a_place_at_the_origin_is_a_place() {
    let way = RigidXform {
        delta_mm: AWAY.map(|steps| i64::from(steps) * FRAME_STEP_MM),
    };
    let [there, back] = [way, way.inverse()].map(|way| way.delta_units()[2] as f32);
    for (jumps, start) in [(true, 0.0), (true, back), (true, 77.0), (false, 0.0)] {
        let mut body = MotionState::standing([0.0; 3], 0.0);
        if jumps {
            body.take_off_at(start);
        }
        body.rebase(way);
        if jumps {
            // A tenth of a unit, and what an f32 rounds that far away.
            assert!(body.takeoff_z != 0.0 && (body.takeoff_z - there - start).abs() <= 0.11);
        } else {
            assert_eq!(body.takeoff_z, 0.0);
        }
    }

    let to = to_dm(way.apply_metres([0.0; 3]));
    let from = to_dm(way.inverse().apply_metres([0.0; 3]));
    let zero = [0; 3];
    let near = [0, 0, 1];
    const OBJECT: u32 = 5;
    for (kind, target, start, end) in [
        (kind::MOVE, NO_ID, zero, to),
        (kind::POWER, NO_ID, zero, to),
        // These zeros say that there is no point.
        (kind::MOVE, OBJECT, zero, zero),
        (kind::POWER, OBJECT, zero, zero),
        (kind::ATTACK, OBJECT, zero, zero),
        (kind::MOVE, NO_ID, from, zero),
        (kind::MOVE, OBJECT, from, near),
        (kind::POWER, OBJECT, from, near),
    ] {
        let mut actor = ActorState::new(0);
        assert!(actor.push(Slot {
            kind,
            target,
            point_dm: start,
            ..Slot::default()
        }));
        let moved = rebased(&actor, way).queue[0].point_dm;
        assert_eq!(moved, end, "action {kind} on {target} at {start:?}");
    }
    // A grenade goes somewhere. A medpac is used on somebody.
    for (item_kind, end) in [(4, way.apply_metres([0.0; 3])), (1, [0.0; 3])] {
        let mut actor = ActorState::new(0);
        actor.pending_item = Some(PendingItem {
            due_ms: 60_000,
            target: 1,
            item_id: 1,
            spell_row: 87,
            item_kind,
            at_bits: [0; 3],
        });
        let item = rebased(&actor, way).pending_item.expect("it still waits");
        assert_eq!(item.at(), end, "item of kind {item_kind}");
    }
}

/// `actor` after the origin of its cell moved.
fn rebased(actor: &ActorState, way: RigidXform) -> ActorState {
    let mut row = actor.encode_bytes().as_ref().to_vec();
    assert!(rebase_actor_row(&mut row, way), "the points still fit");
    ActorState::decode(&row).expect("it reads back")
}

/// An origin that cannot move leaves the universe as it was.
#[test]
fn an_origin_that_cannot_move_changes_nothing() {
    let start = |level: Level, change: fn(&mut CellFrame)| {
        let mut frame = frame(A, 0).of_kind(CellKind::Space);
        change(&mut frame);
        Universe::new_multi_cell(3, A, frame, WorldConfig::one_seat(), level).expect("cell A")
    };
    let mut on_a_ship = start(space(), |_| {});
    let mut frame_of_ship = frame(B, 1).of_kind(CellKind::Transit);
    frame_of_ship.motion = FrameMotion::Anchored {
        cell: A,
        entity: avatar(&mut on_a_ship, Seat(0)),
    };
    (on_a_ship.activate_cell(B, frame_of_ship, space(), WorldConfig::one_seat()))
        .expect("room for it");
    let mut far_child = start(space(), |_| {});
    let mut child = CellFrame::at_mm(B, [-MAX_ORIGIN_MM, 0, 0]);
    child.parent = Some(A);
    (far_child.activate_cell(B, child, space(), WorldConfig::one_seat())).expect("room for it");
    let alone = Universe::new_single_cell(WorldConfig::one_seat(), space()).expect("one cell");
    for (case, mut universe, cell) in [
        ("one cell only", alone, CellId::ROOT),
        ("not active", start(space(), |_| {}), B),
        ("follows an entity", on_a_ship, B),
        ("parts that stay", start(Level::arena(), |_| {}), A),
        ("parts that stay", universe(&[(A, space())], 1), A),
        (
            "too far away",
            start(space(), |frame| frame.origin_mm[0] = MAX_ORIGIN_MM),
            A,
        ),
        (
            "too far away",
            start(space(), |frame| frame.moved_steps[0] = i32::MAX),
            A,
        ),
        ("too far away", far_child, A),
    ] {
        let before = universe.to_head().encode();
        let refused = universe.rebase_frame(cell, AWAY);
        let why = refused.expect_err(case);
        assert!(why.contains(case), "{why}");
        assert!(universe.to_head().encode() == before, "{case}: it changed");
    }
}

/// A recording repeats the move and a save remembers it. A checkpoint from
/// before the move puts everybody back where they were in the universe. Open
/// space has no module, and a creature in it still comes back.
#[test]
fn a_moved_origin_is_recorded_and_saved() {
    let level = space();
    let mut live = outside(level.clone(), 1, Sheet::dev_jedi());
    let frame = frame(B, 1).of_kind(CellKind::Space);
    (live.activate_cell(B, frame, level.clone(), WorldConfig::one_seat())).expect("room for it");
    live.add_portal(portal())
        .expect("a portal within the limits");
    let stranger = commoner(&mut live, B);
    step(&mut live, 2);
    let checkpoint = live.checkpoint_cell(B).expect("cell B");
    let stood = *origin(&mut snapshot(&mut live, B), stranger);

    let mut recording = UniverseRecording::start(&mut live);
    live.rebase_frame(B, AWAY).expect("nothing is built");
    let moved = RecordedCellLifecycle::RebaseFrame {
        cell: B,
        steps: AWAY,
    };
    let stepped = step(&mut live, 3);
    for (lifecycle, repeats) in [(vec![moved], true), (vec![], false)] {
        let mut recording = recording.clone();
        recording.push_tick(3, 8, TickInput::default(), lifecycle, &stepped);
        let recording = UniverseRecording::decode(&recording.encode()).expect("it reads back");
        assert_eq!(recording.replay(|_| level.clone()).is_ok(), repeats);
    }
    recording.push_tick(3, 8, TickInput::default(), Vec::new(), &stepped);

    let mut loaded = load(&save(&mut live), &level);
    assert_eq!(loaded.frames(), live.frames());
    assert_eq!(loaded.portals(), live.portals());
    for tick in 4..20 {
        let [one, other] = [&mut live, &mut loaded].map(|one| step(one, tick).universe_hash());
        assert_eq!(one, other, "tick {tick}");
    }

    live.demote_cell(B).expect("nobody is in it");
    (live.restore_cell_checkpoint(&checkpoint, level)).expect("it returns");
    let way = live.frames()[&B].since([0; 3]);
    assert_ne!(way, RigidXform::IDENTITY);
    let stands = *origin(&mut snapshot(&mut live, B), stranger);
    assert_eq!(stands, way.apply_units(stood));
}
