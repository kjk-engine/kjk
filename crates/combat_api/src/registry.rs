//! Immutable metadata registry of combat modes available to a level.

use std::fmt;
use std::sync::Arc;

use sim_core::hooks::HookKey;

use crate::ModeDescription;

/// One combat mode registered under a deterministic [`HookKey`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RegisteredMode {
    key: HookKey,
    description: ModeDescription,
}

impl RegisteredMode {
    /// The ordering key that places this mode alongside other hooks and modes.
    #[inline]
    pub const fn key(&self) -> HookKey {
        self.key
    }

    /// The mode's index in the level's mode table.
    #[inline]
    pub const fn mod_index(&self) -> u32 {
        self.key.mod_index
    }

    /// The mode's index as `u16`, if it fits.
    #[inline]
    pub fn mod_index_u16(&self) -> Option<u16> {
        u16::try_from(self.key.mod_index).ok()
    }

    /// Static identity and capability metadata for this mode.
    #[inline]
    pub fn description(&self) -> &ModeDescription {
        &self.description
    }
}

/// Immutable, [`HookKey`]-ordered list of combat mode descriptions available
/// to a level.
#[derive(Clone, Default)]
pub struct CombatModeRegistry {
    entries: Arc<[RegisteredMode]>,
    extra_versions: Arc<[(String, String)]>,
}

impl CombatModeRegistry {
    /// An empty registry containing no combat modes.
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns a builder for constructing a frozen registry.
    pub fn builder() -> CombatModeRegistryBuilder {
        CombatModeRegistryBuilder::default()
    }

    /// Whether no combat modes are registered (`self.len() == 0`).
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Whether neither combat mode entries nor recorded built-in package
    /// versions are present.
    #[inline]
    fn is_blank(&self) -> bool {
        self.entries.is_empty() && self.extra_versions.is_empty()
    }

    /// How many combat modes are registered.
    #[inline]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// All registered modes in ascending [`HookKey`] order.
    #[inline]
    pub fn entries(&self) -> &[RegisteredMode] {
        &self.entries
    }

    /// Returns the registered mode with `mod_index`, if any.
    pub fn by_mod_index(&self, mod_index: u32) -> Option<&RegisteredMode> {
        self.entries
            .iter()
            .find(|entry| entry.key.mod_index == mod_index)
    }

    /// Returns the registered mode whose description matches `id`, if any.
    pub fn by_id(&self, id: &str) -> Option<&RegisteredMode> {
        self.entries.iter().find(|entry| entry.description.id == id)
    }

    /// Returns `(id, version)` pairs for all registered built-in modes and
    /// built-in combat packages in deterministic order.
    pub fn mode_versions(&self) -> Vec<(String, String)> {
        let mut versions: Vec<(String, String)> = self
            .extra_versions
            .iter()
            .cloned()
            .chain(
                self.entries
                    .iter()
                    .filter(|entry| entry.mod_index_u16().is_some_and(crate::is_builtin_index))
                    .map(|entry| {
                        (
                            entry.description.id.clone(),
                            entry.description.version.clone(),
                        )
                    }),
            )
            .collect();
        versions.sort();
        versions.dedup();
        versions
    }

    /// Whether `self` and `other` share the same registered list, or are both
    /// empty.
    #[inline]
    pub fn same_as(&self, other: &Self) -> bool {
        let same_entries = (self.entries.is_empty() && other.entries.is_empty())
            || Arc::ptr_eq(&self.entries, &other.entries);
        let same_extra = (self.extra_versions.is_empty() && other.extra_versions.is_empty())
            || Arc::ptr_eq(&self.extra_versions, &other.extra_versions)
            || *self.extra_versions == *other.extra_versions;
        same_entries && same_extra
    }

    /// Returns whether any registered mode uses the built-in index range or
    /// any built-in combat package version is recorded.
    #[inline]
    pub fn has_builtin_modes(&self) -> bool {
        self.has_versions()
    }

    /// Returns whether `mode_versions()` is non-empty (at least one built-in
    /// mode or recorded built-in combat package version).
    #[inline]
    pub fn has_versions(&self) -> bool {
        !self.extra_versions.is_empty()
            || self
                .entries
                .iter()
                .any(|entry| entry.mod_index_u16().is_some_and(crate::is_builtin_index))
    }

