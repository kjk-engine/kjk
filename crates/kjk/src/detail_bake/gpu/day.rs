//! The light of a whole day (`detail-bake --day`): one set of lightmaps for
//! each part of the light that changes by itself, which the game can add up
//! for any hour, any cloud and any colour of the sky.
//!
//! - One set for each moment of the day file: what the suns of that moment
//!   send back from the surfaces. Moons are suns too. The suns' direct
//!   light is in none of the sets, because the game draws it live.
//! - `sky-high` and `sky-low`: the light of the sky and its bounces, for the
//!   part that is brightest straight up and the part that is brightest at
//!   the horizon (`high_share` in `gpu.wgsl`). They add up to the whole sky
//!   of the bake's own `--sun`.
//! - `lamps`: the fitted lights and their bounces, at the scales that the
//!   rooms take under the bake's own `--sun`. An area whose lamps give
//!   nothing has no such set.
//!
//! The rays of every part are those of a bake of that part alone, so its set
//! is the one that bake gives.

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use bevy::math::Vec3;

use super::super::{LinearSet, counted_by_map, each_parallel, write_linear};
use super::layers::{self, LayerPasses};
use super::{
    BOUNCES, GAIN, GAMMA, GpuOptions, MODE_SKY, PROBES_HYBRID_BIN, Passes, Places,
    Point, ROOF_GAIN, SHARP_SUN_RAYS, SUN_RAYS, Scene, StoredRefs, Sun, fill_vertices, four, float_bytes, luma,
    main_ways, stored_level, stored_refs, write_placeables, write_probes_hybrid,
};

/// The folder of an area's bake that holds a day's sets, one folder a set.
pub(crate) const FOLDER: &str = "day";
const SKY_HIGH: &str = "sky-high";
const SKY_LOW: &str = "sky-low";
const LAMPS: &str = "lamps";
/// The file beside the sets that says what each of them holds.
const INDEX: &str = "day.toml";

/// The moments of a day, as `--day` reads them from a file:
///
/// ```toml
/// [[moment]]
/// name = "morning"
/// [[moment.sun]]
/// toward = [0.755, -0.491, 0.434]
/// colour = [0.743, 0.662, 0.532]
/// ```
///
/// A sun's way and colour are those of a sky file's `[[sun]]`. A moment has
/// as many suns or moons as stand in the sky then. A day of an area without
/// any has no moment, and the bake then makes the sky's sets and the lamps'.
#[derive(Clone, Debug, Default, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Day {
    #[serde(default, rename = "moment")]
    moments: Vec<Moment>,
}

#[derive(Clone, Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Moment {
    name: String,
    #[serde(rename = "sun")]
    suns: Vec<DaySun>,
}

#[derive(Clone, Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct DaySun {
    toward: [f32; 3],
    colour: [f32; 3],
}

impl Day {
    /// The day in the file `path`.
    pub(crate) fn read(path: &Path) -> Result<Day, String> {
        let text = std::fs::read_to_string(path).map_err(|error| format!("{}: {error}", path.display()))?;
        Day::parse(&text).map_err(|error| format!("{}: {error}", path.display()))
    }

    pub(crate) fn parse(text: &str) -> Result<Day, String> {
        let day: Day = toml::from_str(text).map_err(|error| error.to_string())?;
        let mut names = BTreeSet::from([SKY_HIGH, SKY_LOW, LAMPS]);
        for Moment { name, suns } in &day.moments {
            // The name becomes a folder's, on every system.
            if name.is_empty() || !name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || "-_".contains(c)) {
                return Err(format!("the moment {name:?} needs a name of small letters, digits, - and _"));
            }
            if !names.insert(name) {
                return Err(format!("two sets would be named {name}"));
            }
            if suns.is_empty() {
                return Err(format!("the moment {name} has no sun"));
            }
            if suns.iter().any(|sun| Vec3::from_array(sun.toward).normalize_or_zero() == Vec3::ZERO) {
                return Err(format!("a sun of the moment {name} stands nowhere"));
            }
        }
        Ok(day)
    }
}

