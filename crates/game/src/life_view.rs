//! The things of a living area that its people use (`crates/living`): what a
//! clip has in the hands (a wrench, a cup, a hand of cards), and the boxes
//! that lie on the ground between two who carry them. Each thing is a model
//! of the area's mod, `shared/<name>.glb`.

use std::collections::BTreeMap;
use std::f32::consts::FRAC_PI_2;
use std::sync::Arc;
use std::time::Duration;

use asset_odyssey::texture::TextureIr;
use bevy::ecs::system::StaticSystemParam;
use bevy::prelude::*;
use bevy::render::extract_resource::{ExtractResource, ExtractResourcePlugin};
use bevy::tasks::AsyncComputeTaskPool;
use bevy::transform::helper::TransformHelper;
use living::Living;
use living::state::Lies;
use sim::SimId;

use crate::area_data::AreaData;
use crate::fx_model::{Model, Spawned, Spawning};
use crate::heat_haze::HeatHazeMaterial;
use crate::lifecycle::Installer;
use crate::model_spawn::{Batch, RenderHub, SpawnModels};
use crate::scene::{SceneContent, SceneRoot, game_to_bevy};
use crate::script_fx::{Loaded, Read};
use crate::sim_host::{PresentedSnapshot, SceneSwap};

pub struct LifeViewPlugin<H>(std::marker::PhantomData<fn() -> H>);

impl<H> Default for LifeViewPlugin<H> {
    fn default() -> Self {
        LifeViewPlugin(std::marker::PhantomData)
    }
}

impl<H: RenderHub> Plugin for LifeViewPlugin<H> {
    fn build(&self, app: &mut App) {
        app.init_resource::<Crowd>()
            .add_plugins(ExtractResourcePlugin::<Crowd>::default())
            .add_systems(
                PostUpdate,
                crowded.run_if(resource_exists_and_changed::<SceneContent>),
            );
        app.add_systems(
            PostUpdate,
            draw::<H>
                .run_if(resource_exists::<LifeView>)
                .run_if(resource_exists::<PresentedSnapshot>)
                .after(crate::play_view::Drawn)
                .before(bevy::transform::TransformSystems::Propagate),
        );
    }
}

/// Whether the area drawn is a living one. Its crowd stands and sits among the
/// things that they use, so the reflections take a shorter way to the same
/// picture there (`ssr_march.wesl`), as the shadows do
/// (`shadows::ground_planned`). Every other area is drawn as it always was.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq, ExtractResource)]
#[extract_app(bevy::render::RenderApp)]
pub struct Crowd(pub bool);

fn crowded(scene: Res<SceneContent>, mut crowd: ResMut<Crowd>) {
    crowd.set_if_neq(Crowd(scene.0.is_living()));
}

/// What the area's people have in their hands and what their clips let one
/// hear, as they were last drawn (`play_view`).
#[derive(Resource, Clone, Default)]
pub(crate) struct InHands {
    pub living: Option<Arc<Living>>,
    pub held: BTreeMap<(SimId, char), InHand>,
    /// By whom, and which of the area's sounds.
    pub sounds: Vec<(SimId, u8)>,
}

/// A thing in somebody's hand.
#[derive(Clone)]
pub(crate) struct InHand {
    /// Its name in the area's file.
    pub thing: String,
    /// The hand's node, and where the thing is on it.
    pub hand: Entity,
    pub at: Transform,
}

/// What a thing drawn is for.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Use {
    Hand(SimId, char),
    Box(usize),
}

/// The view's state, put in with a session (`install`).
#[derive(Resource, Default)]
pub struct LifeView {
    installer: Option<Arc<Installer>>,
    /// The scene swap its models belong to.
    generation: u32,
    models: BTreeMap<String, Loaded<Read>>,
    drawn: BTreeMap<Use, (String, Spawned)>,
    /// When (ms) each of the area's noises comes again.
    noises: Vec<u64>,
    /// What everybody did when it was last written to the log.
    log: BTreeMap<String, String>,
}

/// A test (`KJK_LIFE_LOG`): what each of the area's people begins to do, and
/// where everybody goes. A film's script can wait for it: after
/// `await /life/kjkl_dock_2 == Lift` that one lifts a box, and after
/// `await /life/seconds >= 200` the area is 200 seconds old.
fn log(
    told: &mut BTreeMap<String, String>,
    facts: &mut console::DumpFacts,
    snapshot: &sim::Snapshot,
    living: &Living,
) {
    static ON: std::sync::LazyLock<bool> =
        std::sync::LazyLock::new(|| std::env::var_os("KJK_LIFE_LOG").is_some());
    if !*ON {
        return;
    }
    let mut life = serde_json::Map::new();
    life.insert("seconds".into(), (snapshot.time_ms / 1000).into());
    for (who, does) in living::state::doings(&snapshot.authority_kv, living) {
        life.insert(who.clone(), does.split(' ').next().into());
        if told.get(&who) != Some(&does) {
            info!("life {:.1} {who}: {does}", snapshot.time_ms as f64 / 1000.0);
            told.insert(who, does);
        }
    }
    facts.0.insert("life".into(), life.into());
    const EVERY_MS: u64 = 500;
    let now = (snapshot.time_ms / EVERY_MS).to_string();
    if told.insert("now".into(), now.clone()) != Some(now) {
        for body in snapshot
            .entities
            .iter()
            .filter(|body| body.fighter.is_some())
        {
            let ([x, y, _], [vx, vy, _]) = (body.position, body.velocity);
            let track = format!("{x:.2} {y:.2} {vx:.2} {vy:.2}");
            let who = format!("track {}", body.id.0);
            if told.get(&who) != Some(&track) {
                info!("{who} {:.1} {track}", snapshot.time_ms as f64 / 1000.0);
                told.insert(who, track);
            }
        }
    }
}

