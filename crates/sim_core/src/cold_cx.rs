//! Shared cold-hook context (`ColdCx`), unified KV value types, atomic
//! savepoint undo log, deferred event records, and save-upgrade traits (PR 4.3).
//!
//! Lives in `sim_core` (zero external dependencies beyond `mod_abi`) so `sim`,
//! `wasm_host` (PR 4.5), and `script_host` (PR 4.6) share the exact same
//! rollback-safe state mutation contract.

use crate::SimId;
use crate::hooks::PendingModNotice;

/// Maximum UTF-8 byte length of a single KV key.
pub const MAX_KV_KEY_BYTES: usize = 128;
/// Maximum byte length of a `KvValue::Str` or `KvValue::Bytes` value.
pub const MAX_KV_VALUE_BYTES: usize = 256;
/// Maximum number of keys in any single mod's KV namespace.
pub const MAX_KV_KEYS_PER_MOD: usize = 256;
/// Maximum total encoded KV bytes per mod (`authority_only` + `all_peers`).
pub const MAX_KV_BYTES_PER_MOD: usize = 32 * 1024;
/// Maximum sum of all mods' declared KV quotas across one profile.
pub const MAX_KV_BYTES_PROFILE: usize = 256 * 1024;
/// Maximum `all_peers` KV bytes for any single mod.
pub const MAX_ALL_PEERS_KV_BYTES_PER_MOD: usize = 1024;
/// Maximum total `all_peers` KV bytes summed across all mods in one profile.
pub const MAX_ALL_PEERS_KV_BYTES_PROFILE: usize = 4 * 1024;

/// Maximum topic byte length for a deferred mod event.
pub const MAX_EVENT_TOPIC_BYTES: usize = 64;
/// Maximum payload byte length for a deferred mod event.
pub const MAX_EVENT_PAYLOAD_BYTES: usize = 512;

/// Sentinel passed as `from_schema` to [`SaveUpgradeHook::on_save_upgrade`]
/// when loading a pre-Phase-4 save that already contains component rows or KV
/// data for the active mod (`0` is passed only when the save has no trace of
/// the mod at all).
pub const LEGACY_SCHEMA_VERSION: u32 = u32::MAX;

/// Canonicalizes an `f32` to deterministic IEEE-754 bits:
/// `-0.0` becomes `+0.0` (`0x0000_0000`), and every NaN becomes quiet canonical
/// NaN (`0x7FC0_0000`), matching WASM and Tier-2 script determinism rules.
#[inline]
pub fn canon_f32(v: f32) -> u32 {
    if v.is_nan() {
        0x7FC0_0000
    } else if v == 0.0 {
        0
    } else {
        v.to_bits()
    }
}

/// Replication scope for a mod KV key.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum KvSync {
    /// Host-only (default). Never sent on the wire; kept dormant on disk when
    /// a mod is removed under `SaveLoadPolicy::Fit`.
    AuthorityOnly,
    /// Replicated to co-op clients so `[view_wasm]` HUDs can read mod quest
    /// state (`<= 1 KiB/mod`, `<= 4 KiB/profile`).
    AllPeers,
}

/// Typed value stored in a mod's world-scoped KV namespace.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KvValue {
    Bool(bool),
    Int(i64),
    /// Canonical IEEE-754 `f32` bit pattern produced by [`canon_f32`].
    Float(u32),
    /// UTF-8 string (`<= MAX_KV_VALUE_BYTES`).
    Str(String),
    /// Opaque byte vector (`<= MAX_KV_VALUE_BYTES`).
    Bytes(Vec<u8>),
}

impl KvValue {
    /// Constructs a canonicalized `KvValue::Float`.
    #[inline]
    pub fn float(v: f32) -> Self {
        Self::Float(canon_f32(v))
    }

    /// Returns the float value if this is `KvValue::Float`.
    #[inline]
    pub fn as_f32(&self) -> Option<f32> {
        match *self {
            Self::Float(bits) => Some(f32::from_bits(bits)),
            _ => None,
        }
    }

    /// Canonical serialized byte footprint used for quota accounting.
    pub fn encoded_len(&self) -> usize {
        match self {
            Self::Bool(_) => 2,
            Self::Int(_) => 9,
            Self::Float(_) => 5,
            Self::Str(s) => 3 + s.len(),
            Self::Bytes(b) => 3 + b.len(),
        }
    }

