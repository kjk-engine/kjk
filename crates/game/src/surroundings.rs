//! An area's surroundings, for the reflections that screen-space
//! reflections miss (`ssr.wesl`, `surroundings_reflection`). A reflection
//! that leaves the screen, such as a floor's seen from above pointing at the
//! sky, finds nothing on screen. With a picture of the area's surroundings it
//! takes its colour from the picture instead of from nothing.
//!
//! The picture is `env/<module>.png` in a mod of the profile, which the
//! area's remaster data finds (`area_data`): six square views, 90
//! degrees wide, taken from one point of the area and stacked top to bottom
//! in the order of `FACES`. They can be shot with the game's own `camera`
//! and `screenshot` commands, with the interface hidden. Each view is the
//! one `scene::camera_transform` makes for its yaw and pitch, so the shader
//! finds a direction's texel with the same forward, right and up vectors.
//! The values are the screen's sRGB ones, and the texture decodes them to
//! linear light, as the scene's colours are.
//!
//! The area's look file tunes it (`docs/TEXTURE-MAPS.md`). `env_strength`
//! scales the picture's share (1 when unset). The picture's nearby lights
//! and walls would land in the wrong place if it counted as infinitely far,
//! so with `env_origin` (where it was shot, in the game's coordinates) and
//! `env_radius`, a reflection is read where its ray leaves a sphere of that
//! radius around that point. `env_blur` sets how much the views are
//! blurred, in percent of a view's side (1.5 when unset).
//!
//! The picture is read and blurred on the loader thread (`read`). An area
//! without one, or whose look file sets `env_strength` to 0, draws plain
//! screen-space reflections, as Core does: the reflection pass is built
//! without the surroundings, and binds no picture.
//!
//! A long area, such as a canyon that runs from a bright opening into a dark
//! cave, needs more than one picture: a puddle deep in the cave must not
//! mirror the opening's sky. The probe file `env/<module>.toml` lists
//! pictures shot at several places along the area (`Probes`), each in
//! `env/<module>/<picture>.png` of the same mod, with the same six views.
//! Each probe has a sphere of influence. A surface takes the probe it lies
//! in, and between two probes a blend of the two whose spheres reach it
//! most. Where no sphere reaches, it takes the nearest probe. Where the
//! area also has its one picture, that picture fills what the probes'
//! spheres leave. An area without a probe file draws as before.

use bevy::asset::RenderAssetUsages;
use bevy::prelude::*;
use bevy::render::extract_resource::{ExtractResource, ExtractResourcePlugin};
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};

use crate::scene::PrimaryScene;

/// The six views, as (yaw, pitch) in degrees for the `camera` command, in
/// the picture's order: Bevy's +X, -X, +Z, -Z, +Y and -Y. Up and down stop
/// short of 90 degrees, where `looking_to` has no right vector.
pub const FACES: [(f32, f32); 6] = [
    (0.0, 0.0),
    (180.0, 0.0),
    (-90.0, 0.0),
    (90.0, 0.0),
    (0.0, 89.9),
    (0.0, -89.9),
];

/// The broad copy's blur, in percent of a view's side.
const BROAD_BLUR: f32 = 10.0;

/// The blur of the sharp copy when the look file sets none, in percent of a
/// view's side.
const SHARP_BLUR: f32 = 1.5;

/// The largest side of a view on the GPU, in texels. The picture is then
/// at most 1024 by 3072 texels, which every graphics card can hold.
const MOST_SIDE: u32 = 512;

/// The most probes an area may have (`ssr.wesl`'s `MOST_PROBES`).
pub const MOST_PROBES: usize = 16;

