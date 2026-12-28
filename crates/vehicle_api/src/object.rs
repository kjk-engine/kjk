//! Things in space that nobody flies.
//!
//! A record of the kind `object` becomes a vehicle without seats and engines
//! ([`VehicleDef::object`]). Sensors, shots, the network and the screen then treat it as they
//! treat every other vehicle.

use record_types::{FieldError, FromRecord, Value, join};
use sim_core::InternId;
use sim_core::math::fmax;
use sim_world::craft::RigidState;

use crate::catalog::{Shapes, VehicleDef, shaped};
use crate::docking::{BREACH, DOCK};
use crate::records::{
    DisabledBy, DisconnectPolicy, ObjectRecord, ShieldSides, TuningRecord, UsedBy, VehicleRecord,
};
use crate::scripts;

/// The mass of every object, in kilograms. No force moves an object, so nobody notices it.
const MASS_KG: f32 = 1_000.0;

/// How long an object is still there after it was destroyed, in milliseconds. Every player learns
/// of the end in this time and sees it.
const BREAKS_UP_MS: u32 = 200;

/// The farthest that a ship can be from an object that it uses, in metres.
const MOST_USE_M: f32 = 10_000.0;

/// The longest time that an object can stay which does not stay for good. It is a month.
const MOST_STAYS_S: u32 = 30 * 24 * 60 * 60;

/// Reads and checks a record of the kind `object`.
pub(crate) fn object(
    id: InternId,
    name: &str,
    value: &Value,
    shapes: &Shapes,
) -> Result<VehicleDef, FieldError> {
    let mut record = ObjectRecord::read(value, "")?;
    if !(0.0..=MOST_USE_M).contains(&record.use_m) {
        return Err(FieldError::new(
            "use_m",
            format!("it is {}, and it goes from 0 to {MOST_USE_M}", record.use_m),
        ));
    }
    if record.use_m == 0.0 && (record.used_up || record.use_text.is_some()) {
        return Err(FieldError::new(
            "use_m",
            "it is 0, so nobody can use the object. `used_up` and `use_text` need a distance here",
        ));
    }
    if record.used_by == UsedBy::Near && record.use_text.is_some() {
        return Err(FieldError::new(
            "use_text",
            "nobody presses a key for an object with `used_by = \"near\"`, so no player reads it",
        ));
    }
    if (record.stays_s).is_some_and(|seconds| !(1..=MOST_STAYS_S).contains(&seconds)) {
        return Err(FieldError::new(
            "stays_s",
            format!("it goes from 1 to {MOST_STAYS_S}. Leave it out for an object that stays"),
        ));
    }
    for (port, hardpoint) in &record.ports {
        let is_port = |kind: &String| kind == DOCK || kind == BREACH;
        if hardpoint.required || !hardpoint.kinds.iter().all(is_port) {
            return Err(FieldError::new(
                join("ports", port),
                "an object has no parts, so its ports can only be of the kind `dock` or `breach`",
            ));
        }
    }
    scripts::check(&mut record.scripts, &scripts::OF_OBJECTS)?;
    let own = record.clone();
    let vehicle = VehicleRecord {
        name: record.name,
        model: record.model,
        model_at: record.model_at,
        model_turn_deg: record.model_turn_deg,
        mass_kg: MASS_KG,
        max_mass_kg: None,
        hull: record.hull,
        collision: record.collision,
        inside: None,
        tuning: TuningRecord {
            air: None,
            vacuum: None,
            water: None,
        },
        wheels: Default::default(),
        path: None,
        hull_points: record.hull_points,
        armour: record.armour,
        shield_sides: ShieldSides::FrontRear,
        disabled_by: DisabledBy::Hull,
        sensors_m: 0.0,
        signature: record.signature,
        repairs_docked: false,
        seats: Default::default(),
        hardpoints: record.ports,
        loadout: Default::default(),
        on_disconnect: DisconnectPolicy::Wait,
        autopilot: None,
        helmsman: None,
        despawn_after_s: 0,
        breaks_up_ms: Some(BREAKS_UP_MS),
        engine_sound: None,
        breaks_up_sound: record.destroyed_sound,
        breaks_up_empty: false,
        spared: true,
        scripts: record.scripts,
    };
    let mut object = shaped(id, name, vehicle, shapes)?;
    object.object = Some(own);
    Ok(object)
}

impl VehicleDef {
    /// Whether other vehicles and characters run into it.
    pub fn is_solid(&self) -> bool {
        self.object.as_ref().is_none_or(|object| object.solid)
    }

    /// Whether sensors cannot look through it. That is so for stations and for the objects that
    /// say it.
    pub fn blocks_sensors(&self) -> bool {
        let blocks = match &self.object {
            Some(object) => object.blocks_sensors,
            None => self.is_fixed(),
        };
        blocks && self.reach > 0.0
    }

    /// Whether this ship at `own` is close enough to use the object `thing` at `place`, and how
    /// far its middle is from that of the object, in metres. Whoever has no engines, such as a
    /// station, uses nothing.
    pub fn can_use(
        &self,
        own: &RigidState,
        thing: &ObjectRecord,
        place: &RigidState,
    ) -> Option<f32> {
        if self.is_fixed() || thing.use_m <= 0.0 {
            return None;
        }
        let way = place.pos.minus(own.pos);
        let far = way.iter().map(|part| part * part).sum::<f32>().sqrt();
        // The hull is looked at only when it can be close enough.
        let is_near = far <= thing.use_m
            || far <= thing.use_m + fmax(self.reach, 0.0)
                && self.holds(own.rot.inverse().turn_f32(way), thing.use_m);
        is_near.then_some(far)
    }
}
