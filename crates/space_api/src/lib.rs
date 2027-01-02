//! The contract between the engine and space.
//!
//! - [`records`] has the typed form of the records `galaxy`, `system`, `body`,
//!   `station`, `site`, `lane`, `port`, `poi`, `look`, `travel`, `good`, `market`,
//!   `economy` and `traffic`. `kjk mod check` and editors read their schemas from it.
//! - [`UniverseCatalog`] has the checked star systems of a game with its mods. The
//!   simulation and the views read it and never the records.
//! - [`Orbit`] and [`Spin`] say where a place is at a moment of the galaxy's time.
//! - [`SystemGenerator`] is what a crate implements to fill a galaxy with star
//!   systems that nobody made by hand. [`GeneratorRegistry`] has every version of
//!   every generator, and [`GeneratedGalaxies`] says which one a running game uses,
//!   so that an old save keeps its own galaxy. [`UniverseCatalog::charted`] adds the
//!   systems around a ship to the catalogue.
//! - [`TravelRules`] is what a crate implements to decide how ships travel between the
//!   places of a galaxy. A [`TravelDef`] is such rules with the numbers of a record.
//! - [`EconomyModel`] is what a crate implements to make the prices of the markets and to
//!   tell traders where to go. An [`EconomyDef`] is such a model with the numbers of a
//!   record.
//! - [`EncounterProvider`] is what a crate implements to decide which ships a player finds at
//!   a point of interest.
//! - [`Traffic`] has the ships that fly while no player is near, and what the markets have
//!   in stock.
//! - [`SpacePlugins`] has the generators, the travel rules, the economies and the encounter
//!   provider of an engine.

mod atlas;
mod catalog;
mod encounters;
mod generator;
mod market;
mod objects;
mod orbit;
pub mod records;
mod replaced;
mod settle;
mod traffic;
mod travel;
mod trip;

use sim_world::engine::Engine;

pub use catalog::{
    BodyDef, GalaxyDef, LaneDef, LookDef, MapRow, Place, PlaceKind, PoiDef, PortDef, SiteDef,
    StationDef, SystemDef, UniverseCatalog,
};
pub use encounters::{
    EncounterChange, EncounterEngine, EncounterProvider, Groups, OwnEncounters, RecordedEncounters,
    Visit,
};
pub use generator::{
    GeneratedGalaxies, GeneratedRecord, Generation, GeneratorRegistry, LIGHT_YEAR_KM, MadeBy,
    SECTOR_KM, SpaceEngine, SystemGenerator, Value, sector_of,
};
pub use market::{
    DEFAULT_ECONOMY, Deal, EconomyChange, EconomyDef, EconomyEngine, EconomyModel, EconomyRegistry,
    GoodAsk, GoodDef, MarketDef, Offer, Shelf, ShelfDef, Trader,
};
pub use objects::{MOST_OBJECTS_AT_POI, PlacedObject};
pub use orbit::{Orbit, Spin};
pub use record_types::{CatalogError, FieldError, ShownText};
pub use replaced::without_replaced;
pub use settle::copy_at;
pub use traffic::{
    Fight, FightRules, Fighter, Fleet, FleetShip, Helper, Skies, Stay, Traffic, TrafficDef,
    TrafficEvent, TrafficStep,
};
pub use travel::{
    Arrival, Cruising, DEFAULT_TRAVEL, Departure, JumpPlan, Refusal, Spot, Stage, TravelAnswer,
    TravelAsk, TravelChange, TravelDef, TravelEngine, TravelQuestion, TravelRegistry, TravelRules,
};
pub use trip::{HOUR_MS, Trip, Whereabouts};

/// What the crates of an engine and the mods add to space. The star systems of a game are made
/// with it.
#[derive(Clone, Default)]
pub struct SpacePlugins {
    pub generators: GeneratorRegistry,
    pub travels: TravelRegistry,
    pub economies: EconomyRegistry,
    pub encounters: OwnEncounters,
}

impl SpacePlugins {
    pub fn of(engine: &Engine) -> Self {
        Self {
            generators: engine
                .registry()
                .cloned()
                .unwrap_or_else(GeneratorRegistry::default),
            travels: engine
                .registry()
                .cloned()
                .unwrap_or_else(TravelRegistry::default),
            economies: engine
                .registry()
                .cloned()
                .unwrap_or_else(EconomyRegistry::default),
            encounters: engine
                .registry()
                .cloned()
                .unwrap_or_else(OwnEncounters::default),
        }
    }
}
