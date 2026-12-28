//! The split light: a bake that holds an area's light in parts, which the
//! game adds up for the light it has now (`sky_now::SkyNow::baked_light`).
//!
//! Such a bake has the folder `day` (`FOLDER`), which `kjk detail-bake --day`
//! writes. Its `day.toml` lists the sets:
//!
//! - `suns`: what the suns of one moment send back from the surfaces. There is
//!   one set for each place of the suns, and the game blends the two nearest.
//! - `sky-high` and `sky-low`: the light of the sky, for the part that is
//!   brightest straight up and the part that is brightest at the horizon.
//! - `lamps`: the area's lamps.
//!
//! No set holds the suns' direct light. The game draws it live.
//!
//! The sum has the form of a bake that is not split: a lightmap with its
//! direction map, light probes and the light of the placeables' vertices.
//! `viewer::BakeFolder` gives the sum to whatever reads a bake, so no reader
//! knows whether a bake is split. An area without the folder is not touched.
//!
//! `Sum` takes texels as linear light and does not know how a set stores
//! them.

use std::collections::BTreeMap;

use asset_odyssey::lightmap::{self, HybridProbeSet};
use asset_odyssey::texture::{Encoding, TextureFacts, TextureIr};
use bevy::math::Vec3;

use crate::placeable_light::BakedPlaceable;
use crate::sky_now::{BakedLight, Sun, Suns};
use crate::stored_fill::{GAIN, GAMMA, level_of, linear_of};

/// The folder of a bake that holds its sets, one folder a set.
pub const FOLDER: &str = ::level_data::PARTS_FOLDER;
/// The file in it that says what each set holds.
pub const INDEX: &str = ::level_data::PARTS_INDEX;

fn luma(light: Vec3) -> f32 {
    light.dot(Vec3::new(0.2126, 0.7152, 0.0722))
}

/// What a set holds, with the linear colours it was made for.
#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    Suns(Vec<Sun>),
    SkyHigh(Vec3),
    SkyLow(Vec3),
    Lamps,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Set {
    pub name: String,
    pub kind: Kind,
}

/// The sets of a split bake, as `INDEX` lists them.
#[derive(Clone, Debug, PartialEq)]
pub struct Index {
    pub sets: Vec<Set>,
}

/// How much of one set the sum takes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Share {
    /// The set's number in `Index::sets`.
    pub set: usize,
    /// What its light is times.
    pub light: Vec3,
    /// How much its map of where the suns reach counts, 0 for a set that is
    /// not one of the suns'. Those of a sum's sets add up to 1.
    pub sunlit: f32,
}

#[derive(serde::Deserialize)]
struct IndexFile {
    #[serde(rename = "set", default)]
    sets: Vec<SetFile>,
}

#[derive(serde::Deserialize)]
struct SetFile {
    name: String,
    kind: String,
    colour: Option<[f32; 3]>,
    #[serde(rename = "sun", default)]
    suns: Vec<SunFile>,
}

#[derive(serde::Deserialize)]
struct SunFile {
    toward: [f32; 3],
    colour: [f32; 3],
}

impl Index {
    /// Reads the text of `INDEX`.
    pub fn parse(text: &str) -> Result<Index, String> {
        let file: IndexFile = toml::from_str(text).map_err(|error| error.to_string())?;
        let linear = |stored: [f32; 3]| Vec3::from_array(stored).max(Vec3::ZERO).powf(GAMMA);
        let mut sets = Vec::with_capacity(file.sets.len());
        for set in file.sets {
            let colour = || {
                let colour = set
                    .colour
                    .ok_or(format!("the set {} has no colour", set.name))?;
                Ok::<Vec3, String>(linear(colour))
            };
            let kind = match set.kind.as_str() {
                "suns" => {
                    let suns: Vec<Sun> = (set.suns.iter())
                        .map(|sun| {
                            let [x, y, z] = sun.toward;
                            Sun {
                                way: Vec3::new(x, z, -y).normalize_or_zero(),
                                colour: linear(sun.colour),
                            }
                        })
                        .collect();
                    if suns.is_empty() || suns.iter().any(|sun| sun.way == Vec3::ZERO) {
                        return Err(format!("the set {} has no sun", set.name));
                    }
                    Kind::Suns(suns)
                }
                "sky-high" => Kind::SkyHigh(colour()?),
                "sky-low" => Kind::SkyLow(colour()?),
                "lamps" => Kind::Lamps,
                other => {
                    return Err(format!(
                        "the set {} is of the unknown kind {other}",
                        set.name
                    ));
                }
            };
            // The name is a folder's.
            if set.name.is_empty() || set.name.contains(['/', '\\', '.']) {
                return Err(format!("{:?} is no name for a set", set.name));
            }
            sets.push(Set {
                name: set.name,
                kind,
            });
        }
        if sets.is_empty() {
            return Err("it lists no set".into());
        }
        Ok(Index { sets })
    }

