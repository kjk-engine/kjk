//! Volumetric Fog, Sun Light Shafts & Local Fitted/Saber Light Cones (`volumetrics.wgsl`).
//!
//! Runs once per frame in linear HDR after `Core3dSystems::MainPass` and before
//! temporal resolve / upscaling (`Core3dSystems::EarlyPostProcess`).
//!
//! Controlled via `KJK_VOLUMETRICS=off` (or `KJK_PHASE5=off`),
//! `KJK_VOLUMETRICS_STRENGTH=<f32>` (default `1.0`), and `KJK_VOLUMETRICS_DEBUG=1`.

use std::collections::HashMap;
use std::sync::OnceLock;

use bevy::asset::{load_internal_asset, uuid_handle};
use bevy::camera::{Hdr, MainPassResolutionOverride, Viewport};
use bevy::core_pipeline::prepass::ViewPrepassTextures;
use bevy::core_pipeline::{Core3d, Core3dSystems, FullscreenShader};
use bevy::diagnostic::FrameCount;
use bevy::prelude::*;
use bevy::render::camera::ExtractedCamera;
use bevy::render::diagnostic::RecordDiagnostics;
use bevy::render::extract_component::{ExtractComponent, ExtractComponentPlugin};
use bevy::render::extract_resource::{ExtractResource, ExtractResourcePlugin};
use bevy::render::render_resource::binding_types::{
    acceleration_structure, texture_2d, texture_depth_2d, uniform_buffer,
};
use bevy::render::render_resource::{
    BindGroup, BindGroupEntries, BindGroupLayoutDescriptor, BindGroupLayoutEntries, BlendComponent,
    BlendFactor, BlendOperation, BlendState, Buffer, BufferDescriptor, BufferId, BufferUsages,
    CachedRenderPipelineId, ColorTargetState, ColorWrites, Extent3d, FragmentState, LoadOp,
    Operations, PipelineCache, RenderPassColorAttachment, RenderPassDescriptor,
    RenderPipelineDescriptor, ShaderStages, StoreOp, Texture, TextureDescriptor, TextureDimension,
    TextureFormat, TextureSampleType, TextureUsages, TextureView, TextureViewDescriptor,
    TextureViewId,
};
use bevy::render::renderer::{RenderContext, RenderDevice, RenderQueue, ViewQuery};
use bevy::render::view::{
    ExtractedView, RetainedViewEntity, ViewTarget, ViewUniform, ViewUniformOffset, ViewUniforms,
};
use bevy::render::{Render, RenderApp, RenderStartup, RenderSystems};
use bevy::shader::ShaderDefVal;

use crate::fitted_lights::GridLight;
use crate::lifecycle_view::SceneCamera;
use crate::prepasses::{DeclarePrepassNeeds, DepthCoverage, DerivedPrepasses, Need, PrepassNeeds};
use crate::ray_structures::{RayQueries, RayStructures};
use crate::rolloff::LightingMode;
use crate::scene::{BladeLights, SceneContent, SceneLights};

const SHADER: Handle<Shader> = uuid_handle!("8c3f1d90-4a2b-4e78-9d12-6f0e3a5b8c74");
const SHADER_RT: Handle<Shader> = uuid_handle!("8c3f1d91-4a2b-4e78-9d12-6f0e3a5b8c75");
const MAX_LIGHTS: usize = 32;
const MAX_DIST: f32 = 36.0;
const LOCAL_DENSITY: f32 = 0.0065;
const SUN_DENSITY: f32 = 0.009;
const UNIFORM_BYTES: usize = 1648;

/// System set grouping `volumetrics::pass` between `MainPass` and `EarlyPostProcess`.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct VolumetricsPass;

/// Marks a single-sample linear HDR scene camera eligible for volumetric scattering.
#[derive(Component, ExtractComponent, Clone, Copy)]
#[extract_app(bevy::render::RenderApp)]
pub(crate) struct VolumetricsEnabled;

/// Fitted lights of the active scene kept on CPU for volumetric selection (`scene.rs`).
#[derive(Resource, Default)]
pub(crate) struct FittedVolumeLights(pub(crate) Vec<GridLight>);

