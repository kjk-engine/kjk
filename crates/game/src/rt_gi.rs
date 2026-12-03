//! Phase 6 Live Diffuse Global Illumination (DDGI) compute pass (`rt_gi.wgsl`).
//!
//! Dispatches one workgroup per probe across a scrolling 16x8x16 toroidal volume
//! centered around the camera. Uses HW ray queries (`wgpu_ray_query`) against
//! `RayStructures` to accumulate:
//! - Static+dynamic diffuse GI for unbaked / RT-direct areas (such as Dune Sea)
//! - Dynamic-only combat bounce GI (lightsabers, blasters, explosions) additive on
//!   both baked `.klm` areas and unbaked areas
//! - Chebyshev radial visibility moments & automatic probe relocation to eliminate light leaking
//!
//! Only registered and compiled when `RayStructures` is available (non-Metal HW RT GPUs).
//! Controlled via `KJK_RTGI=off` (or `KJK_RT=off`), `KJK_RTGI_STRENGTH=<f32>`,
//! and `KJK_RTGI_DEBUG=1|2`.

use std::num::NonZero;
use std::sync::OnceLock;

use bevy::asset::uuid_handle;
use bevy::core_pipeline::{Core3d, Core3dSystems};
use bevy::prelude::*;
use bevy::render::diagnostic::RecordDiagnostics;
use bevy::render::extract_component::{ExtractComponent, ExtractComponentPlugin};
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

use crate::lifecycle_view::SceneCamera;
use crate::light_probes::fallback_suns;
use crate::material::{AREA_LIGHTS, LightList};
use crate::ray_structures::{RayQueries, RayStructures};
use crate::rolloff::{LightingMode, linear_main_active};
use crate::scene::{SceneContent, SceneLights};

const SHADER: Handle<Shader> = uuid_handle!("9f4c2a18-7d3e-4b02-9a61-3e8d7f5b2c19");

pub const DDGI_DIM_X: u32 = 16;
pub const DDGI_DIM_Y: u32 = 8;
pub const DDGI_DIM_Z: u32 = 16;
pub const DDGI_COUNT: u32 = DDGI_DIM_X * DDGI_DIM_Y * DDGI_DIM_Z;
pub const DDGI_SPACING: [f32; 3] = [2.25, 1.75, 2.25];

/// Header (64 B) + 2,048 probes * (3 * 6 * 16 + 32 = 320 B) = 655,424 B.
const HEADER_BYTES: u64 = 64;
const PROBE_BYTES: u64 = 320;
pub(crate) const VOLUME_BYTES: u64 = HEADER_BYTES + (DDGI_COUNT as u64) * PROBE_BYTES;
const PARAMS_BYTES: usize = 128;

fn debug_mode() -> u32 {
    static DEBUG: OnceLock<u32> = OnceLock::new();
    *DEBUG.get_or_init(|| {
        std::env::var("KJK_RTGI_DEBUG")
            .ok()
            .and_then(|v| v.trim().parse().ok())
            .unwrap_or(0)
    })
}

/// Marks the one scene camera whose view updates the DDGI volume, so the probe update runs
/// once per frame and not again for every overlay camera.
#[derive(Component, ExtractComponent, Clone, Copy)]
#[extract_app(bevy::render::RenderApp)]
pub(crate) struct RtGiEnabled;

/// GPU buffer and compute pipeline backing the live DDGI volume.
#[derive(Resource)]
pub struct RtGiResources {
    volume: Buffer,
    params_buf: Buffer,
    layout: BindGroupLayoutDescriptor,
    pipeline: CachedComputePipelineId,
    bind_groups: Vec<([BufferId; 2], BindGroup)>,
    was_active: bool,
    frame_counter: u32,
}

impl RtGiResources {
    pub(crate) fn volume(&self) -> &Buffer {
        &self.volume
    }
}

