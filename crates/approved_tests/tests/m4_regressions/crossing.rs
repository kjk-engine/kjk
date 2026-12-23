//! What a character takes along through a portal.

use collision::UNIT;
use script_ncs::vm::{Deferred, Handle, ObjectId, Value};
use sim::combat::saber::sweep::Contact;
use sim::script::actions::{Action, Queued, Target};
use sim::script::{Delayed, State, global};
use sim::{Seat, SimId, Universe};

use crate::{
    A, APART, B, arenas, avatar, close, commoner, edit, library, run_script, scripted, step,
    universe,
};

/// A point of cell A, in metres, as cell B measures it.
fn from_b([x, y, z]: [f32; 3]) -> [f32; 3] {
    let [dx, dy, dz] = APART.map(|units| units as f32 * UNIT);
    [x - dx, y - dy, z - dz]
}

/// Code that refers to the location `place`.
fn code(place: Handle) -> Deferred {
    Deferred {
        resume: 0,
        globals: vec![Value::Int(3)],
        locals: vec![Value::Location(place)],
    }
}

fn new_place(state: &mut State, at: [f32; 3]) -> Handle {
    state.locations.push((at, 0.0));
    state.location_cells.push(state.current_cell);
    Handle(state.locations.len() as u32)
}

/// Where the location that `deferred` refers to is.
fn place(state: &State, deferred: &Deferred) -> [f32; 3] {
    let Some(Value::Location(Handle(number))) = deferred.locals.first() else {
        panic!("no location in {deferred:?}");
    };
    state.locations[*number as usize - 1].0
}

/// Tells `walker` in cell A to walk to the first of `places` and to run code
/// about the second. More code about the third waits.
pub fn keep_places(universe: &mut Universe, walker: SimId, [walk, act, wait]: [[f32; 3]; 3]) {
    universe.with_cell_script_state_mut(A, |state| {
        let queue = [
            Action::Move {
                to: Target::Point(walk, 0.0),
                run: true,
                range: 1.0,
                force_ms: None,
            },
            Action::Code {
                script: "k_walk".into(),
                deferred: code(new_place(state, act)),
                ai: false,
                code: None,
                origin_cell: A,
            },
        ];
        let queued = |action| Queued {
            action,
            started_ms: None,
        };
        state.actions.insert(walker.0, queue.map(queued).into());
        let deferred = code(new_place(state, wait));
        state.delayed.push(Delayed {
            due_ms: 60_000,
            order: 1,
            caller: ObjectId(walker.0),
            script: "k_walk".into(),
            deferred,
            spell: None,
            talk: None,
            cue: None,
            run: None,
            ai: false,
            code: None,
            bench: false,
            origin_cell: A,
        });
    });
}

/// The three places that `walker` was told by [`keep_places`].
pub fn kept_places(state: &State, walker: SimId) -> [[f32; 3]; 3] {
    let [goes, acts] = &state.actions[&walker.0][..] else {
        panic!("two actions: {:?}", state.actions);
    };
    let Action::Move {
        to: Target::Point(walk, _),
        ..
    } = goes.action
    else {
        panic!("it walks first: {goes:?}");
    };
    let Action::Code { deferred, .. } = &acts.action else {
        panic!("then its code runs: {acts:?}");
    };
    let waiting = &state.delayed[0].deferred;
    [walk, place(state, deferred), place(state, waiting)]
}

/// The places a character still has to walk to, and those its waiting code
/// refers to, are the same places after it crossed.
#[test]
fn queued_places_stay_where_they_are() {
    let mut universe = universe(&arenas(&[A, B]), 1);
    step(&mut universe, 1);
    let walker = commoner(&mut universe, A);
    let places = [[1.0, 2.0, 3.0], [4.0, 5.0, 6.0], [7.0, 8.0, 9.0]];
    for (cell, at) in [(A, [60.0; 3]), (B, [50.0; 3])] {
        universe.with_cell_script_state_mut(cell, |state| new_place(state, at));
    }
    keep_places(&mut universe, walker, places);

    assert!(universe.rehome_entity(walker, A, B));
    let state = universe.cell_script_state(B).expect("cell B");
    for (now, was) in kept_places(state, walker).into_iter().zip(places) {
        assert!(close(now, from_b(was)), "{was:?} is at {now:?} in cell B");
    }
    assert_eq!(state.locations[0].0, [50.0; 3], "cell B keeps its own");
    let left = universe.cell_script_state(A).expect("cell A");
    assert!(left.actions.is_empty() && left.delayed.is_empty());
}