/// What the sky's rays gave (`SunPart::sky_seen`), without any colour.
pub(super) struct SkySeen {
    /// The share of the sky's light on each texel, smoothed.
    whole: Vec<f32>,
    /// The rest as the rays gave it, until `Baked::sky` smooths it: the high
    /// part's share, and the ways of the whole and of the high part.
    noisy: std::sync::Mutex<Option<[Vec<Vec3>; 3]>>,
    smoothed: std::sync::OnceLock<SkyWays>,
    /// How far each texel is under a roof, and whether it lies on a
    /// skylight.
    roofed: Vec<f32>,
    on_pane: Vec<bool>,
    /// The same for the probes' and the vertices' places.
    place_whole: Vec<f32>,
    place_high: Vec<f32>,
    place_roofed: Vec<f32>,
}

/// The high part's share of the sky's light on each texel, and the ways that
/// the whole sky's light and the high part's came from.
struct SkyWays {
    high: Vec<f32>,
    ways: Vec<Vec3>,
    high_ways: Vec<Vec3>,
}

impl SkySeen {
    pub(super) fn new(
        points: &[Point],
        (whole, ways, high): (&[Vec3], &[Vec3], Vec<(f32, Vec3)>),
        (roofed, on_pane): (&[f32], Vec<bool>),
        (places, place_roofed): (&[[f32; 3]], &[f32]),
    ) -> SkySeen {
        let (light, high_ways) = high.into_iter().map(|(light, way)| (Vec3::splat(light), way)).unzip();
        SkySeen {
            whole: whole.iter().map(|share| share.x).collect(),
            noisy: std::sync::Mutex::new(Some([light, ways.to_vec(), high_ways])),
            smoothed: std::sync::OnceLock::new(),
            roofed: points.iter().map(|point| roofed[point.map]).collect(),
            on_pane,
            place_whole: places.iter().map(|[_, whole, _]| *whole).collect(),
            place_high: places.iter().map(|[_, _, high]| *high).collect(),
            place_roofed: place_roofed.to_vec(),
        }
    }
}

/// The lamps' part of the bake's own set, at the rooms' scales: the light on
/// each texel, the ways it came from, and the light on the probes' and the
/// vertices' places.
pub(super) struct Lamps {
    pub light: Vec<Vec3>,
    pub ways: Vec<Vec3>,
    pub places: Vec<Vec3>,
}

/// What the bake made before the day's sets.
pub(super) struct Baked<'a> {
    pub passes: &'a Passes<'a>,
    pub scene: &'a Scene,
    /// The bounce pass's buffers of the places and of the lightmaps.
    pub still_buffers: (&'a wgpu::Buffer, &'a wgpu::Buffer),
    pub map_words: &'a [u32],
    pub field_size: usize,
    pub counts: &'a [bool],
    pub vertex_counts: &'a [bool],
    pub near: &'a Places,
    pub rings: &'a layers::Rings,
    /// The triangles in their groups with their twins (`tri_key`).
    pub tris: &'a [u32],
    pub skylight: &'a [bool],
    pub sun: &'a Sun,
    pub sky_seen: &'a SkySeen,
    pub lamps: Lamps,
    pub probe_scales: &'a [f32],
    pub probe_refs: StoredRefs,
    pub vertex_stored: &'a [Option<usize>],
    pub options: &'a GpuOptions,
    pub area: &'a str,
}

/// What one layer is lit by.
#[derive(Clone, PartialEq)]
enum Source {
    /// The suns of a moment: the way to each and its linear colour.
    Suns(Vec<(Vec3, Vec3)>),
    /// A part of the sky in its linear colour: the high part, or the low.
    Sky { high: bool, colour: Vec3 },
}

/// The light of one layer. `light` and `places` hold no direct light of a
/// sun.
struct Lit {
    light: Vec<Vec3>,
    ways: Vec<Vec3>,
    /// The share of the suns that reaches each texel.
    sunlit: Option<Vec<f32>>,
    /// The light on the probes' and the vertices' places.
    places: Vec<Vec3>,
    /// The first two suns' direct light on the probes' places, for the
    /// share of each that reaches a probe.
    probe_suns: Vec<Vec<Vec3>>,
}

/// What a bake that stays open knows of the sets it wrote: the folder of each
/// and what its light was made from. A set whose light did not change is
/// left as it is. A lamp's edit then makes only the lamps' set again, and a
/// moved sun only its moment's. The light itself is not kept, because a
/// day of a large level would fill the memory.
#[derive(Default)]
pub(super) struct KeptDay {
    counts: Vec<bool>,
    tris: Vec<u32>,
    /// The numbers of the suns' width and the sky's shape.
    shape: Vec<u32>,
    written: Vec<(PathBuf, Source)>,
    pipelines: Option<Rc<layers::Pipelines>>,
}

