//! A model drawn by the clips playing on it, outside the scene's own
//! (`cast`, the rooms): the minigames' things (`minigame_view`) and the
//! scripts' visual effects (`script_fx`). Each is read off the frame
//! (`load`), spawned under the scene's root (`spawn`), posed by its clips
//! each frame (`animate`), and drawn with what its clips key beyond places
//! and turns: its meshes' alpha and self-illumination and its emitters'
//! particles (`effects`, `model_fx`).

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::sync::Arc;

use asset_odyssey::anim::{AnimationIr, sample_orientation, sample_position};
use asset_odyssey::texture::TextureIr;
use bevy::prelude::*;
use bevy::render::storage::ShaderBuffer;
use sim::minigame::Anim;
use vfs::resolver::Resolver;

use crate::heat_haze::HeatHazeMaterial;
use crate::lights::AreaLight;
use crate::material::OdysseyMaterial;
use crate::model_fx::{self, Chunk, Lit, ModelFx, Spray};
use crate::scene::SceneModel;
use crate::spawn::{Spawner, Stores};
use crate::surface::Surface;
use crate::transforms::Transforms;
use crate::viewer::{self, Placed};

/// A model read: its placement, whether it turns with its thing's offset
/// (a minigame's turret), its clips by name (lowercase), and its emitters'
/// chunk models.
pub struct Model {
    pub placed: Placed,
    pub rotating: bool,
    pub clips: BTreeMap<String, Arc<AnimationIr>>,
    pub bound: Arc<BTreeMap<String, Vec<Option<usize>>>>,
    pub fx: Arc<ModelFx>,
    pub chunks: Arc<BTreeMap<String, Chunk>>,
    /// Its lowest point at rest (model space; the swoop's shadow lies on
    /// the track): where its thing's ground is.
    pub floor: f32,
}

impl Model {
    /// Another copy of it, to spawn again (a bolt's pool).
    pub fn copy(&self) -> Model {
        Model {
            placed: Placed::at(self.placed.ir.clone(), [0.0; 3]),
            rotating: self.rotating,
            clips: self.clips.clone(),
            bound: self.bound.clone(),
            fx: self.fx.clone(),
            chunks: self.chunks.clone(),
            floor: self.floor,
        }
    }
}

/// Model `name` read from `resolver`; `None` where the install lacks it.
pub fn load(resolver: &Resolver, name: &str, rotating: bool) -> Option<Model> {
    let ir = viewer::model(resolver, name).ok()??;
    let clips: BTreeMap<String, Arc<AnimationIr>> = ir
        .animations
        .iter()
        .map(|clip| (clip.name.clone(), Arc::new(clip.clone())))
        .collect();
    let bound = clips
        .iter()
        .map(|(name, clip)| (name.clone(), clip.bind(&ir)))
        .collect();
    let fx = viewer::parsed(resolver, name)
        .ok()
        .flatten()
        .map_or_else(ModelFx::default, |model| ModelFx::read(&model));
    let chunks = fx.chunks(resolver);
    let floor = ir
        .meshes
        .iter()
        .flat_map(|mesh| {
            let world = Mat4::from_cols_array_2d(&ir.nodes[mesh.node].world).transpose();
            mesh.positions
                .iter()
                .map(move |p| world.transform_point3(Vec3::from_array(*p)).z)
        })
        .fold(f32::INFINITY, f32::min);
    Some(Model {
        placed: Placed::at(ir, [0.0; 3]),
        rotating,
        clips,
        bound: Arc::new(bound),
        fx: Arc::new(fx),
        chunks: Arc::new(chunks),
        floor: if floor.is_finite() { floor } else { 0.0 },
    })
}

/// The textures `models` draw with, their emitters' and chunks' too.
pub fn textures<'m>(
    resolver: &Resolver,
    models: impl Iterator<Item = &'m Model> + Clone,
) -> BTreeMap<String, TextureIr> {
    let (mut textures, _) = viewer::textures(resolver, models.clone().map(|model| &model.placed));
    for model in models {
        model_fx::add_textures(resolver, (&model.fx, &model.chunks), &mut textures);
    }
    textures
}

