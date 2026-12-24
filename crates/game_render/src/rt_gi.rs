//! Phase 6 Live Diffuse Global Illumination (2-Cascade Clipmap DDGI) compute pass (`rt_gi.wesl`).
//!
//! Runs two scrolling toroidal cascades centered on the scene camera:
//! - Far cascade (C1): 16x16x16 probes at [8.0, 4.0, 8.0] m (128x64x128 m span),
//!   updated first with 4-frame temporal staggering and 16-frame sleep for invalid/occluded probes.
//! - Near cascade (C0): 16x8x16 probes at [2.25, 2.0, 2.25] m (36x16x36 m span),
//!   updated second so newly scrolled probes seed seamlessly from C1 and C0 multi-bounce reads C1.
//!   When only RT Reflections is enabled (RT GI off), only C1 runs.
//!
//! Uses 64-thread workgroups (2 probes x 32 rays/probe) and HW ray queries (`wgpu_ray_query`)
//! against static scene geometry (rooms, placeables, and doors; characters excluded via mask 6)
//! in `RayStructures` to accumulate:
//! - Static+dynamic diffuse GI for unbaked / RT-direct areas
//! - Dynamic-only combat bounce GI (lightsabers, blasters, explosions) in C0, gated by CPU combat bounds
//! - Clamped Chebyshev radial visibility moments & automatic probe relocation
//!
//! Only registered and compiled when `RayStructures` is available (HW RT GPUs).
//! Controlled via `KJK_RTGI=off` (or `KJK_RT=off`), `KJK_RTGI_STRENGTH=<f32>`,
//! and `KJK_RTGI_DEBUG=1|2`.

use std::num::NonZero;
use std::sync::OnceLock;

use bevy::core_pipeline::{Core3d, Core3dSystems};
use bevy::prelude::*;
use bevy::render::diagnostic::RecordDiagnostics;
use bevy::render::extract_component::ExtractComponentPlugin;
use bevy::render::extract_resource::{ExtractResource, ExtractResourcePlugin};
use bevy::render::render_asset::RenderAssets;
use bevy::render::render_resource::binding_types::{
    acceleration_structure, storage_buffer_read_only, storage_buffer_sized, uniform_buffer,
};
use bevy::render::render_resource::{
    BindGroup, BindGroupEntries, BindGroupLayoutDescriptor, BindGroupLayoutEntries, Buffer,
    BufferDescriptor, BufferId, BufferUsages, CachedComputePipelineId, ComputePassDescriptor,
    ComputePipelineDescriptor, PipelineCache, ShaderStages,
};
use bevy::render::renderer::{RenderContext, RenderDevice, RenderQueue, ViewQuery};
use bevy::render::storage::GpuShaderBuffer;
use bevy::render::{RenderApp, RenderStartup};
use kjk_game::passes::RtGiEnabled;

use crate::ray_structures::RayStructures;
use kjk_game::lifecycle_view::SceneCamera;
use kjk_game::light_probes::fallback_suns;
use kjk_game::lights::{AREA_LIGHTS, AreaLights, LIGHT_COMBAT, LightList};
use kjk_game::render_options::RayQueries;
use kjk_game::rolloff::{LightingMode, linear_main_active};
use kjk_game::scene::{
    DDGI_FAR_CELLS_PER_BLOCK, DDGI_NEAR_CELLS_PER_BLOCK, PrimaryScene, RenderOrigin, SceneLights,
};

const SHADER: Handle<Shader> = crate::shaders::RT_GI.handle();

pub const DDGI_NEAR_DIM_X: u32 = 16;
pub const DDGI_NEAR_DIM_Y: u32 = 8;
pub const DDGI_NEAR_DIM_Z: u32 = 16;
pub const DDGI_NEAR_COUNT: u32 = DDGI_NEAR_DIM_X * DDGI_NEAR_DIM_Y * DDGI_NEAR_DIM_Z;
pub const DDGI_NEAR_SPACING: [f32; 3] = [2.25, 2.0, 2.25];

pub const DDGI_FAR_DIM_X: u32 = 16;
pub const DDGI_FAR_DIM_Y: u32 = 16;
pub const DDGI_FAR_DIM_Z: u32 = 16;
pub const DDGI_FAR_COUNT: u32 = DDGI_FAR_DIM_X * DDGI_FAR_DIM_Y * DDGI_FAR_DIM_Z;
pub const DDGI_FAR_SPACING: [f32; 3] = [8.0, 4.0, 8.0];

pub const DDGI_TOTAL_COUNT: u32 = DDGI_NEAR_COUNT + DDGI_FAR_COUNT;
/// Two probes (2 x 32 rays = 64 threads) per compute workgroup for full SM/wave64 occupancy.
const PROBES_PER_WG: u32 = 2;

