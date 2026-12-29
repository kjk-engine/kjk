//! Rain splashes where the drops land (`rain_splashes.wesl`).
//!
//! The splashes are placed and drawn on the GPU, right after the opaque pass
//! and before the screen-space reflections, from what that pass left: the
//! depth prepass says where the surfaces are, the normal prepass which way
//! they face, and the drawn frame how much light falls there and whether a
//! spot is a puddle (its alpha tag). Nothing on the CPU knows where the
//! Hawk's hull or a crate's top is, and the area's lights are baked into the
//! frame rather than kept as a list, so the frame is the one place that
//! knows both. A splash out of the camera's sight is not needed, so placing
//! them from the screen loses nothing.
//!
//! A slot of `SLOT_BYTES` holds one splash. Each slot lands a drop at a
//! world-fixed point of a square window around the camera once per cycle, so
//! a splash stays where it fell while the camera moves.
//!
//! A splash is drawn from a sheet of frames (`rain_splash_sheet.png`): a drop
//! hitting a thin film of water and a drop hitting a puddle, simulated and
//! rendered in Blender, seen from four sides and from above.
//!
//! Splashes appear only in an area whose look file has a `[rain]` table, and
//! only inside its `[[rain_zone]]` boxes. The `[rain_splashes]` table sets how
//! many fall, how big and how bright they are.

use std::collections::HashMap;
use std::num::NonZeroU64;
use std::sync::Arc;

use bevy::asset::{RenderAssetUsages, uuid_handle};
use bevy::camera::Hdr;
use bevy::core_pipeline::core_3d::main_opaque_pass_3d;
use bevy::core_pipeline::prepass::ViewPrepassTextures;
use bevy::core_pipeline::{Core3d, Core3dSystems};
use bevy::image::{ImageAddressMode, ImageFilterMode, ImageSampler, ImageSamplerDescriptor};
use bevy::prelude::*;
use bevy::render::diagnostic::RecordDiagnostics;
use bevy::render::extract_component::{ExtractComponent, ExtractComponentPlugin};
use bevy::render::extract_resource::{ExtractResource, ExtractResourcePlugin};
use bevy::render::render_asset::RenderAssets;
use bevy::render::render_resource::binding_types::{
    sampler, storage_buffer_read_only, storage_buffer_read_only_sized, storage_buffer_sized,
    texture_2d, texture_depth_2d, uniform_buffer, uniform_buffer_sized,
};
use bevy::render::render_resource::{
    BindGroup, BindGroupEntries, BindGroupLayoutDescriptor, BindGroupLayoutEntries, BlendComponent,
    BlendFactor, BlendOperation, BlendState, Buffer, BufferDescriptor, BufferId, BufferUsages,
    CachedComputePipelineId, CachedRenderPipelineId, ColorTargetState, ColorWrites,
    ComputePassDescriptor, ComputePipelineDescriptor, Extent3d, FragmentState, LoadOp, Operations,
    PipelineCache, RenderPassColorAttachment, RenderPassDescriptor, RenderPipelineDescriptor,
    SamplerBindingType, ShaderStages, StoreOp, TextureDimension, TextureFormat, TextureSampleType,
    TextureViewId, VertexState,
};
use bevy::render::renderer::{RenderContext, RenderDevice, RenderQueue, ViewQuery};
use bevy::render::storage::GpuShaderBuffer;
use bevy::render::texture::GpuImage;
use bevy::render::view::{
    ExtractedView, RetainedViewEntity, ViewTarget, ViewUniform, ViewUniformOffset, ViewUniforms,
};
use bevy::render::{Render, RenderApp, RenderSystems};
use bevy::shader::ShaderDefVal;

use kjk_game::lifecycle_view::SceneCamera;
use kjk_game::passes::SsrPass;
use kjk_game::prepasses::{
    DeclarePrepassNeeds, DepthCoverage, DerivedPrepasses, Need, PrepassNeeds,
};
use kjk_game::scene::PrimaryScene;

