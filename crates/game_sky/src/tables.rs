//! The tables of the calculated sky (`sky_tables.wesl`), in the order they
//! read each other: how much of the suns' light the air lets through, the
//! light it scattered more than once, the light from every way around the
//! eye, and that light pulled to the sky file's colours.
//!
//! Each is made again only when a number it depends on has changed. A sky
//! that stands still costs nothing here. A sun that moves makes the last two
//! again, about 49,000 texels each.

use std::num::NonZeroU64;

use bevy::prelude::*;
use bevy::render::extract_resource::{ExtractResource, ExtractResourcePlugin};
use bevy::render::render_asset::RenderAssets;
use bevy::render::render_resource::binding_types::{
    sampler, texture_2d, texture_storage_2d, uniform_buffer_sized,
};
use bevy::render::render_resource::encase::UniformBuffer as Encoded;
use bevy::render::render_resource::*;
use bevy::render::renderer::{RenderDevice, RenderQueue};
use bevy::render::texture::GpuImage;
use bevy::render::{Render, RenderApp, RenderSystems};
use kjk_game::sky_file::Sky;
use kjk_game::sky_now::{Sun, Suns};

use crate::{SHADERS, SKY_TABLE, SKY_TABLE_SIZE};

pub(crate) const THROUGH_SIZE: UVec2 = UVec2::new(256, 64);
const BOUNCED_SIZE: UVec2 = UVec2::new(32, 32);
const WORKGROUP: u32 = 8;
#[cfg(not(feature = "probes"))]
const TABLE_USES: TextureUsages =
    TextureUsages::STORAGE_BINDING.union(TextureUsages::TEXTURE_BINDING);
/// The probes read a table back.
#[cfg(feature = "probes")]
const TABLE_USES: TextureUsages = TextureUsages::STORAGE_BINDING
    .union(TextureUsages::TEXTURE_BINDING)
    .union(TextureUsages::COPY_SRC);

/// The numbers the tables are made from (`Air` in `sky_air.wesl`).
#[derive(Clone, Copy, Debug, Default, PartialEq, ShaderType)]
pub struct Air {
    gas: Vec4,
    dust: Vec4,
    dust_absorb: Vec4,
    ozone: Vec4,
    planet: Vec4,
    ground: Vec4,
    sun1_way: Vec4,
    sun1: Vec4,
    sun2_way: Vec4,
    sun2: Vec4,
    top: Vec4,
    horizon: Vec4,
    reach: Vec4,
    zenith: Vec4,
    zenith_from: Vec4,
    coarse: Vec4,
    high: Vec4,
    high_absorb: Vec4,
}

/// The Earth's air at the ground, per kilometre: what its gas scatters, what
/// its dust takes out, and what its ozone absorbs (Hillaire 2020, table 1).
const GAS: Vec3 = Vec3::new(5.802e-3, 13.558e-3, 33.1e-3);
const DUST: f32 = 4.44e-3;
const OZONE: Vec3 = Vec3::new(0.65e-3, 1.881e-3, 0.085e-3);

/// The suns as the air takes them, as white as the file asks for.
pub fn over_air(sky: &Sky, suns: &Suns) -> Suns {
    let whiter = |sun: Sun| {
        let grey = Vec3::splat(sun.colour.dot(Vec3::new(0.2126, 0.7152, 0.0722)));
        Sun {
            colour: sun.colour.lerp(grey, sky.air.white_suns as f32),
            ..sun
        }
    };
    Suns {
        first: suns.first.map(whiter),
        second: suns.second.map(whiter),
        curve: suns.curve,
    }
}

impl Air {
    pub fn of(sky: &Sky, suns: &Suns) -> Air {
        let vec = |numbers: [f64; 3]| Vec3::from_array(numbers.map(|n| n as f32));
        // The file's colours are stored levels, as everywhere in it.
        let linear = |numbers: [f64; 3]| vec(numbers).powf(kjk_game::stored_fill::GAMMA);
        let air = &sky.air;
        let dust = DUST * air.dust as f32;
        let dust_colour = vec(air.dust_colour);
        let high = DUST * air.high_dust as f32;
        let high_colour = vec(air.high_dust_colour);
        let [(sun1_way, sun1), (sun2_way, sun2)] = over_air(sky, suns).packed();
        let planet = air.planet_km as f32;
        Air {
            gas: (GAS * air.gas as f32 * vec(air.gas_colour)).extend(air.gas_height_km as f32),
            dust: (dust * dust_colour).extend(air.dust_height_km as f32),
            dust_absorb: (dust * (Vec3::ONE - dust_colour)).extend(air.dust_forward as f32),
            ozone: (OZONE * air.ozone as f32).extend(0.0),
            planet: Vec4::new(planet, planet + 100.0, 0.05, air.brightness as f32),
            ground: linear(sky.ground).extend(0.0),
            sun1_way,
            sun1: sun1.truncate().extend(0.0) * std::f32::consts::PI,
            sun2_way,
            sun2: sun2.truncate().extend(0.0) * std::f32::consts::PI,
            top: linear(sky.top.colour).extend(sky.top.strength as f32),
            horizon: linear(sky.horizon.colour).extend(sky.horizon.strength as f32),
            reach: Vec4::new(
                (sky.horizon_height_deg as f32).to_radians(),
                sky.top_reach as f32,
                (sky.ground_veil_deg as f32).to_radians(),
                0.0,
            ),
            zenith: linear(sky.zenith.colour).extend(sky.zenith.strength as f32),
            zenith_from: Vec4::new(
                (sky.zenith_from_deg as f32).to_radians(),
                (sky.zenith_full_deg as f32).to_radians(),
                0.0,
                0.0,
            ),
            coarse: Vec4::new(
                air.coarse_dust as f32,
                air.coarse_forward as f32,
                air.high_dust_forward as f32,
                0.0,
            ),
            high: (high * high_colour).extend(air.high_dust_height_km as f32),
            high_absorb: (high * (Vec3::ONE - high_colour)).extend(air.high_dust_depth_km as f32),
        }
    }

