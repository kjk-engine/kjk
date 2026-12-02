use std::hint::black_box;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use kjk_abi::{ActorCombat, DAMAGE_TYPES, DamageEvent, apply_damage_events, step_combat_effects_slice};
use wasmtime::component::{Component, InstancePre as CompInstancePre, Linker as CompLinker};
use wasmtime::{
    Caller, Config, Engine, Extern, Global, InstanceAllocationStrategy, InstancePre, LinearMemory,
    Linker, Memory, MemoryCreator, MemoryType, Module, Mutability, PoolingAllocationConfig, Ref,
    Store, Table, TypedFunc, Val,
};

use crate::scenarios::{as_bytes, digest_actors, hex_short, make_actors, median_p95_us};

mod wit_bindings {
    wasmtime::component::bindgen!({
        world: "combat-core",
        path: "../../wit/combat.wit",
    });
}

pub struct HostState;

impl wit_bindings::kjk::combat::types::Host for HostState {}

impl wit_bindings::kjk::combat::host_trig::Host for HostState {
    fn sin_cos_deg(&mut self, deg: f32) -> (f32, f32) {
        collision::trig::sin_cos_deg(deg)
    }

    fn atan2_deg(&mut self, y: f32, x: f32) -> f32 {
        collision::trig::atan2_deg(y, x)
    }
}

pub struct CompileLoadBench {
    pub core_wasm_bytes: usize,
    pub core_cwasm_bytes: usize,
    pub core_compile_ms: f64,
    pub core_deserialize_ms: f64,
    pub wit_component_bytes: usize,
    pub wit_cwasm_bytes: usize,
    pub wit_compile_ms: f64,
    pub wit_deserialize_ms: f64,
}

#[derive(Clone, Copy)]
pub enum ResetKind {
    NoResetReuse,
    InitialImageMemcpy,
    CompletePostInitReset,
    MemoryCreatorRecycled,
    FreshInstancePooling,
    FreshInstanceDefault,
}

impl ResetKind {
    pub fn label(self) -> &'static str {
        match self {
            ResetKind::NoResetReuse => "Batched WASM (no reset, reuse instance)",
            ResetKind::InitialImageMemcpy => "Batched WASM (post-init memcpy reset only)",
            ResetKind::CompletePostInitReset => "Batched WASM (post-init mem+global+table)",
            ResetKind::MemoryCreatorRecycled => "Batched WASM (MemoryCreator recycled vec)",
            ResetKind::FreshInstancePooling => "Batched WASM (fresh InstancePre, pooling)",
            ResetKind::FreshInstanceDefault => "Batched WASM (fresh InstancePre, default)",
        }
    }
}

struct RecycledVecMemory {
    buf: Vec<u8>,
    pool: Arc<Mutex<Vec<Vec<u8>>>>,
    size: usize,
}

impl Drop for RecycledVecMemory {
    fn drop(&mut self) {
        let buf = core::mem::take(&mut self.buf);
        if let Ok(mut guard) = self.pool.lock() {
            guard.push(buf);
        }
    }
}

unsafe impl LinearMemory for RecycledVecMemory {
    fn byte_size(&self) -> usize {
        self.size
    }

    fn byte_capacity(&self) -> usize {
        self.buf.len()
    }

    fn grow_to(&mut self, new_size: usize) -> wasmtime::Result<()> {
        if new_size > self.buf.len() {
            self.buf.resize(new_size, 0);
        } else if new_size > self.size {
            self.buf[self.size..new_size].fill(0);
        }
        self.size = new_size;
        Ok(())
    }

    fn as_ptr(&self) -> *mut u8 {
        self.buf.as_ptr() as *mut u8
    }
}

struct HostVecMemoryCreator {
    pool: Arc<Mutex<Vec<Vec<u8>>>>,
}

unsafe impl MemoryCreator for HostVecMemoryCreator {
    fn new_memory(
        &self,
        _ty: MemoryType,
        minimum: usize,
        maximum: Option<usize>,
        _reserved_size_in_bytes: Option<usize>,
        _guard_size_in_bytes: usize,
    ) -> Result<Box<dyn LinearMemory>, String> {
        let cap = maximum.unwrap_or(minimum).max(minimum);
        let mut buf = self
            .pool
            .lock()
            .ok()
            .and_then(|mut g| g.pop())
            .unwrap_or_else(|| vec![0u8; cap]);
        if buf.len() < cap {
            buf.resize(cap, 0);
        }
        buf[..minimum].fill(0);
        Ok(Box::new(RecycledVecMemory {
            buf,
            pool: Arc::clone(&self.pool),
            size: minimum,
        }))
    }
}

