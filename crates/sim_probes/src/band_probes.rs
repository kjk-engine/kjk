//! Checks of which bolts go through a doorway that is turned, or that is on a ship which turns
//! (`sim::universe_band`).

use std::sync::Arc;

use collision::BoxWorld;
use sim_core::universe::{CellFrame, CellKind, FrameMotion, Portal, PortalSpec};
use sim_core::{CellId, CraftPos, CrossingEntry, DetQuat, InternId, SimId};
use sim_world::craft::{CraftBody, CraftState, RigidState};
use sim_world::{Missile, Weapon};

use crate::input::TickInput;
use crate::motion::AnimTable;
use crate::universe_band::Candidate;
use crate::world::{StepReason, WorldConfig};
use crate::{Level, Universe};

fn open_level() -> Level {
    Level::new(
        "band_test",
        Arc::new(BoxWorld::new()),
        Arc::new(AnimTable::stand_in()),
    )
    .with_stage_plugins(Vec::new())
}

fn bolt_candidate(
    portal_id: u32,
    source_cell: CellId,
    target_cell: CellId,
    sim_id: u32,
    at: [f32; 3],
    is_past: bool,
    flies: [f32; 3],
) -> Candidate {
    Candidate {
        entry: CrossingEntry {
            target_cell,
            source_cell,
            sim_id: SimId(sim_id),
            portal_id,
        },
        at,
        is_past,
        stays: false,
        flies: Some(flies),
    }
}

pub fn rotated_portal_accepts_forward_bolt_and_rejects_backward_bolt() {
    let cell_a = CellId(0);
    let cell_b = CellId(1);
    let config = WorldConfig::one_seat();
    let mut universe =
        Universe::new_multi_cell(3, cell_a, CellFrame::root(cell_a), config, open_level())
            .expect("universe starts");
    universe
        .activate_cell(cell_b, CellFrame::root(cell_b), open_level(), config)
        .expect("second cell activates");

    let quarter = std::f64::consts::FRAC_1_SQRT_2;
    let rot_90 = DetQuat::about([0.0, 0.0, 1.0], quarter, quarter);
    let rest_90 = CellFrame::root(cell_a)
        .at_craft(CraftPos::ORIGIN, rot_90)
        .expect("origin fits")
        .way_to_parent();

    let spec = PortalSpec {
        id: 1,
        cell_a,
        cell_b,
        a_to_b_min_units: [10.0, -40.0, -40.0],
        a_to_b_max_units: [50.0, 40.0, 40.0],
        b_to_a_min_units: [-50.0, -40.0, -40.0],
        b_to_a_max_units: [-10.0, 40.0, 40.0],
        band_half_depth_units: 160.0,
        open: true,
    };
    let mut portal_90 = Portal::new(spec.clone());
    portal_90.rest = [rest_90, rest_90];
    universe.replace_portals(vec![portal_90], |_| true);

    // Local +X rotated by +90 deg around Z points along +Y in cell_a.
    let went_90 = universe.who_goes(vec![
        bolt_candidate(
            1,
            cell_a,
            cell_b,
            10,
            [0.0, 30.0, 0.0],
            false,
            [-20.0, 500.0, 0.0],
        ),
        bolt_candidate(
            1,
            cell_a,
            cell_b,
            11,
            [0.0, 30.0, 0.0],
            false,
            [20.0, -500.0, 0.0],
        ),
        bolt_candidate(
            1,
            cell_a,
            cell_b,
            12,
            [0.0, 70.0, 0.0],
            true,
            [0.0, 500.0, 0.0],
        ),
        bolt_candidate(
            1,
            cell_a,
            cell_b,
            13,
            [0.0, 70.0, 0.0],
            true,
            [0.0, -500.0, 0.0],
        ),
    ]);
    let ids_90: Vec<u32> = went_90.iter().map(|entry| entry.sim_id.0).collect();
    assert_eq!(ids_90, vec![10, 12]);

    // 180 deg rotation: local +X points along -X in cell_a.
    let rot_180 = DetQuat::about([0.0, 0.0, 1.0], 1.0, 0.0);
    let rest_180 = CellFrame::root(cell_a)
        .at_craft(CraftPos::ORIGIN, rot_180)
        .expect("origin fits")
        .way_to_parent();
    let mut portal_180 = Portal::new(spec);
    portal_180.rest = [rest_180, rest_180];
    universe.replace_portals(vec![portal_180], |_| true);

    let went_180 = universe.who_goes(vec![
        bolt_candidate(
            1,
            cell_a,
            cell_b,
            20,
            [-30.0, 0.0, 0.0],
            false,
            [-500.0, 0.0, 0.0],
        ),
        bolt_candidate(
            1,
            cell_a,
            cell_b,
            21,
            [-30.0, 0.0, 0.0],
            false,
            [500.0, 0.0, 0.0],
        ),
    ]);
    let ids_180: Vec<u32> = went_180.iter().map(|entry| entry.sim_id.0).collect();
    assert_eq!(ids_180, vec![20]);
}