/// The names of the textures `model` is drawn with: its meshes' (diffuse
/// and lightmap), its emitters' and their chunks'.
pub fn texture_names(model: &Model) -> impl Iterator<Item = &str> {
    model
        .placed
        .ir
        .meshes
        .iter()
        .flat_map(|mesh| [mesh.texture.as_deref(), mesh.lightmap.as_deref()])
        .flatten()
        .chain(model_fx::texture_names((&model.fx, &model.chunks)).map(String::as_str))
}

/// A model spawned: its root and node entities, its animated meshes once
/// found, its emitters, and what its clips left: the clips played once
/// whose ends have landed (name, when they began), each node's place and
/// turn as last shown, and how far it banks (`minigame_view`'s swoop).
pub struct Spawned {
    pub model: Model,
    pub root: Entity,
    pub nodes: Vec<Entity>,
    pub lit: Option<Vec<Lit>>,
    pub sprays: Vec<Spray>,
    pub ended: Vec<(String, u64)>,
    pub shown: Vec<Option<(Vec3, Quat)>>,
    /// Each node's place and turn as the clips in place of the others last
    /// left them (the hull bar's lost segments stay down).
    pub kept: Vec<(Vec3, Quat)>,
    pub bank: f32,
    /// The clips playing on it this frame: its thing's, and those the
    /// engine plays itself (`engine`: a gun's `fire`, a hit's `damage`, a
    /// spent bolt's `explode`).
    pub anims: Vec<Anim>,
    pub engine: Vec<Anim>,
    /// The nodes whose mesh's texture its TXI makes additive (`blending
    /// additive`), alpha or not.
    pub glows: Vec<usize>,
    /// What its sprays' glowing particles lit as last drawn
    /// (`model_fx::Spray::glow`, `Drawing::effects`).
    pub glowing: Vec<model_fx::Glow>,
    posing: Vec<NodeKeys>,
    spaces: Vec<Mat4>,
    playing: Vec<Playing<'static>>,
    steps: Vec<SprayStep>,
    /// Whether the model was shown when `Drawing::begin_effects` ran.
    /// `step_sprays` reads it after the visibility has changed again.
    shown_now: bool,
}

/// One spray's work for this frame. `Drawing::begin_effects` sets
/// `detonated` and `runs`. `step_sprays` sets `laid` and `glow`, and
/// `Drawing::finish_effects` uses them.
struct SprayStep {
    detonated: bool,
    runs: bool,
    laid: Option<model_fx::Laid>,
    glow: Option<model_fx::Glow>,
}

#[derive(Clone, Copy, Default)]
struct NodeKeys {
    pose: (Vec3, Quat),
    over: (Option<Vec3>, Option<Quat>),
    young: Option<(f32, f32)>,
    scale: Option<f32>,
}

impl Spawned {
    pub fn with_anims(&mut self, run: impl FnOnce(&mut Spawned, &[Anim])) {
        let anims = std::mem::take(&mut self.anims);
        run(self, &anims);
        self.anims = anims;
    }

    /// What its glowing particles light, all its sprays' as one: their
    /// colour on average, weighted by how much of each there is, and how much
    /// there is; none with none. (Where is its drawer's to say: its sprays'
    /// places are each in its own emitter's space.)
    pub fn glow(&self) -> Option<(Vec3, f32)> {
        let weight: f32 = self.glowing.iter().map(|glow| glow.weight).sum();
        let colour: Vec3 = self
            .glowing
            .iter()
            .map(|glow| glow.colour * glow.weight)
            .sum();
        (weight > f32::EPSILON).then(|| (colour / weight, weight))
    }

    /// Made new for another use: no clip's ends, pose, surfaces or
    /// particles carried over from the last.
    pub fn reset(&mut self) {
        self.ended.clear();
        self.shown.fill(None);
        self.kept.clear();
        self.bank = 0.0;
        self.engine.clear();
        self.glowing.clear();
        self.steps.clear();
        let ir = &self.model.placed.ir;
        for lit in self.lit.iter_mut().flatten() {
            lit.reset(ir);
        }
        for spray in &mut self.sprays {
            spray.reset(&self.model.fx);
        }
    }

