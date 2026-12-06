//! The WASM mod host (`wasm_host`, `docs/WASM.md`). These tests need no
//! game data. They build only with the cargo feature `wasm` of
//! `approved_tests`, which the workflow `wasm-determinism` passes
//! (`cargo test --release -p approved_tests --features wasm --test
//! phase2a3_wasm_host`).
//!
//! The test guests are Rust source in `crates/wasm_host/guests`. The tests
//! build them with `cargo build --release --target wasm32-unknown-unknown`
//! into the test's scratch folder, once per run. Where the target is not
//! installed, every test that needs a guest prints why and passes without
//! running. With `KJK_WASM_TESTS=required` it fails instead, which the
//! workflow `wasm-determinism` sets.
//!
//! The modules that try to keep state in a global or a table are built in
//! the test with `wasm-encoder`. No `.wasm` file is in the repository.

use std::fmt::Write as _;
use std::path::PathBuf;
use std::process::Command;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use sim_core::hooks::wasm::{
    EXPORT_DAMAGE, EXPORT_INIT, EXPORT_IO, EXPORT_POWER, EXPORT_SABER_MOVE, EXPORT_STATUS,
    EXPORT_TACTIC, IMPORT_MODULE, IMPORT_SIN_COS_DEG, MOST_STATUS_ENTRIES,
};
use sim_core::hooks::{
    AiSeen, AiView, CastCtx, DamageCtx, DamageMod, DeliveryKind, EffectCmds, LastingView,
    MoveActor, MoveMod, NO_ID, SourceKind, StatDelta, StatusEntry, TacticBids, status,
};
use sim_core::hooks::{AiTactic, DamageHook, PowerEffect, SaberMove, StatusEffect};
use wasm_encoder::{
    BlockType, CodeSection, ConstExpr, DataSection, ElementSection, Elements, EntityType,
    ExportKind, ExportSection, Function, FunctionSection, GlobalSection, GlobalType, HeapType,
    ImportSection, MemArg, MemArgTarget, MemorySection, MemoryType, Module, RefType, TableSection,
    TableType, TypeSection, ValType,
};
use wasm_host::{
    CALL_FUEL, Guest, GuestHandle, Host, MOST_EXPORTED_MUTABLE_GLOBALS, MOST_FUNCTIONS,
    MOST_MEMORY_PAGES, ModFault, WasmAiTactic, WasmDamageHook, WasmPowerEffect, WasmSaberMove,
    WasmStatusEffect, validate,
};

/// The test guests' names, as their crates and their `.wasm` files are
/// named.
const GUESTS: [&str; 4] = ["doubler", "counter", "spin", "trig"];

/// The folder of the built guests, or why they could not be built.
fn built_guests() -> &'static Result<PathBuf, String> {
    static BUILT: OnceLock<Result<PathBuf, String>> = OnceLock::new();
    BUILT.get_or_init(build_guests)
}

/// Builds the guests into the test's scratch folder.
fn build_guests() -> Result<PathBuf, String> {
    let sysroot = Command::new("rustc")
        .args(["--print", "sysroot"])
        .output()
        .map_err(|error| format!("rustc could not be run: {error}"))?;
    let sysroot = PathBuf::from(String::from_utf8_lossy(&sysroot.stdout).trim());
    if !sysroot.join("lib/rustlib/wasm32-unknown-unknown").is_dir() {
        return Err("the Rust target wasm32-unknown-unknown is not installed \
             (rustup target add wasm32-unknown-unknown)"
            .to_string());
    }
    let target_dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("wasm-guests");
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".to_string());
    // The guests' link options are in their `.cargo/config.toml`, which
    // cargo reads from the folder it runs in. A `RUSTFLAGS` of the outer
    // build would replace them, so it is removed.
    let built = Command::new(cargo)
        .current_dir(approved_tests::workspace().join("crates/wasm_host/guests"))
        .args([
            "build",
            "--release",
            "--locked",
            "--target",
            "wasm32-unknown-unknown",
        ])
        .arg("--target-dir")
        .arg(&target_dir)
        .env_remove("RUSTFLAGS")
        .env_remove("CARGO_ENCODED_RUSTFLAGS")
        .env_remove("CARGO_BUILD_RUSTFLAGS")
        .output()
        .map_err(|error| format!("cargo could not be run: {error}"))?;
    if !built.status.success() {
        panic!(
            "the test guests did not build:\n{}",
            String::from_utf8_lossy(&built.stderr)
        );
    }
    Ok(target_dir.join("wasm32-unknown-unknown/release"))
}

/// The bytes of the guest `name`, or `None` (with a message) where the
/// guests cannot be built.
fn guest_bytes(name: &str) -> Option<Vec<u8>> {
    match built_guests() {
        Ok(dir) => Some(std::fs::read(dir.join(format!("{name}.wasm"))).expect("a built guest")),
        Err(why) if std::env::var("KJK_WASM_TESTS").as_deref() == Ok("required") => {
            panic!("the WASM tests are required here, and {why}")
        }
        Err(why) => {
            eprintln!("skipped: {why}");
            None
        }
    }
}

/// A host without a compiled-module cache.
fn host() -> Host {
    Host::with_cache(None).expect("the WASM engine")
}

/// The guest `name`, validated and loaded.
fn load(host: &Host, name: &str) -> Option<GuestHandle> {
    let bytes = guest_bytes(name)?;
    let validated = validate(name, &bytes).expect("a test guest is valid");
    Some(GuestHandle::new(
        Guest::load(host, &validated).expect("a test guest loads"),
    ))
}

fn damage_ctx(damage: i32) -> DamageCtx {
    DamageCtx {
        now_ms: 40_000,
        attacker: 3,
        target: 4,
        damage,
        source: SourceKind::Weapon,
        delivery: DeliveryKind::Lightsaber,
        damage_type: 1,
    }
}

