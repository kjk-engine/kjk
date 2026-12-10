//! Unified world-scoped mod KV store and per-mod isolated deterministic RNG (PR 4.3).
//!
//! Unifies world-scoped KV (`authority_only` default or `all_peers` capped at
//! `<= 1 KiB/mod`, `<= 4 KiB/profile`) alongside entity components under one
//! deterministic encoding, mount-time quota validation, and atomic [`ColdCx`]
//! savepoint rollback.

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

use crate::components::ModComponentTables;
use crate::wire::{DecodeError, Reader, Writer};

/// Canonical encoding of zero KV sections (`0u16`). Shared via `Arc` so
/// unmodded worlds allocate zero bytes on every tick and snapshot split.
pub fn empty_kv_bytes() -> Arc<[u8]> {
    static EMPTY: OnceLock<Arc<[u8]>> = OnceLock::new();
    EMPTY
        .get_or_init(|| Arc::from(0u16.to_le_bytes().as_slice()))
        .clone()
}

/// One mod's serialized KV section in a snapshot (either `all_peers` or `authority_only`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KvSection {
    pub mod_id: String,
    /// Per-mod isolated RNG draw counter (populated in `authority_kv`; always `0` in `mod_kv`).
    pub rng_counter: u64,
    /// Entries sorted strictly by ascending UTF-8 key.
    pub entries: Vec<(String, KvValue)>,
}

/// Validates that every mod's declared KV quotas are within per-mod and
/// profile-wide ceilings at mount time so Mod A can never exhaust Mod B's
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

/// One mod's live KV state (kept dormant in `authority_only` when the mod is
/// absent under `SaveLoadPolicy::Fit`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct KvNamespace {
    pub all_peers: BTreeMap<String, KvValue>,
    pub authority_only: BTreeMap<String, KvValue>,
    pub rng_counter: u64,
}

impl KvNamespace {
    pub fn is_empty(&self) -> bool {
        self.all_peers.is_empty() && self.authority_only.is_empty() && self.rng_counter == 0
    }

    fn key_count(&self) -> usize {
        self.all_peers.len() + self.authority_only.len()
    }

    fn all_peers_bytes(&self) -> usize {
        self.all_peers
            .iter()
            .map(|(k, v)| 2 + k.len() + v.encoded_len())
            .sum()
    }

    fn total_bytes(&self) -> usize {
        self.all_peers_bytes()
            + self
                .authority_only
                .iter()
                .map(|(k, v)| 2 + k.len() + v.encoded_len())
                .sum::<usize>()
    }
}

/// Per-world ECS resource holding every mod's world-scoped KV namespace and
/// isolated deterministic RNG counter.
#[derive(Resource, Default, Clone, Debug, PartialEq, Eq)]
pub struct ModKvStore {
    world_seed: u64,
    specs: BTreeMap<String, KvNamespaceSpec>,
    namespaces: BTreeMap<String, KvNamespace>,
}

impl ModKvStore {
    pub fn new(world_seed: u64, specs: Vec<KvNamespaceSpec>) -> Self {
        let mut spec_map = BTreeMap::new();
        for spec in specs {
            spec_map.insert(spec.mod_id.clone(), spec);
        }
        Self {
            world_seed,
            specs: spec_map,
            namespaces: BTreeMap::new(),
        }
    }

    pub fn set_specs(&mut self, specs: Vec<KvNamespaceSpec>) {
        self.specs.clear();
        for spec in specs {
            self.specs.insert(spec.mod_id.clone(), spec);
        }
    }

    pub fn set_world_seed(&mut self, world_seed: u64) {
        self.world_seed = world_seed;
    }

    pub fn world_seed(&self) -> u64 {
        self.world_seed
    }

    pub fn is_empty(&self) -> bool {
        self.namespaces.values().all(KvNamespace::is_empty)
    }

    pub fn has_namespace(&self, mod_id: &str) -> bool {
        self.namespaces.get(mod_id).is_some_and(|ns| !ns.is_empty())
    }

    pub fn namespaces(&self) -> &BTreeMap<String, KvNamespace> {
        &self.namespaces
    }