pub struct VariantBench {
    pub name: String,
    pub median_us: f64,
    pub p95_us: f64,
    pub rollback_50_median_ms: f64,
    pub rollback_50_p95_ms: f64,
    pub digest: [u8; 32],
    pub bit_exact: bool,
    pub memory_bytes: usize,
}

pub struct StatelessnessReport {
    pub ref_reset_digest: [u8; 32],
    pub rollback_reset_digest: [u8; 32],
    pub ref_no_reset_digest: [u8; 32],
    pub rollback_no_reset_digest: [u8; 32],
    pub native_ref_digest: [u8; 32],
    pub leak_counter_no_reset: u32,
    pub leak_counter_with_reset: u32,
}

pub fn build_core_engine_with_strategy(
    consume_fuel: bool,
    nan_canonicalization: bool,
    reset_kind: ResetKind,
) -> Engine {
    let mut cfg = Config::new();
    cfg.consume_fuel(consume_fuel);
    cfg.cranelift_nan_canonicalization(nan_canonicalization);
    match reset_kind {
        ResetKind::FreshInstancePooling => {
            let mut pool = PoolingAllocationConfig::default();
            pool.total_memories(64);
            pool.max_memory_size(4 * 1024 * 1024);
            cfg.allocation_strategy(InstanceAllocationStrategy::Pooling(pool));
        }
        ResetKind::MemoryCreatorRecycled => {
            cfg.memory_reservation(0);
            cfg.memory_guard_size(0);
            cfg.memory_init_cow(false);
            cfg.with_host_memory(Arc::new(HostVecMemoryCreator {
                pool: Arc::new(Mutex::new(Vec::new())),
            }));
        }
        _ => {}
    }
    Engine::new(&cfg).expect("wasmtime core engine")
}

pub fn build_core_engine(consume_fuel: bool, nan_canonicalization: bool, pooling: bool) -> Engine {
    build_core_engine_with_strategy(
        consume_fuel,
        nan_canonicalization,
        if pooling {
            ResetKind::FreshInstancePooling
        } else {
            ResetKind::InitialImageMemcpy
        },
    )
}

pub fn build_wit_engine(consume_fuel: bool, nan_canonicalization: bool) -> Engine {
    let mut cfg = Config::new();
    cfg.wasm_component_model(true);
    cfg.consume_fuel(consume_fuel);
    cfg.cranelift_nan_canonicalization(nan_canonicalization);
    Engine::new(&cfg).expect("wasmtime wit engine")
}

pub fn make_core_linker(engine: &Engine) -> Linker<HostState> {
    let mut linker = Linker::new(engine);
    linker
        .func_wrap(
            "env",
            "host_sin_cos_deg",
            |_caller: Caller<'_, HostState>, deg: f32| -> u64 {
                let (s, c) = collision::trig::sin_cos_deg(deg);
                u64::from(s.to_bits()) | (u64::from(c.to_bits()) << 32)
            },
        )
        .expect("wrap host_sin_cos_deg");
    linker
        .func_wrap(
            "env",
            "host_atan2_deg",
            |_caller: Caller<'_, HostState>, y: f32, x: f32| -> f32 {
                collision::trig::atan2_deg(y, x)
            },
        )
        .expect("wrap host_atan2_deg");
    linker
}

pub fn encode_wit_component(core_wit_wasm: &[u8]) -> Vec<u8> {
    wit_component::ComponentEncoder::default()
        .module(core_wit_wasm)
        .expect("wit-component module")
        .validate(true)
        .encode()
        .expect("wit-component encode")
}

pub fn bench_compile_and_cwasm(
    core_wasm_path: &Path,
    wit_core_wasm_path: &Path,
) -> (CompileLoadBench, Vec<u8>, Vec<u8>) {
    let core_bytes = std::fs::read(core_wasm_path).expect("read kjk_combat_core.wasm");
    let wit_core_bytes = std::fs::read(wit_core_wasm_path).expect("read kjk_combat_wit.wasm");
    let wit_comp_bytes = encode_wit_component(&wit_core_bytes);

    let core_engine = build_core_engine(true, true, false);
    let t0 = Instant::now();
    let core_mod = Module::new(&core_engine, &core_bytes).expect("compile core wasm");
    let core_compile_ms = t0.elapsed().as_secs_f64() * 1e3;
    let core_cwasm = core_mod.serialize().expect("serialize core cwasm");

    let t1 = Instant::now();
    let _deser_core = unsafe { Module::deserialize(&core_engine, &core_cwasm) }.expect("deser core");
    let core_deserialize_ms = t1.elapsed().as_secs_f64() * 1e3;

    let wit_engine = build_wit_engine(true, true);
    let t2 = Instant::now();
    let wit_comp = Component::new(&wit_engine, &wit_comp_bytes).expect("compile wit component");
    let wit_compile_ms = t2.elapsed().as_secs_f64() * 1e3;
    let wit_cwasm = wit_comp.serialize().expect("serialize wit cwasm");

    let t3 = Instant::now();
    let _deser_wit =
        unsafe { Component::deserialize(&wit_engine, &wit_cwasm) }.expect("deser wit");
    let wit_deserialize_ms = t3.elapsed().as_secs_f64() * 1e3;

    let bench = CompileLoadBench {
        core_wasm_bytes: core_bytes.len(),
        core_cwasm_bytes: core_cwasm.len(),
        core_compile_ms,
        core_deserialize_ms,
        wit_component_bytes: wit_comp_bytes.len(),
        wit_cwasm_bytes: wit_cwasm.len(),
        wit_compile_ms,
        wit_deserialize_ms,
    };
    (bench, core_cwasm, wit_cwasm)
}

