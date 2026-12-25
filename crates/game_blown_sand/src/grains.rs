//! Draws the single grains of the rushing sand (`rush.rs`) over the finished
//! picture. Temporal anti-aliasing and the upscalers swallow what is smaller
//! than a few pixels and gone in the next frame, so the grains come after them,
//! before the bloom, the tone curve and the interface. Under multisampling
//! nothing swallows them, and they are drawn with the scene.

use std::collections::HashMap;

use bevy::core_pipeline::prepass::ViewPrepassTextures;
use bevy::core_pipeline::{Core3d, Core3dSystems};
use bevy::prelude::*;
use bevy::render::diagnostic::RecordDiagnostics;
use bevy::render::extract_component::{ExtractComponent, ExtractComponentPlugin};
use bevy::render::extract_resource::{ExtractResource, ExtractResourcePlugin};
use bevy::render::render_asset::RenderAssets;
use bevy::render::render_resource::binding_types::{texture_2d, texture_depth_2d, uniform_buffer};
use bevy::render::render_resource::{
    BindGroupEntries, BindGroupLayoutDescriptor, BindGroupLayoutEntries, BlendState,
    CachedRenderPipelineId, ColorTargetState, ColorWrites, FragmentState, LoadOp, Operations,
    PipelineCache, PrimitiveState, PrimitiveTopology, RenderPassColorAttachment,
    RenderPassDescriptor, RenderPipelineDescriptor, ShaderStages, StoreOp, TextureFormat,
    TextureSampleType, UniformBuffer, VertexState,
};
use bevy::render::renderer::{RenderContext, RenderDevice, RenderQueue, ViewQuery};
use bevy::render::texture::GpuImage;
use bevy::render::view::{ExtractedView, ViewTarget, ViewUniform, ViewUniformOffset, ViewUniforms};
use bevy::render::{Render, RenderApp, RenderStartup, RenderSystems};
use bevy::shader::ShaderDefVal;
use kjk_game::lifecycle_view::SceneCamera;
use kjk_game::prepasses::{
    DeclarePrepassNeeds, DepthCoverage, DerivedPrepasses, Need, PrepassNeeds,
};
use kjk_game::temporal::Temporal;

use crate::SHADERS;
use crate::rush::{GRAINS, RushParams};

/// The grains that are drawn over the finished picture now.
#[derive(Resource, ExtractResource, Clone, Default)]
#[extract_app(bevy::render::RenderApp)]
pub(crate) struct GrainsNow {
    /// Whether the area has strong gusts. The pipeline is then compiled before
    /// the first one comes.
    pub(crate) wanted: bool,
    /// The rush, while a gust is near the camera.
    pub(crate) rush: Option<(RushParams, Handle<Image>)>,
}

/// A scene camera over whose picture the grains are drawn.
#[derive(Component, ExtractComponent, Clone, Copy, Default)]
#[extract_app(bevy::render::RenderApp)]
struct GrainsView;

pub(crate) fn add(app: &mut App) {
    app.init_resource::<GrainsNow>()
        .add_plugins((
            ExtractResourcePlugin::<GrainsNow>::default(),
            ExtractComponentPlugin::<GrainsView>::default(),
        ))
        .add_systems(
            Last,
            mark.in_set(DeclarePrepassNeeds)
                .after(kjk_game::temporal::Applied),
        );
    let Some(render_app) = app.get_sub_app_mut(RenderApp) else {
        return;
    };
    render_app
        .init_resource::<OnCard>()
        .add_systems(RenderStartup, init)
        .add_systems(
            Render,
            (upload, prepare).in_set(RenderSystems::PrepareResources),
        )
        .add_systems(
            Core3d,
            pass.in_set(Core3dSystems::PostProcess)
                .before(kjk_game::passes::EyesPass)
                .before(bevy_post_process::bloom::bloom),
        );
}

/// Chooses the cameras, and asks for the depth that hides the sand behind a
/// body. Under multisampling nothing else asks for it. It is asked for as long
/// as the area has strong gusts, so that it does not switch when one comes.
#[allow(clippy::type_complexity)]
fn mark(
    now: Res<GrainsNow>,
    temporal: Res<Temporal>,
    mut needs: ResMut<PrepassNeeds>,
    cameras: Query<(Entity, Has<GrainsView>), (SceneCamera, With<DerivedPrepasses>)>,
    mut commands: Commands,
) {
    let on = now.wanted && temporal.used.temporal();
    for (camera, marked) in &cameras {
        if now.wanted {
            needs.declare(
                "strong gust",
                Need {
                    depth: DepthCoverage::Full,
                    normals: false,
                    motion: false,
                },
            );
        }
        if on && !marked {
            commands.entity(camera).try_insert(GrainsView);
        }
        if !on && marked {
            commands.entity(camera).try_remove::<GrainsView>();
        }
    }
}

