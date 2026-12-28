//! The skin of a face: a base picture, a tone, and layers of makeup, freckles,
//! stubble and wrinkles. It makes the same pictures from the same recipe as
//! `tools/hero_human/skin_layers.py`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use serde::{Deserialize, Serialize};

/// What a layer does when the recipe gives only an amount.
#[derive(Debug, Clone, Copy)]
pub(crate) struct LayerDef {
    pub(crate) id: &'static str,
    pub(crate) label: &'static str,
    pub(crate) group: &'static str,
    pub(crate) color: [f32; 3],
    pub(crate) amount: f32,
    pub(crate) rough: f32,
    /// How much of its picture's relief the skin gets. The picture of a layer
    /// with a height is a normal map with green up, and it has no colour.
    pub(crate) height: Option<f32>,
}

const fn paint(
    id: &'static str,
    label: &'static str,
    group: &'static str,
    color: [f32; 3],
    amount: f32,
    rough: f32,
) -> LayerDef {
    LayerDef {
        id,
        label,
        group,
        color,
        amount,
        rough,
        height: None,
    }
}

const fn fold(id: &'static str, label: &'static str, height: f32) -> LayerDef {
    LayerDef {
        id,
        label,
        group: "Wrinkles",
        color: [0.0; 3],
        amount: 1.0,
        rough: 0.0,
        height: Some(height),
    }
}

/// The colour of this layer is meant for the fairest skin, and the skin's tone
/// changes it too.
const ON_TONE: &str = "foundation";

/// All layers, in the order in which they go on the skin.
#[rustfmt::skip]
pub(crate) const LAYERS: [LayerDef; 16] = [
    paint("redness", "Redness", "Complexion", [0.74, 0.40, 0.34], 0.35, 0.0),
    paint("foundation", "Foundation", "Makeup", [0.80, 0.65, 0.58], 0.4, 0.0),
    paint("blush", "Blush", "Makeup", [0.80, 0.42, 0.40], 0.3, 0.0),
    paint("lipstick", "Lipstick", "Makeup", [0.62, 0.30, 0.29], 0.6, -0.08),
    paint("eyeshadow", "Eyeshadow", "Makeup", [0.34, 0.22, 0.22], 0.5, 0.0),
    paint("smoky_eye", "Smoky eyes", "Makeup", [0.17, 0.12, 0.12], 0.6, 0.0),
    paint("eyeliner", "Eyeliner", "Makeup", [0.07, 0.05, 0.05], 0.9, 0.0),
    paint("eye_socket_dark", "Dark eye sockets", "Complexion", [0.50, 0.32, 0.30], 0.25, 0.0),
    paint("freckles", "Freckles", "Complexion", [0.60, 0.35, 0.19], 0.4, 0.0),
    paint("moles", "Moles", "Complexion", [0.24, 0.13, 0.10], 0.8, 0.0),
    paint("stubble", "Stubble", "Beard and scalp", [0.23, 0.18, 0.16], 0.5, 0.05),
    paint("scalp_hair", "Scalp hair", "Beard and scalp", [0.13, 0.09, 0.07], 0.8, 0.10),
    paint("scar_brow", "Scar through the brow", "Complexion", [0.84, 0.62, 0.55], 0.7, -0.05),
    fold("wrinkles_forehead", "Forehead wrinkles", 1.0),
    fold("wrinkles_eyes", "Eye wrinkles", 1.0),
    fold("wrinkles_mouth", "Mouth wrinkles", 1.0),
];

pub(crate) fn layer(id: &str) -> Option<&'static LayerDef> {
    LAYERS.iter().find(|def| def.id == id)
}

/// A layer in a recipe: only its amount, or some of its values.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub(crate) enum Layer {
    Amount(f32),
    Values {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        color: Option<[f32; 3]>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        amount: Option<f32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        rough: Option<f32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        height: Option<f32>,
    },
}

