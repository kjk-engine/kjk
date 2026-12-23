//! Dock ports: which hardpoints they are, and where a port holds a ship.
//!
//! A dock port is a hardpoint of the kind `dock`. It looks out of its vehicle
//! along the X axis of the hardpoint, and its Z axis is up. Two ports that hold
//! each other are at the same place, look at each other and have the same up.

use sim_core::quat::DVec3;
use sim_core::{CraftPos, DetQuat};
use sim_world::craft::RigidState;

use crate::catalog::{HardpointDef, VehicleDef, turned};

/// The kind of a hardpoint that is a dock port.
pub const DOCK: &str = "dock";

/// Half the depth, the width and the height of the doorway in a port whose
/// record has no `half`, in metres.
const DOORWAY_M: [f32; 3] = [0.5, 0.8, 1.25];

/// A dock port of a vehicle.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DockPort {
    /// The place of the port among the vehicle's hardpoints.
    pub number: u8,
    pub size: u8,
    /// The port, seen from the middle of the vehicle.
    pub at: RigidState,
    /// Half the depth, the width and the height of the doorway, in metres.
    pub half: [f32; 3],
}

impl DockPort {
    fn of(number: usize, hardpoint: &HardpointDef) -> Option<Self> {
        let record = &hardpoint.record;
        if !hardpoint.is_dock() {
            return None;
        }
        let at = CraftPos::from_metres(record.at.map(f64::from))?;
        Some(Self {
            number: u8::try_from(number).ok()?,
            size: record.size,
            at: RigidState::at(at, turned(record.turn_deg)),
            half: record.half.unwrap_or(DOORWAY_M),
        })
    }

    /// The way out of the port, along the axes of the vehicle.
    pub fn out(&self) -> DVec3 {
        self.at.rot.turn([1.0, 0.0, 0.0])
    }

    /// Up in the port, along the axes of the vehicle.
    pub fn up(&self) -> DVec3 {
        self.at.rot.turn([0.0, 0.0, 1.0])
    }

    /// Where the port `other` of another vehicle holds the vehicle of this port,
    /// seen from the other vehicle.
    pub fn held_by(&self, other: &Self) -> Option<RigidState> {
        let about = DetQuat::about([0.0, 0.0, 1.0], 1.0, 0.0);
        let rot = (other.at.rot.after(about)).after(self.at.rot.inverse());
        let to_port = rot.turn(self.at.pos.metres()).map(|part| -part);
        Some(RigidState::at(other.at.pos.past(to_port)?, rot))
    }
}

impl HardpointDef {
    /// Whether ships dock here.
    pub fn is_dock(&self) -> bool {
        self.record.kinds.iter().any(|kind| kind == DOCK)
    }
}

impl VehicleDef {
    /// The dock ports, in the order of the hardpoints.
    pub fn docks(&self) -> impl Iterator<Item = DockPort> {
        (self.hardpoints.iter().enumerate())
            .filter_map(|(number, hardpoint)| DockPort::of(number, hardpoint))
    }

    /// The dock port with this number.
    pub fn dock(&self, number: u8) -> Option<DockPort> {
        DockPort::of(
            usize::from(number),
            self.hardpoints.get(usize::from(number))?,
        )
    }
}
