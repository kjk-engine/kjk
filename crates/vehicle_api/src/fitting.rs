//! Which parts a vehicle can have, and the change to other parts.
//!
//! `kjk mod check` and the game ask the same functions. Every part has to fit the
//! kind and the size of its hardpoint. The hardpoints that need a part must have one,
//! the vehicle must not get too heavy, and parts that use power need a reactor when
//! the vehicle has a place for one.

use std::collections::BTreeMap;
use std::fmt;

use record_types::{FieldError, FromRecord, Value, listed};
use sim_core::{InternId, PartInstanceId};
use sim_world::craft::{CraftSystems, FittedPart};

use crate::catalog::{PartDef, VehicleCatalog, VehicleDef};
use crate::power::{BALANCED, PartRules};
use crate::records::{HardpointRecord, LoadoutRecord, PartRecord};

/// The kind of a hardpoint for a reactor, and of the reactor.
const REACTOR: &str = "reactor";

/// A checked set of parts for one kind of vehicle.
#[derive(Debug, Clone, PartialEq)]
pub struct LoadoutDef {
    pub id: InternId,
    /// The id of the record as a text.
    pub name: String,
    /// The vehicle that the parts are for.
    pub vehicle: InternId,
    pub record: LoadoutRecord,
}

impl LoadoutDef {
    pub(crate) fn read(id: InternId, name: &str, value: &Value) -> Result<Self, FieldError> {
        let record = LoadoutRecord::read(value, "")?;
        Ok(Self {
            id,
            name: name.to_string(),
            vehicle: InternId::of(&record.vehicle),
            record,
        })
    }
}

/// Why a vehicle cannot have certain parts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Misfit {
    /// The name of the hardpoint, or nothing when all parts together are wrong.
    pub hardpoint: String,
    pub says: String,
}

impl fmt::Display for Misfit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.hardpoint.is_empty() {
            f.write_str(&self.says)
        } else {
            write!(f, "{}: {}", self.hardpoint, self.says)
        }
    }
}

/// The names of part records, by the names of the hardpoints that they are in.
pub type PartNames = BTreeMap<String, String>;

impl VehicleCatalog {
    /// The vehicle and the parts that a record stands for. A vehicle has the parts of
    /// its own record. A `loadout` names a vehicle and other parts for it.
    pub fn named(&self, id: InternId) -> Option<(&VehicleDef, &PartNames)> {
        if let Some(loadout) = self.loadout(id) {
            return Some((self.vehicle(loadout.vehicle)?, &loadout.record.parts));
        }
        let vehicle = self.vehicle(id)?;
        Some((vehicle, &vehicle.record.loadout))
    }

    /// Why `vehicle` cannot have `parts`. An empty list says that it can.
    pub fn misfits(&self, vehicle: &VehicleDef, parts: &PartNames) -> Vec<Misfit> {
        let mut found = Vec::new();
        let mut wrong = |hardpoint: &str, says: String| {
            found.push(Misfit {
                hardpoint: hardpoint.into(),
                says,
            });
        };
        let mut fitted: Vec<&PartDef> = Vec::new();
        for (at, name) in parts {
            let Some(hardpoint) = vehicle.hardpoints.iter().find(|h| h.name == *at) else {
                wrong(at, "the vehicle has no hardpoint of this name".into());
                continue;
            };
            let Some(part) = self.part(InternId::of(name)) else {
                wrong(at, format!("there is no part record `{name}`"));
                continue;
            };
            if let Err(says) = fits(&hardpoint.record, &part.record) {
                wrong(at, says);
            }
            fitted.push(part);
        }
        for hardpoint in &vehicle.hardpoints {
            if hardpoint.record.required && !parts.contains_key(&hardpoint.name) {
                let says = "the hardpoint needs a part, and the record names none";
                wrong(&hardpoint.name, says.into());
            }
        }
        let mass = (fitted.iter()).fold(vehicle.record.mass_kg, |mass, part| {
            mass + part.record.mass_kg
        });
        if let Some(most) = vehicle.record.max_mass_kg.filter(|most| mass > *most) {
            let says = format!(
                "the vehicle has a mass of {mass} kg with these parts, and it can have {most} kg"
            );
            wrong("", says);
        }
        let reactor =
            (vehicle.hardpoints.iter()).find(|h| h.record.kinds.iter().any(|kind| kind == REACTOR));
        let user = fitted.iter().find(|part| part.record.power_draw > 0);
        if let (Some(reactor), Some(user)) = (reactor, user)
            && !fitted.iter().any(|part| part.record.power_output > 0)
        {
            let says = format!(
                "`{}` uses power, and there is no reactor in the vehicle",
                user.name
            );
            wrong(&reactor.name, says);
        }
        found
    }

    /// What the reactor of `vehicle` cannot do with `parts`: with the same number of
    /// pips for everything, there is not enough power for some of them. There is
    /// nothing to say when it is enough. The parts have to fit.
    pub fn short_of_power(&self, vehicle: &VehicleDef, parts: &PartNames) -> Option<String> {
        let systems = CraftSystems {
            parts: fitted(vehicle, parts, PartInstanceId::default),
            pips: BALANCED,
            ..CraftSystems::default()
        };
        let supply = self.supply(&systems, &PartRules::default());
        let output = supply.output?;
        let dark: Vec<&str> = (systems.parts.iter().enumerate())
            .filter(|(nth, _)| !supply.works(*nth))
            .filter_map(|(_, part)| Some(self.part(part.part)?.name.as_str()))
            .collect();
        (!dark.is_empty()).then(|| {
            format!(
                "the parts use {} units of power and the reactor makes {output}. When every channel has the same share, these parts get too little: {}",
                supply.draw.iter().sum::<u32>(),
                listed(&dark)
            )
        })
    }