const SHADER: Handle<Shader> = crate::shaders::RAIN_SPLASHES.handle();
const SHEET: Handle<Image> = uuid_handle!("7a3f5c19-2e84-4b6d-9f01-c8d2e4a6b730");
/// Halvings of the sheet. Its smallest tiles are 4 by 2 texels.
const SHEET_MIPS: u32 = 6;

/// One splash on the GPU: where, its age, the surface's normal, the puddle
/// share, its light and its random number (`Splash` in the shader).
const SLOT_BYTES: u64 = 48;
const MAX_SLOTS: u32 = 65_536;
const MAX_ZONES: usize = 8;
const PARAMS_BYTES: usize = 16 * (5 + 2 * MAX_ZONES);
/// The share of a slot's cycle a splash lives at the most.
const DUTY: f32 = 0.6;
/// One extra splash slot on the GPU: two `vec4`s.
const EXTRA_BYTES: u64 = 32;

/// Splash slots that other systems place, such as rain running off a mesh
/// where its stream or drips land. The compute pass places each one as it
/// places its own, from the surface the camera sees there, and draws it with
/// the same look. Each slot lands a splash once every `period` seconds.
#[derive(Resource, Clone, Default, ExtractResource)]
#[extract_app(bevy::render::RenderApp)]
pub struct ExtraSplashes(pub Arc<Vec<ExtraSplash>>);

#[derive(Clone, Copy, Debug)]
pub struct ExtraSplash {
    /// Where it lands (Bevy world space).
    pub at: Vec3,
    pub period: f32,
    /// When in its period it lands, from 0 to 1.
    pub phase: f32,
    /// How far each landing strays from `at` (metres).
    pub spread: f32,
    /// How much brighter it is than a raindrop's splash.
    pub gain: f32,
}

/// The area's splashes, from its look file. `on` is false where it does not
/// rain.
#[derive(Resource, Clone, Default, ExtractResource)]
#[extract_app(bevy::render::RenderApp)]
pub struct SplashLook {
    pub on: bool,
    /// Splashes per square metre per second on open ground in a downpour.
    /// The weather (`weather_air.rs`) lets a share of them land, as
    /// `rain::RainIntensity` says.
    pub rate: f32,
    /// The rain amount the look file is tuned for, against which the
    /// runoff's drips splash.
    pub made_amount: f32,
    /// Splashes fall within this many metres of the camera.
    pub radius: f32,
    /// How long a splash lasts, in seconds.
    pub life: f32,
    /// The size of a splash on a floor and in a puddle, in metres. The crown
    /// stands about two thirds of it tall at its tallest.
    pub height: [f32; 2],
    /// The widest a puddle's ring spreads, in metres.
    pub ring: f32,
    /// How bright a splash is against the light of the floor around it.
    pub brightness: f32,
    /// The least light a splash keeps where the floor is black.
    pub least_light: f32,
    pub tint: Vec3,
    /// The rain zones (Bevy world space, min and max). None means rain
    /// everywhere.
    pub zones: Vec<(Vec3, Vec3)>,
}

impl SplashLook {
    fn slots(&self) -> u32 {
        let span = self.radius * 2.0;
        let wanted = self.rate * span * span * self.life / DUTY;
        (wanted.ceil() as u32).clamp(64, MAX_SLOTS)
    }
}

use kjk_game::look_file::number as get_f32;

