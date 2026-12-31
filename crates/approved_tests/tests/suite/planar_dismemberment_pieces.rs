//! Every piece of a body that a lightsaber cuts stays skinned to bones that
//! move with that piece. The checks run on two bodies built here, with no
//! game data: a four-legged beast shaped like the Horned Kath Hound
//! (`c_khoundb`) and a humanoid whose head is a model of its own. The census
//! in `planar_dismemberment.rs` runs the same checks on every character
//! model of the installed games.
//!
//! Each cut runs the code the game runs at a cut: `World::slice`,
//! `node_drivers`, `skin_slots`, `rigid_cut`, `slice_mesh` and
//! `settle_whole_side`. The pieces are then posed as `severing::apply` and
//! `Ragdolls::draw` pose them. A `+` piece's bone that has no `+` sibling is
//! drawn by the skin's fallback sibling with its own inverse bind, as
//! `make_pos_skin` binds it. A node that no part or rider holds stays at the
//! body's root. Every other node moves with the island of the body that
//! poses it on its side.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Instant;

use asset_odyssey::model::ModelIr;
use glam::{Mat4, Quat, Vec3};
use ragdoll::slice::{
    Kin, MeshData, NodeDriver, RigidCut, Side, SliceArgs, SlicePlane, SlotNode, node_drivers,
    rigid_cut, settle_whole_side, skin_slots, slice_mesh,
};
use ragdoll::{Frame, Material, SliceResult, Template, World};

/// The collar width of a lightsaber cut (`severing::COLLAR_WIDTH_M`).
const COLLAR_WIDTH_M: f32 = 0.065;
/// How far a vertex may be from where the slicer meant it, and how much a
/// triangle's edge may change length when the islands move (metres).
const TOLERANCE_M: f32 = 1.0e-3;
/// A weight below this counts as no weight.
const WEIGHTED: f32 = 1.0e-4;
/// The most examples kept for each check.
const EXAMPLES: usize = 6;

/// A body ready to be cut: its skeleton, its pose at the cut, its ragdoll and
/// its meshes.
pub struct CutBody {
    pub name: String,
    pub parents: Vec<Option<usize>>,
    /// Each node at the cut, in model space. The body's root is at the
    /// world's origin.
    pub cut: Vec<Frame>,
    pub template: Arc<Template>,
    pub meshes: Vec<CutMesh>,
}

/// One mesh of a [`CutBody`].
pub struct CutMesh {
    pub name: String,
    /// The vertices in the skin's bind space, or in the hook node's space
    /// for a rigid mesh.
    pub data: MeshData,
    /// What moves each bone slot. It is empty for a rigid mesh.
    pub slots: Vec<SlotNode>,
    /// Each slot's inverse bind matrix.
    pub inv_binds: Vec<Mat4>,
    /// Each `Child` slot's place on the hook node at the cut. A `Body` slot
    /// has the identity here.
    pub child_places: Vec<Frame>,
    /// The body node that the mesh, or its child skeleton, hangs on.
    pub hook: Option<usize>,
}

impl CutMesh {
    fn rigid(&self) -> bool {
        self.slots.is_empty()
    }

    /// Slot `j`'s frame at the cut, in model space.
    fn slot_frame(&self, body: &CutBody, j: usize) -> Frame {
        match self.slots[j] {
            SlotNode::Body(node) => body.cut[node],
            SlotNode::Child => self
                .hook
                .map_or(Frame::IDENTITY, |hook| body.cut[hook])
                .then(self.child_places[j]),
        }
    }

    /// The body node that moves slot `j`.
    fn slot_node(&self, j: usize) -> Option<usize> {
        match self.slots.get(j) {
            Some(SlotNode::Body(node)) => Some(*node),
            Some(SlotNode::Child) | None => self.hook,
        }
    }
}

/// The failures that one check found.
#[derive(Default)]
pub struct Check {
    /// How many cuts had at least one failure of this check.
    pub cuts: usize,
    /// How many pieces failed this check.
    pub pieces: usize,
    pub examples: Vec<String>,
}

/// What the checks found on one body or on a set of models.
#[derive(Default)]
pub struct Tally {
    pub cuts: usize,
    pub pieces: usize,
    /// The time the game's cut work took, summed over the cuts (ms).
    pub total_ms: f64,
    pub max_ms: f64,
    /// 1. Every weighted bone of a vertex is posed on its piece's side.
    /// 2. Every triangle is skinned to bones of one island.
    /// 3. At the cut, every vertex is within 1 mm of where the slicer put it.
    /// 4. After every island moves on its own, no edge changes length by
    ///    more than 1 mm.
    /// 5. A mesh weighted only to nodes that no part or rider holds stays
    ///    whole on `-` and unchanged.
    pub checks: [Check; 5],
}

const CHECK_NAMES: [&str; 5] = [
    "bone not posed on its side",
    "triangle across islands",
    "moved at the cut",
    "stretched when islands move",
    "unowned mesh touched",
];

impl Tally {
    pub fn failures(&self) -> usize {
        self.checks.iter().map(|c| c.pieces).sum()
    }

    pub fn add(&mut self, other: &Tally) {
        self.cuts += other.cuts;
        self.pieces += other.pieces;
        self.total_ms += other.total_ms;
        self.max_ms = self.max_ms.max(other.max_ms);
        for (mine, theirs) in self.checks.iter_mut().zip(&other.checks) {
            mine.cuts += theirs.cuts;
            mine.pieces += theirs.pieces;
            for example in &theirs.examples {
                if mine.examples.len() < EXAMPLES {
                    mine.examples.push(example.clone());
                }
            }
        }
    }

    pub fn print(&self, name: &str) {
        let avg = self.total_ms / self.cuts.max(1) as f64;
        println!(
            "{name}: {} cuts, {} pieces, avg {avg:.3} ms/cut, max {:.3} ms/cut",
            self.cuts, self.pieces, self.max_ms
        );
        for (check, what) in self.checks.iter().zip(CHECK_NAMES) {
            println!("  {what}: {} pieces in {} cuts", check.pieces, check.cuts);
            for example in &check.examples {
                println!("    {example}");
            }
        }
    }
}

/// Who moves a node on one side after the cut.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Mover {
    /// Nothing: the node stays where the body's root is.
    Pinned,
    /// The island of `SliceResult::body_islands` on that side.
    Island(Side, u8),
}

/// What draws one bone slot of a piece, and where it is at the cut.
#[derive(Clone, Copy)]
struct Bound {
    mover: Mover,
    /// The matrix that skins the slot at the cut, before anything moves.
    matrix: Mat4,
}

/// One output of a cut, as the game draws it.
struct Piece {
    mesh: usize,
    what: &'static str,
    side: Side,
    /// The node whose `+` sibling draws a `+` slot that has no sibling of its own.
    fallback: Option<usize>,
    positions: Vec<[f32; 3]>,
    joints: Vec<[u16; 4]>,
    weights: Vec<[f32; 4]>,
    indices: Vec<u32>,
}

/// The state of one cut that the checks read.
struct CutState<'a> {
    body: &'a CutBody,
    drivers: Vec<NodeDriver>,
    movers: [Vec<Mover>; 2],
    owned: Vec<bool>,
}

fn side_index(side: Side) -> usize {
    match side {
        Side::Neg => 0,
        Side::Pos => 1,
    }
}

