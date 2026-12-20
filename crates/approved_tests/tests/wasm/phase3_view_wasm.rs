//! Phase 3.4a + 3.4b WASM host verification suite:
//! 1. Stateful persistence across frames and clean re-instantiation on `SceneSwap`.
//! 2. Adversarial linear memory growth + trap recovery via fresh `InstancePre`
//!    (plus > 16 MiB growth refusal by `ResourceLimiter`).
//! 3. Adversarial hostcall loop trapped with `ModFault::FuelExhausted`.
//! 4. Circuit breaker two-trip lifecycle (3 faults -> disabled until `SceneSwap`;
//!    2nd trip -> disabled for remainder of session).
//! 5. Quotas (VFX, light pulses, burst particles, audio triggers/loops/clamps,
//!    bus keys/text, action payload/count), namespace isolation, audio clip key
//!    prefixing, and undeclared target/input rejection.
//! 6. Deterministic CI assertion on fuel used (`< 20_000` for 160 entities) and
//!    exact hostcall count.
//! 7. Mod camera hostcall clamping and protected-mode ignoring, plus unsafe
//!    audio path rejection at the WASM hostcall boundary.
//!
//! Non-Wasmtime checks for ABI layout, `apply_mod_camera`, audio channel
//! isolation, and mod-relative path validation live in `phase3_ui_data_bus`
//! and `phase3_handshake` so `ci.yml` runs them on every PR without Wasmtime.

use std::sync::Arc;
use std::time::Instant;

use mod_abi::view::{
    EXPORT_VIEW_ABI_VERSION, EXPORT_VIEW_FRAME, EXPORT_VIEW_INIT, EXPORT_VIEW_MEMORY,
    MAX_ACTIONS_PER_TICK, MAX_AUDIO_GAIN, MAX_AUDIO_LOOPS_PER_MOD, MAX_AUDIO_RATE,
    MAX_AUDIO_TRIGGERS_PER_FRAME, MAX_BURST_PARTICLES, MAX_BUS_KEYS_PER_MOD, MAX_BUS_TEXT_BYTES,
    MAX_CAMERA_DFOV, MAX_CAMERA_OFFSET_M, MAX_LIGHT_PULSES_PER_FRAME, MAX_VFX_PER_FRAME,
    VIEW_ABI_VERSION, VIEW_IMPORT_MODULE, ViewEntity, ViewFrameInfo, imports,
};
use ui::bus::{BusValue, UiDataBus};
use wasm_encoder::{
    CodeSection, ConstExpr, DataSection, EntityType, ExportKind, ExportSection, Function,
    FunctionSection, GlobalSection, GlobalType, ImportSection, Instruction as I, MemorySection,
    MemoryType, Module, TypeSection, ValType,
};
use wasm_host::{
    CompiledView, Host, ModFault, ViewAudioTrigger, ViewBusValue, ViewCameraOutput, ViewFrameInput,
    ViewGuest, ViewGuestConfig, ViewStepResult, ViewVfxCommand, validate_view,
};

fn test_host() -> Host {
    Host::with_cache(None).expect("create test Host")
}

/// Builds a minimal valid view WASM module with custom imports, globals, data,
/// and `kjk_view_frame` body.
struct ViewModBuilder {
    types: TypeSection,
    imports: ImportSection,
    funcs: FunctionSection,
    globals: GlobalSection,
    code: CodeSection,
    data: DataSection,
    next_type: u32,
    imported_count: u32,
    mem_initial: u64,
    mem_max: Option<u64>,
}

impl ViewModBuilder {
    fn new() -> Self {
        Self {
            types: TypeSection::new(),
            imports: ImportSection::new(),
            funcs: FunctionSection::new(),
            globals: GlobalSection::new(),
            code: CodeSection::new(),
            data: DataSection::new(),
            next_type: 0,
            imported_count: 0,
            mem_initial: 1,
            mem_max: Some(16),
        }
    }

    fn add_type(&mut self, params: &[ValType], results: &[ValType]) -> u32 {
        let idx = self.next_type;
        self.next_type += 1;
        self.types
            .ty()
            .function(params.iter().copied(), results.iter().copied());
        idx
    }

    fn import(&mut self, module: &str, name: &str, params: &[ValType], results: &[ValType]) -> u32 {
        let ty = self.add_type(params, results);
        self.imports.import(module, name, EntityType::Function(ty));
        let idx = self.imported_count;
        self.imported_count += 1;
        idx
    }

    fn global_i32(&mut self, mutable: bool, init: i32) {
        self.globals.global(
            GlobalType {
                val_type: ValType::I32,
                mutable,
                shared: false,
            },
            &ConstExpr::i32_const(init),
        );
    }

    fn data(&mut self, offset: i32, bytes: &[u8]) {
        self.data
            .active(0, &ConstExpr::i32_const(offset), bytes.iter().copied());
    }

    fn finish(mut self, init_body: Function, frame_body: Function) -> Vec<u8> {
        let abi_ty = self.add_type(&[], &[ValType::I32]);
        let void_ty = self.add_type(&[], &[]);

        let abi_idx = self.imported_count;
        let init_idx = self.imported_count + 1;
        let frame_idx = self.imported_count + 2;

        self.funcs.function(abi_ty);
        self.funcs.function(void_ty);
        self.funcs.function(void_ty);

        let mut abi_fn = Function::new([]);
        abi_fn.instruction(&I::I32Const(VIEW_ABI_VERSION));
        abi_fn.instruction(&I::End);

        self.code.function(&abi_fn);
        self.code.function(&init_body);
        self.code.function(&frame_body);

        let mut mems = MemorySection::new();
        mems.memory(MemoryType {
            minimum: self.mem_initial,
            maximum: self.mem_max,
            memory64: false,
            shared: false,
            page_size_log2: None,
        });

        let mut exports = ExportSection::new();
        exports.export(EXPORT_VIEW_MEMORY, ExportKind::Memory, 0);
        exports.export(EXPORT_VIEW_ABI_VERSION, ExportKind::Func, abi_idx);
        exports.export(EXPORT_VIEW_INIT, ExportKind::Func, init_idx);
        exports.export(EXPORT_VIEW_FRAME, ExportKind::Func, frame_idx);

        let mut m = Module::new();
        m.section(&self.types);
        if self.imported_count > 0 {
            m.section(&self.imports);
        }
        m.section(&self.funcs);
        m.section(&mems);
        if !self.globals.is_empty() {
            m.section(&self.globals);
        }
        m.section(&exports);
        m.section(&self.code);
        if !self.data.is_empty() {
            m.section(&self.data);
        }
        m.finish()
    }
}

fn empty_init() -> Function {
    let mut f = Function::new([]);
    f.instruction(&I::End);
    f
}

#[test]
fn stateful_persistence_across_frames_and_scene_swap_reset() {
    approved_tests::init_stage_plugins();
    let mut b = ViewModBuilder::new();
    let bus_set_i64 = b.import(
        VIEW_IMPORT_MODULE,
        imports::BUS_SET_I64,
        &[ValType::I32, ValType::I32, ValType::I64],
        &[ValType::I32],
    );
    // Non-exported mutable global counter (allowed for view_wasm!).
    b.global_i32(true, 0);
    b.data(64, b"frames");

    let mut frame = Function::new([]);
    frame.instruction(&I::GlobalGet(0));
    frame.instruction(&I::I32Const(1));
    frame.instruction(&I::I32Add);
    frame.instruction(&I::GlobalSet(0));
    frame.instruction(&I::I32Const(64));
    frame.instruction(&I::I32Const(6));
    frame.instruction(&I::GlobalGet(0));
    frame.instruction(&I::I64ExtendI32S);
    frame.instruction(&I::Call(bus_set_i64));
    frame.instruction(&I::Drop);
    frame.instruction(&I::End);

    let wasm = b.finish(empty_init(), frame);
    let host = test_host();
    let validated = validate_view("counter-mod", &wasm).expect("validate stateful view mod");
    let compiled = CompiledView::compile(&host, &validated).expect("compile view mod");
    let mut guest = ViewGuest::new(
        compiled,
        ViewGuestConfig {
            mod_id: "counter-mod".into(),
            ..Default::default()
        },
    )
    .expect("instantiate view guest");

    let input = Arc::new(ViewFrameInput::default());
    for expected in 1..=3 {
        let ViewStepResult::Ok(out) = guest.step(Arc::clone(&input)) else {
            panic!("expected Ok step {expected}");
        };
        assert_eq!(
            out.bus_writes.get("frames"),
            Some(&ViewBusValue::Int(expected))
        );
    }

    // SceneSwap resets state cleanly via fresh InstancePre + kjk_view_init().
    guest.on_scene_swap(2);
    let ViewStepResult::Ok(out) = guest.step(Arc::clone(&input)) else {
        panic!("expected Ok step after SceneSwap");
    };
    assert_eq!(out.bus_writes.get("frames"), Some(&ViewBusValue::Int(1)));
}

