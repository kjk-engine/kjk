//! Approved tests for M3: jump/drop link physics (D6, D22), NavMesh link
//! storage/codec/digest zero-overhead invariant, unified A* planning with
//! capability/profile filtering (D4, finding 18), Studio D6 warnings,
//! `kjk mod check` area link validation, explicit `LinkCrossing` state machine
//! (findings 16–22), `GroundNav` ballistic arcs, `JaDefault` crossings,
//! per-actor `LinkCaps` (D3, D7, D27), live mode switches, co-op rollback/save/
//! replay/handshake, and pre-KOTOR crossing ordering (section 0 item 5).

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use collision::jumps::{
    JA_RUN_SPEED_MPS, KOTOR_RUN_SPEED_MPS, PLAIN_JUMP, PLAIN_JUMP_RISE, airtime, link_lands,
    link_lands_with_lip, min_run_speed_mps,
};
use collision::nav::{LinkCaps, LinkKind, LinkPenalties, NavMesh, NavProfile, WalkmeshCosts};
use collision::{BoxWorld, Solid, UNIT};
use level_data::area::{AreaFile, LinkKind as AreaLinkKind, NavLink};
use script_ncs::vm::ObjectId;
use session::area_additions::{AreaAdditions, apply_nav_links};
use sim::action::Action;
use sim::combat::ai::Task;
use sim::combat::sheet::Sheet;
use sim::hooks::{
    CombatStepCtx, CombatTickHook, HookKey, Hooks, ModHooks, SimCmdSetNavGoal, SimModeSpec,
    SimV7Host, ValidatedSimCmd, nav_flags, sim_cmd,
};
use sim::module::{Body, ModuleData, ObjectData, ObjectKind, Placement, Spot as ModuleSpot};
use sim::motion::{self, Anim, AnimTable, Ground, MotionState, motion_flags};
use sim::script::actions::{Action as ScriptAction, Target as ScriptTarget};
use sim::script::{Library, MoveRates, Talents};
use sim::walk::WalkerExt as _;
use sim::walk::{LinkPhase, Walker, WithLinks};
use sim::{
    Command, Level, LocomotionMode, Recorder, Recording, Seat, SimId, SimWorld, Snapshot,
    StepReason, TickInput, TickRate, WorldConfig, step,
};
use studio_core::nav as studio_nav;

/// Two CCW triangles (+Z normal) covering `[x0, x1] × [y0, y1]` at height `z`.
fn quad_tris(x0: f32, y0: f32, x1: f32, y1: f32, z: f32) -> [[[f32; 3]; 3]; 2] {
    [
        [[x0, y0, z], [x1, y0, z], [x1, y1, z]],
        [[x0, y0, z], [x1, y1, z], [x0, y1, z]],
    ]
}

/// A solid floor box matching `[x0, x1] × [y0, y1]` with top at `z`.
fn floor_solid(x0: f32, y0: f32, x1: f32, y1: f32, z: f32) -> Solid {
    Solid::level([x0, y0, z - 0.5], [x1, y1, z])
}

/// Verifies `collision::jumps` rise-based air time, absence of crouch lift
/// (1.27 m limit), drops of any vertical distance, `min_run_speed_mps`, and
/// `link_lands` / `link_lands_with_lip` box traces (D6, D22). No installs.
#[test]
fn nav_links_jumps_physics_and_d6_reach() {
    approved_tests::init_stage_plugins();
    assert!((PLAIN_JUMP_RISE - 1.27).abs() < 1e-6);
    assert!(airtime(PLAIN_JUMP, 1.27).is_some());
    assert!(airtime(PLAIN_JUMP, 1.28).is_none());
    // Old crouch-lift reach (1.67 m) must be refused (D22).
    assert!(airtime(PLAIN_JUMP, 1.67).is_none());
    assert!(airtime(PLAIN_JUMP, f32::NAN).is_none());
    assert!(airtime(0.0, 0.0).is_none());

    let apex_m = PLAIN_JUMP * UNIT;
    let t_flat = airtime(PLAIN_JUMP, 0.0).expect("flat jump");
    let t_apex = airtime(PLAIN_JUMP, apex_m).expect("apex jump");
    let t_step_catch = airtime(PLAIN_JUMP, PLAIN_JUMP_RISE).expect("step-catch jump");
    let t_half = airtime(PLAIN_JUMP, 0.5).expect("0.5 m rise");
    let t_down = airtime(PLAIN_JUMP, -1.5).expect("downward jump");

    assert!((t_flat - 2.0 * t_apex).abs() < 1e-5);
    assert!((t_step_catch - t_apex).abs() < 1e-6);
    assert!(t_half < t_flat && t_half > t_apex);
    assert!(t_down > t_flat);

    // Drops return 0.0 m/s for any downward distance, and allow up to STEP.
    assert_eq!(
        min_run_speed_mps([0.0, 0.0, 12.0], [2.0, 0.0, 0.0], PLAIN_JUMP, true).unwrap(),
        0.0
    );
    assert_eq!(
        min_run_speed_mps([0.0, 0.0, 0.0], [1.0, 0.0, 0.4], PLAIN_JUMP, true).unwrap(),
        0.0
    );
    assert!(min_run_speed_mps([0.0, 0.0, 0.0], [1.0, 0.0, 0.6], PLAIN_JUMP, true).is_err());

    // Flat 2.0 m (~3.54 m/s <= 4.0) vs 3.0 m (~5.30 m/s > 4.0, <= 6.35) vs rising.
    let speed_2m = min_run_speed_mps([0.0, 0.0, 0.0], [2.0, 0.0, 0.0], PLAIN_JUMP, false).unwrap();
    let speed_3m = min_run_speed_mps([0.0, 0.0, 0.0], [3.0, 0.0, 0.0], PLAIN_JUMP, false).unwrap();
    let speed_2m_up =
        min_run_speed_mps([0.0, 0.0, 0.0], [2.0, 0.0, 0.8], PLAIN_JUMP, false).unwrap();
    assert!(speed_2m > 3.5 && speed_2m < KOTOR_RUN_SPEED_MPS);
    assert!(speed_3m > KOTOR_RUN_SPEED_MPS && speed_3m < JA_RUN_SPEED_MPS);
    assert!(speed_2m_up > speed_2m);
    assert!(min_run_speed_mps([0.0, 0.0, 0.0], [1.0, 0.0, 1.30], PLAIN_JUMP, false).is_err());

    let world = BoxWorld::new()
        .with(floor_solid(-2.0, -2.0, 2.0, 2.0, 0.0))
        .with(floor_solid(2.5, -2.0, 6.0, 2.0, 0.0))
        .with(floor_solid(-2.0, 3.0, 2.0, 6.0, 1.25))
        .with(floor_solid(-6.0, -2.0, -2.5, 2.0, 1.50))
        .with(floor_solid(7.0, -2.0, 11.0, 2.0, -10.0));

    // 3.0 m flat gap: fails at KOTOR 4.0 m/s, passes at JA 6.35 m/s.
    assert!(
        link_lands(
            &world,
            ([0.5, 0.0, 0.0], [3.5, 0.0, 0.0]),
            PLAIN_JUMP,
            KOTOR_RUN_SPEED_MPS,
            false,
        )
        .is_err()
    );
    assert!(
        link_lands(
            &world,
            ([0.5, 0.0, 0.0], [3.5, 0.0, 0.0]),
            PLAIN_JUMP,
            JA_RUN_SPEED_MPS,
            false,
        )
        .is_ok()
    );

    // 1.25 m rise passes at JA speed; 1.50 m rise refused (no CROUCH_LIFT).
    assert!(
        link_lands(
            &world,
            ([0.0, 1.8, 0.0], [0.0, 3.2, 1.25]),
            PLAIN_JUMP,
            JA_RUN_SPEED_MPS,
            false,
        )
        .is_ok()
    );
    assert!(
        link_lands(
            &world,
            ([-1.5, 0.0, 0.0], [-3.0, 0.0, 1.50]),
            PLAIN_JUMP,
            JA_RUN_SPEED_MPS,
            false,
        )
        .is_err()
    );

    // 10 m deep drop succeeds (falls of any distance allowed).
    assert!(
        link_lands(
            &world,
            ([5.5, 0.0, 0.0], [8.0, 0.0, -10.0]),
            PLAIN_JUMP,
            0.0,
            true,
        )
        .is_ok()
    );

    // Wall obstacle blocks across trace.
    let blocked = BoxWorld::new()
        .with(floor_solid(-2.0, -2.0, 2.0, 2.0, 0.0))
        .with(floor_solid(2.5, -2.0, 6.0, 2.0, 0.0))
        .with(Solid::level([2.0, -2.0, 0.0], [2.5, 2.0, 4.0]));
    assert!(
        link_lands(
            &blocked,
            ([1.0, 0.0, 0.0], [3.0, 0.0, 0.0]),
            PLAIN_JUMP,
            JA_RUN_SPEED_MPS,
            false,
        )
        .is_err()
    );

    // Low ceiling blocks 0.60 m arc lip but clears 0.20 m arc lip.
    let low_ceiling = BoxWorld::new()
        .with(floor_solid(-2.0, -2.0, 2.0, 2.0, 0.0))
        .with(floor_solid(2.5, -2.0, 6.0, 2.0, 0.0))
        .with(Solid::level([-2.0, -2.0, 2.10], [6.0, 2.0, 2.50]));
    assert!(
        link_lands_with_lip(
            &low_ceiling,
            ([1.0, 0.0, 0.0], [3.0, 0.0, 0.0]),
            PLAIN_JUMP,
            JA_RUN_SPEED_MPS,
            false,
            0.60,
        )
        .is_err()
    );
    assert!(
        link_lands_with_lip(
            &low_ceiling,
            ([1.0, 0.0, 0.0], [3.0, 0.0, 0.0]),
            PLAIN_JUMP,
            JA_RUN_SPEED_MPS,
            false,
            0.20,
        )
        .is_ok()
    );
}

/// Verifies that a `NavMesh` with zero links produces bit-identical `encode()`
/// bytes and `digest()` to baseline, and that adding jump/drop links changes
/// `digest()` and round-trips losslessly through `encode()`/`decode()` with
/// CSR adjacency rebuilt. No installs.
#[test]
fn nav_links_zero_overhead_codec_and_digest() {
    approved_tests::init_stage_plugins();
    let mut tris = Vec::new();
    tris.extend(quad_tris(0.0, 0.0, 4.0, 4.0, 0.0));
    tris.extend(quad_tris(6.0, 0.0, 10.0, 4.0, 0.0));
    tris.extend(quad_tris(0.0, 6.0, 4.0, 10.0, 2.5));

    let world = BoxWorld::new()
        .with(floor_solid(0.0, 0.0, 4.0, 4.0, 0.0))
        .with(floor_solid(6.0, 0.0, 10.0, 4.0, 0.0))
        .with(floor_solid(0.0, 6.0, 4.0, 10.0, 2.5));

    let base = NavMesh::build(&tris, 0.38);
    let base_bytes = base.encode();
    let base_digest = base.digest();

    // Decoding zero-link bytes yields identical mesh, bytes, and digest.
    let base_decoded = NavMesh::decode(&base_bytes).expect("decode zero-link mesh");
    assert_eq!(base_decoded, base);
    assert_eq!(base_decoded.encode(), base_bytes);
    assert_eq!(base_decoded.digest(), base_digest);

    // Calling add_links with empty slice or apply_nav_links with empty AreaFile
    // keeps bytes and digest bit-identical.
    let mut empty_links = base.clone();
    assert!(empty_links.add_links(&[], &world).is_empty());
    let empty_area = AreaAdditions {
        area: Some(Arc::new(
            AreaFile::parse("schema_version = 1\nmodule = \"test_area\"\n").unwrap(),
        )),
        ja_prop_triangles: Vec::new(),
    };
    apply_nav_links(&mut empty_links, &world, Some(&empty_area));
    assert_eq!(empty_links.encode(), base_bytes);
    assert_eq!(empty_links.digest(), base_digest);

    // Zero-link route_profile_with_links matches route_round_avoid identically.
    let on_foot = base
        .route_round_avoid(
            [0.5, 0.5, 0.0],
            [3.5, 3.5, 0.0],
            false,
            &|_| true,
            &|_| false,
            NavProfile::Walkmesh,
            WalkmeshCosts::NONE,
            0,
            &[],
        )
        .expect("on-foot route");
    let planned = base
        .route_profile_with_links(
            [0.5, 0.5, 0.0],
            [3.5, 3.5, 0.0],
            false,
            &|_| true,
            &|_| false,
            NavProfile::Walkmesh,
            WalkmeshCosts::NONE,
            0,
            &[],
            LinkCaps::with_run_speed(JA_RUN_SPEED_MPS),
            LinkPenalties::DEFAULT,
            &|_| true,
        )
        .expect("planned route");
    assert_eq!(planned.corners, on_foot);
    assert!(planned.next_link.is_none());

    // Add a two-way flat jump, a one-way downward jump off a 2.5 m ledge, and a drop.
    let mut with_links = base.clone();
    let refused = with_links.add_links(
        &[
            (LinkKind::Jump, [3.8, 2.0, 0.05], [6.2, 2.0, -0.05]),
            (LinkKind::Jump, [2.0, 6.5, 2.5], [2.0, 3.5, 0.0]),
            (LinkKind::Drop, [1.0, 6.5, 2.5], [1.0, 3.5, 0.0]),
        ],
        &world,
    );
    assert!(refused.is_empty(), "all three links valid: {refused:?}");
    assert_eq!(with_links.links.len(), 3);

    // Z coordinates snapped to face floors.
    assert_eq!(with_links.links[0].from[2], 0.0);
    assert_eq!(with_links.links[0].to[2], 0.0);
    // Flat jump is two-way; 2.5 m downward jump is one-way (reverse climb > 1.27 m); drop is one-way.
    assert!(with_links.links[0].min_speed_rev_mps.is_some());
    assert!(with_links.links[1].min_speed_rev_mps.is_none());
    assert!(with_links.links[2].min_speed_rev_mps.is_none());
    assert_eq!(with_links.links[2].min_speed_fwd_mps, 0.0);

    // Digest and encoded bytes differ from baseline and round-trip losslessly.
    assert_ne!(with_links.digest(), base_digest);
    let encoded = with_links.encode();
    assert!(encoded.len() > base_bytes.len());
    let decoded = NavMesh::decode(&encoded).expect("decode mesh with links");
    assert_eq!(decoded, with_links);
    assert_eq!(decoded.digest(), with_links.digest());
    assert_eq!(
        decoded.outgoing_links(with_links.links[0].from_face),
        with_links.outgoing_links(with_links.links[0].from_face)
    );
    assert_eq!(
        decoded.outgoing_links(with_links.links[0].to_face),
        with_links.outgoing_links(with_links.links[0].to_face)
    );

    // Session `apply_nav_links` wires `AreaFile::links` cleanly.
    let mut area = AreaFile::parse("schema_version = 1\nmodule = \"test_area\"\n").unwrap();
    area.links.push(NavLink {
        name: "mod.j1".into(),
        kind: AreaLinkKind::Jump,
        from: [3.8, 2.0, 0.0],
        to: [6.2, 2.0, 0.0],
    });
    let mut via_session = base.clone();
    apply_nav_links(
        &mut via_session,
        &world,
        Some(&AreaAdditions {
            area: Some(Arc::new(area)),
            ja_prop_triangles: Vec::new(),
        }),
    );
    assert_eq!(via_session.links.len(), 1);
    assert_ne!(via_session.digest(), base_digest);
}

