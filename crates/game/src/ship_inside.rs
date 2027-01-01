//! The room inside of a ship as a joined player's game draws it.
//!
//! The record of a ship describes its rooms (`InsideRecord`). The scene of such a cell has
//! these rooms with their furniture and their lamps (`ship_rooms`), and the sky of the cell in
//! which the ship flies. The host tells the place of that cell. The client has its snapshots
//! and the way from there to the room at the moment that is drawn (`CellPicture`).
//!
//! In each frame the sky and the light of the star are turned as the ship turns
//! (`space_view`). The star shines through the windows, and the patches of its light move over
//! the floor and the walls (`exterior_sun`). The other ships, their missiles and their shots are drawn where they are
//! seen from the room ([`look_out`]). The own ship is left out, because the room is drawn in
//! its place.
//!
//! A ship that has landed keeps its room. The game draws one area at a time, so the windows
//! cannot show the ground around the ship. They have shutters, which are closed there
//! ([`close_windows`]). Each ship has its own ones. Somebody in front of a docked ship looks
//! through the doorway at its windows, and they are open then as they are for its crew.
//!
//! The character finds the seats and the damaged parts of the ship from the room. Their
//! places count from the middle of the ship, which is the middle of the room ([`around`]).
//!
//! Whoever sits in a seat of the ship is in the cell of the ship and not in the room. The room
//! shows these people as guests in its snapshots ([`Crew::seat`]). They can only be looked at.
//!
//! The other way round, somebody in a seat whose camera is `cockpit` sees those who walk about in
//! the room ([`Walkers`]). They are guests in the snapshots of the cell in which the ship flies.

use std::collections::BTreeMap;
use std::sync::Arc;

use asset_odyssey::model::ModelIr;
use asset_odyssey::texture::TextureIr;
use bevy::math::{Affine3A, DVec3};
use bevy::prelude::*;
use net::session::client::CellPicture;
use sim::craft::{Contact, CraftState};
use sim::module::ObjectKind;
use sim::{
    CellId, CraftPos, DetQuat, EntityState, InGalaxy, InternId, Kind, Level, Presented, Rebase,
    RigidXform, SimId, Snapshot,
};
use vehicle_api::{Inside, VehicleCatalog};

use crate::active_scenes::{ActiveScenes, CellMember};
use crate::crafts_around::CraftViews;
use crate::doorway_walls::{BehindDoorway, WallsBehind};
use crate::doorways::SeenDoorways;
use crate::exterior_sun::{Rooms, RoomsOfScene, SunShines, SunlitRooms};
use crate::lifecycle_view::SceneCamera;
use crate::net_join::Joined;
use crate::scene::{ControlledAt, RenderOrigin, game_to_bevy, to_bevy_exact, to_game_world};
use crate::ship_rooms::{self, Shutters};
use crate::sim_host::{OwnView, PresentedSnapshot, SceneSwap};
use crate::space_view;
use crate::vehicle_shots::{self, DrawnShot, DrawnShots, OwnShots};
use crate::vehicle_use::{self, DrawnCraft, DrawnCrafts};
use crate::viewer::{LoadedScene, Placed};

#[cfg(feature = "probes")]
#[path = "ship_windows_probes.rs"]
pub mod window_probes;

/// The light of the lamps in a room.
const LAMPS: [f32; 3] = [0.62, 0.62, 0.66];

/// The own ship is at most so far from the middle of its room, in metres. It is not exactly
/// there while the client moves the ship and the room on between two snapshots.
const SAME_PLACE_M: f64 = 3.0;

/// Sparks and marks on a wall of a room are at most so far outside of the room, in metres.
const AT_WALL_M: f32 = 0.2;

/// The scene of the room inside of the ship with the record `ship`. `level` is the level of
/// the room, and `at` is the place of the cell in which the ship flies.
pub fn scene(name: &str, level: &Level, ship: InternId, at: Option<&InGalaxy>) -> LoadedScene {
    let mut scene = space_view::scene(name, level.universe(), at);
    let vehicle = level.vehicles().vehicle(ship);
    if let (Some(inside), Some(mut room)) = (
        vehicle.and_then(|vehicle| vehicle.inside.as_ref()),
        scene.models.first().cloned(),
    ) {
        // Its lamps and its glass have no lightmap, and a static model without one stays black.
        room.is_static = false;
        room.ir = ship_rooms::shutters(inside);
        scene.models.push(room.clone());
        let docks = vehicle.into_iter().flat_map(|vehicle| vehicle.docks());
        let ports: Vec<Affine3A> = docks.map(|port| ship_rooms::of_port(&port.at)).collect();
        let (models, pictures) = ship_rooms::split_at_ports(&light_name(ship), inside, &ports);
        for ir in models.into_iter().filter(|ir| !ir.meshes.is_empty()) {
            scene.models.push(Placed { ir, ..room.clone() });
        }
        scene.textures.extend(pictures);
        scene.builds.insert(Arc::new(RoomsOfScene(inside.clone())));
    }
    scene.ambient = LAMPS;
    scene.windowed = true;
    scene
}

