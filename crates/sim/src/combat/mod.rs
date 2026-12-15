//! Combat: KOTOR's character sheet decides how much, JA decides whether
//! and when (`docs/COMBAT.md`).
//!
//! - `sheet`: the sheet combat reads (static for a fight);
//! - `passive`: what the feats a sheet holds do where their rules apply;
//! - `gear`: what worn items give a sheet beyond weapons and guards;
//! - `fighter`: what changes in a fight, carried in snapshots;
//! - `damage`: the pipeline every hit goes through;
//! - `weapons`: JA's blasters and their cadence;
//! - `specials`: KOTOR's feat attacks as blaster specials, sneak attacks;
//! - `missiles`: bolts in flight;
//! - `mind`: aiming, swinging and looking, as a mind's hands;
//! - `ai`: creatures' minds (I27): tasks, routes, powers;
//! - `saber`: lightsabers and melee (I24);
//! - `force`: the Force (I26);
//! - `forms`: TSL's Forms, lightsaber and Force;
//! - `effects`: KOTOR's effects on JA's powers, and its own effect powers;
//! - `grenades`: thrown with JA's physics, bursting with KOTOR's effects;
//! - `items`: KOTOR's consumables: medpacs, shields, stims, and the pack;
//! - `spells`: the `spells.2da` rows the native rules name, by label;
//! - `choose`: how the combat AI scores and picks a power, item or grenade.

pub mod ai;
pub mod balance;
#[cfg(feature = "probes")]
pub mod balance_probes;
pub mod bar;
#[cfg(feature = "probes")]
pub mod bar_probes;
pub mod bloom;
#[cfg(feature = "probes")]
pub mod bloom_probes;
pub mod choose;
pub mod damage;
pub mod death;
pub mod effects;
pub mod fighter;
pub mod force;
pub mod forms;
pub mod gear;
pub mod gesture;
pub mod grab;
pub mod grenades;
pub mod idle;
pub mod items;
pub mod location;
pub mod mind;
pub mod missiles;
pub mod mod_powers;
pub mod pace;
pub mod pair;
pub mod passive;
pub mod picks;
pub mod rounds;
pub mod saber;
pub mod sheet;
pub mod specials;
pub mod spells;
pub mod troop;
pub mod weapons;

pub use sim_world::combat::{COMBAT_MS, ROUND_MS, SWAP_MS, check};

pub use damage::{Blow, FriendlyFire, PreResolved, Relation, Resolved, Source};
pub use fighter::{Event, Fighter, Life, Location, Look, Outcome, Sheath};
pub use missiles::Missile;
pub use sheet::{Delivery, Sheet, Weapon};
