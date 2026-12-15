//! PR 4.5 WASM RPC acceptance tests (runs under `--features wasm` and 3-OS CI):
//! - Synchronous read-only `RpcHub` cycle detection (`RPC_ERR_CYCLE = -4`)
//! - Nesting depth cap (`MAX_RPC_DEPTH = 4`, depth 5 -> `RPC_ERR_DEPTH_LIMIT = -3`)
//! - Fuel budgeting `min(250_000, caller_rem - 2_000)` & `RPC_ERR_OUT_OF_FUEL = -8`
//! - Real compiled ABI v6 WASM `kjk_service_call` + `service_io_buffer` guest
//! - Load-time rejection of RPC providers with post-init image > 128 KiB (131,072 B).

use mod_abi::wasm::{
    ABI_VERSION, RPC_CALL_FUEL_CAP, RPC_ERR_CYCLE, RPC_ERR_DEPTH_LIMIT, RPC_ERR_OUT_OF_FUEL, RPC_OK,
};
use wasm_encoder::{
    CodeSection, ExportKind, ExportSection, Function, FunctionSection, Instruction, MemorySection,
    MemoryType, Module, TypeSection, ValType,
};
use wasm_host::{
    Compiled, Host, RpcCallOutcome, RpcHub, RpcProvider, RpcRequest, WasmServiceProvider, validate,
};

struct RelayProvider {
    mod_index: u32,
    mod_id: String,
    next_interface: Option<String>,
    fuel_cost: u64,
}

impl RpcProvider for RelayProvider {
    fn mod_index(&self) -> u32 {
        self.mod_index
    }

    fn mod_id(&self) -> &str {
        &self.mod_id
    }

    fn call_read_only(&mut self, req: RpcRequest<'_>, hub: &RpcHub) -> RpcCallOutcome {
        if let Some(next) = &self.next_interface {
            let mut rem = req.fuel_budget;
            let mut child = hub.call(
                self.mod_index,
                &mut rem,
                next,
                req.method_id,
                req.payload,
                req.now_ms,
                req.tick,
            );
            child.fuel_consumed = child.fuel_consumed.saturating_add(self.fuel_cost);
            return child;
        }
        let mut out = req.payload.to_vec();
        out.push(self.mod_index as u8);
        RpcCallOutcome {
            status: RPC_OK,
            payload: out,
            fuel_consumed: self.fuel_cost,
        }
    }
}

