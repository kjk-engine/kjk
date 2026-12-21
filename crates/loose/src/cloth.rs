//! Cloth sheets: the real mesh of a robe's skirt moved by the solver, for
//! step 2 of `docs/research/2026-11-28-loose-parts-v2-plan.md`.
//!
//! A KOTOR robe skirt is a closed shell, with an outer and an inner side
//! joined at the hem. Simulated whole, the shell bunches like a bag, and
//! its two sides tangle. Only the outer side is simulated here. Its
//! vertices that share a place, such as the two sides of a seam in the
//! texture, are welded into one particle. Every other vertex of the robe
//! follows the outer side: the inner side, and loose panels such as a
//! front flap. Each one keeps its place over the outer triangle nearest to
//! it at rest. A vertex nearer a pinned part of the outer side than to the
//! sheet is drawn by its skin, as that part is. Its nearest triangle of the
//! sheet can be several centimetres away, and the vertex then swings with
//! that triangle's turn. Every robe vertex drawn by its skin, and every
//! pinned particle, is kept out of the thighs, so that a raised thigh does
//! not sink into the robe's waist.
//!
//! A KOTOR 1 Jedi robe has no robe bones. Its skirt is a piece of the legs
//! mesh, skinned to the thighs and the shins like trousers
//! (`Sheet::hangs`). Each of its vertices hangs from the anchor by a
//! share of its weight on the legs, as a robe bone held at rest would
//! carry it, and keeps the rest on the legs. The robe's sides hug the legs
//! and stay with them, and its middle hangs between them.
//!
//! - [`Sheet`] is one skinned mesh of a body, as the cloth reads it.
//! - [`Pattern`] is made once per body model from its sheets, and every
//!   body that wears the model shares it.
//! - [`Cloth`] is one body's cloth between frames. [`Cloth::step`] reads
//!   each node's animated frame and moves the particles.
//!   [`Cloth::drawn_of`] gives each drawn vertex's place and normal in the
//!   world.
//!
//! The cloth steps the way the strand solver does (`Solver`). Each frame
//! takes `ceil(seconds * rate)` substeps that share its time evenly. The
//! particles are solved in the anchor's space and feel its movement through
//! the world by `Fabric::inertia`. Each substep makes one pass over the
//! edges' lengths and the bends across them, then limits each particle's
//! move, its stretch, its tether and its distance from its skinned place.
//! The cloth then keeps out of itself, and last out of the body, so no
//! particle ends a substep inside a capsule. A contact keeps none of its
//! push as speed, and its friction works against the moving surface
//! (`body::respond`).
//!
//! The rate follows the body (`Cloth::paced`). A limb in a flip moves
//! several centimetres in 1/240 s, and the cloth needs every one of those
//! substeps to keep out of it. A body that walks or stands moves a few
//! millimetres, and the collisions hold with a half or a quarter of the
//! substeps. Such a substep makes two or four passes over the edges and the
//! bends, so the cloth stays as stiff as it is at the full rate. The cloth
//! keeps out of itself at most `SELF_RATE` times a second, which is on
//! every second substep at the full rate.
//!
//! The cloth keeps out of itself with each free particle against the
//! sheet's triangles near it, on the side the particle was on when the
//! substep started. A push out of a capsule, or a fast fold, can still take
//! a particle through the cloth, and that side then keeps it on the wrong
//! side. So `TANGLE_RATE` times a second, every crossing of the sheet through
//! itself is found (`Cloth::find_tangles`). Its particles stop keeping each
//! other out, so the crossing can come undone. Where the garment keeps its
//! edges apart (`Values::edge_separation`), the edges also keep `Fabric::fold`
//! apart. A pull of the crossed particles toward their skinned places used to
//! undo crossings too. The crossings are found once a frame, so it switched
//! on and off at the frame rate and shook the cloth.

use std::collections::HashMap;
use std::sync::Arc;

use glam::{Mat3, Mat4, Quat, Vec3, Vec3A, Vec4};
use ragdoll::closest_on_segment;

use crate::air::{Air, Gusts, Puff};
use crate::body::{
    Body, Capsule, Collision, Contact, INSIDE_MARGIN, Resting, SMALLEST, Touched, axis_share,
    closest_between, contacts, respond,
};
use crate::profile::{self, Class, Garment, Override, PartRow, Role, Values, Worn};
use crate::solver::{
    Before, FLOOR_MARGIN, FRICTION, aerodynamic, backstop, blend, floor_plane, limited, out_along,
    pushed_out, schedule, walk,
};
use crate::{Frame, Settings, Skeleton};

mod fours;

/// One skinned mesh of a body, in its own space at rest.
#[derive(Debug, Clone, Default)]
pub struct Sheet {
    /// The mesh's name, for the profile's print (`Pattern::profile`).
    pub name: String,
    pub positions: Vec<Vec3>,
    pub normals: Vec<Vec3>,
    pub triangles: Vec<[u32; 3]>,
    /// The skeleton node of each of the skin's bones.
    pub joints: Vec<usize>,
    /// Takes the mesh's vertices into each bone's space at rest.
    pub inverse_binds: Vec<Mat4>,
    /// Each vertex's four bones, as indices into `joints`, and their
    /// weights.
    pub skin: Vec<[(u16, f32); 4]>,
    /// For a skirt that is part of the legs mesh, as on KOTOR 1's Jedi
    /// robes: for each vertex of the skirt, the share of its weight on the
    /// legs that hangs from the anchor as it rests, as a robe bone held at
    /// rest carries it. The rest stays on the legs. `None` for a vertex
    /// that is not the skirt's. Empty for a skirt that has its own bones.
    pub hangs: Vec<Option<f32>>,
}

/// How the cloth moves.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Fabric {
    /// The compliance of each edge's length (metres per newton).
    pub stretch: f32,
    /// The most an edge may grow, as a share of its rest length.
    pub most_stretch: f32,
    /// The compliance of the fold between two triangles that share an
    /// edge, against the fold they have at rest (radians squared per
    /// joule), before it is divided by the pair's `Hinge::shape`.
    pub bend: f32,
    /// The share of its speed that a particle loses each second.
    pub damping: f32,
    /// The share of the speed along each edge, of one end against the
    /// other, that the edge takes away each second.
    pub edge_damping: f32,
    /// The share of the anchor's movement through the world that a
    /// particle feels, as `Point::inertia`.
    pub inertia: f32,
    /// The drag of still air on the cloth's face (per metre), as
    /// `Point::aero`.
    pub aero: f32,
    /// How far a particle keeps from a capsule's surface and from the floor
    /// (metres).
    pub thickness: f32,
    /// How far two layers of the cloth keep apart (metres).
    pub fold: f32,
    /// The friction of the cloth against itself, as `FRICTION` against the
    /// body.
    pub self_friction: f32,
    /// The compliance of the pull that undoes a crossing of the cloth
    /// through itself, and of the pull of a particle on the far side of a
    /// thigh back to its own side (metres per newton). A particle of a
    /// crossing also passes through the cloth's other tangled particles,
    /// so that the crossing can come undone.
    pub untangle: f32,
    /// How much of the air's speed along the cloth's face the drag takes,
    /// against the drag across it. A robe that hangs straight while the
    /// body falls meets the air along its face, so this share decides how
    /// much it lifts.
    pub along: f32,
}

impl Default for Fabric {
    fn default() -> Fabric {
        Fabric {
            stretch: 0.0,
            most_stretch: 0.1,
            bend: 4.5e-2,
            damping: 0.5,
            edge_damping: 30.0,
            inertia: 1.0,
            aero: 1.05,
            thickness: 0.02,
            fold: 0.012,
            self_friction: 0.3,
            untangle: 3e-5,
            along: 0.25,
        }
    }
}

impl Fabric {
    /// Applies the comma-separated `name=value` overrides in `spec` to `self`.
    /// Returns the modified `Fabric` and any unknown `name=value` tokens.
    pub fn apply_spec(mut self, spec: &str) -> (Fabric, Vec<String>) {
        let mut unknown = Vec::new();
        for pair in spec.split(',').filter(|pair| !pair.trim().is_empty()) {
            let parsed = pair
                .split_once('=')
                .and_then(|(name, value)| Some((name.trim(), value.trim().parse::<f32>().ok()?)));
            let field = parsed.and_then(|(name, value)| {
                let field = match name {
                    "stretch" => &mut self.stretch,
                    "most_stretch" => &mut self.most_stretch,
                    "bend" => &mut self.bend,
                    "damping" => &mut self.damping,
                    "edge_damping" => &mut self.edge_damping,
                    "inertia" => &mut self.inertia,
                    "aero" => &mut self.aero,
                    "thickness" => &mut self.thickness,
                    "fold" => &mut self.fold,
                    "self_friction" => &mut self.self_friction,
                    "untangle" => &mut self.untangle,
                    "along" => &mut self.along,
                    _ => return None,
                };
                Some((field, value))
            });
            match field {
                Some((field, value)) => *field = value,
                None => unknown.push(pair.to_string()),
            }
        }
        (self, unknown)
    }

    /// The defaults with the values that `spec` names changed, as
    /// `bend=1e-1,damping=2`. It is a tuning aid. Returns the names it
    /// does not know.
    pub fn with(spec: &str) -> (Fabric, Vec<String>) {
        Fabric::default().apply_spec(spec)
    }
}

/// A skin weight on the skirt's bones of at least this makes a vertex part
/// of the skirt.
const SKIRT_WEIGHT: f32 = 0.25;
/// A skin weight on the trunk of at least this pins a vertex.
const PINNED_WEIGHT: f32 = 0.5;
/// A skin weight on the legs above this frees a vertex. It is above zero so
/// that noise in a model's weights does not free a waistband.
const LEG_WEIGHT: f32 = 0.01;
/// Vertices closer than this at rest share a particle (metres).
const WELD: f32 = 1e-4;

/// A distance kept between two particles.
#[derive(Debug, Clone, Copy)]
struct Pair {
    a: u32,
    b: u32,
    rest: f32,
}

/// Two triangles that share the edge from `a` to `b`, with their other
/// corners `c` and `d`. The cloth keeps the signed angle of their fold
/// (`fold_of`) near the angle it has at rest, so a fold and its mirror
/// image differ.
#[derive(Debug, Clone, Copy)]
struct Hinge {
    corners: [u32; 4],
    rest: f32,
    /// How much stiffer than `Fabric::bend` the pair is, so that the cloth
    /// bends the same however finely it is cut.
    shape: f32,
    /// The damping coefficient of the fold (seconds): the most
    /// `Values::fold_damping` among its corners that hang from the legs
    /// (`Pattern::hangs`), as XPBD damps a constraint (Macklin and others,
    /// "XPBD", 2016).
    damping: f32,
}

/// A triangle whose area, doubled, is less than this share of a side's
/// length squared is too thin to say which way it faces.
const THIN: f32 = 1e-3;

/// A drawn vertex that is not a particle. It keeps its place over one
/// triangle of the sheet: at `shares` of its corners, then `offset` in the
/// frame of the sheet there (`follower_frame`).
#[derive(Debug, Clone, Copy)]
struct Follower {
    triangle: u32,
    shares: [f32; 3],
    offset: Vec3,
}

/// What places one drawn vertex.
#[derive(Debug, Clone, Copy)]
enum Drawing {
    Particle(u32),
    Follower(Follower),
    /// Drawn by its skin, out of the thighs (`out_of_thighs`). A thigh
    /// that it newly meets, it goes around on the side where the pinned
    /// particle nearest to it at rest went, if any. Both sides of the
    /// robe's waist then go the same way around a thigh.
    Skinned(Thighs, Option<u32>),
}

/// How far a vertex drawn by its skin, or a pinned particle, keeps from the
/// axis of each thigh, as `out_of_thighs` keeps it out of them.
type Thighs = [Option<Contact>; 2];

/// The way out of each thigh that `out_of_thighs` last pushed a place, or
/// `None` once the place is out of that thigh.
type Ways = [Option<Vec3>; 2];

/// One vertex that the cloth draws, with its skin for its normal.
#[derive(Debug, Clone, Copy)]
struct Drawn {
    drawing: Drawing,
    /// Its place and normal in its mesh's space.
    place: Vec3,
    normal: Vec3,
    skin: [(u32, f32); 4],
    /// Its skin on the clips, which differs from `skin` where the skirt
    /// hangs from the legs (`Sheet::hangs`).
    clip_skin: [(u32, f32); 4],
}

/// The skirt of one body model, made once from its meshes.
#[derive(Debug)]
pub struct Pattern {
    anchor: usize,
    parents: Vec<Option<usize>>,
    body: Body,
    collision: Collision,
    /// For each particle, beside its contacts in `collision`: the side of
    /// a thigh's axis it rests on, square to the axis, in the anchor's
    /// space. `None` for the other capsules, and for a particle that rests
    /// past an end of the thigh's axis, where the side says little. A robe
    /// is a tube around the legs, so a thigh never rightly reaches the
    /// other side of its cloth.
    sides: Vec<Vec<Option<Vec3>>>,
    /// Each capsule's axis at rest in the anchor's space, from its first
    /// end to its second.
    axes: Vec<Vec3>,
    /// The skin bones of every sheet, then the bones that carry a legs
    /// skirt from the anchor.
    bones: Vec<Bone>,
    /// Each particle's place in its mesh's space, and its skin.
    places: Vec<Vec3>,
    skins: Vec<[(u32, f32); 4]>,
    /// The inverse mass: 0 for a pinned particle, 1 for a free one.
    weights: Vec<f32>,
    /// Each particle's share of its weight on the legs that hangs from
    /// the anchor (`Sheet::hangs`), or 1 where the sheet gives none.
    hangs: Vec<f32>,
    /// How many particles were pinned because their piece of the sheet has
    /// no pinned particle (`pin_unheld_pieces`).
    stranded: usize,
    /// How far each pinned particle keeps from the thighs.
    pinned_thighs: Vec<Thighs>,
    edges: Vec<Pair>,
    active_edges: Vec<ActiveEdge>,
    /// The edges and the folds as `constrain` solves them, four at a time.
    edge_fours: fours::Edges,
    fold_fours: fours::Folds,
    tethers: Vec<Pair>,
    /// The outer side's triangles with a free corner, in particles.
    triangles: Vec<[u32; 3]>,
    /// The lines of the body that the triangles keep off
    /// (`Cloth::keep_off_lines`).
    lines: Vec<Line>,
    drawn: Vec<Drawn>,
    /// Each sheet's first entry in `drawn`, and its drawn vertices in
    /// order.
    drawn_of: Vec<(usize, Vec<u32>)>,
    /// The garments (`profile`), each particle's garment by its index, and
    /// each particle's role. A held particle (`Role::Held`) is still pushed
    /// out of the body after it is placed, so a foot that rises into the
    /// hem pushes it out.
    garments: Vec<Garment>,
    garment: Vec<u16>,
    roles: Vec<Role>,
    /// The held particles (`Role::Held`), and the particles that the body
    /// pushes: the free and the held ones. Both are in rising order.
    held: Vec<u32>,
    pushed: Vec<u32>,
    /// What the substep reads of the garments' values (`Values`), laid out
    /// by particle, edge and triangle when the pattern is made. The substep
    /// reads no garment, so every particle goes through the same steps with
    /// its own numbers. A hinge's fold damping is `Hinge::damping`.
    ///
    /// Each particle's `Values::lift`.
    lifts: Vec<f32>,
    /// How far the floor may drop under each particle to its skinned place:
    /// a stair (`STAIR`) for a particle of a garment with
    /// `Values::floor_follows_skin` that hangs from the legs, and 0 for
    /// every other.
    floor_drops: Vec<f32>,
    /// Each particle's `Values::one_sided_body`.
    one_sided: Vec<bool>,
    /// The free particles of a garment without `Values::self_collision`.
    unpushed: Vec<u32>,
    /// Whether each edge keeps apart from the cloth's other edges: an end
    /// of it is of a garment with `Values::edge_separation`.
    edges_apart: Vec<bool>,
    /// Whether each triangle keeps off the body's lines only on its own
    /// side: all its corners are of a garment with `Values::one_sided_body`.
    faces_one_sided: Vec<bool>,
    /// Free particles (`weights[k] > 0.0`), in rising order.
    free_particles: Vec<u32>,
    /// Mean edge length of `triangles` at rest, for `Grid::fill`.
    mean_edge: f32,
    /// Whether each edge has at least one free endpoint (`weights[a] + weights[b] > 0.0`).
    edge_free: Vec<bool>,
    /// Edges incident to each particle (CSR).
    vertex_edge_starts: Vec<u32>,
    vertex_edges: Vec<u32>,
    /// Number of body capsules.
    cap_count: usize,
    /// Flattened particle capsule contacts + sides (CSR).
    particle_contact_starts: Vec<u32>,
    particle_contacts: Vec<ParticleContact>,
    /// Direct `[particle * cap_count + capsule]` slot into the particle's contact slice, or `u8::MAX`.
    particle_capsule_slot: Vec<u8>,
    /// Maximum squared collision radius per capsule across all particles (for SIMD broad-phase).
    capsule_max_radius_sq: Vec<f32>,
    /// Number of body lines (`lines.len()`).
    line_count: usize,
    /// Flattened face line contacts (CSR).
    face_contact_starts: Vec<u32>,
    face_contacts: Vec<FaceContact>,
    /// Direct `[triangle * line_count + line]` slot into the triangle's face contact slice, or `u8::MAX`.
    face_line_slot: Vec<u8>,
    /// Bitmask of lines present in `face_line_slot` for each triangle (when `line_count <= 64`).
    face_line_mask: Vec<u64>,
    /// Maximum bound per line across all triangles (for SIMD broad-phase).
    line_max_bound: Vec<f32>,
    /// Precomputed edge-against-arm pairs for `keep_edges_off_arms`.
    arm_edge_contacts: Vec<ArmEdgeContact>,
    /// Free particles with at least one thigh `side` contact (for `constrain` untangle).
    thigh_side_particles: Vec<u32>,
    /// Free particles with `hang < 1.0` and their precomputed `reach` (for `limit`).
    hang_limited: Vec<(u32, f32)>,
    /// Conservative bounding radius around the anchor at rest, used to filter
    /// active air puffs before the per-particle aerodynamic loop.
    rest_radius: f32,
    /// Each sheet's mesh name, for the print.
    sheet_names: Vec<String>,
}

#[derive(Debug, Clone, Copy)]
struct ParticleContact {
    capsule: u16,
    flags: u16,
    radius: f32,
    bare: f32,
    max_radius_sq: f32,
    side: Vec3,
}

impl ParticleContact {
    #[inline]
    fn has_side(self) -> bool {
        (self.flags & 1) != 0
    }
    #[inline]
    fn lower_leg(self) -> bool {
        (self.flags & 2) != 0
    }
    #[inline]
    fn has_shape(self) -> bool {
        (self.flags & 4) != 0
    }
}

#[derive(Debug, Clone, Copy)]
struct FaceContact {
    line: u16,
    shaped: bool,
    radius: f32,
    bare: f32,
    max_bound: f32,
}

#[derive(Debug, Clone, Copy)]
struct ActiveEdge {
    a: u32,
    b: u32,
    rest: f32,
    wa: f32,
    wb: f32,
    inv_w_sum: f32,
}

#[derive(Debug, Clone, Copy)]
struct ArmEdgeContact {
    a: u32,
    b: u32,
    capsule: u16,
    radius: f32,
}

/// One bone of a sheet's skin: its node and its inverse bind. A bone can
/// also carry a skirt in a legs mesh (`Sheet::hangs`). Its matrix then
/// blends its own matrix with one that holds the bone's rest place under
/// the anchor (`hung_inverse`). `hung` is the share of the blend that the
/// anchor's matrix takes.
#[derive(Debug, Clone, Copy)]
struct Bone {
    node: usize,
    inverse: Mat4,
    hung: f32,
    hung_inverse: Mat4,
}

impl Bone {
    /// The bone's matrix. `frames` gives each node's frame, in the space
    /// the matrix is wanted in.
    fn matrix(&self, frames: impl Fn(usize) -> Frame, anchor: usize) -> Mat4 {
        let own = matrix_of(frames(self.node)) * self.inverse;
        match self.hung > 0.0 {
            true => {
                own * (1.0 - self.hung) + matrix_of(frames(anchor)) * self.hung_inverse * self.hung
            }
            false => own,
        }
    }
}

/// The highest stair the game steps a body onto (metres), JA's 18 units.
/// A legs skirt's floor drops at most this far under a leg (`collide`).
const STAIR: f32 = 18.0 * 0.0254;

/// A line of the body that the cloth's triangles keep off: a capsule's
/// axis, or the gap between the ends of two capsules of a leg or an arm.
/// Each end is a capsule and which of its two ends.
#[derive(Debug, Clone, Copy)]
struct Line {
    ends: [(usize, usize); 2],
    /// The radius at each end, running straight between them.
    radii: [f32; 2],
    /// The radius without the fit (`Contact::bare`).
    bare: f32,
    /// The capsule that a push off this line touches.
    capsule: usize,
}

impl Line {
    fn at(&self, capsules: &[Capsule]) -> Option<[Vec3; 2]> {
        let end = |(capsule, end): (usize, usize)| Some(capsules.get(capsule)?.ends[end]);
        Some([end(self.ends[0])?, end(self.ends[1])?])
    }
}

/// The shares of the legs' weight that may hang from the anchor
/// (`Sheet::hangs`) are rounded to this many steps, so that few bones
/// carry them.
const HANG_STEPS: f32 = 8.0;

/// Rounds a legs-skirt hang share to the discrete steps used by [`Pattern::new`].
pub fn quantize_hang(share: f32) -> f32 {
    (share.clamp(0.0, 1.0) * HANG_STEPS).round() / HANG_STEPS
}

/// A vertex of a sheet while the pattern is made.
struct Vertex {
    sheet: usize,
    vertex: u32,
    /// In the model's space at rest.
    rest: Vec3,
    /// In its mesh's space.
    place: Vec3,
    skin: [(u32, f32); 4],
    clip_skin: [(u32, f32); 4],
    /// Carried by the skirt's bones.
    skirt: bool,
    /// The share of its weight on the legs that hangs from the anchor
    /// (`Sheet::hangs`), or 1 where the sheet gives none.
    hang: f32,
    /// Part of a skirt in a legs mesh.
    legs_skirt: bool,
    /// The tree of `Pattern::new`'s `trees` whose bones carry the most of
    /// it, if any carries it.
    source: Option<usize>,
    /// Carried by a cape's bones by half or more.
    cape: bool,
    /// Carried by half or more by the bones of a cape or a flap, the
    /// garments that are not a robe skirt.
    loose: bool,
    /// Carried by half or more by the bones of a garment that is not a cape,
    /// or part of a skirt in a legs mesh.
    robe: bool,
    /// Carried by the trunk by half or more, or too little by the skirt,
    /// and hardly by the legs (`LEG_WEIGHT`). A raised thigh then pushes a
    /// vertex that it carries out of the way, and does not drag the skirt
    /// with it.
    pinned: bool,
}

