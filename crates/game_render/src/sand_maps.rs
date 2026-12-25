//! Draws the traced sand's maps (`sand_maps.wesl`,
//! `kjk_game::sand_relief::SAND_MAPS`) on the graphics card, before any
//! camera draws. They hold what is the same in every frame, so the floor's
//! shader reads it in place of working it out for each pixel.
//!
//! All of them are drawn when an area's ground is uploaded. The suns' shadows
//! are drawn again alone when a sun has moved, as nothing else depends on the
//! light.

use bevy::core_pipeline::FullscreenShader;
use bevy::prelude::*;
use bevy::render::extract_resource::{ExtractResource, ExtractResourcePlugin};
use bevy::render::render_asset::RenderAssets;
use bevy::render::render_resource::binding_types::{sampler, texture_2d, uniform_buffer};
use bevy::render::render_resource::{
    BindGroup, BindGroupEntries, BindGroupEntry, BindGroupLayoutDescriptor, BindGroupLayoutEntries,
    BindingResource, Buffer, BufferDescriptor, BufferUsages, CachedRenderPipelineId,
    ColorTargetState, ColorWrites, CommandEncoder, Extent3d, FilterMode, FragmentState, LoadOp,
    Operations, Origin3d, TexelCopyBufferLayout, TexelCopyTextureInfo, Texture, TextureAspect, TextureDescriptor,
    TextureDimension, TextureFormat, TextureUsages,
    PipelineCache, RenderPassColorAttachment, RenderPassDescriptor, RenderPipeline,
    RenderPipelineDescriptor, Sampler, SamplerBindingType, SamplerDescriptor, ShaderStages,
    StoreOp, TextureId, TextureSampleType, TextureView, TextureViewDescriptor,
};
use bevy::render::renderer::{
    RenderContext, RenderDevice, RenderGraph, RenderGraphSystems, RenderQueue,
};
use bevy::render::storage::GpuShaderBuffer;
use bevy::render::texture::GpuImage;
use bevy::render::{RenderApp, RenderStartup};
use bevy::shader::ShaderDefVal;
use kjk_game::ground::{GROUND_PARAMS, GroundCanvasFrame};
use kjk_game::prepasses::{DeclarePrepassNeeds, DepthCoverage, Need, PrepassNeeds};
use kjk_game::rolloff::LightingMode;
use kjk_game::sand_gust::{LIVE_M, SandGustNow, Walk};
use kjk_game::sand_relief::{SAND_MAPS, SAND_RIPPLES, SAND_SUNS};
use kjk_game::scene::{PrimaryScene, SceneLights, has_primary_scene};
use kjk_game::sky_now::{Reader, SkyNow};

/// The material group the ground's own bindings sit in, the last of a map's
/// four groups.
const GROUND_GROUP: u32 = 3;

/// Each map's place in `SAND_MAPS`.
const TOPS: usize = 0;
const FORMS: usize = 1;
const SLOPES: usize = 2;
const SUNS: usize = 3;
const RISES: usize = 4;
const CELLS: usize = 5;
const PAINTED: usize = 6;

/// The two suns' ways in world space, w 1 where there is one.
#[derive(Resource, ExtractResource, Clone, Default, PartialEq)]
#[extract_app(bevy::render::RenderApp)]
struct SandSuns([Vec4; 2]);

pub struct SandMapsPlugin;

impl Plugin for SandMapsPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(ExtractResourcePlugin::<SandGustNow>::default())
            .init_resource::<SandSuns>()
            .add_plugins(ExtractResourcePlugin::<SandSuns>::default())
            .add_systems(PostUpdate, find_suns.run_if(has_primary_scene))
            .add_systems(Last, need_depth.in_set(DeclarePrepassNeeds));
        crate::shaders::SAND_MAPS.load(app);
        let Some(render_app) = app.get_sub_app_mut(RenderApp) else {
            return;
        };
        render_app
            .init_resource::<Drawn>()
            .init_resource::<Live>()
            .add_systems(RenderStartup, init)
            .add_systems(
                RenderGraph,
                (draw, blow)
                    .chain()
                    .in_set(RenderGraphSystems::Render)
                    .before(bevy::core_pipeline::schedule::camera_driver),
            );
    }
}