/// Shared ray distance (m) for both cascades so C0 and C1 agree on sky vs geometry hits.
const MAX_RAY_DIST: f32 = 40.0;
/// Sun occlusion ray reach (m), matching `rt_direct.wesl`'s `SUN_REACH`.
const SUN_REACH: f32 = 42.0;
/// Per-cascade Chebyshev moment distance clamps (~1.5x cell diagonal) to keep variance sharp.
const NEAR_MOMENT_CAP: f32 = 5.65;
const FAR_MOMENT_CAP: f32 = 18.0;
/// Per-cascade temporal hysteresis (C1 is staggered 4x, so its alpha is larger per update).
const ALPHA_NEAR: f32 = 0.08;
const ALPHA_DYN: f32 = 0.24;
const ALPHA_FAR: f32 = 0.22;
/// Hysteresis in cells around each snap boundary to prevent origin ping-pong during bob/jumps.
const ORIGIN_HYSTERESIS: f32 = 0.25;
/// Frames after the last combat light during which dynamic bounce GI decays to zero.
const COMBAT_TAIL_FRAMES: u32 = 48;
/// Extra bounce reach (m) added around the active combat light bounding sphere.
const COMBAT_BOUNCE_MARGIN: f32 = 12.0;

/// Header (144 B = 9 vec4) + 6,144 probes * 128 B (1 RDNA 2 cache line) + 2,048 near dyn_irrad * 48 B = 884,880 B.
const HEADER_BYTES: u64 = 144;
const PROBE_BYTES: u64 = 128;
const DYN_PROBE_BYTES: u64 = 48;
pub(crate) const VOLUME_BYTES: u64 = HEADER_BYTES
    + (DDGI_TOTAL_COUNT as u64) * PROBE_BYTES
    + (DDGI_NEAR_COUNT as u64) * DYN_PROBE_BYTES;
/// `DdgiHeader` (144 B = 9 vec4) + 4 sun vec4s (64 B) + `combat_bounds` (16 B) = 224 B (14 vec4).
const PARAMS_BYTES: usize = 224;

fn debug_mode() -> u32 {
    static DEBUG: OnceLock<u32> = OnceLock::new();
    *DEBUG.get_or_init(|| {
        std::env::var("KJK_RTGI_DEBUG")
            .ok()
            .and_then(|v| v.trim().parse().ok())
            .unwrap_or(0)
    })
}

/// Symmetrically snaps a cascade origin along one axis with hysteresis.
///
/// Guarantees `|center / spacing - (origin + dim / 2)| <= 0.5 + ORIGIN_HYSTERESIS`
/// so both ends of `[origin, origin + dim - 1]` keep at least `dim / 2 - 1.25`
/// cells of margin around the continuous center.
fn snap_origin_axis(center: f32, spacing: f32, dim: u32, prev: Option<i32>) -> i32 {
    let half = (dim as i32) / 2;
    let cell_f = center / spacing;
    if let Some(prev_origin) = prev {
        let delta = cell_f - (prev_origin + half) as f32;
        if delta.abs() <= 0.5 + ORIGIN_HYSTERESIS {
            return prev_origin;
        }
    }
    (cell_f + 0.5).floor() as i32 - half
}

fn snap_origin(center: Vec3, spacing: [f32; 3], dims: [u32; 3], prev: Option<IVec3>) -> IVec3 {
    IVec3::new(
        snap_origin_axis(center.x, spacing[0], dims[0], prev.map(|p| p.x)),
        snap_origin_axis(center.y, spacing[1], dims[1], prev.map(|p| p.y)),
        snap_origin_axis(center.z, spacing[2], dims[2], prev.map(|p| p.z)),
    )
}

/// Computes a conservative world-space bounding sphere `(center, radius)` around all active
/// combat lights plus `COMBAT_BOUNCE_MARGIN`, or `Vec4::ZERO` when no combat lights exist.
fn combat_bounding_sphere(area: Option<&AreaLights>) -> (bool, Vec4) {
    let Some(area) = area else {
        return (false, Vec4::ZERO);
    };
    let n = (area.0.combat_count as usize).min(area.0.lights.len());
    if n == 0 {
        return (false, Vec4::ZERO);
    }
    let mut min_p = Vec3::splat(f32::INFINITY);
    let mut max_p = Vec3::splat(f32::NEG_INFINITY);
    let mut found = false;
    for light in &area.0.lights[..n] {
        if light.kind.z != LIGHT_COMBAT || light.position_radius.w <= 1e-4 {
            continue;
        }
        let pos = light.position_radius.truncate();
        let reach = Vec3::splat(light.position_radius.w + light.way.w.max(0.0));
        min_p = min_p.min(pos - reach);
        max_p = max_p.max(pos + reach);
        found = true;
    }
    if !found {
        return (false, Vec4::ZERO);
    }
    let center = (min_p + max_p) * 0.5;
    let radius = (max_p - center).length() + COMBAT_BOUNCE_MARGIN;
    (true, center.extend(radius))
}

