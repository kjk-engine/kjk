//! The screens over the world as KOTOR blends them: in gamma space. The
//! screens draw into an image of their own whose values are the art's
//! sRGB-encoded ones (`ui_view`: textures uploaded unconverted, a target
//! that stores what it is given), so they blend among themselves as the
//! games and `ui::raster` do; then one pass over the window composites it
//! (premultiplied) over the world, which keeps encoded values too
//! (`scene::encoded_view`): `screens + (1 - alpha) · world`. Blended in
//! linear light instead, a translucent dark panel reads lighter than the
//! games'. The same pass lifts or lowers the whole frame by the
//! brightness's gamma (`display`): `value^(1 / gamma)`.

use std::collections::HashMap;

use crate::shader_checks::load_internal_asset;
use bevy::asset::uuid_handle;
use bevy::core_pipeline::{Core3d, Core3dSystems, FullscreenShader};
use bevy::prelude::*;
use bevy::render::diagnostic::RecordDiagnostics;
use bevy::render::extract_component::{ExtractComponent, ExtractComponentPlugin};
use bevy::render::render_asset::RenderAssets;
use bevy::render::render_resource::binding_types::{sampler, texture_2d, uniform_buffer_sized};
use bevy::render::render_resource::{
    BindGroup, BindGroupEntries, BindGroupLayoutDescriptor, BindGroupLayoutEntries, Buffer,
    BufferDescriptor, BufferUsages, CachedRenderPipelineId, ColorTargetState, ColorWrites,
    FilterMode, FragmentState, Operations, PipelineCache, RenderPassColorAttachment,
    RenderPassDescriptor, RenderPipelineDescriptor, Sampler, SamplerBindingType, SamplerDescriptor,
    ShaderStages, Texture, TextureDescriptor, TextureDimension, TextureFormat, TextureSampleType,
    TextureUsages, TextureView, TextureViewDescriptor, TextureViewId,
};
use bevy::render::renderer::{RenderContext, RenderDevice, RenderQueue, ViewQuery};
use bevy::render::texture::GpuImage;
use bevy::render::view::{ExtractedView, RetainedViewEntity, ViewTarget};
use bevy::render::{Render, RenderApp, RenderStartup, RenderSystems};

const SHADER: Handle<Shader> = uuid_handle!("8e0b6a41-27c3-4f5d-9a1e-6c4d2b7f3e90");
/// `kjk::ui_over`: the screens drawn over the frame. This pass uses it, and
/// so do `rolloff` and `sharpen` when they draw the screens themselves.
const OVER_SHADER: Handle<Shader> = uuid_handle!("cc293db8-f9a9-4c5c-bda8-cbe2db582972");

/// Loads `kjk::ui_over`. Every plugin whose shader imports it calls this, so
/// the module is there whichever of those plugins an app adds.
pub(crate) fn load_over_shader(app: &mut App) {
    load_internal_asset!(app, OVER_SHADER, "ui_over.wesl", crate::shader_checks::wesl);
}

/// On the camera that composites: the screens' image, the snapshot image for
/// seamless menu transitions, and the frame's gamma (1 as drawn).
#[derive(Component, ExtractComponent, Clone, PartialEq)]
#[extract_app(bevy::render::RenderApp)]
pub struct UiComposite {
    pub screens: Handle<Image>,
    pub previous: Handle<Image>,
    pub gamma: f32,
    /// When true, copies `screens` into `previous` on the GPU this frame.
    pub capture: bool,
    /// Transition progress in `0.0..1.0` (`< 0.0` when inactive).
    pub progress: f32,
    /// Wipe direction: `+1.0` left-to-right, `-1.0` right-to-left.
    pub direction: f32,
    /// Accent glow colour along the wipe edge.
    pub tint: [f32; 3],
    /// The screens are held back, and the window shows the world alone
    /// (the main menu waits for its 3D view: `gui_scene::hold_menu`).
    pub held: bool,
    /// The screens are left out for this frame, and the window shows the
    /// world alone with the brightness still applied (a photo mode
    /// screenshot: `photo_mode::bare_shot`).
    pub bare: bool,
    /// The world drawn this frame is kept as a still, for the frames it
    /// rests behind a docked menu (`ui_view::rest_scene`).
    pub keep_world: bool,
    /// The world is not drawn this frame, and the still kept last shows in
    /// its place.
    pub show_still: bool,
    /// A menu is docked beside the world. The still is kept for as long, and
    /// freed once no menu is docked.
    pub docked: bool,
    /// How far the low health vignette has crept in, from 0 (none) to 1
    /// (in full): the world under the screens reddens at its edges
    /// (`low_health`).
    pub vignette: f32,
    /// The target glow's mask (`target_glow`): the outline of the target
    /// whose glow fades in or out, in its red channel or its green one.
    /// `None` until a glow has shown.
    pub glow_mask: Option<Handle<Image>>,
    /// The two glows of `glow_mask`'s red and green channels: each one's
    /// colour, in stored values, and how far it has faded in (0 to 1).
    pub glows: [[f32; 4]; 2],
    /// The medpac and stim effect's weights this frame (`stim_fx::Weights::words`):
    /// the cyan vignette, its pulse, the colour split, the lens punch, the
    /// corner blur, the contrast, the highlights' lift, and the seconds into
    /// the run; then the Force Heal's sparkles and their own seconds, and two
    /// unused values. All 0 while it does not show.
    pub stim: [f32; 12],
}

