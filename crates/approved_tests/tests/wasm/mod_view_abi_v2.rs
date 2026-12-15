//! Integration and security/privacy verification suite for Seam D:
//! View ABI v2 (`read_entity_ext`, `read_view_inputs`, `has_los`,
//! `set_look_steer`, `set_world_marker`), `kind = "view"` client-local inputs,
//! dual v1/v2 guest coexistence, entity privacy filtering, PvP look-steer
//! guards, and the `samples/mods/target-lock-on` sample mod.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use mod_abi::view::{
    VIEW_ABI_VERSION, ViewEntity, ViewEntityExt, ViewFrameInfo, ViewInputState, entity_flags,
    frame_flags, look_steer_flags, look_steer_permitted, marker_style, view_entity_visible,
};
use record::{ModManifest, ModSimImpact, SolvedMod, classify_mod_sim_impact};
use session::mod_hooks::{ResolvedModInputKind, resolve_inputs};
use wasm_host::{
    CompiledView, Host, ViewFrameInput, ViewGuest, ViewGuestConfig, ViewStepResult, validate_view,
};

type LosChecker = Arc<dyn Fn([f32; 3], [f32; 3]) -> bool + Send + Sync>;

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("crates/")
        .parent()
        .expect("repo root")
        .to_path_buf()
}

fn mod_dir(id: &str) -> PathBuf {
    repo_root().join("samples").join("mods").join(id)
}

