//! The vehicles, the parts and the ways to move of a game with its mods.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::sync::Arc;

use collision::BoxTree;
use collision::box_tree::EXTENSION;
use record_types::{CatalogError, FieldError, FromRecord, Value, join, listed};
use sim_core::math::{fmax, fmin};
use sim_core::{DetQuat, InternId, Medium, PartInstanceId};
use sim_world::craft::{
    CraftBody, CraftState, CraftStats, CraftSystems, MAX_PARTS, MAX_SEATS, RigidState, SeatState,
    Seats,
};

use crate::fitting::{LoadoutDef, Misfit, PartNames, fitted};
use crate::handling::{HandlingModel, ModelKey, Moving, VehicleModels};
use crate::hull::HitBox;
use crate::mount::MountDef;
use crate::path::PathDef;
use crate::pilot::PilotModel;
use crate::power::{ActiveDef, BALANCED, DELTAS, PartRules};
use crate::records::{
    DAMAGE_TYPE, DamageTypeRecord, DisabledBy, DisconnectPolicy, FORMATION, FormationRecord,
    GUIDANCE, GUNNER, GuidanceRecord, HANDLING, HardpointRecord, LOADOUT, MOUNT, ModelRecord, PART,
    PATH, PILOT, PartRecord, SHOT, SeatKind, SeatRecord, ShotRecord, TURRET, VEHICLE,
    VehicleRecord,
};
use crate::sensors::{PlainSensors, SensorRules};
use crate::turret::GunnerDef;
use crate::wheels::{WheelDef, in_line, wheels};

/// The channel that steers a craft.
const FLIGHT: &str = "flight";

/// The channel that fires the guns of a craft. Its number is the group of guns.
const WEAPON: &str = "weapon";

/// The kind of a hardpoint for a gun, and of a part that fires.
pub const GUN: &str = "weapon";

/// The kind of a hardpoint for a shield generator, and of the generator.
pub const SHIELD: &str = "shield";

/// The most damage types that the records of a game can have.
const MOST_DAMAGE_TYPES: usize = 32;

/// How far from the hull the exits of a seat are that has none in its record.
const STEP_OUT_M: f32 = 0.6;

/// The number of media, and thus of tunings that a vehicle can have.
const MEDIA: usize = 3;

/// The largest size of a part and of a hardpoint.
const MOST_SIZE: u8 = 5;

/// The most power that one part can make or use.
const MOST_POWER: i32 = 10_000;

/// How small the model of a part can be drawn, as a share of its size. It can be as
/// many times larger.
const LEAST_SCALE: f32 = 0.01;

/// The most heat that one part can make in a second, in percent of what it can take.
const MOST_HEAT_PER_S: f32 = 1_000.0;

/// How many spheres stand in for one box of a hull along one side at most.
const MOST_BUMPERS: usize = 8;

/// A seat, in the order of [`Seats`].
#[derive(Debug, Clone, PartialEq)]
pub struct SeatDef {
    /// The name of the seat in the record.
    pub name: String,
    pub record: SeatRecord,
}

impl SeatDef {
    /// Whether the seat controls `channel`, such as `flight`. A channel can have
    /// a number, as in `weapon.0`.
    pub fn controls(&self, channel: &str) -> bool {
        (self.record.channels.iter()).any(|own| named(own).0 == channel)
    }

    /// The groups of guns that the seat fires. The attack button is for the first
    /// one, and the button of the other attack is for the second one.
    pub fn guns(&self) -> impl Iterator<Item = u8> {
        (self.record.channels.iter())
            .map(|own| named(own))
            .filter(|(own, _)| *own == WEAPON)
            .map(|(_, group)| group)
    }

    /// Whether a character in the seat can steer the vehicle.
    pub fn steers(&self) -> bool {
        self.controls(FLIGHT)
    }

    /// Whether nobody can enter the seat. The simulation does not know yet who
    /// belongs to a faction, and no script is asked, so a seat with either is
    /// shut like a locked one.
    pub fn is_shut(&self) -> bool {
        self.record.locked || self.record.faction.is_some() || self.record.check.is_some()
    }
}

/// The name of a channel and its number. `weapons.0` is the same as `weapon.0`,
/// and a channel without a number has the number 0.
fn named(channel: &str) -> (&str, u8) {
    let (name, number) = channel.split_once('.').unwrap_or((channel, "0"));
    let name = if name == "weapons" { WEAPON } else { name };
    (name, number.parse().unwrap_or(0))
}

/// A hardpoint, in the order of the record.
#[derive(Debug, Clone, PartialEq)]
pub struct HardpointDef {
    /// The name of the hardpoint in the record.
    pub name: String,
    pub id: InternId,
    pub record: HardpointRecord,
}

/// A checked vehicle.
#[derive(Debug, Clone, PartialEq)]
pub struct VehicleDef {
    pub id: InternId,
    /// The id of the record as a text.
    pub name: String,
    pub record: VehicleRecord,
    pub seats: Vec<SeatDef>,
    pub hardpoints: Vec<HardpointDef>,
    /// The wheels, in the alphabetical order of their names.
    pub wheels: Vec<WheelDef>,
    /// Whether the wheels stand in one line, first across the vehicle and then
    /// along it. The wheels of a motorcycle stand in a line along it. Such wheels
    /// do not hold the vehicle upright.
    pub in_line: [bool; 2],
    /// The path that the vehicle follows, or none.
    pub path: InternId,
    tuning: [InternId; MEDIA],
    /// The corners of the box around the whole hull, in metres from the middle
    /// of the vehicle and along its axes.
    pub bounds: ([f32; 3], [f32; 3]),
    /// How far the middle is above level ground when the vehicle rests there. It
    /// is 0 for one that does not stand or float over the ground.
    pub rest_height: f32,
    /// The spheres that stand in for the hull when it runs into a level.
    pub bumpers: Vec<Bumper>,
    /// The boxes of the hull. Shots and other vehicles meet them.
    pub(crate) hull: Vec<HitBox>,
    /// The baked shape of a large vehicle. When there is one, shots and other
    /// vehicles meet it, and not `hull`.
    pub shapes: Vec<Arc<BoxTree>>,
    /// The boxes of the parts that a shot can hit, each with the place of its
    /// hardpoint in the list.
    pub(crate) targets: Vec<(usize, HitBox)>,
    /// How far from the middle of the vehicle the furthest of these boxes goes,
    /// in metres.
    pub reach: f32,
}

