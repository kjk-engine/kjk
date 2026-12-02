use std::hint::black_box;
use std::path::Path;
use std::time::Instant;

use kjk_abi::{
    ActorCombat, BleedEntry, CrushedEntry, DamageEvent, HOOK_AFTER_DAMAGE, HOOK_BEFORE_DAMAGE,
    HookDesc, PowerEffectDesc, apply_damage_events,
};
use wasmtime::{Engine, Extern, Global, Instance, InstancePre, Memory, Module, Mutability, Ref, Store, Table, TypedFunc, Val};

use crate::scenarios::{
    as_bytes, digest_actors, digest_bleed, digest_crushed, digest_world, make_actors,
    median_p95_us,
};
use crate::wasm_runtime::build_core_engine;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ModLoadOrder {
    CrushThenBleed,
    BleedThenCrush,
}

#[derive(Clone)]
pub struct SectionDigests {
    pub tick: u32,
    pub core_actors: [u8; 32],
    pub mod_crush: [u8; 32],
    pub mod_bleed: [u8; 32],
    pub world: [u8; 32],
}

pub struct ComposedModsReport {
    pub actors: usize,
    pub median_us: f64,
    pub p95_us: f64,
    pub rollback_50_median_ms: f64,
    pub rollback_50_p95_ms: f64,
    pub order_ab_world: [u8; 32],
    pub order_ba_world: [u8; 32],
    pub order_ab_crush: [u8; 32],
    pub order_ab_bleed: [u8; 32],
    pub crush_only_hp_lost: i64,
    pub crush_plus_bleed_hp_lost: i64,
    pub crush_peak_entries: usize,
    pub bleed_peak_entries: usize,
    pub registered_powers: usize,
    pub registered_hooks: usize,
}

pub struct DesyncAttributionReport {
    pub first_divergent_tick: u32,
    pub attributed_mod: String,
    pub attributed_component: String,
    pub crush_unchanged_at_tick: bool,
    pub bleed_changed_at_tick: bool,
    pub ref_crush_digest: [u8; 32],
    pub pert_crush_digest: [u8; 32],
    pub ref_bleed_digest: [u8; 32],
    pub pert_bleed_digest: [u8; 32],
}

struct ModHost;

struct CoreGuest {
    store: Store<CoreHost>,
    memory: Memory,
    actors_offset: usize,
    events_offset: usize,
    step_fn: TypedFunc<(u32, u64, u32, u32), u32>,
    clean_image: Vec<u8>,
    clean_globals: Vec<(Global, Val)>,
    clean_tables: Vec<(Table, Vec<Ref>)>,
}

struct CrushGuest {
    store: Store<ModHost>,
    memory: Memory,
    actors_offset: usize,
    crushed_offset: usize,
    events_offset: usize,
    reg_powers_fn: TypedFunc<(u32, u32), u32>,
    reg_hooks_fn: TypedFunc<(u32, u32), u32>,
    step_fn: TypedFunc<(u32, u32, u64, u32), u64>,
    clean_image: Vec<u8>,
    clean_globals: Vec<(Global, Val)>,
    clean_tables: Vec<(Table, Vec<Ref>)>,
}

struct BleedGuest {
    store: Store<ModHost>,
    memory: Memory,
    bleed_offset: usize,
    events_offset: usize,
    dot_events_offset: usize,
    reg_powers_fn: TypedFunc<(u32, u32), u32>,
    reg_hooks_fn: TypedFunc<(u32, u32), u32>,
    before_fn: TypedFunc<(u32, u32), u32>,
    after_fn: TypedFunc<(u32, u32, u32), u64>,
    clean_image: Vec<u8>,
    clean_globals: Vec<(Global, Val)>,
    clean_tables: Vec<(Table, Vec<Ref>)>,
}

fn capture_exports<T>(
    store: &mut Store<T>,
    inst: &Instance,
) -> (Vec<(Global, Val)>, Vec<(Table, Vec<Ref>)>) {
    let mut exps: Vec<(String, Extern)> = inst
        .exports(&mut *store)
        .map(|e| (e.name().to_string(), e.into_extern()))
        .collect();
    exps.sort_by(|a, b| a.0.cmp(&b.0));
    let mut globals = Vec::new();
    let mut tables = Vec::new();
    for (_, ext) in exps {
        match ext {
            Extern::Global(g) if g.ty(&*store).mutability() == Mutability::Var => {
                let val = g.get(&mut *store);
                globals.push((g, val));
            }
            Extern::Table(t) => {
                let sz = t.size(&*store);
                let mut elems = Vec::with_capacity(sz as usize);
                for i in 0..sz {
                    elems.push(t.get(&mut *store, i).expect("table get"));
                }
                tables.push((t, elems));
            }
            _ => {}
        }
    }
    (globals, tables)
}