/// The suns as the shader's probe list has them, and the map of their shadows,
/// which takes its memory only while one of them is low.
fn find_suns(
    primary: PrimaryScene,
    sky: Res<SkyNow>,
    lights: Option<Res<SceneLights>>,
    mut suns: ResMut<SandSuns>,
    mut images: ResMut<Assets<Image>>,
    mut held: Local<Option<u32>>,
) {
    let Some(scene) = primary.get() else { return };
    let lamps = lights.as_ref().map_or(&[][..], |lights| &lights.all[..]);
    let now = sky.suns_or(Reader::Sand, lamps);
    suns.set_if_neq(SandSuns(now.packed().map(|(way, _)| way)));
    let side = scene.ground.as_ref().and_then(|g| {
        let low = g.ground.sand_low_sun();
        let suns = suns.0.iter().any(|sun| sun.w > 0.5 && sun.y < low);
        let sand = g.ground.sand.as_ref()?;
        suns.then_some(sand.field.width)
    });
    if primary.is_changed() || *held != side {
        *held = side;
        let map = kjk_game::sand_relief::map(&SAND_SUNS, side);
        kjk_game::video_memory::replace_shared(&mut images, &SAND_SUNS, map);
    }
}

/// The main pass takes the sand's points from the depth prepass
/// (`odyssey.wesl`), so that prepass has to be drawn.
fn need_depth(
    lighting: Option<Res<LightingMode>>,
    primary: PrimaryScene,
    mut needs: ResMut<PrepassNeeds>,
) {
    let sand = primary.get().is_some_and(|scene| {
        scene
            .ground
            .as_ref()
            .is_some_and(|g| g.ground.sand.is_some())
    });
    if sand && lighting.is_some_and(|mode| mode.enhanced()) {
        needs.declare(
            "traced sand",
            Need {
                depth: DepthCoverage::Full,
                ..Need::default()
            },
        );
    }
}

/// What the maps were last drawn from.
#[derive(Resource, Default)]
struct Drawn {
    shape: Option<(TextureId, TextureId, u32)>,
    /// The suns' map and the suns it was drawn for.
    suns: Option<(TextureId, SandSuns)>,
}

#[derive(Resource)]
struct Pipelines {
    ground: BindGroupLayoutDescriptor,
    empty: BindGroupLayoutDescriptor,
    heights: BindGroupLayoutDescriptor,
    larger: BindGroupLayoutDescriptor,
    /// The maps' pipelines and the one that halves a map, asked for once an
    /// area has traced sand.
    draw: Option<([CachedRenderPipelineId; 7], CachedRenderPipelineId)>,
    /// The strong gust's: what it reads, the pipelines that redraw the
    /// field and the swells' two maps, asked for once an area has such gusts, and its numbers.
    kept: BindGroupLayoutDescriptor,
    field: Option<[CachedRenderPipelineId; 3]>,
    gust: Buffer,
    /// How far the swells have walked (`Walk`).
    walks: Texture,
    fullscreen: FullscreenShader,
    smooth: Sampler,
    suns: Buffer,
}

