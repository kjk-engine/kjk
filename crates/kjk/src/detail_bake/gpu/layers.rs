//! The bounces of many lights at once (`layers.wgsl` and `gather_layers` in
//! `gpu.wgsl`). A texel's bounce rays meet the same surfaces whatever the
//! suns do, so one trace serves every layer. A layer is the light of the
//! suns of one moment, or one part of the sky. Each layer comes out as a
//! bake of its light alone gives it.

use bevy::math::Vec3;

use super::super::{FILL_RINGS, Point, Stored, parallel};
use super::field_passes::{Cells, NONE, texel_info};
use super::{Gpu, Passes, Places, float_bytes, word_bytes};

/// The most layers one trace carries (`LAYERS_MOST` in both shaders).
const LAYERS_MOST: usize = 16;
/// The most bytes of the graphics card that the layers of one trace take. A
/// day with more layers is traced in several rounds. wgpu does not tell how
/// much memory a card has. A card that refuses this much gets fewer layers
/// (`LayerPasses::new`).
const LAYERS_BYTES: usize = 6 << 30;
/// The room each pass's `Ops` takes in their buffer.
const OPS_STRIDE: usize = 256;

/// The empty slots of each lightmap's field that a fill gives a value, in
/// the order it reaches them. Which slots they are depends on the counted
/// texels alone, so every fill of a scene uses one list.
pub(in super::super) struct Rings {
    /// For each lightmap, each ring's texels: the first ring holds those
    /// beside a counted texel.
    pub maps: Vec<Vec<Vec<u32>>>,
}

impl Rings {
    pub(super) fn new(maps: &[Stored], points: &[Point], counts: &[bool]) -> Rings {
        let mut counted: Vec<Vec<u32>> = vec![Vec::new(); maps.len()];
        for (point, _) in points.iter().zip(counts).filter(|(_, counts)| **counts) {
            counted[point.map].push(point.texel as u32);
        }
        Rings {
            maps: parallel(maps.len(), |number| {
                let (w, h) = (maps[number].width * maps[number].scale, maps[number].height * maps[number].scale);
                let mut reached = vec![false; w * h];
                counted[number].iter().for_each(|&texel| reached[texel as usize] = true);
                let mut last = counted[number].clone();
                let mut rings = Vec::new();
                for _ in 0..FILL_RINGS {
                    let mut ring = Vec::new();
                    for &texel in &last {
                        around(texel as usize, (w, h), |beside| {
                            if !std::mem::replace(&mut reached[beside], true) {
                                ring.push(beside as u32);
                            }
                        });
                    }
                    if ring.is_empty() {
                        break;
                    }
                    ring.sort_unstable();
                    last.clone_from(&ring);
                    rings.push(ring);
                }
                rings
            }),
        }
    }

    /// Gives the empty texels of lightmap `map` in the first `rounds` rings
    /// the mean of their neighbours in the rings before, as
    /// `lightmap::dilate_invalid` and `fill` do.
    pub(in super::super) fn fill<const N: usize>(&self, map: usize, w: usize, values: &mut [[f32; N]], known: &mut [bool], rounds: usize) {
        let h = values.len() / w.max(1);
        let mut means = Vec::new();
        for ring in self.maps[map].iter().take(rounds) {
            means.clear();
            means.extend(ring.iter().map(|&texel| {
                let (mut sum, mut count) = ([0.0f32; N], 0.0f32);
                around(texel as usize, (w, h), |beside| {
                    if known[beside] {
                        sum.iter_mut().zip(values[beside]).for_each(|(sum, value)| *sum += value);
                        count += 1.0;
                    }
                });
                sum.map(|sum| sum / count)
            }));
            for (&texel, mean) in ring.iter().zip(&means) {
                values[texel as usize] = *mean;
                known[texel as usize] = true;
            }
        }
    }
}

/// Calls `each` with every texel beside `texel` on a lightmap of `w` by `h`
/// texels, row by row.
fn around(texel: usize, (w, h): (usize, usize), mut each: impl FnMut(usize)) {
    let (x, y) = (texel % w, texel / w);
    for ny in y.saturating_sub(1)..=(y + 1).min(h - 1) {
        for nx in x.saturating_sub(1)..=(x + 1).min(w - 1) {
            if (nx, ny) != (x, y) {
                each(ny * w + nx);
            }
        }
    }
}

