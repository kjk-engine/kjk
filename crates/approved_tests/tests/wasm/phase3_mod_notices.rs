//! Phase 3.1a WASM host verification suite: dual ABI v3/v4 support,
//! action-hook output validation, damage-hook notice trailer layouts, and
//! component-tick batch notice headroom.

use std::mem::{offset_of, size_of};

use mod_abi::{
    ActionCtx, COMP_WRITE_SET, CompWriteHeader, DamageCtx, DamageMod, DeliveryKind, EffectCmds,
    MOST_EFFECT_CMDS, SourceKind, StatDelta,
};
use sim::hooks::wasm::{
    ABI_VERSION, ABI_VERSION_V3, ComponentRowHeader, ComponentStep, EXPORT_ABI_VERSION,
    EXPORT_ACTION, EXPORT_COMPONENT_TICK, EXPORT_DAMAGE, EXPORT_INIT, EXPORT_IO, EXPORT_MEMORY,
    IO_BYTES, MAX_MOD_NOTICE_PAYLOAD, NOTICE_SEAT_BROADCAST, NOTICE_TRAILER_RESERVE,
    component_deltas_offset, most_component_rows, output_offset, write_notice_trailer,
};
use sim::hooks::{
    CompWrite, ComponentRowMut, ComponentTick as _, DamageHook as _, ModAction as _,
    PendingModNotice,
};
use wasm_encoder::{
    CodeSection, ConstExpr, DataSection, ExportKind, ExportSection, Function, FunctionSection,
    Instruction, MemArg, MemArgTarget, MemorySection, MemoryType, Module, TypeSection, ValType,
};

fn build_minimal_action_wasm(abi_version: u32) -> Vec<u8> {
    let mut module = Module::new();

    // Types:
    // 0: () -> ()
    // 1: () -> i32
    // 2: (i32, i32, i32, i32) -> i32
    let mut types = TypeSection::new();
    types.ty().function([], []);
    types.ty().function([], [ValType::I32]);
    types.ty().function([ValType::I32; 4], [ValType::I32]);
    module.section(&types);

    let mut funcs = FunctionSection::new();
    funcs.function(1); // 0: kjk_abi_version
    funcs.function(0); // 1: init_post_load
    funcs.function(1); // 2: io_buffer
    funcs.function(2); // 3: kjk_on_action
    module.section(&funcs);

    let mut mem = MemorySection::new();
    mem.memory(MemoryType {
        minimum: 1,
        maximum: Some(4),
        memory64: false,
        shared: false,
        page_size_log2: None,
    });
    module.section(&mem);

    let mut exports = ExportSection::new();
    exports.export(EXPORT_MEMORY, ExportKind::Memory, 0);
    exports.export(EXPORT_ABI_VERSION, ExportKind::Func, 0);
    exports.export(EXPORT_INIT, ExportKind::Func, 1);
    exports.export(EXPORT_IO, ExportKind::Func, 2);
    exports.export(EXPORT_ACTION, ExportKind::Func, 3);
    module.section(&exports);

    let mut code = CodeSection::new();

    let mut f0 = Function::new([]);
    f0.instruction(&Instruction::I32Const(abi_version as i32));
    f0.instruction(&Instruction::End);
    code.function(&f0);

    let mut f1 = Function::new([]);
    f1.instruction(&Instruction::End);
    code.function(&f1);

    let mut f2 = Function::new([]);
    f2.instruction(&Instruction::I32Const(1024));
    f2.instruction(&Instruction::End);
    code.function(&f2);

    let mut f3 = Function::new([]);
    f3.instruction(&Instruction::I32Const(0));
    f3.instruction(&Instruction::End);
    code.function(&f3);

    module.section(&code);
    module.finish()
}

