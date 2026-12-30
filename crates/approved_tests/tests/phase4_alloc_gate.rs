//! Phase 4 PR 4.1 allocation regression gate (`docs/TESTS.md`).
//!
//! Pins steady-state heap allocation ceilings for:
//! 1. `SimWorld::restore_from` — verifies `History::reset_starting` map reuse,
//!    cached `restore_rows` `QueryState`, and removal of `RuleBook::clone` /
//!    `sanitize_weapon_pairs` from rollback rewinds.
//! 2. `SimWorld::advance_only` — pins unmodded tick allocations and verifies
//!    that mounted `ModComponentTables` (with live rows and zero despawns) add
//!    zero extra heap allocations per tick via despawn-tracked pruning.
//!
//! It also limits the memory of a co-op client with several cells.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::sync::Arc;

use sim::hooks::{ComponentDescriptor, ComponentSize, ComponentSync, Hooks, ModHooks};
use sim::{SimId, SimWorld, StepReason, TickInput, TickRate};

struct CountingAlloc;

thread_local! {
    static TRACKING: Cell<bool> = const { Cell::new(false) };
    static ALLOC_COUNT: Cell<usize> = const { Cell::new(0) };
    static ALLOC_BYTES: Cell<usize> = const { Cell::new(0) };
    static FREED_BYTES: Cell<usize> = const { Cell::new(0) };
}

// SAFETY: Delegates directly to `std::alloc::System` and only updates thread-local
// counters on the calling thread.
unsafe impl GlobalAlloc for CountingAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let ptr = unsafe { System.alloc(layout) };
        if !ptr.is_null() {
            TRACKING.with(|active| {
                if active.get() {
                    ALLOC_COUNT.with(|c| c.set(c.get().saturating_add(1)));
                    ALLOC_BYTES.with(|b| b.set(b.get().saturating_add(layout.size())));
                }
            });
        }
        ptr
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        if TRACKING.with(Cell::get) {
            FREED_BYTES.with(|b| b.set(b.get().saturating_add(layout.size())));
        }
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        let out = unsafe { System.realloc(ptr, layout, new_size) };
        if !out.is_null() {
            TRACKING.with(|active| {
                if active.get() {
                    ALLOC_COUNT.with(|c| c.set(c.get().saturating_add(1)));
                    ALLOC_BYTES.with(|b| b.set(b.get().saturating_add(new_size)));
                }
            });
        }
        out
    }
}

#[global_allocator]
static ALLOC: CountingAlloc = CountingAlloc;

fn measure_allocs<T>(f: impl FnOnce() -> T) -> (T, usize, usize) {
    ALLOC_COUNT.with(|c| c.set(0));
    ALLOC_BYTES.with(|b| b.set(0));
    TRACKING.with(|active| active.set(true));
    let value = f();
    TRACKING.with(|active| active.set(false));
    let count = ALLOC_COUNT.with(Cell::get);
    let bytes = ALLOC_BYTES.with(Cell::get);
    (value, count, bytes)
}

/// The megabytes that only `value` had.
fn megabytes_of<T>(value: T) -> f64 {
    FREED_BYTES.set(0);
    TRACKING.set(true);
    drop(value);
    TRACKING.set(false);
    FREED_BYTES.get() as f64 / 1e6
}

/// In the classic form a client has one ring of 128 snapshots. In the cell form
/// it has one of 64 for each cell. After the switch it must let the classic one
/// go, or it would need as much again for the rest of the session.
#[test]
fn a_client_with_cells_lets_its_classic_snapshots_go() {
    approved_tests::init_stage_plugins();
    let clients = [1, 2, 4].map(|cells| universe_host::probes::client_after(40, cells));
    let [classic, two, four] = clients.map(megabytes_of);
    assert!(classic > 1.0, "a client has snapshots: {classic:.1} MB");
    assert!(
        two < 1.25 * classic && four < 2.5 * classic,
        "a client needs {classic:.1} MB in the classic form, {two:.1} with two cells and {four:.1} with four"
    );
}

struct ComponentOnlyMods {
    descriptors: Vec<ComponentDescriptor>,
}

impl ModHooks for ComponentOnlyMods {
    fn hooks(&self) -> Hooks {
        Hooks {
            components: self.descriptors.clone(),
            ..Default::default()
        }
    }

    fn digest(&self) -> [u8; 32] {
        [0x41; 32]
    }

    fn components(&self) -> &[ComponentDescriptor] {
        &self.descriptors
    }
}