impl Pattern {
    /// The outer side of the garments that the trees `trees` carry, and of
    /// the sheets' skirts in a legs mesh (`Sheet::hangs`), in the meshes
    /// `sheets` of a body whose skeleton rests as `skeleton` says and whose
    /// capsules are `body`. The nodes `hung_from` are those the garments
    /// hang from. A vertex they carry is pinned as the trunk pins one, so a
    /// flap that hangs from a shin is pinned there. It fails when there is
    /// no garment, or when a sheet's lists do not match.
    pub fn new(
        sheets: &[Sheet],
        skeleton: &Skeleton,
        body: &Body,
        (trees, hung_from, overrides): (&[Worn], &[usize], &[Override]),
        fabric: &Fabric,
        settings: &Settings,
    ) -> Result<Pattern, String> {
        let bones_of = |class: Option<Class>| -> Vec<usize> {
            (trees.iter())
                .filter(|tree| class.is_none_or(|class| tree.class == class))
                .flat_map(|tree| tree.bones.iter().copied())
                .collect()
        };
        let garment = bones_of(None);
        let capes = bones_of(Some(Class::Cape));
        let skirts = bones_of(Some(Class::RobeSkirt));
        let (garment, capes, skirts) = (&garment[..], &capes[..], &skirts[..]);
        let nodes = skeleton.parents.len();
        let mut rest = Vec::new();
        walk(&skeleton.parents, &skeleton.rest, &mut rest);
        let leg: Vec<bool> = (0..nodes)
            .map(|node| {
                body.part_of(&skeleton.parents, node)
                    .is_some_and(|part| body.parts[part].leg)
            })
            .collect();
        let mut bones = Vec::new();
        let mut vertices = Vec::new();
        for (index, sheet) in sheets.iter().enumerate() {
            let count = sheet.positions.len();
            if sheet.skin.len() != count
                || sheet.normals.len() != count
                || !(sheet.hangs.is_empty() || sheet.hangs.len() == count)
                || sheet.inverse_binds.len() != sheet.joints.len()
                || sheet.joints.iter().any(|&node| node >= nodes)
            {
                return Err(format!("sheet {index}'s lists do not match"));
            }
            let first = bones.len() as u32;
            bones.extend((sheet.joints.iter().zip(&sheet.inverse_binds)).map(
                |(&node, &inverse)| Bone {
                    node,
                    inverse,
                    hung: 0.0,
                    hung_inverse: Mat4::IDENTITY,
                },
            ));
            let mut hung: HashMap<(u16, u32), u32> = HashMap::new();
            // A flap's bones below its first, the ones that swing it. A
            // sheet that holds a flap, as Revan's belt does, is held on its
            // skin wherever these carry less than `SKIRT_WEIGHT`: the belt's
            // ring, its buckle and the straps down the hips stay on the body,
            // and only the flap that falls from it is cloth.
            let swings = |node: usize| {
                garment.contains(&node)
                    && !capes.contains(&node)
                    && !skirts.contains(&node)
                    && skeleton.parents[node].is_some_and(|parent| garment.contains(&parent))
            };
            let flap = (sheet.skin.iter().flatten()).any(|&(bone, weight)| {
                weight > 0.0
                    && sheet
                        .joints
                        .get(bone as usize)
                        .is_some_and(|&node| swings(node))
            });
            for (vertex, (&place, skin)) in sheet.positions.iter().zip(&sheet.skin).enumerate() {
                let worn = skin.iter().any(|&(bone, weight)| {
                    weight > 0.0
                        && (sheet.joints.get(bone as usize))
                            .is_some_and(|node| garment.contains(node))
                });
                let hangs = sheet.hangs.get(vertex).copied().flatten().filter(|_| !worn);
                let share = hangs.map_or(0.0, quantize_hang);
                let mut held = [(0u32, 0.0f32); 4];
                let mut clip_skin = [(0u32, 0.0f32); 4];
                let (mut on_garment, mut on_trunk, mut on_leg) = (0.0, 0.0, 0.0);
                let (mut on_cape, mut on_skirt, mut on_swing) = (0.0, 0.0, 0.0);
                let mut at = Vec3::ZERO;
                let mut on_tree = vec![0.0f32; trees.len()];
                for ((slot, clip_slot), &(bone, weight)) in
                    held.iter_mut().zip(&mut clip_skin).zip(skin)
                {
                    let Some(&node) = sheet.joints.get(bone as usize) else {
                        continue;
                    };
                    *clip_slot = (first + u32::from(bone), weight);
                    *slot = *clip_slot;
                    if capes.contains(&node) {
                        on_cape += weight;
                    }
                    if skirts.contains(&node) {
                        on_skirt += weight;
                    }
                    if swings(node) {
                        on_swing += weight;
                    }
                    if let Some(tree) = trees.iter().position(|tree| tree.bones.contains(&node)) {
                        on_tree[tree] += weight;
                    }
                    let matrix = matrix_of(rest[node]) * sheet.inverse_binds[bone as usize];
                    at += matrix.transform_point3(place) * weight;
                    if share > 0.0 && leg[node] && weight > 0.0 {
                        let level = (share * HANG_STEPS) as u32;
                        let twin = *hung.entry((bone, level)).or_insert_with(|| {
                            bones.push(Bone {
                                node,
                                inverse: sheet.inverse_binds[bone as usize],
                                hung: share,
                                hung_inverse: matrix_of(rest[skeleton.anchor]).inverse() * matrix,
                            });
                            bones.len() as u32 - 1
                        });
                        *slot = (twin, weight);
                        on_leg += weight;
                    } else if garment.contains(&node) {
                        on_garment += weight;
                    } else if hangs.is_none() && hung_from.contains(&node) {
                        on_trunk += weight;
                    } else if leg[node] {
                        on_leg += weight;
                    } else {
                        on_trunk += weight;
                    }
                }
                vertices.push(Vertex {
                    sheet: index,
                    vertex: vertex as u32,
                    rest: at,
                    place,
                    skin: held,
                    clip_skin,
                    skirt: on_garment > 0.0 || hangs.is_some(),
                    hang: hangs.map_or(1.0, |_| share),
                    legs_skirt: hangs.is_some(),
                    source: (0..trees.len())
                        .filter(|&tree| on_tree[tree] > 0.0)
                        .max_by(|&a, &b| on_tree[a].total_cmp(&on_tree[b])),
                    cape: on_cape >= 0.5,
                    loose: on_garment - on_skirt >= 0.5,
                    robe: on_garment - on_cape >= 0.5 || hangs.is_some(),
                    pinned: (on_leg <= LEG_WEIGHT
                        && (on_trunk >= PINNED_WEIGHT || on_garment < SKIRT_WEIGHT))
                        || (flap && on_swing < SKIRT_WEIGHT && on_cape + on_skirt == 0.0),
                });
            }
        }
        let (welded, count) = weld(&vertices);
        let mut pinned = vec![false; count];
        let mut cape = vec![false; count];
        let mut on_robe = vec![false; count];
        let mut on_loose = vec![false; count];
        let mut at = vec![Vec3::ZERO; count];
        for (vertex, &particle) in vertices.iter().zip(&welded) {
            pinned[particle as usize] |= vertex.pinned;
            cape[particle as usize] |= vertex.cape;
            on_robe[particle as usize] |= vertex.robe;
            on_loose[particle as usize] |= vertex.loose;
            at[particle as usize] = vertex.rest;
        }
        let axis = rest[skeleton.anchor].translation;
        let mut facing = Vec::new();
        let mut outer = Vec::new();
        let mut pinned_outer = Vec::new();
        let mut robe = Vec::new();
        let mut first_vertex = 0;
        for (sheet_index, sheet) in sheets.iter().enumerate() {
            for corners in &sheet.triangles {
                let index = corners.map(|v| first_vertex + v as usize);
                let particles = index.map(|v| welded[v]);
                if particles[0] == particles[1]
                    || particles[1] == particles[2]
                    || particles[0] == particles[2]
                    || !index.iter().any(|&v| vertices[v].skirt)
                {
                    continue;
                }
                robe.push(index);
                let [a, b, c] = particles.map(|p| at[p as usize]);
                let middle = (a + b + c) / 3.0;
                let away = (middle - axis) * Vec3::new(1.0, 1.0, 0.0);
                if (b - a).cross(c - a).dot(away) <= 0.0 {
                    continue;
                }
                facing.push((particles, sheet_index));
            }
            first_vertex += sheet.positions.len();
        }
        let faces_only: Vec<[u32; 3]> = facing.iter().map(|&(particles, _)| particles).collect();
        let stranded = pin_unheld_pieces(&faces_only, &mut pinned);
        pin_hinged_pieces(&faces_only, &at, &mut pinned);
        let mut pinned_faces = Vec::new();
        let mut outer_sheet = Vec::new();
        for (particles, sheet_index) in facing {
            if particles.iter().all(|&p| pinned[p as usize]) {
                pinned_outer.push(particles.map(|p| at[p as usize]));
                pinned_faces.push(particles);
            } else {
                outer.push(particles);
                outer_sheet.push(sheet_index);
            }
        }
        if outer.is_empty() {
            return Err("no vertex is the skirt".into());
        }
        let mut used = vec![false; count];
        for corner in outer.iter().flatten() {
            used[*corner as usize] = true;
        }
        let (owner_tree_of, is_inner_apron) = classify_outer_components(
            &vertices,
            &welded,
            &outer,
            &used,
            (&on_loose, &on_robe, &cape),
        );
        let mut number = vec![u32::MAX; count];
        let mut places = Vec::new();
        let mut skins = Vec::new();
        let mut rest_at = Vec::new();
        let mut hangs = Vec::new();
        let mut garments: Vec<Garment> = Vec::new();
        // Each garment's name, class and inner-apron flag as derived, before a
        // profiles file changes its class.
        let mut derived: Vec<(String, Class, bool)> = Vec::new();
        let mut garment_of = Vec::new();
        for (vertex, &particle) in vertices.iter().zip(&welded) {
            let p = particle as usize;
            if !used[p] || number[p] != u32::MAX {
                continue;
            }
            number[p] = places.len() as u32;
            places.push(vertex.place);
            skins.push(vertex.skin);
            rest_at.push(at[p]);
            hangs.push(vertex.hang);
            let free = on_loose[p] && !vertex.legs_skirt;
            let class = match (vertex.legs_skirt, free, cape[p] && !on_robe[p]) {
                (true, ..) => Class::LegsSkirt,
                (false, true, true) => Class::Cape,
                (false, true, false) => Class::Flap,
                (false, false, _) => Class::RobeSkirt,
            };
            let inner_apron = is_inner_apron[p];
            let source = match inner_apron {
                true => vertex.source.or(owner_tree_of[p]),
                false => vertex.source,
            };
            let name = match (vertex.legs_skirt, source) {
                (true, _) => sheets[vertex.sheet].name.clone(),
                (false, Some(tree)) => trees[tree].name.clone(),
                (false, None) => String::from("body"),
            };
            let index = (derived.iter())
                .position(|(n, c, a)| *n == name && *c == class && *a == inner_apron)
                .unwrap_or_else(|| {
                    derived.push((name.clone(), class, inner_apron));
                    let mut garment = Garment {
                        name,
                        class,
                        values: if inner_apron {
                            class.inner_apron_values()
                        } else {
                            class.values()
                        },
                        set: Vec::new(),
                    };
                    for one in overrides {
                        one.apply(&mut garment, class);
                    }
                    garments.push(garment);
                    garments.len() - 1
                });
            garment_of.push(index as u16);
        }
        let particles = places.len();
        let is_pinned: Vec<bool> = (0..count).filter(|&p| used[p]).map(|p| pinned[p]).collect();
        let triangles: Vec<[u32; 3]> = (outer.iter())
            .map(|corners| corners.map(|p| number[p as usize]))
            .collect();
        let pinned_triangles: Vec<[u32; 3]> = (pinned_faces.iter())
            .filter(|corners| corners.iter().all(|&p| number[p as usize] != u32::MAX))
            .map(|corners| corners.map(|p| number[p as usize]))
            .collect();
        let (edges, mut bends) = edges_and_bends(&triangles, &pinned_triangles, &rest_at);
        let (paths, roots) = paths_from_pins(particles, &edges, &is_pinned);
        let mut weights = vec![0.0; particles];
        let mut along = vec![0.0; particles];
        let mut tethers = Vec::new();
        for particle in 0..particles {
            let (Some(path), Some(root)) = (paths[particle], roots[particle]) else {
                continue;
            };
            if is_pinned[particle] {
                continue;
            }
            weights[particle] = 1.0;
            along[particle] = path;
            tethers.push(Pair {
                a: root as u32,
                b: particle as u32,
                rest: path * (1.0 + settings.tether_slack),
            });
        }
        // A particle of a legs skirt that does not hang at all has a reach of
        // 0, so the reach put it back on its skinned place after the edges and
        // the bends had moved it. It took half of each of their corrections
        // and the other particle never got the rest, so they fought every
        // substep. It is pinned.
        let mut held = vec![false; particles];
        for ((w, &hang), held) in weights.iter_mut().zip(&hangs).zip(&mut held) {
            if *w > 0.0 && hang == 0.0 {
                *w = 0.0;
                *held = true;
            }
        }
        let roles: Vec<Role> = (weights.iter().zip(&held))
            .map(|(&w, &held)| match (w > 0.0, held) {
                (true, _) => Role::Free,
                (false, true) => Role::Held,
                (false, false) => Role::Pinned,
            })
            .collect();
        let with_role = |wanted: &[Role]| -> Vec<u32> {
            (0..particles as u32)
                .filter(|&k| wanted.contains(&roles[k as usize]))
                .collect()
        };
        let (held_list, pushed) = (
            with_role(&[Role::Held]),
            with_role(&[Role::Free, Role::Held]),
        );
        let values = |particle: usize| &garments[usize::from(garment_of[particle])].values;
        const WAIST_STIFF: f32 = 3.5;
        const WAIST_BLEND: f32 = 0.28;
        for hinge in &mut bends {
            hinge.damping = (hinge.corners.iter())
                .filter(|&&k| hangs[k as usize] < 1.0)
                .map(|&k| values(k as usize).fold_damping)
                .fold(0.0, f32::max);
            let taper = hinge
                .corners
                .iter()
                .all(|&k| !values(k as usize).drawn_limbs && values(k as usize).reach == 0.0);
            if taper {
                let d = 0.5 * (along[hinge.corners[0] as usize] + along[hinge.corners[1] as usize]);
                let t = (d / WAIST_BLEND).clamp(0.0, 1.0);
                let s = 1.0 - t * t * (3.0 - 2.0 * t);
                hinge.shape *= 1.0 + (WAIST_STIFF - 1.0) * s;
            }
        }
        let lifts = (0..particles).map(|k| values(k).lift).collect();
        let floor_drops = (0..particles)
            .map(|k| match values(k).floor_follows_skin && hangs[k] < 1.0 {
                true => STAIR,
                false => 0.0,
            })
            .collect();
        let one_sided: Vec<bool> = (0..particles).map(|k| values(k).one_sided_body).collect();
        let unpushed = (0..particles)
            .filter(|&k| !values(k).self_collision && weights[k] > 0.0)
            .map(|k| k as u32)
            .collect();
        let ends = |edge: &Pair| [edge.a as usize, edge.b as usize];
        let edges_apart = (edges.iter())
            .map(|edge| ends(edge).iter().any(|&k| values(k).edge_separation))
            .collect();
        let arm_edges: Vec<u32> = (edges.iter().enumerate())
            .filter(|(_, edge)| {
                let [a, b] = ends(edge);
                values(a).drawn_limbs && values(b).drawn_limbs && weights[a] + weights[b] != 0.0
            })
            .map(|(index, _)| index as u32)
            .collect();
        let faces_one_sided = (triangles.iter())
            .map(|corners| corners.iter().all(|&k| one_sided[k as usize]))
            .collect();
        let mut posed = Vec::new();
        body.pose(|node| rest[node], &mut posed);
        let resting: Vec<Resting> = (0..particles)
            .map(|particle| Resting {
                thickness: fabric.thickness,
                at: rest_at[particle],
                parent_at: None,
                pinned: weights[particle] == 0.0 && !held[particle],
                cape: values(particle).drawn_limbs,
            })
            .collect();
        let collision = contacts(&resting, body, &posed);
        let to_anchor = rest[skeleton.anchor].rotation.inverse();
        let axes: Vec<Vec3> = (posed.iter())
            .map(|capsule| to_anchor * (capsule.ends[1] - capsule.ends[0]).normalize_or_zero())
            .collect();
        let sides: Vec<Vec<Option<Vec3>>> = (collision.contacts.iter().zip(&rest_at))
            .map(|(contacts, &at)| {
                (contacts.iter())
                    .map(|contact| {
                        let thigh =
                            body.parts[contact.capsule].leg && !body.lower_leg(contact.capsule);
                        if !thigh {
                            return None;
                        }
                        let capsule = &posed[contact.capsule];
                        let share = axis_share(at, capsule);
                        if share <= 0.0 || share >= 1.0 {
                            return None;
                        }
                        let off = to_anchor
                            * (at - closest_on_segment(at, capsule.ends[0], capsule.ends[1]));
                        let axis = axes[contact.capsule];
                        (off - axis * off.dot(axis)).try_normalize()
                    })
                    .collect()
            })
            .collect();
        let thigh = |capsule: usize| body.parts[capsule].leg && !body.lower_leg(capsule);
        // A particle pinned by `held_pinned` lies on any part of a leg, so it
        // keeps out of the two leg capsules nearest to it at rest.
        let thighs_at = |at: Vec3, any_leg: bool| {
            let resting = Resting {
                thickness: fabric.thickness,
                at,
                parent_at: None,
                pinned: false,
                cape: false,
            };
            let met = contacts(&[resting], body, &posed);
            let mut thighs: Thighs = [None; 2];
            let mut found: Vec<&Contact> = (met.contacts[0].iter())
                .filter(|contact| match any_leg {
                    true => body.parts[contact.capsule].leg,
                    false => thigh(contact.capsule),
                })
                .collect();
            if any_leg {
                let gap = |contact: &&Contact| {
                    let capsule = &posed[contact.capsule];
                    at.distance(closest_on_segment(at, capsule.ends[0], capsule.ends[1]))
                        - capsule.radius
                };
                found.sort_by(|a, b| gap(a).total_cmp(&gap(b)));
            }
            for (slot, contact) in thighs.iter_mut().zip(found) {
                *slot = Some(Contact {
                    radius: contact.bare,
                    ..*contact
                });
            }
            thighs
        };
        let pinned_thighs = (rest_at.iter().zip(&weights).zip(&held))
            .map(|((&at, &w), &held)| match w == 0.0 {
                true => thighs_at(at, held),
                false => [None; 2],
            })
            .collect();
        let lines = lines_of(body);
        let faces: Vec<Vec<Contact>> = (triangles.iter())
            .map(|corners| {
                let at = corners.map(|k| rest_at[k as usize]);
                let on_legs = corners.iter().any(|&k| hangs[k as usize] < 1.0);
                (lines.iter().enumerate())
                    // A legs skirt's triangles keep off only the thighs drawn
                    // as they are (`Body::shape`), not the ragdoll's round
                    // legs that they rest around. Kept off the shins too, the
                    // hem was pushed up the shins and left them bare.
                    .filter(|(_, line)| {
                        let part = &body.parts[line.capsule];
                        let own = line.ends == [(line.capsule, 0), (line.capsule, 1)];
                        let thigh = own && part.shape.is_some() && !body.lower_leg(line.capsule);
                        !on_legs || !part.leg || thigh
                    })
                    .filter_map(|(index, line)| {
                        let [p, q] = line.at(&posed)?;
                        let (shares, on_line) = nearest_to_segment([p, q], at);
                        let on = at[0] * shares[0] + at[1] * shares[1] + at[2] * shares[2];
                        let share = (on_line - p).dot(q - p) / (q - p).length_squared().max(1e-12);
                        let [near, far] = line.radii;
                        let keep = |radius: f32| {
                            (radius + fabric.thickness).min(on.distance(on_line) - INSIDE_MARGIN)
                        };
                        let radius = keep(near + (far - near) * share.clamp(0.0, 1.0));
                        (radius > SMALLEST).then_some(Contact {
                            capsule: index,
                            radius,
                            bare: keep(line.bare),
                        })
                    })
                    .collect()
            })
            .collect();
        let mut rest_normals = vec![Vec3::ZERO; particles];
        normals_of(&triangles, &rest_at, &mut rest_normals);
        let mut drawn = Vec::new();
        let mut drawn_of: Vec<(usize, Vec<u32>)> = vec![(0, Vec::new()); sheets.len()];
        let mut in_robe = vec![false; vertices.len()];
        for vertex in robe.iter().flatten() {
            in_robe[*vertex] = true;
        }
        let mut has_outer = vec![false; sheets.len()];
        for &sheet_index in &outer_sheet {
            has_outer[sheet_index] = true;
        }
        let mut last_sheet = usize::MAX;
        for (index, (vertex, &particle)) in vertices.iter().zip(&welded).enumerate() {
            if vertex.sheet != last_sheet {
                last_sheet = vertex.sheet;
                drawn_of[vertex.sheet].0 = drawn.len();
            }
            let p = number[particle as usize];
            let own = |t: usize| outer_sheet[t] == vertex.sheet;
            let drawing = if p != u32::MAX && in_robe[index] {
                Drawing::Particle(p)
            } else if p == u32::MAX
                && in_robe[index]
                && !pinned[particle as usize]
                && let (follower, distance) = match has_outer[vertex.sheet] {
                    true => follower(vertex.rest, &triangles, &rest_at, &rest_normals, own),
                    false => follower(vertex.rest, &triangles, &rest_at, &rest_normals, |_| true),
                }
                && (pinned_outer.iter()).all(|&[a, b, c]| {
                    vertex.rest.distance(on_triangle(vertex.rest, a, b, c)) > distance
                })
            {
                Drawing::Follower(follower)
            } else if in_robe[index] {
                let nearest = (0..particles)
                    .filter(|&k| weights[k] == 0.0)
                    .min_by(|&a, &b| {
                        let distance = |k: usize| vertex.rest.distance_squared(rest_at[k]);
                        distance(a).total_cmp(&distance(b))
                    });
                Drawing::Skinned(thighs_at(vertex.rest, false), nearest.map(|k| k as u32))
            } else {
                continue;
            };
            drawn_of[vertex.sheet].1.push(vertex.vertex);
            drawn.push(Drawn {
                drawing,
                place: vertex.place,
                normal: sheets[vertex.sheet].normals[vertex.vertex as usize],
                skin: vertex.skin,
                clip_skin: vertex.clip_skin,
            });
        }
        let free_particles: Vec<u32> = (0..particles as u32)
            .filter(|&k| weights[k as usize] > 0.0)
            .collect();
        let mean_edge = {
            let mut sum = 0.0f32;
            for corners in &triangles {
                let [a, b, c] = corners.map(|k| rest_at[k as usize]);
                sum += a.distance(b) + b.distance(c) + c.distance(a);
            }
            sum / (3 * triangles.len()).max(1) as f32
        };
        let mut edge_counts = vec![0u32; particles + 1];
        for edge in &edges {
            edge_counts[edge.a as usize + 1] += 1;
            edge_counts[edge.b as usize + 1] += 1;
        }
        for i in 0..particles {
            edge_counts[i + 1] += edge_counts[i];
        }
        let mut vertex_edges = vec![0u32; edge_counts[particles] as usize];
        let mut edge_cursor = edge_counts.clone();
        for (e, edge) in edges.iter().enumerate() {
            for k in [edge.a as usize, edge.b as usize] {
                let pos = &mut edge_cursor[k];
                vertex_edges[*pos as usize] = e as u32;
                *pos += 1;
            }
        }
        let edge_free: Vec<bool> = edges
            .iter()
            .map(|edge| weights[edge.a as usize] > 0.0 || weights[edge.b as usize] > 0.0)
            .collect();
        let cap_count = body.parts.len();
        let mut particle_contact_starts = Vec::with_capacity(particles + 1);
        particle_contact_starts.push(0);
        let mut particle_contacts = Vec::new();
        let mut particle_capsule_slot = vec![u8::MAX; particles * cap_count];
        let mut capsule_max_radius_sq = vec![0.0f32; cap_count];
        for p in 0..particles {
            for (slot, (c, side)) in collision.contacts[p].iter().zip(&sides[p]).enumerate() {
                let cap = c.capsule;
                let part = &body.parts[cap];
                let lower_leg = body.lower_leg(cap);
                let has_shape = part.shape.is_some();
                let max_r = match &part.shape {
                    Some(shape) => (shape.max_radius() + fabric.thickness).max(c.radius),
                    None => c.radius,
                };
                let max_radius_sq = (max_r + 1e-4) * (max_r + 1e-4);
                capsule_max_radius_sq[cap] = capsule_max_radius_sq[cap].max(max_radius_sq);
                let flags = u16::from(side.is_some())
                    | (u16::from(lower_leg) << 1)
                    | (u16::from(has_shape) << 2);
                particle_contacts.push(ParticleContact {
                    capsule: cap as u16,
                    flags,
                    radius: c.radius,
                    bare: c.bare,
                    max_radius_sq,
                    side: side.unwrap_or(Vec3::ZERO),
                });
                if cap < cap_count && slot < u8::MAX as usize {
                    particle_capsule_slot[p * cap_count + cap] = slot as u8;
                }
            }
            particle_contact_starts.push(particle_contacts.len() as u32);
        }
        let line_count = lines.len();
        let mut face_contact_starts = Vec::with_capacity(triangles.len() + 1);
        face_contact_starts.push(0);
        let mut face_contacts = Vec::new();
        let mut face_line_slot = vec![u8::MAX; triangles.len() * line_count];
        let mut face_line_mask = Vec::with_capacity(triangles.len());
        let mut line_max_bound = vec![0.0f32; line_count];
        for (t, contacts) in faces.iter().enumerate() {
            let mut mask = 0u64;
            for (slot, c) in contacts.iter().enumerate() {
                let line = &lines[c.capsule];
                let shaped = line.ends == [(line.capsule, 0), (line.capsule, 1)]
                    && body.parts[line.capsule].shape.is_some();
                let max_bound = match &body.parts[line.capsule].shape {
                    Some(shape) if shaped => (shape.max_radius() + fabric.thickness)
                        .max(c.radius)
                        .max(c.bare),
                    _ => c.radius,
                };
                line_max_bound[c.capsule] = line_max_bound[c.capsule].max(max_bound);
                face_contacts.push(FaceContact {
                    line: c.capsule as u16,
                    shaped,
                    radius: c.radius,
                    bare: c.bare,
                    max_bound,
                });
                if c.capsule < line_count && slot < u8::MAX as usize {
                    face_line_slot[t * line_count + c.capsule] = slot as u8;
                    if c.capsule < 64 {
                        mask |= 1u64 << c.capsule;
                    }
                }
            }
            face_line_mask.push(mask);
            face_contact_starts.push(face_contacts.len() as u32);
        }
        let mut arm_edge_contacts = Vec::new();
        for &edge_idx in &arm_edges {
            let edge = edges[edge_idx as usize];
            let (a, b) = (edge.a as usize, edge.b as usize);
            for contact in &collision.contacts[a] {
                let part = &body.parts[contact.capsule];
                if part.trunk || part.head || part.leg {
                    continue;
                }
                if let Some(other) = collision.contacts[b]
                    .iter()
                    .find(|c| c.capsule == contact.capsule)
                {
                    arm_edge_contacts.push(ArmEdgeContact {
                        a: edge.a,
                        b: edge.b,
                        capsule: contact.capsule as u16,
                        radius: contact.radius.min(other.radius),
                    });
                }
            }
        }
        let thigh_side_particles: Vec<u32> = (0..particles as u32)
            .filter(|&k| {
                let p = k as usize;
                weights[p] > 0.0
                    && particle_contacts[particle_contact_starts[p] as usize
                        ..particle_contact_starts[p + 1] as usize]
                        .iter()
                        .any(|pc| pc.has_side())
            })
            .collect();
        let hang_limited: Vec<(u32, f32)> = (0..particles as u32)
            .filter_map(|k| {
                let p = k as usize;
                if weights[p] <= 0.0 {
                    return None;
                }
                let from_hang = (hangs[p] < 1.0).then(|| along[p] * hangs[p] / (1.0 - hangs[p]));
                let from_reach = (values(p).reach > 0.0).then(|| along[p] * values(p).reach);
                let limit = match (from_hang, from_reach) {
                    (Some(a), Some(b)) => a.min(b),
                    (Some(a), None) | (None, Some(a)) => a,
                    (None, None) => return None,
                };
                Some((k, limit))
            })
            .collect();
        let active_edges: Vec<ActiveEdge> = edges
            .iter()
            .filter_map(|&edge| {
                let (wa, wb) = (weights[edge.a as usize], weights[edge.b as usize]);
                let w_sum = wa + wb;
                (w_sum > 0.0).then_some(ActiveEdge {
                    a: edge.a,
                    b: edge.b,
                    rest: edge.rest,
                    wa,
                    wb,
                    inv_w_sum: 1.0 / w_sum,
                })
            })
            .collect();
        let edge_fours = fours::Edges::new(&edges, &weights);
        let fold_fours = fours::Folds::new(&bends, &weights);
        let rest_radius = rest_at
            .iter()
            .map(|&p| p.distance(axis))
            .fold(0.0_f32, f32::max)
            .max(1.0)
            + 1.5;
        Ok(Pattern {
            anchor: skeleton.anchor,
            parents: skeleton.parents.clone(),
            body: body.clone(),
            collision,
            sides,
            axes,
            bones,
            places,
            skins,
            weights,
            stranded,
            hangs,
            pinned_thighs,
            edges,
            active_edges,
            edge_fours,
            fold_fours,
            tethers,
            triangles,
            lines,
            drawn,
            drawn_of,
            garments,
            garment: garment_of,
            roles,
            held: held_list,
            pushed,
            lifts,
            floor_drops,
            one_sided,
            unpushed,
            edges_apart,
            faces_one_sided,
            free_particles,
            mean_edge,
            edge_free,
            vertex_edge_starts: edge_counts,
            vertex_edges,
            cap_count,
            particle_contact_starts,
            particle_contacts,
            particle_capsule_slot,
            capsule_max_radius_sq,
            line_count,
            face_contact_starts,
            face_contacts,
            face_line_slot,
            face_line_mask,
            line_max_bound,
            arm_edge_contacts,
            thigh_side_particles,
            hang_limited,
            rest_radius,
            sheet_names: sheets.iter().map(|sheet| sheet.name.clone()).collect(),
        })
    }

    /// The garments, the sheets and the body as the cloth sees them, as text:
    /// each garment's class, values and particles by role, each sheet's
    /// drawn vertices by how they are drawn, and each part of the body's
    /// radii. With `vertices`, each drawn vertex's sheet, number, role and
    /// garment follow.
    pub fn profile(&self, vertices: bool) -> String {
        let mut counts = vec![[0usize; 3]; self.garments.len()];
        for (&garment, role) in self.garment.iter().zip(&self.roles) {
            counts[usize::from(garment)][*role as usize] += 1;
        }
        let garments: Vec<(&Garment, [usize; 3])> = self.garments.iter().zip(counts).collect();
        let sheets: Vec<(String, [usize; 3])> = (self.drawn_of.iter().zip(&self.sheet_names))
            .map(|(&(first, ref list), name)| {
                let mut kinds = [0usize; 3];
                for drawn in &self.drawn[first..first + list.len()] {
                    kinds[match drawn.drawing {
                        Drawing::Particle(_) => 0,
                        Drawing::Follower(_) => 1,
                        Drawing::Skinned(..) => 2,
                    }] += 1;
                }
                (name.clone(), kinds)
            })
            .collect();
        let parts: Vec<PartRow> = (self.body.parts.iter())
            .map(|part| PartRow {
                name: part.name,
                radius: part.radius,
                fitted: part.fitted,
                drawn: part.drawn,
                shape: part.shape.as_ref().map(|shape| shape.extent()),
                cape_only: part.cape_only,
                offset: part.offset,
            })
            .collect();
        let mut out = profile::print(&garments, &sheets, &parts);
        if vertices {
            out.push_str("vertices (sheet, vertex, role, garment)\n");
            for ((first, list), name) in self.drawn_of.iter().zip(&self.sheet_names) {
                for (drawn, vertex) in self.drawn[*first..first + list.len()].iter().zip(list) {
                    let (role, garment) = match drawn.drawing {
                        Drawing::Particle(p) => {
                            let garment = &self.garments[usize::from(self.garment[p as usize])];
                            (
                                self.roles[p as usize].name(),
                                format!("{} ({})", garment.name, garment.class.name()),
                            )
                        }
                        Drawing::Follower(_) => ("follower", String::new()),
                        Drawing::Skinned(..) => ("by skin", String::new()),
                    };
                    out.push_str(&format!("  {name} {vertex} {role} {garment}\n"));
                }
            }
        }
        out
    }