#[test]
fn host_accepts_both_abi_v3_and_abi_v4_and_rejects_unknown_versions() {
    approved_tests::init_stage_plugins();
    let host = wasm_host::Host::new().expect("wasm host");

    for ver in [
        ABI_VERSION_V3,
        sim::hooks::wasm::ABI_VERSION_V4,
        sim::hooks::wasm::ABI_VERSION_V5,
        sim::hooks::wasm::ABI_VERSION_V6,
        ABI_VERSION,
    ] {
        let bytes = build_minimal_action_wasm(ver);
        let validated = wasm_host::validate("compat-mod", &bytes).expect("valid wasm");
        let guest = wasm_host::Guest::load(&host, &validated).expect("v3..=v7 must load");
        assert_eq!(guest.abi_version(), ver);
    }

    let bad = build_minimal_action_wasm(99);
    let validated = wasm_host::validate("bad-mod", &bad).unwrap();
    let err = wasm_host::Guest::load(&host, &validated)
        .err()
        .expect("must reject v99");
    let msg = err.to_string();
    assert!(
        msg.contains("expected 3..=7"),
        "expected ABI v3..v7 message, got: {msg}"
    );
}

fn build_hook_wasm(
    abi_version: u32,
    export_name: &str,
    data_at_256: &[u8],
    body: Function,
) -> Vec<u8> {
    let mut module = Module::new();

    let mut types = TypeSection::new();
    types.ty().function([], []);
    types.ty().function([], [ValType::I32]);
    types.ty().function([ValType::I32; 4], [ValType::I32]);
    module.section(&types);

    let mut funcs = FunctionSection::new();
    funcs.function(1); // 0: kjk_abi_version
    funcs.function(0); // 1: init_post_load
    funcs.function(1); // 2: io_buffer
    funcs.function(2); // 3: hook
    module.section(&funcs);

    let mut mem = MemorySection::new();
    mem.memory(MemoryType {
        minimum: 1,
        maximum: Some(4),
        memory64: false,
        shared: false,
        page_size_log2: None,
    });
    module.section(&mem);

    let mut exports = ExportSection::new();
    exports.export(EXPORT_MEMORY, ExportKind::Memory, 0);
    exports.export(EXPORT_ABI_VERSION, ExportKind::Func, 0);
    exports.export(EXPORT_INIT, ExportKind::Func, 1);
    exports.export(EXPORT_IO, ExportKind::Func, 2);
    exports.export(export_name, ExportKind::Func, 3);
    module.section(&exports);

    let mut code = CodeSection::new();
    let mut f0 = Function::new([]);
    f0.instruction(&Instruction::I32Const(abi_version as i32));
    f0.instruction(&Instruction::End);
    code.function(&f0);

    let mut f1 = Function::new([]);
    f1.instruction(&Instruction::End);
    code.function(&f1);

    let mut f2 = Function::new([]);
    f2.instruction(&Instruction::I32Const(4096));
    f2.instruction(&Instruction::End);
    code.function(&f2);

    code.function(&body);
    module.section(&code);

    if !data_at_256.is_empty() {
        let mut data = DataSection::new();
        data.active(0, &ConstExpr::i32_const(256), data_at_256.iter().copied());
        module.section(&data);
    }

    module.finish()
}

fn mem_arg(offset: u64, align: u32) -> MemArg {
    MemArg {
        offset,
        align,
        target: MemArgTarget::Memory(0),
        ordering: None,
    }
}

fn test_damage_ctx() -> DamageCtx {
    DamageCtx {
        now_ms: 40_000,
        attacker: 3,
        target: 4,
        damage: 20,
        spell: 0,
        source: SourceKind::Weapon,
        delivery: DeliveryKind::Lightsaber,
        damage_type: 1,
        lasting_count: 0,
        comp_count: 0,
        reserved: 0,
        pad: 0,
    }
}

fn copy_data_to_output_offset(body: &mut Function, src_addr: i32, dst_offset: i32, len: i32) {
    // Byte-by-byte copy from linear memory `src_addr` to `local 2 (output_ptr) + dst_offset`.
    for i in 0..len {
        body.instruction(&Instruction::LocalGet(2));
        body.instruction(&Instruction::I32Const(dst_offset + i));
        body.instruction(&Instruction::I32Add);
        body.instruction(&Instruction::I32Const(src_addr + i));
        body.instruction(&Instruction::I32Load8U(mem_arg(0, 0)));
        body.instruction(&Instruction::I32Store8(mem_arg(0, 0)));
    }
}