fn lasting(spell: u16, amount: i16, third: u32) -> LastingView {
    LastingView {
        until: 90_000,
        by: 3,
        id: 11,
        third,
        spell,
        amount,
        modifies: 5,
        of: 2,
    }
}

fn entry(bearer: u32, slot: LastingView) -> StatusEntry {
    StatusEntry {
        slot,
        bearer,
        reserved: 0,
    }
}

/// Runs `hook` once on `entries` in a step of `dt_ms` that ends at
/// `now_ms`, and returns the entries and the deltas it wrote.
fn tick_all(
    hook: &impl StatusEffect,
    now_ms: u64,
    dt_ms: u32,
    mut entries: Vec<StatusEntry>,
) -> (Vec<StatusEntry>, Vec<StatDelta>) {
    let mut out = vec![StatDelta::default(); entries.len()];
    hook.tick_all(now_ms, dt_ms, &mut entries, &mut out);
    (entries, out)
}

fn cast(row: u16, at: [f32; 3], caught: &[u32]) -> CastCtx {
    let mut ctx = CastCtx {
        now_ms: 12_345,
        at,
        caster: 1,
        target: 2,
        caught: [0; sim_core::hooks::MOST_CAST_TARGETS],
        row,
        caught_count: caught.len() as u16,
    };
    ctx.caught[..caught.len()].copy_from_slice(caught);
    ctx
}

/// A view of the characters `seen`: each one's ID, distance, vitality, foe
/// mark and power rows. The `n`th row has `250 * n` milliseconds left. A foe
/// is slowed, and an ally has Valor.
fn ai_view(seen: &[(u32, f32, u16, u8, &[u16])]) -> AiView {
    let mut view = AiView {
        now_ms: 5_000,
        me: 1,
        target: 2,
        seen_count: seen.len() as u32,
        ..AiView::default()
    };
    for (slot, (id, distance_m, vitality_permille, foe, spells)) in view.seen.iter_mut().zip(seen) {
        *slot = AiSeen {
            id: *id,
            distance_m: *distance_m,
            vitality_permille: *vitality_permille,
            spell_count: spells.len() as u16,
            statuses: if *foe == 1 {
                status::SLOWED
            } else {
                status::VALOR
            },
            foe: *foe,
            ..AiSeen::default()
        };
        slot.spells[..spells.len()].copy_from_slice(spells);
        for (at, left) in slot.spells_left_ms[..spells.len()].iter_mut().enumerate() {
            *left = 250 * (at as u32 + 1);
        }
    }
    view
}

/// Each hook of the doubling guest changes its output as the guest's source
/// says, through the hook traits a `HookList` would call. The host lowers a
/// damage factor above 4 times and a bid's score above 1000 after the call,
/// and it does not read back what the guest wrote into a status entry's
/// bearer and reserved number. (proposed 2026-12-05, changed 2026-12-06,
/// awaiting approval)
#[test]
fn doubler_runs_every_hook() {
    let host = host();
    let Some(handle) = load(&host, "doubler") else {
        return;
    };

    let damage = WasmDamageHook::new(&handle).expect("the damage hook");
    let mut acc = DamageMod::default();
    damage.on_damage(
        &damage_ctx(700),
        &[lasting(9, 3, 0), lasting(4, 1, 0)],
        &mut acc,
    );
    assert_eq!(acc.scale_permille, 2000);
    assert_eq!(acc.status.duration_ms, 700);
    assert_eq!(acc.status.spell, 9);
    assert_eq!(acc.status.amount, 2);
    assert_eq!(
        acc.status(),
        Some(acc.status),
        "the guest asked for the status"
    );
    damage.on_damage(&damage_ctx(700), &[], &mut acc);
    assert_eq!(
        acc.scale_permille, 4000,
        "a second hit doubles the factor again"
    );
    damage.on_damage(&damage_ctx(700), &[], &mut acc);
    assert_eq!(
        acc.scale_permille, 4000,
        "the host lowers a factor of 8 times to 4 times after the call"
    );

    let status = WasmStatusEffect::new(&handle).expect("the status hook");
    let (entries, deltas) = tick_all(
        &status,
        123_456,
        40,
        vec![entry(4, lasting(9, 300, 25)), entry(6, lasting(4, -7, 1))],
    );
    assert_eq!(
        entries,
        [
            entry(
                4,
                LastingView {
                    amount: 600,
                    third: 23_456,
                    ..lasting(9, 300, 25)
                }
            ),
            entry(
                6,
                LastingView {
                    amount: -14,
                    third: 23_456,
                    ..lasting(4, -7, 1)
                }
            ),
        ],
        "the guest's bearer and reserved number are not read back"
    );
    let delta = |vitality, force_points| StatDelta {
        vitality,
        force_points,
    };
    assert_eq!(deltas, [delta(-80, 29), delta(-80, 7)]);
    let mut one = entry(4, lasting(9, 300, 25));
    let mut out = StatDelta::default();
    status.tick(&mut one, 123_456, 40, &mut out);
    assert_eq!((one, out), (entries[0], deltas[0]), "one entry alone");

    let power = WasmPowerEffect::new(&handle).expect("the power hook");
    let mut cmds = EffectCmds::default();
    power.apply(&cast(21, [1.0, 2.0, 3.0], &[7, 8]), &mut cmds);
    let dealt: Vec<(u32, i32)> = cmds
        .given()
        .iter()
        .map(|cmd| (cmd.who, cmd.amount))
        .collect();
    assert_eq!(dealt, [(7, 42), (8, 42)]);

    let tactic = WasmAiTactic::new(&handle).expect("the tactic hook");
    let mut bids = TacticBids::default();
    let view = ai_view(&[
        (5, 3.5, 400, 1, &[17, 2]),
        (6, 1.0, 900, 0, &[3]),
        (7, 2.0, 250, 1, &[]),
    ]);
    tactic.score(&view, &mut bids);
    let made: Vec<(u16, u32, u16)> = bids
        .given()
        .iter()
        .map(|bid| (bid.row, bid.score_permille, bid.tag))
        .collect();
    assert_eq!(
        made,
        [(17, 1000, 5 | status::SLOWED << 8)],
        "the host lowers the score of 1050 to 1000"
    );

    let saber = WasmSaberMove::new(&handle).expect("the lightsaber move hook");
    let mut factors = MoveMod::default();
    saber.eval_move(
        &MoveActor {
            id: 3,
            saber_move: 44,
            stance_set: 2,
            style: 3,
        },
        &mut factors,
    );
    assert_eq!(
        factors,
        MoveMod {
            damage_permille: 2000,
            swing_time_permille: 932,
            block_cost_permille: 1044,
        }
    );
    assert_eq!(handle.faults(), 0);
}

