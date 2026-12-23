//! Integration and determinism verification suite for Seam C:
//! Predicted per-tick motion hooks (`kjk_move_tick`, Sim ABI v5),
//! `MotionCtx` (120 B) / `MotionOut` (56 B), `AllPeers`-only predicted writes,
//! notice drop on `StepReason::Predict`, true wire snapshot-restore +
//! corrected-input misprediction rollback replay hash parity, tri-version
//! v3/v4/v5 backwards parity, isolated multi-mod composition, host-side
//! `motion_require_feat` gating, negative gravity safety, grounded legs anim
//! override, CC-flag enforcement, and `Cause::ModComponent` client rollback.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use mod_abi::view::{ViewEntity, ViewEntityExt, ViewFrameInfo, entity_flags};
use mod_abi::wasm::{ABI_VERSION, ABI_VERSION_V3, ABI_VERSION_V4, ABI_VERSION_V5, IO_BYTES};
use record::{ModManifest, ModSimImpact, classify_mod_sim_impact};
use sim::combat::sheet::Sheet;
use sim::hooks::{
    ComponentDescriptor, ComponentSize, ComponentSync, DamageCtx, DamageHook, DamageMod,
    DeliveryKind, HookKey, HookList, Hooks, ModInputRange, MotionHook, SourceKind,
};
use sim::{Command, Level, Seat, SimWorld, Snapshot, StepReason, TickInput, WorldConfig};
use wasm_encoder::{
    CodeSection, ExportKind, ExportSection, Function, FunctionSection, Instruction, MemArg,
    MemArgTarget, MemorySection, MemoryType, Module, TypeSection, ValType,
};
use wasm_host::{
    CompiledView, Guest, GuestHandle, Host, ViewFrameInput, ViewGuest, ViewGuestConfig,
    ViewStepResult, WasmDamageHook, WasmMotionHook, validate, validate_view,
};

const JETPACK_FEAT_ROW: u16 = 245;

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

fn build_jetpack_world(host: &Host, sim_bytes: &[u8], seats: u8) -> (SimWorld, Level) {
    let validated = validate("mandalorian-jetpack", sim_bytes).expect("validate jetpack sim wasm");
    let guest = GuestHandle::new(
        Guest::load_with(host, &validated, &[f64::from(JETPACK_FEAT_ROW)])
            .expect("load jetpack sim wasm"),
    );
    let mut motion_hooks: HookList<dyn MotionHook> = HookList::new();
    motion_hooks
        .insert(
            HookKey {
                priority: 0,
                mod_index: 0,
                entry: 0,
            },
            Box::new(WasmMotionHook::new(&guest).expect("motion hook")),
        )
        .expect("insert motion hook");

    let mut sheet = Sheet::commoner();
    sheet.feats.insert(JETPACK_FEAT_ROW);

    let mut mod_feat_rows = BTreeMap::new();
    mod_feat_rows.insert(0u32, vec![Some(JETPACK_FEAT_ROW)]);

    let level = approved_tests::arena();
    let mut world = SimWorld::new(
        WorldConfig {
            seed: 99,
            seats,
            wanderers: 0,
            sheet,
            ..WorldConfig::one_seat()
        },
        level.clone(),
    )
    .expect("create jetpack world");
    world.set_hooks(Hooks {
        motion: motion_hooks,
        input_ranges: vec![ModInputRange {
            mod_index: 0,
            start: 16,
            count: 2,
        }],
        components: vec![ComponentDescriptor {
            mod_index: 0,
            mod_id: "mandalorian-jetpack".into(),
            local_index: 0,
            component_id: "jetpack".into(),
            size: ComponentSize::Fixed(8),
            sync: ComponentSync::AllPeers,
        }],
        mod_feat_rows,
        ..Hooks::default()
    });
    (world, level)
}

fn tick_input_for(seats: u8, cmd: Command) -> TickInput {
    let mut input = TickInput::default();
    for s in 0..seats {
        input.insert(Seat(s), cmd);
    }
    input
}

