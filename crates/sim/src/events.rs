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
//! - The event functions of all mods use at most `MOST_FUEL_OF_EVENTS` in a tick. The events
//!   that come after that wait for the next tick, and at most `MOST_WAITING_EVENTS` can wait.
//!   An event can wait after some of the mods have heard it ([`Heard`]). The others hear it
//!   before every other event of the next tick.

use std::collections::{BTreeMap, BTreeSet};

use bevy_ecs::prelude::Resource;
use sim_core::SimId;
use sim_core::campaign::{Campaign, ModRequest};
use sim_core::cold_cx::{ColdCx, DeferredModEvent, Moment};
use sim_core::costs::Cost;
use sim_core::events::{
    Actors, ENGINE, ENGINE_PRIORITY, MOST_EVENTS_OF_ALL, MOST_EVENTS_OF_MOD, MOST_FUEL_OF_EVENTS,
    MOST_WAITING_EVENTS, Tally, facts, is_for, topic_matches,
};
use sim_core::hooks::wasm::{MAX_EVENT_WAVES, MAX_EVENTS_PER_WAVE};
use sim_world::Heard;

use crate::components::ModComponentTables;
use crate::hooks::{Hooks, ModNoticeSink};
use crate::kv::{ModKvStore, WorldColdBackend};
use crate::world::mod_campaign::CampaignBackend;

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

/// Whether a mod listens to `topic`.
pub fn is_heard(hooks: &Hooks, topic: &str) -> bool {
    (hooks.event_hooks.iter()).any(|hook| topic_matches(&hook.topic_filter, topic))
}

/// Puts what the engine told in this tick in front of the mods that listen to it.
///
/// A host that keeps events gets all of them at once (`kept`). Those that no mod listens to do
/// not wait with the others. So the state of the game and its hash are the same with and without
/// such a host, and a recording of a server replays without one.
pub fn announce(
    pending: &mut Vec<DeferredModEvent>,
    hooks: &Hooks,
    kept: &mut KeptEvents,
    told: impl IntoIterator<Item = Told>,
    moment: Moment,
) {
    let mut sequence = 0;
    for told in told {
        let is_heard = is_heard(hooks, told.topic);
        if !is_heard && kept.0.is_none() {
            continue;
        }
        let event = DeferredModEvent {
            emitter_mod_index: ENGINE,
            emitter_priority: ENGINE_PRIORITY,
            sequence,
            tick: moment.tick,
            cell: moment.cell,
            actors: told.actors,
            topic: told.topic.to_owned(),
            payload: told.payload,
        };
        if let Some(kept) = &mut kept.0 {
            kept.push(event.clone());
        }
        if is_heard {
            pending.push(event);
            sequence += 1;
        }
    }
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
    /// The mod's system (`[wasm.system]`).
    pub system: sim_core::systems::SystemTally,
    /// The mod's hooks for vehicles.
    pub vehicles: sim_core::craft::CraftTally,
    /// The mod's hook for the characters with one of its components.
    pub characters: sim_core::craft::CraftTally,
    /// The changes of the mod's synced components.
    pub synced: SyncTally,
    /// The functions that used more than half of what one call may use.
    pub heavy: sim_core::costs::Heavy,
}

impl ModCost {
    /// Adds what the same mod cost in another cell.
    pub fn join(&mut self, more: ModCost) {
        self.cost = [self.cost, more.cost].into_iter().sum();
        sim_core::costs::join_heavy(&mut self.heavy, more.heavy);
        self.events.received += more.events.received;
        self.events.dropped += more.events.dropped;
        self.events.faults += more.events.faults;
        keep_first(&mut self.events.last_fault, more.events.last_fault);
        self.system.late += more.system.late;
        self.system.faults += more.system.faults;
        keep_first(&mut self.system.last_fault, more.system.last_fault);
        self.system.most_fuel = self.system.most_fuel.max(more.system.most_fuel);
        self.system.most_calls = self.system.most_calls.max(more.system.most_calls);
        for (own, more) in [
            (&mut self.vehicles, more.vehicles),
            (&mut self.characters, more.characters),
        ] {
            own.missed += more.missed;
            own.faults += more.faults;
            keep_first(&mut own.last_fault, more.last_fault);
        }
        self.synced.most = self.synced.most.max(more.synced.most);
        self.synced.over += more.synced.over;
        self.synced.every_tick.extend(more.synced.every_tick);
    }

    /// What to tell the modder about the functions in [`Self::heavy`], one sentence for each.
    pub fn heavy_calls(&self) -> Vec<String> {
        sim_core::costs::heavy_calls(&self.heavy)
    }
}

fn keep_first(own: &mut Option<String>, more: Option<String>) {
    if own.is_none() {
        *own = more;
    }
}

/// How many bytes of synced components (`sync = "all_peers"`) one mod should change in a second,
/// for all entities together. A component with 32 bytes on 160 characters can change once a
/// second and stay below it. A mod above it is named in the log, in the view of the mods' costs
/// and by `kjk mod check`. Nothing is dropped, because every player has to know the same state.
pub const MOST_CHANGED_BYTES_PER_SECOND: u64 = 8 * 1_024;

/// How much a mod changes in its synced components. It is in no snapshot and in no save.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SyncTally {
    /// The most bytes that changed in one second of the game.
    pub most: u64,
    /// The seconds in which more than [`MOST_CHANGED_BYTES_PER_SECOND`] changed.
    pub over: u64,
    /// The components of which one row changed in every tick of a whole second.
    pub every_tick: std::collections::BTreeSet<String>,
}