    /// The light the sets were made for, with the suns of the first moment.
    pub fn made_for(&self) -> BakedLight {
        let mut light = BakedLight {
            lamps: 1.0,
            ..BakedLight::default()
        };
        for set in &self.sets {
            match &set.kind {
                Kind::Suns(suns) if light.suns.first.is_none() => {
                    light.suns = Suns {
                        first: suns.first().copied(),
                        second: suns.get(1).copied(),
                        curve: Some(Vec3::ONE),
                    };
                }
                Kind::Suns(_) | Kind::Lamps => {}
                Kind::SkyHigh(colour) => light.sky_high = *colour,
                Kind::SkyLow(colour) => light.sky_low = *colour,
            }
        }
        light
    }

    /// How much of each set makes `light`.
    pub fn shares(&self, light: &BakedLight) -> Vec<Share> {
        let over = |now: Vec3, made: Vec3| now / made.max(Vec3::splat(1e-6));
        let mut shares = Vec::new();
        for (set, kind) in self.sets.iter().map(|set| &set.kind).enumerate() {
            let times = match kind {
                Kind::Suns(_) => continue,
                Kind::SkyHigh(made) => over(light.sky_high, *made),
                Kind::SkyLow(made) => over(light.sky_low, *made),
                Kind::Lamps => Vec3::splat(light.lamps),
            };
            shares.push(Share {
                set,
                light: times,
                sunlit: 0.0,
            });
        }
        let now: Vec<Sun> = light.suns.iter().collect();
        let all = |suns: &[Sun]| suns.iter().map(|sun| sun.colour).sum::<Vec3>();
        for (set, share) in self.nearest(&now) {
            let Kind::Suns(made) = &self.sets[set].kind else {
                continue;
            };
            shares.push(Share {
                set,
                light: over(all(&now), all(made)) * share,
                sunlit: share,
            });
        }
        shares
    }

    /// The set made for the place of the suns nearest `now`, and the nearest
    /// one on the other side of `now`, with the share of each.
    fn nearest(&self, now: &[Sun]) -> Vec<(usize, f32)> {
        // The suns of a moment move together, so the one that moved the
        // farthest says how far apart two moments are.
        let apart = |a: &[Sun], b: &[Sun]| {
            (a.iter().zip(b))
                .map(|(a, b)| a.way.angle_between(b.way))
                .fold(0.0f32, f32::max)
        };
        if now.is_empty() {
            return Vec::new();
        }
        let mut sets: Vec<(usize, &[Sun], f32)> = (self.sets.iter().enumerate())
            .filter_map(|(number, set)| match &set.kind {
                Kind::Suns(suns) => Some((number, suns.as_slice(), apart(suns, now))),
                _ => None,
            })
            .collect();
        sets.sort_by(|a, b| a.2.total_cmp(&b.2));
        let Some(&(first, suns, to_first)) = sets.first() else {
            return Vec::new();
        };
        let other = (sets[1..].iter()).find(|(_, other, to_other)| apart(suns, other) > *to_other);
        match other {
            Some(&(second, _, to_second)) if to_first > 1e-4 => {
                let share = to_first / (to_first + to_second);
                vec![(first, 1.0 - share), (second, share)]
            }
            _ => vec![(first, 1.0)],
        }
    }
}

/// Whether the light added up for `shown` still stands for `now`, within what
/// nobody sees.
pub fn still_shows(shown: &[Share], now: &[Share]) -> bool {
    const LEAST: f32 = 0.01;
    let of = |shares: &[Share], set: usize| {
        (shares.iter().find(|share| share.set == set))
            .map_or((Vec3::ZERO, 0.0), |share| (share.light, share.sunlit))
    };
    shown.iter().chain(now).all(|share| {
        let ((a, a_sunlit), (b, b_sunlit)) = (of(shown, share.set), of(now, share.set));
        (a - b).abs().max_element() < LEAST && (a_sunlit - b_sunlit).abs() < LEAST
    })
}