    /// `Pattern::stranded`.
    pub fn stranded(&self) -> usize {
        self.stranded
    }

    /// How many particles the cloth moves, pinned ones included.
    pub fn particles(&self) -> usize {
        self.places.len()
    }

    /// How many particles are free.
    pub fn free(&self) -> usize {
        self.weights.iter().filter(|&&w| w > 0.0).count()
    }

    pub fn triangles(&self) -> usize {
        self.triangles.len()
    }

    /// How many drawn vertices follow the sheet instead of being one of its
    /// particles.
    pub fn followers(&self) -> usize {
        (self.drawn.iter())
            .filter(|drawn| matches!(drawn.drawing, Drawing::Follower(_)))
            .count()
    }

    /// The values of particle `index`'s garment.
    fn values(&self, index: usize) -> &Values {
        &self.garments[usize::from(self.garment[index])].values
    }

    /// How the cloth draws each vertex of sheet `sheet`, in the order of
    /// `drawn_of`: 'P' as a particle, 'F' following the sheet, 'S' by its
    /// skin. It is a measuring aid.
    pub fn drawn_kinds(&self, sheet: usize) -> Vec<char> {
        let Some((first, list)) = self.drawn_of.get(sheet) else {
            return Vec::new();
        };
        (self.drawn[*first..first + list.len()].iter())
            .map(|drawn| match drawn.drawing {
                Drawing::Particle(_) => 'P',
                Drawing::Follower(_) => 'F',
                Drawing::Skinned(..) => 'S',
            })
            .collect()
    }

    /// The vertices of sheet `sheet` that the cloth draws, in the order of
    /// [`Cloth::drawn_of`].
    pub fn drawn_of(&self, sheet: usize) -> &[u32] {
        self.drawn_of
            .get(sheet)
            .map_or(&[], |(_, list)| list.as_slice())
    }
}

/// Each vertex's particle, numbered in the order of each particle's first
/// vertex, and how many particles there are. Vertices that share a place to
/// `WELD` share a particle.
fn weld(vertices: &[Vertex]) -> (Vec<u32>, usize) {
    let mut keys: Vec<([i64; 3], usize)> = (vertices.iter().enumerate())
        .map(|(index, vertex)| {
            (
                vertex.rest.to_array().map(|v| (v / WELD).round() as i64),
                index,
            )
        })
        .collect();
    keys.sort_unstable();
    let mut first_of = vec![0; vertices.len()];
    for group in keys.chunk_by(|a, b| a.0 == b.0) {
        let first = group.iter().map(|&(_, index)| index).min().unwrap_or(0);
        for &(_, index) in group {
            first_of[index] = first;
        }
    }
    let mut number = vec![u32::MAX; vertices.len()];
    let mut of = vec![0u32; vertices.len()];
    let mut count = 0;
    for index in 0..vertices.len() {
        let first = first_of[index];
        if number[first] == u32::MAX {
            number[first] = count;
            count += 1;
        }
        of[index] = number[first];
    }
    (of, count as usize)
}

/// Each edge of `triangles` once, with its rest length, and each pair of
/// triangles that share an edge. A triangle of `pinned`, whose corners are
/// all pinned, only bends against its free neighbours, so that the cloth
/// folds over its pinned waist as stiffly as anywhere else.
fn edges_and_bends(
    triangles: &[[u32; 3]],
    pinned: &[[u32; 3]],
    at: &[Vec3],
) -> (Vec<Pair>, Vec<Hinge>) {
    let mut sides: Vec<(u32, u32, u32, bool)> =
        Vec::with_capacity((triangles.len() + pinned.len()) * 3);
    for (triangle, free) in
        (triangles.iter().map(|t| (t, true))).chain(pinned.iter().map(|t| (t, false)))
    {
        for k in 0..3 {
            let (a, b, across) = (triangle[k], triangle[(k + 1) % 3], triangle[(k + 2) % 3]);
            sides.push((a.min(b), a.max(b), across, free));
        }
    }
    sides.sort_unstable();
    let pair = |a: u32, b: u32| Pair {
        a,
        b,
        rest: at[a as usize].distance(at[b as usize]),
    };
    let mut edges = Vec::new();
    let mut bends = Vec::new();
    for group in sides.chunk_by(|x, y| (x.0, x.1) == (y.0, y.1)) {
        let (a, b, ..) = group[0];
        if group.iter().any(|side| side.3) {
            edges.push(pair(a, b));
        }
        if let [(_, _, one, free), (_, _, other, other_free)] = group
            && one != other
            && (*free || *other_free)
        {
            let corners = [a, b, *one, *other];
            let [pa, pb, pc, pd] = corners.map(|k| at[k as usize]);
            let edge = pb - pa;
            let (one_area, other_area) =
                (edge.cross(pc - pa).length(), edge.cross(pd - pa).length());
            let thin = THIN * edge.length_squared();
            if one_area > thin && other_area > thin {
                let areas = (one_area + other_area) / 2.0;
                bends.push(Hinge {
                    corners,
                    rest: fold_of([pa, pb, pc, pd]),
                    shape: 3.0 * edge.length_squared() / areas,
                    damping: 0.0,
                });
            }
        }
    }
    (edges, bends)
}

/// Pins every particle of each piece of the outer side, joined by its
/// triangles `facing`, that has no pinned particle. Such a piece, like the
/// cuff of Nihilus's robe around his ankles, is carried by the legs alone,
/// and has no path to hang from.
fn pin_unheld_pieces(facing: &[[u32; 3]], pinned: &mut [bool]) -> usize {
    let mut piece: Vec<u32> = (0..pinned.len() as u32).collect();
    fn root(piece: &mut [u32], mut p: u32) -> u32 {
        while piece[p as usize] != p {
            piece[p as usize] = piece[piece[p as usize] as usize];
            p = piece[p as usize];
        }
        p
    }
    for &[a, b, c] in facing {
        for (one, other) in [(a, b), (b, c)] {
            let (one, other) = (root(&mut piece, one), root(&mut piece, other));
            piece[one as usize] = other;
        }
    }
    let mut held = vec![false; pinned.len()];
    for p in 0..pinned.len() as u32 {
        if pinned[p as usize] {
            held[root(&mut piece, p) as usize] = true;
        }
    }
    let mut count = 0;
    for &p in facing.iter().flatten() {
        if !held[root(&mut piece, p) as usize] && !pinned[p as usize] {
            pinned[p as usize] = true;
            count += 1;
        }
    }
    count
}

/// The fewest pinned particles that hold a piece of the sheet without
/// letting it turn about them.
const HELD_FROM: usize = 3;

/// How far below or above a hinge's pinned particles the particles of its
/// top row lie at rest (metres).
const HINGE_ROW: f32 = 0.05;

/// Pins the top row of each piece of the sheet that only one or two pinned
/// particles hold: its particles within `HINGE_ROW` of the height of one of
/// them. A strip held at one point turns about it like a pendulum. Revan's
/// front flap hangs from one particle at his belt, and it swung across his
/// red tabard while the original's bones hold its top row level. Gives how
/// many particles it pinned.
fn pin_hinged_pieces(facing: &[[u32; 3]], at: &[Vec3], pinned: &mut [bool]) -> usize {
    let mut piece: Vec<u32> = (0..pinned.len() as u32).collect();
    fn root(piece: &mut [u32], mut p: u32) -> u32 {
        while piece[p as usize] != p {
            piece[p as usize] = piece[piece[p as usize] as usize];
            p = piece[p as usize];
        }
        p
    }
    for &[a, b, c] in facing {
        for (one, other) in [(a, b), (b, c)] {
            let (one, other) = (root(&mut piece, one), root(&mut piece, other));
            piece[one as usize] = other;
        }
    }
    let mut pins: std::collections::BTreeMap<u32, Vec<f32>> = Default::default();
    let mut members: std::collections::BTreeMap<u32, Vec<u32>> = Default::default();
    let mut seen = vec![false; pinned.len()];
    for &p in facing.iter().flatten() {
        if std::mem::replace(&mut seen[p as usize], true) {
            continue;
        }
        let r = root(&mut piece, p);
        members.entry(r).or_default().push(p);
        if pinned[p as usize] {
            pins.entry(r).or_default().push(at[p as usize].z);
        }
    }
    let mut count = 0;
    for (r, heights) in &pins {
        if heights.len() >= HELD_FROM {
            continue;
        }
        for &p in &members[r] {
            let near = heights
                .iter()
                .any(|&z| (at[p as usize].z - z).abs() <= HINGE_ROW);
            if near && !pinned[p as usize] {
                pinned[p as usize] = true;
                count += 1;
            }
        }
    }
    count
}

/// Finds connected components of `outer` triangles and detects any single-tree
/// `RobeSkirt` inner front apron/tabard living alongside a multi-tree outer
/// robe skirt. Returns `(owner_tree_of_particle, is_inner_apron_particle)`.
fn classify_outer_components(
    vertices: &[Vertex],
    welded: &[u32],
    outer: &[[u32; 3]],
    used: &[bool],
    (on_loose, on_robe, cape): (&[bool], &[bool], &[bool]),
) -> (Vec<Option<usize>>, Vec<bool>) {
    let count = used.len();
    let mut comp: Vec<u32> = (0..count as u32).collect();
    fn root(comp: &mut [u32], mut p: u32) -> u32 {
        while comp[p as usize] != p {
            comp[p as usize] = comp[comp[p as usize] as usize];
            p = comp[p as usize];
        }
        p
    }
    for &[a, b, c] in outer {
        for (one, other) in [(a, b), (b, c)] {
            let (ra, rb) = (root(&mut comp, one), root(&mut comp, other));
            comp[ra as usize] = rb;
        }
    }
    let mut first_vertex = vec![None; count];
    for (v_idx, &particle) in welded.iter().enumerate() {
        let p = particle as usize;
        if used[p] {
            first_vertex[p].get_or_insert(v_idx);
        }
    }
    let mut comp_trees: Vec<Vec<usize>> = vec![Vec::new(); count];
    let mut only_robe_skirt = vec![true; count];
    let mut any_used = vec![false; count];
    for p in 0..count {
        let Some(v_idx) = first_vertex[p] else {
            continue;
        };
        let v = &vertices[v_idx];
        let free = on_loose[p] && !v.legs_skirt;
        let class = match (v.legs_skirt, free, cape[p] && !on_robe[p]) {
            (true, ..) => Class::LegsSkirt,
            (false, true, true) => Class::Cape,
            (false, true, false) => Class::Flap,
            (false, false, _) => Class::RobeSkirt,
        };
        let r = root(&mut comp, p as u32) as usize;
        any_used[r] = true;
        if class != Class::RobeSkirt {
            only_robe_skirt[r] = false;
        }
        if let Some(tree) = v.source
            && !comp_trees[r].contains(&tree)
        {
            comp_trees[r].push(tree);
        }
    }
    let has_outer_robe =
        (0..count).any(|r| any_used[r] && only_robe_skirt[r] && comp_trees[r].len() >= 2);
    let mut owner_tree_of = vec![None; count];
    let mut is_inner_apron = vec![false; count];
    if has_outer_robe {
        for p in 0..count {
            if !used[p] {
                continue;
            }
            let r = root(&mut comp, p as u32) as usize;
            if only_robe_skirt[r] && comp_trees[r].len() == 1 {
                owner_tree_of[p] = Some(comp_trees[r][0]);
                is_inner_apron[p] = true;
            }
        }
    }
    (owner_tree_of, is_inner_apron)
}

/// Each particle's shortest path along the edges from a pinned particle,
/// and that pinned particle. A particle with no path has none.
fn paths_from_pins(
    count: usize,
    edges: &[Pair],
    pinned: &[bool],
) -> (Vec<Option<f32>>, Vec<Option<usize>>) {
    let mut next: Vec<Vec<(usize, f32)>> = vec![Vec::new(); count];
    for edge in edges {
        next[edge.a as usize].push((edge.b as usize, edge.rest));
        next[edge.b as usize].push((edge.a as usize, edge.rest));
    }
    let mut path: Vec<Option<f32>> = vec![None; count];
    let mut root: Vec<Option<usize>> = vec![None; count];
    let mut done = vec![false; count];
    for particle in (0..count).filter(|&p| pinned[p]) {
        path[particle] = Some(0.0);
        root[particle] = Some(particle);
    }
    // A plain search for the nearest particle not done. A skirt is a few
    // hundred particles, and this runs once per model.
    while let Some((at, length)) = (0..count)
        .filter(|&p| !done[p])
        .filter_map(|p| path[p].map(|length| (p, length)))
        .min_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)))
    {
        done[at] = true;
        for &(to, step) in &next[at] {
            let through = length + step;
            if path[to].is_none_or(|old| through < old) {
                path[to] = Some(through);
                root[to] = root[at];
            }
        }
    }
    (path, root)
}

fn follower(
    p: Vec3,
    triangles: &[[u32; 3]],
    at: &[Vec3],
    normals: &[Vec3],
    allowed: impl Fn(usize) -> bool,
) -> (Follower, f32) {
    let mut best = (f32::MAX, 0, [1.0, 0.0, 0.0]);
    for (index, corners) in triangles.iter().enumerate() {
        if !allowed(index) {
            continue;
        }
        let [a, b, c] = corners.map(|k| at[k as usize]);
        let shares = closest_on_triangle(p, a, b, c);
        let on = a * shares[0] + b * shares[1] + c * shares[2];
        let distance = p.distance_squared(on);
        if distance < best.0 {
            best = (distance, index, shares);
        }
    }
    let (_, triangle, shares) = best;
    let [a, b, c] = triangles[triangle].map(|k| at[k as usize]);
    let on = a * shares[0] + b * shares[1] + c * shares[2];
    let frame = follower_frame(triangles[triangle], shares, at, normals);
    let follower = Follower {
        triangle: triangle as u32,
        shares,
        offset: frame.transpose() * (p - on),
    };
    (follower, p.distance(on))
}

/// The frame of the sheet at `shares` of the corners `corners`, whose
/// places are in `at` and whose normals (`normals_of`) are in `normals`: its
/// axes along the sheet, across it and out of it. It lies along the
/// triangle's first edge, and its normal is `follower_normal`.
fn follower_frame(corners: [u32; 3], shares: [f32; 3], at: &[Vec3], normals: &[Vec3]) -> Mat3 {
    let [a, b, _] = corners.map(|k| at[k as usize]);
    let normal = follower_normal(corners, shares, at, normals);
    let along = (b - a).normalize_or(Vec3::X);
    let along = (along - normal * along.dot(normal))
        .try_normalize()
        .unwrap_or_else(|| normal.any_orthonormal_vector());
    Mat3::from_cols(along, normal.cross(along), normal)
}

/// The sheet's normal at `shares` of the corners `corners`: the corners'
/// normals blended, so that the robe's inner side bends with the outer side
/// at a fold, or the triangle's own normal where they cancel out.
fn follower_normal(corners: [u32; 3], shares: [f32; 3], at: &[Vec3], normals: &[Vec3]) -> Vec3 {
    (corners.iter().zip(shares))
        .map(|(&k, share)| normals[k as usize].normalize_or_zero() * share)
        .sum::<Vec3>()
        .try_normalize()
        .unwrap_or_else(|| {
            let [a, b, c] = corners.map(|k| at[k as usize]);
            let along = (b - a).normalize_or(Vec3::X);
            (b - a)
                .cross(c - a)
                .normalize_or(along.any_orthonormal_vector())
        })
}

fn on_triangle(p: Vec3, a: Vec3, b: Vec3, c: Vec3) -> Vec3 {
    let shares = closest_on_triangle(p, a, b, c);
    a * shares[0] + b * shares[1] + c * shares[2]
}

/// The shares of the corners `a`, `b` and `c` in the point of the triangle
/// nearest to `p` (Ericson, "Real-Time Collision Detection", 5.1.5).
fn closest_on_triangle(p: Vec3, a: Vec3, b: Vec3, c: Vec3) -> [f32; 3] {
    closest_on_triangle_edges(p, a, b, c, b - a, c - a)
}

#[inline(always)]
fn closest_on_triangle_edges(p: Vec3, a: Vec3, b: Vec3, c: Vec3, ab: Vec3, ac: Vec3) -> [f32; 3] {
    let ap = p - a;
    let (d1, d2) = (ab.dot(ap), ac.dot(ap));
    if d1 <= 0.0 && d2 <= 0.0 {
        return [1.0, 0.0, 0.0];
    }
    let bp = p - b;
    let (d3, d4) = (ab.dot(bp), ac.dot(bp));
    if d3 >= 0.0 && d4 <= d3 {
        return [0.0, 1.0, 0.0];
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let v = d1 / (d1 - d3);
        return [1.0 - v, v, 0.0];
    }
    let cp = p - c;
    let (d5, d6) = (ab.dot(cp), ac.dot(cp));
    if d6 >= 0.0 && d5 <= d6 {
        return [0.0, 0.0, 1.0];
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let w = d2 / (d2 - d6);
        return [1.0 - w, 0.0, w];
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
        return [0.0, 1.0 - w, w];
    }
    let denominator = 1.0 / (va + vb + vc);
    let (v, w) = (vb * denominator, vc * denominator);
    [1.0 - v - w, v, w]
}

/// What one frame's step did.
#[derive(Debug, Clone, Copy, Default)]
pub struct ClothStep {
    pub substeps: u32,
    /// Whether the particles went back to their skinned places, as
    /// `Step::reset`.
    pub reset: bool,
}

/// One body's cloth between frames. A clone shares the model's `Pattern`.
#[derive(Debug, Clone)]
pub struct Cloth {
    pattern: Arc<Pattern>,
    fabric: Fabric,
    settings: Settings,
    positions: Vec<Vec3>,
    previous: Vec<Vec3>,
    /// `positions` and `previous` as `constrain` reads and writes them.
    places: fours::Places,
    places_before: fours::Places,
    targets: Vec<Vec3>,
    targets_now: Vec<Vec3>,
    capsules: Vec<Capsule>,
    capsules_now: Vec<Capsule>,
    capsules_was: Vec<Capsule>,
    capsules_tmp: Vec<Capsule>,
    h_was: f32,
    /// With fixed substeps (`schedule`), the time from the last substep's
    /// end to the last frame's end. `before` then holds the body at the
    /// last substep's end, and the next frame's substeps start there.
    carried: f32,
    uncollided: Vec<Vec3>,
    /// Posed capsule SIMD blocks and scalar segment data, synced with `capsules_now`.
    posed_caps: PosedCapsules,
    /// Posed body line SIMD AABB blocks and scalar data for `keep_off_lines`.
    posed_lines: PosedLines,
    /// Each particle's place right after the body's collision, before the
    /// self-collision moves it, for the depth of the body's push.
    collided: Vec<Vec3>,
    /// How each capsule has turned from its rest pose in the anchor's
    /// space during this substep, for the thighs' sides. `None` for a
    /// thigh turned nearly end over end, where the turn has no steady way.
    turns: Vec<Option<Quat>>,
    touched: Vec<Option<Touched>>,
    /// Each particle's normal, from the sheet at the start of the substep.
    normals: Vec<Vec3>,
    /// Where each particle of `Pattern::unpushed` was before the cloth
    /// kept off itself, kept to save allocating them.
    unpushed_at: Vec<Vec3>,
    grid: Box<FlatGrid>,
    /// The sheet's edges, each as a triangle with its second end twice.
    segments: Vec<[u32; 3]>,
    edge_sweep: Sweep,
    /// Where each particle was when the edges' pairs were last found.
    edge_pairs_at: Vec<Vec3>,
    /// 3-level 8-wide Morton BVH scratch for `find_tangles`.
    tangle_bvh: Bvh8,
    tangle_lows: Vec<Vec3>,
    tangle_highs: Vec<Vec3>,
    tangle_hits: Vec<u32>,
    /// Whether `find_tangles` found any tangled particles this frame.
    has_tangles: bool,
    /// Each edge's live and start-of-substep AABBs `[min_z, max_z, min_x, max_x, min_y, max_y]`.
    edge_boxes: Vec<[f32; 6]>,
    start_boxes: Vec<[f32; 6]>,
    /// The edges after each edge that `separate_edges` tests against it,
    /// as they were last found. Edge `i`'s run of
    /// `edge_pairs` starts at `edge_pair_starts[i]`.
    edge_pair_starts: Vec<u32>,
    edge_pairs: Vec<u16>,
    /// Whether each particle is part of a crossing of the sheet through
    /// itself, found at the start of the frame (`find_tangles`).
    tangled: Vec<bool>,
    /// The substeps a second that the body's movement asks for, and for how
    /// long it has asked for fewer than that (seconds, `paced`).
    pace: (f32, f32),
    /// The passes over the edges and the bends in each substep of the
    /// frame, and how many times `Settings::max_step` a particle may move
    /// in one.
    passes: u32,
    /// The substeps taken so far. The cloth keeps out of itself on every
    /// one, or on every few of them (`SELF_RATE`).
    ticks: u32,
    /// The seconds since the tangles were last looked for (`TANGLE_RATE`).
    tangles_due: f32,
    steady: bool,
    frames: Vec<Frame>,
    bone_matrices: Vec<Mat4>,
    before: Option<Before>,
    anchor_world: Frame,
    /// The ways out of the thighs of each pinned particle (`out_of_thighs`),
    /// and how far each is moved from its skinned place.
    pinned_ways: Vec<Ways>,
    pinned_offsets: Vec<Vec3>,
    /// The same for each drawn vertex. Only those drawn by their skin use
    /// them.
    drawn_ways: Vec<Ways>,
    drawn_offsets: Vec<Vec3>,
    /// How far a drawn vertex's move out of the thighs may change, from the
    /// last stepped frame's time (`WAIST_SPEED`). It has no bound after a
    /// reset.
    waist_slide: f32,
    air: Air,
    /// Scratch for the drawn normals: the skinned surface's and the
    /// cloth's.
    surface: Vec<Vec3>,
    particle_turns: Vec<Quat>,
    drawn: Vec<(Vec3, Vec3)>,
    nudge_scale: f32,
}

impl Cloth {
    pub fn new(pattern: Arc<Pattern>, fabric: Fabric, settings: Settings) -> Cloth {
        let count = pattern.places.len();
        Cloth {
            fabric,
            settings,
            positions: vec![Vec3::ZERO; count],
            previous: vec![Vec3::ZERO; count],
            places: fours::Places::default(),
            places_before: fours::Places::default(),
            targets: vec![Vec3::ZERO; count],
            targets_now: vec![Vec3::ZERO; count],
            capsules: Vec::new(),
            capsules_now: Vec::new(),
            capsules_was: Vec::new(),
            capsules_tmp: Vec::new(),
            h_was: 1.0 / settings.rate,
            carried: 0.0,
            uncollided: vec![Vec3::ZERO; count],
            posed_caps: PosedCapsules::default(),
            posed_lines: PosedLines::default(),
            collided: vec![Vec3::ZERO; count],
            turns: Vec::with_capacity(pattern.axes.len()),
            touched: vec![None; count],
            normals: vec![Vec3::ZERO; count],
            unpushed_at: Vec::with_capacity(pattern.unpushed.len()),
            grid: Box::default(),
            segments: (pattern.edges.iter())
                .map(|edge| [edge.a, edge.b, edge.b])
                .collect(),
            edge_sweep: Sweep::default(),
            edge_pairs_at: Vec::new(),
            tangle_bvh: Bvh8::default(),
            tangle_lows: Vec::new(),
            tangle_highs: Vec::new(),
            tangle_hits: Vec::new(),
            has_tangles: false,
            edge_boxes: vec![[0.0; 6]; pattern.edges.len()],
            start_boxes: vec![[0.0; 6]; pattern.edges.len()],
            edge_pair_starts: Vec::new(),
            edge_pairs: Vec::new(),
            tangled: vec![false; count],
            pace: (FULL, 0.0),
            passes: 1,
            ticks: 0,
            tangles_due: f32::INFINITY,
            steady: crate::switches::on("steady"),
            frames: Vec::new(),
            bone_matrices: Vec::with_capacity(pattern.bones.len()),
            before: None,
            anchor_world: Frame::IDENTITY,
            surface: vec![Vec3::ZERO; count],
            particle_turns: vec![Quat::IDENTITY; count],
            drawn: Vec::with_capacity(pattern.drawn.len()),
            nudge_scale: 1.0 + 1e-6 * crate::switches::value_or("nudge", 0.0),
            pinned_ways: vec![[None; 2]; count],
            pinned_offsets: vec![Vec3::ZERO; count],
            drawn_ways: vec![[None; 2]; pattern.drawn.len()],
            drawn_offsets: vec![Vec3::ZERO; pattern.drawn.len()],
            waist_slide: f32::INFINITY,
            air: Air::default(),
            pattern,
        }
    }

    pub fn pattern(&self) -> &Pattern {
        &self.pattern
    }

    /// Forgets the particles' motion. The next step puts them at their
    /// skinned places.
    pub fn reset(&mut self) {
        self.before = None;
    }

    /// The body stepped up a stair by `metres` (along the world's Z) since
    /// the last step. The game lifts a body onto a stair within one frame,
    /// so the next step carries the particles through that rise with the body
    /// instead of feeling it as a kick. The game steps a body down stairs
    /// by falling, which needs no carry.
    pub fn rise(&mut self, metres: f32) {
        if let Some(before) = &mut self.before {
            before.anchor.translation.z += metres;
        }
    }

    /// The longest frame a step solves (seconds). A longer frame's time
    /// past it is dropped.
    pub fn longest(&self) -> f32 {
        self.settings.most.max(1) as f32 / self.settings.rate
    }

    pub fn rate(&self) -> f32 {
        self.settings.rate
    }

    /// The wind blowing through the world for the next steps (metres per
    /// second, +Z up). The air drag meets this air instead of still air.
    pub fn set_wind(&mut self, wind: Vec3) {
        self.air.set_wind(wind);
    }

    /// The puffs of air near the body for the next steps, on top of the
    /// wind.
    pub fn set_puffs(&mut self, puffs: &[Puff]) {
        self.air.set_puffs(puffs);
    }

    /// Where the body's gusts are at the start of the next step.
    pub fn set_gusts(&mut self, gusts: Gusts) {
        self.air.set_gusts(gusts);
    }

    pub fn set_rate(&mut self, rate: f32) {
        self.settings.rate = rate;
    }

    /// Steps the cloth by `seconds` of game time, as `Solver::step`. `model`
    /// is the model's place in the world, `locals` each node's animated
    /// frame in its parent's, and `floor` the floor's height.
    pub fn step(
        &mut self,
        seconds: f32,
        model: Frame,
        locals: &[Frame],
        floor: Option<f32>,
    ) -> ClothStep {
        assert_eq!(
            locals.len(),
            self.pattern.parents.len(),
            "a step has one frame for each node of the skeleton"
        );
        let mut frames = std::mem::take(&mut self.frames);
        walk(&self.pattern.parents, locals, &mut frames);
        let anchor = model.then(frames[self.pattern.anchor]);
        self.anchor_world = anchor;
        let to_anchor = frames[self.pattern.anchor].inverse();
        self.skin_targets(&frames, to_anchor);
        let mut capsules = std::mem::take(&mut self.capsules);
        (self.pattern.body).pose(|node| to_anchor.then(frames[node]), &mut capsules);
        self.frames = frames;
        let step = self.advance(seconds, anchor, &capsules, floor);
        self.capsules = capsules;
        self.place_drawn();
        step
    }