pub fn run_native_step(actors: &mut [ActorCombat], events_buf: &mut [DamageEvent], tick: u32) {
    let now_ms = u64::from(tick) * kjk_abi::DT_MS;
    let emitted = step_combat_effects_slice(
        actors,
        now_ms,
        tick,
        events_buf,
        collision::trig::sin_cos_deg,
        collision::trig::atan2_deg,
    );
    apply_damage_events(actors, &events_buf[..emitted]);
}

pub fn bench_native(actor_count: usize, ticks: usize, reps: usize) -> VariantBench {
    let mut events_buf = vec![zero_event(); actor_count * 2 + 16];

    // Warmup + reference digest
    let mut warm = make_actors(actor_count);
    for t in 1..=(ticks as u32) {
        run_native_step(&mut warm, &mut events_buf, t);
    }
    let ref_digest = digest_actors(&warm);

    let mut samples = Vec::with_capacity(reps);
    for _ in 0..reps {
        let mut actors = make_actors(actor_count);
        let start = Instant::now();
        for t in 1..=(ticks as u32) {
            run_native_step(&mut actors, &mut events_buf, t);
        }
        black_box(&actors);
        samples.push((start.elapsed().as_secs_f64() * 1e6) / ticks as f64);
    }
    let (median_us, p95_us) = median_p95_us(&mut samples);

    // 50-tick rollback benchmark
    let snap = make_actors(actor_count);
    let mut rb_samples = Vec::with_capacity(reps);
    for _ in 0..reps {
        let start = Instant::now();
        let mut actors = snap.clone();
        for t in 1..=50u32 {
            run_native_step(&mut actors, &mut events_buf, t);
        }
        black_box(&actors);
        rb_samples.push(start.elapsed().as_secs_f64() * 1e3);
    }
    let (rollback_50_median_ms, rollback_50_p95_ms) = median_p95_us(&mut rb_samples);

    VariantBench {
        name: "Native Rust baseline".to_string(),
        median_us,
        p95_us,
        rollback_50_median_ms,
        rollback_50_p95_ms,
        digest: ref_digest,
        bit_exact: true,
        memory_bytes: actor_count * core::mem::size_of::<ActorCombat>(),
    }
}

struct CoreInstanceHandle {
    store: Store<HostState>,
    memory: Memory,
    actors_offset: usize,
    events_offset: usize,
    step_fn: TypedFunc<(u32, u64, u32, u32), u32>,
    leak_fn: TypedFunc<(), u32>,
    clean_image: Vec<u8>,
    clean_globals: Vec<(Global, Val)>,
    clean_tables: Vec<(Table, Vec<Ref>)>,
}

