//! A module's rooms and placeables as their own data moves them
//! (`viewer::OwnFx`), and what their clips and MDLs key beyond places and
//! turns (`model_fx`): their meshes' alpha and self-illumination, and their
//! emitters' particles (Tatooine's blowing sand, Manaan's birds, the Star
//! Forge's captive Jedi held in their stasis fields, fire pits, steam
//! vents). The particles are drawn under the model's root, in its space,
//! so the room's culling (or a destroyed placeable's hiding) hides them
//! with it; a hidden model's go on being born and dying, but are not drawn.
//!
//! - A room's `animloop…` clips loop together from the scene's start, as
//!   reone's area plays every clip so named (looping, one over the other;
//!   Manaan's swoop track flies its birds by two of them). The
//!   `scriptloopNN` clip a script starts on it (`PlayRoomAnimation`, the
//!   snapshot's `AreaSound::rooms`, each room its own) loops from when it began, over them, in
//!   every module: Peragus's sparks and ship smoke, the Ravager's flames,
//!   the turret's skybox.
//! - A placeable plays the clip its look picks (`sim::look`, its
//!   `ObjectState::state`), as KOTOR's executable plays them (its
//!   `animations.2da` placeable rows): its look's own loop (`default`,
//!   `open`, `close`, `dead`, `on`, `off`, `animloopNN`); a look changed in
//!   play (a script's `PlayAnimation`, the captives drained, a container
//!   opened and closed, a placeable broken by blows) its way there once
//!   first (`way`: `off2on`, `on2off`, `close2open`, `open2close`, `die`),
//!   from the snapshot it changed in; a blow while it is closed (its
//!   `ObjectState::damage` grown) its `damage` once. A look its model has no
//!   loop for is not taken up; where the scene is built, `default` stands
//!   in. Its clips are found through its model's supermodel chain, as the
//!   executable finds them: a "Sitting" placeable (a creature's model, in
//!   `AnimationState` 3) loops its chain's `dead`, the seated pose.
//! - A creature's body (`Plays::Body`) is posed by the cast; the clips the
//!   cast plays on it (`scene::BodyClips`) key its emitters and pass their
//!   `detonate` events from where the frame before left them: the welding
//!   droid's sparks under its `weld`, a war droid's under its `cdie` and
//!   `cdead`. They key its meshes' self-illumination too, and the line it
//!   speaks keys it over them (`scene::Spoken`): a droid's eyes that
//!   flicker as it talks and go dark as it dies. Alpha keyed on a body's
//!   meshes is not shown.
//!
//! The scene of a cell behind a doorway (`doorways`) moves in the same way,
//! by the snapshot of that cell. Its rooms and placeables are drawn there, and
//! its creatures are not, because they have a body in the shown scene.
//!
//! The view's look only. Loops keep the animations' clock (`anim` holds
//! it, the particles with it). A placeable's loop and its changes keep
//! the sim's clock, from when the view first sees the placeable. The
//! particles' randomness is the view's own. A model's ground is not known
//! to its particles, so none bounce [verify].

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use asset_odyssey::anim::AnimationIr;
use asset_odyssey::model::ModelIr;
use bevy::camera::primitives::{Aabb, Frustum};
use bevy::camera::visibility::{NoAutoAabb, NoFrustumCulling};
use bevy::ecs::query::QueryFilter;
use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use bevy::render::camera::MipBias;
use bevy::tasks::ComputeTaskPool;
use console::{AnimationTime, DumpDue, DumpFacts};
use sim::module::ObjectKind;
use sim::{Kind, look};

use crate::material::OdysseyMaterial;
use crate::spawn::{ModelAssets, Spawner};
use kjk_game::doorway_walls::WallsBehind;
use kjk_game::heat_haze::HeatHazeMaterial;
use kjk_game::left_scenes::Left;
use kjk_game::lifecycle_view::SceneCamera;
use kjk_game::model_fx::{self, Lit, Spray};
#[cfg(feature = "probes")]
use kjk_game::probe_kit::{Checks, check, not_installed};
use kjk_game::scene::{
    Animator, BodyClips, CellMember, CellSceneEntry, DormantCell, OwnFxDrawn, OwnFxPosed,
    PrimaryScene, RenderCell, SceneModel, Spoken, StagedModels, animation_seconds, game_to_bevy,
    has_primary_scene, unbound,
};
use kjk_game::sim_host::{PresentedSnapshot, SceneSwap};
use kjk_game::viewer::{LoadedScene, Plays};

/// The most a frame steps the particles: a long frame (a module loading)
/// does not throw them all at once.
const STEP_MAX: f32 = 0.25;

/// How far (metres) past its particles' box an emitter is still drawn.
const CULL_MARGIN: f32 = 0.25;

pub struct OwnFxPlugin;

impl Plugin for OwnFxPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Movers>()
            .init_resource::<BodyClips>()
            .init_resource::<Spoken>()
            .init_resource::<StagedModels>()
            .init_resource::<kjk_game::scene::BodyLights>()
            .configure_sets(
                PostUpdate,
                (OwnFxPosed, OwnFxDrawn)
                    .chain()
                    .run_if(has_primary_scene)
                    .after(kjk_game::play_view::Drawn)
                    .before(bevy::transform::TransformSystems::Propagate),
            )
            .add_systems(
                PostUpdate,
                (
                    (bind, look, pose).chain().in_set(OwnFxPosed),
                    draw.in_set(OwnFxDrawn),
                ),
            );
    }
}

/// An emitter keyed this frame, to be stepped and laid out: its model's
/// effects, its node's place and the camera's axes there, whether a clip
/// detonated it, where its model stands (none for a body, whose particles
/// are always drawn) and whether the model is shown; then whether the
/// camera sees its particles and the mesh they make.
struct Stepping<'a> {
    spray: &'a mut Spray,
    own: &'a kjk_game::viewer::OwnFx,
    space: Mat4,
    facing: (Vec3, Vec3),
    view: Option<model_fx::QuadView>,
    detonated: bool,
    placed_at: Option<bevy::math::Affine3A>,
    shown: bool,
    seen: bool,
    bounds: Option<(Vec3, Vec3)>,
    laid: Option<model_fx::Laid>,
}

impl Stepping<'_> {
    /// `dt` seconds on; laid out unless out of `frustum`: particles out of
    /// the camera's view are neither laid out nor sent to the GPU, go on
    /// living, and are drawn again once the view takes them in.
    fn step(&mut self, dt: f32, frustum: Option<&Frustum>) {
        let (fx, space) = (&self.own.fx, self.space);
        self.spray
            .step(fx, (dt, self.detonated), (space, None), true);
        self.bounds = self.spray.bounds(fx, space);
        self.seen = match (frustum, self.placed_at, self.bounds) {
            (Some(frustum), Some(placed_at), Some((low, high))) => frustum.intersects_obb(
                &Aabb::from_min_max(low - CULL_MARGIN, high + CULL_MARGIN),
                &placed_at,
                true,
                true,
            ),
            _ => true,
        };
        if self.shown && self.seen {
            self.laid =
                (self.spray).build((fx, &self.own.chunks), space, self.facing, self.view, true);
        }
    }
}

