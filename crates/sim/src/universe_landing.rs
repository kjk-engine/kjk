//! How ships fly down to an area and take off from it.
//!
//! An area is a cell like any other one. It is not above the planet that it belongs to,
//! because the coordinates of the universe say nothing of the ground of a planet. A record of
//! the kind `site` joins the two: it names the area, and the body or the station that has it.
//!
//! A ship that lands leaves space with a cell of its own ([`crate::universe_travel`]) and
//! rests in there until the area is loaded and one of its landing places is free. A ship that
//! takes off rests in such a cell too, and comes out above the body like a ship that ends a
//! jump there. The crew stays inside of the ship all the time.

use sim_core::universe::{CellFrame, CrossingEntry};
use sim_core::{CellId, CellKind, InternId, SimId};
use sim_world::travel::{Descent, Goal, Refusal, Travel};
use space_api::{JumpPlan, SiteDef, Spot};

use crate::action::TravelOrder;
use crate::universe::Universe;
use crate::universe_space::{LOOKS_MS, place};
use crate::universe_travel::{Appears, Sky, TravelStep};
use crate::world::craft_spawn;
use crate::world::craft_travel::{self, Ship};

impl Sky {
    /// Whether a ship at `spot` may fly down to `site`. The answer is how long it prepares
    /// and how long the way takes at least.
    pub(crate) fn plan_landing(
        &self,
        spot: Spot,
        ship: &Ship,
        site: InternId,
    ) -> Result<JumpPlan, Refusal> {
        let Spot::In { system, at_mm } = spot else {
            return Err(Refusal::NoWay);
        };
        let site = self.landable(site).ok_or(Refusal::NoSuchPlace)?;
        let of = self.catalog.place(site.of).ok_or(Refusal::NoSuchPlace)?;
        if of.system != system {
            return Err(Refusal::NoSuchPlace);
        }
        if !ship.flies_in_air {
            return Err(Refusal::NoWay);
        }
        let rules = self.catalog.travel_in(system).ok_or(Refusal::NoWay)?;
        let ask = self.cruising(ship, (system, at_mm), Some(site.of));
        Ok(JumpPlan {
            charge_ms: rules.lands(&ask, site.of)?,
            jump_ms: site.record.least_ms,
            stages: 0,
        })
    }

    /// The site where a ship lands that is sent to `to`. That is a site, or a body or a station
    /// that has one. Of several sites it is the first one by name.
    pub(crate) fn landing_at(&self, to: InternId) -> Option<InternId> {
        let own = self.landable(to);
        let sites = || self.catalog.landable().filter(|site| site.of == to);
        own.or_else(|| sites().min_by(|a, b| a.name.cmp(&b.name)))
            .map(|site| site.id)
    }

    fn landable(&self, site: InternId) -> Option<&SiteDef> {
        let site = self.catalog.site(site)?;
        (site.of.is_some() && !site.record.landings.is_empty()).then_some(site)
    }

    /// The site of the area `area`.
    fn launch_site(&self, area: &str) -> Result<&SiteDef, Refusal> {
        self.catalog.landable_in(area).ok_or(Refusal::NoWay)
    }

    /// How long `ship` prepares before it takes off in the area `area`, in milliseconds.
    fn plan_launch(&self, ship: &Ship, area: &str) -> Result<u32, Refusal> {
        let site = self.launch_site(area)?;
        let of = self.catalog.place(site.of).ok_or(Refusal::NoWay)?;
        let rules = self.catalog.travel_in(of.system).ok_or(Refusal::NoWay)?;
        Ok(rules.launch_ms(&self.arrival(ship.class, of.id, 0)))
    }
}

impl Universe {
    /// The areas that ships fly down to and that no active cell has, by rising number. The
    /// host loads them. A ship waits above an area until its cell is active. The areas behind the
    /// open ports where a player's ship is docked are among them, also when they run, so that the
    /// host does not store them. An area that the host could not load is left out
    /// ([`Self::refuse_module`]).
    pub fn wanted_sites(&mut self) -> Vec<InternId> {
        let mut wanted = Vec::new();
        for cell in self.active_cell_ids() {
            let ships = (self.cell_mut(cell)).map(|cell| craft_travel::travelling(cell.peek()));
            let ships = ships.unwrap_or_else(Vec::new);
            if ships.is_empty() {
                continue;
            }
            let Some(sky) = self.sky(cell) else {
                continue;
            };
            let sites = ships.iter().filter_map(|(_, travel)| down_to(travel));
            wanted.extend(sites.filter(|site| {
                if self.space.elsewhere.contains_key(site) {
                    return false;
                }
                let site = sky.landable(*site);
                site.is_some_and(|site| self.area_of(&site.area).is_none())
            }));
        }
        let joined = self.joined_crafts();
        for gate in self.gates(&joined) {
            if !gate.is_shut && !self.crew_of(gate.home, gate.ship).is_empty() {
                wanted.push(gate.site);
            }
        }
        wanted.sort_unstable();
        wanted.dedup();
        if !self.space.no_areas.is_empty() {
            wanted.retain(|site| {
                let area = self.area_of_site(*site);
                area.is_none_or(|area| !self.has_no_area(&area))
            });
        }
        wanted
    }

