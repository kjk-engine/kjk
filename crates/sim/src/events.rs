//! Lossless, bounded-wave authority-only `ModEventBus` (`Stage::ModEvents`, PR 4.5).
//!
//! - Events are ordered deterministically per wave by
//!   `(emitter_priority, emitter_mod_index, sequence)`.
//! - Runs at most `MAX_EVENT_WAVES` (4) waves per tick.
//! - Each subscriber runs inside its own atomic [`ColdCx`] savepoint: a failing
//!   subscriber rolls back its KV/component/RNG/event/notice mutations without
//!   corrupting sibling subscribers.
//! - Events emitted during the final wave (or overflowing `MAX_EVENTS_PER_WAVE`)
//!   are **never dropped** — they remain in [`DeferredModEvents`], persist in
//!   `Snapshot::deferred_mod_events` and `Snapshot::authority_hash()`, and run
//!   on the next tick.

use sim_core::cold_cx::{ColdCx, DeferredModEvent};
use sim_core::events::topic_matches;
use sim_core::hooks::wasm::{MAX_EVENT_WAVES, MAX_EVENTS_PER_WAVE};

use crate::components::ModComponentTables;
use crate::hooks::{Hooks, ModNoticeSink};
use crate::kv::{ModKvStore, WorldColdBackend};

/// Summary of one `Stage::ModEvents` tick drain (useful for tests & probes).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct EventDrainStats {
    pub waves_run: usize,
    pub events_dispatched: usize,
    pub subscriber_faults: usize,
    pub deferred_to_next_tick: usize,
}

/// Drains up to `MAX_EVENT_WAVES` waves of `pending` through `hooks.event_hooks`,
/// leaving any overflow cleanly in `pending` for the next tick.
pub fn drain_tick_events(
    pending: &mut Vec<DeferredModEvent>,
    hooks: &Hooks,
    kv: &mut ModKvStore,
    components: &mut ModComponentTables,
    notice_sink: &mut ModNoticeSink,
    seat_count: u8,
) -> EventDrainStats {
    let mut stats = EventDrainStats::default();
    if pending.is_empty() {
        return stats;
    }
    if hooks.event_hooks.is_empty() {
        // No subscribers mounted: drain silently so unsubscribed events don't accumulate forever.
        pending.clear();
        return stats;
    }

    // Subscribers execute in deterministic HookKey order.
    let mut sub_order: Vec<usize> = (0..hooks.event_hooks.len()).collect();
    sub_order.sort_by_key(|&i| hooks.event_hooks[i].key);

    for wave in 0..MAX_EVENT_WAVES {
        if pending.is_empty() {
            break;
        }
        stats.waves_run += 1;
        // Sort current wave deterministically by `(emitter_priority, emitter_mod_index, sequence)`.
        pending.sort_by_key(|ev| (ev.emitter_priority, ev.emitter_mod_index, ev.sequence));

        // Take at most `MAX_EVENTS_PER_WAVE` events for this wave; any excess
        // stays queued for the next wave (or next tick on the final wave).
        let take_n = pending.len().min(MAX_EVENTS_PER_WAVE);
        let overflow_tail: Vec<DeferredModEvent> = pending.split_off(take_n);
        let current_wave: Vec<DeferredModEvent> = std::mem::take(pending);
        let mut next_wave: Vec<DeferredModEvent> = overflow_tail;

        for event in &current_wave {
            stats.events_dispatched += 1;
            for &sub_idx in &sub_order {
                let sub = &hooks.event_hooks[sub_idx];
                if !topic_matches(&sub.topic_filter, &event.topic) {
                    continue;
                }
                let mut notices = Vec::new();
                let res = {
                    let mut backend = WorldColdBackend {
                        kv,
                        components,
                        events: &mut next_wave,
                        notices: &mut notices,
                    };
                    let mut cx = ColdCx::new(
                        sub.mod_id.clone(),
                        sub.key.mod_index,
                        sub.key.priority,
                        false,
                        &mut backend,
                    );
                    match sub.hook.on_event(event, wave as u16, &mut cx) {
                        Ok(()) => {
                            cx.commit();
                            Ok(())
                        }
                        Err(err) => {
                            cx.rollback();
                            Err(err)
                        }
                    }
                };
                match res {
                    Ok(()) => {
                        if let Ok(mod_idx_u16) = u16::try_from(sub.key.mod_index) {
                            for n in notices {
                                let seat = n.seat.map(crate::input::Seat);
                                notice_sink.push(seat, mod_idx_u16, n.tag, n.payload, seat_count);
                            }
                        }
                    }
                    Err(_) => {
                        stats.subscriber_faults += 1;
                    }
                }
            }
        }
        *pending = next_wave;
    }

    stats.deferred_to_next_tick = pending.len();
    stats
}
