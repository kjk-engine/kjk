//! The clouds of a calculated sky (`sky_file::clouds`, `docs/SKY.md`).
//!
//! The thick clouds are followed ray by ray into a round picture of the whole
//! sky, 1 of 64 pixels in each frame (`sky_cloud_make.wesl`). There are three
//! pictures: two are shown, one going over into the other, while the third is
//! made. The sky's shader moves them by the wind and by the way the eye went
//! since they were made (`sky_clouds.wesl`). The flat, high layer is worked
//! out for each pixel of sky.
//!
//! A map of the shade on the land is made beside the pictures in the same
//! way. The rooms, the people and the plants take it from `CLOUD_SHADE`. The
//! mean of that shade and the clouds' part of the sky's light come back from
//! the graphics card and go to `SkyNow::set_clouds`, slowly and in steps.
//!
//! An area without `[clouds]` runs none of this and has none of its pictures.

use std::num::NonZeroU64;
use std::sync::{Arc, Mutex, PoisonError};

use bevy::asset::{RenderAssetUsages, uuid_handle};
use bevy::image::{ImageAddressMode, ImageFilterMode, ImageSampler, ImageSamplerDescriptor};
use bevy::prelude::*;
use bevy::render::extract_resource::{ExtractResource, ExtractResourcePlugin};
use bevy::render::render_asset::RenderAssets;
use bevy::render::render_resource::binding_types::{
    sampler, storage_buffer_sized, texture_2d, texture_2d_array, texture_3d, texture_storage_2d,
    texture_storage_2d_array, texture_storage_3d, uniform_buffer_sized,
};
use bevy::render::render_resource::encase::UniformBuffer as Encoded;
use bevy::render::render_resource::encase::internal::WriteInto;
use bevy::render::render_resource::*;
use bevy::render::renderer::{RenderDevice, RenderQueue};
use bevy::render::texture::GpuImage;
use bevy::render::{Render, RenderApp, RenderSystems};
use kjk_game::cloud_shade::{CLOUD_SHADE, LAND_M, SIZE as LAND_SIZE};
use kjk_game::lifecycle_view::SceneCamera;
use kjk_game::live_env;
use kjk_game::pipelines::Compiled;
use kjk_game::scene::{RenderOrigin, to_game_world};
use kjk_game::sim_host::{PresentedSnapshot, view_ms};
use kjk_game::sky_file::Sky;
use kjk_game::sky_file::clouds::{Clouds, Kind, MOST_BANKS};
use kjk_game::sky_now::{self, SkyNow, SkySet, Suns, has_moved, share_up};

use crate::{SHADERS, SKY_TABLE};

/// The pictures of the thick clouds: how they answer the light, their other
/// answers, and how near they are.
pub const LIGHTS: Handle<Image> = uuid_handle!("b7c0a9d2-3a55-4a0e-8f60-51c7d6b0e2a1");
pub const MORES: Handle<Image> = uuid_handle!("2d5f8e17-90c4-4a7b-b1e8-7f3c0a6d9b42");
pub const NEAR: Handle<Image> = uuid_handle!("e40b6c73-1f28-4d95-a2c7-08d91e5b3f64");
/// The pattern of the flat layer.
pub const THIN: Handle<Image> = uuid_handle!("51a7d3f0-6b9e-4c12-95d4-c2e80f7a1b85");
/// The numbers of the clouds now (`CloudsNow` in `sky_clouds.wesl`).
pub const NOW: Handle<Image> = uuid_handle!("9c28e6b4-d701-4f3a-8b5e-3a64f0c9d7a6");

const PICTURE: u32 = 2048;
const NEAR_SIZE: u32 = 128;
const NOISE_SIZE: u32 = 128;
const MAP_SIZE: u32 = 1024;
const STORED: UVec3 = UVec3::new(256, 256, 16);
const NOW_TEXELS: u32 = 11;
const LAYERS: u32 = 3;
const WORKGROUP: u32 = 8;

/// A picture is made in this many frames, one pixel of each 8 by 8.
const FRAMES: u32 = 64;
/// The first picture, behind the loading screen: one pixel of each 4 by 4.
const FIRST_FRAMES: u32 = 16;

/// Whether the time jumped by more than the pictures can be moved over.
const JUMP_S: f64 = 20.0;

/// How long the clouds' shares take to follow, and in what steps they do. Each
/// step makes the game add the baked light up again.
const FOLLOW_S: f64 = 40.0;
const STEP: f32 = 0.02;

/// The clouds to draw, or none.
#[derive(Resource, ExtractResource, Clone, Default)]
#[extract_app(bevy::render::RenderApp)]
struct Wanted(Option<Shown>);

#[derive(Clone)]
struct Shown {
    /// The sky file, which has clouds.
    sky: Arc<Sky>,
    /// Counts the skies shown, so that no answer of an earlier one is taken.
    number: u64,
    moment: Moment,
    /// The way toward each sun (z up), with w 1 when there is one, and its
    /// light on the clouds.
    ways: [Vec4; 2],
    lights: [Vec3; 2],
    land: Vec3,
    /// How much faster than the game's time they drift (`pace`).
    pace: f64,
}

/// When and from where the clouds are seen.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Moment {
    seconds: f64,
    /// Kilometres east, north and up from the area's middle.
    eye: Vec3,
    /// Where the render space has its middle.
    middle: Vec2,
}

/// What the clouds let through, as the graphics card worked it out: the
/// number of the sky, the sky's high and low part and the mean shade.
#[derive(Resource, Clone, Default)]
struct Answered(Arc<Mutex<Option<Answer>>>);

