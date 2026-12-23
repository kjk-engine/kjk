//! The fog grid (`fog_grid.wesl`): the light that the area's lamps put in the
//! air, held in a grid of cells over the view.
//!
//! The view is cut into `GRID_X` by `GRID_Y` columns, and each column into
//! `GRID_Z` slices that grow longer with distance, up to `far` metres. Every
//! frame four steps run:
//!
//! 0. `depth_bounds` reduces the scene depth buffer to the farthest slice in
//!    each column so occluded blocks and slices are skipped.
//! 1. `inject` finds, for each active block of 8 by 3 by 4 cells, the
//!    frustum-culled lamps whose reach touches it, then gives each cell the
//!    light those lamps scatter toward the camera. It blends the result with
//!    the previous frame's grid, moved to where the camera is now, so the grid
//!    stays smooth.
//! 2. `integrate` sums the active cells along each column, front to back, and
//!    dims what lies far behind by the fog's own density.
//! 3. `composite` adds, to each pixel, the sum up to the pixel's depth (and
//!    merges `sky_haze`'s composite when both passes are active).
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
//! which keeps drawing the sun's shafts. It runs in an area whose look file
//! has a `[fog_grid]` table. `KJK_FOG_GRID=off` keeps the old pass in every
//! area, for a benchmark that measures what the grid costs.

use std::collections::HashMap;
use std::sync::{Arc, OnceLock};

use bevy::camera::{MainPassResolutionOverride, Viewport};
use bevy::core_pipeline::prepass::ViewPrepassTextures;
use bevy::core_pipeline::{Core3d, Core3dSystems, FullscreenShader};
use bevy::diagnostic::FrameCount;
use bevy::prelude::*;
use bevy::render::camera::ExtractedCamera;
use bevy::render::diagnostic::RecordDiagnostics;
use bevy::render::extract_resource::{ExtractResource, ExtractResourcePlugin};
use bevy::render::render_resource::binding_types::{
    acceleration_structure, sampler, storage_buffer_read_only_sized, texture_2d, texture_2d_array,
    texture_3d, texture_depth_2d, texture_storage_2d, texture_storage_3d, uniform_buffer_sized,
};
use bevy::render::render_resource::{
    BindGroup, BindGroupEntries, BindGroupLayoutDescriptor, BindGroupLayoutEntries, BlendComponent,
    BlendFactor, BlendOperation, BlendState, Buffer, BufferDescriptor, BufferId, BufferUsages,
    CachedComputePipelineId, CachedRenderPipelineId, ColorTargetState, ColorWrites,
    ComputePassDescriptor, ComputePipelineDescriptor, Extent3d, FilterMode, FragmentState, LoadOp,
    Operations, PipelineCache, RenderPassColorAttachment, RenderPassDescriptor,
    RenderPipelineDescriptor, Sampler, SamplerBindingType, SamplerDescriptor, ShaderStages,
    StorageTextureAccess, StoreOp, TextureDescriptor, TextureDimension, TextureFormat,
    TextureSampleType, TextureUsages, TextureView, TextureViewDescriptor, TextureViewId,
};
use bevy::render::renderer::{RenderContext, RenderDevice, RenderQueue, ViewQuery};
use bevy::render::view::{ExtractedView, RetainedViewEntity, ViewTarget};
use bevy::render::{Render, RenderApp, RenderSystems};

use crate::volumetrics::FittedVolumeLights;
use kjk_game::lifecycle_view::SceneCamera;
use kjk_game::passes::VolumetricsEnabled;
use kjk_game::passes::VolumetricsPass;
use kjk_game::rolloff::LightingMode;
use kjk_game::scene::BladeLights;

const SHADER: Handle<Shader> = crate::shaders::FOG_GRID.handle();

/// System set grouping `fog_grid::pass` between `sky_haze::pass` and `VolumetricsPass`.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct FogGridPass;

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
/// 8 * 3 * 4 = 96 threads = 3 full SIMD-32 groups on Apple GPUs, dividing both grids.
const BLOCK: UVec3 = UVec3::new(8, 3, 4);
/// The most lights the grid takes in one frame. The ones that matter least
/// to the camera are left out first.
const MAX_GRID_LIGHTS: usize = 4096;
const LIGHT_BYTES: usize = 64;
const CULL_BYTES: usize = 16;
/// The uniform: 336 bytes of the grid's own, then the air's six vectors
/// and its pockets, two vectors each.
const UNIFORM_BYTES: usize = 336 + 6 * 16 + crate::weather_air::MAX_POCKETS * 32;
/// Where the grid starts, in metres from the camera.
const NEAR: f32 = 0.5;
/// A lamp within this many metres of a hand-placed cone in the look file is
/// left out of the grid while the cones are kept, so its light is not added twice.
const CONE_CLEARANCE: f32 = 1.5;
/// Cell size in metres for the CPU 2D spatial grid used by `drop_light` on steam puffs.
const DROP_CELL_M: f32 = 8.0;

use kjk_game::look_file::FogGridLook;

/// Whether `KJK_FOG_GRID=off` turns the grid off in every area, for a
/// benchmark that measures what it costs. The perf server can change it
/// while kjk runs (`live_env`).
pub(crate) fn switched_off() -> bool {
    static OFF: kjk_game::live_env::Cached<bool> = kjk_game::live_env::Cached::new();
    OFF.get(|| {
        matches!(
            kjk_game::live_env::var("KJK_FOG_GRID")
                .map(|value| value.trim().to_ascii_lowercase())
                .as_deref(),
            Some("off" | "0" | "false")
        )
    })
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

/// The area's fog grid tuning, set when an area loads
/// (`atmosphere::spawn_atmosphere`).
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
        if switched_off() {
            return None;
        }
        self.look.clone()
    }
}

#[derive(Clone, Copy, Default)]
struct FogLight {
    pos_radius: Vec4,
    colour_core: Vec4,
    aim: Vec4,
    way: Vec4,
}

/// Static 2D XZ spatial index of area fog lights so `drop_light` (called per
/// steam puff every frame) only tests nearby lamps instead of scanning all 700+.
struct DropLightGrid {
    lights: Vec<FogLight>,
    beam_lights: usize,
    cells: HashMap<(i32, i32), Vec<u32>>,
}

