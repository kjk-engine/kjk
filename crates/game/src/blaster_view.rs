//! KOTOR's blaster fire as its executable draws it
//! (`context/artifacts/kotor-blasters/SURVEY.md`), over what the other
//! views ask for each frame (`BlasterShots`):
//!
//! - A bolt: its `ammunitiontypes.2da` row's model (`model0`, a Power
//!   Blast's `model1`) where the bolt is drawn, its +Y along its flight,
//!   playing `travel01` from when it is first shown: the clip's `detonate`
//!   bursts its `zap` (a streak riding with it, `model_fx`), and its light
//!   glows as the clip keys it (lit as it leaves the gun, out by a third of
//!   a second) among the scene's lights (`ShotLights`). A bolt no longer
//!   asked for vanishes with its particles, as the executable deletes its
//!   projectile on arrival (no bolt model has an `impact01`).
//! - A muzzle flash: the row's `muzzleflash` model on the shooter's gun's
//!   muzzle as drawn, following it, along the shot, playing its `impact`
//!   once; smaller before the eyes the camera looks through.
//! - A feat's flash: the `Imp_Impact_Node` model of the feat's row of
//!   `visualeffects.2da` (`FEAT_ROWS`) on the gun the same way.
//! - A tracer (the disruptor, a hitscan): its bolt model drawn flying from
//!   the gun to where the shot ended at `TRACER_SPEED`.
//!
//! Each model is read once a scene, and drawn from a pool of copies made
//! hidden as it is read (`SPARE` of them, more as more show at once), a
//! copy made new for each bolt or flash.

use std::collections::BTreeMap;
use std::sync::Arc;

use asset_odyssey::texture::TextureIr;
use bevy::ecs::system::StaticSystemParam;
use bevy::prelude::*;
use bevy::tasks::AsyncComputeTaskPool;
use fmt_odyssey::mdl;
use sim::SimId;
use sim::combat::specials::Special;
use sim::minigame::Anim;

use crate::cast::Guns;
use crate::fx_model::{self, Drawing, Model, Spawned, Spawning};
use crate::heat_haze::HeatHazeMaterial;
use crate::left_scenes::TakenAlong;
use crate::lifecycle::Installer;
use crate::lifecycle_view::SceneCamera;
use crate::lights::{GpuLight, LIGHT_COMBAT, fight_kind};
use crate::model_spawn::Batch;
use crate::scene::{
    PrimaryScene, RenderOrigin, SceneRoot, game_to_bevy, to_bevy_world, to_game_world,
};
use crate::script_fx::Loaded;
use crate::sim_host::{PresentedSnapshot, SceneSwap, view_ms};
use crate::transforms::Transforms;

/// How fast a tracer is drawn flying (metres a second): a disruptor's
/// bolt, its shot a hitscan, about twice a rifle's bolt.
const TRACER_SPEED: f32 = 120.0;
/// Copies of each model kept at most: the most of one shown at once.
const COPIES: usize = 48;
/// Copies of each model kept idle, made as the model is read and again
/// whenever fewer are free (a frame later): every copy is entities that
/// each frame's visibility, transforms and extraction pass over, so a
/// pool grows only as far as the fire needs.
const SPARE: usize = 4;
/// A bolt's clip in flight, a flash's, a mine's blast (`made::exploded`).
const TRAVEL: &str = "travel01";
pub const IMPACT: &str = "impact";
pub(crate) const ACTIVATE: &str = "activate";
/// How long a flash without its clip is kept (ms).
const FLASH_MS: f64 = 2000.0;
/// The colour controller of a light (reone's controller numbers).
const LIGHT_COLOUR: u32 = 76;
/// The feats' visuals on the gun as their shots leave it (the executable's
/// table): Power Blast's (Improved, Master), Sniper
/// Shot's (its first too), Rapid Shot's (Improved, Multi Shot).
const FEAT_ROWS: [u16; 7] = [4013, 4029, 4038, 4015, 4020, 4022, 4016];

/// The feat's visual a special's shot plays on the gun (`FEAT_ROWS`): none
/// for Power Blast's and Rapid Shot's first.
pub fn feat_row(special: Special) -> Option<u16> {
    match special {
        Special::PowerBlast(2) => Some(4013),
        Special::PowerBlast(3) => Some(4029),
        Special::SniperShot(1) => Some(4038),
        Special::SniperShot(2) => Some(4015),
        Special::SniperShot(3) => Some(4020),
        Special::RapidShot(2) => Some(4022),
        Special::RapidShot(3) => Some(4016),
        _ => None,
    }
}

/// A bolt shown this frame: which (its key stays while it flies), its
/// model, where (game space, metres) and which way it flies.
pub struct BoltShown {
    pub key: (u32, u64),
    pub model: String,
    pub at: Vec3,
    pub way: Vec3,
    /// Its gun's bolt colour (`weapons::Handling::flash_tint`): what its
    /// light shows where its model's light is plain white (KOTOR's ion,
    /// sonic, bowcaster and disruptor bolts), so a blue bolt lights blue.
    pub tint: Vec3,
    /// How far it has flown from the gun, and how far it has left to fly
    /// before it stops (metres).
    pub flown: f32,
    pub left: f32,
}

