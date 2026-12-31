//! Screen-Space Reflections pass (`ssr.wesl`) for single-sample linear HDR cameras.
//!
//! Runs immediately after `main_opaque_pass_3d` and before transparent / legacy
//! blend / transmissive passes (`heat_haze`, `legacy_blend`, `main_transparent_pass_3d`).
//! Smooth / metallic / env-mapped opaque surfaces encode `(r_bin << 4 | s_bin) + 2.0`
//! into `ViewTarget.a` inside `odyssey.wesl`; this pass raymarches only those pixels
//! against `depth_prepass_texture`, reads HDR radiance and the main pass's own
//! shading normals (`detail_normals`, falling back to `normal_prepass_texture`
//! where no surface wrote one), blends Fresnel reflections into `ViewTarget`,
//! and restores `alpha = 1.0`.
//!
//! In a view that blends its frames, the full-size trace writes the
//! reflections apart from the frame, and `ssr_soft` makes those of satin
//! surfaces soft before it lays them over it.
//!
//! Controlled via `KJK_SSR=off` (or `KJK_PHASE5=off`) and `KJK_SSR_DEBUG=1`.

use std::collections::HashMap;
use std::num::NonZero;
use std::sync::OnceLock;

use bevy::camera::{Hdr, MainPassResolutionOverride, Viewport};
use bevy::core_pipeline::core_3d::{main_opaque_pass_3d, main_transparent_pass_3d};
use bevy::core_pipeline::prepass::{
    MotionVectorPrepass, PreviousViewUniformOffset, PreviousViewUniforms, ViewPrepassTextures,
};
use bevy::core_pipeline::{Core3d, Core3dSystems, FullscreenShader};
use bevy::diagnostic::FrameCount;
use bevy::prelude::*;
use bevy::render::camera::{ExtractedCamera, TemporalJitter};
use bevy::render::diagnostic::RecordDiagnostics;
use bevy::render::extract_component::ExtractComponentPlugin;
use bevy::render::render_asset::RenderAssets;
use bevy::render::render_resource::binding_types::{
    acceleration_structure, sampler, storage_buffer_read_only, storage_buffer_read_only_sized,
    texture_2d, texture_2d_array, texture_depth_2d, uniform_buffer, uniform_buffer_sized,
};
use bevy::render::render_resource::{
    BindGroup, BindGroupEntries, BindGroupLayoutDescriptor, BindGroupLayoutEntries, Buffer,
    BufferDescriptor, BufferId, BufferUsages, CachedRenderPipelineId, ColorTargetState,
    ColorWrites, Extent3d, FilterMode, FragmentState, LoadOp, Operations, PipelineCache,
    RenderPassColorAttachment, RenderPassDescriptor, RenderPipelineDescriptor, Sampler,
    SamplerBindingType, SamplerDescriptor, ShaderStages, ShaderType, StoreOp, Texture,
    TextureDescriptor, TextureDimension, TextureFormat, TextureSampleType, TextureUsages,
    TextureView, TextureViewDescriptor, TextureViewId,
};
use bevy::render::renderer::{RenderContext, RenderDevice, RenderQueue, ViewQuery};
use bevy::render::storage::GpuShaderBuffer;
use bevy::render::texture::GpuImage;
use bevy::render::view::{
    ExtractedView, RetainedViewEntity, ViewTarget, ViewUniform, ViewUniformOffset, ViewUniforms,
};
use bevy::render::{Render, RenderApp, RenderStartup, RenderSystems};
use bevy::shader::ShaderDefVal;

use crate::ray_structures::RayStructures;
use crate::rt_gi::RtGiResources;
use crate::ssr_soft::{self, SoftInputs, SoftPipelines, SoftTargets};
use kjk_game::detail_normals::{MainOpaquePass, ViewDetailNormals};
use kjk_game::lifecycle_view::SceneCamera;
use kjk_game::lights::{AREA_LIGHTS, LightList};
use kjk_game::lost_work::{DrawnMarks, Work};
use kjk_game::passes::{SsrEnabled, SsrPass};
use kjk_game::prepasses::{
    DeclarePrepassNeeds, DepthCoverage, DerivedPrepasses, Need, PrepassNeeds,
};
use kjk_game::render_options::RayQueries;
use kjk_game::rolloff::LightingMode;

const SHADER: Handle<Shader> = crate::shaders::SSR.handle();

#[derive(Clone, Copy, ShaderType)]
struct SsrParams {
    bounds: UVec4,
    frame_debug: UVec4,
    wave_time: Vec4,
    surroundings: Vec4,
    surroundings_sphere: Vec4,
    /// x: how much the area's reflections are water's
    /// (`AreaSurroundings::water_fresnel`). y: how many times their light
    /// the probes' pictures hold (`AreaSurroundings::probe_exposure`). z: 1
    /// when the frame before left a history for `ssr_soft`. w: unused.
    area: Vec4,
    /// xyz: the sky the area's bake lit it with, w: its horizon gain
    /// (`AreaSurroundings::sky`), or zero.
    sky: Vec4,
    /// How the rain's puddles mirror (`AreaSurroundings::pools`): x how far
    /// one open to the sky mirrors what stands above it, y how many times
    /// brighter one under a roof mirrors, z how much of the bake's sky one
    /// under a roof adds as a sheen. w: unused.
    pools: Vec4,
}

/// The size of `SsrParams` in the uniform buffer. Its fields are whole
/// 16-byte vectors, so it has no padding, and `pass` writes them in order.
const PARAMS_BYTES: usize = 128;
const _: () = assert!(std::mem::size_of::<SsrParams>() == PARAMS_BYTES);

fn debug_mode() -> u32 {
    static DEBUG: OnceLock<u32> = OnceLock::new();
    *DEBUG.get_or_init(|| {
        std::env::var("KJK_SSR_DEBUG")
            .ok()
            .and_then(|value| value.trim().parse().ok())
            .unwrap_or(0)
    })
}