/// A character comes from cell B with code that waits, and cell B is stored
/// before it runs. The code runs at its time. It does not when the module that
/// the character is in now has no such script, or another one by that name.
#[test]
fn waiting_code_outlives_the_cell_it_began_in() {
    let counts = r#"IncrementGlobalNumber("LATE", 1)"#;
    let waits = format!("DelayCommand(0.1, {counts}); ActionWait(0.1); ActionDoCommand({counts});");
    let other = format!("{counts}; {waits}");
    for (there, late, told) in [
        (Some(&waits), Some(2), None),
        (Some(&other), None, Some("another version")),
        (None, None, Some("missing")),
    ] {
        let ground = approved_tests::proving_ground;
        let library = there.map_or_else(library, |body| scripted([("waits", body)]));
        let mut universe = universe(
            &[
                (A, ground().with_scripts(library)),
                (B, ground().with_scripts(scripted([("waits", &waits)]))),
            ],
            1,
        );
        step(&mut universe, 1);
        let walker = commoner(&mut universe, B);
        run_script(&mut universe, B, "waits", ObjectId(walker.0));
        step(&mut universe, 2);
        assert!(universe.rehome_entity(walker, B, A));
        universe.demote_cell(B).expect("nobody is in it");
        for tick in 3..40 {
            step(&mut universe, tick);
        }
        let numbers = &universe.campaign().scripts.numbers;
        assert_eq!(global(numbers, "LATE").copied(), late, "{told:?}");
        let state = universe.cell_script_state(A).expect("cell A");
        assert!(state.delayed.is_empty() && !state.actions.contains_key(&walker.0));
        let report = universe.cell(A).expect("cell A").sim().script_report();
        assert_eq!(report.faults, [""; 0]);
        if let Some(told) = told {
            let lines = report.trace_lines();
            let lines = lines.iter().filter(|line| line.contains(told)).count();
            assert_eq!(lines, 2, "{told}: once for each piece of code");
        }
    }
}

/// A blade touches somebody at `point` in the middle of a swing.
pub fn touch(point: [f32; 3]) -> Contact {
    Contact {
        victim: SimId(1),
        pending: 1.0,
        delivered: 0,
        touched_ms: 8,
        started_ms: 8,
        delivered_ms: 0,
        point,
        direction: [1.0, 0.0, 0.0],
        turned: false,
        drawn: false,
    }
}

/// There and back again changes nothing that a character keeps.
#[test]
fn a_round_trip_changes_nothing() {
    let mut universe = universe(&arenas(&[A, B]), 1);
    step(&mut universe, 1);
    let body = avatar(&mut universe, Seat(0));
    edit(&mut universe, A, |snapshot| {
        let body = snapshot
            .entities
            .iter_mut()
            .find(|entity| entity.id == body);
        let fighter = body.and_then(|body| body.fighter.as_mut()).expect("body");
        let at = [12.0, -8.0, 40.0];
        fighter.mind.troop.spot = Some(at);
        fighter.swing.contacts[0] = Some(touch(at));
    });
    let look = |universe: &mut Universe, cell| {
        let snapshot = crate::snapshot(universe, cell);
        let body = snapshot.get(body).expect("body");
        (body.player, body.fighter)
    };
    let before = look(&mut universe, A);
    assert!(universe.rehome_entity(body, A, B));
    let there = look(&mut universe, B);
    let fighter = there.1.expect("body");
    let hit = fighter.swing.contacts[0].map(|contact| contact.point);
    for at in [fighter.mind.troop.spot, hit] {
        assert_eq!(at, Some([-188.0, -8.0, -25.0]));
    }
    assert!(universe.rehome_entity(body, B, A));
    assert_eq!(look(&mut universe, A), before);
}
