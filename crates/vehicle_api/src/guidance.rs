//! How a missile finds its target and follows it.

use collision::trig::{atan2_deg, sin_cos_deg};
use record_types::{FieldError, FromRecord, Value};
use sim_core::math::{Vec3, add, cross, dot, fmax, mad, scale, sub};
use sim_core::{DetQuat, InternId, SimId};
use sim_world::craft::{CraftSystems, SeatState, triggers};

use crate::catalog::{ShotDef, VehicleCatalog, VehicleDef, turned};
use crate::power::Supply;
use crate::records::{GuidanceRecord, Pursuit};
use crate::turret::aimed;

/// The launcher of a seat.
#[derive(Debug, Clone, Copy)]
pub struct Launcher<'a> {
    pub guidance: &'a GuidanceRecord,
    /// Where it is, in metres from the middle of the vehicle.
    pub at: Vec3,
    /// Where it points, along the axes of the vehicle.
    pub along: Vec3,
    /// The button that fires it, as a bit of [`triggers`].
    pub fires: u8,
}

/// A gun of a seat that works.
#[derive(Debug, Clone, Copy)]
pub struct SeatGun<'a> {
    pub shot: &'a ShotDef,
    /// Where its shots start, in metres from the middle of the vehicle.
    pub at: Vec3,
    /// Where it points, along the axes of the vehicle.
    pub along: Vec3,
    /// The button that fires it, as a bit of [`triggers`].
    pub fires: u8,
}

/// Which crafts can be the target of a seat, and how long the seat remembers it.
#[derive(Debug, Clone, Copy)]
pub struct Sight {
    /// Where the launcher or the gun is, in metres from the middle of the vehicle.
    pub at: Vec3,
    /// Where it points, along the axes of the vehicle.
    pub along: Vec3,
    /// How far to the side the target can be, in degrees.
    pub deg: f32,
    pub far_m: f32,
    /// How long a target has to be in front of it until the lock is complete.
    pub lock_ms: u16,
}

impl Sight {
    /// How far a craft is from the direction of the launcher or the gun, in degrees. `to` is
    /// the way from there to the craft, along the axes of the cell, and `rot` is how the
    /// vehicle is turned. There is none for a craft that is too far away or too far to the
    /// side.
    pub fn sees(&self, rot: DetQuat, to: Vec3) -> Option<f32> {
        let angle = between(rot.turn_f32(self.along), to);
        (length(to) <= self.far_m && angle <= self.deg).then_some(angle)
    }
}

impl Launcher<'_> {
    /// Whether the lock of `seat` is complete.
    pub fn is_locked(&self, seat: &SeatState) -> bool {
        seat.lock.is_some() && seat.lock_ms >= self.guidance.lock_ms
    }

    /// The crafts that the launcher can be locked on.
    pub fn sight(&self) -> Sight {
        Sight {
            at: self.at,
            along: self.along,
            deg: self.guidance.lock_deg,
            far_m: self.guidance.lock_m,
            lock_ms: self.guidance.lock_ms,
        }
    }
}

/// A missile in flight.
#[derive(Debug, Clone, Copy)]
pub struct GuidedMissile<'a> {
    pub id: SimId,
    /// The number of its guidance record.
    pub record: InternId,
    pub guidance: &'a GuidanceRecord,
    /// The craft that fired it.
    pub shooter: SimId,
    /// The craft that it follows. It has none when it was fired without a lock or lost its
    /// target.
    pub target: Option<SimId>,
    /// How long it has been flying.
    pub age_ms: u32,
    /// The way from the missile to its target, along the axes of the cell. It is 0 without a
    /// target.
    pub to: Vec3,
    pub vel: Vec3,
    /// The velocity of the target.
    pub target_vel: Vec3,
}

/// What a missile does in a tick.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Guided {
    /// It turns to this direction as fast as it can. The direction can have any length. With 0 it
    /// flies straight on.
    Toward(Vec3),
    /// It loses its target and flies straight on.
    Lost,
}

/// A way for missiles to find their targets. A guidance record names it as its `guide`. The rules
/// of [`crate::HandlingModel`] for numbers hold here too.
pub trait MissileGuide: Send + Sync {
    /// The name in the field `guide` of a guidance record. That of a mod is its id, a colon and
    /// a name.
    fn id(&self) -> &str;

