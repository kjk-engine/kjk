//! A distortion's material (`heat_haze.wesl`): what the executable draws
//! for its distortion-class models (`model_fx::Emitter::distorts`; the
//! swoop's `lmg_distort`, the Force powers' ripples). It draws their nodes
//! into the stencil alone (colour off; particles where their alpha passes
//! its test, `GREATER` 0), copies the frame, and draws the copy back over
//! the stencil displaced by its procedural `distortiontex` (32 × 32,
//! `ringtexdistort`) stretched over the screen: each quad here shows the
//! scene behind it where its art's alpha passes, displaced so
//! (`ring_distort.wesl`, which `glow_shell`'s distortions share).
//!
//! The copy is of the whole scene, as the executable's is: the surfaces
//! that show it (these, `glow_shell`'s distortion, JA's refraction,
//! Phase 5 modern water) are drawn in/after the transparent pass, not in
//! Bevy's transmissive pass, whose copy holds the opaque scene alone. From
//! that one, everything drawn blended (Tatooine's sky and spires, rooms
//! whose textures carry alpha) was missing, and a Force Wave showed the
//! area's fog colour, the clear colour, in their place.

use std::collections::HashMap;

use crate::shader_checks::load_internal_asset;
use bevy::asset::uuid_handle;
use bevy::camera::{MainPassResolutionOverride, Viewport};
use bevy::core_pipeline::core_3d::{
    AlphaMask3d, Opaque3d, Transparent3d, main_opaque_pass_3d, main_transparent_pass_3d,
};
use bevy::core_pipeline::{Core3d, Core3dSystems};
use bevy::image::ToExtents;
use bevy::mesh::MeshVertexBufferLayoutRef;
use bevy::pbr::{
    MaterialPipeline, MaterialPipelineKey, ScreenSpaceTransmission, Transmissive3d,
    ViewTransmissionTexture, main_transmissive_pass_3d,
};
use bevy::prelude::*;
use bevy::render::camera::ExtractedCamera;
use bevy::render::extract_component::{ExtractComponent, ExtractComponentPlugin};
use bevy::render::extract_resource::{ExtractResource, ExtractResourcePlugin};
use bevy::render::render_phase::{
    SortedRenderPhase, ViewBinnedRenderPhases, ViewSortedRenderPhases,
};
use bevy::render::render_resource::{
    AsBindGroup, BlendState, Extent3d, FilterMode, RenderPassDescriptor, RenderPipelineDescriptor,
    Sampler, SamplerDescriptor, SpecializedMeshPipelineError, StoreOp, TextureDescriptor,
    TextureDimension, TextureUsages,
};
use bevy::render::renderer::{RenderContext, RenderDevice, ViewQuery};
use bevy::render::texture::TextureCache;
use bevy::render::view::{ExtractedView, RetainedViewEntity, ViewDepthStencilTexture, ViewTarget};
use bevy::render::{Render, RenderApp, RenderSystems};
use bevy::shader::ShaderRef;

const SHADER: Handle<Shader> = uuid_handle!("3c1d7e52-9a40-4b6f-8e21-5f0a6b9d2c47");
/// `kjk::screen_copy`: the frame copy read by where a point stands on the
/// drawn frame, for every surface that shows it.
const SCREEN_COPY: Handle<Shader> = uuid_handle!("8e5b2f19-4c7a-4d03-b6e1-27a9c0f3d58e");
/// `kjk::ring_distort`: the executable's ring displacement of that copy.
const RING_DISTORT: Handle<Shader> = uuid_handle!("5d7a2e90-3b18-4c6f-a4d2-9e0b7f1c6a35");

/// Marks a 3D scene camera that should always maintain a live
/// `ViewTransmissionTexture` every frame for transparent refraction (modern
/// water, speed blur, distortions), even when `Transmissive3d` is empty.
#[derive(Component, ExtractComponent, Clone, Copy, Default)]
#[extract_app(bevy::render::RenderApp)]
pub struct KeepTransmission;

/// Whether any surface rendered during `main_transparent_pass_3d` (modern water
/// or active speed blur) needs `ViewTransmissionTexture` copied before the
/// transparent pass. `Transmissive3d` distortions still copy on demand right
/// before `draw_after_transparent`.
#[derive(Resource, ExtractResource, Clone, Copy, Default, PartialEq, Eq)]
#[extract_app(bevy::render::RenderApp)]
struct TransmissionNeed {
    transparent_reads: bool,
}

/// Whether any water material exists (`OdysseyMaterial::is_water`), whoever
/// made it: the area, a minigame's course, the weather or a menu's scene.
/// The main material's plugin keeps it up to date in `Last`, before
/// `TransmissionDecided`.
#[derive(Resource, Default, PartialEq)]
pub struct AnyWater(pub bool);

