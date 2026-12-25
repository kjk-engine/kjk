//! Compiled Tier-2 Rhai script module with pooled `Scope`, `InitTemplate`
//! constant preservation, static host filters, and `EventHook`/`SaveUpgradeHook`
//! trait implementations.

use std::collections::BTreeSet;
use std::fmt;
use std::sync::{Arc, Mutex};

use rhai::{AST, CallFnOptions, Dynamic, Engine, FuncArgs, Map, Module, Scope};
use sim_core::cold_cx::{ColdCx, DeferredModEvent, SaveUpgradeHook, canon_f32};
use sim_core::events::{ENGINE, EventHook, topic_matches};
use sim_core::sim_v7::SimV7Host;

use crate::bridge::{BridgeGuard, ScriptRecordTable, ScriptRpcBridge};
use crate::engine::{EngineCounters, build_hardened_engine};
use crate::limits::{
    CALL_OPS_BUDGET, FORBIDDEN_HOT_HOOKS, MAX_INIT_OPS, MAX_SCRIPT_SOURCE_BYTES, check_data_size,
};

/// Errors produced when loading, validating, or executing a Tier-2 script.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScriptError {
    SourceTooLarge {
        len: usize,
        max: usize,
    },
    Compile(String),
    ForbiddenHook {
        mod_id: String,
        name: String,
    },
    InitFault {
        mod_id: String,
        why: String,
    },
    MissingHook {
        mod_id: String,
        hook: String,
    },
    Runtime {
        mod_id: String,
        hook: String,
        why: String,
    },
    InvalidReturn {
        mod_id: String,
        hook: String,
        why: String,
    },
}

impl fmt::Display for ScriptError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::SourceTooLarge { len, max } => {
                write!(f, "script source is {len} bytes (limit {max} bytes)")
            }
            Self::Compile(why) => write!(f, "script compile error: {why}"),
            Self::ForbiddenHook { mod_id, name } => write!(
                f,
                "mod {mod_id:?} Tier-2 script defines forbidden hot hook `{name}` (use Tier-3 WASM for per-tick hooks)"
            ),
            Self::InitFault { mod_id, why } => {
                write!(f, "mod {mod_id:?} script top-level init failed: {why}")
            }
            Self::MissingHook { mod_id, hook } => {
                write!(f, "mod {mod_id:?} script does not define `{hook}`")
            }
            Self::Runtime { mod_id, hook, why } => {
                write!(f, "mod {mod_id:?} script `{hook}` faulted: {why}")
            }
            Self::InvalidReturn { mod_id, hook, why } => {
                write!(f, "mod {mod_id:?} script `{hook}` invalid return: {why}")
            }
        }
    }
}

impl std::error::Error for ScriptError {}

/// Static host-side event filter so cold events that do not match a script's
/// declared tags/topics skip Rhai invocation completely (0 script ops).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ScriptFilter {
    /// Allowed event topic patterns (empty = match all topics).
    pub topics: Vec<String>,
    /// Allowed module tags for `on_module_enter` (empty = match all).
    pub modules: Vec<String>,
    /// Allowed trigger tags for `on_trigger` (empty = match all).
    pub triggers: Vec<String>,
    /// Allowed item tags for `on_item_use` (empty = match all).
    pub items: Vec<String>,
    /// Allowed entity tags for `on_entity_death` (empty = match all).
    pub entities: Vec<String>,
    /// Allowed quest IDs for `on_quest_stage` (empty = match all).
    pub quests: Vec<String>,
}

impl ScriptFilter {
    pub fn matches_topic(&self, topic: &str) -> bool {
        self.topics.is_empty() || self.topics.iter().any(|pat| topic_matches(pat, topic))
    }

    pub fn matches_module(&self, tag: &str) -> bool {
        self.modules.is_empty() || self.modules.iter().any(|t| t == tag)
    }

    pub fn matches_trigger(&self, tag: &str) -> bool {
        self.triggers.is_empty() || self.triggers.iter().any(|t| t == tag)
    }

    pub fn matches_item(&self, tag: &str) -> bool {
        self.items.is_empty() || self.items.iter().any(|t| t == tag)
    }

