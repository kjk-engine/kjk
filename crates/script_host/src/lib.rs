//! Hardened deterministic Tier-2 cold event script host (`rhai = "=1.27.0"`).
//!
//! Runs authority-only cold lifecycle hooks (`on_module_enter`, `on_trigger`,
//! `on_dialog_cond`, `on_dialog_action`, `on_item_use`, `on_entity_death`,
//! `on_quest_stage`, `on_save_upgrade`) and `ModEventBus` (`on_event`) directly
//! over `sim_core::ColdCx` with atomic savepoint rollback on any fault.
//!
//! Hot per-tick hooks (`on_tick`, `on_update`, `on_move_tick`, `on_damage`,
//! `on_score`) are rejected at load time via `AST::iter_functions()`.

mod binary;
pub mod bridge;
mod campaign;
mod engine;
mod factions;
mod interact;
pub mod limits;
mod live;
pub mod module;
mod screens;

pub use binary::{Binary, MOST_BINARY_BYTES};
pub use bridge::{
    BinaryRpcOutcome, ScriptRecordTable, ScriptRpcBridge, ScriptRpcOutcome, dynamic_to_kv,
    kv_to_dynamic,
};
pub use limits::{
    ALLOWED_COLD_HOOKS, CALL_OPS_BUDGET, EVENT_OPS_BUDGET, FORBIDDEN_HOT_HOOKS, MAX_ARRAY_SIZE,
    MAX_CALL_LEVELS, MAX_DEBUG_LOGS_PER_CALL, MAX_EXPR_DEPTH, MAX_INIT_OPS, MAX_MAP_SIZE,
    MAX_RECURSIVE_DATA_NODES, MAX_SCRIPT_SOURCE_BYTES, MAX_STRING_SIZE, TIER2_OP_FUEL_WEIGHT,
    check_data_size,
};
pub use live::{ENGINE_HOOKS, LiveScript, ScriptEvents, ScriptTold};
pub use module::{
    ScriptCaps, ScriptError, ScriptFilter, ScriptHandle, ScriptModule, canonical_dynamic_string,
};