/// Verifies unified A* picks the shortest total path across multiple links,
/// supports same-island shortcuts governed by link penalties (D4), routes
/// around closed doors and `link_ok` exclusions, and refuses same-face links.
/// No installs.
#[test]
fn nav_links_astar_shortest_and_penalties() {
    approved_tests::init_stage_plugins();
    // Part A: Two disconnected islands with two jump links (link 0 at y=18, link 1 at y=2).
    let mut tris = Vec::new();
    for strip in 0..5 {
        let y0 = strip as f32 * 4.0;
        let y1 = y0 + 4.0;
        tris.extend(quad_tris(0.0, y0, 6.0, y1, 0.0));
        tris.extend(quad_tris(8.0, y0, 14.0, y1, 0.0));
    }
    let world = BoxWorld::new()
        .with(floor_solid(0.0, 0.0, 6.0, 20.0, 0.0))
        .with(floor_solid(8.0, 0.0, 14.0, 20.0, 0.0));

    let mut nav = NavMesh::build(&tris, 0.38);
    let refused = nav.add_links(
        &[
            // Link 0: far end (y = 18)
            (LinkKind::Jump, [5.5, 18.0, 0.0], [8.5, 18.0, 0.0]),
            // Link 1: near end (y = 2)
            (LinkKind::Jump, [5.5, 2.0, 0.0], [8.5, 2.0, 0.0]),
            // Same-face link (must be refused)
            (LinkKind::Jump, [1.5, 0.5, 0.0], [4.5, 1.0, 0.0]),
        ],
        &world,
    );
    assert_eq!(refused.len(), 1, "only same-face link should be refused");
    assert_eq!(refused[0].0, 2);
    assert_eq!(nav.links.len(), 2);

    let caps = LinkCaps::with_run_speed(JA_RUN_SPEED_MPS);

    // Start near y=2 -> A* chooses Link 1 (not Link 0 in array order).
    let route_near = nav
        .route_profile_with_links(
            [1.0, 2.0, 0.0],
            [13.0, 2.0, 0.0],
            false,
            &|_| true,
            &|_| false,
            NavProfile::Walkmesh,
            WalkmeshCosts::NONE,
            0,
            &[],
            caps,
            LinkPenalties::DEFAULT,
            &|_| true,
        )
        .expect("route via near link");
    let link_near = route_near.next_link.expect("takes link 1");
    assert_eq!(link_near.link_index, 1);
    assert!(!link_near.reverse);
    assert_eq!(route_near.corners.last(), Some(&link_near.leave));

    // Start near y=18 -> A* chooses Link 0.
    let route_far = nav
        .route_profile_with_links(
            [1.0, 18.0, 0.0],
            [13.0, 18.0, 0.0],
            false,
            &|_| true,
            &|_| false,
            NavProfile::Walkmesh,
            WalkmeshCosts::NONE,
            0,
            &[],
            caps,
            LinkPenalties::DEFAULT,
            &|_| true,
        )
        .expect("route via far link");
    assert_eq!(route_far.next_link.expect("takes link 0").link_index, 0);

    // Closed door on Link 1's landing face forces A* to detour via Link 0 to a
    // goal on strip 1 (y = 6) reachable from both ends of Island B.
    let link1_land_face = nav.links[1].to_face;
    nav.faces[link1_land_face as usize].entity = Some(42);
    let route_detour = nav
        .route_profile_with_links(
            [1.0, 2.0, 0.0],
            [13.0, 6.0, 0.0],
            false,
            &|e| e != 42,
            &|_| false,
            NavProfile::Walkmesh,
            WalkmeshCosts::NONE,
            0,
            &[],
            caps,
            LinkPenalties::DEFAULT,
            &|_| true,
        )
        .expect("route around closed door via link 0");
    assert_eq!(
        route_detour
            .next_link
            .expect("falls back to link 0")
            .link_index,
        0
    );
    let route_open = nav
        .route_profile_with_links(
            [1.0, 2.0, 0.0],
            [13.0, 6.0, 0.0],
            false,
            &|_| true,
            &|_| false,
            NavProfile::Walkmesh,
            WalkmeshCosts::NONE,
            0,
            &[],
            caps,
            LinkPenalties::DEFAULT,
            &|_| true,
        )
        .expect("route through open door via link 1");
    assert_eq!(
        route_open
            .next_link
            .expect("uses link 1 when door is open")
            .link_index,
        1
    );
    nav.faces[link1_land_face as usize].entity = None;

    // `link_ok` rejecting Link 1's landing (e.g. duel ring guard) selects Link 0.
    let route_ring = nav
        .route_profile_with_links(
            [1.0, 2.0, 0.0],
            [13.0, 2.0, 0.0],
            false,
            &|_| true,
            &|_| false,
            NavProfile::Walkmesh,
            WalkmeshCosts::NONE,
            0,
            &[],
            caps,
            LinkPenalties::DEFAULT,
            &|land| land[1] > 10.0,
        )
        .expect("route respecting link_ok");
    assert_eq!(route_ring.next_link.expect("takes link 0").link_index, 0);

    // Part B: Same-island shortcut vs detour penalty (D4).
    // U-shaped connected floor with a 2.0 m gap (upper arm y in [0, 3],
    // lower arm y in [5, 8], bridge at x in [15, 18]).
    let mut s_tris = Vec::new();
    for seg in 0..5 {
        let x0 = seg as f32 * 3.0;
        let x1 = x0 + 3.0;
        s_tris.extend(quad_tris(x0, 0.0, x1, 3.0, 0.0));
        s_tris.extend(quad_tris(x0, 5.0, x1, 8.0, 0.0));
    }
    s_tris.extend(quad_tris(15.0, 0.0, 18.0, 3.0, 0.0));
    s_tris.extend(quad_tris(15.0, 3.0, 18.0, 5.0, 0.0));
    s_tris.extend(quad_tris(15.0, 5.0, 18.0, 8.0, 0.0));
    let s_world = BoxWorld::new()
        .with(floor_solid(0.0, 0.0, 18.0, 3.0, 0.0))
        .with(floor_solid(15.0, 0.0, 18.0, 8.0, 0.0))
        .with(floor_solid(0.0, 5.0, 18.0, 8.0, 0.0));
    let mut s_nav = NavMesh::build(&s_tris, 0.38);
    assert_eq!(s_nav.islands, 1);
    let s_refused = s_nav.add_links(
        &[(LinkKind::Jump, [1.5, 2.7, 0.0], [1.5, 5.3, 0.0])],
        &s_world,
    );
    assert!(
        s_refused.is_empty(),
        "same-island shortcut accepted: {s_refused:?}"
    );

    // With default 3.0 m jump penalty, the 2.6 m jump beats the ~30 m detour.
    let takes_shortcut = s_nav
        .route_profile_with_links(
            [1.5, 1.5, 0.0],
            [1.5, 6.5, 0.0],
            false,
            &|_| true,
            &|_| false,
            NavProfile::Walkmesh,
            WalkmeshCosts::NONE,
            0,
            &[],
            caps,
            LinkPenalties::DEFAULT,
            &|_| true,
        )
        .expect("shortcut route");
    assert!(
        takes_shortcut.next_link.is_some(),
        "default penalty should take the same-island shortcut"
    );

    // With a 100 m penalty, A* walks around on foot instead.
    let walks_around = s_nav
        .route_profile_with_links(
            [1.5, 1.5, 0.0],
            [1.5, 6.5, 0.0],
            false,
            &|_| true,
            &|_| false,
            NavProfile::Walkmesh,
            WalkmeshCosts::NONE,
            0,
            &[],
            caps,
            LinkPenalties {
                drop_penalty_mm: 100_000,
                jump_penalty_mm: 100_000,
            },
            &|_| true,
        )
        .expect("on-foot detour route");
    assert!(
        walks_around.next_link.is_none(),
        "high penalty should walk around on foot"
    );
}

/// Verifies `LinkCaps` (`can_jump`, `can_drop`, `max_run_mps` at 4.0 m/s vs
/// 6.35 m/s) and `NavProfile::JaBox` vs `NavProfile::Walkmesh` filtering on
/// `steep` and `covered` faces. No installs.
#[test]
fn nav_links_caps_and_profile_filtering() {
    approved_tests::init_stage_plugins();
    // Island A (z=2.0) -> Island B (z=0.0) has a Drop link.
    // Island A (z=2.0) -> Island C (z=2.0, 3.0 m flat gap) has a Jump link needing ~5.30 m/s.
    let mut tris = Vec::new();
    tris.extend(quad_tris(0.0, 0.0, 4.0, 4.0, 2.0));
    tris.extend(quad_tris(0.0, 6.0, 4.0, 10.0, 0.0));
    tris.extend(quad_tris(7.0, 0.0, 11.0, 4.0, 2.0));
    // Island D (z=2.0, 2.0 m gap to -X) whose landing face will be marked `covered`.
    tris.extend(quad_tris(-6.0, 0.0, -2.0, 4.0, 2.0));
    // Island E: steep ramp triangle (normal.z = 4 / sqrt(52) ~= 0.555 < 0.7, height 1.5 m)
    // joined to a flat shelf at z = 2.0 so `Walkmesh` can jump onto the ramp while `JaBox` cannot.
    let steep_tri = [[0.0, -4.0, 0.5], [4.0, -4.0, 0.5], [4.0, -3.0, 2.0]];
    tris.push(steep_tri);
    tris.extend(quad_tris(0.0, -7.0, 4.0, -4.0, 0.5));

    let world = BoxWorld::new()
        .with(floor_solid(0.0, 0.0, 4.0, 4.0, 2.0))
        .with(floor_solid(0.0, 6.0, 4.0, 10.0, 0.0))
        .with(floor_solid(7.0, 0.0, 11.0, 4.0, 2.0))
        .with(floor_solid(-6.0, 0.0, -2.0, 4.0, 2.0))
        .with(floor_solid(0.0, -7.0, 4.0, -2.5, 0.5));

    let mut nav = NavMesh::build(&tris, 0.38);
    assert!(nav.steep >= 1, "steep ramp triangle must be marked steep");
    // Mark Island D's landing face as `covered` (furniture over floor) before add_links.
    let cov_face = nav
        .locate_profile([-2.5, 2.0, 2.0], 0.5, 0.5, NavProfile::Walkmesh)
        .expect("covered face");
    nav.faces[cov_face as usize].covered = true;

    let refused = nav.add_links(
        &[
            // Link 0: Drop A -> B
            (LinkKind::Drop, [2.0, 3.5, 2.0], [2.0, 6.5, 0.0]),
            // Link 1: 3.2 m Jump A -> C (needs ~5.66 m/s: > 4.0 KOTOR, <= 6.35 JA)
            (LinkKind::Jump, [4.0 - 0.1, 2.0, 2.0], [7.0 + 0.1, 2.0, 2.0]),
            // Link 2: 2.4 m Jump A -> D (covered landing -> ja_valid == false)
            (LinkKind::Jump, [0.2, 2.0, 2.0], [-2.2, 2.0, 2.0]),
            // Link 3: Drop A -> steep ramp on E (steep landing -> ja_valid == false)
            (LinkKind::Drop, [3.0, 0.2, 2.0], [3.0, -3.9, 0.65]),
        ],
        &world,
    );
    assert!(refused.is_empty(), "all links valid: {refused:?}");
    assert!(nav.links[0].ja_valid);
    assert!(nav.links[1].ja_valid);
    assert!(!nav.links[2].ja_valid, "covered landing clears ja_valid");
    assert!(!nav.links[3].ja_valid, "steep landing clears ja_valid");

    let plan = |to: [f32; 3], profile: NavProfile, caps: LinkCaps| {
        nav.route_profile_with_links(
            [2.0, 2.0, 2.0],
            to,
            false,
            &|_| true,
            &|_| false,
            profile,
            WalkmeshCosts::NONE,
            0,
            &[],
            caps,
            LinkPenalties::DEFAULT,
            &|_| true,
        )
    };

    // LinkCaps::NONE refuses both drops and jumps.
    assert!(plan([2.0, 8.0, 0.0], NavProfile::Walkmesh, LinkCaps::NONE).is_none());
    assert!(plan([9.0, 2.0, 2.0], NavProfile::Walkmesh, LinkCaps::NONE).is_none());

    // LinkCaps::DROPS_ONLY allows drops and refuses jumps.
    assert_eq!(
        plan([2.0, 8.0, 0.0], NavProfile::Walkmesh, LinkCaps::DROPS_ONLY)
            .expect("drop allowed")
            .next_link
            .expect("uses drop")
            .link_index,
        0
    );
    assert!(plan([9.0, 2.0, 2.0], NavProfile::Walkmesh, LinkCaps::DROPS_ONLY).is_none());

    // Speed filtering (D6): 3.2 m jump (~5.66 m/s) refused at 4.0 m/s, allowed at 6.35 m/s.
    assert!(
        plan(
            [9.0, 2.0, 2.0],
            NavProfile::Walkmesh,
            LinkCaps::with_run_speed(KOTOR_RUN_SPEED_MPS),
        )
        .is_none(),
        "4.0 m/s character must be refused a 5.66 m/s jump"
    );
    assert_eq!(
        plan(
            [9.0, 2.0, 2.0],
            NavProfile::Walkmesh,
            LinkCaps::with_run_speed(JA_RUN_SPEED_MPS),
        )
        .expect("6.35 m/s character clears jump")
        .next_link
        .expect("uses jump")
        .link_index,
        1
    );

    // Profile filtering: `covered` landing skipped by `JaBox`, traversed by `Walkmesh`.
    let ja_caps = LinkCaps::with_run_speed(JA_RUN_SPEED_MPS);
    // Goal strictly inside the non-covered upper-left triangle of Island D.
    let island_d_open = [-5.0, 3.0, 2.0];
    assert!(
        nav.locate_profile(island_d_open, 1.0, 0.5, NavProfile::JaBox)
            .is_some(),
        "goal triangle on Island D must be open on JaBox"
    );
    assert!(
        plan(island_d_open, NavProfile::JaBox, ja_caps).is_none(),
        "JaBox must skip links with ja_valid == false (covered)"
    );
    assert_eq!(
        plan(island_d_open, NavProfile::Walkmesh, ja_caps)
            .expect("Walkmesh crosses onto covered face")
            .next_link
            .expect("uses link 2")
            .link_index,
        2
    );

    // Profile filtering: `steep` landing skipped by `JaBox`, traversed by `Walkmesh`.
    let island_e_flat = [2.0, -5.5, 0.5];
    assert!(
        nav.locate_profile(island_e_flat, 1.0, 0.5, NavProfile::JaBox)
            .is_some(),
        "flat shelf on Island E must be open on JaBox"
    );
    assert!(
        plan(island_e_flat, NavProfile::JaBox, ja_caps).is_none(),
        "JaBox must skip links onto steep faces"
    );
    assert_eq!(
        plan(island_e_flat, NavProfile::Walkmesh, ja_caps)
            .expect("Walkmesh crosses onto steep face")
            .next_link
            .expect("uses link 3")
            .link_index,
        3
    );
}

/// Verifies Studio D6 validation in `studio_core::nav::check_link`: reports
/// minimum running speed for jumps, warns above 4.0 m/s, and refuses links
/// that fail `link_lands` (rise > 1.27 m, > 6.35 m/s, blocked, same face, or
/// off walkable floor). No installs.
#[test]
fn studio_nav_link_d6_speed_warnings() {
    approved_tests::init_stage_plugins();
    let mut tris = Vec::new();
    tris.extend(quad_tris(0.0, 0.0, 4.0, 4.0, 0.0));
    tris.extend(quad_tris(5.5, 0.0, 10.0, 4.0, 0.0));
    tris.extend(quad_tris(0.0, 5.5, 4.0, 9.5, 1.50));
    tris.extend(quad_tris(0.0, -5.5, 4.0, -1.5, -3.0));

    let world = BoxWorld::new()
        .with(floor_solid(0.0, 0.0, 4.0, 4.0, 0.0))
        .with(floor_solid(5.5, 0.0, 10.0, 4.0, 0.0))
        .with(floor_solid(0.0, 5.5, 4.0, 9.5, 1.50))
        .with(floor_solid(0.0, -5.5, 4.0, -1.5, -3.0));

    let nav = NavMesh::build(&tris, 0.38);

    // 2.0 m flat jump: ~3.54 m/s -> valid, no D6 warning.
    let short_jump = NavLink {
        name: "mod.short".into(),
        kind: AreaLinkKind::Jump,
        from: [3.8, 2.0, 0.0],
        to: [5.8, 2.0, 0.0],
    };
    let short_check = studio_nav::check_link(&nav, &world, &short_jump).expect("short jump valid");
    assert!(short_check.min_speed_mps < KOTOR_RUN_SPEED_MPS);
    assert!(short_check.reverse_min_speed_mps.is_some());
    assert!(short_check.speed_warning.is_none());

    // 3.0 m flat jump: ~5.30 m/s -> valid at JA speed, D6 warning above 4.0 m/s.
    let fast_jump = NavLink {
        name: "mod.fast".into(),
        kind: AreaLinkKind::Jump,
        from: [3.5, 2.0, 0.0],
        to: [6.5, 2.0, 0.0],
    };
    let fast_check = studio_nav::check_link(&nav, &world, &fast_jump).expect("fast jump valid");
    assert!(fast_check.min_speed_mps > KOTOR_RUN_SPEED_MPS);
    assert!(fast_check.min_speed_mps <= JA_RUN_SPEED_MPS);
    let warn = fast_check
        .speed_warning
        .as_deref()
        .expect("D6 warning expected above 4.0 m/s");
    assert!(warn.contains("4.0 m/s"), "warning mentions 4.0 m/s: {warn}");

    // Drop link: 0.0 m/s, one-way, no warning.
    let drop_link = NavLink {
        name: "mod.drop".into(),
        kind: AreaLinkKind::Drop,
        from: [2.0, 0.2, 0.0],
        to: [2.0, -2.0, -3.0],
    };
    let drop_check = studio_nav::check_link(&nav, &world, &drop_link).expect("drop valid");
    assert_eq!(drop_check.min_speed_mps, 0.0);
    assert!(drop_check.reverse_min_speed_mps.is_none());
    assert!(drop_check.speed_warning.is_none());

    // Impossible links refused: > 6.35 m/s, rise > 1.27 m, same face, off floor, wall blocked.
    let too_far = NavLink {
        name: "mod.far".into(),
        kind: AreaLinkKind::Jump,
        from: [2.0, 2.0, 0.0],
        to: [7.0, 2.0, 0.0],
    };
    assert!(studio_nav::check_link(&nav, &world, &too_far).is_err());

    let too_high = NavLink {
        name: "mod.high".into(),
        kind: AreaLinkKind::Jump,
        from: [2.0, 3.8, 0.0],
        to: [2.0, 5.8, 1.50],
    };
    assert!(studio_nav::check_link(&nav, &world, &too_high).is_err());

    let same_face = NavLink {
        name: "mod.same".into(),
        kind: AreaLinkKind::Jump,
        from: [1.5, 0.5, 0.0],
        to: [3.5, 1.0, 0.0],
    };
    assert!(studio_nav::check_link(&nav, &world, &same_face).is_err());

    let off_floor = NavLink {
        name: "mod.void".into(),
        kind: AreaLinkKind::Jump,
        from: [3.8, 2.0, 0.0],
        to: [4.75, 2.0, 0.0],
    };
    assert!(studio_nav::check_link(&nav, &world, &off_floor).is_err());

    let walled = world
        .clone()
        .with(Solid::level([4.5, 0.0, 0.0], [5.0, 4.0, 4.0]));
    assert!(studio_nav::check_link(&nav, &walled, &short_jump).is_err());
}

