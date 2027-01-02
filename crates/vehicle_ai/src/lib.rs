//! The AI pilots and gunners that come with kjk. A project can replace them, because
//! each of them is a [`vehicle_api::PilotModel`] or a [`vehicle_api::TurretPolicy`]
//! that the engine gets like any other.

mod captain;
mod evasion;
mod fighter;
mod flying;
mod gunner;
mod helm;

pub use captain::Captain;
pub use fighter::Fighter;
pub use gunner::Threat;
pub use helm::Helmsman;
