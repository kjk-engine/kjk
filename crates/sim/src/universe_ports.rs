//! The ways between ships and areas of the game.
//!
//! A record of the kind `port` names a dock port of a station and one of the station's areas.
//! Whoever leaves a ship through this port comes into that area, and not into the inside of the
//! station. The area is a cell of its own, and it is not where the station is. So the portal itself
//! says how the ship and the area lie to each other (`Joint::Opening`), and no frame does. Two
//! ships at two ports of a station can have ways into the same area.
//!
//! The opening in the area is at the door or the waypoint that the record names, and its floor is
//! as high as the one in the ship. People walk, look, shoot and fight through it as through the
//! doorway between two ships. Whoever goes through comes out where they went in, with the same
//! speed. Behind the opening the area needs a free space of 0.9 m. Whoever is in this space is in
//! the ship in the next tick, and a bolt flies less than that in one tick.
//!
//! The inside of a ship can be an area of the game too (`InsideArea`). Its record says at which
//! door of the area people come in who come through a port or over a ramp of the ship.
//!
//! The portal of a station is there as long as a ship is at the port and the area runs. The host loads the
//! area when a ship with a player aboard is at the port ([`Universe::wanted_sites`]). Like the
//! doorway between two ships, the portal follows from the crafts alone.
//!
//! The story of a game can keep a port shut (`Universe::story_opens`). A ship can dock there, but
//! the host does not load the area, and nobody gets into it. A player in front of the port is told
//! why (`Universe::tell_of_shut_ports`).
//!
//! A craft without an inside, such as a boarding pod, has no portal. A player in the area gets
//! into it with the key for seats. The snapshot of the area does not have the craft, so the host
//! tells the player's game of it ([`Universe::crafts_at_ports`]). A player in a seat of the craft
//! sees through the port. The host tells that player's game where the port leads
//! ([`CraftAtPort::hatch`]).
//!
//! The way back stays open while a player is in the area, also when nobody is aboard of the ship
//! any more. The cell of the ship keeps running then, and so does the inside of the ship. When
//! the players go on to another area, the cell is stored. It comes back when one of them comes
//! back into the area.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use bevy_ecs::prelude::World;
use collision::UNIT;
use sim_core::math::{Vec3, fmin};
use sim_core::universe::{CellFrame, CrossingEntry, Joint, Portal, PortalSpec, RigidXform};
use sim_core::{CellId, CraftPos, InternId, SimId};
use sim_world::craft::RigidState;
use vehicle_api::records::AreaDoor;
use vehicle_api::{DockPort, VehicleDef, turned};

use crate::cell_world::CellWorld;
use crate::universe::Universe;
use crate::universe_docks::{BAND_M, BOX_M, DOORWAY, is_doorway, way_in};
use crate::universe_openings::{Opening, opening};
use crate::world::craft_docks::Joined;
use crate::world::craft_seats;
use crate::world::{Level, SimWorld};

/// How far the opening of a port in an area reaches below the floor, in metres.
const BELOW_M: f32 = 0.5;

/// How much higher somebody comes out of an opening when something low is in the way, in
/// millimetres.
const LIFTS_MM: [i64; 4] = [0, 5, 100, 300];

/// A port of a station with an area behind it, and the ship that is there.
pub(crate) struct Gate {
    /// The cell that the ship and the station are in.
    pub home: CellId,
    pub ship: SimId,
    /// The one of the two crafts that the other one holds. The doorway has its number.
    pub held: SimId,
    /// The port of the ship.
    pub port: DockPort,
    pub station: SimId,
    /// The port of the station.
    of_station: DockPort,
    /// The record of that port.
    record: InternId,
    pub site: InternId,
    /// The name of the area.
    pub area: String,
    /// Where people come out in that area.
    door: AreaDoor,
    /// Whether the story keeps the port shut now.
    pub is_shut: bool,
}

/// What the universe remembers from one tick to the next of a ship at such a port.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AtGate {
    /// The cell that the ship and the station are in.
    pub home: CellId,
    pub station: SimId,
    /// The record of the port.
    port: InternId,
    /// The name of the area behind the port.
    pub area: String,
    /// The cell of the area, while it runs.
    pub behind: Option<CellId>,
}