impl Layer {
    pub(crate) fn amount(&self, def: &LayerDef) -> f32 {
        match self {
            Self::Amount(amount) => *amount,
            Self::Values { amount, .. } => amount.unwrap_or(def.amount),
        }
    }

    pub(crate) fn color(&self, def: &LayerDef) -> [f32; 3] {
        match self {
            Self::Values { color: Some(c), .. } => *c,
            _ => def.color,
        }
    }

    fn rough(&self, def: &LayerDef) -> f32 {
        match self {
            Self::Values { rough: Some(x), .. } => *x,
            _ => def.rough,
        }
    }

    fn height(&self, def: &LayerDef) -> Option<f32> {
        match self {
            Self::Values {
                height: Some(x), ..
            } => Some(*x),
            _ => def.height,
        }
    }

    pub(crate) fn set_amount(&mut self, value: f32) {
        match self {
            Self::Amount(amount) => *amount = value,
            Self::Values { amount, .. } => *amount = Some(value),
        }
    }

    pub(crate) fn set_color(&mut self, value: [f32; 3]) {
        match self {
            Self::Amount(amount) => {
                *self = Self::Values {
                    color: Some(value),
                    amount: Some(*amount),
                    rough: None,
                    height: None,
                };
            }
            Self::Values { color, .. } => *color = Some(value),
        }
    }
}

/// The recipe of a face's skin, as character files store it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct Recipe {
    /// The skin of a finished character to start from. An empty text is the
    /// plain skin of the gender.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub(crate) base: String,
    /// What the base picture's colour is multiplied by.
    #[serde(default = "white")]
    pub(crate) tone: [f32; 3],
    /// How deep the pores and the fine lines of the base picture are. 1 is
    /// the picture as it is, and 0 is smooth skin.
    #[serde(default = "whole", skip_serializing_if = "is_whole")]
    pub(crate) pores: f32,
    #[serde(default)]
    pub(crate) layers: BTreeMap<String, Layer>,
}

fn white() -> [f32; 3] {
    [1.0; 3]
}

fn whole() -> f32 {
    1.0
}

fn is_whole(x: &f32) -> bool {
    *x == 1.0
}

impl Default for Recipe {
    fn default() -> Self {
        Self {
            base: String::new(),
            tone: white(),
            pores: whole(),
            layers: BTreeMap::new(),
        }
    }
}

/// Where the pictures of a face lie.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Folders {
    /// `face_color.png` and the other base pictures.
    pub(crate) face: PathBuf,
    /// The masks of the layers.
    pub(crate) layers: PathBuf,
    /// The scalp mask of the hair style, in place of the face's own.
    pub(crate) scalp: Option<PathBuf>,
    /// The mask of the painted hair below a beard, in place of the stubble.
    pub(crate) stubble: Option<PathBuf>,
}

/// One channel or more of a square picture, rows from the top.
#[derive(Debug, Clone)]
struct Picture {
    size: usize,
    channels: usize,
    data: Vec<u8>,
}

impl Picture {
    fn read(path: &Path, channels: usize) -> Result<Self, String> {
        let mut reader =
            image::ImageReader::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
        reader.no_limits();
        let picture = reader
            .decode()
            .map_err(|e| format!("{}: {e}", path.display()))?;
        let size = picture.width() as usize;
        if picture.height() as usize != size {
            return Err(format!("{} is not square", path.display()));
        }
        let data = if channels == 1 {
            picture.into_luma8().into_raw()
        } else {
            picture.into_rgb8().into_raw()
        };
        Ok(Self {
            size,
            channels,
            data,
        })
    }

    fn sized(self, size: usize) -> Self {
        if self.size == size {
            return self;
        }
        let taps = Taps::new(self.size, size);
        let mut data = vec![0u8; size * size * self.channels];
        let row = size * self.channels;
        bands(&mut data, row, |from, out| {
            self.resize_rows(&taps, from, out);
        });
        Self {
            size,
            channels: self.channels,
            data,
        }
    }