/// The splashes of an area's look file `file`, which fall only with its
/// rain (`[rain]` with drops).
fn read_look(file: &kjk_game::look_file::Look) -> Option<SplashLook> {
    let area = file.area.as_ref()?;
    let rain = area.rain.as_ref()?;
    let empty = toml_edit::Table::new();
    let own = file
        .table
        .get("rain_splashes")
        .and_then(|v| v.as_table())
        .unwrap_or(&empty);
    let mut zones = rain.zones_in_bevy();
    zones.truncate(MAX_ZONES);
    let look = SplashLook {
        on: true,
        rate: get_f32(own, "rate").unwrap_or(22.0).clamp(0.0, 200.0)
            * kjk_game::look_file::rain_amount(1.0),
        made_amount: area.rain_amount(),
        radius: get_f32(own, "radius").unwrap_or(14.0).clamp(4.0, 40.0),
        life: get_f32(own, "life").unwrap_or(0.24).clamp(0.05, 1.0),
        height: [
            get_f32(own, "height").unwrap_or(0.07).clamp(0.01, 0.5),
            get_f32(own, "puddle_height")
                .unwrap_or(0.10)
                .clamp(0.01, 0.5),
        ],
        ring: get_f32(own, "puddle_ring").unwrap_or(0.16).clamp(0.02, 1.0),
        brightness: get_f32(own, "brightness").unwrap_or(6.0).clamp(0.0, 40.0),
        least_light: get_f32(own, "least_light").unwrap_or(0.002).clamp(0.0, 1.0),
        tint: kjk_game::look_file::vec3(own, "tint").map_or(Vec3::new(0.85, 0.92, 1.0), Vec3::from),
        zones,
    };
    (look.rate > 0.0).then_some(look)
}

fn load_on_scene(
    primary: PrimaryScene,
    mut look: ResMut<SplashLook>,
    mut images: ResMut<Assets<Image>>,
    mut last_rev: Local<u64>,
) {
    let rev = primary.rev();
    if *last_rev == rev {
        return;
    }
    *last_rev = rev;
    *look = primary
        .get()
        .and_then(|scene| scene.look.as_deref())
        .and_then(read_look)
        .unwrap_or(SplashLook::default());
    load_sheet(look.on, &mut images);
    if look.on {
        info!(
            "rain splashes: {} slots, {:.1} per m² per second within {:.0} m",
            look.slots(),
            look.rate,
            look.radius
        );
    }
}

/// Decodes the splash sheet for an area with splashes, and lets it go in
/// an area without them.
fn load_sheet(on: bool, images: &mut Assets<Image>) {
    if !on {
        let _ = images.remove(&SHEET);
        return;
    }
    if images.contains(&SHEET) {
        return;
    }
    match sheet_image() {
        Ok(image) => {
            let _ = images.insert(&SHEET, image);
        }
        Err(error) => error!("rain splashes: the splash sheet does not decode: {error}"),
    }
}

/// The sheet's file. It is in a function and not in a `const`, so that the
/// crate's metadata has no copy of it.
fn sheet_png() -> &'static [u8] {
    include_bytes!("../textures/rain_splash_sheet.png")
}

/// The sheet with its mip chain. Each smaller level averages the colour by
/// coverage, so the clear texels around the water do not darken its edge or
/// pull its normals flat.
fn sheet_image() -> Result<Image, image::ImageError> {
    let level0 =
        image::load_from_memory_with_format(sheet_png(), image::ImageFormat::Png)?.into_rgba8();
    let (width, height) = level0.dimensions();
    let mut data = level0.as_raw().clone();
    let mut level = level0.into_raw();
    let (mut w, mut h) = (width as usize, height as usize);
    for _ in 1..SHEET_MIPS {
        let (nw, nh) = (w / 2, h / 2);
        let mut next = vec![0u8; nw * nh * 4];
        for y in 0..nh {
            for x in 0..nw {
                let mut sum = [0f32; 4];
                for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                    let at = ((y * 2 + dy) * w + x * 2 + dx) * 4;
                    let alpha = f32::from(level[at + 3]);
                    for c in 0..3 {
                        sum[c] += f32::from(level[at + c]) * alpha;
                    }
                    sum[3] += alpha;
                }
                let at = (y * nw + x) * 4;
                for c in 0..3 {
                    next[at + c] = if sum[3] > 0.0 {
                        (sum[c] / sum[3]).round() as u8
                    } else {
                        0
                    };
                }
                next[at + 3] = (sum[3] / 4.0).round() as u8;
            }
        }
        data.extend_from_slice(&next);
        level = next;
        (w, h) = (nw, nh);
    }
    let mut image = Image::new_uninit(
        Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        TextureFormat::Rgba8Unorm,
        RenderAssetUsages::RENDER_WORLD,
    );
    image.data = Some(data);
    image.texture_descriptor.mip_level_count = SHEET_MIPS;
    image.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
        address_mode_u: ImageAddressMode::ClampToEdge,
        address_mode_v: ImageAddressMode::ClampToEdge,
        mag_filter: ImageFilterMode::Linear,
        min_filter: ImageFilterMode::Linear,
        mipmap_filter: ImageFilterMode::Linear,
        ..default()
    });
    Ok(image)
}