/// What the passes are set up from, which all rounds of a day share.
pub(super) struct Scene<'a> {
    pub maps: &'a [Stored],
    pub points: &'a [Point],
    pub counts: &'a [bool],
    pub near: &'a Places,
    pub rings: &'a Rings,
    pub map_words: &'a [u32],
    /// The most places one bounce pass works on: the texels, or the probes'
    /// and the vertices' places.
    pub places: usize,
    pub field_size: usize,
    /// Whether each texel lies on a skylight, whose light is what falls on
    /// it and no sun's direct light.
    pub on_pane: &'a [bool],
    pub gain: f32,
}

/// How many layers fit in one trace on this card.
pub(super) fn layers_at_once(gpu: &Gpu, scene: &Scene) -> usize {
    let place = 12 * scene.places;
    let field = 12 * scene.field_size;
    let each = field + 2 * place + 28 * scene.points.len();
    let bound = gpu.binding_most() / field.max(place).max(1);
    (LAYERS_BYTES / each.max(1)).min(bound).clamp(1, LAYERS_MOST)
}

/// The compute pipelines of the passes, which are made once for a card.
pub(super) struct Pipelines {
    layout: wgpu::BindGroupLayout,
    gather_layout: wgpu::BindGroupLayout,
    add_sun: wgpu::ComputePipeline,
    scatter: wgpu::ComputePipeline,
    fill: wgpu::ComputePipeline,
    smooth_light: wgpu::ComputePipeline,
    smooth_ways: wgpu::ComputePipeline,
    gather: wgpu::ComputePipeline,
}

impl Pipelines {
    pub(super) fn new(passes: &Passes) -> Pipelines {
        let device = &passes.gpu.device;
        // Binding 0 is the passes' `Ops` where there is one, and `written`
        // are the buffers that a pass writes.
        let layout = |label: &str, ops: bool, buffers: u32, written: &[u32]| {
            let entries: Vec<wgpu::BindGroupLayoutEntry> = (0..buffers)
                .map(|binding| wgpu::BindGroupLayoutEntry {
                    binding,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: match ops && binding == 0 {
                            true => wgpu::BufferBindingType::Uniform,
                            false => wgpu::BufferBindingType::Storage { read_only: !written.contains(&binding) },
                        },
                        has_dynamic_offset: ops && binding == 0,
                        min_binding_size: None,
                    },
                    count: None,
                })
                .collect();
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some(label), entries: &entries })
        };
        let pipelines = |label: &str, source: &str, layouts: &[Option<&wgpu::BindGroupLayout>]| {
            let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some(label),
                source: wgpu::ShaderSource::Wgsl(source.into()),
            });
            let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some(label),
                bind_group_layouts: layouts,
                immediate_size: 0,
            });
            let device = device.clone();
            move |entry: &str| {
                device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                    label: Some(entry),
                    layout: Some(&layout),
                    module: &module,
                    entry_point: Some(entry),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    cache: None,
                })
            }
        };
        let own = layout("detail_bake_layers", true, 16, &[3, 4, 5, 11]);
        let gather_layout = layout("detail_bake_layer_gather", false, 5, &[3, 4]);
        let of_layers = pipelines("detail_bake_layers", include_str!("layers.wgsl"), &[Some(&own)]);
        let of_bounce = pipelines(
            "detail_bake_layer_gather",
            include_str!("../gpu.wgsl"),
            &[Some(&passes.layout), Some(&gather_layout)],
        );
        Pipelines {
            add_sun: of_layers("add_sun"),
            scatter: of_layers("scatter"),
            fill: of_layers("fill"),
            smooth_light: of_layers("smooth_light"),
            smooth_ways: of_layers("smooth_ways"),
            gather: of_bounce("gather_layers"),
            layout: own,
            gather_layout,
        }
    }
}