impl CoreInstanceHandle {
    fn new(engine: &Engine, pre: &InstancePre<HostState>, consume_fuel: bool) -> Self {
        let mut store = Store::new(engine, HostState);
        if consume_fuel {
            store.set_fuel(10_000_000).expect("set fuel");
        }
        let inst = pre.instantiate(&mut store).expect("instantiate core");
        let memory = inst.get_memory(&mut store, "memory").expect("memory export");
        // Run one-time guest initialization BEFORE capturing the reset baseline!
        let init_magic = inst
            .get_typed_func::<(), u32>(&mut store, "init_post_load")
            .expect("init_post_load")
            .call(&mut store, ())
            .expect("call init_post_load");
        assert_eq!(init_magic, 0x4B4A_4B38, "post-init magic mismatch");
        let actors_ptr = inst
            .get_typed_func::<(), u32>(&mut store, "actors_ptr")
            .expect("actors_ptr")
            .call(&mut store, ())
            .expect("call actors_ptr") as usize;
        let events_ptr = inst
            .get_typed_func::<(), u32>(&mut store, "events_ptr")
            .expect("events_ptr")
            .call(&mut store, ())
            .expect("call events_ptr") as usize;
        let step_fn = inst
            .get_typed_func::<(u32, u64, u32, u32), u32>(&mut store, "step_combat_batch")
            .expect("step_combat_batch");
        let leak_fn = inst
            .get_typed_func::<(), u32>(&mut store, "hidden_leak_value")
            .expect("hidden_leak_value");

        let mut clean_globals = Vec::new();
        let mut clean_tables = Vec::new();
        let mut exported_items: Vec<(String, Extern)> = inst
            .exports(&mut store)
            .map(|e| (e.name().to_string(), e.into_extern()))
            .collect();
        exported_items.sort_by(|a, b| a.0.cmp(&b.0));
        for (_name, ext) in exported_items {
            match ext {
                Extern::Global(g) => {
                    if g.ty(&store).mutability() == Mutability::Var {
                        let val = g.get(&mut store);
                        clean_globals.push((g, val));
                    }
                }
                Extern::Table(t) => {
                    let sz = t.size(&store);
                    let mut elems = Vec::with_capacity(sz as usize);
                    for i in 0..sz {
                        elems.push(t.get(&mut store, i).expect("table get"));
                    }
                    clean_tables.push((t, elems));
                }
                _ => {}
            }
        }

        let clean_image = memory.data(&store).to_vec();
        Self {
            store,
            memory,
            actors_offset: actors_ptr,
            events_offset: events_ptr,
            step_fn,
            leak_fn,
            clean_image,
            clean_globals,
            clean_tables,
        }
    }

    fn reset_to_clean_image(&mut self, reset_globals_tables: bool) {
        let data = self.memory.data_mut(&mut self.store);
        let len = self.clean_image.len().min(data.len());
        data[..len].copy_from_slice(&self.clean_image[..len]);
        if reset_globals_tables {
            for (g, val) in &self.clean_globals {
                g.set(&mut self.store, *val).expect("restore global");
            }
            for (t, elems) in &self.clean_tables {
                for (idx, elem) in elems.iter().enumerate() {
                    t.set(&mut self.store, idx as u64, elem.clone())
                        .expect("restore table slot");
                }
            }
        }
    }

    fn step_tick(
        &mut self,
        actors: &mut [ActorCombat],
        events_out: &mut [DamageEvent],
        tick: u32,
        consume_fuel: bool,
        reset_image: bool,
        reset_globals_tables: bool,
        leak_mode: u32,
    ) {
        if reset_image {
            self.reset_to_clean_image(reset_globals_tables);
        }
        if consume_fuel {
            self.store.set_fuel(10_000_000).expect("refuel");
        }
        let byte_len = core::mem::size_of_val(actors);
        let actors_bytes = as_bytes(actors);
        self.memory.data_mut(&mut self.store)[self.actors_offset..self.actors_offset + byte_len]
            .copy_from_slice(actors_bytes);

        let now_ms = u64::from(tick) * kjk_abi::DT_MS;
        let emitted = self
            .step_fn
            .call(&mut self.store, (actors.len() as u32, now_ms, tick, leak_mode))
            .expect("call step_combat_batch") as usize;

        let mem = self.memory.data(&self.store);
        unsafe {
            let dst = core::slice::from_raw_parts_mut(actors.as_mut_ptr() as *mut u8, byte_len);
            dst.copy_from_slice(&mem[self.actors_offset..self.actors_offset + byte_len]);
        }
        let ev_count = emitted.min(events_out.len());
        let ev_bytes = ev_count * core::mem::size_of::<DamageEvent>();
        unsafe {
            let dst =
                core::slice::from_raw_parts_mut(events_out.as_mut_ptr() as *mut u8, ev_bytes);
            dst.copy_from_slice(&mem[self.events_offset..self.events_offset + ev_bytes]);
        }
        apply_damage_events(actors, &events_out[..ev_count]);
    }
}

