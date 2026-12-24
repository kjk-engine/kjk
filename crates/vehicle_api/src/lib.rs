//! The contract between the simulation, the vehicles that records describe and
//! the crates that move them.
//!
//! - [`records`] has the typed form of the records `vehicle`, `handling`, `part`,
//!   `loadout`, `pilot`, `gunner`, `formation`, `encounter`, `shot`, `damage_type`,
//!   `guidance`, `path` and `mount`. `kjk mod check` and editors read their schemas
//!   from it.
//! - [`HandlingModel`] is what a crate implements to move a craft, and
//!   [`PilotModel`] what it implements to fly one without a player. A [`Situation`] is
//!   what a pilot knows who decides whether to fight on.
//!   [`VehicleModels`] has every model of a build. A crate adds its models with
//!   [`VehicleEngine`], which extends the builder that combat and space use too.
//! - [`VehicleCatalog`] has the checked vehicles of a game with its mods. The
//!   simulation and the views read it and never the records.
//! - [`WheelDef`] is a wheel with the weight that it carries, and [`PathDef`] is a
//!   path that a vehicle follows.
//! - [`MountDef`] is a creature that characters ride, with its seats and gaits.
//! - [`DockPort`] says where a dock port holds a ship.
//! - [`Struck`] says where a shot hits a vehicle. [`VehicleCatalog::strike`] says
//!   what the hit does, and [`Shield`] is what the shield generators make.
//! - [`Launcher`] says what a missile can be locked on, and
//!   [`records::GuidanceRecord`] how it follows its target.
//! - [`SensorRules`] says what the sensors of a craft find.
//! - [`DetailPolicy`] says which crafts of a large battle are simulated closely.
//! - [`Supply`] says which parts of a craft have power, and [`PartRules`] has the
//!   numbers of the rulebook about parts. [`VehicleCatalog::run_parts`] starts and
//!   ends the effects of parts and makes them hot.
//! - [`VehicleCatalog::misfits`] says why a vehicle cannot have certain parts, and
//!   [`VehicleCatalog::refit`] changes the parts of a craft. A [`LoadoutDef`] is a
//!   set of parts from a record.
//! - [`EncounterDef`] is a fight between ships that takes the place of a turret fight of
//!   the game.
//! - [`skirmish`] works out fights that no player sees.
//! - [`trial`] drives a vehicle without a level and measures how it handles.

mod by_id;
mod catalog;
mod choice;
mod damage;
mod detail;
mod docking;
mod encounter;
mod fitting;
mod guidance;
mod handling;
mod hull;
mod mount;
mod path;
mod pilot;
mod power;
pub mod records;
mod sensors;
pub mod skirmish;
mod squad;
mod trial;
mod turret;
mod wheels;

pub use catalog::{
    Bumper, GUN, Gun, HardpointDef, ModelPlace, POD, PartDef, PilotDef, SHIELD, SeatDef, Shapes,
    ShotDef, Tuning, VehicleCatalog, VehicleDef, model_place, numbers, shapes, turned,
};
pub use choice::Situation;
pub use damage::{Blow, MOST_SIDES, Shield};
pub use detail::{Detail, DetailLook, DetailNumbers, DetailPolicy, NearestFirst};
pub use docking::{BREACH, DOCK, DockPort, MOST_RAMPS, RAMP, Ramp};
pub use encounter::{EncounterDef, check_groups};
pub use fitting::{LoadoutDef, Misfit, PartNames};
pub use guidance::{Launcher, along, meeting};
pub use handling::{
    HandlingModel, HandlingRegistry, HandlingStep, ModelKey, Moving, Surroundings, Touch,
    VehicleEngine, VehicleModels,
};
pub use hull::{Ball, Struck};
pub use mount::{Gait, MountDef, Riding, heading_of};
pub use path::{OnPath, PathDef};
pub use pilot::{GunReach, HELMSMAN, PilotModel, PilotRegistry, PilotView, SeenCraft, Steering};
pub use power::{ActiveDef, BALANCED, Beam, Channel, Effect, PartRules, Ran, Supply};
pub use record_types::{CatalogError, FieldError, ShownText};
pub use sensors::{PlainSensors, Reading, Senses, SensorLook, SensorNumbers, SensorRules};
pub use squad::{Foe, Member, Orders, Place, Targets, share_out};
pub use trial::{Stop, Trial, trial};
pub use turret::{
    GunnerDef, GunnerView, PolicyRegistry, Prey, REGULAR_GUNNER, TurretPolicy, aim_at, aimed,
    apart, facing, turned_towards,
};
pub use wheels::{MAX_WHEELS, WheelDef};
