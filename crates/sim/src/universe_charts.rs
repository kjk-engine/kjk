//! The charts of the ships that fly through a galaxy with a generator.
//!
//! Once a second the universe looks where the ships with players are, and where ships travel
//! to. The sectors of these star systems go into the charts of the ships
//! ([`sim_world::travel::Charts`]). At the beginning of each tick every cell learns the systems
//! in the charts of its ships and around them (`craft_charts`). So a pilot can choose between
//! the systems nearby, and a system is there before the ship arrives.
//!
//! A ship that comes back to systems that no generator made has no charts any longer.

use std::collections::BTreeSet;
use std::sync::Arc;

use sim_core::{CellId, InternId, SimId};
use sim_world::travel::{Goal, Travel};

use crate::universe::Universe;
use crate::universe_space::ships_in;
use crate::universe_travel::{Origin, Sky};
use crate::world::{craft_charts, craft_travel};

impl Universe {
    /// The part at the beginning of a tick in which each cell learns the star systems of its
    /// ships.
    pub(crate) fn follow_charts(&mut self) {
        if !self.space_lives() {
            return;
        }
        for id in self.active_cell_ids() {
            if let Some(cell) = self.cell_mut(id) {
                cell.follow_charts();
            }
        }
        // Who stands in a room of a ship looks at the same stars as the pilot.
        for (inside, ship) in self.decks() {
            let around = self.entity_cell(ship).and_then(|cell| self.cell(cell));
            let Some(stars) = around.map(|cell| Arc::clone(cell.sim().level().universe())) else {
                continue;
            };
            if let Some(cell) = self.cell_mut(inside)
                && !Arc::ptr_eq(cell.sim().level().universe(), &stars)
            {
                cell.set_stars(stars);
            }
        }
    }

    /// Writes the charts of the ships that have a player on board or travel.
    pub(crate) fn chart_ships(&mut self) {
        for cell in self.open_cells() {
            let Some(sky) = self.sky(cell) else {
                continue;
            };
            if sky.catalog.generated_galaxies().next().is_none() {
                continue;
            }
            let here = match self.zone_at(cell) {
                Some((Origin::At(place), _)) => sky.system_of(place),
                Some((Origin::In { system, .. }, _)) => Some(system),
                _ => None,
            };
            let ships = self.crewed(cell);
            if ships.iter().any(|ship| ship.has_players) {
                self.remember_sector(here, &sky);
            }
            let mut systems: BTreeSet<InternId> = here.into_iter().collect();
            for travel in ships.iter().filter_map(|ship| ship.travel) {
                systems.extend(sky.ends_of(travel).into_iter().flatten());
            }
            let is_known = |system: &InternId| sky.catalog.system(*system).is_some();
            if systems.is_empty() || !systems.iter().all(is_known) {
                // A ship between the stars keeps the charts that it has.
                continue;
            }
            let known = &self.campaign().scripts.galaxy.generated.made_by;
            let charts = sky.catalog.charts_of(systems, known).map(Arc::new);
            if let Some(cell) = self.cell_mut(cell) {
                for ship in ships {
                    if craft_charts::of(cell.peek(), ship.id) != charts {
                        craft_charts::put(&mut cell.sim_mut().world, ship.id, charts.clone());
                    }
                }
            }
        }
    }

    /// The ships in `cell` that have a player on board or travel, by rising number.
    fn crewed(&mut self, cell: CellId) -> Vec<Crewed> {
        let Some(here) = self.cell_mut(cell) else {
            return Vec::new();
        };
        let travelling = craft_travel::travelling(here.peek());
        let ships = ships_in(here).into_iter().map(|(id, ..)| (id, [0; 3]));
        let ships: Vec<_> = ships.collect();
        let crews = self.crews(cell, &ships);
        (ships.iter().zip(crews))
            .map(|((id, _), crew)| Crewed {
                id: *id,
                has_players: !crew.is_empty(),
                travel: (travelling.iter()).find_map(|(own, on)| (own == id).then_some(*on)),
            })
            .filter(|ship| ship.has_players || ship.travel.is_some())
            .collect()
    }

    /// Notes that somebody was in the sector of `system`, and what made its galaxy. A later
    /// version of the generator does not change that galaxy in this game.
    fn remember_sector(&mut self, system: Option<InternId>, sky: &Sky) {
        let known = &self.campaign().scripts.galaxy.generated;
        let Some(new) = sky.catalog.charts_of(system, &known.made_by) else {
            return;
        };
        if !new.sectors.is_subset(&known.sectors) {
            self.change_campaign(|campaign| campaign.scripts.galaxy.generated.join(&new));
        }
    }
}

/// A ship that needs charts.
struct Crewed {
    id: SimId,
    has_players: bool,
    travel: Option<Travel>,
}

impl Sky {
    pub(crate) fn system_of(&self, place: InternId) -> Option<InternId> {
        Some(self.catalog.place(place)?.system)
    }

    /// The star systems that a journey leads from and to. Something can pull a ship out of its
    /// jump. Its pilot can then go on, or go back.
    fn ends_of(&self, travel: Travel) -> [Option<InternId>; 2] {
        match travel {
            Travel::Cruise(cruise) => [Some(cruise.system), None],
            Travel::Jump(jump) => {
                let from = Some(jump.from).filter(|from| *from != InternId::NONE);
                [from, self.system_of(jump.to)]
            }
            Travel::Descent(descent) => {
                let site = self.catalog.site(descent.site);
                [site.and_then(|site| self.system_of(site.of)), None]
            }
            Travel::Moored(site) => {
                let site = self.catalog.site(site);
                [site.and_then(|site| self.system_of(site.of)), None]
            }
            Travel::Charging {
                goal: Goal::Jump(to),
                ..
            } => [self.system_of(to), None],
            Travel::Charging { .. } => [None, None],
        }
    }
}
