//! Creatures that characters ride.
//!
//! A mount stays a creature. The simulation moves it as it moves every other
//! creature, and it keeps its sheet and its mind. This module only says how fast
//! it goes and which way it looks while a player steers it ([`MountDef::ride`]).

use collision::trig::atan2_deg;
use record_types::{FieldError, FromRecord, Value, join};
use sim_core::math::{fclamp, fmax, fmin};
use sim_core::{DetQuat, InternId};
use sim_world::craft::{ControlFrame, CraftStats, Load, MODEL_BYTES, vehicle_buttons};

use crate::catalog::{VehicleDef, turned, with_seats};
use crate::records::{
    ArmourClass, DisabledBy, Legs, MountRecord, ShieldSides, TuningRecord, VehicleRecord,
};

/// A creature that is this much faster than a gait uses the next one, in metres
/// per second.
const NEXT_GAIT_M_S: f32 = 0.1;

/// How much slower than it wants to be a creature can go before it gives up its
/// speed, in metres per second. Something is in its way then.
const HELD_BACK_M_S: f32 = 1.5;

/// The kinds of places that make no sense on a creature.
const NOT_ON_CREATURES: [&str; 5] = ["dock", "breach", "ramp", "pod", "weapon"];

/// The largest value of [`ControlFrame::translate`].
const FULL_TRANSLATE: f32 = 127.0;
/// The largest value of [`ControlFrame::rotate`].
const FULL_ROTATE: f32 = 32_767.0;

/// A checked gait, in the order of their speeds.
#[derive(Debug, Clone, PartialEq)]
pub struct Gait {
    /// The name of the gait in the record.
    pub name: String,
    /// Metres per second.
    pub speed: f32,
    /// How long the creature can go like this. None never tires it.
    pub stamina_s: Option<f32>,
    /// Degrees per second.
    pub turn: f32,
    pub legs: Legs,
}

/// A checked mount.
#[derive(Debug, Clone, PartialEq)]
pub struct MountDef {
    pub record: MountRecord,
    /// From the slowest to the fastest.
    pub gaits: Vec<Gait>,
    /// The seats of the creature, in the form that vehicles have them. The middle
    /// of this vehicle is on the ground between the creature's feet, and it has
    /// no hull.
    pub seats: VehicleDef,
}

/// How much the parts and the cargo of a creature change what it can do. 1 changes nothing.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Gear {
    /// The speed of the gaits that never tire the creature.
    pub speed: f32,
    /// The speed of the gaits that tire it.
    pub charge: f32,
    pub accel: f32,
    pub brake: f32,
    pub turn: f32,
}

impl Default for Gear {
    fn default() -> Self {
        Self {
            speed: 1.0,
            charge: 1.0,
            accel: 1.0,
            brake: 1.0,
            turn: 1.0,
        }
    }
}

impl Gear {
    fn speed_of(&self, gait: &Gait) -> f32 {
        gait.speed
            * match gait.stamina_s {
                Some(_) => self.charge,
                None => self.speed,
            }
    }
}

/// What a creature that somebody rides keeps from one tick to the next. It is in
/// `CraftBody::model`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Riding {
    /// Whether a player steers the creature. Otherwise its own mind moves it.
    pub steered: bool,
    /// Where it looks, in degrees to the left of the X axis.
    pub heading: f32,
    /// How fast it should go now, in metres per second. It is negative backwards.
    pub speed: f32,
    /// How much of its stamina is left, from 0 to 1.
    pub stamina: f32,
    /// Whether it is out of breath, which lasts until it has rested for a while.
    pub winded: bool,
    /// The place of the gait in [`MountDef::gaits`].
    pub gait: u8,
}

impl Default for Riding {
    fn default() -> Self {
        Self {
            steered: false,
            heading: 0.0,
            speed: 0.0,
            stamina: 1.0,
            winded: false,
            gait: 0,
        }
    }
}

/// The first byte of a creature that has the bytes of [`Riding`]. A creature that
/// nobody has ridden yet has a 0 there.
const KNOWN: u8 = 1 << 7;
const STEERED: u8 = 1 << 0;
const WINDED: u8 = 1 << 1;

