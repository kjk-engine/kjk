//! Hardened Tier-2 script execution limits and hook registries (PR 4.6).

use rhai::Dynamic;

/// Maximum total Rhai operations allowed across one cold-hook invocation,
/// including nested `call_fn` invocations, enforced by our shared `on_progress`
/// counter (never Rhai's built-in `max_operations`, which resets per nested call).
pub const CALL_OPS_BUDGET: u64 = 25_000;

/// Maximum operations allowed during one-time top-level constant initialization.
pub const MAX_INIT_OPS: u64 = 50_000;

/// Fuel weight per Tier-2 script op when bridging into a read-only WASM RPC
/// call (`1 script op = 10 WASM fuel units`).
pub const TIER2_OP_FUEL_WEIGHT: u64 = 10;

/// What one operation of a script counts toward the limit for the events of all mods in a tick
/// (`sim_core::events::MOST_FUEL_OF_EVENTS`). It is measured, so that a unit takes as long here
/// as in a module.
pub const OP_COST: u64 = 300;

/// What a call of a script counts for that limit, besides its operations.
pub const CALL_COST: u64 = 25_000;

/// Maximum call stack depth inside a Tier-2 script.
pub const MAX_CALL_LEVELS: usize = 16;

/// Maximum AST expression nesting depth (global and inside functions).
pub const MAX_EXPR_DEPTH: usize = 32;

/// Maximum UTF-8 byte length of a single Rhai string.
pub const MAX_STRING_SIZE: usize = 1_024;

/// Maximum element count of a single Rhai array.
pub const MAX_ARRAY_SIZE: usize = 512;

/// Maximum entry count of a single Rhai object map (`BTreeMap`).
pub const MAX_MAP_SIZE: usize = 256;

/// Maximum recursive value-tree nodes allowed in a single return value or
/// `InitTemplate` constant (guards against nested exponential graphs).
pub const MAX_RECURSIVE_DATA_NODES: usize = 4_096;

/// Maximum UTF-8 byte length of one `.rhai` script file.
pub const MAX_SCRIPT_SOURCE_BYTES: usize = 256 * 1024;

/// Maximum rate-limited `tracing::debug!` log lines emitted per cold hook call.
pub const MAX_DEBUG_LOGS_PER_CALL: u32 = 8;

/// The 8 authority-only cold lifecycle hooks plus `on_event` allowed on Tier-2
/// scripts. Hot/per-tick hooks are forbidden by construction.
pub const ALLOWED_COLD_HOOKS: &[&str] = &[
    "on_module_enter",
    "on_trigger",
    "on_dialog_cond",
    "on_dialog_action",
    "on_item_use",
    "on_entity_death",
    "on_quest_stage",
    "on_save_upgrade",
    "on_event",
];

/// Function names explicitly forbidden at load time so Tier-2 scripts can never
/// masquerade as per-tick hot hooks.
pub const FORBIDDEN_HOT_HOOKS: &[&str] = &[
    "on_tick",
    "on_update",
    "on_frame",
    "on_move_tick",
    "on_damage",
    "on_score",
    "kjk_tick",
    "kjk_move_tick",
    "kjk_on_damage",
    "kjk_score",
    "kjk_component_tick",
    "kjk_combat_tick",
    "kjk_on_mode_change",
];

/// Recursively checks that a Rhai `Dynamic` value satisfies string, array, map,
/// and total node-count caps (protects against nested OOM structures).
pub fn check_data_size(value: &Dynamic) -> Result<(), String> {
    let mut nodes = 0usize;
    check_data_size_inner(value, 0, &mut nodes)
}

fn check_data_size_inner(value: &Dynamic, depth: usize, nodes: &mut usize) -> Result<(), String> {
    if depth > MAX_EXPR_DEPTH {
        return Err(format!("script data nesting exceeds {MAX_EXPR_DEPTH}"));
    }
    *nodes += 1;
    if *nodes > MAX_RECURSIVE_DATA_NODES {
        return Err(format!(
            "script data total nodes exceed {MAX_RECURSIVE_DATA_NODES}"
        ));
    }
    if let Some(s) = value.read_lock::<rhai::ImmutableString>() {
        if s.len() > MAX_STRING_SIZE {
            return Err(format!(
                "script string length {} exceeds {MAX_STRING_SIZE}",
                s.len()
            ));
        }
        return Ok(());
    }
    if let Some(arr) = value.read_lock::<rhai::Array>() {
        if arr.len() > MAX_ARRAY_SIZE {
            return Err(format!(
                "script array length {} exceeds {MAX_ARRAY_SIZE}",
                arr.len()
            ));
        }
        for item in arr.iter() {
            check_data_size_inner(item, depth + 1, nodes)?;
        }
        return Ok(());
    }
    if let Some(map) = value.read_lock::<rhai::Map>() {
        if map.len() > MAX_MAP_SIZE {
            return Err(format!(
                "script map length {} exceeds {MAX_MAP_SIZE}",
                map.len()
            ));
        }
        for (k, v) in map.iter() {
            if k.len() > MAX_STRING_SIZE {
                return Err(format!(
                    "script map key length {} exceeds {MAX_STRING_SIZE}",
                    k.len()
                ));
            }
            check_data_size_inner(v, depth + 1, nodes)?;
        }
        return Ok(());
    }
    Ok(())
}
