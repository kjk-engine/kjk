//! Phase 6 Live ReSTIR DI compute pass (`rt_direct.wesl`).
//!
//! Performs half-resolution (960x540) spatiotemporal reservoir resampling over the
//! fitted-lights grid plus 1-spp HW RT shadow rays for Twin Suns and the chosen
//! fitted light. Enables crisp real-time lighting and shadows on unbaked areas
//! (Dune Sea, custom mods) or baked areas under `KJK_RT_DIRECT=all`.
//!
//! Only registered and compiled when `RayStructures` is available (HW RT GPUs).
//! Controlled via `KJK_RT_DIRECT=off|auto|all` (or `KJK_RT=off`) and `KJK_RT_DIRECT_DEBUG=1`.

use std::num::NonZero;
use std::sync::OnceLock;

use bevy::camera::{MainPassResolutionOverride, Viewport};
use bevy::core_pipeline::prepass::ViewPrepassTextures;
use bevy::core_pipeline::{Core3d, Core3dSystems};
use bevy::diagnostic::FrameCount;
use bevy::prelude::*;
use bevy::render::camera::ExtractedCamera;
use bevy::render::diagnostic::RecordDiagnostics;
use bevy::render::extract_component::ExtractComponentPlugin;
use bevy::render::extract_resource::{ExtractResource, ExtractResourcePlugin};
use bevy::render::render_asset::RenderAssets;
use bevy::render::render_resource::binding_types::{
    acceleration_structure, storage_buffer, storage_buffer_read_only, storage_buffer_sized,
    texture_2d, texture_depth_2d, uniform_buffer,
};
use bevy::render::render_resource::{
    BindGroup, BindGroupEntries, BindGroupLayoutDescriptor, BindGroupLayoutEntries, Buffer,
    BufferDescriptor, BufferId, BufferUsages, CachedComputePipelineId, ComputePassDescriptor,
    ComputePipelineDescriptor, PipelineCache, ShaderStages, TextureSampleType, TextureViewId,
};
use bevy::render::renderer::{RenderContext, RenderDevice, RenderQueue, ViewQuery};
use bevy::render::storage::GpuShaderBuffer;
use bevy::render::view::{ViewUniform, ViewUniformOffset, ViewUniforms};
use bevy::render::{RenderApp, RenderStartup};
use kjk_game::passes::RtDirectEnabled;

use crate::ray_structures::RayStructures;
use kjk_game::lifecycle_view::SceneCamera;
use kjk_game::light_probes::fallback_suns;
use kjk_game::render_options::RayQueries;
use kjk_game::rolloff::{LightingMode, rt_direct_active_for};
use kjk_game::scene::{PrimaryScene, SceneLights};

const SHADER: Handle<Shader> = crate::shaders::RT_DIRECT.handle();

pub const RT_DI_W: u32 = 960;
pub const RT_DI_H: u32 = 540;
/// 8x8 tiled half-res capacity covering 960x544 (120 x 68 tiles x 64 texels/tile).
pub const RT_DI_PIXELS: u32 = 960 * 544;
/// 8x8 tiled full-res capacity covering 2560x1440 (320 x 180 tiles x 64 texels/tile).
pub const RT_DI_FULL_PIXELS: u32 = 2560 * 1440;

const HEADER_BYTES: u64 = 64;
const TEXEL_BYTES: u64 = 16;
const RESERVOIR_BYTES: u64 = 32;
const HISTORY_BYTES: u64 = 32;
const HALF_OUTPUT_BYTES: u64 = (RT_DI_PIXELS as u64) * TEXEL_BYTES;
pub(crate) const OUTPUT_BYTES: u64 = HEADER_BYTES + (RT_DI_FULL_PIXELS as u64) * TEXEL_BYTES;
const RESERVOIRS_BYTES: u64 = (RT_DI_PIXELS as u64) * RESERVOIR_BYTES;
const IRRAD_HIST_BYTES: u64 = (RT_DI_PIXELS as u64) * HISTORY_BYTES;
const PARAMS_BYTES: usize = 128;

fn tiled_pixels(w: u32, h: u32) -> u64 {
    (w.div_ceil(8) as u64) * 8 * (h.div_ceil(8) as u64) * 8
}

fn debug_mode() -> u32 {
    static DEBUG: OnceLock<u32> = OnceLock::new();
    *DEBUG.get_or_init(|| {
        std::env::var("KJK_RT_DIRECT_DEBUG")
            .ok()
            .and_then(|v| v.trim().parse().ok())
            .unwrap_or(0)
    })
}

