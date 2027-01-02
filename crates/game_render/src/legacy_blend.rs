//! Legacy blending for Single-Sample Linear HDR (`LinearLegacyBlend`).
//!
//! Classic KOTOR / Jedi Academy transparent surfaces (`Blend`, `BlendVertex`,
//! `Additive`, `AddOne`, `Lighten`, `Modulate`, `Hologram`, glows, and shells)
//! expect blending arithmetic to happen in gamma space and often rely on values
//! clamping or multiplying twice (`Modulate`: `2 * src * dst`). Blending them
//! directly into a linear HDR target produces grey-purple shifts on sand, haze,
//! and sky layers (such as Dune Sea `tat_m18aa`).
//!
//! When `LinearLegacyBlend` is on a scene camera (`LightingMode::enhanced()`
//! and `Msaa::Off`), legacy non-depth-writing transparents are held out of
//! `Transparent3d` before `main_transparent_pass_3d` and rendered into one
//! `Rgba16Float` texture. Its colour is the light that the items add (`accum`),
//! and its alpha is how much of the frame shows through them (`trans`). Every
//! legacy blend except `Modulate` dims the three channels by the same number,
//! so the alpha is enough. `Modulate` adds no light and dims each channel on
//! its own. Modulated items therefore have runs of their own, in which the
//! texture's colour is `trans` and `accum` is 0.
//!
//! Then one fullscreen pass composites the texture onto the linear HDR
//! `ViewTarget` while preserving linear background radiance above `1.0`:
//! `decode_22(trans * encode_22(clamp(bg, 0, 1)) + accum) + max(bg - 1, 0) * trans`.
//! From the first legacy item on, the sorted phase is split into consecutive
//! runs of legacy, modulated and other items (physical HDR glows and modern
//! water). Each legacy or modulated run clears the texture, draws and
//! composites on its own, and each other run draws straight into the linear
//! `ViewTarget`, so the items stay in back-to-front order between the kinds.
//!
//! Up to v0.26.1, `accum` and `trans` were two textures drawn in one pass.
//! Under Vulkan, AMD cards then drew broken squares of 16x16 pixels in smoke,
//! shields and blade glow. wgpu had recorded every wait that Vulkan asks for,
//! so the cause is not known. Do not draw a run into two textures again
//! without a test on an AMD card.
//!
//! At Effects Quality Low (`HalfSizeParticles`) the emitters' particles are
//! drawn at half the frame's width and height, as `effects_quality` draws
//! them under MSAA. A run of such particles is a half run. It is drawn into
//! a texture of half size with the same colour and alpha as the full-size
//! one. The half-size texture is laid over the frame with the depth-aware
//! upsampling of `effects_quality.wesl` and the same gamma-preserving blend
//! (`composite_legacy`). Modulated particles (`2 * src * dst`), particles
//! drawn on top of everything, and the quads of `quad_list` stay full size.
//! A frame has at most `MAX_HALF_RUNS` half runs. Particles past that are
//! drawn full size in the legacy runs, so the passes a frame draws stay
//! bounded.

use std::collections::HashMap;
use std::ops::Range;

use bevy::camera::primitives::Aabb;
use bevy::camera::visibility::{NoFrustumCulling, ViewVisibility};
use bevy::camera::{MainPassResolutionOverride, Viewport};
use bevy::core_pipeline::core_3d::{
    CORE_3D_DEPTH_FORMAT, Transparent3d, main_opaque_pass_3d, main_transparent_pass_3d,
};
use bevy::core_pipeline::{Core3d, Core3dSystems, FullscreenShader};
use bevy::prelude::*;
use bevy::render::camera::ExtractedCamera;
use bevy::render::diagnostic::RecordDiagnostics;
use bevy::render::extract_component::ExtractComponentPlugin;
use bevy::render::render_phase::{SortedRenderPhase, ViewSortedRenderPhases};
use bevy::render::render_resource::binding_types::{texture_2d, uniform_buffer};
use bevy::render::render_resource::{
    BindGroup, BindGroupEntries, BindGroupLayoutDescriptor, BindGroupLayoutEntries, BlendComponent,
    BlendFactor, BlendOperation, BlendState, Buffer, BufferDescriptor, BufferUsages,
    CachedPipelineState, CachedRenderPipelineId, ColorTargetState, ColorWrites, CompareFunction,
    DepthBiasState, DepthStencilState, Extent3d, FragmentState, LoadOp, MultisampleState,
    Operations, PipelineCache, RenderPassColorAttachment, RenderPassDescriptor,
    RenderPipelineDescriptor, ShaderStages, StencilState, StoreOp, TextureDescriptor,
    TextureDimension, TextureFormat, TextureSampleType, TextureUsages, TextureViewId,
};
use bevy::render::renderer::{RenderContext, RenderDevice, RenderQueue, ViewQuery};
use bevy::render::sync_world::MainEntity;
use bevy::render::texture::{CachedTexture, TextureCache};
use bevy::render::view::{ExtractedView, RetainedViewEntity, ViewDepthStencilTexture, ViewTarget};
use bevy::render::{Extract, ExtractSchedule, RenderApp, RenderStartup};
use bevy::shader::{ShaderCacheError, ShaderDefVal};
use kjk_game::passes::{
    DynamicLegacyBounds, LegacyBlendDrawn, LegacyTransparencyMasks, LinearLegacyBlend,
};

use crate::effects_quality::HalfFrame;

const SHADER: Handle<Shader> = crate::shaders::LEGACY_BLEND.handle();
const TARGET_FORMAT: TextureFormat = TextureFormat::Rgba16Float;

/// The most half runs (see the module docs) a frame draws.
const MAX_HALF_RUNS: usize = 4;

pub(crate) struct LegacyBlendPlugin;

impl Plugin for LegacyBlendPlugin {
    fn build(&self, app: &mut App) {
        crate::shaders::LEGACY_BLEND.load(app);
        app.add_plugins(ExtractComponentPlugin::<LinearLegacyBlend>::default());
        let Some(render_app) = app.get_sub_app_mut(RenderApp) else {
            return;
        };
        render_app
            .init_resource::<Held>()
            .init_resource::<Variants>()
            .init_resource::<LegacyBounds>()
            .init_resource::<LegacyTransparencyMasks>()
            .add_systems(RenderStartup, queue_composite)
            .add_systems(ExtractSchedule, extract_bounds)
            .add_systems(
                Core3d,
                (
                    hold_back
                        .after(main_opaque_pass_3d)
                        .after(kjk_game::passes::SsrPass)
                        .before(main_transparent_pass_3d),
                    draw_legacy_blend.after(main_transparent_pass_3d),
                    give_back.after(draw_legacy_blend),
                )
                    .in_set(Core3dSystems::MainPass)
                    .in_set(LegacyBlendDrawn),
            );
    }
}

/// What a run's texture is cleared to, so that it adds no light and all of the
/// frame shows through (see the module docs). `clear_run` in
/// `legacy_blend.wesl` has the same two colours.
fn cleared(modulated: bool) -> LinearRgba {
    if modulated {
        LinearRgba::WHITE
    } else {
        LinearRgba::BLACK
    }
}

/// The blend of a legacy item in its run's texture (see the module docs), for
/// the `original` blend that it has in the frame, and the kind of its run.
///
/// Returns `None` for blend modes outside the supported legacy transparent set.
fn run_blend(original: BlendState) -> Option<(BlendState, Kind)> {
    if original.color.operation != BlendOperation::Add {
        return None;
    }
    if original.color.src_factor == BlendFactor::Dst
        && original.color.dst_factor == BlendFactor::Src
    {
        let multiply = BlendState {
            color: dimmed_by(BlendFactor::Src),
            alpha: dimmed_by(BlendFactor::One),
        };
        return Some((multiply, Kind::Modulate));
    }
    let valid_src = matches!(
        original.color.src_factor,
        BlendFactor::One | BlendFactor::SrcAlpha | BlendFactor::Zero
    );
    let valid_dst = matches!(
        original.color.dst_factor,
        BlendFactor::One
            | BlendFactor::OneMinusSrcAlpha
            | BlendFactor::SrcAlpha
            | BlendFactor::Zero
    );
    if !valid_src || !valid_dst {
        return None;
    }
    let legacy = BlendState {
        color: original.color,
        alpha: dimmed_by(original.color.dst_factor),
    };
    Some((legacy, Kind::Legacy))
}

/// A blend that adds nothing and multiplies what is there by `factor`.
fn dimmed_by(factor: BlendFactor) -> BlendComponent {
    BlendComponent {
        src_factor: BlendFactor::Zero,
        dst_factor: factor,
        operation: BlendOperation::Add,
    }
}

/// The blend of TSL's hologram pass, `GL_ONE, GL_SRC_ALPHA`: the
/// hologram's colour added to what is behind, which its alpha dims.
pub fn hologram_blend() -> BlendState {
    BlendState {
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
    }
}

/// The fragment shaders of other crates whose blended draws are copied as
/// the game's own are (`copy_blends_of`).
static COPIED: std::sync::RwLock<Vec<AssetId<Shader>>> = std::sync::RwLock::new(Vec::new());

/// Copies the blended draws of the fragment shader `shader` into the legacy
/// blend's texture, as the main material's are. A rendering system's
/// plugin calls it for a shader whose draws blend like KOTOR's (the glow
/// shells do).
pub fn copy_blends_of(shader: &Handle<Shader>) {
    let mut copied = COPIED
        .write()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if !copied.contains(&shader.id()) {
        copied.push(shader.id());
    }
}