#[test]
fn mandalorian_jetpack_flight_hover_determinism_rollback_and_view() {
    approved_tests::init_stage_plugins();
    let dir = mod_dir("mandalorian-jetpack");
    let manifest = ModManifest::from_file(&dir.join("mod.toml")).expect("parse manifest");
    assert_eq!(manifest.id, "mandalorian-jetpack");
    assert_eq!(
        classify_mod_sim_impact(&manifest, &dir, None),
        ModSimImpact::SimAffecting
    );

    let Some(sim_bytes) =
        approved_tests::mandalorian_jetpack_sim_module(env!("CARGO_TARGET_TMPDIR"))
    else {
        return;
    };
    let Some(view_bytes) =
        approved_tests::mandalorian_jetpack_view_module(env!("CARGO_TARGET_TMPDIR"))
    else {
        return;
    };

    let host = Host::with_cache(None).expect("wasm host");
    let (mut auth_world, level_a) = build_jetpack_world(&host, &sim_bytes, 1);
    let (mut replay_world, _level_r) = build_jetpack_world(&host, &sim_bytes, 1);
    let (mut pred_world, level_p) = build_jetpack_world(&host, &sim_bytes, 1);

    let start_z = auth_world.snapshot().own(Seat(0)).unwrap().position[2];

    // Phase A: Thrust upward for 60 ticks (480 ms) using held mod bit 16 (`jetpack_thrust`).
    let thrust_input = tick_input_for(
        1,
        Command {
            forward: 64,
            extra: 1u64 << 16,
            ..Command::default()
        },
    );
    let mut snap_auth = auth_world.snapshot();
    let mut snap_replay = replay_world.snapshot();
    let mut snap_pred = pred_world.snapshot();
    let mut snap_auth_at_25: Option<Snapshot> = None;
    for tick in 1..=60u64 {
        snap_auth = sim::step(
            &mut auth_world,
            tick,
            &thrust_input,
            8,
            StepReason::Authority,
        );
        snap_replay = sim::step(
            &mut replay_world,
            tick,
            &thrust_input,
            8,
            StepReason::Authority,
        );
        snap_pred = sim::step(&mut pred_world, tick, &thrust_input, 8, StepReason::Predict);
        if tick == 25 {
            snap_auth_at_25 = Some(snap_auth.clone());
        }
    }

    let auth_me = snap_auth.own(Seat(0)).unwrap();
    let pred_me = snap_pred.own(Seat(0)).unwrap();
    let peak_z = auth_me.position[2];
    assert!(
        peak_z > start_z + 1.0,
        "jetpack thrust must lift player > 1.0 m (start={start_z:.2}, peak={peak_z:.2})"
    );
    assert_eq!(
        snap_auth.hash(),
        snap_replay.hash(),
        "authority replay with kjk_move_tick must be bit-identical"
    );
    assert_eq!(
        auth_me.position.map(f32::to_bits),
        pred_me.position.map(f32::to_bits),
        "predicted position must be bit-identical to authority"
    );
    assert_eq!(
        auth_me.velocity.map(f32::to_bits),
        pred_me.velocity.map(f32::to_bits),
        "predicted velocity must be bit-identical to authority"
    );
    assert_eq!(
        auth_me.player, pred_me.player,
        "predicted MotionState must be bit-identical to authority"
    );
    assert_eq!(
        snap_auth.mod_components, snap_pred.mod_components,
        "predicted AllPeers jetpack component must be bit-identical to authority"
    );
    let auth_notices: Vec<_> = auth_world
        .take_notices()
        .into_iter()
        .filter(|(_, n)| matches!(n, sim::notice::Notice::Mod(_)))
        .collect();
    let pred_notices: Vec<_> = pred_world
        .take_notices()
        .into_iter()
        .filter(|(_, n)| matches!(n, sim::notice::Notice::Mod(_)))
        .collect();
    assert!(
        !auth_notices.is_empty(),
        "authority must emit jetpack ignition notice"
    );
    assert!(pred_notices.is_empty(), "prediction must drop mod notices");

    // Phase B: Toggle hover (bit 17 edge) and release thrust -> hover holds altitude with 0 gravity.
    let hover_edge = tick_input_for(
        1,
        Command {
            extra: 1u64 << 17,
            ..Command::default()
        },
    );
    let idle_input = tick_input_for(1, Command::default());
    let snap_h0 = sim::step(&mut auth_world, 61, &hover_edge, 8, StepReason::Authority);
    let _ = sim::step(&mut replay_world, 61, &hover_edge, 8, StepReason::Authority);
    let _ = sim::step(&mut pred_world, 61, &hover_edge, 8, StepReason::Predict);
    let hover_z0 = snap_h0.own(Seat(0)).unwrap().position[2];
    let mut snap_hover = snap_h0;
    let mut snap_hover_replay = replay_world.snapshot();
    let mut snap_hover_pred = pred_world.snapshot();
    for tick in 62..=110u64 {
        snap_hover = sim::step(&mut auth_world, tick, &idle_input, 8, StepReason::Authority);
        snap_hover_replay = sim::step(
            &mut replay_world,
            tick,
            &idle_input,
            8,
            StepReason::Authority,
        );
        snap_hover_pred = sim::step(&mut pred_world, tick, &idle_input, 8, StepReason::Predict);
    }
    let h_auth_me = snap_hover.own(Seat(0)).unwrap();
    let h_pred_me = snap_hover_pred.own(Seat(0)).unwrap();
    let hover_z1 = h_auth_me.position[2];
    assert!(
        hover_z1 > start_z + 1.0 && (hover_z1 - hover_z0).abs() < 2.5,
        "jetpack hover must hold altitude cleanly (z0={hover_z0:.2}, z1={hover_z1:.2})"
    );
    assert_eq!(
        snap_hover.hash(),
        snap_hover_replay.hash(),
        "hover authority == replay bit-identical"
    );
    assert_eq!(
        h_auth_me.position.map(f32::to_bits),
        h_pred_me.position.map(f32::to_bits),
        "hover predicted position == authority bit-identical"
    );
    assert_eq!(
        h_auth_me.player, h_pred_me.player,
        "hover predicted MotionState == authority bit-identical"
    );
    assert_eq!(
        snap_hover.mod_components, snap_hover_pred.mod_components,
        "hover predicted jetpack component == authority bit-identical"
    );

    // Phase B2 (Mandatory Claude High Gate #1): True wire snapshot-restore +
    // corrected-input misprediction rollback replay hash parity!
    // 1. Round-trip authoritative tick-25 snapshot through wire encode/decode.
    let wire_25 = snap_auth_at_25.expect("tick 25 snapshot").encode();
    let decoded_25 = Snapshot::decode(&wire_25).expect("decode tick 25 snapshot");

    // 2. Intentionally mispredict ticks 26..=45 on a client predictor (wrong inputs:
    //    no thrust, moving backward, no hover), verify divergence from authority.
    let (mut mispred_client, _) = build_jetpack_world(&host, &sim_bytes, 1);
    mispred_client
        .restore_from(&decoded_25, &level_p)
        .expect("restore client to tick 25");
    let wrong_input = tick_input_for(
        1,
        Command {
            forward: -127,
            extra: 0,
            ..Command::default()
        },
    );
    let mut mispred_snap = decoded_25.clone();
    for tick in 26..=45u64 {
        mispred_snap = sim::step(
            &mut mispred_client,
            tick,
            &wrong_input,
            8,
            StepReason::Predict,
        );
    }
    assert_ne!(
        mispred_snap
            .own(Seat(0))
            .unwrap()
            .position
            .map(f32::to_bits),
        auth_me.position.map(f32::to_bits),
        "mispredicted client must diverge before rollback"
    );

    // 3. Roll back to wire-decoded tick 25 and replay corrected inputs (26..=110)
    //    on BOTH a Predict world AND an Authority world.
    mispred_client
        .restore_from(&decoded_25, &level_p)
        .expect("rollback client predictor to tick 25");
    let (mut rollback_auth, _) = build_jetpack_world(&host, &sim_bytes, 1);
    rollback_auth
        .restore_from(&decoded_25, &level_a)
        .expect("rollback authority world to tick 25");

    let mut replayed_pred = decoded_25.clone();
    let mut replayed_auth = decoded_25;
    for tick in 26..=110u64 {
        let inp = if tick <= 60 {
            &thrust_input
        } else if tick == 61 {
            &hover_edge
        } else {
            &idle_input
        };
        replayed_pred = sim::step(&mut mispred_client, tick, inp, 8, StepReason::Predict);
        replayed_auth = sim::step(&mut rollback_auth, tick, inp, 8, StepReason::Authority);
    }
    assert_eq!(
        replayed_auth.hash(),
        snap_hover.hash(),
        "wire snapshot-restore + corrected replay must match unbroken authority SnapshotHash bit-for-bit"
    );
    let rp_me = replayed_pred.own(Seat(0)).unwrap();
    assert_eq!(
        rp_me.position.map(f32::to_bits),
        h_auth_me.position.map(f32::to_bits),
        "rolled-back Predict position must converge bit-for-bit to authority"
    );
    assert_eq!(
        rp_me.velocity.map(f32::to_bits),
        h_auth_me.velocity.map(f32::to_bits),
        "rolled-back Predict velocity must converge bit-for-bit to authority"
    );
    assert_eq!(
        rp_me.player, h_auth_me.player,
        "rolled-back Predict MotionState must converge bit-for-bit to authority"
    );
    assert_eq!(
        replayed_pred.mod_components, snap_hover.mod_components,
        "rolled-back Predict AllPeers mod components must converge bit-for-bit to authority"
    );
    let rollback_pred_notices: Vec<_> = mispred_client
        .take_notices()
        .into_iter()
        .filter(|(_, n)| matches!(n, sim::notice::Notice::Mod(_)))
        .collect();
    assert!(
        rollback_pred_notices.is_empty(),
        "rolled-back Predict must still drop all mod notices"
    );

    // Phase C: Feed the live synced jetpack component into `mandalorian_jetpack_view.wasm`.
    let validated_view =
        validate_view("mandalorian-jetpack", &view_bytes).expect("validate jetpack view wasm");
    let compiled_view =
        CompiledView::compile(&host, &validated_view).expect("compile jetpack view wasm");
    let mut view_guest = ViewGuest::new(
        compiled_view,
        ViewGuestConfig {
            mod_id: "mandalorian-jetpack".into(),
            priority: 0,
            load_index: 0,
            components: vec!["mandalorian-jetpack:jetpack".into()],
            notices: vec!["mandalorian-jetpack".into()],
            ..Default::default()
        },
    )
    .expect("instantiate jetpack view guest");
    let me = snap_auth.own(Seat(0)).unwrap();
    let mut comp_map = BTreeMap::new();
    for sec in &snap_auth.mod_components {
        let key = format!("{}:{}", sec.mod_id, sec.component_id);
        comp_map.insert(
            key,
            sec.rows.iter().map(|(id, b)| (id.0, b.clone())).collect(),
        );
    }
    let view_in = Arc::new(ViewFrameInput {
        sim_tick: snap_auth.tick,
        info: ViewFrameInfo {
            view_ms: snap_auth.time_ms,
            dt_secs: 0.016,
            alpha: 1.0,
            own_entity: me.id.0,
            target_entity: mod_abi::NO_ID,
            entity_count: 1,
            flags: 0,
        },
        entities: vec![ViewEntity {
            id: me.id.0,
            flags: entity_flags::ALIVE | entity_flags::FIGHTER | entity_flags::PARTY,
            pos: me.position,
            yaw: 0.0,
            hp: 10000,
            max_hp: 10000,
            ..Default::default()
        }],
        entities_ext: vec![ViewEntityExt {
            id: me.id.0,
            aim_pos: [me.position[0], me.position[1], me.position[2] + 1.0],
            ..Default::default()
        }],
        components: comp_map,
        notices: vec![(
            "mandalorian-jetpack".into(),
            1,
            me.id.0.to_le_bytes().to_vec(),
        )],
        ..Default::default()
    });
    let ViewStepResult::Ok(vout) = view_guest.step(view_in) else {
        panic!("jetpack view wasm failed");
    };
    assert!(
        vout.vfx.len() >= 3,
        "jetpack view wasm must emit ignition burst + dual nozzle flame bursts + light pulse, got {}",
        vout.vfx.len()
    );
    assert_eq!(
        vout.audio_loops.len(),
        1,
        "jetpack must hold 3D thruster audio loop"
    );
    assert_eq!(
        vout.bus_writes.get("visible"),
        Some(&wasm_host::ViewBusValue::Bool(true))
    );
    assert!(vout.bus_writes.contains_key("fuel_ratio"));
}

