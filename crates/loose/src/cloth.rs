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

use glam::{Mat4, Quat, Vec3, Vec3A};
use ragdoll::closest_on_segment;

use crate::air::{Air, Gusts, Puff};
use crate::body::{
    Body, Capsule, Collision, Contact, FIT_MOST, INSIDE_MARGIN, Resting, SMALLEST, Touched,
    axis_share, closest_between, contacts, respond,
};
use crate::profile::{self, Class, Garment, Override, PartRow, Role, Values, Worn};
use crate::solver::{
    Before, FLOOR_MARGIN, FRICTION, aerodynamic, backstop, blend, limited, out_along, pushed_out,
    schedule, walk,
};
use crate::{Frame, Settings, Skeleton};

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
            bend: 3e-2,
            damping: 0.5,
            edge_damping: 30.0,
            inertia: 1.0,
            aero: 2.0,
            thickness: 0.02,
            fold: 0.012,
            self_friction: 0.3,
            untangle: 3e-5,
            along: 1.0,
        }
    }
}

impl Fabric {
    /// The defaults with the values that `spec` names changed, as
    /// `bend=1e-1,damping=2`. It is a tuning aid. Returns the names it
    /// does not know.
    pub fn with(spec: &str) -> (Fabric, Vec<String>) {
        let mut fabric = Fabric::default();
        let mut unknown = Vec::new();
        for pair in spec.split(',').filter(|pair| !pair.trim().is_empty()) {
            let parsed = pair
                .split_once('=')
                .and_then(|(name, value)| Some((name.trim(), value.trim().parse::<f32>().ok()?)));
            let field = parsed.and_then(|(name, value)| {
                let field = match name {
                    "stretch" => &mut fabric.stretch,
                    "most_stretch" => &mut fabric.most_stretch,
                    "bend" => &mut fabric.bend,
                    "damping" => &mut fabric.damping,
                    "edge_damping" => &mut fabric.edge_damping,
                    "inertia" => &mut fabric.inertia,
                    "aero" => &mut fabric.aero,
                    "thickness" => &mut fabric.thickness,
                    "fold" => &mut fabric.fold,
                    "self_friction" => &mut fabric.self_friction,
                    "untangle" => &mut fabric.untangle,
                    "along" => &mut fabric.along,
                    _ => return None,
                };
                Some((field, value))
            });
            match field {
                Some((field, value)) => *field = value,
                None => unknown.push(pair.to_string()),
            }
        }
        (fabric, unknown)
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
    /// Each free particle's path along the mesh from the pinned band
    /// (metres).
    paths: Vec<f32>,
    /// Each particle's share of its weight on the legs that hangs from
    /// the anchor (`Sheet::hangs`), or 1 where the sheet gives none.
    hangs: Vec<f32>,
    /// How many particles were pinned because their piece of the sheet has
    /// no pinned particle (`pin_unheld_pieces`).
    stranded: usize,
    /// How far each pinned particle keeps from the thighs.
    pinned_thighs: Vec<Thighs>,
    edges: Vec<Pair>,
    bends: Vec<Hinge>,
    tethers: Vec<Pair>,
    /// The outer side's triangles with a free corner, in particles.
    triangles: Vec<[u32; 3]>,
    /// The lines of the body that the triangles keep off
    /// (`Cloth::keep_off_lines`).
    lines: Vec<Line>,
    /// The lines that each triangle keeps off, and how far from each. A
    /// contact's `capsule` is the line's index in `lines`. A triangle of a
    /// legs skirt with a corner that the legs carry keeps off no leg line.
    /// The original skin already puts the leg's line through such a
    /// triangle, and pushing it off folded the robe through itself.
    faces: Vec<Vec<Contact>>,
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
    /// The edges that keep off the arms and the hands
    /// (`Cloth::keep_edges_off_arms`): both ends are of a garment with
    /// `Values::drawn_limbs`, and one is free.
    arm_edges: Vec<u32>,
    /// Whether each triangle keeps off the body's lines only on its own
    /// side: all its corners are of a garment with `Values::one_sided_body`.
    faces_one_sided: Vec<bool>,
    /// Each sheet's mesh name, for the print.
    sheet_names: Vec<String>,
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
                let share = hangs.map_or(0.0, |share| {
                    (share.clamp(0.0, 1.0) * HANG_STEPS).round() / HANG_STEPS
                });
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
        let mut number = vec![u32::MAX; count];
        let mut places = Vec::new();
        let mut skins = Vec::new();
        let mut rest_at = Vec::new();
        let mut hangs = Vec::new();
        let mut garments: Vec<Garment> = Vec::new();
        // Each garment's name and class as derived, before a profiles file
        // changes its class.
        let mut derived: Vec<(String, Class)> = Vec::new();
        let mut garment_of = Vec::new();
        let mut used = vec![false; count];
        for corner in outer.iter().flatten() {
            used[*corner as usize] = true;
        }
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
            let name = match (vertex.legs_skirt, vertex.source) {
                (true, _) => sheets[vertex.sheet].name.clone(),
                (false, Some(tree)) => trees[tree].name.clone(),
                (false, None) => String::from("body"),
            };
            let index = (derived.iter())
                .position(|(n, c)| *n == name && *c == class)
                .unwrap_or_else(|| {
                    derived.push((name.clone(), class));
                    let mut garment = Garment {
                        name,
                        class,
                        values: class.values(),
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
        for hinge in &mut bends {
            hinge.damping = (hinge.corners.iter())
                .filter(|&&k| hangs[k as usize] < 1.0)
                .map(|&k| values(k as usize).fold_damping)
                .fold(0.0, f32::max);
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
        let arm_edges = (edges.iter().enumerate())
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
        let sides = (collision.contacts.iter().zip(&rest_at))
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
        let faces = (triangles.iter())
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
                        let (shares, on_line, _) = nearest_to_segment([p, q], at);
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
            let drawing = if p != u32::MAX && (weights[p as usize] > 0.0 || in_robe[index]) {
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
            paths: along,
            hangs,
            pinned_thighs,
            edges,
            bends,
            tethers,
            triangles,
            lines,
            faces,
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
            arm_edges,
            faces_one_sided,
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
        offset: frame.inverse() * (p - on),
    };
    (follower, p.distance(on))
}

/// The frame of the sheet at `shares` of the corners `corners`, whose
/// places are in `at` and whose normals (`normals_of`) are in `normals`. It
/// lies along the triangle's first edge, and its normal is the corners'
/// normals blended, so that the robe's inner side bends with the outer side
/// at a fold.
fn follower_frame(corners: [u32; 3], shares: [f32; 3], at: &[Vec3], normals: &[Vec3]) -> Quat {
    let [a, b, c] = corners.map(|k| at[k as usize]);
    let frame = frame_of(a, b, c);
    let normal = (corners.iter().zip(shares))
        .map(|(&k, share)| normals[k as usize].normalize_or_zero() * share)
        .sum::<Vec3>()
        .try_normalize();
    match normal {
        Some(normal) => {
            let along = frame * Vec3::X;
            let along = (along - normal * along.dot(normal))
                .try_normalize()
                .unwrap_or_else(|| normal.any_orthonormal_vector());
            Quat::from_mat3(&glam::Mat3::from_cols(along, normal.cross(along), normal))
        }
        None => frame,
    }
}

fn on_triangle(p: Vec3, a: Vec3, b: Vec3, c: Vec3) -> Vec3 {
    let shares = closest_on_triangle(p, a, b, c);
    a * shares[0] + b * shares[1] + c * shares[2]
}

/// A triangle's own frame: along its first edge, across it in its plane,
/// and its normal.
fn frame_of(a: Vec3, b: Vec3, c: Vec3) -> Quat {
    let along = (b - a).normalize_or(Vec3::X);
    let normal = (b - a)
        .cross(c - a)
        .normalize_or(along.any_orthonormal_vector());
    let across = normal.cross(along);
    Quat::from_mat3(&glam::Mat3::from_cols(along, across, normal))
}

/// The shares of the corners `a`, `b` and `c` in the point of the triangle
/// nearest to `p` (Ericson, "Real-Time Collision Detection", 5.1.5).
fn closest_on_triangle(p: Vec3, a: Vec3, b: Vec3, c: Vec3) -> [f32; 3] {
    let (ab, ac, ap) = (b - a, c - a, p - a);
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
    targets: Vec<Vec3>,
    targets_now: Vec<Vec3>,
    capsules: Vec<Capsule>,
    capsules_now: Vec<Capsule>,
    capsules_was: Vec<Capsule>,
    /// The substeps taken so far. The cloth keeps out of itself on every
    /// one, or on every few of them (`SELF_RATE`).
    ticks: u32,
    /// The seconds since the tangles were last looked for (`TANGLE_RATE`).
    tangles_due: f32,
    /// The widest radius of each body part's shape (`Shape::extent`), or
    /// zero for a part without one.
    shape_most: Vec<f32>,
    /// The most that any triangle keeps from each line of the body,
    /// without the fit and the cloth's thickness (`keep_off_lines`).
    line_most: Vec<f32>,
    h_was: f32,
    /// With fixed substeps (`schedule`), the time from the last substep's
    /// end to the last frame's end. `before` then holds the body at the
    /// last substep's end, and the next frame's substeps start there.
    carried: f32,
    uncollided: Vec<Vec3>,
    /// The contacts of one particle in a substep, with the radius it keeps
    /// now (`Contact::now`), kept to save allocating them.
    contacts_now: Vec<Contact>,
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
    grid: Grid,
    /// The sheet's edges, each as a triangle with its second end twice.
    segments: Vec<[u32; 3]>,
    edge_sweep: Sweep,
    /// Where each particle was when the edges' pairs were last found.
    edge_pairs_at: Vec<Vec3>,
    /// The triangles that `find_tangles` tests against one edge, a bit
    /// each.
    tangle_marks: Vec<u64>,
    /// Each edge's box grown by `separate_edges`'s reach, at its start.
    edge_reach: Vec<(Vec3A, Vec3A)>,
    /// The edges after each edge that `separate_edges` tests against it,
    /// as they were last found. Edge `i`'s run of
    /// `edge_pairs` starts at `edge_pair_starts[i]`.
    edge_pair_starts: Vec<u32>,
    edge_pairs: Vec<u32>,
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
    drawn: Vec<(Vec3, Vec3)>,
}

impl Cloth {
    pub fn new(pattern: Arc<Pattern>, fabric: Fabric, settings: Settings) -> Cloth {
        let count = pattern.places.len();
        Cloth {
            fabric,
            settings,
            positions: vec![Vec3::ZERO; count],
            previous: vec![Vec3::ZERO; count],
            targets: vec![Vec3::ZERO; count],
            targets_now: vec![Vec3::ZERO; count],
            capsules: Vec::new(),
            capsules_now: Vec::new(),
            capsules_was: Vec::new(),
            ticks: 0,
            tangles_due: f32::INFINITY,
            shape_most: (pattern.body.parts.iter())
                .map(|part| part.shape.as_ref().map_or(0.0, |shape| shape.extent()[1]))
                .collect(),
            line_most: {
                let mut most = vec![0.0f32; pattern.lines.len()];
                for contact in pattern.faces.iter().flatten() {
                    most[contact.capsule] =
                        most[contact.capsule].max(contact.radius.max(contact.bare));
                }
                most
            },
            h_was: 1.0 / settings.rate,
            carried: 0.0,
            uncollided: vec![Vec3::ZERO; count],
            contacts_now: Vec::new(),
            collided: vec![Vec3::ZERO; count],
            turns: Vec::with_capacity(pattern.axes.len()),
            touched: vec![None; count],
            normals: vec![Vec3::ZERO; count],
            unpushed_at: Vec::with_capacity(pattern.unpushed.len()),
            grid: Grid::default(),
            segments: (pattern.edges.iter())
                .map(|edge| [edge.a, edge.b, edge.b])
                .collect(),
            edge_sweep: Sweep::default(),
            edge_pairs_at: Vec::new(),
            tangle_marks: Vec::new(),
            edge_reach: Vec::new(),
            edge_pair_starts: Vec::new(),
            edge_pairs: Vec::new(),
            tangled: vec![false; count],
            pace: (FULL, 0.0),
            passes: 1,
            frames: Vec::new(),
            bone_matrices: Vec::with_capacity(pattern.bones.len()),
            before: None,
            anchor_world: Frame::IDENTITY,
            surface: vec![Vec3::ZERO; count],
            drawn: Vec::with_capacity(pattern.drawn.len()),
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
                let targets = std::mem::replace(&mut self.targets_now, self.targets.clone());
                let substep_capsules = std::mem::replace(&mut self.capsules_now, capsules.to_vec());
                self.turn_capsules();
                let floor = floor.map(|height| {
                    let up = anchor.rotation.inverse() * Vec3::Z;
                    (up, height - anchor.translation.z)
                });
                self.collide(floor, true);
                self.targets_now = targets;
                self.capsules_now = substep_capsules;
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
        if crate::switches::on("steady") {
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
        let floor = floor.map(|height| {
            let up = anchor_to.rotation.inverse() * Vec3::Z;
            (up, height - anchor_to.translation.z)
        });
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
        let gravity = anchor_to.rotation.inverse()
            * self.settings.gravity
            * (1.0 + 1e-6 * crate::switches::value_or("nudge", 0.0));
        self.air.tick(h);
        let to_anchor = anchor_to.rotation.inverse();
        let keep = (-self.fabric.damping * h).exp();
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
            if self.fabric.aero > 0.0 {
                // A particle's speed is against the world for the share of
                // the anchor's movement it feels (`Fabric::inertia`), so the
                // air moves only by the rest of that movement.
                let felt_move = (felt.point(start) - start) * inertia;
                let wind = to_anchor * self.air.at(anchor_to.point(start));
                let air = (delta.point(start) - start - felt_move) / h + wind;
                let lift = self.pattern.lifts[index];
                velocity = match self.normals[index].try_normalize() {
                    Some(face) => aerodynamic(
                        velocity,
                        air,
                        face,
                        (self.fabric.aero, self.fabric.along, lift),
                        h,
                    ),
                    None => velocity,
                };
            }
            self.previous[index] = start;
            self.positions[index] = start + velocity * h;
        }
        for _ in 0..self.passes {
            self.constrain(h);
        }
        self.limit();
        // The body pushes the cloth before the cloth keeps off itself, so
        // the body cannot push one layer through another and leave it there.
        self.collide(floor, false);
        // A garment without its own collision (`Values::self_collision`)
        // keeps off the body but not off the rest of the cloth.
        self.unpushed_at.clear();
        self.unpushed_at
            .extend((self.pattern.unpushed.iter()).map(|&k| self.positions[k as usize]));
        self.ticks = self.ticks.wrapping_add(1);
        let every = (self.settings.rate / self.passes as f32 / SELF_RATE).round() as u32;
        if self.ticks.is_multiple_of(every.max(1)) {
            self.separate();
        }
        self.respond_contacts(delta, felt);
        for (&k, &at) in self.pattern.unpushed.iter().zip(&self.unpushed_at) {
            self.positions[k as usize] = at;
        }
        self.h_was = h;
    }

    /// One pass over the edges and the bends, then the edges' damping.
    fn constrain(&mut self, h: f32) {
        let scale = 1.0 / (h * h);
        let weights = &self.pattern.weights;
        for &edge in &self.pattern.edges {
            keep_distance(
                &mut self.positions,
                weights,
                edge,
                self.fabric.stretch * scale,
            );
        }
        for &hinge in &self.pattern.bends {
            keep_fold(
                (&mut self.positions, &self.previous),
                weights,
                hinge,
                (
                    self.fabric.bend * scale,
                    if hinge.damping > 0.0 {
                        hinge.damping * h
                    } else {
                        0.0
                    },
                ),
            );
        }
        let untangle = self.fabric.untangle * scale;
        let contacts = &self.pattern.collision.contacts;
        for (index, &w) in weights.iter().enumerate() {
            if w == 0.0 {
                continue;
            }
            let at = self.positions[index];
            let across = (contacts[index].iter())
                .zip(&self.pattern.sides[index])
                .any(|(contact, side)| {
                    self.capsules_now
                        .get(contact.capsule)
                        .is_some_and(|capsule| {
                            turned(*side, self.turns.get(contact.capsule))
                                .is_some_and(|side| on_far_half(at, side, capsule))
                        })
                });
            if across {
                let goal = clear_of(
                    self.targets_now[index],
                    at,
                    (&contacts[index], &self.pattern.sides[index]),
                    (&self.capsules_now, &self.turns),
                );
                self.positions[index] -= (at - goal) * (w / (w + untangle));
            }
        }
        let damped = 1.0 - (-self.fabric.edge_damping * h).exp();
        if damped > 0.0 {
            for edge in &self.pattern.edges {
                let (a, b) = (edge.a as usize, edge.b as usize);
                let (wa, wb) = (weights[a], weights[b]);
                let Some(way) = (self.positions[b] - self.positions[a]).try_normalize() else {
                    continue;
                };
                if wa + wb == 0.0 {
                    continue;
                }
                let moved_a = self.positions[a] - self.previous[a];
                let moved_b = self.positions[b] - self.previous[b];
                let apart = (moved_b - moved_a).dot(way) * damped / (wa + wb);
                self.positions[a] += way * (apart * wa);
                self.positions[b] -= way * (apart * wb);
            }
        }
    }

    /// The most a particle moves in one substep, then the hard limits:
    /// each edge's most stretch and the tethers. A particle of a legs skirt
    /// also keeps within `path * hang / (1 - hang)` of its skinned place,
    /// with its path from the pinned band and its share `hang` that hangs
    /// from the anchor (`Pattern::hangs`). One that hangs wholly is free,
    /// and one that does not hang stays on its leg.
    fn limit(&mut self) {
        let weights = &self.pattern.weights;
        for (index, &w) in weights.iter().enumerate() {
            if w == 0.0 {
                continue;
            }
            let start = self.previous[index];
            let moved = self.positions[index] - start;
            let most = self.settings.max_step * self.passes as f32;
            self.positions[index] = start + moved.clamp_length_max(most);
        }
        let most = 1.0 + self.fabric.most_stretch;
        for &edge in &self.pattern.edges {
            let longest = Pair {
                rest: edge.rest * most,
                ..edge
            };
            if self.positions[edge.a as usize].distance(self.positions[edge.b as usize])
                > longest.rest
            {
                keep_distance(&mut self.positions, weights, longest, 0.0);
            }
        }
        for &tether in &self.pattern.tethers {
            if self.positions[tether.a as usize].distance(self.positions[tether.b as usize])
                > tether.rest
            {
                keep_distance(&mut self.positions, weights, tether, 0.0);
            }
        }
        // A legs skirt's skinned places can lie inside a thigh, where the
        // collision does not let the particle go. The reach is measured from
        // the skinned place moved out of the particle's capsules, so the two
        // do not fight.
        for (index, &w) in weights.iter().enumerate() {
            if w == 0.0 {
                continue;
            }
            let hang = self.pattern.hangs[index];
            let target = match hang < 1.0 {
                true => clear_of(
                    self.targets_now[index],
                    self.positions[index],
                    (
                        &self.pattern.collision.contacts[index],
                        &self.pattern.sides[index],
                    ),
                    (&self.capsules_now, &self.turns),
                ),
                false => self.targets_now[index],
            };
            let off = self.positions[index] - target;
            if hang < 1.0 {
                let reach = self.pattern.paths[index] * hang / (1.0 - hang);
                self.positions[index] = target + off.clamp_length_max(reach);
            }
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
            ..
        } = self;
        let (triangles, weights) = (&pattern.triangles, &pattern.weights);
        grid.fill(triangles, positions, fabric.fold);
        for index in 0..weights.len() {
            let w = weights[index];
            if w == 0.0 {
                continue;
            }
            for t in grid.near(positions[index]) {
                let corners = triangles[t];
                if corners.contains(&(index as u32))
                    || (tangled[index] && corners.iter().any(|&k| tangled[k as usize]))
                {
                    continue;
                }
                let [a, b, c] = corners.map(|k| k as usize);
                let (pa, pb, pc) = (positions[a], positions[b], positions[c]);
                let Some(normal) = (pb - pa).cross(pc - pa).try_normalize() else {
                    continue;
                };
                let p = positions[index];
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
            edge_reach,
            edge_pair_starts,
            edge_pairs,
            tangled,
            targets_now,
            ..
        } = self;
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
        let half = (pattern.edges.iter())
            .map(|edge| positions[edge.a as usize].distance(positions[edge.b as usize]))
            .fold(0.0, f32::max)
            / 2.0;
        // Two edges meet when the middle of the first lies in the box of
        // the second as it was at the start, grown by `reach`. The pairs
        // only have to hold the edges that can come within the fold. They
        // are found again when a particle has moved farther than
        // `EDGE_SLACK` since they were last found, which a robe at rest
        // never does.
        let reach = Vec3::splat(half + fabric.fold);
        edge_reach.clear();
        edge_reach.extend(segments.iter().map(|&[p, q, _]| {
            let (p, q) = (positions[p as usize], positions[q as usize]);
            (Vec3A::from(p.min(q) - reach), Vec3A::from(p.max(q) + reach))
        }));
        if pairing.moved(positions, None) {
            pairing.find((segments, kept), positions, fabric.fold);
        }
        for (i, edge) in pattern.edges.iter().enumerate() {
            let (a, b) = (edge.a as usize, edge.b as usize);
            let middle = Vec3A::from((positions[a] + positions[b]) / 2.0);
            let mut after = i;
            'gather: loop {
                let (first, last) = (pairing.starts[i] as usize, pairing.starts[i + 1] as usize);
                for index in first..last {
                    let j = pairing.pairs[index] as usize;
                    if j <= after {
                        continue;
                    }
                    let (low, high) = edge_reach[j];
                    if !(middle.cmpge(low) & middle.cmple(high)).all() {
                        continue;
                    }
                    let [c, d, _] = segments[j].map(|k| k as usize);
                    if a == c || a == d || b == c || b == d {
                        continue;
                    }
                    let (pa, pb, pc, pd) = (positions[a], positions[b], positions[c], positions[d]);
                    let gap =
                        ((pa.min(pb) - pc.max(pd)).max(pc.min(pd) - pa.max(pb))).max(Vec3::ZERO);
                    if gap.length_squared() > fabric.fold * fabric.fold * 1.001 {
                        continue;
                    }
                    if (tangled[a] || tangled[b]) && (tangled[c] || tangled[d]) {
                        continue;
                    }
                    let ends = [a, b, c, d];
                    let w = ends.map(|k| weights[k]);
                    if w.iter().all(|&w| w == 0.0) {
                        continue;
                    }
                    let (s, on_ab, on_cd) =
                        closest_between((positions[a], positions[b]), (positions[c], positions[d]));
                    let apart = on_ab - on_cd;
                    if apart.length_squared() > fabric.fold * fabric.fold {
                        continue;
                    }
                    let cd = positions[d] - positions[c];
                    let t = match cd.length_squared() {
                        0.0 => 0.0,
                        long => ((on_cd - positions[c]).dot(cd) / long).clamp(0.0, 1.0),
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
                    if pairing.moved(positions, Some(&ends)) {
                        pairing.find((segments, kept), positions, fabric.fold);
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
        let pattern = Arc::clone(&self.pattern);
        let collision = &pattern.collision;
        let mut now = std::mem::take(&mut self.contacts_now);
        let particles = match held_only {
            true => &pattern.held,
            false => &pattern.pushed,
        };
        for &index in particles {
            let index = index as usize;
            let target = self.targets_now[index];
            let mut at = self.positions[index];
            if let Some((up, height)) = floor {
                let margin = self.fabric.thickness.max(FLOOR_MARGIN);
                let drop = self.pattern.floor_drops[index];
                let height = height.min(target.dot(up) - margin).max(height - drop);
                let above = at.dot(up) - height;
                if above < margin {
                    at += up * (margin - above);
                    self.touched[index] = Some(Touched::floor(up));
                }
            }
            if let Some(contact) = collision.backstops[index]
                && !self.pattern.one_sided[index]
                && let Some(capsule) = self.capsules_now.get(contact.capsule)
            {
                let was = at;
                at = backstop(at, target, capsule, contact.now(capsule, target));
                if at != was {
                    self.touched[index] = Touched::capsule(contact.capsule, capsule, at);
                }
            }
            let outward = self.normals[index].normalize_or_zero();
            // A contact's radius is worked out only once the particle comes
            // within the most that it can be (`reach`). Until then the
            // capsule cannot push the particle, and most of a particle's
            // capsules are that far from it in any one substep.
            let thick = self.fabric.thickness;
            let entry = at;
            now.clear();
            now.extend(collision.contacts[index].iter().map(|contact| Contact {
                radius: f32::NAN,
                ..*contact
            }));
            let rest = &collision.contacts[index];
            let capsules = &self.capsules_now;
            let shape_most = &self.shape_most;
            let kept = |now: &mut [Contact], k: usize, at: Vec3| -> Option<f32> {
                let contact = &rest[k];
                let posed = capsules.get(contact.capsule)?;
                if !now[k].radius.is_nan() {
                    return Some(now[k].radius);
                }
                let reach =
                    (contact.radius.max(contact.bare)).max(shape_most[contact.capsule] + thick);
                let [a, b] = posed.ends;
                if at.distance_squared(closest_on_segment(at, a, b)) >= reach * reach {
                    return None;
                }
                let radius =
                    (pattern.body).keep(contact, (contact.capsule, posed), (entry, target), thick);
                now[k].radius = radius;
                Some(radius)
            };
            // Whether the last pass tried every contact where the particle
            // ends, so that each one's radius is already known or not needed.
            let mut settled = false;
            for _ in 0..CONTACT_PASSES {
                let start = at;
                let sides = &self.pattern.sides[index];
                for (k, side) in (0..rest.len()).zip(sides) {
                    let contact = rest[k];
                    let Some(capsule) = self.capsules_now.get(contact.capsule) else {
                        continue;
                    };
                    if self.pattern.one_sided[index] && !on_own_side(at, target, capsule.ends) {
                        continue;
                    }
                    let Some(radius) = kept(&mut now, k, at) else {
                        continue;
                    };
                    let was = at;
                    let along = (self.pattern.body.lower_leg(contact.capsule))
                        .then(|| out_along(at, capsule, radius, outward))
                        .flatten()
                        .unwrap_or(at);
                    at = pushed_out(along, target, capsule, radius);
                    if at != was
                        && let Some(side) = turned(*side, self.turns.get(contact.capsule))
                        && on_far_half(at, side, capsule)
                    {
                        at = out_toward(at, side, capsule, radius);
                    }
                    if at != was {
                        self.touched[index] = Touched::capsule(contact.capsule, capsule, at);
                    }
                }
                if at == start {
                    settled = !self.pattern.one_sided[index];
                    break;
                }
            }
            if !settled {
                for k in 0..rest.len() {
                    kept(&mut now, k, at);
                }
            }
            if let Some(way) = between(at, target, &now, &self.capsules_now) {
                for k in 0..rest.len() {
                    let capsule = rest[k].capsule;
                    if let Some(posed) = self.capsules_now.get(capsule)
                        && let Some(radius) = kept(&mut now, k, at)
                        && let Some(out) = out_along(at, posed, radius, way)
                    {
                        at = out;
                        self.touched[index] = Some(Touched {
                            capsule: Some(capsule),
                            normal: way,
                            along: axis_share(at, posed),
                        });
                    }
                }
            }
            self.positions[index] = at;
        }
        self.contacts_now = now;
        self.collided.clone_from(&self.positions);
    }

    /// Each edge between two cape particles kept off the arms and the
    /// hands, as far as its ends keep from them, so that an
    /// arm cannot pass between the particles. Kept off by its particles
    /// alone, a cape let a forearm through the middle of its triangles, and
    /// then hung on it. An edge keeps off an arm only on the side where its
    /// skinned place lies, as its particles do.
    fn keep_edges_off_arms(&mut self) {
        let pattern = Arc::clone(&self.pattern);
        let parts = &pattern.body.parts;
        let contacts = &pattern.collision.contacts;
        for &edge in &pattern.arm_edges {
            let edge = pattern.edges[edge as usize];
            let (a, b) = (edge.a as usize, edge.b as usize);
            let (wa, wb) = (pattern.weights[a], pattern.weights[b]);
            for contact in &contacts[a] {
                let part = &parts[contact.capsule];
                if part.trunk || part.head || part.leg {
                    continue;
                }
                let Some(other) = contacts[b]
                    .iter()
                    .position(|c| c.capsule == contact.capsule)
                else {
                    continue;
                };
                let radius = contact.radius.min(contacts[b][other].radius);
                let Some(arm) = self.capsules_now.get(contact.capsule) else {
                    continue;
                };
                let [p, q] = arm.ends;
                let (pa, pb) = (self.positions[a], self.positions[b]);
                let grow = Vec3::splat(radius);
                if p.min(q).cmpgt(pa.max(pb) + grow).any()
                    || p.max(q).cmplt(pa.min(pb) - grow).any()
                {
                    continue;
                }
                let (share, on_edge, on_line) = closest_between((pa, pb), (p, q));
                let away = on_edge - on_line;
                let distance = away.length();
                if distance >= radius || distance < 1e-6 {
                    continue;
                }
                let (_, goal_edge, goal_line) =
                    closest_between((self.targets_now[a], self.targets_now[b]), (p, q));
                if (goal_edge - goal_line).dot(away) < 0.0 {
                    continue;
                }
                let way = away / distance;
                let depth = (radius - distance).min(self.settings.max_step);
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
                    self.positions[k] += way * (depth * (w / sum).min(1.0));
                    self.touched[k] = Some(Touched {
                        capsule: Some(contact.capsule),
                        normal: way,
                        along,
                    });
                }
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
            touched,
            targets_now,
            fabric,
            line_most,
            shape_most,
            ..
        } = self;
        let weights = &pattern.weights;
        let faces = pattern.faces.iter().zip(&pattern.faces_one_sided);
        // Nine in ten of a triangle's lines are far from it. They are told
        // apart first by the box around the line and the box around the
        // triangle, grown by the most the line can keep the triangle off.
        let line_boxes: Vec<Option<(Vec3A, Vec3A)>> = (pattern.lines.iter())
            .map(|line| {
                let [p, q] = line.at(capsules_now)?;
                Some((Vec3A::from(p.min(q)), Vec3A::from(p.max(q))))
            })
            .collect();
        let boxed = |positions: &[Vec3], k: [usize; 3]| {
            let at = k.map(|k| positions[k]);
            (
                Vec3A::from(at[0].min(at[1]).min(at[2])),
                Vec3A::from(at[0].max(at[1]).max(at[2])),
            )
        };
        // Each line's box grown by the most that any triangle keeps from
        // it. A triangle's lines are first told apart against these boxes
        // without a branch, sixty-four lines at a time, because the
        // processor cannot guess which one in ten is near.
        let thick = fabric.thickness;
        let line_grown: Vec<(Vec3A, Vec3A)> = (line_boxes.iter().zip(line_most.iter()))
            .map(|(line, &most)| match line {
                Some((low, high)) => {
                    let grow = Vec3A::splat(most + FIT_MOST + thick);
                    (*low - grow, *high + grow)
                }
                None => (Vec3A::MAX, Vec3A::MIN),
            })
            .collect();
        let near = |around: (Vec3A, Vec3A), contacts: &[Contact], from: usize| -> u64 {
            let mut near = 0;
            for (c, contact) in contacts.iter().enumerate().skip(from) {
                let (low, high) = line_grown[contact.capsule];
                let apart = low.cmpgt(around.1).bitmask() | high.cmplt(around.0).bitmask();
                near |= u64::from(apart == 0) << c;
            }
            near
        };
        for (corners, (contacts, &loose)) in pattern.triangles.iter().zip(faces) {
            let k = corners.map(|k| k as usize);
            let mut around = boxed(positions, k);
            for contacts in contacts.chunks(64) {
                let mut left = near(around, contacts, 0);
                while left != 0 {
                    let c = left.trailing_zeros() as usize;
                    left &= left - 1;
                    let contact = &contacts[c];
                    let Some((line_low, line_high)) = line_boxes[contact.capsule] else {
                        continue;
                    };
                    let most = Vec3A::splat(
                        contact.radius.max(contact.bare) + FIT_MOST + fabric.thickness,
                    );
                    if line_low.cmpgt(around.1 + most).any()
                        || line_high.cmplt(around.0 - most).any()
                    {
                        continue;
                    }
                    let line = &pattern.lines[contact.capsule];
                    let Some([p, q]) = line.at(capsules_now) else {
                        continue;
                    };
                    let goal = k.map(|k| targets_now[k]);
                    let goal = (goal[0] + goal[1] + goal[2]) / 3.0;
                    let shaped = (line.ends == [(line.capsule, 0), (line.capsule, 1)])
                        .then(|| capsules_now.get(line.capsule))
                        .flatten()
                        .filter(|_| pattern.body.parts[line.capsule].shape.is_some());
                    let line_now = Capsule {
                        ends: [p, q],
                        radius: 0.0,
                        turn: Quat::IDENTITY,
                    };
                    let bound = match shaped {
                        Some(_) => contact.radius.max(contact.bare) + FIT_MOST + fabric.thickness,
                        None => contact.now(&line_now, goal),
                    };
                    let at = k.map(|k| positions[k]);
                    if loose {
                        let middle = (at[0] + at[1] + at[2]) / 3.0;
                        let goal = k.map(|k| targets_now[k]);
                        if !on_own_side(middle, (goal[0] + goal[1] + goal[2]) / 3.0, [p, q]) {
                            continue;
                        }
                    }
                    let grow = Vec3::splat(bound);
                    let low = at[0].min(at[1]).min(at[2]) - grow;
                    let high = at[0].max(at[1]).max(at[2]) + grow;
                    if p.min(q).cmpgt(high).any() || p.max(q).cmplt(low).any() {
                        continue;
                    }
                    // A triangle wholly farther from the line than it keeps
                    // is pushed only when an end of the line faces its
                    // inside from the wrong side. Most triangles near a
                    // line are neither that near nor faced by an end, and
                    // the nearest points need not be found for them.
                    let middle = (at[0] + at[1] + at[2]) / 3.0;
                    let wide = (at[0].distance_squared(middle))
                        .max(at[1].distance_squared(middle))
                        .max(at[2].distance_squared(middle));
                    let most = match shaped {
                        Some(_) => (contact.radius.max(contact.bare))
                            .max(shape_most[line.capsule] + fabric.thickness),
                        None => bound,
                    };
                    let clear = most + wide.sqrt() + CLEAR;
                    if middle.distance_squared(closest_on_segment(middle, p, q)) > clear * clear {
                        let flat = (at[1] - at[0]).cross(at[2] - at[0]);
                        let area = flat.length_squared();
                        let beside = |end: Vec3| {
                            let off = end - middle;
                            off.length_squared() * area - off.dot(flat) * off.dot(flat)
                                > wide * area * BESIDE
                        };
                        if beside(p) && beside(q) {
                            continue;
                        }
                    }
                    let (shares, on_line, crossed) = nearest_to_segment([p, q], at);
                    let on = at[0] * shares[0] + at[1] * shares[1] + at[2] * shares[2];
                    let away = on - on_line;
                    // A triangle that is nearest to the line at an edge or a
                    // corner, and farther than the line keeps it, is not pushed
                    // whichever side it started on. The side is not worked out
                    // for it, nor the radius when it is farther than the most
                    // the line can keep it.
                    let facing = shares.iter().all(|&share| share > FACING);
                    let apart = !crossed && !facing;
                    if apart && away.length_squared() >= most * most {
                        continue;
                    }
                    let Some(was) = line.at(capsules_was) else {
                        continue;
                    };
                    let start = k.map(|k| previous[k]);
                    if crosses(was[0], was[1], start[0], start[1], start[2]) {
                        continue;
                    }
                    let Some(normal) = (at[1] - at[0]).cross(at[2] - at[0]).try_normalize() else {
                        continue;
                    };
                    let radius = match shaped {
                        Some(posed) => {
                            let thick = fabric.thickness;
                            pattern
                                .body
                                .keep(contact, (line.capsule, posed), (on, goal), thick)
                        }
                        None => bound,
                    };
                    if apart && radius - away.length() <= 0.0 {
                        continue;
                    }
                    let (start_shares, start_line, _) = nearest_to_segment(was, start);
                    let start_on = start[0] * start_shares[0]
                        + start[1] * start_shares[1]
                        + start[2] * start_shares[2];
                    let start_normal = (start[1] - start[0]).cross(start[2] - start[0]);
                    let side = (start_on - start_line).dot(start_normal) * normal.dot(start_normal);
                    let way = if side < 0.0 { -normal } else { normal };
                    let (way, depth) = if crossed {
                        (way, (p - on).dot(way).max((q - on).dot(way)) + radius)
                    } else if facing {
                        (way, radius - away.dot(way))
                    } else {
                        let distance = away.length();
                        if away.dot(way) <= 0.0 || distance < 1e-6 {
                            continue;
                        }
                        (away / distance, radius - distance)
                    };
                    let depth = depth.min(settings.max_step);
                    let sum: f32 = (0..3).map(|i| weights[k[i]] * shares[i] * shares[i]).sum();
                    if depth <= 0.0 || sum < 1e-9 {
                        continue;
                    }
                    let along = capsules_now
                        .get(line.capsule)
                        .map_or(0.0, |posed| axis_share(on_line, posed));
                    for i in 0..3 {
                        let w = weights[k[i]] * shares[i];
                        if w == 0.0 {
                            continue;
                        }
                        positions[k[i]] += way * (depth * (w / sum).min(1.0));
                        around = boxed(positions, k);
                        touched[k[i]] = Some(Touched {
                            capsule: Some(line.capsule),
                            normal: way,
                            along,
                        });
                    }
                    left = near(around, contacts, c + 1);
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
        self.drawn.clear();
        let anchor = self.anchor_world;
        for (index, drawn) in pattern.drawn.iter().enumerate() {
            let normal = skinned(&self.bone_matrices, &drawn.skin, |m| {
                m.transform_vector3(drawn.normal)
            });
            let (at, was, now) = match drawn.drawing {
                Drawing::Particle(p) => {
                    let p = p as usize;
                    (self.positions[p], self.surface[p], self.normals[p])
                }
                Drawing::Follower(follower) => {
                    let corners = pattern.triangles[follower.triangle as usize];
                    let place = |at: &[Vec3], normals: &[Vec3]| {
                        let [a, b, c] = corners.map(|k| at[k as usize]);
                        let on = a * follower.shares[0]
                            + b * follower.shares[1]
                            + c * follower.shares[2];
                        let frame = follower_frame(corners, follower.shares, at, normals);
                        (on + frame * follower.offset, frame * Vec3::Z)
                    };
                    let (at, now) = place(&self.positions, &self.normals);
                    let (_, was) = place(&self.targets, &self.surface);
                    (at, was, now)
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
                    (at, Vec3::Z, Vec3::Z)
                }
            };
            let turn = match (was.try_normalize(), now.try_normalize()) {
                (Some(was), Some(now)) => Quat::from_rotation_arc(was, now),
                _ => Quat::IDENTITY,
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
    fn find_tangles(&mut self) {
        let Cloth {
            pattern,
            positions,
            grid,
            tangle_marks,
            tangled,
            ..
        } = self;
        tangled.fill(false);
        let half = (pattern.edges.iter())
            .map(|edge| positions[edge.a as usize].distance(positions[edge.b as usize]))
            .fold(0.0, f32::max)
            / 2.0;
        // An edge that crosses a triangle overlaps its box, so the grid
        // holds the triangles' own boxes. A crossing also has the edge's
        // middle within `half` of the triangle's box, which is kept as the
        // rule it always was.
        grid.fill(&pattern.triangles, positions, TANGLE_MARGIN);
        tangle_marks.clear();
        tangle_marks.resize(pattern.triangles.len().div_ceil(64), 0);
        let margin = Vec3::splat(TANGLE_MARGIN);
        for edge in &pattern.edges {
            let (p, q) = (positions[edge.a as usize], positions[edge.b as usize]);
            let middle = (p + q) / 2.0;
            grid.mark_overlapping((p.min(q) - margin, p.max(q) + margin), tangle_marks);
            while let Some(t) = take_mark(tangle_marks, 0) {
                let corners = pattern.triangles[t];
                if corners.contains(&edge.a) || corners.contains(&edge.b) {
                    continue;
                }
                let [a, b, c] = corners.map(|k| positions[k as usize]);
                let low = a.min(b).min(c) - Vec3::splat(half);
                let high = a.max(b).max(c) + Vec3::splat(half);
                if !(middle.cmpge(low).all() && middle.cmple(high).all()) {
                    continue;
                }
                if crosses(p, q, a, b, c) {
                    for k in corners.into_iter().chain([edge.a, edge.b]) {
                        tangled[k as usize] = true;
                    }
                }
            }
        }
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
    // A contact whose radius was never worked out (`Cloth::collide`) is one
    // that the point is outside of.
    let mut inside = contacts.iter().filter_map(|contact| {
        if contact.radius.is_nan() {
            return None;
        }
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

/// How much farther than it keeps a triangle must lie from a line to be
/// left alone without its nearest points being found (metres), against
/// rounding.
const CLEAR: f32 = 1e-3;

/// An end of a line lies beside a triangle, and does not face its inside,
/// when it is farther from the triangle's middle across the triangle's face
/// than the farthest corner is, by this share of the distance squared.
const BESIDE: f32 = 1.01;

/// A triangle's corner shares are each above this where a line faces the
/// triangle's inside, rather than an edge or a corner.
const FACING: f32 = 1e-4;

/// The shares of the corners `at` in the point of the triangle nearest to
/// the segment `p`..`q`, the segment's point nearest to it, and whether the
/// segment passes through the triangle (`crosses`).
fn nearest_to_segment([p, q]: [Vec3; 2], at: [Vec3; 3]) -> ([f32; 3], Vec3, bool) {
    let [a, b, c] = at;
    let normal = (b - a).cross(c - a);
    let (dp, dq) = ((p - a).dot(normal), (q - a).dot(normal));
    if dp * dq <= 0.0 && dp != dq {
        let x = p + (q - p) * (dp / (dp - dq));
        if let Some(shares) = inside(x, a, b, c) {
            return (shares, x, true);
        }
    }
    let mut best = (f32::MAX, [1.0, 0.0, 0.0], p);
    for end in [p, q] {
        let shares = closest_on_triangle(end, a, b, c);
        let on = a * shares[0] + b * shares[1] + c * shares[2];
        let distance = end.distance_squared(on);
        if distance < best.0 {
            best = (distance, shares, end);
        }
    }
    for (i, j) in [(0, 1), (1, 2), (2, 0)] {
        let (share, on_edge, on_line) = closest_between((at[i], at[j]), (p, q));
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

/// The XPBD distance constraint between two particles, with the compliance
/// over the substep's time squared.
fn keep_distance(positions: &mut [Vec3], weights: &[f32], pair: Pair, alpha: f32) {
    let (a, b) = (pair.a as usize, pair.b as usize);
    let (wa, wb) = (weights[a], weights[b]);
    let between = positions[b] - positions[a];
    let length = between.length();
    if wa + wb == 0.0 || length < 1e-9 {
        return;
    }
    let way = between / length;
    let lambda = -(length - pair.rest) / (wa + wb + alpha);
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

/// The XPBD constraint that keeps a hinge's fold at its rest angle, with
/// `alpha` the compliance over the substep's time squared. A fold past a
/// half turn is measured the short way round.
fn keep_fold(
    (positions, previous): (&mut [Vec3], &[Vec3]),
    weights: &[f32],
    hinge: Hinge,
    (alpha, damping): (f32, f32),
) {
    let corners = hinge.corners.map(|k| k as usize);
    let w = corners.map(|k| weights[k]);
    if w.iter().sum::<f32>() == 0.0 {
        return;
    }
    let [a, b, c, d] = corners.map(|k| positions[k]);
    let edge = b - a;
    let length = edge.length();
    let (one, other) = (edge.cross(c - a), (d - a).cross(edge));
    let (one_squared, other_squared) = (one.length_squared(), other.length_squared());
    let thin = (THIN * length * length).powi(2);
    if length < 1e-9 || one_squared < thin || other_squared < thin {
        return;
    }
    let along = edge / length;
    let angle = one.cross(other).dot(along).atan2(one.dot(other));
    let mut error = angle - hinge.rest;
    if error > std::f32::consts::PI {
        error -= std::f32::consts::TAU;
    } else if error < -std::f32::consts::PI {
        error += std::f32::consts::TAU;
    }
    let (one, other) = (one / one_squared, other / other_squared);
    let gradients = [
        -(one * (c - b).dot(along) + other * (d - b).dot(along)),
        one * (c - a).dot(along) + other * (d - a).dot(along),
        -one * length,
        -other * length,
    ];
    let sum: f32 = (0..4).map(|k| w[k] * gradients[k].length_squared()).sum();
    let alpha = alpha / hinge.shape;
    let gamma = alpha * damping;
    let moved: f32 = (0..4)
        .map(|k| gradients[k].dot(positions[corners[k]] - previous[corners[k]]))
        .sum();
    let lambda = -(error + gamma * moved) / ((1.0 + gamma) * sum + alpha);
    for k in 0..4 {
        positions[corners[k]] += gradients[k] * (lambda * w[k]);
    }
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

/// The triangles of the sheet sorted into the cells of a grid, by the box
/// around each triangle. The grid is a hash of the cells, so it needs no
/// bounds.
#[derive(Debug, Clone, Default)]
struct Grid {
    size: f32,
    starts: Vec<u32>,
    next: Vec<u32>,
    entries: Vec<u32>,
    cells: Vec<(u32, u32)>,
    /// The last triangle put in each bucket while the grid is filled.
    last: Vec<u32>,
    /// Each triangle's box, grown by the margin.
    boxes: Vec<(Vec3A, Vec3A)>,
    /// The number of buckets, a power of two: about four for each triangle,
    /// and `BUCKETS` at most. Every bucket is cleared at each fill, so a
    /// small sheet takes few.
    buckets: usize,
}

/// How far a particle moves in `Cloth::separate_edges` before its grid is
/// filled again.
const EDGE_SLACK: f32 = 0.025;

/// The pairs of edges that `Cloth::separate_edges` tests, kept between
/// substeps.
struct Pairing<'a> {
    sweep: &'a mut Sweep,
    /// Where each particle was when the pairs were found.
    at: &'a mut Vec<Vec3>,
    starts: &'a mut Vec<u32>,
    pairs: &'a mut Vec<u32>,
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
    /// `Pattern::edges_apart`) and the two share no end. The boxes are swept in the order of their
    /// low ends along the axis where the fewest of them overlap, and each
    /// box is tested against those still open there.
    fn find(&mut self, (segments, apart): (&[[u32; 3]], &[bool]), positions: &[Vec3], fold: f32) {
        self.at.clear();
        self.at.extend_from_slice(positions);
        let grown = Vec3::splat(fold / 2.0 + EDGE_SLACK);
        let Sweep {
            boxes,
            order,
            open,
            found,
            axis,
            by_high,
            counts,
        } = self.sweep;
        boxes.clear();
        boxes.extend(segments.iter().map(|&[p, q, _]| {
            let (p, q) = (self.at[p as usize], self.at[q as usize]);
            (p.min(q) - grown, p.max(q) + grown)
        }));
        let (mut least, mut most, mut widths) = (Vec3::MAX, Vec3::MIN, Vec3::ZERO);
        for &(low, high) in boxes.iter() {
            least = least.min(low);
            most = most.max(high);
            widths += high - low;
        }
        let crowded = widths / (most - least).max(Vec3::splat(1e-6));
        let along = (0..3).fold(
            0,
            |best, k| if crowded[k] < crowded[best] { k } else { best },
        );
        if order.len() != segments.len() || *axis != along {
            *axis = along;
            order.clear();
            order.extend(0..segments.len() as u32);
            order.sort_unstable_by(|&a, &b| {
                boxes[a as usize].0[along].total_cmp(&boxes[b as usize].0[along])
            });
        }
        // The order of the last sweep is nearly right, so an insertion sort
        // takes about one pass.
        for k in 1..order.len() {
            let mut at = k;
            while at > 0
                && boxes[order[at - 1] as usize].0[along] > boxes[order[at] as usize].0[along]
            {
                order.swap(at - 1, at);
                at -= 1;
            }
        }
        open.clear();
        found.clear();
        // One open box in four meets the new one, which the processor
        // cannot guess. The test therefore has no branch: every pair is
        // written, and only a pair that meets is kept.
        let mut count = 0;
        for &k in order.iter() {
            let (low, high) = boxes[k as usize];
            let (low, high) = (Vec3A::from(low), Vec3A::from(high));
            let keeps = apart[k as usize];
            let [p, q, _] = segments[k as usize];
            let mut at = 0;
            found.resize(count + open.len(), (0, 0));
            while at < open.len() {
                let (other, other_keeps, l, h, [c, d]) = open[at];
                if h[along] < low[along] {
                    open.swap_remove(at);
                    continue;
                }
                let joined = (p == c) | (p == d) | (q == c) | (q == d);
                let meets =
                    (keeps | other_keeps) & !joined & low.cmple(h).all() & l.cmple(high).all();
                found[count] = (k.min(other), k.max(other));
                count += usize::from(meets);
                at += 1;
            }
            open.push((k, keeps, low, high, [p, q]));
        }
        found.truncate(count);
        // The pairs sorted by their lower edge, then by their higher one,
        // in two counting passes: by the higher edge, then by the lower one
        // with each edge's pairs kept in order.
        let slots = segments.len() + 1;
        counts.clear();
        counts.resize(slots, 0);
        for &(_, high) in found.iter() {
            counts[high as usize + 1] += 1;
        }
        for k in 1..slots {
            counts[k] += counts[k - 1];
        }
        by_high.clear();
        by_high.resize(found.len(), (0, 0));
        for &pair in found.iter() {
            let slot = &mut counts[pair.1 as usize];
            by_high[*slot as usize] = pair;
            *slot += 1;
        }
        self.starts.clear();
        self.starts.resize(slots, 0);
        for &(low, _) in by_high.iter() {
            self.starts[low as usize + 1] += 1;
        }
        for k in 1..slots {
            self.starts[k] += self.starts[k - 1];
        }
        counts.clear();
        counts.extend_from_slice(self.starts);
        self.pairs.clear();
        self.pairs.resize(by_high.len(), 0);
        for &(low, high) in by_high.iter() {
            let slot = &mut counts[low as usize];
            self.pairs[*slot as usize] = high;
            *slot += 1;
        }
    }
}

/// The scratch of `Pairing::find`.
#[derive(Debug, Clone, Default)]
struct Sweep {
    /// Each edge's grown box.
    boxes: Vec<(Vec3, Vec3)>,
    /// The edges in the order of their boxes' low ends along `axis`.
    order: Vec<u32>,
    /// The edges whose boxes are open at the sweep's place, each with
    /// whether it keeps apart from the others, its box and its ends.
    open: Vec<(u32, bool, Vec3A, Vec3A, [u32; 2])>,
    /// The pairs found, the lower edge first.
    found: Vec<(u32, u32)>,
    /// The axis the boxes were last swept along.
    axis: usize,
    /// The pairs sorted by their higher edge.
    by_high: Vec<(u32, u32)>,
    /// How many pairs lie before each edge's, while they are sorted.
    counts: Vec<u32>,
}

/// The first marked entry from `from` on, cleared.
fn take_mark(marks: &mut [u64], from: usize) -> Option<usize> {
    let mut word = from / 64;
    let mut bits = marks.get(word)? & (!0u64 << (from % 64));
    loop {
        if bits != 0 {
            let j = word * 64 + bits.trailing_zeros() as usize;
            marks[word] &= !(1 << (j % 64));
            return Some(j);
        }
        word += 1;
        bits = *marks.get(word)?;
    }
}

/// How much `Cloth::find_tangles` grows each box, against rounding.
const TANGLE_MARGIN: f32 = 1e-3;

/// The most buckets a grid takes.
const BUCKETS: usize = 1 << 12;

impl Grid {
    /// The triangles at `positions`, each in every cell its box touches,
    /// grown by `margin`. A cell is as wide as the mean edge, so that a
    /// bucket holds few triangles.
    fn fill(&mut self, triangles: &[[u32; 3]], positions: &[Vec3], margin: f32) {
        let mut sum = 0.0;
        self.boxes.clear();
        for corners in triangles {
            let [a, b, c] = corners.map(|k| positions[k as usize]);
            sum += a.distance(b) + b.distance(c) + c.distance(a);
            self.boxes.push((
                Vec3A::from(a.min(b).min(c) - Vec3::splat(margin)),
                Vec3A::from(a.max(b).max(c) + Vec3::splat(margin)),
            ));
        }
        let mean = sum / (3 * triangles.len()).max(1) as f32;
        self.size = (mean + 2.0 * margin).max(1e-3);
        // The triangles are taken in order, so each bucket's come out in
        // order with one counting pass and no sort. Two cells of a triangle
        // can share a bucket, and `last` keeps the second one out.
        self.cells.clear();
        self.last.clear();
        self.buckets = (4 * triangles.len()).next_power_of_two().clamp(64, BUCKETS);
        let buckets = self.buckets;
        self.last.resize(buckets, u32::MAX);
        self.starts.clear();
        self.starts.resize(buckets + 1, 0);
        for (index, &(low, high)) in self.boxes.iter().enumerate() {
            let (low, high) = (self.cell(low.into()), self.cell(high.into()));
            for x in low[0]..=high[0] {
                for y in low[1]..=high[1] {
                    for z in low[2]..=high[2] {
                        let bucket = hash([x, y, z], buckets);
                        if self.last[bucket as usize] != index as u32 {
                            self.last[bucket as usize] = index as u32;
                            self.cells.push((bucket, index as u32));
                            self.starts[bucket as usize + 1] += 1;
                        }
                    }
                }
            }
        }
        for bucket in 0..buckets {
            self.starts[bucket + 1] += self.starts[bucket];
        }
        self.entries.clear();
        self.entries.resize(self.cells.len(), 0);
        self.next.clear();
        self.next.extend_from_slice(&self.starts);
        for &(bucket, triangle) in &self.cells {
            let at = &mut self.next[bucket as usize];
            self.entries[*at as usize] = triangle;
            *at += 1;
        }
    }

    /// Marks in `marks` every entry whose grown box overlaps the box from
    /// `low` to `high`.
    fn mark_overlapping(&self, (low, high): (Vec3, Vec3), marks: &mut [u64]) {
        if self.starts.is_empty() {
            return;
        }
        let (from, to) = (self.cell(low), self.cell(high));
        let (low, high) = (Vec3A::from(low), Vec3A::from(high));
        for x in from[0]..=to[0] {
            for y in from[1]..=to[1] {
                for z in from[2]..=to[2] {
                    let bucket = hash([x, y, z], self.buckets) as usize;
                    let (first, last) = (
                        self.starts[bucket] as usize,
                        self.starts[bucket + 1] as usize,
                    );
                    // About one entry in three overlaps, so the mark is
                    // written without a branch.
                    for &k in &self.entries[first..last] {
                        let (l, h) = self.boxes[k as usize];
                        let overlaps = (high.cmpge(l) & low.cmple(h)).all();
                        marks[k as usize / 64] |= u64::from(overlaps) << (k % 64);
                    }
                }
            }
        }
    }

    fn cell(&self, p: Vec3) -> [i32; 3] {
        (p / self.size).floor().as_ivec3().to_array()
    }

    /// The triangles whose grown box holds `p`.
    fn near(&self, p: Vec3) -> impl Iterator<Item = usize> + '_ {
        let bucket = hash(self.cell(p), self.buckets) as usize;
        let p = Vec3A::from(p);
        let (low, high) = (
            self.starts[bucket] as usize,
            self.starts[bucket + 1] as usize,
        );
        self.entries[low..high]
            .iter()
            .map(|&t| t as usize)
            .filter(move |&t| {
                let (low, high) = self.boxes[t];
                (p.cmpge(low) & p.cmple(high)).all()
            })
    }
}

fn hash([x, y, z]: [i32; 3], buckets: usize) -> u32 {
    let h = (x as u32).wrapping_mul(73_856_093)
        ^ (y as u32).wrapping_mul(19_349_663)
        ^ (z as u32).wrapping_mul(83_492_791);
    h & (buckets as u32 - 1)
}