fn init(mut commands: Commands, device: Res<RenderDevice>, fullscreen: Res<FullscreenShader>) {
    let entries: Vec<_> = crate::material::ground_entries()
        .into_iter()
        .filter(|e| [54, 77].contains(&e.binding))
        .collect();
    let ground = BindGroupLayoutDescriptor::new("sand_maps_ground", &entries);
    let empty = BindGroupLayoutDescriptor::new("sand_maps_empty", &[]);
    let picture = || texture_2d(TextureSampleType::Float { filterable: true });
    let heights = BindGroupLayoutDescriptor::new(
        "sand_maps_heights",
        &BindGroupLayoutEntries::sequential(
            ShaderStages::FRAGMENT,
            (
                picture(),
                picture(),
                sampler(SamplerBindingType::Filtering),
                uniform_buffer::<[Vec4; 2]>(false),
            ),
        ),
    );
    let larger = BindGroupLayoutDescriptor::new(
        "sand_maps_larger",
        &BindGroupLayoutEntries::sequential(ShaderStages::FRAGMENT, (picture(),)),
    );
    let kept = BindGroupLayoutDescriptor::new(
        "sand_maps_kept",
        &BindGroupLayoutEntries::sequential(
            ShaderStages::FRAGMENT,
            (
                texture_2d(TextureSampleType::Uint),
                uniform_buffer::<[Vec4; 5]>(false),
                texture_2d(TextureSampleType::Float { filterable: false }),
            ),
        ),
    );
    commands.insert_resource(Pipelines {
        kept,
        field: None,
        gust: device.create_buffer(&BufferDescriptor {
            label: Some("sand_maps_gust"),
            size: 80,
            usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        }),
        walks: device.create_texture(&TextureDescriptor {
            label: Some("sand_maps_walks"),
            size: WALKS,
            mip_level_count: 1,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format: TextureFormat::Rg32Float,
            usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
            view_formats: &[],
        }),
        ground,
        empty,
        heights,
        larger,
        draw: None,
        fullscreen: fullscreen.clone(),
        smooth: device.create_sampler(&SamplerDescriptor {
            label: Some("sand_maps"),
            mag_filter: FilterMode::Linear,
            min_filter: FilterMode::Linear,
            ..default()
        }),
        suns: device.create_buffer(&BufferDescriptor {
            label: Some("sand_maps_suns"),
            size: 32,
            usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        }),
    });
}

const WALKS: Extent3d = Extent3d {
    width: Walk::ROWS as u32,
    height: 2 * Walk::CELLS as u32,
    depth_or_array_layers: 1,
};

impl Pipelines {
    fn queue(
        &self,
        cache: &PipelineCache,
    ) -> ([CachedRenderPipelineId; 7], CachedRenderPipelineId) {
        let pipeline = |entry: &'static str, map: usize, layout: Vec<BindGroupLayoutDescriptor>| {
            cache.queue_render_pipeline(RenderPipelineDescriptor {
                label: Some(format!("sand_maps_{entry}").into()),
                layout,
                vertex: self.fullscreen.to_vertex_state(),
                fragment: Some(FragmentState {
                    shader: crate::shaders::SAND_MAPS.handle(),
                    shader_defs: vec![
                        ShaderDefVal::from("GROUND_LAYERS"),
                        ShaderDefVal::from("SAND_RELIEF"),
                        ShaderDefVal::UInt("MATERIAL_BIND_GROUP".into(), GROUND_GROUP),
                    ],
                    entry_point: Some(entry.into()),
                    targets: vec![Some(ColorTargetState {
                        format: SAND_MAPS[map].1,
                        blend: None,
                        write_mask: ColorWrites::ALL,
                    })],
                    ..default()
                }),
                ..default()
            })
        };
        let from_field = || {
            vec![
                self.empty.clone(),
                self.empty.clone(),
                self.empty.clone(),
                self.ground.clone(),
            ]
        };
        let from_heights = || {
            vec![
                self.heights.clone(),
                self.empty.clone(),
                self.empty.clone(),
                self.ground.clone(),
            ]
        };
        let draw = [
            pipeline("draw_tops", TOPS, from_field()),
            pipeline("draw_forms", FORMS, from_field()),
            pipeline("draw_slopes", SLOPES, from_field()),
            pipeline("draw_suns", SUNS, from_heights()),
            pipeline("draw_rises", RISES, from_field()),
            pipeline("draw_cells", CELLS, from_field()),
            pipeline("draw_painted", PAINTED, from_field()),
        ];
        let smaller = pipeline("smaller", SLOPES, vec![self.larger.clone()]);
        (draw, smaller)
    }
}

