//! Star systems that a program makes up from a number.
//!
//! A generator writes the records of one sector of a galaxy at a time. The
//! records have the same form as those of a mod, so hand-made systems and
//! generated ones can be mixed.
//!
//! A generator that gets better makes other systems from the same number. An old
//! save would then find itself in another galaxy. A generator therefore has a
//! version, a save names it, and [`GeneratorRegistry`] keeps every version that
//! kjk was released with.

use std::collections::BTreeMap;
use std::sync::Arc;

use record_types::Value;
use sim_world::engine::{EngineBuilder, EngineError};

/// A light year in kilometres.
pub const LIGHT_YEAR_KM: i64 = 9_460_730_472_581;

/// How long, wide and high a sector is, in kilometres: 100 light years.
pub const SECTOR_KM: i64 = 100 * LIGHT_YEAR_KM;

/// The sector of the place `galaxy_km`.
pub fn sector_of(galaxy_km: [i64; 3]) -> [i32; 3] {
    // An `i64` of kilometres is less than 10,000 sectors from the middle.
    galaxy_km.map(|km| km.div_euclid(SECTOR_KM) as i32)
}

/// A record that a generator wrote.
#[derive(Debug, Clone, PartialEq)]
pub struct GeneratedRecord {
    /// Such as `kjk.space:system/frontier_12_-3_0_4`.
    pub id: String,
    /// The fields.
    pub fields: Value,
}

/// Fills a galaxy with star systems.
pub trait SystemGenerator: Send + Sync {
    /// A permanent name, such as `kjk.space:frontier`.
    fn id(&self) -> &'static str;

    /// It goes up whenever the generator writes anything else from the same
    /// seed. The old version stays in the registry beside the new one.
    fn version(&self) -> u32;

    /// The records of one sector. They depend on nothing but `galaxy`, which is
    /// the id of the galaxy's record, `seed` and `sector`. Every system that the
    /// generator writes is inside of the sector.
    fn sector(&self, galaxy: &str, seed: u32, sector: [i32; 3]) -> Vec<GeneratedRecord>;
}

/// Every version of every generator of an engine.
#[derive(Clone, Default)]
pub struct GeneratorRegistry(BTreeMap<(&'static str, u32), Arc<dyn SystemGenerator>>);

impl GeneratorRegistry {
    /// The generator that a galaxy or a save names.
    pub fn get(&self, id: &str, version: u32) -> Option<&Arc<dyn SystemGenerator>> {
        (self.0.iter())
            .find(|((own, of), _)| *own == id && *of == version)
            .map(|(_, generator)| generator)
    }

    /// The versions of the generator `id`, from the oldest to the newest.
    pub fn versions(&self, id: &str) -> Vec<u32> {
        (self.0.keys())
            .filter(|(own, _)| *own == id)
            .map(|(_, version)| *version)
            .collect()
    }

    /// The id and the version of every generator.
    pub fn iter(&self) -> impl Iterator<Item = (&'static str, u32)> {
        self.0.keys().copied()
    }
}

/// Adds generators to an engine.
pub trait SpaceEngine {
    /// Adds a version of a generator. Versions that kjk was released with stay
    /// in the engine for good.
    fn system_generator(
        &mut self,
        generator: impl SystemGenerator + 'static,
    ) -> Result<(), EngineError>;
}

impl SpaceEngine for EngineBuilder {
    fn system_generator(
        &mut self,
        generator: impl SystemGenerator + 'static,
    ) -> Result<(), EngineError> {
        let key = (generator.id(), generator.version());
        let registry = self.registry::<GeneratorRegistry>();
        if registry.0.contains_key(&key) {
            return Err(EngineError::Twice {
                what: "generator of star systems",
                id: format!("{} {}", key.0, key.1),
            });
        }
        registry.0.insert(key, Arc::new(generator));
        Ok(())
    }
}