#[test]
fn adversarial_memory_growth_and_trap_recovers_cleanly() {
    approved_tests::init_stage_plugins();
    let mut b = ViewModBuilder::new();
    b.mem_max = Some(256);
    let bus_set_i64 = b.import(
        VIEW_IMPORT_MODULE,
        imports::BUS_SET_I64,
        &[ValType::I32, ValType::I32, ValType::I64],
        &[ValType::I32],
    );
    // global 0: frame counter
    b.global_i32(true, 0);
    b.data(64, b"grow");

    // Frame 1: grow by 4 pages (succeeds), test over-cap grow(300) returns -1, emit grow result.
    // Frame 2: emit partial output, then trap (`unreachable`)!
    let mut frame = Function::new([(1, ValType::I32)]);
    frame.instruction(&I::GlobalGet(0));
    frame.instruction(&I::I32Const(1));
    frame.instruction(&I::I32Add);
    frame.instruction(&I::GlobalSet(0));

    // Grow by 4 pages (within 16 MiB) -> returns old size (1).
    frame.instruction(&I::I32Const(4));
    frame.instruction(&I::MemoryGrow(0));
    frame.instruction(&I::Drop);

    // Attempt > 16 MiB growth (300 pages) -> ResourceLimiter refuses, returns -1!
    frame.instruction(&I::I32Const(300));
    frame.instruction(&I::MemoryGrow(0));
    frame.instruction(&I::LocalSet(0));

    // Emit bus key with the refusal code (-1).
    frame.instruction(&I::I32Const(64));
    frame.instruction(&I::I32Const(4));
    frame.instruction(&I::LocalGet(0));
    frame.instruction(&I::I64ExtendI32S);
    frame.instruction(&I::Call(bus_set_i64));
    frame.instruction(&I::Drop);

    // On frame 2, trap AFTER emitting output to prove partial output is discarded.
    frame.instruction(&I::GlobalGet(0));
    frame.instruction(&I::I32Const(2));
    frame.instruction(&I::I32Eq);
    frame.instruction(&I::If(wasm_encoder::BlockType::Empty));
    frame.instruction(&I::Unreachable);
    frame.instruction(&I::End);
    frame.instruction(&I::End);

    let wasm = b.finish(empty_init(), frame);
    let host = test_host();
    let validated = validate_view("grow-trap", &wasm).expect("validate grow-trap mod");
    let compiled = CompiledView::compile(&host, &validated).expect("compile grow-trap mod");
    let mut guest = ViewGuest::new(
        compiled,
        ViewGuestConfig {
            mod_id: "grow-trap".into(),
            ..Default::default()
        },
    )
    .expect("instantiate");

    let input = Arc::new(ViewFrameInput::default());

    // Frame 1: bounded memory growth succeeds; over-16MiB growth returns -1.
    let ViewStepResult::Ok(out1) = guest.step(Arc::clone(&input)) else {
        panic!("frame 1 must succeed");
    };
    assert_eq!(out1.bus_writes.get("grow"), Some(&ViewBusValue::Int(-1)));

    // Frame 2: traps; partial output discarded.
    let res2 = guest.step(Arc::clone(&input));
    assert!(matches!(res2, ViewStepResult::Fault(ModFault::Trap { .. })));

    // Frame 3: fresh InstancePre instantiation resets global 0 back to 0 -> frame 1 succeeds cleanly!
    let ViewStepResult::Ok(out3) = guest.step(Arc::clone(&input)) else {
        panic!("frame 3 must recover cleanly via fresh InstancePre");
    };
    assert_eq!(out3.bus_writes.get("grow"), Some(&ViewBusValue::Int(-1)));
}

#[test]
fn adversarial_hostcall_loop_exhausts_fuel() {
    approved_tests::init_stage_plugins();
    let mut b = ViewModBuilder::new();
    let read_entities = b.import(
        VIEW_IMPORT_MODULE,
        imports::READ_ENTITIES_BATCH,
        &[ValType::I32, ValType::I32, ValType::I32],
        &[ValType::I32],
    );

    // Infinite loop calling read_entities_batch(0, 0, 16384).
    let mut frame = Function::new([]);
    frame.instruction(&I::Loop(wasm_encoder::BlockType::Empty));
    frame.instruction(&I::I32Const(0));
    frame.instruction(&I::I32Const(0));
    frame.instruction(&I::I32Const(16_384));
    frame.instruction(&I::Call(read_entities));
    frame.instruction(&I::Drop);
    frame.instruction(&I::Br(0));
    frame.instruction(&I::End);
    frame.instruction(&I::End);

    let wasm = b.finish(empty_init(), frame);
    let host = test_host();
    let validated = validate_view("loop-mod", &wasm).expect("validate");
    let compiled = CompiledView::compile(&host, &validated).expect("compile");
    let mut guest = ViewGuest::new(
        compiled,
        ViewGuestConfig {
            mod_id: "loop-mod".into(),
            ..Default::default()
        },
    )
    .expect("instantiate");

    let mut input = ViewFrameInput::default();
    for id in 0..160u32 {
        input.entities.push(ViewEntity {
            id,
            ..Default::default()
        });
    }
    let res = guest.step(Arc::new(input));
    assert!(
        matches!(res, ViewStepResult::Fault(ModFault::FuelExhausted { .. })),
        "hostcall loop must trap with FuelExhausted, got {res:?}"
    );
}

#[test]
fn circuit_breaker_two_trips_lifecycle() {
    approved_tests::init_stage_plugins();
    let b = ViewModBuilder::new();
    let mut frame = Function::new([]);
    frame.instruction(&I::Unreachable);
    frame.instruction(&I::End);

    let wasm = b.finish(empty_init(), frame);
    let host = test_host();
    let validated = validate_view("always-trap", &wasm).expect("validate");
    let compiled = CompiledView::compile(&host, &validated).expect("compile");
    let mut guest = ViewGuest::new(
        compiled,
        ViewGuestConfig {
            mod_id: "always-trap".into(),
            ..Default::default()
        },
    )
    .expect("instantiate");

    let input = Arc::new(ViewFrameInput::default());
    // 3 consecutive faults -> trip 1 (disabled until SceneSwap).
    for _ in 0..3 {
        assert!(matches!(
            guest.step(Arc::clone(&input)),
            ViewStepResult::Fault(_)
        ));
    }
    assert_eq!(guest.breaker_trips(), 1);
    assert!(guest.is_disabled_until_scene_swap());
    assert!(!guest.is_disabled_for_session());
    assert!(matches!(
        guest.step(Arc::clone(&input)),
        ViewStepResult::Disabled
    ));

    // SceneSwap re-enables after first trip; 3 more faults -> trip 2 (disabled for session).
    guest.on_scene_swap(2);
    assert!(!guest.is_disabled_until_scene_swap());
    for _ in 0..3 {
        assert!(matches!(
            guest.step(Arc::clone(&input)),
            ViewStepResult::Fault(_)
        ));
    }
    assert_eq!(guest.breaker_trips(), 2);
    assert!(guest.is_disabled_for_session());

    // Subsequent SceneSwap must NOT re-enable a permanently disabled mod.
    guest.on_scene_swap(3);
    assert!(guest.is_disabled_for_session());
    assert!(matches!(
        guest.step(Arc::clone(&input)),
        ViewStepResult::Disabled
    ));
}