#[test]
fn v3_action_guest_with_too_many_commands_faults_and_applies_nothing() {
    approved_tests::init_stage_plugins();
    let host = wasm_host::Host::new().expect("wasm host");

    // Write EffectCmds.len = MOST_EFFECT_CMDS + 1 and a non-zero first command byte.
    let mut body = Function::new([]);
    body.instruction(&Instruction::LocalGet(2)); // output ptr
    body.instruction(&Instruction::I32Const((MOST_EFFECT_CMDS + 1) as i32));
    body.instruction(&Instruction::I32Store(mem_arg(
        offset_of!(EffectCmds, len) as u64,
        2,
    )));
    body.instruction(&Instruction::LocalGet(2));
    body.instruction(&Instruction::I32Const(1));
    body.instruction(&Instruction::I32Store8(mem_arg(
        offset_of!(EffectCmds, cmds) as u64,
        0,
    )));
    body.instruction(&Instruction::I32Const(0));
    body.instruction(&Instruction::End);

    let bytes = build_hook_wasm(ABI_VERSION_V3, EXPORT_ACTION, &[], body);
    let validated = wasm_host::validate("bad-action-v3", &bytes).expect("valid wasm");
    let guest = wasm_host::Guest::load(&host, &validated).expect("load v3 guest");
    let handle = wasm_host::GuestHandle::new(guest);
    let action = wasm_host::WasmModAction::new(&handle).expect("action adapter");

    let ctx = ActionCtx::default();
    let mut out = EffectCmds::default();
    action.on_action(&ctx, &[], &mut out);

    assert_eq!(handle.faults(), 1, "overflowing action list must fault");
    assert!(
        matches!(
            handle.last_fault(),
            Some(wasm_host::ModFault::BadOutput { .. })
        ),
        "expected BadOutput fault, got {:?}",
        handle.last_fault()
    );
    assert_eq!(
        out,
        EffectCmds::default(),
        "nothing may be applied when on_action faults"
    );
}