    /// Writes the rows from `from` on of this picture at the size of `taps`.
    /// The width is changed first and rounded to whole steps, and the height
    /// after it, as the Python picture library does.
    fn resize_rows(&self, taps: &Taps, from: usize, out: &mut [u8]) {
        let (n, wide) = (self.channels, taps.starts.len() * self.channels);
        let rows = out.len() / wide;
        let first = taps.starts[from];
        let last = taps.starts[from + rows - 1] + taps.width;
        let last = last.min(self.size);
        let mut narrow = vec![0u8; (last - first) * wide];
        for (y, line) in narrow.chunks_exact_mut(wide).enumerate() {
            let src = &self.data[(first + y) * self.size * n..][..self.size * n];
            for (x, texel) in line.chunks_exact_mut(n).enumerate() {
                let (start, weights) = taps.at(x);
                for (c, out) in texel.iter_mut().enumerate() {
                    let mut sum = HALF;
                    for (k, w) in weights.iter().enumerate() {
                        let at = start + k;
                        if at < self.size {
                            sum += i32::from(src[at * n + c]) * w;
                        }
                    }
                    *out = to_step(sum);
                }
            }
        }
        for (y, line) in out.chunks_exact_mut(wide).enumerate() {
            let (start, weights) = taps.at(from + y);
            let mut sums = vec![HALF; wide];
            for (k, w) in weights.iter().enumerate() {
                let at = start + k;
                if *w == 0 || at >= last {
                    continue;
                }
                let src = &narrow[(at - first) * wide..][..wide];
                for (sum, s) in sums.iter_mut().zip(src) {
                    *sum += i32::from(*s) * w;
                }
            }
            for (out, sum) in line.iter_mut().zip(&sums) {
                *out = to_step(*sum);
            }
        }
    }
}

/// How many binary places the weights of `Taps` have.
const PLACES: u32 = 22;
/// Half a step of a picture, so that `to_step` rounds.
const HALF: i32 = 1 << (PLACES - 1);

fn to_step(x: i32) -> u8 {
    (x >> PLACES).clamp(0, 255) as u8
}

/// The weights that change a line's length, by the Lanczos window with three
/// lobes. They are whole numbers, as in the Python picture library, because
/// other rounding would give some texels a different step.
struct Taps {
    starts: Vec<usize>,
    /// How many weights each new texel has.
    width: usize,
    weights: Vec<i32>,
}

impl Taps {
    fn new(from: usize, to: usize) -> Self {
        let scale = from as f64 / to as f64;
        let wide = scale.max(1.0);
        let reach = 3.0 * wide;
        let width = reach.ceil() as usize * 2 + 1;
        let window = |x: f64| {
            let sinc = |x: f64| {
                if x == 0.0 {
                    1.0
                } else {
                    let x = x * std::f64::consts::PI;
                    x.sin() / x
                }
            };
            if (-3.0..3.0).contains(&x) {
                sinc(x) * sinc(x / 3.0)
            } else {
                0.0
            }
        };
        let (mut starts, mut weights) = (Vec::new(), Vec::new());
        for x in 0..to {
            let middle = (x as f64 + 0.5) * scale;
            let first = ((middle - reach + 0.5) as i64).max(0) as usize;
            let last = ((middle + reach + 0.5) as usize).min(from);
            let mut line = vec![0.0f64; width];
            for (k, w) in line.iter_mut().enumerate().take(last - first) {
                *w = window(((first + k) as f64 - middle + 0.5) / wide);
            }
            let sum: f64 = line.iter().sum();
            starts.push(first);
            let one = f64::from(1 << PLACES);
            weights.extend(line.iter().map(|w| (w / sum * one).round() as i32));
        }
        Self {
            starts,
            width,
            weights,
        }
    }

    fn at(&self, x: usize) -> (usize, &[i32]) {
        (
            self.starts[x],
            &self.weights[x * self.width..][..self.width],
        )
    }
}

/// How many threads share the work on one picture.
fn threads() -> usize {
    std::thread::available_parallelism().map_or(4, |n| (n.get() / 2).clamp(1, 8))
}

