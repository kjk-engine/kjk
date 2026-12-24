//! The contract between the engine and space.
//!
//! - [`records`] has the typed form of the records `galaxy`, `system`, `body`,
//!   `station`, `site`, `lane`, `port`, `poi`, `look` and `travel`. `kjk mod check` and
//!   editors read their schemas from it.
//! - [`UniverseCatalog`] has the checked star systems of a game with its mods. The
//!   simulation and the views read it and never the records.
//! - [`Orbit`] and [`Spin`] say where a place is at a moment of the galaxy's time.
//! - [`SystemGenerator`] is what a crate implements to fill a galaxy with star
//!   systems that nobody made by hand. [`GeneratorRegistry`] has every version of
//!   every generator, and [`GeneratedGalaxies`] says which one a running game uses,
//!   so that an old save keeps its own galaxy.
//! - [`TravelRules`] is what a crate implements to decide how ships travel between the
//!   places of a galaxy. A [`TravelDef`] is such rules with the numbers of a record.
//! - [`SpacePlugins`] has the generators and the travel rules of an engine.

mod catalog;
mod generator;
mod orbit;
pub mod records;
mod travel;

use sim_world::engine::Engine;

pub use catalog::{
    BodyDef, GalaxyDef, LaneDef, LookDef, Place, PlaceKind, PoiDef, PortDef, SiteDef, StationDef,
    SystemDef, UniverseCatalog,
};
pub use generator::{
    GeneratedGalaxies, GeneratedRecord, Generation, GeneratorRegistry, LIGHT_YEAR_KM, MadeBy,
    SECTOR_KM, SpaceEngine, SystemGenerator, sector_of,
};
pub use orbit::{Orbit, Spin};
pub use record_types::{CatalogError, FieldError, ShownText};
pub use travel::{
    Arrival, Cruising, DEFAULT_TRAVEL, Departure, JumpPlan, Refusal, Spot, Stage, TravelDef,
    TravelEngine, TravelRegistry, TravelRules,
};

/// What the crates of an engine add to space. The star systems of a game are made with it.
#[derive(Clone, Default)]
pub struct SpacePlugins {
    pub generators: GeneratorRegistry,
    pub travels: TravelRegistry,
}

impl SpacePlugins {
    pub fn of(engine: &Engine) -> Self {
        Self {
            generators: engine.registry().cloned().unwrap_or_default(),
            travels: engine.registry().cloned().unwrap_or_default(),
        }
    }
}
