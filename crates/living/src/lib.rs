//! Living areas: background residents who use marked places of an area,
//! notice what happens near them, and remember it for a while.
//!
//! - A mod's `living/<module>.toml` says who lives in an area, which places
//!   there are, what one can do at each and which small scenes play
//!   ([`area`]).
//! - `living/clips.bin` holds the animations they play. The simulation reads
//!   the index alone ([`book`]), the views read the rest.
//! - [`plugin::LivingPlugin`] is a system of the tick's schedule. It runs on
//!   the authority alone, so every player of a co-op session sees the same
//!   people do the same things.
//!
//! A level without living data gets no plugin, so its schedule and its state
//! are those of a build without this crate.

mod aid;
pub mod area;
pub mod book;
mod companion;
mod crime;
mod danger;
mod detour;
mod haul;
mod heed;
pub mod plugin;
mod react;
mod recall;
mod routine;
mod scene;
mod stance;
pub mod state;
mod tools;
mod view;

pub use area::Area;
pub use book::Book;
pub use plugin::{Living, LivingPlugin};
