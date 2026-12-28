//! The room inside of a ship as a joined player's game draws it.
//!
//! The record of a ship describes its room with boxes (`InsideRecord`). The scene of such a
//! cell has these boxes, the glass of the windows, and the sky of the cell in which the ship
//! flies. The host tells the place of that cell, and the client has its snapshots and the way
//! from there to the room at the moment that is drawn (`CellPicture`).
//!
//! In each frame the sky and the light of the star are turned as the ship turns
//! (`space_view`). The other ships, their missiles and their shots are drawn where they are
//! seen from the room ([`look_out`]). The own ship is left out, because the room is drawn in
//! its place.
//!
//! A ship that has landed keeps its room. The game draws one area at a time, so the windows
//! cannot show the ground around the ship. They have shutters, which are closed there
//! ([`close_windows`]).
//!
//! The character finds the seats and the damaged parts of the ship from the room. Their
//! places count from the middle of the ship, which is the middle of the room ([`around`]).
//!
//! Whoever sits in a seat of the ship is in the cell of the ship and not in the room. The room
//! shows these people as guests in its snapshots ([`Crew::seat`]). They can only be looked at.

use std::collections::BTreeMap;
use std::sync::Arc;

use asset_odyssey::model::{MeshIr, ModelIr};
use asset_odyssey::texture::{Encoding, TextureFacts, TextureIr};
use bevy::math::DVec3;
use bevy::prelude::*;
use collision::Brush;
use net::session::client::CellPicture;
use sim::craft::CraftState;
use sim::{
    CellId, CraftPos, DetQuat, EntityState, InGalaxy, InternId, Level, Presented, Rebase,
    RigidXform, SimId, Snapshot,
};
use vehicle_api::VehicleCatalog;
use vehicle_api::records::{InsideRecord, RoomBox};

use crate::course;
use crate::net_join::Joined;
use crate::sim_host::{OwnView, PresentedSnapshot, SceneSwap};
use crate::space_view;
use crate::vehicle_shots::{self, DrawnShot, DrawnShots, OwnShots};
use crate::vehicle_use::{self, DrawnCraft, DrawnCrafts};
use crate::viewer::LoadedScene;

/// The light of the lamps in a room.
const LAMPS: [f32; 3] = [0.62, 0.62, 0.66];

/// The pictures of the walls, which show plates of 1 by 1 metres. The first one is for floors
/// and ceilings, and the others are for walls that face along the ship and to its sides. Each
/// has another shade of grey, so that the edges can be seen.
const PLATES: [(&str, u8); 3] = [
    ("kjk_ship_inside_top", 235),
    ("kjk_ship_inside_x", 196),
    ("kjk_ship_inside_y", 214),
];

/// The width and the height of such a picture in texels. It shows 2 by 2 plates.
const PLATES_SIDE: u32 = 128;

/// The colour of a wall that has none in the record.
const WALL: [f32; 3] = [0.82, 0.84, 0.9];

/// The colour of a window that has none in the record.
const GLASS: [f32; 3] = [0.55, 0.7, 0.8];

/// How much of what is behind it a window hides.
const GLASS_HIDES: f32 = 0.08;

/// The name of the model with the shutters of all windows.
const SHUTTERS: &str = "ship_inside_shutters";

/// The colour of the shutters.
const SHUTTER: [f32; 3] = [0.3, 0.32, 0.36];

/// A shutter goes this far around the glass on each side, in metres.
const SHUTTER_OVER_M: f32 = 0.02;

/// The own ship is at most so far from the middle of its room, in metres. It is not exactly
/// there while the client moves the ship and the room on between two snapshots.
const SAME_PLACE_M: f64 = 3.0;

/// The scene of the room inside of the ship with the record `ship`. `level` is the level of
/// the room, and `at` is the place of the cell in which the ship flies.
pub fn scene(name: &str, level: &Level, ship: InternId, at: Option<&InGalaxy>) -> LoadedScene {
    let mut scene = space_view::scene(name, level.universe(), at);
    let vehicle = level.vehicles().vehicle(ship);
    if let (Some(inside), Some(mut room)) = (
        vehicle.and_then(|vehicle| vehicle.record.inside.as_ref()),
        scene.models.first().cloned(),
    ) {
        // It has no lightmap, and a static model without one stays black.
        room.is_static = false;
        room.ir = shutters(inside);
        scene.models.push(room.clone());
        room.ir = model(inside);
        scene.models.push(room);
        scene.textures.extend(plates());
    }
    scene.ambient = LAMPS;
    scene
}