fn restore_state<T>(
    store: &mut Store<T>,
    memory: &Memory,
    clean_image: &[u8],
    clean_globals: &[(Global, Val)],
    clean_tables: &[(Table, Vec<Ref>)],
) {
    let data = memory.data_mut(&mut *store);
    let len = clean_image.len().min(data.len());
    data[..len].copy_from_slice(&clean_image[..len]);
    for (g, val) in clean_globals {
        g.set(&mut *store, *val).expect("restore global");
    }
    for (t, elems) in clean_tables {
        for (i, elem) in elems.iter().enumerate() {
            t.set(&mut *store, i as u64, elem.clone())
                .expect("restore table");
        }
    }
}

#[derive(Clone)]
struct RegisteredPower {
    mod_id: &'static str,
    desc: PowerEffectDesc,
}

#[derive(Clone)]
struct RegisteredHook {
    mod_id: &'static str,
    desc: HookDesc,
}

struct ComposedRuntime {
    core: CoreGuest,
    crush: CrushGuest,
    bleed: BleedGuest,
    powers: Vec<RegisteredPower>,
    hooks: Vec<RegisteredHook>,
}

fn make_mod_linker(engine: &Engine) -> wasmtime::Linker<ModHost> {
    wasmtime::Linker::new(engine)
}

impl CoreGuest {
    fn new(engine: &Engine, pre: &InstancePre<CoreHost>) -> Self {
        let mut store = Store::new(engine, CoreHost);
        store.set_fuel(10_000_000).expect("fuel");
        let inst = pre.instantiate(&mut store).expect("inst core");
        let memory = inst.get_memory(&mut store, "memory").expect("mem");
        let init_magic = inst
            .get_typed_func::<(), u32>(&mut store, "init_post_load")
            .expect("init_post_load")
            .call(&mut store, ())
            .expect("call init_post_load");
        assert_eq!(init_magic, 0x4B4A_4B38, "post-init magic mismatch");
        let actors_offset = inst
            .get_typed_func::<(), u32>(&mut store, "actors_ptr")
            .expect("actors_ptr")
            .call(&mut store, ())
            .expect("call") as usize;
        let events_offset = inst
            .get_typed_func::<(), u32>(&mut store, "events_ptr")
            .expect("events_ptr")
            .call(&mut store, ())
            .expect("call") as usize;
        let step_fn = inst
            .get_typed_func::<(u32, u64, u32, u32), u32>(&mut store, "step_combat_batch")
            .expect("step_combat_batch");
        let clean_image = memory.data(&store).to_vec();
        let (clean_globals, clean_tables) = capture_exports(&mut store, &inst);
        Self {
            store,
            memory,
            actors_offset,
            events_offset,
            step_fn,
            clean_image,
            clean_globals,
            clean_tables,
        }
    }

    fn reset(&mut self) {
        restore_state(
            &mut self.store,
            &self.memory,
            &self.clean_image,
            &self.clean_globals,
            &self.clean_tables,
        );
        self.store.set_fuel(10_000_000).expect("refuel");
    }

    fn step(&mut self, actors: &mut [ActorCombat], tick: u32, events_out: &mut Vec<DamageEvent>) {
        self.reset();
        let byte_len = core::mem::size_of_val(actors);
        self.memory.data_mut(&mut self.store)[self.actors_offset..self.actors_offset + byte_len]
            .copy_from_slice(as_bytes(actors));
        let now_ms = u64::from(tick) * kjk_abi::DT_MS;
        let emitted = self
            .step_fn
            .call(&mut self.store, (actors.len() as u32, now_ms, tick, 0))
            .expect("step core") as usize;
        let mem = self.memory.data(&self.store);
        unsafe {
            let dst = core::slice::from_raw_parts_mut(actors.as_mut_ptr() as *mut u8, byte_len);
            dst.copy_from_slice(&mem[self.actors_offset..self.actors_offset + byte_len]);
        }
        let prev_len = events_out.len();
        events_out.resize(prev_len + emitted, zero_event());
        let ev_bytes = emitted * core::mem::size_of::<DamageEvent>();
        unsafe {
            let dst = core::slice::from_raw_parts_mut(
                events_out[prev_len..].as_mut_ptr() as *mut u8,
                ev_bytes,
            );
            dst.copy_from_slice(&mem[self.events_offset..self.events_offset + ev_bytes]);
        }
    }
}

