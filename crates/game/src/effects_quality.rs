//! The options' Effects Quality (`display.effects`).
//!
//! At High, KOTOR's emitter particles are drawn in the scene's transparent
//! pass, as they always were.
//!
//! At Low they are drawn into a texture half the frame's width and half its
//! height, a quarter of its pixels, and that texture is then laid over the
//! frame (`effects_quality.wesl`). Smoke and mist are large quads drawn over
//! one another many times: the main menu's cover each pixel of the view
//! about 75 times. On a weak GPU the time goes into blending those pixels,
//! not into the number of particles, so drawing a quarter of the pixels
//! saves most of it while every particle is still drawn.
//!
//! What counts as a particle here: the quads of a level's emitters, drawn
//! through the particle list (`model_fx`), and the emitters of the screens'
//! 3D views (`emitter_view`), which sort after every other see-through
//! surface (`material::EMITTERS_LAST`). Jedi Academy's effects (`scene_fx`)
//! stay at full size.
//!
//! The order of drawing. See-through surfaces (windows, lightsaber blades,
//! glows) are drawn far to near, and each emitter's particles are one item
//! among them, sorted by the emitter's place. A run is a stretch of that
//! order with particles only. Each run is drawn into the half-size texture
//! and laid over the frame at its own point of the order, and the other
//! see-through surfaces up to the next run are then drawn over it at full
//! size. So the order is the same as at High, as long as the frame has at
//! most `RUNS` runs. A frame with more runs puts every particle after the
//! last run's start into that run, and the see-through surfaces among them
//! are drawn over all of them. Such a surface then shows over the smoke in
//! front of it. A blade adds light, so it reads as light shining through
//! the smoke. The screens' emitters are drawn after everything else, so
//! they are always a single run.
//!
//! The texture's colour holds the particles' light, already multiplied by
//! how much each covers. Its alpha holds how much of the scene still shows
//! through them. Each particle's own blend writes both: an added particle
//! leaves the alpha as it is, and an alpha-blended one multiplies it by what
//! it lets through. Laying the texture over the frame then multiplies the
//! frame by the alpha and adds the colour, which is both blends at once.

use std::collections::HashMap;

use bevy::asset::{load_internal_asset, uuid_handle};
use bevy::camera::{MainPassResolutionOverride, Viewport};
use bevy::core_pipeline::core_3d::{
    CORE_3D_DEPTH_FORMAT, Transparent3d, main_opaque_pass_3d, main_transparent_pass_3d,
};
use bevy::core_pipeline::{Core3d, Core3dSystems, FullscreenShader};
use bevy::prelude::*;
use bevy::render::RenderApp;
use bevy::render::camera::ExtractedCamera;
use bevy::render::extract_component::{ExtractComponent, ExtractComponentPlugin};
use bevy::render::render_phase::{SortedRenderPhase, TrackedRenderPass, ViewSortedRenderPhases};
use bevy::render::render_resource::binding_types::{
    texture_2d, texture_depth_2d, texture_depth_2d_multisampled, uniform_buffer,
};
use bevy::render::render_resource::{
    BindGroup, BindGroupEntries, BindGroupLayoutDescriptor, BindGroupLayoutEntries, BlendComponent,
    BlendFactor, BlendOperation, BlendState, CachedRenderPipelineId, ColorTargetState, ColorWrites,
    CompareFunction, DepthStencilState, Extent3d, FragmentState, LoadOp, MultisampleState,
    Operations, PipelineCache, RenderPassColorAttachment, RenderPassDepthStencilAttachment,
    RenderPassDescriptor, RenderPipelineDescriptor, ShaderStages, StoreOp, TextureDescriptor,
    TextureDimension, TextureFormat, TextureSampleType, TextureUsages, TextureViewId,
};
use bevy::render::renderer::{RenderContext, RenderDevice, ViewQuery};
use bevy::render::sync_world::MainEntity;
use bevy::render::texture::{CachedTexture, TextureCache};
use bevy::render::view::{ExtractedView, RetainedViewEntity, ViewDepthStencilTexture, ViewTarget};
use bevy::shader::ShaderDefVal;

use crate::material::EMITTERS_LAST;

const SHADER: Handle<Shader> = uuid_handle!("6f2c9a41-d83e-4b17-a5c0-3e8d1f7b9264");

/// The options' Effects Quality (`settings`, `display.effects`).
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum EffectsQuality {
    /// Particles are drawn into a texture of half the frame's width and
    /// height.
    Low,
    /// Particles are drawn at the frame's own size.
    #[default]
    High,
}

impl EffectsQuality {
    /// The quality named by a value from the settings file.
    pub fn named(value: &str) -> EffectsQuality {
        match value {
            "low" => EffectsQuality::Low,
            _ => EffectsQuality::High,
        }
    }

    /// Its value in the settings file.
    pub fn name(self) -> &'static str {
        match self {
            EffectsQuality::Low => "low",
            EffectsQuality::High => "high",
        }
    }

    /// How many of the frame's pixels a particle's quad is drawn over: a
    /// quarter at Low.
    pub fn pixel_part(self) -> f64 {
        match self {
            EffectsQuality::Low => 0.25,
            EffectsQuality::High => 1.0,
        }
    }
}

/// On a 3D camera whose particles are drawn at half size.
#[derive(Component, ExtractComponent, Clone, Copy)]
#[extract_app(bevy::render::RenderApp)]
pub struct HalfSizeParticles;

/// On a scene camera at High whose large emitters' particles may be drawn
/// at half size (`Selective`): under Enhanced lighting without MSAA, where
/// the legacy blend (`legacy_blend`) draws them.
#[derive(Component, ExtractComponent, Clone, Copy)]
#[extract_app(bevy::render::RenderApp)]
pub struct SelectiveHalfSize;

/// How Effects Quality High draws a large emitter's particles
/// (`KJK_SELECTIVE_HALF_RES`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Selective {
    /// At half size while the emitter covers much of the view with large
    /// quads (`wants_half`). The default.
    Auto,
    /// Always at full size, as before.
    Off,
    /// Every emitter at half size from the first frame, as at Low, for
    /// comparing.
    Force,
}

