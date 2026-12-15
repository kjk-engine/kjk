//! The sky's light in the far haze (`sky_haze.wesl`).
//!
//! Far parts of an area are often painted on its skybox, such as Nar
//! Shaddaa's tower neon and lit windows 280 to 900 m away. They give no
//! light, so without this pass the air over them stays dark, and near and
//! far buildings look equally sharp. Each frame four steps run:
//!
//! 1. `gather` averages the far part of the frame (pixels past `source`
//!    metres, and empty sky) into an image an eighth of the view's size.
//!    Nearer pixels are left out, so the image holds only the far light.
//! 2. `blur` blurs that image wide, across and then down. Each texel then
//!    holds the light the far city sends from around that direction.
//! 3. `settle` blends it with the previous frame's image, keeping
//!    `history` of the old one, so lights that move far away, such as
//!    passing speeders, do not make the haze flicker. The old image is
//!    turned with the camera first, so the haze does not trail a turn.
//! 4. `composite` lays the blurred light over each pixel as haze. A pixel
//!    farther than `start` metres gets more of it the farther it is, up
//!    to `most`, and what lies behind the haze is dimmed by `dim` of that.
//!
//! The haze thus takes the colours of the far city's own lights. Near
//! buildings get almost none, so they stand out dark and sharp against a
//! far city that glows into the rain.
//!
//! The pass runs in an area whose look file has a `[sky_haze]` table, under
//! the Volumetrics option of Enhanced lighting. `KJK_SKY_HAZE=off` turns it
//! off, for a benchmark. Its density follows the weather's air (`weather_air.rs`): at the
//! look file's own rain it is the table's `density`.

use std::collections::HashMap;

use crate::shader_checks::load_internal_asset;
use bevy::asset::uuid_handle;
use bevy::camera::{MainPassResolutionOverride, Viewport};
use bevy::core_pipeline::prepass::ViewPrepassTextures;
use bevy::core_pipeline::{Core3d, Core3dSystems, FullscreenShader};
use bevy::prelude::*;
use bevy::render::camera::ExtractedCamera;
use bevy::render::diagnostic::RecordDiagnostics;
use bevy::render::extract_resource::{ExtractResource, ExtractResourcePlugin};
use bevy::render::render_asset::RenderAssets;
use bevy::render::render_resource::binding_types::{
    sampler, texture_2d, texture_depth_2d, texture_storage_2d, uniform_buffer_sized,
};
use bevy::render::render_resource::{
    BindGroup, BindGroupEntries, BindGroupLayoutDescriptor, BindGroupLayoutEntries, BlendComponent,
    BlendFactor, BlendOperation, BlendState, Buffer, BufferDescriptor, BufferUsages,
    CachedComputePipelineId, CachedRenderPipelineId, ColorTargetState, ColorWrites,
    ComputePassDescriptor, ComputePipelineDescriptor, Extent3d, FilterMode, FragmentState, LoadOp,
    Operations, PipelineCache, RenderPassColorAttachment, RenderPassDescriptor,
    RenderPipelineDescriptor, Sampler, SamplerBindingType, SamplerDescriptor, ShaderStages,
    StorageTextureAccess, StoreOp, TextureDescriptor, TextureDimension, TextureFormat,
    TextureSampleType, TextureUsages, TextureView, TextureViewDescriptor, TextureViewId,
};
use bevy::render::renderer::{RenderContext, RenderDevice, RenderQueue, ViewQuery};
use bevy::render::texture::GpuImage;
use bevy::render::view::{ExtractedView, RetainedViewEntity, ViewTarget};
use bevy::render::{Render, RenderApp, RenderSystems};

use crate::rolloff::LightingMode;
use crate::scene::SceneContent;
use crate::volumetrics::{VolumetricsEnabled, VolumetricsPass};

const SHADER: Handle<Shader> = uuid_handle!("b3a1f6d2-4c8e-4e07-9a52-7d1e0c6f2b84");

/// How many pixels one texel of the small image covers, each way.
const STEP: u32 = 8;
pub(crate) const UNIFORM_BYTES: usize = 6 * 16 + 64 + 2 * 16;

