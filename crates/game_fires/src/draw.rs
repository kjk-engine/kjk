//! Draws the fires' volumes (`fires.wesl`) after the scene and before the
//! sun's shafts.
//!
//! Each volume in view draws the inside of its box into a picture of half
//! the scene's size, from the farthest to the nearest. So only the pixels a
//! box covers cost anything. One more draw, cut to the boxes' part of the
//! screen, lays that picture over the scene. The box's empty blocks are
//! stepped over, the steps grow with the distance, and a ray stops where the
//! scene or thick smoke ends it.

use std::collections::HashMap;
use std::sync::Arc;

use bevy::camera::{Hdr, MainPassResolutionOverride, Viewport};
use bevy::core_pipeline::prepass::ViewPrepassTextures;
use bevy::core_pipeline::{Core3d, Core3dSystems, FullscreenShader};
use bevy::diagnostic::FrameCount;
use bevy::prelude::*;
use bevy::render::camera::ExtractedCamera;
use bevy::render::diagnostic::RecordDiagnostics;
use bevy::render::extract_component::{ExtractComponent, ExtractComponentPlugin};
use bevy::render::render_resource::binding_types::{
    sampler, texture_2d, texture_3d, texture_depth_2d, uniform_buffer,
};
use bevy::render::render_resource::{
    AddressMode, BindGroup, BindGroupEntries, BindGroupLayoutDescriptor, BindGroupLayoutEntries,
    BlendComponent, BlendFactor, BlendOperation, BlendState, CachedRenderPipelineId,
    ColorTargetState, ColorWrites, Extent3d, Face, FilterMode, FragmentState, LoadOp, Operations,
    PipelineCache, PrimitiveState, RenderPassColorAttachment, RenderPassDescriptor,
    RenderPipelineDescriptor, Sampler, SamplerBindingType, SamplerDescriptor, ShaderStages,
    ShaderType, StoreOp, TextureDescriptor, TextureDimension, TextureFormat, TextureSampleType,
    TextureUsages, TextureView, TextureViewDescriptor, UniformBuffer, VertexState,
};
use bevy::render::renderer::{RenderContext, RenderDevice, RenderQueue, ViewQuery};
use bevy::render::view::{
    ExtractedView, RetainedViewEntity, ViewTarget, ViewUniform, ViewUniformOffset, ViewUniforms,
};
use bevy::render::{Render, RenderApp, RenderStartup, RenderSystems};
use bevy::shader::ShaderDefVal;

use kjk_game::lifecycle_view::SceneCamera;
use kjk_game::passes::VolumetricsPass;
use kjk_game::prepasses::{
    DeclarePrepassNeeds, DepthCoverage, DerivedPrepasses, Need, PrepassNeeds,
};
use kjk_game::scene::game_to_bevy;

use crate::file::{AreaFires, Sheet, Volume};
use crate::{CanDraw, FiresNow};

const NOISE: u32 = 64;

/// A scene camera that draws the fires.
#[derive(Component, ExtractComponent, Clone, Copy, Default)]
#[extract_app(bevy::render::RenderApp)]
struct FiresView;

pub(crate) fn add(app: &mut App) {
    app.add_plugins(ExtractComponentPlugin::<FiresView>::default())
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
            pass.after(Core3dSystems::MainPass)
                .before(VolumetricsPass)
                .before(Core3dSystems::EarlyPostProcess),
        );
}

/// Chooses the cameras that draw fires, and asks for the depth they read.
#[allow(clippy::type_complexity)]
fn mark(
    now: Res<FiresNow>,
    mut can: ResMut<CanDraw>,
    mut needs: ResMut<PrepassNeeds>,
    cameras: Query<
        (Entity, Has<Hdr>, &Msaa, Has<FiresView>),
        (SceneCamera, With<DerivedPrepasses>),
    >,
    mut commands: Commands,
) {
    let able = cameras
        .iter()
        .any(|(_, hdr, msaa, _)| hdr && *msaa == Msaa::Off);
    can.set_if_neq(CanDraw(able && !turned_off()));
    for (camera, hdr, msaa, marked) in &cameras {
        let on = now.fires.is_some() && hdr && *msaa == Msaa::Off;
        if on {
            needs.declare(
                "fires",
                Need {
                    depth: DepthCoverage::Full,
                    normals: false,
                    motion: false,
                },
            );
        }
        if on && !marked {
            commands.entity(camera).try_insert(FiresView);
        }
        if !on && marked {
            commands.entity(camera).try_remove::<FiresView>();
        }
    }
}