/// One mip level of a map.
fn level(image: &GpuImage, level: u32) -> TextureView {
    image.texture.create_view(&TextureViewDescriptor {
        label: Some("sand_maps_level"),
        base_mip_level: level,
        mip_level_count: Some(1),
        ..default()
    })
}

#[allow(clippy::too_many_arguments)]
fn draw(
    pipelines: Option<ResMut<Pipelines>>,
    suns: Option<Res<SandSuns>>,
    frame: Option<Res<GroundCanvasFrame>>,
    mut drawn: ResMut<Drawn>,
    cache: Res<PipelineCache>,
    images: Res<RenderAssets<GpuImage>>,
    buffers: Res<RenderAssets<GpuShaderBuffer>>,
    device: Res<RenderDevice>,
    queue: Res<RenderQueue>,
    mut ctx: RenderContext,
) {
    let (Some(mut pipelines), Some(suns), Some(frame)) = (pipelines, suns, frame) else {
        return;
    };
    let (Some(field), Some(params)) = (images.get(&SAND_RIPPLES), buffers.get(&GROUND_PARAMS))
    else {
        return;
    };
    let maps: Option<Vec<&GpuImage>> = SAND_MAPS.iter().map(|(h, ..)| images.get(h)).collect();
    let Some(maps) = maps else {
        return;
    };
    // An area without traced sand has a field of one texel, and so has every
    // map. A map of the area before may still be there for a frame.
    let side = field.texture.width();
    let fits = SAND_MAPS
        .iter()
        .zip(&maps)
        .all(|((handle, _, texels, _), map)| {
            let width = map.texture.width();
            width == texels.texels(side) || (*handle == SAND_SUNS && width == 1)
        });
    if side < 3 || !fits {
        return;
    }
    let shape = Some((
        field.texture.id(),
        maps[TOPS].texture.id(),
        frame.generation,
    ));
    let again = drawn.shape != shape;
    let from = Some((maps[SUNS].texture.id(), suns.clone()));
    if !again && drawn.suns == from {
        return;
    }
    let (draw, smaller) = match pipelines.draw {
        Some(ids) => ids,
        None => {
            let ids = pipelines.queue(&cache);
            *pipelines.draw.insert(ids)
        }
    };
    let pipelines = pipelines.into_inner();
    let ready: Option<Vec<_>> = draw
        .iter()
        .chain([&smaller])
        .map(|id| cache.get_render_pipeline(*id))
        .collect();
    let Some(ready) = ready else {
        return;
    };
    let ways: Vec<u8> = suns
        .0
        .iter()
        .flat_map(|way| way.to_array())
        .flat_map(f32::to_le_bytes)
        .collect();
    queue.write_buffer(&pipelines.suns, 0, &ways);
    let ground = device.create_bind_group(
        "sand_maps_ground",
        &cache.get_bind_group_layout(&pipelines.ground),
        &[
            BindGroupEntry {
                binding: 54,
                resource: params.buffer.as_entire_binding(),
            },
            BindGroupEntry {
                binding: 77,
                resource: BindingResource::TextureView(&field.texture_view),
            },
        ],
    );
    let empty = device.create_bind_group(
        "sand_maps_empty",
        &cache.get_bind_group_layout(&pipelines.empty),
        &[],
    );
    let heights = device.create_bind_group(
        "sand_maps_heights",
        &cache.get_bind_group_layout(&pipelines.heights),
        &BindGroupEntries::sequential((
            &maps[TOPS].texture_view,
            &maps[FORMS].texture_view,
            &pipelines.smooth,
            pipelines.suns.as_entire_binding(),
        )),
    );
    let encoder = ctx.command_encoder();
    // The suns' map is one texel while no sun is low.
    let low = maps[SUNS].texture.width() > 1;
    let shapes = [TOPS, FORMS, SLOPES, RISES, CELLS, PAINTED]
        .into_iter()
        .filter(|_| again);
    for map in shapes.chain([SUNS].into_iter().filter(|_| low)) {
        let target = level(maps[map], 0);
        let first = if map == SUNS { &heights } else { &empty };
        fill(
            encoder,
            &target,
            ready[map],
            &[first, &empty, &empty, &ground],
        );
        if !SAND_MAPS[map].3 {
            continue;
        }
        for smaller in 1..maps[map].texture.mip_level_count() {
            let from = device.create_bind_group(
                "sand_maps_larger",
                &cache.get_bind_group_layout(&pipelines.larger),
                &BindGroupEntries::single(&level(maps[map], smaller - 1)),
            );
            let target = level(maps[map], smaller);
            fill(encoder, &target, ready[SAND_MAPS.len()], &[&from]);
        }
    }
    drawn.shape = shape;
    drawn.suns = from;
}