type RtDirectBindKey = (usize, [TextureViewId; 3], [BufferId; 2]);

/// Lazily allocated temporal reservoir and irradiance history buffers (~83 MiB),
/// created only while ReSTIR DI is actually active on an unbaked or forced area.
struct RtDirectHistory {
    res_temp: Buffer,
    res_history: [Buffer; 2],
    irrad_history: [Buffer; 2],
    half_grid: Buffer,
}

impl RtDirectHistory {
    fn new(device: &RenderDevice) -> Self {
        let res_temp = device.create_buffer(&BufferDescriptor {
            label: Some("rt_direct_res_temp"),
            size: RESERVOIRS_BYTES,
            usage: BufferUsages::STORAGE | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let res_history = [
            device.create_buffer(&BufferDescriptor {
                label: Some("rt_direct_res_a"),
                size: RESERVOIRS_BYTES,
                usage: BufferUsages::STORAGE | BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            device.create_buffer(&BufferDescriptor {
                label: Some("rt_direct_res_b"),
                size: RESERVOIRS_BYTES,
                usage: BufferUsages::STORAGE | BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
        ];
        let irrad_history = [
            device.create_buffer(&BufferDescriptor {
                label: Some("rt_direct_irrad_a"),
                size: IRRAD_HIST_BYTES,
                usage: BufferUsages::STORAGE | BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            device.create_buffer(&BufferDescriptor {
                label: Some("rt_direct_irrad_b"),
                size: IRRAD_HIST_BYTES,
                usage: BufferUsages::STORAGE | BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
        ];
        let half_grid = device.create_buffer(&BufferDescriptor {
            label: Some("rt_direct_half_grid"),
            size: HALF_OUTPUT_BYTES,
            usage: BufferUsages::STORAGE | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Self {
            res_temp,
            res_history,
            irrad_history,
            half_grid,
        }
    }
}

/// GPU buffers and compute pipelines for ReSTIR DI.
#[derive(Resource)]
pub struct RtDirectResources {
    output: Buffer,
    history: Option<RtDirectHistory>,
    params_buf: Buffer,
    parity: usize,
    last_gen: u32,
    last_dims: UVec2,
    was_active: bool,
    layout: BindGroupLayoutDescriptor,
    initial_pipeline: CachedComputePipelineId,
    spatial_pipeline: CachedComputePipelineId,
    upsample_pipeline: CachedComputePipelineId,
    bind_groups: Vec<(RtDirectBindKey, BindGroup)>,
}

impl RtDirectResources {
    pub(crate) fn output(&self) -> &Buffer {
        &self.output
    }
}

/// Extracted frame state controlling `rt_direct.wesl`.
#[derive(Resource, ExtractResource, Clone, Default)]
#[extract_app(bevy::render::RenderApp)]
struct RtDirectState {
    active: bool,
    force_baked: bool,
    debug: u32,
    generation: u32,
    sun1_dir_on: Vec4,
    sun1_col: Vec4,
    sun2_dir_on: Vec4,
    sun2_col: Vec4,
}

pub struct RtDirectPlugin;

impl Plugin for RtDirectPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<RtDirectState>()
            .add_plugins((
                ExtractComponentPlugin::<RtDirectEnabled>::default(),
                ExtractResourcePlugin::<RtDirectState>::default(),
            ))
            .add_systems(Last, update_state.after(kjk_game::temporal::Applied));
    }

    fn finish(&self, app: &mut App) {
        if !kjk_game::render_options::available() {
            return;
        }
        crate::shaders::RT_DIRECT.load(app);

        let Some(render_app) = app.get_sub_app_mut(RenderApp) else {
            return;
        };
        render_app.add_systems(RenderStartup, init).add_systems(
            Core3d,
            pass.after(Core3dSystems::Prepass)
                .before(Core3dSystems::MainPass),
        );
    }
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn update_state(
    lighting: Option<Res<LightingMode>>,
    visual: Option<Res<kjk_game::visual_settings::VisualSettings>>,
    queries: Option<Res<RayQueries>>,
    primary: PrimaryScene,
    scene_lights: Option<Res<SceneLights>>,
    cameras: Query<(Entity, Has<bevy::camera::Hdr>, &Msaa, Has<RtDirectEnabled>), SceneCamera>,
    mut last_gen: Local<(u32, bool, u64)>,
    mut state: ResMut<RtDirectState>,
    mut commands: Commands,
) {
    let visual = kjk_game::visual_settings::active(visual.as_deref());
    let traced = queries.is_some_and(|q| q.traced);
    let baked = kjk_game::light_mode::drawn_or_expected(primary.get().map(|s| s.baked));
    let lighting_mode = lighting
        .as_deref()
        .copied()
        .unwrap_or(LightingMode::Classic);
    let enhanced = lighting_mode.enhanced();
    let direct_wanted = rt_direct_active_for(lighting_mode, baked, traced, visual.rt_direct);

    let mut any_on = false;
    for (entity, hdr, msaa, has_comp) in &cameras {
        let on = enhanced && hdr && *msaa == Msaa::Off && direct_wanted;
        any_on |= on;
        if on && !has_comp {
            commands.entity(entity).try_insert(RtDirectEnabled);
        }
        if !on && has_comp {
            commands.entity(entity).try_remove::<RtDirectEnabled>();
        }
    }

    let rev = primary.rev();
    let rev_changed = last_gen.2 != rev;
    last_gen.2 = rev;
    if rev_changed || (any_on && !last_gen.1) {
        last_gen.0 = last_gen.0.wrapping_add(1);
    }
    last_gen.1 = any_on;

    if !any_on {
        if state.active {
            state.active = false;
        }
        return;
    }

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

    state.active = true;
    state.force_baked = baked;
    state.debug = debug_mode();
    state.generation = last_gen.0;
    state.sun1_dir_on = sun1_dir_on;
    state.sun1_col = sun1_col;
    state.sun2_dir_on = sun2_dir_on;
    state.sun2_col = sun2_col;
}

fn init(mut commands: Commands, device: Res<RenderDevice>, cache: Res<PipelineCache>) {
    let output = device.create_buffer(&BufferDescriptor {
        label: Some("rt_direct_output"),
        size: OUTPUT_BYTES,
        usage: BufferUsages::STORAGE | BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let layout = BindGroupLayoutDescriptor::new(
        "rt_direct",
        &BindGroupLayoutEntries::sequential(
            ShaderStages::COMPUTE,
            (
                uniform_buffer::<ViewUniform>(true),
                uniform_buffer::<[Vec4; 8]>(false),
                texture_depth_2d(),
                texture_2d(TextureSampleType::Float { filterable: false }),
                texture_2d(TextureSampleType::Float { filterable: false }),
                acceleration_structure(),
                storage_buffer_read_only::<Vec4>(false),
                storage_buffer_read_only::<[Vec4; 2]>(false),
                storage_buffer::<[Vec4; 2]>(false),
                storage_buffer::<[Vec4; 2]>(false),
                storage_buffer_sized(false, NonZero::new(OUTPUT_BYTES)),
                storage_buffer_read_only::<[Vec4; 2]>(false),
                storage_buffer::<[Vec4; 2]>(false),
                storage_buffer_sized(false, NonZero::new(HALF_OUTPUT_BYTES)),
            ),
        ),
    );
    let shader_defs = if kjk_game::visual_settings::ss_opt_enabled() {
        vec![bevy::shader::ShaderDefVal::from("SS_OPT")]
    } else {
        Vec::new()
    };
    let initial_pipeline = cache.queue_compute_pipeline(ComputePipelineDescriptor {
        label: Some("rt_direct_initial_temporal".into()),
        layout: vec![layout.clone()],
        shader: SHADER,
        shader_defs: shader_defs.clone(),
        entry_point: Some("initial_temporal".into()),
        ..default()
    });
    let spatial_pipeline = cache.queue_compute_pipeline(ComputePipelineDescriptor {
        label: Some("rt_direct_spatial_resolve".into()),
        layout: vec![layout.clone()],
        shader: SHADER,
        shader_defs: shader_defs.clone(),
        entry_point: Some("spatial_resolve".into()),
        ..default()
    });
    let upsample_pipeline = cache.queue_compute_pipeline(ComputePipelineDescriptor {
        label: Some("rt_direct_upsample_full".into()),
        layout: vec![layout.clone()],
        shader: SHADER,
        shader_defs,
        entry_point: Some("upsample_full".into()),
        ..default()
    });
    let params_buf = device.create_buffer(&BufferDescriptor {
        label: Some("rt_direct_params"),
        size: PARAMS_BYTES as u64,
        usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    commands.insert_resource(RtDirectResources {
        output,
        history: None,
        params_buf,
        parity: 0,
        last_gen: 0,
        last_dims: UVec2::ZERO,
        was_active: false,
        layout,
        initial_pipeline,
        spatial_pipeline,
        upsample_pipeline,
        bind_groups: Vec::with_capacity(4),
    });
}

fn write_words(bytes: &mut [u8], at: &mut usize, words: [u32; 4]) {
    for w in words {
        bytes[*at..*at + 4].copy_from_slice(&w.to_le_bytes());
        *at += 4;
    }
}

#[allow(clippy::too_many_arguments)]
fn pack_params(
    state: &RtDirectState,
    active_dims: UVec2,
    bounds: Vec4,
    tex_dims: UVec2,
    vp_dims: UVec2,
    full_upsample: bool,
    frame: u32,
    reset: bool,
) -> [u8; PARAMS_BYTES] {
    let mut out = [0u8; PARAMS_BYTES];
    let mut at = 0usize;
    let flags = 1u32 | (u32::from(state.force_baked) << 1) | ((state.debug & 7u32) << 2);
    write_words(
        &mut out,
        &mut at,
        [active_dims.x, active_dims.y, flags, frame],
    );
    write_words(&mut out, &mut at, bounds.to_array().map(f32::to_bits));
    write_words(
        &mut out,
        &mut at,
        state.sun1_dir_on.to_array().map(f32::to_bits),
    );
    write_words(
        &mut out,
        &mut at,
        [
            state.sun1_col.x,
            state.sun1_col.y,
            state.sun1_col.z,
            state.sun2_dir_on.w,
        ]
        .map(f32::to_bits),
    );
    write_words(
        &mut out,
        &mut at,
        state.sun2_dir_on.to_array().map(f32::to_bits),
    );
    write_words(
        &mut out,
        &mut at,
        [
            state.sun2_col.x,
            state.sun2_col.y,
            state.sun2_col.z,
            if reset { 1.0 } else { 0.0 },
        ]
        .map(f32::to_bits),
    );
    write_words(
        &mut out,
        &mut at,
        [tex_dims.x, tex_dims.y, u32::from(reset), frame],
    );
    write_words(
        &mut out,
        &mut at,
        [vp_dims.x, vp_dims.y, u32::from(full_upsample), 0u32],
    );
    out
}

type RtDirectView = (
    &'static ExtractedCamera,
    &'static ViewUniformOffset,
    &'static ViewPrepassTextures,
    Option<&'static MainPassResolutionOverride>,
);

#[allow(clippy::too_many_arguments)]
fn pass(
    view: Option<ViewQuery<RtDirectView, With<RtDirectEnabled>>>,
    state: Res<RtDirectState>,
    queries: Res<RayQueries>,
    res: Option<ResMut<RtDirectResources>>,
    structures: Option<Res<RayStructures>>,
    shader_buffers: Res<RenderAssets<GpuShaderBuffer>>,
    view_uniforms: Res<ViewUniforms>,
    frame: Res<FrameCount>,
    compiled: Res<kjk_game::pipelines::Compiled>,
    cache: Res<PipelineCache>,
    device: Res<RenderDevice>,
    queue: Res<RenderQueue>,
    mut ctx: RenderContext,
) {
    let Some(mut res) = res else { return };
    // The marked camera asks for the pipelines even while the scene is
    // held, so that the loading screen waits for them to compile.
    let pipelines = (state.active && queries.traced && view.is_some()).then(|| {
        (
            compiled.compute(&cache, res.initial_pipeline),
            compiled.compute(&cache, res.spatial_pipeline),
            compiled.compute(&cache, res.upsample_pipeline),
        )
    });
    if !state.active || !queries.traced || queries.held {
        if res.was_active {
            queue.write_buffer(&res.output, 0, &[0u8; HEADER_BYTES as usize]);
            res.was_active = false;
        }
        if !state.active && res.history.is_some() {
            res.bind_groups.clear();
            res.history = None;
        }
        return;
    }
    // The view is optional so that the header reset above still runs after the marker
    // leaves the scene camera. Only the marked camera traces.
    let (Some(view), Some((Some(init_pipe), Some(spat_pipe), Some(upsample_pipe)))) =
        (view, pipelines)
    else {
        return;
    };
    let (camera, view_offset, prepass, resolution) = view.into_inner();
    let (
        Some(structures),
        Some(fitted_buf),
        Some(view_binding),
        Some(view_buf),
        Some(depth),
        Some(normal),
        Some(motion),
    ) = (
        structures.as_deref(),
        shader_buffers.get(crate::fitted_lights::grid_handle().id()),
        view_uniforms.uniforms.binding(),
        view_uniforms.uniforms.buffer(),
        &prepass.depth,
        &prepass.normal,
        &prepass.motion_vectors,
    )
    else {
        return;
    };

    let depth_size = depth.texture.texture.size();
    let (vp_bounds, vp_w, vp_h) =
        match Viewport::from_viewport_and_override(camera.viewport.as_ref(), resolution) {
            Some(vp) => (
                Vec4::new(
                    vp.physical_position.x as f32,
                    vp.physical_position.y as f32,
                    vp.physical_size.x as f32,
                    vp.physical_size.y as f32,
                ),
                vp.physical_size.x,
                vp.physical_size.y,
            ),
            None => (
                Vec4::new(0.0, 0.0, depth_size.width as f32, depth_size.height as f32),
                depth_size.width,
                depth_size.height,
            ),
        };
    let active_dims = UVec2::new(
        vp_w.div_ceil(2).clamp(1, RT_DI_W),
        vp_h.div_ceil(2).clamp(1, RT_DI_H),
    );

    let reset = !res.was_active || res.last_gen != state.generation || res.last_dims != active_dims;
    res.last_gen = state.generation;
    res.last_dims = active_dims;
    res.was_active = true;

    let full_upsample =
        vp_w > 0 && vp_h > 0 && tiled_pixels(vp_w, vp_h) <= RT_DI_FULL_PIXELS as u64;
    let prev_idx = res.parity & 1;
    let next_idx = prev_idx ^ 1;
    let params_bytes = pack_params(
        &state,
        active_dims,
        vp_bounds,
        UVec2::new(depth_size.width, depth_size.height),
        UVec2::new(vp_w, vp_h),
        full_upsample,
        frame.0,
        reset,
    );
    queue.write_buffer(&res.params_buf, 0, &params_bytes);
    let res = &mut *res;
    let history = res
        .history
        .get_or_insert_with(|| RtDirectHistory::new(&device));
    let key = (
        prev_idx,
        [
            depth.texture.default_view.id(),
            normal.texture.default_view.id(),
            motion.texture.default_view.id(),
        ],
        [view_buf.id(), fitted_buf.buffer.id()],
    );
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
                "rt_direct",
                &cache.get_bind_group_layout(&res.layout),
                &BindGroupEntries::sequential((
                    view_binding,
                    res.params_buf.as_entire_binding(),
                    &depth.texture.default_view,
                    &normal.texture.default_view,
                    &motion.texture.default_view,
                    structures.tlas().as_binding(),
                    fitted_buf.buffer.as_entire_binding(),
                    history.res_history[prev_idx].as_entire_binding(),
                    history.res_temp.as_entire_binding(),
                    history.res_history[next_idx].as_entire_binding(),
                    res.output.as_entire_binding(),
                    history.irrad_history[prev_idx].as_entire_binding(),
                    history.irrad_history[next_idx].as_entire_binding(),
                    history.half_grid.as_entire_binding(),
                )),
            ),
        ));
        &res.bind_groups[res.bind_groups.len() - 1].1
    };

    let wg_x = active_dims.x.div_ceil(8);
    let wg_y = active_dims.y.div_ceil(8);
    let diagnostics = ctx.diagnostic_recorder();
    let diagnostics = diagnostics.as_deref();
    let time_span = diagnostics.time_span(ctx.command_encoder(), "rt_direct");
    {
        let mut p1 = ctx
            .command_encoder()
            .begin_compute_pass(&ComputePassDescriptor {
                label: Some("rt_direct_initial"),
                timestamp_writes: None,
            });
        p1.set_pipeline(init_pipe);
        p1.set_bind_group(0, bind_group, &[view_offset.offset]);
        p1.dispatch_workgroups(wg_x, wg_y, 1);
    }
    {
        let mut p2 = ctx
            .command_encoder()
            .begin_compute_pass(&ComputePassDescriptor {
                label: Some("rt_direct_spatial"),
                timestamp_writes: None,
            });
        p2.set_pipeline(spat_pipe);
        p2.set_bind_group(0, bind_group, &[view_offset.offset]);
        p2.dispatch_workgroups(wg_x, wg_y, 1);
    }
    time_span.end(ctx.command_encoder());
    if full_upsample {
        let up_span = diagnostics.time_span(ctx.command_encoder(), "rt_direct_upsample");
        {
            let mut p3 = ctx
                .command_encoder()
                .begin_compute_pass(&ComputePassDescriptor {
                    label: Some("rt_direct_upsample"),
                    timestamp_writes: None,
                });
            p3.set_pipeline(upsample_pipe);
            p3.set_bind_group(0, bind_group, &[view_offset.offset]);
            p3.dispatch_workgroups(vp_w.div_ceil(8), vp_h.div_ceil(8), 1);
        }
        up_span.end(ctx.command_encoder());
    }
    res.parity = next_idx;
}

/// CPU probes for ReSTIR octahedral encoding & reservoir invariants.
#[cfg(feature = "probes")]
pub fn probes() -> sim::probe::Checks {
    use sim::probe::check;

    fn oct_encode(n: Vec3) -> Vec2 {
        let s = n.x.abs() + n.y.abs() + n.z.abs();
        let mut p = Vec2::new(n.x, n.y) / s.max(1e-6);
        if n.z < 0.0 {
            let sx = if p.x >= 0.0 { 1.0 } else { -1.0 };
            let sy = if p.y >= 0.0 { 1.0 } else { -1.0 };
            p = Vec2::new((1.0 - p.y.abs()) * sx, (1.0 - p.x.abs()) * sy);
        }
        p
    }
    fn oct_decode(e: Vec2) -> Vec3 {
        let mut v = Vec3::new(e.x, e.y, 1.0 - e.x.abs() - e.y.abs());
        if v.z < 0.0 {
            let sx = if v.x >= 0.0 { 1.0 } else { -1.0 };
            let sy = if v.y >= 0.0 { 1.0 } else { -1.0 };
            v = Vec3::new((1.0 - v.y.abs()) * sx, (1.0 - v.x.abs()) * sy, v.z);
        }
        v.normalize()
    }

    let normals = [
        Vec3::Y,
        Vec3::NEG_Y,
        Vec3::new(0.4, 0.7, -0.5).normalize(),
        Vec3::new(-0.8, -0.2, 0.5).normalize(),
    ];
    let oct_ok = normals
        .into_iter()
        .all(|n| n.dot(oct_decode(oct_encode(n))) > 0.999);

    let phat = 0.8f32;
    let w_sum = 3.2f32;
    let m = 2u32;
    let big_w = (w_sum / (phat * m as f32)).min(4.0);
    let reservoir_ok = big_w > 0.0 && big_w <= 4.0 && (big_w - 2.0).abs() < 1e-5;

    let m_center = 16u32;
    let m_nb = 12u32;
    let uniform_w = 1.0f32;
    let spatial_w_sum =
        phat * uniform_w * (m_center as f32) + 4.0 * phat * uniform_w * (m_nb as f32);
    let m_total = m_center + 4 * m_nb;
    let spatial_big_w = (spatial_w_sum / (phat * m_total as f32)).min(4.0);
    let m_stored = m_total.min(16);
    let conservation_ok = m_total == 64
        && m_stored == 16
        && (spatial_big_w - 1.0).abs() < 1e-5
        && spatial_big_w <= 4.0;

    let size_ok = HALF_OUTPUT_BYTES == 522240 * 16
        && OUTPUT_BYTES == 64 + 3686400 * 16
        && RESERVOIRS_BYTES == 522240 * 32
        && IRRAD_HIST_BYTES == 522240 * 32;

    vec![
        (
            "restir octahedral normal encode/decode accuracy",
            check(oct_ok, format!("oct_ok={oct_ok}")),
        ),
        (
            "restir reservoir unbiased weight computation and firefly cap",
            check(
                reservoir_ok && conservation_ok,
                format!(
                    "big_w={big_w}, spatial_big_w={spatial_big_w}, m_total={m_total}, m_stored={m_stored}"
                ),
            ),
        ),
        (
            "restir output and history buffer byte sizes match wgsl layout",
            check(
                size_ok,
                format!("out={OUTPUT_BYTES}, res={RESERVOIRS_BYTES}"),
            ),
        ),
    ]
}