#[test]
fn target_lock_on_view_abi_v2_fail_closed_los_and_v1_coexistence() {
    approved_tests::init_stage_plugins();
    let dir = mod_dir("target-lock-on");
    let manifest = ModManifest::from_file(&dir.join("mod.toml")).expect("parse manifest");
    assert_eq!(manifest.id, "target-lock-on");
    assert!(
        manifest.capabilities.view_look_steer,
        "target-lock-on must opt into capabilities.view_look_steer"
    );
    // Must classify as 100% ClientOnly even though it declares `[inputs.*]` with kind = "view".
    assert_eq!(
        classify_mod_sim_impact(&manifest, &dir, None),
        ModSimImpact::ClientOnly
    );

    // Explicitly verify `kind = "view"` inputs NEVER allocate `Command::extra` bits
    // or shift sim mod indices.
    let solved = vec![SolvedMod {
        manifest: manifest.clone(),
        root: dir.clone(),
        profile_index: Some(0),
    }];
    let resolved = resolve_inputs(&solved).expect("resolve target-lock-on inputs");
    assert!(
        resolved.input_ranges.is_empty(),
        "kind = \"view\" inputs must allocate zero Command::extra bits"
    );
    assert!(resolved.pause_actions.is_empty());
    assert!(
        !resolved.entries.is_empty(),
        "target-lock-on should resolve its declared view inputs"
    );
    for entry in &resolved.entries {
        assert_eq!(entry.mod_index, u16::MAX);
        assert!(
            matches!(entry.kind, ResolvedModInputKind::View { .. }),
            "expected View input kind, got {:?}",
            entry.kind
        );
    }

    // Verify `apply_mod_camera` shortest-path yaw lerp across ±180° and unbounded Look::yaw.
    let ((_, angles, _), _, applied) = session::mod_hooks::apply_mod_camera(
        ([0.0, 0.0, 1.5], [0.0, 1070.0, 0.0], 55.0),
        None,
        Some(session::mod_hooks::ModCameraPose::Override {
            pos: [0.0, 0.0, 1.5],
            angles: [0.0, -10.0, 0.0],
            fov: 55.0,
            blend: 0.5,
        }),
        (false, false, false, false),
        0.0,
        |_, dst| dst,
    );
    assert!(applied);
    assert!(
        (angles[1] - 1070.0).abs() < 1e-3,
        "yaw lerp must take shortest path across wraparound, got {}",
        angles[1]
    );

    // Build real `target_lock_on_view.wasm` on demand (skips only if wasm32 target is absent).
    let Some(wasm_bytes) = approved_tests::target_lock_on_module(env!("CARGO_TARGET_TMPDIR"))
    else {
        return;
    };
    let host = Host::with_cache(None).expect("wasm host");
    let validated = validate_view("target-lock-on", &wasm_bytes).expect("validate v2 view wasm");
    let compiled = CompiledView::compile(&host, &validated).expect("compile v2 view wasm");
    let mut guest = ViewGuest::new(
        compiled,
        ViewGuestConfig {
            mod_id: "target-lock-on".into(),
            priority: 10,
            load_index: 0,
            allow_look_steer: true,
            ..Default::default()
        },
    )
    .expect("instantiate target-lock-on view guest");

    let mk_input = |pressed_mask: u64,
                    mouse_dx: f32,
                    foe1_alive: bool,
                    los_checker: Option<LosChecker>,
                    flags: u32|
     -> Arc<ViewFrameInput> {
        let mut by_mod = BTreeMap::new();
        by_mod.insert(
            "target-lock-on".to_string(),
            ViewInputState {
                pressed_mask,
                mouse_dx,
                ..Default::default()
            },
        );
        let own = ViewEntity {
            id: 1,
            flags: entity_flags::ALIVE | entity_flags::FIGHTER | entity_flags::PARTY,
            pos: [0.0, 0.0, 0.0],
            yaw: 0.0,
            hp: 10000,
            max_hp: 10000,
            ..Default::default()
        };
        let foe1 = ViewEntity {
            id: 2,
            flags: if foe1_alive {
                entity_flags::ALIVE
                    | entity_flags::FIGHTER
                    | entity_flags::HOSTILE
                    | entity_flags::TARGETABLE
            } else {
                entity_flags::FIGHTER | entity_flags::HOSTILE
            },
            pos: [8.0, 0.0, 0.0],
            yaw: 180.0,
            hp: if foe1_alive { 6000 } else { 0 },
            max_hp: 8000,
            ..Default::default()
        };
        let foe2 = ViewEntity {
            id: 3,
            flags: entity_flags::ALIVE
                | entity_flags::FIGHTER
                | entity_flags::HOSTILE
                | entity_flags::TARGETABLE,
            pos: [8.0, -5.0, 0.0],
            yaw: 180.0,
            hp: 5000,
            max_hp: 8000,
            ..Default::default()
        };
        let ext = |id: u32, pos: [f32; 3]| ViewEntityExt {
            id,
            aim_pos: [pos[0], pos[1], pos[2] + 1.1],
            grounded: 1,
            ..Default::default()
        };
        Arc::new(ViewFrameInput {
            sim_tick: 10,
            info: ViewFrameInfo {
                view_ms: 1000,
                dt_secs: 0.016,
                alpha: 1.0,
                own_entity: 1,
                target_entity: mod_abi::NO_ID,
                entity_count: 3,
                flags,
            },
            entities: vec![own, foe1, foe2],
            entities_ext: vec![ext(1, own.pos), ext(2, foe1.pos), ext(3, foe2.pos)],
            view_inputs: ViewInputState::default(),
            view_inputs_by_mod: by_mod,
            los_checker,
            global_los_used: None,
            components: BTreeMap::new(),
            notices: Vec::new(),
            ..ViewFrameInput::default()
        })
    };

    // Frame 0 (fail-closed LOS test): when `los_checker` is `None`, `has_los` returns -1
    // (unavailable) so `target-lock-on` MUST refuse to acquire a target!
    let ViewStepResult::Ok(out0) = guest.step(mk_input(
        1 << 0,
        0.0,
        true,
        None,
        frame_flags::LOOK_STEER_ALLOWED,
    )) else {
        panic!("frame 0 failed");
    };
    assert!(
        out0.look_steer.is_none(),
        "has_los must fail closed (-1) when no los_checker is attached"
    );
    assert!(out0.world_markers.is_empty());

    let clear_los: LosChecker = Arc::new(|_, _| true);

    // Frame 1: Press lock toggle (tag 0) with clear LOS -> acquires foe1, emits diamond marker.
    let ViewStepResult::Ok(out1) = guest.step(mk_input(
        1 << 0,
        0.0,
        true,
        Some(clear_los.clone()),
        frame_flags::LOOK_STEER_ALLOWED,
    )) else {
        panic!("frame 1 failed");
    };
    let steer1 = out1.look_steer.expect("look_steer emitted on lock");
    assert!(
        steer1.yaw_deg.abs() < 2.0,
        "expected yaw ~0°, got {}",
        steer1.yaw_deg
    );
    assert_ne!(steer1.flags & look_steer_flags::SUPPRESS_LOOK, 0);
    assert_eq!(out1.world_markers.len(), 1);
    assert_eq!(out1.world_markers[0].style, marker_style::DIAMOND);
    assert_eq!(out1.world_markers[0].entity_id, 2);
    assert!((out1.world_markers[0].pos[0] - 8.0).abs() < 0.01);
    assert_eq!(
        out1.bus_writes.get("locked"),
        Some(&wasm_host::ViewBusValue::Bool(true))
    );

    // Frame 2: Press Switch Right (tag 2) -> switches to foe2 (yaw ≈ -32°).
    let ViewStepResult::Ok(out2) = guest.step(mk_input(
        1 << 2,
        0.0,
        true,
        Some(clear_los.clone()),
        frame_flags::LOOK_STEER_ALLOWED,
    )) else {
        panic!("frame 2 failed");
    };
    let steer2 = out2.look_steer.expect("look_steer on switched target");
    assert!(
        steer2.yaw_deg < -25.0 && steer2.yaw_deg > -40.0,
        "expected yaw toward foe2 (~-32°), got {}",
        steer2.yaw_deg
    );
    assert!((out2.world_markers[0].pos[1] - (-5.0)).abs() < 0.01);

    // Frame 2b: PvP / policy denial (`LOOK_STEER_ALLOWED` cleared) cleanly unlocks
    // without leaving ghost markers or additive camera overrides behind.
    let ViewStepResult::Ok(out_pvp) =
        guest.step(mk_input(0, 0.0, true, Some(clear_los.clone()), 0))
    else {
        panic!("frame 2b failed");
    };
    assert!(out_pvp.look_steer.is_none());
    assert!(out_pvp.world_markers.is_empty());
    assert_eq!(
        out_pvp.bus_writes.get("locked"),
        Some(&wasm_host::ViewBusValue::Bool(false))
    );

    // Re-lock before testing dialogue break.
    let ViewStepResult::Ok(out_relock) = guest.step(mk_input(
        1 << 0,
        0.0,
        true,
        Some(clear_los.clone()),
        frame_flags::LOOK_STEER_ALLOWED,
    )) else {
        panic!("relock frame failed");
    };
    assert!(out_relock.look_steer.is_some());

    // Frame 3: Enter dialogue (`TALKING`) -> lock auto-breaks cleanly.
    let ViewStepResult::Ok(out3) = guest.step(mk_input(
        0,
        0.0,
        true,
        Some(clear_los.clone()),
        frame_flags::TALKING | frame_flags::LOOK_STEER_ALLOWED,
    )) else {
        panic!("frame 3 failed");
    };
    assert!(out3.look_steer.is_none(), "lock must break during dialogue");
    assert!(out3.world_markers.is_empty());
    assert_eq!(
        out3.bus_writes.get("locked"),
        Some(&wasm_host::ViewBusValue::Bool(false))
    );
    // The host now runs View ABI v3 and still accepts this v2 module.
    const { assert!(VIEW_ABI_VERSION >= 2) };

    // Dual v1/v2 coexistence: v1 `sith-bleed-hud` still validates, compiles, and steps on v2 host.
    if let Some(v1_bytes) = approved_tests::sith_bleed_hud_module(env!("CARGO_TARGET_TMPDIR")) {
        let v1_val = validate_view("sith-bleed-hud", &v1_bytes).expect("v1 view mod validates");
        let v1_comp = CompiledView::compile(&host, &v1_val).expect("v1 view mod compiles");
        let mut v1_guest = ViewGuest::new(
            v1_comp,
            ViewGuestConfig {
                mod_id: "sith-bleed-hud".into(),
                priority: 20,
                load_index: 1,
                ..Default::default()
            },
        )
        .expect("v1 view guest instantiates");
        let res = v1_guest.step(mk_input(0, 0.0, true, Some(clear_los), 0));
        assert!(matches!(res, ViewStepResult::Ok(_)));
    }
}