/// Verifies `kjk mod check` validates `areas/<module>.toml` navigation links:
/// passes drops and jumps within 4.0 m/s cleanly, warns on jumps between
/// 4.0 m/s and 6.35 m/s (failing `--strict`), and refuses jumps above 6.35 m/s
/// or 1.27 m rise. No installs.
#[cfg(feature = "rig")]
#[test]
fn mod_check_validates_area_nav_links() {
    approved_tests::init_stage_plugins();
    use kjk::cli_mod::{OutputFormat, exec_check_with_discovery};

    let tmp = std::env::temp_dir().join(format!("kjk-nav-links-mod-check-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    let no_install = vfs::discover(|_| Some("/nonexistent-kjk-path".to_string()));

    let write_mod = |name: &str, links_toml: &str| {
        let dir = tmp.join(name);
        std::fs::create_dir_all(dir.join("areas")).unwrap();
        std::fs::write(
            dir.join("mod.toml"),
            format!(
                r#"[mod]
id = "{name}"
name = "{name}"
version = "0.1.0"
game = "k1"
engine_api = "0.4"

[capabilities]
areas = true
"#
            ),
        )
        .unwrap();
        std::fs::write(
            dir.join("areas").join("danm13.toml"),
            format!("schema_version = 1\nmodule = \"danm13\"\n\n{links_toml}"),
        )
        .unwrap();
        dir
    };

    // Valid drop + valid 2.0 m jump (<= 4.0 m/s): passes even with --strict.
    let ok_dir = write_mod(
        "nav-ok",
        r#"[[link]]
name = "nav-ok.j1"
kind = "jump"
from = [0.0, 0.0, 0.0]
to = [2.0, 0.0, 0.0]

[[link]]
name = "nav-ok.d1"
kind = "drop"
from = [0.0, 0.0, 5.0]
to = [2.0, 0.0, 0.0]
"#,
    );
    let (code, text) = exec_check_with_discovery(&ok_dir, OutputFormat::Json, true, &no_install);
    let report: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(code, std::process::ExitCode::SUCCESS, "{report}");
    assert_eq!(report["status"], "ok", "{report}");
    assert_eq!(report["warnings"].as_array().unwrap().len(), 0, "{report}");

    // 3.0 m flat jump (~5.30 m/s): passes without --strict with D6 warning, fails --strict.
    let fast_dir = write_mod(
        "nav-fast",
        r#"[[link]]
name = "nav-fast.j1"
kind = "jump"
from = [0.0, 0.0, 0.0]
to = [3.0, 0.0, 0.0]
"#,
    );
    let (code_lax, text_lax) =
        exec_check_with_discovery(&fast_dir, OutputFormat::Json, false, &no_install);
    let report_lax: serde_json::Value = serde_json::from_str(&text_lax).unwrap();
    assert_eq!(code_lax, std::process::ExitCode::SUCCESS, "{report_lax}");
    let warns = report_lax["warnings"].as_array().unwrap();
    assert_eq!(warns.len(), 1, "{report_lax}");
    assert!(
        warns[0].as_str().unwrap().contains("4.0 m/s"),
        "{report_lax}"
    );
    let (code_strict, _) =
        exec_check_with_discovery(&fast_dir, OutputFormat::Json, true, &no_install);
    assert_ne!(code_strict, std::process::ExitCode::SUCCESS);

    // Downhill jump [0,0,0.5] -> [2.0,0,0.0]: forward <= 4.0 m/s, return ~4.36 m/s -> D6 warning.
    let rev_dir = write_mod(
        "nav-rev-fast",
        r#"[[link]]
name = "nav-rev-fast.j1"
kind = "jump"
from = [0.0, 0.0, 0.5]
to = [2.0, 0.0, 0.0]
"#,
    );
    let (code_rev, text_rev) =
        exec_check_with_discovery(&rev_dir, OutputFormat::Json, false, &no_install);
    let report_rev: serde_json::Value = serde_json::from_str(&text_rev).unwrap();
    assert_eq!(code_rev, std::process::ExitCode::SUCCESS, "{report_rev}");
    let rev_warns = report_rev["warnings"].as_array().unwrap();
    assert_eq!(rev_warns.len(), 1, "{report_rev}");
    assert!(
        rev_warns[0].as_str().unwrap().contains("return jump"),
        "{report_rev}"
    );
    let (code_rev_strict, _) =
        exec_check_with_discovery(&rev_dir, OutputFormat::Json, true, &no_install);
    assert_ne!(code_rev_strict, std::process::ExitCode::SUCCESS);

    // 5.0 m flat jump (> 6.35 m/s): refused with error.
    let far_dir = write_mod(
        "nav-far",
        r#"[[link]]
name = "nav-far.j1"
kind = "jump"
from = [0.0, 0.0, 0.0]
to = [5.0, 0.0, 0.0]
"#,
    );
    let (code_far, text_far) =
        exec_check_with_discovery(&far_dir, OutputFormat::Json, false, &no_install);
    let report_far: serde_json::Value = serde_json::from_str(&text_far).unwrap();
    assert_ne!(code_far, std::process::ExitCode::SUCCESS, "{report_far}");
    assert_eq!(report_far["status"], "error", "{report_far}");

    // 1.50 m rise (> 1.27 m): refused with error.
    let high_dir = write_mod(
        "nav-high",
        r#"[[link]]
name = "nav-high.j1"
kind = "jump"
from = [0.0, 0.0, 0.0]
to = [1.0, 0.0, 1.5]
"#,
    );
    let (code_high, text_high) =
        exec_check_with_discovery(&high_dir, OutputFormat::Json, false, &no_install);
    let report_high: serde_json::Value = serde_json::from_str(&text_high).unwrap();
    assert_ne!(code_high, std::process::ExitCode::SUCCESS, "{report_high}");
    assert_eq!(report_high["status"], "error", "{report_high}");

    let _ = std::fs::remove_dir_all(&tmp);
}

// ============================================================================
// M3 Part 2 shared sim-world helpers (findings 16-22, D3, D5, D6, D7, D27)
// ============================================================================

const DT_MS: u32 = 16;

struct AllOpen;

impl sim::walk::Ways for AllOpen {
    fn door(&self, _index: u32) -> sim::ObjectState {
        sim::ObjectState {
            state: 1,
            ..Default::default()
        }
    }
}

/// Subdivides `[x0, x1] × [y0, y1]` at height `z` into 2 m tiles so `NavMesh`
/// faces stay local and link endpoints never share a single face by accident.
fn tiled_floor_tris(x0: f32, y0: f32, x1: f32, y1: f32, z: f32) -> Vec<[[f32; 3]; 3]> {
    let nx = ((x1 - x0) / 2.0).ceil().max(1.0) as usize;
    let ny = ((y1 - y0) / 2.0).ceil().max(1.0) as usize;
    let dx = (x1 - x0) / nx as f32;
    let dy = (y1 - y0) / ny as f32;
    let mut out = Vec::with_capacity(nx * ny * 2);
    for ix in 0..nx {
        for iy in 0..ny {
            let ax = x0 + ix as f32 * dx;
            let bx = ax + dx;
            let ay = y0 + iy as f32 * dy;
            let by = ay + dy;
            out.extend(quad_tris(ax, ay, bx, by, z));
        }
    }
    out
}

/// Minimal `ModHooks` exposing a switchable `ground_nav` mode at mod index 0
/// and a command queue for `SimCmd::SetNavGoal`.
struct LinkTestMod {
    specs: Vec<SimModeSpec>,
    queued: Mutex<Vec<ValidatedSimCmd>>,
}

impl LinkTestMod {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            specs: vec![SimModeSpec {
                mod_index: 0,
                caps: sim::hooks::ModeCaps::COMBAT_ACTION | sim::hooks::ModeCaps::COMBAT_AI,
                ground_nav: true,
                switchable: true,
            }],
            queued: Mutex::new(Vec::new()),
        })
    }

    fn set_nav_goal(&self, actor: SimId, goal_m: [f32; 3], range_m: f32, run: bool) {
        let flags = if run { nav_flags::RUN } else { 0 };
        self.queued
            .lock()
            .unwrap()
            .push(ValidatedSimCmd::SetNavGoal(SimCmdSetNavGoal {
                kind: sim_cmd::SET_NAV_GOAL,
                flags,
                actor: actor.0,
                target: 0,
                point_m: goal_m,
                range_m,
            }));
    }
}

struct LinkCmdEmitter(Arc<LinkTestMod>);

impl CombatTickHook for LinkCmdEmitter {
    fn combat_tick(&self, _ctx: &CombatStepCtx, host: &mut dyn SimV7Host) {
        let cmds: Vec<ValidatedSimCmd> = self.0.queued.lock().unwrap().drain(..).collect();
        for cmd in cmds {
            let _ = host.emit_sim_cmd(0, cmd);
        }
    }
}

struct ArcLinkTestMod(Arc<LinkTestMod>);

impl ModHooks for ArcLinkTestMod {
    fn hooks(&self) -> Hooks {
        let mut hooks = Hooks {
            sim_modes: self.0.specs.clone(),
            ..Hooks::default()
        };
        hooks
            .combat_tick
            .insert(
                HookKey {
                    priority: 0,
                    mod_index: 0,
                    entry: 0,
                },
                Box::new(LinkCmdEmitter(Arc::clone(&self.0))),
            )
            .unwrap();
        hooks
    }

    fn digest(&self) -> [u8; 32] {
        [0x33; 32]
    }

    fn sim_modes(&self) -> &[SimModeSpec] {
        &self.0.specs
    }
}

/// Builds a synthetic `Level` from floor slabs `(x0, y0, x1, y1, z)`, optional
/// extra solids, navigation links, optional `ModuleData`, optional `Library`,
/// and an optional `LinkTestMod`.
fn build_link_level(
    name: &str,
    floors: &[(f32, f32, f32, f32, f32)],
    extra_solids: &[Solid],
    links: &[(LinkKind, [f32; 3], [f32; 3])],
    module: Option<ModuleData>,
    library: Option<Library>,
    mod_impl: Option<Arc<LinkTestMod>>,
) -> Level {
    let mut tris = Vec::new();
    let mut world = BoxWorld::new();
    for &(x0, y0, x1, y1, z) in floors {
        tris.extend(tiled_floor_tris(x0, y0, x1, y1, z));
        world = world.with(floor_solid(x0, y0, x1, y1, z));
    }
    for &solid in extra_solids {
        world = world.with(solid);
    }
    let mut nav = NavMesh::build(&tris, 0.38);
    if !links.is_empty() {
        let refused = nav.add_links(links, &world);
        assert!(
            refused.is_empty(),
            "level {name} refused links: {refused:?}"
        );
    }
    let mut level =
        Level::new(name, Arc::new(world), Arc::new(AnimTable::stand_in())).with_nav(nav);
    if let Some(m) = module {
        level = level.with_module(m);
    }
    if let Some(lib) = library {
        level = level.with_scripts(lib);
    }
    if let Some(m) = mod_impl {
        level = level.with_mods(Some(Arc::new(ArcLinkTestMod(m))));
    }
    level
}

fn make_module(name: &str, entry_m: [f32; 3], placements: Vec<Placement>) -> ModuleData {
    ModuleData {
        minutes_per_hour: 0,
        game: "kjk".to_string(),
        name: name.to_string(),
        title: String::new(),
        area: name.to_string(),
        area_title: String::new(),
        area_tag: String::new(),
        entry: ModuleSpot {
            position: entry_m,
            yaw: 0.0,
        },
        placements,
        templates: Default::default(),
        repute: sim::module::Repute {
            rows: vec![vec![100, 0], vec![0, 100]],
        },
        force_costs: Vec::new(),
        force_items: Vec::new(),
        globals: BTreeMap::new(),
        module_scripts: Vec::new(),
        area_scripts: Vec::new(),
        players: 1,
        map: None,
        traps: Vec::new(),
        bags: Vec::new(),
        area_stealth: Default::default(),
        ranges: sim::module::Ranges {
            party_combat_m: 30.0,
            ..Default::default()
        },
        force: Default::default(),
        disable_transit: false,
        unescapable: false,
        encounter_tables: Default::default(),
    }
}

fn make_body(appearance: u16, walk_mps: f32, run_mps: f32) -> Body {
    Body {
        appearance,
        size: 3,
        movement: 0,
        walk_mps,
        run_mps,
        head_arc_h: 0.0,
        bag: 0,
        destroy_ms: 0,
        fade_ms: None,
        bulk: None,
    }
}

fn make_creature(tag: &str, pos_m: [f32; 3], faction: u8, body: Option<Body>) -> ObjectData {
    let mut sheet = Sheet::dev_soldier();
    sheet.max_hp = 200;
    let mut obj = ObjectData::creature(tag, tag, pos_m, sheet);
    obj.kind = ObjectKind::Creature;
    obj.faction = faction;
    obj.body = body;
    obj
}

fn step_one(world: &mut SimWorld, tick: &mut u64, input: &TickInput) -> Snapshot {
    *tick += 1;
    step(world, *tick, input, DT_MS, StepReason::Authority)
}

fn toggle_ground_nav(world: &mut SimWorld, tick: &mut u64, active: bool) -> Snapshot {
    let mut input = TickInput::default();
    input.act(
        Seat(0),
        Action::SetModMode {
            mod_index: 0,
            active,
        },
    );
    step_one(world, tick, &input)
}

fn feet_of_entity(snap: &Snapshot, id: SimId) -> [f32; 3] {
    let ent = snap.get(id).expect("entity exists");
    if let Some(ps) = ent.player {
        [
            ps.origin[0] * UNIT,
            ps.origin[1] * UNIT,
            (ps.origin[2] + motion::SOLE_Z) * UNIT,
        ]
    } else {
        ent.position
    }
}

fn flat_dist_m(a: [f32; 3], b: [f32; 3]) -> f32 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2)).sqrt()
}

fn dist3_m(a: [f32; 3], b: [f32; 3]) -> f32 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

/// Mutates a snapshot in place and restores `world` from it (preserving scripts).
fn edit_world(world: &mut SimWorld, f: impl FnOnce(&mut Snapshot)) {
    let scripts = world.script_state().clone();
    let mut snap = world.snapshot();
    f(&mut snap);
    world
        .restore_from(&snap, &world.level().clone())
        .expect("restore edited snapshot");
    world.set_script_state(scripts);
}

fn place_entity_m(snap: &mut Snapshot, id: SimId, feet_m: [f32; 3]) {
    let ent = snap
        .entities
        .iter_mut()
        .find(|e| e.id == id)
        .expect("entity to place");
    ent.position = feet_m;
    ent.velocity = [0.0; 3];
    if let Some(ps) = ent.player.as_mut() {
        ps.origin = [
            feet_m[0] / UNIT,
            feet_m[1] / UNIT,
            feet_m[2] / UNIT - motion::SOLE_Z,
        ];
        ps.velocity = [0.0; 3];
        ps.ground = Some(Ground::World);
    }
}

fn queue_move(world: &mut SimWorld, id: SimId, goal_m: [f32; 3], run: bool, range_m: f32) {
    let mut state = world.script_state().clone();
    state.queue(
        ObjectId(id.0),
        ScriptAction::Move {
            to: ScriptTarget::Point(goal_m, 0.0),
            run,
            range: range_m,
            force_ms: None,
        },
    );
    world.set_script_state(state);
}

fn queue_attack(world: &mut SimWorld, id: SimId, target: SimId) {
    let mut state = world.script_state().clone();
    state.queue(
        ObjectId(id.0),
        ScriptAction::Attack {
            target: ObjectId(target.0),
            passive: false,
        },
    );
    world.set_script_state(state);
}

fn find_object_id(snap: &Snapshot, index: u32) -> SimId {
    snap.entities
        .iter()
        .find(|e| matches!(e.kind, sim::Kind::Object(_, i) if i == index))
        .expect("placed object entity")
        .id
}

fn lib_with_rates(walk_mps: f32, run_mps: f32) -> Library {
    Library::new(
        script_ncs::catalog::Catalog::default(),
        BTreeMap::new(),
        Talents::default(),
    )
    .with_move_rates(MoveRates {
        player: Some((walk_mps, run_mps)),
        default: Some((walk_mps, run_mps)),
    })
}

