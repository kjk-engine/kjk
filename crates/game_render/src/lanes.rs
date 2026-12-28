//! Two lanes for the render pipelines that stand-ins compile.
//!
//! Bevy hands every queued pipeline to the async compute threads at once,
//! and they take them in turn. A warm-up ahead of need, such as of the pairs
//! a module's creatures may need later, could then queue dozens of
//! pipelines that compile for seconds each on a cold driver cache. A
//! pipeline that a creature on screen waits for would come after all of
//! them.
//!
//! So a stand-in that warms a pair ahead of need is marked `Background`.
//! Each frame, after the meshes are specialized, the main pass and prepass
//! pipelines of each such stand-in go into the pipeline cache's background
//! lane (`PipelineCache::set_background`), unless a mesh that is not such a
//! stand-in draws with them too. The cache starts a background pipeline
//! only after every urgent one is created, and creates 1 or 2 of them at
//! once, so the other async compute threads stay free. A pipeline that is
//! in the background lane holds back no warm-up and no picture
//! (`pipelines::watch`).
//!
//! A pipeline that no mesh draws with, such as a camera's last pass, goes
//! into the background lane through `Ahead`.
//!
//! A background pipeline stays in the background lane while it is queued
//! or being compiled, also after its stand-ins are gone, such as after a
//! switch of the lighting or the end of a session. Otherwise all those
//! pipelines would start at once in the urgent lane.

use bevy::pbr::{SpecializedMaterialPipelineCache, SpecializedPrepassMaterialPipelineCache};
use bevy::platform::collections::HashSet;
use bevy::prelude::*;
use bevy::render::render_resource::{CachedPipelineState, CachedRenderPipelineId, PipelineCache};
use bevy::render::sync_world::{MainEntity, MainEntityHashSet};
use bevy::render::{Extract, ExtractSchedule, Render, RenderApp, RenderSystems};
use kjk_game::pipelines::Compiled;

/// On a stand-in that warms a pair ahead of need. Its main pass and
/// prepass pipelines are created in the background lane.
#[derive(Component)]
pub(crate) struct Background;

/// Adds the lanes to the render world.
pub(crate) fn add_to(app: &mut App) {
    let Some(render) = app.get_sub_app_mut(RenderApp) else {
        return;
    };
    render
        .init_resource::<BackgroundStandIns>()
        .init_resource::<Ahead>()
        .add_systems(ExtractSchedule, extract)
        .add_systems(Render, sort.in_set(RenderSystems::Queue));
}

/// The stand-ins marked `Background`, by their entities in the main world.
#[derive(Resource, Default)]
struct BackgroundStandIns(MainEntityHashSet);

/// Pipelines queued ahead of need that no mesh draws with. Each goes into
/// the background lane until it is compiled.
#[derive(Resource, Default)]
pub struct Ahead(Vec<CachedRenderPipelineId>);

impl Ahead {
    /// Has `id`, queued in this frame, compiled in the background lane.
    pub fn compile(&mut self, id: CachedRenderPipelineId) {
        self.0.push(id);
    }
}

fn extract(
    mut background: ResMut<BackgroundStandIns>,
    stand_ins: Extract<Query<Entity, With<Background>>>,
) {
    background.0.clear();
    background.0.extend(stand_ins.iter().map(MainEntity::from));
}

/// Puts the main pass and prepass pipelines of each background stand-in
/// into the background lane, unless another mesh draws with them too, adds
/// those of `Ahead`, and keeps there each background pipeline still queued
/// or being compiled (`next_lane`). Every other pipeline is in the urgent
/// lane.
fn sort(
    background: Res<BackgroundStandIns>,
    mut ahead: ResMut<Ahead>,
    (main, prepass): (
        Option<Res<SpecializedMaterialPipelineCache>>,
        Option<Res<SpecializedPrepassMaterialPipelineCache>>,
    ),
    mut cache: ResMut<PipelineCache>,
    mut lane_now: Local<HashSet<CachedRenderPipelineId>>,
    compiled: Res<Compiled>,
) {
    if background.0.is_empty() && ahead.0.is_empty() && lane_now.is_empty() {
        return;
    }
    let (mut lane, shared) = lane(
        &background.0,
        drawn_with(main.as_deref(), prepass.as_deref()),
    );
    lane.extend(ahead.0.drain(..));
    let next = next_lane(&lane_now, lane, &shared, |id| {
        pending(cache.get_render_pipeline_state(id))
    });
    if next != *lane_now {
        cache.set_background(next.iter().copied());
        *lane_now = next;
    }
    compiled.pass_over_stuck(&mut cache);
}

/// Whether a pipeline in `state` is queued or being compiled. Bevy tries
/// a pipeline whose shader is not loaded yet again, so that error counts.
fn pending(state: &CachedPipelineState) -> bool {
    match state {
        CachedPipelineState::Queued | CachedPipelineState::Creating(_) => true,
        CachedPipelineState::Ok(_) => false,
        CachedPipelineState::Err(error) => matches!(
            error,
            bevy::shader::ShaderCacheError::ShaderNotLoaded(_)
                | bevy::shader::ShaderCacheError::ShaderImportNotYetAvailable
                | bevy::shader::ShaderCacheError::LinkOvertaken
        ),
    }
}

