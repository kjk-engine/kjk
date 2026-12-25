//! Wind ripples with real height on an area's sand. An area's ground file
//! turns them on with a `[sand]` table, beside a `sand_wind`. The table
//! names a field of ripple heights in the mod folder and holds every number
//! of the sand's look. Nothing changes in an area whose ground file has no
//! such table.
//!
//! The shaders draw the ripples from the field (`sand_relief.wesl` in
//! `game_render`): the depth prepass and the main pass trace the sand's
//! height from the top of a slab over the floor's face, so the floor's mesh
//! and its collision keep their shape. Boots break the ripples where they
//! step, from the same records that press their prints (`footprints`).
//! [`SandFloor::height`] is the game's copy of the shaders' `sand_height`,
//! so the drawn feet stand in the sand that is drawn. The sim never reads
//! it.

use std::path::Path;
use std::sync::Arc;

use bevy::asset::{RenderAssetUsages, uuid_handle};
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat, TextureUsages};
use serde::Deserialize;

use crate::footprints::{PER_CELL, PRINT_HALF_M};

/// The ripples' field of the loaded area (`RippleField::image`), or one
/// blank texel.
pub const SAND_RIPPLES: Handle<Image> = uuid_handle!("6f1d2c84-93ab-4e57-8d20-5b7c1e9fa346");

/// The sand's maps (`Sand::maps`), which the graphics card draws from the field
/// when an area loads (`game_render::sand_maps`): the ripples' finished
/// heights, the swells, the field's slopes, the suns' shadows and the raised
/// swells.
pub const SAND_TOPS: Handle<Image> = uuid_handle!("0b6a5a1e-52c4-4a0f-9a57-3f0f7a9f6d01");
pub const SAND_FORMS: Handle<Image> = uuid_handle!("0b6a5a1e-52c4-4a0f-9a57-3f0f7a9f6d02");
pub const SAND_SLOPES: Handle<Image> = uuid_handle!("0b6a5a1e-52c4-4a0f-9a57-3f0f7a9f6d03");
pub const SAND_SUNS: Handle<Image> = uuid_handle!("0b6a5a1e-52c4-4a0f-9a57-3f0f7a9f6d04");
pub const SAND_RISES: Handle<Image> = uuid_handle!("0b6a5a1e-52c4-4a0f-9a57-3f0f7a9f6d06");
/// The random values of the sand's noises, a square of `CELLS_SIDE` cells.
pub const SAND_CELLS: Handle<Image> = uuid_handle!("0b6a5a1e-52c4-4a0f-9a57-3f0f7a9f6d07");
pub const CELLS_SIDE: u32 = 1024;
/// The swells' height as the light has it, which the strong gusts move.
pub const SAND_PAINTED: Handle<Image> = uuid_handle!("0b6a5a1e-52c4-4a0f-9a57-3f0f7a9f6d08");

/// How many texels a map of the sand has along a side.
#[derive(Clone, Copy, Debug)]
pub enum MapSide {
    /// One for each this many samples of the field.
    PerSamples(u32),
    Fixed(u32),
}

impl MapSide {
    /// The texels for a field of `side` samples.
    pub fn texels(self, side: u32) -> u32 {
        match self {
            MapSide::PerSamples(samples) => (side / samples).max(1),
            MapSide::Fixed(texels) => texels,
        }
    }
}

/// Each map with its format, its side, and whether it has smaller copies.
pub const SAND_MAPS: [(Handle<Image>, TextureFormat, MapSide, bool); 7] = [
    (
        SAND_TOPS,
        TextureFormat::R16Float,
        MapSide::PerSamples(1),
        false,
    ),
    (
        SAND_FORMS,
        TextureFormat::Rgba16Float,
        MapSide::PerSamples(4),
        false,
    ),
    (
        SAND_SLOPES,
        TextureFormat::Rgb10a2Unorm,
        MapSide::PerSamples(2),
        true,
    ),
    (
        SAND_SUNS,
        TextureFormat::Rgba8Unorm,
        MapSide::PerSamples(2),
        false,
    ),
    (
        SAND_RISES,
        TextureFormat::Rgba16Float,
        MapSide::PerSamples(4),
        false,
    ),
    (
        SAND_CELLS,
        TextureFormat::Rg16Float,
        MapSide::Fixed(CELLS_SIDE),
        false,
    ),
    (
        SAND_PAINTED,
        TextureFormat::R16Float,
        MapSide::PerSamples(4),
        false,
    ),
];

/// The sand's maps for a field of `side` samples, empty until they are drawn.
/// Without a sand each is one texel. The suns' map stays one texel here, as
/// only a low sun needs it (`Ground::sand_low_sun_deg`).
pub fn maps(side: Option<u32>) -> [(Handle<Image>, Image); 7] {
    SAND_MAPS.map(|(handle, ..)| {
        let side = side.filter(|_| handle != SAND_SUNS);
        let image = map(&handle, side);
        (handle, image)
    })
}

