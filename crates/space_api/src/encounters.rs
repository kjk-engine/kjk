//! What a player finds at a point of interest.
//!
//! When a player comes to such a place, the engine asks an [`EncounterProvider`] which ships
//! are there. They can be in the middle of a fight, damaged or out of action. The engine puts
//! them into the cell of the player. It keeps what happened to them, so a player who comes
//! back finds the same ships again.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;

use sim_core::InternId;
use sim_world::engine::{EngineBuilder, EngineError};
use vehicle_api::VehicleCatalog;
use vehicle_api::records::EncounterGroup;

use crate::catalog::{PoiDef, UniverseCatalog};

/// What a provider knows of a place that a player comes to.
#[derive(Clone, Copy)]
pub struct Visit<'a> {
    pub catalog: &'a UniverseCatalog,
    pub vehicles: &'a VehicleCatalog,
    pub poi: &'a PoiDef,
    pub galaxy_ms: u64,
    /// How often the engine has asked for this place before.
    pub times: u32,
    /// A number for random choices. It is another one for each place and each visit, and the
    /// same in a replay.
    pub seed: u64,
}

/// Decides which ships are at the points of interest. Only one crate can put another provider
/// in the place of [`RecordedEncounters`].
pub trait EncounterProvider: Send + Sync {
    /// The groups of ships, by their names. Nothing means that nobody is there. The engine
    /// asks once when the first player comes, and again when the place has had no visitor for
    /// the time in its record (`again_h`).
    ///
    /// The engine leaves out ships and pilots that have no record, and groups with wrong
    /// numbers ([`vehicle_api::check_groups`]) altogether.
    fn create(&self, visit: &Visit<'_>) -> Option<BTreeMap<String, EncounterGroup>>;
}

/// The ships of the fight that the record of the place names.
#[derive(Debug, Clone, Copy, Default)]
pub struct RecordedEncounters;

impl EncounterProvider for RecordedEncounters {
    fn create(&self, visit: &Visit<'_>) -> Option<BTreeMap<String, EncounterGroup>> {
        let fight = InternId::of(visit.poi.record.encounter.as_ref()?);
        Some(visit.vehicles.encounter(fight)?.record.groups.clone())
    }
}

/// The provider of an engine, if a crate has one.
#[derive(Clone, Default)]
pub struct OwnEncounters(pub(crate) Option<Arc<dyn EncounterProvider>>);

/// The provider that the star systems of a game use. Without one it is
/// [`RecordedEncounters`].
#[derive(Clone, Default)]
pub(crate) struct Provider(Option<Arc<dyn EncounterProvider>>);

impl Provider {
    pub fn get(&self) -> &dyn EncounterProvider {
        self.0.as_deref().unwrap_or(&RecordedEncounters)
    }
}

impl From<&OwnEncounters> for Provider {
    fn from(own: &OwnEncounters) -> Self {
        Self(own.0.clone())
    }
}

impl fmt::Debug for Provider {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Provider")
    }
}

impl PartialEq for Provider {
    fn eq(&self, other: &Self) -> bool {
        match (&self.0, &other.0) {
            (Some(own), Some(other)) => Arc::ptr_eq(own, other),
            (own, other) => own.is_none() && other.is_none(),
        }
    }
}

/// Puts another provider into an engine.
pub trait EncounterEngine {
    fn encounter_provider(
        &mut self,
        provider: impl EncounterProvider + 'static,
    ) -> Result<(), EngineError>;
}

impl EncounterEngine for EngineBuilder {
    fn encounter_provider(
        &mut self,
        provider: impl EncounterProvider + 'static,
    ) -> Result<(), EngineError> {
        let own = self.registry::<OwnEncounters>();
        if own.0.is_some() {
            return Err(EngineError::Twice {
                what: "encounter provider",
                id: String::new(),
            });
        }
        own.0 = Some(Arc::new(provider));
        Ok(())
    }
}