struct CoreHost;

impl ComposedRuntime {
    fn load(
        core_wasm: &[u8],
        crush_wasm: &[u8],
        bleed_wasm: &[u8],
        order: ModLoadOrder,
    ) -> (Self, Engine, CoreGuest) {
        let engine = build_core_engine(true, true, false);
        let core_mod = Module::new(&engine, core_wasm).expect("core mod");
        let core_linker = make_core_linker_mod(&engine);
        let core_pre = core_linker.instantiate_pre(&core_mod).expect("core pre");

        let crush_mod = Module::new(&engine, crush_wasm).expect("crush mod");
        let bleed_mod = Module::new(&engine, bleed_wasm).expect("bleed mod");
        let mod_linker = make_mod_linker(&engine);
        let crush_pre = mod_linker.instantiate_pre(&crush_mod).expect("crush pre");
        let bleed_pre = mod_linker.instantiate_pre(&bleed_mod).expect("bleed pre");

        let core = CoreGuest::new(&engine, &core_pre);
        let mut crush = CrushGuest::new(&engine, &crush_pre);
        let mut bleed = BleedGuest::new(&engine, &bleed_pre);

        // Register PowerEffectRegistry & DamageHookChain contracts in requested load order,
        // then sort canonically by (priority, mod_id) for order-deterministic composition.
        let mut powers = Vec::new();
        let mut hooks = Vec::new();

        match order {
            ModLoadOrder::CrushThenBleed => {
                Self::collect_crush_contracts(&mut crush, &mut powers, &mut hooks);
                Self::collect_bleed_contracts(&mut bleed, &mut powers, &mut hooks);
            }
            ModLoadOrder::BleedThenCrush => {
                Self::collect_bleed_contracts(&mut bleed, &mut powers, &mut hooks);
                Self::collect_crush_contracts(&mut crush, &mut powers, &mut hooks);
            }
        }

        powers.sort_by(|a, b| a.desc.power_id.cmp(&b.desc.power_id).then(a.mod_id.cmp(b.mod_id)));
        hooks.sort_by(|a, b| {
            a.desc
                .hook_stage
                .cmp(&b.desc.hook_stage)
                .then(a.desc.priority.cmp(&b.desc.priority))
                .then(a.mod_id.cmp(b.mod_id))
        });

        let core_clone = CoreGuest::new(&engine, &core_pre);
        (
            Self {
                core,
                crush,
                bleed,
                powers,
                hooks,
            },
            engine,
            core_clone,
        )
    }

    fn collect_crush_contracts(
        crush: &mut CrushGuest,
        powers: &mut Vec<RegisteredPower>,
        hooks: &mut Vec<RegisteredHook>,
    ) {
        crush.reset();
        let p_off = crush.events_offset; // safe scratch area in guest memory
        let n_p = crush
            .reg_powers_fn
            .call(&mut crush.store, (p_off as u32, 8))
            .expect("reg_powers");
        let mem = crush.memory.data(&crush.store);
        for k in 0..(n_p as usize) {
            let mut desc = PowerEffectDesc {
                power_id: 0,
                spell_row: 0,
                component_kind: 0,
                fp_cost_centi: 0,
                cooldown_ms: 0,
                range_units: 0.0,
                save_dc_bonus: 0,
                _pad: [0; 3],
            };
            let sz = core::mem::size_of::<PowerEffectDesc>();
            unsafe {
                core::ptr::copy_nonoverlapping(
                    mem[p_off + k * sz..].as_ptr(),
                    &mut desc as *mut PowerEffectDesc as *mut u8,
                    sz,
                );
            }
            powers.push(RegisteredPower {
                mod_id: "mod-force-crush",
                desc,
            });
        }
        let n_h = crush
            .reg_hooks_fn
            .call(&mut crush.store, (p_off as u32, 8))
            .expect("reg_hooks");
        let _ = (n_h, hooks);
    }