    /// What a metre of the air at the ground takes out of the light.
    pub fn lost_per_m(&self) -> Vec3 {
        (self.gas + self.dust + self.dust_absorb).truncate() * 1e-3
    }

    /// Whether the tables of the air alone differ, which hold no sun.
    fn other_air(&self, held: &Air) -> bool {
        let of = |air: &Air| {
            [
                air.gas,
                air.dust,
                air.dust_absorb,
                air.ozone,
                air.planet,
                air.ground,
                air.high,
                air.high_absorb,
            ]
        };
        of(self) != of(held)
    }

    fn other_suns(&self, held: &Air) -> bool {
        let of = |air: &Air| [air.sun1_way, air.sun1, air.sun2_way, air.sun2, air.coarse];
        of(self) != of(held)
    }
}

/// The sky to draw, or none.
#[derive(Resource, ExtractResource, Clone, Default, PartialEq)]
#[extract_app(bevy::render::RenderApp)]
pub struct Wanted(pub Option<Air>);

pub fn add(app: &mut App) {
    app.init_resource::<Wanted>()
        .add_plugins(ExtractResourcePlugin::<Wanted>::default());
    let Some(render_app) = app.get_sub_app_mut(RenderApp) else {
        return;
    };
    render_app.init_resource::<Made>().add_systems(
        Render,
        make.in_set(RenderSystems::PrepareBindGroups)
            .run_if(|wanted: Option<Res<Wanted>>| wanted.is_some_and(|wanted| wanted.0.is_some())),
    );
}

/// One table's pipeline, and its layout.
struct Step {
    layout: BindGroupLayoutDescriptor,
    pipeline: CachedComputePipelineId,
}

struct Tools {
    /// `through`, `bounced`, `view` and `mood`.
    steps: [Step; 4],
    uniform: Buffer,
    sampler: Sampler,
    through: TextureView,
    bounced: TextureView,
    view: TextureView,
}

#[derive(Resource, Default)]
pub(crate) struct Made {
    tools: Option<Tools>,
    /// What the tables were last made from, and for which image.
    held: Option<(Air, TextureViewId)>,
}

impl Made {
    /// Whether `image` holds the sky wanted. It holds nothing of use before
    /// the first tables are made, which waits for their pipelines.
    pub(crate) fn holds(&self, wanted: &Wanted, image: &GpuImage) -> bool {
        wanted.0.is_some() && self.held == wanted.0.map(|air| (air, image.texture_view.id()))
    }

    /// The first table, once the tables are made.
    #[cfg(feature = "probes")]
    pub(crate) fn through(&self) -> Option<&TextureView> {
        self.held.as_ref()?;
        self.tools.as_ref().map(|tools| &tools.through)
    }
}

