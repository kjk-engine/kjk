//! The ground canvas's update pass (`ground_canvas.wesl`): it draws the
//! floor's relief into the canvas's levels on the graphics card, in the
//! frame the floor reads them and before any camera draws
//! (`kjk_game::ground::GroundCanvasFrame`). Only the tiles that came into a
//! level since the last frame are drawn. Every tile is drawn again after a
//! load, a change of the ground's pictures or params, or a jump of the
//! camera past a level's reach. It also writes where the levels lie into
//! `GROUND_CANVAS_PARAMS`, in place, so the floor reads the same places it
//! was drawn at.
//!
//! The design is in docs/research/2026-12-17-ground-canvas.md.

use std::num::NonZeroU64;

use bevy::prelude::*;
use bevy::render::render_asset::RenderAssets;
use bevy::render::render_resource::binding_types::{
    storage_buffer_read_only_sized, texture_storage_2d_array,
};
use bevy::render::render_resource::{
    BindGroupEntry, BindGroupLayoutDescriptor, BindGroupLayoutEntries, BindingResource, Buffer,
    BufferDescriptor, BufferId, BufferUsages, CachedComputePipelineId, ComputePassDescriptor,
    ComputePipelineDescriptor, PipelineCache, ShaderStages, StorageTextureAccess, TextureAspect,
    TextureFormat, TextureId, TextureViewDescriptor, TextureViewDimension,
};
use bevy::render::renderer::{
    RenderContext, RenderDevice, RenderGraph, RenderGraphSystems, RenderQueue,
};
use bevy::render::storage::GpuShaderBuffer;
use bevy::render::texture::GpuImage;
use bevy::render::{RenderApp, RenderStartup};
use bevy::shader::ShaderDefVal;

use kjk_game::ground::{
    CANVAS_TILE, GROUND_CANVAS, GROUND_CANVAS_PARAMS, GROUND_COVER, GROUND_COVER_DATA, GROUND_MASK,
    GROUND_PARAMS, GROUND_SURFACES, GROUND_SURFACES_PBR, GroundCanvasFrame,
};
use kjk_game::ground_stamps::{GROUND_STAMP_DATA, GROUND_STAMP_PICTURES, GROUND_STAMPS};

/// The material group the ground's own bindings (52 to 59) sit in, in the
/// floor's material and in this pass alike.
const GROUND_GROUP: u32 = 3;
/// The bytes of the tile list's header (`CanvasTiles::info`) and of a tile.
const HEADER_BYTES: u64 = 16;
const TILE_BYTES: u64 = 16;
/// The most workgroups a dispatch may have along its third axis. A full
/// redraw of six levels of 2048 texels is 24,576 tiles.
const MOST_TILES: usize = 65_535;

pub struct GroundCanvasPlugin;

