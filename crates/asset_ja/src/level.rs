//! A Jedi Academy level (`fmt_ja::bsp`) as a model the scene draws, lit by
//! the level's own stored light.
//!
//! The level becomes one model of one node, in metres (`collision::UNIT`),
//! with a mesh for each shader the level draws with. Every mesh is lit
//! through one texture, the level's light atlas ([`Level::light`]), by its
//! second texture coordinates.
//!
//! - **A surface with a lightmap** keeps its place on its lightmap. The
//!   atlas holds the level's lightmaps side by side, [`PAGES_ACROSS`] to a
//!   row.
//! - **A surface lit by its vertices** has no lightmap, or one kept as a
//!   picture beside the level, which is not read yet. Each of its
//!   triangles gets a square block of texels under the lightmaps, about
//!   one texel to [`BLOCK_METRES`] along its longest side, from 2 to
//!   [`BLOCK_MOST`] texels a side, while the atlas stays within
//!   [`ATLAS_MOST`] rows. The corners sit at the middles of the
//!   block's first texel, the last of its first row and the last of its
//!   first column. Every texel holds the corners' colours continued to its
//!   place, so the sampler's blend across the triangle is the blend of the
//!   three colours. A bake of the level writes its light into the block
//!   (`kjk detail-bake`), and a large triangle has as many texels for it
//!   as its size asks. With 2 by 2 texels for every triangle, a lamp's pool
//!   on Hoth's snow broke at each triangle's edge.
//! - **A curved surface** is a grid of control points, every three by three
//!   of them a patch (a quadratic Bézier surface). It is cut into flat
//!   strips, as many as keep the strips within [`PATCH_TOLERANCE`] of the
//!   curve.
//!
//! - **A static model** (`misc_model_static`) is a model of its own that the
//!   level places by an entity, with an origin, angles and a scale. The
//!   level's file does not hold it. It is lit as the game lights it: by the
//!   level's light grid at its origin (`light_grid`), each vertex by how
//!   much it faces the directed light. Its triangles are then lit by their
//!   vertices, as above. The light is read one unit and the entity's
//!   `zoffset` above the origin.
//!
//! Left out: the sky's surfaces, surfaces a shader marks as never drawn,
//! volumes of fog, and lens flares. A moving part (a door, a lift) is drawn
//! where it rests. Only the level's steady light is read, not its three
//! further light styles.

use std::collections::BTreeMap;

use asset_odyssey::anim::{AnimationIr, NodeTrack};
use asset_odyssey::model::{IDENTITY, MeshIr, ModelIr, NodeIr};
use asset_odyssey::texture::{Encoding, TextureFacts, TextureIr};
use fmt_ja::bsp::{
    Bsp, Entity, HOLDS_FOG, LIGHTMAP_SIDE, NEVER_DRAWN, SHOWS_SKY, Surface, SurfaceKind, Vertex,
};
use fmt_ja::md3::Md3;

use crate::light_grid::{ModelLight, light_at};

/// Lightmaps side by side in a row of the light atlas.
pub const PAGES_ACROSS: usize = 8;

/// How far a curved surface's flat strips may lie from the curve, in units.
/// Jedi Academy's renderer cuts a curve by its distance from the viewer, down
/// to 4 units as the game is set up. A model that is cut once is cut finer.
pub const PATCH_TOLERANCE: f32 = 2.0;

/// The most strips one patch is cut into along a side.
const PATCH_STRIPS: usize = 8;

/// The length of a vertex-lit triangle's longest side (metres) that one
/// texel of its block covers (`Blocks`).
pub const BLOCK_METRES: f32 = 2.0;
/// The fewest and the most texels along a side of a vertex-lit triangle's
/// block in the atlas.
const BLOCK_LEAST: usize = 2;
pub const BLOCK_MOST: usize = 32;
/// The most rows the light atlas has. A bake writes the atlas 4 times
/// larger (`kjk detail-bake`), and 8192 texels is the most many graphics
/// cards take along a side. Once the blocks reach it, each further
/// triangle gets the fewest texels.
pub const ATLAS_MOST: usize = 2048;

/// A level ready for the scene.
pub struct Level {
    pub model: ModelIr,
    /// The texture every mesh names as its lightmap ([`light_name`]).
    pub light: TextureIr,
    /// Where a player starts (metres, at the feet) and the way they face
    /// (x, y), from the level's `info_player_start`, else its first
    /// `info_player_deathmatch`.
    pub start: Option<([f32; 3], [f32; 2])>,
    /// The lightmaps kept beside the level that the meshes name, by
    /// number. Each is the picture `beside_path`, and is named among the
    /// scene's textures as `beside_name`.
    pub beside: Vec<u32>,
    /// The shaders of the level's sky surfaces, which are not drawn: the
    /// sky is drawn as a box round the viewer (`sky`).
    pub sky: Vec<String>,
    /// The level's doors (`movers::doors`), each a model of its own that
    /// moves, in the order of their numbers. A level drawn by its rooms
    /// keeps its doors in its own model, and has none here.
    pub doors: Vec<DoorModel>,
    pub tally: Tally,
}

/// A door as the scene draws it: its model, a node for each of its parts,
/// and the clips that open and close it.
#[derive(Debug, Clone)]
pub struct DoorModel {
    pub model: ModelIr,
    pub opening: AnimationIr,
    pub closing: AnimationIr,
}

/// The name of door `door`'s model, of the level `level`.
pub fn door_name(level: &str, door: usize) -> String {
    format!("{level}#door{door}")
}

/// A clip that moves each part of a door from `from` to `to` of its way
/// in `seconds`.
fn door_clip(
    name: &str,
    model: &str,
    door: &crate::movers::Mover,
    (from, to): (f32, f32),
) -> AnimationIr {
    let seconds = door.seconds.max(0.01);
    AnimationIr {
        name: name.to_string(),
        length: seconds,
        transition: 0.0,
        root: None,
        tracks: (door.parts.iter().enumerate())
            .map(|(part, (_, moves))| {
                let at = |share: f32| moves.map(|part| part * share * collision::UNIT);
                NodeTrack {
                    node: format!("{model}_{part}"),
                    positions: vec![(0.0, at(from)), (seconds, at(to))],
                    orientations: Vec::new(),
                }
            })
            .collect(),
        settings: Vec::new(),
        events: Vec::new(),
    }
}

