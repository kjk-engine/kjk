//! The crowns' pass on the graphics card, and their draws.
//!
//! Each frame, before the cameras draw, one compute pass (`crown_move.wesl`)
//! places every twig and every piece of wood in the wind, for this frame and
//! the one before. It tests each for the scene's camera and puts its number
//! into the list of its form. Each list is drawn by one indexed indirect draw,
//! so the crowns of a whole area take ten draws in each pass.

use std::num::NonZeroU64;
use std::sync::Arc;

use bevy::camera::primitives::Frustum;
use bevy::core_pipeline::core_3d::AlphaMask3d;
use bevy::core_pipeline::prepass::AlphaMask3dPrepass;
use bevy::ecs::query::ROQueryItem;
use bevy::ecs::system::SystemParamItem;
use bevy::ecs::system::lifetimeless::SRes;
use bevy::material::labels::DrawFunctionLabel;
use bevy::pbr::{
    MainPassAlphaMaskDrawFunction, PreparedMaterial, PrepassAlphaMaskDrawFunction,
    SetMaterialBindGroup, SetMeshBindGroup, SetMeshViewBindGroup, SetMeshViewBindingArrayBindGroup,
    SetPrepassViewBindGroup, SetPrepassViewEmptyBindGroup,
};
use bevy::prelude::*;
use bevy::render::diagnostic::RecordDiagnostics;
use bevy::render::erased_render_asset::{ErasedRenderAssets, prepare_erased_assets};
use bevy::render::render_asset::RenderAssets;
use bevy::render::render_phase::{
    AddRenderCommand, DrawFunctionId, DrawFunctions, PhaseItem, RenderCommand, RenderCommandResult,
    SetItemPipeline, TrackedRenderPass,
};
use bevy::render::render_resource::binding_types::{
    storage_buffer_read_only_sized, storage_buffer_sized,
};
use bevy::render::render_resource::{
    BindGroup, BindGroupEntries, BindGroupLayoutDescriptor, BindGroupLayoutEntries, Buffer,
    BufferDescriptor, BufferInitDescriptor, BufferUsages, CachedComputePipelineId,
    ComputePassDescriptor, ComputePipelineDescriptor, IndexFormat, PipelineCache, ShaderStages,
};
use bevy::render::renderer::{RenderContext, RenderDevice, RenderQueue};
use bevy::render::storage::{GpuShaderBuffer, ShaderBuffer};
use bevy::render::sync_world::{MainEntity, RenderEntity};
use bevy::render::view::ExtractedView;
use bevy::render::{Extract, ExtractSchedule, Render, RenderApp, RenderStartup, RenderSystems};
use kjk_game::area_wind::AreaWind;

use crate::build::AreaCrowns;
use crate::material::CrownMaterial;

/// The numbers of one twig or one piece of wood in `moved`.
pub const MOVED_VECS: usize = 6;
/// The bytes of `crown_move.wesl`'s `Frame`.
const FRAME_BYTES: usize = 64 + 6 * 16 + 5 * 16 + LISTS_MOST * 16;
/// The most lists: `crown::shapes::FORMS` and `TUBES`, with room for more.
const LISTS_MOST: usize = 16;
/// The numbers of one arm's turn (`crown_move.wesl`'s `Arm`).
const ARM_VECS: usize = 3;
/// The bytes of one indexed indirect draw.
const ARGS_BYTES: usize = 20;
/// The wind, in metres a second, that moves a crown as far as its kind says.
const FULL_WIND: f32 = 4.0;
/// Twigs and wood are worked on in groups of this many.
const GROUP: u32 = 64;

/// The crowns of an area as the render world draws them.
#[derive(Component)]
pub struct Crowns(pub Arc<Plan>);

pub struct Plan {
    pub area: Arc<AreaCrowns>,
    pub wind: AreaWind,
    pub twigs: Handle<ShaderBuffer>,
    pub wood: Handle<ShaderBuffer>,
    pub moved: Handle<ShaderBuffer>,
    pub material: AssetId<CrownMaterial>,
}

/// This frame's clock and place.
#[derive(Resource, Clone, Default)]
pub struct CrownFrame {
    pub world_from_local: Mat4,
    pub seconds: f32,
    pub last_seconds: f32,
    /// The turns of the trees' arms, in the order of the area's crowns.
    pub turns: Vec<kjk_game::limb_sway::LimbTurn>,
}

pub struct DrawPlugin;

