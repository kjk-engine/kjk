//! The main pass's shading normals, for the screen-space reflections (`ssr`).
//!
//! The normal prepass holds each mesh's vertex or face normal only. The
//! main pass bends that normal by the surface's normal map (`odyssey.wesl`,
//! `shade_normal`), so a reflection traced from the prepass normal mirrors
//! the scene as if every surface were flat glass. The main opaque pass here
//! is Bevy's own with a second colour target, which holds the normal the
//! main pass shades with. Nothing is sampled or worked out twice.
//!
//! The target is `Rg16Float`, the normal folded onto an octahedron around
//! the up axis. A half float is finest near 0, which is where the octahedron
//! puts an upward normal, so a floor's reflection loses the least there.
//! A pixel that no surface wrote keeps `UNWRITTEN` (the sky, and anything
//! drawn after the opaque pass), and `ssr.wesl` reads the prepass there.
//!
//! Only a view with the normal prepass has the target, and only if it draws
//! one sample per pixel into an HDR texture. The screen-space reflections,
//! the ambient occlusion and the ray tracing ask for the normal prepass
//! (`prepasses`). A view without it draws its opaque pass exactly as Bevy
//! does.
//!
//! wgpu draws a pipeline only in a pass whose colour targets match its own.
//! A pipeline knows its view had the normal prepass from Bevy's
//! `NORMAL_PREPASS` shader definition, which is part of the view's key, so
//! Bevy specializes every pipeline anew when the prepass comes or goes.
//! Every pipeline queued for such a view's main opaque pass is given the
//! second target (`add_target`), writing nothing. `OdysseyMaterial` makes
//! its own write.

use bevy::camera::{MainPassResolutionOverride, Viewport};
use bevy::core_pipeline::core_3d::{
    AlphaMask3d, Opaque3d, main_opaque_pass_3d, main_transparent_pass_3d,
};
use bevy::core_pipeline::prepass::{
    MOTION_VECTOR_PREPASS_FORMAT, NORMAL_PREPASS_FORMAT, NormalPrepass, ViewPrepassTextures,
};
use bevy::core_pipeline::{Core3d, Core3dSystems};
use bevy::ecs::schedule::ScheduleCleanupPolicy;
use bevy::prelude::*;
use bevy::render::camera::ExtractedCamera;
use bevy::render::diagnostic::RecordDiagnostics;
use bevy::render::render_phase::ViewBinnedRenderPhases;
use bevy::render::render_resource::{
    ColorTargetState, ColorWrites, Extent3d, LoadOp, Operations, PipelineCache,
    RenderPassColorAttachment, RenderPassDescriptor, RenderPipelineDescriptor, StoreOp,
    TextureDescriptor, TextureDimension, TextureFormat, TextureUsages,
};
use bevy::render::renderer::{RenderContext, RenderDevice, ViewQuery};
use bevy::render::texture::{CachedTexture, TextureCache};
use bevy::render::view::{ExtractedView, ViewDepthStencilTexture, ViewTarget};
use bevy::render::{Render, RenderApp, RenderStartup, RenderSystems};
use bevy::shader::ShaderDefVal;

use crate::passes::SsrEnabled;

pub(crate) const FORMAT: TextureFormat = TextureFormat::Rg16Float;

/// The format of an HDR view's main texture.
const HDR_FORMAT: TextureFormat = TextureFormat::Rgba16Float;

/// What a pixel holds where no surface wrote its normal: outside the
/// octahedron's -1 to 1 square.
const UNWRITTEN: f32 = 4.0;

/// The label a transmissive material gives its pipeline. Bevy labels it as
/// an opaque one, but it draws in the transmissive pass, which has one
/// colour target.
pub const TRANSMISSIVE_LABEL: &str = "transmissive_mesh_pipeline";

/// The main opaque pass, with the normal target (`main_pass`).
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct MainOpaquePass;

/// The view's normal target, while its main pass has one.
#[derive(Component)]
pub struct ViewDetailNormals(pub CachedTexture);

pub struct DetailNormalsPlugin;

impl Plugin for DetailNormalsPlugin {
    fn build(&self, app: &mut App) {
        let Some(render_app) = app.get_sub_app_mut(RenderApp) else {
            return;
        };
        render_app
            .add_systems(RenderStartup, install_hook)
            .add_systems(Render, prepare.in_set(RenderSystems::PrepareResources))
            .add_systems(
                Core3d,
                main_pass
                    .in_set(Core3dSystems::MainPass)
                    .in_set(MainOpaquePass)
                    .before(main_opaque_pass_3d)
                    .before(main_transparent_pass_3d),
            );
    }