/// Builds a minimal valid ABI v6 WASM service provider with `memory_pages` (64 KiB each).
/// `kjk_service_call` echoes request length + writes 4-byte `0x12345678` response payload.
fn build_abi_v6_service_wasm(memory_pages: u64) -> Vec<u8> {
    let mut m = Module::new();
    let mut types = TypeSection::new();
    types.ty().function([], []); // 0: init_post_load
    types.ty().function([], [ValType::I32]); // 1: io_buffer / service_io_buffer / kjk_abi_version
    types.ty().function(
        [ValType::I32, ValType::I32, ValType::I32, ValType::I32],
        [ValType::I32],
    ); // 2: kjk_service_call
    m.section(&types);

    let mut funcs = FunctionSection::new();
    funcs.function(0); // 0: init_post_load
    funcs.function(1); // 1: io_buffer
    funcs.function(1); // 2: kjk_abi_version
    funcs.function(1); // 3: service_io_buffer
    funcs.function(2); // 4: kjk_service_call
    m.section(&funcs);

    let mut mems = MemorySection::new();
    mems.memory(MemoryType {
        minimum: memory_pages,
        maximum: Some(memory_pages),
        memory64: false,
        shared: false,
        page_size_log2: None,
    });
    m.section(&mems);

    let mut exports = ExportSection::new();
    exports.export("memory", ExportKind::Memory, 0);
    exports.export("init_post_load", ExportKind::Func, 0);
    exports.export("io_buffer", ExportKind::Func, 1);
    exports.export("kjk_abi_version", ExportKind::Func, 2);
    exports.export("service_io_buffer", ExportKind::Func, 3);
    exports.export("kjk_service_call", ExportKind::Func, 4);
    m.section(&exports);

    let mut code = CodeSection::new();
    // 0: init_post_load()
    let mut f0 = Function::new([]);
    f0.instruction(&Instruction::End);
    code.function(&f0);

    // 1: io_buffer() -> 1024
    let mut f1 = Function::new([]);
    f1.instruction(&Instruction::I32Const(1024));
    f1.instruction(&Instruction::End);
    code.function(&f1);

    // 2: kjk_abi_version() -> 6
    let mut f2 = Function::new([]);
    f2.instruction(&Instruction::I32Const(ABI_VERSION as i32));
    f2.instruction(&Instruction::End);
    code.function(&f2);

    // 3: service_io_buffer() -> 8192
    let mut f3 = Function::new([]);
    f3.instruction(&Instruction::I32Const(8192));
    f3.instruction(&Instruction::End);
    code.function(&f3);

    // 4: kjk_service_call(in_ptr, in_len, out_ptr, out_len) -> 0
    // Writes status=0 at out_ptr+0, resp_len=4 at out_ptr+4, payload=0x12345678 at out_ptr+64.
    let mut f4 = Function::new([]);
    f4.instruction(&Instruction::LocalGet(2));
    f4.instruction(&Instruction::I32Const(0));
    f4.instruction(&Instruction::I32Store(wasm_encoder::MemArg {
        offset: 0,
        align: 2,
        target: wasm_encoder::MemArgTarget::Memory(0),
        ordering: None,
    }));
    f4.instruction(&Instruction::LocalGet(2));
    f4.instruction(&Instruction::I32Const(4));
    f4.instruction(&Instruction::I32Store(wasm_encoder::MemArg {
        offset: 4,
        align: 2,
        target: wasm_encoder::MemArgTarget::Memory(0),
        ordering: None,
    }));
    f4.instruction(&Instruction::LocalGet(2));
    f4.instruction(&Instruction::I32Const(0x1234_5678));
    f4.instruction(&Instruction::I32Store(wasm_encoder::MemArg {
        offset: 64,
        align: 2,
        target: wasm_encoder::MemArgTarget::Memory(0),
        ordering: None,
    }));
    f4.instruction(&Instruction::I32Const(0));
    f4.instruction(&Instruction::End);
    code.function(&f4);

    m.section(&code);
    m.finish()
}

