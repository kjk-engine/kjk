//! Full-resolution compute pass for Ultra RT shadow rays (`shadow_rays.wesl`),
//! paired with a hardware depth-tested `R32Uint` surface-ID prepass target.
//!
//! Runs after `early prepass` and before `main_opaque_pass_3d` at `@workgroup_size(8, 8, 1)`.
//! Moving `rayQuery` out of the main opaque fragment shader into compute lets RADV RDNA 2
//! keep the BVH traversal stack in on-chip LDS (`0 B` VRAM scratch) at 2-3x higher occupancy,
//! while allowing `odyssey.wesl` to compile without `enable wgpu_ray_query;` (`0 B` scratch).
//!
//! Controlled via `KJK_COMPUTE_SHADOW_RAYS=off` (default on when HW RT is available).

use std::num::NonZero;

use bevy::camera::{CameraUpdateSystems, MainPassResolutionOverride, Viewport};
use bevy::core_pipeline::prepass::background_motion_vectors::{
    BackgroundMotionVectorsBindGroup, BackgroundMotionVectorsPipelineId,
};
use bevy::core_pipeline::prepass::node::{early_prepass, late_prepass};
use bevy::core_pipeline::prepass::{
    AlphaMask3dPrepass, DeferredPrepass, MotionVectorPrepass, NormalPrepass, Opaque3dPrepass,
    PreviousViewUniformOffset, ViewPrepassTextures,
};
use bevy::core_pipeline::{Core3d, Core3dSystems};
use bevy::diagnostic::FrameCount;
use bevy::ecs::schedule::ScheduleCleanupPolicy;
use bevy::pbr::{ScreenSpaceAmbientOcclusion, early_prepass_build_indirect_parameters};
use bevy::prelude::*;
use bevy::render::camera::ExtractedCamera;
use bevy::render::diagnostic::RecordDiagnostics;
use bevy::render::extract_component::{ExtractComponent, ExtractComponentPlugin};
use bevy::render::extract_resource::{ExtractResource, ExtractResourcePlugin};
use bevy::render::render_asset::RenderAssets;
use bevy::render::render_phase::ViewBinnedRenderPhases;
use bevy::render::render_resource::binding_types::{
    acceleration_structure, storage_buffer_read_only_sized, storage_buffer_sized, texture_2d,
    texture_depth_2d, uniform_buffer,
};
use bevy::render::render_resource::{
    BindGroup, BindGroupEntries, BindGroupLayoutDescriptor, BindGroupLayoutEntries, Buffer,
    BufferDescriptor, BufferId, BufferUsages, CachedComputePipelineId, ComputePassDescriptor,
    ComputePipelineDescriptor, Extent3d, LoadOp, Operations, PipelineCache,
    RenderPassColorAttachment, RenderPassDescriptor, ShaderStages, StoreOp, TextureDescriptor,
    TextureDimension, TextureFormat, TextureSampleType, TextureUsages, TextureViewId,
};
use bevy::render::renderer::{RenderContext, RenderDevice, RenderQueue, ViewQuery};
use bevy::render::storage::GpuShaderBuffer;
use bevy::render::texture::{CachedTexture, TextureCache};
use bevy::render::view::{
    ExtractedView, ViewDepthStencilTexture, ViewUniform, ViewUniformOffset, ViewUniforms,
};
use bevy::render::{Render, RenderApp, RenderStartup, RenderSystems};

use crate::material::OdysseyMaterial;
use crate::ray_structures::RayStructures;
use crate::rt_gi::RtGiResources;
use kjk_game::lifecycle_view::SceneCamera;
use kjk_game::light_probes::AREA_PROBES;
use kjk_game::lights::{AREA_LIGHTS, AreaLights};
use kjk_game::prepasses::{DeclarePrepassNeeds, DepthCoverage, Need, PrepassNeeds};
use kjk_game::render_options::{
    RayQueries, compute_shadow_rays_active_for, compute_shadow_rays_enabled, rt_gi_enabled,
};
use kjk_game::rolloff::{LightingMode, rt_direct_active_for};
use kjk_game::scene::ActiveScenes;
use kjk_game::shadows::{AREA_BOXES, AREA_SHADOWS, shadow_debug_active};

const SHADER: Handle<Shader> = crate::shaders::SHADOW_RAYS.handle();

const HEADER_BYTES: u64 = 32;
const PIXEL_BYTES: u64 = 16;
const PARAMS_BYTES: usize = 64;
/// Minimum binding size for `ShadowRaysOut` (32 B header + 1 pixel).
pub(crate) const MIN_OUTPUT_BYTES: u64 = HEADER_BYTES + PIXEL_BYTES;

