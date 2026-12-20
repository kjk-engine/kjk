//! Roots and large stones on the floors a ground file shapes
//! (`floor_shape`), placed once by `kjk bake-floor` from the rules of
//! `ground/<area>.pieces.toml`.
//!
//! A root on the walkable floor is part of the floor: the bake raises a
//! narrow ridge along its line, with a shallow trough of washed-out soil on
//! either side, and the ground's stamps paint bark along it
//! (`ground_stamps`). Characters walk over it, as the walkmesh does not
//! move. Stones, slabs and the roots that leave the walkable floor are
//! meshes (`ground_stones`). The bake sinks each one into the floor, turns
//! it to the floor's slope and pushes a bed of mud up around it.
//!
//! The bake writes what it placed into `ground/<area>.pieces.placed.toml`,
//! next to the floor bake, so the stamps and the meshes read exactly the
//! places the floor was shaped for. With no rules file the floor is shaped
//! as before and nothing is placed.
//!
//! The rules read the measures `obstacle` (metres to a wall, a rock or the
//! walkmesh's edge), `track` (metres to the middle line of the bare ground)
//! and `up` (how level the walkmesh is, 1 flat). The bake knows no others:
//! `water`, `path` and `gate` read 12, `walk` reads 0 and `light` reads
//! 0.5. Pieces and roots keep to walkable ground.
//!
//! The file:
//!
//! ```toml
//! # Values defined from the measures, as in a ground file.
//! vars = ["across = track / (track + obstacle + 0.05)"]
//!
//! [[roots]]
//! name = "wall-roots"
//! # How many roots start on a square metre.
//! starts_per_m2 = "0.6 * (1 - smooth(0.1, 0.4, obstacle))"
//! # A root stops growing where this passes 0.5.
//! ends = "smooth(0.3, 0.35, 1 - across)"
//! # How long it grows, how wide it is at its start and at its end, and how
//! # high its ridge stands over the floor beside it at its start.
//! length_m = [0.8, 2.5]
//! width_m = [0.07, 0.02]
//! ridge_m = [0.025, 0.04]
//! # How far it turns from straight away from the wall at its start, in
//! # degrees, and how much it wanders as it grows.
//! spread_deg = 50
//! wander = 0.3
//! # How many side roots it has, on average.
//! branches = 0.8
//! seed = 1
//!
//! # Roots that carry on from the trunks a generator made: one starts at
//! # each tip the generator wrote for the trunk's roots and buttresses
//! # (`replacement::RootTip`), runs on its way, and is as wide as the tip at
//! # its start. starts_per_m2 is not read.
//! [[roots]]
//! name = "trunk-roots"
//! from = "trunks"
//! ends = "smooth(0.3, 0.35, 1 - across)"
//! length_m = [1.0, 2.5]
//! width_m = [0.2, 0.03]
//! ridge_m = [0.04, 0.06]
//! spread_deg = 10
//! wander = 0.2
//!
//! [[meshes]]
//! name = "stone_01"
//! # Next to this file: Z up, metres, its lowest point at Z = 0.
//! obj = "402dxn/stones/stone_01.obj"
//! picture = "402dxn/stones/stone_01_col.png"
//! normal = "402dxn/stones/stone_01_nor.png"
//! roughness = "402dxn/stones/stone_01_rough.png"
//! occlusion = "402dxn/stones/stone_01_ao.png"
//!
//! [[stones]]
//! name = "edge-stones"
//! meshes = ["stone_01", "stone_02"]
//! per_m2 = "0.15 * smooth(0.3, 0.5, across) * (1 - smooth(0.85, 0.95, across))"
//! # How wide each is across, in metres.
//! size_m = [0.15, 0.4]
//! # How much of its height sinks into the floor, from 0 to 1.
//! sink = [0.5, 0.7]
//! # 0 turns it to the floor's slope, 1 keeps it upright.
//! level = 0.0
//! # How far it leans by chance, in degrees.
//! tilt_deg = 12
//! # Turned to face away from the wall (as a root mesh), not at random.
//! away = false
//! # The bed of mud pushed up around it: how high, and how far out.
//! bed_m = 0.012
//! bed_reach_m = 0.08
//! # The heights over the floor where its foot takes the floor's surface
//! # whole, and where it no longer takes any.
//! foot_m = [0.02, 0.05]
//! # Only where a rock or a trunk rises within this many metres behind it
//! # (away from the floor), so it leans into rock, not into the air over a
//! # trough or a drop; 0 for anywhere.
//! rock_m = 0.0
//! seed = 2
//! ```

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use bevy::math::{Quat, Vec2, Vec3};
use serde::{Deserialize, Serialize};

use crate::floor_shape::{FloorField, ShapeGrid};
use crate::flora_rules::{Expr, MEASURES, Names};

/// The step between two points of a root's line, in metres.
const ROOT_STEP_M: f32 = 0.04;
/// The most roots and pieces one area may hold.
const MOST_ROOTS: usize = 20_000;
const MOST_PIECES: usize = 20_000;
/// How deep the trough beside a root's ridge is, as a share of the ridge's
/// height, and how many of its half widths out it reaches.
const TROUGH: f32 = 0.45;
const TROUGH_REACH: f32 = 3.0;
/// The side of the cells the roots and pieces are sorted into, in metres.
const INDEX_M: f32 = 0.5;

/// The rules file of area `area` under the mod folder `root`.
pub fn file_of(root: &Path, area: &str) -> Option<PathBuf> {
    Some(
        root.join("ground")
            .join(format!("{}.pieces.toml", area.to_ascii_lowercase())),
    )
    .filter(|p| p.is_file())
}

