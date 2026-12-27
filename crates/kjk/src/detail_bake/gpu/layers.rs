//! The bounces of every light (`layers.wgsl` and `gather_layers` in
//! `gpu.wgsl`). A texel's bounce rays meet the same surfaces whatever the
//! lights do, so one trace serves every layer. A layer is the light of the
//! lamps, of the sun and the sky, of the suns of one moment, or of one part
//! of the sky. Each layer comes out as a
//! bake of its light alone gives it.

use std::rc::Rc;

use bevy::math::{IVec3, Vec3};

use super::super::{FILL_RINGS, Point, Stored, parallel};
use super::{
    BOUNCE_RAYS, BOUNCE_RINGS, Gpu, MODE_BOUNCE_NEW, MODE_SKY, PLACE_CELL, PLACE_REACH, Passes, SMOOTH_RINGS, TRIES,
    float_bytes, laps, word_bytes,
};

/// The most layers one trace carries (`LAYERS_MOST` in both shaders).
const LAYERS_MOST: usize = 16;
/// The most bytes of the graphics card that the layers of one trace take. A
/// day with more layers is traced in several rounds. wgpu does not tell how
/// much memory a card has. A card that refuses this much gets fewer layers
/// (`LayerPasses::new`).
const LAYERS_BYTES: usize = 1800 << 20;
/// A texel that does not count has no slot.
const NONE: u32 = u32::MAX;
/// How many places `LayerPasses::noisy_ways` reads at a time.
const WAYS_READ: usize = 1 << 21;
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
            counted[point.map()].push(point.texel() as u32);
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

/// The cells of `PLACE_CELL` that hold a counted texel, as the shader
/// looks them up: an open table by the cell's place, and each cell's
/// texels in the order of their numbers.
pub(super) struct Cells {
    pub keys: Vec<[i32; 4]>,
    pub starts: Vec<u32>,
    pub items: Vec<u32>,
    pub mask: u32,
}

fn cell_hash(cell: IVec3) -> u32 {
    (cell.x as u32).wrapping_mul(73_856_093)
        ^ (cell.y as u32).wrapping_mul(19_349_663)
        ^ (cell.z as u32).wrapping_mul(83_492_791)
}

impl Cells {
    /// The table of the texels that `counts`.
    pub(super) fn new(points: &[Point], counts: impl Fn(usize) -> bool) -> Cells {
        let counted = || (points.iter().enumerate()).filter(|(index, _)| counts(*index));
        let cell_of = |point: &Point| (point.at / PLACE_CELL).floor().as_ivec3();
        // How many texels each cell holds. The table stays at most half full.
        let mut keys = vec![[0i32; 4]; 1 << 16];
        let mut cells = 0;
        for (_, point) in counted() {
            let cell = cell_of(point);
            let mut slot = slot_of(&keys, cell);
            if keys[slot][3] == 0 {
                cells += 1;
                if 2 * cells > keys.len() {
                    let mut larger = vec![[0i32; 4]; 2 * keys.len()];
                    for key in keys.into_iter().filter(|key| key[3] != 0) {
                        let slot = slot_of(&larger, IVec3::new(key[0], key[1], key[2]));
                        larger[slot] = key;
                    }
                    keys = larger;
                    slot = slot_of(&keys, cell);
                }
                keys[slot] = [cell.x, cell.y, cell.z, 0];
            }
            keys[slot][3] += 1;
        }
        let mut total = 0;
        let starts: Vec<u32> = (keys.iter())
            .map(|key| {
                total += key[3] as u32;
                total - key[3] as u32
            })
            .collect();
        let mut next = starts.clone();
        let mut items = vec![0u32; total as usize];
        for (index, point) in counted() {
            let slot = slot_of(&keys, cell_of(point));
            items[next[slot] as usize] = index as u32;
            next[slot] += 1;
        }
        Cells { mask: (keys.len() - 1) as u32, keys, starts, items }
    }

    /// The texels in `cell`.
    pub(super) fn of(&self, cell: IVec3) -> &[u32] {
        let slot = slot_of(&self.keys, cell);
        let start = self.starts[slot] as usize;
        &self.items[start..start + self.keys[slot][3] as usize]
    }
}

/// Where `cell` lies in the table `keys`, or the free slot it would take.
fn slot_of(keys: &[[i32; 4]], cell: IVec3) -> usize {
    let mask = keys.len() - 1;
    let mut slot = cell_hash(cell) as usize & mask;
    while keys[slot][3] != 0 && keys[slot][..3] != cell.to_array() {
        slot = (slot + 1) & mask;
    }
    slot
}

