//! The brute-force reference version of the rock walls' shaping
//! (`game::wall_shape`), kept only to prove that the fast one gives every
//! corner the same bits (`wall_shapes`). It searches every face in the 27
//! cells around each place, puts every face in every cell its box covers,
//! and runs on one thread.
//!
//! A change to the shaping's mathematics changes both files alike, and
//! raises `game::wall_bake::FORMAT`.

use std::collections::HashMap;

use glam::{Mat4, Vec3};

/// The size of the cells that sort the faces a wall stays on, in metres:
/// no fade reaches farther.
const FADE_M: f32 = 1.25;
/// Over how many metres from another face the push fades in.
const FOOT_M: f32 = 0.3;
/// Corners closer than this, in metres, are the same corner.
const WELD_M: f32 = 0.005;
/// How much the beds rise per metre along the game's X and Y.
const DIP: [f32; 2] = [0.07, 0.035];
/// Defaults for the soil bank at the foot of a wall.
const SOIL_HEIGHT_M: f32 = 0.26;
/// How far the bottom edge of the soil bank tucks beneath the floor plane.
const SOIL_SINK: f32 = 0.025;
/// Smooth normal-Z transition from steep cliff to gentle soil-covered slope.
const GENTLE_LO: f32 = 0.68;
const GENTLE_HI: f32 = 0.85;
/// Floor refinement reach at default bank height.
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
/// wall faces at each corner, and the corners that stay put.
pub struct AreaShape {
    pub shape: Shape,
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

struct Near {
    pinned: f32,
    floor: f32,
    floor_z: f32,
    floor_eff: f32,
}

impl Triangles {
    fn add(&mut self, t: [Vec3; 3]) {
        let lo = cell_key(t[0].min(t[1]).min(t[2]));
        let hi = cell_key(t[0].max(t[1]).max(t[2]));
        for x in lo[0]..=hi[0] {
            for y in lo[1]..=hi[1] {
                for z in lo[2]..=hi[2] {
                    self.cells.entry([x, y, z]).or_default().push(t);
                }
            }
        }
    }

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
                        let d = (p - triangle_closest(p, t)).length();
                        nearest = nearest.min(d);
                    }
                }
            }
        }
        nearest
    }

    fn nearest_floor(&self, p: Vec3) -> (f32, f32, f32) {
        let c = cell_key(p);
        let mut floor = FADE_M;
        let mut floor_z = FADE_M;
        let mut floor_eff = FADE_M;
        let mut best_d = FADE_M;
        for x in -1..=1 {
            for y in -1..=1 {
                for z in -1..=1 {
                    let Some(triangles) = self.cells.get(&[c[0] + x, c[1] + y, c[2] + z]) else {
                        continue;
                    };
                    for t in triangles {
                        let closest = triangle_closest(p, t);
                        let v = p - closest;
                        let d = v.length();
                        floor = floor.min(d);
                        if d < best_d {
                            best_d = d;
                            let n = (t[1] - t[0]).cross(t[2] - t[0]);
                            let up = if n.z < 0.0 { -n } else { n }.normalize_or(Vec3::Z);
                            let z_rel = v.dot(up);
                            floor_z = z_rel;
                            floor_eff = if z_rel >= 0.0 {
                                d
                            } else {
                                (v - up * z_rel).length()
                            };
                        }
                    }
                }
            }
        }
        (floor, floor_z, floor_eff)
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
        for room in rooms {
            let wall = is_wall(&textures, room.part);
            let at = |i: u32| {
                room.to_game
                    .transform_point3(Vec3::from_array(room.part.positions[i as usize]))
            };
            for t in room.part.indices.as_chunks::<3>().0 {
                if t.iter().any(|&i| i as usize >= room.part.positions.len()) {
                    continue;
                }
                let p = [at(t[0]), at(t[1]), at(t[2])];
                if wall {
                    let n = face_normal(room.part, room.to_game, t, p);
                    for q in p {
                        *normals.entry(weld_key(q)).or_default() += n;
                    }
                } else {
                    other.add(p);
                    if floor_textures.is_empty() || is_wall(&floor_textures, room.part) {
                        floor.add(p);
                    }
                }
            }
        }
        AreaShape {
            shape,
            normals,
            pinned: other,
            floor,
        }
    }

    fn near(&self, p: Vec3) -> Near {
        let pinned = self.pinned.nearest(p);
        let (floor, floor_z, floor_eff) = self.floor.nearest_floor(p);
        Near {
            pinned,
            floor,
            floor_z,
            floor_eff,
        }
    }

    fn normal_at(&self, p: Vec3, fallback: Vec3) -> Vec3 {
        self.normals
            .get(&weld_key(p))
            .and_then(|n| n.try_normalize())
            .unwrap_or(fallback)
    }

    fn soil_height(&self, p: Vec3) -> f32 {
        if self.shape.bank_height <= 0.0 || self.shape.bank_width <= 0.0 {
            return 0.0;
        }
        let slow = fbm(p / 2.4 + Vec3::splat(41.0), 3);
        let detail = fbm(p / 0.9 + Vec3::splat(19.3), 2);
        self.shape.bank_height * (0.35 + 0.95 * slow + 0.30 * detail)
    }

    fn soil_width(&self, p: Vec3, h: f32) -> f32 {
        if self.shape.bank_width <= 0.0 || self.shape.bank_height <= 0.0 {
            return 0.0;
        }
        let drift = smooth(0.18, 0.82, fbm(p / 2.1 + Vec3::splat(13.7), 3));
        let clump = fbm(p / 0.8 + Vec3::splat(57.2), 2);
        let swell = 0.20 + 1.15 * drift + 0.30 * clump;
        self.shape.bank_width * (0.60 + 0.40 * (h / self.shape.bank_height)) * swell
    }

    fn bank_refine_m(&self) -> f32 {
        if self.shape.bank_width > 0.0 && self.shape.bank_height > 0.0 {
            (self.shape.bank_height * (BANK_REFINE_M / SOIL_HEIGHT_M)).min(FADE_M)
        } else {
            0.0
        }
    }

    fn soil_bank(&self, p: Vec3, level: Vec3, near: &Near) -> Vec3 {
        let h = self.soil_height(p);
        let d = near.floor_eff;
        if h <= 0.0 || d >= h {
            return Vec3::ZERO;
        }
        let under = smooth(-0.38, -0.05, near.floor_z);
        if under <= 0.0 {
            return Vec3::ZERO;
        }
        let u = (d / h).clamp(0.0, 1.0);
        let t = 1.0 - u;
        let w = self.soil_width(p, h);
        let profile = t * (0.55 + 0.45 * t);
        let arch = 4.0 * u * (1.0 - u);
        let tuck = -SOIL_SINK * smooth(0.75, 1.0, t);
        let lumps = (fbm(p / 0.42 + Vec3::splat(73.1), 3) - 0.5) * 0.07 * arch;
        let out = (w * profile + lumps).max(0.0);
        let up = tuck + 0.35 * lumps;
        (level * out + Vec3::Z * up) * under
    }

    fn contact_at(&self, p: Vec3, n: Vec3, near: &Near) -> f32 {
        let h = self.soil_height(p);
        let base = if h > 0.0 {
            (near.floor_eff / (2.0 * h)).clamp(0.0, 1.0)
        } else {
            1.0
        };
        let gentle = smooth(GENTLE_LO, GENTLE_HI, n.z);
        base.min(1.0 - 0.64 * gentle)
    }

    pub fn contacts(&self, part: &asset_odyssey::model::MeshIr, to_game: Mat4) -> Vec<f32> {
        part.positions
            .iter()
            .map(|p| {
                let g = to_game.transform_point3(Vec3::from_array(*p));
                let near = self.near(g);
                let n = self.normal_at(g, Vec3::X);
                self.contact_at(g, n, &near)
            })
            .collect()
    }

    fn depth(&self, p: Vec3, pinned: f32) -> f32 {
        let s = self.shape;
        let bulge = fbm(p / s.size, 4);
        let z = p.z + DIP[0] * p.x + DIP[1] * p.y;
        let wander = 0.8 * (fbm(p / (2.5 * s.size) + Vec3::splat(17.3), 3) - 0.5);
        let shift = 0.3 * (blocks(p, -1000.0) - 0.5) / s.layer;
        let bed = z / s.layer
            + 0.5 * (value(Vec3::new(z / (1.7 * s.layer), 3.7, 9.1)) - 0.5)
            + wander
            + shift;
        let k = bed.floor();
        let t = bed - k;
        let lip = smooth(0.82, 1.0, t);
        let slope = t * (1.0 - lip);
        let block = blocks(p, k) * (1.0 - lip) + blocks(p, k + 1.0) * lip;
        let beds =
            0.45 * block + 0.55 * slope * (0.5 + 0.5 * fbm(p / s.size + Vec3::splat(5.1), 2));
        let fade = (pinned / FOOT_M).clamp(0.0, 1.0);
        let fade = fade * fade * (3.0 - 2.0 * fade);
        s.depth * (0.35 * bulge + 0.65 * beds) * fade
    }

    pub fn shaped(
        &self,
        part: &asset_odyssey::model::MeshIr,
        to_game: Mat4,
    ) -> (asset_odyssey::model::MeshIr, Vec<f32>) {
        let to_local = to_game.inverse();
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
                    near_floor: refine > 0.0 && self.near(game).floor < refine,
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
        let moved: Vec<(Vec3, f32)> = verts
            .iter()
            .map(|c| {
                let n = c.out;
                let here = self.near(c.game);
                let h = self.soil_height(c.game);
                let steep = 1.0 - smooth(GENTLE_LO, GENTLE_HI, n.z);
                let above_bank = if h > 0.0 {
                    smooth(0.75 * h, 1.85 * h, here.floor_eff)
                } else {
                    1.0
                };
                let d = self.depth(c.game, here.pinned) * steep * above_bank;
                let level = Vec3::new(n.x, n.y, 0.0).normalize_or(n);
                let bank = self.soil_bank(c.game, level, &here);
                let pos = c.game - n * d + bank;
                let contact = self.contact_at(c.game, n, &here);
                (pos, contact)
            })
            .collect();
        let mut welded: HashMap<[i32; 3], Vec3> = HashMap::new();
        for &[i0, i1, i2] in &triangles {
            let (a, b, c) = (i0 as usize, i1 as usize, i2 as usize);
            let orig_n = (verts[b].game - verts[a].game).cross(verts[c].game - verts[a].game);
            let ref_out = verts[a].out + verts[b].out + verts[c].out;
            let sign = if orig_n.dot(ref_out) < 0.0 { -1.0 } else { 1.0 };
            let (p0, p1, p2) = (moved[a].0, moved[b].0, moved[c].0);
            let fn_vec = (p1 - p0).cross(p2 - p0) * sign;
            for idx in [a, b, c] {
                *welded.entry(weld_key(verts[idx].game)).or_default() += fn_vec;
            }
        }
        let mut out = part.clone();
        out.positions.clear();
        out.normals.clear();
        out.uv1.clear();
        out.uv2.clear();
        let mut contact = Vec::with_capacity(verts.len());
        for (i, c) in verts.iter().enumerate() {
            let (moved_game, at) = moved[i];
            let normal = welded
                .get(&weld_key(c.game))
                .and_then(|n| n.try_normalize())
                .unwrap_or(c.out);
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
        if !has_uv1 {
            out.uv1.clear();
        }
        if !has_uv2 {
            out.uv2.clear();
        }
        out.indices = triangles.into_iter().flatten().collect();
        (out, contact)
    }

    fn cut(
        &self,
        t: [u32; 3],
        verts: &mut Vec<Corner>,
        middles: &mut HashMap<(u32, u32), u32>,
        out: &mut Vec<[u32; 3]>,
        depth: u32,
    ) {
        let long = |a: u32, b: u32, verts: &Vec<Corner>| {
            let ua = verts[a as usize];
            let ub = verts[b as usize];
            let step = if ua.near_floor || ub.near_floor {
                self.shape.step * 0.5
            } else {
                self.shape.step
            };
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
                m.near_floor = refine > 0.0 && self.near(m.game).floor < refine;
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

#[derive(Clone, Copy)]
struct Corner {
    game: Vec3,
    out: Vec3,
    uv1: [f32; 2],
    uv2: [f32; 2],
    near_floor: bool,
}

impl Corner {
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

fn is_wall(textures: &[String], part: &asset_odyssey::model::MeshIr) -> bool {
    part.texture
        .as_deref()
        .is_some_and(|t| textures.iter().any(|w| w.eq_ignore_ascii_case(t)))
}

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

fn blocks(p: Vec3, layer: f32) -> f32 {
    const JOINT_M: f32 = 2.0;
    const EDGE: f32 = 0.05;
    let shift = Vec3::new(hash(layer as i32, 7, 1), hash(layer as i32, 7, 2), 0.0) * 4.0;
    let q = (Vec3::new(p.x, p.y, 0.0) + shift) / JOINT_M;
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