/// Settled sky-haze output handed off to `fog_grid_composite` when both passes
/// run on the same frame, avoiding a second full-screen HDR render pass.
pub(crate) struct SkyHazeViewOut {
    pub uniform: Buffer,
    pub settled: TextureView,
}

#[derive(Resource, Default)]
pub(crate) struct SkyHazePending(pub HashMap<RetainedViewEntity, SkyHazeViewOut>);

/// How the haze is tuned in an area: the look file's `[sky_haze]` table.
#[derive(Clone, Debug, PartialEq)]
pub struct SkyHazeLook {
    /// How far a pixel must be, in metres, for its light to feed the haze.
    pub source: f32,
    /// Over how many metres past `source` the light fades in.
    pub source_fade: f32,
    /// The distance given to empty sky, in metres.
    pub sky_distance: f32,
    /// How wide the light is blurred, as a share of the view's height.
    pub blur: f32,
    /// Where the haze starts, in metres from the camera.
    pub start: f32,
    /// How fast the haze thickens past `start`, per metre.
    pub density: f32,
    /// The most of a pixel the haze can cover, from 0 to 1.
    pub most: f32,
    /// How much of what lies behind the haze it hides, from 0 (none: the
    /// haze only adds light) to 1.
    pub dim: f32,
    /// How bright the haze's light is against the far light it comes from.
    /// The haze is a power mean of the far light (`sky_haze.wesl`), so the
    /// gain acts raised to 1 / 2.2: a gain of 2 brightens it 1.37 times.
    pub gain: f32,
    /// The share of far pixels round a direction under which the unseen
    /// rest count as dark, from 0 to 1. Higher keeps a lone sign seen
    /// through a gap from colouring the haze round it.
    pub fill: f32,
    /// The brightest a far pixel counts as, in the frame's values (1 is
    /// white). A few hot pixels, such as a speeder's streak, then do
    /// not outweigh the many lit windows round them.
    pub ceiling: f32,
    /// How much of the previous frame's far light each frame keeps, from 0
    /// to 0.98.
    pub history: f32,
}

impl Default for SkyHazeLook {
    fn default() -> Self {
        Self {
            source: 200.0,
            source_fade: 60.0,
            sky_distance: 1000.0,
            blur: 0.06,
            start: 30.0,
            density: 0.0025,
            most: 0.6,
            dim: 0.6,
            gain: 1.0,
            fill: 0.5,
            ceiling: 1.0,
            history: 0.9,
        }
    }
}

use crate::look_file::number as get_f32;

/// Reads a look file's `[sky_haze]` table.
pub fn parse_look(table: &toml_edit::Table) -> Option<SkyHazeLook> {
    let haze = table.get("sky_haze")?.as_table()?;
    let base = SkyHazeLook::default();
    let get = |key: &str, default: f32, lo: f32, hi: f32| {
        get_f32(haze, key).unwrap_or(default).clamp(lo, hi)
    };
    Some(SkyHazeLook {
        source: get("source", base.source, 0.0, 5000.0),
        source_fade: get("source_fade", base.source_fade, 1.0, 5000.0),
        sky_distance: get("sky_distance", base.sky_distance, 1.0, 10000.0),
        blur: get("blur", base.blur, 0.0, 0.5),
        start: get("start", base.start, 0.0, 5000.0),
        density: get("density", base.density, 0.0, 1.0),
        most: get("most", base.most, 0.0, 1.0),
        dim: get("dim", base.dim, 0.0, 1.0),
        gain: get("gain", base.gain, 0.0, 64.0),
        fill: get("fill", base.fill, 0.001, 1.0),
        ceiling: get("ceiling", base.ceiling, 0.05, 16.0),
        history: get("history", base.history, 0.0, 0.98),
    })
}

/// Whether the haze may run: `KJK_SKY_HAZE=off` turns it off in every
/// area, for a benchmark that measures what it costs. The perf server can
/// change it while kjk runs (`live_env`).
fn enabled_by_env() -> bool {
    static ON: crate::live_env::Cached<bool> = crate::live_env::Cached::new();
    ON.get(|| {
        !matches!(
            crate::live_env::var("KJK_SKY_HAZE")
                .map(|value| value.trim().to_ascii_lowercase())
                .as_deref(),
            Some("off" | "0" | "false")
        )
    })
}