    fn finish(&self, app: &mut App) {
        let Some(render_app) = app.get_sub_app_mut(RenderApp) else {
            return;
        };
        // The systems ordered after Bevy's pass keep their order: an empty
        // set passes its order on to what comes after it.
        if let Err(error) = render_app.remove_systems_in_set(
            Core3d,
            main_opaque_pass_3d,
            ScheduleCleanupPolicy::RemoveSystemsOnly,
        ) {
            error!("Could not replace Bevy's main opaque pass: {error:?}");
        }
    }
}

/// Gives this app's pipelines the target (`add_target`). The hook is the
/// pipeline cache's own, so another app in the same process keeps Bevy's
/// pipelines. It is set before any material pipeline is queued, which
/// happens in `Render`.
fn install_hook(mut cache: ResMut<PipelineCache>) {
    cache.set_render_pipeline_hook(add_target);
}

/// Whether `descriptor` draws in the main opaque pass of a view that has the
/// normal target, as Bevy queued it with one colour target.
pub fn takes_target(descriptor: &RenderPipelineDescriptor) -> bool {
    // Bevy's `StandardMaterial`, which the debug drawings use, puts `pbr_`
    // before the label.
    let label = descriptor
        .label
        .as_deref()
        .map(|label| label.strip_prefix("pbr_").unwrap_or(label));
    let opaque = matches!(
        label,
        Some("opaque_mesh_pipeline" | "alpha_to_coverage_mesh_pipeline")
    );
    let normal_prepass = (descriptor.vertex.shader_defs.iter())
        .any(|def| matches!(def, ShaderDefVal::Bool(name, true) if name == "NORMAL_PREPASS"));
    opaque
        && normal_prepass
        && descriptor.multisample.count == 1
        && descriptor.fragment.as_ref().is_some_and(|fragment| {
            matches!(
                fragment.targets.as_slice(),
                [Some(target)] if target.format == HDR_FORMAT
            )
        })
}

pub fn target(write_mask: ColorWrites) -> Option<ColorTargetState> {
    Some(ColorTargetState {
        format: FORMAT,
        blend: None,
        write_mask,
    })
}

/// Whether `descriptor` is a 1-sample prepass pipeline with normal and motion
/// targets and empty deferred slots (`[Some(Rgba16Float), Some(Rg16Float), None, None]`),
/// which receives the `R32Uint` surface-ID attachment at slot 2 on HW RT GPUs
/// (`shadow_rays::prepass_with_surface_id`).
pub fn takes_prepass_surface_id(descriptor: &RenderPipelineDescriptor) -> bool {
    crate::render_options::available()
        && crate::render_options::compute_shadow_rays_enabled()
        && descriptor.multisample.count == 1
        && descriptor.fragment.as_ref().is_some_and(|fragment| {
            matches!(
                fragment.targets.as_slice(),
                [Some(t0), Some(t1), None, None]
                    if t0.format == NORMAL_PREPASS_FORMAT
                        && t1.format == MOTION_VECTOR_PREPASS_FORMAT
            )
        })
}

pub fn prepass_surface_id_target(write_mask: ColorWrites) -> Option<ColorTargetState> {
    Some(ColorTargetState {
        format: TextureFormat::R32Uint,
        blend: None,
        write_mask,
    })
}

fn add_target(descriptor: &mut RenderPipelineDescriptor) {
    if takes_target(descriptor) {
        if let Some(fragment) = descriptor.fragment.as_mut() {
            fragment.targets.push(target(ColorWrites::empty()));
        }
        return;
    }
    if takes_prepass_surface_id(descriptor)
        && let Some(fragment) = descriptor.fragment.as_mut()
    {
        fragment.targets[2] = prepass_surface_id_target(ColorWrites::empty());
    }
}

/// Whether a view draws its opaque pass with the normal target: it has the
/// normal prepass and draws one sample per pixel into an HDR texture.
fn has_target(target: &ViewTarget, normal_prepass: bool) -> bool {
    normal_prepass
        && target.main_texture_format() == HDR_FORMAT
        && target.sampled_main_texture().is_none()
}