/// The models of one scene that move of themselves, which of its `own_fx` were
/// bound, and the next emitter's seed.
struct InScene {
    movers: Vec<Mover>,
    bound: BTreeSet<usize>,
    seed: u32,
}

impl Default for InScene {
    fn default() -> InScene {
        InScene {
            movers: Vec::new(),
            bound: BTreeSet::new(),
            seed: 1,
        }
    }
}

/// The clock that the models were last shown at and how far it went since the
/// frame before. The sim's clock (`sim_ms`) is kept too, for the clips that play
/// on it: a pause stops them, and their `detonate` events with them.
#[derive(Default)]
struct Clocks {
    seconds: Option<f32>,
    dt: f32,
    sim_ms: Option<f64>,
}

/// The models that move of themselves, of every scene that the player sees.
#[derive(Resource, Default)]
struct Movers {
    shown: InScene,
    /// For the hidden scenes that the player left or sees through a doorway.
    elsewhere: Left<InScene>,
    /// The hidden scenes that the player sees through a doorway (`doorways`).
    behind: Vec<RenderCell>,
    clocks: Clocks,
    /// The `SceneSwap::generation` of the shown scene.
    generation: u32,
}

impl Movers {
    fn is_empty(&self) -> bool {
        self.shown.movers.is_empty() && self.behind.is_empty()
    }
}

/// The scenes behind the doorways, with what the snapshots of their cells say.
#[derive(SystemParam)]
struct SeenScenes<'w> {
    walls: Option<Res<'w, WallsBehind>>,
    swap: Option<Res<'w, SceneSwap>>,
}

impl SeenScenes<'_> {
    /// Each hidden scene that is seen, its root and the snapshot of its cell.
    fn scenes<'a>(
        &'a self,
        primary: &'a PrimaryScene,
    ) -> impl Iterator<Item = (&'a CellSceneEntry, Entity, &'a sim::Snapshot)> {
        let walls = self.walls.as_deref().zip(primary.scenes());
        (walls
            .into_iter()
            .flat_map(|(walls, scenes)| walls.scenes(scenes)))
        .map(|(entry, root, behind)| (entry, root, behind.snapshot()))
    }
}

/// A room, placeable or creature's body spawned: which of the scene's
/// `own_fx`, its root and node entities, its clips bound to its nodes (by
/// lowercase name, those that move any), the clips playing this frame, a
/// body's clips' moments the frame before, its animated meshes once found,
/// its emitters, and a placeable's look.
struct Mover {
    fx: usize,
    root: Entity,
    nodes: Vec<Entity>,
    animators: BTreeMap<String, Animator>,
    /// Each clip playing this frame, with its moment, how long ago it began,
    /// and how far the clock it plays on went since the frame before. A
    /// loop that has come round began longer ago than its moment.
    moments: Vec<(Arc<AnimationIr>, f32, f32, f32)>,
    names: Vec<String>,
    /// A body's clips' weights, each over those before it.
    weights: Vec<f32>,
    was: Vec<(Arc<AnimationIr>, f32)>,
    spaces: Vec<Mat4>,
    /// Its model's light nodes' names, lowercase (a body's lights).
    light_nodes: Vec<String>,
    /// A body whose clips change a mesh's self-illumination.
    glows: bool,
    lit: Option<Vec<Lit>>,
    sprays: Vec<Spray>,
    look: Option<Look>,
    last_pose_hash: Option<u64>,
}

impl InScene {
    fn place_again(&mut self, loaded: &LoadedScene) {
        for mover in &mut self.movers {
            if let Some(own) = loaded.own_fx.get(mover.fx) {
                mover.place_again(&loaded.models[own.model].ir);
            }
        }
    }
}

impl Mover {
    /// The scene is shown again after another one. What happened to the model
    /// since then has no way there: it is placed as the next snapshot has it,
    /// and a body's meshes glow as its model (`ir`) has them until a clip
    /// keys them.
    fn place_again(&mut self, ir: &ModelIr) {
        self.was.clear();
        self.last_pose_hash = None;
        if let Some(look) = &mut self.look {
            *look = Look::default();
        }
        if self.glows {
            (self.lit.iter_mut().flatten()).for_each(|lit| lit.reset(ir));
        }
    }
}

/// What a placeable shows as the sim has it: whether a snapshot was seen
/// yet, its look, the loop it holds and the clip on its way there, since
/// when (sim ms; `None` where no sim runs), and the hit points it had lost
/// and when it last lost some.
#[derive(Debug, Default)]
struct Look {
    seen: bool,
    state: u8,
    held: Option<Arc<AnimationIr>>,
    way: Option<Arc<AnimationIr>>,
    since: Option<f64>,
    damage: u16,
    hit: Option<f64>,
}

impl Look {
    /// The look it is placed with where no sim runs (`kjk module`). Its
    /// loop keeps the animations' clock.
    fn place(&mut self, state: u8, clips: &BTreeMap<String, Arc<AnimationIr>>) {
        self.seen = true;
        self.state = state;
        self.held = clips
            .get(&look::clip_name(state))
            .or_else(|| clips.get("default"))
            .cloned();
    }

    /// What the snapshot of `at` (sim ms) says of it: its look and the hit
    /// points it lost. The first snapshot places it. Its loop starts at its
    /// first key from that snapshot, with no way there. This holds after a
    /// load too. A later look its model has no loop for is not taken up. A
    /// change plays its way there first.
    fn see(
        &mut self,
        (state, damage): (u8, u16),
        clips: &BTreeMap<String, Arc<AnimationIr>>,
        at: f64,
    ) -> bool {
        let first = !self.seen;
        let mut changed = false;
        if first {
            self.place(state, clips);
            self.since = Some(at);
        } else if state != self.state
            && let Some(held) = clips.get(&look::clip_name(state))
        {
            self.way = look::way(self.state, state)
                .and_then(|name| clips.get(name))
                .cloned();
            self.since = Some(at);
            self.state = state;
            self.held = Some(held.clone());
            changed = true;
        }
        if damage > self.damage && !first {
            self.hit = Some(at);
            changed = true;
        }
        self.damage = damage;
        changed
    }

    /// The clip it plays, as `Mover::moments` holds it. `now` is the sim's
    /// time in ms and `sim_dt` its step. `seconds` is the animations' clock
    /// and `dt` its step. It plays its way to its look once. While it is
    /// closed, it plays a blow's `damage` once, as the executable does. Then
    /// it plays its look's loop. The loop starts at its first key once the way there has
    /// played, as the executable starts every new animation; Korriban's last
    /// Star Map times its closing to the end of its reveal (issue 1167). A
    /// look placed where no sim runs keeps the animations' clock.
    fn playing(
        &self,
        clips: &BTreeMap<String, Arc<AnimationIr>>,
        (now, sim_dt): (f64, f32),
        (seconds, dt): (f32, f32),
    ) -> Option<(Arc<AnimationIr>, f32, f32, f32)> {
        let after = |since: f64| (((now - since) / 1000.0) as f32).max(0.0);
        let once = |clip: Option<&Arc<AnimationIr>>, since: Option<f64>| {
            let clip = clip?;
            let at = after(since?);
            (at < clip.length).then(|| (clip.clone(), at, at, sim_dt))
        };
        let damage = clips.get("damage").filter(|_| self.state == look::CLOSED);
        once(self.way.as_ref(), self.since)
            .or_else(|| once(damage, self.hit))
            .or_else(|| {
                let clip = self.held.as_ref()?;
                let (elapsed, step) = match self.since {
                    Some(since) => {
                        let way = self.way.as_ref().map_or(0.0, |way| way.length);
                        ((after(since) - way).max(0.0), sim_dt)
                    }
                    None => (seconds, dt),
                };
                Some((
                    clip.clone(),
                    elapsed % clip.length.max(f32::EPSILON),
                    elapsed,
                    step,
                ))
            })
    }