pub(crate) fn selective() -> Selective {
    static MODE: std::sync::OnceLock<Selective> = std::sync::OnceLock::new();
    *MODE.get_or_init(
        || match std::env::var("KJK_SELECTIVE_HALF_RES").as_deref() {
            Ok("off") => Selective::Off,
            Ok("force") => Selective::Force,
            _ => Selective::Auto,
        },
    )
}

/// On each level emitter: whether its particles are drawn at half size at
/// High (`route`). `hold` counts the frames in a row in which the emitter
/// wanted the other size. The size changes only after `HOLD_FRAMES` such
/// frames, so an emitter near the threshold does not flicker between sizes.
#[derive(Component, ExtractComponent, Clone, Copy, Default, Debug, PartialEq, Eq)]
#[extract_app(bevy::render::RenderApp)]
pub struct HalfResParticle {
    pub(crate) active: bool,
    hold: u8,
}

/// The frames in a row an emitter must want the other size before it
/// changes (`HalfResParticle`).
const HOLD_FRAMES: u8 = 15;

/// An emitter is drawn at half size at High when its quads cover more than
/// this part of the view's pixels (and stays half size while above
/// `KEEP_SHARE` to avoid oscillating near the boundary)...
const LARGE_SHARE: f64 = 0.35;
const KEEP_SHARE: f64 = 0.28;

/// ...and its quads cover at least this many pixels each on average: at
/// least a 48-pixel square (for 720p) and at least `LARGE_QUAD_SHARE` of the
/// view's pixels (so small sharp sparks/debris at 4K stay full size).
const LARGE_QUAD_PX: f64 = 48.0 * 48.0;
const LARGE_QUAD_SHARE: f64 = 0.002;

/// Whether an emitter whose quads cover `pixels` of a view of `view_pixels`,
/// over `quads` quads, is drawn at half size at High. `active` applies a
/// lower exit threshold (`KEEP_SHARE`) for hysteresis.
fn wants_half(pixels: f64, quads: usize, view_pixels: f64, active: bool) -> bool {
    let share = if active { KEEP_SHARE } else { LARGE_SHARE };
    let min_quad = LARGE_QUAD_PX.max(view_pixels * LARGE_QUAD_SHARE);
    quads > 0 && pixels > share * view_pixels && pixels / quads as f64 >= min_quad
}

impl HalfResParticle {
    /// One frame's wish, kept only after `HOLD_FRAMES` frames in a row.
    fn step(&mut self, wanted: bool) {
        if wanted == self.active {
            self.hold = 0;
            return;
        }
        self.hold += 1;
        if self.hold >= HOLD_FRAMES {
            self.active = wanted;
            self.hold = 0;
        }
    }
}

pub struct EffectsQualityPlugin;

impl Plugin for EffectsQualityPlugin {
    fn build(&self, app: &mut App) {
        load_internal_asset!(
            app,
            SHADER,
            "effects_quality.wesl",
            crate::shader_checks::wesl
        );
        app.init_resource::<EffectsQuality>()
            .add_plugins((
                ExtractComponentPlugin::<HalfSizeParticles>::default(),
                ExtractComponentPlugin::<SelectiveHalfSize>::default(),
                ExtractComponentPlugin::<HalfResParticle>::default(),
            ))
            // The facts and the routing read the particle lists after every
            // spray wrote its list for the frame, and before the render
            // world takes them.
            .add_systems(Last, (mark, route, level_particle_facts).chain());
        let Some(render_app) = app.get_sub_app_mut(RenderApp) else {
            return;
        };
        render_app
            .init_resource::<Held>()
            .init_resource::<Variants>()
            .add_systems(
                Core3d,
                (
                    hold_back
                        .after(main_opaque_pass_3d)
                        .before(main_transparent_pass_3d),
                    draw_half_size.after(main_transparent_pass_3d),
                    give_back.after(draw_half_size),
                )
                    .in_set(Core3dSystems::MainPass)
                    .in_set(ParticlesDrawn),
            );
    }
}

/// The systems that draw the particles at half size and lay them over the
/// frame. The distortions drawn after the transparent pass (`heat_haze`)
/// come after them, as they came after the particles before.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct ParticlesDrawn;

/// Every 3D camera takes the marker at Low and loses it at High. At High a
/// scene camera under Enhanced lighting without MSAA takes
/// `SelectiveHalfSize` instead, unless `KJK_SELECTIVE_HALF_RES=off`. A
/// marked camera's depth can also be read by a shader, which the half-size
/// passes need. That flag stays on when the marker goes. A camera is changed only in the frame the setting, the
/// lighting or its MSAA changes, or the camera is added. Under Enhanced
/// lighting without MSAA the legacy blend (`legacy_blend`) draws the
/// half-size particles, and this module's own passes leave such a camera
/// alone.
#[allow(clippy::type_complexity)]
fn mark(
    quality: Res<EffectsQuality>,
    lighting: Option<Res<crate::rolloff::LightingMode>>,
    mut cameras: Query<(
        Entity,
        &mut Camera3d,
        Ref<Msaa>,
        Has<HalfSizeParticles>,
        Has<SelectiveHalfSize>,
        Has<crate::scene::FlyCamera>,
    )>,
    mut commands: Commands,
) {
    let enhanced = lighting.as_deref().is_some_and(|l| l.enhanced());
    let changed = quality.is_changed() || lighting.as_ref().is_some_and(|l| l.is_changed());
    let low = *quality == EffectsQuality::Low;
    for (entity, mut camera, msaa, half, selective_marked, scene) in &mut cameras {
        if !changed && !camera.is_added() && !msaa.is_changed() {
            continue;
        }
        let want_selective =
            !low && scene && enhanced && *msaa == Msaa::Off && selective() != Selective::Off;
        let mut entity = commands.entity(entity);
        toggle(&mut entity, HalfSizeParticles, low, half);
        toggle(
            &mut entity,
            SelectiveHalfSize,
            want_selective,
            selective_marked,
        );
        // The flag is only ever added. Other passes (ReShade's depth view,
        // DLSS) read the depth too, and the flag costs nothing when unused.
        let usages = TextureUsages::from(camera.depth_texture_usages);
        if (low || want_selective) && !usages.contains(TextureUsages::TEXTURE_BINDING) {
            camera.depth_texture_usages = (usages | TextureUsages::TEXTURE_BINDING).into();
        }
    }
}