/// The share of the high part in the sky's light on level open ground, which
/// is what a skylight and a roofed room's opening send on.
fn high_on_ground(sun: &Sun) -> f32 {
    // The mean of z with z weighted by 2 z, over `Sun::sky_shape`'s mean.
    let [_, whole, ..] = sun.sky_shape();
    2.0 / 3.0 / whole
}

impl Source {
    /// The light on level ground under the open sky.
    fn on_level_ground(&self, sun: &Sun) -> Vec3 {
        match self {
            Source::Suns(suns) => suns.iter().map(|(toward, colour)| *colour * toward.z.max(0.0)).sum(),
            Source::Sky { high: true, colour } => *colour * high_on_ground(sun),
            Source::Sky { high: false, colour } => *colour * (1.0 - high_on_ground(sun)),
        }
    }

    /// The light on a place that takes the share `whole` of the sky, `high`
    /// of it from the high part, and is `roofed` under a roof, without the
    /// suns' direct light.
    fn from_sky(&self, sun: &Sun, (whole, high): (f32, f32), roofed: f32) -> Vec3 {
        let open = match self {
            Source::Suns(_) => Vec3::ZERO,
            Source::Sky { high: true, colour } => *colour * high,
            Source::Sky { high: false, colour } => *colour * (whole - high),
        };
        let under_a_roof = self.on_level_ground(sun) * (ROOF_GAIN * whole).min(1.0);
        open.lerp(under_a_roof, roofed)
    }
}

/// Makes the light of `sources` in one trace for each bounce, or gives
/// nothing where the card has no room for so many.
fn light(baked: &Baked, sources: &[Source], pipelines: &layers::Pipelines) -> Result<Option<Vec<Lit>>, String> {
    let Baked { passes, scene, sun, sky_seen, options, .. } = *baked;
    let points = &scene.points;
    let count = points.len();
    let of_scene = baked.for_layers();
    let sky_ways = baked.sky(pipelines)?;
    let Some(layer) = LayerPasses::new(passes, pipelines, &of_scene, baked.still_buffers, sources.len()) else {
        return Ok(None);
    };
    let (sun_rays, width) = sun.width.map_or((SUN_RAYS, 0.0), |width| (SHARP_SUN_RAYS, width));
    let levels: Vec<Vec3> = sources.iter().map(|source| source.on_level_ground(sun)).collect();
    layer.skylights(&levels);
    // Only a skylight sends light that no lightmap holds.
    let tri_light: Vec<[f32; 4]> =
        baked.skylight.iter().map(|&skylight| four(Vec3::ZERO, if skylight { 2.0 } else { 1.0 })).collect();
    passes.gpu.queue.write_buffer(&passes.tri_light, 0, &float_bytes(&tri_light));

    // What each layer starts from, without the suns' direct light.
    let starts: Vec<Vec<Vec3>> = (sources.iter().zip(&levels))
        .map(|(source, level)| {
            super::super::parallel(count, |i| match sky_seen.on_pane[i] {
                true => *level,
                false => source.from_sky(sun, (sky_seen.whole[i], sky_ways.high[i]), sky_seen.roofed[i]),
            })
        })
        .collect();
    let mut probe_suns: Vec<Vec<Vec<Vec3>>> = vec![Vec::new(); sources.len()];
    for (k, (source, start)) in sources.iter().zip(&starts).enumerate() {
        layer.start_from(k, start);
        let Source::Suns(suns) = source else { continue };
        for (number, &(toward, colour)) in suns.iter().enumerate() {
            passes.run_toward(MODE_SKY, count, (sun_rays, 0, 20), toward, width)?;
            layer.add_sun(k, (toward, colour), 1.0 / suns.len() as f32)?;
            if number < 2 && scene.probe_range.1 > 0 {
                passes.run_from(MODE_SKY, scene.probe_range, (sun_rays, 0, 21), toward, width)?;
                let probes = (scene.probe_first, 6 * scene.probes.len());
                probe_suns[k].push(passes.gpu.read_places(&passes.results, probes, |[seen, ..]| colour * seen[0])?);
            }
        }
    }
    let bounces = options.sky_bounces.unwrap_or(BOUNCES);
    for pass in 0..bounces {
        layer.fields(&format!("the fields of the day's bounce {}", pass + 1))?;
        layer.gather(passes, (0, count), 30 + pass as u32)?;
        layer.smooth(&format!("smoothing the day's bounce {}", pass + 1))?;
    }
    layer.fields("the probes' fields of the day")?;
    layer.smooth_ways()?;
    let gathered = if scene.probe_range.1 > 0 {
        layer.gather(passes, scene.probe_range, 42)?;
        layer.gathered(scene.probe_range.1)?
    } else {
        Vec::new()
    };
    (sources.iter().zip(starts).zip(probe_suns).enumerate())
        .map(|(k, ((source, mut light), probe_suns))| {
            light.iter_mut().zip(layer.bounced(k)?).for_each(|(light, bounced)| *light += bounced);
            let mut ways = layer.ways(k)?;
            if let Source::Sky { high, colour } = source {
                for (i, way) in ways.iter_mut().enumerate() {
                    let of_high = sky_ways.high_ways[i];
                    *way += luma(*colour) * if *high { of_high } else { sky_ways.ways[i] - of_high };
                }
            }
            let places = (0..scene.probe_range.1)
                .map(|j| {
                    let sky = (sky_seen.place_whole[j], sky_seen.place_high[j]);
                    source.from_sky(sun, sky, sky_seen.place_roofed[j]) + gathered[j * sources.len() + k]
                })
                .collect();
            let sunlit = matches!(source, Source::Suns(_)).then(|| layer.sunlit(k)).transpose()?;
            Ok(Lit { light, ways, sunlit, places, probe_suns })
        })
        .collect::<Result<_, _>>()
        .map(Some)
}

