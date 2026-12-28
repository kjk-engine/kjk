//! How a crew gets into the seats of a ship with an inside and into its escape pods, and
//! out of the seats, and how it repairs the ship from there.
//!
//! The inside of such a ship is a cell of its own, and the ship itself flies in
//! another one. Who sits in a seat steers the ship, so the character is in the
//! ship's cell as long as it sits. When it stands up, it goes into the inside, to
//! the exits of the seat. When somebody inside sits down, the way is the reverse.
//! The numbers of a vehicle's record are right for both cells, because the middle
//! of a room is the middle of the ship. An area of the game has another origin, and
//! the record says where the ship is in it (`VehicleDef::seen_inside`).

use std::collections::BTreeMap;

use sim_core::math::Vec3;
use sim_core::universe::CrossingEntry;
use sim_core::{CellId, InternId, Medium, SimId};
use sim_world::craft::RigidState;

use crate::action::Action;
use crate::input::{Seat, TickInput, buttons};
use crate::notice::{Notice, Notices};
use crate::universe::Universe;
use crate::world::craft_repairs::{self, Work};
use crate::world::craft_seats::Person;
use crate::world::{craft_pods, craft_seats};

/// The number that a crossing over a seat has in the place of a portal's.
const OVER_A_SEAT: u32 = u32::MAX;

impl Universe {
    /// Step 1 of a tick: whoever wants to sit down in a ship with an inside goes
    /// to the seat, and whoever wants to stand up goes inside. The ship's own
    /// cell lets the character sit down in the same tick. Whoever stands at an escape
    /// pod and presses its key leaves in it.
    pub(crate) fn seats_with_insides(&mut self, input: &TickInput) -> Vec<CrossingEntry> {
        let insides = self.insides();
        if insides.is_empty() {
            return Vec::new();
        }
        let pressed: Vec<Seat> = (input.iter())
            .filter(|(_, command)| command.buttons & buttons::USE != 0)
            .map(|(seat, _)| seat)
            .collect();
        let asked: Vec<(Seat, SimId, u8)> = (input.actions().iter())
            .filter_map(|(seat, action)| match action.bare() {
                Action::EnterSeat { vehicle, seat: nth } => Some((*seat, *vehicle, *nth)),
                _ => None,
            })
            .collect();
        let sitting: Vec<Seat> = asked.iter().map(|(seat, ..)| *seat).collect();
        let mut went = Vec::new();
        for (&craft, &inside) in &insides {
            went.extend(self.stand_up((craft, inside), &pressed, &sitting));
        }
        went.extend(self.leave_through_ports(&pressed, &sitting));
        let ejecting = craft_pods::asking(input);
        if !ejecting.is_empty() {
            for (&craft, &inside) in &insides {
                went.extend(self.leave_in_pods((craft, inside), &ejecting));
            }
        }
        let told: Vec<_> = craft_seats::crew_orders(input.actions()).collect();
        for (seat, who, place) in told {
            match self.send_inside(&insides, seat, (who, place)) {
                Ok(sent) => went.extend(sent),
                Err(notice) => {
                    if let Some(here) = self.seat_cell(seat) {
                        self.tell(here, seat, notice);
                    }
                }
            }
        }
        for (seat, craft, nth) in asked {
            let Some(here) = self.seat_cell(seat) else {
                continue;
            };
            let sat = match insides.get(&craft) {
                Some(&inside) if inside == here => self.sit_down(seat, (craft, inside), nth),
                Some(_) => continue,
                None => match self.enter_through_port(seat, (craft, nth)) {
                    Some(sat) => sat,
                    None => continue,
                },
            };
            match sat {
                Ok(entry) => went.push(entry),
                Err(notice) => self.tell(here, seat, notice),
            }
        }
        went
    }

    /// Tells the player `seat`, who is in the cell `cell`, why something does not work.
    fn tell(&mut self, cell: CellId, seat: Seat, notice: Notice) {
        if let Some(cell) = self.cell_mut(cell) {
            let world = &mut cell.sim_mut().world;
            world.resource_mut::<Notices>().0.push((seat, notice));
        }
    }

    /// Lets the players in `ejecting` who are inside of `craft` leave in its escape pods.
    fn leave_in_pods(
        &mut self,
        (craft, inside): (SimId, CellId),
        ejecting: &[Seat],
    ) -> Vec<CrossingEntry> {
        let people = (self.cell_mut(inside))
            .map_or_else(Vec::new, |cell| craft_pods::leaving(cell.peek(), ejecting));
        let mut went = Vec::new();
        for person in people.into_iter().filter(|person| person.on.is_none()) {
            match self.leave_in_pod(&person, (craft, inside)) {
                Ok(entry) => went.push(entry),
                Err(notice) => {
                    if let Some(seat) = person.seat {
                        self.tell(inside, seat, notice);
                    }
                }
            }
        }
        went
    }

