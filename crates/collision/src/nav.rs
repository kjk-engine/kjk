//! A navigation mesh from a level's walkable faces (I27): where characters
//! can walk, which faces lead into which, and routes across them.
//!
//! Built from the walkmesh's walkable triangles (world space, metres),
//! but those steeper than move_body walks (KOTOR's floors go steeper than
//! JA's): corners closer than a millimetre are one vertex; two faces sharing an
//! edge are neighbours; a boundary edge lying along another's (KOTOR's
//! rooms meet edge to edge, not always vertex to vertex) is a portal over
//! the stretch they share. A route is A* over faces, from face centre to
//! face centre in whole millimetres, then pulled tight through the portals
//! (the funnel). A corner on the mesh's edge is held a body's half-width
//! off the walls that meet there (along their bisector, far enough to clear
//! each); a vertex inside the mesh needs no room and gets none.
//!
//! Everything is whole-millimetre keys, sorted maps and + − × ÷ and sqrt,
//! so every machine bakes the same mesh (its `digest`) and finds the same
//! routes. A face a door or placeable stands on (in its closed, in-place
//! state: `mark`) carries that entity, and a route passes it only where the
//! caller says it may (an open or openable door).

use crate::vector::{DetFloat as _, fmax};
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, BinaryHeap};

use crate::player::{STEP_HEIGHT, WALKABLE_NORMAL_Z};
use crate::vector::sub;

mod obstacles;
pub use obstacles::Obstacle;

type Vec3 = [f32; 3];

/// A face's edge as the face winds it: the face, from, to.
type Edge = (u32, Vec3, Vec3);

/// Corners this close (metres) are one vertex.
const WELD: f32 = 0.001;
/// A seam: boundary edges this close to one line (metres), sharing at
/// least `SEAM_OVERLAP` of it, at most `SEAM_RISE` apart in height.
const SEAM_OFF: f32 = 0.02;
const SEAM_OVERLAP: f32 = 0.05;
const SEAM_RISE: f32 = 0.3;
/// The lookup grid's cell (metres).
const CELL: f32 = 2.0;

/// Which movement domain a navigation query serves.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NavProfile {
    /// Player target-walks, companions out of scenes, and combat AI: skips
    /// steep `.wok` faces, blocks room-render `covered` faces, and uses box-
    /// inflated `(a_round, b_round)` portal corners (bit-identical to baseline).
    #[default]
    JaBox,
    /// Scripted moves (`script_walk`) and walkers in a held conversation:
    /// traverses steep `.wok` faces, ignores `covered`, uses circular
    /// `(a_walk, b_walk)` corners, and penalizes narrow wall/footprint gaps.
    Walkmesh,
}

/// Optional narrow-gap distance cost parameters for [`NavProfile::Walkmesh`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct WalkmeshCosts {
    pub preferred_clear_mm: u32,
    pub narrow_max_pct: u32,
}

impl WalkmeshCosts {
    pub const NONE: WalkmeshCosts = WalkmeshCosts {
        preferred_clear_mm: 0,
        narrow_max_pct: 0,
    };
}

/// A circular body-avoidance zone on [`NavProfile::Walkmesh`] (`centre` in
/// metres, `radius` = `avoid.radius_m + body.space`, `body_space` = `body.space`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BlockerDisk {
    pub centre: Vec3,
    pub radius: f32,
    pub body_space: f32,
}

struct SearchScratch {
    generation: u32,
    seen_gen: Vec<u32>,
    mask_gen: Vec<u32>,
    best: Vec<u64>,
    came: Vec<u32>,
    /// Index into `NavMesh::link_edges` for the edge that entered this face,
    /// or `u32::MAX` when entered through a normal portal edge.
    came_link: Vec<u32>,
    open: BinaryHeap<Reverse<(u64, u32)>>,
}

impl SearchScratch {
    const fn new() -> Self {
        Self {
            generation: 0,
            seen_gen: Vec::new(),
            mask_gen: Vec::new(),
            best: Vec::new(),
            came: Vec::new(),
            came_link: Vec::new(),
            open: BinaryHeap::new(),
        }
    }

    fn prepare(&mut self, len: usize) -> u32 {
        if self.seen_gen.len() < len {
            self.seen_gen.resize(len, 0);
            self.mask_gen.resize(len, 0);
            self.best.resize(len, u64::MAX);
            self.came.resize(len, u32::MAX);
            self.came_link.resize(len, u32::MAX);
        }
        self.generation = self.generation.wrapping_add(1);
        if self.generation == 0 {
            self.seen_gen.fill(0);
            self.mask_gen.fill(0);
            self.generation = 1;
        }
        self.open.clear();
        self.generation
    }
}

thread_local! {
    static SCRATCH: std::cell::RefCell<SearchScratch> = const {
        std::cell::RefCell::new(SearchScratch::new())
    };
}

/// Maximum wall/footprint clearance stored on [`Face::clearance_mm`] (mm).
pub const MAX_CLEARANCE_MM: u16 = 5000;

/// Default circular corner inset for [`NavProfile::Walkmesh`] (metres).
pub const DEFAULT_WALK_RADIUS_M: f32 = 0.35;

/// A face's way into a neighbour: which, and the stretch of edge between
/// them (its two ends, as the face's winding meets them), with where a
/// body turns round each end (stepped off the walls there, if the end is
/// on the mesh's edge; the end itself inside the mesh).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Portal {
    pub to: u32,
    pub a: Vec3,
    pub b: Vec3,
    pub a_round: Vec3,
    pub b_round: Vec3,
    pub a_walk: Vec3,
    pub b_walk: Vec3,
}

/// One walkable face.
#[derive(Debug, Clone, PartialEq)]
pub struct Face {
    pub corners: [Vec3; 3],
    pub centre: Vec3,
    pub portals: Vec<Portal>,
    /// Connected component across all faces (`Walkmesh`).
    pub island: u32,
    /// Connected component across `!steep` faces (`JaBox`; `u32::MAX` if `steep`).
    pub ja_island: u32,
    /// The door or placeable standing on it, if any (`mark`).
    pub entity: Option<u32>,
    /// Furniture over it, the level's own (`mark`): a table's top, a
    /// console, a prop drawn without a walkmesh. A body cannot stand there,
    /// so routes go round it.
    pub covered: bool,
    /// Steeper than `WALKABLE_NORMAL_Z` and taller than `STEP_RISE`: skipped
    /// by `JaBox`, traversed by `Walkmesh`.
    pub steep: bool,
    /// Smallest 2D distance (mm, capped at `5000`) to a `.wok` boundary edge
    /// or `.pwk` placeable footprint edge.
    pub clearance_mm: u16,
}

/// move_body's step (18 units, metres): a steep face no taller is stepped over.
const STEP_RISE: f32 = STEP_HEIGHT * crate::UNIT;

/// A face narrower than this (metres, seen from above) is a sliver
/// (`Face::sliver`): the width of the column `mark` looks for furniture in.
const SLIVER: f32 = 0.1;

/// A face whose longest edge is longer than this (metres) is looked over
/// for furniture across its area (`Face::spread`), points `SPREAD` apart.
const WIDE: f32 = 2.0;
const SPREAD: f32 = 0.5;
/// The most parts `Face::spread` splits a face's edge into, so a face
/// longer than 64 m is looked over with points further apart. The swoop
/// races' floors have faces up to 4.6 km long. Points half a metre apart
/// made millions of looks for each of them, and the race's module never
/// finished loading.
const SPREAD_PARTS: f32 = 128.0;

/// Where a point is looked for over a footprint (`mark`): a thin column
/// from under the face to a step over it.
const FOOTPRINT: crate::Extents = crate::Extents {
    mins: [-0.05, -0.05, -0.1],
    maxs: [0.05, 0.05, STEP_RISE],
};

/// Where a point is looked for under a placeable's drawn shape (`mark`):
/// a thin column from a hand over the face to a body's height. Low enough
/// for a pot or a heap lower than a step, which the sim does not let a
/// walker step onto; high enough to miss a footprint flat on the floor.
const UNDER_SHAPE: crate::Extents = crate::Extents {
    mins: [-0.05, -0.05, 0.1],
    maxs: [0.05, 0.05, 1.6],
};

/// Shares of a corner's step tried, the whole first (`step_off`).
const ROUND_SHARES: u32 = 8;
/// Shares of the rounding a route is pulled with, the whole first, when
/// rounder corners leave the mesh (`route`).
const PULL_SHARES: u32 = 4;

/// How a navigation link is crossed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum LinkKind {
    /// A jump between two floors (two-way when the reverse direction also
    /// lands within plain jump limits).
    Jump,
    /// A drop from `from` down to `to` only.
    Drop,
}

/// A validated jump or drop link baked into [`NavMesh`] (`NavMesh::add_links`):
/// endpoints snapped onto their face floors (metres), endpoint faces, minimum
/// required running speeds (m/s), and whether both endpoints are valid for
/// [`NavProfile::JaBox`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Link {
    pub kind: LinkKind,
    pub from: Vec3,
    pub to: Vec3,
    pub from_face: u32,
    pub to_face: u32,
    pub min_speed_fwd_mps: f32,
    pub min_speed_rev_mps: Option<f32>,
    pub ja_valid: bool,
}

/// One directed off-mesh transition stored in [`NavMesh`]'s CSR adjacency.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LinkEdge {
    pub link_index: u32,
    pub reverse: bool,
    pub kind: LinkKind,
    pub to_face: u32,
    pub leave: Vec3,
    pub land: Vec3,
    pub min_speed_mps: f32,
    pub ja_valid: bool,
}

/// What off-mesh navigation links a routed character may cross during A*.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LinkCaps {
    pub can_jump: bool,
    pub can_drop: bool,
    pub max_run_mps: f32,
}

impl LinkCaps {
    /// No off-mesh links permitted.
    pub const NONE: LinkCaps = LinkCaps {
        can_jump: false,
        can_drop: false,
        max_run_mps: 0.0,
    };

    /// Drop links only (legless droids, walk-only or stealth actors).
    pub const DROPS_ONLY: LinkCaps = LinkCaps {
        can_jump: false,
        can_drop: true,
        max_run_mps: 0.0,
    };

    /// Drops and jumps up to `max_run_mps` metres per second.
    pub const fn with_run_speed(max_run_mps: f32) -> LinkCaps {
        LinkCaps {
            can_jump: max_run_mps > 0.0,
            can_drop: true,
            max_run_mps,
        }
    }

    pub fn allows_any(&self) -> bool {
        self.can_jump || self.can_drop
    }
}

impl Default for LinkCaps {
    fn default() -> Self {
        Self::NONE
    }
}

/// Whole-millimetre A* cost penalties added when crossing off-mesh links.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LinkPenalties {
    pub drop_penalty_mm: u32,
    pub jump_penalty_mm: u32,
}

impl LinkPenalties {
    pub const DEFAULT: LinkPenalties = LinkPenalties {
        drop_penalty_mm: 1500,
        jump_penalty_mm: 3000,
    };

    pub const NONE: LinkPenalties = LinkPenalties {
        drop_penalty_mm: 0,
        jump_penalty_mm: 0,
    };

    pub fn for_kind(self, kind: LinkKind) -> u32 {
        match kind {
            LinkKind::Drop => self.drop_penalty_mm,
            LinkKind::Jump => self.jump_penalty_mm,
        }
    }
}

impl Default for LinkPenalties {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// The first off-mesh link chosen by A* on a [`PlannedRoute`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlannedLink {
    pub link_index: u32,
    pub reverse: bool,
    pub kind: LinkKind,
    pub leave: Vec3,
    pub land: Vec3,
}

/// A planned route: the funnel-pulled portal corridor from start to goal (or
/// to `next_link.leave` when the route crosses a link), plus the chosen link.
#[derive(Debug, Clone, PartialEq)]
pub struct PlannedRoute {
    pub corners: Vec<Vec3>,
    pub next_link: Option<PlannedLink>,
}

/// How far (metres) under and over a link's endpoint its floor face is looked for.
const LINK_BELOW: f32 = 0.5;
const LINK_ABOVE: f32 = 0.5;

/// See the module documentation.
#[derive(Debug, Clone, PartialEq)]
pub struct NavMesh {
    pub faces: Vec<Face>,
    /// Faces whose extent in x and y touches each grid cell, by cell.
    grid: BTreeMap<(i32, i32), Vec<u32>>,
    /// Portals from shared edges and from seams.
    pub shared: usize,
    pub seams: usize,
    pub islands: usize,
    pub ja_islands: usize,
    /// Walkable faces steeper than move_body walks (kept with `face.steep = true`).
    pub steep: usize,
    /// The body's half-width it was baked for (`JaBox`, metres).
    pub radius: f32,
    /// Circular corner inset for `Walkmesh` (metres).
    pub walk_radius: f32,
    /// The upright faces that cannot be walked on and that stand inside
    /// the floor (`add_obstacles`). A `Walkmesh` route goes round them.
    pub obstacles: Vec<Obstacle>,
    /// Validated jump and drop navigation links (`add_links`).
    pub links: Vec<Link>,
    /// Compact CSR offsets indexed by face (`len == faces.len() + 1` when
    /// `!links.is_empty()`, empty otherwise).
    link_offsets: Vec<u32>,
    /// Directed outgoing [`LinkEdge`] transitions sorted by
    /// `(from_face, link_index, reverse)`.
    link_edges: Vec<LinkEdge>,
}

fn cross_z(a: Vec3, b: Vec3) -> f32 {
    a[0] * b[1] - a[1] * b[0]
}

/// How far `apex` stands from the stretch `(left, right)`, seen from above.
fn off_stretch(apex: Vec3, (left, right): (Vec3, Vec3)) -> f32 {
    let (across, from) = (sub(left, right), sub(apex, right));
    let along = ((across[0] * from[0] + across[1] * from[1])
        / (across[0] * across[0] + across[1] * across[1]).fmax(f32::EPSILON))
    .clamp(0.0, 1.0);
    flat_length(apex, lerp(right, left, along))
}

/// Whether `apex` stands past the gate `(left, right)`: on its far side as
/// it is walked (left on the left), and between its ends seen across it.
fn past(apex: Vec3, (left, right): (Vec3, Vec3)) -> bool {
    let (across, from) = (sub(left, right), sub(apex, right));
    let along = (across[0] * from[0] + across[1] * from[1])
        / (across[0] * across[0] + across[1] * across[1]).fmax(f32::EPSILON);
    cross_z(across, from) < 0.0 && (0.0..=1.0).contains(&along)
}

/// How far (metres) from a portal's end `NavMesh::inside_corner` looks for
/// the floor, in how many looks evenly round it (5.625° apart), how many in
/// a row off the floor make it an inside corner (nominally the floor round
/// it within 191.25°, a way bending round it by 11.25° at most; the looks
/// quantize that to about 186° to 197°: Malak's door frame in the
/// Leviathan's hangar, meeting the wall beyond it at about 190°, has 30 in a
/// row), and how far under or over the end (metres) its floor is, as a
/// stepped end is kept on the mesh (`step_off`).
const INSIDE_REACH: f32 = 0.02;
const INSIDE_LOOKS: usize = 64;
const INSIDE_OFF: usize = 30;
const INSIDE_FLOOR: f32 = 0.5;

/// The distance between two points seen from above.
pub fn flat_length(a: Vec3, b: Vec3) -> f32 {
    let d = sub(a, b);
    (d[0] * d[0] + d[1] * d[1]).sqrt()
}