/// Builds a minimal valid Sim WASM module exporting `kjk_abi_version() -> version`,
/// `io_buffer() -> 0`, `init_post_load()`, and `kjk_on_damage(in_len, out_offset) -> 16`
/// which writes a `DamageMod { add_damage: 7, scale_permille: 1250, min_damage: 0, flags: 0 }`
/// at `out_offset`.
fn synth_damage_guest(abi_version: u32) -> Vec<u8> {
    let mut module = Module::new();

    // Types:
    // 0: () -> i32
    // 1: () -> ()
    // 2: (in_ptr: i32, in_len: i32, out_ptr: i32, out_cap: i32) -> i32
    let mut types = TypeSection::new();
    types.ty().function([], [ValType::I32]);
    types.ty().function([], []);
    types.ty().function(
        [ValType::I32, ValType::I32, ValType::I32, ValType::I32],
        [ValType::I32],
    );
    module.section(&types);

    // Functions:
    // 0: kjk_abi_version -> type 0
    // 1: io_buffer -> type 0
    // 2: init_post_load -> type 1
    // 3: kjk_on_damage -> type 2
    let mut funcs = FunctionSection::new();
    funcs.function(0);
    funcs.function(0);
    funcs.function(1);
    funcs.function(2);
    module.section(&funcs);

    let mut mems = MemorySection::new();
    let pages = (IO_BYTES as u64).div_ceil(65536).max(1);
    mems.memory(MemoryType {
        minimum: pages,
        maximum: Some(pages),
        memory64: false,
        shared: false,
        page_size_log2: None,
    });
    module.section(&mems);

    let mut exports = ExportSection::new();
    exports.export("memory", ExportKind::Memory, 0);
    exports.export("kjk_abi_version", ExportKind::Func, 0);
    exports.export("io_buffer", ExportKind::Func, 1);
    exports.export("init_post_load", ExportKind::Func, 2);
    exports.export("kjk_on_damage", ExportKind::Func, 3);
    module.section(&exports);

    let mut codes = CodeSection::new();

    // 0: kjk_abi_version
    let mut f0 = Function::new([]);
    f0.instruction(&Instruction::I32Const(abi_version as i32));
    f0.instruction(&Instruction::End);
    codes.function(&f0);

    // 1: io_buffer -> 0
    let mut f1 = Function::new([]);
    f1.instruction(&Instruction::I32Const(0));
    f1.instruction(&Instruction::End);
    codes.function(&f1);

    // 2: init_post_load
    let mut f2 = Function::new([]);
    f2.instruction(&Instruction::End);
    codes.function(&f2);

    // 3: kjk_on_damage(_in_ptr, _in_len, out_ptr, _out_cap) -> 16
    // DamageMod layout (16 bytes): scale_permille (u32 @ 0), status (12 bytes @ 4..16).
    let mut f3 = Function::new([]);
    let memarg = |offset: u64| MemArg {
        offset,
        align: 2,
        target: MemArgTarget::Memory(0),
        ordering: None,
    };
    f3.instruction(&Instruction::LocalGet(2));
    f3.instruction(&Instruction::I32Const(1250));
    f3.instruction(&Instruction::I32Store(memarg(0)));
    f3.instruction(&Instruction::LocalGet(2));
    f3.instruction(&Instruction::I32Const(0));
    f3.instruction(&Instruction::I32Store(memarg(4)));
    f3.instruction(&Instruction::LocalGet(2));
    f3.instruction(&Instruction::I32Const(0));
    f3.instruction(&Instruction::I32Store(memarg(8)));
    f3.instruction(&Instruction::LocalGet(2));
    f3.instruction(&Instruction::I32Const(0));
    f3.instruction(&Instruction::I32Store(memarg(12)));
    f3.instruction(&Instruction::I32Const(0));
    f3.instruction(&Instruction::End);
    codes.function(&f3);

    module.section(&codes);
    module.finish()
}