    /// Validates value size limits and float bit canonicalization.
    pub fn validate(&self) -> Result<(), KvError> {
        match self {
            Self::Bool(_) | Self::Int(_) => Ok(()),
            Self::Float(bits) => {
                if canon_f32(f32::from_bits(*bits)) != *bits {
                    return Err(KvError::NonCanonicalFloat);
                }
                Ok(())
            }
            Self::Str(s) if s.len() > MAX_KV_VALUE_BYTES => Err(KvError::ValueTooLarge {
                len: s.len(),
                max: MAX_KV_VALUE_BYTES,
            }),
            Self::Bytes(b) if b.len() > MAX_KV_VALUE_BYTES => Err(KvError::ValueTooLarge {
                len: b.len(),
                max: MAX_KV_VALUE_BYTES,
            }),
            Self::Str(_) | Self::Bytes(_) => Ok(()),
        }
    }
}

/// Errors returned by KV operations or mount-time quota checks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KvError {
    EmptyKey,
    KeyTooLong { len: usize, max: usize },
    ValueTooLarge { len: usize, max: usize },
    NonCanonicalFloat,
    QuotaKeysExceeded { mod_id: String, max: usize },
    QuotaBytesExceeded { mod_id: String, max: usize },
    AllPeersQuotaExceeded { mod_id: String, max: usize },
    ReadOnlyContext,
}

impl core::fmt::Display for KvError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::EmptyKey => write!(f, "KV key must be non-empty"),
            Self::KeyTooLong { len, max } => {
                write!(f, "KV key is {len} bytes (limit {max})")
            }
            Self::ValueTooLarge { len, max } => {
                write!(f, "KV value is {len} bytes (limit {max})")
            }
            Self::NonCanonicalFloat => write!(f, "KV float bits are not canonical"),
            Self::QuotaKeysExceeded { mod_id, max } => {
                write!(f, "mod {mod_id:?} exceeded KV key limit ({max})")
            }
            Self::QuotaBytesExceeded { mod_id, max } => {
                write!(f, "mod {mod_id:?} exceeded KV byte quota ({max} B)")
            }
            Self::AllPeersQuotaExceeded { mod_id, max } => {
                write!(f, "mod {mod_id:?} exceeded all_peers KV quota ({max} B)")
            }
            Self::ReadOnlyContext => write!(f, "KV mutation forbidden in read-only context"),
        }
    }
}

impl std::error::Error for KvError {}

/// Declared KV quota & visibility policy for one mounted mod.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KvNamespaceSpec {
    pub mod_id: String,
    pub max_bytes: usize,
    pub max_keys: usize,
    pub all_peers_max_bytes: usize,
    /// Key prefixes explicitly readable by other mods via `kv_read_exported`.
    pub exported_prefixes: Vec<String>,
    /// Unified mod state schema version (`0` when undeclared).
    pub schema_version: u32,
}

impl KvNamespaceSpec {
    /// Conservative defaults for a mod with KV enabled.
    pub fn default_for(mod_id: impl Into<String>) -> Self {
        Self {
            mod_id: mod_id.into(),
            max_bytes: MAX_KV_BYTES_PER_MOD,
            max_keys: MAX_KV_KEYS_PER_MOD,
            all_peers_max_bytes: MAX_ALL_PEERS_KV_BYTES_PER_MOD,
            exported_prefixes: Vec::new(),
            schema_version: 1,
        }
    }

    /// True if `key` matches any prefix explicitly listed in `exported_prefixes`.
    pub fn is_exported_key(&self, key: &str) -> bool {
        self.exported_prefixes
            .iter()
            .any(|prefix| !prefix.is_empty() && key.starts_with(prefix.as_str()))
    }
}

/// Authority-only deferred event persisted across ticks in `Snapshot` and
/// covered by `Snapshot::authority_hash()` (used by PR 4.5 `ModEventBus` & Seam 6).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeferredModEvent {
    pub emitter_mod_index: u32,
    pub emitter_priority: i32,
    pub sequence: u32,
    pub tick: u64,
    pub cell: crate::CellId,
    pub actors: [Option<SimId>; 2],
    pub topic: String,
    pub payload: Vec<u8>,
}