/// A craft without an inside at a port of a station that leads into an area, or at a port of a ship
/// with rooms. The games of the players near it have to know it ([`Universe::crafts_at_ports`]).
#[derive(Debug, Clone, PartialEq)]
pub struct CraftAtPort {
    pub craft: SimId,
    /// How a player in the area gets into it. There is none for a player in the rooms of the
    /// station. Nobody gets into the craft from there, although it is at a port of these rooms.
    pub entry: Option<PortEntry>,
    /// Where the port leads, for the players in the cell with the craft. Its first side is the cell
    /// with the craft, and the places there are measured from the middle of the craft, along its
    /// axes. Nobody walks through it, because nobody stands in the craft. It is only for looking.
    /// There is none for the players in the other cells.
    pub hatch: Option<Portal>,
}

impl CraftAtPort {
    /// What somebody in a seat of the craft sees through its port. The way and the opening lead to
    /// the axes of the craft ([`Opening::seen_with`]).
    pub fn looks_out(&self) -> Option<Opening> {
        let hatch = self.hatch.as_ref()?;
        let (home, other) = (hatch.spec.cell_a, hatch.spec.cell_b);
        // The portal itself says how its two sides lie to each other. The frames only say that
        // both cells are known.
        let frames = [home, other].map(|cell| (cell, CellFrame::root(cell)));
        let frames = BTreeMap::from(frames);
        opening(&hatch.placed(&frames)?, &frames, home)
    }
}

/// How somebody in an area gets into a craft at a port.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PortEntry {
    /// The record of the craft.
    pub class: InternId,
    /// The record of the port. It says where the craft is in the area ([`port_in_area`]).
    pub port: InternId,
    /// The first free seat of the craft.
    pub seat: u8,
}

/// One end of the way through a port.
#[derive(Clone, Copy)]
pub(crate) struct End {
    /// The cell that people come into here.
    pub cell: CellId,
    /// The port as somebody in the cell sees it. In an area it is at the door or the waypoint
    /// where people come in, at the height of the floor, and it looks out of the area.
    pub port: DockPort,
    is_area: bool,
}

impl End {
    /// The end of the way through `port` at `place` in the area `area`.
    fn in_area(area: CellId, place: RigidState, port: &DockPort) -> Self {
        Self {
            cell: area,
            port: DockPort { at: place, ..*port },
            is_area: true,
        }
    }

    /// The height of the floor, seen from the port, in metres.
    pub fn floor(&self) -> f32 {
        match self.is_area {
            true => 0.0,
            false => -self.port.half[2],
        }
    }

    /// The corners of the box that leads to the other end, in units and along the axes of the
    /// opening. It has half the width `side` and half the height `up`, and its middle is `middle`
    /// metres above the floor.
    fn way_out(&self, [side, up]: [f32; 2], middle: f32) -> [Vec3; 2] {
        let [near, far] = BOX_M.map(|metres| metres / UNIT);
        let low = match self.is_area {
            true => (middle + BELOW_M) / UNIT,
            false => up,
        };
        [[near, -side, -low], [far, side, up]]
    }

    /// The middle of the opening, which is `middle` metres above the floor of an area.
    fn opening(&self, middle: f32) -> Option<RigidState> {
        let at = &self.port.at;
        if !self.is_area {
            return Some(*at);
        }
        let middle = CraftPos::from_metres(at.point([0.0, 0.0, middle]))?;
        Some(RigidState::at(middle, at.rot))
    }
}

/// Where people come into the area `level` at the door or the waypoint with the tag `tag`, or else
/// where the area begins.
fn door_in(level: &Level, tag: Option<&str>) -> Option<RigidState> {
    let (place, _) = level.module()?.entry_for(tag);
    let at = CraftPos::from_metres(place.position.map(f64::from))?;
    Some(RigidState::at(at, turned([place.yaw + 180.0, 0.0, 0.0])))
}

/// Where people come into `area` at `door`, or else where the area begins.
fn place_of(area: &Level, door: Option<&AreaDoor>) -> Option<RigidState> {
    let own = door.and_then(AreaDoor::place);
    own.or_else(|| door_in(area, door.and_then(|door| door.tag.as_deref())))
}

/// Where somebody in `area` gets into a craft at the port of a station with the record `port`.
/// There is no place when the game does not have this record.
pub fn port_in_area(area: &Level, port: InternId) -> Option<RigidState> {
    let port = area.universe().port(port)?;
    place_of(area, Some(&port.record.way_in()))
}