type Answer = (u64, [f32; 8]);

pub fn add(app: &mut App) {
    let answered = Answered::default();
    app.init_resource::<Wanted>()
        .insert_resource(answered.clone())
        .add_plugins(ExtractResourcePlugin::<Wanted>::default())
        .add_systems(Update, let_through.after(SkySet));
    let Some(render_app) = app.get_sub_app_mut(RenderApp) else {
        return;
    };
    render_app
        .insert_resource(answered)
        .init_resource::<Made>()
        .add_systems(
            Render,
            make.after(crate::tables::make)
                .in_set(RenderSystems::PrepareBindGroups),
        );
}

fn picture(size: UVec2, layers: u32, format: TextureFormat, wraps: bool) -> Image {
    let mut image = Image::new_uninit(
        Extent3d {
            width: size.x,
            height: size.y,
            depth_or_array_layers: layers,
        },
        TextureDimension::D2,
        format,
        RenderAssetUsages::RENDER_WORLD,
    );
    image.texture_descriptor.usage = TextureUsages::TEXTURE_BINDING
        | TextureUsages::STORAGE_BINDING
        | TextureUsages::COPY_SRC
        | TextureUsages::COPY_DST;
    if layers > 1 {
        image.texture_view_descriptor = Some(TextureViewDescriptor {
            dimension: Some(TextureViewDimension::D2Array),
            ..default()
        });
    }
    let address = if wraps {
        ImageAddressMode::Repeat
    } else {
        ImageAddressMode::ClampToEdge
    };
    image.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
        address_mode_u: address,
        address_mode_v: address,
        mag_filter: ImageFilterMode::Linear,
        min_filter: ImageFilterMode::Linear,
        ..default()
    });
    image
}

/// Puts the pictures up while clouds are drawn, and takes them away.
pub fn pictures(images: &mut Assets<Image>, on: bool) {
    if on == images.contains(&LIGHTS) {
        return;
    }
    if !on {
        for handle in [LIGHTS, MORES, NEAR, THIN, NOW] {
            images.remove(&handle);
        }
        return;
    }
    let square = UVec2::splat;
    let float = TextureFormat::Rgba16Float;
    for (handle, image) in [
        (LIGHTS, picture(square(PICTURE), LAYERS, float, false)),
        (
            MORES,
            picture(square(PICTURE), LAYERS, TextureFormat::Rgba8Unorm, false),
        ),
        (NEAR, picture(square(NEAR_SIZE), LAYERS, float, false)),
        (THIN, picture(square(MAP_SIZE), 1, float, true)),
        (
            NOW,
            picture(
                UVec2::new(NOW_TEXELS, 1),
                1,
                TextureFormat::Rgba32Float,
                false,
            ),
        ),
    ] {
        let _ = images.insert(&handle, image);
    }
}

/// The seconds that the clouds have drifted: the shared time of the game, so
/// that every player of a session sees the same sky. `anim SECONDS` of the
/// console and `KJK_CLOUD_SECONDS` hold it, for pictures that are compared.
/// `KJK_CLOUD_SPEED` makes it run faster and `KJK_CLOUD_START` begins later, for
/// a look at how they move.
fn seconds(
    time: &Time,
    held: &console::AnimationTime,
    presented: Option<&PresentedSnapshot>,
) -> f64 {
    static HELD: live_env::Cached<Option<f64>> = live_env::Cached::new();
    if let Some(seconds) = (held.0.map(f64::from)).or(HELD.get(|| read("KJK_CLOUD_SECONDS"))) {
        return seconds;
    }
    let seconds = presented.map_or_else(
        || time.elapsed_secs_f64(),
        |presented| view_ms(&presented.0) / 1000.0,
    );
    static START: live_env::Cached<f64> = live_env::Cached::new();
    START.get(|| read("KJK_CLOUD_START").unwrap_or(0.0)) + seconds * pace()
}

fn read(key: &str) -> Option<f64> {
    live_env::var(key).and_then(|text| text.trim().parse().ok())
}

/// How much faster than the game's time the clouds drift.
fn pace() -> f64 {
    static PACE: live_env::Cached<f64> = live_env::Cached::new();
    PACE.get(|| read("KJK_CLOUD_SPEED").unwrap_or(1.0))
}

/// Says which clouds are drawn now, from where and when.
#[allow(clippy::too_many_arguments)]
#[derive(bevy::ecs::system::SystemParam)]
pub struct Follow<'w, 's> {
    wanted: ResMut<'w, Wanted>,
    images: ResMut<'w, Assets<Image>>,
    time: Res<'w, Time>,
    held: Res<'w, console::AnimationTime>,
    presented: Option<Res<'w, PresentedSnapshot>>,
    origin: Option<Res<'w, RenderOrigin>>,
    eyes: Query<'w, 's, &'static GlobalTransform, SceneCamera>,
}