/// Each mesh and a pipeline it draws with, for the main pass and the
/// prepass of every view.
fn drawn_with<'a>(
    main: Option<&'a SpecializedMaterialPipelineCache>,
    prepass: Option<&'a SpecializedPrepassMaterialPipelineCache>,
) -> impl Iterator<Item = (MainEntity, CachedRenderPipelineId)> + 'a {
    let main = main
        .into_iter()
        .flat_map(|main| main.values())
        .flat_map(|view| view.iter().map(|(&entity, &id)| (entity, id)));
    let prepass = prepass
        .into_iter()
        .flat_map(|prepass| prepass.values())
        .flat_map(|view| view.iter().map(|(&entity, &(_, id, _))| (entity, id)));
    main.chain(prepass)
}

/// The pipelines that the `background` stand-ins draw with in every view
/// (`drawn`, each mesh with a pipeline), and those that any other mesh
/// draws with. Only the first that are not among the second can be in the
/// background lane.
fn lane(
    background: &MainEntityHashSet,
    drawn: impl Iterator<Item = (MainEntity, CachedRenderPipelineId)>,
) -> (
    HashSet<CachedRenderPipelineId>,
    HashSet<CachedRenderPipelineId>,
) {
    let mut lane = HashSet::new();
    let mut shared = HashSet::new();
    for (entity, id) in drawn {
        if background.contains(&entity) {
            lane.insert(id);
        } else {
            shared.insert(id);
        }
    }
    lane.retain(|id| !shared.contains(id));
    (lane, shared)
}

/// The background lane after `now`: the pipelines of the background
/// stand-ins (`lane`), and each pipeline of the lane before that is still
/// queued or being compiled (`pending`), without those that a mesh on
/// screen draws with (`shared`).
fn next_lane(
    now: &HashSet<CachedRenderPipelineId>,
    lane: HashSet<CachedRenderPipelineId>,
    shared: &HashSet<CachedRenderPipelineId>,
    pending: impl Fn(CachedRenderPipelineId) -> bool,
) -> HashSet<CachedRenderPipelineId> {
    let mut next = lane;
    next.extend(now.iter().copied().filter(|id| !shared.contains(id)));
    next.retain(|&id| pending(id));
    next
}

/// A pipeline that only background stand-ins draw with is in the background
/// lane, their prepass pipeline too. One that a mesh on screen also draws
/// with is urgent, in whichever view that mesh is. A background pipeline
/// that is still queued stays in the background lane once its stand-ins
/// are gone, and one that is compiled leaves it.
#[cfg(feature = "probes")]
pub(crate) fn lane_probe() -> Result<String, String> {
    use bevy::pbr::SpecializedPrepassMaterialViewPipelineCache;
    use bevy::render::render_phase::DrawFunctionId;
    use bevy::render::view::RetainedViewEntity;

    let entity = |n: u32| {
        Entity::from_raw_u32(n)
            .map(MainEntity::from)
            .ok_or(format!("entity {n}"))
    };
    let [first, second, mesh, other, camera] =
        [entity(1)?, entity(2)?, entity(3)?, entity(4)?, entity(5)?];
    let id = CachedRenderPipelineId::new;
    let background: MainEntityHashSet = [first, second].into_iter().collect();
    let mut main = SpecializedMaterialPipelineCache::default();
    let mut prepass = SpecializedPrepassMaterialPipelineCache::default();
    let [main_view, other_view] =
        [0, 1].map(|subview| RetainedViewEntity::new(camera, None, subview));
    let view = main.entry(main_view).or_default();
    view.insert(first, id(10));
    view.insert(second, id(11));
    view.insert(mesh, id(12));
    main.entry(other_view).or_default().insert(other, id(11));
    let mut prepass_view = SpecializedPrepassMaterialViewPipelineCache::default();
    prepass_view.insert(first, (Default::default(), id(13), DrawFunctionId(0)));
    prepass.insert(main_view, prepass_view);
    let (got, shared) = lane(&background, drawn_with(Some(&main), Some(&prepass)));
    let want: HashSet<CachedRenderPipelineId> = [id(10), id(13)].into_iter().collect();
    if got != want {
        return Err(format!("the background lane is {got:?}, not {want:?}"));
    }
    // The stand-ins are gone. Pipeline 10 is still queued, 13 is compiled.
    let after = next_lane(&got, HashSet::new(), &shared, |pipeline| pipeline == id(10));
    let want: HashSet<CachedRenderPipelineId> = [id(10)].into_iter().collect();
    if after != want {
        return Err(format!(
            "after the stand-ins went, the background lane is {after:?}, not {want:?}"
        ));
    }
    Ok("only the main pass and prepass pipelines no mesh on screen draws with are in the background lane, and a queued one stays there after its stand-ins go".into())
}