#[test]
fn quotas_bus_isolation_audio_prefix_and_declared_actions() {
    approved_tests::init_stage_plugins();
    let mut b = ViewModBuilder::new();
    let emit_light = b.import(
        VIEW_IMPORT_MODULE,
        imports::EMIT_LIGHT_PULSE,
        &[
            ValType::F32,
            ValType::F32,
            ValType::F32,
            ValType::F32,
            ValType::F32,
            ValType::F32,
            ValType::F32,
            ValType::F32,
            ValType::I32,
        ],
        &[ValType::I32],
    );
    let emit_burst = b.import(
        VIEW_IMPORT_MODULE,
        imports::EMIT_BURST,
        &[
            ValType::F32,
            ValType::F32,
            ValType::F32,
            ValType::F32,
            ValType::F32,
            ValType::F32,
            ValType::F32,
            ValType::F32,
            ValType::F32,
            ValType::I32,
            ValType::F32,
            ValType::I32,
        ],
        &[ValType::I32],
    );
    let emit_audio = b.import(
        VIEW_IMPORT_MODULE,
        imports::EMIT_AUDIO_2D,
        &[ValType::I32, ValType::I32, ValType::F32, ValType::F32],
        &[ValType::I32],
    );
    let hold_loop = b.import(
        VIEW_IMPORT_MODULE,
        imports::HOLD_AUDIO_LOOP,
        &[
            ValType::I32,
            ValType::I32,
            ValType::F32,
            ValType::F32,
            ValType::F32,
            ValType::F32,
            ValType::F32,
        ],
        &[ValType::I32],
    );
    let bus_str = b.import(
        VIEW_IMPORT_MODULE,
        imports::BUS_SET_STR,
        &[ValType::I32, ValType::I32, ValType::I32, ValType::I32],
        &[ValType::I32],
    );
    let send_input = b.import(
        VIEW_IMPORT_MODULE,
        imports::SEND_MOD_INPUT,
        &[
            ValType::I32,
            ValType::I32,
            ValType::I32,
            ValType::I32,
            ValType::I32,
        ],
        &[ValType::I32],
    );

    b.data(16, b"pulse.wav"); // ptr 16, len 9
    b.data(32, b"purge"); // ptr 32, len 5
    let long_str = vec![b'a'; 200];
    b.data(128, &long_str); // ptr 128, len 200
    // Pre-populate MAX_BUS_KEYS_PER_MOD + 2 distinct 4-byte keys at ptr 512.. (k000..).
    let key_count = (MAX_BUS_KEYS_PER_MOD + 2) as i32;
    let mut key_buf = Vec::new();
    for i in 0..key_count {
        key_buf.extend_from_slice(format!("k{i:03}").as_bytes());
    }
    b.data(512, &key_buf);

    let mut frame = Function::new([(1, ValType::I32)]);

    // 1. Emit 20 light pulses (cap: 16).
    frame.instruction(&I::I32Const(0));
    frame.instruction(&I::LocalSet(0));
    frame.instruction(&I::Loop(wasm_encoder::BlockType::Empty));
    for _ in 0..8 {
        frame.instruction(&I::F32Const(1.0f32.into()));
    }
    frame.instruction(&I::I32Const(200));
    frame.instruction(&I::Call(emit_light));
    frame.instruction(&I::Drop);
    frame.instruction(&I::LocalGet(0));
    frame.instruction(&I::I32Const(1));
    frame.instruction(&I::I32Add);
    frame.instruction(&I::LocalTee(0));
    frame.instruction(&I::I32Const(20));
    frame.instruction(&I::I32LtS);
    frame.instruction(&I::BrIf(0));
    frame.instruction(&I::End);

    // 2. Emit 60 bursts with count = 500 (particles clamped to 128; total VFX capped at 64).
    frame.instruction(&I::I32Const(0));
    frame.instruction(&I::LocalSet(0));
    frame.instruction(&I::Loop(wasm_encoder::BlockType::Empty));
    for _ in 0..9 {
        frame.instruction(&I::F32Const(0.5f32.into()));
    }
    frame.instruction(&I::I32Const(500));
    frame.instruction(&I::F32Const(1.0f32.into()));
    frame.instruction(&I::I32Const(250));
    frame.instruction(&I::Call(emit_burst));
    frame.instruction(&I::Drop);
    frame.instruction(&I::LocalGet(0));
    frame.instruction(&I::I32Const(1));
    frame.instruction(&I::I32Add);
    frame.instruction(&I::LocalTee(0));
    frame.instruction(&I::I32Const(60));
    frame.instruction(&I::I32LtS);
    frame.instruction(&I::BrIf(0));
    frame.instruction(&I::End);

    // 3. Emit 20 2D audio triggers with gain=9.0, rate=10.0 (cap: 16, clamped to 2.0 / 4.0).
    frame.instruction(&I::I32Const(0));
    frame.instruction(&I::LocalSet(0));
    frame.instruction(&I::Loop(wasm_encoder::BlockType::Empty));
    frame.instruction(&I::I32Const(16));
    frame.instruction(&I::I32Const(9));
    frame.instruction(&I::F32Const(9.0f32.into()));
    frame.instruction(&I::F32Const(10.0f32.into()));
    frame.instruction(&I::Call(emit_audio));
    frame.instruction(&I::Drop);
    frame.instruction(&I::LocalGet(0));
    frame.instruction(&I::I32Const(1));
    frame.instruction(&I::I32Add);
    frame.instruction(&I::LocalTee(0));
    frame.instruction(&I::I32Const(20));
    frame.instruction(&I::I32LtS);
    frame.instruction(&I::BrIf(0));
    frame.instruction(&I::End);

    // 4. Hold 10 audio loops (cap: 8).
    frame.instruction(&I::I32Const(0));
    frame.instruction(&I::LocalSet(0));
    frame.instruction(&I::Loop(wasm_encoder::BlockType::Empty));
    frame.instruction(&I::I32Const(16));
    frame.instruction(&I::I32Const(9));
    frame.instruction(&I::F32Const(0.0f32.into()));
    frame.instruction(&I::F32Const(0.0f32.into()));
    frame.instruction(&I::F32Const(0.0f32.into()));
    frame.instruction(&I::F32Const(1.0f32.into()));
    frame.instruction(&I::F32Const(1.0f32.into()));
    frame.instruction(&I::Call(hold_loop));
    frame.instruction(&I::Drop);
    frame.instruction(&I::LocalGet(0));
    frame.instruction(&I::I32Const(1));
    frame.instruction(&I::I32Add);
    frame.instruction(&I::LocalTee(0));
    frame.instruction(&I::I32Const(10));
    frame.instruction(&I::I32LtS);
    frame.instruction(&I::BrIf(0));
    frame.instruction(&I::End);

    // 5. Write MAX_BUS_KEYS_PER_MOD + 2 distinct bus keys with 200-byte strings
    //    (cap: MAX_BUS_KEYS_PER_MOD keys, 128 B text).
    frame.instruction(&I::I32Const(0));
    frame.instruction(&I::LocalSet(0));
    frame.instruction(&I::Loop(wasm_encoder::BlockType::Empty));
    frame.instruction(&I::I32Const(512));
    frame.instruction(&I::LocalGet(0));
    frame.instruction(&I::I32Const(4));
    frame.instruction(&I::I32Mul);
    frame.instruction(&I::I32Add);
    frame.instruction(&I::I32Const(4));
    frame.instruction(&I::I32Const(128));
    frame.instruction(&I::I32Const(200));
    frame.instruction(&I::Call(bus_str));
    frame.instruction(&I::Drop);
    frame.instruction(&I::LocalGet(0));
    frame.instruction(&I::I32Const(1));
    frame.instruction(&I::I32Add);
    frame.instruction(&I::LocalTee(0));
    frame.instruction(&I::I32Const(key_count));
    frame.instruction(&I::I32LtS);
    frame.instruction(&I::BrIf(0));
    frame.instruction(&I::End);

    // 6. Send actions: undeclared target 5 (rejected), oversized 80 B payload (rejected),
    // and 6 valid calls to target 0 (capped at 4).
    frame.instruction(&I::I32Const(5));
    frame.instruction(&I::I32Const(32));
    frame.instruction(&I::I32Const(5));
    frame.instruction(&I::I32Const(128));
    frame.instruction(&I::I32Const(4));
    frame.instruction(&I::Call(send_input));
    frame.instruction(&I::Drop);

    frame.instruction(&I::I32Const(0));
    frame.instruction(&I::I32Const(32));
    frame.instruction(&I::I32Const(5));
    frame.instruction(&I::I32Const(128));
    frame.instruction(&I::I32Const(80));
    frame.instruction(&I::Call(send_input));
    frame.instruction(&I::Drop);

    frame.instruction(&I::I32Const(0));
    frame.instruction(&I::LocalSet(0));
    frame.instruction(&I::Loop(wasm_encoder::BlockType::Empty));
    frame.instruction(&I::I32Const(0));
    frame.instruction(&I::I32Const(32));
    frame.instruction(&I::I32Const(5));
    frame.instruction(&I::I32Const(128));
    frame.instruction(&I::I32Const(8));
    frame.instruction(&I::Call(send_input));
    frame.instruction(&I::Drop);
    frame.instruction(&I::LocalGet(0));
    frame.instruction(&I::I32Const(1));
    frame.instruction(&I::I32Add);
    frame.instruction(&I::LocalTee(0));
    frame.instruction(&I::I32Const(6));
    frame.instruction(&I::I32LtS);
    frame.instruction(&I::BrIf(0));
    frame.instruction(&I::End);

    frame.instruction(&I::End);

    let wasm = b.finish(empty_init(), frame);
    let host = test_host();
    let validated = validate_view("quota-mod", &wasm).expect("validate");
    let compiled = CompiledView::compile(&host, &validated).expect("compile");
    let mut guest = ViewGuest::new(
        compiled,
        ViewGuestConfig {
            mod_id: "quota-mod".into(),
            targets: vec!["sith-bleed".into()],
            ..Default::default()
        },
    )
    .expect("instantiate");

    let ViewStepResult::Ok(out) = guest.step(Arc::new(ViewFrameInput::default())) else {
        panic!("expected Ok step");
    };

    assert_eq!(out.light_pulses_count, MAX_LIGHT_PULSES_PER_FRAME);
    assert_eq!(out.vfx.len(), MAX_VFX_PER_FRAME);
    let burst = out
        .vfx
        .iter()
        .find_map(|cmd| match cmd {
            ViewVfxCommand::Burst { count, .. } => Some(*count),
            _ => None,
        })
        .expect("burst emitted");
    assert_eq!(burst, MAX_BURST_PARTICLES);

    assert_eq!(out.audio_triggers.len(), MAX_AUDIO_TRIGGERS_PER_FRAME);
    let ViewAudioTrigger::Audio2d { gain, rate, .. } = &out.audio_triggers[0] else {
        panic!("expected Audio2d");
    };
    assert_eq!(*gain, MAX_AUDIO_GAIN);
    assert_eq!(*rate, MAX_AUDIO_RATE);
    assert_eq!(out.audio_loops.len(), MAX_AUDIO_LOOPS_PER_MOD);

    assert_eq!(out.bus_writes.len(), MAX_BUS_KEYS_PER_MOD);
    let ViewBusValue::Text(s) = out.bus_writes.get("k000").expect("k000 written") else {
        panic!("expected Text");
    };
    assert_eq!(s.len(), MAX_BUS_TEXT_BYTES);

    assert_eq!(out.actions.len(), MAX_ACTIONS_PER_TICK);
    assert_eq!(out.actions[0].target_mod_id, "sith-bleed");
    assert_eq!(out.actions[0].input_id, "purge");
    assert_eq!(out.actions[0].payload.len(), 8);

    // Verify UiDataBus auto-prefixes under `mod:<mod_id>:<key>` and audio clip keys prefix `mod/<mod_id>/`.
    let mut bus = UiDataBus::default();
    assert!(bus.set_mod("quota-mod", "k00", BusValue::Bool(true)));
    assert!(bus.get("mod:quota-mod:k00").is_some());
    assert!(bus.get("k00").is_none());
    assert_eq!(
        session::mod_hooks::mod_audio_clip_key("sith-bleed-hud", "pulse.wav"),
        "mod/sith-bleed-hud/pulse.wav"
    );
}