fn distance(a: Vec3, b: Vec3) -> f32 {
    let d = sub(a, b);
    (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt()
}

fn lerp(a: Vec3, b: Vec3, t: f32) -> Vec3 {
    std::array::from_fn(|axis| a[axis] + (b[axis] - a[axis]) * t)
}

fn key(p: Vec3) -> [i32; 3] {
    p.map(|value| (value / WELD).round_ties_even() as i32)
}

fn cell(x: f32, y: f32) -> (i32, i32) {
    ((x / CELL).floor() as i32, (y / CELL).floor() as i32)
}

impl Portal {
    fn rounded(&self, profile: NavProfile) -> (Vec3, Vec3) {
        match profile {
            NavProfile::JaBox => (self.a_round, self.b_round),
            NavProfile::Walkmesh => (self.a_walk, self.b_walk),
        }
    }
}

impl Face {
    fn profile_island(&self, profile: NavProfile) -> u32 {
        match profile {
            NavProfile::JaBox => self.ja_island,
            NavProfile::Walkmesh => self.island,
        }
    }
}

impl NavMesh {
    /// Approximate heap memory footprint (bytes) of this navigation mesh,
    /// including per-face portal vectors, the spatial grid, obstacles, and
    /// jump/drop links.
    pub fn memory_bytes(&self) -> usize {
        let faces_inline = self.faces.capacity() * std::mem::size_of::<Face>();
        let portals_heap: usize = self
            .faces
            .iter()
            .map(|f| f.portals.capacity() * std::mem::size_of::<Portal>())
            .sum();
        let grid_bytes: usize = self
            .grid
            .values()
            .map(|v| v.capacity() * std::mem::size_of::<u32>() + 48)
            .sum();
        let obstacles_bytes: usize = self.obstacles.capacity() * std::mem::size_of::<Obstacle>()
            + self
                .obstacles
                .iter()
                .map(Obstacle::memory_bytes)
                .sum::<usize>();
        let links_bytes = self.links.capacity() * std::mem::size_of::<Link>()
            + self.link_offsets.capacity() * std::mem::size_of::<u32>()
            + self.link_edges.capacity() * std::mem::size_of::<LinkEdge>();
        faces_inline
            + portals_heap
            + grid_bytes
            + obstacles_bytes
            + links_bytes
            + std::mem::size_of::<NavMesh>()
    }

    /// Bakes the mesh from walkable triangles (world space, metres) for
    /// bodies `radius` metres wide either side (`JaBox`), using
    /// [`DEFAULT_WALK_RADIUS_M`] for [`NavProfile::Walkmesh`].
    pub fn build(triangles: &[[Vec3; 3]], radius: f32) -> NavMesh {
        Self::build_with_walk_radius(triangles, radius, DEFAULT_WALK_RADIUS_M)
    }

    /// Bakes the mesh with `radius` (`JaBox` box half-width, metres) and
    /// `walk_radius` (`Walkmesh` circular corner inset, metres).
    pub fn build_with_walk_radius(
        triangles: &[[Vec3; 3]],
        radius: f32,
        walk_radius: f32,
    ) -> NavMesh {
        Self::build_inner(triangles, radius, walk_radius, true, SEAM_RISE)
    }

    /// As `build_with_walk_radius`, with seams joined up to `seam_rise`
    /// metres apart in height in place of `SEAM_RISE`. A Jedi Academy
    /// level's stairs have no slope between their steps, as KOTOR's
    /// walkmeshes have: two steps meet only as edges along one line, up to
    /// a step's height apart (`player::STEP_HEIGHT`). A mesh built so is
    /// marked with `mark_stepped` and `compute_clearance_stepped`.
    pub fn build_stepped(
        triangles: &[[Vec3; 3]],
        radius: f32,
        walk_radius: f32,
        seam_rise: f32,
    ) -> NavMesh {
        Self::build_inner(triangles, radius, walk_radius, true, seam_rise)
    }

    /// Reference bake dropping `steep` faces identically to baseline `JaBox`,
    /// used by `kjk collision nav` to verify bit-identical `JaBox` routes.
    pub fn build_ja_only(triangles: &[[Vec3; 3]], radius: f32) -> NavMesh {
        Self::build_inner(triangles, radius, DEFAULT_WALK_RADIUS_M, false, SEAM_RISE)
    }

    fn empty_nav(radius: f32, walk_radius: f32) -> NavMesh {
        NavMesh {
            faces: Vec::new(),
            grid: BTreeMap::new(),
            shared: 0,
            seams: 0,
            islands: 0,
            ja_islands: 0,
            steep: 0,
            radius,
            walk_radius,
            obstacles: Vec::new(),
            links: Vec::new(),
            link_offsets: Vec::new(),
            link_edges: Vec::new(),
        }
    }

    fn build_inner(
        triangles: &[[Vec3; 3]],
        radius: f32,
        walk_radius: f32,
        keep_steep: bool,
        seam_rise: f32,
    ) -> NavMesh {
        // Welded vertices, faces wound counter-clockwise seen from above,
        // without the flat and the repeated. `!steep` faces keep exact `0..n_ja`
        // indices so `JaBox` routing and tie-breaking remain bit-identical.
        let mut vertices: BTreeMap<[i32; 3], u32> = BTreeMap::new();
        let mut points: Vec<Vec3> = Vec::new();
        let mut seen = BTreeMap::new();
        let mut ja_faces: Vec<[u32; 3]> = Vec::new();
        let mut steep_faces: Vec<[u32; 3]> = Vec::new();
        let mut steep = 0;
        for (tri_idx, triangle) in triangles.iter().enumerate() {
            if (tri_idx & 255) == 0 && crate::task_budget::is_cancelled() {
                return Self::empty_nav(radius, walk_radius);
            }
            let mut ids = triangle.map(|p| {
                let next = points.len() as u32;
                *vertices.entry(key(p)).or_insert_with(|| {
                    points.push(p);
                    next
                })
            });
            if ids[0] == ids[1] || ids[1] == ids[2] || ids[0] == ids[2] {
                continue;
            }
            let [a, b, c] = ids.map(|id| points[id as usize]);
            let turn = cross_z(sub(b, a), sub(c, a));
            if turn.abs() < 1e-6 {
                continue;
            }
            // Steeper than JA's walkable slope: KOTOR calls it floor, but
            // move_body slides off it.
            let (u, v) = (sub(b, a), sub(c, a));
            let normal = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], turn];
            let length =
                (normal[0] * normal[0] + normal[1] * normal[1] + normal[2] * normal[2]).sqrt();
            // One no taller than a step (debris, a bump in a lair's floor)
            // is walked over as a step: kept, or the floor beyond it is cut
            // off.
            let rise = [a[2], b[2], c[2]].iter().fold(f32::MIN, |m, z| m.fmax(*z))
                - [a[2], b[2], c[2]].iter().fold(f32::MAX, |m, z| m.fmin(*z));
            let is_steep = turn.abs() < WALKABLE_NORMAL_Z * length && rise > STEP_RISE;
            if is_steep {
                steep += 1;
                if !keep_steep {
                    continue;
                }
            }
            if turn < 0.0 {
                ids.swap(1, 2);
            }
            let mut sorted = ids;
            sorted.sort_unstable();
            if seen.insert(sorted, ()).is_none() {
                if is_steep {
                    steep_faces.push(ids);
                } else {
                    ja_faces.push(ids);
                }
            }
        }
        let n_ja = ja_faces.len();
        let make_face = |ids: &[u32; 3], is_steep: bool| {
            let corners = ids.map(|id| points[id as usize]);
            let centre = std::array::from_fn(|axis| {
                (corners[0][axis] + corners[1][axis] + corners[2][axis]) / 3.0
            });
            Face {
                corners,
                centre,
                portals: Vec::new(),
                island: 0,
                ja_island: u32::MAX,
                entity: None,
                covered: false,
                steep: is_steep,
                clearance_mm: MAX_CLEARANCE_MM,
            }
        };
        let mut all_faces: Vec<[u32; 3]> = Vec::with_capacity(n_ja + steep_faces.len());
        all_faces.extend_from_slice(&ja_faces);
        all_faces.extend_from_slice(&steep_faces);
        let mut mesh = NavMesh {
            faces: ja_faces
                .iter()
                .map(|ids| make_face(ids, false))
                .chain(steep_faces.iter().map(|ids| make_face(ids, true)))
                .collect(),
            grid: BTreeMap::new(),
            shared: 0,
            seams: 0,
            islands: 0,
            ja_islands: 0,
            steep,
            radius,
            walk_radius,
            obstacles: Vec::new(),
            links: Vec::new(),
            link_offsets: Vec::new(),
            link_edges: Vec::new(),
        };
        // Pass 1: `!steep` shared edges, seams, and `ja_walls` in exact baseline order.
        let mut ja_edges: BTreeMap<(u32, u32), Vec<Edge>> = BTreeMap::new();
        for (face, ids) in ja_faces.iter().enumerate() {
            for side in 0..3 {
                let (a, b) = (ids[side], ids[(side + 1) % 3]);
                ja_edges.entry((a.min(b), a.max(b))).or_default().push((
                    face as u32,
                    points[a as usize],
                    points[b as usize],
                ));
            }
        }
        let mut ja_boundary = Vec::new();
        for sharing in ja_edges.values() {
            if let [only] = sharing.as_slice() {
                ja_boundary.push(*only);
                continue;
            }
            for (at, &(one, a, b)) in sharing.iter().enumerate() {
                for &(other, ..) in &sharing[at + 1..] {
                    mesh.link(one, other, a, b);
                    mesh.shared += 1;
                }
            }
        }
        let ja_stitched = mesh.stitch(&ja_boundary, seam_rise);
        let ja_walls = unjoined(&ja_boundary, &ja_stitched);

        // Pass 2: add portals involving `steep` faces (`>= n_ja`) and compute `walk_walls`.
        let mut all_edges: BTreeMap<(u32, u32), Vec<Edge>> = BTreeMap::new();
        for (face, ids) in all_faces.iter().enumerate() {
            for side in 0..3 {
                let (a, b) = (ids[side], ids[(side + 1) % 3]);
                all_edges.entry((a.min(b), a.max(b))).or_default().push((
                    face as u32,
                    points[a as usize],
                    points[b as usize],
                ));
            }
        }
        let mut walk_boundary = Vec::new();
        for sharing in all_edges.values() {
            if let [only] = sharing.as_slice() {
                walk_boundary.push(*only);
                continue;
            }
            for (at, &(one, a, b)) in sharing.iter().enumerate() {
                for &(other, ..) in &sharing[at + 1..] {
                    if one as usize >= n_ja || other as usize >= n_ja {
                        mesh.link(one, other, a, b);
                        mesh.shared += 1;
                    }
                }
            }
        }
        let (walk_stitched, walk_joins) = seams(&walk_boundary, seam_rise);
        for (face, theirs, from, to) in walk_joins {
            if !mesh.has_portal_stretch(face, theirs, from, to) {
                mesh.link(face, theirs, from, to);
            }
        }
        mesh.seams = walk_stitched.iter().filter(|seamed| **seamed).count();

        mesh.index();
        mesh.step_off_ja(&ja_walls, seam_rise);
        mesh.ja_islands = mesh.label_ja();
        mesh.islands = mesh.label();
        mesh.compute_clearance_stepped(&|_| false, seam_rise);
        mesh
    }

    /// Links two faces through the stretch `a`–`b` (as `one` winds it; the
    /// other, beside it, winds it the other way), each way.
    fn link(&mut self, one: u32, other: u32, a: Vec3, b: Vec3) {
        self.faces[one as usize].portals.push(Portal {
            to: other,
            a,
            b,
            a_round: a,
            b_round: b,
            a_walk: a,
            b_walk: b,
        });
        self.faces[other as usize].portals.push(Portal {
            to: one,
            a: b,
            b: a,
            a_round: b,
            b_round: a,
            a_walk: b,
            b_walk: a,
        });
    }

    fn has_portal_stretch(&self, one: u32, other: u32, a: Vec3, b: Vec3) -> bool {
        self.faces[one as usize]
            .portals
            .iter()
            .any(|p| p.to == other && flat_length(p.a, a) <= WELD && flat_length(p.b, b) <= WELD)
    }

    /// Computes stepped portal corners for a profile (`JaBox` uses axis-aligned
    /// box reach `radius * (|nx| + |ny|)`; `Walkmesh` uses circular `walk_radius`).
    fn compute_rounds(
        &self,
        walls: &[Edge],
        profile: NavProfile,
        is_placeable: &dyn Fn(u32) -> bool,
        seam_rise: f32,
    ) -> Vec<Vec<(Vec3, Vec3)>> {
        let reach = |n: Vec3| match profile {
            NavProfile::JaBox => self.radius * (n[0].abs() + n[1].abs()),
            NavProfile::Walkmesh => self.walk_radius,
        };
        let mut normals: BTreeMap<[i32; 3], Vec<Vec3>> = BTreeMap::new();
        for &(_, a, b) in walls {
            let d = sub(b, a);
            let length = (d[0] * d[0] + d[1] * d[1]).sqrt();
            if length < 1e-6 {
                continue;
            }
            // A face winds counter-clockwise: its inside is on the left.
            let inward = [-d[1] / length, d[0] / length, 0.0];
            for end in [a, b] {
                normals.entry(key(end)).or_default().push(inward);
            }
        }
        let outs: BTreeMap<[i32; 3], Vec3> = normals
            .into_iter()
            .filter_map(|(at, normals)| {
                let sum = normals
                    .iter()
                    .fold([0.0; 3], |sum, n| [sum[0] + n[0], sum[1] + n[1], 0.0]);
                let length = (sum[0] * sum[0] + sum[1] * sum[1]).sqrt();
                if length < 1e-6 {
                    return None;
                }
                let way = [sum[0] / length, sum[1] / length, 0.0];
                let step = normals
                    .iter()
                    .map(|n| reach(*n) / (way[0] * n[0] + way[1] * n[1]).fmax(0.3))
                    .fold(0.0f32, fmax);
                Some((at, [way[0] * step, way[1] * step, 0.0]))
            })
            .collect();
        let farthest = match profile {
            NavProfile::JaBox => self.radius * std::f32::consts::SQRT_2,
            NavProfile::Walkmesh => self.walk_radius,
        };
        let mut near: BTreeMap<(i32, i32), Vec<usize>> = BTreeMap::new();
        for (at, &(_, a, b)) in walls.iter().enumerate() {
            let (low, high) = (
                cell(a[0].fmin(b[0]) - farthest, a[1].fmin(b[1]) - farthest),
                cell(a[0].fmax(b[0]) + farthest, a[1].fmax(b[1]) + farthest),
            );
            for x in low.0..=high.0 {
                for y in low.1..=high.1 {
                    near.entry((x, y)).or_default().push(at);
                }
            }
        }
        let off_wall = |p: Vec3| -> Option<(f32, Vec3)> {
            near.get(&cell(p[0], p[1]))?
                .iter()
                .filter_map(|&at| {
                    let (_, a, b) = walls[at];
                    let d = sub(b, a);
                    let length = d[0] * d[0] + d[1] * d[1];
                    let t = if length < 1e-12 {
                        0.0
                    } else {
                        (((p[0] - a[0]) * d[0] + (p[1] - a[1]) * d[1]) / length).clamp(0.0, 1.0)
                    };
                    let q = lerp(a, b, t);
                    let away = sub(p, q);
                    let gap = (away[0] * away[0] + away[1] * away[1]).sqrt();
                    let way = [away[0] / gap, away[1] / gap, 0.0];
                    let clear = reach(way);
                    (gap < clear && gap > 1e-4 && away[2].abs() <= seam_rise)
                        .then(|| (gap, [way[0] * (clear - gap), way[1] * (clear - gap), 0.0]))
                })
                .min_by(|x, y| x.0.total_cmp(&y.0))
        };
        let round = |p: Vec3| {
            let out = match outs.get(&key(p)) {
                Some(out) => *out,
                None => match off_wall(p) {
                    Some((_, out)) => out,
                    None => return p,
                },
            };
            (1..=ROUND_SHARES)
                .rev()
                .map(|share| share as f32 / ROUND_SHARES as f32)
                .map(|share| [p[0] + out[0] * share, p[1] + out[1] * share, p[2]])
                .find(|q| {
                    self.locate_profile(*q, 0.5, 0.5, profile).is_some_and(|f| {
                        profile == NavProfile::JaBox
                            || self.faces[f as usize]
                                .entity
                                .is_none_or(|e| !is_placeable(e))
                    })
                })
                .unwrap_or(p)
        };
        self.faces
            .iter()
            .map(|face| {
                face.portals
                    .iter()
                    .map(|portal| (round(portal.a), round(portal.b)))
                    .collect()
            })
            .collect()
    }

    fn step_off_ja(&mut self, walls: &[Edge], seam_rise: f32) {
        let rounds = self.compute_rounds(walls, NavProfile::JaBox, &|_| false, seam_rise);
        for (face, rounds) in self.faces.iter_mut().zip(rounds) {
            for (portal, (a, b)) in face.portals.iter_mut().zip(rounds) {
                (portal.a_round, portal.b_round) = (a, b);
            }
        }
    }

    fn step_off_walk(
        &mut self,
        walls: &[Edge],
        is_placeable: &dyn Fn(u32) -> bool,
        seam_rise: f32,
    ) {
        let rounds = self.compute_rounds(walls, NavProfile::Walkmesh, is_placeable, seam_rise);
        for (face, rounds) in self.faces.iter_mut().zip(rounds) {
            for (portal, (a, b)) in face.portals.iter_mut().zip(rounds) {
                (portal.a_walk, portal.b_walk) = (a, b);
            }
        }
    }

    /// Joins boundary edges that lie along each other (seams between
    /// rooms), over the stretch they share: which of them joined.
    fn stitch(&mut self, boundary: &[Edge], seam_rise: f32) -> Vec<bool> {
        let (stitched, joins) = seams(boundary, seam_rise);
        for (face, theirs, from, to) in joins {
            self.link(face, theirs, from, to);
        }
        stitched
    }

    /// The walls `build` stepped the portals' ends off: the edges no other
    /// face shares, less those a seam joins to another room's floor.
    /// `seam_rise` is the height the mesh was built with (`build_stepped`),
    /// so the same seams are found.
    fn baked_walls_filtered(&self, ja_only: bool, seam_rise: f32) -> Vec<Edge> {
        let mut edges: BTreeMap<([i32; 3], [i32; 3]), Vec<Edge>> = BTreeMap::new();
        for (at, face) in self.faces.iter().enumerate() {
            if ja_only && face.steep {
                continue;
            }
            for side in 0..3 {
                let (a, b) = (face.corners[side], face.corners[(side + 1) % 3]);
                let (one, other) = (key(a), key(b));
                let edge = (at as u32, a, b);
                edges
                    .entry((one.min(other), one.max(other)))
                    .or_default()
                    .push(edge);
            }
        }
        let boundary: Vec<Edge> = (edges.into_values())
            .filter_map(|sharing| match sharing.as_slice() {
                [only] => Some(*only),
                _ => None,
            })
            .collect();
        unjoined(&boundary, &seams(&boundary, seam_rise).0)
    }

    fn index(&mut self) {
        for (at, face) in self.faces.iter().enumerate() {
            let xs = face.corners.map(|p| p[0]);
            let ys = face.corners.map(|p| p[1]);
            let low = cell(xs[0].fmin(xs[1]).fmin(xs[2]), ys[0].fmin(ys[1]).fmin(ys[2]));
            let high = cell(xs[0].fmax(xs[1]).fmax(xs[2]), ys[0].fmax(ys[1]).fmax(ys[2]));
            for x in low.0..=high.0 {
                for y in low.1..=high.1 {
                    self.grid.entry((x, y)).or_default().push(at as u32);
                }
            }
        }
    }

    /// Tags each face a body standing on it would be inside an entity of
    /// `level` in its state 0 (a door closed, a placeable in place) or under
    /// room furniture (`covered`).
    pub fn mark(&mut self, level: &crate::Level) -> usize {
        self.mark_stepped(level, SEAM_RISE)
    }

    /// As `mark`, for a mesh that `build_stepped` made with `seam_rise`.
    /// Where `mark` shuts a portal, it finds the mesh's walls again and
    /// steps the portals' ends off them. The walls are the edges no seam
    /// joins, so the seams must be found with the height the mesh was
    /// built with. With `SEAM_RISE`, the steps of a Jedi Academy stair
    /// would count as walls.
    ///
    /// The edges that `bridge` joined count as walls for `JaBox` here, as
    /// they did when the mesh was built.
    pub fn mark_stepped(&mut self, level: &crate::Level, seam_rise: f32) -> usize {
        const SHAPE: crate::Contents = crate::Contents::SHAPE;
        let extents = crate::Extents {
            mins: [-self.radius, -self.radius, 0.45],
            maxs: [self.radius, self.radius, 1.6],
        };
        let column = crate::Extents {
            mins: [-SLIVER / 2.0, -SLIVER / 2.0, 0.5],
            maxs: [SLIVER / 2.0, SLIVER / 2.0, 1.6],
        };
        let boxes = [&extents, &FOOTPRINT, &UNDER_SHAPE];
        let across = (boxes.iter())
            .flat_map(|b| [b.mins[0], b.mins[1], b.maxs[0], b.maxs[1]])
            .fold(0.0_f32, |far, side: f32| far.fmax(side.abs()));
        let below = (boxes.iter()).fold(0.0_f32, |far, b| far.fmax(-b.mins[2]));
        let above = (boxes.iter()).fold(0.0_f32, |far, b| far.fmax(b.maxs[2]));
        let mark_face = |face: &mut Face| {
            let points = [
                face.centre,
                lerp(face.centre, face.corners[0], 1.0 / 3.0),
                lerp(face.centre, face.corners[1], 1.0 / 3.0),
                lerp(face.centre, face.corners[2], 1.0 / 3.0),
            ];
            let (mut low, mut high) = ([f32::MAX; 3], [f32::MIN; 3]);
            for point in &points {
                for axis in 0..3 {
                    low[axis] = low[axis].fmin(point[axis]);
                    high[axis] = high[axis].fmax(point[axis]);
                }
            }
            let entities = level.entities_near(
                [low[0] - across, low[1] - across, low[2] - below],
                [high[0] + across, high[1] + across, high[2] + above],
            );
            face.entity = entities.iter().copied().find(|&entity| {
                points.iter().any(|&at| {
                    level.entity_overlaps_but(
                        entity,
                        0,
                        at,
                        &extents,
                        crate::Contents::SOLID,
                        SHAPE,
                    )
                }) || points
                    .iter()
                    .filter(|&&at| {
                        level.entity_overlaps_but(
                            entity,
                            0,
                            at,
                            &FOOTPRINT,
                            crate::Contents::NONWALK,
                            SHAPE,
                        )
                    })
                    .count()
                    >= 3
                    || points
                        .iter()
                        .filter(|&&at| {
                            level.entity_overlaps(
                                entity,
                                0,
                                at,
                                &UNDER_SHAPE,
                                crate::Contents::NONWALK,
                            )
                        })
                        .count()
                        >= 3
            });
            let samples = if face.longest() > WIDE {
                face.spread()
            } else {
                points.to_vec()
            };
            let under = samples
                .iter()
                .filter(|&&at| level.level_overlaps(at, &column, false, crate::Contents::SOLID))
                .count();
            face.covered = face.entity.is_none() && under * 4 >= samples.len() * 3;
        };
        if self.faces.len() >= 128 {
            let default_workers = std::thread::available_parallelism()
                .map(std::num::NonZeroUsize::get)
                .unwrap_or(4)
                .min(12);
            let (workers, _permits) = rules::task_budget::acquire_workers(default_workers);
            if workers > 1 {
                let chunk_size = (self.faces.len() / workers).max(64);
                let inherited = rules::task_budget::current();
                std::thread::scope(|scope| {
                    for chunk in self.faces.chunks_mut(chunk_size) {
                        let inherited = inherited.clone();
                        scope.spawn(move || {
                            let _guard = inherited
                                .as_ref()
                                .map(rules::task_budget::TaskBudget::enter);
                            for face in chunk {
                                if rules::task_budget::is_cancelled() {
                                    return;
                                }
                                mark_face(face);
                            }
                        });
                    }
                });
            } else {
                for face in &mut self.faces {
                    if rules::task_budget::is_cancelled() {
                        return 0;
                    }
                    mark_face(face);
                }
            }
        } else {
            for face in &mut self.faces {
                if rules::task_budget::is_cancelled() {
                    return 0;
                }
                mark_face(face);
            }
        }
        if rules::task_budget::is_cancelled() {
            return 0;
        }
        let slivers: Vec<bool> = self.faces.iter().map(Face::sliver).collect();
        let open: Vec<bool> = self
            .faces
            .iter()
            .zip(&slivers)
            .map(|(face, sliver)| !face.steep && !sliver && !face.covered)
            .collect();
        for (face, sliver) in self.faces.iter_mut().zip(&slivers) {
            if *sliver && face.covered {
                let joined = face
                    .portals
                    .iter()
                    .filter(|portal| open[portal.to as usize])
                    .count();
                face.covered = joined < 2;
            }
        }
        let mut blocked = std::collections::BTreeSet::new();
        let mut ja_blocked = false;
        for (a, face) in self.faces.iter().enumerate() {
            for portal in &face.portals {
                let b = portal.to as usize;
                if a < b && !self.portal_open(level, a, portal) {
                    blocked.insert((a, b));
                    if !face.steep && !self.faces[b].steep {
                        ja_blocked = true;
                    }
                }
            }
        }
        if !blocked.is_empty() {
            let steep_flags: Vec<bool> = self.faces.iter().map(|f| f.steep).collect();
            let mut ja_walls = if ja_blocked {
                self.baked_walls_filtered(true, seam_rise)
            } else {
                Vec::new()
            };
            for (a, face) in self.faces.iter_mut().enumerate() {
                face.portals.retain(|portal| {
                    let b = portal.to as usize;
                    let open = !blocked.contains(&(a.min(b), a.max(b)));
                    if !open && ja_blocked && !steep_flags[a] && !steep_flags[b] {
                        ja_walls.push((a as u32, portal.a, portal.b));
                    }
                    open
                });
            }
            if ja_blocked {
                self.step_off_ja(&ja_walls, seam_rise);
                self.ja_islands = self.label_ja();
            }
            self.islands = self.label();
        }
        self.compute_clearance_stepped(&|_| false, seam_rise);
        self.faces
            .iter()
            .filter(|face| !face.steep && (face.entity.is_some() || face.covered))
            .count()
    }

    /// Computes [`Face::clearance_mm`] (smallest 2D distance in mm, capped at
    /// [`MAX_CLEARANCE_MM`], sampled at `face.centre` and open-portal edge
    /// midpoints) to `.wok` boundary wall segments and `.pwk` `Placeable`
    /// footprint outline edges (`is_placeable`), and steps `(a_walk, b_walk)`
    /// portal corners off those same walls by `walk_radius`. Door faces are
    /// excluded because doors open.
    pub fn compute_clearance(&mut self, is_placeable: &dyn Fn(u32) -> bool) {
        self.compute_clearance_stepped(is_placeable, SEAM_RISE);
    }

    /// As `compute_clearance`, for a mesh that `build_stepped` made with
    /// `seam_rise`.
    pub fn compute_clearance_stepped(
        &mut self,
        is_placeable: &dyn Fn(u32) -> bool,
        seam_rise: f32,
    ) {
        let mut wall_segs: Vec<Edge> = Vec::new();
        for (face_idx, face) in self.faces.iter().enumerate() {
            if (face_idx & 255) == 0 && crate::task_budget::is_cancelled() {
                return;
            }
            let own_pl = face.entity.filter(|&e| is_placeable(e));
            for side in 0..3 {
                let (a, b) = (face.corners[side], face.corners[(side + 1) % 3]);
                let len = flat_length(a, b);
                if len < 1e-4 {
                    continue;
                }
                let ab = sub(b, a);
                let mut covered_spans: Vec<(f32, f32)> = Vec::new();
                for p in &face.portals {
                    let ap_a = sub(p.a, a);
                    let ap_b = sub(p.b, a);
                    let off_a = cross_z(ab, ap_a).abs() / len;
                    let off_b = cross_z(ab, ap_b).abs() / len;
                    if off_a <= SEAM_OFF && off_b <= SEAM_OFF {
                        let ta = ((ab[0] * ap_a[0] + ab[1] * ap_a[1]) / len).clamp(0.0, len);
                        let tb = ((ab[0] * ap_b[0] + ab[1] * ap_b[1]) / len).clamp(0.0, len);
                        if (tb - ta).abs() > 1e-4 {
                            covered_spans.push((ta.fmin(tb), ta.fmax(tb)));
                        }
                        let other_pl = self.faces[p.to as usize]
                            .entity
                            .filter(|&e| is_placeable(e));
                        if own_pl.is_none() && other_pl.is_some() {
                            wall_segs.push((face_idx as u32, p.a, p.b));
                        }
                    }
                }
                if own_pl.is_some() {
                    continue;
                }
                covered_spans.sort_by(|x, y| x.0.total_cmp(&y.0));
                let mut cursor = 0.0f32;
                for (lo, hi) in covered_spans {
                    if lo > cursor + 1e-3 {
                        wall_segs.push((
                            face_idx as u32,
                            lerp(a, b, cursor / len),
                            lerp(a, b, lo / len),
                        ));
                    }
                    cursor = cursor.fmax(hi);
                }
                if len > cursor + 1e-3 {
                    wall_segs.push((face_idx as u32, lerp(a, b, cursor / len), b));
                }
            }
        }
        self.step_off_walk(&wall_segs, is_placeable, seam_rise);

        let max_m = f32::from(MAX_CLEARANCE_MM) / 1000.0;
        let mut wall_grid: BTreeMap<(i32, i32), Vec<usize>> = BTreeMap::new();
        for (idx, &(_, a, b)) in wall_segs.iter().enumerate() {
            let low = cell(a[0].fmin(b[0]), a[1].fmin(b[1]));
            let high = cell(a[0].fmax(b[0]), a[1].fmax(b[1]));
            for x in low.0..=high.0 {
                for y in low.1..=high.1 {
                    wall_grid.entry((x, y)).or_default().push(idx);
                }
            }
        }

        let dist_to_walls_mm = |p: Vec3| -> u16 {
            let mut best = max_m;
            let low = cell(p[0] - max_m, p[1] - max_m);
            let high = cell(p[0] + max_m, p[1] + max_m);
            for cx in low.0..=high.0 {
                for cy in low.1..=high.1 {
                    let Some(list) = wall_grid.get(&(cx, cy)) else {
                        continue;
                    };
                    for &idx in list {
                        let (_, a, b) = wall_segs[idx];
                        let d = sub(b, a);
                        let len_sq = d[0] * d[0] + d[1] * d[1];
                        let t = if len_sq < 1e-12 {
                            0.0
                        } else {
                            (((p[0] - a[0]) * d[0] + (p[1] - a[1]) * d[1]) / len_sq).clamp(0.0, 1.0)
                        };
                        let q = lerp(a, b, t);
                        if (p[2] - q[2]).abs() > 2.0 {
                            continue;
                        }
                        let gap = flat_length(p, q);
                        if gap < best {
                            best = gap;
                        }
                    }
                }
            }
            (best * 1000.0)
                .round_ties_even()
                .clamp(0.0, f32::from(MAX_CLEARANCE_MM)) as u16
        };

        let clearances: Vec<u16> = self
            .faces
            .iter()
            .enumerate()
            .map(|(face_idx, face)| {
                if (face_idx & 127) == 0 && crate::task_budget::is_cancelled() {
                    return 0;
                }
                let own_pl = face.entity.filter(|&e| is_placeable(e));
                if own_pl.is_some() {
                    return 0;
                }
                let mut best = dist_to_walls_mm(face.centre);
                for p in &face.portals {
                    let other_pl = self.faces[p.to as usize]
                        .entity
                        .filter(|&e| is_placeable(e));
                    if other_pl.is_none() {
                        best = best.min(dist_to_walls_mm(lerp(p.a, p.b, 0.5)));
                    }
                }
                best
            })
            .collect();
        for (face, c) in self.faces.iter_mut().zip(clearances) {
            face.clearance_mm = c;
        }
    }

    /// Joins islands where the mesh's faces meet without sharing an edge,
    /// as a Jedi Academy level's floors do. KOTOR's walkmeshes never need
    /// it. Only edges that lead to no other face are looked at, and only
    /// pairs of different islands. Two ways are joined:
    ///
    /// - **Side by side.** An edge of each lies along the other, at most
    ///   `across` metres apart seen from above and `rise` metres apart in
    ///   height, along at least a body's width: a narrow trim or groove
    ///   between two floors left no floor of its own.
    /// - **Resting on a face** (`resting`). An edge lies over another
    ///   face, at most `rise` above or below it, along at least a body's
    ///   width. The level's compiler does not cut a floor where a detail
    ///   brush, such as a stair, stands on it, so the stair's lowest edge
    ///   lies on the floor, and the floor runs on under it.
    ///
    /// Each join is made only where a standing body steps from one to the
    /// other in `level` (`stepped_over`). Gives how many it joined, and
    /// numbers the islands anew.
    ///
    /// The floors joined are the `JaBox` floor: a steep face has no edge
    /// here, and a portal to one does not cover an edge. The islands told
    /// apart are the `JaBox` islands. A join is a portal of both profiles.
    pub fn bridge(&mut self, level: &crate::Level, across: f32, rise: f32) -> usize {
        // The mesh's edges: a face's edge that portals to faces on its
        // other side cover less than half of. A level drawn with two faces
        // over one place (a step's tread and a slope over it) shares their
        // edges between faces on the same side, which leaves the edge open.
        let on = |a: Vec3, b: Vec3, p: Vec3| {
            let length = flat_length(a, b).fmax(1e-6);
            cross_z(sub(b, a), sub(p, a)).abs() / length < 0.01
        };
        let mut edges: Vec<Edge> = Vec::new();
        for (index, face) in self.faces.iter().enumerate() {
            if face.steep {
                continue;
            }
            for side in 0..3 {
                let (a, b) = (face.corners[side], face.corners[(side + 1) % 3]);
                let length = flat_length(a, b);
                if length < 2.0 * self.radius {
                    continue;
                }
                let own_side = cross_z(sub(b, a), sub(face.centre, a));
                let covered: f32 = (face.portals.iter())
                    .filter(|portal| !self.faces[portal.to as usize].steep)
                    .filter(|portal| on(a, b, portal.a) && on(a, b, portal.b))
                    .filter(|portal| {
                        let theirs =
                            cross_z(sub(b, a), sub(self.faces[portal.to as usize].centre, a));
                        theirs * own_side < 0.0
                    })
                    .map(|portal| flat_length(portal.a, portal.b))
                    .sum();
                if covered < length / 2.0 {
                    edges.push((index as u32, a, b));
                }
            }
        }
        let low = |edge: &Edge| edge.1[0].fmin(edge.2[0]);
        edges.sort_by(|x, y| low(x).total_cmp(&low(y)).then(x.0.cmp(&y.0)));
        let mut joined = 0;
        for at in 0..edges.len() {
            let (one, a, b) = edges[at];
            let reach = a[0].fmax(b[0]) + across;
            for &(other, c, d) in &edges[at + 1..] {
                if low(&(other, c, d)) > reach {
                    break;
                }
                if self.faces[one as usize].ja_island == self.faces[other as usize].ja_island {
                    continue;
                }
                let Some((from, to, onto)) = alongside((a, b), (c, d), across, rise, self.radius)
                else {
                    continue;
                };
                // A body crosses at the middle of the stretch the edges
                // share.
                let middle = lerp(from, to, 0.5);
                let there = onto(middle);
                if !stepped_over(level, middle, there, self.radius, rise) {
                    continue;
                }
                self.link(one, other, from, to);
                joined += 1;
            }
        }
        joined += self.resting(level, &edges, rise);
        if joined > 0 {
            self.ja_islands = self.label_ja();
            self.islands = self.label();
        }
        joined
    }

    /// The second way of `bridge`: each of `edges` that lies over a face of
    /// another island, at most `rise` above or below it at points along it,
    /// joined to that face along the stretch that does. The stretch must be
    /// a body's width long, and a body must step across it from the edge's
    /// face onto the other.
    fn resting(&mut self, level: &crate::Level, edges: &[Edge], rise: f32) -> usize {
        // How high the face is at a point seen from above, where the point
        // lies over it.
        let height_on = |face: &Face, p: Vec3| -> Option<f32> {
            let [a, b, c] = face.corners;
            let area = cross_z(sub(b, a), sub(c, a));
            if area.abs() < 1e-9 {
                return None;
            }
            let u = cross_z(sub(c, b), sub(p, b)) / area;
            let v = cross_z(sub(a, c), sub(p, c)) / area;
            let w = 1.0 - u - v;
            let margin = -1e-4;
            (u >= margin && v >= margin && w >= margin).then(|| u * a[2] + v * b[2] + w * c[2])
        };
        const SAMPLES: usize = 16;
        let mut joins: Vec<(u32, u32, Vec3, Vec3)> = Vec::new();
        for &(own, a, b) in edges {
            let island = self.faces[own as usize].ja_island;
            // The faces near the edge, of other islands.
            let (low, high) = (
                cell(a[0].fmin(b[0]), a[1].fmin(b[1])),
                cell(a[0].fmax(b[0]), a[1].fmax(b[1])),
            );
            let mut near: Vec<u32> = Vec::new();
            for x in low.0..=high.0 {
                for y in low.1..=high.1 {
                    for &face in self.grid.get(&(x, y)).into_iter().flatten() {
                        let other = &self.faces[face as usize];
                        if !other.steep && other.ja_island != island && !near.contains(&face) {
                            near.push(face);
                        }
                    }
                }
            }
            for other in near {
                let face = &self.faces[other as usize];
                // The share of the edge, from its start, that lies over the
                // face within `rise`.
                let over: Vec<f32> = (0..=SAMPLES)
                    .map(|step| step as f32 / SAMPLES as f32)
                    .filter(|&t| {
                        let p = lerp(a, b, t);
                        height_on(face, p).is_some_and(|z| (z - p[2]).abs() <= rise)
                    })
                    .collect();
                let (Some(&first), Some(&last)) = (over.first(), over.last()) else {
                    continue;
                };
                let (from, to) = (lerp(a, b, first), lerp(a, b, last));
                if flat_length(from, to) < 2.0 * self.radius {
                    continue;
                }
                // A body steps from the edge's face, across the middle of
                // the stretch, onto the other face beyond.
                let middle = lerp(from, to, 0.5);
                let own_centre = self.faces[own as usize].centre;
                let (x, y) = (middle[0] - own_centre[0], middle[1] - own_centre[1]);
                let length = (x * x + y * y).sqrt().fmax(1e-6);
                let reach = self.radius + 0.1;
                let inside = [
                    middle[0] - x / length * reach,
                    middle[1] - y / length * reach,
                    middle[2],
                ];
                let mut beyond = [
                    middle[0] + x / length * reach,
                    middle[1] + y / length * reach,
                    0.0,
                ];
                let Some(z) = height_on(face, beyond) else {
                    continue;
                };
                beyond[2] = z;
                if !stepped_over(level, inside, beyond, self.radius, rise) {
                    continue;
                }
                joins.push((own, other, from, to));
            }
        }
        let count = joins.len();
        for (own, other, from, to) in joins {
            self.link(own, other, from, to);
        }
        count
    }

    /// Whether any sample across `portal` on face `from` passes world-only
    /// `Contents::SOLID` geometry at torso height (`0.55..1.45` m, ignoring
    /// door and placeable entities). Completely wall-blocked doorway edges
    /// (such as Relighting TSL's 0.77 m false `101PERt.wok` edge beside the
    /// Peragus brig door) return false so they are pruned before routing.
    fn portal_open(&self, level: &crate::Level, from: usize, portal: &Portal) -> bool {
        let to = portal.to as usize;
        let d = sub(portal.b, portal.a);
        let len_xy = (d[0] * d[0] + d[1] * d[1]).sqrt();
        if len_xy < 1e-4 {
            return true;
        }
        let mut perp = [-d[1] / len_xy, d[0] / len_xy];
        let to_b = sub(self.faces[to].centre, self.faces[from].centre);
        if to_b[0] * perp[0] + to_b[1] * perp[1] < 0.0 {
            perp = [-perp[0], -perp[1]];
        }
        let reach_side = |face: usize, sign: f32, pt: Vec3| -> f32 {
            let delta = sub(self.faces[face].centre, pt);
            let proj = (delta[0] * perp[0] + delta[1] * perp[1]) * sign;
            (proj * 0.5).clamp(0.06, 0.25)
        };
        const TORSO: crate::Extents = crate::Extents {
            mins: [-0.10, -0.10, 0.55],
            maxs: [0.10, 0.10, 1.45],
        };
        const SAMPLES: [f32; 5] = [0.15, 0.325, 0.5, 0.675, 0.85];
        SAMPLES.iter().any(|&t| {
            let pt = lerp(portal.a, portal.b, t);
            let d_a = reach_side(from, -1.0, pt);
            let d_b = reach_side(to, 1.0, pt);
            let start = [pt[0] - perp[0] * d_a, pt[1] - perp[1] * d_a, pt[2]];
            let end = [pt[0] + perp[0] * d_b, pt[1] + perp[1] * d_b, pt[2]];
            level.level_passes(
                (start, end),
                (&TORSO, true),
                crate::Contents::SOLID,
                &|_| false,
            )
        })
    }

    /// Numbers the all-face islands (`Walkmesh`); how many.
    fn label(&mut self) -> usize {
        let mut island = vec![u32::MAX; self.faces.len()];
        let mut count = 0;
        for start in 0..self.faces.len() {
            if island[start] != u32::MAX {
                continue;
            }
            let mut stack = vec![start];
            island[start] = count;
            while let Some(face) = stack.pop() {
                for portal in &self.faces[face].portals {
                    let to = portal.to as usize;
                    if island[to] == u32::MAX {
                        island[to] = count;
                        stack.push(to);
                    }
                }
            }
            count += 1;
        }
        for (face, island) in self.faces.iter_mut().zip(island) {
            face.island = island;
        }
        count as usize
    }

    /// Numbers the `!steep` islands (`JaBox`); how many.
    fn label_ja(&mut self) -> usize {
        let mut island = vec![u32::MAX; self.faces.len()];
        let mut count = 0;
        for start in 0..self.faces.len() {
            if self.faces[start].steep || island[start] != u32::MAX {
                continue;
            }
            let mut stack = vec![start];
            island[start] = count;
            while let Some(face) = stack.pop() {
                for portal in &self.faces[face].portals {
                    let to = portal.to as usize;
                    if !self.faces[to].steep && island[to] == u32::MAX {
                        island[to] = count;
                        stack.push(to);
                    }
                }
            }
            count += 1;
        }
        for (face, island) in self.faces.iter_mut().zip(island) {
            face.ja_island = island;
        }
        count as usize
    }

    /// The face under `point` (metres) for [`NavProfile::JaBox`].
    pub fn locate(&self, point: Vec3, below: f32, above: f32) -> Option<u32> {
        self.locate_profile(point, below, above, NavProfile::JaBox)
    }

    /// The face under `point` (metres) for `profile`.
    pub fn locate_profile(
        &self,
        point: Vec3,
        below: f32,
        above: f32,
        profile: NavProfile,
    ) -> Option<u32> {
        let near = self.grid.get(&cell(point[0], point[1]))?;
        near.iter()
            .filter(|&&face| profile == NavProfile::Walkmesh || !self.faces[face as usize].steep)
            .filter_map(|&face| {
                let z = self.faces[face as usize].height_at(point)?;
                let rise = z - point[2];
                (rise <= above && -rise <= below).then_some((rise.abs(), face))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)))
            .map(|(_, face)| face)
    }

    /// The middle of the face nearest `point` (`JaBox`).
    pub fn nearest(&self, point: Vec3, below: f32, above: f32, reach: f32) -> Option<Vec3> {
        self.nearest_profile(point, below, above, reach, NavProfile::JaBox)
    }

    /// The middle of the face nearest `point` for `profile`.
    pub fn nearest_profile(
        &self,
        point: Vec3,
        below: f32,
        above: f32,
        reach: f32,
        profile: NavProfile,
    ) -> Option<Vec3> {
        self.faces
            .iter()
            .filter(|face| match profile {
                NavProfile::JaBox => !face.steep && !face.covered,
                NavProfile::Walkmesh => true,
            })
            .filter(|face| {
                let rise = face.centre[2] - point[2];
                rise <= above && -rise <= below
            })
            .map(|face| (flat_length(face.centre, point), face.centre))
            .filter(|(d, _)| *d <= reach)
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, centre)| centre)
    }

    /// The point of the mesh nearest `point` (`JaBox`).
    pub fn nearest_point(
        &self,
        point: Vec3,
        (below, above): (f32, f32),
        reach: f32,
        island: Option<u32>,
    ) -> Option<Vec3> {
        self.nearest_point_profile(point, (below, above), reach, island, NavProfile::JaBox)
    }

    /// The point of the mesh nearest `point` for `profile`.
    pub fn nearest_point_profile(
        &self,
        point: Vec3,
        (below, above): (f32, f32),
        reach: f32,
        island: Option<u32>,
        profile: NavProfile,
    ) -> Option<Vec3> {
        let (low, high) = (
            cell(point[0] - reach, point[1] - reach),
            cell(point[0] + reach, point[1] + reach),
        );
        let near: BTreeSet<u32> = (low.0..=high.0)
            .flat_map(|x| (low.1..=high.1).map(move |y| (x, y)))
            .filter_map(|at| self.grid.get(&at))
            .flatten()
            .copied()
            .collect();
        near.into_iter()
            .map(|index| &self.faces[index as usize])
            .filter(|face| {
                let open = match profile {
                    NavProfile::JaBox => !face.steep && !face.covered,
                    NavProfile::Walkmesh => true,
                };
                open && island.is_none_or(|island| face.profile_island(profile) == island)
            })
            .filter_map(|face| {
                let spot = face.nearest_to(point);
                let rise = spot[2] - point[2];
                (rise <= above && -rise <= below && flat_length(spot, point) <= reach)
                    .then(|| (distance(spot, point), spot))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, spot)| spot)
    }

    /// Adds validated jump and drop navigation links (`wanted`) onto this mesh.
    ///
    /// Endpoints are located on [`NavProfile::Walkmesh`] and snapped to their
    /// face floor heights. Links whose two ends lie on the same island are
    /// allowed so shortcuts and balcony drops work (decision D4), while links
    /// starting and ending on the same face, lacking a walkable floor, or
    /// failing `jumps::link_lands` at `JA_RUN_SPEED_MPS` are refused and
    /// returned with their index in `wanted` and reason.
    pub fn add_links(
        &mut self,
        wanted: &[(LinkKind, Vec3, Vec3)],
        world: &dyn crate::CollisionWorld,
    ) -> Vec<(usize, String)> {
        let mut refused = Vec::new();
        for (at, &(kind, raw_from, raw_to)) in wanted.iter().enumerate() {
            if !raw_from.iter().chain(&raw_to).all(|v| v.is_finite()) {
                refused.push((at, "Endpoint has a non-finite coordinate.".to_string()));
                continue;
            }
            let Some(from_face) =
                self.locate_profile(raw_from, LINK_BELOW, LINK_ABOVE, NavProfile::Walkmesh)
            else {
                refused.push((at, "Start point is not over walkable floor.".to_string()));
                continue;
            };
            let Some(to_face) =
                self.locate_profile(raw_to, LINK_BELOW, LINK_ABOVE, NavProfile::Walkmesh)
            else {
                refused.push((at, "End point is not over walkable floor.".to_string()));
                continue;
            };
            if from_face == to_face {
                refused.push((at, "Start and end points are on the same face.".to_string()));
                continue;
            }
            let from = [
                raw_from[0],
                raw_from[1],
                self.faces[from_face as usize]
                    .height_at(raw_from)
                    .unwrap_or(raw_from[2]),
            ];
            let to = [
                raw_to[0],
                raw_to[1],
                self.faces[to_face as usize]
                    .height_at(raw_to)
                    .unwrap_or(raw_to[2]),
            ];
            let drop = kind == LinkKind::Drop;
            if let Err(why) = crate::jumps::link_lands(
                world,
                (from, to),
                crate::jumps::PLAIN_JUMP,
                crate::jumps::JA_RUN_SPEED_MPS,
                drop,
            ) {
                refused.push((at, why));
                continue;
            }
            let min_speed_fwd_mps =
                match crate::jumps::min_run_speed_mps(from, to, crate::jumps::PLAIN_JUMP, drop) {
                    Ok(speed) => speed,
                    Err(why) => {
                        refused.push((at, why));
                        continue;
                    }
                };
            let min_speed_rev_mps = if !drop
                && crate::jumps::link_lands(
                    world,
                    (to, from),
                    crate::jumps::PLAIN_JUMP,
                    crate::jumps::JA_RUN_SPEED_MPS,
                    false,
                )
                .is_ok()
            {
                crate::jumps::min_run_speed_mps(to, from, crate::jumps::PLAIN_JUMP, false).ok()
            } else {
                None
            };
            let from_f = &self.faces[from_face as usize];
            let to_f = &self.faces[to_face as usize];
            let ja_valid = !from_f.steep && !from_f.covered && !to_f.steep && !to_f.covered;
            self.links.push(Link {
                kind,
                from,
                to,
                from_face,
                to_face,
                min_speed_fwd_mps,
                min_speed_rev_mps,
                ja_valid,
            });
        }
        self.rebuild_link_csr();
        refused
    }

    /// Rebuilds the compact CSR outgoing link adjacency from `self.links`.
    fn rebuild_link_csr(&mut self) {
        if self.links.is_empty() {
            self.link_offsets.clear();
            self.link_edges.clear();
            return;
        }
        let mut entries: Vec<(u32, LinkEdge)> = Vec::with_capacity(self.links.len() * 2);
        for (index, link) in self.links.iter().enumerate() {
            let link_index = index as u32;
            entries.push((
                link.from_face,
                LinkEdge {
                    link_index,
                    reverse: false,
                    kind: link.kind,
                    to_face: link.to_face,
                    leave: link.from,
                    land: link.to,
                    min_speed_mps: link.min_speed_fwd_mps,
                    ja_valid: link.ja_valid,
                },
            ));
            if link.kind == LinkKind::Jump
                && let Some(rev_speed) = link.min_speed_rev_mps
            {
                entries.push((
                    link.to_face,
                    LinkEdge {
                        link_index,
                        reverse: true,
                        kind: link.kind,
                        to_face: link.from_face,
                        leave: link.to,
                        land: link.from,
                        min_speed_mps: rev_speed,
                        ja_valid: link.ja_valid,
                    },
                ));
            }
        }
        entries
            .sort_unstable_by_key(|&(from_face, edge)| (from_face, edge.link_index, edge.reverse));
        let n_faces = self.faces.len();
        let mut counts = vec![0u32; n_faces];
        for &(from_face, _) in &entries {
            counts[from_face as usize] += 1;
        }
        self.link_offsets.clear();
        self.link_offsets.reserve(n_faces + 1);
        let mut offset = 0u32;
        self.link_offsets.push(0);
        for count in counts {
            offset += count;
            self.link_offsets.push(offset);
        }
        self.link_edges = entries.into_iter().map(|(_, edge)| edge).collect();
    }

    /// Directed outgoing navigation link edges leaving `face`, in deterministic
    /// `(link_index, reverse)` order. Empty when the mesh has no links.
    pub fn outgoing_links(&self, face: u32) -> &[LinkEdge] {
        if self.link_edges.is_empty() {
            return &[];
        }
        let idx = face as usize;
        if idx + 1 >= self.link_offsets.len() {
            return &[];
        }
        let start = self.link_offsets[idx] as usize;
        let end = self.link_offsets[idx + 1] as usize;
        &self.link_edges[start..end]
    }

    /// The `JaBox` island of the face under `point` (`locate`), if any.
    pub fn island_at(&self, point: Vec3, below: f32, above: f32) -> Option<u32> {
        self.island_at_profile(point, below, above, NavProfile::JaBox)
    }

    /// The `profile` island of the face under `point`, if any.
    pub fn island_at_profile(
        &self,
        point: Vec3,
        below: f32,
        above: f32,
        profile: NavProfile,
    ) -> Option<u32> {
        self.locate_profile(point, below, above, profile)
            .map(|face| self.faces[face as usize].profile_island(profile))
    }

    /// The middle of the face nearest `point` (metres) in space (`JaBox`).
    pub fn closest(&self, point: Vec3) -> Option<Vec3> {
        self.closest_profile(point, NavProfile::JaBox)
    }

    /// The middle of the face nearest `point` (metres) in space for `profile`.
    pub fn closest_profile(&self, point: Vec3, profile: NavProfile) -> Option<Vec3> {
        self.faces
            .iter()
            .filter(|face| match profile {
                NavProfile::JaBox => !face.steep && !face.covered,
                NavProfile::Walkmesh => true,
            })
            .map(|face| {
                let [dx, dy, dz] = std::array::from_fn(|i| face.centre[i] - point[i]);
                (dx * dx + dy * dy + dz * dz, face.centre)
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, centre)| centre)
    }

    /// The mesh's height under `point` (`locate`'s face there, `JaBox`).
    pub fn height(&self, point: Vec3, below: f32, above: f32) -> Option<f32> {
        self.height_profile(point, below, above, NavProfile::JaBox)
    }

    /// The mesh's height under `point` for `profile`.
    pub fn height_profile(
        &self,
        point: Vec3,
        below: f32,
        above: f32,
        profile: NavProfile,
    ) -> Option<f32> {
        let face = self.locate_profile(point, below, above, profile)?;
        self.faces[face as usize].height_at(point)
    }

    /// A route from `from` to `to` (`JaBox`).
    pub fn route(
        &self,
        from: Vec3,
        to: Vec3,
        tight: bool,
        passable: &dyn Fn(u32) -> bool,
    ) -> Option<Vec<Vec3>> {
        self.route_round(from, to, tight, passable, &|_| false)
    }

    /// `route`, keeping off the faces `walled` names (by number) but the
    /// goal's (`JaBox`).
    pub fn route_round(
        &self,
        from: Vec3,
        to: Vec3,
        tight: bool,
        passable: &dyn Fn(u32) -> bool,
        walled: &dyn Fn(u32) -> bool,
    ) -> Option<Vec<Vec3>> {
        self.route_round_profile(
            from,
            to,
            tight,
            passable,
            walled,
            NavProfile::JaBox,
            WalkmeshCosts::NONE,
        )
    }

    /// `route_round` parameterized by [`NavProfile`] and [`WalkmeshCosts`].
    #[allow(clippy::too_many_arguments)]
    pub fn route_round_profile(
        &self,
        from: Vec3,
        to: Vec3,
        tight: bool,
        passable: &dyn Fn(u32) -> bool,
        walled: &dyn Fn(u32) -> bool,
        profile: NavProfile,
        costs: WalkmeshCosts,
    ) -> Option<Vec<Vec3>> {
        self.route_round_avoid(from, to, tight, passable, walled, profile, costs, 0, &[])
    }

    /// `route_round_profile` with optional entry-charged [`BlockerDisk`]
    /// avoidance zones (`blocker_penalty_mm` charged once per entry from an
    /// unmasked face into a masked face).
    #[allow(clippy::too_many_arguments)]
    pub fn route_round_avoid(
        &self,
        from: Vec3,
        to: Vec3,
        tight: bool,
        passable: &dyn Fn(u32) -> bool,
        walled: &dyn Fn(u32) -> bool,
        profile: NavProfile,
        costs: WalkmeshCosts,
        blocker_penalty_mm: u32,
        blockers: &[BlockerDisk],
    ) -> Option<Vec<Vec3>> {
        self.route_profile_with_links(
            from,
            to,
            tight,
            passable,
            walled,
            profile,
            costs,
            blocker_penalty_mm,
            blockers,
            LinkCaps::NONE,
            LinkPenalties::NONE,
            &|_| true,
        )
        .map(|route| route.corners)
    }

    /// Unified A* route planner expanding both walkmesh portals and off-mesh
    /// navigation links permitted by `link_caps` and `link_ok` with integer
    /// millimetre penalties from `link_penalties`.
    ///
    /// When the mesh has no links or `link_caps` forbids all links, link
    /// expansion is skipped completely and results are bit-identical to
    /// [`Self::route_round_avoid`].
    #[allow(clippy::too_many_arguments)]
    pub fn route_profile_with_links(
        &self,
        from: Vec3,
        to: Vec3,
        tight: bool,
        passable: &dyn Fn(u32) -> bool,
        walled: &dyn Fn(u32) -> bool,
        profile: NavProfile,
        costs: WalkmeshCosts,
        blocker_penalty_mm: u32,
        blockers: &[BlockerDisk],
        link_caps: LinkCaps,
        link_penalties: LinkPenalties,
        link_ok: &dyn Fn(Vec3) -> bool,
    ) -> Option<PlannedRoute> {
        let start = self.locate_profile(from, 1.0, 0.5, profile)?;
        let goal = self.locate_profile(to, 1.0, 0.5, profile)?;
        let use_links = !self.links.is_empty() && link_caps.allows_any();
        if !use_links
            && self.faces[start as usize].profile_island(profile)
                != self.faces[goal as usize].profile_island(profile)
        {
            return None;
        }
        let (faces, next_link) = self.search_profile(
            (start, from),
            (goal, to),
            passable,
            walled,
            profile,
            costs,
            blocker_penalty_mm,
            blockers,
            link_caps,
            link_penalties,
            link_ok,
        )?;
        let target = next_link.map_or(to, |link| link.leave);
        let corners = if tight {
            self.pull_profile(from, target, &faces, 0.0, profile)
        } else {
            self.pull_along_profile(from, (start, target), &faces, passable, walled, profile)
        };
        if profile == NavProfile::JaBox {
            return Some(PlannedRoute { corners, next_link });
        }
        // As KOTOR's straight-line test does, a scripted walk goes round
        // the upright faces that cannot be walked on (`obstacles`).
        let goal_face = *faces.last().unwrap_or(&start);
        let allowed = |f: u32| {
            f == start
                || f == goal_face
                || (self.faces[f as usize].entity.is_none_or(passable) && !walled(f))
        };
        Some(PlannedRoute {
            corners: self.round_obstacles(from, corners, &allowed),
            next_link,
        })
    }

    fn pull_along_profile(
        &self,
        from: Vec3,
        (start, to): (u32, Vec3),
        faces: &[u32],
        passable: &dyn Fn(u32) -> bool,
        walled: &dyn Fn(u32) -> bool,
        profile: NavProfile,
    ) -> Vec<Vec3> {
        let goal_face = *faces.last().unwrap_or(&start);
        let allowed = |f: u32| {
            f == start
                || f == goal_face
                || (self.faces[f as usize].entity.is_none_or(passable) && !walled(f))
        };
        let step_ok = |src_face: u32, src_pt: Vec3, dst_pt: Vec3| -> Option<u32> {
            match profile {
                NavProfile::JaBox => self.cross_profile(src_face, src_pt, dst_pt, profile).ok(),
                NavProfile::Walkmesh => match self.walk_segment(src_face, src_pt, dst_pt, &allowed)
                {
                    SegmentWalk::Reached(end_face, _) if allowed(end_face) => Some(end_face),
                    _ => None,
                },
            }
        };
        let keeps =
            |mut face: u32, origin: Vec3, leg_corners: &[Vec3]| -> Result<(), (usize, u32)> {
                if profile == NavProfile::JaBox {
                    return self.keeps_profile(face, origin, leg_corners, profile);
                }
                let mut last = origin;
                for (kept, &corner) in leg_corners.iter().enumerate() {
                    let start_face = face;
                    face = step_ok(face, last, corner).ok_or((kept, start_face))?;
                    last = corner;
                }
                Ok(())
            };
        let mut corners = Vec::new();
        let (mut apex, mut over, mut first) = (from, start, 0);
        let limit = match profile {
            NavProfile::JaBox => faces.len(),
            NavProfile::Walkmesh => faces.len().saturating_mul(2).saturating_add(2),
        };
        for _ in 0..limit {
            let rest = &faces[first..];
            let mut tight = None;
            for share in (0..=PULL_SHARES).rev() {
                let pulled =
                    self.pull_profile(apex, to, rest, share as f32 / PULL_SHARES as f32, profile);
                match keeps(over, apex, &pulled) {
                    Ok(()) => {
                        corners.extend(pulled);
                        return corners;
                    }
                    Err(left) if share == 0 => tight = Some((pulled, left)),
                    Err(_) => {}
                }
            }
            let (tight, (kept, from_face)) = tight.expect("share 0 tried");
            let leg_from = if kept == 0 { apex } else { tight[kept - 1] };
            let crossed = self.crossed_profile(from_face, leg_from, tight[kept], profile);
            let reached: Vec<usize> = crossed
                .iter()
                .take_while(|&&face| profile == NavProfile::JaBox || allowed(face))
                .filter_map(|face| rest.iter().position(|f| f == face))
                .collect();
            let nearest = reached.iter().copied().min().unwrap_or(0);
            let farthest = reached.iter().copied().max().unwrap_or(0);
            let try_portal =
                |rel_at: usize, src_face: u32, src_pt: Vec3, allow_same_first: bool| {
                    let at = first + rel_at;
                    let next = *faces.get(at + 1)?;
                    let portal = self.faces[faces[at] as usize]
                        .portals
                        .iter()
                        .find(|portal| portal.to == next)?;
                    let (a_r, b_r) = portal.rounded(profile);
                    let rounded_mid = lerp(a_r, b_r, 0.5);
                    if profile == NavProfile::JaBox {
                        self.cross_profile(src_face, src_pt, rounded_mid, profile)
                            .ok()?;
                        return Some((at + 1, next, rounded_mid));
                    }
                    let portal_mid = lerp(portal.a, portal.b, 0.5);
                    let ab = sub(portal.b, portal.a);
                    let ab_len = (ab[0] * ab[0] + ab[1] * ab[1]).sqrt().fmax(1e-5);
                    let step_across = [
                        portal_mid[0] + (ab[1] / ab_len) * (2.0 * ON_PORTAL),
                        portal_mid[1] - (ab[0] / ab_len) * (2.0 * ON_PORTAL),
                        portal_mid[2],
                    ];
                    let their_in = self.faces[next as usize]
                        .portals
                        .iter()
                        .find(|p| p.to == faces[at])
                        .map(|tp| {
                            lerp(
                                lerp(tp.a, tp.b, 0.5),
                                self.faces[next as usize].centre,
                                0.05,
                            )
                        })
                        .unwrap_or(step_across);
                    let next_centre = self.faces[next as usize].centre;
                    for cand in [rounded_mid, step_across, their_in, portal_mid, next_centre] {
                        if let Some(end_face) = step_ok(src_face, src_pt, cand) {
                            if end_face == next {
                                return Some((at + 1, end_face, cand));
                            }
                            if end_face == faces[at] && (at > first || allow_same_first) {
                                return Some((at, end_face, cand));
                            }
                        }
                    }
                    None
                };
            let split = (nearest..=farthest)
                .rev()
                .find_map(|rel| try_portal(rel, from_face, leg_from, kept > 0))
                .or_else(|| {
                    (profile == NavProfile::Walkmesh).then(|| {
                        (0..rest.len().saturating_sub(1))
                            .rev()
                            .find_map(|rel| try_portal(rel, from_face, leg_from, kept > 0))
                    })?
                });
            if let Some((next_first, next_over, middle)) = split {
                corners.extend_from_slice(&tight[..kept]);
                corners.push(middle);
                (apex, over, first) = (middle, next_over, next_first);
                continue;
            }
            if profile == NavProfile::Walkmesh {
                if let Some((next_first, next_over, middle)) = try_portal(0, over, apex, false) {
                    corners.push(middle);
                    (apex, over, first) = (middle, next_over, next_first);
                    continue;
                }
                if let Some(&next) = faces.get(first + 1)
                    && let Some(portal) = self.faces[over as usize]
                        .portals
                        .iter()
                        .find(|p| p.to == next)
                {
                    let portal_mid = lerp(portal.a, portal.b, 0.5);
                    let in_here = lerp(portal_mid, self.faces[over as usize].centre, 0.05);
                    let their_in = self.faces[next as usize]
                        .portals
                        .iter()
                        .find(|p| p.to == over)
                        .map(|tp| {
                            lerp(
                                lerp(tp.a, tp.b, 0.5),
                                self.faces[next as usize].centre,
                                0.05,
                            )
                        })
                        .unwrap_or(self.faces[next as usize].centre);
                    if let Some(mid_face) = step_ok(over, apex, in_here)
                        && let Some(end_face) = step_ok(mid_face, in_here, their_in)
                        && end_face == next
                    {
                        corners.push(in_here);
                        corners.push(their_in);
                        (apex, over, first) = (their_in, next, first + 1);
                        continue;
                    }
                }
            }
            corners.extend(tight);
            return corners;
        }
        corners.extend(self.pull_profile(apex, to, &faces[first..], 0.0, profile));
        corners
    }

    fn keeps_profile(
        &self,
        mut face: u32,
        from: Vec3,
        corners: &[Vec3],
        profile: NavProfile,
    ) -> Result<(), (usize, u32)> {
        let mut last = from;
        for (kept, &corner) in corners.iter().enumerate() {
            let start = face;
            face = self
                .cross_profile(face, last, corner, profile)
                .map_err(|_| (kept, start))?;
            last = corner;
        }
        Ok(())
    }

    /// Whether every leg of `corners` from `from` keeps to the mesh (`keeps`).
    pub fn keeps_route_profile(&self, from: Vec3, corners: &[Vec3], profile: NavProfile) -> bool {
        self.locate_profile(from, 1.0, 0.5, profile)
            .is_some_and(|start| self.keeps_profile(start, from, corners, profile).is_ok())
    }

    /// Whether a straight leg from `from` to `to` keeps to the mesh (`JaBox`).
    pub fn keeps_to(&self, from: Vec3, to: Vec3) -> bool {
        self.keeps_to_profile(from, to, NavProfile::JaBox)
    }

    /// Whether a straight leg from `from` to `to` keeps to the mesh for `profile`.
    pub fn keeps_to_profile(&self, from: Vec3, to: Vec3, profile: NavProfile) -> bool {
        self.locate_profile(from, 1.0, 0.5, profile)
            .is_some_and(|face| self.cross_profile(face, from, to, profile).is_ok())
    }

    /// `keeps_to` (`JaBox`), also refusing faces that are `covered`, `walled`,
    /// or carry an entity `passable` shuts out.
    pub fn keeps_to_through(
        &self,
        from: Vec3,
        to: Vec3,
        passable: &dyn Fn(u32) -> bool,
        walled: &dyn Fn(u32) -> bool,
    ) -> bool {
        self.keeps_to_through_profile(from, to, passable, walled, NavProfile::JaBox)
    }

    /// `keeps_to_through` for `profile` (`Walkmesh` ignores `covered` and
    /// allows `steep` faces).
    pub fn keeps_to_through_profile(
        &self,
        from: Vec3,
        to: Vec3,
        passable: &dyn Fn(u32) -> bool,
        walled: &dyn Fn(u32) -> bool,
        profile: NavProfile,
    ) -> bool {
        let Some(start) = self.locate_profile(from, 1.0, 0.5, profile) else {
            return false;
        };
        let allowed = |f: u32| {
            let face = &self.faces[f as usize];
            let profile_ok = match profile {
                NavProfile::JaBox => !face.steep && !face.covered,
                NavProfile::Walkmesh => true,
            };
            profile_ok && face.entity.is_none_or(passable) && !walled(f)
        };
        let kept = match self.walk_segment(start, from, to, &allowed) {
            SegmentWalk::Reached(end_face, end_z) => {
                allowed(end_face) && (-LEG_BELOW..=LEG_ABOVE).contains(&(end_z - to[2]))
            }
            SegmentWalk::Blocked { .. } => false,
        };
        // A `Walkmesh` leg that meets an upright face that cannot be walked
        // on does not keep to the mesh (`obstacles`).
        kept && (profile == NavProfile::JaBox || self.first_obstacle(from, to).is_none())
    }

    /// Steps from `from` toward `to` (`JaBox`).
    pub fn clamp_step(
        &self,
        from: Vec3,
        to: Vec3,
        (below, above): (f32, f32),
        passable: &dyn Fn(u32) -> bool,
        walled: &dyn Fn(u32) -> bool,
    ) -> Option<(Vec3, bool)> {
        self.clamp_step_profile(
            from,
            to,
            (below, above),
            passable,
            walled,
            NavProfile::JaBox,
        )
    }

    /// Steps from `from` toward `to` (metres, soles) face-by-face across
    /// passable, un-`walled` portals for `profile`. Returns `None` only when
    /// `from` itself has no walkmesh floor within `(below, above)`. When the
    /// step hits a non-portal or blocked edge, stops `1 cm` inside that face
    /// and slides the remaining displacement tangentially along the edge
    /// (`slid = true`).
    pub fn clamp_step_profile(
        &self,
        from: Vec3,
        to: Vec3,
        (below, above): (f32, f32),
        passable: &dyn Fn(u32) -> bool,
        walled: &dyn Fn(u32) -> bool,
        profile: NavProfile,
    ) -> Option<(Vec3, bool)> {
        let start = self.locate_profile(from, below, above, profile)?;
        let start_z = self.faces[start as usize].height_at(from)?;
        if flat_length(from, to) <= 1e-5 {
            return Some(([from[0], from[1], start_z], false));
        }
        let allowed = |f: u32| {
            let face = &self.faces[f as usize];
            let profile_ok = match profile {
                NavProfile::JaBox => !face.steep && !face.covered,
                NavProfile::Walkmesh => true,
            };
            profile_ok && face.entity.is_none_or(passable) && !walled(f)
        };
        let p = [from[0], from[1], start_z];
        let q = [to[0], to[1], start_z];
        match self.walk_segment(start, p, q, &allowed) {
            SegmentWalk::Reached(_, z) => Some(([to[0], to[1], z], false)),
            SegmentWalk::Blocked {
                face,
                edge,
                cross_pt,
            } => {
                let (start_in, tang) = inset_on_edge(&self.faces[face as usize], edge, cross_pt);
                let rem = [to[0] - cross_pt[0], to[1] - cross_pt[1]];
                let slide_dist = rem[0] * tang[0] + rem[1] * tang[1];
                if slide_dist.abs() <= 1e-4 {
                    return Some((start_in, true));
                }
                let slide_to = [
                    start_in[0] + tang[0] * slide_dist,
                    start_in[1] + tang[1] * slide_dist,
                    start_in[2],
                ];
                match self.walk_segment(face, start_in, slide_to, &allowed) {
                    SegmentWalk::Reached(_, z) => Some(([slide_to[0], slide_to[1], z], true)),
                    SegmentWalk::Blocked {
                        face: face2,
                        edge: edge2,
                        cross_pt: cross2,
                    } => {
                        let (end_in, _) = inset_on_edge(&self.faces[face2 as usize], edge2, cross2);
                        Some((end_in, true))
                    }
                }
            }
        }
    }

    fn walk_segment(
        &self,
        mut face: u32,
        p: Vec3,
        q: Vec3,
        allowed: &dyn Fn(u32) -> bool,
    ) -> SegmentWalk {
        let (mut at_t, mut met) = (-1.0f32, Vec::new());
        for _ in 0..self.faces.len() {
            let here = &self.faces[face as usize];
            let ref_z = here.height_at(lerp(p, q, at_t.fmax(0.0))).unwrap_or(p[2]);
            if let Some(floor) = here.height_at(q) {
                return SegmentWalk::Reached(face, floor);
            }
            let mut hit: Option<(usize, f32)> = None;
            for i in 0..3 {
                let (a, b) = (here.corners[i], here.corners[(i + 1) % 3]);
                let side = |x: Vec3| cross_z(sub(b, a), sub(x, a));
                let (sp, sq) = (side(p), side(q));
                if sp > sq {
                    let t = (sp / (sp - sq)).clamp(0.0, 1.0);
                    if hit.is_none_or(|(_, best)| t < best) {
                        hit = Some((i, t));
                    }
                }
            }
            let Some((edge, t)) = hit else {
                return SegmentWalk::Reached(face, here.height_at(q).unwrap_or(ref_z));
            };
            let cross_pt = lerp(p, q, t);
            let beyond = lerp(
                p,
                q,
                (t + ON_PORTAL / flat_length(p, q).fmax(ON_PORTAL)).fmin(1.0),
            );
            let next = self
                .through_allowed(face, (cross_pt, beyond), &met, allowed)
                .and_then(|next| {
                    let floor = self.faces[next as usize].height_at(cross_pt)?;
                    let here_at = here.height_at(cross_pt).unwrap_or(ref_z);
                    let rise = floor - here_at;
                    ((-LEG_BELOW..=LEG_ABOVE).contains(&rise)).then_some(next)
                });
            let Some(next) = next else {
                return SegmentWalk::Blocked {
                    face,
                    edge,
                    cross_pt,
                };
            };
            if t > at_t + f32::EPSILON {
                (at_t, met) = (t, Vec::new());
            }
            met.push(face);
            face = next;
        }
        SegmentWalk::Blocked {
            face,
            edge: 0,
            cross_pt: p,
        }
    }

    fn crossed_profile(&self, face: u32, p: Vec3, q: Vec3, profile: NavProfile) -> Vec<u32> {
        let mut faces = Vec::new();
        let _ = self.walk_profile(face, p, q, profile, &mut |face| faces.push(face));
        faces
    }

    fn cross_profile(&self, face: u32, p: Vec3, q: Vec3, profile: NavProfile) -> Result<u32, u32> {
        self.walk_profile(face, p, q, profile, &mut |_| {})
    }

    fn walk_profile(
        &self,
        mut face: u32,
        p: Vec3,
        q: Vec3,
        profile: NavProfile,
        each: &mut dyn FnMut(u32),
    ) -> Result<u32, u32> {
        let limit = match profile {
            NavProfile::JaBox => self.faces.iter().take_while(|f| !f.steep).count(),
            NavProfile::Walkmesh => self.faces.len(),
        };
        let (mut at, mut met) = (-1.0, Vec::new());
        for _ in 0..limit {
            each(face);
            let Some((next, t)) = self.exit_profile(face, p, q, &met, profile)? else {
                return Ok(face);
            };
            if t > at + f32::EPSILON {
                (at, met) = (t, Vec::new());
            }
            met.push(face);
            face = next;
        }
        Err(face)
    }

    fn exit_profile(
        &self,
        face: u32,
        p: Vec3,
        q: Vec3,
        met: &[u32],
        profile: NavProfile,
    ) -> Result<Option<(u32, f32)>, u32> {
        let here = &self.faces[face as usize];
        if here
            .height_at(q)
            .is_some_and(|floor| (-LEG_BELOW..=LEG_ABOVE).contains(&(floor - q[2])))
        {
            return Ok(None);
        }
        let mut out: Option<f32> = None;
        for i in 0..3 {
            let (a, b) = (here.corners[i], here.corners[(i + 1) % 3]);
            let side = |x: Vec3| cross_z(sub(b, a), sub(x, a));
            let (sp, sq) = (side(p), side(q));
            if sp > sq {
                let t = sp / (sp - sq);
                out = Some(out.map_or(t, |best| best.fmin(t)));
            }
        }
        let Some(t) = out else {
            return Ok(None);
        };
        let t = t.clamp(0.0, 1.0);
        let at = lerp(p, q, t);
        let beyond = lerp(
            p,
            q,
            (t + ON_PORTAL / flat_length(p, q).fmax(ON_PORTAL)).fmin(1.0),
        );
        let next = self
            .through_profile(face, (at, beyond), met, profile)
            .ok_or(face)?;
        let floor = self.faces[next as usize].height_at(at).ok_or(face)?;
        let ref_z = match profile {
            NavProfile::JaBox => at[2],
            NavProfile::Walkmesh => here.height_at(at).unwrap_or(at[2]),
        };
        let rise = floor - ref_z;
        if rise > LEG_ABOVE || -rise > LEG_BELOW {
            return Err(face);
        }
        Ok(Some((next, t)))
    }

    fn through_profile(
        &self,
        face: u32,
        (at, beyond): (Vec3, Vec3),
        met: &[u32],
        profile: NavProfile,
    ) -> Option<u32> {
        self.through_allowed(face, (at, beyond), met, &|f| {
            profile == NavProfile::Walkmesh || !self.faces[f as usize].steep
        })
    }

    fn through_allowed(
        &self,
        face: u32,
        (at, beyond): (Vec3, Vec3),
        met: &[u32],
        allowed: &dyn Fn(u32) -> bool,
    ) -> Option<u32> {
        let mut round = vec![face];
        round.extend_from_slice(met);
        let mut next = 0;
        while next < round.len() && round.len() <= FAN + met.len() {
            let here = &self.faces[round[next] as usize];
            next += 1;
            for portal in here.portals.iter() {
                if !on_stretch(portal.a, portal.b, at)
                    || round.contains(&portal.to)
                    || !allowed(portal.to)
                {
                    continue;
                }
                if self.faces[portal.to as usize].holds(beyond) {
                    return Some(portal.to);
                }
                round.push(portal.to);
            }
        }
        None
    }

    /// Which of `face`'s edges (`corners[i]` to `corners[i + 1]`) `portal`
    /// lies along.
    fn edge_of(face: &Face, portal: &Portal) -> Option<usize> {
        (0..3).find(|&side| {
            let (a, b) = (face.corners[side], face.corners[(side + 1) % 3]);
            let along = sub(b, a);
            let length = flat_length(a, b);
            length > WELD
                && [portal.a, portal.b]
                    .iter()
                    .all(|end| cross_z(along, sub(*end, a)).abs() / length <= SEAM_OFF)
        })
    }

    /// Whether a walker crossing `face`, come in from face `from`, squeezes
    /// out through `exit` between two walls nearer each other than
    /// `walk_radius`. The two portals meet at one corner of the face. When
    /// that corner stands on a wall and the face's third edge is a wall too,
    /// every way across the face passes between them. KOTOR plans a
    /// creature's path with its size, so it never sends one through such a
    /// gap. A placeable's footprint often leaves such a sliver of floor
    /// beside another one: Bao-Dur and Kreia were sent between two barrels
    /// 0.155 m apart in Telos's old military base (`232tel`) and stood there.
    fn squeezes(
        &self,
        face: u32,
        from: u32,
        exit: &Portal,
        passable: &dyn Fn(u32) -> bool,
        walled: &dyn Fn(u32) -> bool,
    ) -> bool {
        let here = &self.faces[face as usize];
        let Some(entry) = here.portals.iter().find(|portal| portal.to == from) else {
            return false;
        };
        let (Some(inward), Some(outward)) = (Self::edge_of(here, entry), Self::edge_of(here, exit))
        else {
            return false;
        };
        if inward == outward {
            return false;
        }
        let open = |portal: &Portal| {
            self.faces[portal.to as usize].entity.is_none_or(passable) && !walled(portal.to)
        };
        let third = 3 - inward - outward;
        if here
            .portals
            .iter()
            .any(|portal| open(portal) && Self::edge_of(here, portal) == Some(third))
        {
            return false;
        }
        let corner = here.corners[if outward == (inward + 1) % 3 {
            outward
        } else {
            inward
        }];
        let wall = (here.corners[third], here.corners[(third + 1) % 3]);
        off_stretch(corner, wall) < self.walk_radius && self.on_wall(face, corner, &open)
    }

    /// Whether the floor's edge passes through `corner` of `face`. The
    /// search goes round the corner from face to face, across the open
    /// portals that end there. The corner is on a wall when one of those
    /// faces has an edge at the corner with no open portal on it. A face
    /// that has the corner in the middle of an edge, not as one of its own
    /// corners (a seam ends there), is passed over. So is every face past
    /// the first `CORNER_FACES` faces. Either way the corner may count as
    /// off the wall, and the face stays open.
    fn on_wall(&self, face: u32, corner: Vec3, open: &dyn Fn(&Portal) -> bool) -> bool {
        /// How many faces round one corner the search looks at.
        const CORNER_FACES: usize = 64;
        let at_corner = |end: Vec3| flat_length(end, corner) <= SEAM_OFF;
        let mut seen = [face; CORNER_FACES];
        let (mut found, mut looked) = (1, 0);
        while looked < found {
            let here = &self.faces[seen[looked] as usize];
            looked += 1;
            let Some(at) = (0..3).find(|&at| at_corner(here.corners[at])) else {
                continue;
            };
            for side in [at, (at + 2) % 3] {
                let mut crossed = false;
                for portal in &here.portals {
                    if !open(portal)
                        || Self::edge_of(here, portal) != Some(side)
                        || !(at_corner(portal.a) || at_corner(portal.b))
                    {
                        continue;
                    }
                    crossed = true;
                    if found < CORNER_FACES && !seen[..found].contains(&portal.to) {
                        seen[found] = portal.to;
                        found += 1;
                    }
                }
                if !crossed {
                    return true;
                }
            }
        }
        false
    }

    /// A* from face to face (costs in whole millimetres between centres,
    /// ties to the lower face number) over passable faces and permitted
    /// off-mesh links, reusing thread-local scratch buffers without heap
    /// allocation per search.
    #[allow(clippy::too_many_arguments)]
    fn search_profile(
        &self,
        (start, from): (u32, Vec3),
        (goal, to): (u32, Vec3),
        passable: &dyn Fn(u32) -> bool,
        walled: &dyn Fn(u32) -> bool,
        profile: NavProfile,
        costs: WalkmeshCosts,
        blocker_penalty_mm: u32,
        blockers: &[BlockerDisk],
        link_caps: LinkCaps,
        link_penalties: LinkPenalties,
        link_ok: &dyn Fn(Vec3) -> bool,
    ) -> Option<(Vec<u32>, Option<PlannedLink>)> {
        let millimetres = |metres: f32| (metres * 1000.0).round_ties_even() as u64;
        let use_links = !self.links.is_empty() && link_caps.allows_any();
        SCRATCH.with(|slot| {
            let mut scratch = slot.borrow_mut();
            let generation = scratch.prepare(self.faces.len());
            let use_blockers =
                profile == NavProfile::Walkmesh && blocker_penalty_mm > 0 && !blockers.is_empty();
            if use_blockers {
                for disk in blockers {
                    let r = disk.radius;
                    let close_start = flat_length(from, disk.centre) <= r;
                    let to_disk = [disk.centre[0] - from[0], disk.centre[1] - from[1]];
                    let (x0, y0) = cell(disk.centre[0] - r, disk.centre[1] - r);
                    let (x1, y1) = cell(disk.centre[0] + r, disk.centre[1] + r);
                    for cx in x0..=x1 {
                        for cy in y0..=y1 {
                            let Some(list) = self.grid.get(&(cx, cy)) else {
                                continue;
                            };
                            for &f in list {
                                if f == start || scratch.mask_gen[f as usize] == generation {
                                    continue;
                                }
                                let face = &self.faces[f as usize];
                                if (face.centre[2] - disk.centre[2]).abs() > 2.0 {
                                    continue;
                                }
                                let dist = flat_length(face.nearest_to(disk.centre), disk.centre);
                                if dist > r {
                                    continue;
                                }
                                if close_start {
                                    let rel = [face.centre[0] - from[0], face.centre[1] - from[1]];
                                    if rel[0] * to_disk[0] + rel[1] * to_disk[1] <= 0.0 {
                                        continue;
                                    }
                                }
                                scratch.mask_gen[f as usize] = generation;
                            }
                        }
                    }
                }
            }
            scratch.seen_gen[start as usize] = generation;
            scratch.best[start as usize] = 0;
            scratch.came[start as usize] = u32::MAX;
            scratch.came_link[start as usize] = u32::MAX;
            scratch.open.push(Reverse((
                millimetres(distance(self.faces[start as usize].centre, to)),
                start,
            )));
            let pref = u64::from(costs.preferred_clear_mm);
            let narrow_max = u64::from(costs.narrow_max_pct);
            let pen_mm = u64::from(blocker_penalty_mm);
            while let Some(Reverse((_, face))) = scratch.open.pop() {
                if face == goal {
                    if !use_links {
                        let mut faces = vec![goal];
                        while *faces.last().expect("not empty") != start {
                            faces.push(scratch.came[*faces.last().expect("not empty") as usize]);
                        }
                        faces.reverse();
                        return Some((faces, None));
                    }
                    let mut chain = vec![(goal, scratch.came_link[goal as usize])];
                    while chain.last().expect("not empty").0 != start {
                        let prev = scratch.came[chain.last().expect("not empty").0 as usize];
                        chain.push((prev, scratch.came_link[prev as usize]));
                    }
                    chain.reverse();
                    if let Some(split) =
                        chain.iter().position(|&(_, edge_idx)| edge_idx != u32::MAX)
                    {
                        let edge = self.link_edges[chain[split].1 as usize];
                        let faces = chain[..split].iter().map(|&(f, _)| f).collect();
                        let planned = PlannedLink {
                            link_index: edge.link_index,
                            reverse: edge.reverse,
                            kind: edge.kind,
                            leave: edge.leave,
                            land: edge.land,
                        };
                        return Some((faces, Some(planned)));
                    }
                    let faces = chain.into_iter().map(|(f, _)| f).collect();
                    return Some((faces, None));
                }
                let here = &self.faces[face as usize];
                let cost = scratch.best[face as usize];
                let here_masked = use_blockers && scratch.mask_gen[face as usize] == generation;
                let came_from = (face != start && scratch.came_link[face as usize] == u32::MAX)
                    .then(|| scratch.came[face as usize]);
                for portal in &here.portals {
                    let next = portal.to as usize;
                    let there = &self.faces[next];
                    if profile == NavProfile::JaBox && there.steep {
                        continue;
                    }
                    if profile == NavProfile::Walkmesh
                        && came_from
                            .is_some_and(|from| self.squeezes(face, from, portal, passable, walled))
                    {
                        continue;
                    }
                    if portal.to != goal
                        && ((profile == NavProfile::JaBox && there.covered)
                            || there.entity.is_some_and(|entity| !passable(entity))
                            || walled(portal.to))
                    {
                        continue;
                    }
                    let base_mm = millimetres(distance(here.centre, there.centre)).max(1);
                    let mut step = if profile == NavProfile::Walkmesh && pref > 0 && narrow_max > 0
                    {
                        let clear = u64::from(here.clearance_mm.min(there.clearance_mm));
                        let narrow_pct = if clear >= pref {
                            0
                        } else {
                            narrow_max * (pref - clear) / pref
                        };
                        base_mm * (100 + narrow_pct) / 100
                    } else {
                        base_mm
                    };
                    if use_blockers {
                        let mut next_masked = scratch.mask_gen[next] == generation;
                        if !here_masked && !next_masked && face == start {
                            let p_mid = lerp(portal.a, portal.b, 0.5);
                            let seg = [p_mid[0] - from[0], p_mid[1] - from[1]];
                            let seg_len2 = seg[0] * seg[0] + seg[1] * seg[1];
                            if seg_len2 > 1e-6 {
                                for disk in blockers {
                                    if (disk.centre[2] - from[2]).abs() > 2.0 {
                                        continue;
                                    }
                                    let rel = [disk.centre[0] - from[0], disk.centre[1] - from[1]];
                                    let proj = rel[0] * seg[0] + rel[1] * seg[1];
                                    if proj <= 0.0 {
                                        continue;
                                    }
                                    let t = (proj / seg_len2).fmin(1.0);
                                    let closest =
                                        [from[0] + seg[0] * t, from[1] + seg[1] * t, from[2]];
                                    if flat_length(closest, disk.centre)
                                        <= disk.body_space + self.walk_radius
                                    {
                                        scratch.mask_gen[next] = generation;
                                        next_masked = true;
                                        break;
                                    }
                                }
                            }
                        }
                        if !here_masked && next_masked {
                            step = step.saturating_add(pen_mm);
                        }
                    }
                    let prev_best = if scratch.seen_gen[next] == generation {
                        scratch.best[next]
                    } else {
                        u64::MAX
                    };
                    if cost + step < prev_best {
                        scratch.seen_gen[next] = generation;
                        scratch.best[next] = cost + step;
                        scratch.came[next] = face;
                        scratch.came_link[next] = u32::MAX;
                        let guess = millimetres(distance(there.centre, to));
                        scratch.open.push(Reverse((cost + step + guess, portal.to)));
                    }
                }
                if use_links {
                    let idx = face as usize;
                    let edge_start = self.link_offsets[idx] as usize;
                    let edge_end = self.link_offsets[idx + 1] as usize;
                    for edge_idx in edge_start..edge_end {
                        let edge = &self.link_edges[edge_idx];
                        let allowed_cap = match edge.kind {
                            LinkKind::Jump => {
                                link_caps.can_jump && link_caps.max_run_mps >= edge.min_speed_mps
                            }
                            LinkKind::Drop => link_caps.can_drop,
                        };
                        if !allowed_cap {
                            continue;
                        }
                        let next = edge.to_face as usize;
                        let there = &self.faces[next];
                        if profile == NavProfile::JaBox
                            && (!edge.ja_valid
                                || there.steep
                                || (edge.to_face != goal && there.covered))
                        {
                            continue;
                        }
                        if edge.to_face != goal
                            && (there.entity.is_some_and(|entity| !passable(entity))
                                || walled(edge.to_face))
                        {
                            continue;
                        }
                        if !link_ok(edge.land) {
                            continue;
                        }
                        let base_mm = millimetres(distance(here.centre, edge.leave))
                            .saturating_add(millimetres(distance(edge.leave, edge.land)))
                            .saturating_add(millimetres(distance(edge.land, there.centre)))
                            .max(1);
                        let penalty_mm = u64::from(link_penalties.for_kind(edge.kind));
                        let mut step = base_mm.saturating_add(penalty_mm);
                        if use_blockers && !here_masked && scratch.mask_gen[next] == generation {
                            step = step.saturating_add(pen_mm);
                        }
                        let prev_best = if scratch.seen_gen[next] == generation {
                            scratch.best[next]
                        } else {
                            u64::MAX
                        };
                        let next_cost = cost.saturating_add(step);
                        if next_cost < prev_best {
                            scratch.seen_gen[next] = generation;
                            scratch.best[next] = next_cost;
                            scratch.came[next] = face;
                            scratch.came_link[next] = edge_idx as u32;
                            let guess = millimetres(distance(there.centre, to));
                            scratch
                                .open
                                .push(Reverse((next_cost.saturating_add(guess), edge.to_face)));
                        }
                    }
                }
            }
            None
        })
    }

    /// What shuts in the faces a walker at `from` reaches (`JaBox`).
    pub fn frontier(&self, from: Vec3, passable: &dyn Fn(u32) -> bool) -> Vec<(Vec3, Option<u32>)> {
        let Some(start) = self.locate(from, 1.0, 0.5) else {
            return Vec::new();
        };
        let blocked = |face: &Face| face.covered || face.entity.is_some_and(|e| !passable(e));
        let mut seen = vec![false; self.faces.len()];
        let mut shut = BTreeMap::new();
        let mut stack = vec![start];
        seen[start as usize] = true;
        while let Some(face) = stack.pop() {
            for portal in &self.faces[face as usize].portals {
                let next = &self.faces[portal.to as usize];
                if next.steep {
                    continue;
                }
                if blocked(next) {
                    shut.insert(portal.to, (next.centre, next.entity));
                } else if !seen[portal.to as usize] {
                    seen[portal.to as usize] = true;
                    stack.push(portal.to);
                }
            }
        }
        shut.into_values().collect()
    }

    fn pull_profile(
        &self,
        from: Vec3,
        to: Vec3,
        faces: &[u32],
        round: f32,
        profile: NavProfile,
    ) -> Vec<Vec3> {
        let profile_radius = match profile {
            NavProfile::JaBox => self.radius,
            NavProfile::Walkmesh => self.walk_radius,
        };
        let mut gates = Vec::with_capacity(faces.len());
        let mut ends = Vec::with_capacity(faces.len());
        for pair in faces.windows(2) {
            let portal = self.faces[pair[0] as usize]
                .portals
                .iter()
                .find(|portal| portal.to == pair[1])
                .expect("a route crosses portals");
            let (a_r, b_r) = portal.rounded(profile);
            let (left, right) = (lerp(portal.b, b_r, round), lerp(portal.a, a_r, round));
            let across = sub(portal.b, portal.a);
            let spread = sub(left, right);
            let gate = if spread[0] * across[0] + spread[1] * across[1] > 1e-4 {
                (left, right)
            } else {
                let middle = lerp(left, right, 0.5);
                (middle, middle)
            };
            gates.push(gate);
            ends.push(((portal.b, b_r), (portal.a, a_r)));
        }
        gates.push((to, to));
        let mut corners = Vec::new();
        let (mut apex, mut left, mut right) = (from, from, from);
        let (mut left_at, mut right_at) = (0usize, 0usize);
        let (mut left_open, mut right_open) = (false, false);
        let mut at = 0;
        while at < gates.len() {
            let (next_left, next_right) = gates[at];
            let (drop_left, drop_right) = ends
                .get(at)
                .filter(|((left_bare, _), (right_bare, _))| {
                    left == apex
                        && right == apex
                        && next_left != next_right
                        && past(apex, (next_left, next_right))
                        && off_stretch(apex, (*left_bare, *right_bare)) < profile_radius
                })
                .map_or((false, false), |&(left_end, right_end)| {
                    let beside = |(bare, stepped): (Vec3, Vec3)| {
                        flat_length(apex, bare) <= flat_length(stepped, bare)
                    };
                    let neither = !beside(left_end) && !beside(right_end);
                    (
                        neither || self.inside_corner_profile(left_end, profile),
                        neither || self.inside_corner_profile(right_end, profile),
                    )
                });
            if drop_left && drop_right {
                at += 1;
                continue;
            }
            left_open |= drop_left;
            right_open |= drop_right;
            if !drop_right && cross_z(sub(right, apex), sub(next_right, apex)) >= 0.0 {
                if apex == right
                    || left_open
                    || cross_z(sub(left, apex), sub(next_right, apex)) < 0.0
                {
                    right = next_right;
                    right_at = at;
                    right_open = false;
                } else {
                    corners.push(left);
                    (apex, right, right_at) = (left, left, left_at);
                    (left_open, right_open) = (false, false);
                    at = left_at + 1;
                    continue;
                }
            }
            if !drop_left && cross_z(sub(left, apex), sub(next_left, apex)) <= 0.0 {
                if apex == left
                    || right_open
                    || cross_z(sub(right, apex), sub(next_left, apex)) > 0.0
                {
                    left = next_left;
                    left_at = at;
                    left_open = false;
                } else {
                    corners.push(right);
                    (apex, left, left_at) = (right, right, right_at);
                    (left_open, right_open) = (false, false);
                    at = right_at + 1;
                    continue;
                }
            }
            at += 1;
        }
        if corners.last() != Some(&to) {
            corners.push(to);
        }
        corners.dedup();
        corners
    }

    fn inside_corner_profile(&self, (bare, stepped): (Vec3, Vec3), profile: NavProfile) -> bool {
        if flat_length(stepped, bare) < INSIDE_REACH {
            return false;
        }
        let off: Vec<bool> = (0..INSIDE_LOOKS)
            .map(|look| {
                let (sin, cos) =
                    crate::trig::sin_cos_deg((look as f32 + 0.5) * 360.0 / INSIDE_LOOKS as f32);
                let near = [
                    bare[0] + cos * INSIDE_REACH,
                    bare[1] + sin * INSIDE_REACH,
                    bare[2],
                ];
                self.locate_profile(near, INSIDE_FLOOR, INSIDE_FLOOR, profile)
                    .is_none()
            })
            .collect();
        let (mut run, mut longest) = (0, 0);
        for &out in off.iter().chain(off.iter()) {
            run = if out { run + 1 } else { 0 };
            longest = longest.max(run);
        }
        longest.min(INSIDE_LOOKS) >= INSIDE_OFF
    }

    /// The mesh as bytes for the store (`crate::pack`): read back, the same
    /// mesh.
    pub fn encode(&self) -> Vec<u8> {
        let mut out = crate::pack::Out::default();
        out.0.extend(b"KJKN");
        out.u32(NavMesh::FORMAT);
        out.len(self.faces.len());
        for face in &self.faces {
            for corner in face.corners {
                out.vec3(corner);
            }
            out.vec3(face.centre);
            out.u32(face.island);
            out.u32(face.ja_island);
            out.u32(face.entity.unwrap_or(u32::MAX));
            let flags = u32::from(face.covered) | (u32::from(face.steep) << 1);
            out.u32(flags);
            out.u32(u32::from(face.clearance_mm));
            out.len(face.portals.len());
            for portal in &face.portals {
                out.u32(portal.to);
                for point in [
                    portal.a,
                    portal.b,
                    portal.a_round,
                    portal.b_round,
                    portal.a_walk,
                    portal.b_walk,
                ] {
                    out.vec3(point);
                }
            }
        }
        out.len(self.grid.len());
        for ((x, y), faces) in &self.grid {
            out.u32(*x as u32);
            out.u32(*y as u32);
            out.len(faces.len());
            for face in faces {
                out.u32(*face);
            }
        }
        for count in [
            self.shared,
            self.seams,
            self.islands,
            self.ja_islands,
            self.steep,
        ] {
            out.len(count);
        }
        out.f32(self.radius);
        out.f32(self.walk_radius);
        out.len(self.obstacles.len());
        for obstacle in &self.obstacles {
            out.len(obstacle.walls.len());
            for wall in &obstacle.walls {
                out.len(wall.len());
                for point in wall {
                    out.f32(point[0]);
                    out.f32(point[1]);
                }
            }
            out.f32(obstacle.low);
            out.f32(obstacle.high);
        }
        // Links follow only when there are any, so a mesh without links
        // encodes bit-identically to the baseline.
        if !self.links.is_empty() {
            out.len(self.links.len());
            for link in &self.links {
                let flags = u32::from(link.kind == LinkKind::Drop)
                    | (u32::from(link.ja_valid) << 1)
                    | (u32::from(link.min_speed_rev_mps.is_some()) << 2);
                out.u32(flags);
                out.vec3(link.from);
                out.vec3(link.to);
                out.u32(link.from_face);
                out.u32(link.to_face);
                out.f32(link.min_speed_fwd_mps);
                if let Some(rev) = link.min_speed_rev_mps {
                    out.f32(rev);
                }
            }
        }
        out.0
    }

    /// Bump when `encode`'s bytes change.
    const FORMAT: u32 = 5;

    /// A mesh `encode` wrote.
    pub fn decode(bytes: &[u8]) -> Result<NavMesh, crate::pack::Bad> {
        let mut input = crate::pack::In(bytes);
        input.magic(b"KJKN", NavMesh::FORMAT)?;
        let mut faces = Vec::with_capacity(input.len(72)?);
        for _ in 0..faces.capacity() {
            let corners = [input.vec3()?, input.vec3()?, input.vec3()?];
            let centre = input.vec3()?;
            let island = input.u32()?;
            let ja_island = input.u32()?;
            let entity = Some(input.u32()?).filter(|entity| *entity != u32::MAX);
            let flags = input.u32()?;
            let covered = flags & 1 != 0;
            let steep = flags & 2 != 0;
            let clearance_mm = u16::try_from(input.u32()?)
                .map_err(|_| crate::pack::Bad("face clearance past u16"))?;
            let portals = (0..input.len(76)?)
                .map(|_| {
                    Ok(Portal {
                        to: input.u32()?,
                        a: input.vec3()?,
                        b: input.vec3()?,
                        a_round: input.vec3()?,
                        b_round: input.vec3()?,
                        a_walk: input.vec3()?,
                        b_walk: input.vec3()?,
                    })
                })
                .collect::<Result<_, crate::pack::Bad>>()?;
            faces.push(Face {
                corners,
                centre,
                portals,
                island,
                ja_island,
                entity,
                covered,
                steep,
                clearance_mm,
            });
        }
        let mut grid = BTreeMap::new();
        for _ in 0..input.len(12)? {
            let cell = (input.i32()?, input.i32()?);
            let list = (0..input.len(4)?)
                .map(|_| input.u32())
                .collect::<Result<_, _>>()?;
            grid.insert(cell, list);
        }
        let mut count = || input.u32().map(|count| count as usize);
        let (shared, seams, islands, ja_islands, steep) =
            (count()?, count()?, count()?, count()?, count()?);
        let radius = input.f32()?;
        let walk_radius = input.f32()?;
        let mut obstacles = Vec::with_capacity(input.len(36)?);
        for _ in 0..obstacles.capacity() {
            let mut walls = Vec::with_capacity(input.len(28)?);
            for _ in 0..walls.capacity() {
                let wall = (0..input.len(8)?)
                    .map(|_| Ok([input.f32()?, input.f32()?]))
                    .collect::<Result<Vec<_>, crate::pack::Bad>>()?;
                if wall.len() < 3 {
                    return Err(crate::pack::Bad("an obstacle's wall under three points"));
                }
                walls.push(wall);
            }
            if walls.is_empty() {
                return Err(crate::pack::Bad("an obstacle with no walls"));
            }
            let (low, high) = (input.f32()?, input.f32()?);
            obstacles.push(Obstacle::new(walls, low, high, walk_radius));
        }
        let mut links = Vec::new();
        if !input.0.is_empty() {
            for _ in 0..input.len(40)? {
                let flags = input.u32()?;
                if flags & !0b111 != 0 {
                    return Err(crate::pack::Bad("a link with unknown flags"));
                }
                let kind = if flags & 1 == 0 {
                    LinkKind::Jump
                } else {
                    LinkKind::Drop
                };
                let ja_valid = flags & 2 != 0;
                let has_rev = flags & 4 != 0;
                if kind == LinkKind::Drop && has_rev {
                    return Err(crate::pack::Bad("a drop link cannot be two-way"));
                }
                let from = input.vec3()?;
                let to = input.vec3()?;
                let from_face = input.u32()?;
                let to_face = input.u32()?;
                let min_speed_fwd_mps = input.f32()?;
                let min_speed_rev_mps = if has_rev { Some(input.f32()?) } else { None };
                if !from.iter().chain(&to).all(|v| v.is_finite())
                    || !min_speed_fwd_mps.is_finite()
                    || min_speed_fwd_mps < 0.0
                    || min_speed_rev_mps.is_some_and(|s| !s.is_finite() || s < 0.0)
                {
                    return Err(crate::pack::Bad("a link with non-finite values"));
                }
                links.push(Link {
                    kind,
                    from,
                    to,
                    from_face,
                    to_face,
                    min_speed_fwd_mps,
                    min_speed_rev_mps,
                    ja_valid,
                });
            }
        }
        input.finish()?;
        let len = faces.len() as u32;
        let inside = |face: &u32| *face < len;
        if !faces
            .iter()
            .all(|face| face.portals.iter().all(|portal| inside(&portal.to)))
            || !grid.values().all(|list: &Vec<u32>| list.iter().all(inside))
            || !links.iter().all(|link| {
                inside(&link.from_face) && inside(&link.to_face) && link.from_face != link.to_face
            })
        {
            return Err(crate::pack::Bad("a face index past the mesh"));
        }
        let mut mesh = NavMesh {
            faces,
            grid,
            shared,
            seams,
            islands,
            ja_islands,
            steep,
            radius,
            walk_radius,
            obstacles,
            links,
            link_offsets: Vec::new(),
            link_edges: Vec::new(),
        };
        mesh.rebuild_link_csr();
        Ok(mesh)
    }

    /// BLAKE3 of the faces and their portals: two machines with the same
    /// digest route the same.
    pub fn digest(&self) -> [u8; 32] {
        let mut hasher = blake3::Hasher::new();
        hasher.update(b"KJKN3");
        let floats = |hasher: &mut blake3::Hasher, values: &[f32]| {
            for value in values {
                hasher.update(&value.to_bits().to_le_bytes());
            }
        };
        for face in &self.faces {
            for corner in &face.corners {
                floats(&mut hasher, corner);
            }
            hasher.update(&face.entity.unwrap_or(u32::MAX).to_le_bytes());
            hasher.update(&[u8::from(face.steep)]);
            hasher.update(&face.clearance_mm.to_le_bytes());
            hasher.update(&(face.portals.len() as u32).to_le_bytes());
            for portal in &face.portals {
                hasher.update(&portal.to.to_le_bytes());
                for point in [
                    portal.a,
                    portal.b,
                    portal.a_round,
                    portal.b_round,
                    portal.a_walk,
                    portal.b_walk,
                ] {
                    floats(&mut hasher, &point);
                }
            }
        }
        // A mesh with no obstacles keeps the digest it had before meshes
        // had them.
        for obstacle in &self.obstacles {
            hasher.update(b"obstacle");
            hasher.update(&(obstacle.walls.len() as u32).to_le_bytes());
            for wall in &obstacle.walls {
                hasher.update(&(wall.len() as u32).to_le_bytes());
                for point in wall {
                    floats(&mut hasher, point);
                }
            }
            floats(&mut hasher, &[obstacle.low, obstacle.high]);
        }
        // A mesh with no links keeps the digest it had before meshes had them.
        for link in &self.links {
            hasher.update(b"link");
            hasher.update(&u32::from(link.kind == LinkKind::Drop).to_le_bytes());
            floats(&mut hasher, &link.from);
            floats(&mut hasher, &link.to);
            hasher.update(&link.from_face.to_le_bytes());
            hasher.update(&link.to_face.to_le_bytes());
            floats(&mut hasher, &[link.min_speed_fwd_mps]);
            match link.min_speed_rev_mps {
                Some(rev) => {
                    hasher.update(&[1]);
                    floats(&mut hasher, &[rev]);
                }
                None => {
                    hasher.update(&[0]);
                }
            }
            hasher.update(&[u8::from(link.ja_valid)]);
        }
        *hasher.finalize().as_bytes()
    }

    /// Its size in faces and portals.
    pub fn portals(&self) -> usize {
        self.faces.iter().map(|face| face.portals.len()).sum()
    }
}

