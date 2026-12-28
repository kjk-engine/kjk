//! Shared cold-hook context (`ColdCx`), unified KV value types, atomic
//! savepoint undo log, deferred event records, and save-upgrade traits (PR 4.3).
//!
//! Lives in `sim_core` (zero external dependencies beyond `mod_abi`) so `sim`,
//! `wasm_host` (PR 4.5), and `script_host` (PR 4.6) share the exact same
//! rollback-safe state mutation contract.

use crate::SimId;
use crate::campaign::{Campaign, MOST_REQUESTS_OF_MOD, ModRequest, Request};
use crate::craft::{CraftRequest, MOST_NEW_CRAFTS, MOST_NEW_OBJECTS};
use crate::faction::Factions;
use crate::hooks::PendingModNotice;
use crate::tables::{Table, TableError, Tables};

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

impl DeferredModEvent {
    /// The permanent numbers of the actors, for a log that is read much later.
    pub fn permanent_ids(&self) -> [Option<crate::UniverseId>; 2] {
        self.actors.map(|actor| actor.map(crate::UniverseId::of))
    }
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
    /// The campaign table number `nth` as it was before the call changed it.
    Table {
        nth: usize,
        previous: Table,
    },
    /// The call asked the host for a change (`Request`).
    Requested,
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

    /// The campaign tables, where the context has them.
    fn tables(&self) -> Option<&Tables> {
        None
    }

    fn tables_mut(&mut self) -> Option<&mut Tables> {
        None
    }

    /// What the running game says about its campaign, where the context has it.
    fn campaign(&self) -> Option<&dyn Campaign> {
        None
    }

    /// The factions, where the context has them. A condition of a conversation sees them and
    /// nothing else of the campaign.
    fn factions(&self) -> Option<&dyn Factions> {
        self.campaign()?.factions()
    }

    /// Keeps a request until the hooks of the tick are done.
    fn push_request(&mut self, _request: ModRequest) -> Result<(), String> {
        Err("this hook cannot change the campaign".to_string())
    }

    fn pop_request(&mut self) {}

    /// Whether the players pause the game, so that no change of the campaign can happen.
    fn is_paused(&self) -> bool {
        false
    }

    /// How many requests of the mod wait in this tick.
    fn requests_of(&self, _mod_index: u32) -> usize {
        0
    }

    /// How many of them create a vehicle.
    fn new_crafts_of(&self, _mod_index: u32) -> usize {
        0
    }

    /// How many of them create an object in space.
    fn new_objects_of(&self, _mod_index: u32) -> usize {
        0
    }
}

/// The moment in which a cold hook runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Moment {
    /// The time of the simulation in milliseconds.
    pub now_ms: u64,
    /// The time of the campaign in milliseconds. It is the time of the simulation and all time
    /// that the campaign skipped.
    pub campaign_ms: u64,
    pub tick: u64,
    /// The cell whose events the hook receives.
    pub cell: crate::CellId,
}

impl Default for Moment {
    fn default() -> Self {
        Self {
            now_ms: 0,
            campaign_ms: 0,
            tick: 0,
            cell: crate::CellId::ROOT,
        }
    }
}

