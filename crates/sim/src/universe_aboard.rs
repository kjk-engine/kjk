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
//!
//! The script of a seat with a check is asked in the cell in which the character is, because the
//! scripts there know the character. So somebody inside of the ship stays there until the cells
//! have stepped, and sits down at the end of the tick.

use std::collections::{BTreeMap, BTreeSet};

use sim_core::math::Vec3;
use sim_core::universe::CrossingEntry;
use sim_core::{CellId, InternId, SimId};
use sim_world::craft::{Attached, CellPhysics, RigidState};

use crate::action::Action;
use crate::input::{Seat, TickInput, buttons};
use crate::notice::{Notice, Notices};
use crate::script::vehicles::SeatAsk;
use crate::universe::Universe;
use crate::world::craft_repairs::{self, Work};
use crate::world::craft_seats::{Person, Rising};
use crate::world::{craft_pods, craft_seats};

/// The number that a crossing over a seat has in the place of a portal's.
const OVER_A_SEAT: u32 = u32::MAX;

/// The way of a character to a seat that is in another cell.
#[derive(Debug, Clone, Copy)]
pub(crate) struct WayToSeat {
    pub who: SimId,
    /// The cell in which the character is, and the one of the seat.
    pub cells: (CellId, CellId),
    /// Where the seat is, in units.
    pub place: Vec3,
}

/// What the first step of a tick did with the seats of ships that have an inside, and with those
/// of crafts at a port.
#[derive(Debug, Default)]
pub(crate) struct SeatsTaken {
    pub went: Vec<CrossingEntry>,
    /// The wishes for a seat that have their answer or wait for it: who wants which seat of which
    /// craft. The cells do not get these `Action::EnterSeat`.
    pub answered: BTreeSet<(Seat, SimId, u8)>,
    /// Everybody who sits in a ship with an inside that is in open space, with the seat.
    pub seated: Vec<(SimId, Attached)>,
}

impl Universe {
    /// Step 1 of a tick: whoever wants to sit down in a ship with an inside goes
    /// to the seat and sits down at once, so that nobody else gets the seat in the same tick.
    /// Whoever wants to stand up goes inside. Whoever stands at an escape
    /// pod and presses its key leaves in it.
    pub(crate) fn seats_with_insides(&mut self, input: &TickInput) -> SeatsTaken {
        // A pod at a port that leads into an area works without the inside of any ship.
        let insides = self.insides();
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
        // Those who asked before and still wait. A player who asks for another seat now does not
        // wait for the old one any longer.
        let waited = self.seats_waited_for(&sitting);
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
        let mut answered = BTreeSet::new();
        for (seat, craft, nth) in asked.into_iter().chain(waited) {
            let Some(here) = self.seat_cell(seat) else {
                continue;
            };
            let way = match insides.get(&craft) {
                Some(&inside) if inside == here => self.way_to_seat(seat, (craft, inside), nth),
                Some(_) => continue,
                None => match self.way_through_port(seat, (craft, nth)) {
                    // The wait is no refusal, so the cell does not hear of the wish either.
                    Some(Ok(way)) if self.waits_for_seat(seat, &way, (craft, nth)) => {
                        answered.insert((seat, craft, nth));
                        continue;
                    }
                    Some(way) => way,
                    None => continue,
                },
            };
            answered.insert((seat, craft, nth));
            match way.and_then(|way| self.sit_or_ask(way, (craft, nth), seat)) {
                Ok(entry) => went.extend(entry),
                Err(notice) => self.tell(here, seat, notice),
            }
        }
        let mut seated = Vec::new();
        for (&craft, &inside) in &insides {
            let home = self.entity_cell(craft).filter(|home| *home != inside);
            if let Some(home) = home.filter(|home| self.is_open_space(*home))
                && let Some(cell) = self.cell_mut(home)
            {
                seated.extend(craft_seats::riders(cell.peek(), craft));
            }
        }
        SeatsTaken {
            went,
            answered,
            seated,
        }
    }

    /// Whether things float in the cell `cell`.
    fn is_open_space(&self, cell: CellId) -> bool {
        (self.frames().get(&cell)).is_some_and(|frame| CellPhysics::of(frame).is_open_space())
    }