impl Riding {
    pub fn read(bytes: &[u8; MODEL_BYTES]) -> Self {
        let number = |at: usize| {
            f32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
        };
        let numbers = [number(2), number(6), number(10)];
        let [heading, speed, stamina] = numbers;
        // Numbers from a damaged save or packet count for nothing.
        if bytes[0] & KNOWN == 0 || !numbers.iter().all(|number| number.is_finite()) {
            return Self::default();
        }
        Self {
            steered: bytes[0] & STEERED != 0,
            winded: bytes[0] & WINDED != 0,
            gait: bytes[1],
            heading,
            speed,
            stamina: fclamp(stamina, 0.0, 1.0),
        }
    }

    pub fn write(&self, bytes: &mut [u8; MODEL_BYTES]) {
        let flag = |is: bool, bit: u8| if is { bit } else { 0 };
        bytes[0] = KNOWN | flag(self.steered, STEERED) | flag(self.winded, WINDED);
        bytes[1] = self.gait;
        for (at, value) in [(2, self.heading), (6, self.speed), (10, self.stamina)] {
            bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
        }
    }
}

/// Where the front of `rot` points, in degrees to the left of the X axis.
pub fn heading_of(rot: DetQuat) -> f32 {
    let [x, y, _] = rot.turn_f32([1.0, 0.0, 0.0]);
    atan2_deg(y, x)
}

impl MountDef {
    pub(crate) fn read(id: InternId, name: &str, value: &Value) -> Result<Self, FieldError> {
        let record = MountRecord::read(value, "")?;
        let positive = |path: String, value: f32| {
            (value > 0.0).then_some(()).ok_or_else(|| {
                FieldError::new(path, format!("it is {value} and must be more than 0"))
            })
        };
        for size in record.size_m {
            positive("size_m".into(), size)?;
        }
        for (field, value) in [
            ("turn_deg_s", record.turn_deg_s),
            ("accel_m_s2", record.accel_m_s2),
            ("brake_m_s2", record.brake_m_s2),
            ("rest_s", record.rest_s),
            ("mass_kg", record.mass_kg),
        ] {
            positive(field.into(), value)?;
        }
        if record.creatures.is_empty() {
            return Err(FieldError::new(
                "creatures",
                "the record is for no creature, because the list is empty",
            ));
        }
        let gaits = gaits(&record)?;
        if record.seats.is_empty() {
            return Err(FieldError::new("seats", "nobody can ride without a seat"));
        }
        for (name, hardpoint) in &record.hardpoints {
            let kinds = hardpoint.kinds.iter().map(String::as_str);
            if let Some(kind) = kinds
                .into_iter()
                .find(|kind| NOT_ON_CREATURES.contains(kind))
            {
                return Err(FieldError::new(
                    join(&join("hardpoints", name), "kinds"),
                    format!("a creature cannot have a place for a `{kind}`"),
                ));
            }
        }
        let [long, wide, high] = record.size_m;
        let mut seats = with_seats(
            id,
            name,
            VehicleRecord {
                name: record.name.clone(),
                model: None,
                model_at: [0.0; 3],
                model_turn_deg: [0.0; 3],
                mass_kg: record.mass_kg,
                hull: Vec::new(),
                outside: Vec::new(),
                collision: Vec::new(),
                inside: None,
                tuning: TuningRecord {
                    air: None,
                    vacuum: None,
                    water: None,
                },
                wheels: Default::default(),
                path: None,
                hull_points: 0,
                least_hull_points: 0,
                armour: ArmourClass::Light,
                shield_sides: ShieldSides::FrontRear,
                disabled_by: DisabledBy::Hull,
                sensors_m: 0.0,
                signature: 1.0,
                repairs_docked: false,
                workshop_m: None,
                seats: record.seats.clone(),
                hardpoints: record.hardpoints.clone(),
                loadout: record.loadout.clone(),
                max_mass_kg: record.max_mass_kg,
                on_disconnect: crate::records::DisconnectPolicy::Wait,
                disconnect_by: None,
                autopilot: None,
                helmsman: None,
                despawn_after_s: 0,
                breaks_up_ms: None,
                adrift: None,
                engine_sound: None,
                breaks_up_sound: None,
                breaks_up_empty: false,
                spared: false,
                scripts: Default::default(),
            },
            (
                [-long * 0.5, -wide * 0.5, 0.0],
                [long * 0.5, wide * 0.5, high],
            ),
        )?;
        // Shots hit the creature and not what it carries.
        seats.targets.clear();
        Ok(Self {
            record,
            gaits,
            seats,
        })
    }

