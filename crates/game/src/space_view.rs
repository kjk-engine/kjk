//! Open space as a joined player's game draws it.
//!
//! A cell of open space has no files. Its scene is a sky (`space_sky`) with the light of the
//! star, and the ships in it are drawn as in every other level. The host tells the game where
//! the cell is in the galaxy (`net::session::places`), and the sky is painted for that place.
//!
//! The scene is made before the player comes into the cell. The stars of the galaxy are on a box
//! around the camera. The suns, the planets, the moons and the belts are drawn by the crate
//! `game_space` (`space_bodies`). They move a little in every frame, so the sky changes smoothly
//! while a ship flies fast through a star system. When the ship comes into another star system, a
//! thread beside the game paints the box of the stars again. The new pictures take the place of the
//! old ones in the scene, so nothing is spawned again.
//!
//! The room inside of a ship has such a sky too (`ship_inside`). It is that of the cell in which
//! the ship flies, and it is turned against the turn of the ship in every frame.

use std::collections::BTreeMap;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::sync::{Arc, Mutex, PoisonError};

use asset_odyssey::texture::TextureIr;
use bevy::math::{DQuat, Quat, Vec3};
use bevy::prelude::*;
use level_data::area::Sun;
use sim::travel::{Jump, Travel};
use sim::{InGalaxy, InternId, Level, SimId, Snapshot};
use space_api::{Spot, UniverseCatalog};

use crate::active_scenes::{ActiveScenes, RenderCell};
use crate::scene::{SceneLights, game_to_bevy};
use crate::ship_inside;
use crate::sim_host::{OwnView, SceneSwap};
use crate::space_bodies::{self, Bodies, FarCrafts, SkyBodies, SpaceSky};
use crate::space_sky::{self, Sky};
use crate::viewer::LoadedScene;

/// Half the size of the sky's box, in metres. Everything in a cell is nearer.
pub const SKY_HALF: f32 = 200_000.0;

/// How far the camera sees, in metres.
pub const FAR: f32 = 20_000.0;

/// The light on a side that the star does not reach.
pub const SHADE: [f32; 3] = [0.24, 0.25, 0.29];

/// The sun of a place without a star. It has no light, and it keeps its place in the scene's
/// lights until a star is there.
const NO_SUN: Sun = Sun {
    at: [0.0, 0.0, 1.0e7],
    colour: [1.0; 3],
    multiplier: 0.0,
    radius: 1.0e9,
};

/// The cosine of the angle by which the light of the star turns before the scene is lit again.
const SAME_LIGHT: f32 = 0.999_99;

/// The sky that a viewer sees whose cell is at `at`. Nothing is known of a cell without a place,
/// and between the stars there is nothing near. Then only the stars of the galaxy are seen.
pub fn sky(universe: &UniverseCatalog, at: Option<&InGalaxy>) -> Sky {
    let near = at.and_then(|at| match at.spot? {
        Spot::In { system, at_mm } => Sky::at(universe, system, at_mm, at.galaxy_ms),
        Spot::Between(_) => None,
    });
    let sky = near.unwrap_or_else(Sky::between_the_stars);
    sky.leaning(at.map_or(Quat::IDENTITY, lean))
}

/// How the sky is turned for a viewer in the cell at `at`.
pub fn lean(at: &InGalaxy) -> Quat {
    let [x, y, z, w] = at.rot.inverse().unit();
    DQuat::from_xyzw(x, y, z, w).as_quat()
}

/// The sky at `at` without the bodies of the star system.
pub(crate) fn stars(universe: &UniverseCatalog, at: Option<&InGalaxy>) -> Sky {
    let near = at.and_then(|at| match at.spot? {
        Spot::In { system, .. } => Sky::stars_of(universe, system),
        Spot::Between(_) => None,
    });
    let stars = near.unwrap_or_else(Sky::between_the_stars);
    stars.leaning(at.map_or(Quat::IDENTITY, lean))
}

/// The scene of a cell of open space with the name `name`.
pub fn scene(name: &str, universe: &UniverseCatalog, at: Option<&InGalaxy>) -> LoadedScene {
    let sun = sky(universe, at).sun().unwrap_or(NO_SUN);
    let (box_model, pictures) = stars(universe, at).model(name, SKY_HALF);
    let textures: BTreeMap<String, TextureIr> = pictures.into_iter().collect();
    let mut scene = crate::viewer_ja::level_scene(
        name.into(),
        box_model,
        None,
        Vec::new(),
        textures,
        None,
        Vec::new(),
    );
    (scene.lit, scene.sun, scene.ambient) = (true, Some(sun), SHADE);
    scene.sky_at = at.copied();
    let look = format!("view_far = {FAR:.1}\n");
    scene.look = crate::look_file::Look::parse(&look).ok().map(Into::into);
    scene
}

