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

use bevy::math::Vec3;

use super::super::{LinearSet, counted_by_map, each_parallel_within, write_linear};
use super::layers::{self, LayerPasses};
use super::{
    BOUNCES, GAIN, GAMMA, GpuOptions, MODE_SKY, PROBES_HYBRID_BIN, Passes,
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
    /// The file it was read from.
    #[serde(skip)]
    file: PathBuf,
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
        let day = Day::parse(&text).map_err(|error| format!("{}: {error}", path.display()))?;
        Ok(Day { file: path.to_path_buf(), ..day })
    }

    /// The day as its file holds it now.
    pub(crate) fn again(&self) -> Result<Day, String> {
        Day::read(&self.file)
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
    smoothed: std::sync::Mutex<Option<std::sync::Arc<SkyWays>>>,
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
        // Written out, as an `into_iter` would keep the larger list's memory.
        let (light, high_ways) = high.iter().map(|(light, way)| (Vec3::splat(*light), *way)).unzip();
        drop(high);
        SkySeen {
            whole: whole.iter().map(|share| share.x).collect(),
            noisy: std::sync::Mutex::new(Some([light, ways.to_vec(), high_ways])),
            smoothed: std::sync::Mutex::new(None),
            roofed: points.iter().map(|point| roofed[point.map()]).collect(),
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
    pub texels: &'a layers::Texels,
    pub counts: &'a [bool],
    /// The triangles in their groups with their twins (`tri_key`).
    pub tris: &'a [u32],
    pub skylight: &'a [bool],
    pub sun: &'a Sun,
    pub sky_seen: &'a SkySeen,
    pub options: &'a GpuOptions,
    pub files: Files<'a>,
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
    /// The folder of the lamps' set, where the area has lamps.
    lamps: Option<PathBuf>,
}

impl KeptDay {
    /// Whether the sky's sets and the lamps' in `folder` stand as this bake
    /// would make them, so that only suns can be missing.
    pub(super) fn only_suns_missing(&self, counts: &[bool], tris: &[u32], sun: &Sun, folder: &Path) -> bool {
        let out = folder.join(FOLDER);
        self.is_for(counts, tris, sun)
            && self.lamps.as_ref().is_none_or(|lamps| lamps.exists())
            && sky_sources(sun).iter().all(|(name, source)| self.stands(&out.join(name), source))
    }

    fn is_for(&self, counts: &[bool], tris: &[u32], sun: &Sun) -> bool {
        self.counts == counts && self.tris == tris && self.shape == shape_of(sun)
    }

    /// Whether the set in `path` was made from `source`.
    fn stands(&self, path: &Path, source: &Source) -> bool {
        self.written.iter().any(|(written, of)| written == path && of == source && path.exists())
    }
}

/// The numbers of the suns' width and the sky's shape.
fn shape_of(sun: &Sun) -> Vec<u32> {
    (sun.sky_shape().iter()).chain(&sun.width).map(|value| value.to_bits()).collect()
}

/// The sky's two sets.
fn sky_sources(sun: &Sun) -> Vec<(&'static str, Source)> {
    let colour = sun.sky.powf(GAMMA);
    vec![(SKY_HIGH, Source::Sky { high: true, colour }), (SKY_LOW, Source::Sky { high: false, colour })]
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
    fn sky_light(&self, sun: &Sun, (whole, high): (f32, f32), roofed: f32) -> Vec3 {
        let open = match self {
            Source::Suns(_) => Vec3::ZERO,
            Source::Sky { high: true, colour } => *colour * high,
            Source::Sky { high: false, colour } => *colour * (whole - high),
        };
        let under_a_roof = self.on_level_ground(sun) * (ROOF_GAIN * whole).min(1.0);
        open.lerp(under_a_roof, roofed)
    }
}

/// The light of some sources as the card holds it after their trace. Each
/// source's light is read back by itself (`Traced::lit`), so the main
/// processor never holds the light of two.
struct Traced<'a> {
    layer: LayerPasses<'a>,
    /// Each source's `Lit::probe_suns`.
    probe_suns: Vec<Vec<Vec<Vec3>>>,
    /// The bounces on the probes' and the vertices' places, each place's
    /// sources side by side.
    gathered: Vec<Vec3>,
}

