//! What flies a craft that no player steers.

use std::collections::BTreeMap;
use std::sync::Arc;

use rules::RuleBook;
use sim_core::{SimId, SimRng};
use sim_world::craft::{Choice, ControlFrame, CraftPilot, CraftStats, RigidState};

use crate::VehicleDef;
use crate::choice::Situation;
use crate::handling::ModelKey;
use crate::squad::Orders;

/// The pilot record that carries out an order for the helm when the record of the vehicle
/// names no other one.
pub const HELMSMAN: &str = "kjk.vehicles:pilot/helmsman";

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

/// The rules for all AI pilots (`choices` and `pilots` in `data/rules/vehicles.toml`). A crate with a
/// [`PilotModel`] gets them from here, so it does not need the rulebook itself.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PilotRules {
    /// A pilot who flees goes on with it until the ship is this many times as well off as
    /// when it began.
    pub flees_on: f32,
    /// A ship that has less than this share of the speed of its fastest enemy cannot get away.
    pub gets_away: f32,
    /// A pilot who flees flies to a place this far away, in metres.
    pub flee_m: f32,
    /// How far a pilot stays away from the middle of another ship that is not its target, in
    /// sizes of both hulls.
    pub room: f32,
    /// How fast a pilot flies whose target is behind it, as a share of the speed that it
    /// otherwise has.
    pub turns_at: f32,
}

impl PilotRules {
    pub fn of(book: &RuleBook) -> Self {
        let (choices, pilots) = (&book.vehicles.choices, &book.vehicles.pilots);
        Self {
            flees_on: choices.flees_on,
            gets_away: choices.gets_away,
            flee_m: choices.flee_m,
            room: pilots.room,
            turns_at: pilots.turns_at,
        }
    }
}

/// Everything that an AI pilot knows in one tick.
pub struct PilotView<'a> {
    /// The time of the cell.
    pub now_ms: u64,
    /// The numbers of the pilot's record, in the order of the model's keys.
    pub numbers: &'a [f32],
    /// The rules for all AI pilots.
    pub rules: PilotRules,
    /// The pilot's own craft.
    pub own: SeenCraft<'a>,
    pub stats: &'a CraftStats,
    /// None when the craft has no gun that works.
    pub guns: Option<GunReach>,
    /// The craft that the missiles of the pilot's seat are locked on, and the button
    /// that fires one, as a bit of `sim_world::craft::triggers`. The missiles get
    /// locked on the target of the pilot (`CraftPilot::target`) while it is in front
    /// of the launcher.
    pub locked: Option<(SimId, u8)>,
    /// How far away the nearest missile is that follows the pilot's craft, in metres.
    pub missile_m: Option<f32>,
    /// What the pilot was told to do.
    pub orders: Orders,
    /// Other crafts of the cell, by rising number. In [`PilotModel::plan`] these are all
    /// of them. In [`PilotModel::steer`] these are the target of the pilot and those that
    /// can get in the way soon ([`PilotModel::looks_ahead_s`]).
    pub others: &'a [SeenCraft<'a>],
}

impl PilotView<'_> {
    /// The craft `id`, if it is one of `others`.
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

    /// How many seconds ahead the pilot looks for crafts in the way.
    fn looks_ahead_s(&self, _numbers: &[f32]) -> f32 {
        5.0
    }

    /// How far a pilot with these numbers aims past an enemy at most, in degrees. The quick
    /// calculation of fights estimates with it how often the shots hit.
    fn aim_error_deg(&self, _numbers: &[f32]) -> f32 {
        1.0
    }

    /// Whether a pilot with these numbers ever does anything but fight. The simulation asks
    /// [`Self::decide`] only then.
    fn has_choice(&self, _numbers: &[f32]) -> bool {
        false
    }

    /// What the pilot does about the fight as a whole. The answer depends on nothing else, so
    /// a fight goes the same way with a player near and without one.
    fn decide(&self, _numbers: &[f32], _rules: &PilotRules, _now: &Situation) -> Choice {
        Choice::Fight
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