/// Manifest record of one sim-affecting mod embedded in `Save::mods` and
/// mirrored in `saves::Meta::mods` (client-only mods are excluded).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedModRecord {
    pub id: String,
    pub version: String,
    pub schema_version: u32,
    pub digest: [u8; 32],
}

/// Inverse state mutation recorded inside a [`ColdCx`] savepoint undo log.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ColdUndoEntry {
    KvSet {
        mod_id: String,
        sync: KvSync,
        key: String,
        previous: Option<KvValue>,
    },
    CompSet {
        table_idx: usize,
        entity: SimId,
        previous: Option<Vec<u8>>,
    },
    RngCounter {
        mod_id: String,
        previous: u64,
    },
    EventPushed,
    NoticePushed,
}

/// Storage backend plugged into [`ColdCx`] by `sim` (and reused verbatim by
/// `wasm_host` in PR 4.5 and `script_host` in PR 4.6).
pub trait ColdCxBackend {
    fn kv_get(&self, mod_id: &str, sync: KvSync, key: &str) -> Option<&KvValue>;
    fn kv_get_exported(&self, target_mod_id: &str, sync: KvSync, key: &str) -> Option<&KvValue>;
    fn kv_set(
        &mut self,
        mod_id: &str,
        sync: KvSync,
        key: &str,
        val: KvValue,
    ) -> Result<Option<KvValue>, KvError>;
    fn kv_remove(&mut self, mod_id: &str, sync: KvSync, key: &str) -> Option<KvValue>;

    fn comp_table_index(&self, mod_index: u32, local_index: u16) -> Option<usize>;
    fn comp_get(&self, table_idx: usize, entity: SimId) -> Option<&[u8]>;
    fn comp_set_raw(
        &mut self,
        table_idx: usize,
        entity: SimId,
        bytes: Vec<u8>,
    ) -> Result<Option<Vec<u8>>, String>;
    fn comp_remove_raw(&mut self, table_idx: usize, entity: SimId) -> Option<Vec<u8>>;

    fn rng_counter(&self, mod_id: &str) -> u64;
    fn rng_set_counter(&mut self, mod_id: &str, counter: u64);
    fn rng_next_u32(&mut self, mod_id: &str) -> u32;

    fn push_event(&mut self, event: DeferredModEvent);
    fn pop_event(&mut self);

    fn push_notice(&mut self, notice: PendingModNotice);
    fn pop_notice(&mut self);
}

/// Unified transactional cold-hook context with atomic savepoint rollback.
///
/// Every mutation (`kv_set`, `kv_remove`, `comp_set`, `comp_remove`, `rng_u32`,
/// `emit_event`, `emit_notice`) is recorded in `undo`. Calling [`Self::rollback`]
/// restores the exact pre-call state of KV, components, RNG counters, deferred
/// events, and notices. Dropping without [`Self::commit`] rolls back
/// automatically so faults never leave partial writes behind.
pub struct ColdCx<'a> {
    mod_id: String,
    mod_index: u32,
    priority: i32,
    read_only: bool,
    event_seq: u32,
    backend: &'a mut dyn ColdCxBackend,
    undo: Vec<ColdUndoEntry>,
    committed: bool,
}

impl<'a> ColdCx<'a> {
    pub fn new(
        mod_id: impl Into<String>,
        mod_index: u32,
        priority: i32,
        read_only: bool,
        backend: &'a mut dyn ColdCxBackend,
    ) -> Self {
        Self {
            mod_id: mod_id.into(),
            mod_index,
            priority,
            read_only,
            event_seq: 0,
            backend,
            undo: Vec::new(),
            committed: false,
        }
    }

    pub fn mod_id(&self) -> &str {
        &self.mod_id
    }

    pub fn is_read_only(&self) -> bool {
        self.read_only
    }

    pub fn kv_get(&self, sync: KvSync, key: &str) -> Option<&KvValue> {
        self.backend.kv_get(&self.mod_id, sync, key)
    }

    /// Reads an explicitly `exported = true` prefix key from another mod
    /// (private keys in another mod are never readable).
    pub fn kv_read_exported(
        &self,
        target_mod_id: &str,
        sync: KvSync,
        key: &str,
    ) -> Option<&KvValue> {
        self.backend.kv_get_exported(target_mod_id, sync, key)
    }