fn mat(frame: Frame) -> Mat4 {
    Mat4::from_rotation_translation(frame.rotation, frame.translation)
}

/// Each node's mover on `side`: the island of the body that poses it, else
/// its parent's mover. A root that no body poses stays pinned.
fn movers(body: &CutBody, result: &SliceResult, side: Side) -> Vec<Mover> {
    let n = body.parents.len();
    let mut own: Vec<Option<Mover>> = vec![None; n];
    let island = |b: usize| Mover::Island(side, result.body_islands.get(b).copied().unwrap_or(0));
    for (pi, part) in body.template.parts.iter().enumerate() {
        let (neg, pos) = result.part_bodies[pi];
        let b = match side {
            Side::Neg => neg,
            Side::Pos => pos,
        };
        if let Some(b) = b
            && part.node < n
        {
            own[part.node] = Some(island(b));
        }
    }
    for (ri, rider) in body.template.riders.iter().enumerate() {
        if let Some(&(b, s)) = result.rider_bodies.get(ri)
            && s == side
            && rider.node < n
        {
            own[rider.node] = Some(island(b));
        }
    }
    let mut out: Vec<Mover> = Vec::with_capacity(n);
    for (i, &mine) in own.iter().enumerate() {
        let mover = mine.unwrap_or_else(|| {
            body.parents[i]
                .and_then(|p| out.get(p).copied())
                .unwrap_or(Mover::Pinned)
        });
        out.push(mover);
    }
    out
}

/// Whether a part or a rider holds each node or one of its ancestors.
fn owned(body: &CutBody) -> Vec<bool> {
    let n = body.parents.len();
    let mut holds = vec![false; n];
    for part in &body.template.parts {
        if part.node < n {
            holds[part.node] = true;
        }
    }
    for rider in &body.template.riders {
        if rider.node < n {
            holds[rider.node] = true;
        }
    }
    let mut out: Vec<bool> = Vec::with_capacity(n);
    for (i, &held) in holds.iter().enumerate() {
        let mine = held || body.parents[i].is_some_and(|p| out[p]);
        out.push(mine);
    }
    out
}

/// Cuts `body` along `plane`, checks every piece, and adds what it found to
/// `tally`. A plane that leaves the ragdoll whole is skipped.
pub fn cut_and_check(body: &CutBody, plane: SlicePlane, tally: &mut Tally) {
    let mut world = World::new();
    let places: Vec<Frame> = body
        .template
        .parts
        .iter()
        .map(|part| body.cut[part.node])
        .collect();
    let id = world.spawn(body.template.clone(), &places, Vec3::ZERO, false);
    let (blade, _) = plane.basis();
    let Some(result) = world.slice(id, plane, blade, plane.normal * 4.0, 0.0) else {
        return;
    };

    // The game's work at the cut, timed: the drivers, the slot tables and
    // every mesh's cut.
    let started = Instant::now();
    let drivers = node_drivers(&body.template, &body.parents, &result);
    let mut pieces: Vec<Piece> = Vec::new();
    for (mi, mesh) in body.meshes.iter().enumerate() {
        cut_mesh(body, mi, mesh, plane, &drivers, &mut pieces);
    }
    let ms = started.elapsed().as_secs_f64() * 1000.0;

    let state = CutState {
        body,
        movers: [
            movers(body, &result, Side::Neg),
            movers(body, &result, Side::Pos),
        ],
        owned: owned(body),
        drivers,
    };
    tally.cuts += 1;
    tally.total_ms += ms;
    tally.max_ms = tally.max_ms.max(ms);
    let mut failed = [false; 5];
    for piece in &pieces {
        tally.pieces += 1;
        let found = check_piece(&state, piece, plane);
        for (k, example) in found.into_iter().enumerate() {
            if let Some(example) = example {
                failed[k] = true;
                let check = &mut tally.checks[k];
                check.pieces += 1;
                if check.examples.len() < EXAMPLES {
                    check.examples.push(example);
                }
            }
        }
    }
    for (mi, mesh) in body.meshes.iter().enumerate() {
        if let Some(example) = unowned_mesh_touched(&state, mi, mesh, &pieces, plane) {
            failed[4] = true;
            let check = &mut tally.checks[4];
            check.pieces += 1;
            if check.examples.len() < EXAMPLES {
                check.examples.push(example);
            }
        }
    }
    for (check, failed) in tally.checks.iter_mut().zip(failed) {
        check.cuts += usize::from(failed);
    }
}