/// The sand's map `handle` for a field of `side` samples, or one texel.
pub fn map(handle: &Handle<Image>, side: Option<u32>) -> Image {
    let (_, format, texels, smaller) = SAND_MAPS
        .into_iter()
        .find(|(map, ..)| map == handle)
        .expect("one of the sand's maps");
    let side = side.map_or(1, |side| texels.texels(side));
    let mut image = Image::new_uninit(
        Extent3d {
            width: side,
            height: side,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        format,
        RenderAssetUsages::RENDER_WORLD,
    );
    image.data = None;
    image.texture_descriptor.usage =
        TextureUsages::TEXTURE_BINDING | TextureUsages::RENDER_ATTACHMENT;
    if smaller {
        image.texture_descriptor.mip_level_count = side.ilog2() + 1;
    }
    image
}

/// How far from a sole's centre a boot changes the sand, in metres.
const SOLE_REACH_M: f32 = 0.25;
/// How far up and down the wind from a sole's centre the sand is read, to
/// know whether the boot broke a crest from its windward or its lee side.
const SOLE_WIND_M: f32 = 0.055;

/// The most obstacles whose wind shadows an area's sand may show
/// (`SandWake`), as in `ground_compose.wesl`.
pub const MAX_WAKES: usize = 8;

/// An obstacle whose wind shadow gathers sand: a `[[sand_wakes]]` entry of
/// the ground file. The traced sand draws its wake.
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SandWake {
    /// The game X and Y of the obstacle's foot.
    pub at: [f32; 2],
    /// The wake's half width at the obstacle and its length down the wind.
    pub half_m: f32,
    pub length_m: f32,
}

impl SandWake {
    /// The wake as `GroundParams::sand_wakes` holds it.
    pub fn row(&self) -> Vec4 {
        Vec4::new(self.at[0], self.at[1], self.half_m, self.length_m)
    }

    pub(crate) fn check(&self) -> Result<(), String> {
        let sound = self.at.iter().all(|v| v.is_finite())
            && [self.half_m, self.length_m]
                .iter()
                .all(|v| v.is_finite() && *v > 0.0);
        sound.then_some(()).ok_or_else(|| {
            "`[[sand_wakes]]` needs a place, and a `half_m` and a `length_m` over 0".into()
        })
    }
}

/// A ground file's `[sand]` table. Every number of the sand's look is in
/// it. The optional mineral controls default to zero for older files.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SandToml {
    ripples: String,
    centre: [f32; 2],
    per_m: f32,
    unit_m: f32,
    height: f32,
    #[serde(default)]
    swell_m: f32,
    edge_m: [f32; 2],
    near_m: [f32; 2],
    lip_round_m: f32,
    small_ripples_m: f32,
    lip_light: f32,
    lee_shade: f32,
    trough_shade: f32,
    back_light: f32,
    grain_contrast: f32,
    grain_tilt: f32,
    glints: f32,
    #[serde(default)]
    mineral_contrast: f32,
    #[serde(default)]
    quartz_flash: f32,
    #[serde(default)]
    slip_contrast: f32,
    #[serde(default)]
    wind_sort: f32,
    colour: [f32; 3],
    print_floor_m: f32,
    print_depth: f32,
    print_wall: f32,
    print_rim_m: f32,
    print_spill: f32,
    print_shade: f32,
    #[serde(default = "trail_s")]
    pub(crate) trail_s: [f32; 2],
}

/// The seconds a print lasts where the wind reaches it and in full shelter.
pub(crate) fn trail_s() -> [f32; 2] {
    [180.0, 480.0]
}