#[test]
fn damage_hook_parses_both_notice_trailer_layouts_without_corrupting_writes() {
    approved_tests::init_stage_plugins();
    let host = wasm_host::Host::new().expect("wasm host");
    let mod_len = size_of::<DamageMod>() as i32;

    // Layout A: direct NOTICE_TRAILER_MAGIC at output[MOD..] with seat 1 and seat 2 notices.
    // Without the magic check, seat 1 and seat 2 would be misread as COMP_WRITE_SET and
    // COMP_WRITE_REMOVE component writes.
    let mut direct_trailer = [0u8; 128];
    let direct_len = write_notice_trailer(
        &mut direct_trailer,
        &[(1, 11, b"seat1".as_slice()), (2, 22, b"seat2".as_slice())],
    );
    let mut body_a = Function::new([]);
    body_a.instruction(&Instruction::LocalGet(2));
    body_a.instruction(&Instruction::I32Const(1250));
    body_a.instruction(&Instruction::I32Store(mem_arg(
        offset_of!(DamageMod, scale_permille) as u64,
        2,
    )));
    copy_data_to_output_offset(&mut body_a, 256, mod_len, direct_len as i32);
    body_a.instruction(&Instruction::I32Const(0));
    body_a.instruction(&Instruction::End);

    let wasm_a = build_hook_wasm(
        ABI_VERSION,
        EXPORT_DAMAGE,
        &direct_trailer[..direct_len],
        body_a,
    );
    let handle_a = wasm_host::GuestHandle::new(
        wasm_host::Guest::load(&host, &wasm_host::validate("dmg-direct", &wasm_a).unwrap())
            .unwrap(),
    );
    let hook_a = wasm_host::WasmDamageHook::new(&handle_a).unwrap();
    let mut acc_a = DamageMod::default();
    let mut writes_a = Vec::new();
    hook_a.on_damage_with_components(&test_damage_ctx(), &[], &[], &mut acc_a, &mut writes_a);
    let mut notices_a = Vec::new();
    hook_a.drain_notices(&mut notices_a);

    assert_eq!(handle_a.faults(), 0);
    assert_eq!(acc_a.scale_permille, 1250);
    assert!(
        writes_a.is_empty(),
        "direct notice trailer must never be parsed as component writes: {writes_a:?}"
    );
    assert_eq!(
        notices_a,
        vec![
            PendingModNotice {
                seat: Some(1),
                tag: 11,
                payload: b"seat1".to_vec(),
            },
            PendingModNotice {
                seat: Some(2),
                tag: 22,
                payload: b"seat2".to_vec(),
            },
        ]
    );

    // Layout B: component write count (1) + CompWriteHeader + payload, followed by NOTICE_TRAILER_MAGIC.
    let mut combined = Vec::new();
    combined.extend_from_slice(&1u32.to_le_bytes());
    let hdr = CompWriteHeader {
        comp_index: 0,
        len: 4,
        op: COMP_WRITE_SET,
        pad: [0; 3],
    };
    combined.extend_from_slice(&hdr.comp_index.to_le_bytes());
    combined.extend_from_slice(&hdr.len.to_le_bytes());
    combined.push(hdr.op);
    combined.extend_from_slice(&hdr.pad);
    combined.extend_from_slice(&[0xAA, 0xBB, 0xCC, 0xDD]);
    let mut notice_buf = [0u8; 64];
    let n_len = write_notice_trailer(
        &mut notice_buf,
        &[(NOTICE_SEAT_BROADCAST, 77, b"hit".as_slice())],
    );
    combined.extend_from_slice(&notice_buf[..n_len]);

    let mut body_b = Function::new([]);
    body_b.instruction(&Instruction::LocalGet(2));
    body_b.instruction(&Instruction::I32Const(1500));
    body_b.instruction(&Instruction::I32Store(mem_arg(
        offset_of!(DamageMod, scale_permille) as u64,
        2,
    )));
    copy_data_to_output_offset(&mut body_b, 256, mod_len, combined.len() as i32);
    body_b.instruction(&Instruction::I32Const(0));
    body_b.instruction(&Instruction::End);

    let wasm_b = build_hook_wasm(ABI_VERSION, EXPORT_DAMAGE, &combined, body_b);
    let handle_b = wasm_host::GuestHandle::new(
        wasm_host::Guest::load(&host, &wasm_host::validate("dmg-writes", &wasm_b).unwrap())
            .unwrap(),
    );
    let hook_b = wasm_host::WasmDamageHook::new(&handle_b).unwrap();
    let mut acc_b = DamageMod::default();
    let mut writes_b = Vec::new();
    hook_b.on_damage_with_components(&test_damage_ctx(), &[], &[], &mut acc_b, &mut writes_b);
    let mut notices_b = Vec::new();
    hook_b.drain_notices(&mut notices_b);

    assert_eq!(handle_b.faults(), 0);
    assert_eq!(acc_b.scale_permille, 1500);
    assert_eq!(
        writes_b,
        vec![CompWrite::Set {
            comp_index: 0,
            bytes: vec![0xAA, 0xBB, 0xCC, 0xDD],
        }]
    );
    assert_eq!(
        notices_b,
        vec![PendingModNotice {
            seat: None,
            tag: 77,
            payload: b"hit".to_vec(),
        }]
    );

    // Layout B with 0 component writes followed by NOTICE_TRAILER_MAGIC.
    let mut zero_then_notice = Vec::new();
    zero_then_notice.extend_from_slice(&0u32.to_le_bytes());
    zero_then_notice.extend_from_slice(&notice_buf[..n_len]);
    let mut body_c = Function::new([]);
    copy_data_to_output_offset(&mut body_c, 256, mod_len, zero_then_notice.len() as i32);
    body_c.instruction(&Instruction::I32Const(0));
    body_c.instruction(&Instruction::End);

    let wasm_c = build_hook_wasm(ABI_VERSION, EXPORT_DAMAGE, &zero_then_notice, body_c);
    let handle_c = wasm_host::GuestHandle::new(
        wasm_host::Guest::load(
            &host,
            &wasm_host::validate("dmg-zero-writes", &wasm_c).unwrap(),
        )
        .unwrap(),
    );
    let hook_c = wasm_host::WasmDamageHook::new(&handle_c).unwrap();
    let mut acc_c = DamageMod::default();
    let mut writes_c = Vec::new();
    hook_c.on_damage_with_components(&test_damage_ctx(), &[], &[], &mut acc_c, &mut writes_c);
    let mut notices_c = Vec::new();
    hook_c.drain_notices(&mut notices_c);

    assert_eq!(handle_c.faults(), 0);
    assert!(writes_c.is_empty());
    assert_eq!(notices_c.len(), 1);
    assert_eq!(notices_c[0].tag, 77);
}

