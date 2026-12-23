//! The contract between the simulation, the vehicles that records describe and
//! the crates that move them.
//!
//! - [`records`] has the typed form of the records `vehicle`, `handling`, `part`,
//!   `pilot`, `shot` and `damage_type`. `kjk mod check` and editors read their schemas
//!   from it.
//! - [`HandlingModel`] is what a crate implements to move a craft, and
//!   [`PilotModel`] what it implements to fly one without a player.
//!   [`VehicleModels`] has every model of a build. A crate adds its models with
//!   [`VehicleEngine`], which extends the builder that combat and space use too.
//! - [`VehicleCatalog`] has the checked vehicles of a game with its mods. The
//!   simulation and the views read it and never the records.
//! - [`DockPort`] says where a dock port holds a ship.
//! - [`Struck`] says where a shot hits a vehicle.
//! - [`trial`] drives a vehicle without a level and measures how it handles.

mod catalog;
mod docking;
mod handling;
mod hull;
mod pilot;
pub mod records;
mod trial;

pub use catalog::{
    Bumper, GUN, Gun, HardpointDef, PartDef, PilotDef, SeatDef, ShotDef, Tuning, VehicleCatalog,
    VehicleDef, turned,
};
pub use docking::{DOCK, DockPort};
pub use handling::{
    HandlingModel, HandlingRegistry, HandlingStep, ModelKey, Surroundings, Touch, VehicleEngine,
    VehicleModels,
};
pub use hull::Struck;
pub use pilot::{GunReach, PilotModel, PilotRegistry, PilotView, SeenCraft, Steering};
pub use record_types::{CatalogError, FieldError, ShownText};
pub use trial::{Stop, Trial, trial};