/// `GroundNav` crosses jump and drop links via `SimCmd::SetNavGoal`,
/// scripted `ActionMoveToPoint`, and `Task::Follow`, while manual WASD
/// walking into a link does nothing (D7). No installs.
#[test]
fn ground_nav_crosses_jump_and_drop_links() {
    approved_tests::init_stage_plugins();
    let floors = [
        (0.0, 0.0, 4.0, 4.0, 0.0),   // Island A
        (5.5, 0.0, 9.5, 4.0, 0.6),   // Island B (+0.6 m rise, 1.9 m jump ~= 4.45 m/s)
        (5.5, 6.0, 9.5, 10.0, -2.5), // Island C (drop)
    ];
    let links = [
        (LinkKind::Jump, [3.8, 2.0, 0.0], [5.7, 2.0, 0.6]),
        (LinkKind::Drop, [7.5, 3.7, 0.6], [7.5, 6.3, -2.5]),
    ];
    let npc = make_creature("mover", [1.5, 1.0, 0.0], 0, Some(make_body(0, 1.6, 5.0)));
    let follower = make_creature("follower", [1.5, 3.0, 0.0], 0, Some(make_body(0, 1.6, 5.0)));
    let module = make_module(
        "gnav_links",
        [1.5, 2.0, 0.0],
        vec![Placement::Own(npc), Placement::Own(follower)],
    );
    let mod_impl = LinkTestMod::new();
    let level = build_link_level(
        "gnav_links",
        &floors,
        &[],
        &links,
        Some(module),
        Some(lib_with_rates(1.6, 5.0)),
        Some(Arc::clone(&mod_impl)),
    );
    let config = WorldConfig {
        seats: 1,
        spawn: [1.5, 2.0, 0.0],
        ..WorldConfig::one_seat()
    };
    let mut world = SimWorld::new(config, level).expect("world");
    let mut tick = 0;
    let snap0 = toggle_ground_nav(&mut world, &mut tick, true);
    assert_eq!(
        world.active_sim_modes().locomotion_mode(),
        LocomotionMode::GroundNav
    );
    let player_id = snap0.body(Seat(0)).expect("player").id;
    let npc_id = find_object_id(&snap0, 0);
    let follower_id = find_object_id(&snap0, 1);

    // D7: Manual WASD + jump toward the jump link stays clamped on Island A.
    edit_world(&mut world, |snap| {
        place_entity_m(snap, player_id, [3.2, 2.0, 0.0]);
    });
    let mut wasd_saw_crossing = false;
    for _ in 0..80 {
        let mut input = TickInput::default();
        input.insert(
            Seat(0),
            Command {
                forward: 127,
                up: 127,
                ..Command::default()
            },
        );
        let snap = step_one(&mut world, &mut tick, &input);
        if snap.link_crossings.iter().any(|(id, _)| *id == player_id) {
            wasd_saw_crossing = true;
        }
    }
    let after_wasd = feet_of_entity(&world.snapshot(), player_id);
    assert!(
        !wasd_saw_crossing && after_wasd[0] < 4.5 && after_wasd[2].abs() < 0.3,
        "manual WASD must not cross links in GroundNav: pos={after_wasd:?}"
    );

    // Set follower to Task::Follow player; queue scripted ActionMoveToPoint on npc;
    // send SimCmd::SetNavGoal on player -> all three cross Jump link to Island B.
    edit_world(&mut world, |snap| {
        place_entity_m(snap, player_id, [1.5, 2.0, 0.0]);
        place_entity_m(snap, npc_id, [1.5, 1.0, 0.0]);
        place_entity_m(snap, follower_id, [1.5, 3.0, 0.0]);
        let f_ent = snap
            .entities
            .iter_mut()
            .find(|e| e.id == follower_id)
            .unwrap();
        let fighter = f_ent.fighter.as_mut().unwrap();
        fighter.mind.leader = Some(Seat(0));
        fighter.mind.task = Task::Follow;
    });
    mod_impl.set_nav_goal(player_id, [8.0, 2.0, 0.6], 0.5, true);
    queue_move(&mut world, npc_id, [8.0, 1.2, 0.6], true, 0.5);

    let mut player_jumped_anim = false;
    let mut saw_player_crossing = false;
    for _ in 0..320 {
        let snap = step_one(&mut world, &mut tick, &TickInput::default());
        if snap
            .link_crossings
            .iter()
            .any(|(id, c)| *id == player_id && c.phase == LinkPhase::InTransit)
        {
            saw_player_crossing = true;
            if snap
                .get(player_id)
                .and_then(|e| e.player)
                .is_some_and(|p| p.legs.anim == Anim::BOTH_JUMP1)
            {
                player_jumped_anim = true;
            }
        }
    }
    let snap_b = world.snapshot();
    let p_b = feet_of_entity(&snap_b, player_id);
    let n_b = feet_of_entity(&snap_b, npc_id);
    let f_b = feet_of_entity(&snap_b, follower_id);
    assert!(
        saw_player_crossing,
        "player should cross Jump link via SetNavGoal"
    );
    assert!(
        player_jumped_anim,
        "GroundNav jump arc should play BOTH_JUMP1"
    );
    assert!(
        p_b[0] > 5.5 && (p_b[2] - 0.6).abs() < 0.25,
        "player must land on Island B: {p_b:?}"
    );
    assert!(
        n_b[0] > 5.5 && (n_b[2] - 0.6).abs() < 0.25,
        "scripted mover must land on Island B: {n_b:?}"
    );
    assert!(
        f_b[0] > 5.5 && (f_b[2] - 0.6).abs() < 0.25,
        "follower must cross Jump link to Island B: {f_b:?}"
    );

    // Now cross the Drop link to Island C via SetNavGoal, ActionMoveToPoint, and Task::Follow.
    mod_impl.set_nav_goal(player_id, [7.5, 8.5, -2.5], 0.5, true);
    queue_move(&mut world, npc_id, [6.7, 8.5, -2.5], false, 0.5);
    for _ in 0..320 {
        step_one(&mut world, &mut tick, &TickInput::default());
    }
    let snap_c = world.snapshot();
    let p_c = feet_of_entity(&snap_c, player_id);
    let n_c = feet_of_entity(&snap_c, npc_id);
    let f_c = feet_of_entity(&snap_c, follower_id);
    assert!(
        p_c[1] > 6.0 && (p_c[2] + 2.5).abs() < 0.25,
        "player must drop onto Island C: {p_c:?}"
    );
    assert!(
        n_c[1] > 6.0 && (n_c[2] + 2.5).abs() < 0.25,
        "scripted mover must drop onto Island C: {n_c:?}"
    );
    assert!(
        f_c[1] > 6.0 && (f_c[2] + 2.5).abs() < 0.25,
        "follower must drop onto Island C: {f_c:?}"
    );
}

/// `JaDefault` crosses flat gaps, elevated ledges, and one-way drops for
/// walking & running scripted moves, followers, and combat AI. No installs.
#[test]
fn ja_default_crosses_jump_and_drop_links() {
    approved_tests::init_stage_plugins();
    let floors = [
        (0.0, 0.0, 5.0, 5.0, 0.0),     // Island A
        (6.4, 0.0, 11.4, 5.0, 0.0),    // Island B (flat 1.4 m gap)
        (6.4, 6.4, 11.4, 11.4, 0.55),  // Island C (elevated +0.55 m ledge)
        (12.8, 6.4, 17.8, 11.4, -2.2), // Island D (one-way drop)
    ];
    let links = [
        (LinkKind::Jump, [4.7, 2.5, 0.0], [6.7, 2.5, 0.0]),
        (LinkKind::Jump, [8.9, 4.7, 0.0], [8.9, 6.7, 0.55]),
        (LinkKind::Drop, [11.1, 8.9, 0.55], [13.1, 8.9, -2.2]),
    ];
    let walker_npc = make_creature("walk_npc", [1.5, 2.5, 0.0], 0, Some(make_body(0, 1.6, 5.5)));
    let follower_npc = make_creature(
        "follow_npc",
        [1.5, 1.2, 0.0],
        0,
        Some(make_body(0, 1.6, 5.5)),
    );
    let mut fighter_npc =
        make_creature("hostile", [1.5, 3.8, 0.0], 1, Some(make_body(0, 1.6, 5.5)));
    fighter_npc.sheet = Some(Sheet::dev_jedi());
    let module = make_module(
        "ja_links",
        [9.0, 8.9, 0.55],
        vec![
            Placement::Own(walker_npc),
            Placement::Own(follower_npc),
            Placement::Own(fighter_npc),
        ],
    );
    let level = build_link_level(
        "ja_links",
        &floors,
        &[],
        &links,
        Some(module),
        Some(lib_with_rates(1.6, 5.0)),
        None,
    );
    let config = WorldConfig {
        seats: 1,
        spawn: [9.0, 8.9, 0.55],
        ..WorldConfig::one_seat()
    };
    let mut world = SimWorld::new(config, level).expect("ja world");
    let mut tick = 0;
    let snap0 = step_one(&mut world, &mut tick, &TickInput::default());
    let player_id = snap0.body(Seat(0)).unwrap().id;
    let walk_id = find_object_id(&snap0, 0);
    let follow_id = find_object_id(&snap0, 1);
    let hostile_id = find_object_id(&snap0, 2);

    edit_world(&mut world, |snap| {
        place_entity_m(snap, player_id, [9.0, 8.9, 0.55]);
        place_entity_m(snap, walk_id, [1.5, 2.5, 0.0]);
        place_entity_m(snap, follow_id, [1.5, 1.2, 0.0]);
        place_entity_m(snap, hostile_id, [1.5, 3.8, 0.0]);
        let f = snap
            .entities
            .iter_mut()
            .find(|e| e.id == follow_id)
            .unwrap();
        f.fighter.as_mut().unwrap().mind.leader = Some(Seat(0));
        f.fighter.as_mut().unwrap().mind.task = Task::Follow;
        let h = snap
            .entities
            .iter_mut()
            .find(|e| e.id == hostile_id)
            .unwrap();
        let hf = h.fighter.as_mut().unwrap();
        hf.mind.task = Task::Engage;
        hf.target = Some(player_id);
    });
    // Walking scripted move (`run = false`) must temporarily run across Jump links!
    queue_move(&mut world, walk_id, [15.5, 8.9, -2.2], false, 0.6);
    queue_attack(&mut world, hostile_id, player_id);

    for _ in 0..700 {
        step_one(&mut world, &mut tick, &TickInput::default());
    }
    let snap_end = world.snapshot();
    let w_end = feet_of_entity(&snap_end, walk_id);
    let f_end = feet_of_entity(&snap_end, follow_id);
    let h_end = feet_of_entity(&snap_end, hostile_id);
    assert!(
        w_end[0] > 12.8 && (w_end[2] + 2.2).abs() < 0.3,
        "walking scripted mover must cross flat jump, elevated jump, and drop to Island D: {w_end:?}"
    );
    assert!(
        f_end[1] > 6.4 && (f_end[2] - 0.55).abs() < 0.3,
        "follower must cross flat and elevated jumps to Island C: {f_end:?}"
    );
    assert!(
        h_end[1] > 6.4 && (h_end[2] - 0.55).abs() < 0.3,
        "combat AI must cross flat and elevated jumps to engage player on Island C: {h_end:?}"
    );
}

/// Finding 16: pre-escalated `Walker` (`stage = 1` and `stage = 2`) resets
/// escalation cleanly upon crossing a link; dedicated `align_timeout_ms` and
/// pit-fall abort cleanly clear the crossing and replan without deadlock.
#[test]
fn nav_links_escalated_walker_no_deadlock() {
    approved_tests::init_stage_plugins();
    let floors = [
        (0.0, 0.0, 5.0, 5.0, 0.0),  // Island A
        (6.4, 0.0, 11.4, 5.0, 0.0), // Island B
        (4.8, 0.0, 6.6, 5.0, -3.0), // Pit floor below the gap
    ];
    let links = [(LinkKind::Jump, [4.7, 2.5, 0.0], [6.7, 2.5, 0.0])];
    let npc = make_creature("esc", [1.5, 2.5, 0.0], 0, Some(make_body(0, 1.6, 5.0)));
    let module = make_module("esc_mod", [1.5, 0.8, 0.0], vec![Placement::Own(npc)]);
    let level = build_link_level(
        "esc_mod",
        &floors,
        &[],
        &links,
        Some(module),
        Some(lib_with_rates(1.6, 5.0)),
        None,
    );

    // Part A: stage = 1 and stage = 2 before crossing both reset escalation and cross cleanly.
    for init_stage in [1u8, 2u8] {
        let mut world = SimWorld::new(WorldConfig::one_seat(), level.clone()).expect("world");
        let mut tick = 0;
        let snap0 = step_one(&mut world, &mut tick, &TickInput::default());
        let npc_id = find_object_id(&snap0, 0);
        edit_world(&mut world, |snap| {
            place_entity_m(snap, npc_id, [3.0, 2.5, 0.0]);
            let f = snap
                .entities
                .iter_mut()
                .find(|e| e.id == npc_id)
                .unwrap()
                .fighter
                .as_mut()
                .unwrap();
            let mut w = Walker::new([9.0 / UNIT, 2.5 / UNIT, -motion::SOLE_Z]);
            w.stage = init_stage;
            w.stalls = 2;
            w.avoid = [SimId(99), SimId(98)];
            f.mind.walker = Some(w);
        });
        queue_move(&mut world, npc_id, [9.0, 2.5, 0.0], true, 0.5);

        let mut saw_reset = false;
        for _ in 0..260 {
            let snap = step_one(&mut world, &mut tick, &TickInput::default());
            if let Some((_, c)) = snap.link_crossings.iter().find(|(id, _)| *id == npc_id)
                && c.phase != LinkPhase::Approach
                && let Some(w) = snap
                    .get(npc_id)
                    .and_then(|e| e.fighter)
                    .and_then(|f| f.mind.walker)
                && w.stage == 0
                && w.avoid == [SimId(0); 2]
            {
                saw_reset = true;
            }
        }
        let end = feet_of_entity(&world.snapshot(), npc_id);
        assert!(
            saw_reset,
            "stage={init_stage} must reset escalation on crossing"
        );
        assert!(
            end[0] > 6.4,
            "pre-escalated stage={init_stage} walker must cross cleanly: {end:?}"
        );
    }

    // Part B: Direct state-machine checks for align_timeout_ms and pit-fall abort.
    let book = &rules::DEFAULTS;
    let empty_ways = WithLinks::new(&AllOpen, LinkCaps::with_run_speed(5.0), false, 5.0);
    let mut w = Walker::new([9.0 / UNIT, 2.5 / UNIT, -motion::SOLE_Z]);
    let mut stuck_at_lip = MotionState::standing([4.5 / UNIT, 2.5 / UNIT, -motion::SOLE_Z], 0.0);
    stuck_at_lip.ground = Some(Ground::World);
    // First command plans Approach, then enters AlignAndRunUp at t = 100 ms.
    let _ = w.command_with_rules(&level, &stuck_at_lip, 100, &empty_ways, book);
    assert!(
        w.is_crossing_link(),
        "must enter AlignAndRunUp near take-off"
    );
    // Hold actor immobile past align_timeout_ms: crossing must abort cleanly!
    stuck_at_lip.velocity = [0.0; 3];
    let _ = w.command_with_rules(
        &level,
        &stuck_at_lip,
        100 + book.walking.links.align_timeout_ms + 50,
        &empty_ways,
        book,
    );
    assert!(
        !w.is_crossing_link() && w.stage == 0 && w.stalls >= 1,
        "align_timeout_ms must abort crossing, reset stage, and increment stalls: stalls={} stage={}",
        w.stalls,
        w.stage
    );

    // Part C: Pit-fall abort when landing on a floor far below `land.z`.
    let mut w2 = Walker::new([9.0 / UNIT, 2.5 / UNIT, -motion::SOLE_Z]);
    let leave_u = [4.7 / UNIT, 2.5 / UNIT, -motion::SOLE_Z];
    let land_u = [6.7 / UNIT, 2.5 / UNIT, -motion::SOLE_Z];
    w2.link = Some(sim::walk::LinkCrossing::in_transit_arc(
        0,
        false,
        LinkKind::Jump,
        leave_u,
        land_u,
        leave_u,
        200,
        5.0,
        book,
    ));
    w2.stage = 2;
    let mut pit_ps =
        MotionState::standing([5.6 / UNIT, 2.5 / UNIT, -3.0 / UNIT - motion::SOLE_Z], 0.0);
    pit_ps.ground = Some(Ground::World);
    let _ = w2.command_with_rules(&level, &pit_ps, 450, &empty_ways, book);
    assert!(
        !w2.is_crossing_link() && w2.stage == 0 && w2.stalls >= 1,
        "pit-fall below land.z must abort crossing cleanly"
    );
}

