//! Tree bark: the surface system's bark family on the trees KOTOR draws in
//! the room meshes. A bark takes over the meshes of some textures whose node
//! names match its patterns, such as Dxun's trees, which KOTOR draws with a
//! cliff texture. It is drawn by the rock wall's path (`surface_walls`,
//! `ROCK_WALL`) with the `BARK` switch, which reads the bark's picture along
//! the mesh's own texture coordinates instead of along the world's three
//! axes. The moss, the soil, the lichen, the stains, the large picture and
//! the foot that runs the ground's own shader are the rock's.
//!
//! Each of Dxun's tree meshes is a whole tree: a flared foot, a trunk, and a
//! crown of branches, about 18 m tall (`kjk bark-trunks`). KOTOR's texture
//! coordinates wrap around the trunk and run up it, as a tree tool's do, at
//! about 8 to 20 m to one unit. When a tree spawns (`shaped`), its metres to
//! one unit are measured, so the bark repeats every `tile_m` metres. Its
//! normals are smoothed across its flat faces (`round`), and its triangles
//! are cut into pieces whose new corners are pushed out onto the round
//! surface the smooth normals describe (Phong tessellation, Boubekeur and
//! Alexa 2008, `circle`), so the flat faces of KOTOR's prisms no longer show,
//! in its shading or its outline. Each corner's tangent carries, in W, how
//! many repeats of the bark one unit of the texture coordinates covers, and
//! how high the corner stands over the tree's foot (`BARK_RISE_M`).
//!
//! The bark has depth: its height map is marched along the view (parallax
//! occlusion mapping, `depth_m`), and its ridges shade its furrows from the
//! main light (`shadow`).
//!
//! The bark is read from the same material file as the rock
//! (`surface/materials.toml`), as `[[bark]]` entries, and loads with the
//! rock: an area whose file has no rock draws no bark yet. Only the file's
//! first bark is drawn. Under Classic lighting the trees keep KOTOR's
//! texture.
//!
//! ```toml
//! [[bark]]
//! name = "dxun_wet_bark"
//! # The KOTOR textures whose meshes it may take, and the node names of the
//! # meshes it takes among them, where `*` stands for any run of letters.
//! textures = ["dxn_clif3"]
//! meshes = ["*tree*", "*_log"]
//! # Packed as the rock's: the colour with the height in alpha, and the
//! # normal's X and Y (OpenGL), the roughness and the occlusion.
//! picture = "bark/bark013.png"
//! pbr = "bark/bark013_pbr.png"
//! # The metres one repeat of the picture covers around the trunk, and up it
//! # (default `tile_m`), for a picture squashed to a square.
//! tile_m = 1.0
//! tile_up_m = 1.0
//! # Hex tiling (default true), with hexagons `hex_size` repeats across
//! # (default 1). They do not turn, so the grain keeps its direction.
//! hex = true
//! hex_size = 1.0
//! # How deep the bark's furrows are, in metres (default 0.03), and how dark
//! # the shadows its ridges cast into them are, from 0 to 1 (default 0.8).
//! depth_m = 0.03
//! shadow = 0.8
//! # How round the shading is, from 0 (KOTOR's flat faces) to 1 (default),
//! # how far the cut corners are pushed onto the round surface, from 0 to 1
//! # (default 1, 0 cuts nothing), and the longest edge of the pieces, in
//! # metres (default 0.25).
//! round = 1.0
//! circle = 1.0
//! piece_m = 0.25
//! # How high the ground's soil climbs the foot of the tree, in metres
//! # (default 0.25), and how high the moss grows thick from the foot
//! # (default 1.2).
//! foot_m = 0.25
//! moss_foot_m = 1.2
//! # As the rock's: variation, macro_picture, macro_pbr, macro_tile_m,
//! # macro_colour, macro_relief, streaks, lichen, moss_picture, moss_pbr,
//! # moss, moss_tile_m, soil_picture, soil_pbr, soil_tile_m.
//! ```

use std::path::Path;
use std::sync::Arc;

use asset_odyssey::model::MeshIr;
use bevy::asset::uuid_handle;
use bevy::prelude::*;
use bevy::render::storage::ShaderBuffer;
use serde::Deserialize;

