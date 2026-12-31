//! A Jedi Academy level's sky box (`asset_ja::sky`) kept round the camera.
//!
//! A model whose name ends in `asset_ja::sky::SUFFIX` is marked `SkyBox`
//! when it is spawned (`scene`). A marked model is moved to the camera
//! every frame, so its sides stay as far away whatever the camera does.
//! Its meshes are never left out for being past the camera's far plane,
//! which only culls: the box is larger than the level, and may be larger
//! than that plane's distance.
//!
//! In open space the box has the stars of the galaxy. Seen from the room inside of a ship, it
//! turns as the ship does. The suns, planets and moons before it are drawn by the crate
//! `game_space`.
//!
//! A level without a sky box has no marked model, so the frame's step
//! looks at nothing there.
//!
//! The area of a turret fight has its sky in a room that surrounds the turret. The turret never
//! moves in the game's own fight. A mod can put a fight between ships in its place
//! (`Level::ship_fight`), and a ship flies out of such a room. The room then stays round the
//! camera too, so the ship never reaches the stars and planets in it ([`Backdrop`]).

use bevy::camera::visibility::NoFrustumCulling;
use bevy::prelude::*;

use kjk_game::active_scenes::PrimaryScene;
use kjk_game::scene::{
    DormantCell, RenderOrigin, RoomOf, SceneModel, SceneRoot, bounds, to_game_world,
};
use kjk_game::sim_host::SceneSwap;
use kjk_game::space_bodies::SkyBodies;
use kjk_game::viewer::LoadedScene;

/// How far a room reaches at least from the start of the ship to each of its six sides, in
/// metres, when it is the sky of a turret fight. The smallest distance in the games is 580 m.
const BACKDROP_REACH: f32 = 300.0;

pub struct SkyBoxPlugin;

/// Marks the root of a sky box's model. `scene` adds it to a model whose
/// name ends in `asset_ja::sky::SUFFIX`.
#[derive(Component)]
pub struct SkyBox;

/// On a [`SkyBox`] that is a room of the area: from where it has to be seen, in the game's
/// coordinates, and where it stands when somebody sees it from there.
#[derive(Component)]
struct Backdrop {
    seen_from: Vec3,
    place: Vec3,
}

/// Whether a model of this name is a sky box.
pub fn is_sky(model: &str) -> bool {
    model.ends_with(asset_ja::sky::SUFFIX)
}

impl Plugin for SkyBoxPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            PostUpdate,
            (mark_backdrops, follow_camera)
                .chain()
                .before(bevy::transform::TransformSystems::Propagate),
        );
    }
}

/// The cameras that may draw the world.
type Cameras<'w, 's> =
    Query<'w, 's, (&'static Camera, &'static Transform), (With<Camera3d>, Without<SceneRoot>)>;

/// The roots of the sky boxes' models.
type Skies<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Name,
        &'static mut Transform,
        Option<&'static Backdrop>,
    ),
    (With<SkyBox>, Without<Camera3d>, Without<DormantCell>),
>;

/// The rooms of `scene` that are the sky around the place `from`. The scene that is played has no
/// entry of its own ([`LoadedScene::entry`]), so whoever asks has to know the place.
fn backdrops(scene: &LoadedScene, from: Vec3) -> Vec<usize> {
    let surrounds = |model: usize| {
        let placed = scene.models.get(model).map(std::slice::from_ref);
        placed.and_then(bounds).is_some_and(|(low, high)| {
            let reach = (from - low).min(high - from);
            reach.min_element() >= BACKDROP_REACH
        })
    };
    let rooms = scene.rooms.iter().enumerate();
    let skies = rooms.filter(|(_, room)| room.model.is_some_and(surrounds));
    skies.map(|(nth, _)| nth).collect()
}

/// Where the ship of the players starts when `level` has a fight between ships.
fn starts_at(level: &sim::Level) -> Option<Vec3> {
    let body = level.ship_fight()?.start()?;
    Some(Vec3::from_array(body.pos.metres_f32()))
}