pub fn bench_wasm_batched(
    core_wasm_bytes: &[u8],
    cwasm_bytes: &[u8],
    actor_count: usize,
    ticks: usize,
    reps: usize,
    consume_fuel: bool,
    nan_canon: bool,
    reset_kind: ResetKind,
    native_ref: &[u8; 32],
) -> VariantBench {
    let engine = build_core_engine_with_strategy(consume_fuel, nan_canon, reset_kind);
    let module = if consume_fuel
        && nan_canon
        && !matches!(reset_kind, ResetKind::MemoryCreatorRecycled)
    {
        unsafe { Module::deserialize(&engine, cwasm_bytes) }.expect("deserialize core")
    } else {
        Module::new(&engine, core_wasm_bytes).expect("compile core variant")
    };
    let linker = make_core_linker(&engine);
    let pre = linker.instantiate_pre(&module).expect("instantiate_pre core");

    let mut events_buf = vec![zero_event(); actor_count * 2 + 16];

    let mut run_once = |n_ticks: usize, actors: &mut [ActorCombat]| -> usize {
        let mut mem_bytes = 0usize;
        match reset_kind {
            ResetKind::NoResetReuse
            | ResetKind::InitialImageMemcpy
            | ResetKind::CompletePostInitReset => {
                let do_reset = !matches!(reset_kind, ResetKind::NoResetReuse);
                let do_globals_tables = matches!(reset_kind, ResetKind::CompletePostInitReset);
                let mut handle = CoreInstanceHandle::new(&engine, &pre, consume_fuel);
                mem_bytes = handle.clean_image.len();
                for t in 1..=(n_ticks as u32) {
                    handle.step_tick(
                        actors,
                        &mut events_buf,
                        t,
                        consume_fuel,
                        do_reset,
                        do_globals_tables,
                        0,
                    );
                }
            }
            ResetKind::FreshInstanceDefault
            | ResetKind::FreshInstancePooling
            | ResetKind::MemoryCreatorRecycled => {
                for t in 1..=(n_ticks as u32) {
                    let mut handle = CoreInstanceHandle::new(&engine, &pre, consume_fuel);
                    mem_bytes = handle.clean_image.len();
                    handle.step_tick(actors, &mut events_buf, t, consume_fuel, false, false, 0);
                }
            }
        }
        mem_bytes
    };

    // Warmup & digest
    let mut warm_actors = make_actors(actor_count);
    let mem_bytes = run_once(ticks, &mut warm_actors);
    let digest = digest_actors(&warm_actors);

    let mut samples = Vec::with_capacity(reps);
    for _ in 0..reps {
        let mut actors = make_actors(actor_count);
        let start = Instant::now();
        run_once(ticks, &mut actors);
        black_box(&actors);
        samples.push((start.elapsed().as_secs_f64() * 1e6) / ticks as f64);
    }
    let (median_us, p95_us) = median_p95_us(&mut samples);

    // 50-tick rollback benchmark (host snapshot clone + 50 ticks with reset policy)
    let snap = make_actors(actor_count);
    let mut rb_samples = Vec::with_capacity(reps);
    for _ in 0..reps {
        let start = Instant::now();
        let mut actors = snap.clone();
        run_once(50, &mut actors);
        black_box(&actors);
        rb_samples.push(start.elapsed().as_secs_f64() * 1e3);
    }
    let (rollback_50_median_ms, rollback_50_p95_ms) = median_p95_us(&mut rb_samples);

    let label = if !consume_fuel && !nan_canon {
        "Batched WASM (fuel=OFF, nan=OFF)".to_string()
    } else if consume_fuel && !nan_canon {
        "Batched WASM (fuel=ON, nan=OFF)".to_string()
    } else {
        reset_kind.label().to_string()
    };

    VariantBench {
        name: label,
        median_us,
        p95_us,
        rollback_50_median_ms,
        rollback_50_p95_ms,
        digest,
        bit_exact: digest == *native_ref,
        memory_bytes: mem_bytes,
    }
}