/// Marks a single-sample HDR scene camera that draws rain splashes.
#[derive(Component, ExtractComponent, Clone, Copy)]
#[extract_app(bevy::render::RenderApp)]
pub struct SplashesEnabled;

/// The animation clock's seconds, which the splashes are timed by, as the
/// runoff's drops are (`rain_runoff::CLOCK`). `anim` holds it still.
#[derive(Resource, ExtractResource, Clone, Copy, Default)]
#[extract_app(bevy::render::RenderApp)]
pub struct SplashClock(pub f32);

#[allow(clippy::type_complexity)]
fn mark(
    look: Res<SplashLook>,
    (time, held, mut clock): (Res<Time>, Res<console::AnimationTime>, ResMut<SplashClock>),
    intensity: Res<crate::rain::RainIntensity>,
    lighting: Option<Res<kjk_game::rolloff::LightingMode>>,
    mut needs: ResMut<PrepassNeeds>,
    cameras: Query<
        (Entity, Has<Hdr>, &Msaa, Has<SplashesEnabled>),
        (SceneCamera, With<DerivedPrepasses>),
    >,
    mut commands: Commands,
) {
    // The splashes draw in linear light, over the puddles' tags in the
    // frame's alpha, which only Enhanced lighting writes. In dry weather no
    // splash lands, so they ask for no prepass.
    let enhanced = lighting.is_some_and(|mode| mode.enhanced());
    let raining = intensity.0 > 0.0;
    if look.on {
        clock.0 = kjk_game::scene::animation_seconds(&time, &held);
    }
    for (camera, hdr, msaa, has) in &cameras {
        let on = look.on && raining && enhanced && hdr && *msaa == Msaa::Off;
        if on {
            needs.declare(
                "rain_splashes",
                Need {
                    depth: DepthCoverage::Full,
                    normals: true,
                    motion: false,
                },
            );
        }
        if on && !has {
            commands.entity(camera).try_insert(SplashesEnabled);
        }
        if !on && has {
            commands.entity(camera).try_remove::<SplashesEnabled>();
        }
    }
}

pub struct RainSplashesPlugin;

impl Plugin for RainSplashesPlugin {
    fn build(&self, app: &mut App) {
        crate::shaders::RAIN_SPLASHES.load(app);
        app.init_resource::<SplashLook>()
            .init_resource::<ExtraSplashes>()
            .init_resource::<SplashClock>()
            .add_plugins((
                ExtractComponentPlugin::<SplashesEnabled>::default(),
                ExtractResourcePlugin::<SplashClock>::default(),
                ExtractResourcePlugin::<SplashLook>::default(),
                ExtractResourcePlugin::<ExtraSplashes>::default(),
            ))
            .add_systems(
                Update,
                load_on_scene
                    .after(crate::atmosphere::WeatherFollowed)
                    .run_if(crate::atmosphere::weather_on),
            )
            .add_systems(
                Last,
                mark.in_set(DeclarePrepassNeeds)
                    .after(kjk_game::temporal::Applied)
                    .run_if(crate::atmosphere::weather_on),
            );
        let Some(render_app) = app.get_sub_app_mut(RenderApp) else {
            return;
        };
        render_app
            .init_resource::<ViewCaches>()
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
                    .in_set(Core3dSystems::MainPass)
                    .after(main_opaque_pass_3d)
                    .before(SsrPass),
            );
    }
}