pub fn install(world: &mut World, installer: Option<Arc<Installer>>) {
    world.init_resource::<InHands>();
    world.init_resource::<console::DumpFacts>();
    world.insert_resource(LifeView {
        installer,
        ..LifeView::default()
    });
}

pub(crate) fn uninstall(world: &mut World) {
    world.remove_resource::<LifeView>();
    world.remove_resource::<InHands>();
}

/// A number in [0, 1) for `of` at the time `now`.
fn chance(now: u64, of: u32) -> f32 {
    let mixed = (now ^ (u64::from(of) << 40)).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    ((mixed ^ (mixed >> 29)) >> 40) as f32 / (1u64 << 24) as f32
}

fn one_of(names: &[String], chance: f32) -> Option<&String> {
    names.get((chance * names.len() as f32) as usize)
}

/// The mod's model `name` with its textures.
fn read(installer: &Installer, module: &str, area_data: &AreaData, name: &str) -> Read {
    let mut ir = crate::project_props::one_node(name);
    ir.meshes = (crate::replacement::shared_meshes(area_data, name))
        .inspect_err(|why| warn!("the thing {name} of the area's people is left out: {why}"))
        .ok()?;
    let model = Model::still(ir);
    let resolver = installer.resolver(module).ok()?;
    let textures: BTreeMap<String, TextureIr> =
        crate::viewer::textures(&resolver, [&model.placed]).0;
    Some((Arc::new(model), Arc::new(textures)))
}

/// How high (metres) above where it ends up a thing is that somebody let go
/// of `since` seconds ago, and how far (radians) it is turned: it comes down
/// on one edge, jumps once, and falls back onto the side it lies on. `from`
/// is how high it was, and `turned` how far round (degrees) it ends up.
fn falls(since: f32, [from, turned]: [f32; 2]) -> (f32, f32) {
    /// How fast (metres a second) it jumps, and how far it tips on its edge.
    const JUMPS: f32 = 0.9;
    const TIPS: f32 = 0.16;
    const GRAVITY: f32 = 9.81;
    let turned = turned.to_radians();
    let lands = (2.0 * from / GRAVITY).sqrt();
    let rests = 2.0 * JUMPS / GRAVITY;
    if since < lands {
        let fallen = since / lands;
        return (from * (1.0 - fallen * fallen), (turned + TIPS) * fallen);
    }
    let since = (since - lands).min(rests);
    let up = JUMPS * since - GRAVITY * since * since / 2.0;
    (up, turned + TIPS * (1.0 - since / rests))
}

/// How long (seconds) a tool that somebody let go of topples.
const TOPPLES: f32 = 0.55;