/// From where the player sees the sky. The host tells no place for the cell of a ship that is on
/// its way. While such a ship flies fast through a star system, the snapshot says where it is. On
/// the way down to an area the view works it out (`landing_view`).
fn viewpoint(
    told: &InGalaxy,
    now_ms: u64,
    snapshot: &Snapshot,
    universe: &UniverseCatalog,
) -> InGalaxy {
    if told.spot.is_none()
        && let Some(way) = crate::landing_view::way(snapshot, universe)
        && let Some(at) = way.place(universe, now_ms, told)
    {
        return at;
    }
    let cruise = || {
        (snapshot.crafts.iter()).find_map(|(_, craft)| match craft.travel {
            Some(Travel::Cruise(cruise)) => Some(cruise),
            _ => None,
        })
    };
    match told.spot.is_none().then(cruise).flatten() {
        Some(cruise) => InGalaxy {
            spot: Some(Spot::In {
                system: cruise.system,
                at_mm: cruise.at_mm,
            }),
            galaxy_ms: now_ms,
            ..*told
        },
        None => *told,
    }
}

/// The world around the player in the level `level`, and the turn from there to what the player
/// sees. There is none when `level` has no space around it, or when the client does not have the
/// cell around a ship.
pub(crate) fn world_around<'a>(own: &'a OwnView, level: &Level) -> Option<(&'a Snapshot, Quat)> {
    if level.is_open_space() {
        return Some((own.presented.current(), Quat::IDENTITY));
    }
    ship_inside::world_around(own, level)
}

/// A ship that jumps.
pub struct Jumping {
    pub ship: SimId,
    /// The record of the ship.
    pub class: InternId,
    pub jump: Jump,
    pub now_ms: u64,
    /// Whether the player sees the room inside of the ship.
    pub is_inside: bool,
}

/// The ship in the level `level`, or around it, while it jumps. The cell of such a ship has no
/// other ship that does something else.
pub fn jumping(own: &OwnView, level: &Level) -> Option<Jumping> {
    let (snapshot, _) = world_around(own, level)?;
    snapshot.crafts.iter().find_map(|(id, craft)| {
        let Some(Travel::Jump(jump)) = craft.travel else {
            return None;
        };
        Some(Jumping {
            ship: *id,
            class: craft.body?.class,
            jump,
            now_ms: snapshot.time_ms,
            is_inside: !level.is_open_space(),
        })
    })
}

/// Whether the sky changes at once between two places, as after a jump.
fn is_elsewhere(one: &InGalaxy, other: &InGalaxy) -> bool {
    let system = |at: &InGalaxy| match at.spot {
        Some(Spot::In { system, .. }) => Some(system),
        Some(Spot::Between(_)) | None => None,
    };
    system(one) != system(other) || one.rot != other.rot
}

/// The sides of the box of the stars, as a thread has painted them.
type Painted = Vec<(String, TextureIr)>;

/// Paints the sky of the cell that is shown.
#[derive(Resource, Default)]
struct Painter {
    /// The scene, and the place that its box was painted for or is painted for now.
    of: Option<(RenderCell, InGalaxy)>,
    bodies: Bodies,
    job: Option<Mutex<Receiver<Painted>>>,
}

impl Painter {
    /// Paints on a thread.
    fn begin(&mut self, paint: impl FnOnce() -> Painted + Send + 'static) {
        let (sender, painted) = channel();
        let paint = move || {
            // Nobody waits for it when the player left the cell.
            let _ = sender.send(paint());
        };
        let thread = std::thread::Builder::new().name("sky".into());
        self.job = thread.spawn(paint).ok().map(|_| Mutex::new(painted));
    }

    /// Takes what the thread has painted.
    fn poll(&mut self) -> Option<Painted> {
        let job = self.job.as_mut()?.get_mut();
        match job.unwrap_or_else(PoisonError::into_inner).try_recv() {
            Err(TryRecvError::Empty) => None,
            painted => {
                self.job = None;
                painted.ok()
            }
        }
    }
}

pub struct SpaceViewPlugin;

impl Plugin for SpaceViewPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Painter>()
            .init_resource::<SkyBodies>()
            .init_resource::<SpaceSky>()
            .init_resource::<FarCrafts>()
            .add_systems(
                Update,
                (
                    // A scene that is shown from this frame on brings its own lights. They have
                    // the star as it was when the scene was made.
                    renew
                        .after(crate::charts::follow)
                        .after(crate::scene::SceneSpawn)
                        .before(crate::scene::LightsPicked)
                        .run_if(resource_exists::<SceneSwap>)
                        .run_if(resource_exists::<ActiveScenes>),
                    clear.run_if(not(resource_exists::<SceneSwap>)),
                ),
            );
    }
}

/// Nothing is in the sky after the player left the game.
fn clear(mut sky: ResMut<SpaceSky>, mut far: ResMut<FarCrafts>) {
    if sky.is_space {
        *sky = SpaceSky::default();
    }
    if !far.0.is_empty() {
        far.0.clear();
    }
}

/// Whether `scene` belongs to the level of `swap`. A game begins with the scene of its first
/// level, and `swap` does not count that one as new. Its box of the stars has the name of the
/// level.
pub(crate) fn shows_level(swap: &SceneSwap, scene: &LoadedScene) -> bool {
    let is_own = |name: &str| {
        let level = name.strip_suffix(asset_ja::sky::SUFFIX);
        level.is_some_and(|level| level == swap.level.name())
    };
    swap.scene || (scene.models.iter()).any(|placed| is_own(&placed.ir.name))
}