use crate::ground::{GroundParams, GroundView, Surfaces};
use crate::surface_walls::{AreaWalls, Rock};

/// The bark's params, in `GroundParams`' layout, as the rock's.
pub const BARK_PARAMS: Handle<ShaderBuffer> = uuid_handle!("8d2c6e1a-3f4b-4a5d-9e60-1b7c2d8e9f04");
/// The bark's colour, with its height in alpha.
pub const BARK_SURFACES: Handle<Image> = uuid_handle!("9e3d7f2b-4a5c-4b6e-8f71-2c8d3e9fa015");
/// The bark's normal, roughness and occlusion.
pub const BARK_SURFACES_PBR: Handle<Image> = uuid_handle!("af4e803c-5b6d-4c7f-9082-3d9e4fa0b126");

/// The height over a tree's foot that a corner's tangent W counts up to,
/// in metres. Higher corners count as this high.
pub const BARK_RISE_M: f32 = 8.0;
/// Where the rise starts above the whole number in the tangent's W, and the
/// share of a whole number it takes, so it never comes near the next one.
const RISE_FROM: f32 = 0.001;
const RISE_SHARE: f32 = 0.997;
/// The whole number in the tangent's W is the bark's repeats to one unit of
/// the texture coordinates times this.
pub const SCALE_STEPS: f32 = 64.0;
/// How many rounds of cutting a tree's triangles may take.
const CUT_ROUNDS: usize = 8;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct BarkToml {
    name: String,
    textures: Vec<String>,
    meshes: Vec<String>,
    picture: String,
    pbr: String,
    tile_m: f32,
    #[serde(default)]
    tile_up_m: Option<f32>,
    #[serde(default = "quarter")]
    variation: f32,
    #[serde(default = "yes")]
    hex: bool,
    #[serde(default = "one")]
    hex_size: f32,
    #[serde(default)]
    macro_picture: Option<String>,
    #[serde(default)]
    macro_pbr: Option<String>,
    #[serde(default = "ten")]
    macro_tile_m: f32,
    #[serde(default = "half")]
    macro_colour: f32,
    #[serde(default = "one")]
    macro_relief: f32,
    #[serde(default = "half")]
    streaks: f32,
    #[serde(default)]
    lichen: f32,
    #[serde(default)]
    moss_picture: Option<String>,
    #[serde(default)]
    moss_pbr: Option<String>,
    #[serde(default = "moss_share")]
    moss: f32,
    #[serde(default = "moss_tile")]
    moss_tile_m: f32,
    #[serde(default)]
    soil_picture: Option<String>,
    #[serde(default)]
    soil_pbr: Option<String>,
    #[serde(default = "soil_tile")]
    soil_tile_m: f32,
    #[serde(default = "depth")]
    depth_m: f32,
    #[serde(default = "shadow")]
    shadow: f32,
    #[serde(default = "one")]
    round: f32,
    #[serde(default = "one")]
    circle: f32,
    #[serde(default = "piece")]
    piece_m: f32,
    #[serde(default = "foot")]
    foot_m: f32,
    #[serde(default = "moss_foot")]
    moss_foot_m: f32,
}

fn quarter() -> f32 {
    0.25
}
fn half() -> f32 {
    0.5
}
fn one() -> f32 {
    1.0
}
fn ten() -> f32 {
    10.0
}
fn yes() -> bool {
    true
}
fn moss_share() -> f32 {
    0.6
}
fn moss_tile() -> f32 {
    1.5
}
fn soil_tile() -> f32 {
    2.5
}
fn depth() -> f32 {
    0.03
}
fn shadow() -> f32 {
    0.8
}
fn piece() -> f32 {
    0.25
}
fn foot() -> f32 {
    0.25
}
fn moss_foot() -> f32 {
    1.2
}

