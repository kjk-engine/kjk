//! Tells the mods how ships travel (`sim_core::events::topics`).
//!
//! The universe moves the ships between the cells after the tick of the cells is over. So these
//! events wait in the cell where the ship is now, and the mods hear them in the next tick. When
//! nobody listens, none of this happens.

use sim_core::cold_cx::DeferredModEvent;
use sim_core::events::topics;
use sim_core::universe::CrossingEntry;
use sim_core::{CellId, InternId, SimId};
use sim_world::travel::Goal;

use crate::events::{KeptEvents, Told, is_heard};
use crate::hooks::Hooks;
use crate::universe::Universe;
use crate::universe_space::LOOKS_MS;
use crate::universe_travel::{TravelEvent, TravelStep};
use crate::world::mod_campaign::tell;

impl Universe {
    /// Keeps every event of all cells for [`Self::take_mod_events`], or stops it. A host in
    /// native code reads the events so, for example for a log that has no gaps. No filter and no
    /// limit of the mods counts for them.
    pub fn keep_mod_events(&mut self, on: bool) {
        self.kept_events = on.then(Vec::new);
        for cell in self.active_cell_ids() {
            if let Some(cell) = self.cell_mut(cell) {
                cell.sim_mut().keep_mod_events(on);
            }
        }
    }

    /// The events since the last call. Those of one tick are in the order of the cells. Within a
    /// cell the events of the engine come first, in the order in which they happened, and then
    /// those of the mods. A host that keeps events should take them every tick.
    pub fn take_mod_events(&mut self) -> Vec<DeferredModEvent> {
        (self.kept_events.as_mut())
            .map(std::mem::take)
            .unwrap_or_else(Vec::new)
    }

    /// A cell that is new since the last tick keeps its events too.
    pub(crate) fn watch_events(&mut self) {
        if self.kept_events.is_none() {
            return;
        }
        for cell in self.active_cell_ids() {
            if let Some(cell) = self.cell_mut(cell)
                && cell.peek().resource::<KeptEvents>().0.is_none()
            {
                cell.sim_mut().keep_mod_events(true);
            }
        }
    }

    /// Takes the events of the tick out of the cells.
    pub(crate) fn gather_events(&mut self) {
        let Some(mut kept) = self.kept_events.take() else {
            return;
        };
        for cell in self.active_cell_ids() {
            if let Some(cell) = self.cell_mut(cell) {
                let own = &mut cell.peek().resource_mut::<KeptEvents>().0;
                kept.append(own.get_or_insert_default());
            }
        }
        self.kept_events = Some(kept);
    }

    /// Takes the events out of a cell that stops being active.
    pub(crate) fn gather_events_of(&mut self, cell: CellId) {
        let Some(mut kept) = self.kept_events.take() else {
            return;
        };
        if let Some(cell) = self.cell_mut(cell) {
            let own = &mut cell.peek().resource_mut::<KeptEvents>().0;
            kept.append(own.get_or_insert_default());
        }
        self.kept_events = Some(kept);
    }

    /// Whether a mod or a host listens to the events of journeys. Every cell has the same mods.
    fn hears_journeys(&self) -> bool {
        let Some(cell) = self.cell(self.primary_cell()) else {
            return false;
        };
        let world = &cell.sim().world;
        let hooks = world.resource::<Hooks>();
        let is_kept = world.resource::<KeptEvents>().0.is_some();
        is_kept
            || !hooks.event_hooks.is_empty()
                && (topics::OF_JOURNEYS.iter()).any(|topic| is_heard(hooks, topic))
    }

    /// Tells the mods what happened to ships on their ways in this tick, and that a second of
    /// the galaxy's time is over.
    pub(crate) fn tell_of_journeys(&mut self) {
        let clock = self.campaign().clock;
        if !self.space.on || clock.msec == 0 {
            return;
        }
        let before = clock.time_ms.saturating_sub(u64::from(clock.msec));
        let is_second = before / LOOKS_MS != clock.time_ms / LOOKS_MS;
        let is_quiet = self.last_crossings().is_empty() && self.travels.is_empty();
        if is_quiet && !is_second || !self.hears_journeys() {
            return;
        }
        for entry in self.last_crossings().to_vec() {
            self.tell_of_cells(&entry);
        }
        for event in self.travels.clone() {
            self.tell_of_step(&event);
        }
        if is_second {
            let seconds = (self.galaxy_ms() / 1_000).to_string();
            let facts = [("seconds", seconds.as_str())];
            let told = Told::new(topics::SPACE_ABSTRACT_TICK, [None, None], &facts);
            self.tell_in(self.primary_cell(), told);
        }
    }

