//! The Ultra path's grass shapes (step 4 of the Ultra grass plan in
//! `docs/research/2026-12-12-youtube-grass-technique.md`).
//!
//! On the Ultra path (`grass::GrassContact`) a tuft can be drawn as more
//! than KOTOR's one upright quad. An area with a flora file (`flora`) draws
//! its layers of plants from the file's sheet: each tuft three curved cards
//! cut from its plant's cell. For tests, `KJK_GRASS_BLADES` draws an area
//! without a file in one of the first prototypes: crossed cards, curved
//! cards cut from a new grass picture, small clumps of modelled blades, or
//! blades made here with no picture. Those keep each tuft's quarter of the
//! area's texture by the area's chances.
//!
//! A patch's mesh holds no data of its own. `grass.wesl` takes each vertex
//! from two lists by the vertex's number: the patch's tufts
//! (`tuft_list`) and the shapes a tuft can take (`shape_list`), so a tuft
//! of a few hundred triangles costs a few bytes a vertex.

use asset_odyssey::grass::Tuft;
use asset_odyssey::texture::{Encoding, TextureIr};
use bevy::asset::RenderAssetUsages;
use bevy::mesh::{MeshVertexAttribute, PrimitiveTopology, VertexFormat};
use bevy::prelude::*;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

mod simple;
use simple::SimpleForm;
#[doc(hidden)]
pub use simple::simplified;
pub use simple::strips;

/// The shapes a tuft can take on the Ultra path.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Shape {
    /// Three of KOTOR's own quads, crossed.
    Cross,
    /// Three curved cards cut from a new grass picture (`cards.png`).
    Cards,
    /// Small clumps of modelled blades (`clumps.obj`, `clumps.png`).
    Clumps,
    /// Blades made here, with no picture.
    Blades,
}

/// A prototype shape for an area without a flora file, asked for by
/// `KJK_GRASS_BLADES` (`cross`, `cards`, `clumps` or `blades`); none
/// otherwise, and the area draws KOTOR's quads.
pub fn shape() -> Option<Shape> {
    match std::env::var("KJK_GRASS_BLADES").ok().as_deref() {
        Some("cards") => Some(Shape::Cards),
        Some("cross") => Some(Shape::Cross),
        Some("clumps") => Some(Shape::Clumps),
        Some("blades") => Some(Shape::Blades),
        _ => None,
    }
}

/// The Grass Density setting (`settings::GRASS_DENSITY`), as the next area
/// loaded reads it.
static DENSITY: AtomicU32 = AtomicU32::new(0x3f80_0000);

/// Takes the Grass Density setting for the next area loaded.
pub fn set_density(density: f32) {
    DENSITY.store(density.clamp(0.25, 8.0).to_bits(), Ordering::Relaxed);
}

/// The Grass Density setting (1 Normal, 2 Dense, 4 Very Dense), or
/// `KJK_GRASS_DENSITY` for a test.
pub fn setting() -> f32 {
    std::env::var("KJK_GRASS_DENSITY")
        .ok()
        .and_then(|value| value.parse::<f32>().ok())
        .filter(|factor| *factor > 0.0)
        .unwrap_or_else(|| f32::from_bits(DENSITY.load(Ordering::Relaxed)))
}

/// How many times the area's density a prototype shape's tufts are placed
/// at. `None` when no prototype is asked for, or its art is missing.
pub fn density() -> Option<f32> {
    let shape = shape()?;
    let needs = match shape {
        Shape::Cross | Shape::Blades => None,
        Shape::Cards => Some("cards.png"),
        Shape::Clumps => Some("clumps.obj"),
    };
    if let Some(file) = needs {
        art(file)?;
    }
    Some(setting())
}

/// A prototype shape's art `file`: `KJK_GRASS_ART/<file>`, for a test.
/// The prototype shapes (`KJK_GRASS_BLADES`) are tests only, so their art
/// is not read from the mods. Without it the area draws KOTOR's quads.
fn art(file: &str) -> Option<PathBuf> {
    let folder = std::env::var_os("KJK_GRASS_ART").filter(|v| !v.is_empty())?;
    let path = PathBuf::from(folder).join(file);
    path.is_file().then_some(path)
}

/// A shaped patch's vertices: one attribute of 4 bytes, never read, which
/// only gives the mesh its number of vertices.
pub const SLOT: MeshVertexAttribute =
    MeshVertexAttribute::new("GrassSlot", 988_540_920, VertexFormat::Float32);

/// A mesh of `count` vertices that hold nothing (`grass.wesl` pulls them).
pub fn blank_mesh(count: usize) -> Mesh {
    Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::RENDER_WORLD,
    )
    .with_inserted_attribute(SLOT, vec![0.0f32; count])
}

/// One vertex of a tuft's shape. `place` is across the ground in quads
/// (x, y, before the tuft's turn) and up as a share of the tuft's height
/// (z); `sway` its share of the wind's push; `uv` its place on the picture
/// (on its quarter when the shape is quartered), v rising up the plant;
/// `shade` the blade's own brightness.
#[derive(Clone, Copy, Debug)]
#[doc(hidden)]
pub struct ShapeVertex {
    pub place: Vec3,
    pub sway: f32,
    pub uv: Vec2,
    pub shade: f32,
    /// On a card that lies on the ground (the flora's `carpet_cell`).
    pub ground: bool,
    /// On the card that lies across the plant, showing it from above (the
    /// kind's `top_cell`).
    pub top: bool,
    /// A real mesh's own normal, in the template's space (Z up).
    pub normal: Option<Vec3>,
    /// The frond or leaf of a real mesh it belongs to (`find_fronds`): x a
    /// number from 0 to 1 that the frond's vertices share, y how much of
    /// the frond's turn it takes (0 at its root, 1 at its tip; 1 on a stiff
    /// blade, which turns about its stalk), z how much it flutters
    /// (0 to 1), w how far along the frond it is (0 its root, 1 its
    /// farthest point). All 0 on cards and blades.
    pub frond: Vec4,
    /// The root of its frond, in the same space as `place`.
    pub root: Vec3,
    /// On a stiff blade (a floating part), the point of its stem it hangs
    /// from, in the same space as `place`, and the share of the frond's
    /// turn that point takes. The blade then follows that point and rocks
    /// about it. `None` elsewhere.
    pub stalk: Option<(Vec3, f32)>,
    /// The way from `place` to its place in the plant's simple form
    /// (`simple`), 0 for a plant that has none.
    pub far: Vec3,
}

/// The shapes a tuft can take and how they are drawn.
pub struct Shapes {
    /// The longest shape's triangles, three corners each. Every shape was
    /// drawn this long before the cull (`padded`).
    pub vertices: usize,
    /// The shapes' corners, shared between their triangles.
    index: ShapeIndex,
    /// How the plants move in the wind at a distance.
    wind: crate::flora::Wind,
    templates: Vec<Vec<ShapeVertex>>,
    /// Each shape's own number of vertices before `padded` made it
    /// `vertices` long.
    lengths: Vec<usize>,
    /// The picture is a sheet of this many cells across and down, one
    /// kind of plant each, the shape's uv on its kind's cell; 0 when the
    /// uv is on the whole picture.
    columns: u32,
    /// The shape samples a picture; else every texel is solid.
    textured: bool,
    /// Its vertices carry their own normals (a real mesh's).
    normals: bool,
    /// Per kind of plant: how it is drawn (`KindGpu`).
    kinds: Vec<KindGpu>,
    /// The picture the shape samples, when not the area's.
    pub art: Option<TextureIr>,
    /// The relief of its picture's leaves (`relief`), which bends the
    /// normals of the kinds shaded with `flora::Shading::relief`.
    pub relief: Option<TextureIr>,
    /// The maps of its leaves (`leaf_maps`), when its kind names any.
    pub maps: Option<TextureIr>,
    /// The flora's kinds that are not cards, each drawn apart from the
    /// rest (`split`): their shapes, and each plant's group (0 the cards,
    /// then one per entry of `others`).
    others: Vec<Group>,
    group_of: Vec<u8>,
}

/// The steps, either way, of one number of a corner's way to the simple form
/// (`far_bits`).
const FAR_STEPS: f32 = 511.0;

/// The words of one corner of a shape as `grass.wesl`'s `ShapeVertex`
/// reads it.
const RECORD_WORDS: usize = 24;

/// The first corners of a shape that stay as they are in its triangle
/// list, so a far flat card, drawn without an index from the shape's first
/// six corners (`grass.wesl`'s `flat_corner`), finds them in place.
pub const KEPT_CORNERS: usize = 6;

/// The shapes' corners, each shared by the triangles that meet at it, so
/// the vertex shader runs once for a corner and not once for each
/// triangle's. A shape's corner is kept once for every set of words that
/// `grass.wesl` reads of it. The first `KEPT_CORNERS` corners of each
/// triangle list stay as they are.
#[derive(Clone, Default)]
struct ShapeIndex {
    /// The most corners of one shape. Every shape's corners are padded to
    /// this many in `shape_list`.
    corners: usize,
    /// Each shape's corners, as `shape_list` holds them.
    records: Vec<Vec<[u32; RECORD_WORDS]>>,
    /// Every shape's triangles as numbers of its own corners, one shape
    /// after another.
    indices: Arc<Vec<u32>>,
    /// Each shape's first index in `indices`.
    firsts: Vec<u32>,
    /// Each shape's own number of corners.
    counts: Vec<u32>,
    /// Each shape's number of indices: its mesh's triangles, three each.
    drawn: Vec<u32>,
    /// Each shape's first `KEPT_CORNERS` corners are its far card and not
    /// part of its mesh (`top_views`).
    carded: bool,
    /// The shapes' simple forms, when they have them.
    simple: Option<SimpleIndex>,
    /// The longest way of a corner to the simple form along one axis, which
    /// `far_bits` is a share of.
    far_span: f32,
}

/// The shapes' simple forms (`simple`). They are laid out alike, so one
/// list of triangles draws the simple form of every shape, and the plants of
/// all of a patch's shapes share one draw.
#[derive(Clone, Default)]
struct SimpleIndex {
    /// The number of the forms' first corner in every shape's corners.
    base: usize,
    /// Each shape's corners of its simple form: copies of the corners of
    /// its full form, which the shader moves all the way.
    records: Vec<Vec<[u32; RECORD_WORDS]>>,
    /// The first of the forms' indices in `ShapeIndex::indices`, and their
    /// number.
    first: u32,
    drawn: u32,
    /// The mean width of each full form's blades, in the units of
    /// `ShapeVertex::place`, and 0 for a shape without a simple form.
    blades: Vec<f32>,
}

/// The simple forms of a plant's shapes as the flora's cull draws them.
#[derive(Clone, Copy, Debug)]
pub struct SimpleDraw {
    /// The first of their indices in `Shapes::indices`, their number, and
    /// the corners the vertex shader runs for per plant.
    pub first: u32,
    pub drawn: u32,
    pub corners: u32,
}

impl ShapeIndex {
    /// The index of the triangle lists `templates`, each `lengths` long
    /// before its padding. The triangles of each shape are put in the
    /// order that lets the graphics card reuse the most corners
    /// (meshoptimizer's vertex cache order).
    ///
    /// With `carded`, a shape's first `KEPT_CORNERS` corners are its far
    /// card (`top_views`): they are kept as they are and left out of the
    /// index, so only the far card's draw reads them. `simple` holds each
    /// shape's simple form, or nothing when the shapes have none.
    fn of(
        templates: &[Vec<ShapeVertex>],
        lengths: &[usize],
        carded: bool,
        simple: &[SimpleForm],
    ) -> ShapeIndex {
        let mut index = ShapeIndex {
            carded,
            far_span: templates
                .iter()
                .flatten()
                .map(|v| v.far.abs().max_element())
                .fold(0.0, f32::max),
            ..ShapeIndex::default()
        };
        let mut indices = Vec::new();
        for (template, &length) in templates.iter().zip(lengths) {
            let length = length.min(template.len());
            let measures = plant_measures(template);
            let mut records: Vec<[u32; RECORD_WORDS]> = Vec::new();
            let mut seen: std::collections::HashMap<[u32; RECORD_WORDS], u32> =
                std::collections::HashMap::new();
            let mut own = Vec::with_capacity(length);
            for (k, (v, m)) in template[..length].iter().zip(&measures).enumerate() {
                let record = corner_record(v, m, index.far_span);
                let number = if k < KEPT_CORNERS {
                    records.push(record);
                    let number = records.len() as u32 - 1;
                    seen.entry(record).or_insert(number);
                    number
                } else {
                    *seen.entry(record).or_insert_with(|| {
                        records.push(record);
                        records.len() as u32 - 1
                    })
                };
                own.push(number);
            }
            if carded {
                // The far card is not part of the mesh.
                own.drain(..KEPT_CORNERS.min(own.len()));
                if own.len().is_multiple_of(3) {
                    own = meshopt::optimize_vertex_cache(&own, records.len());
                }
            } else if own.len() >= KEPT_CORNERS + 3 && own.len().is_multiple_of(3) {
                // The kept corners' two triangles stay first.
                let mut rest = meshopt::optimize_vertex_cache(&own[KEPT_CORNERS..], records.len());
                own.truncate(KEPT_CORNERS);
                own.append(&mut rest);
            }
            index.firsts.push(indices.len() as u32);
            index.drawn.push(own.len() as u32);
            index.counts.push(records.len() as u32);
            index.corners = index.corners.max(records.len());
            indices.extend(own);
            index.records.push(records);
        }
        if !simple.is_empty() && simple.len() == templates.len() {
            let steps = simple::shared_steps(simple);
            let records: Vec<Vec<_>> = templates
                .iter()
                .zip(simple)
                .map(|(template, form)| {
                    let measures = plant_measures(template);
                    form.corners(&steps)
                        .into_iter()
                        .map(|c| corner_record(&template[c], &measures[c], index.far_span))
                        .collect()
                })
                .collect();
            let base = index.corners;
            let triangles = simple::triangles(&steps);
            index.corners += records.iter().map(Vec::len).max().unwrap_or(0);
            index.simple = Some(SimpleIndex {
                base,
                records,
                first: indices.len() as u32,
                drawn: triangles.len() as u32,
                blades: simple.iter().map(|form| form.blade).collect(),
            });
            indices.extend(triangles.iter().map(|c| c + base as u32));
        }
        index.indices = Arc::new(indices);
        index
    }
}

/// The corners each of the triangle lists `templates` keeps once indexed
/// (`ShapeIndex`), and whether the index gives back every triangle
/// (`index_holds`). For the approved tests.
#[doc(hidden)]
pub fn indexed_corners(templates: Vec<Vec<ShapeVertex>>, carded: bool) -> (Vec<u32>, bool) {
    let (_, templates, lengths) = padded(templates);
    let index = ShapeIndex::of(&templates, &lengths, carded, &[]);
    let holds = index_holds(&templates, &lengths, &index);
    (index.counts, holds)
}

/// Whether `index` gives back every one of the triangle lists `templates`
/// (each `lengths` long before its padding): each triangle's corners, in
/// order, are the shape's own corners, and the first `KEPT_CORNERS` stay
/// where they were. The triangles may be in another order, and each may
/// start at another of its three corners, keeping their turn.
fn index_holds(templates: &[Vec<ShapeVertex>], lengths: &[usize], index: &ShapeIndex) -> bool {
    // A carded shape's mesh starts after its far card.
    let from = if index.carded { KEPT_CORNERS } else { 0 };
    type Triangle = [[u32; RECORD_WORDS]; 3];
    let turned = |t: Triangle| {
        let first = (0..3).min_by_key(|&k| t[k]).unwrap_or(0);
        [t[first], t[(first + 1) % 3], t[(first + 2) % 3]]
    };
    templates.iter().enumerate().all(|(shape, template)| {
        let length = lengths[shape].min(template.len());
        if !length.is_multiple_of(3) {
            return false;
        }
        let first = index.firsts[shape] as usize;
        let Some(own) = index.indices.get(first..first + length - from.min(length)) else {
            return false;
        };
        let records = &index.records[shape];
        let measures = plant_measures(template);
        let wanted: Vec<[u32; RECORD_WORDS]> = template[..length]
            .iter()
            .zip(&measures)
            .map(|(v, m)| corner_record(v, m, index.far_span))
            .collect();
        let kept = (0..KEPT_CORNERS.min(length)).all(|k| {
            (index.carded || own.get(k).is_some_and(|&n| n as usize == k))
                && records.get(k) == Some(&wanted[k])
        });
        let given: Option<Vec<Triangle>> = own
            .as_chunks::<3>()
            .0
            .iter()
            .map(|t| {
                Some(turned([
                    *records.get(t[0] as usize)?,
                    *records.get(t[1] as usize)?,
                    *records.get(t[2] as usize)?,
                ]))
            })
            .collect();
        let Some(mut given) = given else {
            return false;
        };
        let mut asked: Vec<Triangle> = wanted[from.min(length)..]
            .as_chunks::<3>()
            .0
            .iter()
            .map(|&t| turned(t))
            .collect();
        given.sort();
        asked.sort();
        kept && given == asked
    })
}

/// The words of the corner `v` of a shape, with its measures `m`, as
/// `grass.wesl`'s `ShapeVertex` reads them, `far_span` its shapes' longest
/// way to the simple form.
fn corner_record(v: &ShapeVertex, m: &PlantMeasure, far_span: f32) -> [u32; RECORD_WORDS] {
    let (stalk, share) = v.stalk.unwrap_or((v.root, -1.0));
    [
        v.place.x,
        v.place.y,
        v.place.z,
        v.sway,
        v.uv.x,
        v.uv.y,
        v.shade,
        match v.normal {
            Some(n) => f32::from_bits(octahedron_bits(n)),
            None if v.ground => 1.0,
            None if v.top => 2.0,
            None => 0.0,
        },
        f32::from_bits(octahedron_bits(m.out)),
        m.up,
        m.reach,
        m.tip,
        v.frond.x,
        v.frond.y,
        v.frond.z,
        v.frond.w,
        v.root.x,
        v.root.y,
        v.root.z,
        f32::from_bits(far_bits(v.far, far_span)),
        stalk.x,
        stalk.y,
        stalk.z,
        share,
    ]
    .map(f32::to_bits)
}

/// `way` as three 10-bit numbers, each a share of `span` in `FAR_STEPS`
/// steps either way, as `grass.wesl`'s `far_way` reads them. The top two
/// bits stay 0, so the word is never a float's NaN.
fn far_bits(way: Vec3, span: f32) -> u32 {
    if span <= 0.0 {
        return 0;
    }
    let steps = |c: f32| ((c / span).clamp(-1.0, 1.0) * FAR_STEPS + FAR_STEPS).round() as u32;
    steps(way.x) | (steps(way.y) << 10) | (steps(way.z) << 20)
}