/// Adds `marker` to `entity` when it is wanted and missing, and takes it off
/// when it is there and not wanted.
fn toggle<C: Component>(entity: &mut EntityCommands, marker: C, want: bool, has: bool) {
    match (want, has) {
        (true, false) => {
            entity.try_insert(marker);
        }
        (false, true) => {
            entity.try_remove::<C>();
        }
        _ => {}
    }
}

/// The matrix from the world to a camera's clip space, and the size in
/// pixels of what the camera draws (smaller than the window when kjk's
/// upscaler is on).
fn view_of(
    camera: &Camera,
    eye: &GlobalTransform,
    upscale: Option<&crate::upscale::Upscale>,
) -> Option<(Mat4, Vec2)> {
    let window = camera.physical_viewport_size()?;
    let size = upscale.map_or(window, |upscale| {
        crate::upscale::drawn(window, upscale.scale)
    });
    Some((
        camera.clip_from_view() * eye.to_matrix().inverse(),
        size.as_vec2(),
    ))
}

/// The pixels the quads of one particle list cover in a view, and how many
/// quads are in view. Each quad's corners are placed by `to_world` and
/// counted with `emitter_view::covered`.
fn list_pixels(list: &[u8], to_world: Mat4, clip_from_world: Mat4, size: Vec2) -> (f64, usize) {
    let vertices = list.as_chunks::<{ crate::material::PARTICLE_BYTES }>().0;
    let (mut quads, mut pixels) = (0usize, 0.0f64);
    for quad in vertices.as_chunks::<4>().0 {
        // Unused trailing slots past the live particle count are zeroed;
        // skip degenerate quads before transforming and clipping.
        if quad[0][..12] == quad[2][..12] {
            continue;
        }
        // A vertex starts with its place, three floats.
        let corners = quad.map(|vertex| {
            let [x, y, z] =
                std::array::from_fn(|k| f32::from_ne_bytes(vertex.as_chunks::<4>().0[k]));
            to_world.transform_point3(Vec3::new(x, y, z)).to_array()
        });
        let covered = crate::emitter_view::covered(&corners, clip_from_world, size);
        // The list's room past its quads holds nothing.
        if covered > 0.0 {
            quads += 1;
            pixels += covered;
        }
    }
    (pixels, quads)
}

/// The particle list of an emitter's material, when it draws one.
fn particle_list<'a>(
    material: &MeshMaterial3d<crate::material::OdysseyMaterial>,
    materials: &Assets<crate::material::OdysseyMaterial>,
    buffers: &'a Assets<bevy::render::storage::ShaderBuffer>,
) -> Option<&'a [u8]> {
    materials
        .get(&material.0)
        .filter(|made| {
            made.particles.id() != crate::material::NO_PARTICLES.id() && !made.listed_quads
        })
        .and_then(|made| buffers.get(&made.particles))
        .and_then(crate::shader_data::bytes)
}

/// Decides for each level emitter in the scene camera's view whether its
/// particles are drawn at half size at High (`HalfResParticle`). Without a
/// camera marked `SelectiveHalfSize` every emitter is drawn full size, and
/// the emitters are only visited in the first frame without one.
#[allow(clippy::type_complexity)]
fn route(
    cameras: Query<
        (&Camera, &GlobalTransform, Option<&crate::upscale::Upscale>),
        With<SelectiveHalfSize>,
    >,
    mut sprays: Query<(
        &mut HalfResParticle,
        &GlobalTransform,
        &ViewVisibility,
        Option<&MeshMaterial3d<crate::material::OdysseyMaterial>>,
    )>,
    materials: Res<Assets<crate::material::OdysseyMaterial>>,
    buffers: Res<Assets<bevy::render::storage::ShaderBuffer>>,
    mut all_full: Local<bool>,
) {
    let view = cameras
        .single()
        .ok()
        .and_then(|(camera, eye, upscale)| view_of(camera, eye, upscale));
    if view.is_none() && *all_full {
        return;
    }
    *all_full = view.is_none();
    for (mut half, place, shown, material) in &mut sprays {
        let wanted = match (view, selective()) {
            (None, _) => {
                // Full size at once, with no waiting.
                half.set_if_neq(HalfResParticle::default());
                continue;
            }
            (Some(_), Selective::Force) => {
                // Half size at once, with no waiting, so a comparison run
                // measures half size from its first frame.
                half.set_if_neq(HalfResParticle {
                    active: true,
                    hold: 0,
                });
                continue;
            }
            (Some((clip_from_world, size)), _) => {
                shown.get()
                    && material
                        .and_then(|material| particle_list(material, &materials, &buffers))
                        .is_some_and(|list| {
                            let (pixels, quads) =
                                list_pixels(list, place.to_matrix(), clip_from_world, size);
                            wants_half(pixels, quads, f64::from(size.x * size.y), half.active)
                        })
            }
        };
        let mut next = *half;
        next.step(wanted);
        half.set_if_neq(next);
    }
}

/// For a dump, how much drawing the level's particles take, measured the
/// same way on any GPU, as `gui_scene` measures the screens' views:
/// `level_particles`, the quads of the level's emitters drawn through the
/// particle list, the pixels of the scene camera's view they cover (each
/// as often as it is drawn over), the view's pixels (at the smaller size
/// kjk's upscaler draws it, when the upscaler is on), the samples each
/// pixel takes, the Effects Quality, and the pixels the particles are drawn
/// over at it (a quarter of those they cover at Low).
#[allow(clippy::type_complexity)]
fn level_particle_facts(
    quality: Res<EffectsQuality>,
    cameras: Query<
        (
            &Camera,
            &GlobalTransform,
            &Msaa,
            Option<&crate::upscale::Upscale>,
            Has<HalfSizeParticles>,
        ),
        crate::lifecycle_view::SceneCamera,
    >,
    sprays: Query<(
        &GlobalTransform,
        &MeshMaterial3d<crate::material::OdysseyMaterial>,
        Option<&HalfResParticle>,
    )>,
    materials: Res<Assets<crate::material::OdysseyMaterial>>,
    buffers: Res<Assets<bevy::render::storage::ShaderBuffer>>,
    mut facts: ResMut<console::DumpFacts>,
) {
    if !facts.wanted() {
        return;
    }
    let mut views = Vec::new();
    for (camera, eye, msaa, upscale, half_marked) in &cameras {
        if !camera.is_active {
            continue;
        }
        let Some((clip_from_world, size)) = view_of(camera, eye, upscale) else {
            continue;
        };
        let (mut quads, mut pixels, mut shaded) = (0usize, 0.0f64, 0.0f64);
        let mut half_res = 0usize;
        for (place, material, routed) in &sprays {
            let Some(list) = particle_list(material, &materials, &buffers) else {
                continue;
            };
            let (covered, count) = list_pixels(list, place.to_matrix(), clip_from_world, size);
            let half = half_marked || routed.is_some_and(|routed| routed.active);
            half_res += usize::from(half && count > 0);
            quads += count;
            pixels += covered;
            // A quarter of the pixels at half size.
            shaded += if half { covered * 0.25 } else { covered };
        }
        views.push(serde_json::json!({
            "quads": quads,
            "pixels": pixels.round(),
            "view_pixels": size.x * size.y,
            "samples": msaa.samples(),
            "effects": quality.name(),
            "shaded": shaded.round(),
            "half_res_particles": half_res,
        }));
    }
    facts
        .0
        .insert("level_particles".into(), serde_json::Value::Array(views));
}

