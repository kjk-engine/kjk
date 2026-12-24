//! What moves a craft.

use std::collections::BTreeMap;
use std::sync::Arc;

use sim_core::Medium;
use sim_world::craft::{CraftBody, CraftStats};
use sim_world::engine::{EngineBuilder, EngineError};

use crate::VehicleDef;
use crate::detail::DetailPolicy;
use crate::path::PathDef;
use crate::pilot::{PilotModel, PilotRegistry};
use crate::sensors::SensorRules;
use crate::turret::{PolicyRegistry, TurretPolicy};
use crate::wheels::MAX_WHEELS;

/// A number that a handling model or a pilot model reads from its record.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ModelKey {
    /// The name in the record. It ends with the unit, as in `top_speed_m_s`.
    pub name: &'static str,
    /// What the number does, for a modder.
    pub summary: &'static str,
    pub least: f32,
    pub most: f32,
    /// What the model uses when the record leaves the number out. A key without
    /// one has to be in the record.
    pub default: Option<f32>,
    /// When there are any, the record has one of these words, and the model
    /// gets the word's place in this list as its number.
    pub words: &'static [&'static str],
}

impl ModelKey {
    /// A number that every record of the model has.
    pub const fn needed(name: &'static str, range: [f32; 2], summary: &'static str) -> Self {
        Self {
            name,
            summary,
            least: range[0],
            most: range[1],
            default: None,
            words: &[],
        }
    }

    /// A number that is `default` when the record leaves it out.
    pub const fn with(
        name: &'static str,
        default: f32,
        range: [f32; 2],
        summary: &'static str,
    ) -> Self {
        Self {
            default: Some(default),
            ..Self::needed(name, range, summary)
        }
    }

    /// One of `words`. It is the first one when the record leaves it out.
    pub const fn choice(
        name: &'static str,
        words: &'static [&'static str],
        summary: &'static str,
    ) -> Self {
        Self {
            default: Some(0.0),
            words,
            ..Self::needed(name, [0.0, words.len() as f32 - 1.0], summary)
        }
    }
}

/// What a ray or a moving sphere runs into.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Touch {
    /// How much of the way was free, from 0 to 1.
    pub fraction: f32,
    /// The direction away from the surface.
    pub normal: [f32; 3],
    /// The sphere was inside something already.
    pub inside: bool,
    /// The entity that was hit. The level itself has none.
    pub entity: Option<u32>,
}

/// What is around a craft. All places are in metres of the craft's frame.
pub trait Surroundings {
    /// What a ray from `from` to `to` meets first. The ground of an area can have
    /// gaps of a few millimetres, and the ray does not fall through them.
    fn ray(&self, from: [f32; 3], to: [f32; 3]) -> Option<Touch>;

    /// What a sphere of `radius` metres meets first on its way from `from` to
    /// `to`.
    fn sweep(&self, from: [f32; 3], to: [f32; 3], radius: f32) -> Option<Touch>;

    /// Whether there is certainly nothing within `radius` metres of `at`, as in
    /// open space. A model can leave out its sweeps then. `false` stands for
    /// something and for an answer that nobody worked out.
    fn is_clear(&self, at: [f32; 3], radius: f32) -> bool {
        let _ = (at, radius);
        false
    }
}

/// Everything that a handling model knows besides the craft itself.
pub struct HandlingStep<'a> {
    /// The length of the tick.
    pub msec: u32,
    /// The numbers of the tuning record, in the order of the model's keys.
    pub numbers: &'a [f32],
    pub vehicle: &'a VehicleDef,
    /// The path that the vehicle follows, if its record names one.
    pub path: Option<&'a PathDef>,
    /// What the craft can do now, with its parts and its damage.
    pub stats: &'a CraftStats,
    pub medium: Medium,
    /// Metres per second squared, along the axes of the frame.
    pub gravity: [f32; 3],
    pub around: &'a dyn Surroundings,
}

impl HandlingStep<'_> {
    pub fn seconds(&self) -> f32 {
        self.msec as f32 / 1_000.0
    }
}

/// What moves on a vehicle besides its body. Only the view reads it.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Moving {
    /// How far each wheel is above its place now, in metres.
    pub wheels: [f32; MAX_WHEELS],
    /// How far the wheels that steer are turned to the left, in degrees.
    pub steering_deg: f32,
    /// Where the legs of a walker are in their walk, from 0 to 1. One round is a
    /// step with the left foot and then one with the right foot.
    pub stride: Option<f32>,
}

/// A way to move, such as hovering or flying in space.
///
/// Several players' computers work out the same step and have to get the same
/// bits. A model may thus use `+ - * /` and `sqrt`, and the functions of
/// `sim_core` for everything else. It keeps nothing between two steps but what
/// it writes into [`CraftBody::model`].
pub trait HandlingModel: Send + Sync {
    /// The name in the field `model` of a handling record.
    fn id(&self) -> &'static str;

    /// The numbers that a record of this model has.
    fn keys(&self) -> &'static [ModelKey];

    /// Checks what no single number shows, such as a boost speed below the top
    /// speed. The error names the key and says what is wrong.
    fn check(&self, _numbers: &[f32]) -> Result<(), (&'static str, String)> {
        Ok(())
    }

    /// Checks that `vehicle` has what the model needs, such as wheels. The error
    /// is the field of the vehicle's record and what is wrong with it.
    fn fits(&self, _vehicle: &VehicleDef) -> Result<(), (&'static str, String)> {
        Ok(())
    }

