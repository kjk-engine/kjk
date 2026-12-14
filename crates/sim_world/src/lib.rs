//! Shared ECS data types, tick stages, and deterministic leaf helpers below
//! both `sim` and extracted combat crates (`docs/realtime-combat-split-plan.md`).
//!
//! This crate holds only ECS components, resources, the `Stage`/`Phase` table,
//! the `StagePlugin` contract, and small leaf helpers. It contains no tick
//! systems, no `Snapshot`, no `Level`, and no `scripts::Scripts`.

pub mod bulk;
pub mod combat;
pub mod input;
pub mod location;
pub mod math;
pub mod motion;
pub mod muzzle;
pub mod saber;
pub mod skeleton;
pub mod stages;
pub mod stances;
pub mod step;

pub use bulk::Bulk;
pub use combat::{Bash, Battering, Bolt, Hit, Hits, Missile, PlayerSheet, Sheet, Struck, Weapon};
pub use input::{Command, SEATS, Seat, buttons, holds};
pub use location::{Location, locate, locate_with_rules};
pub use motion::{MotionState, Player};
pub use muzzle::{
    AIM_STEP, CROSSHAIR_ABOVE_EYE, SIGHTS_REACH, aim_for, chest, chest_of, crosshair, eye,
    hand_muzzle, muzzle, shot_muzzle,
};
pub use saber::{Blades, Kit, Rules, SaberRules, SaberState, Style};
pub use stages::{Phase, Stage, StagePlugin, StageSet};
pub use step::{
    Avatar, BODY, Clock, DespawnedIds, Id, Placed, RuleBookRes, SABER, ShotTraps, StepReason,
    Streams, humanoid_space, humanoid_space_with_rules,
};
