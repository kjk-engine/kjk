//! Approved tests for M3 Part 1: jump/drop link physics (D6, D22), NavMesh
//! link storage/codec/digest zero-overhead invariant, unified A* planning
//! with capability/profile filtering (D4, finding 18), session link wiring,
//! Studio D6 speed warnings, and `kjk mod check` area link validation.

use std::sync::Arc;

use collision::jumps::{
    JA_RUN_SPEED_MPS, KOTOR_RUN_SPEED_MPS, PLAIN_JUMP, PLAIN_JUMP_RISE, airtime, link_lands,
    link_lands_with_lip, min_run_speed_mps,
};
use collision::nav::{LinkCaps, LinkKind, LinkPenalties, NavMesh, NavProfile, WalkmeshCosts};
use collision::{BoxWorld, Solid, UNIT};
use level_data::area::{AreaFile, LinkKind as AreaLinkKind, NavLink};
use session::area_additions::{AreaAdditions, apply_nav_links};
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