#[derive(Clone, Copy, Default)]
struct VolLight {
    pos_radius: Vec4,
    color_strength: Vec4,
    aim_cone: Vec4,
}

/// Extracted frame parameters consumed by `volumetrics.wgsl`.
#[derive(Resource, ExtractResource, Clone)]
#[extract_app(bevy::render::RenderApp)]
struct VolumetricState {
    sun_dir: Vec4,
    sun_color: Vec4,
    sun2_dir: Vec4,
    sun2_color: Vec4,
    light_count: u32,
    lights: [VolLight; MAX_LIGHTS],
}

impl Default for VolumetricState {
    fn default() -> Self {
        Self {
            sun_dir: Vec4::ZERO,
            sun_color: Vec4::ZERO,
            sun2_dir: Vec4::ZERO,
            sun2_color: Vec4::ZERO,
            light_count: 0,
            lights: [VolLight::default(); MAX_LIGHTS],
        }
    }
}

fn debug_mode() -> u32 {
    static DEBUG: OnceLock<u32> = OnceLock::new();
    *DEBUG.get_or_init(|| {
        std::env::var("KJK_VOLUMETRICS_DEBUG")
            .ok()
            .and_then(|value| value.trim().parse().ok())
            .unwrap_or(0)
    })
}

pub struct VolumetricsPlugin;

impl Plugin for VolumetricsPlugin {
    fn build(&self, app: &mut App) {
        load_internal_asset!(app, SHADER, "volumetrics.wgsl", crate::shader_checks::wgsl);
        app.init_resource::<FittedVolumeLights>()
            .init_resource::<VolumetricState>()
            .add_plugins((
                ExtractComponentPlugin::<VolumetricsEnabled>::default(),
                ExtractResourcePlugin::<VolumetricState>::default(),
            ))
            .add_systems(
                Last,
                (
                    mark.in_set(DeclarePrepassNeeds)
                        .after(crate::temporal::Applied),
                    gather_volumetric_lights.after(mark),
                ),
            );
        let Some(render_app) = app.get_sub_app_mut(RenderApp) else {
            return;
        };
        render_app
            .add_systems(RenderStartup, init)
            .add_systems(Render, prepare.in_set(RenderSystems::PrepareResources))
            .add_systems(
                Core3d,
                pass.in_set(VolumetricsPass)
                    .after(Core3dSystems::MainPass)
                    .before(Core3dSystems::EarlyPostProcess),
            );
    }

    fn finish(&self, app: &mut App) {
        if !crate::ray_structures::available() {
            return;
        }
        let shader = crate::shader_checks::wgsl(
            concat!("enable wgpu_ray_query;\n", include_str!("volumetrics.wgsl")),
            std::path::Path::new(file!())
                .parent()
                .map_or_else(Default::default, |dir| dir.join("volumetrics.wgsl"))
                .to_string_lossy()
                .into_owned(),
        );
        let _ = app
            .world_mut()
            .resource_mut::<Assets<Shader>>()
            .insert(&SHADER_RT, shader);
    }
}