/// How far a shape reaches about its tuft's point, in the units of
/// `ShapeVertex::place`: across the ground in quads, and from its lowest
/// to its highest point as shares of the tuft's height.
#[derive(Clone, Copy, Debug)]
pub struct ShapeReach {
    pub across: f32,
    pub low: f32,
    pub high: f32,
    /// It has a stiff blade, which turns about its stalk as well as with
    /// its frond (`ShapeVertex::stalk`).
    pub stiff: bool,
}

/// What the flora's cull on the graphics card (`game_grass`'s
/// `flora_cull`) needs of a kind of plant, as `grass.wesl` places it.
#[derive(Clone, Copy, Debug)]
pub struct KindCull {
    /// The tuft's height as a share of quad × size.
    pub height: f32,
    /// Its cards' width against a quad, which grows with the tuft's size
    /// when `widen` is set.
    pub width: f32,
    pub widen: bool,
    /// A real mesh, and a piece of one that lies on the ground.
    pub mesh: bool,
    pub lies: bool,
    /// Gone from this distance² from the camera.
    pub far2: f32,
    /// Whole to this distance² from the camera, fading out from there to
    /// `far2`.
    pub near2: f32,
    /// One flat card from this distance² from the camera, 0 when the kind
    /// never turns flat.
    pub flat2: f32,
    /// Still drawn as itself, beside its far card, to this distance²: a
    /// piece that lies on the ground changes over `LIE_FLAT_BAND_M`
    /// (`flat2` for a kind that changes at once).
    pub flat_end2: f32,
    /// The most its fronds turn in a full gust, in radians, and how far a
    /// leaflet flutters as a share of the plant's height. 0 for a kind
    /// without fronds.
    pub turns: f32,
    pub flutter: f32,
    /// How strongly the far plants lean with the gusts against the near
    /// ones (`flora::Wind::far_lean`).
    pub far_lean: f32,
}

/// The shapes of a kind of plant that is not drawn from the sheet's cards:
/// a real mesh's variants, or blades made here.
struct Group {
    templates: Vec<Vec<ShapeVertex>>,
    /// Each template's simple form, or nothing when they have none.
    simple: Vec<SimpleForm>,
    art: Option<TextureIr>,
    relief: Option<TextureIr>,
    maps: Option<TextureIr>,
    normals: bool,
    /// Each template's first `KEPT_CORNERS` corners are its far card, and
    /// not part of its mesh (`top_views`).
    carded: bool,
}

/// The most kinds of plant (`grass.wesl`'s `KINDS`).
const KINDS: usize = crate::flora::MOST_KINDS;

/// `KindGpu::flags`: a card lies on the ground under the plant
/// (`carpet_cell`).
const KIND_CARPET: u32 = 1;
/// Far away, the plant is one flat card turned to the camera.
const KIND_FLAT_FAR: u32 = 2;
/// It fades with a dither between the camera and the main character.
const KIND_CAMERA_FADE: u32 = 4;
/// Its cards widen with the tuft's size, as they grow taller.
const KIND_WIDEN: u32 = 8;
/// A card lies across the plant, showing it from above (`top_cell`).
const KIND_TOP: u32 = 16;
/// A real mesh (`flora::KindShape::Mesh`): its own normals, and its base
/// at the ground.
const KIND_MESH: u32 = 32;
/// A piece that lies on the ground and follows its slope.
const KIND_LIE: u32 = 64;
/// A plant of the flora, shaded by its kind's `flora::Shading`. The
/// prototype shapes (`Shape`) are not.
const KIND_SHADED: u32 = 128;
/// A real mesh whose fronds and leaves each sway on their own
/// (`flora::Sway`, `find_fronds`).
const KIND_FRONDS: u32 = 256;

/// A kind of plant as `grass.wesl`'s `Kind` reads it.
#[derive(Clone, Copy, Debug)]
struct KindGpu {
    /// The colour multiplied in at the root and at the top.
    low: Vec3,
    high: Vec3,
    /// The tuft's height as a share of quad × size.
    height: f32,
    /// Its colour in the map pictures, and how high its layer stands
    /// (`flora::Height`, 0 to 3).
    map: Vec3,
    tier: f32,
    /// Its cell of the sheet, its flags, and the carpet's cell.
    cell: u32,
    flags: u32,
    carpet_cell: u32,
    /// Whole to this distance from the camera (metres), gone at the next,
    /// and flat from the third (0: never).
    near_m: f32,
    far_m: f32,
    flat_m: f32,
    /// Its cards' width against a quad.
    width: f32,
    /// The cell of its top card (`KIND_TOP`).
    top_cell: u32,
    /// The share of the floor's colour it takes at its base.
    floor: f32,
    /// How it is shaded (`KIND_SHADED`).
    shading: crate::flora::Shading,
    /// How its fronds move (`KIND_FRONDS`).
    sway: crate::flora::Sway,
}

/// KOTOR's grass is whole to 15 m and gone at 30 m (`grass::NEAR_M`,
/// `FAR_M`).
impl Default for KindGpu {
    fn default() -> KindGpu {
        KindGpu {
            low: Vec3::ONE,
            high: Vec3::ONE,
            height: 1.0,
            map: Vec3::ONE,
            tier: 0.0,
            cell: 0,
            flags: 0,
            carpet_cell: 0,
            near_m: 15.0,
            far_m: 30.0,
            flat_m: 0.0,
            width: 1.0,
            top_cell: 0,
            floor: 0.0,
            shading: crate::flora::Shading::default(),
            sway: crate::flora::Sway::default(),
        }
    }
}

/// What a quarter of a grass picture holds: the plant's height as a share
/// of the quarter, and its mean colour low and high on the plant (stored
/// values), and overall.
#[derive(Clone, Copy, Debug)]
struct Quarter {
    fill: f32,
    low: Vec3,
    high: Vec3,
    mean: Vec3,
}

/// The quarters of an RGBA8 picture whose row 0 is the plants' bottom (the
/// grass texture's stored order), in the executable's order: lower left,
/// lower right, upper left, upper right.
fn quarters(rgba: &[u8], width: usize, height: usize) -> [Quarter; 4] {
    std::array::from_fn(|q| {
        let (qw, qh) = (width / 2, height / 2);
        let (u0, v0) = ((q % 2) * qw, (q / 2) * qh);
        let solid = |x: usize, y: usize| {
            let i = ((v0 + y) * width + u0 + x) * 4;
            (rgba[i + 3] > 102).then(|| {
                Vec3::new(
                    f32::from(rgba[i]),
                    f32::from(rgba[i + 1]),
                    f32::from(rgba[i + 2]),
                ) / 255.0
            })
        };
        let mut top = 0;
        for y in 0..qh {
            if (0..qw).any(|x| solid(x, y).is_some()) {
                top = y + 1;
            }
        }
        let fill = (top as f32 / qh.max(1) as f32).max(0.1);
        let mean_of = |from: f32, to: f32| {
            let (mut sum, mut count) = (Vec3::ZERO, 0.0);
            for y in (from * top as f32) as usize..((to * top as f32) as usize).min(qh) {
                for x in 0..qw {
                    if let Some(c) = solid(x, y) {
                        sum += c;
                        count += 1.0;
                    }
                }
            }
            (count > 0.0).then(|| sum / count)
        };
        let mean = mean_of(0.0, 1.0).unwrap_or(Vec3::splat(0.35));
        Quarter {
            fill,
            low: mean_of(0.0, 0.35).unwrap_or(mean),
            high: mean_of(0.6, 1.0).unwrap_or(mean),
            mean,
        }
    })
}

/// A texture's first level as RGBA8, rows in stored order.
fn rgba_of(texture: &TextureIr) -> Option<Vec<u8>> {
    let texture = if texture.encoding == Encoding::Rgba8 {
        texture.clone()
    } else {
        texture.decoded()
    };
    texture.mips.first().cloned()
}

/// A PNG as an RGBA8 texture whose row 0 is the picture's bottom row, so
/// that v rises up the picture as it rises up a KOTOR grass quad.
fn picture(path: &std::path::Path) -> Option<TextureIr> {
    let image = image::open(path)
        .inspect_err(|why| warn!("grass art {}: {why}", path.display()))
        .ok()?
        .into_rgba8();
    let (width, height) = image.dimensions();
    let rows = image.into_raw();
    let stride = width as usize * 4;
    let mut flipped = Vec::with_capacity(rows.len());
    for row in rows.chunks_exact(stride).rev() {
        flipped.extend_from_slice(row);
    }
    Some(TextureIr {
        width,
        height,
        encoding: Encoding::Rgba8,
        mips: asset_odyssey::texture::made_mips(flipped, width as usize, height as usize),
        cube: false,
        frames: 1,
        facts: asset_odyssey::texture::TextureFacts {
            alpha: true,
            ..Default::default()
        },
        faces: Vec::new(),
        frame_mips: Vec::new(),
    })
}

/// A little generator for the shapes made here, the same every run.
struct Dice(u32);

impl Dice {
    fn unit(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        (self.0 >> 8) as f32 / (1u32 << 24) as f32
    }
    fn between(&mut self, low: f32, high: f32) -> f32 {
        low + (high - low) * self.unit()
    }
}

/// A quad strip from `rows` (left, right) pairs, bottom first, as a
/// triangle list.
fn strip(rows: &[(ShapeVertex, ShapeVertex)], out: &mut Vec<ShapeVertex>) {
    for pair in rows.windows(2) {
        let ((a, b), (c, d)) = (pair[0], pair[1]);
        out.extend([a, b, c, b, d, c]);
    }
}

/// Half the width, in quads, of the card that lies on the ground under a
/// base layer tuft.
const CARPET_HALF: f32 = 0.3;

/// A square card lying on the ground under the tuft, turned by `angle`,
/// showing the carpet from above.
fn carpet_card(angle: f32, out: &mut Vec<ShapeVertex>) {
    let (along, side) = (
        Vec2::from_angle(angle),
        Vec2::from_angle(angle + std::f32::consts::FRAC_PI_2),
    );
    let at = |u: f32, v: f32| ShapeVertex {
        place: ((along * (u * 2.0 - 1.0) + side * (v * 2.0 - 1.0)) * CARPET_HALF).extend(0.0),
        sway: 0.0,
        uv: Vec2::new(u, v),
        shade: 1.0,
        ground: true,
        top: false,
        normal: None,
        frond: Vec4::ZERO,
        root: Vec3::ZERO,
        stalk: None,
        far: Vec3::ZERO,
    };
    out.extend([
        at(0.0, 0.0),
        at(1.0, 0.0),
        at(0.0, 1.0),
        at(1.0, 0.0),
        at(1.0, 1.0),
        at(0.0, 1.0),
    ]);
}

/// A card `width` quads wide, standing at `angle` through the tuft's
/// point, in `rows` rows, its middle bowed out along its face by `bow`
/// quads at the top, and leaning along its face by `lean`.
fn card(angle: f32, width: f32, rows: usize, bow: f32, lean: f32, out: &mut Vec<ShapeVertex>) {
    let along = Vec3::new(angle.cos(), angle.sin(), 0.0);
    let face = Vec3::new(-angle.sin(), angle.cos(), 0.0);
    let pairs: Vec<_> = (0..=rows)
        .map(|row| {
            let t = row as f32 / rows as f32;
            let out_by = face * (bow * t * t + lean * t);
            let at = |side: f32, u: f32| ShapeVertex {
                place: along * side * width / 2.0 + out_by + Vec3::Z * t,
                sway: t,
                uv: Vec2::new(u, t),
                shade: 1.0,
                ground: false,
                top: false,
                normal: None,
                frond: Vec4::ZERO,
                root: Vec3::ZERO,
                stalk: None,
                far: Vec3::ZERO,
            };
            (at(-1.0, 0.0), at(1.0, 1.0))
        })
        .collect();
    strip(&pairs, out);
}

/// One blade made here: from `root` (quads), `tall` of the tuft's height,
/// `wide` quads at the root, bending out along `way` by `bend` quads at
/// the tip, in `segments` segments to a point.
#[allow(clippy::too_many_arguments)]
fn blade(
    root: Vec2,
    way: Vec2,
    tall: f32,
    wide: f32,
    bend: f32,
    turn: f32,
    segments: usize,
    shade: f32,
    out: &mut Vec<ShapeVertex>,
) {
    let flat = Vec3::new(turn.cos(), turn.sin(), 0.0);
    let point = |t: f32| {
        Vec3::new(root.x, root.y, 0.0)
            + Vec3::new(way.x, way.y, 0.0) * bend * t.powf(1.7)
            + Vec3::Z * tall * (t - 0.25 * bend * t * t)
    };
    let mut pairs = Vec::new();
    for s in 0..segments {
        let t = s as f32 / segments as f32;
        let half = wide / 2.0 * (1.0 - t).powf(0.6);
        let at = point(t);
        let v = |side: f32| ShapeVertex {
            place: at + flat * side * half,
            sway: at.z,
            uv: Vec2::new((side + 1.0) / 2.0, t),
            shade,
            ground: false,
            top: false,
            normal: None,
            frond: Vec4::ZERO,
            root: Vec3::ZERO,
            stalk: None,
            far: Vec3::ZERO,
        };
        pairs.push((v(-1.0), v(1.0)));
    }
    strip(&pairs, out);
    let (left, right) = *pairs.last().expect("a blade has a segment");
    let tip = point(1.0);
    out.extend([
        left,
        right,
        ShapeVertex {
            place: tip,
            sway: tip.z,
            uv: Vec2::new(0.5, 1.0),
            shade,
            ground: false,
            top: false,
            normal: None,
            frond: Vec4::ZERO,
            root: Vec3::ZERO,
            stalk: None,
            far: Vec3::ZERO,
        },
    ]);
}

/// Every template padded to the longest with triangles of no area, and
/// each template's own length before.
fn padded(mut templates: Vec<Vec<ShapeVertex>>) -> (usize, Vec<Vec<ShapeVertex>>, Vec<usize>) {
    let vertices = templates.iter().map(Vec::len).max().unwrap_or(0);
    let lengths = templates.iter().map(Vec::len).collect();
    for template in &mut templates {
        let last = template.last().copied().unwrap_or(ShapeVertex {
            place: Vec3::ZERO,
            sway: 0.0,
            uv: Vec2::ZERO,
            shade: 1.0,
            ground: false,
            top: false,
            normal: None,
            frond: Vec4::ZERO,
            root: Vec3::ZERO,
            stalk: None,
            far: Vec3::ZERO,
        });
        template.resize(vertices, last);
    }
    (vertices, templates, lengths)
}

/// The clumps of `clumps.obj`: each object (`o`) a template, its triangles
/// in the model's metres, Z up, standing on its lowest point. They are
/// scaled so that the tallest stands 1 high and keeps its width.
fn clumps(path: &std::path::Path) -> Option<Vec<Vec<ShapeVertex>>> {
    let text = std::fs::read_to_string(path)
        .inspect_err(|why| warn!("grass clumps {}: {why}", path.display()))
        .ok()?;
    let (mut points, mut uvs) = (Vec::<Vec3>::new(), Vec::<Vec2>::new());
    let mut objects: Vec<Vec<(usize, usize)>> = Vec::new();
    for line in text.lines() {
        let mut words = line.split_whitespace();
        let numbers = |words: std::str::SplitWhitespace| -> Vec<f32> {
            words.filter_map(|w| w.parse().ok()).collect()
        };
        match words.next() {
            Some("o") => objects.push(Vec::new()),
            Some("v") => {
                let n = numbers(words);
                points.push(Vec3::new(n[0], n[1], n[2]));
            }
            Some("vt") => {
                let n = numbers(words);
                uvs.push(Vec2::new(n[0], n[1]));
            }
            Some("f") => {
                let corners: Vec<(usize, usize)> = words
                    .filter_map(|w| {
                        let mut parts = w.split('/');
                        let p = parts.next()?.parse::<usize>().ok()?;
                        let t = parts.next()?.parse::<usize>().ok()?;
                        Some((p - 1, t - 1))
                    })
                    .collect();
                if objects.is_empty() {
                    objects.push(Vec::new());
                }
                let object = objects.last_mut().expect("pushed above");
                for k in 1..corners.len().saturating_sub(1) {
                    object.extend([corners[0], corners[k], corners[k + 1]]);
                }
            }
            _ => {}
        }
    }
    let tallest = objects
        .iter()
        .map(|object| {
            let zs = object.iter().map(|&(p, _)| points[p].z);
            zs.clone().fold(f32::MIN, f32::max) - zs.fold(f32::MAX, f32::min)
        })
        .fold(0.0f32, f32::max)
        .max(1e-3);
    let templates: Vec<Vec<ShapeVertex>> = objects
        .iter()
        .filter(|object| !object.is_empty())
        .map(|object| {
            let low = object
                .iter()
                .map(|&(p, _)| points[p].z)
                .fold(f32::MAX, f32::min);
            let centre = object
                .iter()
                .map(|&(p, _)| points[p].truncate())
                .sum::<Vec2>()
                / object.len() as f32;
            object
                .iter()
                .map(|&(p, t)| {
                    let at = points[p];
                    let up = (at.z - low) / tallest;
                    ShapeVertex {
                        // Across in heights: a tuft about 0.9 quads tall.
                        place: ((at.truncate() - centre) / tallest * 0.9).extend(up),
                        sway: up,
                        uv: uvs.get(t).copied().unwrap_or(Vec2::ZERO),
                        shade: 1.0,
                        ground: false,
                        top: false,
                        normal: None,
                        frond: Vec4::ZERO,
                        root: Vec3::ZERO,
                        stalk: None,
                        far: Vec3::ZERO,
                    }
                })
                .collect()
        })
        .collect();
    (!templates.is_empty()).then_some(templates)
}

/// Three curved cards through the tuft's point, cut from a sheet whose
/// cells are as wide as they are tall (`flora`) or from a grass picture,
/// with a card lying on the ground under the tuft when `carpet`; in six
/// variations.
fn curved_cards(dice: &mut Dice, square: bool, carpet: bool) -> Vec<Vec<ShapeVertex>> {
    (0..6)
        .map(|_| {
            let mut out = Vec::new();
            let start = dice.between(0.0, std::f32::consts::PI);
            for k in 0..3 {
                let angle =
                    start + k as f32 * std::f32::consts::FRAC_PI_3 + dice.between(-0.2, 0.2);
                let bow = dice.between(0.08, 0.22) * if k % 2 == 0 { 1.0 } else { -1.0 };
                let wide = if square {
                    dice.between(0.9, 1.0)
                } else {
                    dice.between(0.75, 0.95)
                };
                card(angle, wide, 3, bow, dice.between(-0.05, 0.05), &mut out);
            }
            if carpet {
                carpet_card(dice.between(0.0, std::f32::consts::TAU), &mut out);
            }
            out
        })
        .collect()
}

/// The height (as a share of the plant's) at which its top card lies.
const TOP_AT: f32 = 0.75;