#[test]
fn entity_privacy_and_pvp_look_steer_policies_fail_closed() {
    approved_tests::init_stage_plugins();
    // Own entity is always visible even when hidden/invisible/stealthed.
    assert!(view_entity_visible(
        true, true, false, true, true, false, true
    ));

    // Friendly non-hostile party companion stays visible even in stealth or invisibility.
    assert!(view_entity_visible(
        false, true, false, false, true, false, true
    ));

    // Non-party neutral/hostile hidden or unseen-invisible fighters are stripped.
    assert!(!view_entity_visible(
        false, false, false, true, false, false, false
    ));
    assert!(!view_entity_visible(
        false, false, true, false, true, false, false
    ));
    // True seeing reveals invisible (non-hidden, non-stealthed) hostile fighters.
    assert!(view_entity_visible(
        false, false, true, false, true, true, false
    ));

    // Stealthed hostiles (both NPCs and PvP avatars) are ALWAYS stripped to prevent stealth radar.
    assert!(!view_entity_visible(
        false, false, true, false, false, true, true
    ));
    // Even if `in_party` were erroneously true for a hostile fighter, hostility overrides it.
    assert!(!view_entity_visible(
        false, true, true, true, false, false, false
    ));
    assert!(!view_entity_visible(
        false, true, true, false, true, false, false
    ));
    assert!(!view_entity_visible(
        false, true, true, false, false, true, true
    ));

    // Visible non-stealthed hostile is exposed.
    assert!(view_entity_visible(
        false, false, true, false, false, false, false
    ));

    // Look steering policy: allowed only when client mods are allowed AND area is NOT full-FF PvP.
    assert!(look_steer_permitted(true, false));
    assert!(!look_steer_permitted(false, false));
    assert!(!look_steer_permitted(true, true));
    assert!(!look_steer_permitted(false, true));
}