/// A sphere of a hull, in metres and along the axes of the vehicle.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bumper {
    pub at: [f32; 3],
    pub radius: f32,
}

impl VehicleDef {
    /// The handling record for `medium`. A vehicle that cannot move in it has
    /// none.
    pub fn tuning(&self, medium: Medium) -> InternId {
        self.tuning[medium as usize]
    }

    /// Whether the vehicle cannot move in any medium, as a station.
    pub fn is_fixed(&self) -> bool {
        self.tuning.iter().all(|tuning| *tuning == InternId::NONE)
    }

    /// The seat that steers the vehicle now: the first one in the record's order
    /// that has somebody in it. The copilot thus takes over when the pilot
    /// leaves.
    pub fn steering(&self, seats: &Seats) -> Option<usize> {
        (self.seats.iter().zip(&seats.0))
            .position(|(seat, state)| seat.controls(FLIGHT) && state.occupant.is_some())
    }

    /// The seat that an AI pilot flies from: the first one that steers.
    pub fn pilot_seat(&self) -> Option<usize> {
        self.seats.iter().position(|seat| seat.controls(FLIGHT))
    }

    /// Where a character can stand after it left the seat `nth`, in metres from
    /// the middle of the vehicle. After the exits of the record come the left
    /// side of the hull, the right side, the rear and the top.
    pub fn exits(&self, nth: usize) -> Vec<[f32; 3]> {
        let Some(seat) = self.seats.get(nth) else {
            return Vec::new();
        };
        let ([x, y, _], (low, high)) = (seat.record.at, self.bounds);
        // Wheels and legs reach further down than the hull.
        let ground = fmin(low[2], -self.rest_height);
        let around = [
            [x, high[1] + STEP_OUT_M, ground],
            [x, low[1] - STEP_OUT_M, ground],
            [low[0] - STEP_OUT_M, y, ground],
            [x, y, high[2]],
        ];
        [seat.record.exits.as_slice(), &around].concat()
    }

    /// Where a character can stand inside of the vehicle after it left the seat
    /// `nth`: at the exits of the record, or else in the place of the seat.
    pub fn exits_inside(&self, nth: usize) -> Vec<[f32; 3]> {
        self.seats.get(nth).map_or_else(Vec::new, |seat| {
            [seat.record.exits.as_slice(), &[seat.record.at]].concat()
        })
    }

    /// Whether a character at `from` is close enough to get into the seat `nth`: to
    /// the hull, to the seat or to one of its exits. `body` is where the vehicle is,
    /// and `reach` is in metres.
    pub fn in_reach(&self, nth: usize, body: &RigidState, from: [f32; 3], reach: f32) -> bool {
        let middle = body.pos.metres_f32();
        let way = std::array::from_fn(|axis| from[axis] - middle[axis]);
        if self.holds(body.rot.inverse().turn_f32(way), reach) {
            return true;
        }
        let seat = self.seats.get(nth).map(|seat| seat.record.at);
        seat.into_iter().chain(self.exits(nth)).any(|place| {
            let place = body.point(place);
            let way: [f32; 3] = std::array::from_fn(|axis| place[axis] as f32 - from[axis]);
            way.iter().map(|part| part * part).sum::<f32>() <= reach * reach
        })
    }

    /// The first seat of `kind`.
    pub fn seat_of(&self, kind: SeatKind) -> Option<usize> {
        self.seats.iter().position(|seat| seat.record.kind == kind)
    }
}

/// A checked part.
#[derive(Debug, Clone, PartialEq)]
pub struct PartDef {
    pub id: InternId,
    /// The id of the record as a text.
    pub name: String,
    pub record: PartRecord,
    /// What the part does when its key is pressed.
    pub active: Option<ActiveDef>,
    /// How hot the part gets in a second of work, in thousandths of what it can
    /// take.
    pub(crate) heat_per_s: u32,
}

/// A checked record of what a gun fires.
#[derive(Debug, Clone, PartialEq)]
pub struct ShotDef {
    pub id: InternId,
    /// The id of the record as a text.
    pub name: String,
    pub record: ShotRecord,
}

/// What a gun does, with everything that its records name.
#[derive(Debug, Clone, Copy)]
pub struct Gun<'a> {
    pub interval_ms: u16,
    pub shot: &'a ShotDef,
}

/// A checked handling record with its model.
#[derive(Clone)]
pub struct Tuning {
    pub id: InternId,
    /// The id of the record as a text.
    pub name: String,
    pub model: Arc<dyn HandlingModel>,
    /// In the order of the model's keys.
    pub numbers: Box<[f32]>,
}

impl fmt::Debug for Tuning {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Tuning")
            .field("name", &self.name)
            .field("model", &self.model.id())
            .field("numbers", &self.numbers)
            .finish()
    }
}

/// A checked record of an AI pilot with its model.
#[derive(Clone)]
pub struct PilotDef {
    pub id: InternId,
    /// The id of the record as a text.
    pub name: String,
    pub model: Arc<dyn PilotModel>,
    /// In the order of the model's keys.
    pub numbers: Box<[f32]>,
}

impl fmt::Debug for PilotDef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PilotDef")
            .field("name", &self.name)
            .field("model", &self.model.id())
            .field("numbers", &self.numbers)
            .finish()
    }
}

/// The files with baked collision, by the names that records use for them.
pub type Shapes = BTreeMap<String, Arc<BoxTree>>;