    /// Hidden whole: its model and its sprays, which hang from the root it
    /// was spawned under. `Drawing::effects` shows the sprays again while
    /// the model shows.
    pub fn hide(&self, visibility: &mut Query<&mut Visibility>) {
        for entity in std::iter::once(self.root).chain(self.sprays.iter().map(|s| s.entity)) {
            if let Ok(mut visible) = visibility.get_mut(entity) {
                *visible = Visibility::Hidden;
            }
        }
    }

    /// Its root and every entity under it gone.
    pub fn despawn(&self, commands: &mut Commands) {
        for spray in &self.sprays {
            commands.entity(spray.entity).despawn();
        }
        commands.entity(self.root).despawn();
    }
}

/// What spawning needs: the spawner (its textures), the model stores, the
/// heat hazes' materials, the textures read, the area's light, whether the
/// scene is lit, the root to spawn under, and the emitters' seeds, drawn
/// on.
pub(crate) struct Spawning<'a, 'w, 's> {
    pub spawner: Spawner<'a>,
    pub stores: Stores<'a>,
    pub hazes: &'a mut Assets<HeatHazeMaterial>,
    pub textures: &'a BTreeMap<String, TextureIr>,
    pub area: AreaLight,
    pub lit: bool,
    pub root: Entity,
    pub seed: u32,
    pub commands: &'a mut Commands<'w, 's>,
}

impl Spawning<'_, '_, '_> {
    /// `model` spawned under the root, hidden if so.
    pub fn spawn(&mut self, model: Model, hidden: bool) -> Spawned {
        let (entity, nodes) = self.spawner.model(
            self.commands,
            &mut self.stores,
            (&model.placed, usize::MAX, !self.lit),
            (self.root, Transform::IDENTITY),
        );
        // Not one of the scene's own models (`cast`, `dialogue_view`).
        self.commands.entity(entity).remove::<SceneModel>();
        if hidden {
            self.commands.entity(entity).insert(Visibility::Hidden);
        }
        let sprays = model_fx::sprays(
            (&model.fx, &model.placed.ir, &model.chunks),
            (&self.spawner.textures, self.textures, &self.area),
            &mut self.stores,
            self.hazes,
            self.commands,
            self.root,
            &mut self.seed,
        );
        // The sprays hang from the root spawned under, not the model's: a
        // model made hidden hides them too, else each of a pool's idle
        // copies' sprays is drawn every frame (`Spawned::hide`).
        if hidden {
            for spray in &sprays {
                self.commands
                    .entity(spray.entity)
                    .insert(Visibility::Hidden);
            }
        }
        let count = model.placed.ir.nodes.len();
        let glows = model_fx::glows(&model.placed.ir, self.textures);
        Spawned {
            model,
            root: entity,
            nodes,
            lit: None,
            sprays,
            ended: Vec::new(),
            shown: vec![None; count],
            kept: Vec::new(),
            bank: 0.0,
            anims: Vec::new(),
            engine: Vec::new(),
            glows,
            glowing: Vec::new(),
            posing: Vec::new(),
            spaces: Vec::new(),
            playing: Vec::new(),
            steps: Vec::new(),
            shown_now: false,
        }
    }
}

/// A clip's moment `seconds` after it began: looping round, `None` once a
/// clip played once is over.
pub fn moment(clip: &AnimationIr, looping: bool, seconds: f32) -> Option<f32> {
    if clip.length <= 0.0 {
        Some(0.0)
    } else if looping {
        Some(seconds % clip.length)
    } else {
        (seconds <= clip.length).then_some(seconds)
    }
}

/// A clip playing on a model: its name and keys, its moment (s) and how
/// long ago it began (s; past the moment once a loop has come round), when
/// it began (ms) and whether it plays over the others.
pub struct Playing<'m> {
    pub name: &'m str,
    pub clip: &'m Arc<AnimationIr>,
    pub at: f32,
    pub elapsed: f32,
    pub since: f64,
    pub overlay: bool,
}