/// The buffers of `layers` layers of one trace.
pub(super) struct LayerPasses<'g> {
    gpu: &'g Gpu,
    pipelines: &'g Pipelines,
    group: wgpu::BindGroup,
    gather_group: wgpu::BindGroup,
    ops: wgpu::Buffer,
    /// `Ops` without what a sun or a ring sets.
    words: [u32; 8],
    base: wgpu::Buffer,
    acc: wgpu::Buffer,
    sunlit: wgpu::Buffer,
    light: wgpu::Buffer,
    ways: wgpu::Buffer,
    skylight: wgpu::Buffer,
    /// Each ring: where its slots start among the listed ones, and how many
    /// they are.
    ring_slots: Vec<(u32, u32)>,
    count: usize,
    layers: usize,
}

impl<'g> LayerPasses<'g> {
    /// Sets up the passes, or gives nothing where the card has no room for
    /// so many layers. `places` and `maps` are the bounce pass's buffers,
    /// and its results hold what the sun pass gives.
    pub(super) fn new(
        passes: &'g Passes<'g>,
        pipelines: &'g Pipelines,
        scene: &Scene,
        (places, maps): (&wgpu::Buffer, &wgpu::Buffer),
        layers: usize,
    ) -> Option<Self> {
        let gpu = passes.gpu;
        let room = gpu.device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        let count = scene.points.len();
        let info: Vec<[f32; 4]> = (texel_info(scene.maps, scene.points, scene.counts, scene.map_words).into_iter())
            .zip(scene.on_pane)
            .map(|([near, reach, _, slot], &on_pane)| [near, reach, if on_pane { 0.0 } else { 1.0 }, slot])
            .collect();
        let cells = Cells::new(scene.points, scene.near);
        // The slots of all lightmaps by their ring, and each slot's ring.
        let mut ring_of = vec![NONE; scene.field_size];
        for (point, _) in scene.points.iter().zip(scene.counts).filter(|(_, counts)| **counts) {
            ring_of[scene.map_words[4 * point.map] as usize + point.texel] = 0;
        }
        let (mut slots, mut ring_slots) = (Vec::new(), Vec::new());
        for ring in 0..FILL_RINGS {
            let start = slots.len();
            for (map, rings) in scene.rings.maps.iter().enumerate() {
                for &texel in rings.get(ring).into_iter().flatten() {
                    let slot = scene.map_words[4 * map] + texel;
                    ring_of[slot as usize] = ring as u32 + 1;
                    slots.push(slot);
                }
            }
            if slots.len() > start {
                ring_slots.push((start as u32, (slots.len() - start) as u32));
            }
        }
        let storage = |label: &str, words: usize| {
            gpu.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: (4 * words.max(4)) as u64,
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::COPY_SRC,
                mapped_at_creation: false,
            })
        };
        let base = storage("detail_bake_layer_base", 3 * count * layers);
        let acc = storage("detail_bake_layer_acc", 3 * count * layers);
        let sunlit = storage("detail_bake_layer_sunlit", count * layers);
        let field = storage("detail_bake_layer_field", 3 * scene.field_size * layers);
        let light = storage("detail_bake_layer_light", 3 * scene.places * layers);
        let ways = storage("detail_bake_layer_ways", 3 * scene.places * layers);
        let skylight = storage("detail_bake_layer_skylight", 4 * layers);
        let info = gpu.storage("detail_bake_layer_info", &float_bytes(&info));
        let rings = gpu.storage("detail_bake_layer_rings", &word_bytes(&ring_of));
        let slots = gpu.storage("detail_bake_layer_slots", &word_bytes(&slots));
        let keys: Vec<u8> = cells.keys.iter().flatten().flat_map(|v| v.to_le_bytes()).collect();
        let keys = gpu.storage("detail_bake_cell_keys", &keys);
        let starts = gpu.storage("detail_bake_cell_starts", &word_bytes(&cells.starts));
        let items = gpu.storage("detail_bake_cell_items", &word_bytes(&cells.items));
        if bevy::tasks::block_on(room.pop()).is_some() {
            return None;
        }
        let ops = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("detail_bake_layer_ops"),
            size: (OPS_STRIDE * (1 + FILL_RINGS)) as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let words = [
            count as u32,
            layers as u32,
            (scene.map_words.len() / 4) as u32,
            cells.mask,
            scene.gain.to_bits(),
            0,
            0,
            0,
        ];

        let group = |label: &str, layout: &wgpu::BindGroupLayout, buffers: &[&wgpu::Buffer]| {
            let entries: Vec<wgpu::BindGroupEntry> = (buffers.iter().enumerate())
                .map(|(binding, buffer)| wgpu::BindGroupEntry {
                    binding: binding as u32,
                    resource: match buffer.usage().contains(wgpu::BufferUsages::UNIFORM) {
                        true => wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                            buffer,
                            offset: 0,
                            size: wgpu::BufferSize::new(64),
                        }),
                        false => buffer.as_entire_binding(),
                    },
                })
                .collect();
            gpu.device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some(label), layout, entries: &entries })
        };
        let gather_group =
            group("detail_bake_layer_gather", &pipelines.gather_layout, &[&field, &rings, &skylight, &light, &ways]);
        let group = group(
            "detail_bake_layers",
            &pipelines.layout,
            &[
                &ops, places, &info, &base, &acc, &field, &rings, &slots, maps, &light, &ways, &sunlit,
                &passes.results, &keys, &starts, &items,
            ],
        );
        Some(LayerPasses {
            gpu,
            pipelines,
            group,
            gather_group,
            ops,
            words,
            base,
            acc,
            sunlit,
            light,
            ways,
            skylight,
            ring_slots,
            count,
            layers,
        })
    }

    /// The light layer `layer` starts from, before `add_sun` adds to it.
    pub(super) fn start_from(&self, layer: usize, light: &[Vec3]) {
        self.gpu.queue.write_buffer(&self.base, (12 * layer * self.count) as u64, &vec_bytes(light));
    }

    /// What falls on a skylight from above in each layer.
    pub(super) fn skylights(&self, levels: &[Vec3]) {
        let values: Vec<[f32; 4]> = levels.iter().map(|v| [v.x, v.y, v.z, 0.0]).collect();
        self.gpu.queue.write_buffer(&self.skylight, 0, &float_bytes(&values));
    }

    /// Adds to layer `layer` the direct light of the sun that the sun pass
    /// just cast its rays at. `share` is what the sun counts for in the
    /// layer's sunlit share.
    pub(super) fn add_sun(&self, layer: usize, (toward, colour): (Vec3, Vec3), share: f32) -> Result<(), String> {
        self.write_ops(0, &self.words, [toward.x, toward.y, toward.z, share], [colour.x, colour.y, colour.z, layer as f32]);
        let mut encoder = self.encoder();
        self.dispatch(&mut encoder, &self.pipelines.add_sun, 0, self.count);
        self.finish(encoder, "adding a sun to its layer")
    }

    fn write_ops(&self, at: usize, words: &[u32; 8], sun: [f32; 4], colour: [f32; 4]) {
        let mut bytes = word_bytes(words);
        bytes.extend(float_bytes(&[sun, colour]));
        self.gpu.queue.write_buffer(&self.ops, (at * OPS_STRIDE) as u64, &bytes);
    }

    fn encoder(&self) -> wgpu::CommandEncoder {
        self.gpu.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None })
    }

    fn dispatch(&self, encoder: &mut wgpu::CommandEncoder, pipeline: &wgpu::ComputePipeline, ops: usize, items: usize) {
        let groups = items.div_ceil(64).max(1);
        let across = groups.min(65_535);
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("detail_bake_layers"),
            timestamp_writes: self.gpu.timestamps(),
        });
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, &self.group, &[(ops * OPS_STRIDE) as u32]);
        pass.dispatch_workgroups(across as u32, groups.div_ceil(across) as u32, 1);
    }

    fn finish(&self, mut encoder: wgpu::CommandEncoder, step: &str) -> Result<(), String> {
        self.gpu.resolve_timestamps(&mut encoder);
        self.gpu.queue.submit([encoder.finish()]);
        self.gpu.wait(step)?;
        self.gpu.took().map(|_| ())
    }

    /// Writes into the fields what each layer starts from plus its last
    /// bounce, and fills their holes.
    pub(super) fn fields(&self, step: &str) -> Result<(), String> {
        let mut encoder = self.encoder();
        self.write_ops(0, &self.words, [0.0; 4], [0.0; 4]);
        self.dispatch(&mut encoder, &self.pipelines.scatter, 0, self.count);
        for (ring, &(first, slots)) in self.ring_slots.iter().enumerate() {
            let mut words = self.words;
            words[5..].copy_from_slice(&[ring as u32 + 1, first, slots]);
            self.write_ops(ring + 1, &words, [0.0; 4], [0.0; 4]);
            self.dispatch(&mut encoder, &self.pipelines.fill, ring + 1, slots as usize);
        }
        self.finish(encoder, step)
    }

    /// One bounce over the places `from` to `from + count`, with the rays
    /// that `seed` gives (`MODE_BOUNCE_NEW`). What it gives place `from`
    /// lies first in its buffers.
    pub(super) fn gather(&self, passes: &Passes, range: (usize, usize), seed: u32) -> Result<(), String> {
        passes.run_with(&self.pipelines.gather, &self.gather_group, range, seed)
    }

    /// Smooths what the last `gather` gave the texels into each layer's
    /// bounce.
    pub(super) fn smooth(&self, step: &str) -> Result<(), String> {
        self.smooth_with(&self.pipelines.smooth_light, step)
    }

    /// Smooths the ways the last `gather` gave the texels. They take the
    /// place of what each layer started from, so this comes after the last
    /// `fields`.
    pub(super) fn smooth_ways(&self) -> Result<(), String> {
        self.smooth_with(&self.pipelines.smooth_ways, "smoothing the ways of the day's light")
    }

    /// Each of `values` smoothed over the texels, as `smooth_values` does on
    /// the main processor. There is one list for each layer.
    pub(super) fn smooth_values(&self, values: &[&[Vec3]]) -> Result<Vec<Vec<Vec3>>, String> {
        let side_by_side: Vec<Vec3> = (0..self.count).flat_map(|i| values.iter().map(move |values| values[i])).collect();
        self.gpu.queue.write_buffer(&self.ways, 0, &vec_bytes(&side_by_side));
        self.smooth_ways()?;
        (0..values.len()).map(|layer| self.ways(layer)).collect()
    }

    fn smooth_with(&self, pipeline: &wgpu::ComputePipeline, step: &str) -> Result<(), String> {
        self.write_ops(0, &self.words, [0.0; 4], [0.0; 4]);
        let mut encoder = self.encoder();
        self.dispatch(&mut encoder, pipeline, 0, self.count);
        self.finish(encoder, step)
    }

    fn vectors(&self, buffer: &wgpu::Buffer, first: usize, count: usize) -> Result<Vec<Vec3>, String> {
        self.gpu.read_as(buffer, (12 * first, 12 * count), |bytes: &[u8; 12]| {
            Vec3::from_array(std::array::from_fn(|k| f32::from_le_bytes(std::array::from_fn(|b| bytes[4 * k + b]))))
        })
    }

    /// Layer `layer`'s bounces on each texel, without what it started from.
    pub(super) fn bounced(&self, layer: usize) -> Result<Vec<Vec3>, String> {
        self.vectors(&self.acc, layer * self.count, self.count)
    }

    /// The ways the last bounce of layer `layer` came from (`smooth_ways`).
    pub(super) fn ways(&self, layer: usize) -> Result<Vec<Vec3>, String> {
        self.vectors(&self.base, layer * self.count, self.count)
    }

    /// The share of layer `layer`'s suns that reaches each texel.
    pub(super) fn sunlit(&self, layer: usize) -> Result<Vec<f32>, String> {
        self.gpu.read_as(&self.sunlit, (4 * layer * self.count, 4 * self.count), |bytes: &[u8; 4]| f32::from_le_bytes(*bytes))
    }

    /// What the last `gather` gave its first `places` places, each place's
    /// layers side by side.
    pub(super) fn gathered(&self, places: usize) -> Result<Vec<Vec3>, String> {
        self.vectors(&self.light, 0, places * self.layers)
    }
}

/// `values` as the shader reads three numbers to a value.
fn vec_bytes(values: &[Vec3]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_array()).flat_map(f32::to_le_bytes).collect()
}