    fn collect_bleed_contracts(
        bleed: &mut BleedGuest,
        powers: &mut Vec<RegisteredPower>,
        hooks: &mut Vec<RegisteredHook>,
    ) {
        bleed.reset();
        let scratch = bleed.events_offset;
        let n_p = bleed
            .reg_powers_fn
            .call(&mut bleed.store, (scratch as u32, 8))
            .expect("reg_powers");
        let _ = (n_p, powers);

        let n_h = bleed
            .reg_hooks_fn
            .call(&mut bleed.store, (scratch as u32, 8))
            .expect("reg_hooks");
        let mem = bleed.memory.data(&bleed.store);
        let sz = core::mem::size_of::<HookDesc>();
        for k in 0..(n_h as usize) {
            let mut desc = HookDesc {
                mod_id_hash: 0,
                hook_stage: 0,
                _pad0: 0,
                priority: 0,
                component_kind: 0,
                _pad1: 0,
            };
            unsafe {
                core::ptr::copy_nonoverlapping(
                    mem[scratch + k * sz..].as_ptr(),
                    &mut desc as *mut HookDesc as *mut u8,
                    sz,
                );
            }
            hooks.push(RegisteredHook {
                mod_id: "mod-sith-bleed",
                desc,
            });
        }
    }

    fn step_composed_tick(
        &mut self,
        actors: &mut [ActorCombat],
        crushed: &mut Vec<CrushedEntry>,
        bleed: &mut Vec<BleedEntry>,
        tick: u32,
        enable_crush: bool,
        enable_bleed: bool,
        perturb_bleed: bool,
    ) -> SectionDigests {
        let mut events = Vec::with_capacity(actors.len() * 2);

        // 1. Core KJK combat & Force-effects subsystem
        self.core.step(actors, tick, &mut events);

        // 2. Mod A (Force Crush) via PowerEffectRegistry
        if enable_crush {
            for p in &self.powers {
                if p.mod_id == "mod-force-crush" {
                    self.crush.step(actors, crushed, tick, &mut events);
                }
            }
        }

        // 3. DamageHookChain: OnBeforeDamage
        if enable_bleed {
            for h in &self.hooks {
                if h.desc.hook_stage == HOOK_BEFORE_DAMAGE && h.mod_id == "mod-sith-bleed" {
                    self.bleed.on_before_damage(&mut events, bleed);
                }
            }
        }

        // 4. Host applies finalized DamageEvents
        apply_damage_events(actors, &events);

        // 5. DamageHookChain: OnAfterDamage (applies/ticks BleedStatus + DoT)
        if enable_bleed {
            let mut dot_events = Vec::new();
            for h in &self.hooks {
                if h.desc.hook_stage == HOOK_AFTER_DAMAGE && h.mod_id == "mod-sith-bleed" {
                    self.bleed
                        .on_after_damage(&events, bleed, perturb_bleed, &mut dot_events);
                }
            }
            apply_damage_events(actors, &dot_events);
        }

        let core_digest = digest_actors(actors);
        let crush_digest = digest_crushed(crushed);
        let bleed_digest = digest_bleed(bleed);
        let world = digest_world(tick, &core_digest, &crush_digest, &bleed_digest);

        SectionDigests {
            tick,
            core_actors: core_digest,
            mod_crush: crush_digest,
            mod_bleed: bleed_digest,
            world,
        }
    }
}

fn make_core_linker_mod(engine: &Engine) -> wasmtime::Linker<CoreHost> {
    let mut linker = wasmtime::Linker::new(engine);
    linker
        .func_wrap(
            "env",
            "host_sin_cos_deg",
            |_caller: wasmtime::Caller<'_, CoreHost>, deg: f32| -> u64 {
                let (s, c) = collision::trig::sin_cos_deg(deg);
                u64::from(s.to_bits()) | (u64::from(c.to_bits()) << 32)
            },
        )
        .expect("wrap sin_cos");
    linker
        .func_wrap(
            "env",
            "host_atan2_deg",
            |_caller: wasmtime::Caller<'_, CoreHost>, y: f32, x: f32| -> f32 {
                collision::trig::atan2_deg(y, x)
            },
        )
        .expect("wrap atan2");
    linker
}