impl Follow<'_, '_> {
    /// Whether clouds are drawn.
    pub fn show(&mut self, sky: Option<(&Arc<Sky>, &Suns)>) -> bool {
        let sky = sky.and_then(|(sky, suns)| Some((sky, suns, sky.clouds.as_ref()?)));
        pictures(&mut self.images, sky.is_some());
        let Some((sky, suns, clouds)) = sky else {
            if self.wanted.0.is_some() {
                self.wanted.0 = None;
            }
            return false;
        };
        let game = |place: Vec3| to_game_world(place, self.origin.as_deref()) / 1000.0;
        let eye = (self.eyes.iter().next()).map_or(Vec3::ZERO, |eye| game(eye.translation()));
        let packed = [suns.first, suns.second];
        // A sun that has just set still lights the clouds over the land.
        let light = |sun: sky_now::Sun| sun.colour * share_up(sun.way.y + 0.03);
        let linear = |stored: [f64; 3]| {
            Vec3::from_array(stored.map(|part| part as f32)).powf(kjk_game::stored_fill::GAMMA)
        };
        let fallen: Vec3 = (packed.iter().flatten())
            .map(|sun| light(*sun) * sun.way.y.max(0.0))
            .sum();
        let shown = Shown {
            sky: sky.clone(),
            number: match &self.wanted.0 {
                Some(before) if Arc::ptr_eq(&before.sky, sky) => before.number,
                Some(before) => before.number + 1,
                None => self.time.elapsed().as_nanos() as u64,
            },
            moment: Moment {
                seconds: seconds(&self.time, &self.held, self.presented.as_deref()),
                eye,
                middle: game(Vec3::ZERO).truncate(),
            },
            ways: packed.map(|sun| {
                sun.map_or(Vec4::ZERO, |sun| {
                    let way = sun.way.normalize_or_zero();
                    Vec4::new(way.x, -way.z, way.y, 1.0)
                })
            }),
            lights: [0, 1].map(|index: usize| {
                packed[index].map_or(Vec3::ZERO, |sun| {
                    clouds.sunlight(light(sun), index == 0) * std::f32::consts::PI
                })
            }),
            land: linear(sky.ground) * (fallen + sky.soft_light.map_or(Vec3::ZERO, linear)),
            pace: pace(),
        };
        self.wanted.0 = Some(shown);
        true
    }
}

/// What the clouds make of the sky's light on the land. `seen` is the light of
/// the sky with its clouds against the clear sky's brightness, `cover` the
/// share of the sky they take, and `soft` the light that the file gives the
/// clear sky on the land. It gets brighter or darker as the sky does. Its hue
/// goes to the cloudy sky's as far as clouds cover the sky. The ratio of the
/// two skies in each colour would not do: a deep blue sky has hardly any red,
/// and one white cloud would make the land's light red.
fn sky_share(seen: Vec3, cover: f32, soft: Option<Vec3>) -> Vec3 {
    let luma = |colour: Vec3| colour.dot(Vec3::new(0.2126, 0.7152, 0.0722)).max(1e-6);
    let bright = luma(seen);
    let hue = soft.map_or(Vec3::ONE, |soft| {
        (seen / bright) / (soft / luma(soft)).max(Vec3::splat(1e-3))
    });
    Vec3::ONE.lerp(hue, cover.clamp(0.0, 1.0)) * bright
}

/// Hands what the clouds let through to the owner of the light, slowly and in
/// steps. The first answer of an area is taken at once.
fn let_through(
    wanted: Res<Wanted>,
    answered: Res<Answered>,
    mut sky: ResMut<SkyNow>,
    mut held: Local<Option<(u64, f64, [f32; 7])>>,
) {
    let Some(shown) = &wanted.0 else {
        if held.take().is_some() {
            sky.set_clouds(sky_now::Clouds::default());
        }
        return;
    };
    let latest = *answered.0.lock().unwrap_or_else(PoisonError::into_inner);
    let Some((_, now)) = latest.filter(|(number, _)| *number == shown.number) else {
        return;
    };
    let soft = shown.sky.soft_light.map(|soft| {
        Vec3::from_array(soft.map(|part| part as f32)).powf(kjk_game::stored_fill::GAMMA)
    });
    let [high, low] =
        [&now[..3], &now[4..7]].map(|seen| sky_share(Vec3::from_slice(seen), now[7], soft));
    let wanted = [high.x, high.y, high.z, low.x, low.y, low.z, now[3]].map(|share| {
        if share.is_finite() {
            share.clamp(0.0, 2.0)
        } else {
            1.0
        }
    });
    let seconds = shown.moment.seconds;
    let shares = |parts: [f32; 7]| sky_now::Clouds {
        sky_high: Vec3::new(parts[0], parts[1], parts[2]),
        sky_low: Vec3::new(parts[3], parts[4], parts[5]),
        bounced: parts[6],
    };
    let first = (held.as_ref()).is_none_or(|(number, _, _)| *number != shown.number);
    let next = match &*held {
        Some((_, before, parts)) if !first => {
            let step = 1.0 - (-(seconds - before).abs() / FOLLOW_S).exp();
            std::array::from_fn(|i| parts[i] + (wanted[i] - parts[i]) * step as f32)
        }
        _ => wanted,
    };
    *held = Some((shown.number, seconds, next));
    let given = sky.clouds();
    let shown = [
        given.sky_high.x,
        given.sky_high.y,
        given.sky_high.z,
        given.sky_low.x,
        given.sky_low.y,
        given.sky_low.z,
        given.bounced,
    ];
    if first || (shown.iter().zip(&next)).any(|(a, b)| (a - b).abs() >= STEP) {
        debug!("the clouds let through {next:.2?} of the light, on the way to {wanted:.2?}");
        sky.set_clouds(shares(next));
    }
}

/// `Make` in `sky_cloud_make.wesl`.
#[derive(Clone, Debug, ShaderType)]
struct Make {
    here: Vec4,
    pixel: Vec4,
    sun1: Vec4,
    sun2: Vec4,
    drift: Vec4,
    fine: Vec4,
    body: Vec4,
    bumps: Vec4,
    along: Vec4,
    form: Vec4,
    look: Vec4,
    thin: Vec4,
    thin_more: Vec4,
    banks: [Vec4; 2 * MOST_BANKS],
}

