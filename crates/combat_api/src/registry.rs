//! Immutable registry of native combat modes carried on a level.

use std::fmt;
use std::sync::Arc;

use sim_core::hooks::HookKey;

use crate::{CombatMode, ModeDescription};

type ModeFactory = Arc<dyn Fn(&rules::RuleBook) -> Box<dyn CombatMode> + Send + Sync>;

/// One native combat mode registered under a deterministic [`HookKey`].
#[derive(Clone)]
pub struct RegisteredMode {
    key: HookKey,
    description: ModeDescription,
    factory: ModeFactory,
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

    /// Creates a fresh per-world instance of this mode using default rules.
    pub fn instantiate(&self) -> Box<dyn CombatMode> {
        self.instantiate_with_rules(&rules::DEFAULTS)
    }

    /// Creates a fresh per-world instance of this mode configured from `book`.
    pub fn instantiate_with_rules(&self, book: &rules::RuleBook) -> Box<dyn CombatMode> {
        (self.factory)(book)
    }
}

impl fmt::Debug for RegisteredMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RegisteredMode")
            .field("key", &self.key)
            .field("description", &self.description)
            .finish()
    }
}

/// Immutable, [`HookKey`]-ordered list of native combat modes available to a
/// level.
///
/// Cloning a registry clones one reference-counted slice pointer. Each
/// simulation world calls [`Self::instantiate`] to create its own per-world
/// instances.
#[derive(Clone, Default)]
pub struct CombatModeRegistry {
    entries: Arc<[RegisteredMode]>,
    extra_versions: Arc<[(String, String)]>,
}

impl CombatModeRegistry {
    /// An empty registry containing no native combat modes.
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns a builder for constructing a frozen registry.
    pub fn builder() -> CombatModeRegistryBuilder {
        CombatModeRegistryBuilder::default()
    }

    /// Whether no native combat modes or built-in combat packages are registered.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty() && self.extra_versions.is_empty()
    }

    /// How many native combat modes are registered.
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

    /// Creates a fresh per-world set of combat mode instances in ascending
    /// [`HookKey`] order using default rules.
    pub fn instantiate(&self) -> Vec<(HookKey, Box<dyn CombatMode>)> {
        self.instantiate_with_rules(&rules::DEFAULTS)
    }

    /// Creates a fresh per-world set of combat mode instances in ascending
    /// [`HookKey`] order configured from `book`.
    pub fn instantiate_with_rules(
        &self,
        book: &rules::RuleBook,
    ) -> Vec<(HookKey, Box<dyn CombatMode>)> {
        self.entries
            .iter()
            .map(|entry| (entry.key, entry.instantiate_with_rules(book)))
            .collect()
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
        if self.is_empty() || other.is_empty() {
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
        if other.is_empty() {
            return self.clone();
        }
        if self.is_empty() {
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
        f.debug_list().entries(self.entries.iter()).finish()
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
    /// and replay compatibility checks without adding a `CombatMode` entry.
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
    /// Registers a native combat mode factory at `key`.
    ///
    /// Calls `factory` once to capture its [`ModeDescription`]. Refuses a
    /// duplicate `key` and returns it as `Err(key)`.
    pub fn register<F>(&mut self, key: HookKey, factory: F) -> Result<&mut Self, HookKey>
    where
        F: Fn() -> Box<dyn CombatMode> + Send + Sync + 'static,
    {
        self.register_with_rules(key, move |_| factory())
    }

    /// Registers a native combat mode factory at `key` that reads each world's
    /// [`rules::RuleBook`] when instantiated.
    ///
    /// Calls `factory` once with [`rules::DEFAULTS`] to capture its
    /// [`ModeDescription`]. Refuses a duplicate `key` and returns it as
    /// `Err(key)`.
    pub fn register_with_rules<F>(&mut self, key: HookKey, factory: F) -> Result<&mut Self, HookKey>
    where
        F: Fn(&rules::RuleBook) -> Box<dyn CombatMode> + Send + Sync + 'static,
    {
        let description = factory(&rules::DEFAULTS).description();
        let entry = RegisteredMode {
            key,
            description,
            factory: Arc::new(factory),
        };
        self.register_entry(entry)
    }

    /// Registers a built-in native combat mode at its reserved `mod_index`
    /// (`0xFF00..=0xFFFE`).
    ///
    /// Panics if `mod_index` is outside the reserved built-in range.
    pub fn register_builtin<F>(&mut self, mod_index: u16, factory: F) -> Result<&mut Self, HookKey>
    where
        F: Fn() -> Box<dyn CombatMode> + Send + Sync + 'static,
    {
        self.register_builtin_with_rules(mod_index, move |_| factory())
    }

    /// Registers a built-in native combat mode at its reserved `mod_index`
    /// (`0xFF00..=0xFFFE`) that reads each world's [`rules::RuleBook`] when
    /// instantiated.
    ///
    /// Panics if `mod_index` is outside the reserved built-in range.
    pub fn register_builtin_with_rules<F>(
        &mut self,
        mod_index: u16,
        factory: F,
    ) -> Result<&mut Self, HookKey>
    where
        F: Fn(&rules::RuleBook) -> Box<dyn CombatMode> + Send + Sync + 'static,
    {
        assert!(
            crate::is_builtin_index(mod_index),
            "built-in combat mode index {mod_index:#06x} must lie in {:#06x}..={:#06x}",
            crate::BUILTIN_INDEX_BASE,
            crate::BUILTIN_INDEX_MAX
        );
        self.register_with_rules(
            HookKey {
                priority: 0,
                mod_index: u32::from(mod_index),
                entry: 0,
            },
            factory,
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