    pub fn matches_entity(&self, tag: &str) -> bool {
        self.entities.is_empty() || self.entities.iter().any(|t| t == tag)
    }

    pub fn matches_quest(&self, quest_id: &str) -> bool {
        self.quests.is_empty() || self.quests.iter().any(|q| q == quest_id)
    }
}

/// One compiled, validated Tier-2 Rhai script module ready for deterministic
/// authority-only cold hook execution.
pub struct ScriptModule {
    mod_id: String,
    engine: Engine,
    ast: AST,
    scope: Mutex<Scope<'static>>,
    init_const_count: usize,
    functions: BTreeSet<String>,
    counters: EngineCounters,
    filter: ScriptFilter,
    records: Option<Arc<ScriptRecordTable>>,
    source_digest: [u8; 32],
}

impl ScriptModule {
    /// Compiles, validates, runs one-time top-level constant initialization,
    /// and permanently strips top-level statements (`clone_functions_only`).
    pub fn load(
        mod_id: impl Into<String>,
        source: &str,
        filter: ScriptFilter,
    ) -> Result<Self, ScriptError> {
        let mod_id = mod_id.into();
        if source.len() > MAX_SCRIPT_SOURCE_BYTES {
            return Err(ScriptError::SourceTooLarge {
                len: source.len(),
                max: MAX_SCRIPT_SOURCE_BYTES,
            });
        }
        let source_digest = *blake3::hash(source.as_bytes()).as_bytes();
        let counters = EngineCounters::new();
        let mut engine = build_hardened_engine(mod_id.clone(), &counters);

        let raw_ast = engine
            .compile(source)
            .map_err(|e| ScriptError::Compile(e.to_string()))?;

        // Zero `internals` feature needed: inspect every declared function via
        // `AST::iter_functions()` and reject forbidden hot-hook names at load time.
        let mut functions = BTreeSet::new();
        for func in raw_ast.iter_functions() {
            let name = func.name;
            if FORBIDDEN_HOT_HOOKS.contains(&name) {
                return Err(ScriptError::ForbiddenHook {
                    mod_id,
                    name: name.to_string(),
                });
            }
            functions.insert(name.to_string());
        }

        // Run top-level constant/template initialization ONCE without ColdCx.
        let mut scope = Scope::new();
        counters.reset(MAX_INIT_OPS);
        if let Err(err) = engine.run_ast_with_scope(&mut scope, &raw_ast) {
            return Err(ScriptError::InitFault {
                mod_id,
                why: err.to_string(),
            });
        }
        for (_, _, val) in scope.iter_raw() {
            check_data_size(val).map_err(|why| ScriptError::InitFault {
                mod_id: mod_id.clone(),
                why,
            })?;
        }
        let init_const_count = scope.len();
        // Only the function that the game calls sees the scope. The functions that it calls in turn
        // find the constants here, unless a parameter or a variable has the same name.
        let mut constants = Module::new();
        for (name, _, value) in scope.iter_raw().filter(|(_, is_constant, _)| *is_constant) {
            constants.set_var(name, value.clone());
        }
        engine.register_global_module(constants.into());

        // Permanently strip top-level statements so subsequent cold hook calls
        // can never re-execute top-level code.
        let ast = raw_ast.clone_functions_only();

        Ok(Self {
            mod_id,
            engine,
            ast,
            scope: Mutex::new(scope),
            init_const_count,
            functions,
            counters,
            filter,
            records: None,
            source_digest,
        })
    }

    /// Attaches an immutable custom record table for `record_get(...)` lookups.
    pub fn with_records(mut self, records: Arc<ScriptRecordTable>) -> Self {
        self.records = Some(records);
        self
    }

    pub fn mod_id(&self) -> &str {
        &self.mod_id
    }

    pub fn source_digest(&self) -> [u8; 32] {
        self.source_digest
    }

    pub fn init_const_count(&self) -> usize {
        self.init_const_count
    }

    pub fn filter(&self) -> &ScriptFilter {
        &self.filter
    }

    pub fn has_function(&self, name: &str) -> bool {
        self.functions.contains(name)
    }

    pub fn functions(&self) -> &BTreeSet<String> {
        &self.functions
    }