/// Cuts one mesh as `severing::apply` does and adds its pieces.
fn cut_mesh(
    body: &CutBody,
    mi: usize,
    mesh: &CutMesh,
    plane: SlicePlane,
    drivers: &[NodeDriver],
    pieces: &mut Vec<Piece>,
) {
    let piece = |what: &'static str, side: Side, data: &MeshData, fallback: Option<usize>| Piece {
        mesh: mi,
        what,
        side,
        fallback,
        positions: data.positions.clone(),
        joints: data.joints.clone(),
        weights: data.weights.clone(),
        indices: data.indices.clone(),
    };
    if mesh.rigid() {
        let hook_mat = mesh.hook.map_or(Mat4::IDENTITY, |hook| mat(body.cut[hook]));
        let mats = [hook_mat];
        let whole = match rigid_cut(drivers, mesh.hook) {
            RigidCut::Keep => Some(Side::Neg),
            RigidCut::Whole(side) => Some(side),
            RigidCut::ByPlane => {
                let out = slice_mesh(
                    &mesh.data,
                    &SliceArgs {
                        plane,
                        skin_matrices: &mats,
                        slot_side: &|_| None,
                        slot_positions: &[],
                        kin: &Kin::NONE,
                        slot_neg_island: &[],
                        slot_pos_island: &[],
                        fallback_slot: (0, 0),
                        open_sheet: false,
                        open_verts: None,
                        allow_pos_slots: None,
                        cut_seed: 0.42,
                        collar_width: COLLAR_WIDTH_M,
                    },
                );
                if out.straddled {
                    pieces.push(piece("half", Side::Neg, &out.neg, None));
                    pieces.push(piece("half", Side::Pos, &out.pos, None));
                    for (what, side, positions, indices) in [
                        (
                            "cap",
                            Side::Neg,
                            &out.neg_cap.positions,
                            &out.neg_cap.indices,
                        ),
                        (
                            "cap",
                            Side::Pos,
                            &out.pos_cap.positions,
                            &out.pos_cap.indices,
                        ),
                        (
                            "collar",
                            Side::Neg,
                            &out.neg_collar.positions,
                            &out.neg_collar.indices,
                        ),
                        (
                            "collar",
                            Side::Pos,
                            &out.pos_collar.positions,
                            &out.pos_collar.indices,
                        ),
                    ] {
                        pieces.push(Piece {
                            mesh: mi,
                            what,
                            side,
                            fallback: None,
                            positions: positions.clone(),
                            joints: Vec::new(),
                            weights: Vec::new(),
                            indices: indices.clone(),
                        });
                    }
                    None
                } else {
                    out.whole_side
                }
            }
        };
        if let Some(side) = whole {
            pieces.push(piece("whole", side, &mesh.data, None));
        }
        return;
    }

    let frames: Vec<Frame> = (0..mesh.slots.len())
        .map(|j| mesh.slot_frame(body, j))
        .collect();
    let skin_mats: Vec<Mat4> = frames
        .iter()
        .zip(&mesh.inv_binds)
        .map(|(&f, &ib)| mat(f) * ib)
        .collect();
    let slot_positions: Vec<Vec3> = frames.iter().map(|f| f.translation).collect();
    let slots = skin_slots(drivers, &mesh.slots, mesh.hook);
    let fallback = fallback_node(drivers, mesh, slots.fallback.1);
    let slot_side = |slot: u16| slots.sides.get(usize::from(slot)).copied().flatten();
    let args = SliceArgs {
        plane,
        skin_matrices: &skin_mats,
        slot_side: &slot_side,
        slot_positions: &slot_positions,
        kin: &Kin::NONE,
        slot_neg_island: &slots.neg_island,
        slot_pos_island: &slots.pos_island,
        fallback_slot: slots.fallback,
        open_sheet: false,
        open_verts: None,
        allow_pos_slots: None,
        cut_seed: 0.42,
        collar_width: COLLAR_WIDTH_M,
    };
    let out = slice_mesh(&mesh.data, &args);
    if out.straddled {
        for (what, half) in [("neg", &out.neg), ("pos", &out.pos)] {
            assert_eq!(
                !half.indices.is_empty(),
                half.is_skinned(),
                "skinned slice {what} half must be skinned iff non-empty (indices={}, verts={}, joints={})",
                half.indices.len(),
                half.positions.len(),
                half.joints.len(),
            );
        }
        pieces.push(piece("half", Side::Neg, &out.neg, fallback));
        pieces.push(piece("half", Side::Pos, &out.pos, fallback));
        for (side, cap) in [(Side::Neg, &out.neg_cap), (Side::Pos, &out.pos_cap)] {
            if !cap.indices.is_empty() {
                assert_eq!(
                    cap.joints.len(),
                    cap.positions.len(),
                    "non-empty skinned cap ({side:?}) must carry per-vertex joints"
                );
                assert_eq!(
                    cap.weights.len(),
                    cap.positions.len(),
                    "non-empty skinned cap ({side:?}) must carry per-vertex weights"
                );
            }
            pieces.push(Piece {
                mesh: mi,
                what: "cap",
                side,
                fallback,
                positions: cap.positions.clone(),
                joints: cap.joints.clone(),
                weights: cap.weights.clone(),
                indices: cap.indices.clone(),
            });
        }
        for (side, collar) in [(Side::Neg, &out.neg_collar), (Side::Pos, &out.pos_collar)] {
            if !collar.indices.is_empty() {
                assert_eq!(
                    collar.joints.len(),
                    collar.positions.len(),
                    "non-empty skinned collar ({side:?}) must carry per-vertex joints"
                );
                assert_eq!(
                    collar.weights.len(),
                    collar.positions.len(),
                    "non-empty skinned collar ({side:?}) must carry per-vertex weights"
                );
            }
            pieces.push(Piece {
                mesh: mi,
                what: "collar",
                side,
                fallback,
                positions: collar.positions.clone(),
                joints: collar.joints.clone(),
                weights: collar.weights.clone(),
                indices: collar.indices.clone(),
            });
        }
        return;
    }
    let mut data = mesh.data.clone();
    let (mut side, _) = settle_whole_side(&mut data, out.whole_side.unwrap_or(Side::Neg), &args);
    // The game leaves a head model wholly on `+` on its `-` hook when the
    // hook has no `+` sibling.
    let body_skin = mesh.slots.iter().any(|s| matches!(s, SlotNode::Body(_)));
    let hook_pos = mesh
        .hook
        .is_some_and(|hook| drivers.get(hook).is_some_and(|d| d.on(Side::Pos)));
    if side == Side::Pos && !body_skin && !hook_pos {
        side = Side::Neg;
    }
    pieces.push(piece("whole", side, &data, fallback));
}

/// How the game draws slot `j` of a piece of `mesh` on `side`.
fn bind(state: &CutState, mesh: &CutMesh, j: usize, side: Side, fallback: Option<usize>) -> Bound {
    let body = state.body;
    let movers = &state.movers[side_index(side)];
    if mesh.rigid() {
        let hook = mesh.hook;
        let frame = hook.map_or(Frame::IDENTITY, |h| body.cut[h]);
        let mover = match side {
            Side::Neg => hook.map_or(Mover::Pinned, |h| movers[h]),
            // A `+` rigid piece hangs on its hook's `+` sibling, or on the
            // body's root when the hook has none.
            Side::Pos => hook
                .filter(|&h| state.drivers[h].on(Side::Pos))
                .map_or(Mover::Pinned, |h| movers[h]),
        };
        return Bound {
            mover,
            matrix: mat(frame),
        };
    }
    let inv_bind = mesh.inv_binds.get(j).copied().unwrap_or(Mat4::IDENTITY);
    let node = mesh.slot_node(j);
    let own = Bound {
        mover: node.map_or(Mover::Pinned, |n| state.movers[side_index(side)][n]),
        matrix: mat(mesh.slot_frame(body, j)) * inv_bind,
    };
    if side == Side::Neg {
        return own;
    }
    let has_sibling = node.is_some_and(|n| state.drivers[n].on(Side::Pos));
    if has_sibling {
        return own;
    }
    match fallback {
        Some(f) => Bound {
            mover: movers[f],
            matrix: mat(body.cut[f]) * inv_bind,
        },
        None => Bound {
            mover: node.map_or(Mover::Pinned, |n| state.movers[0][n]),
            matrix: own.matrix,
        },
    }
}

/// The node whose `+` sibling draws a `+` slot that has none of its own
/// (`fallback_pos_ent` in `severing::apply`).
fn fallback_node(drivers: &[NodeDriver], mesh: &CutMesh, pos_fallback: u16) -> Option<usize> {
    let with_sibling = |n: usize| drivers.get(n).is_some_and(|d| d.on(Side::Pos));
    match mesh.slots.get(usize::from(pos_fallback)) {
        Some(&SlotNode::Body(n)) if with_sibling(n) => Some(n),
        _ => (0..drivers.len()).find(|&n| with_sibling(n)),
    }
}

fn blend(
    mats: &[Bound],
    joints: [u16; 4],
    weights: [f32; 4],
    moved: &dyn Fn(Mover) -> Mat4,
) -> Option<Mat4> {
    let mut m = Mat4::ZERO;
    let mut total = 0.0f32;
    for k in 0..4 {
        if weights[k] > 0.0
            && let Some(b) = mats.get(usize::from(joints[k]))
        {
            m += moved(b.mover) * b.matrix * weights[k];
            total += weights[k];
        }
    }
    (total > WEIGHTED).then(|| m * (1.0 / total))
}