pub fn anchored_ship_rotated_portal_checks_bolt_in_local_frame() {
    let space = CellId(0);
    let ship = CellId(1);
    let config = WorldConfig::one_seat();
    let space_frame = CellFrame::root(space).of_kind(CellKind::Space);
    let mut universe = Universe::new_multi_cell(3, space, space_frame, config, open_level())
        .expect("space universe starts");

    let quarter = std::f64::consts::FRAC_1_SQRT_2;
    let rot_90 = DetQuat::about([0.0, 0.0, 1.0], quarter, quarter);
    let body = RigidState::at(CraftPos::ORIGIN, rot_90);
    let craft = CraftState {
        body: Some(CraftBody::new(
            InternId::of("test:vehicle/ship"),
            InternId::NONE,
            body,
        )),
        ..CraftState::default()
    };
    let ship_entity = universe
        .spawn_craft_in_cell(space, &craft)
        .expect("ship craft spawns");

    let mut ship_frame = CellFrame::root(ship).of_kind(CellKind::Interior);
    ship_frame.motion = FrameMotion::Anchored {
        cell: space,
        entity: ship_entity,
    };
    universe
        .activate_cell(ship, ship_frame, open_level(), config)
        .expect("ship interior activates");

    let portal = Portal::new(PortalSpec {
        id: 2,
        cell_a: space,
        cell_b: ship,
        a_to_b_min_units: [10.0, -40.0, -40.0],
        a_to_b_max_units: [50.0, 40.0, 40.0],
        b_to_a_min_units: [-50.0, -40.0, -40.0],
        b_to_a_max_units: [-10.0, 40.0, 40.0],
        band_half_depth_units: 160.0,
        open: true,
    });
    universe.replace_portals(vec![portal], |_| true);

    // Ship frame is rotated +90 deg in space, so portal local +X points along +Y in space.
    let went = universe.who_goes(vec![
        bolt_candidate(
            2,
            space,
            ship,
            30,
            [0.0, 30.0, 0.0],
            false,
            [-20.0, 500.0, 0.0],
        ),
        bolt_candidate(
            2,
            space,
            ship,
            31,
            [0.0, 30.0, 0.0],
            false,
            [20.0, -500.0, 0.0],
        ),
    ]);
    let ids: Vec<u32> = went.iter().map(|entry| entry.sim_id.0).collect();
    assert_eq!(ids, vec![30]);
}

fn test_bolt(base: [f32; 3], velocity: [f32; 3]) -> Missile {
    Missile {
        owner: SimId(999),
        weapon: Weapon::UNARMED,
        cadence_ms: 0,
        share: 0,
        base,
        from_ms: 0,
        velocity,
        half_size: 1.0,
        blockable: false,
        until_ms: 5_000,
        lob: None,
        held: None,
        scripted: false,
        power: false,
    }
}