/// A step with more than `MOST_STATUS_ENTRIES` (85) entries is split into
/// calls of at most 85 entries, in order. Every entry is ticked once, with
/// the same result as alone. (proposed 2026-12-06, awaiting approval)
#[test]
fn status_hook_runs_in_batches() {
    assert_eq!(MOST_STATUS_ENTRIES, 85);
    let host = host();
    let Some(handle) = load(&host, "doubler") else {
        return;
    };
    let hook = WasmStatusEffect::new(&handle).expect("the status hook");
    let count = 2 * MOST_STATUS_ENTRIES + 30;
    let entries: Vec<StatusEntry> = (0..count as u32)
        .map(|at| entry(at / 3, lasting(at as u16, at as i16, 1000 + at)))
        .collect();
    let (batched, deltas) = tick_all(&hook, 77_000, 8, entries.clone());
    for (at, entry) in entries.into_iter().enumerate() {
        let alone = tick_all(&hook, 77_000, 8, vec![entry]);
        assert_eq!(
            (batched[at], deltas[at]),
            (alone.0[0], alone.1[0]),
            "entry {at}"
        );
        assert_eq!(batched[at].slot.amount, 2 * entry.slot.amount);
    }
    assert_eq!(handle.faults(), 0);
}

/// A guest that adds 1 to a counter in a `static` on every call sees the
/// counter as `init_post_load` left it on every call, because the host
/// restores the memory before each call. (proposed 2026-12-05, awaiting
/// approval)
#[test]
fn hidden_counter_is_reset_before_every_call() {
    let host = host();
    let Some(handle) = load(&host, "counter") else {
        return;
    };
    let hook = WasmDamageHook::new(&handle).expect("the damage hook");
    let factors: Vec<u32> = (0..5)
        .map(|_| {
            let mut acc = DamageMod::default();
            hook.on_damage(&damage_ctx(100), &[], &mut acc);
            acc.scale_permille
        })
        .collect();
    assert_eq!(factors, [1008; 5]);
}

/// A guest that loops forever runs out of fuel after `CALL_FUEL` units on
/// every run, its output is discarded, and the fault names the mod. A guest
/// that returns a status other than 0 has its output discarded too, from
/// its lightsaber move hook and from its status hook with three entries.
/// (proposed 2026-12-05, changed 2026-12-06, awaiting approval)
#[test]
fn looping_guest_runs_out_of_fuel() {
    let host = host();
    let Some(handle) = load(&host, "spin") else {
        return;
    };
    let hook = WasmDamageHook::new(&handle).expect("the damage hook");
    for run in 0..2 {
        let mut acc = DamageMod::default();
        let started = Instant::now();
        hook.on_damage(&damage_ctx(100), &[], &mut acc);
        eprintln!(
            "run {run}: the looping guest stopped after {:?}",
            started.elapsed()
        );
        assert_eq!(acc, DamageMod::default(), "the output is left as it was");
        assert_eq!(handle.with(|guest| guest.fuel_used()), CALL_FUEL);
        assert_eq!(
            handle.last_fault(),
            Some(ModFault::FuelExhausted {
                mod_id: "spin".to_string()
            })
        );
    }
    let saber = WasmSaberMove::new(&handle).expect("the lightsaber move hook");
    let mut factors = MoveMod::default();
    saber.eval_move(&MoveActor::default(), &mut factors);
    assert_eq!(factors, MoveMod::default(), "the output is left as it was");
    assert!(matches!(
        handle.last_fault(),
        Some(ModFault::BadOutput { mod_id, why }) if mod_id == "spin" && why.contains("returned 3")
    ));
    let status = WasmStatusEffect::new(&handle).expect("the status hook");
    let before = vec![entry(4, lasting(9, 300, 25)); 3];
    let (entries, deltas) = tick_all(&status, 1_000, 8, before.clone());
    assert_eq!(entries, before, "the entries are left as they were");
    assert_eq!(deltas, [StatDelta::default(); 3], "the deltas stay 0");
    assert_eq!(handle.faults(), 4);
    assert!(
        WasmPowerEffect::new(&handle).is_err(),
        "the guest has no power hook"
    );
}

/// What the hook function of an adversarial module does.
#[derive(Clone, Copy, PartialEq)]
enum Body {
    /// Adds 1 to the global and to the memory's first word, and writes the
    /// result of table slot 0 called with their sum as the damage factor.
    Fair,
    /// Does what `Fair` does, and then grows the memory by one page.
    GrowMemory,
    /// Does what `Fair` does, and then puts slot 1's function into slot 0.
    SetTable,
    /// Grows the table by 10,000,000 slots.
    GrowTable,
    /// Runs `unreachable`, which traps.
    Trap,
    /// Writes 0xFFFF_FFFF as the length of its output's list.
    LongList,
    /// Fills 16 MiB of memory in a loop with `memory.fill`.
    FillMemory,
}

