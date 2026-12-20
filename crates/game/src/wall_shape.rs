//! Real relief on rock walls. KOTOR's cliffs are a few large flat
//! triangles, so a rock material painted on them (`surface_walls`) looks
//! flat from the side however deep its normal map is: nothing sticks out
//! of the plane and the wall's outline stays straight. Here each rock wall
//! triangle is cut into small pieces and pushed into the rock, in bulges
//! and in layers. `kjk bake-walls` does it once for an area and writes the
//! result into a mod folder (`wall_bake`), which the game draws.
//!
//! The rock is only ever pushed in, so the paths, the walkmesh and what
//! stops a character stay where they were. The one exception is a pile of
//! soil at the foot of the wall (`soil_out`): the floor's soil seems to rise
//! against the rock, as if the rock had sunk into it. It stands up to
//! `SOIL_OUT_M` out over the floor, which only the eye sees. Where a rock wall
//! meets any other room face (the floor, a wall of another texture) it
//! does not move, and the push fades in over `FOOT_M` from that face, so
//! no gap opens between the wall and what it meets. That holds too where
//! KOTOR's wall goes on below the floor, which it often does: the floor's
//! edge would otherwise stand in the air in front of the moved wall.
//!
//! Neighbouring wall meshes must move alike, or cracks open between them.
//! So everything is decided from places in the game's space alone: a
//! corner moves along the mean of the normals of every rock wall face that
//! meets there (`AreaShape::build`, across the whole area), the push's
//! depth is a noise of the place, and an edge is cut by its length alone,
//! at its middle, so two triangles that share an edge cut it alike.

use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};

use bevy::math::{Mat4, Vec3, Vec4};

/// The size of the cells that sort the faces a wall stays on, in metres:
/// no fade reaches farther.
const FADE_M: f32 = 1.25;
/// Over how many metres from another face the push fades in. A longer fade
/// left a smooth band at the foot of every wall, which read as a plinth the
/// rock stood on, not as rock running into the floor.
const FOOT_M: f32 = 0.3;
/// Corners closer than this, in metres, are the same corner.
const WELD_M: f32 = 0.005;
/// How much the beds rise per metre along the game's X and Y.
const DIP: [f32; 2] = [0.07, 0.035];
/// The bank of soil pushed from the path against the foot of a wall: how
/// far it stands out over the floor, and how high it rises against the rock
/// on average (varying organically along the wall with 3D noise).
pub const SOIL_OUT_M: f32 = 0.28;
pub const SOIL_HEIGHT_M: f32 = 0.26;
/// How far the bottom edge of the soil bank tucks beneath the floor plane,
/// in metres, so it never floats or shows gaps along the path edge.
pub const SOIL_SINK: f32 = 0.025;
/// A rock wall face whose normal points up more than this smoothly sheds
/// vertical cliff strata and reads as soil-covered ground.
const GENTLE_LO: f32 = 0.68;
const GENTLE_HI: f32 = 0.85;
/// Edges within this distance (metres) of the floor are subdivided to half
/// the normal step so the soil bank's curve stays smooth and organic.
const BANK_REFINE_M: f32 = 0.65;
/// The most times a triangle is halved, so a huge one cannot make
/// millions of pieces.
const MOST_SPLITS: u32 = 10;

/// How the rock walls are shaped: from the rock's settings
/// (`surface_walls::Rock`).
#[derive(Clone, Copy, Debug)]
pub struct Shape {
    pub depth: f32,
    pub size: f32,
    pub layer: f32,
    pub step: f32,
    pub bank_width: f32,
    pub bank_height: f32,
}

/// What the whole area tells each wall mesh: the mean normal of the rock
/// wall faces at each corner, and the faces a wall stays on or piles soil
/// against.
pub struct AreaShape {
    pub shape: Shape,
    /// The textures whose room faces are rock walls, in lower case.
    textures: Vec<String>,
    normals: HashMap<[i32; 3], Vec3>,
    /// The direction the rock faces, smoothed over `FIELD_REACH_M`, on a
    /// grid of `FIELD_CELL_M` (`direction_field`).
    field: HashMap<[i32; 3], Vec4>,
    /// The box around the rock walls, in the game's space.
    rock_box: (Vec3, Vec3),
    /// How far each place is from the walkable ground (`walkable`), which
    /// sets how finely the rock is cut there. None cuts it all at `step`.
    reach: Option<ReachGrid>,
    /// Every room face that is not a rock wall: the wall stays put where it
    /// meets one. Those of the floor (the ground system's textures) are
    /// marked: the foot of a wall blends into them.
    faces: Faces,
    /// Where the rock keeps KOTOR's place around a generated trunk's foot
    /// (`holding`). Empty for an area with no generated trunk.
    holds: Vec<Hold>,
}

/// The rock around the foot of a trunk that a generator made. KOTOR planted
/// some trees at a rock's edge with part of the trunk inside its rock, and
/// pushing that rock in uncovers the trunk, which then hangs over the drop.
/// The rock within `HOLD_M` of the trunk's side, from `HOLD_BELOW_M` under
/// its foot up to its fork, is not pushed at all, and the push comes back
/// over the next `HOLD_FADE_M`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hold {
    /// The trunk's foot and axis, in the game's space.
    pub foot: Vec3,
    pub axis: Vec3,
    /// The trunk's radius at 1.3 m over its foot, in metres.
    pub radius: f32,
    /// How high its fork is over the foot, along the axis, in metres.
    pub fork: f32,
}

/// How far from a trunk's side the rock is held, in metres.
const HOLD_M: f32 = 1.0;
/// Over how many metres past the held rock the push comes back.
const HOLD_FADE_M: f32 = 1.5;
/// How far under a trunk's foot the rock is held, in metres.
const HOLD_BELOW_M: f32 = 2.0;

impl Hold {
    /// How much of the push the rock at `p` takes, from 0 (held) to 1.
    fn share(&self, p: Vec3) -> f32 {
        let d = p - self.foot;
        let along = d.dot(self.axis);
        let side = (d - self.axis * along).length() - self.radius - HOLD_M;
        let below = -HOLD_BELOW_M - along;
        let above = along - self.fork;
        let out = side.max(below).max(above);
        smooth(0.0, HOLD_FADE_M, out)
    }
}

/// A room face that is not a rock wall.
struct Face {
    corners: [Vec3; 3],
    /// Its normal turned upwards, for `Near::above`.
    up: Vec3,
    /// The lowest cell of `FADE_M` its box reaches, which decides which of
    /// two faces at the same distance `Near::above` reads (`Faces::near`).
    lo: [i32; 3],
    floor: bool,
}

/// The faces near the walls, sorted into cells of `FADE_M`. A cell holds
/// every face whose box comes within `FADE_M` of it, so one cell answers a
/// search. Only the cells a shaped wall can search are made: a search from
/// any other cell goes through every face, and is counted (`outside`).
struct Faces {
    faces: Vec<Face>,
    cells: HashMap<[i32; 3], Vec<u32>>,
    outside: AtomicUsize,
}