/// Where somebody in `inside` sees the dock port `port` of the ship around them, which has the
/// record `vehicle`. In a room this is the port itself. In an area of the game it is the place
/// where people come in through this port. The answer is none when that is in another area.
pub fn port_inside(inside: &Level, vehicle: &VehicleDef, port: &DockPort) -> Option<RigidState> {
    if vehicle.inside_area().is_none() {
        return Some(port.at);
    }
    let name = &vehicle.hardpoints.get(usize::from(port.number))?.name;
    let door = vehicle.door_inside(name);
    let module = door.and_then(|door| door.module.as_deref());
    if module.is_some_and(|module| !module.eq_ignore_ascii_case(inside.name())) {
        return None;
    }
    place_of(inside, door)
}

/// The way between `ends`. `held` is the craft that the other one holds. The rooms of two ships
/// meet at their ports. An area is at another place, and its floor is as high in the opening as
/// that of the ship.
pub(crate) fn way_between(held: SimId, ends: [End; 2]) -> Option<Portal> {
    // The narrower of the two doors is the one that everybody has to fit through.
    let least = |axis: usize| fmin(ends[0].port.half[axis], ends[1].port.half[axis]);
    let is_area = ends.iter().any(|end| end.is_area);
    let room = ends.iter().find(|end| !end.is_area);
    let middle = room.map_or(least(2), |room| room.port.half[2]);
    let half = [1, 2].map(|axis| least(axis) / UNIT);
    let [[a_min, a_max], [b_min, b_max]] = ends.map(|end| end.way_out(half, middle));
    let mut portal = Portal::new(PortalSpec {
        id: DOORWAY | held.0,
        cell_a: ends[0].cell,
        cell_b: ends[1].cell,
        a_to_b_min_units: a_min,
        a_to_b_max_units: a_max,
        b_to_a_min_units: b_min,
        b_to_a_max_units: b_max,
        band_half_depth_units: BAND_M / UNIT,
        open: true,
    });
    if is_area {
        portal.joint = Joint::Opening;
    }
    let [a, b] = ends;
    portal.rest = [
        way_in(a.cell, &a.opening(middle)?)?,
        way_in(b.cell, &b.opening(middle)?)?,
    ];
    Some(portal)
}

/// The way through the port `own` of the craft `craft`, which has no inside and is in the cell
/// `home`, to `other` ([`CraftAtPort::hatch`]).
pub(crate) fn hatch(craft: SimId, (home, own): (CellId, &DockPort), other: End) -> Option<Portal> {
    let own = End {
        cell: home,
        port: *own,
        is_area: false,
    };
    let mut hatch = way_between(craft, [own, other])?;
    // The craft moves through its cell, so the frames of the two cells do not say the way.
    hatch.joint = Joint::Opening;
    Some(hatch)
}

/// Whether `portal` leads through a port into an area or out of one.
pub(crate) fn is_gate(portal: &Portal) -> bool {
    is_doorway(portal) && portal.joint == Joint::Opening
}

/// The way of a character who goes through an opening along `way` into the cell with the world
/// `there`. `at` is where the character is before, in metres. When something low is in the way
/// there, they come out a little higher. There is no way when a wall or a closed door is in the
/// way. The client of a player asks this too, so it expects the same as the host.
pub fn way_with_room(there: &mut SimWorld, way: RigidXform, at: Vec3) -> Option<RigidXform> {
    way_to_room(&mut there.world, way, at)
}

fn way_to_room(there: &mut World, way: RigidXform, at: Vec3) -> Option<RigidXform> {
    let lift = lift_to_room(way.apply_metres(at), |at| craft_seats::fits(there, at))?;
    way.then(RigidXform::by_mm([0, 0, lift]))
}

/// Whether a character has room at `at` or a little higher, in metres, in an area with the level
/// `level` whose doors stand as `states` says.
pub(crate) fn has_room(level: &Level, states: Option<&[u8]>, at: Vec3) -> bool {
    lift_to_room(at, |at| craft_seats::is_free(level, states, at)).is_some()
}

