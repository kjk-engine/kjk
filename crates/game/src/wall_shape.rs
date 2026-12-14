//! Real relief on rock walls. KOTOR's cliffs are a few large flat
//! triangles, so a rock material painted on them (`surface_walls`) looks
//! flat from the side however deep its normal map is: nothing sticks out
//! of the plane and the wall's outline stays straight. Here each rock wall
//! triangle is cut into small pieces and pushed into the rock, in bulges
//! and in layers, when the area loads.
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

use bevy::math::{Mat4, Vec3};

/// The size of the cells that sort the faces a wall stays on, in metres:
/// no fade reaches farther.
const FADE_M: f32 = 1.0;
/// Over how many metres from another face the push fades in. A longer fade
/// left a smooth band at the foot of every wall, which read as a plinth the
/// rock stood on, not as rock running into the floor.
const FOOT_M: f32 = 0.3;
/// Corners closer than this, in metres, are the same corner.
const WELD_M: f32 = 0.005;
/// How much the beds rise per metre along the game's X and Y.
const DIP: [f32; 2] = [0.07, 0.035];
/// The pile of soil at the foot of a wall: how far it stands out over the
/// floor, and how high it rises against the rock on average (from about
/// 0.45 to 1.55 times that along the wall).
const SOIL_OUT_M: f32 = 0.3;
const SOIL_HEIGHT_M: f32 = 0.35;
/// How far the pile sinks for each metre it stands out.
const SOIL_SINK: f32 = 0.4;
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
}

/// What the whole area tells each wall mesh: the mean normal of the rock
/// wall faces at each corner, and the corners that stay put.
pub struct AreaShape {
    pub shape: Shape,
    /// The textures whose room faces are rock walls, in lower case.
    textures: Vec<String>,
    normals: HashMap<[i32; 3], Vec3>,
    /// Every room face that is not a rock wall: the wall stays put where it
    /// meets one.
    pinned: Triangles,
    /// The floor's faces (the ground system's textures), which the foot of
    /// a wall blends into.
    floor: Triangles,
}

/// Triangles sorted into cells of `FADE_M`, to find the nearest one within
/// `FADE_M` of a place.
#[derive(Default)]
struct Triangles {
    cells: HashMap<[i32; 3], Vec<[Vec3; 3]>>,
}

impl Triangles {
    fn add(&mut self, t: [Vec3; 3]) {
        let lo = cell_key(t[0].min(t[1]).min(t[2]));
        let hi = cell_key(t[0].max(t[1]).max(t[2]));
        // A triangle larger than a cell (a floor's) goes in every cell its
        // box covers.
        for x in lo[0]..=hi[0] {
            for y in lo[1]..=hi[1] {
                for z in lo[2]..=hi[2] {
                    self.cells.entry([x, y, z]).or_default().push(t);
                }
            }
        }
    }

    /// The distance from `p` to the nearest triangle, `FADE_M` when none is
    /// that close.
    fn nearest(&self, p: Vec3) -> f32 {
        let c = cell_key(p);
        let mut nearest = FADE_M;
        for x in -1..=1 {
            for y in -1..=1 {
                for z in -1..=1 {
                    let Some(segments) = self.cells.get(&[c[0] + x, c[1] + y, c[2] + z]) else {
                        continue;
                    };
                    for t in segments {
                        nearest = nearest.min(triangle_distance(p, t));
                    }
                }
            }
        }
        nearest
    }

    /// Whether `p` lies above the nearest triangle within `FADE_M` (on the
    /// side its upward normal points to). False when none is that close.
    fn above(&self, p: Vec3) -> bool {
        let c = cell_key(p);
        let mut best = (FADE_M, false);
        for x in -1..=1 {
            for y in -1..=1 {
                for z in -1..=1 {
                    let Some(triangles) = self.cells.get(&[c[0] + x, c[1] + y, c[2] + z]) else {
                        continue;
                    };
                    for t in triangles {
                        let d = triangle_distance(p, t);
                        if d < best.0 {
                            let n = (t[1] - t[0]).cross(t[2] - t[0]);
                            let up = if n.z < 0.0 { -n } else { n };
                            best = (d, (p - t[0]).dot(up) >= 0.0);
                        }
                    }
                }
            }
        }
        best.1
    }
}

