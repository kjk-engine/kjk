//! A skirt below a coat, in the drawn cloth.
//!
//! The solver keeps the two sheets apart at its samples, and the drawing pushes each of them
//! on its own, for example below a hand. So the skirt can come through the coat between two
//! samples. Nobody sees a skirt that a coat covers. The drawing therefore puts it below the
//! coat in any case, even when the body leaves no room for it there.

use std::collections::HashMap;

use glam::{Vec3, Vec3A};

use super::Drape;
use super::cut::{Cut, Dress, LIMBS, NONE};
use super::fine::Placed;
use super::limb::smooth;
use super::pattern::{Pattern, walk};
use super::skin::{Field, Found, Patch};

/// The skirt stays this far below the inner side of the coat, in metres. The first distance is
/// for the open edges of the coat. In the middle of the coat nobody sees how deep the skirt
/// lies, and the flat triangles of both sheets need more room.
const APART: [f32; 2] = [0.002, 0.010];

/// A skirt that sticks out of the coat by more than the first length lies on the coat, and
/// it stays there from the second length on, in metres.
const ON_TOP: [f32; 2] = [0.05, 0.08];

/// Closer than this to an open edge of the coat, the player may see the skirt. It goes down
/// only as far as the body lets it there. In metres.
const INSIDE: f32 = 0.020;

/// Beside the coat, the push falls to nothing over this length, in metres.
const BESIDE: f32 = 0.025;

/// A skirt point looks for the coat when it is at most this far away at rest, in metres.
const REACH: f32 = 0.20;

/// A triangle on the outer side of a coat.
#[derive(Debug, Clone, Copy)]
struct Tile {
    corners: [u32; 3],
    /// The triangles across from each corner, or `NONE`.
    next: [u16; 3],
    /// How far each corner is from the open edges of the coat at rest, in metres.
    inside: [f32; 3],
}

/// A coat over a skirt.
#[derive(Debug, Clone, Default)]
pub(super) struct Cover {
    /// The guide of the skirt.
    pub lower: u16,
    /// Half of the thickness of the coat and of the skirt, in metres.
    thick: [f32; 2],
    tiles: Vec<Tile>,
    /// The leading prime points of the skirt: the prime point, the triangle over it at rest,
    /// whether it lies on the outer side, and its sample.
    under: Vec<(u32, u16, bool, u16)>,
}

/// Where a place lies as a triangle sees it.
struct Over {
    /// The shares of the three corners.
    shares: [f32; 3],
    up: Vec3A,
    high: f32,
}

impl Over {
    #[inline]
    fn of([a, b, c]: [Vec3A; 3], p: Vec3A) -> Over {
        let (x, y, way) = (b - a, c - a, p - a);
        let normal = x.cross(y);
        let whole = normal.length_squared().max(1e-16);
        let second = way.cross(y).dot(normal) / whole;
        let third = x.cross(way).dot(normal) / whole;
        let up = normal / whole.sqrt();
        Over {
            shares: [1.0 - second - third, second, third],
            up,
            high: way.dot(up),
        }
    }

    /// The corner that the place lies farthest away from, beyond the side across from it.
    #[inline]
    fn beyond(&self) -> Option<usize> {
        let [a, b, c] = self.shares;
        let k = if a <= b && a <= c {
            0
        } else if b <= c {
            1
        } else {
            2
        };
        (self.shares[k] < -1e-4).then_some(k)
    }
}

