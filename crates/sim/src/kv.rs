//! Unified world-scoped mod KV store codecs, mount-time quota checks, deferred
//! mod events, and cold-hook savepoint backend.

use std::collections::BTreeMap;
use std::sync::{Arc, OnceLock};

use bevy_ecs::prelude::Resource;
use sim_core::SimId;
use sim_core::cold_cx::{
    ColdCxBackend, DeferredModEvent, KvError, KvNamespaceSpec, KvSync, KvValue,
    MAX_ALL_PEERS_KV_BYTES_PER_MOD, MAX_ALL_PEERS_KV_BYTES_PROFILE, MAX_EVENT_PAYLOAD_BYTES,
    MAX_EVENT_TOPIC_BYTES, MAX_KV_BYTES_PER_MOD, MAX_KV_BYTES_PROFILE, MAX_KV_KEY_BYTES,
    MAX_KV_KEYS_PER_MOD, MAX_KV_VALUE_BYTES, canon_f32,
};
use sim_core::hooks::PendingModNotice;
use sim_core::tables::Tables;
use sim_core::wire::{ByteReader as Reader, DecodeError, Writer};

use crate::components::ModComponentTables;

pub use sim_world::kv::*;

/// Canonical encoding of zero KV sections (`0u16`). Shared via `Arc` so
/// unmodded worlds allocate zero bytes on every tick and snapshot split.
pub fn empty_kv_bytes() -> Arc<[u8]> {
    static EMPTY: OnceLock<Arc<[u8]>> = OnceLock::new();
    EMPTY
        .get_or_init(|| Arc::from(0u16.to_le_bytes().as_slice()))
        .clone()
}

/// Validates that every mod's declared KV quotas are within per-mod and
/// profile-wide ceilings at mount time so one mod cannot exhaust another mod's
/// runtime write budget.
pub fn validate_profile_quotas(specs: &[KvNamespaceSpec]) -> Result<(), String> {
    let mut sum_total = 0usize;
    let mut sum_all_peers = 0usize;
    for spec in specs {
        if spec.max_keys > MAX_KV_KEYS_PER_MOD {
            return Err(format!(
                "mod {:?} declares KV max_keys = {} (limit {MAX_KV_KEYS_PER_MOD})",
                spec.mod_id, spec.max_keys
            ));
        }
        if spec.max_bytes > MAX_KV_BYTES_PER_MOD {
            return Err(format!(
                "mod {:?} declares KV max_bytes = {} (limit {MAX_KV_BYTES_PER_MOD})",
                spec.mod_id, spec.max_bytes
            ));
        }
        if spec.all_peers_max_bytes > MAX_ALL_PEERS_KV_BYTES_PER_MOD {
            return Err(format!(
                "mod {:?} declares all_peers KV max_bytes = {} (limit {MAX_ALL_PEERS_KV_BYTES_PER_MOD})",
                spec.mod_id, spec.all_peers_max_bytes
            ));
        }
        sum_total = sum_total.saturating_add(spec.max_bytes);
        sum_all_peers = sum_all_peers.saturating_add(spec.all_peers_max_bytes);
    }
    if sum_total > MAX_KV_BYTES_PROFILE {
        return Err(format!(
            "profile KV byte quota sum {sum_total} exceeds {MAX_KV_BYTES_PROFILE} B"
        ));
    }
    if sum_all_peers > MAX_ALL_PEERS_KV_BYTES_PROFILE {
        return Err(format!(
            "profile all_peers KV byte quota sum {sum_all_peers} exceeds {MAX_ALL_PEERS_KV_BYTES_PROFILE} B"
        ));
    }
    Ok(())
}

/// Canonical wire and snapshot encoding of `KvValue`.
fn encode_kv_value(val: &KvValue, out: &mut Writer) {
    match val {
        KvValue::Bool(b) => {
            out.u8(0);
            out.u8(u8::from(*b));
        }
        KvValue::Int(i) => {
            out.u8(1);
            out.u64(*i as u64);
        }
        KvValue::Float(bits) => {
            out.u8(2);
            out.u32(canon_f32(f32::from_bits(*bits)));
        }
        KvValue::Str(s) => {
            out.u8(3);
            out.u16(u16::try_from(s.len()).expect("KV string fits u16"));
            out.bytes(s.as_bytes());
        }
        KvValue::Bytes(b) => {
            out.u8(4);
            out.u16(u16::try_from(b.len()).expect("KV bytes fit u16"));
            out.bytes(b);
        }
    }
}