fn clip_named<'m>(model: &'m Model, name: &str) -> Option<(&'m String, &'m Arc<AnimationIr>)> {
    if name.bytes().any(|byte| byte.is_ascii_uppercase()) {
        model.clips.get_key_value(&name.to_ascii_lowercase())
    } else {
        model.clips.get_key_value(name)
    }
}

pub fn plays(model: &Model, anims: &[Anim], now_ms: f64) -> bool {
    playing(model, anims, now_ms).next().is_some()
}

fn playing<'m, 'a>(
    model: &'m Model,
    anims: &'a [Anim],
    now_ms: f64,
) -> impl Iterator<Item = Playing<'m>> + use<'m, 'a> {
    let base = anims
        .iter()
        .rposition(|anim| !anim.overlay && clip_named(model, &anim.name).is_some());
    // Idling when nothing plays in place of the others (or it is over).
    let base_plays = base.is_some_and(|k| {
        let anim = &anims[k];
        clip_named(model, &anim.name).is_some_and(|(_, clip)| {
            let seconds = ((now_ms - anim.since as f64) / 1000.0).max(0.0) as f32;
            moment(clip, anim.looping, seconds).is_some()
        })
    });
    let ready = (!base_plays)
        .then(|| {
            let (name, clip) = model
                .clips
                .iter()
                .find(|(name, _)| name.starts_with("ready"))?;
            let at = moment(clip, true, (now_ms / 1000.0) as f32)?;
            Some(Playing {
                name,
                clip,
                at,
                elapsed: (now_ms / 1000.0) as f32,
                since: 0.0,
                overlay: false,
            })
        })
        .flatten();
    let others = anims.iter().enumerate().filter_map(move |(k, anim)| {
        if !anim.overlay && Some(k) != base {
            return None;
        }
        let (name, clip) = clip_named(model, &anim.name)?;
        let seconds = ((now_ms - anim.since as f64) / 1000.0).max(0.0) as f32;
        let at = moment(clip, anim.looping, seconds)?;
        Some(Playing {
            name,
            clip,
            at,
            elapsed: seconds,
            since: anim.since as f64,
            overlay: anim.overlay,
        })
    });
    ready.into_iter().chain(others)
}

/// The clips played once that have ended since the last frame, at their
/// ends (once; `ended` remembers them): their last keys land on what a
/// model keeps (its alpha, self-illumination and emitters' values) before
/// those of the clips playing.
pub fn ended_since<'m>(
    model: &'m Model,
    anims: &[Anim],
    now_ms: f64,
    ended: &mut Vec<(String, u64)>,
) -> Vec<Playing<'m>> {
    ended.retain(|(name, since)| {
        anims
            .iter()
            .any(|anim| anim.since == *since && anim.name.eq_ignore_ascii_case(name))
    });
    let mut landed = Vec::new();
    for anim in anims.iter().filter(|anim| !anim.looping) {
        let Some((name, clip)) = clip_named(model, &anim.name) else {
            continue;
        };
        let seconds = ((now_ms - anim.since as f64) / 1000.0) as f32;
        let over = moment(clip, false, seconds.max(0.0)).is_none();
        if over && !ended.iter().any(|(n, s)| n == name && *s == anim.since) {
            ended.push((name.clone(), anim.since));
            landed.push(Playing {
                name,
                clip,
                at: clip.length,
                elapsed: clip.length,
                since: anim.since as f64,
                overlay: anim.overlay,
            });
        }
    }
    landed
}