/// How far a smoothing over `rings` texels reaches from `point`
/// (`Places::mean`).
fn reach_of(point: &Point, rings: i64) -> f32 {
    (rings as f32 * point.size / 4.0).clamp(1e-3, PLACE_REACH)
}

/// Each texel's own facts as the shader reads them (`texel_info`).
fn texel_info(maps: &[Stored], points: &[Point], counts: &[bool], map_words: &[u32]) -> Vec<[f32; 4]> {
    (points.iter().zip(counts))
        .map(|(point, &counts)| {
            let map = &maps[point.map()];
            let near = (point.size / map.scale as f32 * 0.5).max(0.01);
            let slot = if counts {
                map_words[4 * point.map()] + point.texel() as u32
            } else {
                NONE
            };
            [near, reach_of(point, BOUNCE_RINGS), 0.0, f32::from_bits(slot)]
        })
        .collect()
}

/// What every layer of a scene shares: its texels, the holes of its fields
/// and the cells its smoothings look neighbours up in. It is made once for
/// the counted texels.
pub(super) struct Texels {
    gpu: Rc<Gpu>,
    pipelines: Pipelines,
    places: wgpu::Buffer,
    maps: wgpu::Buffer,
    info: wgpu::Buffer,
    held: wgpu::Buffer,
    slots: wgpu::Buffer,
    /// Each ring: where its slots start among the listed ones, and how many
    /// they are.
    ring_slots: Vec<(u32, u32)>,
    keys: wgpu::Buffer,
    starts: wgpu::Buffer,
    items: wgpu::Buffer,
    /// `Ops` without the number of layers and what a pass sets.
    words: [u32; 12],
    count: usize,
    /// How many slots of the fields ever hold light.
    field_places: usize,
    /// The most places one bounce pass works on: the texels, or the probes'
    /// and the vertices' places.
    most: usize,
}

/// Where the numbers of `Ops` lie that a pass or its layers set.
const OPS_LAYERS: usize = 1;
const OPS_GAIN: usize = 4;
const OPS_RING: usize = 5;
const OPS_SHADOWS: usize = 8;
const OPS_TALLY: usize = 9;
const OPS_COUNTED: usize = 10;

/// How far a smoothing reaches.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Reach {
    /// As the shadows' smoothing (`SMOOTH_RINGS`).
    Shadows,
    /// As the bounces' (`BOUNCE_RINGS`).
    Bounces,
}