/// The sand's ripples and look, from a ground file's `[sand]` table.
#[derive(Clone, Debug)]
pub struct Sand {
    /// The ripples' heights, read from the picture `ripples` names.
    pub field: Arc<RippleField>,
    /// The game X and Y of the field's centre. The field's X runs along
    /// the ground's `sand_wind` and its Y across it.
    pub centre: Vec2,
    /// The field's samples a metre.
    pub per_m: f32,
    /// The metres one unit of the field stands for.
    pub unit_m: f32,
    /// How tall the ripples stand against the field's own height.
    pub height: f32,
    /// Maximum lift of broad wind deposits in the drawn floor, in metres.
    pub swell_m: f32,
    /// The metres from the field's centre where the ripples start to fade
    /// and where they are gone.
    pub edge_m: [f32; 2],
    /// The metres from the camera where the relief starts to fade into the
    /// flat, shaded floor and where it is gone.
    pub near_m: [f32; 2],
    /// How far the lip of a crest is rounded down, in metres.
    pub lip_round_m: f32,
    /// The height of the smaller waves on the windward backs, from trough
    /// to crest, in metres.
    pub small_ripples_m: f32,
    /// How much brighter the lip of a crest is, and how much darker the lee
    /// face under it, as shares of the light.
    pub lip_light: f32,
    pub lee_shade: f32,
    /// How much of the sky's light the troughs lose to the ripples around
    /// them, from 0 (none) to 1 (as much as they hide).
    pub trough_shade: f32,
    /// How much the light on the long windward backs varies with their
    /// slope.
    pub back_light: f32,
    /// The grain's contrast against its mean colour (1 for the picture's
    /// own), and how much the grains tilt the light.
    pub grain_contrast: f32,
    pub grain_tilt: f32,
    /// The strength of the grains' glints (1 for the picture's own).
    pub glints: f32,
    /// Contrast of the separate light and dark mineral grains.
    pub mineral_contrast: f32,
    /// Strength of the sunlight caught by sparse quartz facets.
    pub quartz_flash: f32,
    /// How sharply a lee face loses the direct light and mineral flashes.
    pub slip_contrast: f32,
    /// How strongly pale coarse grains collect at the exposed lip.
    pub wind_sort: f32,
    /// The sand's colour, times the grain's.
    pub colour: [f32; 3],
    /// How high a print's floor stands over the trough, in metres, and the
    /// share of the ripple's height under the sole that the boot presses
    /// away.
    pub print_floor_m: f32,
    pub print_depth: f32,
    /// How steep a print's walls are, as their rise over their run.
    pub print_wall: f32,
    /// How high a print's rim rises, in metres.
    pub print_rim_m: f32,
    /// How much sand a boot spills on the lee side (1 for the full fan).
    pub print_spill: f32,
    /// How much darker the hollow of a print is, as a share of the light.
    pub print_shade: f32,
}

/// A field of ripple heights, its X along the wind and its Y across it:
/// one unit (`Sand::unit_m`) a step, from a 16-bit grey picture.
pub struct RippleField {
    pub width: u32,
    pub height: u32,
    heights: Vec<u16>,
    highest: u16,
}

impl std::fmt::Debug for RippleField {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "RippleField({}x{})", self.width, self.height)
    }
}

impl RippleField {
    /// The field in the 16-bit grey picture `file`.
    pub fn read(file: &Path) -> Result<RippleField, String> {
        let picture = image::open(file).map_err(|e| format!("{}: {e}", file.display()))?;
        if !matches!(picture, image::DynamicImage::ImageLuma16(_)) {
            return Err(format!(
                "{}: a ripples' field is a 16-bit grey picture",
                file.display()
            ));
        }
        let grey = picture.into_luma16();
        let (width, height) = grey.dimensions();
        if width < 3 || height < 3 {
            return Err(format!(
                "{}: a ripples' field is at least 3 by 3",
                file.display()
            ));
        }
        Ok(RippleField::of(width, height, grey.into_raw()))
    }

    #[doc(hidden)]
    pub fn of(width: u32, height: u32, heights: Vec<u16>) -> RippleField {
        assert_eq!(heights.len(), (width * height) as usize);
        let highest = heights.iter().copied().max().unwrap_or(0);
        RippleField {
            width,
            height,
            heights,
            highest,
        }
    }

    /// The field's unit count at sample `at`, kept inside the field.
    pub(crate) fn at(&self, at: IVec2) -> u16 {
        let x = at.x.clamp(0, self.width as i32 - 1) as usize;
        let y = at.y.clamp(0, self.height as i32 - 1) as usize;
        self.heights[y * self.width as usize + x]
    }

    /// The height between the crests and the troughs that sunken ripples ease
    /// to, in the field's steps.
    pub fn mean(&self) -> f32 {
        0.3755 * f32::from(self.highest)
    }

    /// The field as the shaders read it (`sand_ripples`, binding 77).
    pub fn image(&self) -> Image {
        let mut image = Image::new_uninit(
            Extent3d {
                width: self.width,
                height: self.height,
                depth_or_array_layers: 1,
            },
            TextureDimension::D2,
            TextureFormat::R16Uint,
            RenderAssetUsages::RENDER_WORLD,
        );
        // The strong gust redraws a part of it (`sand_gust`).
        image.texture_descriptor.usage = TextureUsages::TEXTURE_BINDING
            | TextureUsages::COPY_DST
            | TextureUsages::COPY_SRC
            | TextureUsages::RENDER_ATTACHMENT;
        image.data = Some(self.heights.iter().flat_map(|h| h.to_le_bytes()).collect());
        image
    }
}

/// One blank texel, for an area without ripples.
pub fn no_ripples() -> Image {
    RippleField::of(1, 1, vec![0]).image()
}

