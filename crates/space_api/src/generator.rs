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

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use record_types::{CatalogError, FieldError, Value};
use sim_core::InternId;
use sim_world::engine::{EngineBuilder, EngineError};

use crate::catalog::UniverseCatalog;
use crate::records::GALAXY;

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

/// The generated galaxies of a running game. A save keeps them, so they stay the
/// same when their records or their generators change later.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GeneratedGalaxies {
    /// What made each galaxy, by the id of the galaxy's record.
    pub made_by: BTreeMap<String, MadeBy>,
    /// The sectors that somebody was in, each with the number of its galaxy's
    /// record.
    pub sectors: BTreeSet<(InternId, [i32; 3])>,
}

/// What made a galaxy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MadeBy {
    /// The id of the generator.
    pub generator: String,
    pub version: u32,
    pub seed: u32,
}

impl GeneratedGalaxies {
    /// Keeps what made the galaxies of `universe`. A galaxy that is already known
    /// stays as it is.
    pub fn keep(&mut self, universe: &UniverseCatalog) {
        for (galaxy, generator) in universe.generated_galaxies() {
            if !self.made_by.contains_key(&galaxy.name) {
                let made_by = MadeBy {
                    generator: generator.to_string(),
                    version: galaxy.record.generator_version,
                    seed: galaxy.record.seed,
                };
                self.made_by.insert(galaxy.name.clone(), made_by);
            }
        }
    }
}

/// What the generators add to the records of a game.
#[derive(Debug, Default)]
pub struct Generation {
    /// The records of the galaxies as this game has them. They replace those with
    /// the same ids.
    pub galaxies: BTreeMap<String, Value>,
    /// The records of every sector that somebody was in.
    pub records: Vec<GeneratedRecord>,
    /// The galaxies whose generator is not in the engine.
    pub errors: Vec<CatalogError>,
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

    /// Adds a version of a generator. Two of them cannot be the same version of the same
    /// generator.
    pub fn add(&mut self, generator: Arc<dyn SystemGenerator>) -> Result<(), EngineError> {
        let key = (generator.id(), generator.version());
        if self.0.contains_key(&key) {
            return Err(EngineError::Twice {
                what: "generator of star systems",
                id: format!("{} {}", key.0, key.1),
            });
        }
        self.0.insert(key, generator);
        Ok(())
    }

    /// The versions of the generator `id`, from the oldest to the newest.
    pub fn versions(&self, id: &str) -> Vec<u32> {
        (self.0.keys())
            .filter(|(own, _)| *own == id)
            .map(|(_, version)| *version)
            .collect()
    }

    /// Runs the generators of the galaxies among `records`. `kept` says how the
    /// galaxies of a running game came to be, and it wins over their records. A
    /// galaxy in `kept` that no record has any more is left out.
    pub fn generate<'a>(
        &self,
        records: impl IntoIterator<Item = (&'a str, &'a Value)>,
        kept: &GeneratedGalaxies,
    ) -> Generation {
        let mut out = Generation::default();
        for (name, fields) in records {
            if crate::catalog::kind_of(name) != GALAXY {
                continue;
            }
            let made_by = kept.made_by.get(name);
            let mut fields = fields.clone();
            if let Some(made_by) = made_by {
                fields["generator"] = made_by.generator.as_str().into();
                fields["generator_version"] = made_by.version.into();
                fields["seed"] = made_by.seed.into();
            }
            // A field of a wrong type is reported when the record is read.
            let number = |field: &str, without: u32| match fields.get(field) {
                Some(value) => value.as_u64().and_then(|value| u32::try_from(value).ok()),
                None => Some(without),
            };
            let generator = fields.get("generator").and_then(Value::as_str);
            if let (Some(id), Some(version), Some(seed)) =
                (generator, number("generator_version", 1), number("seed", 0))
            {
                match self.get(id, version) {
                    Some(generator) => {
                        let galaxy = InternId::of(name);
                        for (_, sector) in kept.sectors.iter().filter(|(of, _)| *of == galaxy) {
                            out.records.extend(generator.sector(name, seed, *sector));
                        }
                    }
                    None => out.errors.push(CatalogError {
                        record: name.to_string(),
                        field: self.missing(id, version, made_by.is_some()),
                    }),
                }
            }
            if made_by.is_some() {
                out.galaxies.insert(name.to_string(), fields);
            }
        }
        out
    }

    /// Says that the engine does not have this version of a generator.
    fn missing(&self, id: &str, version: u32, in_save: bool) -> FieldError {
        let who = if in_save {
            "the saved game"
        } else {
            "the galaxy"
        };
        let has: Vec<String> = (self.iter())
            .map(|(id, version)| format!("`{id}` version {version}"))
            .collect();
        let has = if has.is_empty() {
            "This program has no generators".to_string()
        } else {
            format!("This program has {}", has.join(", "))
        };
        FieldError::new(
            "generator",
            format!("{who} needs version {version} of the generator `{id}`. {has}"),
        )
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
        let registry = self.registry::<GeneratorRegistry>();
        registry.add(Arc::new(generator))
    }
}