/// The name of the lightmap for the rooms of the ship with the record `ship`.
fn light_name(ship: InternId) -> String {
    format!("{:016x}", ship.0)
}

/// The rooms of `vehicle` with their pictures, as they are drawn around the camera of somebody
/// in a seat.
pub fn cockpit(vehicle: InternId, inside: &Inside) -> (ModelIr, BTreeMap<String, TextureIr>) {
    let (mut rooms, pictures) = ship_rooms::model(&light_name(vehicle), inside);
    for mesh in &mut rooms.meshes {
        mesh.shadow = false;
    }
    (rooms, pictures)
}

/// How the entity `id` of the snapshots `shown` is at the moment that is drawn, in their cell.
///
/// A ship that has just come into the cell is only in the later one of the two snapshots. It is
/// moved back by the way that it still flies until then. The room inside of the ship is drawn
/// where the ship is at this moment, so without this a fast ship would be too far away from it.
fn craft_at(shown: &Presented, catalog: &VehicleCatalog, id: SimId) -> Option<DrawnCraft> {
    let (from, to) = (shown.previous(), shown.current());
    let mut craft = vehicle_use::between(catalog, (from, to, shown.alpha()), id)?;
    if own_craft(from, id).is_none() {
        let between_ms = to.time_ms.saturating_sub(from.time_ms) as f32;
        let left_s = between_ms * (1.0 - shown.alpha()) / 1_000.0;
        craft.exact -= (craft.vel * left_s).as_dvec3();
        craft.at = craft.exact.as_vec3();
    }
    Some(craft)
}

/// A place in metres after the way `way`.
fn moved(way: RigidXform, at: DVec3) -> Option<DVec3> {
    let there = way.apply_craft(CraftPos::from_metres(at.to_array())?)?;
    Some(DVec3::from_array(there.metres()))
}

pub(crate) fn quat(rot: DetQuat) -> Quat {
    Quat::from_array(rot.unit().map(|part| part as f32)).normalize()
}

/// The records of the ships that can be around `level`: the one that has it as its room, or
/// those that have this area of the game as their inside.
fn classes(level: &Level) -> Vec<InternId> {
    if let Some(room) = level.ship_around() {
        return vec![room];
    }
    (level.vehicles().vehicles())
        .filter(|vehicle| {
            let area = vehicle.inside_area();
            area.is_some_and(|area| area.module.eq_ignore_ascii_case(level.name()))
        })
        .map(|vehicle| vehicle.id)
        .collect()
}

/// The cell in which the ship around `level` is, and the ship. There is none when `level` is
/// no inside of a ship, or when the client does not have that cell.
fn own_ship<'a>(own: &'a OwnView, level: &Level) -> Option<(&'a CellPicture, SimId)> {
    ship_around(own, level, RigidXform::IDENTITY)
}

/// The same for a cell with the level `level` that is drawn beside the shown one. `way` leads from
/// its places to those of the shown cell.
fn ship_around<'a>(
    own: &'a OwnView,
    level: &Level,
    way: RigidXform,
) -> Option<(&'a CellPicture, SimId)> {
    if own.others.is_empty() {
        return None;
    }
    let place = PlaceOfShip::of(level, way)?;
    let near = own.others.iter().filter_map(|picture| {
        let (away, ship) = place.nearest((&picture.shown, picture.way))?;
        Some((away, picture, ship))
    });
    let (_, picture, ship) = near.min_by(|a, b| a.0.total_cmp(&b.0))?;
    Some((picture, ship))
}

/// Where the ship around a room is in the shown cell.
struct PlaceOfShip<'a> {
    classes: Vec<InternId>,
    catalog: &'a VehicleCatalog,
    middle: DVec3,
}

impl<'a> PlaceOfShip<'a> {
    /// For the room `level`. `way` leads from its places to those of the shown cell.
    fn of(level: &'a Level, way: RigidXform) -> Option<Self> {
        let classes = classes(level);
        let catalog = level.vehicles();
        let vehicle = catalog.vehicle(*classes.first()?)?;
        let middle = moved(way, DVec3::from_array(vehicle.seen_inside().pos.metres()))?;
        Some(Self {
            classes,
            catalog,
            middle,
        })
    }