impl Sand {
    /// The `[sand]` table `table` of the ground file in `folder`, whose
    /// wind is `wind`.
    pub(crate) fn read(table: SandToml, folder: &Path, wind: [f32; 2]) -> Result<Sand, String> {
        if wind == [0.0; 2] {
            return Err("`[sand]` needs a `sand_wind`".into());
        }
        let positive = |name: &str, v: f32| {
            (v.is_finite() && v > 0.0)
                .then_some(v)
                .ok_or_else(|| format!("`[sand]`: `{name}` is over 0"))
        };
        let from_to = |name: &str, [a, b]: [f32; 2]| {
            (a.is_finite() && b.is_finite() && 0.0 <= a && a < b)
                .then_some([a, b])
                .ok_or_else(|| {
                    format!("`[sand]`: `{name}` is two distances, the second past the first")
                })
        };
        let share = |name: &str, v: f32| {
            (0.0..=1.0)
                .contains(&v)
                .then_some(v)
                .ok_or_else(|| format!("`[sand]`: `{name}` is from 0 to 1"))
        };
        let scale = |name: &str, v: f32| {
            (0.0..=4.0)
                .contains(&v)
                .then_some(v)
                .ok_or_else(|| format!("`[sand]`: `{name}` is from 0 to 4"))
        };
        let metres = |name: &str, v: f32| {
            (0.0..=0.05)
                .contains(&v)
                .then_some(v)
                .ok_or_else(|| format!("`[sand]`: `{name}` is from 0 to 0.05 m"))
        };
        let file = folder.join(&table.ripples);
        let field = RippleField::read(&file).map_err(|why| format!("`[sand]`: {why}"))?;
        let edge_m = from_to("edge_m", table.edge_m)?;
        let half = 0.5 * field.width.min(field.height) as f32 / positive("per_m", table.per_m)?;
        if edge_m[1] > half {
            return Err(format!(
                "`[sand]`: `edge_m` reaches past the field, whose half side is {half} m"
            ));
        }
        Ok(Sand {
            field: Arc::new(field),
            centre: Vec2::from_array(table.centre),
            per_m: table.per_m,
            unit_m: positive("unit_m", table.unit_m)?,
            height: scale("height", table.height)?,
            swell_m: (0.0..=0.1)
                .contains(&table.swell_m)
                .then_some(table.swell_m)
                .ok_or("`[sand]`: `swell_m` is from 0 to 0.1 m")?,
            edge_m,
            near_m: from_to("near_m", table.near_m)?,
            lip_round_m: metres("lip_round_m", table.lip_round_m)?,
            small_ripples_m: metres("small_ripples_m", table.small_ripples_m)?,
            lip_light: share("lip_light", table.lip_light)?,
            lee_shade: share("lee_shade", table.lee_shade)?,
            trough_shade: share("trough_shade", table.trough_shade)?,
            back_light: share("back_light", table.back_light)?,
            grain_contrast: scale("grain_contrast", table.grain_contrast)?,
            grain_tilt: scale("grain_tilt", table.grain_tilt)?,
            glints: scale("glints", table.glints)?,
            mineral_contrast: scale("mineral_contrast", table.mineral_contrast)?,
            quartz_flash: scale("quartz_flash", table.quartz_flash)?,
            slip_contrast: share("slip_contrast", table.slip_contrast)?,
            wind_sort: share("wind_sort", table.wind_sort)?,
            colour: table.colour.map(|c| c.clamp(0.0, 4.0)),
            print_floor_m: metres("print_floor_m", table.print_floor_m)?,
            print_depth: share("print_depth", table.print_depth)?,
            print_wall: scale("print_wall", table.print_wall)?,
            print_rim_m: metres("print_rim_m", table.print_rim_m)?,
            print_spill: scale("print_spill", table.print_spill)?,
            print_shade: share("print_shade", table.print_shade)?,
        })
    }

    /// `GroundParams::sand_layer`.
    pub fn layer(&self) -> Vec4 {
        let highest = f32::from(self.field.highest) * self.unit_m;
        let side = self.field.width as f32;
        Vec4::new(
            highest * self.height + 0.5 * self.small_ripples_m + 0.0005,
            highest.max(1.0e-4),
            self.per_m / side,
            0.5 / side,
        )
    }