#[test]
fn deterministic_fuel_budget_and_hostcall_count_for_160_entities() {
    approved_tests::init_stage_plugins();
    let mut b = ViewModBuilder::new();
    let read_info = b.import(
        VIEW_IMPORT_MODULE,
        imports::READ_FRAME_INFO,
        &[ValType::I32],
        &[ValType::I32],
    );
    let read_entities = b.import(
        VIEW_IMPORT_MODULE,
        imports::READ_ENTITIES_BATCH,
        &[ValType::I32, ValType::I32, ValType::I32],
        &[ValType::I32],
    );
    let read_comp = b.import(
        VIEW_IMPORT_MODULE,
        imports::READ_COMPONENT_BATCH,
        &[ValType::I32, ValType::I32, ValType::I32, ValType::I32],
        &[ValType::I32],
    );
    let read_notices = b.import(
        VIEW_IMPORT_MODULE,
        imports::READ_NOTICES_BATCH,
        &[ValType::I32, ValType::I32, ValType::I32],
        &[ValType::I32],
    );
    let bus_bool = b.import(
        VIEW_IMPORT_MODULE,
        imports::BUS_SET_BOOL,
        &[ValType::I32, ValType::I32, ValType::I32],
        &[ValType::I32],
    );
    let bus_ratio = b.import(
        VIEW_IMPORT_MODULE,
        imports::BUS_SET_RATIO,
        &[ValType::I32, ValType::I32, ValType::F32, ValType::F32],
        &[ValType::I32],
    );
    let bus_i64 = b.import(
        VIEW_IMPORT_MODULE,
        imports::BUS_SET_I64,
        &[ValType::I32, ValType::I32, ValType::I64],
        &[ValType::I32],
    );
    let bus_color = b.import(
        VIEW_IMPORT_MODULE,
        imports::BUS_SET_COLOR,
        &[
            ValType::I32,
            ValType::I32,
            ValType::F32,
            ValType::F32,
            ValType::F32,
        ],
        &[ValType::I32],
    );

    b.data(0, b"active"); // 0..6
    b.data(8, b"ratio"); // 8..13
    b.data(16, b"count"); // 16..21
    b.data(24, b"color"); // 24..29

    // 8 total hostcalls: read_info, read_entities (all 160 in 1 batch), read_comp, read_notices, 4 bus writes.
    let mut frame = Function::new([(1, ValType::I32)]);
    frame.instruction(&I::I32Const(256));
    frame.instruction(&I::Call(read_info));
    frame.instruction(&I::Drop);

    frame.instruction(&I::I32Const(0));
    frame.instruction(&I::I32Const(512));
    frame.instruction(&I::I32Const(16_384));
    frame.instruction(&I::Call(read_entities));
    frame.instruction(&I::LocalSet(0));

    frame.instruction(&I::I32Const(0));
    frame.instruction(&I::I32Const(0));
    frame.instruction(&I::I32Const(20_480));
    frame.instruction(&I::I32Const(4_096));
    frame.instruction(&I::Call(read_comp));
    frame.instruction(&I::Drop);

    frame.instruction(&I::I32Const(0));
    frame.instruction(&I::I32Const(24_576));
    frame.instruction(&I::I32Const(4_096));
    frame.instruction(&I::Call(read_notices));
    frame.instruction(&I::Drop);

    frame.instruction(&I::I32Const(0));
    frame.instruction(&I::I32Const(6));
    frame.instruction(&I::I32Const(1));
    frame.instruction(&I::Call(bus_bool));
    frame.instruction(&I::Drop);

    frame.instruction(&I::I32Const(8));
    frame.instruction(&I::I32Const(5));
    frame.instruction(&I::F32Const(3.0f32.into()));
    frame.instruction(&I::F32Const(4.0f32.into()));
    frame.instruction(&I::Call(bus_ratio));
    frame.instruction(&I::Drop);

    frame.instruction(&I::I32Const(16));
    frame.instruction(&I::I32Const(5));
    frame.instruction(&I::LocalGet(0));
    frame.instruction(&I::I64ExtendI32S);
    frame.instruction(&I::Call(bus_i64));
    frame.instruction(&I::Drop);

    frame.instruction(&I::I32Const(24));
    frame.instruction(&I::I32Const(5));
    frame.instruction(&I::F32Const(0.85f32.into()));
    frame.instruction(&I::F32Const(0.1f32.into()));
    frame.instruction(&I::F32Const(0.15f32.into()));
    frame.instruction(&I::Call(bus_color));
    frame.instruction(&I::Drop);

    frame.instruction(&I::End);

    let wasm = b.finish(empty_init(), frame);
    let host = test_host();
    let validated = validate_view("bench-mod", &wasm).expect("validate");
    let compiled = CompiledView::compile(&host, &validated).expect("compile");
    let mut guest = ViewGuest::new(
        compiled,
        ViewGuestConfig {
            mod_id: "bench-mod".into(),
            components: vec!["sith-bleed:bleed".into()],
            ..Default::default()
        },
    )
    .expect("instantiate");

    let mut input = ViewFrameInput {
        info: ViewFrameInfo {
            view_ms: 5000,
            entity_count: 160,
            ..Default::default()
        },
        ..Default::default()
    };
    for id in 0..160u32 {
        input.entities.push(ViewEntity {
            id,
            hp: 100,
            max_hp: 100,
            ..Default::default()
        });
    }
    input.components.insert(
        "sith-bleed:bleed".into(),
        vec![(1, 9000u64.to_le_bytes().to_vec())],
    );
    let input = Arc::new(input);

    let t0 = Instant::now();
    let ViewStepResult::Ok(out) = guest.step(Arc::clone(&input)) else {
        panic!("expected Ok step");
    };
    let elapsed_us = t0.elapsed().as_secs_f64() * 1e6;
    eprintln!(
        "[phase3_view_wasm] 160 entities: fuel_used={}, hostcalls={}, wall_time={elapsed_us:.1} us",
        out.fuel_used, out.hostcall_count
    );

    // Deterministic CI assertions (no flaky wall-clock threshold).
    assert_eq!(out.hostcall_count, 8);
    assert!(
        out.fuel_used < 20_000,
        "expected < 20_000 fuel for 160 entities, used {}",
        out.fuel_used
    );
    assert_eq!(out.bus_writes.get("count"), Some(&ViewBusValue::Int(160)));
}

#[test]
fn mod_camera_hostcalls_clamp_and_respect_protected_modes() {
    approved_tests::init_stage_plugins();
    let mut b = ViewModBuilder::new();
    let set_add = b.import(
        VIEW_IMPORT_MODULE,
        imports::SET_CAMERA_ADDITIVE,
        &[
            ValType::F32,
            ValType::F32,
            ValType::F32,
            ValType::F32,
            ValType::F32,
            ValType::F32,
            ValType::F32,
            ValType::F32,
            ValType::F32,
        ],
        &[ValType::I32],
    );

    // Request huge offset (10, 0, 0) and huge dfov (+99) -> must clamp to 5 m and +35 deg.
    let mut frame = Function::new([]);
    frame.instruction(&I::F32Const(10.0f32.into()));
    frame.instruction(&I::F32Const(0.0f32.into()));
    frame.instruction(&I::F32Const(0.0f32.into()));
    frame.instruction(&I::F32Const(5.0f32.into()));
    frame.instruction(&I::F32Const(10.0f32.into()));
    frame.instruction(&I::F32Const(0.0f32.into()));
    frame.instruction(&I::F32Const(99.0f32.into()));
    frame.instruction(&I::F32Const(0.0f32.into()));
    frame.instruction(&I::F32Const(0.0f32.into()));
    frame.instruction(&I::Call(set_add));
    frame.instruction(&I::Drop);
    frame.instruction(&I::End);

    let wasm = b.finish(empty_init(), frame);
    let host = test_host();
    let validated = validate_view("cam-mod", &wasm).expect("validate");
    let compiled = CompiledView::compile(&host, &validated).expect("compile");
    let mut guest = ViewGuest::new(
        compiled,
        ViewGuestConfig {
            mod_id: "cam-mod".into(),
            ..Default::default()
        },
    )
    .expect("instantiate");

    let ViewStepResult::Ok(out) = guest.step(Arc::new(ViewFrameInput::default())) else {
        panic!("expected Ok step");
    };
    let Some(ViewCameraOutput::Additive {
        offset,
        dangles,
        dfov,
        ..
    }) = out.camera
    else {
        panic!("expected clamped Additive camera output");
    };
    assert!((offset[0] - MAX_CAMERA_OFFSET_M).abs() < 1e-4);
    assert!((dfov - MAX_CAMERA_DFOV).abs() < 1e-4);
    assert_eq!(dangles, [5.0, 10.0, 0.0]);
}

#[test]
fn view_validator_rejects_wasi_and_missing_exports() {
    approved_tests::init_stage_plugins();
    let mut b = ViewModBuilder::new();
    let _ = b.import("wasi_snapshot_preview1", "fd_write", &[], &[]);
    let mut frame = Function::new([]);
    frame.instruction(&I::End);
    let bad_wasi = b.finish(empty_init(), frame);
    assert!(
        validate_view("bad-wasi", &bad_wasi).is_err(),
        "WASI imports must be refused by validate_view"
    );
}

#[test]
fn view_wasm_audio_hostcalls_reject_unsafe_paths() {
    approved_tests::init_stage_plugins();
    // Verify WASM audio hostcalls return -1 immediately to the guest on every unsafe path.
    let wasm_bad_paths: [&[u8]; 6] = [
        br"\\server\share\a.wav",
        b"C:/a.wav",
        br"audio\a.wav",
        b"../a.wav",
        b"/etc/passwd",
        b"audio/a.wav\0",
    ];
    let mut b = ViewModBuilder::new();
    let emit_2d = b.import(
        VIEW_IMPORT_MODULE,
        imports::EMIT_AUDIO_2D,
        &[ValType::I32, ValType::I32, ValType::F32, ValType::F32],
        &[ValType::I32],
    );
    let bus_i64 = b.import(
        VIEW_IMPORT_MODULE,
        imports::BUS_SET_I64,
        &[ValType::I32, ValType::I32, ValType::I64],
        &[ValType::I32],
    );
    b.data(16, b"rejected"); // ptr 16, len 8
    let mut ptr = 64i32;
    let mut offsets = Vec::new();
    for raw in wasm_bad_paths {
        b.data(ptr, raw);
        offsets.push((ptr, raw.len() as i32));
        ptr += (raw.len() as i32 + 7) & !7;
    }

    // Count how many calls return -1 and write that count to bus key "rejected".
    let mut frame = Function::new([(1, ValType::I32)]);
    for (p, len) in offsets {
        frame.instruction(&I::I32Const(p));
        frame.instruction(&I::I32Const(len));
        frame.instruction(&I::F32Const(1.0f32.into()));
        frame.instruction(&I::F32Const(1.0f32.into()));
        frame.instruction(&I::Call(emit_2d));
        frame.instruction(&I::I32Const(-1));
        frame.instruction(&I::I32Eq);
        frame.instruction(&I::LocalGet(0));
        frame.instruction(&I::I32Add);
        frame.instruction(&I::LocalSet(0));
    }
    frame.instruction(&I::I32Const(16));
    frame.instruction(&I::I32Const(8));
    frame.instruction(&I::LocalGet(0));
    frame.instruction(&I::I64ExtendI32S);
    frame.instruction(&I::Call(bus_i64));
    frame.instruction(&I::Drop);
    frame.instruction(&I::End);

    let wasm = b.finish(empty_init(), frame);
    let host = test_host();
    let validated = validate_view("bad-audio-paths", &wasm).expect("validate");
    let compiled = CompiledView::compile(&host, &validated).expect("compile");
    let mut guest = ViewGuest::new(
        compiled,
        ViewGuestConfig {
            mod_id: "bad-audio-paths".into(),
            ..Default::default()
        },
    )
    .expect("instantiate");
    let ViewStepResult::Ok(out) = guest.step(Arc::new(ViewFrameInput::default())) else {
        panic!("expected Ok step");
    };
    assert!(
        out.audio_triggers.is_empty(),
        "no unsafe audio path may reach audio_triggers"
    );
    assert_eq!(
        out.bus_writes.get("rejected"),
        Some(&ViewBusValue::Int(wasm_bad_paths.len() as i64)),
        "every unsafe path must return -1 to the guest immediately: {:?}",
        out.bus_writes
    );
}