/// What lies within `FADE_M` of a place: the distance to the nearest face,
/// the distance to the nearest face of the floor (both `FADE_M` when none
/// is that close), the signed height above that floor face (`floor_z`), and
/// the continuous effective distance along the bank (`floor_eff`, equal to
/// `floor` above the floor plane and to horizontal distance below it).
struct Near {
    pinned: f32,
    floor: f32,
    floor_z: f32,
    floor_eff: f32,
}

impl Faces {
    /// What lies within `FADE_M` of `p`.
    ///
    /// The cells of the first version of this code searched the 27 cells
    /// around `p` and took the first face they met at the smallest
    /// distance. A wall corner on a corner of the floor is at distance 0
    /// from several floor faces, and `floor_z` depends on which one counts,
    /// so the same face is chosen here: the one whose box reaches the
    /// first of those cells (in X, then Y, then Z order), then the one
    /// added first.
    fn near(&self, p: Vec3) -> Near {
        let c = cell_key(p);
        match self.cells.get(&c) {
            Some(ids) => self.near_among(p, c, ids.iter().map(|&i| i as usize)),
            None => {
                self.outside.fetch_add(1, Ordering::Relaxed);
                self.near_among(p, c, 0..self.faces.len())
            }
        }
    }

    fn near_among(&self, p: Vec3, c: [i32; 3], ids: impl Iterator<Item = usize>) -> Near {
        let mut near = Near {
            pinned: FADE_M,
            floor: FADE_M,
            floor_z: FADE_M,
            floor_eff: FADE_M,
        };
        let mut best: Option<(f32, [i32; 3], usize)> = None;
        for i in ids {
            let face = &self.faces[i];
            let closest = triangle_closest(p, &face.corners);
            let v = p - closest;
            let d = v.length();
            near.pinned = near.pinned.min(d);
            if !face.floor {
                continue;
            }
            near.floor = near.floor.min(d);
            if d < FADE_M {
                let first = [0, 1, 2].map(|a| (face.lo[a] - c[a]).max(-1));
                let better =
                    best.is_none_or(|(bd, bf, bi)| d < bd || (d == bd && (first, i) < (bf, bi)));
                if better {
                    best = Some((d, first, i));
                    let z_rel = v.dot(face.up);
                    near.floor_z = z_rel;
                    near.floor_eff = if z_rel >= 0.0 {
                        d
                    } else {
                        (v - face.up * z_rel).length()
                    };
                }
            }
        }
        near
    }
}

fn weld_key(p: Vec3) -> [i32; 3] {
    (p / WELD_M).round().as_ivec3().to_array()
}

fn cell_key(p: Vec3) -> [i32; 3] {
    (p / FADE_M).floor().as_ivec3().to_array()
}

/// Every cell of `FADE_M` from `lo` to `hi` that the slab within `reach` of
/// the plane of `t` crosses. A face whose plane is undefined, or a small
/// box, gives every cell of the box.
fn slab_cells(
    t: &[Vec3; 3],
    lo: [i32; 3],
    hi: [i32; 3],
    reach: f32,
    mut each: impl FnMut([i32; 3]),
) {
    if (0..3).any(|a| lo[a] > hi[a]) {
        return;
    }
    let volume: i64 = (0..3).map(|a| i64::from(hi[a] - lo[a]) + 1).product();
    let n = (t[1] - t[0]).cross(t[2] - t[0]);
    let length = n.length();
    if volume <= 64 || length.is_nan() || length <= 1e-9 {
        for x in lo[0]..=hi[0] {
            for y in lo[1]..=hi[1] {
                for z in lo[2]..=hi[2] {
                    each([x, y, z]);
                }
            }
        }
        return;
    }
    let n = n / length;
    let w = if n.x.abs() >= n.y.abs() && n.x.abs() >= n.z.abs() {
        0
    } else if n.y.abs() >= n.z.abs() {
        1
    } else {
        2
    };
    let (u, v) = ((w + 1) % 3, (w + 2) % 3);
    let plane = n.dot(t[0]);
    let span = reach / n[w].abs();
    for cu in lo[u]..=hi[u] {
        for cv in lo[v]..=hi[v] {
            let (mut low, mut high) = (f32::MAX, f32::MIN);
            for (du, dv) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                let pu = (cu + du) as f32 * FADE_M;
                let pv = (cv + dv) as f32 * FADE_M;
                let pw = (plane - n[u] * pu - n[v] * pv) / n[w];
                low = low.min(pw);
                high = high.max(pw);
            }
            let from = (((low - span) / FADE_M).floor() as i32).max(lo[w]);
            let to = (((high + span) / FADE_M).floor() as i32).min(hi[w]);
            for cw in from..=to {
                let mut cell = [0; 3];
                cell[u] = cu;
                cell[v] = cv;
                cell[w] = cw;
                each(cell);
            }
        }
    }
}

/// A room mesh as the area holds it: its triangles in the game's space.
pub struct RoomMesh<'a> {
    pub part: &'a asset_odyssey::model::MeshIr,
    pub to_game: Mat4,
}

impl RoomMesh<'_> {
    /// Its triangles in the game's space.
    fn triangles(&self) -> impl Iterator<Item = [Vec3; 3]> + '_ {
        let at = |i: u32| {
            self.to_game
                .transform_point3(Vec3::from_array(self.part.positions[i as usize]))
        };
        let count = self.part.positions.len();
        self.part
            .indices
            .as_chunks::<3>()
            .0
            .iter()
            .filter(move |t| t.iter().all(|&i| (i as usize) < count))
            .map(move |t| [at(t[0]), at(t[1]), at(t[2])])
    }
}

/// A shaped wall mesh, and how far each of its corners is from the floor
/// (`contact`), which `tangents` gives the shader.
pub struct Shaped {
    pub mesh: asset_odyssey::model::MeshIr,
    pub contact: Vec<f32>,
}