    /// The sand's numbers in `GroundParams`, from `sand_field` to
    /// `sand_spill`, as `ground_compose.wesl` reads them.
    pub fn params(&self) -> [Vec4; 8] {
        [
            Vec4::new(
                self.centre.x,
                self.centre.y,
                self.per_m,
                self.unit_m * self.height,
            ),
            Vec4::new(
                self.edge_m[0],
                self.edge_m[1],
                self.near_m[0],
                self.near_m[1],
            ),
            Vec4::new(
                self.height,
                self.lip_round_m,
                self.small_ripples_m,
                self.swell_m,
            ),
            Vec4::new(
                self.lip_light,
                self.lee_shade,
                self.trough_shade,
                self.back_light,
            ),
            Vec4::new(
                self.grain_contrast,
                self.grain_tilt,
                self.glints,
                self.print_shade,
            ),
            Vec4::new(
                self.colour[0],
                self.colour[1],
                self.colour[2],
                self.wind_sort,
            ),
            Vec4::new(
                self.print_floor_m,
                self.print_depth,
                self.print_wall,
                self.print_rim_m,
            ),
            Vec4::new(
                self.print_spill,
                self.mineral_contrast,
                self.quartz_flash,
                self.slip_contrast,
            ),
        ]
    }
}

/// The boots' prints as the shaders' stamps buffer holds them
/// (`footprints::List`): each record's eight words, by its number less
/// one, and the index's rows of record numbers.
#[derive(Clone, Debug, Default)]
pub struct BootPrints {
    pub records: Vec<[u32; 8]>,
    pub rows: Vec<[u16; PER_CELL]>,
    /// The prints of the creatures that a mod describes (`creature_prints`).
    pub creatures: Option<Arc<crate::creature_prints::PrintMap>>,
}

impl BootPrints {
    /// The prints `prints`, each a sole and its record's words, indexed
    /// as `footprints::List` indexes them.
    #[doc(hidden)]
    pub fn of(prints: &[(crate::footprints::Sole, [u32; 8])]) -> BootPrints {
        let mut rows = vec![[0; PER_CELL]; crate::footprints::LIMIT];
        for (i, (sole, _)) in prints.iter().enumerate() {
            for r in sole.rows() {
                if let Some(free) = rows[r].iter_mut().find(|n| **n == 0) {
                    *free = (i + 1) as u16;
                }
            }
        }
        BootPrints {
            records: prints.iter().map(|(_, words)| *words).collect(),
            rows,
            creatures: None,
        }
    }

    /// The words of a boot's record at `sole`, its left foot when `left`,
    /// pressed at `ms` on Bevy's wrapped clock, as `footprints` packs
    /// the words the sand reads.
    #[doc(hidden)]
    pub fn record(sole: crate::footprints::Sole, left: bool, ms: u32) -> [u32; 8] {
        let f = sole.forward / (PRINT_HALF_M * sole.scale);
        let x = if left { f.perp() } else { -f.perp() };
        [
            sole.at.x.to_bits(),
            sole.at.y.to_bits(),
            crate::ground_stamps::half_pair(x.x, x.y),
            crate::ground_stamps::half_pair(f.x, f.y),
            0,
            0,
            0,
            ms & 0x3fffff,
        ]
    }
}

/// The boots' prints of the last frame, when the area has ripples
/// (`footprints::update`), for the feet to stand in.
#[derive(Resource, Clone, Debug, Default)]
pub struct SandPrints(pub Option<Arc<BootPrints>>);

/// The sand as one frame draws it: the area's `sand`, its wind (game X
/// and Y, of length 1), the camera's place seen from above, Bevy's clock
/// (seconds, wrapped each hour) and the boots' prints.
pub struct SandFloor<'a> {
    pub sand: &'a Sand,
    pub wind: Vec2,
    pub camera: Vec2,
    pub now: f32,
    pub prints: Option<&'a BootPrints>,
}

/// Where the low swells stand along and across the wind, as the constant of
/// the same name in `ground_compose.wesl`.
const SWELL_SHIFT_M: Vec2 = Vec2::new(-13.0, 9.0);
/// The metres between two crests of the large and of the small swells.
pub(crate) const SWELL_SPACING_M: [f32; 2] = [9.4, 6.3];
/// Where along its train a swell has its crest, and how far its painted
/// shade reaches past the crest, for the lowest and for the highest swell,
/// all as shares of the way from trough to trough, as in
/// `ground_compose.wesl`.
pub(crate) const PAINTED_CREST: f32 = 0.76;
pub(crate) const PAINTED_SHADE: [f32; 2] = [0.24, 0.38];

/// How deep a boot sinks into dry sand, as `PIT_M` in `sand_relief.wesl`.
const PIT_M: f32 = 0.054;