/// Splits a picture into bands of whole rows and works on them side by side.
/// `work` gets the number of the band's first row.
pub(crate) fn bands<T: Send>(data: &mut [T], row: usize, work: impl Fn(usize, &mut [T]) + Sync) {
    let rows = data.len() / row;
    let each = rows.div_ceil(threads()).max(1);
    std::thread::scope(|scope| {
        for (band, part) in data.chunks_mut(each * row).enumerate() {
            let work = &work;
            scope.spawn(move || work(band * each, part));
        }
    });
}

/// The base pictures of a face at one size.
#[derive(Debug)]
struct Base {
    size: usize,
    color: Picture,
    rough: Picture,
    normal: Picture,
    /// How deep a texel lies in a fold, and how thin the skin is, as the
    /// engine's map stores them.
    cavity: Picture,
    thin: Picture,
}

/// The masks of the layers, at the size that their files have.
type Masks = BTreeMap<&'static str, Arc<Mask>>;

#[derive(Debug)]
struct Mask {
    picture: Picture,
    /// The first and the last row with something in it.
    rows: std::ops::Range<usize>,
}

/// The pictures that a recipe makes, rows from the top: `color` and `normal`
/// with three channels, `rough` with one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Maps {
    pub(crate) size: usize,
    pub(crate) color: Vec<u8>,
    pub(crate) rough: Vec<u8>,
    pub(crate) normal: Vec<u8>,
}

/// The pictures of one face in memory, ready to be mixed.
#[derive(Debug)]
pub(crate) struct Mixer {
    folders: Folders,
    bases: Vec<Base>,
    masks: Masks,
    /// The blurred brightness of the base picture, for a size and a tone.
    blurred: Vec<(usize, [f32; 3], Vec<u8>)>,
    /// What the stored colour is multiplied by before the tone.
    gain: [f32; 3],
}

/// The `gain` in the `skin.json` of a skin. A dark skin is stored for a pale
/// body, and its light parts would not fit into a picture without this.
fn gain_of(face: &Path) -> [f32; 3] {
    #[derive(Default, Deserialize)]
    struct Facts {
        gain: Option<[f32; 3]>,
    }
    std::fs::read(face.join("skin.json"))
        .ok()
        .and_then(|text| serde_json::from_slice::<Facts>(&text).ok())
        .and_then(|facts| facts.gain)
        .unwrap_or([1.0; 3])
}

fn times(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    std::array::from_fn(|c| a[c] * b[c])
}

/// The size of the pictures that are shown while a colour is dragged.
pub(crate) const QUICK_SIZE: usize = 1024;

impl Mixer {
    /// Reads the base pictures of a face. The masks are read when a recipe
    /// first asks for them.
    pub(crate) fn open(folders: Folders) -> Result<Self, String> {
        let names = [
            ("color", 3),
            ("rough", 1),
            ("normal", 3),
            ("cavity", 1),
            ("thin", 1),
        ];
        let read = |(name, channels): (&str, usize)| {
            Picture::read(&folders.face.join(format!("face_{name}.png")), channels)
        };
        let mut pictures: Vec<Result<Picture, String>> = std::thread::scope(|scope| {
            let jobs = names.map(|name| scope.spawn(move || read(name)));
            jobs.into_iter()
                .map(|job| {
                    job.join()
                        .unwrap_or_else(|_| Err("reading a skin picture failed".into()))
                })
                .collect()
        });
        let mut next = || pictures.remove(0);
        let (color, rough, normal) = (next()?, next()?, next()?);
        let size = color.size;
        let (cavity, thin) = (next()?.sized(size), next()?.sized(size));
        let base = Base {
            size,
            rough: rough.sized(size),
            normal: normal.sized(size),
            color,
            cavity,
            thin: Picture {
                data: thin.data.iter().map(|x| thinness(*x)).collect(),
                ..thin
            },
        };
        Ok(Self {
            gain: gain_of(&folders.face),
            folders,
            bases: vec![base],
            masks: Masks::new(),
            blurred: Vec::new(),
        })
    }