    /// The ship among the crafts of the snapshots `shown`, and how far it is from its place, in
    /// metres. `way` leads from their cell to the shown one.
    fn nearest(&self, (shown, way): (&Presented, RigidXform)) -> Option<(f64, SimId)> {
        let is_it = |craft: &CraftState| {
            let body = craft.body;
            body.is_some_and(|body| self.classes.contains(&body.class))
        };
        let crafts = shown.current().crafts.iter();
        let near = crafts
            .filter(|(_, craft)| is_it(craft))
            .filter_map(|(id, _)| {
                let at = craft_at(shown, self.catalog, *id)?.exact;
                let away = moved(way, at)?.distance(self.middle);
                (away <= SAME_PLACE_M).then_some((away, *id))
            });
        near.min_by(|a, b| a.0.total_cmp(&b.0))
    }
}

/// The world around the ship that has the room `level`, and the turn from there to the room.
pub(crate) fn world_around<'a>(own: &'a OwnView, level: &Level) -> Option<(&'a Snapshot, Quat)> {
    let (picture, _) = own_ship(own, level)?;
    let turn = quat(picture.way.rotation());
    Some((picture.shown.current(), turn))
}

/// The turn from the world around the ship that has the room `level` to the shown cell. `way` leads
/// from the places of the room to those of the shown cell.
pub(crate) fn turn_around(own: &OwnView, level: &Level, way: RigidXform) -> Option<Quat> {
    let (picture, _) = ship_around(own, level, way)?;
    Some(quat(picture.way.rotation()))
}

/// The ship around `level`, as somebody in there sees it: it does not turn, and its middle is
/// the middle of the room, or where the record says for an area of the game. There is none when
/// `level` is no inside of a ship.
pub fn around(own: &OwnView, level: &Level) -> Option<(SimId, CraftState)> {
    let (picture, ship) = own_ship(own, level)?;
    let mut craft = own_craft(picture.shown.current(), ship)?.clone();
    let body = craft.body.as_mut()?;
    let there = level.vehicles().vehicle(body.class)?.seen_inside();
    (body.body.pos, body.body.rot) = (there.pos, there.rot);
    Some((ship, craft))
}

/// A craft without an inside at a dock port of the ship around a room, such as a boarding pod, or
/// at a port that leads into an area. Somebody in the room or in the area gets into it through the
/// port.
#[derive(Debug, Clone, PartialEq)]
pub struct AtPort {
    pub id: SimId,
    /// The record of the craft.
    pub class: InternId,
    /// The first free seat of the craft. There is none when all of them are taken or locked.
    pub free: Option<u8>,
    /// Where the port is, in metres of the room or of the area.
    pub port: Vec3,
}

/// The crafts without an inside that somebody in `level` gets into through a port. In a room they
/// are at the ports of the ship around it. In an area they are at the ports of a station that lead
/// into this area.
pub fn at_ports(own: &OwnView, level: &Level) -> Vec<AtPort> {
    let mut all = at_ports_of_ship(own, level);
    // Nobody gets from a room into a craft whose port leads into an area.
    all.retain(|at| {
        let mut told = own.ports.iter();
        !told.any(|told| told.craft == at.id && told.entry.is_none())
    });
    all.extend(own.ports.iter().filter_map(|told| {
        let entry = told.entry?;
        let port = sim::port_in_area(level, entry.port)?;
        Some(AtPort {
            id: told.craft,
            class: entry.class,
            free: Some(entry.seat),
            port: Vec3::from_array(port.pos.metres_f32()),
        })
    }));
    all
}

/// The crafts without an inside at the ports of the ship around `level`, as the snapshot of the
/// cell with the ship has them.
fn at_ports_of_ship(own: &OwnView, level: &Level) -> Vec<AtPort> {
    let found = || {
        let (picture, ship) = own_ship(own, level)?;
        let outside = picture.shown.current();
        let around = own_craft(outside, ship)?;
        let catalog = level.vehicles();
        let vehicle = catalog.vehicle(around.body?.class)?;
        let at_port = |(id, craft): &(SimId, CraftState)| {
            let own = catalog.vehicle(craft.body?.class)?;
            let has_inside = own.inside.is_some();
            let number = port_between((ship, around), (*id, craft)).filter(|_| !has_inside)?;
            let seats = craft.seats.as_ref()?;
            let free = own.first_free(seats, |_| true);
            let port = sim::port_inside(level, vehicle, &vehicle.dock(number)?)?;
            Some(AtPort {
                id: *id,
                class: own.id,
                free: free.and_then(|nth| u8::try_from(nth).ok()),
                port: Vec3::from_array(port.pos.metres_f32()),
            })
        };
        Some(outside.crafts.iter().filter_map(at_port).collect())
    };
    found().unwrap_or_else(Vec::new)
}

