//! The swells that the strong gusts walk down the wind (`sand_gust::Walk`): the
//! game plants the feet on its own copy of the ripples' strength there, and the
//! two must agree.
//!
//! Proposed 2026-12-25, awaiting approval. Built only with `--features rig`,
//! as it reads the game's library, and run where there is a graphics card, as
//! it runs the shader on one.

use glam::{Vec2, Vec4};
use kjk_game::sand_gust::SandGust;
use wgpu::util::DeviceExt;

use crate::sand_relief::{block_on, link};

const DEFS: &str = "AVAILABLE_STORAGE_BUFFER_BINDINGS=8 AVAILABLE_STORAGE_BUFFER_BINDINGS__GE_3 \
    AVAILABLE_STORAGE_BUFFER_BINDINGS__GE_6 MAX_DIRECTIONAL_LIGHTS=10 MAX_CASCADES_PER_LIGHT=4 \
    MAX_RECT_LIGHTS=8 MATERIAL_BIND_GROUP=3 GROUND_LAYERS SAND_RELIEF";

/// Each point has three rows: its place along and across the wind and the area's
/// seconds, how far its swells have walked, and the gust's times.
const PROBE: &str = "import kjk::ground_compose::{blown_cell, blown_train, sand_lines};
import kjk::gusts::{StrongGust, strong_worked};
@group(1) @binding(0) var<storage, read> points: array<vec4<f32>>;
@group(1) @binding(1) var<storage, read_write> answers: array<vec2<f32>>;
@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.x * 3u + 2u < arrayLength(&points) {
        let at = points[id.x * 3u];
        let walked = points[id.x * 3u + 1u];
        let lines = sand_lines(at.xy);
        let large = blown_train(blown_cell(lines.x, 9.4, lines.z).y, 9.4, lines.z, walked.xy, at.w);
        let small = blown_train(blown_cell(lines.y, 6.3, lines.w).y, 6.3, lines.w, walked.zw, at.w);
        let gust = StrongGust(vec4<f32>(0.0, 0.0, 1.0, 0.0), points[id.x * 3u + 2u]);
        answers[id.x] = vec2<f32>(large.y * small.y, strong_worked(gust, at.x, at.y));
    }
}
";

/// The strength of the ripples and how far a gust has done its work agree to a
/// thousandth, at 4096 places and moments of the first twelve gusts.
#[test]
fn the_games_walked_swells_are_the_shaders() {
    let gust = gust();
    let mut seed = 11_u32;
    let mut random = || {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        (seed >> 8) as f32 / 16_777_216.0
    };
    let places: Vec<(Vec2, f32)> = (0..4096)
        .map(|_| {
            let p = (Vec2::new(random(), random()) - 0.5) * 50.0;
            // Half of them while a gust works.
            let after = if random() < 0.5 { 14.0 } else { 100.0 } * random();
            (p, 30.0 + 110.0 * (random() * 12.0).floor() + after)
        })
        .collect();
    let rows: Vec<Vec4> = (places.iter())
        .flat_map(|&(p, seconds)| {
            let [large, small] = gust.swells(p, seconds).map(|swell| swell.3);
            [
                Vec4::new(p.x, p.y, seconds, gust.swell_shade_m),
                Vec4::new(large[0], large[1], small[0], small[1]),
                gust.rows(seconds)[1],
            ]
        })
        .collect();
    let answers = run_shader(&rows, places.len());
    let mut changed = 0;
    for (&(p, seconds), answer) in places.iter().zip(&answers) {
        let keep = gust.swell_keep(p, seconds, 1.0);
        let still = SandGust { swell_shade_m: 1.0e-6, ..gust }.swell_keep(p, seconds, 1.0);
        if (keep - still).abs() > 0.02 {
            changed += 1;
        }
        let worked = gust.worked(p.x, p.y, seconds);
        assert!(
            (keep - answer.x).abs() < 1.0e-3 && (worked - answer.y).abs() < 1.0e-3,
            "at {p} after {seconds} s the game has {keep} and {worked}, the shader {answer}"
        );
    }
    assert!(changed > 200, "only {changed} places changed, so the walk went untested");
}

