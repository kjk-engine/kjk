//! What the checks in `vehicle_probes::story_ships` and in other crates begin with.

use crate::CELL as MEADOW;
use crate::COURIER;
use crate::boarding::stand_at;
use crate::ship_areas::DECK;
use crate::travel::DANTOOINE;
use crate::travel::GUEST;
use crate::travel::PILOT;
use crate::travel::Trip;
use crate::travel::id;
use sim::action::{Action, Goal};
use sim::{Command, Seat, TickInput, TravelStep};
use sim_core::{CellId, SimId};
use sim_world::travel::Travel;

/// Where people stand in the area after leaving the seat of the pilot and of the copilot.
pub const AT_SEATS: [[f32; 3]; 2] = [[39.4, 25.4, 0.0], [40.6, 25.4, 0.0]];

impl Trip {
    /// The scripts set the variable.
    pub fn story_says(&mut self, number: i32) -> Result<(), String> {
        self.drive.universe.change_kept(|campaign| {
            let numbers = &mut campaign.scripts.numbers;
            numbers.insert("where_is_it".to_string(), number);
        });
        self.fly(Command::default(), 1.5)
    }

    /// The couriers of the active cells, each with its cell and its journey.
    pub fn couriers(&mut self) -> Vec<(SimId, CellId, Option<Travel>)> {
        let mut found = Vec::new();
        for cell in self.drive.universe.active_cell_ids() {
            let Some(world) = self.drive.universe.cell_mut(cell) else {
                continue;
            };
            for (ship, craft) in world.snapshot().crafts.iter() {
                if craft.body.is_some_and(|body| body.class == id(COURIER)) {
                    found.push((*ship, cell, craft.travel));
                }
            }
        }
        found
    }

    /// The only courier, which is moored at `site`.
    pub fn moored(&mut self, site: &str) -> Result<SimId, String> {
        match self.couriers()[..] {
            [(ship, cell, Some(Travel::Moored(at)))] if at == id(site) && cell != MEADOW => {
                Ok(ship)
            }
            ref other => Err(format!("no single ship is moored at {site}: {other:?}")),
        }
    }

    /// Both players come into the area of the ship, as through a door of the game, and the first
    /// one takes the seat of the pilot.
    pub fn goes_aboard(&mut self, ship: SimId) -> Result<(), String> {
        if self.drive.universe.cell(DECK).is_none() {
            self.opens(DECK)?;
        }
        for (seat, at) in [PILOT, GUEST].into_iter().zip(AT_SEATS) {
            stand_at(&mut self.drive, seat, (DECK, at))?;
        }
        self.fly(Command::default(), 1.5)?;
        let mut input = TickInput::default();
        let (vehicle, seat) = (ship, 0);
        input.act(PILOT, Action::EnterSeat { vehicle, seat });
        self.tick(&input)?;
        self.fly(Command::default(), 0.5)?;
        (self.ship, self.drive.craft) = (ship, ship);
        self.told.clear();
        self.is_steered()
    }

    /// The moored ship takes off from `site`.
    pub fn casts_off(&mut self, site: &str) -> Result<(), String> {
        self.goes(Goal::Launch)?;
        self.until_told(1.0, TravelStep::Launched(id(site)))?;
        self.until_told(10.0, TravelStep::Risen(id(DANTOOINE)))
    }

    pub fn home_of(&self, seat: Seat) -> Option<CellId> {
        self.drive.universe.seat_cell(seat)
    }
}