/// An area's surroundings, read and blurred off the main thread.
#[derive(Clone)]
pub struct Surroundings {
    /// Each view twice side by side, lightly blurred on the left for glossy
    /// surfaces and broadly on the right for semi-gloss ones. None when the
    /// area has probes alone.
    pub image: Option<Image>,
    /// How much of the picture a missed reflection takes.
    pub strength: f32,
    /// The sphere's centre in Bevy space and its radius (0 for infinitely
    /// far).
    pub sphere: Vec4,
    /// The pictures shot along the area (`env/<module>.toml`), if any.
    pub probes: Option<Probes>,
    /// How bright a ray-traced reflection's hit on a room's triangle shows
    /// the triangle's colour times its lightmap's light, or 0 to keep the
    /// light probes' guess with no colour (`env/<module>.toml`'s
    /// `lit_hits`).
    pub lit_hits: f32,
    /// How strongly a surface whose bake says it sees no sky keeps the
    /// sky of the pictures out of its steep reflections, from 0 (not at
    /// all) to 1 (`env/<module>.toml`'s `occlusion`).
    pub occlusion: f32,
    /// How much the area's reflections are those of water, from 0 (as
    /// before) to 1 (`env/<module>.toml`'s `water_fresnel`). At 1, a
    /// surface reflects 2% of what it mirrors when seen from straight above
    /// and more toward grazing angles, as water does. Its reflection
    /// strength then says how much of it the water covers, no longer how
    /// much it shines like metal.
    pub water_fresnel: f32,
    /// How many times its light the probes' pictures hold, so a reflection
    /// shows them that much brighter (`env/<module>.toml`'s `exposure`, 1
    /// when unset). Probes shot without tone mapping and at half the
    /// exposure, so that light up to 2 fits their pictures, take 2.
    pub probe_exposure: f32,
    /// How the rain's puddles mirror (`Pools`).
    pub pools: Pools,
    /// The sky its bake lit the area with, from the look file
    /// (`look_file::AreaLook::sky_light` in xyz, `sky_horizon` in w), or
    /// zero. A traced reflection that meets nothing then shows that sky.
    pub sky: Vec4,
}

/// The pictures of an area's surroundings shot at several places, each read
/// by the surfaces near where it was shot.
#[derive(Clone)]
pub struct Probes {
    /// One layer for each probe, laid out as `Surroundings::image`.
    pub image: Image,
    /// For each probe, in Bevy space: its centre and the radius of the
    /// sphere its rays are read on (0 for infinitely far), then the distance
    /// up to which it has its whole weight, the distance over which its
    /// weight then falls to nothing, and its strength.
    pub spheres: Vec<[Vec4; 2]>,
}

/// The surroundings of the area that is drawn, for the reflection pass.
#[derive(Resource, ExtractResource, Clone, Default)]
#[extract_app(bevy::render::RenderApp)]
pub struct AreaSurroundings {
    pub image: Option<Handle<Image>>,
    pub strength: f32,
    pub sphere: Vec4,
    /// The probes' pictures, one layer each, and their spheres
    /// (`Probes::spheres`).
    pub probe_image: Option<Handle<Image>>,
    pub probes: Vec<[Vec4; 2]>,
    /// `Surroundings::lit_hits`.
    pub lit_hits: f32,
    /// `Surroundings::occlusion`.
    pub occlusion: f32,
    /// `Surroundings::water_fresnel`.
    pub water_fresnel: f32,
    /// `Surroundings::probe_exposure`.
    pub probe_exposure: f32,
    /// `Surroundings::pools`.
    pub pools: Pools,
    /// `Surroundings::sky`.
    pub sky: Vec4,
}

pub struct SurroundingsPlugin;

impl Plugin for SurroundingsPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<AreaSurroundings>()
            .add_plugins(ExtractResourcePlugin::<AreaSurroundings>::default())
            .add_systems(Update, show_on_scene.before(crate::pipelines::WarmupStart));
    }
}

/// Takes the loaded area's surroundings when the scene changes, and drops
/// them when no scene is loaded.
fn show_on_scene(
    primary: PrimaryScene,
    mut images: ResMut<Assets<Image>>,
    mut area: ResMut<AreaSurroundings>,
    mut last_rev: Local<u64>,
) {
    let rev = primary.rev();
    if *last_rev == rev {
        return;
    }
    *last_rev = rev;
    let Some(scene) = primary.get() else {
        if area.image.is_some() || area.probe_image.is_some() {
            for old in [area.image.take(), area.probe_image.take()].into_iter().flatten() {
                images.remove(&old);
            }
            *area = AreaSurroundings::default();
        }
        return;
    };
    for old in [area.image.take(), area.probe_image.take()].into_iter().flatten() {
        images.remove(&old);
    }
    *area = match &scene.surroundings {
        Some(surroundings) => AreaSurroundings {
            image: surroundings.image.clone().map(|image| images.add(image)),
            strength: surroundings.strength,
            sphere: surroundings.sphere,
            probe_image: surroundings
                .probes
                .as_ref()
                .map(|probes| images.add(probes.image.clone())),
            probes: surroundings
                .probes
                .as_ref()
                .map_or(Vec::new(), |probes| probes.spheres.clone()),
            lit_hits: surroundings.lit_hits,
            occlusion: surroundings.occlusion,
            water_fresnel: surroundings.water_fresnel,
            probe_exposure: surroundings.probe_exposure,
            pools: surroundings.pools,
            sky: surroundings.sky,
        },
        None => AreaSurroundings::default(),
    };
}