/// The file of what the bake placed, next to the floor bake `bake`.
pub fn placed_file(bake: &Path) -> PathBuf {
    let stem = bake
        .file_name()
        .and_then(|n| n.to_str())
        .and_then(|n| n.strip_suffix(".shape.bin"))
        .unwrap_or("area")
        .to_string();
    bake.with_file_name(format!("{stem}.pieces.placed.toml"))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FileToml {
    #[serde(default)]
    vars: Vec<String>,
    #[serde(default)]
    roots: Vec<RootToml>,
    #[serde(default)]
    meshes: Vec<MeshToml>,
    #[serde(default)]
    stones: Vec<StoneToml>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RootToml {
    name: String,
    #[serde(default)]
    from: Option<String>,
    #[serde(default = "never")]
    starts_per_m2: String,
    #[serde(default = "never")]
    ends: String,
    length_m: [f32; 2],
    width_m: [f32; 2],
    ridge_m: [f32; 2],
    #[serde(default = "default_spread")]
    spread_deg: f32,
    #[serde(default = "default_wander")]
    wander: f32,
    #[serde(default)]
    branches: f32,
    #[serde(default)]
    seed: u32,
}

fn never() -> String {
    "0".into()
}

fn default_spread() -> f32 {
    45.0
}

fn default_wander() -> f32 {
    0.3
}

/// A mesh the pieces may use, as the file names it.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MeshToml {
    pub name: String,
    pub obj: String,
    pub picture: String,
    pub normal: Option<String>,
    pub roughness: Option<String>,
    pub occlusion: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StoneToml {
    name: String,
    meshes: Vec<String>,
    per_m2: String,
    size_m: [f32; 2],
    #[serde(default = "default_sink")]
    sink: [f32; 2],
    #[serde(default)]
    level: f32,
    #[serde(default)]
    tilt_deg: f32,
    #[serde(default)]
    away: bool,
    #[serde(default)]
    bed_m: f32,
    #[serde(default = "default_bed_reach")]
    bed_reach_m: f32,
    #[serde(default = "default_foot")]
    foot_m: [f32; 2],
    #[serde(default)]
    rock_m: f32,
    #[serde(default)]
    seed: u32,
}

fn default_sink() -> [f32; 2] {
    [0.5, 0.7]
}

fn default_bed_reach() -> f32 {
    0.08
}

fn default_foot() -> [f32; 2] {
    [0.02, 0.05]
}

/// A root rule.
pub struct RootRule {
    pub name: String,
    /// The rule starts one root at each root tip of the trunks a generator
    /// made (`from = "trunks"`), not by `starts_per_m2`.
    from_trunks: bool,
    starts_per_m2: Expr,
    ends: Expr,
    length_m: [f32; 2],
    width_m: [f32; 2],
    ridge_m: [f32; 2],
    spread: f32,
    wander: f32,
    branches: f32,
    seed: u32,
}

/// A stone rule.
pub struct StoneRule {
    pub name: String,
    meshes: Vec<usize>,
    per_m2: Expr,
    size_m: [f32; 2],
    sink: [f32; 2],
    level: f32,
    tilt: f32,
    away: bool,
    bed_m: f32,
    bed_reach_m: f32,
    foot_m: [f32; 2],
    rock_m: f32,
    seed: u32,
}

/// A mesh's size, as its OBJ file has it: how wide its footprint is and how
/// high it stands, in metres.
#[derive(Clone, Copy, Debug)]
pub struct MeshSize {
    pub across: f32,
    pub height: f32,
}

/// An area's rules file.
pub struct PieceRules {
    pub file: PathBuf,
    /// The file's text, which the floor bake's key holds.
    pub text: String,
    vars: Vec<(usize, Expr)>,
    slots: usize,
    pub roots: Vec<RootRule>,
    pub meshes: Vec<MeshToml>,
    sizes: Vec<MeshSize>,
    pub stones: Vec<StoneRule>,
}

impl PieceRules {
    pub fn read(file: &Path) -> Result<PieceRules, String> {
        let text = std::fs::read_to_string(file).map_err(|e| format!("{}: {e}", file.display()))?;
        PieceRules::parse(&text, file)
    }

    pub fn parse(text: &str, file: &Path) -> Result<PieceRules, String> {
        let parsed: FileToml =
            toml::from_str(text).map_err(|e| format!("{}: {e}", file.display()))?;
        let mut names = Names::new();
        let mut vars = Vec::new();
        for var in &parsed.vars {
            let (name, expr) = var
                .split_once('=')
                .ok_or_else(|| format!("`{var}`: a value is `name = expression`"))?;
            let expr = Expr::parse(expr.trim(), &names)?;
            vars.push((names.define(name.trim()), expr));
        }
        let parse = |rule: &str, text: &str| {
            Expr::parse(text, &names).map_err(|why| format!("`{rule}`: {why}"))
        };
        let roots = (parsed.roots.iter())
            .map(|r| {
                let from_trunks = match r.from.as_deref() {
                    None => false,
                    Some("trunks") => true,
                    Some(other) => {
                        return Err(format!(
                            "`{}`: from = \"{other}\" is not known; a root starts from \"trunks\" or by starts_per_m2",
                            r.name
                        ));
                    }
                };
                Ok(RootRule {
                    from_trunks,
                    starts_per_m2: parse(&r.name, &r.starts_per_m2)?,
                    ends: parse(&r.name, &r.ends)?,
                    length_m: r.length_m,
                    width_m: r.width_m,
                    ridge_m: r.ridge_m,
                    spread: r.spread_deg.to_radians(),
                    wander: r.wander.clamp(0.0, 2.0),
                    branches: r.branches.clamp(0.0, 4.0),
                    seed: r.seed,
                    name: r.name.clone(),
                })
            })
            .collect::<Result<Vec<_>, String>>()?;
        let folder = file.parent().unwrap_or(Path::new("."));
        let sizes = (parsed.meshes.iter())
            .map(|m| {
                mesh_size(&folder.join(&m.obj)).map_err(|why| format!("mesh `{}`: {why}", m.name))
            })
            .collect::<Result<Vec<_>, String>>()?;
        let stones = (parsed.stones.iter())
            .map(|s| {
                let meshes = (s.meshes.iter())
                    .map(|name| {
                        parsed
                            .meshes
                            .iter()
                            .position(|m| &m.name == name)
                            .ok_or_else(|| format!("`{}`: no mesh `{name}`", s.name))
                    })
                    .collect::<Result<Vec<_>, String>>()?;
                if meshes.is_empty() {
                    return Err(format!("`{}`: names no mesh", s.name));
                }
                Ok(StoneRule {
                    meshes,
                    per_m2: parse(&s.name, &s.per_m2)?,
                    size_m: s.size_m,
                    sink: [s.sink[0].clamp(0.0, 1.0), s.sink[1].clamp(0.0, 1.0)],
                    level: s.level.clamp(0.0, 1.0),
                    tilt: s.tilt_deg.to_radians(),
                    away: s.away,
                    bed_m: s.bed_m.clamp(0.0, 0.03),
                    bed_reach_m: s.bed_reach_m.clamp(0.01, 0.4),
                    foot_m: s.foot_m,
                    rock_m: s.rock_m.clamp(0.0, 2.0),
                    seed: s.seed,
                    name: s.name.clone(),
                })
            })
            .collect::<Result<Vec<_>, String>>()?;
        Ok(PieceRules {
            file: file.to_path_buf(),
            text: text.to_string(),
            vars,
            slots: names.len(),
            roots,
            meshes: parsed.meshes,
            sizes,
            stones,
        })
    }

    /// The rules' slots at `p`, from the grid's measures.
    fn slots(&self, grid: &ShapeGrid, p: Vec2) -> Option<Vec<f32>> {
        let (track, obstacle, z) = measure(grid, p)?;
        let up = up_at(grid, p);
        let mut slots = vec![0.0; self.slots];
        for (i, m) in MEASURES.iter().enumerate() {
            slots[i] = match *m {
                "obstacle" => obstacle,
                "track" => track,
                "up" => up,
                "light" => 0.5,
                "walk" => 0.0,
                _ => 12.0,
            };
        }
        let _ = z;
        for (slot, expr) in &self.vars {
            slots[*slot] = expr.eval(&slots, p);
        }
        Some(slots)
    }
}

/// The least level of the walkmesh (its normal's height) a piece stands on
/// or a root grows over: the walkmesh's steep faces climb the walls.
const LEVEL_ENOUGH: f32 = 0.6;

/// The track, obstacle and height measures at `p`, from the grid's nearest
/// covered cell, or none off the walkable floor. A cell of the walkmesh
/// that no one walks on (the top of a rock) is off it.
fn measure(grid: &ShapeGrid, p: Vec2) -> Option<(f32, f32, f32)> {
    let c = ((p - grid.min) / grid.cell).floor();
    let (x, y) = (c.x as i64, c.y as i64);
    if x < 0 || y < 0 || x >= grid.width as i64 || y >= grid.height as i64 {
        return None;
    }
    let i = y as usize * grid.width + x as usize;
    let walkable = grid.walk.get(i).is_none_or(|w| *w < 0.05);
    (!grid.z[i].is_nan() && walkable).then(|| (grid.track[i], grid.obstacle[i], grid.z[i]))
}

/// How level the walkmesh is at `p`: its normal's height.
fn up_at(grid: &ShapeGrid, p: Vec2) -> f32 {
    let e = grid.cell;
    let z = |q: Vec2| measure(grid, q).map(|m| m.2);
    match (
        z(p - Vec2::X * e),
        z(p + Vec2::X * e),
        z(p - Vec2::Y * e),
        z(p + Vec2::Y * e),
    ) {
        (Some(x0), Some(x1), Some(y0), Some(y1)) => {
            let g = Vec2::new(x1 - x0, y1 - y0) / (2.0 * e);
            1.0 / (1.0 + g.length_squared()).sqrt()
        }
        _ => 1.0,
    }
}

/// The way away from the nearest obstacle at `p`, seen from above.
fn away_at(grid: &ShapeGrid, p: Vec2) -> Vec2 {
    let e = grid.cell;
    let o = |q: Vec2| measure(grid, q).map_or(0.0, |m| m.1.min(12.0));
    Vec2::new(
        o(p + Vec2::X * e) - o(p - Vec2::X * e),
        o(p + Vec2::Y * e) - o(p - Vec2::Y * e),
    )
    .normalize_or_zero()
}

/// The size of the mesh in the OBJ file `path`.
pub fn mesh_size(path: &Path) -> Result<MeshSize, String> {
    let mesh = read_obj(path)?;
    let (mut lo, mut hi) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
    for p in &mesh.positions {
        lo = lo.min(Vec3::from_array(*p));
        hi = hi.max(Vec3::from_array(*p));
    }
    if hi.x < lo.x {
        return Err("no vertices".into());
    }
    Ok(MeshSize {
        across: (hi.x - lo.x).max(hi.y - lo.y).max(0.01),
        height: (hi.z - lo.z).max(0.005),
    })
}

/// An OBJ file's triangles, each corner with its own place, normal and
/// texture coordinate (Z up, as the file has them).
#[derive(Clone, Debug, Default)]
pub struct ObjMesh {
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub uvs: Vec<[f32; 2]>,
    pub indices: Vec<u32>,
}

/// Reads every object of the OBJ file `path` as one mesh.
pub fn read_obj(path: &Path) -> Result<ObjMesh, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let (mut v, mut vt, mut vn) = (
        Vec::<[f32; 3]>::new(),
        Vec::<[f32; 2]>::new(),
        Vec::<[f32; 3]>::new(),
    );
    let mut mesh = ObjMesh::default();
    let mut seen: HashMap<(usize, usize, usize), u32> = HashMap::new();
    for line in text.lines() {
        let mut words = line.split_whitespace();
        let numbers = |words: std::str::SplitWhitespace| -> Vec<f32> {
            words.filter_map(|w| w.parse().ok()).collect()
        };
        match words.next() {
            Some("v") => {
                let n = numbers(words);
                if n.len() >= 3 {
                    v.push([n[0], n[1], n[2]]);
                }
            }
            Some("vt") => {
                let n = numbers(words);
                if n.len() >= 2 {
                    vt.push([n[0], n[1]]);
                }
            }
            Some("vn") => {
                let n = numbers(words);
                if n.len() >= 3 {
                    vn.push([n[0], n[1], n[2]]);
                }
            }
            Some("f") => {
                let index = |n: &str, len: usize| -> Option<usize> {
                    let i: i64 = n.parse().ok()?;
                    let i = if i < 0 { len as i64 + i } else { i - 1 };
                    (i >= 0 && (i as usize) < len).then_some(i as usize)
                };
                let corners: Vec<u32> = words
                    .filter_map(|w| {
                        let mut parts = w.split('/');
                        let p = index(parts.next()?, v.len())?;
                        let t = parts
                            .next()
                            .and_then(|t| index(t, vt.len()))
                            .unwrap_or(usize::MAX);
                        let n = parts
                            .next()
                            .and_then(|n| index(n, vn.len()))
                            .unwrap_or(usize::MAX);
                        let key = (p, t, n);
                        Some(*seen.entry(key).or_insert_with(|| {
                            mesh.positions.push(v[p]);
                            mesh.uvs.push(vt.get(t).copied().unwrap_or([0.0; 2]));
                            mesh.normals
                                .push(vn.get(n).copied().unwrap_or([0.0, 0.0, 1.0]));
                            (mesh.positions.len() - 1) as u32
                        }))
                    })
                    .collect();
                for k in 1..corners.len().saturating_sub(1) {
                    mesh.indices
                        .extend([corners[0], corners[k], corners[k + 1]]);
                }
            }
            _ => {}
        }
    }
    if mesh.indices.is_empty() {
        return Err(format!("{}: no faces", path.display()));
    }
    Ok(mesh)
}

/// A root's line as the bake placed it: per point its place (game space,
/// on the floor's surface beside the root), its half width and the height
/// of its ridge over the floor beside it.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct PlacedRoot {
    pub rule: String,
    /// `[x, y, z, half width, ridge]` per point, in metres.
    pub points: Vec<[f32; 5]>,
}