/// Where `Last` decides whether the frame behind the transparent surfaces
/// is copied for them (`TransmissionNeed`).
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct TransmissionDecided;

fn update_transmission_need(
    lighting: Option<Res<crate::rolloff::LightingMode>>,
    visual: Option<Res<crate::visual_settings::VisualSettings>>,
    water: Res<AnyWater>,
    speed_blur: Option<Res<crate::speed_blur::SpeedBlurActive>>,
    mut need: ResMut<TransmissionNeed>,
) {
    let visual = crate::visual_settings::active(visual.as_deref());
    let modern_water = lighting.is_some_and(|l| l.enhanced()) && visual.modern_water && water.0;
    let blur = speed_blur.is_some_and(|b| b.0);
    need.set_if_neq(TransmissionNeed {
        transparent_reads: modern_water || blur,
    });
}

pub struct HeatHazePlugin;

impl Plugin for HeatHazePlugin {
    fn build(&self, app: &mut App) {
        load_internal_asset!(
            app,
            SCREEN_COPY,
            "screen_copy.wesl",
            crate::shader_checks::wesl
        );
        load_internal_asset!(
            app,
            RING_DISTORT,
            "ring_distort.wesl",
            crate::shader_checks::wesl
        );
        load_internal_asset!(app, SHADER, "heat_haze.wesl", crate::shader_checks::wesl);
        app.init_resource::<TransmissionNeed>()
            .init_resource::<AnyWater>()
            .add_plugins((
                ExtractComponentPlugin::<KeepTransmission>::default(),
                ExtractResourcePlugin::<TransmissionNeed>::default(),
                MaterialPlugin::<HeatHazeMaterial>::default(),
            ))
            .add_systems(Update, dune_air)
            .add_systems(Last, update_transmission_need.in_set(TransmissionDecided));
        let Some(render_app) = app.get_sub_app_mut(RenderApp) else {
            return;
        };
        render_app
            .init_resource::<Held>()
            .add_systems(
                Render,
                maintain_transmission_texture.in_set(RenderSystems::PrepareResources),
            )
            .add_systems(
                Core3d,
                (
                    hold_back
                        .after(main_opaque_pass_3d)
                        .after(crate::passes::SsrPass)
                        .before(main_transmissive_pass_3d),
                    give_back
                        .after(main_transparent_pass_3d)
                        .after(crate::passes::ParticlesDrawn)
                        .after(crate::passes::LegacyBlendDrawn),
                    draw_after_transparent.after(give_back),
                )
                    .in_set(Core3dSystems::MainPass),
            );
    }
}

/// Keeps `ViewTransmissionTexture` allocated and fresh for `KeepTransmission`
/// cameras even when `Transmissive3d` has no items (where Bevy's built-in
/// `prepare_core_3d_transmission_textures` skips allocation/refresh without
/// removing an older frame's `ViewTransmissionTexture`). Also clears any
/// stale `ViewTransmissionTexture` left on non-scene cameras whose transmissive
/// phase emptied.
type TransmissionViewItem = (
    Entity,
    &'static ExtractedCamera,
    &'static ExtractedView,
    Option<&'static ScreenSpaceTransmission>,
    Has<KeepTransmission>,
    Has<ViewTransmissionTexture>,
);

#[allow(clippy::too_many_arguments)]
fn maintain_transmission_texture(
    mut commands: Commands,
    mut texture_cache: ResMut<TextureCache>,
    render_device: Res<RenderDevice>,
    opaque_3d_phases: Res<ViewBinnedRenderPhases<Opaque3d>>,
    alpha_mask_3d_phases: Res<ViewBinnedRenderPhases<AlphaMask3d>>,
    transmissive_3d_phases: Res<ViewSortedRenderPhases<Transmissive3d>>,
    transparent_3d_phases: Res<ViewSortedRenderPhases<Transparent3d>>,
    views_3d: Query<TransmissionViewItem>,
    mut cached_sampler: Local<Option<Sampler>>,
) {
    let mut textures = HashMap::new();
    for (entity, camera, view, transmission, keep, has_transmission) in &views_3d {
        let has_active_transmissive = transmissive_3d_phases
            .get(&view.retained_view_entity)
            .is_some_and(|phase| !phase.items.is_empty());
        // Non-empty Transmissive3d views are handled by Bevy's
        // `prepare_core_3d_transmission_textures`.
        if has_active_transmissive {
            continue;
        }
        if !keep {
            if has_transmission {
                commands.entity(entity).remove::<ViewTransmissionTexture>();
            }
            continue;
        }
        if !opaque_3d_phases.contains_key(&view.retained_view_entity)
            || !alpha_mask_3d_phases.contains_key(&view.retained_view_entity)
            || !transparent_3d_phases.contains_key(&view.retained_view_entity)
        {
            continue;
        }
        if transmission.is_some_and(|t| t.steps == 0) {
            if has_transmission {
                commands.entity(entity).remove::<ViewTransmissionTexture>();
            }
            continue;
        }
        let Some(physical_target_size) = camera.physical_target_size else {
            continue;
        };
        if physical_target_size.x == 0 || physical_target_size.y == 0 {
            continue;
        }

        let cached_texture = textures
            .entry(camera.target.clone())
            .or_insert_with(|| {
                let descriptor = TextureDescriptor {
                    label: Some("view_transmission_texture"),
                    size: physical_target_size.to_extents(),
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: TextureDimension::D2,
                    format: view.target_format,
                    usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
                    view_formats: &[],
                };
                texture_cache.get(&render_device, descriptor)
            })
            .clone();

        let sampler = cached_sampler
            .get_or_insert_with(|| {
                render_device.create_sampler(&SamplerDescriptor {
                    label: Some("view_transmission_sampler"),
                    mag_filter: FilterMode::Linear,
                    min_filter: FilterMode::Linear,
                    ..Default::default()
                })
            })
            .clone();

        commands.entity(entity).insert(ViewTransmissionTexture {
            texture: cached_texture.texture,
            view: cached_texture.default_view,
            sampler,
        });
    }
}