    /// Step 4 of a tick: whoever had a seat of a ship in open space at the start of the tick
    /// (`seated`) and has none now comes back into the ship. Otherwise the ship would fly away
    /// without the character. The character stands beside its old seat, or lies where the seat
    /// is. When the inside of the ship is not there, or the player's client does not have it yet,
    /// the character gets a free seat.
    pub(crate) fn bring_back(&mut self, seated: &[(SimId, Attached)]) -> Vec<CrossingEntry> {
        let mut went = Vec::new();
        if seated.is_empty() {
            return went;
        }
        let insides = self.insides();
        for (who, on) in seated {
            let (craft, home) = (on.parent, self.entity_cell(*who));
            let Some((&inside, home)) = insides.get(&craft).zip(home) else {
                continue;
            };
            if home == inside || self.entity_cell(craft) != Some(home) || !self.is_open_space(home)
            {
                continue;
            }
            let Some(cell) = self.cell_mut(home) else {
                continue;
            };
            let person = craft_seats::person_of(cell.peek(), *who);
            let Some(person) = person.filter(|person| person.on.is_none()) else {
                continue;
            };
            let is_there = self.cell(inside).is_some() && !self.is_held_back(person.seat, inside);
            if !is_there
                && let Some(cell) = self.cell_mut(home)
                && craft_seats::take_aboard(&mut cell.sim_mut().world, *who, craft)
            {
                continue;
            }
            let one = on.slot.seat().map(|nth| Rising {
                id: *who,
                seat: person.seat,
                nth,
                at: on.local,
                falls: true,
            });
            let place = one.and_then(|one| self.place_inside((craft, home, inside), &one));
            went.extend(place.and_then(|place| self.carry_over(*who, (home, inside), place)));
        }
        went
    }

    /// Where `one`, who has or had a seat of `craft`, stands in the cell `inside` of it, as its
    /// origin in units. Somebody who falls lies where the seat is when no exit is free.
    fn place_inside(
        &mut self,
        (craft, home, inside): (SimId, CellId, CellId),
        one: &Rising,
    ) -> Option<Vec3> {
        let cell = self.cell_mut(home)?;
        let class = cell.craft_body(craft)?.class;
        let catalog = std::sync::Arc::clone(cell.sim().level().vehicles());
        let def = catalog.vehicle(class);
        let room = (self.cell_mut(inside).zip(def))
            .and_then(|(cell, def)| craft_seats::way_inside(cell.peek(), def, one));
        let at_seat = || {
            let ship = def.map_or_else(RigidState::default, |def| def.seen_inside());
            let at = ship.point(one.at.pos.metres_f32());
            at.map(|metres| metres as f32 / collision::UNIT)
        };
        room.or_else(|| one.falls.then(at_seat))
    }