/// Reads files with baked collision. Each comes with the name that records use for
/// it. Every file that is broken is reported.
pub fn shapes<'a>(
    files: impl IntoIterator<Item = (&'a str, &'a [u8])>,
) -> Result<Shapes, Vec<CatalogError>> {
    let mut shapes = Shapes::new();
    let mut errors = Vec::new();
    for (name, file) in files {
        match BoxTree::read(file) {
            Ok(shape) => {
                shapes.insert(name.into(), Arc::new(shape));
            }
            Err(says) => errors.push(CatalogError {
                record: name.into(),
                field: FieldError::new("", says),
            }),
        }
    }
    if errors.is_empty() {
        Ok(shapes)
    } else {
        Err(errors)
    }
}

/// Every vehicle, part and tuning, by the number of its record.
#[derive(Debug, Clone, Default)]
pub struct VehicleCatalog {
    vehicles: BTreeMap<InternId, VehicleDef>,
    tunings: BTreeMap<InternId, Tuning>,
    parts: BTreeMap<InternId, PartDef>,
    loadouts: BTreeMap<InternId, LoadoutDef>,
    shots: BTreeMap<InternId, ShotDef>,
    damage_types: BTreeMap<InternId, DamageTypeRecord>,
    guidances: BTreeMap<InternId, GuidanceRecord>,
    pilots: BTreeMap<InternId, PilotDef>,
    gunners: BTreeMap<InternId, GunnerDef>,
    formations: BTreeMap<InternId, FormationRecord>,
    paths: BTreeMap<InternId, PathDef>,
    mounts: BTreeMap<InternId, MountDef>,
    /// The mount for each creature, by the name of the creature's template in
    /// small letters.
    ridden: BTreeMap<String, InternId>,
    sensors: Sensors,
}

/// The sensor rules of a build.
#[derive(Clone)]
struct Sensors(Arc<dyn SensorRules>);

impl Default for Sensors {
    fn default() -> Self {
        Self(Arc::new(PlainSensors))
    }
}

impl fmt::Debug for Sensors {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Sensors")
    }
}