/// The transmissive items of each view being drawn, held back from Bevy's
/// transmissive pass until the transparent pass is done. Keyed per view so
/// overlay/UI cameras cannot clobber the scene camera's retained items.
#[derive(Resource, Default)]
struct Held(HashMap<RetainedViewEntity, SortedRenderPhase<Transmissive3d>>);

/// Takes the view's transmissive items out of Bevy's pass and copies the
/// current opaque + SSR frame into `ViewTransmissionTexture` when any
/// transparent pass consumer (modern water or speed blur) needs it.
fn hold_back(
    view: ViewQuery<(
        &ExtractedCamera,
        &ExtractedView,
        &ViewTarget,
        Option<&ViewTransmissionTexture>,
    )>,
    mut phases: ResMut<ViewSortedRenderPhases<Transmissive3d>>,
    mut held: ResMut<Held>,
    need: Option<Res<TransmissionNeed>>,
    mut ctx: RenderContext,
) {
    let (camera, extracted, target, transmission) = view.into_inner();
    if let Some(phase) = phases.get_mut(&extracted.retained_view_entity) {
        let taken = std::mem::take(phase);
        if !taken.items.is_empty() {
            held.0.insert(extracted.retained_view_entity, taken);
        } else {
            held.0.remove(&extracted.retained_view_entity);
        }
    } else {
        held.0.remove(&extracted.retained_view_entity);
    }
    let needs_copy = !crate::render_options::skip_idle_transmission_enabled()
        || need.is_none_or(|n| n.transparent_reads);
    if transmission.is_some() && needs_copy {
        copy_frame(&mut ctx, camera, target, transmission);
    }
}

/// Puts the held items back for `draw_after_transparent`.
fn give_back(
    view: ViewQuery<&ExtractedView>,
    mut phases: ResMut<ViewSortedRenderPhases<Transmissive3d>>,
    mut held: ResMut<Held>,
) {
    let key = view.into_inner().retained_view_entity;
    if let Some(taken) = held.0.remove(&key)
        && let Some(phase) = phases.get_mut(&key)
    {
        *phase = taken;
    }
}

/// What `draw_after_transparent` reads of a view.
type DrawnView = (
    &'static ExtractedCamera,
    &'static ExtractedView,
    &'static ViewTarget,
    Option<&'static ViewTransmissionTexture>,
    &'static ViewDepthStencilTexture,
    Option<&'static MainPassResolutionOverride>,
);

/// Copies the whole frame, then draws the transmissive items over it,
/// far to near, as Bevy's transmissive pass draws them in one step.
fn draw_after_transparent(
    world: &World,
    view: ViewQuery<DrawnView>,
    phases: Res<ViewSortedRenderPhases<Transmissive3d>>,
    pass_times: Option<Res<crate::pass_times::PassTimes>>,
    mut ctx: RenderContext,
) {
    let view_entity = view.entity();
    let (camera, extracted, target, transmission, depth, resolution) = view.into_inner();
    let Some(phase) = phases.get(&extracted.retained_view_entity) else {
        return;
    };
    if phase.items.is_empty() {
        return;
    }
    copy_frame(&mut ctx, camera, target, transmission);
    let pairs = pass_times
        .as_deref()
        .and_then(|times| times.pairs("transmissive", 1));
    if let (Some(times), Some(pairs)) = (&pass_times, &pairs) {
        times.tie(ctx.command_encoder(), target.main_texture_view(), pairs);
    }
    let mut pass = ctx.begin_tracked_render_pass(RenderPassDescriptor {
        label: Some("distortions_after_transparent"),
        color_attachments: &[Some(target.get_color_attachment())],
        depth_stencil_attachment: Some(depth.get_attachment(StoreOp::Store)),
        timestamp_writes: pairs.as_ref().map(|pairs| pairs.render(0)),
        occlusion_query_set: None,
        multiview_mask: None,
    });
    if let Some(viewport) =
        Viewport::from_viewport_and_override(camera.viewport.as_ref(), resolution)
    {
        pass.set_camera_viewport(&viewport);
    }
    if let Err(err) = phase.render(&mut pass, world, view_entity) {
        error!("drawing the distortions: {err:?}");
    }
}