    /// A blow's `damage` clip at its end, once the placeable has taken a
    /// blow: what its emitters are keyed by before the clip it plays now. A
    /// blow's `damage` turns a footlocker's sparks up and back down by its
    /// end. A blow that breaks the footlocker open cuts the clip short, and
    /// its sparks stayed at the rate they had then, falling for good.
    fn after_damage(
        &self,
        clips: &BTreeMap<String, Arc<AnimationIr>>,
    ) -> Option<(Arc<AnimationIr>, f32)> {
        self.hit?;
        let clip = clips.get("damage")?;
        Some((clip.clone(), clip.length))
    }
}

/// Binds each model's clips and spawns its emitters' sprays once its
/// model is spawned: a new scene's from its start, a placeable made in
/// play (`made`, which adds to the scene's `own_fx` unnoticed) as it
/// comes; one whose model left the scene is dropped. A scene that the player
/// comes back to has them already (`left_scenes`). A scene behind a doorway gets
/// them as soon as the player sees it.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn bind(
    primary: PrimaryScene,
    behind: SeenScenes,
    (models, hidden): (
        Query<(Entity, &SceneModel), Without<DormantCell>>,
        Query<(Entity, &SceneModel), With<DormantCell>>,
    ),
    mut movers: ResMut<Movers>,
    mut assets: ModelAssets,
    mut hazes: ResMut<Assets<HeatHazeMaterial>>,
    mut commands: Commands,
    mut last_rev: Local<u64>,
) {
    let Some((primary_cell, loaded)) = primary.cell().zip(primary.get()) else {
        return;
    };
    let movers = &mut *movers;
    let rev = primary.rev();
    let is_new = *last_rev != rev;
    *last_rev = rev;
    if is_new {
        // After a step through a doorway, both scenes go on.
        let swap = behind.swap.as_deref();
        let is_step = swap.is_some_and(|swap| swap.step_since(movers.generation).is_some());
        movers.generation = swap.map_or(0, |swap| swap.generation);
        let left = movers.elsewhere.drawn();
        movers.elsewhere.turn(&mut movers.shown, primary.scenes());
        let was_seen = movers.behind.contains(&primary_cell);
        movers.behind.clear();
        if is_step {
            movers.behind.extend(left);
        }
        if !(is_step && was_seen) {
            movers.shown.place_again(loaded);
            movers.clocks = Clocks::default();
        }
    }
    movers.elsewhere.note(primary.scenes());
    let mut spawning = (&mut assets, &mut *hazes, &mut commands);
    bind_scene(
        &mut movers.shown,
        (primary_cell, loaded),
        &models,
        &mut spawning,
    );
    let was = std::mem::take(&mut movers.behind);
    for (entry, ..) in behind.scenes(&primary) {
        let its = movers.elsewhere.of(entry.cell);
        let is_known = was.contains(&entry.cell);
        if !is_known {
            its.place_again(&entry.scene);
        }
        let had = its.movers.len();
        bind_scene(its, (entry.cell, &entry.scene), &hidden, &mut spawning);
        // The renderer cuts what belongs to another cell at the opening. The
        // sprays of the shown scene say nothing of their cell.
        let new = if is_known && !is_new {
            had.min(its.movers.len())
        } else {
            0
        };
        for spray in its.movers[new..].iter().flat_map(|mover| &mover.sprays) {
            let member = CellMember(entry.cell);
            (spawning.2.entity(spray.entity)).try_insert(member);
        }
        movers.behind.push(entry.cell);
    }
}

/// [`bind`] for one scene, whose list is `movers`.
fn bind_scene<F: QueryFilter>(
    movers: &mut InScene,
    (cell, loaded): (RenderCell, &LoadedScene),
    models: &Query<(Entity, &SceneModel), F>,
    (assets, hazes, commands): &mut (
        &mut ModelAssets,
        &mut Assets<HeatHazeMaterial>,
        &mut Commands,
    ),
) {
    movers.movers.retain(|mover| models.contains(mover.root));
    let ready: Vec<(usize, (Entity, &SceneModel))> = (0..loaded.own_fx.len())
        .filter(|fx| !movers.bound.contains(fx))
        .filter_map(|fx| {
            let model = loaded.own_fx[fx].model;
            Some((
                fx,
                models
                    .iter()
                    .find(|(_, spawned)| spawned.cell == cell && spawned.index == model)?,
            ))
        })
        .collect();
    if ready.is_empty() {
        return;
    }
    // The emitters' textures alone get images of their own.
    let textures: BTreeMap<String, _> = ready
        .iter()
        .flat_map(|(fx, _)| {
            let own = &loaded.own_fx[*fx];
            model_fx::texture_names((&own.fx, &own.chunks))
        })
        .filter_map(|name| Some((name.clone(), loaded.textures.get(name)?.clone())))
        .collect();
    let (images, mut stores) = assets.split();
    let spawner = Spawner::sharing(&textures, loaded.area_light(), images, &loaded.images);
    let area = loaded.area_light();
    let mut seed = movers.seed;
    for (fx, (root, spawned)) in ready {
        movers.bound.insert(fx);
        let own = &loaded.own_fx[fx];
        let placed = &loaded.models[own.model];
        let sprays = crate::fx_looks::sprays(
            (&own.fx, &placed.ir, &own.chunks),
            (&spawner.textures, &loaded.textures, &area),
            &mut stores,
            hazes,
            commands,
            root,
            &mut seed,
        );
        // A clip of length 0 binds too. It is a pose, held while it plays:
        // the Harbinger's room `152har36` lays its broken kolto tank's
        // shards on the floor with its `scriptloop03`.
        let animators = own
            .plays
            .clips()
            .filter_map(|clip| {
                let bound = unbound(&placed.ir, clip)?.bind(&spawned.nodes)?;
                Some((clip.name.to_ascii_lowercase(), bound))
            })
            .collect();
        movers.movers.push(Mover {
            fx,
            root,
            nodes: spawned.nodes.clone(),
            animators,
            moments: Vec::new(),
            names: Vec::new(),
            weights: Vec::new(),
            was: Vec::new(),
            spaces: Vec::new(),
            light_nodes: (placed.ir.lights.iter())
                .map(|light| placed.ir.nodes[light.node].name.to_ascii_lowercase())
                .collect(),
            glows: matches!(own.plays, Plays::Body) && own.fx.animates_glow(&placed.ir),
            lit: None,
            sprays,
            look: matches!(own.plays, Plays::Look { .. }).then(Look::default),
            last_pose_hash: None,
        });
    }
    movers.seed = seed;
}