impl VehicleCatalog {
    /// Reads and checks `records`, which are the ids and the merged fields. The
    /// records of other kinds are left out. Every wrong record is reported, and
    /// not only the first one.
    pub fn build<'a>(
        records: impl IntoIterator<Item = (&'a str, &'a Value)>,
        models: &VehicleModels,
        shapes: &Shapes,
    ) -> Result<Self, Vec<CatalogError>> {
        let mut catalog = Self::default();
        if let Some(sensors) = &models.sensors {
            catalog.sensors = Sensors(Arc::clone(sensors));
        }
        let mut errors = Vec::new();
        let mut names: BTreeMap<InternId, &str> = BTreeMap::new();
        let mut wrong = BTreeSet::new();
        for (name, value) in records {
            let kind = (name.split_once(':'))
                .and_then(|(_, path)| path.split_once('/'))
                .map_or("", |(kind, _)| kind);
            let id = InternId::of(name);
            if let Some(other) = names.insert(id, name).filter(|other| *other != name) {
                errors.push(CatalogError {
                    record: name.to_string(),
                    field: FieldError::new(
                        "",
                        format!("its name gets the same number as `{other}`. Give it another name"),
                    ),
                });
                continue;
            }
            let read = match kind {
                VEHICLE => vehicle(id, name, value, shapes).map(|vehicle| {
                    catalog.vehicles.insert(id, vehicle);
                }),
                HANDLING => tuning(id, name, value, models).map(|tuning| {
                    catalog.tunings.insert(id, tuning);
                }),
                PART => part(id, name, value).map(|part| {
                    catalog.parts.insert(id, part);
                }),
                PILOT => pilot(id, name, value, models).map(|pilot| {
                    catalog.pilots.insert(id, pilot);
                }),
                GUNNER => GunnerDef::read(id, name, value, &models.policies).map(|gunner| {
                    catalog.gunners.insert(id, gunner);
                }),
                FORMATION => FormationRecord::checked(value).map(|formation| {
                    catalog.formations.insert(id, formation);
                }),
                SHOT => shot(id, name, value).map(|shot| {
                    catalog.shots.insert(id, shot);
                }),
                DAMAGE_TYPE => DamageTypeRecord::read(value, "").map(|kind| {
                    catalog.damage_types.insert(id, kind);
                }),
                GUIDANCE => GuidanceRecord::checked(value).map(|guidance| {
                    catalog.guidances.insert(id, guidance);
                }),
                PATH => PathDef::read(id, name, value).map(|path| {
                    catalog.paths.insert(id, path);
                }),
                LOADOUT => LoadoutDef::read(id, name, value).map(|loadout| {
                    catalog.loadouts.insert(id, loadout);
                }),
                MOUNT => MountDef::read(id, name, value).map(|mount| {
                    catalog.mounts.insert(id, mount);
                }),
                _ => Ok(()),
            };
            if let Err(field) = read {
                wrong.insert(id);
                errors.push(CatalogError {
                    record: name.to_string(),
                    field,
                });
            }
        }
        if catalog.damage_types.len() > MOST_DAMAGE_TYPES {
            let last = (names.iter())
                .filter(|(id, _)| catalog.damage_types.contains_key(id))
                .map(|(_, name)| *name)
                .max();
            errors.push(CatalogError {
                record: last.unwrap_or_default().to_string(),
                field: FieldError::new(
                    "",
                    format!(
                        "there are {} damage types, and a game can have {MOST_DAMAGE_TYPES}",
                        catalog.damage_types.len()
                    ),
                ),
            });
        }
        errors.extend(catalog.name_the_ridden());
        errors.extend(catalog.loose_ends(&wrong));
        if errors.is_empty() {
            catalog.find_rest_heights();
            Ok(catalog)
        } else {
            errors.sort_by(|a, b| a.record.cmp(&b.record));
            Err(errors)
        }
    }

    fn find_rest_heights(&mut self) {
        for vehicle in self.vehicles.values_mut() {
            let tuning = self.tunings.get(&vehicle.tuning(Medium::Air));
            let height =
                tuning.and_then(|tuning| tuning.model.rest_height(&tuning.numbers, vehicle));
            vehicle.rest_height = height.unwrap_or(0.0);
        }
    }

    /// Finds the mount of each creature. A creature can have only one.
    fn name_the_ridden(&mut self) -> Vec<CatalogError> {
        let mut errors = Vec::new();
        for (id, mount) in &self.mounts {
            for creature in &mount.record.creatures {
                let creature = creature.trim().to_ascii_lowercase();
                let before = self.ridden.insert(creature.clone(), *id);
                if let Some(other) = before.and_then(|other| self.mounts.get(&other)) {
                    errors.push(CatalogError {
                        record: mount.seats.name.clone(),
                        field: FieldError::new(
                            "creatures",
                            format!("`{creature}` is in `{}` already", other.seats.name),
                        ),
                    });
                }
            }
        }
        errors
    }

    /// The names in vehicles that lead to no record, and the parts that do not
    /// fit. The records in `faulty` exist and are left out, because each of them
    /// has a message of its own already.
    fn loose_ends(&self, faulty: &BTreeSet<InternId>) -> Vec<CatalogError> {
        let mut errors = Vec::new();
        let there = |id: InternId, known: bool| known || faulty.contains(&id);
        // Whether the part that does not fit is one of the records with a mistake.
        let is_faulty = |parts: &PartNames, misfit: &Misfit| {
            let part = parts.get(&misfit.hardpoint).map(|part| InternId::of(part));
            part.is_some_and(|part| faulty.contains(&part))
        };
        for part in self.parts.values() {
            let Some(gun) = &part.record.gun else {
                continue;
            };
            let id = InternId::of(&gun.shot);
            if !there(id, self.shots.contains_key(&id)) {
                errors.push(CatalogError {
                    record: part.name.clone(),
                    field: FieldError::new(
                        "gun.shot",
                        format!("there is no shot record `{}`", gun.shot),
                    ),
                });
            }
        }
        for shot in self.shots.values() {
            let mut wrong = |field: &str, says: String| {
                errors.push(CatalogError {
                    record: shot.name.clone(),
                    field: FieldError::new(field, says),
                });
            };
            if let Some(kind) = &shot.record.damage_type {
                let id = InternId::of(kind);
                if !there(id, self.damage_types.contains_key(&id)) {
                    wrong(
                        "damage_type",
                        format!("there is no damage type record `{kind}`"),
                    );
                }
            }
            if let Some(guidance) = &shot.record.guidance {
                let id = InternId::of(guidance);
                if !there(id, self.guidances.contains_key(&id)) {
                    wrong(
                        "guidance",
                        format!("there is no guidance record `{guidance}`"),
                    );
                }
            }
        }
        for vehicle in self.vehicles.values() {
            let mut wrong = |path: String, says: String| {
                errors.push(CatalogError {
                    record: vehicle.name.clone(),
                    field: FieldError::new(path, says),
                });
            };
            for (_, medium, name) in vehicle.record.tuning.of_media() {
                let Some(name) = name else { continue };
                let id = InternId::of(name);
                match self.tunings.get(&id) {
                    None if faulty.contains(&id) => {}
                    None => wrong(
                        format!("tuning.{medium}"),
                        format!("there is no handling record `{name}`"),
                    ),
                    Some(tuning) => {
                        if let Err((field, says)) = tuning.model.fits(vehicle) {
                            wrong(field.into(), says);
                        }
                    }
                }
            }
            if let Some(name) = &vehicle.record.path
                && !there(vehicle.path, self.paths.contains_key(&vehicle.path))
            {
                wrong("path".into(), format!("there is no path record `{name}`"));
            }
            if let Some(name) = &vehicle.record.autopilot {
                let id = InternId::of(name);
                if !there(id, self.pilots.contains_key(&id)) {
                    wrong(
                        "autopilot".into(),
                        format!("there is no pilot record `{name}`"),
                    );
                }
            }
            for seat in &vehicle.seats {
                let Some(name) = &seat.record.crew else {
                    continue;
                };
                let id = InternId::of(name);
                if !there(id, self.gunners.contains_key(&id)) {
                    wrong(
                        join(&join("seats", &seat.name), "crew"),
                        format!("there is no gunner record `{name}`"),
                    );
                }
            }
            for misfit in self.misfits(vehicle, &vehicle.record.loadout) {
                if !is_faulty(&vehicle.record.loadout, &misfit) {
                    wrong(place_of("loadout", &misfit), misfit.says);
                }
            }
        }
        for loadout in self.loadouts.values() {
            let mut wrong = |path: String, says: String| {
                errors.push(CatalogError {
                    record: loadout.name.clone(),
                    field: FieldError::new(path, says),
                });
            };
            let Some(vehicle) = self.vehicles.get(&loadout.vehicle) else {
                if !faulty.contains(&loadout.vehicle) {
                    let name = &loadout.record.vehicle;
                    wrong(
                        "vehicle".into(),
                        format!("there is no vehicle record `{name}`"),
                    );
                }
                continue;
            };
            for misfit in self.misfits(vehicle, &loadout.record.parts) {
                if !is_faulty(&loadout.record.parts, &misfit) {
                    wrong(place_of("parts", &misfit), misfit.says);
                }
            }
        }
        errors
    }

    pub fn is_empty(&self) -> bool {
        self.vehicles.is_empty()
            && self.tunings.is_empty()
            && self.parts.is_empty()
            && self.mounts.is_empty()
    }

    /// The mount with the record `id`.
    pub fn mount(&self, id: InternId) -> Option<&MountDef> {
        self.mounts.get(&id)
    }

    /// The mount that a creature with the template `creature` is.
    pub fn mount_of(&self, creature: &str) -> Option<&MountDef> {
        if self.ridden.is_empty() {
            return None;
        }
        let known = self.ridden.get(creature);
        self.mount(*known.or_else(|| self.ridden.get(&creature.trim().to_ascii_lowercase()))?)
    }

    pub fn mounts(&self) -> impl Iterator<Item = &MountDef> {
        self.mounts.values()
    }

    /// Whether the keys for left and right turn a craft with this body. Those of
    /// a ship push it to the side.
    pub fn side_keys_turn(&self, body: &CraftBody) -> bool {
        self.mounts.contains_key(&body.class)
            || (self.tuning(body.tuning)).is_some_and(|tuning| tuning.model.side_keys_turn())
    }

    /// What the part `id` fires, if it is a gun.
    pub fn gun(&self, id: InternId) -> Option<Gun<'_>> {
        let gun = self.part(id)?.record.gun.as_ref()?;
        Some(Gun {
            interval_ms: gun.interval_ms,
            shot: self.shot(InternId::of(&gun.shot))?,
        })
    }

    /// What the sensors of the crafts find.
    pub fn sensors(&self) -> &dyn SensorRules {
        &*self.sensors.0
    }

    pub fn pilot(&self, id: InternId) -> Option<&PilotDef> {
        self.pilots.get(&id)
    }

    pub fn pilots(&self) -> impl Iterator<Item = &PilotDef> {
        self.pilots.values()
    }

    pub fn gunner(&self, id: InternId) -> Option<&GunnerDef> {
        self.gunners.get(&id)
    }

    pub fn formation(&self, id: InternId) -> Option<&FormationRecord> {
        self.formations.get(&id)
    }

    pub fn shot(&self, id: InternId) -> Option<&ShotDef> {
        self.shots.get(&id)
    }

    /// The kind of damage that `shot` does.
    pub fn damage_type(&self, shot: &ShotDef) -> Option<&DamageTypeRecord> {
        let name = shot.record.damage_type.as_ref()?;
        self.damage_types.get(&InternId::of(name))
    }

    /// How `shot` follows a target, if it is a guided missile.
    pub fn guidance(&self, shot: &ShotDef) -> Option<&GuidanceRecord> {
        let name = shot.record.guidance.as_ref()?;
        self.guidances.get(&InternId::of(name))
    }

    /// The vehicle with the record `id`. A mount is one too, with seats and
    /// without a hull.
    pub fn vehicle(&self, id: InternId) -> Option<&VehicleDef> {
        (self.vehicles.get(&id)).or_else(|| self.mount(id).map(|mount| &mount.seats))
    }

    pub fn tuning(&self, id: InternId) -> Option<&Tuning> {
        self.tunings.get(&id)
    }

    pub fn part(&self, id: InternId) -> Option<&PartDef> {
        self.parts.get(&id)
    }

    /// Every part, by the number of its record.
    pub fn parts(&self) -> impl Iterator<Item = &PartDef> {
        self.parts.values()
    }

    pub fn loadout(&self, id: InternId) -> Option<&LoadoutDef> {
        self.loadouts.get(&id)
    }

    /// Every set of parts that has a record of its own.
    pub fn loadouts(&self) -> impl Iterator<Item = &LoadoutDef> {
        self.loadouts.values()
    }

    /// The path that `vehicle` follows.
    pub fn path(&self, vehicle: &VehicleDef) -> Option<&PathDef> {
        self.paths.get(&vehicle.path)
    }

    /// Every vehicle, without the mounts.
    pub fn vehicles(&self) -> impl Iterator<Item = &VehicleDef> {
        self.vehicles.values()
    }

    /// A new `vehicle` that stands still at `body`, with nobody in it and the
    /// parts of its record. `number` gives each part its permanent number.
    pub fn new_craft(
        &self,
        vehicle: &VehicleDef,
        body: RigidState,
        medium: Medium,
        number: impl FnMut() -> PartInstanceId,
    ) -> CraftState {
        self.craft_with((vehicle, &vehicle.record.loadout), body, medium, number)
    }

    /// [`Self::new_craft`] with other parts. They have to fit
    /// ([`Self::misfits`]).
    pub fn craft_with(
        &self,
        (vehicle, parts): (&VehicleDef, &PartNames),
        body: RigidState,
        medium: Medium,
        number: impl FnMut() -> PartInstanceId,
    ) -> CraftState {
        let parts = fitted(vehicle, parts, number);
        let has_systems = vehicle.record.hull_points > 0 || !vehicle.hardpoints.is_empty();
        let systems = has_systems.then(|| {
            let mut systems = CraftSystems {
                parts,
                hull: vehicle.record.hull_points,
                pips: BALANCED,
                ..CraftSystems::default()
            };
            let points = self.shield(&systems, &PartRules::default()).points;
            systems.shields[..vehicle.sides()].fill(points);
            systems
        });
        let seats: Vec<SeatState> = (0..vehicle.seats.len())
            .map(|nth| SeatState {
                aim: vehicle.first_aim(nth),
                ..SeatState::default()
            })
            .collect();
        let mut state = CraftState {
            body: Some(CraftBody::new(vehicle.id, vehicle.tuning(medium), body)),
            seats: (!seats.is_empty()).then_some(Seats(seats)),
            systems,
            stats: None,
            attached: None,
            pilot: None,
            missile: None,
        };
        let body = state.body.as_ref();
        state.stats =
            body.and_then(|body| self.stats(body, state.systems.as_ref(), &PartRules::default()));
        state
    }

    /// What moves on a craft with this body besides the body itself.
    pub fn moving(&self, body: &CraftBody) -> Moving {
        let known = self.vehicle(body.class).zip(self.tuning(body.tuning));
        known.map_or_else(Moving::default, |(vehicle, tuning)| {
            tuning.model.moving(body, &tuning.numbers, vehicle)
        })
    }

    /// What a craft with this body and these parts can do now: the numbers of its
    /// tuning, changed by its parts. A craft without a tuning has none.
    pub fn stats(
        &self,
        body: &CraftBody,
        systems: Option<&CraftSystems>,
        rules: &PartRules,
    ) -> Option<CraftStats> {
        if let Some(mount) = self.mount(body.class) {
            return Some(mount.stats());
        }
        let (vehicle, tuning) = (self.vehicle(body.class)?, self.tuning(body.tuning)?);
        let stats = tuning.model.stats(&tuning.numbers, vehicle);
        Some(match systems.filter(|systems| !systems.parts.is_empty()) {
            Some(systems) => self.tuned(vehicle, stats, systems, rules),
            None => stats,
        })
    }
}