impl Baked<'_> {
    /// `values` smoothed over the texels on the graphics card.
    fn smoothed(&self, pipelines: &layers::Pipelines, values: &[&[Vec3]]) -> Result<Vec<Vec<Vec3>>, String> {
        LayerPasses::new(self.passes, pipelines, &self.for_layers(), self.still_buffers, values.len())
            .ok_or("the graphics card has no room to smooth the day's light")?
            .smooth_values(values)
    }

    /// What the sky's rays gave, smoothed the first time a day asks for it.
    fn sky(&self, pipelines: &layers::Pipelines) -> Result<&SkyWays, String> {
        let noisy = self.sky_seen.noisy.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
        if let Some(noisy) = noisy {
            let mut smoothed = Vec::new();
            for values in &noisy {
                smoothed.extend(self.smoothed(pipelines, &[values])?);
            }
            let [high, ways, high_ways] =
                smoothed.try_into().map_err(|_| "the sky's three maps were not all smoothed")?;
            let high = high.iter().map(|share| share.x).collect();
            let _ = self.sky_seen.smoothed.set(SkyWays { high, ways, high_ways });
        }
        self.sky_seen.smoothed.get().ok_or_else(|| "the sky's maps were not smoothed".into())
    }

    fn for_layers(&self) -> layers::Scene<'_> {
        layers::Scene {
            maps: &self.scene.maps,
            points: &self.scene.points,
            counts: self.counts,
            near: self.near,
            rings: self.rings,
            map_words: self.map_words,
            places: self.scene.points.len().max(self.scene.probe_range.1),
            field_size: self.field_size,
            on_pane: &self.sky_seen.on_pane,
            gain: self.options.sky_bounce_gain,
        }
    }
}

/// A set of the day on its way to its folder.
struct Set<'a> {
    name: &'a str,
    lit: Lit,
    /// The suns whose direct light the game adds, for the probes' file.
    suns: Vec<(Vec3, Vec3)>,
    vecs: Vec<Vec3>,
    strengths: Vec<f32>,
}

