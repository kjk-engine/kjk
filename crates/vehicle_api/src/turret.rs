//! Turrets, and the AI gunners who fire them.
//!
//! A turret is a hardpoint with an `arc`. It points where its seat aims
//! (`SeatState::aim`), for as long as this is within the arc. A player aims with the
//! view. A seat without a player can have an AI gunner. The record of the gunner
//! ([`GunnerDef`]) names a policy, and the policy ([`TurretPolicy`]) picks the target.
//! The simulation does the aiming and the firing for all gunners.

use std::collections::BTreeMap;
use std::sync::Arc;

use collision::trig::{atan2_deg, sin_cos_deg};
use record_types::{FieldError, FromRecord, Value};
use sim_core::math::{Vec3, cross, dot, fclamp, fmin, mad, scale};
use sim_core::{DetQuat, InternId, SimId, SimRng};

use crate::catalog::{HardpointDef, SeatDef, VehicleDef, turned};
use crate::records::{ArcRecord, GunnerRecord};

/// The gunner who fires for a companion in a seat whose record names none.
pub const REGULAR_GUNNER: &str = "kjk.vehicles:gunner/regular";

/// The steps of a full turn in `SeatState::aim`.
const STEPS_PER_DEG: f32 = 65_536.0 / 360.0;

/// How far outside of its arc a turret still fires at what is there, in degrees. The
/// steps of `SeatState::aim` are smaller than this.
const EDGE_DEG: f32 = 0.05;

/// The direction that `aim` stands for, along the axes of the vehicle.
pub fn aimed(aim: [i16; 2]) -> Vec3 {
    let [up, left] = aim.map(|steps| f32::from(steps) / STEPS_PER_DEG);
    facing(up, left)
}

/// The direction that points so many degrees up and to the left from the front.
pub fn facing(up: f32, left: f32) -> Vec3 {
    let ((sin_up, cos_up), (sin_left, cos_left)) = (sin_cos_deg(up), sin_cos_deg(left));
    [cos_up * cos_left, cos_up * sin_left, sin_up]
}

/// How far `way` points up and to the left, in degrees.
pub(crate) fn angles(way: Vec3) -> [f32; 2] {
    let flat = (way[0] * way[0] + way[1] * way[1]).sqrt();
    [atan2_deg(way[2], flat), atan2_deg(way[1], way[0])]
}

/// The yaw, the pitch and the roll of a rotation in degrees, as [`turned`] takes them.
pub(crate) fn degrees_of(turn: DetQuat) -> [f32; 3] {
    let [up, left] = angles(turn.turn_f32([1.0, 0.0, 0.0]));
    let rolled = turned([left, up, 0.0]).inverse().after(turn);
    let top = rolled.turn_f32([0.0, 0.0, 1.0]);
    [left, up, atan2_deg(-top[1], top[2])]
}

/// The nearest `SeatState::aim` for a direction along the axes of the vehicle.
pub fn aim_at(way: Vec3) -> [i16; 2] {
    angles(way).map(|degrees| (degrees * STEPS_PER_DEG).round_ties_even() as i32 as i16)
}

/// The angle between two directions, in degrees.
pub fn apart(a: Vec3, b: Vec3) -> f32 {
    let around = cross(a, b);
    atan2_deg(dot(around, around).sqrt(), dot(a, b))
}

/// The direction `along`, turned by at most `most_deg` to a side by chance. Every place in the disc
/// that a gun can hit is as likely as the others.
pub fn strayed(along: Vec3, most_deg: f32, dice: &mut SimRng) -> Vec3 {
    const STEPS: u32 = 1 << 16;
    let mut share = || dice.below(STEPS) as f32 / STEPS as f32;
    let (far, around) = (most_deg * share().sqrt(), 360.0 * share());
    // Any direction that does not point nearly the same way does for the first side.
    let other = if along[2].abs() < 0.9 {
        [0.0, 0.0, 1.0]
    } else {
        [1.0, 0.0, 0.0]
    };
    let side = cross(along, other);
    let side = scale(side, 1.0 / dot(side, side).sqrt());
    let above = cross(side, along);
    let ((sin_far, cos_far), (sin, cos)) = (sin_cos_deg(far), sin_cos_deg(around));
    let aside = mad(scale(side, cos), sin, above);
    mad(scale(along, cos_far), sin_far, aside)
}