    /// What a craft with this tuning can do without any parts and without
    /// damage.
    fn stats(&self, numbers: &[f32], vehicle: &VehicleDef) -> CraftStats;

    /// Whether the pilot's keys for left and right turn the craft. Those of
    /// other models push it to the side. Only the view asks for this, because
    /// the simulation gets the turn rates and the pushes apart.
    fn side_keys_turn(&self) -> bool {
        false
    }

    /// Whether the craft flies. The invisible walls around the ground on which
    /// characters can walk do not stop a craft that does.
    fn flies(&self) -> bool {
        false
    }

    /// How far the middle of a vehicle that rests on level ground is above it, in
    /// metres. A model that does not hold a vehicle over the ground has none.
    fn rest_height(&self, _numbers: &[f32], _vehicle: &VehicleDef) -> Option<f32> {
        None
    }

    /// What moves on `craft` besides its body now. `numbers` are those of its
    /// tuning record. Only the view asks for this too.
    fn moving(&self, _craft: &CraftBody, _numbers: &[f32], _vehicle: &VehicleDef) -> Moving {
        Moving::default()
    }

    /// Moves `craft` for one tick, as [`CraftBody::control`] asks for.
    fn step(&self, craft: &mut CraftBody, step: &HandlingStep<'_>);
}

/// Every handling model of a build.
#[derive(Clone, Default)]
pub struct HandlingRegistry(BTreeMap<&'static str, Arc<dyn HandlingModel>>);

impl HandlingRegistry {
    pub fn get(&self, id: &str) -> Option<&Arc<dyn HandlingModel>> {
        self.0.get(id)
    }

    /// The names of the models, in alphabetical order.
    pub fn ids(&self) -> impl Iterator<Item = &'static str> {
        self.0.keys().copied()
    }

    pub fn iter(&self) -> impl Iterator<Item = &Arc<dyn HandlingModel>> {
        self.0.values()
    }
}

/// The models that the crates of an engine have for its vehicles.
#[derive(Clone, Default)]
pub struct VehicleModels {
    pub handling: HandlingRegistry,
    pub pilots: PilotRegistry,
    pub policies: PolicyRegistry,
    /// What the sensors of crafts find. Without one it is
    /// [`crate::PlainSensors`].
    pub sensors: Option<Arc<dyn SensorRules>>,
    /// Which crafts of a large battle keep full detail. Without one it is
    /// [`crate::NearestFirst`].
    pub details: Option<Arc<dyn DetailPolicy>>,
}

/// What a crate with vehicles adds to an engine.
pub trait VehicleEngine {
    /// Adds a handling model. Two models cannot have the same name.
    fn handling_model(&mut self, model: impl HandlingModel + 'static) -> Result<(), EngineError>;

    /// Adds a pilot model. Two models cannot have the same name.
    fn pilot_model(&mut self, model: impl PilotModel + 'static) -> Result<(), EngineError>;

    /// Adds a way for AI gunners to pick their targets. Two policies cannot have the
    /// same name.
    fn turret_policy(&mut self, policy: impl TurretPolicy + 'static) -> Result<(), EngineError>;

    /// Puts other rules in the place of [`crate::PlainSensors`]. Only one crate
    /// can do this.
    fn sensor_rules(&mut self, rules: impl SensorRules + 'static) -> Result<(), EngineError>;

    /// Puts another policy in the place of [`crate::NearestFirst`]. Only one crate can do
    /// this.
    fn detail_policy(&mut self, policy: impl DetailPolicy + 'static) -> Result<(), EngineError>;
}

impl VehicleEngine for EngineBuilder {
    fn handling_model(&mut self, model: impl HandlingModel + 'static) -> Result<(), EngineError> {
        let (id, models) = (model.id(), &mut self.registry::<VehicleModels>().handling.0);
        once("handling model", id, models.contains_key(id))?;
        models.insert(id, Arc::new(model));
        Ok(())
    }

    fn pilot_model(&mut self, model: impl PilotModel + 'static) -> Result<(), EngineError> {
        let (id, models) = (model.id(), &mut self.registry::<VehicleModels>().pilots.0);
        once("pilot model", id, models.contains_key(id))?;
        models.insert(id, Arc::new(model));
        Ok(())
    }

    fn turret_policy(&mut self, policy: impl TurretPolicy + 'static) -> Result<(), EngineError> {
        let (id, policies) = (
            policy.id(),
            &mut self.registry::<VehicleModels>().policies.0,
        );
        once("turret policy", id, policies.contains_key(id))?;
        policies.insert(id, Arc::new(policy));
        Ok(())
    }

    fn sensor_rules(&mut self, rules: impl SensorRules + 'static) -> Result<(), EngineError> {
        let own = &mut self.registry::<VehicleModels>().sensors;
        once("sensor rules", "", own.is_some())?;
        *own = Some(Arc::new(rules));
        Ok(())
    }

    fn detail_policy(&mut self, policy: impl DetailPolicy + 'static) -> Result<(), EngineError> {
        let own = &mut self.registry::<VehicleModels>().details;
        once("detail policy", "", own.is_some())?;
        *own = Some(Arc::new(policy));
        Ok(())
    }
}

fn once(what: &'static str, id: &str, is_there: bool) -> Result<(), EngineError> {
    if is_there {
        return Err(EngineError::Twice {
            what,
            id: id.to_string(),
        });
    }
    Ok(())
}