/// Whether `copy_blends_of` named the shader `id`.
fn copied(id: AssetId<Shader>) -> bool {
    COPIED
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .contains(&id)
}

/// The copy of `original` that draws into its run's texture, and the kind of
/// that run, when `original` represents a legacy non-depth-writing transparent
/// draw.
fn run_copy(original: &RenderPipelineDescriptor) -> Option<(RenderPipelineDescriptor, Kind)> {
    let fragment = original.fragment.as_ref()?;
    let sid = fragment.shader.id();
    let known_shader = sid == crate::material::SHADER.id()
        || copied(sid)
        || sid == crate::shell::SHADER.id()
        || sid == crate::saber_capsule::SHADER.id();
    if !known_shader {
        return None;
    }
    if fragment.shader_defs.iter().any(|d| {
        matches!(
            d,
            ShaderDefVal::Bool(name, true) if name == "HDR_GLOW" || name == "MODERN_WATER"
        )
    }) {
        return None;
    }
    if original
        .depth_stencil
        .as_ref()
        .is_some_and(|d| d.depth_write_enabled == Some(true))
    {
        return None;
    }
    let target = fragment.targets.first().and_then(|t| t.as_ref())?;
    let (blend, kind) = run_blend(target.blend?)?;

    let mut copy = original.clone();
    copy.label = Some("legacy_blend_run".into());
    copy.multisample = MultisampleState::default();
    let copy_fragment = copy.fragment.as_mut()?;
    copy_fragment.shader_defs.push("LEGACY_BLEND".into());
    if kind == Kind::Modulate {
        copy_fragment.shader_defs.push("LEGACY_MODULATE".into());
    }
    copy_fragment.targets = vec![Some(ColorTargetState {
        format: TARGET_FORMAT,
        blend: Some(blend),
        write_mask: ColorWrites::ALL,
    })];
    if let Some(depth) = copy.depth_stencil.as_mut() {
        depth.format = CORE_3D_DEPTH_FORMAT;
    }
    Some((copy, kind))
}

/// The half-size copy of a legacy particle pipeline (see the module docs).
/// `None` for a pipeline that stays full size.
fn half_copy(original: &RenderPipelineDescriptor) -> Option<RenderPipelineDescriptor> {
    let particles = original.vertex.shader.id() == crate::material::PARTICLES_SHADER.id();
    let on_top = original
        .depth_stencil
        .as_ref()
        .is_some_and(|depth| depth.depth_compare == Some(CompareFunction::Always));
    if !particles || on_top {
        return None;
    }
    let (mut copy, kind) = run_copy(original)?;
    if kind == Kind::Modulate {
        return None;
    }
    copy.label = Some("legacy_blend_half".into());
    copy.fragment
        .as_mut()?
        .shader_defs
        .push(crate::effects_quality::HALF_SIZE_DEF.into());
    Some(copy)
}

#[derive(Clone, Copy)]
enum EntityBound {
    Empty,
    Box(Mat4, Vec3, Vec3),
}

#[derive(Resource, Default)]
struct LegacyBounds {
    by_entity: HashMap<MainEntity, EntityBound>,
}

#[allow(clippy::type_complexity)]
fn extract_bounds(
    static_meshes: Extract<
        Query<
            (Entity, &GlobalTransform, &Aabb, &ViewVisibility),
            (
                With<Mesh3d>,
                Without<NoFrustumCulling>,
                Without<DynamicLegacyBounds>,
            ),
        >,
    >,
    dynamic_meshes: Extract<
        Query<(
            Entity,
            &GlobalTransform,
            &DynamicLegacyBounds,
            &ViewVisibility,
        )>,
    >,
    mut bounds: ResMut<LegacyBounds>,
) {
    bounds.by_entity.clear();
    for (entity, xf, aabb, vis) in &static_meshes {
        if vis.get() {
            bounds.by_entity.insert(
                MainEntity::from(entity),
                EntityBound::Box(
                    xf.to_matrix(),
                    Vec3::from(aabb.center),
                    Vec3::from(aabb.half_extents),
                ),
            );
        }
    }
    for (entity, xf, dyn_bounds, vis) in &dynamic_meshes {
        if vis.get() {
            match *dyn_bounds {
                DynamicLegacyBounds::Box(aabb) => {
                    bounds.by_entity.insert(
                        MainEntity::from(entity),
                        EntityBound::Box(
                            xf.to_matrix(),
                            Vec3::from(aabb.center),
                            Vec3::from(aabb.half_extents),
                        ),
                    );
                }
                DynamicLegacyBounds::Empty => {
                    bounds
                        .by_entity
                        .insert(MainEntity::from(entity), EntityBound::Empty);
                }
                DynamicLegacyBounds::Unbounded => {}
            }
        }
    }
}

#[derive(Clone)]
struct CompositePass {
    layout: BindGroupLayoutDescriptor,
    legacy: RunPipelines<CachedRenderPipelineId>,
    modulate: RunPipelines<CachedRenderPipelineId>,
}

/// The fullscreen pipelines that clear a run's texture and lay it over the
/// frame.
#[derive(Clone)]
struct RunPipelines<P> {
    composite: P,
    composite_reactive: P,
    clear: P,
    copy_touched: P,
    inplace: P,
    inplace_reactive: P,
}

impl RunPipelines<CachedRenderPipelineId> {
    /// What `find` returns for each pipeline, or `None` when it has no answer
    /// for one of them, as while a pipeline is still compiling.
    fn find<P>(
        &self,
        find: impl Fn(CachedRenderPipelineId) -> Option<P>,
    ) -> Option<RunPipelines<P>> {
        Some(RunPipelines {
            composite: find(self.composite)?,
            composite_reactive: find(self.composite_reactive)?,
            clear: find(self.clear)?,
            copy_touched: find(self.copy_touched)?,
            inplace: find(self.inplace)?,
            inplace_reactive: find(self.inplace_reactive)?,
        })
    }
}

/// How an item is drawn into its run's texture at full size.
#[derive(Clone, Copy)]
struct FullCopy {
    pipeline: CachedRenderPipelineId,
    /// `Kind::Legacy` or `Kind::Modulate`.
    kind: Kind,
    is_particle: bool,
}

#[derive(Resource, Default)]
struct Variants {
    /// Original pipeline -> its full-size copy (`run_copy`) for legacy
    /// transparents, `None` for HDR glows / depth-writing / non-legacy
    /// pipelines.
    full: HashMap<CachedRenderPipelineId, Option<FullCopy>>,
    /// Original pipeline -> its half-size copy (`half_copy`), `None` for a
    /// pipeline that stays full size.
    half: HashMap<CachedRenderPipelineId, Option<CachedRenderPipelineId>>,
    /// Full-size or half-size copy -> original pipeline (to restore `Transparent3d`).
    original: HashMap<CachedRenderPipelineId, CachedRenderPipelineId>,
    /// Composite fullscreen pipelines per `ViewTarget` format.
    composites: HashMap<TextureFormat, CompositePass>,
    /// The half runs' depth downsample and composite per `ViewTarget` format.
    half_passes: HashMap<TextureFormat, crate::effects_quality::LegacyPasses>,
}

/// The error of a copy that failed for good, which is then forgotten. A
/// copy whose new version failed after a shader edit keeps drawing its last
/// version (`CachedPipeline::kept`), so it is not forgotten, and neither is
/// a link that an edit overtook, which the cache tries again at once. Only a
/// shader edit keeps a pipeline or overtakes a link, so a player's build
/// never has either.
fn failed(cache: &PipelineCache, id: CachedRenderPipelineId) -> Option<&ShaderCacheError> {
    match cache.get_render_pipeline_state(id) {
        CachedPipelineState::Err(ShaderCacheError::LinkOvertaken) => None,
        CachedPipelineState::Err(err) if cache.get_render_pipeline(id).is_none() => Some(err),
        _ => None,
    }
}

impl Variants {
    fn full(&mut self, cache: &PipelineCache, id: CachedRenderPipelineId) -> Option<FullCopy> {
        if let Some(cached) = self.full.get_mut(&id) {
            // A copy that failed to compile is forgotten here, so its items
            // fall back to their original pipeline instead of staying hidden.
            if let Some(copy) = *cached
                && let Some(err) = failed(cache, copy.pipeline)
            {
                error!("legacy blend pipeline failed, drawing its items unblended: {err}");
                *cached = None;
            }
            return *cached;
        }
        let desc = cache.get_render_pipeline_descriptor(id);
        let is_particle = desc.fragment.as_ref().is_some_and(|f| {
            f.shader_defs.iter().any(|d| {
                matches!(
                    d,
                    ShaderDefVal::Bool(name, true) if name == "PARTICLE_SURFACE"
                )
            })
        });
        let built = run_copy(desc).map(|(copy, kind)| FullCopy {
            pipeline: cache.queue_render_pipeline(copy),
            kind,
            is_particle,
        });
        self.full.insert(id, built);
        if let Some(copy) = built {
            self.original.insert(copy.pipeline, id);
        }
        built
    }

