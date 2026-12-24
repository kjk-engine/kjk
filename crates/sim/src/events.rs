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
//! - One mod receives at most `MOST_EVENTS_OF_MOD` events in a tick, and all mods together
//!   at most `MOST_EVENTS_OF_ALL`. The rest is dropped in the order of the queue, and
//!   [`EventTallies`] counts it for each mod.

use std::collections::{BTreeMap, BTreeSet};

use bevy_ecs::prelude::Resource;
use sim_core::SimId;
use sim_core::cold_cx::{ColdCx, DeferredModEvent, Moment};
use sim_core::costs::Cost;
use sim_core::events::{
    Actors, ENGINE, ENGINE_PRIORITY, MOST_EVENTS_OF_ALL, MOST_EVENTS_OF_MOD, Tally, facts,
    topic_matches,
};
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
    /// Deliveries that a limit prevented.
    pub dropped: usize,
}

/// Something that the engine tells the mods. It becomes an event when a mod listens to its
/// topic.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Told {
    /// One of `sim_core::events::topics`.
    pub topic: &'static str,
    pub actors: [Option<SimId>; 2],
    pub payload: Vec<u8>,
}

impl Told {
    pub fn new(topic: &'static str, actors: [Option<u32>; 2], of: &[(&str, &str)]) -> Self {
        // An object that does not exist has the highest number.
        let known = |id: &u32| *id != u32::MAX;
        Self {
            topic,
            actors: actors.map(|id| id.filter(known).map(SimId)),
            payload: facts(of),
        }
    }
}

/// Puts what the engine told in this tick in front of the mods that listen to it. With
/// `is_kept` a host reads every event, so all of them are there.
pub fn announce(
    pending: &mut Vec<DeferredModEvent>,
    hooks: &Hooks,
    is_kept: bool,
    told: impl IntoIterator<Item = Told>,
    moment: Moment,
) {
    let heard = |topic: &str| {
        is_kept || (hooks.event_hooks.iter()).any(|hook| topic_matches(&hook.topic_filter, topic))
    };
    let told = told.into_iter().filter(|told| heard(told.topic));
    pending.extend(told.zip(0..).map(|(told, sequence)| DeferredModEvent {
        emitter_mod_index: ENGINE,
        emitter_priority: ENGINE_PRIORITY,
        sequence,
        tick: moment.tick,
        cell: moment.cell,
        actors: told.actors,
        topic: told.topic.to_owned(),
        payload: told.payload,
    }));
}

/// How many events each mod received, by its index. It is for the log and for the view of
/// the mods' costs, so it is in no snapshot and in no save.
#[derive(Resource, Debug, Clone, Default)]
pub struct EventTallies(pub BTreeMap<u32, Tally>);

/// What the code of a mod costs, and the events that it received (`SimWorld::mod_costs`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModCost {
    pub mod_index: u32,
    pub mod_id: String,
    pub cost: Cost,
    pub events: Tally,
}

/// Every event of the ticks since the host last took them (`SimWorld::keep_mod_events`),
/// before any filter and any limit. `None` when no host wants them.
#[derive(Resource, Debug, Clone, Default)]
pub struct KeptEvents(pub Option<Vec<DeferredModEvent>>);

/// What the handlers of a tick's events work with.
pub struct Drain<'a> {
    pub kv: &'a mut ModKvStore,
    pub components: &'a mut ModComponentTables,
    pub notices: &'a mut ModNoticeSink,
    pub tallies: &'a mut EventTallies,
    pub kept: &'a mut KeptEvents,
    /// The characters that players play and the vehicles that they steer.
    pub players: &'a BTreeSet<SimId>,
    pub moment: Moment,
    pub seat_count: u8,
}

/// Answers what the filters of the mods ask.
struct Who<'a> {
    players: &'a BTreeSet<SimId>,
    components: &'a ModComponentTables,
}

impl Actors for Who<'_> {
    fn is_player(&self, entity: SimId) -> bool {
        self.players.contains(&entity)
    }

    fn has_component(&self, mod_index: u32, component: u16, entity: SimId) -> bool {
        (self.components.index_of(mod_index, component))
            .is_some_and(|table| self.components.get(table, entity).is_some())
    }
}

/// Drains up to `MAX_EVENT_WAVES` waves of `pending` through `hooks.event_hooks`,
/// leaving any overflow cleanly in `pending` for the next tick.
pub fn drain_tick_events(
    pending: &mut Vec<DeferredModEvent>,
    hooks: &Hooks,
    drain: Drain<'_>,
) -> EventDrainStats {
    let Drain {
        kv,
        components,
        notices: notice_sink,
        tallies,
        kept,
        players,
        moment,
        seat_count,
    } = drain;
    let mut stats = EventDrainStats::default();
    if pending.is_empty() {
        return stats;
    }
    if hooks.event_hooks.is_empty() {
        // No subscribers mounted: drain silently so unsubscribed events don't accumulate forever.
        match &mut kept.0 {
            Some(kept) => kept.append(pending),
            None => pending.clear(),
        }
        return stats;
    }

    // Subscribers execute in deterministic HookKey order.
    let mut sub_order: Vec<usize> = (0..hooks.event_hooks.len()).collect();
    sub_order.sort_by_key(|&i| hooks.event_hooks[i].key);
    // How many events each mod received in this tick, and all mods together.
    let mut received: BTreeMap<u32, u32> = BTreeMap::new();
    let mut of_all = 0;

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

        if let Some(kept) = &mut kept.0 {
            kept.extend(current_wave.iter().cloned());
        }
        for event in &current_wave {
            stats.events_dispatched += 1;
            for &sub_idx in &sub_order {
                let sub = &hooks.event_hooks[sub_idx];
                if !topic_matches(&sub.topic_filter, &event.topic) {
                    continue;
                }
                let mod_index = sub.key.mod_index;
                let who = Who {
                    players,
                    components: &*components,
                };
                if !sub.hook.wants(mod_index, event, &who) {
                    continue;
                }
                let tally = tallies.0.entry(mod_index).or_default();
                let of_mod = received.entry(mod_index).or_default();
                if *of_mod >= MOST_EVENTS_OF_MOD || of_all >= MOST_EVENTS_OF_ALL {
                    tally.dropped += 1;
                    stats.dropped += 1;
                    continue;
                }
                *of_mod += 1;
                of_all += 1;
                tally.received += 1;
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
                    )
                    .at(moment);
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
                    Err(why) => {
                        stats.subscriber_faults += 1;
                        tally.faults += 1;
                        tally.last_fault = Some(why);
                    }
                }
            }
        }
        *pending = next_wave;
    }

    stats.deferred_to_next_tick = pending.len();
    stats
}