    fn spec_for(&self, mod_id: &str) -> KvNamespaceSpec {
        self.specs
            .get(mod_id)
            .cloned()
            .unwrap_or_else(|| KvNamespaceSpec::default_for(mod_id))
    }

    pub fn get(&self, mod_id: &str, sync: KvSync, key: &str) -> Option<&KvValue> {
        let ns = self.namespaces.get(mod_id)?;
        match sync {
            KvSync::AllPeers => ns.all_peers.get(key),
            KvSync::AuthorityOnly => ns.authority_only.get(key),
        }
    }

    /// Cross-mod read permitted ONLY when `target_mod_id` explicitly exported a
    /// prefix matching `key`.
    pub fn get_exported(&self, target_mod_id: &str, sync: KvSync, key: &str) -> Option<&KvValue> {
        let spec = self.specs.get(target_mod_id)?;
        if !spec.is_exported_key(key) {
            return None;
        }
        self.get(target_mod_id, sync, key)
    }

    pub fn set(
        &mut self,
        mod_id: &str,
        sync: KvSync,
        key: &str,
        value: KvValue,
    ) -> Result<Option<KvValue>, KvError> {
        if key.is_empty() {
            return Err(KvError::EmptyKey);
        }
        if key.len() > MAX_KV_KEY_BYTES {
            return Err(KvError::KeyTooLong {
                len: key.len(),
                max: MAX_KV_KEY_BYTES,
            });
        }
        value.validate()?;
        let spec = self.spec_for(mod_id);
        let ns = self.namespaces.entry(mod_id.to_string()).or_default();
        let map = match sync {
            KvSync::AllPeers => &ns.all_peers,
            KvSync::AuthorityOnly => &ns.authority_only,
        };
        let prev_entry_bytes = map.get(key).map(|v| 2 + key.len() + v.encoded_len());
        let new_entry_bytes = 2 + key.len() + value.encoded_len();
        let new_keys = if prev_entry_bytes.is_some() {
            ns.key_count()
        } else {
            ns.key_count() + 1
        };
        if new_keys > spec.max_keys {
            return Err(KvError::QuotaKeysExceeded {
                mod_id: mod_id.to_string(),
                max: spec.max_keys,
            });
        }
        let new_total = ns
            .total_bytes()
            .saturating_sub(prev_entry_bytes.unwrap_or(0))
            + new_entry_bytes;
        if new_total > spec.max_bytes {
            return Err(KvError::QuotaBytesExceeded {
                mod_id: mod_id.to_string(),
                max: spec.max_bytes,
            });
        }
        if sync == KvSync::AllPeers {
            let new_ap = ns
                .all_peers_bytes()
                .saturating_sub(prev_entry_bytes.unwrap_or(0))
                + new_entry_bytes;
            if new_ap > spec.all_peers_max_bytes {
                return Err(KvError::AllPeersQuotaExceeded {
                    mod_id: mod_id.to_string(),
                    max: spec.all_peers_max_bytes,
                });
            }
        }
        let map = match sync {
            KvSync::AllPeers => &mut ns.all_peers,
            KvSync::AuthorityOnly => &mut ns.authority_only,
        };
        Ok(map.insert(key.to_string(), value))
    }

    pub fn remove(&mut self, mod_id: &str, sync: KvSync, key: &str) -> Option<KvValue> {
        let ns = self.namespaces.get_mut(mod_id)?;
        let prev = match sync {
            KvSync::AllPeers => ns.all_peers.remove(key),
            KvSync::AuthorityOnly => ns.authority_only.remove(key),
        };
        if ns.is_empty() {
            self.namespaces.remove(mod_id);
        }
        prev
    }

    pub fn rng_counter(&self, mod_id: &str) -> u64 {
        self.namespaces.get(mod_id).map_or(0, |ns| ns.rng_counter)
    }

    pub fn set_rng_counter(&mut self, mod_id: &str, counter: u64) {
        if counter == 0 {
            if let Some(ns) = self.namespaces.get_mut(mod_id) {
                ns.rng_counter = 0;
                if ns.is_empty() {
                    self.namespaces.remove(mod_id);
                }
            }
            return;
        }
        self.namespaces
            .entry(mod_id.to_string())
            .or_default()
            .rng_counter = counter;
    }

