//! The fog grid (`fog_grid.wesl`): the light that the area's lamps put in the
//! air, held in a grid of cells over the view.
//!
//! The view is cut into `GRID_X` by `GRID_Y` columns, and each column into
//! `GRID_Z` slices that grow longer with distance, up to `far` metres. Every
//! frame three steps run:
//!
//! 1. `inject` finds, for each block of 5 by 5 by 4 cells, the lights whose
//!    reach touches it, then gives each cell the light those lamps scatter
//!    toward the camera. It blends the result with the previous frame's grid,
//!    moved to where the camera is now, so the grid stays smooth.
//! 2. `integrate` sums the cells along each column, front to back, and dims
//!    what lies far behind by the fog's own density.
//! 3. `composite` adds, to each pixel, the sum up to the pixel's depth.
//!
//! The cost depends on the grid's size and on how many lights reach each
//! block, not on how many lights the area has.
//!
//! The area's weather profile (`weather_air.rs`) sets the air: how dense
//! it is now, how it thins with height, its pockets and steam, the colour
//! it gives to light, and the sky's and the sun's light it scatters under
//! open sky (the rain map, `rain.rs`, says where the sky is open).
//!
//! It replaces the local lights of the volumetrics pass (`volumetrics.rs`),
//! which keeps drawing the sun's shafts. `KJK_FOG_GRID` chooses: `on` runs it
//! in every area, `off` keeps the old pass everywhere, and `auto` (the default)
//! runs it in areas whose look file has a `[fog_grid]` table.

use std::collections::HashMap;
use std::sync::OnceLock;

use bevy::asset::{load_internal_asset, uuid_handle};
use bevy::camera::{MainPassResolutionOverride, Viewport};
use bevy::core_pipeline::prepass::ViewPrepassTextures;
use bevy::core_pipeline::{Core3d, Core3dSystems, FullscreenShader};
use bevy::diagnostic::FrameCount;
use bevy::prelude::*;
use bevy::render::camera::ExtractedCamera;
use bevy::render::diagnostic::RecordDiagnostics;
use bevy::render::extract_resource::{ExtractResource, ExtractResourcePlugin};
use bevy::render::render_resource::binding_types::{
    acceleration_structure, sampler, storage_buffer_read_only_sized, texture_2d_array, texture_3d,
    texture_depth_2d, texture_storage_3d, uniform_buffer_sized,
};
use bevy::render::render_resource::{
    BindGroupEntries, BindGroupLayoutDescriptor, BindGroupLayoutEntries, BlendComponent,
    BlendFactor, BlendOperation, BlendState, Buffer, BufferDescriptor, BufferUsages,
    CachedComputePipelineId, CachedRenderPipelineId, ColorTargetState, ColorWrites,
    ComputePassDescriptor, ComputePipelineDescriptor, Extent3d, FilterMode, FragmentState, LoadOp,
    Operations, PipelineCache, RenderPassColorAttachment, RenderPassDescriptor,
    RenderPipelineDescriptor, Sampler, SamplerBindingType, SamplerDescriptor, ShaderStages,
    StorageTextureAccess, StoreOp, TextureDescriptor, TextureDimension, TextureFormat,
    TextureSampleType, TextureUsages, TextureView, TextureViewDescriptor,
};
use bevy::render::renderer::{RenderContext, RenderDevice, RenderQueue, ViewQuery};
use bevy::render::view::{ExtractedView, RetainedViewEntity, ViewTarget};
use bevy::render::{Render, RenderApp, RenderStartup, RenderSystems};

use crate::lifecycle_view::SceneCamera;
use crate::rolloff::LightingMode;
use crate::scene::BladeLights;
use crate::volumetrics::{FittedVolumeLights, VolumetricsEnabled, VolumetricsPass};

const SHADER: Handle<Shader> = uuid_handle!("5d0b7c1e-93a4-4f62-b8e1-2c7a9f40d613");
const AIR_LIGHT_SHADER: Handle<Shader> = uuid_handle!("7c2e5b10-3d6a-4f84-9e1b-0a8f4c6d2e37");

/// The grid's cells across, down and in depth.
const GRID_X: u32 = 160;
const GRID_Y: u32 = 90;
const GRID_Z: u32 = 64;
/// The grid's cells at Volumetrics Low (`fog_grid.wesl`'s `FOG_LOW`).
const LOW_GRID: UVec3 = UVec3::new(80, 45, 32);

/// The grid's cells across, down and in depth.
fn grid_dims(low: bool) -> UVec3 {
    if low {
        LOW_GRID
    } else {
        UVec3::new(GRID_X, GRID_Y, GRID_Z)
    }
}
/// A block of cells shares one list of lights (`fog_grid.wesl`'s `BLOCK_*`).
const BLOCK: UVec3 = UVec3::new(5, 5, 4);
/// The most lights the grid takes in one frame. The ones that matter least
/// to the camera are left out first.
const MAX_GRID_LIGHTS: usize = 4096;
const LIGHT_BYTES: usize = 64;
/// The uniform: 336 bytes of the grid's own, then the air's six vectors
/// and its pockets, two vectors each.
const UNIFORM_BYTES: usize = 336 + 6 * 16 + crate::weather_air::MAX_POCKETS * 32;
/// Where the grid starts, in metres from the camera.
const NEAR: f32 = 0.5;
/// A lamp within this many metres of a hand-placed cone in the look file is
/// left out of the grid while the cones are kept, so its light is not added twice.
const CONE_CLEARANCE: f32 = 1.5;

