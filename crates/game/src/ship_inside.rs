//! The room inside of a ship as a joined player's game draws it.
//!
//! The record of a ship describes its room with boxes (`InsideRecord`). The scene of such a
//! cell has these boxes, the glass of the windows, and the sky of the cell in which the ship
//! flies. The host tells the place of that cell, and the client has its snapshots and the way
//! from there to the room at the moment that is drawn (`CellPicture`).
//!
//! In each frame the sky and the light of the star are turned as the ship turns
//! ([`turn_sky`]). The other ships, their missiles and their shots are drawn where they are
//! seen from the room ([`look_out`]). The own ship is left out, because the room is drawn in
//! its place.
//!
//! The character finds the seats and the damaged parts of the ship from the room. Their
//! places count from the middle of the ship, which is the middle of the room ([`around`]).

use std::collections::BTreeMap;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::sync::{Arc, Mutex, PoisonError};

use asset_odyssey::model::{MeshIr, ModelIr};
use asset_odyssey::texture::TextureIr;
use bevy::math::DVec3;
use bevy::prelude::*;
use collision::Brush;
use level_data::area::Sun;
use net::session::client::CellPicture;
use sim::craft::CraftState;
use sim::{CraftPos, DetQuat, InGalaxy, InternId, Level, RigidXform, SimId, Snapshot};
use space_api::UniverseCatalog;
use vehicle_api::VehicleCatalog;
use vehicle_api::records::{InsideRecord, RoomBox};

use crate::active_scenes::{ActiveScenes, RenderCell};
use crate::course;
use crate::scene::{SceneLights, SceneModel, game_to_bevy};
use crate::sim_host::{OwnView, SceneSwap};
use crate::space_view;
use crate::vehicle_shots::{self, DrawnShot, DrawnShots, OwnShots};
use crate::vehicle_use::{self, DrawnCraft, DrawnCrafts};
use crate::viewer::LoadedScene;

/// The light in a room without windows.
const LAMPS: [f32; 3] = [0.62, 0.62, 0.66];

/// The colour of a wall that has none in the record.
const WALL: [f32; 3] = [0.82, 0.84, 0.9];

/// The colour of a window that has none in the record.
const GLASS: [f32; 3] = [0.55, 0.7, 0.8];

/// How much of what is behind it a window hides.
const GLASS_HIDES: f32 = 0.08;

/// The own ship is at most so far from the middle of its room, in metres. It is not exactly
/// there while the client moves the ship and the room on between two snapshots.
const SAME_PLACE_M: f64 = 3.0;

/// The light of the star is turned when the ship has turned by more than this, in radians.
const TURNED: f32 = 0.002;

/// The scene of the room inside of the ship with the record `ship`. `level` is the level of
/// the room, and `at` is the place of the cell in which the ship flies.
pub fn scene(name: &str, level: &Level, ship: InternId, at: Option<&InGalaxy>) -> LoadedScene {
    let mut scene = space_view::scene(name, level.universe(), at);
    let vehicle = level.vehicles().vehicle(ship);
    if let (Some(inside), Some(mut room)) = (
        vehicle.and_then(|vehicle| vehicle.record.inside.as_ref()),
        scene.models.first().cloned(),
    ) {
        room.ir = model(inside);
        // It has no lightmap, and a static model without one stays black.
        room.is_static = false;
        scene.models.push(room);
        scene.textures.extend(course::check_textures());
    }
    scene.ambient = LAMPS;
    scene
}