    /// The pipeline that draws the items of `original` in a run of `kind`, or
    /// `None` when they keep `original`.
    fn drawn_with(
        &self,
        kind: Kind,
        original: CachedRenderPipelineId,
    ) -> Option<CachedRenderPipelineId> {
        match kind {
            Kind::Other => None,
            Kind::Legacy | Kind::Modulate => self
                .full
                .get(&original)
                .copied()
                .flatten()
                .map(|copy| copy.pipeline),
            Kind::Half => self.half.get(&original).copied().flatten(),
        }
    }

    /// The half-size copy of `id` when it is compiled, asked for the first
    /// time it is needed. A copy that failed to compile is forgotten, so its
    /// items are drawn full size.
    fn half(
        &mut self,
        cache: &PipelineCache,
        id: CachedRenderPipelineId,
    ) -> Option<CachedRenderPipelineId> {
        let half = *self.half.entry(id).or_insert_with(|| {
            half_copy(cache.get_render_pipeline_descriptor(id))
                .map(|copy| cache.queue_render_pipeline(copy))
        });
        let half = half?;
        if let Some(err) = failed(cache, half) {
            error!("half-size legacy particle pipeline failed, drawing them full size: {err}");
            self.half.insert(id, None);
            return None;
        }
        self.original.insert(half, id);
        cache.get_render_pipeline(half).is_some().then_some(half)
    }

    /// The half runs' passes when they are compiled, asked for the first time
    /// they are needed.
    fn half_passes(
        &mut self,
        compiled: &kjk_game::pipelines::Compiled,
        cache: &PipelineCache,
        fullscreen: &FullscreenShader,
        format: TextureFormat,
        wants_mask: bool,
    ) -> Option<crate::effects_quality::LegacyPasses> {
        let passes = self
            .half_passes
            .entry(format)
            .or_insert_with(|| crate::effects_quality::legacy_passes(cache, fullscreen, format));
        let ready = compiled.render(cache, passes.base.downsample).is_some()
            && compiled.render(cache, passes.base.composite).is_some()
            && compiled.render(cache, passes.copy_touched).is_some()
            && compiled.render(cache, passes.inplace).is_some()
            && (!wants_mask
                || (compiled.render(cache, passes.composite_reactive).is_some()
                    && compiled.render(cache, passes.inplace_reactive).is_some()));
        ready.then(|| passes.clone())
    }

    fn composite(
        &mut self,
        cache: &PipelineCache,
        fullscreen: &FullscreenShader,
        format: TextureFormat,
    ) -> &CompositePass {
        self.composites
            .entry(format)
            .or_insert_with(|| make_composite(cache, fullscreen, format))
    }
}

/// Queues the composite into the linear frame while kjk starts. A camera
/// with `LinearLegacyBlend` always draws into `Rgba16Float`, so a switch of
/// the Lighting during play finds the composite compiled.
fn queue_composite(
    cache: Res<PipelineCache>,
    fullscreen: Res<FullscreenShader>,
    mut variants: ResMut<Variants>,
) {
    variants.composite(&cache, &fullscreen, TextureFormat::Rgba16Float);
}

fn make_composite(
    cache: &PipelineCache,
    fullscreen: &FullscreenShader,
    format: TextureFormat,
) -> CompositePass {
    let layout = BindGroupLayoutDescriptor::new(
        "legacy_blend_composite",
        &BindGroupLayoutEntries::sequential(
            ShaderStages::FRAGMENT,
            (
                texture_2d(TextureSampleType::Float { filterable: false }),
                texture_2d(TextureSampleType::Float { filterable: false }),
                uniform_buffer::<UVec4>(false),
            ),
        ),
    );
    let max_blend = BlendComponent {
        src_factor: BlendFactor::One,
        dst_factor: BlendFactor::One,
        operation: BlendOperation::Max,
    };
    let frame = ColorTargetState {
        format,
        blend: None,
        write_mask: ColorWrites::ALL,
    };
    let mask = ColorTargetState {
        format: TextureFormat::R8Unorm,
        blend: Some(BlendState {
            color: max_blend,
            alpha: max_blend,
        }),
        write_mask: ColorWrites::RED,
    };
    let run = ColorTargetState {
        format: TARGET_FORMAT,
        ..frame.clone()
    };
    let make = |modulated: bool| {
        let fullscreen_pass =
            |label: &'static str, entry: &'static str, targets: &[&ColorTargetState]| {
                RenderPipelineDescriptor {
                    label: Some(label.into()),
                    layout: vec![layout.clone()],
                    vertex: fullscreen.to_vertex_state(),
                    fragment: Some(FragmentState {
                        shader: SHADER,
                        shader_defs: modulated.then(|| "MODULATED".into()).into_iter().collect(),
                        entry_point: Some(entry.into()),
                        targets: targets.iter().map(|&target| Some(target.clone())).collect(),
                        ..default()
                    }),
                    ..default()
                }
            };
        let queue = |label, entry, targets: &[&ColorTargetState]| {
            cache.queue_render_pipeline(fullscreen_pass(label, entry, targets))
        };
        RunPipelines {
            composite: queue("legacy_blend_composite", "fragment", &[&frame]),
            composite_reactive: queue(
                "legacy_blend_composite_reactive",
                "fragment_reactive",
                &[&frame, &mask],
            ),
            clear: cache.queue_render_pipeline(RenderPipelineDescriptor {
                layout: vec![],
                depth_stencil: Some(DepthStencilState {
                    format: CORE_3D_DEPTH_FORMAT,
                    depth_write_enabled: Some(false),
                    depth_compare: Some(CompareFunction::Always),
                    stencil: StencilState::default(),
                    bias: DepthBiasState::default(),
                }),
                ..fullscreen_pass("legacy_blend_clear", "clear_run", &[&run])
            }),
            copy_touched: queue("legacy_blend_copy_touched", "copy_touched", &[&frame]),
            inplace: queue(
                "legacy_blend_composite_inplace",
                "composite_inplace",
                &[&frame],
            ),
            inplace_reactive: queue(
                "legacy_blend_composite_inplace_reactive",
                "composite_inplace_reactive",
                &[&frame, &mask],
            ),
        }
    };
    let (legacy, modulate) = (make(false), make(true));
    CompositePass {
        layout,
        legacy,
        modulate,
    }
}

struct LegacyFrame {
    /// The full-size runs' texture, allocated only when the frame has a
    /// `Kind::Legacy` or `Kind::Modulate` run. Each run clears it.
    run: Option<CachedTexture>,
    bg_copy: CachedTexture,
    reactive: Option<CachedTexture>,
    bounds: [u32; 4],
    composite: CompositePass,
    /// The half runs' texture, depth and passes, when the frame has a half run.
    half: Option<(HalfFrame, crate::effects_quality::LegacyPasses)>,
}

/// How a held item is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
enum Kind {
    /// Straight into the linear frame (HDR glows, modern water).
    #[default]
    Other,
    /// Into the full-size texture, with how much of the frame shows through in
    /// its alpha.
    Legacy,
    /// Into the full-size texture, with how much of each channel of the frame
    /// shows through in its colour (`Surface::Modulate`).
    Modulate,
    /// Into the half-size texture (see the module docs).
    Half,
}

#[derive(Clone)]
struct RunInfo {
    kind: Kind,
    has_particles: bool,
    range: Range<usize>,
}

#[derive(Resource, Default)]
struct Held {
    /// Every item from the first legacy item on, in sorted order. Legacy items
    /// carry their run's pipeline.
    items: SortedRenderPhase<Transparent3d>,
    /// Consecutive index ranges of `items`, each marked with whether it is a
    /// run of legacy items and whether it contains particle draws.
    runs: Vec<RunInfo>,
    /// Main-world entity for each entry in `items`, parallel to `items` order.
    item_entities: Vec<MainEntity>,
    order: Vec<(Entity, MainEntity)>,
    /// Each item's kind as its pipeline allows, before the cap on half runs,
    /// and whether it is a particle.
    kinds: Vec<(Kind, bool)>,
    frame: Option<LegacyFrame>,
}

type HeldView = (
    &'static ExtractedView,
    &'static ExtractedCamera,
    &'static ViewTarget,
    Option<&'static MainPassResolutionOverride>,
    Has<kjk_game::exposure::MeteredExposureEnabled>,
    Has<crate::effects_quality::HalfSizeParticles>,
);

fn drawn_extent(
    camera: &ExtractedCamera,
    target: &ViewTarget,
    resolution: Option<&MainPassResolutionOverride>,
) -> (UVec2, [u32; 4]) {
    let tex = target.main_texture().size();
    let full = UVec2::new(tex.width, tex.height);
    let bounds = match Viewport::from_viewport_and_override(camera.viewport.as_ref(), resolution) {
        Some(vp) => {
            let far = vp.physical_position + vp.physical_size;
            [vp.physical_position.x, vp.physical_position.y, far.x, far.y]
        }
        None => [0, 0, full.x, full.y],
    };
    (full, bounds)
}

fn legacy_blend_merge_enabled() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| {
        std::env::var("KJK_LEGACY_BLEND_MERGE").map_or(true, |v| {
            let v = v.trim();
            v != "0" && !v.eq_ignore_ascii_case("off") && !v.eq_ignore_ascii_case("false")
        })
    })
}

