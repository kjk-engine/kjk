//! Hardened Rhai `Engine` construction (`Engine::new_raw()` + deterministic
//! package allowlist + shared `on_progress` op counter + deterministic trig).

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

use rhai::packages::{
    BasicArrayPackage, BasicMapPackage, BitFieldPackage, CorePackage, LogicPackage,
    MoreStringPackage, Package,
};
use rhai::{Dynamic, Engine, EvalAltResult, OptimizationLevel};
use sim_core::cold_cx::{KvSync, canon_f32};

use crate::bridge;
use crate::limits::{
    CALL_OPS_BUDGET, MAX_ARRAY_SIZE, MAX_CALL_LEVELS, MAX_DEBUG_LOGS_PER_CALL, MAX_EXPR_DEPTH,
    MAX_MAP_SIZE, MAX_STRING_SIZE,
};
use crate::module::ScriptCaps;

/// Shared per-engine execution counters reset before each cold-hook invocation.
///
/// Crucially, `ops_used` is enforced inside `engine.on_progress(...)` instead
/// of Rhai's built-in `max_operations`, because Rhai's built-in counter resets
/// across nested `call_fn` invocations!
pub(crate) struct EngineCounters {
    pub ops_used: Arc<AtomicU64>,
    pub ops_budget: Arc<AtomicU64>,
    pub logs_used: Arc<AtomicU32>,
}

impl EngineCounters {
    pub fn new() -> Self {
        Self {
            ops_used: Arc::new(AtomicU64::new(0)),
            ops_budget: Arc::new(AtomicU64::new(CALL_OPS_BUDGET)),
            logs_used: Arc::new(AtomicU32::new(0)),
        }
    }

    pub fn reset(&self, budget: u64) {
        self.ops_used.store(0, Ordering::Relaxed);
        self.ops_budget.store(budget, Ordering::Relaxed);
        self.logs_used.store(0, Ordering::Relaxed);
    }

    pub fn used(&self) -> u64 {
        self.ops_used.load(Ordering::Relaxed)
    }

    pub fn limit(&self) -> u64 {
        self.ops_budget.load(Ordering::Relaxed)
    }
}

/// Builds a hardened, deterministic Rhai `Engine` following the locked Phase 4.6
/// specification:
/// - `Engine::new_raw()` + explicit deterministic package allowlist ONLY
///   (`CorePackage`, `BitFieldPackage`, `LogicPackage`, `BasicArrayPackage`,
///   `BasicMapPackage`, `MoreStringPackage`)
/// - OMITS `BasicMathPackage`, `BasicTimePackage`, `BasicBlobPackage`
/// - Disables `**` (`pow`)
/// - Pins `OptimizationLevel::Simple`
/// - Overrides `on_print`/`on_debug` to rate-limited `tracing::debug!`
/// - Registers portable `collision::trig` + `canon_f32` helpers and only the
///   `ColdCx` APIs permitted by `caps`
pub(crate) fn build_hardened_engine(
    mod_id: String,
    counters: &EngineCounters,
    caps: ScriptCaps,
) -> Engine {
    let mut engine = Engine::new_raw();

    CorePackage::new().register_into_engine(&mut engine);
    BitFieldPackage::new().register_into_engine(&mut engine);
    LogicPackage::new().register_into_engine(&mut engine);
    BasicArrayPackage::new().register_into_engine(&mut engine);
    BasicMapPackage::new().register_into_engine(&mut engine);
    MoreStringPackage::new().register_into_engine(&mut engine);

    engine.disable_symbol("**");
    engine.set_optimization_level(OptimizationLevel::Simple);

    engine.set_max_call_levels(MAX_CALL_LEVELS);
    engine.set_max_expr_depths(MAX_EXPR_DEPTH, MAX_EXPR_DEPTH);
    engine.set_max_string_size(MAX_STRING_SIZE);
    engine.set_max_array_size(MAX_ARRAY_SIZE);
    engine.set_max_map_size(MAX_MAP_SIZE);
    // Built-in `max_operations` resets on nested `call_fn`; disable it and
    // enforce the shared monotonic `on_progress` counter below instead.
    engine.set_max_operations(0);

    let ops_used = Arc::clone(&counters.ops_used);
    let ops_budget = Arc::clone(&counters.ops_budget);
    engine.on_progress(move |_local_ops| {
        let total = ops_used.fetch_add(1, Ordering::Relaxed).saturating_add(1);
        let budget = ops_budget.load(Ordering::Relaxed);
        if total > budget {
            Some(Dynamic::from(format!(
                "Tier-2 script exceeded op budget ({total} > {budget})"
            )))
        } else {
            None
        }
    });

    let log_mod = mod_id.clone();
    let logs_print = Arc::clone(&counters.logs_used);
    engine.on_print(move |text| {
        let count = logs_print.fetch_add(1, Ordering::Relaxed);
        if count < MAX_DEBUG_LOGS_PER_CALL {
            tracing::debug!(target: "kjk::script", mod_id = %log_mod, "{text}");
        }
    });

    let logs_debug = Arc::clone(&counters.logs_used);
    engine.on_debug(move |text, source, pos| {
        let count = logs_debug.fetch_add(1, Ordering::Relaxed);
        if count < MAX_DEBUG_LOGS_PER_CALL {
            tracing::debug!(
                target: "kjk::script",
                mod_id = %mod_id,
                source = source.unwrap_or(""),
                pos = %pos,
                "{text}"
            );
        }
    });

    register_deterministic_math(&mut engine);
    crate::binary::register(&mut engine);
    register_cold_cx_api(&mut engine, caps);
    engine
}

