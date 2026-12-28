//! The explosions' sheets of frames: burning gas, smoke and dust, simulated
//! and rendered by `tools/explosion_sheets` (its README says how).
//!
//! All sheets are layers of one array texture, eight by eight frames each.
//! A fire layer holds the square root of its light over `FIRE_PEAK`. A smoke
//! layer holds how brightly the smoke is lit from its right, its left and
//! above, all times its opacity, and its opacity in alpha.

use bevy::asset::{RenderAssetUsages, uuid_handle};
use bevy::image::{ImageAddressMode, ImageFilterMode, ImageSampler, ImageSamplerDescriptor};
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use bevy::tasks::{AsyncComputeTaskPool, Task, block_on, poll_once};

pub(super) const IMAGE: Handle<Image> = uuid_handle!("1f0c6d52-83ab-4b7e-a1d4-6e2f90b3c875");
const SIZE: u32 = 2048;
/// The smallest level keeps 8 texels for each frame.
const MIPS: u32 = 6;

/// A layer's colour, and its opacity as a picture of its own.
struct Layer {
    colour: &'static str,
    #[cfg(not(feature = "disk-shaders"))]
    pixels: (&'static [u8], &'static [u8]),
}

macro_rules! layer {
    ($name:literal) => {
        Layer {
            colour: $name,
            #[cfg(not(feature = "disk-shaders"))]
            pixels: (
                include_bytes!(concat!("../textures/", $name, "_colour.jpg")),
                include_bytes!(concat!("../textures/", $name, "_alpha.jpg")),
            ),
        }
    };
}

/// In the order of the `SHEET_*` numbers in explosion_volumetric.wesl.
const LAYERS: [Layer; 4] = [
    layer!("fireball_fire"),
    layer!("fireball_smoke"),
    layer!("burst_smoke"),
    layer!("puff_smoke"),
];

impl Layer {
    fn read(&self) -> Result<[Vec<u8>; 2], String> {
        #[cfg(not(feature = "disk-shaders"))]
        return Ok([self.pixels.0.to_vec(), self.pixels.1.to_vec()]);
        #[cfg(feature = "disk-shaders")]
        {
            let read = |kind: &str| {
                let path = format!(
                    "{}/textures/{}_{kind}.jpg",
                    env!("CARGO_MANIFEST_DIR"),
                    self.colour
                );
                std::fs::read(&path).map_err(|error| format!("{path}: {error}"))
            };
            Ok([read("colour")?, read("alpha")?])
        }
    }

    /// The layer's texels with its smaller levels behind them.
    fn decode(&self) -> Result<Vec<u8>, String> {
        let [colour, alpha] = self.read()?;
        let open = |bytes: &[u8]| {
            image::load_from_memory_with_format(bytes, image::ImageFormat::Jpeg)
                .map_err(|error| format!("{}: {error}", self.colour))
        };
        let (colour, alpha) = (open(&colour)?.into_rgb8(), open(&alpha)?.into_luma8());
        if colour.dimensions() != (SIZE, SIZE) || alpha.dimensions() != (SIZE, SIZE) {
            return Err(format!("{}: not {SIZE} texels wide", self.colour));
        }
        let mut level: Vec<u8> = colour
            .pixels()
            .zip(alpha.pixels())
            .flat_map(|(c, a)| [c[0], c[1], c[2], a[0]])
            .collect();
        let mut data = level.clone();
        let mut side = SIZE as usize;
        for _ in 1..MIPS {
            let half = side / 2;
            let mut next = Vec::with_capacity(half * half * 4);
            for y in 0..half {
                for x in 0..half {
                    let at = (y * 2 * side + x * 2) * 4;
                    for c in at..at + 4 {
                        let sum = [c, c + 4, c + side * 4, c + side * 4 + 4]
                            .map(|i| u32::from(level[i]))
                            .iter()
                            .sum::<u32>();
                        next.push(((sum + 2) / 4) as u8);
                    }
                }
            }
            data.extend_from_slice(&next);
            level = next;
            side = half;
        }
        Ok(data)
    }
}

fn image() -> Result<Image, String> {
    // One thread for each layer: a sheet takes about 50 ms to unpack.
    let layers = std::thread::scope(|scope| {
        LAYERS
            .each_ref()
            .map(|layer| scope.spawn(|| layer.decode()))
            .map(|thread| thread.join().unwrap_or_else(|_| Err("a panic".into())))
    });
    let mut data = Vec::new();
    for layer in layers {
        data.extend(layer?);
    }
    let mut image = Image::new_uninit(
        Extent3d {
            width: SIZE,
            height: SIZE,
            depth_or_array_layers: LAYERS.len() as u32,
        },
        TextureDimension::D2,
        TextureFormat::Rgba8Unorm,
        RenderAssetUsages::RENDER_WORLD,
    );
    image.data = Some(data);
    image.texture_descriptor.mip_level_count = MIPS;
    image.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
        address_mode_u: ImageAddressMode::ClampToEdge,
        address_mode_v: ImageAddressMode::ClampToEdge,
        mag_filter: ImageFilterMode::Linear,
        min_filter: ImageFilterMode::Linear,
        mipmap_filter: ImageFilterMode::Linear,
        ..default()
    });
    Ok(image)
}

#[derive(Resource)]
struct Unpacking(Task<Result<Image, String>>);

pub(super) fn build(app: &mut App) {
    app.add_systems(Startup, |mut commands: Commands| {
        let task = AsyncComputeTaskPool::get().spawn(async { image() });
        commands.insert_resource(Unpacking(task));
    })
    .add_systems(Update, unpacked.run_if(resource_exists::<Unpacking>));
}

fn unpacked(
    mut commands: Commands,
    mut task: ResMut<Unpacking>,
    mut images: ResMut<Assets<Image>>,
) {
    let Some(done) = block_on(poll_once(&mut task.0)) else {
        return;
    };
    match done {
        Ok(image) => {
            let _ = images.insert(&IMAGE, image);
        }
        Err(error) => error!("the explosions' sheets do not unpack: {error}"),
    }
    commands.remove_resource::<Unpacking>();
}