pub fn spinning_anchored_ship_portal_accounts_for_tangential_velocity() {
    let space = CellId(0);
    let ship = CellId(1);
    let config = WorldConfig::one_seat();
    let portal_spec = PortalSpec {
        id: 3,
        cell_a: space,
        cell_b: ship,
        a_to_b_min_units: [10.0, 360.0, -40.0],
        a_to_b_max_units: [50.0, 440.0, 40.0],
        b_to_a_min_units: [-50.0, 360.0, -40.0],
        b_to_a_max_units: [-10.0, 440.0, 40.0],
        band_half_depth_units: 160.0,
        open: true,
    };

    // Case 1: unrotated ship spinning CW (`spin = [0, 0, -2.0] rad/s`).
    // At `r = [30, 400, 0]` units, `ω × r` moves the doorway at ~`+800 u/s` along `+X`.
    let space_frame = CellFrame::root(space).of_kind(CellKind::Space);
    let mut universe = Universe::new_multi_cell(3, space, space_frame, config, open_level())
        .expect("space universe starts");
    let body = RigidState {
        spin: [0.0, 0.0, -2.0],
        ..RigidState::at(CraftPos::ORIGIN, DetQuat::IDENTITY)
    };
    let craft = CraftState {
        body: Some(CraftBody::new(
            InternId::of("test:vehicle/ship"),
            InternId::NONE,
            body,
        )),
        ..CraftState::default()
    };
    let ship_entity = universe
        .spawn_craft_in_cell(space, &craft)
        .expect("ship craft spawns");
    let mut ship_frame = CellFrame::root(ship).of_kind(CellKind::Interior);
    ship_frame.motion = FrameMotion::Anchored {
        cell: space,
        entity: ship_entity,
    };
    universe
        .activate_cell(ship, ship_frame, open_level(), config)
        .expect("ship interior activates");
    universe.replace_portals(vec![Portal::new(portal_spec.clone())], |_| true);

    // Slow `+X` bolt (`+300 u/s`) lags the retreating doorway (`+800 u/s`) -> rejected.
    let bolt_slow = universe
        .spawn_bolt_in_cell(space, test_bolt([30.0, 400.0, 0.0], [300.0, 0.0, 0.0]))
        .expect("slow bolt spawns");
    // Fast `+X` bolt (`+1200 u/s`) overtakes the retreating doorway -> enters ship.
    let bolt_fast = universe
        .spawn_bolt_in_cell(space, test_bolt([30.0, 400.0, 0.0], [1200.0, 0.0, 0.0]))
        .expect("fast bolt spawns");
    // Inside the spinning ship, the doorway is stationary in ship axes: `-X` exits, `+X` stays.
    let bolt_exit = universe
        .spawn_bolt_in_cell(ship, test_bolt([-30.0, 400.0, 0.0], [-500.0, 0.0, 0.0]))
        .expect("exit bolt spawns");
    let bolt_back_in_ship = universe
        .spawn_bolt_in_cell(ship, test_bolt([-30.0, 400.0, 0.0], [500.0, 0.0, 0.0]))
        .expect("backward ship bolt spawns");

    universe.step(1, &TickInput::default(), 8, StepReason::Authority);
    assert_eq!(universe.entity_cell(bolt_slow), Some(space));
    assert_eq!(universe.entity_cell(bolt_fast), Some(ship));
    assert_eq!(universe.entity_cell(bolt_exit), Some(space));
    assert_eq!(universe.entity_cell(bolt_back_in_ship), Some(ship));

    // Case 2: ship rotated +90 deg about Z and spinning CCW (`spin = [0, 0, +2.0] rad/s`).
    // Local `+X` points along space `+Y`; local `r = [30, 400, 0]` sits at space `[-400, 30, 0]`
    // and sweeps along space `-Y` at ~`800 u/s`, sweeping a stationary space bolt into the ship.
    let mut rotated = Universe::new_multi_cell(3, space, space_frame, config, open_level())
        .expect("rotated universe starts");
    let quarter = std::f64::consts::FRAC_1_SQRT_2;
    let rot_90 = DetQuat::about([0.0, 0.0, 1.0], quarter, quarter);
    let body_rot = RigidState {
        spin: [0.0, 0.0, 2.0],
        ..RigidState::at(CraftPos::ORIGIN, rot_90)
    };
    let craft_rot = CraftState {
        body: Some(CraftBody::new(
            InternId::of("test:vehicle/ship"),
            InternId::NONE,
            body_rot,
        )),
        ..CraftState::default()
    };
    let ship_rot = rotated
        .spawn_craft_in_cell(space, &craft_rot)
        .expect("rotated ship spawns");
    let mut ship_rot_frame = CellFrame::root(ship).of_kind(CellKind::Interior);
    ship_rot_frame.motion = FrameMotion::Anchored {
        cell: space,
        entity: ship_rot,
    };
    rotated
        .activate_cell(ship, ship_rot_frame, open_level(), config)
        .expect("rotated ship interior activates");
    rotated.replace_portals(vec![Portal::new(portal_spec)], |_| true);

    let bolt_swept = rotated
        .spawn_bolt_in_cell(space, test_bolt([-400.0, 30.0, 0.0], [0.0, 0.0, 0.0]))
        .expect("stationary swept bolt spawns");
    let bolt_retreat = rotated
        .spawn_bolt_in_cell(space, test_bolt([-400.0, 30.0, 0.0], [0.0, -1200.0, 0.0]))
        .expect("retreating bolt spawns");

    rotated.step(1, &TickInput::default(), 8, StepReason::Authority);
    assert_eq!(rotated.entity_cell(bolt_swept), Some(ship));
    assert_eq!(rotated.entity_cell(bolt_retreat), Some(space));
}