fn tools(device: &RenderDevice, cache: &PipelineCache) -> Tools {
    let size = NonZeroU64::new(Air::min_size().get());
    let uniform = || uniform_buffer_sized(false, size);
    let out = || texture_storage_2d(TextureFormat::Rgba16Float, StorageTextureAccess::WriteOnly);
    let table = || texture_2d(TextureSampleType::Float { filterable: true });
    let filtering = || sampler(SamplerBindingType::Filtering);
    let stage = ShaderStages::COMPUTE;
    let step = |label: &'static str,
                def: &'static str,
                entry: &'static str,
                entries: &[BindGroupLayoutEntry]| {
        let layout = BindGroupLayoutDescriptor::new(label, entries);
        let pipeline = cache.queue_compute_pipeline(ComputePipelineDescriptor {
            label: Some(label.into()),
            layout: vec![layout.clone()],
            shader: SHADERS[1].handle(),
            shader_defs: vec![def.into()],
            entry_point: Some(entry.into()),
            ..default()
        });
        Step { layout, pipeline }
    };
    let texture = |label: &'static str, size: UVec2| {
        device
            .create_texture(&TextureDescriptor {
                label: Some(label),
                size: Extent3d {
                    width: size.x,
                    height: size.y,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: TextureDimension::D2,
                format: TextureFormat::Rgba16Float,
                usage: TABLE_USES,
                view_formats: &[],
            })
            .create_view(&TextureViewDescriptor::default())
    };
    Tools {
        steps: [
            step(
                "sky_through",
                "SKY_THROUGH",
                "through",
                &BindGroupLayoutEntries::sequential(stage, (uniform(), out())),
            ),
            step(
                "sky_bounced",
                "SKY_BOUNCED",
                "bounced",
                &BindGroupLayoutEntries::sequential(
                    stage,
                    (uniform(), out(), filtering(), table()),
                ),
            ),
            step(
                "sky_view",
                "SKY_VIEW",
                "view",
                &BindGroupLayoutEntries::sequential(
                    stage,
                    (uniform(), out(), filtering(), table(), table()),
                ),
            ),
            step(
                "sky_mood",
                "SKY_MOOD",
                "mood",
                &BindGroupLayoutEntries::sequential(stage, (uniform(), out(), table())),
            ),
        ],
        uniform: device.create_buffer(&BufferDescriptor {
            label: Some("sky_air"),
            size: Air::min_size().get(),
            usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        }),
        sampler: device.create_sampler(&SamplerDescriptor {
            label: Some("sky_tables"),
            mag_filter: FilterMode::Linear,
            min_filter: FilterMode::Linear,
            ..default()
        }),
        through: texture("sky_through", THROUGH_SIZE),
        bounced: texture("sky_bounced", BOUNCED_SIZE),
        view: texture("sky_view", SKY_TABLE_SIZE),
    }
}

/// Makes the tables that no longer hold the sky wanted.
pub(crate) fn make(
    wanted: Res<Wanted>,
    mut made: ResMut<Made>,
    images: Res<RenderAssets<GpuImage>>,
    cache: Res<PipelineCache>,
    device: Res<RenderDevice>,
    queue: Res<RenderQueue>,
) {
    let Some(air) = wanted.0 else { return };
    let Some(image) = images.get(&SKY_TABLE) else {
        return;
    };
    let made = &mut *made;
    let held = (made.held.as_ref())
        .filter(|(_, view)| *view == image.texture_view.id())
        .map(|(held, _)| *held);
    if held == Some(air) {
        return;
    }
    let tools = made.tools.get_or_insert_with(|| tools(&device, &cache));
    let mut pipelines = Vec::with_capacity(tools.steps.len());
    for step in &tools.steps {
        // Tried again next frame while one still compiles.
        let Some(pipeline) = cache.get_compute_pipeline(step.pipeline) else {
            return;
        };
        pipelines.push(pipeline);
    }
    let first = match &held {
        Some(held) if !air.other_air(held) => {
            if air.other_suns(held) {
                2
            } else {
                3
            }
        }
        _ => 0,
    };
    let mut bytes = Encoded::new(Vec::new());
    if bytes.write(&air).is_err() {
        return;
    }
    queue.write_buffer(&tools.uniform, 0, bytes.as_ref());
    let group = |index: usize, entries: &[BindGroupEntry]| {
        let layout = cache.get_bind_group_layout(&tools.steps[index].layout);
        device.create_bind_group("sky_tables", &layout, entries)
    };
    let uniform = || tools.uniform.as_entire_binding();
    let groups = [
        group(
            0,
            &BindGroupEntries::sequential((uniform(), &tools.through)),
        ),
        group(
            1,
            &BindGroupEntries::sequential((
                uniform(),
                &tools.bounced,
                &tools.sampler,
                &tools.through,
            )),
        ),
        group(
            2,
            &BindGroupEntries::sequential((
                uniform(),
                &tools.view,
                &tools.sampler,
                &tools.through,
                &tools.bounced,
            )),
        ),
        group(
            3,
            &BindGroupEntries::sequential((uniform(), &image.texture_view, &tools.view)),
        ),
    ];
    let sizes = [THROUGH_SIZE, BOUNCED_SIZE, SKY_TABLE_SIZE, SKY_TABLE_SIZE];
    let mut encoder = device.create_command_encoder(&CommandEncoderDescriptor {
        label: Some("sky_tables"),
    });
    for index in first..groups.len() {
        let mut pass = encoder.begin_compute_pass(&ComputePassDescriptor {
            label: Some("sky_tables"),
            timestamp_writes: None,
        });
        pass.set_pipeline(pipelines[index]);
        pass.set_bind_group(0, &groups[index], &[]);
        pass.dispatch_workgroups(
            sizes[index].x.div_ceil(WORKGROUP),
            sizes[index].y.div_ceil(WORKGROUP),
            1,
        );
    }
    queue.submit([encoder.finish()]);
    made.held = Some((air, image.texture_view.id()));
}