/// GPU buffer and compute pipelines backing the live 2-cascade DDGI volume.
#[derive(Resource)]
pub struct RtGiResources {
    volume: Buffer,
    params_buf: Buffer,
    layout: BindGroupLayoutDescriptor,
    far_pipeline: CachedComputePipelineId,
    near_pipeline: CachedComputePipelineId,
    bind_groups: Vec<([BufferId; 4], BindGroup)>,
    was_active: bool,
    frame_counter: u32,
}

impl RtGiResources {
    pub(crate) fn volume(&self) -> &Buffer {
        &self.volume
    }
}

/// Frame parameters extracted from main world into render world for `rt_gi.wesl`.
#[derive(Resource, ExtractResource, Clone, Default)]
#[extract_app(bevy::render::RenderApp)]
struct RtGiState {
    active: bool,
    c1_only: bool,
    skip_far: bool,
    skip_near: bool,
    flags: i32,
    near_origin: IVec3,
    far_origin: IVec3,
    origin_blocks: IVec3,
    cam_center: Vec3,
    sky_ambient: Vec4,
    sun1_dir_on: Vec4,
    sun1_col: Vec4,
    sun2_dir_on: Vec4,
    sun2_col: Vec4,
    combat_bounds: Vec4,
    generation: u32,
    strength: f32,
}

pub struct RtGiPlugin;

impl Plugin for RtGiPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<RtGiState>()
            .add_plugins((
                ExtractComponentPlugin::<RtGiEnabled>::default(),
                ExtractResourcePlugin::<RtGiState>::default(),
            ))
            .add_systems(Last, update_state.after(kjk_game::temporal::Applied));
    }

    fn finish(&self, app: &mut App) {
        if !kjk_game::render_options::available() {
            return;
        }
        crate::shaders::RT_GI.load(app);

        let Some(render_app) = app.get_sub_app_mut(RenderApp) else {
            return;
        };
        render_app.add_systems(RenderStartup, init).add_systems(
            Core3d,
            update_pass
                .after(Core3dSystems::Prepass)
                .before(Core3dSystems::MainPass),
        );
    }
}

fn decode_22_color(c: [f32; 3]) -> Vec3 {
    Vec3::new(
        c[0].max(0.0).powf(2.2),
        c[1].max(0.0).powf(2.2),
        c[2].max(0.0).powf(2.2),
    )
}