/// Finding 17 & D6: a 4.0 m/s character is refused a 3.0 m (~5.30 m/s) jump
/// that a 6.35 m/s character clears; a 4.0 m/s scripted mover hits `run_up`
/// against its real 4.0 m/s speed and never bursts to 6.35 m/s; `VSLOW`,
/// `WALK_ONLY`, and `NOMOVE` caps behave accurately. No installs.
#[test]
fn nav_links_paced_and_capped_speeds() {
    approved_tests::init_stage_plugins();
    let floors = [
        (0.0, 0.0, 5.0, 5.0, 0.0),    // Island A
        (7.6, 0.0, 12.6, 5.0, 0.0),   // Island B: 3.0 m gap (~5.30 m/s)
        (0.0, 6.4, 5.0, 11.4, 0.0),   // Island C: 1.8 m gap (~3.18 m/s <= 4.0)
        (0.0, -6.5, 5.0, -1.5, -2.0), // Island D: drop
    ];
    let links = [
        (LinkKind::Jump, [4.8, 2.5, 0.0], [7.8, 2.5, 0.0]),
        (LinkKind::Jump, [2.5, 4.7, 0.0], [2.5, 6.5, 0.0]),
        (LinkKind::Drop, [2.5, 0.2, 0.0], [2.5, -2.0, -2.0]),
    ];

    // Part A: 4.0 m/s mover refused 3.0 m jump, crosses 1.8 m jump at <= 4.6 m/s (no 6.35 burst!).
    let slow_npc = make_creature(
        "kotor_4mps",
        [2.5, 2.5, 0.0],
        0,
        Some(make_body(0, 1.6, 4.0)),
    );
    let fast_npc = make_creature("ja_fast", [1.5, 2.5, 0.0], 0, Some(make_body(0, 2.0, 6.35)));
    let module = make_module(
        "paced_mod",
        [0.8, 0.8, 0.0],
        vec![Placement::Own(slow_npc), Placement::Own(fast_npc)],
    );
    let level = build_link_level(
        "paced_mod",
        &floors,
        &[],
        &links,
        Some(module),
        Some(lib_with_rates(1.6, 4.0)),
        None,
    );
    let mut world = SimWorld::new(WorldConfig::one_seat(), level.clone()).expect("world");
    let mut tick = 0;
    let snap0 = step_one(&mut world, &mut tick, &TickInput::default());
    let slow_id = find_object_id(&snap0, 0);
    let fast_id = find_object_id(&snap0, 1);

    // Send slow (4.0 m/s) and fast (6.35 m/s) toward Island B (3.0 m gap).
    queue_move(&mut world, slow_id, [10.0, 2.5, 0.0], true, 0.5);
    queue_move(&mut world, fast_id, [10.0, 2.5, 0.0], true, 0.5);
    for _ in 0..240 {
        step_one(&mut world, &mut tick, &TickInput::default());
    }
    let snap_b = world.snapshot();
    assert!(
        feet_of_entity(&snap_b, slow_id)[0] < 5.2,
        "4.0 m/s character must be refused the 5.30 m/s jump: {:?}",
        feet_of_entity(&snap_b, slow_id)
    );
    assert!(
        feet_of_entity(&snap_b, fast_id)[0] > 7.6,
        "6.35 m/s character must clear the 5.30 m/s jump: {:?}",
        feet_of_entity(&snap_b, fast_id)
    );

    // Now send the 4.0 m/s scripted mover across the 1.8 m jump to Island C and record peak speed.
    edit_world(&mut world, |snap| {
        place_entity_m(snap, slow_id, [2.5, 2.5, 0.0]);
    });
    queue_move(&mut world, slow_id, [2.5, 9.0, 0.0], true, 0.5);
    let mut peak_horiz_mps = 0.0_f32;
    for _ in 0..260 {
        let snap = step_one(&mut world, &mut tick, &TickInput::default());
        if let Some(ps) = snap.get(slow_id).and_then(|e| e.player) {
            let spd = (ps.velocity[0].powi(2) + ps.velocity[1].powi(2)).sqrt() * UNIT;
            peak_horiz_mps = peak_horiz_mps.max(spd);
        }
    }
    let slow_c = feet_of_entity(&world.snapshot(), slow_id);
    assert!(
        slow_c[1] > 6.4,
        "4.0 m/s mover must cross 1.8 m jump against its real run_up speed: {slow_c:?}"
    );
    assert!(
        peak_horiz_mps < 4.7,
        "4.0 m/s scripted mover must not burst to 6.35 m/s during link crossing (peak {peak_horiz_mps:.2} m/s)"
    );

    // Part B: Verify `VSLOW`, `WALK_ONLY`, and `NOMOVE` caps via `body_link_caps`.
    let book = &rules::DEFAULTS;
    let vslow_npc = make_creature("vslow", [2.5, 2.5, 0.0], 0, Some(make_body(0, 0.8, 2.0)));
    let walk_only_npc = make_creature("wonly", [2.5, 2.5, 0.0], 0, Some(make_body(0, 1.6, 4.0)));
    let mut nomove_body = make_body(0, 0.0, 0.0);
    nomove_body.movement = Body::NOMOVE;
    let nomove_npc = make_creature("nomove", [2.5, 2.5, 0.0], 0, Some(nomove_body));
    let cap_mod = make_module(
        "cap_mod",
        [0.8, 0.8, 0.0],
        vec![
            Placement::Own(vslow_npc),
            Placement::Own(walk_only_npc),
            Placement::Own(nomove_npc),
        ],
    );
    let cap_level = build_link_level(
        "cap_mod",
        &floors,
        &[],
        &links,
        Some(cap_mod),
        Some(lib_with_rates(1.6, 4.0)),
        None,
    );
    let mut cap_world =
        SimWorld::new(WorldConfig::one_seat(), cap_level.clone()).expect("cap world");
    let mut cap_snap = cap_world.snapshot();
    let vslow_id = find_object_id(&cap_snap, 0);
    let wonly_id = find_object_id(&cap_snap, 1);
    let nomove_id = find_object_id(&cap_snap, 2);
    cap_snap
        .entities
        .iter_mut()
        .find(|e| e.id == wonly_id)
        .unwrap()
        .fighter
        .as_mut()
        .unwrap()
        .effects
        .worn_traits |= sim::combat::gear::traits::WALK_ONLY;

    let (vslow_caps, vslow_run) = sim::target::body_link_caps(
        &cap_level,
        &cap_snap,
        cap_snap.get(vslow_id).unwrap(),
        false,
        book,
    );
    assert!(
        vslow_caps.can_jump && vslow_caps.can_drop && (vslow_run - 2.0).abs() < 0.05,
        "VSLOW caps={vslow_caps:?} run={vslow_run}"
    );
    assert!(
        cap_level
            .nav()
            .unwrap()
            .route_profile_with_links(
                [2.5, 2.5, 0.0],
                [2.5, 9.0, 0.0],
                false,
                &|_| true,
                &|_| false,
                NavProfile::Walkmesh,
                WalkmeshCosts::NONE,
                0,
                &[],
                vslow_caps,
                LinkPenalties::DEFAULT,
                &|_| true,
            )
            .is_none(),
        "VSLOW (2.0 m/s) must be refused a 3.18 m/s jump"
    );

    let (walk_only_caps, _) = sim::target::body_link_caps(
        &cap_level,
        &cap_snap,
        cap_snap.get(wonly_id).unwrap(),
        false,
        book,
    );
    assert!(
        !walk_only_caps.can_jump && walk_only_caps.can_drop,
        "WALK_ONLY must drop yes / jump no: {walk_only_caps:?}"
    );

    let (nomove_caps, _) = sim::target::body_link_caps(
        &cap_level,
        &cap_snap,
        cap_snap.get(nomove_id).unwrap(),
        false,
        book,
    );
    assert_eq!(
        nomove_caps,
        LinkCaps::NONE,
        "NOMOVE must return LinkCaps::NONE"
    );
}

/// Finding 18: two links converging on a shared landing `[0, 0, 0.6]` from
/// `[0, 3, 0]` and `[3, 0, 0]` never hijack each other's take-off or link index.
#[test]
fn nav_links_shared_landing_no_hijack() {
    approved_tests::init_stage_plugins();
    let floors = [
        (-2.0, 2.0, 2.0, 6.0, 0.0),  // Platform N
        (2.0, -2.0, 6.0, 2.0, 0.0),  // Platform E
        (-1.2, -1.2, 1.2, 1.2, 0.6), // Center shared landing `[0, 0, 0.6]`
    ];
    // Two links converging on `[0, 0, 0.6]` (2.2 m + 0.6 m rise ~= 5.15 m/s <= 6.35 m/s under D22).
    let links = [
        (LinkKind::Jump, [0.0, 2.2, 0.0], [0.0, 0.0, 0.6]), // Link 0 (from N)
        (LinkKind::Jump, [2.2, 0.0, 0.0], [0.0, 0.0, 0.6]), // Link 1 (from E)
    ];
    for use_ground_nav in [true, false] {
        let npc_n = make_creature("from_n", [0.0, 5.2, 0.0], 0, Some(make_body(0, 1.6, 6.0)));
        let npc_e = make_creature("from_e", [5.2, 0.0, 0.0], 0, Some(make_body(0, 1.6, 6.0)));
        let module = make_module(
            "shared_land",
            [0.0, 0.0, 0.6],
            vec![Placement::Own(npc_n), Placement::Own(npc_e)],
        );
        let mod_impl = use_ground_nav.then(LinkTestMod::new);
        let level = build_link_level(
            "shared_land",
            &floors,
            &[],
            &links,
            Some(module),
            Some(lib_with_rates(1.6, 6.0)),
            mod_impl,
        );
        let mut world = SimWorld::new(WorldConfig::one_seat(), level).expect("world");
        let mut tick = 0;
        let snap0 = if use_ground_nav {
            toggle_ground_nav(&mut world, &mut tick, true)
        } else {
            step_one(&mut world, &mut tick, &TickInput::default())
        };
        let player_id = snap0.body(Seat(0)).unwrap().id;
        let id_n = find_object_id(&snap0, 0);
        let id_e = find_object_id(&snap0, 1);

        // Move player aside so center landing is clear.
        edit_world(&mut world, |snap| {
            place_entity_m(snap, player_id, [-1.1, -1.1, 0.6]);
            place_entity_m(snap, id_n, [0.0, 5.2, 0.0]);
            place_entity_m(snap, id_e, [5.2, 0.0, 0.0]);
        });
        queue_move(&mut world, id_n, [0.0, 0.3, 0.6], true, 0.6);
        queue_move(&mut world, id_e, [0.3, 0.0, 0.6], true, 0.6);

        let mut saw_n_link0 = false;
        let mut saw_e_link1 = false;
        for _ in 0..260 {
            let snap = step_one(&mut world, &mut tick, &TickInput::default());
            for &(id, crossing) in &snap.link_crossings {
                if id == id_n {
                    assert_eq!(
                        crossing.link_index, 0,
                        "actor N must never hijack link 1 (mode ground_nav={use_ground_nav})"
                    );
                    saw_n_link0 = true;
                }
                if id == id_e {
                    assert_eq!(
                        crossing.link_index, 1,
                        "actor E must never hijack link 0 (mode ground_nav={use_ground_nav})"
                    );
                    saw_e_link1 = true;
                }
            }
        }
        let end_n = feet_of_entity(&world.snapshot(), id_n);
        let end_e = feet_of_entity(&world.snapshot(), id_e);
        assert!(
            saw_n_link0 && saw_e_link1,
            "both actors must cross their own link"
        );
        assert!(
            flat_dist_m(end_n, [0.0, 0.0, 0.6]) < 1.8 && (end_n[2] - 0.6).abs() < 0.25,
            "actor N landed on center: {end_n:?}"
        );
        assert!(
            flat_dist_m(end_e, [0.0, 0.0, 0.6]) < 1.8 && (end_e[2] - 0.6).abs() < 0.25,
            "actor E landed on center: {end_e:?}"
        );
    }
}

/// Finding 19, D3, D27: `target::Walk` routes across links (`direct == false`);
/// legless droid (`Library::with_grounded`) drops yes / jumps no / zero `command.up`;
/// `GroundNav` click/use across a link emits `Action::CrossLink` and crosses via
/// `step_link_arc`. No installs.
#[test]
fn nav_links_click_walk_and_legless_droid() {
    approved_tests::init_stage_plugins();
    let floors = [
        (0.0, 0.0, 5.0, 5.0, 0.0),   // Island A
        (6.4, 0.0, 11.4, 5.0, 0.0),  // Island B (Jump)
        (0.0, 6.4, 5.0, 11.4, -2.0), // Island C (Drop)
    ];
    let links = [
        (LinkKind::Jump, [4.7, 2.5, 0.0], [6.7, 2.5, 0.0]),
        (LinkKind::Drop, [2.5, 4.7, 0.0], [2.5, 6.7, -2.0]),
    ];
    let mut placeable_b = ObjectData::unknown("plc_b", [9.0, 2.5, 0.0], 0.0);
    placeable_b.kind = ObjectKind::Placeable;
    placeable_b.useable = true;
    let mut placeable_c = ObjectData::unknown("plc_c", [2.5, 9.0, -2.0], 0.0);
    placeable_c.kind = ObjectKind::Placeable;
    placeable_c.useable = true;
    // Appearance 1 is a legless droid (grounded = true).
    let droid = make_creature("t3m4", [2.5, 2.5, 0.0], 0, Some(make_body(1, 1.6, 4.5)));
    let module = make_module(
        "click_walk",
        [2.5, 2.5, 0.0],
        vec![
            Placement::Own(placeable_b),
            Placement::Own(placeable_c),
            Placement::Own(droid),
        ],
    );
    let lib = lib_with_rates(1.6, 5.5).with_grounded(vec![false, true]);
    let mod_impl = LinkTestMod::new();
    let level = build_link_level(
        "click_walk",
        &floors,
        &[],
        &links,
        Some(module),
        Some(lib),
        Some(Arc::clone(&mod_impl)),
    );
    let mut world = SimWorld::new(WorldConfig::one_seat(), level.clone()).expect("world");
    let mut tick = 0;
    let snap0 = toggle_ground_nav(&mut world, &mut tick, true);
    let player_id = snap0.body(Seat(0)).unwrap().id;
    let droid_id = find_object_id(&snap0, 2);

    // Part A: Legless droid caps (drops yes, jumps no) and zero `command.up`.
    let droid_ent = snap0.get(droid_id).expect("droid entity");
    let (droid_caps, droid_run) =
        sim::target::body_link_caps(&level, &snap0, droid_ent, false, &rules::DEFAULTS);
    assert!(
        !droid_caps.can_jump && droid_caps.can_drop,
        "legless droid must drop yes / jump no: {droid_caps:?}"
    );
    let droid_ways = WithLinks::new(&AllOpen, droid_caps, false, droid_run);
    let droid_ps = droid_ent.player.unwrap();
    let spot_b = sim::target::Spot {
        at: [9.0, 2.5, 0.0],
        within: 1.5,
        reach: 2.0,
    };
    let spot_c = sim::target::Spot {
        at: [2.5, 9.0, -2.0],
        within: 1.5,
        reach: 2.0,
    };
    let mut droid_jump_walk = sim::target::Walk::new(
        &level,
        &droid_ways,
        &droid_ps,
        0,
        spot_b,
        sim::target::Choice::Use,
        snap0.time_ms,
    );
    assert!(
        droid_jump_walk.direct(),
        "legless droid must not route across a jump-only gap"
    );
    if let sim::target::Stride::Steer(cmd) =
        droid_jump_walk.stride(&level, &droid_ways, &droid_ps, spot_b, snap0.time_ms + 16)
    {
        assert_eq!(cmd.up, 0, "legless droid must never emit command.up > 0");
    }

    // Legless droid DOES route across the Drop link to Island C with zero `command.up`.
    let mut droid_drop_walk = sim::target::Walk::new(
        &level,
        &droid_ways,
        &droid_ps,
        1,
        spot_c,
        sim::target::Choice::Use,
        snap0.time_ms,
    );
    assert!(
        !droid_drop_walk.direct(),
        "legless droid must route across a drop link"
    );
    if let sim::target::Stride::Steer(cmd) =
        droid_drop_walk.stride(&level, &droid_ways, &droid_ps, spot_c, snap0.time_ms + 16)
    {
        assert_eq!(
            cmd.up, 0,
            "legless droid drop must never emit command.up > 0"
        );
    }
    // Live scripted walk for legless droid: drops onto Island C, never jumps onto Island B.
    queue_move(&mut world, droid_id, [9.0, 2.5, 0.0], true, 0.5);
    for _ in 0..80 {
        step_one(&mut world, &mut tick, &TickInput::default());
    }
    assert!(
        feet_of_entity(&world.snapshot(), droid_id)[0] < 5.2,
        "legless droid must stay on Island A when asked to jump"
    );
    queue_move(&mut world, droid_id, [2.5, 9.0, -2.0], true, 0.5);
    for _ in 0..240 {
        step_one(&mut world, &mut tick, &TickInput::default());
    }
    assert!(
        feet_of_entity(&world.snapshot(), droid_id)[1] > 6.4,
        "legless droid must drop onto Island C: {:?}",
        feet_of_entity(&world.snapshot(), droid_id)
    );

    // Part B: Humanoid GroundNav click/use walk across Jump link via `Action::CrossLink`!
    edit_world(&mut world, |snap| {
        place_entity_m(snap, player_id, [2.5, 2.5, 0.0]);
    });
    let snap_start = world.snapshot();
    let me_start = snap_start.get(player_id).unwrap();
    let (p_caps, p_run) =
        sim::target::body_link_caps(&level, &snap_start, me_start, true, &rules::DEFAULTS);
    assert!(p_caps.can_jump && p_caps.can_drop);
    let p_ways = WithLinks::new(&AllOpen, p_caps, true, p_run);
    let kept = sim::target::KeptIn::new(&level, &p_ways, &snap_start, 0);
    let mut click_walk = sim::target::Walk::new(
        &level,
        &kept,
        &me_start.player.unwrap(),
        0,
        spot_b,
        sim::target::Choice::Use,
        snap_start.time_ms,
    );
    assert!(
        !click_walk.direct(),
        "humanoid click-walk across jump link must route with direct == false"
    );

    let mut sent_cross_link = false;
    let mut arrived = false;
    for _ in 0..320 {
        let snap_now = world.snapshot();
        let me = snap_now.get(player_id).unwrap();
        let kept_now = sim::target::KeptIn::new(&level, &p_ways, &snap_now, 0);
        let mut input = TickInput::default();
        match click_walk.stride(
            &level,
            &kept_now,
            &me.player.unwrap(),
            spot_b,
            snap_now.time_ms,
        ) {
            sim::target::Stride::Steer(cmd) => {
                let server_crossing = snap_now
                    .link_crossings
                    .iter()
                    .any(|(id, c)| *id == player_id && c.phase == LinkPhase::InTransit);
                if !server_crossing
                    && let Some((link_index, reverse)) = click_walk.take_pending_link_cross()
                {
                    input.act(
                        Seat(0),
                        Action::CrossLink {
                            link_index,
                            reverse,
                        },
                    );
                    sent_cross_link = true;
                }
                input.insert(Seat(0), cmd);
            }
            sim::target::Stride::Arrived => {
                arrived = true;
                break;
            }
            sim::target::Stride::Unreachable => {
                panic!("click-walk across jump link unexpectedly reported Unreachable");
            }
        }
        step_one(&mut world, &mut tick, &input);
    }
    let final_p = feet_of_entity(&world.snapshot(), player_id);
    assert!(
        sent_cross_link,
        "GroundNav click-walk must emit Action::CrossLink"
    );
    assert!(
        arrived && final_p[0] > 6.4,
        "GroundNav click-walk must cross Jump link and arrive at Island B: arrived={arrived} pos={final_p:?}"
    );
}