/// Consecutive inactive frames before releasing the dynamic shadow-ray buffers back to
/// their minimal dummy size (avoids thrashing across brief area loads / pauses while
/// freeing 4K VRAM when Ultra shadows or combat end).
const IDLE_SHRINK_FRAMES: u32 = 120;

fn tiled_pixels(w: u32, h: u32) -> u64 {
    (w.div_ceil(8) as u64) * 8 * (h.div_ceil(8) as u64) * 8
}

/// Grows tiled pixel capacity geometrically (~1.25x, aligned to 64-pixel tiles) so
/// drag-resizing a window reallocates at most once or twice instead of every frame.
/// On initial allocation (`current == 0`), allocates the exact required size.
fn grow_capacity(current: u64, needed: u64) -> u64 {
    if current == 0 {
        needed
    } else {
        needed.max(current.saturating_add(current / 4)).div_ceil(64) * 64
    }
}

/// Marks the single scene camera that drives the pre-main-pass compute shadow rays.
#[derive(Component, ExtractComponent, Clone, Copy)]
#[extract_app(bevy::render::RenderApp)]
struct ShadowRaysEnabled;

/// Per-view hardware depth-tested `R32Uint` surface-ID prepass attachment.
#[derive(Component)]
struct ViewShadowSurfaceId(CachedTexture);

type ShadowRaysBindKey = ([TextureViewId; 3], [BufferId; 9]);

/// GPU buffers and compute pipelines for full-res RT shadow rays.
#[derive(Resource)]
pub struct ShadowRaysResources {
    output: Buffer,
    output_pixels: u64,
    near_cache: Buffer,
    near_cache_pixels: u64,
    near_cache_idle_frames: u32,
    params_buf: Buffer,
    was_active: bool,
    layout: BindGroupLayoutDescriptor,
    env_pipeline: CachedComputePipelineId,
    combat_pipeline: CachedComputePipelineId,
    bind_groups: Vec<(ShadowRaysBindKey, BindGroup)>,
}

impl ShadowRaysResources {
    pub(crate) fn output(&self) -> &Buffer {
        &self.output
    }
}

/// Extracted frame state controlling `shadow_rays.wesl`.
#[derive(Resource, ExtractResource, Clone, Default)]
#[extract_app(bevy::render::RenderApp)]
struct ShadowRaysState {
    active: bool,
    has_combat: bool,
    rt_direct_on: bool,
    rt_gi_on: bool,
    contact_kept: f32,
}

/// Required tiled pixel capacity for `ShadowRaysResources::output`, updated in
/// `PostUpdate` before `AssetEventSystems` so touched `OdysseyMaterial` bind
/// groups rebind the resized buffer on the exact same render frame.
#[derive(Resource, ExtractResource, Clone, Copy, Default)]
#[extract_app(bevy::render::RenderApp)]
struct ShadowRaysCapacity(u64);

pub struct ShadowRaysPlugin;