/// The surroundings of `module`, when a mod of the profile has a picture
/// of them (`env/<module>.png`, the latest mod in the load order winning),
/// tuned by the area's look file `look`. A picture that does not read, or
/// whose height is not six times its width, is reported and left out. With
/// `env_strength` at 0 the picture is not read at all.
pub fn read(
    resolver: &vfs::resolver::Resolver,
    module: &str,
    look: Option<&toml_edit::Table>,
) -> Option<Surroundings> {
    let module = module.trim().to_ascii_lowercase();
    if module.is_empty() {
        return None;
    }
    let relative = format!("env/{module}.png");
    if strength_of(look) <= 0.0 {
        if resolver.mod_file(&relative).is_some() {
            info!("surroundings {relative}: env_strength is 0, left out");
        }
        return None;
    }
    let (name, bytes) = resolver.mod_file(&relative)?;
    decode(&format!("mod/{name}/{relative}"), bytes, look)
}

/// The area's surroundings from its one picture `file` and its probe file
/// `probes` (`env/<module>.toml`), which the area's remaster data found,
/// tuned by the look file `look`. None when neither gives a picture.
/// The sky the look file `look` gives (`sky_light` and `sky_horizon`):
/// its light in xyz and its horizon gain in w, or zero without one.
fn sky_of(look: Option<&toml_edit::Table>) -> Vec4 {
    let Some(table) = look else {
        return Vec4::ZERO;
    };
    let Some(light) = crate::look_file::vec3(table, "sky_light") else {
        return Vec4::ZERO;
    };
    let horizon = table
        .get("sky_horizon")
        .and_then(|v| v.as_float().or_else(|| v.as_integer().map(|i| i as f64)))
        .unwrap_or(1.0) as f32;
    Vec3::from_array(light).max(Vec3::ZERO).extend(horizon.clamp(0.05, 16.0))
}

pub fn read_area(
    file: Option<&crate::level_data::ModFileRef>,
    probes: Option<&crate::level_data::ModFileRef>,
    module: &str,
    look: Option<&toml_edit::Table>,
) -> Option<Surroundings> {
    let one = file.and_then(|file| read_file(file, look));
    let (probes, keys) = probes
        .and_then(|file| read_probes(file, module))
        .unwrap_or((None, FileKeys::default()));
    match (one, probes) {
        (None, None) if keys.lit_hits <= 0.0 => None,
        (Some(one), probes) => Some(Surroundings {
            probes,
            lit_hits: keys.lit_hits,
            occlusion: keys.occlusion,
            water_fresnel: keys.water_fresnel,
            probe_exposure: keys.exposure,
            pools: keys.pools,
            sky: sky_of(look),
            ..one
        }),
        (None, probes) => Some(Surroundings {
            image: None,
            strength: strength_of(look),
            sphere: Vec4::ZERO,
            probes,
            lit_hits: keys.lit_hits,
            occlusion: keys.occlusion,
            water_fresnel: keys.water_fresnel,
            probe_exposure: keys.exposure,
            pools: keys.pools,
            sky: sky_of(look),
        }),
    }
}

/// One probe of a probe file.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct ProbeEntry {
    /// The picture's name: `env/<module>/<picture>.png` in the probe file's
    /// mod.
    picture: String,
    /// Where the picture was shot, in the game's coordinates.
    at: [f32; 3],
    /// The distance from `at`, in metres, up to which the probe has its
    /// whole weight.
    reach: f32,
    /// The distance beyond `reach` over which its weight falls to nothing.
    #[serde(default = "default_fade")]
    fade: f32,
    /// The radius of the sphere around `at` that its rays are read on, so
    /// nearby walls land where they stand. 0 reads it as infinitely far.
    #[serde(default)]
    radius: f32,
    /// How much of the picture a missed reflection takes.
    #[serde(default = "default_strength")]
    strength: f32,
}