/// The area's haze tuning, and the fog grid density its look file was made
/// with, which the weather's air is measured against.
#[derive(Resource, Clone, Default)]
struct SkyHazeArea {
    look: Option<SkyHazeLook>,
    made_density: f32,
    generation: u32,
}

/// One frame of the haze's input, sent to the render world.
#[derive(Resource, ExtractResource, Clone, Default)]
#[extract_app(bevy::render::RenderApp)]
struct SkyHazeFrame {
    look: Option<SkyHazeLook>,
    tint: Vec3,
    /// Counts area loads, so the haze forgets the previous area's light.
    generation: u32,
}

pub struct SkyHazePlugin;

impl Plugin for SkyHazePlugin {
    fn build(&self, app: &mut App) {
        load_internal_asset!(app, SHADER, "sky_haze.wesl", crate::shader_checks::wesl);
        app.init_resource::<SkyHazeArea>()
            .init_resource::<SkyHazeFrame>()
            .add_plugins(ExtractResourcePlugin::<SkyHazeFrame>::default())
            .add_systems(
                Update,
                load.run_if(resource_exists_and_changed::<SceneContent>),
            )
            .add_systems(
                Last,
                gather
                    .after(crate::prepasses::DeclarePrepassNeeds)
                    .run_if(crate::atmosphere::weather_on),
            );
        let Some(render_app) = app.get_sub_app_mut(RenderApp) else {
            return;
        };
        render_app
            .init_resource::<SkyHazePending>()
            .init_resource::<ViewHazes>()
            .add_systems(
                Render,
                (
                    // The pipelines are queued only once an area's look
                    // file asks for air or weather, so a game without one
                    // never compiles them.
                    init.run_if(crate::atmosphere::queue_weather_pipelines::<Pipeline>),
                    prepare.run_if(resource_exists::<Pipeline>),
                )
                    .chain()
                    .in_set(RenderSystems::PrepareResources),
            )
            .add_systems(
                Core3d,
                pass.run_if(crate::atmosphere::weather_drawn)
                    .after(Core3dSystems::MainPass)
                    .before(crate::fog_grid::FogGridPass)
                    .before(VolumetricsPass)
                    .before(Core3dSystems::EarlyPostProcess),
            );
    }
}

fn load(scene: Res<SceneContent>, mut area: ResMut<SkyHazeArea>) {
    *area = SkyHazeArea {
        generation: area.generation.wrapping_add(1),
        ..default()
    };
    let Some(look) = crate::look_file::Look::area(scene.0.look.as_deref()) else {
        return;
    };
    area.made_density = look
        .fog_grid
        .as_ref()
        .map_or(crate::fog_grid::FogGridLook::default().density, |grid| {
            grid.density
        });
    area.look = look.sky_haze.clone();
    if let Some(look) = &area.look {
        info!("sky haze: {look:?}");
    }
}

fn gather(
    lighting: Option<Res<LightingMode>>,
    visual: Option<Res<crate::visual_settings::VisualSettings>>,
    area: Res<SkyHazeArea>,
    air: Option<Res<crate::weather_air::AirNow>>,
    cameras: Query<Has<VolumetricsEnabled>, crate::lifecycle_view::SceneCamera>,
    mut frame: ResMut<SkyHazeFrame>,
) {
    let visual = crate::visual_settings::active(visual.as_deref());
    // As `fog_grid::gather` asks: a camera that draws volumetrics, which MSAA
    // turns off, and a volumetrics strength above 0.
    let on = lighting.is_some_and(|mode| mode.enhanced())
        && visual.volumetrics_quality != crate::visual_settings::VolumetricsQuality::Off
        && visual.volumetrics_strength > 0.0
        && cameras.iter().any(|has| has)
        && enabled_by_env();
    let Some(mut look) = area.look.clone().filter(|_| on) else {
        if frame.look.is_some() {
            *frame = SkyHazeFrame::default();
        }
        return;
    };
    let mut tint = Vec3::ONE;
    if let Some(air) = air.as_ref().and_then(|air| air.air.as_ref()) {
        // The haze is as much thicker as the air is denser than the look
        // file's own: thinner when it is dry, thicker in a downpour.
        if area.made_density > 0.0 {
            look.density *= air.density / area.made_density;
        }
        tint = air.colour;
    }
    let next = SkyHazeFrame {
        tint: tint * look.gain,
        look: Some(look),
        generation: area.generation,
    };
    if frame.look != next.look || frame.tint != next.tint || frame.generation != next.generation {
        *frame = next;
    }
}