#[allow(clippy::too_many_arguments)]
fn draw<H: RenderHub>(
    mut view: ResMut<LifeView>,
    (mut hands, mut heard, mut heard_at): (
        ResMut<InHands>,
        ResMut<crate::ambience::Heard>,
        ResMut<crate::ambience::HeardAt>,
    ),
    (presented, mut facts): (Res<PresentedSnapshot>, ResMut<console::DumpFacts>),
    (swap, scene): (Res<SceneSwap>, Res<SceneContent>),
    roots: Query<Entity, With<SceneRoot>>,
    mut models: StaticSystemParam<H::Models>,
    mut hazes: ResMut<Assets<HeatHazeMaterial>>,
    mut posing: ParamSet<(TransformHelper, Query<&mut Transform>)>,
    mut visibility: Query<&mut Visibility>,
    mut commands: Commands,
) {
    let view = &mut *view;
    if swap.generation != view.generation {
        view.generation = swap.generation;
        view.models.clear();
        view.noises.clear();
        // Their entities went with the old scene.
        view.drawn.clear();
    }
    let sounds = std::mem::take(&mut hands.sounds);
    let (Some(living), Some(root)) = (&hands.living, roots.iter().next()) else {
        return;
    };
    let now = presented.0.current().time_ms;
    log(&mut view.log, &mut facts, presented.0.current(), living);
    heard
        .0
        .extend(sounds.into_iter().filter_map(|(who, which)| {
            let names = living.area.sounds.values().nth(which.into())?;
            let name = one_of(names, chance(now, who.0))?;
            Some(sim::notice::Sound::new(who.0, name))
        }));
    view.noises.resize(living.area.noises.len(), 0);
    for (which, (noise, next)) in living.area.noises.iter().zip(&mut view.noises).enumerate() {
        if now < *next {
            continue;
        }
        let [least, most] = noise.every;
        let chance = chance(now, which as u32);
        // Those that begin now were not all silent until now.
        let begins = *next == 0 && most > least;
        let wait = if begins {
            most * chance
        } else {
            least + (most - least) * chance
        };
        *next = now + (wait.max(0.1) * 1000.0) as u64;
        if !begins && let Some(name) = one_of(&noise.sounds, chance) {
            heard_at.0.push((name.clone(), noise.at));
        }
    }
    let mut wanted: BTreeMap<Use, (&str, Transform)> = BTreeMap::new();
    {
        let helper = posing.p0();
        for (&(who, side), held) in &hands.held {
            let Some(thing) = living.area.things.get(&held.thing) else {
                continue;
            };
            let Ok(hand) = helper.compute_global_transform(held.hand) else {
                continue;
            };
            let at = Transform::from_rotation(game_to_bevy().inverse())
                * hand.compute_transform()
                * held.at;
            wanted.insert(Use::Hand(who, side), (&thing.model, at));
        }
    }
    let boxes = living::state::boxes_in(&presented.0.current().mod_kv, &living.module);
    for (which, lies) in boxes.into_iter().enumerate() {
        let Some((_, thing)) = living.area.thing(lies.thing) else {
            continue;
        };
        let since = Duration::from_millis(now.saturating_sub(lies.since)).as_secs_f32();
        let is_box = living.area.is_box(lies.thing);
        let (up, tips) = match (lies.lies, thing.falls) {
            (Lies::Stands, _) => (0.0, 0.0),
            (Lies::Fallen, Some(how)) => {
                let (up, tips) = falls(since, how);
                (up + thing.lies, tips)
            }
            // A tool is as long as its model is high: one that was dropped
            // topples and lies on its side.
            (Lies::Fallen, None) => {
                let toppled = (since / TOPPLES).min(1.0).powi(2);
                (thing.lies * toppled, FRAC_PI_2 * toppled)
            }
            (Lies::Put, _) => (thing.lies, if is_box { 0.0 } else { FRAC_PI_2 }),
        };
        let at = Transform::from_translation(Vec3::from_array(lies.at) + Vec3::Z * up)
            .with_rotation(
                Quat::from_rotation_z(lies.yaw.to_radians()) * Quat::from_rotation_y(tips),
            );
        wanted.insert(Use::Box(which), (&thing.model, at));
    }
    let same = |usage: &Use, name: &str| wanted.get(usage).is_some_and(|(now, _)| *now == name);
    let gone: Vec<Use> = (view.drawn.iter())
        .filter(|(usage, (name, _))| !same(usage, name))
        .map(|(usage, _)| *usage)
        .collect();
    for usage in gone {
        if let Some((_, spawned)) = view.drawn.remove(&usage) {
            spawned.despawn(&mut commands);
        }
    }
    let Some(installer) = &view.installer else {
        return;
    };
    let models = <H::Models as crate::model_spawn::ModelsParam>::models(&mut models);
    for (usage, (name, at)) in wanted {
        if let Some((_, spawned)) = view.drawn.get(&usage) {
            if let Ok(mut transform) = posing.p1().get_mut(spawned.root) {
                *transform = at;
            }
            if let Ok(mut seen) = visibility.get_mut(spawned.root) {
                *seen = Visibility::Inherited;
            }
            continue;
        }
        let model = view.models.entry(name.to_string()).or_insert_with(|| {
            let (installer, area_data) = (Arc::clone(installer), Arc::clone(&scene.0.area_data));
            let (module, name) = (swap.level.resources().to_string(), name.to_string());
            Loaded::Loading(
                AsyncComputeTaskPool::get()
                    .spawn(async move { read(&installer, &module, &area_data, &name) }),
            )
        });
        if let Some(Some((model, textures))) = model.poll() {
            let spawned = spawn(
                (model, textures),
                (&mut *models, &mut hazes),
                (&scene, root),
                &mut commands,
            );
            view.drawn.insert(usage, (name.to_string(), spawned));
        }
    }
}

/// A thing under the scene's `root`, lit as the `scene`'s area is, hidden
/// until it is put in its place.
fn spawn(
    (model, textures): (&Model, &BTreeMap<String, TextureIr>),
    (models, hazes): (&mut dyn SpawnModels, &mut Assets<HeatHazeMaterial>),
    (scene, root): (&SceneContent, Entity),
    commands: &mut Commands,
) -> Spawned {
    let mut spawning = Spawning {
        spawner: models.spawner(
            (textures, Some(&scene.0.images)),
            scene.0.area_light(),
            Batch::default(),
        ),
        hazes,
        textures,
        lit: scene.0.lit,
        root,
        seed: 1,
        commands,
    };
    spawning.spawn(model.copy(), true)
}