    pub(crate) fn folders(&self) -> &Folders {
        &self.folders
    }

    /// Takes the masks of another hair style and another beard.
    pub(crate) fn set_styles(&mut self, folders: &Folders) {
        for (own, new, layer) in [
            (&mut self.folders.scalp, &folders.scalp, "scalp_hair"),
            (&mut self.folders.stubble, &folders.stubble, "stubble"),
        ] {
            if own != new {
                own.clone_from(new);
                self.masks.remove(layer);
            }
        }
    }

    pub(crate) fn full_size(&self) -> usize {
        self.bases[0].size
    }

    fn prepare(&mut self, recipe: &Recipe, size: usize) -> Result<usize, String> {
        for def in &LAYERS {
            if !recipe.layers.contains_key(def.id) || self.masks.contains_key(def.id) {
                continue;
            }
            let (tail, channels, empty) = match def.height {
                Some(_) => ("_n", 3, FLAT),
                None => ("", 1, 0),
            };
            let own = (self.folders.layers).join(format!("{}{tail}.png", def.id));
            let path = match def.id {
                "scalp_hair" => self.folders.scalp.clone(),
                "stubble" => self.folders.stubble.clone(),
                _ => None,
            }
            .unwrap_or(own);
            let picture = Picture::read(&path, channels)?;
            // Blue is full where the skin is flat, so only red and green count.
            let full = |row: &&[u8]| {
                (row.chunks_exact(channels))
                    .any(|texel| texel[..channels.div_ceil(2)].iter().any(|x| *x != empty))
            };
            let row = picture.size * channels;
            let lines: Vec<&[u8]> = picture.data.chunks_exact(row).collect();
            let first = lines.iter().position(full).unwrap_or(0);
            let last = lines.iter().rposition(full).map_or(0, |at| at + 1);
            let mask = Mask {
                picture,
                rows: first..last,
            };
            self.masks.insert(def.id, Arc::new(mask));
        }
        let at = match self.bases.iter().position(|base| base.size == size) {
            Some(at) => at,
            None => {
                let full = &self.bases[0];
                let sized = |p: &Picture| p.clone().sized(size);
                let base = Base {
                    size,
                    color: sized(&full.color),
                    rough: sized(&full.rough),
                    normal: sized(&full.normal),
                    cavity: sized(&full.cavity),
                    thin: sized(&full.thin),
                };
                self.bases.push(base);
                self.bases.len() - 1
            }
        };
        let known = (self.blurred.iter()).any(|(s, tone, _)| (*s, *tone) == (size, recipe.tone));
        let colours = LAYERS
            .iter()
            .any(|def| def.height.is_none() && recipe.layers.contains_key(def.id));
        if !known && colours {
            let blur = blurred_light(&self.bases[at].color, times(recipe.tone, self.gain));
            self.blurred.retain(|(s, _, _)| *s != size);
            self.blurred.push((size, recipe.tone, blur));
        }
        Ok(at)
    }

    /// The finished pictures of `recipe` at `size` texels. When `stop`
    /// becomes true, the work ends early and the pictures are not complete.
    pub(crate) fn compose(
        &mut self,
        recipe: &Recipe,
        size: usize,
        stop: &AtomicBool,
    ) -> Result<Maps, String> {
        if let Some(id) = recipe.layers.keys().find(|id| layer(id).is_none()) {
            return Err(format!("unknown skin layer {id}"));
        }
        let at = self.prepare(recipe, size)?;
        let base = &self.bases[at];
        let blur = (self.blurred.iter())
            .find(|(s, tone, _)| (*s, *tone) == (size, recipe.tone))
            .map(|(_, _, blur)| blur.as_slice());
        let layers: Vec<(&LayerDef, &Layer, &Mask, Taps)> = LAYERS
            .iter()
            .filter_map(|def| {
                let layer = recipe.layers.get(def.id)?;
                let mask = self.masks.get(def.id)?;
                Some((def, layer, &**mask, Taps::new(mask.picture.size, size)))
            })
            .collect();
        let mut rows: Vec<[u8; 7]> = vec![[0; 7]; size * size];
        let gain = self.gain;
        bands(&mut rows, size, |from, out| {
            compose_rows(base, blur, recipe, gain, &layers, stop, from, out);
        });
        let mut maps = Maps {
            size,
            color: vec![0; size * size * 3],
            rough: vec![0; size * size],
            normal: vec![0; size * size * 3],
        };
        for (at, texel) in rows.iter().enumerate() {
            maps.color[at * 3..at * 3 + 3].copy_from_slice(&texel[..3]);
            maps.rough[at] = texel[3];
            maps.normal[at * 3..at * 3 + 3].copy_from_slice(&texel[4..]);
        }
        Ok(maps)
    }