/// What the game of a player in the room of `ship` has of the world, for checks. The ship is in the
/// snapshot `outside` and is not turned, and `room` is the snapshot of the room.
#[cfg(feature = "probes")]
pub fn view_from_room(outside: Arc<Snapshot>, room: Arc<Snapshot>, ship: SimId) -> Option<OwnView> {
    let middle = own_craft(&outside, ship)?.body?.body.pos.to_mm();
    Some(OwnView {
        others: vec![CellPicture {
            cell: CellId(1),
            shown: Presented::shared(outside),
            way: RigidXform::by_mm(middle.map(|mm| -mm)),
        }],
        ..view_in_area(room, Vec::new())
    })
}

/// What the game of a player in an area has of the world, for checks. `area` is the snapshot of the
/// area, and `ports` are the crafts at its ports.
#[cfg(feature = "probes")]
pub fn view_in_area(area: Arc<Snapshot>, ports: Vec<sim::CraftAtPort>) -> OwnView {
    OwnView {
        presented: Presented::shared(area),
        fresh: Vec::new(),
        correction: [0.0; 3],
        followed: None,
        contacts: None,
        place: None,
        has_flights: false,
        ports: ports.into(),
        others: Vec::new(),
        moved: None,
        walkers: None,
    }
}

/// The number of the dock port of `ship` that the craft `other` is at. Each of the two can be
/// the one that the other one holds.
fn port_between(
    (ship, around): (SimId, &CraftState),
    (id, other): (SimId, &CraftState),
) -> Option<u8> {
    let own_port =
        |craft: &CraftState, by: SimId| craft.attached.filter(|on| on.parent == by)?.slot.port();
    match other.body?.contact {
        Contact::Docked(by, port) if by == ship => own_port(other, ship).map(|_| port),
        _ => own_port(around, id),
    }
}

/// The flight of the ship around the player's character.
pub(crate) struct Flight {
    pub ship: SimId,
    /// The ship as in [`around`].
    pub state: CraftState,
    /// The cell in which the ship is.
    pub cell: CellId,
    /// How fast the ship is, in metres per second along the axes of its inside.
    pub vel: Vec3,
}

/// How the ship around `level` flies. There is none when `level` is no inside of a ship.
pub(crate) fn flight(own: &OwnView, level: &Level) -> Option<Flight> {
    let (picture, ship) = own_ship(own, level)?;
    let craft = craft_at(&picture.shown, level.vehicles(), ship)?;
    let (_, state) = around(own, level)?;
    Some(Flight {
        ship,
        state,
        cell: picture.cell,
        vel: quat(picture.way.rotation()) * craft.vel,
    })
}

fn own_craft(snapshot: &Snapshot, id: SimId) -> Option<&CraftState> {
    let at = (snapshot.crafts).binary_search_by_key(&id, |(id, _)| *id);
    Some(&snapshot.crafts[at.ok()?].1)
}

/// Those who sit in the ship around the room, as they are in the room. The ship is `ship` in the
/// snapshot `outside`.
fn crew(outside: &Snapshot, ship: SimId, catalog: &VehicleCatalog) -> Vec<EntityState> {
    let seated = || {
        let craft = own_craft(outside, ship)?;
        let body = craft.body?;
        let seats = &catalog.vehicle(body.class)?.seats;
        let taken = craft.seats.as_ref()?.0.iter();
        let people = seats.iter().zip(taken).filter_map(|(seat, taken)| {
            let mut state = *outside.get(taken.occupant?)?;
            state.rebase(RigidXform {
                from: body.body.rot.inverse(),
                ..RigidXform::IDENTITY
            });
            let way = |axis: usize| f64::from(seat.record.at[axis] - state.position[axis]);
            state.rebase(RigidXform::by_mm(std::array::from_fn(|axis| {
                (way(axis) * 1_000.0).round() as i64
            })));
            // The room does not move, although the ship around it does.
            state.velocity = [0.0; 3];
            if let Some(player) = &mut state.player {
                player.velocity = [0.0; 3];
            }
            Some(state)
        });
        Some(people.collect())
    };
    seated().unwrap_or_else(Vec::new)
}

/// The people in the room of the ship around the camera, as they stand in this ship.
#[derive(Clone, Debug, Default)]
pub struct Walkers {
    /// Each of them with the origin of the character, in metres from the middle of the ship and
    /// along its axes. It is the place at the moment that is drawn.
    pub at: BTreeMap<SimId, Vec3>,
}

