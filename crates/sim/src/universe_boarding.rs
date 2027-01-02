//! Crews that board each other's ships.
//!
//! Two crafts can be joined by force: with a tractor beam, or by boarders who break through
//! the hull. Everybody who is aboard one of them at that moment is an enemy of everybody
//! aboard the other one until the crafts part. The list is in the campaign with the
//! standings of the factions, so every cell and every client judges by it, and a saved game
//! keeps it. Somebody who comes aboard later stands as the factions do.
//!
//! A small craft such as a boarding pod has no inside of its own. Who stands up in it comes
//! out behind the port of the other craft, and gets back into it from there. Before that the
//! player looks through the port ([`Universe::hatches`]).

use sim_core::math::Vec3;
use sim_core::universe::CrossingEntry;
use sim_core::{CellId, SimId};
use sim_world::object::Boarding;
use vehicle_api::DockPort;

use crate::input::Seat;
use crate::notice::Notice;
use crate::universe::Universe;
use crate::universe_aboard::WayToSeat;
use crate::universe_ports::{CraftAtPort, End, hatch};
use crate::world::craft_docks::Joined;
use crate::world::craft_seats;

/// Where somebody comes out behind a port: how far behind it and how far to the side, in
/// metres. The first place with room is taken.
pub(crate) const BEHIND_M: [[f32; 2]; 7] = [
    [1.0, 0.0],
    [1.0, 0.8],
    [1.0, -0.8],
    [1.8, 0.0],
    [1.8, 0.8],
    [1.8, -0.8],
    [2.6, 0.0],
];

/// A craft without an inside at a port of a craft that has one, or at the port of a station that
/// leads into an area.
#[derive(Clone, Copy)]
struct Beside {
    /// The cell that both crafts are in.
    home: CellId,
    craft: SimId,
    /// The port of the craft itself.
    port: DockPort,
    /// The way through the port into the inside of the other craft or into the area.
    end: End,
    /// Whether a mod has shut one of the two ports. Nobody gets through then.
    is_shut: bool,
}

impl Universe {
    /// Notes which crews are enemies because their crafts are joined by force. `joined` are
    /// the crafts that are at a port now.
    pub(crate) fn board(&mut self, joined: &[(CellId, Joined)]) {
        let ships = |pair: &Joined| [pair.craft.0, pair.parent.0];
        let forced = || joined.iter().filter(|(_, pair)| pair.by_force);
        let known = &self.campaign().scripts.reputation.boardings;
        let is_same = known.len() == forced().count()
            && forced().all(|(_, pair)| known.iter().any(|own| own.ships == ships(pair)));
        if is_same {
            return;
        }
        let mut now: Vec<Boarding> = Vec::new();
        for (home, pair) in forced() {
            let known = &self.campaign().scripts.reputation.boardings;
            let old = known.iter().find(|own| own.ships == ships(pair)).cloned();
            now.push(old.unwrap_or_else(|| Boarding {
                ships: ships(pair),
                crews: [pair.craft, pair.parent].map(|craft| self.everybody_aboard(*home, craft)),
            }));
        }
        self.set_boardings(now);
    }

    /// The characters in the seats of `craft`, which is in the cell `home`, and those in the
    /// inside of it, by rising number.
    fn everybody_aboard(&mut self, home: CellId, craft: SimId) -> Vec<u32> {
        let decks: Vec<CellId> = (self.decks().into_iter())
            .filter(|(_, ship)| *ship == craft)
            .map(|(deck, _)| deck)
            .collect();
        let mut crew: Vec<SimId> = Vec::new();
        if let Some(cell) = self.cell_mut(home) {
            crew.extend(craft_seats::seated(cell.peek(), craft));
        }
        for deck in decks {
            if let Some(cell) = self.cell_mut(deck) {
                crew.extend(craft_seats::everybody(cell.peek()));
            }
        }
        let mut crew: Vec<u32> = crew.into_iter().map(|id| id.0).collect();
        crew.sort_unstable();
        crew.dedup();
        crew
    }

    /// The crafts without an inside that are at a port of a craft with one, or at a port that
    /// leads into an area.
    fn beside_ports(&mut self) -> Vec<Beside> {
        let insides = self.insides();
        let joined = self.joined_crafts();
        let gates = self.gates(&joined);
        let has_gate = |craft: &SimId| gates.iter().any(|gate| gate.ship == *craft);
        let mut all = Vec::new();
        for (home, pair) in &joined {
            let ends = [
                (pair.craft, &pair.port, pair.parent, &pair.parent_port),
                (pair.parent, &pair.parent_port, pair.craft, &pair.port),
            ];
            for (craft, own, other, port) in ends {
                if insides.contains_key(&craft) || has_gate(&craft) {
                    continue;
                }
                let inside = insides.get(&other).filter(|inside| *inside != home);
                let end = inside.and_then(|inside| self.end_inside((*home, other), *inside, port));
                all.extend(end.map(|end| Beside {
                    home: *home,
                    craft,
                    port: *own,
                    end,
                    is_shut: pair.is_shut,
                }));
            }
        }
        for gate in gates
            .iter()
            .filter(|gate| !insides.contains_key(&gate.ship))
        {
            let mut pairs = joined.iter();
            let is_shut = pairs.any(|(_, pair)| pair.craft == gate.held && pair.is_shut);
            all.extend(self.behind_gate(gate).map(|end| Beside {
                home: gate.home,
                craft: gate.ship,
                port: gate.port,
                end,
                is_shut,
            }));
        }
        all
    }