/// Has the sky of a turret fight follow the camera when ships fight there. It looks at the rooms
/// when a scene was shown and when a room was spawned.
fn mark_backdrops(
    mut commands: Commands,
    (swap, primary): (Option<Res<SceneSwap>>, PrimaryScene),
    rooms: Query<(Entity, &RoomOf, &SceneModel, &Transform), Without<SkyBox>>,
    spawned: Query<(), Added<RoomOf>>,
    mut looked_at: Local<u64>,
) {
    let is_new = *looked_at != primary.rev() || !spawned.is_empty();
    let Some(swap) = swap.filter(|_| is_new && !rooms.is_empty()) else {
        return;
    };
    *looked_at = primary.rev();
    let (Some(seen_from), Some(scene)) = (starts_at(&swap.level), primary.get()) else {
        return;
    };
    let skies = backdrops(scene, seen_from);
    for (room, nth, model, transform) in &rooms {
        if Some(model.cell) == primary.cell() && skies.contains(&nth.0) {
            let place = transform.translation;
            let backdrop = Backdrop { seen_from, place };
            commands.entity(room).insert((SkyBox, backdrop));
        }
    }
}

/// Moves each sky model to the camera that draws the world, and keeps its
/// meshes from being culled.
fn follow_camera(
    mut commands: Commands,
    cameras: Cameras,
    (origin, bodies): (Option<Res<RenderOrigin>>, Option<Res<SkyBodies>>),
    mut skies: Skies,
    children: Query<&Children>,
    meshes: Query<(), (With<Mesh3d>, Without<NoFrustumCulling>)>,
) {
    // The world's camera: the first one drawn that is active.
    let Some((_, eye)) = (cameras.iter())
        .filter(|(camera, _)| camera.is_active)
        .min_by_key(|(camera, _)| camera.order)
    else {
        return;
    };
    let in_game = to_game_world(eye.translation, origin.as_deref());
    for (sky, name, mut transform, backdrop) in &mut skies {
        let mut place = match backdrop {
            Some(own) => transform.with_translation(own.place - own.seen_from),
            None => (bodies.as_ref())
                .and_then(|bodies| bodies.0.get(name.as_str()))
                .copied()
                .unwrap_or(Transform::IDENTITY),
        };
        place.translation += in_game;
        transform.set_if_neq(place);
        for below in children.iter_descendants(sky) {
            if meshes.contains(below) {
                commands.entity(below).insert(NoFrustumCulling);
            }
        }
    }
}

#[cfg(feature = "probes")]
pub fn probes() -> sim::probe::Checks {
    vec![("the sky of a turret fight follows a ship", follows_a_ship())]
}

/// A turret fight has a room with the stars around the turret, and a room with buildings beside
/// it. The first one is the sky. It stays round the camera when the ship is 5 km away. The scene
/// has no entry, as in the game.
#[cfg(feature = "probes")]
fn follows_a_ship() -> Result<String, String> {
    use bevy::ecs::system::RunSystemOnce;
    use kjk_game::space_sky::Sky;
    use kjk_game::viewer::RoomView;

    let model = |half| Sky::between_the_stars().model("probe", half).0;
    let mut scene = kjk_game::viewer_ja::level_scene(
        "probe".into(),
        model(700.0),
        Some(model(200.0)),
        Vec::new(),
        Default::default(),
        None,
        Vec::new(),
    );
    scene.rooms = (0..scene.models.len())
        .map(|nth| RoomView {
            name: format!("room{nth}"),
            model: Some(nth),
            visible: Vec::new(),
            sees_all: true,
            floor: Vec::new(),
            floor_error: None,
        })
        .collect();
    let seen_from = Vec3::new(3.0, 3.0, 0.0);
    let skies = backdrops(&scene, seen_from);

    let mut world = World::new();
    let ship = Vec3::new(5_000.0, -300.0, 40.0);
    let eye = Transform::from_translation(kjk_game::scene::to_bevy_world(ship, None));
    world.spawn((Camera3d::default(), eye));
    let place = Vec3::new(0.0, 1.8, 0.0);
    let backdrop = Backdrop { seen_from, place };
    let name = Name::new("room0");
    let sky = world.spawn((SkyBox, backdrop, name, Transform::from_translation(place)));
    let sky = sky.id();
    world
        .run_system_once(follow_camera)
        .map_err(|error| error.to_string())?;
    let at = world.get::<Transform>(sky).map(|at| at.translation);
    let off = at.map(|at| (at - place).distance(ship - seen_from));
    sim::probe::check(
        scene.rooms.len() == 2 && skies == [0] && off.is_some_and(|off| off < 0.01),
        format!(
            "of {} rooms the sky is {skies:?}. With the ship at {ship} it stands at {at:?}",
            scene.rooms.len()
        ),
    )
}