/// How far under and over a leg (metres) the floor may lie where it
/// crosses a portal (`exit`): `locate`'s band, as `route` finds a body's
/// face.
const LEG_BELOW: f32 = 1.0;
const LEG_ABOVE: f32 = 0.5;

/// How many faces round a corner a leg through it is looked for in
/// (`through`).
const FAN: usize = 16;

/// How near (metres, seen from above) a point must lie to a portal's
/// stretch to cross by it.
const ON_PORTAL: f32 = 1e-3;

enum SegmentWalk {
    Reached(u32, f32),
    Blocked {
        face: u32,
        edge: usize,
        cross_pt: Vec3,
    },
}

/// Insets `cross_pt` on `face`'s `edge` (`a -> b`) `1 cm` toward the opposite
/// corner `c` (capped at a quarter of the triangle's altitude so thin slivers
/// stay strictly inside `face`), returning `(inset_point, unit_edge_tangent)`.
fn inset_on_edge(face: &Face, edge: usize, cross_pt: Vec3) -> (Vec3, [f32; 2]) {
    let a = face.corners[edge];
    let b = face.corners[(edge + 1) % 3];
    let c = face.corners[(edge + 2) % 3];
    let ab = sub(b, a);
    let edge_len = (ab[0] * ab[0] + ab[1] * ab[1]).sqrt();
    if edge_len <= 1e-4 {
        return (lerp(cross_pt, face.centre, 0.05), [0.0, 0.0]);
    }
    let alt = (cross_z(ab, sub(c, a)) / edge_len).fmax(1e-4);
    let s = (0.01_f32 / alt).clamp(1e-5, 0.25);
    let ap = sub(cross_pt, a);
    let u_margin = (0.01_f32 / edge_len).fmin(0.25);
    let u_edge =
        ((ap[0] * ab[0] + ap[1] * ab[1]) / (edge_len * edge_len)).clamp(u_margin, 1.0 - u_margin);
    let a_in = lerp(a, c, s);
    let b_in = lerp(b, c, s);
    (
        lerp(a_in, b_in, u_edge),
        [ab[0] / edge_len, ab[1] / edge_len],
    )
}