impl Cut {
    /// Finds the coats that cover a skirt.
    pub(super) fn covers(&self, dress: &Dress) -> Vec<Cover> {
        /// The coat goes on above an edge between two points that the bones carry in this part.
        const LOOSE: f32 = 0.35;
        let place = |k: u32| {
            let prime = &self.prime[k as usize];
            let fine = &dress.fine[usize::from(prime.mesh)];
            let k = prime.point as usize;
            (fine.mesh.points[k], fine.mesh.normals[k], fine.share[k])
        };
        let guide_of = |k: u32| self.samples[usize::from(self.prime[k as usize].sample)].guide;
        let out_of = |k: u32| {
            let sample = &self.samples[usize::from(self.prime[k as usize].sample)];
            place(sample.prime).1 * sample.outer
        };
        let mut covers = Vec::new();
        for (upper, over) in self.over.iter().enumerate() {
            for &lower in over {
                if !self.skirt[upper] || !self.skirt[usize::from(lower)] {
                    continue;
                }
                let mut tiles: Vec<Tile> = Vec::new();
                for (face, side) in &self.faces {
                    let known = face.iter().all(|&k| self.prime[k as usize].sample != NONE);
                    if !known || usize::from(guide_of(face[0])) != upper {
                        continue;
                    }
                    // The corners of a triangle on the inner side go around the other way.
                    let corners = match side {
                        [1.0, 1.0, 1.0] => *face,
                        [-1.0, -1.0, -1.0] => [face[0], face[2], face[1]],
                        _ => continue,
                    };
                    let [a, b, c] = corners.map(|k| place(k).0);
                    if (b - a).cross(c - a).dot(out_of(face[0])) > 0.0 {
                        tiles.push(Tile {
                            corners,
                            next: [NONE; 3],
                            inside: [0.0; 3],
                        });
                    }
                }
                if tiles.is_empty() || tiles.len() >= usize::from(NONE) {
                    continue;
                }
                let mut sides: HashMap<[u32; 2], Vec<(u16, usize)>> = HashMap::new();
                for (at, tile) in tiles.iter().enumerate() {
                    for k in 0..3 {
                        let (a, b) = (tile.corners[(k + 1) % 3], tile.corners[(k + 2) % 3]);
                        (sides.entry([a.min(b), a.max(b)]).or_default()).push((at as u16, k));
                    }
                }
                let mut rim: Vec<[Vec3; 2]> = Vec::new();
                for (ends, own) in &sides {
                    if let [(a, i), (b, j)] = own[..] {
                        tiles[usize::from(a)].next[i] = b;
                        tiles[usize::from(b)].next[j] = a;
                    } else if ends.iter().any(|&k| place(k).2 > LOOSE) {
                        rim.push(ends.map(|k| place(k).0));
                    }
                }
                for tile in &mut tiles {
                    tile.inside = tile.corners.map(|k| {
                        let p = place(k).0;
                        let far = |[a, b]: &[Vec3; 2]| {
                            let way = *b - *a;
                            let t = (p - *a).dot(way) / way.length_squared().max(1e-12);
                            (*a + way * t.clamp(0.0, 1.0)).distance(p)
                        };
                        rim.iter().map(far).fold(1.0, f32::min)
                    });
                }
                let middles: Vec<(Vec3, Vec3)> = (tiles.iter())
                    .map(|tile| {
                        let [a, b, c] = tile.corners.map(|k| place(k).0);
                        ((a + b + c) / 3.0, (b - a).cross(c - a))
                    })
                    .collect();
                let mut under = Vec::new();
                for (s, (sample, &(start, end))) in self.samples.iter().zip(&self.leads).enumerate()
                {
                    if sample.guide != lower {
                        continue;
                    }
                    let out = place(sample.prime).1 * sample.outer;
                    for k in start..end {
                        let (p, n, _) = place(k);
                        let best = (middles.iter().enumerate())
                            .filter(|(_, (_, up))| up.dot(out) > 0.0)
                            .map(|(at, (q, _))| (q.distance_squared(p), at))
                            .min_by(|a, b| a.0.total_cmp(&b.0));
                        if let Some((far, at)) = best
                            && far < REACH * REACH
                        {
                            under.push((k, at as u16, n.dot(out) > 0.0, s as u16));
                        }
                    }
                }
                covers.push(Cover {
                    lower,
                    thick: [upper, usize::from(lower)].map(|guide| self.thickness[guide]),
                    tiles,
                    under,
                });
            }
        }
        covers
    }

    /// Whether a coat covers a skirt.
    pub(super) fn is_covered(&self, guide: u16) -> bool {
        self.covers.iter().any(|cover| cover.lower == guide)
    }
}