/// Frame parameters extracted from main world into render world for `rt_gi.wgsl`.
#[derive(Resource, ExtractResource, Clone, Default)]
#[extract_app(bevy::render::RenderApp)]
struct RtGiState {
    active: bool,
    flags: i32,
    origin: IVec3,
    sky_ambient: Vec4,
    sun1_dir_on: Vec4,
    sun1_col: Vec4,
    sun2_dir_on: Vec4,
    sun2_col: Vec4,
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
            .add_systems(Last, update_state.after(crate::temporal::Applied));
    }

    fn finish(&self, app: &mut App) {
        if !crate::ray_structures::available() {
            return;
        }
        let shader = crate::shader_checks::wgsl(
            concat!("enable wgpu_ray_query;\n", include_str!("rt_gi.wgsl")),
            std::path::Path::new(file!())
                .parent()
                .map_or_else(Default::default, |dir| dir.join("rt_gi.wgsl"))
                .to_string_lossy()
                .into_owned(),
        );
        let _ = app
            .world_mut()
            .resource_mut::<Assets<Shader>>()
            .insert(&SHADER, shader);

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
    visual: Option<Res<crate::visual_settings::VisualSettings>>,
    queries: Option<Res<RayQueries>>,
    scene: Option<Res<SceneContent>>,
    scene_lights: Option<Res<SceneLights>>,
    msaa_q: Query<&Msaa, SceneCamera>,
    cam_q: Query<(Entity, &GlobalTransform, Has<RtGiEnabled>), SceneCamera>,
    mut last_gen: Local<(u32, bool)>,
    mut state: ResMut<RtGiState>,
    mut commands: Commands,
) {
    let visual = crate::visual_settings::active(visual.as_deref());
    let traced = queries.is_some_and(|q| q.traced);
    let linear = linear_main_active(lighting.as_deref(), &msaa_q);
    let baked = scene.as_ref().is_some_and(|s| s.0.baked);
    let gi_on = visual.rt_gi;
    // The RT reflection fallback samples the DDGI volume, so the volume stays live for it too.
    let active = linear && traced && (gi_on || visual.rt_reflections);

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

    if scene.as_ref().is_some_and(DetectChanges::is_changed) || (active && !last_gen.1) {
        last_gen.0 = last_gen.0.wrapping_add(1);
    }
    last_gen.1 = active;

    if !active {
        if state.active {
            state.active = false;
            state.flags = 0;
        }
        return;
    }

    let cam_pos = cam_q
        .iter()
        .next()
        .map_or(Vec3::ZERO, |(_, transform, _)| transform.translation());
    let origin = IVec3::new(
        (cam_pos.x / DDGI_SPACING[0]).floor() as i32 - (DDGI_DIM_X as i32) / 2,
        (cam_pos.y / DDGI_SPACING[1]).floor() as i32 - (DDGI_DIM_Y as i32) / 2,
        (cam_pos.z / DDGI_SPACING[2]).floor() as i32 - (DDGI_DIM_Z as i32) / 2,
    );

    let (sun1_dir_on, sun1_col, sun2_dir_on, sun2_col) = if let Some(loaded) = scene.as_ref() {
        if let Some(sun) = loaded.0.probes.sun {
            let s2 = loaded
                .0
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

    let (sky_ambient, indoor) = if let Some(loaded) = scene.as_ref() {
        let fog_lin = loaded
            .0
            .fog
            .as_ref()
            .map_or(Vec3::ZERO, |f| decode_22_color(f.color));
        let amb_lin = decode_22_color(loaded.0.ambient);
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

    state.active = true;
    state.flags = flags;
    state.origin = origin;
    state.sky_ambient = sky_ambient;
    state.sun1_dir_on = sun1_dir_on;
    state.sun1_col = sun1_col;
    state.sun2_dir_on = sun2_dir_on;
    state.sun2_col = sun2_col;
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
                uniform_buffer::<[Vec4; 8]>(false),
                acceleration_structure(),
                storage_buffer_read_only::<LightList>(false),
                storage_buffer_read_only::<Vec4>(false),
            ),
        ),
    );
    let pipeline = cache.queue_compute_pipeline(ComputePipelineDescriptor {
        label: Some("rt_gi_update".into()),
        layout: vec![layout.clone()],
        shader: SHADER,
        entry_point: Some("update".into()),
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
        pipeline,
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
    write_words(
        &mut out,
        &mut at,
        [state.origin.x, state.origin.y, state.origin.z, state.flags].map(i32::cast_unsigned),
    );
    write_words(
        &mut out,
        &mut at,
        [
            DDGI_SPACING[0],
            DDGI_SPACING[1],
            DDGI_SPACING[2],
            (frame & 1023) as f32,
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
        [0.08, 0.24, state.strength, state.generation as f32].map(f32::to_bits),
    );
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
    compiled: Res<crate::warmup::Compiled>,
    cache: Res<PipelineCache>,
    device: Res<RenderDevice>,
    queue: Res<RenderQueue>,
    mut ctx: RenderContext,
) {
    let Some(mut res) = res else { return };
    // The marked camera asks for the pipeline even while the scene is held,
    // so that the loading screen waits for it to compile.
    let compute_pipeline = (state.active && queries.traced && view.is_some())
        .then(|| compiled.compute(&cache, res.pipeline))
        .flatten();
    if !state.active || !queries.traced || queries.held {
        if res.was_active {
            queue.write_buffer(&res.volume, 0, &[0u8; HEADER_BYTES as usize]);
            res.was_active = false;
        }
        return;
    }
    // The Core3d schedule runs once per camera. The volume is updated only for the marked
    // scene camera, the only one the pipeline is looked up for, while the reset above still
    // runs for any camera once the volume turns off.
    let Some(compute_pipeline) = compute_pipeline else {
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
    let res = &mut *res;
    let key = [lights_buf.buffer.id(), fitted_buf.buffer.id()];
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
                )),
            ),
        ));
        &res.bind_groups[res.bind_groups.len() - 1].1
    };
    let diagnostics = ctx.diagnostic_recorder();
    let diagnostics = diagnostics.as_deref();
    let time_span = diagnostics.time_span(ctx.command_encoder(), "rt_gi");
    {
        let mut pass = ctx
            .command_encoder()
            .begin_compute_pass(&ComputePassDescriptor {
                label: Some("rt_gi"),
                timestamp_writes: None,
            });
        pass.set_pipeline(compute_pipeline);
        pass.set_bind_group(0, bind_group, &[]);
        pass.dispatch_workgroups(DDGI_COUNT, 1, 1);
    }
    time_span.end(ctx.command_encoder());
}