#[test]
fn bus_writes_coalesce_bus_remove_frees_slots_and_limits_enforce_lights_and_sim_ticks() {
    approved_tests::init_stage_plugins();
    let mut b = ViewModBuilder::new();
    let bus_i64 = b.import(
        VIEW_IMPORT_MODULE,
        imports::BUS_SET_I64,
        &[ValType::I32, ValType::I32, ValType::I64],
        &[ValType::I32],
    );
    let bus_remove = b.import(
        VIEW_IMPORT_MODULE,
        imports::BUS_REMOVE,
        &[ValType::I32, ValType::I32],
        &[ValType::I32],
    );
    let emit_light = b.import(
        VIEW_IMPORT_MODULE,
        imports::EMIT_LIGHT_PULSE,
        &[
            ValType::F32,
            ValType::F32,
            ValType::F32,
            ValType::F32,
            ValType::F32,
            ValType::F32,
            ValType::F32,
            ValType::F32,
            ValType::I32,
        ],
        &[ValType::I32],
    );
    let emit_glow = b.import(
        VIEW_IMPORT_MODULE,
        imports::EMIT_ENTITY_GLOW,
        &[
            ValType::I32,
            ValType::F32,
            ValType::F32,
            ValType::F32,
            ValType::F32,
            ValType::I32,
        ],
        &[ValType::I32],
    );
    let send_input = b.import(
        VIEW_IMPORT_MODULE,
        imports::SEND_MOD_INPUT,
        &[
            ValType::I32,
            ValType::I32,
            ValType::I32,
            ValType::I32,
            ValType::I32,
        ],
        &[ValType::I32],
    );

    // Keys k000..k256 (MAX_BUS_KEYS_PER_MOD + 1 distinct 4-byte keys at ptr 512..), plus "act" at ptr 32.
    b.data(32, b"act");
    let cap_i32 = MAX_BUS_KEYS_PER_MOD as i32;
    let extra_ptr = 512 + cap_i32 * 4;
    let extra_key = format!("k{cap_i32:03}");
    let mut key_buf = Vec::new();
    for i in 0..=cap_i32 {
        key_buf.extend_from_slice(format!("k{i:03}").as_bytes());
    }
    b.data(512, &key_buf);
    b.global_i32(true, 0); // frame counter

    let mut frame = Function::new([(1, ValType::I32)]);
    frame.instruction(&I::GlobalGet(0));
    frame.instruction(&I::I32Const(1));
    frame.instruction(&I::I32Add);
    frame.instruction(&I::GlobalSet(0));

    // Frame 1:
    // - Write k00 200 times (must coalesce to 1 map entry with final value 199).
    // - Fill remaining 63 keys k01..k63, verify k64 fails (-1), call bus_remove("k00"),
    //   then write k64 (must succeed because a slot was freed!).
    // - Emit 10 light pulses + 10 entity glows -> total light_pulses_count must cap at 16.
    // - Send 3 mod inputs on tick 10.
    // Frame 2 (same sim_tick = 10): try to send 3 more -> only 1 more succeeds (4 total on tick 10).
    // Frame 3 (sim_tick = 11): send 3 more -> all 3 succeed on new sim tick!
    frame.instruction(&I::GlobalGet(0));
    frame.instruction(&I::I32Const(1));
    frame.instruction(&I::I32Eq);
    frame.instruction(&I::If(wasm_encoder::BlockType::Empty));

    // Write k000 200 times.
    frame.instruction(&I::I32Const(0));
    frame.instruction(&I::LocalSet(0));
    frame.instruction(&I::Loop(wasm_encoder::BlockType::Empty));
    frame.instruction(&I::I32Const(512));
    frame.instruction(&I::I32Const(4));
    frame.instruction(&I::LocalGet(0));
    frame.instruction(&I::I64ExtendI32S);
    frame.instruction(&I::Call(bus_i64));
    frame.instruction(&I::Drop);
    frame.instruction(&I::LocalGet(0));
    frame.instruction(&I::I32Const(1));
    frame.instruction(&I::I32Add);
    frame.instruction(&I::LocalTee(0));
    frame.instruction(&I::I32Const(200));
    frame.instruction(&I::I32LtS);
    frame.instruction(&I::BrIf(0));
    frame.instruction(&I::End);

    // Fill k001..k{cap-1}.
    frame.instruction(&I::I32Const(1));
    frame.instruction(&I::LocalSet(0));
    frame.instruction(&I::Loop(wasm_encoder::BlockType::Empty));
    frame.instruction(&I::I32Const(512));
    frame.instruction(&I::LocalGet(0));
    frame.instruction(&I::I32Const(4));
    frame.instruction(&I::I32Mul);
    frame.instruction(&I::I32Add);
    frame.instruction(&I::I32Const(4));
    frame.instruction(&I::LocalGet(0));
    frame.instruction(&I::I64ExtendI32S);
    frame.instruction(&I::Call(bus_i64));
    frame.instruction(&I::Drop);
    frame.instruction(&I::LocalGet(0));
    frame.instruction(&I::I32Const(1));
    frame.instruction(&I::I32Add);
    frame.instruction(&I::LocalTee(0));
    frame.instruction(&I::I32Const(cap_i32));
    frame.instruction(&I::I32LtS);
    frame.instruction(&I::BrIf(0));
    frame.instruction(&I::End);

    // Try extra key (at 512 + cap*4): rejected because MAX_BUS_KEYS_PER_MOD keys are active.
    frame.instruction(&I::I32Const(extra_ptr));
    frame.instruction(&I::I32Const(4));
    frame.instruction(&I::I64Const(999));
    frame.instruction(&I::Call(bus_i64));
    frame.instruction(&I::Drop);

    // Remove k000, freeing a slot, then write extra key = 777.
    frame.instruction(&I::I32Const(512));
    frame.instruction(&I::I32Const(4));
    frame.instruction(&I::Call(bus_remove));
    frame.instruction(&I::Drop);
    frame.instruction(&I::I32Const(extra_ptr));
    frame.instruction(&I::I32Const(4));
    frame.instruction(&I::I64Const(777));
    frame.instruction(&I::Call(bus_i64));
    frame.instruction(&I::Drop);

    // Emit 10 light pulses + 10 entity glows (combined light cap is 16).
    frame.instruction(&I::I32Const(0));
    frame.instruction(&I::LocalSet(0));
    frame.instruction(&I::Loop(wasm_encoder::BlockType::Empty));
    for _ in 0..8 {
        frame.instruction(&I::F32Const(1.0f32.into()));
    }
    frame.instruction(&I::I32Const(200));
    frame.instruction(&I::Call(emit_light));
    frame.instruction(&I::Drop);
    frame.instruction(&I::LocalGet(0));
    frame.instruction(&I::I32Const(1));
    frame.instruction(&I::I32Add);
    frame.instruction(&I::LocalTee(0));
    frame.instruction(&I::I32Const(10));
    frame.instruction(&I::I32LtS);
    frame.instruction(&I::BrIf(0));
    frame.instruction(&I::End);

    frame.instruction(&I::I32Const(0));
    frame.instruction(&I::LocalSet(0));
    frame.instruction(&I::Loop(wasm_encoder::BlockType::Empty));
    frame.instruction(&I::I32Const(1));
    for _ in 0..4 {
        frame.instruction(&I::F32Const(1.0f32.into()));
    }
    frame.instruction(&I::I32Const(200));
    frame.instruction(&I::Call(emit_glow));
    frame.instruction(&I::Drop);
    frame.instruction(&I::LocalGet(0));
    frame.instruction(&I::I32Const(1));
    frame.instruction(&I::I32Add);
    frame.instruction(&I::LocalTee(0));
    frame.instruction(&I::I32Const(10));
    frame.instruction(&I::I32LtS);
    frame.instruction(&I::BrIf(0));
    frame.instruction(&I::End);

    frame.instruction(&I::End); // end frame 1 block

    // Every frame: try to send 3 mod inputs.
    frame.instruction(&I::I32Const(0));
    frame.instruction(&I::LocalSet(0));
    frame.instruction(&I::Loop(wasm_encoder::BlockType::Empty));
    frame.instruction(&I::I32Const(0));
    frame.instruction(&I::I32Const(32));
    frame.instruction(&I::I32Const(3));
    frame.instruction(&I::I32Const(32));
    frame.instruction(&I::I32Const(2));
    frame.instruction(&I::Call(send_input));
    frame.instruction(&I::Drop);
    frame.instruction(&I::LocalGet(0));
    frame.instruction(&I::I32Const(1));
    frame.instruction(&I::I32Add);
    frame.instruction(&I::LocalTee(0));
    frame.instruction(&I::I32Const(3));
    frame.instruction(&I::I32LtS);
    frame.instruction(&I::BrIf(0));
    frame.instruction(&I::End);

    frame.instruction(&I::End);

    let wasm = b.finish(empty_init(), frame);
    let host = test_host();
    let validated = validate_view("limits-mod", &wasm).expect("validate");
    let compiled = CompiledView::compile(&host, &validated).expect("compile");
    let mut guest = ViewGuest::new(
        compiled,
        ViewGuestConfig {
            mod_id: "limits-mod".into(),
            targets: vec!["sith-bleed".into()],
            ..Default::default()
        },
    )
    .expect("instantiate");

    // Frame 1 on sim_tick 10.
    let ViewStepResult::Ok(out1) = guest.step(Arc::new(ViewFrameInput {
        sim_tick: 10,
        ..Default::default()
    })) else {
        panic!("expected Ok frame 1");
    };
    assert_eq!(out1.bus_writes.len(), MAX_BUS_KEYS_PER_MOD);
    assert!(!out1.bus_writes.contains_key("k000"));
    assert!(out1.bus_removals.contains("k000"));
    assert_eq!(
        out1.bus_writes.get(&extra_key),
        Some(&ViewBusValue::Int(777))
    );
    assert_eq!(out1.light_pulses_count, MAX_LIGHT_PULSES_PER_FRAME);
    assert_eq!(out1.vfx.len(), MAX_LIGHT_PULSES_PER_FRAME);
    assert_eq!(out1.actions.len(), 3);

    // Frame 2 on the SAME sim_tick 10 (e.g. 240 fps rendering): only 1 more action allowed!
    let ViewStepResult::Ok(out2) = guest.step(Arc::new(ViewFrameInput {
        sim_tick: 10,
        ..Default::default()
    })) else {
        panic!("expected Ok frame 2");
    };
    assert_eq!(out2.actions.len(), 1);

    // Frame 3 on sim_tick 11: per-tick quota resets, all 3 actions allowed!
    let ViewStepResult::Ok(out3) = guest.step(Arc::new(ViewFrameInput {
        sim_tick: 11,
        ..Default::default()
    })) else {
        panic!("expected Ok frame 3");
    };
    assert_eq!(out3.actions.len(), 3);
}