/// The format of the half-size texture: float, so added light above 1 is
/// kept until the texture is laid over the frame.
const HALF_FORMAT: TextureFormat = TextureFormat::Rgba16Float;

/// The shader definition a half-size particle pipeline carries
/// (`odyssey.wesl`).
pub(crate) const HALF_SIZE_DEF: &str = "HALF_SIZE_PARTICLES";

/// What is known of a pipeline met in the transparent phase.
#[derive(Clone, Copy)]
struct Known {
    /// It draws the particle list (`material::PARTICLES_SHADER`).
    particle_list: bool,
    /// Its copy for the half-size texture, once one was asked for. `None`
    /// inside when its blend cannot be drawn there (only additive and
    /// alpha blends can).
    half: Option<Option<CachedRenderPipelineId>>,
}

/// The pipelines met so far, and the passes' own.
#[derive(Resource, Default)]
struct Variants {
    known: HashMap<CachedRenderPipelineId, Known>,
    /// Each half-size copy's original, to put the items back as they were.
    original: HashMap<CachedRenderPipelineId, CachedRenderPipelineId>,
    /// The depth downsample and the composite, by MSAA samples and the
    /// frame's format.
    passes: HashMap<(u32, TextureFormat), Passes>,
}

/// The depth downsample and the composite of the half-size particles, and
/// the layouts of their bindings.
#[derive(Clone)]
pub(crate) struct Passes {
    pub(crate) downsample_layout: BindGroupLayoutDescriptor,
    pub(crate) composite_layout: BindGroupLayoutDescriptor,
    pub(crate) downsample: CachedRenderPipelineId,
    pub(crate) composite: CachedRenderPipelineId,
}

/// The full set of half-size pipelines used by `legacy_blend`: depth
/// downsample, ping-pong composite, scissored in-place copy/composite, and
/// reactive-mask variants for FSR 3.1 / DLSS.
#[derive(Clone)]
pub(crate) struct LegacyPasses {
    pub(crate) base: Passes,
    pub(crate) composite_reactive: CachedRenderPipelineId,
    pub(crate) copy_touched: CachedRenderPipelineId,
    pub(crate) inplace: CachedRenderPipelineId,
    pub(crate) inplace_reactive: CachedRenderPipelineId,
}

/// At most this many runs of particles are drawn apart (`Run`). The
/// particles after the last run's start all go into the last run.
const RUNS: usize = 4;

/// A run of particles, one after another in the far-to-near order, and the
/// other see-through surfaces between it and the next run.
#[derive(Default)]
struct Run {
    /// The particles, with their half-size pipelines.
    particles: SortedRenderPhase<Transparent3d>,
    /// The see-through surfaces drawn over them, at full size.
    after: SortedRenderPhase<Transparent3d>,
}

/// What `hold_back` took out of the view's transparent phase this frame.
#[derive(Resource, Default)]
struct Held {
    /// The runs, of which the first `used` hold anything this frame.
    runs: Vec<Run>,
    used: usize,
    /// Every item's key in the phase's order, to put them back in it.
    order: Vec<(Entity, MainEntity)>,
    /// Which items are particles, in the phase's order.
    kinds: Vec<bool>,
    /// The textures and passes of this frame, when anything was held.
    frame: Option<HalfFrame>,
}

/// A frame's half-size particle texture and depth, and the passes that
/// fill and composite them. Both the High-quality path here and the
/// legacy blend's half runs use it.
pub(crate) struct HalfFrame {
    pub(crate) colour: CachedTexture,
    pub(crate) depth: CachedTexture,
    pub(crate) passes: Passes,
}

impl HalfFrame {
    /// The textures for a frame of `size` pixels, each half as wide and
    /// half as high, rounded up.
    pub(crate) fn new(
        textures: &mut TextureCache,
        device: &RenderDevice,
        size: UVec2,
        passes: Passes,
    ) -> HalfFrame {
        let texture = |label: &'static str, format: TextureFormat| TextureDescriptor {
            label: Some(label),
            size: Extent3d {
                width: size.x.div_ceil(2),
                height: size.y.div_ceil(2),
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format,
            usage: TextureUsages::RENDER_ATTACHMENT | TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        };
        HalfFrame {
            colour: textures.get(device, texture("half_size_particles", HALF_FORMAT)),
            depth: textures.get(device, texture("half_size_depth", CORE_3D_DEPTH_FORMAT)),
            passes,
        }
    }