#[allow(clippy::too_many_arguments)]
fn hold_back(
    view: ViewQuery<HeldView, With<LinearLegacyBlend>>,
    mut phases: ResMut<ViewSortedRenderPhases<Transparent3d>>,
    mut held: ResMut<Held>,
    mut variants: ResMut<Variants>,
    legacy_bounds: Res<LegacyBounds>,
    masks: Res<LegacyTransparencyMasks>,
    exposure: Option<Res<kjk_game::exposure::ExposureFrame>>,
    compiled: Res<kjk_game::pipelines::Compiled>,
    cache: Res<PipelineCache>,
    fullscreen: Res<FullscreenShader>,
    mut textures: ResMut<TextureCache>,
    device: Res<RenderDevice>,
) {
    let (extracted, camera, target, resolution, metered_enabled, half_view) = view.into_inner();
    held.frame = None;
    masks.clear_view(extracted.retained_view_entity);
    if kjk_game::render_options::overdraw_debug() != 0 {
        return;
    }
    let Some(phase) = phases.get_mut(&extracted.retained_view_entity) else {
        return;
    };
    let (extent, bounds) = drawn_extent(camera, target, resolution);
    if extent.x == 0 || extent.y == 0 {
        return;
    }
    // The composite is asked for whether or not legacy items are in view, so
    // the loading screen waits for it while the scene is held and shows none.
    // The items' copies are not: they are made only for the items
    // in view, so the scene must show before they can be asked for.
    let format = target.main_texture_format();
    let composite = variants.composite(&cache, &fullscreen, format).clone();
    let wants_mask = metered_enabled && exposure.as_ref().is_some_and(|frame| frame.reactive_mask);
    let composite_ready = [&composite.legacy, &composite.modulate]
        .into_iter()
        .all(|pipelines| pipelines.find(|id| compiled.render(&cache, id)).is_some());

    let half_passes = half_view
        .then(|| variants.half_passes(&compiled, &cache, &fullscreen, format, wants_mask))
        .flatten();

    let held = &mut *held;
    held.kinds.clear();
    let mut first = None;
    let mut last = (Kind::Other, false);

    // An item whose run's pipeline is still compiling stays legacy. Its
    // draw is skipped by `SetItemPipeline` until the pipeline is ready, which
    // looks better than drawing it unblended into the linear target. A
    // particle whose half-size pipeline is still compiling is drawn full size.
    for item in phase.items.values() {
        let kind = if item.batch_range.is_empty() {
            last
        } else {
            let mapped = match variants.full(&cache, item.pipeline) {
                None => (Kind::Other, false),
                Some(copy) => {
                    let half =
                        half_passes.is_some() && variants.half(&cache, item.pipeline).is_some();
                    (if half { Kind::Half } else { copy.kind }, copy.is_particle)
                }
            };
            last = mapped;
            mapped
        };
        if kind.0 != Kind::Other && first.is_none() {
            first = Some(held.kinds.len());
        }
        held.kinds.push(kind);
    }

    let Some(first) = first else {
        return;
    };
    if !composite_ready {
        return;
    }

    held.order.clear();
    held.items.items.clear();
    held.item_entities.clear();
    held.runs.clear();

    // Group held items into atomic batch units (batch leader + empty-range
    // followers), then merge non-overlapping screen-space units into minimal
    // alternating Legacy / Other / Half layers. Any two units whose 2D screen
    // rects overlap keep their exact back-to-front order (and strict layer
    // separation across kinds), so every pixel sees the identical draw sequence
    // while disjoint lightsabers/effects collapse from dozens of passes to ~2.
    struct BatchUnit {
        kind: Kind,
        has_particles: bool,
        rect: RunRect,
        items: Vec<((Entity, MainEntity), Transparent3d)>,
    }

    let mut units: Vec<BatchUnit> = Vec::new();
    for (at, (key, item)) in std::mem::take(&mut phase.items).into_iter().enumerate() {
        held.order.push(key);
        if at < first {
            phase.items.insert(key, item);
            continue;
        }
        let (kind, is_particle) = held.kinds[at];
        if item.batch_range.is_empty()
            && let Some(prev) = units.last_mut()
        {
            prev.has_particles |= is_particle;
            prev.items.push((key, item));
        } else {
            units.push(BatchUnit {
                kind,
                has_particles: is_particle,
                rect: RunRect::Full,
                items: vec![(key, item)],
            });
        }
    }

    let mut has_full = false;
    let mut half_runs = 0;

    if legacy_blend_merge_enabled() && units.len() > 1 && units.len() <= 256 {
        let clip_from_world =
            extracted.clip_from_view * extracted.world_from_view.to_matrix().inverse();
        let cam_world = extracted.world_from_view.translation();
        let vp_area = (bounds[2].saturating_sub(bounds[0]) as u64)
            * (bounds[3].saturating_sub(bounds[1]) as u64);
        let mut ents: Vec<MainEntity> = Vec::new();
        for unit in &mut units {
            // Every kind but `Other` relies on `legacy_bounds` for scissoring;
            // keep `Other` (HDR glows, modern water, depth-writing `OpaqueAlpha`)
            // conservative (`Full`) so skinned/vertex-swayed meshes whose `Aabb` may
            // be tighter than their drawn pixels are never reordered out of order.
            if unit.kind == Kind::Other {
                unit.rect = RunRect::Full;
                continue;
            }
            ents.clear();
            ents.extend(unit.items.iter().map(|(k, _)| k.1));
            let mut r = project_run_rect(clip_from_world, cam_world, bounds, &ents, &legacy_bounds);
            if unit.kind == Kind::Half
                && let RunRect::Scissor([x0, y0, x1, y1]) = r
            {
                // Pad by 2 full-res pixels for the 2x2 bilateral upsample footprint.
                r = RunRect::Scissor([
                    x0.saturating_sub(2).max(bounds[0]),
                    y0.saturating_sub(2).max(bounds[1]),
                    x1.saturating_add(2).min(bounds[2]),
                    y1.saturating_add(2).min(bounds[3]),
                ]);
            }
            unit.rect = r;
        }

        let mut layers: Vec<(Kind, RunRect, Vec<usize>)> = Vec::new();
        let mut unit_layer: Vec<usize> = vec![0; units.len()];
        for u in 0..units.len() {
            let mut kind = units[u].kind;
            let ru = units[u].rect;
            let find_min_layer = |k: Kind, units: &[BatchUnit], unit_layer: &[usize]| {
                let mut min_l = 0usize;
                for prev in 0..u {
                    if rects_overlap(units[prev].rect, ru) {
                        let req = if units[prev].kind == k {
                            unit_layer[prev]
                        } else {
                            unit_layer[prev] + 1
                        };
                        if req > min_l {
                            min_l = req;
                        }
                    }
                }
                min_l
            };
            // Never merge two sparse bounded legacy/half runs if their combined
            // union rect crosses the 50% full-screen ping-pong threshold (which
            // would turn two small scissored in-place composites on opposite
            // screen corners into a full-screen 4K ping-pong clear + copy).
            let can_merge = |layer: &(Kind, RunRect, Vec<usize>), k: Kind| -> bool {
                if layer.0 != k {
                    return false;
                }
                if k == Kind::Other || vp_area == 0 {
                    return true;
                }
                if rect_is_fullscreen(layer.1, vp_area) || rect_is_fullscreen(ru, vp_area) {
                    return true;
                }
                !rect_is_fullscreen(rect_union(layer.1, ru), vp_area)
            };
            let mut min_l = find_min_layer(kind, &units, &unit_layer);
            let mut chosen = (min_l..layers.len()).find(|&l| can_merge(&layers[l], kind));
            if chosen.is_none() && kind == Kind::Half && half_runs == MAX_HALF_RUNS {
                kind = Kind::Legacy;
                units[u].kind = Kind::Legacy;
                min_l = find_min_layer(kind, &units, &unit_layer);
                chosen = (min_l..layers.len()).find(|&l| can_merge(&layers[l], kind));
            }
            let l = match chosen {
                Some(l) => l,
                None => {
                    if kind == Kind::Half {
                        half_runs += 1;
                    }
                    layers.push((kind, RunRect::Empty, Vec::new()));
                    layers.len() - 1
                }
            };
            unit_layer[u] = l;
            layers[l].1 = rect_union(layers[l].1, ru);
            layers[l].2.push(u);
        }

        let mut unit_slots: Vec<Option<BatchUnit>> = units.into_iter().map(Some).collect();
        for (kind, _, idxs) in layers {
            has_full |= matches!(kind, Kind::Legacy | Kind::Modulate);
            let start = held.items.items.len();
            let mut layer_particles = false;
            for u in idxs {
                let unit = unit_slots[u].take().unwrap();
                layer_particles |= unit.has_particles;
                for (key, mut item) in unit.items {
                    if let Some(pipeline) = variants.drawn_with(kind, item.pipeline) {
                        item.pipeline = pipeline;
                    }
                    held.items.items.insert(key, item);
                    held.item_entities.push(key.1);
                }
            }
            let end = held.items.items.len();
            if end > start {
                held.runs.push(RunInfo {
                    kind,
                    has_particles: layer_particles,
                    range: start..end,
                });
            }
        }
    } else {
        let mut last = Kind::Other;
        for unit in units {
            let mut kind = unit.kind;
            if kind == Kind::Half && last != Kind::Half {
                if half_runs == MAX_HALF_RUNS {
                    kind = Kind::Legacy;
                } else {
                    half_runs += 1;
                }
            }
            last = kind;
            has_full |= matches!(kind, Kind::Legacy | Kind::Modulate);
            for (key, mut item) in unit.items {
                if let Some(pipeline) = variants.drawn_with(kind, item.pipeline) {
                    item.pipeline = pipeline;
                }
                let index = held.items.items.len();
                held.items.items.insert(key, item);
                held.item_entities.push(key.1);
                match held.runs.last_mut() {
                    Some(run) if run.kind == kind => {
                        run.range.end = index + 1;
                        run.has_particles |= unit.has_particles;
                    }
                    _ => held.runs.push(RunInfo {
                        kind,
                        has_particles: unit.has_particles,
                        range: index..index + 1,
                    }),
                }
            }
        }
    }

    let size = Extent3d {
        width: extent.x,
        height: extent.y,
        depth_or_array_layers: 1,
    };
    let make_tex = |label: &'static str, tex_format: TextureFormat| TextureDescriptor {
        label: Some(label),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: TextureDimension::D2,
        format: tex_format,
        usage: TextureUsages::RENDER_ATTACHMENT | TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    };
    let run = has_full.then(|| textures.get(&device, make_tex("legacy_blend_run", TARGET_FORMAT)));
    let bg_copy = textures.get(&device, make_tex("legacy_blend_bg_copy", format));
    let reactive = wants_mask.then(|| {
        textures.get(
            &device,
            make_tex("legacy_blend_transparency_mask", TextureFormat::R8Unorm),
        )
    });

    // The half-size textures cover the drawn frame's corner, so the
    // composite's edge clamp stops at its last texel.
    let half = half_passes.filter(|_| half_runs > 0).map(|passes| {
        let frame = HalfFrame::new(
            &mut textures,
            &device,
            UVec2::new(bounds[2], bounds[3]),
            passes.base.clone(),
        );
        (frame, passes)
    });

    held.frame = Some(LegacyFrame {
        run,
        bg_copy,
        reactive,
        bounds,
        composite,
        half,
    });
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum RunRect {
    Empty,
    Scissor([u32; 4]),
    Full,
}