/// A bark of the material file.
#[derive(Clone, Debug)]
pub struct Bark {
    /// Its pictures and the layers it shares with the rock, as a rock with
    /// no shaping and no hexagons that turn. Its `textures` are the bark's.
    pub rock: Rock,
    /// The node names of the meshes it takes, in lower case, `*` standing
    /// for any run of letters.
    pub meshes: Vec<String>,
    /// How deep its furrows are, in metres, and how dark its ridges'
    /// shadows are, from 0 to 1.
    pub depth_m: f32,
    pub shadow: f32,
    /// How many times its repeats up the tree are longer than around it.
    pub up_stretch: f32,
    /// How round its shading is, and how far the cut corners are pushed
    /// onto the round surface, from 0 to 1, and the longest edge of the
    /// pieces in metres.
    pub round: f32,
    pub circle: f32,
    pub piece_m: f32,
    /// How high the soil climbs its foot, and the moss grows thick, in
    /// metres.
    pub foot_m: f32,
    pub moss_foot_m: f32,
}

impl BarkToml {
    pub(crate) fn read(self, folder: &Path) -> Result<Bark, String> {
        let b = self;
        if b.textures.is_empty() {
            return Err(format!("bark `{}`: `textures` names no texture", b.name));
        }
        if b.meshes.is_empty() {
            return Err(format!("bark `{}`: `meshes` names no mesh", b.name));
        }
        if !(0.05..=20.0).contains(&b.tile_m) {
            return Err(format!("bark `{}`: `tile_m` is from 0.05 to 20", b.name));
        }
        let join = |p: &Option<String>| p.as_deref().map(|p| folder.join(p));
        let rock = Rock {
            name: b.name.clone(),
            textures: b.textures.iter().map(|t| t.to_ascii_lowercase()).collect(),
            except: Vec::new(),
            picture: folder.join(&b.picture),
            pbr: folder.join(&b.pbr),
            tile_m: b.tile_m,
            sharpness: 4.0,
            height_blend: 3.0,
            variation: b.variation.clamp(0.0, 1.0),
            hex: b.hex,
            turn: 0.0,
            hex_size: b.hex_size.clamp(0.1, 4.0),
            macro_picture: join(&b.macro_picture),
            macro_pbr: join(&b.macro_pbr),
            macro_tile_m: b.macro_tile_m.clamp(1.0, 200.0),
            macro_colour: b.macro_colour.clamp(0.0, 1.0),
            macro_relief: b.macro_relief.clamp(0.0, 4.0),
            streaks: b.streaks.clamp(0.0, 1.0),
            lichen: b.lichen.clamp(0.0, 1.0),
            moss_picture: join(&b.moss_picture),
            moss_pbr: join(&b.moss_pbr),
            moss: b.moss.clamp(0.0, 2.0),
            moss_tile_m: b.moss_tile_m.clamp(0.1, 50.0),
            soil_picture: join(&b.soil_picture),
            soil_pbr: join(&b.soil_pbr),
            soil_tile_m: b.soil_tile_m.clamp(0.1, 50.0),
            shape_depth_m: 0.0,
            shape_size_m: 3.0,
            shape_layer_m: 0.9,
            shape_step_m: 0.2,
            bank_width_m: 0.0,
            bank_height_m: 0.0,
        };
        Ok(Bark {
            rock,
            meshes: b.meshes.iter().map(|m| m.to_ascii_lowercase()).collect(),
            depth_m: b.depth_m.clamp(0.0, 0.2),
            shadow: b.shadow.clamp(0.0, 1.0),
            up_stretch: (b.tile_up_m.unwrap_or(b.tile_m) / b.tile_m).clamp(0.1, 10.0),
            round: b.round.clamp(0.0, 1.0),
            circle: b.circle.clamp(0.0, 1.0),
            piece_m: b.piece_m.clamp(0.05, 5.0),
            foot_m: b.foot_m.clamp(0.02, 2.0),
            moss_foot_m: b.moss_foot_m.clamp(0.0, BARK_RISE_M),
        })
    }
}

impl Bark {
    /// Whether a room mesh with `texture` and the node name `node` is a
    /// trunk this bark takes.
    pub fn takes(&self, texture: Option<&str>, node: &str) -> bool {
        texture.is_some_and(|t| self.rock.textures.iter().any(|w| w.eq_ignore_ascii_case(t)))
            && crate::surface_walls::excepted(&self.meshes, node)
    }
}

/// The bark an area draws: its material and its pictures.
#[derive(Clone)]
pub struct AreaBark {
    pub bark: Bark,
    /// Its pictures, loaded as a rock's are.
    pub walls: AreaWalls,
}

