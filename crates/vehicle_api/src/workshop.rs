//! Workshops, which repair vehicles and change their parts.
//!
//! There are two kinds. The workshop of a station (`VehicleRecord::repairs_docked`) works on the
//! ships that are docked there. A workshop on the ground (`VehicleRecord::workshop_m`) works on the
//! vehicles and the ships that stand beside it.

use record_types::FieldError;
use sim_core::SimId;
use sim_core::math::{dot, fmax, sub};
use sim_world::craft::{Contact, CraftBody, CraftSystems, RigidState};

use crate::catalog::{VehicleCatalog, VehicleDef};
use crate::records::VehicleRecord;

/// The farthest that a workshop on the ground can reach, in metres.
const MOST_REACH_M: f32 = 200.0;

/// Checks how far the workshop of a vehicle reaches.
pub(crate) fn check(record: &VehicleRecord) -> Result<(), FieldError> {
    match record.workshop_m {
        Some(reach) if !(reach > 0.0 && reach <= MOST_REACH_M) => Err(FieldError::new(
            "workshop_m",
            format!("it is {reach}, and it goes from more than 0 to {MOST_REACH_M}"),
        )),
        _ => Ok(()),
    }
}

impl VehicleDef {
    /// Whether the vehicle has a workshop of either kind.
    pub fn has_workshop(&self) -> bool {
        self.record.repairs_docked || self.record.workshop_m.is_some()
    }

    /// How far the middle of this vehicle at `own` is from `place`, in metres, when its hull is
    /// not farther away than `reach`.
    pub(crate) fn near(&self, own: &RigidState, place: &RigidState, reach: f32) -> Option<f32> {
        let way = place.pos.minus(own.pos);
        let far = dot(way, way).sqrt();
        // The hull is looked at only when it can be close enough.
        let is_near = far <= reach
            || far <= reach + fmax(self.reach, 0.0)
                && self.holds(own.rot.inverse().turn_f32(way), reach);
        is_near.then_some(far)
    }
}

impl VehicleCatalog {
    /// The craft whose workshop works on the craft `own` now. `others` are the crafts of its cell.
    ///
    /// A docked ship has the workshop of its station. Every other vehicle has the nearest workshop
    /// on the ground that reaches its hull and that is not out of action. It has to be slower than
    /// `stands_m_s` there. This number is `None` in open space, where such a workshop does not
    /// work.
    pub fn workshop<'c>(
        &self,
        (own, craft): (SimId, &CraftBody),
        others: impl Iterator<Item = (SimId, &'c CraftBody, Option<&'c CraftSystems>)>,
        stands_m_s: Option<f32>,
    ) -> Option<SimId> {
        let mut others = others.filter(|(id, ..)| *id != own);
        if let Contact::Docked(at, _) = craft.contact {
            let (_, station, _) = others.find(|(id, ..)| *id == at)?;
            let station = self.vehicle(station.class)?;
            return station.record.repairs_docked.then_some(at);
        }
        let most = stands_m_s?;
        let vehicle = self.vehicle(craft.class)?;
        let reaches = |(id, body, systems): (SimId, &CraftBody, Option<&CraftSystems>)| {
            let workshop = self.vehicle(body.class)?;
            let reach = workshop.record.workshop_m?;
            let moves = sub(craft.body.vel, body.body.vel);
            let works = !workshop.is_disabled(systems) && dot(moves, moves) <= most * most;
            let far = (works.then(|| vehicle.near(&craft.body, &body.body, reach))).flatten()?;
            Some((id, far))
        };
        let nearest =
            (others.filter_map(reaches)).reduce(|a, b| if (b.1, b.0) < (a.1, a.0) { b } else { a });
        nearest.map(|(id, _)| id)
    }
}
