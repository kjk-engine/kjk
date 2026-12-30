//! The ramps between the insides of ships and the ground that the ships stand on.
//!
//! A ramp is a portal that nobody adds by hand, like the doorway between two docked
//! ships. It is there as long as the ship stands still on the ground and does not get
//! ready to take off. It follows from the ship alone, so a loaded game and a host that
//! has just started make the same one.
//!
//! The inside of a ship is where its hull is. When it has the ramp in it, people walk
//! down on the ramp and step onto the ground, as through every other portal. The
//! insides of the games have a door that is at another place than the ramp of the
//! model. People then come out at the foot of the ramp when they go through the door.
//! They see the ground through it, but shots and blows do not go through. For a ship whose
//! inside is an area of the game, the record names the door or the waypoint of the area
//! (`InsideArea::doors`). This door can look into another direction than the ramp. People
//! then walk and look on in the direction in which they saw the ground through the door.

use sim_core::math::Vec3;
use sim_core::universe::{CrossingEntry, Portal, PortalSpec, RigidXform, frame_xform};
use sim_core::{CellId, CraftPos, SimId};
use sim_world::craft::RigidState;
use vehicle_api::Ramp;

use crate::universe::Universe;
use crate::universe_docks::{BAND_M, BOX_M, way_in};
use crate::universe_ports::is_gate;
use crate::world::craft_docks::ramps_down;
use crate::world::craft_seats;

/// The bit that the number of every ramp has. The highest bit tells which of the ship's
/// two ramps it is, and the lower ones are the number of the ship.
const RAMP: u32 = 1 << 30;

/// How far behind the door of a ramp in an area of the game the way out begins and ends, in
/// metres. Whoever comes in is in front of it, so nobody goes back in the next tick.
const BACK_M: [f32; 2] = [0.1, 1.6];

/// How far this way out reaches below and above the floor of the area, in metres.
const HIGH_M: [f32; 2] = [0.5, 2.5];

/// How far the ground at the foot of a ramp can be lower and higher than where the ship
/// expects it, in metres.
const UNEVEN_M: [f32; 2] = [1.5, 1.0];

/// How much higher somebody is put when the ground is in the way, in metres.
const LIFTS_M: [f32; 3] = [0.0, 0.6, 1.2];

/// How far beside the ramp somebody is put when another one stands in front of it: along
/// the way out and to the left, in metres.
const ASIDE_M: [[f32; 2]; 4] = [[0.0, 0.0], [0.0, 0.8], [0.0, -0.8], [0.9, 0.0]];

/// Whether a portal with this number is a ramp.
pub(crate) const fn is_ramp(portal: u32) -> bool {
    portal & RAMP != 0
}

/// Whether what comes to `portal` can go through it: a character, a craft or a shot. A
/// craft does not fit on a ramp, nor through the port of a station into an area. A shot flies
/// through that port, and up a ramp that is a part of the inside.
pub(crate) fn lets_over(portal: &Portal, is_character: bool, is_craft: bool) -> bool {
    let is_way = is_ramp(portal.spec.id) || is_gate(portal);
    !is_way || is_character || portal.is_seamless() && !is_craft
}

/// Half the width and half the height of the doorways of a ramp, in units.
pub(crate) fn half_of(ramp: &PortalSpec) -> [f32; 2] {
    let [_, side, up] = ramp.b_to_a_max_units;
    [side, up - UNEVEN_M[1] / collision::UNIT]
}

/// The way over the ramp `portal`, which leads from the frame of `from` to that of the cell on the
/// other side. Whoever walks out through the door inside of the ship walks away from the ship at
/// the foot of the ramp. The door can be at another place than the foot, and an area of the game
/// can have it turned into another direction.
pub(crate) fn ramp_way(portal: &Portal, from: CellId) -> Option<RigidXform> {
    let there = portal.other_side(from)?;
    portal.axes(from)?.inverse().then(portal.axes(there)?)
}

const fn number(ship: SimId, nth: usize) -> u32 {
    (nth as u32) << 31 | RAMP | ship.0
}

impl Universe {
    /// Lets down the ramps of the ships that have landed, and takes away those of ships
    /// that leave.
    pub(crate) fn let_down_ramps(&mut self) {
        let insides = self.insides();
        let had_none = !(self.portals().iter()).any(|portal| is_ramp(portal.spec.id));
        if insides.is_empty() && had_none {
            return;
        }
        let mut wanted: Vec<Portal> = Vec::new();
        for home in self.active_cell_ids() {
            let down = (self.cell_mut(home)).map(|cell| ramps_down(cell.peek()));
            for (ship, ramps) in down.into_iter().flatten() {
                let Some(&inside) = insides.get(&ship).filter(|inside| **inside != home) else {
                    continue;
                };
                for (nth, ramp) in ramps.iter().enumerate() {
                    let id = number(ship, nth);
                    let ramp = self.ramp_inside((home, ship), inside, (nth, ramp));
                    let ramp = ramp.as_ref();
                    wanted.extend(ramp.and_then(|ramp| portal(id, ramp, (inside, home))));
                }
            }
        }
        self.replace_portals(wanted, |portal| is_ramp(portal.spec.id));
    }