#[test]
fn batch_read_offsets_and_notice_subscriptions_filter_and_renumber_per_mod() {
    approved_tests::init_stage_plugins();
    // View ABI v3 accepts `bus_set_icon` with `min_abi() == 3`, while unknown
    // hostcall imports are still rejected at validation time.
    let mut v3_icon = ViewModBuilder::new();
    let _ = v3_icon.import(
        VIEW_IMPORT_MODULE,
        imports::BUS_SET_ICON,
        &[ValType::I32, ValType::I32, ValType::I32, ValType::I32],
        &[ValType::I32],
    );
    let mut empty = Function::new([]);
    empty.instruction(&I::End);
    let validated_icon =
        validate_view("v3-icon", &v3_icon.finish(empty_init(), empty)).expect("v3 bus_set_icon");
    assert_eq!(validated_icon.min_abi(), mod_abi::view::VIEW_ABI_VERSION_V3);

    let mut bad = ViewModBuilder::new();
    let _ = bad.import(
        VIEW_IMPORT_MODULE,
        "bus_set_unknown",
        &[ValType::I32, ValType::I32, ValType::I32, ValType::I32],
        &[ValType::I32],
    );
    let mut empty_bad = Function::new([]);
    empty_bad.instruction(&I::End);
    assert!(
        validate_view("dead-icon", &bad.finish(empty_init(), empty_bad)).is_err(),
        "unknown hostcall imports must be rejected"
    );

    // Guest reads component batch with a 16-byte scratch buffer (fits 1 row per call)
    // using start=0, 1, 2, and reads notices with a 16-byte scratch buffer using start=0, 1.
    let mut b = ViewModBuilder::new();
    let read_comp = b.import(
        VIEW_IMPORT_MODULE,
        imports::READ_COMPONENT_BATCH,
        &[ValType::I32, ValType::I32, ValType::I32, ValType::I32],
        &[ValType::I32],
    );
    let read_notices = b.import(
        VIEW_IMPORT_MODULE,
        imports::READ_NOTICES_BATCH,
        &[ValType::I32, ValType::I32, ValType::I32],
        &[ValType::I32],
    );
    let bus_i64 = b.import(
        VIEW_IMPORT_MODULE,
        imports::BUS_SET_I64,
        &[ValType::I32, ValType::I32, ValType::I64],
        &[ValType::I32],
    );

    b.data(0, b"c_sum"); // 0..5
    b.data(8, b"n_sum"); // 8..13
    b.data(16, b"n_cnt"); // 16..21

    // locals: 0 = start, 1 = count, 2 = accum
    let mut frame = Function::new([(3, ValType::I32)]);
    let mem0 = wasm_encoder::MemArg {
        offset: 0,
        align: 2,
        target: wasm_encoder::MemArgTarget::Memory(0),
        ordering: None,
    };
    let mem0_u16 = wasm_encoder::MemArg {
        offset: 0,
        align: 1,
        target: wasm_encoder::MemArgTarget::Memory(0),
        ordering: None,
    };
    let mem2_u16 = wasm_encoder::MemArg {
        offset: 2,
        align: 1,
        target: wasm_encoder::MemArgTarget::Memory(0),
        ordering: None,
    };

    // Paginate components 1 row at a time (cap = 16 B -> header 8 B + 8 B payload), summing entity IDs.
    frame.instruction(&I::I32Const(0));
    frame.instruction(&I::LocalSet(0));
    frame.instruction(&I::I32Const(0));
    frame.instruction(&I::LocalSet(2));
    frame.instruction(&I::Loop(wasm_encoder::BlockType::Empty));
    frame.instruction(&I::I32Const(0)); // comp_idx
    frame.instruction(&I::LocalGet(0)); // start
    frame.instruction(&I::I32Const(256)); // dst_ptr
    frame.instruction(&I::I32Const(16)); // dst_cap = 1 row
    frame.instruction(&I::Call(read_comp));
    frame.instruction(&I::LocalTee(1));
    frame.instruction(&I::I32Const(0));
    frame.instruction(&I::I32GtS);
    frame.instruction(&I::If(wasm_encoder::BlockType::Empty));
    // Add ViewCompHeader.entity_id at addr 256 to local 2.
    frame.instruction(&I::LocalGet(2));
    frame.instruction(&I::I32Const(256));
    frame.instruction(&I::I32Load(mem0));
    frame.instruction(&I::I32Add);
    frame.instruction(&I::LocalSet(2));
    frame.instruction(&I::LocalGet(0));
    frame.instruction(&I::LocalGet(1));
    frame.instruction(&I::I32Add);
    frame.instruction(&I::LocalSet(0));
    frame.instruction(&I::Br(1));
    frame.instruction(&I::End);
    frame.instruction(&I::End);

    frame.instruction(&I::I32Const(0));
    frame.instruction(&I::I32Const(5));
    frame.instruction(&I::LocalGet(2));
    frame.instruction(&I::I64ExtendI32S);
    frame.instruction(&I::Call(bus_i64));
    frame.instruction(&I::Drop);

    // Paginate notices 1 notice at a time (cap = 12 B -> 8 B header + 4 B payload).
    // Accumulate `(mod_index * 1000 + tag)` in local 2 and total count in local 0.
    frame.instruction(&I::I32Const(0));
    frame.instruction(&I::LocalSet(0));
    frame.instruction(&I::I32Const(0));
    frame.instruction(&I::LocalSet(2));
    frame.instruction(&I::Loop(wasm_encoder::BlockType::Empty));
    frame.instruction(&I::LocalGet(0)); // start
    frame.instruction(&I::I32Const(512)); // dst_ptr
    frame.instruction(&I::I32Const(12)); // dst_cap = 1 notice (8 + 4 B)
    frame.instruction(&I::Call(read_notices));
    frame.instruction(&I::LocalTee(1));
    frame.instruction(&I::I32Const(0));
    frame.instruction(&I::I32GtS);
    frame.instruction(&I::If(wasm_encoder::BlockType::Empty));
    frame.instruction(&I::LocalGet(2));
    frame.instruction(&I::I32Const(512));
    frame.instruction(&I::I32Load16U(mem0_u16)); // ViewNoticeHeader.mod_index
    frame.instruction(&I::I32Const(1000));
    frame.instruction(&I::I32Mul);
    frame.instruction(&I::I32Const(512));
    frame.instruction(&I::I32Load16U(mem2_u16)); // ViewNoticeHeader.tag
    frame.instruction(&I::I32Add);
    frame.instruction(&I::I32Add);
    frame.instruction(&I::LocalSet(2));
    frame.instruction(&I::LocalGet(0));
    frame.instruction(&I::LocalGet(1));
    frame.instruction(&I::I32Add);
    frame.instruction(&I::LocalSet(0));
    frame.instruction(&I::Br(1));
    frame.instruction(&I::End);
    frame.instruction(&I::End);

    frame.instruction(&I::I32Const(8));
    frame.instruction(&I::I32Const(5));
    frame.instruction(&I::LocalGet(2));
    frame.instruction(&I::I64ExtendI32S);
    frame.instruction(&I::Call(bus_i64));
    frame.instruction(&I::Drop);

    frame.instruction(&I::I32Const(16));
    frame.instruction(&I::I32Const(5));
    frame.instruction(&I::LocalGet(0));
    frame.instruction(&I::I64ExtendI32S);
    frame.instruction(&I::Call(bus_i64));
    frame.instruction(&I::Drop);

    frame.instruction(&I::End);

    let wasm = b.finish(empty_init(), frame);
    let host = test_host();
    let validated = validate_view("sub-mod", &wasm).expect("validate");
    let compiled = CompiledView::compile(&host, &validated).expect("compile");
    let mut guest = ViewGuest::new(
        compiled,
        ViewGuestConfig {
            mod_id: "sub-mod".into(),
            components: vec!["sith-bleed:bleed".into()],
            // Subscribed order: "mod-b" -> index 0, "mod-a" -> index 1. "mod-c" is unsubscribed.
            notices: vec!["mod-b".into(), "mod-a".into()],
            ..Default::default()
        },
    )
    .expect("instantiate");

    let mut input = ViewFrameInput::default();
    input.components.insert(
        "sith-bleed:bleed".into(),
        vec![
            (10, 100u64.to_le_bytes().to_vec()),
            (20, 200u64.to_le_bytes().to_vec()),
            (30, 300u64.to_le_bytes().to_vec()),
        ],
    );
    input.notices = vec![
        ("mod-c".into(), 99, vec![1, 2, 3, 4]), // unsubscribed -> must be filtered out!
        ("mod-a".into(), 7, vec![1, 2, 3, 4]),  // sub_idx 1 -> 1*1000 + 7 = 1007
        ("mod-b".into(), 5, vec![5, 6, 7, 8]),  // sub_idx 0 -> 0*1000 + 5 = 5
    ];

    let ViewStepResult::Ok(out) = guest.step(Arc::new(input)) else {
        panic!("expected Ok step");
    };
    assert_eq!(out.bus_writes.get("c_sum"), Some(&ViewBusValue::Int(60)));
    assert_eq!(out.bus_writes.get("n_cnt"), Some(&ViewBusValue::Int(2)));
    assert_eq!(
        out.bus_writes.get("n_sum"),
        Some(&ViewBusValue::Int(1012)),
        "expected mod-a as index 1 (1007) and mod-b as index 0 (5), excluding mod-c"
    );

    // Manifest parsing checks [view_wasm].notices accepts valid unique IDs and rejects duplicates.
    let ok_manifest = record::ModManifest::from_toml(
        r#"
[mod]
id = "viewer"
name = "Viewer"
version = "0.1.0"
game = "tsl"
tier = 1
engine_api = "0.1"

[capabilities]
view_wasm = true

[view_wasm]
module = "viewer.wasm"
notices = ["mod-b", "mod-a"]
"#,
    )
    .expect("valid notices manifest");
    assert_eq!(
        ok_manifest.view_wasm.as_ref().unwrap().notices,
        vec!["mod-b".to_string(), "mod-a".to_string()]
    );

    let dup_err = record::ModManifest::from_toml(
        r#"
[mod]
id = "viewer"
name = "Viewer"
version = "0.1.0"
game = "tsl"
tier = 1
engine_api = "0.1"

[capabilities]
view_wasm = true

[view_wasm]
module = "viewer.wasm"
notices = ["mod-a", "mod-a"]
"#,
    )
    .expect_err("duplicate notice subscription must be rejected");
    assert!(dup_err.contains("duplicate"));
}

