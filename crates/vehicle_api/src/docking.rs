//! Dock ports and ramps: which hardpoints they are, and where they lead.
//!
//! A dock port is a hardpoint of the kind `dock`. It looks out of its vehicle
//! along the X axis of the hardpoint, and its Z axis is up. Two ports that hold
//! each other are at the same place, look at each other and have the same up.
//!
//! A hardpoint of the kind `breach` is a place where boarders break through the hull. It
//! is a port too, but only a port whose record says `breaches` docks there.
//!
//! A ramp is a hardpoint of the kind `ramp`. It leads from the inside of a ship to
//! the ground beside it. The X axis of the hardpoint points away from the ship.

use sim_core::quat::DVec3;
use sim_core::{CraftPos, DetQuat};
use sim_world::craft::RigidState;

use crate::catalog::{HardpointDef, VehicleDef, turned};

/// The kind of a hardpoint that is a dock port.
pub const DOCK: &str = "dock";

/// The kind of a hardpoint where boarders break through the hull.
pub const BREACH: &str = "breach";

/// The kind of a hardpoint that is a ramp.
pub const RAMP: &str = "ramp";

/// How many ramps a vehicle can have.
pub const MOST_RAMPS: usize = 2;

/// Half the depth, the width and the height of the doorway in a port or a ramp whose
/// record has no `half`, in metres.
pub(crate) const DOORWAY_M: [f32; 3] = [0.5, 0.8, 1.25];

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
    /// It is a hardpoint of the kind [`BREACH`]. No ship docks with it anywhere.
    pub is_breach: bool,
    /// It docks at a [`BREACH`] of another craft.
    pub breaches: bool,
}

impl DockPort {
    fn of(number: usize, hardpoint: &HardpointDef) -> Option<Self> {
        let record = &hardpoint.record;
        if !hardpoint.is_port() {
            return None;
        }
        let at = CraftPos::from_metres(record.at.map(f64::from))?;
        Some(Self {
            number: u8::try_from(number).ok()?,
            size: record.size,
            at: RigidState::at(at, turned(record.turn_deg)),
            half: record.half.unwrap_or(DOORWAY_M),
            is_breach: !hardpoint.is_dock(),
            breaches: record.breaches,
        })
    }

    /// Whether a ship can dock here with its port `own`.
    pub const fn takes(&self, own: &Self) -> bool {
        !own.is_breach && own.size <= self.size && (own.breaches || !self.is_breach)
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

/// The mod and the name of a component such as `my_mod:hatch` (`HardpointRecord::shut_by`,
/// `VehicleRecord::disconnect_by`).
pub fn component(name: &str) -> Option<(&str, &str)> {
    let (owner, own) = name.split_once(':')?;
    (!owner.is_empty() && !own.is_empty() && !own.contains(':')).then_some((owner, own))
}

/// A ramp of a vehicle.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ramp {
    /// The doorway at the foot of the ramp, seen from the middle of the vehicle.
    pub foot: RigidState,
    /// The doorway inside of the vehicle, which looks the same way. It is the one
    /// at the foot when the inside has the ramp in it.
    pub door: RigidState,
    /// Half the depth, the width and the height of both doorways, in metres.
    pub half: [f32; 3],
}

impl Ramp {
    fn of(hardpoint: &HardpointDef) -> Option<Self> {
        let record = &hardpoint.record;
        if !hardpoint.is_ramp() {
            return None;
        }
        let rot = turned(record.turn_deg);
        let at = |metres: [f32; 3]| {
            let place = CraftPos::from_metres(metres.map(f64::from))?;
            Some(RigidState::at(place, rot))
        };
        Some(Self {
            foot: at(record.at)?,
            door: at(record.door_at.unwrap_or(record.at))?,
            half: record.half.unwrap_or(DOORWAY_M),
        })
    }

    /// Whether people walk down on the ramp, so that the place inside and the one
    /// outside are the same.
    pub fn is_seamless(&self) -> bool {
        self.foot.pos == self.door.pos
    }

    /// How far the door is from the foot, along the axes of the vehicle, in metres.
    pub fn climb(&self) -> DVec3 {
        let (foot, door) = (self.foot.pos.metres(), self.door.pos.metres());
        std::array::from_fn(|axis| door[axis] - foot[axis])
    }
}

impl HardpointDef {
    /// Whether ships dock here.
    pub fn is_dock(&self) -> bool {
        self.is_for(DOCK)
    }

    /// Whether this is a dock port or a place where boarders break in.
    pub fn is_port(&self) -> bool {
        self.is_dock() || self.is_for(BREACH)
    }

    /// Whether the kind `kind` is in the list of the record.
    pub fn is_for(&self, kind: &str) -> bool {
        self.record.kinds.iter().any(|own| own == kind)
    }

    /// Whether people get to the ground here.
    pub fn is_ramp(&self) -> bool {
        self.is_for(RAMP)
    }

    /// Whether this is a doorway, which has no part and no shot hits.
    pub fn is_way(&self) -> bool {
        self.is_port() || self.is_ramp()
    }
}

impl VehicleDef {
    /// The dock ports and the places where boarders break in, in the order of the
    /// hardpoints.
    pub fn docks(&self) -> impl Iterator<Item = DockPort> {
        (self.hardpoints.iter().enumerate())
            .filter_map(|(number, hardpoint)| DockPort::of(number, hardpoint))
    }

    /// The ramps, in the order of the hardpoints.
    pub fn ramps(&self) -> impl Iterator<Item = Ramp> {
        self.hardpoints.iter().filter_map(Ramp::of)
    }

    /// The port with this number.
    pub fn dock(&self, number: u8) -> Option<DockPort> {
        DockPort::of(
            usize::from(number),
            self.hardpoints.get(usize::from(number))?,
        )
    }
}