pub fn run_negative_statelessness_test(cwasm_bytes: &[u8], actor_count: usize) -> StatelessnessReport {
    let engine = build_core_engine(true, true, false);
    let module = unsafe { Module::deserialize(&engine, cwasm_bytes) }.expect("deserialize core");
    let linker = make_core_linker(&engine);
    let pre = linker.instantiate_pre(&module).expect("instantiate_pre core");
    let mut events_buf = vec![zero_event(); actor_count * 2 + 16];

    // Native reference 0..70
    let mut native_actors = make_actors(actor_count);
    for t in 1..=70u32 {
        run_native_step(&mut native_actors, &mut events_buf, t);
    }
    let native_ref_digest = digest_actors(&native_actors);

    // 1) WITH host-enforced per-tick linear-memory reset (even with leak_mode=1):
    // Clean run 0..70
    let mut handle_ref = CoreInstanceHandle::new(&engine, &pre, true);
    let mut actors_ref = make_actors(actor_count);
    for t in 1..=70u32 {
        handle_ref.step_tick(&mut actors_ref, &mut events_buf, t, true, true, true, 1);
    }
    let ref_reset_digest = digest_actors(&actors_ref);

    // Rollback run: 0..25 (save host snapshot at tick 20), restore tick 20, replay 20..70
    let mut handle_rb = CoreInstanceHandle::new(&engine, &pre, true);
    let mut actors_rb = make_actors(actor_count);
    let mut snap_20 = Vec::new();
    for t in 1..=25u32 {
        handle_rb.step_tick(&mut actors_rb, &mut events_buf, t, true, true, true, 1);
        if t == 20 {
            snap_20 = actors_rb.clone();
        }
    }
    actors_rb = snap_20;
    for t in 21..=70u32 {
        handle_rb.step_tick(&mut actors_rb, &mut events_buf, t, true, true, true, 1);
    }
    let rollback_reset_digest = digest_actors(&actors_rb);
    // Check leak counter after resetting back to initial image
    handle_rb.reset_to_clean_image(true);
    let leak_counter_with_reset = handle_rb
        .leak_fn
        .call(&mut handle_rb.store, ())
        .expect("leak_fn");

    // 2) WITHOUT per-tick linear-memory reset (leak_mode=1):
    let mut handle_no_ref = CoreInstanceHandle::new(&engine, &pre, true);
    let mut actors_no_ref = make_actors(actor_count);
    for t in 1..=70u32 {
        handle_no_ref.step_tick(&mut actors_no_ref, &mut events_buf, t, true, false, false, 1);
    }
    let ref_no_reset_digest = digest_actors(&actors_no_ref);

    let mut handle_no_rb = CoreInstanceHandle::new(&engine, &pre, true);
    let mut actors_no_rb = make_actors(actor_count);
    let mut snap_no_20 = Vec::new();
    for t in 1..=25u32 {
        handle_no_rb.step_tick(&mut actors_no_rb, &mut events_buf, t, true, false, false, 1);
        if t == 20 {
            snap_no_20 = actors_no_rb.clone();
        }
    }
    let leak_counter_no_reset = handle_no_rb
        .leak_fn
        .call(&mut handle_no_rb.store, ())
        .expect("leak_fn");
    actors_no_rb = snap_no_20;
    for t in 21..=70u32 {
        handle_no_rb.step_tick(&mut actors_no_rb, &mut events_buf, t, true, false, false, 1);
    }
    let rollback_no_reset_digest = digest_actors(&actors_no_rb);

    assert_eq!(
        ref_reset_digest, native_ref_digest,
        "reset run must match native even when guest attempts hidden static mutation"
    );
    assert_eq!(
        rollback_reset_digest, ref_reset_digest,
        "rollback replay with per-tick reset must converge 100% bit-exact"
    );
    assert_ne!(
        rollback_no_reset_digest, ref_no_reset_digest,
        "rollback replay WITHOUT per-tick reset must diverge due to leaked guest state"
    );
    assert_ne!(
        ref_no_reset_digest, native_ref_digest,
        "unreset hidden static must diverge from native reference"
    );

    let _ = hex_short; // keep used if needed
    StatelessnessReport {
        ref_reset_digest,
        rollback_reset_digest,
        ref_no_reset_digest,
        rollback_no_reset_digest,
        native_ref_digest,
        leak_counter_no_reset,
        leak_counter_with_reset,
    }
}

pub fn bench_wit_component(
    wit_cwasm_bytes: &[u8],
    actor_count: usize,
    ticks: usize,
    reps: usize,
    native_ref: &[u8; 32],
) -> VariantBench {
    let engine = build_wit_engine(true, true);
    let component = unsafe { Component::deserialize(&engine, wit_cwasm_bytes) }.expect("deser wit");
    let mut linker: CompLinker<HostState> = CompLinker::new(&engine);
    wit_bindings::CombatCore::add_to_linker(&mut linker, |state: &mut HostState| state)
        .expect("add host_trig to wit linker");
    let pre: CompInstancePre<HostState> = linker.instantiate_pre(&component).expect("wit pre");
    let bindings_pre = wit_bindings::CombatCorePre::new(pre).expect("CombatCorePre");

    let run_wit_ticks = |n_ticks: usize, actors: &mut [ActorCombat]| {
        let mut store = Store::new(&engine, HostState);
        store.set_fuel(100_000_000).expect("set fuel");
        let bindings = bindings_pre
            .instantiate(&mut store)
            .expect("instantiate wit");
        for t in 1..=(n_ticks as u32) {
            store.set_fuel(10_000_000).expect("refuel");
            let wit_in: Vec<wit_bindings::kjk::combat::types::ActorCombat> =
                actors.iter().copied().map(abi_to_wit).collect();
            let now_ms = u64::from(t) * kjk_abi::DT_MS;
            let (wit_out, wit_events) = bindings
                .call_step_batch(&mut store, &wit_in, now_ms, t)
                .expect("call step-batch");
            for (dst, src) in actors.iter_mut().zip(wit_out.into_iter()) {
                *dst = wit_to_abi(src);
            }
            let ev_abi: Vec<DamageEvent> = wit_events.into_iter().map(wit_event_to_abi).collect();
            apply_damage_events(actors, &ev_abi);
        }
    };

    let mut warm_actors = make_actors(actor_count);
    run_wit_ticks(ticks, &mut warm_actors);
    let digest = digest_actors(&warm_actors);

    let mut samples = Vec::with_capacity(reps);
    for _ in 0..reps {
        let mut actors = make_actors(actor_count);
        let start = Instant::now();
        run_wit_ticks(ticks, &mut actors);
        black_box(&actors);
        samples.push((start.elapsed().as_secs_f64() * 1e6) / ticks as f64);
    }
    let (median_us, p95_us) = median_p95_us(&mut samples);

    let snap = make_actors(actor_count);
    let mut rb_samples = Vec::with_capacity(reps);
    for _ in 0..reps {
        let start = Instant::now();
        let mut actors = snap.clone();
        run_wit_ticks(50, &mut actors);
        black_box(&actors);
        rb_samples.push(start.elapsed().as_secs_f64() * 1e3);
    }
    let (rollback_50_median_ms, rollback_50_p95_ms) = median_p95_us(&mut rb_samples);

    VariantBench {
        name: "WIT Component (`list<T>`, fuel=ON, nan=ON)".to_string(),
        median_us,
        p95_us,
        rollback_50_median_ms,
        rollback_50_p95_ms,
        digest,
        bit_exact: digest == *native_ref,
        memory_bytes: actor_count * core::mem::size_of::<ActorCombat>(),
    }
}

