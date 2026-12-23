//! Bends the finished picture (`heat.wesl`). It runs after the temporal
//! anti-aliasing and the upscalers, so that they never see the movement, and
//! before the bloom, the tone curve and the interface.

use std::collections::HashMap;
use std::sync::Arc;

use bevy::camera::Hdr;
use bevy::core_pipeline::prepass::ViewPrepassTextures;
use bevy::core_pipeline::{Core3d, Core3dSystems, FullscreenShader};
use bevy::prelude::*;
use bevy::render::diagnostic::RecordDiagnostics;
use bevy::render::extract_component::{ExtractComponent, ExtractComponentPlugin};
use bevy::render::render_resource::binding_types::{
    sampler, texture_2d, texture_depth_2d, uniform_buffer,
};
use bevy::render::render_resource::{
    BindGroupEntries, BindGroupLayoutDescriptor, BindGroupLayoutEntries, CachedRenderPipelineId,
    ColorTargetState, ColorWrites, Extent3d, FilterMode, FragmentState, Operations, PipelineCache,
    RenderPassColorAttachment, RenderPassDescriptor, RenderPipelineDescriptor, Sampler,
    SamplerBindingType, SamplerDescriptor, ShaderStages, ShaderType, TextureDescriptor,
    TextureDimension, TextureFormat, TextureSampleType, TextureUsages, TextureView,
    TextureViewDescriptor, UniformBuffer,
};
use bevy::render::renderer::{RenderContext, RenderDevice, RenderQueue, ViewQuery};
use bevy::render::view::{ExtractedView, ViewTarget, ViewUniform, ViewUniformOffset, ViewUniforms};
use bevy::render::{Render, RenderApp, RenderStartup, RenderSystems};
use kjk_game::lifecycle_view::SceneCamera;
use kjk_game::prepasses::{
    DeclarePrepassNeeds, DepthCoverage, DerivedPrepasses, Need, PrepassNeeds,
};

use crate::{AreaHeat, HeatNow};

/// How fast the waves rise over a desert at noon, 20 m away, in metres a
/// second.
const RISE: f32 = 0.45;

/// A scene camera whose picture the hot air bends.
#[derive(Component, ExtractComponent, Clone, Copy, Default)]
#[extract_app(bevy::render::RenderApp)]
struct HeatView;