/// What `source` lights each texel with before the first bounce, without the
/// suns' direct light. A sun gives only direct light where nothing lies
/// under a roof or on a skylight, so there its texels start from nothing and
/// the list is empty.
fn start(baked: &Baked, source: &Source) -> Result<Vec<Vec3>, String> {
    let (sun, sky_seen) = (baked.sun, baked.sky_seen);
    let sun_enters = sky_seen.on_pane.contains(&true) || sky_seen.roofed.iter().any(|roofed| *roofed > 0.0);
    if matches!(source, Source::Suns(_)) && !sun_enters {
        return Ok(Vec::new());
    }
    // A sun's light takes nothing from the sky's high part.
    let sky_ways = matches!(source, Source::Sky { .. }).then(|| baked.sky()).transpose()?;
    let high = |i: usize| sky_ways.as_ref().map_or(0.0, |sky| sky.high[i]);
    let level = source.on_level_ground(sun);
    Ok(super::super::parallel(baked.scene.points.len(), |i| match sky_seen.on_pane[i] {
        true => level,
        false => source.sky_light(sun, (sky_seen.whole[i], high(i)), sky_seen.roofed[i]),
    }))
}

/// Makes the light of `sources` in one trace for each bounce, or gives
/// nothing where the card has no room for so many.
fn light<'a>(baked: &Baked<'a>, sources: &[Source]) -> Result<Option<Traced<'a>>, String> {
    let Baked { passes, scene, sun, options, .. } = *baked;
    let count = scene.points.len();
    let Some(layer) = LayerPasses::new(baked.texels, sources.len(), Some(options.sky_bounce_gain)) else {
        return Ok(None);
    };
    let (sun_rays, width) = sun.width.map_or((SUN_RAYS, 0.0), |width| (SHARP_SUN_RAYS, width));
    let levels: Vec<(Vec3, bool)> = sources.iter().map(|source| (source.on_level_ground(sun), false)).collect();
    layer.lit_by(&levels);
    // Only a skylight sends light that no lightmap holds.
    let tri_light: Vec<[f32; 4]> =
        baked.skylight.iter().map(|&skylight| four(Vec3::ZERO, if skylight { 2.0 } else { 1.0 })).collect();
    passes.gpu.queue.write_buffer(&passes.tri_light, 0, &float_bytes(&tri_light));

    let mut probe_suns: Vec<Vec<Vec<Vec3>>> = vec![Vec::new(); sources.len()];
    for (k, source) in sources.iter().enumerate() {
        layer.start_from(k, &start(baked, source)?);
        let Source::Suns(suns) = source else { continue };
        for (number, &(toward, colour)) in suns.iter().enumerate() {
            layer.add_sun(passes, k, (toward, colour, width), sun_rays, 1.0 / suns.len() as f32)?;
            if number < 2 && scene.probe_range.1 > 0 {
                let mut seen = Vec::with_capacity(6 * scene.probes.len());
                passes.read(
                    MODE_SKY,
                    (scene.probe_first, 6 * scene.probes.len()),
                    (sun_rays, 0, 21),
                    (toward, width),
                    |[seen, ..]| colour * seen[0],
                    |read| seen.extend(read),
                )?;
                probe_suns[k].push(seen);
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
    layer.free_fields();
    Ok(Some(Traced { layer, probe_suns, gathered }))
}

impl Traced<'_> {
    /// The light of the source at `k` of those that were traced.
    fn lit(&mut self, baked: &Baked, k: usize, source: &Source) -> Result<Lit, String> {
        let (scene, sun, sky_seen) = (baked.scene, baked.sun, baked.sky_seen);
        let mut light = self.layer.bounced(k)?;
        light.iter_mut().zip(start(baked, source)?).for_each(|(light, start)| *light += start);
        let mut ways = self.layer.ways(k)?;
        if let Source::Sky { high, colour } = source {
            let sky_ways = baked.sky()?;
            ways = super::super::parallel(ways.len(), |i| {
                let of_high = sky_ways.high_ways[i];
                ways[i] + luma(*colour) * if *high { of_high } else { sky_ways.ways[i] - of_high }
            });
        }
        let layers = self.probe_suns.len();
        let places = (0..scene.probe_range.1)
            .map(|j| {
                let sky = (sky_seen.place_whole[j], sky_seen.place_high[j]);
                source.sky_light(sun, sky, sky_seen.place_roofed[j]) + self.gathered[j * layers + k]
            })
            .collect();
        let sunlit = matches!(source, Source::Suns(_)).then(|| self.layer.sunlit(k)).transpose()?;
        Ok(Lit { light, ways, sunlit, places, probe_suns: std::mem::take(&mut self.probe_suns[k]) })
    }
}

impl Baked<'_> {
    /// What the sky's rays gave, smoothed the first time a day asks for it.
    /// Only the parts of the sky read it, so it goes after them
    /// (`forget_sky`).
    fn sky(&self) -> Result<std::sync::Arc<SkyWays>, String> {
        let mut kept = self.sky_seen.smoothed.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(sky) = &*kept {
            return Ok(sky.clone());
        }
        let noisy = self.sky_seen.noisy.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
        let [high, ways, high_ways] = noisy.ok_or("the sky's maps are gone")?;
        let smoothed = |values: Vec<Vec3>| self.texels.smoothed(&values, layers::Reach::Bounces);
        let high = smoothed(high)?.iter().map(|share| share.x).collect();
        let sky = std::sync::Arc::new(SkyWays { high, ways: smoothed(ways)?, high_ways: smoothed(high_ways)? });
        *kept = Some(sky.clone());
        Ok(sky)
    }

    fn forget_sky(&self) {
        *self.sky_seen.noisy.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = None;
        *self.sky_seen.smoothed.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = None;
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

/// Traces `sources`, as many at a time as the card has room for, and gives
/// `take` the light of each. It ends early when `take` wants no more.
fn trace<'a>(
    baked: &Baked,
    sources: &[&'a (&'a str, Source)],
    mut take: impl FnMut(&'a str, &'a Source, Lit) -> bool,
    lap: &mut dyn FnMut(String),
) -> Result<(), String> {
    baked.texels.mark_panes(&baked.sky_seen.on_pane)?;
    let mut at_once = baked.texels.layers_at_once();
    let mut left = sources;
    while !left.is_empty() {
        if !left.iter().any(|(_, source)| matches!(source, Source::Sky { .. })) {
            baked.forget_sky();
        }
        let part = &left[..at_once.min(left.len())];
        let of: Vec<Source> = part.iter().map(|(_, source)| source.clone()).collect();
        // A sun's light is added to what is there, so a sun that the card
        // stopped halfway asks for the whole trace again.
        let lit = light(baked, &of).or_else(|error| {
            eprintln!("detail-bake: {error}. The {} parts of the day are made again", of.len());
            light(baked, &of)
        })?;
        let Some(mut traced) = lit else {
            if part.len() == 1 {
                return Err("the graphics card has no room for one part of the day".into());
            }
            at_once = part.len().div_ceil(2);
            continue;
        };
        left = &left[part.len()..];
        lap(format!("the day: the light of {} parts in one trace", part.len()));
        for (k, (name, source)) in part.iter().enumerate() {
            if !take(name, source, traced.lit(baked, k, source)?) {
                return Ok(());
            }
        }
        lap(format!("the day: handing {} sets to the writer", part.len()));
    }
    Ok(())
}