fn decode_kv_value(input: &mut Reader) -> Result<KvValue, DecodeError> {
    let at = input.at();
    match input.u8()? {
        0 => match input.u8()? {
            0 => Ok(KvValue::Bool(false)),
            1 => Ok(KvValue::Bool(true)),
            _ => Err(input.invalid("kv bool", at)),
        },
        1 => Ok(KvValue::Int(input.u64()? as i64)),
        2 => {
            let bits = input.u32()?;
            Ok(KvValue::Float(canon_f32(f32::from_bits(bits))))
        }
        3 => {
            let len = usize::from(input.u16()?);
            if len > MAX_KV_VALUE_BYTES {
                return Err(input.invalid("kv string length", at));
            }
            let raw = input.take(len)?;
            let s = std::str::from_utf8(raw)
                .map_err(|_| input.invalid("kv string utf8", at))?
                .to_string();
            Ok(KvValue::Str(s))
        }
        4 => {
            let len = usize::from(input.u16()?);
            if len > MAX_KV_VALUE_BYTES {
                return Err(input.invalid("kv bytes length", at));
            }
            Ok(KvValue::Bytes(input.take(len)?.to_vec()))
        }
        _ => Err(input.invalid("kv value tag", at)),
    }
}

/// Encodes KV sections into `out`. `include_rng` is `true` for `authority_kv`
/// and `false` for `all_peers` `mod_kv`.
pub fn encode_kv_sections(sections: &[KvSection], include_rng: bool, out: &mut Writer) {
    out.u16(u16::try_from(sections.len()).expect("fewer than 2^16 KV sections"));
    for sec in sections {
        out.string(&sec.mod_id);
        if include_rng {
            out.u64(sec.rng_counter);
        }
        out.u16(u16::try_from(sec.entries.len()).expect("fewer than 2^16 KV entries"));
        for (k, v) in &sec.entries {
            out.string(k);
            encode_kv_value(v, out);
        }
    }
}

/// Encodes `all_peers` KV sections into a shared `Arc<[u8]>`, returning
/// `empty_kv_bytes()` without allocating when `sections` is empty.
pub fn encode_kv_sections_arc(sections: &[KvSection], include_rng: bool) -> Arc<[u8]> {
    if sections.is_empty() {
        return empty_kv_bytes();
    }
    let mut out = Writer::default();
    encode_kv_sections(sections, include_rng, &mut out);
    Arc::from(out.0)
}

pub fn decode_kv_sections(
    input: &mut Reader,
    include_rng: bool,
) -> Result<Vec<KvSection>, DecodeError> {
    let count = usize::from(input.u16()?);
    let mut out = Vec::with_capacity(count.min(32));
    for _ in 0..count {
        let mod_id = input.string()?;
        let rng_counter = if include_rng { input.u64()? } else { 0 };
        let entry_count = usize::from(input.u16()?);
        if entry_count > MAX_KV_KEYS_PER_MOD {
            return Err(input.invalid("kv entry count", input.at()));
        }
        let mut entries = Vec::with_capacity(entry_count.min(64));
        let mut prev_key: Option<String> = None;
        for _ in 0..entry_count {
            let at = input.at();
            let key = input.string()?;
            if key.is_empty() || key.len() > MAX_KV_KEY_BYTES {
                return Err(input.invalid("kv key length", at));
            }
            if prev_key.as_deref().is_some_and(|p| p >= key.as_str()) {
                return Err(input.invalid("kv key order", at));
            }
            prev_key = Some(key.clone());
            let val = decode_kv_value(input)?;
            entries.push((key, val));
        }
        out.push(KvSection {
            mod_id,
            rng_counter,
            entries,
        });
    }
    Ok(out)
}