#[derive(Resource)]
struct Pipeline {
    place_layout: BindGroupLayoutDescriptor,
    draw_layout: BindGroupLayoutDescriptor,
    place: CachedComputePipelineId,
    draws: HashMap<TextureFormat, CachedRenderPipelineId>,
}

#[derive(Component)]
struct DrawPipeline(CachedRenderPipelineId);

fn init(mut commands: Commands, cache: Res<PipelineCache>) {
    let place_layout = BindGroupLayoutDescriptor::new(
        "rain_splashes_place",
        &BindGroupLayoutEntries::sequential(
            ShaderStages::COMPUTE,
            (
                uniform_buffer::<ViewUniform>(true),
                uniform_buffer_sized(false, NonZeroU64::new(PARAMS_BYTES as u64)),
                texture_depth_2d(),
                texture_2d(TextureSampleType::Float { filterable: false }),
                texture_2d(TextureSampleType::Float { filterable: false }),
                storage_buffer_sized(false, NonZeroU64::new(SLOT_BYTES)),
                texture_2d(TextureSampleType::Float { filterable: false }),
                storage_buffer_read_only::<crate::rain::RainMapParams>(false),
                storage_buffer_read_only_sized(false, NonZeroU64::new(EXTRA_BYTES)),
            ),
        ),
    );
    let draw_layout = BindGroupLayoutDescriptor::new(
        "rain_splashes_draw",
        &BindGroupLayoutEntries::sequential(
            ShaderStages::VERTEX_FRAGMENT,
            (
                uniform_buffer::<ViewUniform>(true),
                uniform_buffer_sized(false, NonZeroU64::new(PARAMS_BYTES as u64)),
                texture_depth_2d(),
                texture_2d(TextureSampleType::Float { filterable: false }),
                storage_buffer_read_only_sized(false, NonZeroU64::new(SLOT_BYTES)),
                texture_2d(TextureSampleType::Float { filterable: true }),
                sampler(SamplerBindingType::Filtering),
            ),
        ),
    );
    let place = cache.queue_compute_pipeline(ComputePipelineDescriptor {
        label: Some("rain_splashes_place".into()),
        layout: vec![place_layout.clone()],
        shader: SHADER,
        shader_defs: vec![ShaderDefVal::from("SPLASH_PLACE")],
        entry_point: Some("place".into()),
        ..default()
    });
    commands.insert_resource(Pipeline {
        place_layout,
        draw_layout,
        place,
        draws: HashMap::new(),
    });
}