/// A mesh piece as the bake placed it.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct PlacedPiece {
    pub rule: String,
    pub mesh: String,
    /// Where the mesh's origin stands, in game space.
    pub at: [f32; 3],
    /// Its turn, as a quaternion (x, y, z, w).
    pub turn: [f32; 4],
    pub scale: f32,
    /// The floor's surface under its middle: a point and its normal.
    pub floor: [f32; 3],
    pub floor_up: [f32; 3],
    /// The heights over the floor where its foot takes the floor's surface
    /// whole, and where it takes none.
    pub foot_m: [f32; 2],
    /// Its radius where it meets the floor, and its bed of mud.
    pub radius_m: f32,
    pub bed_m: f32,
    pub bed_reach_m: f32,
}

/// What the bake placed, as written next to it.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Placed {
    /// The rules file's meshes, so the game needs no rules to draw them.
    #[serde(default)]
    pub meshes: Vec<PlacedMesh>,
    #[serde(default)]
    pub root: Vec<PlacedRoot>,
    #[serde(default)]
    pub piece: Vec<PlacedPiece>,
    /// What the bake has to say about the rules it ran, for its report.
    /// Not written to the file.
    #[serde(skip)]
    pub notes: Vec<String>,
}

/// A mesh's files, under the mod folder's `ground` folder.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct PlacedMesh {
    pub name: String,
    pub obj: String,
    pub picture: String,
    pub normal: Option<String>,
    pub roughness: Option<String>,
    pub occlusion: Option<String>,
}