fn default_fade() -> f32 {
    4.0
}

fn default_strength() -> f32 {
    1.0
}

/// A probe file (`env/<module>.toml`).
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct ProbeFile {
    /// The blur of the pictures' sharp copies, in percent of a view's side
    /// (1.5 when unset), as `env_blur` sets it for the one picture.
    #[serde(default)]
    blur: Option<f32>,
    /// How bright a ray-traced reflection's hit on a room's triangle shows
    /// its colour and its lightmap's light (`Surroundings::lit_hits`). Left
    /// out, the hits keep the light probes' guess.
    #[serde(default)]
    lit_hits: f32,
    /// How strongly the sky a surface's bake says it cannot see is kept
    /// out of what it mirrors (`Surroundings::occlusion`). Left out, not
    /// at all.
    #[serde(default)]
    occlusion: f32,
    /// How much the reflections are water's (`Surroundings::water_fresnel`).
    /// Left out, not at all.
    #[serde(default)]
    water_fresnel: f32,
    /// How many times their light the pictures hold
    /// (`Surroundings::probe_exposure`). Left out, 1.
    #[serde(default)]
    exposure: Option<f32>,
    /// How many times brighter than the mean of the texels around it a
    /// texel of a probe may be. A brighter one is brought down to that, so
    /// a small highlight that the camera made where it stood does not
    /// shine in every reflection, while a large bright area such as an
    /// opening keeps its level. Left out, nothing is brought down.
    #[serde(default)]
    glare_clamp: f32,
    /// How far a puddle open to the sky mirrors what stands above it
    /// (`Pools::mirror_above`). Left out, not at all.
    #[serde(default)]
    pools_mirror_above: f32,
    /// How many times brighter a puddle under a roof mirrors what it sees
    /// (`Pools::gain`). Left out, 1.
    #[serde(default)]
    pools_gain: Option<f32>,
    /// How much of the bake's sky a puddle under a roof takes as a sheen of
    /// the misty daylight (`Pools::mist`). Left out, none.
    #[serde(default)]
    pools_mist: f32,
    #[serde(default)]
    probe: Vec<ProbeEntry>,
}

/// The keys of a probe file that are not probes.
#[derive(Default)]
struct FileKeys {
    lit_hits: f32,
    occlusion: f32,
    water_fresnel: f32,
    exposure: f32,
    pools: Pools,
}

/// How the puddles mirror, from a probe file's `pools_*` keys. A puddle is
/// a level floor that asks the reflections for a mirror sharper than a
/// roughness of about 0.09 (still pools, prints and running sheets of water)
/// and is not live water. The wet film between them asks for 0.10 or more. How open it is to the sky comes
/// from the main pass: the rain map's openness straight above, or else the
/// bake's share of the sun (`odyssey.wesl`'s `sky_bin`). Each key is off by
/// default, so a puddle mirrors what its reflected ray meets, as any surface
/// does.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pools {
    /// From 0 to 1: how far a puddle open to the sky has its reflected ray
    /// turned up toward straight above, so it mirrors the sky over it rather
    /// than a bank or cliff in front of it. A puddle under a roof keeps its
    /// ray.
    pub mirror_above: f32,
    /// How many times brighter a puddle under a roof mirrors what its ray
    /// meets, such as the lit mouth of a cave and the walls near it.
    pub gain: f32,
    /// How much of the bake's sky (`Surroundings::sky`) a puddle under a
    /// roof adds to what it mirrors, as a sheen of the daylight in the mist.
    pub mist: f32,
}

impl Default for Pools {
    fn default() -> Self {
        Pools {
            mirror_above: 0.0,
            gain: 1.0,
            mist: 0.0,
        }
    }
}

