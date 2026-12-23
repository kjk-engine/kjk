//! A script's push in Classic combat slides its targets in every area: in one
//! without players, in one that moves, and through a doorway into the next one
//! (proposed 2026-12-23, awaiting approval).

use std::sync::Arc;

use collision::{BoxWorld, UNIT};
use script_ncs::vm::ObjectId;
use sim::combat::Sheet;
use sim::combat::missiles::Missile;
use sim::hooks::{Hooks, ModHooks, ModeCaps, SimModeSpec};
use sim::module::ModuleData;
use sim::motion::AnimTable;
use sim::{CellFrame, CellId, Level, PortalSpec, Seat, SimId, Universe, WorldConfig, frame_xform};

use crate::anchors::inside;
use crate::origins::{outside, space};
use crate::{
    A, B, avatar, load_cells, origin, portal, run_script, save, scripted, shot, snapshot, step,
};

/// How far a push slides a character whose way is free, in metres.
const PUSHED_M: f32 = 5.0;
/// How far from there a slide may end. A character's movement rounds its speed
/// to whole units per second.
const OFF_M: f32 = 0.01;
/// Half the width of an area's floor, in metres.
const FLOOR_HALF_M: f32 = 40.0;
/// Where the second area is, seen from the first, in units.
const NEXT_DOOR: [i32; 3] = [200, 0, 0];
/// Where everybody stands on the axis that the push does not use, in units.
/// The player stands at 0, further from the pusher than the push reaches.
const LINE: f32 = 100.0;

/// Pushes everybody within 2 m away from the script's caller, for 0.1 s.
const PUSH: &str = "\
    location lHere = GetLocation(OBJECT_SELF);
    object oNear = GetFirstObjectInShape(SHAPE_SPHERE, 2.0, lHere);
    while (GetIsObjectValid(oNear)) {
        if (oNear != OBJECT_SELF)
            ApplyEffectToObject(DURATION_TYPE_TEMPORARY, EffectForcePushed(), oNear, 0.1);
        oNear = GetNextObjectInShape(SHAPE_SPHERE, 2.0, lHere);
    }";

/// A mod that turns on Classic combat's movement, as kjk's own Classic mode
/// does.
struct Classic;

impl ModHooks for Classic {
    fn digest(&self) -> [u8; 32] {
        [0xC1; 32]
    }

    fn hooks(&self) -> Hooks {
        Hooks {
            sim_modes: vec![SimModeSpec {
                mod_index: 0,
                caps: ModeCaps::COMBAT_ACTION | ModeCaps::COMBAT_AI,
                ground_nav: true,
                switchable: false,
            }],
            ..Hooks::default()
        }
    }
}

/// A wide flat floor in Classic combat, with the script `push`.
fn floor() -> Level {
    approved_tests::init_stage_plugins();
    // Scripts run in a module only. This one has nothing in it.
    let ground = approved_tests::proving_ground();
    let mut module = ModuleData::clone(ground.module().expect("it is a module"));
    module.placements.clear();
    let ground = BoxWorld::floor(FLOOR_HALF_M, 0.0, 1.0);
    Level::new("floor", Arc::new(ground), Arc::new(AnimTable::stand_in()))
        .with_module(module)
        .with_scripts(scripted([("push", PUSH)]))
        .with_mods(Some(Arc::new(Classic)))
}

fn both_floors(_: CellId) -> Level {
    floor()
}

/// Two areas side by side.
fn beside() -> Universe {
    let config = WorldConfig::one_seat();
    let root = CellFrame::root(A);
    let mut universe = Universe::new_multi_cell(3, A, root, config, floor()).expect("cell A");
    (universe.activate_cell(B, CellFrame::at_units(B, NEXT_DOOR), floor(), config))
        .expect("room for it");
    step(&mut universe, 1);
    universe
}

fn ship_in_space(cell: CellId) -> Level {
    if cell == A { space() } else { floor() }
}

/// Open space, where the player is, and the inside of a ship that flies through
/// it at 3,000 m/s.
fn aboard() -> Universe {
    let mut universe = outside(space(), 1, Sheet::dev_jedi());
    let hull = Missile {
        from_ms: universe.campaign().clock.time_ms,
        ..shot(
            avatar(&mut universe, Seat(0)),
            [0.0; 3],
            [3_000.0 / UNIT, 0.0, 0.0],
        )
    };
    let hull = (universe.spawn_bolt_in_cell(A, hull)).expect("the cell has ids left");
    let config = WorldConfig::one_seat();
    (universe.activate_cell(B, inside(B, A, hull), floor(), config)).expect("room for it");
    universe
}