/// Poses a model by the clips playing on it at `now_ms`, `dt` seconds after
/// the last frame, with `turns` (by node, relative to rest: the swoop's
/// bank) on top: the clip in place of the others over where such clips
/// last left each node (rest at first: a clip keys only what it moves, as
/// the turret's hull bar drops a segment a clip), then on each node what
/// the last overlay to key it keys, added (the swoop's camera pulled back by
/// `cDistL` while `camshake` shakes it), and the scale the last of them
/// keys. A node a clip began keying less than its transition ago eases
/// there from where it was last shown.
pub fn animate(
    spawned: &mut Spawned,
    anims: &[Anim],
    (now_ms, dt): (f64, f32),
    turns: Vec<(usize, Quat)>,
    q: &mut Query<&mut Transform>,
) {
    let ir = &spawned.model.placed.ir;
    let rest = |k: usize| {
        let node = &ir.nodes[k];
        let [x, y, z, w] = node.rotation;
        (
            Vec3::from_array(node.translation),
            Quat::from_xyzw(x, y, z, w),
        )
    };
    let count = ir.nodes.len();
    if spawned.kept.len() != count {
        spawned.kept.clear();
        spawned.kept.extend((0..count).map(rest));
    }
    let pose = &mut spawned.kept;
    let keys = &mut spawned.posing;
    keys.clear();
    keys.resize(count, NodeKeys::default());
    for playing in playing(&spawned.model, anims, now_ms) {
        for (node, surface) in spawned
            .model
            .fx
            .surfaces
            .get(playing.name)
            .into_iter()
            .flatten()
        {
            if let Some(scale) = model_fx::sample_alpha(&surface.scale, playing.at) {
                keys[*node].scale = Some(scale);
            }
        }
        let age = ((now_ms - playing.since) / 1000.0) as f32;
        // The nodes the clip poses (`AnimationIr::bind`), each by its keys.
        let bound = match spawned.model.bound.get(playing.name) {
            Some(bound) => Cow::Borrowed(bound.as_slice()),
            None => Cow::Owned(playing.clip.bind(ir)),
        };
        for (k, track) in bound
            .iter()
            .enumerate()
            .filter_map(|(k, track)| Some((k, &playing.clip.tracks[(*track)?])))
        {
            let place = sample_position(&track.positions, playing.at)
                .map(|key| ir.animation_scale * Vec3::from_array(key));
            let turn = sample_orientation(&track.orientations, playing.at)
                .map(|[x, y, z, w]| Quat::from_xyzw(x, y, z, w));
            if place.is_none() && turn.is_none() {
                continue;
            }
            let node = &mut keys[k];
            if playing.overlay {
                node.over.0 = place.or(node.over.0);
                node.over.1 = turn.or(node.over.1);
            } else {
                if let Some(place) = place {
                    pose[k].0 = rest(k).0 + place;
                }
                if let Some(turn) = turn {
                    pose[k].1 = turn;
                }
            }
            if node.young.is_none_or(|(was, _)| age < was) {
                node.young = Some((age, playing.clip.transition));
            }
        }
    }
    for (k, node) in keys.iter_mut().enumerate() {
        node.pose = pose[k];
        if let Some(place) = node.over.0 {
            node.pose.0 += place;
        }
        if let Some(turn) = node.over.1 {
            node.pose.1 = node.pose.1 * rest(k).1.inverse() * turn;
        }
    }
    for (k, turn) in turns {
        keys[k].pose.1 *= turn;
    }
    for (k, node) in keys.iter().enumerate() {
        let (mut place, mut turn) = node.pose;
        if let (Some((age, transition)), Some((was_place, was_turn))) =
            (node.young, spawned.shown[k])
            && age < transition
        {
            let f = (dt / (transition - age + dt).max(f32::EPSILON)).clamp(0.0, 1.0);
            place = was_place.lerp(place, f);
            turn = was_turn.slerp(turn, f);
        }
        spawned.shown[k] = Some((place, turn));
        q.set(spawned.nodes[k], |now| Transform {
            translation: place,
            rotation: turn,
            scale: node.scale.map_or(now.scale, Vec3::splat),
        });
    }
}

/// A node's transform in the model's space, from the posed transforms
/// (`local`: an entity's).
pub fn node_matrix(
    spawned: &Spawned,
    index: usize,
    local: impl Fn(Entity) -> Option<Mat4>,
) -> Mat4 {
    model_fx::node_matrix((&spawned.model.placed.ir, &spawned.nodes), index, local)
}

/// How far a call to `Drawing::sides` got.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SidesSet {
    /// The model's meshes do not stand yet, or no material plugin runs, so
    /// nothing changed.
    Waiting,
    /// The meshes have materials of their own, but at least one of them
    /// found no slot and kept the sides it had.
    Partly,
    /// Every mesh has a material of its own and took the sides.
    All,
}