impl AreaBark {
    /// `bark` with its pictures, when they read.
    pub fn load(bark: &Bark) -> Result<AreaBark, String> {
        Ok(AreaBark {
            bark: bark.clone(),
            walls: AreaWalls::load_rock(&bark.rock)?,
        })
    }

    /// These pictures with `bark`'s numbers, when `bark` names the same
    /// picture files, unchanged on disk.
    pub fn with_bark(&self, bark: Bark) -> Option<AreaBark> {
        let walls = self.walls.with_rock(bark.rock.clone())?;
        Some(AreaBark { bark, walls })
    }

    /// Its params: the rock's, and in `shade[0]` x how deep the furrows are
    /// in metres, y how dark their shadows are, z how high the moss grows
    /// thick from the foot, w how high the soil climbs it, in metres; in
    /// `shade[1]` x how many times its repeats up the tree are longer than
    /// around it.
    fn params(&self, view: GroundView) -> GroundParams {
        let mut params = self.walls.params(view);
        params.shade[0] = Vec4::new(
            self.bark.depth_m,
            self.bark.shadow,
            self.bark.moss_foot_m,
            self.bark.foot_m,
        );
        params.shade[1] = Vec4::new(self.bark.up_stretch, 0.0, 0.0, 0.0);
        params
    }
}

/// What `kjk bark-trunks` measures of a tree mesh, in its node's space.
#[derive(Clone, Copy, Debug)]
pub struct TreeMeasure {
    /// How far up its lowest and highest corners stand, in metres.
    pub low: f32,
    pub high: f32,
    /// The metres one unit of its texture coordinates covers, along U and
    /// along V, from the median of its triangles weighted by their area.
    pub metres_u: f32,
    pub metres_v: f32,
    /// The share of its triangles' area whose V runs within 30 degrees of
    /// up, in its lowest third (the trunk).
    pub v_up: f32,
    /// The share of its corners whose place another corner shares with a
    /// normal more than 10 degrees apart: its hard edges.
    pub hard: f32,
    /// Its longest edge, in metres.
    pub longest: f32,
}

/// One triangle's metres to one unit of U and of V, its area, its middle,
/// and the direction V runs in.
fn triangle_uv(p: [Vec3; 3], uv: [Vec2; 3]) -> Option<(f32, f32, f32, Vec3, Vec3)> {
    let (e1, e2) = (p[1] - p[0], p[2] - p[0]);
    let (d1, d2) = (uv[1] - uv[0], uv[2] - uv[0]);
    let det = d1.x * d2.y - d1.y * d2.x;
    if det.abs() < 1e-9 {
        return None;
    }
    let along_u = (e1 * d2.y - e2 * d1.y) / det;
    let along_v = (e2 * d1.x - e1 * d2.x) / det;
    let area = 0.5 * e1.cross(e2).length();
    Some((
        along_u.length(),
        along_v.length(),
        area,
        (p[0] + p[1] + p[2]) / 3.0,
        along_v.normalize_or(Vec3::Z),
    ))
}

fn weighted_median(mut values: Vec<(f32, f32)>) -> f32 {
    values.retain(|(v, w)| v.is_finite() && *w > 0.0);
    if values.is_empty() {
        return 0.0;
    }
    values.sort_by(|a, b| a.0.total_cmp(&b.0));
    let total: f32 = values.iter().map(|(_, w)| w).sum();
    let mut seen = 0.0;
    for (v, w) in &values {
        seen += w;
        if seen >= 0.5 * total {
            return *v;
        }
    }
    values.last().map_or(0.0, |(v, _)| *v)
}

fn corners(mesh: &MeshIr, triangle: &[u32; 3]) -> Option<([Vec3; 3], [Vec2; 3])> {
    let p = triangle.map(|i| mesh.positions.get(i as usize).map(|p| Vec3::from_array(*p)));
    let uv = triangle.map(|i| mesh.uv1.get(i as usize).map(|t| Vec2::from_array(*t)));
    Some(([p[0]?, p[1]?, p[2]?], [uv[0]?, uv[1]?, uv[2]?]))
}