    /// Writes what each of `missiles` does in the tick of `msec` milliseconds to the same place
    /// of `out`. They are by rising number. A missile without an answer does what its record
    /// says ([`GuidanceRecord::steered`]).
    fn guide(
        &self,
        now_ms: u64,
        msec: u32,
        missiles: &[GuidedMissile<'_>],
        out: &mut [Option<Guided>],
    );
}

impl VehicleCatalog {
    /// The first launcher that the seat `nth` of `vehicle` fires and that works.
    /// `supply` is that of the same craft, and `aim` is where the turrets of the seat
    /// point (`SeatState::aim`).
    pub fn launcher(
        &self,
        vehicle: &VehicleDef,
        own: (&CraftSystems, &Supply),
        seat: (usize, [i16; 2]),
    ) -> Option<Launcher<'_>> {
        let gun = self.first_gun(vehicle, own, seat, |shot| self.guidance(shot).is_some())?;
        Some(Launcher {
            guidance: self.guidance(gun.shot)?,
            at: gun.at,
            along: gun.along,
            fires: gun.fires,
        })
    }

    /// The first gun without guidance that the seat `nth` of `vehicle` fires and that works. The
    /// parameters are those of [`Self::launcher`].
    pub fn seat_gun(
        &self,
        vehicle: &VehicleDef,
        own: (&CraftSystems, &Supply),
        seat: (usize, [i16; 2]),
    ) -> Option<SeatGun<'_>> {
        self.first_gun(vehicle, own, seat, |shot| self.guidance(shot).is_none())
    }

    /// Whether the seat `nth` of `vehicle` fires a launcher, also one that does not work now.
    pub fn has_launcher(&self, vehicle: &VehicleDef, systems: &CraftSystems, nth: usize) -> bool {
        let Some(seat) = vehicle.seats.get(nth) else {
            return false;
        };
        systems.parts.iter().any(|part| {
            let gun = self.gun(part.part);
            let mut hardpoints = vehicle.hardpoints.iter();
            gun.is_some_and(|gun| self.guidance(gun.shot).is_some())
                && (hardpoints.find(|h| h.id == part.hardpoint)).is_some_and(|hardpoint| {
                    (seat.guns().take(triggers::GROUPS))
                        .any(|group| group == hardpoint.record.group)
                })
        })
    }

    /// The first working gun of a seat whose shot `fits`.
    fn first_gun(
        &self,
        vehicle: &VehicleDef,
        (systems, supply): (&CraftSystems, &Supply),
        (nth, aim): (usize, [i16; 2]),
        fits: impl Fn(&ShotDef) -> bool,
    ) -> Option<SeatGun<'_>> {
        let seat = vehicle.seats.get(nth)?;
        (seat.guns().take(triggers::GROUPS).enumerate()).find_map(|(button, group)| {
            (systems.parts.iter().enumerate())
                .filter(|(nth, _)| supply.works(*nth))
                .find_map(|(_, part)| {
                    let shot = self.gun(part.part)?.shot;
                    let hardpoint = vehicle.hardpoints.iter().find(|h| h.id == part.hardpoint)?;
                    (hardpoint.record.group == group && fits(shot)).then(|| {
                        let along = match vehicle.turns(nth) {
                            true => hardpoint.turned_to(aimed(aim)).0,
                            false => hardpoint.along(),
                        };
                        SeatGun {
                            shot,
                            at: hardpoint.muzzle(along),
                            along,
                            fires: 1 << button,
                        }
                    })
                })
        })
    }
}

impl GuidanceRecord {
    /// Reads and checks a record.
    pub(crate) fn checked(value: &Value) -> Result<Self, FieldError> {
        let record = Self::read(value, "")?;
        for (field, number, most) in [
            ("turn_deg_s", record.turn_deg_s, 3_600.0),
            ("gain", record.gain, 20.0),
            ("seeker_deg", record.seeker_deg, 180.0),
            ("lock_deg", record.lock_deg, 180.0),
            ("lock_m", record.lock_m, 100_000.0),
        ] {
            if number <= 0.0 || number > most {
                return Err(FieldError::new(
                    field,
                    format!("it is {number}, and it must be more than 0 and at most {most}"),
                ));
            }
        }
        for (field, chance) in [
            ("decoyed_thousandths", record.decoyed_thousandths),
            ("jammed_thousandths", record.jammed_thousandths),
        ] {
            if chance > 1_000 {
                let says = format!("it is {chance}, and it goes from 0 to 1000");
                return Err(FieldError::new(field, says));
            }
        }
        Ok(record)
    }

