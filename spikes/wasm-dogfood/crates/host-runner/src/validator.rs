use std::collections::{BTreeMap, BTreeSet};

use wasm_encoder::{
    CodeSection, ConstExpr, DataSection, ElementSection, Elements, ExportKind, ExportSection,
    Function, FunctionSection, GlobalSection, GlobalType, Instruction, MemorySection, MemoryType,
    Module as EncModule, RefType, TableSection, TableType, TypeSection, ValType,
};
use wasmparser::{ExternalKind, Operator, Parser, Payload};
use wasmtime::{Engine, Global, Instance, Memory, Module, Ref, Store, Table, Val};

use crate::scenarios::hex_full;

#[derive(Debug, Clone)]
pub struct ModuleInventory {
    pub name: String,
    pub imported_globals: usize,
    pub defined_globals: Vec<(u32, bool, Option<String>)>, // (global_idx, mutable, export_name)
    pub imported_tables: usize,
    pub defined_tables: Vec<(u32, u64, Option<u64>, Option<String>)>, // (table_idx, min, max, export_name)
    pub mutating_global_sets: BTreeSet<u32>,
    pub mutating_table_ops: BTreeSet<u32>,
}

#[derive(Debug)]
pub struct ValidationViolation {
    pub unexported_mutable_globals: Vec<u32>,
    pub unexported_tables: Vec<u32>,
}