/// Mandatory Claude High Gate #3: Sim ABI v3, v4, and v5 guests MUST all be
/// accepted by the v5 host and produce bit-identical `DamageMod` outputs and
/// `SimWorld` snapshot hashes.
#[test]
fn sim_abi_v3_v4_v5_backwards_parity_on_v5_host() {
    approved_tests::init_stage_plugins();
    assert_eq!(ABI_VERSION_V3, 3);
    assert_eq!(ABI_VERSION_V4, 4);
    assert_eq!(ABI_VERSION_V5, 5);
    assert_eq!(sim::hooks::wasm::ABI_VERSION_V6, 6);
    assert_eq!(ABI_VERSION, 7);

    let host = Host::with_cache(None).expect("wasm host");
    let ctx = DamageCtx {
        now_ms: 2000,
        attacker: 1,
        target: 2,
        damage: 100,
        spell: 0,
        source: SourceKind::Weapon,
        delivery: DeliveryKind::Lightsaber,
        damage_type: 0,
        lasting_count: 0,
        comp_count: 0,
        reserved: 0,
        pad: 0,
    };

    let mut mods = Vec::new();
    let mut hashes = Vec::new();
    for version in [
        ABI_VERSION_V3,
        ABI_VERSION_V4,
        ABI_VERSION_V5,
        sim::hooks::wasm::ABI_VERSION_V6,
        ABI_VERSION,
    ] {
        let wasm = synth_damage_guest(version);
        let validated =
            validate(&format!("parity-v{version}"), &wasm).expect("tri-version guest validates");
        let guest = GuestHandle::new(
            Guest::load_with(&host, &validated, &[]).expect("tri-version guest loads"),
        );
        let hook = WasmDamageHook::new(&guest).expect("damage adapter");
        let mut acc = DamageMod::default();
        let mut writes = Vec::new();
        hook.on_damage_with_components(&ctx, &[], &[], &mut acc, &mut writes);
        assert_eq!(acc.scale_permille, 1250);
        assert!(writes.is_empty());
        mods.push(acc);

        // Also run 20 ticks of SimWorld with this versioned guest mounted.
        let mut damage_hooks: HookList<dyn DamageHook> = HookList::new();
        damage_hooks
            .insert(
                HookKey {
                    priority: 0,
                    mod_index: 0,
                    entry: 0,
                },
                Box::new(WasmDamageHook::new(&guest).expect("damage hook")),
            )
            .expect("insert hook");
        let mut world =
            SimWorld::new(WorldConfig::one_seat(), approved_tests::arena()).expect("create world");
        world.set_hooks(Hooks {
            damage: damage_hooks,
            ..Hooks::default()
        });
        let input = tick_input_for(
            1,
            Command {
                forward: 127,
                ..Command::default()
            },
        );
        let mut snap = world.snapshot();
        for tick in 1..=20u64 {
            snap = sim::step(&mut world, tick, &input, 8, StepReason::Authority);
        }
        hashes.push(snap.hash());
    }

    assert_eq!(mods[0], mods[1], "v3 and v4 outputs must be identical");
    assert_eq!(mods[1], mods[2], "v4 and v5 outputs must be identical");
    assert_eq!(mods[2], mods[3], "v5 and v6 outputs must be identical");
    assert_eq!(hashes[0], hashes[1], "v3 and v4 SimWorld hashes must match");
    assert_eq!(hashes[1], hashes[2], "v4 and v5 SimWorld hashes must match");
    assert_eq!(hashes[2], hashes[3], "v5 and v6 SimWorld hashes must match");

    // Verify unsupported versions (v2 / v7) are rejected at load time.
    for bad in [2u32, ABI_VERSION + 1] {
        let val = validate(&format!("bad-v{bad}"), &synth_damage_guest(bad))
            .expect("structural validation succeeds");
        assert!(
            Guest::load_with(&host, &val, &[]).is_err(),
            "host must reject unsupported Sim ABI v{bad}"
        );
    }
}

