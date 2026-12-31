//! The ships that the story of a game has, such as the Ebon Hawk.
//!
//! The areas of the games show such a ship where it stands, and their doors lead into the area
//! inside of it. The variables of the scripts say on which planet it is. A record of the kind
//! `site` tells the universe which variable and which number belong to the site
//! ([`space_api::records::StoryShipRecord`]).
//!
//! In a campaign with flights the universe has this ship as soon as a variable names a site for
//! it. The ship is moored there ([`Travel::Moored`]). It rests in a cell of its own, like a ship
//! that waits above an area, because the area shows it already. The people in its inside walk
//! about and take the seats as in every other ship, and the pilot can take off. When the story
//! names another site, the ship goes there. Until then it stays wherever the players fly it.
//!
//! The same variables decide about the ports of stations. A site such as the Star Forge names a
//! ship of the story and has no landing place. A port into it is open only while the story has the
//! ship there. A site such as Yavin Station names the ship too, but its field `port_stays_open`
//! keeps the port open for every other ship.

use std::collections::{BTreeMap, BTreeSet};

use sim_core::universe::CrossingEntry;
use sim_core::{CellId, CellKind, CraftPos, DetQuat, InternId, SimId};
use sim_world::craft::RigidState;
use sim_world::travel::{Descent, Goal, Refusal, Travel};
use space_api::SiteDef;
use space_api::records::StoryShipRecord;

use crate::action::TravelOrder;
use crate::input::Seat;
use crate::script::global;
use crate::universe::Universe;
use crate::universe_space::place;
use crate::universe_travel::TravelStep;
use crate::world::craft_spawn;
use crate::world::craft_travel::Ship;

/// A ship that the story has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct StoryShip {
    pub ship: SimId,
    /// Where the story had it last. The players can have flown it to another place since then.
    pub site: InternId,
}

/// Where a ship is now.
pub(crate) enum Found {
    In(CellId),
    /// In a stored cell that has to run first.
    Stored,
    /// It was destroyed.
    Nowhere,
}

impl Universe {
    /// The sites where the story has its ships now, each under the record of the ship. When the
    /// variables name several sites, it is the first one by number. A ship without a record is
    /// left out.
    fn story_sites(&self) -> BTreeMap<InternId, InternId> {
        let mut found = BTreeMap::new();
        let cell = (self.active_cell_ids().first()).and_then(|cell| self.cell(*cell));
        let Some(cell) = cell else {
            return found;
        };
        let level = cell.sim().level();
        let sites = level.universe().sites();
        for site in sites.filter(|site| site.of.is_some()) {
            for story in &site.record.story_ships {
                let ship = InternId::of(&story.ship);
                if self.story_has(story) && level.vehicles().vehicle(ship).is_some() {
                    found.entry(ship).or_insert(site.id);
                }
            }
        }
        found
    }

    /// Whether the variables of the scripts say that the ship of `story` is at its site.
    fn story_has(&self, story: &StoryShipRecord) -> bool {
        global(&self.campaign().scripts.numbers, &story.global) == Some(&story.is)
    }

    /// Whether people can go through a port of a station into `site`. A site with ships of the
    /// story and without a landing place is open only while one of these ships is there, unless
    /// its record keeps the port open. Every other site is always open.
    pub(crate) fn story_opens(&self, site: &SiteDef) -> bool {
        let (ships, landings) = (&site.record.story_ships, &site.record.landings);
        let waits = !ships.is_empty() && landings.is_empty() && !site.record.port_stays_open;
        !waits || ships.iter().any(|story| self.story_has(story))
    }

    /// Moors the ships of the story where its variables say. The answer is who came into another
    /// cell. A ship that is still busy goes there later.
    pub(crate) fn moor_ships(&mut self) -> Vec<CrossingEntry> {
        self.space.sought.clear();
        let mut went = Vec::new();
        if !self.moves_players() {
            return went;
        }
        for (class, site) in self.story_sites() {
            let own = self.space.story_ships.get(&class).copied();
            if own.is_some_and(|own| own.site == site) {
                continue;
            }
            let found = own.map_or(Found::Nowhere, |own| self.find_ship(own.ship));
            let moored = match (own, found) {
                (_, Found::Stored) => None,
                (Some(own), Found::In(cell)) => self
                    .moor((cell, own.ship), site, &mut went)
                    .then_some(own.ship),
                _ => self.new_story_ship(class, site),
            };
            if let Some(ship) = moored {
                (self.space.story_ships).insert(class, StoryShip { ship, site });
            }
        }
        went
    }

    /// Looks for the ship `id`. A stored cell that has it is brought back, or its area is asked
    /// for.
    pub(crate) fn find_ship(&mut self, id: SimId) -> Found {
        if let Some(cell) = self.entity_cell(id) {
            return Found::In(cell);
        }
        let stored: Vec<CellId> = (self.stashed_cells().iter()).map(|(id, _)| *id).collect();
        for cell in stored {
            let Some(entry) = self.stored(cell) else {
                continue;
            };
            let (frame, module) = (entry.frame, entry.module_name.to_ascii_lowercase());
            let Ok(state) = entry.decompress() else {
                continue;
            };
            if !(state.snapshot.entities.iter()).any(|entity| entity.id == id) {
                continue;
            }
            if frame.kind != CellKind::Space {
                // A ship in an area that the host cannot load any longer is lost.
                if self.space.missing.contains(&module) {
                    return Found::Nowhere;
                }
                self.space.sought.insert(module);
                return Found::Stored;
            }
            let active = self.active_cell_ids();
            let like = std::iter::once(self.space.like(cell)).chain(active);
            let level = like.into_iter().find_map(|like| self.open_level(like));
            return match level.is_some_and(|level| self.wake_cell(cell, frame, level)) {
                true => Found::In(cell),
                false => Found::Stored,
            };
        }
        Found::Nowhere
    }

