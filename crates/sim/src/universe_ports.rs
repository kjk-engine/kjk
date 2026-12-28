//! The dock ports of stations that lead into an area.
//!
//! A record of the kind `port` names a dock port of a station and one of the station's areas.
//! Whoever leaves a ship through this port comes into that area, and not into the inside of the
//! station. The area is a cell of its own, and it is not where the station is. So the way through
//! the port is a portal like a ramp to a door at another place (`crate::universe_ramps`). People
//! come out at the door or the waypoint that the record names, and nobody looks or shoots
//! through. The way back to the ship begins behind that place.
//!
//! The portal is there as long as a ship is at the port and the area runs. The host loads the
//! area when a ship with a player aboard is at the port ([`Universe::wanted_sites`]). Like the
//! doorway between two ships, the portal follows from the crafts alone.

use std::collections::BTreeMap;

use collision::UNIT;
use sim_core::math::{Vec3, fmin};
use sim_core::universe::{CrossingEntry, Portal, PortalSpec};
use sim_core::{CellId, CraftPos, InternId, SimId};
use sim_world::craft::RigidState;
use vehicle_api::{DockPort, turned};

use crate::universe::Universe;
use crate::universe_boarding::BEHIND_M;
use crate::universe_docks::{BOX_M, DOORWAY, is_doorway, way_in};
use crate::world::craft_docks::Joined;
use crate::world::craft_seats;

/// How far behind the place where people come out the way back begins and ends, in metres.
/// Whoever comes out is in front of it, so nobody goes back in the next tick.
const BACK_M: [f32; 2] = [0.6, 1.6];

/// How far the way back reaches below and above the floor of the area, in metres.
const HIGH_M: [f32; 2] = [0.5, 2.5];

/// A port of a station with an area behind it, and the ship that is there.
pub(crate) struct Gate {
    /// The cell that the ship and the station are in.
    pub home: CellId,
    pub ship: SimId,
    /// The one of the two crafts that the other one holds. The doorway has its number.
    pub held: SimId,
    /// The port of the ship.
    port: DockPort,
    /// The port of the station.
    of_station: DockPort,
    pub site: InternId,
    /// The name of the area.
    pub area: String,
    /// The tag of the door or the waypoint where people come out.
    door: Option<String>,
}

impl Gate {
    /// The port as whoever comes into the area sees it. It looks out of the area, and the floor
    /// is at its foot.
    fn in_area(&self, universe: &Universe, area: CellId) -> Option<DockPort> {
        let level = universe.cell(area)?.sim().level();
        let (place, _) = level.module()?.entry_for(self.door.as_deref());
        let at = CraftPos::from_metres(place.position.map(f64::from))?;
        let [depth, side, _] = self.of_station.half;
        Some(DockPort {
            at: RigidState::at(at, turned([place.yaw + 180.0, 0.0, 0.0])),
            half: [depth, side, 0.0],
            ..self.of_station
        })
    }

    /// The portal between the cell `inside` of the ship and the cell `area`.
    fn portal(&self, inside: CellId, (area, door): (CellId, &DockPort)) -> Option<Portal> {
        let units = |metres: f32| metres / UNIT;
        let [near, far] = BOX_M.map(units);
        // The narrower of the two doors is the one that everybody has to fit through.
        let least = |axis: usize| units(fmin(self.port.half[axis], self.of_station.half[axis]));
        let (side, up) = (least(1), least(2));
        let ([begins, ends], [low, high]) = (BACK_M.map(units), HIGH_M.map(units));
        let mut portal = Portal::new(PortalSpec {
            id: DOORWAY | self.held.0,
            cell_a: inside,
            cell_b: area,
            a_to_b_min_units: [near, -side, -up],
            a_to_b_max_units: [far, side, up],
            b_to_a_min_units: [begins, -side, -low],
            b_to_a_max_units: [ends, side, high],
            band_half_depth_units: 0.0,
            open: true,
        });
        portal.rest = [way_in(inside, &self.port.at)?, way_in(area, &door.at)?];
        Some(portal)
    }
}

/// Whether `portal` leads through the port of a station into an area.
pub(crate) fn is_gate(portal: &Portal) -> bool {
    is_doorway(portal) && !portal.is_seamless()
}