impl Drape {
    /// Puts the leading points of the skirt below the coat. `normals` are those of the guide
    /// points, and `seeds` are the triangles that were over the points in the last frame.
    pub(super) fn tuck(
        &self,
        pattern: &Pattern,
        (skin, normals): (&Field, &[Vec3A]),
        prime: &mut [Placed],
        seeds: &mut Vec<Vec<u16>>,
        found: &mut [[Found; LIMBS]],
    ) {
        /// The most triangles that a point goes over in one frame.
        const MOST: u32 = 16;
        let cut = &pattern.cut;
        if seeds.len() != cut.covers.len() {
            let first = |cover: &Cover| cover.under.iter().map(|under| under.1).collect();
            *seeds = cut.covers.iter().map(first).collect();
        }
        for (cover, seeds) in cut.covers.iter().zip(seeds) {
            for (&(k, _, outer, s), seed) in cover.under.iter().zip(seeds) {
                let p = prime[k as usize].place;
                let mut tile = &cover.tiles[usize::from(*seed)];
                let mut over = Over::of(tile.corners.map(|k| prime[k as usize].place), p);
                // How far the place lies beside the coat.
                let mut aside = 0.0;
                for _ in 0..MOST {
                    let Some(side) = over.beyond() else { break };
                    if tile.next[side] == NONE {
                        let [a, b, c] =
                            [0, 1, 2].map(|n| prime[tile.corners[(side + n) % 3] as usize].place);
                        let long = (c - b).length().max(1e-6);
                        aside = -over.shares[side] * (b - a).cross(c - a).length() / long;
                        break;
                    }
                    *seed = tile.next[side];
                    tile = &cover.tiles[usize::from(*seed)];
                    over = Over::of(tile.corners.map(|k| prime[k as usize].place), p);
                }
                let (up, high) = (over.up, over.high);
                if aside > BESIDE || high > ON_TOP[1] {
                    continue;
                }
                let inside: f32 = (over.shares.iter().zip(&tile.inside))
                    .map(|(share, inside)| share.clamp(0.0, 1.0) * inside)
                    .sum();
                let open = if aside > 0.0 {
                    1.0
                } else {
                    1.0 - smooth(inside / INSIDE)
                };
                let sheets = cover.thick[0] + if outer { 0.0 } else { cover.thick[1] };
                let push = high + 2.0 * sheets + APART[1] + (APART[0] - APART[1]) * open;
                if push <= 0.0 {
                    continue;
                }
                let sample = &cut.samples[usize::from(s)];
                let guide = usize::from(sample.guide);
                let faces = normals[usize::from(sample.main)].dot(up) * cut.outward[guide];
                let share = smooth((ON_TOP[1] - high) / (ON_TOP[1] - ON_TOP[0]))
                    * smooth((faces - 0.1) / 0.3)
                    * smooth(1.0 - aside / BESIDE);
                if share <= 0.0 {
                    continue;
                }
                let mut push = push * share;
                if open > 0.0 {
                    let own = (usize::from(s), k as usize);
                    let room = self.room_below(pattern, skin, own, prime, found);
                    push = push.min(push + (room.max(0.0) - push) * open);
                }
                prime[k as usize].place -= up * push;
            }
        }
    }

    /// How far a drawn point of a skirt can go down until it lies on the body.
    fn room_below(
        &self,
        pattern: &Pattern,
        skin: &Field,
        (s, k): (usize, usize),
        prime: &[Placed],
        found: &mut [[Found; LIMBS]],
    ) -> f32 {
        let cut = &pattern.cut;
        let middle = prime[cut.samples[s].prime as usize].place;
        let Some(ground) = self.ground_of(pattern, skin, (s, middle), &mut found[s]) else {
            return f32::MAX;
        };
        let p = prime[k].place;
        let at = usize::from(walk(&cut.skin.near, &skin.place, ground.point, p, 12));
        let (far, _, _) = Patch::of(skin, &cut.skin.patch[at], cut.skin.reach[at]).measure(p);
        let guide = usize::from(cut.samples[s].guide);
        far + pattern.belt(skin, guide, at, p) - pattern.prime[k].room
    }
}