    /// The host cannot load the area `module`. The answer is whether a ship wants to land there or
    /// is at an open port that leads there.
    pub(crate) fn refuse_site(&mut self, module: &str) -> bool {
        let is_wanted = self.wanted_sites().into_iter().any(|site| {
            let area = self.area_of_site(site);
            area.is_some_and(|area| area.eq_ignore_ascii_case(module))
        });
        if is_wanted {
            self.space.no_areas.insert(module.to_ascii_lowercase());
        }
        is_wanted
    }

    /// Whether the area `module` does not run and the host could not load it.
    fn has_no_area(&self, module: &str) -> bool {
        (self.space.no_areas).contains(&module.to_ascii_lowercase())
            && self.area_of(module).is_none()
    }

    /// The area of the site `site`, as the star systems around the ships know it. Only they have
    /// the sites of a generated system.
    pub fn area_of_site(&self, site: InternId) -> Option<String> {
        self.active_cell_ids().into_iter().find_map(|cell| {
            let stars = self.cell(cell)?.sim().level().universe();
            Some(stars.site(site)?.area.clone())
        })
    }

    /// The active cell of the area `module`.
    pub(crate) fn area_of(&self, module: &str) -> Option<CellId> {
        (self.frames().values())
            .filter(|frame| frame.kind != CellKind::Space)
            .map(|frame| frame.id)
            .find(|id| {
                let level = self.cell(*id).map(|cell| cell.sim().level());
                level.is_some_and(|level| level.name().eq_ignore_ascii_case(module))
            })
    }

    fn area_name(&self, cell: CellId) -> Option<String> {
        Some(self.cell(cell)?.sim().level().name().to_string())
    }

    /// Carries out `order` for the ship `id` that is in the area `cell`.
    pub(crate) fn order_launch(
        &mut self,
        (cell, id): (CellId, SimId),
        ship: &Ship,
        order: TravelOrder,
    ) -> Result<(), Refusal> {
        match (order, ship.travel) {
            (TravelOrder::Stop, Some(Travel::Charging { goal, .. })) => {
                self.stop(cell, id, goal);
                return Ok(());
            }
            (TravelOrder::Go(Goal::Launch), None) => {}
            _ => return Err(Refusal::NotNow),
        }
        let sky = self.sky(cell).ok_or(Refusal::NotNow)?;
        let area = self.area_name(cell).ok_or(Refusal::NotNow)?;
        let charge_ms = sky.plan_launch(ship, &area)?;
        if !ship.flies_in_space {
            return Err(Refusal::NoWay);
        }
        self.launch_berth(cell, id, ship).ok_or(Refusal::NotNow)?;
        self.begin_charge((cell, id), Goal::Launch, charge_ms);
        Ok(())
    }

    /// The cell into which the ship `id` takes off from the area `cell`.
    fn launch_berth(&mut self, cell: CellId, id: SimId, ship: &Ship) -> Option<CellId> {
        let known = self.known_berth(id);
        if known.is_some() && self.has_passengers(id) {
            return known;
        }
        let frame = self.frames().get(&cell).copied()?;
        let seats = self.crew_of(cell, id);
        let new = match known {
            Some(known) => known,
            None => self.new_cell_over(cell, place(&frame, ship.at))?,
        };
        self.keep_berth(id, new, seats);
        Some(new)
    }

    /// Lets a ship that has prepared for it take off. The time was over at `until_ms`.
    pub(crate) fn launch(
        &mut self,
        (cell, id): (CellId, SimId),
        ship: &Ship,
        until_ms: u64,
        went: &mut Vec<CrossingEntry>,
    ) -> Result<(), Refusal> {
        let sky = self.sky(cell).ok_or(Refusal::NotNow)?;
        let area = self.area_name(cell).ok_or(Refusal::NotNow)?;
        let site = sky.launch_site(&area)?;
        let home = self.launch_berth(cell, id, ship);
        let home = home.ok_or(Refusal::NotNow)?;
        if !self.crew_has_berth(id, until_ms) {
            return Ok(());
        }
        if !self.reaches_berth((cell, id), &[id], home) {
            return Err(Refusal::NotNow);
        }
        went.extend(self.send(&[id], cell, home));
        let descent = Descent {
            site: site.id,
            is_up: true,
            until_ms: self.campaign().clock.time_ms + u64::from(site.record.least_ms),
        };
        self.set_out((home, id), &[id], Travel::Descent(descent));
        self.told(id, TravelStep::Launched(site.id));
        Ok(())
    }