/// `kjk sim probes --only "background shaders"`, and the approved test
/// `background_shaders_after_stuck`.
#[cfg(feature = "probes")]
pub fn stuck_probes() -> sim::probe::Checks {
    vec![(
        "a stuck urgent pipeline no longer holds back the background ones",
        stuck_probe(),
    )]
}

/// An urgent pipeline whose shader never loads holds back a background one
/// until `pipelines::watch` finds it stuck, and no longer. It runs on wgpu's
/// empty backend, so it needs no graphics card.
#[cfg(feature = "probes")]
fn stuck_probe() -> Result<String, String> {
    use bevy::render::render_resource::{
        FragmentState, RenderPipelineDescriptor, TextureFormat, VertexState,
    };
    use bevy::render::view::RetainedViewEntity;
    use std::time::{Duration, Instant};

    /// `watch` finds such a pipeline stuck after 2 seconds.
    const HELD: Duration = Duration::from_secs(1);
    const PATIENCE: Duration = Duration::from_secs(60);

    bevy::tasks::AsyncComputeTaskPool::get_or_init(bevy::tasks::TaskPool::new);
    let mut cache = PipelineCache::new(empty_device()?, false);
    let [missing, loaded] =
        [1, 2].map(|n| Handle::<Shader>::from(bevy::asset::uuid::Uuid::from_u128(n)));
    cache.set_shader(
        loaded.id(),
        Shader::from_wgsl(
            "@vertex fn vertex() -> @builtin(position) vec4<f32> { return vec4(0.0); }
             @fragment fn fragment() -> @location(0) vec4<f32> { return vec4(0.0); }",
            "lanes_probe.wgsl",
        ),
    );
    let [urgent, late] = [missing, loaded].map(|shader| {
        cache.queue_render_pipeline(RenderPipelineDescriptor {
            vertex: VertexState {
                shader: shader.clone(),
                ..default()
            },
            fragment: Some(FragmentState {
                shader,
                targets: vec![Some(TextureFormat::Rgba8Unorm.into())],
                ..default()
            }),
            ..default()
        })
    });

    let mut render = SubApp::new();
    render.add_schedule(Render::base_schedule());
    kjk_game::pipelines::watch_render_world(&mut render, Compiled::default());
    render.add_systems(
        Render,
        (
            sort.in_set(RenderSystems::Queue),
            (|mut cache: ResMut<PipelineCache>| cache.process_queue())
                .in_set(RenderSystems::Render),
        ),
    );
    let world = render.world_mut();
    let [mesh, stand_in, camera] = [(); 3].map(|()| MainEntity::from(world.spawn_empty().id()));
    let mut main = SpecializedMaterialPipelineCache::default();
    let view = main
        .entry(RetainedViewEntity::new(camera, None, 0))
        .or_default();
    view.insert(mesh, urgent);
    view.insert(stand_in, late);
    world.insert_resource(main);
    world.insert_resource(BackgroundStandIns([stand_in].into_iter().collect()));
    world.init_resource::<Ahead>();
    world.insert_resource(cache);
    world.init_resource::<Ahead>();

    let started = Instant::now();
    loop {
        world.run_schedule(Render);
        let waited = started.elapsed();
        let cache = world.resource::<PipelineCache>();
        if !pending(cache.get_render_pipeline_state(urgent)) {
            return Err("the pipeline without a shader does not wait for it".into());
        }
        match cache.get_render_pipeline_state(late) {
            CachedPipelineState::Err(error) => {
                return Err(format!("the background pipeline failed: {error}"));
            }
            CachedPipelineState::Queued if waited > PATIENCE => {
                return Err(format!(
                    "the background pipeline still waits after {} s",
                    PATIENCE.as_secs()
                ));
            }
            CachedPipelineState::Queued => {}
            _ if waited < HELD => {
                return Err(format!(
                    "the background pipeline started after {waited:?}, beside an urgent one"
                ));
            }
            _ => break,
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    Ok("the background pipeline waited for the urgent one, and started once that was stuck".into())
}

/// A device on wgpu's empty backend, which draws nothing.
#[cfg(feature = "probes")]
fn empty_device() -> Result<bevy::render::renderer::RenderDevice, String> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
        backends: wgpu::Backends::NOOP,
        backend_options: wgpu::BackendOptions {
            noop: wgpu::NoopBackendOptions {
                enable: true,
                ..default()
            },
            ..default()
        },
        ..wgpu::InstanceDescriptor::new_without_display_handle()
    });
    let adapter = bevy::tasks::block_on(instance.request_adapter(&default()))
        .map_err(|error| format!("no empty backend: {error}"))?;
    let (device, _) = bevy::tasks::block_on(adapter.request_device(&default()))
        .map_err(|error| format!("no device on the empty backend: {error}"))?;
    Ok(device.into())
}