    /// The engine's three pictures of `recipe`: the colour, the normals, and
    /// the map of roughness, thinness and folds. Only the ones in `wanted` are
    /// made.
    pub(crate) fn engine(
        &mut self,
        recipe: &Recipe,
        size: usize,
        wanted: [bool; 3],
        stop: &AtomicBool,
    ) -> Result<EngineMaps, String> {
        let maps = self.compose(recipe, size, stop)?;
        let at = self.prepare(recipe, size)?;
        let base = &self.bases[at];
        Ok(EngineMaps {
            size,
            color: wanted[0].then(|| {
                texels(size, |i| {
                    [
                        maps.color[i * 3],
                        maps.color[i * 3 + 1],
                        maps.color[i * 3 + 2],
                        255,
                    ]
                })
            }),
            normal: wanted[1].then(|| {
                texels(size, |i| {
                    let n = &maps.normal[i * 3..i * 3 + 3];
                    [n[0], n[1], n[2], 255]
                })
            }),
            rm: wanted[2].then(|| {
                texels(size, |i| {
                    [maps.rough[i], base.thin.data[i], base.cavity.data[i], 0]
                })
            }),
        })
    }

    /// The bytes of memory that the pictures take.
    pub(crate) fn bytes(&self) -> usize {
        let base = |b: &Base| {
            [&b.color, &b.rough, &b.normal, &b.cavity, &b.thin]
                .iter()
                .map(|p| p.data.len())
                .sum::<usize>()
        };
        self.bases.iter().map(base).sum::<usize>()
            + self
                .masks
                .values()
                .map(|m| m.picture.data.len())
                .sum::<usize>()
            + self.blurred.iter().map(|(_, _, b)| b.len()).sum::<usize>()
    }
}

/// Pictures with four channels, rows from the top. A picture that nobody asked
/// for is left out.
#[derive(Debug, Clone)]
pub(crate) struct EngineMaps {
    pub(crate) size: usize,
    pub(crate) color: Option<Vec<u8>>,
    pub(crate) normal: Option<Vec<u8>>,
    pub(crate) rm: Option<Vec<u8>>,
}

fn texels(size: usize, texel: impl Fn(usize) -> [u8; 4] + Sync) -> Vec<u8> {
    let mut out = vec![0u8; size * size * 4];
    bands(&mut out, size * 4, |from, rows| {
        for (i, out) in rows.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            *out = texel(from * size + i);
        }
    });
    out
}

/// How thin the skin is, from the picture's grey, as the engine wants it.
fn thinness(grey: u8) -> u8 {
    let t = ((f32::from(grey) / 255.0 - 0.45) / 0.55).clamp(0.0, 1.0);
    ((t * t * (3.0 - 2.0 * t)) * 255.0 + 0.5) as u8
}

const LIGHT: [f32; 3] = [0.3, 0.59, 0.11];

/// The red and the green of a normal map where the skin is flat.
const FLAT: u8 = 128;