    /// Whether the creature can have parts, such as a saddle.
    pub fn has_places(&self) -> bool {
        !self.seats.hardpoints.is_empty()
    }

    /// How much its parts and its cargo change what the creature can do. `stats` are its numbers
    /// with them, from [`VehicleCatalog::stats`]. A creature without places for parts has none.
    ///
    /// [`VehicleCatalog::stats`]: crate::VehicleCatalog::stats
    pub fn gear(&self, stats: Option<&CraftStats>) -> Gear {
        let Some(now) = stats else {
            return Gear::default();
        };
        let own = self.stats();
        let times = |now: f32, own: f32| if own > 0.0 { now / own } else { 1.0 };
        let crew = if now.load.crew > 0.0 {
            now.load.crew
        } else {
            1.0
        };
        Gear {
            speed: times(now.top_speed, own.top_speed),
            charge: times(now.boost_speed, own.boost_speed),
            accel: times(now.thrust[0], own.thrust[0]),
            brake: times(now.thrust[1], own.thrust[1]),
            // The skill of a rider does not change how a creature turns.
            turn: times(now.turn[1], own.turn[1]) / crew,
        }
    }

    /// What the creature can do, for the view and for the player's controls.
    pub fn stats(&self) -> CraftStats {
        let tireless = self
            .fastest(false)
            .map_or(0.0, |gait| self.gaits[gait].speed);
        let fastest = self
            .fastest(true)
            .map_or(0.0, |gait| self.gaits[gait].speed);
        let radians = std::f32::consts::PI / 180.0;
        CraftStats {
            mass_kg: self.record.mass_kg,
            thrust: [
                self.record.accel_m_s2,
                self.record.brake_m_s2,
                0.0,
                0.0,
                0.0,
                0.0,
            ],
            turn: [0.0, self.record.turn_deg_s * radians, 0.0],
            pull: [0.0; 2],
            top_speed: tireless,
            boost_speed: if fastest > tireless { fastest } else { 0.0 },
            load: Load::default(),
        }
    }

    /// The fastest gait, or the fastest one that does not tire the creature.
    fn fastest(&self, tiring: bool) -> Option<usize> {
        (self.gaits.iter()).rposition(|gait| tiring || gait.stamina_s.is_none())
    }

    /// The gait of a creature with the parts `gear` that goes this fast.
    fn gait_at(&self, speed: f32, gear: &Gear) -> usize {
        (self.gaits.iter())
            .position(|gait| speed.abs() <= gear.speed_of(gait) + NEXT_GAIT_M_S)
            .unwrap_or(self.gaits.len() - 1)
    }