/// Keeps the sky of the cell that is shown as it is at the place of the cell.
fn renew(
    mut painter: ResMut<Painter>,
    (mut boxes, mut sky_now): (ResMut<SkyBodies>, ResMut<SpaceSky>),
    time: Res<Time>,
    (own, swap, scenes): (Option<Res<OwnView>>, Res<SceneSwap>, Res<ActiveScenes>),
    lights: Option<ResMut<SceneLights>>,
    mut images: ResMut<Assets<Image>>,
) {
    let level = &swap.level;
    let entry = scenes.primary_entry();
    let entry = entry.filter(|entry| shows_level(&swap, &entry.scene));
    // The place that the scene was made for. The landing pad of the space stage keeps it, and so
    // does a stage that no host runs.
    let made_for = entry.and_then(|entry| entry.scene.sky_at.filter(|at| at.spot.is_some()));
    let moves = level.is_open_space() || sim::is_inside(level.name());
    // A stage that no host runs has no `OwnView`.
    let own = own.as_deref().filter(|_| moves);
    let told = own.and_then(|own| Some((own, own.place.as_ref()?)));
    let is_space = moves || made_for.is_some();
    let shown = entry.filter(|_| is_space && (told.is_some() || made_for.is_some()));
    let Some(entry) = shown else {
        if painter.of.is_some() {
            *painter = Painter::default();
        }
        boxes.0.clear();
        if sky_now.is_space {
            *sky_now = SpaceSky::default();
        }
        return;
    };
    let mut models = entry.scene.models.iter();
    let name = models.find_map(|placed| placed.ir.name.strip_suffix(asset_ja::sky::SUFFIX));
    let Some(name) = name else {
        return;
    };
    let (at, turn, is_fast) = match (told, made_for) {
        (Some((own, place)), _) => {
            // Without the cell around a ship, its windows show what they showed last.
            let Some((snapshot, turn)) = world_around(own, level) else {
                return;
            };
            let now_ms = place.now(snapshot.time_ms).galaxy_ms;
            let at = viewpoint(&place.told, now_ms, snapshot, level.universe());
            (at, turn, place.told.spot.is_none())
        }
        (None, Some(at)) => (at, Quat::IDENTITY, false),
        (None, None) => return,
    };
    let universe = level.universe();

    if painter.of.is_none_or(|(of, _)| of != entry.cell) {
        *painter = Painter::default();
        // The box was painted for that place when the scene was made.
        painter.of = made_for.map(|at| (entry.cell, at));
    }
    if let Some(stars) = painter.poll() {
        for (name, picture) in stars {
            entry
                .scene
                .images
                .replace_variants(&name, &picture, &mut images);
        }
    }
    let is_elsewhere = (painter.of).is_none_or(|(_, had)| is_elsewhere(&had, &at));
    if is_elsewhere && painter.job.is_none() {
        painter.of = Some((entry.cell, at));
        let (universe, name) = (Arc::clone(universe), name.to_string());
        painter.begin(move || stars(&universe, Some(&at)).pictures(&name));
    }
    let bodies = space_bodies::seen(universe, &at);
    let sun = space_sky::sun_of(&bodies);
    painter.bodies.follow(bodies, is_fast, time.delta_secs());
    let box_name = format!("{name}{}", asset_ja::sky::SUFFIX);
    boxes.0 = BTreeMap::from([(box_name, Transform::from_rotation(turn))]);

    let star = sun.as_ref().map(|sun| {
        let way = turn * Vec3::from_array(sun.at).normalize_or(Vec3::Z);
        (way, Vec3::from_array(sun.colour))
    });
    *sky_now = SpaceSky {
        is_space: true,
        bodies: painter.bodies.shown(turn),
        star,
    };
    let mut sun = sun.unwrap_or(NO_SUN);
    sun.at = (turn * Vec3::from_array(sun.at)).to_array();
    if let Some(lights) = lights {
        shine(lights, &sun);
    }
}

/// The light of the scene's sun is that of `sun` now, unless a player would not see the change.
pub(crate) fn shine(mut lights: ResMut<SceneLights>, sun: &Sun) {
    let is_sun = |light: &crate::lights::GpuLight| {
        light.kind.x == 0 && light.position_radius.w >= crate::shadows::SUN_RADIUS
    };
    let Some(place) = lights.all.iter().position(is_sun) else {
        return;
    };
    let at = game_to_bevy() * Vec3::from_array(sun.at);
    let color = Vec3::from_array(sun.colour).extend(sun.multiplier);
    let had = &lights.all[place];
    let had_way = had.position_radius.truncate().normalize_or_zero();
    if had.color_multiplier == color && had_way.dot(at.normalize_or_zero()) >= SAME_LIGHT {
        return;
    }
    let light = &mut lights.all[place];
    (light.position_radius, light.color_multiplier) = (at.extend(sun.radius), color);
    // The shader's list is made again.
    lights.active = None;
}