    /// Each particle's skinned place in the anchor's space.
    fn skin_targets(&mut self, frames: &[Frame], to_anchor: Frame) {
        self.bone_matrices.clear();
        let anchor = self.pattern.anchor;
        self.bone_matrices.extend(
            (self.pattern.bones.iter())
                .map(|bone| bone.matrix(|node| to_anchor.then(frames[node]), anchor)),
        );
        for (target, (place, skin)) in
            (self.targets.iter_mut()).zip(self.pattern.places.iter().zip(&self.pattern.skins))
        {
            *target = skinned(&self.bone_matrices, skin, |m| m.transform_point3(*place));
        }
    }

    fn advance(
        &mut self,
        seconds: f32,
        anchor: Frame,
        capsules: &[Capsule],
        floor: Option<f32>,
    ) -> ClothStep {
        let jumped = self.before.as_ref().is_none_or(|before| {
            before.anchor.translation.distance(anchor.translation) > self.settings.teleport
        });
        let bad_time = !seconds.is_finite() || !(0.0..=1.0).contains(&seconds);
        if jumped || bad_time {
            self.start_over(anchor, capsules);
            return ClothStep {
                substeps: 0,
                reset: true,
            };
        }
        if seconds == 0.0 {
            return ClothStep::default();
        }
        let most = self.settings.most.max(1);
        let rate = self.paced(seconds, anchor, capsules);
        self.passes = ((self.settings.rate / rate).round() as u32).max(1);
        // The longest frame that a step solves stays the same at every rate.
        let most = most.div_ceil(self.passes);
        let (substeps, h, span) = schedule(&mut self.carried, seconds, rate, most);
        self.waist_slide = WAIST_SPEED * h * substeps as f32;
        let before = self
            .before
            .take()
            .expect("a step after the first has the frame before");
        self.tangles_due += seconds;
        if self.tangles_due * TANGLE_RATE > 0.999 {
            self.tangles_due = 0.0;
            self.find_tangles();
        }
        for k in 0..substeps {
            let share = |k: u32| match span {
                Some(due) => (k as f32 * h / due).min(1.0),
                None => k as f32 / substeps as f32,
            };
            self.substep(
                &before,
                (anchor, capsules, floor),
                (share(k), share(k + 1)),
                h,
            );
        }
        self.before = Some(before);
        let finite = (self.positions.iter())
            .chain(&self.previous)
            .all(|p| p.is_finite());
        if !finite {
            self.start_over(anchor, capsules);
            return ClothStep {
                substeps,
                reset: true,
            };
        }
        match span {
            Some(due) => {
                // The last substep can end up to one substep before the
                // frame, where the body is drawn. The particles that
                // `held_pinned` pinned lie on the legs, so they are drawn on
                // the legs at the frame's end, out of the body.
                for &k in &self.pattern.held {
                    let k = k as usize;
                    self.positions[k] = self.targets[k] + self.pinned_offsets[k];
                }
                std::mem::swap(&mut self.targets_now, &mut self.targets);
                self.capsules_tmp.clear();
                self.capsules_tmp.extend_from_slice(capsules);
                std::mem::swap(&mut self.capsules_now, &mut self.capsules_tmp);
                self.turn_capsules();
                let floor = floor_plane(floor, anchor);
                self.collide(floor, true);
                std::mem::swap(&mut self.targets_now, &mut self.targets);
                std::mem::swap(&mut self.capsules_now, &mut self.capsules_tmp);
                self.remember_part(anchor, capsules, (substeps as f32 * h / due).min(1.0))
            }
            None => self.remember(anchor, capsules),
        }
        ClothStep {
            substeps,
            reset: false,
        }
    }

    /// The substeps a second for a frame `seconds` long that ends with the
    /// body at `anchor` and `capsules`: `Settings::rate` at most, and fewer
    /// while the body moves slowly. The speed is the fastest end of a
    /// capsule in the anchor's space, plus the anchor's turn in the world at
    /// 1 m from it. Above `FAST` it asks for `FULL` substeps a second,
    /// above `SLOW` for half of them, and below for a quarter.
    ///
    /// The rate rises as soon as the body is faster, and falls only after
    /// the body has been slower for `CALM`. A sword stroke that slows
    /// between two swings therefore keeps its rate. The switch `steady`
    /// keeps `Settings::rate`, to compare.
    fn paced(&mut self, seconds: f32, anchor: Frame, capsules: &[Capsule]) -> f32 {
        let Some(before) = &self.before else {
            return self.settings.rate;
        };
        if self.steady {
            return self.settings.rate;
        }
        let limb = (capsules.iter().zip(&before.capsules))
            .map(|(now, was)| {
                (now.ends[0].distance(was.ends[0])).max(now.ends[1].distance(was.ends[1]))
            })
            .fold(0.0, f32::max);
        let turn = before.anchor.rotation.angle_between(anchor.rotation);
        let speed = (limb + turn) / seconds.max(1e-4);
        let asked = if speed > FAST {
            FULL
        } else if speed > SLOW {
            FULL / 2.0
        } else {
            FULL / 4.0
        };
        if asked >= self.pace.0 {
            self.pace = (asked, 0.0);
        } else {
            self.pace.1 += seconds;
            if self.pace.1 > CALM {
                self.pace = (asked, 0.0);
            }
        }
        self.pace.0.min(self.settings.rate)
    }

    fn start_over(&mut self, anchor: Frame, capsules: &[Capsule]) {
        self.pace = (FULL, 0.0);
        self.tangles_due = f32::INFINITY;
        self.pinned_ways.fill([None; 2]);
        self.drawn_ways.fill([None; 2]);
        self.waist_slide = f32::INFINITY;
        for (index, (&w, &target)) in self.pattern.weights.iter().zip(&self.targets).enumerate() {
            self.pinned_offsets[index] = match w == 0.0 {
                true => {
                    out_of_thighs(
                        target,
                        &self.pattern.pinned_thighs[index],
                        capsules,
                        &mut self.pinned_ways[index],
                    ) - target
                }
                false => Vec3::ZERO,
            };
            self.positions[index] = target + self.pinned_offsets[index];
        }
        self.previous.clone_from(&self.positions);
        self.capsules_now.clear();
        self.capsules_now.extend_from_slice(capsules);
        self.h_was = 1.0 / self.settings.rate;
        self.carried = 0.0;
        self.remember(anchor, capsules);
    }

    fn remember(&mut self, anchor: Frame, capsules: &[Capsule]) {
        let before = self.before.get_or_insert_with(|| Before {
            anchor,
            targets: Vec::new(),
            capsules: Vec::new(),
        });
        before.anchor = anchor;
        before.targets.clone_from(&self.targets);
        before.capsules.clear();
        before.capsules.extend_from_slice(capsules);
    }

    /// The body `share` of the way from the frame before to this frame,
    /// kept as the frame before, where the last substep ended.
    fn remember_part(&mut self, anchor: Frame, capsules: &[Capsule], share: f32) {
        let parted = (self.before.as_mut())
            .is_some_and(|before| before.part((anchor, &self.targets, capsules), share));
        if !parted {
            self.remember(anchor, capsules);
        }
    }

    fn substep(
        &mut self,
        before: &Before,
        (anchor, capsules, floor): (Frame, &[Capsule], Option<f32>),
        (from, to): (f32, f32),
        h: f32,
    ) {
        let anchor_from = blend(before.anchor, anchor, from);
        let anchor_to = blend(before.anchor, anchor, to);
        // Narrow active air puffs to those reaching this pattern's bounding
        // sphere around the anchor before the per-particle aerodynamic loop.
        self.air
            .filter_near(anchor_to.translation, self.pattern.rest_radius);
        let floor = floor_plane(floor, anchor_to);
        let delta = anchor_to.inverse().then(anchor_from);
        let felt = limited(delta, &self.settings);
        let inertia = self.fabric.inertia;
        // A pinned particle is carried too, although its skinned place
        // replaces it below. Its move in the substep is measured as a free
        // particle's is, so the edge damping and the friction against the
        // cloth do not read the body's own movement as sliding.
        if inertia > 0.0 {
            for (index, &w) in self.pattern.weights.iter().enumerate() {
                let carried = |p: Vec3| p + (felt.point(p) - p) * inertia;
                self.positions[index] = carried(self.positions[index]);
                if w > 0.0 {
                    self.previous[index] = carried(self.previous[index]);
                }
            }
        }
        for (index, target) in self.targets_now.iter_mut().enumerate() {
            *target = before.targets[index].lerp(self.targets[index], to);
        }
        std::mem::swap(&mut self.capsules_was, &mut self.capsules_now);
        self.capsules_now.clear();
        if before.capsules.len() == capsules.len() {
            self.capsules_now.extend(
                before
                    .capsules
                    .iter()
                    .zip(capsules)
                    .map(|(a, b)| a.lerp(b, to)),
            );
        }
        self.turn_capsules();
        normals_of(&self.pattern.triangles, &self.positions, &mut self.normals);
        // The switch `nudge` changes gravity by millionths, which no one can
        // see. A replay is chaotic, so its counts under a few nudges show how
        // much a change that does nothing moves them.
        let gravity = anchor_to.rotation.inverse() * self.settings.gravity * self.nudge_scale;
        self.air.tick(h);
        let to_anchor = anchor_to.rotation.inverse();
        let keep = (-self.fabric.damping * h).exp();
        let still_air = self.air.is_still();
        let same_frame = inertia == 1.0 && felt == delta;
        const WAKE_MIN_SPEED: f32 = 0.5;
        const WAKE_FULL_SPEED: f32 = 2.5;
        const WAKE_SHARE: f32 = 0.38;
        let body_vel_local = to_anchor * ((anchor_to.translation - anchor_from.translation) / h);
        let wake_speed = body_vel_local.length();
        let wake = (wake_speed > WAKE_MIN_SPEED).then(|| {
            let t = ((wake_speed - WAKE_MIN_SPEED) / (WAKE_FULL_SPEED - WAKE_MIN_SPEED))
                .clamp(0.0, 1.0);
            let amp = wake_speed * (t * t * (3.0 - 2.0 * t)) * WAKE_SHARE;
            let flow = -body_vel_local / wake_speed;
            let up = (to_anchor * Vec3::Z).normalize_or(Vec3::Z);
            let side = flow
                .cross(up)
                .try_normalize()
                .unwrap_or_else(|| flow.any_orthonormal_vector());
            let up_perp = side.cross(flow);
            (amp, flow, side, up_perp, self.air.clock())
        });
        let weights = &self.pattern.weights;
        for (index, &w) in weights.iter().enumerate() {
            let start = self.positions[index];
            if w == 0.0 {
                self.previous[index] = start;
                self.positions[index] = slide_out_of_thighs(
                    self.targets_now[index],
                    (&self.pattern.pinned_thighs[index], &self.capsules_now),
                    (
                        &mut self.pinned_ways[index],
                        &mut self.pinned_offsets[index],
                    ),
                    WAIST_SPEED * h,
                );
                continue;
            }
            let mut velocity = (start - self.previous[index]) / self.h_was * keep + gravity * h;
            if self.fabric.aero > 0.0
                && let Some(face) = self.normals[index].try_normalize()
            {
                // A particle's speed is against the world for the share of
                // the anchor's movement it feels (`Fabric::inertia`), so the
                // air moves only by the rest of that movement.
                let mut air = if still_air && same_frame {
                    Vec3::ZERO
                } else {
                    let wind = if still_air {
                        Vec3::ZERO
                    } else {
                        to_anchor * self.air.at(anchor_to.point(start))
                    };
                    if same_frame {
                        wind
                    } else {
                        let felt_move = (felt.point(start) - start) * inertia;
                        (delta.point(start) - start - felt_move) / h + wind
                    }
                };
                if let Some((wake_amp, flow, side, up_perp, clock)) = wake {
                    let s = start.dot(flow);
                    let u = start.dot(side);
                    let waves = wide::f32x4::new([
                        5.2 * s - 11.5 * clock + 1.6 * u,
                        9.0 * s - 19.5 * clock - 3.2 * u + 1.3,
                        4.5 * s - 9.5 * clock - 2.4 * u + 2.1,
                        8.2 * s - 17.0 * clock + 3.8 * u + 0.5,
                    ])
                    .sin()
                    .to_array();
                    let wave_v = 0.65 * waves[0] + 0.35 * waves[1];
                    let wave_s = 0.60 * waves[2] + 0.40 * waves[3];
                    air += up_perp * (wave_v * wake_amp) + side * (wave_s * wake_amp * 0.75);
                }
                let lift = self.pattern.lifts[index];
                velocity = aerodynamic(
                    velocity,
                    air,
                    face,
                    (self.fabric.aero, self.fabric.along, lift),
                    h,
                );
            }
            self.previous[index] = start;
            self.positions[index] = start + velocity * h;
        }
        self.constrain_all(h);
        self.limit();
        // The body pushes the cloth before the cloth keeps off itself, so
        // the body cannot push one layer through another and leave it there.
        self.collide(floor, false);
        // A garment without its own collision (`Values::self_collision`)
        // keeps off the body but not off the rest of the cloth.
        self.ticks = self.ticks.wrapping_add(1);
        let every = (self.settings.rate / self.passes as f32 / SELF_RATE).round() as u32;
        if self.ticks.is_multiple_of(every.max(1)) {
            self.unpushed_at.clear();
            self.unpushed_at
                .extend((self.pattern.unpushed.iter()).map(|&k| self.positions[k as usize]));
            self.separate();
            self.respond_contacts(delta, felt);
            for (&k, &at) in self.pattern.unpushed.iter().zip(&self.unpushed_at) {
                self.positions[k as usize] = at;
            }
        } else {
            self.respond_contacts(delta, felt);
        }
        self.h_was = h;
    }

    /// Passes over the edges and the bends, then the edges' damping.
    fn constrain_all(&mut self, h: f32) {
        let passes = self.passes;
        if passes == 0 {
            return;
        }
        let scale = 1.0 / (h * h);
        let stretch_alpha = self.fabric.stretch * scale;
        let bend_alpha = self.fabric.bend * scale;
        let untangle = self.fabric.untangle * scale;
        let damped = 1.0 - (-self.fabric.edge_damping * h).exp();
        self.places.load(&self.positions);
        if damped > 0.0 || self.pattern.fold_fours.any_damping() {
            self.places_before.load(&self.previous);
        }
        for _ in 0..passes {
            self.constrain_pass(h, stretch_alpha, bend_alpha, untangle, damped);
        }
        self.places.store(&mut self.positions);
    }

    /// One pass over the edges and the bends, then the edges' damping. The
    /// edges and the bends are solved four at a time (`fours`), which moves
    /// the particles exactly as solving them one by one does.
    fn constrain_pass(
        &mut self,
        h: f32,
        stretch_alpha: f32,
        bend_alpha: f32,
        untangle: f32,
        damped: f32,
    ) {
        self.pattern
            .edge_fours
            .keep_distance(&mut self.places, stretch_alpha);
        self.pattern
            .fold_fours
            .keep_fold((&mut self.places, &self.places_before), bend_alpha, h);
        let weights = &self.pattern.weights;
        let contacts = &self.pattern.collision.contacts;
        let cap_count = self.pattern.cap_count;
        let use_fast = cap_count <= 64 && self.capsules_now.len() == cap_count;
        for &index_u32 in &self.pattern.thigh_side_particles {
            let index = index_u32 as usize;
            let w = weights[index];
            let at = self.places.at(index);
            let c_start = self.pattern.particle_contact_starts[index] as usize;
            let c_end = self.pattern.particle_contact_starts[index + 1] as usize;
            let p_contacts = &self.pattern.particle_contacts[c_start..c_end];
            let across = p_contacts.iter().filter(|pc| pc.has_side()).any(|pc| {
                let c = pc.capsule as usize;
                self.capsules_now.get(c).is_some_and(|capsule| {
                    let sc = &self.posed_caps.scalar[c];
                    let share = (at - sc.a).dot(sc.ab) * sc.inv_len_sq;
                    share > -1e-4
                        && share < 1.0001
                        && turned(Some(pc.side), self.turns.get(c))
                            .is_some_and(|side| on_far_half(at, side, capsule))
                })
            });
            if across {
                let goal = if use_fast {
                    let slot_row = &self.pattern.particle_capsule_slot
                        [index * cap_count..(index + 1) * cap_count];
                    clear_of_fast(
                        self.targets_now[index],
                        at,
                        p_contacts,
                        slot_row,
                        (&self.capsules_now, &self.posed_caps, &self.turns),
                    )
                } else {
                    clear_of(
                        self.targets_now[index],
                        at,
                        (&contacts[index], &self.pattern.sides[index]),
                        (&self.capsules_now, &self.turns),
                    )
                };
                self.places
                    .set(index, at - (at - goal) * (w / (w + untangle)));
            }
        }
        if damped > 0.0 {
            self.pattern
                .edge_fours
                .damp(&mut self.places, &self.places_before, damped);
        }
    }

    /// The most a particle moves in one substep, then the hard limits:
    /// each edge's most stretch and the tethers. A particle of a legs skirt
    /// also keeps within `path * hang / (1 - hang)` of its skinned place,
    /// with its path from the pinned band and its share `hang` that hangs
    /// from the anchor (`Pattern::hangs`). One that hangs wholly is free,
    /// and one that does not hang stays on its leg.
    fn limit(&mut self) {
        let Cloth {
            pattern,
            fabric,
            settings,
            positions,
            previous,
            targets_now,
            capsules_now,
            posed_caps,
            turns,
            passes,
            ..
        } = self;
        let weights = &pattern.weights;
        let max_step = settings.max_step * (*passes as f32);
        for &index_u32 in &pattern.free_particles {
            let index = index_u32 as usize;
            let start = previous[index];
            positions[index] = start + (positions[index] - start).clamp_length_max(max_step);
        }
        let most = 1.0 + fabric.most_stretch;
        for &edge in &pattern.active_edges {
            let (a, b) = (edge.a as usize, edge.b as usize);
            let between = positions[b] - positions[a];
            let limit = edge.rest * most;
            if between.length_squared() > limit * limit {
                let length = between.length();
                if length > limit && length >= 1e-9 {
                    let way = between / length;
                    let lambda = -(length - limit) * edge.inv_w_sum;
                    positions[a] -= way * (lambda * edge.wa);
                    positions[b] += way * (lambda * edge.wb);
                }
            }
        }
        for &tether in &pattern.tethers {
            let (a, b) = (tether.a as usize, tether.b as usize);
            let between = positions[b] - positions[a];
            let limit = tether.rest;
            if between.length_squared() > limit * limit {
                let length = between.length();
                if length > limit {
                    keep_distance_len(positions, weights, (a, b), between, length, limit, 0.0);
                }
            }
        }
        // A legs skirt's skinned places can lie inside a thigh, where the
        // collision does not let the particle go. The reach is measured from
        // the skinned place moved out of the particle's capsules, so the two
        // do not fight.
        let cap_count = pattern.cap_count;
        let use_fast = cap_count <= 64 && capsules_now.len() == cap_count;
        for &(index_u32, reach) in &pattern.hang_limited {
            let index = index_u32 as usize;
            let target = if use_fast {
                let c_start = pattern.particle_contact_starts[index] as usize;
                let c_end = pattern.particle_contact_starts[index + 1] as usize;
                let p_contacts = &pattern.particle_contacts[c_start..c_end];
                let slot_row =
                    &pattern.particle_capsule_slot[index * cap_count..(index + 1) * cap_count];
                clear_of_fast(
                    targets_now[index],
                    positions[index],
                    p_contacts,
                    slot_row,
                    (capsules_now, posed_caps, turns),
                )
            } else {
                clear_of(
                    targets_now[index],
                    positions[index],
                    (&pattern.collision.contacts[index], &pattern.sides[index]),
                    (capsules_now, turns),
                )
            };
            let off = positions[index] - target;
            positions[index] = target + off.clamp_length_max(reach);
        }
    }

    /// Fills `turns` with how far each capsule of `capsules_now` has
    /// turned from rest, or `None` when it has turned more than
    /// `MOST_TURNED` allows. Each substep fills it again before reading it.
    fn turn_capsules(&mut self) {
        self.turns.clear();
        self.turns
            .extend(
                (self.capsules_now.iter().zip(&self.pattern.axes)).map(|(capsule, &rest)| {
                    let axis = (capsule.ends[1] - capsule.ends[0]).try_normalize()?;
                    (axis.dot(rest) > MOST_TURNED).then(|| Quat::from_rotation_arc(rest, axis))
                }),
            );
        self.posed_caps
            .fill(&self.capsules_now, &self.pattern.capsule_max_radius_sq);
    }

    /// Each free particle kept `Fabric::fold` from the sheet's triangles
    /// that it is not a corner of, on the side it was on when the substep
    /// started.
    fn separate(&mut self) {
        let Cloth {
            pattern,
            fabric,
            positions,
            previous,
            grid,
            tangled,
            has_tangles,
            ..
        } = self;
        let (triangles, weights) = (&pattern.triangles, &pattern.weights);
        let cell_size = (pattern.mean_edge + 2.0 * fabric.fold).max(1e-3);
        grid.fill(triangles, positions, fabric.fold, cell_size);
        let FlatGrid {
            inv_size,
            starts,
            counts,
            flat,
            ..
        } = &**grid;
        let inv_size = *inv_size;
        let flat = flat.as_slice();
        let triangles = triangles.as_slice();
        let any_tangled = *has_tangles;
        let fold_sq_eps = fabric.fold * fabric.fold * 1.001;
        for &index_u32 in &pattern.free_particles {
            let index = index_u32 as usize;
            let w = weights[index];
            let p0 = positions[index];
            let cell = (Vec3A::from(p0) * inv_size).floor().as_ivec3().to_array();
            let bucket = hash(cell) as usize;
            let s = starts[bucket] as usize;
            let e = counts[bucket] as usize;
            if s == e {
                continue;
            }
            let p_tangled = any_tangled && tangled[index];
            for ft in &flat[s..e] {
                if !((p0.z >= ft.z_lo)
                    & (p0.z <= ft.z_hi)
                    & (p0.x >= ft.x_lo)
                    & (p0.x <= ft.x_hi)
                    & (p0.y >= ft.y_lo)
                    & (p0.y <= ft.y_hi))
                {
                    continue;
                }
                let t = ft.tri as usize;
                let corners = triangles[t];
                if corners[0] == index_u32
                    || corners[1] == index_u32
                    || corners[2] == index_u32
                    || (p_tangled
                        && (tangled[corners[0] as usize]
                            || tangled[corners[1] as usize]
                            || tangled[corners[2] as usize]))
                {
                    continue;
                }
                let [a, b, c] = [
                    corners[0] as usize,
                    corners[1] as usize,
                    corners[2] as usize,
                ];
                let (pa, pb, pc) = (positions[a], positions[b], positions[c]);
                let cross = (pb - pa).cross(pc - pa);
                let cross_len_sq = cross.length_squared();
                if cross_len_sq == 0.0 {
                    continue;
                }
                let p = positions[index];
                let h_scaled = (p - pa).dot(cross);
                if h_scaled * h_scaled > fold_sq_eps * cross_len_sq {
                    continue;
                }
                let Some(normal) = cross.try_normalize() else {
                    continue;
                };
                let height = (p - pa).dot(normal);
                if height.abs() > fabric.fold {
                    continue;
                }
                let Some(shares) = inside(p - normal * height, pa, pb, pc) else {
                    continue;
                };
                let (qa, qb, qc) = (previous[a], previous[b], previous[c]);
                let was = (previous[index] - qa).dot((qb - qa).cross(qc - qa));
                let side = if was < 0.0 { -1.0 } else { 1.0 };
                let gap = side * height - fabric.fold;
                if gap >= 0.0 {
                    continue;
                }
                let corner_weights = [weights[a], weights[b], weights[c]];
                let sum = w
                    + (0..3)
                        .map(|k| shares[k] * shares[k] * corner_weights[k])
                        .sum::<f32>();
                if sum < 1e-9 {
                    continue;
                }
                let lambda = -gap / sum;
                let way = normal * side;
                let mut surface_moved = Vec3::ZERO;
                for (k, corner) in [a, b, c].into_iter().enumerate() {
                    positions[corner] -= way * (lambda * corner_weights[k] * shares[k]);
                    surface_moved += (positions[corner] - previous[corner]) * shares[k];
                }
                positions[index] += way * (lambda * w);
                let relative = positions[index] - previous[index] - surface_moved;
                let sliding = relative - way * relative.dot(way);
                let length = sliding.length();
                if length > 1e-9 {
                    let brake = (fabric.self_friction * (-gap)).min(length) / length;
                    positions[index] -= sliding * brake;
                }
            }
        }
        self.separate_edges();
    }