/// The probes of the probe file `file`, with their pictures from the same
/// mod, and its other keys. A probe whose picture does not read is reported
/// and left out. All the pictures are made the same size, the smallest of
/// them.
fn read_probes(
    file: &crate::level_data::ModFileRef,
    module: &str,
) -> Option<(Option<Probes>, FileKeys)> {
    let place = file.label();
    let text = file
        .read()
        .and_then(|bytes| String::from_utf8(bytes).map_err(|_| "it is not UTF-8 text".to_string()));
    let parsed = text.and_then(|text| toml::from_str::<ProbeFile>(&text).map_err(|e| e.to_string()));
    let parsed = match parsed {
        Ok(parsed) => parsed,
        Err(why) => {
            warn!("surroundings {place}: {why}");
            return None;
        }
    };
    let module = module.trim().to_ascii_lowercase();
    let mut pictures = Vec::new();
    for entry in parsed.probe.iter().take(MOST_PROBES) {
        let picture = crate::level_data::ModFileRef {
            source: file.source.clone(),
            path: format!("env/{module}/{}.png", entry.picture.to_ascii_lowercase()),
        };
        let decoded = picture
            .read()
            .and_then(|bytes| image::load_from_memory(&bytes).map_err(|error| error.to_string()));
        match decoded {
            Ok(decoded) => {
                let decoded = decoded.to_rgba8();
                let (width, height) = decoded.dimensions();
                if width == 0 || width.checked_mul(6) != Some(height) {
                    warn!(
                        "surroundings {}: {width}x{height} is not six square views stacked",
                        picture.label()
                    );
                    continue;
                }
                pictures.push((entry, decoded));
            }
            Err(why) => warn!("surroundings {}: {why}", picture.label()),
        }
    }
    if parsed.probe.len() > MOST_PROBES {
        warn!(
            "surroundings {place}: {} probes, only the first {MOST_PROBES} are read",
            parsed.probe.len()
        );
    }
    let keys = FileKeys {
        lit_hits: parsed.lit_hits.max(0.0),
        occlusion: parsed.occlusion.clamp(0.0, 1.0),
        water_fresnel: parsed.water_fresnel.clamp(0.0, 1.0),
        exposure: parsed.exposure.unwrap_or(1.0).clamp(0.0, 16.0),
        pools: Pools {
            mirror_above: parsed.pools_mirror_above.clamp(0.0, 1.0),
            gain: parsed.pools_gain.unwrap_or(1.0).clamp(0.0, 8.0),
            mist: parsed.pools_mist.clamp(0.0, 4.0),
        },
    };
    if keys.pools != Pools::default() {
        info!("surroundings {place}: puddles mirror as {:?}", keys.pools);
    }
    if keys.lit_hits > 0.0 {
        info!(
            "surroundings {place}: traced reflections show the hits' colour and baked light at {}",
            keys.lit_hits
        );
    }
    if pictures.is_empty() {
        return Some((None, keys));
    }
    let blur = parsed.blur.unwrap_or(SHARP_BLUR).max(0.0);
    let smallest = pictures
        .iter()
        .map(|(_, picture)| picture.width())
        .min()
        .unwrap_or(1);
    let side = side_for(smallest, blur);
    let mut data = Vec::new();
    let mut spheres = Vec::new();
    for (entry, picture) in &mut pictures {
        let width = picture.width();
        if parsed.glare_clamp > 0.0 {
            clamp_glare(picture, width, parsed.glare_clamp);
        }
        let layer = blurred(
            picture,
            width,
            side,
            blur * side as f32 / 100.0,
            BROAD_BLUR * side as f32 / 100.0,
        );
        data.extend_from_slice(layer.as_raw());
        let centre = crate::scene::game_to_bevy() * Vec3::from_array(entry.at);
        spheres.push([
            centre.extend(entry.radius.max(0.0)),
            Vec4::new(
                entry.reach.max(0.0),
                entry.fade.max(0.01),
                entry.strength.max(0.0),
                0.0,
            ),
        ]);
    }
    let mut image = Image::new(
        Extent3d {
            width: side * 2,
            height: side * 6,
            depth_or_array_layers: pictures.len() as u32,
        },
        TextureDimension::D2,
        data,
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::RENDER_WORLD,
    );
    image.texture_view_descriptor = Some(bevy::render::render_resource::TextureViewDescriptor {
        dimension: Some(bevy::render::render_resource::TextureViewDimension::D2Array),
        ..default()
    });
    info!(
        "surroundings {place}: {} probes, missed reflections take the nearest",
        pictures.len()
    );
    Some((Some(Probes { image, spheres }), keys))
}