impl Texels {
    /// `places` and `map_buffer` are the bounce pass's buffers, and `most`
    /// is the most places one bounce pass works on.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn new(
        (gpu, passes): (&Rc<Gpu>, &Passes),
        (maps, points, counts, rings): (&[Stored], &[Point], &[bool], &Rings),
        (map_words, field_size): (&[u32], usize),
        (places, map_buffer): (&wgpu::Buffer, &wgpu::Buffer),
        most: usize,
    ) -> Texels {
        let info_values: Vec<[f32; 4]> = (texel_info(maps, points, counts, map_words).into_iter().zip(points))
            .map(|([near, reach, _, slot], point)| [near, reach, reach_of(point, SMOOTH_RINGS), slot])
            .collect();
        let cells = Cells::new(points, |index| counts[index]);
        // The slots that hold light, in the order they get it, and each
        // slot's place among them.
        let mut held = vec![NONE; field_size];
        let mut counted_slots = 0;
        for (point, _) in points.iter().zip(counts).filter(|(_, counts)| **counts) {
            held[map_words[4 * point.map()] as usize + point.texel()] = counted_slots;
            counted_slots += 1;
        }
        let (mut slots, mut ring_slots) = (Vec::new(), Vec::new());
        for ring in 0..FILL_RINGS {
            let start = slots.len();
            for (map, rings) in rings.maps.iter().enumerate() {
                for &texel in rings.get(ring).into_iter().flatten() {
                    let slot = map_words[4 * map] + texel;
                    held[slot as usize] = counted_slots + slots.len() as u32;
                    slots.push(slot);
                }
            }
            if slots.len() > start {
                ring_slots.push((start as u32, (slots.len() - start) as u32));
            }
        }
        let field_places = counted_slots as usize + slots.len();
        if laps() {
            eprintln!(
                "  {counted_slots} of {} texels count, and {field_places} of {field_size} slots of the fields hold light",
                points.len(),
            );
        }
        let keys: Vec<u8> = cells.keys.iter().flatten().flat_map(|v| v.to_le_bytes()).collect();
        let mut words = [0; 12];
        words[OPS_COUNTED] = counted_slots;
        words[..4].copy_from_slice(&[points.len() as u32, 0, (map_words.len() / 4) as u32, cells.mask]);
        Texels {
            pipelines: Pipelines::new(passes),
            places: places.clone(),
            maps: map_buffer.clone(),
            info: gpu.buffer(
                "detail_bake_layer_info",
                &float_bytes(&info_values),
                wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::COPY_SRC,
            ),
            held: gpu.storage("detail_bake_layer_held", &word_bytes(&held)),
            slots: gpu.storage("detail_bake_layer_slots", &word_bytes(&slots)),
            ring_slots,
            keys: gpu.storage("detail_bake_cell_keys", &keys),
            starts: gpu.storage("detail_bake_cell_starts", &word_bytes(&cells.starts)),
            items: gpu.storage("detail_bake_cell_items", &word_bytes(&cells.items)),
            words,
            count: points.len(),
            field_places,
            most: most.max(points.len()),
            gpu: gpu.clone(),
        }
    }

    /// Marks the texels that lie on a skylight, whose light is what falls on
    /// it and no sun's direct light.
    pub(super) fn mark_panes(&self, on_pane: &[bool]) -> Result<(), String> {
        if on_pane.iter().any(|on_pane| *on_pane) {
            let mut info = self.gpu.read(&self.info)?;
            info.iter_mut().zip(on_pane).filter(|(_, on_pane)| **on_pane).for_each(|(info, _)| info[2] = -info[2].abs());
            self.gpu.queue.write_buffer(&self.info, 0, &float_bytes(&info));
        }
        Ok(())
    }

    /// How many layers fit in one trace on this card.
    pub(super) fn layers_at_once(&self) -> usize {
        let place = 8 * self.most;
        let field = 8 * self.field_places;
        let each = field + 2 * place + 16 * self.count;
        let bound = self.gpu.binding_most() / field.max(place).max(1);
        (LAYERS_BYTES / each.max(1)).min(bound).clamp(1, LAYERS_MOST)
    }

    /// `values` smoothed over the texels, as `smooth_values` does on the
    /// main processor.
    pub(super) fn smoothed(&self, values: &[Vec3], reach: Reach) -> Result<Vec<Vec3>, String> {
        let layer = LayerPasses::new(self, 1, None).ok_or("the graphics card has no room to smooth the light")?;
        self.gpu.queue.write_buffer(&layer.ways, 0, &vec_bytes(values));
        layer.smooth_with(&self.pipelines.smooth_ways, reach, "smoothing on the graphics card")?;
        layer.ways(0)
    }
}

/// The compute pipelines of the passes, which are made once for a card.
pub(super) struct Pipelines {
    layout: wgpu::BindGroupLayout,
    gather_layout: wgpu::BindGroupLayout,
    sun_layout: wgpu::BindGroupLayout,
    scatter: wgpu::ComputePipeline,
    fill: wgpu::ComputePipeline,
    smooth_light: wgpu::ComputePipeline,
    smooth_ways: wgpu::ComputePipeline,
    gather: wgpu::ComputePipeline,
    sun: wgpu::ComputePipeline,
}