/// Finding 20: combat AI (`minds::fight`) on a narrow bridge forces
/// `hunting = true` during active crossings with zero sideways rolls off the
/// cliff, and refuses any link whose landing exits a duel ring trigger.
#[test]
fn nav_links_combat_ledge_and_ring_guard() {
    approved_tests::init_stage_plugins();
    // Part A: Narrow bridge (2.2 m wide) across a jump gap with no walls on the sides.
    let bridge_floors = [
        (0.0, -1.1, 5.0, 1.1, 0.0),  // Narrow bridge A
        (6.4, -1.1, 11.4, 1.1, 0.0), // Narrow bridge B
    ];
    let bridge_links = [(LinkKind::Jump, [4.7, 0.0, 0.0], [6.7, 0.0, 0.0])];
    let mut fighter = make_creature("duelist", [1.5, 0.0, 0.0], 1, Some(make_body(0, 1.6, 5.5)));
    fighter.sheet = Some(Sheet::dev_jedi());
    let bridge_mod = make_module(
        "bridge_duel",
        [9.5, 0.0, 0.0],
        vec![Placement::Own(fighter)],
    );
    let bridge_level = build_link_level(
        "bridge_duel",
        &bridge_floors,
        &[],
        &bridge_links,
        Some(bridge_mod),
        Some(lib_with_rates(1.6, 5.5)),
        None,
    );
    let mut world = SimWorld::new(WorldConfig::one_seat(), bridge_level).expect("world");
    let mut tick = 0;
    let snap0 = step_one(&mut world, &mut tick, &TickInput::default());
    let player_id = snap0.body(Seat(0)).unwrap().id;
    let duelist_id = find_object_id(&snap0, 0);
    edit_world(&mut world, |snap| {
        place_entity_m(snap, player_id, [9.5, 0.0, 0.0]);
        place_entity_m(snap, duelist_id, [1.5, 0.0, 0.0]);
        let d = snap
            .entities
            .iter_mut()
            .find(|e| e.id == duelist_id)
            .unwrap();
        let df = d.fighter.as_mut().unwrap();
        df.mind.task = Task::Engage;
        df.target = Some(player_id);
    });
    queue_attack(&mut world, duelist_id, player_id);
    let mut saw_crossing = false;
    for _ in 0..260 {
        let snap = step_one(&mut world, &mut tick, &TickInput::default());
        let pos = feet_of_entity(&snap, duelist_id);
        assert!(
            pos[1].abs() < 1.5 && pos[2] > -1.0,
            "fighter must not roll or fall off narrow bridge: {pos:?}"
        );
        if let Some((_, c)) = snap.link_crossings.iter().find(|(id, _)| *id == duelist_id)
            && c.phase != LinkPhase::Approach
        {
            saw_crossing = true;
            let f = snap.get(duelist_id).unwrap().fighter.unwrap();
            assert!(
                f.mind.pace.hunting,
                "minds::fight must force hunting=true during active crossing"
            );
        }
    }
    assert!(saw_crossing, "duelist must cross narrow bridge jump link");
    assert!(
        feet_of_entity(&world.snapshot(), duelist_id)[0] > 6.4,
        "duelist must land on bridge B"
    );

    // Part B: Duel ring guard refuses a shortcut jump whose landing is outside the ring.
    // Ring covers x in [0, 12], y in [0, 3]. Outside island sits at y in [5, 8],
    // with a wall dividing the ring at x = 6 except for a side passage inside the ring
    // vs a shorter jump outside the ring.
    let ring_floors = [
        (0.0, 0.0, 5.5, 3.0, 0.0),  // Ring west
        (6.5, 0.0, 12.0, 3.0, 0.0), // Ring east
        (4.0, 4.5, 8.0, 7.5, 0.0),  // Outside island (outside duel ring!)
    ];
    let ring_links = [
        // Link 0: jumps OUT of the duel ring onto the outside island
        (LinkKind::Jump, [4.8, 2.7, 0.0], [4.8, 4.7, 0.0]),
        // Link 1: jumps back IN from outside island to ring east
        (LinkKind::Jump, [7.2, 4.7, 0.0], [7.2, 2.7, 0.0]),
    ];
    let mut ring_trigger = ObjectData::unknown("tr_circle", [0.0, 0.0, 0.0], 0.0);
    ring_trigger.kind = ObjectKind::Trigger;
    ring_trigger.geometry = vec![
        [0.0, 0.0, 0.0],
        [12.0, 0.0, 0.0],
        [12.0, 3.0, 0.0],
        [0.0, 3.0, 0.0],
    ];
    ring_trigger
        .scripts
        .push(("ScriptOnExit".to_string(), "tr_circle_exit".to_string()));
    let ring_foe = make_creature("ring_foe", [2.0, 1.5, 0.0], 1, Some(make_body(0, 1.6, 6.0)));
    let ring_mod = make_module(
        "duel_ring",
        [10.0, 1.5, 0.0],
        vec![Placement::Own(ring_trigger), Placement::Own(ring_foe)],
    );
    let ring_level = build_link_level(
        "duel_ring",
        &ring_floors,
        &[],
        &ring_links,
        Some(ring_mod),
        Some(lib_with_rates(1.6, 6.0)),
        None,
    );
    let mut r_world = SimWorld::new(WorldConfig::one_seat(), ring_level).expect("ring world");
    let mut r_tick = 0;
    let r0 = step_one(&mut r_world, &mut r_tick, &TickInput::default());
    let r_player = r0.body(Seat(0)).unwrap().id;
    let r_foe = find_object_id(&r0, 1);
    edit_world(&mut r_world, |snap| {
        place_entity_m(snap, r_player, [10.0, 1.5, 0.0]);
        place_entity_m(snap, r_foe, [2.0, 1.5, 0.0]);
        let f = snap.entities.iter_mut().find(|e| e.id == r_foe).unwrap();
        let ff = f.fighter.as_mut().unwrap();
        ff.mind.task = Task::Engage;
        ff.target = Some(r_player);
    });
    queue_attack(&mut r_world, r_foe, r_player);
    for _ in 0..160 {
        let snap = step_one(&mut r_world, &mut r_tick, &TickInput::default());
        let pos = feet_of_entity(&snap, r_foe);
        assert!(
            pos[1] < 3.4,
            "duel fighter must refuse links exiting the duel ring trigger: pos={pos:?}"
        );
        assert!(
            !snap
                .link_crossings
                .iter()
                .any(|(id, c)| *id == r_foe && c.link_index == 0),
            "duel fighter must never start link 0 (exits duel ring)"
        );
    }
}

/// Finding 21: a walker stalled/bumped 0.5 m back from `leave` keeps `leave`
/// as its terminal corner and recovers immediately without skipping `leave` or
/// waiting through a 2–4 s `pathfind_wait_ms` freeze. No installs.
#[test]
fn nav_links_stall_near_takeoff_no_freeze() {
    approved_tests::init_stage_plugins();
    let floors = [(0.0, 0.0, 5.0, 5.0, 0.0), (6.4, 0.0, 11.4, 5.0, 0.0)];
    let links = [(LinkKind::Jump, [4.7, 2.5, 0.0], [6.7, 2.5, 0.0])];
    let npc = make_creature("bumped", [2.5, 2.5, 0.0], 0, Some(make_body(0, 1.6, 5.0)));
    let module = make_module("stall_lip", [1.0, 1.0, 0.0], vec![Placement::Own(npc)]);
    let level = build_link_level(
        "stall_lip",
        &floors,
        &[],
        &links,
        Some(module),
        Some(lib_with_rates(1.6, 5.0)),
        None,
    );
    let mut world = SimWorld::new(WorldConfig::one_seat(), level).expect("world");
    let mut tick = 0;
    let snap0 = step_one(&mut world, &mut tick, &TickInput::default());
    let npc_id = find_object_id(&snap0, 0);
    edit_world(&mut world, |snap| {
        place_entity_m(snap, npc_id, [3.0, 2.5, 0.0]);
    });
    queue_move(&mut world, npc_id, [9.0, 2.5, 0.0], true, 0.5);

    // Advance until NPC is within ~0.5 m of `leave` (x ~= 4.2..4.5) in Approach,
    // then bump it 0.5 m back and age `progress_ms` past `STALL_MS`.
    let mut bumped = false;
    let mut bump_time_ms = 0u64;
    let mut landed_time_ms = None;
    for _ in 0..220 {
        let snap = step_one(&mut world, &mut tick, &TickInput::default());
        let pos = feet_of_entity(&snap, npc_id);
        if !bumped && pos[0] >= 4.05 {
            bumped = true;
            bump_time_ms = snap.time_ms;
            edit_world(&mut world, |s| {
                place_entity_m(s, npc_id, [pos[0] - 0.5, 2.5, 0.0]);
                if let Some(w) = s
                    .entities
                    .iter_mut()
                    .find(|e| e.id == npc_id)
                    .and_then(|e| e.fighter.as_mut())
                    .and_then(|f| f.mind.walker.as_mut())
                {
                    w.since_ms = s.time_ms.saturating_sub(sim::walk::STALL_MS + 100);
                    w.progress_ms = s.time_ms.saturating_sub(sim::walk::STALL_MS + 100);
                }
            });
        } else if bumped && pos[0] > 6.4 {
            landed_time_ms = Some(snap.time_ms);
            break;
        }
    }
    assert!(bumped, "NPC must approach take-off");
    let recovery_ms = landed_time_ms
        .expect("NPC must recover and cross after bump near take-off")
        .saturating_sub(bump_time_ms);
    assert!(
        recovery_ms < 1600,
        "recovery after bump near take-off must be immediate (< 1.6 s, no 2-4 s pathfind wait), took {recovery_ms} ms"
    );
}

/// Finding 22: 3D arrival on stacked storeys does not report arrival when
/// standing directly above or below the goal; the actor routes down the drop
/// link and arrives only on the matching storey. No installs.
#[test]
fn nav_links_3d_arrival_stacked_storeys() {
    approved_tests::init_stage_plugins();
    let floors = [
        (0.0, 0.0, 11.0, 8.0, 0.0), // Lower storey + landing shaft at x in [8.2, 11.0]
        (0.0, 0.0, 8.0, 8.0, 3.5),  // Upper storey directly above lower
    ];
    let links = [(LinkKind::Drop, [7.6, 4.0, 3.5], [9.4, 4.0, 0.0])];
    let npc = make_creature("storey", [4.0, 4.0, 3.5], 0, Some(make_body(0, 1.6, 5.0)));
    let module = make_module("stacked", [1.0, 1.0, 0.0], vec![Placement::Own(npc)]);
    let mod_impl = LinkTestMod::new();
    let level = build_link_level(
        "stacked",
        &floors,
        &[],
        &links,
        Some(module),
        Some(lib_with_rates(1.6, 5.0)),
        Some(Arc::clone(&mod_impl)),
    );

    // Direct 3D arrival check: same (x, y) on different storey must NOT arrive.
    let book = &rules::DEFAULTS;
    let upper_ps =
        MotionState::standing([4.0 / UNIT, 4.0 / UNIT, 3.5 / UNIT - motion::SOLE_Z], 0.0);
    let lower_ps = MotionState::standing([4.0 / UNIT, 4.0 / UNIT, -motion::SOLE_Z], 0.0);
    let lower_goal = Walker::new([4.0 / UNIT, 4.0 / UNIT, -motion::SOLE_Z]);
    let upper_goal = Walker::new([4.0 / UNIT, 4.0 / UNIT, 3.5 / UNIT - motion::SOLE_Z]);
    assert!(
        !lower_goal.arrived_with_rules(&level, &upper_ps, book),
        "standing directly above goal on upper storey must NOT count as arrived"
    );
    assert!(
        !upper_goal.arrived_with_rules(&level, &lower_ps, book),
        "standing directly below goal on lower storey must NOT count as arrived"
    );
    assert!(lower_goal.arrived_with_rules(&level, &lower_ps, book));

    // Full sim test: actor on upper storey [4, 4, 3.5] moves to [4, 4, 0.0] directly below.
    let mut world = SimWorld::new(WorldConfig::one_seat(), level).expect("world");
    let mut tick = 0;
    let snap0 = toggle_ground_nav(&mut world, &mut tick, true);
    let npc_id = find_object_id(&snap0, 0);
    edit_world(&mut world, |snap| {
        place_entity_m(snap, npc_id, [4.0, 4.0, 3.5]);
    });
    queue_move(&mut world, npc_id, [4.0, 4.0, 0.0], true, 0.5);
    for _ in 0..380 {
        step_one(&mut world, &mut tick, &TickInput::default());
    }
    let end = feet_of_entity(&world.snapshot(), npc_id);
    assert!(
        dist3_m(end, [4.0, 4.0, 0.0]) < 0.85,
        "actor must route via drop link to reach goal directly below on lower storey: {end:?}"
    );
}