fn weld_key(p: Vec3) -> [i32; 3] {
    (p / WELD_M).round().as_ivec3().to_array()
}

fn cell_key(p: Vec3) -> [i32; 3] {
    (p / FADE_M).floor().as_ivec3().to_array()
}

/// A room mesh as the area holds it: its triangles in the game's space.
pub struct RoomMesh<'a> {
    pub part: &'a asset_odyssey::model::MeshIr,
    pub to_game: Mat4,
}

impl AreaShape {
    /// Reads every room mesh of the area (`rooms`), the rock walls among
    /// them by their texture (`textures`).
    /// `floor` names the ground's textures: the faces a wall's foot blends
    /// into. Without them, every face that is not a rock wall counts.
    pub fn build<'a>(
        shape: Shape,
        textures: &[String],
        floor: &[String],
        rooms: impl Iterator<Item = RoomMesh<'a>>,
    ) -> AreaShape {
        let textures: Vec<String> = textures.iter().map(|t| t.to_ascii_lowercase()).collect();
        let floor_textures: Vec<String> = floor.iter().map(|t| t.to_ascii_lowercase()).collect();
        let mut floor = Triangles::default();
        let mut normals: HashMap<[i32; 3], Vec3> = HashMap::new();
        let mut other = Triangles::default();
        let mut wall_triangles: Vec<[Vec3; 3]> = Vec::new();
        for room in rooms {
            let wall = is_wall(&textures, room.part);
            let at = |i: u32| room.to_game.transform_point3(Vec3::from_array(room.part.positions[i as usize]));
            for t in room.part.indices.chunks_exact(3) {
                if t.iter().any(|&i| i as usize >= room.part.positions.len()) {
                    continue;
                }
                let p = [at(t[0]), at(t[1]), at(t[2])];
                if wall {
                    let n = face_normal(room.part, room.to_game, t, p);
                    for q in p {
                        *normals.entry(weld_key(q)).or_default() += n;
                    }
                    wall_triangles.push(p);
                } else {
                    other.add(p);
                    if floor_textures.is_empty() || is_wall(&floor_textures, room.part) {
                        floor.add(p);
                    }
                }
            }
        }
        AreaShape { shape, textures, normals, pinned: other, floor }
    }

    /// Whether `part` is a rock wall this shapes.
    pub fn shapes(&self, part: &asset_odyssey::model::MeshIr) -> bool {
        self.shape.depth > 0.0 && is_wall(&self.textures, part)
    }

    /// The direction a corner at `p` (game space) moves out of the rock.
    fn normal_at(&self, p: Vec3, fallback: Vec3) -> Vec3 {
        self.normals
            .get(&weld_key(p))
            .and_then(|n| n.try_normalize())
            .unwrap_or(fallback)
    }

    /// How far from 0 to 1 the push has faded in at `p`.
    fn fade(&self, p: Vec3) -> f32 {
        let t = (self.pinned.nearest(p) / FOOT_M).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    }

    /// How high the soil piles against the rock at `p`.
    fn soil_height(&self, p: Vec3) -> f32 {
        SOIL_HEIGHT_M * (0.45 + 1.1 * fbm(p / 1.5 + Vec3::splat(41.0), 3))
    }

    /// How far the pile of soil stands out from the rock at `p`, a curve
    /// that is `SOIL_OUT_M` (times its height's share) on the floor and
    /// meets the rock at the top of the pile. The distance is the shortest
    /// one to the floor in 3D, so the pile follows a path that climbs.
    fn soil_out(&self, p: Vec3) -> f32 {
        let h = self.soil_height(p);
        let d = self.floor.nearest(p);
        // The wall under the floor stays where it is: pushed out, it would
        // come up through a floor that slopes away from the wall.
        if d >= h || !self.floor.above(p) {
            return 0.0;
        }
        let t = 1.0 - d / h;
        SOIL_OUT_M * (h / SOIL_HEIGHT_M).min(1.0) * t * t
    }

    /// How far `p` stands from the floor against twice its pile's height,
    /// from 0 on the floor to 1: the pile ends at 0.5. The shader paints
    /// the pile with the soil and fades it out above (`wall_surface`).
    fn contact(&self, p: Vec3) -> f32 {
        (self.floor.nearest(p) / (2.0 * self.soil_height(p))).clamp(0.0, 1.0)
    }

    /// For each corner of the shaped `part` (`to_game` taking it to the
    /// game's space), a tangent whose W carries `contact`, for the shader's
    /// blend of the wall's foot into the floor (`wall_surface`). Its XYZ is
    /// any direction along the surface; nothing reads it.
    pub fn contact_tangents(&self, part: &asset_odyssey::model::MeshIr, to_game: Mat4) -> Vec<[f32; 4]> {
        let has_normals = part.normals.len() == part.positions.len();
        part.positions
            .iter()
            .enumerate()
            .map(|(i, p)| {
                let n = if has_normals { Vec3::from_array(part.normals[i]) } else { Vec3::Z };
                let along = n.cross(Vec3::Z).try_normalize().unwrap_or(Vec3::X);
                let c = self.contact(to_game.transform_point3(Vec3::from_array(*p)));
                [along.x, along.y, along.z, c]
            })
            .collect()
    }

    /// How many metres the rock at `p` is pushed in.
    fn depth(&self, p: Vec3) -> f32 {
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
        let bed = z / s.layer + 0.5 * (value(Vec3::new(z / (1.7 * s.layer), 3.7, 9.1)) - 0.5) + wander + shift;
        let k = bed.floor();
        let t = bed - k;
        // Each layer recedes towards its top, and the next one stands out
        // above it, so it casts a shadow on this one.
        let lip = smooth(0.82, 1.0, t);
        let slope = t * (1.0 - lip);
        // Vertical joints cut each layer into blocks 1 to 3 m long, every
        // layer's at other places, and each block stands at its own depth.
        let block = blocks(p, k) * (1.0 - lip) + blocks(p, k + 1.0) * lip;
        let beds = 0.45 * block + 0.55 * slope * (0.5 + 0.5 * fbm(p / s.size + Vec3::splat(5.1), 2));
        s.depth * (0.35 * bulge + 0.65 * beds) * self.fade(p)
    }

    /// `part` (in its node's space, `to_game` taking it to the game's) cut
    /// into pieces and pushed into the rock, with normals that follow the
    /// new shape.
    pub fn shaped(&self, part: &asset_odyssey::model::MeshIr, to_game: Mat4) -> asset_odyssey::model::MeshIr {
        let to_local = to_game.inverse();
        let count = part.positions.len();
        let has_normals = part.normals.len() == count;
        let has_uv1 = part.uv1.len() == count;
        let has_uv2 = part.uv2.len() == count;
        let mut verts: Vec<Corner> = (0..count)
            .map(|i| {
                let local = Vec3::from_array(part.positions[i]);
                let game = to_game.transform_point3(local);
                let own = if has_normals {
                    to_game.transform_vector3(Vec3::from_array(part.normals[i])).normalize_or_zero()
                } else {
                    Vec3::ZERO
                };
                Corner {
                    game,
                    out: self.normal_at(game, own),
                    uv1: if has_uv1 { part.uv1[i] } else { [0.0; 2] },
                    uv2: if has_uv2 { part.uv2[i] } else { [0.0; 2] },
                }
            })
            .collect();
        let mut middles: HashMap<(u32, u32), u32> = HashMap::new();
        let mut triangles: Vec<[u32; 3]> = Vec::new();
        for t in part.indices.chunks_exact(3) {
            if t.iter().all(|&i| (i as usize) < count) {
                self.cut([t[0], t[1], t[2]], &mut verts, &mut middles, &mut triangles, 0);
            }
        }
        let eps = 0.02;
        let mut out = part.clone();
        out.positions.clear();
        out.normals.clear();
        out.uv1.clear();
        out.uv2.clear();
        for c in &verts {
            let n = c.out;
            let d = self.depth(c.game);
            // The soil pushes out level, and sinks a little as it goes out,
            // so the floor cuts the pile along a smooth line and hides its
            // lowest corners. Lying on the floor, they showed as a row of
            // teeth along the path's edge.
            let level = Vec3::new(n.x, n.y, 0.0).normalize_or(n);
            let out_soil = self.soil_out(c.game);
            let moved = c.game - n * d + level * out_soil - Vec3::Z * (SOIL_SINK * out_soil);
            // The moved surface leans towards where the push deepens.
            let net = |q: Vec3| self.depth(q) - self.soil_out(q);
            let grad = Vec3::new(
                net(c.game + Vec3::X * eps) - net(c.game - Vec3::X * eps),
                net(c.game + Vec3::Y * eps) - net(c.game - Vec3::Y * eps),
                net(c.game + Vec3::Z * eps) - net(c.game - Vec3::Z * eps),
            ) / (2.0 * eps);
            let along = grad - n * n.dot(grad);
            let normal = (n + along).normalize_or(n);
            out.positions.push(to_local.transform_point3(moved).to_array());
            out.normals.push(to_local.transform_vector3(normal).normalize_or_zero().to_array());
            out.uv1.push(c.uv1);
            out.uv2.push(c.uv2);
        }
        if !has_uv1 {
            out.uv1.clear();
        }
        if !has_uv2 {
            out.uv2.clear();
        }
        out.indices = triangles.into_iter().flatten().collect();
        out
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
            depth < MOST_SPLITS && verts[a as usize].game.distance(verts[b as usize].game) > self.shape.step
        };
        let split = [long(t[0], t[1], verts), long(t[1], t[2], verts), long(t[2], t[0], verts)];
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
                verts.push(Corner::middle(&u, &v));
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