    /// The velocity of a missile after `msec` in which it turns to the direction `way`. It keeps
    /// its speed.
    pub fn turned(&self, vel: Vec3, way: Vec3, msec: u32) -> Vec3 {
        let (speed, far) = (length(vel), length(way));
        let is_number = far.is_finite() && far > 0.0;
        if speed <= 0.0 || !is_number {
            return vel;
        }
        let most = self.turn_deg_s * msec as f32 / 1_000.0;
        let nose = scale(vel, 1.0 / speed);
        scale(towards(nose, scale(way, 1.0 / far), most), speed)
    }

    /// The velocity of a missile after `msec`. `to` is the way from the missile to
    /// its target, and `target` is the velocity of the target. The missile keeps its
    /// speed. There is none when the missile does not see the target.
    pub fn steered(&self, vel: Vec3, (to, target): (Vec3, Vec3), msec: u32) -> Option<Vec3> {
        let (speed, far) = (length(vel), length(to));
        if speed <= 0.0 || far <= 0.0 {
            return Some(vel);
        }
        let (nose, sight) = (scale(vel, 1.0 / speed), scale(to, 1.0 / far));
        if between(nose, sight) > self.seeker_deg {
            return None;
        }
        let seconds = msec as f32 / 1_000.0;
        let closing = sub(vel, target);
        let wanted = match self.pursuit {
            Pursuit::Lead => mad(to, meeting(to, target, speed), target),
            // The direction to a target that gets away does not say where it goes.
            Pursuit::Proportional if dot(closing, sight) > 0.0 => {
                // How fast the direction to the target turns.
                let swing = scale(cross(closing, to), 1.0 / (far * far));
                mad(nose, self.gain * seconds, cross(swing, nose))
            }
            Pursuit::Pure | Pursuit::Proportional => sight,
        };
        let way = towards(nose, wanted, self.turn_deg_s * seconds);
        Some(scale(way, speed))
    }
}

/// The direction `nose` turned towards `wanted`, by `most_deg` at most.
fn towards(nose: Vec3, wanted: Vec3, most_deg: f32) -> Vec3 {
    let along = dot(nose, wanted);
    let aside = mad(wanted, -along, nose);
    let far = length(aside);
    if far <= 0.0 {
        return nose;
    }
    let angle = atan2_deg(far, along);
    let (sin, cos) = sin_cos_deg(if angle < most_deg { angle } else { most_deg });
    let way = add(scale(nose, cos), scale(aside, sin / far));
    scale(way, 1.0 / fmax(length(way), f32::MIN_POSITIVE))
}

/// The angle between two directions in degrees.
fn between(a: Vec3, b: Vec3) -> f32 {
    atan2_deg(length(cross(a, b)), dot(a, b))
}

/// How a missile is turned that flies along `vel`.
pub fn along(vel: Vec3) -> DetQuat {
    let flat = (vel[0] * vel[0] + vel[1] * vel[1]).sqrt();
    turned([atan2_deg(vel[1], vel[0]), atan2_deg(vel[2], flat), 0.0])
}

/// Where somebody has to aim so that a shot meets a target, as the way from the gun. `to` is the
/// way to the target, and `away` is its velocity seen from the gun. There is none when the shot
/// is gone before it gets there.
pub fn lead(to: Vec3, away: Vec3, shot: &ShotDef) -> Option<Vec3> {
    let seconds = meeting(to, away, shot.record.speed_m_s);
    let life_s = shot.record.life_ms as f32 / 1_000.0;
    (seconds <= life_s).then(|| mad(to, seconds, away))
}

/// How long something with the speed `speed` flies until it meets a target that is
/// at `to` and moves away with `away`. What never gets there takes as long as to a
/// target that stands still.
pub fn meeting(to: Vec3, away: Vec3, speed: f32) -> f32 {
    let speed = fmax(speed, 1.0);
    let straight = length(to) / speed;
    let a = dot(away, away) - speed * speed;
    let b = dot(to, away);
    let c = dot(to, to);
    let root = b * b - a * c;
    if a >= 0.0 || root < 0.0 {
        return straight;
    }
    // It is faster than the target, so exactly one time is positive.
    (-b - root.sqrt()) / a
}

fn length(way: Vec3) -> f32 {
    dot(way, way).sqrt()
}