    /// Each pair of edges kept `Fabric::fold` apart, on the side each was
    /// on of the other when the substep started (Bridson, Fedkiw and
    /// Anderson, "Robust treatment of collisions, contact and friction for
    /// cloth animation", 2002). The sheet's triangles are about 8 cm wide
    /// and the cloth 1.2 cm thick, so two edges crossing each other pass
    /// between the particles that `separate` keeps off the triangles.
    ///
    /// Two edges that the skin lays closer than that keep only as far apart
    /// as the skin lays them. Revan's cape, drawn in his torso mesh behind
    /// his shoulders, lies that close to the torso. Pushed 1.2 cm apart in
    /// every substep and pulled back by its edges, it shot out and back
    /// every frame.
    fn separate_edges(&mut self) {
        let Cloth {
            pattern,
            fabric,
            positions,
            previous,
            segments,
            edge_sweep,
            edge_pairs_at,
            edge_boxes,
            start_boxes,
            edge_pair_starts,
            edge_pairs,
            tangled,
            has_tangles,
            targets_now,
            ..
        } = self;
        let any_tangled = *has_tangles;
        let weights = &pattern.weights;
        let kept = &pattern.edges_apart[..];
        if !kept.contains(&true) {
            return;
        }
        let mut pairing = Pairing {
            sweep: edge_sweep,
            at: edge_pairs_at,
            starts: edge_pair_starts,
            pairs: edge_pairs,
        };
        let mut max_len_sq = 0.0f32;
        for (e, edge) in pattern.edges.iter().enumerate() {
            let (pa, pb) = (positions[edge.a as usize], positions[edge.b as usize]);
            let min_v = pa.min(pb);
            let max_v = pa.max(pb);
            edge_boxes[e] = [min_v.z, max_v.z, min_v.x, max_v.x, min_v.y, max_v.y];
            max_len_sq = max_len_sq.max(pa.distance_squared(pb));
        }
        start_boxes.copy_from_slice(edge_boxes);
        if pairing.moved(positions, None) {
            pairing.find((segments, kept, &pattern.edge_free), positions, fabric.fold);
        }
        let fold_sq = fabric.fold * fabric.fold;
        let fold_sq_eps = fold_sq * 1.001;
        let fold_grow = fold_sq_eps.sqrt() + 1e-4;
        let mut reach: Option<f32> = None;
        for (i, edge) in pattern.edges.iter().enumerate() {
            if pairing.starts[i] == pairing.starts[i + 1] {
                continue;
            }
            let (a, b) = (edge.a as usize, edge.b as usize);
            let middle = (positions[a] + positions[b]) / 2.0;
            let mut ib = edge_boxes[i];
            let mut i_lo_z = ib[0] - fold_grow;
            let mut i_hi_z = ib[1] + fold_grow;
            let mut i_lo_x = ib[2] - fold_grow;
            let mut i_hi_x = ib[3] + fold_grow;
            let mut i_lo_y = ib[4] - fold_grow;
            let mut i_hi_y = ib[5] + fold_grow;
            let mut after = i;
            'gather: loop {
                let (first, last) = (pairing.starts[i] as usize, pairing.starts[i + 1] as usize);
                let slice = &pairing.pairs[first..last];
                let start_idx = if after == i {
                    0
                } else {
                    slice.partition_point(|&x| (x as usize) <= after)
                };
                for &j_u16 in &slice[start_idx..] {
                    let j = j_u16 as usize;
                    let jb = edge_boxes[j];
                    if !((jb[0] <= i_hi_z)
                        & (jb[1] >= i_lo_z)
                        & (jb[2] <= i_hi_x)
                        & (jb[3] >= i_lo_x)
                        & (jb[4] <= i_hi_y)
                        & (jb[5] >= i_lo_y))
                    {
                        continue;
                    }
                    let [c, d, _] = [
                        segments[j][0] as usize,
                        segments[j][1] as usize,
                        segments[j][2] as usize,
                    ];
                    if any_tangled && (tangled[a] || tangled[b]) && (tangled[c] || tangled[d]) {
                        continue;
                    }
                    let r = *reach.get_or_insert_with(|| max_len_sq.sqrt() / 2.0 + fabric.fold);
                    let sb = start_boxes[j];
                    if middle.z < sb[0] - r
                        || middle.z > sb[1] + r
                        || middle.x < sb[2] - r
                        || middle.x > sb[3] + r
                        || middle.y < sb[4] - r
                        || middle.y > sb[5] + r
                    {
                        continue;
                    }
                    let gx = (ib[2] - jb[3]).max(jb[2] - ib[3]).max(0.0);
                    let gy = (ib[4] - jb[5]).max(jb[4] - ib[5]).max(0.0);
                    let gz = (ib[0] - jb[1]).max(jb[0] - ib[1]).max(0.0);
                    if gx * gx + gy * gy + gz * gz > fold_sq_eps {
                        continue;
                    }
                    let (pa, pb) = (positions[a], positions[b]);
                    let (pc, pd) = (positions[c], positions[d]);
                    let ends = [a, b, c, d];
                    let w = ends.map(|k| weights[k]);
                    let (s, on_ab, on_cd) = closest_between((pa, pb), (pc, pd));
                    let apart = on_ab - on_cd;
                    if apart.length_squared() > fold_sq {
                        continue;
                    }
                    let cd = pd - pc;
                    let t = match cd.length_squared() {
                        0.0 => 0.0,
                        long => ((on_cd - pc).dot(cd) / long).clamp(0.0, 1.0),
                    };
                    let was = previous[a].lerp(previous[b], s) - previous[c].lerp(previous[d], t);
                    let Some(way) = was.try_normalize().or_else(|| apart.try_normalize()) else {
                        continue;
                    };
                    let skinned = targets_now[a].lerp(targets_now[b], s)
                        - targets_now[c].lerp(targets_now[d], t);
                    let fold = fabric.fold.min(skinned.length());
                    let gap = apart.dot(way) - fold;
                    if gap >= 0.0 {
                        continue;
                    }
                    let shares = [1.0 - s, s, -(1.0 - t), -t];
                    let sum: f32 = (0..4).map(|k| shares[k] * shares[k] * w[k]).sum();
                    if sum < 1e-9 {
                        continue;
                    }
                    // No end moves farther than the edges overlap. Two edges
                    // meeting next to a pinned end moved the free end by the
                    // overlap over its share of the meeting: Revan's front flap
                    // threw one of its particles 3.8 m in his back flip.
                    for k in 0..4 {
                        let share = (w[k] * shares[k] / sum).clamp(-1.0, 1.0);
                        positions[ends[k]] += way * (-gap * share);
                    }
                    for &moved in &ends {
                        let es = pattern.vertex_edge_starts[moved] as usize;
                        let ee = pattern.vertex_edge_starts[moved + 1] as usize;
                        for &e_u32 in &pattern.vertex_edges[es..ee] {
                            let e = e_u32 as usize;
                            let edge_e = pattern.edges[e];
                            let pa_e = positions[edge_e.a as usize];
                            let pb_e = positions[edge_e.b as usize];
                            let min_v = pa_e.min(pb_e);
                            let max_v = pa_e.max(pb_e);
                            edge_boxes[e] = [min_v.z, max_v.z, min_v.x, max_v.x, min_v.y, max_v.y];
                        }
                    }
                    ib = edge_boxes[i];
                    i_lo_z = ib[0] - fold_grow;
                    i_hi_z = ib[1] + fold_grow;
                    i_lo_x = ib[2] - fold_grow;
                    i_hi_x = ib[3] + fold_grow;
                    i_lo_y = ib[4] - fold_grow;
                    i_hi_y = ib[5] + fold_grow;
                    if pairing.moved(positions, Some(&ends)) {
                        pairing.find((segments, kept, &pattern.edge_free), positions, fabric.fold);
                        after = j;
                        continue 'gather;
                    }
                }
                break;
            }
        }
    }

    /// Each free particle against the floor, the backstop and its capsules,
    /// then the response that takes away the push's speed (`respond`).
    ///
    /// The floor is one height under the body, and a leg stepping down a
    /// stair goes below it. Under a particle of a legs skirt whose skinned
    /// place lies lower, the floor drops to that place, by one stair at
    /// most. Otherwise the floor and the particle's hold near its leg
    /// (`limit`) pushed it back and forth each substep.
    /// With `held_only`, only the particles that `held_pinned` pinned, and
    /// not the triangles.
    fn collide(&mut self, floor: Option<(Vec3, f32)>, held_only: bool) {
        self.uncollided.clone_from(&self.positions);
        self.touched.fill(None);
        if !held_only {
            self.keep_edges_off_arms();
            self.keep_off_lines();
        }
        let Cloth {
            pattern,
            fabric,
            positions,
            targets_now,
            capsules_now,
            posed_caps,
            turns,
            touched,
            normals,
            collided,
            ..
        } = self;
        let collision = &pattern.collision;
        let cap_count = pattern.cap_count;
        let thick = fabric.thickness;
        let particles = match held_only {
            true => &pattern.held,
            false => &pattern.pushed,
        };
        let mut kept_r = [f32::NAN; 64];
        for &index_u32 in particles {
            let index = index_u32 as usize;
            let target = targets_now[index];
            let mut at = positions[index];
            if let Some((up, height)) = floor {
                let margin = thick.max(FLOOR_MARGIN);
                let drop = pattern.floor_drops[index];
                let height = height.min(target.dot(up) - margin).max(height - drop);
                let above = at.dot(up) - height;
                if above < margin {
                    at += up * (margin - above);
                    touched[index] = Some(Touched::floor(up));
                }
            }
            if let Some(contact) = collision.backstops[index]
                && !pattern.one_sided[index]
                && let Some(capsule) = capsules_now.get(contact.capsule)
            {
                let sc = &posed_caps.scalar[contact.capsule];
                let half_bound = contact.radius * 0.5 + 1e-4;
                if dist_sq_cap(at, sc) < half_bound * half_bound {
                    let was = at;
                    at = backstop(at, target, capsule, contact.now(capsule, target));
                    if at != was {
                        touched[index] = Touched::capsule(contact.capsule, capsule, at);
                    }
                }
            }
            let c_start = pattern.particle_contact_starts[index] as usize;
            let c_end = pattern.particle_contact_starts[index + 1] as usize;
            let p_contacts = &pattern.particle_contacts[c_start..c_end];
            if p_contacts.is_empty() {
                positions[index] = at;
                continue;
            }
            if cap_count <= 64 && capsules_now.len() == cap_count {
                let mask0 = posed_caps.near_mask(at);
                if mask0 == 0 {
                    positions[index] = at;
                    continue;
                }
                let at_initial = at;
                let mut outward: Option<Vec3> = None;
                let one_sided = pattern.one_sided[index];
                let slot_row =
                    &pattern.particle_capsule_slot[index * cap_count..(index + 1) * cap_count];
                // Clear only the entries we might touch.
                let mut used_mask = 0u64;
                let start0 = at;
                let mut pass0_moved = false;
                let mut mask = mask0;
                while mask != 0 {
                    let c = mask.trailing_zeros() as usize;
                    mask &= mask - 1;
                    let slot = slot_row[c];
                    if slot == u8::MAX {
                        continue;
                    }
                    let pc = p_contacts[slot as usize];
                    let sc = &posed_caps.scalar[c];
                    if dist_sq_cap(at, sc) >= pc.max_radius_sq {
                        continue;
                    }
                    let capsule = &capsules_now[c];
                    if one_sided && !on_own_side(at, target, capsule.ends) {
                        continue;
                    }
                    if (used_mask & (1u64 << c)) == 0 {
                        kept_r[c] = if pc.has_shape() {
                            pattern.body.keep_shaped(
                                c,
                                (pc.radius, pc.bare, pc.lower_leg()),
                                (capsule, sc.turn_inv),
                                (at_initial, target),
                                thick,
                            )
                        } else {
                            Contact {
                                capsule: c,
                                radius: pc.radius,
                                bare: pc.bare,
                            }
                            .now(capsule, target)
                        };
                        used_mask |= 1u64 << c;
                    }
                    let r = kept_r[c];
                    let was = at;
                    let along = if pc.lower_leg() {
                        let out_n =
                            *outward.get_or_insert_with(|| normals[index].normalize_or_zero());
                        out_along(at, capsule, r, out_n).unwrap_or(at)
                    } else {
                        at
                    };
                    at = pushed_out(along, target, capsule, r);
                    if at != was {
                        if pc.has_side()
                            && let Some(side) = turned(Some(pc.side), turns.get(c))
                            && on_far_half(at, side, capsule)
                        {
                            at = out_toward(at, side, capsule, r);
                        }
                        touched[index] = Touched::capsule(c, capsule, at);
                        pass0_moved = true;
                        mask = if c < 63 {
                            posed_caps.near_mask(at) & (!0u64 << (c + 1))
                        } else {
                            0
                        };
                    }
                }
                let mut pass1_moved = false;
                if at != start0 {
                    let mut mask = posed_caps.near_mask(at);
                    while mask != 0 {
                        let c = mask.trailing_zeros() as usize;
                        mask &= mask - 1;
                        let slot = slot_row[c];
                        if slot == u8::MAX {
                            continue;
                        }
                        let pc = p_contacts[slot as usize];
                        let sc = &posed_caps.scalar[c];
                        if dist_sq_cap(at, sc) >= pc.max_radius_sq {
                            continue;
                        }
                        let capsule = &capsules_now[c];
                        if one_sided && !on_own_side(at, target, capsule.ends) {
                            continue;
                        }
                        if (used_mask & (1u64 << c)) == 0 {
                            kept_r[c] = if pc.has_shape() {
                                pattern.body.keep_shaped(
                                    c,
                                    (pc.radius, pc.bare, pc.lower_leg()),
                                    (capsule, sc.turn_inv),
                                    (at_initial, target),
                                    thick,
                                )
                            } else {
                                Contact {
                                    capsule: c,
                                    radius: pc.radius,
                                    bare: pc.bare,
                                }
                                .now(capsule, target)
                            };
                            used_mask |= 1u64 << c;
                        }
                        let r = kept_r[c];
                        let was = at;
                        let along = if pc.lower_leg() {
                            let out_n =
                                *outward.get_or_insert_with(|| normals[index].normalize_or_zero());
                            out_along(at, capsule, r, out_n).unwrap_or(at)
                        } else {
                            at
                        };
                        at = pushed_out(along, target, capsule, r);
                        if at != was {
                            if pc.has_side()
                                && let Some(side) = turned(Some(pc.side), turns.get(c))
                                && on_far_half(at, side, capsule)
                            {
                                at = out_toward(at, side, capsule, r);
                            }
                            touched[index] = Touched::capsule(c, capsule, at);
                            pass1_moved = true;
                            mask = if c < 63 {
                                posed_caps.near_mask(at) & (!0u64 << (c + 1))
                            } else {
                                0
                            };
                        }
                    }
                }
                if one_sided || pass1_moved {
                    let final_mask = if pass0_moved || pass1_moved {
                        posed_caps.near_mask(at)
                    } else {
                        mask0
                    };
                    if final_mask.count_ones() >= 2 {
                        let mut m = final_mask;
                        let mut hits = [None::<Vec3>; 2];
                        let mut count = 0usize;
                        while m != 0 {
                            let c = m.trailing_zeros() as usize;
                            m &= m - 1;
                            let slot = slot_row[c];
                            if slot == u8::MAX {
                                continue;
                            }
                            let pc = p_contacts[slot as usize];
                            let sc = &posed_caps.scalar[c];
                            if dist_sq_cap(at, sc) >= pc.max_radius_sq {
                                continue;
                            }
                            let capsule = &capsules_now[c];
                            if (used_mask & (1u64 << c)) == 0 {
                                kept_r[c] = if pc.has_shape() {
                                    pattern.body.keep_shaped(
                                        c,
                                        (pc.radius, pc.bare, pc.lower_leg()),
                                        (capsule, sc.turn_inv),
                                        (at_initial, target),
                                        thick,
                                    )
                                } else {
                                    Contact {
                                        capsule: c,
                                        radius: pc.radius,
                                        bare: pc.bare,
                                    }
                                    .now(capsule, target)
                                };
                                used_mask |= 1u64 << c;
                            }
                            let r = kept_r[c];
                            let on_axis = closest_on_segment(at, capsule.ends[0], capsule.ends[1]);
                            if at.distance(on_axis) < r {
                                hits[count] = Some(on_axis);
                                count += 1;
                                if count == 2 {
                                    break;
                                }
                            }
                        }
                        if let [Some(one), Some(other)] = hits {
                            let apart = if one.distance(other) > MEETING {
                                (one - other).normalize_or_zero()
                            } else {
                                Vec3::ZERO
                            };
                            let middle = (one + other) / 2.0;
                            let across = |p: Vec3| {
                                let off = p - middle;
                                (off - apart * off.dot(apart)).try_normalize()
                            };
                            if let Some(way) = across(at).or_else(|| across(target)) {
                                for pc in p_contacts {
                                    let c = pc.capsule as usize;
                                    let sc = &posed_caps.scalar[c];
                                    if dist_sq_cap(at, sc) >= pc.max_radius_sq {
                                        continue;
                                    }
                                    let posed = &capsules_now[c];
                                    if (used_mask & (1u64 << c)) == 0 {
                                        kept_r[c] = if pc.has_shape() {
                                            pattern.body.keep_shaped(
                                                c,
                                                (pc.radius, pc.bare, pc.lower_leg()),
                                                (posed, sc.turn_inv),
                                                (at_initial, target),
                                                thick,
                                            )
                                        } else {
                                            Contact {
                                                capsule: c,
                                                radius: pc.radius,
                                                bare: pc.bare,
                                            }
                                            .now(posed, target)
                                        };
                                        used_mask |= 1u64 << c;
                                    }
                                    if let Some(out) = out_along(at, posed, kept_r[c], way) {
                                        at = out;
                                        touched[index] = Some(Touched {
                                            capsule: Some(c),
                                            normal: way,
                                            along: axis_share(at, posed),
                                        });
                                    }
                                }
                            }
                        }
                    }
                }
            } else {
                // Fallback for rigs with > 64 body parts.
                let outward = normals[index].normalize_or_zero();
                let mut local_contacts: Vec<Contact> = p_contacts
                    .iter()
                    .map(|pc| {
                        let c = pc.capsule as usize;
                        let r = capsules_now.get(c).map_or(pc.radius, |posed| {
                            pattern.body.keep(
                                &Contact {
                                    capsule: c,
                                    radius: pc.radius,
                                    bare: pc.bare,
                                },
                                (c, posed),
                                (at, target),
                                thick,
                            )
                        });
                        Contact {
                            capsule: c,
                            radius: r,
                            bare: pc.bare,
                        }
                    })
                    .collect();
                for _ in 0..CONTACT_PASSES {
                    let start = at;
                    for (contact, pc) in local_contacts.iter().zip(p_contacts) {
                        let Some(capsule) = capsules_now.get(contact.capsule) else {
                            continue;
                        };
                        if pattern.one_sided[index] && !on_own_side(at, target, capsule.ends) {
                            continue;
                        }
                        let was = at;
                        let along = pc
                            .lower_leg()
                            .then(|| out_along(at, capsule, contact.radius, outward))
                            .flatten()
                            .unwrap_or(at);
                        at = pushed_out(along, target, capsule, contact.radius);
                        if at != was
                            && pc.has_side()
                            && let Some(side) = turned(Some(pc.side), turns.get(contact.capsule))
                            && on_far_half(at, side, capsule)
                        {
                            at = out_toward(at, side, capsule, contact.radius);
                        }
                        if at != was {
                            touched[index] = Touched::capsule(contact.capsule, capsule, at);
                        }
                    }
                    if at == start {
                        break;
                    }
                }
                if let Some(way) = between(at, target, &local_contacts, capsules_now) {
                    for contact in &local_contacts {
                        if let Some(posed) = capsules_now.get(contact.capsule)
                            && let Some(out) = out_along(at, posed, contact.radius, way)
                        {
                            at = out;
                            touched[index] = Some(Touched {
                                capsule: Some(contact.capsule),
                                normal: way,
                                along: axis_share(at, posed),
                            });
                        }
                    }
                }
                local_contacts.clear();
            }
            positions[index] = at;
        }
        collided.clone_from(positions);
    }

    /// Each edge between two cape particles kept off the arms and the
    /// hands, as far as its ends keep from them, so that an
    /// arm cannot pass between the particles. Kept off by its particles
    /// alone, a cape let a forearm through the middle of its triangles, and
    /// then hung on it. An edge keeps off an arm only on the side where its
    /// skinned place lies, as its particles do.
    fn keep_edges_off_arms(&mut self) {
        let Cloth {
            pattern,
            positions,
            targets_now,
            capsules_now,
            posed_caps,
            settings,
            touched,
            ..
        } = self;
        for aec in &pattern.arm_edge_contacts {
            let c = aec.capsule as usize;
            let Some(arm) = capsules_now.get(c) else {
                continue;
            };
            let (a, b) = (aec.a as usize, aec.b as usize);
            let (pa, pb) = (positions[a], positions[b]);
            let radius = aec.radius;
            let grow = Vec3::splat(radius);
            let sc = &posed_caps.scalar[c];
            if sc.low.cmpgt(pa.max(pb) + grow).any() || sc.high.cmplt(pa.min(pb) - grow).any() {
                continue;
            }
            let [p, q] = arm.ends;
            let (share, on_edge, on_line) = closest_between((pa, pb), (p, q));
            let away = on_edge - on_line;
            let dist_sq = away.length_squared();
            if dist_sq >= radius * radius || dist_sq < 1e-12 {
                continue;
            }
            let distance = dist_sq.sqrt();
            if distance >= radius || distance < 1e-6 {
                continue;
            }
            let (_, goal_edge, goal_line) =
                closest_between((targets_now[a], targets_now[b]), (p, q));
            if (goal_edge - goal_line).dot(away) < 0.0 {
                continue;
            }
            let way = away / distance;
            let depth = (radius - distance).min(settings.max_step);
            let (wa, wb) = (pattern.weights[a], pattern.weights[b]);
            let (wa, wb) = (wa * (1.0 - share), wb * share);
            let sum = wa * (1.0 - share) + wb * share;
            if sum < 1e-9 {
                continue;
            }
            let along = axis_share(on_line, arm);
            for (k, w) in [(a, wa), (b, wb)] {
                if w == 0.0 {
                    continue;
                }
                positions[k] += way * (depth * (w / sum).min(1.0));
                touched[k] = Some(Touched {
                    capsule: Some(c),
                    normal: way,
                    along,
                });
            }
        }
    }

    /// Each triangle kept off the lines of the body, so that the head or a
    /// leg cannot pass between the particles. A robe thrown over the head
    /// in a backflip lay on it for a second with its corners outside the
    /// head and its triangles through the face.
    ///
    /// A triangle keeps to the side of a line that it was on when the
    /// substep started, so it never newly crosses one. A triangle that a
    /// line already crosses then is left to come off as the body moves. A
    /// push moves no corner more than its depth, and no more than
    /// `Settings::max_step`. A corner beside pinned ones would otherwise
    /// take the whole push alone, divided by its small share.
    fn keep_off_lines(&mut self) {
        let Cloth {
            pattern,
            settings,
            positions,
            previous,
            capsules_now,
            capsules_was,
            posed_caps,
            posed_lines,
            touched,
            targets_now,
            fabric,
            ..
        } = self;
        posed_lines.fill(
            &pattern.lines,
            capsules_now,
            capsules_was,
            &pattern.line_max_bound,
        );
        let weights = &pattern.weights;
        let line_count = pattern.line_count;
        let use_mask = line_count <= 64 && pattern.lines.len() == line_count;
        for (t, (corners, &loose)) in pattern
            .triangles
            .iter()
            .zip(&pattern.faces_one_sided)
            .enumerate()
        {
            let line_mask = if use_mask {
                pattern.face_line_mask[t]
            } else {
                u64::MAX
            };
            if line_mask == 0 {
                continue;
            }
            let k = [
                corners[0] as usize,
                corners[1] as usize,
                corners[2] as usize,
            ];
            let mut at = [positions[k[0]], positions[k[1]], positions[k[2]]];
            let mut tri_low = at[0].min(at[1]).min(at[2]);
            let mut tri_high = at[0].max(at[1]).max(at[2]);
            let mut hit_mask = if use_mask {
                posed_lines.hit_mask(tri_low, tri_high) & line_mask
            } else {
                u64::MAX
            };
            if hit_mask == 0 {
                continue;
            }
            let c_start = pattern.face_contact_starts[t] as usize;
            let c_end = pattern.face_contact_starts[t + 1] as usize;
            let tri_fcs = &pattern.face_contacts[c_start..c_end];
            let slot_row = if use_mask {
                &pattern.face_line_slot[t * line_count..(t + 1) * line_count]
            } else {
                &[][..]
            };
            let mut goal_cache: Option<Vec3> = None;
            let mut start_cache: Option<([Vec3; 3], Vec3, f32)> = None;
            let mut raw_normal_cache: Option<(Vec3, f32)> = None;
            let mut normal_cache: Option<Option<Vec3>> = None;
            let mut center_cache: Option<Vec3> = None;
            let mut wide_sq_cache: Option<f32> = None;
            let mut m = if use_mask { hit_mask } else { 0 };
            let mut fall_i = 0usize;
            loop {
                let (fc, line_idx) = if use_mask {
                    if m == 0 {
                        break;
                    }
                    let line_idx = m.trailing_zeros() as usize;
                    m &= m - 1;
                    let slot = slot_row[line_idx];
                    if slot == u8::MAX {
                        continue;
                    }
                    (tri_fcs[slot as usize], line_idx)
                } else {
                    let Some(&fc) = tri_fcs.get(fall_i) else {
                        break;
                    };
                    fall_i += 1;
                    (fc, fc.line as usize)
                };
                let pl = &posed_lines.lines[line_idx];
                if !pl.valid || !pl.was_valid {
                    continue;
                }
                let grow_max = Vec3::splat(fc.max_bound);
                if pl.low.cmpgt(tri_high + grow_max).any()
                    || pl.high.cmplt(tri_low - grow_max).any()
                {
                    continue;
                }
                let goal = *goal_cache.get_or_insert_with(|| {
                    (targets_now[k[0]] + targets_now[k[1]] + targets_now[k[2]]) / 3.0
                });
                let tri_center = *center_cache.get_or_insert_with(|| (at[0] + at[1] + at[2]) / 3.0);
                if loose && !on_own_side(tri_center, goal, [pl.p, pl.q]) {
                    continue;
                }
                let bound = if fc.shaped {
                    fc.max_bound
                } else {
                    let line_now = Capsule {
                        ends: [pl.p, pl.q],
                        radius: 0.0,
                        turn: Quat::IDENTITY,
                    };
                    let b = Contact {
                        capsule: fc.line as usize,
                        radius: fc.radius,
                        bare: fc.bare,
                    }
                    .now(&line_now, goal);
                    if b < fc.max_bound {
                        let grow = Vec3::splat(b);
                        if pl.low.cmpgt(tri_high + grow).any()
                            || pl.high.cmplt(tri_low - grow).any()
                        {
                            continue;
                        }
                    }
                    b
                };
                let cp = tri_center - pl.p;
                let t_c = (cp.dot(pl.pq) * pl.inv_len_sq).clamp(0.0, 1.0);
                let c_off = cp - pl.pq * t_c;
                let d_seg_sq = c_off.length_squared();
                let b_eps = bound + 1e-4;
                let outside_bound = if d_seg_sq > 1e-12 {
                    let seg_max = pl.p.dot(c_off).max(pl.q.dot(c_off));
                    let tri_min = at[0].dot(c_off).min(at[1].dot(c_off)).min(at[2].dot(c_off));
                    let sep = tri_min - seg_max;
                    sep > 0.0 && sep * sep > b_eps * b_eps * d_seg_sq
                } else {
                    false
                };
                let (raw_normal, area) = *raw_normal_cache.get_or_insert_with(|| {
                    let rn = (at[1] - at[0]).cross(at[2] - at[0]);
                    (rn, rn.length_squared())
                });
                let beside_end = |end: Vec3, wide_sq: f32| {
                    let off = end - tri_center;
                    off.length_squared() * area - off.dot(raw_normal) * off.dot(raw_normal)
                        > wide_sq * area * BESIDE
                };
                if outside_bound {
                    let wide_sq = *wide_sq_cache.get_or_insert_with(|| {
                        at[0]
                            .distance_squared(tri_center)
                            .max(at[1].distance_squared(tri_center))
                            .max(at[2].distance_squared(tri_center))
                    });
                    if beside_end(pl.p, wide_sq) && beside_end(pl.q, wide_sq) {
                        continue;
                    }
                }
                let Some(normal) = *normal_cache.get_or_insert_with(|| raw_normal.try_normalize())
                else {
                    continue;
                };
                let (start, start_normal, sn_eps) = *start_cache.get_or_insert_with(|| {
                    let s = [previous[k[0]], previous[k[1]], previous[k[2]]];
                    let sn = (s[1] - s[0]).cross(s[2] - s[0]);
                    let eps = 1e-6 * (sn.x.abs() + sn.y.abs() + sn.z.abs());
                    (s, sn, eps)
                });
                let dp0 = (start[0] - pl.was_p).dot(start_normal);
                let dq0 = (start[0] - pl.was_q).dot(start_normal);
                let known_start_side: Option<f32> = if dp0 > sn_eps && dq0 > sn_eps {
                    Some(1.0)
                } else if dp0 < -sn_eps && dq0 < -sn_eps {
                    Some(-1.0)
                } else {
                    None
                };
                if let Some(s_sign) = known_start_side {
                    let side = s_sign * normal.dot(start_normal);
                    let way_now = if side < 0.0 { -normal } else { normal };
                    let d_p = (at[0] - pl.p).dot(way_now);
                    let d_q = (at[0] - pl.q).dot(way_now);
                    if d_p > bound + 1e-5 && d_q > bound + 1e-5 {
                        continue;
                    }
                    if d_p > 1e-5 && d_q > 1e-5 {
                        if outside_bound {
                            continue;
                        }
                    } else if d_p < 0.0 && d_q < 0.0 {
                        let wide_sq = *wide_sq_cache.get_or_insert_with(|| {
                            at[0]
                                .distance_squared(tri_center)
                                .max(at[1].distance_squared(tri_center))
                                .max(at[2].distance_squared(tri_center))
                        });
                        if beside_end(pl.p, wide_sq) && beside_end(pl.q, wide_sq) {
                            continue;
                        }
                    }
                }
                let (shares, on_line, did_cross) =
                    nearest_to_segment_ex([pl.p, pl.q], pl.pq, pl.len_sq, at, raw_normal, normal);
                let on = at[0] * shares[0] + at[1] * shares[1] + at[2] * shares[2];
                let away = on - on_line;
                let all_facing = shares[0] > FACING && shares[1] > FACING && shares[2] > FACING;
                let mut d_sq = 0.0f32;
                if !did_cross && !all_facing {
                    d_sq = away.length_squared();
                    if d_sq >= bound * bound || d_sq < 1e-12 {
                        continue;
                    }
                }
                let radius = if fc.shaped && pl.capsule < capsules_now.len() {
                    let posed = &capsules_now[pl.capsule];
                    let r = pattern.body.keep_shaped(
                        pl.capsule,
                        (fc.radius, fc.bare, pattern.body.lower_leg(pl.capsule)),
                        (posed, posed_caps.scalar[pl.capsule].turn_inv),
                        (on, goal),
                        fabric.thickness,
                    );
                    if !did_cross && !all_facing && d_sq >= r * r {
                        continue;
                    }
                    r
                } else {
                    bound
                };
                let sum = weights[k[0]] * shares[0] * shares[0]
                    + weights[k[1]] * shares[1] * shares[1]
                    + weights[k[2]] * shares[2] * shares[2];
                if sum < 1e-9 {
                    continue;
                }
                let (way, was_crossed) = if let Some(s_sign) = known_start_side {
                    let way = if s_sign * normal.dot(start_normal) < 0.0 {
                        -normal
                    } else {
                        normal
                    };
                    (way, false)
                } else {
                    let pq = pl.was_q - pl.was_p;
                    let (start_shares, start_line, start_crossed) = nearest_to_segment_ex(
                        [pl.was_p, pl.was_q],
                        pq,
                        pq.length_squared(),
                        start,
                        start_normal,
                        start_normal.normalize_or_zero(),
                    );
                    let start_on = start[0] * start_shares[0]
                        + start[1] * start_shares[1]
                        + start[2] * start_shares[2];
                    let side = (start_on - start_line).dot(start_normal) * normal.dot(start_normal);
                    let way = if side < 0.0 { -normal } else { normal };
                    (way, start_crossed)
                };
                let (way, depth) = if did_cross {
                    (way, (pl.p - on).dot(way).max((pl.q - on).dot(way)) + radius)
                } else if all_facing {
                    (way, radius - away.dot(way))
                } else {
                    let distance = d_sq.sqrt();
                    if away.dot(way) <= 0.0 || distance < 1e-6 {
                        continue;
                    }
                    (away / distance, radius - distance)
                };
                let depth = depth.min(settings.max_step);
                if depth <= 0.0 {
                    continue;
                }
                if was_crossed {
                    continue;
                }
                let along = capsules_now
                    .get(pl.capsule)
                    .map_or(0.0, |posed| axis_share(on_line, posed));
                for i in 0..3 {
                    let w = weights[k[i]] * shares[i];
                    if w == 0.0 {
                        continue;
                    }
                    positions[k[i]] += way * (depth * (w / sum).min(1.0));
                    touched[k[i]] = Some(Touched {
                        capsule: Some(pl.capsule),
                        normal: way,
                        along,
                    });
                }
                at = [positions[k[0]], positions[k[1]], positions[k[2]]];
                tri_low = at[0].min(at[1]).min(at[2]);
                tri_high = at[0].max(at[1]).max(at[2]);
                raw_normal_cache = None;
                normal_cache = None;
                center_cache = None;
                wide_sq_cache = None;
                if use_mask {
                    hit_mask = posed_lines.hit_mask(tri_low, tri_high) & line_mask;
                    m = if line_idx < 63 {
                        hit_mask & (!0u64 << (line_idx + 1))
                    } else {
                        0
                    };
                }
            }
        }
    }

    /// Each particle that a contact pushed this substep keeps none of the
    /// push as speed (`respond`). The anchor's movement in the substep is
    /// `delta`, and `felt` is that movement limited by
    /// `Settings::anchor_travel` and `Settings::anchor_turn`.
    ///
    /// A particle's move in a substep is measured against the world, for
    /// the share of the anchor's movement it feels (`Fabric::inertia`). The
    /// surface's move is measured the same way: a capsule's move in the
    /// anchor's space, less the anchor's movement that the particles feel,
    /// and the floor still in the world.
    fn respond_contacts(&mut self, delta: Frame, felt: Frame) {
        let weights = &self.pattern.weights;
        let inertia = self.fabric.inertia;
        for index in 0..weights.len() {
            if let Some(touched) = self.touched[index] {
                let depth = self.collided[index].distance(self.uncollided[index]);
                let surface = touched.surface_moved(
                    (&self.capsules_was, &self.capsules_now),
                    (delta, felt, inertia),
                    self.uncollided[index],
                );
                self.previous[index] = respond(
                    (self.previous[index], self.positions[index]),
                    (touched.normal, depth, surface),
                    FRICTION,
                );
            }
        }
    }

    /// Each drawn vertex's place and normal in the world. A normal is the
    /// vertex's skinned normal, turned as the cloth turned from the skinned
    /// surface where the vertex is.
    fn place_drawn(&mut self) {
        let pattern = &self.pattern;
        normals_of(&pattern.triangles, &self.targets, &mut self.surface);
        normals_of(&pattern.triangles, &self.positions, &mut self.normals);
        for ((turn, &was), &now) in self
            .particle_turns
            .iter_mut()
            .zip(&self.surface)
            .zip(&self.normals)
        {
            *turn = match (was.try_normalize(), now.try_normalize()) {
                (Some(was), Some(now)) => Quat::from_rotation_arc(was, now),
                _ => Quat::IDENTITY,
            };
        }
        self.drawn.clear();
        let anchor = self.anchor_world;
        for (index, drawn) in pattern.drawn.iter().enumerate() {
            let normal = skinned(&self.bone_matrices, &drawn.skin, |m| {
                m.transform_vector3(drawn.normal)
            });
            let (at, turn) = match drawn.drawing {
                Drawing::Particle(p) => {
                    let p = p as usize;
                    (self.positions[p], self.particle_turns[p])
                }
                Drawing::Follower(follower) => {
                    let corners = pattern.triangles[follower.triangle as usize];
                    let [a, b, c] = corners.map(|k| self.positions[k as usize]);
                    let on =
                        a * follower.shares[0] + b * follower.shares[1] + c * follower.shares[2];
                    let frame =
                        follower_frame(corners, follower.shares, &self.positions, &self.normals);
                    let was =
                        follower_normal(corners, follower.shares, &self.targets, &self.surface);
                    let now = frame.z_axis;
                    let turn = match (was.try_normalize(), now.try_normalize()) {
                        (Some(was), Some(now)) => Quat::from_rotation_arc(was, now),
                        _ => Quat::IDENTITY,
                    };
                    (on + frame * follower.offset, turn)
                }
                Drawing::Skinned(thighs, nearest) => {
                    let at = skinned(&self.bone_matrices, &drawn.skin, |m| {
                        m.transform_point3(drawn.place)
                    });
                    let ways = &mut self.drawn_ways[index];
                    if let Some(nearest) = nearest {
                        let nearest = nearest as usize;
                        let theirs =
                            (pattern.pinned_thighs[nearest].iter()).zip(&self.pinned_ways[nearest]);
                        for (thigh, way) in thighs.iter().zip(ways.iter_mut()) {
                            if way.is_none()
                                && let Some(thigh) = thigh
                                && let Some((_, theirs)) = theirs.clone().find(|(other, _)| {
                                    other.is_some_and(|other| other.capsule == thigh.capsule)
                                })
                            {
                                *way = *theirs;
                            }
                        }
                    }
                    let at = slide_out_of_thighs(
                        at,
                        (&thighs, &self.capsules),
                        (ways, &mut self.drawn_offsets[index]),
                        self.waist_slide,
                    );
                    (at, Quat::IDENTITY)
                }
            };
            let normal = (turn * normal).normalize_or_zero();
            self.drawn
                .push((anchor.point(at), anchor.rotation * normal));
        }
    }

    /// Each drawn vertex `weight` of the way from its place on the skin that
    /// `locals` pose, each node's frame in its parent's, to its place on the
    /// cloth. A body that blends between its clips and the solver draws its
    /// skirt this way. `model` is the model's place in the world.
    pub fn blend_drawn(&mut self, model: Frame, locals: &[Frame], weight: f32) {
        if weight >= 1.0 || locals.len() != self.pattern.parents.len() {
            return;
        }
        let mut frames = std::mem::take(&mut self.frames);
        walk(&self.pattern.parents, locals, &mut frames);
        self.bone_matrices.clear();
        let anchor = self.pattern.anchor;
        self.bone_matrices.extend(
            (self.pattern.bones.iter())
                .map(|bone| bone.matrix(|node| model.then(frames[node]), anchor)),
        );
        self.frames = frames;
        for (drawn, (at, normal)) in self.pattern.drawn.iter().zip(self.drawn.iter_mut()) {
            let skin_at = skinned(&self.bone_matrices, &drawn.clip_skin, |m| {
                m.transform_point3(drawn.place)
            });
            let skin_normal = skinned(&self.bone_matrices, &drawn.clip_skin, |m| {
                m.transform_vector3(drawn.normal)
            });
            *at = skin_at.lerp(*at, weight);
            *normal = skin_normal.lerp(*normal, weight).normalize_or_zero();
        }
    }

    /// The place and normal in the world of each drawn vertex of sheet
    /// `sheet` after the last step, in the order of [`Pattern::drawn_of`].
    pub fn drawn_of(&self, sheet: usize) -> &[(Vec3, Vec3)] {
        let Some((first, list)) = self.pattern.drawn_of.get(sheet) else {
            return &[];
        };
        self.drawn.get(*first..first + list.len()).unwrap_or(&[])
    }

    /// Each particle's place in the world, and whether it is free.
    pub fn particles(&self) -> impl Iterator<Item = (Vec3, bool)> + '_ {
        let anchor = self.anchor_world;
        (self.positions.iter())
            .zip(&self.pattern.weights)
            .map(move |(p, w)| (anchor.point(*p), *w > 0.0))
    }

    /// Each particle's share of its weight on the legs that hangs from the
    /// anchor (`Sheet::hangs`), and whether `held_pinned` pinned it. It is
    /// a measuring aid.
    pub fn hangs(&self) -> impl Iterator<Item = (f32, bool)> + '_ {
        (self.pattern.hangs.iter().copied())
            .zip(self.pattern.roles.iter().map(|&role| role == Role::Held))
    }

    /// Whether each particle keeps off the limbs as they are drawn, as a
    /// cape's do (`Values::drawn_limbs`). It is a measuring aid.
    pub fn capes(&self) -> Vec<bool> {
        (0..self.pattern.garment.len())
            .map(|k| self.pattern.values(k).drawn_limbs)
            .collect()
    }

    /// Each capsule of the body in the world after the last step: its ends,
    /// the radius that a cape keeps from it (`Part::drawn`), and what it
    /// is. It is a measuring aid.
    pub fn drawn_capsules(&self) -> impl Iterator<Item = ([Vec3; 2], f32, Limb)> + '_ {
        let anchor = self.anchor_world;
        (self.capsules.iter())
            .zip(&self.pattern.body.parts)
            .map(move |(capsule, part)| {
                let limb = match (part.trunk, part.leg || part.head) {
                    (true, _) => Limb::Trunk,
                    (false, true) => Limb::Other,
                    (false, false) => Limb::Arm,
                };
                (capsule.ends.map(|p| anchor.point(p)), part.drawn, limb)
            })
    }

    /// Each particle's skinned place in the world after the last step.
    pub fn skinned_places(&self) -> impl Iterator<Item = Vec3> + '_ {
        let anchor = self.anchor_world;
        self.targets.iter().map(move |p| anchor.point(*p))
    }

    /// The sheet's triangles, in particles.
    pub fn triangles(&self) -> &[[u32; 3]] {
        &self.pattern.triangles
    }

    /// How many of the sheet's edges pass through one of its triangles that
    /// shares no corner with them. It is a measuring aid.
    pub fn crossings(&self) -> usize {
        let (positions, triangles) = (&self.positions, &self.pattern.triangles);
        let boxes: Vec<(Vec3, Vec3)> = (triangles.iter())
            .map(|corners| {
                let [a, b, c] = corners.map(|k| positions[k as usize]);
                (a.min(b).min(c), a.max(b).max(c))
            })
            .collect();
        let mut count = 0;
        for edge in &self.pattern.edges {
            let (p, q) = (positions[edge.a as usize], positions[edge.b as usize]);
            let (low, high) = (p.min(q), p.max(q));
            for (corners, &(box_low, box_high)) in triangles.iter().zip(&boxes) {
                if corners.contains(&edge.a)
                    || corners.contains(&edge.b)
                    || high.cmplt(box_low).any()
                    || low.cmpgt(box_high).any()
                {
                    continue;
                }
                let [a, b, c] = corners.map(|k| positions[k as usize]);
                count += usize::from(crosses(p, q, a, b, c));
            }
        }
        count
    }

    /// Marks each particle of an edge that passes through a triangle of the
    /// sheet, and each corner of that triangle, as tangled.
    #[inline(never)]
    fn find_tangles(&mut self) {
        let Cloth {
            pattern,
            positions,
            tangle_bvh,
            tangle_lows,
            tangle_highs,
            tangle_hits,
            tangled,
            has_tangles,
            ..
        } = self;
        tangled.fill(false);
        *has_tangles = false;
        let tri_count = pattern.triangles.len();
        let edge_count = pattern.edges.len();
        if tri_count == 0 || edge_count == 0 {
            return;
        }
        let triangles = &pattern.triangles[..tri_count];
        let edges = &pattern.edges[..edge_count];
        let margin = Vec3::splat(TANGLE_MARGIN);
        tangle_lows.clear();
        tangle_highs.clear();
        tangle_lows.reserve(tri_count);
        tangle_highs.reserve(tri_count);
        for corners in triangles {
            let va = positions[corners[0] as usize];
            let vb = positions[corners[1] as usize];
            let vc = positions[corners[2] as usize];
            tangle_lows.push(va.min(vb).min(vc) - margin);
            tangle_highs.push(va.max(vb).max(vc) + margin);
        }
        tangle_bvh.build(tangle_lows, tangle_highs, None);
        let mut max_len_sq = 0.0f32;
        for edge in edges {
            let p = positions[edge.a as usize];
            let q = positions[edge.b as usize];
            max_len_sq = max_len_sq.max(p.distance_squared(q));
        }
        let half_vec = Vec3::splat(max_len_sq.sqrt() * 0.5);
        let items = tangle_bvh.items.as_slice();
        if tangle_hits.capacity() < tri_count {
            tangle_hits.reserve(tri_count);
        }
        let mut any_tangled = false;
        for edge in edges {
            let (ea, eb) = (edge.a, edge.b);
            let (p, q_pt) = (positions[ea as usize], positions[eb as usize]);
            let el = p.min(q_pt) - margin;
            let eh = p.max(q_pt) + margin;
            let middle = (p + q_pt) * 0.5;
            let mut edge_tangled = tangled[ea as usize] && tangled[eb as usize];
            tangle_bvh.query_ranks(el, eh, 0, tangle_hits);
            for &rank in tangle_hits.iter() {
                let t = items[rank as usize] as usize;
                check_tangle_tri(
                    t,
                    (ea, eb),
                    (p, q_pt, middle, half_vec),
                    (triangles, positions),
                    tangled,
                    &mut edge_tangled,
                    &mut any_tangled,
                );
            }
        }
        *has_tangles = any_tangled;
    }

    /// The particle that draws each vertex of sheet `sheet`, in the order of
    /// [`Cloth::drawn_of`], or `None` for a vertex that a particle does
    /// not draw. It is a measuring aid.
    pub fn drawn_particles(&self, sheet: usize) -> Vec<Option<usize>> {
        let Some((first, list)) = self.pattern.drawn_of.get(sheet) else {
            return Vec::new();
        };
        (self.pattern.drawn[*first..first + list.len()].iter())
            .map(|drawn| match drawn.drawing {
                Drawing::Particle(particle) => Some(particle as usize),
                _ => None,
            })
            .collect()
    }

    /// How particle `particle` keeps off the leg capsule it lies nearest to
    /// the surface of after the last step, against the point `seen` in the
    /// world: the fitted radius at the particle's place with the fabric's
    /// thickness, the radius of its contact (the leg's shape there when it
    /// has one), the radius it keeps now (`Body::keep`), its distance from
    /// the capsule's axis, and the
    /// distance of `seen` from that axis (metres). `None` when it meets no
    /// leg. It is a measuring aid.
    pub fn leg_hold(&self, particle: usize, seen: Vec3) -> Option<[f32; 5]> {
        let at = *self.positions.get(particle)?;
        let target = *self.targets.get(particle)?;
        let seen = self.anchor_world.inverse().point(seen);
        (self.pattern.collision.contacts.get(particle)?.iter())
            .filter(|contact| self.pattern.body.parts[contact.capsule].leg)
            .filter_map(|contact| {
                let capsule = self.capsules.get(contact.capsule)?;
                let [a, b] = capsule.ends;
                let from_axis = |p: Vec3| p.distance(closest_on_segment(p, a, b));
                let body = &self.pattern.body;
                let thick = self.fabric.thickness;
                let (fitted, radius) = match body.drawn_at(contact.capsule, capsule, at) {
                    Some(drawn) => (drawn + thick, drawn + thick),
                    None => (
                        body.radius_at(contact.capsule, axis_share(at, capsule)) + thick,
                        contact.radius,
                    ),
                };
                Some([
                    fitted,
                    radius,
                    body.keep(contact, (contact.capsule, capsule), (at, target), thick),
                    from_axis(at),
                    from_axis(seen),
                ])
            })
            .min_by(|x, y| (x[3] - x[2]).total_cmp(&(y[3] - y[2])))
    }

    /// The ragdoll part's name of each capsule, in the order of `capsules`.
    /// It is a measuring aid.
    pub fn capsule_names(&self) -> impl Iterator<Item = &'static str> + '_ {
        (self.pattern.body.parts.iter())
            .filter(|part| !part.cape_only)
            .map(|part| part.name)
    }

    /// Each capsule of the body in the world after the last step: its ends,
    /// its radius, and whether it is a leg's. The hands that only capes
    /// meet (`Body::hand`) are left out.
    pub fn capsules(&self) -> impl Iterator<Item = ([Vec3; 2], f32, bool)> + '_ {
        let anchor = self.anchor_world;
        (self.capsules.iter())
            .zip(&self.pattern.body.parts)
            .filter(|(_, part)| !part.cape_only)
            .map(move |(capsule, part)| {
                (
                    capsule.ends.map(|p| anchor.point(p)),
                    capsule.radius,
                    part.leg,
                )
            })
    }
}