/// A passive segment that an adversarial module has.
#[derive(Clone, Copy)]
enum Passive {
    Data,
    Element,
}

/// What an adversarial module built with `wasm-encoder` looks like.
#[derive(Clone, Copy)]
struct Adversary {
    export_global: bool,
    /// How many mutable globals the module defines.
    mutable_globals: u32,
    /// Extra export names that all point to mutable global 0.
    extra_global_exports: u32,
    /// Extra empty functions beyond the five built-in ones.
    extra_functions: u32,
    /// An import of a function `() -> i32`.
    import: Option<(&'static str, &'static str)>,
    memory_min: u64,
    memory_max: Option<u64>,
    tables: u32,
    table_max: Option<u64>,
    /// The type index of the hook function. Type 2 is the right one.
    hook_type: u32,
    /// The name the hook function is exported as.
    hook: &'static str,
    body: Body,
    passive: Option<Passive>,
    init: bool,
}

const FAIR: Adversary = Adversary {
    export_global: true,
    mutable_globals: 1,
    extra_global_exports: 0,
    extra_functions: 0,
    import: None,
    memory_min: 1,
    memory_max: Some(2),
    tables: 1,
    table_max: Some(2),
    hook_type: 2,
    hook: EXPORT_DAMAGE,
    body: Body::Fair,
    passive: None,
    init: true,
};

/// A module with a mutable global, a table of two functions that it does
/// not export, and a memory of one page. `init_post_load` sets the global
/// to 10 and the memory's first word to 5. Slot 0 of the table adds 1, and
/// slot 1 multiplies by 3 and adds 7. With the `Fair` body each call makes
/// the factor 16 when the host resets the global and the memory before
/// every call. Without the reset, the second call makes 18.
fn adversary(shape: Adversary) -> Vec<u8> {
    let mut module = Module::new();
    let mut types = TypeSection::new();
    types.ty().function([], []);
    types.ty().function([], [ValType::I32]);
    types.ty().function([ValType::I32; 4], [ValType::I32]);
    types.ty().function([ValType::I32], [ValType::I32]);
    module.section(&types);

    let imported = u32::from(shape.import.is_some());
    if let Some((from, name)) = shape.import {
        let mut imports = ImportSection::new();
        imports.import(from, name, EntityType::Function(1));
        module.section(&imports);
    }

    let mut functions = FunctionSection::new();
    for ty in [3, 3, 0, 1, shape.hook_type] {
        functions.function(ty);
    }
    for _ in 0..shape.extra_functions {
        functions.function(0);
    }
    module.section(&functions);
    let [add_one, times_three, init, io, hook] = [0, 1, 2, 3, 4].map(|at| at + imported);

    let mut tables = TableSection::new();
    for _ in 0..shape.tables {
        tables.table(TableType {
            element_type: RefType::FUNCREF,
            table64: false,
            minimum: 2,
            maximum: shape.table_max,
            shared: false,
        });
    }
    module.section(&tables);
    let mut memories = MemorySection::new();
    memories.memory(MemoryType {
        minimum: shape.memory_min,
        maximum: shape.memory_max,
        memory64: false,
        shared: false,
        page_size_log2: None,
    });
    module.section(&memories);
    let mut globals = GlobalSection::new();
    for _ in 0..shape.mutable_globals {
        globals.global(
            GlobalType {
                val_type: ValType::I32,
                mutable: true,
                shared: false,
            },
            &ConstExpr::i32_const(0),
        );
    }
    module.section(&globals);

    let mut exports = ExportSection::new();
    exports.export("memory", ExportKind::Memory, 0);
    if shape.init {
        exports.export(EXPORT_INIT, ExportKind::Func, init);
    }
    exports.export(EXPORT_IO, ExportKind::Func, io);
    exports.export(shape.hook, ExportKind::Func, hook);
    if shape.export_global {
        for index in 0..shape.mutable_globals {
            if index == 0 {
                exports.export("leak", ExportKind::Global, 0);
            } else {
                exports.export(&format!("leak_{index}"), ExportKind::Global, index);
            }
        }
    }
    for index in 0..shape.extra_global_exports {
        exports.export(&format!("alias_{index}"), ExportKind::Global, 0);
    }
    module.section(&exports);

    let slots = || Elements::Functions(std::borrow::Cow::Owned(vec![add_one, times_three]));
    let mut elements = ElementSection::new();
    elements.active(Some(0), &ConstExpr::i32_const(0), slots());
    if let Some(Passive::Element) = shape.passive {
        elements.passive(slots());
    }
    module.section(&elements);

    let word = MemArg {
        offset: 0,
        align: 2,
        target: MemArgTarget::Memory(0),
        ordering: None,
    };
    let mut code = CodeSection::new();
    let mut f = Function::new([]);
    f.instructions().local_get(0).i32_const(1).i32_add().end();
    code.function(&f);
    let mut f = Function::new([]);
    f.instructions()
        .local_get(0)
        .i32_const(3)
        .i32_mul()
        .i32_const(7)
        .i32_add()
        .end();
    code.function(&f);
    let mut f = Function::new([]);
    f.instructions()
        .i32_const(10)
        .global_set(0)
        .i32_const(0)
        .i32_const(5)
        .i32_store(word)
        .end();
    code.function(&f);
    let mut f = Function::new([]);
    f.instructions().i32_const(1024).end();
    code.function(&f);
    let mut f = Function::new([(1, ValType::I32)]);
    let mut body = f.instructions();
    match shape.body {
        _ if shape.hook_type != 2 => {
            body.i32_const(0);
        }
        Body::Fair | Body::GrowMemory | Body::SetTable => {
            body
                // The global and the memory's first word, each 1 higher.
                .global_get(0)
                .i32_const(1)
                .i32_add()
                .global_set(0)
                .i32_const(0)
                .i32_const(0)
                .i32_load(word)
                .i32_const(1)
                .i32_add()
                .i32_store(word)
                // Slot 0 called with their sum before they rose.
                .global_get(0)
                .i32_const(0)
                .i32_load(word)
                .i32_add()
                .i32_const(2)
                .i32_sub()
                .i32_const(0)
                .call_indirect(0, 3)
                .local_set(4);
            if shape.body == Body::SetTable {
                body.i32_const(0).i32_const(1).table_get(0).table_set(0);
            }
            if shape.body == Body::GrowMemory {
                body.i32_const(1).memory_grow(0).drop();
            }
            // The result written as the damage factor.
            body.local_get(2).local_get(4).i32_store(word).i32_const(0);
        }
        Body::GrowTable => {
            body.ref_null(HeapType::FUNC)
                .i32_const(10_000_000)
                .table_grow(0)
                .drop()
                .i32_const(0);
        }
        Body::Trap => {
            body.unreachable();
        }
        Body::LongList => {
            body.local_get(2).i32_const(-1).i32_store(word).i32_const(0);
        }
        Body::FillMemory => {
            body.loop_(BlockType::Empty)
                .i32_const(0)
                .i32_const(0x55)
                .i32_const((MOST_MEMORY_PAGES * 65_536) as i32)
                .memory_fill(0)
                .br(0)
                .end()
                .i32_const(0);
        }
    }
    body.end();
    code.function(&f);
    for _ in 0..shape.extra_functions {
        let mut empty = Function::new([]);
        empty.instructions().end();
        code.function(&empty);
    }
    module.section(&code);

    if let Some(Passive::Data) = shape.passive {
        let mut data = DataSection::new();
        data.passive([1, 2, 3]);
        module.section(&data);
    }
    module.finish()
}