/// The walls and the windows of a room.
fn model(inside: &InsideRecord) -> ModelIr {
    let mut meshes: BTreeMap<([u32; 3], bool, usize), MeshIr> = BTreeMap::new();
    let textures = course::check_textures();
    let walls = inside.walls.iter().map(|wall| (wall, false));
    let windows = inside.windows.iter().map(|window| (window, true));
    for (RoomBox { from, to, color }, is_glass) in walls.chain(windows) {
        let color = color.unwrap_or(if is_glass { GLASS } else { WALL });
        let brush = Brush::cuboid(*from, *to);
        for nth in 0..brush.planes.len() {
            let (which, axes) = course::facing(&brush, nth);
            let key = (color.map(f32::to_bits), is_glass, which);
            let mesh = meshes.entry(key).or_insert_with(|| MeshIr {
                ambient: color,
                diffuse: color,
                alpha: if is_glass { GLASS_HIDES } else { 1.0 },
                shadow: !is_glass,
                ..course::mesh(&textures[which].0)
            });
            course::add_face(mesh, &brush, nth, axes);
        }
    }
    course::model_of("ship_inside", meshes.into_values().collect())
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

/// The cell in which the ship around the room `level` is, and the ship. There is none when
/// `level` is no such room, or when the client does not have that cell.
fn own_ship<'a>(own: &'a OwnView, level: &Level) -> Option<(&'a CellPicture, SimId)> {
    let class = level.ship_around()?;
    let catalog = level.vehicles();
    let is_it = |craft: &CraftState| craft.body.is_some_and(|body| body.class == class);
    let near = own.others.iter().flat_map(|picture| {
        let crafts = picture.shown.current().crafts.iter();
        crafts
            .filter(|(_, craft)| is_it(craft))
            .filter_map(move |(id, _)| {
                let at = craft_at(picture, catalog, *id)?.exact;
                let away = moved(picture.way, at)?.length();
                (away <= SAME_PLACE_M).then_some((away, picture, *id))
            })
    });
    let (_, picture, ship) = near.min_by(|a, b| a.0.total_cmp(&b.0))?;
    Some((picture, ship))
}

/// The ship around the room `level`, as somebody in the room sees it: its middle is the middle
/// of the room, and it does not turn. There is none when `level` is no such room.
pub fn around(own: &OwnView, level: &Level) -> Option<(SimId, CraftState)> {
    let (picture, ship) = own_ship(own, level)?;
    let mut craft = own_craft(picture.shown.current(), ship)?.clone();
    let body = &mut craft.body.as_mut()?.body;
    (body.pos, body.rot) = (CraftPos::default(), DetQuat::IDENTITY);
    Some((ship, craft))
}

fn own_craft(snapshot: &Snapshot, id: SimId) -> Option<&CraftState> {
    let at = (snapshot.crafts).binary_search_by_key(&id, |(id, _)| *id);
    Some(&snapshot.crafts[at.ok()?].1)
}