/// The picture of lightmap `page` kept beside the level at `path`
/// (`maps/duel_carbon.bsp` keeps `maps/duel_carbon/lm_0004.tga`). A newer
/// compiler keeps a level's lightmaps so when they are larger than the
/// file's own 128 by 128 texels.
pub fn beside_path(path: &str, page: u32) -> String {
    format!("{}/lm_{page:04}.tga", path.trim_end_matches(".bsp"))
}

/// The name of lightmap `page` kept beside the level `level` among the
/// scene's textures.
pub fn beside_name(level: &str, page: u32) -> String {
    format!("{level}#lm_{page:04}")
}

/// What a level's conversion drew and left out.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Tally {
    /// Surfaces drawn with a lightmap, and lit by their vertices.
    pub lightmapped: usize,
    pub vertex_lit: usize,
    /// Surfaces lit by a lightmap kept as a picture beside the level
    /// (`beside_path`), counted apart from `lightmapped`. A level drawn by
    /// its rooms lights them by their vertices instead, as `vertex_lit`.
    pub kept_beside: usize,
    /// Curved surfaces among them.
    pub patches: usize,
    pub triangles: usize,
    /// Surfaces left out: the sky, never drawn, fog, flares and kinds not
    /// known.
    pub sky: usize,
    pub not_drawn: usize,
    pub fog: usize,
    pub flares: usize,
    pub unknown: usize,
    /// Static models placed, and their triangles (counted in `triangles`
    /// too).
    pub static_models: usize,
    pub static_triangles: usize,
    /// Static models left out: the entity names no model or no origin, or
    /// the model was not found.
    pub static_missing: usize,
    /// The pieces drawn in each room, of a level painted by its rooms
    /// (`Paint::Rooms`); empty otherwise.
    pub rooms: Vec<usize>,
}

/// The name of a level's light atlas among the scene's textures.
pub fn light_name(level: &str) -> String {
    format!("{level}#light")
}

/// One mesh being gathered: the surfaces of one shader.
#[derive(Default)]
struct Batch {
    positions: Vec<[f32; 3]>,
    normals: Vec<[f32; 3]>,
    uv1: Vec<[f32; 2]>,
    /// In atlas texels, turned into coordinates once the atlas has its size.
    uv2: Vec<[f32; 2]>,
    indices: Vec<u32>,
}

impl Batch {
    /// A vertex, lit at `texel` of the atlas.
    fn push(&mut self, corner: &Corner, texel: [f32; 2]) -> u32 {
        self.positions
            .push(corner.position.map(|part| part * collision::UNIT));
        self.normals.push(corner.normal);
        self.uv1.push(corner.st);
        self.uv2.push(texel);
        (self.positions.len() - 1) as u32
    }
}

/// A mesh being gathered: the door and part it belongs to (none for the
/// level's own), its shader, and the lightmap kept beside the level it is
/// lit by (none for the light atlas).
type Key = (Option<(usize, usize)>, String, Option<u32>);

/// A vertex in the level: its place (units), its normal, its texture
/// coordinates and its light as a colour.
struct Corner {
    position: [f32; 3],
    normal: [f32; 3],
    st: [f32; 2],
    color: [u8; 3],
}

impl Corner {
    fn of(vertex: &Vertex, offset: [f32; 3]) -> Corner {
        let [r, g, b, _] = vertex.color[0];
        Corner {
            position: std::array::from_fn(|axis| vertex.position[axis] + offset[axis]),
            normal: vertex.normal,
            st: vertex.st,
            color: [r, g, b],
        }
    }
}

/// A vertex-lit triangle's block in the light atlas: its first texel, its
/// side in texels, and its corners' colours.
struct Block {
    left: usize,
    top: usize,
    side: usize,
    colours: [[u8; 3]; 3],
}

impl Block {
    /// The colour of texel (`x`, `y`) of the block: the corners' colours
    /// continued to it, the first corner's at (0, 0), the second's at
    /// (`side` - 1, 0) and the third's at (0, `side` - 1).
    fn texel(&self, x: usize, y: usize) -> [u8; 3] {
        let span = (self.side - 1) as f32;
        let (u, v) = (x as f32 / span, y as f32 / span);
        let [a, b, c] = self.colours.map(|colour| colour.map(f32::from));
        std::array::from_fn(|channel| {
            (a[channel] + (b[channel] - a[channel]) * u + (c[channel] - a[channel]) * v)
                .round()
                .clamp(0.0, 255.0) as u8
        })
    }
}

/// The blocks of the light atlas that hold the vertex-lit triangles'
/// colours, under the lightmaps, laid in rows as they come.
struct Blocks {
    /// The atlas row the first block starts at.
    top: usize,
    /// The atlas's width in texels.
    width: usize,
    /// Where the next block goes: its column, and the top of its row from
    /// `top`. The row is as high as its highest block so far.
    x: usize,
    y: usize,
    row: usize,
    placed: Vec<Block>,
}

impl Blocks {
    /// A triangle lit by its corners' colours, added to `batch`.
    fn triangle(&mut self, batch: &mut Batch, corners: [Corner; 3]) {
        let longest = (0..3)
            .map(|k| {
                let [p, q] = [&corners[k].position, &corners[(k + 1) % 3].position];
                (0..3)
                    .map(|axis| {
                        let d = p[axis] - q[axis];
                        d * d
                    })
                    .sum::<f32>()
                    .sqrt()
            })
            .fold(0.0f32, collision::vector::fmax)
            * collision::UNIT;
        let mut side =
            ((longest / BLOCK_METRES).ceil() as usize + 1).clamp(BLOCK_LEAST, BLOCK_MOST);
        if self.top + self.y + self.row.max(side) > ATLAS_MOST
            || (self.x + side > self.width && self.top + self.y + self.row + side > ATLAS_MOST)
        {
            side = BLOCK_LEAST;
        }
        if self.x + side > self.width {
            self.y += self.row;
            self.x = 0;
            self.row = 0;
        }
        let (left, top) = (self.x, self.top + self.y);
        self.x += side;
        self.row = self.row.max(side);
        self.placed.push(Block {
            left,
            top,
            side,
            colours: [corners[0].color, corners[1].color, corners[2].color],
        });
        let (near, far) = (0.5, side as f32 - 0.5);
        let texels = [
            [left as f32 + near, top as f32 + near],
            [left as f32 + far, top as f32 + near],
            [left as f32 + near, top as f32 + far],
        ];
        for (corner, texel) in corners.iter().zip(texels) {
            let index = batch.push(corner, texel);
            batch.indices.push(index);
        }
    }