    /// A tick of a ship between space and an area.
    pub(crate) fn descend(
        &mut self,
        (cell, id): (CellId, SimId),
        descent: Descent,
        went: &mut Vec<CrossingEntry>,
    ) {
        let clock = self.campaign().clock;
        let before = clock.time_ms.saturating_sub(u64::from(clock.msec));
        let is_first = before < descent.until_ms;
        let is_look = before / LOOKS_MS != clock.time_ms / LOOKS_MS;
        if clock.time_ms < descent.until_ms || !(is_first || is_look) {
            return;
        }
        let (Some(ship), Some(sky)) = (self.ship(cell, id), self.sky(cell)) else {
            return;
        };
        if self
            .ends_elsewhere(&Travel::Descent(descent), &sky)
            .is_some()
        {
            return;
        }
        // A ship can leave a site without a landing place, but it cannot come back.
        let site = match descent.is_up {
            true => sky.catalog.site(descent.site),
            false => sky.landable(descent.site),
        };
        let Some(site) = site.filter(|site| site.of.is_some()) else {
            // The site is gone, because the game goes on with other records.
            return self.strand((cell, id), &ship);
        };
        if !descent.is_up {
            went.extend(self.land((cell, id), &ship, (site, descent.until_ms)));
            return;
        }
        if !self.crew_has_berth(id, descent.until_ms) {
            return;
        }
        match self.appear((cell, id), &ship, (site.of, true), &sky) {
            Appears::Yes => self.told(id, TravelStep::Risen(site.of)),
            Appears::Later => {}
            Appears::Nowhere => self.strand((cell, id), &ship),
        }
    }

    /// Puts a ship that comes down on a free landing place of the area. It waits for the
    /// area, for the clients of its crew and for a place. The crew is told when the host cannot
    /// load the area and when there is no place, because the pilot can stop the landing.
    fn land(
        &mut self,
        (cell, id): (CellId, SimId),
        ship: &Ship,
        (site, until_ms): (&SiteDef, u64),
    ) -> Vec<CrossingEntry> {
        if self.is_home_of(ship.class, id, site.id) {
            self.moor_here(cell, id, site.id);
            return Vec::new();
        }
        let Some(area) = self.area_of(&site.area) else {
            if self.has_no_area(&site.area) {
                self.tell_waiting((cell, id), Refusal::NoArea);
            }
            return Vec::new();
        };
        if self.known_berth(id) != Some(area) {
            let seats = self.crew_of(cell, id);
            self.keep_berth(id, area, seats);
        }
        if !self.crew_has_berth(id, until_ms) {
            return Vec::new();
        }
        let body = self.cell_mut(area).and_then(|cell| {
            let world = &mut cell.sim_mut().world;
            let mut places = site.record.landings.iter();
            places.find_map(|place| craft_spawn::landed(world, (id, ship.class), place))
        });
        let Some(body) = body else {
            self.tell_waiting((cell, id), Refusal::NoRoom);
            return Vec::new();
        };
        let frames = (self.frames().get(&cell)).zip(self.frames().get(&area));
        let Some((own, there)) = frames.map(|(own, there)| (*own, *there)) else {
            return Vec::new();
        };
        // The cell of the ship is moved so that the ship is at its place in the area. So
        // everything on board goes along as it does between any two cells.
        let rot = there.rot.after(body.rot).after(ship.rot.inverse());
        let at = place(&there, body.pos);
        let away = rot.turn(ship.at.metres());
        self.set_frame(CellFrame {
            parent: there.parent,
            origin_mm: std::array::from_fn(|axis| at[axis] - (away[axis] * 1_000.0).round() as i64),
            origin_um: [0; 3],
            rot,
            ..own
        });
        if !self.can_go_with_riders(id, cell, area) {
            // The area cannot take everybody on board. The ship looks again in a second.
            self.set_frame(own);
            self.tell_waiting((cell, id), Refusal::NoRoom);
            return Vec::new();
        }
        let went = self.send(&[id], cell, area);
        if let Some(area) = self.cell_mut(area) {
            let world = &mut area.sim_mut().world;
            craft_travel::put_at(world, id, body);
            craft_travel::point(world, id, None);
            craft_travel::set(world, id, None);
        }
        self.arrived(cell, id);
        self.told(id, TravelStep::Landed(site.id));
        went
    }
}

/// The site that a ship flies down to, or that it prepares to fly down to.
fn down_to(travel: &Travel) -> Option<InternId> {
    match travel {
        Travel::Charging {
            goal: Goal::Land(site),
            ..
        } => Some(*site),
        Travel::Descent(descent) => (!descent.is_up).then_some(descent.site),
        Travel::Charging { .. } | Travel::Cruise(_) | Travel::Jump(_) | Travel::Moored(_) => None,
    }
}
