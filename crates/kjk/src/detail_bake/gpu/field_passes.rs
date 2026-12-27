//! The bounces' fields kept on the graphics card (`detail-bake
//! --gpu-fields`). Between two bounces the CPU used to build each field,
//! fill its holes, upload it, read the gathered light back and smooth it.
//! These passes do the same on the card (`field_passes.wgsl`), so only the
//! last bounce is read back. The rules are today's. The card adds its sums
//! in its own order, so a value can differ in its last bits.


use bevy::math::{IVec3, Vec3};

use super::super::{Point, Stored};
use super::{BOUNCE_RINGS, Gpu, PLACE_REACH, Places, float_bytes, word_bytes};

/// A texel that does not count has no slot.
pub(super) const NONE: u32 = u32::MAX;
/// The rounds of `fill` (`FILL_RINGS`). A round that fills nothing leaves
/// the next rounds nothing to fill, so every round runs.
const FILL_ROUNDS: usize = super::super::FILL_RINGS;
// The rounds take turns writing the second pair of fields and the first, so
// an even number of rounds ends in the fields the bounce pass reads.
const _: () = assert!(FILL_ROUNDS.is_multiple_of(2));
/// The room each pass's `Ops` takes in their buffer: the most any card asks
/// a dynamic offset to be aligned to.
const OPS_STRIDE: u64 = 256;

/// What a smoothing takes (`Ops::which` in the shader, whose numbers are
/// the variants' in this order).
#[derive(Clone, Copy)]
pub(super) enum Smooth {
    /// The light field a gathered.
    A,
    /// The light field b gathered, with the glow.
    BAndGlow,
    /// The light field b gathered, times the sky's bounce gain.
    BTimesGain,
}

/// One of the two light fields, a and b.
#[derive(Clone, Copy)]
pub(super) enum Field {
    A,
    B,
}

/// The passes, their buffers and the table of cells.
pub(super) struct FieldPasses {
    gpu: std::rc::Rc<Gpu>,
    scatter: wgpu::ComputePipeline,
    fill: wgpu::ComputePipeline,
    smooth: wgpu::ComputePipeline,
    /// The fields as the bounce pass reads them, and the second pair that
    /// a round of the fill writes. `swapped` has the two pairs the other way
    /// round.
    group: wgpu::BindGroup,
    swapped: wgpu::BindGroup,
    _ops: wgpu::Buffer,
    base: wgpu::Buffer,
    acc_a: wgpu::Buffer,
    acc_b: wgpu::Buffer,
    field_a: wgpu::Buffer,
    field_b: wgpu::Buffer,
    count: usize,
    slots: usize,
}

/// Where each pass's `Ops` lies in their buffer.
const OPS_SCATTER: u32 = 0;
const OPS_SCATTER_SAME: u32 = 1;
const OPS_FILL: u32 = 2;
const OPS_SMOOTH_A: u32 = 3;
const OPS_SMOOTH_B: u32 = 4;
const OPS_SMOOTH_GAIN: u32 = 5;
const OPS_COUNT: u32 = 6;

/// The cells of `PLACE_CELL` that hold a counted texel, as the shader
/// looks them up: an open table by the cell's place, and each cell's
/// texels in the order of their numbers, as `Places` holds them.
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
    /// The table of the cells of `places`, the index the smoothing on the
    /// main processor uses too.
    pub(super) fn new(points: &[Point], places: &Places) -> Cells {
        let by_cell = &places.cells;
        let size = (by_cell.len() * 2).next_power_of_two().max(2);
        let mask = (size - 1) as u32;
        let mut keys = vec![[0i32; 4]; size];
        let mut starts = vec![0u32; size];
        let mut items = Vec::with_capacity(points.len());
        for (&cell, texels) in by_cell {
            let mut h = cell_hash(cell) & mask;
            while keys[h as usize][3] != 0 {
                h = (h + 1) & mask;
            }
            keys[h as usize] = [cell.x, cell.y, cell.z, texels.len() as i32];
            starts[h as usize] = items.len() as u32;
            items.extend(texels.iter().copied());
        }
        Cells { keys, starts, items, mask }
    }
}

/// Each texel's own facts as the shader reads them (`texel_info`).
pub(super) fn texel_info(maps: &[Stored], points: &[Point], counts: &[bool], map_words: &[u32]) -> Vec<[f32; 4]> {
    (points.iter().zip(counts))
        .map(|(point, &counts)| {
            let map = &maps[point.map];
            let near = (point.size / map.scale as f32 * 0.5).max(0.01);
            let reach = |rings: i64| (rings as f32 * point.size / 4.0).clamp(1e-3, PLACE_REACH);
            let slot = if counts {
                map_words[4 * point.map] + point.texel as u32
            } else {
                NONE
            };
            [near, reach(BOUNCE_RINGS), 0.0, f32::from_bits(slot)]
        })
        .collect()
}