impl Plugin for DrawPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<CrownFrame>();
        let Some(render_app) = app.get_sub_app_mut(RenderApp) else {
            return;
        };
        render_app
            .init_resource::<Cpu>()
            .init_resource::<Gpu>()
            .add_systems(RenderStartup, init)
            .add_systems(ExtractSchedule, extract)
            .add_systems(
                Render,
                (
                    swap_draws
                        .in_set(RenderSystems::PrepareAssets)
                        .after(prepare_erased_assets::<MeshMaterial3d<CrownMaterial>>),
                    prepare.in_set(RenderSystems::PrepareBindGroups),
                ),
            )
            .add_systems(
                bevy::render::renderer::RenderGraph,
                move_and_cull
                    .in_set(bevy::render::renderer::RenderGraphSystems::Render)
                    .before(bevy::core_pipeline::schedule::camera_driver),
            );
    }

    fn finish(&self, app: &mut App) {
        let Some(render_app) = app.get_sub_app_mut(RenderApp) else {
            return;
        };
        render_app
            .add_render_command::<AlphaMask3d, DrawCrowns>()
            .add_render_command::<AlphaMask3dPrepass, DrawCrownsPrepass>();
    }
}

type DrawCrowns = (
    SetItemPipeline,
    SetMeshViewBindGroup<0>,
    SetMeshViewBindingArrayBindGroup<1>,
    SetMeshBindGroup<2>,
    SetMaterialBindGroup<3>,
    DrawLists,
);

type DrawCrownsPrepass = (
    SetItemPipeline,
    SetPrepassViewBindGroup<0>,
    SetPrepassViewEmptyBindGroup<1>,
    SetMeshBindGroup<2>,
    SetMaterialBindGroup<3>,
    DrawLists,
);

#[derive(Resource, Default)]
struct Cpu {
    crowns: Option<(MainEntity, Arc<Plan>)>,
    shown: bool,
    frame: CrownFrame,
    camera: Option<Entity>,
}

#[derive(Resource, Default)]
struct Gpu {
    /// The crowns that the buffers were made for.
    plan: Option<Arc<Plan>>,
    own: Option<Buffers>,
    bind_group: Option<(BindGroup, [bevy::render::render_resource::BufferId; 3])>,
    /// The entity and the view that may draw this frame.
    drawn: Option<(MainEntity, Entity)>,
}

struct Buffers {
    frame: Buffer,
    branches: Buffer,
    arms: Buffer,
    indices: Buffer,
    template: Buffer,
    args: Buffer,
    lists: Buffer,
    /// Each list's first place in `lists`.
    starts: Vec<u32>,
}

#[derive(Resource)]
struct MovePipeline {
    layout: BindGroupLayoutDescriptor,
    twigs: CachedComputePipelineId,
    wood: CachedComputePipelineId,
}

fn init(mut commands: Commands, cache: Res<PipelineCache>) {
    let read = || storage_buffer_read_only_sized(false, None);
    let layout = BindGroupLayoutDescriptor::new(
        "crown_move",
        &BindGroupLayoutEntries::sequential(
            ShaderStages::COMPUTE,
            (
                storage_buffer_read_only_sized(false, NonZeroU64::new(FRAME_BYTES as u64)),
                read(),
                read(),
                read(),
                storage_buffer_sized(false, None),
                storage_buffer_sized(false, None),
                storage_buffer_sized(false, None),
                read(),
            ),
        ),
    );
    let [twigs, wood] = ["move_twigs", "move_wood"].map(|entry| {
        cache.queue_compute_pipeline(ComputePipelineDescriptor {
            label: Some(format!("crown_{entry}").into()),
            layout: vec![layout.clone()],
            shader: crate::SHADERS[1].handle(),
            entry_point: Some(entry.into()),
            ..default()
        })
    });
    commands.insert_resource(MovePipeline {
        layout,
        twigs,
        wood,
    });
}

fn extract(
    mut cpu: ResMut<Cpu>,
    frame: Extract<Res<CrownFrame>>,
    crowns: Extract<Query<(Entity, &Crowns, &InheritedVisibility)>>,
    cameras: Extract<Query<(&RenderEntity, &Camera), kjk_game::scene_view::SceneCamera>>,
) {
    let own = crowns.iter().next();
    cpu.shown = own.is_some_and(|(_, _, shown)| shown.get());
    cpu.crowns = own.map(|(entity, crowns, _)| (MainEntity::from(entity), crowns.0.clone()));
    cpu.frame.clone_from(&frame);
    cpu.camera = (cameras.iter())
        .filter(|(_, camera)| camera.is_active)
        .max_by_key(|(_, camera)| camera.order)
        .map(|(entity, _)| entity.id());
}

