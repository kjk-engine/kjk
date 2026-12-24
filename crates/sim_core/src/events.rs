//! Shared lossless `ModEventBus` hook trait (`EventHook`) and subscriptions (PR 4.5).
//!
//! Lives in `sim_core` (zero external dependencies beyond `mod_abi`) so `sim`,
//! `wasm_host` (PR 4.5), and `script_host` (PR 4.6) share the exact same
//! cold-event dispatch contract over [`ColdCx`].

use crate::SimId;
use crate::cold_cx::{ColdCx, DeferredModEvent};
use crate::hooks::HookKey;

/// The most events that one mod receives in a tick. Events above it are dropped, and the
/// mod's `Tally` counts them.
pub const MOST_EVENTS_OF_MOD: u32 = 256;

/// The most events that all mods together receive in a tick.
pub const MOST_EVENTS_OF_ALL: u32 = 1_024;

/// `DeferredModEvent::emitter_mod_index` of the events that the engine sends itself.
pub const ENGINE: u32 = u32::MAX;

/// `DeferredModEvent::emitter_priority` of the engine's events. They come before those of
/// every mod.
pub const ENGINE_PRIORITY: i32 = i32::MIN;

/// The topics of the events that the engine sends. Their payload is text with a fact on each
/// line, such as `tag=bounty_target_taris` (`fact`).
pub mod topics {
    /// The players come into an area. The payload has its name as `module`.
    pub const MODULE_ENTERED: &str = "module.entered";
    /// A character dies. The first actor is the dead character and the second is its killer.
    /// The payload has the character's tag as `tag`.
    pub const CHARACTER_DIED: &str = "character.died";
    /// A character walks into a trigger. It is the first actor. The payload has the
    /// trigger's tag as `tag`.
    pub const TRIGGER_ENTERED: &str = "trigger.entered";
    /// A quest reaches another entry. The payload has its tag as `quest` and the number of
    /// the entry as `stage`.
    pub const QUEST_STAGE: &str = "quest.stage";
    /// A character uses an item. The first actor is the character and the second is the
    /// target. The payload has the name of the item's template as `item`.
    pub const ITEM_USED: &str = "item.used";
    /// A line of a conversation runs a script. The first actor is the speaker. The payload
    /// has the name of the script as `tag`. The script need not exist.
    pub const DIALOG_ACTION: &str = "dialog.action";
}

/// The payload of an event of the engine with these facts, each a name and a value.
pub fn facts(facts: &[(&str, &str)]) -> Vec<u8> {
    let mut out = String::new();
    for (name, value) in facts {
        if !out.is_empty() {
            out.push('\n');
        }
        out.push_str(name);
        out.push('=');
        out.extend(value.chars().map(|c| if c.is_control() { ' ' } else { c }));
    }
    let mut end = out.len().min(crate::cold_cx::MAX_EVENT_PAYLOAD_BYTES);
    while !out.is_char_boundary(end) {
        end -= 1;
    }
    out.truncate(end);
    out.into_bytes()
}

/// The value of the fact `name` in the payload of an event of the engine.
pub fn fact<'a>(payload: &'a [u8], name: &str) -> Option<&'a str> {
    std::str::from_utf8(payload).ok()?.lines().find_map(|line| {
        let (of, value) = line.split_once('=')?;
        (of == name).then_some(value)
    })
}

/// What a filter asks about the actors of an event.
pub trait Actors {
    /// Whether a player plays the entity, or steers it.
    fn is_player(&self, entity: SimId) -> bool;

    /// Whether the entity has the component `component` of the mod `mod_index`.
    fn has_component(&self, mod_index: u32, component: u16, entity: SimId) -> bool;
}

/// Which events a mod wants (`[events.subscribe]`). An event has to pass all of them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EventFilter {
    /// Only events with an actor that a player plays or steers.
    pub with_player: bool,
    /// Only events with an actor that has this component of the mod itself.
    pub with_component: Option<u16>,
    /// Only events that a mod sent, and not those of the engine.
    pub of_mods: bool,
}

impl EventFilter {
    /// Whether the mod `mod_index` wants `event`.
    pub fn wants(&self, mod_index: u32, event: &DeferredModEvent, who: &dyn Actors) -> bool {
        let any =
            |wanted: &dyn Fn(SimId) -> bool| event.actors.iter().flatten().any(|id| wanted(*id));
        !(self.of_mods && event.emitter_mod_index == ENGINE)
            && (!self.with_player || any(&|id| who.is_player(id)))
            && self
                .with_component
                .is_none_or(|component| any(&|id| who.has_component(mod_index, component, id)))
    }
}

/// The topics that one mod subscribes to, each with its filter. The mod has an
/// `EventSubscription` for each of them. An event that several of them let through comes only
/// with the first one.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Subscribed(pub Vec<(String, EventFilter)>);

impl Subscribed {
    /// Whether the event comes to the mod `mod_index` with the topic number `nth`.
    pub fn is_with(
        &self,
        nth: usize,
        mod_index: u32,
        event: &DeferredModEvent,
        who: &dyn Actors,
    ) -> bool {
        let first = self.0.iter().position(|(topic, filter)| {
            topic_matches(topic, &event.topic) && filter.wants(mod_index, event, who)
        });
        first == Some(nth)
    }
}

/// How many events a mod received, since the world was made.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Tally {
    /// Events that the mod handled.
    pub received: u64,
    /// Events that were dropped because of a limit.
    pub dropped: u64,
    /// Events whose handler failed. Everything that such a handler did was undone.
    pub faults: u64,
    /// What the last failed handler said.
    pub last_fault: Option<String>,
}

/// Authority-only cold event subscriber invoked during `Stage::ModEvents`
/// inside an atomic [`ColdCx`] savepoint.
///
/// Implemented by native test hooks, ABI v6 WASM `kjk_on_event` guests (PR 4.5),
/// and Tier-2 Rhai cold event scripts (PR 4.6).
pub trait EventHook: Send + Sync {
    fn on_event(
        &self,
        event: &DeferredModEvent,
        wave: u16,
        cx: &mut ColdCx<'_>,
    ) -> Result<(), String>;

    /// Whether the mod `mod_index` wants this event. The host asks before it calls
    /// `on_event`, and an event that nobody wants does not count toward a limit.
    fn wants(&self, _mod_index: u32, _event: &DeferredModEvent, _who: &dyn Actors) -> bool {
        true
    }
}

impl<F> EventHook for F
where
    F: Fn(&DeferredModEvent, u16, &mut ColdCx<'_>) -> Result<(), String> + Send + Sync,
{
    fn on_event(
        &self,
        event: &DeferredModEvent,
        wave: u16,
        cx: &mut ColdCx<'_>,
    ) -> Result<(), String> {
        self(event, wave, cx)
    }
}

/// One registered subscriber on `ModEventBus`, ordered by [`HookKey`].
pub struct EventSubscription {
    pub key: HookKey,
    pub mod_id: String,
    /// Exact topic or wildcard prefix ending in `"*"` (e.g. `"bounty.*"` or `"*"`).
    pub topic_filter: String,
    pub hook: Box<dyn EventHook>,
}

/// Returns whether `topic` matches `filter` (`"*"`, `"prefix.*"`, or exact match).
pub fn topic_matches(filter: &str, topic: &str) -> bool {
    if filter == "*" {
        return true;
    }
    if let Some(prefix) = filter.strip_suffix('*') {
        return topic.starts_with(prefix);
    }
    filter == topic
}
