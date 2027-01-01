//! What the views below the rendering hub ask of it to spawn models and to
//! draw the effect models' materials. The hub does it: `render_hub::Hub`
//! names its system parameters, and a view's system is a thin generic shell
//! around a plain function that takes `&mut dyn SpawnModels` or
//! `&mut dyn model_fx::FxLooks`.

use std::collections::BTreeMap;

use asset_odyssey::model::ModelIr;
use asset_odyssey::texture::TextureIr;
use bevy::ecs::system::{SystemParam, SystemParamItem};
use bevy::prelude::*;

use crate::heat_haze::HeatHazeMaterial;
use crate::lights::AreaLight;
use crate::model_fx::{Chunk, FxLooks, ModelFx, Spray};
use crate::scene::{LiveBlades, SharedImages};
use crate::viewer::{BladeSpec, Placed};

/// The rendering hub's services as system parameters. A view's plugin is
/// generic over it, and the run gives it `render_hub::Hub`.
pub trait RenderHub: Send + Sync + 'static {
    /// What spawns models (`SpawnModels`).
    type Models: ModelsParam;
    /// What draws the effect models' materials (`FxLooks`).
    type Looks: LooksParam;
    /// The material the views make and change (`ViewMaterial`).
    type Material: crate::view_material::ViewMaterial;
}

/// A system parameter that spawns models.
pub trait ModelsParam: SystemParam + 'static {
    fn models<'a>(item: &'a mut SystemParamItem<'_, '_, Self>) -> &'a mut dyn SpawnModels;
}

/// A system parameter that draws the effect models' materials.
pub trait LooksParam: SystemParam + 'static {
    fn looks<'a>(item: &'a mut SystemParamItem<'_, '_, Self>) -> &'a mut dyn FxLooks;
}

/// What the models of one batch are spawned as.
#[derive(Clone, Copy, Default)]
pub struct Batch {
    /// Characters, or what they wear and hold: each gets shadow meshes
    /// for its tiles (`Spawner::bakes`).
    pub bakes: bool,
    /// Weapons armed during play, outside the scene's models
    /// (`Spawner::unowned`).
    pub unowned: bool,
    /// A character that came in portions (`crate::arrival`). All its skinned
    /// meshes are among the shared ones (`SharedImages::body_meshes`).
    pub arrived: bool,
    /// Standalone overlay view (`gui_scene`), outside any streamed world cell:
    /// entities receive no `CellMember`, so world cell hiding and teardown
    /// never touch them.
    pub standalone: bool,
}

/// Spawns models: their meshes, materials and images made, their entities
/// spawned.
pub trait SpawnModels {
    /// A spawner of models whose textures are `textures`, lit by `area`. A
    /// texture's image is taken from the area's `shared` images when given.
    fn spawner<'a>(
        &'a mut self,
        textures: (&'a BTreeMap<String, TextureIr>, Option<&'a SharedImages>),
        area: AreaLight,
        batch: Batch,
    ) -> Box<dyn SpawnModel + 'a>;
    /// The images. A system that spawns models holds the only access to
    /// them, so a view adds the images of its own textures here.
    fn images(&mut self) -> &mut Assets<Image>;
    /// The images and the meshes, for a character that comes in portions.
    fn stores(&mut self) -> (&mut Assets<Image>, &mut dyn crate::asset_shelf::Shelf<Mesh>);
    /// Spawns under `parent` the mesh of a GUI scene's emitter, hidden and
    /// with no quads yet, drawn unlit with `texture` as `surface`, `rank`th
    /// in the emitters' order (`OdysseyMaterial::emitted`): the entity and
    /// its mesh.
    fn emitter_mesh(
        &mut self,
        commands: &mut Commands,
        parent: Entity,
        look: (Option<Handle<Image>>, crate::surface::Surface, u32),
    ) -> (Entity, Handle<Mesh>);
}

/// The models of one batch spawned (`SpawnModels::spawner`).
pub trait SpawnModel {
    /// `placed` spawned under `root`, or hung on the node of the model it
    /// hooks onto among `spawned` (the batch's models from the scene's
    /// model `first` on): its root and node entities (`Spawner::placed`).
    fn placed(
        &mut self,
        commands: &mut Commands,
        model: (&Placed, usize, bool),
        at: (Entity, &[Vec<Entity>], usize),
    ) -> (Entity, Vec<Entity>);
    /// `placed` spawned under `parent` at `transform`: its root and node
    /// entities (`Spawner::model`).
    fn model(
        &mut self,
        commands: &mut Commands,
        model: (&Placed, usize, bool),
        at: (Entity, Transform),
    ) -> (Entity, Vec<Entity>);
    /// Lights `specs` as live blades, each from its hilt (`hilt` of its
    /// model's index): the first one's index in `lives`.
    fn live_blades(
        &mut self,
        commands: &mut Commands,
        lives: &mut LiveBlades,
        specs: &[BladeSpec],
        hilt: &dyn Fn(usize) -> Entity,
    ) -> usize;
    /// The sprays of an effect model (`fx`, `ir`, its emitters' `chunks`)
    /// under `parent`, their seeds drawn on from `seed`: a heat haze's with
    /// a material of `hazes`, the others with the main material
    /// (`fx_looks::sprays`).
    fn sprays(
        &mut self,
        commands: &mut Commands,
        model: (&ModelFx, &ModelIr, &BTreeMap<String, Chunk>),
        hazes: &mut Assets<HeatHazeMaterial>,
        parent: Entity,
        seed: &mut u32,
    ) -> Vec<Spray>;
    /// Its flip-books and scrolling materials animated from now on
    /// (`spawn::AnimatedMaterials::adopt`).
    fn animate(&mut self);
}
