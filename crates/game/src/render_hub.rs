//! The rendering hub's answers to what the views below it ask
//! (`model_spawn`): `Hub` names the system parameters that spawn models
//! (`ModelSpawning`) and draw the effect models' materials
//! (`fx_looks::FxMaterials`).

use std::collections::BTreeMap;

use asset_odyssey::model::ModelIr;
use asset_odyssey::texture::TextureIr;
use bevy::ecs::system::{SystemParam, SystemParamItem};
use bevy::prelude::*;

use crate::fx_looks::FxMaterials;
use crate::heat_haze::HeatHazeMaterial;
use crate::lights::AreaLight;
use crate::model_fx::{Chunk, FxLooks, ModelFx, Spray};
use crate::model_spawn::{Batch, LooksParam, ModelsParam, RenderHub, SpawnModel, SpawnModels};
use crate::scene::{LiveBlades, SharedImages};
use crate::spawn::{AnimatedMaterials, ModelAssets, Spawner, Stores};
use crate::viewer::{BladeSpec, Placed};

/// The rendering hub, as the run gives it to the views' plugins.
pub struct Hub;

impl RenderHub for Hub {
    type Models = ModelSpawning<'static>;
    type Looks = FxMaterials<'static, 'static>;
    type Material = crate::material::OdysseyMaterial;
}

/// The stores spawning a model writes to, and the materials that go on
/// moving once spawned.
#[derive(SystemParam)]
pub struct ModelSpawning<'w> {
    assets: ModelAssets<'w>,
    animated: Option<ResMut<'w, AnimatedMaterials>>,
}

impl ModelsParam for ModelSpawning<'static> {
    fn models<'a>(item: &'a mut SystemParamItem<'_, '_, Self>) -> &'a mut dyn SpawnModels {
        item
    }
}

impl LooksParam for FxMaterials<'static, 'static> {
    fn looks<'a>(item: &'a mut SystemParamItem<'_, '_, Self>) -> &'a mut dyn FxLooks {
        item
    }
}

impl SpawnModels for ModelSpawning<'_> {
    fn spawner<'a>(
        &'a mut self,
        (textures, shared): (&'a BTreeMap<String, TextureIr>, Option<&'a SharedImages>),
        area: AreaLight,
        batch: Batch,
    ) -> Box<dyn SpawnModel + 'a> {
        let animated = self.animated.as_deref_mut();
        batch_spawner(&mut self.assets, (textures, shared), area, batch, animated)
    }

    fn images(&mut self) -> &mut Assets<Image> {
        self.assets.split().0
    }
}

/// A spawner of one batch of models (`SpawnModels::spawner`) for the hub's
/// own views, which hold the model stores themselves. Without `animated`, its
/// flip-books and scrolling materials are not animated.
pub(crate) fn batch_spawner<'a>(
    assets: &'a mut ModelAssets,
    (textures, shared): (&'a BTreeMap<String, TextureIr>, Option<&'a SharedImages>),
    area: AreaLight,
    batch: Batch,
    animated: Option<&'a mut AnimatedMaterials>,
) -> Box<dyn SpawnModel + 'a> {
    let (images, stores) = assets.split();
    let mut spawner = match shared {
        Some(shared) => Spawner::sharing(textures, area, images, shared),
        None => Spawner::new(textures, area, images),
    };
    spawner.bakes = batch.bakes;
    spawner.unowned = batch.unowned;
    Box::new(BatchSpawner {
        spawner,
        stores,
        animated,
        textures,
        area,
    })
}

/// One batch's spawner, with the stores its models go to, and its textures
/// and light for its effect models' sprays.
struct BatchSpawner<'a> {
    spawner: Spawner<'a>,
    stores: Stores<'a>,
    animated: Option<&'a mut AnimatedMaterials>,
    textures: &'a BTreeMap<String, TextureIr>,
    area: AreaLight,
}

impl SpawnModel for BatchSpawner<'_> {
    fn placed(
        &mut self,
        commands: &mut Commands,
        model: (&Placed, usize, bool),
        at: (Entity, &[Vec<Entity>], usize),
    ) -> (Entity, Vec<Entity>) {
        self.spawner.placed(commands, &mut self.stores, model, at)
    }

    fn model(
        &mut self,
        commands: &mut Commands,
        model: (&Placed, usize, bool),
        at: (Entity, Transform),
    ) -> (Entity, Vec<Entity>) {
        self.spawner.model(commands, &mut self.stores, model, at)
    }

    fn live_blades(
        &mut self,
        commands: &mut Commands,
        lives: &mut LiveBlades,
        specs: &[BladeSpec],
        hilt: &dyn Fn(usize) -> Entity,
    ) -> usize {
        self.spawner
            .live_blades(commands, &mut self.stores, lives, (specs, hilt))
    }

    fn sprays(
        &mut self,
        commands: &mut Commands,
        model: (&ModelFx, &ModelIr, &BTreeMap<String, Chunk>),
        hazes: &mut Assets<HeatHazeMaterial>,
        parent: Entity,
        seed: &mut u32,
    ) -> Vec<Spray> {
        crate::fx_looks::sprays(
            model,
            (&self.spawner.textures, self.textures, &self.area),
            &mut self.stores,
            hazes,
            commands,
            parent,
            seed,
        )
    }

    fn animate(&mut self) {
        if let Some(animated) = self.animated.as_deref_mut() {
            animated.adopt(&mut self.spawner);
        }
    }
}

/// A headless app (`MinimalPlugins`) with the stores models are spawned
/// into, the dump's facts (none due) and the animations' clock held at 0.
#[cfg(feature = "probes")]
pub(crate) fn scene_app() -> App {
    use console::{AnimationTime, DumpDue, DumpFacts};

    let mut app = App::new();
    app.add_plugins(MinimalPlugins)
        .init_resource::<Assets<Mesh>>()
        .init_resource::<Assets<crate::material::OdysseyMaterial>>()
        .init_resource::<Assets<Image>>()
        .init_resource::<Assets<bevy::mesh::skinning::SkinnedMeshInverseBindposes>>()
        .init_resource::<Assets<crate::heat_haze::HeatHazeMaterial>>()
        .init_resource::<Assets<bevy::render::storage::ShaderBuffer>>()
        .init_resource::<crate::dangly::SwaySlots>()
        .add_systems(Last, crate::dangly::forget_writes)
        .init_resource::<DumpFacts>()
        .insert_resource(DumpDue(false))
        .insert_resource(AnimationTime(Some(0.0)));
    app
}
