//! Standalone Screen-Space Contact Shadows pass (`contact_shadows.wgsl`).
//!
//! Runs directly after `main_opaque_pass_3d` (and before SSR / transparents) on
//! single-sample HDR Enhanced cameras (`Msaa::Off`), multiplying shadowed pixels
//! directly onto `ViewTarget` via hardware multiplicative blend while leaving
//! `ViewTarget.a` (SSR encoding) untouched. Keeping contact-shadow raymarching
//! in its own tiny fullscreen pass eliminates both the per-pixel raymarch and
//! the VGPR occupancy cliff inside `odyssey.wgsl`.

use std::collections::HashMap;

use bevy::asset::{load_internal_asset, uuid_handle};
use bevy::camera::{Hdr, MainPassResolutionOverride, Viewport};
use bevy::core_pipeline::FullscreenShader;
use bevy::core_pipeline::core_3d::{main_opaque_pass_3d, main_transparent_pass_3d};
use bevy::core_pipeline::prepass::ViewPrepassTextures;
use bevy::core_pipeline::schedule::{Core3d, Core3dSystems};
use bevy::diagnostic::FrameCount;
use bevy::prelude::*;
use bevy::render::camera::ExtractedCamera;
use bevy::render::camera::TemporalJitter;
use bevy::render::diagnostic::RecordDiagnostics;
use bevy::render::extract_component::{ExtractComponent, ExtractComponentPlugin};
use bevy::render::extract_resource::{ExtractResource, ExtractResourcePlugin};
use bevy::render::render_resource::binding_types::{texture_2d, texture_depth_2d, uniform_buffer};
use bevy::render::render_resource::{
    BindGroup, BindGroupEntries, BindGroupLayoutDescriptor, BindGroupLayoutEntries, BlendComponent,
    BlendFactor, BlendOperation, BlendState, Buffer, BufferDescriptor, BufferId, BufferUsages,
    CachedRenderPipelineId, ColorTargetState, ColorWrites, FragmentState, LoadOp, Operations,
    PipelineCache, RenderPassColorAttachment, RenderPassDescriptor, RenderPipelineDescriptor,
    ShaderStages, StoreOp, TextureFormat, TextureSampleType, TextureViewId,
};
use bevy::render::renderer::{RenderContext, RenderDevice, RenderQueue, ViewQuery};
use bevy::render::view::{
    ExtractedView, RetainedViewEntity, ViewTarget, ViewUniform, ViewUniformOffset, ViewUniforms,
};
use bevy::render::{Render, RenderApp, RenderStartup, RenderSystems};

use crate::lifecycle_view::SceneCamera;
use crate::prepasses::{DeclarePrepassNeeds, DepthCoverage, DerivedPrepasses, Need, PrepassNeeds};
use crate::rolloff::LightingMode;
use crate::scene::SceneContent;

const SHADER: Handle<Shader> = uuid_handle!("4a6d8e12-3f9b-4c5e-8a71-6d2f9b4e1c83");

/// 3 `vec4` uniforms (`bounds`, `sun_dir`, `weights`) = 48 bytes.
const UNIFORM_BYTES: usize = 48;

/// Marker component placed on Enhanced single-sample HDR scene cameras when
/// screen-space contact shadows are active.
#[derive(Component, Clone, Copy, Default, ExtractComponent)]
pub struct ContactShadowsEnabled;

/// Extracted sun direction for the standalone contact-shadow pass.
#[derive(Resource, Clone, Copy, Default, ExtractResource)]
struct ContactShadowSun {
    sun_dir: Vec4,
}

#[derive(Resource)]
struct Pipeline {
    layout: BindGroupLayoutDescriptor,
    fullscreen: FullscreenShader,
    ids: HashMap<TextureFormat, CachedRenderPipelineId>,
}

#[derive(Component)]
struct PipelineId(CachedRenderPipelineId);

type CacheKey = (TextureViewId, TextureViewId, BufferId);

struct ViewContactShadowCache {
    uniform_buf: Buffer,
    bind_groups: Vec<(CacheKey, BindGroup)>,
}

pub struct ContactShadowsPlugin;