/// Whether `entity` is somebody who can walk about.
fn is_person(entity: &EntityState) -> bool {
    match entity.kind {
        Kind::Avatar(_) | Kind::Wanderer => true,
        Kind::Object(kind, _) => kind == ObjectKind::Creature,
        Kind::Missile | Kind::Craft => false,
    }
}

/// The room inside of `ship`, which flies in the cell that `shown` is of. There is none while the
/// client does not have the room.
fn room_in<'a, 'l>(
    own: &'a OwnView,
    (shown, catalog, ship): (&Presented, &VehicleCatalog, SimId),
    level_of: impl Fn(CellId) -> Option<&'l Level>,
) -> Option<(&'l Level, &'a CellPicture)> {
    let ship = craft_at(shown, catalog, ship)?;
    let near = own.others.iter().filter_map(|picture| {
        let level = level_of(picture.cell).filter(|room| room.ship_around() == Some(ship.class))?;
        let away = moved(picture.way, DVec3::ZERO)?.distance(ship.exact);
        (away <= SAME_PLACE_M).then_some((away, (level, picture)))
    });
    let nearest = near.min_by(|a, b| a.0.total_cmp(&b.0));
    nearest.map(|(_, room)| room)
}

/// Where `people` are, whom the last snapshot of `picture` has. It is of the room inside of a ship.
fn walkers(picture: &CellPicture, people: &[EntityState]) -> Walkers {
    let shown = &picture.shown;
    let at = people.iter().map(|who| {
        let to = Vec3::from_array(who.position);
        let from = (shown.previous().get(who.id)).map_or(to, |was| Vec3::from_array(was.position));
        (who.id, from.lerp(to, shown.alpha()))
    });
    Walkers { at: at.collect() }
}

/// `people` of the room inside of `ship`, for the snapshot `outside` of the cell in which it flies.
/// They are beside the middle of the ship. Their directions are still those of the room, because a
/// body is posed upright and turned with the ship when it is drawn.
fn beside(outside: &Snapshot, ship: SimId, people: &[EntityState]) -> Vec<EntityState> {
    let body = own_craft(outside, ship).and_then(|craft| craft.body);
    let Some(body) = body else {
        return Vec::new();
    };
    let way = RigidXform::by_mm(body.body.pos.to_mm());
    let mut people = people.to_vec();
    for who in &mut people {
        who.rebase(way);
    }
    people
}

/// Those who are guests in the snapshots of `level`. These are the people who sit in the ship
/// around this room, or those who walk about in the room of the ship around the camera.
pub fn guests(own: &OwnView, level: &Level) -> Vec<SimId> {
    if let Some(walkers) = &own.walkers {
        return walkers.at.keys().copied().collect();
    }
    let seated = || {
        let (picture, ship) = own_ship(own, level)?;
        let seats = own_craft(picture.shown.current(), ship)?.seats.as_ref()?;
        Some(seats.0.iter().filter_map(|seat| seat.occupant).collect())
    };
    seated().unwrap_or_else(Vec::new)
}

/// What the player's character `me` can choose as a target in `snapshot`. Nobody can choose the
/// [`guests`] of a room.
pub(crate) fn targets(
    (level, snapshot): (&Level, &Snapshot),
    me: SimId,
    own: Option<&OwnView>,
) -> Vec<sim::target::Candidate> {
    let mut all = sim::target::candidates(level, snapshot, Some(me));
    let guests = own.map_or_else(Vec::new, |own| guests(own, level));
    if !guests.is_empty() {
        all.retain(|candidate| {
            let who = sim::target::entity(snapshot, candidate.index);
            who.is_none_or(|who| !guests.contains(&who.id))
        });
    }
    all
}

/// The snapshots of the room with the people in the seats of the ship, or those of the cell around
/// the ship with the people in its room.
#[derive(Resource, Default)]
pub struct Crew {
    /// The last snapshots of the room, and what they became. A snapshot is a copy with guests,
    /// which takes time, so each is made once.
    made: Vec<(Arc<Snapshot>, Arc<Snapshot>)>,
    /// The ship around the camera, when the guests are the people in its room.
    ship: Option<SimId>,
}

/// How many snapshots [`Crew`] keeps. More of them than this do not come in one frame, unless the
/// game stood still for a while.
const KEPT: usize = 32;