/// Brings down every texel of each view of `picture` (views `side` texels
/// across, stacked) that is more than `ratio` times as bright as the mean
/// of the texels around it, in linear light, to that brightness. The
/// window is an eighth of a view's side each way, wide enough that a
/// small highlight barely raises its own mean.
fn clamp_glare(picture: &mut image::RgbaImage, side: u32, ratio: f32) {
    let to_linear = |c: u8| {
        let c = f32::from(c) / 255.0;
        if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
    };
    let to_srgb = |c: f32| {
        let c = c.clamp(0.0, 1.0);
        let s = if c <= 0.003_130_8 { c * 12.92 } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 };
        (s * 255.0 + 0.5) as u8
    };
    let side = side as usize;
    let reach = (side / 8).max(2);
    for face in 0..6usize {
        let top = face * side;
        let luma: Vec<f32> = (0..side * side)
            .map(|i| {
                let p = picture.get_pixel((i % side) as u32, (top + i / side) as u32).0;
                0.2126 * to_linear(p[0]) + 0.7152 * to_linear(p[1]) + 0.0722 * to_linear(p[2])
            })
            .collect();
        // A summed-area table gives each texel's window mean at once.
        let mut sums = vec![0.0f64; (side + 1) * (side + 1)];
        for y in 0..side {
            let mut row = 0.0f64;
            for x in 0..side {
                row += f64::from(luma[y * side + x]);
                sums[(y + 1) * (side + 1) + x + 1] = sums[y * (side + 1) + x + 1] + row;
            }
        }
        for y in 0..side {
            for x in 0..side {
                let (x0, x1) = (x.saturating_sub(reach), (x + reach + 1).min(side));
                let (y0, y1) = (y.saturating_sub(reach), (y + reach + 1).min(side));
                let total = sums[y1 * (side + 1) + x1] - sums[y0 * (side + 1) + x1]
                    - sums[y1 * (side + 1) + x0]
                    + sums[y0 * (side + 1) + x0];
                let mean = (total / ((x1 - x0) * (y1 - y0)) as f64) as f32;
                let most = mean * ratio;
                let here = luma[y * side + x];
                if here > most && here > 1e-4 {
                    let scale = most / here;
                    let pixel = picture.get_pixel_mut(x as u32, (top + y) as u32);
                    for c in 0..3 {
                        pixel.0[c] = to_srgb(to_linear(pixel.0[c]) * scale);
                    }
                }
            }
        }
    }
}

/// The side of a view on the GPU for a picture whose views are `width`
/// across, blurred by `blur` percent. Blurred views have nothing finer than
/// a 128-texel view can hold, so they are made smaller before the blur,
/// which is then 16 times cheaper to sample and 60 times quicker to make.
fn side_for(width: u32, blur: f32) -> u32 {
    if blur >= 1.0 {
        width.min(128)
    } else if blur >= 0.5 {
        width.min(256)
    } else {
        width.min(MOST_SIDE)
    }
}

/// The surroundings in the picture `file`, which the area's remaster data
/// found (`area_data`), tuned by the area's look file `look`, as `read`
/// gives them.
pub fn read_file(
    file: &crate::level_data::ModFileRef,
    look: Option<&toml_edit::Table>,
) -> Option<Surroundings> {
    let place = file.label();
    if strength_of(look) <= 0.0 {
        info!("surroundings {place}: env_strength is 0, left out");
        return None;
    }
    decode(&place, file.read(), look)
}

/// The strength of the surroundings that the look file `look` asks for.
fn strength_of(look: Option<&toml_edit::Table>) -> f32 {
    look.and_then(|table| crate::look_file::number(table, "env_strength"))
        .unwrap_or(1.0)
        .max(0.0)
}