    /// The crafts without an inside in which a player looks through an open port, each with the
    /// cell that it is in.
    pub(crate) fn hatches(&mut self) -> Vec<(CellId, CraftAtPort)> {
        let mut all = Vec::new();
        for beside in self.beside_ports() {
            let (home, craft) = (beside.home, beside.craft);
            if beside.is_shut || self.crew_of(home, craft).is_empty() {
                continue;
            }
            let hatch = hatch(craft, (home, &beside.port), beside.end);
            all.extend(hatch.map(|hatch| {
                let (entry, hatch) = (None, Some(hatch));
                (
                    home,
                    CraftAtPort {
                        craft,
                        entry,
                        hatch,
                    },
                )
            }));
        }
        all
    }

    /// Lets everybody who wants to leave a seat of a craft without an inside go through the
    /// port that it is at. `pressed` are the players that hold the use key, and `asked`
    /// those that want to sit down somewhere. Somebody for whom there is no room stays in
    /// the seat, and so does somebody at a port that a mod has shut.
    pub(crate) fn leave_through_ports(
        &mut self,
        pressed: &[Seat],
        asked: &[Seat],
    ) -> Vec<CrossingEntry> {
        let mut went = Vec::new();
        if pressed.is_empty() {
            return went;
        }
        for beside in self.beside_ports() {
            let (home, inside) = (beside.home, beside.end.cell);
            let Some(cell) = self.cell_mut(home) else {
                continue;
            };
            let rising = craft_seats::rising(cell.peek(), beside.craft, (pressed, asked), true);
            for one in rising.iter().filter(|one| !one.falls) {
                if beside.is_shut {
                    if let Some(seat) = one.seat {
                        self.tell(home, seat, Notice::PortLocked);
                    }
                    continue;
                }
                if self.is_held_back(one.seat, inside) {
                    continue;
                }
                let places = behind(&beside.end);
                let place = (self.cell_mut(inside))
                    .and_then(|cell| craft_seats::room_at(cell.peek(), one.id, &places));
                let Some(place) = place else {
                    continue;
                };
                if let Some(cell) = self.cell_mut(home) {
                    craft_seats::rise(&mut cell.sim_mut().world, one.id);
                }
                went.extend(self.carry_over(one.id, (home, inside), place));
            }
        }
        went
    }

    /// The way of the player `seat` to the seat `nth` of `craft`, which has no inside and is at
    /// a port of the craft that the player is in, or at a port that leads into the area with the
    /// player. The answer is none when it is not. The player's client may not have the cell of the
    /// craft yet ([`Self::is_held_back`]).
    pub(crate) fn way_through_port(
        &mut self,
        seat: Seat,
        (craft, nth): (SimId, u8),
    ) -> Option<Result<WayToSeat, Notice>> {
        let here = self.seat_cell(seat)?;
        let beside = (self.beside_ports().into_iter())
            .find(|beside| beside.craft == craft && beside.end.cell == here)?;
        Some(self.way_behind(seat, &beside, nth))
    }

    fn way_behind(&mut self, seat: Seat, beside: &Beside, nth: u8) -> Result<WayToSeat, Notice> {
        if beside.is_shut {
            return Err(Notice::PortLocked);
        }
        let inside = beside.end.cell;
        let person = (self.cell_mut(inside))
            .and_then(|cell| craft_seats::person(cell.peek(), seat))
            .ok_or(Notice::CannotUse)?;
        let cell = self.cell_mut(beside.home).ok_or(Notice::CannotUse)?;
        let port = beside.end.port.at.pos.metres_f32();
        Ok(WayToSeat {
            who: person.id,
            cells: (inside, beside.home),
            place: craft_seats::sits_behind(cell.peek(), &person, port, (beside.craft, nth))?,
        })
    }
}

/// Where the soles of somebody who comes in at `end` can be, in metres of its cell.
fn behind(end: &End) -> Vec<Vec3> {
    (BEHIND_M.iter())
        .map(|&[back, side]| {
            let at = end.port.at.point([-back, side, end.floor()]);
            craft_seats::origin_over(at.map(|metres| metres as f32))
        })
        .collect()
}