impl SandFloor<'_> {
    /// The ripples' height at `game` with no print in them, in metres
    /// over the floor's face, as `sand_rest` in `sand_relief.wesl`.
    pub fn rest(&self, game: Vec2) -> f32 {
        self.ripple(game) + self.swell(game)
    }

    /// One train of low swells, as `sand_train` in `ground_compose.wesl`:
    /// its height and how strong the ripples on it are.
    fn train(run: f32, spacing: f32, size: f32) -> (f32, f32) {
        let [low, high] = PAINTED_SHADE;
        let back = 1.0 - (low + (high - low) * size);
        let f = (run / spacing - PAINTED_CREST + back).rem_euclid(1.0);
        if f < back {
            let up = f / back;
            let keep = 1.0
                - size
                    * (0.16 * (1.0 - smooth(0.04, 0.24, f)) + 0.06 * smooth(back - 0.14, back, f));
            return (size * up * up * (1.35 - 0.35 * up), keep);
        }
        let down = (1.0 - f) / (1.0 - back);
        let fall = 1.0 - down;
        let bare = smooth(0.32, 0.80, 1.4 * size * down) * smooth(0.0, 0.08, fall);
        (
            size * down * down * (0.70 + 0.30 * down),
            (1.0 - size * (0.06 + 0.10 * fall)) * (1.0 - 0.45 * bare),
        )
    }

    /// Where `p` (metres along and across the wind) lies on the two trains of
    /// low swells, as `sand_lines` in `ground_compose.wesl`: for each train
    /// the way down the wind and how large its swells are there.
    pub(crate) fn lines(p: Vec2) -> [(f32, f32); 2] {
        let Vec2 { x, y } = p + SWELL_SHIFT_M;
        let bend = 1.7 * (0.17 * y + 0.9).sin()
            + 1.5 * (0.079 * y - 0.047 * x + 1.3).sin()
            + 0.55 * (0.43 * y - 0.11 * x + 2.1).sin()
            + 0.24 * (1.07 * y + 0.33 * x).sin();
        let a = smooth(
            -0.60,
            1.25,
            0.85 * (0.27 * y + 0.21 * x + 0.6).sin() + 0.45 * (0.49 * y - 0.17 * x + 2.7).sin(),
        );
        let b = smooth(
            -0.35,
            1.30,
            0.85 * (0.33 * y - 0.24 * x + 3.6).sin() + 0.45 * (0.58 * y + 0.15 * x + 0.2).sin(),
        );
        [
            (x + bend + 1.2 * (0.15 * x + 0.08 * y).sin(), a),
            (
                x - 0.21 * y + 0.7 * (0.38 * y + 1.7).sin() + 0.35 * (0.9 * y - 0.2 * x).sin(),
                b * (1.0 - 0.6 * a),
            ),
        ]
    }

    /// The low swells' height, from 0 to 1, and the ripples' strength, as
    /// `sand_form` in `ground_compose.wesl`.
    fn form(p: Vec2) -> (f32, f32) {
        let [large, small] = Self::lines(p);
        let large = Self::train(large.0, SWELL_SPACING_M[0], large.1);
        let small = Self::train(small.0, SWELL_SPACING_M[1], small.1);
        (0.8 * large.0 + 0.44 * small.0, large.1 * small.1)
    }

    // The print only displaces the loose surface. Keep the underlying
    // bank intact under both the planted boot and the surrounding rim.
    fn swell(&self, game: Vec2) -> f32 {
        let s = self.sand;
        if s.swell_m == 0.0 {
            return 0.0;
        }
        let rel = game - s.centre;
        let x = rel.dot(self.wind);
        let y = rel.dot(self.wind.perp());
        let edge = x.abs().max(y.abs());
        let lift = Self::form(Vec2::new(x, y)).0;
        s.swell_m
            * lift
            * (1.0 - smooth(s.edge_m[0], s.edge_m[1], edge))
            * (1.0 - smooth(s.near_m[0], s.near_m[1], game.distance(self.camera)))
    }

    fn ripple(&self, game: Vec2) -> f32 {
        let s = self.sand;
        let rel = game - s.centre;
        let p = Vec2::new(rel.dot(self.wind), rel.dot(self.wind.perp()));
        let edge = p.x.abs().max(p.y.abs());
        if edge >= s.edge_m[1] {
            return 0.0;
        }
        let size = Vec2::new(s.field.width as f32, s.field.height as f32);
        let q = p * s.per_m + 0.5 * size;
        let c = Vec2::new(q.x.round_ties_even(), q.y.round_ties_even());
        let u = q - c;
        let (wx, wy) = (spline(u.x), spline(u.y));
        let dw = [u.x - 0.5, -2.0 * u.x, u.x + 0.5];
        let unit = s.unit_m * s.height;
        let gust = crate::sand_gust::at(self.now);
        let mut height = 0.0;
        let mut grade = 0.0;
        for (i, (wx, dw)) in wx.into_iter().zip(dw).enumerate() {
            for (j, wy) in wy.into_iter().enumerate() {
                let at = c.as_ivec2() + IVec2::new(i as i32 - 1, j as i32 - 1);
                let steps = gust.map_or_else(
                    || f32::from(s.field.at(at)),
                    |(gust, seconds)| gust.field(&s.field, at, seconds),
                );
                let row = wy * steps * unit;
                height += wx * row;
                grade += s.per_m * dw * row;
            }
        }
        let k = s.height;
        let z = ((height - 0.008 * k) / (0.036 * k)).clamp(0.0, 1.0);
        height -= 0.024 * k * z * (1.0 - z) + s.lip_round_m * smooth(0.85, 1.0, z);
        let phase = 84.0 * p.x
            + 2.4 * (5.1 * p.y + 7.0 * p.x).sin()
            + 0.76 * (14.0 * p.y - 4.0 * p.x).sin();
        let back = smooth(0.015, 0.14, grade) * (1.0 - smooth(0.68, 0.97, z));
        height += back
            * 0.5
            * s.small_ripples_m
            * (phase - 0.26 * phase.cos()).sin()
            * (0.78 + 0.22 * (17.0 * p.x + 8.0 * p.y).sin());
        if s.swell_m > 0.0 {
            let keep = gust.map_or_else(
                || Self::form(p).1,
                |(gust, seconds)| gust.swell_keep(p, seconds, Self::form(p).1),
            );
            height = 0.0099 * k + (height - 0.0099 * k) * keep;
        }
        height * self.kept(game)
    }

    /// How much of the ripples stands at `game`, as `sand_kept` in
    /// `sand_relief.wesl`: they fade at the field's edges and far from the
    /// camera.
    fn kept(&self, game: Vec2) -> f32 {
        let s = self.sand;
        let rel = game - s.centre;
        let edge = rel.dot(self.wind).abs().max(rel.dot(self.wind.perp()).abs());
        (1.0 - smooth(s.edge_m[0], s.edge_m[1], edge))
            * (1.0 - smooth(s.near_m[0], s.near_m[1], game.distance(self.camera)))
    }

    /// How a sole changes the sand, as `sand_sole` in `sand_relief.wesl`.
    #[allow(clippy::too_many_arguments)]
    fn sole(
        &self,
        sole: Vec2,
        scale: f32,
        delta: Vec2,
        heading: Vec2,
        h: f32,
        [up, centre, down]: [f32; 3],
        age: f32,
        seed: f32,
        filled: f32,
    ) -> f32 {
        let wind = self.wind;
        let mix = |a: f32, b: f32, t: f32| a + (b - a) * t;
        let settle = smooth(0.03, 1.1, age);
        let press = smooth(0.0, 0.105, age);
        let turn = std::f32::consts::TAU * seed;
        let y = sole.y * (1.0 + 0.08 * (sole_turn(3.7 * seed)).sin());
        let ahead = smooth(-0.10, 0.11, y);
        let out = Vec2::new(sole.x + 0.010 * ahead, y - y.clamp(-0.088, 0.080));
        let way = (0.55 * y).atan2(sole.x);
        let lobes = 0.0065 * (2.0 * way + turn).sin()
            + 0.0055 * (3.0 * way + sole_turn(2.7 * seed)).sin()
            + 0.0018 * (5.0 * way + sole_turn(5.1 * seed)).sin();
        let d = (out.length() - mix(0.036, 0.052, ahead)) * scale
            + lobes * smooth(0.02, 0.10, sole.length());
        let base = 0.25 * (up + 2.0 * centre + down);
        let deep = PIT_M * mix(1.10, 1.0, settle) * mix(0.74, 1.0, ahead);
        let slope = mix(0.95, 0.66, settle);
        let pit = base - deep + slope * soft_max(0.0, d + 0.034, 0.022);
        let along = delta.dot(wind);
        let side = delta.dot(wind.perp());
        let reach = 0.085 + 0.095 * heading.dot(wind).abs();
        let half = filled * filled * filled;
        let passed = filled * (0.62 + 0.38 * half * half);
        let front = mix(-reach - 0.03, SOLE_REACH_M + 0.23, passed)
            + 0.016 * (27.0 * side + turn).sin()
            + 0.008 * (61.0 * side + sole_turn(2.0 * seed)).sin();
        let behind = front - along;
        let drift =
            mix(base, h, smooth(0.02, 0.17, behind)) - 0.005 - 0.55 * soft_max(0.0, -behind, 0.030);
        let thick =
            (0.62 + 0.42 * (way + sole_turn(1.9 * seed)).sin() + 0.34 * (3.0 * way + sole_turn(4.3 * seed)).sin())
                .clamp(0.06, 1.35);
        let off = (d - 0.052) / if d < 0.052 { 0.017 } else { 0.036 };
        let rim = 0.018
            * thick
            * mix(0.6, 1.0, settle)
            * (-off * off).exp()
            * (1.0 - smooth(-0.02, 0.09, behind));
        let surface = soft_min(h + rim, soft_max(pit, drift, 0.010), 0.010);
        let edge = 1.0 - smooth(0.215, 0.249, delta.length());
        edge * press * (1.0 - smooth(0.06, 0.21, behind)) * (surface - h)
    }

    /// The sand's height at `game` with the boots' prints in it, in metres
    /// over the floor's face, as `sand_height` in `sand_relief.wesl`: the
    /// records in the four index cells nearest the point.
    pub fn height(&self, game: Vec2) -> f32 {
        self.pressed(game) + self.swell(game)
    }

    fn pressed(&self, game: Vec2) -> f32 {
        let h = self.ripple(game);
        let creature = (self.prints).and_then(|p| p.creatures.as_ref()?.at(game));
        let Some([moved, gone]) = creature else {
            return self.trodden(game, h);
        };
        let calm = 0.0099 * self.sand.height * self.kept(game);
        self.trodden(game, h + (calm - h) * gone) + moved
    }

    /// The boots' prints in the ripples, which stand `h` high at `game`.
    fn trodden(&self, game: Vec2, h: f32) -> f32 {
        let Some(prints) = self.prints.filter(|p| !p.rows.is_empty()) else {
            return h;
        };
        let share = smooth(0.0, 0.3, self.kept(game));
        if share <= 0.0 {
            return h;
        }
        let origin = (game * 2.0 - 0.5).floor().as_ivec2();
        let mut cut = 0.0_f32;
        let mut bank = 0.0_f32;
        for i in 0..4 {
            let row = &prints.rows[crate::footprints::row_of(origin + IVec2::new(i % 2, i / 2))];
            for &number in row.iter().take_while(|&&n| n != 0) {
                let Some(words) = prints.records.get(usize::from(number) - 1) else {
                    continue;
                };
                let at = Vec2::new(f32::from_bits(words[0]), f32::from_bits(words[1]));
                let delta = game - at;
                if delta.length_squared() > SOLE_REACH_M * SOLE_REACH_M {
                    continue;
                }
                let across = half_pair(words[2]);
                let along = half_pair(words[3]);
                let sole = Vec2::new(across.dot(delta), along.dot(delta)) * PRINT_HALF_M;
                let scale = along.length().recip() / PRINT_HALF_M;
                let rest = [
                    self.ripple(at - self.wind * SOLE_WIND_M),
                    self.ripple(at),
                    self.ripple(at + self.wind * SOLE_WIND_M),
                ];
                let change = self.sole(
                    sole,
                    scale,
                    delta,
                    along.normalize(),
                    h,
                    rest,
                    (age(words[7], self.now) * 1000.0).round() * 0.001,
                    (words[7] & 1023) as f32 / 1024.0,
                    f32::from_bits(words[4]),
                ) * share;
                bank = bank.max(change);
                cut = cut.max(-change);
            }
        }
        h - cut + bank * (1.0 - smooth(0.0, 0.006, cut))
    }
}