#[derive(Resource)]
struct Pipeline {
    gather_layout: BindGroupLayoutDescriptor,
    blur_layout: BindGroupLayoutDescriptor,
    settle_layout: BindGroupLayoutDescriptor,
    composite_layout: BindGroupLayoutDescriptor,
    fullscreen: FullscreenShader,
    gather: CachedComputePipelineId,
    blur_across: CachedComputePipelineId,
    blur_down: CachedComputePipelineId,
    settle: CachedComputePipelineId,
    composites: HashMap<TextureFormat, CachedRenderPipelineId>,
    sampler: Sampler,
}

#[derive(Component)]
struct CompositeId(CachedRenderPipelineId);

fn uniform_size() -> std::num::NonZeroU64 {
    std::num::NonZeroU64::new(UNIFORM_BYTES as u64).unwrap()
}

fn init(
    mut commands: Commands,
    cache: Res<PipelineCache>,
    fullscreen: Res<FullscreenShader>,
    device: Res<RenderDevice>,
) {
    let gather_layout = BindGroupLayoutDescriptor::new(
        "sky_haze_gather",
        &BindGroupLayoutEntries::sequential(
            ShaderStages::COMPUTE,
            (
                uniform_buffer_sized(false, Some(uniform_size())),
                texture_2d(TextureSampleType::Float { filterable: false }),
                texture_depth_2d(),
                texture_storage_2d(TextureFormat::Rgba16Float, StorageTextureAccess::WriteOnly),
            ),
        ),
    );
    let blur_layout = BindGroupLayoutDescriptor::new(
        "sky_haze_blur",
        &BindGroupLayoutEntries::sequential(
            ShaderStages::COMPUTE,
            (
                uniform_buffer_sized(false, Some(uniform_size())),
                texture_2d(TextureSampleType::Float { filterable: false }),
                texture_storage_2d(TextureFormat::Rgba16Float, StorageTextureAccess::WriteOnly),
            ),
        ),
    );
    let settle_layout = BindGroupLayoutDescriptor::new(
        "sky_haze_settle",
        &BindGroupLayoutEntries::sequential(
            ShaderStages::COMPUTE,
            (
                uniform_buffer_sized(false, Some(uniform_size())),
                texture_2d(TextureSampleType::Float { filterable: false }),
                texture_2d(TextureSampleType::Float { filterable: true }),
                sampler(SamplerBindingType::Filtering),
                texture_storage_2d(TextureFormat::Rgba16Float, StorageTextureAccess::WriteOnly),
            ),
        ),
    );
    let composite_layout = BindGroupLayoutDescriptor::new(
        "sky_haze_composite",
        &BindGroupLayoutEntries::sequential(
            ShaderStages::FRAGMENT,
            (
                uniform_buffer_sized(false, Some(uniform_size())),
                texture_2d(TextureSampleType::Float { filterable: true }),
                sampler(SamplerBindingType::Filtering),
                texture_depth_2d(),
            ),
        ),
    );
    let compute = |label: &'static str,
                   layout: &BindGroupLayoutDescriptor,
                   def: &'static str,
                   entry: &'static str| {
        cache.queue_compute_pipeline(ComputePipelineDescriptor {
            label: Some(label.into()),
            layout: vec![layout.clone()],
            shader: SHADER,
            shader_defs: vec![def.into()],
            entry_point: Some(entry.into()),
            ..default()
        })
    };
    let gather = compute("sky_haze_gather", &gather_layout, "SKY_GATHER", "gather");
    let blur_across = compute(
        "sky_haze_blur_across",
        &blur_layout,
        "SKY_BLUR",
        "blur_across",
    );
    let blur_down = compute("sky_haze_blur_down", &blur_layout, "SKY_BLUR", "blur_down");
    let settle = compute("sky_haze_settle", &settle_layout, "SKY_SETTLE", "settle");
    let sampler = device.create_sampler(&SamplerDescriptor {
        label: Some("sky_haze"),
        mag_filter: FilterMode::Linear,
        min_filter: FilterMode::Linear,
        ..default()
    });
    commands.insert_resource(Pipeline {
        gather_layout,
        blur_layout,
        settle_layout,
        composite_layout,
        fullscreen: fullscreen.clone(),
        gather,
        blur_across,
        blur_down,
        settle,
        composites: HashMap::new(),
        sampler,
    });
}