/// Save/load mid-jump & mid-drop, guest rollback, reversed seat order,
/// replay, `sim_world` mismatch vs visual-only match, older `rules::EDITION`
/// refused on co-op handshake, and base replay decoding via
/// `Recording::decode_converting`. No installs.
#[test]
fn nav_links_coop_rollback_save_and_replay() {
    approved_tests::init_stage_plugins();
    use net::handshake::{ClientModsSummary, Credentials, GameFingerprint, Refusal};
    use net::link::Config as LinkConfig;
    use net::session::{Client, ClientConfig, ClientEvent, LevelRequest, Server, ServerConfig};
    use net::{NetTime, Peer};
    use vfs::Game;
    use vfs::fingerprint::{PROFILE_GROUP, WorldData};

    let floors = [
        (0.0, 0.0, 4.0, 4.0, 0.0),   // Island A
        (5.5, 0.0, 9.5, 4.0, 0.5),   // Island B (Jump, 1.9 m + 0.5 m ~= 4.23 m/s)
        (5.5, 6.0, 9.5, 10.0, -2.5), // Island C (Drop)
    ];
    let links = [
        (LinkKind::Jump, [3.8, 2.0, 0.0], [5.7, 2.0, 0.5]),
        (LinkKind::Drop, [7.5, 3.7, 0.5], [7.5, 6.3, -2.5]),
    ];
    let mod_impl = LinkTestMod::new();
    let level = build_link_level(
        "coop_links",
        &floors,
        &[],
        &links,
        None,
        Some(lib_with_rates(1.6, 5.0)),
        Some(Arc::clone(&mod_impl)),
    );
    let config = WorldConfig {
        seats: 2,
        spawn: [1.5, 2.0, 0.0],
        ..WorldConfig::one_seat()
    };
    let mut world = SimWorld::new(config, level.clone()).expect("coop world");
    let mut tick = 0;
    let snap0 = toggle_ground_nav(&mut world, &mut tick, true);
    let p0 = snap0.body(Seat(0)).unwrap().id;
    let p1 = snap0.body(Seat(1)).unwrap().id;
    edit_world(&mut world, |snap| {
        place_entity_m(snap, p0, [1.5, 1.5, 0.0]);
        place_entity_m(snap, p1, [1.5, 2.5, 0.0]);
    });

    // Sub-check A: Capture mid-jump and mid-drop snapshots and verify save/load bit-exactness.
    let mut rec_inputs = Vec::new();
    let start_snap = world.snapshot();
    mod_impl.set_nav_goal(p0, [8.0, 2.0, 0.5], 0.4, true);
    mod_impl.set_nav_goal(p1, [8.5, 2.5, 0.5], 0.4, true);

    let mut mid_jump: Option<(Snapshot, sim::script::State, u64)> = None;
    let mut mid_drop: Option<(Snapshot, sim::script::State, u64)> = None;
    let mut sent_drop = false;

    for _ in 0..380 {
        let inp = TickInput::default();
        let snap = step_one(&mut world, &mut tick, &inp);
        rec_inputs.push((tick, inp));
        if mid_jump.is_none()
            && snap.link_crossings.iter().any(|(id, c)| {
                *id == p0 && c.phase == LinkPhase::InTransit && c.kind == LinkKind::Jump
            })
        {
            mid_jump = Some((snap.clone(), world.script_state().clone(), tick));
        }
        if !sent_drop && feet_of_entity(&snap, p0)[0] > 5.7 {
            sent_drop = true;
            mod_impl.set_nav_goal(p0, [7.5, 8.5, -2.5], 0.4, true);
        }
        if mid_drop.is_none()
            && snap.link_crossings.iter().any(|(id, c)| {
                *id == p0 && c.phase == LinkPhase::InTransit && c.kind == LinkKind::Drop
            })
        {
            mid_drop = Some((snap.clone(), world.script_state().clone(), tick));
        }
    }
    let final_snap = world.snapshot();
    let (jump_snap, jump_scripts, jump_tick) = mid_jump.expect("captured mid-jump snapshot");
    let (drop_snap, drop_scripts, drop_tick) = mid_drop.expect("captured mid-drop snapshot");

    // Verify Snapshot encode/decode round-trip preserves link_crossings & bit-exact continuation.
    for (label, cap_snap, cap_scripts, cap_tick) in [
        ("mid-jump", &jump_snap, &jump_scripts, jump_tick),
        ("mid-drop", &drop_snap, &drop_scripts, drop_tick),
    ] {
        let decoded = Snapshot::decode(&cap_snap.encode()).expect("decode mid-crossing snapshot");
        assert_eq!(decoded.link_crossings, cap_snap.link_crossings);
        assert_eq!(decoded.hash(), cap_snap.hash());
        let mut restored = SimWorld::from_snapshot(&decoded, level.clone()).expect("restore");
        assert_eq!(
            restored.snapshot().link_crossings,
            decoded.link_crossings,
            "{label} SimWorld::from_snapshot must preserve ActiveLinkCrossings immediately"
        );
        // Replay remainder from restored snapshot (after drop goal was already applied for mid-drop).
        if label == "mid-drop" {
            restored.set_script_state(cap_scripts.clone());
            let mut r_tick = cap_tick;
            for &(t, ref inp) in &rec_inputs {
                if t > cap_tick {
                    step_one(&mut restored, &mut r_tick, inp);
                }
            }
            assert_eq!(
                restored.snapshot().hash(),
                final_snap.hash(),
                "{label} save/load continuation must be bit-exact"
            );
        }
    }

    // Sub-check B: Guest prediction diverges on wrong input, then rolls back to authority
    // mid-crossing snapshot, preserves ActiveLinkCrossings under StepReason::Predict, and
    // replays to bit-exact hash.
    let mut guest = SimWorld::from_snapshot(&start_snap, level.clone()).expect("guest");
    guest.set_script_state(world.script_state().clone());
    // Predict wrong seat-1 manual movement before rollback.
    let mut bad_inp = TickInput::default();
    bad_inp.insert(
        Seat(1),
        Command {
            forward: -127,
            ..Command::default()
        },
    );
    let _ = step(
        &mut guest,
        start_snap.tick + 1,
        &bad_inp,
        DT_MS,
        StepReason::Predict,
    );
    guest
        .restore_from(&drop_snap, &level)
        .expect("guest rollback to mid-drop authority snapshot");
    assert_eq!(
        guest.snapshot().link_crossings,
        drop_snap.link_crossings,
        "restore_from must preserve ActiveLinkCrossings immediately"
    );
    let predicted = step(
        &mut guest,
        drop_tick + 1,
        &TickInput::default(),
        DT_MS,
        StepReason::Predict,
    );
    assert!(
        predicted
            .link_crossings
            .iter()
            .any(|(id, c)| *id == p0 && c.phase == LinkPhase::InTransit),
        "guest StepReason::Predict after rollback must keep advancing active crossing"
    );
    // Roll back again and finish with Authority to verify bit-exact final hash.
    guest
        .restore_from(&drop_snap, &level)
        .expect("second rollback to mid-drop authority snapshot");
    guest.set_script_state(drop_scripts.clone());
    let mut g_tick = drop_tick;
    for &(t, ref inp) in &rec_inputs {
        if t > drop_tick {
            step_one(&mut guest, &mut g_tick, inp);
        }
    }
    assert_eq!(
        guest.snapshot().hash(),
        final_snap.hash(),
        "guest rollback mid-crossing must match authority bit-exact"
    );

    // Sub-check B2: Seated player crossing via Action::CrossLink preserves crossing across
    // save/load, guest StepReason::Predict, and a residual mind.walker (M3 review #1 & #3),
    // and rejects Action::CrossLink while held or in KNOCKBACK_HOLD.
    {
        let mut seat_world = SimWorld::new(WorldConfig::one_seat(), level.clone()).expect("world");
        let mut s_tick = 0;
        let s0 = toggle_ground_nav(&mut seat_world, &mut s_tick, true);
        let p = s0.body(Seat(0)).expect("player").id;
        edit_world(&mut seat_world, |s| {
            place_entity_m(s, p, [3.7, 2.5, 0.0]);
            // Residual walker with link = None (simulates companion previously steered).
            if let Some(f) = s
                .entities
                .iter_mut()
                .find(|e| e.id == p)
                .and_then(|e| e.fighter.as_mut())
            {
                f.mind.walker = Some(Walker::new(sim::walk::floor_to_origin([3.7, 2.5, 0.0])));
            }
            // Hold the player in KNOCKBACK_HOLD first: CrossLink must be rejected.
            if let Some(ps) = s
                .entities
                .iter_mut()
                .find(|e| e.id == p)
                .and_then(|e| e.player.as_mut())
            {
                ps.flags |= sim::motion::motion_flags::KNOCKBACK_HOLD;
            }
        });
        let mut cross_in = TickInput::default();
        cross_in.act(
            Seat(0),
            Action::CrossLink {
                link_index: 0,
                reverse: false,
            },
        );
        let rejected = step_one(&mut seat_world, &mut s_tick, &cross_in);
        assert!(
            rejected.link_crossings.is_empty(),
            "Action::CrossLink must be rejected while KNOCKBACK_HOLD is set"
        );
        edit_world(&mut seat_world, |s| {
            if let Some(ps) = s
                .entities
                .iter_mut()
                .find(|e| e.id == p)
                .and_then(|e| e.player.as_mut())
            {
                ps.flags &= !sim::motion::motion_flags::KNOCKBACK_HOLD;
            }
        });
        let started = step_one(&mut seat_world, &mut s_tick, &cross_in);
        assert!(
            started
                .link_crossings
                .iter()
                .any(|(id, c)| *id == p && c.phase == LinkPhase::InTransit),
            "Action::CrossLink must start crossing"
        );
        // Tick T+1 with residual mind.walker cleared: authority must NOT wipe the crossing.
        let next_auth = step_one(&mut seat_world, &mut s_tick, &TickInput::default());
        assert!(
            next_auth
                .link_crossings
                .iter()
                .any(|(id, c)| *id == p && c.phase == LinkPhase::InTransit),
            "authority must keep seated Action::CrossLink alive on T+1"
        );
        // Save/load mid-Action::CrossLink and step with StepReason::Predict.
        let reloaded =
            Snapshot::decode(&next_auth.encode()).expect("decode Action::CrossLink snap");
        let mut pred_world =
            SimWorld::from_snapshot(&reloaded, level.clone()).expect("restore Action::CrossLink");
        assert_eq!(
            pred_world.snapshot().link_crossings,
            next_auth.link_crossings
        );
        let pred_step = step(
            &mut pred_world,
            s_tick + 1,
            &TickInput::default(),
            DT_MS,
            StepReason::Predict,
        );
        assert!(
            pred_step
                .link_crossings
                .iter()
                .any(|(id, c)| *id == p && c.phase == LinkPhase::InTransit),
            "mid-Action::CrossLink save/load + StepReason::Predict must stay in transit"
        );
    }

    // Sub-check C: Reversed seat input order produces bit-exact identical hash.
    let mut w_a = SimWorld::from_snapshot(&jump_snap, level.clone()).expect("seat order a");
    let mut w_b = SimWorld::from_snapshot(&jump_snap, level.clone()).expect("seat order b");
    let mut inp_01 = TickInput::default();
    inp_01.insert(
        Seat(0),
        Command {
            forward: 64,
            ..Command::default()
        },
    );
    inp_01.insert(
        Seat(1),
        Command {
            right: -64,
            ..Command::default()
        },
    );
    let mut inp_10 = TickInput::default();
    inp_10.insert(
        Seat(1),
        Command {
            right: -64,
            ..Command::default()
        },
    );
    inp_10.insert(
        Seat(0),
        Command {
            forward: 64,
            ..Command::default()
        },
    );
    let sa = step(
        &mut w_a,
        jump_tick + 1,
        &inp_01,
        DT_MS,
        StepReason::Authority,
    );
    let sb = step(
        &mut w_b,
        jump_tick + 1,
        &inp_10,
        DT_MS,
        StepReason::Authority,
    );
    assert_eq!(
        sa.hash(),
        sb.hash(),
        "seat order must not affect crossing hash"
    );

    // Sub-check D: Replay recording (encode -> decode -> play) with zero divergence!
    let mod_replay = LinkTestMod::new();
    let replay_level = build_link_level(
        "coop_links",
        &floors,
        &[],
        &links,
        None,
        Some(lib_with_rates(1.6, 5.0)),
        Some(Arc::clone(&mod_replay)),
    );
    // Record a clean self-contained Action::CrossLink + movement recording (no external hook queue).
    let mut clean_world = SimWorld::new(
        WorldConfig {
            seats: 1,
            spawn: [3.6, 2.0, 0.0],
            ..WorldConfig::one_seat()
        },
        replay_level.clone(),
    )
    .expect("replay world");
    let mut rtick = 0;
    let _ = toggle_ground_nav(&mut clean_world, &mut rtick, true);
    edit_world(&mut clean_world, |snap| {
        let pid = snap.body(Seat(0)).unwrap().id;
        place_entity_m(snap, pid, [3.7, 2.0, 0.0]);
    });
    let rstart = clean_world.snapshot();
    let mut clean_rec = Recorder::new(60, rstart, &replay_level, 20, Vec::new())
        .with_script(clean_world.script_state().clone());
    for i in 0..80 {
        let mut inp = TickInput::default();
        if i == 0 {
            inp.act(
                Seat(0),
                Action::CrossLink {
                    link_index: 0,
                    reverse: false,
                },
            );
        }
        let s = step_one(&mut clean_world, &mut rtick, &inp);
        clean_rec.record(DT_MS, &inp, &s);
    }
    let rec_end = clean_world.snapshot();
    let rec_bytes = clean_rec.finish(&rec_end).encode();
    let decoded_rec = Recording::decode(&rec_bytes).expect("decode Action::CrossLink recording");
    let replayed_end = decoded_rec
        .play(&replay_level)
        .expect("replay Action::CrossLink recording without divergence");
    assert_eq!(replayed_end.hash(), rec_end.hash());

    // Sub-check E: Handshake rejects older `rules::EDITION` (`Refusal::RulesEdition`) and
    // mismatched `sim_world` (`Refusal::GameData`), while accepting matching `sim_world`
    // with extra visual-only mods.
    let make_world_data = |sim_digest: [u8; 32]| WorldData {
        digest: sim_digest,
        groups: vec![(PROFILE_GROUP.to_string(), sim_digest)],
    };
    let host_wd = make_world_data([0xAA; 32]);
    let mismatch_wd = make_world_data([0xBB; 32]);
    let make_creds = |name: &str, edition: u64, wd: &WorldData, visual_mods: u16| Credentials {
        build: "m3-nav-links".to_string(),
        rules_edition: edition,
        combat_modes: Vec::new(),
        sync_capable: false,
        games: vec![GameFingerprint {
            game: Game::Kotor1.key().to_string(),
            digest: wd.digest,
            groups: wd.groups.clone(),
        }],
        name: name.to_string(),
        reconnect: None,
        player: name.bytes().fold(1u64, |acc, b| {
            acc.wrapping_mul(31).wrapping_add(u64::from(b))
        }),
        client_mods: ClientModsSummary {
            count: visual_mods,
            digest: [visual_mods as u8; 32],
        },
        target: Default::default(),
    };
    let host_peer = Peer::Local(0);
    let arena = approved_tests::arena();
    let mut host_sim = SimWorld::new(WorldConfig::one_seat(), arena.clone()).expect("arena");
    let mut server = Server::new(
        ServerConfig {
            seats: 3,
            rate: TickRate::default(),
            every: 1,
            link: LinkConfig::loopback(),
            load_wait_us: 1_000_000,
            secret: [0x77; 32],
            join_key: None,
            credentials: make_creds("host", rules::EDITION, &host_wd, 0),
            stances: Vec::new(),
            collision: 1,
            quorum_percent: 100,
        },
        LevelRequest::Stage(arena.id()),
    );
    let mut now = NetTime(0);
    server.stepped_shared(now, &TickInput::default(), Arc::new(host_sim.snapshot()));

    let run_handshake =
        |server: &mut Server, peer_id: u32, creds: Credentials, now: &mut NetTime| {
            let peer = Peer::Local(peer_id);
            let mut client = Client::connect(
                creds,
                host_peer,
                100 + u64::from(peer_id),
                *now,
                ClientConfig {
                    link: LinkConfig::loopback(),
                    ..ClientConfig::default()
                },
            )
            .expect("client connect");
            client.in_process();
            server.in_process(peer);
            let mut outcome: Option<Result<(), Refusal>> = None;
            for _ in 0..128 {
                server.can_step(*now);
                while let Some((to, pkt)) = server.poll_transmit(*now) {
                    if to == peer {
                        client.receive(*now, host_peer, &pkt);
                    }
                }
                while let Some((_, pkt)) = client.poll_transmit(*now) {
                    server.receive(*now, peer, &pkt);
                }
                while let Some(ev) = client.poll_event() {
                    match ev {
                        ClientEvent::NeedLevel(_) => {
                            client.provide_level(*now, Ok(arena.clone()));
                        }
                        ClientEvent::Ended(why) => outcome = Some(Err(why)),
                        _ => {}
                    }
                }
                if client.awaits_level() {
                    client.provide_level(*now, Ok(arena.clone()));
                }
                if client.running() {
                    outcome = Some(Ok(()));
                    break;
                }
                if outcome.is_some() {
                    break;
                }
                *now = now.plus(1_000);
            }
            outcome.expect("handshake completes")
        };

    assert!(
        matches!(
            run_handshake(
                &mut server,
                1,
                make_creds("old-rules", rules::EDITION ^ 1, &host_wd, 0),
                &mut now,
            ),
            Err(Refusal::RulesEdition { .. })
        ),
        "peer with older rules::EDITION must be refused"
    );
    assert!(
        matches!(
            run_handshake(
                &mut server,
                2,
                make_creds("missing-links", rules::EDITION, &mismatch_wd, 0),
                &mut now,
            ),
            Err(Refusal::GameData { .. })
        ),
        "peer with mismatched sim_world must be refused"
    );
    assert_eq!(
        run_handshake(
            &mut server,
            3,
            make_creds("visual-ok", rules::EDITION, &host_wd, 2),
            &mut now,
        ),
        Ok(()),
        "peer with matching sim_world and extra visual-only mods must be accepted"
    );

    // Sub-check F: Recordings decode cleanly under `Recording::decode_converting`,
    // preserving `first_party_hash()` and defaulting absent `link_crossings` to empty.
    let converted_self = Recording::decode_converting(&rec_bytes)
        .expect("current recording decodes under decode_converting");
    assert_eq!(
        converted_self.start.first_party_hash(),
        decoded_rec.start.first_party_hash()
    );
    if let Some(base_path) = std::env::var_os("KJK_BASE_REPLAY")
        && std::path::Path::new(&base_path).exists()
    {
        let bytes = std::fs::read(&base_path).expect("read baseline replay");
        let converted = Recording::decode_converting(&bytes)
            .expect("base replay must decode under decode_converting");
        assert!(
            converted.start.link_crossings.is_empty(),
            "base replay decodes with empty link_crossings"
        );
    }
}