impl Plugin for ShadowRaysPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<ShadowRaysState>()
            .init_resource::<ShadowRaysCapacity>()
            .add_plugins((
                ExtractComponentPlugin::<ShadowRaysEnabled>::default(),
                ExtractResourcePlugin::<ShadowRaysState>::default(),
                ExtractResourcePlugin::<ShadowRaysCapacity>::default(),
            ))
            .add_systems(
                PostUpdate,
                sync_output_capacity
                    .after(CameraUpdateSystems)
                    .after(bevy::transform::TransformSystems::Propagate)
                    .before(bevy::asset::AssetEventSystems),
            )
            .add_systems(
                Last,
                mark_prepass_needs
                    .in_set(DeclarePrepassNeeds)
                    .after(kjk_game::temporal::Applied),
            )
            .add_systems(Last, update_state.after(kjk_game::temporal::Applied));
    }

    fn finish(&self, app: &mut App) {
        if !kjk_game::render_options::available() {
            return;
        }
        crate::shaders::SHADOW_RAYS.load(app);

        let Some(render_app) = app.get_sub_app_mut(RenderApp) else {
            return;
        };
        // `OdysseyMaterial::as_bind_group` binds the output buffer on every card
        // with ray queries, so the buffer is made even when the pass is off.
        // Without it no material is ever ready, and the world draws black.
        render_app.add_systems(RenderStartup, init);
        if !compute_shadow_rays_enabled() {
            return;
        }
        render_app
            // `ensure_output_buffer` reads the capacity from the first frame.
            // Without a copy here, extraction adds the resource through
            // commands, and Bevy applies those commands in the same set as
            // `ensure_output_buffer`, in no fixed order, so the first frame
            // could panic. With the copy, extraction updates it in place.
            .init_resource::<ShadowRaysCapacity>()
            .add_systems(
                Render,
                ensure_output_buffer.in_set(RenderSystems::ExtractCommands),
            )
            .add_systems(
                Render,
                prepare_surface_id.in_set(RenderSystems::PrepareResources),
            )
            .add_systems(
                Core3d,
                // Place strictly AFTER the (now-empty) `early_prepass` set so every
                // system ordered `.before(early_prepass)` (`allocate_uniforms`,
                // `unpack_bins`, `early_gpu_preprocess`,
                // `early_prepass_build_indirect_parameters`, `cluster_on_gpu`) runs
                // before us, while still running before `late_prepass` and `pass`.
                prepass_with_surface_id
                    .in_set(Core3dSystems::Prepass)
                    .after(early_prepass)
                    .after(early_prepass_build_indirect_parameters)
                    .before(late_prepass),
            )
            .add_systems(
                Core3d,
                pass.after(Core3dSystems::Prepass)
                    .before(Core3dSystems::MainPass),
            );
        // Replace Bevy's `early_prepass` with `prepass_with_surface_id` (matching
        // `detail_normals`'s pattern for `main_opaque_pass_3d`) so every 1-sample
        // normal+motion prepass view writes `R32Uint` surface IDs with hardware depth.
        // `RemoveSystemsOnly` keeps `early_prepass` as an empty set whose incoming
        // `.before(early_prepass)` edges still order GPU preprocessing before us.
        if let Err(error) = render_app.remove_systems_in_set(
            Core3d,
            early_prepass,
            ScheduleCleanupPolicy::RemoveSystemsOnly,
        ) {
            error!("Could not replace Bevy's early prepass for compute shadow rays: {error:?}");
        }
    }
}

/// Declares full depth and normal prepass needs whenever compute shadow rays
/// want to run, ensuring `NormalPrepass` is present even in Custom visual presets
/// where AO, SSR, RT GI, and RT Direct are all turned off.
fn mark_prepass_needs(
    lighting: Option<Res<LightingMode>>,
    queries: Option<Res<RayQueries>>,
    mut needs: ResMut<PrepassNeeds>,
) {
    let traced = queries.is_some_and(|q| q.traced);
    let enhanced = lighting.is_some_and(|m| m.enhanced());
    if kjk_game::render_options::available()
        && traced
        && enhanced
        && compute_shadow_rays_enabled()
        && !kjk_game::light_mode::in_shaders()
        && !shadow_debug_active()
    {
        needs.declare(
            "shadow_rays",
            Need {
                depth: DepthCoverage::Full,
                normals: true,
                motion: false,
            },
        );
    }
}