/// Texels in rows: the width, the height, and what each holds.
pub struct Texels<F: Fn(usize) -> [f32; 4]> {
    pub width: usize,
    pub height: usize,
    pub at: F,
}

/// The sum of one lightmap and of its direction map over the sets.
#[derive(Default)]
pub struct Sum {
    width: usize,
    height: usize,
    /// The linear light, and the share of the suns that reaches the texel.
    light: Vec<[f32; 4]>,
    sunlit: f32,
    ways: Option<Ways>,
}

struct Ways {
    width: usize,
    height: usize,
    /// The ways the light comes from (Bevy's space), as long as it is strong.
    ways: Vec<Vec3>,
}

impl Sum {
    /// Adds a set's lightmap (linear light and the suns' share) and its
    /// direction map (a unit vector and how much of the light comes that way).
    /// Every set's maps have the same size.
    pub fn add<L, W>(
        &mut self,
        share: &Share,
        light: &Texels<L>,
        ways: Option<&Texels<W>>,
    ) -> Result<(), String>
    where
        L: Fn(usize) -> [f32; 4],
        W: Fn(usize) -> [f32; 4],
    {
        if self.light.is_empty() {
            (self.width, self.height) = (light.width, light.height);
            self.light = vec![[0.0; 4]; light.width * light.height];
        }
        if (self.width, self.height) != (light.width, light.height) {
            return Err("its sets have lightmaps of different sizes".into());
        }
        let times = share.light;
        for (i, sum) in self.light.iter_mut().enumerate() {
            let [r, g, b, sunlit] = (light.at)(i);
            sum[0] += r * times.x;
            sum[1] += g * times.y;
            sum[2] += b * times.z;
            sum[3] += sunlit * share.sunlit;
        }
        self.sunlit += share.sunlit;
        let Some(ways) = ways else { return Ok(()) };
        let sum = self.ways.get_or_insert_with(|| Ways {
            width: ways.width,
            height: ways.height,
            ways: vec![Vec3::ZERO; ways.width * ways.height],
        });
        if (sum.width, sum.height) != (ways.width, ways.height) {
            return Err("its sets have direction maps of different sizes".into());
        }
        let size = (self.width, self.height);
        for (i, sum) in sum.ways.iter_mut().enumerate() {
            let [x, y, z, strength] = (ways.at)(i);
            let mean = mean_under(size, (ways.width, ways.height), i, |at| {
                let [r, g, b, _] = (light.at)(at);
                Vec3::new(r, g, b)
            });
            *sum += Vec3::new(x, y, z) * (strength * luma(mean * times));
        }
        Ok(())
    }

    /// The finished lightmap and its direction map. `None` when nothing was
    /// added.
    pub fn finish(self) -> Option<(TextureIr, Option<TextureIr>)> {
        let Sum {
            width,
            height,
            light,
            sunlit,
            ways,
        } = self;
        if light.is_empty() {
            return None;
        }
        let ways = ways.map(|sum| {
            let mut bytes = Vec::with_capacity(sum.ways.len() * 4);
            for (i, way) in sum.ways.iter().enumerate() {
                let mean = mean_under((width, height), (sum.width, sum.height), i, |at| {
                    let [r, g, b, _] = light[at];
                    Vec3::new(r, g, b)
                });
                let strength = way.length() / luma(mean).max(1e-4);
                bytes.extend(lightmap::encode_dir_pixel(way.to_array(), strength));
            }
            texture((sum.width, sum.height), Encoding::Rgba8, vec![bytes])
        });
        let mut texels = Vec::with_capacity(light.len() * 8);
        for [r, g, b, reached] in &light {
            // Without a set of suns every texel counts as in the sun, as in a
            // bake without suns.
            let reached = if sunlit > 0.0 { reached / sunlit } else { 1.0 };
            texels.extend_from_slice(&lightmap::pack_texel([*r, *g, *b, reached]));
        }
        let mips = lightmap::with_mips_rgba16f(texels, width as u32, height as u32)?;
        Some((texture((width, height), Encoding::Rgba16Float, mips), ways))
    }
}

fn texture((width, height): (usize, usize), encoding: Encoding, mips: Vec<Vec<u8>>) -> TextureIr {
    let mut facts = TextureFacts::from_txi(&fmt_odyssey::txi::Txi::default(), true);
    facts.clamp = true;
    TextureIr {
        width: width as u32,
        height: height as u32,
        encoding,
        mips,
        cube: false,
        frames: 1,
        facts,
        faces: Vec::new(),
        frame_mips: Vec::new(),
    }
}