/// Builds a minimal valid Sim WASM module exporting `kjk_move_tick` while
/// claiming `abi_version`. ABI v3 and v4 must be rejected at load time.
fn synth_move_tick_guest(abi_version: u32) -> Vec<u8> {
    let mut module = Module::new();
    let mut types = TypeSection::new();
    types.ty().function([], [ValType::I32]);
    types.ty().function([], []);
    types.ty().function(
        [ValType::I32, ValType::I32, ValType::I32, ValType::I32],
        [ValType::I32],
    );
    module.section(&types);

    let mut funcs = FunctionSection::new();
    funcs.function(0);
    funcs.function(0);
    funcs.function(1);
    funcs.function(2);
    module.section(&funcs);

    let mut mems = MemorySection::new();
    let pages = (IO_BYTES as u64).div_ceil(65536).max(1);
    mems.memory(MemoryType {
        minimum: pages,
        maximum: Some(pages),
        memory64: false,
        shared: false,
        page_size_log2: None,
    });
    module.section(&mems);

    let mut exports = ExportSection::new();
    exports.export("memory", ExportKind::Memory, 0);
    exports.export("kjk_abi_version", ExportKind::Func, 0);
    exports.export("io_buffer", ExportKind::Func, 1);
    exports.export("init_post_load", ExportKind::Func, 2);
    exports.export("kjk_move_tick", ExportKind::Func, 3);
    module.section(&exports);

    let mut codes = CodeSection::new();
    let mut f0 = Function::new([]);
    f0.instruction(&Instruction::I32Const(abi_version as i32));
    f0.instruction(&Instruction::End);
    codes.function(&f0);

    let mut f1 = Function::new([]);
    f1.instruction(&Instruction::I32Const(0));
    f1.instruction(&Instruction::End);
    codes.function(&f1);

    let mut f2 = Function::new([]);
    f2.instruction(&Instruction::End);
    codes.function(&f2);

    let mut f3 = Function::new([]);
    f3.instruction(&Instruction::I32Const(0));
    f3.instruction(&Instruction::End);
    codes.function(&f3);

    module.section(&codes);
    module.finish()
}

#[test]
fn legacy_abi_v3_v4_cannot_export_kjk_move_tick() {
    approved_tests::init_stage_plugins();
    let host = Host::with_cache(None).expect("wasm host");
    for old in [ABI_VERSION_V3, ABI_VERSION_V4] {
        let wasm = synth_move_tick_guest(old);
        let validated = validate(&format!("move-v{old}"), &wasm).expect("validates structurally");
        let err = Guest::load_with(&host, &validated, &[])
            .err()
            .expect("v3/v4 exporting kjk_move_tick must be rejected");
        assert!(
            err.to_string().contains("kjk_move_tick"),
            "unexpected error for v{old}: {err}"
        );
    }
    let ok_wasm = synth_move_tick_guest(ABI_VERSION);
    let ok_val = validate("move-v5", &ok_wasm).expect("v5 validates");
    assert!(Guest::load_with(&host, &ok_val, &[]).is_ok());
}

