//! Integration and determinism verification suite for Seam C:
//! Predicted per-tick motion hooks (`kjk_move_tick`, Sim ABI v5),
//! `MotionCtx` (96 B) / `MotionOut` (48 B), `AllPeers`-only predicted writes,
//! notice drop on `StepReason::Predict`, true wire snapshot-restore +
//! corrected-input misprediction rollback replay hash parity, tri-version
//! v3/v4/v5 backwards parity, and `samples/mods/mandalorian-jetpack`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use mod_abi::view::{ViewEntity, ViewEntityExt, ViewFrameInfo, entity_flags};
use mod_abi::wasm::{ABI_VERSION, ABI_VERSION_V3, ABI_VERSION_V4, IO_BYTES};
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
    mod_feat_rows.insert(0u32, vec![JETPACK_FEAT_ROW]);

    let level = Level::arena();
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
    assert_eq!(ABI_VERSION_V3, 3);
    assert_eq!(ABI_VERSION_V4, 4);
    assert_eq!(ABI_VERSION, 5);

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
    for version in [ABI_VERSION_V3, ABI_VERSION_V4, ABI_VERSION] {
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
            SimWorld::new(WorldConfig::one_seat(), Level::arena()).expect("create world");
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
    assert_eq!(hashes[0], hashes[1], "v3 and v4 SimWorld hashes must match");
    assert_eq!(hashes[1], hashes[2], "v4 and v5 SimWorld hashes must match");

    // Verify unsupported versions (v2 / v6) are rejected at load time.
    for bad in [2u32, 6u32] {
        let val = validate(&format!("bad-v{bad}"), &synth_damage_guest(bad))
            .expect("structural validation succeeds");
        assert!(
            Guest::load_with(&host, &val, &[]).is_err(),
            "host must reject unsupported Sim ABI v{bad}"
        );
    }
}