/// The card that lies across the plant at `TOP_AT` of its height, turned by
/// `angle`, showing it from above.
fn top_card(angle: f32, out: &mut Vec<ShapeVertex>) {
    let (along, side) = (
        Vec2::from_angle(angle),
        Vec2::from_angle(angle + std::f32::consts::FRAC_PI_2),
    );
    let at = |u: f32, v: f32| ShapeVertex {
        place: ((along * (u - 0.5) + side * (v - 0.5)) * 0.95).extend(TOP_AT),
        sway: TOP_AT,
        uv: Vec2::new(u, v),
        shade: 1.0,
        ground: false,
        top: true,
        normal: None,
        frond: Vec4::ZERO,
        root: Vec3::ZERO,
        stalk: None,
        far: Vec3::ZERO,
    };
    out.extend([
        at(0.0, 0.0),
        at(1.0, 0.0),
        at(0.0, 1.0),
        at(1.0, 0.0),
        at(1.0, 1.0),
        at(0.0, 1.0),
    ]);
}

/// The objects of the mesh file `path`: each one's triangles, and each corner's
/// point in the file. Across and up are shares of `height`. Those of a piece that
/// does not `lie` have their fronds (`find_fronds`).
fn mesh_objects(path: &std::path::Path, height: f32, lie: bool) -> Option<MeshObjects> {
    let clock = std::time::Instant::now();
    let text = std::fs::read_to_string(path)
        .inspect_err(|why| warn!("flora mesh {}: {why}", path.display()))
        .ok()?;
    let read = clock.elapsed();
    let (mut points, mut uvs, mut normals) =
        (Vec::<Vec3>::new(), Vec::<Vec2>::new(), Vec::<Vec3>::new());
    // Each object's triangles, and each corner's point in the file.
    let mut objects: Vec<(Vec<ShapeVertex>, Vec<usize>)> = Vec::new();
    let height = height.max(0.01);
    for line in text.lines() {
        let mut words = line.split_whitespace();
        let mut numbers = |n: usize| -> Vec<f32> {
            (0..n)
                .map(|_| words.next().and_then(|w| w.parse().ok()).unwrap_or(0.0))
                .collect()
        };
        match line.split_whitespace().next() {
            Some("o") => objects.push((Vec::new(), Vec::new())),
            Some("v") => {
                let n = numbers(4);
                points.push(Vec3::new(n[1], n[2], n[3]));
            }
            Some("vt") => {
                let n = numbers(3);
                uvs.push(Vec2::new(n[1], n[2]));
            }
            Some("vn") => {
                let n = numbers(4);
                normals.push(Vec3::new(n[1], n[2], n[3]).normalize_or(Vec3::Z));
            }
            Some("f") => {
                let corners: Vec<(ShapeVertex, usize)> = line
                    .split_whitespace()
                    .skip(1)
                    .filter_map(|w| {
                        let mut parts = w.split('/');
                        let index = |part: Option<&str>| {
                            part.and_then(|p| p.parse::<usize>().ok())
                                .filter(|i| *i > 0)
                                .map(|i| i - 1)
                        };
                        let point = index(parts.next())?;
                        let p = points.get(point)?;
                        let t = index(parts.next()).and_then(|i| uvs.get(i)).copied();
                        let n = index(parts.next()).and_then(|i| normals.get(i)).copied();
                        let up = (p.z / height).max(0.0);
                        Some((
                            ShapeVertex {
                                place: *p / height,
                                sway: if lie { 0.0 } else { up },
                                uv: t.unwrap_or(Vec2::ZERO),
                                shade: 1.0,
                                ground: false,
                                top: false,
                                normal: Some(n.unwrap_or(Vec3::Z)),
                                frond: Vec4::ZERO,
                                root: Vec3::ZERO,
                                stalk: None,
                                far: Vec3::ZERO,
                            },
                            point,
                        ))
                    })
                    .collect();
                if objects.is_empty() {
                    objects.push((Vec::new(), Vec::new()));
                }
                let (object, ids) = objects.last_mut().expect("pushed above");
                for k in 1..corners.len().saturating_sub(1) {
                    for (v, id) in [corners[0], corners[k], corners[k + 1]] {
                        object.push(v);
                        ids.push(id);
                    }
                }
            }
            _ => {}
        }
    }
    objects.retain(|(o, _)| !o.is_empty());
    if !lie {
        for (object, ids) in &mut objects {
            find_fronds(object, ids);
        }
    }
    info!(
        "flora timing: mesh {}: read {} ms, parse {} ms",
        path.display(),
        read.as_millis(),
        (clock.elapsed() - read).as_millis()
    );
    (!objects.is_empty()).then_some(objects)
}

/// The meshes read and simplified so far. Kinds share a mesh, each in its own
/// size.
#[derive(Default)]
struct MeshFiles {
    read: Mutex<HashMap<MeshKey, MeshFile>>,
    simplified: crate::leaf_sheets::Meshes,
}

type MeshObjects = Vec<(Vec<ShapeVertex>, Vec<usize>)>;

/// A file's path, the bits of the height its places are shares of, and whether it
/// lies on the ground.
type MeshKey = (PathBuf, u32, bool);

/// What a file holds once it is read, and nothing when it does not read.
type MeshFile = Arc<OnceLock<Option<MeshObjects>>>;

/// The variants of a real mesh: each object (`o`) of an OBJ file, Z up, in
/// metres, standing on its origin, as triangles with their own normals.
/// Across and up are shares of `height` (the tallest variant's), and the plants
/// stand `scale` times as large. A piece
/// that does not `lie` moves with the wind by its height. The second list
/// holds each variant's simple form (`simple`), which is empty for a variant
/// that keeps its full form, or nothing when all of them do.
fn mesh_variants(
    files: &MeshFiles,
    path: &std::path::Path,
    height: f32,
    scale: f32,
    lie: bool,
) -> Option<(Vec<Vec<ShapeVertex>>, Vec<SimpleForm>)> {
    let file = {
        let mut read = files.read.lock().unwrap_or_else(PoisonError::into_inner);
        let key = (path.to_path_buf(), height.to_bits(), lie);
        read.entry(key).or_default().clone()
    };
    let objects = file
        .get_or_init(|| mesh_objects(path, height, lie))
        .as_ref()?;
    let height = height.max(0.01);
    let mut forms = Vec::new();
    let objects: Vec<Vec<ShapeVertex>> = objects
        .iter()
        .map(|(object, ids)| {
            let mut object = object.clone();
            if !lie {
                forms.push(
                    simple::simplify(&mut object, ids)
                        .or_else(|| {
                            simple::simplify_leaves(&mut object, height * scale, &files.simplified)
                        })
                        .unwrap_or(SimpleForm::NONE),
                );
            }
            object
        })
        .collect();
    if forms.iter().all(|form| form.strips.is_empty()) {
        forms.clear();
    }
    info!(
        "flora forms: {} at scale {scale}: triangles {:?}, steps of the simple strips {:?}, blade {:?} m",
        path.display(),
        objects.iter().map(|o| o.len() / 3).collect::<Vec<_>>(),
        forms.iter().map(SimpleForm::steps).collect::<Vec<_>>(),
        forms
            .iter()
            .map(|form| form.blade * height * scale)
            .collect::<Vec<_>>()
    );
    Some((objects, forms))
}

/// A piece that lies on the ground changes to its far card over this many
/// metres past its layer's `flat_from_m`, both drawn and a dither sharing
/// their pixels (`grass.wesl`'s `LIE_FLAT_BAND_M`).
pub const LIE_FLAT_BAND_M: f32 = 1.0;

/// The side of a piece's top view in its far card's picture, in texels.
const TOP_VIEW_TEXELS: usize = 128;
/// Each texel of a top view is the mean of this many samples a side.
const TOP_VIEW_SAMPLES: usize = 3;
/// Rows between a piece's picture and its top views, which repeat the
/// picture's top row, so the picture's smaller mips do not read the top
/// views.
const TOP_VIEW_GUTTER: usize = 32;

/// The far cards of the pieces `templates` that lie on the ground, and the
/// picture `art` with their top views added. Each piece is drawn from
/// above into a square of `TOP_VIEW_TEXELS`, which takes its colour and its
/// cut-out from `art` where its uppermost triangle covers it. The squares
/// lie above `art`'s own texels in a new picture as wide as `art`, and each
/// piece's own uv moves to where `art`'s texels now lie. Each piece then
/// starts with `KEPT_CORNERS` corners: two triangles over its box seen
/// from above, at its highest point, showing its square. The new picture
/// clamps its uv at its edges, so a uv just below `art` reads its bottom
/// row; `TOP_VIEW_GUTTER` rows above `art` repeat its top row. `None` for
/// a picture narrower than a square, or one that cannot be read.
fn top_views(
    templates: &[Vec<ShapeVertex>],
    art: &TextureIr,
) -> Option<(Vec<Vec<ShapeVertex>>, TextureIr)> {
    let rgba = rgba_of(art)?;
    let (w, h) = (art.width as usize, art.height as usize);
    if w < TOP_VIEW_TEXELS || h == 0 || rgba.len() < w * h * 4 {
        return None;
    }
    let per_row = w / TOP_VIEW_TEXELS;
    let rows = templates.len().div_ceil(per_row).max(1);
    let first = h + TOP_VIEW_GUTTER;
    let total = first + rows * TOP_VIEW_TEXELS;
    let mut out = rgba[..w * h * 4].to_vec();
    let top_row = rgba[(h - 1) * w * 4..h * w * 4].to_vec();
    for _ in 0..TOP_VIEW_GUTTER {
        out.extend_from_slice(&top_row);
    }
    out.resize(w * total * 4, 0);
    // The picture at `uv`, the nearest texel, rows in stored order (v up).
    let at = |uv: Vec2| -> [f32; 4] {
        let x = ((uv.x.rem_euclid(1.0)) * w as f32).clamp(0.0, w as f32 - 1.0) as usize;
        let y = (uv.y.clamp(0.0, 1.0) * h as f32).clamp(0.0, h as f32 - 1.0) as usize;
        let i = (y * w + x) * 4;
        [
            f32::from(rgba[i]),
            f32::from(rgba[i + 1]),
            f32::from(rgba[i + 2]),
            f32::from(rgba[i + 3]),
        ]
    };
    let squeeze = h as f32 / total as f32;
    let mut cards = Vec::with_capacity(templates.len());
    for (n, template) in templates.iter().enumerate() {
        let (mut low, mut high) = (Vec2::splat(f32::MAX), Vec2::splat(f32::MIN));
        let mut top = 0.0f32;
        for v in template {
            low = low.min(v.place.truncate());
            high = high.max(v.place.truncate());
            top = top.max(v.place.z);
        }
        let size = (high - low).max(Vec2::splat(1e-4));
        // The square's first texel in the new picture.
        let (cx, cy) = (
            (n % per_row) * TOP_VIEW_TEXELS,
            first + (n / per_row) * TOP_VIEW_TEXELS,
        );
        let side = TOP_VIEW_TEXELS as f32;
        // Each texel's colour sums and the height of what covers each sample.
        let samples = TOP_VIEW_TEXELS * TOP_VIEW_SAMPLES;
        let mut seen = vec![f32::MIN; samples * samples];
        let mut colour = vec![[0.0f32; 4]; samples * samples];
        for t in template.as_chunks::<3>().0 {
            let p: Vec<Vec2> = t
                .iter()
                .map(|v| (v.place.truncate() - low) / size * samples as f32)
                .collect();
            let (pl, ph) = (p[0].min(p[1]).min(p[2]), p[0].max(p[1]).max(p[2]));
            let area = (p[1] - p[0]).perp_dot(p[2] - p[0]);
            if area.abs() < 1e-9 {
                continue;
            }
            let x0 = pl.x.floor().max(0.0) as usize;
            let y0 = pl.y.floor().max(0.0) as usize;
            let x1 = (ph.x.ceil() as usize).min(samples);
            let y1 = (ph.y.ceil() as usize).min(samples);
            for y in y0..y1 {
                for x in x0..x1 {
                    let q = Vec2::new(x as f32 + 0.5, y as f32 + 0.5);
                    let a = (p[2] - p[1]).perp_dot(q - p[1]) / area;
                    let b = (p[0] - p[2]).perp_dot(q - p[2]) / area;
                    let c = 1.0 - a - b;
                    if a < 0.0 || b < 0.0 || c < 0.0 {
                        continue;
                    }
                    let z = a * t[0].place.z + b * t[1].place.z + c * t[2].place.z;
                    let i = y * samples + x;
                    if z <= seen[i] {
                        continue;
                    }
                    let texel = at(a * t[0].uv + b * t[1].uv + c * t[2].uv);
                    if texel[3] < 128.0 {
                        continue;
                    }
                    seen[i] = z;
                    colour[i] = texel;
                }
            }
        }
        // Each texel the mean of its samples; the cut-out's colour under a
        // clear texel is the piece's mean, so its mips keep no dark rim.
        let mut mean = [0.0f32; 3];
        let mut count = 0.0;
        for c in &colour {
            if c[3] > 0.0 {
                for k in 0..3 {
                    mean[k] += c[k];
                }
                count += 1.0;
            }
        }
        let mean = mean.map(|m| m / f32::max(count, 1.0));
        for ty in 0..TOP_VIEW_TEXELS {
            for tx in 0..TOP_VIEW_TEXELS {
                let (mut sum, mut cover) = ([0.0f32; 3], 0.0f32);
                for sy in 0..TOP_VIEW_SAMPLES {
                    for sx in 0..TOP_VIEW_SAMPLES {
                        let i = (ty * TOP_VIEW_SAMPLES + sy) * samples + tx * TOP_VIEW_SAMPLES + sx;
                        if colour[i][3] > 0.0 {
                            for k in 0..3 {
                                sum[k] += colour[i][k];
                            }
                            cover += 1.0;
                        }
                    }
                }
                let n_samples = (TOP_VIEW_SAMPLES * TOP_VIEW_SAMPLES) as f32;
                let rgb = if cover > 0.0 {
                    sum.map(|c| c / cover)
                } else {
                    mean
                };
                let o = ((cy + ty) * w + cx + tx) * 4;
                out[o] = rgb[0] as u8;
                out[o + 1] = rgb[1] as u8;
                out[o + 2] = rgb[2] as u8;
                out[o + 3] = (255.0 * cover / n_samples) as u8;
            }
        }
        // The far card: the box at its highest point, its uv the square's
        // texel middles at its corners.
        let uv_of = |f: Vec2| {
            Vec2::new(
                (cx as f32 + 0.5 + f.x * (side - 1.0)) / w as f32,
                (cy as f32 + 0.5 + f.y * (side - 1.0)) / total as f32,
            )
        };
        let corner = |f: Vec2| ShapeVertex {
            place: (low + f * size).extend(top),
            sway: 0.0,
            uv: uv_of(f),
            shade: 1.0,
            ground: false,
            top: false,
            normal: Some(Vec3::Z),
            frond: Vec4::ZERO,
            root: Vec3::ZERO,
            stalk: None,
            far: Vec3::ZERO,
        };
        let (a, b, c, d) = (
            corner(Vec2::new(0.0, 0.0)),
            corner(Vec2::new(1.0, 0.0)),
            corner(Vec2::new(1.0, 1.0)),
            corner(Vec2::new(0.0, 1.0)),
        );
        let mut card = vec![a, b, c, a, c, d];
        card.extend(template.iter().map(|v| {
            let mut v = *v;
            v.uv.y *= squeeze;
            v
        }));
        cards.push(card);
    }
    let mut picture = TextureIr {
        width: w as u32,
        height: total as u32,
        encoding: Encoding::Rgba8,
        mips: asset_odyssey::texture::made_mips(out, w, total),
        ..art.clone()
    };
    picture.facts.clamp = true;
    Some((cards, picture))
}

/// A part of a plant whose lowest point stands higher than this share of
/// the plant's height floats: it joins the part nearest to it, and turns
/// with it as one stiff blade.
const FROND_ROOTED: f32 = 0.12;
/// A floating part is matched to its neighbour by at most this many of its
/// points.
const FROND_PROBES: usize = 96;
/// A stiff blade (a floating part) flutters this share of what a leaflet
/// does.
const FROND_BLADE_FLUTTER: f32 = 0.3;
/// A frond's middle line is found in this many steps from root to tip.
const FROND_STEPS: usize = 8;