fn gust() -> SandGust {
    SandGust {
        first_s: 30.0,
        every_s: 110.0,
        lasts_s: 12.0,
        veil: 1.0,
        ripples: 1.0,
        swell_shade_m: 1.3,
        gusts_before: 0,
        sand_ends_m: Vec2::new(42.0, 58.0),
        crests_end_m: Vec2::new(24.0, 38.0),
        calm_side_m: Vec2::new(11.0, 20.0),
        still_at: Vec2::ZERO,
        still_m: Vec2::new(-2.0, -1.0),
        swept_at: Vec2::new(2.65, -2.85),
        per_m: 128.0,
        mean_height: 20000.0,
        centre: Vec2::ZERO,
        wind: Vec2::X,
    }
}

/// The probe's answer for each of `count` points on the graphics card.
fn run_shader(rows: &[Vec4], count: usize) -> Vec<Vec2> {
    let linked = link(PROBE, DEFS);
    let instance = wgpu::Instance::default();
    let adapter = block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default()))
        .expect("a graphics card: this test runs the shader on one");
    let (device, queue) =
        block_on(adapter.request_device(&wgpu::DeviceDescriptor::default())).expect("a device");
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("swell_walk_probe"),
        source: wgpu::ShaderSource::Wgsl(linked.as_str().into()),
    });
    let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: Some("swell_walk_probe"),
        layout: None,
        module: &shader,
        entry_point: Some("main"),
        compilation_options: Default::default(),
        cache: None,
    });
    let storage = |contents: &[u8]| {
        device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: None,
            contents,
            usage: wgpu::BufferUsages::STORAGE,
        })
    };
    let places = storage(&bytes(rows));
    let size = (count * 8) as u64;
    let buffer = |usage| {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size,
            usage,
            mapped_at_creation: false,
        })
    };
    let shares = buffer(wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC);
    let back = buffer(wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST);
    let group = |index: u32, buffers: &[(u32, &wgpu::Buffer)]| {
        let entries: Vec<_> = buffers
            .iter()
            .map(|(binding, buffer)| wgpu::BindGroupEntry {
                binding: *binding,
                resource: buffer.as_entire_binding(),
            })
            .collect();
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &pipeline.get_bind_group_layout(index),
            entries: &entries,
        })
    };
    let groups = [
        group(0, &[]),
        group(1, &[(0, &places), (1, &shares)]),
        group(2, &[]),
        group(3, &[]),
    ];
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
    {
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor::default());
        pass.set_pipeline(&pipeline);
        for (index, bound) in groups.iter().enumerate() {
            pass.set_bind_group(index as u32, bound, &[]);
        }
        pass.dispatch_workgroups(count.div_ceil(64) as u32, 1, 1);
    }
    encoder.copy_buffer_to_buffer(&shares, 0, &back, 0, size);
    queue.submit([encoder.finish()]);
    back.slice(..)
        .map_async(wgpu::MapMode::Read, |done| done.expect("the shares mapped"));
    device
        .poll(wgpu::PollType::wait_indefinitely())
        .expect("the graphics card finished");
    let read = back
        .slice(..)
        .get_mapped_range()
        .expect("the shares' range")
        .to_vec();
    read.as_chunks()
        .0
        .iter()
        .map(|b: &[u8; 8]| {
            let [x, y] = [0, 4].map(|n| f32::from_le_bytes([b[n], b[n + 1], b[n + 2], b[n + 3]]));
            Vec2::new(x, y)
        })
        .collect()
}

fn bytes(numbers: &[Vec4]) -> Vec<u8> {
    numbers
        .iter()
        .flat_map(|four| four.to_array())
        .flat_map(f32::to_le_bytes)
        .collect()
}
