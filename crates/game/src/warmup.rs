//! The render pipelines a scene draws with, compiled while it comes up
//! (behind the loading screen, or in a run's first frames) rather than when
//! each is first drawn. Bevy compiles a pipeline the first frame something
//! that needs it is in view, and on macOS it does so on the render thread
//! (its asynchronous path is off there): tens of milliseconds each on a
//! cold shader cache, a hitch when a saber, an effect or a room first shows
//! mid-play.
//!
//! A mesh's pipeline follows from its material (its specialization key),
//! its vertex layout and the view. So when a scene is spawned, stand-ins
//! are drawn only for the exact `(MaterialSpec, MeshLayout)` pairs the scene's
//! meshes actually use (plus any shells/motion-proxy twins), scaled to nothing
//! so they cover no pixel. Pairs already warmed in this process for the
//! active camera pipeline key (`WarmedSet`) are skipped cleanly in 0 ms.
//!
//! The full-screen passes (the tonemapping, the reflections, the
//! volumetrics, the ambient occlusion, the ray-traced lighting and the
//! others) look up their pipelines through `Compiled::render` and
//! `Compiled::compute`. A pass that finds its pipeline still compiling skips
//! its work for that frame, and it is counted. While any pass is counted,
//! the loading screen keeps the scene hidden (`Compiled::passes_ready`), so
//! a new area never first shows without its tonemapping or its lighting.
//!
//! Exact `(MaterialSpec, MeshLayout)` pairs seen in scenes or spawned
//! mid-play (`learn`) are remembered in the store (`warmup/pairs`), and a
//! run whose session loads behind its loading screen (`kjk play`) draws
//! those first while it loads (`prewarm`), through a camera carrying the
//! same features as the scene's: the scene's own warm-up then finds them
//! already compiled. An area change during play does the same while the
//! next module is planned (`prewarm_install`).

use std::sync::atomic::{AtomicU8, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Instant;

use bevy::asset::RenderAssetUsages;
use bevy::camera::RenderTarget;
use bevy::camera::visibility::{NoFrustumCulling, RenderLayers};
use bevy::ecs::system::SystemParam;
use bevy::mesh::skinning::{SkinnedMesh, SkinnedMeshInverseBindposes};
use bevy::mesh::{
    Indices, MeshVertexAttribute, MeshVertexAttributeId, PrimitiveTopology, VertexAttributeValues,
    VertexFormat,
};
use bevy::platform::collections::{HashMap, HashSet};
use bevy::prelude::*;
use bevy::render::render_resource::{
    CachedComputePipelineId, CachedPipelineState, CachedRenderPipelineId, ComputePipeline,
    PipelineCache, PipelineDescriptor, RenderPipeline,
};
use bevy::render::{Render, RenderApp, RenderSystems};
use bevy::shader::ShaderCacheError;

use crate::glow_shell::GlowMaterial;
use crate::grass::{GrassMaterial, GrassParams};
use crate::heat_haze::HeatHazeMaterial;
use crate::material::{OdysseyMaterial, Surface, WarmupSpec};
use crate::rain_fall::RainMaterial;
use crate::rain_runoff::RunoffMaterial;
use crate::scene_fx::RefractionMaterial;
use crate::ui_material::{UiMaterial, UiParams};

pub struct WarmupPlugin;

impl Plugin for WarmupPlugin {
    fn build(&self, app: &mut App) {
        // Nothing to warm without a renderer.
        let Some(render) = app.get_sub_app_mut(RenderApp) else {
            return;
        };
        let compiled = Compiled::default();
        bevy::render::render_resource::limit_warmup_compiles(compiles_at_once());
        render
            .insert_resource(compiled.clone())
            .add_systems(Render, watch.in_set(RenderSystems::Cleanup))
            .add_systems(Render, warm_screenshots.in_set(RenderSystems::Queue));
        app.insert_resource(compiled)
            .init_resource::<WarmedSet>()
            .init_resource::<WarmupModule>()
            .add_systems(
                Update,
                (
                    prewarm_install
                        .run_if(resource_exists::<crate::sim_host::Loading>)
                        .before(prewarm_more),
                    prewarm_more
                        .run_if(resource_exists::<PrewarmQueue>)
                        .before(finish),
                    // A pre-warm can end in the frame its scene is spawned.
                    // The scene's warm-up then begins after it is gone, and
                    // does not take over a warm-up that is being removed.
                    finish.run_if(resource_exists::<Warmup>).before(start),
                ),
            )
            .init_resource::<Shapes>()
            .add_systems(
                PostUpdate,
                (
                    extend.run_if(resource_exists::<Warmup>).before(learn),
                    learn,
                ),
            )
            .add_systems(Last, note_shapes)
            .add_systems(Last, facts);
    }
}

/// How many pipelines a warm-up creates at once on worker threads, on
/// macOS (`compile_warmup_off_thread`): 0, no limit, unless
/// `KJK_WARMUP_COMPILES` says another number. The limit is counted once a
/// frame, and a scene's first frames are slow, so any limit made a warm
/// start slower. It is there for a machine whose Metal compiles slow each
/// other down on a cold shader cache.
const COMPILES_AT_ONCE: usize = 0;

fn compiles_at_once() -> usize {
    std::env::var("KJK_WARMUP_COMPILES")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(COMPILES_AT_ONCE)
}

/// While a warm-up runs, the pipeline that copies a view into a picture
/// (Bevy's screenshot) is made for the format of every view's output, so
/// the first picture does not wait for it.
fn warm_screenshots(
    compiled: Res<Compiled>,
    views: Query<&bevy::render::view::ViewTarget>,
    screenshot: Option<Res<bevy::render::view::screenshot::ScreenshotToScreenPipeline>>,
    pipelines: Option<
        ResMut<
            bevy::render::render_resource::SpecializedRenderPipelines<
                bevy::render::view::screenshot::ScreenshotToScreenPipeline,
            >,
        >,
    >,
    cache: Res<PipelineCache>,
) {
    let (Some(screenshot), Some(mut pipelines)) = (screenshot, pipelines) else {
        return;
    };
    if compiled.0.stage.load(Ordering::Relaxed) != WARMING {
        return;
    }
    for format in views
        .iter()
        .filter_map(|view| view.out_texture_view_format())
    {
        pipelines.specialize(&cache, &screenshot, format);
    }
}

/// A layer only the stand-ins are on, besides the scene's own. While the
/// loading screen waits for a new area's warm-up, the scene's cameras see
/// this layer alone, so they draw the stand-ins and nothing of the area
/// (`lifecycle_view::hold_scene`).
pub(crate) const LAYER: usize = 12;

/// The log's message for a pipeline compiled after a warm-up, which the
/// bench looks for.
pub const LATE_PIPELINE: &str = "a pipeline compiled after the warm-up";

/// `Counts::stage`, after 0 (no warm-up yet): one under way, one done.
const WARMING: u8 = 1;
const WARM: u8 = 2;

/// What the render world has compiled, shared with the main world.
#[derive(Resource, Clone, Default)]
pub(crate) struct Compiled(Arc<Counts>);

#[derive(Default)]
struct Counts {
    /// Render frames seen.
    frames: AtomicU64,
    /// Pipelines compiled so far.
    ready: AtomicUsize,
    /// Pipelines still queued or compiling (not `Ok` and not stuck).
    waiting: AtomicUsize,
    /// Render frames in a row that compiled nothing and left nothing
    /// waiting.
    quiet: AtomicU64,
    stage: AtomicU8,
    /// Pipelines compiled after a warm-up finished.
    late: AtomicU64,
    /// How many times in this render frame a pass found a pipeline it draws
    /// with still compiling.
    asked: AtomicUsize,
    /// Render frames in a row in which no pass found its pipeline still
    /// compiling.
    passes_ready: AtomicU64,
    /// The pipelines (by their place in the cache) that a pass found had
    /// failed to compile, so that each is logged once.
    failed: Mutex<Vec<usize>>,
    /// The pipelines (by their place in the cache) that `watch` declared stuck,
    /// so `Compiled::ask` stops counting them as pending.
    stuck: Mutex<std::collections::HashSet<usize>>,
}

impl Compiled {
    /// Whether every pipeline the passes draw with is compiled or has
    /// failed: in the last two render frames no pass found one still
    /// compiling. On macOS a pipeline is compiled the frame it is asked
    /// for, so this is true at once there.
    pub(crate) fn passes_ready(&self) -> bool {
        self.0.passes_ready.load(Ordering::Relaxed) >= 2
    }

    /// A render world in which no pass waits for its pipeline, for probes.
    #[cfg(feature = "probes")]
    pub(crate) fn passes_compiled() -> Compiled {
        let compiled = Compiled::default();
        compiled.0.passes_ready.store(2, Ordering::Relaxed);
        compiled
    }

    /// A render pipeline a pass draws with this frame, once it is compiled.
    /// While it compiles the pass skips its work and the scene waits for
    /// it (`passes_ready`).
    pub(crate) fn render<'a>(
        &self,
        cache: &'a PipelineCache,
        id: CachedRenderPipelineId,
    ) -> Option<&'a RenderPipeline> {
        self.ask(cache, id.id(), cache.get_render_pipeline_state(id));
        cache.get_render_pipeline(id)
    }

    /// A compute pipeline a pass dispatches this frame, as `render`.
    pub(crate) fn compute<'a>(
        &self,
        cache: &'a PipelineCache,
        id: CachedComputePipelineId,
    ) -> Option<&'a ComputePipeline> {
        self.ask(cache, id.id(), cache.get_compute_pipeline_state(id));
        cache.get_compute_pipeline(id)
    }

    /// Counts the pipeline at `n` in the cache when it is still compiling,
    /// or waiting for its shader, which Bevy loads and tries again. A
    /// pipeline that failed counts as finished, so it never holds the
    /// loading screen up. It is logged once.
    fn ask(&self, cache: &PipelineCache, n: usize, state: &CachedPipelineState) {
        let err = match state {
            CachedPipelineState::Ok(_) => return,
            CachedPipelineState::Err(
                ShaderCacheError::ShaderNotLoaded(_)
                | ShaderCacheError::ShaderImportNotYetAvailable
                | ShaderCacheError::LinkOvertaken,
            )
            | CachedPipelineState::Queued
            | CachedPipelineState::Creating(_) => {
                if !self
                    .0
                    .stuck
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .contains(&n)
                {
                    self.0.asked.fetch_add(1, Ordering::Relaxed);
                }
                return;
            }
            CachedPipelineState::Err(err) => err,
        };
        let mut failed = self.0.failed.lock().unwrap_or_else(PoisonError::into_inner);
        if failed.contains(&n) {
            return;
        }
        failed.push(n);
        let label = cache
            .pipelines()
            .nth(n)
            .map_or_else(|| "(no label)".to_string(), label);
        error!(
            target: "pipelines",
            label,
            "a pass's pipeline failed to compile, and the pass is skipped: {err}"
        );
    }

    /// How many render frames the render world has drawn.
    pub(crate) fn frames(&self) -> u64 {
        self.0.frames.load(Ordering::Relaxed)
    }

    /// How many pipelines are currently queued or compiling.
    pub(crate) fn waiting(&self) -> usize {
        self.0.waiting.load(Ordering::Relaxed)
    }

    /// Whether the render world has compiled every pipeline it was given:
    /// the last two render frames compiled nothing and left nothing
    /// waiting.
    pub(crate) fn quiet(&self) -> bool {
        self.0.quiet.load(Ordering::Relaxed) >= 2
    }

    /// Whether the render world compiled nothing and left nothing waiting on
    /// the latest render frame.
    pub(crate) fn quiet_now(&self) -> bool {
        self.0.quiet.load(Ordering::Relaxed) >= 1 && self.waiting() == 0
    }
}