impl DropLightGrid {
    fn build(beam_lights: &[FogLight], static_lights: &[FogLight]) -> Self {
        let mut lights = Vec::with_capacity(beam_lights.len() + static_lights.len());
        lights.extend_from_slice(beam_lights);
        lights.extend_from_slice(static_lights);
        let mut cells: HashMap<(i32, i32), Vec<u32>> = HashMap::new();
        for (idx, light) in lights.iter().enumerate() {
            let reach = light.pos_radius.w;
            if reach <= 0.0 {
                continue;
            }
            let bound = reach + light.way.w.max(0.0);
            let pos = light.pos_radius.truncate();
            let x0 = ((pos.x - bound) / DROP_CELL_M).floor() as i32;
            let x1 = ((pos.x + bound) / DROP_CELL_M).floor() as i32;
            let z0 = ((pos.z - bound) / DROP_CELL_M).floor() as i32;
            let z1 = ((pos.z + bound) / DROP_CELL_M).floor() as i32;
            for cz in z0..=z1 {
                for cx in x0..=x1 {
                    cells.entry((cx, cz)).or_default().push(idx as u32);
                }
            }
        }
        Self {
            lights,
            beam_lights: beam_lights.len(),
            cells,
        }
    }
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
    /// Dynamic non-static lights (e.g. saber blades) checked alongside `drop_grid`.
    dynamic_lights: Vec<FogLight>,
    /// Shared static spatial grid for fast CPU `drop_light` queries.
    drop_grid: Option<Arc<DropLightGrid>>,
    /// Volumetrics at Low: a coarser grid (`LOW_GRID`).
    low: bool,
    /// How many of the first lights have maps (`fog_beams.rs`).
    beam_lights: usize,
}

