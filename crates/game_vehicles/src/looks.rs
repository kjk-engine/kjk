//! The models of vehicles and ships.
//!
//! The model of a record is read beside the frame when the first craft of that
//! record comes into view, and every craft gets a copy of it. KOTOR's creatures
//! look along their Y axis, and a craft looks along its X axis, so a model is
//! turned by a quarter. The record turns and moves it further when its front or
//! its origin is somewhere else.

use std::collections::BTreeMap;
use std::f32::consts::FRAC_PI_2;
use std::sync::Arc;

use asset_odyssey::model::ModelIr;
use asset_odyssey::texture::TextureIr;
use bevy::ecs::system::StaticSystemParam;
use bevy::prelude::*;
use bevy::tasks::{AsyncComputeTaskPool, Task, block_on, poll_once};
use kjk_game::fx_model::{self, Model, Spawned, Spawning};
use kjk_game::heat_haze::HeatHazeMaterial;
use kjk_game::hud_api::{DrawnCraft, DrawnCrafts, SceneSwap};
use kjk_game::model_fx::ModelFx;
use kjk_game::model_spawn::{Batch, ModelsParam, RenderHub};
use kjk_game::scene::{PrimaryScene, SceneRoot};
use kjk_game::viewer::Placed;
use sim::{InternId, SimId};
use vehicle_api::{VehicleDef, turned};
use vfs::resolver::Resolver;

use crate::boxes;

/// What is drawn of the crafts.
#[derive(Resource, Default)]
pub struct Looks {
    /// The scene that the models belong to.
    generation: u32,
    /// The model of each vehicle record that was seen.
    classes: BTreeMap<InternId, Look>,
    crafts: BTreeMap<SimId, Shown>,
    /// The seed of the next model's particles.
    seed: u32,
}

enum Look {
    Loading(Task<Ready>),
    Ready(Ready),
}

struct Ready {
    model: Model,
    textures: BTreeMap<String, TextureIr>,
    /// Where the model is, seen from the craft.
    place: Transform,
}

struct Shown {
    class: InternId,
    spawned: Spawned,
    place: Transform,
}

/// Where the model of `vehicle` is, seen from the craft.
fn place_of(vehicle: &VehicleDef) -> Transform {
    let turn = turned(vehicle.record.model_turn_deg).unit();
    let turn = Quat::from_array(turn.map(|part| part as f32));
    Transform::from_translation(Vec3::from_array(vehicle.record.model_at))
        .with_rotation(turn * Quat::from_rotation_z(-FRAC_PI_2))
}

/// A model without clips and particles that can be drawn.
pub fn plain_model(ir: ModelIr) -> Model {
    Model {
        placed: Placed::at(ir, [0.0; 3]),
        rotating: true,
        clips: BTreeMap::new(),
        bound: Arc::default(),
        fx: Arc::new(ModelFx::default()),
        chunks: Arc::default(),
        floor: 0.0,
    }
}

/// The boxes of the hull as a model that can be drawn.
fn plain(hull: ModelIr) -> Ready {
    Ready {
        model: plain_model(hull),
        textures: boxes::paints(),
        place: Transform::IDENTITY,
    }
}

/// The model `name`, or the hull when the game does not have it.
fn read(resolver: Option<&Resolver>, name: Option<&str>, place: Transform, hull: ModelIr) -> Ready {
    let found = resolver.zip(name).and_then(|(resolver, name)| {
        let model = fx_model::load(resolver, name, true);
        if model.is_none() {
            warn!("the game has no model {name:?}, so its vehicle is drawn as boxes");
        }
        let model = model?;
        let textures = fx_model::textures(resolver, std::iter::once(&model));
        Some(Ready {
            model,
            textures,
            place,
        })
    });
    found.unwrap_or_else(|| plain(hull))
}