/// What drawing a model's effects reads and writes.
#[derive(bevy::ecs::system::SystemParam)]
pub struct Drawing<'w, 's> {
    pub transforms: Query<'w, 's, &'static Transform>,
    children: Query<'w, 's, &'static Children>,
    mesh_materials: Query<'w, 's, &'static mut MeshMaterial3d<OdysseyMaterial>>,
    materials: ResMut<'w, Assets<OdysseyMaterial>>,
    animated: Option<ResMut<'w, crate::material::Animated>>,
    moving: Option<ResMut<'w, crate::spawn::AnimatedMaterials>>,
    meshes: ResMut<'w, Assets<Mesh>>,
    buffers: ResMut<'w, Assets<ShaderBuffer>>,
    pub visibility: Query<'w, 's, &'static mut Visibility>,
}

impl Drawing<'_, '_> {
    /// `spawned`'s meshes given materials of their own drawn at `alpha` of
    /// what they were, blended (a co-op race's ghosts, M10); its keyed
    /// meshes made after take theirs from these. Whether its meshes stood
    /// yet: none the frame it is spawned.
    pub fn fade(&mut self, spawned: &Spawned, alpha: f32) -> bool {
        let meshes = meshes_of(spawned, &self.children, &self.mesh_materials);
        for entity in &meshes {
            let Ok(mut handle) = self.mesh_materials.get_mut(*entity) else {
                continue;
            };
            let Some(mut faded) = self.materials.get(&handle.0).cloned() else {
                continue;
            };
            faded.params.tint.w *= alpha;
            if faded.surface.is_opaque() {
                faded.surface = Surface::Blend;
            }
            handle.0 = self.materials.add(faded);
        }
        !meshes.is_empty()
    }

    /// `spawned`'s meshes drawn from both sides. Their front faces are
    /// drawn at `front` times their alpha, and their back faces at `back`
    /// times theirs (`crate::material::GpuAnimated::sides`). On the `first` call
    /// each mesh takes a material of its own, so the other copies of the
    /// model are drawn as before. A mesh whose clips key its alpha already
    /// has a material of its own (`Lit`), and it keeps it, so its clips
    /// must have begun (`begin_effects`) before the first call. A mesh is
    /// drawn from both sides only once its sides are set. Where no material
    /// plugin runs, or no slot is left, the mesh stays as it was, and a
    /// later call sets it. The meshes do not stand on the frame the model
    /// is spawned.
    pub fn sides(&mut self, spawned: &Spawned, first: bool, (front, back): (f32, f32)) -> SidesSet {
        let Some(animated) = self.animated.as_deref_mut() else {
            return SidesSet::Waiting;
        };
        let keyed: Vec<AssetId<OdysseyMaterial>> = if first {
            (spawned.lit.iter().flatten()).map(Lit::material).collect()
        } else {
            Vec::new()
        };
        let meshes = meshes_of(spawned, &self.children, &self.mesh_materials);
        if meshes.is_empty() {
            return SidesSet::Waiting;
        }
        let mut all = true;
        for entity in &meshes {
            let Ok(mut handle) = self.mesh_materials.get_mut(*entity) else {
                continue;
            };
            if first
                && !keyed.contains(&handle.0.id())
                && let Some(material) = self.materials.get(&handle.0).cloned()
            {
                let copy = self.materials.add(material);
                if let Some(moving) = self.moving.as_deref_mut() {
                    moving.copied(&handle.0, &copy);
                }
                handle.0 = copy;
            }
            if !animated.sides(handle.0.id(), (front, back), &mut self.materials) {
                all = false;
            } else if (self.materials.get(&handle.0)).is_some_and(|material| !material.sided)
                && let Some(mut material) = self.materials.get_mut(&handle.0)
            {
                material.culled = false;
                material.sided = true;
            }
        }
        if all { SidesSet::All } else { SidesSet::Partly }
    }

