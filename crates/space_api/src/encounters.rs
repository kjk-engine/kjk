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
use vehicle_api::records::EncounterGroup;
use vehicle_api::{Chain, Provided, VehicleCatalog};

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

/// The groups of ships at a place, by their names.
pub type Groups = BTreeMap<String, EncounterGroup>;

/// Changes which ships are at the points of interest. Mods can have such changes ([`Chain`]).
///
/// The answer may follow only from the visit, because a replay asks again.
pub trait EncounterChange: Send + Sync {
    /// Changes `groups`, which is what the provider and the mods before this one say. Nothing
    /// means that nobody is there.
    fn change(&self, visit: &Visit<'_>, groups: &mut Option<Groups>);
}

/// The encounters of an engine: its provider, if a crate has one, and the mods that change what
/// it says. Without a provider it is [`RecordedEncounters`].
#[derive(Clone, Default)]
pub struct OwnEncounters {
    provider: Option<Arc<dyn EncounterProvider>>,
    changes: Chain<dyn EncounterChange>,
}

impl OwnEncounters {
    /// Adds a mod that changes which ships are at the points of interest.
    pub fn add_change(&mut self, change: Provided<dyn EncounterChange>) -> Result<(), EngineError> {
        self.changes.add("the encounters", change)
    }

    /// Which ships are at the place that a player comes to. A visit concerns a mod with claims
    /// when it lists the point of interest, its star system or the fight in its record.
    pub fn create(&self, visit: &Visit<'_>) -> Option<Groups> {
        let mut groups = (self.provider.as_deref())
            .unwrap_or(&RecordedEncounters)
            .create(visit);
        self.changes.each(
            (&[*visit], std::slice::from_mut(&mut groups)),
            |visit, claimed| {
                let fight = visit.poi.record.encounter.as_deref();
                let place = visit.catalog.place(visit.poi.id);
                claimed.contains(&visit.poi.id)
                    || fight.is_some_and(|fight| claimed.contains(&InternId::of(fight)))
                    || place.is_some_and(|place| claimed.contains(&place.system))
            },
            |one, visits, groups| {
                for (visit, groups) in visits.iter().zip(groups) {
                    one.does.change(visit, groups);
                }
            },
        );
        groups
    }
}

impl fmt::Debug for OwnEncounters {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("OwnEncounters").field(&self.changes).finish()
    }
}

impl PartialEq for OwnEncounters {
    fn eq(&self, other: &Self) -> bool {
        let is_same = match (&self.provider, &other.provider) {
            (Some(own), Some(other)) => Arc::ptr_eq(own, other),
            (own, other) => own.is_none() && other.is_none(),
        };
        let names =
            |own: &Self| -> Vec<String> { own.changes.iter().map(|one| one.by.clone()).collect() };
        is_same && names(self) == names(other)
    }
}

/// Puts another provider into an engine.
pub trait EncounterEngine {
    fn encounter_provider(
        &mut self,
        provider: impl EncounterProvider + 'static,
    ) -> Result<(), EngineError>;

    /// Changes which ships are at the points of interest.
    fn encounter_change(
        &mut self,
        change: Provided<dyn EncounterChange>,
    ) -> Result<(), EngineError>;
}

impl EncounterEngine for EngineBuilder {
    fn encounter_provider(
        &mut self,
        provider: impl EncounterProvider + 'static,
    ) -> Result<(), EngineError> {
        let own = self.registry::<OwnEncounters>();
        if own.provider.is_some() {
            return Err(EngineError::Twice {
                what: "encounter provider",
                id: String::new(),
            });
        }
        own.provider = Some(Arc::new(provider));
        Ok(())
    }

    fn encounter_change(
        &mut self,
        change: Provided<dyn EncounterChange>,
    ) -> Result<(), EngineError> {
        self.registry::<OwnEncounters>().add_change(change)
    }
}