/// Whether `at` lies on the stretch from `a` to `b`, seen from above
/// (within `ON_PORTAL` of it).
fn on_stretch(a: Vec3, b: Vec3, at: Vec3) -> bool {
    let length = flat_length(a, b);
    if length < f32::EPSILON {
        return flat_length(a, at) <= ON_PORTAL;
    }
    let ab = sub(b, a);
    let ap = sub(at, a);
    let along = (ab[0] * ap[0] + ab[1] * ap[1]) / length;
    let off = cross_z(ab, ap).abs() / length;
    off <= ON_PORTAL && (-ON_PORTAL..=length + ON_PORTAL).contains(&along)
}

impl Face {
    /// Whether `point`'s x and y fall inside the face (edges included, a
    /// hair beyond), seen from above.
    fn holds(&self, point: Vec3) -> bool {
        self.height_at(point).is_some()
    }

    /// Whether the face is narrower, seen from above, than the column
    /// `mark` looks over its points with (`SLIVER`): twice its area over
    /// its longest edge.
    fn sliver(&self) -> bool {
        let [a, b, c] = self.corners;
        let area = cross_z(sub(b, a), sub(c, a)).abs();
        area < SLIVER * self.longest()
    }

    /// Its longest edge's length, seen from above (metres).
    fn longest(&self) -> f32 {
        let [a, b, c] = self.corners;
        flat_length(a, b)
            .fmax(flat_length(b, c))
            .fmax(flat_length(c, a))
    }