impl AreaShape {
    /// Reads every room mesh of the area (`rooms`), the rock walls among
    /// them by their texture (`textures`).
    /// `floor` names the ground's textures: the faces a wall's foot blends
    /// into. Without them, every face that is not a rock wall counts.
    /// `targets` are the meshes that will be shaped: only the faces near
    /// them are sorted into cells.
    pub fn build<'a>(
        shape: Shape,
        textures: &[String],
        floor: &[String],
        rooms: impl Iterator<Item = RoomMesh<'a>>,
        targets: &[RoomMesh],
    ) -> AreaShape {
        let textures: Vec<String> = textures.iter().map(|t| t.to_ascii_lowercase()).collect();
        let floor_textures: Vec<String> = floor.iter().map(|t| t.to_ascii_lowercase()).collect();
        let mut normals: HashMap<[i32; 3], Vec3> = HashMap::new();
        let mut faces: Vec<Face> = Vec::new();
        let mut rock: Vec<[Vec3; 3]> = Vec::new();
        for room in rooms {
            let wall = is_wall(&textures, room.part);
            let is_floor = floor_textures.is_empty() || is_wall(&floor_textures, room.part);
            for t in room.part.indices.as_chunks::<3>().0 {
                if t.iter().any(|&i| i as usize >= room.part.positions.len()) {
                    continue;
                }
                let at = |i: u32| {
                    room.to_game
                        .transform_point3(Vec3::from_array(room.part.positions[i as usize]))
                };
                let p = [at(t[0]), at(t[1]), at(t[2])];
                if wall {
                    let n = face_normal(room.part, room.to_game, t, p);
                    for q in p {
                        *normals.entry(weld_key(q)).or_default() += n;
                    }
                    rock.push(p);
                } else {
                    let n = (p[1] - p[0]).cross(p[2] - p[0]);
                    let up = if n.z < 0.0 { -n } else { n }.normalize_or(Vec3::Z);
                    faces.push(Face {
                        corners: p,
                        up,
                        lo: cell_key(p[0].min(p[1]).min(p[2])),
                        floor: is_floor,
                    });
                }
            }
        }
        // Every place a shaped corner searches from lies within `reach` of
        // its mesh: moved in by at most the depth, or out by the soil bank.
        let reach = shape.depth.max(0.0).max(shape.bank_width.max(0.0) * 2.1) + 0.5;
        let mut cells: HashMap<[i32; 3], Vec<u32>> = HashMap::new();
        for target in targets {
            for t in target.triangles() {
                let lo = cell_key(t[0].min(t[1]).min(t[2]) - Vec3::splat(reach));
                let hi = cell_key(t[0].max(t[1]).max(t[2]) + Vec3::splat(reach));
                slab_cells(&t, lo, hi, reach + 0.05, |c| {
                    cells.entry(c).or_default();
                });
            }
        }
        let mut lo = [i32::MAX; 3];
        let mut hi = [i32::MIN; 3];
        for c in cells.keys() {
            for a in 0..3 {
                lo[a] = lo[a].min(c[a]);
                hi[a] = hi[a].max(c[a]);
            }
        }
        let margin = Vec3::splat(FADE_M + 0.01);
        for (i, face) in faces.iter().enumerate() {
            let t = &face.corners;
            let from = cell_key(t[0].min(t[1]).min(t[2]) - margin);
            let to = cell_key(t[0].max(t[1]).max(t[2]) + margin);
            let from = [0, 1, 2].map(|a| from[a].max(lo[a]));
            let to = [0, 1, 2].map(|a| to[a].min(hi[a]));
            slab_cells(t, from, to, FADE_M + 0.05, |c| {
                if let Some(ids) = cells.get_mut(&c) {
                    ids.push(i as u32);
                }
            });
        }
        let field = direction_field(&rock);
        let rock_box = rock.iter().fold((Vec3::MAX, Vec3::MIN), |(lo, hi), t| {
            (
                lo.min(t[0]).min(t[1]).min(t[2]),
                hi.max(t[0]).max(t[1]).max(t[2]),
            )
        });
        AreaShape {
            shape,
            textures,
            normals,
            field,
            rock_box,
            reach: None,
            holds: Vec::new(),
            faces: Faces {
                faces,
                cells,
                outside: AtomicUsize::new(0),
            },
        }
    }

    /// Cuts the rock by its distance to `walk`, the area's walkable faces
    /// in the game's space: at `step` within `NEAR_WALK_M` of them, more
    /// coarsely farther away, and not at all past `FAR_WALK_M`. The camera
    /// never leaves the walkable ground by more than a few metres, so rock
    /// far from it is only ever seen from far.
    pub fn walkable(mut self, walk: &[[Vec3; 3]]) -> AreaShape {
        if !walk.is_empty() && self.rock_box.0.x <= self.rock_box.1.x {
            self.reach = Some(ReachGrid::new(self.rock_box, walk));
        }
        self
    }

    /// Holds the rock in KOTOR's place around the foot of each trunk of
    /// `holds` (`Hold`).
    pub fn holding(mut self, holds: Vec<Hold>) -> AreaShape {
        self.holds = holds;
        self
    }

    /// How much of the push the rock at `p` takes near the held trunks.
    fn held(&self, p: Vec3) -> f32 {
        self.holds.iter().fold(1.0, |share, h| share.min(h.share(p)))
    }

    /// The longest an edge whose middle is at `p` may stay uncut.
    fn step_at(&self, p: Vec3) -> f32 {
        let step = self.shape.step;
        let Some(reach) = &self.reach else {
            return step;
        };
        let d = reach.distance(p);
        if d > FAR_WALK_M {
            return f32::INFINITY;
        }
        let grow = 1.0 + ((d - NEAR_WALK_M) / NEAR_WALK_M).max(0.0);
        (step * grow).min(STEP_MOST_M.max(step))
    }

    /// Whether `part` is a rock wall this shapes.
    pub fn shapes(&self, part: &asset_odyssey::model::MeshIr) -> bool {
        self.shape.depth > 0.0 && is_wall(&self.textures, part)
    }

    /// How many searches came from a place no cell was made for, and went
    /// through every face. More than none means `build` was given the wrong
    /// targets; the shape is still right.
    pub fn searches_outside(&self) -> usize {
        self.faces.outside.load(Ordering::Relaxed)
    }

    /// The direction a corner at `p` (game space) moves out of the rock.
    fn normal_at(&self, p: Vec3, fallback: Vec3) -> Vec3 {
        self.normals
            .get(&weld_key(p))
            .and_then(|n| n.try_normalize())
            .unwrap_or(fallback)
    }

    /// The direction the rock at `p` moves in: the smoothed direction of
    /// every rock face around it (`direction_field`), so two meshes that
    /// overlap or touch move alike and no crack opens between them. Where
    /// the faces around disagree too much, as on a thin fin of rock, the
    /// corner keeps `own`.
    fn direction(&self, p: Vec3, own: Vec3) -> Vec3 {
        let sum = self.field_at(p);
        let dir = sum.truncate();
        if sum.w <= 0.0 || dir.length() < FIELD_AGREE * sum.w {
            return own;
        }
        let dir = dir.normalize();
        // Never turn a corner's push more than a right angle from its face.
        if dir.dot(own) <= 0.0 { own } else { dir }
    }

    /// The direction field at `p` (`direction_field`), blended between its
    /// eight nearest cells.
    fn field_at(&self, p: Vec3) -> Vec4 {
        let g = p / FIELD_CELL_M - Vec3::splat(0.5);
        let base = g.floor();
        let f = g - base;
        let mut sum = Vec4::ZERO;
        for corner in 0..8 {
            let o = Vec3::new(
                (corner & 1) as f32,
                ((corner >> 1) & 1) as f32,
                ((corner >> 2) & 1) as f32,
            );
            let w = (if o.x > 0.5 { f.x } else { 1.0 - f.x })
                * (if o.y > 0.5 { f.y } else { 1.0 - f.y })
                * (if o.z > 0.5 { f.z } else { 1.0 - f.z });
            let key = (base + o).as_ivec3().to_array();
            if let Some(v) = self.field.get(&key) {
                sum += *v * w;
            }
        }
        sum
    }

    /// How much of the push the rock at `p` can take, from 0 to 1. Where
    /// the rock faces around point the same way, all of it. Where they
    /// point apart, as on a slab or a fin thinner than the push, less, so
    /// its two sides cannot pass through each other and stick out as
    /// spikes.
    fn thick_share(&self, p: Vec3) -> f32 {
        let sum = self.field_at(p);
        if sum.w <= 0.0 {
            return 1.0;
        }
        smooth(0.3, 0.8, sum.truncate().length() / sum.w)
    }

    /// How high the soil bank rises against the rock at `p`.
    fn soil_height(&self, p: Vec3) -> f32 {
        if self.shape.bank_height <= 0.0 || self.shape.bank_width <= 0.0 {
            return 0.0;
        }
        let slow = fbm(p / 2.4 + Vec3::splat(41.0), 3);
        let detail = fbm(p / 0.9 + Vec3::splat(19.3), 2);
        self.shape.bank_height * (0.35 + 0.95 * slow + 0.30 * detail)
    }

    /// How far the soil bank reaches out over the path at `p`.
    fn soil_width(&self, p: Vec3, h: f32) -> f32 {
        if self.shape.bank_width <= 0.0 || self.shape.bank_height <= 0.0 {
            return 0.0;
        }
        // Strong pinch-and-swell along the wall so it reads as irregular
        // kicked-up dirt drifts rather than a continuous curb.
        let drift = smooth(0.18, 0.82, fbm(p / 2.1 + Vec3::splat(13.7), 3));
        let clump = fbm(p / 0.8 + Vec3::splat(57.2), 2);
        let swell = 0.20 + 1.15 * drift + 0.30 * clump;
        self.shape.bank_width * (0.60 + 0.40 * (h / self.shape.bank_height)) * swell
    }

    /// Distance from the floor within which wall triangles refine to half
    /// the normal step so the soil bank's curve stays smooth.
    fn bank_refine_m(&self) -> f32 {
        if self.shape.bank_width > 0.0 && self.shape.bank_height > 0.0 {
            (self.shape.bank_height * (BANK_REFINE_M / SOIL_HEIGHT_M)).min(FADE_M)
        } else {
            0.0
        }
    }

    /// The 3D displacement of the soil bank at `p` (game space) along the
    /// horizontal outward direction `level`, and the bottom floor tuck.
    /// Feathers gently up from the path and curves steeper into the rock
    /// wall (no curb lip or trough behind it), and stays continuous across
    /// `floor_z = 0` so no saw-teeth or gaps form.
    fn soil_bank(&self, p: Vec3, level: Vec3, near: &Near) -> Vec3 {
        let h = self.soil_height(p);
        let d = near.floor_eff;
        if h <= 0.0 || d >= h {
            return Vec3::ZERO;
        }
        // Taper smoothly deep below the floor so a wall extending far
        // beneath a sloping floor never pokes back through it, while staying
        // 100% continuous across `floor_z = 0`.
        let under = smooth(-0.38, -0.05, near.floor_z);
        if under <= 0.0 {
            return Vec3::ZERO;
        }
        let u = (d / h).clamp(0.0, 1.0);
        let t = 1.0 - u;
        let w = self.soil_width(p, h);
        // Feathered-toe dirt bank: gentle ~30 deg rise off the path
        // (`f'(1) = 1.45`), curving steeper up against the rock (`f'(0) = 0.55`).
        let profile = t * (0.55 + 0.45 * t);
        let arch = 4.0 * u * (1.0 - u);
        let tuck = -SOIL_SINK * smooth(0.75, 1.0, t);
        // Small irregular dirt clods along the bank's face.
        let lumps = (fbm(p / 0.42 + Vec3::splat(73.1), 3) - 0.5) * 0.07 * arch;
        let out = (w * profile + lumps).max(0.0);
        let up = tuck + 0.35 * lumps;
        (level * out + Vec3::Z * up) * under
    }

    /// How far `p` stands from the floor against twice its bank's height,
    /// from 0 on the floor to 1: the bank ends at 0.5. Gentle rock slopes
    /// smoothly blend into loose soil so they do not read as steep cliff.
    fn contact_at(&self, p: Vec3, n: Vec3, near: &Near) -> f32 {
        let h = self.soil_height(p);
        let base = if h > 0.0 {
            (near.floor_eff / (2.0 * h)).clamp(0.0, 1.0)
        } else {
            1.0
        };
        let gentle = smooth(GENTLE_LO, GENTLE_HI, n.z);
        // Gentle ground slopes stay loose soil (`0.36`), while the pushed-up
        // bank along the path stays dark packed soil (`< 0.35`).
        base.min(1.0 - 0.64 * gentle)
    }

    /// How far `p` stands from the floor (for unshaped walls).
    fn contact(&self, p: Vec3) -> f32 {
        let near = self.faces.near(p);
        let n = self.normal_at(p, Vec3::X);
        self.contact_at(p, n, &near)
    }

    /// How many metres the rock at `p` is pushed in, `pinned` metres from
    /// the nearest face that is not a rock wall.
    fn depth(&self, p: Vec3, pinned: f32) -> f32 {
        let s = self.shape;
        let bulge = fbm(p / s.size, 4);
        // Layers like stacked beds of rock, from about half to about one
        // and a half times `layer` high: the height is warped by a slow
        // noise of the height itself, which never turns it back. Their
        // lines wander a little across the wall, as real beds do.
        // The beds dip by about 4.5 degrees, so their lips do not all run
        // level with a camera at their height.
        let z = p.z + DIP[0] * p.x + DIP[1] * p.y;
        let wander = 0.8 * (fbm(p / (2.5 * s.size) + Vec3::splat(17.3), 3) - 0.5);
        // At each vertical joint the beds step up or down by up to 15 cm, so
        // a ledge does not run on as one line from block to block.
        let shift = 0.3 * (blocks(p, -1000.0) - 0.5) / s.layer;
        let bed = z / s.layer
            + 0.5 * (value(Vec3::new(z / (1.7 * s.layer), 3.7, 9.1)) - 0.5)
            + wander
            + shift;
        let k = bed.floor();
        let t = bed - k;
        // Each layer recedes towards its top, and the next one stands out
        // above it, so it casts a shadow on this one.
        let lip = smooth(0.82, 1.0, t);
        let slope = t * (1.0 - lip);
        // Vertical joints cut each layer into blocks 1 to 3 m long, every
        // layer's at other places, and each block stands at its own depth.
        let block = blocks(p, k) * (1.0 - lip) + blocks(p, k + 1.0) * lip;
        let beds =
            0.45 * block + 0.55 * slope * (0.5 + 0.5 * fbm(p / s.size + Vec3::splat(5.1), 2));
        // The push fades in over `FOOT_M` from the face the wall meets.
        let fade = (pinned / FOOT_M).clamp(0.0, 1.0);
        let fade = fade * fade * (3.0 - 2.0 * fade);
        s.depth * (0.35 * bulge + 0.65 * beds) * fade * self.thick_share(p) * self.held(p)
    }

    /// One corner `c` displaced in game space, the direction it was pushed
    /// in (`direction`, which touching meshes share), and its `contact`.
    fn displace(&self, c: &Corner) -> (Vec3, Vec3, f32) {
        let own = c.out;
        let n = self.direction(c.game, own);
        let here = self.faces.near(c.game);
        let h = self.soil_height(c.game);
        // Keep vertical cliff strata off gentle ground slopes and off the
        // lower belly of the soil bank; let the rock carve back cleanly as
        // it rises out of the bank's upper shoulder.
        let steep = 1.0 - smooth(GENTLE_LO, GENTLE_HI, own.z);
        let above_bank = if h > 0.0 {
            smooth(0.75 * h, 1.85 * h, here.floor_eff)
        } else {
            1.0
        };
        let d = self.depth(c.game, here.pinned) * steep * above_bank;
        let level = Vec3::new(n.x, n.y, 0.0).normalize_or(n);
        let bank = self.soil_bank(c.game, level, &here);
        let moved = c.game - n * d + bank;
        let contact = self.contact_at(c.game, own, &here);
        (moved, n, contact)
    }

    /// `contact` for each corner of `part`, unshaped (`to_game` taking it
    /// to the game's space): a rock wall that keeps its shape, because it
    /// carries a light per corner, still blends into the soil.
    pub fn contacts(&self, part: &asset_odyssey::model::MeshIr, to_game: Mat4) -> Vec<f32> {
        part.positions
            .iter()
            .map(|p| self.contact(to_game.transform_point3(Vec3::from_array(*p))))
            .collect()
    }

    /// `part` (in its node's space, `to_game` taking it to the game's) cut
    /// into pieces and pushed into the rock, with normals that follow the
    /// new shape.
    pub fn shaped(&self, part: &asset_odyssey::model::MeshIr, to_game: Mat4) -> Shaped {
        self.shape_all(&[RoomMesh { part, to_game }])
            .pop()
            .expect("one mesh in, one out")
    }

    /// Every mesh of `targets` shaped, as `shaped`, on every core.
    pub fn shape_all(&self, targets: &[RoomMesh]) -> Vec<Shaped> {
        let cut: Vec<Cut> = on_all_cores(targets.len(), 1, |i| self.cut_mesh(&targets[i]));
        let starts: Vec<usize> = cut
            .iter()
            .scan(0, |at, (verts, _)| {
                let start = *at;
                *at += verts.len();
                Some(start)
            })
            .collect();
        let total: usize = cut.iter().map(|(verts, _)| verts.len()).sum();
        let frames: Vec<(Mat4, Mat4)> = targets
            .iter()
            .map(|t| (t.to_game, t.to_game.inverse()))
            .collect();
        let owner = |k: usize| starts.partition_point(|&s| s <= k) - 1;
        let moved: Vec<(Vec3, Vec3, f32)> = on_all_cores(total, 1024, |k| {
            let m = owner(k);
            self.displace(&cut[m].0[k - starts[m]])
        });
        // Each corner's normal is the direction it was pushed in, turned by
        // as much as the push turned the surface around it: the change of
        // the area-weighted normal of the triangles around it, from before
        // the push to after. Both sums are welded across meshes by the
        // unmoved place, and the direction comes from the field that
        // touching meshes share, so two meshes stay lit alike along their
        // seam, and the soil bank's curve shades as it bends. Each mesh sums
        // its own corners on every core. Only corners on a mesh's open
        // edges can share a place with another corner, so only they are
        // welded through one table.
        let sums = on_all_cores(cut.len(), 1, |m| {
            let (verts, tris) = &cut[m];
            let base = starts[m];
            let mut before = vec![Vec3::ZERO; verts.len()];
            let mut after = vec![Vec3::ZERO; verts.len()];
            let mut edges: HashMap<(u32, u32), u32> = HashMap::with_capacity(tris.len() * 2);
            for &[i0, i1, i2] in tris {
                let (a, b, c) = (i0 as usize, i1 as usize, i2 as usize);
                let orig_n = (verts[b].game - verts[a].game).cross(verts[c].game - verts[a].game);
                let ref_out = verts[a].out + verts[b].out + verts[c].out;
                let sign = if orig_n.dot(ref_out) < 0.0 { -1.0 } else { 1.0 };
                let (p0, p1, p2) = (moved[base + a].0, moved[base + b].0, moved[base + c].0);
                let moved_n = (p1 - p0).cross(p2 - p0) * sign;
                for idx in [a, b, c] {
                    before[idx] += orig_n * sign;
                    after[idx] += moved_n;
                }
                for (x, y) in [(i0, i1), (i1, i2), (i2, i0)] {
                    *edges.entry((x.min(y), x.max(y))).or_default() += 1;
                }
            }
            let mut open = vec![false; verts.len()];
            for ((x, y), n) in edges {
                if n == 1 {
                    open[x as usize] = true;
                    open[y as usize] = true;
                }
            }
            (before, after, open)
        });
        let mut welded: HashMap<[i32; 3], (Vec3, Vec3)> = HashMap::new();
        for (m, (before, after, open)) in sums.iter().enumerate() {
            for i in (0..open.len()).filter(|&i| open[i]) {
                let w = welded.entry(weld_key(cut[m].0[i].game)).or_default();
                w.0 += before[i];
                w.1 += after[i];
            }
        }
        let shaped: Vec<Shaped> = targets
            .iter()
            .enumerate()
            .zip(cut)
            .map(|((m, target), (verts, triangles))| {
                let part = target.part;
                let (_, to_local) = frames[m];
                let base = starts[m];
                let mut out = part.clone();
                out.positions.clear();
                out.normals.clear();
                out.uv1.clear();
                out.uv2.clear();
                let mut contact = Vec::with_capacity(verts.len());
                for (i, c) in verts.iter().enumerate() {
                    let (moved_game, dir, at) = moved[base + i];
                    let (before, after, open) = &sums[m];
                    let (was, now) = if open[i] {
                        welded[&weld_key(c.game)]
                    } else {
                        (before[i], after[i])
                    };
                    let (was, now) = (was.normalize_or(dir), now.normalize_or(dir));
                    let normal = (dir + now - was).normalize_or(dir);
                    out.positions
                        .push(to_local.transform_point3(moved_game).to_array());
                    out.normals.push(
                        to_local
                            .transform_vector3(normal)
                            .normalize_or_zero()
                            .to_array(),
                    );
                    out.uv1.push(c.uv1);
                    out.uv2.push(c.uv2);
                    contact.push(at);
                }
                if part.uv1.len() != part.positions.len() {
                    out.uv1.clear();
                }
                if part.uv2.len() != part.positions.len() {
                    out.uv2.clear();
                }
                out.indices = triangles.into_iter().flatten().collect();
                Shaped { mesh: out, contact }
            })
            .collect();
        on_all_cores(shaped.len(), 1, |i| {
            simplify(&shaped[i], targets[i].to_game)
        })
    }

    /// The corners and triangles of `target` cut to the step (and half step
    /// near the floor for a smooth soil bank curve).
    fn cut_mesh(&self, target: &RoomMesh) -> Cut {
        let (part, to_game) = (target.part, target.to_game);
        let count = part.positions.len();
        let has_normals = part.normals.len() == count;
        let has_uv1 = part.uv1.len() == count;
        let has_uv2 = part.uv2.len() == count;
        let refine = self.bank_refine_m();
        let mut verts: Vec<Corner> = (0..count)
            .map(|i| {
                let local = Vec3::from_array(part.positions[i]);
                let game = to_game.transform_point3(local);
                let own = if has_normals {
                    to_game
                        .transform_vector3(Vec3::from_array(part.normals[i]))
                        .normalize_or_zero()
                } else {
                    Vec3::ZERO
                };
                Corner {
                    game,
                    out: self.normal_at(game, own),
                    uv1: if has_uv1 { part.uv1[i] } else { [0.0; 2] },
                    uv2: if has_uv2 { part.uv2[i] } else { [0.0; 2] },
                    near_floor: refine > 0.0 && self.faces.near(game).floor < refine,
                }
            })
            .collect();
        let mut middles: HashMap<(u32, u32), u32> = HashMap::new();
        let mut triangles: Vec<[u32; 3]> = Vec::new();
        for t in part.indices.as_chunks::<3>().0 {
            if t.iter().all(|&i| (i as usize) < count) {
                self.cut(
                    [t[0], t[1], t[2]],
                    &mut verts,
                    &mut middles,
                    &mut triangles,
                    0,
                );
            }
        }
        (verts, triangles)
    }

    /// Halves the edges of `t` longer than the step, then each piece again.
    fn cut(
        &self,
        t: [u32; 3],
        verts: &mut Vec<Corner>,
        middles: &mut HashMap<(u32, u32), u32>,
        out: &mut Vec<[u32; 3]>,
        depth: u32,
    ) {
        let long = |a: u32, b: u32, verts: &Vec<Corner>| {
            let (ua, ub) = (verts[a as usize], verts[b as usize]);
            let mut step = self.step_at((ua.game + ub.game) * 0.5);
            if ua.near_floor || ub.near_floor {
                step = step.min(self.shape.step * 0.5);
            }
            depth < MOST_SPLITS && ua.game.distance(ub.game) > step
        };
        let split = [
            long(t[0], t[1], verts),
            long(t[1], t[2], verts),
            long(t[2], t[0], verts),
        ];
        let n = split.iter().filter(|s| **s).count();
        if n == 0 {
            out.push(t);
            return;
        }
        // Turn the triangle so its first edge is split, and with two split
        // edges so the unsplit one is the last.
        let turn = match split {
            [true, true, false] | [true, false, false] | [true, true, true] => 0,
            [false, true, true] | [false, true, false] => 1,
            [true, false, true] | [false, false, true] => 2,
            [false, false, false] => unreachable!(),
        };
        let [a, b, c] = [t[turn], t[(turn + 1) % 3], t[(turn + 2) % 3]];
        let mut mid = |p: u32, q: u32, verts: &mut Vec<Corner>| {
            let key = (p.min(q), p.max(q));
            *middles.entry(key).or_insert_with(|| {
                let (u, v) = (verts[key.0 as usize], verts[key.1 as usize]);
                let mut m = Corner::middle(&u, &v);
                let refine = self.bank_refine_m();
                m.near_floor = refine > 0.0 && self.faces.near(m.game).floor < refine;
                verts.push(m);
                verts.len() as u32 - 1
            })
        };
        let pieces: Vec<[u32; 3]> = match n {
            1 => {
                let ab = mid(a, b, verts);
                vec![[a, ab, c], [ab, b, c]]
            }
            2 => {
                let ab = mid(a, b, verts);
                let bc = mid(b, c, verts);
                vec![[ab, b, bc], [a, ab, bc], [a, bc, c]]
            }
            _ => {
                let ab = mid(a, b, verts);
                let bc = mid(b, c, verts);
                let ca = mid(c, a, verts);
                vec![[a, ab, ca], [ab, b, bc], [ca, bc, c], [ab, bc, ca]]
            }
        };
        for piece in pieces {
            self.cut(piece, verts, middles, out, depth + 1);
        }
    }
}