pub(crate) fn add(app: &mut App) {
    app.add_plugins(ExtractComponentPlugin::<HeatView>::default())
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

/// Chooses the cameras, and asks for the depth the pass reads.
#[allow(clippy::type_complexity)]
fn mark(
    now: Res<HeatNow>,
    mut needs: ResMut<PrepassNeeds>,
    cameras: Query<(Entity, Has<Hdr>, &Msaa, Has<HeatView>), (SceneCamera, With<DerivedPrepasses>)>,
    mut commands: Commands,
) {
    for (camera, hdr, msaa, marked) in &cameras {
        let on = now.heat.is_some() && hdr && *msaa == Msaa::Off;
        if on {
            needs.declare(
                "heat",
                Need {
                    depth: DepthCoverage::Full,
                    normals: false,
                    motion: false,
                },
            );
        }
        if on && !marked {
            commands.entity(camera).try_insert(HeatView);
        }
        if !on && marked {
            commands.entity(camera).try_remove::<HeatView>();
        }
    }
}

/// What `heat.wesl` reads (`Heat`).
#[derive(Clone, Default, ShaderType)]
struct HeatParams {
    /// xy the map's low corner in game space, zw its size in metres.
    map: Vec4,
    /// x the strength, y the hot air's height, z a wave's width, w how fast it rises.
    waves: Vec4,
    /// xy the wind in game space, z a gust's length.
    wind: Vec4,
    /// x the clock, y where the bending starts, z 1 for the debug view.
    more: Vec4,
    /// x the steepest view that hot ground mirrors, in radians.
    mirage: Vec4,
}

/// The drawn area's map.
#[derive(Resource, Default)]
struct OnCard {
    of: Option<Arc<AreaHeat>>,
    map: Option<TextureView>,
    params: UniformBuffer<HeatParams>,
}

#[derive(Resource)]
struct Pipeline {
    layout: BindGroupLayoutDescriptor,
    fullscreen: FullscreenShader,
    smooth: Sampler,
    ids: HashMap<TextureFormat, CachedRenderPipelineId>,
}

#[derive(Component)]
struct PipelineId(CachedRenderPipelineId);

fn init(mut commands: Commands, device: Res<RenderDevice>, fullscreen: Res<FullscreenShader>) {
    let picture = || texture_2d(TextureSampleType::Float { filterable: true });
    commands.insert_resource(Pipeline {
        layout: BindGroupLayoutDescriptor::new(
            "heat",
            &BindGroupLayoutEntries::sequential(
                ShaderStages::FRAGMENT,
                (
                    uniform_buffer::<ViewUniform>(true),
                    uniform_buffer::<HeatParams>(false),
                    texture_depth_2d(),
                    picture(),
                    picture(),
                    sampler(SamplerBindingType::Filtering),
                ),
            ),
        ),
        fullscreen: fullscreen.clone(),
        smooth: device.create_sampler(&SamplerDescriptor {
            label: Some("heat"),
            mag_filter: FilterMode::Linear,
            min_filter: FilterMode::Linear,
            ..default()
        }),
        ids: HashMap::new(),
    });
}

/// Puts the drawn area's map on the card, and takes the last area's off.
fn upload(
    now: Res<HeatNow>,
    device: Res<RenderDevice>,
    queue: Res<RenderQueue>,
    mut card: ResMut<OnCard>,
) {
    let Some(heat) = &now.heat else {
        if card.of.is_some() {
            *card = OnCard::default();
        }
        return;
    };
    if !card.of.as_ref().is_some_and(|of| Arc::ptr_eq(of, heat)) {
        let map = &heat.map;
        let bytes: Vec<u8> = (map.cells.iter())
            .flat_map(|cell| cell.to_array())
            .flat_map(|v| half::f16::from_f32(v).to_le_bytes())
            .collect();
        let texture = device.create_texture_with_data(
            &queue,
            &TextureDescriptor {
                label: Some("heat_map"),
                size: Extent3d {
                    width: map.size.x,
                    height: map.size.y,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: TextureDimension::D2,
                format: TextureFormat::Rg16Float,
                usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
                view_formats: &[],
            },
            default(),
            &bytes,
        );
        card.map = Some(texture.create_view(&TextureViewDescriptor::default()));
        card.of = Some(heat.clone());
    }
    let (look, wind) = (heat.look, heat.wind);
    card.params.set(HeatParams {
        map: Vec4::from((heat.map.low, heat.map.extent())),
        waves: Vec4::new(
            // The bending goes with the warmth, and the rise with its root.
            look.strength * now.more * look.warmth(),
            look.height_m,
            look.wave_m,
            RISE * look.warmth().sqrt(),
        ),
        wind: Vec4::new(wind.wind.x, wind.wind.y, wind.gust_length_m, 0.0),
        more: Vec4::new(
            now.seconds,
            look.start_m,
            if now.debug { 1.0 } else { 0.0 },
            0.0,
        ),
        mirage: Vec4::new(look.critical_angle(), 0.0, 0.0, 0.0),
    });
    card.params.write_buffer(&device, &queue);
}

fn prepare(
    mut commands: Commands,
    cache: Res<PipelineCache>,
    mut pipeline: ResMut<Pipeline>,
    views: Query<(Entity, &ExtractedView), With<HeatView>>,
) {
    let pipeline = &mut *pipeline;
    for (entity, view) in &views {
        let format = view.target_format;
        let id = *pipeline.ids.entry(format).or_insert_with(|| {
            cache.queue_render_pipeline(RenderPipelineDescriptor {
                label: Some("heat".into()),
                layout: vec![pipeline.layout.clone()],
                vertex: pipeline.fullscreen.to_vertex_state(),
                fragment: Some(FragmentState {
                    shader: crate::SHADERS[0].handle(),
                    targets: vec![Some(ColorTargetState {
                        format,
                        blend: None,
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

type HeatViewData = (
    &'static ViewTarget,
    &'static ViewUniformOffset,
    &'static ViewPrepassTextures,
    &'static PipelineId,
);

#[allow(clippy::too_many_arguments)]
fn pass(
    view: ViewQuery<HeatViewData, With<HeatView>>,
    pipeline: Res<Pipeline>,
    card: Res<OnCard>,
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
    let (Some(render), Some(view_binding), Some(params), Some(map), Some(depth)) = (
        compiled.render(&cache, id.0),
        view_uniforms.uniforms.binding(),
        card.params.binding(),
        &card.map,
        &prepass.depth,
    ) else {
        return;
    };
    let post = target.post_process_write();
    let group = device.create_bind_group(
        "heat",
        &cache.get_bind_group_layout(&pipeline.layout),
        &BindGroupEntries::sequential((
            view_binding,
            params,
            &depth.texture.default_view,
            post.source,
            map,
            &pipeline.smooth,
        )),
    );
    let diagnostics = ctx.diagnostic_recorder();
    let diagnostics = diagnostics.as_deref();
    let time_span = diagnostics.time_span(ctx.command_encoder(), "heat");
    {
        let mut pass = ctx
            .command_encoder()
            .begin_render_pass(&RenderPassDescriptor {
                label: Some("heat"),
                color_attachments: &[Some(RenderPassColorAttachment {
                    view: post.destination,
                    depth_slice: None,
                    resolve_target: None,
                    ops: Operations::default(),
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
        pass.set_pipeline(render);
        pass.set_bind_group(0, &group, &[offset.offset]);
        pass.draw(0..3, 0..1);
    }
    time_span.end(ctx.command_encoder());
}
