//! A script's push in Classic combat slides its targets in every area: in one
//! without players, in one that moves, and through a doorway into the next one
//! (proposed and approved 2026-12-23).

use std::sync::Arc;

use collision::{BoxWorld, UNIT};
use script_ncs::vm::ObjectId;
use sim::combat::missiles::Missile;
use sim::hooks::{Hooks, ModHooks, ModeCaps, SimModeSpec};
use sim::module::ModuleData;
use sim::motion::AnimTable;
use sim::script::actions::{Action, Queued, Target};
use sim::script::{Talent, Talents};
use sim::{
    CellFrame, CellId, CellKind, Level, PortalSpec, Seat, SimId, Universe, WorldConfig, frame_xform,
};

use crate::anchors::inside;
use crate::origins::space;
use crate::{
    A, APART, B, avatar, edit, load_cells, origin, portal, save, scripted_with, shot, snapshot,
    step,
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
/// The feet of a character are this far under its origin, in units.
const STANDS: f32 = 24.125;

/// The row of the power that pushes, and its script. It pushes everybody within
/// 2 m away from the one who casts it, for 0.1 s.
const ROW: u16 = 1;
const PUSH: &str = "\
    location lHere = GetLocation(OBJECT_SELF);
    object oNear = GetFirstObjectInShape(SHAPE_SPHERE, 2.0, lHere);
    while (GetIsObjectValid(oNear)) {
        if (oNear != OBJECT_SELF)
            ApplyEffectToObject(DURATION_TYPE_TEMPORARY, EffectForcePushed(), oNear, 0.1);
        oNear = GetNextObjectInShape(SHAPE_SPHERE, 2.0, lHere);
    }";

/// A mod with Classic combat's movement and powers, which a player can turn on
/// and off, as kjk's own Classic mode.
struct Classic;

impl ModHooks for Classic {
    fn digest(&self) -> [u8; 32] {
        [0xC1; 32]
    }

    fn hooks(&self) -> Hooks {
        Hooks {
            sim_modes: vec![SimModeSpec {
                mod_index: 0,
                caps: ModeCaps::COMBAT_ACTION | ModeCaps::COMBAT_AI | ModeCaps::FORCE_CAST,
                ground_nav: true,
                switchable: true,
            }],
            ..Hooks::default()
        }
    }
}

/// `level` in Classic combat, with a power whose script is `PUSH`.
fn classic(level: Level) -> Level {
    // Scripts run in a module only. This one has nothing in it.
    let ground = approved_tests::proving_ground();
    let mut module = ModuleData::clone(ground.module().expect("it is a module"));
    module.placements.clear();
    let talents = Talents {
        spells: vec![Talent::default(); usize::from(ROW) + 1],
        impacts: vec![String::new(), "push".into()],
        ..Talents::default()
    };
    level
        .with_module(module)
        .with_scripts(scripted_with([("push", PUSH)], talents))
        .with_mods(Some(Arc::new(Classic)))
}

/// A wide flat floor at the height `z` (units).
fn floor(z: i32) -> Level {
    approved_tests::init_stage_plugins();
    let ground = BoxWorld::floor(FLOOR_HALF_M, z as f32 * UNIT, 1.0);
    let anims = Arc::new(AnimTable::stand_in());
    classic(Level::new("floor", Arc::new(ground), anims))
}

/// Two areas: what the first is, the level of each, and the frame of the second
/// in the first.
type Areas = (
    CellKind,
    fn(CellId) -> Level,
    fn(&mut Universe) -> CellFrame,
);

/// Two areas side by side, which stand still.
const BESIDE: Areas = (
    CellKind::Module,
    |_| floor(0),
    |_| CellFrame::at_units(B, NEXT_DOOR),
);

/// Open space, where the player is, and the inside of a ship that flies through
/// it at 3,000 m/s.
const IN_SPACE: Areas = (
    CellKind::Space,
    |cell| {
        if cell == A {
            classic(space())
        } else {
            floor(0)
        }
    },
    |universe| aboard(universe, [0; 3], 3_000.0),
);

/// An area that stands still, and the inside of a ship that flies away over
/// its floor at 2 m/s. Both floors are at the same height.
const FLYING_OFF: Areas = (
    CellKind::Module,
    |cell| floor(if cell == A { 0 } else { -APART[2] }),
    |universe| aboard(universe, APART, 2.0),
);

/// The inside of a ship that flies through the first area along X, from the
/// place `at` (units).
fn aboard(universe: &mut Universe, at: [i32; 3], metres_per_second: f32) -> CellFrame {
    let hull = Missile {
        from_ms: universe.campaign().clock.time_ms,
        ..shot(
            avatar(universe, Seat(0)),
            at.map(|units| units as f32),
            [metres_per_second / UNIT, 0.0, 0.0],
        )
    };
    let hull = (universe.spawn_bolt_in_cell(A, hull)).expect("the cell has ids left");
    inside(B, A, hull)
}

/// Builds `areas` with Classic mode turned on in both.
fn build((kind, level, second): Areas) -> Universe {
    let config = WorldConfig::one_seat();
    let root = CellFrame::root(A).of_kind(kind);
    let mut universe = Universe::new_multi_cell(3, A, root, config, level(A)).expect("cell A");
    let frame = second(&mut universe);
    (universe.activate_cell(B, frame, level(B), config)).expect("room for it");
    for cell in [A, B] {
        edit(&mut universe, cell, |snapshot| {
            snapshot.active_sim_modes = vec![0];
        });
    }
    step(&mut universe, 1);
    universe
}

/// Puts someone into `cell` who pushes, and someone 1.5 m away from them. Their
/// floor is at the height `z` (units).
fn pair(universe: &mut Universe, cell: CellId, z: i32) -> [SimId; 2] {
    let pair = [0.0, 1.5].map(|x| {
        let at = [x / UNIT, LINE, z as f32 + STANDS];
        (universe.spawn_npc_in_cell(cell, "COMMONER", "n_common", at, 500, 1))
            .expect("the cell has ids left")
    });
    for tick in 2..40 {
        step(universe, tick);
    }
    pair
}

/// Where `who` stands, in metres, as the cell `seen_from` measures it.
fn stands(universe: &mut Universe, who: SimId, seen_from: CellId) -> [f32; 3] {
    let cell = universe.entity_cell(who).expect("it is in a cell");
    let mut at = origin(&mut snapshot(universe, cell), who).map(|units| units * UNIT);
    (frame_xform(universe.frames(), cell, seen_from).expect("known cells")).move_metres(&mut at);
    at
}

/// Lets the first of `pair` cast the power at the other in `cell`. The game is
/// saved and loaded 80 ms into the slide. Returns how far each of them went
/// over the floors that they were on.
fn push(
    universe: &mut Universe,
    cell: CellId,
    pair: [SimId; 2],
    level: fn(CellId) -> Level,
) -> [[f32; 3]; 2] {
    let cast = Action::Cast {
        row: ROW,
        target: Target::Object(ObjectId(pair[1].0)),
        fake: false,
        cheat: true,
    };
    universe.with_cell_script_state_mut(cell, |state| {
        let queued = Queued {
            action: cast,
            started_ms: None,
        };
        state.actions.insert(pair[0].0, vec![queued]);
    });
    let mut went = [[0.0; 3]; 2];
    for tick in 40..90 {
        let from = pair.map(|who| {
            let cell = universe.entity_cell(who).expect("it is in a cell");
            (cell, stands(universe, who, cell))
        });
        step(universe, tick);
        for ((who, (cell, from)), went) in pair.into_iter().zip(from).zip(&mut went) {
            let to = stands(universe, who, cell);
            *went = std::array::from_fn(|axis| went[axis] + to[axis] - from[axis]);
        }
        if tick == 50 {
            let halfway = went[1][0];
            assert!(
                halfway > 1.0 && halfway < PUSHED_M - 1.0,
                "the save is made on the way, after {halfway} m"
            );
            *universe = load_cells(&save(universe), level);
        }
    }
    went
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
/// the inside of a ship, whose origin is somewhere else in every tick, also when
/// a doorway leads out of the ship.
#[test]
fn a_push_slides_in_every_area() {
    let doorway = Some(portal());
    for (place, areas, doorway, z, moves) in [
        ("beside the player's area", BESIDE, None, 0, false),
        ("in a ship in space", IN_SPACE, None, 0, true),
        ("in a ship", FLYING_OFF, doorway, -APART[2], true),
    ] {
        let mut universe = build(areas);
        if let Some(doorway) = doorway {
            (universe.add_portal(doorway)).expect("a portal within the limits");
        }
        let pair = pair(&mut universe, B, z);
        let was = universe.frames()[&B].origin_mm;
        let went = push(&mut universe, B, pair, areas.1);
        assert_eq!(universe.seat_cell(Seat(0)), Some(A), "{place}");
        assert_eq!(universe.frames()[&B].origin_mm != was, moves, "{place}");
        slid_alone(went, place);
    }
}

/// A character that slides through a doorway into the next area slides on
/// there, and stops after 5 m. It does so too when the next area is the inside
/// of a ship that flies away.
#[test]
fn a_slide_goes_on_through_a_doorway() {
    let mut level_doorway: PortalSpec = portal();
    // Both floors are at the same height in both areas.
    (
        level_doorway.b_to_a_min_units[2],
        level_doorway.b_to_a_max_units[2],
    ) = (
        level_doorway.a_to_b_min_units[2],
        level_doorway.a_to_b_max_units[2],
    );
    for (place, areas, doorway) in [
        ("through a doorway", BESIDE, level_doorway),
        ("into a ship", FLYING_OFF, portal()),
    ] {
        let mut universe = build(areas);
        (universe.add_portal(doorway)).expect("a portal within the limits");
        let pair = pair(&mut universe, A, 0);
        let went = push(&mut universe, A, pair, areas.1);
        let cells = pair.map(|who| universe.entity_cell(who));
        assert_eq!(
            cells,
            [Some(A), Some(B)],
            "{place}: the target went through"
        );
        slid_alone(went, place);
    }
}
