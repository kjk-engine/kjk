//! The rendering hub's answers to what the views below it ask
//! (`model_spawn`): `Hub` names the system parameters that spawn models
//! (`ModelSpawning`) and draw the effect models' materials
//! (`fx_looks::FxMaterials`).

use std::collections::BTreeMap;

use asset_odyssey::model::ModelIr;
use asset_odyssey::texture::TextureIr;
use bevy::camera::primitives::Aabb;
use bevy::camera::visibility::NoAutoAabb;
use bevy::ecs::system::{SystemParam, SystemParamItem};
use bevy::prelude::*;

use crate::fx_looks::FxMaterials;
use crate::material::OdysseyMaterial;
use crate::spawn::{AnimatedMaterials, ModelAssets, Spawner, Stores};
use kjk_game::heat_haze::HeatHazeMaterial;
use kjk_game::lights::{AreaLight, Lighting};
use kjk_game::model_fx::{Chunk, FxLooks, ModelFx, Spray};
use kjk_game::model_spawn::{
    Batch as SpawnBatch, LooksParam, ModelsParam, RenderHub, SpawnModel, SpawnModels,
};
use kjk_game::quad_batch::Batch;
use kjk_game::scene::{KeepSceneTexturePixels, LiveBlades, RenderCell, SharedImages};
use kjk_game::surface::Surface;
use kjk_game::viewer::{BladeSpec, Placed};
use kjk_game::vram_pool::{AssetTexturePool, PrimaryStreamSlot};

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
    primary_slot: Option<Res<'w, PrimaryStreamSlot>>,
    pool: Option<ResMut<'w, AssetTexturePool>>,
    keep_pixels: Option<Res<'w, KeepSceneTexturePixels>>,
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
        batch: SpawnBatch,
    ) -> Box<dyn SpawnModel + 'a> {
        let animated = self.animated.as_deref_mut();
        let render_cell = if batch.standalone {
            RenderCell::NONE
        } else if let Some(hidden) = batch.hidden {
            hidden
        } else {
            self.primary_slot
                .as_deref()
                .map_or(RenderCell::NONE, |slot| RenderCell(slot.0))
        };
        let pool = self.pool.as_deref_mut();
        let bypass_pool = self.keep_pixels.is_some();
        batch_spawner_with_pool(
            &mut self.assets,
            (textures, shared),
            area,
            batch,
            animated,
            render_cell,
            (pool, bypass_pool),
        )
    }

    fn images(&mut self) -> &mut Assets<Image> {
        self.assets.split().0
    }

    fn emitter_mesh(
        &mut self,
        commands: &mut Commands,
        parent: Entity,
        (texture, surface, rank): (Option<Handle<Image>>, Surface, u32),
    ) -> (Entity, Handle<Mesh>) {
        let (_, stores) = self.assets.split();
        let material = stores.materials.add(
            OdysseyMaterial::new(
                Vec4::ONE,
                texture,
                None,
                None,
                surface,
                &Lighting {
                    self_illum: [0.0; 3],
                    ambient: [1.0; 3],
                    diffuse: [1.0; 3],
                    alpha: 1.0,
                    is_static: false,
                    is_room: true,
                    room_flat: false,
                    fogged: false,
                },
                &AreaLight::ambient([1.0; 3]),
            )
            .emitted(rank),
        );
        let mesh = stores.meshes.add(Batch::default().into_mesh());
        let child = commands
            .spawn((
                Mesh3d(mesh.clone()),
                MeshMaterial3d(material),
                Transform::IDENTITY,
                Visibility::Hidden,
                Aabb::default(),
                NoAutoAabb,
            ))
            .id();
        commands.entity(parent).add_child(child);
        (child, mesh)
    }
}

/// A spawner of one batch of models (`SpawnModels::spawner`) for the hub's
/// own views, which hold the model stores themselves. Without `animated`, its
/// flip-books and scrolling materials are not animated.
pub(crate) fn batch_spawner<'a>(
    assets: &'a mut ModelAssets,
    (textures, shared): (&'a BTreeMap<String, TextureIr>, Option<&'a SharedImages>),
    area: AreaLight,
    batch: SpawnBatch,
    animated: Option<&'a mut AnimatedMaterials>,
    render_cell: RenderCell,
) -> Box<dyn SpawnModel + 'a> {
    batch_spawner_with_pool(
        assets,
        (textures, shared),
        area,
        batch,
        animated,
        render_cell,
        (None, false),
    )
}

fn batch_spawner_with_pool<'a>(
    assets: &'a mut ModelAssets,
    (textures, shared): (&'a BTreeMap<String, TextureIr>, Option<&'a SharedImages>),
    area: AreaLight,
    batch: SpawnBatch,
    animated: Option<&'a mut AnimatedMaterials>,
    render_cell: RenderCell,
    (pool, bypass_pool): (Option<&mut AssetTexturePool>, bool),
) -> Box<dyn SpawnModel + 'a> {
    let (images, stores) = assets.split();
    let mut spawner = match shared {
        Some(shared) if pool.is_some() => {
            Spawner::sharing_pooled(textures, area, images, shared, pool, bypass_pool).0
        }
        Some(shared) => Spawner::sharing(textures, area, images, shared),
        None => Spawner::new(textures, area, images),
    };
    spawner.bakes = batch.bakes;
    spawner.unowned = batch.unowned;
    spawner.render_cell = render_cell;
    spawner.dormant = batch.hidden.is_some();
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
        .init_resource::<Assets<kjk_game::heat_haze::HeatHazeMaterial>>()
        .init_resource::<Assets<bevy::render::storage::ShaderBuffer>>()
        .init_resource::<Assets<crate::saber_capsule::CapsuleMaterial>>()
        .init_resource::<crate::saber_capsule::Looks>()
        .init_resource::<crate::spawn::BakedLightMeshes>()
        .init_resource::<kjk_game::dangly::SwaySlots>()
        .add_systems(Last, kjk_game::dangly::forget_writes)
        .init_resource::<DumpFacts>()
        .insert_resource(DumpDue(false))
        .insert_resource(AnimationTime(Some(0.0)));
    app
}
