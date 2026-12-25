//! The sand's ripples with real height (`kjk_game::sand_relief`): the game
//! plants the feet on its own copy of the shaders' `sand_height`
//! (`SandFloor::height`), and the two must give the same height, with and
//! without boots' prints in the sand.
//!
//! Proposed 2026-12-21, awaiting approval. Built only with `--features
//! rig`, as it reads the game's library, and run where there is a graphics
//! card, as it runs the shader on one.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use bevy_asset::{AssetId, uuid::Uuid};
use bevy_shader::{Shader, ShaderCache, ShaderCacheSource, ShaderDefVal};
use glam::{Vec2, Vec4};
use kjk_game::footprints::Sole;
use kjk_game::ground::GroundParams;
use kjk_game::sand_relief::{BootPrints, RippleField, Sand, SandFloor};
use wgpu::util::DeviceExt;

/// The switches every module has, as the pipeline cache and Bevy's mesh
/// plugin give them, and those of a floor of traced sand.
const DEFS: &str = "AVAILABLE_STORAGE_BUFFER_BINDINGS=8 AVAILABLE_STORAGE_BUFFER_BINDINGS__GE_3 \
    AVAILABLE_STORAGE_BUFFER_BINDINGS__GE_6 MAX_DIRECTIONAL_LIGHTS=10 MAX_CASCADES_PER_LIGHT=4 \
    MAX_RECT_LIGHTS=8 MATERIAL_BIND_GROUP=3 GROUND_LAYERS SAND_RELIEF";

/// The shader the test runs: `sand_height` at each point.
const PROBE: &str = "import kjk::sand_relief::{sand_height};
@group(1) @binding(0) var<storage, read> points: array<vec2<f32>>;
@group(1) @binding(1) var<storage, read_write> heights: array<f32>;
@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.x < arrayLength(&points) {
        heights[id.x] = sand_height(points[id.x]);
    }
}
";

/// The most the two heights may differ, in metres: a hundredth of a
/// millimetre, far under a pixel of the sand seen from the closest camera.
const AGREE_M: f32 = 1.0e-5;

/// The game's height and the shader's agree on 4096 points of a field of
/// ripples, with eight prints of every age from just pressed to settled,
/// one of them on the lee of a crest, and near the field's edges and the
/// camera's fade.
#[test]
fn sand_relief_agrees() {
    let sand = sand();
    let wind = Vec2::new(-3.76, 1.37).normalize();
    let camera = Vec2::new(1.5, -2.0);
    let now = 1000.25;
    let soles: Vec<(Sole, [u32; 8])> = (0..8)
        .map(|i| {
            let at = Vec2::new(-1.0 + 0.27 * i as f32, 0.4 - 0.11 * i as f32);
            let sole = Sole {
                at,
                forward: Vec2::from_angle(0.7 * i as f32) * Vec2::X,
                scale: 0.95 + 0.02 * i as f32,
            };
            // Ages from 0.02 s to 1.5 s at `now`.
            let ms = ((now - [0.02, 0.06, 0.1, 0.2, 0.4, 0.7, 1.0, 1.5][i]) * 1000.0) as u32;
            (sole, BootPrints::record(sole, i % 2 == 0, ms))
        })
        .collect();
    let prints = BootPrints::of(&soles);
    let floor = SandFloor {
        sand: &sand,
        wind,
        camera,
        now,
        prints: Some(&prints),
    };
    // Points over the field and its fading edge, a third of them within a
    // quarter metre of a sole.
    let mut points = Vec::new();
    let mut seed = 7_u32;
    let mut random = || {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        (seed >> 8) as f32 / 16_777_216.0
    };
    for i in 0..4096 {
        let point = if i % 3 == 0 {
            soles[i % soles.len()].0.at + (Vec2::new(random(), random()) - 0.5) * 0.5
        } else {
            (Vec2::new(random(), random()) - 0.5) * 9.0
        };
        points.push(point);
    }
    let gpu = run_shader(&sand, wind, camera, now, &prints, &points);
    let mut cut = 0;
    let mut worst = (0.0_f32, Vec2::ZERO, 0.0, 0.0);
    for (&point, &shader) in points.iter().zip(&gpu) {
        let game = floor.height(point);
        if game < floor.rest(point) - 1.0e-4 {
            cut += 1;
        }
        let apart = (game - shader).abs();
        if apart > worst.0 {
            worst = (apart, point, game, shader);
        }
    }
    assert!(
        cut > 100,
        "only {cut} points lie in a print, so the prints went untested"
    );
    assert!(
        worst.0 <= AGREE_M,
        "at {} the game's height is {} m and the shader's {} m",
        worst.1,
        worst.2,
        worst.3
    );
}