/// Checks 1 to 4 on one piece. Each entry is an example when the check failed.
fn check_piece(state: &CutState, piece: &Piece, plane: SlicePlane) -> [Option<String>; 5] {
    let mut found: [Option<String>; 5] = Default::default();
    let body = state.body;
    let mesh = &body.meshes[piece.mesh];
    let label = |detail: String| {
        format!(
            "{} {} {} {:?} at plane {:.3?} n {:.3?}: {detail}",
            body.name, mesh.name, piece.what, piece.side, plane.point, plane.normal
        )
    };
    let n_slots = mesh.slots.len().max(1);
    let true_mats: Vec<Mat4> = if mesh.rigid() {
        vec![mesh.hook.map_or(Mat4::IDENTITY, |h| mat(body.cut[h]))]
    } else {
        (0..mesh.slots.len())
            .map(|j| mat(mesh.slot_frame(body, j)) * mesh.inv_binds[j])
            .collect()
    };
    let bound: Vec<Bound> = (0..n_slots)
        .map(|j| bind(state, mesh, j, piece.side, piece.fallback))
        .collect();
    let truth: Vec<Bound> = true_mats
        .iter()
        .map(|&matrix| Bound {
            mover: Mover::Pinned,
            matrix,
        })
        .collect();
    let rigid = piece.joints.len() != piece.positions.len();
    let skin_of = |v: usize| -> ([u16; 4], [f32; 4]) {
        if rigid {
            ([0; 4], [1.0, 0.0, 0.0, 0.0])
        } else {
            (piece.joints[v], piece.weights[v])
        }
    };
    let mut used = vec![false; piece.positions.len()];
    for &i in &piece.indices {
        if let Some(u) = used.get_mut(i as usize) {
            *u = true;
        }
    }
    let mesh_owned = mesh_weights_owned(state, mesh);

    // The islands' moves for check 4: each island turns 90 degrees about its
    // own axis and moves 10 m its own way.
    let mut island_moves: HashMap<Mover, Mat4> = HashMap::new();
    let mut moved_by = |mover: Mover| -> Mat4 {
        if mover == Mover::Pinned {
            return Mat4::IDENTITY;
        }
        let k = island_moves.len();
        *island_moves.entry(mover).or_insert_with(|| {
            let axis = [Vec3::X, Vec3::Y, Vec3::Z][k % 3];
            let way = Vec3::new(1.0 + k as f32, 2.0 * k as f32 - 3.0, 3.0).normalize();
            Mat4::from_rotation_translation(
                Quat::from_axis_angle(axis, std::f32::consts::FRAC_PI_2),
                way * 10.0,
            )
        })
    };
    for b in &bound {
        moved_by(b.mover);
    }
    let moves = island_moves;
    let at_cut = |_: Mover| Mat4::IDENTITY;
    let after = |m: Mover| moves.get(&m).copied().unwrap_or(Mat4::IDENTITY);

    let mut placed0 = vec![Vec3::ZERO; piece.positions.len()];
    let mut placed1 = vec![Vec3::ZERO; piece.positions.len()];
    for v in 0..piece.positions.len() {
        if !used[v] {
            continue;
        }
        let (joints, weights) = skin_of(v);
        let p = Vec3::from_array(piece.positions[v]);
        let weighted: Vec<usize> = (0..4)
            .filter(|&k| weights[k] > WEIGHTED)
            .map(|k| usize::from(joints[k]))
            .collect();
        if found[0].is_none() && mesh_owned {
            if weighted.is_empty() {
                found[0] = Some(label(format!("vertex {v} has no weight")));
            } else if let Some(&j) = weighted.iter().find(|&&j| {
                bound.get(j).is_none_or(|b| b.mover == Mover::Pinned)
                    && mesh.slot_node(j).is_some_and(|n| state.owned[n])
            }) {
                found[0] = Some(label(format!("vertex {v} slot {j} is not posed")));
            }
        }
        let (Some(eff), Some(want)) = (
            blend(&bound, joints, weights, &at_cut),
            blend(&truth, joints, weights, &at_cut),
        ) else {
            continue;
        };
        placed0[v] = eff.transform_point3(p);
        let off = placed0[v].distance(want.transform_point3(p));
        if found[2].is_none() && off > TOLERANCE_M {
            found[2] = Some(label(format!("vertex {v} is {off:.3} m off")));
        }
        placed1[v] =
            blend(&bound, joints, weights, &after).map_or(placed0[v], |m| m.transform_point3(p));
    }
    for tri in piece.indices.as_chunks::<3>().0 {
        let vs = tri.map(|i| i as usize);
        if vs.iter().any(|&v| v >= piece.positions.len()) {
            continue;
        }
        if found[1].is_none() {
            let mut first: Option<Mover> = None;
            let mut mixed = false;
            for &v in &vs {
                let (joints, weights) = skin_of(v);
                for k in 0..4 {
                    if weights[k] > WEIGHTED
                        && let Some(b) = bound.get(usize::from(joints[k]))
                    {
                        match first {
                            None => first = Some(b.mover),
                            Some(m) if m != b.mover => mixed = true,
                            Some(_) => {}
                        }
                    }
                }
            }
            if mixed {
                found[1] = Some(label(format!("triangle {vs:?}")));
            }
        }
        if found[3].is_none() {
            for (a, b) in [(vs[0], vs[1]), (vs[1], vs[2]), (vs[2], vs[0])] {
                let before = placed0[a].distance(placed0[b]);
                let now = placed1[a].distance(placed1[b]);
                if (now - before).abs() > TOLERANCE_M {
                    found[3] = Some(label(format!(
                        "edge {a}-{b} went from {before:.3} m to {now:.3} m"
                    )));
                    break;
                }
            }
        }
    }
    found
}

/// Whether the used vertices of `mesh` weight at least one node that a part
/// or a rider holds. A rigid mesh asks of its hook.
fn mesh_weights_owned(state: &CutState, mesh: &CutMesh) -> bool {
    if mesh.rigid() {
        return mesh.hook.is_some_and(|h| state.owned[h]);
    }
    let data = &mesh.data;
    data.indices.iter().any(|&i| {
        let v = i as usize;
        (0..4).any(|k| {
            data.weights[v][k] > WEIGHTED
                && mesh
                    .slot_node(usize::from(data.joints[v][k]))
                    .is_some_and(|n| state.owned[n])
        })
    })
}

/// Check 5: a mesh weighted only to nodes that no part or rider holds stays
/// whole on `-` and unchanged.
fn unowned_mesh_touched(
    state: &CutState,
    mi: usize,
    mesh: &CutMesh,
    pieces: &[Piece],
    plane: SlicePlane,
) -> Option<String> {
    if mesh.rigid() || mesh_weights_owned(state, mesh) {
        return None;
    }
    let mine: Vec<&Piece> = pieces.iter().filter(|p| p.mesh == mi).collect();
    let untouched = mine.len() == 1
        && mine[0].side == Side::Neg
        && mine[0].positions == mesh.data.positions
        && mine[0].joints == mesh.data.joints
        && mine[0].weights == mesh.data.weights
        && mine[0].indices == mesh.data.indices;
    (!untouched).then(|| {
        format!(
            "{} {} at plane {:.3?} n {:.3?}: became {} pieces",
            state.body.name,
            mesh.name,
            plane.point,
            plane.normal,
            mine.len()
        )
    })
}

/// The cut planes swept over a body: `normals` directions through each of
/// `points`.
pub fn sweep(points: &[Vec3], normals: usize) -> Vec<SlicePlane> {
    // Directions spread evenly over the sphere (a Fibonacci lattice).
    let golden = std::f32::consts::PI * (3.0 - 5.0f32.sqrt());
    let dirs: Vec<Vec3> = (0..normals)
        .map(|i| {
            let z = 1.0 - 2.0 * (i as f32 + 0.5) / normals as f32;
            let r = (1.0 - z * z).sqrt();
            let a = golden * i as f32;
            Vec3::new(r * a.cos(), r * a.sin(), z)
        })
        .collect();
    points
        .iter()
        .flat_map(|&p| dirs.iter().map(move |&n| SlicePlane::new(p, n)))
        .collect()
}