    /// Number of Rhai ops consumed by the most recent cold hook call.
    pub fn last_ops_used(&self) -> u64 {
        self.counters.used()
    }

    /// Invokes a named cold hook function with a fresh `CALL_OPS_BUDGET`,
    /// rewinding the pooled `Scope` back to `init_const_count` and executing
    /// with `eval_ast(false)`.
    pub fn call_hook(
        &self,
        hook: &str,
        args: impl FuncArgs,
        cx: &mut ColdCx<'_>,
        rpc: Option<&dyn ScriptRpcBridge>,
    ) -> Result<Dynamic, ScriptError> {
        self.call_hook_inner(hook, args, cx, rpc, None, true, CALL_OPS_BUDGET)
    }

    /// Invokes a named cold hook with an optional ABI v7 [`SimV7Host`] bridge
    /// attached so Rhai scripts can issue deterministic sim queries and commands.
    pub fn call_hook_with_sim(
        &self,
        hook: &str,
        args: impl FuncArgs,
        cx: &mut ColdCx<'_>,
        rpc: Option<&dyn ScriptRpcBridge>,
        sim_v7: &mut dyn SimV7Host,
        mod_index: u32,
    ) -> Result<Dynamic, ScriptError> {
        self.call_hook_inner(
            hook,
            args,
            cx,
            rpc,
            Some((sim_v7, mod_index)),
            true,
            CALL_OPS_BUDGET,
        )
    }

    /// Invokes a nested hook/helper function WITHOUT resetting the shared
    /// `on_progress` op counter, proving that `CALL_OPS_BUDGET` holds across
    /// chained/nested `call_fn` invocations.
    pub fn call_hook_accumulating(
        &self,
        hook: &str,
        args: impl FuncArgs,
        cx: &mut ColdCx<'_>,
        rpc: Option<&dyn ScriptRpcBridge>,
    ) -> Result<Dynamic, ScriptError> {
        self.call_hook_inner(hook, args, cx, rpc, None, false, CALL_OPS_BUDGET)
    }

    #[allow(clippy::too_many_arguments)]
    fn call_hook_inner(
        &self,
        hook: &str,
        args: impl FuncArgs,
        cx: &mut ColdCx<'_>,
        rpc: Option<&dyn ScriptRpcBridge>,
        sim_v7: Option<(&mut dyn SimV7Host, u32)>,
        reset_budget: bool,
        budget: u64,
    ) -> Result<Dynamic, ScriptError> {
        if !self.functions.contains(hook) {
            return Err(ScriptError::MissingHook {
                mod_id: self.mod_id.clone(),
                hook: hook.to_string(),
            });
        }

        let mut scope = self
            .scope
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        scope.rewind(self.init_const_count);

        if reset_budget {
            self.counters.reset(budget);
        }

        let records_ref = self.records.as_deref();
        // SAFETY: `_guard` lives strictly inside this stack frame and is dropped
        // before `cx`, `rpc`, `records_ref`, or `sim_v7` can be invalidated.
        let _guard = unsafe {
            BridgeGuard::enter(
                cx,
                rpc,
                records_ref,
                sim_v7,
                Arc::clone(&self.counters.ops_used),
                budget,
            )
        };

        let opts = CallFnOptions::new().eval_ast(false);
        let value: Dynamic = self
            .engine
            .call_fn_with_options(opts, &mut scope, &self.ast, hook, args)
            .map_err(|err| {
                let why = match err.as_ref() {
                    rhai::EvalAltResult::ErrorTerminated(token, _) => {
                        format!("script terminated: {token}")
                    }
                    other => other.to_string(),
                };
                ScriptError::Runtime {
                    mod_id: self.mod_id.clone(),
                    hook: hook.to_string(),
                    why,
                }
            })?;

        check_data_size(&value).map_err(|why| ScriptError::InvalidReturn {
            mod_id: self.mod_id.clone(),
            hook: hook.to_string(),
            why,
        })?;

        Ok(value)
    }

    // ── Convenience typed wrappers for the 8 authority-only cold hooks ──