/// The guest of `shape`, validated and loaded without a cache.
fn load_adversary(host: &Host, shape: Adversary) -> GuestHandle {
    let validated = validate("bad", &adversary(shape)).expect("the module is valid");
    GuestHandle::new(Guest::load(host, &validated).expect("it loads"))
}

/// The damage factors of four calls of `handle`'s damage hook.
fn four_factors(handle: &GuestHandle) -> Vec<u32> {
    let hook = WasmDamageHook::new(handle).expect("the damage hook");
    (0..4)
        .map(|_| {
            let mut acc = DamageMod::default();
            hook.on_damage(&damage_ctx(100), &[], &mut acc);
            acc.scale_permille
        })
        .collect()
}

/// A module that tries to keep state where the host would not reset it,
/// in an unexported mutable global or a passive segment, is refused. So is
/// a module with two tables, with a table that declares no maximum or one
/// above 16,384 slots, or with an instruction that changes a table. The
/// fair module, whose table is not exported, is reset before every call
/// and makes the factor 16 four times. (proposed 2026-12-05, awaiting
/// approval)
#[test]
fn globals_tables_and_segments_are_refused_or_reset() {
    let refused = [
        (
            "an unexported mutable global",
            Adversary {
                export_global: false,
                ..FAIR
            },
            "mutable global 0 is not exported",
        ),
        (
            "a passive data segment",
            Adversary {
                passive: Some(Passive::Data),
                ..FAIR
            },
            "data segment 0 is passive",
        ),
        (
            "a passive element segment",
            Adversary {
                passive: Some(Passive::Element),
                ..FAIR
            },
            "element segment 1 is passive",
        ),
        (
            "two tables",
            Adversary { tables: 2, ..FAIR },
            "it has 2 tables",
        ),
        (
            "a table without a maximum",
            Adversary {
                table_max: None,
                ..FAIR
            },
            "table 0 declares no maximum",
        ),
        (
            "a table of 16,385 slots",
            Adversary {
                table_max: Some(16_385),
                ..FAIR
            },
            "may grow to 16385 slots",
        ),
        (
            "a hook that sets a table slot",
            Adversary {
                body: Body::SetTable,
                ..FAIR
            },
            "the instruction `table.set`",
        ),
        (
            "a hook that grows a table",
            Adversary {
                body: Body::GrowTable,
                ..FAIR
            },
            "the instruction `table.grow`",
        ),
    ];
    for (what, shape, why) in refused {
        assert_refused(what, &adversary(shape), why);
    }

    let host = host();
    let handle = load_adversary(&host, FAIR);
    assert_eq!(four_factors(&handle), [16; 4]);
    assert_eq!(handle.faults(), 0, "{:?}", handle.last_fault());
    assert_eq!(handle.with(|guest| guest.image_bytes()), 65_536);
}

/// A hook that grows its memory traps, even though the memory's maximum
/// would allow it. The output of each call is discarded, the memory keeps
/// its size, and the guest is never started again. A hook that runs
/// `unreachable` traps too. A hook that writes a list longer than its limit
/// makes a `BadOutput` fault, and its output is discarded. (proposed
/// 2026-12-06, awaiting approval)
#[test]
fn growth_traps_and_bad_lists_are_faults() {
    let host = host();
    for (body, why) in [
        (Body::GrowMemory, "grew its memory during a hook call"),
        (Body::Trap, "unreachable"),
    ] {
        let handle = load_adversary(&host, Adversary { body, ..FAIR });
        assert_eq!(
            four_factors(&handle),
            [DamageMod::default().scale_permille; 4],
            "the outputs are discarded"
        );
        assert_eq!(handle.faults(), 4);
        match handle.last_fault() {
            Some(ModFault::Trap { mod_id, why: said }) => {
                assert_eq!(mod_id, "bad");
                assert!(said.contains(why), "the trap says {said}");
            }
            other => panic!("expected a trap, got {other:?}"),
        }
        assert_eq!(handle.with(|guest| guest.image_bytes()), 65_536);
    }

    let handle = load_adversary(
        &host,
        Adversary {
            body: Body::LongList,
            hook: EXPORT_POWER,
            ..FAIR
        },
    );
    let mut cmds = EffectCmds::default();
    WasmPowerEffect::new(&handle)
        .expect("the power hook")
        .apply(&cast(21, [0.0; 3], &[]), &mut cmds);
    assert_eq!(cmds, EffectCmds::default(), "the output is discarded");
    assert!(matches!(
        handle.last_fault(),
        Some(ModFault::BadOutput { why, .. }) if why.contains("longer than its limit")
    ));
}