    /// The frame's depth made half size (`effects_quality.wesl`'s
    /// `downsample`) using a cached bind group. Each texel keeps the nearest
    /// of the four pixels under it.
    pub(crate) fn downsample_depth_with_bindings(
        &self,
        ctx: &mut RenderContext,
        cache: &PipelineCache,
        bindings: &BindGroup,
    ) {
        let Some(downsample) = cache.get_render_pipeline(self.passes.downsample) else {
            return;
        };
        let mut pass = ctx
            .command_encoder()
            .begin_render_pass(&RenderPassDescriptor {
                label: Some("half_size_depth"),
                color_attachments: &[],
                depth_stencil_attachment: Some(RenderPassDepthStencilAttachment {
                    view: &self.depth.default_view,
                    depth_ops: Some(Operations {
                        load: LoadOp::Clear(0.0),
                        store: StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
        pass.set_pipeline(downsample);
        pass.set_bind_group(0, bindings, &[]);
        pass.draw(0..3, 0..1);
    }

    /// A pass that draws particles into the half-size texture. The texture
    /// starts cleared to no light with everything showing through, and the
    /// particles are tested against the half-size depth. Under a viewport the
    /// pass draws into the matching half-size corner.
    pub(crate) fn particle_pass<'a>(
        &'a self,
        ctx: &'a mut RenderContext,
        viewport: Option<&Viewport>,
    ) -> TrackedRenderPass<'a> {
        let mut pass = ctx.begin_tracked_render_pass(RenderPassDescriptor {
            label: Some("half_size_particles"),
            color_attachments: &[Some(RenderPassColorAttachment {
                view: &self.colour.default_view,
                depth_slice: None,
                resolve_target: None,
                ops: Operations {
                    load: LoadOp::Clear(LinearRgba::BLACK.into()),
                    store: StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(RenderPassDepthStencilAttachment {
                view: &self.depth.default_view,
                depth_ops: Some(Operations {
                    load: LoadOp::Load,
                    store: StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        if let Some(viewport) = viewport {
            pass.set_camera_viewport(&Viewport {
                physical_position: viewport.physical_position / 2,
                physical_size: (viewport.physical_size + 1) / 2,
                depth: viewport.depth.clone(),
            });
        }
        pass
    }
}

/// The alpha part of a particle's blend in the half-size texture: what
/// keeps the alpha as how much of the scene shows through.
fn through(colour: BlendComponent) -> Option<BlendComponent> {
    let keep = match colour.dst_factor {
        BlendFactor::One => BlendFactor::One,
        BlendFactor::OneMinusSrcAlpha => BlendFactor::OneMinusSrcAlpha,
        _ => return None,
    };
    Some(BlendComponent {
        src_factor: BlendFactor::Zero,
        dst_factor: keep,
        operation: BlendOperation::Add,
    })
}

/// A particle pipeline's copy for the half-size texture: one sample a
/// pixel, the texture's format, and its blend writing what shows through.
/// Its fragment shader gets `HALF_SIZE_PARTICLES`, so a soft particle reads
/// the full-size depth prepass at twice its own pixel position. The view's
/// viewport uniform is the full-size one in this pass, so the shader cannot
/// work the position out from it.
fn half_size_copy(original: &RenderPipelineDescriptor) -> Option<RenderPipelineDescriptor> {
    let mut copy = original.clone();
    copy.label = Some("half_size_particles".into());
    copy.multisample = MultisampleState::default();
    let fragment = copy.fragment.as_mut()?;
    fragment.shader_defs.push(HALF_SIZE_DEF.into());
    for target in fragment.targets.iter_mut().flatten() {
        let blend = target.blend?;
        target.blend = Some(BlendState {
            color: blend.color,
            alpha: through(blend.color)?,
        });
        target.format = HALF_FORMAT;
    }
    if let Some(depth) = copy.depth_stencil.as_mut() {
        depth.format = CORE_3D_DEPTH_FORMAT;
    }
    Some(copy)
}

impl Variants {
    fn known(&mut self, cache: &PipelineCache, id: CachedRenderPipelineId) -> &mut Known {
        self.known.entry(id).or_insert_with(|| Known {
            particle_list: cache.get_render_pipeline_descriptor(id).vertex.shader.id()
                == crate::material::PARTICLES_SHADER.id(),
            half: None,
        })
    }

    /// The half-size copy of `id`, asked for the first time it is needed.
    fn half(
        &mut self,
        cache: &PipelineCache,
        id: CachedRenderPipelineId,
    ) -> Option<CachedRenderPipelineId> {
        if let Some(half) = self.known(cache, id).half {
            return half;
        }
        let half = half_size_copy(cache.get_render_pipeline_descriptor(id))
            .map(|copy| cache.queue_render_pipeline(copy));
        self.known(cache, id).half = Some(half);
        if let Some(half) = half {
            self.original.insert(half, id);
        }
        half
    }

    fn passes(
        &mut self,
        cache: &PipelineCache,
        fullscreen: &FullscreenShader,
        samples: u32,
        format: TextureFormat,
    ) -> Passes {
        self.passes
            .entry((samples, format))
            .or_insert_with(|| make_passes(cache, fullscreen, samples, format, false))
            .clone()
    }
}

/// The passes `legacy_blend` draws half-size particles with, for a frame of
/// `format` and one sample a pixel: ping-pong composite, scissored in-place
/// copy/composite, and reactive-mask variants.
pub(crate) fn legacy_passes(
    cache: &PipelineCache,
    fullscreen: &FullscreenShader,
    format: TextureFormat,
) -> LegacyPasses {
    let base = make_passes(cache, fullscreen, 1, format, true);
    let defs: Vec<ShaderDefVal> = vec!["COMPOSITE".into(), "LEGACY".into()];
    let make = |label: &'static str, entry: &'static str| {
        cache.queue_render_pipeline(RenderPipelineDescriptor {
            label: Some(label.into()),
            layout: vec![base.composite_layout.clone()],
            vertex: fullscreen.to_vertex_state(),
            fragment: Some(FragmentState {
                constants: Vec::new(),
                shader: SHADER,
                shader_defs: defs.clone(),
                entry_point: Some(entry.into()),
                targets: vec![Some(ColorTargetState {
                    format,
                    blend: None,
                    write_mask: ColorWrites::ALL,
                })],
            }),
            ..default()
        })
    };
    let max_blend = BlendState {
        color: BlendComponent {
            src_factor: BlendFactor::One,
            dst_factor: BlendFactor::One,
            operation: BlendOperation::Max,
        },
        alpha: BlendComponent {
            src_factor: BlendFactor::One,
            dst_factor: BlendFactor::One,
            operation: BlendOperation::Max,
        },
    };
    let make_reactive = |label: &'static str, entry: &'static str| {
        cache.queue_render_pipeline(RenderPipelineDescriptor {
            label: Some(label.into()),
            layout: vec![base.composite_layout.clone()],
            vertex: fullscreen.to_vertex_state(),
            fragment: Some(FragmentState {
                constants: Vec::new(),
                shader: SHADER,
                shader_defs: defs.clone(),
                entry_point: Some(entry.into()),
                targets: vec![
                    Some(ColorTargetState {
                        format,
                        blend: None,
                        write_mask: ColorWrites::ALL,
                    }),
                    Some(ColorTargetState {
                        format: TextureFormat::R8Unorm,
                        blend: Some(max_blend),
                        write_mask: ColorWrites::RED,
                    }),
                ],
            }),
            ..default()
        })
    };
    let composite_reactive = make_reactive(
        "half_size_composite_legacy_reactive",
        "composite_legacy_reactive",
    );
    let copy_touched = make("half_size_copy_touched_legacy", "copy_touched_legacy");
    let inplace = make(
        "half_size_composite_legacy_inplace",
        "composite_legacy_inplace",
    );
    let inplace_reactive = make_reactive(
        "half_size_composite_legacy_inplace_reactive",
        "composite_legacy_inplace_reactive",
    );
    LegacyPasses {
        base,
        composite_reactive,
        copy_touched,
        inplace,
        inplace_reactive,
    }
}

fn make_passes(
    cache: &PipelineCache,
    fullscreen: &FullscreenShader,
    samples: u32,
    format: TextureFormat,
    legacy: bool,
) -> Passes {
    let multisampled = samples > 1;
    let scene_depth = if multisampled {
        texture_depth_2d_multisampled()
    } else {
        texture_depth_2d()
    };
    let downsample_layout = BindGroupLayoutDescriptor::new(
        "half_size_depth",
        &BindGroupLayoutEntries::single(ShaderStages::FRAGMENT, scene_depth),
    );
    let texture = texture_2d(TextureSampleType::Float { filterable: false });
    let composite_layout = if legacy {
        BindGroupLayoutDescriptor::new(
            "half_size_composite_legacy",
            &BindGroupLayoutEntries::sequential(
                ShaderStages::FRAGMENT,
                (
                    scene_depth,
                    texture,
                    texture_depth_2d(),
                    texture,
                    uniform_buffer::<UVec4>(false),
                ),
            ),
        )
    } else {
        BindGroupLayoutDescriptor::new(
            "half_size_composite",
            &BindGroupLayoutEntries::sequential(
                ShaderStages::FRAGMENT,
                (scene_depth, texture, texture_depth_2d()),
            ),
        )
    };
    let mut defs: Vec<ShaderDefVal> = Vec::new();
    if multisampled {
        defs.push("MULTISAMPLED".into());
    }
    let downsample = cache.queue_render_pipeline(RenderPipelineDescriptor {
        label: Some("half_size_depth".into()),
        layout: vec![downsample_layout.clone()],
        vertex: fullscreen.to_vertex_state(),
        fragment: Some(FragmentState {
            constants: Vec::new(),
            shader: SHADER,
            shader_defs: defs.clone(),
            entry_point: Some("downsample".into()),
            targets: vec![],
        }),
        depth_stencil: Some(DepthStencilState {
            format: CORE_3D_DEPTH_FORMAT,
            depth_write_enabled: Some(true),
            depth_compare: Some(CompareFunction::Always),
            stencil: default(),
            bias: default(),
        }),
        ..default()
    });
    defs.push("COMPOSITE".into());
    if legacy {
        defs.push("LEGACY".into());
    }
    let composite = cache.queue_render_pipeline(RenderPipelineDescriptor {
        label: Some("half_size_composite".into()),
        layout: vec![composite_layout.clone()],
        vertex: fullscreen.to_vertex_state(),
        fragment: Some(FragmentState {
            constants: Vec::new(),
            shader: SHADER,
            shader_defs: defs,
            entry_point: Some(
                if legacy {
                    "composite_legacy"
                } else {
                    "composite"
                }
                .into(),
            ),
            // The frame times what shows through, plus the particles' light.
            // The legacy composite writes the result of its own blend.
            targets: vec![Some(ColorTargetState {
                format,
                blend: (!legacy).then_some(BlendState {
                    color: BlendComponent {
                        src_factor: BlendFactor::One,
                        dst_factor: BlendFactor::SrcAlpha,
                        operation: BlendOperation::Add,
                    },
                    alpha: BlendComponent {
                        src_factor: BlendFactor::Zero,
                        dst_factor: BlendFactor::One,
                        operation: BlendOperation::Add,
                    },
                }),
                write_mask: ColorWrites::ALL,
            })],
        }),
        multisample: MultisampleState {
            count: samples,
            ..default()
        },
        ..default()
    });
    Passes {
        downsample_layout,
        composite_layout,
        downsample,
        composite,
    }
}

/// What `hold_back` reads of a view.
type HeldView = (
    &'static ExtractedView,
    &'static ExtractedCamera,
    &'static ViewTarget,
    &'static Msaa,
    Option<&'static MainPassResolutionOverride>,
);

/// The size of the frame's corner the scene is drawn into: the camera's
/// viewport, made smaller by an upscaler (`game::upscale`) or DLSS, out to
/// its far corner. Without either it is the whole target.
fn drawn_extent(
    camera: &ExtractedCamera,
    resolution: Option<&MainPassResolutionOverride>,
) -> Option<UVec2> {
    match Viewport::from_viewport_and_override(camera.viewport.as_ref(), resolution) {
        Some(viewport) => Some(viewport.physical_position + viewport.physical_size),
        None => camera.physical_target_size,
    }
}

/// Takes the particles, and the see-through surfaces after the first one,
/// out of the view's transparent phase, so Bevy's pass draws only those
/// before it. Holds nothing, and the frame is drawn as at High, while a
/// half-size pipeline is still being compiled.
#[allow(clippy::too_many_arguments)]
fn hold_back(
    view: ViewQuery<
        HeldView,
        (
            With<HalfSizeParticles>,
            Without<crate::legacy_blend::LinearLegacyBlend>,
        ),
    >,
    mut phases: ResMut<ViewSortedRenderPhases<Transparent3d>>,
    mut held: ResMut<Held>,
    mut variants: ResMut<Variants>,
    cache: Res<PipelineCache>,
    fullscreen: Res<FullscreenShader>,
    mut textures: ResMut<TextureCache>,
    device: Res<RenderDevice>,
) {
    let (extracted, camera, target, msaa, resolution) = view.into_inner();
    held.frame = None;
    if crate::material::overdraw_debug() != 0 {
        return;
    }
    let Some(phase) = phases.get_mut(&extracted.retained_view_entity) else {
        return;
    };
    // Under an upscaler the scene fills only a corner of the target. The
    // half-size textures cover that corner, so the composite's edge clamp
    // stops at the drawn frame's last texel.
    let Some(size) = drawn_extent(camera, resolution) else {
        return;
    };
    let held = &mut *held;
    held.kinds.clear();
    let mut first = None;
    let mut ready = true;
    // An item drawn as part of the one before it (an empty batch range)
    // goes where that one goes.
    let mut last = false;
    for item in phase.items.values() {
        let particle = if item.batch_range.is_empty() {
            last
        } else {
            let emitted = item.distance >= EMITTERS_LAST / 2.0;
            let particle = (emitted || variants.known(&cache, item.pipeline).particle_list)
                && match variants.half(&cache, item.pipeline) {
                    Some(half) => {
                        ready &= cache.get_render_pipeline(half).is_some();
                        true
                    }
                    None => false,
                };
            last = particle;
            particle
        };
        if particle && first.is_none() {
            first = Some(held.kinds.len());
        }
        held.kinds.push(particle);
    }
    let Some(first) = first else {
        return;
    };
    let passes = variants.passes(
        &cache,
        &fullscreen,
        msaa.samples(),
        target.main_texture_format(),
    );
    if !ready
        || cache.get_render_pipeline(passes.downsample).is_none()
        || cache.get_render_pipeline(passes.composite).is_none()
    {
        return;
    }
    held.order.clear();
    held.runs.resize_with(RUNS, Run::default);
    held.used = 0;
    let mut previous = false;
    for (at, (key, mut item)) in std::mem::take(&mut phase.items).into_iter().enumerate() {
        held.order.push(key);
        let particle = held.kinds[at];
        if at < first {
            phase.items.insert(key, item);
            continue;
        }
        if particle && !previous && held.used < RUNS {
            held.used += 1;
        }
        previous = particle;
        let run = &mut held.runs[held.used - 1];
        if particle {
            if let Some(Some(half)) = variants.known.get(&item.pipeline).and_then(|k| k.half) {
                item.pipeline = half;
            }
            run.particles.items.insert(key, item);
        } else {
            run.after.items.insert(key, item);
        }
    }
    held.frame = Some(HalfFrame::new(&mut textures, &device, size, passes));
}

/// What `draw_half_size` reads of a view.
type DrawnView = (
    &'static ExtractedView,
    &'static ExtractedCamera,
    &'static ViewTarget,
    &'static ViewDepthStencilTexture,
    Option<&'static MainPassResolutionOverride>,
);

#[derive(Default)]
struct ViewHalfSizeCache {
    downsample: Vec<(TextureViewId, BindGroup)>,
    composite: Vec<([TextureViewId; 3], BindGroup)>,
}

/// The depth made half size, then for each run its particles drawn into
/// the half-size texture, the texture laid over the frame, and the
/// see-through surfaces between this run and the next drawn over it.
#[allow(clippy::too_many_arguments)]
fn draw_half_size(
    world: &World,
    view: ViewQuery<
        DrawnView,
        (
            With<HalfSizeParticles>,
            Without<crate::legacy_blend::LinearLegacyBlend>,
        ),
    >,
    held: Res<Held>,
    cache: Res<PipelineCache>,
    device: Res<RenderDevice>,
    mut bg_cache: Local<HashMap<RetainedViewEntity, ViewHalfSizeCache>>,
    mut ctx: RenderContext,
) {
    let view_entity = view.entity();
    let (extracted, camera, target, depth, resolution) = view.into_inner();
    let Some(frame) = &held.frame else {
        return;
    };
    let Some(composite) = cache.get_render_pipeline(frame.passes.composite) else {
        return;
    };
    let viewport = Viewport::from_viewport_and_override(camera.viewport.as_ref(), resolution);
    let depth_view = crate::prepasses::depth_view(depth);
    let entry = bg_cache.entry(extracted.retained_view_entity).or_default();

    let ds_key = depth_view.id();
    let ds_idx = match entry.downsample.iter().position(|(k, _)| *k == ds_key) {
        Some(pos) => pos,
        None => {
            if entry.downsample.len() >= 4 {
                entry.downsample.remove(0);
            }
            entry.downsample.push((
                ds_key,
                device.create_bind_group(
                    "half_size_depth",
                    &cache.get_bind_group_layout(&frame.passes.downsample_layout),
                    &BindGroupEntries::single(depth_view),
                ),
            ));
            entry.downsample.len() - 1
        }
    };
    frame.downsample_depth_with_bindings(&mut ctx, &cache, &entry.downsample[ds_idx].1);

    let comp_key = [
        depth_view.id(),
        frame.colour.default_view.id(),
        frame.depth.default_view.id(),
    ];
    let comp_idx = match entry.composite.iter().position(|(k, _)| *k == comp_key) {
        Some(pos) => pos,
        None => {
            if entry.composite.len() >= 8 {
                entry.composite.remove(0);
            }
            entry.composite.push((
                comp_key,
                device.create_bind_group(
                    "half_size_composite",
                    &cache.get_bind_group_layout(&frame.passes.composite_layout),
                    &BindGroupEntries::sequential((
                        depth_view,
                        &frame.colour.default_view,
                        &frame.depth.default_view,
                    )),
                ),
            ));
            entry.composite.len() - 1
        }
    };
    let bindings = &entry.composite[comp_idx].1;
    for run in &held.runs[..held.used] {
        let mut pass = frame.particle_pass(&mut ctx, viewport.as_ref());
        if let Err(err) = run.particles.render(&mut pass, world, view_entity) {
            error!("drawing the half-size particles: {err:?}");
        }
        drop(pass);

        // The composite reads the frame's depth, so it cannot have it bound
        // to draw into as well: the surfaces after it get a pass of their
        // own.
        let mut pass = ctx.begin_tracked_render_pass(RenderPassDescriptor {
            label: Some("half_size_composite"),
            color_attachments: &[Some(target.get_color_attachment())],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        if let Some(viewport) = &viewport {
            pass.set_camera_viewport(viewport);
        }
        pass.set_render_pipeline(composite);
        pass.set_bind_group(0, bindings, &[]);
        pass.draw(0..3, 0..1);
        drop(pass);

        if run.after.items.is_empty() {
            continue;
        }
        let mut pass = ctx.begin_tracked_render_pass(RenderPassDescriptor {
            label: Some("after_half_size_particles"),
            color_attachments: &[Some(target.get_color_attachment())],
            depth_stencil_attachment: Some(depth.get_attachment(StoreOp::Store)),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        if let Some(viewport) = &viewport {
            pass.set_camera_viewport(viewport);
        }
        if let Err(err) = run.after.render(&mut pass, world, view_entity) {
            error!("drawing the see-through surfaces after the particles: {err:?}");
        }
    }
}

/// Puts every held item back into the view's phase, in its order and with
/// its own pipeline: the phase keeps its items from frame to frame.
fn give_back(
    view: ViewQuery<
        &ExtractedView,
        (
            With<HalfSizeParticles>,
            Without<crate::legacy_blend::LinearLegacyBlend>,
        ),
    >,
    mut phases: ResMut<ViewSortedRenderPhases<Transparent3d>>,
    mut held: ResMut<Held>,
    variants: Res<Variants>,
) {
    if held.frame.take().is_none() {
        return;
    }
    let Some(phase) = phases.get_mut(&view.into_inner().retained_view_entity) else {
        return;
    };
    let held = &mut *held;
    let mut before = std::mem::take(&mut phase.items);
    for key in held.order.drain(..) {
        let mut item = before.swap_remove(&key);
        for run in &mut held.runs[..held.used] {
            if item.is_some() {
                break;
            }
            item = run
                .particles
                .items
                .swap_remove(&key)
                .map(|mut item| {
                    if let Some(original) = variants.original.get(&item.pipeline) {
                        item.pipeline = *original;
                    }
                    item
                })
                .or_else(|| run.after.items.swap_remove(&key));
        }
        if let Some(item) = item {
            phase.items.insert(key, item);
        }
    }
    held.used = 0;
}

/// At High, an emitter is drawn at half size only when its quads cover more
/// than 35% of the view (28% to stay half size) and are large enough relative
/// to the view (at least 48x48 and 0.2% of view pixels on average). It
/// changes size only after wanting the other size for 15 frames in a row.
#[cfg(feature = "probes")]
pub(crate) fn selective_probe() -> Result<String, String> {
    let view = 1920.0 * 1080.0;
    let uhd = 3840.0 * 2160.0;
    let rule = [
        // Half the view in 100 quads of about 100 pixels square.
        (view * 0.5, 100, view, false, true),
        // Half the view in 10 000 small quads, 14 pixels square.
        (view * 0.5, 10_000, view, false, false),
        // A tenth of the view in large quads.
        (view * 0.1, 10, view, false, false),
        // Hysteresis: 30% of the view keeps an active emitter half-size but
        // does not newly switch an inactive one.
        (view * 0.30, 50, view, false, false),
        (view * 0.30, 50, view, true, true),
        // 4K small sparks (~48x48 px at 4K = 16x16 at 720p) stay full size.
        (uhd * 0.5, 1800, uhd, false, false),
        // 4K large smoke quads (~200x200 px) route to half size.
        (uhd * 0.5, 100, uhd, false, true),
        (0.0, 0, view, false, false),
    ]
    .iter()
    .all(|&(pixels, quads, v, active, want)| wants_half(pixels, quads, v, active) == want);
    let mut emitter = HalfResParticle::default();
    let mut after = Vec::new();
    for frame in 1..=HOLD_FRAMES + 3 {
        // A frame that wants full size again starts the count over.
        emitter.step(frame != 3);
        after.push(emitter.active);
    }
    // Frames 4 to 18 want half size: the 15th of them is frame 18.
    let turned = after.iter().position(|&active| active);
    let waited = turned == Some(usize::from(HOLD_FRAMES) + 2);
    let mut emitter = HalfResParticle::default();
    for _ in 0..HOLD_FRAMES {
        emitter.step(true);
    }
    let on = emitter.active;
    for _ in 0..HOLD_FRAMES - 1 {
        emitter.step(false);
    }
    let still = emitter.active;
    emitter.step(false);
    // Verify zero-allocation `emitter_view::covered`: identity clip-from-world
    // maps [-1, 1] x [-1, 1] directly to the viewport of `size`.
    let size = Vec2::new(1000.0, 500.0);
    let id = Mat4::IDENTITY;
    let full_quad = [
        [-0.5, -0.5, 0.5],
        [0.5, -0.5, 0.5],
        [0.5, 0.5, 0.5],
        [-0.5, 0.5, 0.5],
    ];
    let half_clipped = [
        [0.0, -0.5, 0.5],
        [2.0, -0.5, 0.5],
        [2.0, 0.5, 0.5],
        [0.0, 0.5, 0.5],
    ];
    let outside_quad = [
        [2.0, -0.5, 0.5],
        [3.0, -0.5, 0.5],
        [3.0, 0.5, 0.5],
        [2.0, 0.5, 0.5],
    ];
    let full_px = crate::emitter_view::covered(&full_quad, id, size);
    let clip_px = crate::emitter_view::covered(&half_clipped, id, size);
    let out_px = crate::emitter_view::covered(&outside_quad, id, size);
    // [-0.5..0.5] x [-0.5..0.5] is 0.25 of 1000x500 = 125_000 px.
    // [0.0..2.0] clipped to [0.0..1.0] x [-0.5..0.5] is 0.25 of 1000x500 = 125_000 px.
    let covered_ok =
        (full_px - 125_000.0).abs() < 1.0 && (clip_px - 125_000.0).abs() < 1.0 && out_px == 0.0;

    sim::probe::check(
        rule && waited && on && still && !emitter.active && covered_ok,
        format!(
            "rule={rule} first_active_frame={turned:?} on_after_15={on} on_after_14_off={still} off_after_15={} covered_ok={covered_ok} ({full_px:.1}/{clip_px:.1}/{out_px:.1})",
            !emitter.active
        ),
    )
}
