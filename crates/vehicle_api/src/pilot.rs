//! What flies a craft that no player steers.

use std::collections::BTreeMap;
use std::sync::Arc;

use sim_core::{SimId, SimRng};
use sim_world::craft::{ControlFrame, CraftPilot, CraftStats, RigidState};

use crate::VehicleDef;
use crate::handling::ModelKey;

/// A craft as an AI pilot sees it.
#[derive(Debug, Clone, Copy)]
pub struct SeenCraft<'a> {
    pub id: SimId,
    pub body: RigidState,
    pub vehicle: &'a VehicleDef,
    /// The pilot's side fights the side of this craft.
    pub is_foe: bool,
    /// It has no hull points left.
    pub is_disabled: bool,
}

/// What the guns of a craft can do that the attack button fires.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GunReach {
    /// How fast the shots are, in metres per second.
    pub speed_m_s: f32,
    /// How far they fly, in metres.
    pub reach_m: f32,
}

/// Everything that an AI pilot knows in one tick.
pub struct PilotView<'a> {
    /// The time of the cell.
    pub now_ms: u64,
    /// The numbers of the pilot's record, in the order of the model's keys.
    pub numbers: &'a [f32],
    /// The pilot's own craft.
    pub own: SeenCraft<'a>,
    pub stats: &'a CraftStats,
    /// None when the craft has no gun that works.
    pub guns: Option<GunReach>,
    /// The other crafts of the cell, by rising number.
    pub others: &'a [SeenCraft<'a>],
}

impl PilotView<'_> {
    /// The craft `id`, if it is still there.
    pub fn craft(&self, id: SimId) -> Option<&SeenCraft<'_>> {
        let at = self.others.binary_search_by_key(&id, |craft| craft.id);
        Some(&self.others[at.ok()?])
    }
}

/// What an AI pilot does with the controls in one tick.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Steering {
    pub control: ControlFrame,
    /// Which guns fire, as bits of `sim_world::craft::triggers`.
    pub fires: u8,
}

/// A way to fly a craft, such as fighting in open space.
///
/// The same rules as for a [`crate::HandlingModel`] hold here: only `+ - * /`,
/// `sqrt` and the functions of `sim_core` and `collision::trig`. A model keeps
/// nothing between two ticks but what it writes into [`CraftPilot`].
pub trait PilotModel: Send + Sync {
    /// The name in the field `model` of a pilot's record.
    fn id(&self) -> &'static str;

    /// The numbers that a record of this model has.
    fn keys(&self) -> &'static [ModelKey];

    /// Checks what no single number shows. The error names the key and says what
    /// is wrong.
    fn check(&self, _numbers: &[f32]) -> Result<(), (&'static str, String)> {
        Ok(())
    }

    /// Decides what to do. Only the authority does this, and not in every tick.
    fn plan(&self, pilot: &mut CraftPilot, view: &PilotView<'_>, dice: &mut SimRng);

    /// Carries out the plan, in every tick.
    fn steer(&self, pilot: &CraftPilot, view: &PilotView<'_>) -> Steering;
}

/// Every pilot model of a build.
#[derive(Clone, Default)]
pub struct PilotRegistry(pub(crate) BTreeMap<&'static str, Arc<dyn PilotModel>>);

impl PilotRegistry {
    pub fn get(&self, id: &str) -> Option<&Arc<dyn PilotModel>> {
        self.0.get(id)
    }

    /// The names of the models, in alphabetical order.
    pub fn ids(&self) -> impl Iterator<Item = &'static str> {
        self.0.keys().copied()
    }
}