/// Each placeable's look as the presented snapshot has it; as placed
/// where no sim runs (`kjk module`).
fn look(
    primary: PrimaryScene,
    behind: SeenScenes,
    presented: Option<Res<PresentedSnapshot>>,
    mut movers: ResMut<Movers>,
    mut pose_epoch: Option<ResMut<kjk_game::shadows::PlaceablePoseEpoch>>,
) {
    let Some(loaded) = primary.get() else { return };
    let movers = &mut *movers;
    let Some(presented) = presented else {
        for mover in &mut movers.shown.movers {
            if let (Some(look), Plays::Look { placed, clips, .. }) =
                (&mut mover.look, &loaded.own_fx[mover.fx].plays)
                && !look.seen
            {
                look.place(*placed, clips);
            }
        }
        return;
    };
    movers.shown.look(loaded, presented.0.current(), |model| {
        if let Some(epoch) = pose_epoch.as_deref_mut() {
            epoch.note_changed(model, false);
        }
    });
    for (entry, _, snapshot) in behind.scenes(&primary) {
        let its = movers.elsewhere.of(entry.cell);
        its.look(&entry.scene, snapshot, |_| {});
    }
}

impl InScene {
    /// The looks of the placeables of `loaded` as `current` has them. `changed`
    /// is told the model of each one with another look.
    fn look(
        &mut self,
        loaded: &LoadedScene,
        current: &sim::Snapshot,
        mut changed: impl FnMut(usize),
    ) {
        for mover in &mut self.movers {
            let own = &loaded.own_fx[mover.fx];
            let (Some(look), Plays::Look { object, clips, .. }) = (&mut mover.look, &own.plays)
            else {
                continue;
            };
            let Some(entity) = current
                .entities
                .iter()
                .find(|entity| entity.kind == Kind::Object(ObjectKind::Placeable, *object))
            else {
                continue;
            };
            let state = entity.object.unwrap_or(sim::ObjectState::default());
            if look.see((state.state, state.damage), clips, current.time_ms as f64) {
                changed(own.model);
            }
        }
    }
}

/// The materials `pose` keys, their slots and what scrolls and flips.
type PoseMaterials<'w> = (
    ResMut<'w, Assets<OdysseyMaterial>>,
    Option<ResMut<'w, crate::material::Animated>>,
    Option<ResMut<'w, crate::spawn::AnimatedMaterials>>,
);

/// Poses each model by the clips it plays this frame and keys its meshes'
/// alpha and self-illumination.
#[allow(clippy::too_many_arguments)]
fn pose(
    (time, held): (Res<Time>, Res<AnimationTime>),
    (primary, behind): (PrimaryScene, SeenScenes),
    (presented, bodies, spoken, staged): (
        Option<Res<PresentedSnapshot>>,
        Res<BodyClips>,
        Res<Spoken>,
        Res<StagedModels>,
    ),
    mut movers: ResMut<Movers>,
    mut transforms: Query<&mut Transform>,
    (children, mut mesh_materials): (
        Query<&Children>,
        Query<&mut MeshMaterial3d<OdysseyMaterial>>,
    ),
    (mut materials, mut animated, mut moving): PoseMaterials,
    mut pose_epoch: Option<ResMut<kjk_game::shadows::PlaceablePoseEpoch>>,
) {
    let movers = &mut *movers;
    if movers.is_empty() {
        return;
    }
    let Some(shown_scene) = primary.get() else {
        return;
    };
    let seconds = animation_seconds(&time, &held);
    let clocks = &mut movers.clocks;
    clocks.dt = clocks
        .seconds
        .replace(seconds)
        .map_or(0.0, |was| (seconds - was).clamp(0.0, STEP_MAX));
    // The sim's time between the presented snapshots (ms), and the room
    // clip a script plays.
    let (now, asked) = presented.map_or((0.0, None), |presented| {
        (
            kjk_game::sim_host::view_ms(&presented.0),
            Some(presented.0.current().area_sound.clone()),
        )
    });
    let sim_dt = (clocks.sim_ms.replace(now)).map_or(0.0, |was| {
        (((now - was) / 1000.0) as f32).clamp(0.0, STEP_MAX)
    });
    let dt = clocks.dt;
    let looped = |clip: &Arc<AnimationIr>, elapsed: f32, step: f32| {
        (
            clip.clone(),
            elapsed % clip.length.max(f32::EPSILON),
            elapsed,
            step,
        )
    };
    let shown = (movers.shown.movers.iter_mut()).map(|mover| (mover, shown_scene, asked.as_ref()));
    let seen: Vec<_> = (behind.scenes(&primary))
        .map(|(entry, _, snapshot)| (entry, &snapshot.area_sound))
        .collect();
    let elsewhere = movers.elsewhere.lists();
    let elsewhere = elsewhere.filter_map(|(cell, its)| {
        let (entry, asked) = seen.iter().find(|(entry, _)| entry.cell == cell)?;
        Some((its, *entry, *asked))
    });
    let elsewhere = elsewhere.flat_map(|(its, entry, asked)| {
        (its.movers.iter_mut()).map(move |mover| (mover, &*entry.scene, Some(asked)))
    });
    for (mover, loaded, asked) in shown.chain(elsewhere) {
        // The numbers of the models that others pose are those of the shown scene.
        let is_shown = std::ptr::eq(loaded, shown_scene);
        let own = &loaded.own_fx[mover.fx];
        let ir = &loaded.models[own.model].ir;
        // Each clip's moment; the later ones' keys over the earlier ones'.
        mover.moments.clear();
        match (&own.plays, &mover.look) {
            (
                Plays::Room {
                    loops,
                    scripted,
                    room,
                },
                _,
            ) => {
                // A script's clip loops from when it began, over the loops.
                let script = asked.and_then(|asked| asked.room(*room)).and_then(|asked| {
                    let since = ((now - asked.since_ms as f64).max(0.0) / 1000.0) as f32;
                    Some(looped(scripted.get(&asked.anim)?, since, sim_dt))
                });
                let looping = loops.iter().map(|clip| looped(clip, seconds, dt));
                mover.moments.extend(looping.chain(script));
            }
            (Plays::Look { clips, .. }, Some(look)) => {
                mover
                    .moments
                    .extend(look.playing(clips, (now, sim_dt), (seconds, dt)));
            }
            (Plays::Look { .. }, None) => {}
            // Posed by the cast: only its emitters and its glow are keyed here.
            // Nobody sees the bodies of a scene behind a doorway (`behind`).
            (Plays::Body, _) if !is_shown => {}
            (Plays::Body, _) => {
                let playing = bodies.0.get(&own.model).into_iter().flatten();
                mover.weights.clear();
                for (clip, at, weight) in playing {
                    mover.moments.push((clip.clone(), *at, *at, dt));
                    mover.weights.push(*weight);
                }
            }
        }
        mover.names.resize_with(mover.moments.len(), String::new);
        for (name, (clip, ..)) in mover.names.iter_mut().zip(&mover.moments) {
            name.clear();
            name.push_str(&clip.name);
            name.make_ascii_lowercase();
        }
        if !(is_shown && staged.0.contains(&own.model)) {
            let mut pose_hash = 0xcbf2_9ce4_8422_2325u64;
            let mut posed_placeable = false;
            for ((clip, at, ..), name) in mover.moments.iter().zip(&mover.names) {
                if let Some(animator) = mover.animators.get(name) {
                    animator.pose(*at, &mut transforms);
                    if matches!(own.plays, Plays::Look { .. }) {
                        posed_placeable = true;
                        for b in name.bytes() {
                            pose_hash ^= u64::from(b);
                            pose_hash = pose_hash.wrapping_mul(0x0100_0000_01b3);
                        }
                        if clip.length > 0.0 {
                            pose_hash ^= u64::from(at.to_bits());
                            pose_hash = pose_hash.wrapping_mul(0x0100_0000_01b3);
                        }
                    }
                }
            }
            if is_shown
                && matches!(own.plays, Plays::Look { .. })
                && let Some(epoch) = pose_epoch.as_deref_mut()
            {
                if posed_placeable {
                    let prev = mover.last_pose_hash.replace(pose_hash);
                    if prev.is_some_and(|was| was != pose_hash) {
                        epoch.note_changed(own.model, true);
                    } else {
                        epoch.note_idle(own.model);
                    }
                } else {
                    epoch.note_idle(own.model);
                }
            }
        }
        if mover.lit.is_none() && !matches!(own.plays, Plays::Body) {
            mover.lit = crate::fx_looks::own_materials(
                (&own.fx, ir, &mover.nodes),
                &model_fx::glows(ir, &loaded.textures),
                &children,
                (&mut mesh_materials, &mut materials, moving.as_deref_mut()),
            );
        }
        if mover.lit.is_none() && mover.glows && is_shown {
            mover.lit = crate::fx_looks::glow_materials(
                (&own.fx, ir, &mover.nodes),
                &loaded.textures,
                &children,
                (&mut mesh_materials, &mut materials, moving.as_deref_mut()),
            );
        }
        let body = matches!(own.plays, Plays::Body);
        let line = (spoken.0.as_ref()).filter(|line| is_shown && body && line.body == own.model);
        for lit in mover.lit.iter_mut().flatten() {
            let clips = mover.moments.iter().zip(&mover.names);
            if body {
                for (((_, at, ..), name), weight) in clips.zip(&mover.weights) {
                    lit.blend_glow(&own.fx, name, *at, *weight);
                }
            } else {
                for ((_, at, ..), name) in clips {
                    lit.key(&own.fx, name, *at);
                }
            }
            if let Some(line) = line {
                lit.key_glow(&own.fx, &line.clip.name, line.moments, line.blend);
            }
            crate::fx_looks::show(lit, &mut materials, animated.as_deref_mut());
        }
    }
}