    /// The next `msec` milliseconds of a creature that looks along `heading` and
    /// goes `speed` metres per second that way. `control` has what the player
    /// wants who steers it. A creature without such a player goes where its own
    /// mind wants, and gets its breath back.
    ///
    /// The throttle goes up to the fastest gait that does not tire the creature,
    /// the boost to the fastest one, and the brake holds it at its slowest gait.
    /// `recovered` is the share of its stamina that a creature that was out of breath
    /// needs before it can go fast again. `gear` is what its parts change.
    pub fn ride(
        &self,
        before: Riding,
        (heading, speed): (f32, f32),
        control: Option<&ControlFrame>,
        (gear, recovered): (&Gear, f32),
        msec: u32,
    ) -> Riding {
        let dt = msec as f32 / 1_000.0;
        let mut now = before;
        if !before.steered || control.is_none() {
            (now.heading, now.speed) = (heading, speed);
        }
        now.steered = control.is_some();
        if let Some(control) = control {
            // Something stops the creature, such as a wall.
            let most = speed.abs() + HELD_BACK_M_S;
            now.speed = fclamp(now.speed, -most, most);
            let pressed = |button: u16| control.buttons & button != 0;
            let throttle = f32::from(control.translate[0]) / FULL_TRANSLATE;
            let tiring = pressed(vehicle_buttons::BOOST) && !now.winded;
            let most = match self.fastest(tiring) {
                _ if pressed(vehicle_buttons::BRAKE) => gear.speed_of(&self.gaits[0]),
                Some(gait) => gear.speed_of(&self.gaits[gait]),
                None => 0.0,
            };
            let aim = if throttle >= 0.0 {
                throttle * most
            } else {
                throttle * self.record.reverse_m_s * gear.speed
            };
            let faster = aim * now.speed >= 0.0 && aim.abs() > now.speed.abs();
            let push = if faster {
                self.record.accel_m_s2 * gear.accel
            } else {
                self.record.brake_m_s2 * gear.brake
            };
            now.speed += fclamp(aim - now.speed, -push * dt, push * dt);
            let turn = self.gaits[self.gait_at(now.speed, gear)].turn * gear.turn;
            let steering = f32::from(control.rotate[1]) / FULL_ROTATE;
            now.heading = within(now.heading + steering * turn * dt);
        }
        let gait = self.gait_at(now.speed, gear);
        now.gait = u8::try_from(gait).unwrap_or(u8::MAX);
        now.stamina = match self.gaits[gait].stamina_s {
            Some(lasts) => fmax(now.stamina - dt / lasts, 0.0),
            None => fmin(now.stamina + dt / self.record.rest_s, 1.0),
        };
        now.winded = if now.winded {
            now.stamina < recovered
        } else {
            now.stamina <= 0.0
        };
        now
    }

    /// Whether the legs run in the gait of `riding`.
    pub fn runs(&self, riding: &Riding) -> bool {
        (self.gaits.get(usize::from(riding.gait))).is_some_and(|gait| gait.legs == Legs::Run)
    }

    /// How a creature stands that looks along `heading`.
    pub fn facing(heading: f32) -> DetQuat {
        turned([heading, 0.0, 0.0])
    }
}

/// `degrees` from -180 to 180.
fn within(degrees: f32) -> f32 {
    if degrees > 180.0 {
        degrees - 360.0
    } else if degrees < -180.0 {
        degrees + 360.0
    } else {
        degrees
    }
}

/// The gaits of `record`, from the slowest to the fastest.
fn gaits(record: &MountRecord) -> Result<Vec<Gait>, FieldError> {
    let mut gaits = Vec::with_capacity(record.gaits.len());
    for (name, gait) in &record.gaits {
        let path = |field: &str| join(&join("gaits", name), field);
        let most = rules::vehicles::limits::MOUNT_M_S;
        if gait.speed_m_s <= 0.0 || gait.speed_m_s > most {
            return Err(FieldError::new(
                path("speed_m_s"),
                format!(
                    "it is {}, and it can be up to {most} and must be more than 0",
                    gait.speed_m_s
                ),
            ));
        }
        for (field, value) in [
            ("stamina_s", gait.stamina_s),
            ("turn_deg_s", gait.turn_deg_s),
        ] {
            if let Some(value) = value.filter(|value| *value <= 0.0) {
                return Err(FieldError::new(
                    path(field),
                    format!("it is {value} and must be more than 0"),
                ));
            }
        }
        gaits.push(Gait {
            name: name.clone(),
            speed: gait.speed_m_s,
            stamina_s: gait.stamina_s,
            turn: gait.turn_deg_s.unwrap_or(record.turn_deg_s),
            legs: gait.legs.unwrap_or(Legs::Run),
        });
    }
    gaits.sort_by(|a, b| a.speed.total_cmp(&b.speed));
    if gaits.iter().all(|gait| gait.stamina_s.is_some()) {
        return Err(FieldError::new(
            "gaits",
            "one gait has to be without `stamina_s`, or a tired creature could not move",
        ));
    }
    if let Some(slowest) = gaits.first_mut()
        && record.gaits[&slowest.name].legs.is_none()
    {
        slowest.legs = Legs::Walk;
    }
    Ok(gaits)
}