impl CrushGuest {
    fn new(engine: &Engine, pre: &InstancePre<ModHost>) -> Self {
        let mut store = Store::new(engine, ModHost);
        store.set_fuel(10_000_000).expect("fuel");
        let inst = pre.instantiate(&mut store).expect("inst crush");
        let memory = inst.get_memory(&mut store, "memory").expect("mem");
        let actors_offset = inst
            .get_typed_func::<(), u32>(&mut store, "actors_ptr")
            .expect("actors_ptr")
            .call(&mut store, ())
            .expect("call") as usize;
        let crushed_offset = inst
            .get_typed_func::<(), u32>(&mut store, "crushed_ptr")
            .expect("crushed_ptr")
            .call(&mut store, ())
            .expect("call") as usize;
        let events_offset = inst
            .get_typed_func::<(), u32>(&mut store, "events_ptr")
            .expect("events_ptr")
            .call(&mut store, ())
            .expect("call") as usize;
        let reg_powers_fn = inst
            .get_typed_func::<(u32, u32), u32>(&mut store, "mod_register_powers")
            .expect("mod_register_powers");
        let reg_hooks_fn = inst
            .get_typed_func::<(u32, u32), u32>(&mut store, "mod_register_hooks")
            .expect("mod_register_hooks");
        let step_fn = inst
            .get_typed_func::<(u32, u32, u64, u32), u64>(&mut store, "step_force_crush")
            .expect("step_force_crush");
        let clean_image = memory.data(&store).to_vec();
        let (clean_globals, clean_tables) = capture_exports(&mut store, &inst);
        Self {
            store,
            memory,
            actors_offset,
            crushed_offset,
            events_offset,
            reg_powers_fn,
            reg_hooks_fn,
            step_fn,
            clean_image,
            clean_globals,
            clean_tables,
        }
    }

    fn reset(&mut self) {
        restore_state(
            &mut self.store,
            &self.memory,
            &self.clean_image,
            &self.clean_globals,
            &self.clean_tables,
        );
        self.store.set_fuel(10_000_000).expect("refuel");
    }

    fn step(
        &mut self,
        actors: &mut [ActorCombat],
        crushed: &mut Vec<CrushedEntry>,
        tick: u32,
        events_out: &mut Vec<DamageEvent>,
    ) {
        self.reset();
        let a_bytes = core::mem::size_of_val(actors);
        let c_bytes = core::mem::size_of_val(crushed.as_slice());
        {
            let mem = self.memory.data_mut(&mut self.store);
            mem[self.actors_offset..self.actors_offset + a_bytes].copy_from_slice(as_bytes(actors));
            mem[self.crushed_offset..self.crushed_offset + c_bytes]
                .copy_from_slice(as_bytes(crushed.as_slice()));
        }
        let now_ms = u64::from(tick) * kjk_abi::DT_MS;
        let packed = self
            .step_fn
            .call(
                &mut self.store,
                (actors.len() as u32, crushed.len() as u32, now_ms, tick),
            )
            .expect("step_force_crush");
        let new_crushed = (packed & 0xFFFF_FFFF) as usize;
        let emitted = (packed >> 32) as usize;

        let mem = self.memory.data(&self.store);
        unsafe {
            let dst = core::slice::from_raw_parts_mut(actors.as_mut_ptr() as *mut u8, a_bytes);
            dst.copy_from_slice(&mem[self.actors_offset..self.actors_offset + a_bytes]);
        }
        crushed.resize(new_crushed, zero_crushed());
        let new_c_bytes = new_crushed * core::mem::size_of::<CrushedEntry>();
        unsafe {
            let dst = core::slice::from_raw_parts_mut(crushed.as_mut_ptr() as *mut u8, new_c_bytes);
            dst.copy_from_slice(&mem[self.crushed_offset..self.crushed_offset + new_c_bytes]);
        }

        let prev_len = events_out.len();
        events_out.resize(prev_len + emitted, zero_event());
        let ev_bytes = emitted * core::mem::size_of::<DamageEvent>();
        unsafe {
            let dst = core::slice::from_raw_parts_mut(
                events_out[prev_len..].as_mut_ptr() as *mut u8,
                ev_bytes,
            );
            dst.copy_from_slice(&mem[self.events_offset..self.events_offset + ev_bytes]);
        }
    }
}