/// A mesh cut to the step: its corners and its triangles.
type Cut = (Vec<Corner>, Vec<[u32; 3]>);

#[derive(Clone, Copy)]
struct Corner {
    game: Vec3,
    out: Vec3,
    uv1: [f32; 2],
    uv2: [f32; 2],
    near_floor: bool,
}

impl Corner {
    /// The middle of the edge from `u` to `v`, the same whichever way it is
    /// walked.
    fn middle(u: &Corner, v: &Corner) -> Corner {
        let half = |a: [f32; 2], b: [f32; 2]| [(a[0] + b[0]) * 0.5, (a[1] + b[1]) * 0.5];
        Corner {
            game: (u.game + v.game) * 0.5,
            out: (u.out + v.out).normalize_or(u.out),
            uv1: half(u.uv1, v.uv1),
            uv2: half(u.uv2, v.uv2),
            near_floor: u.near_floor || v.near_floor,
        }
    }
}

/// The tangents the shader reads a wall's `contact` from: W carries it,
/// and XYZ is any direction along the surface, which nothing reads.
pub fn tangents(normals: &[[f32; 3]], contact: &[f32]) -> Vec<[f32; 4]> {
    let has_normals = normals.len() == contact.len();
    contact
        .iter()
        .enumerate()
        .map(|(i, &c)| {
            let n = if has_normals {
                Vec3::from_array(normals[i])
            } else {
                Vec3::Z
            };
            let along = n.cross(Vec3::Z).try_normalize().unwrap_or(Vec3::X);
            [along.x, along.y, along.z, c]
        })
        .collect()
}