fn rt_debug_mode() -> u32 {
    static DEBUG: OnceLock<u32> = OnceLock::new();
    *DEBUG.get_or_init(|| {
        std::env::var("KJK_RT_REFLECTIONS_DEBUG")
            .ok()
            .and_then(|value| value.trim().parse().ok())
            .unwrap_or(0)
    })
}

pub struct SsrPlugin;

impl Plugin for SsrPlugin {
    fn build(&self, app: &mut App) {
        crate::shaders::SSR.load(app);
        crate::shaders::SSR_MARCH.load(app);
        crate::shaders::SSR_SOFT.load(app);
        app.add_plugins((
            ExtractComponentPlugin::<SsrEnabled>::default(),
            crate::hiz::HizPlugin,
        ))
        .add_systems(
            Last,
            mark.in_set(DeclarePrepassNeeds)
                .after(kjk_game::temporal::Applied),
        );
        let Some(render_app) = app.get_sub_app_mut(RenderApp) else {
            return;
        };
        render_app
            .add_systems(RenderStartup, init)
            .add_systems(Render, prepare.in_set(RenderSystems::PrepareResources))
            .add_systems(
                Core3d,
                pass.in_set(Core3dSystems::MainPass)
                    .in_set(SsrPass)
                    .after(main_opaque_pass_3d)
                    .after(MainOpaquePass)
                    .before(main_transparent_pass_3d),
            );
    }
}

#[allow(clippy::type_complexity)]
fn mark(
    lighting: Option<Res<LightingMode>>,
    visual: Option<Res<kjk_game::visual_settings::VisualSettings>>,
    mut needs: ResMut<PrepassNeeds>,
    cameras: Query<
        (
            Entity,
            Has<Hdr>,
            &Msaa,
            Has<SsrEnabled>,
            Has<TemporalJitter>,
        ),
        (SceneCamera, With<DerivedPrepasses>),
    >,
    mut commands: Commands,
) {
    let enhanced = lighting.is_some_and(|mode| mode.enhanced());
    let enabled = enhanced
        && visual
            .as_deref()
            .map_or_else(kjk_game::render_options::ssr_enabled, |v| {
                v.ssr_quality != kjk_game::visual_settings::SsrQuality::Off
            });
    for (camera, hdr, msaa, has_ssr, jittered) in &cameras {
        let on = enabled && hdr && *msaa == Msaa::Off;
        if on {
            needs.declare(
                "ssr",
                Need {
                    depth: DepthCoverage::Full,
                    normals: true,
                    motion: jittered,
                },
            );
        }
        if on && !has_ssr {
            commands.entity(camera).try_insert(SsrEnabled);
        }
        if !on && has_ssr {
            commands.entity(camera).try_remove::<SsrEnabled>();
        }
    }
}

#[derive(Resource)]
struct Pipeline {
    layout: BindGroupLayoutDescriptor,
    rt_layout: Option<BindGroupLayoutDescriptor>,
    composite_layout: BindGroupLayoutDescriptor,
    /// Group 1 of the trace: what the main pass knows of each pixel's
    /// surface, its shading normal (`detail_normals`), and at binding 2 the
    /// depth pyramid (`hiz`).
    surface_layout: BindGroupLayoutDescriptor,
    /// Group 1 of the trace in an area with surroundings: the shading
    /// normal, the picture of the surroundings (`surroundings`) and the
    /// depth pyramid.
    surroundings_layout: BindGroupLayoutDescriptor,
    /// Group 1 of the trace in an area with probes (`surroundings::Probes`)
    /// and no one picture: the shading normal, the depth pyramid, the
    /// probes' pictures and their spheres.
    probes_layout: BindGroupLayoutDescriptor,
    /// Group 1 of the trace in an area with both its one picture and
    /// probes.
    both_layout: BindGroupLayoutDescriptor,
    sampler: Sampler,
    fullscreen: FullscreenShader,
    /// The trace pipelines (`TraceKey`).
    trace_ids: HashMap<TraceKey, CachedRenderPipelineId>,
    half_composite_ids: HashMap<TextureFormat, CachedRenderPipelineId>,
    soft: SoftPipelines,
}

/// What a trace pipeline is built for.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct TraceKey {
    /// The view's format for a full-size trace, which writes the frame.
    /// None for a trace that writes targets of its own: `ssr_half`, or
    /// `ssr_soft`'s with `soft`.
    format: Option<TextureFormat>,
    /// Whether a full-size trace writes `ssr_soft`'s targets.
    soft: bool,
    /// Whether the reflections that miss are ray traced.
    rt: bool,
    /// Whether the area has its one picture of the surroundings
    /// (`surroundings`).
    surroundings: bool,
    /// Whether the area has probes (`surroundings::Probes`).
    probes: bool,
    /// Whether the area has rain (`rain::RainArea`), whose rings bend the
    /// puddles' reflections (`RAIN_RINGS`).
    rain: bool,
}

#[derive(Component, Clone, Copy, PartialEq, Eq)]
struct PipelineId {
    full: Option<CachedRenderPipelineId>,
    half_trace: Option<CachedRenderPipelineId>,
    half_composite: Option<CachedRenderPipelineId>,
    /// `ssr_soft`'s two pipelines, when `full` writes its targets.
    soft: Option<(CachedRenderPipelineId, CachedRenderPipelineId)>,
}

/// The frame's, depth's, normals' and waves' views, the view uniform, the
/// lights, whether rays are traced, and the rooms' triangle tables.
type SsrTraceBindKey = (
    [TextureViewId; 4],
    BufferId,
    Option<BufferId>,
    bool,
    Option<[BufferId; 3]>,
);
type SsrCompBindKey = [TextureViewId; 2];
/// The shading normal's view, the surroundings' view, if any, the depth
/// pyramid's view, and the probes' view, if any.
type SsrSurfaceBindKey = (
    TextureViewId,
    Option<TextureViewId>,
    TextureViewId,
    Option<TextureViewId>,
);

/// The probes' uniform (`ssr.wesl`'s `ProbeList`): a head of four words
/// (the count of probes, then three unused), then two vectors for each of
/// `MOST_PROBES` probes.
const PROBES_BYTES: usize = 16 + kjk_game::surroundings::MOST_PROBES * 32;