#[test]
fn rpc_hub_cycle_depth_limit_and_fuel_budget() {
    approved_tests::init_stage_plugins();
    let hub = RpcHub::new();

    // Chain of 5 services: B(1) -> C(2) -> D(3) -> E(4) -> F(5)
    hub.register(
        "kjk.b@1",
        Box::new(RelayProvider {
            mod_index: 1,
            mod_id: "b".into(),
            next_interface: Some("kjk.c@1".into()),
            fuel_cost: 100,
        }),
    );
    hub.register(
        "kjk.c@1",
        Box::new(RelayProvider {
            mod_index: 2,
            mod_id: "c".into(),
            next_interface: Some("kjk.d@1".into()),
            fuel_cost: 100,
        }),
    );
    hub.register(
        "kjk.d@1",
        Box::new(RelayProvider {
            mod_index: 3,
            mod_id: "d".into(),
            next_interface: Some("kjk.e@1".into()),
            fuel_cost: 100,
        }),
    );
    hub.register(
        "kjk.e@1",
        Box::new(RelayProvider {
            mod_index: 4,
            mod_id: "e".into(),
            next_interface: None,
            fuel_cost: 100,
        }),
    );

    // 1. Depth 4 (caller 0 -> B -> C -> D -> E) SUCCEEDS!
    let mut fuel = 500_000u64;
    let res = hub.call(0, &mut fuel, "kjk.b@1", 1, &[42], 1000, 10);
    assert_eq!(res.status, RPC_OK);
    assert_eq!(res.payload, vec![42, 4]);
    assert_eq!(res.fuel_consumed, 400);
    assert_eq!(fuel, 500_000 - 400);

    // 2. Depth 5 (caller 0 -> B -> C -> D -> E2 -> F) returns RPC_ERR_DEPTH_LIMIT (-3)!
    hub.register(
        "kjk.e@1",
        Box::new(RelayProvider {
            mod_index: 4,
            mod_id: "e".into(),
            next_interface: Some("kjk.f@1".into()),
            fuel_cost: 100,
        }),
    );
    hub.register(
        "kjk.f@1",
        Box::new(RelayProvider {
            mod_index: 5,
            mod_id: "f".into(),
            next_interface: None,
            fuel_cost: 100,
        }),
    );
    let mut fuel5 = 500_000u64;
    let res5 = hub.call(0, &mut fuel5, "kjk.b@1", 1, &[42], 1000, 10);
    assert_eq!(res5.status, RPC_ERR_DEPTH_LIMIT);

    // 3. Direct self-call (1 -> kjk.b@1) and indirect cycle (10 -> 11 -> 10) return RPC_ERR_CYCLE (-4)!
    let mut fuel_self = 500_000u64;
    let self_res = hub.call(1, &mut fuel_self, "kjk.b@1", 1, &[], 0, 0);
    assert_eq!(self_res.status, RPC_ERR_CYCLE);

    hub.register(
        "kjk.cyc_a@1",
        Box::new(RelayProvider {
            mod_index: 10,
            mod_id: "cyc_a".into(),
            next_interface: Some("kjk.cyc_b@1".into()),
            fuel_cost: 10,
        }),
    );
    hub.register(
        "kjk.cyc_b@1",
        Box::new(RelayProvider {
            mod_index: 11,
            mod_id: "cyc_b".into(),
            next_interface: Some("kjk.cyc_a@1".into()),
            fuel_cost: 10,
        }),
    );
    let mut fuel_cyc = 500_000u64;
    let cyc_res = hub.call(99, &mut fuel_cyc, "kjk.cyc_a@1", 1, &[], 0, 0);
    assert_eq!(cyc_res.status, RPC_ERR_CYCLE);

    // 4. Caller with <= 2,000 fuel remaining gets RPC_ERR_OUT_OF_FUEL (-8).
    let mut low_fuel = 2_000u64;
    let low_res = hub.call(0, &mut low_fuel, "kjk.f@1", 1, &[], 0, 0);
    assert_eq!(low_res.status, RPC_ERR_OUT_OF_FUEL);

    // 5. Fuel cap is bounded by RPC_CALL_FUEL_CAP (250,000).
    let mut huge_fuel = 1_000_000u64;
    let ok_f = hub.call(0, &mut huge_fuel, "kjk.f@1", 1, &[7], 0, 0);
    assert_eq!(ok_f.status, RPC_OK);
    assert!(ok_f.fuel_consumed <= RPC_CALL_FUEL_CAP);
}

#[test]
fn wasm_abi_v6_service_provider_executes_and_enforces_128kib_image_cap() {
    approved_tests::init_stage_plugins();
    let host = Host::new().expect("wasmtime host");

    // 1. Valid 2-page (128 KiB) ABI v6 service provider loads and runs deterministically!
    let ok_wasm = build_abi_v6_service_wasm(2);
    let validated = validate("svc_ok", &ok_wasm).expect("validate ABI v6 service");
    let compiled = Compiled::new(&host, &validated, &[]).expect("compile");
    let provider = WasmServiceProvider::from_compiled(7, &compiled).expect("<= 128 KiB allowed");
    assert_eq!(provider.image_memory_len(), 131_072);

    let hub = RpcHub::new();
    hub.register("kjk.echo@1", Box::new(provider));
    let mut fuel = 500_000u64;
    let out1 = hub.call(0, &mut fuel, "kjk.echo@1", 1, &[1, 2, 3], 1000, 1);
    let mut fuel2 = 500_000u64;
    let out2 = hub.call(0, &mut fuel2, "kjk.echo@1", 1, &[1, 2, 3], 1000, 1);
    assert_eq!(out1.status, RPC_OK);
    assert_eq!(out1.payload, 0x1234_5678u32.to_le_bytes().to_vec());
    assert_eq!(
        out1, out2,
        "WASM service RPC must be bit-exact deterministic"
    );
    assert!(out1.fuel_consumed > 0);

    // 2. Oversized 3-page (192 KiB > 128 KiB) provider is REJECTED at load time!
    let big_wasm = build_abi_v6_service_wasm(3);
    let validated_big = validate("svc_big", &big_wasm).expect("validate 3-page module");
    let compiled_big = Compiled::new(&host, &validated_big, &[]).expect("compile");
    let err = WasmServiceProvider::from_compiled(8, &compiled_big)
        .err()
        .expect("provider > 128 KiB MUST be rejected");
    assert!(
        err.to_string().contains("131072"),
        "unexpected error: {err}"
    );
}