    /// Returns a registry with only the built-in modes and built-in package
    /// versions from `self`.
    pub fn builtin_only(&self) -> Self {
        let mut builder = Self::builder();
        for (id, version) in self.extra_versions.iter() {
            builder.record_builtin_version(id.clone(), version.clone());
        }
        for entry in self.entries.iter() {
            if entry.mod_index_u16().is_some_and(crate::is_builtin_index) {
                let _ = builder.register_entry(entry.clone());
            }
        }
        builder.build()
    }

    /// Returns a registry with every mode in `self` whose `mod_index` is not
    /// present in `other`.
    pub fn without_entries_from(&self, other: &Self) -> Self {
        if self.is_blank() || other.is_blank() {
            return self.clone();
        }
        let mut builder = Self::builder();
        for (id, version) in self.extra_versions.iter() {
            if !other
                .extra_versions
                .iter()
                .any(|(other_id, other_version)| other_id == id && other_version == version)
            {
                builder.record_builtin_version(id.clone(), version.clone());
            }
        }
        for entry in self.entries.iter() {
            if other.by_mod_index(entry.mod_index()).is_none() {
                let _ = builder.register_entry(entry.clone());
            }
        }
        builder.build()
    }

    /// Returns a registry containing every mode in `self` plus any mode in `other`
    /// whose [`HookKey`] is not already present.
    pub fn merged_with(&self, other: &Self) -> Self {
        if other.is_blank() {
            return self.clone();
        }
        if self.is_blank() {
            return other.clone();
        }
        let mut builder = Self::builder();
        for (id, version) in self
            .extra_versions
            .iter()
            .chain(other.extra_versions.iter())
        {
            builder.record_builtin_version(id.clone(), version.clone());
        }
        for entry in self.entries.iter().chain(other.entries.iter()) {
            let _ = builder.register_entry(entry.clone());
        }
        builder.build()
    }
}

impl fmt::Debug for CombatModeRegistry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CombatModeRegistry")
            .field("entries", &self.entries)
            .field("extra_versions", &self.extra_versions)
            .finish()
    }
}

/// Builder for an immutable [`CombatModeRegistry`].
#[derive(Default)]
pub struct CombatModeRegistryBuilder {
    entries: Vec<RegisteredMode>,
    extra_versions: Vec<(String, String)>,
}

impl CombatModeRegistryBuilder {
    /// Records a built-in combat package `(id, version)` pair for handshake
    /// and replay compatibility checks without adding a mode entry.
    pub fn record_builtin_version(
        &mut self,
        id: impl Into<String>,
        version: impl Into<String>,
    ) -> &mut Self {
        let pair = (id.into(), version.into());
        if !self.extra_versions.contains(&pair) {
            self.extra_versions.push(pair);
        }
        self
    }

    /// Registers a combat mode description at `key`.
    ///
    /// Refuses a duplicate `key` and returns it as `Err(key)`.
    pub fn register(
        &mut self,
        key: HookKey,
        description: ModeDescription,
    ) -> Result<&mut Self, HookKey> {
        let entry = RegisteredMode { key, description };
        self.register_entry(entry)
    }

    /// Registers a built-in combat mode description at its reserved `mod_index`
    /// (`0xFF00..=0xFFFE`).
    ///
    /// Panics if `mod_index` is outside the reserved built-in range.
    pub fn register_builtin(
        &mut self,
        mod_index: u16,
        description: ModeDescription,
    ) -> Result<&mut Self, HookKey> {
        assert!(
            crate::is_builtin_index(mod_index),
            "built-in combat mode index {mod_index:#06x} must lie in {:#06x}..={:#06x}",
            crate::BUILTIN_INDEX_BASE,
            crate::BUILTIN_INDEX_MAX
        );
        self.register(
            HookKey {
                priority: 0,
                mod_index: u32::from(mod_index),
                entry: 0,
            },
            description,
        )
    }

    /// Registers an existing [`RegisteredMode`], refusing a duplicate
    /// [`HookKey`].
    pub fn register_entry(&mut self, entry: RegisteredMode) -> Result<&mut Self, HookKey> {
        match self
            .entries
            .binary_search_by(|existing| existing.key.cmp(&entry.key))
        {
            Ok(_) => Err(entry.key),
            Err(at) => {
                self.entries.insert(at, entry);
                Ok(self)
            }
        }
    }

    /// Freezes the registered modes into an immutable [`CombatModeRegistry`].
    pub fn build(mut self) -> CombatModeRegistry {
        self.extra_versions.sort();
        self.extra_versions.dedup();
        CombatModeRegistry {
            entries: self.entries.into(),
            extra_versions: self.extra_versions.into(),
        }
    }
}
