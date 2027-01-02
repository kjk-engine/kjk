//! What players are told in front of a port that the story of the game keeps shut.
//!
//! A ship can dock at such a port, but no area opens behind it (`Gate::is_shut`). A player who
//! walks up to the port inside of the ship is told why it does not open. A player in a craft
//! without an inside is told when the craft docks. Everybody is told once. A player who went away
//! from the port and comes back is told again.

use std::collections::{BTreeMap, BTreeSet};

use sim_core::math::{length, sub};
use sim_core::{CellId, SimId};
use sim_world::{Avatar, Id};

use crate::input::Seat;
use crate::kept::KeepsQueries as _;
use crate::notice::Notice;
use crate::universe::Universe;
use crate::universe_ports::Gate;

/// How close to a shut port a player is told that it is shut, in metres.
const NEAR_M: f32 = rules::space::shut_ports::NEAR_M;

/// How far a player has to go away from the port to be told again, in metres.
const AWAY_M: f32 = rules::space::shut_ports::AWAY_M;

impl Universe {
    /// Tells the players in front of those `gates` that the story keeps shut. `insides` has the
    /// cells inside of the ships.
    pub(crate) fn tell_of_shut_ports(&mut self, gates: &[Gate], insides: &BTreeMap<SimId, CellId>) {
        let had = std::mem::take(&mut self.space.before_shut);
        for gate in gates.iter().filter(|gate| gate.is_shut) {
            let there = match insides.get(&gate.ship) {
                Some(inside) => self.before_port(gate, *inside, &had),
                None => self.crew_of(gate.home, gate.ship),
            };
            for seat in there {
                self.space.before_shut.insert((gate.ship, seat));
                if had.contains(&(gate.ship, seat)) {
                    continue;
                }
                if let Some(home) = self.seat_cells().get(&seat).copied() {
                    self.tell(home, seat, Notice::PortShut);
                }
            }
        }
    }

    /// The players in front of the port of the ship at `gate`, which has the cell `inside`. `had`
    /// has those who were there a tick ago.
    fn before_port(
        &mut self,
        gate: &Gate,
        inside: CellId,
        had: &BTreeSet<(SimId, Seat)>,
    ) -> BTreeSet<Seat> {
        let end = self.end_inside((gate.home, gate.ship), inside, &gate.port);
        let Some((end, cell)) = end.and_then(|end| Some((end, self.cell_mut(end.cell)?))) else {
            return BTreeSet::new();
        };
        let port = end.port.at.point([0.0, 0.0, end.floor()]);
        let port = port.map(|metres| metres as f32);
        let world = cell.peek();
        let mut all = world.kept::<(&Id, &Avatar)>();
        let players: Vec<(SimId, Seat)> = (all.iter(world))
            .map(|(id, avatar)| (id.0, avatar.0))
            .collect();
        let is_there = |(id, seat): &(SimId, Seat)| {
            let within = match had.contains(&(gate.ship, *seat)) {
                true => AWAY_M,
                false => NEAR_M,
            };
            let at = cell.entity(*id).map(|state| state.position);
            at.is_some_and(|at| length(sub(at, port)) < within)
        };
        let there = players.into_iter().filter(is_there);
        there.map(|(_, seat)| seat).collect()
    }
}