/// The fronds and leaves of one variant of a real mesh, a list of
/// triangles whose corners are the file's points `ids`: each vertex's
/// `ShapeVertex::frond`. A frond is a connected part of the mesh: corners
/// of one triangle and corners of one point of the file belong together.
/// Fronds that only touch, as at a fern's root, stay apart. A part that floats (its lowest point above
/// `FROND_ROOTED`), such as a leaf blade apart from its stem, joins the part
/// nearest to it. A frond's root is its lowest point. How far along it a
/// vertex is is its distance from the root against the frond's farthest
/// point, and it takes that share of the frond's turn. A floating part is
/// a stiff blade: it follows the corner it hangs from (its stalk) and rocks
/// about it as one piece. A vertex flutters the further it is from the frond's middle
/// line, which follows the frond's points in `FROND_STEPS` steps from root
/// to tip, and not near the root.
#[doc(hidden)]
pub fn find_fronds(template: &mut [ShapeVertex], ids: &[usize]) {
    let n = template.len().min(ids.len());
    if n < 3 {
        return;
    }
    fn root_of(parent: &mut [usize], mut a: usize) -> usize {
        while parent[a] != a {
            parent[a] = parent[parent[a]];
            a = parent[a];
        }
        a
    }
    fn join(parent: &mut [usize], a: usize, b: usize) {
        let (ra, rb) = (root_of(parent, a), root_of(parent, b));
        if ra != rb {
            parent[ra] = rb;
        }
    }
    let mut parent: Vec<usize> = (0..n).collect();
    for t in 0..n / 3 {
        join(&mut parent, 3 * t, 3 * t + 1);
        join(&mut parent, 3 * t, 3 * t + 2);
    }
    let mut first_of_point = std::collections::HashMap::new();
    for (c, id) in ids.iter().enumerate().take(n) {
        let first = *first_of_point.entry(*id).or_insert(c);
        join(&mut parent, c, first);
    }
    let tallest = template[..n]
        .iter()
        .map(|v| v.place.z)
        .fold(0.0f32, f32::max)
        .max(1e-4);
    // Each part's corners; then the floating parts join their neighbours.
    let parts = |parent: &mut Vec<usize>| {
        let mut parts: std::collections::HashMap<usize, Vec<usize>> = Default::default();
        for c in 0..n {
            parts.entry(root_of(parent, c)).or_default().push(c);
        }
        let mut parts: Vec<Vec<usize>> = parts.into_values().collect();
        parts.sort_by_key(|corners| corners[0]);
        parts
    };
    let lowest = |corners: &[usize]| {
        corners
            .iter()
            .map(|&c| template[c].place.z)
            .fold(f32::MAX, f32::min)
    };
    // Each floating part, and the corner of another part it hangs from.
    let mut hung: Vec<(Vec<usize>, usize)> = Vec::new();
    for part in parts(&mut parent) {
        if lowest(&part) <= FROND_ROOTED * tallest {
            continue;
        }
        let me = root_of(&mut parent, part[0]);
        let stride = part.len().div_ceil(FROND_PROBES).max(1);
        let mut best = (f32::MAX, None);
        for &probe in part.iter().step_by(stride) {
            let p = template[probe].place;
            for (c, v) in template[..n].iter().enumerate() {
                let d = v.place.distance_squared(p);
                if d < best.0 && root_of(&mut parent, c) != me {
                    best = (d, Some(c));
                }
            }
        }
        if let (_, Some(c)) = best {
            join(&mut parent, part[0], c);
            hung.push((part, c));
        }
    }
    for (number, frond) in parts(&mut parent).into_iter().enumerate() {
        let root = frond
            .iter()
            .map(|&c| template[c].place)
            .min_by(|a, b| a.z.total_cmp(&b.z))
            .unwrap_or(Vec3::ZERO);
        let length = frond
            .iter()
            .map(|&c| template[c].place.distance(root))
            .fold(0.0f32, f32::max)
            .max(1e-4);
        let along = |c: usize| (template[c].place.distance(root) / length).clamp(0.0, 1.0);
        // The middle line: the mean point of each step along the frond.
        let mut sums = [(Vec3::ZERO, 0.0f32); FROND_STEPS];
        for &c in &frond {
            let step = ((along(c) * FROND_STEPS as f32) as usize).min(FROND_STEPS - 1);
            sums[step].0 += template[c].place;
            sums[step].1 += 1.0;
        }
        let mut middle = [root; FROND_STEPS];
        let mut last = root;
        for (step, (sum, count)) in sums.iter().enumerate() {
            if *count > 0.0 {
                last = *sum / *count;
            }
            middle[step] = last;
        }
        let middle_at = |a: f32| {
            let x = (a * FROND_STEPS as f32 - 0.5).clamp(0.0, (FROND_STEPS - 1) as f32);
            let k = (x as usize).min(FROND_STEPS - 2);
            middle[k].lerp(middle[k + 1], x - k as f32)
        };
        let off = |c: usize| template[c].place.distance(middle_at(along(c)));
        let widest = frond
            .iter()
            .map(|&c| off(c))
            .fold(0.0f32, f32::max)
            .max(1e-4);
        let seed = {
            let mut h = (number as u32).wrapping_mul(0x9e37_79b9) ^ 0x85eb_ca6b;
            h ^= h >> 15;
            h = h.wrapping_mul(0x2c1b_3c6d);
            h ^= h >> 12;
            (h >> 8) as f32 / 16_777_216.0
        };
        let measured: Vec<(usize, Vec4)> = frond
            .iter()
            .map(|&c| {
                let a = along(c);
                let flutter = off(c) / widest * smooth(0.1, 0.6, a);
                (c, Vec4::new(seed, a, flutter, a))
            })
            .collect();
        for (c, measure) in measured {
            template[c].frond = measure;
            template[c].root = root;
        }
    }
    // A floating part is a stiff blade: it follows the point of its stem
    // it hangs from and rocks about it as one piece, and flutters less. A
    // part may hang from another floating part: it then hangs from that
    // part's own stalk, passed on until none changes.
    for (part, from) in &hung {
        let stalk = (template[*from].place, template[*from].frond.y);
        for &c in part {
            template[c].frond.z *= FROND_BLADE_FLUTTER;
            template[c].frond.y = 1.0;
            template[c].stalk = Some(stalk);
        }
    }
    for _ in 0..hung.len() {
        let mut changed = false;
        for (part, from) in &hung {
            let Some(stalk) = template[*from].stalk else {
                continue;
            };
            for &c in part {
                if template[c].stalk != Some(stalk) {
                    template[c].stalk = Some(stalk);
                    changed = true;
                }
            }
        }
        if !changed {
            break;
        }
    }
}