/// `validate` refuses `bytes` with an `Invalid` fault whose reason has
/// `why`.
fn assert_refused(what: &str, bytes: &[u8], why: &str) {
    match validate("bad", bytes) {
        Err(ModFault::Invalid { mod_id, why: said }) => {
            assert_eq!(mod_id, "bad");
            assert!(said.contains(why), "{what}: refused because {said}");
        }
        Err(other) => panic!("{what}: refused with {other}"),
        Ok(_) => panic!("{what}: accepted"),
    }
}

/// A module that imports anything but the trig functions, whose memory may
/// grow past 16 MiB or declares no maximum, that lacks `init_post_load`,
/// whose hook function has the wrong type, or that is no WebAssembly, is
/// refused. A module that imports a trig function with its right type is
/// not. (proposed 2026-12-05, awaiting approval)
#[test]
fn foreign_imports_and_open_memories_are_refused() {
    let refused: [(&str, Adversary, &str); 6] = [
        (
            "a clock import",
            Adversary {
                import: Some(("env", "clock")),
                ..FAIR
            },
            "imports `env.clock`",
        ),
        (
            "a trig import of the wrong type",
            Adversary {
                import: Some((IMPORT_MODULE, IMPORT_SIN_COS_DEG)),
                ..FAIR
            },
            "imports `kjk.sin_cos_deg`",
        ),
        (
            "a memory without a maximum",
            Adversary {
                memory_max: None,
                ..FAIR
            },
            "declares no maximum",
        ),
        (
            "a memory of 257 pages",
            Adversary {
                memory_max: Some(257),
                ..FAIR
            },
            "may grow to 257 pages",
        ),
        (
            "no init_post_load",
            Adversary {
                init: false,
                ..FAIR
            },
            "does not export the function `init_post_load`",
        ),
        (
            "a hook of the wrong type",
            Adversary {
                hook_type: 1,
                ..FAIR
            },
            "`kjk_on_damage` does not have the type",
        ),
    ];
    for (what, shape, why) in refused {
        assert_refused(what, &adversary(shape), why);
    }
    assert_refused(
        "no WebAssembly",
        b"\0asm\x01\0\0\0junk",
        "not valid WebAssembly",
    );
    if let Some(trig) = guest_bytes("trig") {
        let validated = validate("trig", &trig).expect("the trig guest imports the trig functions");
        assert_eq!(validated.hooks(), [EXPORT_POWER]);
    }
}

/// A module with `MOST_FUNCTIONS` (20,000) functions passes validation. A
/// module with one more function is refused before the engine compiles it.
/// (proposed 2026-12-06, awaiting approval)
#[test]
fn too_many_functions_is_refused() {
    const BASE_FUNCTIONS: u32 = 5;
    let at_limit = adversary(Adversary {
        extra_functions: MOST_FUNCTIONS - BASE_FUNCTIONS,
        ..FAIR
    });
    validate("ok", &at_limit).expect("a module at the function limit is valid");

    let over_limit = adversary(Adversary {
        extra_functions: MOST_FUNCTIONS - BASE_FUNCTIONS + 1,
        ..FAIR
    });
    assert_refused(
        "one function past the limit",
        &over_limit,
        &format!(
            "it has {} functions, and a mod may have at most {MOST_FUNCTIONS}",
            MOST_FUNCTIONS + 1
        ),
    );
}

/// A module with `MOST_EXPORTED_MUTABLE_GLOBALS` (16) mutable global exports
/// passes validation. A module with one more mutable global export is
/// refused, both when it defines 17 separate mutable globals and when it
/// exports one mutable global under 17 names. (proposed 2026-12-06, awaiting
/// approval)
#[test]
fn too_many_exported_mutable_globals_is_refused() {
    let at_limit = adversary(Adversary {
        mutable_globals: MOST_EXPORTED_MUTABLE_GLOBALS,
        ..FAIR
    });
    validate("ok", &at_limit).expect("a module at the mutable global export limit is valid");

    let expected = format!(
        "it has {} mutable global exports, and a mod may have at most {MOST_EXPORTED_MUTABLE_GLOBALS}",
        MOST_EXPORTED_MUTABLE_GLOBALS + 1
    );
    let separate = adversary(Adversary {
        mutable_globals: MOST_EXPORTED_MUTABLE_GLOBALS + 1,
        ..FAIR
    });
    assert_refused("17 separate mutable globals", &separate, &expected);

    let aliased = adversary(Adversary {
        mutable_globals: 1,
        extra_global_exports: MOST_EXPORTED_MUTABLE_GLOBALS,
        ..FAIR
    });
    assert_refused(
        "one mutable global exported under 17 names",
        &aliased,
        &expected,
    );
}