/// The surroundings in the picture `bytes` read from `place`, tuned by the
/// look file `look`.
fn decode(
    place: &str,
    bytes: Result<Vec<u8>, String>,
    look: Option<&toml_edit::Table>,
) -> Option<Surroundings> {
    let number = |key: &str| look.and_then(|table| crate::look_file::number(table, key));
    let vec3 = |key: &str| look.and_then(|table| crate::look_file::vec3(table, key));
    let strength = strength_of(look);
    let picture = match bytes
        .and_then(|bytes| image::load_from_memory(&bytes).map_err(|error| error.to_string()))
    {
        Ok(picture) => picture.to_rgba8(),
        Err(error) => {
            warn!("surroundings {place}: {error}");
            return None;
        }
    };
    let (width, height) = picture.dimensions();
    if width == 0 || width.checked_mul(6) != Some(height) {
        warn!("surroundings {place}: {width}x{height} is not six square views stacked");
        return None;
    }
    let blur = number("env_blur").unwrap_or(SHARP_BLUR).max(0.0);
    let side = side_for(width, blur);
    let picture = blurred(
        &picture,
        width,
        side,
        blur * side as f32 / 100.0,
        BROAD_BLUR * side as f32 / 100.0,
    );
    let image = Image::new(
        Extent3d {
            width: side * 2,
            height: side * 6,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        picture.into_raw(),
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::RENDER_WORLD,
    );
    let sphere = match (vec3("env_origin"), number("env_radius")) {
        (Some(origin), Some(radius)) => {
            (crate::scene::game_to_bevy() * Vec3::from_array(origin)).extend(radius.max(0.0))
        }
        _ => Vec4::ZERO,
    };
    info!("surroundings {place}: missed reflections take them at strength {strength}");
    Some(Surroundings {
        image: Some(image),
        strength,
        sphere,
        probes: None,
        lit_hits: 0.0,
        occlusion: 0.0,
        water_fresnel: 0.0,
        probe_exposure: 1.0,
        pools: Pools::default(),
        sky: sky_of(look),
    })
}

/// Each view blurred on its own, so no view bleeds into the next, twice:
/// with `sharp` on the left and `broad` on the right (both in texels).
/// `src_side` is the side of a view of `picture`, and `dst_side` the side
/// of a view of the result. The views are shrunk and blurred in linear
/// light, so a small bright light keeps its energy as it spreads.
fn blurred(
    picture: &image::RgbaImage,
    src_side: u32,
    dst_side: u32,
    sharp: f32,
    broad: f32,
) -> image::RgbaImage {
    let picture = linear(picture);
    let mut out = image::Rgba32FImage::new(dst_side * 2, dst_side * 6);
    for face in 0..6 {
        let view =
            image::imageops::crop_imm(&picture, 0, face * src_side, src_side, src_side).to_image();
        let resized = if dst_side < src_side {
            image::imageops::resize(
                &view,
                dst_side,
                dst_side,
                image::imageops::FilterType::Triangle,
            )
        } else {
            view
        };
        for (column, sigma) in [(0, sharp), (1, broad)] {
            let soft = if sigma > 0.0 {
                image::imageops::blur(&resized, sigma)
            } else {
                resized.clone()
            };
            image::imageops::replace(
                &mut out,
                &soft,
                i64::from(column * dst_side),
                i64::from(face * dst_side),
            );
        }
    }
    srgb(&out)
}

/// `picture`'s sRGB colours in linear light. Its alpha stays as it is.
fn linear(picture: &image::RgbaImage) -> image::Rgba32FImage {
    let table: Vec<f32> = (0..=255u8)
        .map(|value| {
            let c = f32::from(value) / 255.0;
            if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        })
        .collect();
    let (width, height) = picture.dimensions();
    image::Rgba32FImage::from_fn(width, height, |x, y| {
        let [r, g, b, a] = picture.get_pixel(x, y).0;
        image::Rgba([
            table[usize::from(r)],
            table[usize::from(g)],
            table[usize::from(b)],
            f32::from(a) / 255.0,
        ])
    })
}

/// `picture`'s linear colours back in sRGB.
fn srgb(picture: &image::Rgba32FImage) -> image::RgbaImage {
    let encode = |c: f32| {
        let c = c.clamp(0.0, 1.0);
        let s = if c <= 0.003_130_8 {
            c * 12.92
        } else {
            1.055 * c.powf(1.0 / 2.4) - 0.055
        };
        (s * 255.0 + 0.5) as u8
    };
    let (width, height) = picture.dimensions();
    image::RgbaImage::from_fn(width, height, |x, y| {
        let [r, g, b, a] = picture.get_pixel(x, y).0;
        image::Rgba([
            encode(r),
            encode(g),
            encode(b),
            (a.clamp(0.0, 1.0) * 255.0 + 0.5) as u8,
        ])
    })
}