/// How the grid is tuned in an area: the look file's `[fog_grid]` table.
#[derive(Clone, Debug)]
pub struct FogGridLook {
    /// How much of the light the air scatters, per metre.
    pub density: f32,
    /// How bright the scattered light is, times the Volumetric Strength.
    pub gain: f32,
    /// How far a lamp lights the air, as a share of how far it lights surfaces.
    pub reach: f32,
    /// The radius of a lamp's bright core in the air, in metres. Past it the
    /// lamp's light in the air falls off with the square of the distance.
    pub core: f32,
    /// The radius of the core of a lamp aimed one way, such as a floodlight,
    /// as a share of its reach in the air. The wider core spreads the same
    /// light along the beam instead of round the lamp.
    pub beam: f32,
    /// How bright an aimed lamp's beam is in the air, against a plain lamp's halo.
    pub beam_gain: f32,
    /// The narrowest an aimed lamp's beam is in the air, as the cosine of the
    /// angle from its aim where the beam ends. A wide panel that lights the
    /// floor round it then still shows a beam in the air.
    pub beam_cone: f32,
    /// How much more light the air scatters forward than to the side, from 0
    /// (the same every way) to under 1.
    pub anisotropy: f32,
    /// How far the grid reaches, in metres.
    pub far: f32,
    /// How much of the previous frame's grid each frame keeps, from 0 to 0.98.
    pub history: f32,
    /// Whether the grid draws every hand-placed cone's lamp itself, and the
    /// cones are hidden (`replace_cones = true`, or `KJK_FOG_GRID_CONES=replace`).
    /// A single cone hands its lamp to the grid with `fog_grid = true`.
    pub replace_cones: bool,
    /// The radius of a lamp's core in the light it shines on rain and steam
    /// (`air_light.rs`), in metres. A drop nearer the lamp than this is lit
    /// about as much as one at this distance.
    pub drop_core: f32,
    /// How much the lamps' light brightens the look file's steam plumes:
    /// a puff's colour is its tint times one plus this times the light.
    pub steam_light: f32,
}

impl Default for FogGridLook {
    fn default() -> Self {
        Self {
            density: 0.012,
            gain: 1.0,
            reach: 1.5,
            core: 0.4,
            beam: 0.25,
            beam_gain: 1.0,
            beam_cone: 0.0,
            anisotropy: 0.4,
            far: 200.0,
            history: 0.9,
            replace_cones: false,
            drop_core: 0.5,
            steam_light: 0.0,
        }
    }
}

fn get_f32(table: &toml_edit::Table, key: &str) -> Option<f32> {
    let item = table.get(key)?;
    item.as_float()
        .map(|v| v as f32)
        .or_else(|| item.as_integer().map(|v| v as f32))
}

/// Reads a look file's `[fog_grid]` table.
pub fn parse_look(table: &toml_edit::Table) -> Option<FogGridLook> {
    let grid = table.get("fog_grid")?.as_table()?;
    let base = FogGridLook::default();
    let mut look = FogGridLook {
        density: get_f32(grid, "density").unwrap_or(base.density).max(0.0),
        gain: get_f32(grid, "gain").unwrap_or(base.gain).max(0.0),
        reach: get_f32(grid, "reach")
            .unwrap_or(base.reach)
            .clamp(0.25, 8.0),
        core: get_f32(grid, "core").unwrap_or(base.core).clamp(0.05, 10.0),
        beam: get_f32(grid, "beam").unwrap_or(base.beam).clamp(0.0, 1.0),
        beam_gain: get_f32(grid, "beam_gain")
            .unwrap_or(base.beam_gain)
            .max(0.0),
        beam_cone: get_f32(grid, "beam_cone")
            .unwrap_or(base.beam_cone)
            .clamp(0.0, 0.99),
        anisotropy: get_f32(grid, "anisotropy")
            .unwrap_or(base.anisotropy)
            .clamp(-0.9, 0.9),
        far: get_f32(grid, "far").unwrap_or(base.far).clamp(20.0, 1000.0),
        history: get_f32(grid, "history")
            .unwrap_or(base.history)
            .clamp(0.0, 0.98),
        replace_cones: grid
            .get("replace_cones")
            .and_then(|v| v.as_bool())
            .unwrap_or(base.replace_cones),
        drop_core: get_f32(grid, "drop_core")
            .unwrap_or(base.drop_core)
            .clamp(0.05, 10.0),
        steam_light: get_f32(grid, "steam_light")
            .unwrap_or(base.steam_light)
            .max(0.0),
    };
    if let Some(cones) = cones_override() {
        look.replace_cones = cones;
    }
    Some(look)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Auto,
    On,
    Off,
}

fn mode() -> Mode {
    static MODE: OnceLock<Mode> = OnceLock::new();
    *MODE.get_or_init(|| {
        match std::env::var("KJK_FOG_GRID")
            .map(|value| value.trim().to_ascii_lowercase())
            .as_deref()
        {
            Ok("on" | "1" | "true") => Mode::On,
            Ok("off" | "0" | "false") => Mode::Off,
            _ => Mode::Auto,
        }
    })
}

fn cones_override() -> Option<bool> {
    match std::env::var("KJK_FOG_GRID_CONES")
        .map(|value| value.trim().to_ascii_lowercase())
        .as_deref()
    {
        Ok("replace") => Some(true),
        Ok("keep") => Some(false),
        _ => None,
    }
}

fn debug_mode() -> u32 {
    static DEBUG: OnceLock<u32> = OnceLock::new();
    *DEBUG.get_or_init(|| {
        std::env::var("KJK_FOG_GRID_DEBUG")
            .ok()
            .and_then(|value| value.trim().parse().ok())
            .unwrap_or(0)
    })
}

/// The area's fog grid tuning, set when an area loads (`remaster.rs`).
#[derive(Resource, Clone, Default)]
pub struct FogGridArea {
    pub look: Option<FogGridLook>,
    /// Where the look file's hand-placed cones that are still drawn start, in
    /// Bevy space. The grid leaves out the lamps there.
    pub cone_spots: Vec<Vec3>,
    /// Counts area loads, so the grid forgets the previous area's light.
    pub generation: u32,
}

impl FogGridArea {
    /// The tuning the grid runs with in this area, or `None` when the old
    /// pass draws the lamps' light in the air.
    pub fn tuning(&self) -> Option<FogGridLook> {
        match mode() {
            Mode::Off => None,
            Mode::On => {
                let mut look = self.look.clone().unwrap_or_else(FogGridLook::default);
                if let Some(cones) = cones_override() {
                    look.replace_cones = cones;
                }
                Some(look)
            }
            Mode::Auto => self.look.clone(),
        }
    }