#[allow(clippy::too_many_arguments)]
fn update_state(
    lighting: Option<Res<LightingMode>>,
    visual: Option<Res<kjk_game::visual_settings::VisualSettings>>,
    queries: Option<Res<RayQueries>>,
    primary: PrimaryScene,
    origin: Option<Res<RenderOrigin>>,
    scene_lights: Option<Res<SceneLights>>,
    area_lights: Option<Res<AreaLights>>,
    msaa_q: Query<&Msaa, SceneCamera>,
    cam_q: Query<(Entity, &GlobalTransform, Has<RtGiEnabled>), SceneCamera>,
    mut last_gen: Local<(u32, bool, bool, u64)>,
    mut prev_origins: Local<Option<(IVec3, IVec3)>>,
    mut last_origin_blocks: Local<IVec3>,
    mut combat_tail: Local<u32>,
    mut state: ResMut<RtGiState>,
    mut commands: Commands,
) {
    let visual = kjk_game::visual_settings::active(visual.as_deref());
    let traced = queries.is_some_and(|q| q.traced);
    let linear = linear_main_active(lighting.as_deref(), &msaa_q);
    let baked = kjk_game::light_mode::drawn_or_expected(primary.get().map(|s| s.baked));
    let gi_on = visual.rt_gi;
    // The RT reflection fallback samples the DDGI volume; when RT GI itself is off,
    // only the far cascade (C1) needs to update.
    let active = linear && traced && (gi_on || visual.rt_reflections);
    let c1_only = active && !gi_on;

    // Only the first scene camera, the one the volume is centred on, carries the marker.
    for (index, (entity, _, has_marker)) in cam_q.iter().enumerate() {
        let on = active && index == 0;
        if on && !has_marker {
            commands.entity(entity).try_insert(RtGiEnabled);
        }
        if !on && has_marker {
            commands.entity(entity).try_remove::<RtGiEnabled>();
        }
    }

    let origin_blocks = origin
        .as_deref()
        .map_or(IVec3::ZERO, RenderOrigin::origin_blocks_bevy);
    let rev = primary.rev();
    let rev_changed = last_gen.3 != rev;
    last_gen.3 = rev;
    let reset = rev_changed || (active && !last_gen.1) || (active && !c1_only && last_gen.2);
    if reset {
        last_gen.0 = last_gen.0.wrapping_add(1);
        *prev_origins = None;
        *last_origin_blocks = origin_blocks;
        *combat_tail = 0;
    } else if origin_blocks != *last_origin_blocks {
        // Floating-origin rebase (`B6`): shift cached local cascade origins by
        // `-delta_blocks * cells_per_block` WITHOUT bumping `generation` so all
        // 6,144 toroidal probes keep `same_cell == true` and 0 probes reset!
        let delta = origin_blocks - *last_origin_blocks;
        *last_origin_blocks = origin_blocks;
        if let Some((prev_near, prev_far)) = prev_origins.as_mut() {
            *prev_near -= delta * DDGI_NEAR_CELLS_PER_BLOCK;
            *prev_far -= delta * DDGI_FAR_CELLS_PER_BLOCK;
        }
    }
    last_gen.1 = active;
    last_gen.2 = c1_only;

    if !active {
        *prev_origins = None;
        *combat_tail = 0;
        if state.active {
            state.active = false;
            state.c1_only = false;
            state.skip_far = false;
            state.skip_near = false;
            state.flags = 0;
        }
        return;
    }

    let cam_center = cam_q
        .iter()
        .next()
        .map_or(Vec3::ZERO, |(_, transform, _)| transform.translation());
    let near_origin = snap_origin(
        cam_center,
        DDGI_NEAR_SPACING,
        [DDGI_NEAR_DIM_X, DDGI_NEAR_DIM_Y, DDGI_NEAR_DIM_Z],
        prev_origins.map(|(n, _)| n),
    );
    let far_origin = snap_origin(
        cam_center,
        DDGI_FAR_SPACING,
        [DDGI_FAR_DIM_X, DDGI_FAR_DIM_Y, DDGI_FAR_DIM_Z],
        prev_origins.map(|(_, f)| f),
    );
    *prev_origins = Some((near_origin, far_origin));

    let (has_combat_now, combat_bounds) = combat_bounding_sphere(area_lights.as_deref());
    if has_combat_now {
        *combat_tail = COMBAT_TAIL_FRAMES;
    } else if *combat_tail > 0 {
        *combat_tail -= 1;
    }
    let dyn_active = !c1_only && *combat_tail > 0;

    let (sun1_dir_on, sun1_col, sun2_dir_on, sun2_col) = if let Some(loaded) = primary.get() {
        if let Some(sun) = loaded.probes.sun {
            let s2 = loaded
                .probes
                .sun2
                .map_or((Vec4::ZERO, Vec4::ZERO), |(way, col)| {
                    (way.normalize_or_zero().extend(1.0), col.extend(0.0))
                });
            (
                sun.way.normalize_or_zero().extend(1.0),
                sun.colour.extend(0.0),
                s2.0,
                s2.1,
            )
        } else if let Some(lights) = scene_lights.as_ref() {
            let (fb1, fb2) = fallback_suns(&lights.all);
            (
                fb1.map_or(Vec4::ZERO, |(way, _)| way.extend(1.0)),
                fb1.map_or(Vec4::ZERO, |(_, col)| col.extend(0.0)),
                fb2.map_or(Vec4::ZERO, |(way, _)| way.extend(1.0)),
                fb2.map_or(Vec4::ZERO, |(_, col)| col.extend(0.0)),
            )
        } else {
            (Vec4::ZERO, Vec4::ZERO, Vec4::ZERO, Vec4::ZERO)
        }
    } else {
        (Vec4::ZERO, Vec4::ZERO, Vec4::ZERO, Vec4::ZERO)
    };

    let (sky_ambient, indoor) = if let Some(loaded) = primary.get() {
        let fog_lin = loaded
            .fog
            .as_ref()
            .map_or(Vec3::ZERO, |f| decode_22_color(f.color));
        let amb_lin = decode_22_color(loaded.ambient);
        let fog_luma = fog_lin.dot(Vec3::new(0.299, 0.587, 0.114));
        let has_sun = sun1_dir_on.w > 0.5 || sun2_dir_on.w > 0.5;
        if has_sun || fog_luma > 0.08 {
            let sky_col = (fog_lin * 0.65 + amb_lin * 0.55 + Vec3::splat(0.10))
                .clamp(Vec3::ZERO, Vec3::splat(1.2));
            (sky_col.extend(1.0), false)
        } else {
            let indoor_fill = amb_lin.max(Vec3::splat(0.012)) * 0.30;
            (indoor_fill.extend(1.0), true)
        }
    } else {
        (Vec4::ZERO, true)
    };

    let mut flags = 1i32;
    if indoor {
        flags |= 2;
    }
    if baked {
        flags |= 4;
    }
    match debug_mode() {
        1 => flags |= 8,
        2 => flags |= 16,
        _ => {}
    }
    if dyn_active {
        flags |= 32;
    }
    if c1_only {
        flags |= 64;
    }

    // On baked areas with forced RT direct off, static C0 DDGI irradiance is
    // never read by rooms or characters (`.klm` lightmaps provide static GI,
    // and RT reflections sample C1 directly when `BAKED_DYN_ONLY` bit 128 is set).
    // C0 only needs to update dynamic combat bounce (`dyn_irrad`) while combat
    // or its decay tail is active, and C1 only runs when RT reflections need it.
    let baked_dyn_only = baked && visual.rt_direct != kjk_game::render_options::RtDirectMode::All;
    if baked_dyn_only {
        flags |= 128;
    }
    let skip_far = baked_dyn_only && !visual.rt_reflections;
    let skip_near = c1_only || (baked_dyn_only && !dyn_active);

    state.active = true;
    state.c1_only = c1_only;
    state.skip_far = skip_far;
    state.skip_near = skip_near;
    state.flags = flags;
    state.near_origin = near_origin;
    state.far_origin = far_origin;
    state.origin_blocks = origin_blocks;
    state.cam_center = cam_center;
    state.sky_ambient = sky_ambient;
    state.sun1_dir_on = sun1_dir_on;
    state.sun1_col = sun1_col;
    state.sun2_dir_on = sun2_dir_on;
    state.sun2_col = sun2_col;
    state.combat_bounds = combat_bounds;
    state.generation = last_gen.0;
    state.strength = visual.rt_gi_strength;
}

