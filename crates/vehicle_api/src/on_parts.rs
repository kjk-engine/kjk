//! The places for parts on other parts, such as the two guns of a turret.
//!
//! A part record can have `hardpoints` of its own. The catalog adds them to every vehicle
//! that has room for the part, behind the hardpoints of the vehicle itself. So the rest of
//! the engine sees one list, and a gun on a turret is a part like every other one. A place
//! on a part is only there while the vehicle has this part ([`VehicleDef::has_place`]).

use std::collections::BTreeSet;

use record_types::{CatalogError, FieldError, join, listed};
use sim_core::math::{Vec3, fmax, sub};
use sim_core::{CraftPos, InternId};
use sim_world::craft::{CraftSystems, RigidState};

use crate::catalog::{HardpointDef, POD, PartDef, VehicleCatalog, VehicleDef, size, turned};
use crate::docking::{BREACH, DOCK, RAMP};
use crate::fitting::{PartNames, fits};
use crate::hull::HitBox;
use crate::records::{HardpointRecord, OwnPlaceRecord, PartRecord};
use crate::turret::{angles, degrees_of};

/// How many places one part can have for others.
const MOST_PLACES: usize = 16;

/// How many hardpoints of a vehicle can have a box that shots hit. A hit has the place of the
/// hardpoint in the list as one byte.
const MOST_BOXES: usize = 256;

/// How many places on parts one vehicle can have. Every place of every part counts for each
/// hardpoint of the vehicle that takes the part.
const MOST_ON_PARTS: usize = 4_096;

/// How many of these places all vehicles and creatures can have together.
const MOST_ON_PARTS_IN_ALL: usize = 262_144;

/// The kinds of hardpoints that lead somewhere. A part has none of them.
const WAYS: [&str; 4] = [DOCK, BREACH, RAMP, POD];

/// The part that a hardpoint is on.
#[derive(Debug, Clone, PartialEq)]
pub struct OnPart {
    /// The hardpoint of the vehicle that this part is in, and its name.
    pub hardpoint: InternId,
    pub below: String,
    /// The part itself.
    pub part: InternId,
    /// The name of the place in the record of the part.
    pub own: String,
    /// The number of the whole name. Several parts can have places with the same name.
    named: InternId,
    /// Whether the part needs another one here.
    pub(crate) required: bool,
    /// Where the turret below turns, in metres from the middle of the vehicle.
    turns_at: Option<Vec3>,
}

/// The name of the place `own` on the part in the hardpoint `below`.
fn name_of(below: &str, own: &str) -> String {
    format!("{below}/{own}")
}

/// Checks the places of a part record.
pub(crate) fn check(record: &PartRecord) -> Result<(), FieldError> {
    if record.hardpoints.len() > MOST_PLACES {
        let says = format!(
            "the part has {} places for other parts, and it can have {MOST_PLACES}",
            record.hardpoints.len()
        );
        return Err(FieldError::new("hardpoints", says));
    }
    for (name, own) in &record.hardpoints {
        let path = join("hardpoints", name);
        size(own.size, &path)?;
        if own.kinds.is_empty() {
            return Err(FieldError::new(
                join(&path, "kinds"),
                "the place takes no part, because the list is empty",
            ));
        }
        if let Some(way) = own.kinds.iter().find(|kind| WAYS.contains(&kind.as_str())) {
            let says = format!("only a vehicle itself can have a place of the kind `{way}`");
            return Err(FieldError::new(join(&path, "kinds"), says));
        }
        if own
            .half
            .is_some_and(|half| half.iter().any(|half| *half <= 0.0))
        {
            let says = "every number must be more than 0";
            return Err(FieldError::new(join(&path, "half"), says));
        }
    }
    let unknown = |name: &&String| !record.hardpoints.contains_key(*name);
    match record.loadout.keys().find(unknown) {
        Some(name) => Err(FieldError::new(
            join("loadout", name),
            "the part has no place of this name in `hardpoints`",
        )),
        None => Ok(()),
    }
}