/// The field of a record that a part which does not fit is in.
fn place_of(field: &str, misfit: &Misfit) -> String {
    if misfit.hardpoint.is_empty() {
        field.into()
    } else {
        join(field, &misfit.hardpoint)
    }
}

fn vehicle(
    id: InternId,
    name: &str,
    value: &Value,
    shapes: &Shapes,
) -> Result<VehicleDef, FieldError> {
    let record = VehicleRecord::read(value, "")?;
    let mut own = Vec::new();
    for (at, file) in record.collision.iter().enumerate() {
        let shape = shapes.get(file).ok_or_else(|| {
            FieldError::new(
                format!("collision[{at}]"),
                format!(
                    "there is no file `{file}`. `my_mod:collision/station` is the file `collision/station.{EXTENSION}` of the mod `my_mod`"
                ),
            )
        })?;
        own.push(shape.clone());
    }
    let bounds = bounds(&record, &own);
    let mut vehicle = with_seats(id, name, record, bounds)?;
    for shape in &own {
        let (least, most) = shape.bounds();
        let far: [f32; 3] = std::array::from_fn(|axis| fmax(most[axis], -least[axis]));
        let far = (far[0] * far[0] + far[1] * far[1] + far[2] * far[2]).sqrt();
        vehicle.reach = fmax(vehicle.reach, far);
    }
    vehicle.shapes = own;
    Ok(vehicle)
}