impl FieldPasses {
    /// Sets up the passes for the texels `points`, whose fields are laid
    /// out as `map_words` says (`gpu.rs`), with the cells of the counted
    /// texels `near` (`Places`). `places` and `results` are the bounce
    /// pass's buffers, and `field_a` and `field_b` the fields it reads.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn new(
        gpu: std::rc::Rc<Gpu>,
        (maps, points, counts, near): (&[Stored], &[Point], &[bool], &Places),
        (map_words, field_size): (&[u32], usize),
        (places, results, map_buffer): (&wgpu::Buffer, &wgpu::Buffer, &wgpu::Buffer),
        (field_a, field_b): (&wgpu::Buffer, &wgpu::Buffer),
        sky_bounce_gain: f32,
    ) -> FieldPasses {
        let count = points.len();
        let info = texel_info(maps, points, counts, map_words);
        let cells = Cells::new(points, near);
        let device = &gpu.device;
        let info = gpu.storage("detail_bake_texel_info", &float_bytes(&info));
        let keys: Vec<u8> = cells.keys.iter().flatten().flat_map(|v| v.to_le_bytes()).collect();
        let keys = gpu.storage("detail_bake_cell_keys", &keys);
        let starts = gpu.storage("detail_bake_cell_starts", &word_bytes(&cells.starts));
        let items = gpu.storage("detail_bake_cell_items", &word_bytes(&cells.items));
        let texels = |label: &str| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: (count.max(1) * 16) as u64,
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::COPY_SRC,
                mapped_at_creation: false,
            })
        };
        let base = texels("detail_bake_base");
        let acc_a = texels("detail_bake_acc_a");
        let acc_b = texels("detail_bake_acc_b");
        let field = |label: &str| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: (field_size.max(1) * 16) as u64,
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        let next_a = field("detail_bake_next_a");
        let next_b = field("detail_bake_next_b");

        // Each pass's `Ops`, `OPS_STRIDE` bytes apart.
        let map_count = (map_words.len() / 4) as u32;
        let mut ops = vec![0u8; (OPS_STRIDE * u64::from(OPS_COUNT)) as usize];
        // `same` makes a scatter put field b's light into field a as well.
        let mut put = |at: u32, which: Smooth, gain: f32, same: bool| {
            let words = [
                count as u32,
                field_size as u32,
                map_count,
                which as u32,
                gain.to_bits(),
                u32::from(same),
                cells.mask,
                0,
            ];
            let start = (OPS_STRIDE * u64::from(at)) as usize;
            ops[start..start + 32].copy_from_slice(&word_bytes(&words));
        };
        put(OPS_SCATTER, Smooth::A, 1.0, false);
        put(OPS_SCATTER_SAME, Smooth::A, 1.0, true);
        put(OPS_FILL, Smooth::A, 1.0, false);
        put(OPS_SMOOTH_A, Smooth::A, 1.0, false);
        put(OPS_SMOOTH_B, Smooth::BAndGlow, 1.0, false);
        put(OPS_SMOOTH_GAIN, Smooth::BTimesGain, sky_bounce_gain, false);
        let ops = gpu.buffer("detail_bake_ops", &ops, wgpu::BufferUsages::UNIFORM);

        let storage = |binding: u32, read_only: bool| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Storage { read_only },
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let mut entries = vec![wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: true,
                min_binding_size: wgpu::BufferSize::new(32),
            },
            count: None,
        }];
        entries.extend((1..=3).map(|binding| storage(binding, true)));
        entries.extend((4..=9).map(|binding| storage(binding, false)));
        entries.extend((10..=14).map(|binding| storage(binding, true)));
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("detail_bake_fields"),
            entries: &entries,
        });
        let make_group = |first: (&wgpu::Buffer, &wgpu::Buffer), second: (&wgpu::Buffer, &wgpu::Buffer)| {
            let bound: [(u32, &wgpu::Buffer); 14] = [
                (1, places),
                (2, &info),
                (3, &base),
                (4, &acc_a),
                (5, &acc_b),
                (6, first.0),
                (7, first.1),
                (8, second.0),
                (9, second.1),
                (10, map_buffer),
                (11, results),
                (12, &keys),
                (13, &starts),
                (14, &items),
            ];
            let mut group_entries = vec![wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                    buffer: &ops,
                    offset: 0,
                    size: wgpu::BufferSize::new(32),
                }),
            }];
            group_entries.extend(bound.iter().map(|(binding, buffer)| wgpu::BindGroupEntry {
                binding: *binding,
                resource: buffer.as_entire_binding(),
            }));
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("detail_bake_fields"),
                layout: &layout,
                entries: &group_entries,
            })
        };
        let group = make_group((field_a, field_b), (&next_a, &next_b));
        let swapped = make_group((&next_a, &next_b), (field_a, field_b));
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("detail_bake_fields"),
            source: wgpu::ShaderSource::Wgsl(include_str!("field_passes.wgsl").into()),
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("detail_bake_fields"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = |entry: &str| {
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some("detail_bake_fields"),
                layout: Some(&pipeline_layout),
                module: &module,
                entry_point: Some(entry),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                cache: None,
            })
        };
        FieldPasses {
            gpu: gpu.clone(),
            scatter: pipeline("scatter"),
            fill: pipeline("fill"),
            smooth: pipeline("smooth_bounce"),
            group,
            swapped,
            _ops: ops,
            base,
            acc_a,
            acc_b,
            field_a: field_a.clone(),
            field_b: field_b.clone(),
            count,
            slots: field_size,
        }
    }

    /// The light each field starts from, one value for each texel. The
    /// bounces so far are set back to none.
    pub(super) fn start_from(&self, light: &[Vec3]) {
        let values: Vec<[f32; 4]> = light.iter().map(|v| [v.x, v.y, v.z, 0.0]).collect();
        self.gpu.queue.write_buffer(&self.base, 0, &float_bytes(&values));
        let mut encoder = self
            .gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None });
        encoder.clear_buffer(&self.acc_a, 0, None);
        encoder.clear_buffer(&self.acc_b, 0, None);
        self.gpu.queue.submit([encoder.finish()]);
    }

    /// One dispatch of `pipeline` over `items`, inside `encoder`.
    fn dispatch(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        pipeline: &wgpu::ComputePipeline,
        group: &wgpu::BindGroup,
        ops: u32,
        items: usize,
    ) {
        let groups = items.div_ceil(64).max(1);
        let across = groups.min(65_535);
        let down = groups.div_ceil(across);
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("detail_bake_fields"),
            timestamp_writes: self.gpu.timestamps(),
        });
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, group, &[(OPS_STRIDE * u64::from(ops)) as u32]);
        pass.dispatch_workgroups(across as u32, down as u32, 1);
    }

    /// Writes into the fields the light each field starts from plus its
    /// last bounce, and fills their holes. With `same`, both fields take
    /// field b's light, as the sun's bounces and the probes ask.
    pub(super) fn fields(&self, same: bool, step: &str) -> Result<(), String> {
        let mut encoder = self
            .gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None });
        encoder.clear_buffer(&self.field_a, 0, None);
        encoder.clear_buffer(&self.field_b, 0, None);
        let ops = if same { OPS_SCATTER_SAME } else { OPS_SCATTER };
        self.dispatch(&mut encoder, &self.scatter, &self.group, ops, self.count);
        for round in 0..FILL_ROUNDS {
            let group = if round % 2 == 0 { &self.group } else { &self.swapped };
            self.dispatch(&mut encoder, &self.fill, group, OPS_FILL, self.slots);
        }
        self.finish(encoder, step)
    }

    /// Smooths what the last bounce pass gathered into the bounce of field
    /// a (`Smooth::A`) or field b (the others).
    pub(super) fn smooth(&self, what: Smooth, step: &str) -> Result<(), String> {
        let ops = match what {
            Smooth::A => OPS_SMOOTH_A,
            Smooth::BAndGlow => OPS_SMOOTH_B,
            Smooth::BTimesGain => OPS_SMOOTH_GAIN,
        };
        let mut encoder = self
            .gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None });
        self.dispatch(&mut encoder, &self.smooth, &self.group, ops, self.count);
        self.finish(encoder, step)
    }

    fn finish(&self, mut encoder: wgpu::CommandEncoder, step: &str) -> Result<(), String> {
        self.gpu.resolve_timestamps(&mut encoder);
        self.gpu.queue.submit([encoder.finish()]);
        self.gpu.wait(step)?;
        if let Some(seconds) = self.gpu.took()? {
            eprintln!("  the graphics card's own time for {step}: {:.3} ms", seconds * 1e3);
        }
        Ok(())
    }

    /// The smoothed bounce of `field`, one value for each texel.
    pub(super) fn read(&self, field: Field) -> Result<Vec<Vec3>, String> {
        let values = self.gpu.read(match field {
            Field::A => &self.acc_a,
            Field::B => &self.acc_b,
        })?;
        Ok(values.iter().take(self.count).map(|v| Vec3::new(v[0], v[1], v[2])).collect())
    }
}