    pub fn on_module_enter(
        &self,
        module_tag: &str,
        cx: &mut ColdCx<'_>,
        rpc: Option<&dyn ScriptRpcBridge>,
    ) -> Result<(), ScriptError> {
        if !self.filter.matches_module(module_tag) || !self.has_function("on_module_enter") {
            return Ok(());
        }
        let mut ctx = Map::new();
        ctx.insert("module_tag".into(), Dynamic::from(module_tag.to_string()));
        let _ = self.call_hook("on_module_enter", (ctx,), cx, rpc)?;
        Ok(())
    }

    pub fn on_trigger(
        &self,
        trigger_tag: &str,
        actor_id: u32,
        cx: &mut ColdCx<'_>,
        rpc: Option<&dyn ScriptRpcBridge>,
    ) -> Result<(), ScriptError> {
        if !self.filter.matches_trigger(trigger_tag) || !self.has_function("on_trigger") {
            return Ok(());
        }
        let mut ctx = Map::new();
        ctx.insert("trigger".into(), Dynamic::from(trigger_tag.to_string()));
        ctx.insert("actor".into(), Dynamic::from(i64::from(actor_id)));
        let _ = self.call_hook("on_trigger", (ctx,), cx, rpc)?;
        Ok(())
    }

    /// Read-only dialog condition hook. Enforces `cx.is_read_only()` so
    /// condition evaluation can never mutate KV, RNG, or emit events.
    pub fn on_dialog_cond(
        &self,
        cond_tag: &str,
        speaker_id: u32,
        cx: &mut ColdCx<'_>,
        rpc: Option<&dyn ScriptRpcBridge>,
    ) -> Result<bool, ScriptError> {
        if !cx.is_read_only() {
            return Err(ScriptError::Runtime {
                mod_id: self.mod_id.clone(),
                hook: "on_dialog_cond".to_string(),
                why: "on_dialog_cond must run with a read-only ColdCx".to_string(),
            });
        }
        if !self.has_function("on_dialog_cond") {
            return Ok(true);
        }
        let mut ctx = Map::new();
        ctx.insert("tag".into(), Dynamic::from(cond_tag.to_string()));
        ctx.insert("speaker".into(), Dynamic::from(i64::from(speaker_id)));
        let val = self.call_hook("on_dialog_cond", (ctx,), cx, rpc)?;
        val.as_bool().map_err(|_| ScriptError::InvalidReturn {
            mod_id: self.mod_id.clone(),
            hook: "on_dialog_cond".to_string(),
            why: "on_dialog_cond must return a bool".to_string(),
        })
    }

    pub fn on_dialog_action(
        &self,
        action_tag: &str,
        speaker_id: u32,
        cx: &mut ColdCx<'_>,
        rpc: Option<&dyn ScriptRpcBridge>,
    ) -> Result<(), ScriptError> {
        if !self.has_function("on_dialog_action") {
            return Ok(());
        }
        let mut ctx = Map::new();
        ctx.insert("tag".into(), Dynamic::from(action_tag.to_string()));
        ctx.insert("speaker".into(), Dynamic::from(i64::from(speaker_id)));
        let _ = self.call_hook("on_dialog_action", (ctx,), cx, rpc)?;
        Ok(())
    }

    pub fn on_item_use(
        &self,
        item_tag: &str,
        user_id: u32,
        target_id: u32,
        cx: &mut ColdCx<'_>,
        rpc: Option<&dyn ScriptRpcBridge>,
    ) -> Result<(), ScriptError> {
        if !self.filter.matches_item(item_tag) || !self.has_function("on_item_use") {
            return Ok(());
        }
        let mut ctx = Map::new();
        ctx.insert("item".into(), Dynamic::from(item_tag.to_string()));
        ctx.insert("user".into(), Dynamic::from(i64::from(user_id)));
        ctx.insert("target".into(), Dynamic::from(i64::from(target_id)));
        let _ = self.call_hook("on_item_use", (ctx,), cx, rpc)?;
        Ok(())
    }