#[test]
fn component_tick_full_batch_leaves_room_for_notice_trailer() {
    approved_tests::init_stage_plugins();
    for stride in [4usize, 8, 16, 32, 64] {
        let batch = most_component_rows(stride);
        assert!(batch >= 1, "stride {stride} must fit at least one row");
        let base_out = component_deltas_offset(batch, stride) + batch * size_of::<StatDelta>();
        let total = output_offset(size_of::<ComponentStep>()) + base_out + NOTICE_TRAILER_RESERVE;
        assert!(
            total <= IO_BYTES,
            "stride {stride} full batch ({batch} rows) must leave {NOTICE_TRAILER_RESERVE} B for notices"
        );
    }

    // Exercise a full stride=8 batch emitting 2 * 256 B notices (512 payload bytes total).
    let stride = 8usize;
    let batch = most_component_rows(stride);
    let base_out_len = component_deltas_offset(batch, stride) + batch * size_of::<StatDelta>();
    let payload_a = vec![0x11u8; MAX_MOD_NOTICE_PAYLOAD];
    let payload_b = vec![0x22u8; MAX_MOD_NOTICE_PAYLOAD];
    let mut trailer = [0u8; NOTICE_TRAILER_RESERVE];
    let trailer_len = write_notice_trailer(
        &mut trailer,
        &[
            (0, 101, payload_a.as_slice()),
            (NOTICE_SEAT_BROADCAST, 202, payload_b.as_slice()),
        ],
    );
    assert!(trailer_len > 512 && trailer_len <= NOTICE_TRAILER_RESERVE);

    // Loop copy from linear memory 256..256+trailer_len to output + base_out_len.
    let mut body = Function::new([(1, ValType::I32)]);
    body.instruction(&Instruction::I32Const(0));
    body.instruction(&Instruction::LocalSet(4));
    body.instruction(&Instruction::Loop(wasm_encoder::BlockType::Empty));
    body.instruction(&Instruction::LocalGet(2));
    body.instruction(&Instruction::I32Const(base_out_len as i32));
    body.instruction(&Instruction::I32Add);
    body.instruction(&Instruction::LocalGet(4));
    body.instruction(&Instruction::I32Add);
    body.instruction(&Instruction::I32Const(256));
    body.instruction(&Instruction::LocalGet(4));
    body.instruction(&Instruction::I32Add);
    body.instruction(&Instruction::I32Load8U(mem_arg(0, 0)));
    body.instruction(&Instruction::I32Store8(mem_arg(0, 0)));
    body.instruction(&Instruction::LocalGet(4));
    body.instruction(&Instruction::I32Const(1));
    body.instruction(&Instruction::I32Add);
    body.instruction(&Instruction::LocalTee(4));
    body.instruction(&Instruction::I32Const(trailer_len as i32));
    body.instruction(&Instruction::I32LtS);
    body.instruction(&Instruction::BrIf(0));
    body.instruction(&Instruction::End);
    body.instruction(&Instruction::I32Const(0));
    body.instruction(&Instruction::End);

    let host = wasm_host::Host::new().expect("wasm host");
    let wasm = build_hook_wasm(
        ABI_VERSION,
        EXPORT_COMPONENT_TICK,
        &trailer[..trailer_len],
        body,
    );
    let handle = wasm_host::GuestHandle::new(
        wasm_host::Guest::load(&host, &wasm_host::validate("tick-full", &wasm).unwrap()).unwrap(),
    );
    let tick_hook = wasm_host::WasmComponentTick::new(&handle).unwrap();
    let mut rows: Vec<ComponentRowMut> = (0..batch)
        .map(|i| ComponentRowMut {
            entity: (i + 1) as u32,
            bytes: (i as u64).to_le_bytes().to_vec(),
            remove: false,
        })
        .collect();
    let mut deltas = vec![StatDelta::default(); batch];
    let _ = size_of::<ComponentRowHeader>();
    tick_hook.tick_component(1000, 8, 0, stride as u16, &mut rows, &mut deltas);

    let mut notices = Vec::new();
    tick_hook.drain_notices(&mut notices);
    assert_eq!(handle.faults(), 0);
    assert_eq!(notices.len(), 2);
    assert_eq!(notices[0].tag, 101);
    assert_eq!(notices[0].payload, payload_a);
    assert_eq!(notices[1].seat, None);
    assert_eq!(notices[1].tag, 202);
    assert_eq!(notices[1].payload, payload_b);
}