    /// Points spread evenly over it, each standing for as much of its area:
    /// the middles of the triangles it splits into, `SPREAD` metres or less
    /// along an edge, and each edge in at most `SPREAD_PARTS` parts.
    fn spread(&self) -> Vec<Vec3> {
        let n = (self.longest() / SPREAD).ceil().clamp(1.0, SPREAD_PARTS) as u32;
        let [a, b, c] = self.corners;
        let at = |(i, j, k): (f32, f32, f32)| -> Vec3 {
            std::array::from_fn(|axis| (a[axis] * i + b[axis] * j + c[axis] * k) / n as f32)
        };
        let mut points = Vec::with_capacity((n * n) as usize);
        for i in 0..n {
            for j in 0..n - i {
                let k = n - 1 - i - j;
                points.push(at((
                    i as f32 + 1.0 / 3.0,
                    j as f32 + 1.0 / 3.0,
                    k as f32 + 1.0 / 3.0,
                )));
                if k > 0 {
                    points.push(at((
                        i as f32 + 2.0 / 3.0,
                        j as f32 + 2.0 / 3.0,
                        k as f32 - 1.0 / 3.0,
                    )));
                }
            }
        }
        points
    }

    /// The face's height at `point`'s x and y, if they fall inside it
    /// (edges included, a hair beyond).
    fn height_at(&self, point: Vec3) -> Option<f32> {
        let [a, b, c] = self.corners;
        let area = cross_z(sub(b, a), sub(c, a));
        let u = cross_z(sub(c, b), sub(point, b)) / area;
        let v = cross_z(sub(a, c), sub(point, c)) / area;
        let w = 1.0 - u - v;
        let slack = -1e-4;
        (u >= slack && v >= slack && w >= slack).then(|| u * a[2] + v * b[2] + w * c[2])
    }