    /// Tells the player `seat`, who is in the cell `cell`, why something does not work.
    pub(crate) fn tell(&mut self, cell: CellId, seat: Seat, notice: Notice) {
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
        if !self.is_open_space(home) || !person.is_free() || self.is_held_back(person.seat, home) {
            return Err(Notice::CannotUse);
        }
        // The ship keeps its pod when the cell in space cannot take the character.
        if !self.can_go_with_riders(person.id, inside, home) {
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
        if self.cell(inside).is_none() {
            return Vec::new();
        }
        let Some(cell) = self.cell_mut(home) else {
            return Vec::new();
        };
        let rising = craft_seats::rising(cell.peek(), craft, (pressed, asked), false);
        let mut went = Vec::new();
        for one in rising {
            if self.is_held_back(one.seat, inside) {
                continue;
            }
            let Some(place) = self.place_inside((craft, home, inside), &one) else {
                continue;
            };
            if let Some(cell) = self.cell_mut(home) {
                craft_seats::rise(&mut cell.sim_mut().world, one.id);
            }
            went.extend(self.carry_over(one.id, (home, inside), place));
        }
        went
    }

    /// Sits a character down in the seat `nth` of `craft`. When the seat
    /// has a check, the character stays where it is, and its cell asks the script in this tick.
    fn sit_or_ask(
        &mut self,
        way: WayToSeat,
        (craft, nth): (SimId, u8),
        player: Seat,
    ) -> Result<Option<CrossingEntry>, Notice> {
        let (from, to) = way.cells;
        let ask = (self.cell_mut(to))
            .and_then(|cell| craft_seats::question(cell.peek(), way.who, (craft, nth), player));
        if let Some(ask) = ask {
            let cell = self.cell_mut(from).ok_or(Notice::CannotUse)?;
            craft_seats::ask(&mut cell.sim_mut().world, ask);
            return Ok(None);
        }
        self.sit_across(way, (craft, nth)).map(Some)
    }

    /// Brings a character into the cell of `craft` and sits it down in the seat `nth`, which is
    /// free. Both happen at once, because a character without a seat is lost in space.
    fn sit_across(
        &mut self,
        way: WayToSeat,
        (craft, nth): (SimId, u8),
    ) -> Result<CrossingEntry, Notice> {
        let went = self.carry_over(way.who, way.cells, way.place);
        let went = went.ok_or(Notice::CannotUse)?;
        if let Some(cell) = self.cell_mut(way.cells.1) {
            craft_seats::sit_between_steps(&mut cell.sim_mut().world, way.who, (craft, nth), false);
        }
        Ok(went)
    }

    /// Step 4 of a tick: everybody in another cell than the seat whom the check of the seat lets
    /// in sits down there. They are inside of a ship or in an area behind a port. The players hear
    /// of the others.
    pub(crate) fn sit_after_checks(&mut self) -> Vec<CrossingEntry> {
        let insides = self.insides();
        let mut went = Vec::new();
        for inside in self.active_cell_ids() {
            let asks = (self.cell_mut(inside))
                .map_or_else(Vec::new, |cell| craft_seats::asked_across(cell.peek()));
            for ask in asks {
                match self.sit_after_check(&insides, inside, &ask) {
                    Ok(entry) => went.push(entry),
                    Err(notice) => {
                        // Who sends a companion can be in another cell than the companion.
                        let Some(player) = ask.player else { continue };
                        let here = self.seat_cell(player).unwrap_or(inside);
                        if let Some(cell) = self.cell_mut(here) {
                            let mut notices = cell.peek().resource_mut::<Notices>();
                            notices.0.push((player, notice));
                        }
                    }
                }
            }
        }
        went
    }

    /// Somebody in the cell `inside` sits down after the check. It is an error when the check said
    /// no, and when somebody else was faster.
    fn sit_after_check(
        &mut self,
        insides: &BTreeMap<SimId, CellId>,
        inside: CellId,
        ask: &SeatAsk,
    ) -> Result<CrossingEntry, Notice> {
        let player = ask.player.filter(|_| ask.lets_in);
        let player = player.ok_or(Notice::CannotUse)?;
        let (craft, nth) = (ask.craft, ask.nth);
        let cell = self.cell_mut(inside).ok_or(Notice::CannotUse)?;
        let person = craft_seats::person_of(cell.peek(), ask.who).ok_or(Notice::CannotUse)?;
        let way = if person.seat != Some(player) {
            // The player sends a companion.
            let home = self.entity_cell(craft).ok_or(Notice::CannotUse)?;
            let cell = self.cell_mut(home).ok_or(Notice::CannotUse)?;
            WayToSeat {
                who: ask.who,
                cells: (inside, home),
                place: craft_seats::place_at(cell.peek(), &person, (craft, nth))?,
            }
        } else if insides.contains_key(&craft) {
            self.way_to_seat(player, (craft, inside), nth)?
        } else {
            let way = self.way_through_port(player, (craft, nth));
            let way = way.ok_or(Notice::CannotUse)??;
            if self.is_held_back(Some(player), way.cells.1) {
                return Err(Notice::CannotUse);
            }
            way
        };
        self.sit_across(way, (craft, nth))
    }

    /// The way of the player `seat`, who is inside of `craft`, to the seat `nth` of it.
    fn way_to_seat(
        &mut self,
        seat: Seat,
        (craft, inside): (SimId, CellId),
        nth: u8,
    ) -> Result<WayToSeat, Notice> {
        let home = self.entity_cell(craft).ok_or(Notice::CannotUse)?;
        let person = (self.cell_mut(inside))
            .and_then(|cell| craft_seats::person(cell.peek(), seat))
            .ok_or(Notice::CannotUse)?;
        if self.is_held_back(Some(seat), home) {
            return Err(Notice::CannotUse);
        }
        let cell = self.cell_mut(home).ok_or(Notice::CannotUse)?;
        Ok(WayToSeat {
            who: person.id,
            cells: (inside, home),
            place: craft_seats::sits_down(cell.peek(), &person, (craft, nth))?,
        })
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
        let (nth, place) = craft_seats::place_for(cell.peek(), &person, (craft, place))?;
        if from == home {
            let world = &mut cell.sim_mut().world;
            if let Some(ask) = craft_seats::question(world, who, (craft, nth), seat) {
                let crosses = false;
                craft_seats::ask(world, SeatAsk { crosses, ..ask });
                return Ok(None);
            }
            craft_seats::sit_between_steps(world, who, (craft, nth), true);
            return Ok(None);
        }
        let cells = (inside, home);
        self.sit_or_ask(WayToSeat { who, cells, place }, (craft, nth), seat)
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
            craft_seats::rise(&mut cell.sim_mut().world, who);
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