/// The measures of the tree mesh `mesh`, `up` being the game's up in its
/// space. None when it has no texture coordinates.
pub fn measure(mesh: &MeshIr, up: Vec3) -> Option<TreeMeasure> {
    if mesh.uv1.len() != mesh.positions.len() || mesh.positions.is_empty() {
        return None;
    }
    let up = up.normalize_or(Vec3::Z);
    let heights = mesh.positions.iter().map(|p| Vec3::from_array(*p).dot(up));
    let low = heights.clone().fold(f32::MAX, f32::min);
    let high = heights.fold(f32::MIN, f32::max);
    let (mut us, mut vs) = (Vec::new(), Vec::new());
    let (mut trunk, mut trunk_up) = (0.0, 0.0);
    let mut longest = 0.0f32;
    for triangle in mesh.indices.as_chunks::<3>().0 {
        let Some((p, uv)) = corners(mesh, triangle) else {
            continue;
        };
        for k in 0..3 {
            longest = longest.max(p[k].distance(p[(k + 1) % 3]));
        }
        let Some((mu, mv, area, middle, v_dir)) = triangle_uv(p, uv) else {
            continue;
        };
        us.push((mu, area));
        vs.push((mv, area));
        if middle.dot(up) < low + (high - low) / 3.0 {
            trunk += area;
            if v_dir.dot(up).abs() > 30f32.to_radians().cos() {
                trunk_up += area;
            }
        }
    }
    let welded = smooth_normals(mesh);
    let hard = mesh
        .normals
        .iter()
        .zip(&welded)
        .filter(|(n, w)| Vec3::from_array(**n).dot(**w) < 10f32.to_radians().cos())
        .count();
    Some(TreeMeasure {
        low,
        high,
        metres_u: weighted_median(us),
        metres_v: weighted_median(vs),
        v_up: if trunk > 0.0 { trunk_up / trunk } else { 0.0 },
        hard: hard as f32 / mesh.positions.len().max(1) as f32,
        longest,
    })
}

/// The key of a corner's place, to a tenth of a millimetre.
fn place_key(p: [f32; 3]) -> [i64; 3] {
    p.map(|v| (f64::from(v) * 10_000.0).round() as i64)
}

/// Each corner's normal smoothed over every triangle that touches its
/// place, whichever corner of it a triangle names: the normals a flat-faced
/// prism would have if it were round.
fn smooth_normals(mesh: &MeshIr) -> Vec<Vec3> {
    let mut sums: std::collections::HashMap<[i64; 3], Vec3> = std::collections::HashMap::new();
    for triangle in mesh.indices.as_chunks::<3>().0 {
        let Some((p, _)) = corners(mesh, triangle) else {
            continue;
        };
        let face = (p[1] - p[0]).cross(p[2] - p[0]);
        for &i in triangle {
            *sums
                .entry(place_key(mesh.positions[i as usize]))
                .or_default() += face;
        }
    }
    mesh.positions
        .iter()
        .enumerate()
        .map(|(i, p)| {
            let own = mesh
                .normals
                .get(i)
                .map_or(Vec3::Z, |n| Vec3::from_array(*n));
            sums.get(&place_key(*p))
                .and_then(|s| s.try_normalize())
                .unwrap_or(own)
        })
        .collect()
}