    /// `person`, who stands inside of `craft`, gets into the nearest pod, and the pod flies
    /// away.
    fn leave_in_pod(
        &mut self,
        person: &Person,
        (craft, inside): (SimId, CellId),
    ) -> Result<CrossingEntry, Notice> {
        let home = self.entity_cell(craft).filter(|home| *home != inside);
        let home = home.ok_or(Notice::CannotUse)?;
        let is_in_space =
            (self.frames().get(&home)).is_some_and(|frame| frame.medium == Medium::Vacuum);
        if !is_in_space || !person.is_free() || self.is_held_back(person.seat, home) {
            return Err(Notice::CannotUse);
        }
        let ship = self.ship_inside(home, craft);
        let cell = self.cell_mut(home).ok_or(Notice::CannotUse)?;
        let pod = craft_pods::launch(&mut cell.sim_mut().world, craft, Some(from(&ship, person)))?;
        let body = cell.craft_body(pod).ok_or(Notice::CannotUse)?;
        let place = body.body.pos.metres_f32();
        let place = place.map(|metres| metres / collision::UNIT);
        let went = self.carry_over(person.id, (inside, home), place);
        let went = went.ok_or(Notice::CannotUse)?;
        if let Some(cell) = self.cell_mut(home) {
            craft_pods::put_in(&mut cell.sim_mut().world, person.id, pod);
        }
        Ok(went)
    }

    /// Lets everybody who wants to leave a seat of `craft` stand up inside of it.
    /// Somebody for whom there is no room stays in the seat. Somebody who falls
    /// out of the seat lies where the seat is.
    fn stand_up(
        &mut self,
        (craft, inside): (SimId, CellId),
        pressed: &[Seat],
        asked: &[Seat],
    ) -> Vec<CrossingEntry> {
        let Some(home) = self.entity_cell(craft).filter(|home| *home != inside) else {
            return Vec::new();
        };
        let body = self.cell_mut(home).and_then(|cell| cell.craft_body(craft));
        let (Some(body), true) = (body, self.cell(inside).is_some()) else {
            return Vec::new();
        };
        let Some(cell) = self.cell_mut(home) else {
            return Vec::new();
        };
        let catalog = std::sync::Arc::clone(cell.sim().level().vehicles());
        let rising = craft_seats::rising(cell.peek(), craft, (pressed, asked), false);
        let mut went = Vec::new();
        for one in rising {
            if self.is_held_back(one.seat, inside) {
                continue;
            }
            let room = (self.cell_mut(inside).zip(catalog.vehicle(body.class)))
                .and_then(|(cell, def)| craft_seats::way_inside(cell.peek(), def, &one));
            let at_seat = || {
                let ship = catalog.vehicle(body.class).map(|def| def.seen_inside());
                let ship = ship.unwrap_or_else(RigidState::default);
                let at = ship.point(one.at.pos.metres_f32());
                at.map(|metres| metres as f32 / collision::UNIT)
            };
            let Some(place) = room.or_else(|| one.falls.then(at_seat)) else {
                continue;
            };
            if let Some(cell) = self.cell_mut(home) {
                craft_seats::let_out(&mut cell.sim_mut().world, one.id);
            }
            went.extend(self.carry_over(one.id, (home, inside), place));
        }
        went
    }

    fn sit_down(
        &mut self,
        seat: Seat,
        (craft, inside): (SimId, CellId),
        nth: u8,
    ) -> Result<CrossingEntry, Notice> {
        let home = self.entity_cell(craft).ok_or(Notice::CannotUse)?;
        let person = (self.cell_mut(inside))
            .and_then(|cell| craft_seats::person(cell.peek(), seat))
            .ok_or(Notice::CannotUse)?;
        if self.is_held_back(Some(seat), home) {
            return Err(Notice::CannotUse);
        }
        let cell = self.cell_mut(home).ok_or(Notice::CannotUse)?;
        let place = craft_seats::sits_down(cell.peek(), &person, (craft, nth))?;
        self.carry_over(person.id, (inside, home), place)
            .ok_or(Notice::CannotUse)
    }

    /// The player `seat`, who sits in a ship with an inside, tells the companion `who` to take the
    /// seat `place` of the ship, or to stand up from its own. The companion comes from the inside
    /// or from another seat. Every other order is one for the ship's cell (`craft_seats`).
    fn send_inside(
        &mut self,
        insides: &BTreeMap<SimId, CellId>,
        seat: Seat,
        (who, place): (SimId, Option<InternId>),
    ) -> Result<Option<CrossingEntry>, Notice> {
        let home = self.seat_cell(seat).ok_or(Notice::CannotUse)?;
        let cell = self.cell_mut(home).ok_or(Notice::CannotUse)?;
        let own = craft_seats::person(cell.peek(), seat).and_then(|person| person.on);
        let Some((craft, &inside)) = own.and_then(|on| Some((on.parent, insides.get(&on.parent)?)))
        else {
            return Ok(None);
        };
        let from = self.entity_cell(who).ok_or(Notice::CannotUse)?;
        if from != inside && from != home {
            return Err(Notice::CannotUse);
        }
        let cell = self.cell_mut(from).ok_or(Notice::CannotUse)?;
        let person = craft_seats::person_of(cell.peek(), who).ok_or(Notice::CannotUse)?;
        craft_seats::commands(seat, &person)?;
        if from == home && person.on.is_none_or(|on| on.parent != craft) {
            // Somebody on foot beside the ship. The ship's cell says that this is too far away.
            return Ok(None);
        }
        let Some(place) = place else {
            return match from == home {
                true => self.stand_one_up((craft, home, inside), who).map(Some),
                false => Ok(None),
            };
        };
        let cell = self.cell_mut(home).ok_or(Notice::CannotUse)?;
        let (nth, at) = craft_seats::place_for(cell.peek(), &person, (craft, place))?;
        if from == home {
            let world = &mut cell.sim_mut().world;
            craft_seats::let_out(world, who);
            craft_seats::sit(world, who, (craft, nth), true);
            return Ok(None);
        }
        let went = self.carry_over(who, (inside, home), at);
        if let Some(cell) = self.cell_mut(home) {
            craft_seats::sit(&mut cell.sim_mut().world, who, (craft, nth), false);
        }
        went.map(Some).ok_or(Notice::CannotUse)
    }