impl UiComposite {
    /// Whether drawing the screens would leave the frame exactly as it is.
    /// That is the case when the screens are left out (`bare`), nothing is
    /// captured, no transition runs, the gamma is 1, and no still is kept or
    /// shown.
    pub(crate) fn changes_nothing(&self) -> bool {
        self.bare
            && !self.capture
            && self.progress < 0.0
            && (self.gamma - 1.0).abs() <= 1e-4
            && !self.uses_still()
    }

    /// Whether this frame keeps or shows the world's still. Only this pass
    /// can do either, so an earlier pass must not draw the screens.
    pub(crate) fn uses_still(&self) -> bool {
        self.keep_world || self.show_still
    }

    /// Whether the composite draws more than the screens this frame: the low
    /// health vignette, a target glow or the medpac and stim effect, which only its own pass draws
    /// (`ui_composite.wesl`). A pass before it then leaves the screens to it
    /// (`merge_choice`).
    pub(crate) fn draws_more(&self) -> bool {
        self.vignette > 0.0
            || self.glows.iter().any(|glow| glow[3] > 0.0)
            || self.stim[..7].iter().any(|weight| *weight != 0.0)
            || self.stim[8] != 0.0
    }

    /// The settings as the shaders read them (`ui_over::screens_over`). They
    /// are the gamma, the progress, the wipe's direction, 1 when the screens
    /// are left out, and the tint. `last` fills the eighth value, which a
    /// pass may use for a setting of its own.
    pub(crate) fn settings(&self, last: f32) -> [f32; 8] {
        [
            self.gamma,
            self.progress,
            self.direction,
            if self.bare { 1.0 } else { 0.0 },
            self.tint[0],
            self.tint[1],
            self.tint[2],
            last,
        ]
    }

    pub fn new(screens: Handle<Image>, previous: Handle<Image>) -> UiComposite {
        UiComposite {
            screens,
            previous,
            gamma: 1.0,
            capture: false,
            progress: -1.0,
            direction: 1.0,
            tint: [0.0; 3],
            held: false,
            bare: false,
            keep_world: false,
            show_still: false,
            docked: false,
            vignette: 0.0,
            glow_mask: None,
            glows: [[0.0; 4]; 2],
            stim: [0.0; 12],
        }
    }
}

#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct UiCompositePass;

pub struct UiCompositePlugin;

impl Plugin for UiCompositePlugin {
    fn build(&self, app: &mut App) {
        load_over_shader(app);
        load_internal_asset!(app, SHADER, "ui_composite.wesl", crate::shader_checks::wesl);
        app.add_plugins(ExtractComponentPlugin::<UiComposite>::default());
        let Some(render_app) = app.get_sub_app_mut(RenderApp) else {
            return;
        };
        render_app
            .add_systems(RenderStartup, init)
            .add_systems(Render, prepare.in_set(RenderSystems::Prepare))
            .add_systems(
                Core3d,
                composite
                    .in_set(UiCompositePass)
                    .in_set(Core3dSystems::PostProcess)
                    .after(crate::video_effect::VideoEffectPass),
            );
    }
}

/// The pass's bindings (the world, the screens, a sampler) and its
/// pipeline for each target format.
#[derive(Resource)]
struct Pipeline {
    layout: BindGroupLayoutDescriptor,
    sampler: Sampler,
    /// The glow's mask: read smoothly between its pixels.
    smooth: Sampler,
    fullscreen: FullscreenShader,
    ids: HashMap<TextureFormat, CachedRenderPipelineId>,
}