impl Plugin for GroundCanvasPlugin {
    fn build(&self, app: &mut App) {
        crate::shaders::GROUND_CANVAS.load(app);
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

#[derive(Resource)]
struct Pipeline {
    own: BindGroupLayoutDescriptor,
    empty: BindGroupLayoutDescriptor,
    ground: BindGroupLayoutDescriptor,
    /// Asked for once an area draws a canvas, so that an area without a
    /// ground compiles nothing for it.
    draw: Option<CachedComputePipelineId>,
}

impl Pipeline {
    fn queue(&self, cache: &PipelineCache) -> CachedComputePipelineId {
        cache.queue_compute_pipeline(ComputePipelineDescriptor {
            label: Some("ground_canvas".into()),
            layout: vec![
                self.own.clone(),
                self.empty.clone(),
                self.empty.clone(),
                self.ground.clone(),
            ],
            shader: crate::shaders::GROUND_CANVAS.handle(),
            shader_defs: vec![
                ShaderDefVal::from("GROUND_LAYERS"),
                // One pipeline serves the ground of every area.
                ShaderDefVal::from("SAND_WIND"),
                ShaderDefVal::UInt("MATERIAL_BIND_GROUP".into(), GROUND_GROUP),
            ],
            entry_point: Some("draw".into()),
            ..default()
        })
    }
}

/// What the canvas holds now: each level's corner, in that level's world
/// texels, and what it was drawn from. `None` until it is first drawn, and
/// again once it is turned off.
#[derive(Resource, Default)]
struct Drawn {
    corners: Option<Vec<IVec2>>,
    from: Vec<TextureId>,
    from_params: Option<(BufferId, BufferId)>,
    generation: u32,
    /// The tile list, grown as needed.
    tiles: Option<Buffer>,
    /// Whether the floor's params name levels, so turning the canvas off
    /// writes them once.
    named: bool,
}

fn init(mut commands: Commands) {
    let own = BindGroupLayoutDescriptor::new(
        "ground_canvas",
        &BindGroupLayoutEntries::sequential(
            ShaderStages::COMPUTE,
            (
                storage_buffer_read_only_sized(false, NonZeroU64::new(HEADER_BYTES + TILE_BYTES)),
                texture_storage_2d_array(
                    TextureFormat::Rgba8Unorm,
                    StorageTextureAccess::WriteOnly,
                ),
            ),
        ),
    );
    let empty = BindGroupLayoutDescriptor::new("ground_canvas_empty", &[]);
    // The ground's pictures and params, as the floor's material binds them,
    // read here by the compute stage.
    let entries: Vec<_> = crate::material::ground_entries()
        .into_iter()
        .filter(|e| matches!(e.binding, 52..=59 | 74..=76 | 84))
        .map(|mut e| {
            e.visibility = ShaderStages::COMPUTE;
            e
        })
        .collect();
    let ground = BindGroupLayoutDescriptor::new("ground_canvas_ground", &entries);
    commands.insert_resource(Pipeline {
        own,
        empty,
        ground,
        draw: None,
    });
}

/// The tiles of level `level` with corner `corner` that a level with corner
/// `before` did not hold, each as its world texel corner; all of them
/// without `before`.
fn new_tiles(side: u32, level: u32, corner: IVec2, before: Option<IVec2>, out: &mut Vec<[i32; 4]>) {
    let tiles = (side / CANVAS_TILE) as i32;
    let step = CANVAS_TILE as i32;
    let side = side as i32;
    for ty in 0..tiles {
        for tx in 0..tiles {
            let at = corner + IVec2::new(tx, ty) * step;
            let held = before.is_some_and(|b| {
                at.x >= b.x && at.y >= b.y && at.x + step <= b.x + side && at.y + step <= b.y + side
            });
            if !held {
                out.push([level as i32, at.x, at.y, 0]);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw(
    frame: Option<Res<GroundCanvasFrame>>,
    pipeline: Option<ResMut<Pipeline>>,
    mut drawn: ResMut<Drawn>,
    cache: Res<PipelineCache>,
    images: Res<RenderAssets<GpuImage>>,
    buffers: Res<RenderAssets<GpuShaderBuffer>>,
    device: Res<RenderDevice>,
    queue: Res<RenderQueue>,
    mut ctx: RenderContext,
) {
    let Some(params) = buffers.get(&GROUND_CANVAS_PARAMS) else {
        return;
    };
    // With no canvas the floor reads the surfaces themselves.
    let off = |drawn: &mut Drawn| {
        if drawn.named {
            let none = GroundCanvasFrame::default().params(&[]);
            queue.write_buffer(&params.buffer, 0, &kjk_game::shader_data::encoded(&none));
            drawn.named = false;
        }
        drawn.corners = None;
    };
    let (Some(frame), Some(mut pipeline)) = (frame, pipeline) else {
        return off(&mut drawn);
    };
    if let Some(stamps) = buffers.get(&GROUND_STAMPS) {
        crate::footprints::write(&frame.prints, &queue, &stamps.buffer);
    }
    if !frame.on {
        return off(&mut drawn);
    }
    let draw = match pipeline.draw {
        Some(draw) => draw,
        None => {
            let draw = pipeline.queue(&cache);
            *pipeline.draw.insert(draw)
        }
    };
    let Some(compiled) = cache.get_compute_pipeline(draw) else {
        return off(&mut drawn);
    };
    let pictures = [
        GROUND_MASK,
        GROUND_SURFACES,
        GROUND_SURFACES_PBR,
        GROUND_COVER,
        GROUND_COVER_DATA,
        GROUND_STAMP_PICTURES,
        GROUND_STAMP_DATA,
        kjk_game::line_map::GROUND_LINES,
    ];
    let (Some(canvas), Some(ground_params), Some(stamps), Some(pictures)) = (
        images.get(&GROUND_CANVAS),
        buffers.get(&GROUND_PARAMS),
        buffers.get(&GROUND_STAMPS),
        pictures
            .iter()
            .map(|h| images.get(h))
            .collect::<Option<Vec<&GpuImage>>>(),
    ) else {
        return off(&mut drawn);
    };
    let levels = frame.levels;
    if canvas.texture.width() != frame.side || canvas.texture.depth_or_array_layers() != levels {
        // The image of the new size is not on the graphics card yet.
        return off(&mut drawn);
    }
    let from: Vec<TextureId> = std::iter::once(canvas.texture.id())
        .chain(pictures.iter().map(|p| p.texture.id()))
        .collect();
    let from_params = Some((ground_params.buffer.id(), stamps.buffer.id()));
    let again = drawn.corners.is_none()
        || frame.prints.clear
        || drawn.from != from
        || drawn.from_params != from_params
        || drawn.generation != frame.generation;
    let corners: Vec<IVec2> = (0..levels).map(|level| frame.corner(level)).collect();
    let mut tiles = Vec::new();
    for (level, corner) in corners.iter().enumerate() {
        let before = if again {
            None
        } else {
            drawn.corners.as_ref().and_then(|c| c.get(level).copied())
        };
        if before != Some(*corner) {
            new_tiles(frame.side, level as u32, *corner, before, &mut tiles);
        }
    }
    if !again && !frame.prints.dirty.is_empty() {
        crate::footprints::tiles(&frame, &mut tiles);
    }
    if !tiles.is_empty() {
        let bytes = HEADER_BYTES + TILE_BYTES * tiles.len() as u64;
        if drawn.tiles.as_ref().is_none_or(|b| b.size() < bytes) {
            drawn.tiles = Some(device.create_buffer(&BufferDescriptor {
                label: Some("ground_canvas_tiles"),
                size: bytes.next_power_of_two(),
                usage: BufferUsages::STORAGE | BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }));
        }
        let list = drawn.tiles.as_ref().expect("just made");
        let out = canvas.texture.create_view(&TextureViewDescriptor {
            label: Some("ground_canvas_out"),
            format: Some(TextureFormat::Rgba8Unorm),
            dimension: Some(TextureViewDimension::D2Array),
            aspect: TextureAspect::All,
            base_mip_level: 0,
            mip_level_count: Some(1),
            base_array_layer: 0,
            array_layer_count: Some(levels),
            usage: None,
        });
        let empty = device.create_bind_group(
            "ground_canvas_empty",
            &cache.get_bind_group_layout(&pipeline.empty),
            &[],
        );
        let [
            mask,
            surfaces,
            surfaces_pbr,
            cover,
            cover_data,
            stamp_pictures,
            stamp_data,
            lines,
        ] = pictures[..]
        else {
            unreachable!("eight pictures");
        };
        let ground = device.create_bind_group(
            "ground_canvas_ground",
            &cache.get_bind_group_layout(&pipeline.ground),
            &[
                BindGroupEntry {
                    binding: 52,
                    resource: BindingResource::TextureView(&mask.texture_view),
                },
                BindGroupEntry {
                    binding: 53,
                    resource: BindingResource::Sampler(&mask.sampler),
                },
                BindGroupEntry {
                    binding: 54,
                    resource: ground_params.buffer.as_entire_binding(),
                },
                BindGroupEntry {
                    binding: 55,
                    resource: BindingResource::TextureView(&surfaces.texture_view),
                },
                BindGroupEntry {
                    binding: 56,
                    resource: BindingResource::Sampler(&surfaces.sampler),
                },
                BindGroupEntry {
                    binding: 57,
                    resource: BindingResource::TextureView(&surfaces_pbr.texture_view),
                },
                BindGroupEntry {
                    binding: 58,
                    resource: BindingResource::TextureView(&cover.texture_view),
                },
                BindGroupEntry {
                    binding: 59,
                    resource: BindingResource::TextureView(&cover_data.texture_view),
                },
                BindGroupEntry {
                    binding: 74,
                    resource: stamps.buffer.as_entire_binding(),
                },
                BindGroupEntry {
                    binding: 75,
                    resource: BindingResource::TextureView(&stamp_pictures.texture_view),
                },
                BindGroupEntry {
                    binding: 76,
                    resource: BindingResource::TextureView(&stamp_data.texture_view),
                },
                BindGroupEntry {
                    binding: 84,
                    resource: BindingResource::TextureView(&lines.texture_view),
                },
            ],
        );
        tiles.truncate(MOST_TILES);
        let header = [
            frame.side as f32,
            kjk_game::ground::CANVAS_TEXEL_M,
            tiles.len() as f32,
            0.0,
        ];
        let mut data: Vec<u8> = header.iter().flat_map(|v| v.to_le_bytes()).collect();
        data.extend(tiles.iter().flatten().flat_map(|v| v.to_le_bytes()));
        queue.write_buffer(list, 0, &data);
        let own = device.create_bind_group(
            "ground_canvas",
            &cache.get_bind_group_layout(&pipeline.own),
            &[
                BindGroupEntry {
                    binding: 0,
                    resource: list.as_entire_binding(),
                },
                BindGroupEntry {
                    binding: 1,
                    resource: BindingResource::TextureView(&out),
                },
            ],
        );
        let encoder = ctx.command_encoder();
        let mut pass = encoder.begin_compute_pass(&ComputePassDescriptor {
            label: Some("ground_canvas"),
            timestamp_writes: None,
        });
        pass.set_pipeline(compiled);
        pass.set_bind_group(0, &own, &[]);
        pass.set_bind_group(1, &empty, &[]);
        pass.set_bind_group(2, &empty, &[]);
        pass.set_bind_group(GROUND_GROUP, &ground, &[]);
        let groups = CANVAS_TILE / 8;
        pass.dispatch_workgroups(groups, groups, tiles.len() as u32);
    }
    if again || drawn.corners.as_deref() != Some(&corners[..]) {
        let named = frame.params(&corners);
        queue.write_buffer(&params.buffer, 0, &kjk_game::shader_data::encoded(&named));
        drawn.named = true;
    }
    drawn.corners = Some(corners);
    drawn.from = from;
    drawn.from_params = from_params;
    drawn.generation = frame.generation;
}