/// `mesh` with every edge longer than `longest` halved, round after round,
/// each new corner pushed by `push` (0 to 1) from the edge's middle onto the
/// round surface its two ends' `round` normals describe: the mean of the
/// middle's projections onto the planes through each end square to its
/// normal (Phong tessellation). Whether an edge is cut, and where its new
/// corner goes, depend on its ends' places and round normals alone, so the
/// triangles on either side of a hard edge cut it alike and no crack opens.
/// `round` gives the new corners their round normal too.
fn cut_round(mesh: &MeshIr, round: &mut Vec<Vec3>, longest: f32, push: f32) -> MeshIr {
    let mut out = mesh.clone();
    let has_normals = out.normals.len() == out.positions.len();
    let has_uv1 = out.uv1.len() == out.positions.len();
    let has_uv2 = out.uv2.len() == out.positions.len();
    for _ in 0..CUT_ROUNDS {
        let triangles: Vec<[u32; 3]> = out.indices.as_chunks::<3>().0.to_vec();
        let long = |out: &MeshIr, a: u32, b: u32| {
            Vec3::from_array(out.positions[a as usize])
                .distance_squared(Vec3::from_array(out.positions[b as usize]))
                > longest * longest
        };
        if !triangles
            .iter()
            .any(|&[a, b, c]| long(&out, a, b) || long(&out, b, c) || long(&out, c, a))
        {
            break;
        }
        let mut middles: std::collections::HashMap<(u32, u32), u32> =
            std::collections::HashMap::new();
        let mut middle = |out: &mut MeshIr, round: &mut Vec<Vec3>, a: u32, b: u32| -> u32 {
            *middles.entry((a.min(b), a.max(b))).or_insert_with(|| {
                // The ends in an order of their places, so both sides of a
                // hard edge reckon alike.
                let (a, b) = if place_key(out.positions[a as usize])
                    <= place_key(out.positions[b as usize])
                {
                    (a as usize, b as usize)
                } else {
                    (b as usize, a as usize)
                };
                let (pa, pb) = (
                    Vec3::from_array(out.positions[a]),
                    Vec3::from_array(out.positions[b]),
                );
                let (na, nb) = (round[a], round[b]);
                let m = (pa + pb) * 0.5;
                let onto_a = m - na * (m - pa).dot(na);
                let onto_b = m - nb * (m - pb).dot(nb);
                let moved = m + ((onto_a + onto_b) * 0.5 - m) * push;
                out.positions.push(moved.to_array());
                round.push((na + nb).normalize_or(na));
                if has_normals {
                    let n = (Vec3::from_array(out.normals[a]) + Vec3::from_array(out.normals[b]))
                        .normalize_or(Vec3::from_array(out.normals[a]));
                    out.normals.push(n.to_array());
                }
                if has_uv1 {
                    out.uv1.push(
                        ((Vec2::from_array(out.uv1[a]) + Vec2::from_array(out.uv1[b])) * 0.5)
                            .to_array(),
                    );
                }
                if has_uv2 {
                    out.uv2.push(
                        ((Vec2::from_array(out.uv2[a]) + Vec2::from_array(out.uv2[b])) * 0.5)
                            .to_array(),
                    );
                }
                (out.positions.len() - 1) as u32
            })
        };
        let mut indices = Vec::with_capacity(out.indices.len() * 2);
        for [a, b, c] in triangles {
            let (ab, bc, ca) = (long(&out, a, b), long(&out, b, c), long(&out, c, a));
            match (ab, bc, ca) {
                (false, false, false) => indices.extend([a, b, c]),
                (true, false, false) => {
                    let m = middle(&mut out, round, a, b);
                    indices.extend([a, m, c, m, b, c]);
                }
                (false, true, false) => {
                    let m = middle(&mut out, round, b, c);
                    indices.extend([a, b, m, a, m, c]);
                }
                (false, false, true) => {
                    let m = middle(&mut out, round, c, a);
                    indices.extend([a, b, m, m, b, c]);
                }
                (true, true, false) => {
                    let mab = middle(&mut out, round, a, b);
                    let mbc = middle(&mut out, round, b, c);
                    indices.extend([mab, b, mbc, a, mab, mbc, a, mbc, c]);
                }
                (false, true, true) => {
                    let mbc = middle(&mut out, round, b, c);
                    let mca = middle(&mut out, round, c, a);
                    indices.extend([mca, mbc, c, a, b, mbc, a, mbc, mca]);
                }
                (true, false, true) => {
                    let mab = middle(&mut out, round, a, b);
                    let mca = middle(&mut out, round, c, a);
                    indices.extend([a, mab, mca, mab, b, c, mab, c, mca]);
                }
                (true, true, true) => {
                    let mab = middle(&mut out, round, a, b);
                    let mbc = middle(&mut out, round, b, c);
                    let mca = middle(&mut out, round, c, a);
                    indices.extend([a, mab, mca, mab, b, mbc, mca, mbc, c, mab, mbc, mca]);
                }
            }
        }
        out.indices = indices;
    }
    out
}

