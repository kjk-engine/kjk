//! Stamps on an area's ground: footprints, crumbs, pebbles, leaves and
//! twigs drawn into the floor's own height and colour (`ground`), so they
//! lie flat on it, sink into it and cannot float.
//!
//! The stamps are read from `ground/<area>.stamps.toml` in the latest mod
//! folder that has one, and only when the area also has a ground file. With
//! no stamps file the ground draws as before.
//!
//! When the area loads, the file's rules place every stamp once, on the
//! processor, from the same measures as the ground's layers. A scatter rule
//! gives how many stamps of a kind lie on each square metre. A trail rule
//! walks footprints along the middle line of the worn track. The list goes
//! to the graphics card with an index of the stamps that touch each cell of
//! a grid seen from above (`StampSet::buffer`). The ground canvas's update
//! pass presses the stamps into the floor's relief, and the floor shader
//! reads each stamp's own picture at the point its parallax found, at full
//! sharpness (`ground_stamps.wesl`).
//!
//! The file:
//!
//! ```toml
//! # The pictures (`Pictures`), next to this file.
//! pictures = "402dxn/stamps/pictures.toml"
//! # The side of the index's cells, in metres.
//! index_m = 0.25
//! # How far over the mud's mean height the pieces rest, in metres: a leaf
//! # lies on the mud's bumps, which then cover only its low edges.
//! rest_m = 0.006
//! # Values defined from the measures, as in a ground file.
//! vars = ["worn = 1 - smooth(0.4, 1.2, track)"]
//! # Optional: the values of a picture laid over the area, by name, as in a
//! # ground file (`drawn_map`).
//! # [drawn_map]
//!
//! [[scatter]]
//! name = "crumbs"
//! # The pictures it picks from, by their tag.
//! tags = ["crumb"]
//! # How many lie on a square metre.
//! per_m2 = "6 + 30 * (1 - worn)"
//! # Each stamp's size, as a share of its picture's own size.
//! scale = [0.7, 1.3]
//! # How deep into the mud a piece sits, as a share of its height: at 1
//! # its top is level with the mud's mean height.
//! sink = 0.4
//! seed = 3
//! # Pieces of the rules with `alone` keep apart: a piece is left out
//! # where it would come within `alone` times the two pieces' half sizes
//! # of one placed before it (0, no check, by default), so long sticks
//! # never cross. Not for sown rules.
//! alone = 0.8
//!
//! # The smallest stamps are sown: no list is kept of them. A sown rule
//! # gives how many lie on a square metre, as a scatter rule does, and
//! # the shader finds each one from a hash on a grid as fine as its
//! # largest picture (`StampSet::buffer`). Up to four sown rules.
//! [[sow]]
//! name = "grit"
//! tags = ["grit"]
//! per_m2 = "20 * worn"
//! scale = [0.6, 1.0]
//! sink = 0.25
//! seed = 12
//!
//! # Bark along the roots the floor shape bake placed (`floor_pieces`):
//! # pieces laid end to end on each root's ridge, as wide as the ridge,
//! # sinking deeper toward the root's end, where it dives into the mud.
//! [[along]]
//! name = "bark"
//! tags = ["bark"]
//! # The root rules it paints; all of them when left out.
//! roots = ["wall-roots"]
//! # How wide the root its pictures show is, at the pictures' own size.
//! width_m = 0.06
//! # From one piece to the next, as a share of a piece's length.
//! every = 0.45
//! # How deep the pieces sit at the root's start and at its end.
//! sink = [0.6, 1.0]
//! seed = 7
//!
//! [[trail]]
//! name = "boots"
//! tags = ["boot"]
//! # How many trails start on a square metre of the track.
//! starts_per_m2 = "0.01 * worn"
//! length_m = [6, 30]
//! # From one print to the next, left then right.
//! stride_m = [0.72, 0.82]
//! # How far each print lies from the trail's line.
//! apart_m = 0.09
//! # How far the trail's line keeps from the track's middle line.
//! offset_m = [-0.3, 0.3]
//! # How far, at most, that distance drifts from one print to the next,
//! # within offset_m, so a trail wanders across the track (0 by default).
//! drift_m = 0.05
//! # How deep the prints are, as a share of their pictures' depth.
//! depth = [0.6, 1.0]
//! # Older trails are shallower, softer and hold more water (0 new, 1 old).
//! age = [0.0, 1.0]
//! seed = 5
//! ```

use std::path::{Path, PathBuf};

use bevy::asset::uuid_handle;
use bevy::prelude::*;
use bevy::render::storage::ShaderBuffer;
use serde::Deserialize;

use crate::flora_rules::{Expr, MEASURES, Names};
use crate::ground::{TextureArray, with_mips};

/// The stamps and their index (`StampSet::buffer`), bound to the floors the
/// ground takes over.
pub const GROUND_STAMPS: Handle<ShaderBuffer> =
    uuid_handle!("5a7c2e94-1b3d-4f86-9e0a-7c4b2d6f8e13");
/// The stamps' pictures: colour with alpha.
pub const GROUND_STAMP_PICTURES: Handle<Image> =
    uuid_handle!("6b8d3fa5-2c4e-4a97-8f1b-8d5c3e7a9f24");
/// Their data: the normal's X and Y (OpenGL) in RG, the height in B and the
/// roughness in A.
pub const GROUND_STAMP_DATA: Handle<Image> = uuid_handle!("7c9e40b6-3d5f-4ba8-901c-9e6d4f8b0a35");

/// The words of the buffer's header.
const HEADER_WORDS: usize = 13;
/// The words of one stamp in the buffer.
const STAMP_WORDS: usize = 8;
/// The most stamps one area may hold.
const MOST_STAMPS: usize = 4_000_000;
/// The most stamps the shader reads in one cell of the index.
pub const MOST_IN_A_CELL: usize = 32;