    /// Whether every one of the look file's cones should be hidden because
    /// the grid draws their lamps.
    pub fn hides_cones(&self) -> bool {
        self.tuning().is_some_and(|look| look.replace_cones)
    }
}

#[derive(Clone, Copy, Default)]
struct FogLight {
    pos_radius: Vec4,
    colour_core: Vec4,
    aim: Vec4,
    way: Vec4,
}

/// One frame of the grid's input, sent to the render world.
#[derive(Resource, ExtractResource, Clone, Default)]
#[extract_app(bevy::render::RenderApp)]
pub(crate) struct FogGridFrame {
    tuning: Option<FogGridLook>,
    air: Option<crate::weather_air::Air>,
    time: f32,
    strength: f32,
    generation: u32,
    lights: Vec<FogLight>,
    /// Volumetrics at Low: a coarser grid (`LOW_GRID`).
    low: bool,
    /// How many of the first lights have maps (`fog_beams.rs`).
    beam_lights: usize,
}

impl FogGridFrame {
    pub(crate) fn active(&self) -> bool {
        self.tuning.is_some()
    }

    /// The light the grid's lamps shine on a wisp of steam at `p`, as
    /// `fog_grid.wesl`'s `drop_light` gives it to the rain, times the look
    /// file's `steam_light`. None when the grid does not run or
    /// `KJK_RAIN_LIGHT=screen`. A light with maps lights the wisp only where
    /// its maps say it reaches it (`fog_beams::BeamMaps::lit`).
    pub(crate) fn drop_light(
        &self,
        p: Vec3,
        beams: &crate::fog_beams::BeamMaps,
    ) -> Option<Vec3> {
        let tuning = self.tuning.as_ref()?;
        if crate::air_light::rain_light() != crate::air_light::RainLight::Grid {
            return None;
        }
        let core2 = tuning.drop_core * tuning.drop_core;
        let mut sum = Vec3::ZERO;
        for (k, light) in self.lights.iter().enumerate() {
            let rel = p - light.pos_radius.truncate();
            let way = light.way.truncate();
            let along = rel.dot(way).clamp(-light.way.w, light.way.w);
            let d = rel - way * along;
            let d2 = d.length_squared();
            let r2 = light.pos_radius.w * light.pos_radius.w;
            if d2 >= r2 {
                continue;
            }
            let edge2 = d2 / r2;
            let window = (1.0 - edge2 * edge2).clamp(0.0, 1.0);
            let mut cone = 1.0;
            if light.aim.w > 0.0 {
                let out_cos = light.aim.truncate().dot(d / d2.max(1e-6).sqrt());
                let t = ((out_cos - (light.aim.w - 0.2)) / 0.28).clamp(0.0, 1.0);
                cone = t * t * (3.0 - 2.0 * t);
            }
            let core = light.colour_core.w;
            // A light with a wider core, such as a floodlight's beam, keeps
            // it, as in `fog_grid.wesl`'s `drop_light`.
            let mut lit =
                light.colour_core.truncate() * (window * window * cone * core * core / (core2.max(core * core) + d2));
            if k < self.beam_lights && lit.max_element() > 0.0 {
                lit *= beams.lit(k, p, along, light.way.w);
            }
            sum += lit;
        }
        Some(sum * tuning.steam_light)
    }
}

pub struct FogGridPlugin;

impl Plugin for FogGridPlugin {
    fn build(&self, app: &mut App) {
        load_internal_asset!(app, SHADER, "fog_grid.wesl", crate::shader_checks::wesl);
        load_internal_asset!(
            app,
            AIR_LIGHT_SHADER,
            "air_light.wesl",
            crate::shader_checks::wesl
        );
        crate::air_light::init(app, UVec3::new(GRID_X, GRID_Y, GRID_Z));
        app.add_plugins(crate::fog_beams::FogBeamsPlugin)
            .init_resource::<FogGridArea>()
            .init_resource::<FogGridFrame>()
            .add_plugins(ExtractResourcePlugin::<FogGridFrame>::default())
            .add_systems(Last, gather.after(crate::prepasses::DeclarePrepassNeeds));
        let Some(render_app) = app.get_sub_app_mut(RenderApp) else {
            return;
        };
        render_app
            .add_systems(RenderStartup, init)
            .add_systems(Render, prepare.in_set(RenderSystems::PrepareResources))
            .add_systems(
                Core3d,
                pass.after(VolumetricsPass)
                    .after(Core3dSystems::MainPass)
                    .before(Core3dSystems::EarlyPostProcess),
            );
    }
}