fn register_deterministic_math(engine: &mut Engine) {
    engine.register_fn("canon_f32", |v: f32| -> f32 {
        f32::from_bits(canon_f32(v))
    });
    engine.register_fn("sin_deg", |deg: f32| -> f32 {
        let (s, _) = collision::trig::sin_cos_deg(deg);
        f32::from_bits(canon_f32(s))
    });
    engine.register_fn("cos_deg", |deg: f32| -> f32 {
        let (_, c) = collision::trig::sin_cos_deg(deg);
        f32::from_bits(canon_f32(c))
    });
    engine.register_fn("sin_rad", |rad: f32| -> f32 {
        let (s, _) = collision::trig::sin_cos(rad);
        f32::from_bits(canon_f32(s))
    });
    engine.register_fn("cos_rad", |rad: f32| -> f32 {
        let (_, c) = collision::trig::sin_cos(rad);
        f32::from_bits(canon_f32(c))
    });
    engine.register_fn("atan2_deg", |y: f32, x: f32| -> f32 {
        f32::from_bits(canon_f32(collision::trig::atan2_deg(y, x)))
    });
    engine.register_fn("sqrt_f", |v: f32| -> f32 {
        f32::from_bits(canon_f32(v.sqrt()))
    });
    engine.register_fn("abs_i", |v: i64| -> i64 { v.saturating_abs() });
    engine.register_fn("min_i", |a: i64, b: i64| -> i64 { a.min(b) });
    engine.register_fn("max_i", |a: i64, b: i64| -> i64 { a.max(b) });
    engine.register_fn("clamp_i", |v: i64, lo: i64, hi: i64| -> i64 {
        if lo <= hi { v.clamp(lo, hi) } else { lo }
    });
    // Services answer with text, so a script needs a way to read a number from it.
    engine.register_fn(
        "parse_int",
        |text: &str| -> Result<i64, Box<EvalAltResult>> {
            (text.trim().parse()).map_err(|_| format!("{text:?} is not a whole number").into())
        },
    );
    engine.register_fn("abs_f", |v: f32| -> f32 {
        f32::from_bits(canon_f32(v.abs()))
    });
    engine.register_fn("min_f", |a: f32, b: f32| -> f32 {
        let out = if a.is_nan() || b.is_nan() {
            f32::NAN
        } else if a <= b {
            a
        } else {
            b
        };
        f32::from_bits(canon_f32(out))
    });
    engine.register_fn("max_f", |a: f32, b: f32| -> f32 {
        let out = if a.is_nan() || b.is_nan() {
            f32::NAN
        } else if a >= b {
            a
        } else {
            b
        };
        f32::from_bits(canon_f32(out))
    });
    engine.register_fn("clamp_f", |v: f32, lo: f32, hi: f32| -> f32 {
        let out = if v.is_nan() || lo.is_nan() || hi.is_nan() {
            f32::NAN
        } else if lo <= hi {
            v.clamp(lo, hi)
        } else {
            lo
        };
        f32::from_bits(canon_f32(out))
    });
    engine.register_fn("floor_i", |v: f32| -> i64 {
        if !v.is_finite() { 0 } else { v.floor() as i64 }
    });
    engine.register_fn("round_i", |v: f32| -> i64 {
        if !v.is_finite() {
            0
        } else {
            v.round_ties_even() as i64
        }
    });
}

