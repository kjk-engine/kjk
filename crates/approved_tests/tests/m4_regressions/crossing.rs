//! What a character takes along through a portal.

use collision::UNIT;
use script_ncs::vm::{Deferred, Handle, ObjectId, Value};
use sim::script::actions::{Action, Queued, Target};
use sim::script::{Delayed, State};
use sim::{Seat, SimId, Universe};

use crate::{A, APART, B, arenas, avatar, commoner, edit, step, universe};

const WALKER: SimId = SimId(7777);

/// A point of cell A, in metres, as cell B measures it.
fn from_b([x, y, z]: [f32; 3]) -> [f32; 3] {
    let [dx, dy, dz] = APART.map(|units| units as f32 * UNIT);
    [x - dx, y - dy, z - dz]
}

fn close(at: [f32; 3], expected: [f32; 3]) -> bool {
    at.iter()
        .zip(expected)
        .all(|(at, to)| (at - to).abs() < 1e-3)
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

fn crossed(universe: &mut Universe) -> &State {
    assert!(universe.rehome_entity(WALKER, A, B));
    universe.cell_script_state(B).expect("cell B")
}

/// The places a character still has to walk to, and those its waiting code
/// refers to, are the same places after it crossed.
#[test]
fn queued_places_stay_where_they_are() {
    let mut universe = universe(&arenas(&[A, B]), 1);
    step(&mut universe, 1);
    commoner(&mut universe, A, WALKER);
    let (walk, act, wait) = ([1.0, 2.0, 3.0], [4.0, 5.0, 6.0], [7.0, 8.0, 9.0]);
    universe.with_cell_script_state_mut(B, |state| new_place(state, [50.0; 3]));
    universe.with_cell_script_state_mut(A, |state| {
        new_place(state, [60.0; 3]);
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
        state.actions.insert(WALKER.0, queue.map(queued).into());
        let deferred = code(new_place(state, wait));
        state.delayed.push(Delayed {
            due_ms: 60_000,
            order: 1,
            caller: ObjectId(WALKER.0),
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

    let state = crossed(&mut universe);
    let [goes, acts] = &state.actions[&WALKER.0][..] else {
        panic!("two actions: {:?}", state.actions);
    };
    let Action::Move {
        to: Target::Point(at, _),
        ..
    } = goes.action
    else {
        panic!("it walks first: {goes:?}");
    };
    let Action::Code { deferred, .. } = &acts.action else {
        panic!("then its code runs: {acts:?}");
    };
    let waiting = &state.delayed[0].deferred;
    for (now, was) in [
        (at, walk),
        (place(state, deferred), act),
        (place(state, waiting), wait),
    ] {
        assert!(close(now, from_b(was)), "{was:?} is at {now:?} in cell B");
    }
    assert_eq!(state.locations[0].0, [50.0; 3], "cell B keeps its own");
    let left = universe.cell_script_state(A).expect("cell A");
    assert!(left.actions.is_empty() && left.delayed.is_empty());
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
        let mind = &mut body
            .and_then(|body| body.fighter.as_mut())
            .expect("body")
            .mind;
        mind.troop.spot = Some([12.0, -8.0, 40.0]);
    });
    let look = |universe: &mut Universe, cell| {
        let snapshot = crate::snapshot(universe, cell);
        let body = snapshot.get(body).expect("body");
        (body.player, body.fighter)
    };
    let before = look(&mut universe, A);
    assert!(universe.rehome_entity(body, A, B));
    let there = look(&mut universe, B);
    let spot = |(_, fighter): &(_, Option<sim::combat::Fighter>)| {
        fighter.and_then(|fighter| fighter.mind.troop.spot)
    };
    assert_eq!(spot(&there), Some([-188.0, -8.0, -24.0]));
    assert!(universe.rehome_entity(body, B, A));
    assert_eq!(look(&mut universe, A), before);
}