pub fn decode_kv_sections_blob(
    bytes: &[u8],
    include_rng: bool,
) -> Result<Vec<KvSection>, DecodeError> {
    let mut input = Reader::new("mod_kv", bytes);
    let sections = decode_kv_sections(&mut input, include_rng)?;
    input.finish()?;
    Ok(sections)
}

/// Canonical encoding of zero deferred mod events (`0u32`). Shared via `Arc`
/// so unmodded worlds allocate zero bytes on every tick and snapshot split.
pub fn empty_deferred_events_bytes() -> Arc<[u8]> {
    static EMPTY: OnceLock<Arc<[u8]>> = OnceLock::new();
    EMPTY
        .get_or_init(|| Arc::from(0u32.to_le_bytes().as_slice()))
        .clone()
}

/// Encodes authority-only deferred mod events (PR 4.5 `ModEventBus` + Seam 6).
pub fn encode_deferred_events(events: &[DeferredModEvent], out: &mut Writer) {
    out.u32(u32::try_from(events.len()).expect("fewer than 2^32 deferred events"));
    for ev in events {
        out.u32(ev.emitter_mod_index);
        out.u32(ev.emitter_priority as u32);
        out.u32(ev.sequence);
        out.u64(ev.tick);
        out.u32(ev.cell.0);
        for actor in ev.actors {
            out.u32(actor.map_or(u32::MAX, |id| id.0));
        }
        out.string(&ev.topic);
        out.u16(u16::try_from(ev.payload.len()).expect("event payload fits u16"));
        out.bytes(&ev.payload);
    }
}

/// Encodes deferred mod events into a shared `Arc<[u8]>`, returning
/// `empty_deferred_events_bytes()` without allocating when `events` is empty.
pub fn encode_deferred_events_arc(events: &[DeferredModEvent]) -> Arc<[u8]> {
    if events.is_empty() {
        return empty_deferred_events_bytes();
    }
    let mut out = Writer::default();
    encode_deferred_events(events, &mut out);
    Arc::from(out.0)
}

pub fn decode_deferred_events_blob(bytes: &[u8]) -> Result<Vec<DeferredModEvent>, DecodeError> {
    decode_deferred_events_blob_versioned(bytes, true)
}

pub fn decode_deferred_events_blob_versioned(
    bytes: &[u8],
    has_seam6: bool,
) -> Result<Vec<DeferredModEvent>, DecodeError> {
    let mut input = Reader::new("deferred_mod_events", bytes);
    let events = decode_deferred_events_with_seam6(&mut input, has_seam6)?;
    input.finish()?;
    Ok(events)
}

pub fn decode_deferred_events(
    input: &mut Reader,
    has_seam6: bool,
) -> Result<Vec<DeferredModEvent>, DecodeError> {
    decode_deferred_events_with_seam6(input, has_seam6)
}

fn decode_deferred_events_with_seam6(
    input: &mut Reader,
    has_seam6: bool,
) -> Result<Vec<DeferredModEvent>, DecodeError> {
    let count = usize::try_from(input.u32()?).expect("u32 fits usize");
    if count > 4096 {
        return Err(input.invalid("deferred event count", input.at()));
    }
    let mut out = Vec::with_capacity(count.min(64));
    for _ in 0..count {
        let at = input.at();
        let emitter_mod_index = input.u32()?;
        let emitter_priority = input.u32()? as i32;
        let sequence = input.u32()?;
        let (tick, cell, actors) = if has_seam6 {
            let tick = input.u64()?;
            let cell = crate::CellId(input.u32()?);
            let a0 = input.u32()?;
            let a1 = input.u32()?;
            let opt = |raw: u32| (raw != u32::MAX).then_some(SimId(raw));
            (tick, cell, [opt(a0), opt(a1)])
        } else {
            (0, crate::CellId::ROOT, [None, None])
        };
        let topic = input.string()?;
        if topic.is_empty() || topic.len() > MAX_EVENT_TOPIC_BYTES {
            return Err(input.invalid("deferred event topic", at));
        }
        let len = usize::from(input.u16()?);
        if len > MAX_EVENT_PAYLOAD_BYTES {
            return Err(input.invalid("deferred event payload", at));
        }
        let payload = input.take(len)?.to_vec();
        out.push(DeferredModEvent {
            emitter_mod_index,
            emitter_priority,
            sequence,
            tick,
            cell,
            actors,
            topic,
            payload,
        });
    }
    Ok(out)
}