pub fn inspect_wasm_module(name: &str, bytes: &[u8]) -> ModuleInventory {
    let mut imported_globals = 0usize;
    let mut imported_tables = 0usize;
    let mut global_mutability: Vec<(u32, bool)> = Vec::new();
    let mut table_defs: Vec<(u32, u64, Option<u64>)> = Vec::new();
    let mut global_exports: BTreeMap<u32, String> = BTreeMap::new();
    let mut table_exports: BTreeMap<u32, String> = BTreeMap::new();
    let mut mutating_global_sets = BTreeSet::new();
    let mut mutating_table_ops = BTreeSet::new();

    for payload in Parser::new(0).parse_all(bytes) {
        let payload = payload.expect("valid wasm payload");
        match payload {
            Payload::ImportSection(reader) => {
                for imports in reader {
                    let count_ty = |ty: wasmparser::TypeRef, ig: &mut usize, it: &mut usize| match ty {
                        wasmparser::TypeRef::Global(_) => *ig += 1,
                        wasmparser::TypeRef::Table(_) => *it += 1,
                        _ => {}
                    };
                    match imports.expect("import") {
                        wasmparser::Imports::Single(_, imp) => {
                            count_ty(imp.ty, &mut imported_globals, &mut imported_tables);
                        }
                        wasmparser::Imports::Compact1 { items, .. } => {
                            for item in items {
                                let item = item.expect("compact1 item");
                                count_ty(item.ty, &mut imported_globals, &mut imported_tables);
                            }
                        }
                        wasmparser::Imports::Compact2 { ty, names, .. } => {
                            let n = names.into_iter().count();
                            match ty {
                                wasmparser::TypeRef::Global(_) => imported_globals += n,
                                wasmparser::TypeRef::Table(_) => imported_tables += n,
                                _ => {}
                            }
                        }
                    }
                }
            }
            Payload::GlobalSection(reader) => {
                for (i, g) in reader.into_iter().enumerate() {
                    let g = g.expect("global");
                    let idx = (imported_globals + i) as u32;
                    global_mutability.push((idx, g.ty.mutable));
                }
            }
            Payload::TableSection(reader) => {
                for (i, t) in reader.into_iter().enumerate() {
                    let t = t.expect("table");
                    let idx = (imported_tables + i) as u32;
                    table_defs.push((idx, t.ty.initial, t.ty.maximum));
                }
            }
            Payload::ExportSection(reader) => {
                for exp in reader {
                    let exp = exp.expect("export");
                    match exp.kind {
                        ExternalKind::Global => {
                            global_exports.insert(exp.index, exp.name.to_string());
                        }
                        ExternalKind::Table => {
                            table_exports.insert(exp.index, exp.name.to_string());
                        }
                        _ => {}
                    }
                }
            }
            Payload::CodeSectionEntry(body) => {
                let mut ops = body.get_operators_reader().expect("ops");
                while !ops.eof() {
                    match ops.read().expect("op") {
                        Operator::GlobalSet { global_index } => {
                            mutating_global_sets.insert(global_index);
                        }
                        Operator::TableSet { table } | Operator::TableGrow { table } => {
                            mutating_table_ops.insert(table);
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }

    let defined_globals = global_mutability
        .into_iter()
        .map(|(idx, mutable)| (idx, mutable, global_exports.get(&idx).cloned()))
        .collect();
    let defined_tables = table_defs
        .into_iter()
        .map(|(idx, min, max)| (idx, min, max, table_exports.get(&idx).cloned()))
        .collect();

    ModuleInventory {
        name: name.to_string(),
        imported_globals,
        defined_globals,
        imported_tables,
        defined_tables,
        mutating_global_sets,
        mutating_table_ops,
    }
}

/// Validates that a WASM module has no unexported mutable globals or unexported
/// mutable tables that could hide state past an in-place post-init reset.
/// `allow_unexported_stack_ptr_g0`: when true, allows global 0 (Rust's
/// `__stack_pointer`) if no `table.set`/`table.grow` mutates unexported tables.
pub fn validate_for_in_place_reset(
    inv: &ModuleInventory,
    allow_unexported_stack_ptr_g0: bool,
) -> Result<(), ValidationViolation> {
    let mut unexported_mutable_globals = Vec::new();
    for &(idx, mutable, ref exp) in &inv.defined_globals {
        if mutable && exp.is_none() {
            if allow_unexported_stack_ptr_g0 && idx == 0 {
                continue;
            }
            unexported_mutable_globals.push(idx);
        }
    }

    let mut unexported_tables = Vec::new();
    for &(idx, _, _, ref exp) in &inv.defined_tables {
        // In Rust `wasm32-unknown-unknown`, `call_indirect` uses an internal
        // `__indirect_function_table` (const `elem` segment, never written by
        // `table.set`/`table.grow`). Only tables written by `table.set`/`table.grow`
        // (or all unexported tables in strict mode) are mutable hidden state.
        if exp.is_none() && (!allow_unexported_stack_ptr_g0 || inv.mutating_table_ops.contains(&idx))
        {
            unexported_tables.push(idx);
        }
    }

    if unexported_mutable_globals.is_empty() && unexported_tables.is_empty() {
        Ok(())
    } else {
        Err(ValidationViolation {
            unexported_mutable_globals,
            unexported_tables,
        })
    }
}

/// Builds an adversarial WASM module in pure Rust via `wasm-encoder` that mutates:
/// 1) linear memory (`mem[4]`),
/// 2) a mutable `i32` global (`g_leak`), and
/// 3) a mutable `funcref` table slot (`tbl[0]`, swapped via `table.set` at tick == 5)
/// after `init_post_load()` sets `mem[0] = 0x4B4A_0001` and `g_leak = 10`.
pub fn build_adversarial_module(export_state: bool) -> Vec<u8> {
    let mut module = EncModule::new();

    // Type section:
    // 0: (i32) -> i32  [indirect targets + step signature helpers]
    // 1: () -> ()      [init_post_load]
    // 2: (i32, i32) -> i32 [step_tick(acc, tick)]
    let mut types = TypeSection::new();
    types.ty().function([ValType::I32], [ValType::I32]);
    types.ty().function([], []);
    types.ty().function([ValType::I32, ValType::I32], [ValType::I32]);
    module.section(&types);

    // Function section:
    // 0: fn_add1 (type 0)
    // 1: fn_mul3 (type 0)
    // 2: init_post_load (type 1)
    // 3: step_tick (type 2)
    let mut funcs = FunctionSection::new();
    funcs.function(0);
    funcs.function(0);
    funcs.function(1);
    funcs.function(2);
    module.section(&funcs);

    // Table section: table 0 of 2 funcrefs
    let mut tables = TableSection::new();
    tables.table(TableType {
        element_type: RefType::FUNCREF,
        table64: false,
        minimum: 2,
        maximum: Some(2),
        shared: false,
    });
    module.section(&tables);

    // Memory section: 1 page (64 KiB)
    let mut mems = MemorySection::new();
    mems.memory(MemoryType {
        minimum: 1,
        maximum: Some(1),
        memory64: false,
        shared: false,
        page_size_log2: None,
    });
    module.section(&mems);

    // Global section: global 0 (mut i32, initial 0)
    let mut globals = GlobalSection::new();
    globals.global(
        GlobalType {
            val_type: ValType::I32,
            mutable: true,
            shared: false,
        },
        &ConstExpr::i32_const(0),
    );
    module.section(&globals);

    // Export section
    let mut exports = ExportSection::new();
    exports.export("memory", ExportKind::Memory, 0);
    exports.export("init_post_load", ExportKind::Func, 2);
    exports.export("step_tick", ExportKind::Func, 3);
    if export_state {
        exports.export("g_leak", ExportKind::Global, 0);
        exports.export("tbl", ExportKind::Table, 0);
    }
    module.section(&exports);

    // Element section: populate tbl[0..2] = [func 0 (fn_add1), func 1 (fn_mul3)]
    let mut elems = ElementSection::new();
    elems.active(
        Some(0),
        &ConstExpr::i32_const(0),
        Elements::Functions(std::borrow::Cow::Borrowed(&[0u32, 1u32])),
    );
    module.section(&elems);

    // Code section
    let mut codes = CodeSection::new();

    // func 0: fn_add1(x) -> x + 1
    let mut f0 = Function::new([]);
    f0.instruction(&Instruction::LocalGet(0));
    f0.instruction(&Instruction::I32Const(1));
    f0.instruction(&Instruction::I32Add);
    f0.instruction(&Instruction::End);
    codes.function(&f0);

    // func 1: fn_mul3(x) -> x * 3 + 7
    let mut f1 = Function::new([]);
    f1.instruction(&Instruction::LocalGet(0));
    f1.instruction(&Instruction::I32Const(3));
    f1.instruction(&Instruction::I32Mul);
    f1.instruction(&Instruction::I32Const(7));
    f1.instruction(&Instruction::I32Add);
    f1.instruction(&Instruction::End);
    codes.function(&f1);

    // func 2: init_post_load(): mem[0] = 0x4B4A_0001; g_leak = 10;
    let mut f2 = Function::new([]);
    f2.instruction(&Instruction::I32Const(0));
    f2.instruction(&Instruction::I32Const(0x4B4A_0001));
    f2.instruction(&Instruction::I32Store(wasm_encoder::MemArg {
        offset: 0,
        align: 2,
        memory_index: 0,
    }));
    f2.instruction(&Instruction::I32Const(10));
    f2.instruction(&Instruction::GlobalSet(0));
    f2.instruction(&Instruction::End);
    codes.function(&f2);

    // func 3: step_tick(acc: i32, tick: i32) -> i32
    // locals: 2 = mem_bias, 3 = g_val, 4 = dispatch_val
    let mut f3 = Function::new([(3, ValType::I32)]);
    let mem4 = wasm_encoder::MemArg {
        offset: 4,
        align: 2,
        memory_index: 0,
    };
    let mem0 = wasm_encoder::MemArg {
        offset: 0,
        align: 2,
        memory_index: 0,
    };

    // mem_bias = mem[4]; mem[4] = mem_bias + 1
    f3.instruction(&Instruction::I32Const(0));
    f3.instruction(&Instruction::I32Load(mem4));
    f3.instruction(&Instruction::LocalTee(2));
    f3.instruction(&Instruction::I32Const(1));
    f3.instruction(&Instruction::I32Add);
    f3.instruction(&Instruction::I32Const(0));
    f3.instruction(&Instruction::LocalGet(2));
    f3.instruction(&Instruction::I32Const(1));
    f3.instruction(&Instruction::I32Add);
    f3.instruction(&Instruction::I32Store(mem4));
    f3.instruction(&Instruction::Drop);

    // g_val = g_leak; g_leak = g_val + 1
    f3.instruction(&Instruction::GlobalGet(0));
    f3.instruction(&Instruction::LocalTee(3));
    f3.instruction(&Instruction::I32Const(1));
    f3.instruction(&Instruction::I32Add);
    f3.instruction(&Instruction::GlobalSet(0));

    // dispatch_val = tbl[0](acc ^ tick)
    f3.instruction(&Instruction::LocalGet(0));
    f3.instruction(&Instruction::LocalGet(1));
    f3.instruction(&Instruction::I32Xor);
    f3.instruction(&Instruction::I32Const(0));
    f3.instruction(&Instruction::CallIndirect {
        type_index: 0,
        table_index: 0,
    });
    f3.instruction(&Instruction::LocalSet(4));

    // if tick == 5 { tbl[0] = tbl[1]; }
    f3.instruction(&Instruction::LocalGet(1));
    f3.instruction(&Instruction::I32Const(5));
    f3.instruction(&Instruction::I32Eq);
    f3.instruction(&Instruction::If(wasm_encoder::BlockType::Empty));
    f3.instruction(&Instruction::I32Const(0));
    f3.instruction(&Instruction::I32Const(1));
    f3.instruction(&Instruction::TableGet(0));
    f3.instruction(&Instruction::TableSet(0));
    f3.instruction(&Instruction::End);

    // return acc + mem_bias + g_val + dispatch_val + (mem[0] & 0xff)
    f3.instruction(&Instruction::LocalGet(0));
    f3.instruction(&Instruction::LocalGet(2));
    f3.instruction(&Instruction::I32Add);
    f3.instruction(&Instruction::LocalGet(3));
    f3.instruction(&Instruction::I32Add);
    f3.instruction(&Instruction::LocalGet(4));
    f3.instruction(&Instruction::I32Add);
    f3.instruction(&Instruction::I32Const(0));
    f3.instruction(&Instruction::I32Load(mem0));
    f3.instruction(&Instruction::I32Const(0xFF));
    f3.instruction(&Instruction::I32And);
    f3.instruction(&Instruction::I32Add);
    f3.instruction(&Instruction::End);
    codes.function(&f3);

    module.section(&codes);

    // Empty data section so memory is cleanly declared
    let datas = DataSection::new();
    module.section(&datas);

    module.finish()
}

pub struct PostInitSnapshot {
    pub memory: Vec<u8>,
    pub globals: Vec<(Global, Val)>,
    pub tables: Vec<(Table, Vec<Ref>)>,
}

impl PostInitSnapshot {
    pub fn capture(store: &mut Store<()>, instance: &Instance, memory: &Memory) -> Self {
        let mem_snapshot = memory.data(&*store).to_vec();
        let mut export_names: Vec<(String, Option<Global>, Option<Table>)> = Vec::new();
        for exp in instance.exports(&mut *store) {
            let name = exp.name().to_string();
            match exp.into_extern() {
                wasmtime::Extern::Global(g) => export_names.push((name, Some(g), None)),
                wasmtime::Extern::Table(t) => export_names.push((name, None, Some(t))),
                _ => {}
            }
        }
        // Sort canonically by export name
        export_names.sort_by(|a, b| a.0.cmp(&b.0));

        let mut globals = Vec::new();
        let mut tables = Vec::new();
        for (_, g_opt, t_opt) in export_names {
            if let Some(g) = g_opt {
                if g.ty(&*store).mutability() == wasmtime::Mutability::Var {
                    let val = g.get(&mut *store);
                    globals.push((g, val));
                }
            }
            if let Some(t) = t_opt {
                let sz = t.size(&*store);
                let mut elems = Vec::with_capacity(sz as usize);
                for idx in 0..sz {
                    elems.push(t.get(&mut *store, idx).expect("table get"));
                }
                tables.push((t, elems));
            }
        }

        Self {
            memory: mem_snapshot,
            globals,
            tables,
        }
    }

    pub fn restore_memory_only(&self, store: &mut Store<()>, memory: &Memory) {
        let data = memory.data_mut(store);
        let len = self.memory.len().min(data.len());
        data[..len].copy_from_slice(&self.memory[..len]);
    }

    pub fn restore_complete(&self, store: &mut Store<()>, memory: &Memory) {
        self.restore_memory_only(store, memory);
        for (g, val) in &self.globals {
            g.set(&mut *store, *val).expect("restore global");
        }
        for (t, elems) in &self.tables {
            for (idx, elem) in elems.iter().enumerate() {
                t.set(&mut *store, idx as u64, elem.clone())
                    .expect("restore table elem");
            }
        }
    }
}

pub struct GlobalTableLeakReport {
    pub unexported_rejected: bool,
    pub exported_accepted: bool,
    pub complete_reset_ref_digest: [u8; 32],
    pub complete_reset_rb_digest: [u8; 32],
    pub mem_only_reset_ref_digest: [u8; 32],
    pub mem_only_reset_rb_digest: [u8; 32],
    pub no_reset_rb_digest: [u8; 32],
}

pub fn run_global_table_leak_proof() -> GlobalTableLeakReport {
    let unexported_wasm = build_adversarial_module(false);
    let inv_unexported = inspect_wasm_module("adversarial_unexported", &unexported_wasm);
    let rej = validate_for_in_place_reset(&inv_unexported, false);
    let unexported_rejected = match rej {
        Err(v) => !v.unexported_mutable_globals.is_empty() && !v.unexported_tables.is_empty(),
        Ok(()) => false,
    };
    assert!(
        unexported_rejected,
        "strict validator MUST reject unexported mutable globals and unexported tables"
    );

    let exported_wasm = build_adversarial_module(true);
    let inv_exported = inspect_wasm_module("adversarial_exported", &exported_wasm);
    validate_for_in_place_reset(&inv_exported, false)
        .expect("exported adversarial module must pass validator");

    let mut cfg = wasmtime::Config::new();
    cfg.consume_fuel(true);
    cfg.cranelift_nan_canonicalization(true);
    let engine = Engine::new(&cfg).expect("engine");
    let module = Module::new(&engine, &exported_wasm).expect("compile adversarial wasm");

    #[derive(Clone, Copy)]
    enum Mode {
        CompleteReset,
        MemoryOnlyReset,
        NoReset,
    }

    let run_trace = |mode: Mode, do_rollback: bool| -> [u8; 32] {
        let mut store = Store::new(&engine, ());
        store.set_fuel(10_000_000).expect("fuel");
        let inst = Instance::new(&mut store, &module, &[]).expect("inst");
        let memory = inst.get_memory(&mut store, "memory").expect("mem");
        let init_fn = inst
            .get_typed_func::<(), ()>(&mut store, "init_post_load")
            .expect("init");
        let step_fn = inst
            .get_typed_func::<(i32, i32), i32>(&mut store, "step_tick")
            .expect("step_tick");

        // Run one-time initialization BEFORE capturing the post-init reset baseline!
        init_fn.call(&mut store, ()).expect("init_post_load");
        let snap = PostInitSnapshot::capture(&mut store, &inst, &memory);

        let mut trace_bytes = Vec::with_capacity(70 * 4);
        let mut acc = 17i32;
        let mut acc_at_20 = 0i32;
        let mut trace_len_at_20 = 0usize;

        let end_first = if do_rollback { 25 } else { 70 };
        for t in 1..=end_first {
            match mode {
                Mode::CompleteReset => snap.restore_complete(&mut store, &memory),
                Mode::MemoryOnlyReset => snap.restore_memory_only(&mut store, &memory),
                Mode::NoReset => {}
            }
            store.set_fuel(1_000_000).expect("refuel");
            acc = step_fn.call(&mut store, (acc, t)).expect("step");
            trace_bytes.extend_from_slice(&acc.to_le_bytes());
            if t == 20 {
                acc_at_20 = acc;
                trace_len_at_20 = trace_bytes.len();
            }
        }

        if do_rollback {
            acc = acc_at_20;
            trace_bytes.truncate(trace_len_at_20);
            for t in 21..=70 {
                match mode {
                    Mode::CompleteReset => snap.restore_complete(&mut store, &memory),
                    Mode::MemoryOnlyReset => snap.restore_memory_only(&mut store, &memory),
                    Mode::NoReset => {}
                }
                store.set_fuel(1_000_000).expect("refuel");
                acc = step_fn.call(&mut store, (acc, t)).expect("step");
                trace_bytes.extend_from_slice(&acc.to_le_bytes());
            }
        }

        *blake3::hash(&trace_bytes).as_bytes()
    };

    let complete_reset_ref_digest = run_trace(Mode::CompleteReset, false);
    let complete_reset_rb_digest = run_trace(Mode::CompleteReset, true);
    let mem_only_reset_ref_digest = run_trace(Mode::MemoryOnlyReset, false);
    let mem_only_reset_rb_digest = run_trace(Mode::MemoryOnlyReset, true);
    let no_reset_rb_digest = run_trace(Mode::NoReset, true);

    assert_eq!(
        complete_reset_ref_digest, complete_reset_rb_digest,
        "complete post-init reset (mem + globals + table) MUST converge 100% bit-exact"
    );
    assert_ne!(
        mem_only_reset_rb_digest, mem_only_reset_ref_digest,
        "memory-only reset MUST diverge when global & funcref table mutate across rollback"
    );
    assert_ne!(
        mem_only_reset_ref_digest, complete_reset_ref_digest,
        "memory-only reset leaks global+table state across ticks vs complete post-init reset"
    );

    let _ = hex_full;
    GlobalTableLeakReport {
        unexported_rejected,
        exported_accepted: true,
        complete_reset_ref_digest,
        complete_reset_rb_digest,
        mem_only_reset_ref_digest,
        mem_only_reset_rb_digest,
        no_reset_rb_digest,
    }
}