// ---------------------------------------------------------------------------
// The two bodies built here.

/// A tube ring: its centre, its radius and the two bones that move it.
type Ring = (Vec3, f32, [(usize, f32); 2]);

/// A mesh being built, in the rest pose (model space).
#[derive(Default)]
struct Build {
    at: Vec<Vec3>,
    normal: Vec<Vec3>,
    bones: Vec<[(usize, f32); 2]>,
    indices: Vec<u32>,
}

const SEGS: usize = 10;

impl Build {
    /// A tube through `rings`, closed at neither end.
    fn tube(&mut self, rings: &[Ring]) {
        let base = self.at.len() as u32;
        for (r, &(centre, radius, bones)) in rings.iter().enumerate() {
            let next = rings.get(r + 1).map_or(centre, |n| n.0);
            let prev = if r > 0 { rings[r - 1].0 } else { centre };
            let axis = (next - prev).try_normalize().unwrap_or(Vec3::Z);
            let u = axis.any_orthonormal_vector();
            let v = axis.cross(u);
            for s in 0..SEGS {
                let a = std::f32::consts::TAU * s as f32 / SEGS as f32;
                let out = u * a.cos() + v * a.sin();
                self.at.push(centre + out * radius);
                self.normal.push(out);
                self.bones.push(bones);
            }
        }
        for r in 0..rings.len().saturating_sub(1) {
            let a = base + (r * SEGS) as u32;
            let b = a + SEGS as u32;
            for s in 0..SEGS as u32 {
                let t = (s + 1) % SEGS as u32;
                self.indices
                    .extend([a + s, b + s, b + t, a + s, b + t, a + t]);
            }
        }
    }

    /// A tube along a chain of bones: `points[i]` to `points[i + 1]` is bone
    /// `owners[i]`. Rings near a joint blend with the bone before it
    /// (`before` for the first joint).
    fn limb(&mut self, points: &[Vec3], owners: &[usize], before: Option<usize>, radius: f32) {
        let mut rings: Vec<Ring> = Vec::new();
        for (i, &own) in owners.iter().enumerate() {
            let prev = if i == 0 { before } else { Some(owners[i - 1]) };
            for f in [0.0f32, 0.15, 0.5, 0.85] {
                let centre = points[i].lerp(points[i + 1], f);
                let bones = match prev {
                    Some(p) if f == 0.0 => [(own, 0.5), (p, 0.5)],
                    Some(p) if f < 0.2 => [(own, 0.75), (p, 0.25)],
                    _ => [(own, 1.0), (own, 0.0)],
                };
                rings.push((centre, radius, bones));
            }
        }
        let last = *owners.last().expect("a limb has a bone");
        rings.push((
            *points.last().expect("a limb has points"),
            radius,
            [(last, 1.0), (last, 0.0)],
        ));
        self.tube(&rings);
    }

    /// A small closed box of 8 vertices around `centre`, moved by `bones`.
    fn lump(&mut self, centre: Vec3, half: f32, bones: [(usize, f32); 2]) {
        let base = self.at.len() as u32;
        for i in 0..8 {
            let d = Vec3::new(
                if i & 1 == 0 { -half } else { half },
                if i & 2 == 0 { -half } else { half },
                if i & 4 == 0 { -half } else { half },
            );
            self.at.push(centre + d);
            self.normal.push(d.normalize());
            self.bones.push(bones);
        }
        for f in [
            [0, 2, 3, 1],
            [4, 5, 7, 6],
            [0, 1, 5, 4],
            [2, 6, 7, 3],
            [0, 4, 6, 2],
            [1, 3, 7, 5],
        ] {
            let [a, b, c, d] = f.map(|i: u32| base + i);
            self.indices.extend([a, b, c, a, c, d]);
        }
    }

    /// The vertices as the ragdoll's fit sees them.
    fn fit_vertices(&self) -> Vec<ragdoll::Vertex> {
        self.at
            .iter()
            .zip(&self.bones)
            .map(|(&at, b)| {
                let most = if b[0].1 >= b[1].1 { b[0].0 } else { b[1].0 };
                ragdoll::Vertex {
                    at,
                    node: most,
                    bones: [b[0], b[1], (most, 0.0), (most, 0.0)],
                }
            })
            .collect()
    }

    /// The mesh skinned to body nodes. `first` are the nodes of the first
    /// slots, in order. `rest` is each node at rest (model space).
    fn skinned(
        &self,
        name: &str,
        first: &[usize],
        rest: &[Frame],
        indices: Option<Vec<u32>>,
    ) -> CutMesh {
        let mut order: Vec<usize> = first.to_vec();
        let mut used: Vec<usize> = self
            .bones
            .iter()
            .flat_map(|b| b.iter().filter(|x| x.1 > 0.0).map(|x| x.0))
            .collect();
        used.sort_unstable();
        used.dedup();
        for node in used {
            if !order.contains(&node) {
                order.push(node);
            }
        }
        let slot = |node: usize| order.iter().position(|&n| n == node).unwrap_or(0) as u16;
        CutMesh {
            name: name.into(),
            data: self.data(&slot, indices),
            slots: order.iter().map(|&n| SlotNode::Body(n)).collect(),
            inv_binds: order.iter().map(|&n| mat(rest[n]).inverse()).collect(),
            child_places: vec![Frame::IDENTITY; order.len()],
            hook: None,
        }
    }

    /// The mesh skinned to a child skeleton hung on `hook`, whose joint `j`
    /// sits at `places[j]` on the hook. The bones of the build are joints.
    fn child(&self, name: &str, hook: usize, places: &[Frame], rest: &[Frame]) -> CutMesh {
        CutMesh {
            name: name.into(),
            data: self.data(&|j| j as u16, None),
            slots: vec![SlotNode::Child; places.len()],
            inv_binds: places
                .iter()
                .map(|&p| mat(rest[hook].then(p)).inverse())
                .collect(),
            child_places: places.to_vec(),
            hook: Some(hook),
        }
    }

    /// The mesh as a rigid mesh on `hook`, its vertices in the hook's space.
    fn rigid(&self, name: &str, hook: usize, rest: &[Frame]) -> CutMesh {
        let to_hook = rest[hook].inverse();
        let mut data = self.data(&|_| 0, None);
        data.joints.clear();
        data.weights.clear();
        for (p, n) in data.positions.iter_mut().zip(&mut data.normals) {
            *p = to_hook.point(Vec3::from_array(*p)).to_array();
            *n = (to_hook.rotation * Vec3::from_array(*n)).to_array();
        }
        CutMesh {
            name: name.into(),
            data,
            slots: Vec::new(),
            inv_binds: Vec::new(),
            child_places: Vec::new(),
            hook: Some(hook),
        }
    }