    /// The point of this face nearest `point`, seen from above, at the
    /// face's height there.
    fn nearest_to(&self, point: Vec3) -> Vec3 {
        if let Some(z) = self.height_at(point) {
            return [point[0], point[1], z];
        }
        let [a, b, c] = self.corners;
        [(a, b), (b, c), (c, a)]
            .into_iter()
            .map(|(from, to)| {
                let edge = sub(to, from);
                let length = edge[0] * edge[0] + edge[1] * edge[1];
                let along = sub(point, from);
                let t = ((along[0] * edge[0] + along[1] * edge[1]) / length.fmax(f32::EPSILON))
                    .clamp(0.0, 1.0);
                lerp(from, to, t)
            })
            .min_by(|p, q| flat_length(*p, point).total_cmp(&flat_length(*q, point)))
            .unwrap_or(self.centre)
    }
}

/// Where two edges lie along each other for `bridge`: nearly the same way
/// (within about 10 degrees), the second at most `across` from the first's
/// line seen from above, sharing a stretch at least a body's width long
/// (`radius` either side), at most `rise` apart in height along it. Gives
/// the stretch on the first edge (as it runs) and a way to find the point
/// of the second edge across from a point of the first.
#[allow(clippy::type_complexity)]
fn alongside(
    (a, b): (Vec3, Vec3),
    (c, d): (Vec3, Vec3),
    across: f32,
    rise: f32,
    radius: f32,
) -> Option<(Vec3, Vec3, impl Fn(Vec3) -> Vec3)> {
    let length = flat_length(a, b);
    let (ab, cd) = (sub(b, a), sub(d, c));
    let other = flat_length(c, d);
    if length <= 0.0 || other <= 0.0 {
        return None;
    }
    // Nearly parallel, either way round.
    if cross_z(ab, cd).abs() > 0.17 * length * other {
        return None;
    }
    let off = |p: Vec3| cross_z(ab, sub(p, a)) / length;
    let (oc, od) = (off(c), off(d));
    if oc.abs() > across || od.abs() > across || oc * od < -1e-6 {
        return None;
    }
    let along = move |p: Vec3| (ab[0] * (p[0] - a[0]) + ab[1] * (p[1] - a[1])) / length;
    let (tc, td) = (along(c), along(d));
    let (start, end) = (tc.fmin(td).fmax(0.0), tc.fmax(td).fmin(length));
    if end - start < 2.0 * radius {
        return None;
    }
    let (from, to) = (lerp(a, b, start / length), lerp(a, b, end / length));
    // The second edge's point across from a point of the first.
    let onto = move |p: Vec3| {
        let t = ((along(p) - tc) / (td - tc)).clamp(0.0, 1.0);
        lerp(c, d, t)
    };
    let higher = [from, to].map(|p| (onto(p)[2] - p[2]).abs());
    if higher.iter().any(|gap| *gap > rise) {
        return None;
    }
    Some((from, to, onto))
}