/// Every event of the ticks since the host last took them (`SimWorld::keep_mod_events`),
/// before any filter and any limit. `None` when no host wants them.
///
/// The events of the engine are in it as soon as the engine tells them. Those of a mod follow
/// when the first mod hears them, or when a limit drops them before that.
#[derive(Resource, Debug, Clone, Default)]
pub struct KeptEvents(pub Option<Vec<DeferredModEvent>>);

impl KeptEvents {
    /// Keeps the events of mods among `events`.
    fn keep_those_of_mods<'a>(&mut self, events: impl IntoIterator<Item = &'a DeferredModEvent>) {
        if let Some(kept) = &mut self.0 {
            let of_mods = |event: &&DeferredModEvent| event.emitter_mod_index != ENGINE;
            kept.extend(events.into_iter().filter(of_mods).cloned());
        }
    }
}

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
    /// What the handlers can read of the campaign.
    pub campaign: Option<&'a dyn Campaign>,
    /// What the handlers ask for.
    pub requests: &'a mut Vec<ModRequest>,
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
        campaign,
        requests,
    } = drain;
    let mut stats = EventDrainStats::default();
    if pending.is_empty() {
        return stats;
    }
    // The event that some of the mods heard in the last tick.
    let mut half_heard = kv.data_mut().take_heard(moment.cell);
    if hooks.event_hooks.is_empty() {
        // No subscribers mounted: drain silently so unsubscribed events don't accumulate forever.
        kept.keep_those_of_mods(&*pending);
        pending.clear();
        return stats;
    }

    // Subscribers execute in deterministic HookKey order.
    let mut sub_order: Vec<usize> = (0..hooks.event_hooks.len()).collect();
    sub_order.sort_by_key(|&i| hooks.event_hooks[i].key);
    // How many events each mod received in this tick, and all mods together.
    let mut received: BTreeMap<u32, u32> = BTreeMap::new();
    let mut of_all = 0;
    let mut fuel_used = 0_u64;

    for wave in 0..MAX_EVENT_WAVES {
        if pending.is_empty() {
            break;
        }
        stats.waves_run += 1;
        put_in_order(pending, half_heard.as_ref());

        // Take at most `MAX_EVENTS_PER_WAVE` events for this wave; any excess
        // stays queued for the next wave (or next tick on the final wave).
        let take_n = pending.len().min(MAX_EVENTS_PER_WAVE);
        let overflow_tail: Vec<DeferredModEvent> = pending.split_off(take_n);
        let current_wave: Vec<DeferredModEvent> = std::mem::take(pending);
        let mut next_wave: Vec<DeferredModEvent> = overflow_tail;

        for (nth, event) in current_wave.iter().enumerate() {
            if fuel_used >= MOST_FUEL_OF_EVENTS {
                next_wave.extend_from_slice(&current_wave[nth..]);
                break;
            }
            let before = half_heard.take().filter(|heard| heard.is(event));
            let done = before.map_or(0, |heard| heard.hooks as usize);
            if before.is_none() {
                kept.keep_those_of_mods([event]);
                stats.events_dispatched += 1;
            }
            for (place, &sub_idx) in sub_order.iter().enumerate().skip(done) {
                let sub = &hooks.event_hooks[sub_idx];
                if !topic_matches(&sub.topic_filter, &event.topic) || !is_for(event, &sub.mod_id) {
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
                if fuel_used >= MOST_FUEL_OF_EVENTS {
                    half_heard = Some(Heard::new(moment.cell, event, place as u32));
                    next_wave.push(event.clone());
                    break;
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
                    let mut backend = CampaignBackend {
                        inner: WorldColdBackend {
                            kv,
                            components,
                            events: &mut next_wave,
                            notices: &mut notices,
                        },
                        campaign,
                        requests: &mut *requests,
                        is_paused: false,
                        elsewhere: None,
                    };
                    let mut cx = ColdCx::new(
                        sub.mod_id.clone(),
                        sub.key.mod_index,
                        sub.key.priority,
                        false,
                        &mut backend,
                    )
                    .at(moment);
                    let result = sub.hook.on_event(event, wave as u16, &mut cx);
                    fuel_used = fuel_used.saturating_add(cx.fuel_used());
                    match result {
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
        if fuel_used >= MOST_FUEL_OF_EVENTS {
            let gone = drop_latest(pending, half_heard.as_ref(), tallies);
            kept.keep_those_of_mods(&gone);
            stats.dropped += gone.len();
            break;
        }
    }
    if let Some(heard) = half_heard {
        kv.data_mut().put_heard(heard);
    }

    stats.deferred_to_next_tick = pending.len();
    stats
}

/// Sorts events by `(emitter_priority, emitter_mod_index, sequence)`. Those that have waited since
/// an earlier tick come first, and the one that some mods have heard comes before all of them.
fn put_in_order(events: &mut [DeferredModEvent], half_heard: Option<&Heard>) {
    events.sort_by_key(|event| {
        (
            event.tick,
            event.emitter_priority,
            event.emitter_mod_index,
            event.sequence,
        )
    });
    let half_heard = half_heard.and_then(|heard| events.iter().position(|event| heard.is(event)));
    if let Some(at) = half_heard {
        events[..=at].rotate_right(1);
    }
}

/// Leaves `MOST_WAITING_EVENTS` of the events that wait, and counts the others for the mods that
/// sent them. No mod has heard those, and the function returns them.
fn drop_latest(
    pending: &mut Vec<DeferredModEvent>,
    half_heard: Option<&Heard>,
    tallies: &mut EventTallies,
) -> Vec<DeferredModEvent> {
    if pending.len() <= MOST_WAITING_EVENTS {
        return Vec::new();
    }
    put_in_order(pending, half_heard);
    let gone = pending.split_off(MOST_WAITING_EVENTS);
    for event in &gone {
        tallies
            .0
            .entry(event.emitter_mod_index)
            .or_default()
            .dropped += 1;
    }
    gone
}
