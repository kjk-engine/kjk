//! Open space as a joined player's game draws it.
//!
//! A cell of open space has no files. Its scene is a sky (`space_sky`) with the light of the
//! star, and the ships in it are drawn as in every other level. The host tells the game where
//! the cell is in the galaxy (`net::session::places`), and the sky is painted for that place.
//!
//! The scene is made before the player comes into the cell. After that the sky is painted again
//! whenever the host tells another place, and all the time while a ship flies fast through a
//! star system. One thread beside the game paints it. The new pictures take the place of the old
//! ones in the scene, so nothing is spawned again.

use std::collections::BTreeMap;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::sync::{Arc, Mutex, PoisonError};

use asset_odyssey::texture::TextureIr;
use bevy::math::{DQuat, Quat, Vec3};
use bevy::prelude::*;
use level_data::area::Sun;
use sim::{DetQuat, InGalaxy, Snapshot};
use space_api::{Spot, UniverseCatalog};

use crate::active_scenes::{ActiveScenes, RenderCell};
use crate::scene::{SceneLights, game_to_bevy};
use crate::sim_host::{OwnView, SceneSwap};
use crate::space_sky::Sky;
use crate::viewer::LoadedScene;

/// Half the size of the sky's box, in metres. Everything in a cell is nearer.
pub const SKY_HALF: f32 = 60_000.0;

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

/// The sky that a viewer sees whose cell is at `at`. Nothing is known of a cell without a place,
/// and between the stars there is nothing near. Then only the stars of the galaxy are seen.
pub fn sky(universe: &UniverseCatalog, at: Option<&InGalaxy>) -> Sky {
    let near = at.and_then(|at| match at.spot? {
        Spot::In { system, at_mm } => Sky::at(universe, system, at_mm, at.galaxy_ms),
        Spot::Between(_) => None,
    });
    let turn = at.map_or(DetQuat::IDENTITY, |at| at.rot).inverse().unit();
    let [x, y, z, w] = turn;
    let lean: Quat = DQuat::from_xyzw(x, y, z, w).as_quat();
    near.unwrap_or_else(Sky::between_the_stars).leaning(lean)
}

/// The scene of a cell of open space with the name `name`.
pub fn scene(name: &str, universe: &UniverseCatalog, at: Option<&InGalaxy>) -> LoadedScene {
    let sky = sky(universe, at);
    let sun = sky.sun().unwrap_or(NO_SUN);
    let (box_model, pictures) = sky.model(name, SKY_HALF);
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
    let look = format!("view_far = {FAR:.1}\n");
    scene.look = crate::look_file::Look::parse(&look).ok().map(Into::into);
    scene
}