fn prepare(
    mut commands: Commands,
    cache: Res<PipelineCache>,
    mut pipeline: ResMut<Pipeline>,
    views: Query<(Entity, &ExtractedView), With<SplashesEnabled>>,
    (live_views, mut caches): (
        Option<Res<kjk_game::view_cache::LiveViews>>,
        ResMut<ViewCaches>,
    ),
) {
    kjk_game::view_cache::prune(&mut caches.0, live_views.as_deref());
    // Without a view that draws splashes, the views' buffers are let go.
    if views.is_empty() && !caches.0.is_empty() {
        caches.0.clear();
    }
    let pipeline = &mut *pipeline;
    for (entity, view) in &views {
        let layout = pipeline.draw_layout.clone();
        let id = *pipeline.draws.entry(view.target_format).or_insert_with(|| {
            cache.queue_render_pipeline(RenderPipelineDescriptor {
                label: Some("rain_splashes_draw".into()),
                layout: vec![layout],
                vertex: VertexState {
                    shader: SHADER,
                    entry_point: Some("vertex".into()),
                    ..default()
                },
                fragment: Some(FragmentState {
                    shader: SHADER,
                    entry_point: Some("fragment".into()),
                    targets: vec![Some(ColorTargetState {
                        format: view.target_format,
                        // Premultiplied: the water adds its light and
                        // hides a little of the floor behind it.
                        blend: Some(BlendState {
                            color: BlendComponent {
                                src_factor: BlendFactor::One,
                                dst_factor: BlendFactor::OneMinusSrcAlpha,
                                operation: BlendOperation::Add,
                            },
                            alpha: BlendComponent {
                                src_factor: BlendFactor::Zero,
                                dst_factor: BlendFactor::One,
                                operation: BlendOperation::Add,
                            },
                        }),
                        // The alpha keeps the tag the reflections read.
                        write_mask: ColorWrites::COLOR,
                    })],
                    ..default()
                }),
                ..default()
            })
        });
        commands.entity(entity).insert(DrawPipeline(id));
    }
}

/// The views and buffers a bind group was made with: the frame, the depth,
/// the normals, the rain map and the splash sheet, then the view's uniforms
/// and the rain map's settings.
type BindKey = ([TextureViewId; 5], BufferId, BufferId);

/// Each view's splash buffers and bind groups (`ViewCache`), kept while a
/// view draws splashes (`prepare`).
#[derive(Resource, Default)]
struct ViewCaches(HashMap<RetainedViewEntity, ViewCache>);

struct ViewCache {
    params: Buffer,
    slots: Buffer,
    slot_count: u32,
    extra: Buffer,
    /// The list `extra` holds.
    extra_of: Option<Arc<Vec<ExtraSplash>>>,
    place: Vec<(BindKey, BindGroup)>,
    draw: Vec<(BindKey, BindGroup)>,
}

fn cached(
    list: &mut Vec<(BindKey, BindGroup)>,
    key: BindKey,
    make: impl FnOnce() -> BindGroup,
) -> &BindGroup {
    if let Some(pos) = list.iter().position(|(k, _)| *k == key) {
        return &list[pos].1;
    }
    if list.len() >= 4 {
        list.remove(0);
    }
    list.push((key, make()));
    &list[list.len() - 1].1
}