#[allow(clippy::too_many_arguments)]
fn gather(
    lighting: Option<Res<LightingMode>>,
    visual: Option<Res<crate::visual_settings::VisualSettings>>,
    area: Res<FogGridArea>,
    fitted: Res<FittedVolumeLights>,
    blades: Option<Res<BladeLights>>,
    air: Option<Res<crate::weather_air::AirNow>>,
    time: Res<Time>,
    cameras: Query<(&GlobalTransform, Has<VolumetricsEnabled>), SceneCamera>,
    beam_maps: Res<crate::fog_beams::BeamMaps>,
    rays: Option<Res<crate::ray_structures::RayQueries>>,
    mut scored: Local<Vec<(f32, FogLight)>>,
    mut logged: Local<Option<(u32, usize)>>,
    mut frame: ResMut<FogGridFrame>,
    mut beams: ResMut<crate::fog_beams::FogBeamFrame>,
) {
    let visual = crate::visual_settings::active(visual.as_deref());
    let air = air.and_then(|air| air.air.clone());
    let tuning = area.tuning().map(|mut tuning| {
        if let Some(air) = &air {
            tuning.density = air.density;
        }
        tuning
    });
    let cam = cameras.iter().find(|(_, has)| *has).map(|(xf, _)| xf);
    let (Some(tuning), Some(cam), true) = (
        tuning,
        cam,
        lighting.is_some_and(|mode| mode.enhanced())
            && visual.volumetrics_quality != crate::visual_settings::VolumetricsQuality::Off
            && visual.volumetrics_strength > 0.0,
    ) else {
        if frame.tuning.is_some() || !frame.lights.is_empty() {
            *frame = FogGridFrame::default();
        }
        return;
    };
    let cam_pos = cam.translation();
    let cam_fwd = cam.forward().as_vec3();
    let keep_cones = !tuning.replace_cones;
    *beams = crate::fog_beams::frame(
        &beam_maps,
        visual.volumetrics_quality,
        rays.as_deref().is_some_and(|rays| rays.traced),
    );
    let beam_lights = &beam_maps.lights[..beams.lights];
    scored.clear();
    let make = |pos: Vec3, radius: f32, colour: Vec3, aim: Vec4, way: Vec4| {
        let luma = colour.dot(Vec3::new(0.299, 0.587, 0.114));
        let reach = radius * tuning.reach;
        if luma <= 1e-3 || reach <= 0.2 {
            return None;
        }
        let to_light = pos - cam_pos;
        let dist = to_light.length();
        let bound = reach + way.w.max(0.0);
        if dist - bound > tuning.far || to_light.dot(cam_fwd) < -bound {
            return None;
        }
        // An aimed lamp's core is wider, so its beam carries out into the air.
        // It is dimmer by as much, so a line through the middle of its beam
        // gathers as much light as one through a plain lamp's halo.
        let core = if aim.w > 0.0 {
            tuning.core.max(reach * tuning.beam)
        } else {
            tuning.core
        }
        .min(reach * 0.5)
        .max(0.05);
        let (colour, aim) = if aim.w > 0.0 {
            (
                colour * (tuning.core.min(core) / core) * tuning.beam_gain,
                aim.truncate().extend(aim.w.max(tuning.beam_cone)),
            )
        } else {
            (colour, aim)
        };
        let score = luma * reach / (1.0 + (dist - reach).max(0.0) * 0.05);
        Some((
            score,
            FogLight {
                pos_radius: pos.extend(reach),
                colour_core: colour.extend(core),
                aim,
                way,
            },
        ))
    };
    for (i, light) in fitted.0.iter().enumerate() {
        // A lamp with a beam keeps its own glow at the share its mark gives.
        let glow = beam_lights
            .iter()
            .position(|&b| b == i)
            .map_or(1.0, |k| beam_maps.glow[k]);
        if light.air * glow <= 0.0 {
            continue;
        }
        let pos = light.position_radius.truncate();
        if keep_cones
            && area
                .cone_spots
                .iter()
                .any(|spot| spot.distance_squared(pos) < CONE_CLEARANCE * CONE_CLEARANCE)
        {
            continue;
        }
        scored.extend(make(
            pos,
            light.position_radius.w,
            light.colour * light.air * glow,
            light.aim,
            light.way,
        ));
    }
    if let Some(blades) = blades.as_ref() {
        for light in &blades.0 {
            let mult = light.color_multiplier.w.max(0.0);
            let colour = Vec3::new(
                light.color_multiplier.x.max(0.0).powf(2.2),
                light.color_multiplier.y.max(0.0).powf(2.2),
                light.color_multiplier.z.max(0.0).powf(2.2),
            ) * mult;
            scored.extend(make(
                light.position_radius.truncate(),
                light.position_radius.w,
                colour,
                Vec4::ZERO,
                light.way,
            ));
        }
    }
    scored.sort_by(|a, b| b.0.total_cmp(&a.0));
    scored.truncate(MAX_GRID_LIGHTS - beam_lights.len());
    frame.lights.clear();
    // The lights with shadow maps come first, in the maps' order
    // (`fog_beams.rs`). One out of sight keeps its place, with no light.
    for light in &beam_maps.air[..beam_lights.len()] {
        let made = make(
            light.pos,
            light.reach / tuning.reach,
            light.colour,
            light.aim,
            light.way,
        );
        frame.lights.push(made.map_or_else(FogLight::default, |(_, mut made)| {
            made.aim.w = light.aim.w;
            made
        }));
    }
    frame.lights.extend(scored.iter().map(|(_, light)| *light));
    frame.beam_lights = beam_lights.len();
    frame.low = visual.volumetrics_quality == crate::visual_settings::VolumetricsQuality::Low;
    frame.strength = visual.volumetrics_strength;
    frame.generation = area.generation;
    frame.tuning = Some(tuning);
    frame.air = air;
    frame.time = time.elapsed_secs_wrapped();
    let report = (area.generation, fitted.0.len());
    if *logged != Some(report) {
        *logged = Some(report);
        info!(
            "fog grid: {} of the area's {} fitted lights light the air",
            frame.lights.len(),
            fitted.0.len()
        );
    }
}

#[derive(Resource)]
struct Pipeline {
    inject_layout: BindGroupLayoutDescriptor,
    empty_map: (bevy::render::render_resource::Texture, TextureView),
    integrate_layout: BindGroupLayoutDescriptor,
    composite_layout: BindGroupLayoutDescriptor,
    /// The beams' maps (`fog_beams.rs`), and with the scene's rays.
    beams_layout: BindGroupLayoutDescriptor,
    beams_rays_layout: Option<BindGroupLayoutDescriptor>,
    no_beam_maps: (bevy::render::render_resource::Texture, TextureView),
    fullscreen: FullscreenShader,
    /// At High and at Low (`FOG_LOW`).
    inject: [CachedComputePipelineId; 2],
    /// At Ultra, made once the card is known to trace rays.
    inject_rays: Option<CachedComputePipelineId>,
    integrate: [CachedComputePipelineId; 2],
    composites: HashMap<(TextureFormat, bool, bool), CachedRenderPipelineId>,
    sampler: Sampler,
}

#[derive(Component)]
struct CompositeId(CachedRenderPipelineId);

fn uniform_size() -> std::num::NonZeroU64 {
    std::num::NonZeroU64::new(UNIFORM_BYTES as u64).unwrap()
}

fn beams_uniform_size() -> std::num::NonZeroU64 {
    std::num::NonZeroU64::new(crate::fog_beams::UNIFORM_BYTES as u64).unwrap()
}