impl Crew {
    /// Puts the people in the seats of the ship into the snapshots that are drawn, when `level` is
    /// a room. While the camera is at the eyes of somebody in the ship `cockpit`, the people in the
    /// room of this ship are put into them, and the result says where they are. `level_of` finds
    /// the level of another cell.
    pub fn seat<'l>(
        &mut self,
        presented: &mut PresentedSnapshot,
        (own, cockpit): (&OwnView, Option<SimId>),
        level: &Level,
        level_of: impl Fn(CellId) -> Option<&'l Level>,
    ) -> Option<Walkers> {
        let outside = own_ship(own, level).and_then(|(picture, ship)| {
            let people = crew(picture.shown.current(), ship, level.vehicles());
            Some((level_of(picture.cell)?, picture, people))
        });
        let walk = |ship: SimId| {
            let around = (&presented.0, &**level.vehicles(), ship);
            let (room, picture) = room_in(own, around, &level_of)?;
            // Somebody who has just sat down can still be in the last snapshot of the room.
            let is_there = |who: &EntityState| presented.0.current().get(who.id).is_some();
            let people = picture.shown.current().entities.iter().copied();
            let people = people.filter(|who| is_person(who) && !is_there(who));
            Some((room, picture, people.collect()))
        };
        // Whoever is in the room sees no other room of the ship.
        let ship = cockpit.filter(|_| outside.is_none());
        let found = outside.or_else(|| walk(ship?));
        let found = found.filter(|(.., people): &(_, _, Vec<EntityState>)| !people.is_empty());
        let Some((their_level, picture, people)) = found else {
            self.made.clear();
            return None;
        };
        if self.ship != ship {
            self.made.clear();
            self.ship = ship;
        }
        let from = (their_level, picture.shown.current());
        let mut with_crew = |own: &Arc<Snapshot>| {
            let is_it = |(from, _): &&(Arc<Snapshot>, _)| Arc::ptr_eq(from, own);
            if let Some((_, made)) = self.made.iter().find(is_it) {
                return Arc::clone(made);
            }
            let made = match ship {
                Some(ship) => own.with_guests(level, from, beside(own, ship, &people)),
                None => own.with_guests(level, from, people.iter().copied()),
            };
            let made = Arc::new(made);
            if self.made.len() >= KEPT {
                self.made.remove(0);
            }
            self.made.push((Arc::clone(own), Arc::clone(&made)));
            made
        };
        let shown = &presented.0;
        let [from, to] = [shown.previous_shared(), shown.current_shared()].map(&mut with_crew);
        presented.0 = Presented::between(from, to, shown.alpha());
        for fresh in &mut presented.1 {
            *fresh = with_crew(fresh);
        }
        ship.map(|_| walkers(picture, &people))
    }
}

/// The middle of a character is so far above the feet, in metres.
const MIDDLE_M: f32 = 1.0;

/// Adds what is outside of the ship, and the crafts and the shots in the cells behind the
/// doorways, to those that are drawn.
///
/// The camera follows the character through a doorway, and is still in the cell before for a
/// moment. The ships that are drawn are those around the cell of the camera, and the ship that is
/// left out is the one that the camera is in. So the hulls stay as they are when the character steps
/// through, and they change when the camera follows.
pub(crate) fn look_out(
    (own, swap): (Res<OwnView>, Res<SceneSwap>),
    joined: Option<Res<Joined>>,
    behind: Option<Res<WallsBehind>>,
    (character, origin): (Option<Res<ControlledAt>>, Option<Res<RenderOrigin>>),
    cameras: Query<&Transform, SceneCamera>,
    mut crafts: ResMut<DrawnCrafts>,
    mut shots: ResMut<DrawnShots>,
) {
    let camera_in = || {
        let feet = character.as_ref()?.0?;
        let camera = to_game_world(cameras.iter().next()?.translation, origin.as_deref());
        (behind.as_ref()?).around(feet + Vec3::Z * MIDDLE_M, camera)
    };
    let camera_in = camera_in();
    let in_space = |cell| {
        let cells = joined.as_ref().map(|joined| &joined.cells);
        cells.and_then(|cells| cells.is_open_space(cell)) == Some(true)
    };
    let cells = (&swap.level, behind.as_deref());
    let to = (&mut *crafts, &mut *shots);
    add_others(&own, cells, camera_in, in_space, to);
}