    /// Moors the ship `id` at `site`. The answer is false while it is docked, while it is in a
    /// jump, between space and an area, and while a player sits in it. A fast flight of several
    /// ships ends, and the others stay where they are then.
    fn moor(
        &mut self,
        (cell, id): (CellId, SimId),
        site: InternId,
        went: &mut Vec<CrossingEntry>,
    ) -> bool {
        let Some(ship) = self.ship(cell, id) else {
            return false;
        };
        let is_moored = matches!(ship.travel, Some(Travel::Moored(_)));
        let is_away = matches!(ship.travel, Some(Travel::Jump(_) | Travel::Descent(_)));
        if is_away || self.is_attached(id, cell) || !is_moored && self.has_somebody((cell, id)) {
            return false;
        }
        if let Some(Travel::Cruise(cruise)) = ship.travel
            && !self.is_alone(cell, &[id])
        {
            // The ships that fly along come out here. They do not go to the site.
            let Some(sky) = self.sky(cell) else {
                return false;
            };
            self.end_cruise((cell, id), &cruise, &ship, &sky);
        }
        let mut home = cell;
        if self.space.journeys.lead(cell) != Some(id) {
            let at = (self.frames().get(&cell)).map(|frame| place(frame, ship.at));
            let new = at.and_then(|at| self.new_cell_over(cell, at));
            let Some(new) = new else {
                return false;
            };
            if !self.can_go_with_riders(id, cell, new) {
                self.end_cell(new);
                return false;
            }
            went.extend(self.send(&[id], cell, new));
            home = new;
        }
        self.moor_here(home, id, site);
        true
    }

    /// Whether a player sits in the ship `id` in the cell `cell`.
    fn has_somebody(&mut self, (cell, id): (CellId, SimId)) -> bool {
        let homes = self.seat_cells();
        let crew = self.crew_of(cell, id);
        crew.iter().any(|seat| homes.get(seat) == Some(&cell))
    }

    /// The ship `id` rests in `cell`, its own cell, at `site`.
    pub(crate) fn moor_here(&mut self, cell: CellId, id: SimId, site: InternId) {
        self.set_out((cell, id), &[id], Travel::Moored(site));
        self.told(id, TravelStep::Landed(site));
    }

    /// A new ship with the record `class`, moored at `site`.
    fn new_story_ship(&mut self, class: InternId, site: InternId) -> Option<SimId> {
        let is_free = |cell: &CellId| {
            let frame = self.frames().get(cell);
            frame.is_some_and(|frame| frame.parent.is_none())
        };
        let from = self.active_cell_ids().into_iter().find(is_free)?;
        let at = self.frames().get(&from)?.origin_mm;
        let home = self.new_cell_over(from, at)?;
        self.refill_leases();
        let body = RigidState::at(CraftPos::default(), DetQuat::IDENTITY);
        let made = (self.cell_mut(home))
            .and_then(|cell| craft_spawn::standing(&mut cell.sim_mut().world, class, body));
        let Some(id) = made else {
            self.end_cell(home);
            return None;
        };
        self.moor_here(home, id, site);
        Some(id)
    }

    /// Whether the story has the ship `id` with the record `class` at `site`.
    pub(crate) fn is_home_of(&self, class: InternId, id: SimId, site: InternId) -> bool {
        let own = StoryShip { ship: id, site };
        self.space.story_ships.get(&class) == Some(&own)
    }

    /// The ships of the story whose inside is an area with a player in it. The doors of the game
    /// bring the players there, so the area does not have to follow the ship yet.
    pub(crate) fn story_ships_with(&self, homes: &BTreeMap<Seat, CellId>) -> Vec<SimId> {
        let used: BTreeSet<CellId> = homes.values().copied().collect();
        let mut ships = Vec::new();
        for (class, own) in &self.space.story_ships {
            let inside = (self.entity_cell(own.ship))
                .and_then(|home| self.inside_of_ship(home, *class))
                .and_then(|inside| inside.area);
            let area = inside.and_then(|area| self.area_of(&area.module));
            if area.is_some_and(|area| used.contains(&area)) {
                ships.push(own.ship);
            }
        }
        ships
    }

    /// Carries out `order` for the ship `id` that is moored at `site`. It can only take off.
    pub(crate) fn cast_off(
        &mut self,
        (cell, id): (CellId, SimId),
        ship: &Ship,
        site: InternId,
        order: TravelOrder,
    ) -> Result<(), Refusal> {
        if order != TravelOrder::Go(Goal::Launch) {
            return Err(Refusal::NotNow);
        }
        if !ship.flies_in_space {
            return Err(Refusal::NoWay);
        }
        let sky = self.sky(cell).ok_or(Refusal::NotNow)?;
        let site = sky.catalog.site(site).ok_or(Refusal::NoWay)?;
        let descent = Descent {
            site: site.id,
            is_up: true,
            until_ms: self.campaign().clock.time_ms + u64::from(site.record.least_ms),
        };
        self.put_travel(cell, id, Some(Travel::Descent(descent)));
        self.told(id, TravelStep::Launched(site.id));
        Ok(())
    }
}