#[derive(Resource, Default)]
struct OnCard(UniformBuffer<RushParams>);

#[derive(Resource)]
struct Pipeline {
    layout: BindGroupLayoutDescriptor,
    ids: HashMap<TextureFormat, CachedRenderPipelineId>,
}

#[derive(Component)]
struct PipelineId(CachedRenderPipelineId);

fn init(mut commands: Commands) {
    commands.insert_resource(Pipeline {
        layout: BindGroupLayoutDescriptor::new(
            "sand_grains",
            &BindGroupLayoutEntries::sequential(
                ShaderStages::VERTEX_FRAGMENT,
                (
                    uniform_buffer::<ViewUniform>(true),
                    uniform_buffer::<RushParams>(false),
                    texture_2d(TextureSampleType::Float { filterable: false }),
                    texture_depth_2d(),
                ),
            ),
        ),
        ids: HashMap::new(),
    });
}

fn upload(
    now: Res<GrainsNow>,
    device: Res<RenderDevice>,
    queue: Res<RenderQueue>,
    mut card: ResMut<OnCard>,
) {
    if let Some((params, _)) = &now.rush {
        card.0.set(*params);
        card.0.write_buffer(&device, &queue);
    }
}

fn prepare(
    mut commands: Commands,
    cache: Res<PipelineCache>,
    mut pipeline: ResMut<Pipeline>,
    views: Query<(Entity, &ExtractedView), With<GrainsView>>,
) {
    let pipeline = &mut *pipeline;
    for (entity, view) in &views {
        let format = view.target_format;
        let id = *pipeline.ids.entry(format).or_insert_with(|| {
            let shader_defs = vec![ShaderDefVal::from("AFTER")];
            cache.queue_render_pipeline(RenderPipelineDescriptor {
                label: Some("sand_grains".into()),
                layout: vec![pipeline.layout.clone()],
                vertex: VertexState {
                    shader: SHADERS[2].handle(),
                    shader_defs: shader_defs.clone(),
                    entry_point: Some("grain_vertex".into()),
                    ..default()
                },
                primitive: PrimitiveState {
                    topology: PrimitiveTopology::TriangleStrip,
                    ..default()
                },
                fragment: Some(FragmentState {
                    shader: SHADERS[2].handle(),
                    shader_defs,
                    entry_point: Some("grain_fragment".into()),
                    targets: vec![Some(ColorTargetState {
                        format,
                        blend: Some(BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                        write_mask: ColorWrites::ALL,
                    })],
                    ..default()
                }),
                ..default()
            })
        });
        commands.entity(entity).insert(PipelineId(id));
    }
}

type GrainsViewData = (
    &'static ViewTarget,
    &'static ViewUniformOffset,
    &'static ViewPrepassTextures,
    &'static PipelineId,
);

#[allow(clippy::too_many_arguments)]
fn pass(
    view: ViewQuery<GrainsViewData, With<GrainsView>>,
    (now, card): (Res<GrainsNow>, Res<OnCard>),
    pipeline: Res<Pipeline>,
    images: Res<RenderAssets<GpuImage>>,
    view_uniforms: Res<ViewUniforms>,
    compiled: Res<kjk_game::pipelines::Compiled>,
    cache: Res<PipelineCache>,
    device: Res<RenderDevice>,
    mut ctx: RenderContext,
) {
    let (target, offset, prepass, id) = view.into_inner();
    if kjk_game::render_options::overdraw_debug() != 0 {
        return;
    }
    let render = compiled.render(&cache, id.0);
    let land = (now.rush.as_ref()).and_then(|(_, land)| images.get(land));
    let (Some(render), Some(view_binding), Some(params), Some(land), Some(depth)) = (
        render,
        view_uniforms.uniforms.binding(),
        card.0.binding(),
        land,
        &prepass.depth,
    ) else {
        return;
    };
    let group = device.create_bind_group(
        "sand_grains",
        &cache.get_bind_group_layout(&pipeline.layout),
        &BindGroupEntries::sequential((
            view_binding,
            params,
            &land.texture_view,
            &depth.texture.default_view,
        )),
    );
    let diagnostics = ctx.diagnostic_recorder();
    let diagnostics = diagnostics.as_deref();
    let time_span = diagnostics.time_span(ctx.command_encoder(), "sand_grains");
    {
        let mut pass = ctx
            .command_encoder()
            .begin_render_pass(&RenderPassDescriptor {
                label: Some("sand_grains"),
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
        pass.set_pipeline(render);
        pass.set_bind_group(0, &group, &[offset.offset]);
        pass.draw(0..4, 1..GRAINS + 1);
    }
    time_span.end(ctx.command_encoder());
}