impl Plugin for ContactShadowsPlugin {
    fn build(&self, app: &mut App) {
        load_internal_asset!(
            app,
            SHADER,
            "contact_shadows.wgsl",
            crate::shader_checks::wgsl
        );
        app.init_resource::<ContactShadowSun>()
            .add_plugins((
                ExtractComponentPlugin::<ContactShadowsEnabled>::default(),
                ExtractResourcePlugin::<ContactShadowSun>::default(),
            ))
            .add_systems(
                Last,
                (
                    mark.in_set(DeclarePrepassNeeds)
                        .after(crate::temporal::Applied),
                    update_sun.after(mark),
                ),
            );
        let Some(render_app) = app.get_sub_app_mut(RenderApp) else {
            return;
        };
        render_app
            .add_systems(RenderStartup, init)
            .add_systems(Render, prepare.in_set(RenderSystems::PrepareResources))
            .add_systems(
                Core3d,
                pass.in_set(Core3dSystems::MainPass)
                    .after(main_opaque_pass_3d)
                    .before(crate::ssr::SsrPass)
                    .before(main_transparent_pass_3d),
            );
    }
}

#[allow(clippy::type_complexity)]
fn mark(
    lighting: Option<Res<LightingMode>>,
    visual: Option<Res<crate::visual_settings::VisualSettings>>,
    mut needs: ResMut<PrepassNeeds>,
    cameras: Query<
        (Entity, Has<Hdr>, &Msaa, Has<ContactShadowsEnabled>),
        (SceneCamera, With<DerivedPrepasses>),
    >,
    mut commands: Commands,
) {
    let enhanced = lighting.is_some_and(|mode| mode.enhanced());
    let debug_active = crate::light_probes::mode() == crate::light_probes::Mode::Only
        || crate::light_probes::term_mode() != 0
        || crate::ambient_occlusion::debug_active();
    let enabled = enhanced
        && !debug_active
        && visual
            .as_deref()
            .map_or_else(crate::material::contact_shadows_enabled, |v| {
                v.contact_shadows
            });
    for (camera, hdr, msaa, has_cs) in &cameras {
        let on = enabled && hdr && *msaa == Msaa::Off;
        if on {
            needs.declare(
                "contact_shadows",
                Need {
                    depth: DepthCoverage::Full,
                    normals: true,
                    motion: false,
                },
            );
        }
        if on && !has_cs {
            commands.entity(camera).try_insert(ContactShadowsEnabled);
        }
        if !on && has_cs {
            commands
                .entity(camera)
                .try_remove::<ContactShadowsEnabled>();
        }
    }
}

fn update_sun(scene: Option<Res<SceneContent>>, mut sun: ResMut<ContactShadowSun>) {
    let next = scene
        .as_ref()
        .and_then(|loaded| loaded.0.probes.sun)
        .map_or(Vec4::ZERO, |s| s.way.normalize_or_zero().extend(1.0));
    if sun.sun_dir != next {
        sun.sun_dir = next;
    }
}

fn init(mut commands: Commands, fullscreen: Res<FullscreenShader>) {
    let layout = BindGroupLayoutDescriptor::new(
        "contact_shadows",
        &BindGroupLayoutEntries::sequential(
            ShaderStages::FRAGMENT,
            (
                texture_depth_2d(),
                texture_2d(TextureSampleType::Float { filterable: false }),
                uniform_buffer::<ViewUniform>(true),
                uniform_buffer::<[Vec4; 3]>(false),
            ),
        ),
    );
    commands.insert_resource(Pipeline {
        layout,
        fullscreen: fullscreen.clone(),
        ids: HashMap::new(),
    });
}

fn prepare(
    mut commands: Commands,
    cache: Res<PipelineCache>,
    mut pipeline: ResMut<Pipeline>,
    views: Query<(Entity, &ExtractedView), With<ContactShadowsEnabled>>,
) {
    let pipeline = &mut *pipeline;
    for (entity, view) in &views {
        let format = view.target_format;
        let id = *pipeline.ids.entry(format).or_insert_with(|| {
            cache.queue_render_pipeline(RenderPipelineDescriptor {
                label: Some("contact_shadows".into()),
                layout: vec![pipeline.layout.clone()],
                vertex: pipeline.fullscreen.to_vertex_state(),
                fragment: Some(FragmentState {
                    shader: SHADER,
                    shader_defs: Vec::new(),
                    entry_point: Some("fragment".into()),
                    targets: vec![Some(ColorTargetState {
                        format,
                        blend: Some(BlendState {
                            color: BlendComponent {
                                src_factor: BlendFactor::Zero,
                                dst_factor: BlendFactor::Src,
                                operation: BlendOperation::Add,
                            },
                            alpha: BlendComponent {
                                src_factor: BlendFactor::Zero,
                                dst_factor: BlendFactor::One,
                                operation: BlendOperation::Add,
                            },
                        }),
                        write_mask: ColorWrites::COLOR,
                    })],
                }),
                ..default()
            })
        });
        commands.entity(entity).insert(PipelineId(id));
    }
}