/// `work` for every number below `count`, on every core, `chunk` numbers
/// at a time, in order.
pub(crate) fn on_all_cores<T: Send>(
    count: usize,
    chunk: usize,
    work: impl Fn(usize) -> T + Sync,
) -> Vec<T> {
    let threads = std::thread::available_parallelism().map_or(1, std::num::NonZero::get);
    if threads == 1 || count <= chunk {
        return (0..count).map(work).collect();
    }
    let next = AtomicUsize::new(0);
    let mut done: Vec<(usize, Vec<T>)> = std::thread::scope(|scope| {
        let workers: Vec<_> = (0..threads.min(count.div_ceil(chunk)))
            .map(|_| {
                scope.spawn(|| {
                    let mut done = Vec::new();
                    loop {
                        let from = next.fetch_add(chunk, Ordering::Relaxed);
                        if from >= count {
                            return done;
                        }
                        done.push((
                            from,
                            (from..(from + chunk).min(count))
                                .map(&work)
                                .collect::<Vec<T>>(),
                        ));
                    }
                })
            })
            .collect();
        workers
            .into_iter()
            .flat_map(|worker| {
                worker
                    .join()
                    .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
            })
            .collect()
    });
    done.sort_by_key(|(from, _)| *from);
    done.into_iter().flat_map(|(_, part)| part).collect()
}