impl Placed {
    pub fn read(file: &Path) -> Result<Placed, String> {
        let text = std::fs::read_to_string(file).map_err(|e| format!("{}: {e}", file.display()))?;
        toml::from_str(&text).map_err(|e| format!("{}: {e}", file.display()))
    }

    pub fn write(&self, file: &Path) -> Result<(), String> {
        let text = toml::to_string(self).map_err(|e| e.to_string())?;
        let text = format!(
            "# What kjk bake-floor placed from the rules of the area's pieces file:\n# root lines and mesh pieces, in the game's space. Made by the bake; do\n# not edit.\n{text}"
        );
        std::fs::write(file, text).map_err(|e| format!("{}: {e}", file.display()))
    }
}

/// A seeded random generator (SplitMix64).
struct Random(u64);

impl Random {
    fn new(a: u64, b: u64, c: u64) -> Random {
        Random(
            a.wrapping_mul(0x9e37_79b9_7f4a_7c15)
                ^ b.wrapping_mul(0xc2b2_ae3d_27d4_eb4f)
                ^ c.wrapping_mul(0x1656_67b1_9e37_79f9),
        )
    }

    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    fn unit(&mut self) -> f32 {
        (self.next() >> 40) as f32 / (1u64 << 24) as f32
    }

    fn range(&mut self, r: [f32; 2]) -> f32 {
        r[0] + (r[1] - r[0]) * self.unit()
    }

    fn poisson(&mut self, mean: f32) -> u32 {
        if mean <= 0.0 {
            return 0;
        }
        let limit = (-mean.min(30.0)).exp();
        let (mut k, mut p) = (0, 1.0);
        loop {
            p *= self.unit();
            if p <= limit {
                return k;
            }
            k += 1;
        }
    }
}

