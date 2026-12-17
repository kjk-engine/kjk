//! The wave field's passes on the graphics card (`water_waves.wesl`), run
//! each frame before the cameras draw, in an area whose water files give it
//! a sea and under Enhanced lighting.

use std::num::NonZeroU64;
use std::sync::Arc;

use bevy::prelude::*;
use bevy::render::extract_resource::ExtractResource;
use bevy::render::render_asset::RenderAssets;
use bevy::render::render_resource::binding_types::{
    storage_buffer_read_only_sized, storage_buffer_sized, texture_2d_array,
    texture_storage_2d_array, uniform_buffer_sized,
};
use bevy::render::render_resource::{
    BindGroup, BindGroupEntries, BindGroupLayoutDescriptor, BindGroupLayoutEntries, Buffer,
    BufferDescriptor, BufferInitDescriptor, BufferUsages, CachedComputePipelineId,
    ComputePassDescriptor, ComputePipelineDescriptor, PipelineCache, ShaderStages,
    StorageTextureAccess, TextureAspect, TextureFormat, TextureSampleType, TextureView,
    TextureViewDescriptor, TextureViewDimension,
};
use bevy::render::renderer::{RenderContext, RenderDevice, RenderQueue};
use bevy::render::texture::GpuImage;

use kjk_game::water_field::{WATER_WAVES, WAVE_BANDS, WAVE_SIZE};

use crate::waves::Spectrum;

/// The frame's input to the wave passes, sent to the render world.
#[derive(Resource, ExtractResource, Clone, Default)]
#[extract_app(bevy::render::RenderApp)]
pub struct WavesFrame {
    /// The area's starting spectrum, while the passes run.
    pub spectrum: Option<Arc<Spectrum>>,
    /// Counts the spectra, so the render world uploads a new one once.
    pub generation: u32,
    /// The shader clock, in seconds, wrapped as `globals.time` is.
    pub clock: f32,
}

const FIELD_BYTES: u64 = (WAVE_BANDS as u64) * 3 * (WAVE_SIZE as u64) * (WAVE_SIZE as u64) * 8;
const SPECTRUM_BYTES: u64 = (WAVE_BANDS as u64) * (WAVE_SIZE as u64) * (WAVE_SIZE as u64) * 16;

#[derive(Resource)]
pub(crate) struct Pipelines {
    layout: BindGroupLayoutDescriptor,
    spectrum: CachedComputePipelineId,
    rows: CachedComputePipelineId,
    columns: CachedComputePipelineId,
    assemble: CachedComputePipelineId,
    reduce: CachedComputePipelineId,
}

/// The passes' buffers, made when the first spectrum arrives.
#[derive(Resource)]
pub(crate) struct Buffers {
    generation: u32,
    uniform: Buffer,
    start: Buffer,
    numbers: Buffer,
    fields: Buffer,
    /// One bind group per mip level the passes write, made again when the
    /// waves' texture is made again.
    groups: Vec<BindGroup>,
    texture_id: Option<bevy::render::render_resource::TextureId>,
}

pub(crate) fn init(mut commands: Commands, cache: Res<PipelineCache>) {
    let layout = BindGroupLayoutDescriptor::new(
        "water_waves",
        &BindGroupLayoutEntries::sequential(
            ShaderStages::COMPUTE,
            (
                uniform_buffer_sized(false, NonZeroU64::new(16)),
                storage_buffer_read_only_sized(false, NonZeroU64::new(SPECTRUM_BYTES)),
                storage_buffer_read_only_sized(false, NonZeroU64::new(SPECTRUM_BYTES)),
                storage_buffer_sized(false, NonZeroU64::new(FIELD_BYTES)),
                texture_storage_2d_array(
                    TextureFormat::Rgba16Float,
                    StorageTextureAccess::WriteOnly,
                ),
                texture_2d_array(TextureSampleType::Float { filterable: false }),
            ),
        ),
    );
    let shader = crate::SHADERS[0].handle();
    let pipeline = |entry: &'static str| {
        cache.queue_compute_pipeline(ComputePipelineDescriptor {
            label: Some(format!("water_waves_{entry}").into()),
            layout: vec![layout.clone()],
            shader: shader.clone(),
            entry_point: Some(entry.into()),
            ..default()
        })
    };
    commands.insert_resource(Pipelines {
        spectrum: pipeline("spectrum"),
        rows: pipeline("rows"),
        columns: pipeline("columns"),
        assemble: pipeline("assemble"),
        reduce: pipeline("reduce"),
        layout,
    });
}