    /// The atlas row below the last block.
    fn bottom(&self) -> usize {
        self.top + self.y + self.row
    }
}

/// A surface's vertices and triangles, a curved one cut into strips. The
/// triangles wind counter-clockwise seen from the front, as the scene
/// draws them.
pub(crate) fn triangles(bsp: &Bsp, surface: &Surface) -> (Vec<Vertex>, Vec<[u32; 3]>) {
    let vertices = bsp.surface_vertices(surface);
    if surface.kind == SurfaceKind::Patch {
        return patch(vertices, surface.patch.0 as usize, surface.patch.1 as usize);
    }
    // The file winds a triangle clockwise seen from its front, as Quake 3
    // does.
    let triangles = bsp
        .surface_indices(surface)
        .as_chunks::<3>()
        .0
        .iter()
        .map(|t| [t[0], t[2], t[1]])
        .collect();
    (vertices.to_vec(), triangles)
}

/// The numbers of a vertex that a curve blends.
const BLENDED: usize = 14;

fn numbers(vertex: &Vertex) -> [f32; BLENDED] {
    let [p, n] = [vertex.position, vertex.normal];
    let [st, light] = [vertex.st, vertex.lightmap_st[0]];
    let c = vertex.color[0].map(f32::from);
    [
        p[0], p[1], p[2], st[0], st[1], light[0], light[1], n[0], n[1], n[2], c[0], c[1], c[2],
        c[3],
    ]
}

fn vertex_of(v: [f32; BLENDED], like: &Vertex) -> Vertex {
    let length = (v[7] * v[7] + v[8] * v[8] + v[9] * v[9]).sqrt();
    let normal = if length > 0.0 {
        [v[7] / length, v[8] / length, v[9] / length]
    } else {
        like.normal
    };
    let mut vertex = *like;
    vertex.position = [v[0], v[1], v[2]];
    vertex.st = [v[3], v[4]];
    vertex.lightmap_st[0] = [v[5], v[6]];
    vertex.normal = normal;
    vertex.color[0] = [v[10], v[11], v[12], v[13]].map(|c| c.round().clamp(0.0, 255.0) as u8);
    vertex
}

/// A quadratic Bézier curve through three control points, at `t`.
fn curve(a: [f32; BLENDED], b: [f32; BLENDED], c: [f32; BLENDED], t: f32) -> [f32; BLENDED] {
    let (wa, wb, wc) = ((1.0 - t) * (1.0 - t), 2.0 * t * (1.0 - t), t * t);
    std::array::from_fn(|i| a[i] * wa + b[i] * wb + c[i] * wc)
}

/// The strips that keep a curve through `a`, `b`, `c` within the tolerance.
/// A quadratic curve cut into `n` chords lies at most a quarter of
/// |a − 2b + c|, over n², from them.
fn strips(a: &Vertex, b: &Vertex, c: &Vertex) -> usize {
    let bend: f32 = (0..3)
        .map(|axis| a.position[axis] - 2.0 * b.position[axis] + c.position[axis])
        .map(|d| d * d)
        .sum::<f32>()
        .sqrt();
    ((bend / (4.0 * PATCH_TOLERANCE)).sqrt().ceil() as usize).clamp(1, PATCH_STRIPS)
}

/// A curved surface of `width` by `height` control points, cut into
/// triangles. Every patch of it is cut into the same number of strips each
/// way, so the patches meet without gaps.
fn patch(control: &[Vertex], width: usize, height: usize) -> (Vec<Vertex>, Vec<[u32; 3]>) {
    let at = |column: usize, row: usize| &control[row * width + column];
    let (across, down) = ((width - 1) / 2, (height - 1) / 2);
    let mut cut = (1, 1);
    for row in 0..height {
        for p in 0..across {
            let n = strips(at(2 * p, row), at(2 * p + 1, row), at(2 * p + 2, row));
            cut.0 = cut.0.max(n);
        }
    }
    for column in 0..width {
        for p in 0..down {
            let n = strips(
                at(column, 2 * p),
                at(column, 2 * p + 1),
                at(column, 2 * p + 2),
            );
            cut.1 = cut.1.max(n);
        }
    }
    // A point of the cut grid: the patch it is in and how far along it.
    let along = |index: usize, patches: usize, cut: usize| {
        let patch = (index / cut).min(patches - 1);
        (patch, (index - patch * cut) as f32 / cut as f32)
    };
    let (columns, rows) = (across * cut.0 + 1, down * cut.1 + 1);
    let mut vertices = Vec::with_capacity(columns * rows);
    for row in 0..rows {
        let (py, ty) = along(row, down, cut.1);
        for column in 0..columns {
            let (px, tx) = along(column, across, cut.0);
            let [a, b, c] = [0, 1, 2].map(|k| {
                let [l, m, r] = [0, 1, 2].map(|i| numbers(at(2 * px + i, 2 * py + k)));
                curve(l, m, r, tx)
            });
            vertices.push(vertex_of(curve(a, b, c, ty), at(2 * px, 2 * py)));
        }
    }
    let mut triangles = Vec::with_capacity((columns - 1) * (rows - 1) * 2);
    for row in 0..rows - 1 {
        for column in 0..columns - 1 {
            let corner = (row * columns + column) as u32;
            let (right, below) = (corner + 1, corner + columns as u32);
            for triangle in [[corner, below, right], [right, below, below + 1]] {
                triangles.push(facing(&vertices, triangle));
            }
        }
    }
    (vertices, triangles)
}