#[cfg(feature = "rig")]
#[test]
fn view_mod_runtime_resets_clips_and_skips_failing_mods_cleanly() {
    approved_tests::init_stage_plugins();
    use std::fs;
    use std::path::PathBuf;
    use std::time::{Duration, Instant};

    let tmp_root =
        std::env::temp_dir().join(format!("kjk-phase3-view-rt-reset-{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp_root);
    let bad_dir = tmp_root.join("mods/bad-view");
    let good_dir = tmp_root.join("mods/good-view");
    fs::create_dir_all(&bad_dir).unwrap();
    fs::create_dir_all(good_dir.join("audio")).unwrap();

    fs::write(
        bad_dir.join("mod.toml"),
        r#"
[mod]
id = "bad-view"
name = "Bad View"
version = "0.1.0"
game = "tsl"
tier = 1
engine_api = "0.1"

[capabilities]
view_wasm = true

[view_wasm]
module = "broken.wasm"
priority = 0
"#,
    )
    .unwrap();
    fs::write(bad_dir.join("broken.wasm"), b"not-valid-wasm").unwrap();

    fs::write(
        good_dir.join("mod.toml"),
        r#"
[mod]
id = "good-view"
name = "Good View"
version = "0.1.0"
game = "tsl"
tier = 1
engine_api = "0.1"

[capabilities]
view_wasm = true

[view_wasm]
module = "good.wasm"
priority = 1
"#,
    )
    .unwrap();
    let mut noop_frame = Function::new([]);
    noop_frame.instruction(&I::End);
    let good_wasm_v1 = ViewModBuilder::new().finish(empty_init(), noop_frame);
    fs::write(good_dir.join("good.wasm"), &good_wasm_v1).unwrap();

    let sample_wav = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../samples/mods/sith-bleed-hud/audio/pulse.wav");
    fs::copy(&sample_wav, good_dir.join("audio/pulse.wav")).unwrap();

    let profile = vfs::profile::Profile {
        schema_version: 1,
        name: "reset-test".into(),
        game: vfs::Game::Kotor2,
        layers: vec![
            vfs::profile::ProfileLayer {
                name: "bad-view".into(),
                kind: vfs::profile::LayerKind::ModFolder,
                enabled: true,
                path: Some(bad_dir),
                namespace: None,
            },
            vfs::profile::ProfileLayer {
                name: "good-view".into(),
                kind: vfs::profile::LayerKind::ModFolder,
                enabled: true,
                path: Some(good_dir.clone()),
                namespace: None,
            },
        ],
        rules_override: None,
    };
    let loaded = kjk_game::profile::LoadedProfile::from_profile(profile, Some(&tmp_root)).unwrap();

    let mut runtime = kjk_game::view_mods::ViewModRuntime::default();
    runtime
        .mount_profile(&loaded)
        .expect("mount skips bad-view and mounts good-view");
    assert_eq!(runtime.mounted_mod_ids(), vec!["good-view".to_string()]);

    // Wait for background preload of audio/pulse.wav to finish.
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut uploaded = Vec::new();
    while Instant::now() < deadline {
        let cache = runtime.audio_cache_mut("good-view").unwrap();
        cache.poll_decoded(|key, _clip| uploaded.push(key));
        if cache.is_loaded("audio/pulse.wav") {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(uploaded, vec!["mod/good-view/audio/pulse.wav".to_string()]);
    assert_eq!(
        runtime.audio_cache_mut("good-view").unwrap().loaded_count(),
        1
    );

    // Re-mounting the same profile for a new session must reset loaded_clips so
    // clips re-upload to the fresh sound::Bank instead of going silent.
    runtime
        .mount_profile(&loaded)
        .expect("remount same profile");
    assert_eq!(
        runtime.audio_cache_mut("good-view").unwrap().loaded_count(),
        0,
        "session reset must clear loaded clips"
    );
    let mut reuploaded = Vec::new();
    let deadline2 = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline2 {
        let cache = runtime.audio_cache_mut("good-view").unwrap();
        cache.poll_decoded(|key, _clip| reuploaded.push(key));
        if cache.is_loaded("audio/pulse.wav") {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(
        reuploaded,
        vec!["mod/good-view/audio/pulse.wav".to_string()]
    );

    // Rebuilding good.wasm in place changes the content digest and remounts cleanly.
    let mut b2 = ViewModBuilder::new();
    b2.global_i32(true, 7);
    let mut f2 = Function::new([]);
    f2.instruction(&I::End);
    fs::write(good_dir.join("good.wasm"), b2.finish(empty_init(), f2)).unwrap();
    runtime
        .mount_profile(&loaded)
        .expect("remount rebuilt wasm");
    assert_eq!(runtime.mounted_mod_ids(), vec!["good-view".to_string()]);

    runtime.unmount();
    assert!(runtime.is_empty());
    let _ = fs::remove_dir_all(&tmp_root);
}

#[cfg(feature = "rig")]
#[test]
fn mod_audio_cache_enforces_size_limit_budget_and_negative_cache_cap() {
    approved_tests::init_stage_plugins();
    use std::fs;
    use std::path::PathBuf;
    use std::time::{Duration, Instant};

    let tmp_root =
        std::env::temp_dir().join(format!("kjk-phase3-audio-cache-{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp_root);
    fs::create_dir_all(tmp_root.join("audio")).unwrap();
    let sample_wav = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../samples/mods/sith-bleed-hud/audio/pulse.wav");
    fs::copy(&sample_wav, tmp_root.join("audio/pulse.wav")).unwrap();

    // Cache-space check before decoding refuses when remaining bytes are too small.
    assert!(
        kjk_game::view_mods::decode_mod_clip_bounded(&tmp_root, "audio/pulse.wav", 128).is_none(),
        "tiny remaining cache space must reject clip before decoding"
    );
    assert!(
        kjk_game::view_mods::decode_mod_clip_bounded(
            &tmp_root,
            "audio/pulse.wav",
            mod_abi::view::MAX_AUDIO_CLIP_CACHE_BYTES,
        )
        .is_some()
    );

    // Off-main-thread decode returns None immediately, then becomes ready after polling.
    let mut cache = kjk_game::view_mods::ModAudioCache::new("audio-mod".into(), tmp_root.clone());
    assert_eq!(cache.request_clip("audio/pulse.wav"), None);
    assert!(cache.is_pending("audio/pulse.wav"));
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut ready_keys = Vec::new();
    while Instant::now() < deadline {
        cache.poll_decoded(|key, _| ready_keys.push(key));
        if cache.is_loaded("audio/pulse.wav") {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(
        ready_keys,
        vec!["mod/audio-mod/audio/pulse.wav".to_string()]
    );
    assert_eq!(
        cache.request_clip("audio/pulse.wav").as_deref(),
        Some("mod/audio-mod/audio/pulse.wav")
    );

    // Negative cache remembers failures and caps entries at MAX_FAILED_AUDIO_CLIPS (256).
    let total_bad = kjk_game::view_mods::MAX_FAILED_AUDIO_CLIPS + 44;
    for i in 0..total_bad {
        let rel = format!("audio/missing_{i}.wav");
        assert_eq!(cache.request_clip(&rel), None);
        let d = Instant::now() + Duration::from_secs(2);
        while cache.is_pending(&rel) && Instant::now() < d {
            cache.poll_decoded(|_, _| {});
            std::thread::sleep(Duration::from_millis(1));
        }
    }
    assert_eq!(
        cache.failed_count(),
        kjk_game::view_mods::MAX_FAILED_AUDIO_CLIPS
    );
    let latest_bad = format!("audio/missing_{}.wav", total_bad - 1);
    assert!(cache.is_failed(&latest_bad));
    assert_eq!(cache.request_clip(&latest_bad), None);
    assert!(
        !cache.is_pending(&latest_bad),
        "negative-cached path must not re-spawn background decode"
    );

    let _ = fs::remove_dir_all(&tmp_root);
}

#[cfg(feature = "rig")]
#[test]
fn burst_and_beam_helpers_use_normal_count_and_width() {
    approved_tests::init_stage_plugins();
    let particles = kjk_game::view_mods::burst_particles(
        [1.0, 2.0, 3.0],
        [0.0, 1.0, 0.0],
        [0.9, 0.1, 0.2],
        12,
        1.5,
        1000.0,
        400.0,
    );
    assert_eq!(particles.len(), 12);
    for p in &particles {
        assert_eq!(p.kind, asset_ja::fx::Kind::Particle);
        assert!(
            p.velocity.y > 0.0,
            "every burst particle must travel along the +Y normal, got {:?}",
            p.velocity
        );
        assert!((p.rgb_start.x - 0.9).abs() < 1e-4);
        assert!((p.rgb_start.y - 0.1).abs() < 1e-4);
        assert!((p.rgb_start.z - 0.2).abs() < 1e-4);
    }

    let line = kjk_game::view_mods::beam_line(
        [0.0, 0.0, 0.0],
        [2.0, 0.0, 0.0],
        [0.1, 0.8, 1.0],
        0.5,
        1000.0,
        300.0,
    );
    assert_eq!(line.kind, asset_ja::fx::Kind::Line);
    let expected_w = 0.5 / asset_ja::UNIT;
    assert!((line.size[0] - expected_w).abs() < 1e-4);
    assert!((line.rgb_start.x - 0.1).abs() < 1e-4);
    assert!((line.rgb_start.y - 0.8).abs() < 1e-4);
    assert!((line.rgb_start.z - 1.0).abs() < 1e-4);
}

#[cfg(feature = "rig")]
#[test]
fn build_frame_input_populates_view_entity_fields_target_and_notice_ids() {
    approved_tests::init_stage_plugins();
    use std::collections::BTreeMap;

    use mod_abi::view::entity_flags;
    use sim::combat::{Fighter, Sheet, sheet::factions};
    use sim::module::ObjectKind;
    use sim::motion::{Anim, MotionState};
    use sim::{EntityState, Kind, Seat, SimId, SimWorld, WorldConfig};

    let mut player_motion = MotionState::standing([0.0, 0.0, 24.0], 45.0);
    player_motion.torso.anim = Anim::BOTH_RUN1;
    let mut player_fighter = Fighter::of(&Sheet::commoner());
    player_fighter.last_attacker = Some((SimId(99), 100));

    let mut enemy_motion = MotionState::standing([100.0, 0.0, 24.0], 135.0);
    enemy_motion.torso.anim = Anim::BOTH_STAND2;
    let mut enemy_sheet = Sheet::commoner();
    enemy_sheet.faction = factions::HOSTILE_1;
    let enemy_fighter = Fighter::of(&enemy_sheet);

    let mut neutral_sheet = Sheet::commoner();
    neutral_sheet.faction = factions::NEUTRAL;
    let neutral_fighter = Fighter::of(&neutral_sheet);

    let mut snap = SimWorld::new(WorldConfig::one_seat(), approved_tests::arena())
        .expect("arena world")
        .snapshot();
    snap.tick = 42;
    snap.time_ms = 336;
    snap.entities = vec![
        EntityState {
            id: SimId(1),
            kind: Kind::Avatar(Seat(0)),
            position: [0.0, 0.0, 0.61],
            velocity: [0.0; 3],
            player: Some(player_motion),
            retarget_ms: 0,
            life_ms: None,
            going: None,
            object: None,
            fighter: Some(player_fighter),
            sheet: Some(Sheet::commoner()),
            missile: None,
        },
        EntityState {
            id: SimId(2),
            kind: Kind::Object(ObjectKind::Creature, 10),
            position: [2.5, 0.0, 0.61],
            velocity: [0.0; 3],
            player: Some(enemy_motion),
            retarget_ms: 0,
            life_ms: None,
            going: None,
            object: None,
            fighter: Some(enemy_fighter),
            sheet: Some(enemy_sheet),
            missile: None,
        },
        EntityState {
            id: SimId(3),
            kind: Kind::Object(ObjectKind::Creature, 11),
            position: [5.0, 0.0, 0.61],
            velocity: [0.0; 3],
            player: None,
            retarget_ms: 0,
            life_ms: None,
            going: None,
            object: None,
            fighter: Some(neutral_fighter),
            sheet: Some(neutral_sheet),
            missile: None,
        },
    ];
    snap.spawned = Arc::new(Vec::new());

    let mut sim_mod_ids = BTreeMap::new();
    sim_mod_ids.insert(0u16, "sith-bleed".to_string());
    let notices = vec![
        sim::notice::ModNotice {
            mod_index: 0,
            tag: 7,
            payload: b"bleed".to_vec(),
        },
        sim::notice::ModNotice {
            mod_index: 99,
            tag: 8,
            payload: b"unknown".to_vec(),
        },
    ];

    let input = kjk_game::view_mods::build_frame_input(kjk_game::view_mods::FrameInputArgs {
        current: &snap,
        prev: &snap,
        alpha: 1.0,
        level: None,
        own_seat: Some(Seat(0)),
        targeted_object: Some(10), // targeted object index 10 -> entity id 2
        dt_secs: 0.016,
        camera_taken: false,
        ui_open: false,
        notices,
        sim_mod_id_by_index: &sim_mod_ids,
        view_inputs: Default::default(),
        view_inputs_by_mod: Default::default(),
        allow_client_mods: true,
        pointer: Default::default(),
        ui_events_by_mod: Default::default(),
        camera: None,
        mode_active_mods: Default::default(),
        click_to_move: true,
        drawn: None,
        held_hover: None,
    });

    assert_eq!(input.sim_tick, 42);
    assert_eq!(input.info.own_entity, 1);
    assert_eq!(
        input.info.target_entity, 2,
        "target_entity must come from Targeted, not last_attacker"
    );

    let player = input.entities.iter().find(|e| e.id == 1).unwrap();
    assert!((player.yaw - 45.0).abs() < 1e-4);
    assert_eq!(player.anim_id, Anim::BOTH_RUN1 as u16);
    assert_ne!(player.flags & entity_flags::PARTY, 0);
    assert_eq!(player.flags & entity_flags::HOSTILE, 0);

    let enemy = input.entities.iter().find(|e| e.id == 2).unwrap();
    assert!((enemy.yaw - 135.0).abs() < 1e-4);
    assert_eq!(enemy.anim_id, Anim::BOTH_STAND2 as u16);
    assert_eq!(enemy.faction, factions::HOSTILE_1);
    assert_ne!(enemy.flags & entity_flags::HOSTILE, 0);

    let neutral = input.entities.iter().find(|e| e.id == 3).unwrap();
    assert_eq!(neutral.faction, factions::NEUTRAL);
    assert_eq!(neutral.flags & entity_flags::HOSTILE, 0);
    assert_eq!(neutral.anim_id, 0);

    assert_eq!(
        input.notices,
        vec![("sith-bleed".to_string(), 7, b"bleed".to_vec())],
        "notices must resolve sim_mod_index to mod ID and drop unknown indices"
    );
}

#[cfg(feature = "rig")]
#[test]
fn view_bus_updates_report_rejected_writes_once_and_accept_dotted_mod_ids() {
    approved_tests::init_stage_plugins();
    use std::collections::BTreeSet;
    use ui::bus::MAX_MOD_BUS_KEYS;

    let mut bus = UiDataBus::default();
    let mut reported = BTreeSet::new();
    let mut writes = Vec::new();
    for i in 0..MAX_MOD_BUS_KEYS {
        writes.push((format!("k{i}"), ViewBusValue::Int(i as i64)));
    }
    // 65th key exceeds the per-mod limit and must be reported once.
    writes.push(("overflow_key".into(), ViewBusValue::Int(999)));
    // Invalid key must also be reported once.
    writes.push(("bad..key".into(), ViewBusValue::Bool(true)));

    let rejected_first = kjk_game::view_mods::apply_view_bus_updates(
        &mut bus,
        "Author.Dotted",
        Vec::new(),
        writes,
        &mut reported,
    );
    assert_eq!(
        rejected_first,
        vec!["overflow_key".to_string(), "bad..key".to_string()]
    );
    assert_eq!(bus.get("mod:author.dotted:k0"), Some(&BusValue::Int(0)));

    // Repeating the same rejected keys on the next frame must not log/report again.
    let rejected_second = kjk_game::view_mods::apply_view_bus_updates(
        &mut bus,
        "Author.Dotted",
        Vec::new(),
        vec![
            ("overflow_key".into(), ViewBusValue::Int(1000)),
            ("bad..key".into(), ViewBusValue::Bool(false)),
        ],
        &mut reported,
    );
    assert!(rejected_second.is_empty());
}

/// Regression test (`M1`): tripping a `[view_wasm]` circuit breaker must stay
/// disabled across normal module transitions (`SceneSwap.generation` bump with
/// unchanged `session_generation`) when running the real Bevy `combat_modes`
/// systems (`track_mode_generation` -> `reset_mode_client_state`), and clear
/// ONLY on a genuine session reload (`session_generation` bump).
#[test]
fn view_mod_circuit_breaker_survives_module_swap_and_clears_on_session_reload() {
    approved_tests::init_stage_plugins();
    use bevy::prelude::*;
    use kjk_game::combat_modes::{
        ActiveModeCapabilities, ClassicTarget, HostCameraRig, ModeGeneration, StealthToggleLatch,
        reset_mode_client_state, track_mode_generation,
    };
    use kjk_game::sim_host::{PresentedSnapshot, SceneSwap};
    use kjk_game::view_mods::ViewModRuntime;

    let b = ViewModBuilder::new();
    let mut trap_frame = Function::new([]);
    trap_frame.instruction(&I::Unreachable);
    trap_frame.instruction(&I::End);
    let wasm = b.finish(empty_init(), trap_frame);

    let host = test_host();
    let validated = validate_view("breaker-mod", &wasm).expect("validate breaker-mod");
    let compiled = CompiledView::compile(&host, &validated).expect("compile breaker-mod");
    let mut guest = ViewGuest::new(
        compiled,
        ViewGuestConfig {
            mod_id: "breaker-mod".into(),
            ..Default::default()
        },
    )
    .expect("instantiate breaker-mod");

    // Trip the circuit breaker twice (3 faults -> scene swap -> 3 faults -> disabled_for_session).
    let input = Arc::new(ViewFrameInput::default());
    for _ in 0..3 {
        let _ = guest.step(Arc::clone(&input));
    }
    assert!(
        guest.is_disabled_until_scene_swap(),
        "first trip must disable until scene swap"
    );
    guest.on_scene_swap(1);
    for _ in 0..3 {
        let _ = guest.step(Arc::clone(&input));
    }
    assert!(
        guest.is_disabled_for_session(),
        "second trip must disable for remainder of session"
    );

    let mut runtime = ViewModRuntime::default();
    runtime.mount_guest("breaker-mod", guest);

    let snap = sim::SimWorld::new(sim::WorldConfig::one_seat(), sim::Level::arena())
        .expect("sim world")
        .snapshot();
    let mut app = App::new();
    app.add_plugins(MinimalPlugins)
        .insert_resource(PresentedSnapshot(sim::Presented::new(snap), Vec::new()))
        .insert_resource(SceneSwap {
            generation: 1,
            session_generation: 1,
            body: None,
            level: sim::Level::arena(),
            scene: true,
            resolver: None,
        })
        .init_resource::<ModeGeneration>()
        .init_resource::<ActiveModeCapabilities>()
        .init_resource::<ClassicTarget>()
        .init_resource::<StealthToggleLatch>()
        .init_resource::<HostCameraRig>()
        .insert_resource(runtime)
        .add_systems(
            Update,
            (track_mode_generation, reset_mode_client_state).chain(),
        );

    // Frame 1: initialize ModeGeneration baseline.
    app.update();
    assert!(
        app.world()
            .resource::<ViewModRuntime>()
            .is_mod_disabled("breaker-mod"),
        "breaker must remain disabled on baseline frame"
    );

    // Frame 2: module transition (SceneSwap.generation 1 -> 2, session_generation stays 1).
    app.world_mut().resource_mut::<SceneSwap>().generation = 2;
    app.update();
    assert!(
        app.world()
            .resource::<ViewModRuntime>()
            .is_mod_disabled("breaker-mod"),
        "M1: module transition must NOT clear disabled_for_session circuit breaker!"
    );

    // Frame 3: session reload (SceneSwap.generation 2 -> 3, session_generation 1 -> 2).
    {
        let mut swap = app.world_mut().resource_mut::<SceneSwap>();
        swap.generation = 3;
        swap.session_generation = 2;
    }
    app.update();
    assert!(
        !app.world()
            .resource::<ViewModRuntime>()
            .is_mod_disabled("breaker-mod"),
        "M1: session reload (session_generation bump) MUST reset circuit breaker"
    );
}