/// 0 below `low`, 1 above `high`, and a smooth step between.
fn smooth(low: f32, high: f32, x: f32) -> f32 {
    let t = ((x - low) / (high - low)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Blades made here for a plant of the flora (`flora::KindShape::Blades`):
/// `count` blades about the plant's point, up to its height, each `width`
/// of its height wide at the root; in eight variations. Across is in
/// shares of the plant's height.
fn flora_blades(dice: &mut Dice, count: u32, width: f32) -> Vec<Vec<ShapeVertex>> {
    (0..8)
        .map(|_| {
            let mut out = Vec::new();
            for _ in 0..count {
                let r = 0.22 * dice.unit().sqrt();
                let a = dice.between(0.0, std::f32::consts::TAU);
                let root = Vec2::new(a.cos(), a.sin()) * r;
                let lean = dice.between(-0.7, 0.7);
                let way = Vec2::new((a + lean).cos(), (a + lean).sin());
                blade(
                    root,
                    way,
                    dice.between(0.55, 1.0),
                    width * dice.between(0.7, 1.3),
                    dice.between(0.08, 0.4),
                    dice.between(0.0, std::f32::consts::TAU),
                    5,
                    dice.between(0.8, 1.15),
                    &mut out,
                );
            }
            out
        })
        .collect()
}

/// The mean colour of the solid texels of the lowest and highest thirds of
/// `cell` (counted from the bottom left) of a sheet `columns` cells across.
fn cell_colours(art: &TextureIr, columns: u32, cell: u32) -> Option<(Vec3, Vec3)> {
    let rgba = rgba_of(art)?;
    let (w, h) = (art.width as usize, art.height as usize);
    let columns = columns.max(1) as usize;
    let (cw, ch) = (w / columns, h / columns);
    let (cx, cy) = (
        (cell as usize % columns) * cw,
        (cell as usize / columns) * ch,
    );
    let mean = |from: usize, to: usize| {
        let (mut sum, mut count) = (Vec3::ZERO, 0.0);
        for y in cy + from..cy + to {
            for x in cx..cx + cw {
                let p = rgba.get((y * w + x) * 4..(y * w + x) * 4 + 4)?;
                if p[3] > 102 {
                    sum += Vec3::new(f32::from(p[0]), f32::from(p[1]), f32::from(p[2])) / 255.0;
                    count += 1.0;
                }
            }
        }
        Some(if count > 0.0 {
            sum / count
        } else {
            Vec3::splat(0.5)
        })
    };
    Some((mean(0, ch / 3)?, mean(ch * 2 / 3, ch)?))
}

/// What the shading (`flora::Shading`) needs to know of one vertex of a
/// plant, measured on its whole shape.
#[derive(Clone, Copy, Debug, PartialEq)]
#[doc(hidden)]
pub struct PlantMeasure {
    /// The way out from the plant's middle, in the template's space: the
    /// normal of the rounded mass the plant shades as.
    pub out: Vec3,
    /// Its height as a share of the plant's tallest point.
    pub up: f32,
    /// Its reach from the plant's upright axis, as a share of the plant's
    /// widest reach.
    pub reach: f32,
    /// How far along the plant it is, from 0 (the root) to 1 (the tips).
    pub tip: f32,
}

/// The middle of the rounded mass a plant shades as, as a share of its
/// height: lower than half, so that most of a low, spreading plant faces
/// up and only its lowest leaves face down.
const MIDDLE_UP: f32 = 0.35;

/// The measures of each vertex of `template`: its height against the
/// plant's tallest point, its reach against the plant's widest, how far
/// along the plant it is, and its way out from the plant's middle. The plant's root is the template's origin.
/// The cards that lie on the ground or across the plant, and a template
/// with no height, take neutral measures.
#[doc(hidden)]
pub fn plant_measures(template: &[ShapeVertex]) -> Vec<PlantMeasure> {
    let neutral = PlantMeasure {
        out: Vec3::Z,
        up: 1.0,
        reach: 1.0,
        tip: 0.5,
    };
    let standing = |v: &&ShapeVertex| !v.ground && !v.top;
    let tall = template
        .iter()
        .filter(standing)
        .map(|v| v.place.z)
        .fold(0.0f32, f32::max);
    let wide = template
        .iter()
        .filter(standing)
        .map(|v| v.place.truncate().length())
        .fold(0.0f32, f32::max);
    if tall < 1e-4 || wide < 1e-4 {
        return vec![neutral; template.len()];
    }
    let reach = |v: &ShapeVertex| {
        let up = (v.place.z / tall).clamp(0.0, 1.0);
        let out = (v.place.truncate().length() / wide).clamp(0.0, 1.0);
        (up, out)
    };
    let farthest = template
        .iter()
        .filter(standing)
        .map(|v| {
            let (up, out) = reach(v);
            up.hypot(out)
        })
        .fold(0.0f32, f32::max)
        .max(1e-4);
    template
        .iter()
        .map(|v| {
            if v.ground || v.top {
                return neutral;
            }
            let (up, out) = reach(v);
            let across = v.place.truncate() / wide;
            let way = Vec3::new(across.x, across.y, (up - MIDDLE_UP) / (1.0 - MIDDLE_UP));
            PlantMeasure {
                out: way.try_normalize().unwrap_or(Vec3::Z),
                up,
                reach: out,
                tip: up.hypot(out) / farthest,
            }
        })
        .collect()
}

/// The relief is made from a picture no wider than this many texels: a
/// larger picture's smaller mip level is used.
const RELIEF_MOST: u32 = 2048;

/// The relief of the leaves of `art`: for each texel, a height that rises
/// from 0 at the leaf's outline (the alpha test's edge) to 1 in its middle,
/// in a rounded profile, and that height's slope across and up the
/// picture. R holds the height, G and B the slopes (0.5 flat), each slope
/// 1 where the height rises by its whole range over `RELIEF_WIDTH` of a
/// typical leaf's half width. A leaf's half width is taken as the 80th
/// percentile of the distance of its texels to the outline. Texels outside
/// the leaves are flat. `None` when the picture has no cut-out leaves.
#[doc(hidden)]
pub fn relief(art: &TextureIr) -> Option<TextureIr> {
    let rgba = rgba_of(art)?;
    let (mut w, mut h) = (art.width as usize, art.height as usize);
    // The level no wider than `RELIEF_MOST`, by halving the full picture.
    let mut alpha: Vec<bool> = rgba
        .as_chunks::<4>()
        .0
        .iter()
        .map(|p| f32::from(p[3]) / 255.0 > RELIEF_CUT)
        .collect();
    while w > RELIEF_MOST as usize || h > RELIEF_MOST as usize {
        let (hw, hh) = (w / 2, h / 2);
        let mut half = vec![false; hw * hh];
        for y in 0..hh {
            for x in 0..hw {
                let n = [(0, 0), (1, 0), (0, 1), (1, 1)]
                    .iter()
                    .filter(|(dx, dy)| alpha[(y * 2 + dy) * w + x * 2 + dx])
                    .count();
                half[y * hw + x] = n >= 2;
            }
        }
        alpha = half;
        (w, h) = (hw, hh);
    }
    if !alpha.iter().any(|a| *a) || alpha.iter().all(|a| *a) {
        return None;
    }
    let distance = distance_to_outline(&alpha, w, h);
    let mut inside: Vec<f32> = distance.iter().copied().filter(|d| *d > 0.0).collect();
    inside.sort_by(f32::total_cmp);
    let half_width = inside[(inside.len() * 4 / 5).min(inside.len() - 1)].max(1.0);
    let height: Vec<f32> = distance
        .iter()
        .map(|d| {
            let t = (d / half_width).clamp(0.0, 1.0);
            (1.0 - (1.0 - t) * (1.0 - t)).sqrt()
        })
        .collect();
    let at = |x: isize, y: isize| -> f32 {
        let (x, y) = (
            x.clamp(0, w as isize - 1) as usize,
            y.clamp(0, h as isize - 1) as usize,
        );
        height[y * w + x]
    };
    let mut out = vec![0u8; w * h * 4];
    let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    for y in 0..h {
        for x in 0..w {
            let i = y * w + x;
            let (xi, yi) = (x as isize, y as isize);
            let (mut sx, mut sy) = (0.0, 0.0);
            if alpha[i] {
                sx = (at(xi + 1, yi) - at(xi - 1, yi)) * 0.5 * half_width * RELIEF_WIDTH;
                sy = (at(xi, yi + 1) - at(xi, yi - 1)) * 0.5 * half_width * RELIEF_WIDTH;
            }
            out[i * 4..i * 4 + 4].copy_from_slice(&[
                byte(height[i]),
                byte(0.5 + 0.5 * sx.clamp(-1.0, 1.0)),
                byte(0.5 + 0.5 * sy.clamp(-1.0, 1.0)),
                255,
            ]);
        }
    }
    Some(TextureIr {
        width: w as u32,
        height: h as u32,
        encoding: Encoding::Rgba8,
        mips: asset_odyssey::texture::made_mips(out, w, h),
        cube: false,
        frames: 1,
        facts: asset_odyssey::texture::TextureFacts::default(),
        faces: Vec::new(),
        frame_mips: Vec::new(),
    })
}

/// The maps of a mesh's leaves that `maps` names, in one picture laid out
/// as its colour picture `art` is: R and G the normal map's x and y, B the
/// roughness and A the translucency. A map left out takes the value that
/// leaves the look as it is without maps: a flat normal, a roughness of
/// 0.5 (`grass.wesl`'s sheen as before) and full translucency. A map of
/// another size than `art` is read at the same place. `None` when `maps`
/// names none, or none reads.
fn leaf_maps(maps: &crate::flora::LeafMaps, art: &TextureIr) -> Option<TextureIr> {
    let read = |path: &Option<std::path::PathBuf>| {
        let map = picture(path.as_deref()?)?;
        let rgba = rgba_of(&map)?;
        Some((map.width as usize, map.height as usize, rgba))
    };
    let (normal, rough, through) = (
        read(&maps.normal),
        read(&maps.roughness),
        read(&maps.translucency),
    );
    if normal.is_none() && rough.is_none() && through.is_none() {
        return None;
    }
    let (w, h) = (art.width as usize, art.height as usize);
    let at = |map: &Option<(usize, usize, Vec<u8>)>, x: usize, y: usize, channel: usize| {
        map.as_ref().map(|(mw, mh, rgba)| {
            let (mx, my) = (x * mw / w.max(1), y * mh / h.max(1));
            rgba[(my * mw + mx) * 4 + channel]
        })
    };
    let mut out = Vec::with_capacity(w * h * 4);
    for y in 0..h {
        for x in 0..w {
            out.extend([
                at(&normal, x, y, 0).unwrap_or(128),
                at(&normal, x, y, 1).unwrap_or(128),
                at(&rough, x, y, 0).unwrap_or(128),
                at(&through, x, y, 0).unwrap_or(255),
            ]);
        }
    }
    Some(TextureIr {
        width: w as u32,
        height: h as u32,
        encoding: Encoding::Rgba8,
        mips: asset_odyssey::texture::made_mips(out, w, h),
        cube: false,
        frames: 1,
        facts: asset_odyssey::texture::TextureFacts::default(),
        faces: Vec::new(),
        frame_mips: Vec::new(),
    })
}

/// The alpha that cuts a leaf from its picture (`grass.wesl`'s
/// `ALPHA_TEST`).
const RELIEF_CUT: f32 = 0.4;

/// A relief slope of 1 (`relief`) is a rise of the whole height over this
/// share of a typical leaf's half width.
const RELIEF_WIDTH: f32 = 0.5;

/// Each texel's distance, in texels, to the nearest texel outside the
/// `inside` mask (0 outside), measured exactly (Felzenszwalb and
/// Huttenlocher's two passes of lower parabolas).
fn distance_to_outline(inside: &[bool], w: usize, h: usize) -> Vec<f32> {
    const FAR: f64 = 1e20;
    let mut grid: Vec<f64> = inside.iter().map(|i| if *i { FAR } else { 0.0 }).collect();
    let mut line = vec![0.0f64; w.max(h)];
    let mut out = vec![0.0f64; w.max(h)];
    for x in 0..w {
        for y in 0..h {
            line[y] = grid[y * w + x];
        }
        lower_envelope(&line[..h], &mut out[..h]);
        for y in 0..h {
            grid[y * w + x] = out[y];
        }
    }
    for y in 0..h {
        line[..w].copy_from_slice(&grid[y * w..y * w + w]);
        lower_envelope(&line[..w], &mut out[..w]);
        grid[y * w..y * w + w].copy_from_slice(&out[..w]);
    }
    grid.iter().map(|d| d.sqrt() as f32).collect()
}

/// The squared distance transform of one line `f` (0 outside the mask, a
/// huge number inside) into `out`.
fn lower_envelope(f: &[f64], out: &mut [f64]) {
    let n = f.len();
    if n == 0 {
        return;
    }
    let mut v = vec![0usize; n];
    let mut z = vec![0.0f64; n + 1];
    let mut k = 0usize;
    z[0] = f64::NEG_INFINITY;
    z[1] = f64::INFINITY;
    let cross = |q: usize, p: usize| {
        let (qf, pf) = (q as f64, p as f64);
        ((f[q] + qf * qf) - (f[p] + pf * pf)) / (2.0 * (qf - pf))
    };
    for q in 1..n {
        let mut s = cross(q, v[k]);
        while s <= z[k] {
            k -= 1;
            s = cross(q, v[k]);
        }
        k += 1;
        v[k] = q;
        z[k] = s;
        z[k + 1] = f64::INFINITY;
    }
    k = 0;
    for (q, slot) in out.iter_mut().enumerate() {
        while z[k + 1] < q as f64 {
            k += 1;
        }
        let d = q as f64 - v[k] as f64;
        *slot = d * d + f[v[k]];
    }
}

/// A unit normal as two signed 16-bit numbers, folded onto an octahedron
/// (`grass.wesl`'s `unfold`).
fn octahedron_bits(n: Vec3) -> u32 {
    let n = n / (n.x.abs() + n.y.abs() + n.z.abs()).max(1e-6);
    let folded = if n.z >= 0.0 {
        Vec2::new(n.x, n.y)
    } else {
        Vec2::new(
            (1.0 - n.y.abs()) * n.x.signum(),
            (1.0 - n.x.abs()) * n.y.signum(),
        )
    };
    let half = |c: f32| u32::from((c.clamp(-1.0, 1.0) * 32767.0).round() as i16 as u16);
    half(folded.x) | (half(folded.y) << 16)
}

/// A kind of the flora that is a real mesh, ready to be drawn.
struct ShapedMesh {
    group: Group,
    /// The mean colour of its picture.
    mean: Vec3,
}

impl ShapedMesh {
    /// `None` for a kind of another shape, and when a file does not read.
    fn of(kind: &crate::flora::Kind, files: &MeshFiles) -> Option<ShapedMesh> {
        let crate::flora::KindShape::Mesh {
            obj,
            picture: file,
            height_m,
            lie,
            maps,
        } = &kind.shape
        else {
            return None;
        };
        let (templates, simple) = mesh_variants(files, obj, *height_m, kind.scale, *lie)?;
        let art = picture(file)?;
        // A piece that lies on the ground has a far card, its top view, drawn in
        // its place from its layer's `flat_from_m` on.
        let (templates, art, carded) = match (*lie).then(|| top_views(&templates, &art)) {
            Some(Some((templates, art))) => (templates, art, true),
            _ => (templates, art, false),
        };
        Some(ShapedMesh {
            mean: art_mean(&art),
            group: Group {
                templates,
                simple,
                // A piece is not shaded, so it reads no relief.
                relief: if carded { None } else { relief(&art) },
                maps: leaf_maps(maps, &art),
                art: Some(art),
                normals: true,
                carded,
            },
        })
    }
}

impl Shapes {
    /// The shapes of an area's flora (`flora::Flora`): curved cards cut
    /// from the file's sheet, for an area whose own grass texture is `area`
    /// and whose quads are `quad` metres. `None` when the sheet does not
    /// read.
    pub fn flora(flora: &crate::flora::Flora, area: &TextureIr, quad: f32) -> Option<Shapes> {
        use crate::flora::KindShape;
        let rgba = rgba_of(area)?;
        let own = quarters(&rgba, area.width as usize, area.height as usize);
        let art = picture(&flora.sheet)?;
        let mut dice = Dice(0x9e37_79b9);
        let tops = flora.kinds.iter().any(|k| k.top_cell.is_some());
        let mut cards = curved_cards(&mut dice, true, true);
        if tops {
            for template in &mut cards {
                top_card(dice.between(0.0, std::f32::consts::TAU), template);
            }
        }
        let (vertices, templates, lengths) = padded(cards);
        // The whole sheet leans toward the area's colour, so its kinds keep
        // their colours apart. A pastel kind keeps its hue: only the
        // tint's brightness.
        let whole = art_mean(&art);
        let own_mean = own.iter().map(|q| q.mean).sum::<Vec3>() / 4.0;
        let tint_of = |mean: Vec3, pastel: bool| {
            let tint = toward(own_mean, mean, flora.toward_area);
            if pastel {
                Vec3::splat(flora.pastel_lift * tint.dot(Vec3::new(0.299, 0.587, 0.114)))
            } else {
                tint
            }
        };
        let files = MeshFiles::default();
        let mut meshes = crate::wall_shape::on_all_cores(flora.kinds.len(), 1, |i| {
            ShapedMesh::of(&flora.kinds[i], &files)
        });
        let mut kinds = vec![KindGpu::default(); KINDS];
        let mut others = Vec::new();
        let mut group_of = vec![0u8; flora.kinds.len()];
        for (i, kind) in flora.kinds.iter().enumerate() {
            let colour = tint_of(whole, kind.pastel);
            let mut gpu = KindGpu {
                low: colour,
                high: colour,
                height: flora.cell_m * kind.scale / quad.max(0.1),
                map: Vec3::from_array(kind.map),
                cell: kind.cell,
                flags: if kind.carpet { KIND_CARPET } else { 0 },
                carpet_cell: kind.carpet_cell.unwrap_or(flora.carpet_cell),
                top_cell: kind.top_cell.unwrap_or(0),
                floor: kind.floor,
                shading: kind.shading,
                sway: kind.sway,
                ..KindGpu::default()
            };
            gpu.flags |= KIND_SHADED;
            if kind.top_cell.is_some() {
                gpu.flags |= KIND_TOP;
            }
            match &kind.shape {
                KindShape::Cards => {}
                KindShape::Mesh { height_m, lie, .. } => {
                    let Some(shaped) = meshes[i].take() else {
                        continue;
                    };
                    // A piece that lies on the ground keeps its own colour
                    // and takes the floor's (`floor`), not the grass's.
                    let colour = if *lie {
                        Vec3::ONE
                    } else {
                        tint_of(shaped.mean, kind.pastel)
                    };
                    // Across and up are shares of the mesh's height, which
                    // grows with the tuft's size.
                    let tall = height_m * kind.scale / quad.max(0.1);
                    gpu.low = colour;
                    gpu.high = colour;
                    gpu.height = tall;
                    gpu.width = tall;
                    gpu.flags |= KIND_MESH | KIND_WIDEN | if *lie { KIND_LIE } else { KIND_FRONDS };
                    // A piece that lies on the ground keeps its own look.
                    if *lie {
                        gpu.flags &= !KIND_SHADED;
                    }
                    gpu.flags &= !(KIND_CARPET | KIND_TOP);
                    others.push(shaped.group);
                    group_of[i] = others.len() as u8;
                }
                KindShape::Blades { count, width } => {
                    let (low, high) =
                        cell_colours(&art, flora.columns, kind.cell).unwrap_or((whole, whole));
                    let tint = tint_of(whole, kind.pastel);
                    gpu.low = low * tint;
                    gpu.high = high * tint;
                    gpu.width = gpu.height;
                    gpu.flags |= KIND_WIDEN;
                    gpu.flags &= !KIND_TOP;
                    others.push(Group {
                        templates: flora_blades(&mut dice, *count, *width),
                        simple: Vec::new(),
                        art: None,
                        relief: None,
                        maps: None,
                        normals: false,
                        carded: false,
                    });
                    group_of[i] = others.len() as u8;
                }
            }
            kinds[i] = gpu;
        }
        let index = ShapeIndex::of(&templates, &lengths, false, &[]);
        Some(Shapes {
            vertices,
            index,
            wind: flora.wind,
            templates,
            lengths,
            columns: flora.columns,
            textured: true,
            normals: false,
            kinds,
            relief: relief(&art),
            maps: None,
            art: Some(art),
            others,
            group_of,
        })
    }

    /// The group (0 the sheet's cards, then one per kind that is not
    /// cards) of each of the flora's plants (an index of `Flora::kinds`).
    pub fn group_of(&self, plant: u8) -> usize {
        usize::from(self.group_of.get(usize::from(plant)).copied().unwrap_or(0))
    }

    /// The shapes split by group (`group_of`): the sheet's cards first,
    /// then each kind that is not cards, each drawn apart, so a tuft is
    /// padded only to the largest shape of its own group. Every group keeps
    /// the same kinds.
    pub fn split(mut self) -> Vec<Shapes> {
        let others = std::mem::take(&mut self.others);
        let self_wind = self.wind;
        let kinds = self.kinds.clone();
        let mut out = vec![];
        let group_of = self.group_of.clone();
        out.push(self);
        for group in others {
            let (vertices, templates, lengths) = padded(group.templates);
            let index = ShapeIndex::of(&templates, &lengths, group.carded, &group.simple);
            out.push(Shapes {
                vertices,
                index,
                wind: self_wind,
                templates,
                lengths,
                columns: 0,
                textured: group.art.is_some(),
                normals: group.normals,
                kinds: kinds.clone(),
                art: group.art,
                relief: group.relief,
                maps: group.maps,
                others: Vec::new(),
                group_of: group_of.clone(),
            });
        }
        out
    }

    /// The kinds the tufts are drawn as: each plant a layer grows, with
    /// the layer's distances and how it fades. Returns the shapes and, per
    /// layer and plant (an index of `Flora::kinds`), the kind its tufts are
    /// drawn as (`tuft_bytes`). Past `KINDS` in all, a plant is drawn as
    /// the first kind.
    pub fn with_layers(mut self, flora: &crate::flora::Flora, quad: f32) -> (Shapes, Vec<Vec<u8>>) {
        let mut kinds = Vec::with_capacity(KINDS);
        let mut slots = Vec::with_capacity(flora.layers.len());
        for layer in &flora.layers {
            let mut slot = vec![0u8; flora.kinds.len()];
            for plant in layer.plants() {
                if kinds.len() == KINDS {
                    bevy::log::warn!("flora: more than {KINDS} plants in the layers");
                    break;
                }
                let mut kind = self.kinds[usize::from(plant)];
                kind.near_m = layer.fade_m.0;
                kind.far_m = layer.fade_m.1;
                kind.flat_m = layer.flat_from_m.unwrap_or(0.0);
                kind.tier = layer.height as u32 as f32;
                if layer.flat_from_m.is_some() {
                    kind.flags |= KIND_FLAT_FAR;
                }
                if layer.camera_fade {
                    kind.flags |= KIND_CAMERA_FADE;
                }
                if layer.widen && flora.kinds[usize::from(plant)].shape.is_cards() {
                    // As wide as its cell, against its height.
                    kind.flags |= KIND_WIDEN;
                    kind.width =
                        flora.cell_m * flora.kinds[usize::from(plant)].scale / quad.max(0.1);
                }
                slot[usize::from(plant)] = kinds.len() as u8;
                kinds.push(kind);
            }
            slots.push(slot);
        }
        kinds.resize(KINDS, KindGpu::default());
        self.kinds = kinds;
        (self, slots)
    }

    /// The shapes of the prototype `shape` for an area without a flora
    /// file, from the area's grass texture `area`.
    pub fn new(shape: Shape, area: &TextureIr) -> Option<Shapes> {
        let rgba = rgba_of(area)?;
        let own = quarters(&rgba, area.width as usize, area.height as usize);
        let mut dice = Dice(0x9e37_79b9);
        let (templates, quartered, textured, art) = match shape {
            Shape::Cards => {
                let art = picture(&art("cards.png")?)?;
                (curved_cards(&mut dice, false, false), true, true, Some(art))
            }
            Shape::Cross => {
                let mut out = Vec::new();
                for k in 0..3 {
                    card(
                        k as f32 * std::f32::consts::FRAC_PI_3,
                        1.0,
                        1,
                        0.0,
                        0.0,
                        &mut out,
                    );
                }
                (vec![out], true, true, None)
            }
            Shape::Clumps => {
                let picture = picture(&art("clumps.png")?)?;
                (clumps(&art("clumps.obj")?)?, false, true, Some(picture))
            }
            Shape::Blades => {
                let templates = (0..8)
                    .map(|_| {
                        let mut out = Vec::new();
                        let count = 14;
                        for _ in 0..count {
                            let r = 0.28 * dice.unit().sqrt();
                            let a = dice.between(0.0, std::f32::consts::TAU);
                            let root = Vec2::new(a.cos(), a.sin()) * r;
                            let lean = dice.between(-0.6, 0.6);
                            let way = Vec2::new((a + lean).cos(), (a + lean).sin());
                            blade(
                                root,
                                way,
                                dice.between(0.55, 1.0),
                                dice.between(0.025, 0.045),
                                dice.between(0.08, 0.38),
                                dice.between(0.0, std::f32::consts::TAU),
                                4,
                                dice.between(0.8, 1.15),
                                &mut out,
                            );
                        }
                        out
                    })
                    .collect();
                (templates, false, false, None)
            }
        };
        let (vertices, templates, lengths) = padded(templates);
        let art_quarters = art.as_ref().and_then(|art| {
            let rgba = rgba_of(art)?;
            Some(quarters(&rgba, art.width as usize, art.height as usize))
        });
        let mut kinds = vec![KindGpu::default(); KINDS];
        for (v, kind) in kinds.iter_mut().enumerate().take(4) {
            kind.cell = v as u32;
            match (shape, &art_quarters) {
                (Shape::Cross, _) => {}
                (Shape::Cards, Some(art)) => {
                    // The card stands so its plant is as tall as the
                    // area's, and leans toward the area's colour.
                    kind.height = own[v].fill / art[v].fill;
                    kind.low = toward(own[v].mean, art[v].mean, TOWARD_AREA);
                    kind.high = kind.low;
                }
                (Shape::Clumps, Some(_)) => {
                    let whole = art_mean(art.as_ref().expect("clumps have art"));
                    kind.height = own[v].fill;
                    kind.low = toward(own[v].mean, whole, TOWARD_AREA);
                    kind.high = kind.low;
                }
                _ => {
                    kind.height = own[v].fill;
                    kind.low = own[v].low;
                    kind.high = own[v].high;
                }
            }
        }
        let index = ShapeIndex::of(&templates, &lengths, false, &[]);
        Some(Shapes {
            vertices,
            index,
            wind: crate::flora::Wind::default(),
            templates,
            lengths,
            columns: if quartered { 2 } else { 0 },
            textured,
            normals: false,
            kinds,
            art,
            relief: None,
            maps: None,
            others: Vec::new(),
            group_of: Vec::new(),
        })
    }

    /// Each shape's own number of vertices, without the padding that makes
    /// every shape `vertices` long. A draw of one shape alone draws only
    /// these.
    pub fn lengths(&self) -> &[usize] {
        &self.lengths
    }

    /// Every shape's triangles as numbers of its own corners, one shape
    /// after another (`ShapeIndex`), and each shape's first index there.
    /// A shape draws `lengths` of them.
    pub fn indices(&self) -> (Arc<Vec<u32>>, &[u32]) {
        (self.index.indices.clone(), &self.index.firsts)
    }

    /// Each shape's number of indices: three for each triangle of its
    /// mesh. A shape's list draws this many.
    pub fn drawn(&self) -> &[u32] {
        &self.index.drawn
    }

    /// Each shape's own number of corners, each of which the vertex shader
    /// runs for at most once a plant.
    pub fn corners(&self) -> &[u32] {
        &self.index.counts
    }

    /// The shapes' simple forms, or `None` when they have none.
    pub fn simple(&self) -> Option<SimpleDraw> {
        let simple = self.index.simple.as_ref()?;
        Some(SimpleDraw {
            first: simple.first,
            drawn: simple.drawn,
            corners: simple.records.first().map_or(0, Vec::len) as u32,
        })
    }

    /// How wide each shape's blades are (`SimpleIndex::blades`), as shares of its
    /// kind's width. Nothing when no shape has a simple form.
    pub fn blades(&self) -> &[f32] {
        self.index.simple.as_ref().map_or(&[], |s| &s.blades)
    }

    /// Whether the index gives back every shape's triangle list
    /// (`index_holds`, the probes' `flora_cull_lists_hold_every_plant`).
    #[doc(hidden)]
    pub fn index_holds_every_triangle(&self) -> bool {
        index_holds(&self.templates, &self.lengths, &self.index)
    }

    /// How far each shape reaches (`ShapeReach`), in the units of
    /// `ShapeVertex::place`.
    pub fn reaches(&self) -> Vec<ShapeReach> {
        self.templates
            .iter()
            .map(|template| {
                let mut reach = ShapeReach {
                    across: 0.0,
                    low: 0.0,
                    high: 0.0,
                    stiff: false,
                };
                for v in template {
                    for place in [v.place, v.place + v.far] {
                        reach.across = reach.across.max(place.truncate().length());
                        reach.low = reach.low.min(place.z);
                        reach.high = reach.high.max(place.z);
                    }
                    reach.stiff |= v.stalk.is_some();
                }
                reach
            })
            .collect()
    }

    /// What the flora's cull on the graphics card needs of the kind
    /// `kind` (an index of the shapes' kinds).
    pub fn kind_cull(&self, kind: usize) -> KindCull {
        // A kind past the list is drawn as the default kind.
        let k = match self.kinds.get(kind) {
            Some(k) => *k,
            None => KindGpu::default(),
        };
        // Cards turn flat, and so does a mesh that lies on the ground, as
        // its top view (`top_views`). A mesh that stands does not.
        let lies = (k.flags & KIND_LIE) != 0;
        let flat = (k.flags & KIND_FLAT_FAR) != 0
            && ((k.flags & KIND_MESH) == 0 || lies)
            && k.flat_m > 0.0;
        let flat_end = if lies {
            k.flat_m + LIE_FLAT_BAND_M
        } else {
            k.flat_m
        };
        let fronds = (k.flags & KIND_FRONDS) != 0;
        let sway = k.sway;
        KindCull {
            height: k.height,
            width: k.width,
            widen: (k.flags & KIND_WIDEN) != 0,
            mesh: (k.flags & KIND_MESH) != 0,
            lies: (k.flags & KIND_LIE) != 0,
            far2: k.far_m * k.far_m,
            near2: k.near_m * k.near_m,
            flat2: if flat { k.flat_m * k.flat_m } else { 0.0 },
            flat_end2: if flat { flat_end * flat_end } else { 0.0 },
            turns: if fronds {
                // Far away only the turns in the gusts are left, which
                // `far_lean` may make stronger than near.
                let near = sway.bend.abs() * 1.2
                    + sway.droop.abs()
                    + sway.lean.abs()
                    + sway.swing.abs() * 1.2;
                let far = (sway.droop.abs() + sway.lean.abs()) * self.wind.far_lean;
                near.max(far) * (1.0 + 0.5 * sway.spread.abs())
            } else {
                0.0
            },
            far_lean: self.wind.far_lean,
            flutter: if fronds { sway.flutter.abs() } else { 0.0 },
        }
    }

    /// The shapes as `grass.wesl`'s `shape_list` reads them.
    pub fn bytes(&self) -> Vec<u8> {
        let mut out = Vec::new();
        let mut put = |values: &[f32]| {
            for value in values {
                out.extend(value.to_le_bytes());
            }
        };
        put(&[
            f32::from_bits(self.index.corners.max(1) as u32),
            f32::from_bits(self.templates.len() as u32),
            f32::from_bits(self.columns),
            f32::from_bits(
                u32::from(self.textured)
                    | (u32::from(self.normals) << 1)
                    | (u32::from(self.relief.is_some()) << 2)
                    | (u32::from(self.maps.is_some()) << 3),
            ),
        ]);
        put(&[
            self.wind.own_fade_m.0,
            self.wind.own_fade_m.1,
            self.wind.far_lean,
            self.index.far_span,
        ]);
        for k in &self.kinds {
            // The kind's colours carry its brightness (`Shading::bright`).
            let (low, high) = (k.low * k.shading.bright, k.high * k.shading.bright);
            put(&[low.x, low.y, low.z, k.height]);
            put(&[high.x, high.y, high.z, f32::from_bits(k.top_cell)]);
            put(&[k.map.x, k.map.y, k.map.z, k.tier]);
            put(&[
                f32::from_bits(k.cell),
                f32::from_bits(k.flags),
                f32::from_bits(k.carpet_cell),
                k.width,
            ]);
            put(&[
                k.near_m * k.near_m,
                k.far_m * k.far_m,
                k.flat_m * k.flat_m,
                k.floor,
            ]);
            let shading = k.shading;
            put(&[
                shading.occlusion,
                shading.round,
                shading.through,
                shading.tips,
            ]);
            put(&[shading.vary, shading.shadow_reach, shading.shadow, 0.0]);
            put(&[shading.relief, shading.sheen, shading.back, 0.0]);
            put(&[
                shading.back_tint[0],
                shading.back_tint[1],
                shading.back_tint[2],
                shading.back_bright,
            ]);
            let sway = k.sway;
            put(&[sway.lean, sway.bend, sway.droop, sway.speed]);
            put(&[sway.spread, sway.flutter, sway.flutter_speed, sway.swing]);
        }
        let corners = self.index.corners.max(1);
        for (shape, records) in self.index.records.iter().enumerate() {
            let last = records.last().copied().unwrap_or([0; RECORD_WORDS]);
            let simple = self.index.simple.as_ref();
            for k in 0..corners {
                let record = records
                    .get(k)
                    .or_else(|| {
                        simple?
                            .records
                            .get(shape)?
                            .get(k.checked_sub(simple?.base)?)
                    })
                    .unwrap_or(&last);
                for &word in record {
                    out.extend(word.to_le_bytes());
                }
            }
        }
        out
    }

    /// A patch's tufts as `grass.wesl`'s `tuft_list` reads them, each with
    /// its kind (`kinds`, an index of the shapes' kinds; the tuft's own
    /// quarter of the area's texture when none), its ground light, its
    /// colour where the patch is lit per tuft, and the floor's colour under
    /// it (alpha 0 where none is known). Each tuft's shape is picked by its
    /// place and its own number (`numbers`, its place in its patch's whole
    /// list of tufts; its place in `tufts` when none), so a tuft left out of
    /// the list does not change the shapes of the others.
    #[allow(clippy::too_many_arguments)]
    pub fn tuft_bytes(
        &self,
        tufts: &[Tuft],
        numbers: Option<&[u32]>,
        ground: &[[f32; 3]],
        colours: Option<&[[f32; 4]]>,
        kinds: Option<&[u8]>,
        floor: Option<&[[f32; 4]]>,
        light_ways: Option<&[u32]>,
    ) -> Vec<u8> {
        let mut out = Vec::with_capacity(tufts.len() * 80);
        let templates = self.templates.len().max(1) as u32;
        // A test: every tuft of one kind (`KJK_GRASS_ONLY_VARIANT`).
        let only = std::env::var("KJK_GRASS_ONLY_VARIANT")
            .ok()
            .and_then(|v| v.parse::<u8>().ok())
            .filter(|v| usize::from(*v) < KINDS);
        for (index, tuft) in tufts.iter().enumerate() {
            let [x, y, z] = tuft.position;
            let number = numbers
                .and_then(|n| n.get(index).copied())
                .unwrap_or(index as u32);
            let pick =
                (x.to_bits() ^ y.to_bits().rotate_left(11) ^ number.wrapping_mul(0x9e37_79b9))
                    .wrapping_mul(0x85eb_ca6b)
                    >> 7;
            let kind = only
                .or_else(|| kinds.and_then(|k| k.get(index).copied()))
                .unwrap_or(tuft.variant);
            let bits = u32::from(kind) | ((pick % templates) << 5);
            let g = ground.get(index).copied().unwrap_or([1.0; 3]);
            let c = colours
                .and_then(|c| c.get(index))
                .copied()
                .unwrap_or([1.0; 4]);
            let f = floor
                .and_then(|f| f.get(index))
                .copied()
                .unwrap_or([0.0; 4]);
            for value in [
                x,
                y,
                z,
                tuft.yaw,
                tuft.lightmap_uv[0],
                tuft.lightmap_uv[1],
                tuft.size,
                f32::from_bits(bits),
                g[0],
                g[1],
                g[2],
                f32::from_bits(slope_bits(tuft.normal)),
                c[0],
                c[1],
                c[2],
                f32::from_bits(
                    light_ways
                        .and_then(|w| w.get(index))
                        .copied()
                        .unwrap_or_else(|| light_way_bits([0.0; 3])),
                ),
                f[0],
                f[1],
                f[2],
                f[3],
            ] {
                out.extend(value.to_le_bytes());
            }
        }
        out
    }
}

/// The ground's normal across (x, y) as two signed 16-bit numbers, as
/// `unpack2x16snorm` reads them.
fn slope_bits(normal: [f32; 3]) -> u32 {
    let half = |c: f32| u32::from((c.clamp(-1.0, 1.0) * 32767.0).round() as i16 as u16);
    half(normal[0]) | (half(normal[1]) << 16)
}

/// The way the strongest of a probe's light comes from (Bevy's space), its
/// length how much of the light comes that way (0 to 1), as three 10-bit
/// numbers from -1 to 1, as the grass's `light_way_of` reads them.
pub fn light_way_bits(way: [f32; 3]) -> u32 {
    let tenth = |c: f32| (((c.clamp(-1.0, 1.0) * 0.5 + 0.5) * 1023.0).round() as u32) & 1023;
    tenth(way[0]) | (tenth(way[1]) << 10) | (tenth(way[2]) << 20)
}

/// How much of the way a prototype's new art is turned toward the area's
/// own colour. All the way made the darkest of KOTOR's quarters (Dxun's
/// leafy weed) draw nearly black.
const TOWARD_AREA: f32 = 0.6;

/// The colour that turns new art of mean `art` the share `share` of the
/// way to `own`.
fn toward(own: Vec3, art: Vec3, share: f32) -> Vec3 {
    let ratio = own / art.max(Vec3::splat(0.02));
    Vec3::new(
        ratio.x.powf(share),
        ratio.y.powf(share),
        ratio.z.powf(share),
    )
}

/// The mean colour of a picture's solid texels.
fn art_mean(art: &TextureIr) -> Vec3 {
    let Some(rgba) = rgba_of(art) else {
        return Vec3::ONE;
    };
    let (mut sum, mut count) = (Vec3::ZERO, 0.0);
    for p in rgba.as_chunks::<4>().0 {
        if p[3] > 102 {
            sum += Vec3::new(f32::from(p[0]), f32::from(p[1]), f32::from(p[2])) / 255.0;
            count += 1.0;
        }
    }
    if count > 0.0 { sum / count } else { Vec3::ONE }
}

/// Where a tuft stands among the area's walkmesh: metres to the nearest
/// water, obstacle (a face no one walks on, or the walkmesh's edge), path
/// (a walkable face no grass grows on), walkable face, and gate (a door, or
/// a trigger zone, inside which it is 0), each at most `FIELD_REACH_M`, and
/// how upright its ground is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Fields {
    pub water: f32,
    pub obstacle: f32,
    pub path: f32,
    pub up: f32,
    pub walk: f32,
    pub gate: f32,
    /// Metres from the middle line of the bare ground it stands on: the
    /// walkable ground that grows no grass, between grass, obstacles and
    /// the walkmesh's edge (`track_field`). 0 on that line, and
    /// `FIELD_REACH_M` on grass and far from bare ground. A rule that keeps
    /// plants off small values leaves a worn track down the middle of a
    /// path.
    pub track: f32,
    /// Metres to the nearest foot of a trunk that a generator made
    /// (`replacement::generated_trunks`): its corners within
    /// `TRUNK_FOOT_M` of the ground, seen from above. `FIELD_REACH_M` where
    /// there is none. A rule that thins plants at small values keeps them
    /// out of the trunk's buttresses and roots.
    pub trunk: f32,
    /// How far across the walkable ground it stands, from 0 on its middle
    /// line to 1 at its edge, whatever the faces' surface (`track_field`).
    /// The edge is a face that cannot be walked on (a rock, a wall's foot,
    /// a grass bank, water) or the walkmesh's open edge, but not a seam
    /// between two rooms' walkmeshes. 1 off the walkable ground. A narrow corridor and a
    /// wide clearing both run from 0 to 1, so a rule on it keeps the same
    /// share of any path's width.
    pub across: f32,
    /// The tuft stands under drawn water (`water_faces`): no plant grows
    /// there, so none covers the water.
    pub submerged: bool,
    /// The tuft stands over a face of the walkmesh (within 1.5 m of its
    /// height).
    pub over_walk: bool,
}

/// A door or a trigger zone, which plants above the hip keep clear of
/// (`flora::Layer::clear_m`): a door's point, or a trigger's outline (game
/// space).
#[derive(Debug, Clone)]
pub enum Gate {
    Door([f32; 3]),
    Zone(Vec<[f32; 3]>),
}

#[doc(hidden)]
pub const FIELD_REACH_M: f32 = 12.0;
const FIELD_CELL_M: f32 = 2.0;

/// What a walkmesh surface is to the plants.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Ground {
    Grass,
    Water,
    Obstacle,
    Path,
    Other,
}