fn rects_overlap(a: RunRect, b: RunRect) -> bool {
    match (a, b) {
        (RunRect::Empty, _) | (_, RunRect::Empty) => false,
        (RunRect::Full, _) | (_, RunRect::Full) => true,
        (RunRect::Scissor(a), RunRect::Scissor(b)) => {
            a[0] < b[2] && b[0] < a[2] && a[1] < b[3] && b[1] < a[3]
        }
    }
}

fn rect_union(a: RunRect, b: RunRect) -> RunRect {
    match (a, b) {
        (RunRect::Empty, r) | (r, RunRect::Empty) => r,
        (RunRect::Full, _) | (_, RunRect::Full) => RunRect::Full,
        (RunRect::Scissor(a), RunRect::Scissor(b)) => RunRect::Scissor([
            a[0].min(b[0]),
            a[1].min(b[1]),
            a[2].max(b[2]),
            a[3].max(b[3]),
        ]),
    }
}

fn rect_is_fullscreen(r: RunRect, vp_area: u64) -> bool {
    match r {
        RunRect::Empty => false,
        RunRect::Full => true,
        RunRect::Scissor([x0, y0, x1, y1]) => {
            let area = (x1.saturating_sub(x0) as u64) * (y1.saturating_sub(y0) as u64);
            area * 2 >= vp_area
        }
    }
}

fn project_run_rect(
    clip_from_world: Mat4,
    cam_world: Vec3,
    vp: [u32; 4],
    entities: &[MainEntity],
    bounds: &LegacyBounds,
) -> RunRect {
    const NEAR_W: f32 = 1e-4;
    let vp_x = vp[0] as f32;
    let vp_y = vp[1] as f32;
    let vp_w = vp[2].saturating_sub(vp[0]) as f32;
    let vp_h = vp[3].saturating_sub(vp[1]) as f32;
    if vp_w <= 0.0 || vp_h <= 0.0 {
        return RunRect::Empty;
    }
    let mut min_x = f32::INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    for entity in entities {
        let Some(&bound) = bounds.by_entity.get(entity) else {
            return RunRect::Full;
        };
        let EntityBound::Box(world_from_local, center, half) = bound else {
            continue;
        };
        let clip_from_local = clip_from_world * world_from_local;
        let mut clips = [Vec4::ZERO; 8];
        let mut behind = 0u32;
        let mut ent_min_x = f32::INFINITY;
        let mut ent_min_y = f32::INFINITY;
        let mut ent_max_x = f32::NEG_INFINITY;
        let mut ent_max_y = f32::NEG_INFINITY;
        let mut include_clip = |clip: Vec4| {
            let inv_w = 1.0 / clip.w.max(NEAR_W);
            let px = vp_x + (clip.x * inv_w * 0.5 + 0.5) * vp_w;
            let py = vp_y + (0.5 - clip.y * inv_w * 0.5) * vp_h;
            ent_min_x = ent_min_x.min(px);
            ent_min_y = ent_min_y.min(py);
            ent_max_x = ent_max_x.max(px);
            ent_max_y = ent_max_y.max(py);
        };
        for (idx, clip) in clips.iter_mut().enumerate() {
            let sx = if (idx & 1) != 0 { 1.0_f32 } else { -1.0 };
            let sy = if (idx & 2) != 0 { 1.0_f32 } else { -1.0 };
            let sz = if (idx & 4) != 0 { 1.0_f32 } else { -1.0 };
            let local = center + Vec3::new(sx * half.x, sy * half.y, sz * half.z);
            *clip = clip_from_local * local.extend(1.0);
            if clip.w <= NEAR_W {
                behind += 1;
            } else {
                include_clip(*clip);
            }
        }
        if behind == 8 {
            continue;
        }
        if behind > 0 {
            let local_cam = if world_from_local == Mat4::IDENTITY {
                cam_world
            } else {
                world_from_local.inverse().transform_point3(cam_world)
            };
            if (local_cam - center).abs().cmple(half).all() {
                return RunRect::Full;
            }
            for axis in 0..3 {
                let bit = 1usize << axis;
                for i in 0..8 {
                    if (i & bit) != 0 {
                        continue;
                    }
                    let a = clips[i];
                    let b = clips[i | bit];
                    if (a.w > NEAR_W) != (b.w > NEAR_W) {
                        let t = ((NEAR_W - a.w) / (b.w - a.w)).clamp(0.0, 1.0);
                        include_clip(a.lerp(b, t));
                    }
                }
            }
        }
        min_x = min_x.min(ent_min_x);
        min_y = min_y.min(ent_min_y);
        max_x = max_x.max(ent_max_x);
        max_y = max_y.max(ent_max_y);
    }
    if !min_x.is_finite() {
        return RunRect::Empty;
    }
    const PAD: f32 = 8.0;
    let x0 = ((min_x - PAD).floor() as i64).clamp(vp[0] as i64, vp[2] as i64) as u32;
    let y0 = ((min_y - PAD).floor() as i64).clamp(vp[1] as i64, vp[3] as i64) as u32;
    let x1 = ((max_x + PAD).ceil() as i64).clamp(vp[0] as i64, vp[2] as i64) as u32;
    let y1 = ((max_y + PAD).ceil() as i64).clamp(vp[1] as i64, vp[3] as i64) as u32;
    if x1 <= x0 || y1 <= y0 {
        return RunRect::Empty;
    }
    RunRect::Scissor([x0, y0, x1, y1])
}

type DrawnView = (
    &'static ExtractedView,
    &'static ExtractedCamera,
    &'static ViewTarget,
    &'static ViewDepthStencilTexture,
    Option<&'static MainPassResolutionOverride>,
);

struct ViewLegacyBlendCache {
    bounds_buf: Buffer,
    /// Counts the times the view was drawn.
    now: u64,
    /// Each bind group with its textures and when it was last used (`now`).
    bind_groups: Vec<([TextureViewId; 2], BindGroup, u64)>,
    half_downsample_bgs: Vec<(TextureViewId, BindGroup, u64)>,
    half_composite_bgs: Vec<([TextureViewId; 4], BindGroup, u64)>,
}

/// How many draws of its view a bind group is kept for after its last use. A
/// bind group keeps its textures on the graphics card, and they are as large
/// as the screen. New ones are made after every loading screen.
const UNUSED_DRAWS: u64 = 8;

impl ViewLegacyBlendCache {
    /// Begins a draw of the view, and lets go of the bind groups that no recent
    /// one used.
    fn begin(&mut self) {
        self.now += 1;
        let oldest = self.now.saturating_sub(UNUSED_DRAWS);
        self.bind_groups.retain(|(_, _, used)| *used >= oldest);
        self.half_downsample_bgs
            .retain(|(_, _, used)| *used >= oldest);
        self.half_composite_bgs
            .retain(|(_, _, used)| *used >= oldest);
    }
}