/// Draws the whole of `target` with `pipeline` and `groups`.
fn fill(
    encoder: &mut CommandEncoder,
    target: &TextureView,
    pipeline: &RenderPipeline,
    groups: &[&BindGroup],
) {
    fill_part(encoder, target, pipeline, groups, None);
}

/// As `fill`, or only the texels of `part`: its corner and its size.
fn fill_part(
    encoder: &mut CommandEncoder,
    target: &TextureView,
    pipeline: &RenderPipeline,
    groups: &[&BindGroup],
    part: Option<[u32; 4]>,
) {
    let mut pass = encoder.begin_render_pass(&RenderPassDescriptor {
        label: Some("sand_maps"),
        color_attachments: &[Some(RenderPassColorAttachment {
            view: target,
            depth_slice: None,
            resolve_target: None,
            ops: Operations {
                load: if part.is_some() {
                    LoadOp::Load
                } else {
                    LoadOp::Clear(Default::default())
                },
                store: StoreOp::Store,
            },
        })],
        depth_stencil_attachment: None,
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    });
    pass.set_pipeline(pipeline);
    if let Some([x, y, w, h]) = part {
        pass.set_scissor_rect(x, y, w, h);
    }
    for (index, group) in groups.iter().enumerate() {
        pass.set_bind_group(index as u32, *group, &[]);
    }
    pass.draw(0..3, 0..1);
}

/// The strong gust's work on the ripples' field (`kjk_game::sand_gust`).
#[derive(Resource, Default)]
struct Live {
    /// The field as the area's file has it, where the gust may change it, and
    /// the field it was copied from.
    kept: Option<(TextureId, Texture)>,
    /// The strip that is drawn next, and how many are left once nothing
    /// changes any more.
    strip: u32,
    left: u32,
    /// The same for the swells' maps.
    shade_strip: u32,
    shade_left: u32,
    /// The gust that the table of the swells' way is for.
    walked: Option<i32>,
}

/// The changing part of the field is redrawn in this many strips, one a
/// frame.
const STRIPS: u32 = 4;
/// The samples kept around the changing part, which the bent field reads.
const BESIDE: u32 = 64;