fn pack_uniform(bounds: UVec4, sun_dir: Vec4, temporal_phase: f32) -> [u8; UNIFORM_BYTES] {
    let mut bytes = [0u8; UNIFORM_BYTES];
    let words: [[u32; 4]; 3] = [
        bounds.to_array(),
        sun_dir.to_array().map(f32::to_bits),
        [0.38f32, 0.85, 0.78, temporal_phase].map(f32::to_bits),
    ];
    let mut at = 0usize;
    for row in words {
        for w in row {
            bytes[at..at + 4].copy_from_slice(&w.to_le_bytes());
            at += 4;
        }
    }
    bytes
}

type ContactShadowsView = (
    &'static ExtractedView,
    &'static ExtractedCamera,
    &'static ViewTarget,
    &'static ViewUniformOffset,
    &'static ViewPrepassTextures,
    Option<&'static MainPassResolutionOverride>,
    Has<TemporalJitter>,
    &'static PipelineId,
);

#[allow(clippy::too_many_arguments)]
fn pass(
    view: ViewQuery<ContactShadowsView, With<ContactShadowsEnabled>>,
    pipeline: Option<Res<Pipeline>>,
    sun: Res<ContactShadowSun>,
    view_uniforms: Res<ViewUniforms>,
    frame: Res<FrameCount>,
    compiled: Res<crate::warmup::Compiled>,
    cache: Res<PipelineCache>,
    device: Res<RenderDevice>,
    queue: Res<RenderQueue>,
    mut view_cache: Local<HashMap<RetainedViewEntity, ViewContactShadowCache>>,
    mut ctx: RenderContext,
) {
    let (extracted, camera, target, view_offset, prepass, resolution, has_jitter, id) =
        view.into_inner();
    let (
        Some(pipeline),
        Some(render_pipeline),
        Some(view_binding),
        Some(view_buf),
        Some(depth),
        Some(normals),
    ) = (
        pipeline,
        compiled.render(&cache, id.0),
        view_uniforms.uniforms.binding(),
        view_uniforms.uniforms.buffer(),
        &prepass.depth,
        &prepass.normal,
    )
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

    let entry = view_cache
        .entry(extracted.retained_view_entity)
        .or_insert_with(|| {
            let uniform_buf = device.create_buffer(&BufferDescriptor {
                label: Some("contact_shadows_uniform"),
                size: UNIFORM_BYTES as u64,
                usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            ViewContactShadowCache {
                uniform_buf,
                bind_groups: Vec::with_capacity(4),
            }
        });

    let temporal_phase = if has_jitter {
        (frame.0 & 63) as f32 + 1.0
    } else {
        0.0
    };
    let uniform_bytes = pack_uniform(bounds, sun.sun_dir, temporal_phase);
    queue.write_buffer(&entry.uniform_buf, 0, &uniform_bytes);

    let key: CacheKey = (
        depth.texture.default_view.id(),
        normals.texture.default_view.id(),
        view_buf.id(),
    );
    let bindings = if let Some(pos) = entry.bind_groups.iter().position(|(k, _)| *k == key) {
        let last = entry.bind_groups.len() - 1;
        if pos != last {
            entry.bind_groups.swap(pos, last);
        }
        &entry.bind_groups[last].1
    } else {
        if entry.bind_groups.len() >= 4 {
            entry.bind_groups.remove(0);
        }
        entry.bind_groups.push((
            key,
            device.create_bind_group(
                "contact_shadows",
                &cache.get_bind_group_layout(&pipeline.layout),
                &BindGroupEntries::sequential((
                    &depth.texture.default_view,
                    &normals.texture.default_view,
                    view_binding,
                    entry.uniform_buf.as_entire_binding(),
                )),
            ),
        ));
        &entry.bind_groups[entry.bind_groups.len() - 1].1
    };

    let diagnostics = ctx.diagnostic_recorder();
    let diagnostics = diagnostics.as_deref();
    let time_span = diagnostics.time_span(ctx.command_encoder(), "contact_shadows");
    {
        let mut render_pass = ctx
            .command_encoder()
            .begin_render_pass(&RenderPassDescriptor {
                label: Some("contact_shadows"),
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
        render_pass.set_pipeline(render_pipeline);
        render_pass.set_bind_group(0, bindings, &[view_offset.offset]);
        render_pass.draw(0..3, 0..1);
    }
    time_span.end(ctx.command_encoder());
}