/// `KJK_FIRES=off` keeps KOTOR's own fires, to compare pictures and frames.
fn turned_off() -> bool {
    static OFF: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *OFF.get_or_init(|| std::env::var("KJK_FIRES").is_ok_and(|v| v == "off"))
}

/// What `fires.wesl` reads of a volume (`Fire`).
#[derive(Clone, Default, ShaderType)]
struct FireParams {
    cells_from_world: Mat4,
    cells: Vec4,
    play: Vec4,
    across: Vec4,
    smoke_texel: Vec4,
    light_texel: Vec4,
    smoke: Vec4,
    sun1_way: Vec4,
    sun1: Vec4,
    sun2_way: Vec4,
    sun2: Vec4,
    sky: Vec4,
    glow: Vec4,
    fog_colour: Vec4,
    fog: Vec4,
    bounds: Vec4,
    half: Vec4,
}

/// A volume on the graphics card.
struct Loaded {
    views: [TextureView; 4],
    params: UniformBuffer<FireParams>,
}

/// The volumes of the fires drawn now.
#[derive(Resource, Default)]
struct OnCard {
    of: Option<Arc<AreaFires>>,
    volumes: Vec<Loaded>,
    noise: Option<TextureView>,
}

#[derive(Resource)]
struct Pipeline {
    march_layout: BindGroupLayoutDescriptor,
    lay_layout: BindGroupLayoutDescriptor,
    fullscreen: FullscreenShader,
    march: CachedRenderPipelineId,
    lay: HashMap<TextureFormat, CachedRenderPipelineId>,
    smooth: Sampler,
    repeat: Sampler,
}

/// The pipeline that lays the fires over a view's own format.
#[derive(Component)]
struct LayPipeline(CachedRenderPipelineId);

fn shader() -> Handle<Shader> {
    crate::SHADERS[0].handle()
}

fn over(alpha: BlendComponent) -> Option<BlendState> {
    Some(BlendState {
        color: BlendComponent {
            src_factor: BlendFactor::One,
            dst_factor: BlendFactor::SrcAlpha,
            operation: BlendOperation::Add,
        },
        alpha,
    })
}

fn init(
    mut commands: Commands,
    cache: Res<PipelineCache>,
    device: Res<RenderDevice>,
    fullscreen: Res<FullscreenShader>,
) {
    let volume = || texture_3d(TextureSampleType::Float { filterable: true });
    let march_layout = BindGroupLayoutDescriptor::new(
        "fires_march",
        &BindGroupLayoutEntries::sequential(
            ShaderStages::VERTEX_FRAGMENT,
            (
                uniform_buffer::<ViewUniform>(true),
                uniform_buffer::<FireParams>(false),
                texture_depth_2d(),
                volume(),
                volume(),
                volume(),
                volume(),
                volume(),
                sampler(SamplerBindingType::Filtering),
                sampler(SamplerBindingType::Filtering),
            ),
        ),
    );
    let lay_layout = BindGroupLayoutDescriptor::new(
        "fires_lay",
        &BindGroupLayoutEntries::sequential(
            ShaderStages::FRAGMENT,
            (
                uniform_buffer::<ViewUniform>(true),
                uniform_buffer::<FireParams>(false),
                texture_depth_2d(),
                texture_2d(TextureSampleType::Float { filterable: false }),
            ),
        ),
    );
    let defs = vec![ShaderDefVal::from("FIRES_MARCH")];
    let march = cache.queue_render_pipeline(RenderPipelineDescriptor {
        label: Some("fires_march".into()),
        layout: vec![march_layout.clone()],
        vertex: VertexState {
            constants: Vec::new(),
            shader: shader(),
            shader_defs: defs.clone(),
            entry_point: Some("box_vertex".into()),
            buffers: Vec::new(),
        },
        // The far sides alone, so that the eye may stand inside the box.
        primitive: PrimitiveState {
            cull_mode: Some(Face::Front),
            ..default()
        },
        fragment: Some(FragmentState {
            constants: Vec::new(),
            shader: shader(),
            shader_defs: defs,
            entry_point: Some("march".into()),
            targets: vec![Some(ColorTargetState {
                format: TextureFormat::Rgba16Float,
                blend: over(BlendComponent {
                    src_factor: BlendFactor::Zero,
                    dst_factor: BlendFactor::SrcAlpha,
                    operation: BlendOperation::Add,
                }),
                write_mask: ColorWrites::ALL,
            })],
        }),
        ..default()
    });
    let linear = |mode: AddressMode| {
        device.create_sampler(&SamplerDescriptor {
            label: Some("fires"),
            address_mode_u: mode,
            address_mode_v: mode,
            address_mode_w: mode,
            mag_filter: FilterMode::Linear,
            min_filter: FilterMode::Linear,
            ..default()
        })
    };
    commands.insert_resource(Pipeline {
        march_layout,
        lay_layout,
        fullscreen: fullscreen.clone(),
        march,
        lay: HashMap::new(),
        smooth: linear(AddressMode::ClampToEdge),
        repeat: linear(AddressMode::Repeat),
    });
}

