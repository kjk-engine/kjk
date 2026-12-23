//! The vehicles, the parts and the ways to move of a game with its mods.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::sync::Arc;

use record_types::{CatalogError, FieldError, FromRecord, Value, join, listed};
use sim_core::math::{fmax, fmin};
use sim_core::{DetQuat, InternId, Medium, PartInstanceId};
use sim_world::craft::{
    CraftBody, CraftState, CraftStats, CraftSystems, FittedPart, MAX_PARTS, MAX_SEATS, RigidState,
    SeatState, Seats,
};

use crate::handling::{HandlingModel, ModelKey, VehicleModels};
use crate::hull::HitBox;
use crate::pilot::PilotModel;
use crate::records::{
    DAMAGE_TYPE, DamageTypeRecord, HANDLING, HardpointRecord, ModelRecord, PART, PILOT, PartRecord,
    SHOT, SeatKind, SeatRecord, ShotRecord, VEHICLE, VehicleRecord,
};

/// The channel that steers a craft.
const FLIGHT: &str = "flight";

/// The channel that fires the guns of a craft. Its number is the group of guns.
const WEAPON: &str = "weapon";

/// The kind of a hardpoint for a gun, and of a part that fires.
pub const GUN: &str = "weapon";

/// How far from the hull the exits of a seat are that has none in its record.
const STEP_OUT_M: f32 = 0.6;

/// The number of media, and thus of tunings that a vehicle can have.
const MEDIA: usize = 3;