/// The material given to a drawn water triangle (`water_faces`) among the
/// walkmesh faces.
pub const DRAWN_WATER: u32 = u32::MAX;

fn ground_of(surfaces: Option<&collision_odyssey::Surfaces>, material: u32) -> Ground {
    if material == DRAWN_WATER {
        return Ground::Water;
    }
    let Some(row) = surfaces.and_then(|s| s.rows.get(material as usize)) else {
        return Ground::Other;
    };
    match row.label.to_ascii_lowercase().as_str() {
        label if is_water_label(label) => Ground::Water,
        "dirt" | "stone" | "wood" | "carpet" | "metal" | "leaves" => Ground::Path,
        "notdefined" | "trigger" | "door" | "crap" => Ground::Other,
        _ if row.grass => Ground::Grass,
        _ if !row.walk => Ground::Obstacle,
        _ => Ground::Other,
    }
}

/// Whether a walkmesh surface's label is water, which no plant grows on.
pub fn is_water_label(label: &str) -> bool {
    matches!(
        label.to_ascii_lowercase().as_str(),
        "water" | "puddles" | "swamp" | "mud" | "deepwater"
    )
}

/// Points along each face of a kind, on a grid of `FIELD_CELL_M` cells.
struct PointGrid(std::collections::HashMap<(i32, i32), Vec<Vec2>>);

impl PointGrid {
    fn cell(p: Vec2) -> (i32, i32) {
        (
            (p.x / FIELD_CELL_M).floor() as i32,
            (p.y / FIELD_CELL_M).floor() as i32,
        )
    }
    fn add(&mut self, p: Vec2) {
        self.0.entry(Self::cell(p)).or_default().push(p);
    }
    /// Points along a segment, no farther apart than half a cell.
    fn add_segment(&mut self, a: Vec2, b: Vec2) {
        let steps = ((a.distance(b) / (FIELD_CELL_M * 0.5)).ceil() as usize).max(1);
        for i in 0..=steps {
            self.add(a.lerp(b, i as f32 / steps as f32));
        }
    }
    /// The distance to the nearest point, at most `most`.
    fn nearest_within(&self, p: Vec2, most: f32) -> f32 {
        let (cx, cy) = Self::cell(p);
        let reach = (most / FIELD_CELL_M).ceil() as i32;
        let mut best = most * most;
        for dx in -reach..=reach {
            for dy in -reach..=reach {
                for q in self.0.get(&(cx + dx, cy + dy)).into_iter().flatten() {
                    best = best.min(q.distance_squared(p));
                }
            }
        }
        best.sqrt()
    }
}

/// How many cells `FIELD_REACH_M` spans.
const FIELD_REACH_CELLS: i32 = (FIELD_REACH_M / FIELD_CELL_M) as i32;

/// The most cells that `NearPoints` lays out, 64 square kilometres.
const MOST_NEAR_CELLS: i64 = 1 << 24;

/// The points of a `PointGrid` laid out cell after cell, for the millions of
/// tufts that ask for the nearest one within `FIELD_REACH_M`.
struct NearPoints {
    low: (i32, i32),
    size: (i32, i32),
    /// Where each cell's points start in `points`, and the end of the last.
    starts: Vec<u32>,
    points: Vec<Vec2>,
    /// How many cells away the nearest cell with a point is, diagonals
    /// counting as one, or `FIELD_REACH_CELLS + 1` when it is farther.
    away: Vec<u8>,
    /// The grid itself when it spans too much ground to lay out.
    spread: Option<PointGrid>,
}

impl NearPoints {
    fn new(grid: PointGrid) -> NearPoints {
        let mut out = NearPoints {
            low: (0, 0),
            size: (0, 0),
            starts: vec![0],
            points: Vec::new(),
            away: Vec::new(),
            spread: None,
        };
        let ends = |axis: fn(&(i32, i32)) -> i32| {
            let cells = grid.0.keys().map(axis);
            Some((i64::from(cells.clone().min()?), i64::from(cells.max()?)))
        };
        let (Some((lx, hx)), Some((ly, hy))) = (ends(|c| c.0), ends(|c| c.1)) else {
            return out;
        };
        let reach = i64::from(FIELD_REACH_CELLS);
        let (wide, high) = (hx - lx + 1 + 2 * reach, hy - ly + 1 + 2 * reach);
        if wide.saturating_mul(high) > MOST_NEAR_CELLS {
            out.spread = Some(grid);
            return out;
        }
        out.low = ((lx - reach) as i32, (ly - reach) as i32);
        out.size = (wide as i32, high as i32);
        out.away = vec![FIELD_REACH_CELLS as u8 + 1; (wide * high) as usize];
        for y in 0..out.size.1 {
            for x in 0..out.size.0 {
                let cell = (out.low.0 + x, out.low.1 + y);
                if let Some(points) = grid.0.get(&cell) {
                    out.points.extend(points);
                    out.away[(y * out.size.0 + x) as usize] = 0;
                }
                out.starts.push(out.points.len() as u32);
            }
        }
        // Down and back up, each cell takes one more than its neighbours that
        // were settled before it.
        let (w, h) = (out.size.0 as usize, out.size.1 as usize);
        for forward in [true, false] {
            for step in 0..w * h {
                let at = if forward { step } else { w * h - 1 - step };
                let (x, y) = (at % w, at / w);
                let (left, right) = (x > 0, x + 1 < w);
                let near = if forward {
                    [
                        left.then(|| at - 1),
                        (y > 0).then(|| at - w),
                        (y > 0 && left).then(|| at - w - 1),
                        (y > 0 && right).then(|| at - w + 1),
                    ]
                } else {
                    [
                        right.then(|| at + 1),
                        (y + 1 < h).then(|| at + w),
                        (y + 1 < h && right).then(|| at + w + 1),
                        (y + 1 < h && left).then(|| at + w - 1),
                    ]
                };
                for other in near.into_iter().flatten() {
                    out.away[at] = out.away[at].min(out.away[other] + 1);
                }
            }
        }
        out
    }

    /// The distance to the nearest point, at most `FIELD_REACH_M`. It looks
    /// at the rings of cells around `p` from the nearest one that can hold a
    /// point, until the rest cannot be closer.
    fn nearest(&self, p: Vec2) -> f32 {
        if let Some(grid) = &self.spread {
            return grid.nearest_within(p, FIELD_REACH_M);
        }
        let cell = PointGrid::cell(p);
        let (x, y) = (
            i64::from(cell.0) - i64::from(self.low.0),
            i64::from(cell.1) - i64::from(self.low.1),
        );
        let (w, h) = (i64::from(self.size.0), i64::from(self.size.1));
        if !(0..w).contains(&x) || !(0..h).contains(&y) {
            return FIELD_REACH_M;
        }
        let mut best = FIELD_REACH_M * FIELD_REACH_M;
        for ring in i64::from(self.away[(y * w + x) as usize])..=i64::from(FIELD_REACH_CELLS) {
            // A ring's cells lie at least one cell less than its number away.
            let closest = (ring - 1).max(0) as f32 * FIELD_CELL_M;
            if closest * closest >= best {
                break;
            }
            for row in (y - ring).max(0)..=(y + ring).min(h - 1) {
                let edge = (row - y).abs() == ring;
                let step = if edge { 1 } else { (2 * ring).max(1) };
                let mut column = x - ring;
                while column <= x + ring {
                    if (0..w).contains(&column) {
                        let at = (row * w + column) as usize;
                        let points = self.starts[at] as usize..self.starts[at + 1] as usize;
                        for q in &self.points[points] {
                            best = best.min(q.distance_squared(p));
                        }
                    }
                    column += step;
                }
            }
        }
        best.sqrt()
    }
}

/// Whether `p` lies inside the polygon `outline` (seen from above).
fn inside(outline: &[Vec2], p: Vec2) -> bool {
    let mut odd = false;
    for i in 0..outline.len() {
        let (a, b) = (outline[i], outline[(i + 1) % outline.len()]);
        if (a.y > p.y) != (b.y > p.y) && p.x < a.x + (p.y - a.y) / (b.y - a.y) * (b.x - a.x) {
            odd = !odd;
        }
    }
    odd
}

/// Triangles (game space) by the cells of a grid they reach, seen from
/// above.
#[derive(Default)]
struct FaceGrid(std::collections::HashMap<(i32, i32), Vec<[[f32; 3]; 3]>>);

impl FaceGrid {
    const CELL_M: f32 = 2.0;

    fn add(&mut self, t: [[f32; 3]; 3]) {
        let cell = |v: f32| (v / Self::CELL_M).floor() as i32;
        let (lx, hx) = (
            cell(t[0][0].min(t[1][0]).min(t[2][0])),
            cell(t[0][0].max(t[1][0]).max(t[2][0])),
        );
        let (ly, hy) = (
            cell(t[0][1].min(t[1][1]).min(t[2][1])),
            cell(t[0][1].max(t[1][1]).max(t[2][1])),
        );
        if (hx - lx + 1) * (hy - ly + 1) > 4096 {
            return;
        }
        for x in lx..=hx {
            for y in ly..=hy {
                self.0.entry((x, y)).or_default().push(t);
            }
        }
    }

    /// A triangle lies under or over `p` within 1.5 m of its height.
    fn covers(&self, p: [f32; 3]) -> bool {
        let key = (
            (p[0] / Self::CELL_M).floor() as i32,
            (p[1] / Self::CELL_M).floor() as i32,
        );
        self.0.get(&key).is_some_and(|list| {
            list.iter().any(|[a, b, c]| {
                let d = (b[1] - c[1]) * (a[0] - c[0]) + (c[0] - b[0]) * (a[1] - c[1]);
                if d.abs() < 1e-6 {
                    return false;
                }
                let u = ((b[1] - c[1]) * (p[0] - c[0]) + (c[0] - b[0]) * (p[1] - c[1])) / d;
                let v = ((c[1] - a[1]) * (p[0] - c[0]) + (a[0] - c[0]) * (p[1] - c[1])) / d;
                let w = 1.0 - u - v;
                u >= -1e-4
                    && v >= -1e-4
                    && w >= -1e-4
                    && (p[2] - (u * a[2] + v * b[2] + w * c[2])).abs() < 1.5
            })
        })
    }
}

/// Drawn water triangles (game space), by the cells of a grid they reach.
#[derive(Default)]
struct Pools {
    cells: std::collections::HashMap<(i32, i32), Vec<[[f32; 3]; 3]>>,
    /// The triangles that reach too many cells.
    wide: Vec<[[f32; 3]; 3]>,
}

impl Pools {
    const CELL_M: f32 = 2.0;

    fn cell(x: f32, y: f32) -> (i32, i32) {
        (
            (x / Self::CELL_M).floor() as i32,
            (y / Self::CELL_M).floor() as i32,
        )
    }