/// The crowns' material drawn by `DrawLists`, each time Bevy prepares it.
fn swap_draws(
    cpu: Res<Cpu>,
    mut prepared: ResMut<ErasedRenderAssets<PreparedMaterial>>,
    main: Res<DrawFunctions<AlphaMask3d>>,
    prepass: Res<DrawFunctions<AlphaMask3dPrepass>>,
) {
    let Some((_, plan)) = &cpu.crowns else { return };
    let (Some(main), Some(prepass)) = (
        main.read().get_id::<DrawCrowns>(),
        prepass.read().get_id::<DrawCrownsPrepass>(),
    ) else {
        return;
    };
    let Some(material) = prepared.get_mut(plan.material) else {
        return;
    };
    if material
        .properties
        .get_draw_function(MainPassAlphaMaskDrawFunction)
        == Some(main)
    {
        return;
    }
    let mut properties = clone_properties(&material.properties);
    set_draw(&mut properties, MainPassAlphaMaskDrawFunction, main);
    set_draw(&mut properties, PrepassAlphaMaskDrawFunction, prepass);
    material.properties = Arc::new(properties);
}

fn set_draw(
    properties: &mut bevy::material::MaterialProperties,
    label: impl DrawFunctionLabel,
    id: DrawFunctionId,
) {
    let label = label.intern();
    match properties
        .draw_functions
        .iter_mut()
        .find(|(own, _)| *own == label)
    {
        Some((_, function)) => *function = id,
        None => properties.draw_functions.push((label, id)),
    }
}

/// `MaterialProperties` is not `Clone`.
fn clone_properties(
    from: &bevy::material::MaterialProperties,
) -> bevy::material::MaterialProperties {
    bevy::material::MaterialProperties {
        render_method: from.render_method,
        alpha_mode: from.alpha_mode,
        mesh_pipeline_key_bits: from.mesh_pipeline_key_bits,
        depth_bias: from.depth_bias,
        reads_view_transmission_texture: from.reads_view_transmission_texture,
        render_phase_type: from.render_phase_type,
        material_layout: from.material_layout.clone(),
        draw_functions: from.draw_functions.clone(),
        shaders: from.shaders.clone(),
        bindless: from.bindless,
        base_specialize: from.base_specialize,
        prepass_specialize: from.prepass_specialize,
        user_specialize: from.user_specialize,
        material_key: from.material_key.clone(),
        shadows_enabled: from.shadows_enabled,
        prepass_enabled: from.prepass_enabled,
        oit_enabled: from.oit_enabled,
    }
}

#[allow(clippy::too_many_arguments)]
fn prepare(
    cpu: Res<Cpu>,
    mut gpu: ResMut<Gpu>,
    pipeline: Option<Res<MovePipeline>>,
    cache: Res<PipelineCache>,
    device: Res<RenderDevice>,
    queue: Res<RenderQueue>,
    buffers: Res<RenderAssets<GpuShaderBuffer>>,
    views: Query<(&ExtractedView, &Frustum)>,
) {
    let gpu = &mut *gpu;
    gpu.drawn = None;
    let (Some(pipeline), Some((entity, plan))) = (pipeline, &cpu.crowns) else {
        gpu.plan = None;
        gpu.own = None;
        gpu.bind_group = None;
        return;
    };
    if !gpu.plan.as_ref().is_some_and(|own| Arc::ptr_eq(own, plan)) {
        gpu.own = Some(Buffers::of(&plan.area, &device));
        gpu.bind_group = None;
        gpu.plan = Some(plan.clone());
    }
    let (Some(own), Some(camera)) = (&gpu.own, cpu.camera) else {
        return;
    };
    let Ok((view, frustum)) = views.get(camera) else {
        return;
    };
    let [Some(twigs), Some(wood), Some(moved)] =
        [&plan.twigs, &plan.wood, &plan.moved].map(|handle| buffers.get(handle.id()))
    else {
        return;
    };
    if !cpu.shown {
        return;
    }
    // Bevy makes a buffer anew when its contents change their size.
    let ids = [twigs, wood, moved].map(|buffer| buffer.buffer.id());
    if gpu.bind_group.as_ref().is_none_or(|(_, made)| *made != ids) {
        let layout = cache.get_bind_group_layout(&pipeline.layout);
        let entries = BindGroupEntries::sequential((
            own.frame.as_entire_binding(),
            own.branches.as_entire_binding(),
            twigs.buffer.as_entire_binding(),
            wood.buffer.as_entire_binding(),
            moved.buffer.as_entire_binding(),
            own.args.as_entire_binding(),
            own.lists.as_entire_binding(),
            own.arms.as_entire_binding(),
        ));
        gpu.bind_group = Some((
            device.create_bind_group("crown_move", &layout, &entries),
            ids,
        ));
    }
    let bytes = frame_bytes(plan, own, &cpu.frame, view, frustum);
    queue.write_buffer(&own.frame, 0, &bytes);
    // The first arm is the one of wood that grows on none.
    let mut arms = vec![[0.0; 4]; plan.area.arm_count * ARM_VECS];
    let (all, _) = arms.as_chunks_mut::<ARM_VECS>();
    for (to, turn) in all.iter_mut().skip(1).zip(&cpu.frame.turns) {
        for (to, v) in to.iter_mut().zip([turn.pivot, turn.now, turn.was]) {
            *to = v.extend(0.0).to_array();
        }
    }
    queue.write_buffer(&own.arms, 0, &crate::bytes_of(&arms));
    gpu.drawn = Some((*entity, camera));
}