/// Active module name used to key persisted `(MaterialSpec, MeshLayout)` pairs.
#[derive(Resource, Default, Clone)]
pub(crate) struct WarmupModule(pub Option<String>);

/// The module whose pairs a scene's meshes are remembered under. A play
/// scene is named after its bodies and its module ("play pmbal in
/// end_m01aa", `play::compose`), but the loading screen's pre-warm knows only
/// the module (`kjk play --stage end_m01aa`). Both must use the same key, or
/// the pre-warm never finds what the scenes remembered.
pub(crate) fn module_of(scene: &str) -> String {
    let module = scene
        .rsplit_once(" in ")
        .map_or(scene, |(_, module)| module);
    module.to_ascii_lowercase()
}

/// Pairs already warmed in this process for the current camera pipeline key.
#[derive(Resource, Default)]
pub(crate) struct WarmedSet {
    camera_key: Option<crate::scene::CameraPipelineKey>,
    lines: HashSet<String>,
    scene_warmed: bool,
}

/// The stand-ins being drawn, and the render frame and compiled count when
/// they were spawned.
#[derive(Resource)]
pub(crate) struct Warmup {
    stand_ins: Vec<Entity>,
    started: Instant,
    frame: u64,
    ready: usize,
    /// The phase it is for the launch's times, and whether it is the
    /// scene's own (the pre-warm's is not).
    phase: &'static str,
    scene: bool,
    camera_key: crate::scene::CameraPipelineKey,
    lines: Vec<String>,
    /// The module whose remembered pairs a pre-warm draws. The main menu
    /// pre-warms the last-played module, which may not be the one the
    /// player then loads.
    module: Option<String>,
}

impl Warmup {
    fn begin(
        compiled: &Compiled,
        stand_ins: Vec<Entity>,
        phase: &'static str,
        scene: bool,
        camera_key: crate::scene::CameraPipelineKey,
        lines: Vec<String>,
    ) -> Warmup {
        let counts = &compiled.0;
        counts.stage.store(WARMING, Ordering::Relaxed);
        bevy::render::render_resource::compile_warmup_off_thread(true);
        Warmup {
            stand_ins,
            started: Instant::now(),
            frame: counts.frames.load(Ordering::Relaxed),
            ready: counts.ready.load(Ordering::Relaxed),
            phase,
            scene,
            camera_key,
            lines,
            module: None,
        }
    }
}

/// A mesh entity's mesh, skin and layers.
type MeshData = (
    &'static Mesh3d,
    Option<&'static SkinnedMesh>,
    Option<&'static RenderLayers>,
);

/// A mesh and its skin, standing for every mesh of its vertex layout.
type Sample = (Handle<Mesh>, Option<SkinnedMesh>);

/// The assets the stand-ins' materials go into.
#[derive(SystemParam)]
pub(crate) struct WarmMaterials<'w> {
    odyssey: ResMut<'w, Assets<OdysseyMaterial>>,
    refraction: ResMut<'w, Assets<RefractionMaterial>>,
    grass: ResMut<'w, Assets<GrassMaterial>>,
    glow: ResMut<'w, Assets<GlowMaterial>>,
    capsule: ResMut<'w, Assets<crate::saber_capsule::CapsuleMaterial>>,
    heat_haze: Option<ResMut<'w, Assets<HeatHazeMaterial>>>,
    rain: Option<ResMut<'w, Assets<RainMaterial>>>,
    runoff: Option<ResMut<'w, Assets<RunoffMaterial>>>,
    /// None in a run without the game's screens (`kjk view`, `kjk module`).
    ui: Option<ResMut<'w, Assets<UiMaterial>>>,
}

fn canonical_surface(surface: Surface) -> Surface {
    match surface {
        Surface::OpaqueEnvMasked => Surface::Opaque,
        Surface::BlendVertex => Surface::Blend,
        Surface::Lighten => Surface::Additive,
        other => other,
    }
}

/// How many flags an `odyssey` pair line has between its surface and its
/// shape. Each flag is written as 0 or 1.
const ODYSSEY_FLAGS: usize = 21;

/// A `WarmupSpec`'s flags, in the order an `odyssey` pair line writes them.
fn odyssey_flags(spec: WarmupSpec) -> [bool; ODYSSEY_FLAGS] {
    [
        spec.culled,
        spec.particles,
        spec.listed_quads,
        spec.cut,
        spec.motion_only,
        spec.wound_cap,
        spec.on_top,
        spec.glowing,
        spec.water,
        spec.ocean_shore,
        spec.room_unlit,
        spec.alpha_test,
        spec.area_lights,
        spec.plain_unlit,
        spec.has_lightmap,
        spec.has_dir_lightmap,
        spec.has_pbr_rm,
        spec.shadowed,
        spec.weather,
        spec.wet,
        spec.slot_tint,
    ]
}

/// The `WarmupSpec` of a surface with the flags `odyssey_flags` lists.
fn odyssey_spec(surface: Surface, flags: [bool; ODYSSEY_FLAGS]) -> WarmupSpec {
    let [
        culled,
        particles,
        listed_quads,
        cut,
        motion_only,
        wound_cap,
        on_top,
        glowing,
        water,
        ocean_shore,
        room_unlit,
        alpha_test,
        area_lights,
        plain_unlit,
        has_lightmap,
        has_dir_lightmap,
        has_pbr_rm,
        shadowed,
        weather,
        wet,
        slot_tint,
    ] = flags;
    WarmupSpec {
        surface,
        culled,
        particles,
        listed_quads,
        cut,
        motion_only,
        wound_cap,
        on_top,
        glowing,
        water,
        ocean_shore,
        room_unlit,
        alpha_test,
        area_lights,
        plain_unlit,
        has_lightmap,
        has_dir_lightmap,
        has_pbr_rm,
        shadowed,
        weather,
        wet,
        slot_tint,
    }
}

fn format_odyssey_pair(spec: WarmupSpec, shape: &str) -> String {
    let flags: Vec<&str> = odyssey_flags(spec)
        .iter()
        .map(|&on| if on { "1" } else { "0" })
        .collect();
    format!(
        "odyssey {} {} {shape}",
        canonical_surface(spec.surface).name(),
        flags.join(" ")
    )
}

fn parse_bool_flag(word: &str) -> Option<bool> {
    match word {
        "0" => Some(false),
        "1" => Some(true),
        _ => None,
    }
}

#[derive(Component)]
pub(crate) struct StandIn;

fn spawn_one_stand_in<M: Material>(
    commands: &mut Commands,
    (mesh, skin): &Sample,
    material: Handle<M>,
) -> Entity {
    let mut stand_in = commands.spawn((
        StandIn,
        Mesh3d(mesh.clone()),
        MeshMaterial3d(material),
        Transform::from_scale(Vec3::ZERO),
        NoFrustumCulling,
        RenderLayers::from_layers(&[0, LAYER]),
    ));
    if let Some(skin) = skin {
        let entity = stand_in.id();
        stand_in.insert(SkinnedMesh {
            inverse_bindposes: skin.inverse_bindposes.clone(),
            joints: vec![entity; skin.joints.len()],
        });
    }
    stand_in.id()
}