type DrawVisuals<'w> = (
    Option<Res<'w, kjk_game::rolloff::LightingMode>>,
    Option<Res<'w, kjk_game::visual_settings::VisualSettings>>,
    ResMut<'w, DumpFacts>,
    Res<'w, DumpDue>,
);

/// Keys each model's emitters by the clips it plays, steps their particles
/// and draws a shown model's, facing the camera as placed.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn draw(
    (primary, behind, room_light): (
        PrimaryScene,
        SeenScenes,
        kjk_game::particle_light::ParticleLight,
    ),
    mut movers: ResMut<Movers>,
    (transforms, globals): (Query<&Transform>, Query<&GlobalTransform>),
    cameras: Query<(Entity, &Projection, Option<&Camera>, Option<&MipBias>), SceneCamera>,
    mut visibility: Query<(
        &mut Visibility,
        Option<&mut kjk_game::passes::DynamicLegacyBounds>,
        Option<&mut Aabb>,
        Has<NoFrustumCulling>,
        Has<NoAutoAabb>,
    )>,
    mut commands: Commands,
    (mut stores, mut body_lights): (
        crate::quad_list::SprayStores,
        ResMut<kjk_game::scene::BodyLights>,
    ),
    (lighting, visual, mut facts, dump_due): DrawVisuals<'_>,
    replaced: Option<Res<crate::water_falls::ReplacedEmitters>>,
) {
    let modern_water = visual
        .as_deref()
        .map_or_else(kjk_game::render_options::modern_water_enabled, |v| {
            v.modern_water
        });
    let suppress_wave_sprites = lighting.is_some_and(|mode| mode.enhanced()) && modern_water;
    let movers = &mut *movers;
    let Some(shown_scene) = primary.get() else {
        body_lights.set_if_neq(kjk_game::scene::BodyLights(Vec::new()));
        return;
    };
    if movers.is_empty() {
        body_lights.set_if_neq(kjk_game::scene::BodyLights(Vec::new()));
        return;
    }
    let mut carried = Vec::new();
    let dt = movers.clocks.dt;
    // The emitters whose job the water map gives the water system to draw
    // (`EmitterEntry::replace`), hidden under modern water. The water system
    // draws the shown scene alone.
    let shown_water = (shown_scene.area_data.water()).filter(|_| suppress_wave_sprites);
    // The camera's right and up, in the game's space, turned into each
    // model's (a room is only moved; a placeable turned by its bearing).
    let camera = (cameras.iter().next()).and_then(|(camera, projection, cam_comp, mip_bias)| {
        let t = transforms.get(camera).ok()?;
        let vh = cam_comp
            .and_then(|c| {
                c.physical_viewport_size()
                    .or_else(|| c.physical_target_size())
            })
            .map_or(720.0, |s| s.y as f32);
        let bias = mip_bias.map_or(0.0, |b| b.0);
        let cam_world = globals
            .get(camera)
            .ok()
            .map_or(t.translation, GlobalTransform::translation);
        Some((t, projection, cam_world, vh, bias))
    });
    let turn = camera.map_or(Quat::IDENTITY, |(t, ..)| t.rotation);
    // What the camera sees this frame (it is placed already).
    let frustum =
        camera.map(|(t, projection, ..)| projection.compute_frustum(&GlobalTransform::from(*t)));
    let local = |e: Entity| transforms.get(e).ok().map(|t| t.to_matrix());
    // Each emitter's step and mesh, made side by side once its clips have
    // keyed it (`Stepping`).
    let mut stepping: Vec<Stepping> = Vec::new();
    let to_game = game_to_bevy().inverse();
    let shown = (movers.shown.movers.iter_mut()).map(|mover| (mover, shown_scene, to_game));
    let seen: Vec<_> = (behind.scenes(&primary))
        .map(|(entry, root, _)| {
            // A scene behind a doorway is turned to where it is seen.
            let turned = transforms.get(root).map_or(game_to_bevy(), |t| t.rotation);
            (entry, turned.inverse())
        })
        .collect();
    let elsewhere = movers.elsewhere.lists();
    let elsewhere = elsewhere.filter_map(|(cell, its)| {
        let (entry, to_game) = seen.iter().find(|(entry, _)| entry.cell == cell)?;
        Some((its, *entry, *to_game))
    });
    let elsewhere = elsewhere.flat_map(|(its, entry, to_game)| {
        (its.movers.iter_mut()).map(move |mover| (mover, &*entry.scene, to_game))
    });
    for (mover, loaded, to_game) in shown.chain(elsewhere) {
        let is_shown = std::ptr::eq(loaded, shown_scene);
        let own = &loaded.own_fx[mover.fx];
        let placed = &loaded.models[own.model];
        let ir = &placed.ir;
        let body = matches!(own.plays, Plays::Body);
        // A body turns as the cast turns its root.
        let bearing = match body {
            true => transforms
                .get(mover.root)
                .map_or(Quat::IDENTITY, |t| t.rotation),
            false => Quat::from_rotation_z(placed.facing),
        };
        let game = bearing.inverse() * to_game * turn;
        let facing = (game * Vec3::X, game * Vec3::Y);
        // A body's clips pass their events from where the frame before
        // left them (the cast says nothing of how long ago one began). The
        // last of the clips of a name says where that name was.
        let was = |name: &str| {
            (mover.was.iter().rev()).find_map(|(clip, at)| (clip.name == name).then_some(*at))
        };
        let body_detonated = body
            && mover.moments.iter().any(|(clip, at, ..)| {
                was(&clip.name).is_some_and(|from| model_fx::detonates(clip, from, *at))
            });
        let shown = visibility
            .get(mover.root)
            .is_ok_and(|(v, ..)| *v != Visibility::Hidden)
            && (is_shown || !body);
        if body {
            mover.was.clear();
            (mover.was).extend(
                mover
                    .moments
                    .iter()
                    .map(|(clip, at, ..)| (clip.clone(), *at)),
            );
        }
        let room_fx = matches!(own.plays, Plays::Room { .. });
        // The lights of another cell are lit by the renderer of the doorway.
        let is_lamp = is_shown && (shown || room_fx);
        if is_lamp && !ir.lights.is_empty() && (body || !own.fx.lights.is_empty()) {
            // A hidden body or placeable lights nothing; a culled room still
            // emits its animated lights so they do not pop off when reaching
            // into a neighbouring visible room (`pick_lights` culls by reach
            // and room linkage). A creature's body carries all its lights; a
            // room or placeable carries only lights whose colour, radius, or
            // multiplier is animated away from rest.
            let root = transforms
                .get(mover.root)
                .map_or(Mat4::IDENTITY, |t| t.to_matrix());
            let playing: Vec<(&str, f32)> = (mover.names.iter().map(String::as_str))
                .zip(mover.moments.iter().map(|(_, at, ..)| *at))
                .collect();
            let lit = ir.lights.iter().zip(&mover.light_nodes);
            carried.extend(
                lit.filter(|(light, node)| body || own.fx.animates_light(node, light))
                    .map(|(light, node)| {
                        let at =
                            root * model_fx::node_matrix((ir, &mover.nodes), light.node, local);
                        body_light((&own.fx, node), light, &playing, at, !body)
                    })
                    .filter(|light| {
                        light.color_multiplier.truncate() != Vec3::ZERO
                            && light.color_multiplier.w != 0.0
                            && light.position_radius.w > 0.0
                    }),
            );
        }
        mover.spaces.clear();
        mover.spaces.extend(mover.sprays.iter().map(|spray| {
            spray.node.map_or(Mat4::IDENTITY, |node| {
                model_fx::node_matrix((ir, &mover.nodes), node, local)
            })
        }));
        model_fx::aim(
            &mut mover.sprays,
            &mover.spaces,
            (ir, &mover.nodes, Mat4::IDENTITY),
            local,
        );
        if is_shown {
            room_light.light_sprays((&own.fx, &mut mover.sprays, &mover.spaces), &globals, dt);
        }
        // Where the model is, for its particles' boxes: a room's or a
        // placeable's stays put; a body's moves before it is drawn, so its
        // particles are always drawn.
        let placed_at = globals
            .get(mover.root)
            .ok()
            .filter(|_| !body)
            .map(GlobalTransform::affine);
        let after_damage = match (&own.plays, &mover.look) {
            (Plays::Look { clips, .. }, Some(look)) => look.after_damage(clips),
            _ => None,
        }
        .map(|(clip, end)| (clip.name.to_ascii_lowercase(), end));
        let mover_view = camera.and_then(|(_, projection, cam_world, vh, bias)| {
            model_fx::quad_view(
                cam_world,
                projection,
                vh,
                bias,
                globals.get(mover.root).ok(),
            )
        });
        let water_map = shown_water.as_ref().filter(|_| is_shown);
        for (spray, &space) in mover.sprays.iter_mut().zip(&mover.spaces) {
            let emitter = own.fx.emitters.get(spray.emitter);
            // Under modern water, an original wave sprite is hidden. In an
            // area with water data the water map alone says which emitters
            // are hidden (`replace`). Without it, kjk main's own rule, which
            // knows wave sprites by their texture's name, hides them. An
            // emitter a water system draws its own in place of
            // (`water_falls`) is hidden too.
            if (suppress_wave_sprites
                && water_map.is_none()
                && emitter.is_some_and(|emitter| {
                    kjk_game::surface::is_legacy_wave_emitter(&emitter.texture)
                }))
                || replaced
                    .as_deref()
                    .filter(|_| is_shown)
                    .is_some_and(|replaced| {
                        emitter.is_some_and(|emitter| replaced.hides(own.model, &emitter.node))
                    })
                || water_map.is_some_and(|map| {
                    emitter.is_some_and(|emitter| {
                        map.emitter(&emitter.texture)
                            .is_some_and(|entry| entry.replace)
                    })
                })
            {
                if let Ok((mut vis, ..)) = visibility.get_mut(spray.entity)
                    && *vis != Visibility::Hidden
                {
                    *vis = Visibility::Hidden;
                }
                continue;
            }
            // An original wave sprite (a `shore_wave` in the water map) that
            // the map keeps over the new water takes the map's opacity,
            // under Enhanced lighting only.
            spray.opacity = emitter
                .filter(|_| suppress_wave_sprites)
                .and_then(|emitter| water_map?.emitter(&emitter.texture))
                .filter(|entry| entry.role == kjk_game::water_files::EmitterRole::ShoreWave)
                .map_or(1.0, |entry| entry.opacity.clamp(0.0, 1.0));
            let mut detonated = body_detonated;
            if let Some((name, end)) = &after_damage {
                spray.key(&own.fx, name, *end);
            }
            for ((clip, at, elapsed, step), name) in mover.moments.iter().zip(&mover.names) {
                spray.key(&own.fx, name, *at);
                detonated |= !body && model_fx::detonates_over(clip, (*at, *elapsed), *step);
            }
            stepping.push(Stepping {
                spray,
                own,
                space,
                facing,
                view: mover_view,
                detonated,
                placed_at,
                shown,
                seen: true,
                bounds: None,
                laid: None,
            });
        }
    }
    // Stepped and laid out across the compute threads, in about as many
    // runs as there are threads; each touches its own spray alone.
    let pool = ComputeTaskPool::get();
    let run = stepping.len().div_ceil(pool.thread_num().max(1)).max(1);
    pool.scope(|scope| {
        for chunk in stepping.chunks_mut(run) {
            let frustum = frustum.as_ref();
            scope.spawn(async move {
                for one in chunk {
                    one.step(dt, frustum);
                }
            });
        }
    });
    for one in stepping {
        if let Some(laid) = one.laid {
            let (meshes, buffers, materials) = stores.assets();
            if let Some((material, change)) = one.spray.put(laid, (meshes, buffers)) {
                crate::fx_looks::change_spray(materials, material, change);
            }
        }
        let drawn = if one.shown && one.seen && !one.spray.is_empty() {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        };
        let spray_aabb = one
            .bounds
            .map(|(low, high)| Aabb::from_min_max(low - CULL_MARGIN, high + CULL_MARGIN));
        let next_bounds = if drawn == Visibility::Hidden {
            kjk_game::passes::DynamicLegacyBounds::Empty
        } else if let Some(aabb) = spray_aabb {
            kjk_game::passes::DynamicLegacyBounds::Box(aabb)
        } else {
            kjk_game::passes::DynamicLegacyBounds::Unbounded
        };
        if let Ok((mut vis, dyn_bounds, mut existing_aabb, has_no_cull, has_no_auto)) =
            visibility.get_mut(one.spray.entity)
        {
            if *vis != drawn {
                *vis = drawn;
            }
            if let Some(mut dyn_bounds) = dyn_bounds
                && *dyn_bounds != next_bounds
            {
                *dyn_bounds = next_bounds;
            }
            if let Some(aabb) = spray_aabb.filter(|_| one.placed_at.is_some()) {
                match existing_aabb.as_deref_mut() {
                    Some(cur) => {
                        if *cur != aabb {
                            *cur = aabb;
                        }
                    }
                    None => {
                        commands.entity(one.spray.entity).insert(aabb);
                    }
                }
                if !has_no_auto {
                    commands.entity(one.spray.entity).insert(NoAutoAabb);
                }
                if has_no_cull {
                    commands
                        .entity(one.spray.entity)
                        .remove::<NoFrustumCulling>();
                }
            } else if !has_no_cull {
                commands.entity(one.spray.entity).insert(NoFrustumCulling);
            }
        }
    }
    body_lights.set_if_neq(kjk_game::scene::BodyLights(carried));
    if dump_due.0 {
        let lights: Vec<[f32; 4]> = (body_lights.0.iter())
            .map(|light| light.color_multiplier.to_array())
            .collect();
        facts
            .0
            .insert("body_lights".into(), serde_json::json!(lights));
        // Rooms, placeables and bodies, each under its own key.
        let kind = |plays: &Plays| match plays {
            Plays::Room { .. } => "room_fx",
            Plays::Look { .. } => "placeable_fx",
            Plays::Body => "body_fx",
        };
        for key in ["room_fx", "placeable_fx", "body_fx"] {
            let loaded = shown_scene;
            let dumped: Vec<serde_json::Value> = movers
                .shown
                .movers
                .iter()
                .filter(|mover| kind(&loaded.own_fx[mover.fx].plays) == key)
                .map(|mover| {
                    let own = &loaded.own_fx[mover.fx];
                    let mut entry = serde_json::json!({
                        "model": loaded.models[own.model].ir.name,
                        "object": match &own.plays {
                            Plays::Look { object, .. } => Some(object),
                            Plays::Room { .. } | Plays::Body => None,
                        },
                        "clips": own.plays.clips().map(|clip| (&clip.name, clip.length)).collect::<Vec<_>>(),
                        "look": mover.look.as_ref().map(|look| look.state),
                        "playing": mover.moments.iter().map(|(clip, at, ..)| (&clip.name, at)).collect::<Vec<_>>(),
                        "posed": mover.animators.len(),
                        "lit": mover.lit.as_ref().map_or(0, Vec::len),
                        "glow": mover.lit.iter().flatten().map(|lit| lit.light().1).collect::<Vec<_>>(),
                        "emitters": mover.sprays.len(),
                        "particles": mover.sprays.iter().map(Spray::particles).sum::<usize>(),
                        "shown": visibility.get(mover.root).is_ok_and(|(v, ..)| *v != Visibility::Hidden),
                    });
                    if std::env::var_os("KJK_EMITTER_AUDIT").is_some() {
                        let details: Vec<serde_json::Value> = mover
                            .sprays
                            .iter()
                            .filter_map(|spray| {
                                let emitter = own.fx.emitters.get(spray.emitter)?;
                                Some(serde_json::json!({
                                    "texture": emitter.texture,
                                    "blend": format!("{:?}", emitter.blend),
                                    "facing": format!("{:?}", emitter.facing),
                                    "grid": emitter.grid,
                                    "particles": spray.particles(),
                                    "shown": visibility.get(spray.entity).is_ok_and(|(v, ..)| *v != Visibility::Hidden),
                                }))
                            })
                            .collect();
                        entry["emitter_details"] = serde_json::json!(details);
                    }
                    entry
                })
                .collect();
            facts.0.insert(key.into(), serde_json::json!(dumped));
        }
    }
}