/// Ripples of 64 samples a metre, 8 m across, about 10 times longer than
/// high, with the trial's look numbers of 2026-12-21.
fn sand() -> Sand {
    let side = 512_u32;
    let heights = (0..side * side)
        .map(|i| {
            let (x, y) = ((i % side) as f32 / 64.0, (i / side) as f32 / 64.0);
            let crest =
                (x * std::f32::consts::TAU / 0.27 + 0.6 * (y * 1.3).sin()).sin() * 0.5 + 0.5;
            let wander = 0.5 + 0.5 * (y * 2.1 + x * 0.7).sin();
            (crest * crest * 18_000.0 + wander * 4_000.0) as u16
        })
        .collect();
    Sand {
        field: Arc::new(RippleField::of(side, side, heights)),
        centre: Vec2::ZERO,
        per_m: 64.0,
        unit_m: 0.000002,
        height: 1.0,
        swell_m: 0.05,
        mineral_contrast: 0.0,
        quartz_flash: 0.0,
        slip_contrast: 0.0,
        wind_sort: 0.0,
        edge_m: [3.0, 3.9],
        near_m: [2.0, 6.0],
        lip_round_m: 0.002,
        small_ripples_m: 0.0035,
        lip_light: 0.28,
        lee_shade: 0.42,
        trough_shade: 0.42,
        back_light: 0.32,
        grain_contrast: 1.0,
        grain_tilt: 0.7,
        glints: 1.0,
        colour: [1.0; 3],
        print_floor_m: 0.0015,
        print_depth: 0.88,
        print_wall: 0.7,
        print_rim_m: 0.010,
        print_spill: 1.0,
        print_shade: 0.43,
    }
}