fn init(
    mut commands: Commands,
    cache: Res<PipelineCache>,
    fullscreen: Res<FullscreenShader>,
    device: Res<RenderDevice>,
) {
    let inject_layout = BindGroupLayoutDescriptor::new(
        "fog_grid_inject",
        &BindGroupLayoutEntries::sequential(
            ShaderStages::COMPUTE,
            (
                uniform_buffer_sized(false, Some(uniform_size())),
                storage_buffer_read_only_sized(false, None),
                texture_3d(TextureSampleType::Float { filterable: true }),
                sampler(SamplerBindingType::Filtering),
                texture_storage_3d(TextureFormat::Rgba16Float, StorageTextureAccess::WriteOnly),
                bevy::render::render_resource::binding_types::texture_2d(
                    TextureSampleType::Float { filterable: false },
                ),
                bevy::render::render_resource::binding_types::storage_buffer_read_only::<
                    crate::rain::RainMapParams,
                >(false),
                texture_storage_3d(TextureFormat::Rgba16Float, StorageTextureAccess::WriteOnly),
            ),
        ),
    );
    let integrate_layout = BindGroupLayoutDescriptor::new(
        "fog_grid_integrate",
        &BindGroupLayoutEntries::sequential(
            ShaderStages::COMPUTE,
            (
                uniform_buffer_sized(false, Some(uniform_size())),
                texture_3d(TextureSampleType::Float { filterable: true }),
                texture_storage_3d(TextureFormat::Rgba16Float, StorageTextureAccess::WriteOnly),
            ),
        ),
    );
    let composite_layout = BindGroupLayoutDescriptor::new(
        "fog_grid_composite",
        &BindGroupLayoutEntries::sequential(
            ShaderStages::FRAGMENT,
            (
                uniform_buffer_sized(false, Some(uniform_size())),
                texture_3d(TextureSampleType::Float { filterable: true }),
                sampler(SamplerBindingType::Filtering),
                texture_depth_2d(),
            ),
        ),
    );
    let beams_layout = BindGroupLayoutDescriptor::new(
        "fog_grid_beams",
        &BindGroupLayoutEntries::sequential(
            ShaderStages::COMPUTE,
            (
                uniform_buffer_sized(false, Some(beams_uniform_size())),
                texture_2d_array(TextureSampleType::Float { filterable: false }),
            ),
        ),
    );
    let low_def = |low: bool, def: &'static str| {
        let mut defs: Vec<bevy::shader::ShaderDefVal> = vec![def.into()];
        if low {
            defs.push("FOG_LOW".into());
        }
        defs
    };
    let inject = [false, true].map(|low| {
        cache.queue_compute_pipeline(ComputePipelineDescriptor {
            label: Some("fog_grid_inject".into()),
            layout: vec![inject_layout.clone(), beams_layout.clone()],
            shader: SHADER,
            shader_defs: low_def(low, "FOG_INJECT"),
            entry_point: Some("inject".into()),
            ..default()
        })
    });
    let integrate = [false, true].map(|low| {
        cache.queue_compute_pipeline(ComputePipelineDescriptor {
            label: Some("fog_grid_integrate".into()),
            layout: vec![integrate_layout.clone()],
            shader: SHADER,
            shader_defs: low_def(low, "FOG_INTEGRATE"),
            entry_point: Some("integrate".into()),
            ..default()
        })
    });
    let no_beam_maps = device.create_texture(&TextureDescriptor {
        label: Some("fog_grid_no_beam_maps"),
        size: Extent3d {
            width: 1,
            height: 1,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: TextureDimension::D2,
        format: TextureFormat::R32Float,
        usage: TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    let no_beam_view = no_beam_maps.create_view(&TextureViewDescriptor {
        dimension: Some(bevy::render::render_resource::TextureViewDimension::D2Array),
        ..default()
    });
    let sampler = device.create_sampler(&SamplerDescriptor {
        label: Some("fog_grid"),
        mag_filter: FilterMode::Linear,
        min_filter: FilterMode::Linear,
        ..default()
    });
    let empty_map = device.create_texture(&TextureDescriptor {
        label: Some("fog_grid_no_rain_map"),
        size: Extent3d {
            width: 1,
            height: 1,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: TextureDimension::D2,
        format: TextureFormat::R32Float,
        usage: TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    let empty_view = empty_map.create_view(&TextureViewDescriptor::default());
    commands.insert_resource(Pipeline {
        empty_map: (empty_map, empty_view),
        inject_layout,
        integrate_layout,
        composite_layout,
        beams_layout,
        beams_rays_layout: None,
        no_beam_maps: (no_beam_maps, no_beam_view),
        fullscreen: fullscreen.clone(),
        inject,
        inject_rays: None,
        integrate,
        composites: HashMap::new(),
        sampler,
    });
}

fn prepare(
    mut commands: Commands,
    cache: Res<PipelineCache>,
    frame: Res<FogGridFrame>,
    mut pipeline: ResMut<Pipeline>,
    views: Query<(Entity, &ExtractedView), With<VolumetricsEnabled>>,
    queue: Res<RenderQueue>,
    shader_buffers: Res<
        bevy::render::render_asset::RenderAssets<bevy::render::storage::GpuShaderBuffer>,
    >,
    mut air_ready: Local<bool>,
) {
    if !frame.active() {
        // The rain takes its light from the frame again.
        if std::mem::take(&mut *air_ready)
            && let Some(params) = shader_buffers.get(&crate::air_light::AIR_LIGHT_PARAMS)
        {
            let bytes = crate::air_light::params_bytes(Mat4::IDENTITY, Vec4::ZERO, Vec4::ZERO);
            queue.write_buffer(&params.buffer, 0, &bytes);
        }
        return;
    }
    *air_ready = true;
    let pipeline = &mut *pipeline;
    let debug = debug_mode() != 0;
    let low = frame.low;
    if pipeline.inject_rays.is_none()
        && crate::ray_structures::available()
        && crate::rolloff::enhanced_in_shaders()
    {
        let layout = BindGroupLayoutDescriptor::new(
            "fog_grid_beams_rays",
            &BindGroupLayoutEntries::sequential(
                ShaderStages::COMPUTE,
                (
                    uniform_buffer_sized(false, Some(beams_uniform_size())),
                    texture_2d_array(TextureSampleType::Float { filterable: false }),
                    acceleration_structure(),
                ),
            ),
        );
        pipeline.inject_rays = Some(cache.queue_compute_pipeline(ComputePipelineDescriptor {
            label: Some("fog_grid_inject_rays".into()),
            layout: vec![pipeline.inject_layout.clone(), layout.clone()],
            shader: SHADER,
            shader_defs: vec!["FOG_INJECT".into(), "FOG_RAYS".into()],
            entry_point: Some("inject".into()),
            ..default()
        }));
        pipeline.beams_rays_layout = Some(layout);
    }
    for (entity, view) in &views {
        let format = view.target_format;
        let id = *pipeline
            .composites
            .entry((format, debug, low))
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
                    label: Some("fog_grid_composite".into()),
                    layout: vec![pipeline.composite_layout.clone()],
                    vertex: pipeline.fullscreen.to_vertex_state(),
                    fragment: Some(FragmentState {
                        shader: SHADER,
                        shader_defs: if low {
                            vec!["FOG_COMPOSITE".into(), "FOG_LOW".into()]
                        } else {
                            vec!["FOG_COMPOSITE".into()]
                        },
                        entry_point: Some("composite".into()),
                        targets: vec![Some(ColorTargetState {
                            format,
                            blend,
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

struct GridTexture {
    view: TextureView,
}

fn grid_texture(device: &RenderDevice, label: &'static str, dims: UVec3) -> GridTexture {
    let texture = device.create_texture(&TextureDescriptor {
        label: Some(label),
        size: Extent3d {
            width: dims.x,
            height: dims.y,
            depth_or_array_layers: dims.z,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: TextureDimension::D3,
        format: TextureFormat::Rgba16Float,
        usage: TextureUsages::STORAGE_BINDING | TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    GridTexture {
        view: texture.create_view(&TextureViewDescriptor::default()),
    }
}

struct ViewGrid {
    uniform: Buffer,
    beams: Buffer,
    dims: UVec3,
    lights: Buffer,
    injected: [GridTexture; 2],
    integrated: GridTexture,
    parity: usize,
    previous: Option<(Mat4, Vec4)>,
    generation: u32,
}

/// Packs the uniform `fog_grid.wesl` reads (`FogGrid`).
#[allow(clippy::too_many_arguments)]
fn pack_uniform(
    world_from_view: Mat4,
    clip_from_view: Mat4,
    previous: Option<(Mat4, Vec4)>,
    tuning: &FogGridLook,
    air: Option<&crate::weather_air::Air>,
    time: f32,
    strength: f32,
    light_count: u32,
    frame: u32,
    bounds: UVec4,
) -> Vec<u8> {
    let mut floats: Vec<f32> = Vec::with_capacity(UNIFORM_BYTES / 4);
    let view_from_world = world_from_view.inverse();
    let proj = Vec4::new(
        clip_from_view.x_axis.x,
        clip_from_view.y_axis.y,
        clip_from_view.z_axis.x,
        clip_from_view.z_axis.y,
    );
    let (prev_view_from_world, prev_proj) = previous.unwrap_or((view_from_world, proj));
    floats.extend_from_slice(&world_from_view.to_cols_array());
    floats.extend_from_slice(&view_from_world.to_cols_array());
    floats.extend_from_slice(&prev_view_from_world.to_cols_array());
    floats.extend_from_slice(&proj.to_array());
    floats.extend_from_slice(&prev_proj.to_array());
    floats.extend_from_slice(&[
        clip_from_view.w_axis.z,
        clip_from_view.z_axis.z,
        clip_from_view.w_axis.w,
        tuning.drop_core,
    ]);
    let cam = world_from_view.w_axis.truncate();
    floats.extend_from_slice(&[cam.x, cam.y, cam.z, f32::from(u8::from(previous.is_some()))]);
    let far = tuning.far.max(NEAR * 4.0);
    // An R2 sequence spreads each cell's sample over its depth and width.
    let golden = 0.618_034_f32;
    let jitter_z = (frame as f32 * golden).fract();
    let jitter_x = (frame as f32 * 0.754_877_7).fract() - 0.5;
    let jitter_y = (frame as f32 * 0.569_840_3).fract() - 0.5;
    floats.extend_from_slice(&[NEAR, far, (far / NEAR).ln(), jitter_z]);
    let scatter = tuning.density * tuning.gain * strength;
    floats.extend_from_slice(&[tuning.density, scatter, tuning.anisotropy, tuning.history]);
    floats.extend_from_slice(&[tuning.core, jitter_x, jitter_y, tuning.gain * strength]);
    let mut bytes: Vec<u8> = floats.iter().flat_map(|f| f.to_le_bytes()).collect();
    for word in bounds.to_array() {
        bytes.extend_from_slice(&word.to_le_bytes());
    }
    let pockets = air.map_or(&[][..], |air| &air.pockets[..]);
    for word in [light_count, frame, debug_mode(), pockets.len() as u32] {
        bytes.extend_from_slice(&word.to_le_bytes());
    }
    // The air (`fog_grid.wesl`'s `air_*`): its colour, its glow and wisps,
    // the sun's way and light, its thinning with height and the time, the
    // wind, and its pockets.
    let mut air_floats: Vec<f32> = Vec::with_capacity(6 * 4 + pockets.len() * 8);
    match air {
        Some(air) => {
            let inv_scale = if air.height_scale > 0.0 {
                1.0 / air.height_scale
            } else {
                0.0
            };
            air_floats.extend_from_slice(&air.colour.extend(1.0).to_array());
            air_floats.extend_from_slice(&air.ambient.extend(air.wisps).to_array());
            air_floats.extend_from_slice(&air.sun_way.extend(0.0).to_array());
            air_floats.extend_from_slice(&air.sun.extend(0.0).to_array());
            air_floats.extend_from_slice(&[air.height_floor, inv_scale, time, 0.0]);
            air_floats.extend_from_slice(&air.wind.extend(0.0).to_array());
        }
        None => {
            air_floats.extend_from_slice(&[1.0, 1.0, 1.0, 1.0]);
            air_floats.extend_from_slice(&[0.0; 4 * 5]);
        }
    }
    for pocket in pockets {
        air_floats.extend_from_slice(&pocket.at.extend(pocket.radius).to_array());
        air_floats.extend_from_slice(&[pocket.height, pocket.density, 0.0, 0.0]);
    }
    for f in air_floats {
        bytes.extend_from_slice(&f.to_le_bytes());
    }
    debug_assert!(bytes.len() <= UNIFORM_BYTES);
    bytes.resize(UNIFORM_BYTES, 0);
    bytes
}

type FogGridView = (
    &'static ExtractedView,
    &'static ExtractedCamera,
    &'static ViewTarget,
    &'static ViewPrepassTextures,
    Option<&'static MainPassResolutionOverride>,
    &'static CompositeId,
);

#[allow(clippy::too_many_arguments)]
fn pass(
    view: ViewQuery<FogGridView, With<VolumetricsEnabled>>,
    pipeline: Option<Res<Pipeline>>,
    frame_data: Res<FogGridFrame>,
    frame: Res<FrameCount>,
    compiled: Res<crate::warmup::Compiled>,
    cache: Res<PipelineCache>,
    device: Res<RenderDevice>,
    queue: Res<RenderQueue>,
    pass_times: Option<Res<crate::pass_times::PassTimes>>,
    beam_frame: Res<crate::fog_beams::FogBeamFrame>,
    queries: Option<Res<crate::ray_structures::RayQueries>>,
    structures: Option<Res<crate::ray_structures::RayStructures>>,
    images: Res<bevy::render::render_asset::RenderAssets<bevy::render::texture::GpuImage>>,
    shader_buffers: Res<
        bevy::render::render_asset::RenderAssets<bevy::render::storage::GpuShaderBuffer>,
    >,
    mut grids: Local<HashMap<RetainedViewEntity, ViewGrid>>,
    mut ctx: RenderContext,
) {
    let (extracted, camera, target, prepass, resolution, composite_id) = view.into_inner();
    let Some(tuning) = frame_data.tuning.as_ref() else {
        return;
    };
    if crate::material::overdraw_debug() != 0 {
        return;
    }
    let Some(pipeline) = pipeline else { return };
    let low = usize::from(frame_data.low);
    let dims = grid_dims(frame_data.low);
    // Rays at Ultra, while the scene's structures are traced (`fog_beams.rs`).
    let traced = beam_frame.rays
        && !frame_data.low
        && queries.as_deref().is_some_and(|q| q.traced && !q.held);
    let rays = match (
        traced,
        structures.as_deref(),
        pipeline.beams_rays_layout.as_ref(),
        pipeline.inject_rays.and_then(|id| compiled.compute(&cache, id)),
    ) {
        (true, Some(structures), Some(layout), Some(inject)) => Some((structures, layout, inject)),
        _ => None,
    };
    let inject = match &rays {
        Some((_, _, inject)) => Some(*inject),
        None => compiled.compute(&cache, pipeline.inject[low]),
    };
    let integrate = compiled.compute(&cache, pipeline.integrate[low]);
    let composite = compiled.render(&cache, composite_id.0);
    let (Some(inject), Some(integrate), Some(composite), Some(depth)) =
        (inject, integrate, composite, &prepass.depth)
    else {
        return;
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

    let grid = grids
        .entry(extracted.retained_view_entity)
        .or_insert_with(|| ViewGrid {
            uniform: device.create_buffer(&BufferDescriptor {
                label: Some("fog_grid_uniform"),
                size: UNIFORM_BYTES as u64,
                usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            beams: device.create_buffer(&BufferDescriptor {
                label: Some("fog_grid_beams"),
                size: crate::fog_beams::UNIFORM_BYTES as u64,
                usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            dims,
            lights: device.create_buffer(&BufferDescriptor {
                label: Some("fog_grid_lights"),
                size: (MAX_GRID_LIGHTS * LIGHT_BYTES) as u64,
                usage: BufferUsages::STORAGE | BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            injected: [
                grid_texture(&device, "fog_grid_injected_a", dims),
                grid_texture(&device, "fog_grid_injected_b", dims),
            ],
            integrated: grid_texture(&device, "fog_grid_integrated", dims),
            parity: 0,
            previous: None,
            generation: frame_data.generation,
        });
    if grid.generation != frame_data.generation {
        grid.generation = frame_data.generation;
        grid.previous = None;
    }
    if grid.dims != dims {
        grid.dims = dims;
        grid.injected = [
            grid_texture(&device, "fog_grid_injected_a", dims),
            grid_texture(&device, "fog_grid_injected_b", dims),
        ];
        grid.integrated = grid_texture(&device, "fog_grid_integrated", dims);
        grid.previous = None;
    }
    if beam_frame.uniform.len() == crate::fog_beams::UNIFORM_BYTES {
        queue.write_buffer(&grid.beams, 0, &beam_frame.uniform);
    }

    let lights = &frame_data.lights[..frame_data.lights.len().min(MAX_GRID_LIGHTS)];
    if !lights.is_empty() {
        let mut bytes = Vec::with_capacity(lights.len() * LIGHT_BYTES);
        for light in lights {
            for v in [light.pos_radius, light.colour_core, light.aim, light.way] {
                for f in v.to_array() {
                    bytes.extend_from_slice(&f.to_le_bytes());
                }
            }
        }
        queue.write_buffer(&grid.lights, 0, &bytes);
    }
    // The rain is drawn before this pass, so it reads the grid the last
    // frame left, made from the last frame's camera.
    if let Some(params) = shader_buffers.get(&crate::air_light::AIR_LIGHT_PARAMS) {
        let far = tuning.far.max(NEAR * 4.0);
        let (view_from_world, proj, ready) = match grid.previous {
            Some((view_from_world, proj)) => (view_from_world, proj, 1.0),
            None => (Mat4::IDENTITY, Vec4::ZERO, 0.0),
        };
        let bytes = crate::air_light::params_bytes(
            view_from_world,
            proj,
            Vec4::new(NEAR, far, (far / NEAR).ln(), ready),
        );
        queue.write_buffer(&params.buffer, 0, &bytes);
    }
    let world_from_view = extracted.world_from_view.to_matrix();
    let clip_from_view = extracted.clip_from_view;
    let uniform = pack_uniform(
        world_from_view,
        clip_from_view,
        grid.previous,
        tuning,
        frame_data.air.as_ref(),
        frame_data.time,
        frame_data.strength,
        lights.len() as u32,
        frame.0,
        bounds,
    );
    queue.write_buffer(&grid.uniform, 0, &uniform);
    grid.previous = Some((
        world_from_view.inverse(),
        Vec4::new(
            clip_from_view.x_axis.x,
            clip_from_view.y_axis.y,
            clip_from_view.z_axis.x,
            clip_from_view.z_axis.y,
        ),
    ));

    let current = grid.parity;
    let history = 1 - current;
    grid.parity = history;

    let Some(rain_params) = shader_buffers.get(&crate::rain::RAIN_MAP_PARAMS) else {
        return;
    };
    let Some(air_light) = images.get(&crate::air_light::AIR_LIGHT) else {
        return;
    };
    let rain_map = images
        .get(&crate::rain::RAIN_MAP)
        .filter(|image| image.texture_descriptor.format == TextureFormat::R32Float)
        .map_or(&pipeline.empty_map.1, |image| &image.texture_view);
    let inject_bg = device.create_bind_group(
        "fog_grid_inject",
        &cache.get_bind_group_layout(&pipeline.inject_layout),
        &BindGroupEntries::sequential((
            grid.uniform.as_entire_binding(),
            grid.lights.as_entire_binding(),
            &grid.injected[history].view,
            &pipeline.sampler,
            &grid.injected[current].view,
            rain_map,
            rain_params.buffer.as_entire_binding(),
            &air_light.texture_view,
        )),
    );
    let integrate_bg = device.create_bind_group(
        "fog_grid_integrate",
        &cache.get_bind_group_layout(&pipeline.integrate_layout),
        &BindGroupEntries::sequential((
            grid.uniform.as_entire_binding(),
            &grid.injected[current].view,
            &grid.integrated.view,
        )),
    );
    let beam_maps = images
        .get(&crate::fog_beams::BEAM_MAPS)
        .filter(|image| image.texture_descriptor.format == TextureFormat::R32Float)
        .map_or(&pipeline.no_beam_maps.1, |image| &image.texture_view);
    let beams_bg = match &rays {
        Some((structures, layout, _)) => device.create_bind_group(
            "fog_grid_beams_rays",
            &cache.get_bind_group_layout(layout),
            &BindGroupEntries::sequential((
                grid.beams.as_entire_binding(),
                beam_maps,
                structures.tlas().as_binding(),
            )),
        ),
        None => device.create_bind_group(
            "fog_grid_beams",
            &cache.get_bind_group_layout(&pipeline.beams_layout),
            &BindGroupEntries::sequential((grid.beams.as_entire_binding(), beam_maps)),
        ),
    };
    let composite_bg = device.create_bind_group(
        "fog_grid_composite",
        &cache.get_bind_group_layout(&pipeline.composite_layout),
        &BindGroupEntries::sequential((
            grid.uniform.as_entire_binding(),
            &grid.integrated.view,
            &pipeline.sampler,
            &depth.texture.default_view,
        )),
    );

    let diagnostics = ctx.diagnostic_recorder();
    let diagnostics = diagnostics.as_deref();
    let time_span = diagnostics.time_span(ctx.command_encoder(), "fog_grid");
    let pairs = pass_times
        .as_deref()
        .and_then(|times| times.pairs("fog_grid", 3));
    if let (Some(times), Some(pairs)) = (&pass_times, &pairs) {
        times.tie(ctx.command_encoder(), target.main_texture_view(), pairs);
    }
    let compute_times = |pair: u32| {
        pairs
            .as_ref()
            .map(|pairs| wgpu::ComputePassTimestampWrites {
                query_set: &pairs.set,
                beginning_of_pass_write_index: Some(pairs.first + pair * 2),
                end_of_pass_write_index: Some(pairs.first + pair * 2 + 1),
            })
    };
    {
        let mut cpass = ctx
            .command_encoder()
            .begin_compute_pass(&ComputePassDescriptor {
                label: Some("fog_grid_inject"),
                timestamp_writes: compute_times(0),
            });
        cpass.set_pipeline(inject);
        cpass.set_bind_group(0, &inject_bg, &[]);
        cpass.set_bind_group(1, &beams_bg, &[]);
        cpass.dispatch_workgroups(dims.x / BLOCK.x, dims.y / BLOCK.y, dims.z / BLOCK.z);
    }
    {
        let mut cpass = ctx
            .command_encoder()
            .begin_compute_pass(&ComputePassDescriptor {
                label: Some("fog_grid_integrate"),
                timestamp_writes: compute_times(1),
            });
        cpass.set_pipeline(integrate);
        cpass.set_bind_group(0, &integrate_bg, &[]);
        cpass.dispatch_workgroups(dims.x.div_ceil(8), dims.y.div_ceil(8), 1);
    }
    {
        let mut rpass = ctx
            .command_encoder()
            .begin_render_pass(&RenderPassDescriptor {
                label: Some("fog_grid_composite"),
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
                timestamp_writes: pairs.as_ref().map(|pairs| pairs.render(2)),
                occlusion_query_set: None,
                multiview_mask: None,
            });
        rpass.set_pipeline(composite);
        rpass.set_bind_group(0, &composite_bg, &[]);
        rpass.draw(0..3, 0..1);
    }
    time_span.end(ctx.command_encoder());
}