    pub fn kv_set(&mut self, sync: KvSync, key: &str, value: KvValue) -> Result<(), KvError> {
        if self.read_only {
            return Err(KvError::ReadOnlyContext);
        }
        let previous = self.backend.kv_set(&self.mod_id, sync, key, value)?;
        self.undo.push(ColdUndoEntry::KvSet {
            mod_id: self.mod_id.clone(),
            sync,
            key: key.to_string(),
            previous,
        });
        Ok(())
    }

    pub fn kv_remove(&mut self, sync: KvSync, key: &str) -> Result<bool, KvError> {
        if self.read_only {
            return Err(KvError::ReadOnlyContext);
        }
        let previous = self.backend.kv_remove(&self.mod_id, sync, key);
        let existed = previous.is_some();
        if existed {
            self.undo.push(ColdUndoEntry::KvSet {
                mod_id: self.mod_id.clone(),
                sync,
                key: key.to_string(),
                previous,
            });
        }
        Ok(existed)
    }

    pub fn comp_get(&self, local_index: u16, entity: SimId) -> Option<&[u8]> {
        let idx = self.backend.comp_table_index(self.mod_index, local_index)?;
        self.backend.comp_get(idx, entity)
    }

    pub fn comp_set(
        &mut self,
        local_index: u16,
        entity: SimId,
        bytes: Vec<u8>,
    ) -> Result<(), String> {
        if self.read_only {
            return Err("component mutation forbidden in read-only context".to_string());
        }
        let idx = self
            .backend
            .comp_table_index(self.mod_index, local_index)
            .ok_or_else(|| {
                format!(
                    "mod {:?} has no component at local_index {local_index}",
                    self.mod_id
                )
            })?;
        let previous = self.backend.comp_set_raw(idx, entity, bytes)?;
        self.undo.push(ColdUndoEntry::CompSet {
            table_idx: idx,
            entity,
            previous,
        });
        Ok(())
    }

    pub fn comp_remove(&mut self, local_index: u16, entity: SimId) -> Result<bool, String> {
        if self.read_only {
            return Err("component removal forbidden in read-only context".to_string());
        }
        let Some(idx) = self.backend.comp_table_index(self.mod_index, local_index) else {
            return Ok(false);
        };
        let previous = self.backend.comp_remove_raw(idx, entity);
        let existed = previous.is_some();
        if existed {
            self.undo.push(ColdUndoEntry::CompSet {
                table_idx: idx,
                entity,
                previous,
            });
        }
        Ok(existed)
    }

    /// Draws the next deterministic 32-bit pseudo-random number from this mod's
    /// isolated RNG stream (`(world_seed, blake3(mod_id), counter++)`).
    pub fn rng_u32(&mut self) -> Result<u32, KvError> {
        if self.read_only {
            return Err(KvError::ReadOnlyContext);
        }
        let previous = self.backend.rng_counter(&self.mod_id);
        let value = self.backend.rng_next_u32(&self.mod_id);
        self.undo.push(ColdUndoEntry::RngCounter {
            mod_id: self.mod_id.clone(),
            previous,
        });
        Ok(value)
    }

    pub fn emit_event(&mut self, topic: impl Into<String>, payload: Vec<u8>) -> Result<(), String> {
        if self.read_only {
            return Err("event emission forbidden in read-only context".to_string());
        }
        let topic = topic.into();
        if topic.is_empty() || topic.len() > MAX_EVENT_TOPIC_BYTES {
            return Err(format!(
                "event topic length {} outside 1..={MAX_EVENT_TOPIC_BYTES}",
                topic.len()
            ));
        }
        if payload.len() > MAX_EVENT_PAYLOAD_BYTES {
            return Err(format!(
                "event payload length {} exceeds {MAX_EVENT_PAYLOAD_BYTES}",
                payload.len()
            ));
        }
        let seq = self.event_seq;
        self.event_seq = self.event_seq.saturating_add(1);
        self.backend.push_event(DeferredModEvent {
            emitter_mod_index: self.mod_index,
            emitter_priority: self.priority,
            sequence: seq,
            tick: 0,
            cell: crate::CellId::ROOT,
            actors: [None, None],
            topic,
            payload,
        });
        self.undo.push(ColdUndoEntry::EventPushed);
        Ok(())
    }