/// The brightness of the toned base picture, blurred over a hundredth of
/// its width. A layer keeps the skin's pores by comparing against it.
fn blurred_light(color: &Picture, tone: [f32; 3]) -> Vec<u8> {
    let size = color.size;
    let mut light = vec![0u8; size * size];
    bands(&mut light, size, |from, out| {
        for (i, out) in out.iter_mut().enumerate() {
            let at = (from * size + i) * 3;
            let sum: f32 = (0..3)
                .map(|c| f32::from(color.data[at + c]) / 255.0 * tone[c] * LIGHT[c])
                .sum();
            *out = (sum.clamp(0.0, 1.0) * 255.0) as u8;
        }
    });
    let radius = box_radius(size as f32 / 400.0);
    for _ in 0..2 {
        blur_lines(&mut light, size, radius);
        light = turned(&light, size);
    }
    light
}

/// The size of the box that gives nearly a Gaussian blur when it is used
/// three times, as the Python picture library picks it.
fn box_radius(radius: f32) -> f32 {
    let spread = radius * radius / 3.0;
    let whole = (((12.0 * spread + 1.0).sqrt() - 1.0) / 2.0).floor();
    let part = (2.0 * whole + 1.0) * (whole * (whole + 1.0) - 3.0 * spread)
        / (6.0 * (spread - (whole + 1.0) * (whole + 1.0)));
    whole + part
}

fn blur_lines(data: &mut [u8], size: usize, radius: f32) {
    let whole = radius as usize;
    let one = (1u32 << 24) as f32;
    let share = (one / (radius * 2.0 + 1.0)) as u64;
    let edge = ((1u64 << 24) - (whole as u64 * 2 + 1) * share) / 2;
    bands(data, size, |_, rows| {
        let mut line = vec![0u8; size];
        for row in rows.chunks_exact_mut(size) {
            for _ in 0..3 {
                line.copy_from_slice(row);
                let at = |i: isize| u64::from(line[i.clamp(0, size as isize - 1) as usize]);
                let r = whole as isize;
                let mut sum: u64 = (-r..=r).map(at).sum();
                for (x, out) in row.iter_mut().enumerate() {
                    let x = x as isize;
                    let (left, right) = (at(x - r - 1), at(x + r + 1));
                    *out = ((sum * share + (left + right) * edge + (1 << 23)) >> 24) as u8;
                    sum = sum + right - at(x - r);
                }
            }
        }
    });
}

/// The picture with its rows and columns swapped.
fn turned(data: &[u8], size: usize) -> Vec<u8> {
    let mut out = vec![0u8; size * size];
    bands(&mut out, size, |from, rows| {
        // Small squares keep both pictures in the processor's cache.
        let count = rows.len() / size;
        for y0 in (0..count).step_by(64) {
            for x0 in (0..size).step_by(64) {
                for y in y0..(y0 + 64).min(count) {
                    for x in x0..(x0 + 64).min(size) {
                        rows[y * size + x] = data[x * size + from + y];
                    }
                }
            }
        }
    });
    out
}