fn is_wall(textures: &[String], part: &asset_odyssey::model::MeshIr) -> bool {
    part.texture
        .as_deref()
        .is_some_and(|t| textures.iter().any(|w| w.eq_ignore_ascii_case(t)))
}

/// A face's normal in the game's space, area weighted, turned to agree
/// with the mesh's own normals where it has them.
fn face_normal(
    part: &asset_odyssey::model::MeshIr,
    to_game: Mat4,
    t: &[u32],
    p: [Vec3; 3],
) -> Vec3 {
    let n = (p[1] - p[0]).cross(p[2] - p[0]);
    if part.normals.len() == part.positions.len() {
        let own: Vec3 = t
            .iter()
            .map(|&i| to_game.transform_vector3(Vec3::from_array(part.normals[i as usize])))
            .sum();
        if own.dot(n) < 0.0 {
            return -n;
        }
    }
    n
}

/// How far the simplified rock may stray from the shaped rock, in metres.
const SIMPLIFY_ERROR_M: f32 = 0.02;
/// How much a change of a corner's normal counts in the simplification,
/// against a metre of its place.
const SIMPLIFY_NORMAL_WEIGHT: f32 = 0.05;
/// How much a change of a corner's `contact` (the soil at the foot of the
/// wall) counts, against a metre of its place.
const SIMPLIFY_CONTACT_WEIGHT: f32 = 0.5;