struct ViewSsrCache {
    param_buf: Buffer,
    probe_buf: Buffer,
    half_target: Option<(Texture, TextureView, UVec2)>,
    soft: Option<SoftTargets>,
    trace_bind_groups: Vec<(SsrTraceBindKey, BindGroup)>,
    comp_bind_groups: Vec<(SsrCompBindKey, BindGroup)>,
    surface_bind_group: Option<(SsrSurfaceBindKey, BindGroup)>,
}

fn create_half_target(device: &RenderDevice, size: UVec2) -> (Texture, TextureView, UVec2) {
    let clamped = UVec2::new(size.x.max(1), size.y.max(1));
    let tex = device.create_texture(&TextureDescriptor {
        label: Some("ssr_half"),
        size: Extent3d {
            width: clamped.x,
            height: clamped.y,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: TextureDimension::D2,
        format: TextureFormat::Rgba16Float,
        usage: TextureUsages::RENDER_ATTACHMENT | TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    let view = tex.create_view(&TextureViewDescriptor::default());
    (tex, view, clamped)
}

fn init(mut commands: Commands, device: Res<RenderDevice>, fullscreen: Res<FullscreenShader>) {
    let layout = BindGroupLayoutDescriptor::new(
        "ssr",
        &BindGroupLayoutEntries::sequential(
            ShaderStages::FRAGMENT,
            (
                texture_2d(TextureSampleType::Float { filterable: true }),
                texture_depth_2d(),
                texture_2d(TextureSampleType::Float { filterable: false }),
                sampler(SamplerBindingType::Filtering),
                uniform_buffer::<ViewUniform>(true),
                uniform_buffer::<SsrParams>(false),
                texture_2d(TextureSampleType::Float { filterable: true }),
                sampler(SamplerBindingType::Filtering),
            ),
        ),
    );
    let rt_layout = kjk_game::render_options::available().then(|| {
        BindGroupLayoutDescriptor::new(
            "ssr_rt",
            &BindGroupLayoutEntries::sequential(
                ShaderStages::FRAGMENT,
                (
                    texture_2d(TextureSampleType::Float { filterable: true }),
                    texture_depth_2d(),
                    texture_2d(TextureSampleType::Float { filterable: false }),
                    sampler(SamplerBindingType::Filtering),
                    uniform_buffer::<ViewUniform>(true),
                    uniform_buffer::<SsrParams>(false),
                    texture_2d(TextureSampleType::Float { filterable: true }),
                    sampler(SamplerBindingType::Filtering),
                    acceleration_structure(),
                    storage_buffer_read_only_sized(false, NonZero::new(crate::rt_gi::VOLUME_BYTES)),
                    storage_buffer_read_only::<LightList>(false),
                    storage_buffer_read_only_sized(false, None),
                    storage_buffer_read_only_sized(false, None),
                    storage_buffer_read_only_sized(false, None),
                ),
            ),
        )
    });
    let composite_layout = BindGroupLayoutDescriptor::new(
        "ssr_half_composite",
        &BindGroupLayoutEntries::sequential(
            ShaderStages::FRAGMENT,
            (
                texture_2d(TextureSampleType::Float { filterable: false }),
                texture_2d(TextureSampleType::Float { filterable: true }),
                sampler(SamplerBindingType::Filtering),
                uniform_buffer::<SsrParams>(false),
            ),
        ),
    );
    let surface_layout = BindGroupLayoutDescriptor::new(
        "ssr_surface",
        &BindGroupLayoutEntries::with_indices(
            ShaderStages::FRAGMENT,
            (
                (
                    0,
                    texture_2d(TextureSampleType::Float { filterable: false }),
                ),
                (
                    2,
                    texture_2d(TextureSampleType::Float { filterable: false }),
                ),
            ),
        ),
    );
    let surroundings_layout = BindGroupLayoutDescriptor::new(
        "ssr_surface_surroundings",
        &BindGroupLayoutEntries::sequential(
            ShaderStages::FRAGMENT,
            (
                texture_2d(TextureSampleType::Float { filterable: false }),
                texture_2d(TextureSampleType::Float { filterable: true }),
                texture_2d(TextureSampleType::Float { filterable: false }),
            ),
        ),
    );
    let probes_size = NonZero::new(PROBES_BYTES as u64);
    let probes_layout = BindGroupLayoutDescriptor::new(
        "ssr_surface_probes",
        &BindGroupLayoutEntries::with_indices(
            ShaderStages::FRAGMENT,
            (
                (
                    0,
                    texture_2d(TextureSampleType::Float { filterable: false }),
                ),
                (
                    2,
                    texture_2d(TextureSampleType::Float { filterable: false }),
                ),
                (
                    3,
                    texture_2d_array(TextureSampleType::Float { filterable: true }),
                ),
                (4, uniform_buffer_sized(false, probes_size)),
            ),
        ),
    );
    let both_layout = BindGroupLayoutDescriptor::new(
        "ssr_surface_surroundings_probes",
        &BindGroupLayoutEntries::sequential(
            ShaderStages::FRAGMENT,
            (
                texture_2d(TextureSampleType::Float { filterable: false }),
                texture_2d(TextureSampleType::Float { filterable: true }),
                texture_2d(TextureSampleType::Float { filterable: false }),
                texture_2d_array(TextureSampleType::Float { filterable: true }),
                uniform_buffer_sized(false, probes_size),
            ),
        ),
    );
    let sampler = device.create_sampler(&SamplerDescriptor {
        label: Some("ssr_linear"),
        mag_filter: FilterMode::Linear,
        min_filter: FilterMode::Linear,
        ..SamplerDescriptor::default()
    });
    commands.insert_resource(Pipeline {
        layout,
        rt_layout,
        composite_layout,
        surface_layout,
        surroundings_layout,
        probes_layout,
        both_layout,
        sampler,
        fullscreen: fullscreen.clone(),
        trace_ids: HashMap::new(),
        half_composite_ids: HashMap::new(),
        soft: SoftPipelines::new(PARAMS_BYTES as u64),
    });
}

/// The trace pipeline `key` asks for, queued the first time.
fn trace_pipeline(
    pipeline: &mut Pipeline,
    cache: &PipelineCache,
    key: TraceKey,
    ss_opt: bool,
) -> CachedRenderPipelineId {
    if let Some(id) = pipeline.trace_ids.get(&key) {
        return *id;
    }
    let (layout, mut shader_defs) = match (key.rt, pipeline.rt_layout.as_ref()) {
        (true, Some(rt_layout)) => (rt_layout.clone(), vec![ShaderDefVal::from("RAY_QUERIES")]),
        _ => (pipeline.layout.clone(), Vec::new()),
    };
    if key.rain {
        shader_defs.push(ShaderDefVal::from("RAIN_RINGS"));
    }
    if key.surroundings {
        shader_defs.push(ShaderDefVal::from("SSR_SURROUNDINGS"));
    }
    if key.probes {
        shader_defs.push(ShaderDefVal::from("SSR_PROBES"));
    }
    let surface_layout = match (key.surroundings, key.probes) {
        (true, true) => pipeline.both_layout.clone(),
        (true, false) => pipeline.surroundings_layout.clone(),
        (false, true) => pipeline.probes_layout.clone(),
        (false, false) => pipeline.surface_layout.clone(),
    };
    if ss_opt {
        shader_defs.push(ShaderDefVal::from("SS_OPT"));
    }
    let (label, entry_point, formats) = match key.format {
        Some(format) => (if key.rt { "ssr_rt" } else { "ssr" }, None, vec![format]),
        None if key.soft => {
            shader_defs.push(ShaderDefVal::from("SSR_SOFT"));
            (
                if key.rt {
                    "ssr_soft_trace_rt"
                } else {
                    "ssr_soft_trace"
                },
                Some("trace_soft".into()),
                vec![ssr_soft::TRACED, ssr_soft::FACTS],
            )
        }
        None => {
            shader_defs.push(ShaderDefVal::from("SSR_HALF_TRACE"));
            (
                if key.rt {
                    "ssr_half_trace_rt"
                } else {
                    "ssr_half_trace"
                },
                Some("trace_half".into()),
                vec![TextureFormat::Rgba16Float],
            )
        }
    };
    let id = cache.queue_render_pipeline(RenderPipelineDescriptor {
        label: Some(label.into()),
        layout: vec![layout, surface_layout],
        vertex: pipeline.fullscreen.to_vertex_state(),
        fragment: Some(FragmentState {
            constants: Vec::new(),
            shader: SHADER,
            shader_defs,
            entry_point,
            targets: formats.into_iter().map(ssr_soft::target).collect(),
        }),
        ..default()
    });
    pipeline.trace_ids.insert(key, id);
    id
}

/// Whether the area's surroundings picture is on the GPU. The reflection
/// pass is built and drawn without it until it is.
fn surroundings_on_gpu<'a>(
    surroundings: Option<&kjk_game::surroundings::AreaSurroundings>,
    gpu_images: &'a RenderAssets<GpuImage>,
) -> Option<&'a GpuImage> {
    surroundings
        .and_then(|area| area.image.as_ref())
        .and_then(|image| gpu_images.get(image))
}

/// Whether the area's probes' pictures are on the GPU, as
/// `surroundings_on_gpu` asks for the one picture.
fn probes_on_gpu<'a>(
    surroundings: Option<&kjk_game::surroundings::AreaSurroundings>,
    gpu_images: &'a RenderAssets<GpuImage>,
) -> Option<&'a GpuImage> {
    surroundings
        .filter(|area| !area.probes.is_empty())
        .and_then(|area| area.probe_image.as_ref())
        .and_then(|image| gpu_images.get(image))
}