/// What a flash shows: a model by name, or a feat's row.
pub enum Flashed {
    Model(String),
    Row(u16),
}

/// A flash on `by`'s gun in `hand` (`cast::Guns`) from `ms` (the view's),
/// playing `clip` once: where the gun is not drawn (a mine that went off has
/// none), at `at` (game space, metres); along `way`, `scale` times its
/// size. Cut at `until` (the view's ms), its clip stands at its end, its
/// births over, its particles left to die out (`DIE_OUT_MS`). With a `glow`
/// it lights what is near, that bright, fading over `GLOW_MS`. With `lasts`
/// it stands at its clip's start that long (ms), then is gone. Its particles'
/// colours and its light are `tint`.
pub struct Flash {
    pub by: SimId,
    pub hand: u8,
    pub shows: Flashed,
    pub clip: &'static str,
    pub at: Vec3,
    pub way: Vec3,
    pub ms: f64,
    pub scale: f32,
    pub until: Option<f64>,
    pub glow: f32,
    pub lasts: Option<f64>,
    pub tint: Vec3,
}

/// How long a flash cut short stays for its particles to die out (ms):
/// the longest a feat's flash's live (Rapid Shot's flames, 0.3 s).
const DIE_OUT_MS: f64 = 400.0;
/// How long a flash's light takes to fade (ms) and how far it reaches
/// (metres).
const GLOW_MS: f64 = 90.0;
const GLOW_RADIUS: f32 = 4.0;
/// How far (metres) the light of a flying bolt or tracer reaches along its
/// flight on each side of it. The light shines from that line, so its pool
/// on the floor stretches the way it flies. This is our chosen length,
/// about half a bolt's drawn streak.
const STREAK_HALF: f32 = 0.75;
/// How far apart a light's channels may be for it to count as plain white.
const WHITE_LIGHT_SPREAD: f32 = 0.05;
/// How many times as bright a flying bolt or tracer and a muzzle flash are
/// drawn under the options' Enhanced lighting (`rolloff`). Above 1 they
/// pass white, and bloom spreads a glow around them. These are our chosen
/// values. Under Classic lighting both are 1.
const BOLT_GLOW: f32 = 3.0;
const TRACER_GLOW: f32 = 4.0;
const TRACER_ENHANCED_SCALE: f32 = 1.5;
const FLASH_GLOW: f32 = 2.0;

/// A light that flares and dies at `at` (game space, metres) from `ms` (the
/// view's): `colour` × `strength` reaching `radius` metres, fading as
/// (1 − t)² over `lasts` ms (a bolt's deflection, `combat_fx`). A fight's
/// light (`LIGHT_COMBAT`): the room about it takes it too.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pulse {
    pub at: Vec3,
    pub colour: Vec3,
    pub strength: f32,
    pub radius: f32,
    pub ms: f64,
    pub lasts: f64,
}

impl Pulse {
    /// Its light `now` (the view's ms), none before it starts or once out.
    fn light(&self, now: f64, origin: Option<&RenderOrigin>) -> Option<GpuLight> {
        let t = (now - self.ms) / self.lasts;
        if !(0.0..1.0).contains(&t) {
            return None;
        }
        let left = (1.0 - t as f32).powi(2);
        Some(GpuLight {
            position_radius: to_bevy_world(self.at, origin).extend(self.radius),
            color_multiplier: self.colour.extend(self.strength * left),
            kind: fight_kind(false),
            ..Default::default()
        })
    }
}

/// A tracer from `from` to `to` (game space, metres) from `ms` (the view's).
pub struct Tracer {
    pub model: String,
    pub from: Vec3,
    pub to: Vec3,
    pub ms: f64,
}

/// A feat's row's model held on `by`'s gun in `hand` this frame (`aim_fx`:
/// a charge, an aim), at `at` (game space, metres) along `way`, its clip
/// from when it first was (`since`, the view's ms) and staying `hold_ms`
/// into it if given, else running on; its emitters' reference nodes `reach`
/// metres out along +y if given, else where the model has them; `scale`
/// times its size.
pub struct Held {
    pub by: SimId,
    pub hand: u8,
    pub row: u16,
    pub at: Vec3,
    pub way: Vec3,
    pub since: f64,
    pub hold_ms: Option<f64>,
    pub reach: Option<f32>,
    pub scale: f32,
}

/// What the views asked for since the last frame (`combat_fx`, `shot_fx`,
/// `aim_fx`).
#[derive(Resource, Default)]
pub struct BlasterShots {
    pub bolts: Vec<BoltShown>,
    pub flashes: Vec<Flash>,
    pub tracers: Vec<Tracer>,
    pub held: Vec<Held>,
    pub pulses: Vec<Pulse>,
    /// Per-frame dynamic lights (e.g. moving severed-stump ember glow) emitted
    /// without pulse decay and cleared automatically each frame.
    pub steady: Vec<GpuLight>,
}

/// The bolts' lights shown, in Bevy's space, as of this frame: candidates
/// beside the scene's (`game_render::spawn::pick_lights`).
#[derive(Resource, Default, PartialEq)]
pub struct ShotLights(pub Vec<GpuLight>);