/// Live F7 mode switch (`GroundNav <-> JaDefault`) mid-jump and mid-drop
/// clears `ActiveLinkCrossings` and recovers cleanly onto walkable floor with
/// zero stuck flags. No installs.
#[test]
fn nav_links_live_mode_switch_mid_crossing() {
    approved_tests::init_stage_plugins();
    let floors = [
        (0.0, 0.0, 5.0, 5.0, 0.0),    // Island A
        (6.4, 0.0, 11.4, 5.0, 0.4),   // Island B (Jump)
        (6.4, 6.4, 11.4, 11.4, -2.5), // Island C (Drop)
    ];
    let links = [
        (LinkKind::Jump, [4.7, 2.5, 0.0], [6.7, 2.5, 0.4]),
        (LinkKind::Drop, [8.9, 4.7, 0.4], [8.9, 6.7, -2.5]),
    ];

    for &(start_ground_nav, is_drop) in
        &[(true, false), (true, true), (false, false), (false, true)]
    {
        let mod_impl = LinkTestMod::new();
        let npc = make_creature("switcher", [2.5, 2.5, 0.0], 0, Some(make_body(0, 1.6, 5.5)));
        let module = make_module("mode_sw", [1.0, 1.0, 0.0], vec![Placement::Own(npc)]);
        let level = build_link_level(
            "mode_sw",
            &floors,
            &[],
            &links,
            Some(module),
            Some(lib_with_rates(1.6, 5.5)),
            Some(Arc::clone(&mod_impl)),
        );
        let mut world = SimWorld::new(WorldConfig::one_seat(), level).expect("world");
        let mut tick = 0;
        let snap0 = if start_ground_nav {
            toggle_ground_nav(&mut world, &mut tick, true)
        } else {
            step_one(&mut world, &mut tick, &TickInput::default())
        };
        let npc_id = find_object_id(&snap0, 0);
        let (start_pos, goal_pos) = if is_drop {
            ([8.9, 3.0, 0.4], [8.9, 9.0, -2.5])
        } else {
            ([2.5, 2.5, 0.0], [9.0, 2.5, 0.4])
        };
        edit_world(&mut world, |snap| {
            place_entity_m(snap, npc_id, start_pos);
        });
        queue_move(&mut world, npc_id, goal_pos, true, 0.5);

        let mut switched = false;
        for _ in 0..240 {
            let snap = step_one(&mut world, &mut tick, &TickInput::default());
            if !switched
                && let Some(&(_, before_crossing)) = snap
                    .link_crossings
                    .iter()
                    .find(|(id, c)| *id == npc_id && c.phase == LinkPhase::InTransit)
            {
                // Step 3 more ticks so the actor is genuinely mid-air over the gap,
                // then toggle F7 mode switch live!
                for _ in 0..3 {
                    step_one(&mut world, &mut tick, &TickInput::default());
                }
                let after_sw = toggle_ground_nav(&mut world, &mut tick, !start_ground_nav);
                assert!(
                    !after_sw.link_crossings.iter().any(|(id, c)| {
                        *id == npc_id && c.phase_since_ms == before_crossing.phase_since_ms
                    }),
                    "mode switch must cancel the prior in-flight crossing (start_gnav={start_ground_nav}, drop={is_drop}): {:?}",
                    after_sw.link_crossings
                );
                switched = true;
                break;
            }
        }
        assert!(
            switched,
            "actor must enter InTransit before live mode switch (start_gnav={start_ground_nav}, drop={is_drop})"
        );
        // Settle long enough for any resumed drop/jump to land and verify finite
        // coordinates, grounded recovery, and zero stuck flags.
        for _ in 0..100 {
            step_one(&mut world, &mut tick, &TickInput::default());
        }
        let final_snap = world.snapshot();
        let ps = final_snap.get(npc_id).unwrap().player.unwrap();
        assert!(
            ps.origin.iter().all(|v| v.is_finite()) && ps.velocity.iter().all(|v| v.is_finite()),
            "origin/velocity must stay finite after live mode switch"
        );
        assert!(
            ps.ground.is_some(),
            "actor must recover cleanly onto walkable floor after live mode switch (start_gnav={start_ground_nav}, drop={is_drop}): ps={ps:?}"
        );
        assert_eq!(
            ps.flags
                & (motion_flags::DUCKED
                    | motion_flags::JUMP_PRESSED
                    | motion_flags::ROLLING
                    | motion_flags::KNOCKBACK_HOLD),
            0,
            "zero stuck crouch/jump/roll/knockback flags after live mode switch"
        );
    }

    // Also verify F7 switch mid-jump for a player driven by `SimCmd::SetNavGoal`:
    // both `ActiveLinkCrossings` and `ModNavGoals` clear, `CARRIED == 0`, grounded!
    let mod_impl = LinkTestMod::new();
    let p_level = build_link_level(
        "mode_sw_player",
        &floors,
        &[],
        &links,
        None,
        Some(lib_with_rates(1.6, 5.5)),
        Some(Arc::clone(&mod_impl)),
    );
    let mut p_world = SimWorld::new(
        WorldConfig {
            seats: 1,
            spawn: [2.5, 2.5, 0.0],
            ..WorldConfig::one_seat()
        },
        p_level,
    )
    .expect("player switch world");
    let mut p_tick = 0;
    let p0 = toggle_ground_nav(&mut p_world, &mut p_tick, true);
    let pid = p0.body(Seat(0)).unwrap().id;
    edit_world(&mut p_world, |s| place_entity_m(s, pid, [2.5, 2.5, 0.0]));
    mod_impl.set_nav_goal(pid, [9.0, 2.5, 0.4], 0.5, true);
    let mut p_switched = false;
    for _ in 0..200 {
        let s = step_one(&mut p_world, &mut p_tick, &TickInput::default());
        if s.link_crossings
            .iter()
            .any(|(id, c)| *id == pid && c.phase == LinkPhase::InTransit)
        {
            for _ in 0..3 {
                step_one(&mut p_world, &mut p_tick, &TickInput::default());
            }
            let after = toggle_ground_nav(&mut p_world, &mut p_tick, false);
            assert!(
                after.link_crossings.is_empty(),
                "F7 switch must clear ActiveLinkCrossings for SetNavGoal player"
            );
            assert!(
                after.mod_nav_goals.is_empty(),
                "F7 switch must clear ModNavGoals"
            );
            let ps = after.get(pid).unwrap().player.unwrap();
            assert!(
                ps.ground.is_some(),
                "player must recover grounded onto walkable floor"
            );
            assert_eq!(
                ps.flags
                    & (motion_flags::DUCKED
                        | motion_flags::JUMP_PRESSED
                        | motion_flags::CARRIED
                        | motion_flags::ROLLING),
                0,
                "zero stuck flags on player after F7 mid-crossing switch"
            );
            p_switched = true;
            break;
        }
    }
    assert!(p_switched, "player must enter InTransit before F7 switch");
}

/// `ActionRandomWalk` (`mind.wandering == true`) never leaves its starting
/// island across jump or drop links in either `GroundNav` or `JaDefault`.
#[test]
fn nav_links_wander_stays_on_island() {
    approved_tests::init_stage_plugins();
    let floors = [
        (0.0, 0.0, 5.0, 5.0, 0.0),   // Island A
        (6.4, 0.0, 11.4, 5.0, 0.0),  // Island B (Jump)
        (0.0, 6.4, 5.0, 11.4, -2.0), // Island C (Drop)
    ];
    let links = [
        (LinkKind::Jump, [4.7, 2.5, 0.0], [6.7, 2.5, 0.0]),
        (LinkKind::Drop, [2.5, 4.7, 0.0], [2.5, 6.7, -2.0]),
    ];
    for use_ground_nav in [true, false] {
        let npc = make_creature("wanderer", [2.5, 2.5, 0.0], 0, Some(make_body(0, 1.6, 5.5)));
        let module = make_module("wander_mod", [1.0, 1.0, 0.0], vec![Placement::Own(npc)]);
        let mod_impl = use_ground_nav.then(LinkTestMod::new);
        let level = build_link_level(
            "wander_mod",
            &floors,
            &[],
            &links,
            Some(module),
            Some(lib_with_rates(1.6, 5.5)),
            mod_impl,
        );
        let mut world = SimWorld::new(WorldConfig::one_seat(), level).expect("world");
        let mut tick = 0;
        let snap0 = if use_ground_nav {
            toggle_ground_nav(&mut world, &mut tick, true)
        } else {
            step_one(&mut world, &mut tick, &TickInput::default())
        };
        let npc_id = find_object_id(&snap0, 0);
        edit_world(&mut world, |snap| {
            place_entity_m(snap, npc_id, [3.8, 2.5, 0.0]);
            let f = snap
                .entities
                .iter_mut()
                .find(|e| e.id == npc_id)
                .unwrap()
                .fighter
                .as_mut()
                .unwrap();
            f.mind.wandering = true;
        });
        let mut state = world.script_state().clone();
        state.queue(
            ObjectId(npc_id.0),
            ScriptAction::RandomWalk {
                from: Some([3.8, 2.5, 0.0]),
                to: Some([9.0, 2.5, 0.0]),
            },
        );
        world.set_script_state(state);

        for _ in 0..160 {
            let snap = step_one(&mut world, &mut tick, &TickInput::default());
            let pos = feet_of_entity(&snap, npc_id);
            assert!(
                snap.link_crossings.iter().all(|(id, _)| *id != npc_id),
                "wandering actor must never start a link crossing (ground_nav={use_ground_nav})"
            );
            assert!(
                pos[0] <= 5.2 && pos[1] <= 5.2 && pos[2] > -0.5,
                "wandering actor must stay on starting island (ground_nav={use_ground_nav}): {pos:?}"
            );
        }
    }
}

/// MASTER-PLAN section 0 item 5: an active link crossing runs BEFORE
/// KOTOR's walkmesh walker (`kotor_step_at_with_rules`), so a scripted NPC out
/// of combat (where KOTOR's walker normally runs on every tick) crosses cleanly
/// in both `GroundNav` and `JaDefault` without being stopped at the island edge.
#[test]
fn nav_links_crossing_before_kotor_step() {
    approved_tests::init_stage_plugins();
    let floors = [(0.0, 0.0, 5.0, 5.0, 0.0), (6.4, 0.0, 11.4, 5.0, 0.0)];
    let links = [(LinkKind::Jump, [4.7, 2.5, 0.0], [6.7, 2.5, 0.0])];
    for use_ground_nav in [true, false] {
        let npc = make_creature(
            "kotor_mover",
            [4.4, 2.5, 0.0],
            0,
            Some(make_body(0, 1.6, 5.0)),
        );
        let module = make_module("kotor_order", [1.0, 1.0, 0.0], vec![Placement::Own(npc)]);
        let mod_impl = use_ground_nav.then(LinkTestMod::new);
        let level = build_link_level(
            "kotor_order",
            &floors,
            &[],
            &links,
            Some(module),
            Some(lib_with_rates(1.6, 5.0)),
            mod_impl,
        );
        let mut world = SimWorld::new(WorldConfig::one_seat(), level.clone()).expect("world");
        let mut tick = 0;
        let snap0 = if use_ground_nav {
            toggle_ground_nav(&mut world, &mut tick, true)
        } else {
            step_one(&mut world, &mut tick, &TickInput::default())
        };
        let npc_id = find_object_id(&snap0, 0);

        // Place un-driven, out-of-combat scripted NPC with runway before `leave`
        // so KOTOR's walker steps it every tick up to take-off and `active_link`
        // must preempt `kotor_step_at_with_rules` on the crossing tick.
        edit_world(&mut world, |snap| {
            place_entity_m(snap, npc_id, [3.2, 2.5, 0.0]);
        });
        queue_move(&mut world, npc_id, [9.0, 2.5, 0.0], true, 0.5);

        let mut entered_crossing = false;
        let mut saw_mid_gap = false;
        for _ in 0..220 {
            let snap = step_one(&mut world, &mut tick, &TickInput::default());
            let pos = feet_of_entity(&snap, npc_id);
            if snap
                .link_crossings
                .iter()
                .any(|(id, c)| *id == npc_id && c.phase != LinkPhase::Approach)
            {
                entered_crossing = true;
            }
            if pos[0] > 5.2 && pos[0] < 6.2 {
                saw_mid_gap = true;
            }
        }
        let end = feet_of_entity(&world.snapshot(), npc_id);
        assert!(
            entered_crossing && saw_mid_gap && end[0] > 6.4,
            "scripted NPC must preempt kotor_step and cross gap cleanly (ground_nav={use_ground_nav}): entered={entered_crossing} mid_gap={saw_mid_gap} end={end:?}"
        );
    }
}

/// Regression for M3 review #2 and #8:
/// (a) Valid upward jump with rise in `(1.00, 1.27]` m (1.15 m) does not trip
///     `fell_pit` while grounded at `leave` during `InTransit`.
/// (b) `target::Walk::stride_with_rules` aborts immediately when a previously
///     observed server `GroundNav` crossing disappears while grounded at `leave`.
#[test]
fn nav_links_high_rise_jump_and_client_abort_recovery() {
    approved_tests::init_stage_plugins();
    use sim::target::{Choice, Spot, Stride, Walk};
    use sim::walk::WithLinks;

    let floors = [
        (0.0, 0.0, 4.0, 4.0, 0.0),
        (4.8, 0.0, 8.8, 4.0, 1.15), // rise = 1.15 m in (1.00, 1.27]
    ];
    let links = [(LinkKind::Jump, [3.7, 2.0, 0.0], [5.1, 2.0, 1.15])];
    let level = build_link_level("high_rise", &floors, &[], &links, None, None, None);

    // (a) Walker on a 1.15 m upward jump grounded at `leave` must NOT abort as `fell_pit`.
    let nav = level.nav().expect("nav");
    assert_eq!(
        nav.links.len(),
        1,
        "1.15 m upward jump must bake into NavMesh"
    );
    let link = &nav.links[0];
    let leave = sim::walk::floor_to_origin(link.from);
    let doors = |_: u32| sim::ObjectState::default();
    let ways = WithLinks::new(&doors, LinkCaps::with_run_speed(6.35), true, 6.35);
    let mut ps = sim::motion::MotionState::standing(leave, 0.0);
    ps.ground = Some(sim::motion::Ground::World);

    let spot = Spot {
        at: [7.0, 2.0, 1.15],
        within: 0.6,
        reach: 0.6,
    };
    let mut walk = Walk::new(&level, &ways, &ps, 0, spot, Choice::Use, 0);
    // Tick 1 at `leave` transitions Approach -> InTransit (GroundNav).
    assert!(matches!(
        walk.stride_with_rules(&level, &ways, &ps, spot, 100, &rules::DEFAULTS, false),
        Stride::Steer(_)
    ));
    assert!(
        walk.walker().in_link_transit(),
        "walker must enter InTransit at leave"
    );
    assert_eq!(walk.take_pending_link_cross(), Some((0, false)));
    // Tick 2: still grounded at `leave` before server snapshot returns (server_crossing = false).
    // Must stay in InTransit (NOT falsely aborted by `fell_pit` on 1.15 m rise!).
    assert!(matches!(
        walk.stride_with_rules(&level, &ways, &ps, spot, 140, &rules::DEFAULTS, false),
        Stride::Steer(_)
    ));
    assert!(
        walk.walker().in_link_transit(),
        "1.15 m rise jump must NOT trip fell_pit while grounded at leave"
    );
    // Tick 3: authority reflects the crossing (`server_crossing = true`).
    assert!(matches!(
        walk.stride_with_rules(&level, &ways, &ps, spot, 180, &rules::DEFAULTS, true),
        Stride::Steer(_)
    ));
    assert!(walk.walker().in_link_transit());
    // Tick 4: authority aborts the arc mid-flight (`server_crossing = false`, still grounded at `leave`).
    // Client Walk must abort immediately and clear `cross_sent` so it retries right away
    // instead of pausing for the 2.5 s jump_timeout_ms!
    assert!(matches!(
        walk.stride_with_rules(&level, &ways, &ps, spot, 220, &rules::DEFAULTS, false),
        Stride::Steer(_)
    ));
    assert_eq!(
        walk.take_pending_link_cross(),
        Some((0, false)),
        "client Walk must clear cross_sent and re-issue crossing immediately after observed server abort"
    );
    // Repeated server aborts must terminate with Stride::Unreachable instead of looping forever.
    let mut gave_up = false;
    let mut t_ms = 260;
    for _ in 0..8 {
        let _ = walk.stride_with_rules(&level, &ways, &ps, spot, t_ms, &rules::DEFAULTS, true);
        t_ms += 40;
        if matches!(
            walk.stride_with_rules(&level, &ways, &ps, spot, t_ms, &rules::DEFAULTS, false),
            Stride::Unreachable
        ) {
            gave_up = true;
            break;
        }
        let _ = walk.take_pending_link_cross();
        t_ms += 40;
    }
    assert!(
        gave_up,
        "repeated GroundNav server aborts must terminate with Stride::Unreachable"
    );
}