/// Whether a standing body steps from the floor at `from` to the floor at
/// `to` (metres) in `level`: a body's box (`radius` either side), from a
/// step (`rise`) over the higher floor to a head's height, moves from a
/// little before `from` to a little past `to` without meeting anything
/// solid. Where the two points are one, the body moves a little either
/// way across the line they lie on.
fn stepped_over(level: &crate::Level, from: Vec3, to: Vec3, radius: f32, rise: f32) -> bool {
    use crate::CollisionWorld;
    let floor = from[2].fmax(to[2]) + 0.01;
    let body = crate::Extents {
        mins: [-radius + 0.01, -radius + 0.01, rise],
        maxs: [radius - 0.01, radius - 0.01, 1.6],
    };
    let (x, y) = (to[0] - from[0], to[1] - from[1]);
    let length = (x * x + y * y).sqrt();
    if length < 0.01 {
        return false;
    }
    let (x, y) = (x / length, y / length);
    let start = [from[0] - x * 0.1, from[1] - y * 0.1, floor];
    let end = [to[0] + x * 0.1, to[1] + y * 0.1, floor];
    let trace = level.trace(start, end, &body, crate::Contents::PLAYER_SOLID);
    trace.fraction >= 1.0 && !trace.start_solid
}

/// A seam's join: the two faces, and the ends of the stretch they share as
/// the first face's edge runs.
type Join = (u32, u32, Vec3, Vec3);