fn get_or_create_half_downsample_bg<'a>(
    entry: &'a mut ViewLegacyBlendCache,
    device: &RenderDevice,
    cache: &PipelineCache,
    layout: &BindGroupLayoutDescriptor,
    depth: &bevy::render::render_resource::TextureView,
) -> &'a BindGroup {
    let key = depth.id();
    if let Some(pos) = entry
        .half_downsample_bgs
        .iter()
        .position(|(k, ..)| *k == key)
    {
        let last = entry.half_downsample_bgs.len() - 1;
        if pos != last {
            entry.half_downsample_bgs.swap(pos, last);
        }
        entry.half_downsample_bgs[last].2 = entry.now;
        return &entry.half_downsample_bgs[last].1;
    }
    if entry.half_downsample_bgs.len() >= 4 {
        entry.half_downsample_bgs.remove(0);
    }
    entry.half_downsample_bgs.push((
        key,
        device.create_bind_group(
            "half_size_depth",
            &cache.get_bind_group_layout(layout),
            &BindGroupEntries::single(depth),
        ),
        entry.now,
    ));
    &entry.half_downsample_bgs[entry.half_downsample_bgs.len() - 1].1
}

#[allow(clippy::too_many_arguments)]
fn get_or_create_half_composite_bg<'a>(
    entry: &'a mut ViewLegacyBlendCache,
    device: &RenderDevice,
    cache: &PipelineCache,
    layout: &BindGroupLayoutDescriptor,
    depth: &bevy::render::render_resource::TextureView,
    effects: &bevy::render::render_resource::TextureView,
    effects_depth: &bevy::render::render_resource::TextureView,
    scene: &bevy::render::render_resource::TextureView,
) -> &'a BindGroup {
    let key = [depth.id(), effects.id(), effects_depth.id(), scene.id()];
    if let Some(pos) = entry
        .half_composite_bgs
        .iter()
        .position(|(k, ..)| *k == key)
    {
        let last = entry.half_composite_bgs.len() - 1;
        if pos != last {
            entry.half_composite_bgs.swap(pos, last);
        }
        entry.half_composite_bgs[last].2 = entry.now;
        return &entry.half_composite_bgs[last].1;
    }
    if entry.half_composite_bgs.len() >= 8 {
        entry.half_composite_bgs.remove(0);
    }
    entry.half_composite_bgs.push((
        key,
        device.create_bind_group(
            "legacy_blend_half_composite",
            &cache.get_bind_group_layout(layout),
            &BindGroupEntries::sequential((
                depth,
                effects,
                effects_depth,
                scene,
                entry.bounds_buf.as_entire_binding(),
            )),
        ),
        entry.now,
    ));
    &entry.half_composite_bgs[entry.half_composite_bgs.len() - 1].1
}

fn get_or_create_bind_group<'a>(
    entry: &'a mut ViewLegacyBlendCache,
    device: &RenderDevice,
    cache: &PipelineCache,
    layout: &BindGroupLayoutDescriptor,
    scene: &bevy::render::render_resource::TextureView,
    run: &bevy::render::render_resource::TextureView,
) -> &'a BindGroup {
    let key = [scene.id(), run.id()];
    if let Some(pos) = entry.bind_groups.iter().position(|(k, ..)| *k == key) {
        let last = entry.bind_groups.len() - 1;
        if pos != last {
            entry.bind_groups.swap(pos, last);
        }
        entry.bind_groups[last].2 = entry.now;
        return &entry.bind_groups[last].1;
    }
    if entry.bind_groups.len() >= 8 {
        entry.bind_groups.remove(0);
    }
    entry.bind_groups.push((
        key,
        device.create_bind_group(
            "legacy_blend_composite",
            &cache.get_bind_group_layout(layout),
            &BindGroupEntries::sequential((scene, run, entry.bounds_buf.as_entire_binding())),
        ),
        entry.now,
    ));
    &entry.bind_groups[entry.bind_groups.len() - 1].1
}