    /// What [`Self::short_of_power`] says about each vehicle and each set of parts whose
    /// id is one of `own`.
    pub(crate) fn power_warnings(&self, own: impl Fn(&str) -> bool) -> Vec<String> {
        let vehicles = self.vehicles().map(|vehicle| (&vehicle.name, vehicle.id));
        let loadouts = self.loadouts().map(|loadout| (&loadout.name, loadout.id));
        (vehicles.chain(loadouts))
            .filter(|(name, _)| own(name))
            .filter_map(|(name, id)| {
                let (vehicle, parts) = self.named(id)?;
                Some(format!("{name}: {}", self.short_of_power(vehicle, parts)?))
            })
            .collect()
    }

    /// The parts of a craft after `part` took the place of the one in `hardpoint`. Without
    /// `part` the hardpoint is empty after that. It is an error when the vehicle cannot have
    /// these parts, or when one of the two does not exist.
    pub fn with_part(
        &self,
        vehicle: &VehicleDef,
        systems: &CraftSystems,
        (hardpoint, part): (InternId, Option<InternId>),
    ) -> Result<PartNames, Vec<Misfit>> {
        let no = |says: &str| {
            vec![Misfit {
                hardpoint: String::new(),
                says: says.to_string(),
            }]
        };
        let name = |id: InternId| self.part(id).map(|part| part.name.clone());
        let place = |id: InternId| vehicle.hardpoints.iter().find(|place| place.id == id);
        let own = place(hardpoint).ok_or_else(|| no("the vehicle has no such hardpoint"))?;
        let mut parts: PartNames = (systems.parts.iter())
            .filter_map(|fitted| Some((place(fitted.hardpoint)?.name.clone(), name(fitted.part)?)))
            .collect();
        match part {
            Some(part) => {
                let part = name(part).ok_or_else(|| no("there is no such part"))?;
                parts.insert(own.name.clone(), part);
            }
            None => {
                parts.remove(&own.name);
            }
        }
        let misfits = self.misfits(vehicle, &parts);
        match misfits.is_empty() {
            true => Ok(parts),
            false => Err(misfits),
        }
    }

    /// What a workshop asks for the change of the part in `hardpoint` to `part`, in credits. It
    /// takes the old part for `trade_in` of its price, and for less when the part is damaged. A
    /// number below zero is what the workshop pays.
    pub fn price(
        &self,
        systems: &CraftSystems,
        (hardpoint, part): (InternId, Option<InternId>),
        trade_in: f32,
    ) -> i32 {
        let of = |id: InternId| self.part(id).map_or(0, |part| part.record.price);
        let old = (systems.parts.iter()).find(|fitted| fitted.hardpoint == hardpoint);
        let worth = old.map_or(0.0, |old| {
            of(old.part) as f32 * trade_in * f32::from(old.integrity) / 1_000.0
        });
        let asked = i32::try_from(part.map_or(0, of)).unwrap_or(i32::MAX);
        asked.saturating_sub(worth as i32)
    }

    /// The parts that fit into `hardpoint` by their kind and size, by their names.
    pub fn parts_for(&self, hardpoint: &HardpointRecord) -> Vec<&PartDef> {
        let mut found: Vec<&PartDef> = (self.parts())
            .filter(|part| fits(hardpoint, &part.record).is_ok())
            .collect();
        found.sort_by(|a, b| (a.record.size, &a.name).cmp(&(b.record.size, &b.name)));
        found
    }

    /// Changes the parts of a craft to `parts`. A part that stays in its hardpoint
    /// keeps its number and its damage. The shields of a craft with other shield
    /// generators have to charge again. `number` gives each new part its permanent
    /// number.
    pub fn refit(
        &self,
        vehicle: &VehicleDef,
        systems: &mut CraftSystems,
        parts: &PartNames,
        number: impl FnMut() -> PartInstanceId,
    ) -> Result<(), Vec<Misfit>> {
        let misfits = self.misfits(vehicle, parts);
        if !misfits.is_empty() {
            return Err(misfits);
        }
        let mut next = fitted(vehicle, parts, number);
        for part in &mut next {
            let before = (systems.parts.iter())
                .find(|before| (before.hardpoint, before.part) == (part.hardpoint, part.part));
            if let Some(before) = before {
                *part = *before;
            }
        }
        systems.parts = next;
        let most = self.shield(systems, &PartRules::default()).points;
        systems.shields = systems.shields.map(|points| points.min(most));
        Ok(())
    }
}

/// New parts in the hardpoints of `vehicle`, in the order of these.
pub(crate) fn fitted(
    vehicle: &VehicleDef,
    parts: &PartNames,
    mut number: impl FnMut() -> PartInstanceId,
) -> Vec<FittedPart> {
    (vehicle.hardpoints.iter())
        .filter_map(|hardpoint| {
            let part = parts.get(&hardpoint.name)?;
            Some(FittedPart {
                instance: number(),
                hardpoint: hardpoint.id,
                part: InternId::of(part),
                integrity: 1_000,
                heat: 0,
                wait_ms: 0,
                on: true,
                hot: false,
            })
        })
        .collect()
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