    /// The character `who` stands up from its seat in `craft`, which is in the cell `home`, and
    /// goes into the cell `inside`.
    fn stand_one_up(
        &mut self,
        (craft, home, inside): (SimId, CellId, CellId),
        who: SimId,
    ) -> Result<CrossingEntry, Notice> {
        let cell = self.cell_mut(home).ok_or(Notice::CannotUse)?;
        let body = cell.craft_body(craft).ok_or(Notice::CannotUse)?;
        let catalog = std::sync::Arc::clone(cell.sim().level().vehicles());
        let one = craft_seats::seated_as(cell.peek(), who).ok_or(Notice::CannotUse)?;
        let place = (self.cell_mut(inside).zip(catalog.vehicle(body.class)))
            .and_then(|(cell, def)| craft_seats::way_inside(cell.peek(), def, &one))
            .ok_or(Notice::CannotUse)?;
        if let Some(cell) = self.cell_mut(home) {
            craft_seats::let_out(&mut cell.sim_mut().world, who);
        }
        self.carry_over(who, (home, inside), place)
            .ok_or(Notice::CannotUse)
    }

    /// What the characters inside of ships repair in this tick. Each of them holds the use
    /// key at the repair spot of a damaged part.
    pub(crate) fn repairs_inside(&mut self, input: &TickInput) -> Vec<Work> {
        let holding = craft_repairs::holding(input);
        if holding.is_empty() {
            return Vec::new();
        }
        let mut found = Vec::new();
        for (craft, inside) in self.insides() {
            let home = self.entity_cell(craft).filter(|home| *home != inside);
            let Some(cell) = home.and_then(|home| self.cell_mut(home)) else {
                continue;
            };
            let catalog = std::sync::Arc::clone(cell.sim().level().vehicles());
            let Some((class, needs)) = craft_repairs::needs(cell.peek(), craft) else {
                continue;
            };
            let (Some(vehicle), Some(cell)) = (catalog.vehicle(class), self.cell_mut(inside))
            else {
                continue;
            };
            let body = vehicle.seen_inside();
            found.extend(craft_repairs::by_hand(
                cell.peek(),
                vehicle,
                (craft, &body),
                &needs,
                &holding,
            ));
        }
        found
    }

    /// The ship `craft` of the cell `home` as somebody inside of it sees it.
    pub(crate) fn ship_inside(&mut self, home: CellId, craft: SimId) -> RigidState {
        let class = (self.cell_mut(home))
            .and_then(|cell| cell.craft_body(craft))
            .map(|body| body.class);
        let level = self.cell(home).map(|cell| cell.sim().level());
        level
            .zip(class)
            .and_then(|(level, class)| level.vehicles().vehicle(class))
            .map_or_else(RigidState::default, |def| def.seen_inside())
    }

    /// Whether the client of the player `seat` does not have the cell `to` yet. A
    /// character without a player does not wait.
    pub(crate) fn is_held_back(&self, seat: Option<Seat>, to: CellId) -> bool {
        let waits = self.waits();
        waits.on && seat.is_some_and(|seat| !waits.ready.contains(&(seat, to)))
    }

    /// Moves the character `id` into the cell `to` and to `place` in it, in
    /// units.
    pub(crate) fn carry_over(
        &mut self,
        id: SimId,
        (from, to): (CellId, CellId),
        place: Vec3,
    ) -> Option<CrossingEntry> {
        self.rehome_entity(id, from, to).then_some(())?;
        craft_seats::put_down(&mut self.cell_mut(to)?.sim_mut().world, id, place);
        Some(CrossingEntry {
            target_cell: to,
            source_cell: from,
            sim_id: id,
            portal_id: OVER_A_SEAT,
        })
    }
}

/// Where `person`, who is in the inside of a ship, is as the ship itself sees it, in metres from
/// its middle. `ship` is the ship as somebody inside sees it.
fn from(ship: &RigidState, person: &Person) -> Vec3 {
    let (at, middle) = (person.at(), ship.pos.metres());
    let way = std::array::from_fn(|axis| f64::from(at[axis]) - middle[axis]);
    ship.rot.inverse().turn(way).map(|part| part as f32)
}