/// A stamp's kind: a piece that lies on the mud, or a print pressed into it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StampKind {
    Piece,
    Print,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FileToml {
    #[serde(default)]
    drawn_map: Option<crate::drawn_map::DrawnMapToml>,
    footprints: Option<Boots>,
    pictures: String,
    #[serde(default = "default_index")]
    index_m: f32,
    #[serde(default = "default_rest")]
    rest_m: f32,
    #[serde(default)]
    vars: Vec<String>,
    #[serde(default)]
    scatter: Vec<ScatterToml>,
    #[serde(default)]
    trail: Vec<TrailToml>,
    #[serde(default)]
    sow: Vec<ScatterToml>,
    #[serde(default)]
    along: Vec<AlongToml>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AlongToml {
    name: String,
    tags: Vec<String>,
    #[serde(default)]
    roots: Vec<String>,
    width_m: f32,
    #[serde(default = "default_every")]
    every: f32,
    #[serde(default = "default_along_sink")]
    sink: [f32; 2],
    #[serde(default)]
    seed: u32,
}

fn default_every() -> f32 {
    0.45
}

fn default_along_sink() -> [f32; 2] {
    [0.6, 1.0]
}

fn default_index() -> f32 {
    0.25
}

fn default_rest() -> f32 {
    0.006
}

fn default_scale() -> [f32; 2] {
    [1.0, 1.0]
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ScatterToml {
    name: String,
    tags: Vec<String>,
    per_m2: String,
    #[serde(default = "default_scale")]
    scale: [f32; 2],
    #[serde(default)]
    sink: f32,
    #[serde(default)]
    seed: u32,
    #[serde(default)]
    alone: f32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TrailToml {
    name: String,
    tags: Vec<String>,
    starts_per_m2: String,
    length_m: [f32; 2],
    stride_m: [f32; 2],
    apart_m: f32,
    #[serde(default)]
    offset_m: [f32; 2],
    #[serde(default)]
    drift_m: f32,
    #[serde(default = "default_scale")]
    depth: [f32; 2],
    #[serde(default)]
    age: [f32; 2],
    #[serde(default = "default_scale")]
    scale: [f32; 2],
    #[serde(default)]
    seed: u32,
}

/// One picture of the stamps' atlas: where it lies in which slice, and what
/// it stands for.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Picture {
    pub name: String,
    pub tag: String,
    pub kind: StampKind,
    /// Its slice of the atlas.
    pub slice: u32,
    /// Its square in the slice: the corner (u, v, from the slice's top left)
    /// and its side, as shares of the slice.
    pub rect: [f32; 3],
    /// The metres the square's side covers on the ground.
    pub size_m: f32,
    /// The height its data's blue stands for at 1 (a piece), or how far the
    /// ground moves between a blue of 0.5 and 1 (a print), in metres.
    pub height_m: f32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PicturesToml {
    /// Each slice's pictures, next to the file: `NAME.png` (colour with
    /// alpha) and `NAME_data.png`.
    slices: Vec<String>,
    pictures: Vec<Picture>,
}

/// The pieces placed so far by the rules with `alone`, by cells of
/// `APART_CELL_M`, each as its centre and its reach.
#[derive(Default)]
struct Apart {
    cells: std::collections::HashMap<(i32, i32), Vec<(Vec2, f32)>>,
    widest: f32,
}

const APART_CELL_M: f32 = 0.5;

impl Apart {
    /// Whether a piece reaching `r` from `at` comes within no placed one's
    /// reach, and if so, keeps it.
    fn room(&mut self, at: Vec2, r: f32) -> bool {
        let cell = |v: f32| (v / APART_CELL_M).floor() as i32;
        let span = ((r + self.widest) / APART_CELL_M).ceil() as i32;
        let (cx, cy) = (cell(at.x), cell(at.y));
        for y in cy - span..=cy + span {
            for x in cx - span..=cx + span {
                if let Some(list) = self.cells.get(&(x, y))
                    && list.iter().any(|(c, q)| c.distance(at) < r + q)
                {
                    return false;
                }
            }
        }
        self.cells.entry((cx, cy)).or_default().push((at, r));
        self.widest = self.widest.max(r);
        true
    }
}

/// A scatter rule: how many stamps of some pictures lie on a square metre.
#[derive(Clone, Debug)]
pub struct Scatter {
    pub name: String,
    pub pictures: Vec<usize>,
    pub per_m2: Expr,
    pub scale: [f32; 2],
    pub sink: f32,
    pub seed: u32,
    pub alone: f32,
}

/// A trail rule: footprints along the middle line of the worn track.
#[derive(Clone, Debug)]
pub struct Trail {
    pub name: String,
    pub pictures: Vec<usize>,
    pub starts_per_m2: Expr,
    pub length_m: [f32; 2],
    pub stride_m: [f32; 2],
    pub apart_m: f32,
    pub offset_m: [f32; 2],
    pub drift_m: f32,
    pub depth: [f32; 2],
    pub age: [f32; 2],
    pub scale: [f32; 2],
    pub seed: u32,
}

/// An along rule: bark laid along the roots the floor shape bake placed.
#[derive(Clone, Debug)]
pub struct Along {
    pub name: String,
    pub pictures: Vec<usize>,
    pub roots: Vec<String>,
    pub width_m: f32,
    pub every: f32,
    pub sink: [f32; 2],
    pub seed: u32,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Boots {
    pub tags: Vec<String>,
    pub depth: [f32; 2],
    pub soft: std::collections::BTreeMap<String, f32>,
    pub wet: String,
}

/// An area's stamps file, with its pictures' list.
#[derive(Clone, Debug)]
pub struct Stamps {
    boots: Option<(Boots, Expr, Vec<usize>)>,
    pub file: PathBuf,
    pub index_m: f32,
    /// How far over the mud's mean height the pieces rest, in metres.
    pub rest_m: f32,
    drawn_map: Option<crate::drawn_map::DrawnMap>,
    vars: Vec<(usize, Expr)>,
    slots: usize,
    pub pictures: Vec<Picture>,
    /// Each slice's colour picture; its data picture is `NAME_data.png`.
    pub slices: Vec<PathBuf>,
    pub scatter: Vec<Scatter>,
    pub trails: Vec<Trail>,
    /// The sown rules (`StampSet::buffer`), at most `MOST_SOWN`.
    pub sow: Vec<Scatter>,
    pub along: Vec<Along>,
}

/// The most sown rules a stamps file may have: their densities share one
/// word a cell.
pub const MOST_SOWN: usize = 4;

/// The stamps file of area `area` under the mod folder `root`.
pub(crate) fn file_of(root: &Path, area: &str) -> Option<PathBuf> {
    Some(
        root.join("ground")
            .join(format!("{}.stamps.toml", area.to_ascii_lowercase())),
    )
    .filter(|p| p.is_file())
}

impl Stamps {
    pub fn read(file: &Path) -> Result<Stamps, String> {
        let text = std::fs::read_to_string(file).map_err(|e| e.to_string())?;
        let parsed: FileToml = toml::from_str(&text).map_err(|e| e.to_string())?;
        let folder = file.parent().unwrap_or(Path::new("."));
        let list_file = folder.join(&parsed.pictures);
        let list_text = std::fs::read_to_string(&list_file)
            .map_err(|e| format!("{}: {e}", list_file.display()))?;
        let list: PicturesToml = toml::from_str(&list_text)
            .map_err(|e| format!("{}: {e}", list_file.display()))?;
        let list_folder = list_file.parent().unwrap_or(Path::new("."));
        for p in &list.pictures {
            if p.slice as usize >= list.slices.len() {
                return Err(format!("picture `{}`: no slice {}", p.name, p.slice));
            }
        }
        if !(0.05..=2.0).contains(&parsed.index_m) {
            return Err("`index_m` is from 0.05 to 2".into());
        }
        // The measures, then `plants`, as a ground file has them.
        let mut names = Names::new();
        let _ = names.define("plants");
        let drawn_map = parsed
            .drawn_map
            .map(|table| {
                let folder = file.parent().unwrap_or(Path::new("."));
                crate::drawn_map::DrawnMap::read(table, folder, &mut names)
            })
            .transpose()?;
        let mut vars = Vec::new();
        for var in &parsed.vars {
            let (name, expr) = var
                .split_once('=')
                .ok_or_else(|| format!("`{var}`: a value is `name = expression`"))?;
            let expr = Expr::parse(expr.trim(), &names)?;
            vars.push((names.define(name.trim()), expr));
        }
        let pick = |rule: &str, tags: &[String]| -> Result<Vec<usize>, String> {
            let found: Vec<usize> = (list.pictures.iter().enumerate())
                .filter(|(_, p)| tags.contains(&p.tag))
                .map(|(i, _)| i)
                .collect();
            if found.is_empty() {
                return Err(format!("`{rule}`: no picture has the tags {tags:?}"));
            }
            Ok(found)
        };
        let scatter_of = |list: &[ScatterToml]| {
            list.iter()
            .map(|s| {
                Ok(Scatter {
                    pictures: pick(&s.name, &s.tags)?,
                    per_m2: Expr::parse(&s.per_m2, &names)
                        .map_err(|why| format!("`{}`: {why}", s.name))?,
                    scale: s.scale,
                    sink: s.sink,
                    seed: s.seed,
                    alone: s.alone.max(0.0),
                    name: s.name.clone(),
                })
            })
            .collect::<Result<Vec<_>, String>>()
        };
        let scatter = scatter_of(&parsed.scatter)?;
        let sow = scatter_of(&parsed.sow)?;
        if sow.len() > MOST_SOWN {
            return Err(format!("a stamps file has at most {MOST_SOWN} sown rules"));
        }
        let trails = (parsed.trail.iter())
            .map(|t| {
                Ok(Trail {
                    pictures: pick(&t.name, &t.tags)?,
                    starts_per_m2: Expr::parse(&t.starts_per_m2, &names)
                        .map_err(|why| format!("`{}`: {why}", t.name))?,
                    length_m: t.length_m,
                    stride_m: [t.stride_m[0].max(0.1), t.stride_m[1].max(0.1)],
                    apart_m: t.apart_m,
                    offset_m: t.offset_m,
                    drift_m: t.drift_m.max(0.0),
                    depth: t.depth,
                    age: t.age,
                    scale: t.scale,
                    seed: t.seed,
                    name: t.name.clone(),
                })
            })
            .collect::<Result<Vec<_>, String>>()?;
        let along = (parsed.along.iter())
            .map(|a| {
                if !(0.005..=0.5).contains(&a.width_m) {
                    return Err(format!("`{}`: `width_m` is from 0.005 to 0.5", a.name));
                }
                Ok(Along {
                    pictures: pick(&a.name, &a.tags)?,
                    roots: a.roots.clone(),
                    width_m: a.width_m,
                    every: a.every.clamp(0.1, 2.0),
                    sink: a.sink,
                    seed: a.seed,
                    name: a.name.clone(),
                })
            })
            .collect::<Result<Vec<_>, String>>()?;
        let boots = if let Some(b) = parsed.footprints {
            let ids = pick("footprints", &b.tags)?;
            if b.depth[0] > b.depth[1]
                || b.depth[0] < 0.0
                || b.depth[1] > 1.0
                || !b.depth.iter().all(|d| d.is_finite())
            {
                return Err("invalid footprint depth range".into());
            }
            if b.soft.values().any(|s| !(0.0..=1.0).contains(s)) {
                return Err("footprint softness must be between 0 and 1".into());
            }
            let wet = Expr::parse(&b.wet, &names)?;
            Some((b, wet, ids))
        } else {
            None
        };
        Ok(Stamps {
            boots,
            file: file.to_path_buf(),
            along,
            index_m: parsed.index_m,
            rest_m: parsed.rest_m.clamp(-0.05, 0.05),
            vars,
            drawn_map,
            slots: names.len(),
            slices: list.slices.iter().map(|s| list_folder.join(s)).collect(),
            pictures: list.pictures,
            scatter,
            trails,
            sow,
        })
    }

    /// The slots of the rules at a cell with `measures` (the order of
    /// `MEASURES`, then `plants`).
    fn slots(&self, measures: &[f32; MEASURES.len() + 1], at: Vec2) -> Vec<f32> {
        let mut slots = vec![0.0; self.slots];
        slots[..measures.len()].copy_from_slice(measures);
        if let Some(map) = &self.drawn_map {
            map.fill(&mut slots, at);
        }
        for (slot, expr) in &self.vars {
            slots[*slot] = expr.eval(&slots, at);
        }
        slots
    }

    /// The atlas: every slice's colour and data, each with its mipmaps.
    pub fn atlas(&self) -> Result<(TextureArray, TextureArray), String> {
        let read = |path: &Path| {
            image::open(path)
                .map(|p| p.to_rgba8())
                .map_err(|e| format!("{}: {e}", path.display()))
        };
        let mut colour = Vec::new();
        let mut data = Vec::new();
        for slice in &self.slices {
            colour.push(Some(read(&slice.with_extension("png"))?));
            let stem = slice.file_stem().and_then(|s| s.to_str()).unwrap_or("");
            data.push(Some(read(&slice.with_file_name(format!("{stem}_data.png")))?));
        }
        let size = colour.first().and_then(|c| c.as_ref()).map_or(1, |c| c.width());
        if colour.iter().chain(&data).flatten().any(|p| p.width() != size || p.height() != size) {
            return Err(format!("the stamps' slices are not all {size} x {size}"));
        }
        let mips = size.max(1).ilog2() + 1;
        let layers = colour.len() as u32;
        Ok((
            TextureArray {
                size,
                mips,
                layers,
                data: with_mips(colour, size, mips, [0; 4]),
            },
            TextureArray {
                size,
                mips,
                layers,
                data: with_mips(data, size, mips, [128, 128, 0, 200]),
            },
        ))
    }
}

/// The measures of the mask's cells, as the ground worked them out
/// (`ground::GroundMask::build_measured`): one per cell where a walkable
/// face covers it, in the order of `MEASURES`, then `plants`.
#[derive(Clone)]
pub struct CellMeasures {
    pub min: Vec2,
    pub cell: f32,
    pub width: usize,
    pub height: usize,
    pub cells: Vec<Option<[f32; MEASURES.len() + 1]>>,
}

impl CellMeasures {
    fn at_cell(&self, x: i64, y: i64) -> Option<&[f32; MEASURES.len() + 1]> {
        if x < 0 || y < 0 || x >= self.width as i64 || y >= self.height as i64 {
            return None;
        }
        self.cells[y as usize * self.width + x as usize].as_ref()
    }

    /// The `track` measure at `p`, bilinear between the cells' centres, or
    /// none off the walkable floor.
    fn track(&self, p: Vec2) -> Option<f32> {
        let track = MEASURES.iter().position(|m| *m == "track").expect("a track measure");
        let c = (p - self.min) / self.cell - Vec2::splat(0.5);
        let (x, y) = (c.x.floor() as i64, c.y.floor() as i64);
        let f = c - c.floor();
        let mut sum = 0.0;
        let mut weight = 0.0;
        for (dx, dy, w) in [
            (0, 0, (1.0 - f.x) * (1.0 - f.y)),
            (1, 0, f.x * (1.0 - f.y)),
            (0, 1, (1.0 - f.x) * f.y),
            (1, 1, f.x * f.y),
        ] {
            if let Some(m) = self.at_cell(x + dx, y + dy) {
                sum += m[track] * w;
                weight += w;
            }
        }
        (weight > 0.25).then(|| sum / weight)
    }
}

/// One stamp, as the shader reads it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stamp {
    pub centre: Vec2,
    /// Half the side of its square on the ground, in metres.
    pub half: f32,
    /// Its turn, in radians from game X.
    pub turn: f32,
    pub mirrored: bool,
    pub picture: usize,
    /// A piece: its height in metres at its data's blue of 1. A print: how
    /// far the ground moves between a blue of 0.5 and 1.
    pub height_m: f32,
    /// A piece: how far it sinks, as a share of its height. A print: its age.
    pub sink_or_age: f32,
}

/// The placed stamps of an area and their pictures.
pub struct StampSet {
    pub(crate) boots: Option<(Boots, Vec<u8>, Vec<usize>)>,
    pub stamps: Vec<Stamp>,
    pub pictures: Vec<Picture>,
    pub index_m: f32,
    pub rest_m: f32,
    pub colour: TextureArray,
    pub data: TextureArray,
    /// The highest a piece stands over the mud, in metres.
    pub piece_top_m: f32,
    /// The sown rules and, for each cell of the mask, the chance that a
    /// grid cell of each rule holds a stamp (0 to 255, a byte a rule).
    pub sown: Vec<Sown>,
    pub sown_grid: SownGrid,
}

/// A sown rule as the shader reads it.
#[derive(Clone, Debug)]
pub struct Sown {
    pub name: String,
    pub pictures: Vec<usize>,
    /// The side of its grid's cells: its largest stamp's side, so a stamp
    /// lying in a cell reaches only that cell's neighbours.
    pub cell_m: f32,
    pub scale: [f32; 2],
    pub sink: f32,
    pub seed: u32,
}

/// The sown rules' chances, a word a cell of the mask.
#[derive(Clone, Debug, Default)]
pub struct SownGrid {
    pub min: Vec2,
    pub cell: f32,
    pub width: usize,
    pub height: usize,
    pub chance: Vec<u32>,
}

/// A small, fast random number generator (SplitMix64), seeded per cell or
/// per trail so the placement never changes from one load to the next.
struct Random(u64);

impl Random {
    fn new(a: u64, b: u64, c: u64) -> Random {
        let mut r = Random(a.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ b.rotate_left(21) ^ c.rotate_left(42));
        let _ = r.next();
        r
    }

    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// From 0 to 1.
    fn unit(&mut self) -> f32 {
        (self.next() >> 40) as f32 / (1u64 << 24) as f32
    }

    fn range(&mut self, r: [f32; 2]) -> f32 {
        r[0] + (r[1] - r[0]) * self.unit()
    }

    /// A count drawn from a Poisson law of mean `mean`.
    fn poisson(&mut self, mean: f32) -> u32 {
        if mean <= 0.0 {
            return 0;
        }
        if mean > 30.0 {
            // A normal law is close enough for large means.
            let u = self.unit().max(1e-6);
            let v = self.unit();
            let n = (-2.0 * u.ln()).sqrt() * (std::f32::consts::TAU * v).cos();
            return (mean + n * mean.sqrt()).round().max(0.0) as u32;
        }
        let limit = (-mean).exp();
        let mut k = 0;
        let mut p = self.unit();
        while p > limit && k < 200 {
            k += 1;
            p *= self.unit();
        }
        k
    }
}

impl StampSet {
    /// Places every stamp of `stamps` over the cells `measures`, with bark
    /// along the roots `roots` the floor shape bake placed, and reads the
    /// pictures.
    pub fn place(
        stamps: &Stamps,
        measures: &CellMeasures,
        roots: Option<&crate::floor_pieces::Placed>,
    ) -> Result<StampSet, String> {
        let clock = std::time::Instant::now();
        let (colour, data) = stamps.atlas()?;
        // The spread of each measure over the walkable cells, so a rule can
        // be written against the area's real values.
        let mut spread = Vec::new();
        for (k, name) in MEASURES.iter().chain(&["plants"]).enumerate() {
            let mut v: Vec<f32> = measures.cells.iter().flatten().map(|m| m[k]).collect();
            if v.is_empty() {
                break;
            }
            v.sort_by(f32::total_cmp);
            let q = |f: f32| v[((v.len() - 1) as f32 * f) as usize];
            spread.push(format!("{name} {:.2}/{:.2}/{:.2}/{:.2}/{:.2}", q(0.0), q(0.1), q(0.5), q(0.9), q(1.0)));
        }
        bevy::log::info!("ground stamps: measures (least/10%/median/90%/most): {}", spread.join(", "));
        let mut out = Vec::new();
        let area = measures.cell * measures.cell;
        let mut counts = Vec::new();
        let mut apart = Apart::default();
        for (k, rule) in stamps.scatter.iter().enumerate() {
            let before = out.len();
            for y in 0..measures.height {
                for x in 0..measures.width {
                    let Some(m) = &measures.cells[y * measures.width + x] else {
                        continue;
                    };
                    let corner = measures.min + Vec2::new(x as f32, y as f32) * measures.cell;
                    let centre = corner + Vec2::splat(0.5 * measures.cell);
                    let slots = stamps.slots(m, centre);
                    let density = rule.per_m2.eval(&slots, centre).max(0.0);
                    let mut random = Random::new(x as u64, y as u64, (rule.seed as u64) << 8 | k as u64);
                    for _ in 0..random.poisson(density * area) {
                        let at = corner + Vec2::new(random.unit(), random.unit()) * measures.cell;
                        let picture = rule.pictures[(random.next() % rule.pictures.len() as u64) as usize];
                        let p = &stamps.pictures[picture];
                        let scale = random.range(rule.scale);
                        let half = 0.5 * p.size_m * scale;
                        if rule.alone > 0.0 && !apart.room(at, rule.alone * half) {
                            continue;
                        }
                        out.push(Stamp {
                            centre: at,
                            half,
                            turn: random.unit() * std::f32::consts::TAU,
                            mirrored: random.next() & 1 == 1,
                            picture,
                            height_m: p.height_m * scale.sqrt(),
                            sink_or_age: rule.sink,
                        });
                    }
                    if out.len() > MOST_STAMPS {
                        return Err(format!("more than {MOST_STAMPS} stamps"));
                    }
                }
            }
            counts.push(format!("{} {}", rule.name, out.len() - before));
        }
        for (k, rule) in stamps.trails.iter().enumerate() {
            let before = out.len();
            walk_trails(stamps, rule, k, measures, &mut out);
            counts.push(format!("{} {}", rule.name, out.len() - before));
        }
        for (k, rule) in stamps.along.iter().enumerate() {
            let before = out.len();
            for root in roots.iter().flat_map(|r| &r.root) {
                if !rule.roots.is_empty() && !rule.roots.contains(&root.rule) {
                    continue;
                }
                lay_along(stamps, rule, k, root, &mut out);
            }
            counts.push(format!("{} {}", rule.name, out.len() - before));
            if out.len() > MOST_STAMPS {
                return Err(format!("more than {MOST_STAMPS} stamps"));
            }
        }
        // The sown rules: their chance in each cell of the mask.
        let sown: Vec<Sown> = (stamps.sow.iter())
            .map(|rule| Sown {
                name: rule.name.clone(),
                pictures: rule.pictures.clone(),
                cell_m: rule
                    .pictures
                    .iter()
                    .map(|&p| stamps.pictures[p].size_m)
                    .fold(0.0f32, f32::max)
                    * rule.scale[1].max(rule.scale[0])
                    * 1.02,
                scale: rule.scale,
                sink: rule.sink,
                seed: rule.seed,
            })
            .collect();
        let mut sown_grid = SownGrid::default();
        if !sown.is_empty() {
            sown_grid = SownGrid {
                min: measures.min,
                cell: measures.cell,
                width: measures.width,
                height: measures.height,
                chance: vec![0; measures.width * measures.height],
            };
            let mut expected = vec![0.0f64; sown.len()];
            for y in 0..measures.height {
                for x in 0..measures.width {
                    let Some(m) = &measures.cells[y * measures.width + x] else {
                        continue;
                    };
                    let centre = measures.min + (Vec2::new(x as f32, y as f32) + 0.5) * measures.cell;
                    let slots = stamps.slots(m, centre);
                    let mut word = 0u32;
                    for (k, (rule, sown)) in stamps.sow.iter().zip(&sown).enumerate() {
                        let density = rule.per_m2.eval(&slots, centre).max(0.0);
                        let chance = (density * sown.cell_m * sown.cell_m).clamp(0.0, 1.0);
                        let byte = (chance * 255.0).round() as u32;
                        expected[k] += byte as f64 / 255.0 * area as f64 / (sown.cell_m * sown.cell_m) as f64;
                        word |= byte << (8 * k);
                    }
                    sown_grid.chance[y * measures.width + x] = word;
                }
            }
            for (rule, n) in sown.iter().zip(expected) {
                counts.push(format!("{} about {} sown", rule.name, n.round()));
            }
        }
        let piece_top_m = out
            .iter()
            .filter(|s| stamps.pictures[s.picture].kind == StampKind::Piece)
            .map(|s| s.height_m * (1.0 - s.sink_or_age.min(1.0)).max(0.1))
            .fold(0.0f32, f32::max);
        bevy::log::info!(
            "ground stamps: {} stamps ({}) from {} in {} ms",
            out.len(),
            counts.join(", "),
            stamps.file.display(),
            clock.elapsed().as_millis()
        );
        let boots = stamps.boots.as_ref().map(|(rule, wet, ids)| {
            let map = measures
                .cells
                .iter()
                .enumerate()
                .map(|(i, m)| {
                    let Some(m) = m else { return 0 };
                    let p = measures.min
                        + (Vec2::new((i % measures.width) as f32, (i / measures.width) as f32)
                            + 0.5)
                            * measures.cell;
                    (wet.eval(&stamps.slots(m, p), p).clamp(0.0, 1.0) * 255.0).round() as u8
                })
                .collect();
            (rule.clone(), map, ids.clone())
        });
        Ok(StampSet {
            boots,
            stamps: out,
            pictures: stamps.pictures.clone(),
            index_m: stamps.index_m,
            rest_m: stamps.rest_m,
            colour,
            data,
            piece_top_m: sown
                .iter()
                .flat_map(|r| r.pictures.iter().map(move |&p| (r, p)))
                .map(|(r, p)| {
                    stamps.pictures[p].height_m * r.scale[1].sqrt() * (1.0 - r.sink.min(1.0)).max(0.1)
                })
                .fold(piece_top_m, f32::max),
            sown,
            sown_grid,
        })
    }

    /// The buffer the shader reads (`ground_stamps.wesl`), as 32-bit words.
    /// The header: the index's cells across and along, its cell's side, its
    /// corner's X and Y, the number of stamps, and where the cells' starts,
    /// the stamps' numbers and the stamps begin. Then each cell's first
    /// entry in the list of numbers, with one more at the end; the list;
    /// and the stamps, `STAMP_WORDS` each.
    pub fn buffer(&self) -> Vec<u8> {
        if self.stamps.is_empty() && self.sown.is_empty() && self.boots.is_none() {
            return no_stamps();
        }
        let mut lo = Vec2::splat(f32::MAX);
        let mut hi = Vec2::splat(f32::MIN);
        for s in &self.stamps {
            let r = s.half * std::f32::consts::SQRT_2;
            lo = lo.min(s.centre - r);
            hi = hi.max(s.centre + r);
        }
        if self.stamps.is_empty() {
            lo = Vec2::ZERO;
            hi = Vec2::ZERO;
        }
        let cell = self.index_m;
        let width = if self.stamps.is_empty() { 0 } else { (((hi.x - lo.x) / cell).ceil() as usize).max(1) };
        let height = if self.stamps.is_empty() { 0 } else { (((hi.y - lo.y) / cell).ceil() as usize).max(1) };
        let mut lists: Vec<Vec<u32>> = vec![Vec::new(); width * height];
        for (i, s) in self.stamps.iter().enumerate() {
            // The square's corners turned: its box seen from above.
            let (sin, cos) = s.turn.sin_cos();
            let r = s.half * (cos.abs() + sin.abs());
            let a = ((s.centre - r - lo) / cell).floor().max(Vec2::ZERO);
            let b = ((s.centre + r - lo) / cell).floor();
            for y in a.y as usize..=(b.y as usize).min(height - 1) {
                for x in a.x as usize..=(b.x as usize).min(width - 1) {
                    lists[y * width + x].push(i as u32);
                }
            }
        }
        // The pieces first, highest first, then the prints, so a full cell
        // drops its lowest pieces.
        let mut words: Vec<u32> = Vec::new();
        let cells_at = HEADER_WORDS;
        let ids_at = cells_at + width * height + 1;
        let total: usize = lists.iter().map(Vec::len).sum();
        let stamps_at = ids_at + total;
        words.extend_from_slice(&[
            width as u32,
            height as u32,
            cell.to_bits(),
            lo.x.to_bits(),
            lo.y.to_bits(),
            self.stamps.len() as u32,
            cells_at as u32,
            ids_at as u32,
            stamps_at as u32,
            0,
            0,
            0,
            0,
        ]);
        let mut start = 0u32;
        for list in &lists {
            words.push(start);
            start += list.len() as u32;
        }
        words.push(start);
        for list in &mut lists {
            list.sort_by(|&a, &b| {
                let (sa, sb) = (&self.stamps[a as usize], &self.stamps[b as usize]);
                let rank = |s: &Stamp| match self.pictures[s.picture].kind {
                    StampKind::Piece => -s.height_m,
                    StampKind::Print => 1.0,
                };
                rank(sa).total_cmp(&rank(sb))
            });
            words.extend_from_slice(list);
        }
        for s in &self.stamps {
            let p = &self.pictures[s.picture];
            // From the ground (game X and Y) to the square's own place,
            // -1 to 1 across, its X mirrored for a left foot.
            let (sin, cos) = s.turn.sin_cos();
            let k = 1.0 / s.half;
            let flip = if s.mirrored { -1.0 } else { 1.0 };
            let m = [flip * cos * k, flip * sin * k, -sin * k, cos * k];
            let kind = match p.kind {
                StampKind::Piece => 0u32,
                StampKind::Print => 1,
            };
            // Eight words: the centre, the turn's four values as half
            // floats, the square's corner as two 16-bit shares, its side
            // (16 bits) with the slice and the kind (8 bits each), the
            // height and the sink or age as half floats, and the half side.
            let unorm = |v: f32| (v.clamp(0.0, 1.0) * 65535.0).round() as u32;
            words.extend_from_slice(&[
                s.centre.x.to_bits(),
                s.centre.y.to_bits(),
                half_pair(m[0], m[1]),
                half_pair(m[2], m[3]),
                unorm(p.rect[0]) | unorm(p.rect[1]) << 16,
                unorm(p.rect[2]) | (p.slice.min(255)) << 16 | kind << 24,
                half_pair(s.height_m, s.sink_or_age),
                s.half.to_bits(),
            ]);
        }
        debug_assert_eq!(words.len(), stamps_at + self.stamps.len() * STAMP_WORDS);
        // The sown rules (`ground_stamps.wesl`): their grid of chances's
        // header (its cells across and along, its cell's side and its
        // corner), eight words a rule (its grid's side, its seed, its
        // scale's least and most, its sink, where its pictures begin, how
        // many there are, its byte of the chances), four words a picture
        // (its square's corner as two 16-bit shares; its side, slice and
        // kind; its size and its height in metres), then the chances.
        if !self.sown.is_empty() {
            let unorm = |v: f32| (v.clamp(0.0, 1.0) * 65535.0).round() as u32;
            let sown_at = words.len();
            words[9] = sown_at as u32;
            words[10] = self.sown.len() as u32;
            let g = &self.sown_grid;
            words.extend_from_slice(&[
                g.width as u32,
                g.height as u32,
                g.cell.to_bits(),
                g.min.x.to_bits(),
                g.min.y.to_bits(),
            ]);
            let rules_at = words.len();
            let pictures_at = rules_at + self.sown.len() * 8;
            let mut pictures = Vec::new();
            for (k, rule) in self.sown.iter().enumerate() {
                words.extend_from_slice(&[
                    rule.cell_m.to_bits(),
                    rule.seed,
                    rule.scale[0].to_bits(),
                    rule.scale[1].to_bits(),
                    rule.sink.to_bits(),
                    (pictures_at + pictures.len()) as u32,
                    rule.pictures.len() as u32,
                    k as u32,
                ]);
                for &p in &rule.pictures {
                    let p = &self.pictures[p];
                    pictures.extend_from_slice(&[
                        unorm(p.rect[0]) | unorm(p.rect[1]) << 16,
                        unorm(p.rect[2]) | (p.slice.min(255)) << 16,
                        p.size_m.to_bits(),
                        p.height_m.to_bits(),
                    ]);
                }
            }
            words.extend_from_slice(&pictures);
            words[11] = words.len() as u32;
            words.extend_from_slice(&g.chance);
        }
        if self.boots.is_some() {
            words[12] = words.len() as u32;
            words.resize(words.len() + crate::footprints::WORDS, 0);
        }
        words.iter().flat_map(|w| w.to_le_bytes()).collect()
    }
}

/// Lays the trails of `rule` along the worn track's middle line. Each trail
/// starts at a random place on the track, heads along it, and puts down a
/// print each stride, left then right of its own line, which keeps a fixed
/// distance from the middle line. It ends after its length, or where the
/// track ends.
fn walk_trails(stamps: &Stamps, rule: &Trail, k: usize, m: &CellMeasures, out: &mut Vec<Stamp>) {
    let area = m.cell * m.cell;
    let track_of = |p: Vec2| m.track(p);
    // The track's slope, from which its direction is found.
    let gradient = |p: Vec2| -> Option<Vec2> {
        let e = 0.5 * m.cell;
        let gx = track_of(p + Vec2::X * e)? - track_of(p - Vec2::X * e)?;
        let gy = track_of(p + Vec2::Y * e)? - track_of(p - Vec2::Y * e)?;
        let g = Vec2::new(gx, gy) / (2.0 * e);
        (g.length() > 0.05).then(|| g.normalize())
    };
    for y in 0..m.height {
        for x in 0..m.width {
            let Some(cell) = &m.cells[y * m.width + x] else {
                continue;
            };
            let corner = m.min + Vec2::new(x as f32, y as f32) * m.cell;
            let centre = corner + Vec2::splat(0.5 * m.cell);
            let slots = stamps.slots(cell, centre);
            let starts = rule.starts_per_m2.eval(&slots, centre).max(0.0) * area;
            let mut random = Random::new(x as u64, y as u64, (rule.seed as u64) << 8 | (k as u64 + 128));
            for _ in 0..random.poisson(starts) {
                let mut p = corner + Vec2::new(random.unit(), random.unit()) * m.cell;
                let Some(g) = gradient(p) else {
                    continue;
                };
                let mut heading = Vec2::new(-g.y, g.x);
                if random.next() & 1 == 1 {
                    heading = -heading;
                }
                let length = random.range(rule.length_m);
                let mut offset = random.range(rule.offset_m);
                let age = random.range(rule.age);
                let depth = random.range(rule.depth) * (1.0 - 0.5 * age);
                let scale = random.range(rule.scale);
                let mut walked = 0.0;
                let mut left = random.next() & 1 == 1;
                // Steps taken where the track measure finds no bare ground,
                // such as a stretch of the corridor whose walkmesh counts as
                // grass. The trail keeps its heading over up to eight.
                let mut lost = 0;
                while walked < length {
                    let Some(t) = track_of(p) else {
                        break;
                    };
                    if t > offset.abs() + 1.5 {
                        lost += 1;
                        if lost > 8 {
                            break;
                        }
                    } else {
                        lost = 0;
                    }
                    // Along the track, keeping the heading's sense, and
                    // drawn back toward the trail's own line. On the middle
                    // line itself the track measure has no slope, and the
                    // trail keeps its heading.
                    if let Some(g) = gradient(p).filter(|_| lost == 0) {
                        let mut along = Vec2::new(-g.y, g.x);
                        if along.dot(heading) < 0.0 {
                            along = -along;
                        }
                        // The track measure grows on both sides of the
                        // middle line, so the trail keeps `t` near
                        // `|offset|`.
                        let pull = -(t - offset.abs()) * g * 0.6;
                        heading = (heading * 0.6 + along * 0.4 + pull * 0.5).normalize_or(heading);
                    }
                    let stride = random.range(rule.stride_m) * scale;
                    let sideways = Vec2::new(-heading.y, heading.x) * if left { 1.0 } else { -1.0 };
                    let wobble = (random.unit() - 0.5) * 0.25;
                    let at = p + sideways * rule.apart_m * scale;
                    let picture = rule.pictures[(random.next() % rule.pictures.len() as u64) as usize];
                    let pic = &stamps.pictures[picture];
                    out.push(Stamp {
                        centre: at,
                        half: 0.5 * pic.size_m * scale,
                        // The picture's toe points to its top, which is +Y
                        // on the ground before the turn.
                        turn: heading.y.atan2(heading.x) - std::f32::consts::FRAC_PI_2 + wobble,
                        mirrored: left,
                        picture,
                        height_m: pic.height_m * depth,
                        sink_or_age: age,
                    });
                    left = !left;
                    // The trail's line drifts across the track, so its prints
                    // do not keep to one rut or to one side.
                    if rule.drift_m > 0.0 {
                        let (lo, hi) = (rule.offset_m[0].min(rule.offset_m[1]), rule.offset_m[0].max(rule.offset_m[1]));
                        offset = (offset + rule.drift_m * (2.0 * random.unit() - 1.0)).clamp(lo, hi);
                    }
                    p += heading * stride;
                    walked += stride;
                    if out.len() > MOST_STAMPS {
                        return;
                    }
                }
            }
        }
    }
}

/// Two values as half floats in one word, the first in the low half, as
/// WGSL's `unpack2x16float` reads them.
/// Lays `rule`'s bark along `root`: one piece every `every` of a piece's
/// length, each as wide as the root there and turned along it.
fn lay_along(stamps: &Stamps, rule: &Along, k: usize, root: &crate::floor_pieces::PlacedRoot, out: &mut Vec<Stamp>) {
    let points = &root.points;
    if points.len() < 2 {
        return;
    }
    // Lengths along the line.
    let mut along = vec![0.0f32];
    for w in points.windows(2) {
        let d = Vec2::new(w[1][0] - w[0][0], w[1][1] - w[0][1]).length();
        along.push(along.last().copied().unwrap_or(0.0) + d);
    }
    let total = *along.last().unwrap_or(&0.0);
    if total <= 0.0 {
        return;
    }
    let first = points[0];
    let mut random = Random::new(
        (first[0] * 1000.0) as i64 as u64,
        (first[1] * 1000.0) as i64 as u64,
        (rule.seed as u64) << 8 | 0x40 | k as u64,
    );
    let mut s = 0.0f32;
    let mut i = 0usize;
    while s <= total {
        while i + 2 < along.len() && along[i + 1] < s {
            i += 1;
        }
        let span = (along[i + 1] - along[i]).max(1.0e-6);
        let f = ((s - along[i]) / span).clamp(0.0, 1.0);
        let (a, b) = (points[i], points[i + 1]);
        let at = Vec2::new(a[0] + (b[0] - a[0]) * f, a[1] + (b[1] - a[1]) * f);
        let half = a[3] + (b[3] - a[3]) * f;
        let t = s / total;
        let picture = rule.pictures[(random.next() % rule.pictures.len() as u64) as usize];
        let p = &stamps.pictures[picture];
        let scale = (2.0 * half / rule.width_m).max(0.05);
        let length = p.size_m * scale;
        let dir = Vec2::new(b[0] - a[0], b[1] - a[1]);
        let sink = rule.sink[0] + (rule.sink[1] - rule.sink[0]) * t * t;
        out.push(Stamp {
            centre: at,
            half: 0.5 * length,
            turn: dir.y.atan2(dir.x),
            mirrored: random.next() & 1 == 1,
            picture,
            height_m: p.height_m * scale,
            sink_or_age: sink,
        });
        s += (length * rule.every).max(0.005);
    }
}

pub(crate) fn half_pair(a: f32, b: f32) -> u32 {
    f32_to_f16(a) as u32 | (f32_to_f16(b) as u32) << 16
}

/// `v` as an IEEE half float, rounded to nearest, without subnormals.
fn f32_to_f16(v: f32) -> u16 {
    let bits = v.to_bits();
    let sign = ((bits >> 16) & 0x8000) as u16;
    let exp = ((bits >> 23) & 0xff) as i32 - 127 + 15;
    let mant = bits & ((1u32 << 23) - 1);
    if exp <= 0 {
        return sign;
    }
    if exp >= 31 {
        return sign | 0x7bff;
    }
    let mut h = (exp as u32) << 10 | mant >> 13;
    if mant & 0x1000 != 0 {
        h += 1;
    }
    sign | h.min(0x7bff) as u16
}

/// The buffer of a floor with no stamps: a header that counts none.
pub fn no_stamps() -> Vec<u8> {
    vec![0; HEADER_WORDS * 4]
}