impl Universe {
    /// The ports of stations with an area behind them where a ship is now. `joined` are the
    /// crafts that are at a port.
    pub(crate) fn gates(&self, joined: &[(CellId, Joined)]) -> Vec<Gate> {
        if joined.is_empty() {
            return Vec::new();
        }
        let stations: BTreeMap<SimId, InternId> = self
            .stations()
            .map(|(station, craft)| (craft, station))
            .collect();
        if stations.is_empty() {
            return Vec::new();
        }
        let ends = joined.iter().flat_map(|(home, pair)| {
            let one = (pair.craft, pair.port, pair.parent, pair.parent_port);
            let other = (pair.parent, pair.parent_port, pair.craft, pair.port);
            [(*home, pair.craft, one), (*home, pair.craft, other)]
        });
        ends.filter_map(|(home, held, (ship, port, station, of_station))| {
            let station = *stations.get(&station)?;
            let level = self.cell(home)?.sim().level();
            let catalog = level.universe();
            let vehicle = catalog.station(station)?.record.vehicle.as_deref()?;
            let vehicle = level.vehicles().vehicle(InternId::of(vehicle))?;
            let name = &(vehicle.hardpoints)
                .get(usize::from(of_station.number))?
                .name;
            let mut ports = catalog.ports_of(station);
            let record = &ports.find(|port| port.record.hardpoint == *name)?.record;
            let site = catalog.site(InternId::of(record.site.as_deref()?))?;
            Some(Gate {
                home,
                ship,
                held,
                port,
                of_station,
                site: site.id,
                area: site.record.module.clone(),
                door: record.door.clone(),
            })
        })
        .collect()
    }

    /// The area behind `gate`, when it runs, and the port as it is there.
    pub(crate) fn behind_gate(&self, gate: &Gate) -> Option<(CellId, DockPort)> {
        let area = self.area_of(&gate.area)?;
        Some((area, gate.in_area(self, area)?))
    }

    /// The area into which people come who leave the ship `ship` through the port that it is at.
    pub(crate) fn area_at_port(&self, ship: SimId) -> Option<CellId> {
        self.space.at_ports.get(&ship).copied()
    }

    /// The portals through `gates` for the ships that have an inside. This also notes which
    /// ships have an area at their ports.
    pub(crate) fn gate_doors(
        &mut self,
        gates: &[Gate],
        insides: &BTreeMap<SimId, CellId>,
    ) -> Vec<Portal> {
        let mut at_ports = BTreeMap::new();
        let mut doors = Vec::new();
        for gate in gates {
            let Some((area, door)) = self.behind_gate(gate) else {
                continue;
            };
            at_ports.insert(gate.ship, area);
            let inside = insides.get(&gate.ship);
            doors.extend(inside.and_then(|inside| gate.portal(*inside, (area, &door))));
        }
        self.space.at_ports = at_ports;
        doors
    }

    /// Whether the portal with the number `id` leads into an area at another place.
    pub(crate) fn leads_through_gate(&self, id: u32) -> bool {
        (self.portals().iter()).any(|portal| portal.spec.id == id && is_gate(portal))
    }

    /// Lets somebody go through the port of a station into the area behind it or back, together
    /// with all who are attached to them. The result is who went. Nobody does when there is no
    /// room on the other side.
    pub(crate) fn go_through_gate(&mut self, over: &CrossingEntry) -> Vec<SimId> {
        let (from, to) = (over.source_cell, over.target_cell);
        let portal = (self.portals().iter()).find(|portal| portal.spec.id == over.portal_id);
        let Some(portal) = portal else {
            return Vec::new();
        };
        let into_area = to == portal.spec.cell_b;
        let [ship, area] = portal.rest;
        let (way, floor) = match into_area {
            true => (area, 0.0),
            false => (ship, portal.spec.a_to_b_min_units[2] * UNIT),
        };
        let places: Vec<Vec3> = (BEHIND_M.iter())
            .map(|&[back, side]| way.apply_metres([-back, side, floor]))
            .map(craft_seats::origin_over)
            .collect();
        let place = (self.cell_mut(to))
            .and_then(|cell| craft_seats::room_at(cell.peek(), over.sim_id, &places));
        let Some(place) = place else {
            return Vec::new();
        };
        let went = self.rehome_with_riders(over.sim_id, from, to);
        if !went.is_empty()
            && let Some(cell) = self.cell_mut(to)
        {
            craft_seats::put_beside(&mut cell.sim_mut().world, over.sim_id, place);
        }
        went
    }
}