/// The place `own` on `part`, which is in `below`.
fn place(
    below: &HardpointDef,
    part: &PartDef,
    (name, own): (&String, &OwnPlaceRecord),
) -> HardpointDef {
    let base = turned(below.record.turn_deg);
    let off = base.turn_f32(own.at);
    let whole = name_of(&below.name, name);
    // The guns of a turret point where the turret points.
    let turn_deg = match below.record.arc {
        Some(_) => below.record.turn_deg,
        None if own.turn_deg == [0.0; 3] => below.record.turn_deg,
        None => degrees_of(base.after(turned(own.turn_deg))),
    };
    HardpointDef {
        id: InternId::of(&format!("{whole}@{}", part.name)),
        record: HardpointRecord {
            order: below.record.order,
            kinds: own.kinds.clone(),
            name: own.name.clone(),
            size: own.size,
            at: std::array::from_fn(|axis| below.record.at[axis] + off[axis]),
            turn_deg,
            socket: None,
            arc: below.record.arc.clone(),
            half: own.half,
            door_at: None,
            breaches: false,
            shut_by: None,
            faction: None,
            rank: None,
            repair_at: below.record.repair_at,
            enter_at: None,
            group: below.record.group,
            required: false,
        },
        on: Some(OnPart {
            hardpoint: below.id,
            below: below.name.clone(),
            part: part.id,
            own: name.clone(),
            named: InternId::of(&whole),
            required: own.required,
            turns_at: below.record.arc.as_ref().map(|_| below.record.at),
        }),
        name: whole,
    }
}

/// Adds to `parts` what the parts in it have on them when they are new. `named` finds a part by
/// its number.
fn complete<'p>(parts: &mut PartNames, named: impl Fn(InternId) -> Option<&'p PartDef>) {
    let usual: Vec<(String, String)> = (parts.iter())
        .filter_map(|(at, name)| Some((at, named(InternId::of(name))?)))
        .flat_map(|(at, part)| part.usual_on(at))
        .collect();
    for (at, name) in usual {
        parts.entry(at).or_insert(name);
    }
}

impl PartDef {
    /// Whether other parts can be on this one.
    pub fn has_places(&self) -> bool {
        !self.record.hardpoints.is_empty()
    }

    /// The parts that a new part of this kind has on it when it is in the hardpoint `at`.
    pub(crate) fn usual_on(&self, at: &str) -> impl Iterator<Item = (String, String)> {
        let usual = self.record.loadout.iter();
        usual.map(move |(own, name)| (name_of(at, own), name.clone()))
    }
}

impl HardpointDef {
    /// Where a gun here fires from when it points `along`, in metres from the middle of the
    /// vehicle. The guns on a turret go around the turret when it turns.
    pub fn muzzle(&self, along: Vec3) -> Vec3 {
        let Some(middle) = self.on.as_ref().and_then(|on| on.turns_at) else {
            return self.record.at;
        };
        let base = turned(self.record.turn_deg);
        let [up, left] = angles(base.inverse().turn_f32(along));
        let turn = base.after(turned([left, up, 0.0])).after(base.inverse());
        let off = turn.turn_f32(sub(self.record.at, middle));
        std::array::from_fn(|axis| middle[axis] + off[axis])
    }
}

impl VehicleDef {
    /// Whether a craft with these parts has the hardpoint `place` now. A place on a part is
    /// there only while the craft has the part.
    pub fn has_place(&self, systems: &CraftSystems, place: &HardpointDef) -> bool {
        place.on.as_ref().is_none_or(|on| {
            let mut fitted = systems.parts.iter();
            fitted.any(|own| own.hardpoint == on.hardpoint && own.part == on.part)
        })
    }

    /// The hardpoint `id` of a craft with these parts. It can also be the number of the name of
    /// a place on a part.
    pub fn place_in(&self, systems: &CraftSystems, id: InternId) -> Option<&HardpointDef> {
        self.hardpoints.iter().find(|place| {
            let is_named = |on: &OnPart| on.named == id;
            (place.id == id || place.on.as_ref().is_some_and(is_named))
                && self.has_place(systems, place)
        })
    }