/// The boundary edges that lie along each other (seams between rooms),
/// over the stretch they share: which of `boundary` joined, and the joins.
/// Two edges join when they are at most `seam_rise` apart in height.
fn seams(boundary: &[Edge], seam_rise: f32) -> (Vec<bool>, Vec<Join>) {
    let mut cells: BTreeMap<(i32, i32), Vec<usize>> = BTreeMap::new();
    for (at, (_, a, b)) in boundary.iter().enumerate() {
        let (low, high) = (
            cell(a[0].fmin(b[0]), a[1].fmin(b[1])),
            cell(a[0].fmax(b[0]), a[1].fmax(b[1])),
        );
        for x in low.0..=high.0 {
            for y in low.1..=high.1 {
                cells.entry((x, y)).or_default().push(at);
            }
        }
    }
    let mut pairs = BTreeMap::new();
    for near in cells.values() {
        for (i, &one) in near.iter().enumerate() {
            for &other in &near[i + 1..] {
                pairs.insert((one.min(other), one.max(other)), ());
            }
        }
    }
    let mut stitched = vec![false; boundary.len()];
    let mut joins = Vec::new();
    for (one, other) in pairs.into_keys() {
        let (face, a, b) = boundary[one];
        let (theirs, c, d) = boundary[other];
        if face == theirs {
            continue;
        }
        if let Some((from, to)) = overlap(a, b, c, d, seam_rise) {
            joins.push((face, theirs, from, to));
            stitched[one] = true;
            stitched[other] = true;
        }
    }
    (stitched, joins)
}

/// The edges of `boundary` that no seam joined (`stitched`): walls.
fn unjoined(boundary: &[Edge], stitched: &[bool]) -> Vec<Edge> {
    (boundary.iter().zip(stitched))
        .filter(|(_, seamed)| !**seamed)
        .map(|(edge, _)| *edge)
        .collect()
}

/// The stretch two segments share when they lie along one line (within
/// `SEAM_OFF` of it), overlap by `SEAM_OVERLAP` or more and are at most
/// `seam_rise` apart in height there: its ends, as `a`–`b` runs.
fn overlap(a: Vec3, b: Vec3, c: Vec3, d: Vec3, seam_rise: f32) -> Option<(Vec3, Vec3)> {
    let length = flat_length(a, b);
    if length < SEAM_OVERLAP {
        return None;
    }
    let along = |p: Vec3| {
        let ab = sub(b, a);
        let ap = sub(p, a);
        (ab[0] * ap[0] + ab[1] * ap[1]) / length
    };
    let off = |p: Vec3| cross_z(sub(b, a), sub(p, a)).abs() / length;
    if off(c) > SEAM_OFF || off(d) > SEAM_OFF {
        return None;
    }
    let (tc, td) = (along(c), along(d));
    let (low, high) = (tc.fmin(td).fmax(0.0), tc.fmax(td).fmin(length));
    if high - low < SEAM_OVERLAP {
        return None;
    }
    let (from, to) = (lerp(a, b, low / length), lerp(a, b, high / length));
    // Their heights at the shared stretch's ends.
    let height = |p: Vec3| {
        let t = (along(p) - tc) / (td - tc);
        c[2] + (d[2] - c[2]) * t
    };
    let rise = (height(from) - from[2])
        .abs()
        .fmax((height(to) - to[2]).abs());
    (rise <= seam_rise).then_some((from, to))
}