fn spawn_pair_stand_ins(
    commands: &mut Commands,
    pairs: &[String],
    include_ui: bool,
    meshes: &mut Assets<Mesh>,
    bindposes: &mut Assets<SkinnedMeshInverseBindposes>,
    materials: &mut WarmMaterials,
) -> Vec<Entity> {
    let mut spawned = Vec::new();
    let mut shapes: HashMap<(String, String, String), Sample> = HashMap::new();
    let capsule_box = pairs
        .iter()
        .any(|pair| pair == "capsule")
        .then(|| meshes.add(crate::saber_capsule::unit_box()));
    let mut get_shape = |topo: &str, skinned: &str, attrs: &str| -> Option<Sample> {
        let key = (topo.to_string(), skinned.to_string(), attrs.to_string());
        if let Some(sample) = shapes.get(&key) {
            return Some(sample.clone());
        }
        let sample = made_shape(topo, skinned, attrs, meshes, bindposes)?;
        shapes.insert(key, sample.clone());
        Some(sample)
    };
    let mut odyssey_cache: HashMap<WarmupSpec, Handle<OdysseyMaterial>> = HashMap::new();
    let mut glow_templates: Option<Vec<GlowMaterial>> = None;
    let mut glow_cache: HashMap<usize, Handle<GlowMaterial>> = HashMap::new();
    let mut refraction_handle: Option<Handle<RefractionMaterial>> = None;
    let mut heat_haze_handle: Option<Handle<HeatHazeMaterial>> = None;
    let mut grass_cache: HashMap<(bool, bool), Handle<GrassMaterial>> = HashMap::new();
    let mut rain_handle: Option<Handle<RainMaterial>> = None;
    let mut runoff_handles: HashMap<bool, Handle<RunoffMaterial>> = HashMap::new();

    for pair in pairs {
        let words: Vec<&str> = pair.split_whitespace().collect();
        match words.as_slice() {
            ["odyssey", surface, rest @ ..] if rest.len() == ODYSSEY_FLAGS + 3 => {
                let (flags, shape) = rest.split_at(ODYSSEY_FLAGS);
                let flags: Option<Vec<bool>> =
                    flags.iter().map(|word| parse_bool_flag(word)).collect();
                let (Some(surface), Some(Ok(flags)), [topo, skinned, attrs]) = (
                    Surface::from_name(surface),
                    flags.map(<[bool; ODYSSEY_FLAGS]>::try_from),
                    shape,
                ) else {
                    continue;
                };
                let Some(sample) = get_shape(topo, skinned, attrs) else {
                    continue;
                };
                let spec = odyssey_spec(surface, flags);
                let handle = odyssey_cache
                    .entry(spec)
                    .or_insert_with(|| {
                        materials
                            .odyssey
                            .add(OdysseyMaterial::warmup_stand_in(spec))
                    })
                    .clone();
                spawned.push(spawn_one_stand_in(commands, &sample, handle));
            }
            ["refraction", topo, skinned, attrs] => {
                let Some(sample) = get_shape(topo, skinned, attrs) else {
                    continue;
                };
                let handle = refraction_handle
                    .get_or_insert_with(|| materials.refraction.add(RefractionMaterial::default()))
                    .clone();
                spawned.push(spawn_one_stand_in(commands, &sample, handle));
            }
            ["heat_haze", topo, skinned, attrs] => {
                let (Some(hazes), Some(sample)) = (
                    materials.heat_haze.as_mut(),
                    get_shape(topo, skinned, attrs),
                ) else {
                    continue;
                };
                let handle = heat_haze_handle
                    .get_or_insert_with(|| hazes.add(HeatHazeMaterial::new(None)))
                    .clone();
                spawned.push(spawn_one_stand_in(commands, &sample, handle));
            }
            ["grass", kind, topo, skinned, attrs] => {
                // 0 the patch, 1 its motion twin, 2 the patch on the Ultra
                // path (`grass::GrassContact`).
                let (Some((motion, contact)), Some(sample)) = (
                    match *kind {
                        "0" => Some((false, false)),
                        "1" => Some((true, false)),
                        "2" => Some((false, true)),
                        _ => None,
                    },
                    get_shape(topo, skinned, attrs),
                ) else {
                    continue;
                };
                let handle = grass_cache
                    .entry((motion, contact))
                    .or_insert_with(|| {
                        materials.grass.add(GrassMaterial {
                            params: GrassParams::default(),
                            art: None,
                            lightmap: None,
                            clock: crate::grass::CLOCK,
                            probes: crate::light_probes::AREA_PROBES,
                            lights: crate::material::AREA_LIGHTS,
                            motion,
                            contact,
                            shaped: None,
                            relief: None,
                            leaf_maps: None,
                        })
                    })
                    .clone();
                spawned.push(spawn_one_stand_in(commands, &sample, handle));
            }
            ["rain", topo, skinned, attrs] => {
                let (Some(rain), Some(sample)) =
                    (materials.rain.as_mut(), get_shape(topo, skinned, attrs))
                else {
                    continue;
                };
                let handle = rain_handle
                    .get_or_insert_with(|| rain.add(RainMaterial::stand_in()))
                    .clone();
                spawned.push(spawn_one_stand_in(commands, &sample, handle));
            }
            [kind @ ("runoff" | "sheet"), topo, skinned, attrs] => {
                let (Some(runoff), Some(sample)) =
                    (materials.runoff.as_mut(), get_shape(topo, skinned, attrs))
                else {
                    continue;
                };
                let sheet = *kind == "sheet";
                let handle = runoff_handles
                    .entry(sheet)
                    .or_insert_with(|| runoff.add(RunoffMaterial::stand_in(sheet)))
                    .clone();
                spawned.push(spawn_one_stand_in(commands, &sample, handle));
            }
            ["capsule"] => {
                if let Some(mesh) = &capsule_box {
                    let handle = materials
                        .capsule
                        .add(crate::saber_capsule::CapsuleMaterial::default());
                    spawned.push(spawn_one_stand_in(commands, &(mesh.clone(), None), handle));
                }
            }
            ["glow", index, topo, skinned, attrs] => {
                let (Ok(index), Some(sample)) =
                    (index.parse::<usize>(), get_shape(topo, skinned, attrs))
                else {
                    continue;
                };
                let templates = glow_templates.get_or_insert_with(GlowMaterial::stand_ins);
                let Some(template) = templates.get(index) else {
                    continue;
                };
                let handle = glow_cache
                    .entry(index)
                    .or_insert_with(|| materials.glow.add(template.clone()))
                    .clone();
                spawned.push(spawn_one_stand_in(commands, &sample, handle));
            }
            _ => {}
        }
    }

    if include_ui && let Some(ui) = materials.ui.as_mut() {
        let screens = [false, true].map(|additive| {
            ui.add(UiMaterial {
                params: UiParams::default(),
                texture: None,
                additive,
            })
        });
        let quad = (meshes.add(screens_mesh()), None);
        let layer = RenderLayers::layer(crate::ui_view::LAYER);
        for mat in screens {
            let entity = spawn_one_stand_in(commands, &quad, mat);
            commands.entity(entity).insert(layer.clone());
            spawned.push(entity);
        }
    }
    spawned
}

type OdysseyEntity<'w, 's, F> = Query<
    'w,
    's,
    (
        &'static Mesh3d,
        &'static MeshMaterial3d<OdysseyMaterial>,
        Option<&'static SkinnedMesh>,
        Option<&'static RenderLayers>,
    ),
    F,
>;
type GlowEntity<'w, 's, F> = Query<
    'w,
    's,
    (
        &'static Mesh3d,
        &'static MeshMaterial3d<GlowMaterial>,
        Option<&'static SkinnedMesh>,
        Option<&'static RenderLayers>,
    ),
    F,
>;

/// The falling rain's and the runoff's meshes (its sheets' too), which a weather
/// area spawns before its warm-up (`atmosphere::spawn_atmosphere`,
/// `rain_runoff::spawn_runoff`).
type RainEntity<'w, 's> = Query<
    'w,
    's,
    (MeshData, Option<&'static MeshMaterial3d<RunoffMaterial>>),
    (
        Or<(
            With<MeshMaterial3d<RainMaterial>>,
            With<MeshMaterial3d<RunoffMaterial>>,
        )>,
        Without<StandIn>,
    ),
>;

/// The pair lines of the rain's materials (`RainEntity`): `rain`, `runoff`
/// or `sheet` (`RunoffMaterial::sheet`), then the mesh's shape.
fn rain_pairs(
    read: (&Assets<Mesh>, &Shapes),
    runoff_assets: Option<&Assets<RunoffMaterial>>,
    rainy: &RainEntity,
) -> Vec<String> {
    let scene = RenderLayers::default();
    let mut out = Vec::new();
    for ((mesh, skin, layers), runoff) in rainy {
        if layers.is_some_and(|layers| !layers.intersects(&scene)) {
            continue;
        }
        let kind = match runoff {
            None => "rain",
            Some(runoff) => {
                let sheet = runoff_assets
                    .and_then(|assets| assets.get(&runoff.0))
                    .is_some_and(RunoffMaterial::is_sheet);
                if sheet { "sheet" } else { "runoff" }
            }
        };
        if let Some(shape) = shape_line(read, &mesh.0, skin) {
            let line = format!("{kind} {shape}");
            if !out.contains(&line) {
                out.push(line);
            }
        }
    }
    out
}

fn collect_pairs<'a>(
    read: (&Assets<Mesh>, &Shapes),
    odyssey_assets: &Assets<OdysseyMaterial>,
    glow_assets: &Assets<GlowMaterial>,
    odyssey: impl Iterator<
        Item = (
            &'a Mesh3d,
            &'a MeshMaterial3d<OdysseyMaterial>,
            Option<&'a SkinnedMesh>,
            Option<&'a RenderLayers>,
        ),
    >,
    glow: impl Iterator<
        Item = (
            &'a Mesh3d,
            &'a MeshMaterial3d<GlowMaterial>,
            Option<&'a SkinnedMesh>,
            Option<&'a RenderLayers>,
        ),
    >,
    refracting: impl Iterator<
        Item = (
            &'a Mesh3d,
            Option<&'a SkinnedMesh>,
            Option<&'a RenderLayers>,
        ),
    >,
    grassy: impl Iterator<
        Item = (
            &'a Mesh3d,
            Option<&'a SkinnedMesh>,
            Option<&'a RenderLayers>,
        ),
    >,
) -> Vec<String> {
    let scene = RenderLayers::default();
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    let mut push = |pair: String| {
        if seen.insert(pair.clone()) {
            out.push(pair);
        }
    };
    let mut has_skinned = false;
    let lighten_glow = Surface::ALL.iter().position(|&s| s == Surface::Lighten);
    const RIGID_CHARACTER_SHAPE: &str = "triangles rigid position,normal,uv0,uv1,colour";
    for (mesh, mat_handle, skin, layers) in odyssey {
        if layers.is_some_and(|layers| !layers.intersects(&scene)) {
            continue;
        }
        let Some(mat) = odyssey_assets.get(&mat_handle.0) else {
            continue;
        };
        let Some(shape) = shape_line(read, &mesh.0, skin) else {
            continue;
        };
        let spec = mat.warmup_spec();
        push(format_odyssey_pair(spec, &shape));
        if spec.culled
            && !spec.motion_only
            && !spec.wound_cap
            && skin.is_some()
            && matches!(
                spec.surface,
                Surface::Opaque | Surface::OpaqueEnvMasked | Surface::Cutout
            )
        {
            push(format_odyssey_pair(
                WarmupSpec {
                    culled: false,
                    ..spec
                },
                &shape,
            ));
        }
        if mat.wants_proxy() {
            push(format_odyssey_pair(
                WarmupSpec {
                    cut: mat.has_discard_zero_alpha(),
                    motion_only: true,
                    ..spec
                },
                &shape,
            ));
        }
        // Combat effects on characters (corpse/stealth alpha fade, Force/shield
        // glow shells, saber/blaster body marks, and Force-wave heat haze)
        // otherwise compile their first pipeline mid-fight.
        if skin.is_some() {
            has_skinned = true;
            if matches!(
                canonical_surface(spec.surface),
                Surface::Opaque | Surface::OpaqueAlpha
            ) && !spec.motion_only
                && !spec.particles
                && !spec.water
                && !spec.plain_unlit
            {
                let fade = WarmupSpec {
                    surface: Surface::Blend,
                    cut: false,
                    alpha_test: false,
                    room_unlit: false,
                    has_lightmap: false,
                    has_dir_lightmap: false,
                    ..spec
                };
                push(format_odyssey_pair(fade, &shape));
                push(format_odyssey_pair(fade, RIGID_CHARACTER_SHAPE));
            }
            if let Some(index) = lighten_glow {
                push(format!("glow {index} {shape}"));
            }
        }
    }
    if has_skinned {
        if let Some(index) = lighten_glow {
            push(format!("glow {index} {RIGID_CHARACTER_SHAPE}"));
        }
        for surface in [Surface::Blend, Surface::AddOne] {
            if let Some(index) = Surface::ALL.iter().position(|&s| s == surface) {
                push(format!(
                    "glow {index} triangles skinned position,normal,uv0,joints,weights"
                ));
            }
        }
        push(format!("heat_haze {RIGID_CHARACTER_SHAPE}"));
    }
    for (mesh, mat_handle, skin, layers) in glow {
        if layers.is_some_and(|layers| !layers.intersects(&scene)) {
            continue;
        }
        let Some(mat) = glow_assets.get(&mat_handle.0) else {
            continue;
        };
        let Some(index) = mat.warmup_index() else {
            continue;
        };
        let Some(shape) = shape_line(read, &mesh.0, skin) else {
            continue;
        };
        push(format!("glow {index} {shape}"));
    }
    for (mesh, skin, layers) in refracting {
        if layers.is_some_and(|layers| !layers.intersects(&scene)) {
            continue;
        }
        if let Some(shape) = shape_line(read, &mesh.0, skin) {
            push(format!("refraction {shape}"));
        }
    }
    for (mesh, skin, layers) in grassy {
        if layers.is_some_and(|layers| !layers.intersects(&scene)) {
            continue;
        }
        if let Some(shape) = shape_line(read, &mesh.0, skin) {
            push(format!("grass 0 {shape}"));
            push(format!("grass 1 {shape}"));
            push(format!("grass 2 {shape}"));
        }
    }
    // A blade drawn as a capsule (`saber_capsule`) may light in any scene.
    if crate::saber_capsule::enabled() {
        push("capsule".into());
    }
    // Dismemberment pipelines (`wound_cap`, two-sided `sliced_body`, and HDR
    // cut sparks/flashes) can trigger mid-fight on any enemy; prewarm them at
    // scene load so the first cut never compiles late or flashes black for 1 frame.
    for pair in DISMEMBER_PAIRS {
        push(pair.into());
    }
    out
}