/// Makes the day's sets into `folder/day`, reusing what `kept` holds. Without
/// `lamps`, the lamps' set stands already (`KeptDay::only_suns_missing`).
pub(super) fn bake(
    day: &Day,
    baked: &Baked,
    lamps: Option<Lamps>,
    folder: &Path,
    kept: &mut KeptDay,
    lap: &mut dyn FnMut(String),
) -> Result<(), String> {
    let (scene, sun, options) = (baked.scene, baked.sun, baked.options);
    let mut sources: Vec<(&str, Source)> = sky_sources(sun);
    sources.extend(day.moments.iter().map(|moment| {
        let suns = (moment.suns.iter())
            .map(|sun| (Vec3::from_array(sun.toward).normalize(), Vec3::from_array(sun.colour).powf(GAMMA)))
            .collect();
        (moment.name.as_str(), Source::Suns(suns))
    }));
    let out = folder.join(FOLDER);
    if !kept.is_for(baked.counts, baked.tris, sun) {
        *kept = KeptDay {
            counts: baked.counts.to_vec(),
            tris: baked.tris.to_vec(),
            shape: shape_of(sun),
            ..KeptDay::default()
        };
    }
    if lamps.is_some() {
        kept.lamps = None;
    }
    let missing: Vec<&(&str, Source)> =
        sources.iter().filter(|(name, source)| !kept.stands(&out.join(name), source)).collect();
    // Every other set in the folder is another day's, or older than this one.
    for entry in std::fs::read_dir(&out).into_iter().flatten().flatten() {
        let path = entry.path();
        let stays = kept.lamps.as_ref() == Some(&path)
            || sources.iter().any(|(name, source)| path == out.join(name) && kept.stands(&path, source));
        if path.is_dir() && !stays {
            std::fs::remove_dir_all(&path).map_err(|error| format!("{}: {error}", path.display()))?;
        }
    }
    kept.written.retain(|(path, _)| path.exists());

    let set = |name, mut lit: Lit, suns| {
        let (vecs, strengths) = main_ways(&scene.points, &std::mem::take(&mut lit.ways), &lit.light);
        Set { name, lit, suns, vecs, strengths }
    };
    // The lamps' set goes first, because its light then makes room.
    let lamps = lamps.filter(|lamps| lamps.light.iter().chain(&lamps.places).any(|light| *light != Vec3::ZERO));
    if let Some(lamps) = lamps {
        let ways = baked.texels.smoothed(&lamps.ways, layers::Reach::Bounces)?;
        let lit = Lit { light: lamps.light, ways, sunlit: None, places: lamps.places, probe_suns: Vec::new() };
        write(&baked.files, &set(LAMPS, lit, Vec::new()), &out, options.b_only)?;
        kept.lamps = Some(out.join(LAMPS));
        lap("the day: the lamps' set".into());
    }
    // One thread writes a set while the card traces the next ones. It takes
    // a set only when it is done with the last, so at most two sets are in
    // memory at a time.
    let written = std::thread::scope(|scope| {
        let (send, sets) = std::sync::mpsc::sync_channel::<Set>(0);
        let (files, out) = (&baked.files, &out);
        let writer = scope.spawn(move || sets.iter().try_for_each(|set| write(files, &set, out, options.b_only)));
        let traced = trace(baked, &missing, |name, source, lit| {
            let suns = if let Source::Suns(suns) = source { suns.clone() } else { Vec::new() };
            // The writer hangs up when it fails, and its error comes below.
            send.send(set(name, lit, suns)).is_ok()
        }, lap);
        drop(send);
        writer.join().unwrap_or_else(|_| Err("the thread that writes the sets stopped".into())).and(traced)
    });
    written?;
    lap("the day: writing the last sets".into());
    kept.written.retain(|(path, _)| !missing.iter().any(|(name, _)| *path == out.join(name)));
    kept.written.extend(missing.iter().map(|(name, source)| (out.join(name), source.clone())));
    let path = out.join(INDEX);
    std::fs::write(&path, index_text(day, sun, kept.lamps.is_some())).map_err(|error| format!("{}: {error}", path.display()))
}