/// A model read: the model, its textures, and its light's colour as its
/// `travel01` keys it (seconds, colour).
struct Read {
    model: Model,
    textures: BTreeMap<String, TextureIr>,
    light: Vec<(f32, Vec3)>,
}

/// A copy of a model, and what it shows: its key, and when it began (the
/// view's ms).
struct Pooled {
    spawned: Spawned,
    shows: Option<(u64, f64)>,
}

/// A flash or tracer in play.
struct Live {
    model: String,
    key: u64,
    kind: LiveKind,
    since: f64,
}

enum LiveKind {
    Flash {
        by: SimId,
        hand: u8,
        clip: &'static str,
        at: Vec3,
        way: Vec3,
        scale: f32,
        until: Option<f64>,
        glow: f32,
        lasts: Option<f64>,
        tint: Vec3,
    },
    Tracer {
        from: Vec3,
        to: Vec3,
    },
}

#[derive(Resource)]
pub struct BlasterView {
    installer: Option<Arc<Installer>>,
    generation: u32,
    /// The feats' rows' models, by row.
    rows: Option<Loaded<BTreeMap<u16, String>>>,
    models: BTreeMap<String, Loaded<Option<Arc<Read>>>>,
    pools: BTreeMap<String, Vec<Pooled>>,
    /// Whether the next frames make more copies (`ActiveScenes::slice`).
    pub(crate) is_making: bool,
    live: Vec<Live>,
    /// The pulses still lit.
    pulses: Vec<Pulse>,
    /// Keys handed to flashes and tracers.
    next: u64,
    drawn_ms: Option<f64>,
    /// Frames bolts, flashes and tracers were shown in, each counted (the
    /// dumps).
    shown: [usize; 3],
}

impl BlasterView {
    /// The shots and flashes go on in the scene after a step through a doorway.
    fn go_on(&mut self, along: &TakenAlong<'_>, commands: &mut Commands) {
        for pooled in self.pools.values_mut().flatten() {
            pooled.spawned.go_on(along, commands);
        }
        let point = |at: &mut Vec3| *at = along.by.transform_point3(*at);
        for live in &mut self.live {
            match &mut live.kind {
                LiveKind::Flash { at, way, .. } => {
                    point(at);
                    *way = along.by.transform_vector3(*way);
                }
                LiveKind::Tracer { from, to } => {
                    point(from);
                    point(to);
                }
            }
        }
        for pulse in &mut self.pulses {
            point(&mut pulse.at);
        }
    }
}

/// A session's blaster fire, its models read from `installer`.
pub fn install(world: &mut World, installer: Option<Arc<Installer>>) {
    world.insert_resource(BlasterView {
        installer,
        generation: 0,
        rows: None,
        models: BTreeMap::new(),
        pools: BTreeMap::new(),
        is_making: false,
        live: Vec::new(),
        pulses: Vec::new(),
        next: 0,
        drawn_ms: None,
        shown: [0; 3],
    });
}

pub(crate) fn uninstall(world: &mut World) {
    world.remove_resource::<BlasterView>();
    if let Some(mut r) = world.get_resource_mut::<BlasterShots>() {
        *r = BlasterShots::default();
    }
    if let Some(mut r) = world.get_resource_mut::<ShotLights>() {
        *r = ShotLights::default();
    }
}

pub struct BlasterViewPlugin<H>(std::marker::PhantomData<fn() -> H>);

impl<H> Default for BlasterViewPlugin<H> {
    fn default() -> Self {
        BlasterViewPlugin(std::marker::PhantomData)
    }
}

impl<H: crate::model_spawn::RenderHub> Plugin for BlasterViewPlugin<H> {
    fn build(&self, app: &mut App) {
        app.init_resource::<BlasterShots>()
            .init_resource::<ShotLights>()
            .add_systems(
                PostUpdate,
                (spawn::<H>, draw::<H>)
                    .chain()
                    .run_if(resource_exists::<BlasterView>)
                    .run_if(resource_exists::<PresentedSnapshot>)
                    .after(crate::fight_effects::FightDrawn)
                    .before(bevy::asset::AssetEventSystems),
            )
            .add_systems(
                PostUpdate,
                forget
                    .run_if(not(resource_exists::<BlasterView>))
                    .after(crate::fight_effects::FightDrawn),
            );
    }
}

/// With nothing to draw them, the asks are dropped.
fn forget(mut shots: ResMut<BlasterShots>) {
    *shots = BlasterShots::default();
}

/// Model `name` read for `module`, with its light's keys.
fn read(installer: &Installer, module: &str, name: &str) -> Option<Arc<Read>> {
    let resolver = installer.resolver_of_place(module).ok()?;
    let model = fx_model::load(&resolver, name, false)?;
    let textures = fx_model::textures(&resolver, std::iter::once(&model));
    let light = crate::viewer::parsed(&resolver, name)
        .ok()
        .flatten()
        .map_or_else(Vec::new, |parsed| light_keys(&parsed));
    Some(Arc::new(Read {
        model,
        textures,
        light,
    }))
}