/// The room that plays a script's clip, and its number: Peragus's
/// `103pert`, whose `scriptloop01` keys its three puffs' birth rate (none
/// at rest).
#[cfg(feature = "probes")]
const SCRIPTED_ROOM: (&str, &str, u8) = ("103per", "103pert", 1);

/// A script's room clip played in a module's scene, and when a placeable's
/// loop starts.
#[cfg(feature = "probes")]
pub fn probes() -> Checks {
    vec![
        ("script_room_clip_emits", script_room_clip_probe()),
        ("placeable_loop_starts_with_its_look", loop_start_probe()),
    ]
}

/// A placeable's loop starts at its first key when its look changes in
/// play, once the way there has played, and not at the animations' clock
/// (issue 1167). A placeable whose look was already set when the scene was
/// built, after a load too, starts its loop at its first key when the view
/// first sees it. Only a placeable placed where no sim runs keeps the
/// animations' clock. The clips are made up: a 10 s `off2on`, a 3 s `on`
/// and a 40 s `animloop06`, read with the animations' clock at 123 s.
#[cfg(feature = "probes")]
fn loop_start_probe() -> Result<String, String> {
    const UNFOLD: f32 = 10.0;
    const ON: f32 = 3.0;
    const REVEAL: f32 = 40.0;
    const CLOCK: f32 = 123.0;
    let reveal = look::clip_name(look::ANIMLOOP + 5);
    let clip = |name: &str, length: f32| {
        Arc::new(AnimationIr {
            name: name.into(),
            length,
            transition: 0.25,
            root: None,
            tracks: Vec::new(),
            settings: Vec::new(),
            events: Vec::new(),
        })
    };
    let clips: BTreeMap<String, Arc<AnimationIr>> = [
        clip("default", 1.0),
        clip("off2on", UNFOLD),
        clip("on", ON),
        clip(&reveal, REVEAL),
    ]
    .into_iter()
    .map(|clip| (clip.name.clone(), clip))
    .collect();
    let moment = |look: &Look, now: f64| {
        look.playing(&clips, (now, 0.0), (CLOCK, 0.0))
            .map(|(clip, at, ..)| (clip.name.clone(), at))
    };
    let near = |got: &Option<(String, f32)>, name: &str, at: f32| {
        got.as_ref()
            .is_some_and(|(clip, moment)| clip == name && (moment - at).abs() < 0.01)
    };
    // Turned on in play at 1 s: `off2on` to 11 s, then `on`, read at 12 s.
    let mut changed = Look::default();
    changed.see((look::DEFAULT, 0), &clips, 0.0);
    changed.see((look::ON, 0), &clips, 1_000.0);
    let on = moment(&changed, 12_000.0);
    // Then the reveal from 11 s, which has no way there, read at 16 s.
    changed.see((look::ANIMLOOP + 5, 0), &clips, 11_000.0);
    let revealing = moment(&changed, 16_000.0);
    let mut loaded = Look::default();
    loaded.see((look::ANIMLOOP + 5, 0), &clips, 500_000.0);
    let restarted = moment(&loaded, 512_000.0);
    let mut placed = Look::default();
    placed.place(look::ANIMLOOP + 5, &clips);
    let kept = moment(&placed, 16_000.0);
    check(
        near(&on, "on", 1.0)
            && near(&revealing, &reveal, 5.0)
            && near(&restarted, &reveal, 12.0)
            && near(&kept, &reveal, CLOCK % REVEAL),
        format!(
            "on {on:?} (wanted 1 s), the reveal {revealing:?} (wanted 5 s), \
             after a load {restarted:?} (wanted 12 s), with no sim {kept:?} (wanted {:.0} s)",
            CLOCK % REVEAL
        ),
    )
}