/// What the files of a set take beside its light. A thread of its own
/// writes them, while the card traces the next sets.
pub(super) struct Files<'a> {
    pub scene: &'a Scene,
    pub counts: &'a [bool],
    pub rings: &'a layers::Rings,
    pub probe_scales: &'a [f32],
    pub probe_refs: &'a StoredRefs,
    pub vertex_counts: &'a [bool],
    pub vertex_stored: &'a [Option<usize>],
    pub area: &'a str,
}

/// How many texels of a set's lightmaps are worked on at a time. A file takes
/// about 30 bytes for each texel while it is made.
const TEXELS_AT_ONCE: usize = 1 << 24;

/// Writes `set` into its folder of `out`, its files side by side.
fn write(files: &Files, set: &Set, out: &Path, fast: bool) -> Result<(), String> {
    let scene = files.scene;
    let folder = out.join(set.name);
    std::fs::create_dir_all(&folder).map_err(|error| format!("{}: {error}", folder.display()))?;
    let levels = super::super::file_levels(fast);
    let by_map = counted_by_map(scene.maps.len(), &scene.points, files.counts);
    let no_refs = StoredRefs { maps: Vec::new(), at: vec![None; scene.probes.len()] };
    // The largest lightmaps go first, so the threads end together. The
    // probes and the placeables follow as two more files.
    let size = |number: usize| scene.maps[number].width * scene.maps[number].height * scene.maps[number].scale.pow(2);
    let mut order: Vec<usize> = (0..scene.maps.len()).collect();
    order.sort_by_key(|&number| std::cmp::Reverse(size(number)));
    let jobs: Vec<Option<usize>> = order.into_iter().map(Some).chain([None]).collect();
    let sizes: Vec<usize> = jobs.iter().map(|job| job.map_or(0, size)).collect();
    each_parallel_within(TEXELS_AT_ONCE, &sizes, |job| {
        let Some(number) = jobs[job] else {
            return write_places(files, set, &folder, &no_refs, fast);
        };
        let linear = LinearSet {
            light: &set.lit.light,
            sunlit: set.lit.sunlit.as_deref(),
            ways: Some((&set.vecs, &set.strengths)),
        };
        write_linear(&folder, (&scene.maps[number], number, &by_map[number]), &scene.points, files.rings, &linear, levels)
    })
}

/// Writes the light of the probes and of the placeables of one set. Only the
/// lamps' set names the stored texels that a room's fill comes from.
fn write_places(baked: &Files, set: &Set, folder: &Path, no_refs: &StoredRefs, fast: bool) -> Result<(), String> {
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
            if lamps { baked.probe_refs } else { no_refs },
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