/// `shaped` with as few triangles as keep every point of it within
/// `SIMPLIFY_ERROR_M` of where the shaping put it, its normals and its
/// soil nearly as they were, and its open edges where they were. The
/// shaping cuts flat stretches as finely as ledges and joints; this takes
/// back the pieces that only lie flat. Locking the open edges keeps the
/// seams between meshes and the foot of the wall still, so no crack opens.
fn simplify(shaped: &Shaped, to_game: Mat4) -> Shaped {
    let mesh = &shaped.mesh;
    let n = mesh.positions.len();
    if n < 3 || mesh.indices.len() < 3 || shaped.contact.len() != n {
        return Shaped {
            mesh: mesh.clone(),
            contact: shaped.contact.clone(),
        };
    }
    let game: Vec<[f32; 3]> = mesh
        .positions
        .iter()
        .map(|p| to_game.transform_point3(Vec3::from_array(*p)).to_array())
        .collect();
    let has_normals = mesh.normals.len() == n;
    let mut attributes = Vec::with_capacity(n * 4);
    for i in 0..n {
        let normal = if has_normals {
            mesh.normals[i]
        } else {
            [0.0; 3]
        };
        attributes.extend_from_slice(&[normal[0], normal[1], normal[2], shaped.contact[i]]);
    }
    let weights = [
        SIMPLIFY_NORMAL_WEIGHT,
        SIMPLIFY_NORMAL_WEIGHT,
        SIMPLIFY_NORMAL_WEIGHT,
        SIMPLIFY_CONTACT_WEIGHT,
    ];
    let locks = vec![false; n];
    let indices = meshopt::simplify_with_attributes_and_locks_decoder(
        &mesh.indices,
        &game,
        &attributes,
        &weights,
        4 * std::mem::size_of::<f32>(),
        &locks,
        0,
        SIMPLIFY_ERROR_M,
        meshopt::SimplifyOptions::LockBorder | meshopt::SimplifyOptions::ErrorAbsolute,
        None,
    );
    // In the order the graphics card's vertex cache takes best, which the
    // bake's index codec also packs best (`wall_bake::Bake::encode`). The
    // corners below then come in the order the triangles first use them.
    let indices = meshopt::optimize_vertex_cache(&indices, n);
    // Keep only the corners the simplified triangles use, in the order
    // they first appear.
    let mut remap = vec![u32::MAX; n];
    let mut out = mesh.clone();
    out.positions.clear();
    out.normals.clear();
    out.uv1.clear();
    out.uv2.clear();
    let mut contact = Vec::new();
    let has_uv1 = mesh.uv1.len() == n;
    let has_uv2 = mesh.uv2.len() == n;
    out.indices = indices
        .iter()
        .map(|&i| {
            let i = i as usize;
            if remap[i] == u32::MAX {
                remap[i] = out.positions.len() as u32;
                out.positions.push(mesh.positions[i]);
                if has_normals {
                    out.normals.push(mesh.normals[i]);
                }
                if has_uv1 {
                    out.uv1.push(mesh.uv1[i]);
                }
                if has_uv2 {
                    out.uv2.push(mesh.uv2[i]);
                }
                contact.push(shaped.contact[i]);
            }
            remap[i]
        })
        .collect();
    Shaped { mesh: out, contact }
}

/// Within this many metres of the walkable ground, rock is cut at the
/// rock's `step`.
const NEAR_WALK_M: f32 = 10.0;
/// Past this many metres from the walkable ground, rock is not cut at all.
const FAR_WALK_M: f32 = 200.0;
/// The longest piece any rock is cut into, in metres.
const STEP_MOST_M: f32 = 3.0;
/// The most cells the distance grid may have. A bigger area gets bigger
/// cells.
const REACH_CELLS: f32 = 4.0e6;

/// How far each place around the rock is from the walkable ground, on a
/// grid: the walkable faces' cells are 0, and a chamfer sweep in both
/// directions spreads the distance to the others.
struct ReachGrid {
    lo: Vec3,
    cell: f32,
    n: [usize; 3],
    metres: Vec<f32>,
}

impl ReachGrid {
    fn new((lo, hi): (Vec3, Vec3), walk: &[[Vec3; 3]]) -> ReachGrid {
        let lo = lo - Vec3::splat(4.0);
        let size = (hi + Vec3::splat(4.0) - lo).max(Vec3::splat(1.0));
        let cell = (size.x * size.y * size.z / REACH_CELLS).cbrt().max(2.0);
        let n = [0, 1, 2].map(|a| (size[a] / cell).ceil() as usize + 1);
        let mut metres = vec![f32::INFINITY; n[0] * n[1] * n[2]];
        let index = |c: [usize; 3]| (c[2] * n[1] + c[1]) * n[0] + c[0];
        // Every walkable face marks the cells it passes through, sampled
        // at half a cell.
        for t in walk {
            let longest = t[0]
                .distance(t[1])
                .max(t[1].distance(t[2]))
                .max(t[2].distance(t[0]));
            let steps = ((longest / (0.5 * cell)).ceil() as usize).clamp(1, 4096);
            for i in 0..=steps {
                for j in 0..=steps - i {
                    let (u, v) = (i as f32 / steps as f32, j as f32 / steps as f32);
                    let p = t[0] + (t[1] - t[0]) * u + (t[2] - t[0]) * v;
                    let g = ((p - lo) / cell).floor();
                    if g.min_element() < 0.0 {
                        continue;
                    }
                    let c = [g.x as usize, g.y as usize, g.z as usize];
                    if c[0] < n[0] && c[1] < n[1] && c[2] < n[2] {
                        metres[index(c)] = 0.0;
                    }
                }
            }
        }
        // Two chamfer sweeps over the 26 neighbours.
        let reaches: Vec<([isize; 3], f32)> = (-1..=1)
            .flat_map(|z| (-1..=1).flat_map(move |y| (-1..=1).map(move |x| [x, y, z])))
            .filter(|d| *d != [0, 0, 0])
            .map(|d: [isize; 3]| {
                let len = ((d[0] * d[0] + d[1] * d[1] + d[2] * d[2]) as f32).sqrt();
                (d, len * cell)
            })
            .collect();
        let before = |d: &[isize; 3]| (d[2], d[1], d[0]) < (0, 0, 0);
        for forward in [true, false] {
            let pass: Vec<&([isize; 3], f32)> = reaches
                .iter()
                .filter(|(d, _)| before(d) == forward)
                .collect();
            let order: Box<dyn Iterator<Item = usize>> = if forward {
                Box::new(0..metres.len())
            } else {
                Box::new((0..metres.len()).rev())
            };
            for k in order {
                let c = [k % n[0], (k / n[0]) % n[1], k / (n[0] * n[1])];
                let mut best = metres[k];
                for (d, len) in &pass {
                    let o = [0, 1, 2].map(|a| c[a] as isize + d[a]);
                    if o.iter().zip(&n).any(|(&v, &m)| v < 0 || v as usize >= m) {
                        continue;
                    }
                    let other = metres[index(o.map(|v| v as usize))];
                    best = best.min(other + len);
                }
                metres[k] = best;
            }
        }
        ReachGrid {
            lo,
            cell,
            n,
            metres,
        }
    }