/// Adds the crafts and the shots of the other cells to those that are drawn. The player is in the
/// cell with the level `shown`, and `behind` are the cells behind its doorways. The camera is in
/// the cell `camera_in` of these, when it is not in the shown one. `in_space` says whether a cell
/// is open space.
fn add_others(
    own: &OwnView,
    (shown, behind): (&Level, Option<&WallsBehind>),
    camera_in: Option<&BehindDoorway>,
    in_space: impl Fn(CellId) -> bool,
    mut to: (&mut DrawnCrafts, &mut DrawnShots),
) {
    let (level, around) = match camera_in {
        Some(behind) => {
            let level = behind.walls().0;
            (level, ship_around(own, level, behind.doorway().way))
        }
        None => (shown, own_ship(own, shown)),
    };
    let without = around.map(|(_, ship)| ship);
    // An area of the game has no shutters. What stands beside the ship on the ground is not
    // where the windows of the area are.
    let outside =
        around.filter(|(outside, _)| sim::is_inside(level.name()) || in_space(outside.cell));
    if let Some((outside, _)) = outside {
        add_crafts(&outside.shown, (level, outside.way), without, &mut to);
    }
    let mut added = Vec::from_iter(outside.map(|(outside, _)| outside.cell));
    for behind in behind.into_iter().flat_map(WallsBehind::iter) {
        let doorway = behind.doorway();
        let picture = own.others.iter().find(|own| own.cell == doorway.cell);
        if let Some(picture) = picture.filter(|_| !added.contains(&doorway.cell)) {
            let there = (behind.walls().0, doorway.way);
            add_crafts(&picture.shown, there, without, &mut to);
            added.push(doorway.cell);
        }
    }
    // A character who has left a landed ship is in the cell in which the ship stands.
    if let Some(ship) = without.filter(|_| camera_in.is_some()) {
        to.0.0.remove(&ship);
    }
}

/// Adds the crafts and the shots of another cell to those that are drawn. `shown` has the
/// snapshots of that cell, `level` is its level, and `way` leads from its places to those of the
/// shown cell. The ship `without` is left out, because the player is in its room.
fn add_crafts(
    shown: &Presented,
    (level, way): (&Level, RigidXform),
    without: Option<SimId>,
    (crafts, shots): &mut (&mut DrawnCrafts, &mut DrawnShots),
) {
    let history = [
        Arc::clone(shown.previous_shared()),
        Arc::clone(shown.current_shared()),
    ];
    let [from, to] = [shown.previous(), shown.current()].map(|shown| shown.time_ms as f64);
    let ms = from + (to - from) * f64::from(shown.alpha());
    let mut seen = vehicle_use::drawn(level.vehicles(), (&history, ms), None, None);
    let missiles = vehicle_shots::missiles((&history, ms), &mut seen);
    let flying = {
        let scene = vehicle_shots::Scene {
            level,
            crafts: &seen,
        };
        vehicle_shots::drawn_shots((&history, ms), (None, &mut OwnShots::default()), &scene)
    };
    if let Some(ship) = without {
        seen.remove(&ship);
    }
    let turn = quat(way.rotation());
    crafts.0.extend(seen.into_iter().filter_map(|(id, craft)| {
        let exact = moved(way, craft.exact)?;
        let craft = DrawnCraft {
            at: exact.as_vec3(),
            exact,
            rot: turn * craft.rot,
            vel: turn * craft.vel,
            ..craft
        };
        Some((id, craft))
    }));
    let all = flying.into_iter().chain(missiles);
    shots.0.extend(all.filter_map(|(key, shot)| {
        let exact = moved(way, shot.exact)?;
        let shot = DrawnShot {
            at: exact.as_vec3(),
            exact,
            vel: turn * shot.vel,
            ..shot
        };
        Some((key, shot))
    }));
}

/// Whether `at` (metres) is in one of the rooms of the ship that `level` is the inside of. None
/// when `level` is no such room.
pub(crate) fn is_in_rooms(level: &Level, at: Vec3) -> Option<bool> {
    let vehicle = level.vehicles().vehicle(level.ship_around()?)?;
    let inside = vehicle.inside.as_ref()?;
    let holds = |from: [f32; 3], to: [f32; 3]| {
        let margin = Vec3::splat(AT_WALL_M);
        at.cmpge(Vec3::from(from) - margin).all() && at.cmple(Vec3::from(to) + margin).all()
    };
    if !inside.air.is_empty() {
        return Some(inside.air.iter().any(|air| holds(air.from, air.to)));
    }
    // A record with only single boxes does not say where the rooms are.
    let walls = inside.walls.iter().map(|wall| (wall.from, wall.to));
    let around = walls.reduce(|(low, high), (from, to)| {
        let least = std::array::from_fn(|axis| low[axis].min(from[axis]));
        (least, std::array::from_fn(|axis| high[axis].max(to[axis])))
    });
    Some(around.is_some_and(|(low, high)| holds(low, high)))
}

