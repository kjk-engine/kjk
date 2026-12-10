//! Shared lossless `ModEventBus` hook trait (`EventHook`) and subscriptions (PR 4.5).
//!
//! Lives in `sim_core` (zero external dependencies beyond `mod_abi`) so `sim`,
//! `wasm_host` (PR 4.5), and `script_host` (PR 4.6) share the exact same
//! cold-event dispatch contract over [`ColdCx`].

use crate::cold_cx::{ColdCx, DeferredModEvent};
use crate::hooks::HookKey;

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