/// Redraws the ripples that a strong gust changes, and the maps that follow
/// from them. Between two gusts nothing is drawn.
#[allow(clippy::too_many_arguments)]
fn blow(
    pipelines: Option<ResMut<Pipelines>>,
    now: Option<Res<SandGustNow>>,
    drawn: Res<Drawn>,
    mut live: ResMut<Live>,
    cache: Res<PipelineCache>,
    images: Res<RenderAssets<GpuImage>>,
    buffers: Res<RenderAssets<GpuShaderBuffer>>,
    device: Res<RenderDevice>,
    queue: Res<RenderQueue>,
    mut ctx: RenderContext,
) {
    let (Some(mut pipelines), Some((gust, seconds))) = (pipelines, now.and_then(|now| now.0))
    else {
        *live = Live::default();
        return;
    };
    let (Some(field), Some(params), Some(tops), Some(slopes), Some(forms), Some(painted)) = (
        images.get(&SAND_RIPPLES),
        buffers.get(&GROUND_PARAMS),
        images.get(&SAND_MAPS[TOPS].0),
        images.get(&SAND_MAPS[SLOPES].0),
        images.get(&SAND_MAPS[FORMS].0),
        images.get(&SAND_MAPS[PAINTED].0),
    ) else {
        return;
    };
    // The maps of the whole field come first.
    if drawn.shape.is_none_or(|(of, ..)| of != field.texture.id()) {
        return;
    }
    let Some((draw, smaller)) = pipelines.draw else {
        return;
    };
    let ids = match pipelines.field {
        Some(ids) => ids,
        None => {
            let pipeline = |entry: &'static str, format| {
                cache.queue_render_pipeline(RenderPipelineDescriptor {
                    label: Some(format!("sand_maps_{entry}").into()),
                    layout: vec![
                        pipelines.kept.clone(),
                        pipelines.empty.clone(),
                        pipelines.empty.clone(),
                        pipelines.ground.clone(),
                    ],
                    vertex: pipelines.fullscreen.to_vertex_state(),
                    fragment: Some(FragmentState {
                        shader: crate::shaders::SAND_MAPS.handle(),
                        shader_defs: vec![
                            ShaderDefVal::from("GROUND_LAYERS"),
                            ShaderDefVal::from("SAND_RELIEF"),
                            ShaderDefVal::UInt("MATERIAL_BIND_GROUP".into(), GROUND_GROUP),
                        ],
                        entry_point: Some(entry.into()),
                        targets: vec![Some(ColorTargetState {
                            format,
                            blend: None,
                            write_mask: ColorWrites::ALL,
                        })],
                        ..default()
                    }),
                    ..default()
                })
            };
            let ids = [
                pipeline("draw_field", TextureFormat::R16Uint),
                pipeline("draw_forms_blown", SAND_MAPS[FORMS].1),
                pipeline("draw_painted_blown", SAND_MAPS[PAINTED].1),
            ];
            *pipelines.field.insert(ids)
        }
    };
    let ready = |id| cache.get_render_pipeline(id);
    let (
        Some(draw_field),
        Some(draw_forms),
        Some(draw_painted),
        Some(draw_tops),
        Some(draw_slopes),
        Some(smaller),
    ) = (
        ready(ids[0]),
        ready(ids[1]),
        ready(ids[2]),
        ready(draw[TOPS]),
        ready(draw[SLOPES]),
        ready(smaller),
    )
    else {
        return;
    };
    let side = field.texture.width();
    // A strip's rows are a multiple of 32, so that the first smaller copies of
    // the slopes have whole texels.
    let wide = ((LIVE_M * gust.per_m) as u32 / 128 * 128).min(side / 2 - BESIDE);
    let first = side / 2 - wide;
    let tile = 2 * wide;
    let encoder = ctx.command_encoder();
    if live.kept.as_ref().is_none_or(|(of, _)| *of != field.texture.id()) {
        let kept = device.create_texture(&TextureDescriptor {
            label: Some("sand_maps_kept_field"),
            size: Extent3d {
                width: tile + 2 * BESIDE,
                height: tile + 2 * BESIDE,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format: TextureFormat::R16Uint,
            usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
            view_formats: &[],
        });
        encoder.copy_texture_to_texture(
            TexelCopyTextureInfo {
                texture: &field.texture,
                mip_level: 0,
                origin: Origin3d {
                    x: first - BESIDE,
                    y: first - BESIDE,
                    z: 0,
                },
                aspect: TextureAspect::All,
            },
            kept.as_image_copy(),
            kept.size(),
        );
        *live = Live {
            kept: Some((field.texture.id(), kept)),
            shade_left: if gust.swell_shade_m > 0.0 { STRIPS } else { 0 },
            ..default()
        };
    }
    let ripples = if gust.changes(seconds) {
        live.left = STRIPS;
        true
    } else {
        let more = live.left > 0;
        live.left = live.left.saturating_sub(1);
        more
    };
    let shade = if gust.moves_shade(seconds) {
        live.shade_left = STRIPS;
        true
    } else {
        let more = live.shade_left > 0;
        live.shade_left = live.shade_left.saturating_sub(1);
        more
    };
    if !ripples && !shade {
        return;
    }
    let newest = gust.newest(seconds);
    if shade && live.walked != Some(newest) {
        let walk = Walk::now(&gust, newest);
        let texels: Vec<u8> = (walk.table.iter().flatten())
            .flat_map(|v| v.to_le_bytes())
            .collect();
        queue.write_texture(
            pipelines.walks.as_image_copy(),
            &texels,
            TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(8 * WALKS.width),
                rows_per_image: None,
            },
            WALKS,
        );
        live.walked = Some(newest);
    }
    let Some((_, kept)) = &live.kept else { return };
    let corner = (first - BESIDE) as f32;
    let numbers: Vec<u8> = [
        gust.rows(seconds)[0],
        gust.rows(seconds)[1],
        Vec4::new(corner, corner, gust.mean_height, side as f32),
        Vec4::new(
            gust.ripples,
            gust.swell_shade_m,
            gust.swept_at.x,
            gust.swept_at.y,
        ),
        Vec4::new(newest as f32, 0.0, 0.0, 0.0),
    ]
    .iter()
    .flat_map(|row| row.to_array())
    .flat_map(f32::to_le_bytes)
    .collect();
    queue.write_buffer(&pipelines.gust, 0, &numbers);
    let ground = |view: &TextureView| {
        device.create_bind_group(
            "sand_maps_ground",
            &cache.get_bind_group_layout(&pipelines.ground),
            &[
                BindGroupEntry {
                    binding: 54,
                    resource: params.buffer.as_entire_binding(),
                },
                BindGroupEntry {
                    binding: 77,
                    resource: BindingResource::TextureView(view),
                },
            ],
        )
    };
    let of_field = ground(&field.texture_view);
    // The pass that writes the field cannot read it too, and reads only the
    // kept part. Its layout still wants a field.
    let kept_view = kept.create_view(&TextureViewDescriptor::default());
    let of_kept = ground(&kept_view);
    let empty = device.create_bind_group(
        "sand_maps_empty",
        &cache.get_bind_group_layout(&pipelines.empty),
        &[],
    );
    let reads = device.create_bind_group(
        "sand_maps_kept",
        &cache.get_bind_group_layout(&pipelines.kept),
        &BindGroupEntries::sequential((
            &kept_view,
            pipelines.gust.as_entire_binding(),
            &pipelines.walks.create_view(&TextureViewDescriptor::default()),
        )),
    );
    if shade {
        let side = forms.texture.width();
        let rows = side / STRIPS;
        let strip = Some([0, live.shade_strip * rows, side, rows]);
        let groups = [&reads, &empty, &empty, &of_kept];
        fill_part(encoder, &level(forms, 0), draw_forms, &groups, strip);
        fill_part(encoder, &level(painted, 0), draw_painted, &groups, strip);
        live.shade_strip = (live.shade_strip + 1) % STRIPS;
    }
    if !ripples {
        return;
    }
    let rows = tile / STRIPS;
    let row = first + live.strip * rows;
    let strip = [first, row, tile, rows];
    let groups = [&empty, &empty, &empty, &of_field];
    fill_part(
        encoder,
        &level(field, 0),
        draw_field,
        &[&reads, &empty, &empty, &of_kept],
        Some(strip),
    );
    fill_part(encoder, &level(tops, 0), draw_tops, &groups, Some(strip));
    let mut part = strip.map(|v| v / 2);
    fill_part(encoder, &level(slopes, 0), draw_slopes, &groups, Some(part));
    for smaller_level in 1..slopes.texture.mip_level_count().min(6) {
        let from = device.create_bind_group(
            "sand_maps_larger",
            &cache.get_bind_group_layout(&pipelines.larger),
            &BindGroupEntries::single(&level(slopes, smaller_level - 1)),
        );
        part = part.map(|v| v / 2);
        fill_part(
            encoder,
            &level(slopes, smaller_level),
            smaller,
            &[&from],
            Some(part),
        );
    }
    live.strip = (live.strip + 1) % STRIPS;
}