/// Spawns stand-ins only for the exact `(MaterialSpec, MeshLayout)` pairs the
/// spawned scene uses (or skips in 0 ms when already warm in `WarmedSet`).
#[allow(clippy::too_many_arguments)]
pub(crate) fn start(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut bindposes: ResMut<Assets<SkinnedMeshInverseBindposes>>,
    mut materials: WarmMaterials,
    odyssey: OdysseyEntity<Without<StandIn>>,
    glow: GlowEntity<Without<StandIn>>,
    refracting: Query<MeshData, (With<MeshMaterial3d<RefractionMaterial>>, Without<StandIn>)>,
    grassy: Query<MeshData, (With<MeshMaterial3d<GrassMaterial>>, Without<StandIn>)>,
    rainy: RainEntity,
    previous: Option<ResMut<Warmup>>,
    mut queue: Option<ResMut<PrewarmQueue>>,
    compiled: Option<Res<Compiled>>,
    shapes: Option<Res<Shapes>>,
    features: crate::scene::SceneCameraFeatures,
    warmed: Res<WarmedSet>,
    module: Option<Res<WarmupModule>>,
) {
    let (Some(compiled), Some(shapes)) = (compiled, shapes) else {
        return;
    };
    let camera_key = features.pipeline_key();
    let read = (&*meshes, &*shapes);
    let mut pairs = collect_pairs(
        read,
        &materials.odyssey,
        &materials.glow,
        odyssey.iter(),
        glow.iter(),
        refracting.iter(),
        grassy.iter(),
    );
    pairs.extend(rain_pairs(read, materials.runoff.as_deref(), &rainy));
    let scene_module = module.as_deref().and_then(|m| m.0.as_deref());
    if let Some(module) = scene_module {
        remember_pairs(module, &pairs);
    }

    let same_camera = warmed.camera_key == Some(camera_key);
    if let Some(mut prev) = previous {
        let opt = session::load_pace_opt_enabled();
        if !prev.scene && prev.camera_key == camera_key {
            let same_module = (prev.module.as_deref().zip(scene_module))
                .is_some_and(|(prewarmed, scene)| prewarmed.eq_ignore_ascii_case(scene));
            if opt && !same_module {
                drop_unused_pairs(&pairs, &mut prev, queue.as_deref_mut());
            }
            // An install's pre-warm (`prewarm_install`) leaves out the pairs
            // this run has already drawn with the same camera, so those
            // count as drawn and need no stand-ins.
            let missing: Vec<String> = pairs
                .iter()
                .filter(|pair| {
                    !prev.lines.contains(*pair) && !(same_camera && warmed.lines.contains(*pair))
                })
                .cloned()
                .collect();
            if missing.is_empty() || opt {
                if !missing.is_empty() {
                    // Queue any missing pairs onto PrewarmQueue when one is
                    // already pacing Metal compilation, or spawn them now
                    // if prewarm already drained.
                    if let Some(mut queued) = queue {
                        queued.0.extend(missing.iter().cloned());
                    } else {
                        let spawned = spawn_pair_stand_ins(
                            &mut commands,
                            &missing,
                            false,
                            &mut meshes,
                            &mut bindposes,
                            &mut materials,
                        );
                        prev.stand_ins.extend(spawned);
                    }
                    prev.lines.extend(missing);
                }
                prev.scene = true;
                prev.phase = "pipeline warm-up";
                prev.frame = compiled.frames();
                return;
            }
        }
        for &entity in &prev.stand_ins {
            commands.entity(entity).try_despawn();
        }
        commands.remove_resource::<PrewarmQueue>();
    }

    if same_camera && pairs.iter().all(|pair| warmed.lines.contains(pair)) {
        if warmed.scene_warmed {
            compiled.0.stage.store(WARM, Ordering::Relaxed);
            crate::launch_times::record("pipeline warm-up", 0.0);
            crate::launch_times::mark("pipelines warmed");
            info!(
                target: "pipelines",
                "pipeline warm-up: 0 new pairs (already warm)"
            );
            return;
        }
        // `prewarm` already compiled the mesh pairs; briefly wait for any
        // scene-level pipelines such as `shadow_tiles` before going `WARM`.
        commands.insert_resource(Warmup::begin(
            &compiled,
            Vec::new(),
            "pipeline warm-up",
            true,
            camera_key,
            Vec::new(),
        ));
        return;
    }

    let to_warm: Vec<String> = if same_camera {
        pairs
            .iter()
            .filter(|pair| !warmed.lines.contains(*pair))
            .cloned()
            .collect()
    } else {
        pairs
    };
    let include_ui = !same_camera;
    let spawned = spawn_pair_stand_ins(
        &mut commands,
        &to_warm,
        include_ui,
        &mut meshes,
        &mut bindposes,
        &mut materials,
    );
    commands.insert_resource(Warmup::begin(
        &compiled,
        spawned,
        "pipeline warm-up",
        true,
        camera_key,
        to_warm,
    ));
}

/// Takes the pairs that `pairs` does not use out of a running pre-warm's
/// queue, and out of the pairs it will count as warm. The pre-warm was for
/// another module, and without this the loading screen would also wait for
/// that module's pairs.
fn drop_unused_pairs(pairs: &[String], prewarm: &mut Warmup, queue: Option<&mut PrewarmQueue>) {
    let Some(queue) = queue else {
        return;
    };
    let used: HashSet<&String> = pairs.iter().collect();
    let (kept, dropped): (Vec<String>, Vec<String>) = std::mem::take(&mut queue.0)
        .into_iter()
        .partition(|pair| used.contains(pair));
    queue.0 = kept;
    let dropped: HashSet<String> = dropped.into_iter().collect();
    prewarm.lines.retain(|line| !dropped.contains(line));
}

/// The stand-ins go once the render world has drawn them and gone quiet.
/// With `KJK_LOAD_PACE_OPT` on (the default), that is 2 frames after they
/// were spawned, once a frame compiled nothing and left nothing waiting.
/// With it off, it is 4 frames after, once 2 such frames have passed. A
/// material or shader that is not ready yet holds its pipeline back a frame
/// or more, and the render world counts that pipeline as waiting.
fn finish(
    mut commands: Commands,
    warmup: Res<Warmup>,
    compiled: Res<Compiled>,
    windows: Query<&Window, With<bevy::window::PrimaryWindow>>,
    mut warmed: ResMut<WarmedSet>,
    queue: Option<Res<PrewarmQueue>>,
    disk_cache: Option<Res<crate::pipeline_disk_cache::SharedPipelineCache>>,
) {
    if queue.is_some() {
        return;
    }
    if windows
        .iter()
        .any(|w| w.physical_width() == 0 || w.physical_height() == 0)
    {
        return;
    }
    let counts = &compiled.0;
    let frames = counts.frames.load(Ordering::Relaxed);
    // `watch` counts a frame as quiet only when nothing waits, so a quiet
    // frame needs no separate check of `waiting`.
    let (settle_frames, quiet_frames) = if session::load_pace_opt_enabled() {
        (2, 1)
    } else {
        (4, 2)
    };
    let ready = frames >= warmup.frame + settle_frames
        && counts.quiet.load(Ordering::Relaxed) >= quiet_frames;
    if !ready {
        return;
    }
    if warmed.camera_key != Some(warmup.camera_key) {
        warmed.lines.clear();
        warmed.camera_key = Some(warmup.camera_key);
        warmed.scene_warmed = false;
    }
    warmed.lines.extend(warmup.lines.iter().cloned());
    // A pre-warm draws mesh pairs alone. A scene that uses them may still
    // need pipelines of its own (`shadow_tiles`), so the scene's warm-up
    // waits for those after a pre-warm (`start`).
    warmed.scene_warmed = warmup.scene;
    for &entity in &warmup.stand_ins {
        commands.entity(entity).try_despawn();
    }
    commands.remove_resource::<Warmup>();
    counts
        .stage
        .store(if warmup.scene { WARM } else { 0 }, Ordering::Relaxed);
    if let Some(cache) = disk_cache.as_deref() {
        cache.save_async();
    }
    crate::launch_times::record(
        warmup.phase,
        warmup.started.elapsed().as_secs_f64() * 1000.0,
    );
    if warmup.scene {
        crate::launch_times::mark("pipelines warmed");
    }
    info!(
        target: "pipelines",
        "{}: {} pipelines in {} ms ({} stand-ins)",
        warmup.phase,
        counts.ready.load(Ordering::Relaxed) - warmup.ready,
        warmup.started.elapsed().as_millis(),
        warmup.stand_ins.len()
    );
}