fn register_cold_cx_api(engine: &mut Engine, caps: ScriptCaps) {
    if caps.kv {
        engine.register_fn("kv_get", |key: &str| {
            bridge::host_kv_get(KvSync::AuthorityOnly, key)
        });
        engine.register_fn("kv_get_synced", |key: &str| {
            bridge::host_kv_get(KvSync::AllPeers, key)
        });
        engine.register_fn("kv_read_exported", |target_mod: &str, key: &str| {
            bridge::host_kv_read_exported(target_mod, KvSync::AuthorityOnly, key)
        });
        engine.register_fn("kv_read_exported_synced", |target_mod: &str, key: &str| {
            bridge::host_kv_read_exported(target_mod, KvSync::AllPeers, key)
        });
        engine.register_fn("kv_set", |key: &str, val: Dynamic| {
            bridge::host_kv_set(KvSync::AuthorityOnly, key, val)
        });
        engine.register_fn("kv_set_synced", |key: &str, val: Dynamic| {
            bridge::host_kv_set(KvSync::AllPeers, key, val)
        });
        engine.register_fn("kv_remove", |key: &str| {
            bridge::host_kv_remove(KvSync::AuthorityOnly, key)
        });
        engine.register_fn("kv_remove_synced", |key: &str| {
            bridge::host_kv_remove(KvSync::AllPeers, key)
        });
    }
    engine.register_fn("rng_u32", bridge::host_rng_u32);
    if caps.interop {
        engine.register_fn("emit_event", |topic: &str, payload: Dynamic| {
            bridge::host_emit_event(topic, payload, [None, None])
        });
        engine.register_fn(
            "emit_event",
            |topic: &str, payload: Dynamic, first: Dynamic, second: Dynamic| {
                let actors = [bridge::actor(&first)?, bridge::actor(&second)?];
                bridge::host_emit_event(topic, payload, actors)
            },
        );
        engine.register_fn("emit_notice", bridge::host_emit_notice);
        engine.register_fn("permanent_id", bridge::host_permanent_id);
        engine.register_fn("entity_of", bridge::host_entity_of);
        engine.register_fn("service_has", bridge::host_service_has);
        engine.register_fn("service_call", bridge::host_service_call);
    }
    engine.register_fn("record_get", bridge::host_record_get);
    crate::campaign::register(engine, caps);
    crate::factions::register(engine, caps);
    crate::interact::register(engine, caps);
    crate::screens::register(engine, caps);

    // Sim ABI v7 deterministic read queries + validated SimCmd helpers.
    engine.register_fn(
        "list_active_combatants",
        bridge::host_list_active_combatants,
    );
    engine.register_fn("read_actor_summary", bridge::host_read_actor_summary);
    engine.register_fn("read_combat_sheet", bridge::host_read_combat_sheet);
    engine.register_fn("has_feat", bridge::host_has_feat);
    engine.register_fn("has_power", bridge::host_has_power);
    engine.register_fn("check_relation", bridge::host_check_relation);
    engine.register_fn("has_los", bridge::host_has_los);
    engine.register_fn("distance_m", bridge::host_distance_m);
    engine.register_fn(
        "read_script_queue_head",
        bridge::host_read_script_queue_head,
    );
    engine.register_fn("read_mod_setting", bridge::host_read_mod_setting);
    engine.register_fn("request_pause", bridge::host_request_pause);
    engine.register_fn("emit_combat_log", bridge::host_emit_combat_log);
    engine.register_fn(
        "emit_floating_feedback",
        bridge::host_emit_floating_feedback,
    );
    engine.register_fn("fire_script_event", bridge::host_fire_script_event);
    engine.register_fn("set_fighter_target", bridge::host_set_fighter_target);
}