#[allow(clippy::too_many_arguments)]
fn draw_legacy_blend(
    world: &World,
    view: ViewQuery<DrawnView, With<LinearLegacyBlend>>,
    held: Res<Held>,
    bounds: Res<LegacyBounds>,
    masks: Res<LegacyTransparencyMasks>,
    cache: Res<PipelineCache>,
    device: Res<RenderDevice>,
    queue: Res<RenderQueue>,
    (live_views, mut view_cache): (
        Option<Res<kjk_game::view_cache::LiveViews>>,
        Local<HashMap<RetainedViewEntity, ViewLegacyBlendCache>>,
    ),
    mut ctx: RenderContext,
) {
    kjk_game::view_cache::prune(&mut view_cache, live_views.as_deref());
    let view_entity = view.entity();
    let (extracted, camera, target, depth, resolution) = view.into_inner();
    let Some(frame) = &held.frame else {
        return;
    };
    let (Some(legacy), Some(modulate)) = (
        frame
            .composite
            .legacy
            .find(|id| cache.get_render_pipeline(id)),
        frame
            .composite
            .modulate
            .find(|id| cache.get_render_pipeline(id)),
    ) else {
        return;
    };
    let mut mask_written = false;
    let viewport = Viewport::from_viewport_and_override(camera.viewport.as_ref(), resolution);
    let clip_from_world =
        extracted.clip_from_view * extracted.world_from_view.to_matrix().inverse();
    let vp_area = (frame.bounds[2].saturating_sub(frame.bounds[0]) as u64)
        * (frame.bounds[3].saturating_sub(frame.bounds[1]) as u64);
    let diagnostics = ctx.diagnostic_recorder();
    let diagnostics = diagnostics.as_deref();
    let time_span = diagnostics.time_span(ctx.command_encoder(), "legacy_blend");

    let mut bound_bytes = [0u8; 16];
    for (idx, word) in frame.bounds.into_iter().enumerate() {
        bound_bytes[idx * 4..(idx + 1) * 4].copy_from_slice(&word.to_le_bytes());
    }
    let entry = view_cache
        .entry(extracted.retained_view_entity)
        .or_insert_with(|| ViewLegacyBlendCache {
            bounds_buf: device.create_buffer(&BufferDescriptor {
                label: Some("legacy_blend_bounds"),
                size: 16,
                usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            now: 0,
            bind_groups: Vec::with_capacity(8),
            half_downsample_bgs: Vec::with_capacity(4),
            half_composite_bgs: Vec::with_capacity(8),
        });
    entry.begin();
    queue.write_buffer(&entry.bounds_buf, 0, &bound_bytes);

    // Runs are drawn in sorted order. Each legacy run starts from cleared
    // targets and is composited before the next run, so every composite applies
    // only that run's accumulation and transmittance to what lies behind it.
    let mut half_depth_made = false;
    for run in &held.runs {
        let rect = || {
            project_run_rect(
                clip_from_world,
                extracted.world_from_view.translation(),
                frame.bounds,
                &held.item_entities[run.range.clone()],
                &bounds,
            )
        };
        if run.kind == Kind::Half
            && let Some((half, half_passes)) = &frame.half
        {
            // A half run whose particles are all off screen draws nothing,
            // so it skips its pass and composite.
            let scissor = match rect() {
                RunRect::Empty => continue,
                RunRect::Scissor([x0, y0, x1, y1]) => {
                    // Pad by 2 full-res pixels for the 2x2 bilateral upsample footprint.
                    let x0 = x0.saturating_sub(2).max(frame.bounds[0]);
                    let y0 = y0.saturating_sub(2).max(frame.bounds[1]);
                    let x1 = x1.saturating_add(2).min(frame.bounds[2]);
                    let y1 = y1.saturating_add(2).min(frame.bounds[3]);
                    if x1 <= x0 || y1 <= y0 {
                        continue;
                    }
                    Some([x0, y0, x1, y1])
                }
                RunRect::Full => None,
            };
            let depth_view = kjk_game::prepasses::depth_view(depth);
            if !half_depth_made {
                let ds_bg = get_or_create_half_downsample_bg(
                    entry,
                    &device,
                    &cache,
                    &half.passes.downsample_layout,
                    depth_view,
                );
                half.downsample_depth_with_bindings(&mut ctx, &cache, ds_bg);
                half_depth_made = true;
            }
            let mut pass = half.particle_pass(&mut ctx, viewport.as_ref());
            if let Err(err) =
                held.items
                    .render_range(&mut pass, world, view_entity, run.range.clone())
            {
                error!("drawing half-size legacy particles: {err:?}");
            }
            drop(pass);
            let use_full_ping_pong = match scissor {
                Some([x0, y0, x1, y1]) => {
                    let area = (x1 - x0) as u64 * (y1 - y0) as u64;
                    area * 2 >= vp_area
                }
                None => true,
            };
            composite_half_run(
                &mut ctx,
                (&cache, &device),
                entry,
                (half, half_passes),
                depth_view,
                target,
                &frame.bg_copy.default_view,
                frame.reactive.as_ref(),
                &mut mask_written,
                if use_full_ping_pong {
                    None
                } else {
                    Some(scissor.unwrap_or(frame.bounds))
                },
            );
            continue;
        }
        if run.kind == Kind::Other {
            let mut pass = ctx.begin_tracked_render_pass(RenderPassDescriptor {
                label: Some("legacy_blend_hdr_between"),
                color_attachments: &[Some(target.get_color_attachment())],
                depth_stencil_attachment: Some(depth.get_attachment(StoreOp::Store)),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            if let Some(viewport) = &viewport {
                pass.set_camera_viewport(viewport);
            }
            if let Err(err) =
                held.items
                    .render_range(&mut pass, world, view_entity, run.range.clone())
            {
                error!("drawing HDR transparents between legacy runs: {err:?}");
            }
            continue;
        }

        let Some(run_texture) = &frame.run else {
            continue;
        };
        let modulated = run.kind == Kind::Modulate;
        let pipelines = if modulated { &modulate } else { &legacy };

        let scissor = match rect() {
            RunRect::Empty => continue,
            RunRect::Scissor(r) => Some(r),
            RunRect::Full => None,
        };

        // Dense full-screen runs (large screen coverage or full-screen particle
        // sheets like Dune Sea sandstorms) use a single ping-pong composite pass
        // with hardware full-target clear. Sparse bounded runs use a scissored
        // clear triangle (`LoadOp::Load`) + in-place `copy_touched` /
        // `composite_inplace`, avoiding both the 133 MB 4K clear and full-screen
        // `ViewTarget` copies.
        let use_full_ping_pong = match scissor {
            Some([x0, y0, x1, y1]) => {
                let area = (x1 - x0) as u64 * (y1 - y0) as u64;
                area * 2 >= vp_area
            }
            None => run.has_particles,
        };
        let scissored_clear = if !use_full_ping_pong { scissor } else { None };

        {
            let load = if scissored_clear.is_some() {
                LoadOp::Load
            } else {
                LoadOp::Clear(cleared(modulated).into())
            };
            let mut pass = ctx.begin_tracked_render_pass(RenderPassDescriptor {
                label: Some("legacy_blend_run"),
                color_attachments: &[Some(RenderPassColorAttachment {
                    view: &run_texture.default_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: Operations {
                        load,
                        store: StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(depth.get_attachment(StoreOp::Store)),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            if let Some(viewport) = &viewport {
                pass.set_camera_viewport(viewport);
            }
            if let Some([sx0, sy0, sx1, sy1]) = scissored_clear {
                pass.set_scissor_rect(sx0, sy0, sx1 - sx0, sy1 - sy0);
                pass.set_render_pipeline(pipelines.clear);
                pass.draw(0..3, 0..1);
            }
            if let Err(err) =
                held.items
                    .render_range(&mut pass, world, view_entity, run.range.clone())
            {
                error!("drawing legacy transparents: {err:?}");
            }
        }

        if use_full_ping_pong {
            let post = target.post_process_write();
            let bindings = get_or_create_bind_group(
                entry,
                &device,
                &cache,
                &frame.composite.layout,
                post.source,
                &run_texture.default_view,
            );
            let main_attachment = Some(RenderPassColorAttachment {
                view: post.destination,
                depth_slice: None,
                resolve_target: None,
                ops: Operations::default(),
            });
            if let Some(mask_tex) = &frame.reactive {
                let mask_load = if mask_written {
                    LoadOp::Load
                } else {
                    mask_written = true;
                    LoadOp::Clear(LinearRgba::BLACK.into())
                };
                let mut pass = ctx
                    .command_encoder()
                    .begin_render_pass(&RenderPassDescriptor {
                        label: Some("legacy_blend_composite_reactive"),
                        color_attachments: &[
                            main_attachment,
                            Some(RenderPassColorAttachment {
                                view: &mask_tex.default_view,
                                depth_slice: None,
                                resolve_target: None,
                                ops: Operations {
                                    load: mask_load,
                                    store: StoreOp::Store,
                                },
                            }),
                        ],
                        depth_stencil_attachment: None,
                        timestamp_writes: None,
                        occlusion_query_set: None,
                        multiview_mask: None,
                    });
                pass.set_pipeline(pipelines.composite_reactive);
                pass.set_bind_group(0, bindings, &[]);
                pass.draw(0..3, 0..1);
            } else {
                let mut pass = ctx
                    .command_encoder()
                    .begin_render_pass(&RenderPassDescriptor {
                        label: Some("legacy_blend_composite"),
                        color_attachments: &[main_attachment],
                        depth_stencil_attachment: None,
                        timestamp_writes: None,
                        occlusion_query_set: None,
                        multiview_mask: None,
                    });
                pass.set_pipeline(pipelines.composite);
                pass.set_bind_group(0, bindings, &[]);
                pass.draw(0..3, 0..1);
            }
        } else {
            let [sx0, sy0, sx1, sy1] = scissor.unwrap_or(frame.bounds);
            let sw = sx1 - sx0;
            let sh = sy1 - sy0;
            let main_view = target.main_texture_view();
            {
                let copy_bindings = get_or_create_bind_group(
                    entry,
                    &device,
                    &cache,
                    &frame.composite.layout,
                    main_view,
                    &run_texture.default_view,
                );
                let mut pass = ctx
                    .command_encoder()
                    .begin_render_pass(&RenderPassDescriptor {
                        label: Some("legacy_blend_copy_touched"),
                        color_attachments: &[Some(RenderPassColorAttachment {
                            view: &frame.bg_copy.default_view,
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
                pass.set_scissor_rect(sx0, sy0, sw, sh);
                pass.set_pipeline(pipelines.copy_touched);
                pass.set_bind_group(0, copy_bindings, &[]);
                pass.draw(0..3, 0..1);
            }
            {
                let comp_bindings = get_or_create_bind_group(
                    entry,
                    &device,
                    &cache,
                    &frame.composite.layout,
                    &frame.bg_copy.default_view,
                    &run_texture.default_view,
                );
                let main_attachment = Some(RenderPassColorAttachment {
                    view: main_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: Operations {
                        load: LoadOp::Load,
                        store: StoreOp::Store,
                    },
                });
                if let Some(mask_tex) = &frame.reactive {
                    let mask_load = if mask_written {
                        LoadOp::Load
                    } else {
                        mask_written = true;
                        LoadOp::Clear(LinearRgba::BLACK.into())
                    };
                    let mut pass = ctx
                        .command_encoder()
                        .begin_render_pass(&RenderPassDescriptor {
                            label: Some("legacy_blend_composite_inplace_reactive"),
                            color_attachments: &[
                                main_attachment,
                                Some(RenderPassColorAttachment {
                                    view: &mask_tex.default_view,
                                    depth_slice: None,
                                    resolve_target: None,
                                    ops: Operations {
                                        load: mask_load,
                                        store: StoreOp::Store,
                                    },
                                }),
                            ],
                            depth_stencil_attachment: None,
                            timestamp_writes: None,
                            occlusion_query_set: None,
                            multiview_mask: None,
                        });
                    pass.set_scissor_rect(sx0, sy0, sw, sh);
                    pass.set_pipeline(pipelines.inplace_reactive);
                    pass.set_bind_group(0, comp_bindings, &[]);
                    pass.draw(0..3, 0..1);
                } else {
                    let mut pass = ctx
                        .command_encoder()
                        .begin_render_pass(&RenderPassDescriptor {
                            label: Some("legacy_blend_composite_inplace"),
                            color_attachments: &[main_attachment],
                            depth_stencil_attachment: None,
                            timestamp_writes: None,
                            occlusion_query_set: None,
                            multiview_mask: None,
                        });
                    pass.set_scissor_rect(sx0, sy0, sw, sh);
                    pass.set_pipeline(pipelines.inplace);
                    pass.set_bind_group(0, comp_bindings, &[]);
                    pass.draw(0..3, 0..1);
                }
            }
        }
    }
    if mask_written && let Some(mask_tex) = &frame.reactive {
        masks.set_view(extracted.retained_view_entity, mask_tex.texture.clone());
    }
    time_span.end(ctx.command_encoder());
}

/// The half-size texture laid over the frame (`composite_legacy`). Sparse
/// bounded runs use scissored `copy_touched_legacy` + `composite_legacy_inplace`
/// to avoid full-screen target copies; dense/unbounded runs use a single
/// ping-pong pass. Both paths update the FSR 3.1 / DLSS reactive mask when
/// `reactive` is present.
#[allow(clippy::too_many_arguments)]
fn composite_half_run(
    ctx: &mut RenderContext,
    (cache, device): (&PipelineCache, &RenderDevice),
    entry: &mut ViewLegacyBlendCache,
    (half, passes): (&HalfFrame, &crate::effects_quality::LegacyPasses),
    depth_view: &bevy::render::render_resource::TextureView,
    target: &ViewTarget,
    bg_copy: &bevy::render::render_resource::TextureView,
    reactive: Option<&CachedTexture>,
    mask_written: &mut bool,
    inplace_scissor: Option<[u32; 4]>,
) {
    if let Some([sx0, sy0, sx1, sy1]) = inplace_scissor {
        let (Some(copy_touched), Some(inplace)) = (
            cache.get_render_pipeline(passes.copy_touched),
            cache.get_render_pipeline(passes.inplace),
        ) else {
            return;
        };
        let sw = sx1 - sx0;
        let sh = sy1 - sy0;
        let main_view = target.main_texture_view();
        {
            let copy_bindings = get_or_create_half_composite_bg(
                entry,
                device,
                cache,
                &half.passes.composite_layout,
                depth_view,
                &half.colour.default_view,
                &half.depth.default_view,
                main_view,
            );
            let mut pass = ctx
                .command_encoder()
                .begin_render_pass(&RenderPassDescriptor {
                    label: Some("legacy_blend_half_copy_touched"),
                    color_attachments: &[Some(RenderPassColorAttachment {
                        view: bg_copy,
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
            pass.set_scissor_rect(sx0, sy0, sw, sh);
            pass.set_pipeline(copy_touched);
            pass.set_bind_group(0, copy_bindings, &[]);
            pass.draw(0..3, 0..1);
        }
        {
            let comp_bindings = get_or_create_half_composite_bg(
                entry,
                device,
                cache,
                &half.passes.composite_layout,
                depth_view,
                &half.colour.default_view,
                &half.depth.default_view,
                bg_copy,
            );
            let main_attachment = Some(RenderPassColorAttachment {
                view: main_view,
                depth_slice: None,
                resolve_target: None,
                ops: Operations {
                    load: LoadOp::Load,
                    store: StoreOp::Store,
                },
            });
            if let Some((mask_tex, inplace_reactive)) = reactive.and_then(|mask_tex| {
                Some((
                    mask_tex,
                    cache.get_render_pipeline(passes.inplace_reactive)?,
                ))
            }) {
                let mask_load = if *mask_written {
                    LoadOp::Load
                } else {
                    *mask_written = true;
                    LoadOp::Clear(LinearRgba::BLACK.into())
                };
                let mut pass = ctx
                    .command_encoder()
                    .begin_render_pass(&RenderPassDescriptor {
                        label: Some("legacy_blend_half_composite_inplace_reactive"),
                        color_attachments: &[
                            main_attachment,
                            Some(RenderPassColorAttachment {
                                view: &mask_tex.default_view,
                                depth_slice: None,
                                resolve_target: None,
                                ops: Operations {
                                    load: mask_load,
                                    store: StoreOp::Store,
                                },
                            }),
                        ],
                        depth_stencil_attachment: None,
                        timestamp_writes: None,
                        occlusion_query_set: None,
                        multiview_mask: None,
                    });
                pass.set_scissor_rect(sx0, sy0, sw, sh);
                pass.set_pipeline(inplace_reactive);
                pass.set_bind_group(0, comp_bindings, &[]);
                pass.draw(0..3, 0..1);
            } else {
                let mut pass = ctx
                    .command_encoder()
                    .begin_render_pass(&RenderPassDescriptor {
                        label: Some("legacy_blend_half_composite_inplace"),
                        color_attachments: &[main_attachment],
                        depth_stencil_attachment: None,
                        timestamp_writes: None,
                        occlusion_query_set: None,
                        multiview_mask: None,
                    });
                pass.set_scissor_rect(sx0, sy0, sw, sh);
                pass.set_pipeline(inplace);
                pass.set_bind_group(0, comp_bindings, &[]);
                pass.draw(0..3, 0..1);
            }
        }
        return;
    }

    let Some(composite) = cache.get_render_pipeline(half.passes.composite) else {
        return;
    };
    let post = target.post_process_write();
    let (source, destination) = (post.source, post.destination);
    let bindings = get_or_create_half_composite_bg(
        entry,
        device,
        cache,
        &half.passes.composite_layout,
        depth_view,
        &half.colour.default_view,
        &half.depth.default_view,
        source,
    );
    let main_attachment = Some(RenderPassColorAttachment {
        view: destination,
        depth_slice: None,
        resolve_target: None,
        ops: Operations::default(),
    });
    if let Some((mask_tex, composite_reactive)) = reactive.and_then(|mask_tex| {
        Some((
            mask_tex,
            cache.get_render_pipeline(passes.composite_reactive)?,
        ))
    }) {
        let mask_load = if *mask_written {
            LoadOp::Load
        } else {
            *mask_written = true;
            LoadOp::Clear(LinearRgba::BLACK.into())
        };
        let mut pass = ctx
            .command_encoder()
            .begin_render_pass(&RenderPassDescriptor {
                label: Some("legacy_blend_half_composite_reactive"),
                color_attachments: &[
                    main_attachment,
                    Some(RenderPassColorAttachment {
                        view: &mask_tex.default_view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: Operations {
                            load: mask_load,
                            store: StoreOp::Store,
                        },
                    }),
                ],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
        pass.set_pipeline(composite_reactive);
        pass.set_bind_group(0, bindings, &[]);
        pass.draw(0..3, 0..1);
    } else {
        let mut pass = ctx
            .command_encoder()
            .begin_render_pass(&RenderPassDescriptor {
                label: Some("legacy_blend_half_composite"),
                color_attachments: &[main_attachment],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
        pass.set_pipeline(composite);
        pass.set_bind_group(0, bindings, &[]);
        pass.draw(0..3, 0..1);
    }
}

fn give_back(
    view: ViewQuery<&ExtractedView, With<LinearLegacyBlend>>,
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
        let item = before.swap_remove(&key).or_else(|| {
            held.items.items.swap_remove(&key).map(|mut item| {
                if let Some(original) = variants.original.get(&item.pipeline) {
                    item.pipeline = *original;
                }
                item
            })
        });
        if let Some(item) = item {
            phase.items.insert(key, item);
        }
    }
}

#[cfg(feature = "probes")]
pub fn probes() -> sim::probe::Checks {
    use sim::probe::check;

    let blend = |src_factor: BlendFactor, dst_factor: BlendFactor| BlendState {
        color: BlendComponent {
            src_factor,
            dst_factor,
            operation: BlendOperation::Add,
        },
        alpha: BlendComponent::OVER,
    };
    let additive = blend(BlendFactor::SrcAlpha, BlendFactor::One);
    let modulate = blend(BlendFactor::Dst, BlendFactor::Src);
    // Each blend with its run's kind, and with what it multiplies the
    // texture's alpha by. A legacy item's colour is blended as in the frame.
    let wrong: Vec<&str> = [
        (
            "alpha",
            BlendState::ALPHA_BLENDING,
            Kind::Legacy,
            BlendFactor::OneMinusSrcAlpha,
        ),
        ("additive", additive, Kind::Legacy, BlendFactor::One),
        (
            "add one",
            blend(BlendFactor::One, BlendFactor::One),
            Kind::Legacy,
            BlendFactor::One,
        ),
        (
            "hologram",
            hologram_blend(),
            Kind::Legacy,
            BlendFactor::SrcAlpha,
        ),
        ("modulate", modulate, Kind::Modulate, BlendFactor::One),
    ]
    .into_iter()
    .filter(|&(_, original, kind, through)| {
        let colour = match kind {
            Kind::Modulate => dimmed_by(BlendFactor::Src),
            _ => original.color,
        };
        let wanted = BlendState {
            color: colour,
            alpha: dimmed_by(through),
        };
        run_blend(original) != Some((wanted, kind))
    })
    .map(|(name, ..)| name)
    .collect();

    vec![
        (
            "run_blend_maps_all_legacy_modes",
            check(wrong.is_empty(), format!("wrong blends: {wrong:?}")),
        ),
        (
            "half_copy_routes_particles_only",
            half_copy_probe(BlendState::ALPHA_BLENDING, additive, modulate),
        ),
        (
            "emitter_covered_clips_quads",
            crate::effects_quality::covered_quad_probe(),
        ),
    ]
}

/// A particle drawn with an alpha blend or an additive blend gets a
/// half-size copy whose one target keeps what shows through in its alpha.
/// A modulated particle, a particle drawn on top of everything and a mesh
/// that is not a particle get none.
#[cfg(feature = "probes")]
fn half_copy_probe(
    alpha: BlendState,
    additive: BlendState,
    modulate: BlendState,
) -> Result<String, String> {
    let pipeline =
        |blend: BlendState, particles: bool, compare: CompareFunction| RenderPipelineDescriptor {
            vertex: bevy::render::render_resource::VertexState {
                shader: if particles {
                    crate::material::PARTICLES_SHADER
                } else {
                    crate::material::SHADER
                },
                ..default()
            },
            fragment: Some(FragmentState {
                shader: crate::material::SHADER,
                targets: vec![Some(ColorTargetState {
                    format: TARGET_FORMAT,
                    blend: Some(blend),
                    write_mask: ColorWrites::ALL,
                })],
                ..default()
            }),
            depth_stencil: Some(DepthStencilState {
                format: CORE_3D_DEPTH_FORMAT,
                depth_write_enabled: Some(false),
                depth_compare: Some(compare),
                stencil: StencilState::default(),
                bias: DepthBiasState::default(),
            }),
            ..default()
        };
    let single = |copy: Option<RenderPipelineDescriptor>, through: BlendFactor| {
        copy.and_then(|copy| copy.fragment).is_some_and(|fragment| {
            let half_def = fragment
                .shader_defs
                .contains(&ShaderDefVal::from(crate::effects_quality::HALF_SIZE_DEF));
            matches!(
                fragment.targets.as_slice(),
                [Some(target)] if target.blend.is_some_and(|blend| {
                    blend.alpha.src_factor == BlendFactor::Zero && blend.alpha.dst_factor == through
                })
            ) && half_def
        })
    };
    let near = CompareFunction::GreaterEqual;
    let alpha_ok = single(
        half_copy(&pipeline(alpha, true, near)),
        BlendFactor::OneMinusSrcAlpha,
    );
    let additive_ok = single(half_copy(&pipeline(additive, true, near)), BlendFactor::One);
    let modulate_kept = half_copy(&pipeline(modulate, true, near)).is_none();
    let on_top_kept = half_copy(&pipeline(alpha, true, CompareFunction::Always)).is_none();
    let mesh_kept = half_copy(&pipeline(alpha, false, near)).is_none();
    sim::probe::check(
        alpha_ok && additive_ok && modulate_kept && on_top_kept && mesh_kept,
        format!(
            "alpha {alpha_ok}, additive {additive_ok}, modulate full size {modulate_kept}, on top full size {on_top_kept}, mesh full size {mesh_kept}"
        ),
    )
}