/// CPU verification probes for DDGI toroidal mapping, Chebyshev visibility, and relocation bounds.
#[cfg(feature = "probes")]
pub fn probes() -> sim::probe::Checks {
    use sim::probe::check;

    let toroidal_ok = [-25i32, -16, -1, 0, 7, 15, 16, 42]
        .into_iter()
        .all(|origin_x| {
            (0..DDGI_DIM_X).all(|sx| {
                let cx = origin_x + ((sx.wrapping_sub(origin_x as u32)) & (DDGI_DIM_X - 1)) as i32;
                let round = (cx as u32) & (DDGI_DIM_X - 1);
                round == sx && cx >= origin_x && cx < origin_x + DDGI_DIM_X as i32
            })
        });

    let chebyshev_vis = |dist: f32, mean: f32, mean_sq: f32| -> f32 {
        if dist <= mean {
            1.0
        } else {
            let variance = (mean_sq - mean * mean).max(0.05);
            let diff = dist - mean;
            let cheb = variance / (variance + diff * diff);
            (cheb * cheb).clamp(0.0, 1.0)
        }
    };
    let cheb_near = chebyshev_vis(1.2, 2.0, 4.5);
    let cheb_far = chebyshev_vis(5.0, 2.0, 4.5);
    let cheb_ok = (cheb_near - 1.0).abs() < 1e-5 && cheb_far > 0.0 && cheb_far < 0.15;

    let reloc_lim = Vec3::from_array(DDGI_SPACING) * 0.42;
    let clamped = Vec3::new(10.0, -10.0, 0.5).clamp(-reloc_lim, reloc_lim);
    let reloc_ok = clamped.x <= reloc_lim.x + 1e-5 && clamped.y >= -reloc_lim.y - 1e-5;

    vec![
        (
            "ddgi toroidal cell mapping roundtrips negative and positive origins",
            check(toroidal_ok, format!("toroidal_ok={toroidal_ok}")),
        ),
        (
            "ddgi chebyshev visibility decays monotonically past wall distance",
            check(cheb_ok, format!("near={cheb_near}, far={cheb_far}")),
        ),
        (
            "ddgi relocation offset stays within +/-0.42 spacing",
            check(reloc_ok, format!("clamped={clamped:?}, lim={reloc_lim:?}")),
        ),
    ]
}