/// What `prepare` reads of a view: its pipelines so far, and whether it
/// blends its frames and draws its motion.
type PreparedView = (
    Entity,
    &'static ExtractedView,
    Option<&'static PipelineId>,
    Has<TemporalJitter>,
    Has<MotionVectorPrepass>,
);

#[allow(clippy::too_many_arguments)]
fn prepare(
    mut commands: Commands,
    cache: Res<PipelineCache>,
    visual: Option<Res<kjk_game::visual_settings::VisualSettings>>,
    queries: Option<Res<RayQueries>>,
    (surroundings, rain): (
        Option<Res<kjk_game::surroundings::AreaSurroundings>>,
        Option<Res<crate::rain::RainArea>>,
    ),
    gpu_images: Res<RenderAssets<GpuImage>>,
    mut pipeline: ResMut<Pipeline>,
    views: Query<PreparedView, With<SsrEnabled>>,
) {
    let pipeline = &mut *pipeline;
    let env = surroundings_on_gpu(surroundings.as_deref(), &gpu_images).is_some();
    let probes = probes_on_gpu(surroundings.as_deref(), &gpu_images).is_some();
    let visual = kjk_game::visual_settings::active(visual.as_deref());
    let half_mode = visual.ssr_quality == kjk_game::visual_settings::SsrQuality::Half;
    let ss_opt = kjk_game::visual_settings::ss_opt_enabled();
    let wants_rt = pipeline.rt_layout.is_some()
        && visual.rt_reflections
        && queries.as_deref().is_some_and(|q| q.traced);
    let use_rt = wants_rt && queries.as_deref().is_some_and(|q| !q.held);
    // In an area with rain, the puddles' reflections bend with it
    // (`RAIN_RINGS`). Every other area keeps the shader without it.
    let rings = rain.is_some_and(|rain| rain.0);
    for (entity, view, existing, jittered, motion) in &views {
        let format = view.target_format;
        let soft = !half_mode && jittered && motion && ssr_soft::enabled();
        let own_format = (!half_mode && !soft).then_some(format);
        // Pre-compile the RT trace pipeline during `q.held` without selecting
        // it for active rendering (preserving bind-group compatibility until
        // the TLAS is ready).
        if wants_rt && !use_rt {
            let _ = trace_pipeline(
                pipeline,
                &cache,
                TraceKey {
                    format: own_format,
                    soft,
                    rt: true,
                    surroundings: env,
                    probes,
                    rain: rings,
                },
                ss_opt,
            );
            if !env && surroundings.as_deref().is_some_and(|s| s.image.is_some()) {
                let _ = trace_pipeline(
                    pipeline,
                    &cache,
                    TraceKey {
                        format: own_format,
                        soft,
                        rt: true,
                        surroundings: true,
                        probes,
                        rain: rings,
                    },
                    ss_opt,
                );
            }
        }
        let trace = TraceKey {
            format: own_format,
            soft,
            rt: use_rt,
            surroundings: env,
            probes,
            rain: rings,
        };
        let trace = trace_pipeline(pipeline, &cache, trace, ss_opt);
        let next = if half_mode {
            let half_composite = *pipeline
                .half_composite_ids
                .entry(format)
                .or_insert_with(|| {
                    let mut shader_defs = vec![ShaderDefVal::from("SSR_HALF_COMPOSITE")];
                    if ss_opt {
                        shader_defs.push(ShaderDefVal::from("SS_OPT"));
                    }
                    cache.queue_render_pipeline(RenderPipelineDescriptor {
                        label: Some("ssr_half_composite".into()),
                        layout: vec![pipeline.composite_layout.clone()],
                        vertex: pipeline.fullscreen.to_vertex_state(),
                        fragment: Some(FragmentState {
                            constants: Vec::new(),
                            shader: SHADER,
                            shader_defs,
                            entry_point: Some("composite_half".into()),
                            targets: vec![Some(ColorTargetState {
                                format,
                                blend: None,
                                write_mask: ColorWrites::ALL,
                            })],
                        }),
                        ..default()
                    })
                });
            PipelineId {
                full: None,
                half_trace: Some(trace),
                half_composite: Some(half_composite),
                soft: None,
            }
        } else {
            PipelineId {
                full: Some(trace),
                half_trace: None,
                half_composite: None,
                soft: soft.then(|| pipeline.soft.queue(&cache, &pipeline.fullscreen, format)),
            }
        };
        if existing != Some(&next) {
            commands.entity(entity).insert(next);
        }
    }
}

