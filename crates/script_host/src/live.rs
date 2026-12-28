//! A mod's script in a running world: the engine's events call its hooks, it may ask the
//! services of other mods, and a meter counts what it costs.

use std::sync::Arc;
use std::time::Instant;

use mod_abi::NO_ID;
use sim_core::SimId;
use sim_core::cold_cx::{ColdCx, ConditionHook, DeferredModEvent, SaveUpgradeHook};
use sim_core::costs::{Meter, Peak};
use sim_core::events::{Actors, ENGINE, EventHook, Subscribed, fact, topics};

use crate::bridge::ScriptRpcBridge;
use crate::limits::{CALL_COST, CALL_OPS_BUDGET, OP_COST, TIER2_OP_FUEL_WEIGHT};
use crate::module::{ScriptError, ScriptHandle, ScriptModule};

/// The functions of a script that an event of the engine calls, each with the event's topic.
pub const ENGINE_HOOKS: [(&str, &str); 6] = [
    ("on_module_enter", topics::MODULE_ENTERED),
    ("on_entity_death", topics::CHARACTER_DIED),
    ("on_trigger", topics::TRIGGER_ENTERED),
    ("on_quest_stage", topics::QUEST_STAGE),
    ("on_item_use", topics::ITEM_USED),
    ("on_dialog_action", topics::DIALOG_ACTION),
];

/// A script of one world. The compiled module may be shared by several worlds.
#[derive(Clone)]
pub struct LiveScript {
    handle: ScriptHandle,
    services: Option<Arc<dyn ScriptRpcBridge + Send + Sync>>,
    meter: Arc<Meter>,
}

impl LiveScript {
    pub fn new(
        handle: ScriptHandle,
        services: Option<Arc<dyn ScriptRpcBridge + Send + Sync>>,
        meter: Arc<Meter>,
    ) -> Self {
        Self {
            handle,
            services,
            meter,
        }
    }

    /// Calls the script and counts what the call costs.
    fn run<T, E>(
        &self,
        cx: &mut ColdCx<'_>,
        call: impl FnOnce(&ScriptModule, &mut ColdCx<'_>, Option<&dyn ScriptRpcBridge>) -> Result<T, E>,
    ) -> Result<T, E> {
        let services = self.services.as_deref();
        let began = Instant::now();
        let result = call(
            &self.handle,
            &mut *cx,
            services.map(|services| services as &dyn ScriptRpcBridge),
        );
        let nanos = u64::try_from(began.elapsed().as_nanos()).unwrap_or(u64::MAX);
        let ops = self.handle.last_ops_used();
        cx.use_fuel(CALL_COST.saturating_add(ops.saturating_mul(OP_COST)));
        let fuel = ops * TIER2_OP_FUEL_WEIGHT;
        self.meter.add(1, fuel, nanos);
        // The limit of a script counts its operations, whichever of its functions runs.
        let limit = CALL_OPS_BUDGET;
        self.meter.used("the script", Peak { used: ops, limit });
        if result.is_err() {
            self.meter.fault();
        }
        result
    }
}

/// Calls the function of `ENGINE_HOOKS` that belongs to an event of the engine.
pub struct ScriptTold(pub LiveScript);

fn number(actor: Option<SimId>) -> u32 {
    actor.map_or(NO_ID, |id| id.0)
}

impl EventHook for ScriptTold {
    fn on_event(
        &self,
        event: &DeferredModEvent,
        _wave: u16,
        cx: &mut ColdCx<'_>,
    ) -> Result<(), String> {
        let text = |name: &str| fact(&event.payload, name).unwrap_or("");
        let [first, second] = event.actors.map(number);
        let called = self
            .0
            .run(cx, |script, cx, services| match event.topic.as_str() {
                topics::MODULE_ENTERED => script.on_module_enter(text("module"), cx, services),
                topics::CHARACTER_DIED => {
                    script.on_entity_death(text("tag"), first, second, cx, services)
                }
                topics::TRIGGER_ENTERED => script.on_trigger(text("tag"), first, cx, services),
                topics::QUEST_STAGE => {
                    let stage = text("stage").parse().unwrap_or(0);
                    script.on_quest_stage(text("quest"), stage, cx, services)
                }
                topics::ITEM_USED => script.on_item_use(text("item"), first, second, cx, services),
                topics::DIALOG_ACTION => script.on_dialog_action(text("tag"), first, cx, services),
                _ => Ok(()),
            });
        called.map_err(|error: ScriptError| error.to_string())
    }

    /// The names in `[scripts]` that the hook is only for.
    fn wants(&self, _mod_index: u32, event: &DeferredModEvent, _who: &dyn Actors) -> bool {
        let text = |name: &str| fact(&event.payload, name).unwrap_or("");
        let filter = self.0.handle.filter();
        let is_named = match event.topic.as_str() {
            topics::MODULE_ENTERED => filter.matches_module(text("module")),
            topics::CHARACTER_DIED => filter.matches_entity(text("tag")),
            topics::TRIGGER_ENTERED => filter.matches_trigger(text("tag")),
            topics::QUEST_STAGE => filter.matches_quest(text("quest")),
            topics::ITEM_USED => filter.matches_item(text("item")),
            _ => true,
        };
        event.emitter_mod_index == ENGINE && is_named
    }
}

/// Calls `on_event` for the topic number `nth` of `subscribed`.
pub struct ScriptEvents {
    pub script: LiveScript,
    pub subscribed: Arc<Subscribed>,
    pub nth: usize,
}

impl EventHook for ScriptEvents {
    fn on_event(
        &self,
        event: &DeferredModEvent,
        wave: u16,
        cx: &mut ColdCx<'_>,
    ) -> Result<(), String> {
        (self.script).run(cx, |script, cx, services| {
            script.on_event_with(event, wave, cx, services)
        })
    }

    fn wants(&self, mod_index: u32, event: &DeferredModEvent, who: &dyn Actors) -> bool {
        self.subscribed.is_with(self.nth, mod_index, event, who)
    }
}

impl ConditionHook for LiveScript {
    fn holds(&self, name: &str, people: [SimId; 2], cx: &mut ColdCx<'_>) -> Result<bool, String> {
        self.run(cx, |script, cx, services| {
            script.on_dialog_cond(name, people.map(|id| id.0), cx, services)
        })
        .map_err(|error| error.to_string())
    }
}

impl SaveUpgradeHook for LiveScript {
    fn on_save_upgrade(
        &self,
        from_schema: u32,
        to_schema: u32,
        cx: &mut ColdCx<'_>,
    ) -> Result<(), String> {
        self.run(cx, |script, cx, _| {
            script.on_save_upgrade(from_schema, to_schema, cx)
        })
    }
}