    /// The distance from `p` to the walkable ground, in metres.
    fn distance(&self, p: Vec3) -> f32 {
        let g = ((p - self.lo) / self.cell).floor();
        let c = [0, 1, 2].map(|a| (g[a].max(0.0) as usize).min(self.n[a] - 1));
        self.metres[(c[2] * self.n[1] + c[1]) * self.n[0] + c[0]]
    }
}

/// The size of the cells of the direction field, in metres.
const FIELD_CELL_M: f32 = 0.5;
/// How far a rock face reaches into the direction field, in metres.
const FIELD_REACH_M: f32 = 1.0;
/// The least share of the field's weight its summed direction must keep for
/// the faces around to agree (`AreaShape::direction`).
const FIELD_AGREE: f32 = 0.2;

/// The direction the rock faces around each cell centre of `FIELD_CELL_M`:
/// xyz the sum of the unit normals of the rock faces within
/// `FIELD_REACH_M`, each weighted by its area and by how close it is, and w
/// the sum of the weights.
fn direction_field(rock: &[[Vec3; 3]]) -> HashMap<[i32; 3], Vec4> {
    let parts: Vec<Vec<([i32; 3], Vec4)>> = on_all_cores(rock.len(), 64, |i| {
        let t = &rock[i];
        let cross = (t[1] - t[0]).cross(t[2] - t[0]);
        let area = 0.5 * cross.length();
        let Some(n) = cross.try_normalize() else {
            return Vec::new();
        };
        let lo = ((t[0].min(t[1]).min(t[2]) - Vec3::splat(FIELD_REACH_M)) / FIELD_CELL_M)
            .floor()
            .as_ivec3();
        let hi = ((t[0].max(t[1]).max(t[2]) + Vec3::splat(FIELD_REACH_M)) / FIELD_CELL_M)
            .floor()
            .as_ivec3();
        let mut out = Vec::new();
        for x in lo.x..=hi.x {
            for y in lo.y..=hi.y {
                for z in lo.z..=hi.z {
                    let c =
                        (Vec3::new(x as f32, y as f32, z as f32) + Vec3::splat(0.5)) * FIELD_CELL_M;
                    if (c - t[0]).dot(n).abs() >= FIELD_REACH_M {
                        continue;
                    }
                    let d = c.distance(triangle_closest(c, t));
                    if d >= FIELD_REACH_M {
                        continue;
                    }
                    let k = 1.0 - d / FIELD_REACH_M;
                    let w = area.min(4.0) * k * k;
                    out.push(([x, y, z], n.extend(1.0) * w));
                }
            }
        }
        out
    });
    let mut field: HashMap<[i32; 3], Vec4> = HashMap::new();
    for part in parts {
        for (k, v) in part {
            *field.entry(k).or_default() += v;
        }
    }
    field
}

/// The closest point on triangle `t` to `p` (Ericson, Real-Time Collision
/// Detection, 5.1.5).
fn triangle_closest(p: Vec3, t: &[Vec3; 3]) -> Vec3 {
    let [a, b, c] = *t;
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

fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn hash(x: i32, y: i32, z: i32) -> f32 {
    let mut h = (x as u32).wrapping_mul(0x8da6_b343)
        ^ (y as u32).wrapping_mul(0xd816_3841)
        ^ (z as u32).wrapping_mul(0xcb1a_b31f);
    h ^= h >> 13;
    h = h.wrapping_mul(0x5bd1_e995);
    h ^= h >> 15;
    (h & 0x00ff_ffff) as f32 / 16_777_215.0
}

/// Value noise from 0 to 1, smooth, one cell per unit.
fn value(p: Vec3) -> f32 {
    let i = p.floor();
    let f = p - i;
    let u = f * f * (Vec3::splat(3.0) - 2.0 * f);
    let (x, y, z) = (i.x as i32, i.y as i32, i.z as i32);
    let corner = |dx: i32, dy: i32, dz: i32| hash(x + dx, y + dy, z + dz);
    let lerp = |a: f32, b: f32, t: f32| a + (b - a) * t;
    lerp(
        lerp(
            lerp(corner(0, 0, 0), corner(1, 0, 0), u.x),
            lerp(corner(0, 1, 0), corner(1, 1, 0), u.x),
            u.y,
        ),
        lerp(
            lerp(corner(0, 0, 1), corner(1, 0, 1), u.x),
            lerp(corner(0, 1, 1), corner(1, 1, 1), u.x),
            u.y,
        ),
        u.z,
    )
}

/// How far a block of layer `layer` at `p` stands back, from 0 to 1. The
/// blocks are cells of a grid in the ground plane, 2 m on average, its
/// cells wandering in size, shifted for every layer. Inside a block the
/// value holds; it changes over the last 10 cm to the next block.
fn blocks(p: Vec3, layer: f32) -> f32 {
    const JOINT_M: f32 = 2.0;
    const EDGE: f32 = 0.05;
    let shift = Vec3::new(hash(layer as i32, 7, 1), hash(layer as i32, 7, 2), 0.0) * 4.0;
    let q = (Vec3::new(p.x, p.y, 0.0) + shift) / JOINT_M;
    // Cells of 1 to 3 m: the place is warped along the ground by a slow
    // noise before the grid cuts it.
    let q = q + Vec3::new(
        value(q * 0.37 + Vec3::splat(2.0)),
        value(q * 0.37 + Vec3::splat(8.0)),
        0.0,
    ) - 0.5;
    let c = q - Vec3::splat(0.5);
    let i = c.floor();
    let f = c - i;
    let u = Vec3::new(
        smooth(0.5 - EDGE, 0.5 + EDGE, f.x),
        smooth(0.5 - EDGE, 0.5 + EDGE, f.y),
        0.0,
    );
    let (x, y, z) = (i.x as i32, i.y as i32, layer as i32);
    let corner = |dx: i32, dy: i32| hash(x + dx, y + dy, z * 31 + 5);
    let lerp = |a: f32, b: f32, t: f32| a + (b - a) * t;
    lerp(
        lerp(corner(0, 0), corner(1, 0), u.x),
        lerp(corner(0, 1), corner(1, 1), u.x),
        u.y,
    )
}

/// Octaves of `value`, each twice as fine and half as strong, from 0 to 1.
fn fbm(p: Vec3, octaves: u32) -> f32 {
    let (mut sum, mut weight, mut total, mut q) = (0.0, 1.0, 0.0, p);
    for _ in 0..octaves {
        sum += weight * value(q);
        total += weight;
        weight *= 0.5;
        q = q * 2.03 + Vec3::splat(11.7);
    }
    sum / total
}