/// Makes the day's sets into `folder/day`, reusing what `kept` holds.
pub(super) fn bake(
    day: &Day,
    baked: &Baked,
    folder: &Path,
    kept: &mut KeptDay,
    lap: &mut dyn FnMut(String),
) -> Result<(), String> {
    let (scene, sun, options) = (baked.scene, baked.sun, baked.options);
    let colour = sun.sky.powf(GAMMA);
    let mut sources = vec![(SKY_HIGH, Source::Sky { high: true, colour }), (SKY_LOW, Source::Sky { high: false, colour })];
    sources.extend(day.moments.iter().map(|moment| {
        let suns = (moment.suns.iter())
            .map(|sun| (Vec3::from_array(sun.toward).normalize(), Vec3::from_array(sun.colour).powf(GAMMA)))
            .collect();
        (moment.name.as_str(), Source::Suns(suns))
    }));
    let out = folder.join(FOLDER);
    let shape: Vec<u32> = (sun.sky_shape().iter()).chain(&sun.width).map(|value| value.to_bits()).collect();
    if kept.counts != baked.counts || kept.tris != baked.tris || kept.shape != shape {
        kept.written.clear();
        kept.counts = baked.counts.to_vec();
        kept.tris = baked.tris.to_vec();
        kept.shape = shape;
    }
    let stands = |written: &[(PathBuf, Source)], name: &str, source: &Source| {
        written.iter().any(|(path, of)| *path == out.join(name) && of == source && path.exists())
    };
    let missing: Vec<&(&str, Source)> =
        sources.iter().filter(|(name, source)| !stands(&kept.written, name, source)).collect();
    // Every other set in the folder is another day's, or older than this one.
    for entry in std::fs::read_dir(&out).into_iter().flatten().flatten() {
        let path = entry.path();
        let stays = sources.iter().any(|(name, source)| path == out.join(name) && stands(&kept.written, name, source));
        if path.is_dir() && !stays {
            std::fs::remove_dir_all(&path).map_err(|error| format!("{}: {error}", path.display()))?;
        }
    }
    kept.written.retain(|(path, _)| path.exists());

    let set = |name, mut lit: Lit, suns| {
        let (vecs, strengths) = main_ways(&scene.points, &std::mem::take(&mut lit.ways), &lit.light);
        Set { name, lit, suns, vecs, strengths }
    };
    let pipelines = (kept.pipelines.get_or_insert_with(|| Rc::new(layers::Pipelines::new(baked.passes)))).clone();
    if !missing.is_empty() {
        let mut at_once = layers::layers_at_once(baked.passes.gpu, &baked.for_layers());
        let mut left = &missing[..];
        while !left.is_empty() {
            let part = &left[..at_once.min(left.len())];
            let of: Vec<Source> = part.iter().map(|(_, source)| source.clone()).collect();
            let Some(lit) = light(baked, &of, &pipelines)? else {
                if part.len() == 1 {
                    return Err("the graphics card has no room for one part of the day".into());
                }
                at_once = part.len().div_ceil(2);
                continue;
            };
            left = &left[part.len()..];
            lap(format!("the day: the light of {} parts in one trace", part.len()));
            let sets: Vec<Set> = (part.iter().zip(lit))
                .map(|((name, source), lit)| {
                    set(*name, lit, if let Source::Suns(suns) = source { suns.clone() } else { Vec::new() })
                })
                .collect();
            write(baked, &sets, &out, options.b_only)?;
            kept.written.extend(part.iter().map(|(name, source)| (out.join(name), source.clone())));
            lap(format!("the day: writing {} sets", part.len()));
        }
    }
    let lamps = &baked.lamps;
    let any_lamps = lamps.light.iter().chain(&lamps.places).any(|light| *light != Vec3::ZERO);
    if any_lamps {
        let lit = Lit {
            light: lamps.light.clone(),
            ways: baked.smoothed(&pipelines, &[&lamps.ways])?.remove(0),
            sunlit: None,
            places: lamps.places.clone(),
            probe_suns: Vec::new(),
        };
        write(baked, &[set(LAMPS, lit, Vec::new())], &out, options.b_only)?;
        lap("the day: the lamps' set".into());
    }
    let path = out.join(INDEX);
    std::fs::write(&path, index_text(day, sun, any_lamps)).map_err(|error| format!("{}: {error}", path.display()))
}