/// Seconds with nothing compiled after which a pipeline still compiling
/// counts as stuck. Cold driver caches with checked shaders can pause >10 s
/// before completing a large batch of mesh/post-process pipelines.
const STUCK_COMPILING: f32 = 30.0;
/// The same for a pipeline waiting for its shader to load, which Bevy
/// tries again every frame for ever when the shader never loads.
const STUCK_UNLOADED: f32 = 2.0;

/// Since when nothing was compiled while pipelines waited (none: some were
/// compiled, or none waited), and the pipelines found stuck (by their
/// place in the cache), which no longer count as waiting. Each stuck
/// pipeline keeps how many times a shader edit had queued it again
/// (`CachedPipeline::queued_again`) when it was found stuck.
#[derive(Default)]
struct Stall {
    since: Option<Instant>,
    stuck: HashMap<usize, u32>,
    /// How many pipelines waited the frame before.
    pending: usize,
}

impl Stall {
    /// Counts the stuck pipeline `n` as waiting again.
    fn release(&mut self, n: usize, counts: &Counts) {
        if self.stuck.remove(&n).is_some() {
            counts
                .stuck
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .remove(&n);
        }
    }
}

/// Counts what the pipeline cache has compiled, for the main world, and
/// logs a pipeline compiled after a warm-up. It also notes whether any pass
/// found its pipeline still compiling this frame (`Compiled::passes_ready`).
/// A frame is quiet when nothing was compiled and nothing waits but stuck
/// pipelines: those still compiling after `STUCK_COMPILING` seconds with
/// nothing compiled, or waiting for a shader after `STUCK_UNLOADED` seconds.
/// A stuck pipeline is logged once and no longer counts until it compiles, so
/// a picture waiting on it (`lifecycle_view::PictureWait`) is not held up for
/// the whole of its longest wait.
fn watch(
    cache: Res<PipelineCache>,
    compiled: Res<Compiled>,
    windows: Query<&bevy::render::view::ExtractedWindow, With<bevy::window::PrimaryWindow>>,
    mut ready: Local<Vec<bool>>,
    mut stall: Local<Stall>,
) {
    let counts = &compiled.0;
    let minimized = windows
        .iter()
        .any(|w| w.physical_width == 0 || w.physical_height == 0);
    // Pipelines go to worker threads while a warm-up runs, and no longer
    // once it is done (`Warmup::begin`).
    bevy::render::render_resource::compile_warmup_off_thread(
        counts.stage.load(Ordering::Relaxed) == WARMING,
    );
    let warm = counts.stage.load(Ordering::Relaxed) == WARM;
    let stall = &mut *stall;
    let waiting_set: HashSet<usize> = cache.waiting_pipelines().collect();
    let mut pending = Vec::new();
    let (mut compiling, mut unloaded) = (false, false);
    let mut new = 0;
    for (n, pipeline) in cache.pipelines().enumerate() {
        // A stuck pipeline counts again once it is compiled, or once a
        // shader edit queues it again, whatever made it stuck.
        let queued_again = stall
            .stuck
            .get(&n)
            .is_some_and(|&then| then != pipeline.queued_again);
        if queued_again || matches!(pipeline.state, CachedPipelineState::Ok(_)) {
            stall.release(n, counts);
        }
        if waiting_set.contains(&n) && !stall.stuck.contains_key(&n) {
            match &pipeline.state {
                CachedPipelineState::Ok(_) => {}
                CachedPipelineState::Creating(_)
                | CachedPipelineState::Err(ShaderCacheError::LinkOvertaken) => {
                    compiling = true;
                    pending.push(n);
                }
                CachedPipelineState::Queued
                | CachedPipelineState::Err(
                    ShaderCacheError::ShaderNotLoaded(_)
                    | ShaderCacheError::ShaderImportNotYetAvailable,
                ) => {
                    unloaded = true;
                    pending.push(n);
                }
                CachedPipelineState::Err(error) => {
                    warn!(
                        target: "pipelines",
                        label = label(pipeline),
                        ?error,
                        "pipeline failed to compile; no picture waits for it"
                    );
                    stall.stuck.insert(n, pipeline.queued_again);
                }
            }
        }
        if ready.len() <= n {
            ready.push(false);
        }
        if ready[n] || !matches!(pipeline.state, CachedPipelineState::Ok(_)) {
            continue;
        }
        ready[n] = true;
        new += 1;
        if warm {
            counts.late.fetch_add(1, Ordering::Relaxed);
            warn!(
                target: "pipelines",
                label = label(pipeline),
                key = key(pipeline),
                "{LATE_PIPELINE}"
            );
        }
    }
    counts.waiting.store(pending.len(), Ordering::Relaxed);
    // A reload compiles pipelines that were ready before, so `new` stays 0
    // while it goes on: fewer pipelines waiting also counts as progress.
    if new > 0 || pending.is_empty() || pending.len() < stall.pending {
        stall.since = None;
    }
    stall.pending = pending.len();
    let stalled = stall
        .since
        .get_or_insert_with(Instant::now)
        .elapsed()
        .as_secs_f32();
    let busy = (compiling && stalled < STUCK_COMPILING) || (unloaded && stalled < STUCK_UNLOADED);
    let mut cleared = pending.is_empty();
    if !pending.is_empty() && !busy {
        let mut stuck = Vec::new();
        for (n, pipeline) in cache.pipelines().enumerate() {
            if pending.contains(&n) {
                stuck.push(label(pipeline));
                stall.stuck.insert(n, pipeline.queued_again);
            }
        }
        warn!(
            target: "pipelines",
            ?stuck,
            "pipelines stuck, nothing compiled for {stalled:.1} s: no picture waits for them"
        );
        counts
            .stuck
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .extend(pending);
        stall.since = None;
        counts.waiting.store(0, Ordering::Relaxed);
        cleared = true;
    }
    counts.frames.fetch_add(1, Ordering::Relaxed);
    counts.ready.fetch_add(new, Ordering::Relaxed);
    if new == 0 && !busy && cleared {
        counts.quiet.fetch_add(1, Ordering::Relaxed);
    } else {
        counts.quiet.store(0, Ordering::Relaxed);
    }
    // The passes have asked for this frame's pipelines by now. While the
    // window is minimized (0x0), render passes do not run so `asked` stays 0;
    // do not advance `passes_ready` until a real frame draws.
    if minimized {
        counts.asked.store(0, Ordering::Relaxed);
        counts.passes_ready.store(0, Ordering::Relaxed);
    } else if counts.asked.swap(0, Ordering::Relaxed) == 0 {
        counts.passes_ready.fetch_add(1, Ordering::Relaxed);
    } else {
        counts.passes_ready.store(0, Ordering::Relaxed);
    }
}

/// A pipeline's label, for the log.
fn label(pipeline: &bevy::render::render_resource::CachedPipeline) -> String {
    let label = match &pipeline.descriptor {
        PipelineDescriptor::RenderPipelineDescriptor(descriptor) => &descriptor.label,
        PipelineDescriptor::ComputePipelineDescriptor(descriptor) => &descriptor.label,
        PipelineDescriptor::MeshPipelineDescriptor(descriptor) => &descriptor.label,
    };
    label.as_deref().unwrap_or("(no label)").to_string()
}

/// What a pipeline was specialized for, for the log. It names the shaders
/// and their definitions. For a render pipeline it also names the vertex
/// layouts, the topology, the culled face, the sample count, the depth
/// format and test, and each target's format and blend.
fn key(pipeline: &bevy::render::render_resource::CachedPipeline) -> String {
    let shader = |shader: &Handle<bevy::shader::Shader>| {
        shader
            .path()
            .map_or_else(|| format!("{:?}", shader.id()), ToString::to_string)
    };
    let defs = |defs: &[bevy::shader::ShaderDefVal]| {
        defs.iter()
            .map(|def| match def {
                bevy::shader::ShaderDefVal::Bool(name, true) => name.to_string(),
                bevy::shader::ShaderDefVal::Bool(name, false) => format!("{name}=false"),
                bevy::shader::ShaderDefVal::Int(name, value) => format!("{name}={value}"),
                bevy::shader::ShaderDefVal::UInt(name, value) => format!("{name}={value}"),
            })
            .collect::<Vec<_>>()
            .join(" ")
    };
    match &pipeline.descriptor {
        PipelineDescriptor::RenderPipelineDescriptor(descriptor) => {
            let vertex = &descriptor.vertex;
            let layouts: Vec<Vec<String>> = (vertex.buffers.iter())
                .map(|buffer| {
                    (buffer.attributes.iter())
                        .map(|attribute| {
                            format!("{}:{:?}", attribute.shader_location, attribute.format)
                        })
                        .collect()
                })
                .collect();
            let fragment = descriptor.fragment.as_ref().map(|fragment| {
                let targets: Vec<String> = (fragment.targets.iter())
                    .map(|target| {
                        target.as_ref().map_or("none".to_string(), |target| {
                            format!("{:?} blend {:?}", target.format, target.blend)
                        })
                    })
                    .collect();
                format!(
                    "fragment {} [{}] targets {targets:?}",
                    shader(&fragment.shader),
                    defs(&fragment.shader_defs)
                )
            });
            format!(
                "vertex {} [{}] layouts {layouts:?}; {:?}; cull {:?}; {} samples; depth {:?}; {}",
                shader(&vertex.shader),
                defs(&vertex.shader_defs),
                descriptor.primitive.topology,
                descriptor.primitive.cull_mode,
                descriptor.multisample.count,
                (descriptor.depth_stencil.as_ref()).map(|depth| (
                    depth.format,
                    depth.depth_write_enabled,
                    depth.depth_compare
                )),
                fragment.unwrap_or("no fragment".to_string()),
            )
        }
        PipelineDescriptor::ComputePipelineDescriptor(descriptor) => format!(
            "compute {} [{}]",
            shader(&descriptor.shader),
            defs(&descriptor.shader_defs)
        ),
        // kjk makes no task and mesh shader pipelines.
        PipelineDescriptor::MeshPipelineDescriptor(_) => "mesh shader pipeline".to_string(),
    }
}