/// The roots and pieces of an area, sorted by cell, as the floor's shape
/// reads them.
pub struct Pieces {
    pub placed: Placed,
    /// The segments of every root line, each `[a, b]` with the half width
    /// and ridge at each end.
    segments: Vec<([Vec2; 2], [f32; 2], [f32; 2])>,
    roots_in: HashMap<[i32; 2], Vec<u32>>,
    pieces_in: HashMap<[i32; 2], Vec<u32>>,
}

fn cell_of(p: Vec2) -> [i32; 2] {
    (p / INDEX_M).floor().as_ivec2().to_array()
}

impl Pieces {
    /// Sorts `placed` into cells.
    pub fn new(placed: Placed) -> Pieces {
        let mut segments = Vec::new();
        let mut roots_in: HashMap<[i32; 2], Vec<u32>> = HashMap::new();
        for root in &placed.root {
            for w in root.points.windows(2) {
                let (a, b) = (Vec2::new(w[0][0], w[0][1]), Vec2::new(w[1][0], w[1][1]));
                let i = segments.len() as u32;
                segments.push(([a, b], [w[0][3], w[1][3]], [w[0][4], w[1][4]]));
                let reach = Vec2::splat(w[0][3].max(w[1][3]) * TROUGH_REACH + 0.05);
                let (lo, hi) = (cell_of(a.min(b) - reach), cell_of(a.max(b) + reach));
                for y in lo[1]..=hi[1] {
                    for x in lo[0]..=hi[0] {
                        roots_in.entry([x, y]).or_default().push(i);
                    }
                }
            }
        }
        let mut pieces_in: HashMap<[i32; 2], Vec<u32>> = HashMap::new();
        for (i, piece) in placed.piece.iter().enumerate() {
            let c = Vec2::new(piece.floor[0], piece.floor[1]);
            let reach = Vec2::splat(piece.radius_m + piece.bed_reach_m + 0.05);
            let (lo, hi) = (cell_of(c - reach), cell_of(c + reach));
            for y in lo[1]..=hi[1] {
                for x in lo[0]..=hi[0] {
                    pieces_in.entry([x, y]).or_default().push(i as u32);
                }
            }
        }
        Pieces {
            placed,
            segments,
            roots_in,
            pieces_in,
        }
    }

    /// The nearest root segment to `p`: how far it is, and the half width
    /// and ridge there.
    fn nearest_root(&self, p: Vec2) -> Option<(f32, f32, f32)> {
        // The root that stands highest at `p` wins; off every ridge, the
        // nearest by its own width.
        // The rank (how high, then how near) and what was found.
        type Ranked = ((f32, f32), (f32, f32, f32));
        let mut best: Option<Ranked> = None;
        for &i in self.roots_in.get(&cell_of(p)).into_iter().flatten() {
            let ([a, b], w, r) = self.segments[i as usize];
            let ab = b - a;
            let t = ((p - a).dot(ab) / ab.length_squared().max(1.0e-9)).clamp(0.0, 1.0);
            let d = p.distance(a + ab * t);
            let half = (w[0] + (w[1] - w[0]) * t).max(1.0e-3);
            let ridge = r[0] + (r[1] - r[0]) * t;
            let rank = (ridge_profile(d, half) * ridge, -d / half);
            if best.is_none_or(|(b, _)| rank > b) {
                best = Some((rank, (d, half, ridge)));
            }
        }
        best.map(|(_, found)| found)
    }

    /// How much the roots and the stones' beds raise or lower the floor at
    /// `p`, in metres, over the height the rest of the shaping gave it.
    pub fn height(&self, p: Vec2) -> f32 {
        let mut dh = 0.0;
        if let Some((d, half, ridge)) = self.nearest_root(p) {
            let up = ridge_profile(d, half) * ridge;
            let trough = TROUGH
                * ridge
                * smooth(0.5 * half, half, d)
                * (1.0 - smooth(half, TROUGH_REACH * half, d));
            dh += up - trough;
        }
        for &i in self.pieces_in.get(&cell_of(p)).into_iter().flatten() {
            let piece = &self.placed.piece[i as usize];
            if piece.bed_m <= 0.0 {
                continue;
            }
            let d = p.distance(Vec2::new(piece.floor[0], piece.floor[1]));
            let out = (d - piece.radius_m) / piece.bed_reach_m;
            // A bed that rises from under the stone's edge and falls away
            // over its reach, broken up a little round the stone.
            let around = (p - Vec2::new(piece.floor[0], piece.floor[1])).to_angle();
            let ragged = 0.75 + 0.25 * (3.0 * around + piece.at[0] * 7.0).sin();
            let bed = smooth(-0.6, 0.0, out) * (1.0 - smooth(0.0, 1.0, out)) * ragged;
            dh += piece.bed_m * bed;
        }
        dh
    }

    /// The longest an edge may stay uncut at `p`, where a root or a bed
    /// needs a finer cut; infinity elsewhere.
    pub fn step_at(&self, p: Vec2) -> f32 {
        let mut step = f32::INFINITY;
        // Fine enough for three to five points across a ridge, and coarser
        // over its shallow trough: finer steps over thousands of roots took
        // the floor bake past the mod packer's 32 MiB for one file.
        if let Some((d, half, _)) = self.nearest_root(p) {
            if d < 1.3 * half + 0.01 {
                step = (half * 0.9).clamp(0.028, 0.05);
            } else if d < TROUGH_REACH * half + 0.02 {
                step = 0.08;
            }
        }
        for &i in self.pieces_in.get(&cell_of(p)).into_iter().flatten() {
            let piece = &self.placed.piece[i as usize];
            let d = p.distance(Vec2::new(piece.floor[0], piece.floor[1]));
            if piece.bed_m > 0.0 && d < piece.radius_m + piece.bed_reach_m + 0.02 {
                step = step.min(0.05);
            }
        }
        step
    }
}