/// Checks `record`. `bounds` is the box around the vehicle.
pub(crate) fn with_seats(
    id: InternId,
    name: &str,
    record: VehicleRecord,
    bounds: ([f32; 3], [f32; 3]),
) -> Result<VehicleDef, FieldError> {
    let positive = |path: &str, value: f32| {
        (value > 0.0)
            .then_some(())
            .ok_or_else(|| FieldError::new(path, format!("it is {value} and must be more than 0")))
    };
    positive("mass_kg", record.mass_kg)?;
    for (at, hull) in record.hull.iter().enumerate() {
        for half in hull.half {
            positive(&format!("hull[{at}].half"), half)?;
        }
    }
    for (field, number) in [
        ("sensors_m", record.sensors_m),
        ("signature", record.signature),
    ] {
        if number < 0.0 {
            return Err(FieldError::new(
                field,
                format!("it is {number} and cannot be less than 0"),
            ));
        }
    }
    if record.hull_points < 0 {
        return Err(FieldError::new(
            "hull_points",
            "a hull cannot have fewer than 0 points",
        ));
    }
    let mut seats: Vec<SeatDef> = (record.seats.iter())
        .map(|(name, seat)| SeatDef {
            name: name.clone(),
            record: seat.clone(),
        })
        .collect();
    seats.sort_by(|a, b| (a.record.order, &a.name).cmp(&(b.record.order, &b.name)));
    if seats.len() > MAX_SEATS {
        return Err(FieldError::new(
            "seats",
            format!(
                "the vehicle has {} seats, and it can have {MAX_SEATS}",
                seats.len()
            ),
        ));
    }
    let mut hardpoints: Vec<HardpointDef> = (record.hardpoints.iter())
        .map(|(name, hardpoint)| HardpointDef {
            name: name.clone(),
            id: InternId::of(name),
            record: hardpoint.clone(),
        })
        .collect();
    hardpoints.sort_by(|a, b| (a.record.order, &a.name).cmp(&(b.record.order, &b.name)));
    if hardpoints.len() > MAX_PARTS {
        return Err(FieldError::new(
            "hardpoints",
            format!(
                "the vehicle has {} hardpoints, and it can have {MAX_PARTS}",
                hardpoints.len()
            ),
        ));
    }
    if let Some(most) = record.max_mass_kg {
        positive("max_mass_kg", most)?;
    }
    for hardpoint in &hardpoints {
        let path = join("hardpoints", &hardpoint.name);
        size(hardpoint.record.size, &path)?;
        if hardpoint.record.kinds.is_empty() {
            return Err(FieldError::new(
                join(&path, "kinds"),
                "the hardpoint takes no part, because the list is empty",
            ));
        }
    }
    for hardpoint in &hardpoints {
        if let Some(arc) = &hardpoint.record.arc {
            let path = join(&join("hardpoints", &hardpoint.name), "arc");
            (arc.checked()).map_err(|(field, says)| FieldError::new(join(&path, field), says))?;
        }
    }
    for seat in &seats {
        let path = join("seats", &seat.name);
        let groups: Vec<u8> = seat.guns().collect();
        let mut fired = hardpoints
            .iter()
            .filter(|h| groups.contains(&h.record.group));
        if seat.controls(TURRET) && !fired.any(|hardpoint| hardpoint.record.arc.is_some()) {
            return Err(FieldError::new(
                join(&path, "channels"),
                "the seat has the channel `turret`, so one of the hardpoints whose guns it fires needs an `arc`",
            ));
        }
        if seat.record.crew.is_some() && groups.is_empty() {
            return Err(FieldError::new(
                join(&path, "crew"),
                "a gunner needs guns, and the seat has no channel such as `weapon.0`",
            ));
        }
        if seat.record.crew.is_some() && seat.steers() {
            return Err(FieldError::new(
                join(&path, "crew"),
                "the seat has the channel `flight`, and an AI pilot fires the guns of such a seat",
            ));
        }
    }
    if record.on_disconnect == DisconnectPolicy::Ai && record.autopilot.is_none() {
        return Err(FieldError::new(
            "autopilot",
            "`on_disconnect` is `ai`, so the vehicle needs the name of a pilot record here",
        ));
    }
    let can_break = |hardpoint: &HardpointDef| {
        hardpoint.record.required && hardpoint.record.half.is_some() && !hardpoint.is_dock()
    };
    let needed = hardpoints.iter().filter(|h| h.record.required);
    if record.disabled_by == DisabledBy::Parts
        && (needed.clone().next().is_none() || !needed.clone().all(can_break))
    {
        return Err(FieldError::new(
            "disabled_by",
            "it is `parts`, so the vehicle needs hardpoints with `required = true`, and each of \
             them needs `half`, because a shot has to be able to hit the part",
        ));
    }
    let mut tuning = [InternId::NONE; MEDIA];
    for (medium, _, name) in record.tuning.of_media() {
        tuning[medium as usize] = name.map_or(InternId::NONE, InternId::of);
    }
    let hull: Vec<HitBox> = (record.hull.iter())
        .map(|hull| HitBox::new(hull.at, hull.half, hull.turn_deg))
        .collect();
    let targets: Vec<(usize, HitBox)> = (hardpoints.iter().enumerate())
        .filter(|(_, hardpoint)| !hardpoint.is_dock())
        .filter_map(|(nth, hardpoint)| {
            let HardpointRecord { at, turn_deg, .. } = hardpoint.record;
            Some((nth, HitBox::new(at, hardpoint.record.half?, turn_deg)))
        })
        .collect();
    let wheels = wheels(&record)?;
    let reach = (hull.iter())
        .chain(targets.iter().map(|(_, target)| target))
        .fold(0.0, |reach, target| fmax(reach, target.reach()));
    Ok(VehicleDef {
        id,
        name: name.to_string(),
        seats,
        hardpoints,
        in_line: in_line(&wheels),
        wheels,
        path: record.path.as_deref().map_or(InternId::NONE, InternId::of),
        tuning,
        bounds,
        rest_height: 0.0,
        bumpers: bumpers(&record),
        hull,
        shapes: Vec::new(),
        targets,
        reach,
        record,
    })
}