/// `CloudsNow` in `sky_clouds.wesl`.
#[derive(Clone, Copy, Debug, Default, ShaderType)]
struct Now {
    sun1_way: Vec4,
    sun2_way: Vec4,
    sun1: Vec4,
    sun2: Vec4,
    land: Vec4,
    sky: Vec4,
    high: Vec4,
    gone1: Vec4,
    gone2: Vec4,
    thin: Vec4,
    air: Vec4,
}

impl Make {
    fn of(clouds: &Clouds, ways: [Vec4; 2], moment: &Moment) -> Make {
        let km = |metres: f64| (metres / 1000.0) as f32;
        let drift = clouds.drift(moment.seconds);
        let wind = Vec2::from_array(clouds.wind.map(|part| part as f32));
        let wind = wind.try_normalize().unwrap_or(Vec2::X);
        let mut banks = [Vec4::ZERO; 2 * MOST_BANKS];
        for (rows, bank) in banks.as_chunks_mut::<2>().0.iter_mut().zip(&clouds.banks) {
            rows[0] = Vec4::new(
                bank.bearing_deg as f32,
                0.5 * bank.wide_deg as f32,
                km(bank.distance_m),
                0.5 * km(bank.deep_m),
            );
            rows[1] = Vec4::new(km(bank.height_m), bank.density as f32, 0.0, 0.0);
        }
        let thin = clouds.thin;
        Make {
            here: moment.eye.truncate().extend(1.0).extend(0.0),
            pixel: Vec4::ZERO,
            sun1: ways[0],
            sun2: ways[1],
            drift: Vec4::new(drift.map_km.x, drift.map_km.y, drift.bumps.x, drift.bumps.y),
            fine: Vec4::new(drift.fine.x, drift.fine.y, 0.0, 0.0),
            body: Vec4::new(
                km(clouds.base_m),
                km(clouds.height_m),
                clouds.thickness() as f32,
                km(clouds.edge_m),
            ),
            bumps: Vec4::new(
                km(clouds.bumps_m),
                km(clouds.base_bumps_m),
                km(clouds.bump_size_m),
                km(clouds.fine_size_m),
            ),
            along: Vec4::new(clouds.stretch as f32, wind.x, wind.y, km(clouds.repeat_m)),
            form: Vec4::new(
                match clouds.kind {
                    Kind::Banks => 0.0,
                    Kind::Heaps => 1.0,
                    Kind::Blanket => 2.0,
                    Kind::Storm => 3.0,
                },
                clouds.cover as f32,
                // The first seed keeps the patterns' own numbers.
                clouds.seed.wrapping_sub(1).min(1_000_000) as f32,
                clouds.banks.len() as f32,
            ),
            look: Vec4::new(
                clouds.detail as f32,
                clouds.base_light as f32,
                km(clouds.haze_m),
                clouds.shade as f32,
            ),
            thin: thin_place(clouds, moment),
            thin_more: thin.map_or(Vec4::ZERO, |thin| {
                Vec4::new(
                    thin.amount as f32,
                    km(thin.height_m),
                    thin.fill as f32,
                    thin.broad as f32,
                )
            }),
            banks,
        }
    }
}

/// `CloudsNow::thin`.
fn thin_place(clouds: &Clouds, moment: &Moment) -> Vec4 {
    let drift = clouds.drift(moment.seconds).thin;
    clouds.thin.map_or(Vec4::new(0.0, 0.0, 1.0, 0.0), |thin| {
        Vec4::new(
            drift.x,
            drift.y,
            (thin.repeat_m() / 1000.0) as f32,
            (thin.streak_deg as f32).to_radians(),
        )
    })
}

/// How far a cloud has come from `made` to `now` as the wind carries it.
fn blown(clouds: &Clouds, made: &Moment, now: &Moment) -> Vec2 {
    let seconds = now.seconds - made.seconds;
    Vec2::from_array(clouds.wind.map(|part| (part * seconds / 1000.0) as f32))
}

/// The place of part `step` of a picture among its pixels, spread so that
/// neighbouring parts are far apart. `side` is 8 or 4.
fn spread(step: u32, side: u32) -> UVec2 {
    let bits = side.ilog2();
    let mut place = UVec2::ZERO;
    for bit in 0..bits {
        let (low, high) = ((step >> (2 * bit)) & 1, (step >> (2 * bit + 1)) & 1);
        place.x |= low << (bits - 1 - bit);
        place.y |= (low ^ high) << (bits - 1 - bit);
    }
    place
}

/// One pass: its layout and its pipeline.
struct Pass {
    label: &'static str,
    layout: BindGroupLayoutDescriptor,
    pipeline: CachedComputePipelineId,
}

struct Tools {
    noise: Pass,
    threads: Pass,
    thin: Pass,
    map: Pass,
    store: Pass,
    picture: Pass,
    near: Pass,
    land: Pass,
    shade: Pass,
    gather: Pass,
    /// The numbers of the stored shade and the patterns, of the picture, and
    /// of the shade on the land.
    making: [Buffer; 3],
    now: Buffer,
    moved: Buffer,
    shares: Buffer,
    wrapping: Sampler,
    clamping: Sampler,
    noise_tex: TextureView,
    map_tex: TextureView,
    stored_tex: TextureView,
    land_tex: Texture,
    land_view: TextureView,
}

/// What of the clouds is made.
#[derive(Resource, Default)]
struct Made {
    /// The pipelines and the pictures that nothing else reads, while clouds
    /// are drawn.
    tools: Option<Tools>,
    noise: bool,
    /// The clouds the patterns were made for, and in which picture.
    patterns: Option<(Clouds, TextureViewId)>,
    /// What the pictures were made for.
    held: Option<Pictures>,
    frame: u32,
    /// Whether `CLOUD_SHADE` holds a shade.
    shaded: bool,
}

