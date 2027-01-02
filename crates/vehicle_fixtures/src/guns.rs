//! What the checks in `vehicle_probes::guns` and in other crates begin with.

use crate::CELL;
use crate::COURIER;
use crate::Drive;
use crate::vehicles;
use collision::BoxWorld;
use sim::{Command, buttons};
use sim_core::{CraftPos, InternId, Medium, PartInstanceId, SimId};
use sim_world::craft::{CraftPilot, CraftShot, CraftState, CraftSystems, RigidState};
use std::sync::Arc;
use vehicle_api::{VehicleCatalog, turned};

/// The points of a new hull, or those of the record.
pub type Hull = Option<i32>;

pub const WHOLE: Hull = None;

/// The player at the guns of a courier.
pub struct Fight {
    pub drive: Drive,
}

/// A command that fires and does nothing else.
pub fn firing() -> Command {
    Command {
        buttons: buttons::ATTACK,
        ..Command::default()
    }
}

impl Fight {
    /// Open space with the player's courier in it.
    pub fn new() -> Result<Self, String> {
        Self::among(BoxWorld::new(), WHOLE)
    }

    pub fn among(solids: BoxWorld, state: Hull) -> Result<Self, String> {
        Self::with(Drive::on_foot(solids, vehicles()?, true)?, state)
    }

    /// Open space with the vehicles of `catalog`.
    pub fn among_vehicles(catalog: VehicleCatalog) -> Result<Self, String> {
        Self::with(Drive::on_foot(BoxWorld::new(), catalog, true)?, WHOLE)
    }

    /// A level without a module, as real open space is. The origin of its cell can
    /// move.
    pub fn in_the_void() -> Result<Self, String> {
        let catalog = Arc::new(vehicles()?);
        let level = crate::docks::level_of("void", BoxWorld::new(), &catalog);
        Self::with(Drive::in_level(level, true)?, WHOLE)
    }

    pub fn with(mut drive: Drive, state: Hull) -> Result<Self, String> {
        let soles = crate::soles(&drive.character()?);
        let at = [soles[0] - 6.5, soles[1] - 0.6, soles[2] + 1.0];
        drive.craft = put(&mut drive, COURIER, at, (0.0, [0.0; 3]), (state, None))?;
        let mut fight = Self { drive };
        fight.drive.enter(0);
        fight.drive.seated(0)?;
        Ok(fight)
    }

    /// The middle of the player's ship.
    pub fn middle(&mut self) -> Result<[f32; 3], String> {
        Ok(self.drive.body()?.body.pos.metres_f32())
    }

    /// Puts another craft `at` metres from the player's ship, turned to the left
    /// by `yaw` degrees and with `vel` metres per second.
    pub fn target(
        &mut self,
        vehicle: &str,
        at: [f32; 3],
        yaw: f32,
        vel: [f32; 3],
    ) -> Result<SimId, String> {
        let middle = self.middle()?;
        let at = std::array::from_fn(|axis| middle[axis] + at[axis]);
        put(&mut self.drive, vehicle, at, (yaw, vel), (WHOLE, None))
    }

    pub fn hull(&mut self, craft: SimId) -> Result<i32, String> {
        Ok(self.systems(craft)?.hull)
    }

    pub fn systems(&mut self, craft: SimId) -> Result<CraftSystems, String> {
        systems(self.drive.universe.craft(craft))
    }

    pub fn shots(&mut self) -> Result<Vec<CraftShot>, String> {
        Ok(self.drive.snapshot()?.shots)
    }

    /// Fires for `ticks` and returns the shots, each once.
    pub fn fire(&mut self, ticks: u64) -> Result<Vec<CraftShot>, String> {
        let mut fired = Vec::new();
        for _ in 0..ticks {
            self.drive.step(firing(), None);
            let shots = self.shots()?;
            let now = shots.last().map(|shot| shot.start_ms);
            let known = fired.last().map(|shot: &CraftShot| shot.start_ms);
            if now > known {
                fired.extend(shots.iter().filter(|shot| Some(shot.start_ms) == now));
            }
        }
        Ok(fired)
    }

    pub fn wait(&mut self, seconds: f32) {
        self.drive.run(Command::default(), seconds);
    }
}

pub fn systems(state: Option<CraftState>) -> Result<CraftSystems, String> {
    (state.and_then(|state| state.systems)).ok_or("the craft has no systems".into())
}

/// Puts a craft into the cell. Its shields are off, so every hit reaches the hull, and
/// so are its missile launchers.
pub fn put(
    drive: &mut Drive,
    vehicle: &str,
    at: [f32; 3],
    way: (f32, [f32; 3]),
    (hull, pilot): (Hull, Option<CraftPilot>),
) -> Result<SimId, String> {
    let catalog = Arc::clone(drive.level.vehicles());
    put_as(drive, vehicle, at, way, |craft| {
        only_guns(&catalog, craft);
        if let (Some(systems), Some(hull)) = (&mut craft.systems, hull) {
            systems.hull = hull;
        }
        craft.pilot = pilot;
    })
}

/// Switches the shield generators and the missile launchers of a new craft off.
pub fn only_guns(catalog: &VehicleCatalog, craft: &mut CraftState) {
    let Some(systems) = &mut craft.systems else {
        return;
    };
    systems.shields = [0; 4];
    for part in &mut systems.parts {
        let has_shield = (catalog.part(part.part)).is_some_and(|part| part.record.shield.is_some());
        let gun = catalog.gun(part.part);
        let is_launcher = gun.is_some_and(|gun| gun.shot.record.guidance.is_some());
        part.on = !has_shield && !is_launcher;
    }
}

/// Puts a craft into the cell after `change` had its way with it.
pub fn put_as(
    drive: &mut Drive,
    vehicle: &str,
    at: [f32; 3],
    (yaw, vel): (f32, [f32; 3]),
    change: impl FnOnce(&mut CraftState),
) -> Result<SimId, String> {
    let catalog = Arc::clone(drive.level.vehicles());
    let def = (catalog.vehicle(InternId::of(vehicle))).ok_or("there is no such vehicle")?;
    let at = CraftPos::from_metres(at.map(f64::from)).ok_or("the place is out of reach")?;
    let body = RigidState {
        vel,
        ..RigidState::at(at, turned([yaw, 0.0, 0.0]))
    };
    let mut parts = 0;
    let mut craft = catalog.new_craft(def, body, Medium::Vacuum, || {
        parts += 1;
        PartInstanceId(parts)
    });
    change(&mut craft);
    (drive.universe.spawn_craft_in_cell(CELL, &craft)).ok_or("no number is left".into())
}