    fn data(&self, slot: &dyn Fn(usize) -> u16, indices: Option<Vec<u32>>) -> MeshData {
        MeshData {
            positions: self.at.iter().map(|p| p.to_array()).collect(),
            normals: self.normal.iter().map(|n| n.to_array()).collect(),
            uvs: Vec::new(),
            uvs1: Vec::new(),
            colors: Vec::new(),
            joints: self
                .bones
                .iter()
                .map(|b| [slot(b[0].0), slot(b[1].0), 0, 0])
                .collect(),
            weights: self
                .bones
                .iter()
                .map(|b| [b[0].1, b[1].1, 0.0, 0.0])
                .collect(),
            indices: indices.unwrap_or_else(|| self.indices.clone()),
        }
    }
}

/// A skeleton laid out by name, parent and rest position.
struct Bones {
    names: Vec<&'static str>,
    parents: Vec<Option<usize>>,
    rest: Vec<Frame>,
}

impl Bones {
    fn new(list: &[(&'static str, Option<&'static str>, [f32; 3])]) -> Bones {
        let names: Vec<&'static str> = list.iter().map(|b| b.0).collect();
        let parents = list
            .iter()
            .map(|b| {
                b.1.map(|p| names.iter().position(|&n| n == p).expect("parent listed"))
            })
            .collect();
        let rest = list
            .iter()
            .map(|b| Frame::new(Vec3::from_array(b.2), Quat::IDENTITY))
            .collect();
        Bones {
            names,
            parents,
            rest,
        }
    }

    fn at(&self, name: &str) -> usize {
        self.names
            .iter()
            .position(|&n| n == name)
            .unwrap_or_else(|| panic!("no node {name}"))
    }

    fn p(&self, name: &str) -> Vec3 {
        self.rest[self.at(name)].translation
    }

    fn nodes(&self) -> Vec<ragdoll::Node> {
        self.names
            .iter()
            .zip(&self.parents)
            .zip(&self.rest)
            .map(|((&name, &parent), &rest)| ragdoll::Node {
                name: name.into(),
                parent,
                rest,
            })
            .collect()
    }

    /// The pose at the cut: the rest pose with each named node turned by its
    /// rotation on its parent.
    fn bent(&self, bends: &[(&str, Quat)]) -> Vec<Frame> {
        let mut out: Vec<Frame> = Vec::with_capacity(self.rest.len());
        for i in 0..self.rest.len() {
            let parent_rest = self.parents[i].map_or(Frame::IDENTITY, |p| self.rest[p]);
            let mut local = parent_rest.inverse().then(self.rest[i]);
            if let Some(&(_, turn)) = bends.iter().find(|(n, _)| *n == self.names[i]) {
                local.rotation = (local.rotation * turn).normalize();
            }
            let above = self.parents[i].map_or(Frame::IDENTITY, |p| out[p]);
            out.push(above.then(local));
        }
        out
    }
}

/// A four-legged beast shaped like the Horned Kath Hound (`c_khoundb`).
pub fn hound() -> CutBody {
    let b = Bones::new(&[
        ("rootdummy", None, [0.0, 0.0, 0.0]),
        ("pelvis", Some("rootdummy"), [-0.45, 0.0, 0.75]),
        ("spine", Some("pelvis"), [-0.15, 0.0, 0.78]),
        ("chest", Some("spine"), [0.2, 0.0, 0.8]),
        ("neck", Some("chest"), [0.45, 0.0, 0.95]),
        ("head", Some("neck"), [0.68, 0.0, 1.05]),
        ("tongue", Some("head"), [0.88, 0.0, 0.98]),
        ("lfrontup", Some("chest"), [0.25, 0.18, 0.68]),
        ("lfrontlow", Some("lfrontup"), [0.27, 0.18, 0.4]),
        ("lfrontpaw", Some("lfrontlow"), [0.29, 0.18, 0.12]),
        ("rfrontup", Some("chest"), [0.25, -0.18, 0.68]),
        ("rfrontlow", Some("rfrontup"), [0.27, -0.18, 0.4]),
        ("rfrontpaw", Some("rfrontlow"), [0.29, -0.18, 0.12]),
        ("lbackup", Some("pelvis"), [-0.48, 0.18, 0.62]),
        ("lbacklow", Some("lbackup"), [-0.5, 0.18, 0.36]),
        ("lbackpaw", Some("lbacklow"), [-0.47, 0.18, 0.12]),
        ("rbackup", Some("pelvis"), [-0.48, -0.18, 0.62]),
        ("rbacklow", Some("rbackup"), [-0.5, -0.18, 0.36]),
        ("rbackpaw", Some("rbacklow"), [-0.47, -0.18, 0.12]),
        ("tail1", Some("pelvis"), [-0.72, 0.0, 0.8]),
        ("tail2", Some("tail1"), [-0.95, 0.0, 0.76]),
        ("harness", Some("rootdummy"), [0.05, 0.0, 1.0]),
    ]);
    let n = |name: &str| b.at(name);
    let p = |name: &str| b.p(name);
    let forward = |name: &str, by: Vec3| p(name) + by;

    // `front` covers the chest, the neck, the head and both front legs. Its
    // first slot is a front lower leg, as on c_khoundb.
    let mut front = Build::default();
    front.limb(
        &[
            p("chest") - Vec3::X * 0.1,
            p("neck"),
            p("head"),
            forward("head", Vec3::new(0.25, 0.0, -0.02)),
        ],
        &[n("chest"), n("neck"), n("head")],
        Some(n("spine")),
        0.14,
    );
    for s in ["l", "r"] {
        let up = format!("{s}frontup");
        let low = format!("{s}frontlow");
        let paw = format!("{s}frontpaw");
        front.limb(
            &[
                p(&up) + Vec3::Z * 0.1,
                p(&low),
                p(&paw),
                forward(&paw, Vec3::new(0.12, 0.0, -0.08)),
            ],
            &[n(&up), n(&low), n(&paw)],
            Some(n("chest")),
            0.075,
        );
    }
    // The head's triangles alone, over the whole vertex buffer, as
    // `split_mixed_head_mesh` makes them.
    let head_only: Vec<u32> = front
        .indices
        .as_chunks::<3>()
        .0
        .iter()
        .filter(|tri| {
            tri.iter().any(|&i| {
                front.bones[i as usize]
                    .iter()
                    .any(|&(node, w)| node == n("head") && w > 0.01)
            })
        })
        .flatten()
        .copied()
        .collect();

    let mut back = Build::default();
    back.limb(
        &[
            p("pelvis") - Vec3::X * 0.15,
            p("spine"),
            p("chest") - Vec3::X * 0.1,
        ],
        &[n("pelvis"), n("spine")],
        None,
        0.15,
    );
    for s in ["l", "r"] {
        let up = format!("{s}backup");
        let low = format!("{s}backlow");
        let paw = format!("{s}backpaw");
        back.limb(
            &[
                p(&up) + Vec3::Z * 0.1,
                p(&low),
                p(&paw),
                forward(&paw, Vec3::new(0.12, 0.0, -0.08)),
            ],
            &[n(&up), n(&low), n(&paw)],
            Some(n("pelvis")),
            0.08,
        );
    }

    let mut tongue = Build::default();
    tongue.limb(
        &[
            p("head") + Vec3::new(0.1, 0.0, -0.05),
            p("tongue"),
            forward("tongue", Vec3::new(0.12, 0.0, -0.06)),
        ],
        &[n("head"), n("tongue")],
        None,
        0.025,
    );
    let mut tail = Build::default();
    tail.limb(
        &[
            p("pelvis") - Vec3::X * 0.2,
            p("tail1"),
            p("tail2"),
            forward("tail2", Vec3::new(-0.2, 0.0, -0.05)),
        ],
        &[n("pelvis"), n("tail1"), n("tail2")],
        None,
        0.035,
    );
    // A strap on the chest whose node hangs on the root and has too few
    // vertices for a body: it rides on the body it shares most with.
    let mut harness = Build::default();
    harness.lump(p("harness"), 0.05, [(n("harness"), 0.6), (n("chest"), 0.4)]);
    // A tag weighted only to the root, which no part or rider holds. The
    // ragdoll's fit never sees it, like a model hung on the body.
    let mut tag = Build::default();
    tag.lump(
        Vec3::new(0.0, 0.0, 0.9),
        0.04,
        [(n("rootdummy"), 1.0), (n("rootdummy"), 0.0)],
    );
    let mut horn = Build::default();
    horn.lump(
        forward("head", Vec3::new(0.0, 0.0, 0.12)),
        0.05,
        [(n("head"), 1.0), (n("head"), 0.0)],
    );

    let mut skin = front.fit_vertices();
    for build in [&back, &tongue, &tail, &harness, &horn] {
        skin.extend(build.fit_vertices());
    }
    let nodes = b.nodes();
    let template = Template::auto(
        &ragdoll::Skeleton {
            nodes: &nodes,
            skin: &skin,
        },
        Material::Flesh,
    )
    .expect("the hound's ragdoll fits");
    let cut = b.bent(&[
        ("neck", Quat::from_rotation_y(0.35)),
        ("lfrontup", Quat::from_rotation_y(-0.5)),
        ("lfrontlow", Quat::from_rotation_y(0.6)),
        ("rbackup", Quat::from_rotation_y(0.4)),
        ("tail1", Quat::from_rotation_y(-0.5)),
        ("spine", Quat::from_rotation_z(0.2)),
    ]);
    let rest = &b.rest;
    CutBody {
        name: "hound".into(),
        meshes: vec![
            front.skinned("front", &[n("lfrontlow")], rest, None),
            front.skinned("front head", &[n("lfrontlow")], rest, Some(head_only)),
            back.skinned("back", &[], rest, None),
            tongue.skinned("tongue", &[], rest, None),
            tail.skinned("tail", &[], rest, None),
            harness.skinned("harness", &[], rest, None),
            tag.skinned("root tag", &[], rest, None),
            horn.rigid("horn", n("head"), rest),
        ],
        parents: b.parents,
        cut,
        template: Arc::new(template),
    }
}