/// How much higher than `at` a character comes out, in millimetres, when `fits` says where there is
/// room for it.
fn lift_to_room([x, y, z]: Vec3, mut fits: impl FnMut(Vec3) -> bool) -> Option<i64> {
    (LIFTS_MM.into_iter()).find(|lift| fits([x, y, z + *lift as f32 / 1000.0]))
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
        ends.filter_map(|(home, held, (ship, port, craft, of_station))| {
            let station = *stations.get(&craft)?;
            let level = self.cell(home)?.sim().level();
            let catalog = level.universe();
            let vehicle = catalog.station(station)?.record.vehicle.as_deref()?;
            let vehicle = level.vehicles().vehicle(InternId::of(vehicle))?;
            let name = &(vehicle.hardpoints)
                .get(usize::from(of_station.number))?
                .name;
            let mut ports = catalog.ports_of(station);
            let own = ports.find(|port| port.record.hardpoint == *name)?;
            let site = catalog.site(InternId::of(own.record.site.as_deref()?))?;
            Some(Gate {
                home,
                ship,
                held,
                port,
                station: craft,
                of_station,
                record: own.id,
                site: site.id,
                area: site.area.clone(),
                door: own.record.way_in(),
                is_shut: !self.story_opens(site),
            })
        })
        .collect()
    }

    /// The end of the way through `gate` in the area behind it, when the port is open and the area
    /// runs.
    pub(crate) fn behind_gate(&self, gate: &Gate) -> Option<End> {
        if gate.is_shut {
            return None;
        }
        let area = self.area_of(&gate.area)?;
        let place = self.door_of(area, Some(&gate.door))?;
        Some(End::in_area(area, place, &gate.of_station))
    }

    /// Where people come into the area `area` at `door`, which belongs to the record of a ship or
    /// of a port, or else where the area begins. The place is on the floor and looks out of the
    /// area.
    pub(crate) fn door_of(&self, area: CellId, door: Option<&AreaDoor>) -> Option<RigidState> {
        place_of(self.cell(area)?.sim().level(), door)
    }

    /// The end of the way through `port` in the cell `inside` of `craft`, which is in the cell
    /// `home`.
    pub(crate) fn end_inside(
        &mut self,
        (home, craft): (CellId, SimId),
        inside: CellId,
        port: &DockPort,
    ) -> Option<End> {
        let class = self.cell_mut(home)?.craft_body(craft)?.class;
        let catalog = Arc::clone(self.cell(home)?.sim().level().vehicles());
        let vehicle = catalog.vehicle(class)?;
        if vehicle.inside_area().is_none() {
            return Some(End {
                cell: inside,
                port: *port,
                is_area: false,
            });
        }
        let name = &vehicle.hardpoints.get(usize::from(port.number))?.name;
        let door = vehicle.door_inside(name);
        let deck = match door.and_then(|door| door.module.as_deref()) {
            Some(module) => self.area_of(module)?,
            None => inside,
        };
        let place = self.door_of(deck, door)?;
        Some(End::in_area(deck, place, port))
    }

    /// The area into which people come who leave the ship `ship` through the port that it is at.
    pub(crate) fn area_at_port(&self, ship: SimId) -> Option<CellId> {
        self.space.at_ports.get(&ship)?.behind
    }

    /// Where the port of `craft` is in the area behind it, in metres of the area.
    pub(crate) fn port_behind(&self, craft: SimId) -> Option<Vec3> {
        let at = self.space.at_ports.get(&craft)?;
        let area = self.cell(at.behind?)?.sim().level();
        Some(port_in_area(area, at.port)?.pos.metres_f32())
    }

    /// The ships at a port that leads into an area with a player.
    pub(crate) fn ships_before_players(&mut self) -> Vec<(SimId, AtGate)> {
        if self.space.at_ports.is_empty() {
            return Vec::new();
        }
        let homes = self.seat_cells();
        let has_player = |at: &AtGate| {
            let area = at.behind;
            area.is_some_and(|area| homes.values().any(|home| *home == area))
        };
        (self.space.at_ports.iter())
            .filter(|(_, at)| has_player(at))
            .map(|(ship, at)| (*ship, at.clone()))
            .collect()
    }

    /// The names of the areas behind the ports in the cell `home` where a ship is.
    pub(crate) fn areas_at_ports(&self, home: CellId) -> BTreeSet<String> {
        // Two cells can have become one since the ports were looked at.
        let is_here = |ship: &SimId| self.entity_cell(*ship) == Some(home);
        (self.space.at_ports.iter())
            .filter(|(ship, _)| is_here(ship))
            .map(|(_, at)| at.area.clone())
            .collect()
    }

    /// The crafts without an inside at the ports of stations that lead into an area, for the
    /// players in each cell. In the area these are the crafts with a free seat that somebody can
    /// get into there. In the rooms of the station they are the crafts that nobody gets into from
    /// the rooms. In the cell of the craft they are the crafts with a player, who looks through the
    /// port into an area or into the rooms of another ship. Every list goes by rising number. A game
    /// without such a craft has no list.
    pub fn crafts_at_ports(&mut self) -> BTreeMap<CellId, Vec<CraftAtPort>> {
        let mut all: BTreeMap<CellId, Vec<CraftAtPort>> = BTreeMap::new();
        let insides = self.insides();
        if self.space.at_ports.is_empty() && insides.is_empty() {
            return all;
        }
        for (home, craft) in self.hatches() {
            all.entry(home).or_default().push(craft);
        }
        let decks = self.decks();
        for (craft, at) in self.space.at_ports.clone() {
            if insides.contains_key(&craft) {
                continue;
            }
            for (deck, _) in decks.iter().filter(|(_, ship)| **ship == at.station) {
                all.entry(*deck).or_default().push(CraftAtPort {
                    craft,
                    entry: None,
                    hatch: None,
                });
            }
            let entry = at.behind.and_then(|area| {
                let state = self.craft(craft)?;
                let class = state.body?.class;
                let catalog = self.cell(at.home)?.sim().level().vehicles();
                let seat = (catalog.vehicle(class)?).first_free(&state.seats?, |_| true)?;
                let seat = u8::try_from(seat).ok()?;
                let port = at.port;
                Some((area, PortEntry { class, port, seat }))
            });
            if let Some((area, entry)) = entry {
                all.entry(area).or_default().push(CraftAtPort {
                    craft,
                    entry: Some(entry),
                    hatch: None,
                });
            }
        }
        for list in all.values_mut() {
            list.sort_by_key(|at| at.craft);
        }
        all
    }

    /// The portals through `gates` for the ships that have an inside. `is_shut` says whether a
    /// mod has shut the port at which the craft with this number is held. This also notes which
    /// ships have an area at their ports.
    pub(crate) fn gate_doors(
        &mut self,
        gates: &[Gate],
        insides: &BTreeMap<SimId, CellId>,
        is_shut: impl Fn(SimId) -> bool,
    ) -> Vec<Portal> {
        let mut at_ports = BTreeMap::new();
        let mut doors = Vec::new();
        for gate in gates {
            let end = self.behind_gate(gate);
            at_ports.insert(
                gate.ship,
                AtGate {
                    home: gate.home,
                    station: gate.station,
                    port: gate.record,
                    area: gate.area.clone(),
                    behind: end.map(|end| end.cell),
                },
            );
            let Some(end) = end.filter(|_| !is_shut(gate.held)) else {
                continue;
            };
            let inside = insides.get(&gate.ship);
            let own = inside
                .and_then(|inside| self.end_inside((gate.home, gate.ship), *inside, &gate.port));
            doors.extend(own.and_then(|own| way_between(gate.held, [own, end])));
        }
        self.space.at_ports = at_ports;
        doors
    }

    /// Whether the portal with the number `id` leads into an area at another place.
    pub(crate) fn leads_through_gate(&self, id: u32) -> bool {
        (self.portals().iter()).any(|portal| portal.spec.id == id && is_gate(portal))
    }

    /// The ways of the characters `who` through an opening along `way`, from the first cell into
    /// the second one. Whoever has no room there is not in the answer.
    pub(crate) fn ways_with_room(
        &mut self,
        (from, to): (CellId, CellId),
        way: RigidXform,
        who: &[SimId],
    ) -> BTreeMap<SimId, RigidXform> {
        let mut own = |who: SimId| {
            let at = self.cell_mut(from)?.entity(who)?.position;
            way_to_room(self.cell_mut(to)?.peek(), way, at)
        };
        (who.iter())
            .filter_map(|&who| Some((who, own(who)?)))
            .collect()
    }

    /// Lets somebody or a shot go through a port into the area behind it or back, together with
    /// all who are attached to them. They come out where they went in, as the opening says. The
    /// result is who went. A character does not go when there is no room on the other side.
    pub(crate) fn go_through_gate(&mut self, over: &CrossingEntry) -> Vec<SimId> {
        let (from, to) = (over.source_cell, over.target_cell);
        let portal = (self.portals().iter()).find(|portal| portal.spec.id == over.portal_id);
        let Some(mut way) = portal.and_then(|portal| portal.own_way(from)) else {
            return Vec::new();
        };
        let state = self
            .cell_mut(from)
            .and_then(|cell| cell.entity(over.sim_id));
        if let Some(character) = state.filter(|state| state.player.is_some()) {
            let there = self.cell_mut(to).map(CellWorld::peek);
            let with_room = there.and_then(|there| way_to_room(there, way, character.position));
            let Some(higher) = with_room else {
                return Vec::new();
            };
            way = higher;
        }
        self.go_with_riders(over.sim_id, (from, to), Some(way))
    }
}
