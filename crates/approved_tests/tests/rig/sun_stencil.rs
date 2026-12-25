//! A sun that shines through a turning fan (`sky_file::Stencil`): the
//! shader's `sun_stencil` puts the blades' shadow where the blades are.
//!
//! Approved 2026-12-25. Built only with `--features rig`, as it reads the
//! game's library, and run where there is a graphics card, as it runs the
//! shader on one.

use std::f32::consts::TAU;

use glam::{Vec3, Vec4};
use kjk_game::lights::LightList;
use kjk_game::sky_file::Sky;
use wgpu::util::DeviceExt;

use crate::sand_relief::{block_on, link, member};

const SKY: &str = r#"
shadow_width = 0.02
[[sun]]
toward = [0.0, 0.0, 1.0]
colour = [1.75, 1.718, 1.651]
[sun.stencil]
mesh = "fanbladez01"
blades = 8
reach = 4.0
hub = 0.5
hub_half_width = 0.28
half_width = 0.62
widest_from = 2.4
opening = 3.7
"#;

const DEFS: &str = "AVAILABLE_STORAGE_BUFFER_BINDINGS=8 AVAILABLE_STORAGE_BUFFER_BINDINGS__GE_3 \
    AVAILABLE_STORAGE_BUFFER_BINDINGS__GE_6 MAX_DIRECTIONAL_LIGHTS=10 MAX_CASCADES_PER_LIGHT=4 \
    MAX_RECT_LIGHTS=8 MATERIAL_BIND_GROUP=3 SUN_STENCIL";

const PROBE: &str = "import kjk::odyssey_sun_stencil::{sun_stencil};
@group(1) @binding(0) var<storage, read> points: array<vec4<f32>>;
@group(1) @binding(1) var<storage, read_write> shares: array<f32>;
@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.x < arrayLength(&points) {
        shares[id.x] = sun_stencil(points[id.x].xyz);
    }
}
";

/// On the floor 5 m below a fan of eight blades, turned by 0.3 radians, a
/// point under each blade is dark, a point between each two blades is lit,
/// and a point outside the opening is dark.
#[test]
fn a_fans_shadow_lies_under_its_blades() {
    let sky = Sky::parse(SKY, None).expect("the sky file reads");
    let stencil = sky.stencil().expect("the first sun has a stencil");
    let fan = Vec3::new(1.0, 5.0, -2.0);
    let turn = 0.3;
    let four = |numbers: [f64; 4]| Vec4::from_array(numbers.map(|number| number as f32));
    let lights = LightList {
        stencil: [
            fan.extend(turn),
            four([
                stencil.blades,
                stencil.reach,
                stencil.hub_half_width,
                stencil.half_width,
            ]),
            four([
                stencil.hub,
                stencil.widest_from,
                stencil.opening,
                sky.shadow_width.expect("the shadow's width"),
            ]),
        ],
        ..LightList::default()
    };
    let blades = stencil.blades as usize;
    let floor = |sector: f32, radius: f32| {
        let angle = turn + sector * TAU / blades as f32;
        Vec3::new(
            fan.x + radius * angle.cos(),
            0.0,
            fan.z + radius * angle.sin(),
        )
    };
    let places = [
        ("under blade", 0.0, 3.0, 0.0),
        ("between two blades, after blade", 0.5, 3.0, 1.0),
        ("outside the opening at blade", 0.5, 4.3, 0.0),
    ];
    let points: Vec<Vec3> = places
        .iter()
        .flat_map(|&(_, sector, radius, _)| {
            (0..blades).map(move |i| floor(i as f32 + sector, radius))
        })
        .collect();
    let shares = run_shader(&lights, Vec3::Y, &points);
    for (i, share) in shares.iter().enumerate() {
        let (place, _, _, expected) = places[i / blades];
        assert!(
            (share - expected).abs() < 0.01,
            "{place} {} the sun's share is {share}, not {expected}",
            i % blades
        );
    }
}

/// `sun_stencil` at each of `points` on the graphics card, with the first
/// sun in the direction `sun`.
fn run_shader(lights: &LightList, sun: Vec3, points: &[Vec3]) -> Vec<f32> {
    let linked = link(PROBE, DEFS);
    let module = naga::front::wgsl::parse_str(&linked).expect("the linked text parses");
    let instance = wgpu::Instance::default();
    let adapter = block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default()))
        .expect("a graphics card: this test runs the shader on one");
    let (device, queue) =
        block_on(adapter.request_device(&wgpu::DeviceDescriptor::default())).expect("a device");
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("sun_stencil_probe"),
        source: wgpu::ShaderSource::Wgsl(linked.as_str().into()),
    });
    let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: Some("sun_stencil_probe"),
        layout: None,
        module: &shader,
        entry_point: Some("main"),
        compilation_options: Default::default(),
        cache: None,
    });
    let (size, way_at) = member(&module, 3, 16, "sun_way");
    let mut probes = vec![0_u8; size];
    probes[way_at..way_at + 16].copy_from_slice(&bytes(&[sun.extend(1.0)]));
    let flat: Vec<Vec4> = points.iter().map(|point| point.extend(0.0)).collect();
    let storage = |contents: &[u8]| {
        device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: None,
            contents,
            usage: wgpu::BufferUsages::STORAGE,
        })
    };
    let lights = storage(&kjk_game::shader_data::encoded(lights));
    let probes = storage(&probes);
    let places = storage(&bytes(&flat));
    let size = (points.len() * 4) as u64;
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
        group(3, &[(7, &lights), (16, &probes)]),
    ];
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
    {
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor::default());
        pass.set_pipeline(&pipeline);
        for (index, bound) in groups.iter().enumerate() {
            pass.set_bind_group(index as u32, bound, &[]);
        }
        pass.dispatch_workgroups(points.len().div_ceil(64) as u32, 1, 1);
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
        .map(|b| f32::from_le_bytes(*b))
        .collect()
}

fn bytes(numbers: &[Vec4]) -> Vec<u8> {
    numbers
        .iter()
        .flat_map(|four| four.to_array())
        .flat_map(f32::to_le_bytes)
        .collect()
}