    /// The ramp `nth` of `ship`, which is in the cell `home`, as somebody in the cell `inside`
    /// of the ship sees it.
    fn ramp_inside(
        &mut self,
        (home, ship): (CellId, SimId),
        inside: CellId,
        (nth, ramp): (usize, &Ramp),
    ) -> Option<Seen> {
        let class = self.cell_mut(home)?.craft_body(ship)?.class;
        let vehicle = self.cell(home)?.sim().level().vehicles().vehicle(class)?;
        if vehicle.inside_area().is_none() {
            return Some(Seen {
                ramp: *ramp,
                in_area: false,
            });
        }
        let mut ramps = vehicle.hardpoints.iter().filter(|h| h.is_ramp());
        let door = vehicle.door_inside(&ramps.nth(nth)?.name);
        // The place is on the floor, and the middle of the doorway is above it.
        let door = self.door_of(inside, door)?;
        let middle = door.point([0.0, 0.0, ramp.half[2]]);
        Some(Seen {
            ramp: Ramp {
                foot: vehicle.seen_inside().carry(&ramp.foot)?,
                door: RigidState::at(CraftPos::from_metres(middle)?, door.rot),
                half: ramp.half,
            },
            in_area: true,
        })
    }

    /// Lets somebody go over a ramp, together with all who are attached to them. The
    /// result is who went. Nobody does when there is no room on the other side.
    pub(crate) fn walk_over(&mut self, over: &CrossingEntry) -> Vec<SimId> {
        let (from, to) = (over.source_cell, over.target_cell);
        let Some(place) = self.other_end(over) else {
            return Vec::new();
        };
        let portal = (self.portals().iter()).find(|portal| portal.spec.id == over.portal_id);
        // A door at another place can be turned against the foot of the ramp.
        let turned = portal.filter(|portal| !portal.is_seamless());
        let turned = turned.and_then(|portal| ramp_way(portal, from));
        let went = self.go_with_riders(over.sim_id, (from, to), turned);
        if !went.is_empty()
            && let Some(cell) = self.cell_mut(to)
        {
            craft_seats::put_beside(&mut cell.sim_mut().world, over.sim_id, place);
        }
        went
    }

    /// Where the one who goes `over` a ramp comes out, as their origin in units.
    fn other_end(&mut self, over: &CrossingEntry) -> Option<Vec3> {
        let CrossingEntry {
            source_cell: from,
            target_cell: to,
            sim_id: who,
            portal_id,
        } = *over;
        let portal = (self.portals().iter()).find(|portal| portal.spec.id == portal_id)?;
        let (inside, home) = (portal.spec.cell_a, portal.spec.cell_b);
        let is_seamless = portal.is_seamless();
        let [door, foot] = portal.rest;
        let into = to == inside;
        let at = self.cell_mut(from)?.entity(who)?.position;
        // The way out of the ship, and along the ship to the other end of the ramp.
        let out = frame_xform(self.frames(), inside, home)?;
        let climb = |at: Vec3, down: RigidXform, up: RigidXform| {
            up.apply_metres(down.inverse().apply_metres(at))
        };
        let there = |[ahead, left]: [f32; 2], lift: f32| {
            let beside = match into {
                true => door.turn([ahead, left, 0.0]),
                false => foot.turn([ahead, left, 0.0]),
            };
            let [x, y, z] = match into {
                true => {
                    let at = climb(out.inverse().apply_metres(at), foot, door);
                    std::array::from_fn(|axis| at[axis] - beside[axis])
                }
                false => {
                    let at = climb(at, door, foot);
                    out.apply_metres(std::array::from_fn(|axis| at[axis] + beside[axis]))
                }
            };
            [x, y, z + lift]
        };
        let world = self.cell_mut(to)?.peek();
        let exact = there([0.0; 2], 0.0);
        if is_seamless && craft_seats::fits(world, exact) {
            return Some(exact.map(|metres| metres / collision::UNIT));
        }
        let aside = match is_seamless {
            true => &ASIDE_M[..1],
            false => &ASIDE_M[..],
        };
        let places: Vec<Vec3> = (LIFTS_M.iter())
            .flat_map(|&lift| aside.iter().map(move |&beside| (beside, lift)))
            .map(|(beside, lift)| there(beside, lift))
            .collect();
        craft_seats::room_at(world, who, &places)
    }
}

/// A ramp as somebody inside of its ship sees it.
struct Seen {
    ramp: Ramp,
    /// The door of the ramp is a door or a waypoint of an area of the game.
    in_area: bool,
}

/// The ramp with the number `id` between the cell inside of a ship and the one that the
/// ship stands in. Both boxes are given along the axes of their doorways. There is none
/// when a doorway is out of the reach of a cell.
fn portal(id: u32, seen: &Seen, (inside, home): (CellId, CellId)) -> Option<Portal> {
    let Seen { ramp, in_area } = seen;
    let units = |metres: f32| metres / collision::UNIT;
    let [near, far] = BOX_M.map(units);
    let [_, side, up] = ramp.half.map(units);
    let [lower, higher] = UNEVEN_M.map(units);
    // The box inside begins at the door. That of an area reaches further, because the door is
    // where the area has one.
    let ([begins, ends], [low, high]) = match in_area {
        true => {
            let [low, high] = HIGH_M.map(units);
            (BACK_M.map(units), [up + low, high - up])
        }
        false => ([near, far], [up; 2]),
    };
    let is_seamless = ramp.is_seamless() && !in_area;
    let mut portal = Portal::new(PortalSpec {
        id,
        cell_a: inside,
        cell_b: home,
        a_to_b_min_units: [begins, -side, -low],
        a_to_b_max_units: [ends, side, high],
        // From outside people come the other way, to the side of the ship.
        b_to_a_min_units: [-far, -side, -up - lower],
        b_to_a_max_units: [-near, side, up + higher],
        band_half_depth_units: match is_seamless {
            true => BAND_M / collision::UNIT,
            false => 0.0,
        },
        open: true,
    });
    portal.rest = [way_in(inside, &ramp.door)?, way_in(inside, &ramp.foot)?];
    Some(portal)
}