/// A root's ridge seen across it: 1 on its line, falling to 0 at its half
/// width, rounded like a half-buried cylinder.
fn ridge_profile(d: f32, half: f32) -> f32 {
    let x = (d / half.max(1.0e-3)).min(1.0);
    (1.0 - x * x).max(0.0).sqrt() * (1.0 - smooth(0.85, 1.0, x))
}

fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// A smooth value noise from 0 to 1 along a line.
fn noise1(x: f32, seed: u32) -> f32 {
    let i = x.floor();
    let f = x - i;
    let h = |n: i32| {
        let mut r = Random::new(n as u64, u64::from(seed), 77);
        r.unit()
    };
    let (a, b) = (h(i as i32), h(i as i32 + 1));
    let u = f * f * (3.0 - 2.0 * f);
    a + (b - a) * u
}

/// The steep faces of the rooms (rock walls, cliffs and trunks), sorted
/// into cells seen from above, so a piece can tell whether rock rises
/// behind it.
#[derive(Default)]
pub struct Rock {
    cells: HashMap<[i32; 2], Vec<[Vec3; 3]>>,
}

impl Rock {
    const CELL: f32 = 1.0;

    /// The faces among `triangles` (game space) steeper than about 37
    /// degrees: the foot of a cliff leans back more than its face.
    pub fn new(triangles: impl IntoIterator<Item = [Vec3; 3]>) -> Rock {
        let mut cells: HashMap<[i32; 2], Vec<[Vec3; 3]>> = HashMap::new();
        for t in triangles {
            let Some(n) = (t[1] - t[0]).cross(t[2] - t[0]).try_normalize() else {
                continue;
            };
            if n.z.abs() > 0.8 {
                continue;
            }
            let lo = (t[0].min(t[1]).min(t[2]).truncate() / Self::CELL)
                .floor()
                .as_ivec2();
            let hi = (t[0].max(t[1]).max(t[2]).truncate() / Self::CELL)
                .floor()
                .as_ivec2();
            if (hi - lo).max_element() > 60 {
                continue;
            }
            for y in lo.y..=hi.y {
                for x in lo.x..=hi.x {
                    cells.entry([x, y]).or_default().push(t);
                }
            }
        }
        Rock { cells }
    }

    /// Whether a steep face passes within `near` metres of `p`.
    fn near(&self, p: Vec3, near: f32) -> bool {
        let c = (p.truncate() / Self::CELL).floor().as_ivec2();
        self.cells.get(&[c.x, c.y]).is_some_and(|faces| {
            faces
                .iter()
                .any(|t| closest_on(*t, p).distance_squared(p) < near * near)
        })
    }

    /// Whether rock rises within `reach` metres of the floor point `p`,
    /// toward `-away` (or round it, when `away` is zero), from 5 to 35 cm
    /// over the floor.
    fn behind(&self, p: Vec3, away: Vec2, reach: f32) -> bool {
        let ways: Vec<Vec2> = if away == Vec2::ZERO {
            (0..8)
                .map(|k| Vec2::from_angle(k as f32 * std::f32::consts::FRAC_PI_4))
                .collect()
        } else {
            vec![-away]
        };
        ways.iter().any(|w| {
            let steps = (reach / 0.05).ceil().max(1.0) as usize;
            (1..=steps).any(|i| {
                let q = p.truncate() + *w * (i as f32 * 0.05).min(reach);
                [0.05, 0.2, 0.35]
                    .iter()
                    .any(|h| self.near(q.extend(p.z + h), 0.08))
            })
        })
    }
}

/// The point of triangle `t` nearest `p` (Ericson, Real-Time Collision
/// Detection, 5.1.5).
fn closest_on(t: [Vec3; 3], p: Vec3) -> Vec3 {
    let [a, b, c] = t;
    let (ab, ac, ap) = (b - a, c - a, p - a);
    let (d1, d2) = (ab.dot(ap), ac.dot(ap));
    if d1 <= 0.0 && d2 <= 0.0 {
        return a;
    }
    let bp = p - b;
    let (d3, d4) = (ab.dot(bp), ac.dot(bp));
    if d3 >= 0.0 && d4 <= d3 {
        return b;
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        return a + ab * (d1 / (d1 - d3));
    }
    let cp = p - c;
    let (d5, d6) = (ab.dot(cp), ac.dot(cp));
    if d6 >= 0.0 && d5 <= d6 {
        return c;
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        return a + ac * (d2 / (d2 - d6));
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        return b + (c - b) * ((d4 - d3) / ((d4 - d3) + (d5 - d6)));
    }
    let denom = 1.0 / (va + vb + vc);
    a + ab * (vb * denom) + ac * (vc * denom)
}

/// The tip of a root of a trunk that a generator made, seen from above in
/// game space: where it meets the ground, the level way it runs on, and
/// its width there (`replacement::RootTip`).
#[derive(Clone, Copy, Debug)]
pub struct TrunkTip {
    pub at: Vec2,
    pub dir: Vec2,
    pub width_m: f32,
}