#[derive(Component)]
struct PipelineId(CachedRenderPipelineId);

fn init(mut commands: Commands, device: Res<RenderDevice>, fullscreen: Res<FullscreenShader>) {
    let layout = BindGroupLayoutDescriptor::new(
        "ui_composite",
        &BindGroupLayoutEntries::sequential(
            ShaderStages::FRAGMENT,
            (
                texture_2d(TextureSampleType::Float { filterable: true }),
                texture_2d(TextureSampleType::Float { filterable: true }),
                texture_2d(TextureSampleType::Float { filterable: true }),
                sampler(SamplerBindingType::Filtering),
                uniform_buffer_sized(false, None),
                texture_2d(TextureSampleType::Float { filterable: true }),
                sampler(SamplerBindingType::Filtering),
            ),
        ),
    );
    // Both images are the window's size: each pixel read as it is.
    let sampler = device.create_sampler(&SamplerDescriptor {
        mag_filter: FilterMode::Nearest,
        min_filter: FilterMode::Nearest,
        ..SamplerDescriptor::default()
    });
    let smooth = device.create_sampler(&SamplerDescriptor {
        mag_filter: FilterMode::Linear,
        min_filter: FilterMode::Linear,
        ..SamplerDescriptor::default()
    });
    commands.insert_resource(Pipeline {
        layout,
        sampler,
        smooth,
        fullscreen: fullscreen.clone(),
        ids: HashMap::new(),
    });
}

