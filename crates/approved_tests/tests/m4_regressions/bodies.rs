//! The places that a character or a shot has in its own state.

use collision::nav::LinkKind;
use sim::combat::ai::YieldStep;
use sim::combat::fighter::{Event, Visual};
use sim::combat::force::PendingCast;
use sim::combat::saber::Thrown;
use sim::combat::saber::blades::Trail;
use sim::combat::saber::grace::Held;
use sim::combat::saber::throw::Flight;
use sim::walk::{LinkCrossing, LinkPhase, Walker};
use sim::{EntityState, Rebase, RigidXform, Seat, SimId};

use crate::crossing::touch;
use crate::{A, arenas, avatar, shot, snapshot, step, universe};

/// `body` with the same place in every field that can have one. The place is
/// `at` in game units and `metres` in metres.
fn with_places(mut body: EntityState, at: [f32; 3], metres: [f32; 3]) -> EntityState {
    let [x, y, z] = at;
    body.position = metres;
    body.missile = Some(shot(SimId(1), at, [1.0, 0.0, 0.0]));
    let player = body.player.as_mut().expect("a character");
    (player.origin, player.takeoff_z) = (at, z);

    let fighter = body.fighter.as_mut().expect("a character");
    let seen = Some(Event::units(at));
    fighter.events = fighter
        .events
        .map(|_| Some(Event::visual(Visual::BLANK, None, seen, 1)));
    fighter.saber.thrown = Some(Thrown {
        flight: Flight::Out,
        at,
        velocity: [1.0, 0.0, 0.0],
        since: 1,
        aim_at: 1,
        hit_until: 1,
        level: 1,
    });
    fighter.force.pending_cast = Some(PendingCast {
        spell_row: 1,
        flags: 0,
        target: SimId(1),
        at_bits: metres.map(f32::to_bits),
        due_ms: 1,
    });
    fighter.trails = fighter.trails.map(|_| {
        Some(Trail {
            muzzle: at,
            direction: [1.0, 0.0, 0.0],
            at_ms: 1,
        })
    });
    fighter.swing.contacts = fighter.swing.contacts.map(|_| Some(touch(at)));
    fighter.grace = fighter.grace.map(|_| {
        Some(Held {
            point: at,
            ..Held::BLANK
        })
    });

    let mind = &mut fighter.mind;
    mind.walker = Some(Walker {
        waypoint: Some(at),
        next: Some(at),
        bumped: Some((SimId(1), [x, y])),
        link: Some(LinkCrossing {
            phase: LinkPhase::InTransit,
            link_index: 0,
            reverse: false,
            kind: LinkKind::Jump,
            leave: at,
            land: at,
            phase_since_ms: 1,
            arc_start: at,
            arc_duration_ms: 1,
            arc_apex_units: z,
        }),
        ..Walker::new(at)
    });
    mind.yield_step = Some(YieldStep {
        to: at,
        by: SimId(1),
        until_ms: 1,
    });
    mind.last_seen = Some((at, 1));
    mind.pace.hide_at = Some(at);
    mind.troop.spot = Some(at);
    body
}

/// Every place of a character and of a shot moves with the origin, and nothing
/// else about them changes.
#[test]
fn every_place_of_a_body_moves() {
    let mut universe = universe(&arenas(&[A]), 1);
    step(&mut universe, 1);
    let player = avatar(&mut universe, Seat(0));
    let body = *snapshot(&mut universe, A).get(player).expect("the player");
    let (at, metres) = ([100.0, 200.0, 300.0], [3.0, 4.0, 5.0]);
    let way = RigidXform {
        delta_mm: [1_016_000, -2_032_000, 508_000],
    };
    let mut moved = with_places(body, at, metres);
    moved.rebase(way);
    let there = with_places(body, way.apply_units(at), way.apply_metres(metres));
    assert_eq!(moved, there);
    assert_eq!(way.apply_units(at), [40_100.0, -79_800.0, 20_300.0]);
}
