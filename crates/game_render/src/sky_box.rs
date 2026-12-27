//! A Jedi Academy level's sky box (`asset_ja::sky`) kept round the camera.
//!
//! A model whose name ends in `asset_ja::sky::SUFFIX` is marked `SkyBox`
//! when it is spawned (`scene`). A marked model is moved to the camera
//! every frame, so its sides stay as far away whatever the camera does.
//! Its meshes are never left out for being past the camera's far plane,
//! which only culls: the box is larger than the level, and may be larger
//! than that plane's distance.
//!
//! The suns, planets and moons of open space are models of the same kind
//! (`kjk_game::space_bodies`). Each of them stands in its own direction from the
//! camera. Seen from the room inside of a ship, the box turns as the ship does.
//!
//! A level without a sky box has no marked model, so the frame's step
//! looks at nothing there.

use std::collections::BTreeSet;

use bevy::camera::visibility::NoFrustumCulling;
use bevy::prelude::*;

use kjk_game::scene::{DormantCell, RenderOrigin, SceneRoot, to_game_world};
use kjk_game::space_bodies::{SkyBodies, is_body};

use crate::material::OdysseyMaterial;

pub struct SkyBoxPlugin;

/// Marks the root of a sky box's model. `scene` adds it to a model whose
/// name ends in `asset_ja::sky::SUFFIX`.
#[derive(Component)]
pub struct SkyBox;

/// Whether a model of this name is a sky box.
pub fn is_sky(model: &str) -> bool {
    model.ends_with(asset_ja::sky::SUFFIX)
}

impl Plugin for SkyBoxPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            PostUpdate,
            (
                follow_camera.before(bevy::transform::TransformSystems::Propagate),
                renew_materials,
            ),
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
        &'static mut Visibility,
    ),
    (With<SkyBox>, Without<Camera3d>, Without<DormantCell>),
>;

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
    for (sky, name, mut transform, mut visibility) in &mut skies {
        let own = (bodies.as_ref()).and_then(|bodies| bodies.0.get(name.as_str()));
        if is_body(name) {
            // A slot without a body is hidden.
            let shown = match own {
                Some(_) => Visibility::Inherited,
                None => Visibility::Hidden,
            };
            visibility.set_if_neq(shown);
        }
        let mut place = own.copied().unwrap_or(Transform::IDENTITY);
        place.translation += in_game;
        transform.set_if_neq(place);
        for below in children.iter_descendants(sky) {
            if meshes.contains(below) {
                commands.entity(below).insert(NoFrustumCulling);
            }
        }
    }
}

/// Tells the materials of the suns, planets and moons about their new pictures. A picture that
/// has another size than the one before is a new texture on the graphics card, and a material
/// draws the old one until it changes itself.
fn renew_materials(
    mut events: MessageReader<AssetEvent<Image>>,
    skies: Query<(Entity, &Name), With<SkyBox>>,
    children: Query<&Children>,
    surfaces: Query<&MeshMaterial3d<OdysseyMaterial>>,
    mut materials: ResMut<Assets<OdysseyMaterial>>,
) {
    let new = events.read().filter_map(|event| match event {
        AssetEvent::Added { id } | AssetEvent::Modified { id } => Some(*id),
        _ => None,
    });
    let new: BTreeSet<AssetId<Image>> = new.collect();
    if new.is_empty() {
        return;
    }
    let bodies = skies.iter().filter(|(_, name)| is_body(name));
    let parts = bodies.flat_map(|(body, _)| children.iter_descendants(body));
    for surface in parts.filter_map(|part| surfaces.get(part).ok()) {
        let picture = materials.get(&surface.0).and_then(|own| own.base.as_ref());
        if picture.is_some_and(|picture| new.contains(&picture.id()))
            && let Some(mut material) = materials.get_mut(&surface.0)
        {
            // This marks the material as changed.
            let _: &mut OdysseyMaterial = &mut material;
        }
    }
}

/// The checks of [`renew_materials`].
#[cfg(feature = "probes")]
pub fn picture_probes() -> sim::probe::Checks {
    vec![(
        "a planet in the sky is drawn with its new picture",
        new_picture(),
    )]
}

#[cfg(feature = "probes")]
fn new_picture() -> Result<String, String> {
    use kjk_game::view_material::ViewMaterial;

    let mut app = App::new();
    app.add_plugins((TaskPoolPlugin::default(), AssetPlugin::default()))
        .init_asset::<Image>()
        .init_asset::<OdysseyMaterial>()
        .add_systems(PostUpdate, renew_materials);
    // The box of the stars and one planet, each with a picture and a material of its own.
    let names = ["sky", "sky#body3"].map(|name| format!("{name}{}", asset_ja::sky::SUFFIX));
    let things = names.map(|name| {
        let world = app.world_mut();
        let picture = world.resource_mut::<Assets<Image>>().add(Image::default());
        let material = OdysseyMaterial::overlay(Vec4::ONE, Some(picture.clone()));
        let material = (world.resource_mut::<Assets<OdysseyMaterial>>()).add(material);
        let mesh = world.spawn(MeshMaterial3d(material.clone())).id();
        world.spawn((SkyBox, Name::new(name))).add_child(mesh);
        (picture, material)
    });
    let changed = |app: &mut App| {
        for _ in 0..3 {
            app.update();
        }
        let mut events = (app.world_mut()).resource_mut::<Messages<AssetEvent<OdysseyMaterial>>>();
        let events: Vec<_> = events.drain().collect();
        things.each_ref().map(|(_, material)| {
            let is_it = |event: &AssetEvent<_>| event.is_modified(material.id());
            events.iter().any(is_it)
        })
    };
    changed(&mut app);
    let still = changed(&mut app);
    for (picture, _) in &things {
        let mut images = app.world_mut().resource_mut::<Assets<Image>>();
        (images.insert(picture.id(), Image::default())).map_err(|error| error.to_string())?;
    }
    let new = changed(&mut app);
    sim::probe::check(
        still == [false; 2] && new == [false, true],
        format!("without a new picture {still:?}, with one {new:?} (the stars, the planet)"),
    )
}