/// The colour `travel01` keys on the model's first light.
fn light_keys(model: &mdl::Model) -> Vec<(f32, Vec3)> {
    fn find(node: &mdl::Node) -> Option<&mdl::Controller> {
        node.controllers
            .iter()
            .find(|c| c.kind == LIGHT_COLOUR && c.columns == 3 && !c.bezier)
            .or_else(|| node.children.iter().find_map(find))
    }
    let Some(clip) = model
        .animations
        .iter()
        .find(|a| a.name.eq_ignore_ascii_case(TRAVEL))
    else {
        return Vec::new();
    };
    find(&clip.root).map_or_else(Vec::new, |keys| {
        keys.times
            .iter()
            .zip(keys.values.as_chunks::<3>().0)
            .map(|(&t, rgb)| (t, Vec3::from_array(*rgb)))
            .collect()
    })
}

/// The colour `keys` give `at` seconds in (held past the last).
fn colour_at(keys: &[(f32, Vec3)], at: f32) -> Option<Vec3> {
    let after = keys.iter().position(|&(t, _)| t > at);
    match after {
        Some(0) => keys.first().map(|k| k.1),
        Some(k) => {
            let ((t0, c0), (t1, c1)) = (keys[k - 1], keys[k]);
            Some(c0.lerp(c1, (at - t0) / (t1 - t0).max(f32::EPSILON)))
        }
        None => keys.last().map(|k| k.1),
    }
}

/// The feats' rows' `Imp_Impact_Node` models.
pub(crate) fn feat_models(installer: &Installer, module: &str) -> BTreeMap<u16, String> {
    let Some(table) = installer
        .resolver_of_place(module)
        .ok()
        .and_then(|resolver| resolver.two_da("visualeffects"))
    else {
        return BTreeMap::new();
    };
    (0..table.cells.len())
        .filter_map(|row| {
            let label = String::from_utf8_lossy(table.row_labels.get(row)?);
            let id = label.trim().parse::<u16>().ok()?;
            FEAT_ROWS.contains(&id).then_some(())?;
            Some((id, table.resref(row, "imp_impact_node")?))
        })
        .collect()
}

/// Reads the models asked for and makes each one's copies.
#[allow(clippy::too_many_arguments)]
fn spawn<H: crate::model_spawn::RenderHub>(
    view: ResMut<BlasterView>,
    swap: Res<SceneSwap>,
    primary: PrimaryScene,
    shots_kotor: (
        Res<BlasterShots>,
        Option<Res<crate::weapon_sounds::WeaponSounds>>,
    ),
    roots: Query<Entity, With<SceneRoot>>,
    mut models: StaticSystemParam<H::Models>,
    hazes: ResMut<Assets<HeatHazeMaterial>>,
    commands: Commands,
) {
    let models = <H::Models as crate::model_spawn::ModelsParam>::models(&mut models);
    spawn_with(
        view,
        swap,
        primary,
        shots_kotor,
        roots,
        models,
        hazes,
        commands,
    )
}

#[allow(clippy::too_many_arguments)]
fn spawn_with(
    mut view: ResMut<BlasterView>,
    swap: Res<SceneSwap>,
    primary: PrimaryScene,
    (shots, kotor): (
        Res<BlasterShots>,
        Option<Res<crate::weapon_sounds::WeaponSounds>>,
    ),
    roots: Query<Entity, With<SceneRoot>>,
    models: &mut dyn crate::model_spawn::SpawnModels,
    mut hazes: ResMut<Assets<HeatHazeMaterial>>,
    mut commands: Commands,
) {
    let view = &mut *view;
    if let Some(step) = swap.step_since(view.generation)
        && let Some((root, cell)) = roots.iter().next().zip(primary.cell())
    {
        view.generation = swap.generation;
        view.go_on(&TakenAlong::new(step, (root, cell), None), &mut commands);
    }
    if swap.generation != view.generation {
        // Their copies went with the old scene.
        view.generation = swap.generation;
        view.rows = None;
        let models = std::mem::take(&mut view.models);
        let pools = std::mem::take(&mut view.pools);
        // Their pictures and meshes take milliseconds to drop.
        crate::stream_loader::drop_off_thread((models, pools));
        view.live.clear();
        view.pulses.clear();
        view.drawn_ms = None;
    }
    let Some(installer) = view.installer.clone() else {
        return;
    };
    let module = swap.level.resources().to_string();
    let rows = view.rows.get_or_insert_with(|| {
        let (installer, module) = (installer.clone(), module.clone());
        Loaded::Loading(
            AsyncComputeTaskPool::get().spawn(async move { feat_models(&installer, &module) }),
        )
    });
    let rows = rows.poll().cloned().unwrap_or_else(BTreeMap::new);
    let named = |shows: &Flashed| match shows {
        Flashed::Model(name) => Some(name.clone()),
        Flashed::Row(row) => rows.get(row).cloned(),
    };
    // Every blaster's, feat's and mine's model read as the scene comes, so
    // the first shot or blast shows (and what is asked for that is not
    // among them).
    let mines = swap
        .level
        .module()
        .into_iter()
        .flat_map(|module| &module.traps);
    let wanted: Vec<String> = (kotor.iter().flat_map(|kotor| kotor.blaster_models()))
        .chain(rows.values().cloned())
        .chain(
            mines
                .filter(|row| !row.model.is_empty())
                .map(|row| row.model.clone()),
        )
        .chain(shots.bolts.iter().map(|bolt| bolt.model.clone()))
        .chain(shots.flashes.iter().filter_map(|flash| named(&flash.shows)))
        .chain(shots.tracers.iter().map(|tracer| tracer.model.clone()))
        .collect();
    crate::script_fx::ask_for(&mut view.models, wanted, (&installer, &module), read);
    let Some(root) = roots.iter().next() else {
        return;
    };
    let Some((scenes, scene)) = primary.scenes().zip(primary.get()) else {
        return;
    };
    let mut slice = scenes.slice();
    view.is_making = false;
    for (name, model) in &mut view.models {
        let Some(Some(read)) = model.poll() else {
            continue;
        };
        let copies = view.pools.entry(name.clone()).or_default();
        let idle = copies.iter().filter(|copy| copy.shows.is_none()).count();
        let more = SPARE.saturating_sub(idle).min(COPIES - copies.len());
        if more == 0 {
            continue;
        }
        if !slice.has_room() {
            view.is_making = true;
            break;
        }
        let mut spawning = Spawning {
            spawner: models.spawner(
                (&read.textures, Some(&scene.images)),
                scene.area_light(),
                Batch::default(),
            ),
            hazes: &mut hazes,
            textures: &read.textures,
            lit: scene.lit,
            root,
            // Each batch's emitters seeded on from the copies before it.
            seed: 0x5eed ^ (copies.len() as u32).wrapping_mul(0x9e37_79b9),
            commands: &mut commands,
        };
        copies.extend((0..more).map(|_| Pooled {
            spawned: spawning.spawn(read.model.copy(), true),
            shows: None,
        }));
        slice.end_part();
    }
}