/// What a capsule of the body is (`Cloth::drawn_capsules`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Limb {
    /// An arm's or a hand's.
    Arm,
    /// The pelvis, the belly or the chest.
    Trunk,
    /// A leg's or the head's.
    Other,
}

/// The substeps a second that a fast body's cloth takes (`Cloth::paced`).
const FULL: f32 = 240.0;

/// A body with a limb faster than this (metres a second) takes `FULL`
/// substeps a second. The counts of the Jedi robe's replays hold up to 16,
/// and at 24 a thigh passes through the robe in 44 frames. The KOTOR 1
/// robe's thighs pass through it a fifth more often from 14 on.
const FAST: f32 = 12.0;

/// A body with no limb faster than this (metres a second) takes a quarter
/// of `FULL`. The counts of the replays hold up to 8, and at 10 a thigh
/// passes through the Jedi robe in 43 frames.
const SLOW: f32 = 6.0;

/// How long a body has to be slower before its rate falls (seconds).
const CALM: f32 = 0.25;

/// How many times a second the sheet's crossings through itself are looked
/// for (`Cloth::find_tangles`). Looked for in every frame, they took a
/// sixth of the cloth's time. The counts of the replays hold at 30 and at
/// 15 a second. At 7.5 a thigh passes through the Jedi robe in 42 frames.
const TANGLE_RATE: f32 = 30.0;

/// The most times a second that the cloth keeps out of itself
/// (`Cloth::separate`), a quarter of the cloth's time at `FULL` substeps a
/// second. At 120 the counts of the replays hold. At 60 the Jedi robe
/// crosses itself a fifth more often, and its legs are left bare in a third
/// more frames.
const SELF_RATE: f32 = 120.0;

/// An end of a line lies beside a triangle, and does not face its inside,
/// when it is farther from the triangle's middle across the triangle's face
/// than the farthest corner is, by this share of the distance squared.
const BESIDE: f32 = 1.01;

/// How many times a particle goes over the capsules it meets in a substep,
/// as the strand solver's `CONTACT_PASSES`.
const CONTACT_PASSES: usize = 2;

fn matrix_of(frame: Frame) -> Mat4 {
    Mat4::from_rotation_translation(frame.rotation, frame.translation)
}

/// The sum of `place` under each of a vertex's bones, by its weights.
fn skinned(matrices: &[Mat4], skin: &[(u32, f32); 4], place: impl Fn(&Mat4) -> Vec3) -> Vec3 {
    skin.iter().fold(Vec3::ZERO, |sum, &(bone, weight)| {
        if weight == 0.0 {
            sum
        } else {
            sum + place(&matrices[bone as usize]) * weight
        }
    })
}

/// The way out for a point at `at` that is still inside two of the
/// capsules `contacts` after the contact passes. Where
/// two capsules overlap, such as thighs pressed together, a push out of one
/// goes into the other, and the point stays caught between them. The way
/// that leaves both runs across the line between their axes, on the
/// point's side of it, or on `target`'s side when the point is on it. Where
/// the two axes nearly meet, as a thigh and a shin do at a bent knee, that
/// line has no steady way, and the way is straight out from where they meet.
/// `None` when the point is inside fewer than two.
fn between(at: Vec3, target: Vec3, contacts: &[Contact], posed: &[Capsule]) -> Option<Vec3> {
    let mut inside = contacts.iter().filter_map(|contact| {
        let capsule = posed.get(contact.capsule)?;
        let on_axis = closest_on_segment(at, capsule.ends[0], capsule.ends[1]);
        (at.distance(on_axis) < contact.radius).then_some((contact.capsule, on_axis))
    });
    let (_, one) = inside.next()?;
    let (_, other) = inside.next()?;
    let apart = match one.distance(other) > MEETING {
        true => (one - other).normalize_or_zero(),
        false => Vec3::ZERO,
    };
    let middle = (one + other) / 2.0;
    let across = |p: Vec3| {
        let off = p - middle;
        (off - apart * off.dot(apart)).try_normalize()
    };
    across(at).or_else(|| across(target))
}

/// A place on the robe that its skin sets, `at`, moved out of the thighs
/// to the distance from each axis that `thighs` gives. That distance is the
/// place's distance at rest when it rests inside a thigh. A raised thigh
/// reaches up into the robe's waist, which the skin carries with the
/// pelvis, and the waist then sinks into the thigh.
///
/// The place goes straight out from the axis the first time. While it stays
/// inside, it keeps going out on that side (`ways`) until the axis has
/// passed it by half the distance it keeps from the axis. Straight out at once, it would
/// jump across the thigh in one substep when a thigh rising for a flip
/// sweeps through the waist. A place still inside both thighs pressed
/// together leaves both across the line between their axes (`between`).
fn out_of_thighs(at: Vec3, thighs: &Thighs, posed: &[Capsule], ways: &mut Ways) -> Vec3 {
    let inside = |at: Vec3, contact: &Contact| {
        let capsule = posed.get(contact.capsule)?;
        let on_axis = closest_on_segment(at, capsule.ends[0], capsule.ends[1]);
        (at.distance(on_axis) < contact.radius).then_some((capsule, on_axis))
    };
    let across = |way: Vec3, capsule: &Capsule, at: Vec3| {
        let share = axis_share(at, capsule);
        match (capsule.ends[1] - capsule.ends[0]).try_normalize() {
            Some(axis) if share > 0.0 && share < 1.0 => {
                (way - axis * way.dot(axis)).try_normalize().unwrap_or(way)
            }
            _ => way,
        }
    };
    for (contact, way) in thighs.iter().zip(ways.iter_mut()) {
        let Some(contact) = contact else {
            *way = None;
            continue;
        };
        let Some((capsule, on_axis)) = inside(at, contact) else {
            *way = None;
            continue;
        };
        if let Some(last) = *way
            && (at - on_axis).dot(across(last, capsule, at)) < -contact.radius / 2.0
        {
            *way = None;
        }
    }
    let skinned = at;
    let mut at = at;
    for (contact, way) in thighs.iter().zip(ways.iter_mut()) {
        let Some(contact) = contact else {
            continue;
        };
        let Some((capsule, on_axis)) = inside(at, contact) else {
            continue;
        };
        let out = (at - on_axis).try_normalize();
        let last = way.map(|last| across(last, capsule, at));
        let side = match (out, last) {
            (Some(out), Some(last)) if out.dot(last) < 0.0 => last,
            (Some(out), _) => out,
            (None, last) => last.unwrap_or(Vec3::Z),
        };
        at = out_toward(at, side, capsule, contact.radius);
        *way = Some(side);
    }
    if let [Some(one), Some(other)] = *thighs
        && let Some(way) = between(at, skinned, &[one, other], posed)
    {
        for contact in [one, other] {
            if let Some(capsule) = posed.get(contact.capsule)
                && let Some(out) = out_along(at, capsule, contact.radius, way)
            {
                at = out;
            }
        }
    }
    at
}

/// The place `at`, which the skin carries, moved out of the thighs
/// (`out_of_thighs`) by an offset that changes by at most `most` from the
/// last one (`WAIST_SPEED`). A pinned particle and a vertex drawn by its
/// skin both keep their waist out of the thighs this way. A held particle
/// takes its pinned offset at the frame's end.
fn slide_out_of_thighs(
    at: Vec3,
    (thighs, posed): (&Thighs, &[Capsule]),
    (ways, offset): (&mut Ways, &mut Vec3),
    most: f32,
) -> Vec3 {
    let pushed = out_of_thighs(at, thighs, posed, ways);
    let was = *offset;
    *offset = was + (pushed - at - was).clamp_length_max(most);
    at + *offset
}

/// How fast a waist place's move out of the thighs may change (metres per
/// second). A thigh that sweeps through the waist lets go of it on the far
/// side, and the place then goes back over the width of the thigh. At once,
/// that would fling the free cloth that hangs from it. A thigh's surface
/// near the hip moves at up to about 3 m/s in a flip, so a place it pushes
/// keeps up with it.
const WAIST_SPEED: f32 = 4.8;

/// `at` moved out of `capsule` to `radius` from its axis on the side `way`,
/// or `at` when it is outside.
fn out_toward(at: Vec3, way: Vec3, capsule: &Capsule, radius: f32) -> Vec3 {
    let [a, b] = capsule.ends;
    let on_axis = closest_on_segment(at, a, b);
    if at.distance(on_axis) >= radius {
        return at;
    }
    let share = axis_share(at, capsule);
    let way = match (b - a).try_normalize() {
        Some(axis) if share > 0.0 && share < 1.0 => (way - axis * way.dot(axis)).normalize_or(way),
        _ => way,
    };
    on_axis + way * radius
}