/// `triangle` wound counter-clockwise seen from the side its vertices'
/// normals point to.
fn facing(vertices: &[Vertex], triangle: [u32; 3]) -> [u32; 3] {
    let [a, b, c] = triangle.map(|index| &vertices[index as usize]);
    let edge = |to: &Vertex| -> [f32; 3] {
        std::array::from_fn(|axis| to.position[axis] - a.position[axis])
    };
    let (u, v) = (edge(b), edge(c));
    let face = [
        u[1] * v[2] - u[2] * v[1],
        u[2] * v[0] - u[0] * v[2],
        u[0] * v[1] - u[1] * v[0],
    ];
    let toward: f32 = (0..3)
        .map(|axis| face[axis] * (a.normal[axis] + b.normal[axis] + c.normal[axis]))
        .sum();
    if toward < 0.0 {
        [triangle[0], triangle[2], triangle[1]]
    } else {
        triangle
    }
}

/// Where each moving part rests: the `origin` of the entity that stands
/// for it. A part built round an origin keeps its vertices relative to it.
///
/// The world, model 0, never moves. An entity that names it (`*0`) with an
/// origin used to move the whole level by that origin.
pub(crate) fn rests(bsp: &Bsp) -> BTreeMap<usize, [f32; 3]> {
    bsp.entities
        .iter()
        .filter_map(|entity| Some((entity.model()?, entity.vector("origin")?)))
        .filter(|&(model, _)| model != 0)
        .collect()
}

/// Player start position (in metres at the soles) and facing angle (in degrees),
/// read directly from `info_player_start` or the first `info_player_deathmatch`.
/// Carrying degrees directly avoids platform `cos`/`sin`/`atan2` drift.
pub fn start_pose(bsp: &Bsp) -> Option<([f32; 3], f32)> {
    let of = |class: &str| bsp.entities.iter().find(|entity| entity.class() == class);
    let entity = of("info_player_start").or_else(|| of("info_player_deathmatch"))?;
    let origin = entity.vector("origin")?;
    let raw_deg = (entity.get("angle"))
        .and_then(|angle| angle.trim().parse::<f32>().ok())
        .unwrap_or(0.0);
    // Normalize into (-180, 180] to match the previous `atan2().to_degrees()` range.
    let mut yaw_deg = raw_deg.rem_euclid(360.0);
    if yaw_deg > 180.0 {
        yaw_deg -= 360.0;
    }
    let feet = [origin[0], origin[1], origin[2] + collision::player::SOLE_Z];
    Some((feet.map(|v| v * collision::UNIT), yaw_deg))
}

fn start(bsp: &Bsp) -> Option<([f32; 3], [f32; 2])> {
    let (feet, yaw_deg) = start_pose(bsp)?;
    let (sin, cos) = collision::trig::sin_cos_deg(yaw_deg);
    Some((feet, [cos, sin]))
}

/// A static model's entity: where it stands (units), its three axes
/// (forward, left and up), each as long as the model's scale along it, the
/// axes its normals are turned by, whether it is mirrored, and where its
/// light is read.
struct Stand {
    origin: [f32; 3],
    axes: [[f32; 3]; 3],
    /// The axes of unit length, each divided by the model's scale along it:
    /// the inverse transpose of `axes`, which keeps a normal at right angles
    /// to its surface when the scale differs along the axes.
    normal_axes: [[f32; 3]; 3],
    /// Whether the scale is below 0 along one axis or along all three. A
    /// mirrored model's triangles are wound the other way round.
    mirrored: bool,
    light_at: [f32; 3],
}

impl Stand {
    /// From the entity's `origin`, its `angles` (pitch, yaw and roll, in
    /// degrees) or its `angle` (yaw alone), its `modelscale` (else its
    /// `modelscale_vec`, else 1) and its `zoffset`.
    ///
    /// None when one of these is not a finite number, or when 1 divided by
    /// the scale along an axis is not a finite number. A scale of 0 would
    /// flatten the model. A scale so small that 1 divided by it is too large
    /// for a float (below about 3 × 10⁻³⁹) would turn its normals by an
    /// infinite amount. Such a model was placed with its corners at no
    /// number, flat with normals of no length, or with normals of no number.
    fn of(entity: &Entity) -> Option<Stand> {
        let number = |key: &str| entity.get(key)?.trim().parse::<f32>().ok();
        let finite = |v: [f32; 3]| v.iter().all(|part| part.is_finite());
        let origin = entity.vector("origin").filter(|v| finite(*v))?;
        let yaw = number("angle").unwrap_or(0.0);
        let angles = entity.vector("angles").unwrap_or([0.0, yaw, 0.0]);
        let scale = match number("modelscale") {
            Some(scale) if scale != 0.0 => [scale; 3],
            _ => entity.vector("modelscale_vec").unwrap_or([1.0; 3]),
        };
        let zoffset = number("zoffset").unwrap_or(0.0);
        let finite_inverse = scale.iter().all(|part| part.recip().is_finite());
        if !finite(angles) || !finite(scale) || !finite_inverse || !zoffset.is_finite() {
            return None;
        }
        let (forward, right, up) = collision::trig::angle_vectors(angles);
        let axes = [forward, right.map(|part| -part), up];
        Some(Stand {
            origin,
            axes: std::array::from_fn(|axis| axes[axis].map(|part| part * scale[axis])),
            normal_axes: std::array::from_fn(|axis| axes[axis].map(|part| part / scale[axis])),
            // The sign of each scale, not of their product. The product of
            // three small scales can come out as 0, and a mirrored model
            // was then wound as if it were not.
            mirrored: scale.iter().filter(|part| **part < 0.0).count() % 2 == 1,
            light_at: [origin[0], origin[1], origin[2] + zoffset + 1.0],
        })
    }

    /// A vector of the model along the level's axes.
    fn turned(&self, v: [f32; 3]) -> [f32; 3] {
        along(&self.axes, v)
    }