/// Each view's haze textures (`ViewHaze`), kept while the area has a haze
/// and let go when it has none (`prepare`).
#[derive(Resource, Default)]
struct ViewHazes(HashMap<RetainedViewEntity, ViewHaze>);

fn prepare(
    mut commands: Commands,
    cache: Res<PipelineCache>,
    frame: Res<SkyHazeFrame>,
    mut pipeline: ResMut<Pipeline>,
    views: Query<(Entity, &ExtractedView), With<VolumetricsEnabled>>,
    mut hazes: ResMut<ViewHazes>,
) {
    if frame.look.is_none() || views.is_empty() {
        // An area without a haze, or a view without volumetrics, lets the
        // views' textures go.
        if !hazes.0.is_empty() {
            hazes.0.clear();
        }
        return;
    }
    let pipeline = &mut *pipeline;
    for (entity, view) in &views {
        let format = view.target_format;
        let id = *pipeline.composites.entry(format).or_insert_with(|| {
            // out = haze + scene * alpha, where alpha is what the haze leaves.
            let blend = BlendState {
                color: BlendComponent {
                    src_factor: BlendFactor::One,
                    dst_factor: BlendFactor::SrcAlpha,
                    operation: BlendOperation::Add,
                },
                alpha: BlendComponent {
                    src_factor: BlendFactor::Zero,
                    dst_factor: BlendFactor::One,
                    operation: BlendOperation::Add,
                },
            };
            cache.queue_render_pipeline(RenderPipelineDescriptor {
                label: Some("sky_haze_composite".into()),
                layout: vec![pipeline.composite_layout.clone()],
                vertex: pipeline.fullscreen.to_vertex_state(),
                fragment: Some(FragmentState {
                    shader: SHADER,
                    shader_defs: vec!["SKY_COMPOSITE".into()],
                    entry_point: Some("composite".into()),
                    targets: vec![Some(ColorTargetState {
                        format,
                        blend: Some(blend),
                        write_mask: ColorWrites::ALL,
                    })],
                    ..default()
                }),
                ..default()
            })
        });
        commands.entity(entity).insert(CompositeId(id));
    }
}