/// The pipelines compiled after a warm-up so far, in the dumps' facts.
fn facts(compiled: Res<Compiled>, mut facts: ResMut<console::DumpFacts>) {
    if !facts.wanted() {
        return;
    }
    facts.0.insert(
        "late_pipelines".into(),
        serde_json::json!(compiled.0.late.load(Ordering::Relaxed)),
    );
}

/// The vertex attributes a remembered layout can name: those the scene's
/// meshes are made of.
const ATTRIBUTES: [(&str, MeshVertexAttribute); 11] = [
    ("position", Mesh::ATTRIBUTE_POSITION),
    ("normal", Mesh::ATTRIBUTE_NORMAL),
    ("uv0", Mesh::ATTRIBUTE_UV_0),
    ("uv1", Mesh::ATTRIBUTE_UV_1),
    ("colour", Mesh::ATTRIBUTE_COLOR),
    ("joints", Mesh::ATTRIBUTE_JOINT_INDEX),
    ("weights", Mesh::ATTRIBUTE_JOINT_WEIGHT),
    ("sway", crate::grass::SWAY),
    ("base", crate::grass::BASE),
    ("ground", crate::grass::GROUND),
    ("dangly", crate::dangly::SLOT),
];

const TOPOLOGIES: [(&str, PrimitiveTopology); 5] = [
    ("triangles", PrimitiveTopology::TriangleList),
    ("strip", PrimitiveTopology::TriangleStrip),
    ("lines", PrimitiveTopology::LineList),
    ("line-strip", PrimitiveTopology::LineStrip),
    ("points", PrimitiveTopology::PointList),
];

const PAIRS: &str = "warmup/pairs";

fn pairs_key(module: &str) -> store::Key {
    let normalized = module.to_ascii_lowercase();
    store::Key::of("warmup-pairs-v12", &[normalized.as_bytes()])
}

/// Core dismemberment pipelines warmed on every scene so the first planar cut
/// never hits a late pipeline compile or 1-frame prepass/opaque black flash.
const DISMEMBER_PAIRS: [&str; 9] = [
    "odyssey opaque 0 0 0 0 0 1 0 0 0 0 0 0 1 0 0 0 0 0 0 0 0 triangles skinned position,normal,uv0,colour,weights,joints",
    "odyssey opaque 0 0 0 0 0 1 0 0 0 0 0 0 1 0 0 0 0 1 0 0 0 triangles skinned position,normal,uv0,colour,weights,joints",
    "odyssey opaque 0 0 0 0 0 1 0 0 0 0 0 0 1 0 0 0 0 0 0 0 0 triangles rigid position,normal,uv0,colour",
    "odyssey opaque 0 0 0 0 0 1 0 0 0 0 0 0 1 0 0 0 0 1 0 0 0 triangles rigid position,normal,uv0,colour",
    "odyssey opaque 0 0 0 0 0 0 0 0 0 0 0 0 1 0 0 0 0 1 0 0 0 triangles skinned position,normal,uv0,uv1,colour,weights,joints",
    "odyssey opaque_alpha 0 0 0 0 0 0 0 0 0 0 0 0 1 0 0 0 0 1 0 0 0 triangles skinned position,normal,uv0,uv1,colour,weights,joints",
    "odyssey opaque 0 0 0 0 0 0 0 0 0 0 0 0 1 0 0 0 0 0 0 0 0 triangles rigid position,normal,uv0,uv1,colour",
    "odyssey opaque 0 0 0 0 0 0 0 0 0 0 0 0 1 0 0 0 0 1 0 0 0 triangles rigid position,normal,uv0,uv1,colour",
    "odyssey additive 0 0 0 0 0 0 0 1 0 0 0 0 1 1 0 0 0 0 0 0 0 triangles rigid position,normal,uv0,colour",
];

/// Small core set used on a completely cold store before any area pairs have
/// been learned.
const CORE_PAIRS: [&str; 19] = [
    "odyssey opaque 1 0 0 0 0 0 0 0 0 0 0 0 1 0 0 0 0 1 0 0 0 triangles rigid position,normal,uv0,uv1,colour",
    "odyssey opaque 1 0 0 0 0 0 0 0 0 0 1 0 1 0 1 0 0 1 0 0 0 triangles rigid position,normal,uv0,uv1,colour",
    "odyssey opaque 1 0 0 0 0 0 0 0 0 0 0 0 1 0 0 0 0 1 0 0 0 triangles skinned position,normal,uv0,uv1,colour,weights,joints",
    "odyssey opaque 0 0 0 0 0 0 0 0 0 0 0 0 1 0 0 0 0 1 0 0 0 triangles skinned position,normal,uv0,uv1,colour,weights,joints",
    "odyssey opaque 1 0 0 0 0 0 0 0 0 0 0 0 1 0 0 0 0 1 0 0 0 triangles rigid position,normal,uv0,uv1,colour,dangly",
    "odyssey opaque 0 0 0 0 0 1 0 0 0 0 0 0 1 0 0 0 0 1 0 0 0 triangles skinned position,normal,uv0,colour,weights,joints",
    "odyssey opaque 0 0 0 0 0 1 0 0 0 0 0 0 1 0 0 0 0 1 0 0 0 triangles rigid position,normal,uv0,colour",
    "odyssey opaque_alpha 1 0 0 1 0 0 0 0 0 0 0 1 1 0 0 0 0 1 0 0 0 triangles rigid position,normal,uv0,uv1,colour",
    "odyssey opaque_alpha 1 0 0 1 1 0 0 0 0 0 0 1 1 0 0 0 0 1 0 0 0 triangles rigid position,normal,uv0,uv1,colour",
    "odyssey opaque_alpha 1 0 0 0 0 0 0 0 0 0 0 0 1 0 0 0 0 1 0 0 0 triangles skinned position,normal,uv0,uv1,colour,weights,joints",
    "odyssey opaque_alpha 0 0 0 0 0 0 0 0 0 0 0 0 1 0 0 0 0 1 0 0 0 triangles skinned position,normal,uv0,uv1,colour,weights,joints",
    "odyssey cutout 1 0 0 1 0 0 0 0 0 0 0 1 1 0 0 0 0 1 0 0 0 triangles rigid position,normal,uv0,uv1,colour",
    "odyssey blend 0 0 0 0 0 0 0 0 0 0 0 0 1 0 0 0 0 0 0 0 0 triangles rigid position,normal,uv0,uv1,colour",
    "odyssey blend 1 0 0 0 0 0 0 0 0 0 0 0 1 0 0 0 0 0 0 0 0 triangles rigid position,normal,uv0,uv1,colour",
    "odyssey blend 0 1 0 0 0 0 0 0 0 0 0 0 1 1 0 0 0 0 0 0 0 triangles rigid position,normal,uv0,colour",
    "odyssey additive 0 1 0 0 0 0 0 0 0 0 0 0 1 1 0 0 0 0 0 0 0 triangles rigid position,normal,uv0,colour",
    "odyssey additive 0 0 0 0 0 0 0 1 0 0 0 0 1 1 0 0 0 0 0 0 0 triangles rigid position,normal,uv0,colour",
    "odyssey add_one 0 1 1 0 0 0 0 0 0 0 0 0 1 1 0 0 0 0 0 0 0 triangles rigid position,normal,uv0,uv1,colour",
    "odyssey modulate 0 1 1 0 0 0 0 0 0 0 0 0 1 1 0 0 0 0 0 0 0 triangles rigid position,normal,uv0,uv1,colour",
];

/// A triangle with the screens' vertex layout (`ui_view::run_mesh`).
fn screens_mesh() -> Mesh {
    Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::RENDER_WORLD,
    )
    .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, vec![[0.0f32; 3]; 3])
    .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, vec![[0.0f32; 2]; 3])
    .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, vec![[1.0f32; 4]; 3])
    .with_inserted_indices(Indices::U32(vec![0, 1, 2]))
}

/// A mesh's vertex layout: its attributes, their formats and its topology
/// (what a mesh brings to its pipeline).
type Shape = (
    Vec<(MeshVertexAttributeId, VertexFormat)>,
    PrimitiveTopology,
);

fn shape(data: &Mesh) -> Option<Shape> {
    let attributes = data.try_attributes().ok()?;
    Some((
        attributes
            .map(|(attribute, _)| (attribute.id, attribute.format))
            .collect(),
        data.primitive_topology(),
    ))
}

/// Each mesh's layout, noted when the mesh is added or changed, while its
/// data can still be read. A mesh made for the render world only
/// (`RenderAssetUsages::RENDER_WORLD`) has no data in the main world once
/// it is drawn, so a warm-up after that could not tell its layout.
#[derive(Resource, Default)]
pub(crate) struct Shapes(HashMap<AssetId<Mesh>, Shape>);

/// Notes the layout of each mesh added or changed this frame, and forgets
/// the meshes that are gone. It runs after the asset events are sent and
/// before the frame's meshes go to the render world.
fn note_shapes(
    mut events: MessageReader<AssetEvent<Mesh>>,
    meshes: Res<Assets<Mesh>>,
    mut shapes: ResMut<Shapes>,
) {
    for event in events.read() {
        match *event {
            AssetEvent::Added { id } | AssetEvent::Modified { id } => {
                // A mesh kept in the main world can be read when needed.
                let Some(data) = meshes.get(id) else {
                    continue;
                };
                if data.asset_usage.contains(RenderAssetUsages::MAIN_WORLD)
                    || shapes.0.contains_key(&id)
                {
                    continue;
                }
                if let Some(shape) = shape(data) {
                    shapes.0.insert(id, shape);
                }
            }
            AssetEvent::Removed { id } | AssetEvent::Unused { id } => {
                shapes.0.remove(&id);
            }
            AssetEvent::LoadedWithDependencies { .. } => {}
        }
    }
}