/// One thing to show this frame in a copy of `model`: its key, where,
/// which way, how big, its clip, when it began (the view's ms), how far
/// into the clip it stays (ms), when it began at the latest (a flash cut
/// short: its clip at its end), and how far past its emitters their
/// reference nodes stand instead (metres).
struct Shown {
    model: String,
    key: u64,
    at: Vec3,
    way: Vec3,
    scale: f32,
    clip: &'static str,
    since: f64,
    hold_ms: Option<f64>,
    ended_by: Option<f64>,
    reach: Option<f32>,
    tint: Vec3,
    /// The colour its model's light takes where that light is white.
    light: Vec3,
    /// The line its light lights from (a flying bolt's or tracer's). `None`
    /// for a light at a point.
    line: Option<Line>,
    /// Initial flight speed (m/s) along `way` so `Motion_Blur` emitters streak
    /// on their very first frame.
    speed: Option<f32>,
}

/// The line a flying shot's light lights from. It runs along `way` (game
/// space, a unit direction) from `back` metres behind the shot to `ahead`
/// metres in front of it. Each end is at most `STREAK_HALF` from the shot.
/// The line never reaches behind the gun it left or past where it stops, so
/// it does not light the far side of a wall it is about to hit.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Line {
    way: Vec3,
    back: f32,
    ahead: f32,
}

impl Line {
    /// A shot's line along `way`, `flown` metres from its start and `left`
    /// metres from its end.
    fn of(way: Vec3, flown: f32, left: f32) -> Line {
        Line {
            way: way.normalize_or_zero(),
            back: STREAK_HALF.min(flown.max(0.0)),
            ahead: STREAK_HALF.min(left.max(0.0)),
        }
    }
}

/// One thing placed this frame whose model's light may shine. It holds the
/// model and the copy shown, where it is (game space), when its clip began
/// (the view's ms), the colour its white light takes, and the line it
/// lights from.
struct Placing {
    model: String,
    copy: usize,
    at: Vec3,
    since: f64,
    white_as: Vec3,
    line: Option<Line>,
}

/// The copy of `copies` to show `key` in: the one that showed it last,
/// else a free one, else the one showing the oldest.
fn pick(copies: &[Pooled], taken: &[bool], key: u64) -> Option<usize> {
    let open = |k: &usize| !taken[*k];
    let mine = (0..copies.len())
        .filter(open)
        .find(|&k| copies[k].shows.is_some_and(|(shown, _)| shown == key));
    mine.or_else(|| {
        (0..copies.len())
            .filter(open)
            .find(|&k| copies[k].shows.is_none())
    })
    .or_else(|| {
        (0..copies.len()).filter(open).min_by(|&a, &b| {
            let since = |k: usize| copies[k].shows.map_or(f64::MIN, |(_, since)| since);
            since(a).total_cmp(&since(b))
        })
    })
}

/// Shows what was asked for in the models' copies and draws them; their
/// lights join the scene's.
#[allow(clippy::too_many_arguments)]
fn draw<H: crate::model_spawn::RenderHub>(
    view: ResMut<BlasterView>,
    shots: ResMut<BlasterShots>,
    presented: Res<PresentedSnapshot>,
    guns_places: (Res<Guns>, Query<&GlobalTransform>),
    cameras: Query<Entity, SceneCamera>,
    posing: ParamSet<(Query<&mut Transform>, Drawing)>,
    mut looks: StaticSystemParam<H::Looks>,
    lights_facts: (ResMut<ShotLights>, ResMut<console::DumpFacts>),
    lighting_origin: (
        Option<Res<crate::rolloff::LightingMode>>,
        Option<Res<RenderOrigin>>,
    ),
) {
    let looks = <H::Looks as crate::model_spawn::LooksParam>::looks(&mut looks);
    draw_with(
        view,
        shots,
        presented,
        guns_places,
        cameras,
        posing,
        looks,
        lights_facts,
        lighting_origin,
    )
}