/// `target` moved out of each of the capsules `contacts` that it lies in:
/// out of a thigh on the particle's side at rest (`sides`, turned by
/// `turns`), and out of the others toward `toward`.
fn clear_of(
    target: Vec3,
    toward: Vec3,
    (contacts, sides): (&[Contact], &[Option<Vec3>]),
    (posed, turns): (&[Capsule], &[Option<Quat>]),
) -> Vec3 {
    let mut at = target;
    for (contact, side) in contacts.iter().zip(sides) {
        let Some(capsule) = posed.get(contact.capsule) else {
            continue;
        };
        let [a, b] = capsule.ends;
        let on_axis = closest_on_segment(at, a, b);
        let radius = contact.now(capsule, target);
        if at.distance(on_axis) >= radius {
            continue;
        }
        let way = turned(*side, turns.get(contact.capsule))
            .or_else(|| (toward - closest_on_segment(toward, a, b)).try_normalize())
            .or_else(|| (at - on_axis).try_normalize());
        if let Some(way) = way {
            at = out_toward(at, way, capsule, radius);
        }
    }
    at
}

/// Fast SIMD-filtered variant of `clear_of` for `cap_count <= 64`.
fn clear_of_fast(
    target: Vec3,
    toward: Vec3,
    p_contacts: &[ParticleContact],
    slot_row: &[u8],
    (posed, posed_caps, turns): (&[Capsule], &PosedCapsules, &[Option<Quat>]),
) -> Vec3 {
    let mut at = target;
    let mut mask = posed_caps.near_mask(at);
    while mask != 0 {
        let c = mask.trailing_zeros() as usize;
        mask &= mask - 1;
        let slot = slot_row[c];
        if slot == u8::MAX {
            continue;
        }
        let pc = p_contacts[slot as usize];
        let sc = &posed_caps.scalar[c];
        if dist_sq_cap(at, sc) >= pc.max_radius_sq {
            continue;
        }
        let capsule = &posed[c];
        let [a, b] = capsule.ends;
        let on_axis = closest_on_segment(at, a, b);
        let radius = Contact {
            capsule: c,
            radius: pc.radius,
            bare: pc.bare,
        }
        .now(capsule, target);
        if at.distance(on_axis) >= radius {
            continue;
        }
        let side = pc.has_side().then_some(pc.side);
        let way = turned(side, turns.get(c))
            .or_else(|| (toward - closest_on_segment(toward, a, b)).try_normalize())
            .or_else(|| (at - on_axis).try_normalize());
        if let Some(way) = way {
            let next = out_toward(at, way, capsule, radius);
            if next != at {
                at = next;
                mask = if c < 63 {
                    posed_caps.near_mask(at) & (!0u64 << (c + 1))
                } else {
                    0
                };
            }
        }
    }
    at
}

/// A thigh's side at rest, `side`, turned as the thigh has turned.
fn turned(side: Option<Vec3>, turn: Option<&Option<Quat>>) -> Option<Vec3> {
    Some(turn.copied().flatten()? * side?)
}

/// Whether `at` lies across the axis of `capsule` from `side`, between the
/// axis's ends.
fn on_far_half(at: Vec3, side: Vec3, capsule: &Capsule) -> bool {
    let share = axis_share(at, capsule);
    share > 0.0
        && share < 1.0
        && (at - closest_on_segment(at, capsule.ends[0], capsule.ends[1])).dot(side) < 0.0
}

/// The least cosine between a thigh's axis and its axis at rest for which
/// its side is kept. Turned further, nearly end over end, the shortest turn
/// between the two has no steady way.
const MOST_TURNED: f32 = -0.9;

/// How near two capsules' axes must come for `between` to treat them as
/// meeting at a point (metres).
const MEETING: f32 = 0.02;

/// The lines of the body that the cloth's triangles keep off: the axes of
/// the head and of the trunk two parts or more above its root, the chest
/// on a humanoid, and each leg from the hip to the foot, with the gaps
/// between its capsules at the knee and the ankle.
/// The pelvis and the belly are left out, because the robe's waist rests
/// against them.
fn lines_of(body: &Body) -> Vec<Line> {
    let parts = &body.parts;
    let trunk_depth = |mut part: usize| {
        let mut depth = 0;
        while let Some(parent) = parts[part].parent.filter(|&p| parts[p].trunk) {
            part = parent;
            depth += 1;
        }
        depth
    };
    let mut lines: Vec<Line> = (parts.iter().enumerate())
        .filter(|&(index, part)| part.head || (part.trunk && trunk_depth(index) >= 2))
        .map(|(index, part)| Line {
            ends: [(index, 0), (index, 1)],
            radii: part.fitted,
            bare: part.radius,
            capsule: index,
        })
        .collect();
    for (index, part) in parts.iter().enumerate().filter(|(_, part)| part.leg) {
        if let Some(parent) = (part.parent).filter(|&parent| parts[parent].leg) {
            let radius = part.fitted[0].min(parts[parent].fitted[1]);
            lines.push(Line {
                ends: [(parent, 1), (index, 0)],
                radii: [radius; 2],
                bare: part.radius.min(parts[parent].radius),
                capsule: index,
            });
        }
        lines.push(Line {
            ends: [(index, 0), (index, 1)],
            radii: part.fitted,
            bare: part.radius,
            capsule: index,
        });
    }
    lines
}

/// A triangle's corner shares are each above this where a line faces the
/// triangle's inside, rather than an edge or a corner.
const FACING: f32 = 1e-4;

/// The shares of the corners `at` in the point of the triangle nearest to
/// the segment `p`..`q`, and the segment's point nearest to it.
fn nearest_to_segment([p, q]: [Vec3; 2], at: [Vec3; 3]) -> ([f32; 3], Vec3) {
    let normal = (at[1] - at[0]).cross(at[2] - at[0]);
    let unit_normal = normal.normalize_or_zero();
    let pq = q - p;
    let (shares, on_line, _) =
        nearest_to_segment_ex([p, q], pq, pq.length_squared(), at, normal, unit_normal);
    (shares, on_line)
}

#[inline]
fn closest_between_pq((p0, p1): (Vec3, Vec3), (q0, dq, e): (Vec3, Vec3, f32)) -> (f32, Vec3, Vec3) {
    const TINY: f32 = 1e-12;
    let (dp, r) = (p1 - p0, p0 - q0);
    let (a, f) = (dp.length_squared(), dq.dot(r));
    let (s, t) = if a <= TINY && e <= TINY {
        (0.0, 0.0)
    } else if a <= TINY {
        (0.0, (f / e).clamp(0.0, 1.0))
    } else {
        let c = dp.dot(r);
        if e <= TINY {
            ((-c / a).clamp(0.0, 1.0), 0.0)
        } else {
            let b = dp.dot(dq);
            let denominator = a * e - b * b;
            let s = if denominator > TINY {
                ((b * f - c * e) / denominator).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let t = (b * s + f) / e;
            if t < 0.0 {
                ((-c / a).clamp(0.0, 1.0), 0.0)
            } else if t > 1.0 {
                (((b - c) / a).clamp(0.0, 1.0), 1.0)
            } else {
                (s, t)
            }
        }
    };
    (s, p0 + dp * s, q0 + dq * t)
}

fn nearest_to_segment_ex(
    [p, q]: [Vec3; 2],
    pq: Vec3,
    e: f32,
    at: [Vec3; 3],
    normal: Vec3,
    unit_normal: Vec3,
) -> ([f32; 3], Vec3, bool) {
    let [a, b, c] = at;
    let (dp, dq) = ((p - a).dot(normal), (q - a).dot(normal));
    if dp * dq <= 0.0 && dp != dq {
        let x = p + (q - p) * (dp / (dp - dq));
        if let Some(shares) = inside(x, a, b, c) {
            return (shares, x, true);
        }
    }
    let has_unit = unit_normal != Vec3::ZERO;
    let (hp, hq) = if has_unit {
        ((p - a).dot(unit_normal), (q - a).dot(unit_normal))
    } else {
        (0.0, 0.0)
    };
    let p_first = !has_unit || hp.abs() <= hq.abs();
    let (first_end, second_end, h_second) = if p_first { (p, q, hq) } else { (q, p, hp) };
    let ab = b - a;
    let ac = c - a;
    let shares1 = closest_on_triangle_edges(first_end, a, b, c, ab, ac);
    let on1 = a * shares1[0] + b * shares1[1] + c * shares1[2];
    let dist1 = first_end.distance_squared(on1);
    let mut best = (dist1, shares1, first_end);
    if !has_unit || h_second * h_second < best.0 * 1.0001 + 1e-12 {
        let shares2 = closest_on_triangle_edges(second_end, a, b, c, ab, ac);
        let on2 = a * shares2[0] + b * shares2[1] + c * shares2[2];
        let dist2 = second_end.distance_squared(on2);
        if dist2 < best.0 || (!p_first && dist2 == best.0) {
            best = (dist2, shares2, second_end);
        }
    }
    for (i, j) in [(0, 1), (1, 2), (2, 0)] {
        let (share, on_edge, on_line) = closest_between_pq((at[i], at[j]), (p, pq, e));
        let distance = on_edge.distance_squared(on_line);
        if distance < best.0 {
            let mut shares = [0.0; 3];
            shares[i] = 1.0 - share;
            shares[j] = share;
            best = (distance, shares, on_line);
        }
    }
    (best.1, best.2, false)
}

#[derive(Debug, Clone, Copy)]
struct CapsuleBlock4 {
    ax: Vec4,
    ay: Vec4,
    az: Vec4,
    abx: Vec4,
    aby: Vec4,
    abz: Vec4,
    inv_len_sq: Vec4,
    max_r_sq: Vec4,
}

#[derive(Debug, Clone, Copy)]
struct PosedCap {
    a: Vec3,
    ab: Vec3,
    inv_len_sq: f32,
    turn_inv: Quat,
    low: Vec3,
    high: Vec3,
}

#[derive(Debug, Clone, Default)]
struct PosedCapsules {
    blocks: Vec<CapsuleBlock4>,
    scalar: Vec<PosedCap>,
}

impl PosedCapsules {
    fn fill(&mut self, capsules: &[Capsule], max_radius_sq: &[f32]) {
        self.scalar.clear();
        self.scalar.extend(capsules.iter().map(|c| {
            let [a, b] = c.ends;
            let ab = b - a;
            PosedCap {
                a,
                ab,
                inv_len_sq: 1.0 / ab.length_squared().max(1e-12),
                turn_inv: c.turn.inverse(),
                low: a.min(b),
                high: a.max(b),
            }
        }));
        self.blocks.clear();
        let n = self.scalar.len();
        for base in (0..n).step_by(4) {
            let mut ax = [0.0f32; 4];
            let mut ay = [0.0f32; 4];
            let mut az = [0.0f32; 4];
            let mut abx = [0.0f32; 4];
            let mut aby = [0.0f32; 4];
            let mut abz = [0.0f32; 4];
            let mut inv_len_sq = [1.0f32; 4];
            let mut max_r_sq = [-1.0f32; 4];
            for lane in 0..4 {
                let idx = base + lane;
                if idx < n {
                    let s = &self.scalar[idx];
                    ax[lane] = s.a.x;
                    ay[lane] = s.a.y;
                    az[lane] = s.a.z;
                    abx[lane] = s.ab.x;
                    aby[lane] = s.ab.y;
                    abz[lane] = s.ab.z;
                    inv_len_sq[lane] = s.inv_len_sq;
                    max_r_sq[lane] = max_radius_sq.get(idx).copied().unwrap_or(0.0);
                }
            }
            self.blocks.push(CapsuleBlock4 {
                ax: Vec4::from_array(ax),
                ay: Vec4::from_array(ay),
                az: Vec4::from_array(az),
                abx: Vec4::from_array(abx),
                aby: Vec4::from_array(aby),
                abz: Vec4::from_array(abz),
                inv_len_sq: Vec4::from_array(inv_len_sq),
                max_r_sq: Vec4::from_array(max_r_sq),
            });
        }
    }

    #[inline]
    fn near_mask(&self, at: Vec3) -> u64 {
        let px_s = Vec4::splat(at.x);
        let py_s = Vec4::splat(at.y);
        let pz_s = Vec4::splat(at.z);
        let mut mask = 0u64;
        for (bi, blk) in self.blocks.iter().enumerate() {
            let px = px_s - blk.ax;
            let py = py_s - blk.ay;
            let pz = pz_s - blk.az;
            let dot = px * blk.abx + py * blk.aby + pz * blk.abz;
            let t = (dot * blk.inv_len_sq).clamp(Vec4::ZERO, Vec4::ONE);
            let dx = px - blk.abx * t;
            let dy = py - blk.aby * t;
            let dz = pz - blk.abz * t;
            let d_sq = dx * dx + dy * dy + dz * dz;
            mask |= u64::from(d_sq.cmplt(blk.max_r_sq).bitmask()) << (bi * 4);
        }
        mask
    }
}

#[inline]
fn dist_sq_cap(p: Vec3, sc: &PosedCap) -> f32 {
    let ap = p - sc.a;
    let t = (ap.dot(sc.ab) * sc.inv_len_sq).clamp(0.0, 1.0);
    (ap - sc.ab * t).length_squared()
}

#[derive(Debug, Clone, Copy)]
struct PosedLine {
    p: Vec3,
    q: Vec3,
    pq: Vec3,
    len_sq: f32,
    inv_len_sq: f32,
    was_p: Vec3,
    was_q: Vec3,
    low: Vec3,
    high: Vec3,
    valid: bool,
    was_valid: bool,
    capsule: usize,
}

#[derive(Debug, Clone, Copy)]
struct LineBlock4 {
    min_x: Vec4,
    min_y: Vec4,
    min_z: Vec4,
    max_x: Vec4,
    max_y: Vec4,
    max_z: Vec4,
}

#[derive(Debug, Clone, Default)]
struct PosedLines {
    lines: Vec<PosedLine>,
    blocks: Vec<LineBlock4>,
}

impl PosedLines {
    fn fill(
        &mut self,
        lines: &[Line],
        capsules_now: &[Capsule],
        capsules_was: &[Capsule],
        line_max_bound: &[f32],
    ) {
        self.lines.clear();
        for line in lines {
            let now = line.at(capsules_now);
            let was = line.at(capsules_was);
            let (p, q, valid) = match now {
                Some([p, q]) => (p, q, true),
                None => (Vec3::ZERO, Vec3::ZERO, false),
            };
            let (was_p, was_q, was_valid) = match was {
                Some([p, q]) => (p, q, true),
                None => (Vec3::ZERO, Vec3::ZERO, false),
            };
            let pq = q - p;
            let len_sq = pq.length_squared();
            let inv_len_sq = 1.0 / len_sq.max(1e-12);
            self.lines.push(PosedLine {
                p,
                q,
                pq,
                len_sq,
                inv_len_sq,
                was_p,
                was_q,
                low: p.min(q),
                high: p.max(q),
                valid,
                was_valid,
                capsule: line.capsule,
            });
        }
        self.blocks.clear();
        let n = self.lines.len();
        for base in (0..n).step_by(4) {
            let mut min_x = [f32::INFINITY; 4];
            let mut min_y = [f32::INFINITY; 4];
            let mut min_z = [f32::INFINITY; 4];
            let mut max_x = [f32::NEG_INFINITY; 4];
            let mut max_y = [f32::NEG_INFINITY; 4];
            let mut max_z = [f32::NEG_INFINITY; 4];
            for lane in 0..4 {
                let idx = base + lane;
                if idx < n && self.lines[idx].valid {
                    let pl = &self.lines[idx];
                    let b = line_max_bound.get(idx).copied().unwrap_or(0.0) + 1e-4;
                    min_x[lane] = pl.low.x - b;
                    min_y[lane] = pl.low.y - b;
                    min_z[lane] = pl.low.z - b;
                    max_x[lane] = pl.high.x + b;
                    max_y[lane] = pl.high.y + b;
                    max_z[lane] = pl.high.z + b;
                }
            }
            self.blocks.push(LineBlock4 {
                min_x: Vec4::from_array(min_x),
                min_y: Vec4::from_array(min_y),
                min_z: Vec4::from_array(min_z),
                max_x: Vec4::from_array(max_x),
                max_y: Vec4::from_array(max_y),
                max_z: Vec4::from_array(max_z),
            });
        }
    }

    #[inline]
    fn hit_mask(&self, tri_low: Vec3, tri_high: Vec3) -> u64 {
        let lx = Vec4::splat(tri_low.x);
        let ly = Vec4::splat(tri_low.y);
        let lz = Vec4::splat(tri_low.z);
        let hx = Vec4::splat(tri_high.x);
        let hy = Vec4::splat(tri_high.y);
        let hz = Vec4::splat(tri_high.z);
        let mut mask = 0u64;
        for (bi, blk) in self.blocks.iter().enumerate() {
            let hit = hx.cmpge(blk.min_x)
                & lx.cmple(blk.max_x)
                & hy.cmpge(blk.min_y)
                & ly.cmple(blk.max_y)
                & hz.cmpge(blk.min_z)
                & lz.cmple(blk.max_z);
            mask |= u64::from(hit.bitmask()) << (bi * 4);
        }
        mask
    }
}

/// Whether the segment `p`..`q` passes through the triangle `a`, `b`, `c`.
fn crosses(p: Vec3, q: Vec3, a: Vec3, b: Vec3, c: Vec3) -> bool {
    let normal = (b - a).cross(c - a);
    let (dp, dq) = ((p - a).dot(normal), (q - a).dot(normal));
    if dp * dq > 0.0 || dp == dq {
        return false;
    }
    inside(p + (q - p) * (dp / (dp - dq)), a, b, c).is_some()
}

/// Whether `at` lies on the same side of the axis `ends` as `target`.
fn on_own_side(at: Vec3, target: Vec3, [a, b]: [Vec3; 2]) -> bool {
    let out = at - closest_on_segment(at, a, b);
    let goal = target - closest_on_segment(target, a, b);
    out.dot(goal) >= 0.0
}

#[inline]
fn keep_distance_len(
    positions: &mut [Vec3],
    weights: &[f32],
    (a, b): (usize, usize),
    between: Vec3,
    length: f32,
    rest: f32,
    alpha: f32,
) {
    let (wa, wb) = (weights[a], weights[b]);
    if wa + wb == 0.0 || length < 1e-9 {
        return;
    }
    let way = between / length;
    let lambda = -(length - rest) / (wa + wb + alpha);
    positions[a] -= way * (lambda * wa);
    positions[b] += way * (lambda * wb);
}

/// The signed angle of the fold across the edge from `a` to `b` between
/// the triangles `a b c` and `b a d`, 0 when they lie flat.
fn fold_of([a, b, c, d]: [Vec3; 4]) -> f32 {
    let edge = b - a;
    let (one, other) = (edge.cross(c - a), (d - a).cross(edge));
    let along = edge.normalize_or_zero();
    one.cross(other).dot(along).atan2(one.dot(other))
}

/// The shares of `a`, `b` and `c` in `p`, when `p` lies on the triangle.
fn inside(p: Vec3, a: Vec3, b: Vec3, c: Vec3) -> Option<[f32; 3]> {
    let (ab, ac, ap) = (b - a, c - a, p - a);
    let (d00, d01, d11) = (ab.dot(ab), ab.dot(ac), ac.dot(ac));
    let (d20, d21) = (ap.dot(ab), ap.dot(ac));
    let denominator = d00 * d11 - d01 * d01;
    if denominator.abs() < 1e-12 {
        return None;
    }
    let v = (d11 * d20 - d01 * d21) / denominator;
    let w = (d00 * d21 - d01 * d20) / denominator;
    let u = 1.0 - v - w;
    (u >= 0.0 && v >= 0.0 && w >= 0.0).then_some([u, v, w])
}

/// Each particle's normal, the sum of its triangles' normals weighted by
/// their areas.
fn normals_of(triangles: &[[u32; 3]], positions: &[Vec3], normals: &mut [Vec3]) {
    normals.fill(Vec3::ZERO);
    for corners in triangles {
        let [a, b, c] = corners.map(|k| k as usize);
        let normal = (positions[b] - positions[a]).cross(positions[c] - positions[a]);
        for k in [a, b, c] {
            normals[k] += normal;
        }
    }
}

/// Flat contiguous triangle entry inside `FlatGrid`.
#[derive(Debug, Clone, Copy, Default)]
#[repr(C, align(32))]
struct FlatTri {
    tri: u32,
    _pad: u32,
    z_lo: f32,
    z_hi: f32,
    x_lo: f32,
    x_hi: f32,
    y_lo: f32,
    y_hi: f32,
}

/// The triangles of the sheet sorted into contiguous flat buckets of a spatial hash grid.
#[derive(Debug, Clone)]
struct FlatGrid {
    inv_size: f32,
    starts: [u32; BUCKETS],
    counts: [u32; BUCKETS],
    last_tri: [u16; BUCKETS],
    used_heads: Vec<u16>,
    cell_pairs: Vec<(u16, u16)>,
    tri_boxes: Vec<[f32; 6]>,
    flat: Vec<FlatTri>,
}

impl Default for FlatGrid {
    fn default() -> FlatGrid {
        FlatGrid {
            inv_size: 0.0,
            starts: [0; BUCKETS],
            counts: [0; BUCKETS],
            last_tri: [GRID_NONE; BUCKETS],
            used_heads: Vec::new(),
            cell_pairs: Vec::new(),
            tri_boxes: Vec::new(),
            flat: Vec::new(),
        }
    }
}

/// How far a particle moves in `Cloth::separate_edges` before its grid is
/// filled again.
const EDGE_SLACK: f32 = 0.032;

#[inline]
fn spread_bits_10(mut v: u32) -> u32 {
    v &= 0x3FF;
    v = (v | (v << 16)) & 0x0300_00FF;
    v = (v | (v << 8)) & 0x0300_F00F;
    v = (v | (v << 4)) & 0x030C_30C3;
    v = (v | (v << 2)) & 0x0924_9249;
    v
}

#[inline]
fn morton3d_10(s: Vec3, min_s: Vec3, scale: Vec3) -> u32 {
    let x = ((s.x - min_s.x) * scale.x).clamp(0.0, 1023.0) as u32;
    let y = ((s.y - min_s.y) * scale.y).clamp(0.0, 1023.0) as u32;
    let z = ((s.z - min_s.z) * scale.z).clamp(0.0, 1023.0) as u32;
    (spread_bits_10(x) << 2) | (spread_bits_10(y) << 1) | spread_bits_10(z)
}

#[derive(Debug, Clone, Copy)]
struct Block8 {
    min_x: [Vec4; 2],
    max_x: [Vec4; 2],
    min_y: [Vec4; 2],
    max_y: [Vec4; 2],
    min_z: [Vec4; 2],
    max_z: [Vec4; 2],
}

impl Block8 {
    #[inline]
    fn from_arrays(
        min_x: [f32; 8],
        max_x: [f32; 8],
        min_y: [f32; 8],
        max_y: [f32; 8],
        min_z: [f32; 8],
        max_z: [f32; 8],
    ) -> Block8 {
        Block8 {
            min_x: [
                Vec4::from_slice(&min_x[0..4]),
                Vec4::from_slice(&min_x[4..8]),
            ],
            max_x: [
                Vec4::from_slice(&max_x[0..4]),
                Vec4::from_slice(&max_x[4..8]),
            ],
            min_y: [
                Vec4::from_slice(&min_y[0..4]),
                Vec4::from_slice(&min_y[4..8]),
            ],
            max_y: [
                Vec4::from_slice(&max_y[0..4]),
                Vec4::from_slice(&max_y[4..8]),
            ],
            min_z: [
                Vec4::from_slice(&min_z[0..4]),
                Vec4::from_slice(&min_z[4..8]),
            ],
            max_z: [
                Vec4::from_slice(&max_z[0..4]),
                Vec4::from_slice(&max_z[4..8]),
            ],
        }
    }

    #[cfg(target_arch = "aarch64")]
    #[inline(always)]
    fn overlap_mask(&self, lx: Vec4, hx: Vec4, ly: Vec4, hy: Vec4, lz: Vec4, hz: Vec4) -> u8 {
        use std::arch::aarch64::{
            vaddv_u8, vand_u8, vandq_u32, vcgeq_f32, vcleq_f32, vld1_u8, vld1q_f32, vmovn_u16,
            vreinterpretq_u16_u32, vuzp1q_u16,
        };
        const MASK_BITS: [u8; 8] = [1, 2, 4, 8, 16, 32, 64, 128];
        // SAFETY: `as_ref().as_ptr()` and `MASK_BITS` point to valid aligned/fixed-size arrays.
        unsafe {
            let vlx = vld1q_f32(lx.as_ref().as_ptr());
            let vhx = vld1q_f32(hx.as_ref().as_ptr());
            let vly = vld1q_f32(ly.as_ref().as_ptr());
            let vhy = vld1q_f32(hy.as_ref().as_ptr());
            let vlz = vld1q_f32(lz.as_ref().as_ptr());
            let vhz = vld1q_f32(hz.as_ref().as_ptr());
            let h0 = vandq_u32(
                vandq_u32(
                    vandq_u32(
                        vcleq_f32(vld1q_f32(self.min_x[0].as_ref().as_ptr()), vhx),
                        vcgeq_f32(vld1q_f32(self.max_x[0].as_ref().as_ptr()), vlx),
                    ),
                    vandq_u32(
                        vcleq_f32(vld1q_f32(self.min_y[0].as_ref().as_ptr()), vhy),
                        vcgeq_f32(vld1q_f32(self.max_y[0].as_ref().as_ptr()), vly),
                    ),
                ),
                vandq_u32(
                    vcleq_f32(vld1q_f32(self.min_z[0].as_ref().as_ptr()), vhz),
                    vcgeq_f32(vld1q_f32(self.max_z[0].as_ref().as_ptr()), vlz),
                ),
            );
            let h1 = vandq_u32(
                vandq_u32(
                    vandq_u32(
                        vcleq_f32(vld1q_f32(self.min_x[1].as_ref().as_ptr()), vhx),
                        vcgeq_f32(vld1q_f32(self.max_x[1].as_ref().as_ptr()), vlx),
                    ),
                    vandq_u32(
                        vcleq_f32(vld1q_f32(self.min_y[1].as_ref().as_ptr()), vhy),
                        vcgeq_f32(vld1q_f32(self.max_y[1].as_ref().as_ptr()), vly),
                    ),
                ),
                vandq_u32(
                    vcleq_f32(vld1q_f32(self.min_z[1].as_ref().as_ptr()), vhz),
                    vcgeq_f32(vld1q_f32(self.max_z[1].as_ref().as_ptr()), vlz),
                ),
            );
            let p16 = vuzp1q_u16(vreinterpretq_u16_u32(h0), vreinterpretq_u16_u32(h1));
            let p8 = vmovn_u16(p16);
            vaddv_u8(vand_u8(p8, vld1_u8(MASK_BITS.as_ptr())))
        }
    }

    #[cfg(not(target_arch = "aarch64"))]
    #[inline(always)]
    fn overlap_mask(&self, lx: Vec4, hx: Vec4, ly: Vec4, hy: Vec4, lz: Vec4, hz: Vec4) -> u8 {
        let hit0 = self.min_x[0].cmple(hx)
            & self.max_x[0].cmpge(lx)
            & self.min_y[0].cmple(hy)
            & self.max_y[0].cmpge(ly)
            & self.min_z[0].cmple(hz)
            & self.max_z[0].cmpge(lz);
        let hit1 = self.min_x[1].cmple(hx)
            & self.max_x[1].cmpge(lx)
            & self.min_y[1].cmple(hy)
            & self.max_y[1].cmpge(ly)
            & self.min_z[1].cmple(hz)
            & self.max_z[1].cmpge(lz);
        (hit0.bitmask() | (hit1.bitmask() << 4)) as u8
    }

    #[inline(always)]
    fn bounds(&self) -> (f32, f32, f32, f32, f32, f32) {
        (
            self.min_x[0].min(self.min_x[1]).min_element(),
            self.max_x[0].max(self.max_x[1]).max_element(),
            self.min_y[0].min(self.min_y[1]).min_element(),
            self.max_y[0].max(self.max_y[1]).max_element(),
            self.min_z[0].min(self.min_z[1]).min_element(),
            self.max_z[0].max(self.max_z[1]).max_element(),
        )
    }
}

fn pack_parent_blocks_vecs(lows: &[Vec3], highs: &[Vec3], out: &mut Vec<Block8>) {
    out.clear();
    let n = lows.len();
    out.reserve(n.div_ceil(8));
    for base in (0..n).step_by(8) {
        let mut min_x = [f32::INFINITY; 8];
        let mut max_x = [f32::NEG_INFINITY; 8];
        let mut min_y = [f32::INFINITY; 8];
        let mut max_y = [f32::NEG_INFINITY; 8];
        let mut min_z = [f32::INFINITY; 8];
        let mut max_z = [f32::NEG_INFINITY; 8];
        let take = (n - base).min(8);
        for lane in 0..take {
            let lo = lows[base + lane];
            let hi = highs[base + lane];
            min_x[lane] = lo.x;
            max_x[lane] = hi.x;
            min_y[lane] = lo.y;
            max_y[lane] = hi.y;
            min_z[lane] = lo.z;
            max_z[lane] = hi.z;
        }
        out.push(Block8::from_arrays(
            min_x, max_x, min_y, max_y, min_z, max_z,
        ));
    }
}

fn pack_parent_blocks(children: &[Block8], out: &mut Vec<Block8>) {
    out.clear();
    let n = children.len();
    out.reserve(n.div_ceil(8));
    for base in (0..n).step_by(8) {
        let mut min_x = [f32::INFINITY; 8];
        let mut max_x = [f32::NEG_INFINITY; 8];
        let mut min_y = [f32::INFINITY; 8];
        let mut max_y = [f32::NEG_INFINITY; 8];
        let mut min_z = [f32::INFINITY; 8];
        let mut max_z = [f32::NEG_INFINITY; 8];
        let take = (n - base).min(8);
        for lane in 0..take {
            let (lx, hx, ly, hy, lz, hz) = children[base + lane].bounds();
            min_x[lane] = lx;
            max_x[lane] = hx;
            min_y[lane] = ly;
            max_y[lane] = hy;
            min_z[lane] = lz;
            max_z[lane] = hz;
        }
        out.push(Block8::from_arrays(
            min_x, max_x, min_y, max_y, min_z, max_z,
        ));
    }
}

#[derive(Debug, Clone, Default)]
struct Bvh8 {
    count: usize,
    keys: Vec<u64>,
    items: Vec<u32>,
    leaf_lows: Vec<Vec3>,
    leaf_highs: Vec<Vec3>,
    leaves: Vec<Block8>,
    nodes: Vec<Block8>,
    roots: Vec<Block8>,
}

impl Bvh8 {
    fn build_leaves_inner(&mut self, lows: &[Vec3], highs: &[Vec3], subset: Option<&[u32]>) {
        let count = subset.map_or(lows.len(), |s| s.len());
        self.count = count;
        if count == 0 {
            self.keys.clear();
            self.items.clear();
            self.leaf_lows.clear();
            self.leaf_highs.clear();
            self.leaves.clear();
            return;
        }
        let mut min_s = Vec3::splat(f32::INFINITY);
        let mut max_s = Vec3::splat(f32::NEG_INFINITY);
        match subset {
            Some(indices) => {
                for &idx_u32 in indices {
                    let i = idx_u32 as usize;
                    let s = lows[i] + highs[i];
                    min_s = min_s.min(s);
                    max_s = max_s.max(s);
                }
            }
            None => {
                for i in 0..count {
                    let s = lows[i] + highs[i];
                    min_s = min_s.min(s);
                    max_s = max_s.max(s);
                }
            }
        }
        let scale = Vec3::splat(1023.0) / (max_s - min_s).max(Vec3::splat(1e-6));
        self.keys.clear();
        self.keys.reserve(count);
        match subset {
            Some(indices) => {
                for &idx_u32 in indices {
                    let i = idx_u32 as usize;
                    let m = morton3d_10(lows[i] + highs[i], min_s, scale);
                    self.keys.push((u64::from(m) << 32) | u64::from(idx_u32));
                }
            }
            None => {
                for i in 0..count {
                    let m = morton3d_10(lows[i] + highs[i], min_s, scale);
                    self.keys.push((u64::from(m) << 32) | (i as u64));
                }
            }
        }
        self.keys.sort_unstable();
        self.items.clear();
        self.items
            .extend(self.keys.iter().map(|&k| (k & 0xFFFF_FFFF) as u32));
        let n_leaves = count.div_ceil(8);
        self.leaves.clear();
        self.leaf_lows.clear();
        self.leaf_highs.clear();
        self.leaves.reserve(n_leaves);
        self.leaf_lows.reserve(n_leaves);
        self.leaf_highs.reserve(n_leaves);
        for base in (0..count).step_by(8) {
            let mut min_x = [f32::INFINITY; 8];
            let mut max_x = [f32::NEG_INFINITY; 8];
            let mut min_y = [f32::INFINITY; 8];
            let mut max_y = [f32::NEG_INFINITY; 8];
            let mut min_z = [f32::INFINITY; 8];
            let mut max_z = [f32::NEG_INFINITY; 8];
            let mut bl = Vec3::splat(f32::INFINITY);
            let mut bh = Vec3::splat(f32::NEG_INFINITY);
            let take = (count - base).min(8);
            for lane in 0..take {
                let idx = self.items[base + lane] as usize;
                let lo = lows[idx];
                let hi = highs[idx];
                bl = bl.min(lo);
                bh = bh.max(hi);
                min_x[lane] = lo.x;
                max_x[lane] = hi.x;
                min_y[lane] = lo.y;
                max_y[lane] = hi.y;
                min_z[lane] = lo.z;
                max_z[lane] = hi.z;
            }
            self.leaf_lows.push(bl);
            self.leaf_highs.push(bh);
            self.leaves.push(Block8::from_arrays(
                min_x, max_x, min_y, max_y, min_z, max_z,
            ));
        }
    }

    fn build(&mut self, lows: &[Vec3], highs: &[Vec3], subset: Option<&[u32]>) {
        self.build_leaves_inner(lows, highs, subset);
        if self.count == 0 {
            self.nodes.clear();
            self.roots.clear();
            return;
        }
        pack_parent_blocks_vecs(&self.leaf_lows, &self.leaf_highs, &mut self.nodes);
        pack_parent_blocks(&self.nodes, &mut self.roots);
    }

    fn build_leaves_only(&mut self, lows: &[Vec3], highs: &[Vec3], subset: &[u32]) {
        self.build_leaves_inner(lows, highs, Some(subset));
    }

    #[inline(never)]
    fn query_ranks(&self, low: Vec3, high: Vec3, min_rank: usize, out: &mut Vec<u32>) {
        out.clear();
        if min_rank >= self.count {
            return;
        }
        let lx = Vec4::splat(low.x);
        let hx = Vec4::splat(high.x);
        let ly = Vec4::splat(low.y);
        let hy = Vec4::splat(high.y);
        let lz = Vec4::splat(low.z);
        let hz = Vec4::splat(high.z);
        let min_r = min_rank >> 9;
        let min_n = min_rank >> 6;
        let min_l = min_rank >> 3;
        let r_mask0 = !0u8 << ((min_rank >> 6) & 7);
        let n_mask0 = !0u8 << ((min_rank >> 3) & 7);
        let l_mask0 = !0u8 << (min_rank & 7);
        for (ri, root) in self.roots[min_r..].iter().enumerate() {
            let r = min_r + ri;
            let mut rm = root.overlap_mask(lx, hx, ly, hy, lz, hz);
            if r == min_r {
                rm &= r_mask0;
            }
            while rm != 0 {
                let bn = rm.trailing_zeros() as usize;
                rm &= rm - 1;
                let n = (r << 3) + bn;
                let mut nm = self.nodes[n].overlap_mask(lx, hx, ly, hy, lz, hz);
                if n == min_n {
                    nm &= n_mask0;
                }
                while nm != 0 {
                    let bl = nm.trailing_zeros() as usize;
                    nm &= nm - 1;
                    let l = (n << 3) + bl;
                    let mut lm = self.leaves[l].overlap_mask(lx, hx, ly, hy, lz, hz);
                    if l == min_l {
                        lm &= l_mask0;
                    }
                    while lm != 0 {
                        let bi = lm.trailing_zeros() as usize;
                        lm &= lm - 1;
                        out.push(((l << 3) + bi) as u32);
                    }
                }
            }
        }
    }

    #[inline(never)]
    fn query_leaves(&self, low: Vec3, high: Vec3, min_leaf: usize, out: &mut Vec<u32>) {
        out.clear();
        if min_leaf >= self.leaves.len() {
            return;
        }
        let lx = Vec4::splat(low.x);
        let hx = Vec4::splat(high.x);
        let ly = Vec4::splat(low.y);
        let hy = Vec4::splat(high.y);
        let lz = Vec4::splat(low.z);
        let hz = Vec4::splat(high.z);
        let min_r = min_leaf >> 6;
        let min_n = min_leaf >> 3;
        let r_mask0 = !0u8 << ((min_leaf >> 3) & 7);
        let n_mask0 = !0u8 << (min_leaf & 7);
        for (ri, root) in self.roots[min_r..].iter().enumerate() {
            let r = min_r + ri;
            let mut rm = root.overlap_mask(lx, hx, ly, hy, lz, hz);
            if r == min_r {
                rm &= r_mask0;
            }
            while rm != 0 {
                let bn = rm.trailing_zeros() as usize;
                rm &= rm - 1;
                let n = (r << 3) + bn;
                let mut nm = self.nodes[n].overlap_mask(lx, hx, ly, hy, lz, hz);
                if n == min_n {
                    nm &= n_mask0;
                }
                while nm != 0 {
                    let bl = nm.trailing_zeros() as usize;
                    nm &= nm - 1;
                    out.push(((n << 3) + bl) as u32);
                }
            }
        }
    }
}

/// The pairs of edges that `Cloth::separate_edges` tests, kept between
/// substeps.
struct Pairing<'a> {
    sweep: &'a mut Sweep,
    /// Where each particle was when the pairs were found.
    at: &'a mut Vec<Vec3>,
    starts: &'a mut Vec<u32>,
    pairs: &'a mut Vec<u16>,
}