/// The age in seconds, at `now` on Bevy's clock, of a print whose last
/// word is `info`, as `boot_age` in `ground_stamps.wesl`.
fn age(info: u32, now: f32) -> f32 {
    let age = now - (info & 0x3fffff) as f32 * 0.001;
    if age < -1800.0 { age + 3600.0 } else { age }
}

/// The weights of a quadratic B-spline over three samples, `t` from the
/// middle one.
fn spline(t: f32) -> [f32; 3] {
    [
        0.5 * (0.5 - t) * (0.5 - t),
        0.75 - t * t,
        0.5 * (0.5 + t) * (0.5 + t),
    ]
}

fn smooth(lo: f32, hi: f32, v: f32) -> f32 {
    let t = ((v - lo) / (hi - lo)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// `sole_turn` in `sand_relief.wesl`.
fn sole_turn(turns: f32) -> f32 {
    std::f32::consts::TAU * turns.fract()
}

/// `sand_soft_max` in `sand_relief.wesl`.
fn soft_max(a: f32, b: f32, width: f32) -> f32 {
    -soft_min(-a, -b, width)
}

fn soft_min(a: f32, b: f32, width: f32) -> f32 {
    let t = (width - (a - b).abs()).max(0.0);
    a.min(b) - 0.25 * t * t / width
}

/// The two half floats packed in `word`, low half first, as WGSL's
/// `unpack2x16float`.
fn half_pair(word: u32) -> Vec2 {
    Vec2::new(half(word as u16), half((word >> 16) as u16))
}

fn half(bits: u16) -> f32 {
    let sign = if bits & 0x8000 != 0 { -1.0 } else { 1.0 };
    let exp = i32::from((bits >> 10) & 0x1f);
    let mantissa = f32::from(bits & 0x3ff);
    sign * match exp {
        0 => mantissa * 2f32.powi(-24),
        31 if mantissa == 0.0 => f32::INFINITY,
        31 => f32::NAN,
        _ => (1.0 + mantissa / 1024.0) * 2f32.powi(exp - 15),
    }
}