#[test]
fn restore_from_reuses_history_and_cached_query_with_minimal_allocs() {
    approved_tests::init_stage_plugins();
    let (level, start) = sim_probes::timing::crowd(40, false, 0);
    let mut world = SimWorld::from_snapshot(&start, level.clone()).expect("world");
    let rate = TickRate::default();
    let input = TickInput::default();

    // Warm up caches and history slots.
    for tick in 1..=60 {
        world.advance_only(tick, &input, rate.msec(tick), StepReason::Authority);
    }
    let rewind_snap = world.snapshot();
    for tick in 61..=110 {
        world.advance_only(tick, &input, rate.msec(tick), StepReason::Authority);
    }

    // One warm-up restore so any one-time table/buffer capacities settle.
    world
        .restore_from(&rewind_snap, &level)
        .expect("warm restore");
    for tick in 61..=110 {
        world.advance_only(tick, &input, rate.msec(tick), StepReason::Predict);
    }

    let (res, allocs, bytes) = measure_allocs(|| world.restore_from(&rewind_snap, &level));
    res.expect("measured restore");

    // Pre-PR-4.1 baseline on 40A was 59 allocs / 171,126 B per restore_from.
    // Reusing History::reset_starting + caching restore_rows + removing
    // sanitize_weapon_pairs/RuleBook::clone brings it down to ~10 allocs / ~1.6 KiB.
    assert!(
        allocs <= 12,
        "SimWorld::restore_from allocated {allocs} times ({bytes} bytes); expected <= 12 allocs"
    );
    assert!(
        bytes <= 4096,
        "SimWorld::restore_from allocated {bytes} bytes ({allocs} allocs); expected <= 4096 bytes"
    );
}

#[test]
fn advance_only_mod_component_pruning_adds_zero_steady_state_allocs() {
    approved_tests::init_stage_plugins();
    let (level, start) = sim_probes::timing::crowd(40, false, 0);
    let rate = TickRate::default();
    let input = TickInput::default();

    // 1. Unmodded world steady-state tick allocation measurement.
    let mut unmodded = SimWorld::from_snapshot(&start, level.clone()).expect("unmodded");
    for tick in 1..=40 {
        unmodded.advance_only(tick, &input, rate.msec(tick), StepReason::Authority);
    }
    let (_, unmodded_auth_allocs, unmodded_auth_bytes) = measure_allocs(|| {
        for tick in 41..=60 {
            unmodded.advance_only(tick, &input, rate.msec(tick), StepReason::Authority);
        }
    });
    let (_, unmodded_pred_allocs, _unmodded_pred_bytes) = measure_allocs(|| {
        for tick in 61..=80 {
            unmodded.advance_only(tick, &input, rate.msec(tick), StepReason::Predict);
        }
    });

    // Pin unmodded steady-state per-tick ceiling on 40-actor crowd (20 ticks).
    let unmodded_per_tick = unmodded_auth_allocs / 20;
    assert!(
        unmodded_per_tick <= 1500,
        "unmodded 40A advance_only regressed to {unmodded_per_tick} allocs/tick ({unmodded_auth_bytes} B / 20 ticks)"
    );

    // 2. Modded world with populated ModComponentTables and zero despawns.
    let descriptors = vec![
        ComponentDescriptor {
            mod_id: "alloc-gate".into(),
            component_id: "synced".into(),
            size: ComponentSize::Fixed(16),
            sync: ComponentSync::AllPeers,
            mod_index: 0,
            local_index: 0,
        },
        ComponentDescriptor {
            mod_id: "alloc-gate".into(),
            component_id: "auth".into(),
            size: ComponentSize::Fixed(8),
            sync: ComponentSync::AuthorityOnly,
            mod_index: 0,
            local_index: 1,
        },
    ];
    let mod_level = level
        .clone()
        .with_mods(Some(Arc::new(ComponentOnlyMods { descriptors })));
    let mut modded = SimWorld::from_snapshot(&start, mod_level.clone()).expect("modded world");
    // Seed component rows for every live entity in the start snapshot.
    {
        let ids: Vec<SimId> = start.entities.iter().map(|e| e.id).collect();
        let tables = modded.mod_components_mut();
        for id in ids {
            tables.set(0, id, vec![1u8; 16]);
            tables.set(1, id, vec![2u8; 8]);
        }
    }
    for tick in 1..=40 {
        modded.advance_only(tick, &input, rate.msec(tick), StepReason::Authority);
    }
    let (_, modded_auth_allocs, modded_auth_bytes) = measure_allocs(|| {
        for tick in 41..=60 {
            modded.advance_only(tick, &input, rate.msec(tick), StepReason::Authority);
        }
    });
    let (_, modded_pred_allocs, _) = measure_allocs(|| {
        for tick in 61..=80 {
            modded.advance_only(tick, &input, rate.msec(tick), StepReason::Predict);
        }
    });

    assert_eq!(
        modded_auth_allocs, unmodded_auth_allocs,
        "steady-state modded Authority advance_only added allocations over unmodded \
         (modded={modded_auth_allocs} / {modded_auth_bytes} B vs unmodded={unmodded_auth_allocs} / {unmodded_auth_bytes} B)"
    );
    assert_eq!(
        modded_pred_allocs, unmodded_pred_allocs,
        "steady-state modded Predict advance_only added allocations over unmodded \
         (modded={modded_pred_allocs} vs unmodded={unmodded_pred_allocs})"
    );
}