/// The tree `part` (in its node's space, `to_game` taking it to the game's
/// space) with its normals smoothed and its triangles cut and rounded, with
/// its tangents: in W, how many repeats of the bark one unit of its texture
/// coordinates covers, times `SCALE_STEPS`, plus the corner's height over
/// the tree's foot as a share of `BARK_RISE_M`, scaled into `RISE_FROM` to
/// `RISE_FROM + RISE_SHARE`. None when the mesh has no texture coordinates.
pub fn shaped(bark: &Bark, part: &MeshIr, to_game: Mat4) -> Option<(MeshIr, Vec<[f32; 4]>)> {
    let up = to_game
        .inverse()
        .transform_vector3(Vec3::Z)
        .normalize_or(Vec3::Z);
    let measured = measure(part, up)?;
    let metres = (measured.metres_u * measured.metres_v).sqrt();
    if !(metres > 0.01) {
        return None;
    }
    let scale = ((metres / bark.rock.tile_m) * SCALE_STEPS).round().max(1.0);
    let mut round = smooth_normals(part);
    let mut mesh = part.clone();
    if mesh.normals.len() == mesh.positions.len() {
        for (n, r) in mesh.normals.iter_mut().zip(&round) {
            *n = Vec3::from_array(*n)
                .lerp(*r, bark.round)
                .normalize_or(*r)
                .to_array();
        }
    }
    if bark.circle > 0.0 {
        mesh = cut_round(&mesh, &mut round, bark.piece_m, bark.circle);
    }
    let tangents = mesh
        .positions
        .iter()
        .map(|p| {
            let rise =
                ((Vec3::from_array(*p).dot(up) - measured.low) / BARK_RISE_M).clamp(0.0, 1.0);
            [up.x, up.y, up.z, scale + RISE_FROM + RISE_SHARE * rise]
        })
        .collect();
    Some((mesh, tangents))
}

/// Uploads the loaded area's bark pictures and params, as the rock's are
/// (`surface_walls::update_walls`).
fn update_bark(
    scene: Res<crate::scene::SceneContent>,
    view: Res<GroundView>,
    mut images: ResMut<Assets<Image>>,
    mut buffers: ResMut<Assets<ShaderBuffer>>,
    mut uploaded: Local<crate::ground::Uploaded<Surfaces>>,
    uploads: Option<Res<crate::redo::AreaUploads>>,
) {
    let again = scene.is_changed() || uploads.is_some_and(|uploads| uploads.is_changed());
    if !(again || view.is_changed()) {
        return;
    }
    let bark: Option<&Arc<AreaBark>> = scene.0.walls.as_ref().and_then(|w| w.bark.as_ref());
    if again && uploaded.renew(bark.map(|b| &b.walls.surfaces)) {
        let colour = bark.map_or_else(crate::ground::empty_surfaces, |b| {
            b.walls.surfaces.image(&b.walls.surfaces.colour)
        });
        let pbr = bark.map_or_else(crate::ground::empty_surfaces, |b| {
            b.walls.surfaces.image(&b.walls.surfaces.pbr)
        });
        let _ = images.insert(&BARK_SURFACES, colour);
        let _ = images.insert(&BARK_SURFACES_PBR, pbr);
    }
    let params = bark.map_or_else(GroundParams::default, |b| b.params(*view));
    if let Some(mut buffer) = buffers.get_mut(&BARK_PARAMS) {
        crate::shader_data::set(&mut buffer, &params);
    }
}

/// The bark's placeholders and its upload.
pub struct SurfaceBarkPlugin;

impl Plugin for SurfaceBarkPlugin {
    fn build(&self, app: &mut App) {
        for handle in [&BARK_SURFACES, &BARK_SURFACES_PBR] {
            let _ = app
                .world_mut()
                .resource_mut::<Assets<Image>>()
                .insert(handle, crate::ground::empty_surfaces());
        }
        let _ = app
            .world_mut()
            .resource_mut::<Assets<ShaderBuffer>>()
            .insert(
                &BARK_PARAMS,
                crate::shader_data::buffer_of(&GroundParams::default()),
            );
        app.add_systems(
            Update,
            update_bark.run_if(resource_exists::<crate::scene::SceneContent>),
        );
    }
}