/// A hook that fills 16 MiB of memory in a loop with `memory.fill` runs out
/// of fuel quickly, because Wasmtime 51 charges one unit of fuel for each
/// byte that `memory.fill` touches. Its output is discarded, and the fault
/// is `FuelExhausted`. (proposed 2026-12-06, awaiting approval)
#[test]
fn memory_fill_loop_runs_out_of_fuel() {
    let host = host();
    let handle = load_adversary(
        &host,
        Adversary {
            memory_min: MOST_MEMORY_PAGES,
            memory_max: Some(MOST_MEMORY_PAGES),
            body: Body::FillMemory,
            ..FAIR
        },
    );
    let hook = WasmDamageHook::new(&handle).expect("the damage hook");
    for run in 0..2 {
        let mut acc = DamageMod::default();
        let started = Instant::now();
        hook.on_damage(&damage_ctx(100), &[], &mut acc);
        let elapsed = started.elapsed();
        eprintln!("run {run}: the 16 MiB memory.fill loop stopped after {elapsed:?}");
        assert!(
            elapsed < Duration::from_millis(500),
            "run {run}: expected the 16 MiB memory.fill loop to stop in under 500 ms, took {elapsed:?}"
        );
        assert_eq!(acc, DamageMod::default(), "the output is left as it was");
        assert_eq!(
            handle.last_fault(),
            Some(ModFault::FuelExhausted {
                mod_id: "bad".to_string()
            })
        );
    }
    assert_eq!(handle.faults(), 2);
}

/// One output of a pinned call, as text: the guest, the hook, the output's
/// fields, and the fuel the call used.
fn line(out: &mut String, guest: &str, hook: &str, value: &impl std::fmt::Debug, fuel: u64) {
    writeln!(out, "{guest} {hook} {value:?} fuel {fuel}").expect("a string takes any text");
}

/// The outputs of fixed calls of every test guest's hooks, as text.
fn pinned_outputs(host: &Host) -> Option<String> {
    let mut out = String::new();
    for name in ["doubler", "counter", "trig"] {
        let handle = load(host, name)?;
        let fuel = || handle.with(|guest| guest.fuel_used());
        if let Ok(hook) = WasmDamageHook::new(&handle) {
            for (damage, effects) in [
                (700, vec![lasting(9, 3, 0)]),
                (-5, vec![]),
                (i32::MAX, vec![lasting(1, -1, 2); 3]),
            ] {
                let mut acc = DamageMod::default();
                hook.on_damage(&damage_ctx(damage), &effects, &mut acc);
                line(&mut out, name, EXPORT_DAMAGE, &acc, fuel());
            }
        }
        if let Ok(hook) = WasmStatusEffect::new(&handle) {
            let steps = [
                (40, 8, vec![(300, 25), (i16::MAX, u32::MAX), (-7, 1)]),
                (u64::MAX, 0, vec![(1, 0)]),
                (
                    1_000,
                    1000,
                    (0..90).map(|at| (at as i16 - 45, at)).collect(),
                ),
            ];
            for (now_ms, dt_ms, slots) in steps {
                let entries = slots
                    .into_iter()
                    .enumerate()
                    .map(|(at, (amount, third))| entry(at as u32, lasting(9, amount, third)))
                    .collect();
                let written = tick_all(&hook, now_ms, dt_ms, entries);
                line(&mut out, name, EXPORT_STATUS, &written, fuel());
            }
        }
        if let Ok(hook) = WasmPowerEffect::new(&handle) {
            let casts = [
                cast(21, [1.0, 2.0, 3.0], &[7, 8]),
                cast(0, [-0.5, 1e-3, 1e6], &[]),
                cast(359, [f32::MAX, -f32::MAX, f32::MIN_POSITIVE], &[NO_ID; 16]),
                // Inputs that are not finite, for the trig imports. One NaN
                // has the sign bit and a payload, which an x86 and an ARM
                // processor would carry through differently.
                cast(0, [f32::NAN, 1.0, f32::INFINITY], &[]),
                cast(90, [f32::INFINITY, f32::NEG_INFINITY, f32::NAN], &[]),
                cast(
                    7,
                    [1.0, f32::from_bits(0xFFC0_0001), f32::NEG_INFINITY],
                    &[],
                ),
            ];
            for ctx in casts {
                let mut cmds = EffectCmds::default();
                hook.apply(&ctx, &mut cmds);
                line(&mut out, name, EXPORT_POWER, &cmds.given(), fuel());
            }
        }
        if let Ok(hook) = WasmAiTactic::new(&handle) {
            let views = [
                ai_view(&[(5, 3.5, 400, 1, &[17, 2]), (6, 1.0, 900, 0, &[3])]),
                ai_view(&[]),
                ai_view(&[(9, 0.25, 1000, 1, &[1, 2, 3, 4, 5, 6, 7, 8][..]); 16]),
            ];
            for view in views {
                let mut bids = TacticBids::default();
                hook.score(&view, &mut bids);
                line(&mut out, name, EXPORT_TACTIC, &bids.given(), fuel());
            }
        }
        if let Ok(hook) = WasmSaberMove::new(&handle) {
            for (saber_move, stance_set, style) in [(44, 2, 3), (0, 0, 0), (u16::MAX, 9, 7)] {
                let mut factors = MoveMod::default();
                let actor = MoveActor {
                    id: 3,
                    saber_move,
                    stance_set,
                    style,
                };
                hook.eval_move(&actor, &mut factors);
                line(&mut out, name, EXPORT_SABER_MOVE, &factors, fuel());
            }
        }
        assert_eq!(
            handle.faults(),
            0,
            "{name} faulted: {:?}",
            handle.last_fault()
        );
    }
    Some(out)
}

/// The BLAKE3 hash of `text`, in hex.
fn digest(text: &str) -> String {
    blake3::hash(text.as_bytes()).to_hex().to_string()
}

