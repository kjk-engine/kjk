//! Shared per-world simulation resources for mode settings, combat log and
//! feedback buffers, pause attribution, weapon-set fallbacks, and step flags.

use std::collections::BTreeMap;

use bevy_ecs::prelude::Resource;
use sim_core::hooks::{
    ModCombatExchangeEntry, ModCombatLogEntry, ModFloatingFeedbackEntry, ModSettingDefault,
    SimSettingValue,
};

use crate::combat::damage::Taken;

/// Maximum buffered combat log, feedback, and exchange entries retained per world.
pub const MAX_BUFFERED_MOD_RECORDS: usize = 512;

/// Appends `item` to `buf`, dropping the oldest element when `buf.len() >= cap`.
#[inline]
pub fn push_capped<T>(buf: &mut Vec<T>, item: T, cap: usize) {
    if buf.len() >= cap {
        buf.remove(0);
    }
    buf.push(item);
}

/// Appends one combat exchange record to `buf` within [`MAX_BUFFERED_MOD_RECORDS`].
#[inline]
pub fn push_capped_exchange(buf: &mut Vec<ModCombatExchangeEntry>, entry: ModCombatExchangeEntry) {
    push_capped(buf, entry, MAX_BUFFERED_MOD_RECORDS);
}

/// Snapshot representation of a mod-requested tactical pause.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModPause {
    pub owner_mod: u32,
    pub reason_tag: u16,
}

/// Tracks the most recent mode-requested tactical pause.
#[derive(Resource, Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ModPauseState {
    pub owner_mod: Option<u32>,
    pub reason_tag: Option<u16>,
}

impl ModPauseState {
    pub fn from_snapshot(snap: Option<ModPause>) -> Self {
        match snap {
            Some(p) => Self {
                owner_mod: Some(p.owner_mod),
                reason_tag: Some(p.reason_tag),
            },
            None => Self::default(),
        }
    }

    pub fn to_snapshot(self) -> Option<ModPause> {
        Some(ModPause {
            owner_mod: self.owner_mod?,
            reason_tag: self.reason_tag?,
        })
    }
}

/// Active weapon set index per actor in levels without script inventory.
#[derive(Resource, Debug, Clone, Default)]
pub struct ModWeaponSets(pub BTreeMap<u32, u8>);

/// Runtime typed settings table for all mounted modes and mods.
#[derive(Resource, Debug, Clone, Default, PartialEq, Eq)]
pub struct ModSettings {
    values: BTreeMap<u32, BTreeMap<String, SimSettingValue>>,
    mod_ids: BTreeMap<String, u32>,
}

impl ModSettings {
    /// Builds a settings table populated from `defaults`.
    pub fn from_defaults(defaults: &[ModSettingDefault]) -> Self {
        let mut settings = Self::default();
        settings.apply_defaults(defaults);
        settings
    }

    /// Populates missing keys from `defaults` without overwriting existing values.
    pub fn apply_defaults(&mut self, defaults: &[ModSettingDefault]) {
        for spec in defaults {
            self.mod_ids.insert(spec.mod_id.clone(), spec.mod_index);
            self.values
                .entry(spec.mod_index)
                .or_default()
                .entry(spec.key.clone())
                .or_insert_with(|| spec.default.clone());
        }
    }

    /// Records `mod_id -> mod_index` mappings from `mod_ids`.
    pub fn register_mod_ids(&mut self, mod_ids: &BTreeMap<u32, String>) {
        for (&idx, id) in mod_ids {
            self.mod_ids.insert(id.clone(), idx);
        }
    }

    /// Reads the typed value for `(mod_index, key)` without allocating.
    #[inline]
    pub fn get(&self, mod_index: u32, key: &str) -> Option<&SimSettingValue> {
        self.values.get(&mod_index)?.get(key)
    }

    /// Sets a typed setting value for `(mod_index, key)`.
    pub fn set(&mut self, mod_index: u32, key: impl Into<String>, value: SimSettingValue) {
        self.values
            .entry(mod_index)
            .or_default()
            .insert(key.into(), value);
    }

    /// Reads a setting value by `(mod_id, key)`.
    #[inline]
    pub fn get_by_mod_id(&self, mod_id: &str, key: &str) -> Option<&SimSettingValue> {
        let &mod_index = self.mod_ids.get(mod_id)?;
        self.get(mod_index, key)
    }

    /// Sets a setting value by `(mod_id, key)`. Returns `false` when `mod_id` is unknown.
    pub fn set_by_mod_id(&mut self, mod_id: &str, key: &str, value: SimSettingValue) -> bool {
        let Some(&mod_index) = self.mod_ids.get(mod_id) else {
            return false;
        };
        self.set(mod_index, key, value);
        true
    }

    /// All stored `(mod_index, key) -> value` entries in deterministic order.
    pub fn entries(&self) -> impl Iterator<Item = ((u32, &str), &SimSettingValue)> {
        self.values.iter().flat_map(|(&mod_index, table)| {
            table
                .iter()
                .map(move |(key, value)| ((mod_index, key.as_str()), value))
        })
    }

    /// Returns the registered `mod_id` string for `mod_index`, if known.
    #[inline]
    pub fn mod_id_for(&self, mod_index: u32) -> Option<&str> {
        self.mod_ids
            .iter()
            .find_map(|(id, &idx)| (idx == mod_index).then_some(id.as_str()))
    }
}

/// Buffered structured combat log entries emitted by modes and mods.
#[derive(Resource, Debug, Clone, Default)]
pub struct ModCombatLogBuffer(pub Vec<ModCombatLogEntry>);

/// Buffered structured floating feedback entries emitted by modes and mods.
#[derive(Resource, Debug, Clone, Default)]
pub struct ModFloatingFeedbackBuffer(pub Vec<ModFloatingFeedbackEntry>);

/// Buffered combat choreography exchange entries emitted by modes and mods.
#[derive(Resource, Debug, Clone, Default)]
pub struct ModCombatExchangeBuffer(pub Vec<ModCombatExchangeEntry>);

/// Number of occupied player seats in the world.
#[derive(Resource, Default, Debug, Clone, Copy, PartialEq, Eq)]
pub struct SeatsHeld(pub u8);

/// Whether the party is currently in combat.
#[derive(Resource, Default, Debug, Clone, Copy, PartialEq, Eq)]
pub struct InCombat(pub bool);

/// Per-side damage scaling percentages configured for the session.
#[derive(Resource, Default, Debug, Clone, Copy, PartialEq, Eq)]
pub struct DamageTaken(pub Taken);

/// One floating strref feedback entry displayed over an entity.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Feedback {
    pub over: u32,
    pub strref: u32,
    pub at_ms: u64,
}

impl Feedback {
    /// Duration in milliseconds that KOTOR displays floating feedback.
    pub const SHOWN_MS: u64 = rules::engine::shown::FEEDBACK_MS;
}

/// Floating feedback entries emitted by extracted combat systems this tick and
/// appended to `Progressed::feedback` by `sim`.
#[derive(Resource, Default, Debug, Clone, PartialEq, Eq)]
pub struct PendingFeedback(pub Vec<Feedback>);

/// Monotonic effect identifier counter mirrored with `scripts.state.next_effect`.
#[derive(Resource, Default, Debug, Clone, Copy, PartialEq, Eq)]
pub struct NextEffectId(pub u32);