    /// The hardpoints that somebody can aim at on a craft with these parts. A shot can hit each
    /// of them on its own, and the part in it is not destroyed yet.
    pub fn aims<'s>(&'s self, systems: &'s CraftSystems) -> impl Iterator<Item = &'s HardpointDef> {
        self.targets.iter().filter_map(|(nth, _)| {
            let place = &self.hardpoints[*nth];
            let fitted = systems
                .parts
                .iter()
                .find(|part| part.hardpoint == place.id)?;
            (fitted.integrity > 0).then_some(place)
        })
    }

    /// Where the hardpoint `part` of a craft at `body` is, and how it moves. Without one it is the
    /// middle of the craft.
    pub fn aimed_at(&self, body: &RigidState, part: Option<InternId>) -> RigidState {
        let place = part.and_then(|part| self.hardpoints.iter().find(|place| place.id == part));
        let at = place.map(|place| place.record.at);
        let pos = at.and_then(|at| CraftPos::from_metres(body.point(at)));
        match at.zip(pos) {
            Some((at, pos)) => RigidState {
                pos,
                vel: body.velocity_at(at),
                ..*body
            },
            None => *body,
        }
    }

    /// The hardpoint with this name in a vehicle with `parts`.
    pub(crate) fn place_named(&self, parts: &PartNames, name: &str) -> Option<&HardpointDef> {
        (self.hardpoints.iter()).find(|place| place.name == name && place.is_among(parts))
    }

    /// The places on parts with a box that shots can hit, but only those that a craft with
    /// these parts does not have. A shot passes through them.
    pub fn bare(&self, systems: Option<&CraftSystems>) -> Vec<usize> {
        if self.boxes_on_parts == 0 {
            return Vec::new();
        }
        let places = self.hardpoints.iter().enumerate();
        places
            .filter(|(_, place)| place.on.is_some() && place.record.half.is_some())
            .filter(|(_, place)| systems.is_none_or(|systems| !self.has_place(systems, place)))
            .map(|(nth, _)| nth)
            .collect()
    }
}

impl HardpointDef {
    /// Whether a vehicle with `parts` has this hardpoint.
    pub(crate) fn is_among(&self, parts: &PartNames) -> bool {
        self.on.as_ref().is_none_or(|on| {
            (parts.get(&on.below)).is_some_and(|part| InternId::of(part) == on.part)
        })
    }
}

impl VehicleCatalog {
    /// Gives each vehicle the places on the parts that fit it. The records in `faulty` have a
    /// message of their own already.
    pub(crate) fn grow(&mut self, faulty: &BTreeSet<InternId>) -> Vec<CatalogError> {
        let mut errors = self.check_places(faulty);
        let parts = &self.parts;
        let mut below: Vec<&PartDef> = parts.values().filter(|part| part.has_places()).collect();
        if below.is_empty() {
            return errors;
        }
        below.sort_by(|a, b| a.name.cmp(&b.name));
        let ridden: BTreeSet<InternId> = self.mounts.keys().copied().collect();
        let mounts = self.mounts.values_mut().map(|mount| &mut mount.seats);
        let mut in_all = 0;
        for vehicle in self.vehicles.values_mut().chain(mounts) {
            let own = vehicle.hardpoints.iter().filter(|own| !own.is_way());
            let fitting =
                own.flat_map(|own| below.iter().filter(move |part| fits(own, part).is_ok()));
            let count: usize = fitting.map(|part| part.record.hardpoints.len()).sum();
            in_all += count;
            let says = if count > MOST_ON_PARTS {
                format!(
                    "the parts that fit have {count} places for other parts, and a vehicle can have {MOST_ON_PARTS}"
                )
            } else if in_all > MOST_ON_PARTS_IN_ALL {
                format!(
                    "with this one, all vehicles have {in_all} places on the parts that fit, and they can have {MOST_ON_PARTS_IN_ALL} together"
                )
            } else {
                String::new()
            };
            if !says.is_empty() {
                errors.push(CatalogError {
                    record: vehicle.name.clone(),
                    field: FieldError::new("hardpoints", says),
                });
                continue;
            }
            let mut places: Vec<HardpointDef> = Vec::new();
            for hardpoint in vehicle.hardpoints.iter().filter(|own| !own.is_way()) {
                let fitting = (below.iter()).filter(|part| fits(hardpoint, part).is_ok());
                for part in fitting {
                    let mut own: Vec<_> = part.record.hardpoints.iter().collect();
                    own.sort_by(|a, b| (a.1.order, a.0).cmp(&(b.1.order, b.0)));
                    places.extend(own.into_iter().map(|own| place(hardpoint, part, own)));
                }
            }
            for place in &places {
                if let Some(on) = &place.on {
                    self.on_parts.insert(place.id, on.hardpoint);
                }
            }
            let (boxes, rest): (Vec<_>, Vec<_>) =
                (places.into_iter()).partition(|place| place.record.half.is_some());
            let is_creature = ridden.contains(&vehicle.id);
            vehicle.boxes_on_parts = if is_creature { 0 } else { boxes.len() };
            let count = vehicle.hardpoints.len() + boxes.len();
            if count > MOST_BOXES {
                let says = format!(
                    "with the places on all parts that fit, shots can hit {count} boxes, and a vehicle can have {MOST_BOXES}. Fewer places on parts can have `half`"
                );
                errors.push(CatalogError {
                    record: vehicle.name.clone(),
                    field: FieldError::new("hardpoints", says),
                });
                continue;
            }
            for place in boxes {
                let Some(half) = place.record.half else {
                    continue;
                };
                let target = HitBox::new(place.record.at, half, place.record.turn_deg);
                if !is_creature {
                    vehicle.reach = fmax(vehicle.reach, target.reach());
                    (vehicle.targets).push((vehicle.hardpoints.len(), target));
                }
                vehicle.hardpoints.push(place);
            }
            vehicle.hardpoints.extend(rest);
            complete(&mut vehicle.record.loadout, |id| parts.get(id));
        }
        for loadout in self.loadouts.values_mut() {
            complete(&mut loadout.record.parts, |id| parts.get(id));
        }
        errors
    }