#[derive(Clone)]
struct Pictures {
    number: u64,
    ways: [Vec4; 2],
    /// The moment of each layer.
    moments: [Moment; LAYERS as usize],
    /// The older one of the two that are shown. The newer one is the next, and
    /// the one after it is being made.
    older: u32,
    step: u32,
    /// Whether all pictures are still to be made, and whether any is there.
    first: bool,
    ready: bool,
}

fn stage() -> ShaderStages {
    ShaderStages::COMPUTE
}

fn tools(device: &RenderDevice, cache: &PipelineCache) -> Tools {
    let make_size = NonZeroU64::new(Make::min_size().get());
    let now_size = NonZeroU64::new(Now::min_size().get());
    let float = TextureSampleType::Float { filterable: true };
    let write = StorageTextureAccess::WriteOnly;
    let half = TextureFormat::Rgba16Float;
    let entry = |binding: u32, own: BindGroupLayoutEntryBuilder| own.build(binding, stage());
    // The bindings, by their number in the shader.
    let known = |binding: u32| match binding {
        0 => entry(0, uniform_buffer_sized(false, make_size)),
        1 | 2 => entry(binding, sampler(SamplerBindingType::Filtering)),
        3 | 5 => entry(binding, texture_3d(float)),
        4 | 6 | 7 | 12 | 13 => entry(binding, texture_2d(float)),
        8..=11 => entry(binding, texture_2d_array(float)),
        14 => entry(14, uniform_buffer_sized(false, now_size)),
        15 => entry(15, uniform_buffer_sized(false, NonZeroU64::new(16))),
        20 => entry(20, texture_storage_3d(TextureFormat::Rgba8Unorm, write)),
        21 => entry(21, texture_storage_2d(half, write)),
        22 => entry(22, texture_storage_3d(half, write)),
        23 | 25 => entry(binding, texture_storage_2d_array(half, write)),
        24 => entry(
            24,
            texture_storage_2d_array(TextureFormat::Rgba8Unorm, write),
        ),
        26 => entry(26, texture_storage_2d(TextureFormat::Rgba32Float, write)),
        _ => entry(27, storage_buffer_sized(false, NonZeroU64::new(32))),
    };
    let pass = |label: &'static str, name: &'static str, bindings: &[u32]| {
        let entries: Vec<_> = bindings.iter().map(|binding| known(*binding)).collect();
        let layout = BindGroupLayoutDescriptor::new(label, &entries);
        let pipeline = cache.queue_compute_pipeline(ComputePipelineDescriptor {
            label: Some(label.into()),
            layout: vec![layout.clone()],
            shader: SHADERS[crate::CLOUD_MAKE].handle(),
            entry_point: Some(name.into()),
            ..default()
        });
        Pass {
            label,
            layout,
            pipeline,
        }
    };
    let texture = |label: &'static str, size: UVec3, dimension, format| {
        device.create_texture(&TextureDescriptor {
            label: Some(label),
            size: Extent3d {
                width: size.x,
                height: size.y,
                depth_or_array_layers: size.z,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension,
            format,
            usage: TextureUsages::STORAGE_BINDING
                | TextureUsages::TEXTURE_BINDING
                | TextureUsages::COPY_SRC
                | TextureUsages::COPY_DST,
            view_formats: &[],
        })
    };
    let uniform = |label: &'static str, size: u64| {
        device.create_buffer(&BufferDescriptor {
            label: Some(label),
            size,
            usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    };
    let sampler = |label: &'static str, mode: AddressMode| {
        device.create_sampler(&SamplerDescriptor {
            label: Some(label),
            address_mode_u: mode,
            address_mode_v: mode,
            address_mode_w: mode,
            mag_filter: FilterMode::Linear,
            min_filter: FilterMode::Linear,
            ..default()
        })
    };
    let (flat, deep) = (TextureDimension::D2, TextureDimension::D3);
    let land_tex = texture(
        "cloud_land",
        UVec3::new(LAND_SIZE, LAND_SIZE, LAYERS),
        flat,
        half,
    );
    let view = |texture: Texture| texture.create_view(&TextureViewDescriptor::default());
    Tools {
        noise: pass("cloud_noise", "noise", &[20]),
        threads: pass("cloud_threads", "threads", &[0, 21]),
        thin: pass("cloud_thin", "thin", &[0, 1, 6, 21]),
        map: pass("cloud_map", "map", &[0, 21]),
        store: pass("cloud_store", "store", &[0, 1, 3, 4, 22]),
        picture: pass("cloud_picture", "picture", &[0, 1, 3, 4, 5, 23, 24]),
        near: pass("cloud_near", "near", &[0, 8, 9, 25]),
        land: pass("cloud_land", "land", &[0, 1, 3, 4, 7, 25]),
        shade: pass("cloud_shade", "shade", &[2, 11, 14, 15, 21]),
        gather: pass(
            "cloud_gather",
            "gather",
            &[1, 2, 7, 8, 9, 10, 12, 13, 14, 26, 27],
        ),
        making: ["cloud_patterns", "cloud_picture", "cloud_land"]
            .map(|label| uniform(label, Make::min_size().get())),
        now: uniform("cloud_now", Now::min_size().get()),
        moved: uniform("cloud_moved", 16),
        shares: device.create_buffer(&BufferDescriptor {
            label: Some("cloud_shares"),
            size: 32,
            usage: BufferUsages::STORAGE | BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        }),
        wrapping: sampler("cloud_wrapping", AddressMode::Repeat),
        clamping: sampler("cloud_clamping", AddressMode::ClampToEdge),
        noise_tex: view(texture(
            "cloud_noise",
            UVec3::splat(NOISE_SIZE),
            deep,
            TextureFormat::Rgba8Unorm,
        )),
        map_tex: view(texture(
            "cloud_map",
            UVec3::new(MAP_SIZE, MAP_SIZE, 1),
            flat,
            half,
        )),
        stored_tex: view(texture("cloud_stored", STORED, deep, half)),
        land_view: land_tex.create_view(&TextureViewDescriptor {
            dimension: Some(TextureViewDimension::D2Array),
            ..default()
        }),
        land_tex,
    }
}