/// Mixes the rows from `from` on. Each texel holds the colour, the roughness
/// and the normal.
#[allow(clippy::too_many_arguments)]
fn compose_rows(
    base: &Base,
    blur: Option<&[u8]>,
    recipe: &Recipe,
    gain: [f32; 3],
    layers: &[(&LayerDef, &Layer, &Mask, Taps)],
    stop: &AtomicBool,
    from: usize,
    out: &mut [[u8; 7]],
) {
    let (size, tone) = (base.size, recipe.tone);
    let stored = times(tone, gain);
    let count = out.len();
    let start = from * size;
    let mut color = vec![[0.0f32; 3]; count];
    let mut detail = vec![0.0f32; count];
    let mut rough: Vec<f32> = (base.rough.data[start..start + count].iter())
        .map(|x| f32::from(*x) / 255.0)
        .collect();
    for (i, c) in color.iter_mut().enumerate() {
        let src = &base.color.data[(start + i) * 3..][..3];
        for axis in 0..3 {
            c[axis] = f32::from(src[axis]) / 255.0 * stored[axis];
        }
        if let Some(blur) = blur {
            let light = c[0] * LIGHT[0] + c[1] * LIGHT[1] + c[2] * LIGHT[2];
            let around = (f32::from(blur[start + i]) / 255.0).max(0.05);
            detail[i] = (light / around).clamp(0.5, 1.6);
        }
    }
    // A recipe with a height makes all normals one unit long, also where the
    // height does not change.
    let lifted = (layers.iter()).any(|(def, layer, ..)| layer.height(def).is_some());
    let mut slopes = vec![[0.0f32; 2]; if lifted { count } else { 0 }];
    for (def, layer, mask, taps) in layers {
        if stop.load(Ordering::Relaxed) {
            return;
        }
        let amount = layer.amount(def);
        let height = layer.height(def);
        // A mask that lies outside these rows leaves them as they are.
        let scale = mask.picture.size as f32 / size as f32;
        let reach = taps.width as f32;
        let low = from as f32 * scale - reach;
        let high = (from + count / size) as f32 * scale + reach;
        if mask.rows.is_empty() || mask.rows.end as f32 <= low || mask.rows.start as f32 >= high {
            continue;
        }
        let channels = mask.picture.channels;
        let mut values = vec![0u8; count * channels];
        if mask.picture.size == size {
            values.copy_from_slice(&mask.picture.data[start * channels..][..count * channels]);
        } else {
            mask.picture.resize_rows(taps, from, &mut values);
        }
        if let Some(height) = height {
            for (slope, texel) in slopes.iter_mut().zip(values.as_chunks::<3>().0) {
                for (slope, x) in slope.iter_mut().zip(texel) {
                    *slope += (f32::from(*x) - f32::from(FLAT)) / 127.0 * height * amount;
                }
            }
            continue;
        }
        let (mut paint, more_rough) = (layer.color(def), layer.rough(def));
        if def.id == ON_TONE {
            for axis in 0..3 {
                paint[axis] *= tone[axis];
            }
        }
        for (i, m) in values.iter().enumerate() {
            if *m == 0 {
                continue;
            }
            let mask = f32::from(*m) / 255.0;
            let m = (mask * amount).clamp(0.0, 1.0);
            for (color, paint) in color[i].iter_mut().zip(paint) {
                *color = *color * (1.0 - m) + paint * detail[i] * m;
            }
            rough[i] += mask * amount * more_rough;
        }
    }
    let to_byte = |x: f32| (x * 255.0 + 0.5) as u8;
    for (i, out) in out.iter_mut().enumerate() {
        let c = color[i].map(|x| to_byte(x.clamp(0.0, 1.0)));
        let src = &base.normal.data[(start + i) * 3..][..3];
        let mut n = [src[0], src[1], src[2]];
        if !is_whole(&recipe.pores) {
            n = deeper(n, recipe.pores);
        }
        if let Some(slope) = slopes.get(i) {
            n = tilted(n, *slope);
        }
        *out = [
            c[0],
            c[1],
            c[2],
            to_byte(rough[i].clamp(0.05, 1.0)),
            n[0],
            n[1],
            n[2],
        ];
    }
}

/// A normal of the base picture with slopes that are `by` times as steep.
fn deeper(n: [u8; 3], by: f32) -> [u8; 3] {
    let [x, y, z] = n.map(|x| f32::from(x) / 255.0 * 2.0 - 1.0);
    let n = [x * by, y * by, z];
    let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt().max(1e-6);
    n.map(|x| ((x / len * 0.5 + 0.5).clamp(0.0, 1.0) * 255.0 + 0.5) as u8)
}

/// A normal of the base picture, tilted by the relief of the wrinkles.
fn tilted(n: [u8; 3], slope: [f32; 2]) -> [u8; 3] {
    let n = n.map(|x| f32::from(x) / 255.0 * 2.0 - 1.0);
    let n = [n[0] + slope[0] * n[2], n[1] + slope[1] * n[2], n[2]];
    let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
    n.map(|x| ((x / len * 0.5 + 0.5).clamp(0.0, 1.0) * 255.0 + 0.5) as u8)
}