impl BleedGuest {
    fn new(engine: &Engine, pre: &InstancePre<ModHost>) -> Self {
        let mut store = Store::new(engine, ModHost);
        store.set_fuel(10_000_000).expect("fuel");
        let inst = pre.instantiate(&mut store).expect("inst bleed");
        let memory = inst.get_memory(&mut store, "memory").expect("mem");
        let bleed_offset = inst
            .get_typed_func::<(), u32>(&mut store, "bleed_ptr")
            .expect("bleed_ptr")
            .call(&mut store, ())
            .expect("call") as usize;
        let events_offset = inst
            .get_typed_func::<(), u32>(&mut store, "events_ptr")
            .expect("events_ptr")
            .call(&mut store, ())
            .expect("call") as usize;
        let dot_events_offset = inst
            .get_typed_func::<(), u32>(&mut store, "dot_events_ptr")
            .expect("dot_events_ptr")
            .call(&mut store, ())
            .expect("call") as usize;
        let reg_powers_fn = inst
            .get_typed_func::<(u32, u32), u32>(&mut store, "mod_register_powers")
            .expect("mod_register_powers");
        let reg_hooks_fn = inst
            .get_typed_func::<(u32, u32), u32>(&mut store, "mod_register_hooks")
            .expect("mod_register_hooks");
        let before_fn = inst
            .get_typed_func::<(u32, u32), u32>(&mut store, "on_before_damage")
            .expect("on_before_damage");
        let after_fn = inst
            .get_typed_func::<(u32, u32, u32), u64>(&mut store, "on_after_damage")
            .expect("on_after_damage");
        let clean_image = memory.data(&store).to_vec();
        let (clean_globals, clean_tables) = capture_exports(&mut store, &inst);
        Self {
            store,
            memory,
            bleed_offset,
            events_offset,
            dot_events_offset,
            reg_powers_fn,
            reg_hooks_fn,
            before_fn,
            after_fn,
            clean_image,
            clean_globals,
            clean_tables,
        }
    }

    fn reset(&mut self) {
        restore_state(
            &mut self.store,
            &self.memory,
            &self.clean_image,
            &self.clean_globals,
            &self.clean_tables,
        );
        self.store.set_fuel(10_000_000).expect("refuel");
    }

    fn on_before_damage(&mut self, events: &mut [DamageEvent], bleed: &[BleedEntry]) {
        self.reset();
        let ev_bytes = core::mem::size_of_val(events);
        let b_bytes = core::mem::size_of_val(bleed);
        {
            let mem = self.memory.data_mut(&mut self.store);
            mem[self.events_offset..self.events_offset + ev_bytes].copy_from_slice(as_bytes(events));
            mem[self.bleed_offset..self.bleed_offset + b_bytes].copy_from_slice(as_bytes(bleed));
        }
        let n_out = self
            .before_fn
            .call(&mut self.store, (events.len() as u32, bleed.len() as u32))
            .expect("on_before_damage") as usize;
        let read_bytes = n_out.min(events.len()) * core::mem::size_of::<DamageEvent>();
        let mem = self.memory.data(&self.store);
        unsafe {
            let dst = core::slice::from_raw_parts_mut(events.as_mut_ptr() as *mut u8, read_bytes);
            dst.copy_from_slice(&mem[self.events_offset..self.events_offset + read_bytes]);
        }
    }