fn prepare(
    mut commands: Commands,
    cache: Res<PipelineCache>,
    mut pipeline: ResMut<Pipeline>,
    views: Query<(Entity, &ExtractedView), With<UiComposite>>,
) {
    let pipeline = &mut *pipeline;
    for (entity, view) in &views {
        let format = view.target_format;
        let id = *pipeline.ids.entry(format).or_insert_with(|| {
            cache.queue_render_pipeline(RenderPipelineDescriptor {
                label: Some("ui_composite".into()),
                layout: vec![pipeline.layout.clone()],
                vertex: pipeline.fullscreen.to_vertex_state(),
                fragment: Some(FragmentState {
                    shader: SHADER,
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

/// What a pass that runs before the screens' composite does with the
/// screens on a frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Merge {
    /// The composite's own pass draws the screens, if it draws anything.
    Separate,
    /// Drawing the screens would change nothing, so neither pass draws them.
    Nothing,
    /// The earlier pass draws the screens in its own pass.
    Draw,
}

/// Whether a pass that runs before the screens' composite may draw the
/// screens itself. It may not when `KJK_FUSE_POST=off`, when frame generation
/// needs a HUD-less scene frame, or when another pass runs between the two
/// (Video Grade or ReShade's depth view).
pub(crate) fn merge_allowed(has_video_grade: bool, fg_hudless: bool) -> bool {
    crate::render_options::fuse_post_enabled()
        && !fg_hudless
        && !has_video_grade
        && !crate::reshade::depth_debug_enabled()
}

/// What a pass does with the screens on this frame. `allowed` says whether
/// it may draw them (`merge_allowed`, and the pass's own conditions). A
/// camera without `UiComposite`, or whose screens are held back, is left to
/// the composite's own pass, which then draws nothing. A camera that keeps or
/// shows the world's still is also left to the composite's own pass.
pub(crate) fn merge_choice(allowed: bool, composite: Option<&UiComposite>) -> Merge {
    match composite {
        Some(composite)
            if allowed && !composite.held && !composite.uses_still() && !composite.draws_more() =>
        {
            if composite.changes_nothing() {
                Merge::Nothing
            } else {
                Merge::Draw
            }
        }
        _ => Merge::Separate,
    }
}

/// The screens and the previous screens of a composite, once both images are
/// on the GPU.
pub(crate) struct Screens<'a> {
    pub composite: &'a UiComposite,
    pub screens: &'a GpuImage,
    pub previous: &'a GpuImage,
}

impl<'a> Screens<'a> {
    pub(crate) fn find(
        composite: &'a UiComposite,
        images: &'a RenderAssets<GpuImage>,
    ) -> Option<Screens<'a>> {
        Some(Screens {
            composite,
            screens: images.get(&composite.screens)?,
            previous: images.get(&composite.previous)?,
        })
    }

    /// Copies the screens into the previous screens' image when the
    /// composite asks for it (`capture`). A transition then wipes from that
    /// copy to the new screens.
    pub(crate) fn capture(&self, ctx: &mut RenderContext) {
        let size = self.screens.texture_descriptor.size;
        if !self.composite.capture || size != self.previous.texture_descriptor.size {
            return;
        }
        ctx.command_encoder().copy_texture_to_texture(
            self.screens.texture.as_image_copy(),
            self.previous.texture.as_image_copy(),
            size,
        );
    }

    /// The key of a cached bind group that reads `source` and these images.
    pub(crate) fn key(&self, source: TextureViewId) -> [TextureViewId; 3] {
        [
            source,
            self.screens.texture_view.id(),
            self.previous.texture_view.id(),
        ]
    }
}

/// A pass's bind group for `key`, kept between frames. Each pass keeps at
/// most four, the one used last at the end, and makes a new one with `make`
/// when none matches.
pub(crate) fn cached_bind_group<K: PartialEq>(
    groups: &mut Vec<(K, BindGroup)>,
    key: K,
    make: impl FnOnce() -> BindGroup,
) -> &BindGroup {
    if let Some(pos) = groups.iter().position(|(known, _)| *known == key) {
        let found = groups.remove(pos);
        groups.push(found);
    } else {
        if groups.len() >= 4 {
            groups.remove(0);
        }
        groups.push((key, make()));
    }
    &groups[groups.len() - 1].1
}

/// A uniform buffer of `size` bytes that the queue writes into each frame.
pub(crate) fn settings_buffer(device: &RenderDevice, label: &'static str, size: u64) -> Buffer {
    device.create_buffer(&BufferDescriptor {
        label: Some(label),
        size,
        usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

/// Writes `words`, at most 28 of them, into the start of `buffer` as
/// little-endian 32-bit values.
pub(crate) fn write_words(queue: &RenderQueue, buffer: &Buffer, words: &[u32]) {
    let mut bytes = [0u8; 112];
    let used = &mut bytes[..words.len() * 4];
    let (chunks, _) = used.as_chunks_mut::<4>();
    for (chunk, word) in chunks.iter_mut().zip(words) {
        *chunk = word.to_le_bytes();
    }
    queue.write_buffer(buffer, 0, used);
}

struct ViewUiCompositeCache {
    settings_buf: Buffer,
    /// Each keyed by the world, the screens, the previous screens and the
    /// glow's mask it reads.
    bind_groups: Vec<(([TextureViewId; 3], TextureViewId), BindGroup)>,
    still: Option<Still>,
}

/// The world as last kept (`UiComposite::keep_world`), as large as the
/// window's main texture and in its format.
struct Still {
    texture: Texture,
    view: TextureView,
    filled: bool,
}

#[allow(clippy::too_many_arguments)]
fn composite(
    view: ViewQuery<(&ExtractedView, &ViewTarget, &UiComposite, &PipelineId)>,
    pipeline: Res<Pipeline>,
    mut fused: Option<ResMut<crate::rolloff::FusedPostViews>>,
    #[cfg(feature = "fsr")] active_fg: Option<Res<crate::frame_gen::ActiveFrameGen>>,
    #[cfg(feature = "fsr")] fg_ui: Option<Res<crate::frame_gen::FgComposeSnapshot>>,
    cache: Res<PipelineCache>,
    compiled: Res<crate::pipelines::Compiled>,
    images: Res<RenderAssets<GpuImage>>,
    device: Res<RenderDevice>,
    queue: Res<RenderQueue>,
    (live_views, mut view_cache): (
        Option<Res<crate::view_cache::LiveViews>>,
        Local<HashMap<RetainedViewEntity, ViewUiCompositeCache>>,
    ),
    mut ctx: RenderContext,
) {
    crate::view_cache::prune(&mut view_cache, live_views.as_deref());
    let (extracted, target, composite, id) = view.into_inner();
    let view_key = extracted.retained_view_entity;
    // Once the target glow has let its mask go, a bind group that still reads
    // it would keep the mask's memory on the graphics card. The bind groups
    // made without a mask read the screens in its place.
    if composite.glow_mask.is_none()
        && let Some(entry) = view_cache.get_mut(&view_key)
    {
        entry
            .bind_groups
            .retain(|(([_, screens, _], mask), _)| mask == screens);
    }
    #[cfg(feature = "fsr")]
    let fg_hudless = active_fg.as_deref().is_some_and(|fg| fg.hudless());
    // The pass before this one has drawn the screens already.
    if fused
        .as_deref_mut()
        .is_some_and(|f| f.composited.remove(&view_key))
    {
        return;
    }
    if composite.held || composite.changes_nothing() {
        #[cfg(feature = "fsr")]
        if fg_hudless && let Some(fg_ui) = fg_ui.as_deref() {
            fg_ui.set(None);
        }
        return;
    }
    let (Some(render), Some(drawn)) = (
        compiled.render(&cache, id.0),
        Screens::find(composite, &images),
    ) else {
        return;
    };
    drawn.capture(&mut ctx);
    let entry = view_cache
        .entry(view_key)
        .or_insert_with(|| ViewUiCompositeCache {
            settings_buf: settings_buffer(&device, "ui_composite", 112),
            bind_groups: Vec::with_capacity(4),
            still: None,
        });
    if composite.docked {
        let main = target.main_texture();
        let fits = entry.still.as_ref().is_some_and(|still| {
            still.texture.size() == main.size() && still.texture.format() == main.format()
        });
        if !fits && !composite.keep_world {
            entry.still = None;
        } else if !fits {
            let texture = device.create_texture(&TextureDescriptor {
                label: Some("ui_composite_world_still"),
                size: main.size(),
                mip_level_count: 1,
                sample_count: 1,
                dimension: TextureDimension::D2,
                format: main.format(),
                usage: TextureUsages::COPY_DST | TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            });
            let view = texture.create_view(&TextureViewDescriptor::default());
            entry.still = Some(Still {
                texture,
                view,
                filled: false,
            });
        }
        if composite.keep_world
            && let Some(still) = entry.still.as_mut()
        {
            ctx.command_encoder().copy_texture_to_texture(
                main.as_image_copy(),
                still.texture.as_image_copy(),
                main.size(),
            );
            still.filled = true;
        }
    } else {
        entry.still = None;
    }
    #[cfg(feature = "fsr")]
    if fg_hudless {
        if let Some(fg_ui) = fg_ui.as_deref() {
            fg_ui.set(Some(crate::frame_gen::ComposeUiInputs {
                screens: wgpu::Texture::clone(&drawn.screens.texture),
                previous: wgpu::Texture::clone(&drawn.previous.texture),
                settings: composite.settings(0.0),
            }));
        }
        return;
    }
    let post = target.post_process_write();
    let world = match entry.still.as_ref() {
        Some(still) if composite.show_still && still.filled => &still.view,
        _ => post.source,
    };
    // The target glow's colours and mask (`target_glow`). Until the mask is
    // on the GPU the screens stand in for it, and no glow is drawn.
    let mask = composite
        .glow_mask
        .as_ref()
        .and_then(|mask| images.get(mask));
    let mut glows = composite.glows;
    if mask.is_none() {
        glows[0][3] = 0.0;
        glows[1][3] = 0.0;
    }
    let mask_view = mask.map_or(&drawn.screens.texture_view, |mask| &mask.texture_view);
    // The screens' settings, the vignette in their eighth value, then the
    // two glows and the medpac and stim effect (`ui_composite.wesl`'s
    // `CompositeSettings`).
    let mut words = [0.0f32; 28];
    words[..8].copy_from_slice(&composite.settings(composite.vignette));
    words[8..12].copy_from_slice(&glows[0]);
    words[12..16].copy_from_slice(&glows[1]);
    words[16..].copy_from_slice(&composite.stim);
    write_words(&queue, &entry.settings_buf, &words.map(f32::to_bits));
    let key = (drawn.key(world.id()), mask_view.id());
    let bindings = cached_bind_group(&mut entry.bind_groups, key, || {
        device.create_bind_group(
            "ui_composite",
            &cache.get_bind_group_layout(&pipeline.layout),
            &BindGroupEntries::sequential((
                world,
                &drawn.screens.texture_view,
                &drawn.previous.texture_view,
                &pipeline.sampler,
                entry.settings_buf.as_entire_binding(),
                mask_view,
                &pipeline.smooth,
            )),
        )
    });
    // The pass's time on the GPU, where a run measures it
    // (`console::gpu_times`).
    let diagnostics = ctx.diagnostic_recorder();
    let diagnostics = diagnostics.as_deref();
    let time_span = diagnostics.time_span(ctx.command_encoder(), "ui_composite");
    {
        let mut pass = ctx
            .command_encoder()
            .begin_render_pass(&RenderPassDescriptor {
                label: Some("ui_composite"),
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
        pass.set_bind_group(0, bindings, &[]);
        pass.draw(0..3, 0..1);
    }
    time_span.end(ctx.command_encoder());
}