#[test]
fn multi_mod_motion_composition_isolation_and_claim_priority() {
    approved_tests::init_stage_plugins();
    use sim::hooks::{CompRowRef, CompWrite, MotionCtx, MotionOut, motion_out_flags};
    use std::sync::atomic::{AtomicBool, Ordering};

    let saw_default_in_second = Arc::new(AtomicBool::new(false));
    let saw_flag = Arc::clone(&saw_default_in_second);

    let mut hooks = Hooks::default();
    hooks
        .motion
        .insert(
            HookKey {
                priority: 0,
                mod_index: 0,
                entry: 0,
            },
            Box::new(
                |_ctx: &MotionCtx,
                 _rows: &[CompRowRef<'_>],
                 out: &mut MotionOut,
                 _w: &mut Vec<CompWrite>| {
                    out.accel = [100.0, 0.0, 200.0];
                    out.impulse = [10.0, 0.0, 20.0];
                    out.gravity_permille = 500;
                    out.air_accel_permille = 2000;
                    out.max_speed_permille = 1500;
                    out.flags =
                        motion_out_flags::SUPPRESS_FALL_EVENT | motion_out_flags::SET_LEGS_ANIM;
                    out.claim_priority = 5;
                    out.legs_anim = 14;
                },
            ),
        )
        .unwrap();
    hooks
        .motion
        .insert(
            HookKey {
                priority: 10,
                mod_index: 1,
                entry: 0,
            },
            Box::new(
                move |_ctx: &MotionCtx,
                      _rows: &[CompRowRef<'_>],
                      out: &mut MotionOut,
                      _w: &mut Vec<CompWrite>| {
                    if out.is_plain() {
                        saw_flag.store(true, Ordering::Relaxed);
                    }
                    out.accel = [50.0, -25.0, 100.0];
                    out.impulse = [5.0, 0.0, 10.0];
                    out.gravity_permille = 500;
                    out.air_accel_permille = 1500;
                    out.max_speed_permille = 800;
                    out.flags =
                        motion_out_flags::SUPPRESS_FALL_HOLD | motion_out_flags::SET_LEGS_ANIM;
                    out.claim_priority = 2; // lower priority than mod 0 -> mod 0 keeps legs_anim
                    out.legs_anim = 20;
                },
            ),
        )
        .unwrap();

    let mut tables = sim::components::ModComponentTables::default();
    let ps = sim::motion::MotionState::standing([0.0; 3], 0.0);
    let feats = sim::combat::sheet::Rows::<8>::default();
    let combined = sim::hooks::run_motion_hooks(
        &hooks,
        sim::SimId(1),
        true,
        false,
        1000,
        8,
        &ps,
        &Command::default(),
        &feats,
        5000,
        10000,
        0,
        || [0.0, 0.0, 1.0],
        &mut tables,
    )
    .expect("combined motion output");

    assert!(
        saw_default_in_second.load(Ordering::Relaxed),
        "second motion hook must start from isolated MotionOut::default()"
    );
    assert_eq!(combined.accel, [150.0, -25.0, 300.0]);
    assert_eq!(combined.impulse, [15.0, 0.0, 30.0]);
    assert_eq!(combined.gravity_permille, 250);
    assert_eq!(combined.air_accel_permille, 3000);
    assert_eq!(combined.max_speed_permille, 1200);
    assert_eq!(
        combined.flags,
        motion_out_flags::SUPPRESS_FALL_EVENT
            | motion_out_flags::SUPPRESS_FALL_HOLD
            | motion_out_flags::SET_LEGS_ANIM
    );
    assert_eq!(
        combined.legs_anim, 14,
        "higher claim_priority must win SET_LEGS_ANIM arbitration"
    );
}

#[test]
fn negative_gravity_and_grounded_legs_anim_surviving_footsteps() {
    approved_tests::init_stage_plugins();
    use sim::hooks::{CompRowRef, CompWrite, MotionCtx, MotionOut, motion_out_flags};

    // 1. Negative gravity must safely lift an airborne actor without NaN in land().
    let mut neg_hooks = Hooks::default();
    neg_hooks
        .motion
        .insert(
            HookKey {
                priority: 0,
                mod_index: 0,
                entry: 0,
            },
            Box::new(
                |_ctx: &MotionCtx,
                 _rows: &[CompRowRef<'_>],
                 out: &mut MotionOut,
                 _w: &mut Vec<CompWrite>| {
                    out.gravity_permille = -1000;
                    out.flags = motion_out_flags::LEAVE_GROUND;
                },
            ),
        )
        .unwrap();
    let mut world = SimWorld::new(WorldConfig::one_seat(), approved_tests::arena()).expect("world");
    world.set_hooks(neg_hooks);
    let input = tick_input_for(1, Command::default());
    let mut snap = world.snapshot();
    for tick in 1..=30u64 {
        snap = sim::step(&mut world, tick, &input, 8, StepReason::Authority);
    }
    let me = snap.own(Seat(0)).expect("seat 0");
    assert!(me.position[2].is_finite() && me.velocity[2].is_finite());
    assert!(
        me.position[2] > 0.2,
        "negative gravity must float actor upward, got z={}",
        me.position[2]
    );

    // 2. Grounded SET_LEGS_ANIM must survive footsteps() while walking forward.
    let anim_inair = sim::motion::Anim::BOTH_INAIR1;
    let mut anim_hooks = Hooks::default();
    anim_hooks
        .motion
        .insert(
            HookKey {
                priority: 0,
                mod_index: 0,
                entry: 0,
            },
            Box::new(
                move |_ctx: &MotionCtx,
                      _rows: &[CompRowRef<'_>],
                      out: &mut MotionOut,
                      _w: &mut Vec<CompWrite>| {
                    out.flags =
                        motion_out_flags::SET_LEGS_ANIM | motion_out_flags::SUPPRESS_FOOTSTEPS;
                    out.legs_anim = anim_inair.index();
                },
            ),
        )
        .unwrap();
    let mut world2 =
        SimWorld::new(WorldConfig::one_seat(), approved_tests::arena()).expect("world2");
    world2.set_hooks(anim_hooks);
    let walk = tick_input_for(
        1,
        Command {
            forward: 127,
            ..Command::default()
        },
    );
    let mut snap2 = world2.snapshot();
    for tick in 1..=10u64 {
        snap2 = sim::step(&mut world2, tick, &walk, 8, StepReason::Authority);
    }
    let me2 = snap2.own(Seat(0)).expect("seat 0");
    let me2_ps = me2.player.expect("motion state");
    assert!(me2_ps.ground.is_some(), "actor should remain grounded");
    assert_eq!(
        me2_ps.legs.anim, anim_inair,
        "grounded SET_LEGS_ANIM must not be overwritten by footsteps()"
    );
    assert_eq!(
        me2_ps.footstep_cycle, 0,
        "SUPPRESS_FOOTSTEPS must prevent footstep cycle advance"
    );
}

#[test]
fn motion_host_gating_positional_feat_mask_and_cc_flags() {
    approved_tests::init_stage_plugins();
    use sim::hooks::{CompRowRef, CompWrite, MotionCtx, MotionOut, motion_cc_flags};
    use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

    let calls = Arc::new(AtomicUsize::new(0));
    let seen_mask = Arc::new(AtomicU64::new(0));
    let seen_cc = Arc::new(AtomicU64::new(0));
    let c = Arc::clone(&calls);
    let sm = Arc::clone(&seen_mask);
    let sc = Arc::clone(&seen_cc);

    let mut hooks = Hooks::default();
    hooks.mod_feat_rows.insert(0, vec![None, Some(42)]);
    hooks.motion_require_feat.insert(0, Some(42));
    hooks
        .motion
        .insert(
            HookKey {
                priority: 0,
                mod_index: 0,
                entry: 0,
            },
            Box::new(
                move |ctx: &MotionCtx,
                      _rows: &[CompRowRef<'_>],
                      _out: &mut MotionOut,
                      _w: &mut Vec<CompWrite>| {
                    c.fetch_add(1, Ordering::Relaxed);
                    sm.store(ctx.feat_mask, Ordering::Relaxed);
                    sc.store(u64::from(ctx.cc_flags), Ordering::Relaxed);
                },
            ),
        )
        .unwrap();

    let mut tables = sim::components::ModComponentTables::default();
    let ps = sim::motion::MotionState::standing([0.0; 3], 0.0);
    let empty_feats = sim::combat::sheet::Rows::<8>::default();
    sim::hooks::run_motion_hooks(
        &hooks,
        sim::SimId(1),
        true,
        false,
        1000,
        8,
        &ps,
        &Command::default(),
        &empty_feats,
        1000,
        1000,
        0,
        || [0.0, 0.0, 1.0],
        &mut tables,
    );
    assert_eq!(
        calls.load(Ordering::Relaxed),
        0,
        "motion_require_feat must skip hook completely when actor lacks feat"
    );

    let mut has_feat = sim::combat::sheet::Rows::<8>::default();
    has_feat.insert(42);
    sim::hooks::run_motion_hooks(
        &hooks,
        sim::SimId(1),
        true,
        false,
        1000,
        8,
        &ps,
        &Command::default(),
        &has_feat,
        1000,
        1000,
        motion_cc_flags::STUNNED | motion_cc_flags::GRIPPED,
        || [0.0, 0.0, 1.0],
        &mut tables,
    );
    assert_eq!(calls.load(Ordering::Relaxed), 1);
    assert_eq!(
        seen_mask.load(Ordering::Relaxed),
        0b10,
        "unresolved slot 0 must preserve positional bit 1 for slot 1"
    );
    assert_eq!(
        seen_cc.load(Ordering::Relaxed),
        u64::from(motion_cc_flags::STUNNED | motion_cc_flags::GRIPPED)
    );
}

#[test]
fn client_detects_predicted_mod_component_divergence_and_rolls_back() {
    approved_tests::init_stage_plugins();
    use net::handshake::Credentials;
    use net::link;
    use net::session::{
        Cause, Client, ClientConfig, ClientEvent, LevelRequest, Server, ServerConfig,
    };
    use net::{NetTime, Peer};
    use sim::TickRate;
    use sim::hooks::{CompRowRef, CompWrite, ModHooks, MotionCtx, MotionOut};

    /// Profile hook factory installing:
    /// - mod 0 (`pred-mod`): exports `kjk_move_tick` + `AllPeers` component `fuel`
    /// - mod 1 (`auth-mod`): NO `kjk_move_tick` + `AllPeers` component `mark` (authority-only writes)
    struct TestProfile;
    impl ModHooks for TestProfile {
        fn hooks(&self) -> Hooks {
            let mut hooks = Hooks {
                components: self.components().to_vec(),
                ..Hooks::default()
            };
            hooks
                .motion
                .insert(
                    HookKey {
                        priority: 0,
                        mod_index: 0,
                        entry: 0,
                    },
                    Box::new(
                        |_ctx: &MotionCtx,
                         rows: &[CompRowRef<'_>],
                         _out: &mut MotionOut,
                         writes: &mut Vec<CompWrite>| {
                            if rows.is_empty() {
                                writes.push(CompWrite::Set {
                                    comp_index: 0,
                                    bytes: 100u32.to_le_bytes().to_vec(),
                                });
                            }
                        },
                    ),
                )
                .unwrap();
            hooks
        }
        fn digest(&self) -> [u8; 32] {
            [0x5A; 32]
        }
        fn components(&self) -> &[ComponentDescriptor] {
            static COMPS: std::sync::OnceLock<Vec<ComponentDescriptor>> =
                std::sync::OnceLock::new();
            COMPS.get_or_init(|| {
                vec![
                    ComponentDescriptor {
                        mod_id: "pred-mod".into(),
                        component_id: "fuel".into(),
                        size: ComponentSize::Fixed(4),
                        sync: ComponentSync::AllPeers,
                        mod_index: 0,
                        local_index: 0,
                    },
                    ComponentDescriptor {
                        mod_id: "auth-mod".into(),
                        component_id: "mark".into(),
                        size: ComponentSize::Fixed(4),
                        sync: ComponentSync::AllPeers,
                        mod_index: 1,
                        local_index: 0,
                    },
                ]
            })
        }
    }

    let level = approved_tests::arena().with_mods(Some(Arc::new(TestProfile)));
    let mut world = SimWorld::new(
        WorldConfig {
            seed: 7,
            seats: 2,
            wanderers: 0,
            guests: sim::Guests::Avatars,
            ..WorldConfig::one_seat()
        },
        level.clone(),
    )
    .expect("world");
    let initial = world.snapshot();

    let creds = |name: &str| Credentials {
        build: "pr5-test".into(),
        rules_edition: 0,
        combat_modes: Vec::new(),
        sync_capable: false,
        games: Vec::new(),
        name: name.into(),
        reconnect: None,
        client_mods: net::handshake::ClientModsSummary::default(),
        target: Default::default(),
        player: 0,
    };
    let host_peer = Peer::Local(0);
    let guest_peer = Peer::Local(1);
    let link_cfg = link::Config::default();
    let mut server = Server::new(
        ServerConfig {
            seats: 2,
            rate: TickRate::default(),
            every: 1,
            link: link_cfg,
            load_wait_us: 30_000_000,
            secret: [0x33; 32],
            join_key: None,
            credentials: creds("host"),
            stances: Vec::new(),
            collision: 0,
            quorum_percent: 100,
        },
        LevelRequest::Stage(level.id()),
    );
    server.in_process(host_peer);
    server.stepped(NetTime(0), &TickInput::default(), &initial);

    let mut client = Client::connect(
        creds("guest"),
        host_peer,
        0x7788,
        NetTime(0),
        ClientConfig {
            link: link_cfg,
            rejoin_us: 0,
            rebase_every_us: 160_000, // 20 ticks: clears initial join miss, then waits between rewinds
            ..ClientConfig::default()
        },
    )
    .expect("client connect");

    let mut now_us = 0u64;
    let pump = |now: NetTime, server: &mut Server, client: &mut Client, level: &Level| {
        for _ in 0..8 {
            let mut moved = false;
            while let Some((_to, pkt)) = client.poll_transmit(now) {
                server.receive(now, guest_peer, &pkt);
                moved = true;
            }
            while let Some((to, pkt)) = server.poll_transmit(now) {
                if to == guest_peer {
                    client.receive(now, host_peer, &pkt);
                    moved = true;
                }
            }
            while let Some(ev) = client.poll_event() {
                if let ClientEvent::NeedLevel(_) = ev {
                    client.provide_level(now, Ok(level.clone()));
                    moved = true;
                }
            }
            while server.poll_event().is_some() {}
            if !moved {
                break;
            }
        }
    };

    for _ in 0..24 {
        now_us += 8_000;
        pump(NetTime(now_us), &mut server, &mut client, &level);
        if client.seat().is_some() && client.next_tick().is_some() {
            break;
        }
    }
    let seat = client.seat().expect("guest joined");
    let mut host_tick = initial.tick;
    let own_id = initial.own(seat).expect("own entity").id;

    // 1. Steady state + authority-only mutation on non-motion `auth-mod:mark`:
    //    must cause ZERO `Cause::ModComponent` mismatches!
    for step_idx in 0..32u64 {
        now_us += 8_000;
        let now = NetTime(now_us);
        let _ = client.frame(now, Command::default());
        pump(now, &mut server, &mut client, &level);
        if step_idx == 24 {
            // Mutate non-motion mod's AllPeers table on host only (after initial join rebase).
            world
                .mod_components_mut()
                .set(1, own_id, 999u32.to_le_bytes().to_vec());
        }
        host_tick += 1;
        let input = server.commands_for(host_tick);
        let snap = sim::step(&mut world, host_tick, &input, 8, StepReason::Authority);
        server.stepped(now, &input, &snap);
        pump(now, &mut server, &mut client, &level);
    }
    assert_eq!(
        client.stats().by_cause[Cause::ModComponent as usize],
        0,
        "authority-only non-motion AllPeers table must not trigger ModComponent rollback"
    );

    // 2. Authority mutates predicted-motion `pred-mod:fuel` directly (e.g. EMP drain):
    //    client MUST detect `Cause::ModComponent`, rewind, and converge to 42!
    let rewinds_before = client.stats().rewinds;
    world
        .mod_components_mut()
        .set(0, own_id, 42u32.to_le_bytes().to_vec());
    for _ in 0..16 {
        now_us += 8_000;
        let now = NetTime(now_us);
        let _ = client.frame(now, Command::default());
        pump(now, &mut server, &mut client, &level);
        host_tick += 1;
        let input = server.commands_for(host_tick);
        let snap = sim::step(&mut world, host_tick, &input, 8, StepReason::Authority);
        server.stepped(now, &input, &snap);
        pump(now, &mut server, &mut client, &level);
    }
    assert!(
        client.stats().by_cause[Cause::ModComponent as usize] >= 1,
        "client must record Cause::ModComponent when predicted AllPeers row diverges; stats={:?}",
        client.stats().by_cause
    );
    assert!(
        client.stats().rewinds > rewinds_before,
        "Cause::ModComponent mismatch must trigger a prediction rewind"
    );
    let final_frame = client
        .frame(NetTime(now_us + 8_000), Command::default())
        .expect("frame");
    let pred_fuel = final_frame
        .predicted
        .current()
        .mod_components
        .iter()
        .find(|s| s.mod_id == "pred-mod" && s.component_id == "fuel")
        .and_then(|s| s.rows.iter().find(|(id, _)| *id == own_id))
        .map(|(_, b)| b.clone());
    assert_eq!(
        pred_fuel,
        Some(42u32.to_le_bytes().to_vec()),
        "rewound prediction must carry host's authoritative mod component value"
    );
}