    /// A normal of the model along the level's axes, of unit length when it
    /// has any.
    fn turned_normal(&self, v: [f32; 3]) -> [f32; 3] {
        let normal = along(&self.normal_axes, v);
        let length = normal.iter().map(|part| part * part).sum::<f32>().sqrt();
        if length > 0.0 {
            normal.map(|part| part / length)
        } else {
            normal
        }
    }
}

/// `v` along the axes `axes`.
fn along(axes: &[[f32; 3]; 3], v: [f32; 3]) -> [f32; 3] {
    std::array::from_fn(|part| v[0] * axes[0][part] + v[1] * axes[1][part] + v[2] * axes[2][part])
}

/// A triangle as the pieces a paint makes of it, each with the model it
/// is drawn in (`Gathered`).
type Pieces<'a> = dyn Fn([Corner; 3]) -> Vec<(usize, [Corner; 3])> + 'a;

/// One static model's triangles, lit by `light`, added to the batches of
/// its shaders (or to the batch `paint` names, when it names one), as the
/// pieces `paint`'s function makes of each. A surface named as a tag
/// (`tag_...`) is left out. Gives the model's triangles.
fn place(
    md3: &Md3,
    stand: &Stand,
    light: &ModelLight,
    paint: Option<(Option<&str>, &Pieces)>,
    gathered: &mut BTreeMap<usize, Gathered>,
) -> usize {
    let mut added = 0;
    for surface in &md3.surfaces {
        let Some(shader) = (surface.shaders.first()).filter(|shader| !shader.is_empty()) else {
            continue;
        };
        if surface.name.to_ascii_lowercase().starts_with("tag_") {
            continue;
        }
        let key = (paint.and_then(|(name, _)| name))
            .map_or_else(|| fmt_ja::game_path(shader), str::to_string);
        let corner = |index: u32| {
            let at = index as usize;
            let position = stand.turned(surface.positions[at]);
            // The normal is turned by the inverse transpose, and lit at
            // unit length. It used to be turned as a place is, so a model
            // scaled more along one axis had its normals lean that way,
            // and a scaled model was lit as many times more as its scale.
            let normal = stand.turned_normal(surface.normals[at]);
            Corner {
                position: std::array::from_fn(|axis| stand.origin[axis] + position[axis]),
                normal,
                st: surface.uvs[at],
                color: light.shade(normal),
            }
        };
        // The file winds a triangle clockwise seen from its front. A
        // mirrored model's front is on the other side, so its triangles are
        // taken as they are wound. They used to face away from the player.
        for &[a, b, c] in &surface.triangles {
            let corners = if stand.mirrored {
                [corner(a), corner(b), corner(c)]
            } else {
                [corner(a), corner(c), corner(b)]
            };
            let pieces = match paint {
                Some((_, pieces)) => pieces(corners),
                None => vec![(0, corners)],
            };
            for (group, piece) in pieces {
                let Some(own) = gathered.get_mut(&group) else {
                    continue;
                };
                let batch = own.batches.entry((None, key.clone(), None)).or_default();
                own.blocks.triangle(batch, piece);
            }
            added += 1;
        }
    }
    added
}

/// Why a surface is not drawn.
enum LeftOut {
    Flare,
    Unknown,
    Sky,
    NotDrawn,
    Fog,
}

fn left_out(bsp: &Bsp, surface: &Surface) -> Option<LeftOut> {
    let shader = &bsp.shaders[surface.shader as usize];
    match surface.kind {
        SurfaceKind::Flare => Some(LeftOut::Flare),
        SurfaceKind::Other(_) => Some(LeftOut::Unknown),
        _ if shader.surface_flags & SHOWS_SKY != 0 => Some(LeftOut::Sky),
        _ if shader.surface_flags & NEVER_DRAWN != 0 => Some(LeftOut::NotDrawn),
        _ if shader.content_flags & HOLDS_FOG != 0 => Some(LeftOut::Fog),
        _ => None,
    }
}

/// A texture with a texel for each room of a level, which a level drawn
/// by its rooms ([`Paint::Rooms`]) is coloured through. Whoever sets a
/// texel's colour colours that room, with no mesh changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Palette {
    /// The palette's name among the scene's textures.
    pub name: String,
}

impl Palette {
    /// The palette's width and height in texels.
    pub const SIDE: usize = 16;
    /// The most rooms a palette colours.
    pub const ROOMS: usize = Palette::SIDE * Palette::SIDE;

    /// The palette of the level `level`.
    pub fn of(level: &str) -> Palette {
        Palette {
            name: format!("{level}#rooms"),
        }
    }

    /// The middle of `room`'s texel, as texture coordinates. Rooms are
    /// counted along the rows.
    fn st(&self, room: usize) -> [f32; 2] {
        let texel = room.min(Palette::ROOMS - 1);
        let side = Palette::SIDE as f32;
        [
            ((texel % Palette::SIDE) as f32 + 0.5) / side,
            ((texel / Palette::SIDE) as f32 + 0.5) / side,
        ]
    }
}

/// What a level's meshes are drawn with.
pub enum Paint<'a> {
    /// Each surface's own shader.
    Shaders,
    /// One mesh, coloured through a palette by room. Every triangle, a
    /// static model's too, is cut where a room's shape crosses it
    /// (`level_rooms::Cutter::pieces`), and each piece takes its room's
    /// texel.
    Rooms(&'a crate::level_rooms::Cutter, &'a Palette),
}

/// What is gathered for one model: the level's own, or one room's. Its
/// meshes by their shader, the blocks its vertex-lit triangles have in its
/// light atlas, and the lightmaps kept beside the level that its meshes
/// name.
struct Gathered {
    batches: BTreeMap<Key, Batch>,
    blocks: Blocks,
    beside: std::collections::BTreeSet<u32>,
}

/// One room of a level drawn by its rooms (`rooms`).
pub struct RoomDrawn {
    /// Its number among the level's rooms (`level_rooms::RoomCuts::names`).
    pub room: usize,
    /// Its model, with each surface's own shader. Its doors are kept in it
    /// where they rest.
    pub model: ModelIr,
    /// Its light atlas: the level's lightmaps, and under them the blocks
    /// of this room's own vertex-lit triangles.
    pub light: TextureIr,
    /// The lightmaps kept beside the level that its meshes name
    /// (`Level::beside`).
    pub beside: Vec<u32>,
}

