//! Unified world-scoped mod KV store and per-mod isolated deterministic RNG (PR 4.3).

use std::collections::BTreeMap;
use std::sync::{Mutex, PoisonError};

use bevy_ecs::prelude::Resource;
use sim_core::cold_cx::{
    KvError, KvNamespaceSpec, KvSync, KvValue, MAX_KV_KEY_BYTES, MAX_KV_VALUE_BYTES, canon_f32,
};
use sim_core::wire::{ByteReader as Reader, DecodeError, Writer};

use crate::mod_data::ModData;
use crate::shared_sections::SharedSections;
use sim_core::tables::{TableSpec, Tables};

/// Canonical wire and snapshot encoding of `KvValue`.
pub fn encode_kv_value(val: &KvValue, out: &mut Writer) {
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

/// Reads what [`encode_kv_value`] wrote.
pub fn decode_kv_value(input: &mut Reader) -> Result<KvValue, DecodeError> {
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

/// One mod's serialized KV section in a snapshot (either `all_peers` or `authority_only`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KvSection {
    pub mod_id: String,
    /// Per-mod isolated RNG draw counter (populated in `authority_kv`; always `0` in `mod_kv`).
    pub rng_counter: u64,
    /// Entries sorted strictly by ascending UTF-8 key.
    pub entries: Vec<(String, KvValue)>,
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

type CachedKvSlot = Option<(u64, SharedSections<KvSection>)>;

#[derive(Default, Debug)]
struct KvSectionCacheInner {
    all_peers: CachedKvSlot,
    authority: CachedKvSlot,
}

#[derive(Default, Debug)]
struct KvSectionCache(Mutex<KvSectionCacheInner>);

impl Clone for KvSectionCache {
    fn clone(&self) -> Self {
        let guard = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        Self(Mutex::new(KvSectionCacheInner {
            all_peers: guard.all_peers.clone(),
            authority: guard.authority.clone(),
        }))
    }
}

/// Per-world ECS resource holding every mod's world-scoped KV namespace and
/// isolated deterministic RNG counter.
#[derive(Resource, Default, Clone, Debug)]
pub struct ModKvStore {
    world_seed: u64,
    specs: BTreeMap<String, KvNamespaceSpec>,
    namespaces: BTreeMap<String, KvNamespace>,
    all_peers_gen: u64,
    authority_gen: u64,
    cache: KvSectionCache,
    /// The mods' tables and systems.
    data: ModData,
    table_specs: Vec<TableSpec>,
}

impl PartialEq for ModKvStore {
    fn eq(&self, other: &Self) -> bool {
        self.world_seed == other.world_seed
            && self.specs == other.specs
            && self.namespaces == other.namespaces
            && self.data == other.data
    }
}

impl Eq for ModKvStore {}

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
            all_peers_gen: 0,
            authority_gen: 0,
            cache: KvSectionCache::default(),
            data: ModData::default(),
            table_specs: Vec::new(),
        }
    }

    /// The same store for mods that declare these campaign tables.
    #[must_use]
    pub fn with_tables(mut self, specs: Vec<TableSpec>) -> Self {
        self.set_table_specs(specs);
        self
    }

    /// Other mods declare their campaign tables. The rows stay.
    pub fn set_table_specs(&mut self, specs: Vec<TableSpec>) {
        self.data.tables = Tables::declared(&self.data.tables, &specs);
        self.table_specs = specs;
    }

    /// The mods' tables and systems.
    pub fn data(&self) -> &ModData {
        &self.data
    }

    pub fn data_mut(&mut self) -> &mut ModData {
        &mut self.data
    }

    /// Takes the tables, the systems and the half heard events of a snapshot. The rows stay as they are, also those that
    /// do not have the form that the mods declare now.
    pub fn replace_data(&mut self, data: &ModData) {
        self.data.systems.clone_from(&data.systems);
        self.data.heard.clone_from(&data.heard);
        self.data.tables = Tables::declared(&data.tables, &self.table_specs);
    }

    /// Takes the tables of a saved universe, which keeps them once for all its cells.
    pub fn replace_tables(&mut self, tables: &Tables) {
        self.data.tables = Tables::declared(tables, &self.table_specs);
    }

    #[inline]
    pub fn all_peers_generation(&self) -> u64 {
        self.all_peers_gen
    }

    #[inline]
    pub fn authority_generation(&self) -> u64 {
        self.authority_gen
    }

    #[inline]
    fn bump_all_peers(&mut self) {
        self.all_peers_gen = self.all_peers_gen.wrapping_add(1);
        if self.all_peers_gen == 0 {
            self.cache
                .0
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .all_peers = None;
        }
    }

    #[inline]
    fn bump_authority(&mut self) {
        self.authority_gen = self.authority_gen.wrapping_add(1);
        if self.authority_gen == 0 {
            self.cache
                .0
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .authority = None;
        }
    }

    /// Test helper for verifying `u64` generation wrap-around cache invalidation (`M5`).
    #[doc(hidden)]
    pub fn set_generations_for_test(&mut self, all_peers_gen: u64, authority_gen: u64) {
        self.all_peers_gen = all_peers_gen;
        self.authority_gen = authority_gen;
        let mut cache = self.cache.0.lock().unwrap_or_else(PoisonError::into_inner);
        cache.all_peers = None;
        cache.authority = None;
    }

    pub fn set_specs(&mut self, specs: Vec<KvNamespaceSpec>) {
        self.specs.clear();
        for spec in specs {
            self.specs.insert(spec.mod_id.clone(), spec);
        }
    }

    pub fn set_world_seed(&mut self, world_seed: u64) {
        if self.world_seed != world_seed {
            self.world_seed = world_seed;
            self.bump_authority();
        }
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
        let changed = map.get(key) != Some(&value);
        let prev = map.insert(key.to_string(), value);
        if changed {
            match sync {
                KvSync::AllPeers => self.bump_all_peers(),
                KvSync::AuthorityOnly => self.bump_authority(),
            }
        }
        Ok(prev)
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
        if prev.is_some() {
            match sync {
                KvSync::AllPeers => self.bump_all_peers(),
                KvSync::AuthorityOnly => self.bump_authority(),
            }
        }
        prev
    }

    pub fn rng_counter(&self, mod_id: &str) -> u64 {
        self.namespaces.get(mod_id).map_or(0, |ns| ns.rng_counter)
    }

    pub fn set_rng_counter(&mut self, mod_id: &str, counter: u64) {
        if self.rng_counter(mod_id) == counter {
            return;
        }
        if counter == 0 {
            if let Some(ns) = self.namespaces.get_mut(mod_id) {
                ns.rng_counter = 0;
                if ns.is_empty() {
                    self.namespaces.remove(mod_id);
                }
            }
            self.bump_authority();
            return;
        }
        self.namespaces
            .entry(mod_id.to_string())
            .or_default()
            .rng_counter = counter;
        self.bump_authority();
    }

    /// Draws the next deterministic 32-bit random number for `mod_id` keyed by
    /// `(world_seed, blake3(mod_id), draw_counter++)`, completely isolated from
    /// every other mod and from core sim RNG streams.
    pub fn next_rng_u32(&mut self, mod_id: &str) -> u32 {
        let ns = self.namespaces.entry(mod_id.to_string()).or_default();
        let draw = ns.rng_counter;
        ns.rng_counter = draw.wrapping_add(1);
        let world_seed = self.world_seed;
        self.bump_authority();
        mod_rng_draw(world_seed, mod_id, draw)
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
        self.all_peers_gen = self.all_peers_gen.wrapping_add(1);
        self.authority_gen = self.authority_gen.wrapping_add(1);
        let mut cache = self.cache.0.lock().unwrap_or_else(PoisonError::into_inner);
        cache.all_peers = None;
        cache.authority = None;
    }

    /// Returns Arc-shared `(all_peers, authority_only)` KV sections (`Seam 7+`).
    /// Clean ticks return cached `SharedSections` in O(1) (`Arc::clone`).
    pub fn to_shared_sections(&self) -> (SharedSections<KvSection>, SharedSections<KvSection>) {
        let cached_all = {
            let cache = self.cache.0.lock().unwrap_or_else(PoisonError::into_inner);
            cache
                .all_peers
                .as_ref()
                .filter(|(g, _)| *g == self.all_peers_gen)
                .map(|(_, s)| s.clone())
        };
        let all_peers = match cached_all {
            Some(s) => s,
            None => {
                let mut sections = Vec::new();
                for (mod_id, ns) in &self.namespaces {
                    if !ns.all_peers.is_empty() {
                        sections.push(KvSection {
                            mod_id: mod_id.clone(),
                            rng_counter: 0,
                            entries: ns
                                .all_peers
                                .iter()
                                .map(|(k, v)| (k.clone(), v.clone()))
                                .collect(),
                        });
                    }
                }
                let shared = SharedSections::from_vec(sections);
                let mut cache = self.cache.0.lock().unwrap_or_else(PoisonError::into_inner);
                cache.all_peers = Some((self.all_peers_gen, shared.clone()));
                shared
            }
        };

        let cached_auth = {
            let cache = self.cache.0.lock().unwrap_or_else(PoisonError::into_inner);
            cache
                .authority
                .as_ref()
                .filter(|(g, _)| *g == self.authority_gen)
                .map(|(_, s)| s.clone())
        };
        let authority = match cached_auth {
            Some(s) => s,
            None => {
                let mut sections = Vec::new();
                for (mod_id, ns) in &self.namespaces {
                    if !ns.authority_only.is_empty() || ns.rng_counter != 0 {
                        sections.push(KvSection {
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
                let shared = SharedSections::from_vec(sections);
                let mut cache = self.cache.0.lock().unwrap_or_else(PoisonError::into_inner);
                cache.authority = Some((self.authority_gen, shared.clone()));
                shared
            }
        };

        (all_peers, authority)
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