/// The pictures of [`PLATES`].
fn plates() -> impl Iterator<Item = (String, TextureIr)> {
    let shade = |grey: u8, x: u32, y: u32| {
        // How far the texel is from the nearest edge of its plate.
        let edge = |at: u32| {
            let at = at % (PLATES_SIDE / 2);
            at.min(PLATES_SIDE / 2 - 1 - at)
        };
        match edge(x).min(edge(y)) {
            0 => grey / 2,
            1 => grey - grey / 8,
            _ => grey,
        }
    };
    PLATES.into_iter().map(move |(name, grey)| {
        let texels = (0..PLATES_SIDE).flat_map(|y| (0..PLATES_SIDE).map(move |x| (x, y)));
        let texels = texels.flat_map(|(x, y)| {
            let grey = shade(grey, x, y);
            [grey, grey, grey.saturating_add(6), 255]
        });
        let picture = TextureIr {
            width: PLATES_SIDE,
            height: PLATES_SIDE,
            encoding: Encoding::Rgba8,
            mips: vec![texels.collect()],
            cube: false,
            frames: 1,
            facts: TextureFacts::default(),
            faces: Vec::new(),
            frame_mips: Vec::new(),
        };
        (name.to_string(), picture)
    })
}

/// The walls and the windows of a room.
fn model(inside: &InsideRecord) -> ModelIr {
    let walls = inside.walls.iter().map(|wall| (wall.clone(), false));
    let windows = inside.windows.iter().map(|window| (window.clone(), true));
    of_boxes("ship_inside", walls.chain(windows))
}

/// The room as it is drawn around the camera of somebody in a seat, with its pictures. The walls
/// have the light of the lamps in them, because the scene has only the light of open space.
pub fn cockpit(inside: &InsideRecord) -> (ModelIr, BTreeMap<String, TextureIr>) {
    let mut room = model(inside);
    for mesh in &mut room.meshes {
        let lamps = std::mem::replace(&mut mesh.ambient, [0.0; 3]);
        mesh.self_illum = std::array::from_fn(|part| lamps[part] * LAMPS[part]);
        mesh.shadow = false;
    }
    (room, plates().collect())
}

/// The shutters of the windows of a room.
fn shutters(inside: &InsideRecord) -> ModelIr {
    let around = |window: &RoomBox| RoomBox {
        from: window.from.map(|at| at - SHUTTER_OVER_M),
        to: window.to.map(|at| at + SHUTTER_OVER_M),
        color: Some(SHUTTER),
    };
    let shutters = inside.windows.iter().map(|window| (around(window), false));
    of_boxes(SHUTTERS, shutters)
}

/// Boxes as a model. With each box comes whether it is of glass.
fn of_boxes(name: &str, boxes: impl Iterator<Item = (RoomBox, bool)>) -> ModelIr {
    let mut meshes: BTreeMap<([u32; 3], bool, usize), MeshIr> = BTreeMap::new();
    for (RoomBox { from, to, color }, is_glass) in boxes {
        let color = color.unwrap_or(if is_glass { GLASS } else { WALL });
        let brush = Brush::cuboid(from, to);
        for nth in 0..brush.planes.len() {
            let (which, axes) = course::facing(&brush, nth);
            let key = (color.map(f32::to_bits), is_glass, which);
            let mesh = meshes.entry(key).or_insert_with(|| MeshIr {
                ambient: color,
                // Only the lamps light the room. The scene also has the light of the star, for
                // the ships outside, and nothing would keep that light from going through a wall.
                diffuse: [0.0; 3],
                alpha: if is_glass { GLASS_HIDES } else { 1.0 },
                shadow: !is_glass,
                ..course::mesh(PLATES[which].0)
            });
            course::add_face(mesh, &brush, nth, axes);
        }
    }
    course::model_of(name, meshes.into_values().collect())
}

/// How the entity `id` of `picture` is at the moment that is drawn, in the cell of the picture.
fn craft_at(picture: &CellPicture, catalog: &VehicleCatalog, id: SimId) -> Option<DrawnCraft> {
    let shown = &picture.shown;
    let moment = (shown.previous(), shown.current(), shown.alpha());
    vehicle_use::between(catalog, moment, id)
}

/// A place in metres after the way `way`.
fn moved(way: RigidXform, at: DVec3) -> Option<DVec3> {
    let there = way.apply_craft(CraftPos::from_metres(at.to_array())?)?;
    Some(DVec3::from_array(there.metres()))
}

fn quat(rot: DetQuat) -> Quat {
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
    if own.others.is_empty() {
        return None;
    }
    let classes = classes(level);
    let catalog = level.vehicles();
    let vehicle = catalog.vehicle(*classes.first()?)?;
    let middle = DVec3::from_array(vehicle.seen_inside().pos.metres());
    let is_it = |craft: &CraftState| craft.body.is_some_and(|body| classes.contains(&body.class));
    let near = own.others.iter().flat_map(|picture| {
        let crafts = picture.shown.current().crafts.iter();
        crafts
            .filter(|(_, craft)| is_it(craft))
            .filter_map(move |(id, _)| {
                let at = craft_at(picture, catalog, *id)?.exact;
                let away = moved(picture.way, at)?.distance(middle);
                (away <= SAME_PLACE_M).then_some((away, picture, *id))
            })
    });
    let (_, picture, ship) = near.min_by(|a, b| a.0.total_cmp(&b.0))?;
    Some((picture, ship))
}