    pub fn on_entity_death(
        &self,
        victim_tag: &str,
        victim_id: u32,
        killer_id: u32,
        cx: &mut ColdCx<'_>,
        rpc: Option<&dyn ScriptRpcBridge>,
    ) -> Result<(), ScriptError> {
        if !self.filter.matches_entity(victim_tag) || !self.has_function("on_entity_death") {
            return Ok(());
        }
        let mut ctx = Map::new();
        ctx.insert("victim_tag".into(), Dynamic::from(victim_tag.to_string()));
        ctx.insert("victim".into(), Dynamic::from(i64::from(victim_id)));
        ctx.insert("killer".into(), Dynamic::from(i64::from(killer_id)));
        let _ = self.call_hook("on_entity_death", (ctx,), cx, rpc)?;
        Ok(())
    }

    pub fn on_quest_stage(
        &self,
        quest_id: &str,
        stage: i64,
        cx: &mut ColdCx<'_>,
        rpc: Option<&dyn ScriptRpcBridge>,
    ) -> Result<(), ScriptError> {
        if !self.filter.matches_quest(quest_id) || !self.has_function("on_quest_stage") {
            return Ok(());
        }
        let mut ctx = Map::new();
        ctx.insert("quest".into(), Dynamic::from(quest_id.to_string()));
        ctx.insert("stage".into(), Dynamic::from(stage));
        let _ = self.call_hook("on_quest_stage", (ctx,), cx, rpc)?;
        Ok(())
    }
}

impl ScriptModule {
    /// Calls `on_event`, whose script may ask the services of `rpc`.
    pub fn on_event_with(
        &self,
        event: &DeferredModEvent,
        wave: u16,
        cx: &mut ColdCx<'_>,
        rpc: Option<&dyn ScriptRpcBridge>,
    ) -> Result<(), String> {
        if !self.filter.matches_topic(&event.topic) || !self.has_function("on_event") {
            return Ok(());
        }
        // Compile-time guard: Rhai `payload_bytes` array can always hold a full
        // `MAX_EVENT_PAYLOAD_BYTES` event payload without hitting `MAX_ARRAY_SIZE`.
        const _: () =
            assert!(sim_core::cold_cx::MAX_EVENT_PAYLOAD_BYTES <= crate::limits::MAX_ARRAY_SIZE);
        // Leave headroom under `MAX_STRING_SIZE = 1_024` for the 64-byte topic
        // while keeping lossy-decoded KOTOR cp1252 text readable when invalid UTF-8.
        const MAX_EVENT_PAYLOAD_STRING_BYTES: usize = 960;

        let mut ctx = Map::new();
        ctx.insert("topic".into(), Dynamic::from(event.topic.clone()));
        let payload_bytes: rhai::Array = event
            .payload
            .iter()
            .map(|&b| Dynamic::from(i64::from(b)))
            .collect();
        ctx.insert("payload_bytes".into(), Dynamic::from(payload_bytes));
        match std::str::from_utf8(&event.payload) {
            Ok(valid) => {
                ctx.insert("payload".into(), Dynamic::from(valid.to_owned()));
                ctx.insert("payload_utf8".into(), Dynamic::from(true));
            }
            Err(_) => {
                let mut lossy = String::from_utf8_lossy(&event.payload).into_owned();
                if lossy.len() > MAX_EVENT_PAYLOAD_STRING_BYTES {
                    let mut cut = MAX_EVENT_PAYLOAD_STRING_BYTES;
                    while cut > 0 && !lossy.is_char_boundary(cut) {
                        cut -= 1;
                    }
                    lossy.truncate(cut);
                }
                ctx.insert("payload".into(), Dynamic::from(lossy));
                ctx.insert("payload_utf8".into(), Dynamic::from(false));
            }
        }
        ctx.insert("wave".into(), Dynamic::from(i64::from(wave)));
        ctx.insert(
            "emitter_mod_index".into(),
            Dynamic::from(i64::from(event.emitter_mod_index)),
        );
        ctx.insert("sequence".into(), Dynamic::from(i64::from(event.sequence)));
        ctx.insert(
            "tick".into(),
            Dynamic::from(i64::try_from(event.tick).unwrap_or(i64::MAX)),
        );
        ctx.insert("cell".into(), Dynamic::from(i64::from(event.cell.0)));
        let actors: rhai::Array = event
            .actors
            .iter()
            .map(|actor| match actor {
                Some(id) => Dynamic::from(i64::from(id.0)),
                None => Dynamic::UNIT,
            })
            .collect();
        ctx.insert("actors".into(), Dynamic::from(actors));
        // The engine's own events have facts, each with a name.
        if event.emitter_mod_index == ENGINE {
            let text = std::str::from_utf8(&event.payload).unwrap_or_default();
            let facts = text.lines().filter_map(|line| line.split_once('='));
            let data: Map = facts
                .map(|(name, value)| (name.into(), Dynamic::from(value.to_owned())))
                .collect();
            ctx.insert("data".into(), Dynamic::from(data));
        }
        self.call_hook("on_event", (ctx,), cx, rpc)
            .map(|_| ())
            .map_err(|e| e.to_string())
    }
}