/// What `draw` gives: each model's meshes, light atlas and lightmaps kept
/// beside the level, and what the level has once.
struct Drawn {
    models: BTreeMap<usize, (Vec<MeshIr>, TextureIr, Vec<u32>)>,
    sky: Vec<String>,
    doors: Vec<DoorModel>,
    tally: Tally,
}

/// The model named `name` that `meshes` make.
fn model_of(name: &str, meshes: Vec<MeshIr>) -> ModelIr {
    ModelIr {
        id: 0,
        name: name.to_string(),
        supermodel: None,
        nodes: vec![NodeIr {
            name: name.to_string(),
            parent: None,
            translation: [0.0; 3],
            rotation: [0.0, 0.0, 0.0, 1.0],
            world: IDENTITY,
            animated: false,
        }],
        meshes,
        lights: Vec::new(),
        emitters: Vec::new(),
        animations: Vec::new(),
        animation_scale: 1.0,
        affected_by_fog: true,
        refusals: Vec::new(),
        folded: Vec::new(),
        face: None,
    }
}

/// The corner at `share` of a triangle's three corners.
fn blend(corners: &[Corner; 3], share: [f32; 3]) -> Corner {
    let mix = |pick: &dyn Fn(&Corner) -> [f32; 3]| -> [f32; 3] {
        let [a, b, c] = [pick(&corners[0]), pick(&corners[1]), pick(&corners[2])];
        std::array::from_fn(|axis| share[0] * a[axis] + share[1] * b[axis] + share[2] * c[axis])
    };
    let normal = mix(&|corner| corner.normal);
    let length = normal.iter().map(|part| part * part).sum::<f32>().sqrt();
    Corner {
        position: mix(&|corner| corner.position),
        normal: if length > 0.0 {
            normal.map(|part| part / length)
        } else {
            corners[0].normal
        },
        st: {
            let [a, b, c] = [corners[0].st, corners[1].st, corners[2].st];
            std::array::from_fn(|axis| share[0] * a[axis] + share[1] * b[axis] + share[2] * c[axis])
        },
        color: mix(&|corner| corner.color.map(f32::from)).map(|part| part.round() as u8),
    }
}

/// `bsp` as a model named `name`, with its light atlas. `md3` reads a
/// static model by its path in the game's files.
pub fn level(name: &str, bsp: &Bsp, md3: &dyn Fn(&str) -> Option<Md3>, paint: &Paint) -> Level {
    let (cutter, palette) = match paint {
        Paint::Shaders => (None, None),
        Paint::Rooms(cutter, palette) => (Some(*cutter), Some(*palette)),
    };
    let mut drawn = draw(name, bsp, md3, cutter, palette, None);
    let (meshes, light, beside) = (drawn.models.remove(&0)).expect("the level's own model");
    Level {
        model: model_of(name, meshes),
        light,
        start: start(bsp),
        beside,
        sky: drawn.sky,
        doors: drawn.doors,
        tally: drawn.tally,
    }
}

/// The rooms `rooms` of `bsp` (their numbers among the rooms `cutter`
/// cuts), each a model named `name` with a light atlas of its own: what a
/// room is drawn as in a map. Every triangle, a static model's too, is cut
/// where a room's shape crosses it (`level_rooms::Cutter::pieces`), and
/// each piece goes to its room. A room's doors are kept in it where they
/// rest.
///
/// The level is gone through once for all of them. Each room used to be
/// drawn by a pass of its own over the whole level, which read every
/// static model, cut every curve into strips and cut every triangle again
/// for each room. A room comes out as it did then.
pub fn rooms(
    name: &str,
    bsp: &Bsp,
    md3: &dyn Fn(&str) -> Option<Md3>,
    cutter: &crate::level_rooms::Cutter,
    rooms: &[usize],
) -> Vec<RoomDrawn> {
    let drawn = draw(name, bsp, md3, Some(cutter), None, Some(rooms));
    (drawn.models.into_iter())
        .map(|(room, (meshes, light, beside))| RoomDrawn {
            room,
            model: model_of(name, meshes),
            light,
            beside,
        })
        .collect()
}