/// The direction `from`, turned towards `to` by at most `most_deg`. Both have the
/// length 1.
pub fn turned_towards(from: Vec3, to: Vec3, most_deg: f32) -> Vec3 {
    if apart(from, to) <= most_deg {
        return to;
    }
    let side = mad(to, -dot(from, to), from);
    let far = dot(side, side).sqrt();
    let side = if far > 1.0e-4 {
        scale(side, 1.0 / far)
    } else {
        // Straight behind: around to the left.
        let flat = (from[0] * from[0] + from[1] * from[1]).sqrt();
        if flat > 1.0e-4 {
            [-from[1] / flat, from[0] / flat, 0.0]
        } else {
            [0.0, 1.0, 0.0]
        }
    };
    let (sin, cos) = sin_cos_deg(most_deg);
    mad(scale(from, cos), sin, side)
}

impl ArcRecord {
    pub(crate) fn checked(&self) -> Result<(), (&'static str, String)> {
        for (field, [least, most], limit) in [
            ("yaw_deg", self.yaw_deg, 180.0),
            ("pitch_deg", self.pitch_deg, 90.0),
        ] {
            if least > most || least < -limit || most > limit {
                return Err((
                    field,
                    format!(
                        "it is [{least}, {most}]. The first number cannot be larger than the second one, and both go from -{limit} to {limit}"
                    ),
                ));
            }
        }
        if self.turn_deg_s <= 0.0 {
            return Err((
                "turn_deg_s",
                format!("it is {} and must be more than 0", self.turn_deg_s),
            ));
        }
        Ok(())
    }
}

impl HardpointDef {
    /// Where a gun here points when nobody turns it, along the axes of the vehicle.
    pub fn along(&self) -> Vec3 {
        turned(self.record.turn_deg).turn_f32([1.0, 0.0, 0.0])
    }

    /// Where a gun here points when its seat aims at `wanted`, and whether that is
    /// within its arc. Both directions are along the axes of the vehicle and have the
    /// length 1. A gun without an arc cannot turn, so it always points the same way.
    pub fn turned_to(&self, wanted: Vec3) -> (Vec3, bool) {
        let Some(arc) = &self.record.arc else {
            return (self.along(), true);
        };
        let turn = turned(self.record.turn_deg);
        let [up, left] = angles(turn.inverse().turn_f32(wanted));
        let nearest = [
            fclamp(up, arc.pitch_deg[0], arc.pitch_deg[1]),
            fclamp(left, arc.yaw_deg[0], arc.yaw_deg[1]),
        ];
        if nearest == [up, left] {
            return (wanted, true);
        }
        let points = turn.turn_f32(facing(nearest[0], nearest[1]));
        (points, apart(points, wanted) <= EDGE_DEG)
    }

    /// The direction away from the hull at a turret, along the axes of the vehicle. A
    /// turret that can look further down than up hangs under the hull.
    pub fn outward(&self) -> Vec3 {
        let hangs =
            (self.record.arc.as_ref()).is_some_and(|arc| arc.pitch_deg[0] + arc.pitch_deg[1] < 0.0);
        let up = if hangs { -1.0 } else { 1.0 };
        turned(self.record.turn_deg).turn_f32([0.0, 0.0, up])
    }
}

impl VehicleDef {
    /// The hardpoints whose guns the seat `nth` fires.
    pub fn guns_of(&self, nth: usize) -> impl Iterator<Item = &HardpointDef> {
        let seat = self.seats.get(nth);
        (self.hardpoints.iter()).filter(move |hardpoint| {
            seat.is_some_and(|seat| seat.guns().any(|group| group == hardpoint.record.group))
        })
    }

    /// Whether the seat `nth` turns the turrets that it fires.
    pub fn turns(&self, nth: usize) -> bool {
        self.seats.get(nth).is_some_and(SeatDef::turns)
    }

    /// Whether an AI gunner can fire the guns of the seat `nth`. A seat that steers has
    /// an AI pilot instead.
    pub fn has_gunner(&self, nth: usize) -> bool {
        (self.seats.get(nth)).is_some_and(|seat| seat.guns().next().is_some() && !seat.steers())
    }

    /// Whether an AI gunner can fire the guns of one of the seats.
    pub fn has_gunners(&self) -> bool {
        (0..self.seats.len()).any(|nth| self.has_gunner(nth))
    }

    /// The first turret that the seat `nth` turns.
    pub fn turret_of(&self, nth: usize) -> Option<&HardpointDef> {
        self.turns(nth)
            .then(|| self.guns_of(nth).find(|gun| gun.record.arc.is_some()))?
    }

    /// The seat that turns the turret `hardpoint`.
    pub fn gunner_of(&self, hardpoint: &HardpointDef) -> Option<usize> {
        (hardpoint.record.arc.as_ref())?;
        (0..self.seats.len())
            .find(|nth| self.turns(*nth) && self.guns_of(*nth).any(|gun| gun.id == hardpoint.id))
    }