#[allow(clippy::too_many_arguments)]
fn draw_with(
    mut view: ResMut<BlasterView>,
    mut shots: ResMut<BlasterShots>,
    presented: Res<PresentedSnapshot>,
    (guns, places): (Res<Guns>, Query<&GlobalTransform>),
    cameras: Query<Entity, SceneCamera>,
    mut posing: ParamSet<(Query<&mut Transform>, Drawing)>,
    looks: &mut dyn crate::model_fx::FxLooks,
    (mut lights, mut facts): (ResMut<ShotLights>, ResMut<console::DumpFacts>),
    (lighting, origin): (
        Option<Res<crate::rolloff::LightingMode>>,
        Option<Res<RenderOrigin>>,
    ),
) {
    let view = &mut *view;
    let shots = std::mem::take(&mut *shots);
    let enhanced = lighting.is_some_and(|lighting| lighting.enhanced());
    let bolt_glow = if enhanced { BOLT_GLOW } else { 1.0 };
    let flash_glow = if enhanced { FLASH_GLOW } else { 1.0 };
    let now = view_ms(&presented.0);
    let dt = view
        .drawn_ms
        .replace(now)
        .filter(|was| *was <= now)
        .map_or(0.0, |was| ((now - was) / 1000.0) as f32);
    let rows = match &view.rows {
        Some(Loaded::Ready(rows)) => rows.clone(),
        _ => BTreeMap::new(),
    };
    // The new flashes and tracers join those in play. A feat's visual shows
    // once on a gun: the next shot's starts it over (Rapid Shot's flames),
    // never a second copy over the first.
    for flash in shots.flashes {
        let feat = matches!(flash.shows, Flashed::Row(_));
        let model = match flash.shows {
            Flashed::Model(name) => Some(name),
            Flashed::Row(row) => rows.get(&row).cloned(),
        };
        let Some(model) = model else { continue };
        if feat {
            view.live.retain(|live| {
                !(live.model == model
                    && matches!(live.kind, LiveKind::Flash { by, hand, .. }
                        if by == flash.by && hand == flash.hand))
            });
        }
        view.next += 1;
        view.live.push(Live {
            model,
            key: view.next,
            kind: LiveKind::Flash {
                by: flash.by,
                hand: flash.hand,
                clip: flash.clip,
                at: flash.at,
                way: flash.way,
                scale: flash.scale,
                until: flash.until,
                glow: flash.glow,
                lasts: flash.lasts,
                tint: flash.tint,
            },
            since: flash.ms,
        });
    }
    for tracer in shots.tracers {
        view.next += 1;
        view.live.push(Live {
            model: tracer.model,
            key: view.next,
            kind: LiveKind::Tracer {
                from: tracer.from,
                to: tracer.to,
            },
            since: tracer.ms,
        });
    }
    let models = &view.models;
    let clip_ms = |model: &str, clip: &str| match models.get(model) {
        Some(Loaded::Ready(Some(read))) => read
            .model
            .clips
            .get(clip)
            .map_or(FLASH_MS, |clip| f64::from(clip.length) * 1000.0),
        _ => FLASH_MS,
    };
    let origin_ref = origin.as_deref();
    let muzzle = |by: SimId, hand: u8| {
        let guns = guns.0.get(&by)?;
        let (root, muzzle) = guns[usize::from(hand.min(1))].or(guns[0])?;
        let place = places.get(root).ok()?;
        Some(to_game_world(place.transform_point(muzzle), origin_ref))
    };
    let mut shown: Vec<Shown> = shots
        .bolts
        .into_iter()
        .map(|bolt| Shown {
            key: u64::from(bolt.key.0) << 40 ^ bolt.key.1,
            model: bolt.model,
            at: bolt.at,
            way: bolt.way,
            scale: 1.0,
            clip: TRAVEL,
            since: now,
            hold_ms: None,
            ended_by: None,
            reach: None,
            tint: Vec3::splat(bolt_glow),
            light: bolt.tint,
            line: Some(Line::of(bolt.way, bolt.flown, bolt.left)),
            speed: None,
        })
        .collect();
    let mut counts = [shown.len(), 0, 0];
    // Held models keyed apart from the bolts and the flashes, by gunner,
    // hand and row.
    shown.extend(shots.held.into_iter().filter_map(|held| {
        Some(Shown {
            model: rows.get(&held.row)?.clone(),
            key: 3 << 62
                | u64::from(held.by.0) << 20
                | u64::from(held.hand) << 16
                | u64::from(held.row),
            at: held.at,
            way: held.way,
            scale: held.scale,
            clip: IMPACT,
            since: held.since,
            hold_ms: held.hold_ms,
            ended_by: None,
            reach: held.reach,
            tint: Vec3::ONE,
            light: Vec3::ONE,
            line: None,
            speed: None,
        })
    }));
    // A flash lasts its clip, one cut short until its particles die out; a
    // tracer until it reaches its end.
    view.live.retain(|live| match live.kind {
        LiveKind::Flash {
            clip, until, lasts, ..
        } => {
            let end = live.since + lasts.unwrap_or_else(|| clip_ms(&live.model, clip));
            now < until.map_or(end, |until| end.min(until + DIE_OUT_MS))
        }
        LiveKind::Tracer { from, to } => {
            let flown = (now - live.since) as f32 / 1000.0 * TRACER_SPEED;
            flown < from.distance(to)
        }
    });
    view.pulses.extend(shots.pulses);
    view.pulses.retain(|pulse| now < pulse.ms + pulse.lasts);
    let mut lit: Vec<GpuLight> = view
        .pulses
        .iter()
        .filter_map(|pulse| pulse.light(now, origin_ref))
        .collect();
    lit.extend(shots.steady);
    for live in view.live.iter().filter(|live| live.since <= now) {
        // Flashes and tracers keyed apart from the bolts.
        let key = live.key | 1 << 63;
        shown.push(match live.kind {
            LiveKind::Flash {
                by,
                hand,
                clip,
                at,
                way,
                scale,
                until,
                glow,
                lasts,
                tint,
            } => {
                counts[1] += 1;
                let at = muzzle(by, hand).unwrap_or(at);
                let fading = 1.0 - (now - live.since) / GLOW_MS;
                if glow > 0.0 && fading > 0.0 {
                    lit.push(GpuLight {
                        position_radius: to_bevy_world(at, origin_ref).extend(GLOW_RADIUS),
                        color_multiplier: tint.extend(glow * fading as f32),
                        // Ambient: at the muzzle, it would only graze the gun.
                        kind: fight_kind(true),
                        ..Default::default()
                    });
                }
                Shown {
                    model: live.model.clone(),
                    key,
                    at,
                    way,
                    scale,
                    clip,
                    since: live.since,
                    hold_ms: lasts.map(|_| 0.0),
                    // Cut: its clip at its end from then on.
                    ended_by: until
                        .filter(|until| now >= *until)
                        .map(|_| now - clip_ms(&live.model, clip)),
                    // Its line folded: a feat's sight is drawn by the aim
                    // (`aim_fx`), never by a flash.
                    reach: Some(0.0),
                    // A muzzle flash glows. A feat's visual (no light of
                    // its own) is drawn as it is.
                    tint: tint * if glow > 0.0 { flash_glow } else { 1.0 },
                    light: Vec3::ONE,
                    line: None,
                    speed: None,
                }
            }
            LiveKind::Tracer { from, to } => {
                counts[2] += 1;
                let flown = (now - live.since) as f32 / 1000.0 * TRACER_SPEED;
                let way = (to - from).normalize_or(Vec3::Y);
                Shown {
                    model: live.model.clone(),
                    key,
                    at: from + way * flown,
                    way,
                    scale: if enhanced { TRACER_ENHANCED_SCALE } else { 1.0 },
                    clip: TRAVEL,
                    since: live.since,
                    hold_ms: None,
                    ended_by: None,
                    reach: None,
                    tint: Vec3::splat(if enhanced { TRACER_GLOW } else { 1.0 }),
                    light: Vec3::ONE,
                    line: Some(Line::of(way, flown, from.distance(to) - flown)),
                    speed: Some(TRACER_SPEED),
                }
            }
        });
    }
    for (count, seen) in counts.iter().zip(&mut view.shown) {
        *seen += count;
    }
    // Each in the copy that showed it last, else a free one, else the
    // oldest; made new for a new key, placed and posed.
    let mut placed: Vec<Placing> = Vec::new();
    let mut used: BTreeMap<String, Vec<bool>> = BTreeMap::new();
    {
        let mut transforms = posing.p0();
        for item in shown {
            let Some(copies) = view.pools.get_mut(&item.model) else {
                continue;
            };
            let taken = used
                .entry(item.model.clone())
                .or_insert_with(|| vec![false; copies.len()]);
            let Some(k) = pick(copies, taken, item.key) else {
                continue;
            };
            taken[k] = true;
            let pooled = &mut copies[k];
            // A hold begun again (a charge right after one let go, its
            // flares still dying on the same gun) starts its clip over.
            let new = pooled.shows.is_none_or(|(key, since)| {
                key != item.key || item.hold_ms.is_some() && item.since > since
            });
            if new {
                pooled.spawned.reset();
                pooled.shows = Some((item.key, item.since));
            }
            let since = pooled.shows.map_or(now, |(_, since)| since);
            let since = item.hold_ms.map_or(since, |hold| since.max(now - hold));
            let since = item.ended_by.map_or(since, |most| since.min(most));
            let copy = &mut pooled.spawned;
            let shown = Transform::from_translation(item.at)
                .with_rotation(crate::minigame_view::heading(item.way))
                .with_scale(Vec3::splat(item.scale));
            transforms.set(copy.root, |_| shown);
            copy.anims = vec![Anim {
                name: item.clip.to_string(),
                looping: false,
                overlay: false,
                since: since as u64,
            }];
            let anims = copy.anims.clone();
            fx_model::animate(copy, &anims, (now, dt), Vec::new(), &mut transforms);
            // Its particles as small as it is shown (an own flash before the
            // eyes).
            for spray in &mut copy.sprays {
                spray.grow(item.scale);
                spray.tint(item.tint);
                if new && let Some(speed) = item.speed {
                    spray.seed_moving(item.way * speed);
                }
            }
            // A copy new to this keeps no other's reach; one held reaches out.
            if new || item.reach.is_some() {
                let nodes = &copy.model.placed.ir.nodes;
                for reference in copy.sprays.iter().filter_map(|spray| spray.reference) {
                    let mut place = Vec3::from_array(nodes[reference].translation);
                    place.y = item.reach.unwrap_or(place.y);
                    if let Ok(mut transform) = transforms.get_mut(copy.nodes[reference]) {
                        transform.translation = place;
                    }
                }
            }
            placed.push(Placing {
                model: item.model,
                copy: k,
                at: item.at,
                since,
                white_as: item.light,
                line: item.line,
            });
        }
    }
    let mut drawing = posing.p1();
    let turn = cameras
        .iter()
        .next()
        .and_then(|camera| drawing.transforms.get(camera).ok())
        .map_or(Quat::IDENTITY, |t| t.rotation);
    let facing = fx_model::facing(turn);
    for placing in placed {
        let Placing {
            model,
            copy: k,
            at,
            since,
            white_as,
            line,
        } = placing;
        let Some(copy) = view
            .pools
            .get_mut(&model)
            .map(|copies| &mut copies[k].spawned)
        else {
            continue;
        };
        if let Ok(mut visible) = drawing.visibility.get_mut(copy.root) {
            *visible = Visibility::Inherited;
        }
        drawing.effects(&mut *looks, copy, None, (now, dt), facing);
        if let Some(Loaded::Ready(Some(read))) = models.get(&model) {
            lit.extend(light(
                read,
                copy,
                (at, white_as, line),
                ((now - since) / 1000.0) as f32,
                origin_ref,
            ));
        }
    }
    // The copies not shown: hidden, their particles cleared when shown next
    // (`Spawned::reset`).
    for (name, copies) in &mut view.pools {
        let taken = used.get(name);
        for (k, pooled) in copies.iter_mut().enumerate() {
            if taken.is_some_and(|taken| taken[k]) || pooled.shows.is_none() {
                continue;
            }
            pooled.shows = None;
            pooled.spawned.reset();
            pooled.spawned.anims.clear();
            // Hidden whole, its particles with it (their meshes stand apart
            // from its root: left shown, a bolt's streak stays where the
            // bolt stopped, in a wall or a body); drawing its effects again
            // with nothing playing would key the model's idle clip on it,
            // and the next shot it shows would draw nothing.
            pooled.spawned.hide(&mut drawing.visibility);
        }
    }
    lights.set_if_neq(ShotLights(lit));
    if facts.wanted() {
        facts.0.insert(
            "blaster_view".into(),
            serde_json::json!({
                "bolts_shown": view.shown[0],
                "flashes_shown": view.shown[1],
                "tracers_shown": view.shown[2],
                "models": view.models.keys().collect::<Vec<_>>(),
                "pools": view.pools.len(),
                "live": view.live.len(),
                "lights": lights.0.len(),
                // Each as [r, g, b, multiplier, radius].
                "light_values": lights.0.iter().map(|light| {
                    let [r, g, b, m] = light.color_multiplier.to_array();
                    [r, g, b, m, light.position_radius.w].map(|x| (x * 100.0).round() / 100.0)
                }).collect::<Vec<_>>(),
            }),
        );
    }
}