fn write<T: ShaderType + WriteInto>(queue: &RenderQueue, buffer: &Buffer, value: &T) {
    let mut bytes = Encoded::new(Vec::new());
    if bytes.write(value).is_ok() {
        queue.write_buffer(buffer, 0, bytes.as_ref());
    }
}

/// Fills the shade on the land with full light.
fn no_shade(queue: &RenderQueue, image: &GpuImage) {
    // 1.0 as a half float.
    let lit: Vec<u8> = [0x00u8, 0x3c].repeat((LAND_SIZE * LAND_SIZE * 4) as usize);
    queue.write_texture(
        image.texture.as_image_copy(),
        &lit,
        TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(LAND_SIZE * 8),
            rows_per_image: None,
        },
        image.texture_descriptor.size,
    );
}

/// Makes this frame's part of the clouds.
#[allow(clippy::too_many_arguments)]
fn make(
    wanted: Option<Res<Wanted>>,
    (sky_wanted, sky_made): (Res<crate::tables::Wanted>, Res<crate::tables::Made>),
    mut made: ResMut<Made>,
    images: Res<RenderAssets<GpuImage>>,
    compiled: Res<Compiled>,
    cache: Res<PipelineCache>,
    answered: Res<Answered>,
    device: Res<RenderDevice>,
    queue: Res<RenderQueue>,
) {
    let made = &mut *made;
    let Some(shown) = wanted.as_ref().and_then(|wanted| wanted.0.as_ref()) else {
        if made.shaded
            && let Some(shade) = images.get(&CLOUD_SHADE)
        {
            no_shade(&queue, shade);
        }
        if made.tools.is_some() {
            *made = Made::default();
        }
        return;
    };
    let Some(clouds) = &shown.sky.clouds else {
        return;
    };
    let image = |handle: &Handle<Image>| images.get(handle);
    let (Some(lights), Some(mores), Some(near), Some(thin), Some(now), Some(sky), Some(shade)) = (
        image(&LIGHTS),
        image(&MORES),
        image(&NEAR),
        image(&THIN),
        image(&NOW),
        image(&SKY_TABLE),
        image(&CLOUD_SHADE),
    ) else {
        compiled.wait();
        return;
    };
    let tools = made.tools.get_or_insert_with(|| tools(&device, &cache));
    let passes = [
        &tools.noise,
        &tools.threads,
        &tools.thin,
        &tools.map,
        &tools.store,
        &tools.picture,
        &tools.near,
        &tools.land,
        &tools.shade,
        &tools.gather,
    ];
    let pipelines: Vec<_> = (passes.iter())
        .map(|pass| compiled.compute(&cache, pass.pipeline))
        .collect();
    if pipelines.iter().any(Option::is_none) {
        return;
    }
    made.frame = made.frame.wrapping_add(1);

    let mut encoder = device.create_command_encoder(&CommandEncoderDescriptor {
        label: Some("clouds"),
    });
    // Runs the pass at `index` of `passes` with `entries`, each with its
    // number in the shader.
    let run = |encoder: &mut CommandEncoder,
               index: usize,
               entries: Vec<(u32, BindingResource)>,
               groups: UVec3| {
        let Some(pipeline) = pipelines[index] else {
            return;
        };
        let entries: Vec<_> = (entries.into_iter())
            .map(|(binding, resource)| BindGroupEntry { binding, resource })
            .collect();
        let layout = cache.get_bind_group_layout(&passes[index].layout);
        let group = device.create_bind_group(passes[index].label, &layout, &entries);
        let mut pass = encoder.begin_compute_pass(&ComputePassDescriptor {
            label: Some(passes[index].label),
            timestamp_writes: None,
        });
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, &group, &[]);
        pass.dispatch_workgroups(groups.x, groups.y, groups.z);
    };
    let texture = |view| BindingResource::TextureView(view);
    let flat = |size: u32| UVec3::new(size.div_ceil(WORKGROUP), size.div_ceil(WORKGROUP), 1);
    let wrapping = || (1, BindingResource::Sampler(&tools.wrapping));
    let clamping = || (2, BindingResource::Sampler(&tools.clamping));
    let shape = || [(3, texture(&tools.noise_tex)), (4, texture(&tools.map_tex))];

    let threads: TextureView;
    let mut base = Make::of(clouds, shown.ways, &shown.moment);
    let new_shapes = (made.patterns.as_ref())
        .is_none_or(|(held, view)| held != clouds || *view != thin.texture_view.id());
    let moved = |a: Vec4, b: Vec4| {
        let way = |sun: Vec4| (sun.w > 0.5).then(|| sun.truncate());
        has_moved(way(a), way(b), 2.0)
    };
    let jumped = made.held.as_ref().is_none_or(|held| {
        let newest = &held.moments
            [((held.older + if held.step > 0 || held.first { 2 } else { 1 }) % LAYERS) as usize];
        held.number != shown.number
            || (0..2).any(|sun| moved(held.ways[sun], shown.ways[sun]))
            || (newest.seconds - shown.moment.seconds).abs() > JUMP_S * shown.pace.max(1.0)
    });
    if new_shapes || jumped {
        let before = made.held.take();
        let same = before.filter(|held| held.ready && held.number == shown.number);
        made.held = Some(Pictures {
            number: shown.number,
            ways: shown.ways,
            moments: same.as_ref().map_or([shown.moment; 3], |held| held.moments),
            older: same.as_ref().map_or(0, |held| held.older),
            step: 0,
            first: true,
            ready: same.is_some(),
        });
    }
    let Some(held) = made.held.as_mut() else {
        return;
    };

    let everything = held.first && held.step == 0;
    let one_layer = made.frame.is_multiple_of(8);
    if !everything {
        base.pixel.z = ((made.frame / 8) % STORED.z) as f32;
    }
    write(&queue, &tools.making[0], &base);
    let making = |index: usize| (0, tools.making[index].as_entire_binding());
    if !made.noise {
        let groups = UVec3::splat(NOISE_SIZE.div_ceil(4));
        run(
            &mut encoder,
            0,
            vec![(20, texture(&tools.noise_tex))],
            groups,
        );
        made.noise = true;
    }
    if new_shapes {
        threads = device
            .create_texture(&TextureDescriptor {
                label: Some("cloud_threads"),
                size: thin.texture_descriptor.size,
                mip_level_count: 1,
                sample_count: 1,
                dimension: TextureDimension::D2,
                format: TextureFormat::Rgba16Float,
                usage: TextureUsages::STORAGE_BINDING | TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            })
            .create_view(&TextureViewDescriptor::default());
        run(
            &mut encoder,
            1,
            vec![making(0), (21, texture(&threads))],
            flat(MAP_SIZE),
        );
        run(
            &mut encoder,
            2,
            vec![
                making(0),
                wrapping(),
                (6, texture(&threads)),
                (21, texture(&thin.texture_view)),
            ],
            flat(MAP_SIZE),
        );
        run(
            &mut encoder,
            3,
            vec![making(0), (21, texture(&tools.map_tex))],
            flat(MAP_SIZE),
        );
        made.patterns = Some((clouds.clone(), thin.texture_view.id()));
    }

    // Nothing is made while all three pictures show this very moment.
    let still = !held.first
        && held.step == 0
        && held.ways == shown.ways
        && held.moments.iter().all(|moment| *moment == shown.moment);
    if everything || (one_layer && !still) {
        let mut entries = vec![making(0), wrapping(), (22, texture(&tools.stored_tex))];
        entries.extend(shape());
        let groups = UVec3::new(
            STORED.x.div_ceil(WORKGROUP),
            STORED.y.div_ceil(WORKGROUP),
            if everything { STORED.z } else { 1 },
        );
        run(&mut encoder, 4, entries, groups);
    }

    let new = (held.older + 2) % LAYERS;
    if !still {
        if held.step == 0 {
            held.moments[new as usize] = shown.moment;
            held.ways = shown.ways;
        }
        let (side, frames) = if held.first {
            (4, FIRST_FRAMES)
        } else {
            (8, FRAMES)
        };
        let moment = held.moments[new as usize];
        let place = spread(held.step, side).as_vec2();
        let mut part = Make::of(clouds, held.ways, &moment);
        part.here.z = side as f32;
        part.here.w = new as f32;
        part.pixel = place.extend(0.0).extend(0.0);
        write(&queue, &tools.making[1], &part);
        part.here.x = moment.middle.x;
        part.here.y = moment.middle.y;
        write(&queue, &tools.making[2], &part);
        let mut entries = vec![
            making(1),
            wrapping(),
            (5, texture(&tools.stored_tex)),
            (23, texture(&lights.texture_view)),
            (24, texture(&mores.texture_view)),
        ];
        entries.extend(shape());
        run(&mut encoder, 5, entries, flat(PICTURE / side));
        let mut entries = vec![
            making(2),
            wrapping(),
            (7, texture(&thin.texture_view)),
            (25, texture(&tools.land_view)),
        ];
        entries.extend(shape());
        run(&mut encoder, 7, entries, flat(LAND_SIZE / side));
        held.step += 1;
        if held.step == frames {
            let entries = vec![
                making(1),
                (8, texture(&lights.texture_view)),
                (9, texture(&mores.texture_view)),
                (25, texture(&near.texture_view)),
            ];
            run(&mut encoder, 6, entries, flat(NEAR_SIZE));
            held.step = 0;
            if held.first {
                for (texture, size) in [
                    (&lights.texture, PICTURE),
                    (&mores.texture, PICTURE),
                    (&near.texture, NEAR_SIZE),
                    (&tools.land_tex, LAND_SIZE),
                ] {
                    for layer in (0..LAYERS).filter(|layer| *layer != new) {
                        let at = |layer: u32| TexelCopyTextureInfo {
                            texture: &**texture,
                            mip_level: 0,
                            origin: Origin3d {
                                x: 0,
                                y: 0,
                                z: layer,
                            },
                            aspect: TextureAspect::All,
                        };
                        encoder.copy_texture_to_texture(
                            at(new),
                            at(layer),
                            Extent3d {
                                width: size,
                                height: size,
                                depth_or_array_layers: 1,
                            },
                        );
                    }
                }
                held.moments = [moment; 3];
                held.first = false;
                held.ready = true;
            } else {
                held.older = (held.older + 1) % LAYERS;
            }
        }
    }
    // The light is measured against the sky, so a sky that is not drawn yet
    // would give a wrong first answer, which the area's light then follows.
    let sky_drawn = sky_made.holds(&sky_wanted, sky);
    if !held.ready || !sky_drawn {
        compiled.wait();
    }

    let (one, two) = (held.older, (held.older + 1) % LAYERS);
    let blend = if held.first {
        1.0
    } else {
        held.step as f32 / FRAMES as f32
    };
    let gone = |layer: u32| {
        let then = &held.moments[layer as usize];
        let walked = shown.moment.eye - then.eye;
        blown(clouds, then, &shown.moment).extend(0.0) - walked
    };
    let over_land = |layer: u32| {
        let then = &held.moments[layer as usize];
        blown(clouds, then, &shown.moment) - (shown.moment.middle - then.middle)
    };
    let (amount, height, side) = clouds.thin.map_or((0.0, 1.0, 0.0), |thin| {
        (
            thin.amount as f32,
            (thin.height_m / 1000.0) as f32,
            thin.sun_side as f32,
        )
    });
    let soft = clouds.soft_light as f32;
    // The shader puts the sky's mean light in the place of `soft`.
    let given = Now {
        sun1_way: shown.ways[0],
        sun2_way: shown.ways[1],
        sun1: shown.lights[0].extend(one as f32),
        sun2: shown.lights[1].extend(two as f32),
        land: (shown.land * soft).extend(blend),
        sky: Vec4::new(soft, 0.0, 0.0, amount),
        high: Vec4::new(0.0, 0.0, 0.0, height),
        gone1: gone(one).extend(shown.moment.eye.x),
        gone2: gone(two).extend(shown.moment.eye.y),
        thin: thin_place(clouds, &shown.moment),
        air: Vec4::new(
            if held.ready {
                (clouds.haze_m / 1000.0) as f32
            } else {
                0.0
            },
            side,
            0.0,
            0.0,
        ),
    };
    write(&queue, &tools.now, &given);
    let (first, second) = (over_land(one), over_land(two));
    write(
        &queue,
        &tools.moved,
        &Vec4::new(first.x, first.y, second.x, second.y),
    );
    let numbers = || (14, tools.now.as_entire_binding());
    if held.ready {
        run(
            &mut encoder,
            8,
            vec![
                clamping(),
                (11, texture(&tools.land_view)),
                numbers(),
                (15, tools.moved.as_entire_binding()),
                (21, texture(&shade.texture_view)),
            ],
            flat(LAND_SIZE),
        );
        made.shaded = true;
    } else if !made.shaded {
        no_shade(&queue, shade);
        made.shaded = true;
    }
    run(
        &mut encoder,
        9,
        vec![
            wrapping(),
            clamping(),
            (7, texture(&thin.texture_view)),
            (8, texture(&lights.texture_view)),
            (9, texture(&mores.texture_view)),
            (10, texture(&near.texture_view)),
            (12, texture(&sky.texture_view)),
            (13, texture(&shade.texture_view)),
            numbers(),
            (26, texture(&now.texture_view)),
            (27, tools.shares.as_entire_binding()),
        ],
        UVec3::ONE,
    );
    // The answers come back a few times a second.
    let read = (held.ready && sky_drawn && made.frame.is_multiple_of(16)).then(|| {
        let buffer = device.create_buffer(&BufferDescriptor {
            label: Some("cloud_shares_read"),
            size: 32,
            usage: BufferUsages::MAP_READ | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        encoder.copy_buffer_to_buffer(&tools.shares, 0, &buffer, 0, 32);
        buffer
    });
    queue.submit([encoder.finish()]);
    if let Some(buffer) = read {
        let (answered, number) = (answered.clone(), shown.number);
        let mapped = buffer.clone();
        buffer.slice(..).map_async(MapMode::Read, move |result| {
            if result.is_err() {
                return;
            }
            let Ok(bytes) = mapped.slice(..).get_mapped_range() else {
                return;
            };
            let mut shares = [0.0f32; 8];
            for (share, bytes) in shares.iter_mut().zip(bytes.as_chunks::<4>().0) {
                *share = f32::from_le_bytes(*bytes);
            }
            *answered.0.lock().unwrap_or_else(PoisonError::into_inner) = Some((number, shares));
        });
    }
}

/// The shade map's size on the land must be the shader's.
const _: () = assert!(LAND_M == 4096.0);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_white_cloud_in_a_deep_blue_sky_leaves_no_red_light() {
        let soft = Vec3::new(0.18, 0.33, 0.55);
        // Nothing covers the sky.
        let clear = sky_share(Vec3::new(0.2, 1.0, 3.35), 0.0, Some(soft));
        assert!((clear - Vec3::ONE).abs().max_element() < 0.02, "{clear}");
        // Grey clouds over all of it: the light on the land is grey.
        let grey = sky_share(Vec3::splat(1.5), 1.0, Some(soft)) * soft;
        assert!((grey.x - grey.z).abs() < 1e-3 && (grey.x - grey.y).abs() < 1e-3);
        let without = sky_share(Vec3::splat(1.5), 1.0, None);
        assert!((without - Vec3::splat(1.5)).abs().max_element() < 1e-3);
    }

    /// Every pixel of a square is reached once.
    #[test]
    fn the_parts_of_a_picture_cover_it() {
        for side in [4, 8] {
            let mut places: Vec<_> = (0..side * side)
                .map(|step| spread(step, side).to_array())
                .collect();
            places.sort_unstable();
            places.dedup();
            assert_eq!(places.len(), (side * side) as usize);
            assert!(places.iter().flatten().all(|part| *part < side));
        }
    }
}