    fn tell_in(&mut self, cell: CellId, told: Told) {
        if let Some(cell) = self.cell_mut(cell) {
            tell(&mut cell.sim_mut().world, told);
        }
    }

    /// The name of the record of the craft `id`, which is in `cell`.
    fn craft_name(&mut self, cell: CellId, id: SimId) -> Option<String> {
        let class = self.ship(cell, id)?.class;
        let level = self.cell(cell)?.sim().level();
        Some(level.vehicles().vehicle(class)?.name.clone())
    }

    /// Tells that a ship went from one cell into another one. Characters who go through a door
    /// are none.
    fn tell_of_cells(&mut self, entry: &CrossingEntry) {
        let (from, to, id) = (entry.source_cell, entry.target_cell, entry.sim_id);
        let Some(name) = self.craft_name(to, id) else {
            return;
        };
        let ends = [
            (topics::SPACE_CELL_LEFT, from, ("to", to)),
            (topics::SPACE_CELL_ENTERED, to, ("from", from)),
        ];
        for (topic, cell, (fact, other)) in ends {
            let other = other.0.to_string();
            let facts = [("vehicle", name.as_str()), (fact, other.as_str())];
            self.tell_in(cell, Told::new(topic, [Some(id.0), None], &facts));
        }
    }

    fn tell_of_step(&mut self, event: &TravelEvent) {
        let id = event.ship;
        // The ship can have gone since, for example because it broke up.
        let Some(cell) = self.entity_cell(id) else {
            return;
        };
        let (Some(vehicle), Some(sky)) = (self.craft_name(cell, id), self.sky(cell)) else {
            return;
        };
        let name = |id: InternId| {
            let place = sky.catalog.place(id).map(|place| &place.name);
            let site = || sky.catalog.site(id).map(|site| &site.name);
            let lane = || sky.catalog.lane(id).map(|lane| &lane.name);
            place.or_else(site).or_else(lane).cloned()
        };
        let (topic, kind, other) = match event.what {
            TravelStep::Charging(Goal::Jump(to)) => {
                (topics::SPACE_JUMP_CHARGING, None, Some(("to", to)))
            }
            TravelStep::Stopped(Goal::Jump(to)) => {
                (topics::SPACE_JUMP_STOPPED, None, Some(("to", to)))
            }
            // Only the drive for jumps has events of its own while it charges.
            TravelStep::Charging(_) | TravelStep::Stopped(_) => return,
            TravelStep::Entered(to) => (topics::SPACE_JUMP_ENTERED, None, Some(("to", to))),
            TravelStep::Exited(to) => (topics::SPACE_JUMP_EXITED, None, Some(("to", to))),
            TravelStep::Interdicted(lane) => (
                topics::SPACE_JUMP_INTERDICTED,
                None,
                lane.map(|lane| ("lane", lane)),
            ),
            TravelStep::Started(to) => (
                topics::SPACE_TRAVEL_STARTED,
                Some("cruise"),
                to.map(|to| ("to", to)),
            ),
            TravelStep::Ended(at) => (
                topics::SPACE_TRAVEL_ENDED,
                Some("cruise"),
                at.map(|at| ("to", at)),
            ),
            TravelStep::Descending(site) => (
                topics::SPACE_TRAVEL_STARTED,
                Some("landing"),
                Some(("to", site)),
            ),
            TravelStep::Landed(site) => (
                topics::SPACE_TRAVEL_ENDED,
                Some("landing"),
                Some(("to", site)),
            ),
            TravelStep::Launched(site) => (
                topics::SPACE_TRAVEL_STARTED,
                Some("launch"),
                Some(("from", site)),
            ),
            TravelStep::Risen(place) => (
                topics::SPACE_TRAVEL_ENDED,
                Some("launch"),
                Some(("to", place)),
            ),
        };
        let other = other.and_then(|(fact, id)| Some((fact, name(id)?)));
        let mut facts = vec![("vehicle", vehicle.as_str())];
        facts.extend(kind.map(|kind| ("kind", kind)));
        facts.extend(other.as_ref().map(|(fact, name)| (*fact, name.as_str())));
        self.tell_in(cell, Told::new(topic, [Some(id.0), None], &facts));
    }
}