/// Places the roots and pieces of `rules` on `field`'s floor, with `rock`
/// the rooms' steep faces and `tips` the root tips of the trunks a
/// generator made. The field must not hold pieces yet: their heights are
/// read from it.
pub fn place(rules: &PieceRules, field: &FloorField, rock: &Rock, tips: &[TrunkTip]) -> Result<Placed, String> {
    let grid = &field.grid;
    let covered = |p: Vec2| measure(grid, p).is_some();
    let floor_z = |p: Vec2| measure(grid, p).map(|m| m.2 + field.height(p));
    let mut placed = Placed {
        meshes: rules
            .meshes
            .iter()
            .map(|m| PlacedMesh {
                name: m.name.clone(),
                obj: m.obj.clone(),
                picture: m.picture.clone(),
                normal: m.normal.clone(),
                roughness: m.roughness.clone(),
                occlusion: m.occlusion.clone(),
            })
            .collect(),
        ..Placed::default()
    };
    let cell = grid.cell;
    let centre = |x: usize, y: usize| grid.min + (Vec2::new(x as f32, y as f32) + 0.5) * cell;
    // Roots.
    let mut starts: Vec<Vec2> = Vec::new();
    for (k, rule) in rules.roots.iter().enumerate() {
        if rule.from_trunks {
            let (mut off, mut short) = (0, 0);
            for (i, tip) in tips.iter().enumerate() {
                let p = tip.at;
                if !covered(p) || up_at(grid, p) < LEVEL_ENOUGH || starts.iter().any(|s| s.distance(p) < 0.1) {
                    off += 1;
                    continue;
                }
                starts.push(p);
                let mut rng = Random::new(i as u64, 0x7275_6e6b, (u64::from(rule.seed) << 8) | k as u64);
                let dir = if tip.dir == Vec2::ZERO {
                    Vec2::from_angle(rng.unit() * std::f32::consts::TAU)
                } else {
                    Vec2::from_angle((rng.unit() * 2.0 - 1.0) * rule.spread).rotate(tip.dir.normalize())
                };
                let length = rng.range(rule.length_m);
                let seed = rng.next() as u32;
                let ridge = rng.range(rule.ridge_m);
                let width = [tip.width_m.max(rule.width_m[1]), rule.width_m[1]];
                let line = grow(rules, rule, field, p, dir, length, width, ridge, seed);
                if line.points.len() >= 6 {
                    placed.root.push(line);
                } else {
                    short += 1;
                }
            }
            placed.notes.push(format!(
                "{}: {} root tips of generated trunks, {off} off the level shaped floor, {short} too short to keep, {} roots",
                rule.name,
                tips.len(),
                tips.len() - off - short
            ));
            continue;
        }
        for y in 0..grid.height {
            for x in 0..grid.width {
                let c = centre(x, y);
                let Some(slots) = rules.slots(grid, c) else {
                    continue;
                };
                let mean = rule.starts_per_m2.eval(&slots, c).max(0.0) * cell * cell;
                let mut rng =
                    Random::new(x as u64, y as u64, (u64::from(rule.seed) << 8) | k as u64);
                for _ in 0..rng.poisson(mean) {
                    let p = c + (Vec2::new(rng.unit(), rng.unit()) - 0.5) * cell;
                    if !covered(p)
                        || up_at(grid, p) < LEVEL_ENOUGH
                        || starts.iter().any(|s| s.distance(p) < 0.35)
                    {
                        continue;
                    }
                    starts.push(p);
                    let length = rng.range(rule.length_m);
                    let turn = (rng.unit() * 2.0 - 1.0) * rule.spread;
                    let away = away_at(grid, p);
                    let dir = if away == Vec2::ZERO {
                        Vec2::from_angle(rng.unit() * std::f32::consts::TAU)
                    } else {
                        Vec2::from_angle(turn).rotate(away)
                    };
                    let seed = rng.next() as u32;
                    let ridge = rng.range(rule.ridge_m);
                    let line = grow(
                        rules,
                        rule,
                        field,
                        p,
                        dir,
                        length,
                        rule.width_m,
                        ridge,
                        seed,
                    );
                    let branches = rng.poisson(rule.branches);
                    let mut lines = vec![line];
                    for b in 0..branches {
                        let main = &lines[0];
                        if main.points.len() < 8 {
                            break;
                        }
                        let at = (rng.range([0.2, 0.65]) * main.points.len() as f32) as usize;
                        let from = main.points[at];
                        let next = main.points[(at + 1).min(main.points.len() - 1)];
                        let along =
                            Vec2::new(next[0] - from[0], next[1] - from[1]).normalize_or(dir);
                        let side = if rng.unit() < 0.5 { -1.0 } else { 1.0 };
                        let bdir = Vec2::from_angle(side * rng.range([0.4, 0.9])).rotate(along);
                        let left = length * (1.0 - at as f32 / main.points.len() as f32);
                        let w = [from[3] * 2.0 * 0.6, rule.width_m[1] * 0.7];
                        let branch = grow(
                            rules,
                            rule,
                            field,
                            Vec2::new(from[0], from[1]),
                            bdir,
                            left * rng.range([0.3, 0.6]),
                            w,
                            from[4] * 0.6,
                            seed.wrapping_add(b + 1),
                        );
                        lines.push(branch);
                    }
                    for line in lines {
                        if line.points.len() >= 6 {
                            placed.root.push(line);
                        }
                    }
                    if placed.root.len() > MOST_ROOTS {
                        return Err(format!(
                            "the roots' rules place more than {MOST_ROOTS} roots"
                        ));
                    }
                }
            }
        }
    }
    // Pieces, kept apart from one another and off the roots' ridges.
    let roots = Pieces::new(Placed {
        root: placed.root.clone(),
        ..Placed::default()
    });
    let mut taken: Vec<(Vec2, f32)> = Vec::new();
    for (k, rule) in rules.stones.iter().enumerate() {
        for y in 0..grid.height {
            for x in 0..grid.width {
                let c = centre(x, y);
                let Some(slots) = rules.slots(grid, c) else {
                    continue;
                };
                let mean = rule.per_m2.eval(&slots, c).max(0.0) * cell * cell;
                let mut rng = Random::new(
                    x as u64,
                    y as u64,
                    (u64::from(rule.seed) << 8) | 0x80 | k as u64,
                );
                for _ in 0..rng.poisson(mean) {
                    let p = c + (Vec2::new(rng.unit(), rng.unit()) - 0.5) * cell;
                    if up_at(grid, p) < LEVEL_ENOUGH {
                        continue;
                    }
                    let mesh = rule.meshes[(rng.next() % rule.meshes.len() as u64) as usize];
                    let size = rules.sizes[mesh];
                    let across = rng.range(rule.size_m);
                    let scale = across / size.across;
                    let sink = rng.range(rule.sink);
                    // Its radius where it meets the floor: a rounded stone
                    // sunk by half shows its widest girth.
                    let girth = (1.0 - (2.0 * sink - 1.0).powi(2)).max(0.3).sqrt();
                    let radius = 0.5 * across * girth;
                    if taken
                        .iter()
                        .any(|(q, r)| q.distance(p) < 0.9 * (r + radius))
                    {
                        continue;
                    }
                    if !rule.away
                        && let Some((d, half, _)) = roots.nearest_root(p)
                        && d < radius + half
                    {
                        continue;
                    }
                    let Some(z) = floor_z(p) else {
                        continue;
                    };
                    if rule.rock_m > 0.0 {
                        let away = if rule.away {
                            away_at(grid, p)
                        } else {
                            Vec2::ZERO
                        };
                        if !rock.behind(Vec3::new(p.x, p.y, z), away, rule.rock_m + radius) {
                            continue;
                        }
                    }
                    let e = 0.5 * radius.max(0.05);
                    let zs = [
                        floor_z(p + Vec2::X * e),
                        floor_z(p - Vec2::X * e),
                        floor_z(p + Vec2::Y * e),
                        floor_z(p - Vec2::Y * e),
                    ];
                    let normal = match zs {
                        [Some(x1), Some(x0), Some(y1), Some(y0)] => {
                            Vec3::new(-(x1 - x0) / (2.0 * e), -(y1 - y0) / (2.0 * e), 1.0)
                                .normalize()
                        }
                        _ => Vec3::Z,
                    };
                    let yaw = if rule.away {
                        let a = away_at(grid, p);
                        let a = if a == Vec2::ZERO { Vec2::X } else { a };
                        a.to_angle() + (rng.unit() - 0.5) * 0.6
                    } else {
                        rng.unit() * std::f32::consts::TAU
                    };
                    let up = Vec3::Z.lerp(normal, 1.0 - rule.level).normalize();
                    let lean = Quat::from_axis_angle(
                        Vec3::new(rng.unit() - 0.5, rng.unit() - 0.5, 0.0).normalize_or(Vec3::X),
                        rng.unit() * rule.tilt,
                    );
                    let turn =
                        Quat::from_rotation_arc(Vec3::Z, up) * lean * Quat::from_rotation_z(yaw);
                    let at = Vec3::new(p.x, p.y, z) - turn * Vec3::Z * (sink * size.height * scale);
                    taken.push((p, radius));
                    placed.piece.push(PlacedPiece {
                        rule: rule.name.clone(),
                        mesh: rules.meshes[mesh].name.clone(),
                        at: at.to_array(),
                        turn: turn.to_array(),
                        scale,
                        floor: [p.x, p.y, z],
                        floor_up: normal.to_array(),
                        foot_m: rule.foot_m,
                        radius_m: radius,
                        bed_m: rule.bed_m,
                        bed_reach_m: rule.bed_reach_m,
                    });
                    if placed.piece.len() > MOST_PIECES {
                        return Err(format!(
                            "the stones' rules place more than {MOST_PIECES} pieces"
                        ));
                    }
                }
            }
        }
    }
    Ok(placed)
}