/// The box around every box of the hull, also when these are turned. A vehicle
/// without a hull has the box around its shapes, and one without these has a box
/// of one metre.
fn bounds(record: &VehicleRecord, shapes: &[Arc<BoxTree>]) -> ([f32; 3], [f32; 3]) {
    let mut found: Option<([f32; 3], [f32; 3])> = None;
    let whole = |found: Option<([f32; 3], [f32; 3])>, (least, most): ([f32; 3], [f32; 3])| {
        Some(match found {
            None => (least, most),
            Some((low, high)) => (
                std::array::from_fn(|axis| fmin(low[axis], least[axis])),
                std::array::from_fn(|axis| fmax(high[axis], most[axis])),
            ),
        })
    };
    if record.hull.is_empty() {
        found = shapes
            .iter()
            .fold(None, |found, shape| whole(found, shape.bounds()));
    }
    for hull in &record.hull {
        let reach = if hull.turn_deg == [0.0; 3] {
            hull.half
        } else {
            let [x, y, z] = hull.half;
            [(x * x + y * y + z * z).sqrt(); 3]
        };
        let least: [f32; 3] = std::array::from_fn(|axis| hull.at[axis] - reach[axis]);
        let most: [f32; 3] = std::array::from_fn(|axis| hull.at[axis] + reach[axis]);
        found = whole(found, (least, most));
    }
    found.unwrap_or(([-0.5; 3], [0.5; 3]))
}

/// Fills every box of the hull with spheres. They are as wide as the thinnest
/// side of the box, so a long bike gets a row of them and a flat ship a layer.
fn bumpers(record: &VehicleRecord) -> Vec<Bumper> {
    let mut found = Vec::new();
    for hull in &record.hull {
        let radius = fmin(fmin(hull.half[0], hull.half[1]), hull.half[2]);
        let count = hull.half.map(|half| {
            let needed = half / radius;
            let whole = needed as usize;
            (whole + usize::from(needed > whole as f32)).clamp(1, MOST_BUMPERS)
        });
        let turn = turned(hull.turn_deg);
        for number in 0..count[0] * count[1] * count[2] {
            let place = [
                number % count[0],
                number / count[0] % count[1],
                number / count[0] / count[1],
            ];
            let inside: [f32; 3] = std::array::from_fn(|axis| {
                if count[axis] == 1 {
                    return 0.0;
                }
                let share = place[axis] as f32 / (count[axis] - 1) as f32;
                (2.0 * share - 1.0) * (hull.half[axis] - radius)
            });
            let inside = turn.turn_f32(inside);
            found.push(Bumper {
                at: std::array::from_fn(|axis| hull.at[axis] + inside[axis]),
                radius,
            });
        }
    }
    found
}

/// The rotation by these yaw, pitch and roll angles in degrees. A positive pitch
/// raises the nose, and a positive roll lowers the right side.
pub fn turned(degrees: [f32; 3]) -> DetQuat {
    let half = |axis: usize, about: [f64; 3]| {
        let (sin, cos) = collision::trig::sin_cos_deg(degrees[axis] * 0.5);
        DetQuat::about(about, f64::from(sin), f64::from(cos))
    };
    if degrees == [0.0; 3] {
        return DetQuat::IDENTITY;
    }
    half(0, [0.0, 0.0, 1.0])
        .after(half(1, [0.0, -1.0, 0.0]))
        .after(half(2, [1.0, 0.0, 0.0]))
}

/// Where a model stands on its vehicle.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ModelPlace {
    /// Its origin, in metres from the middle of the vehicle.
    pub at: [f32; 3],
    pub turn: DetQuat,
}

impl ModelPlace {
    /// A place of the model, along the axes of the vehicle.
    pub fn of(&self, corner: [f32; 3]) -> [f32; 3] {
        let turned = self.turn.turn_f32(corner);
        std::array::from_fn(|axis| self.at[axis] + turned[axis])
    }
}

/// The place of a model by the record's `model_at` and `model_turn_deg`. The front
/// of the games' models is their Y axis, and that of a vehicle is its X axis.
pub fn model_place(at: [f32; 3], turn_deg: [f32; 3]) -> ModelPlace {
    let half = 0.5_f64.sqrt();
    let front = DetQuat::nearest([0.0, 0.0, -half, half]);
    ModelPlace {
        at,
        turn: turned(turn_deg).after(front),
    }
}

fn size(size: u8, path: &str) -> Result<(), FieldError> {
    if (1..=MOST_SIZE).contains(&size) {
        Ok(())
    } else {
        Err(FieldError::new(
            join(path, "size"),
            format!("it is {size}, and a size goes from 1 to {MOST_SIZE}"),
        ))
    }
}