    /// What `spawned`'s clips key beyond places and turns at `now_ms`, `dt`
    /// seconds on, its particles meeting `surfaces`: its animated meshes' alpha and
    /// self-illumination (each given a material of its own once spawned,
    /// kept where the last clip to key them left them: the start lights
    /// stay lit as the count goes on, a thruster's glow from gear to gear),
    /// and its emitters' particles from their nodes. A model gone from view
    /// (a fighter after its `die`) leaves its particles to live out their
    /// lives, none born. `facing`: the camera's right and up, in the game's
    /// space (`facing`).
    pub fn effects(
        &mut self,
        spawned: &mut Spawned,
        surfaces: Option<model_fx::Surfaces>,
        (now_ms, dt): (f64, f32),
        facing: (Vec3, Vec3),
    ) {
        let mut begun = self.begin_effects(spawned, (now_ms, dt));
        step_sprays(&mut begun, surfaces, dt, facing);
        self.finish_effects(begun);
    }

    /// Does the first part of `effects`. It keys the clips on the model's
    /// meshes and emitters, and it finds where each emitter stands.
    pub fn begin_effects<'a>(
        &mut self,
        spawned: &'a mut Spawned,
        (now_ms, dt): (f64, f32),
    ) -> Begun<'a> {
        spawned.with_anims(|spawned, anims| {
            self.begin_effects_of(spawned, anims, (now_ms, dt));
        });
        Begun { spawned }
    }

    fn begin_effects_of(
        &mut self,
        spawned: &mut Spawned,
        anims: &[Anim],
        (now_ms, dt): (f64, f32),
    ) {
        let ended = ended_since(&spawned.model, anims, now_ms, &mut spawned.ended);
        let mut playing = std::mem::take(&mut spawned.playing);
        playing.extend(self::playing(&spawned.model, anims, now_ms));
        let shown = self
            .visibility
            .get(spawned.root)
            .is_ok_and(|v| *v != Visibility::Hidden);
        if spawned.lit.is_none() {
            let model = &spawned.model;
            spawned.lit = model_fx::own_materials(
                (&model.fx, &model.placed.ir, &spawned.nodes),
                &spawned.glows,
                &self.children,
                (
                    &mut self.mesh_materials,
                    &mut self.materials,
                    self.moving.as_deref_mut(),
                ),
            );
        }
        for lit in spawned.lit.iter_mut().flatten() {
            for playing in ended.iter().chain(&playing) {
                lit.key(&spawned.model.fx, playing.name, playing.at);
            }
            lit.show(&mut self.materials, self.animated.as_deref_mut());
        }
        let transforms = &self.transforms;
        let local = |e: Entity| transforms.get(e).ok().map(|t| t.to_matrix());
        let root = local(spawned.root).unwrap_or(Mat4::IDENTITY);
        let mut spaces = std::mem::take(&mut spawned.spaces);
        spaces.clear();
        spaces.extend(spawned.sprays.iter().map(|spray| {
            root * spray
                .node
                .map_or(Mat4::IDENTITY, |node| node_matrix(spawned, node, local))
        }));
        // A lightning emitter's bolts end at its reference node.
        model_fx::aim(
            &mut spawned.sprays,
            &spaces,
            (&spawned.model.placed.ir, &spawned.nodes, root),
            local,
        );
        let fx = &*spawned.model.fx;
        spawned.steps.clear();
        for spray in &mut spawned.sprays {
            let mut detonated = false;
            for playing in &ended {
                spray.key(fx, playing.name, playing.at);
            }
            for playing in &playing {
                spray.key(fx, playing.name, playing.at);
                detonated |=
                    model_fx::detonates_over(playing.clip, (playing.at, playing.elapsed), dt);
            }
            spawned.steps.push(SprayStep {
                detonated: detonated && shown,
                runs: shown || spray.particles() > 0,
                laid: None,
                glow: None,
            });
        }
        spawned.shown_now = shown;
        spawned.spaces = spaces;
        spawned.playing = crate::emptied(playing);
    }

    /// Does the last part of `effects`. It puts each spray's mesh in
    /// place, keeps what its glowing particles light, and shows or hides
    /// the spray.
    pub fn finish_effects(&mut self, Begun { spawned }: Begun) {
        spawned.glowing.clear();
        for (spray, step) in spawned.sprays.iter_mut().zip(&mut spawned.steps) {
            if let Some(laid) = step.laid.take() {
                spray.put(
                    laid,
                    (&mut self.meshes, &mut self.buffers, &mut self.materials),
                );
            }
            spawned.glowing.extend(step.glow.take());
            let drawn = if step.runs && !spray.is_empty() {
                Visibility::Inherited
            } else {
                Visibility::Hidden
            };
            if let Ok(mut visible) = self.visibility.get_mut(spray.entity) {
                visible.set_if_neq(drawn);
            }
        }
    }
}