#[allow(clippy::type_complexity)]
fn sync_output_capacity(
    lighting: Option<Res<LightingMode>>,
    queries: Option<Res<RayQueries>>,
    cameras: Query<
        (
            &Camera,
            Option<&MainPassResolutionOverride>,
            Has<bevy::camera::Hdr>,
            &Msaa,
        ),
        SceneCamera,
    >,
    mut capacity: ResMut<ShadowRaysCapacity>,
    mut idle_frames: Local<u32>,
    mut materials: ResMut<Assets<OdysseyMaterial>>,
) {
    let mut needed = 0u64;
    let traced = queries.is_some_and(|q| q.traced);
    let enhanced = lighting.is_some_and(|m| m.enhanced());
    let fitted = kjk_game::light_mode::in_shaders();
    let shadow_debug = shadow_debug_active();
    // Match `update_state`'s single active scene camera.
    for (camera, resolution, hdr, msaa) in &cameras {
        if compute_shadow_rays_active_for(
            traced,
            enhanced,
            fitted,
            shadow_debug,
            hdr,
            *msaa == Msaa::Off,
        ) {
            let size = resolution
                .map(|r| r.0)
                .or_else(|| camera.physical_viewport_size())
                .unwrap_or(UVec2::new(1280, 800));
            needed = tiled_pixels(size.x, size.y);
            break;
        }
    }
    if needed > 0 {
        *idle_frames = 0;
        if needed > capacity.0 {
            capacity.0 = grow_capacity(capacity.0, needed);
            // Touch materials before `AssetEventSystems` so `OdysseyMaterial::as_bind_group`
            // rebinds the resized `ShadowRaysResources::output` buffer on this exact frame.
            for (_, _) in materials.iter_mut() {}
        }
    } else if capacity.0 > 0 {
        *idle_frames = idle_frames.saturating_add(1);
        if *idle_frames >= IDLE_SHRINK_FRAMES {
            capacity.0 = 0;
            *idle_frames = 0;
            for (_, _) in materials.iter_mut() {}
        }
    }
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn update_state(
    lighting: Option<Res<LightingMode>>,
    visual: Option<Res<kjk_game::visual_settings::VisualSettings>>,
    queries: Option<Res<RayQueries>>,
    scenes: Option<Res<ActiveScenes>>,
    area_lights: Option<Res<AreaLights>>,
    cameras: Query<
        (
            Entity,
            Has<bevy::camera::Hdr>,
            &Msaa,
            Has<ScreenSpaceAmbientOcclusion>,
            Has<ShadowRaysEnabled>,
        ),
        SceneCamera,
    >,
    mut state: ResMut<ShadowRaysState>,
    mut commands: Commands,
) {
    let visual = kjk_game::visual_settings::active(visual.as_deref());
    let traced = queries.is_some_and(|q| q.traced);
    let baked = scenes
        .as_deref()
        .and_then(ActiveScenes::primary)
        .is_some_and(|s| s.baked);
    let lighting_mode = lighting
        .as_deref()
        .copied()
        .unwrap_or(LightingMode::Classic);
    let enhanced = lighting_mode.enhanced();
    let fitted = kjk_game::light_mode::in_shaders();
    let shadow_debug = shadow_debug_active();

    // Only one scene camera drives the shared `output` / `params_buf` per frame.
    let mut any_on = false;
    let mut active_ssao = false;
    for (entity, hdr, msaa, has_ssao, has_comp) in &cameras {
        let on = !any_on
            && compute_shadow_rays_active_for(
                traced,
                enhanced,
                fitted,
                shadow_debug,
                hdr,
                *msaa == Msaa::Off,
            );
        if on {
            any_on = true;
            active_ssao = has_ssao;
        }
        if on && !has_comp {
            commands.entity(entity).try_insert(ShadowRaysEnabled);
        }
        if !on && has_comp {
            commands.entity(entity).try_remove::<ShadowRaysEnabled>();
        }
    }

    state.active = any_on;
    state.has_combat = any_on
        && area_lights
            .as_deref()
            .is_some_and(|a| a.0.light_masks.x != 0);
    state.rt_direct_on =
        any_on && rt_direct_active_for(lighting_mode, baked, traced, visual.rt_direct);
    state.rt_gi_on = any_on && rt_gi_enabled() && visual.rt_gi;
    state.contact_kept = if active_ssao {
        kjk_game::ambient_occlusion::contact_share()
    } else {
        1.0
    };
}

fn init(mut commands: Commands, device: Res<RenderDevice>, cache: Res<PipelineCache>) {
    // Start with a 48-byte dummy buffer (`output_pixels = 0`) so 0 MiB is allocated
    // when compute shadow rays are off; `ensure_output_buffer` resizes on demand.
    let output = device.create_buffer(&BufferDescriptor {
        label: Some("shadow_rays_output_dummy"),
        size: MIN_OUTPUT_BYTES,
        usage: BufferUsages::STORAGE | BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let near_cache = device.create_buffer(&BufferDescriptor {
        label: Some("shadow_rays_near_cache_dummy"),
        size: 8,
        usage: BufferUsages::STORAGE,
        mapped_at_creation: false,
    });
    let params_buf = device.create_buffer(&BufferDescriptor {
        label: Some("shadow_rays_params"),
        size: PARAMS_BYTES as u64,
        usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let layout = BindGroupLayoutDescriptor::new(
        "shadow_rays",
        &BindGroupLayoutEntries::sequential(
            ShaderStages::COMPUTE,
            (
                uniform_buffer::<ViewUniform>(true),
                uniform_buffer::<[Vec4; 4]>(false),
                texture_depth_2d(),
                texture_2d(TextureSampleType::Float { filterable: false }),
                texture_2d(TextureSampleType::Uint),
                acceleration_structure(),
                storage_buffer_read_only_sized(false, None),
                storage_buffer_read_only_sized(false, None),
                storage_buffer_read_only_sized(false, None),
                storage_buffer_read_only_sized(false, None),
                storage_buffer_read_only_sized(false, None),
                storage_buffer_read_only_sized(false, None),
                storage_buffer_sized(false, NonZero::new(MIN_OUTPUT_BYTES)),
                storage_buffer_sized(false, None),
            ),
        ),
    );
    let env_pipeline = cache.queue_compute_pipeline(ComputePipelineDescriptor {
        label: Some("shadow_rays_env_compute".into()),
        layout: vec![layout.clone()],
        shader: SHADER,
        shader_defs: Vec::new(),
        entry_point: Some("main_env".into()),
        ..default()
    });
    let combat_pipeline = cache.queue_compute_pipeline(ComputePipelineDescriptor {
        label: Some("shadow_rays_combat_compute".into()),
        layout: vec![layout.clone()],
        shader: SHADER,
        shader_defs: Vec::new(),
        entry_point: Some("main_combat".into()),
        ..default()
    });
    commands.insert_resource(ShadowRaysResources {
        output,
        output_pixels: 0,
        near_cache,
        near_cache_pixels: 0,
        near_cache_idle_frames: 0,
        params_buf,
        was_active: false,
        layout,
        env_pipeline,
        combat_pipeline,
        bind_groups: Vec::with_capacity(4),
    });
}

/// Resizes `ShadowRaysResources::output` before `PrepareAssets` runs
/// `OdysseyMaterial::as_bind_group`, so any resolution (including 4K+ / ultrawide)
/// works without a fixed pixel cap and releases VRAM back to 48 B when inactive.
fn ensure_output_buffer(
    capacity: Res<ShadowRaysCapacity>,
    res: Option<ResMut<ShadowRaysResources>>,
    device: Res<RenderDevice>,
    queue: Res<RenderQueue>,
) {
    let Some(mut res) = res else { return };
    if capacity.0 != res.output_pixels {
        // Clear the old buffer's header so any un-refreshed bind group reads invalid.
        queue.write_buffer(&res.output, 0, &[0u8; HEADER_BYTES as usize]);
        let (label, bytes) = if capacity.0 == 0 {
            ("shadow_rays_output_dummy", MIN_OUTPUT_BYTES)
        } else {
            (
                "shadow_rays_output",
                HEADER_BYTES + capacity.0 * PIXEL_BYTES,
            )
        };
        res.output = device.create_buffer(&BufferDescriptor {
            label: Some(label),
            size: bytes,
            usage: BufferUsages::STORAGE | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        res.output_pixels = capacity.0;
        res.was_active = false;
        res.bind_groups.clear();
    }
}

/// Allocates the per-view `R32Uint` surface-ID prepass target for every 1-sample
/// view with both `NormalPrepass` and `MotionVectorPrepass` (matching
/// `detail_normals::takes_prepass_surface_id`).
#[allow(clippy::type_complexity)]
fn prepare_surface_id(
    mut commands: Commands,
    mut textures: ResMut<TextureCache>,
    device: Res<RenderDevice>,
    views: Query<
        (
            Entity,
            &ViewDepthStencilTexture,
            Has<NormalPrepass>,
            Has<MotionVectorPrepass>,
            Has<DeferredPrepass>,
        ),
        With<ExtractedView>,
    >,
) {
    for (entity, depth, normal, motion, deferred) in &views {
        if !normal || !motion || deferred || depth.texture().sample_count() != 1 {
            commands.entity(entity).remove::<ViewShadowSurfaceId>();
            continue;
        }
        let size = depth.texture().size();
        let tex = textures.get(
            &device,
            TextureDescriptor {
                label: Some("shadow_rays_surface_id"),
                size: Extent3d {
                    width: size.width,
                    height: size.height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: TextureDimension::D2,
                format: TextureFormat::R32Uint,
                usage: TextureUsages::RENDER_ATTACHMENT | TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            },
        );
        commands.entity(entity).insert(ViewShadowSurfaceId(tex));
    }
}

type PrepassSurfaceIdView = (
    (
        &'static ExtractedCamera,
        &'static ExtractedView,
        &'static ViewDepthStencilTexture,
        &'static ViewPrepassTextures,
        &'static ViewUniformOffset,
    ),
    (
        Option<&'static DeferredPrepass>,
        Option<&'static BackgroundMotionVectorsPipelineId>,
        Option<&'static BackgroundMotionVectorsBindGroup>,
        Option<&'static PreviousViewUniformOffset>,
        Option<&'static MainPassResolutionOverride>,
    ),
    (Option<&'static ViewShadowSurfaceId>, Has<ShadowRaysEnabled>),
);

/// Bevy 0.20.1's `early_prepass`, with an `R32Uint` surface-ID color attachment
/// at slot 2 for 1-sample normal+motion prepass views so `odyssey_prepass.wesl`
/// writes hardware depth-tested surface metadata with full Early-Z preserved.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn prepass_with_surface_id(
    world: &World,
    view: ViewQuery<PrepassSurfaceIdView>,
    opaque_prepass_phases: Res<ViewBinnedRenderPhases<Opaque3dPrepass>>,
    alpha_mask_prepass_phases: Res<ViewBinnedRenderPhases<AlphaMask3dPrepass>>,
    state: Res<ShadowRaysState>,
    queries: Res<RayQueries>,
    pipeline_cache: Res<PipelineCache>,
    mut ctx: RenderContext,
) {
    let view_entity = view.entity();
    let (
        (camera, extracted_view, view_depth_texture, view_prepass_textures, view_uniform_offset),
        (
            deferred_prepass,
            background_motion_vectors_pipeline,
            background_motion_vectors_bind_group,
            view_prev_uniform_offset,
            resolution_override,
        ),
        (surface_id, shadow_rays_enabled),
    ) = view.into_inner();

    let (Some(opaque_prepass_phase), Some(alpha_mask_prepass_phase)) = (
        opaque_prepass_phases.get(&extracted_view.retained_view_entity),
        alpha_mask_prepass_phases.get(&extracted_view.retained_view_entity),
    ) else {
        return;
    };

    let has_surface_id_target = view_prepass_textures.normal.is_some()
        && view_prepass_textures.motion_vectors.is_some()
        && deferred_prepass.is_none()
        && view_depth_texture.texture().sample_count() == 1;

    let surface_id_attachment = if has_surface_id_target {
        let Some(surface_id) = surface_id else {
            // Pipelines specialized for this view expect `R32Uint` at slot 2;
            // returning early avoids a wgpu attachment-count validation panic.
            warn_once!("early prepass missing shadow surface-ID target, skipping");
            return;
        };
        let store = shadow_rays_enabled && state.active && queries.traced && !queries.held;
        Some(RenderPassColorAttachment {
            view: &surface_id.0.default_view,
            depth_slice: None,
            resolve_target: None,
            ops: Operations {
                load: LoadOp::Clear(LinearRgba::NONE.into()),
                store: if store {
                    StoreOp::Store
                } else {
                    StoreOp::Discard
                },
            },
        })
    } else {
        None
    };

    let diagnostics = ctx.diagnostic_recorder();
    let diagnostics = diagnostics.as_deref();

    let mut color_attachments = vec![
        view_prepass_textures
            .normal
            .as_ref()
            .map(|normals_texture| normals_texture.get_attachment()),
        view_prepass_textures
            .motion_vectors
            .as_ref()
            .map(|motion_vectors_texture| motion_vectors_texture.get_attachment()),
        surface_id_attachment,
        None,
    ];

    if color_attachments.iter().all(Option::is_none) {
        color_attachments.clear();
    }

    let depth_stencil_attachment = Some(view_depth_texture.get_attachment(StoreOp::Store));

    let mut render_pass = ctx.begin_tracked_render_pass(RenderPassDescriptor {
        label: Some("early prepass"),
        color_attachments: &color_attachments,
        depth_stencil_attachment,
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    });
    let pass_span = diagnostics.pass_span(&mut render_pass, "early prepass");

    if let Some(viewport) =
        Viewport::from_viewport_and_override(camera.viewport.as_ref(), resolution_override)
    {
        render_pass.set_camera_viewport(&viewport);
    }

    if !opaque_prepass_phase.is_empty()
        && let Err(err) = opaque_prepass_phase.render(&mut render_pass, world, view_entity)
    {
        error!("Error encountered while rendering the opaque prepass phase {err:?}");
    }

    if !alpha_mask_prepass_phase.is_empty()
        && let Err(err) = alpha_mask_prepass_phase.render(&mut render_pass, world, view_entity)
    {
        error!("Error encountered while rendering the alpha mask prepass phase {err:?}");
    }

    if let (
        Some(background_motion_vectors_pipeline),
        Some(background_motion_vectors_bind_group),
        Some(view_prev_uniform_offset),
    ) = (
        background_motion_vectors_pipeline,
        background_motion_vectors_bind_group,
        view_prev_uniform_offset,
    ) && let Some(pipeline) =
        pipeline_cache.get_render_pipeline(background_motion_vectors_pipeline.0)
    {
        render_pass.set_render_pipeline(pipeline);
        render_pass.set_bind_group(
            0,
            &background_motion_vectors_bind_group.0,
            &[view_uniform_offset.offset, view_prev_uniform_offset.offset],
        );
        render_pass.draw(0..3, 0..1);
    }

    pass_span.end(&mut render_pass);
    drop(render_pass);

    if deferred_prepass.is_none()
        && let Some(prepass_depth_texture) = &view_prepass_textures.depth
    {
        ctx.command_encoder().copy_texture_to_texture(
            view_depth_texture.texture().as_image_copy(),
            prepass_depth_texture.texture.texture.as_image_copy(),
            view_prepass_textures.size,
        );
    }
}

fn write_words(bytes: &mut [u8], at: &mut usize, words: [u32; 4]) {
    for w in words {
        bytes[*at..*at + 4].copy_from_slice(&w.to_le_bytes());
        *at += 4;
    }
}

fn viewport_info(
    camera: &ExtractedCamera,
    resolution: Option<&MainPassResolutionOverride>,
    fallback: UVec2,
) -> (Vec4, u32, u32) {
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
            Vec4::new(0.0, 0.0, fallback.x as f32, fallback.y as f32),
            fallback.x,
            fallback.y,
        ),
    }
}

fn clear_output_header(res: &mut ShadowRaysResources, queue: &RenderQueue) {
    if res.was_active {
        queue.write_buffer(&res.output, 0, &[0u8; HEADER_BYTES as usize]);
        res.was_active = false;
    }
}

type ShadowRaysView = (
    &'static ExtractedCamera,
    &'static ViewUniformOffset,
    &'static ViewPrepassTextures,
    Option<&'static ViewShadowSurfaceId>,
    Option<&'static MainPassResolutionOverride>,
);

#[allow(clippy::too_many_arguments)]
fn pass(
    view: Option<ViewQuery<ShadowRaysView, With<ShadowRaysEnabled>>>,
    state: Res<ShadowRaysState>,
    queries: Res<RayQueries>,
    res: Option<ResMut<ShadowRaysResources>>,
    structures: Option<Res<RayStructures>>,
    rt_gi: Option<Res<RtGiResources>>,
    (shader_buffers, tile_jobs): (
        Res<RenderAssets<GpuShaderBuffer>>,
        Option<Res<crate::shadow_tiles::TileJobs>>,
    ),
    view_uniforms: Res<ViewUniforms>,
    frame: Res<FrameCount>,
    compiled: Res<kjk_game::pipelines::Compiled>,
    cache: Res<PipelineCache>,
    device: Res<RenderDevice>,
    queue: Res<RenderQueue>,
    mut ctx: RenderContext,
) {
    let Some(mut res) = res else { return };
    // Ask for both pipelines even while held so the loading screen waits for compilation.
    let want_pipes = state.active && queries.traced && view.is_some();
    let env_pipe = want_pipes
        .then(|| compiled.compute(&cache, res.env_pipeline))
        .flatten();
    let combat_pipe = want_pipes
        .then(|| compiled.compute(&cache, res.combat_pipeline))
        .flatten();
    if !state.active || !queries.traced || queries.held {
        clear_output_header(&mut res, &queue);
        return;
    }
    let (Some(view), Some(env_pipe), Some(combat_pipe)) = (view, env_pipe, combat_pipe) else {
        clear_output_header(&mut res, &queue);
        return;
    };
    let (camera, view_offset, prepass, surface_id, resolution) = view.into_inner();
    let (
        Some(structures),
        Some(rt_gi),
        Some(depth),
        Some(normal),
        Some(surface_id),
        Some(view_binding),
        Some(view_buf),
        Some(lights_buf),
        Some(shadows_buf),
        Some(boxes_buf),
        Some(probes_buf),
    ) = (
        structures,
        rt_gi,
        &prepass.depth,
        &prepass.normal,
        surface_id,
        view_uniforms.uniforms.binding(),
        view_uniforms.uniforms.buffer(),
        shader_buffers.get(&AREA_LIGHTS),
        shader_buffers.get(&AREA_SHADOWS),
        shader_buffers.get(&AREA_BOXES),
        shader_buffers.get(&AREA_PROBES),
    )
    else {
        clear_output_header(&mut res, &queue);
        return;
    };

    let depth_size = depth.texture.texture.size();
    let (vp_bounds, vp_w, vp_h) = viewport_info(
        camera,
        resolution,
        UVec2::new(depth_size.width, depth_size.height),
    );
    let active_pixels = tiled_pixels(vp_w, vp_h);
    if active_pixels == 0 || active_pixels > res.output_pixels {
        clear_output_header(&mut res, &queue);
        return;
    }

    // Allocate `near_cache` lazily only during combat (saves ~66 MB VRAM at 4K
    // outside combat) and release it back to 8 B after sustained non-combat frames.
    if state.has_combat {
        res.near_cache_idle_frames = 0;
        if active_pixels > res.near_cache_pixels {
            let target = grow_capacity(res.near_cache_pixels, active_pixels);
            res.near_cache = device.create_buffer(&BufferDescriptor {
                label: Some("shadow_rays_near_cache"),
                size: target * 8,
                usage: BufferUsages::STORAGE,
                mapped_at_creation: false,
            });
            res.near_cache_pixels = target;
            res.bind_groups.clear();
        }
    } else if res.near_cache_pixels > 0 {
        res.near_cache_idle_frames = res.near_cache_idle_frames.saturating_add(1);
        if res.near_cache_idle_frames >= IDLE_SHRINK_FRAMES {
            res.near_cache = device.create_buffer(&BufferDescriptor {
                label: Some("shadow_rays_near_cache_dummy"),
                size: 8,
                usage: BufferUsages::STORAGE,
                mapped_at_creation: false,
            });
            res.near_cache_pixels = 0;
            res.near_cache_idle_frames = 0;
            res.bind_groups.clear();
        }
    }

    let flags = 1u32
        | if state.rt_direct_on { 2u32 } else { 0u32 }
        | if state.rt_gi_on { 4u32 } else { 0u32 }
        | if state.has_combat { 8u32 } else { 0u32 };
    let mut params = [0u8; PARAMS_BYTES];
    let mut at = 0usize;
    write_words(&mut params, &mut at, vp_bounds.to_array().map(f32::to_bits));
    write_words(&mut params, &mut at, [vp_w, vp_h, flags, frame.0]);
    write_words(
        &mut params,
        &mut at,
        [
            depth_size.width,
            depth_size.height,
            tile_jobs.map_or(0, |jobs| jobs.haired()),
            0,
        ],
    );
    write_words(
        &mut params,
        &mut at,
        [state.contact_kept.to_bits(), 0.0f32.to_bits(), 0, 0],
    );
    queue.write_buffer(&res.params_buf, 0, &params);

    let key: ShadowRaysBindKey = (
        [
            depth.texture.default_view.id(),
            normal.texture.default_view.id(),
            surface_id.0.default_view.id(),
        ],
        [
            view_buf.id(),
            structures.numbers().id(),
            lights_buf.buffer.id(),
            shadows_buf.buffer.id(),
            boxes_buf.buffer.id(),
            probes_buf.buffer.id(),
            rt_gi.volume().id(),
            res.output.id(),
            res.near_cache.id(),
        ],
    );
    let bg_idx = if let Some(pos) = res.bind_groups.iter().position(|(k, _)| *k == key) {
        pos
    } else {
        if res.bind_groups.len() >= 4 {
            res.bind_groups.remove(0);
        }
        let bg_layout = cache.get_bind_group_layout(&res.layout);
        let bg = device.create_bind_group(
            "shadow_rays_bg",
            &bg_layout,
            &BindGroupEntries::sequential((
                view_binding,
                res.params_buf.as_entire_binding(),
                &depth.texture.default_view,
                &normal.texture.default_view,
                &surface_id.0.default_view,
                structures.tlas().as_binding(),
                structures.numbers().as_entire_binding(),
                lights_buf.buffer.as_entire_binding(),
                shadows_buf.buffer.as_entire_binding(),
                boxes_buf.buffer.as_entire_binding(),
                probes_buf.buffer.as_entire_binding(),
                rt_gi.volume().as_entire_binding(),
                res.output.as_entire_binding(),
                res.near_cache.as_entire_binding(),
            )),
        );
        res.bind_groups.push((key, bg));
        res.bind_groups.len() - 1
    };

    let wx = vp_w.div_ceil(8);
    let wy = vp_h.div_ceil(8);
    let diagnostics = ctx.diagnostic_recorder();
    let diagnostics = diagnostics.as_deref();

    {
        let mut cpass = ctx
            .command_encoder()
            .begin_compute_pass(&ComputePassDescriptor {
                label: Some("shadow_rays_env"),
                timestamp_writes: None,
            });
        let span = diagnostics.pass_span(&mut cpass, "shadow_rays_env");
        cpass.set_pipeline(env_pipe);
        cpass.set_bind_group(0, &res.bind_groups[bg_idx].1, &[view_offset.offset]);
        cpass.dispatch_workgroups(wx, wy, 1);
        span.end(&mut cpass);
    }

    if state.has_combat {
        let mut cpass = ctx
            .command_encoder()
            .begin_compute_pass(&ComputePassDescriptor {
                label: Some("shadow_rays_combat"),
                timestamp_writes: None,
            });
        let span = diagnostics.pass_span(&mut cpass, "shadow_rays_combat");
        cpass.set_pipeline(combat_pipe);
        cpass.set_bind_group(0, &res.bind_groups[bg_idx].1, &[view_offset.offset]);
        cpass.dispatch_workgroups(wx, wy, 1);
        span.end(&mut cpass);
    }

    res.was_active = true;
}