/// `sand_height` at each of `points` on the graphics card.
fn run_shader(
    sand: &Sand,
    wind: Vec2,
    camera: Vec2,
    now: f32,
    prints: &BootPrints,
    points: &[Vec2],
) -> Vec<f32> {
    let linked = link(PROBE, DEFS);
    let module = naga::front::wgsl::parse_str(&linked).expect("the linked text parses");
    let instance = wgpu::Instance::default();
    let adapter = block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        ..Default::default()
    }))
    .expect("a graphics card: this test runs the shader on one");
    let (device, queue) =
        block_on(adapter.request_device(&wgpu::DeviceDescriptor::default())).expect("a device");
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("sand_relief_probe"),
        source: wgpu::ShaderSource::Wgsl(linked.as_str().into()),
    });
    let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: Some("sand_relief_probe"),
        layout: None,
        module: &shader,
        entry_point: Some("main"),
        compilation_options: Default::default(),
        cache: None,
    });
    let storage = |label, bytes: &[u8], usage| {
        device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some(label),
            contents: bytes,
            usage,
        })
    };
    // The view's camera and Bevy's clock, at the offsets the linked text
    // gives their members.
    let (view_size, view_at) = member(&module, 0, 0, "world_position");
    let mut view = vec![0_u8; view_size];
    for (k, v) in [camera.x, 0.0, -camera.y].iter().enumerate() {
        view[view_at + 4 * k..view_at + 4 * k + 4].copy_from_slice(&v.to_le_bytes());
    }
    let (globals_size, time_at) = member(&module, 0, 11, "time");
    let mut globals = vec![0_u8; globals_size];
    globals[time_at..time_at + 4].copy_from_slice(&now.to_le_bytes());
    let mut params = GroundParams {
        hex_look: Vec4::new(0.0, 0.0, wind.x, wind.y),
        ..GroundParams::default()
    };
    [
        params.sand_field,
        params.sand_reach,
        params.sand_shape,
        params.sand_light,
        params.sand_grain,
        params.sand_colour,
        params.sand_print,
        params.sand_spill,
    ] = sand.params();
    // The stamps' buffer with the boots alone: their records from word 16,
    // then the index's rows (`ground_stamps.wesl`).
    let limit = prints.rows.len();
    let mut stamps = vec![0_u32; 16 + 2 * limit * 8];
    stamps[12] = 16;
    for (i, words) in prints.records.iter().enumerate() {
        stamps[16 + i * 8..16 + i * 8 + 8].copy_from_slice(words);
    }
    for (r, row) in prints.rows.iter().enumerate() {
        for j in 0..8 {
            stamps[16 + (limit + r) * 8 + j] =
                u32::from(row[2 * j]) | u32::from(row[2 * j + 1]) << 16;
        }
    }
    let field = sand.field.image();
    let texture = device.create_texture_with_data(
        &queue,
        &wgpu::TextureDescriptor {
            label: Some("sand_ripples"),
            size: wgpu::Extent3d {
                width: sand.field.width,
                height: sand.field.height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::R16Uint,
            usage: wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        },
        wgpu::util::TextureDataOrder::LayerMajor,
        field.data.as_deref().expect("the field's texels"),
    );
    let flat: Vec<u8> = points
        .iter()
        .flat_map(|p| [p.x.to_le_bytes(), p.y.to_le_bytes()])
        .flatten()
        .collect();
    let uniform = wgpu::BufferUsages::UNIFORM;
    let read = wgpu::BufferUsages::STORAGE;
    let view_buffer = storage("view", &view, uniform);
    let globals_buffer = storage("globals", &globals, uniform);
    let params_buffer = storage("ground", &kjk_game::shader_data::encoded(&params), read);
    let stamps_bytes: Vec<u8> = stamps.iter().flat_map(|w| w.to_le_bytes()).collect();
    let stamps_buffer = storage("stamps", &stamps_bytes, read);
    let points_buffer = storage("points", &flat, read);
    let size = (points.len() * 4) as u64;
    let heights = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("heights"),
        size,
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
        mapped_at_creation: false,
    });
    let back = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("back"),
        size,
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let ripples = texture.create_view(&wgpu::TextureViewDescriptor::default());
    let group = |index: u32, entries: &[(u32, wgpu::BindingResource)]| {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &pipeline.get_bind_group_layout(index),
            entries: &entries
                .iter()
                .map(|(binding, resource)| wgpu::BindGroupEntry {
                    binding: *binding,
                    resource: resource.clone(),
                })
                .collect::<Vec<_>>(),
        })
    };
    let groups = [
        group(
            0,
            &[
                (0, view_buffer.as_entire_binding()),
                (11, globals_buffer.as_entire_binding()),
            ],
        ),
        group(
            1,
            &[
                (0, points_buffer.as_entire_binding()),
                (1, heights.as_entire_binding()),
            ],
        ),
        group(2, &[]),
        group(
            3,
            &[
                (54, params_buffer.as_entire_binding()),
                (74, stamps_buffer.as_entire_binding()),
                (77, wgpu::BindingResource::TextureView(&ripples)),
            ],
        ),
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
    encoder.copy_buffer_to_buffer(&heights, 0, &back, 0, size);
    queue.submit([encoder.finish()]);
    back.slice(..).map_async(wgpu::MapMode::Read, |done| {
        done.expect("the heights mapped")
    });
    device
        .poll(wgpu::PollType::wait_indefinitely())
        .expect("the graphics card finished");
    let bytes = back
        .slice(..)
        .get_mapped_range()
        .expect("the heights' range")
        .to_vec();
    bytes
        .as_chunks()
        .0
        .iter()
        .map(|b| f32::from_le_bytes(*b))
        .collect()
}