/// Writes `sets` into folders of `out`, all files of all sets side by side.
fn write(baked: &Baked, sets: &[Set], out: &Path, fast: bool) -> Result<(), String> {
    let scene = baked.scene;
    for set in sets {
        let folder = out.join(set.name);
        std::fs::create_dir_all(&folder).map_err(|error| format!("{}: {error}", folder.display()))?;
    }
    let levels = super::super::file_levels(fast);
    let by_map = counted_by_map(scene.maps.len(), &scene.points, baked.counts);
    let no_refs = StoredRefs { maps: Vec::new(), at: vec![None; scene.probes.len()] };
    // The largest lightmaps go first, so the threads end together. Each
    // set's probes and placeables follow as two more files.
    let mut order: Vec<usize> = (0..scene.maps.len()).collect();
    order.sort_by_key(|&number| std::cmp::Reverse(scene.maps[number].texels.len() * scene.maps[number].scale.pow(2)));
    let files: Vec<Option<usize>> = order.into_iter().map(Some).chain([None]).collect();
    each_parallel(files.len() * sets.len(), |job| {
        let (file, set) = (files[job / sets.len()], &sets[job % sets.len()]);
        let folder = out.join(set.name);
        let Some(number) = file else {
            return write_places(baked, set, &folder, &no_refs, fast);
        };
        let linear = LinearSet {
            light: &set.lit.light,
            sunlit: set.lit.sunlit.as_deref(),
            ways: Some((&set.vecs, &set.strengths)),
        };
        write_linear(&folder, (&scene.maps[number], number, &by_map[number]), &scene.points, baked.rings, &linear, levels)
    })
}

/// Writes the light of the probes and of the placeables of one set. Only the
/// lamps' set names the stored texels that a room's fill comes from.
fn write_places(baked: &Baked, set: &Set, folder: &Path, no_refs: &StoredRefs, fast: bool) -> Result<(), String> {
    let scene = baked.scene;
    let sides = 6 * scene.probes.len();
    let lamps = set.name == LAMPS;
    if sides > 0 {
        let none = vec![Vec3::ZERO; sides];
        let sun = |number: usize| set.lit.probe_suns.get(number).unwrap_or(&none);
        write_probes_hybrid(
            &folder.join(PROBES_HYBRID_BIN),
            &scene.probes,
            (&set.lit.places[..sides], baked.probe_scales, sun(0), sun(1)),
            if lamps { &baked.probe_refs } else { no_refs },
            [set.suns.first().copied(), set.suns.get(1).copied()],
            if fast { asset_odyssey::lightmap::KLM_DEFLATE_FAST } else { asset_odyssey::lightmap::KLM_DEFLATE },
        )?;
    }
    if !scene.vertices.places.is_empty() {
        let mut light = set.lit.places[sides..].to_vec();
        let mut stored = if lamps { baked.vertex_stored.to_vec() } else { vec![None; light.len()] };
        fill_vertices(&scene.vertices, baked.vertex_counts, &mut light, &mut stored);
        light.iter_mut().for_each(|light| *light = stored_level(*light) / GAIN);
        write_placeables(
            &folder.join(kjk_game::placeable_light::FILE),
            baked.area,
            &scene.vertices,
            &light,
            &stored_refs(&scene.maps, &scene.points, &stored),
        )?;
    }
    Ok(())
}

/// The text of `INDEX`: each set, what it holds and the colours it was made
/// with, so that the game can take a set times another colour over its own.
fn index_text(day: &Day, sun: &Sun, lamps: bool) -> String {
    let three = |v: [f32; 3]| format!("[{}, {}, {}]", v[0], v[1], v[2]);
    let mut text = String::from(
        "# The parts of this area's light over a day (kjk detail-bake --day). Each set holds one part, in linear light.\n\
         # The light of a moment is the sum of the sky's two sets, the set of its suns and the lamps' set, each times\n\
         # its colour then over its colour here. No set holds the suns' direct light. The colours are stored levels.\n",
    );
    let _ = writeln!(text, "horizon = {}", sun.horizon);
    if let Some(width) = sun.width {
        let _ = writeln!(text, "shadow_width = {width}");
    }
    for name in [SKY_HIGH, SKY_LOW] {
        let _ = write!(text, "\n[[set]]\nname = \"{name}\"\nkind = \"{name}\"\ncolour = {}\n", three(sun.sky.to_array()));
    }
    for moment in &day.moments {
        let _ = write!(text, "\n[[set]]\nname = \"{}\"\nkind = \"suns\"\n", moment.name);
        for sun in &moment.suns {
            let toward = Vec3::from_array(sun.toward).normalize().to_array();
            let _ = write!(text, "[[set.sun]]\ntoward = {}\ncolour = {}\n", three(toward), three(sun.colour));
        }
    }
    if lamps {
        let _ = write!(text, "\n[[set]]\nname = \"{LAMPS}\"\nkind = \"{LAMPS}\"\n");
    }
    text
}