/// Resource storing authority-only deferred mod events across ticks.
#[derive(Resource, Default, Clone, Debug, PartialEq, Eq)]
pub struct DeferredModEvents(pub Vec<DeferredModEvent>);

/// The values that mods keep, for a hook that can only read. It has no components.
pub struct KvReader<'a>(pub &'a ModKvStore);

impl ColdCxBackend for KvReader<'_> {
    fn kv_get(&self, mod_id: &str, sync: KvSync, key: &str) -> Option<&KvValue> {
        self.0.get(mod_id, sync, key)
    }

    fn kv_get_exported(&self, target_mod_id: &str, sync: KvSync, key: &str) -> Option<&KvValue> {
        self.0.get_exported(target_mod_id, sync, key)
    }

    fn kv_set(
        &mut self,
        _: &str,
        _: KvSync,
        _: &str,
        _: KvValue,
    ) -> Result<Option<KvValue>, KvError> {
        Err(KvError::ReadOnlyContext)
    }

    fn kv_remove(&mut self, _: &str, _: KvSync, _: &str) -> Option<KvValue> {
        None
    }

    fn comp_table_index(&self, _: u32, _: u16) -> Option<usize> {
        None
    }

    fn comp_get(&self, _: usize, _: SimId) -> Option<&[u8]> {
        None
    }

    fn comp_set_raw(&mut self, _: usize, _: SimId, _: Vec<u8>) -> Result<Option<Vec<u8>>, String> {
        Err("this context can only read".to_string())
    }

    fn comp_remove_raw(&mut self, _: usize, _: SimId) -> Option<Vec<u8>> {
        None
    }

    fn rng_counter(&self, mod_id: &str) -> u64 {
        self.0.rng_counter(mod_id)
    }

    fn rng_set_counter(&mut self, _: &str, _: u64) {}

    fn rng_next_u32(&mut self, _: &str) -> u32 {
        0
    }

    fn push_event(&mut self, _: DeferredModEvent) {}

    fn pop_event(&mut self) {}

    fn push_notice(&mut self, _: PendingModNotice) {}

    fn pop_notice(&mut self) {}

    fn tables(&self) -> Option<&Tables> {
        Some(&self.0.data().tables)
    }
}

/// Concrete [`ColdCxBackend`] tying together live [`ModKvStore`],
/// [`ModComponentTables`], deferred events, and pending notices for atomic
/// savepoint execution (used by `Save::world_with_policy`, PR 4.5 WASM cold
/// hooks, and PR 4.6 Tier-2 scripts).
pub struct WorldColdBackend<'a> {
    pub kv: &'a mut ModKvStore,
    pub components: &'a mut ModComponentTables,
    pub events: &'a mut Vec<DeferredModEvent>,
    pub notices: &'a mut Vec<PendingModNotice>,
}