/// A mesh's layout, read from its data. A mesh whose data has gone to the
/// render world falls back to the layout noted in `Shapes`.
fn shape_of(meshes: &Assets<Mesh>, shapes: &Shapes, mesh: &Handle<Mesh>) -> Option<Shape> {
    (meshes.get(mesh).and_then(shape)).or_else(|| shapes.0.get(&mesh.id()).cloned())
}

fn shape_line(
    (meshes, shapes): (&Assets<Mesh>, &Shapes),
    mesh: &Handle<Mesh>,
    skin: Option<&SkinnedMesh>,
) -> Option<String> {
    let (attributes, topology) = shape_of(meshes, shapes, mesh)?;
    let topology = TOPOLOGIES.iter().find(|(_, known)| *known == topology)?.0;
    let names = attributes
        .iter()
        .map(|(id, _)| {
            ATTRIBUTES
                .iter()
                .find(|(_, known)| known.id == *id)
                .map(|(name, _)| *name)
        })
        .collect::<Option<Vec<_>>>()?;
    let skinned = if skin.is_some() { "skinned" } else { "rigid" };
    Some(format!("{topology} {skinned} {}", names.join(",")))
}

fn remembered_pairs(store: &store::Store, module: &str) -> Vec<String> {
    store
        .get(PAIRS, &pairs_key(module))
        .and_then(|bytes| String::from_utf8(bytes).ok())
        .map(|text| {
            text.lines()
                .filter(|line| !line.is_empty())
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_else(Vec::new)
}

/// Adds `new` to the exact pairs remembered for `module` in the store.
fn remember_pairs(module: &str, new: &[String]) {
    let Some(store) = store::Store::open() else {
        return;
    };
    let mut lines = remembered_pairs(&store, module);
    let before = lines.len();
    for line in new {
        if !lines.contains(line) {
            lines.push(line.clone());
        }
    }
    if lines.len() > before {
        let _ = store.put(PAIRS, &pairs_key(module), lines.join("\n").as_bytes());
    }
}

/// Spawns stand-ins for any dynamic scene entities added while a scene warm-up
/// is still in progress so their pipelines compile behind the loading screen.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn extend(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut bindposes: ResMut<Assets<SkinnedMeshInverseBindposes>>,
    mut materials: WarmMaterials,
    shapes: Option<Res<Shapes>>,
    compiled: Option<Res<Compiled>>,
    mut warmup: ResMut<Warmup>,
    warmed: Res<WarmedSet>,
    module: Option<Res<WarmupModule>>,
    odyssey: OdysseyEntity<(
        Without<StandIn>,
        Or<(Added<Mesh3d>, Changed<MeshMaterial3d<OdysseyMaterial>>)>,
    )>,
    glow: GlowEntity<(
        Without<StandIn>,
        Or<(Added<Mesh3d>, Changed<MeshMaterial3d<GlowMaterial>>)>,
    )>,
    refracting: Query<
        MeshData,
        (
            With<MeshMaterial3d<RefractionMaterial>>,
            Without<StandIn>,
            Or<(Added<Mesh3d>, Changed<MeshMaterial3d<RefractionMaterial>>)>,
        ),
    >,
    grassy: Query<
        MeshData,
        (
            With<MeshMaterial3d<GrassMaterial>>,
            Without<StandIn>,
            Or<(Added<Mesh3d>, Changed<MeshMaterial3d<GrassMaterial>>)>,
        ),
    >,
) {
    if !warmup.scene
        || (odyssey.is_empty() && glow.is_empty() && refracting.is_empty() && grassy.is_empty())
    {
        return;
    }
    let (Some(shapes), Some(compiled)) = (shapes, compiled) else {
        return;
    };
    let pairs = collect_pairs(
        (&*meshes, &*shapes),
        &materials.odyssey,
        &materials.glow,
        odyssey.iter(),
        glow.iter(),
        refracting.iter(),
        grassy.iter(),
    );
    let same_camera = warmed.camera_key == Some(warmup.camera_key);
    let added: Vec<String> = pairs
        .into_iter()
        .filter(|pair| {
            !warmup.lines.contains(pair) && (!same_camera || !warmed.lines.contains(pair))
        })
        .collect();
    if added.is_empty() {
        return;
    }
    let spawned = spawn_pair_stand_ins(
        &mut commands,
        &added,
        false,
        &mut meshes,
        &mut bindposes,
        &mut materials,
    );
    warmup.stand_ins.extend(spawned);
    warmup.lines.extend(added.iter().cloned());
    warmup.frame = compiled.frames();
    if let Some(module) = module.as_deref().and_then(|m| m.0.as_deref()) {
        remember_pairs(module, &added);
    }
}

/// Remembers exact pairs of meshes spawned after a scene's warm-up.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn learn(
    meshes: Res<Assets<Mesh>>,
    shapes: Res<Shapes>,
    odyssey_assets: Res<Assets<OdysseyMaterial>>,
    glow_assets: Res<Assets<GlowMaterial>>,
    module: Option<Res<WarmupModule>>,
    odyssey: OdysseyEntity<(
        Without<StandIn>,
        Or<(Added<Mesh3d>, Changed<MeshMaterial3d<OdysseyMaterial>>)>,
    )>,
    glow: GlowEntity<(
        Without<StandIn>,
        Or<(Added<Mesh3d>, Changed<MeshMaterial3d<GlowMaterial>>)>,
    )>,
    refracting: Query<
        MeshData,
        (
            With<MeshMaterial3d<RefractionMaterial>>,
            Without<StandIn>,
            Or<(Added<Mesh3d>, Changed<MeshMaterial3d<RefractionMaterial>>)>,
        ),
    >,
    grassy: Query<
        MeshData,
        (
            With<MeshMaterial3d<GrassMaterial>>,
            Without<StandIn>,
            Or<(Added<Mesh3d>, Changed<MeshMaterial3d<GrassMaterial>>)>,
        ),
    >,
    mut known: Local<HashSet<String>>,
) {
    if odyssey.is_empty() && glow.is_empty() && refracting.is_empty() && grassy.is_empty() {
        return;
    }
    let read = (&*meshes, &*shapes);
    let pairs = collect_pairs(
        read,
        &odyssey_assets,
        &glow_assets,
        odyssey.iter(),
        glow.iter(),
        refracting.iter(),
        grassy.iter(),
    );
    let new: Vec<String> = pairs
        .into_iter()
        .filter(|pair| known.insert(pair.clone()))
        .collect();
    if !new.is_empty()
        && let Some(module) = module.as_deref().and_then(|m| m.0.as_deref())
    {
        remember_pairs(module, &new);
    }
}

/// A mesh of one triangle with the given topology, skinning and attributes.
fn made_shape(
    topology: &str,
    skinned: &str,
    attrs: &str,
    meshes: &mut Assets<Mesh>,
    bindposes: &mut Assets<SkinnedMeshInverseBindposes>,
) -> Option<Sample> {
    let topology = TOPOLOGIES.iter().find(|(name, _)| *name == topology)?.1;
    let skinned = match skinned {
        "skinned" => true,
        "rigid" => false,
        _ => return None,
    };
    let mut mesh = Mesh::new(topology, RenderAssetUsages::RENDER_WORLD);
    for name in attrs.split(',') {
        let attribute = ATTRIBUTES.iter().find(|(known, _)| *known == name)?.1;
        let values = match name {
            "uv0" | "uv1" => VertexAttributeValues::Float32x2(vec![[0.0; 2]; 3]),
            "colour" | "weights" => VertexAttributeValues::Float32x4(vec![[1.0, 0.0, 0.0, 0.0]; 3]),
            "joints" => VertexAttributeValues::Uint16x4(vec![[0; 4]; 3]),
            "sway" => VertexAttributeValues::Float32(vec![0.0; 3]),
            "dangly" => VertexAttributeValues::Uint32(vec![0; 3]),
            _ => VertexAttributeValues::Float32x3(vec![[0.0; 3]; 3]),
        };
        mesh.insert_attribute(attribute, values);
    }
    mesh.insert_indices(Indices::U32(vec![0, 1, 2]));
    let skin = skinned.then(|| SkinnedMesh {
        inverse_bindposes: bindposes.add(SkinnedMeshInverseBindposes::from(vec![Mat4::IDENTITY])),
        joints: vec![Entity::PLACEHOLDER],
    });
    Some((meshes.add(mesh), skin))
}

/// How many pairs `prewarm` draws for the first time in one frame. On macOS
/// the render thread compiles every new pipeline of a frame before that
/// frame ends, and the main thread waits for it. With all the pairs in one
/// frame, that frame lasted about 200 ms, and the main thread could not
/// install the loaded session or spawn its scene in the meantime. On platforms
/// with async pipeline compilation, submit the whole batch at once so all
/// worker threads stay saturated from frame 1.
const PREWARM_BATCH: usize = if cfg!(target_os = "macos") { 4 } else { 64 };

/// The pairs `prewarm` has not drawn yet. `prewarm_more` draws the next
/// `PREWARM_BATCH` of them each frame.
#[derive(Resource)]
pub(crate) struct PrewarmQueue(Vec<String>);

/// Adds the next pairs of the queue to the warm-up under way. The queue is
/// dropped when no warm-up is under way any more.
fn prewarm_more(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut bindposes: ResMut<Assets<SkinnedMeshInverseBindposes>>,
    mut materials: WarmMaterials,
    mut queue: ResMut<PrewarmQueue>,
    warmup: Option<ResMut<Warmup>>,
    compiled: Res<Compiled>,
) {
    let Some(mut warmup) = warmup else {
        commands.remove_resource::<PrewarmQueue>();
        return;
    };
    let count = queue.0.len().min(PREWARM_BATCH);
    let batch: Vec<String> = queue.0.drain(..count).collect();
    let spawned = spawn_pair_stand_ins(
        &mut commands,
        &batch,
        false,
        &mut meshes,
        &mut bindposes,
        &mut materials,
    );
    warmup.stand_ins.extend(spawned);
    warmup.frame = compiled.frames();
    if queue.0.is_empty() {
        commands.remove_resource::<PrewarmQueue>();
    }
}