/// The outputs and the fuel of fixed calls of the test guests have the
/// pinned digest on every system, and so do the guests' bytes. The workflow
/// `wasm-determinism` runs this on Linux, Windows and macOS and compares
/// the digests that it writes to `KJK_WASM_DIGESTS`. (proposed 2026-12-05,
/// awaiting approval)
#[test]
fn outputs_have_the_pinned_digest() {
    const OUTPUTS: &str = "aa33cbd07e22c0274cea49ced5cd95799adb58dc573a225854e4cdb69c2c60f9";
    const BINARIES: &str = "5371ccdb11ad8787e8e6b484d4032b7b15bc16f654db0e6f4f7aad55dd638940";
    let host = host();
    let Some(outputs) = pinned_outputs(&host) else {
        return;
    };
    let mut binaries = String::new();
    for name in GUESTS {
        let bytes = guest_bytes(name).expect("the guests are built");
        writeln!(binaries, "{name} {}", blake3::hash(&bytes).to_hex()).expect("text");
    }
    let digests = format!(
        "outputs {}\nbinaries {}\n{outputs}{binaries}",
        digest(&outputs),
        digest(&binaries)
    );
    print!("{digests}");
    if let Ok(path) = std::env::var("KJK_WASM_DIGESTS") {
        std::fs::write(&path, &digests).expect("the digest file is written");
    }
    assert_eq!(digest(&outputs), OUTPUTS, "the outputs:\n{outputs}");
    assert_eq!(
        digest(&binaries),
        BINARIES,
        "the guests' bytes:\n{binaries}"
    );
}

/// A module loaded twice through the compiled-module cache is compiled
/// once and read from the cache the second time, and both loads make the
/// same outputs. A cached file whose bytes were changed, or cut short, is
/// never loaded. The module is compiled again, the file is replaced, and
/// the outputs are the same. (proposed 2026-12-05, awaiting approval)
#[test]
fn compiled_modules_are_cached() {
    let Some(bytes) = guest_bytes("doubler") else {
        return;
    };
    let root = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("wasm-cache-store");
    let _ = std::fs::remove_dir_all(&root);
    let cache = store::Store::at(&root);
    let host = Host::with_cache(Some(cache.clone())).expect("the WASM engine");
    let validated = validate("doubler", &bytes).expect("valid");
    let path = cache.path(wasm_host::CACHE_KIND, &host.cache_key(&validated));
    assert!(!path.exists());
    let factors = || {
        let handle = GuestHandle::new(Guest::load(&host, &validated).expect("it loads"));
        assert!(path.is_file(), "the compiled module is in the cache");
        let mut factors = MoveMod::default();
        WasmSaberMove::new(&handle)
            .expect("the hook")
            .eval_move(&MoveActor::default(), &mut factors);
        factors
    };
    let first = factors();
    let written = std::fs::read(&path).expect("the cached file");
    assert_eq!(factors(), first, "read from the cache");
    assert_eq!(std::fs::read(&path).expect("the cached file"), written);

    let mut flipped = written.clone();
    let middle = flipped.len() / 2;
    flipped[middle] ^= 0x40;
    for (what, corrupt) in [
        ("a changed byte", flipped),
        ("a file cut short", written[..written.len() / 3].to_vec()),
        ("an empty file", Vec::new()),
    ] {
        std::fs::write(&path, &corrupt).expect("the corrupt file is written");
        assert_eq!(factors(), first, "{what}");
        assert_eq!(
            std::fs::read(&path).expect("the cached file"),
            written,
            "{what}: the file is compiled again and replaced"
        );
    }
    let _ = std::fs::remove_dir_all(&root);
}

/// `wasm_host::WASMTIME_VERSION`, which keys the cache, is the version of
/// Wasmtime in `Cargo.lock`. (proposed 2026-12-05, awaiting approval)
#[test]
fn wasmtime_version_is_the_locked_one() {
    let lock = std::fs::read_to_string(approved_tests::workspace().join("Cargo.lock"))
        .expect("Cargo.lock is readable");
    let entry = format!(
        "name = \"wasmtime\"\nversion = \"{}\"\n",
        wasm_host::WASMTIME_VERSION
    );
    assert!(lock.contains(&entry), "Cargo.lock has {entry:?}");
}

/// Prints what one call of the doubling guest's damage hook takes, with
/// the reset of its image. The test times 7 rounds of 20,000 calls and
/// prints the median round's time of one call. It also times 7 rounds of
/// 2,000 steps of the status hook with 160 entries, which the host passes
/// in 2 guest calls, and prints the median time of one step, of one guest
/// call and of one entry. Nothing is asserted.
#[test]
fn one_call_takes() {
    let host = host();
    let Some(handle) = load(&host, "doubler") else {
        return;
    };
    let hook = WasmDamageHook::new(&handle).expect("the damage hook");
    let calls = 20_000;
    let mut rounds: Vec<_> = (0..7)
        .map(|_| {
            let started = Instant::now();
            for _ in 0..calls {
                let mut acc = DamageMod::default();
                hook.on_damage(&damage_ctx(700), &[lasting(9, 3, 0)], &mut acc);
                std::hint::black_box(acc);
            }
            started.elapsed() / calls
        })
        .collect();
    rounds.sort();
    let image = handle.with(|guest| guest.image_bytes());
    eprintln!(
        "one damage hook call with the reset of a {image}-byte image took {:?} (median of 7 rounds)",
        rounds[3]
    );

    let status = WasmStatusEffect::new(&handle).expect("the status hook");
    const ENTRIES: usize = 160;
    let steps = 2_000;
    let mut entries = vec![entry(3, lasting(9, 3, 0)); ENTRIES];
    let mut out = vec![StatDelta::default(); ENTRIES];
    let mut rounds: Vec<_> = (0..7)
        .map(|_| {
            let started = Instant::now();
            for _ in 0..steps {
                out.fill(StatDelta::default());
                status.tick_all(40_000, 8, &mut entries, &mut out);
                std::hint::black_box(&out);
            }
            started.elapsed() / steps
        })
        .collect();
    rounds.sort();
    let calls = ENTRIES.div_ceil(MOST_STATUS_ENTRIES) as u32;
    eprintln!(
        "one batched status step of {ENTRIES} entries ({calls} guest calls) took {:?}, \
         {:?} per guest call and {:?} per entry (median of 7 rounds)",
        rounds[3],
        rounds[3] / calls,
        rounds[3] / ENTRIES as u32
    );
}