/// The mean of the texels of a map of size `whole` that lie under texel `i` of
/// a map of the smaller size `small`.
fn mean_under(
    whole: (usize, usize),
    small: (usize, usize),
    i: usize,
    at: impl Fn(usize) -> Vec3,
) -> Vec3 {
    let (x, y) = (i % small.0, i / small.0);
    let span = |at: usize, whole: usize, small: usize| {
        let first = at * whole / small;
        first..((at + 1) * whole / small).max(first + 1).min(whole)
    };
    let (mut sum, mut count) = (Vec3::ZERO, 0.0);
    for row in span(y, whole.1, small.1) {
        for column in span(x, whole.0, small.0) {
            sum += at(row * whole.0 + column);
            count += 1.0;
        }
    }
    sum / f32::max(count, 1.0)
}

/// The light probes of the sets together. The places, the rooms and the scale
/// of the lamps are the same in each.
pub fn add_probes(sets: Vec<(Share, HybridProbeSet)>) -> Result<HybridProbeSet, String> {
    // Only the lamps' set names the stored texels that a room's fill comes
    // from, by their numbers in its own list of maps.
    let maps = (sets.iter())
        .find(|(_, set)| !set.maps.is_empty())
        .map(|(_, set)| set.maps.clone());
    // The suns that the probes name are those of the nearest moment.
    let suns = (sets.iter())
        .filter(|(share, _)| share.sunlit > 0.0)
        .max_by(|a, b| a.0.sunlit.total_cmp(&b.0.sunlit))
        .map(|(_, set)| (set.sun1, set.sun2));
    let mut sets = sets.into_iter();
    let (share, mut sum) = sets.next().ok_or("it has no probes")?;
    let scale = |probe: &mut lightmap::HybridProbeRecord, share: &Share| {
        for side in &mut probe.indirect {
            *side = (Vec3::from_array(*side) * share.light).to_array();
        }
        probe.sun1_vis *= share.sunlit;
        probe.sun2_vis *= share.sunlit;
    };
    sum.probes.iter_mut().for_each(|probe| scale(probe, &share));
    for (share, set) in sets {
        if set.format != sum.format
            || set.rooms != sum.rooms
            || set.probes.len() != sum.probes.len()
        {
            return Err("its sets have different probes".into());
        }
        for (sum, mut probe) in sum.probes.iter_mut().zip(set.probes) {
            scale(&mut probe, &share);
            for (sum, side) in sum.indirect.iter_mut().zip(probe.indirect) {
                *sum = (Vec3::from_array(*sum) + Vec3::from_array(side)).to_array();
            }
            sum.sun1_vis += probe.sun1_vis;
            sum.sun2_vis += probe.sun2_vis;
            sum.stored_ref = sum.stored_ref.or(probe.stored_ref);
        }
    }
    sum.maps = maps.unwrap_or(Vec::new());
    (sum.sun1, sum.sun2) = suns.unwrap_or((None, None));
    Ok(sum)
}

/// The light on the placeables' vertices from the sets together. A set stores
/// it as a level, half as bright as it shows.
pub fn add_placeables(
    sets: Vec<(Share, BTreeMap<u32, BakedPlaceable>)>,
) -> BTreeMap<u32, BakedPlaceable> {
    let mut sum: BTreeMap<u32, BakedPlaceable> = BTreeMap::new();
    for (share, set) in sets {
        for (object, light) in set {
            let of = sum.entry(object).or_default();
            if of.meshes.len() < light.meshes.len() {
                of.meshes.resize(light.meshes.len(), None);
            }
            for (sum, mesh) in of.meshes.iter_mut().zip(light.meshes) {
                let Some(mesh) = mesh else { continue };
                let sum = sum.get_or_insert_with(|| vec![[0.0; 3]; mesh.len()]);
                for (sum, level) in sum.iter_mut().zip(mesh) {
                    let light = linear_of(Vec3::from_array(level) * GAIN) * share.light;
                    *sum = (Vec3::from_array(*sum) + light).to_array();
                }
            }
        }
    }
    for light in sum
        .values_mut()
        .flat_map(|of| of.meshes.iter_mut().flatten().flatten())
    {
        *light = (level_of(Vec3::from_array(*light)) / GAIN).to_array();
    }
    sum
}