type SsrView = (
    &'static ExtractedView,
    &'static ExtractedCamera,
    &'static ViewTarget,
    &'static ViewUniformOffset,
    &'static ViewPrepassTextures,
    Option<&'static MainPassResolutionOverride>,
    &'static PipelineId,
    &'static ViewDetailNormals,
    Has<TemporalJitter>,
    Option<&'static PreviousViewUniformOffset>,
    Option<&'static DrawnMarks>,
);

type SsrRtRes<'w> = (
    Option<Res<'w, RayQueries>>,
    Option<Res<'w, RayStructures>>,
    Option<Res<'w, RtGiResources>>,
);

/// The shader buffers, and how much rain falls now with its clock.
type SsrRainRes<'w> = (
    Res<'w, RenderAssets<GpuShaderBuffer>>,
    Option<Res<'w, crate::rain::RainIntensity>>,
    Option<Res<'w, crate::rain::RainClock>>,
);

#[allow(clippy::too_many_arguments)]
fn pass(
    view: ViewQuery<SsrView, With<SsrEnabled>>,
    pipeline: Option<Res<Pipeline>>,
    visual: Option<Res<kjk_game::visual_settings::VisualSettings>>,
    (view_uniforms, previous_uniforms): (Res<ViewUniforms>, Res<PreviousViewUniforms>),
    frame: Res<FrameCount>,
    time: Res<Time>,
    gpu_images: Res<RenderAssets<GpuImage>>,
    (shader_buffers, rain, rain_clock): SsrRainRes<'_>,
    (queries, structures, rt_gi): SsrRtRes<'_>,
    (surroundings, water_live): (
        Option<Res<kjk_game::surroundings::AreaSurroundings>>,
        Option<Res<kjk_game::water_field::WaterLive>>,
    ),
    compiled: Res<kjk_game::pipelines::Compiled>,
    cache: Res<PipelineCache>,
    device: Res<RenderDevice>,
    queue: Res<RenderQueue>,
    (live_views, mut view_cache): (
        Option<Res<kjk_game::view_cache::LiveViews>>,
        Local<HashMap<RetainedViewEntity, ViewSsrCache>>,
    ),
    mut ctx: RenderContext,
) {
    kjk_game::view_cache::prune(&mut view_cache, live_views.as_deref());
    let (
        extracted,
        camera,
        target,
        view_offset,
        prepass,
        resolution,
        id,
        detail_normals,
        jittered,
        previous_offset,
        marks,
    ) = view.into_inner();
    if kjk_game::render_options::overdraw_debug() != 0 {
        return;
    }
    let visual = kjk_game::visual_settings::active(visual.as_deref());
    let ss_opt = kjk_game::visual_settings::ss_opt_enabled();
    let half_mode = visual.ssr_quality == kjk_game::visual_settings::SsrQuality::Half;
    let render = |id: Option<CachedRenderPipelineId>| id.and_then(|id| compiled.render(&cache, id));
    // The pipelines are looked up first, so the loading screen waits for
    // them whatever else this frame lacks.
    let (full_render, half_trace_render, half_comp_render) = if half_mode {
        let (Some(ht), Some(hc)) = (render(id.half_trace), render(id.half_composite)) else {
            return;
        };
        (None, Some(ht), Some(hc))
    } else {
        let Some(fr) = render(id.full) else {
            return;
        };
        (Some(fr), None, None)
    };
    let soft_inputs = match id.soft {
        None => None,
        Some((accumulate, resolve)) => {
            let (
                Some(accumulate),
                Some(resolve),
                Some(motion),
                Some(previous),
                Some(previous_buf),
                Some(offset),
            ) = (
                render(Some(accumulate)),
                render(Some(resolve)),
                &prepass.motion_vectors,
                previous_uniforms.uniforms.binding(),
                previous_uniforms.uniforms.buffer(),
                previous_offset,
            )
            else {
                return;
            };
            let previous = (previous, previous_buf.id(), offset.offset);
            Some(((accumulate, resolve), motion, previous))
        }
    };
    let (
        Some(pipeline),
        Some(view_binding),
        Some(view_buf),
        Some(depth),
        Some(normal),
        Some(spectrum),
        Some(pyramid),
    ) = (
        pipeline,
        view_uniforms.uniforms.binding(),
        view_uniforms.uniforms.buffer(),
        &prepass.depth,
        &prepass.normal,
        gpu_images.get(&kjk_game::water_spectrum::WATER_SPECTRUM),
        gpu_images.get(&crate::hiz::HIZ),
    )
    else {
        return;
    };
    let rt_refl_on = pipeline.rt_layout.is_some()
        && visual.rt_reflections
        && queries.as_deref().is_some_and(|q| q.traced && !q.held);
    let lights_buf = rt_refl_on
        .then(|| shader_buffers.get(AREA_LIGHTS.id()))
        .flatten();
    if rt_refl_on && (structures.is_none() || rt_gi.is_none() || lights_buf.is_none()) {
        return;
    }
    // `prepare` built the pipelines with the surroundings exactly when
    // their picture is on the GPU.
    let (surroundings_view, surroundings_strength, surroundings_sphere) = match (
        surroundings.as_deref(),
        surroundings_on_gpu(surroundings.as_deref(), &gpu_images),
    ) {
        (Some(area), Some(gpu)) => (Some(&gpu.texture_view), area.strength, area.sphere),
        (Some(area), None) => (None, area.strength, Vec4::ZERO),
        _ => (None, 0.0, Vec4::ZERO),
    };
    let probes_view =
        probes_on_gpu(surroundings.as_deref(), &gpu_images).map(|gpu| &gpu.texture_view);
    let mut probe_bytes = [0u8; PROBES_BYTES];
    if probes_view.is_some()
        && let Some(area) = surroundings.as_deref()
    {
        let count = area.probes.len().min(kjk_game::surroundings::MOST_PROBES);
        probe_bytes[0..4].copy_from_slice(&(count as u32).to_le_bytes());
        for (index, pair) in area.probes.iter().take(count).enumerate() {
            for (half, vector) in pair.iter().enumerate() {
                for (lane, value) in vector.to_array().into_iter().enumerate() {
                    let at = 16 + index * 32 + half * 16 + lane * 4;
                    probe_bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
                }
            }
        }
    }
    let tex_size = target.main_texture().size();
    let bounds = match Viewport::from_viewport_and_override(camera.viewport.as_ref(), resolution) {
        Some(vp) => UVec4::new(
            vp.physical_position.x,
            vp.physical_position.y,
            vp.physical_position.x + vp.physical_size.x,
            vp.physical_position.y + vp.physical_size.y,
        ),
        None => UVec4::new(0, 0, tex_size.width, tex_size.height),
    };
    let size = UVec2::new(
        bounds.z.saturating_sub(bounds.x).max(1),
        bounds.w.saturating_sub(bounds.y).max(1),
    );
    let follows = view_cache
        .get(&extracted.retained_view_entity)
        .and_then(|entry| entry.soft.as_ref())
        .is_some_and(|soft| soft.fits(size) && soft.follows(frame.0));
    let params = SsrParams {
        bounds,
        frame_debug: UVec4::new(
            frame.0,
            debug_mode(),
            u32::from(rt_refl_on),
            rt_debug_mode(),
        ),
        wave_time: Vec4::new(
            // In an area with rain, the animation clock, so `anim` holds
            // the rain's rings still.
            (rain_clock.and_then(|clock| clock.0)).unwrap_or_else(|| time.elapsed_secs()),
            visual.ssr_strength,
            if jittered { 1.0 } else { 0.0 },
            rain.map_or(0.0, |rain| rain.0),
        ),
        // y: whether the water system's sea writes its live waves' normal
        // where the shaded normals are (`ssr.wesl`).
        surroundings: Vec4::new(
            surroundings_strength,
            if water_live.is_some_and(|live| live.0) {
                1.0
            } else {
                0.0
            },
            surroundings.as_deref().map_or(0.0, |area| area.lit_hits),
            surroundings.as_deref().map_or(0.0, |area| area.occlusion),
        ),
        surroundings_sphere,
        area: Vec4::new(
            surroundings
                .as_deref()
                .map_or(0.0, |area| area.water_fresnel),
            surroundings
                .as_deref()
                .map_or(1.0, |area| area.probe_exposure),
            if follows { 1.0 } else { 0.0 },
            0.0,
        ),
        sky: surroundings.as_deref().map_or(Vec4::ZERO, |area| area.sky),
        pools: surroundings
            .as_deref()
            .map_or(Vec4::new(0.0, 1.0, 0.0, 0.0), |area| {
                Vec4::new(
                    area.pools.mirror_above,
                    area.pools.gain,
                    area.pools.mist,
                    0.0,
                )
            }),
    };
    let mut param_bytes = [0u8; PARAMS_BYTES];
    for (idx, word) in (params.bounds.to_array())
        .into_iter()
        .chain(params.frame_debug.to_array())
        .chain(params.wave_time.to_array().map(f32::to_bits))
        .chain(params.surroundings.to_array().map(f32::to_bits))
        .chain(params.surroundings_sphere.to_array().map(f32::to_bits))
        .chain(params.area.to_array().map(f32::to_bits))
        .chain(params.sky.to_array().map(f32::to_bits))
        .chain(params.pools.to_array().map(f32::to_bits))
        .enumerate()
    {
        param_bytes[idx * 4..(idx + 1) * 4].copy_from_slice(&word.to_le_bytes());
    }
    let entry = view_cache
        .entry(extracted.retained_view_entity)
        .or_insert_with(|| ViewSsrCache {
            param_buf: device.create_buffer(&BufferDescriptor {
                label: Some("ssr_params"),
                size: PARAMS_BYTES as u64,
                usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            probe_buf: device.create_buffer(&BufferDescriptor {
                label: Some("ssr_probes"),
                size: PROBES_BYTES as u64,
                usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            half_target: None,
            soft: None,
            trace_bind_groups: Vec::with_capacity(4),
            comp_bind_groups: Vec::with_capacity(4),
            surface_bind_group: None,
        });
    queue.write_buffer(&entry.param_buf, 0, &param_bytes);
    if probes_view.is_some() {
        queue.write_buffer(&entry.probe_buf, 0, &probe_bytes);
    }

    if half_mode {
        let half_size = half_target_size(size.x, size.y, ss_opt);
        if entry
            .half_target
            .as_ref()
            .is_none_or(|(_, _, sz)| *sz != half_size)
        {
            entry.half_target = Some(create_half_target(&device, half_size));
        }
    }

    if soft_inputs.is_none() {
        entry.soft = None;
    } else if entry.soft.as_ref().is_none_or(|soft| !soft.fits(size)) {
        entry.soft = Some(SoftTargets::new(&device, size));
    }

    let post = target.post_process_write();
    let view_buf_id = view_buf.id();
    let trace_key = (
        [
            post.source.id(),
            depth.texture.default_view.id(),
            normal.texture.default_view.id(),
            spectrum.texture_view.id(),
        ],
        view_buf_id,
        lights_buf.map(|b| b.buffer.id()),
        rt_refl_on,
        structures
            .as_deref()
            .filter(|_| rt_refl_on)
            .map(|structures| {
                [
                    structures.room_geoms().id(),
                    structures.room_tris().id(),
                    structures.room_tri_light().id(),
                ]
            }),
    );
    if let Some(pos) = entry
        .trace_bind_groups
        .iter()
        .position(|(k, _)| *k == trace_key)
    {
        let last = entry.trace_bind_groups.len() - 1;
        if pos != last {
            entry.trace_bind_groups.swap(pos, last);
        }
    } else {
        if entry.trace_bind_groups.len() >= 4 {
            entry.trace_bind_groups.remove(0);
        }
        let bg = if rt_refl_on
            && let (Some(rt_layout), Some(structures), Some(rt_gi), Some(lights_buf)) = (
                pipeline.rt_layout.as_ref(),
                structures.as_deref(),
                rt_gi.as_deref(),
                lights_buf,
            ) {
            device.create_bind_group(
                "ssr_rt",
                &cache.get_bind_group_layout(rt_layout),
                &BindGroupEntries::sequential((
                    post.source,
                    &depth.texture.default_view,
                    &normal.texture.default_view,
                    &pipeline.sampler,
                    view_binding.clone(),
                    entry.param_buf.as_entire_binding(),
                    &spectrum.texture_view,
                    &spectrum.sampler,
                    structures.tlas().as_binding(),
                    rt_gi.volume().as_entire_binding(),
                    lights_buf.buffer.as_entire_binding(),
                    structures.room_geoms().as_entire_binding(),
                    structures.room_tris().as_entire_binding(),
                    structures.room_tri_light().as_entire_binding(),
                )),
            )
        } else {
            device.create_bind_group(
                "ssr",
                &cache.get_bind_group_layout(&pipeline.layout),
                &BindGroupEntries::sequential((
                    post.source,
                    &depth.texture.default_view,
                    &normal.texture.default_view,
                    &pipeline.sampler,
                    view_binding.clone(),
                    entry.param_buf.as_entire_binding(),
                    &spectrum.texture_view,
                    &spectrum.sampler,
                )),
            )
        };
        entry.trace_bind_groups.push((trace_key, bg));
    }
    let normals_view = &detail_normals.0.default_view;
    let pyramid_view = &pyramid.texture_view;
    let surface_key = (
        normals_view.id(),
        surroundings_view.map(|view| view.id()),
        pyramid_view.id(),
        probes_view.map(|view| view.id()),
    );
    if entry
        .surface_bind_group
        .as_ref()
        .is_none_or(|(key, _)| *key != surface_key)
    {
        let probe_binding = entry.probe_buf.as_entire_binding();
        let group = match (surroundings_view, probes_view) {
            (Some(picture), Some(probes)) => device.create_bind_group(
                "ssr_surface_surroundings_probes",
                &cache.get_bind_group_layout(&pipeline.both_layout),
                &BindGroupEntries::sequential((
                    normals_view,
                    picture,
                    pyramid_view,
                    probes,
                    probe_binding,
                )),
            ),
            (Some(picture), None) => device.create_bind_group(
                "ssr_surface_surroundings",
                &cache.get_bind_group_layout(&pipeline.surroundings_layout),
                &BindGroupEntries::sequential((normals_view, picture, pyramid_view)),
            ),
            (None, Some(probes)) => device.create_bind_group(
                "ssr_surface_probes",
                &cache.get_bind_group_layout(&pipeline.probes_layout),
                &BindGroupEntries::with_indices((
                    (0, normals_view),
                    (2, pyramid_view),
                    (3, probes),
                    (4, probe_binding),
                )),
            ),
            (None, None) => device.create_bind_group(
                "ssr_surface",
                &cache.get_bind_group_layout(&pipeline.surface_layout),
                &BindGroupEntries::with_indices(((0, normals_view), (2, pyramid_view))),
            ),
        };
        entry.surface_bind_group = Some((surface_key, group));
    }
    let trace_bindings = &entry.trace_bind_groups[entry.trace_bind_groups.len() - 1].1;
    let Some((_, surface_bindings)) = entry.surface_bind_group.as_ref() else {
        return;
    };

    let diagnostics = ctx.diagnostic_recorder();
    let diagnostics = diagnostics.as_deref();
    let time_span = diagnostics.time_span(ctx.command_encoder(), "ssr");

    if let (Some(ht_render), Some(hc_render), Some((_, half_view, _))) = (
        half_trace_render,
        half_comp_render,
        entry.half_target.as_ref(),
    ) {
        let comp_key = [post.source.id(), half_view.id()];
        if let Some(pos) = entry
            .comp_bind_groups
            .iter()
            .position(|(k, _)| *k == comp_key)
        {
            let last = entry.comp_bind_groups.len() - 1;
            if pos != last {
                entry.comp_bind_groups.swap(pos, last);
            }
        } else {
            if entry.comp_bind_groups.len() >= 4 {
                entry.comp_bind_groups.remove(0);
            }
            entry.comp_bind_groups.push((
                comp_key,
                device.create_bind_group(
                    "ssr_half_composite",
                    &cache.get_bind_group_layout(&pipeline.composite_layout),
                    &BindGroupEntries::sequential((
                        post.source,
                        half_view,
                        &pipeline.sampler,
                        entry.param_buf.as_entire_binding(),
                    )),
                ),
            ));
        }
        let comp_bindings = &entry.comp_bind_groups[entry.comp_bind_groups.len() - 1].1;
        {
            let mut pass = ctx
                .command_encoder()
                .begin_render_pass(&RenderPassDescriptor {
                    label: Some("ssr_trace_half"),
                    color_attachments: &[Some(RenderPassColorAttachment {
                        view: half_view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: Operations {
                            load: LoadOp::Clear(LinearRgba::BLACK.into()),
                            store: StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                });
            pass.set_pipeline(ht_render);
            pass.set_bind_group(0, trace_bindings, &[view_offset.offset]);
            pass.set_bind_group(1, surface_bindings, &[]);
            pass.draw(0..3, 0..1);
        }
        {
            let mut pass = ctx
                .command_encoder()
                .begin_render_pass(&RenderPassDescriptor {
                    label: Some("ssr_composite_half"),
                    color_attachments: &[Some(RenderPassColorAttachment {
                        view: post.destination,
                        depth_slice: None,
                        resolve_target: None,
                        ops: Operations::default(),
                    })],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                });
            pass.set_pipeline(hc_render);
            pass.set_bind_group(0, comp_bindings, &[]);
            pass.draw(0..3, 0..1);
        }
    } else if let (Some(render), Some((pipelines, motion, previous)), Some(soft)) =
        (full_render, soft_inputs, entry.soft.as_mut())
    {
        ssr_soft::draw_over(
            ctx.command_encoder(),
            "ssr_soft_trace",
            &soft.trace_targets(),
            render,
            &[
                (trace_bindings, &[view_offset.offset]),
                (surface_bindings, &[]),
            ],
        );
        soft.draw(
            &device,
            &cache,
            &pipeline.soft,
            pipelines,
            SoftInputs {
                scene: post.source,
                depth: &depth.texture.default_view,
                normal: &normal.texture.default_view,
                detail_normal: normals_view,
                motion: &motion.texture.default_view,
                view: (view_binding, view_buf_id, view_offset.offset),
                previous,
                params: &entry.param_buf,
            },
            frame.0,
            post.destination,
            ctx.command_encoder(),
        );
    } else if let Some(render) = full_render {
        let mut pass = ctx
            .command_encoder()
            .begin_render_pass(&RenderPassDescriptor {
                label: Some("ssr"),
                color_attachments: &[Some(RenderPassColorAttachment {
                    view: post.destination,
                    depth_slice: None,
                    resolve_target: None,
                    ops: Operations::default(),
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
        pass.set_pipeline(render);
        pass.set_bind_group(0, trace_bindings, &[view_offset.offset]);
        pass.set_bind_group(1, surface_bindings, &[]);
        pass.draw(0..3, 0..1);
    }
    if let Some(marks) = marks {
        marks.leave(ctx.command_encoder(), Work::Reflections);
    }
    time_span.end(ctx.command_encoder());
}

/// Maximum short edge (pixels) of the half-resolution SSR trace under
/// `KJK_SS_OPT`. A 4K frame traces at 1280x720 in place of 1920x1080, which
/// is 2.25 times fewer rays. Frames up to 1440 pixels tall, ultrawide ones
/// included, keep their full half resolution.
pub(crate) const HALF_MAX_SHORT_EDGE: u32 = 720;

pub(crate) fn half_target_size(vp_w: u32, vp_h: u32, ss_opt: bool) -> UVec2 {
    let raw_w = vp_w.div_ceil(2).max(1);
    let raw_h = vp_h.div_ceil(2).max(1);
    if !ss_opt {
        return UVec2::new(raw_w, raw_h);
    }
    let short_edge = raw_w.min(raw_h);
    if short_edge > HALF_MAX_SHORT_EDGE {
        let scale = HALF_MAX_SHORT_EDGE as f32 / short_edge as f32;
        UVec2::new(
            ((raw_w as f32 * scale).round() as u32).max(1),
            ((raw_h as f32 * scale).round() as u32).max(1),
        )
    } else {
        UVec2::new(raw_w, raw_h)
    }
}

/// Pack `(roughness, refl)` into an exact `f16` opaque alpha tag (`>= 3.0`),
/// matching `odyssey.wesl` and `ssr.wesl`. Returns `1.0` when surface should not
/// receive SSR.
#[cfg_attr(not(feature = "probes"), allow(dead_code))]
pub(crate) fn pack_alpha(roughness: f32, refl: f32) -> f32 {
    if roughness < 0.52 && refl > 0.04 {
        let r_bin = ((roughness / 0.52) * 15.0).round().clamp(0.0, 15.0) as u32;
        let s_bin = (refl * 15.0).round().clamp(1.0, 15.0) as u32;
        2.0 + ((r_bin * 16 + s_bin) as f32)
    } else {
        1.0
    }
}

/// Unpack `(roughness, refl)` from `ViewTarget.a` as `ssr.wesl` does.
#[cfg_attr(not(feature = "probes"), allow(dead_code))]
pub(crate) fn unpack_alpha(alpha: f32) -> Option<(f32, f32)> {
    if alpha < 2.5 {
        return None;
    }
    let packed = (alpha - 2.0).round().max(0.0) as u32;
    let r_bin = (packed >> 4) & 15;
    let s_bin = packed & 15;
    Some(((r_bin as f32 / 15.0) * 0.52, s_bin as f32 / 15.0))
}