/// While a session loads behind the loading screen: every exact
/// `(MaterialSpec, MeshLayout)` pair remembered for the game (or `CORE_PAIRS`
/// on a cold store) drawn through a camera matching the scene's features.
#[allow(clippy::too_many_arguments)]
pub(crate) fn prewarm(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut bindposes: ResMut<Assets<SkinnedMeshInverseBindposes>>,
    mut materials: WarmMaterials,
    screen: Query<Option<&RenderTarget>, With<Camera2d>>,
    compiled: Option<Res<Compiled>>,
    features: crate::scene::SceneCameraFeatures,
    module: Option<Res<WarmupModule>>,
) {
    let Some(compiled) = compiled else {
        return;
    };
    let module = module.as_deref().and_then(|m| m.0.clone());
    let stored = module
        .as_deref()
        .and_then(|module| Some(remembered_pairs(&store::Store::open()?, module)))
        .unwrap_or_else(Vec::new);
    let mut pairs: Vec<String> = if stored.is_empty() {
        CORE_PAIRS.iter().map(|s| (*s).to_string()).collect()
    } else {
        stored
    };
    if crate::saber_capsule::enabled() && !pairs.iter().any(|pair| pair == "capsule") {
        pairs.push("capsule".into());
    }
    let target = screen.iter().flatten().next().cloned();
    let stands = PrewarmStands {
        commands: &mut commands,
        meshes: &mut meshes,
        bindposes: &mut bindposes,
        materials: &mut materials,
    };
    stands.begin(
        &compiled,
        &features,
        target,
        module,
        pairs,
        true,
        "pipeline pre-warm (loading)",
    );
}

/// The camera of an install's pipeline pre-warm (`prewarm_install`). It is
/// not one of the scene's cameras (`lifecycle_view::SceneCamera`), so the
/// views that place, rest or read the scene's camera leave it alone while
/// the area left is still drawn. A session's pre-warm (`prewarm`) begins
/// before the session's first scene exists, and its camera stays among the
/// scene's cameras. The views that keep the cameras' features in step with
/// the settings and the scene then keep its features in step too. Without
/// that, the first warm-up of a run compiled 35 more pipelines.
#[derive(Component)]
pub struct PrewarmCamera;

/// What `prewarm` and `prewarm_install` draw their stand-ins with.
struct PrewarmStands<'a, 'w, 's, 'm> {
    commands: &'a mut Commands<'w, 's>,
    meshes: &'a mut Assets<Mesh>,
    bindposes: &'a mut Assets<SkinnedMeshInverseBindposes>,
    materials: &'a mut WarmMaterials<'m>,
}

impl PrewarmStands<'_, '_, '_, '_> {
    /// Draws `pairs` through a camera of their own that carries the scene's
    /// camera features and draws into `target` (none: the window). The
    /// first `PREWARM_BATCH` pairs are drawn now, and `prewarm_more` draws
    /// the rest, a batch a frame. `module` is the module the pairs are
    /// remembered for. Returns the camera.
    #[allow(clippy::too_many_arguments)]
    fn begin(
        self,
        compiled: &Compiled,
        features: &crate::scene::SceneCameraFeatures,
        target: Option<RenderTarget>,
        module: Option<String>,
        pairs: Vec<String>,
        include_ui: bool,
        phase: &'static str,
    ) -> Entity {
        let first = pairs.len().min(PREWARM_BATCH);
        let mut spawned = spawn_pair_stand_ins(
            self.commands,
            &pairs[..first],
            include_ui,
            self.meshes,
            self.bindposes,
            self.materials,
        );
        if first < pairs.len() {
            self.commands
                .insert_resource(PrewarmQueue(pairs[first..].to_vec()));
        }
        let mut camera = self.commands.spawn((
            crate::scene::camera_view(),
            Camera {
                // Render before the main menu's 3D backdrop (`order: -5`),
                // the scene's cameras and the UI (`order: 0`), so that a
                // pre-warm never clears over them.
                order: -10,
                ..default()
            },
            RenderLayers::layer(LAYER),
        ));
        if let Some(target) = target {
            camera.insert(target);
        }
        crate::scene::attach_camera_features(&mut camera, features);
        let camera = camera.id();
        spawned.push(camera);
        let mut warmup = Warmup::begin(
            compiled,
            spawned,
            phase,
            false,
            features.pipeline_key(),
            pairs,
        );
        warmup.module = module;
        self.commands.insert_resource(warmup);
        camera
    }
}

/// While a module installs during play (an area change, or a save loaded in
/// play), the pairs remembered for it that this run has not drawn yet are
/// drawn behind the loading screen, as `prewarm` draws a session's. The
/// module is planned on a thread of its own for 200 to 350 ms, and the
/// render thread has little else to do meanwhile. On macOS the render
/// thread compiles each new pipeline before its frame ends: an area's took
/// 50 to 160 ms after its scene was spawned, and the loading screen waited
/// for them. The scene's warm-up (`start`) now finds them compiled. The
/// camera draws where the scene's cameras draw, with their features, so
/// that its pipelines are the ones the scene's meshes ask for.
#[allow(clippy::too_many_arguments)]
fn prewarm_install(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut bindposes: ResMut<Assets<SkinnedMeshInverseBindposes>>,
    mut materials: WarmMaterials,
    loading: Res<crate::sim_host::Loading>,
    scene_cameras: Query<Option<&RenderTarget>, With<crate::scene::FlyCamera>>,
    (compiled, warmup, warmed): (Option<Res<Compiled>>, Option<Res<Warmup>>, Res<WarmedSet>),
    features: crate::scene::SceneCameraFeatures,
    mut seen: Local<Option<Instant>>,
) {
    // A new install under way: started, not committed yet.
    let Some(started) = loading
        .started
        .filter(|_| loading.active && loading.committed.is_none())
    else {
        return;
    };
    if *seen == Some(started) {
        return;
    }
    // With DLSS or FSR the pre-warm waits until the loading screen covers
    // the area left, 150 ms into the install. Its camera then cannot show in
    // the frames the player sees.
    if features.vendor_upscaler() && !crate::lifecycle_view::screen_up(&loading) {
        return;
    }
    *seen = Some(started);
    // Only once a scene was warmed with the cameras the next one will have;
    // a session's first scene has `prewarm`.
    let Some(compiled) = compiled else {
        return;
    };
    let camera_key = features.pipeline_key();
    if warmup.is_some() || !warmed.scene_warmed || warmed.camera_key != Some(camera_key) {
        return;
    }
    let Some(store) = store::Store::open() else {
        return;
    };
    let pairs: Vec<String> = remembered_pairs(&store, &loading.module)
        .into_iter()
        .filter(|pair| !warmed.lines.contains(pair))
        .collect();
    info!(
        target: "pipelines",
        module = %loading.module,
        pairs = pairs.len(),
        "pipeline pre-warm (install): the module's remembered pairs not drawn yet"
    );
    let Some(target) = scene_cameras.iter().next().filter(|_| !pairs.is_empty()) else {
        return;
    };
    let target = target.cloned();
    let stands = PrewarmStands {
        commands: &mut commands,
        meshes: &mut meshes,
        bindposes: &mut bindposes,
        materials: &mut materials,
    };
    let camera = stands.begin(
        &compiled,
        &features,
        target,
        Some(loading.module.clone()),
        pairs,
        false,
        "pipeline pre-warm (install)",
    );
    commands.entity(camera).insert(PrewarmCamera);
}

/// Verifies every `CORE_PAIRS` entry parses through `spawn_pair_stand_ins` and
/// round-trips through `format_odyssey_pair` without being silently skipped.
#[cfg(feature = "probes")]
pub(crate) fn core_pairs_probe() -> Result<String, String> {
    use bevy::ecs::system::SystemState;

    let mut world = World::new();
    world.init_resource::<Assets<Mesh>>();
    world.init_resource::<Assets<SkinnedMeshInverseBindposes>>();
    world.init_resource::<Assets<OdysseyMaterial>>();
    world.init_resource::<Assets<RefractionMaterial>>();
    world.init_resource::<Assets<GrassMaterial>>();
    world.init_resource::<Assets<GlowMaterial>>();
    world.init_resource::<Assets<crate::saber_capsule::CapsuleMaterial>>();

    let pairs: Vec<String> = CORE_PAIRS.iter().map(|s| (*s).to_string()).collect();
    type StandInParams<'w, 's> = (
        Commands<'w, 's>,
        ResMut<'w, Assets<Mesh>>,
        ResMut<'w, Assets<SkinnedMeshInverseBindposes>>,
        WarmMaterials<'w>,
    );
    let mut state: SystemState<StandInParams<'_, '_>> = SystemState::new(&mut world);
    let spawned = {
        let (mut commands, mut meshes, mut bindposes, mut materials) = state
            .get_mut(&mut world)
            .map_err(|e| format!("system state: {e:?}"))?;
        spawn_pair_stand_ins(
            &mut commands,
            &pairs,
            false,
            &mut meshes,
            &mut bindposes,
            &mut materials,
        )
    };
    state.apply(&mut world);
    if spawned.len() != CORE_PAIRS.len() {
        return Err(format!(
            "spawned {} of {} CORE_PAIRS",
            spawned.len(),
            CORE_PAIRS.len()
        ));
    }
    let materials = world.resource::<Assets<OdysseyMaterial>>();
    for (entity, line) in spawned.iter().zip(&pairs) {
        let handle = world
            .get::<MeshMaterial3d<OdysseyMaterial>>(*entity)
            .ok_or_else(|| format!("missing material on stand-in for {line}"))?;
        let mat = materials
            .get(&handle.0)
            .ok_or_else(|| format!("missing material asset for {line}"))?;
        // The word "odyssey", the surface, the flags, then the shape's three words.
        let words = ODYSSEY_FLAGS + 5;
        let shape = line
            .split_whitespace()
            .skip(ODYSSEY_FLAGS + 2)
            .collect::<Vec<_>>()
            .join(" ");
        let round_trip = format_odyssey_pair(mat.warmup_spec(), &shape);
        let mut round_trip_words: Vec<_> = round_trip.split_whitespace().collect();
        let mut line_words: Vec<_> = line.split_whitespace().collect();
        if round_trip_words.len() != words || line_words.len() != words {
            return Err(format!("token count mismatch: {round_trip:?} vs {line:?}"));
        }
        // `WarmupSpec::cut` only applies to `Opaque | Mask(_)` (`warmup_spec`).
        if line_words[1] == "opaque_alpha" {
            round_trip_words[5] = "0";
            line_words[5] = "0";
        }
        if round_trip_words != line_words {
            return Err(format!("round-trip mismatch: {round_trip:?} != {line:?}"));
        }
    }
    Ok(format!(
        "{} CORE_PAIRS parsed and round-tripped",
        spawned.len()
    ))
}