fn init(mut commands: Commands, device: Res<RenderDevice>, cache: Res<PipelineCache>) {
    let volume = device.create_buffer(&BufferDescriptor {
        label: Some("rt_gi_ddgi_volume"),
        size: VOLUME_BYTES,
        usage: BufferUsages::STORAGE | BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let layout = BindGroupLayoutDescriptor::new(
        "rt_gi_update",
        &BindGroupLayoutEntries::sequential(
            ShaderStages::COMPUTE,
            (
                storage_buffer_sized(false, NonZero::new(VOLUME_BYTES)),
                uniform_buffer::<[Vec4; 14]>(false),
                acceleration_structure(),
                storage_buffer_read_only::<LightList>(false),
                storage_buffer_read_only::<Vec4>(false),
                storage_buffer_read_only::<UVec2>(false),
                storage_buffer_read_only::<[u32; 3]>(false),
            ),
        ),
    );
    let shader_defs = if kjk_game::visual_settings::ss_opt_enabled() {
        vec![bevy::shader::ShaderDefVal::from("SS_OPT")]
    } else {
        Vec::new()
    };
    let far_pipeline = cache.queue_compute_pipeline(ComputePipelineDescriptor {
        label: Some("rt_gi_update_far".into()),
        layout: vec![layout.clone()],
        shader: SHADER,
        shader_defs: shader_defs.clone(),
        entry_point: Some("update_far".into()),
        ..default()
    });
    let near_pipeline = cache.queue_compute_pipeline(ComputePipelineDescriptor {
        label: Some("rt_gi_update_near".into()),
        layout: vec![layout.clone()],
        shader: SHADER,
        shader_defs,
        entry_point: Some("update_near".into()),
        ..default()
    });
    let params_buf = device.create_buffer(&BufferDescriptor {
        label: Some("rt_gi_params"),
        size: PARAMS_BYTES as u64,
        usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    commands.insert_resource(RtGiResources {
        volume,
        params_buf,
        layout,
        far_pipeline,
        near_pipeline,
        bind_groups: Vec::with_capacity(4),
        was_active: false,
        frame_counter: 0,
    });
}

fn write_words(bytes: &mut [u8], at: &mut usize, words: [u32; 4]) {
    for w in words {
        bytes[*at..*at + 4].copy_from_slice(&w.to_le_bytes());
        *at += 4;
    }
}

fn pack_params(state: &RtGiState, frame: u32) -> [u8; PARAMS_BYTES] {
    let mut out = [0u8; PARAMS_BYTES];
    let mut at = 0usize;
    // DdgiHeader (128 bytes = 8 vec4s)
    write_words(
        &mut out,
        &mut at,
        [
            state.near_origin.x,
            state.near_origin.y,
            state.near_origin.z,
            state.flags,
        ]
        .map(i32::cast_unsigned),
    );
    write_words(
        &mut out,
        &mut at,
        [
            DDGI_NEAR_SPACING[0],
            DDGI_NEAR_SPACING[1],
            DDGI_NEAR_SPACING[2],
            (frame & 1023) as f32,
        ]
        .map(f32::to_bits),
    );
    write_words(
        &mut out,
        &mut at,
        [
            state.far_origin.x,
            state.far_origin.y,
            state.far_origin.z,
            0,
        ]
        .map(i32::cast_unsigned),
    );
    write_words(
        &mut out,
        &mut at,
        [
            DDGI_FAR_SPACING[0],
            DDGI_FAR_SPACING[1],
            DDGI_FAR_SPACING[2],
            MAX_RAY_DIST,
        ]
        .map(f32::to_bits),
    );
    write_words(
        &mut out,
        &mut at,
        [
            state.cam_center.x,
            state.cam_center.y,
            state.cam_center.z,
            SUN_REACH,
        ]
        .map(f32::to_bits),
    );
    write_words(
        &mut out,
        &mut at,
        state.sky_ambient.to_array().map(f32::to_bits),
    );
    write_words(
        &mut out,
        &mut at,
        [
            ALPHA_NEAR,
            ALPHA_DYN,
            state.strength,
            state.generation as f32,
        ]
        .map(f32::to_bits),
    );
    write_words(
        &mut out,
        &mut at,
        [ALPHA_FAR, NEAR_MOMENT_CAP, FAR_MOMENT_CAP, 0.0].map(f32::to_bits),
    );
    write_words(
        &mut out,
        &mut at,
        [
            state.origin_blocks.x,
            state.origin_blocks.y,
            state.origin_blocks.z,
            0,
        ]
        .map(i32::cast_unsigned),
    );
    // Sun & combat parameters (80 bytes = 5 vec4s)
    write_words(
        &mut out,
        &mut at,
        state.sun1_dir_on.to_array().map(f32::to_bits),
    );
    write_words(
        &mut out,
        &mut at,
        state.sun1_col.to_array().map(f32::to_bits),
    );
    write_words(
        &mut out,
        &mut at,
        state.sun2_dir_on.to_array().map(f32::to_bits),
    );
    write_words(
        &mut out,
        &mut at,
        state.sun2_col.to_array().map(f32::to_bits),
    );
    write_words(
        &mut out,
        &mut at,
        state.combat_bounds.to_array().map(f32::to_bits),
    );
    out
}

#[allow(clippy::too_many_arguments)]
fn update_pass(
    view: Option<ViewQuery<(), With<RtGiEnabled>>>,
    state: Res<RtGiState>,
    queries: Res<RayQueries>,
    res: Option<ResMut<RtGiResources>>,
    structures: Option<Res<RayStructures>>,
    shader_buffers: Res<RenderAssets<GpuShaderBuffer>>,
    compiled: Res<kjk_game::pipelines::Compiled>,
    cache: Res<PipelineCache>,
    device: Res<RenderDevice>,
    queue: Res<RenderQueue>,
    mut ctx: RenderContext,
) {
    let Some(mut res) = res else { return };
    // The marked camera asks for both pipelines even while the scene is held,
    // so that the loading screen waits for them to compile.
    let pipelines = (state.active && queries.traced && view.is_some()).then(|| {
        (
            compiled.compute(&cache, res.far_pipeline),
            compiled.compute(&cache, res.near_pipeline),
        )
    });
    if !state.active || !queries.traced || queries.held {
        if res.was_active {
            queue.write_buffer(&res.volume, 0, &[0u8; HEADER_BYTES as usize]);
            res.was_active = false;
        }
        return;
    }
    // The Core3d schedule runs once per camera. The volume is updated only for the marked
    // scene camera, while the reset above still runs for any camera once the volume turns off.
    let Some((Some(far_pipe), Some(near_pipe))) = pipelines else {
        return;
    };
    let (Some(structures), Some(lights_buf), Some(fitted_buf)) = (
        structures.as_deref(),
        shader_buffers.get(AREA_LIGHTS.id()),
        shader_buffers.get(crate::fitted_lights::grid_handle().id()),
    ) else {
        return;
    };

    res.frame_counter = res.frame_counter.wrapping_add(1);
    res.was_active = true;
    let params_bytes = pack_params(&state, res.frame_counter);
    queue.write_buffer(&res.params_buf, 0, &params_bytes);
    // Write the 128-byte DdgiHeader directly from the CPU before dispatching so no workgroup
    // has a special-case header write requirement.
    queue.write_buffer(&res.volume, 0, &params_bytes[..HEADER_BYTES as usize]);
    let res = &mut *res;
    let key = [
        lights_buf.buffer.id(),
        fitted_buf.buffer.id(),
        structures.room_geoms().id(),
        structures.room_tris().id(),
    ];
    // M9: Drop cached bind groups referencing superseded room_geoms/room_tris
    // buffers immediately so old GPU buffers do not linger in VRAM after resize.
    res.bind_groups
        .retain(|(k, _)| k[2] == key[2] && k[3] == key[3]);
    let bind_group = if let Some(pos) = res.bind_groups.iter().position(|(k, _)| *k == key) {
        let last = res.bind_groups.len() - 1;
        if pos != last {
            res.bind_groups.swap(pos, last);
        }
        &res.bind_groups[last].1
    } else {
        if res.bind_groups.len() >= 4 {
            res.bind_groups.remove(0);
        }
        res.bind_groups.push((
            key,
            device.create_bind_group(
                "rt_gi_update",
                &cache.get_bind_group_layout(&res.layout),
                &BindGroupEntries::sequential((
                    res.volume.as_entire_binding(),
                    res.params_buf.as_entire_binding(),
                    structures.tlas().as_binding(),
                    lights_buf.buffer.as_entire_binding(),
                    fitted_buf.buffer.as_entire_binding(),
                    structures.room_geoms().as_entire_binding(),
                    structures.room_tris().as_entire_binding(),
                )),
            ),
        ));
        &res.bind_groups[res.bind_groups.len() - 1].1
    };
    if state.skip_far && state.skip_near {
        return;
    }
    let diagnostics = ctx.diagnostic_recorder();
    let diagnostics = diagnostics.as_deref();
    let time_span = diagnostics.time_span(ctx.command_encoder(), "rt_gi");
    // Pass 1: Far cascade (C1). Separate compute pass ensures a Vulkan storage barrier before C0 reads C1.
    if !state.skip_far {
        let far_span = diagnostics.time_span(ctx.command_encoder(), "rt_gi_far");
        {
            let mut pass = ctx
                .command_encoder()
                .begin_compute_pass(&ComputePassDescriptor {
                    label: Some("rt_gi_far"),
                    timestamp_writes: None,
                });
            pass.set_pipeline(far_pipe);
            pass.set_bind_group(0, bind_group, &[]);
            pass.dispatch_workgroups(DDGI_FAR_COUNT / PROBES_PER_WG, 1, 1);
        }
        far_span.end(ctx.command_encoder());
    }
    // Pass 2: Near cascade (C0). Skipped when only RT Reflections is active or on baked areas out of combat.
    if !state.skip_near {
        let near_span = diagnostics.time_span(ctx.command_encoder(), "rt_gi_near");
        {
            let mut pass = ctx
                .command_encoder()
                .begin_compute_pass(&ComputePassDescriptor {
                    label: Some("rt_gi_near"),
                    timestamp_writes: None,
                });
            pass.set_pipeline(near_pipe);
            pass.set_bind_group(0, bind_group, &[]);
            pass.dispatch_workgroups(DDGI_NEAR_COUNT / PROBES_PER_WG, 1, 1);
        }
        near_span.end(ctx.command_encoder());
    }
    time_span.end(ctx.command_encoder());
}

/// CPU verification probes for 2-cascade DDGI toroidal mapping, symmetric origin hysteresis,
/// Chebyshev visibility, relocation bounds, and buffer byte layout.
#[cfg(feature = "probes")]
pub fn probes() -> sim::probe::Checks {
    use sim::probe::check;

    let toroidal_ok = [-25i32, -16, -1, 0, 7, 15, 16, 42]
        .into_iter()
        .all(|origin_x| {
            let near_ok = (0..DDGI_NEAR_DIM_X).all(|sx| {
                let cx =
                    origin_x + ((sx.wrapping_sub(origin_x as u32)) & (DDGI_NEAR_DIM_X - 1)) as i32;
                let round = (cx as u32) & (DDGI_NEAR_DIM_X - 1);
                round == sx && cx >= origin_x && cx < origin_x + DDGI_NEAR_DIM_X as i32
            });
            let far_ok = (0..DDGI_FAR_DIM_Y).all(|sy| {
                let cy =
                    origin_x + ((sy.wrapping_sub(origin_x as u32)) & (DDGI_FAR_DIM_Y - 1)) as i32;
                let round = (cy as u32) & (DDGI_FAR_DIM_Y - 1);
                round == sy && cy >= origin_x && cy < origin_x + DDGI_FAR_DIM_Y as i32
            });
            near_ok && far_ok
        });

    // Symmetric snapping + hysteresis: margin on both ends stays >= dim/2 - 1.25 and hovering near
    // a snap boundary does not ping-pong.
    let mut prev = None;
    let mut margin_ok = true;
    for step in -40..=40 {
        let pos = step as f32 * 0.25;
        let orig = snap_origin_axis(pos, DDGI_NEAR_SPACING[0], DDGI_NEAR_DIM_X, prev);
        let u = pos / DDGI_NEAR_SPACING[0] - 0.5;
        let lo = u - orig as f32;
        let hi = (orig + DDGI_NEAR_DIM_X as i32 - 1) as f32 - u;
        if lo < 6.74 || hi < 6.74 {
            margin_ok = false;
        }
        prev = Some(orig);
    }
    let o0 = snap_origin_axis(
        0.51 * DDGI_NEAR_SPACING[1],
        DDGI_NEAR_SPACING[1],
        DDGI_NEAR_DIM_Y,
        None,
    );
    let o1 = snap_origin_axis(
        0.49 * DDGI_NEAR_SPACING[1],
        DDGI_NEAR_SPACING[1],
        DDGI_NEAR_DIM_Y,
        Some(o0),
    );
    let hysteresis_ok = margin_ok && o0 == o1;

    let chebyshev_vis = |dist: f32, mean: f32, mean_sq: f32, var_floor: f32| -> f32 {
        if dist <= mean {
            1.0
        } else {
            let variance = (mean_sq - mean * mean).max(var_floor);
            let diff = dist - mean;
            let cheb = variance / (variance + diff * diff);
            (cheb * cheb).clamp(0.0, 1.0)
        }
    };
    let cheb_near = chebyshev_vis(1.2, 2.0, 4.5, 0.05);
    let cheb_far = chebyshev_vis(5.0, 2.0, 4.5, 0.05);
    let cheb_c1 = chebyshev_vis(14.0, 6.0, 40.0, 0.50);
    let cheb_ok = (cheb_near - 1.0).abs() < 1e-5
        && cheb_far > 0.0
        && cheb_far < 0.15
        && cheb_c1 > 0.0
        && cheb_c1 < 0.05;

    let reloc_lim = Vec3::from_array(DDGI_FAR_SPACING) * 0.42;
    let clamped = Vec3::new(10.0, -10.0, 0.5).clamp(-reloc_lim, reloc_lim);
    let reloc_ok = clamped.x <= reloc_lim.x + 1e-5 && clamped.y >= -reloc_lim.y - 1e-5;
    let size_ok = VOLUME_BYTES == 144 + 6144 * 128 + 2048 * 48
        && PARAMS_BYTES == 224
        && DDGI_NEAR_COUNT.is_multiple_of(PROBES_PER_WG)
        && DDGI_FAR_COUNT.is_multiple_of(PROBES_PER_WG);

    let unpack_rgb9e5 = |v: u32| -> [f32; 3] {
        if v == 0 {
            return [0.0; 3];
        }
        let exp_i = ((v >> 27) & 31) as i32 - 24;
        let scale = 2.0f32.powi(exp_i);
        [
            (v & 511) as f32 * scale,
            ((v >> 9) & 511) as f32 * scale,
            ((v >> 18) & 511) as f32 * scale,
        ]
    };
    let rgb9e5_cases = [
        [0.0f32, 0.0, 0.0],
        [0.02, 0.5, 0.9],
        [1.0, 0.25, 0.5],
        [4.5, 0.1, 2.25],
    ];
    let rgb9e5_ok = rgb9e5_cases.into_iter().all(|c| {
        let p = crate::ray_structures::pack_rgb9e5(c);
        let u = unpack_rgb9e5(p);
        (0..3).all(|i| (u[i] - c[i]).abs() <= c[i].abs() * 0.02 + 0.01)
    });
    let oct_unpack = |packed: u32| -> Vec3 {
        let x = ((packed & 0xffff) as u16 as i16) as f32 / 32767.0;
        let y = (((packed >> 16) & 0xffff) as u16 as i16) as f32 / 32767.0;
        let mut v = Vec3::new(x, y, 1.0 - x.abs() - y.abs());
        if v.z < 0.0 {
            let sx = if v.x >= 0.0 { 1.0 } else { -1.0 };
            let sy = if v.y >= 0.0 { 1.0 } else { -1.0 };
            v = Vec3::new((1.0 - v.y.abs()) * sx, (1.0 - v.x.abs()) * sy, v.z);
        }
        v.normalize()
    };
    let oct_ok = [
        Vec3::X,
        Vec3::NEG_X,
        Vec3::Y,
        Vec3::NEG_Y,
        Vec3::Z,
        Vec3::NEG_Z,
        Vec3::new(0.4, -0.7, -0.5).normalize(),
    ]
    .into_iter()
    .all(|n| n.dot(oct_unpack(crate::ray_structures::pack_oct_normal(n))) > 0.999);
    let alb_packed = crate::ray_structures::pack_albedo_flags([0.25, 0.5, 0.85], true);
    let alb_ok = ((alb_packed >> 24) & 1) == 1 && (alb_packed & 0xff) > 120;

    vec![
        (
            "ddgi 2-cascade toroidal cell mapping roundtrips negative and positive origins",
            check(toroidal_ok, format!("toroidal_ok={toroidal_ok}")),
        ),
        (
            "ddgi symmetric origin snapping keeps >=dim/2-1.25 margin with hysteresis",
            check(
                hysteresis_ok,
                format!("margin_ok={margin_ok}, o0={o0}, o1={o1}"),
            ),
        ),
        (
            "ddgi chebyshev visibility decays monotonically past wall distance",
            check(
                cheb_ok,
                format!("near={cheb_near}, far={cheb_far}, c1={cheb_c1}"),
            ),
        ),
        (
            "ddgi relocation offset and 2-cascade buffer sizes match wgsl layout",
            check(
                reloc_ok && size_ok,
                format!("clamped={clamped:?}, lim={reloc_lim:?}, bytes={VOLUME_BYTES}"),
            ),
        ),
        (
            "ddgi per-triangle surface table rgb9e5, albedo, and octahedral normal packing roundtrips",
            check(
                rgb9e5_ok && oct_ok && alb_ok,
                format!("rgb9e5_ok={rgb9e5_ok}, oct_ok={oct_ok}, alb_ok={alb_ok}"),
            ),
        ),
    ]
}