/// A humanoid on KOTOR's skeleton whose head is a model of its own, hung on
/// `headhook` with joints of its own.
pub fn humanoid() -> CutBody {
    let b = Bones::new(&[
        ("rootdummy", None, [0.0, 0.0, 0.0]),
        ("pelvis_g", Some("rootdummy"), [0.0, 0.0, 0.95]),
        ("torso_g", Some("pelvis_g"), [0.0, 0.0, 1.1]),
        ("torsoupr_g", Some("torso_g"), [0.0, 0.0, 1.35]),
        ("headhook", Some("torsoupr_g"), [0.0, 0.0, 1.55]),
        ("lbicep_g", Some("torsoupr_g"), [0.2, 0.0, 1.45]),
        ("lforearm_g", Some("lbicep_g"), [0.45, 0.0, 1.45]),
        ("lhand_g", Some("lforearm_g"), [0.68, 0.0, 1.45]),
        ("rbicep_g", Some("torsoupr_g"), [-0.2, 0.0, 1.45]),
        ("rforearm_g", Some("rbicep_g"), [-0.45, 0.0, 1.45]),
        ("rhand_g", Some("rforearm_g"), [-0.68, 0.0, 1.45]),
        ("rfinger_g", Some("rhand_g"), [-0.78, 0.0, 1.45]),
        ("lthigh_g", Some("pelvis_g"), [0.1, 0.0, 0.9]),
        ("lshin_g", Some("lthigh_g"), [0.1, 0.0, 0.5]),
        ("lfoot_g", Some("lshin_g"), [0.1, 0.0, 0.08]),
        ("rthigh_g", Some("pelvis_g"), [-0.1, 0.0, 0.9]),
        ("rshin_g", Some("rthigh_g"), [-0.1, 0.0, 0.5]),
        ("rfoot_g", Some("rshin_g"), [-0.1, 0.0, 0.08]),
    ]);
    let n = |name: &str| b.at(name);
    let p = |name: &str| b.p(name);

    let mut body = Build::default();
    body.limb(
        &[
            p("pelvis_g") - Vec3::Z * 0.1,
            p("torso_g"),
            p("torsoupr_g"),
            p("headhook"),
        ],
        &[n("pelvis_g"), n("torso_g"), n("torsoupr_g")],
        None,
        0.15,
    );
    for s in ["l", "r"] {
        let way = if s == "l" { 1.0 } else { -1.0 };
        let bicep = format!("{s}bicep_g");
        let forearm = format!("{s}forearm_g");
        let hand = format!("{s}hand_g");
        body.limb(
            &[p(&bicep) - Vec3::X * way * 0.05, p(&forearm), p(&hand)],
            &[n(&bicep), n(&forearm)],
            Some(n("torsoupr_g")),
            0.055,
        );
        let thigh = format!("{s}thigh_g");
        let shin = format!("{s}shin_g");
        let foot = format!("{s}foot_g");
        body.limb(
            &[
                p(&thigh) + Vec3::Z * 0.05,
                p(&shin),
                p(&foot),
                p(&foot) + Vec3::new(0.0, -0.18, -0.02),
            ],
            &[n(&thigh), n(&shin), n(&foot)],
            Some(n("pelvis_g")),
            0.075,
        );
    }
    let mut lhand = Build::default();
    lhand.limb(
        &[p("lhand_g"), p("lhand_g") + Vec3::X * 0.16],
        &[n("lhand_g")],
        Some(n("lforearm_g")),
        0.045,
    );
    // The right hand is skinned to the hand alone.
    let mut rhand = Build::default();
    rhand.limb(
        &[
            p("rhand_g"),
            p("rfinger_g"),
            p("rfinger_g") - Vec3::X * 0.08,
        ],
        &[n("rhand_g"), n("rhand_g")],
        None,
        0.045,
    );
    let mut belt = Build::default();
    belt.lump(
        Vec3::new(0.0, -0.17, 0.95),
        0.04,
        [(n("rootdummy"), 1.0), (n("rootdummy"), 0.0)],
    );
    let mut bracer = Build::default();
    bracer.lump(
        p("rforearm_g") - Vec3::X * 0.1,
        0.07,
        [(n("rforearm_g"), 1.0), (n("rforearm_g"), 0.0)],
    );

    // The head model hung on `headhook`: joint 0 is its head, joint 1 a
    // lekku that hangs down its back.
    let places = [
        Frame::new(Vec3::new(0.0, 0.0, 0.12), Quat::IDENTITY),
        Frame::new(Vec3::new(0.0, 0.1, 0.08), Quat::from_rotation_x(0.3)),
    ];
    let hook = p("headhook");
    let mut head = Build::default();
    head.limb(
        &[hook + Vec3::Z * 0.02, hook + Vec3::Z * 0.32],
        &[0],
        None,
        0.11,
    );
    head.limb(
        &[
            hook + Vec3::new(0.0, 0.09, 0.12),
            hook + Vec3::new(0.0, 0.16, -0.05),
            hook + Vec3::new(0.0, 0.2, -0.3),
        ],
        &[1, 1],
        Some(0),
        0.04,
    );

    let mut skin = body.fit_vertices();
    for build in [&lhand, &rhand, &belt, &bracer] {
        skin.extend(build.fit_vertices());
    }
    let nodes = b.nodes();
    let template = Template::fit(
        &ragdoll::humanoid::PLAN,
        &ragdoll::Skeleton {
            nodes: &nodes,
            skin: &skin,
        },
    )
    .expect("the humanoid's ragdoll fits");
    let cut = b.bent(&[
        ("lforearm_g", Quat::from_rotation_y(-1.0)),
        ("rbicep_g", Quat::from_rotation_y(0.7)),
        ("lshin_g", Quat::from_rotation_x(0.6)),
        ("torsoupr_g", Quat::from_rotation_z(0.3)),
        ("headhook", Quat::from_rotation_x(-0.25)),
    ]);
    let rest = &b.rest;
    CutBody {
        name: "humanoid".into(),
        meshes: vec![
            body.skinned("body", &[], rest, None),
            lhand.skinned("lefthand", &[], rest, None),
            rhand.skinned("righthand", &[], rest, None),
            belt.skinned("root belt", &[], rest, None),
            bracer.rigid("bracer", n("rforearm_g"), rest),
            head.child("head", n("headhook"), &places, rest),
        ],
        parents: b.parents,
        cut,
        template: Arc::new(template),
    }
}