/// `crown_move.wesl`'s `Frame`.
fn frame_bytes(
    plan: &Plan,
    own: &Buffers,
    now: &CrownFrame,
    view: &ExtractedView,
    frustum: &Frustum,
) -> Vec<u8> {
    let mut out: Vec<u8> = Vec::with_capacity(FRAME_BYTES);
    let mut put = |v: [f32; 4]| out.extend(v.iter().flat_map(|v| v.to_le_bytes()));
    now.world_from_local
        .to_cols_array_2d()
        .into_iter()
        .for_each(&mut put);
    for half in &frustum.half_spaces {
        let plane = half.normal_d();
        // The far plane may lie at infinity, which a shader need not handle.
        let d = if plane.w.is_finite() {
            plane.w
        } else {
            1.0e30 * plane.w.signum()
        };
        put([plane.x, plane.y, plane.z, d]);
    }
    // The pixels that a metre covers from a metre away.
    let pixels = 0.5 * view.viewport.w as f32 * view.clip_from_view.y_axis.y;
    put(view.world_from_view.translation().extend(pixels).to_array());
    let wind = &plan.wind;
    let way = wind.wind.normalize_or_zero();
    // A light wind already moves leaves, so its strength counts by its root.
    let strength = (wind.wind.length() / FULL_WIND).clamp(0.0, 1.5).sqrt();
    put([way.x, way.y, strength, wind.gust_calm]);
    put([now.seconds, now.last_seconds, wind.gust_length_m, 0.0]);
    let whole = |v: usize| f32::from_bits(v as u32);
    let area = &plan.area;
    put([whole(area.twig_count), whole(area.wood_count), 0.0, 0.0]);
    let kind = &area.kinds;
    // The largest of the kinds' twigs, and their leaves' mean width.
    let kinds = || kind.as_chunks::<{ crate::build::KIND_VECS }>().0.iter();
    let most = |of: &dyn Fn(&[[f32; 4]; crate::build::KIND_VECS]) -> f32| {
        kinds().map(of).fold(0.0, f32::max)
    };
    put([
        most(&|k| k[1][1]),
        most(&|k| k[1][2]),
        most(&|k| k[1][3]),
        0.0,
    ]);
    for list in 0..LISTS_MOST {
        put([
            whole(own.starts.get(list).copied().unwrap_or(0) as usize),
            0.0,
            0.0,
            0.0,
        ]);
    }
    out
}

