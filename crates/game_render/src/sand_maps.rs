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
    ColorTargetState, ColorWrites, CommandEncoder, FilterMode, FragmentState, LoadOp, Operations,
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

/// The two suns' ways in world space, w 1 where there is one.
#[derive(Resource, ExtractResource, Clone, Default, PartialEq)]
#[extract_app(bevy::render::RenderApp)]
struct SandSuns([Vec4; 2]);

pub struct SandMapsPlugin;

impl Plugin for SandMapsPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<SandSuns>()
            .add_plugins(ExtractResourcePlugin::<SandSuns>::default())
            .add_systems(PostUpdate, find_suns.run_if(has_primary_scene))
            .add_systems(Last, need_depth.in_set(DeclarePrepassNeeds));
        crate::shaders::SAND_MAPS.load(app);
        let Some(render_app) = app.get_sub_app_mut(RenderApp) else {
            return;
        };
        render_app
            .init_resource::<Drawn>()
            .add_systems(RenderStartup, init)
            .add_systems(
                RenderGraph,
                draw.in_set(RenderGraphSystems::Render)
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
        let _ = images.insert(&SAND_SUNS, kjk_game::sand_relief::map(&SAND_SUNS, side));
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
    draw: Option<([CachedRenderPipelineId; 6], CachedRenderPipelineId)>,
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
    commands.insert_resource(Pipelines {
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

impl Pipelines {
    fn queue(
        &self,
        cache: &PipelineCache,
    ) -> ([CachedRenderPipelineId; 6], CachedRenderPipelineId) {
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
    let shapes = [TOPS, FORMS, SLOPES, RISES, CELLS]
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
    let mut pass = encoder.begin_render_pass(&RenderPassDescriptor {
        label: Some("sand_maps"),
        color_attachments: &[Some(RenderPassColorAttachment {
            view: target,
            depth_slice: None,
            resolve_target: None,
            ops: Operations {
                load: LoadOp::Clear(Default::default()),
                store: StoreOp::Store,
            },
        })],
        depth_stencil_attachment: None,
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    });
    pass.set_pipeline(pipeline);
    for (index, group) in groups.iter().enumerate() {
        pass.set_bind_group(index as u32, *group, &[]);
    }
    pass.draw(0..3, 0..1);
}