/// The frame as it stands into the view's transmission texture: all of the
/// main texture (Bevy makes the copy its size and format), so whatever
/// rectangle the main pass draws into (the viewport, or under DLSS its
/// render size, `screen_copy.wesl`) is in it at the same texels.
fn copy_frame(
    ctx: &mut RenderContext,
    camera: &ExtractedCamera,
    target: &ViewTarget,
    transmission: Option<&ViewTransmissionTexture>,
) {
    let (Some(size), Some(transmission)) = (camera.physical_target_size, transmission) else {
        return;
    };
    let src_tex = target.main_texture();
    let src_size = src_tex.size();
    let dst_size = transmission.texture.size();
    let copy_extent = Extent3d {
        width: size.x.min(src_size.width).min(dst_size.width),
        height: size.y.min(src_size.height).min(dst_size.height),
        depth_or_array_layers: 1,
    };
    if copy_extent.width == 0 || copy_extent.height == 0 {
        return;
    }
    ctx.command_encoder().copy_texture_to_texture(
        src_tex.as_image_copy(),
        transmission.texture.as_image_copy(),
        copy_extent,
    );
}

#[derive(Asset, TypePath, AsBindGroup, Clone, Debug)]
pub struct HeatHazeMaterial {
    /// The particles' art: its alpha is the stencil's test.
    #[texture(0)]
    #[sampler(1)]
    art: Option<Handle<Image>>,
    /// 1 for the hot air over a dune (`DuneAir`) and 2 for the hot air over a
    /// fire (`over_fire`). Neither needs art.
    #[uniform(2)]
    dune: u32,
}

impl HeatHazeMaterial {
    pub fn new(art: Option<Handle<Image>>) -> HeatHazeMaterial {
        HeatHazeMaterial { art, dune: 0 }
    }

    /// The hot air over a fire, on a card whose foot stands in the flames.
    pub fn over_fire() -> HeatHazeMaterial {
        HeatHazeMaterial { art: None, dune: 2 }
    }
}

impl Material for HeatHazeMaterial {
    fn fragment_shader() -> ShaderRef {
        ShaderRef::Handle(SHADER)
    }

    /// With the alpha mode left opaque, this puts it in the transmissive
    /// phase (`draw_after_transparent`); `specialize` sets its blend.
    fn reads_view_transmission_texture(&self) -> bool {
        true
    }

    fn enable_prepass() -> bool {
        false
    }

    fn enable_shadows() -> bool {
        false
    }

    fn specialize(
        _pipeline: &MaterialPipeline,
        descriptor: &mut RenderPipelineDescriptor,
        _layout: &MeshVertexBufferLayoutRef,
        _key: MaterialPipelineKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        descriptor.label = Some(crate::detail_normals::TRANSMISSIVE_LABEL.into());
        descriptor.primitive.cull_mode = None;
        if let Some(fragment) = descriptor.fragment.as_mut() {
            for target in fragment.targets.iter_mut().flatten() {
                target.blend = Some(BlendState::REPLACE);
            }
        }
        if let Some(depth) = descriptor.depth_stencil.as_mut() {
            depth.depth_write_enabled = Some(false);
        }
        Ok(())
    }
}

/// On a dune's mesh: how far over it the top of its shimmering hot air
/// lies, in the mesh's own space.
#[derive(Component, Clone, Copy)]
pub struct DuneAir(pub Vec3);

/// Draws the hot air over each new dune: the dune's own mesh, lifted, that
/// bends the picture behind it.
fn dune_air(
    mut commands: Commands,
    dunes: Query<(Entity, &Mesh3d, &DuneAir), Added<DuneAir>>,
    mut materials: ResMut<Assets<HeatHazeMaterial>>,
) {
    if dunes.is_empty() {
        return;
    }
    let air = materials.add(HeatHazeMaterial { art: None, dune: 1 });
    for (entity, mesh, offset) in &dunes {
        commands.entity(entity).with_child((
            mesh.clone(),
            MeshMaterial3d(air.clone()),
            Transform::from_translation(offset.0),
            bevy::light::NotShadowCaster,
        ));
    }
}