    fn add(&mut self, t: [[f32; 3]; 3]) {
        let ends = |axis: usize| {
            let [a, b, c] = t.map(|corner| corner[axis]);
            (a.min(b).min(c), a.max(b).max(c))
        };
        let ((lx, hx), (ly, hy)) = (ends(0), ends(1));
        let (low, high) = (Self::cell(lx, ly), Self::cell(hx, hy));
        let side = |low: i32, high: i32| i64::from(high) - i64::from(low) + 1;
        if side(low.0, high.0).saturating_mul(side(low.1, high.1)) > 4096 {
            self.wide.push(t);
            return;
        }
        for x in low.0..=high.0 {
            for y in low.1..=high.1 {
                self.cells.entry((x, y)).or_default().push(t);
            }
        }
    }

    /// The point stands inside a water triangle seen from above and below its
    /// surface (with 5 cm to spare).
    fn cover(&self, p: [f32; 3]) -> bool {
        let here = self.cells.get(&Self::cell(p[0], p[1]));
        under_water(here.map_or(&[], Vec::as_slice), p) || under_water(&self.wide, p)
    }
}

/// The point stands under one of the water triangles `pools` (`Pools::cover`).
fn under_water(pools: &[[[f32; 3]; 3]], p: [f32; 3]) -> bool {
    pools.iter().any(|[a, b, c]| {
        let (lo_x, hi_x) = (a[0].min(b[0]).min(c[0]), a[0].max(b[0]).max(c[0]));
        let (lo_y, hi_y) = (a[1].min(b[1]).min(c[1]), a[1].max(b[1]).max(c[1]));
        if p[0] < lo_x || p[0] > hi_x || p[1] < lo_y || p[1] > hi_y {
            return false;
        }
        let d = (b[1] - c[1]) * (a[0] - c[0]) + (c[0] - b[0]) * (a[1] - c[1]);
        if d.abs() < 1e-6 {
            return false;
        }
        let u = ((b[1] - c[1]) * (p[0] - c[0]) + (c[0] - b[0]) * (p[1] - c[1])) / d;
        let v = ((c[1] - a[1]) * (p[0] - c[0]) + (a[0] - c[0]) * (p[1] - c[1])) / d;
        let w = 1.0 - u - v;
        u >= 0.0 && v >= 0.0 && w >= 0.0 && p[2] < u * a[2] + v * b[2] + w * c[2] + 0.05
    })
}

/// The area's walkmesh seen as distance fields (`Fields`): the grids of its
/// water, obstacles, paths, walkable faces and gates, which a measure can be
/// asked at any point (`FieldMap::fields_at`). The flora asks them at each
/// tuft (`place_fields`), the ground on a regular grid (`ground`).
pub struct FieldMap {
    water: NearPoints,
    obstacle: NearPoints,
    path: NearPoints,
    walkable: NearPoints,
    gate: NearPoints,
    zones: Vec<Vec<Vec2>>,
    pools: Pools,
    walkmesh: FaceGrid,
    edges_of: SegmentGrid,
    bare_faces: SegmentGrid,
    /// The walkable ground's edges and its triangles (`Fields::across`).
    walk_edges: SegmentGrid,
    walk_faces: SegmentGrid,
    /// The feet of the trunks a generator made (`Fields::trunk`).
    trunk: NearPoints,
}

/// How high over the ground a generated trunk's corner may stand and still
/// count as its foot for the flora (`Fields::trunk`), in metres.
pub const TRUNK_FOOT_M: f32 = 0.5;

impl FieldMap {
    /// These fields with the feet of the trunks a generator made, seen from
    /// above in game space (`Fields::trunk`).
    pub fn with_trunk_feet(mut self, feet: &[Vec2]) -> FieldMap {
        let mut trunk = PointGrid(Default::default());
        for &p in feet {
            trunk.add(p);
        }
        self.trunk = NearPoints::new(trunk);
        self
    }

    /// The fields of every room's walkmesh faces (game space, with their
    /// materials). The walkmesh's open edges, where no other face continues
    /// it, count as obstacles: rocks, trees and walls are often holes in it.
    pub fn new(
        faces: &[(u32, [[f32; 3]; 3])],
        surfaces: Option<&collision_odyssey::Surfaces>,
        gates: &[Gate],
    ) -> FieldMap {
        let key = |p: [f32; 3]| ((p[0] * 50.0).round() as i64, (p[1] * 50.0).round() as i64);
        type Corner = (i64, i64);
        // Each edge by its two corners: how many faces share it, its ends and
        // its middle's height.
        let mut edges: std::collections::HashMap<(Corner, Corner), (u32, Vec2, Vec2, f32)> =
            Default::default();
        let mut water = PointGrid(Default::default());
        let mut obstacle = PointGrid(Default::default());
        let mut path = PointGrid(Default::default());
        let mut walkable = PointGrid(Default::default());
        let mut gate = PointGrid(Default::default());
        // The track's exact edges: the bare ground's triangles, and the edges
        // of grass and obstacle faces (`track_field`).
        let mut edges_of = SegmentGrid::default();
        let mut bare_faces = SegmentGrid::default();
        let mut walk_edges = SegmentGrid::default();
        let mut walk_faces = SegmentGrid::default();
        let mut walkmesh = FaceGrid::default();
        for (material, corners) in faces {
            let ground = ground_of(surfaces, *material);
            if *material != DRAWN_WATER {
                walkmesh.add(*corners);
                let flat = corners.map(|c| Vec2::new(c[0], c[1]));
                let walks = surfaces
                    .and_then(|s| s.rows.get(*material as usize))
                    .is_some_and(|row| row.walk);
                if walks && ground != Ground::Water {
                    walk_faces.add_triangle(flat);
                } else {
                    for i in 0..3 {
                        walk_edges.add(flat[i], flat[(i + 1) % 3]);
                    }
                }
                if surfaces
                    .and_then(|s| s.rows.get(*material as usize))
                    .is_some_and(|row| row.walk)
                {
                    for i in 0..3 {
                        walkable.add_segment(flat[i], flat[(i + 1) % 3]);
                    }
                    walkable.add((flat[0] + flat[1] + flat[2]) / 3.0);
                }
            }
            let flat = corners.map(|c| Vec2::new(c[0], c[1]));
            let grid = match ground {
                Ground::Water => Some(&mut water),
                Ground::Obstacle => Some(&mut obstacle),
                Ground::Path => Some(&mut path),
                _ => None,
            };
            if let Some(grid) = grid {
                for i in 0..3 {
                    grid.add_segment(flat[i], flat[(i + 1) % 3]);
                }
                grid.add((flat[0] + flat[1] + flat[2]) / 3.0);
            }
            match ground {
                Ground::Grass | Ground::Obstacle => {
                    for i in 0..3 {
                        edges_of.add(flat[i], flat[(i + 1) % 3]);
                    }
                }
                Ground::Path => bare_faces.add_triangle(flat),
                _ => {}
            }
            if *material == DRAWN_WATER {
                continue;
            }
            for i in 0..3 {
                let (a, b) = (key(corners[i]), key(corners[(i + 1) % 3]));
                let edge = if a < b { (a, b) } else { (b, a) };
                edges.entry(edge).and_modify(|e| e.0 += 1).or_insert((
                    1,
                    flat[i],
                    flat[(i + 1) % 3],
                    0.5 * (corners[i][2] + corners[(i + 1) % 3][2]),
                ));
            }
        }
        let mut labels: std::collections::BTreeMap<String, usize> = Default::default();
        for (material, _) in faces {
            let label = if *material == DRAWN_WATER {
                "drawn water".to_string()
            } else {
                surfaces.map_or("?", |s| s.label(*material)).to_string()
            };
            *labels.entry(label).or_default() += 1;
        }
        bevy::log::info!("grass fields: walkmesh faces by surface {labels:?}");
        for (count, a, b, z) in edges.values() {
            if *count == 1 {
                obstacle.add_segment(*a, *b);
                edges_of.add(*a, *b);
                // A seam where two rooms' walkmeshes meet without sharing
                // corners has faces on both sides. It is not the ground's
                // edge for `Fields::across`.
                let middle = 0.5 * (*a + *b);
                let side = (*b - *a).perp().normalize_or_zero() * 0.08;
                let seam = [middle + side, middle - side]
                    .iter()
                    .all(|p| walkmesh.covers([p.x, p.y, *z]));
                if !seam {
                    walk_edges.add(*a, *b);
                }
            }
        }
        let mut zones: Vec<Vec<Vec2>> = Vec::new();
        for g in gates {
            match g {
                Gate::Door(at) => gate.add(Vec2::new(at[0], at[1])),
                Gate::Zone(outline) => {
                    let flat: Vec<Vec2> = outline.iter().map(|c| Vec2::new(c[0], c[1])).collect();
                    for i in 0..flat.len() {
                        gate.add_segment(flat[i], flat[(i + 1) % flat.len()]);
                    }
                    zones.push(flat);
                }
            }
        }
        let mut pools = Pools::default();
        for (material, corners) in faces {
            if *material == DRAWN_WATER {
                pools.add(*corners);
            }
        }
        FieldMap {
            water: NearPoints::new(water),
            obstacle: NearPoints::new(obstacle),
            path: NearPoints::new(path),
            walkable: NearPoints::new(walkable),
            gate: NearPoints::new(gate),
            zones,
            pools,
            walkmesh,
            edges_of,
            bare_faces,
            walk_edges,
            walk_faces,
            trunk: NearPoints::new(PointGrid(Default::default())),
        }
    }

    /// The distance from the middle line of the bare ground, on a grid of
    /// `TRACK_CELL_M` over the cells of `points` (`track_field`).
    pub fn track(&self, points: &[Vec2]) -> TrackField {
        let mut field = track_field(points, &self.edges_of, &self.bare_faces);
        field.1 = peak_field(points, &self.walk_edges, &self.walk_faces, true)
            .into_iter()
            .map(|(c, (peak, own))| (c, if own > 0.0 { (peak - own) / peak } else { 1.0 }))
            .collect();
        field
    }

    /// The measures at `at` (game space), on ground as upright as `up`,
    /// with `track` from a `TrackField` that holds its cell.
    pub fn fields_at(&self, at: [f32; 3], up: f32, track: &TrackField) -> Fields {
        let flat = Vec2::new(at[0], at[1]);
        Fields {
            water: self.water.nearest(flat),
            obstacle: self.obstacle.nearest(flat),
            path: self.path.nearest(flat),
            up,
            walk: self.walkable.nearest(flat),
            track: track.at(flat),
            across: track.across_at(flat),
            trunk: self.trunk.nearest(flat),
            gate: if self.zones.iter().any(|z| inside(z, flat)) {
                0.0
            } else {
                self.gate.nearest(flat)
            },
            submerged: self.pools.cover(at),
            over_walk: self.walkmesh.covers(at),
        }
    }

    /// The bare ground's triangles (seen from above) in the grid's cells,
    /// for the log.
    fn bare_triangle_cells(&self) -> usize {
        self.bare_faces.triangles.values().map(Vec::len).sum()
    }
}

/// Tufts or track cells that one task of `on_all_cores` works on at a
/// time.
const FIELDS_A_TASK: usize = 1024;

/// Each shaped tuft's `Fields`, from every room's walkmesh faces (game
/// space, with their materials), as `FieldMap::new` reads them.
/// `trunk_feet` are the feet of the trunks a generator made
/// (`Fields::trunk`).
pub fn place_fields(
    patches: &mut [crate::viewer::GrassPatch],
    faces: &[(u32, [[f32; 3]; 3])],
    surfaces: Option<&collision_odyssey::Surfaces>,
    gates: &[Gate],
    trunk_feet: &[Vec2],
) {
    let clock = std::time::Instant::now();
    let map = FieldMap::new(faces, surfaces, gates).with_trunk_feet(trunk_feet);
    let all: Vec<Vec2> = patches
        .iter()
        .filter_map(|patch| patch.blades.as_ref())
        .flat_map(|blades| blades.tufts.iter())
        .map(|tuft| Vec2::new(tuft.position[0], tuft.position[1]))
        .collect();
    let track = map.track(&all);
    // A test (`KJK_FLORA_LOG`): how the tufts' track values spread.
    if std::env::var_os("KJK_FLORA_LOG").is_some() {
        let mut bins = [0usize; 4];
        for p in &all {
            let t = track.at(*p);
            bins[if t < 0.3 {
                0
            } else if t < 0.9 {
                1
            } else if t < FIELD_REACH_M {
                2
            } else {
                3
            }] += 1;
        }
        let path_triangles = map.bare_triangle_cells();
        bevy::log::info!(
            "grass fields: track under 0.3 m {}, 0.3 to 0.9 m {}, more on bare ground {}, off bare ground {}; {path_triangles} bare triangle cells",
            bins[0],
            bins[1],
            bins[2],
            bins[3]
        );
    }
    for patch in patches.iter_mut() {
        let Some(blades) = patch.blades.as_mut() else {
            continue;
        };
        let tufts = &blades.tufts;
        blades.fields = crate::wall_shape::on_all_cores(tufts.len(), FIELDS_A_TASK, |i| {
            map.fields_at(tufts[i].position, tufts[i].up, &track)
        });
    }
    bevy::log::info!(
        "flora timing: fields of {} tufts {} ms",
        all.len(),
        clock.elapsed().as_millis()
    );
    let submerged: usize = patches
        .iter()
        .filter_map(|patch| patch.blades.as_ref())
        .map(|blades| blades.fields.iter().filter(|f| f.submerged).count())
        .sum();
    bevy::log::info!("grass fields: {submerged} tufts under drawn water are left out");
    let shore: Vec<[f32; 3]> = patches
        .iter()
        .filter_map(|patch| patch.blades.as_ref())
        .flat_map(|blades| blades.tufts.iter().zip(&blades.fields))
        .filter(|(_, fields)| fields.water < 4.0)
        .map(|(tuft, _)| tuft.position)
        .collect();
    if !shore.is_empty() {
        let low = shore.iter().fold([f32::MAX; 3], |a, p| {
            std::array::from_fn(|i| a[i].min(p[i]))
        });
        let high = shore.iter().fold([f32::MIN; 3], |a, p| {
            std::array::from_fn(|i| a[i].max(p[i]))
        });
        bevy::log::info!(
            "grass fields: {} tufts within 4 m of water, from {low:?} to {high:?}",
            shore.len()
        );
        let mut near = shore.clone();
        near.sort_by(|a, b| {
            let d = |p: &[f32; 3]| (p[0] + 110.0).powi(2) + (p[1] + 135.0).powi(2);
            d(a).total_cmp(&d(b))
        });
        let picks: Vec<_> = near.iter().step_by(40).take(8).collect();
        bevy::log::info!("grass fields: shore near the landing {picks:?}");
    }
}

/// Segments and triangles seen from above, by the cells of a 2 m grid they
/// reach: the exact edges and the bare ground of the track (`track_field`).
#[derive(Default)]
#[doc(hidden)]
pub struct SegmentGrid {
    segments: std::collections::HashMap<(i32, i32), Vec<(Vec2, Vec2)>>,
    triangles: std::collections::HashMap<(i32, i32), Vec<[Vec2; 3]>>,
}

impl SegmentGrid {
    const CELL_M: f32 = 2.0;

    fn cells(low: Vec2, high: Vec2) -> impl Iterator<Item = (i32, i32)> {
        let c = |v: f32| (v / Self::CELL_M).floor() as i32;
        let (lx, hx, ly, hy) = (c(low.x), c(high.x), c(low.y), c(high.y));
        let big = (hx - lx + 1) * (hy - ly + 1) > 4096;
        (lx..=hx)
            .flat_map(move |x| (ly..=hy).map(move |y| (x, y)))
            .filter(move |_| !big)
    }

    pub fn add(&mut self, a: Vec2, b: Vec2) {
        for cell in Self::cells(a.min(b), a.max(b)) {
            self.segments.entry(cell).or_default().push((a, b));
        }
    }

    pub fn add_triangle(&mut self, t: [Vec2; 3]) {
        for cell in Self::cells(t[0].min(t[1]).min(t[2]), t[0].max(t[1]).max(t[2])) {
            self.triangles.entry(cell).or_default().push(t);
        }
    }

    /// The distance to the nearest segment, at most `most`.
    fn nearest_within(&self, p: Vec2, most: f32) -> f32 {
        let mut best = most;
        for cell in Self::cells(p - Vec2::splat(most), p + Vec2::splat(most)) {
            for (a, b) in self.segments.get(&cell).into_iter().flatten() {
                let ab = *b - *a;
                let t = ((p - *a).dot(ab) / ab.length_squared().max(1e-9)).clamp(0.0, 1.0);
                best = best.min(p.distance(*a + ab * t));
            }
        }
        best
    }

    /// Whether a triangle lies under `p`.
    fn inside(&self, p: Vec2) -> bool {
        let cell = (
            (p.x / Self::CELL_M).floor() as i32,
            (p.y / Self::CELL_M).floor() as i32,
        );
        self.triangles.get(&cell).is_some_and(|list| {
            list.iter().any(|[a, b, c]| {
                let side = |u: Vec2, v: Vec2| (v - u).perp_dot(p - u);
                let (d1, d2, d3) = (side(*a, *b), side(*b, *c), side(*c, *a));
                !((d1 < 0.0 || d2 < 0.0 || d3 < 0.0) && (d1 > 0.0 || d2 > 0.0 || d3 > 0.0))
            })
        })
    }
}

/// The side (metres) of the cells of `TrackField`.
const TRACK_CELL_M: f32 = 0.5;
/// How far (metres) `TrackField` looks for the middle line of bare ground.
const TRACK_REACH_M: f32 = 4.0;

/// Each cell's distance from the middle line of the bare ground (the
/// tufts' `Fields::track`), on a grid of `TRACK_CELL_M` over the cells
/// that hold tufts and those within `TRACK_REACH_M` of them.
/// Its second map is each cell's `Fields::across`, empty when the field was
/// made by `track_field` alone. An empty field reads the far values
/// everywhere.
#[derive(Default)]
pub struct TrackField(
    std::collections::HashMap<(i32, i32), f32>,
    std::collections::HashMap<(i32, i32), f32>,
);

impl TrackField {
    fn cell(p: Vec2) -> (i32, i32) {
        (
            (p.x / TRACK_CELL_M).floor() as i32,
            (p.y / TRACK_CELL_M).floor() as i32,
        )
    }

    pub fn at(&self, p: Vec2) -> f32 {
        self.0.get(&Self::cell(p)).copied().unwrap_or(FIELD_REACH_M)
    }

    /// `Fields::across` at `p`.
    pub fn across_at(&self, p: Vec2) -> f32 {
        self.1.get(&Self::cell(p)).copied().unwrap_or(1.0)
    }
}

/// The distance from the middle line of the bare ground at each of
/// `points`' cells. A cell's edge distance is how far it lies from the
/// nearest edge of a grass or obstacle face or the walkmesh's open edge
/// (`edges`), or 0 when its middle is not on a bare ground triangle
/// (`bare`). The middle line is where that distance peaks.
/// A cell's track value is the highest edge distance within
/// `TRACK_REACH_M`, less its own: on a corridor of bare ground, the
/// distance to its middle line.
#[doc(hidden)]
pub fn track_field(points: &[Vec2], edges: &SegmentGrid, bare: &SegmentGrid) -> TrackField {
    let field = peak_field(points, edges, bare, false)
        .into_iter()
        .map(|(c, (peak, own))| (c, if own > 0.0 { peak - own } else { FIELD_REACH_M }))
        .collect();
    TrackField(field, Default::default())
}