/// Whether the ship with the room `level` is in open space. `way` leads from the places of the room
/// to those of the shown cell, which has the level `shown`. `in_space` says it of a cell that the
/// client has. None while the client does not have the cell around the ship.
fn is_in_space(
    (own, shown): (&OwnView, &Level),
    (level, way): (&Level, RigidXform),
    in_space: impl Fn(CellId) -> Option<bool>,
) -> Option<bool> {
    if let Some((around, _)) = ship_around(own, level, way) {
        return in_space(around.cell);
    }
    if sim::is_inside(shown.name()) {
        return None;
    }
    // The ship is in the shown cell, or it is at a port that leads there. Only a station in space
    // has such a port.
    let place = PlaceOfShip::of(level, way)?;
    let stands_here = place.nearest((&own.presented, RigidXform::IDENTITY));
    Some(shown.is_open_space() || stands_here.is_none())
}

/// Closes the shutters of each ship that is not in open space, and opens them there. It does so for
/// the room that is shown and for those behind its doorways. While the client does not have the cell
/// around a ship, its shutters stay as they are.
fn close_windows(
    (own, swap): (Res<OwnView>, Res<SceneSwap>),
    (joined, doorways): (Option<Res<Joined>>, Option<Res<SeenDoorways>>),
    scenes: Option<Res<ActiveScenes>>,
    mut shutters: Query<(&CellMember, &mut Visibility), With<Shutters>>,
) {
    let Some(scenes) = scenes.filter(|_| !shutters.is_empty()) else {
        return;
    };
    let cells = joined.as_ref().map(|joined| &joined.cells);
    let behind = doorways.iter().flat_map(|doorways| &doorways.0);
    let behind = behind.filter_map(|doorway| {
        let level = cells?.level(doorway.cell)?;
        Some((scenes.hidden_of(doorway.cell)?, level, doorway.way))
    });
    let shown = scenes.primary_cell();
    let shown = shown.map(|shown| (shown, &swap.level, RigidXform::IDENTITY));
    for (room, level, way) in shown.into_iter().chain(behind) {
        if !sim::is_inside(level.name()) {
            continue;
        }
        let in_space = |cell| cells?.is_open_space(cell);
        let is_open = is_in_space((&own, &swap.level), (level, way), in_space);
        let visibility = match is_open {
            Some(true) => Visibility::Hidden,
            Some(false) => Visibility::Inherited,
            None => continue,
        };
        for (member, mut shown) in &mut shutters {
            if member.0 == room {
                shown.set_if_neq(visibility);
            }
        }
    }
}

/// Lets the star shine into the room that is drawn, unless its shutters are closed.
fn let_in(
    (swap, origin): (Res<SceneSwap>, Option<Res<RenderOrigin>>),
    scenes: Option<Res<ActiveScenes>>,
    shutters: Query<(&CellMember, &Visibility), With<Shutters>>,
    mut sunlit: ResMut<SunlitRooms>,
) {
    let level = &swap.level;
    let Some(ship) = level.ship_around() else {
        return;
    };
    let shown = scenes.and_then(|scenes| scenes.primary_cell());
    let mut own = (shutters.iter()).filter(|(member, _)| Some(member.0) == shown);
    let is_dark = own.any(|(_, visibility)| *visibility != Visibility::Hidden);
    let vehicle = level.vehicles().vehicle(ship).filter(|_| !is_dark);
    let Some(inside) = vehicle.and_then(|vehicle| vehicle.inside.clone()) else {
        return;
    };
    let middle = to_bevy_exact(DVec3::ZERO, origin.as_deref());
    let room = Affine3A::from_rotation_translation(game_to_bevy(), middle);
    sunlit.0 = Some(Rooms {
        ship,
        inside,
        from_world: room.inverse(),
    });
}

pub struct ShipInsidePlugin;

impl Plugin for ShipInsidePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            PostUpdate,
            (
                look_out
                    .in_set(CraftViews)
                    .in_set(crate::play_view::Drawn)
                    .after(crate::play_view::draw),
                close_windows
                    .in_set(CraftViews)
                    .before(bevy::camera::visibility::VisibilitySystems::VisibilityPropagate),
            )
                .run_if(resource_exists::<OwnView>)
                .run_if(resource_exists::<SceneSwap>),
        )
        .init_resource::<SunlitRooms>()
        .add_systems(
            PostUpdate,
            let_in
                .in_set(CraftViews)
                .after(close_windows)
                .before(SunShines)
                .run_if(resource_exists::<SceneSwap>),
        );
    }
}

#[cfg(feature = "probes")]
#[path = "ship_inside_probes.rs"]
pub mod probes;