/// Reads the models of the crafts that came into view, and makes and removes
/// their copies.
#[allow(clippy::too_many_arguments)]
pub fn load<H: RenderHub>(
    mut looks: ResMut<Looks>,
    crafts: Res<DrawnCrafts>,
    swap: Res<SceneSwap>,
    primary: PrimaryScene,
    roots: Query<Entity, With<SceneRoot>>,
    mut models: StaticSystemParam<H::Models>,
    mut hazes: ResMut<Assets<HeatHazeMaterial>>,
    mut commands: Commands,
) {
    let looks = &mut *looks;
    if looks.crafts.is_empty() && crafts.0.is_empty() {
        return;
    }
    let mut gone = Vec::new();
    if swap.generation != looks.generation {
        looks.generation = swap.generation;
        looks.classes.clear();
        gone.extend(std::mem::take(&mut looks.crafts).into_values());
    }
    let stays =
        |id: &SimId, shown: &Shown| crafts.0.get(id).is_some_and(|now| now.class == shown.class);
    let left: Vec<SimId> = (looks.crafts.iter())
        .filter(|(id, shown)| !stays(id, shown))
        .map(|(id, _)| *id)
        .collect();
    gone.extend(left.iter().filter_map(|id| looks.crafts.remove(id)));
    for shown in gone {
        let sprays = shown.spawned.sprays.iter().map(|spray| spray.entity);
        for entity in std::iter::once(shown.spawned.root).chain(sprays) {
            // A scene that went took its models with it.
            commands.entity(entity).try_despawn();
        }
    }
    let (Some(root), Some(scene)) = (roots.iter().next(), primary.get()) else {
        return;
    };
    for (id, craft) in &crafts.0 {
        if looks.crafts.contains_key(id) {
            continue;
        }
        let Some(ready) = ready(&mut looks.classes, craft, &swap) else {
            continue;
        };
        looks.seed = looks.seed.wrapping_add(1);
        let models = <H::Models as ModelsParam>::models(&mut models);
        let mut spawning = Spawning {
            spawner: models.spawner(
                (&ready.textures, None),
                scene.area_light(),
                Batch::default(),
            ),
            hazes: &mut hazes,
            textures: &ready.textures,
            lit: scene.lit,
            root,
            seed: looks.seed,
            commands: &mut commands,
        };
        let shown = Shown {
            class: craft.class,
            spawned: spawning.spawn(ready.model.copy(), false),
            place: ready.place,
        };
        looks.crafts.insert(*id, shown);
    }
}

/// The model of `craft`'s record. There is none while it is read.
fn ready<'l>(
    classes: &'l mut BTreeMap<InternId, Look>,
    craft: &DrawnCraft,
    swap: &SceneSwap,
) -> Option<&'l Ready> {
    let vehicle = swap.level.vehicles().vehicle(craft.class)?;
    let look = classes.entry(craft.class).or_insert_with(|| {
        let hull = boxes::of_hull(vehicle);
        let (name, resolver) = (vehicle.record.model.clone(), swap.resolver.clone());
        let place = place_of(vehicle);
        Look::Loading(
            AsyncComputeTaskPool::get()
                .spawn(async move { read(resolver.as_deref(), name.as_deref(), place, hull) }),
        )
    });
    if let Look::Loading(task) = look {
        let done = block_on(poll_once(task))?;
        *look = Look::Ready(done);
    }
    match look {
        Look::Ready(ready) => Some(ready),
        Look::Loading(_) => None,
    }
}

/// Puts every model where its craft is.
pub fn place(looks: Res<Looks>, crafts: Res<DrawnCrafts>, mut transforms: Query<&mut Transform>) {
    for (id, shown) in &looks.crafts {
        if let (Some(craft), Ok(mut transform)) =
            (crafts.0.get(id), transforms.get_mut(shown.spawned.root))
        {
            let craft = Transform::from_translation(craft.at).with_rotation(craft.rot);
            *transform = craft * shown.place;
        }
    }
}