fn level_view(image: &GpuImage, level: u32, dimension: TextureViewDimension) -> TextureView {
    image.texture.create_view(&TextureViewDescriptor {
        label: Some("water_waves_level"),
        format: Some(TextureFormat::Rgba16Float),
        dimension: Some(dimension),
        aspect: TextureAspect::All,
        base_mip_level: level,
        mip_level_count: Some(1),
        base_array_layer: 0,
        array_layer_count: Some(WAVE_BANDS as u32),
        usage: None,
    })
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn run(
    frame: Option<Res<WavesFrame>>,
    pipelines: Option<Res<Pipelines>>,
    buffers: Option<ResMut<Buffers>>,
    mut commands: Commands,
    cache: Res<PipelineCache>,
    images: Res<RenderAssets<GpuImage>>,
    device: Res<RenderDevice>,
    queue: Res<RenderQueue>,
    mut said: Local<u8>,
    mut ctx: RenderContext,
) {
    // Says once why the passes wait, and once that they run.
    let mut say = |stage: u8, why: &str| {
        if *said < stage {
            *said = stage;
            info!("water waves: {why}");
        }
    };
    let (Some(frame), Some(pipelines)) = (frame, pipelines) else {
        return;
    };
    let Some(spectrum) = frame.spectrum.as_ref() else {
        return;
    };
    let Some(image) = images.get(&WATER_WAVES) else {
        say(1, "the waves' image is not on the graphics card yet");
        return;
    };
    let levels = image.texture.mip_level_count();
    if image.texture.width() != WAVE_SIZE || levels < 2 {
        say(
            2,
            "the waves' image is the empty one, so the water crate's did not take its place",
        );
        return;
    }
    let ids = [
        pipelines.spectrum,
        pipelines.rows,
        pipelines.columns,
        pipelines.assemble,
        pipelines.reduce,
    ];
    let Some(compiled) = ids
        .iter()
        .map(|id| cache.get_compute_pipeline(*id))
        .collect::<Option<Vec<_>>>()
    else {
        say(3, "the passes' pipelines are not compiled yet");
        return;
    };
    say(4, "the passes run");
    let mut fresh = None;
    let buffers = match buffers {
        Some(buffers) => buffers.into_inner(),
        None => {
            let make = |label, contents: &[u8]| {
                device.create_buffer_with_data(&BufferInitDescriptor {
                    label: Some(label),
                    contents,
                    usage: BufferUsages::STORAGE | BufferUsages::COPY_DST,
                })
            };
            fresh = Some(Buffers {
                generation: frame.generation,
                uniform: device.create_buffer(&BufferDescriptor {
                    label: Some("water_waves_clock"),
                    size: 16,
                    usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                }),
                start: make("water_waves_start", &bytes(&spectrum.start)),
                numbers: make("water_waves_numbers", &bytes(&spectrum.numbers)),
                fields: device.create_buffer(&BufferDescriptor {
                    label: Some("water_waves_fields"),
                    size: FIELD_BYTES,
                    usage: BufferUsages::STORAGE,
                    mapped_at_creation: false,
                }),
                groups: Vec::new(),
                texture_id: None,
            });
            fresh.as_mut().expect("just made")
        }
    };
    if buffers.generation != frame.generation {
        queue.write_buffer(&buffers.start, 0, &bytes(&spectrum.start));
        queue.write_buffer(&buffers.numbers, 0, &bytes(&spectrum.numbers));
        buffers.generation = frame.generation;
    }
    let mut clock = [0.0f32; 4];
    clock[0] = frame.clock;
    clock[1] = spectrum.chop;
    queue.write_buffer(&buffers.uniform, 0, &bytes(&[clock]));
    if buffers.texture_id != Some(image.texture.id()) {
        let layout = cache.get_bind_group_layout(&pipelines.layout);
        buffers.groups = (0..levels)
            .map(|level| {
                // The level written, and the level above it, read: two
                // views of one texture that share no level.
                let above = if level == 0 { 1 } else { level - 1 };
                device.create_bind_group(
                    "water_waves",
                    &layout,
                    &BindGroupEntries::sequential((
                        buffers.uniform.as_entire_binding(),
                        buffers.start.as_entire_binding(),
                        buffers.numbers.as_entire_binding(),
                        buffers.fields.as_entire_binding(),
                        &level_view(image, level, TextureViewDimension::D2Array),
                        &level_view(image, above, TextureViewDimension::D2Array),
                    )),
                )
            })
            .collect();
        buffers.texture_id = Some(image.texture.id());
    }
    let n = WAVE_SIZE;
    let tiles = n.div_ceil(16);
    let bands = WAVE_BANDS as u32;
    let encoder = ctx.command_encoder();
    let mut pass = encoder.begin_compute_pass(&ComputePassDescriptor {
        label: Some("water_waves"),
        timestamp_writes: None,
    });
    pass.set_bind_group(0, &buffers.groups[0], &[]);
    pass.set_pipeline(compiled[0]);
    pass.dispatch_workgroups(tiles, tiles, bands);
    pass.set_pipeline(compiled[1]);
    pass.dispatch_workgroups(n, bands * 3, 1);
    pass.set_pipeline(compiled[2]);
    pass.dispatch_workgroups(n, bands * 3, 1);
    pass.set_pipeline(compiled[3]);
    pass.dispatch_workgroups(tiles, tiles, bands);
    pass.set_pipeline(compiled[4]);
    for level in 1..levels {
        let size = (n >> level).max(1);
        pass.set_bind_group(0, &buffers.groups[level as usize], &[]);
        pass.dispatch_workgroups(size.div_ceil(16), size.div_ceil(16), bands);
    }
    drop(pass);
    if let Some(fresh) = fresh {
        commands.insert_resource(fresh);
    }
}

fn bytes(data: &[[f32; 4]]) -> Vec<u8> {
    data.iter()
        .flatten()
        .flat_map(|f| f.to_le_bytes())
        .collect()
}
