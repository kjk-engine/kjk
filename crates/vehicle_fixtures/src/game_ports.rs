//! What the checks in `vehicle_probes::game_ports` and in other crates begin with.

use crate::COURIER;
use crate::traffic::id;
use crate::travel::Trip;
use sim_core::{CraftPos, DetQuat, Medium, PartInstanceId, SimId};
use sim_world::craft::{CraftPilot, RigidState};

impl Trip {
    /// A courier with an AI pilot of `faction` comes `out` metres from the middle of `station`.
    pub fn comes(&mut self, faction: u8, station: SimId, out: [f32; 3]) -> Result<SimId, String> {
        let universe = &mut self.drive.universe;
        let hub = (universe.craft(station).and_then(|craft| craft.body)).ok_or("no station")?;
        let at = CraftPos::from_metres(hub.body.point(out)).ok_or("out of reach")?;
        let vehicles = std::sync::Arc::clone(self.drive.level.vehicles());
        let courier = vehicles.vehicle(id(COURIER)).ok_or("no courier")?;
        let body = RigidState::at(at, DetQuat::IDENTITY);
        let mut craft = vehicles.new_craft(courier, body, Medium::Vacuum, PartInstanceId::default);
        craft.pilot = Some(CraftPilot::new(id("kjk.vehicles:pilot/regular"), faction));
        let cell = universe.entity_cell(station).ok_or("no cell")?;
        (universe.spawn_craft_in_cell(cell, &craft)).ok_or("no number is left".into())
    }

    /// Whether `one` and `other` fire within `seconds`.
    pub fn who_fires(
        &mut self,
        [one, other]: [SimId; 2],
        seconds: usize,
    ) -> Result<[bool; 2], String> {
        let mut fires = [false; 2];
        for _ in 0..seconds * 10 {
            self.fly(Default::default(), 0.1)?;
            for cell in self.drive.universe.active_cell_ids() {
                let Some(cell) = self.drive.universe.cell_mut(cell) else {
                    continue;
                };
                for shot in &cell.snapshot().shots {
                    fires[0] |= shot.shooter == one;
                    fires[1] |= shot.shooter == other;
                }
            }
        }
        Ok(fires)
    }
}