/// Puts the drawn area's volumes on the card, and takes the last area's off.
fn upload(
    now: Res<FiresNow>,
    device: Res<RenderDevice>,
    queue: Res<RenderQueue>,
    mut card: ResMut<OnCard>,
) {
    let same = match (&now.fires, &card.of) {
        (Some(a), Some(b)) => Arc::ptr_eq(a, b),
        (None, None) => true,
        _ => false,
    };
    if same {
        return;
    }
    *card = OnCard::default();
    let Some(fires) = &now.fires else {
        return;
    };
    let put = |size: UVec3, format: TextureFormat, bytes: &[u8]| {
        device
            .create_texture_with_data(
                &queue,
                &TextureDescriptor {
                    label: Some("fires_volume"),
                    size: Extent3d {
                        width: size.x,
                        height: size.y,
                        depth_or_array_layers: size.z,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: TextureDimension::D3,
                    format,
                    usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
                    view_formats: &[],
                },
                default(),
                bytes,
            )
            .create_view(&TextureViewDescriptor::default())
    };
    let sheet = |sheet: &Sheet, bytes: &[u8]| {
        let format = match sheet.channels {
            1 => TextureFormat::R8Unorm,
            2 => TextureFormat::Rg8Unorm,
            _ => TextureFormat::Rgba8Unorm,
        };
        put(sheet.size, format, bytes)
    };
    card.volumes = fires
        .volumes
        .iter()
        .map(|volume| {
            let mut at = 0;
            let views = volume.sheets.map(|s| {
                let end = at + s.bytes() as usize;
                let view = sheet(&s, &volume.bytes[at..end]);
                at = end;
                view
            });
            Loaded {
                views,
                params: UniformBuffer::from(FireParams::default()),
            }
        })
        .collect();
    card.noise = Some(put(
        UVec3::splat(NOISE),
        TextureFormat::R8Unorm,
        &billows(NOISE as i32),
    ));
    card.of = Some(fires.clone());
}

/// A cube of round billows of three sizes that repeats at its sides: 0 at a
/// billow's middle and 1 in the creases between them.
fn billows(size: i32) -> Vec<u8> {
    let hash = |x: i32, y: i32, z: i32, n: u32| {
        let mut h = (x as u32)
            .wrapping_mul(0x9E37_79B1)
            .wrapping_add((y as u32).wrapping_mul(0x85EB_CA77))
            .wrapping_add((z as u32).wrapping_mul(0xC2B2_AE3D))
            .wrapping_add(n.wrapping_mul(0x27D4_EB2F));
        h ^= h >> 15;
        h = h.wrapping_mul(0x2C1B_3C6D);
        h ^= h >> 12;
        h = h.wrapping_mul(0x297A_2D39);
        ((h ^ (h >> 15)) & 0xFFFF) as f32 / 65535.0
    };
    let nearest = |p: Vec3, cells: i32| {
        let q = p * cells as f32;
        let base = q.floor().as_ivec3();
        let mut best = 9.0f32;
        for n in 0..27 {
            let c = base + IVec3::new(n % 3 - 1, n / 3 % 3 - 1, n / 9 - 1);
            let w = IVec3::new(
                c.x.rem_euclid(cells),
                c.y.rem_euclid(cells),
                c.z.rem_euclid(cells),
            );
            let salt = cells as u32 * 7;
            let point = c.as_vec3()
                + Vec3::new(
                    hash(w.x, w.y, w.z, salt),
                    hash(w.x, w.y, w.z, salt + 1),
                    hash(w.x, w.y, w.z, salt + 2),
                );
            best = best.min(q.distance_squared(point));
        }
        best.sqrt().min(1.0)
    };
    let mut out = Vec::with_capacity((size * size * size) as usize);
    for z in 0..size {
        for y in 0..size {
            for x in 0..size {
                let p = Vec3::new(x as f32, y as f32, z as f32) / size as f32;
                let n = 0.55 * nearest(p, 4) + 0.30 * nearest(p, 8) + 0.15 * nearest(p, 16);
                out.push((n * 255.0) as u8);
            }
        }
    }
    out
}

fn prepare(
    mut commands: Commands,
    cache: Res<PipelineCache>,
    mut pipeline: ResMut<Pipeline>,
    views: Query<(Entity, &ExtractedView), With<FiresView>>,
) {
    let pipeline = &mut *pipeline;
    for (entity, view) in &views {
        let format = view.target_format;
        let id = *pipeline.lay.entry(format).or_insert_with(|| {
            cache.queue_render_pipeline(RenderPipelineDescriptor {
                label: Some("fires_lay".into()),
                layout: vec![pipeline.lay_layout.clone()],
                vertex: pipeline.fullscreen.to_vertex_state(),
                fragment: Some(FragmentState {
                    constants: Vec::new(),
                    shader: shader(),
                    shader_defs: Vec::new(),
                    entry_point: Some("lay".into()),
                    targets: vec![Some(ColorTargetState {
                        format,
                        blend: over(BlendComponent {
                            src_factor: BlendFactor::Zero,
                            dst_factor: BlendFactor::One,
                            operation: BlendOperation::Add,
                        }),
                        write_mask: ColorWrites::ALL,
                    })],
                }),
                ..default()
            })
        });
        commands.entity(entity).insert(LayPipeline(id));
    }
}

/// Turns the world (Bevy space) into cells of the volume's box.
fn cells_from_world(volume: &Volume) -> Mat4 {
    let turn = Mat4::from_rotation_z(-volume.turn.y.atan2(volume.turn.x));
    Mat4::from_scale(Vec3::splat(1.0 / volume.cell))
        * turn
        * Mat4::from_translation(-volume.corner)
        * Mat4::from_quat(game_to_bevy().inverse())
}

/// The part of the view that a box covers, as shares of its width and
/// height from the top left, or none when the box is out of view.
fn covered(clip_from_cells: Mat4, cells: Vec3) -> Option<[Vec2; 2]> {
    let corners = [0, 1, 2, 3, 4, 5, 6, 7].map(|n: u32| {
        let at = Vec3::new((n & 1) as f32, (n >> 1 & 1) as f32, (n >> 2) as f32) * cells;
        clip_from_cells * at.extend(1.0)
    });
    let beyond = |test: fn(Vec4) -> bool| corners.iter().all(|c| test(*c));
    if beyond(|c| c.w <= 0.0)
        || beyond(|c| c.x > c.w)
        || beyond(|c| c.x < -c.w)
        || beyond(|c| c.y > c.w)
        || beyond(|c| c.y < -c.w)
    {
        return None;
    }
    if corners.iter().any(|c| c.w <= 0.05) {
        return Some([Vec2::ZERO, Vec2::ONE]);
    }
    let (mut lo, mut hi) = (Vec2::ONE, Vec2::ZERO);
    for c in corners {
        let at = Vec2::new(c.x / c.w * 0.5 + 0.5, 0.5 - c.y / c.w * 0.5);
        lo = lo.min(at);
        hi = hi.max(at);
    }
    Some([
        lo.clamp(Vec2::ZERO, Vec2::ONE),
        hi.clamp(Vec2::ZERO, Vec2::ONE),
    ])
}

/// What a frame draws of a volume.
fn params(volume: &Volume, now: &FiresNow, turned: Mat4, frame: u32) -> FireParams {
    let look = &volume.look;
    let [smoke, _, light, blocks] = volume.sheets;
    let spin = Mat4::from_rotation_z(-volume.turn.y.atan2(volume.turn.x));
    let sun = |n: usize| {
        let (way, colour) = now.suns[n];
        (
            spin.transform_vector3(way).extend(0.0),
            (colour * look.sun_gain).extend(0.0),
        )
    };
    let ((sun1_way, sun1), (sun2_way, sun2)) = (sun(0), sun(1));
    let playing = (now.clock * volume.fps).rem_euclid(volume.frames as f32);
    FireParams {
        cells_from_world: turned,
        cells: volume.cells.as_vec3().extend(volume.cell),
        play: Vec4::new(
            volume.frames as f32,
            playing.min(volume.frames as f32 - 0.001),
            volume.fps,
            volume.thick * look.thicker,
        ),
        across: Vec4::new(
            smoke.across as f32,
            light.across as f32,
            blocks.across as f32,
            volume.fastest,
        ),
        smoke_texel: (1.0 / smoke.size.as_vec3()).extend(0.0),
        light_texel: (1.0 / light.size.as_vec3()).extend(0.0),
        smoke: look.smoke.extend(look.flame),
        sun1_way,
        sun1,
        sun2_way,
        sun2,
        sky: look.sky.extend(look.detail),
        glow: look.glow.extend(look.detail_m / volume.cell),
        fog_colour: now.fog_colour.extend(0.0),
        fog: Vec4::new(
            now.fog_range.x,
            now.fog_range.y,
            now.clock,
            (frame % 4096) as f32,
        ),
        ..default()
    }
}

/// A view's half-size picture.
struct Half {
    size: UVec2,
    view: TextureView,
}

type FiresViewData = (
    &'static ExtractedView,
    &'static ExtractedCamera,
    &'static ViewTarget,
    &'static ViewUniformOffset,
    &'static ViewPrepassTextures,
    Option<&'static MainPassResolutionOverride>,
    &'static LayPipeline,
);

#[allow(clippy::too_many_arguments)]
fn pass(
    view: ViewQuery<FiresViewData, With<FiresView>>,
    pipeline: Option<Res<Pipeline>>,
    now: Res<FiresNow>,
    mut card: ResMut<OnCard>,
    view_uniforms: Res<ViewUniforms>,
    frame: Res<FrameCount>,
    compiled: Res<kjk_game::pipelines::Compiled>,
    cache: Res<PipelineCache>,
    device: Res<RenderDevice>,
    queue: Res<RenderQueue>,
    pass_times: Option<Res<kjk_game::pass_times::PassTimes>>,
    mut halves: Local<HashMap<RetainedViewEntity, Half>>,
    mut ctx: RenderContext,
) {
    let (extracted, camera, target, offset, prepass, resolution, lay) = view.into_inner();
    if kjk_game::render_options::overdraw_debug() != 0 {
        return;
    }
    let (Some(pipeline), Some(fires)) = (pipeline, &now.fires) else {
        return;
    };
    let (Some(march), Some(lay)) = (
        compiled.render(&cache, pipeline.march),
        compiled.render(&cache, lay.0),
    ) else {
        return;
    };
    let (Some(view_binding), Some(depth)) = (view_uniforms.uniforms.binding(), &prepass.depth)
    else {
        return;
    };
    let whole = target.main_texture().size();
    let (corner, size) =
        match Viewport::from_viewport_and_override(camera.viewport.as_ref(), resolution) {
            Some(vp) => (vp.physical_position, vp.physical_size.max(UVec2::ONE)),
            None => (UVec2::ZERO, UVec2::new(whole.width, whole.height)),
        };

    let world_from_view = extracted.world_from_view.to_matrix();
    let clip_from_world = extracted.clip_from_view * world_from_view.inverse();
    let eye = extracted.world_from_view.translation();
    let mut drawn: Vec<(usize, f32, Mat4, [Vec2; 2])> = fires
        .volumes
        .iter()
        .take(card.volumes.len())
        .enumerate()
        .filter_map(|(n, volume)| {
            let turned = cells_from_world(volume);
            let cells = volume.cells.as_vec3();
            let area = covered(clip_from_world * turned.inverse(), cells)?;
            let at = turned.transform_point3(eye);
            let near = at.distance(at.clamp(Vec3::ZERO, cells)) * volume.cell;
            Some((n, near, turned, area))
        })
        .collect();
    if drawn.is_empty() {
        return;
    }
    drawn.sort_by(|a, b| b.1.total_cmp(&a.1));

    // As for the sun's shafts, no more than half of 1080p: smoke has no
    // finer detail to show on a larger screen.
    let longest = size.max_element().div_ceil(2).min(960) as f32;
    let shrink = longest / size.max_element() as f32;
    let half_size = (size.as_vec2() * shrink).round().as_uvec2().max(UVec2::ONE);
    let half = halves
        .entry(extracted.retained_view_entity)
        .or_insert_with(|| Half {
            size: half_size,
            view: half_picture(&device, half_size),
        });
    if half.size != half_size {
        *half = Half {
            size: half_size,
            view: half_picture(&device, half_size),
        };
    }

    let card = &mut *card;
    let Some(noise) = &card.noise else {
        return;
    };
    let depth_view = &depth.texture.default_view;
    let mut groups: Vec<BindGroup> = Vec::with_capacity(drawn.len());
    for (n, _, turned, _) in &drawn {
        let loaded = &mut card.volumes[*n];
        let mut fire = params(&fires.volumes[*n], &now, *turned, frame.0);
        fire.bounds = Vec4::new(
            corner.x as f32,
            corner.y as f32,
            size.x as f32,
            size.y as f32,
        );
        fire.half = Vec4::new(half_size.x as f32, half_size.y as f32, 0.0, 0.0);
        loaded.params.set(fire);
        loaded.params.write_buffer(&device, &queue);
        let Some(fire) = loaded.params.binding() else {
            return;
        };
        let [smoke, moves, light, blocks] = &loaded.views;
        groups.push(device.create_bind_group(
            "fires_march",
            &cache.get_bind_group_layout(&pipeline.march_layout),
            &BindGroupEntries::sequential((
                view_binding.clone(),
                fire,
                depth_view,
                smoke,
                moves,
                light,
                blocks,
                noise,
                &pipeline.smooth,
                &pipeline.repeat,
            )),
        ));
    }
    let Some(fire) = card.volumes[drawn[0].0].params.binding() else {
        return;
    };
    let lay_group = device.create_bind_group(
        "fires_lay",
        &cache.get_bind_group_layout(&pipeline.lay_layout),
        &BindGroupEntries::sequential((view_binding, fire, depth_view, &half.view)),
    );
    let (mut lo, mut hi) = (Vec2::ONE, Vec2::ZERO);
    for (.., area) in &drawn {
        lo = lo.min(area[0]);
        hi = hi.max(area[1]);
    }
    let edge = Vec2::splat(3.0);
    let from = (lo * size.as_vec2() - edge)
        .max(Vec2::ZERO)
        .floor()
        .as_uvec2();
    let to = (hi * size.as_vec2() + edge).ceil().as_uvec2().min(size);
    if to.x <= from.x || to.y <= from.y {
        return;
    }

    let diagnostics = ctx.diagnostic_recorder();
    let diagnostics = diagnostics.as_deref();
    let time_span = diagnostics.time_span(ctx.command_encoder(), "fires");
    let pairs = pass_times
        .as_deref()
        .and_then(|times| times.pairs("fires", 2));
    if let (Some(times), Some(pairs)) = (&pass_times, &pairs) {
        times.tie(ctx.command_encoder(), target.main_texture_view(), pairs);
    }
    {
        let mut pass = ctx
            .command_encoder()
            .begin_render_pass(&RenderPassDescriptor {
                label: Some("fires_march"),
                color_attachments: &[Some(RenderPassColorAttachment {
                    view: &half.view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: Operations {
                        load: LoadOp::Clear(LinearRgba::BLACK.into()),
                        store: StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: pairs.as_ref().map(|pairs| pairs.render(0)),
                occlusion_query_set: None,
                multiview_mask: None,
            });
        pass.set_pipeline(march);
        for group in &groups {
            pass.set_bind_group(0, group, &[offset.offset]);
            pass.draw(0..36, 0..1);
        }
    }
    {
        let mut pass = ctx
            .command_encoder()
            .begin_render_pass(&RenderPassDescriptor {
                label: Some("fires_lay"),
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
                timestamp_writes: pairs.as_ref().map(|pairs| pairs.render(1)),
                occlusion_query_set: None,
                multiview_mask: None,
            });
        pass.set_pipeline(lay);
        pass.set_bind_group(0, &lay_group, &[offset.offset]);
        pass.set_scissor_rect(
            corner.x + from.x,
            corner.y + from.y,
            to.x - from.x,
            to.y - from.y,
        );
        pass.draw(0..3, 0..1);
    }
    time_span.end(ctx.command_encoder());
}

fn half_picture(device: &RenderDevice, size: UVec2) -> TextureView {
    device
        .create_texture(&TextureDescriptor {
            label: Some("fires_half"),
            size: Extent3d {
                width: size.x,
                height: size.y,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format: TextureFormat::Rgba16Float,
            usage: TextureUsages::RENDER_ATTACHMENT | TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        })
        .create_view(&TextureViewDescriptor::default())
}