/// The entities that draw `spawned`'s meshes.
fn meshes_of(
    spawned: &Spawned,
    children: &Query<&Children>,
    mesh_materials: &Query<&mut MeshMaterial3d<OdysseyMaterial>>,
) -> Vec<Entity> {
    (spawned.nodes.iter())
        .filter_map(|node| children.get(*node).ok())
        .flat_map(|kids| kids.iter())
        .filter(|kid| mesh_materials.contains(*kid))
        .collect()
}

/// A model whose effects `Drawing::begin_effects` began this frame. The
/// sprays step in `step_sprays`, which reads and writes nothing but the
/// model, so the sprays of many models can step at the same time on other
/// threads. `Drawing::finish_effects` then takes it.
pub struct Begun<'a> {
    spawned: &'a mut Spawned,
}

impl Begun<'_> {
    pub fn spawned(&self) -> &Spawned {
        self.spawned
    }

    /// Its sprays lit by the room's light at their emitters, `dt` seconds
    /// on (`particle_light`). `globals` says where the entities its sprays
    /// hang from are.
    pub(crate) fn light(
        &mut self,
        room_light: &crate::particle_light::ParticleLight,
        globals: &Query<&GlobalTransform>,
        dt: f32,
    ) {
        let spawned = &mut *self.spawned;
        room_light.light_sprays(
            (&spawned.model.fx, &mut spawned.sprays, &spawned.spaces),
            globals,
            dt,
        );
    }

    pub(crate) fn particles(&self) -> usize {
        (self.spawned.sprays.iter())
            .map(model_fx::Spray::particles)
            .sum()
    }

    pub(crate) fn root(&self) -> Entity {
        self.spawned.root
    }
}

/// Does the middle part of `Drawing::effects`. Each spray's particles move
/// on by `dt` seconds and bounce off `surfaces`. Then the spray lays out
/// its mesh to face the camera (`facing`) and sums up what its glowing
/// particles light. A model gone from view bears no new particles, and its
/// particles live out their lives.
pub(crate) fn step_sprays(
    begun: &mut Begun,
    surfaces: Option<model_fx::Surfaces>,
    dt: f32,
    facing: (Vec3, Vec3),
) {
    step_sprays_viewed(begun, surfaces, dt, facing, None);
}

/// [`step_sprays`] with an optional camera `QuadView` for coarsest-mip sprite trimming.
pub(crate) fn step_sprays_viewed(
    Begun { spawned }: &mut Begun,
    surfaces: Option<model_fx::Surfaces>,
    dt: f32,
    facing: (Vec3, Vec3),
    view: Option<model_fx::QuadView>,
) {
    let (fx, chunks) = (&*spawned.model.fx, &*spawned.model.chunks);
    let shown = spawned.shown_now;
    let sprays = spawned.sprays.iter_mut().zip(&spawned.spaces);
    for ((spray, &space), step) in sprays.zip(&mut spawned.steps) {
        if step.runs {
            spray.step(fx, (dt, step.detonated), (space, surfaces), shown);
        }
        step.laid = spray.build((fx, chunks), space, facing, view, step.runs);
        if step.runs {
            step.glow = spray.glow(fx);
        }
    }
}

/// The camera's right and up in the game's space, from its turn (`cameras`'
/// first; Bevy's axes).
pub fn facing(turn: Quat) -> (Vec3, Vec3) {
    let game = crate::scene::game_to_bevy().inverse() * turn;
    (game * Vec3::X, game * Vec3::Y)
}