impl Pairing<'_> {
    /// Whether a particle, of `only` or of all, has moved farther than
    /// `EDGE_SLACK` since the pairs were found, or none were found.
    fn moved(&self, positions: &[Vec3], only: Option<&[usize]>) -> bool {
        let most = EDGE_SLACK * EDGE_SLACK;
        let far = |k: usize| positions[k].distance_squared(self.at[k]) > most;
        match only {
            _ if self.at.len() != positions.len() => true,
            Some(only) => only.iter().any(|&k| far(k)),
            None => (0..positions.len()).any(far),
        }
    }

    /// Each edge of `segments` paired with every later edge whose box,
    /// grown by `fold` and twice `EDGE_SLACK`, overlaps its own, where one
    /// of the two keeps apart from the others (`apart`,
    /// `Pattern::edges_apart`), at least one endpoint is free (`free`),
    /// and the two edges share no endpoint. Uses dual-leaf `Bvh8` overlap
    /// culling for both `A × A` and `B × A`.
    #[inline(never)]
    fn find(
        &mut self,
        (segments, apart, free): (&[[u32; 3]], &[bool], &[bool]),
        positions: &[Vec3],
        fold: f32,
    ) {
        self.at.clear();
        self.at.extend_from_slice(positions);
        let n = segments.len();
        if n == 0 {
            self.starts.clear();
            self.starts.push(0);
            self.pairs.clear();
            return;
        }
        assert!(n <= u16::MAX as usize);
        let grown = Vec3::splat(fold * 0.5 + EDGE_SLACK);
        let Sweep {
            raw_low,
            raw_high,
            a_indices,
            b_indices,
            bvh_a,
            bvh_b,
            a_edge,
            a_v0,
            a_v1,
            a_free,
            a_low,
            a_high,
            b_edge,
            b_v0,
            b_v1,
            b_free,
            b_low,
            b_high,
            query_hits,
            raw_pairs,
            counts,
        } = self.sweep;
        raw_low.clear();
        raw_high.clear();
        raw_low.reserve(n);
        raw_high.reserve(n);
        a_indices.clear();
        b_indices.clear();
        for (e, &[p, q, _]) in segments.iter().enumerate() {
            let (vp, vq) = (self.at[p as usize], self.at[q as usize]);
            raw_low.push(vp.min(vq) - grown);
            raw_high.push(vp.max(vq) + grown);
            if apart[e] {
                a_indices.push(e as u32);
            } else {
                b_indices.push(e as u32);
            }
        }
        let na = a_indices.len();
        if na == 0 {
            self.starts.clear();
            self.starts.resize(n + 1, 0);
            self.pairs.clear();
            return;
        }
        bvh_a.build(raw_low, raw_high, Some(a_indices));
        a_edge.clear();
        a_v0.clear();
        a_v1.clear();
        a_free.clear();
        a_low.clear();
        a_high.clear();
        a_edge.reserve(na);
        a_v0.reserve(na);
        a_v1.reserve(na);
        a_free.reserve(na);
        a_low.reserve(na);
        a_high.reserve(na);
        for &e_u32 in &bvh_a.items {
            let e = e_u32 as usize;
            a_edge.push(e_u32 as u16);
            a_v0.push(segments[e][0]);
            a_v1.push(segments[e][1]);
            a_free.push(u8::from(free[e]));
            a_low.push(raw_low[e]);
            a_high.push(raw_high[e]);
        }
        raw_pairs.clear();
        if raw_pairs.capacity() < n * 8 {
            raw_pairs.reserve(n * 8);
        }
        let n_leaves_a = bvh_a.leaves.len();
        if query_hits.capacity() < n_leaves_a {
            query_hits.reserve(n_leaves_a);
        }
        // Pass 1: A x A
        for la in 0..n_leaves_a {
            let blk_a = bvh_a.leaves[la];
            let base_a = la << 3;
            let take_a = (na - base_a).min(8);
            // Intra-leaf pairs
            for i in 0..take_a.saturating_sub(1) {
                let p = base_a + i;
                let lo_p = a_low[p];
                let hi_p = a_high[p];
                let mut m = blk_a.overlap_mask(
                    Vec4::splat(lo_p.x),
                    Vec4::splat(hi_p.x),
                    Vec4::splat(lo_p.y),
                    Vec4::splat(hi_p.y),
                    Vec4::splat(lo_p.z),
                    Vec4::splat(hi_p.z),
                ) & (!0u8 << (i + 1));
                if m != 0 {
                    let p_edge = a_edge[p];
                    let (ia, ib) = (a_v0[p], a_v1[p]);
                    let p_free = a_free[p];
                    while m != 0 {
                        let j = m.trailing_zeros() as usize;
                        m &= m - 1;
                        let q = base_a + j;
                        if (p_free | a_free[q]) != 0 {
                            let (ja, jb) = (a_v0[q], a_v1[q]);
                            if ia != ja && ia != jb && ib != ja && ib != jb {
                                let q_edge = a_edge[q];
                                raw_pairs.push((p_edge.min(q_edge), p_edge.max(q_edge)));
                            }
                        }
                    }
                }
            }
            // Inter-leaf pairs (lb > la)
            if la + 1 < n_leaves_a {
                bvh_a.query_leaves(
                    bvh_a.leaf_lows[la],
                    bvh_a.leaf_highs[la],
                    la + 1,
                    query_hits,
                );
                for &lb_u32 in query_hits.iter() {
                    let lb = lb_u32 as usize;
                    let ll = bvh_a.leaf_lows[lb];
                    let lh = bvh_a.leaf_highs[lb];
                    let mut active_a = blk_a.overlap_mask(
                        Vec4::splat(ll.x),
                        Vec4::splat(lh.x),
                        Vec4::splat(ll.y),
                        Vec4::splat(lh.y),
                        Vec4::splat(ll.z),
                        Vec4::splat(lh.z),
                    );
                    let blk_b = bvh_a.leaves[lb];
                    let base_b = lb << 3;
                    while active_a != 0 {
                        let i = active_a.trailing_zeros() as usize;
                        active_a &= active_a - 1;
                        let p = base_a + i;
                        let lo_p = a_low[p];
                        let hi_p = a_high[p];
                        let mut m = blk_b.overlap_mask(
                            Vec4::splat(lo_p.x),
                            Vec4::splat(hi_p.x),
                            Vec4::splat(lo_p.y),
                            Vec4::splat(hi_p.y),
                            Vec4::splat(lo_p.z),
                            Vec4::splat(hi_p.z),
                        );
                        if m != 0 {
                            let p_edge = a_edge[p];
                            let (ia, ib) = (a_v0[p], a_v1[p]);
                            let p_free = a_free[p];
                            while m != 0 {
                                let j = m.trailing_zeros() as usize;
                                m &= m - 1;
                                let q = base_b + j;
                                if (p_free | a_free[q]) != 0 {
                                    let (ja, jb) = (a_v0[q], a_v1[q]);
                                    if ia != ja && ia != jb && ib != ja && ib != jb {
                                        let q_edge = a_edge[q];
                                        raw_pairs.push((p_edge.min(q_edge), p_edge.max(q_edge)));
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        // Pass 2: B x A (dual-leaf traversal)
        if !b_indices.is_empty() {
            let nb = b_indices.len();
            bvh_b.build_leaves_only(raw_low, raw_high, b_indices);
            b_edge.clear();
            b_v0.clear();
            b_v1.clear();
            b_free.clear();
            b_low.clear();
            b_high.clear();
            b_edge.reserve(nb);
            b_v0.reserve(nb);
            b_v1.reserve(nb);
            b_free.reserve(nb);
            b_low.reserve(nb);
            b_high.reserve(nb);
            for &e_u32 in &bvh_b.items {
                let e = e_u32 as usize;
                b_edge.push(e_u32 as u16);
                b_v0.push(segments[e][0]);
                b_v1.push(segments[e][1]);
                b_free.push(u8::from(free[e]));
                b_low.push(raw_low[e]);
                b_high.push(raw_high[e]);
            }
            for lb in 0..bvh_b.leaves.len() {
                bvh_a.query_leaves(bvh_b.leaf_lows[lb], bvh_b.leaf_highs[lb], 0, query_hits);
                if query_hits.is_empty() {
                    continue;
                }
                let blk_b = bvh_b.leaves[lb];
                let base_b = lb << 3;
                for &la_u32 in query_hits.iter() {
                    let la = la_u32 as usize;
                    let ll = bvh_a.leaf_lows[la];
                    let lh = bvh_a.leaf_highs[la];
                    let mut active_b = blk_b.overlap_mask(
                        Vec4::splat(ll.x),
                        Vec4::splat(lh.x),
                        Vec4::splat(ll.y),
                        Vec4::splat(lh.y),
                        Vec4::splat(ll.z),
                        Vec4::splat(lh.z),
                    );
                    let blk_a = bvh_a.leaves[la];
                    let base_a = la << 3;
                    while active_b != 0 {
                        let i = active_b.trailing_zeros() as usize;
                        active_b &= active_b - 1;
                        let p = base_b + i;
                        let lo_p = b_low[p];
                        let hi_p = b_high[p];
                        let mut m = blk_a.overlap_mask(
                            Vec4::splat(lo_p.x),
                            Vec4::splat(hi_p.x),
                            Vec4::splat(lo_p.y),
                            Vec4::splat(hi_p.y),
                            Vec4::splat(lo_p.z),
                            Vec4::splat(hi_p.z),
                        );
                        if m != 0 {
                            let b_e = b_edge[p];
                            let (ia, ib) = (b_v0[p], b_v1[p]);
                            let p_free = b_free[p];
                            while m != 0 {
                                let j = m.trailing_zeros() as usize;
                                m &= m - 1;
                                let q = base_a + j;
                                if (p_free | a_free[q]) != 0 {
                                    let (ja, jb) = (a_v0[q], a_v1[q]);
                                    if ia != ja && ia != jb && ib != ja && ib != jb {
                                        let q_edge = a_edge[q];
                                        raw_pairs.push((b_e.min(q_edge), b_e.max(q_edge)));
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        let raw = raw_pairs.as_slice();
        counts.clear();
        counts.resize(n, 0);
        let clo = &mut counts[..n];
        for &(lo, _) in raw {
            clo[lo as usize] += 1;
        }
        self.starts.clear();
        self.starts.reserve(n + 1);
        let mut acc = 0u32;
        for c in clo.iter_mut() {
            self.starts.push(acc);
            let len = *c;
            *c = acc;
            acc += len;
        }
        self.starts.push(acc);
        self.pairs.resize(acc as usize, 0);
        let pairs_out = &mut self.pairs[..acc as usize];
        for &(lo, hi) in raw {
            let dst = &mut clo[lo as usize];
            pairs_out[*dst as usize] = hi;
            *dst += 1;
        }
        let starts = &self.starts[..=n];
        for i in 0..n {
            let s = starts[i] as usize;
            let e = starts[i + 1] as usize;
            if e - s > 1 {
                pairs_out[s..e].sort_unstable();
            }
        }
    }
}

/// The scratch of `Pairing::find`.
#[derive(Debug, Clone, Default)]
struct Sweep {
    raw_low: Vec<Vec3>,
    raw_high: Vec<Vec3>,
    a_indices: Vec<u32>,
    b_indices: Vec<u32>,
    bvh_a: Bvh8,
    bvh_b: Bvh8,
    a_edge: Vec<u16>,
    a_v0: Vec<u32>,
    a_v1: Vec<u32>,
    a_free: Vec<u8>,
    a_low: Vec<Vec3>,
    a_high: Vec<Vec3>,
    b_edge: Vec<u16>,
    b_v0: Vec<u32>,
    b_v1: Vec<u32>,
    b_free: Vec<u8>,
    b_low: Vec<Vec3>,
    b_high: Vec<Vec3>,
    query_hits: Vec<u32>,
    raw_pairs: Vec<(u16, u16)>,
    counts: Vec<u32>,
}

#[inline(always)]
fn check_tangle_tri(
    t: usize,
    (edge_a, edge_b): (u32, u32),
    (p, q_pt, middle, half_vec): (Vec3, Vec3, Vec3, Vec3),
    (triangles, positions): (&[[u32; 3]], &[Vec3]),
    tangled: &mut [bool],
    edge_tangled: &mut bool,
    any_tangled: &mut bool,
) {
    let corners = triangles[t];
    if corners[0] == edge_a
        || corners[1] == edge_a
        || corners[2] == edge_a
        || corners[0] == edge_b
        || corners[1] == edge_b
        || corners[2] == edge_b
    {
        return;
    }
    if *edge_tangled
        && tangled[corners[0] as usize]
        && tangled[corners[1] as usize]
        && tangled[corners[2] as usize]
    {
        return;
    }
    let a = positions[corners[0] as usize];
    let b = positions[corners[1] as usize];
    let c = positions[corners[2] as usize];
    let normal = (b - a).cross(c - a);
    let (dp, dq) = ((p - a).dot(normal), (q_pt - a).dot(normal));
    if dp * dq > 0.0 || dp == dq {
        return;
    }
    let low = a.min(b).min(c) - half_vec;
    let high = a.max(b).max(c) + half_vec;
    if !(middle.cmpge(low).all() && middle.cmple(high).all()) {
        return;
    }
    if inside(p + (q_pt - p) * (dp / (dp - dq)), a, b, c).is_some() {
        tangled[corners[0] as usize] = true;
        tangled[corners[1] as usize] = true;
        tangled[corners[2] as usize] = true;
        tangled[edge_a as usize] = true;
        tangled[edge_b as usize] = true;
        *edge_tangled = true;
        *any_tangled = true;
    }
}

/// How much `Cloth::find_tangles` grows each box, against rounding.
const TANGLE_MARGIN: f32 = 1e-3;

/// The grid's number of buckets (must be a power of two).
const BUCKETS: usize = 4096;
const GRID_NONE: u16 = u16::MAX;

impl FlatGrid {
    /// The triangles at `positions`, each in every cell its box touches,
    /// grown by `margin`, sorted into contiguous flat buckets. Ascending
    /// triangle iteration preserves ascending triangle order per bucket.
    #[inline(never)]
    fn fill(&mut self, triangles: &[[u32; 3]], positions: &[Vec3], margin: f32, size: f32) {
        assert!(triangles.len() < u16::MAX as usize);
        self.inv_size = 1.0 / size;
        for &b in &self.used_heads {
            let bu = b as usize;
            self.starts[bu] = 0;
            self.counts[bu] = 0;
            self.last_tri[bu] = GRID_NONE;
        }
        self.used_heads.clear();
        self.cell_pairs.clear();
        let min_cap = triangles.len() * 6;
        if self.cell_pairs.capacity() < min_cap {
            self.cell_pairs.reserve(min_cap);
        }
        self.tri_boxes.resize(triangles.len(), [0.0; 6]);
        let margin_v = Vec3A::splat(margin);
        let inv_v = Vec3A::splat(self.inv_size);
        for (t, corners) in triangles.iter().enumerate() {
            let va = Vec3A::from(positions[corners[0] as usize]);
            let vb = Vec3A::from(positions[corners[1] as usize]);
            let vc = Vec3A::from(positions[corners[2] as usize]);
            let low = va.min(vb).min(vc) - margin_v;
            let high = va.max(vb).max(vc) + margin_v;
            self.tri_boxes[t] = [low.z, high.z, low.x, high.x, low.y, high.y];
            let c_low = (low * inv_v).floor().as_ivec3().to_array();
            let c_high = (high * inv_v).floor().as_ivec3().to_array();
            let t_u16 = t as u16;
            for x in c_low[0]..=c_high[0] {
                for y in c_low[1]..=c_high[1] {
                    for z in c_low[2]..=c_high[2] {
                        let bucket = hash([x, y, z]) as usize;
                        if self.last_tri[bucket] == t_u16 {
                            continue;
                        }
                        self.last_tri[bucket] = t_u16;
                        if self.counts[bucket] == 0 {
                            self.used_heads.push(bucket as u16);
                        }
                        self.counts[bucket] += 1;
                        self.cell_pairs.push((bucket as u16, t_u16));
                    }
                }
            }
        }
        let mut acc = 0u32;
        for &b in &self.used_heads {
            let bu = b as usize;
            self.starts[bu] = acc;
            let c = self.counts[bu];
            self.counts[bu] = acc;
            acc += c;
        }
        self.flat.resize(acc as usize, FlatTri::default());
        for &(b, t) in &self.cell_pairs {
            let dst = &mut self.counts[b as usize];
            let tb = self.tri_boxes[t as usize];
            self.flat[*dst as usize] = FlatTri {
                tri: u32::from(t),
                _pad: 0,
                z_lo: tb[0],
                z_hi: tb[1],
                x_lo: tb[2],
                x_hi: tb[3],
                y_lo: tb[4],
                y_hi: tb[5],
            };
            *dst += 1;
        }
    }
}

fn hash([x, y, z]: [i32; 3]) -> u32 {
    let h = (x as u32).wrapping_mul(73_856_093)
        ^ (y as u32).wrapping_mul(19_349_663)
        ^ (z as u32).wrapping_mul(83_492_791);
    h & (BUCKETS as u32 - 1)
}
