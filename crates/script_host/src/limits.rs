//! Hardened Tier-2 script execution limits and hook registries (PR 4.6).

use rhai::Dynamic;

use crate::binary::Binary;

/// Maximum total Rhai operations allowed across one cold-hook invocation,
/// including nested `call_fn` invocations, enforced by our shared `on_progress`
/// counter (never Rhai's built-in `max_operations`, which resets per nested call).
pub const CALL_OPS_BUDGET: u64 = 25_000;

/// The same for a function that answers an event ([`most_ops`]). Scripts can hear events in every
/// tick, and a call that has begun goes on to its end. So one call may not use much more than the
/// event functions of all mods have in a tick. The longest call of the sample mods and projects
/// does 240 operations.
pub const EVENT_OPS_BUDGET: u64 = 5_000;

/// How many operations one call of the function `hook` can do. The condition of a conversation and
/// the change of an old save answer no event.
pub fn most_ops(hook: &str) -> u64 {
    let answers_event = ALLOWED_COLD_HOOKS.contains(&hook)
        && !["on_dialog_cond", "on_save_upgrade"].contains(&hook);
    match answers_event {
        true => EVENT_OPS_BUDGET,
        false => CALL_OPS_BUDGET,
    }
}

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

/// The most bytes that one return value has, and that all values have together which the top level
/// of a script leaves for its functions. A source of [`MAX_SCRIPT_SOURCE_BYTES`] cannot write as
/// much without a loop or a copy of another value.
pub const MAX_DATA_BYTES: usize = 4 * 1024 * 1024;

/// What each value counts toward [`MAX_DATA_BYTES`], besides its text and its `binary` bytes. It is
/// the same number on every computer, so that a script loads on all of them or on none.
const BYTES_OF_VALUE: usize = 16;

/// Recursively checks that a Rhai `Dynamic` value satisfies string, array, map,
/// total node-count and total byte caps (protects against nested OOM structures).
pub fn check_data_size(value: &Dynamic) -> Result<(), String> {
    DataSize::default().add(value)
}

/// Checks each of `values` like [`check_data_size`], and the bytes of all of them together.
pub fn check_data_of_top<'a>(values: impl Iterator<Item = &'a Dynamic>) -> Result<(), String> {
    let mut size = DataSize::default();
    for value in values {
        size.nodes = 0;
        size.add(value)?;
    }
    Ok(())
}

#[derive(Default)]
struct DataSize {
    nodes: usize,
    bytes: usize,
}

impl DataSize {
    fn add(&mut self, value: &Dynamic) -> Result<(), String> {
        self.add_inner(value, 0)
    }

    fn add_bytes(&mut self, bytes: usize) -> Result<(), String> {
        self.bytes += bytes;
        if self.bytes > MAX_DATA_BYTES {
            return Err(format!(
                "the values of the script need more than {MAX_DATA_BYTES} bytes together"
            ));
        }
        Ok(())
    }

    fn add_inner(&mut self, value: &Dynamic, depth: usize) -> Result<(), String> {
        if depth > MAX_EXPR_DEPTH {
            return Err(format!("script data nesting exceeds {MAX_EXPR_DEPTH}"));
        }
        self.nodes += 1;
        if self.nodes > MAX_RECURSIVE_DATA_NODES {
            return Err(format!(
                "script data total nodes exceed {MAX_RECURSIVE_DATA_NODES}"
            ));
        }
        self.add_bytes(BYTES_OF_VALUE)?;
        if let Some(bytes) = value.read_lock::<Binary>() {
            return self.add_bytes(bytes.as_slice().len());
        }
        if let Some(s) = value.read_lock::<rhai::ImmutableString>() {
            if s.len() > MAX_STRING_SIZE {
                return Err(format!(
                    "script string length {} exceeds {MAX_STRING_SIZE}",
                    s.len()
                ));
            }
            return self.add_bytes(s.len());
        }
        if let Some(arr) = value.read_lock::<rhai::Array>() {
            if arr.len() > MAX_ARRAY_SIZE {
                return Err(format!(
                    "script array length {} exceeds {MAX_ARRAY_SIZE}",
                    arr.len()
                ));
            }
            for item in arr.iter() {
                self.add_inner(item, depth + 1)?;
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
                self.add_bytes(k.len())?;
                self.add_inner(v, depth + 1)?;
            }
        }
        Ok(())
    }
}