impl ColdCxBackend for WorldColdBackend<'_> {
    fn kv_get(&self, mod_id: &str, sync: KvSync, key: &str) -> Option<&KvValue> {
        self.kv.get(mod_id, sync, key)
    }

    fn kv_get_exported(&self, target_mod_id: &str, sync: KvSync, key: &str) -> Option<&KvValue> {
        self.kv.get_exported(target_mod_id, sync, key)
    }

    fn kv_set(
        &mut self,
        mod_id: &str,
        sync: KvSync,
        key: &str,
        val: KvValue,
    ) -> Result<Option<KvValue>, KvError> {
        self.kv.set(mod_id, sync, key, val)
    }

    fn kv_remove(&mut self, mod_id: &str, sync: KvSync, key: &str) -> Option<KvValue> {
        self.kv.remove(mod_id, sync, key)
    }

    fn comp_table_index(&self, mod_index: u32, local_index: u16) -> Option<usize> {
        self.components.index_of(mod_index, local_index)
    }

    fn comp_get(&self, table_idx: usize, entity: SimId) -> Option<&[u8]> {
        self.components.get(table_idx, entity)
    }

    fn comp_set_raw(
        &mut self,
        table_idx: usize,
        entity: SimId,
        bytes: Vec<u8>,
    ) -> Result<Option<Vec<u8>>, String> {
        let desc = self
            .components
            .descriptors()
            .get(table_idx)
            .ok_or_else(|| format!("invalid component table index {table_idx}"))?;
        if !desc.size.matches_len(bytes.len()) {
            return Err(format!(
                "component {}/{} row length {} does not match {:?}",
                desc.mod_id,
                desc.component_id,
                bytes.len(),
                desc.size
            ));
        }
        if !self.components.takes(table_idx, entity) {
            return Err(format!(
                "the component {} of the mod {} is not for an entity like {}",
                desc.component_id, desc.mod_id, entity.0
            ));
        }
        let previous = self.components.get(table_idx, entity).map(<[u8]>::to_vec);
        self.components.set(table_idx, entity, bytes);
        Ok(previous)
    }

    fn comp_remove_raw(&mut self, table_idx: usize, entity: SimId) -> Option<Vec<u8>> {
        let previous = self.components.get(table_idx, entity).map(<[u8]>::to_vec);
        if previous.is_some() {
            self.components.remove(table_idx, entity);
        }
        previous
    }

    fn rng_counter(&self, mod_id: &str) -> u64 {
        self.kv.rng_counter(mod_id)
    }

    fn rng_set_counter(&mut self, mod_id: &str, counter: u64) {
        self.kv.set_rng_counter(mod_id, counter);
    }

    fn rng_next_u32(&mut self, mod_id: &str) -> u32 {
        self.kv.next_rng_u32(mod_id)
    }

    fn push_event(&mut self, event: DeferredModEvent) {
        self.events.push(event);
    }

    fn pop_event(&mut self) {
        let _ = self.events.pop();
    }

    fn push_notice(&mut self, notice: PendingModNotice) {
        self.notices.push(notice);
    }

    fn pop_notice(&mut self) {
        let _ = self.notices.pop();
    }

    fn tables(&self) -> Option<&Tables> {
        Some(&self.kv.data().tables)
    }

    fn tables_mut(&mut self) -> Option<&mut Tables> {
        Some(&mut self.kv.data_mut().tables)
    }
}

/// How many bytes of each mod's shared values differ between two blocks of
/// `encode_kv_sections_arc`. A value counts with its key when it is new or changed, and a
/// removed value counts with its key alone.
pub fn changed_mod_bytes(before: &[u8], now: &[u8]) -> BTreeMap<String, usize> {
    let mut changed = BTreeMap::new();
    if before == now {
        return changed;
    }
    let read = |bytes| decode_kv_sections_blob(bytes, false).unwrap_or_else(|_| Vec::new());
    let (before, now) = (read(before), read(now));
    let none: &[(String, KvValue)] = &[];
    let of = |sections: &[KvSection], id: &str| {
        let found = sections.iter().position(|section| section.mod_id == id);
        found.unwrap_or(usize::MAX)
    };
    let ids: std::collections::BTreeSet<&str> = (before.iter().chain(&now))
        .map(|section| section.mod_id.as_str())
        .collect();
    for id in ids {
        let entries = |sections: &'_ [KvSection]| -> BTreeMap<String, KvValue> {
            let section = sections.get(of(sections, id));
            let entries = section.map_or(none, |section| section.entries.as_slice());
            entries.iter().cloned().collect()
        };
        let (old, new) = (entries(&before), entries(&now));
        let mut bytes = 0;
        for (key, value) in &new {
            if old.get(key) != Some(value) {
                let mut out = Writer::default();
                encode_kv_value(value, &mut out);
                bytes += key.len() + out.0.len();
            }
        }
        for key in old.keys().filter(|key| !new.contains_key(*key)) {
            bytes += key.len();
        }
        if bytes > 0 {
            changed.insert(id.to_string(), bytes);
        }
    }
    changed
}