    /// The parts that cannot be on the parts whose records name them.
    fn check_places(&self, faulty: &BTreeSet<InternId>) -> Vec<CatalogError> {
        let mut errors = Vec::new();
        for part in self.parts.values() {
            for (at, name) in &part.record.loadout {
                let Some(place) = part.record.hardpoints.get(at) else {
                    continue;
                };
                let id = InternId::of(name);
                let says = match self.part(id) {
                    None if faulty.contains(&id) => continue,
                    None => format!("there is no part record `{name}`"),
                    Some(own) => match why_not((&place.kinds, place.size), true, own) {
                        Some(says) => says,
                        None => continue,
                    },
                };
                errors.push(CatalogError {
                    record: part.name.clone(),
                    field: FieldError::new(join("loadout", at), says),
                });
            }
        }
        errors
    }

    /// The hardpoint of the part that the hardpoint `id` is on. A hardpoint of a vehicle itself
    /// has none.
    pub fn below(&self, id: InternId) -> Option<InternId> {
        self.on_parts.get(&id).copied()
    }

    /// Whether the part below `hardpoint` works. This is so for every hardpoint of the vehicle
    /// itself.
    pub(crate) fn is_carried(&self, systems: &CraftSystems, hardpoint: InternId) -> bool {
        if self.on_parts.is_empty() {
            return true;
        }
        self.on_parts.get(&hardpoint).is_none_or(|below| {
            let mut fitted = systems.parts.iter();
            fitted.any(|own| own.hardpoint == *below && own.on && own.integrity > 0)
        })
    }
}

/// Why `part` cannot be in a place that takes these kinds of parts up to a size, if it cannot.
/// `is_on_part` says that the place is on another part.
pub(crate) fn why_not(
    (kinds, most): (&[String], u8),
    is_on_part: bool,
    part: &PartDef,
) -> Option<String> {
    let record = &part.record;
    if !kinds.contains(&record.kind) {
        let kinds: Vec<&str> = kinds.iter().map(String::as_str).collect();
        return Some(format!(
            "the part is of the kind `{}`, and the hardpoint takes {}",
            record.kind,
            listed(&kinds)
        ));
    }
    if record.size > most {
        return Some(format!(
            "the part has size {}, and the hardpoint takes parts up to size {most}",
            record.size
        ));
    }
    (is_on_part && part.has_places()).then(|| {
        "the part has places for other parts, so it can only be on the vehicle itself".into()
    })
}