/// The size of the struct bound at `group` and `binding` in `module`, and
/// the offset of its member `name`.
pub fn member(module: &naga::Module, group: u32, binding: u32, name: &str) -> (usize, usize) {
    let (_, global) = module
        .global_variables
        .iter()
        .find(|(_, g)| {
            g.binding
                .as_ref()
                .is_some_and(|b| b.group == group && b.binding == binding)
        })
        .unwrap_or_else(|| panic!("nothing is bound at {group}, {binding}"));
    match &module.types[global.ty].inner {
        naga::TypeInner::Struct { members, span } => {
            let at = members
                .iter()
                .find(|m| m.name.as_deref() == Some(name))
                .unwrap_or_else(|| panic!("no member `{name}`"))
                .offset;
            (*span as usize, at as usize)
        }
        _ => panic!("{group}, {binding} is no struct"),
    }
}

/// The shader `probe` linked with the game's shaders and Bevy's, as the shader cache
/// links the main shader (`main_shader_soft_switches`).
pub fn link(probe: &str, defs: &str) -> String {
    let here = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut files = Vec::new();
    for entry in std::fs::read_dir(here.join("../game_render/src"))
        .expect("the game's sources")
        .flatten()
    {
        let file = entry.file_name().to_string_lossy().into_owned();
        if file.ends_with(".wesl") {
            let text = std::fs::read_to_string(entry.path()).expect("a shader");
            files.push((format!("embedded://kjk/{file}"), text));
        }
    }
    files.push((
        "embedded://kjk/probe.wesl".to_owned(),
        probe.to_owned(),
    ));
    for (package, root) in [
        (
            "bevy_render",
            here.join("../../third_party/bevy_render/src"),
        ),
        ("bevy_pbr", here.join("tests/bevy_shaders/bevy_pbr")),
    ] {
        for path in wesl_files(&root) {
            let text = std::fs::read_to_string(&path).expect("a Bevy shader");
            files.push((
                format!("embedded://{package}/{}", relative(&root, &path)),
                text,
            ));
        }
    }
    let defs: Vec<ShaderDefVal> = defs
        .split_whitespace()
        .map(|name| match name.split_once('=') {
            Some((name, value)) => {
                ShaderDefVal::UInt(name.to_owned().into(), value.parse().expect("a number"))
            }
            None => ShaderDefVal::Bool(name.to_owned().into(), true),
        })
        .collect();
    let mut cache: ShaderCache<String, ()> = ShaderCache::new((), |_, source, _| match source {
        ShaderCacheSource::Wgsl(wgsl) => Ok(wgsl),
        ShaderCacheSource::SpirV(_) => panic!("the shaders are WESL"),
    });
    for (index, (path, text)) in files.iter().enumerate() {
        let mut shader = Shader::from_wesl(text.clone(), path.clone());
        shader.shader_defs = defs.clone();
        cache.set_shader(id(index), shader);
    }
    let root = files
        .iter()
        .position(|(path, _)| path.ends_with("probe.wesl"))
        .expect("the probe");
    cache
        .get(0, id(root), &defs)
        .unwrap_or_else(|why| panic!("the probe does not link: {why}"))
        .to_string()
}

fn id(index: usize) -> AssetId<Shader> {
    AssetId::Uuid {
        uuid: Uuid::from_u128(index as u128 + 1),
    }
}

fn relative(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .expect("under its root")
        .components()
        .map(|part| part.as_os_str().to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join("/")
}

fn wesl_files(root: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut folders = vec![root.to_path_buf()];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(&folder).expect("a folder").flatten() {
            let path = entry.path();
            if path.is_dir() {
                folders.push(path);
            } else if path.extension().is_some_and(|ext| ext == "wesl") {
                found.push(path);
            }
        }
    }
    found.sort();
    found
}

/// Runs `future` to its end. wgpu's native requests are ready at once.
pub fn block_on<F: Future>(future: F) -> F::Output {
    let mut future = std::pin::pin!(future);
    let mut context = std::task::Context::from_waker(std::task::Waker::noop());
    loop {
        if let std::task::Poll::Ready(out) = future.as_mut().poll(&mut context) {
            return out;
        }
        std::thread::yield_now();
    }
}