/// TSL's `103per` with its rooms and placeables spawned and the sim saying
/// a script plays `scriptloop01` on `103pert` from 0 ms: stepped 2 s at
/// 0.1 s (the sim's clock with it), the room plays the clip and its puffs
/// have particles.
#[cfg(feature = "probes")]
fn script_room_clip_probe() -> Result<String, String> {
    use kjk_game::scene::{Culling, set_primary_scene_world};
    let (module, room, anim) = SCRIPTED_ROOM;
    let discovery = kjk_game::discover();
    if discovery.get(vfs::Game::Kotor2).is_none() {
        return Ok(not_installed(vfs::Game::Kotor2));
    }
    let scene = kjk_game::viewer::load_module(&discovery, "tsl", module)?;
    let mut start = sim::SimWorld::new(sim::WorldConfig::one_seat(), sim::Level::arena())
        .map_err(|why| format!("{why:?}"))?
        .snapshot();
    start.area_sound.play_room(sim::RoomAnim {
        room: sim::room_key(room),
        anim,
        since_ms: 0,
    });
    let presented = |ms: u64| {
        let mut snapshot = start.clone();
        snapshot.time_ms = ms;
        PresentedSnapshot(sim::Presented::new(snapshot), Vec::new())
    };
    let mut app = crate::render_hub::scene_app();
    app.add_plugins(OwnFxPlugin)
        .init_resource::<crate::spawn::SceneTextures>()
        .init_resource::<Culling>()
        .insert_resource(presented(0));
    crate::spawn::add_spawn_systems(&mut app);
    set_primary_scene_world(app.world_mut(), Box::new(scene));
    for step in 0..=20u64 {
        let world = app.world_mut();
        world.resource_mut::<AnimationTime>().0 = Some(step as f32 / 10.0);
        world.insert_resource(presented(step * 100));
        world.resource_mut::<DumpDue>().0 = step == 20;
        app.update();
    }
    let facts = app.world().resource::<DumpFacts>();
    let rooms = facts
        .0
        .get("room_fx")
        .and_then(|rooms| rooms.as_array())
        .ok_or("no room_fx")?;
    let entry = rooms
        .iter()
        .find(|fx| fx["model"] == room)
        .ok_or(format!("no room_fx entry for {room}"))?;
    let scripted = |fx: &serde_json::Value, wanted: &str| {
        fx["playing"].as_array().is_some_and(|clips| {
            clips.iter().any(|played| {
                played[0]
                    .as_str()
                    .is_some_and(|name| name.starts_with(wanted))
            })
        })
    };
    let playing = scripted(entry, &format!("scriptloop{anim:02}"));
    // No other room plays a script's clip.
    let others = rooms
        .iter()
        .filter(|fx| fx["model"] != room && scripted(fx, "scriptloop"))
        .count();
    let particles = entry["particles"].as_u64().unwrap_or(0);
    check(
        playing && particles > 0 && others == 0,
        format!(
            "{room}: playing {}, {} emitters, {particles} particles; {others} other rooms playing a script's clip",
            entry["playing"], entry["emitters"]
        ),
    )
}