impl EventHook for ScriptModule {
    fn on_event(
        &self,
        event: &DeferredModEvent,
        wave: u16,
        cx: &mut ColdCx<'_>,
    ) -> Result<(), String> {
        self.on_event_with(event, wave, cx, None)
    }
}

/// Cloneable shared handle to a loaded [`ScriptModule`] (implements
/// [`EventHook`] and [`SaveUpgradeHook`] so one compiled script can be wired
/// into both `ModEventBus` and save-upgrade dispatch).
#[derive(Clone)]
pub struct ScriptHandle(Arc<ScriptModule>);

impl ScriptHandle {
    pub fn new(module: ScriptModule) -> Self {
        Self(Arc::new(module))
    }

    pub fn module(&self) -> &ScriptModule {
        &self.0
    }
}

impl std::ops::Deref for ScriptHandle {
    type Target = ScriptModule;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl EventHook for ScriptHandle {
    fn on_event(
        &self,
        event: &DeferredModEvent,
        wave: u16,
        cx: &mut ColdCx<'_>,
    ) -> Result<(), String> {
        self.0.on_event(event, wave, cx)
    }
}

impl SaveUpgradeHook for ScriptModule {
    fn on_save_upgrade(
        &self,
        from_schema: u32,
        to_schema: u32,
        cx: &mut ColdCx<'_>,
    ) -> Result<(), String> {
        if !self.has_function("on_save_upgrade") {
            return Ok(());
        }
        self.call_hook(
            "on_save_upgrade",
            (i64::from(from_schema), i64::from(to_schema)),
            cx,
            None,
        )
        .map(|_| ())
        .map_err(|e| e.to_string())
    }
}

impl SaveUpgradeHook for ScriptHandle {
    fn on_save_upgrade(
        &self,
        from_schema: u32,
        to_schema: u32,
        cx: &mut ColdCx<'_>,
    ) -> Result<(), String> {
        self.0.on_save_upgrade(from_schema, to_schema, cx)
    }
}

/// Canonical deterministic serialization of a Rhai `Dynamic` value into a
/// BLAKE3-hashable string (canonicalizes floats via `canon_f32` and orders map
/// keys via `rhai::Map`, which is a `BTreeMap`).
pub fn canonical_dynamic_string(val: &Dynamic) -> String {
    if val.is_unit() {
        return "()".to_string();
    }
    if let Ok(b) = val.as_bool() {
        return if b { "true" } else { "false" }.to_string();
    }
    if let Ok(i) = val.as_int() {
        return format!("i:{i}");
    }
    if let Ok(f) = val.as_float() {
        return format!("f:{:08x}", canon_f32(f));
    }
    if let Some(s) = val.read_lock::<rhai::ImmutableString>() {
        return format!("s:{:?}", s.as_str());
    }
    if let Some(arr) = val.read_lock::<rhai::Array>() {
        let parts: Vec<String> = arr.iter().map(canonical_dynamic_string).collect();
        return format!("[{}]", parts.join(","));
    }
    if let Some(map) = val.read_lock::<rhai::Map>() {
        let parts: Vec<String> = map
            .iter()
            .map(|(k, v)| format!("{:?}:{}", k.as_str(), canonical_dynamic_string(v)))
            .collect();
        return format!("{{{}}}", parts.join(","));
    }
    format!("other:{}", val.type_name())
}