fn eval_drop_light(
    light: &FogLight,
    p: Vec3,
    core2: f32,
    plain_core: f32,
    beam: Option<(usize, &crate::fog_beams::BeamMaps)>,
) -> Vec3 {
    let rel = p - light.pos_radius.truncate();
    let (d, along) = if light.way.w > 0.0 {
        let way = light.way.truncate();
        let along = rel.dot(way).clamp(-light.way.w, light.way.w);
        (rel - way * along, along)
    } else {
        (rel, 0.0)
    };
    let d2 = d.length_squared();
    let r2 = light.pos_radius.w * light.pos_radius.w;
    if d2 >= r2 {
        return Vec3::ZERO;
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
    // The lamp's own strength, as in `fog_grid.wesl`'s `drop_light`.
    let strength = core * core.min(plain_core);
    let mut lit = light.colour_core.truncate() * (window * window * cone * strength / (core2 + d2));
    if let Some((k, beams)) = beam
        && lit.max_element() > 0.0
    {
        lit *= beams.lit(k, p, along, light.way.w);
    }
    lit
}

impl FogGridFrame {
    pub(crate) fn active(&self) -> bool {
        self.tuning.is_some()
    }

    /// The light the grid's lamps shine on a wisp of steam at `p`, as
    /// `fog_grid.wesl`'s `drop_light` gives it to the rain, times the look
    /// file's `steam_light`. None when the grid does not run. A light with
    /// maps lights the wisp only where
    /// its maps say it reaches it (`fog_beams::BeamMaps::lit`).
    pub(crate) fn drop_light(&self, p: Vec3, beams: &crate::fog_beams::BeamMaps) -> Option<Vec3> {
        let tuning = self.tuning.as_ref()?;
        if tuning.steam_light <= 0.0 {
            return Some(Vec3::ZERO);
        }
        let core2 = tuning.drop_core * tuning.drop_core;
        let mut sum = Vec3::ZERO;
        if let Some(grid) = self.drop_grid.as_ref() {
            let cx = (p.x / DROP_CELL_M).floor() as i32;
            let cz = (p.z / DROP_CELL_M).floor() as i32;
            if let Some(indices) = grid.cells.get(&(cx, cz)) {
                for &idx in indices {
                    let k = idx as usize;
                    let light = &grid.lights[k];
                    let beam = (k < grid.beam_lights).then_some((k, beams));
                    sum += eval_drop_light(light, p, core2, tuning.core, beam);
                }
            }
            for light in &self.dynamic_lights {
                sum += eval_drop_light(light, p, core2, tuning.core, None);
            }
        } else {
            for (k, light) in self.lights.iter().enumerate() {
                let beam = (k < self.beam_lights).then_some((k, beams));
                sum += eval_drop_light(light, p, core2, tuning.core, beam);
            }
        }
        Some(sum * tuning.steam_light)
    }
}

/// The light in the air (`air_light::AIR_LIGHT`), the size of the grid in
/// an area with a grid, and one texel in any other, so an area without a
/// grid keeps none of its 7 MB.
pub(crate) fn size_air_light(area: Res<FogGridArea>, mut images: ResMut<Assets<Image>>) {
    let size = if area.look.is_some() {
        UVec3::new(GRID_X, GRID_Y, GRID_Z)
    } else {
        UVec3::ONE
    };
    let now = images.get(&crate::air_light::AIR_LIGHT).map(|image| {
        let extent = image.texture_descriptor.size;
        UVec3::new(extent.width, extent.height, extent.depth_or_array_layers)
    });
    if now != Some(size) {
        let _ = images.insert(
            &crate::air_light::AIR_LIGHT,
            crate::air_light::empty_grid(size),
        );
    }
}

pub struct FogGridPlugin;

impl Plugin for FogGridPlugin {
    fn build(&self, app: &mut App) {
        crate::shaders::FOG_GRID.load(app);
        crate::shaders::AIR_LIGHT.load(app);
        // One texel until an area with a grid loads (`size_air_light`).
        crate::air_light::init(app, UVec3::ONE);
        app.add_plugins(crate::fog_beams::FogBeamsPlugin)
            .init_resource::<FogGridArea>()
            .init_resource::<FogGridFrame>()
            .add_plugins(ExtractResourcePlugin::<FogGridFrame>::default())
            .add_systems(
                Update,
                size_air_light.run_if(resource_changed::<FogGridArea>),
            )
            .add_systems(
                Last,
                gather
                    .after(kjk_game::prepasses::DeclarePrepassNeeds)
                    .run_if(crate::atmosphere::weather_on),
            );
        let Some(render_app) = app.get_sub_app_mut(RenderApp) else {
            return;
        };
        render_app
            .init_resource::<ViewGrids>()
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
                    .in_set(FogGridPass)
                    .after(Core3dSystems::MainPass)
                    .before(VolumetricsPass)
                    .before(Core3dSystems::EarlyPostProcess),
            );
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct TuningLightKey {
    reach: u32,
    core: u32,
    beam: u32,
    beam_gain: u32,
    beam_cone: u32,
    replace_cones: bool,
}

impl TuningLightKey {
    fn from_look(t: &FogGridLook) -> Self {
        Self {
            reach: t.reach.to_bits(),
            core: t.core.to_bits(),
            beam: t.beam.to_bits(),
            beam_gain: t.beam_gain.to_bits(),
            beam_cone: t.beam_cone.to_bits(),
            replace_cones: t.replace_cones,
        }
    }
}

struct StaticLightEntry {
    luma_reach: f32,
    bound: f32,
    light: FogLight,
}

struct StaticLightCache {
    key: (u32, u64, usize, u64, usize, TuningLightKey),
    beam_entries: Vec<(f32, FogLight)>,
    fitted_entries: Vec<StaticLightEntry>,
    drop_grid: Arc<DropLightGrid>,
}

fn make_static_light(
    tuning: &FogGridLook,
    pos: Vec3,
    radius: f32,
    colour: Vec3,
    aim: Vec4,
    way: Vec4,
) -> Option<(f32, f32, FogLight)> {
    let luma = colour.dot(Vec3::new(0.299, 0.587, 0.114));
    let reach = radius * tuning.reach;
    if luma <= 1e-3 || reach <= 0.2 {
        return None;
    }
    let bound = reach + way.w.max(0.0);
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
    Some((
        luma * reach,
        bound,
        FogLight {
            pos_radius: pos.extend(reach),
            colour_core: colour.extend(core),
            aim,
            way,
        },
    ))
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn gather(
    lighting: Option<Res<LightingMode>>,
    visual: Option<Res<kjk_game::visual_settings::VisualSettings>>,
    area: Res<FogGridArea>,
    fitted: Res<FittedVolumeLights>,
    blades: Option<Res<BladeLights>>,
    air: Option<Res<crate::weather_air::AirNow>>,
    (time, held): (Res<Time>, Res<console::AnimationTime>),
    cameras: Query<(&GlobalTransform, Has<VolumetricsEnabled>), SceneCamera>,
    beam_maps: Res<crate::fog_beams::BeamMaps>,
    (rays, origin): (
        Option<Res<kjk_game::render_options::RayQueries>>,
        Option<Res<kjk_game::scene::RenderOrigin>>,
    ),
    mut scored: Local<Vec<(f32, FogLight)>>,
    mut static_cache: Local<Option<StaticLightCache>>,
    mut beam_cache: Local<
        Option<(
            u64,
            kjk_game::visual_settings::VolumetricsQuality,
            bool,
            bool,
        )>,
    >,
    mut logged: Local<Option<(u32, usize)>>,
    mut frame: ResMut<FogGridFrame>,
    mut beams: ResMut<crate::fog_beams::FogBeamFrame>,
) {
    let visual = kjk_game::visual_settings::active(visual.as_deref());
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
            && visual.volumetrics_quality != kjk_game::visual_settings::VolumetricsQuality::Off
            && visual.volumetrics_strength > 0.0,
    ) else {
        if frame.tuning.is_some() || !frame.lights.is_empty() {
            *frame = FogGridFrame::default();
        }
        return;
    };
    let cam_pos = cam.translation();
    let cam_fwd = cam.forward().as_vec3();
    let traced = rays.as_deref().is_some_and(|rays| rays.traced);
    let beam_key = (
        beam_maps.generation,
        visual.volumetrics_quality,
        traced,
        crate::fog_beams::switched_off(),
    );
    if *beam_cache != Some(beam_key) {
        *beam_cache = Some(beam_key);
        *beams = crate::fog_beams::frame(&beam_maps, visual.volumetrics_quality, traced);
    }
    let beam_lights = &beam_maps.lights[..beams.lights];

    let origin_gen = origin.as_deref().map_or(0, |o| o.generation);
    let cache_key = (
        area.generation,
        origin_gen,
        fitted.0.len(),
        beam_maps.generation,
        beam_lights.len(),
        TuningLightKey::from_look(&tuning),
    );
    if static_cache.as_ref().is_none_or(|c| c.key != cache_key) {
        let keep_cones = !tuning.replace_cones;
        let mut beam_entries = Vec::with_capacity(beam_lights.len());
        let mut beam_drop = Vec::with_capacity(beam_lights.len());
        for light in &beam_maps.air[..beam_lights.len()] {
            if let Some((_, bound, mut made)) = make_static_light(
                &tuning,
                light.pos,
                light.reach / tuning.reach,
                light.colour,
                light.aim,
                light.way,
            ) {
                made.aim.w = light.aim.w;
                beam_entries.push((bound, made));
                beam_drop.push(made);
            } else {
                beam_entries.push((0.0, FogLight::default()));
                beam_drop.push(FogLight::default());
            }
        }
        let mut fitted_entries = Vec::with_capacity(fitted.0.len());
        let mut fitted_drop = Vec::with_capacity(fitted.0.len());
        for (i, light) in fitted.0.iter().enumerate() {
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
            if let Some((luma_reach, bound, made)) = make_static_light(
                &tuning,
                pos,
                light.position_radius.w,
                light.colour * light.air * glow,
                light.aim,
                light.way,
            ) {
                fitted_drop.push(made);
                fitted_entries.push(StaticLightEntry {
                    luma_reach,
                    bound,
                    light: made,
                });
            }
        }
        let drop_grid = Arc::new(DropLightGrid::build(&beam_drop, &fitted_drop));
        *static_cache = Some(StaticLightCache {
            key: cache_key,
            beam_entries,
            fitted_entries,
            drop_grid,
        });
    }
    let cache = static_cache.as_ref().unwrap();
    let max_non_beam = MAX_GRID_LIGHTS - beam_lights.len();
    let far = tuning.far;

    frame.lights.clear();
    // The lights with shadow maps come first, in the maps' order (`fog_beams.rs`).
    // One out of sight keeps its place, with no light.
    for &(bound, light) in &cache.beam_entries {
        if bound <= 0.0 {
            frame.lights.push(FogLight::default());
            continue;
        }
        let to_light = light.pos_radius.truncate() - cam_pos;
        let max_d = far + bound;
        if to_light.length_squared() > max_d * max_d || to_light.dot(cam_fwd) < -bound {
            frame.lights.push(FogLight::default());
        } else {
            frame.lights.push(light);
        }
    }

    frame.dynamic_lights.clear();
    let blade_count = blades.as_ref().map_or(0, |b| b.0.len());
    let need_sort = cache.fitted_entries.len() + blade_count > max_non_beam;
    if !need_sort {
        // Fast path: total area lights fit within MAX_GRID_LIGHTS, no scoring/sorting needed.
        for entry in &cache.fitted_entries {
            let to_light = entry.light.pos_radius.truncate() - cam_pos;
            if to_light.dot(cam_fwd) < -entry.bound {
                continue;
            }
            let max_d = far + entry.bound;
            if to_light.length_squared() > max_d * max_d {
                continue;
            }
            frame.lights.push(entry.light);
        }
        if let Some(blades) = blades.as_ref() {
            for light in &blades.0 {
                let mult = light.color_multiplier.w.max(0.0);
                let colour = Vec3::new(
                    light.color_multiplier.x.max(0.0).powf(2.2),
                    light.color_multiplier.y.max(0.0).powf(2.2),
                    light.color_multiplier.z.max(0.0).powf(2.2),
                ) * mult;
                if let Some((_, bound, made)) = make_static_light(
                    &tuning,
                    light.position_radius.truncate(),
                    light.position_radius.w,
                    colour,
                    Vec4::ZERO,
                    light.way,
                ) {
                    frame.dynamic_lights.push(made);
                    let to_light = made.pos_radius.truncate() - cam_pos;
                    let max_d = far + bound;
                    if to_light.dot(cam_fwd) >= -bound && to_light.length_squared() <= max_d * max_d
                    {
                        frame.lights.push(made);
                    }
                }
            }
        }
    } else {
        scored.clear();
        for entry in &cache.fitted_entries {
            let to_light = entry.light.pos_radius.truncate() - cam_pos;
            if to_light.dot(cam_fwd) < -entry.bound {
                continue;
            }
            let max_d = far + entry.bound;
            let dist_sq = to_light.length_squared();
            if dist_sq > max_d * max_d {
                continue;
            }
            let dist = dist_sq.sqrt();
            let reach = entry.light.pos_radius.w;
            let score = entry.luma_reach / (1.0 + (dist - reach).max(0.0) * 0.05);
            scored.push((score, entry.light));
        }
        if let Some(blades) = blades.as_ref() {
            for light in &blades.0 {
                let mult = light.color_multiplier.w.max(0.0);
                let colour = Vec3::new(
                    light.color_multiplier.x.max(0.0).powf(2.2),
                    light.color_multiplier.y.max(0.0).powf(2.2),
                    light.color_multiplier.z.max(0.0).powf(2.2),
                ) * mult;
                if let Some((luma_reach, bound, made)) = make_static_light(
                    &tuning,
                    light.position_radius.truncate(),
                    light.position_radius.w,
                    colour,
                    Vec4::ZERO,
                    light.way,
                ) {
                    frame.dynamic_lights.push(made);
                    let to_light = made.pos_radius.truncate() - cam_pos;
                    let max_d = far + bound;
                    let dist_sq = to_light.length_squared();
                    if to_light.dot(cam_fwd) >= -bound && dist_sq <= max_d * max_d {
                        let dist = dist_sq.sqrt();
                        let score = luma_reach / (1.0 + (dist - made.pos_radius.w).max(0.0) * 0.05);
                        scored.push((score, made));
                    }
                }
            }
        }
        scored.sort_by(|a, b| b.0.total_cmp(&a.0));
        scored.truncate(max_non_beam);
        frame.lights.extend(scored.iter().map(|(_, light)| *light));
    }
    frame.drop_grid = Some(cache.drop_grid.clone());
    frame.beam_lights = beam_lights.len();
    frame.low = visual.volumetrics_quality == kjk_game::visual_settings::VolumetricsQuality::Low;
    frame.strength = visual.volumetrics_strength;
    frame.generation = area.generation;
    frame.tuning = Some(tuning);
    frame.air = air;
    // The animation clock, which `anim` holds still, wrapped as Bevy wraps
    // its own (`Time::elapsed_secs_wrapped`).
    frame.time = kjk_game::scene::animation_seconds(&time, &held) % 3600.0;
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
pub(crate) struct Pipeline {
    depth_layout: BindGroupLayoutDescriptor,
    inject_layout: BindGroupLayoutDescriptor,
    empty_map: (bevy::render::render_resource::Texture, TextureView),
    integrate_layout: BindGroupLayoutDescriptor,
    composite_layout: BindGroupLayoutDescriptor,
    sky_haze_layout: BindGroupLayoutDescriptor,
    /// The beams' maps (`fog_beams.rs`), and with the scene's rays.
    beams_layout: BindGroupLayoutDescriptor,
    beams_rays_layout: Option<BindGroupLayoutDescriptor>,
    no_beam_maps: (bevy::render::render_resource::Texture, TextureView),
    fullscreen: FullscreenShader,
    /// At High and at Low (`FOG_LOW`).
    depth: [CachedComputePipelineId; 2],
    inject: [CachedComputePipelineId; 2],
    /// At Ultra, made once the card is known to trace rays.
    inject_rays: Option<CachedComputePipelineId>,
    integrate: [CachedComputePipelineId; 2],
    composites: HashMap<(TextureFormat, bool, bool), CachedRenderPipelineId>,
    /// Merged fog + sky haze composite pipelines, keyed by `(format, low)`.
    composites_sky: HashMap<(TextureFormat, bool), CachedRenderPipelineId>,
    sampler: Sampler,
}

/// Whether `fog_grid::pass` is guaranteed to run and merge `sky_haze_composite`
/// into its own fullscreen composite pass for this view.
pub(crate) fn can_merge_sky_haze(
    frame: &FogGridFrame,
    pipeline: Option<&Pipeline>,
    compiled: &kjk_game::pipelines::Compiled,
    cache: &PipelineCache,
    images: &bevy::render::render_asset::RenderAssets<bevy::render::texture::GpuImage>,
    format: TextureFormat,
) -> bool {
    if !frame.active() || debug_mode() != 0 || !air_light_sized(images) {
        return false;
    }
    let Some(pipeline) = pipeline else {
        return false;
    };
    let low = usize::from(frame.low);
    compiled.compute(cache, pipeline.depth[low]).is_some()
        && compiled.compute(cache, pipeline.inject[low]).is_some()
        && compiled.compute(cache, pipeline.integrate[low]).is_some()
        && pipeline
            .composites_sky
            .get(&(format, frame.low))
            .and_then(|&id| compiled.render(cache, id))
            .is_some()
}

/// Whether the grid's light texture (`air_light::AIR_LIGHT`) has the grid's
/// size yet (`size_air_light`). Until then the grid pass cannot run.
fn air_light_sized(
    images: &bevy::render::render_asset::RenderAssets<bevy::render::texture::GpuImage>,
) -> bool {
    images
        .get(&crate::air_light::AIR_LIGHT)
        .is_some_and(|image| image.texture_descriptor.size.depth_or_array_layers == GRID_Z)
}

#[derive(Component)]
struct CompositeId(CachedRenderPipelineId);

fn uniform_size() -> std::num::NonZeroU64 {
    std::num::NonZeroU64::new(UNIFORM_BYTES as u64).unwrap()
}

fn beams_uniform_size() -> std::num::NonZeroU64 {
    std::num::NonZeroU64::new(crate::fog_beams::UNIFORM_BYTES as u64).unwrap()
}

fn sky_haze_uniform_size() -> std::num::NonZeroU64 {
    std::num::NonZeroU64::new(crate::sky_haze::UNIFORM_BYTES as u64).unwrap()
}

fn init(
    mut commands: Commands,
    cache: Res<PipelineCache>,
    fullscreen: Res<FullscreenShader>,
    device: Res<RenderDevice>,
) {
    let depth_layout = BindGroupLayoutDescriptor::new(
        "fog_grid_depth",
        &BindGroupLayoutEntries::sequential(
            ShaderStages::COMPUTE,
            (
                uniform_buffer_sized(false, Some(uniform_size())),
                texture_depth_2d(),
                texture_storage_2d(TextureFormat::R32Float, StorageTextureAccess::WriteOnly),
            ),
        ),
    );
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
                texture_2d(TextureSampleType::Float { filterable: false }),
                bevy::render::render_resource::binding_types::storage_buffer_read_only::<
                    crate::rain::RainMapParams,
                >(false),
                texture_storage_3d(TextureFormat::Rgba16Float, StorageTextureAccess::WriteOnly),
                storage_buffer_read_only_sized(false, None),
                texture_2d(TextureSampleType::Float { filterable: false }),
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
                texture_2d(TextureSampleType::Float { filterable: false }),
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
    let sky_haze_layout = BindGroupLayoutDescriptor::new(
        "fog_grid_sky_haze",
        &BindGroupLayoutEntries::sequential(
            ShaderStages::FRAGMENT,
            (
                uniform_buffer_sized(false, Some(sky_haze_uniform_size())),
                texture_2d(TextureSampleType::Float { filterable: true }),
                sampler(SamplerBindingType::Filtering),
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
    let depth = [false, true].map(|low| {
        cache.queue_compute_pipeline(ComputePipelineDescriptor {
            label: Some("fog_grid_depth".into()),
            layout: vec![depth_layout.clone()],
            shader: SHADER,
            shader_defs: low_def(low, "FOG_DEPTH"),
            entry_point: Some("depth_bounds".into()),
            ..default()
        })
    });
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
        depth_layout,
        empty_map: (empty_map, empty_view),
        inject_layout,
        integrate_layout,
        composite_layout,
        sky_haze_layout,
        beams_layout,
        beams_rays_layout: None,
        no_beam_maps: (no_beam_maps, no_beam_view),
        fullscreen: fullscreen.clone(),
        depth,
        inject,
        inject_rays: None,
        integrate,
        composites: HashMap::new(),
        composites_sky: HashMap::new(),
        sampler,
    });
}

/// Each view's grid textures and buffers (`ViewGrid`), kept while the area
/// has a fog grid and let go when it has none (`prepare`).
#[derive(Resource, Default)]
struct ViewGrids(HashMap<RetainedViewEntity, ViewGrid>);

#[allow(clippy::too_many_arguments)]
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
    beam_frame: Res<crate::fog_beams::FogBeamFrame>,
    queries: Option<Res<kjk_game::render_options::RayQueries>>,
    (live_views, mut grids): (
        Option<Res<kjk_game::view_cache::LiveViews>>,
        ResMut<ViewGrids>,
    ),
    mut air_ready: Local<bool>,
) {
    kjk_game::view_cache::prune(&mut grids.0, live_views.as_deref());
    if !frame.active() {
        // An area without a grid lets the grids' textures go.
        if !grids.0.is_empty() {
            grids.0.clear();
        }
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
    // Queue the ray-traced inject pipeline during scene load/hold as soon as
    // ray tracing is active so the first post-hold frame never hitches.
    let wants_rays = beam_frame.rays || queries.as_deref().is_some_and(|q| q.traced);
    if pipeline.inject_rays.is_none()
        && wants_rays
        && kjk_game::render_options::available()
        && kjk_game::rolloff::enhanced_in_shaders()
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
        if !debug {
            pipeline
                .composites_sky
                .entry((format, low))
                .or_insert_with(|| {
                    // out = (fog + haze) + scene * alpha_haze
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
                    let mut defs: Vec<bevy::shader::ShaderDefVal> =
                        vec!["FOG_COMPOSITE".into(), "FOG_WITH_SKY_HAZE".into()];
                    if low {
                        defs.push("FOG_LOW".into());
                    }
                    cache.queue_render_pipeline(RenderPipelineDescriptor {
                        label: Some("fog_grid_composite_sky".into()),
                        layout: vec![
                            pipeline.composite_layout.clone(),
                            pipeline.sky_haze_layout.clone(),
                        ],
                        vertex: pipeline.fullscreen.to_vertex_state(),
                        fragment: Some(FragmentState {
                            shader: SHADER,
                            shader_defs: defs,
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
        }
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

fn depth_bounds_texture(device: &RenderDevice, dims: UVec3) -> TextureView {
    device
        .create_texture(&TextureDescriptor {
            label: Some("fog_grid_depth_bounds"),
            size: Extent3d {
                width: dims.x,
                height: dims.y,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format: TextureFormat::R32Float,
            usage: TextureUsages::STORAGE_BINDING | TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        })
        .create_view(&TextureViewDescriptor::default())
}

struct ViewGrid {
    uniform: Buffer,
    beams: Buffer,
    dims: UVec3,
    lights: Buffer,
    cull: Buffer,
    depth_bounds: TextureView,
    injected: [GridTexture; 2],
    integrated: GridTexture,
    parity: usize,
    previous: Option<(Mat4, Vec4)>,
    generation: u32,
    last_origin_epoch: u64,
    last_origin_mm: [i64; 3],
    beams_uploaded: Option<(u64, bool, usize)>,
    lights_scratch: Vec<u8>,
    cull_scratch: Vec<u8>,
    depth_bg: Option<(TextureViewId, BindGroup)>,
    inject_bg: [Option<(TextureViewId, BufferId, TextureViewId, BindGroup)>; 2],
    integrate_bg: [Option<BindGroup>; 2],
    beams_bg: Option<(TextureViewId, BindGroup)>,
    /// The beams' bind group with the ray-traced structures (Ultra), made
    /// again only when the maps change. The structures are made once.
    rays_bg: Option<(TextureViewId, BindGroup)>,
    composite_bg: Option<(TextureViewId, BindGroup)>,
    sky_haze_bg: [Option<(BufferId, TextureViewId, BindGroup)>; 2],
    sky_haze_next: usize,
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

/// Gribb-Hartmann view-space frustum side planes (left, right, bottom, top),
/// normalized so `plane.xyz.dot(c) + plane.w` is signed distance inside frustum.
fn view_frustum_planes(clip_from_view: Mat4) -> [Vec4; 4] {
    let r0 = clip_from_view.row(0);
    let r1 = clip_from_view.row(1);
    let r3 = clip_from_view.row(3);
    let norm = |p: Vec4| {
        let len = p.truncate().length();
        if len > 1e-6 { p / len } else { Vec4::ZERO }
    };
    [norm(r3 + r0), norm(r3 - r0), norm(r3 + r1), norm(r3 - r1)]
}

/// Packs the uniform `fog_grid.wesl` reads (`FogGrid`).
#[allow(clippy::too_many_arguments)]
fn pack_uniform(
    world_from_view: Mat4,
    view_from_world: Mat4,
    clip_from_view: Mat4,
    previous: Option<(Mat4, Vec4)>,
    tuning: &FogGridLook,
    drop_core: f32,
    air: Option<&crate::weather_air::Air>,
    time: f32,
    strength: f32,
    light_count: u32,
    frame: u32,
    bounds: UVec4,
) -> [u8; UNIFORM_BYTES] {
    let mut bytes = [0u8; UNIFORM_BYTES];
    let mut at = 0usize;
    let proj = Vec4::new(
        clip_from_view.x_axis.x,
        clip_from_view.y_axis.y,
        clip_from_view.z_axis.x,
        clip_from_view.z_axis.y,
    );
    let (prev_view_from_world, prev_proj) = previous.unwrap_or((view_from_world, proj));
    push_f32s(&mut bytes, &mut at, &world_from_view.to_cols_array());
    push_f32s(&mut bytes, &mut at, &view_from_world.to_cols_array());
    push_f32s(&mut bytes, &mut at, &prev_view_from_world.to_cols_array());
    push_f32s(&mut bytes, &mut at, &proj.to_array());
    push_f32s(&mut bytes, &mut at, &prev_proj.to_array());
    push_f32s(
        &mut bytes,
        &mut at,
        &[
            clip_from_view.w_axis.z,
            clip_from_view.z_axis.z,
            clip_from_view.w_axis.w,
            drop_core,
        ],
    );
    let cam = world_from_view.w_axis.truncate();
    push_f32s(
        &mut bytes,
        &mut at,
        &[cam.x, cam.y, cam.z, f32::from(u8::from(previous.is_some()))],
    );
    let far = tuning.far.max(NEAR * 4.0);
    // An R2 sequence spreads each cell's sample over its depth and width.
    let golden = 0.618_034_f32;
    let jitter_z = (frame as f32 * golden).fract();
    let jitter_x = (frame as f32 * 0.754_877_7).fract() - 0.5;
    let jitter_y = (frame as f32 * 0.569_840_3).fract() - 0.5;
    push_f32s(
        &mut bytes,
        &mut at,
        &[NEAR, far, (far / NEAR).ln(), jitter_z],
    );
    let scatter = tuning.density * tuning.gain * strength;
    push_f32s(
        &mut bytes,
        &mut at,
        &[tuning.density, scatter, tuning.anisotropy, tuning.history],
    );
    push_f32s(
        &mut bytes,
        &mut at,
        &[tuning.core, jitter_x, jitter_y, tuning.gain * strength],
    );
    push_u32s(&mut bytes, &mut at, &bounds.to_array());
    let pockets = air.map_or(&[][..], |air| &air.pockets[..]);
    push_u32s(
        &mut bytes,
        &mut at,
        &[light_count, frame, debug_mode(), pockets.len() as u32],
    );
    // The air (`fog_grid.wesl`'s `air_*`): its colour, its glow and wisps,
    // the sun's way and light, its thinning with height and the time, the
    // wind, and its pockets.
    match air {
        Some(air) => {
            let inv_scale = if air.height_scale > 0.0 {
                1.0 / air.height_scale
            } else {
                0.0
            };
            push_f32s(&mut bytes, &mut at, &air.colour.extend(1.0).to_array());
            push_f32s(
                &mut bytes,
                &mut at,
                &air.ambient.extend(air.wisps).to_array(),
            );
            push_f32s(&mut bytes, &mut at, &air.sun_way.extend(0.0).to_array());
            push_f32s(&mut bytes, &mut at, &air.sun.extend(0.0).to_array());
            push_f32s(
                &mut bytes,
                &mut at,
                &[air.height_floor, inv_scale, time, 0.0],
            );
            push_f32s(&mut bytes, &mut at, &air.wind.extend(0.0).to_array());
        }
        None => {
            push_f32s(&mut bytes, &mut at, &[1.0, 1.0, 1.0, 1.0]);
            at += 4 * 5 * 4;
        }
    }
    for pocket in pockets.iter().take(crate::weather_air::MAX_POCKETS) {
        push_f32s(
            &mut bytes,
            &mut at,
            &pocket.at.extend(pocket.radius).to_array(),
        );
        push_f32s(
            &mut bytes,
            &mut at,
            &[pocket.height, pocket.density, 0.0, 0.0],
        );
    }
    debug_assert!(at <= UNIFORM_BYTES);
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

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn pass(
    view: ViewQuery<FogGridView, With<VolumetricsEnabled>>,
    pipeline: Option<Res<Pipeline>>,
    frame_data: Res<FogGridFrame>,
    frame: Res<FrameCount>,
    compiled: Res<kjk_game::pipelines::Compiled>,
    cache: Res<PipelineCache>,
    device: Res<RenderDevice>,
    queue: Res<RenderQueue>,
    pass_times: Option<Res<kjk_game::pass_times::PassTimes>>,
    (beam_frame, mut sky_pending): (
        Res<crate::fog_beams::FogBeamFrame>,
        Option<ResMut<crate::sky_haze::SkyHazePending>>,
    ),
    (queries, structures, origin): (
        Option<Res<kjk_game::render_options::RayQueries>>,
        Option<Res<crate::ray_structures::RayStructures>>,
        Option<Res<kjk_game::scene::RenderOrigin>>,
    ),
    images: Res<bevy::render::render_asset::RenderAssets<bevy::render::texture::GpuImage>>,
    shader_buffers: Res<
        bevy::render::render_asset::RenderAssets<bevy::render::storage::GpuShaderBuffer>,
    >,
    mut grids: ResMut<ViewGrids>,
    mut ctx: RenderContext,
) {
    let (extracted, camera, target, prepass, resolution, composite_id) = view.into_inner();
    let sky_out = sky_pending
        .as_deref_mut()
        .and_then(|p| p.0.remove(&extracted.retained_view_entity));
    let Some(tuning) = frame_data.tuning.as_ref() else {
        return;
    };
    if kjk_game::render_options::overdraw_debug() != 0 {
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
        pipeline
            .inject_rays
            .and_then(|id| compiled.compute(&cache, id)),
    ) {
        (true, Some(structures), Some(layout), Some(inject)) => Some((structures, layout, inject)),
        _ => None,
    };
    let depth_pass = compiled.compute(&cache, pipeline.depth[low]);
    let inject = match &rays {
        Some((_, _, inject)) => Some(*inject),
        None => compiled.compute(&cache, pipeline.inject[low]),
    };
    let integrate = compiled.compute(&cache, pipeline.integrate[low]);
    let composite_sky = sky_out.as_ref().and_then(|_| {
        pipeline
            .composites_sky
            .get(&(extracted.target_format, frame_data.low))
            .and_then(|&id| compiled.render(&cache, id))
    });
    let composite = if composite_sky.is_some() {
        composite_sky
    } else {
        compiled.render(&cache, composite_id.0)
    };
    let (Some(depth_pass), Some(inject), Some(integrate), Some(composite), Some(depth)) =
        (depth_pass, inject, integrate, composite, &prepass.depth)
    else {
        return;
    };
    let Some(rain_params) = shader_buffers.get(&crate::rain::RAIN_MAP_PARAMS) else {
        return;
    };
    let Some(air_light) = images
        .get(&crate::air_light::AIR_LIGHT)
        .filter(|_| air_light_sized(&images))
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
    // A minimised window has no pixels, and `bounds.zw - 1` would wrap.
    if bounds.z <= bounds.x || bounds.w <= bounds.y {
        return;
    }

    let grid = grids
        .0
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
            cull: device.create_buffer(&BufferDescriptor {
                label: Some("fog_grid_cull"),
                size: (MAX_GRID_LIGHTS * CULL_BYTES) as u64,
                usage: BufferUsages::STORAGE | BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            depth_bounds: depth_bounds_texture(&device, dims),
            injected: [
                grid_texture(&device, "fog_grid_injected_a", dims),
                grid_texture(&device, "fog_grid_injected_b", dims),
            ],
            integrated: grid_texture(&device, "fog_grid_integrated", dims),
            parity: 0,
            previous: None,
            generation: frame_data.generation,
            last_origin_epoch: origin.as_deref().map_or(0, |o| o.epoch),
            last_origin_mm: origin.as_deref().map_or([0, 0, 0], |o| o.origin_mm),
            beams_uploaded: None,
            lights_scratch: Vec::with_capacity(1024 * LIGHT_BYTES),
            cull_scratch: Vec::with_capacity(1024 * CULL_BYTES),
            depth_bg: None,
            inject_bg: [None, None],
            integrate_bg: [None, None],
            beams_bg: None,
            rays_bg: None,
            composite_bg: None,
            sky_haze_bg: [None, None],
            sky_haze_next: 0,
        });
    if grid.generation != frame_data.generation {
        grid.generation = frame_data.generation;
        grid.previous = None;
    }
    if let Some(origin) = origin.as_deref() {
        if grid.last_origin_epoch != origin.epoch {
            grid.last_origin_epoch = origin.epoch;
            grid.last_origin_mm = origin.origin_mm;
            grid.previous = None;
        } else if grid.last_origin_mm != origin.origin_mm {
            let shift = origin.delta_bevy_from(grid.last_origin_mm);
            grid.last_origin_mm = origin.origin_mm;
            if shift != Vec3::ZERO
                && let Some((prev_vfw, _)) = &mut grid.previous
            {
                // Keep volumetric temporal history warm across one or more coalesced
                // `RenderOrigin` rebases (`M3`): `p_old = p_new + shift`, so
                // `prev_vfw_new = prev_vfw_old * T(+shift)`.
                *prev_vfw *= Mat4::from_translation(shift);
            }
        }
    }
    if grid.dims != dims {
        grid.dims = dims;
        grid.depth_bounds = depth_bounds_texture(&device, dims);
        grid.injected = [
            grid_texture(&device, "fog_grid_injected_a", dims),
            grid_texture(&device, "fog_grid_injected_b", dims),
        ];
        grid.integrated = grid_texture(&device, "fog_grid_integrated", dims);
        grid.previous = None;
        grid.depth_bg = None;
        grid.inject_bg = [None, None];
        grid.integrate_bg = [None, None];
        grid.composite_bg = None;
    }
    let beams_key = (beam_frame.generation, beam_frame.rays, beam_frame.lights);
    if grid.beams_uploaded != Some(beams_key)
        && beam_frame.uniform.len() == crate::fog_beams::UNIFORM_BYTES
    {
        queue.write_buffer(&grid.beams, 0, &beam_frame.uniform);
        grid.beams_uploaded = Some(beams_key);
    }

    let world_from_view = extracted.world_from_view.to_matrix();
    let view_from_world = world_from_view.inverse();
    let clip_from_view = extracted.clip_from_view;
    let far = tuning.far.max(NEAR * 4.0);
    let persp = clip_from_view.w_axis.w < 0.5;
    let planes = view_frustum_planes(clip_from_view);

    // Frustum-cull lights in view space on CPU and upload compact 16B cull spheres
    // alongside only the visible 64B FogLight records (keeping 0..beam_lights slots fixed).
    let src_lights = &frame_data.lights[..frame_data.lights.len().min(MAX_GRID_LIGHTS)];
    let beam_slots = frame_data.beam_lights.min(src_lights.len());
    grid.lights_scratch.clear();
    grid.cull_scratch.clear();
    let mut gpu_light_count = 0u32;
    let push_light = |buf: &mut Vec<u8>, l: &FogLight| {
        for v in [l.pos_radius, l.colour_core, l.aim, l.way] {
            for f in v.to_array() {
                buf.extend_from_slice(&f.to_le_bytes());
            }
        }
    };
    let push_cull = |buf: &mut Vec<u8>, v: [f32; 4]| {
        for f in v {
            buf.extend_from_slice(&f.to_le_bytes());
        }
    };
    for (i, light) in src_lights.iter().enumerate() {
        let is_beam = i < beam_slots;
        let reach = light.pos_radius.w;
        let bound = reach + light.way.w.max(0.0);
        let c = view_from_world.transform_point3(light.pos_radius.truncate());
        let z = -c.z;
        // Margin covers block jitter widening and TAA sub-pixel projection jitter.
        let cull_r = bound * 1.05 + 0.5;
        let visible = reach > 0.0
            && z + cull_r >= NEAR
            && z - cull_r <= far
            && (!persp || planes.iter().all(|p| p.truncate().dot(c) + p.w >= -cull_r));
        if visible {
            push_light(&mut grid.lights_scratch, light);
            push_cull(&mut grid.cull_scratch, [c.x, c.y, c.z, bound]);
            gpu_light_count += 1;
        } else if is_beam {
            push_light(&mut grid.lights_scratch, &FogLight::default());
            push_cull(&mut grid.cull_scratch, [0.0, 0.0, 0.0, -1.0]);
            gpu_light_count += 1;
        }
    }
    if gpu_light_count > 0 {
        queue.write_buffer(&grid.lights, 0, &grid.lights_scratch);
        queue.write_buffer(&grid.cull, 0, &grid.cull_scratch);
    }

    // The rain is drawn before this pass, so it reads the grid the last
    // frame left, made from the last frame's camera.
    if let Some(params) = shader_buffers.get(&crate::air_light::AIR_LIGHT_PARAMS) {
        let (prev_vfw, proj, ready) = match grid.previous {
            Some((prev_vfw, proj)) => (prev_vfw, proj, 1.0),
            None => (Mat4::IDENTITY, Vec4::ZERO, 0.0),
        };
        let bytes = crate::air_light::params_bytes(
            prev_vfw,
            proj,
            Vec4::new(NEAR, far, (far / NEAR).ln(), ready),
        );
        queue.write_buffer(&params.buffer, 0, &bytes);
    }
    // Without rain that takes the grid's light, no froxel works out the
    // light of the drops.
    let drop_core = if tuning.drops { tuning.drop_core } else { 0.0 };
    let uniform = pack_uniform(
        world_from_view,
        view_from_world,
        clip_from_view,
        grid.previous,
        tuning,
        drop_core,
        frame_data.air.as_ref(),
        frame_data.time,
        frame_data.strength,
        gpu_light_count,
        frame.0,
        bounds,
    );
    queue.write_buffer(&grid.uniform, 0, &uniform);
    grid.previous = Some((
        view_from_world,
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

    let rain_map = images
        .get(&crate::rain::RAIN_MAP)
        .filter(|image| image.texture_descriptor.format == TextureFormat::R32Float)
        .map_or(&pipeline.empty_map.1, |image| &image.texture_view);
    let beam_maps = images
        .get(&crate::fog_beams::BEAM_MAPS)
        .filter(|image| image.texture_descriptor.format == TextureFormat::R32Float)
        .map_or(&pipeline.no_beam_maps.1, |image| &image.texture_view);

    let depth_id = depth.texture.default_view.id();
    if grid.depth_bg.as_ref().is_none_or(|(id, _)| *id != depth_id) {
        grid.depth_bg = Some((
            depth_id,
            device.create_bind_group(
                "fog_grid_depth",
                &cache.get_bind_group_layout(&pipeline.depth_layout),
                &BindGroupEntries::sequential((
                    grid.uniform.as_entire_binding(),
                    &depth.texture.default_view,
                    &grid.depth_bounds,
                )),
            ),
        ));
    }
    let depth_bg = &grid.depth_bg.as_ref().unwrap().1;

    let inject_key = (
        rain_map.id(),
        rain_params.buffer.id(),
        air_light.texture_view.id(),
    );
    if grid.inject_bg[current]
        .as_ref()
        .is_none_or(|(r, p, a, _)| (*r, *p, *a) != inject_key)
    {
        grid.inject_bg[current] = Some((
            inject_key.0,
            inject_key.1,
            inject_key.2,
            device.create_bind_group(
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
                    grid.cull.as_entire_binding(),
                    &grid.depth_bounds,
                )),
            ),
        ));
    }
    let inject_bg = &grid.inject_bg[current].as_ref().unwrap().3;

    let integrate_bg = grid.integrate_bg[current].get_or_insert_with(|| {
        device.create_bind_group(
            "fog_grid_integrate",
            &cache.get_bind_group_layout(&pipeline.integrate_layout),
            &BindGroupEntries::sequential((
                grid.uniform.as_entire_binding(),
                &grid.injected[current].view,
                &grid.integrated.view,
                &grid.depth_bounds,
            )),
        )
    });

    let bm_id = beam_maps.id();
    let beams_bg: &BindGroup = match &rays {
        Some((structures, layout, _)) => {
            if grid.rays_bg.as_ref().is_none_or(|(id, _)| *id != bm_id) {
                grid.rays_bg = Some((
                    bm_id,
                    device.create_bind_group(
                        "fog_grid_beams_rays",
                        &cache.get_bind_group_layout(layout),
                        &BindGroupEntries::sequential((
                            grid.beams.as_entire_binding(),
                            beam_maps,
                            structures.tlas().as_binding(),
                        )),
                    ),
                ));
            }
            &grid.rays_bg.as_ref().unwrap().1
        }
        None => {
            if grid.beams_bg.as_ref().is_none_or(|(id, _)| *id != bm_id) {
                grid.beams_bg = Some((
                    bm_id,
                    device.create_bind_group(
                        "fog_grid_beams",
                        &cache.get_bind_group_layout(&pipeline.beams_layout),
                        &BindGroupEntries::sequential((grid.beams.as_entire_binding(), beam_maps)),
                    ),
                ));
            }
            &grid.beams_bg.as_ref().unwrap().1
        }
    };

    if grid
        .composite_bg
        .as_ref()
        .is_none_or(|(id, _)| *id != depth_id)
    {
        grid.composite_bg = Some((
            depth_id,
            device.create_bind_group(
                "fog_grid_composite",
                &cache.get_bind_group_layout(&pipeline.composite_layout),
                &BindGroupEntries::sequential((
                    grid.uniform.as_entire_binding(),
                    &grid.integrated.view,
                    &pipeline.sampler,
                    &depth.texture.default_view,
                )),
            ),
        ));
    }
    let composite_bg = &grid.composite_bg.as_ref().unwrap().1;

    let sky_bg = if composite_sky.is_some()
        && let Some(sky_out) = sky_out.as_ref()
    {
        let sky_key = (sky_out.uniform.id(), sky_out.settled.id());
        let slot = if let Some(idx) = grid
            .sky_haze_bg
            .iter()
            .position(|entry| entry.as_ref().is_some_and(|(u, v, _)| (*u, *v) == sky_key))
        {
            idx
        } else {
            let idx = grid.sky_haze_next & 1;
            grid.sky_haze_next = (idx + 1) & 1;
            grid.sky_haze_bg[idx] = Some((
                sky_key.0,
                sky_key.1,
                device.create_bind_group(
                    "fog_grid_sky_haze",
                    &cache.get_bind_group_layout(&pipeline.sky_haze_layout),
                    &BindGroupEntries::sequential((
                        sky_out.uniform.as_entire_binding(),
                        &sky_out.settled,
                        &pipeline.sampler,
                    )),
                ),
            ));
            idx
        };
        Some(&grid.sky_haze_bg[slot].as_ref().unwrap().2)
    } else {
        None
    };

    let diagnostics = ctx.diagnostic_recorder();
    let diagnostics = diagnostics.as_deref();
    let time_span = diagnostics.time_span(ctx.command_encoder(), "fog_grid");
    let pairs = pass_times
        .as_deref()
        .and_then(|times| times.pairs("fog_grid", 4));
    if let (Some(times), Some(pairs)) = (&pass_times, &pairs) {
        times.tie(ctx.command_encoder(), target.main_texture_view(), pairs);
    }
    {
        let mut cpass = ctx
            .command_encoder()
            .begin_compute_pass(&ComputePassDescriptor {
                label: Some("fog_grid_depth"),
                timestamp_writes: pairs.as_ref().map(|p| p.compute(0)),
            });
        cpass.set_pipeline(depth_pass);
        cpass.set_bind_group(0, depth_bg, &[]);
        cpass.dispatch_workgroups(dims.x, dims.y, 1);
    }
    {
        let mut cpass = ctx
            .command_encoder()
            .begin_compute_pass(&ComputePassDescriptor {
                label: Some("fog_grid_inject"),
                timestamp_writes: pairs.as_ref().map(|p| p.compute(1)),
            });
        cpass.set_pipeline(inject);
        cpass.set_bind_group(0, inject_bg, &[]);
        cpass.set_bind_group(1, beams_bg, &[]);
        cpass.dispatch_workgroups(dims.x / BLOCK.x, dims.y / BLOCK.y, dims.z / BLOCK.z);
    }
    {
        let mut cpass = ctx
            .command_encoder()
            .begin_compute_pass(&ComputePassDescriptor {
                label: Some("fog_grid_integrate"),
                timestamp_writes: pairs.as_ref().map(|p| p.compute(2)),
            });
        cpass.set_pipeline(integrate);
        cpass.set_bind_group(0, integrate_bg, &[]);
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
                timestamp_writes: pairs.as_ref().map(|p| p.render(3)),
                occlusion_query_set: None,
                multiview_mask: None,
            });
        rpass.set_pipeline(composite);
        rpass.set_bind_group(0, composite_bg, &[]);
        if let Some(sky_bg) = sky_bg {
            rpass.set_bind_group(1, sky_bg, &[]);
        }
        rpass.draw(0..3, 0..1);
    }
    time_span.end(ctx.command_encoder());
}