/// The largest size of a part and of a hardpoint.
const MOST_SIZE: u8 = 5;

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
    tuning: [InternId; MEDIA],
    /// The corners of the box around the whole hull, in metres from the middle
    /// of the vehicle and along its axes.
    pub bounds: ([f32; 3], [f32; 3]),
    /// The spheres that stand in for the hull when it runs into a level.
    pub bumpers: Vec<Bumper>,
    /// The boxes of the hull, for shots.
    pub(crate) hull: Vec<HitBox>,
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

    /// Whether a craft with these systems is out of action. Its hull has no
    /// points left. Nobody can steer it or fire its guns, and other ships can
    /// dock with it.
    pub fn is_disabled(&self, systems: Option<&CraftSystems>) -> bool {
        self.record.hull_points > 0 && systems.is_some_and(|systems| systems.hull <= 0)
    }

    /// Where a character can stand after it left the seat `nth`, in metres from
    /// the middle of the vehicle. After the exits of the record come the left
    /// side of the hull, the right side, the rear and the top.
    pub fn exits(&self, nth: usize) -> Vec<[f32; 3]> {
        let Some(seat) = self.seats.get(nth) else {
            return Vec::new();
        };
        let ([x, y, _], (low, high)) = (seat.record.at, self.bounds);
        let around = [
            [x, high[1] + STEP_OUT_M, low[2]],
            [x, low[1] - STEP_OUT_M, low[2]],
            [low[0] - STEP_OUT_M, y, low[2]],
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

    /// Whether a character at `from` can reach the seat `nth` or one of its
    /// exits. `body` is where the vehicle is, and `reach` is in metres.
    pub fn in_reach(&self, nth: usize, body: &RigidState, from: [f32; 3], reach: f32) -> bool {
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

/// Every vehicle, part and tuning, by the number of its record.
#[derive(Debug, Clone, Default)]
pub struct VehicleCatalog {
    vehicles: BTreeMap<InternId, VehicleDef>,
    tunings: BTreeMap<InternId, Tuning>,
    parts: BTreeMap<InternId, PartDef>,
    shots: BTreeMap<InternId, ShotDef>,
    damage_types: BTreeMap<InternId, DamageTypeRecord>,
    pilots: BTreeMap<InternId, PilotDef>,
}

impl VehicleCatalog {
    /// Reads and checks `records`, which are the ids and the merged fields. The
    /// records of other kinds are left out. Every wrong record is reported, and
    /// not only the first one.
    pub fn build<'a>(
        records: impl IntoIterator<Item = (&'a str, &'a Value)>,
        models: &VehicleModels,
    ) -> Result<Self, Vec<CatalogError>> {
        let mut catalog = Self::default();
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
                VEHICLE => vehicle(id, name, value).map(|vehicle| {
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
                SHOT => shot(id, name, value).map(|shot| {
                    catalog.shots.insert(id, shot);
                }),
                DAMAGE_TYPE => DamageTypeRecord::read(value, "").map(|kind| {
                    catalog.damage_types.insert(id, kind);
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
        errors.extend(catalog.loose_ends(&wrong));
        if errors.is_empty() {
            Ok(catalog)
        } else {
            errors.sort_by(|a, b| a.record.cmp(&b.record));
            Err(errors)
        }
    }

    /// The names in vehicles that lead to no record, and the parts that do not
    /// fit. The records in `faulty` exist and are left out, because each of them
    /// has a message of its own already.
    fn loose_ends(&self, faulty: &BTreeSet<InternId>) -> Vec<CatalogError> {
        let mut errors = Vec::new();
        let there = |id: InternId, known: bool| known || faulty.contains(&id);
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
            let Some(kind) = &shot.record.damage_type else {
                continue;
            };
            let id = InternId::of(kind);
            if !there(id, self.damage_types.contains_key(&id)) {
                errors.push(CatalogError {
                    record: shot.name.clone(),
                    field: FieldError::new(
                        "damage_type",
                        format!("there is no damage type record `{kind}`"),
                    ),
                });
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
                if !self.tunings.contains_key(&id) && !faulty.contains(&id) {
                    wrong(
                        format!("tuning.{medium}"),
                        format!("there is no handling record `{name}`"),
                    );
                }
            }
            for (at, name) in &vehicle.record.loadout {
                let path = join("loadout", at);
                let Some(hardpoint) = vehicle.hardpoints.iter().find(|h| h.name == *at) else {
                    wrong(path, "the vehicle has no hardpoint of this name".into());
                    continue;
                };
                let id = InternId::of(name);
                match self.parts.get(&id) {
                    None if faulty.contains(&id) => {}
                    None => wrong(path, format!("there is no part record `{name}`")),
                    Some(part) => {
                        if let Err(says) = fits(&hardpoint.record, &part.record) {
                            wrong(path, says);
                        }
                    }
                }
            }
            for hardpoint in &vehicle.hardpoints {
                if hardpoint.record.required
                    && !vehicle.record.loadout.contains_key(&hardpoint.name)
                {
                    wrong(
                        join("loadout", &hardpoint.name),
                        "the hardpoint needs a part, and the record names none".into(),
                    );
                }
            }
        }
        errors
    }

    pub fn is_empty(&self) -> bool {
        self.vehicles.is_empty() && self.tunings.is_empty() && self.parts.is_empty()
    }

    /// What the part `id` fires, if it is a gun.
    pub fn gun(&self, id: InternId) -> Option<Gun<'_>> {
        let gun = self.part(id)?.record.gun.as_ref()?;
        Some(Gun {
            interval_ms: gun.interval_ms,
            shot: self.shot(InternId::of(&gun.shot))?,
        })
    }

    pub fn pilot(&self, id: InternId) -> Option<&PilotDef> {
        self.pilots.get(&id)
    }

    pub fn pilots(&self) -> impl Iterator<Item = &PilotDef> {
        self.pilots.values()
    }

    pub fn shot(&self, id: InternId) -> Option<&ShotDef> {
        self.shots.get(&id)
    }

    /// The kind of damage that `shot` does.
    pub fn damage_type(&self, shot: &ShotDef) -> Option<&DamageTypeRecord> {
        let name = shot.record.damage_type.as_ref()?;
        self.damage_types.get(&InternId::of(name))
    }

    pub fn vehicle(&self, id: InternId) -> Option<&VehicleDef> {
        self.vehicles.get(&id)
    }

    pub fn tuning(&self, id: InternId) -> Option<&Tuning> {
        self.tunings.get(&id)
    }

    pub fn part(&self, id: InternId) -> Option<&PartDef> {
        self.parts.get(&id)
    }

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
        mut number: impl FnMut() -> PartInstanceId,
    ) -> CraftState {
        let parts: Vec<FittedPart> = (vehicle.hardpoints.iter())
            .filter_map(|hardpoint| {
                let part = vehicle.record.loadout.get(&hardpoint.name)?;
                Some(FittedPart {
                    instance: number(),
                    hardpoint: hardpoint.id,
                    part: InternId::of(part),
                    integrity: 1_000,
                    heat: 0,
                    wait_ms: 0,
                    on: true,
                })
            })
            .collect();
        let systems =
            (vehicle.record.hull_points > 0 || !vehicle.hardpoints.is_empty()).then(|| {
                CraftSystems {
                    parts,
                    hull: vehicle.record.hull_points,
                    ..CraftSystems::default()
                }
            });
        let seats = vec![SeatState::default(); vehicle.seats.len()];
        let mut state = CraftState {
            body: Some(CraftBody::new(vehicle.id, vehicle.tuning(medium), body)),
            seats: (!seats.is_empty()).then_some(Seats(seats)),
            systems,
            stats: None,
            attached: None,
            pilot: None,
        };
        state.stats = self.stats(&state);
        state
    }

    /// What `craft` can do now: the numbers of its tuning, changed by its parts.
    /// A craft without a tuning has none.
    pub fn stats(&self, craft: &CraftState) -> Option<CraftStats> {
        self.stats_of(craft.body.as_ref()?, craft.systems.as_ref())
    }

    /// [`Self::stats`] of a craft with this body and these parts.
    pub fn stats_of(&self, body: &CraftBody, systems: Option<&CraftSystems>) -> Option<CraftStats> {
        let (vehicle, tuning) = (self.vehicle(body.class)?, self.tuning(body.tuning)?);
        let mut stats = tuning.model.stats(&tuning.numbers, vehicle);
        for fitted in systems.iter().flat_map(|systems| &systems.parts) {
            let Some(part) = self.part(fitted.part) else {
                continue;
            };
            stats.mass_kg += part.record.mass_kg;
            for (name, by) in &part.record.tuning_deltas {
                change(&mut stats, name, *by);
            }
        }
        // More mass on the same engines means less acceleration.
        let slower = vehicle.record.mass_kg / fmax(stats.mass_kg, 1.0);
        stats.thrust = stats.thrust.map(|thrust| thrust * slower);
        Some(stats)
    }
}

/// The names that [`PartRecord::tuning_deltas`] can have.
const DELTAS: [&str; 9] = [
    "mass_mul",
    "accel_mul",
    "accel_add_m_s2",
    "turn_mul",
    "turn_add_deg_s",
    "top_speed_mul",
    "top_speed_add_m_s",
    "boost_speed_mul",
    "boost_speed_add_m_s",
];

/// Changes `stats` by one entry of a part's `tuning_deltas`.
fn change(stats: &mut CraftStats, name: &str, by: f32) {
    let radians = std::f32::consts::PI / 180.0;
    match name {
        "mass_mul" => stats.mass_kg *= by,
        "accel_mul" => stats.thrust = stats.thrust.map(|thrust| thrust * by),
        "accel_add_m_s2" => {
            // A direction that the vehicle cannot speed up in stays that way.
            stats.thrust =
                (stats.thrust).map(|own| if own > 0.0 { fmax(own + by, 0.0) } else { own });
        }
        "turn_mul" => stats.turn = stats.turn.map(|turn| turn * by),
        "turn_add_deg_s" => {
            stats.turn = (stats.turn).map(|own| {
                if own > 0.0 {
                    fmax(own + by * radians, 0.0)
                } else {
                    own
                }
            });
        }
        "top_speed_mul" => stats.top_speed *= by,
        "top_speed_add_m_s" => stats.top_speed += by,
        "boost_speed_mul" => stats.boost_speed *= by,
        "boost_speed_add_m_s" => stats.boost_speed += by,
        _ => {}
    }
}

/// Why `part` cannot be in `hardpoint`, if it cannot.
fn fits(hardpoint: &HardpointRecord, part: &PartRecord) -> Result<(), String> {
    if !hardpoint.kinds.contains(&part.kind) {
        let kinds: Vec<&str> = hardpoint.kinds.iter().map(String::as_str).collect();
        return Err(format!(
            "the part is of the kind `{}`, and the hardpoint takes {}",
            part.kind,
            listed(&kinds)
        ));
    }
    if part.size > hardpoint.size {
        return Err(format!(
            "the part has size {}, and the hardpoint takes parts up to size {}",
            part.size, hardpoint.size
        ));
    }
    Ok(())
}

fn vehicle(id: InternId, name: &str, value: &Value) -> Result<VehicleDef, FieldError> {
    let record = VehicleRecord::read(value, "")?;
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
    let mut tuning = [InternId::NONE; MEDIA];
    for (medium, _, name) in record.tuning.of_media() {
        tuning[medium as usize] = name.map_or(InternId::NONE, InternId::of);
    }
    let bounds = bounds(&record);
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
    let reach = (hull.iter())
        .chain(targets.iter().map(|(_, target)| target))
        .fold(0.0, |reach, target| fmax(reach, target.reach()));
    Ok(VehicleDef {
        id,
        name: name.to_string(),
        seats,
        hardpoints,
        tuning,
        bounds,
        bumpers: bumpers(&record),
        hull,
        targets,
        reach,
        record,
    })
}

/// The box around every box of the hull, also when these are turned. A vehicle
/// without a hull has a box of one metre.
fn bounds(record: &VehicleRecord) -> ([f32; 3], [f32; 3]) {
    let mut found: Option<([f32; 3], [f32; 3])> = None;
    for hull in &record.hull {
        let reach = if hull.turn_deg == [0.0; 3] {
            hull.half
        } else {
            let [x, y, z] = hull.half;
            [(x * x + y * y + z * z).sqrt(); 3]
        };
        let least: [f32; 3] = std::array::from_fn(|axis| hull.at[axis] - reach[axis]);
        let most: [f32; 3] = std::array::from_fn(|axis| hull.at[axis] + reach[axis]);
        found = Some(match found {
            None => (least, most),
            Some((low, high)) => (
                std::array::from_fn(|axis| fmin(low[axis], least[axis])),
                std::array::from_fn(|axis| fmax(high[axis], most[axis])),
            ),
        });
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
    if record.gun.as_ref().is_some_and(|gun| gun.interval_ms == 0) {
        return Err(FieldError::new(
            "gun.interval_ms",
            "it is 0, and a gun needs time between two shots",
        ));
    }
    Ok(PartDef {
        id,
        name: name.to_string(),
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