impl Pipelines {
    pub(super) fn new(passes: &Passes) -> Pipelines {
        let device = &passes.gpu.device;
        // `ops` is the binding of the passes' numbers, where they have any,
        // and `written` are the buffers that a pass writes.
        let layout = |label: &str, ops: Option<u32>, buffers: &[u32], written: &[u32]| {
            let entries: Vec<wgpu::BindGroupLayoutEntry> = (buffers.iter().copied())
                .map(|binding| wgpu::BindGroupLayoutEntry {
                    binding,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: match ops == Some(binding) {
                            true => wgpu::BufferBindingType::Uniform,
                            false => wgpu::BufferBindingType::Storage { read_only: !written.contains(&binding) },
                        },
                        has_dynamic_offset: ops == Some(binding) && binding == 0,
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
        let own = layout("detail_bake_layers", Some(0), &Vec::from_iter(0..15), &[3, 4, 5, 14]);
        let gather_layout = layout("detail_bake_layer_gather", None, &[0, 1, 2, 3, 4, 5], &[3, 4]);
        let sun_layout = layout("detail_bake_layer_sun", Some(6), &[5, 6, 7], &[7]);
        let of_layers = pipelines("detail_bake_layers", include_str!("layers.wgsl"), &[Some(&own)]);
        let of_rays = |entry: &str, own: &wgpu::BindGroupLayout| {
            pipelines(entry, include_str!("../gpu.wgsl"), &[Some(&passes.layout), Some(own)])(entry)
        };
        Pipelines {
            scatter: of_layers("scatter"),
            fill: of_layers("fill"),
            smooth_light: of_layers("smooth_light"),
            smooth_ways: of_layers("smooth_ways"),
            gather: of_rays("gather_layers", &gather_layout),
            sun: of_rays("sun_of_layer", &sun_layout),
            layout: own,
            gather_layout,
            sun_layout,
        }
    }
}

/// The buffers of `layers` layers of one trace.
pub(super) struct LayerPasses<'t> {
    texels: &'t Texels,
    group: wgpu::BindGroup,
    gather_group: wgpu::BindGroup,
    sun_group: wgpu::BindGroup,
    ops: wgpu::Buffer,
    sun: wgpu::Buffer,
    base: wgpu::Buffer,
    acc: wgpu::Buffer,
    field: wgpu::Buffer,
    light: wgpu::Buffer,
    ways: wgpu::Buffer,
    skylight: wgpu::Buffer,
    layers: usize,
    gain: f32,
}

impl<'t> LayerPasses<'t> {
    /// Makes the buffers, or gives nothing where the card has no room for so
    /// many layers. `gain` is what each bounce keeps. Without one they are
    /// for a smoothing alone (`Texels::smoothed`).
    pub(super) fn new(texels: &'t Texels, layers: usize, gain: Option<f32>) -> Option<Self> {
        let bounces = gain.is_some();
        let (device, count) = (&texels.gpu.device, texels.count);
        let room = device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        let storage = |label: &str, words: usize| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: (4 * words.max(4)) as u64,
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::COPY_SRC,
                mapped_at_creation: false,
            })
        };
        let of_bounces = |words: usize| if bounces { words * layers } else { 0 };
        let base = storage("detail_bake_layer_base", 2 * count * layers);
        let ways = storage("detail_bake_layer_ways", 2 * if bounces { texels.most } else { count } * layers);
        let acc = storage("detail_bake_layer_acc", of_bounces(2 * count));
        let field = storage("detail_bake_layer_field", of_bounces(2 * texels.field_places));
        let light = storage("detail_bake_layer_light", of_bounces(2 * texels.most));
        let skylight = storage("detail_bake_layer_skylight", 4 * layers);
        if bevy::tasks::block_on(room.pop()).is_some() {
            return None;
        }
        let uniform = |label: &str, size: usize| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: size as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        let ops = uniform("detail_bake_layer_ops", OPS_STRIDE * (1 + FILL_RINGS));
        let sun = uniform("detail_bake_layer_sun", 32);
        let group = |label: &str, layout: &wgpu::BindGroupLayout, first: u32, buffers: &[&wgpu::Buffer]| {
            let entries: Vec<wgpu::BindGroupEntry> = (first..)
                .zip(buffers)
                .map(|(binding, buffer)| wgpu::BindGroupEntry {
                    binding,
                    resource: match buffer.size() > OPS_STRIDE as u64 && buffer.usage().contains(wgpu::BufferUsages::UNIFORM) {
                        true => wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                            buffer,
                            offset: 0,
                            size: wgpu::BufferSize::new(48),
                        }),
                        false => buffer.as_entire_binding(),
                    },
                })
                .collect();
            device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some(label), layout, entries: &entries })
        };
        let of = &texels.pipelines;
        Some(LayerPasses {
            gather_group: group(
                "detail_bake_layer_gather",
                &of.gather_layout,
                0,
                &[&field, &texels.held, &skylight, &light, &ways, &texels.info],
            ),
            sun_group: group("detail_bake_layer_sun", &of.sun_layout, 5, &[&texels.info, &sun, &base]),
            group: group(
                "detail_bake_layers",
                &of.layout,
                0,
                &[
                    &ops, &texels.places, &texels.info, &base, &acc, &field, &texels.held, &texels.slots, &texels.maps,
                    &light, &ways, &texels.keys, &texels.starts, &texels.items,
                    &texels.gpu.counted,
                ],
            ),
            texels,
            ops,
            sun,
            base,
            acc,
            field,
            light,
            ways,
            skylight,
            layers,
            gain: gain.unwrap_or(1.0),
        })
    }

    /// The light layer `layer` starts from, before `add_sun` adds to it.
    pub(super) fn start_from(&self, layer: usize, light: &[Vec3]) {
        // A new buffer holds zeros.
        if light.is_empty() {
            return;
        }
        self.texels.gpu.queue.write_buffer(&self.base, (8 * layer * self.texels.count) as u64, &vec_bytes(light));
    }

    /// What falls on a skylight from above in each layer, and whether the
    /// layer takes the light of glowing surfaces.
    pub(super) fn lit_by(&self, lights: &[(Vec3, bool)]) {
        let values: Vec<[f32; 4]> = lights.iter().map(|(v, glow)| [v.x, v.y, v.z, f32::from(u8::from(*glow))]).collect();
        self.texels.gpu.queue.write_buffer(&self.skylight, 0, &float_bytes(&values));
    }

    /// Adds to layer `layer` the direct light of a sun with `rays` rays from
    /// each texel. `share` is what the sun counts for in the layer's sunlit
    /// share.
    pub(super) fn add_sun(
        &self,
        passes: &Passes,
        layer: usize,
        (toward, colour, width): (Vec3, Vec3, f32),
        rays: u32,
        share: f32,
    ) -> Result<(), String> {
        let mut bytes = float_bytes(&[[colour.x, colour.y, colour.z, share]]);
        bytes.extend(word_bytes(&[(layer * self.texels.count) as u32, 0, 0, 0]));
        self.texels.gpu.queue.write_buffer(&self.sun, 0, &bytes);
        let own = (&self.texels.pipelines.sun, Some(&self.sun_group));
        passes.run_with(own, MODE_SKY, (0, self.texels.count), (rays, 0, 20), (toward, width), 1)
    }

    /// Writes the numbers of the pass at `at` (`Ops`), with those of `set` in
    /// their places.
    fn write_ops(&self, at: usize, set: &[(usize, u32)]) {
        let mut words = self.texels.words;
        words[OPS_LAYERS] = self.layers as u32;
        words[OPS_GAIN] = self.gain.to_bits();
        words[OPS_TALLY] = at as u32;
        set.iter().for_each(|&(word, value)| words[word] = value);
        self.texels.gpu.queue.write_buffer(&self.ops, (at * OPS_STRIDE) as u64, &word_bytes(&words));
    }

    fn dispatch(&self, encoder: &mut wgpu::CommandEncoder, pipeline: &wgpu::ComputePipeline, ops: usize, items: usize) {
        let groups = items.div_ceil(64).max(1);
        let across = groups.min(65_535);
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("detail_bake_layers"),
            timestamp_writes: self.texels.gpu.timestamps(),
        });
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, &self.group, &[(ops * OPS_STRIDE) as u32]);
        pass.dispatch_workgroups(across as u32, groups.div_ceil(across) as u32, 1);
    }

    /// Writes into the fields what each layer starts from plus its last
    /// bounce, and fills their holes.
    pub(super) fn fields(&self, step: &str) -> Result<(), String> {
        self.write_ops(0, &[]);
        for (ring, &(first, slots)) in self.texels.ring_slots.iter().enumerate() {
            self.write_ops(ring + 1, &[(OPS_RING, ring as u32 + 1), (OPS_RING + 1, first), (OPS_RING + 2, slots)]);
        }
        let counts: Vec<(u32, usize)> = std::iter::once((0, self.texels.count))
            .chain((1..).zip(&self.texels.ring_slots).map(|(at, &(_, slots))| (at, slots as usize)))
            .collect();
        self.texels.gpu.checked(step, &counts, |encoder| {
            self.dispatch(encoder, &self.texels.pipelines.scatter, 0, self.texels.count);
            for (ring, &(_, slots)) in self.texels.ring_slots.iter().enumerate() {
                self.dispatch(encoder, &self.texels.pipelines.fill, ring + 1, slots as usize);
            }
        })
    }

    /// One bounce over the places `from` to `from + count`, with the rays
    /// that `seed` gives (`MODE_BOUNCE_NEW`). What it gives place `from`
    /// lies first in its buffers.
    pub(super) fn gather(&self, passes: &Passes, range: (usize, usize), seed: u32) -> Result<(), String> {
        let own = (&self.texels.pipelines.gather, Some(&self.gather_group));
        passes.run_with(own, MODE_BOUNCE_NEW, range, (range.0 as u32, BOUNCE_RAYS, seed), (Vec3::Z, 0.0), TRIES)
    }

    /// Smooths what the last `gather` gave the texels into each layer's
    /// bounce.
    pub(super) fn smooth(&self, step: &str) -> Result<(), String> {
        self.smooth_with(&self.texels.pipelines.smooth_light, Reach::Bounces, step)
    }

    /// Smooths the ways the last `gather` gave the texels. They take the
    /// place of what each layer started from, so this comes after the last
    /// `fields`.
    pub(super) fn smooth_ways(&self) -> Result<(), String> {
        self.smooth_with(&self.texels.pipelines.smooth_ways, Reach::Bounces, "smoothing the ways of the day's light")
    }

    fn smooth_with(&self, pipeline: &wgpu::ComputePipeline, reach: Reach, step: &str) -> Result<(), String> {
        self.write_ops(0, &[(OPS_SHADOWS, u32::from(reach == Reach::Shadows))]);
        self.texels.gpu.checked(step, &[(0, self.texels.count)], |encoder| self.dispatch(encoder, pipeline, 0, self.texels.count))
    }

    fn vectors(&self, buffer: &wgpu::Buffer, first: usize, count: usize) -> Result<Vec<Vec3>, String> {
        self.texels.gpu.read_as(buffer, (8 * first, 8 * count), |bytes: &[u8; 8]| {
            Vec3::from_array(std::array::from_fn(|k| half_at(bytes, k)))
        })
    }

    /// Gives the card back what only a trace needs, once every bounce, the
    /// smoothed ways and the last `gathered` are done.
    pub(super) fn free_fields(&self) {
        self.field.destroy();
        self.light.destroy();
    }

    /// Layer `layer`'s bounces on each texel, without what it started from.
    pub(super) fn bounced(&self, layer: usize) -> Result<Vec<Vec3>, String> {
        self.vectors(&self.acc, layer * self.texels.count, self.texels.count)
    }

    /// The ways the last bounce of layer `layer` came from (`smooth_ways`).
    pub(super) fn ways(&self, layer: usize) -> Result<Vec<Vec3>, String> {
        self.vectors(&self.base, layer * self.texels.count, self.texels.count)
    }

    /// The ways the last bounce of layer `layer` came from, as its rays gave
    /// them. The next `gather` writes over them.
    pub(super) fn noisy_ways(&self, layer: usize) -> Result<Vec<Vec3>, String> {
        let mut ways = Vec::with_capacity(self.texels.count);
        // Read in pieces, as a place's layers lie side by side.
        for first in (0..self.texels.count).step_by(WAYS_READ) {
            let places = WAYS_READ.min(self.texels.count - first);
            let all = self.vectors(&self.ways, first * self.layers, places * self.layers)?;
            ways.extend(all.into_iter().skip(layer).step_by(self.layers));
        }
        Ok(ways)
    }

    /// The share of layer `layer`'s suns that reaches each texel.
    pub(super) fn sunlit(&self, layer: usize) -> Result<Vec<f32>, String> {
        let first = 8 * layer * self.texels.count;
        self.texels.gpu.read_as(&self.base, (first, 8 * self.texels.count), |bytes: &[u8; 8]| half_at(bytes, 3))
    }

    /// What the last `gather` gave its first `places` places, each place's
    /// layers side by side.
    pub(super) fn gathered(&self, places: usize) -> Result<Vec<Vec3>, String> {
        self.vectors(&self.light, 0, places * self.layers)
    }
}

/// How many values one thread of `vec_bytes` writes.
const VEC_BLOCK: usize = 1 << 20;

/// The half float number `k` of `bytes`.
fn half_at(bytes: &[u8; 8], k: usize) -> f32 {
    asset_odyssey::lightmap::f16_to_f32(u16::from_le_bytes([bytes[2 * k], bytes[2 * k + 1]]))
}

/// `values` as the shader reads them, four half floats each (`packed` in
/// `gpu.wgsl`).
fn vec_bytes(values: &[Vec3]) -> Vec<u8> {
    let mut bytes = vec![0u8; 8 * values.len()];
    std::thread::scope(|scope| {
        for (values, bytes) in values.chunks(VEC_BLOCK).zip(bytes.chunks_mut(8 * VEC_BLOCK)) {
            scope.spawn(move || {
                for (value, bytes) in values.iter().zip(bytes.as_chunks_mut::<8>().0) {
                    for (number, bytes) in value.to_array().iter().zip(bytes.as_chunks_mut::<2>().0) {
                        *bytes = asset_odyssey::lightmap::f32_to_f16(*number).to_le_bytes();
                    }
                }
            });
        }
    });
    bytes
}
