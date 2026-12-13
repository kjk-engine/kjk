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
//! Controlled via `KJK_SSR=off` (or `KJK_PHASE5=off`) and `KJK_SSR_DEBUG=1`.

use std::collections::HashMap;
use std::num::NonZero;
use std::sync::OnceLock;

use bevy::asset::{load_internal_asset, uuid_handle};
use bevy::camera::{Hdr, MainPassResolutionOverride, Viewport};
use bevy::core_pipeline::core_3d::{main_opaque_pass_3d, main_transparent_pass_3d};
use bevy::core_pipeline::prepass::ViewPrepassTextures;
use bevy::core_pipeline::{Core3d, Core3dSystems, FullscreenShader};
use bevy::diagnostic::FrameCount;
use bevy::prelude::*;
use bevy::render::camera::{ExtractedCamera, TemporalJitter};
use bevy::render::diagnostic::RecordDiagnostics;
use bevy::render::extract_component::{ExtractComponent, ExtractComponentPlugin};
use bevy::render::render_asset::RenderAssets;
use bevy::render::render_resource::binding_types::{
    acceleration_structure, sampler, storage_buffer_read_only, storage_buffer_read_only_sized,
    texture_2d, texture_depth_2d, uniform_buffer,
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

use crate::detail_normals::{MainOpaquePass, ViewDetailNormals};
use crate::lifecycle_view::SceneCamera;
use crate::material::{AREA_LIGHTS, LightList};
use crate::prepasses::{DeclarePrepassNeeds, DepthCoverage, DerivedPrepasses, Need, PrepassNeeds};
use crate::ray_structures::{RayQueries, RayStructures};
use crate::rolloff::LightingMode;
use crate::rt_gi::RtGiResources;

const SHADER: Handle<Shader> = uuid_handle!("3f8a1e62-7c4d-4b90-8a53-1d2e7c9f4b01");

/// System set grouping `ssr::pass` between `main_opaque_pass_3d` and transparents.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct SsrPass;

/// Marks a single-sample linear HDR scene camera eligible for Screen-Space Reflections.
#[derive(Component, ExtractComponent, Clone, Copy)]
#[extract_app(bevy::render::RenderApp)]
pub(crate) struct SsrEnabled;

#[derive(Clone, Copy, ShaderType)]
struct SsrParams {
    bounds: UVec4,
    frame_debug: UVec4,
    wave_time: Vec4,
    surroundings: Vec4,
    surroundings_sphere: Vec4,
}

/// The size of `SsrParams` in the uniform buffer.
const PARAMS_BYTES: usize = 80;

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
        load_internal_asset!(app, SHADER, "ssr.wesl", crate::shader_checks::wesl);
        app.add_plugins(ExtractComponentPlugin::<SsrEnabled>::default())
            .add_systems(
                Last,
                mark.in_set(DeclarePrepassNeeds)
                    .after(crate::temporal::Applied),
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
    visual: Option<Res<crate::visual_settings::VisualSettings>>,
    mut needs: ResMut<PrepassNeeds>,
    cameras: Query<
        (Entity, Has<Hdr>, &Msaa, Has<SsrEnabled>),
        (SceneCamera, With<DerivedPrepasses>),
    >,
    mut commands: Commands,
) {
    let enhanced = lighting.is_some_and(|mode| mode.enhanced());
    let enabled = enhanced
        && visual
            .as_deref()
            .map_or_else(crate::material::ssr_enabled, |v| {
                v.ssr_quality != crate::visual_settings::SsrQuality::Off
            });
    for (camera, hdr, msaa, has_ssr) in &cameras {
        let on = enabled && hdr && *msaa == Msaa::Off;
        if on {
            needs.declare(
                "ssr",
                Need {
                    depth: DepthCoverage::Full,
                    normals: true,
                    motion: false,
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
    /// surface, its shading normal (`detail_normals`).
    surface_layout: BindGroupLayoutDescriptor,
    /// Group 1 of the trace in an area with surroundings: the shading
    /// normal, then the picture of the surroundings (`surroundings`).
    surroundings_layout: BindGroupLayoutDescriptor,
    sampler: Sampler,
    fullscreen: FullscreenShader,
    /// The trace pipelines, by the view's format, whether the area has
    /// surroundings (`surroundings`) and whether it has rain
    /// (`rain::RainArea`).
    ids: HashMap<(TextureFormat, bool, bool), CachedRenderPipelineId>,
    rt_ids: HashMap<(TextureFormat, bool, bool), CachedRenderPipelineId>,
    half_trace_ids: HashMap<(bool, bool), CachedRenderPipelineId>,
    half_trace_rt_ids: HashMap<(bool, bool), CachedRenderPipelineId>,
    half_composite_ids: HashMap<TextureFormat, CachedRenderPipelineId>,
}

#[derive(Component, Clone, Copy, PartialEq, Eq)]
struct PipelineId {
    full: Option<CachedRenderPipelineId>,
    half_trace: Option<CachedRenderPipelineId>,
    half_composite: Option<CachedRenderPipelineId>,
}

type SsrTraceBindKey = ([TextureViewId; 4], BufferId, Option<BufferId>, bool);
type SsrCompBindKey = [TextureViewId; 2];

struct ViewSsrCache {
    param_buf: Buffer,
    half_target: Option<(Texture, TextureView, UVec2)>,
    trace_bind_groups: Vec<(SsrTraceBindKey, BindGroup)>,
    comp_bind_groups: Vec<(SsrCompBindKey, BindGroup)>,
    surface_bind_group: Option<((TextureViewId, Option<TextureViewId>), BindGroup)>,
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
    let rt_layout = crate::ray_structures::available().then(|| {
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
        &BindGroupLayoutEntries::single(
            ShaderStages::FRAGMENT,
            texture_2d(TextureSampleType::Float { filterable: false }),
        ),
    );
    let surroundings_layout = BindGroupLayoutDescriptor::new(
        "ssr_surface_surroundings",
        &BindGroupLayoutEntries::sequential(
            ShaderStages::FRAGMENT,
            (
                texture_2d(TextureSampleType::Float { filterable: false }),
                texture_2d(TextureSampleType::Float { filterable: true }),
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
        sampler,
        fullscreen: fullscreen.clone(),
        ids: HashMap::new(),
        rt_ids: HashMap::new(),
        half_trace_ids: HashMap::new(),
        half_trace_rt_ids: HashMap::new(),
        half_composite_ids: HashMap::new(),
    });
}

fn prepare(
    mut commands: Commands,
    cache: Res<PipelineCache>,
    visual: Option<Res<crate::visual_settings::VisualSettings>>,
    queries: Option<Res<RayQueries>>,
    (surroundings, rain): (
        Option<Res<crate::surroundings::AreaSurroundings>>,
        Option<Res<crate::rain::RainArea>>,
    ),
    mut pipeline: ResMut<Pipeline>,
    views: Query<(Entity, &ExtractedView, Option<&PipelineId>), With<SsrEnabled>>,
) {
    let pipeline = &mut *pipeline;
    let env = surroundings.is_some_and(|surroundings| surroundings.image.is_some());
    let surface_layout = if env {
        pipeline.surroundings_layout.clone()
    } else {
        pipeline.surface_layout.clone()
    };
    let visual = crate::visual_settings::active(visual.as_deref());
    let half_mode = visual.ssr_quality == crate::visual_settings::SsrQuality::Half;
    let ss_opt = crate::visual_settings::ss_opt_enabled();
    let use_rt = pipeline.rt_layout.is_some()
        && visual.rt_reflections
        && queries.as_deref().is_some_and(|q| q.traced && !q.held);
    // In an area with rain, the puddles' reflections bend with it
    // (`RAIN_RINGS`). Every other area keeps the shader without it.
    let rings = rain.is_some_and(|rain| rain.0);
    for (entity, view, existing) in &views {
        let format = view.target_format;
        let next = if half_mode {
            let map = if use_rt {
                &mut pipeline.half_trace_rt_ids
            } else {
                &mut pipeline.half_trace_ids
            };
            let half_trace = *map.entry((env, rings)).or_insert_with(|| {
                let (layout, mut shader_defs, label) = if use_rt {
                    (
                        pipeline.rt_layout.as_ref().unwrap().clone(),
                        vec![ShaderDefVal::from("RAY_QUERIES")],
                        "ssr_half_trace_rt",
                    )
                } else {
                    (pipeline.layout.clone(), Vec::new(), "ssr_half_trace")
                };
                shader_defs.push(ShaderDefVal::from("SSR_HALF_TRACE"));
                if env {
                    shader_defs.push(ShaderDefVal::from("SSR_SURROUNDINGS"));
                }
                if rings {
                    shader_defs.push(ShaderDefVal::from("RAIN_RINGS"));
                }
                if ss_opt {
                    shader_defs.push(ShaderDefVal::from("SS_OPT"));
                }
                cache.queue_render_pipeline(RenderPipelineDescriptor {
                    label: Some(label.into()),
                    layout: vec![layout, surface_layout.clone()],
                    vertex: pipeline.fullscreen.to_vertex_state(),
                    fragment: Some(FragmentState {
                        constants: Vec::new(),
                        shader: SHADER,
                        shader_defs,
                        entry_point: Some("trace_half".into()),
                        targets: vec![Some(ColorTargetState {
                            format: TextureFormat::Rgba16Float,
                            blend: None,
                            write_mask: ColorWrites::ALL,
                        })],
                    }),
                    ..default()
                })
            });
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
                half_trace: Some(half_trace),
                half_composite: Some(half_composite),
            }
        } else {
            let map = if use_rt {
                &mut pipeline.rt_ids
            } else {
                &mut pipeline.ids
            };
            let full = *map.entry((format, env, rings)).or_insert_with(|| {
                let (layout, mut shader_defs, label) = if use_rt {
                    (
                        pipeline.rt_layout.as_ref().unwrap().clone(),
                        vec!["RAY_QUERIES".into()],
                        "ssr_rt",
                    )
                } else {
                    (pipeline.layout.clone(), Vec::new(), "ssr")
                };
                if env {
                    shader_defs.push(ShaderDefVal::from("SSR_SURROUNDINGS"));
                }
                if rings {
                    shader_defs.push(ShaderDefVal::from("RAIN_RINGS"));
                }
                if ss_opt {
                    shader_defs.push(ShaderDefVal::from("SS_OPT"));
                }
                cache.queue_render_pipeline(RenderPipelineDescriptor {
                    label: Some(label.into()),
                    layout: vec![layout, surface_layout.clone()],
                    vertex: pipeline.fullscreen.to_vertex_state(),
                    fragment: Some(FragmentState {
                        shader: SHADER,
                        shader_defs,
                        targets: vec![Some(ColorTargetState {
                            format,
                            blend: None,
                            write_mask: ColorWrites::ALL,
                        })],
                        ..default()
                    }),
                    ..default()
                })
            });
            PipelineId {
                full: Some(full),
                half_trace: None,
                half_composite: None,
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
);

type SsrRtRes<'w> = (
    Option<Res<'w, RayQueries>>,
    Option<Res<'w, RayStructures>>,
    Option<Res<'w, RtGiResources>>,
);

#[allow(clippy::too_many_arguments)]
fn pass(
    view: ViewQuery<SsrView, With<SsrEnabled>>,
    pipeline: Option<Res<Pipeline>>,
    visual: Option<Res<crate::visual_settings::VisualSettings>>,
    view_uniforms: Res<ViewUniforms>,
    frame: Res<FrameCount>,
    time: Res<Time>,
    gpu_images: Res<RenderAssets<GpuImage>>,
    (shader_buffers, rain): (
        Res<RenderAssets<GpuShaderBuffer>>,
        Option<Res<crate::rain::RainIntensity>>,
    ),
    (queries, structures, rt_gi): SsrRtRes<'_>,
    surroundings: Option<Res<crate::surroundings::AreaSurroundings>>,
    compiled: Res<crate::warmup::Compiled>,
    cache: Res<PipelineCache>,
    device: Res<RenderDevice>,
    queue: Res<RenderQueue>,
    mut view_cache: Local<HashMap<RetainedViewEntity, ViewSsrCache>>,
    mut ctx: RenderContext,
) {
    let (extracted, camera, target, view_offset, prepass, resolution, id, detail_normals, jittered) =
        view.into_inner();
    if crate::material::overdraw_debug() != 0 {
        return;
    }
    let visual = crate::visual_settings::active(visual.as_deref());
    let ss_opt = crate::visual_settings::ss_opt_enabled();
    let half_mode = visual.ssr_quality == crate::visual_settings::SsrQuality::Half;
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
    let (
        Some(pipeline),
        Some(view_binding),
        Some(view_buf),
        Some(depth),
        Some(normal),
        Some(spectrum),
    ) = (
        pipeline,
        view_uniforms.uniforms.binding(),
        view_uniforms.uniforms.buffer(),
        &prepass.depth,
        &prepass.normal,
        gpu_images.get(&crate::water_spectrum::WATER_SPECTRUM),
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
    // The pipelines were built with the surroundings when the area has a
    // picture, so the pass waits until the picture is on the GPU.
    let (surroundings_view, surroundings_strength, surroundings_sphere) =
        match surroundings.as_deref() {
            Some(area) if area.image.is_some() => {
                let Some(gpu) = area.image.as_ref().and_then(|image| gpu_images.get(image)) else {
                    return;
                };
                (Some(&gpu.texture_view), area.strength, area.sphere)
            }
            _ => (None, 0.0, Vec4::ZERO),
        };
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
    let params = SsrParams {
        bounds,
        frame_debug: UVec4::new(
            frame.0,
            debug_mode(),
            u32::from(rt_refl_on),
            rt_debug_mode(),
        ),
        wave_time: Vec4::new(
            time.elapsed_secs(),
            visual.ssr_strength,
            if jittered { 1.0 } else { 0.0 },
            rain.map_or(0.0, |rain| rain.0),
        ),
        surroundings: Vec4::new(surroundings_strength, 0.0, 0.0, 0.0),
        surroundings_sphere,
    };
    let mut param_bytes = [0u8; PARAMS_BYTES];
    for (idx, word) in bounds
        .to_array()
        .into_iter()
        .chain(params.frame_debug.to_array())
        .chain(params.wave_time.to_array().map(f32::to_bits))
        .chain(params.surroundings.to_array().map(f32::to_bits))
        .chain(params.surroundings_sphere.to_array().map(f32::to_bits))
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
            half_target: None,
            trace_bind_groups: Vec::with_capacity(4),
            comp_bind_groups: Vec::with_capacity(4),
            surface_bind_group: None,
        });
    queue.write_buffer(&entry.param_buf, 0, &param_bytes);

    if half_mode {
        let vp_w = bounds.z.saturating_sub(bounds.x).max(1);
        let vp_h = bounds.w.saturating_sub(bounds.y).max(1);
        let half_size = half_target_size(vp_w, vp_h, ss_opt);
        if entry
            .half_target
            .as_ref()
            .is_none_or(|(_, _, sz)| *sz != half_size)
        {
            entry.half_target = Some(create_half_target(&device, half_size));
        }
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
    let surface_key = (normals_view.id(), surroundings_view.map(|view| view.id()));
    if entry
        .surface_bind_group
        .as_ref()
        .is_none_or(|(key, _)| *key != surface_key)
    {
        let group = match surroundings_view {
            Some(picture) => device.create_bind_group(
                "ssr_surface_surroundings",
                &cache.get_bind_group_layout(&pipeline.surroundings_layout),
                &BindGroupEntries::sequential((normals_view, picture)),
            ),
            None => device.create_bind_group(
                "ssr_surface",
                &cache.get_bind_group_layout(&pipeline.surface_layout),
                &BindGroupEntries::single(normals_view),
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
    let r_bin = (packed >> 4).min(15);
    let s_bin = (packed & 15).min(15);
    Some(((r_bin as f32 / 15.0) * 0.52, s_bin as f32 / 15.0))
}
