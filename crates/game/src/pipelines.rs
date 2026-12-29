//! Which render pipelines are compiled, as the render world tells the main
//! world, and the state of the pipelines' warm-up (`warmup`) that the views
//! wait on: whether one is under way, the module whose pipelines it warms,
//! and the layer its stand-ins are drawn on.

use bevy::platform::collections::{HashMap, HashSet};
use bevy::prelude::*;
use bevy::render::render_resource::{
    CachedComputePipelineId, CachedPipelineState, CachedRenderPipelineId, ComputePipeline,
    PipelineCache, PipelineDescriptor, RenderPipeline,
};
use bevy::render::{Render, RenderSystems};
use bevy::shader::ShaderCacheError;
use std::sync::atomic::{AtomicU8, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Instant;

/// A layer only the stand-ins are on, besides the scene's own. While the
/// loading screen waits for a new area's warm-up, the scene's cameras see
/// this layer alone, so they draw the stand-ins and nothing of the area
/// (`lifecycle_view::hold_scene`).
pub const LAYER: usize = 12;

/// The log's message for a pipeline compiled after a warm-up, which the
/// bench looks for.
pub const LATE_PIPELINE: &str = "a pipeline compiled after the warm-up";

/// `Counts::stage`, after 0 (no warm-up yet): one under way, one done.
pub(crate) const WARMING: u8 = 1;

pub(crate) const WARM: u8 = 2;

/// What the render world has compiled, shared with the main world.
#[derive(Resource, Clone, Default)]
pub struct Compiled(Arc<Counts>);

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
    /// compiling. On macOS a pipeline that no warm-up covers is compiled
    /// the frame it is asked for, so this is true at once there.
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

    /// Makes the scene wait another frame for a pass that has not finished
    /// what the first picture of an area needs.
    pub fn wait(&self) {
        self.0.asked.fetch_add(1, Ordering::Relaxed);
    }

    /// A render pipeline a pass draws with this frame, once it is compiled.
    /// While it compiles the pass skips its work and the scene waits for
    /// it (`passes_ready`).
    pub fn render<'a>(
        &self,
        cache: &'a PipelineCache,
        id: CachedRenderPipelineId,
    ) -> Option<&'a RenderPipeline> {
        self.ask(cache, id.id(), cache.get_render_pipeline_state(id));
        cache.get_render_pipeline(id)
    }

    /// A compute pipeline a pass dispatches this frame, as `render`.
    pub fn compute<'a>(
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

    /// Has `cache` start background pipelines beside the ones found stuck
    /// (`watch`), which no picture waits for any more.
    pub fn pass_over_stuck(&self, cache: &mut PipelineCache) {
        let stuck = self.0.stuck.lock().unwrap_or_else(PoisonError::into_inner);
        cache.set_stuck(stuck.iter().copied());
    }

    /// How many render frames the render world has drawn.
    pub fn frames(&self) -> u64 {
        self.0.frames.load(Ordering::Relaxed)
    }

    /// How many pipelines the render world has compiled since it started.
    pub fn ready(&self) -> usize {
        self.0.ready.load(Ordering::Relaxed)
    }

    /// How many render frames in a row compiled nothing and left nothing
    /// waiting but stuck pipelines.
    pub fn quiet_frames(&self) -> u64 {
        self.0.quiet.load(Ordering::Relaxed)
    }

    /// Whether a warm-up is under way.
    pub fn warming(&self) -> bool {
        self.0.stage.load(Ordering::Relaxed) == WARMING
    }

    /// Notes that a warm-up is under way.
    pub fn note_warming(&self) {
        bevy::render::render_resource::compile_new_off_thread(true);
        self.0.stage.store(WARMING, Ordering::Relaxed);
    }

    /// Notes that a warm-up ended: the scene's own leaves the pipelines
    /// warm, a pre-warm leaves them as if none had run.
    pub fn note_warmed(&self, scene: bool) {
        bevy::render::render_resource::compile_new_off_thread(false);
        self.0
            .stage
            .store(if scene { WARM } else { 0 }, Ordering::Relaxed);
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
pub struct WarmupModule(pub Option<String>);

/// The module whose pairs a scene's meshes are remembered under. A play
/// scene is named after its bodies and its module ("play pmbal in
/// end_m01aa", `play::compose`), but the loading screen's pre-warm knows only
/// the module (`kjk play --stage end_m01aa`). Both must use the same key, or
/// the pre-warm never finds what the scenes remembered.
pub fn module_of(scene: &str) -> String {
    let module = scene
        .rsplit_once(" in ")
        .map_or(scene, |(_, module)| module);
    module.to_ascii_lowercase()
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

/// The camera of a main-menu / launch pipeline pre-warm (`prewarm`). Kept
/// among scene cameras so camera-feature sync keeps its features in step
/// (avoiding ~35 extra pipelines on first scene), while `rest_scene` and
/// `host_composite` ignore it so it stays active until its pairs actually
/// compile.
#[derive(Component)]
pub struct MenuPrewarmCamera;

/// Present while a warm-up draws its stand-ins: from the frame its stand-ins
/// are spawned until they are gone (`warmup::start`, `warmup::prewarm`,
/// `warmup::finish`). The views wait on it.
#[derive(Resource)]
pub struct WarmingUp;

/// Where the warm-up's pre-warm of a session's pipelines runs: once in
/// `PostStartup` when `PrewarmAtLaunch` is present, and in `Update` while
/// `PrewarmInMenu` is. The pre-warm removes the resource that asked for it.
/// The session flow asks for it, and adds the conditions it waits for (the
/// main menu shown, no session loading) to the set in `Update`.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct Prewarm;

/// Asks for a pre-warm once the screen's camera is made, at launch (`Prewarm`).
#[derive(Resource)]
pub struct PrewarmAtLaunch;

/// Asks for a pre-warm in `Update`, as soon as the conditions the session
/// flow put on `Prewarm` hold.
#[derive(Resource)]
pub struct PrewarmInMenu;

/// Where the warm-up of a new scene starts in `Update`, for the systems that
/// must run before it or after it.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct WarmupStart;

/// On a hidden entity that a creature made in play is spawned under
/// (`made`), when the game draws with a renderer. Bevy compiles a mesh's
/// pipelines the first time the mesh is drawn, and until then it leaves the
/// mesh out. A creature whose meshes need a pipeline nobody compiled yet
/// would show without those meshes. While this entity is hidden, the
/// warm-up (`warmup::show_when_compiled`) compiles the pipelines of the
/// creature's meshes through stand-ins. Once they are compiled, or at the
/// latest 150 milliseconds after the creature was spawned, it moves the
/// creature's models under this entity's parent, the scene's root, and
/// despawns this entity. A mesh whose own pipelines are still compiling
/// then is drawn with a substitute material whose pipelines are compiled
/// (`substitute`), until its own are.
#[derive(Component)]
pub struct ShowWhenCompiled {
    /// When the creature was spawned.
    pub since: Instant,
    /// How many frames the warm-up has looked at it.
    pub frames: u32,
    /// Whether its pairs are remembered for every area yet.
    pub remembered: bool,
}

impl ShowWhenCompiled {
    /// The hidden entity to spawn a creature made in play under, as a child
    /// of the scene's `root`.
    pub fn spawn(commands: &mut Commands, root: Entity) -> Entity {
        commands
            .spawn((
                ShowWhenCompiled {
                    since: Instant::now(),
                    frames: 0,
                    remembered: false,
                },
                Transform::IDENTITY,
                Visibility::Hidden,
                ChildOf(root),
            ))
            .id()
    }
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

/// Shares `compiled` with the render world, which counts into it what its
/// pipeline cache compiles (`watch`).
pub fn watch_render_world(render: &mut bevy::app::SubApp, compiled: Compiled) {
    render
        .insert_resource(compiled)
        .add_systems(Render, watch.in_set(RenderSystems::Cleanup))
        .add_systems(Render, warm_screenshots.in_set(RenderSystems::Queue));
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
        // A pipeline created in the background (`PipelineCache::set_background`)
        // holds back no warm-up and no picture, and it is never late.
        let background = cache.is_background(n);
        if waiting_set.contains(&n) && !stall.stuck.contains_key(&n) && !background {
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
        if background {
            continue;
        }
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
    // A mesh or a texture that waits for its upload is missing from the picture
    // (`load_memory::UPLOAD_PER_FRAME`).
    let uploaded = bevy::render::render_asset::uploads_held() == 0;
    if new == 0 && !busy && cleared && uploaded {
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
pub fn facts(compiled: Res<Compiled>, mut facts: ResMut<console::DumpFacts>) {
    if !facts.wanted() {
        return;
    }
    facts.0.insert(
        "late_pipelines".into(),
        serde_json::json!(compiled.0.late.load(Ordering::Relaxed)),
    );
}

/// The probes of the background lane on a graphics card (`kjk sim probes
/// --only "background pipelines"`, and the approved test
/// `background_pipeline_needed_now`).
#[cfg(feature = "probes")]
pub fn background_probes() -> sim::probe::Checks {
    vec![(
        "a pipeline waiting in the background lane is compiled once it is needed",
        needed_now_probe(),
    )]
}

/// Three pipelines are put into the background lane, where at most two are
/// created at once, so at least one is left waiting for its turn.
/// `block_on_render_pipeline`, which a camera's last pass calls, must return
/// with that one compiled, and it must no longer be in the lane.
#[cfg(feature = "probes")]
fn needed_now_probe() -> Result<String, String> {
    use bevy::render::render_resource::{
        ColorTargetState, ColorWrites, FragmentState, RenderPipelineDescriptor, TextureFormat,
        VertexState,
    };
    use bevy::render::renderer::RenderDevice;

    const SHADER: Handle<Shader> =
        bevy::asset::uuid_handle!("5a1c2f0e-6f0b-4a53-9a55-0f3f5f2f6d11");
    const SOURCE: &str = "
        @vertex fn vertex() -> @builtin(position) vec4<f32> { return vec4<f32>(0.0); }
        @fragment fn fragment() -> @location(0) vec4<f32> { return vec4<f32>(1.0); }
    ";
    crate::video_memory::ProbeDevice::with(None, |probe| {
        bevy::tasks::AsyncComputeTaskPool::get_or_init(bevy::tasks::TaskPool::new);
        let mut cache = PipelineCache::new(RenderDevice::new(probe.device.clone()), false);
        cache.set_shader(
            SHADER.id(),
            Shader::from_wgsl(SOURCE, "background_probe.wgsl"),
        );
        let ids = [(); 3].map(|()| {
            cache.queue_render_pipeline(RenderPipelineDescriptor {
                label: Some("background pipelines probe".into()),
                vertex: VertexState {
                    shader: SHADER,
                    entry_point: Some("vertex".into()),
                    ..default()
                },
                fragment: Some(FragmentState {
                    shader: SHADER,
                    entry_point: Some("fragment".into()),
                    targets: vec![Some(ColorTargetState {
                        format: TextureFormat::Rgba8Unorm,
                        blend: None,
                        write_mask: ColorWrites::ALL,
                    })],
                    ..default()
                }),
                ..default()
            })
        });
        cache.set_background(ids);
        cache.process_queue();
        let queued = |id: &CachedRenderPipelineId| {
            matches!(
                cache.get_render_pipeline_state(*id),
                CachedPipelineState::Queued
            )
        };
        let Some(waiting) = ids.into_iter().find(queued) else {
            return Err("all three pipelines started at once, so none waited for its turn".into());
        };
        cache.block_on_render_pipeline(waiting);
        if cache.get_render_pipeline(waiting).is_none() {
            return Err(format!(
                "the pipeline is not compiled after the wait: {:?}",
                cache.get_render_pipeline_state(waiting)
            ));
        }
        if cache.is_background(waiting.id()) {
            return Err("the pipeline is still in the background lane".into());
        }
        Ok(format!("{}: compiled when the wait ended", probe.name))
    })
}