#[allow(clippy::too_many_arguments)]
fn pass(
    view: ViewQuery<
        (
            &ExtractedView,
            &ViewTarget,
            &ViewUniformOffset,
            &ViewPrepassTextures,
            &DrawPipeline,
        ),
        With<SplashesEnabled>,
    >,
    pipeline: Option<Res<Pipeline>>,
    look: Res<SplashLook>,
    rain: Option<Res<crate::rain::RainIntensity>>,
    extra_splashes: Res<ExtraSplashes>,
    view_uniforms: Res<ViewUniforms>,
    clock: Res<SplashClock>,
    compiled: Res<kjk_game::pipelines::Compiled>,
    cache: Res<PipelineCache>,
    device: Res<RenderDevice>,
    queue: Res<RenderQueue>,
    pass_times: Option<Res<kjk_game::pass_times::PassTimes>>,
    images: Res<RenderAssets<GpuImage>>,
    shader_buffers: Res<RenderAssets<GpuShaderBuffer>>,
    mut view_cache: ResMut<ViewCaches>,
    mut ctx: RenderContext,
) {
    let (extracted, target, view_offset, prepass, draw_id) = view.into_inner();
    // A minimised window has no pixels, and `surface_at` divides by the
    // viewport's size.
    if !look.on || extracted.viewport.z == 0 || extracted.viewport.w == 0 {
        return;
    }
    let (Some(pipeline), Some(view_binding), Some(view_buffer), Some(depth), Some(normal)) = (
        pipeline,
        view_uniforms.uniforms.binding(),
        view_uniforms.uniforms.buffer(),
        &prepass.depth,
        &prepass.normal,
    ) else {
        return;
    };
    let (Some(rain_map), Some(rain_map_params), Some(sheet)) = (
        images.get(&crate::rain::RAIN_MAP),
        shader_buffers.get(&crate::rain::RAIN_MAP_PARAMS),
        images.get(&SHEET),
    ) else {
        return;
    };
    let (Some(place), Some(draw)) = (
        compiled.compute(&cache, pipeline.place),
        compiled.render(&cache, draw_id.0),
    ) else {
        return;
    };
    let own_slots = look.slots();
    let extra_count = extra_splashes.0.len() as u32;
    let slot_count = own_slots + extra_count;
    let entry = view_cache
        .0
        .entry(extracted.retained_view_entity)
        .or_insert_with(|| ViewCache {
            params: device.create_buffer(&BufferDescriptor {
                label: Some("rain_splashes_params"),
                size: PARAMS_BYTES as u64,
                usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            slots: device.create_buffer(&BufferDescriptor {
                label: Some("rain_splashes_slots"),
                size: SLOT_BYTES,
                usage: BufferUsages::STORAGE,
                mapped_at_creation: false,
            }),
            slot_count: 0,
            extra: device.create_buffer(&BufferDescriptor {
                label: Some("rain_splashes_extra"),
                size: EXTRA_BYTES,
                usage: BufferUsages::STORAGE,
                mapped_at_creation: false,
            }),
            extra_of: None,
            place: Vec::new(),
            draw: Vec::new(),
        });
    if entry
        .extra_of
        .as_ref()
        .is_none_or(|old| !Arc::ptr_eq(old, &extra_splashes.0))
    {
        let mut bytes = Vec::with_capacity(extra_splashes.0.len() * EXTRA_BYTES as usize);
        for splash in extra_splashes.0.iter() {
            for word in [
                splash.at.x,
                splash.at.y,
                splash.at.z,
                splash.period,
                splash.spread,
                splash.phase,
                splash.gain,
                0.0,
            ] {
                bytes.extend_from_slice(&word.to_le_bytes());
            }
        }
        bytes.resize(bytes.len().max(EXTRA_BYTES as usize), 0);
        entry.extra = device.create_buffer(&BufferDescriptor {
            label: Some("rain_splashes_extra"),
            size: bytes.len() as u64,
            usage: BufferUsages::STORAGE | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        queue.write_buffer(&entry.extra, 0, &bytes);
        entry.extra_of = Some(extra_splashes.0.clone());
        entry.place.clear();
    }
    if entry.slot_count != slot_count {
        entry.slots = device.create_buffer(&BufferDescriptor {
            label: Some("rain_splashes_slots"),
            size: SLOT_BYTES * u64::from(slot_count),
            usage: BufferUsages::STORAGE,
            mapped_at_creation: false,
        });
        entry.slot_count = slot_count;
        entry.place.clear();
        entry.draw.clear();
    }

    let camera = extracted.world_from_view.translation();
    let mut words = [0f32; PARAMS_BYTES / 4];
    words[0..4].copy_from_slice(&[camera.x, camera.y, camera.z, clock.0]);
    words[4..8].copy_from_slice(&[look.rate, look.radius, look.life, own_slots as f32]);
    words[8..12].copy_from_slice(&[look.height[0], look.brightness, look.height[1], look.ring]);
    words[12..16].copy_from_slice(&[look.tint.x, look.tint.y, look.tint.z, look.least_light]);
    for (i, (lo, hi)) in look.zones.iter().take(MAX_ZONES).enumerate() {
        let at = 20 + i * 8;
        words[at..at + 3].copy_from_slice(&lo.to_array());
        words[at + 4..at + 7].copy_from_slice(&hi.to_array());
    }
    let mut bytes = [0u8; PARAMS_BYTES];
    for (i, word) in words.iter().enumerate() {
        bytes[i * 4..i * 4 + 4].copy_from_slice(&word.to_le_bytes());
    }
    let zone_count = look.zones.len().min(MAX_ZONES) as u32;
    bytes[64..68].copy_from_slice(&zone_count.to_le_bytes());
    bytes[68..72].copy_from_slice(&extra_count.to_le_bytes());
    // The share of the slots that land now: the rain now against a
    // downpour, and the runoff's drips against the look file's rain.
    let amount = rain.map_or(look.made_amount, |r| r.0);
    let own_share = amount / kjk_game::look_file::rain_amount(1.0);
    let drip_share = if look.made_amount > 0.0 {
        (amount / look.made_amount).min(1.0)
    } else {
        1.0
    };
    bytes[72..76].copy_from_slice(&own_share.to_le_bytes());
    bytes[76..80].copy_from_slice(&drip_share.to_le_bytes());
    queue.write_buffer(&entry.params, 0, &bytes);

    let scene = target.main_texture_view();
    let key = (
        [
            scene.id(),
            depth.texture.default_view.id(),
            normal.texture.default_view.id(),
            rain_map.texture_view.id(),
            sheet.texture_view.id(),
        ],
        view_buffer.id(),
        rain_map_params.buffer.id(),
    );
    let place_group = cached(&mut entry.place, key, || {
        device.create_bind_group(
            "rain_splashes_place",
            &cache.get_bind_group_layout(&pipeline.place_layout),
            &BindGroupEntries::sequential((
                view_binding.clone(),
                entry.params.as_entire_binding(),
                &depth.texture.default_view,
                &normal.texture.default_view,
                scene,
                entry.slots.as_entire_binding(),
                &rain_map.texture_view,
                rain_map_params.buffer.as_entire_binding(),
                entry.extra.as_entire_binding(),
            )),
        )
    })
    .clone();
    let draw_group = cached(&mut entry.draw, key, || {
        device.create_bind_group(
            "rain_splashes_draw",
            &cache.get_bind_group_layout(&pipeline.draw_layout),
            &BindGroupEntries::sequential((
                view_binding.clone(),
                entry.params.as_entire_binding(),
                &depth.texture.default_view,
                &normal.texture.default_view,
                entry.slots.as_entire_binding(),
                &sheet.texture_view,
                &sheet.sampler,
            )),
        )
    })
    .clone();

    let diagnostics = ctx.diagnostic_recorder();
    let diagnostics = diagnostics.as_deref();
    let time_span = diagnostics.time_span(ctx.command_encoder(), "rain_splashes");
    let pairs = pass_times
        .as_deref()
        .and_then(|times| times.pairs("rain_splashes", 2));
    if let (Some(times), Some(pairs)) = (&pass_times, &pairs) {
        times.tie(ctx.command_encoder(), scene, pairs);
    }
    {
        let mut cpass = ctx
            .command_encoder()
            .begin_compute_pass(&ComputePassDescriptor {
                label: Some("rain_splashes_place"),
                timestamp_writes: pairs.as_ref().map(|pairs| pairs.compute(0)),
            });
        cpass.set_pipeline(place);
        cpass.set_bind_group(0, &place_group, &[view_offset.offset]);
        cpass.dispatch_workgroups(slot_count.div_ceil(64), 1, 1);
    }
    {
        let mut rpass = ctx
            .command_encoder()
            .begin_render_pass(&RenderPassDescriptor {
                label: Some("rain_splashes_draw"),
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
                timestamp_writes: pairs.as_ref().map(|pairs| pairs.render(1)),
                occlusion_query_set: None,
                multiview_mask: None,
            });
        rpass.set_pipeline(draw);
        rpass.set_bind_group(0, &draw_group, &[view_offset.offset]);
        rpass.draw(0..12, 0..slot_count);
    }
    time_span.end(ctx.command_encoder());
}