/// What a [`ColdCx`] has to remember between two parts of one call (see [`ColdCx::pause`]).
#[derive(Debug, Default)]
pub struct PausedCx {
    undo: Vec<ColdUndoEntry>,
    event_seq: u32,
    changed_tables: Vec<usize>,
    fuel: u64,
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
    moment: Moment,
    backend: &'a mut dyn ColdCxBackend,
    undo: Vec<ColdUndoEntry>,
    /// The tables that the call changed. The undo list has each of them once.
    changed_tables: Vec<usize>,
    /// What the call cost so far.
    fuel: u64,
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
            moment: Moment::default(),
            backend,
            undo: Vec::new(),
            changed_tables: Vec::new(),
            fuel: 0,
            committed: false,
        }
    }

    /// The same context in the moment `moment`. The events that the hook sends carry its
    /// tick and its cell.
    #[must_use]
    pub fn at(mut self, moment: Moment) -> Self {
        self.moment = moment;
        self
    }

    /// The context goes on after an earlier part of the same call. `commit` and `rollback`
    /// then count for both parts.
    #[must_use]
    pub fn resume(mut self, earlier: PausedCx) -> Self {
        self.undo = earlier.undo;
        self.event_seq = earlier.event_seq;
        self.changed_tables = earlier.changed_tables;
        self.fuel = earlier.fuel;
        self
    }

    /// Ends this part of the call. The changes stay until the call is over, and
    /// [`Self::resume`] can still undo them.
    pub fn pause(mut self) -> PausedCx {
        self.committed = true;
        PausedCx {
            undo: std::mem::take(&mut self.undo),
            event_seq: self.event_seq,
            changed_tables: std::mem::take(&mut self.changed_tables),
            fuel: self.fuel,
        }
    }

    /// Whoever runs the code of a mod says here what it cost, also when the call failed. The
    /// number has to be the same on every computer.
    pub fn use_fuel(&mut self, units: u64) {
        self.fuel = self.fuel.saturating_add(units);
    }

    /// What the code that ran in this context cost. It is 0 for a hook in native code.
    pub fn fuel_used(&self) -> u64 {
        self.fuel
    }

    /// The moment in which the hook runs.
    pub fn moment(&self) -> Moment {
        self.moment
    }

    /// A context for the mod `mod_id` that can only read. A service of that mod runs in it
    /// while this hook waits for the answer.
    pub fn reader(&mut self, mod_id: &str, mod_index: u32) -> ColdCx<'_> {
        ColdCx::new(mod_id, mod_index, 0, true, &mut *self.backend).at(self.moment)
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
            tick: self.moment.tick,
            cell: self.moment.cell,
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
        if self.read_only {
            return Err("event emission forbidden in read-only context".to_string());
        }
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

    /// The mod's campaign table with this number (`mod_abi::interop::method` of its name).
    pub fn table(&self, number: u32) -> Result<&Table, TableError> {
        let tables = self.backend.tables().ok_or(TableError::Unknown)?;
        let nth = tables.find(&self.mod_id, number);
        nth.and_then(|nth| tables.table(nth))
            .ok_or(TableError::Unknown)
    }

    /// The place of a table that the call is about to change. Keeps the table as it was, once
    /// for each call.
    fn table_to_change(&mut self, number: u32) -> Result<usize, TableError> {
        if self.read_only {
            return Err(TableError::ReadOnly);
        }
        let tables = self.backend.tables().ok_or(TableError::Unknown)?;
        let nth = tables
            .find(&self.mod_id, number)
            .ok_or(TableError::Unknown)?;
        if !self.changed_tables.contains(&nth) {
            let previous = tables.table(nth).ok_or(TableError::Unknown)?.clone();
            self.changed_tables.push(nth);
            self.undo.push(ColdUndoEntry::Table { nth, previous });
        }
        Ok(nth)
    }

    /// Writes a row of one of the mod's tables.
    pub fn table_set(&mut self, number: u32, key: &[u8], value: &[u8]) -> Result<(), TableError> {
        let nth = self.table_to_change(number)?;
        let tables = self.backend.tables_mut().ok_or(TableError::Unknown)?;
        tables.set(nth, key, value)
    }

    /// Removes a row of one of the mod's tables. Whether it was there.
    pub fn table_remove(&mut self, number: u32, key: &[u8]) -> Result<bool, TableError> {
        let nth = self.table_to_change(number)?;
        let tables = self.backend.tables_mut().ok_or(TableError::Unknown)?;
        tables.remove(nth, key)
    }

    /// What the running game says about its campaign.
    pub fn campaign(&self) -> Result<&dyn Campaign, String> {
        let campaign = self.backend.campaign();
        campaign.ok_or_else(|| "this hook cannot read the campaign".to_string())
    }

    /// The factions, who is in them, and who fights whom.
    pub fn factions(&self) -> Result<&dyn Factions, String> {
        let factions = self.backend.factions();
        factions.ok_or_else(|| "this hook cannot read the factions".to_string())
    }

    /// Asks the host for a change of the campaign. The host carries it out after the hooks of
    /// the tick, or refuses it. A call that fails asks for nothing.
    pub fn request(&mut self, request: Request) -> Result<(), String> {
        if self.read_only {
            return Err("a context that can only read cannot ask for a change".to_string());
        }
        if self.is_paused() {
            return Err("nothing can change while the game is paused".to_string());
        }
        if self.backend.requests_of(self.mod_index) >= MOST_REQUESTS_OF_MOD {
            return Err(format!(
                "the mod asked for more than {MOST_REQUESTS_OF_MOD} changes in one tick"
            ));
        }
        if let Request::Craft(request) = &request {
            request.check()?;
        }
        if matches!(request, Request::Craft(CraftRequest::Create(_)))
            && self.backend.new_crafts_of(self.mod_index) >= MOST_NEW_CRAFTS
        {
            return Err(format!(
                "the mod asked for more than {MOST_NEW_CRAFTS} new vehicles in one tick"
            ));
        }
        if matches!(request, Request::Craft(CraftRequest::CreateObject(_)))
            && self.backend.new_objects_of(self.mod_index) >= MOST_NEW_OBJECTS
        {
            return Err(format!(
                "the mod asked for more than {MOST_NEW_OBJECTS} new objects in one tick"
            ));
        }
        self.backend.push_request(ModRequest {
            mod_index: self.mod_index,
            cell: self.moment.cell,
            request,
        })?;
        self.undo.push(ColdUndoEntry::Requested);
        Ok(())
    }

    /// Whether the players pause the game. [`Self::request`] refuses every change then.
    pub fn is_paused(&self) -> bool {
        self.backend.is_paused()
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
                ColdUndoEntry::Table { nth, previous } => {
                    if let Some(tables) = self.backend.tables_mut() {
                        tables.restore(nth, previous);
                    }
                }
                ColdUndoEntry::Requested => self.backend.pop_request(),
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

/// Answers conditions of conversations in the place of the scripts that the conversations
/// name. It can only read.
pub trait ConditionHook: Send + Sync {
    /// Whether the condition `name` holds. `name` has lower case letters. The first of `people`
    /// is the owner of the conversation, and the second is the character who talks with it.
    fn holds(&self, name: &str, people: [SimId; 2], cx: &mut ColdCx<'_>) -> Result<bool, String>;
}

/// The mod that answers a condition of a conversation.
#[derive(Clone)]
pub struct Condition {
    pub mod_index: u32,
    pub mod_id: String,
    pub hook: std::sync::Arc<dyn ConditionHook>,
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