    fn on_after_damage(
        &mut self,
        events: &[DamageEvent],
        bleed: &mut Vec<BleedEntry>,
        perturb: bool,
        dot_out: &mut Vec<DamageEvent>,
    ) {
        self.reset();
        let ev_bytes = core::mem::size_of_val(events);
        let b_bytes = core::mem::size_of_val(bleed.as_slice());
        {
            let mem = self.memory.data_mut(&mut self.store);
            mem[self.events_offset..self.events_offset + ev_bytes].copy_from_slice(as_bytes(events));
            mem[self.bleed_offset..self.bleed_offset + b_bytes]
                .copy_from_slice(as_bytes(bleed.as_slice()));
        }
        let packed = self
            .after_fn
            .call(
                &mut self.store,
                (
                    events.len() as u32,
                    bleed.len() as u32,
                    u32::from(perturb),
                ),
            )
            .expect("on_after_damage");
        let new_bleed = (packed & 0xFFFF_FFFF) as usize;
        let dot_count = (packed >> 32) as usize;

        let mem = self.memory.data(&self.store);
        bleed.resize(new_bleed, zero_bleed());
        let new_b_bytes = new_bleed * core::mem::size_of::<BleedEntry>();
        unsafe {
            let dst = core::slice::from_raw_parts_mut(bleed.as_mut_ptr() as *mut u8, new_b_bytes);
            dst.copy_from_slice(&mem[self.bleed_offset..self.bleed_offset + new_b_bytes]);
        }
        dot_out.resize(dot_count, zero_event());
        let d_bytes = dot_count * core::mem::size_of::<DamageEvent>();
        unsafe {
            let dst = core::slice::from_raw_parts_mut(dot_out.as_mut_ptr() as *mut u8, d_bytes);
            dst.copy_from_slice(&mem[self.dot_events_offset..self.dot_events_offset + d_bytes]);
        }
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

fn zero_crushed() -> CrushedEntry {
    CrushedEntry {
        actor_id: 0,
        caster_id: 0,
        remaining_ms: 0,
        tick_accum_ms: 0,
        severity: 0,
        _pad: [0; 3],
    }
}

fn zero_bleed() -> BleedEntry {
    BleedEntry {
        actor_id: 0,
        source_id: 0,
        remaining_ms: 0,
        tick_accum_ms: 0,
        stacks: 0,
        _pad: [0; 3],
    }
}

pub fn run_composed_mods_suite(
    core_wasm_path: &Path,
    crush_wasm_path: &Path,
    bleed_wasm_path: &Path,
    actor_count: usize,
    ticks: usize,
    reps: usize,
) -> (ComposedModsReport, Option<DesyncAttributionReport>) {
    let core_bytes = std::fs::read(core_wasm_path).expect("read core");
    let crush_bytes = std::fs::read(crush_wasm_path).expect("read crush");
    let bleed_bytes = std::fs::read(bleed_wasm_path).expect("read bleed");

    let (mut rt_ab, _, _) =
        ComposedRuntime::load(&core_bytes, &crush_bytes, &bleed_bytes, ModLoadOrder::CrushThenBleed);
    let (mut rt_ba, _, _) =
        ComposedRuntime::load(&core_bytes, &crush_bytes, &bleed_bytes, ModLoadOrder::BleedThenCrush);

    // 1. Mod A only vs Mod A + Mod B stacking
    let initial_actors = make_actors(actor_count);
    let initial_hp_sum: i64 = initial_actors.iter().map(|a| i64::from(a.hp)).sum();

    let mut actors_a = initial_actors.clone();
    let mut crushed_a = Vec::new();
    let mut bleed_a = Vec::new();
    for t in 1..=(ticks as u32) {
        rt_ab.step_composed_tick(&mut actors_a, &mut crushed_a, &mut bleed_a, t, true, false, false);
    }
    let hp_after_a: i64 = actors_a.iter().map(|a| i64::from(a.hp)).sum();
    let crush_only_hp_lost = initial_hp_sum - hp_after_a;

    // 2. Order-deterministic composition: [A, B] vs [B, A]
    let mut actors_ab = initial_actors.clone();
    let mut crushed_ab = Vec::new();
    let mut bleed_ab = Vec::new();
    let mut crush_peak = 0usize;
    let mut bleed_peak = 0usize;
    let mut last_ab = None;
    for t in 1..=(ticks as u32) {
        let d = rt_ab.step_composed_tick(
            &mut actors_ab,
            &mut crushed_ab,
            &mut bleed_ab,
            t,
            true,
            true,
            false,
        );
        crush_peak = crush_peak.max(crushed_ab.len());
        bleed_peak = bleed_peak.max(bleed_ab.len());
        last_ab = Some(d);
    }
    let last_ab = last_ab.expect("at least 1 tick");
    let hp_after_ab: i64 = actors_ab.iter().map(|a| i64::from(a.hp)).sum();
    let crush_plus_bleed_hp_lost = initial_hp_sum - hp_after_ab;

    let mut actors_ba = initial_actors.clone();
    let mut crushed_ba = Vec::new();
    let mut bleed_ba = Vec::new();
    let mut last_ba = None;
    for t in 1..=(ticks as u32) {
        last_ba = Some(rt_ba.step_composed_tick(
            &mut actors_ba,
            &mut crushed_ba,
            &mut bleed_ba,
            t,
            true,
            true,
            false,
        ));
    }
    let last_ba = last_ba.expect("at least 1 tick");

    assert_eq!(
        last_ab.world, last_ba.world,
        "load-order invariance failed for composed mods"
    );
    assert!(
        crush_plus_bleed_hp_lost > crush_only_hp_lost,
        "Mod B (Sith Bleed) must stack deterministically on top of Mod A (Force Crush)"
    );
    assert!(crush_peak > 0, "Mod A must populate CrushedStatus sparse section");
    assert!(bleed_peak > 0, "Mod B must populate BleedStatus sparse section");

    // 3. Timed throughput & 50-tick rollback for Core + Mod A + Mod B
    let mut samples = Vec::with_capacity(reps);
    for _ in 0..reps {
        let mut actors = initial_actors.clone();
        let mut crushed = Vec::new();
        let mut bleed = Vec::new();
        let start = Instant::now();
        for t in 1..=(ticks as u32) {
            rt_ab.step_composed_tick(&mut actors, &mut crushed, &mut bleed, t, true, true, false);
        }
        black_box((&actors, &crushed, &bleed));
        samples.push((start.elapsed().as_secs_f64() * 1e6) / ticks as f64);
    }
    let (median_us, p95_us) = median_p95_us(&mut samples);

    // 50-tick rollback snapshot at tick 20
    let mut base_actors = initial_actors.clone();
    let mut base_crushed = Vec::new();
    let mut base_bleed = Vec::new();
    for t in 1..=20u32 {
        rt_ab.step_composed_tick(
            &mut base_actors,
            &mut base_crushed,
            &mut base_bleed,
            t,
            true,
            true,
            false,
        );
    }
    let mut rb_samples = Vec::with_capacity(reps);
    for _ in 0..reps {
        let start = Instant::now();
        let mut actors = base_actors.clone();
        let mut crushed = base_crushed.clone();
        let mut bleed = base_bleed.clone();
        for dt in 1..=50u32 {
            rt_ab.step_composed_tick(
                &mut actors,
                &mut crushed,
                &mut bleed,
                20 + dt,
                true,
                true,
                false,
            );
        }
        black_box((&actors, &crushed, &bleed));
        rb_samples.push(start.elapsed().as_secs_f64() * 1e3);
    }
    let (rollback_50_median_ms, rollback_50_p95_ms) = median_p95_us(&mut rb_samples);

    // 4. Desync Attribution Test (run once for 40 actors)
    let desync = if actor_count == 40 {
        const PERTURB_TICK: u32 = 37;
        let mut ref_trace = Vec::with_capacity(60);
        let mut a_ref = make_actors(actor_count);
        let mut c_ref = Vec::new();
        let mut b_ref = Vec::new();
        for t in 1..=60u32 {
            ref_trace.push(rt_ab.step_composed_tick(
                &mut a_ref,
                &mut c_ref,
                &mut b_ref,
                t,
                true,
                true,
                false,
            ));
        }

        let mut pert_trace = Vec::with_capacity(60);
        let mut a_pert = make_actors(actor_count);
        let mut c_pert = Vec::new();
        let mut b_pert = Vec::new();
        for t in 1..=60u32 {
            pert_trace.push(rt_ab.step_composed_tick(
                &mut a_pert,
                &mut c_pert,
                &mut b_pert,
                t,
                true,
                true,
                t == PERTURB_TICK,
            ));
        }

        let mut found: Option<DesyncAttributionReport> = None;
        for (r, p) in ref_trace.iter().zip(pert_trace.iter()) {
            if r.world != p.world {
                let (mod_name, comp_name) = if r.mod_crush != p.mod_crush {
                    ("mod-force-crush", "CrushedStatus")
                } else if r.mod_bleed != p.mod_bleed {
                    ("mod-sith-bleed", "BleedStatus")
                } else if r.core_actors != p.core_actors {
                    ("core", "ActorCombat")
                } else {
                    ("unknown", "unknown")
                };
                found = Some(DesyncAttributionReport {
                    first_divergent_tick: r.tick,
                    attributed_mod: mod_name.to_string(),
                    attributed_component: comp_name.to_string(),
                    crush_unchanged_at_tick: r.mod_crush == p.mod_crush,
                    bleed_changed_at_tick: r.mod_bleed != p.mod_bleed,
                    ref_crush_digest: r.mod_crush,
                    pert_crush_digest: p.mod_crush,
                    ref_bleed_digest: r.mod_bleed,
                    pert_bleed_digest: p.mod_bleed,
                });
                break;
            }
        }
        let report = found.expect("desync attribution must detect divergence");
        assert_eq!(report.first_divergent_tick, PERTURB_TICK);
        assert_eq!(report.attributed_mod, "mod-sith-bleed");
        assert_eq!(report.attributed_component, "BleedStatus");
        assert!(
            report.crush_unchanged_at_tick,
            "Mod A CrushedStatus digest must remain unchanged at tick 37"
        );
        assert!(
            report.bleed_changed_at_tick,
            "Mod B BleedStatus digest must change at tick 37"
        );
        Some(report)
    } else {
        None
    };

    let report = ComposedModsReport {
        actors: actor_count,
        median_us,
        p95_us,
        rollback_50_median_ms,
        rollback_50_p95_ms,
        order_ab_world: last_ab.world,
        order_ba_world: last_ba.world,
        order_ab_crush: last_ab.mod_crush,
        order_ab_bleed: last_ab.mod_bleed,
        crush_only_hp_lost,
        crush_plus_bleed_hp_lost,
        crush_peak_entries: crush_peak,
        bleed_peak_entries: bleed_peak,
        registered_powers: rt_ab.powers.len(),
        registered_hooks: rt_ab.hooks.len(),
    };

    (report, desync)
}