/// Puts someone into `cell` who pushes, and someone 1.5 m away from them.
fn pair(universe: &mut Universe, cell: CellId) -> [SimId; 2] {
    let pair = [0.0, 1.5].map(|x| {
        let at = [x / UNIT, LINE, 24.125];
        (universe.spawn_npc_in_cell(cell, "COMMONER", "n_common", at, 500, 1))
            .expect("the cell has ids left")
    });
    for tick in 2..40 {
        step(universe, tick);
    }
    pair
}

/// Where `who` stands, in metres, as cell A or the inside of the ship that it
/// began in measures it.
fn stands(universe: &mut Universe, who: SimId, home: CellId) -> [f32; 3] {
    let cell = universe.entity_cell(who).expect("it is in a cell");
    let mut at = origin(&mut snapshot(universe, cell), who).map(|units| units * UNIT);
    (frame_xform(universe.frames(), cell, home).expect("known cells")).move_metres(&mut at);
    at
}

/// Lets the first of `pair` push in `cell`. The game is saved and loaded 80 ms
/// into the slide. Returns how far each of them went.
fn push(
    universe: &mut Universe,
    cell: CellId,
    pair: [SimId; 2],
    level: fn(CellId) -> Level,
) -> [[f32; 3]; 2] {
    let from = pair.map(|who| stands(universe, who, cell));
    run_script(universe, cell, "push", ObjectId(pair[0].0));
    let mut halfway = 0.0;
    for tick in 40..90 {
        step(universe, tick);
        if tick == 50 {
            halfway = stands(universe, pair[1], cell)[0] - from[1][0];
            *universe = load_cells(&save(universe), level);
        }
    }
    assert!(
        halfway > 1.0 && halfway < PUSHED_M - 1.0,
        "the save is made on the way, after {halfway} m"
    );
    let to = pair.map(|who| stands(universe, who, cell));
    std::array::from_fn(|who| std::array::from_fn(|axis| to[who][axis] - from[who][axis]))
}

/// Whether the target went 5 m straight away from the pusher, who stayed.
fn slid_alone(went: [[f32; 3]; 2], place: &str) {
    for (went, expected) in went.into_iter().zip([0.0, PUSHED_M]) {
        let off = [went[0] - expected, went[1], went[2]];
        assert!(
            off.iter().all(|off| off.abs() < OFF_M),
            "{place}: {went:?} instead of {expected} m"
        );
    }
}

/// A push slides its target 5 m in an area without players. It does so too in
/// the inside of a ship, whose origin is somewhere else in every tick.
#[test]
fn a_push_slides_in_every_area() {
    type Case = (&'static str, fn() -> Universe, fn(CellId) -> Level, bool);
    let cases: [Case; 2] = [
        ("beside the player's area", beside, both_floors, false),
        ("in a ship", aboard, ship_in_space, true),
    ];
    for (place, build, level, moves) in cases {
        let mut universe = build();
        let pair = pair(&mut universe, B);
        let was = universe.frames()[&B].origin_mm;
        let went = push(&mut universe, B, pair, level);
        assert_eq!(universe.seat_cell(Seat(0)), Some(A), "{place}");
        assert_eq!(universe.frames()[&B].origin_mm != was, moves, "{place}");
        slid_alone(went, place);
    }
}

/// A character that slides through a doorway into the next area slides on
/// there, and stops 5 m from where it was pushed.
#[test]
fn a_slide_goes_on_through_a_doorway() {
    let mut universe = beside();
    let mut doorway = portal();
    // Both floors are at the same height.
    (doorway.b_to_a_min_units[2], doorway.b_to_a_max_units[2]) =
        (doorway.a_to_b_min_units[2], doorway.a_to_b_max_units[2]);
    let doorway: PortalSpec = doorway;
    (universe.add_portal(doorway)).expect("a portal within the limits");
    let pair = pair(&mut universe, A);
    let went = push(&mut universe, A, pair, both_floors);
    let cells = pair.map(|who| universe.entity_cell(who));
    assert_eq!(cells, [Some(A), Some(B)], "the target went through");
    slid_alone(went, "through a doorway");
}