/// The world around the ship that has the room `level`, and the turn from there to the room.
pub(crate) fn world_around<'a>(own: &'a OwnView, level: &Level) -> Option<(&'a Snapshot, Quat)> {
    let (picture, _) = own_ship(own, level)?;
    let turn = quat(picture.way.rotation());
    Some((picture.shown.current(), turn))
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

/// Those who sit in the ship around the room `level`. They are guests in the snapshots of the room.
pub fn guests(own: &OwnView, level: &Level) -> Vec<SimId> {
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

/// The snapshots of the room with the people in the seats of the ship.
#[derive(Default)]
pub struct Crew {
    /// The last snapshots of the room, and what they became. A snapshot is a copy with guests, which
    /// takes time, so each is made once.
    made: Vec<(Arc<Snapshot>, Arc<Snapshot>)>,
}

/// How many snapshots [`Crew`] keeps. More of them than this do not come in one frame, unless the
/// game stood still for a while.
const KEPT: usize = 32;

impl Crew {
    /// Puts the people in the seats of the ship into the snapshots that are drawn, when `level` is
    /// a room. `level_of` finds the level of another cell.
    pub fn seat<'l>(
        &mut self,
        presented: &mut PresentedSnapshot,
        own: &OwnView,
        level: &Level,
        level_of: impl Fn(CellId) -> Option<&'l Level>,
    ) {
        let outside = own_ship(own, level).and_then(|(picture, ship)| {
            let shown = picture.shown.current();
            let people = crew(shown, ship, level.vehicles());
            Some((level_of(picture.cell)?, shown, people)).filter(|(.., people)| !people.is_empty())
        });
        let Some((their_level, shown, people)) = outside else {
            self.made.clear();
            return;
        };
        let mut with_crew = |own: &Arc<Snapshot>| {
            let is_it = |(from, _): &&(Arc<Snapshot>, _)| Arc::ptr_eq(from, own);
            if let Some((_, made)) = self.made.iter().find(is_it) {
                return Arc::clone(made);
            }
            let made = own.with_guests(level, (their_level, shown), people.iter().copied());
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
    }
}

/// Adds what is outside of the ship to the crafts and the shots that are drawn.
pub(crate) fn look_out(
    (own, swap): (Res<OwnView>, Res<SceneSwap>),
    joined: Option<Res<Joined>>,
    mut crafts: ResMut<DrawnCrafts>,
    mut shots: ResMut<DrawnShots>,
) {
    let level = &swap.level;
    let Some((outside, ship)) = own_ship(&own, level) else {
        return;
    };
    // An area of the game has no shutters. What stands beside the ship on the ground is not
    // where the windows of the area are.
    let in_space = || joined.and_then(|joined| joined.cells.is_open_space(outside.cell));
    if !sim::is_inside(level.name()) && in_space() != Some(true) {
        return;
    }
    let (way, shown) = (outside.way, &outside.shown);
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
    seen.remove(&ship);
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

/// Closes the shutters of the windows while the ship is not in open space, and opens them there.
/// While the client does not have the cell around the ship, they stay as they are.
fn close_windows(
    (own, swap): (Res<OwnView>, Res<SceneSwap>),
    joined: Option<Res<Joined>>,
    mut models: Query<(&Name, &mut Visibility), Without<Camera>>,
) {
    let level = &swap.level;
    if !sim::is_inside(level.name()) {
        return;
    }
    let around = own_ship(&own, level).map(|(picture, _)| picture.cell);
    let is_space = around.and_then(|cell| joined?.cells.is_open_space(cell));
    let shown = match is_space {
        Some(true) => Visibility::Hidden,
        Some(false) => Visibility::Inherited,
        None => return,
    };
    let shutters = models
        .iter_mut()
        .filter(|(name, _)| name.as_str() == SHUTTERS);
    for (_, mut visibility) in shutters {
        visibility.set_if_neq(shown);
    }
}

pub struct ShipInsidePlugin;

impl Plugin for ShipInsidePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            PostUpdate,
            (
                look_out
                    .in_set(crate::play_view::Drawn)
                    .after(crate::play_view::draw),
                close_windows
                    .before(bevy::camera::visibility::VisibilitySystems::VisibilityPropagate),
            )
                .run_if(resource_exists::<OwnView>)
                .run_if(resource_exists::<SceneSwap>),
        );
    }
}