/// Points to cut through: every node of the body at the cut, and the middle
/// of every bone.
pub fn cut_points(body: &CutBody) -> Vec<Vec3> {
    let mut points: Vec<Vec3> = body.cut.iter().map(|f| f.translation).collect();
    for (i, parent) in body.parents.iter().enumerate() {
        if let Some(p) = parent {
            points.push(body.cut[i].translation.lerp(body.cut[*p].translation, 0.5));
        }
    }
    points
}

/// Lightsaber cuts at every angle through two built bodies: a beast shaped
/// like the Horned Kath Hound and a humanoid with a hooked head. Every piece
/// of every cut stays skinned to bones that move with it.
#[test]
fn every_cut_piece_stays_on_its_own_bones() {
    approved_tests::init_stage_plugins();
    let mut all = Tally::default();
    for body in [hound(), humanoid()] {
        let mut tally = Tally::default();
        for plane in sweep(&cut_points(&body), 14) {
            cut_and_check(&body, plane, &mut tally);
        }
        tally.print(&body.name);
        assert!(tally.cuts >= 200, "{}: only {} cuts", body.name, tally.cuts);
        all.add(&tally);
    }
    assert_eq!(
        all.failures(),
        0,
        "cut pieces stretch (see the counts above)"
    );
}

/// A body of model `ir` to cut, in its rest pose, or `None` when no ragdoll
/// fits it. The humanoid plan is tried first, then `Template::auto`. Every
/// skinned mesh whose triangles mix the head with the body is also split
/// into its head's triangles and the rest, as `split_mixed_head_mesh` does.
pub fn model_body(name: &str, ir: &ModelIr) -> Option<CutBody> {
    let rest = loose_wear::skin::rest_of(ir);
    let template = loose_wear::skin::fitted(ir, &rest, |skeleton| {
        Template::fit(&ragdoll::humanoid::PLAN, skeleton)
            .or_else(|_| Template::auto(skeleton, Material::Flesh))
    })
    .ok()?;
    let (nodes, _) = loose_wear::skin::skeleton(ir, &rest);
    let parents: Vec<Option<usize>> = nodes.iter().map(|n| n.parent).collect();
    let at_rest: Vec<Frame> = nodes.iter().map(|n| n.rest).collect();
    let head = ["headhook", "head_g", "head"]
        .iter()
        .find_map(|h| nodes.iter().position(|n| n.name.eq_ignore_ascii_case(h)));
    let under_head = |mut node: usize| -> bool {
        let Some(h) = head else {
            return false;
        };
        loop {
            if node == h {
                return true;
            }
            match parents.get(node).copied().flatten() {
                Some(p) => node = p,
                None => return false,
            }
        }
    };
    let mut meshes = Vec::new();
    for (k, mesh) in ir.meshes.iter().enumerate() {
        if mesh.positions.is_empty() || mesh.indices.len() < 3 {
            continue;
        }
        let label = format!("mesh {k}");
        let data = MeshData {
            positions: mesh.positions.clone(),
            normals: mesh.normals.clone(),
            uvs: Vec::new(),
            uvs1: Vec::new(),
            colors: Vec::new(),
            joints: Vec::new(),
            weights: Vec::new(),
            indices: mesh.indices.clone(),
        };
        match &mesh.skin {
            Some(skin)
                if skin.vertex_joints.len() == mesh.positions.len()
                    && skin.vertex_weights.len() == mesh.positions.len() =>
            {
                let data = MeshData {
                    joints: skin.vertex_joints.clone(),
                    weights: skin.vertex_weights.clone(),
                    ..data
                };
                let make = |what: String, indices: Vec<u32>| CutMesh {
                    name: what,
                    data: MeshData {
                        indices,
                        ..data.clone()
                    },
                    slots: skin.joints.iter().map(|&j| SlotNode::Body(j)).collect(),
                    inv_binds: skin
                        .inverse_binds
                        .iter()
                        .map(loose_wear::skin::to_mat4)
                        .collect(),
                    child_places: vec![Frame::IDENTITY; skin.joints.len()],
                    hook: Some(mesh.node),
                };
                meshes.push(make(label.clone(), data.indices.clone()));
                let head_joint: Vec<bool> = skin.joints.iter().map(|&j| under_head(j)).collect();
                if head_joint.iter().any(|&h| h) {
                    let is_head = |v: usize| {
                        (0..4).any(|k| {
                            data.weights[v][k] > 0.01
                                && head_joint
                                    .get(usize::from(data.joints[v][k]))
                                    .copied()
                                    .unwrap_or(false)
                        })
                    };
                    let (mut heads, mut rest_tris) = (Vec::new(), Vec::new());
                    for tri in data.indices.as_chunks::<3>().0 {
                        if tri.iter().any(|&i| is_head(i as usize)) {
                            heads.extend_from_slice(tri);
                        } else {
                            rest_tris.extend_from_slice(tri);
                        }
                    }
                    if !heads.is_empty() && !rest_tris.is_empty() {
                        meshes.push(make(format!("{label} head"), heads));
                        meshes.push(make(format!("{label} body"), rest_tris));
                    }
                }
            }
            Some(_) => {}
            None => meshes.push(CutMesh {
                name: label,
                data,
                slots: Vec::new(),
                inv_binds: Vec::new(),
                child_places: Vec::new(),
                hook: Some(mesh.node),
            }),
        }
    }
    Some(CutBody {
        name: name.into(),
        parents,
        cut: at_rest,
        template: Arc::new(template),
        meshes,
    })
}