fn zero_event() -> DamageEvent {
    DamageEvent {
        attacker_id: 0,
        target_id: 0,
        raw_centi: 0,
        final_centi: 0,
        damage_type: 0,
        is_force: 0,
        bypass_guards: 0,
        cancelled: 0,
    }
}

fn abi_to_wit(a: ActorCombat) -> wit_bindings::kjk::combat::types::ActorCombat {
    use wit_bindings::kjk::combat::types;
    types::ActorCombat {
        id: a.id,
        target_idx: a.target_idx,
        x: a.x,
        y: a.y,
        vx: a.vx,
        vy: a.vy,
        yaw_deg: a.yaw_deg,
        move_scale: a.move_scale,
        hp: a.hp,
        fp: a.fp,
        max_hp: a.max_hp,
        effective_max_hp: a.effective_max_hp,
        party: a.party,
        race: a.race,
        level: a.level,
        actor_flags: a.flags,
        base_abilities: types::Abilities6 {
            s: a.base_abilities[0],
            d: a.base_abilities[1],
            c: a.base_abilities[2],
            i: a.base_abilities[3],
            w: a.base_abilities[4],
            ch: a.base_abilities[5],
        },
        base_saves: types::Saves3 {
            fort: a.base_saves[0],
            refl: a.base_saves[1],
            will: a.base_saves[2],
        },
        base_defence: a.base_defence,
        base_attack: a.base_attack,
        bab: a.bab,
        force_focus_tier: a.force_focus_tier,
        guards_immunity: types::GuardsI8 {
            t0: a.guards_immunity[0],
            t1: a.guards_immunity[1],
            t2: a.guards_immunity[2],
            t3: a.guards_immunity[3],
            t4: a.guards_immunity[4],
            t5: a.guards_immunity[5],
            t6: a.guards_immunity[6],
            t7: a.guards_immunity[7],
            t8: a.guards_immunity[8],
            t9: a.guards_immunity[9],
            t10: a.guards_immunity[10],
            t11: a.guards_immunity[11],
            t12: a.guards_immunity[12],
        },
        guards_resist: types::GuardsU8 {
            t0: a.guards_resist[0],
            t1: a.guards_resist[1],
            t2: a.guards_resist[2],
            t3: a.guards_resist[3],
            t4: a.guards_resist[4],
            t5: a.guards_resist[5],
            t6: a.guards_resist[6],
            t7: a.guards_resist[7],
            t8: a.guards_resist[8],
            t9: a.guards_resist[9],
            t10: a.guards_resist[10],
            t11: a.guards_resist[11],
            t12: a.guards_resist[12],
        },
        speed_level: a.speed_level,
        protect_level: a.protect_level,
        absorb_level: a.absorb_level,
        valor_level: a.valor_level,
        resist_level: a.resist_level,
        slow_level: a.slow_level,
        sapped_lost: a.sapped_lost,
        poison_immune: a.poison_immune,
        whirlwind_active: a.whirlwind_active,
        weapon_dice: a.weapon_dice,
        weapon_die: a.weapon_die,
        weapon_bonus: a.weapon_bonus,
        weapon_crit_mult: a.weapon_crit_mult,
        weapon_damage_types: a.weapon_damage_types,
        weapon_cadence_ms: a.weapon_cadence_ms,
        speed_until: a.speed_until,
        protect_until: a.protect_until,
        absorb_until: a.absorb_until,
        valor_until: a.valor_until,
        resist_until: a.resist_until,
        slow_until: a.slow_until,
        sapped_next_ms: a.sapped_next_ms,
        held_until: a.held_until,
        attack_cd_ms: a.attack_cd_ms,
        effective_defence: a.effective_defence,
        effective_attack: a.effective_attack,
        effective_saves: types::EffectiveSaves3 {
            fort: a.effective_saves[0],
            refl: a.effective_saves[1],
            will: a.effective_saves[2],
        },
        effective_extra_attacks: a.effective_extra_attacks,
        last_damage_centi: a.last_damage_centi,
        last_damage_type: a.last_damage_type,
    }
}