impl Buffers {
    fn of(area: &AreaCrowns, device: &RenderDevice) -> Buffers {
        let filled = |label, contents: &[u8], usage| {
            device.create_buffer_with_data(&BufferInitDescriptor {
                label: Some(label),
                contents,
                usage,
            })
        };
        let empty = |label, size: usize, usage| {
            device.create_buffer(&BufferDescriptor {
                label: Some(label),
                size: size.max(16) as u64,
                usage,
                mapped_at_creation: false,
            })
        };
        let forms = crown::shapes::FORMS.len();
        let (mut starts, mut room) = (Vec::new(), 0);
        let mut template: Vec<u8> = Vec::new();
        for (list, [first, count]) in area.lists.iter().enumerate() {
            starts.push(room as u32);
            room += if list < forms {
                area.twig_count
            } else {
                area.wood_count
            };
            for value in [*count, 0, *first, 0, 0] {
                template.extend(value.to_le_bytes());
            }
        }
        let mut branches = crate::bytes_of(&area.branches);
        branches.resize(branches.len().max(16), 0);
        let indices: Vec<u8> = area.indices.iter().flat_map(|i| i.to_le_bytes()).collect();
        Buffers {
            frame: empty(
                "crown_frame",
                FRAME_BYTES,
                BufferUsages::STORAGE | BufferUsages::COPY_DST,
            ),
            branches: filled("crown_branches", &branches, BufferUsages::STORAGE),
            arms: empty(
                "crown_arms",
                area.arm_count * ARM_VECS * 16,
                BufferUsages::STORAGE | BufferUsages::COPY_DST,
            ),
            indices: filled("crown_indices", &indices, BufferUsages::INDEX),
            args: empty(
                "crown_args",
                template.len(),
                BufferUsages::STORAGE | BufferUsages::INDIRECT | BufferUsages::COPY_DST,
            ),
            template: filled("crown_template", &template, BufferUsages::COPY_SRC),
            lists: empty(
                "crown_lists",
                room * 4,
                BufferUsages::STORAGE | BufferUsages::VERTEX,
            ),
            starts,
        }
    }
}

fn move_and_cull(
    gpu: Res<Gpu>,
    pipeline: Option<Res<MovePipeline>>,
    cache: Res<PipelineCache>,
    compiled: Res<kjk_game::pipelines::Compiled>,
    mut ctx: RenderContext,
) {
    let (Some(pipeline), Some(_), Some(own), Some((bind_group, _)), Some(plan)) =
        (pipeline, gpu.drawn, &gpu.own, &gpu.bind_group, &gpu.plan)
    else {
        return;
    };
    let (Some(twigs), Some(wood)) = (
        compiled.compute(&cache, pipeline.twigs),
        compiled.compute(&cache, pipeline.wood),
    ) else {
        return;
    };
    let diagnostics = ctx.diagnostic_recorder();
    let diagnostics = diagnostics.as_deref();
    let encoder = ctx.command_encoder();
    let time_span = diagnostics.time_span(encoder, "crown_move");
    let bytes = (plan.area.lists.len() * ARGS_BYTES) as u64;
    encoder.copy_buffer_to_buffer(&own.template, 0, &own.args, 0, bytes);
    {
        let mut pass = encoder.begin_compute_pass(&ComputePassDescriptor {
            label: Some("crown_move"),
            timestamp_writes: None,
        });
        pass.set_bind_group(0, bind_group, &[]);
        for (work, count) in [(twigs, plan.area.twig_count), (wood, plan.area.wood_count)] {
            pass.set_pipeline(work);
            pass.dispatch_workgroups((count as u32).div_ceil(GROUP), 1, 1);
        }
    }
    time_span.end(encoder);
}

/// Draws the list of each form for the scene's camera. Another view, such as
/// a shadow's, draws nothing.
struct DrawLists;

impl<P: PhaseItem> RenderCommand<P> for DrawLists {
    type Param = SRes<Gpu>;
    type ViewQuery = Entity;
    type ItemQuery = ();

    fn render<'w>(
        item: &P,
        view: ROQueryItem<'w, '_, Self::ViewQuery>,
        _entity: Option<ROQueryItem<'w, '_, Self::ItemQuery>>,
        gpu: SystemParamItem<'w, '_, Self::Param>,
        pass: &mut TrackedRenderPass<'w>,
    ) -> RenderCommandResult {
        let gpu = gpu.into_inner();
        let Some(own) = gpu
            .own
            .as_ref()
            .filter(|_| gpu.drawn == Some((item.main_entity(), view)))
        else {
            return RenderCommandResult::Success;
        };
        pass.set_index_buffer(own.indices.slice(..), IndexFormat::Uint32);
        for (list, &start) in own.starts.iter().enumerate() {
            pass.set_vertex_buffer(0, own.lists.slice(u64::from(start) * 4..));
            pass.draw_indexed_indirect(&own.args, (list * ARGS_BYTES) as u64);
        }
        RenderCommandResult::Success
    }
}