/// For each of `points`' cells, the highest edge distance within
/// `TRACK_REACH_M` and the cell's own (`track_field`), the own 0 where the
/// cell's middle is not on one of `bare`'s triangles. With `local`, a cell
/// looks for the peak only as far as twice its own edge distance and 0.75 m
/// more (1 to `TRACK_REACH_M`), so on a narrow passage beside a wider one it
/// finds its own passage's middle line (`Fields::across`).
fn peak_field(
    points: &[Vec2],
    edges: &SegmentGrid,
    bare: &SegmentGrid,
    local: bool,
) -> std::collections::HashMap<(i32, i32), (f32, f32)> {
    let reach = (TRACK_REACH_M / TRACK_CELL_M).ceil() as i32;
    use bevy::platform::collections::{HashMap, HashSet};
    let mut wanted: HashSet<(i32, i32)> = Default::default();
    for p in points {
        wanted.insert(TrackField::cell(*p));
    }
    // The square around each wanted cell, one axis after the other.
    let mut columns: HashSet<(i32, i32)> = Default::default();
    for &(x, y) in &wanted {
        columns.extend((-reach..=reach).map(|dy| (x, y + dy)));
    }
    let mut around: HashSet<(i32, i32)> = Default::default();
    for &(x, y) in &columns {
        around.extend((-reach..=reach).map(|dx| (x + dx, y)));
    }
    let middle = |c: (i32, i32)| {
        Vec2::new(
            (c.0 as f32 + 0.5) * TRACK_CELL_M,
            (c.1 as f32 + 0.5) * TRACK_CELL_M,
        )
    };
    // Each cell's value depends on that cell alone, so the cells are worked
    // on every core.
    let around: Vec<(i32, i32)> = around.into_iter().collect();
    let edge: HashMap<(i32, i32), f32> =
        crate::wall_shape::on_all_cores(around.len(), FIELDS_A_TASK, |i| {
            let c = around[i];
            let p = middle(c);
            let e = if bare.inside(p) {
                edges.nearest_within(p, TRACK_REACH_M + 0.5)
            } else {
                0.0
            };
            (c, e)
        })
        .into_iter()
        .collect();
    let wanted: Vec<(i32, i32)> = wanted.into_iter().collect();
    crate::wall_shape::on_all_cores(wanted.len(), FIELDS_A_TASK, |i| {
        let (x, y) = wanted[i];
        let own = edge.get(&(x, y)).copied().unwrap_or(0.0);
        if own <= 0.0 {
            return ((x, y), (0.0, 0.0));
        }
        let mut peak = own;
        let most = if local {
            (2.0 * own + 0.75).clamp(1.0, TRACK_REACH_M)
        } else {
            TRACK_REACH_M
        };
        for dx in -reach..=reach {
            for dy in -reach..=reach {
                if ((dx * dx + dy * dy) as f32) * TRACK_CELL_M * TRACK_CELL_M > most * most {
                    continue;
                }
                if let Some(e) = edge.get(&(x + dx, y + dy)) {
                    peak = peak.max(*e);
                }
            }
        }
        ((x, y), (peak, own))
    })
    .into_iter()
    .collect()
}

/// Grass covers the ground every metre from `from` to `to` (one gap of a
/// metre allowed), and the ground never rises a metre above the line
/// between them.
fn clear_line(floor: &std::collections::HashMap<(i32, i32), f32>, from: Vec3, to: Vec3) -> bool {
    let steps = (from.truncate().distance(to.truncate()).ceil() as usize).max(1);
    let mut gaps = 0;
    for i in 1..steps {
        let p = from.lerp(to, i as f32 / steps as f32);
        let near = (-1..=1)
            .flat_map(|dx| (-1..=1).map(move |dy| (dx, dy)))
            .filter_map(|(dx, dy)| floor.get(&(p.x.floor() as i32 + dx, p.y.floor() as i32 + dy)))
            .copied()
            .fold(f32::MIN, f32::max);
        if near == f32::MIN {
            gaps += 1;
        } else if near > p.z + 1.0 {
            return false;
        }
    }
    gaps <= 1
}

/// A medium layer tuft for `log_showcase`: its point, kind and light rank.
type ShowTuft = ([f32; 3], u8, f32);

/// A test (`KJK_GRASS_SHOWCASE`): log, for each part of the flora, the
/// place where it shows best and a camera that looks at it, as photo
/// mode's `photo on` takes it (x y z pitch yaw, pitch down above 0, yaw 0
/// along x). `medium` holds the medium layer's tufts (point, kind, light
/// rank); `ground` every tuft's point, where a camera may stand.
/// `medium`'s kinds are the cells of the plants on the flora sheet that
/// Dxun's file lists.
pub fn log_showcase(area: &str, medium: &[([f32; 3], u8, f32)], ground: &[[f32; 3]]) {
    const BROAD: u8 = 3;
    const FLOWERS: u8 = 4;
    const PURPLE: u8 = 8;
    const REEDS: u8 = 10;
    const BLUE_FERN: u8 = 11;
    const LILAC: u8 = 12;
    const BANK: u8 = 13;
    const CELL: f32 = 3.0;
    let cell = |p: [f32; 3]| ((p[0] / CELL).floor() as i32, (p[1] / CELL).floor() as i32);
    let mut grid: std::collections::HashMap<(i32, i32), Vec<ShowTuft>> = Default::default();
    for t in medium {
        grid.entry(cell(t.0)).or_default().push(*t);
    }
    let around = |c: (i32, i32)| -> Vec<([f32; 3], u8, f32)> {
        (-1..=1)
            .flat_map(|dx| (-1..=1).map(move |dy| (c.0 + dx, c.1 + dy)))
            .filter_map(|k| grid.get(&k))
            .flatten()
            .copied()
            .collect()
    };
    type Score = fn(&[([f32; 3], u8, f32)]) -> f32;
    let shows: [(&str, Score); 6] = [
        ("blue-ferns", |l| {
            l.iter().filter(|t| t.1 == BLUE_FERN).count() as f32
        }),
        ("lilac", |l| {
            l.iter().filter(|t| t.1 == LILAC).count() as f32
        }),
        ("broad-shade", |l| {
            l.iter()
                .filter(|t| (t.1 == BROAD || t.1 == PURPLE) && t.2 < 0.35)
                .count() as f32
        }),
        ("flowers-sun", |l| {
            l.iter().filter(|t| t.1 == FLOWERS && t.2 > 0.5).count() as f32
        }),
        ("shore", |l| {
            l.iter().filter(|t| t.1 == REEDS || t.1 == BANK).count() as f32
        }),
        ("blend", |l| {
            let mut kinds: Vec<u8> = l.iter().map(|t| t.1).collect();
            kinds.sort_unstable();
            kinds.dedup();
            let n = l.len().max(1) as f32;
            kinds
                .iter()
                .map(|k| (l.iter().filter(|t| t.1 == *k).count() as f32 / n).min(0.25))
                .sum::<f32>()
                * n.sqrt()
        }),
    ];
    // The ground's height on a 1 m grid, where grass grows.
    let mut floor: std::collections::HashMap<(i32, i32), f32> = Default::default();
    for p in ground {
        floor.insert((p[0].floor() as i32, p[1].floor() as i32), p[2]);
    }
    let mut used: Vec<Vec3> = Vec::new();
    for (name, score) in shows {
        let mut ranked: Vec<_> = grid
            .keys()
            .map(|c| around(*c))
            .filter(|l| !l.is_empty())
            .collect();
        ranked.sort_by(|a, b| score(b).total_cmp(&score(a)));
        let mut places: Vec<(Vec3, f32)> = Vec::new();
        for list in ranked {
            let centre = list
                .iter()
                .fold(Vec3::ZERO, |a, t| a + Vec3::from_array(t.0))
                / list.len() as f32;
            if used
                .iter()
                .chain(places.iter().map(|p| &p.0))
                .all(|u| u.distance(centre) > 12.0)
            {
                places.push((centre, score(&list)));
            }
            if places.len() == 4 {
                break;
            }
        }
        for (place, (centre, worth)) in places.into_iter().enumerate() {
            used.push(centre);
            let crowd = |p: Vec3| grid.get(&cell(p.to_array())).map_or(0, Vec::len);
            // Stand 6 to 9 metres off, on open ground at about the same
            // height, seen from two opposite sides.
            let mut stands: Vec<Vec3> = ground
                .iter()
                .map(|p| Vec3::from_array(*p))
                .filter(|p| {
                    let d = (p.truncate() - centre.truncate()).length();
                    (6.0..9.0).contains(&d)
                        && (p.z - centre.z).abs() < 2.0
                        && clear_line(&floor, *p, centre)
                })
                .collect();
            stands.sort_by_key(|p| crowd(*p));
            let Some(first) = stands.first().copied() else {
                continue;
            };
            let way = (first - centre).truncate();
            let second = stands
                .iter()
                .copied()
                .find(|p| (*p - centre).truncate().dot(way) < 0.0);
            for (side, stand) in [Some(first), second].into_iter().flatten().enumerate() {
                for (view, up, back) in [("eye", 1.7, 0.0), ("third", 2.8, 2.5)] {
                    let flat = (centre - stand).truncate().normalize_or_zero();
                    let eye = stand - (flat * back).extend(0.0) + Vec3::Z * up;
                    let look = centre + Vec3::Z * 0.4 - eye;
                    let yaw = look.y.atan2(look.x).to_degrees();
                    let pitch = (-look.z).atan2(look.truncate().length()).to_degrees();
                    bevy::log::info!(
                        "grass showcase {area} {name}-{place}{side}-{view}: {:.1} {:.1} {:.1} {:.0} {:.0} (score {worth:.0})",
                        eye.x,
                        eye.y,
                        eye.z,
                        pitch,
                        yaw
                    );
                }
            }
        }
    }
}

/// The floor's colour under the flora's pieces (`flora::Kind::floor`): each
/// texture drawn on the floor shrunk to `FLOOR_GRID` cells a side, each
/// the mean of its texels, as a low mip level holds it, so a piece takes
/// the floor's colour about it and not one texel's.
#[derive(Default)]
pub struct FloorColours(std::collections::HashMap<String, Option<Vec<Vec3>>>);

/// The cells a side of `FloorColours`' shrunk textures.
const FLOOR_GRID: usize = 16;

impl FloorColours {
    /// The colour of texture `name` (of `textures`) about `uv`, in stored
    /// values, with alpha 1; alpha 0 when it is not known.
    pub fn at(
        &mut self,
        textures: &std::collections::BTreeMap<String, TextureIr>,
        name: &str,
        uv: [f32; 2],
    ) -> [f32; 4] {
        let grid = self.0.entry(name.to_string()).or_insert_with(|| {
            let texture = textures.get(name)?;
            let rgba = rgba_of(texture)?;
            let (w, h) = (texture.width as usize, texture.height as usize);
            if w == 0 || h == 0 {
                return None;
            }
            let mut cells = vec![(Vec3::ZERO, 0.0f32); FLOOR_GRID * FLOOR_GRID];
            for y in 0..h {
                for x in 0..w {
                    let p = rgba.get((y * w + x) * 4..(y * w + x) * 4 + 3)?;
                    let cell = (y * FLOOR_GRID / h) * FLOOR_GRID + x * FLOOR_GRID / w;
                    cells[cell].0 +=
                        Vec3::new(f32::from(p[0]), f32::from(p[1]), f32::from(p[2])) / 255.0;
                    cells[cell].1 += 1.0;
                }
            }
            Some(
                cells
                    .into_iter()
                    .map(|(sum, count)| sum / count.max(1.0))
                    .collect(),
            )
        });
        let Some(grid) = grid else {
            return [0.0; 4];
        };
        // Bilinear between the cells' middles, wrapping as the texture does.
        let n = FLOOR_GRID as f32;
        let fx = (uv[0].rem_euclid(1.0)) * n - 0.5;
        let fy = (uv[1].rem_euclid(1.0)) * n - 0.5;
        let (x0, y0) = (fx.floor(), fy.floor());
        let (tx, ty) = (fx - x0, fy - y0);
        let cell = |x: f32, y: f32| {
            let x = (x as i32).rem_euclid(FLOOR_GRID as i32) as usize;
            let y = (y as i32).rem_euclid(FLOOR_GRID as i32) as usize;
            grid[y * FLOOR_GRID + x]
        };
        let top = cell(x0, y0).lerp(cell(x0 + 1.0, y0), tx);
        let bottom = cell(x0, y0 + 1.0).lerp(cell(x0 + 1.0, y0 + 1.0), tx);
        let c = top.lerp(bottom, ty);
        [c.x, c.y, c.z, 1.0]
    }
}

/// A lightmap whose light is read at many points (`LightMap::at`).
pub struct LightMap<'a> {
    map: &'a TextureIr,
    /// Its first level as RGBA8, unless it holds half floats.
    rgba: Option<Vec<u8>>,
}

impl<'a> LightMap<'a> {
    pub fn new(map: &'a TextureIr) -> LightMap<'a> {
        let half = map.encoding == Encoding::Rgba16Float;
        LightMap {
            map,
            rgba: if half { None } else { rgba_of(map) },
        }
    }

    /// The light a lightmap holds at `uv` (its first level, the nearest texel),
    /// as a brightness.
    pub fn at(&self, uv: [f32; 2]) -> Option<f32> {
        let map = self.map;
        let (w, h) = (map.width as usize, map.height as usize);
        let x = ((uv[0].fract() + 1.0).fract() * w as f32) as usize % w.max(1);
        let y = ((uv[1].fract() + 1.0).fract() * h as f32) as usize % h.max(1);
        let i = y * w + x;
        let rgb = match map.encoding {
            Encoding::Rgba16Float => {
                let level = map.mips.first()?;
                let half = |k: usize| {
                    let b = level.get(i * 8 + k * 2..i * 8 + k * 2 + 2)?;
                    Some(half_to_f32(u16::from_le_bytes([b[0], b[1]])))
                };
                Vec3::new(half(0)?, half(1)?, half(2)?)
            }
            _ => {
                let rgba = self.rgba.as_ref()?;
                let p = rgba.get(i * 4..i * 4 + 3)?;
                Vec3::new(f32::from(p[0]), f32::from(p[1]), f32::from(p[2])) / 255.0
            }
        };
        Some(rgb.dot(Vec3::new(0.299, 0.587, 0.114)))
    }
}

fn half_to_f32(h: u16) -> f32 {
    let sign = if h & 0x8000 != 0 { -1.0 } else { 1.0 };
    let exp = (h >> 10) & 0x1f;
    let man = f32::from(h & 0x3ff);
    sign * match exp {
        0 => man * 2f32.powi(-24),
        31 => f32::INFINITY,
        e => (1.0 + man / 1024.0) * 2f32.powi(i32::from(e) - 15),
    }
}

/// `values` as ranks from 0 to 1 among themselves, and `values` from the
/// lowest to the highest.
pub fn ranked(values: &[f32]) -> (Vec<f32>, Vec<f32>) {
    let mut order: Vec<(f32, usize)> = values.iter().copied().zip(0..).collect();
    order.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    let mut out = vec![0.5; values.len()];
    let last = values.len().saturating_sub(1).max(1) as f32;
    for (rank, (_, index)) in order.iter().enumerate() {
        out[*index] = rank as f32 / last;
    }
    (out, order.into_iter().map(|(value, _)| value).collect())
}

#[cfg(test)]
mod field_tests {
    use super::*;

    /// Numbers from 0 to 1, the same on each run.
    fn numbers() -> impl FnMut() -> f32 {
        let mut state = 0x2545_f491_4f6c_dd1d_u64;
        move || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state >> 40) as f32 / (1u64 << 24) as f32
        }
    }

    #[test]
    fn near_points_give_the_distances_of_the_whole_search() {
        let mut next = numbers();
        // From crowded to nearly empty ground, and with nothing on it.
        for (count, side) in [(3000, 60.0), (40, 90.0), (3, 200.0), (1, 5.0), (0, 1.0)] {
            let mut grid = PointGrid(Default::default());
            for _ in 0..count {
                let at = Vec2::new(next(), next()) * side - Vec2::splat(side * 0.4);
                // Some stand exactly on the edge of a cell.
                grid.add(if next() < 0.2 { at.round() } else { at });
            }
            let whole = PointGrid(grid.0.clone());
            let near = NearPoints::new(grid);
            assert!(near.spread.is_none());
            for _ in 0..20_000 {
                let at = Vec2::new(next(), next()) * (side + 60.0) - Vec2::splat(side * 0.4 + 30.0);
                let at = if next() < 0.2 { at.round() } else { at };
                assert_eq!(
                    near.nearest(at).to_bits(),
                    whole.nearest_within(at, FIELD_REACH_M).to_bits(),
                    "{count} points, at {at}"
                );
            }
        }
    }

    #[test]
    fn points_too_far_apart_to_lay_out_are_still_found() {
        let mut grid = PointGrid(Default::default());
        grid.add(Vec2::new(-1.0e6, 0.0));
        grid.add(Vec2::new(1.0e6, 1.0e6));
        let near = NearPoints::new(grid);
        assert!(near.spread.is_some());
        assert_eq!(near.nearest(Vec2::new(-1.0e6, 3.0)), 3.0);
        assert_eq!(near.nearest(Vec2::ZERO), FIELD_REACH_M);
    }

    #[test]
    fn pools_cover_what_the_list_of_their_triangles_covers() {
        let mut next = numbers();
        let mut triangles = Vec::new();
        for at in 0..200 {
            let size = if at < 3 { 400.0 } else { 9.0 };
            let middle = [next() * 80.0 - 40.0, next() * 80.0 - 40.0];
            triangles.push([(); 3].map(|()| {
                [
                    middle[0] + (next() - 0.5) * size,
                    middle[1] + (next() - 0.5) * size,
                    next() * 2.0,
                ]
            }));
        }
        let mut pools = Pools::default();
        for t in &triangles {
            pools.add(*t);
        }
        assert!(!pools.wide.is_empty() && !pools.cells.is_empty());
        let mut under = 0;
        for _ in 0..20_000 {
            let p = [
                next() * 100.0 - 50.0,
                next() * 100.0 - 50.0,
                next() * 4.0 - 1.0,
            ];
            assert_eq!(pools.cover(p), under_water(&triangles, p), "at {p:?}");
            under += usize::from(pools.cover(p));
        }
        assert!((1000..19_000).contains(&under));
    }

    #[test]
    fn equal_values_are_ranked_in_their_order() {
        assert_eq!(
            ranked(&[0.5, 0.1, 0.5, 0.1, 0.9]).0,
            [0.5, 0.0, 0.75, 0.25, 1.0]
        );
    }
}