/// The light of `read`'s model on `copy` at `at` (game space), `seconds`
/// into its clip, as its clip keys its colour; none once out. A plain white
/// light (grey: no channel apart from the others) takes `white_as`. A shot
/// in flight lights from its `line`, anything else from `at`.
fn light(
    read: &Read,
    copy: &Spawned,
    (at, white_as, line): (Vec3, Vec3, Option<Line>),
    seconds: f32,
    origin: Option<&RenderOrigin>,
) -> Option<GpuLight> {
    let ir = &copy.model.placed.ir;
    let light = ir.lights.first()?;
    let colour = colour_at(&read.light, seconds).unwrap_or(Vec3::from_array(light.color));
    if colour.max_element() <= 0.01 {
        return None;
    }
    let grey = colour.max_element() - colour.min_element() < WHITE_LIGHT_SPREAD;
    let colour = if grey { colour * white_as } else { colour };
    // The line's middle, and half its length.
    let (centre, way, half) = line.map_or((at, Vec3::ZERO, 0.0), |line| {
        let middle = at + line.way * ((line.ahead - line.back) / 2.0);
        (middle, line.way, (line.ahead + line.back) / 2.0)
    });
    Some(GpuLight {
        position_radius: to_bevy_world(centre, origin).extend(light.radius),
        color_multiplier: colour.extend(light.multiplier),
        kind: UVec4::new(
            u32::from(light.ambient_only),
            light.dynamic_type,
            LIGHT_COMBAT,
            0,
        ),
        way: (game_to_bevy() * way).extend(half),
        ..Default::default()
    })
}