fn part(id: InternId, name: &str, value: &Value) -> Result<PartDef, FieldError> {
    let record = PartRecord::read(value, "")?;
    size(record.size, "")?;
    if let Some(name) = (record.tuning_deltas.keys()).find(|name| !DELTAS.contains(&name.as_str()))
    {
        return Err(FieldError::new(
            join("tuning_deltas", name),
            format!("there is no such number. The names are {}", listed(&DELTAS)),
        ));
    }
    if record.gun.is_some() && record.kind != GUN {
        return Err(FieldError::new(
            "kind",
            format!(
                "it is `{}`, and a part with a gun has the kind `{GUN}`",
                record.kind
            ),
        ));
    }
    if let Some(shield) = &record.shield {
        if record.kind != SHIELD {
            return Err(FieldError::new(
                "kind",
                format!(
                    "it is `{}`, and a part with a shield has the kind `{SHIELD}`",
                    record.kind
                ),
            ));
        }
        if shield.points <= 0 {
            return Err(FieldError::new(
                "shield.points",
                format!("it is {} and must be more than 0", shield.points),
            ));
        }
    }
    if record.gun.as_ref().is_some_and(|gun| gun.interval_ms == 0) {
        return Err(FieldError::new(
            "gun.interval_ms",
            "it is 0, and a gun needs time between two shots",
        ));
    }
    for (field, number) in [
        ("power_draw", record.power_draw),
        ("power_output", record.power_output),
    ] {
        if !(0..=MOST_POWER).contains(&number) {
            return Err(FieldError::new(
                field,
                format!("it is {number}, and it goes from 0 to {MOST_POWER}"),
            ));
        }
    }
    if !(LEAST_SCALE..=1.0 / LEAST_SCALE).contains(&record.model_scale) {
        return Err(FieldError::new(
            "model_scale",
            format!(
                "it is {}, and it goes from {LEAST_SCALE} to {}",
                record.model_scale,
                1.0 / LEAST_SCALE
            ),
        ));
    }
    if !(0.0..=MOST_HEAT_PER_S).contains(&record.heat_per_s) {
        return Err(FieldError::new(
            "heat_per_s",
            format!(
                "it is {}, and it goes from 0 to {MOST_HEAT_PER_S}",
                record.heat_per_s
            ),
        ));
    }
    let active = match &record.active {
        Some(_) if record.gun.is_some() => {
            return Err(FieldError::new(
                "active",
                "a gun cannot have an effect too. Make a part of its own for the effect",
            ));
        }
        Some(active) => Some(
            ActiveDef::checked(active)
                .map_err(|(field, says)| FieldError::new(join("active", field), says))?,
        ),
        None => None,
    };
    Ok(PartDef {
        id,
        name: name.to_string(),
        active,
        // From percent to thousandths.
        heat_per_s: (record.heat_per_s * 10.0) as u32,
        record,
    })
}

fn shot(id: InternId, name: &str, value: &Value) -> Result<ShotDef, FieldError> {
    let record = ShotRecord::read(value, "")?;
    for (field, number) in [
        ("speed_m_s", record.speed_m_s),
        ("life_ms", record.life_ms as f32),
        ("radius_m", record.radius_m + 1.0),
    ] {
        if number <= 0.0 {
            return Err(FieldError::new(
                field,
                format!("it is {number} and must be more than 0"),
            ));
        }
    }
    Ok(ShotDef {
        id,
        name: name.to_string(),
        record,
    })
}

fn tuning(
    id: InternId,
    name: &str,
    value: &Value,
    models: &VehicleModels,
) -> Result<Tuning, FieldError> {
    let (record, models) = (ModelRecord::read(value, "")?, &models.handling);
    let model = (models.get(&record.model))
        .ok_or_else(|| no_model("handling", &record, models.ids().collect()))?;
    let numbers = numbers(&record, model.keys())?;
    (model.check(&numbers)).map_err(|(key, says)| FieldError::new(key, says))?;
    Ok(Tuning {
        id,
        name: name.to_string(),
        model: Arc::clone(model),
        numbers: numbers.into(),
    })
}

fn pilot(
    id: InternId,
    name: &str,
    value: &Value,
    models: &VehicleModels,
) -> Result<PilotDef, FieldError> {
    let (record, models) = (ModelRecord::read(value, "")?, &models.pilots);
    let model = (models.get(&record.model))
        .ok_or_else(|| no_model("pilot", &record, models.ids().collect()))?;
    let numbers = numbers(&record, model.keys())?;
    (model.check(&numbers)).map_err(|(key, says)| FieldError::new(key, says))?;
    Ok(PilotDef {
        id,
        name: name.to_string(),
        model: Arc::clone(model),
        numbers: numbers.into(),
    })
}

fn no_model(kind: &str, record: &ModelRecord, ids: Vec<&str>) -> FieldError {
    FieldError::new(
        "model",
        format!(
            "there is no {kind} model `{}`. The models are {}",
            record.model,
            listed(&ids)
        ),
    )
}

/// The numbers of `record`, in the order of `keys`.
fn numbers(record: &ModelRecord, keys: &[ModelKey]) -> Result<Vec<f32>, FieldError> {
    let known: Vec<&str> = keys.iter().map(|key| key.name).collect();
    let table = record.numbers.clone().into_iter().collect();
    record_types::only(&table, &known, "")?;
    let mut numbers = Vec::with_capacity(keys.len());
    for key in keys {
        let number = match (record.numbers.get(key.name), key.default) {
            (Some(value), _) if !key.words.is_empty() => {
                record_types::word(value, key.words, key.name)? as f32
            }
            (Some(value), _) => f32::read(value, key.name)?,
            (None, Some(default)) => default,
            (None, None) => {
                return Err(FieldError::new(
                    key.name,
                    format!(
                        "the model `{}` needs this number. {}",
                        record.model, key.summary
                    ),
                ));
            }
        };
        if number < key.least || number > key.most {
            return Err(FieldError::new(
                key.name,
                format!(
                    "it is {number}, and it can be from {} to {}",
                    key.least, key.most
                ),
            ));
        }
        numbers.push(number);
    }
    Ok(numbers)
}
