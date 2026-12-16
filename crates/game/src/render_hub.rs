//! The rendering hub's answers to what the views below it ask
//! (`model_spawn`): `Hub` names the system parameters that spawn models
//! (`ModelSpawning`) and draw the effect models' materials
//! (`fx_looks::FxMaterials`).

use std::collections::BTreeMap;

use asset_odyssey::texture::TextureIr;
use bevy::ecs::system::{SystemParam, SystemParamItem};
use bevy::prelude::*;

use crate::fx_looks::FxMaterials;
use crate::lights::AreaLight;
use crate::model_fx::FxLooks;
use crate::model_spawn::{Batch, LooksParam, ModelsParam, RenderHub, SpawnModel, SpawnModels};
use crate::scene::{LiveBlades, SharedImages};
use crate::spawn::{AnimatedMaterials, ModelAssets, Spawner, Stores};
use crate::viewer::{BladeSpec, Placed};

/// The rendering hub, as the run gives it to the views' plugins.
pub struct Hub;

impl RenderHub for Hub {
    type Models = ModelSpawning<'static>;
    type Looks = FxMaterials<'static, 'static>;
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
        let (images, stores) = self.assets.split();
        let mut spawner = match shared {
            Some(shared) => Spawner::sharing(textures, area, images, shared),
            None => Spawner::new(textures, area, images),
        };
        spawner.bakes = batch.bakes;
        spawner.unowned = batch.unowned;
        Box::new(BatchSpawner {
            spawner,
            stores,
            animated: self.animated.as_deref_mut(),
        })
    }

    fn images(&mut self) -> &mut Assets<Image> {
        self.assets.split().0
    }
}

/// One batch's spawner, with the stores its models go to.
struct BatchSpawner<'a> {
    spawner: Spawner<'a>,
    stores: Stores<'a>,
    animated: Option<&'a mut AnimatedMaterials>,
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

    fn animate(&mut self) {
        if let Some(animated) = self.animated.as_deref_mut() {
            animated.adopt(&mut self.spawner);
        }
    }
}