    /// How fast the turrets of the seat `nth` turn, in degrees per second. The slowest
    /// one counts, because all of them point the same way. A seat without turrets has
    /// none.
    pub fn turret_deg_s(&self, nth: usize) -> Option<f32> {
        if !self.turns(nth) {
            return None;
        }
        (self.guns_of(nth))
            .filter_map(|hardpoint| Some(hardpoint.record.arc.as_ref()?.turn_deg_s))
            .reduce(fmin)
    }

    /// Where the turrets of a new vehicle point.
    pub fn first_aim(&self, nth: usize) -> [i16; 2] {
        self.turret_of(nth)
            .map_or([0; 2], |turret| aim_at(turret.along()))
    }
}

/// A checked record of an AI gunner with its policy.
#[derive(Clone)]
pub struct GunnerDef {
    pub id: InternId,
    /// The id of the record as a text.
    pub name: String,
    pub policy: Arc<dyn TurretPolicy>,
    pub record: GunnerRecord,
}

impl std::fmt::Debug for GunnerDef {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GunnerDef")
            .field("name", &self.name)
            .field("record", &self.record)
            .finish_non_exhaustive()
    }
}

impl GunnerDef {
    pub(crate) fn read(
        id: InternId,
        name: &str,
        value: &Value,
        policies: &PolicyRegistry,
    ) -> Result<Self, FieldError> {
        let record = GunnerRecord::read(value, "")?;
        let policy = policies.0.get(record.policy.as_str()).ok_or_else(|| {
            let known: Vec<&str> = policies.ids().collect();
            FieldError::new(
                "policy",
                format!(
                    "there is no policy `{}`. The policies are {}",
                    record.policy,
                    known.join(", ")
                ),
            )
        })?;
        for (field, number, [least, most]) in [
            ("range_share", record.range_share, [0.05, 1.0]),
            ("aim_error_deg", record.aim_error_deg, [0.0, 45.0]),
            ("fire_angle_deg", record.fire_angle_deg, [0.1, 45.0]),
        ] {
            if number < least || number > most {
                return Err(FieldError::new(
                    field,
                    format!("it is {number}, and it goes from {least} to {most}"),
                ));
            }
        }
        if record.reaction_ms == 0 {
            return Err(FieldError::new(
                "reaction_ms",
                "it is 0 and must be more than 0",
            ));
        }
        Ok(Self {
            id,
            name: name.to_string(),
            policy: Arc::clone(policy),
            record,
        })
    }
}

/// An enemy that a gunner can hit now.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Prey {
    pub id: SimId,
    /// How far away it is. 1 is as far as the gunner fires.
    pub far_share: f32,
    /// Its pilot attacks the vehicle of the gunner.
    pub attacks_us: bool,
    /// How much of its hull is left, from 0 to 1.
    pub hull_share: f32,
}

/// What a gunner knows when it picks a target.
#[derive(Debug, Clone, Copy)]
pub struct GunnerView<'a> {
    /// The number of the gunner's record.
    pub gunner: InternId,
    pub record: &'a GunnerRecord,
    /// The craft of the gunner.
    pub own: SimId,
    /// The target that it has now.
    pub now: Option<SimId>,
    /// Every enemy that it can hit, by rising number.
    pub found: &'a [Prey],
}

/// How an AI gunner picks its target. It does nothing else, because the simulation
/// aims and fires. A crate adds its own with
/// [`crate::VehicleEngine::turret_policy`]. The rules of
/// [`crate::HandlingModel`] for numbers hold here too.
pub trait TurretPolicy: Send + Sync {
    /// The name in the field `policy` of a gunner's record.
    fn id(&self) -> &'static str;

    /// The number of one of `view.found`, or none to hold the fire.
    fn choose(&self, view: &GunnerView<'_>) -> Option<SimId>;

    /// The same for several gunners at once, in their order. The simulation asks with all gunners
    /// of a cell who have a turn.
    fn choose_all(&self, asked: &[GunnerView<'_>]) -> Vec<Option<SimId>> {
        asked.iter().map(|view| self.choose(view)).collect()
    }
}

/// The policy that comes with kjk. Gunners also use it when the function of a mod fails.
pub const OWN_POLICY: &str = "threat";

/// Every turret policy of a build.
#[derive(Clone, Default)]
pub struct PolicyRegistry(pub(crate) BTreeMap<&'static str, Arc<dyn TurretPolicy>>);

impl PolicyRegistry {
    /// The names of the policies, in alphabetical order.
    pub fn ids(&self) -> impl Iterator<Item = &'static str> {
        self.0.keys().copied()
    }

    pub fn get(&self, id: &str) -> Option<&Arc<dyn TurretPolicy>> {
        self.0.get(id)
    }
}