#[allow(clippy::type_complexity)]
fn mark(
    lighting: Option<Res<LightingMode>>,
    visual: Option<Res<crate::visual_settings::VisualSettings>>,
    mut needs: ResMut<PrepassNeeds>,
    cameras: Query<
        (Entity, Has<Hdr>, &Msaa, Has<VolumetricsEnabled>),
        (SceneCamera, With<DerivedPrepasses>),
    >,
    mut commands: Commands,
) {
    let visual = crate::visual_settings::active(visual.as_deref());
    let enhanced = lighting.is_some_and(|mode| mode.enhanced());
    let enabled = enhanced
        && visual.volumetrics_quality != crate::visual_settings::VolumetricsQuality::Off
        && visual.volumetrics_strength > 0.0;
    for (camera, hdr, msaa, has_vol) in &cameras {
        let on = enabled && hdr && *msaa == Msaa::Off;
        if on {
            needs.declare(
                "volumetrics",
                Need {
                    depth: DepthCoverage::Full,
                    normals: false,
                    motion: false,
                },
            );
        }
        if on && !has_vol {
            commands.entity(camera).try_insert(VolumetricsEnabled);
        }
        if !on && has_vol {
            commands.entity(camera).try_remove::<VolumetricsEnabled>();
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn gather_volumetric_lights(
    lighting: Option<Res<LightingMode>>,
    visual: Option<Res<crate::visual_settings::VisualSettings>>,
    scene: Option<Res<SceneContent>>,
    fitted: Res<FittedVolumeLights>,
    scene_lights: Option<Res<SceneLights>>,
    blades: Option<Res<BladeLights>>,
    cameras: Query<(&GlobalTransform, Has<VolumetricsEnabled>), SceneCamera>,
    mut candidates: Local<Vec<(f32, VolLight)>>,
    mut state: ResMut<VolumetricState>,
) {
    let visual = crate::visual_settings::active(visual.as_deref());
    let active_cam = cameras.iter().find(|(_, has)| *has);
    if !lighting.is_some_and(|mode| mode.enhanced())
        || visual.volumetrics_quality == crate::visual_settings::VolumetricsQuality::Off
        || visual.volumetrics_strength <= 0.0
        || active_cam.is_none()
    {
        if state.light_count != 0 || state.sun_dir.w != 0.0 || state.sun2_dir.w != 0.0 {
            *state = VolumetricState::default();
        }
        return;
    }
    let (cam_pos, cam_fwd) = active_cam.map_or((Vec3::ZERO, Vec3::NEG_Z), |(xf, _)| {
        (xf.translation(), xf.forward().as_vec3())
    });

    let (sun_dir, sun_color, sun2_dir, sun2_color) = if let Some(loaded) = scene.as_ref() {
        let has_both = loaded.0.probes.sun.is_some() && loaded.0.probes.sun2.is_some();
        let sun_scale = if has_both { 0.62 } else { 1.0 };
        let compress_sun = |rgb: Vec3| -> Vec4 {
            let luma = rgb.x * 0.299 + rgb.y * 0.587 + rgb.z * 0.114;
            if luma <= 1e-4 {
                Vec4::ZERO
            } else {
                (rgb * (sun_scale / (1.0 + luma * 0.85))).extend(0.0)
            }
        };
        let s1 = loaded.0.probes.sun.map_or((Vec4::ZERO, Vec4::ZERO), |sun| {
            (
                sun.way.normalize_or_zero().extend(1.0),
                compress_sun(sun.colour),
            )
        });
        let s2 = loaded
            .0
            .probes
            .sun2
            .map_or((Vec4::ZERO, Vec4::ZERO), |(way, col)| {
                (way.normalize_or_zero().extend(1.0), compress_sun(col))
            });
        (s1.0, s1.1, s2.0, s2.1)
    } else {
        (Vec4::ZERO, Vec4::ZERO, Vec4::ZERO, Vec4::ZERO)
    };

    candidates.clear();
    let max_dist_sq = (MAX_DIST + 8.0) * (MAX_DIST + 8.0);
    let push_candidate =
        |list: &mut Vec<(f32, VolLight)>, pos: Vec3, radius: f32, rgb: Vec3, aim: Vec4| {
            let luma = rgb.x * 0.299 + rgb.y * 0.587 + rgb.z * 0.114;
            if luma <= 0.04 || radius <= 0.2 {
                return;
            }
            let to_light = pos - cam_pos;
            let forward_dist = to_light.dot(cam_fwd);
            if forward_dist < -radius {
                return;
            }
            let dist_sq = to_light.length_squared();
            if dist_sq > max_dist_sq {
                return;
            }
            let fwd_dot = if dist_sq > 1e-6 {
                forward_dist / dist_sq.sqrt()
            } else {
                1.0
            };
            let view_weight = 0.35 + 0.65 * ((fwd_dot + 0.2) / 1.2).clamp(0.0, 1.0);
            let score = (luma * radius.clamp(1.0, 14.0) * view_weight) / (1.0 + dist_sq * 0.06);
            list.push((
                score,
                VolLight {
                    pos_radius: pos.extend(radius),
                    color_strength: rgb.extend(0.0),
                    aim_cone: aim,
                },
            ));
        };

    for light in &fitted.0 {
        let pos = light.position_radius.truncate();
        let radius = light.position_radius.w;
        let lin_col = light.colour;
        push_candidate(&mut candidates, pos, radius, lin_col, light.aim);
    }

    if let Some(blades) = blades.as_ref() {
        for light in &blades.0 {
            let pos = light.position_radius.truncate();
            let radius = light.position_radius.w;
            let mult = light.color_multiplier.w.max(0.0);
            let lin_col = Vec3::new(
                light.color_multiplier.x.max(0.0).powf(2.2),
                light.color_multiplier.y.max(0.0).powf(2.2),
                light.color_multiplier.z.max(0.0).powf(2.2),
            ) * mult;
            push_candidate(&mut candidates, pos, radius, lin_col, Vec4::ZERO);
        }
    }

    if let Some(sl) = scene_lights.as_ref()
        && fitted.0.is_empty()
        && let Some(active) = &sl.active
    {
        for &idx in active {
            if let Some(light) = sl.all.get(idx)
                && light.kind.x == 0
                && light.position_radius.w <= 18.0
            {
                let pos = light.position_radius.truncate();
                let radius = light.position_radius.w.min(8.0);
                let mult = light.color_multiplier.w.clamp(0.0, 2.5);
                let lin_col = Vec3::new(
                    light.color_multiplier.x.max(0.0).powf(2.2),
                    light.color_multiplier.y.max(0.0).powf(2.2),
                    light.color_multiplier.z.max(0.0).powf(2.2),
                ) * (mult * 0.25);
                push_candidate(&mut candidates, pos, radius, lin_col, Vec4::ZERO);
            }
        }
    }

    candidates.sort_by(|a, b| b.0.total_cmp(&a.0));
    let budget = match visual.volumetrics_quality {
        crate::visual_settings::VolumetricsQuality::Low => 10,
        _ => 16,
    };
    let mut packed = [VolLight::default(); MAX_LIGHTS];
    let count = candidates.len().min(budget);
    let cutoff_score = candidates.get(budget).map_or(0.0, |c| c.0);
    for (dst, &(score, src)) in packed.iter_mut().zip(candidates.iter().take(budget)) {
        let mut light = src;
        if cutoff_score > 0.0 && score < cutoff_score * 1.25 {
            let fade = ((score / cutoff_score - 1.0) / 0.25).clamp(0.0, 1.0);
            let c = light.color_strength.truncate() * fade;
            light.color_strength = c.extend(light.color_strength.w);
        }
        *dst = light;
    }

    *state = VolumetricState {
        sun_dir,
        sun_color,
        sun2_dir,
        sun2_color,
        light_count: count as u32,
        lights: packed,
    };
}

#[derive(Resource)]
struct Pipeline {
    march_layout: BindGroupLayoutDescriptor,
    march_rt_layout: Option<BindGroupLayoutDescriptor>,
    composite_layout: BindGroupLayoutDescriptor,
    fullscreen: FullscreenShader,
    march_id: CachedRenderPipelineId,
    march_rt_id: Option<CachedRenderPipelineId>,
    composite_ids: HashMap<(TextureFormat, bool), CachedRenderPipelineId>,
}

#[derive(Component)]
struct PipelineId {
    march: CachedRenderPipelineId,
    march_rt: Option<CachedRenderPipelineId>,
    composite: CachedRenderPipelineId,
}

struct ViewVolumetricsCache {
    uniform_buf: Buffer,
    half_tex: Texture,
    half_view: TextureView,
    half_size: UVec2,
    march_bind_groups: Vec<((TextureViewId, BufferId), BindGroup)>,
    march_rt_bind_groups: Vec<((TextureViewId, BufferId), BindGroup)>,
    comp_bind_groups: Vec<((TextureViewId, TextureViewId, BufferId), BindGroup)>,
}

fn create_half_target(device: &RenderDevice, size: UVec2) -> (Texture, TextureView) {
    let tex = device.create_texture(&TextureDescriptor {
        label: Some("volumetrics_half"),
        size: Extent3d {
            width: size.x.max(1),
            height: size.y.max(1),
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
    (tex, view)
}

fn init(mut commands: Commands, cache: Res<PipelineCache>, fullscreen: Res<FullscreenShader>) {
    let march_layout = BindGroupLayoutDescriptor::new(
        "volumetrics_march",
        &BindGroupLayoutEntries::sequential(
            ShaderStages::FRAGMENT,
            (
                texture_depth_2d(),
                uniform_buffer::<ViewUniform>(true),
                uniform_buffer::<[Vec4; 103]>(false),
            ),
        ),
    );
    let composite_layout = BindGroupLayoutDescriptor::new(
        "volumetrics_composite",
        &BindGroupLayoutEntries::sequential(
            ShaderStages::FRAGMENT,
            (
                texture_2d(TextureSampleType::Float { filterable: false }),
                texture_depth_2d(),
                uniform_buffer::<ViewUniform>(true),
                uniform_buffer::<[Vec4; 103]>(false),
            ),
        ),
    );
    let march_id = cache.queue_render_pipeline(RenderPipelineDescriptor {
        label: Some("volumetrics_march".into()),
        layout: vec![march_layout.clone()],
        vertex: fullscreen.to_vertex_state(),
        fragment: Some(FragmentState {
            constants: Vec::new(),
            shader: SHADER,
            shader_defs: vec![ShaderDefVal::from("VOL_MARCH")],
            entry_point: Some("march_half".into()),
            targets: vec![Some(ColorTargetState {
                format: TextureFormat::Rgba16Float,
                blend: None,
                write_mask: ColorWrites::ALL,
            })],
        }),
        ..default()
    });
    commands.insert_resource(Pipeline {
        march_layout,
        march_rt_layout: None,
        composite_layout,
        fullscreen: fullscreen.clone(),
        march_id,
        march_rt_id: None,
        composite_ids: HashMap::new(),
    });
}

fn prepare(
    mut commands: Commands,
    cache: Res<PipelineCache>,
    mut pipeline: ResMut<Pipeline>,
    views: Query<(Entity, &ExtractedView), With<VolumetricsEnabled>>,
) {
    let pipeline = &mut *pipeline;
    let debug = debug_mode() != 0;
    for (entity, view) in &views {
        if pipeline.march_rt_id.is_none()
            && crate::ray_structures::available()
            && crate::rolloff::enhanced_in_shaders()
        {
            let rt_layout = BindGroupLayoutDescriptor::new(
                "volumetrics_march_rt",
                &BindGroupLayoutEntries::sequential(
                    ShaderStages::FRAGMENT,
                    (
                        texture_depth_2d(),
                        uniform_buffer::<ViewUniform>(true),
                        uniform_buffer::<[Vec4; 103]>(false),
                        acceleration_structure(),
                    ),
                ),
            );
            let rt_id = cache.queue_render_pipeline(RenderPipelineDescriptor {
                label: Some("volumetrics_march_rt".into()),
                layout: vec![rt_layout.clone()],
                vertex: pipeline.fullscreen.to_vertex_state(),
                fragment: Some(FragmentState {
                    constants: Vec::new(),
                    shader: SHADER_RT,
                    shader_defs: vec![
                        ShaderDefVal::from("VOL_MARCH"),
                        ShaderDefVal::from("VOL_RT_OCCLUSION"),
                    ],
                    entry_point: Some("march_half".into()),
                    targets: vec![Some(ColorTargetState {
                        format: TextureFormat::Rgba16Float,
                        blend: None,
                        write_mask: ColorWrites::ALL,
                    })],
                }),
                ..default()
            });
            pipeline.march_rt_layout = Some(rt_layout);
            pipeline.march_rt_id = Some(rt_id);
        }
        let format = view.target_format;
        let composite = *pipeline
            .composite_ids
            .entry((format, debug))
            .or_insert_with(|| {
                let blend = (!debug).then_some(BlendState {
                    color: BlendComponent {
                        src_factor: BlendFactor::One,
                        dst_factor: BlendFactor::One,
                        operation: BlendOperation::Add,
                    },
                    alpha: BlendComponent {
                        src_factor: BlendFactor::Zero,
                        dst_factor: BlendFactor::One,
                        operation: BlendOperation::Add,
                    },
                });
                cache.queue_render_pipeline(RenderPipelineDescriptor {
                    label: Some("volumetrics_composite".into()),
                    layout: vec![pipeline.composite_layout.clone()],
                    vertex: pipeline.fullscreen.to_vertex_state(),
                    fragment: Some(FragmentState {
                        constants: Vec::new(),
                        shader: SHADER,
                        shader_defs: vec![ShaderDefVal::from("VOL_COMPOSITE")],
                        entry_point: Some("composite_upsample".into()),
                        targets: vec![Some(ColorTargetState {
                            format,
                            blend,
                            write_mask: ColorWrites::ALL,
                        })],
                    }),
                    ..default()
                })
            });
        commands.entity(entity).insert(PipelineId {
            march: pipeline.march_id,
            march_rt: pipeline.march_rt_id,
            composite,
        });
    }
}

fn write_words(bytes: &mut [u8], at: &mut usize, words: [u32; 4]) {
    for word in words {
        bytes[*at..*at + 4].copy_from_slice(&word.to_le_bytes());
        *at += 4;
    }
}

fn pack_uniform(
    state: &VolumetricState,
    cam_pos: Vec3,
    bounds: UVec4,
    frame_count: u32,
    strength: f32,
    quality: u32,
) -> [u8; UNIFORM_BYTES] {
    let mut bytes = [0u8; UNIFORM_BYTES];
    let mut at = 0usize;
    write_words(&mut bytes, &mut at, bounds.to_array());
    write_words(
        &mut bytes,
        &mut at,
        state.sun_dir.to_array().map(f32::to_bits),
    );
    write_words(
        &mut bytes,
        &mut at,
        state.sun_color.to_array().map(f32::to_bits),
    );
    write_words(
        &mut bytes,
        &mut at,
        state.sun2_dir.to_array().map(f32::to_bits),
    );
    write_words(
        &mut bytes,
        &mut at,
        state.sun2_color.to_array().map(f32::to_bits),
    );
    write_words(
        &mut bytes,
        &mut at,
        [strength, LOCAL_DENSITY, SUN_DENSITY, MAX_DIST].map(f32::to_bits),
    );
    write_words(
        &mut bytes,
        &mut at,
        [frame_count, state.light_count, debug_mode(), quality],
    );
    for light in &state.lights {
        let to_c = light.pos_radius.truncate() - cam_pos;
        let radius = light.pos_radius.w.max(0.1);
        let c2_minus_r2 = to_c.length_squared() - radius * radius;
        write_words(
            &mut bytes,
            &mut at,
            to_c.extend(radius).to_array().map(f32::to_bits),
        );
        write_words(
            &mut bytes,
            &mut at,
            light
                .color_strength
                .truncate()
                .extend(c2_minus_r2)
                .to_array()
                .map(f32::to_bits),
        );
        write_words(
            &mut bytes,
            &mut at,
            light.aim_cone.to_array().map(f32::to_bits),
        );
    }
    bytes
}

type VolumetricsView = (
    &'static ExtractedView,
    &'static ExtractedCamera,
    &'static ViewTarget,
    &'static ViewUniformOffset,
    &'static ViewPrepassTextures,
    Option<&'static MainPassResolutionOverride>,
    &'static PipelineId,
);

#[allow(clippy::too_many_arguments)]
fn pass(
    view: ViewQuery<VolumetricsView, With<VolumetricsEnabled>>,
    pipeline: Option<Res<Pipeline>>,
    visual: Option<Res<crate::visual_settings::VisualSettings>>,
    state: Res<VolumetricState>,
    queries: Option<Res<RayQueries>>,
    structures: Option<Res<RayStructures>>,
    view_uniforms: Res<ViewUniforms>,
    frame: Res<FrameCount>,
    compiled: Res<crate::warmup::Compiled>,
    cache: Res<PipelineCache>,
    device: Res<RenderDevice>,
    queue: Res<RenderQueue>,
    mut view_cache: Local<HashMap<RetainedViewEntity, ViewVolumetricsCache>>,
    mut ctx: RenderContext,
) {
    let (extracted, camera, target, view_offset, prepass, resolution, id) = view.into_inner();
    let march_rt_render = id.march_rt.and_then(|rid| compiled.render(&cache, rid));
    let march_render = compiled.render(&cache, id.march);
    let comp_render = compiled.render(&cache, id.composite);
    let has_suns = state.sun_dir.w > 0.5 || state.sun2_dir.w > 0.5;
    if !has_suns && state.light_count == 0 {
        return;
    }
    let (
        Some(pipeline),
        Some(march_render),
        Some(comp_render),
        Some(view_binding),
        Some(view_buf),
        Some(depth),
    ) = (
        pipeline,
        march_render,
        comp_render,
        view_uniforms.uniforms.binding(),
        view_uniforms.uniforms.buffer(),
        &prepass.depth,
    )
    else {
        return;
    };
    let view_buf_id = view_buf.id();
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
    let vp_w = bounds.z.saturating_sub(bounds.x).max(1);
    let vp_h = bounds.w.saturating_sub(bounds.y).max(1);
    // Volumetric fog is smooth atmospheric scattering bilaterally upsampled with
    // full-resolution depth; cap the march buffer at 960px on the long edge
    // (1080p's native half-res) so 4K/ultrawide avoids redundant march pixels
    // while keeping silhouettes razor-sharp at native resolution.
    let raw_half_w = vp_w.div_ceil(2).max(1);
    let raw_half_h = vp_h.div_ceil(2).max(1);
    let long_edge = raw_half_w.max(raw_half_h);
    let half_size = if long_edge > 960 {
        let scale = 960.0 / long_edge as f32;
        UVec2::new(
            ((raw_half_w as f32 * scale).round() as u32).max(1),
            ((raw_half_h as f32 * scale).round() as u32).max(1),
        )
    } else {
        UVec2::new(raw_half_w, raw_half_h)
    };

    let entry = view_cache
        .entry(extracted.retained_view_entity)
        .or_insert_with(|| {
            let uniform_buf = device.create_buffer(&BufferDescriptor {
                label: Some("volumetrics_uniform"),
                size: UNIFORM_BYTES as u64,
                usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            let (half_tex, half_view) = create_half_target(&device, half_size);
            ViewVolumetricsCache {
                uniform_buf,
                half_tex,
                half_view,
                half_size,
                march_bind_groups: Vec::with_capacity(4),
                march_rt_bind_groups: Vec::with_capacity(4),
                comp_bind_groups: Vec::with_capacity(4),
            }
        });
    if entry.half_size != half_size {
        let (half_tex, half_view) = create_half_target(&device, half_size);
        entry.half_tex = half_tex;
        entry.half_view = half_view;
        entry.half_size = half_size;
    }

    let visual = crate::visual_settings::active(visual.as_deref());
    let cam_pos = extracted.world_from_view.translation();
    let uniform_bytes = pack_uniform(
        &state,
        cam_pos,
        bounds,
        frame.0,
        visual.volumetrics_strength,
        visual.volumetrics_quality.as_u32(),
    );
    queue.write_buffer(&entry.uniform_buf, 0, &uniform_bytes);

    let depth_id = depth.texture.default_view.id();
    let use_rt = queries.as_deref().is_some_and(|q| q.traced && !q.held)
        && structures.is_some()
        && march_rt_render.is_some()
        && pipeline.march_rt_layout.is_some();

    let (active_march_pipeline, march_bindings) = if use_rt {
        let structures = structures.as_deref().unwrap();
        let rt_layout = pipeline.march_rt_layout.as_ref().unwrap();
        let rt_render = march_rt_render.unwrap();
        let march_key = (depth_id, view_buf_id);
        let bg = if let Some(pos) = entry
            .march_rt_bind_groups
            .iter()
            .position(|(k, _)| *k == march_key)
        {
            let last = entry.march_rt_bind_groups.len() - 1;
            if pos != last {
                entry.march_rt_bind_groups.swap(pos, last);
            }
            &entry.march_rt_bind_groups[last].1
        } else {
            if entry.march_rt_bind_groups.len() >= 4 {
                entry.march_rt_bind_groups.remove(0);
            }
            entry.march_rt_bind_groups.push((
                march_key,
                device.create_bind_group(
                    "volumetrics_march_rt",
                    &cache.get_bind_group_layout(rt_layout),
                    &BindGroupEntries::sequential((
                        &depth.texture.default_view,
                        view_binding.clone(),
                        entry.uniform_buf.as_entire_binding(),
                        structures.tlas().as_binding(),
                    )),
                ),
            ));
            &entry.march_rt_bind_groups[entry.march_rt_bind_groups.len() - 1].1
        };
        (rt_render, bg)
    } else {
        let march_key = (depth_id, view_buf_id);
        let bg = if let Some(pos) = entry
            .march_bind_groups
            .iter()
            .position(|(k, _)| *k == march_key)
        {
            let last = entry.march_bind_groups.len() - 1;
            if pos != last {
                entry.march_bind_groups.swap(pos, last);
            }
            &entry.march_bind_groups[last].1
        } else {
            if entry.march_bind_groups.len() >= 4 {
                entry.march_bind_groups.remove(0);
            }
            entry.march_bind_groups.push((
                march_key,
                device.create_bind_group(
                    "volumetrics_march",
                    &cache.get_bind_group_layout(&pipeline.march_layout),
                    &BindGroupEntries::sequential((
                        &depth.texture.default_view,
                        view_binding.clone(),
                        entry.uniform_buf.as_entire_binding(),
                    )),
                ),
            ));
            &entry.march_bind_groups[entry.march_bind_groups.len() - 1].1
        };
        (march_render, bg)
    };

    let comp_key = (entry.half_view.id(), depth_id, view_buf_id);
    let comp_bindings = if let Some(pos) = entry
        .comp_bind_groups
        .iter()
        .position(|(k, _)| *k == comp_key)
    {
        let last = entry.comp_bind_groups.len() - 1;
        if pos != last {
            entry.comp_bind_groups.swap(pos, last);
        }
        &entry.comp_bind_groups[last].1
    } else {
        if entry.comp_bind_groups.len() >= 4 {
            entry.comp_bind_groups.remove(0);
        }
        entry.comp_bind_groups.push((
            comp_key,
            device.create_bind_group(
                "volumetrics_composite",
                &cache.get_bind_group_layout(&pipeline.composite_layout),
                &BindGroupEntries::sequential((
                    &entry.half_view,
                    &depth.texture.default_view,
                    view_binding,
                    entry.uniform_buf.as_entire_binding(),
                )),
            ),
        ));
        &entry.comp_bind_groups[entry.comp_bind_groups.len() - 1].1
    };

    let diagnostics = ctx.diagnostic_recorder();
    let diagnostics = diagnostics.as_deref();
    let time_span = diagnostics.time_span(ctx.command_encoder(), "volumetrics");
    {
        let mut march_pass = ctx
            .command_encoder()
            .begin_render_pass(&RenderPassDescriptor {
                label: Some("volumetrics_march"),
                color_attachments: &[Some(RenderPassColorAttachment {
                    view: &entry.half_view,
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
        march_pass.set_pipeline(active_march_pipeline);
        march_pass.set_bind_group(0, march_bindings, &[view_offset.offset]);
        march_pass.draw(0..3, 0..1);
    }
    {
        let mut comp_pass = ctx
            .command_encoder()
            .begin_render_pass(&RenderPassDescriptor {
                label: Some("volumetrics_composite"),
                color_attachments: &[Some(RenderPassColorAttachment {
                    view: target.main_texture_view(),
                    depth_slice: None,
                    resolve_target: None,
                    ops: Operations {
                        load: LoadOp::Load,
                        store: StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
        comp_pass.set_pipeline(comp_render);
        comp_pass.set_bind_group(0, comp_bindings, &[view_offset.offset]);
        comp_pass.draw(0..3, 0..1);
    }
    time_span.end(ctx.command_encoder());
}

/// Evaluates the Henyey-Greenstein scattering phase function for cosine angle `cos_theta`
/// and asymmetry factor `g` in `(-1, 1)`.
#[cfg_attr(not(feature = "probes"), allow(dead_code))]
pub(crate) fn hg_phase(cos_theta: f32, g: f32) -> f32 {
    let g2 = g * g;
    let denom = (1.0 + g2 - 2.0 * g * cos_theta).max(1e-4);
    (1.0 - g2) / (4.0 * std::f32::consts::PI * denom.powf(1.5))
}