/// `bsp` drawn as one model, or as one for each of `rooms`. With `cutter`,
/// every triangle is cut by the rooms' shapes. With `palette`, each piece
/// is coloured by its room, in one model. With `rooms`, each piece goes to
/// its room's model, and the pieces of other rooms are left out.
fn draw(
    name: &str,
    bsp: &Bsp,
    md3: &dyn Fn(&str) -> Option<Md3>,
    cutter: Option<&crate::level_rooms::Cutter>,
    palette: Option<&Palette>,
    rooms: Option<&[usize]>,
) -> Drawn {
    let mut tally = Tally::default();
    // The model a room's pieces are drawn in: its own, where each room has
    // one, and else the level's one model, numbered 0.
    let model_of_room = |room: usize| -> Option<usize> {
        match rooms {
            Some(rooms) => rooms.contains(&room).then_some(room),
            None => Some(0),
        }
    };
    // The triangles drawn in each room.
    let room_triangles = std::cell::RefCell::new(Vec::<usize>::new());
    // A triangle as its rooms have it: the pieces the cuts make of it, each
    // with the model it is drawn in, with its room's texel for its texture
    // coordinates when the rooms are coloured, and with the places on the
    // light atlas of its corners when it has them.
    type Piece = (usize, [Corner; 3], Option<[[f32; 2]; 3]>);
    let cut = |corners: [Corner; 3], texels: Option<[[f32; 2]; 3]>| -> Vec<Piece> {
        let Some(cutter) = cutter else {
            return vec![(0, corners, texels)];
        };
        let metres = [0, 1, 2].map(|at| corners[at].position.map(|part| part * collision::UNIT));
        (cutter.pieces(metres).into_iter())
            .filter_map(|(room, shares)| {
                let model = model_of_room(room)?;
                let mut counts = room_triangles.borrow_mut();
                if counts.len() <= room {
                    counts.resize(room + 1, 0);
                }
                counts[room] += 1;
                let piece = shares.map(|share| {
                    let mut corner = blend(&corners, share);
                    if let Some(palette) = palette {
                        corner.st = palette.st(room);
                    }
                    corner
                });
                let places = texels.map(|texels| {
                    shares.map(|share| {
                        std::array::from_fn(|axis| {
                            share[0] * texels[0][axis]
                                + share[1] * texels[1][axis]
                                + share[2] * texels[2][axis]
                        })
                    })
                });
                Some((model, piece, places))
            })
            .collect()
    };
    let pages = bsp.lightmaps.len();
    let width = PAGES_ACROSS * LIGHTMAP_SIDE;
    let fresh = || Gathered {
        batches: BTreeMap::new(),
        blocks: Blocks {
            top: pages.div_ceil(PAGES_ACROSS) * LIGHTMAP_SIDE,
            width,
            x: 0,
            y: 0,
            row: 0,
            placed: Vec::new(),
        },
        beside: std::collections::BTreeSet::new(),
    };
    // Each model's own batches, blocks and lightmaps beside the level.
    let mut gathered: BTreeMap<usize, Gathered> = match rooms {
        Some(rooms) => rooms.iter().map(|room| (*room, fresh())).collect(),
        None => BTreeMap::from([(0, fresh())]),
    };
    // The doors, and the door and part of each of the level's models that
    // is part of one. A level drawn by its rooms keeps them in its rooms,
    // and has no doors of their own. It used to give a door model with no
    // meshes for each of them.
    let movers = crate::movers::movers(bsp);
    let (doors, parts) = match cutter {
        Some(_) => (Vec::new(), BTreeMap::new()),
        None => (
            crate::movers::doors(&movers),
            crate::movers::door_parts(&movers),
        ),
    };
    let mut sky = std::collections::BTreeSet::new();
    let rests = rests(bsp);

    for (index, model) in bsp.models.iter().enumerate() {
        let offset = if index == 0 {
            [0.0; 3]
        } else {
            rests.get(&index).copied().unwrap_or([0.0; 3])
        };
        let owner = parts.get(&index).copied();
        let (first, count) = model.surfaces;
        for surface in &bsp.surfaces[first as usize..(first + count) as usize] {
            let shader = &bsp.shaders[surface.shader as usize];
            let left_out = match left_out(bsp, surface) {
                Some(LeftOut::Flare) => Some(&mut tally.flares),
                Some(LeftOut::Unknown) => Some(&mut tally.unknown),
                Some(LeftOut::Sky) => {
                    sky.insert(fmt_ja::game_path(&shader.name));
                    Some(&mut tally.sky)
                }
                Some(LeftOut::NotDrawn) => Some(&mut tally.not_drawn),
                Some(LeftOut::Fog) => Some(&mut tally.fog),
                None => None,
            };
            if let Some(count) = left_out {
                *count += 1;
                continue;
            }
            let (vertices, triangles) = triangles(bsp, surface);
            if triangles.is_empty() {
                continue;
            }
            tally.triangles += triangles.len();
            tally.patches += usize::from(surface.kind == SurfaceKind::Patch);
            let key = palette.map_or_else(|| fmt_ja::game_path(&shader.name), |p| p.name.clone());
            let stored = surface.lightmaps[0].filter(|page| (*page as usize) < pages);
            // A lightmap the file does not hold is a picture beside it, and
            // the surface's places on it are already its own.
            let kept = (surface.lightmaps[0])
                .filter(|page| (*page as usize) >= pages && palette.is_none());
            if let Some(page) = kept {
                tally.kept_beside += 1;
                if cutter.is_some() {
                    for triangle in &triangles {
                        let own = triangle.map(|index| &vertices[index as usize]);
                        let corners = own.map(|vertex| Corner::of(vertex, offset));
                        let places = own.map(|vertex| vertex.lightmap_st[0]);
                        for (model, piece, places) in cut(corners, Some(places)) {
                            let places = places.expect("a lightmapped piece has places");
                            let Some(into) = gathered.get_mut(&model) else {
                                continue;
                            };
                            into.beside.insert(page);
                            let batch =
                                (into.batches.entry((owner, key.clone(), Some(page)))).or_default();
                            for (corner, place) in piece.iter().zip(places) {
                                let index = batch.push(corner, place);
                                batch.indices.push(index);
                            }
                        }
                    }
                } else if let Some(into) = gathered.get_mut(&0) {
                    into.beside.insert(page);
                    let batch = into.batches.entry((owner, key, Some(page))).or_default();
                    let base = batch.positions.len() as u32;
                    for vertex in &vertices {
                        batch.push(&Corner::of(vertex, offset), vertex.lightmap_st[0]);
                    }
                    (batch.indices).extend(triangles.iter().flatten().map(|index| base + index));
                }
                continue;
            }
            match stored {
                Some(page) => {
                    tally.lightmapped += 1;
                    let page = page as usize;
                    let corner = [page % PAGES_ACROSS, page / PAGES_ACROSS]
                        .map(|cell| (cell * LIGHTMAP_SIDE) as f32);
                    let texel = |vertex: &Vertex| {
                        let [s, t] = vertex.lightmap_st[0];
                        let side = LIGHTMAP_SIDE as f32;
                        [corner[0] + s * side, corner[1] + t * side]
                    };
                    if cutter.is_some() {
                        // Two pieces of a surface may be in two rooms, so
                        // each has corners of its own.
                        for triangle in &triangles {
                            let own = triangle.map(|index| &vertices[index as usize]);
                            let corners = own.map(|vertex| Corner::of(vertex, offset));
                            for (model, piece, places) in cut(corners, Some(own.map(texel))) {
                                let places = places.expect("a lightmapped piece has places");
                                let Some(into) = gathered.get_mut(&model) else {
                                    continue;
                                };
                                let batch =
                                    (into.batches.entry((owner, key.clone(), None))).or_default();
                                for (corner, place) in piece.iter().zip(places) {
                                    let index = batch.push(corner, place);
                                    batch.indices.push(index);
                                }
                            }
                        }
                    } else if let Some(into) = gathered.get_mut(&0) {
                        let batch = into.batches.entry((owner, key, None)).or_default();
                        let base = batch.positions.len() as u32;
                        for vertex in &vertices {
                            batch.push(&Corner::of(vertex, offset), texel(vertex));
                        }
                        (batch.indices)
                            .extend(triangles.iter().flatten().map(|index| base + index));
                    }
                }
                None => {
                    tally.vertex_lit += 1;
                    for triangle in &triangles {
                        let corners = triangle.map(|index| &vertices[index as usize]);
                        let corners = corners.map(|vertex| Corner::of(vertex, offset));
                        for (model, piece, _) in cut(corners, None) {
                            let Some(into) = gathered.get_mut(&model) else {
                                continue;
                            };
                            let batch =
                                (into.batches.entry((owner, key.clone(), None))).or_default();
                            into.blocks.triangle(batch, piece);
                        }
                    }
                }
            }
        }
    }

    // Each static model is read once, however often the level places it.
    let mut read: BTreeMap<String, Option<Md3>> = BTreeMap::new();
    for entity in &bsp.entities {
        if entity.class() != "misc_model_static" {
            continue;
        }
        let path = entity.get("model").map(fmt_ja::game_path);
        let model = path.and_then(|path| {
            read.entry(path.clone())
                .or_insert_with(|| md3(&path))
                .as_ref()
        });
        let Some((model, stand)) = model.zip(Stand::of(entity)) else {
            tally.static_missing += 1;
            continue;
        };
        let light = light_at(&bsp.light_grid, stand.light_at);
        let pieces = |corners: [Corner; 3]| -> Vec<(usize, [Corner; 3])> {
            (cut(corners, None).into_iter())
                .map(|(model, piece, _)| (model, piece))
                .collect()
        };
        let paint = cutter.map(|_| {
            (
                palette.map(|palette| palette.name.as_str()),
                &pieces as &Pieces,
            )
        });
        let added = place(model, &stand, &light, paint, &mut gathered);
        tally.static_models += 1;
        tally.static_triangles += added;
        tally.triangles += added;
    }

    let lightmap = light_name(name);
    let mut door_meshes: Vec<Vec<MeshIr>> = vec![Vec::new(); doors.len()];
    let mut models = BTreeMap::new();
    for (number, own) in gathered {
        let height = own.blocks.bottom().max(1);
        let mut rgba = vec![255u8; width * height * 4];
        for (page, texels) in bsp.lightmaps.iter().enumerate() {
            let (left, top) = (
                page % PAGES_ACROSS * LIGHTMAP_SIDE,
                page / PAGES_ACROSS * LIGHTMAP_SIDE,
            );
            for (row, line) in texels
                .as_chunks::<{ LIGHTMAP_SIDE * 3 }>()
                .0
                .iter()
                .enumerate()
            {
                let at = ((top + row) * width + left) * 4;
                for (texel, rgb) in line.as_chunks::<3>().0.iter().enumerate() {
                    rgba[at + texel * 4..at + texel * 4 + 3].copy_from_slice(rgb);
                }
            }
        }
        for block in &own.blocks.placed {
            for y in 0..block.side {
                for x in 0..block.side {
                    let at = ((block.top + y) * width + block.left + x) * 4;
                    rgba[at..at + 3].copy_from_slice(&block.texel(x, y));
                }
            }
        }

        let mut meshes = Vec::new();
        for ((owner, shader, page), batch) in own.batches {
            let mesh = MeshIr {
                node: owner.map_or(0, |(_, part)| part + 1),
                positions: batch.positions,
                normals: batch.normals,
                uv1: batch.uv1,
                uv2: match page {
                    Some(_) => batch.uv2,
                    None => (batch.uv2.into_iter())
                        .map(|[x, y]| [x / width as f32, y / height as f32])
                        .collect(),
                },
                indices: batch.indices,
                texture: Some(shader),
                lightmap: Some(
                    page.map_or_else(|| lightmap.clone(), |page| beside_name(name, page)),
                ),
                transparency_hint: 0,
                skinned: false,
                shadow: true,
                self_illum: [0.0; 3],
                alpha: 1.0,
                ambient: [1.0; 3],
                diffuse: [1.0; 3],
                uv_scroll: None,
                skin: None,
                dangly: None,
                referenced: false,
            };
            match owner {
                Some((door, _)) => door_meshes[door].push(mesh),
                None => meshes.push(mesh),
            }
        }
        let light = TextureIr {
            width: width as u32,
            height: height as u32,
            encoding: Encoding::Rgba8,
            mips: vec![rgba],
            cube: false,
            frames: 1,
            facts: TextureFacts::default(),
            faces: Vec::new(),
            frame_mips: Vec::new(),
        };
        models.insert(number, (meshes, light, own.beside.into_iter().collect()));
    }
    let node = |name: String, parent: Option<usize>| NodeIr {
        name,
        parent,
        translation: [0.0; 3],
        rotation: [0.0, 0.0, 0.0, 1.0],
        world: IDENTITY,
        animated: true,
    };
    let door_models = (doors.iter().zip(door_meshes).enumerate())
        .map(|(number, (door, meshes))| {
            let model = door_name(name, number);
            DoorModel {
                opening: door_clip("opening1", &model, door, (0.0, 1.0)),
                closing: door_clip("closing1", &model, door, (1.0, 0.0)),
                model: ModelIr {
                    id: 0,
                    name: model.clone(),
                    supermodel: None,
                    nodes: std::iter::once(node(model.clone(), None))
                        .chain(
                            (0..door.parts.len())
                                .map(|part| node(format!("{model}_{part}"), Some(0))),
                        )
                        .collect(),
                    meshes,
                    lights: Vec::new(),
                    emitters: Vec::new(),
                    animations: Vec::new(),
                    animation_scale: 1.0,
                    affected_by_fog: true,
                    refusals: Vec::new(),
                    folded: Vec::new(),
                    face: None,
                },
            }
        })
        .collect();
    Drawn {
        models,
        sky: sky.into_iter().collect(),
        doors: door_models,
        tally: Tally {
            rooms: room_triangles.into_inner(),
            ..tally
        },
    }
}