fn wit_to_abi(w: wit_bindings::kjk::combat::types::ActorCombat) -> ActorCombat {
    ActorCombat {
        id: w.id,
        target_idx: w.target_idx,
        x: w.x,
        y: w.y,
        vx: w.vx,
        vy: w.vy,
        yaw_deg: w.yaw_deg,
        move_scale: w.move_scale,
        hp: w.hp,
        fp: w.fp,
        max_hp: w.max_hp,
        effective_max_hp: w.effective_max_hp,
        party: w.party,
        race: w.race,
        level: w.level,
        flags: w.actor_flags,
        base_abilities: [
            w.base_abilities.s,
            w.base_abilities.d,
            w.base_abilities.c,
            w.base_abilities.i,
            w.base_abilities.w,
            w.base_abilities.ch,
        ],
        base_saves: [w.base_saves.fort, w.base_saves.refl, w.base_saves.will],
        base_defence: w.base_defence,
        base_attack: w.base_attack,
        bab: w.bab,
        force_focus_tier: w.force_focus_tier,
        guards_immunity: [
            w.guards_immunity.t0,
            w.guards_immunity.t1,
            w.guards_immunity.t2,
            w.guards_immunity.t3,
            w.guards_immunity.t4,
            w.guards_immunity.t5,
            w.guards_immunity.t6,
            w.guards_immunity.t7,
            w.guards_immunity.t8,
            w.guards_immunity.t9,
            w.guards_immunity.t10,
            w.guards_immunity.t11,
            w.guards_immunity.t12,
        ],
        guards_resist: [
            w.guards_resist.t0,
            w.guards_resist.t1,
            w.guards_resist.t2,
            w.guards_resist.t3,
            w.guards_resist.t4,
            w.guards_resist.t5,
            w.guards_resist.t6,
            w.guards_resist.t7,
            w.guards_resist.t8,
            w.guards_resist.t9,
            w.guards_resist.t10,
            w.guards_resist.t11,
            w.guards_resist.t12,
        ],
        speed_level: w.speed_level,
        protect_level: w.protect_level,
        absorb_level: w.absorb_level,
        valor_level: w.valor_level,
        resist_level: w.resist_level,
        slow_level: w.slow_level,
        sapped_lost: w.sapped_lost,
        poison_immune: w.poison_immune,
        whirlwind_active: w.whirlwind_active,
        weapon_dice: w.weapon_dice,
        weapon_die: w.weapon_die,
        weapon_bonus: w.weapon_bonus,
        weapon_crit_mult: w.weapon_crit_mult,
        weapon_damage_types: w.weapon_damage_types,
        weapon_cadence_ms: w.weapon_cadence_ms,
        speed_until: w.speed_until,
        protect_until: w.protect_until,
        absorb_until: w.absorb_until,
        valor_until: w.valor_until,
        resist_until: w.resist_until,
        slow_until: w.slow_until,
        sapped_next_ms: w.sapped_next_ms,
        held_until: w.held_until,
        attack_cd_ms: w.attack_cd_ms,
        effective_defence: w.effective_defence,
        effective_attack: w.effective_attack,
        effective_saves: [
            w.effective_saves.fort,
            w.effective_saves.refl,
            w.effective_saves.will,
        ],
        effective_extra_attacks: w.effective_extra_attacks,
        last_damage_centi: w.last_damage_centi,
        last_damage_type: w.last_damage_type,
        _pad: [0; 5],
    }
}

fn wit_event_to_abi(w: wit_bindings::kjk::combat::types::DamageEvent) -> DamageEvent {
    DamageEvent {
        attacker_id: w.attacker_id,
        target_id: w.target_id,
        raw_centi: w.raw_centi,
        final_centi: w.final_centi,
        damage_type: w.damage_type,
        is_force: w.is_force,
        bypass_guards: w.bypass_guards,
        cancelled: w.cancelled,
    }
}

// Keep DAMAGE_TYPES referenced so imports match cleanly
const _: usize = DAMAGE_TYPES;