fn small_texture(device: &RenderDevice, size: UVec2, label: &'static str) -> TextureView {
    device
        .create_texture(&TextureDescriptor {
            label: Some(label),
            size: Extent3d {
                width: size.x,
                height: size.y,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format: TextureFormat::Rgba16Float,
            usage: TextureUsages::STORAGE_BINDING | TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        })
        .create_view(&TextureViewDescriptor::default())
}

struct ViewHaze {
    uniform: Buffer,
    size: UVec2,
    /// The gathered image, then the blur's two halves.
    images: [TextureView; 2],
    /// The settled image of this frame and of the last, by turns.
    settled: [TextureView; 2],
    parity: usize,
    generation: u32,
    /// The previous frame's camera turn (`view_from_world`'s rotation) and
    /// projection, for `settle`.
    previous: Option<(Mat3, Vec4)>,
    /// Whether the settled image holds a frame of this area at this size.
    warm: bool,
    /// Cached bind groups (invalidated when `size` or external view IDs change).
    gather_bg: Option<((TextureViewId, TextureViewId), BindGroup)>,
    across_bg: Option<BindGroup>,
    down_bg: Option<BindGroup>,
    settle_bg: [Option<BindGroup>; 2],
    composite_bg: [Option<(TextureViewId, BindGroup)>; 2],
}

fn push_f32s(bytes: &mut [u8], at: &mut usize, values: &[f32]) {
    for &v in values {
        bytes[*at..*at + 4].copy_from_slice(&v.to_le_bytes());
        *at += 4;
    }
}

fn push_u32s(bytes: &mut [u8], at: &mut usize, values: &[u32]) {
    for &w in values {
        bytes[*at..*at + 4].copy_from_slice(&w.to_le_bytes());
        *at += 4;
    }
}

/// Packs the uniform `sky_haze.wesl` reads (`SkyHaze`).
#[allow(clippy::too_many_arguments)]
fn pack_uniform(
    clip_from_view: Mat4,
    bounds: UVec4,
    small: UVec2,
    look: &SkyHazeLook,
    tint: Vec3,
    keep: f32,
    to_previous: Mat3,
    prev_proj: Vec4,
) -> [u8; UNIFORM_BYTES] {
    let mut bytes = [0u8; UNIFORM_BYTES];
    let mut at = 0usize;
    push_f32s(
        &mut bytes,
        &mut at,
        &[
            clip_from_view.w_axis.z,
            clip_from_view.z_axis.z,
            clip_from_view.w_axis.w,
            look.ceiling,
        ],
    );
    push_u32s(&mut bytes, &mut at, &bounds.to_array());
    push_u32s(
        &mut bytes,
        &mut at,
        &[small.x, small.y, STEP, (keep * 1000.0).round() as u32],
    );
    let height = (bounds.w - bounds.y).max(1) as f32 / STEP as f32;
    push_f32s(
        &mut bytes,
        &mut at,
        &[
            look.source,
            look.source_fade,
            look.sky_distance,
            look.blur * height,
        ],
    );
    push_f32s(
        &mut bytes,
        &mut at,
        &[look.start, look.density, look.most, look.dim],
    );
    push_f32s(&mut bytes, &mut at, &[tint.x, tint.y, tint.z, look.fill]);
    push_f32s(
        &mut bytes,
        &mut at,
        &Mat4::from_mat3(to_previous).to_cols_array(),
    );
    push_f32s(&mut bytes, &mut at, &projection(clip_from_view).to_array());
    push_f32s(&mut bytes, &mut at, &prev_proj.to_array());
    debug_assert_eq!(at, UNIFORM_BYTES);
    bytes
}

/// The projection's x scale, y scale, x offset and y offset.
fn projection(clip_from_view: Mat4) -> Vec4 {
    Vec4::new(
        clip_from_view.x_axis.x,
        clip_from_view.y_axis.y,
        clip_from_view.z_axis.x,
        clip_from_view.z_axis.y,
    )
}

type SkyHazeView = (
    &'static ExtractedView,
    &'static ExtractedCamera,
    &'static ViewTarget,
    &'static ViewPrepassTextures,
    Option<&'static MainPassResolutionOverride>,
    &'static CompositeId,
);

#[allow(clippy::too_many_arguments)]
fn pass(
    view: ViewQuery<SkyHazeView, With<VolumetricsEnabled>>,
    pipeline: Option<Res<Pipeline>>,
    frame: Res<SkyHazeFrame>,
    fog_frame: Option<Res<crate::fog_grid::FogGridFrame>>,
    fog_pipeline: Option<Res<crate::fog_grid::Pipeline>>,
    mut pending: ResMut<SkyHazePending>,
    pass_times: Option<Res<crate::pass_times::PassTimes>>,
    compiled: Res<crate::warmup::Compiled>,
    cache: Res<PipelineCache>,
    device: Res<RenderDevice>,
    queue: Res<RenderQueue>,
    images: Res<RenderAssets<GpuImage>>,
    mut hazes: ResMut<ViewHazes>,
    mut ctx: RenderContext,
) {
    let (extracted, camera, target, prepass, resolution, composite_id) = view.into_inner();
    pending.0.remove(&extracted.retained_view_entity);
    let Some(look) = frame.look.as_ref() else {
        return;
    };
    if crate::material::overdraw_debug() != 0 {
        return;
    }
    let Some(pipeline) = pipeline else { return };
    let (Some(gather), Some(blur_across), Some(blur_down), Some(settle), Some(depth)) = (
        compiled.compute(&cache, pipeline.gather),
        compiled.compute(&cache, pipeline.blur_across),
        compiled.compute(&cache, pipeline.blur_down),
        compiled.compute(&cache, pipeline.settle),
        &prepass.depth,
    ) else {
        return;
    };
    let merge_with_fog = fog_frame.as_deref().is_some_and(|fog| {
        crate::fog_grid::can_merge_sky_haze(
            fog,
            fog_pipeline.as_deref(),
            &compiled,
            &cache,
            &images,
            extracted.target_format,
        )
    });
    let composite = if merge_with_fog {
        None
    } else {
        let Some(comp) = compiled.render(&cache, composite_id.0) else {
            return;
        };
        Some(comp)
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
    // A minimised window has no pixels, and `bounds.zw - 1` would wrap.
    if bounds.z <= bounds.x || bounds.w <= bounds.y {
        return;
    }
    let small = UVec2::new(
        (bounds.z - bounds.x).div_ceil(STEP).max(1),
        (bounds.w - bounds.y).div_ceil(STEP).max(1),
    );
    let haze = hazes
        .0
        .entry(extracted.retained_view_entity)
        .or_insert_with(|| ViewHaze {
            uniform: device.create_buffer(&BufferDescriptor {
                label: Some("sky_haze_uniform"),
                size: UNIFORM_BYTES as u64,
                usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            size: UVec2::ZERO,
            images: [
                small_texture(&device, UVec2::ONE, "sky_haze_a"),
                small_texture(&device, UVec2::ONE, "sky_haze_b"),
            ],
            settled: [
                small_texture(&device, UVec2::ONE, "sky_haze_settled_a"),
                small_texture(&device, UVec2::ONE, "sky_haze_settled_b"),
            ],
            parity: 0,
            warm: false,
            generation: frame.generation,
            previous: None,
            gather_bg: None,
            across_bg: None,
            down_bg: None,
            settle_bg: [None, None],
            composite_bg: [None, None],
        });
    if haze.size != small {
        haze.size = small;
        haze.images = [
            small_texture(&device, small, "sky_haze_a"),
            small_texture(&device, small, "sky_haze_b"),
        ];
        haze.settled = [
            small_texture(&device, small, "sky_haze_settled_a"),
            small_texture(&device, small, "sky_haze_settled_b"),
        ];
        haze.warm = false;
        haze.gather_bg = None;
        haze.across_bg = None;
        haze.down_bg = None;
        haze.settle_bg = [None, None];
        haze.composite_bg = [None, None];
    }
    if frame.generation != haze.generation {
        haze.generation = frame.generation;
        haze.warm = false;
    }
    let keep = if haze.warm { look.history } else { 0.0 };
    haze.warm = true;
    let world_from_view = Mat3::from_mat4(extracted.world_from_view.to_matrix());
    let proj = projection(extracted.clip_from_view);
    let (prev_view_from_world, prev_proj) =
        haze.previous.unwrap_or((world_from_view.transpose(), proj));
    haze.previous = Some((world_from_view.transpose(), proj));
    let current = haze.parity;
    let previous = 1 - current;
    haze.parity = previous;
    let uniform_bytes = pack_uniform(
        extracted.clip_from_view,
        bounds,
        small,
        look,
        frame.tint,
        keep,
        prev_view_from_world * world_from_view,
        prev_proj,
    );
    queue.write_buffer(&haze.uniform, 0, &uniform_bytes);

    let layout = |desc: &BindGroupLayoutDescriptor| cache.get_bind_group_layout(desc);
    let gather_key = (
        target.main_texture_view().id(),
        depth.texture.default_view.id(),
    );
    if haze
        .gather_bg
        .as_ref()
        .is_none_or(|(k, _)| *k != gather_key)
    {
        haze.gather_bg = Some((
            gather_key,
            device.create_bind_group(
                "sky_haze_gather",
                &layout(&pipeline.gather_layout),
                &BindGroupEntries::sequential((
                    haze.uniform.as_entire_binding(),
                    target.main_texture_view(),
                    &depth.texture.default_view,
                    &haze.images[0],
                )),
            ),
        ));
    }
    let gather_bg = &haze.gather_bg.as_ref().unwrap().1;
    let across_bg = haze.across_bg.get_or_insert_with(|| {
        device.create_bind_group(
            "sky_haze_blur_across",
            &layout(&pipeline.blur_layout),
            &BindGroupEntries::sequential((
                haze.uniform.as_entire_binding(),
                &haze.images[0],
                &haze.images[1],
            )),
        )
    });
    let down_bg = haze.down_bg.get_or_insert_with(|| {
        device.create_bind_group(
            "sky_haze_blur_down",
            &layout(&pipeline.blur_layout),
            &BindGroupEntries::sequential((
                haze.uniform.as_entire_binding(),
                &haze.images[1],
                &haze.images[0],
            )),
        )
    });
    let settle_bg = haze.settle_bg[current].get_or_insert_with(|| {
        device.create_bind_group(
            "sky_haze_settle",
            &layout(&pipeline.settle_layout),
            &BindGroupEntries::sequential((
                haze.uniform.as_entire_binding(),
                &haze.images[0],
                &haze.settled[previous],
                &pipeline.sampler,
                &haze.settled[current],
            )),
        )
    });

    let diagnostics = ctx.diagnostic_recorder();
    let diagnostics = diagnostics.as_deref();
    let time_span = diagnostics.time_span(ctx.command_encoder(), "sky_haze");
    let parts = if merge_with_fog { 4 } else { 5 };
    let pairs = pass_times
        .as_deref()
        .and_then(|times| times.pairs("sky_haze", parts));
    if let (Some(times), Some(pairs)) = (&pass_times, &pairs) {
        times.tie(ctx.command_encoder(), target.main_texture_view(), pairs);
    }
    let groups_8 = UVec2::new(small.x.div_ceil(8), small.y.div_ceil(8));
    let dispatches = [
        ("sky_haze_gather", gather, gather_bg, groups_8, 0u32),
        (
            "sky_haze_blur_across",
            blur_across,
            across_bg,
            UVec2::new(small.x.div_ceil(64), small.y),
            1,
        ),
        (
            "sky_haze_blur_down",
            blur_down,
            down_bg,
            UVec2::new(small.x, small.y.div_ceil(64)),
            2,
        ),
        ("sky_haze_settle", settle, settle_bg, groups_8, 3),
    ];
    for (label, compute, bg, groups, pair_idx) in dispatches {
        let mut cpass = ctx
            .command_encoder()
            .begin_compute_pass(&ComputePassDescriptor {
                label: Some(label),
                timestamp_writes: pairs.as_ref().map(|p| p.compute(pair_idx)),
            });
        cpass.set_pipeline(compute);
        cpass.set_bind_group(0, bg, &[]);
        cpass.dispatch_workgroups(groups.x, groups.y, 1);
    }
    if merge_with_fog {
        pending.0.insert(
            extracted.retained_view_entity,
            SkyHazeViewOut {
                uniform: haze.uniform.clone(),
                settled: haze.settled[current].clone(),
            },
        );
    } else if let Some(composite) = composite {
        let depth_id = depth.texture.default_view.id();
        if haze.composite_bg[current]
            .as_ref()
            .is_none_or(|(k, _)| *k != depth_id)
        {
            haze.composite_bg[current] = Some((
                depth_id,
                device.create_bind_group(
                    "sky_haze_composite",
                    &layout(&pipeline.composite_layout),
                    &BindGroupEntries::sequential((
                        haze.uniform.as_entire_binding(),
                        &haze.settled[current],
                        &pipeline.sampler,
                        &depth.texture.default_view,
                    )),
                ),
            ));
        }
        let composite_bg = &haze.composite_bg[current].as_ref().unwrap().1;
        let mut rpass = ctx
            .command_encoder()
            .begin_render_pass(&RenderPassDescriptor {
                label: Some("sky_haze_composite"),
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
                timestamp_writes: pairs.as_ref().map(|p| p.render(4)),
                occlusion_query_set: None,
                multiview_mask: None,
            });
        rpass.set_pipeline(composite);
        rpass.set_bind_group(0, composite_bg, &[]);
        rpass.draw(0..3, 0..1);
    }
    time_span.end(ctx.command_encoder());
}