fn prepare(
    mut commands: Commands,
    mut textures: ResMut<TextureCache>,
    device: Res<RenderDevice>,
    views: Query<(Entity, &ViewTarget, Has<NormalPrepass>), With<ExtractedView>>,
) {
    for (entity, target, normal_prepass) in &views {
        if !has_target(target, normal_prepass) {
            commands.entity(entity).remove::<ViewDetailNormals>();
            continue;
        }
        let size = target.main_texture().size();
        let texture = textures.get(
            &device,
            TextureDescriptor {
                label: Some("detail_normals"),
                size: Extent3d {
                    width: size.width,
                    height: size.height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: TextureDimension::D2,
                format: FORMAT,
                usage: TextureUsages::RENDER_ATTACHMENT | TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            },
        );
        commands.entity(entity).insert(ViewDetailNormals(texture));
    }
}

/// Bevy 0.20.1's `main_opaque_pass_3d`, with the normal target. kjk draws
/// no skybox, so the skybox's draw is left out.
#[allow(clippy::type_complexity)]
fn main_pass(
    world: &World,
    view: ViewQuery<(
        &ExtractedCamera,
        &ExtractedView,
        &ViewTarget,
        &ViewDepthStencilTexture,
        Option<&MainPassResolutionOverride>,
        Option<&ViewDetailNormals>,
        Option<&ViewPrepassTextures>,
        Has<NormalPrepass>,
        Has<SsrEnabled>,
    )>,
    opaque_phases: Res<ViewBinnedRenderPhases<Opaque3d>>,
    alpha_mask_phases: Res<ViewBinnedRenderPhases<AlphaMask3d>>,
    pass_times: Option<Res<crate::pass_times::PassTimes>>,
    mut ctx: RenderContext,
) {
    let view_entity = view.entity();
    let (
        camera,
        extracted_view,
        target,
        depth,
        resolution_override,
        normals,
        prepass,
        normal_prepass,
        reflects,
    ) = view.into_inner();
    let (Some(opaque_phase), Some(alpha_mask_phase)) = (
        opaque_phases.get(&extracted_view.retained_view_entity),
        alpha_mask_phases.get(&extracted_view.retained_view_entity),
    ) else {
        return;
    };
    let normals = if has_target(target, normal_prepass) {
        // The pipelines expect the target, so the pass waits for it.
        // `prepare` gives every such view its target, so this is a fault.
        let Some(normals) = normals else {
            warn_once!("the main opaque pass has no shading normal target, it is skipped");
            return;
        };
        Some(RenderPassColorAttachment {
            view: &normals.0.default_view,
            depth_slice: None,
            resolve_target: None,
            ops: Operations {
                load: LoadOp::Clear(LinearRgba::new(UNWRITTEN, UNWRITTEN, 0.0, 0.0).into()),
                store: if reflects {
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
    // The pass timer's tie waits for the prepass, which every timed view
    // with the target has.
    let pairs = prepass
        .and_then(|p| p.normal.as_ref())
        .filter(|_| normals.is_some())
        .and_then(|normal| {
            let times = pass_times.as_deref()?;
            let pairs = times.pairs("main_opaque", 1)?;
            times.tie(ctx.command_encoder(), &normal.texture.default_view, &pairs);
            Some(pairs)
        });
    let color_attachments = [Some(target.get_color_attachment()), normals];
    let attachments = if color_attachments[1].is_some() {
        &color_attachments[..]
    } else {
        &color_attachments[..1]
    };
    let mut render_pass = ctx.begin_tracked_render_pass(RenderPassDescriptor {
        label: Some("main_opaque_pass_3d"),
        color_attachments: attachments,
        depth_stencil_attachment: Some(depth.get_attachment(StoreOp::Store)),
        timestamp_writes: pairs.as_ref().map(|pairs| pairs.render(0)),
        occlusion_query_set: None,
        multiview_mask: None,
    });
    let pass_span = diagnostics.pass_span(&mut render_pass, "main_opaque_pass_3d");

    if let Some(viewport) =
        Viewport::from_viewport_and_override(camera.viewport.as_ref(), resolution_override)
    {
        render_pass.set_camera_viewport(&viewport);
    }
    if !opaque_phase.is_empty()
        && let Err(err) = opaque_phase.render(&mut render_pass, world, view_entity)
    {
        error!("Error encountered while rendering the opaque phase {err:?}");
    }
    if !alpha_mask_phase.is_empty()
        && let Err(err) = alpha_mask_phase.render(&mut render_pass, world, view_entity)
    {
        error!("Error encountered while rendering the alpha mask phase {err:?}");
    }
    pass_span.end(&mut render_pass);
}