    /// Draws the next deterministic 32-bit random number for `mod_id` keyed by
    /// `(world_seed, blake3(mod_id), draw_counter++)`, completely isolated from
    /// every other mod and from core sim RNG streams.
    pub fn next_rng_u32(&mut self, mod_id: &str) -> u32 {
        let ns = self.namespaces.entry(mod_id.to_string()).or_default();
        let draw = ns.rng_counter;
        ns.rng_counter = draw.wrapping_add(1);
        mod_rng_draw(self.world_seed, mod_id, draw)
    }

    /// Replaces all live KV namespaces from a snapshot's `(all_peers, authority_only)` sections.
    pub fn replace_from_snapshot(&mut self, all_peers: &[KvSection], authority: &[KvSection]) {
        self.namespaces.clear();
        for sec in all_peers {
            let ns = self.namespaces.entry(sec.mod_id.clone()).or_default();
            for (k, v) in &sec.entries {
                ns.all_peers.insert(k.clone(), v.clone());
            }
        }
        for sec in authority {
            let ns = self.namespaces.entry(sec.mod_id.clone()).or_default();
            ns.rng_counter = sec.rng_counter;
            for (k, v) in &sec.entries {
                ns.authority_only.insert(k.clone(), v.clone());
            }
        }
    }

    /// Serializes all non-empty namespaces into `(all_peers, authority_only)` sections.
    pub fn to_sections(&self) -> (Vec<KvSection>, Vec<KvSection>) {
        let mut all_peers = Vec::new();
        let mut authority = Vec::new();
        for (mod_id, ns) in &self.namespaces {
            if !ns.all_peers.is_empty() {
                all_peers.push(KvSection {
                    mod_id: mod_id.clone(),
                    rng_counter: 0,
                    entries: ns
                        .all_peers
                        .iter()
                        .map(|(k, v)| (k.clone(), v.clone()))
                        .collect(),
                });
            }
            if !ns.authority_only.is_empty() || ns.rng_counter != 0 {
                authority.push(KvSection {
                    mod_id: mod_id.clone(),
                    rng_counter: ns.rng_counter,
                    entries: ns
                        .authority_only
                        .iter()
                        .map(|(k, v)| (k.clone(), v.clone()))
                        .collect(),
                });
            }
        }
        (all_peers, authority)
    }
}

/// Deterministic per-mod isolated RNG draw: `blake3("kjk-mod-rng-v1\0" || seed || blake3(mod_id) || counter)`.
pub fn mod_rng_draw(world_seed: u64, mod_id: &str, counter: u64) -> u32 {
    let mod_hash = blake3::hash(mod_id.as_bytes());
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"kjk-mod-rng-v1\0");
    hasher.update(&world_seed.to_le_bytes());
    hasher.update(mod_hash.as_bytes());
    hasher.update(&counter.to_le_bytes());
    let out = hasher.finalize();
    u32::from_le_bytes([
        out.as_bytes()[0],
        out.as_bytes()[1],
        out.as_bytes()[2],
        out.as_bytes()[3],
    ])
}

/// Canonical wire/snapshot encoding of `KvValue`.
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
pub(crate) fn encode_kv_sections(sections: &[KvSection], include_rng: bool, out: &mut Writer) {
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

pub(crate) fn decode_kv_sections(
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

/// Encodes authority-only deferred mod events (PR 4.5 `ModEventBus` overflow).
pub(crate) fn encode_deferred_events(events: &[DeferredModEvent], out: &mut Writer) {
    out.u32(u32::try_from(events.len()).expect("fewer than 2^32 deferred events"));
    for ev in events {
        out.u32(ev.emitter_mod_index);
        out.u32(ev.emitter_priority as u32);
        out.u32(ev.sequence);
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
    let mut input = Reader::new("deferred_mod_events", bytes);
    let events = decode_deferred_events(&mut input)?;
    input.finish()?;
    Ok(events)
}

pub(crate) fn decode_deferred_events(
    input: &mut Reader,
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
            topic,
            payload,
        });
    }
    Ok(out)
}

/// Resource holding authority-only deferred mod events carried across ticks.
#[derive(Resource, Default, Clone, Debug, PartialEq, Eq)]
pub struct DeferredModEvents(pub Vec<DeferredModEvent>);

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
}
