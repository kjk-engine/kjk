//! The AI pilots that come with kjk. A project can replace them, because each of
//! them is a [`vehicle_api::PilotModel`] that the engine gets like any other.

mod fighter;

pub use fighter::Fighter;