    /// Emits a Seam 6 cell- and actor-qualified deferred event (`PR 4.0b`).
    pub fn emit_event_in(
        &mut self,
        tick: u64,
        cell: crate::CellId,
        actors: [Option<SimId>; 2],
        topic: String,
        payload: Vec<u8>,
    ) -> Result<(), String> {
        if topic.is_empty() || topic.len() > MAX_EVENT_TOPIC_BYTES {
            return Err(format!(
                "event topic length {} outside 1..={MAX_EVENT_TOPIC_BYTES}",
                topic.len()
            ));
        }
        if payload.len() > MAX_EVENT_PAYLOAD_BYTES {
            return Err(format!(
                "event payload length {} exceeds {MAX_EVENT_PAYLOAD_BYTES}",
                payload.len()
            ));
        }
        let seq = self.event_seq;
        self.event_seq = self.event_seq.saturating_add(1);
        self.backend.push_event(DeferredModEvent {
            emitter_mod_index: self.mod_index,
            emitter_priority: self.priority,
            sequence: seq,
            tick,
            cell,
            actors,
            topic,
            payload,
        });
        self.undo.push(ColdUndoEntry::EventPushed);
        Ok(())
    }

    pub fn emit_notice(
        &mut self,
        seat: Option<u8>,
        tag: u16,
        payload: Vec<u8>,
    ) -> Result<(), String> {
        if self.read_only {
            return Err("notice emission forbidden in read-only context".to_string());
        }
        self.backend
            .push_notice(PendingModNotice { seat, tag, payload });
        self.undo.push(ColdUndoEntry::NoticePushed);
        Ok(())
    }

    /// Number of recorded undo entries in the active savepoint.
    pub fn undo_len(&self) -> usize {
        self.undo.len()
    }

    /// Commits all recorded mutations and clears the undo log.
    pub fn commit(mut self) {
        self.undo.clear();
        self.committed = true;
    }

    /// Atomically rolls back every mutation performed through this `ColdCx`
    /// in reverse order (KV, components, RNG draw counter, events, notices).
    pub fn rollback(mut self) {
        self.apply_rollback();
        self.committed = true;
    }

    fn apply_rollback(&mut self) {
        while let Some(entry) = self.undo.pop() {
            match entry {
                ColdUndoEntry::KvSet {
                    mod_id,
                    sync,
                    key,
                    previous,
                } => match previous {
                    Some(val) => {
                        let _ = self.backend.kv_set(&mod_id, sync, &key, val);
                    }
                    None => {
                        let _ = self.backend.kv_remove(&mod_id, sync, &key);
                    }
                },
                ColdUndoEntry::CompSet {
                    table_idx,
                    entity,
                    previous,
                } => match previous {
                    Some(bytes) => {
                        let _ = self.backend.comp_set_raw(table_idx, entity, bytes);
                    }
                    None => {
                        let _ = self.backend.comp_remove_raw(table_idx, entity);
                    }
                },
                ColdUndoEntry::RngCounter { mod_id, previous } => {
                    self.backend.rng_set_counter(&mod_id, previous);
                }
                ColdUndoEntry::EventPushed => {
                    self.backend.pop_event();
                }
                ColdUndoEntry::NoticePushed => {
                    self.backend.pop_notice();
                }
            }
        }
    }
}

impl Drop for ColdCx<'_> {
    fn drop(&mut self) {
        if !self.committed {
            self.apply_rollback();
        }
    }
}

/// Authority-only hook run during save load before `fit_components()` in
/// `sim_mod_index` → ascending `SimId` order (entity spawning is forbidden by
/// construction because only [`ColdCx`] is exposed).
pub trait SaveUpgradeHook: Send + Sync {
    fn on_save_upgrade(
        &self,
        from_schema: u32,
        to_schema: u32,
        cx: &mut ColdCx<'_>,
    ) -> Result<(), String>;
}

impl<F> SaveUpgradeHook for F
where
    F: Fn(u32, u32, &mut ColdCx<'_>) -> Result<(), String> + Send + Sync,
{
    fn on_save_upgrade(
        &self,
        from_schema: u32,
        to_schema: u32,
        cx: &mut ColdCx<'_>,
    ) -> Result<(), String> {
        self(from_schema, to_schema, cx)
    }
}