/// One root's line from `from`, growing toward `dir` for `length` metres
/// or until its rule's `ends` passes 0.5, its width from `width[0]` to
/// `width[1]`, its ridge from `ridge` to nothing over its last quarter,
/// where it dives into the mud.
#[allow(clippy::too_many_arguments)]
fn grow(
    rules: &PieceRules,
    rule: &RootRule,
    field: &FloorField,
    from: Vec2,
    dir: Vec2,
    length: f32,
    width: [f32; 2],
    ridge: f32,
    seed: u32,
) -> PlacedRoot {
    let grid = &field.grid;
    let steps = (length / ROOT_STEP_M).ceil().max(1.0) as usize;
    let mut path = vec![from];
    let mut p = from;
    let mut heading = dir.to_angle();
    for s in 0..steps {
        let along = s as f32 * ROOT_STEP_M;
        heading += (noise1(along / 0.6, seed) - 0.5) * rule.wander * 0.6
            + (noise1(along / 0.15, seed ^ 0x55) - 0.5) * rule.wander * 0.25;
        // Roots grow round what blocks them rather than into it.
        let away = away_at(grid, p);
        if let Some((_, o, _)) = measure(grid, p)
            && o < 0.15
            && away != Vec2::ZERO
        {
            let a = away.to_angle();
            let diff = (a - heading + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU)
                - std::f32::consts::PI;
            heading += diff * 0.25;
        }
        let next = p + Vec2::from_angle(heading) * ROOT_STEP_M;
        let Some(slots) = rules.slots(grid, next) else {
            break;
        };
        if (s > 4 && rule.ends.eval(&slots, next) > 0.5) || up_at(grid, next) < LEVEL_ENOUGH {
            break;
        }
        path.push(next);
        p = next;
    }
    let n = path.len();
    let points = path
        .iter()
        .enumerate()
        .map(|(i, q)| {
            let t = i as f32 / (n.max(2) - 1) as f32;
            let half = 0.5 * (width[0] + (width[1] - width[0]) * t);
            // The ridge rises over the first few points, out of the soil,
            // and dives into the mud over the last quarter.
            let r = ridge * smooth(0.0, 0.12, t) * (1.0 - smooth(0.7, 1.0, t));
            let z = measure(grid, *q).map_or(0.0, |m| m.2) + field.height(*q);
            [q.x, q.y, z, half, r]
        })
        .collect();
    PlacedRoot {
        rule: rule.name.clone(),
        points,
    }
}