/// Light `light` of a body, room, or placeable (its node `node`, lowercase,
/// in `fx`'s model) where `at` (game space, the node's transform) puts it, its
/// colour, radius and multiplier as the last of the clips playing (`playing`,
/// by lowercase name and moment) to key each leaves it, else at rest: the
/// welding droid's `auroralight01` flickering under `weld` or a room's
/// flickering `animloop` lights.
fn body_light(
    (fx, node): (&model_fx::ModelFx, &str),
    light: &asset_odyssey::model::LightIr,
    playing: &[(&str, f32)],
    at: Mat4,
    lit_rooms: bool,
) -> kjk_game::lights::GpuLight {
    use fmt_odyssey::mdl::{
        CONTROLLER_LIGHT_COLOR, CONTROLLER_LIGHT_MULTIPLIER, CONTROLLER_LIGHT_RADIUS,
    };
    let keyed = |kind: u32| {
        (playing.iter().rev()).find_map(|&(clip, at)| fx.light_key((clip, node), kind, at))
    };
    let colour = match keyed(CONTROLLER_LIGHT_COLOR).as_deref() {
        Some(&[r, g, b, ..]) => Vec3::new(r, g, b),
        _ => Vec3::from_array(light.color),
    };
    let first = |kind: u32, rest: f32| keyed(kind).and_then(|v| v.first().copied()).unwrap_or(rest);
    let position = game_to_bevy() * at.transform_point3(Vec3::ZERO);
    let kind = if lit_rooms {
        kjk_game::lights::animated_lamp_kind(light.ambient_only, light.dynamic_type)
    } else {
        kjk_game::lights::lamp_kind(light.ambient_only, light.dynamic_type)
    };
    kjk_game::lights::GpuLight {
        position_radius: position.extend(first(CONTROLLER_LIGHT_RADIUS, light.radius)),
        color_multiplier: colour.extend(first(CONTROLLER_LIGHT_MULTIPLIER, light.multiplier)),
        kind,
        ..Default::default()
    }
}