/// Adds what is outside of the ship to the crafts and the shots that are drawn.
pub(crate) fn look_out(
    (own, swap): (Res<OwnView>, Res<SceneSwap>),
    mut crafts: ResMut<DrawnCrafts>,
    mut shots: ResMut<DrawnShots>,
) {
    let level = &swap.level;
    let Some((outside, ship)) = own_ship(&own, level) else {
        return;
    };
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

/// A sky that is painted.
struct Painted {
    pictures: Vec<(String, TextureIr)>,
    sun: Option<Sun>,
}

/// The sky around the ship.
#[derive(Resource, Default)]
struct SkyOutside {
    /// The scene, and the place of its newest sky.
    of: Option<(RenderCell, InGalaxy)>,
    job: Option<Mutex<Receiver<Painted>>>,
    /// The light of the star along the axes of the cell in which the ship flies.
    sun: Option<Sun>,
    /// The turn of the light in the scene.
    turned: Option<Quat>,
    /// The sky's model.
    model: Option<Entity>,
}

impl SkyOutside {
    /// Begins to paint the sky at `at` for the scene `cell` with the name `name`.
    fn paint(
        &mut self,
        (cell, name): (RenderCell, &str),
        universe: &Arc<UniverseCatalog>,
        at: InGalaxy,
    ) {
        self.of = Some((cell, at));
        let (sender, painted) = channel();
        let (universe, name) = (Arc::clone(universe), name.to_string());
        let paint = move || {
            let sky = space_view::sky(&universe, Some(&at));
            let (sun, pictures) = (sky.sun(), sky.pictures(&name));
            // Nobody waits for it when the player left the room.
            let _ = sender.send(Painted { pictures, sun });
        };
        let thread = std::thread::Builder::new().name("sky".into());
        self.job = thread.spawn(paint).ok().map(|_| Mutex::new(painted));
    }

    /// The sky that the thread has painted.
    fn take(&mut self) -> Option<Painted> {
        let news = (self.job.as_mut()?.get_mut())
            .unwrap_or_else(PoisonError::into_inner)
            .try_recv();
        if !matches!(news, Err(TryRecvError::Empty)) {
            self.job = None;
        }
        news.ok()
    }
}

/// Paints the sky for the place of the ship, and turns it and the light of the star as the
/// ship turns.
fn turn_sky(
    mut outside: ResMut<SkyOutside>,
    (own, swap): (Res<OwnView>, Res<SceneSwap>),
    scenes: Res<ActiveScenes>,
    lights: Option<ResMut<SceneLights>>,
    models: Query<(Entity, &SceneModel)>,
    mut transforms: Query<&mut Transform, With<SceneModel>>,
    mut images: ResMut<Assets<Image>>,
) {
    let is_inside = swap.scene && sim::is_inside(swap.level.name());
    let Some(entry) = scenes.primary_entry().filter(|_| is_inside) else {
        if outside.of.is_some() {
            *outside = SkyOutside::default();
        }
        return;
    };
    if outside.of.is_some_and(|(of, _)| of != entry.cell) {
        *outside = SkyOutside::default();
    }
    if let Some(painted) = outside.take() {
        for (name, picture) in &painted.pictures {
            (entry.scene.images).replace_variants(name, picture, &mut images);
        }
        (outside.sun, outside.turned) = (painted.sun, None);
    }
    let mut placed = entry.scene.models.iter().enumerate();
    let sky = placed.find_map(|(index, placed)| {
        let name = placed.ir.name.strip_suffix(asset_ja::sky::SUFFIX)?;
        Some((index, name))
    });
    let Some((index, name)) = sky else { return };
    if outside.job.is_none()
        && let Some(place) = &own.place
        && outside.of.is_none_or(|(_, had)| had != place.told)
    {
        outside.paint((entry.cell, name), swap.level.universe(), place.told);
    }
    let Some((picture, _)) = own_ship(&own, &swap.level) else {
        return;
    };
    let turn = quat(picture.way.rotation());
    let is_sky = |of: &SceneModel| of.cell == entry.cell && of.index == index;
    if (outside.model).is_none_or(|model| !models.contains(model)) {
        let mut all = models.iter();
        outside.model = all.find_map(|(entity, of)| is_sky(of).then_some(entity));
    }
    if let Some(mut transform) = (outside.model).and_then(|model| transforms.get_mut(model).ok()) {
        transform.rotation = turn;
    }
    let is_still = |had: Quat| had.angle_between(turn) < TURNED;
    if let (Some(mut lights), Some(sun)) = (lights, &outside.sun)
        && !outside.turned.is_some_and(is_still)
    {
        let at = turn * Vec3::from_array(sun.at);
        shine(&mut lights, sun, at);
        outside.turned = Some(turn);
    }
}

/// The light of the scene's sun is that of `sun` and comes from `at` now.
fn shine(lights: &mut SceneLights, sun: &Sun, at: Vec3) {
    let is_sun = |light: &crate::lights::GpuLight| {
        light.kind.x == 0 && light.position_radius.w >= crate::shadows::SUN_RADIUS
    };
    if let Some(light) = lights.all.iter_mut().find(|light| is_sun(light)) {
        light.position_radius = (game_to_bevy() * at).extend(sun.radius);
        light.color_multiplier = Vec3::from_array(sun.colour).extend(sun.multiplier);
        // The shader's list is made again.
        lights.active = None;
    }
}

pub struct ShipInsidePlugin;

impl Plugin for ShipInsidePlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<SkyOutside>()
            .add_systems(
                PostUpdate,
                look_out
                    .in_set(crate::play_view::Drawn)
                    .after(crate::play_view::draw)
                    .run_if(resource_exists::<OwnView>)
                    .run_if(resource_exists::<SceneSwap>),
            )
            .add_systems(
                Update,
                turn_sky
                    .run_if(resource_exists::<OwnView>)
                    .run_if(resource_exists::<SceneSwap>)
                    .run_if(resource_exists::<ActiveScenes>),
            );
    }
}