#[derive(Clone, Copy)]
struct Corner {
    game: Vec3,
    out: Vec3,
    uv1: [f32; 2],
    uv2: [f32; 2],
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
        }
    }
}

fn is_wall(textures: &[String], part: &asset_odyssey::model::MeshIr) -> bool {
    part.texture
        .as_deref()
        .is_some_and(|t| textures.iter().any(|w| w.eq_ignore_ascii_case(t)))
}

/// A face's normal in the game's space, area weighted, turned to agree
/// with the mesh's own normals where it has them.
fn face_normal(part: &asset_odyssey::model::MeshIr, to_game: Mat4, t: &[u32], p: [Vec3; 3]) -> Vec3 {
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

/// The distance from `p` to triangle `t` (Ericson, Real-Time Collision
/// Detection, 5.1.5).
fn triangle_distance(p: Vec3, t: &[Vec3; 3]) -> f32 {
    let [a, b, c] = *t;
    let (ab, ac, ap) = (b - a, c - a, p - a);
    let (d1, d2) = (ab.dot(ap), ac.dot(ap));
    if d1 <= 0.0 && d2 <= 0.0 {
        return p.distance(a);
    }
    let bp = p - b;
    let (d3, d4) = (ab.dot(bp), ac.dot(bp));
    if d3 >= 0.0 && d4 <= d3 {
        return p.distance(b);
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        return p.distance(a + ab * (d1 / (d1 - d3)));
    }
    let cp = p - c;
    let (d5, d6) = (ab.dot(cp), ac.dot(cp));
    if d6 >= 0.0 && d5 <= d6 {
        return p.distance(c);
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        return p.distance(a + ac * (d2 / (d2 - d6)));
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        return p.distance(b + (c - b) * ((d4 - d3) / ((d4 - d3) + (d5 - d6))));
    }
    let denom = 1.0 / (va + vb + vc);
    p.distance(a + ab * (vb * denom) + ac * (vc * denom))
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
        lerp(lerp(corner(0, 0, 0), corner(1, 0, 0), u.x), lerp(corner(0, 1, 0), corner(1, 1, 0), u.x), u.y),
        lerp(lerp(corner(0, 0, 1), corner(1, 0, 1), u.x), lerp(corner(0, 1, 1), corner(1, 1, 1), u.x), u.y),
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
    let q = q + Vec3::new(value(q * 0.37 + Vec3::splat(2.0)), value(q * 0.37 + Vec3::splat(8.0)), 0.0) - 0.5;
    let c = q - Vec3::splat(0.5);
    let i = c.floor();
    let f = c - i;
    let u = Vec3::new(smooth(0.5 - EDGE, 0.5 + EDGE, f.x), smooth(0.5 - EDGE, 0.5 + EDGE, f.y), 0.0);
    let (x, y, z) = (i.x as i32, i.y as i32, layer as i32);
    let corner = |dx: i32, dy: i32| hash(x + dx, y + dy, z * 31 + 5);
    let lerp = |a: f32, b: f32, t: f32| a + (b - a) * t;
    lerp(lerp(corner(0, 0), corner(1, 0), u.x), lerp(corner(0, 1), corner(1, 1), u.x), u.y)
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

#[cfg(test)]
mod tests {
    use super::*;

    fn wall(positions: Vec<[f32; 3]>, indices: Vec<u32>, texture: &str) -> asset_odyssey::model::MeshIr {
        asset_odyssey::model::MeshIr {
            normals: vec![[1.0, 0.0, 0.0]; positions.len()],
            uv1: vec![[0.0; 2]; positions.len()],
            uv2: vec![[0.0; 2]; positions.len()],
            positions,
            indices,
            ..crate::course::mesh(texture)
        }
    }

    #[test]
    fn two_meshes_sharing_an_edge_move_it_alike() {
        // A wall 4 m long and 3 m high, facing +X, in two meshes that share
        // the edge at y = 2, and a floor under it.
        let left = wall(vec![[0.0, 0.0, 0.0], [0.0, 2.0, 0.0], [0.0, 2.0, 3.0], [0.0, 0.0, 3.0]], vec![0, 1, 2, 0, 2, 3], "dxn_clif3");
        let right = wall(vec![[0.0, 2.0, 0.0], [0.0, 4.0, 0.0], [0.0, 4.0, 3.0], [0.0, 2.0, 3.0]], vec![0, 1, 2, 0, 2, 3], "dxn_clif3");
        let floor = wall(vec![[0.0, 0.0, 0.0], [2.0, 0.0, 0.0], [2.0, 4.0, 0.0], [0.0, 4.0, 0.0]], vec![0, 2, 1, 0, 3, 2], "dxn_grnd");
        let shape = Shape { depth: 0.5, size: 3.0, layer: 0.9, step: 0.2 };
        let area = AreaShape::build(
            shape,
            &["dxn_clif3".into()],
            &["dxn_grnd".into()],
            [&left, &right, &floor].into_iter().map(|part| RoomMesh { part, to_game: Mat4::IDENTITY }),
        );
        assert!(area.shapes(&left) && !area.shapes(&floor));
        let a = area.shaped(&left, Mat4::IDENTITY);
        let b = area.shaped(&right, Mat4::IDENTITY);
        // The corners cut from the shared edge (y = 2), where they ended up.
        // The wall faces +X, so only X moves.
        let edge = |shaped: &asset_odyssey::model::MeshIr| -> Vec<[i32; 3]> {
            let mut v: Vec<[i32; 3]> = Vec::new();
            for p in &shaped.positions {
                if (p[1] - 2.0).abs() < 1e-4 {
                    v.push(weld_key(Vec3::from_array(*p)));
                }
            }
            v.sort();
            v.dedup();
            v
        };
        assert!(!edge(&a).is_empty());
        assert_eq!(edge(&a), edge(&b));
        // Only the pile of soil stands out, no farther than SOIL_OUT_M and
        // no higher than its tallest; the foot stays at the floor's height.
        for p in a.positions.iter().chain(&b.positions) {
            assert!(p[0] <= SOIL_OUT_M + 1e-4, "{p:?} stands out too far");
            if p[2] > 1.6 * SOIL_HEIGHT_M {
                assert!(p[0] <= 1e-5, "{p:?} moved out above the soil");
            }
        }
        assert!(a.positions.iter().any(|p| p[2] < 0.3 && p[0] > 0.05), "no soil at the foot");
        assert!(a.positions.iter().any(|p| p[0] < -0.05), "the wall did not move");
    }

    #[test]
    fn the_soil_does_not_come_up_through_a_sloping_floor() {
        // The wall goes 1 m below a floor that falls away from it, 20 cm
        // over its first metre.
        let w = wall(vec![[0.0, 0.0, -1.0], [0.0, 4.0, -1.0], [0.0, 4.0, 3.0], [0.0, 0.0, 3.0]], vec![0, 1, 2, 0, 2, 3], "dxn_clif3");
        let floor = wall(vec![[0.0, -1.0, 0.0], [3.0, -1.0, -0.6], [3.0, 5.0, -0.6], [0.0, 5.0, 0.0]], vec![0, 2, 1, 0, 3, 2], "dxn_grnd");
        let shape = Shape { depth: 1.0, size: 3.0, layer: 0.9, step: 0.2 };
        let area = AreaShape::build(
            shape,
            &["dxn_clif3".into()],
            &["dxn_grnd".into()],
            [&w, &floor].into_iter().map(|part| RoomMesh { part, to_game: Mat4::IDENTITY }),
        );
        let shaped = area.shaped(&w, Mat4::IDENTITY);
        // Only corners that stood above the floor (z >= 0 at the wall) are
        // pushed out. A corner pushed out x metres sank SOIL_SINK * x, so
        // it stood at z + SOIL_SINK * x.
        for p in &shaped.positions {
            if p[0] > 1e-4 {
                assert!(p[2] + SOIL_SINK * p[0] >= -1e-4, "{p:?} came out from under the floor");
            }
        }
    }

    #[test]
    fn a_wall_through_the_floor_stays_on_it() {
        // The wall goes from 1 m below the floor to 3 m above it, and
        // shares no corner with the floor.
        let w = wall(vec![[0.0, 0.0, -1.0], [0.0, 4.0, -1.0], [0.0, 4.0, 3.0], [0.0, 0.0, 3.0]], vec![0, 1, 2, 0, 2, 3], "dxn_clif3");
        let floor = wall(vec![[-2.0, -1.0, 0.0], [3.0, -1.0, 0.0], [3.0, 5.0, 0.0], [-2.0, 5.0, 0.0]], vec![0, 2, 1, 0, 3, 2], "dxn_grnd");
        let shape = Shape { depth: 1.0, size: 3.0, layer: 0.9, step: 0.2 };
        let area = AreaShape::build(
            shape,
            &["dxn_clif3".into()],
            &["dxn_grnd".into()],
            [&w, &floor].into_iter().map(|part| RoomMesh { part, to_game: Mat4::IDENTITY }),
        );
        let shaped = area.shaped(&w, Mat4::IDENTITY);
        // Near the floor line the rock has not moved in: the soil stands
        // there.
        for p in &shaped.positions {
            if p[2].abs() < 0.05 {
                assert!(p[0] > -0.02, "{p:?} left the floor's edge");
            }
        }
        assert!(shaped.positions.iter().any(|p| p[0] < -0.1), "the wall did not move");
        // The foot is in the soil, and 2 m up is clear of it.
        let tangents = area.contact_tangents(&shaped, Mat4::IDENTITY);
        for (p, t) in shaped.positions.iter().zip(&tangents) {
            if p[2].abs() < 1e-3 {
                assert!(t[3] < 0.05, "{p:?} {t:?}");
            }
            if p[2] > 2.0 {
                assert!((t[3] - 1.0).abs() < 1e-6, "{p:?} {t:?}");
            }
        }
    }
}