/// From where the player sees the sky. The host tells no place for the cell of a ship that is on
/// its way. While such a ship flies fast through a star system, the snapshot says where it is.
fn viewpoint(told: &InGalaxy, now_ms: u64, snapshot: &Snapshot) -> InGalaxy {
    let cruise = || {
        (snapshot.crafts.iter()).find_map(|(_, craft)| match craft.travel {
            Some(sim::travel::Travel::Cruise(cruise)) => Some(cruise),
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

/// Whether the sky changes at once between two places, as after a jump.
fn is_elsewhere(one: &InGalaxy, other: &InGalaxy) -> bool {
    let system = |at: &InGalaxy| match at.spot {
        Some(Spot::In { system, .. }) => Some(system),
        Some(Spot::Between(_)) | None => None,
    };
    system(one) != system(other) || one.rot != other.rot
}

/// A sky that is painted.
struct Painted {
    /// The pictures that are not in the scene yet.
    pictures: Vec<(String, TextureIr)>,
    sun: Sun,
}

/// Paints the sky of the cell that is shown.
#[derive(Resource, Default)]
struct Painter {
    /// The scene, and the place of its newest sky.
    of: Option<(RenderCell, InGalaxy)>,
    job: Option<Mutex<Receiver<Painted>>>,
    /// What goes into the scene next, and whether all of it goes in at once.
    ready: Option<(Painted, bool)>,
    /// The next sky is that of another place.
    jumps: bool,
}

impl Painter {
    /// Begins to paint the sky at `at` for the scene `cell` with the name `name`.
    fn begin(
        &mut self,
        (cell, name): (RenderCell, &str),
        universe: &Arc<UniverseCatalog>,
        at: InGalaxy,
    ) {
        self.jumps = (self.of).is_none_or(|(of, had)| of != cell || is_elsewhere(&had, &at));
        self.of = Some((cell, at));
        let (sender, painted) = channel();
        let (universe, name) = (Arc::clone(universe), name.to_string());
        let paint = move || {
            let sky = sky(&universe, Some(&at));
            let sun = sky.sun().unwrap_or(NO_SUN);
            let pictures = sky.pictures(&name);
            // Nobody waits for it when the player left the cell.
            let _ = sender.send(Painted { pictures, sun });
        };
        let thread = std::thread::Builder::new().name("sky".into());
        self.job = thread.spawn(paint).ok().map(|_| Mutex::new(painted));
    }

    /// Takes the sky that the thread has painted.
    fn poll(&mut self) {
        let Some(job) = &mut self.job else {
            return;
        };
        match job
            .get_mut()
            .unwrap_or_else(PoisonError::into_inner)
            .try_recv()
        {
            Ok(painted) => self.ready = Some((painted, self.jumps)),
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => {}
        }
        self.job = None;
    }
}

pub struct SpaceViewPlugin;

impl Plugin for SpaceViewPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Painter>().add_systems(
            Update,
            renew
                .run_if(resource_exists::<OwnView>)
                .run_if(resource_exists::<SceneSwap>)
                .run_if(resource_exists::<ActiveScenes>),
        );
    }
}

/// Keeps the sky of the cell that is shown as it is at the place of the cell.
fn renew(
    mut painter: ResMut<Painter>,
    own: Res<OwnView>,
    swap: Res<SceneSwap>,
    scenes: Res<ActiveScenes>,
    lights: Option<ResMut<SceneLights>>,
    mut images: ResMut<Assets<Image>>,
) {
    let entry = (scenes.primary_entry()).filter(|_| swap.scene && swap.level.is_open_space());
    let Some((entry, place)) = entry.zip(own.place.as_ref()) else {
        *painter = Painter::default();
        return;
    };
    if painter.of.is_some_and(|(of, _)| of != entry.cell) {
        *painter = Painter::default();
    }
    painter.poll();
    if let Some((painted, at_once)) = &mut painter.ready {
        // One picture has a million texels. A slow change goes in over six frames.
        let count = if *at_once { painted.pictures.len() } else { 1 };
        for (name, picture) in painted.pictures.drain(..count.min(painted.pictures.len())) {
            entry
                .scene
                .images
                .replace_variants(&name, &picture, &mut images);
        }
        if painted.pictures.is_empty() {
            if let Some(mut lights) = lights {
                shine(&mut lights, &painted.sun);
            }
            painter.ready = None;
        }
        return;
    }
    let snapshot = own.presented.current();
    let at = viewpoint(&place.told, place.now(snapshot.time_ms).galaxy_ms, snapshot);
    if painter.job.is_none() && painter.of.is_none_or(|(_, had)| had != at) {
        let mut models = entry.scene.models.iter();
        let name = models.find_map(|placed| placed.ir.name.strip_suffix(asset_ja::sky::SUFFIX));
        if let Some(name) = name {
            painter.begin((entry.cell, name), swap.level.universe(), at);
        }
    }
}

/// The light of the scene's sun is that of `sun` now.
fn shine(lights: &mut SceneLights, sun: &Sun) {
    let is_sun = |light: &crate::lights::GpuLight| {
        light.kind.x == 0 && light.position_radius.w >= crate::shadows::SUN_RADIUS
    };
    if let Some(light) = lights.all.iter_mut().find(|light| is_sun(light)) {
        light.position_radius = (game_to_bevy() * Vec3::from_array(sun.at)).extend(sun.radius);
        light.color_multiplier = Vec3::from_array(sun.colour).extend(sun.multiplier);
        // The shader's list is made again.
        lights.active = None;
    }
}
