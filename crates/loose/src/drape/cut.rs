//! What a dressed body gives the cloth, and everything about it that does not
//! change when a slider moves (`Cut`).

use std::collections::{BTreeMap, BinaryHeap, HashMap, HashSet};
use std::ops::Range;

use glam::{Mat4, Vec3, Vec3A};
use wide::f32x4;

use super::lead::{Follows, Spot, lead};
use super::relax::{Four, Pair};
use super::solve::free;

/// How many limbs a body has for the cloth: the trunk, the two arms and the
/// two legs. Cloth that lies between two limbs keeps off both.
pub const LIMBS: usize = 5;

/// A number for "none" in the lists of points.
pub(super) const NONE: u16 = u16::MAX;

/// The same for a point of a fine mesh.
const NONE_AT_ALL: usize = usize::MAX;

/// Points on the skeleton. All places are at rest, in the space of the
/// model, with Z up and in metres.
#[derive(Debug, Clone, Default)]
pub struct Skinned {
    pub points: Vec<Vec3>,
    pub normals: Vec<Vec3>,
    pub triangles: Vec<[u32; 3]>,
    /// The skeleton's nodes that carry each point, and how much.
    pub joints: Vec<[u32; 4]>,
    pub weights: Vec<[f32; 4]>,
}

/// How a loose part hangs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Hangs {
    /// Around the hips and the legs.
    Skirt,
    /// From an arm.
    Sleeve,
    /// From the shoulders down the back.
    Cape,
}

/// A guide: the simple sheet that the solver moves for one loose part. The
/// normals of its points are not read.
#[derive(Debug, Clone)]
pub struct Guide {
    pub hangs: Hangs,
    pub sheet: Skinned,
    /// 1 for a point that the body always carries, 0 for a free point. The body pulls a point
    /// between the two to its place, and a point below 0.5 only weakly.
    pub held: Vec<f32>,
    /// Half of the thickness of the cloth, in metres.
    pub thickness: f32,
    /// The distance between two samples, in metres. `None` stands for the usual one.
    pub test_gap: Option<f32>,
    /// The drawn cloth of a skirt comes out of the belly and the hips when the thighs come up to
    /// the chest, as in a flip. The surface of the body is raised there for it, which takes more
    /// time for a skirt that lies close to the body.
    pub lap: bool,
}

/// A fine mesh that follows the guides.
#[derive(Debug, Clone, Default)]
pub struct Fine {
    pub mesh: Skinned,
    /// The guide points that carry each point, counted through all guides of
    /// the body, and how much each one does.
    pub links: Vec<[u32; 4]>,
    pub carry: Vec<[f32; 4]>,
    /// How much of each point the guides carry. The bones carry the rest.
    pub share: Vec<f32>,
}

/// A node of the skeleton as the cloth sees it.
#[derive(Debug, Clone, Copy)]
pub struct Joint {
    pub parent: Option<usize>,
    /// Takes a point of the model at rest into the space of the node. None
    /// for a node that carries no points.
    pub bind: Option<Mat4>,
    /// The limb that it belongs to, below `LIMBS`. 0 is the trunk.
    pub limb: u8,
    /// The distance between the points that stand for the skin on this node,
    /// in metres. Thin limbs need closer points.
    pub grain: f32,
    /// For a helper bone that keeps a joint in shape: the bone that turns at this joint, and the
    /// share of its turn that the helper bone takes.
    pub helps: Option<(usize, f32)>,
}

/// A stiff object that hangs on a node, such as a weapon, as a capsule in the
/// space of the node.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Prop {
    pub node: usize,
    pub ends: [Vec3; 2],
    pub radius: f32,
}

/// A dressed body as the cloth sees it, on one setting of the sliders.
#[derive(Debug, Clone, Default)]
pub struct Dress {
    pub guides: Vec<Guide>,
    pub fine: Vec<Fine>,
    /// The whole skin, with the parts that clothes hide.
    pub skin: Skinned,
    /// The points of the garments that follow the body alone. Those that lie
    /// close to the skin make the body thicker.
    pub worn: Skinned,
    /// For each point of `worn`, the guides that lie below it although others lie on it, one
    /// bit for each of the first eight guides. A belt lies on a skirt and below a coat. An
    /// empty list means that there are no such points.
    pub on_top: Vec<u8>,
    pub joints: Vec<Joint>,
    /// The node whose movement through the world the cloth feels, such as
    /// the pelvis.
    pub anchor: usize,
}

/// One edge between two guide points. `level` tells how far the edge is from
/// the held points.
#[derive(Debug, Clone, Copy)]
pub(super) struct Edge {
    pub a: u16,
    pub b: u16,
    /// Whether `a` hangs from `b` (-1), `b` from `a` (1), or neither (0).
    pub down: i8,
}

/// A free point and the held point that it must stay near, with the way
/// between the two along the edges.
#[derive(Debug, Clone)]
pub(super) struct Tether {
    pub free: u16,
    pub held: u16,
    pub way: Vec<u16>,
}

/// The points that stand for the skin, and which of them are neighbours.
#[derive(Debug, Clone, Default)]
pub(super) struct Skin {
    /// The point of the skin's mesh that each one is.
    pub source: Vec<u32>,
    pub limb: Vec<u8>,
    /// The width of the area around each one that counts, in metres.
    pub reach: Vec<f32>,
    /// A point on the far side of the body, which tells how thick the body is
    /// below each one. `NONE` when there is none.
    pub across: Vec<u16>,
    /// The direct neighbours on the same limb, for the search of the nearest one. Each
    /// limb has a search of its own, so none of them ends on another limb.
    pub near: Vec<[u16; 8]>,
    /// Itself and the closest others along the skin.
    pub patch: Vec<[u16; PATCH]>,
    /// Groups of points that lie together, by the number of their middle
    /// point, with all of their members.
    pub groups: Vec<(u16, Vec<u16>)>,
    /// The groups of each limb.
    pub of_limb: [std::ops::Range<usize>; LIMBS],
    /// The group of each point.
    pub group: Vec<u16>,
    /// For each point of the skin's mesh and then of `Dress::worn`, the
    /// point that stands for it. `NONE` when no point does.
    pub home: Vec<u16>,
}

/// How many points around a place on the skin tell where the surface is.
pub(super) const PATCH: usize = 12;

/// A point of the fine mesh that is tested against the body in each step of
/// the solver.
#[derive(Debug, Clone, Copy)]
pub(super) struct Sample {
    /// Its number in `Cut::prime`.
    pub prime: u32,
    /// Its guide.
    pub guide: u16,
    /// The guide point that carries it most.
    pub main: u16,
    /// 1 when the normal of its point of the mesh points away from the body,
    /// and -1 for a point of the lining.
    pub outer: f32,
    /// The distance to the samples around it, in metres.
    pub apart: f32,
}

/// A point of a fine mesh that is worked out on its own. The lining and the
/// other side of a seam lie so close to such a point that they take its place
/// and its turn.
#[derive(Debug, Clone, Copy)]
pub(super) struct Prime {
    pub mesh: u16,
    pub point: u32,
    /// The point of the mesh whose guide points carry this one. It is the point itself, or
    /// the loose point beside it when this one lies at a seam.
    pub like: u32,
    /// The sample that lies closest on the same side of the cloth.
    pub sample: u16,
    /// Whether it is tested against the body on its own. See `lead`.
    pub leads: bool,
}

/// A drawn point of a fine mesh: its number in the mesh, and the prime point
/// that it follows.
#[derive(Debug, Clone, Copy)]
pub(super) struct Drawn {
    pub point: u32,
    pub prime: u32,
}

/// One guide's share of the lists in `Cut`.
#[derive(Debug, Clone, Default)]
pub(super) struct Part {
    pub guide: u16,
    pub triangles: Range<usize>,
    pub edges: Range<usize>,
    pub folds: Range<usize>,
    /// The same edges and folds in `Cut::fours` and `Cut::flats`.
    pub fours: Range<usize>,
    pub flats: Range<usize>,
    pub hinges: Range<usize>,
    pub tethers: Range<usize>,
    pub samples: Range<usize>,
    /// The first entry of the guide's samples in `Drape::below`.
    pub below: usize,
    /// The first entry of the samples below the guide in `Drape::found_above`.
    pub above: usize,
    /// Whether the solver needs the normal of the cloth at each sample. Other
    /// cloth lies on this guide, or an arm goes through it.
    pub faces: bool,
    /// Some samples all over the guide, where a search for the nearest one
    /// begins.
    pub beacons: Vec<u16>,
}

/// A place that has a sample, with its main guide point and its place on the guide.
type Taken = (Vec3, (u16, Vec3));

/// Which way the cloth lies: everything about a dressed body that stays the
/// same when a slider moves.
#[derive(Debug, Clone, Default)]
pub struct Cut {
    /// The number of the first point of each guide, and the number of all
    /// points at the end.
    pub(super) first: Vec<u16>,
    pub(super) hangs: Vec<Hangs>,
    /// Whether each guide hangs around the hips, with both arms outside of it. This is a skirt,
    /// and also the lower part of a coat.
    pub(super) skirt: Vec<bool>,
    pub(super) thickness: Vec<f32>,
    pub(super) triangles: Vec<[u16; 3]>,
    /// The sides and the corners of each triangle that lie at an open edge of the cloth.
    /// Bit k is for the side across from corner k, and bit 3 + k for the corner itself.
    pub(super) rims: Vec<u8>,
    /// For each guide, 1 when its triangles face away from the body, and -1
    /// when they face the body.
    pub(super) outward: Vec<f32>,
    /// For each sleeve, the arm that goes through it. `LIMBS` for all other
    /// guides.
    pub(super) arm: Vec<usize>,
    /// The line through the middle of each arm, from the shoulder to the
    /// knuckles, and of each leg, from the hip to the toes. Each place on it is
    /// the mean of a few joints. The first line is the one of limb 1.
    pub(super) axes: [Vec<Vec<usize>>; LIMBS - 1],
    /// The guide of each point.
    pub(super) of: Vec<u16>,
    pub(super) held: Vec<f32>,
    /// From the held points down.
    pub(super) edges: Vec<Edge>,
    /// Two points on the far sides of two triangles that share an edge.
    pub(super) folds: Vec<[u16; 2]>,
    /// The edges and the folds in groups of four. The shares in `fours` are for a change
    /// that both ends of an edge take, and the ones in `fours_down` for a change that only
    /// the lower end takes.
    pub(super) fours: Vec<Four>,
    pub(super) fours_down: Vec<[f32x4; 2]>,
    pub(super) flats: Vec<Four>,
    /// The two ends of each edge between two triangles of a skirt, and the far corners of the
    /// two.
    pub(super) hinges: Vec<[u16; 4]>,
    pub(super) tethers: Vec<Tether>,
    /// The held point closest to each point along the edges. A point without one, and a held
    /// point, has itself here.
    pub(super) root: Vec<u16>,
    /// 1 for a point of a skirt that hangs in front of the legs at rest, and -1 for one behind
    /// them. The line between the two goes through the middle of all skirts.
    pub(super) front: Vec<f32>,
    /// The neighbours of each point: a range of `ring`.
    pub(super) rings: Vec<(u32, u32)>,
    pub(super) ring: Vec<u16>,
    pub(super) skin: Skin,
    pub(super) samples: Vec<Sample>,
    /// The greatest distance between two samples, in metres.
    pub(super) apart: f32,
    /// The samples as a surface that other cloth lies on.
    pub(super) sample_near: Vec<[u16; 8]>,
    pub(super) sample_patch: Vec<[u16; PATCH]>,
    /// Whether a sample lies at an open edge of its cloth.
    pub(super) at_edge: Vec<bool>,
    /// The sample closest to each guide point.
    pub(super) guide_sample: Vec<u16>,
    /// For each guide, the guides that it lies on.
    pub(super) over: Vec<Vec<u16>>,
    /// For each skirt, the skirts whose inner sides face its own, as the front and the back
    /// panel of a costume. Neither goes through the other.
    pub(super) facing: Vec<Vec<u16>>,
    /// The guides in the order in which they are solved. A guide comes after
    /// the ones that it lies on, because it yields to them.
    pub(super) parts: Vec<Part>,
    pub(super) prime: Vec<Prime>,
    /// The drawn triangles between three prime points. A corner has the sign -1 when its
    /// prime point lies on the other side of the cloth than the triangle.
    pub(super) faces: Vec<([u32; 3], [f32; 3])>,
    /// The same triangles by the samples of their corners, with the length of their longest edge
    /// at rest. The ones of a sample are a range of `long`.
    pub(super) long: Vec<([u32; 3], f32)>,
    pub(super) longs: Vec<(u32, u32)>,
    /// The longest edge of these triangles at each point, in metres.
    pub(super) wide: Vec<f32>,
    /// The other ends of the long edges at each prime point: a range of `span`.
    pub(super) spans: Vec<(u32, u32)>,
    pub(super) span: Vec<u32>,
    /// The prime points of each sample are a range of `prime`.
    pub(super) flocks: Vec<(u32, u32)>,
    /// The leading points of each sample, at the start of its range in `flocks`.
    pub(super) leads: Vec<(u32, u32)>,
    /// For each prime point that does not lead, the leading points around it.
    pub(super) follows: Vec<Follows>,
    /// The samples whose leading points take points of each sample along.
    pub(super) led_by: Vec<Vec<u16>>,
    /// For each prime point, the samples around it and how much each of them
    /// counts. The first one is its own sample.
    pub(super) blend: Vec<([u16; 4], [f32; 4])>,
    /// The prime points at the seams, where the bones alone carry the cloth.
    /// The ones that a sample needs come first, and `sample_seams` counts them.
    pub(super) seams: Vec<u32>,
    pub(super) sample_seams: usize,
    /// For each prime point that the bones carry in part, the seam points next
    /// to it as places in `seams`, and how much each of them counts.
    pub(super) seam: Vec<([u16; 3], [f32; 3])>,
    /// The same for each sample, with the seam points of its own mesh.
    pub(super) sample_seam: Vec<([u16; 3], [f32; 3])>,
    /// For each fine mesh, the points that the cloth moves.
    pub(super) drawn: Vec<Vec<Drawn>>,
    /// The coats that lie over a skirt.
    pub(super) covers: Vec<super::tuck::Cover>,
}

/// How close two points of a fine mesh lie, in metres, so that one of them
/// follows the other.
const TWIN: f32 = 0.0026;

/// Two points closer than this at rest, with the same place on the guide, are copies of one point
/// of the cloth, in metres. The game draws them at the same place.
const COPY: f32 = 0.0001;

/// The inner side of thick cloth lies farther away. It follows the outer side when the two
/// points are not farther from each other than this many times half of the thickness.
const SIDES: f32 = 2.1;

/// Two sides of a thin rim can cross by this much, in metres.
const LIES: f32 = 0.0003;

/// The distance between the samples of a guide that asks for no other one, in metres.
pub(super) const SAMPLE: f32 = 0.052;

/// The same for cloth that hangs behind another sheet, at least `BEHIND` metres away from the
/// edge of that sheet. Nobody sees there how exactly it lies on the body. Its leading points
/// also stand `RARER` times as far apart.
const COVERED: f32 = 0.080;
const BEHIND: f32 = 0.05;
const RARER: f32 = 2.0;

/// The same for a coat that hangs from the shoulders. Its guide points stand about 11 cm apart,
/// and it hardly touches the body.
const COAT: f32 = 0.070;
const COAT_RARER: f32 = 1.4;

/// How far a garment may stand off the skin and still make the body thicker,
/// in metres.
pub(super) const WORN: f32 = 0.06;

impl Dress {
    /// The number of guide points.
    pub fn guide_points(&self) -> usize {
        self.guides.iter().map(|g| g.sheet.points.len()).sum()
    }
}

impl Cut {
    /// Whether a guide point belongs to a sleeve, which an arm takes along.
    #[inline]
    pub(super) fn on_arm(&self, k: usize) -> bool {
        self.arm[usize::from(self.of[k])] < LIMBS
    }

    /// Looks at a dressed body. This takes some tens of milliseconds, so it
    /// is done once when the clothes change.
    pub fn new(dress: &Dress) -> Result<Cut, String> {
        let mut cut = Cut::default();
        let count = dress.guide_points();
        if count == 0 || count >= usize::from(NONE) {
            return Err(format!("the guides have {count} points"));
        }
        if dress.skin.points.is_empty() {
            return Err("the body has no skin".into());
        }
        cut.sheets(dress);
        cut.axes = [
            arm_axis(dress, 1),
            arm_axis(dress, 2),
            leg_axis(dress, 3),
            leg_axis(dress, 4),
        ];
        cut.hang(dress);
        cut.skirt = (0..dress.guides.len())
            .map(|guide| cut.is_skirt(dress, guide))
            .collect();
        cut.skin = Skin::new(dress);
        cut.follow(dress)?;
        cut.layers(dress);
        cut.divide();
        cut.covers = cut.covers(dress);
        Ok(cut)
    }

    /// Whether a guide hangs around the hips. A coat with sleeves hangs from a seam below the
    /// arms, so the arms can never get to its inner side. A cloak hangs from the shoulders.
    fn is_skirt(&self, dress: &Dress, guide: usize) -> bool {
        /// The seam of a coat lies at least this far below the shoulders, in metres.
        const BELOW: f32 = 0.10;
        if self.hangs[guide] != Hangs::Cape {
            return self.hangs[guide] == Hangs::Skirt;
        }
        let shoulders = (self.axes[..2].iter())
            .filter_map(|line| line.first()?.first())
            .filter_map(|&k| dress.joints[k].bind)
            .map(|bind| bind.inverse().w_axis.z)
            .fold(f32::MAX, f32::min);
        let own = &dress.guides[guide];
        let held = || (own.sheet.points.iter().zip(&own.held)).filter(|(_, held)| **held >= 1.0);
        let highest = held().map(|(p, _)| p.z).fold(f32::MIN, f32::max);
        shoulders < f32::MAX && held().count() > 0 && highest < shoulders - BELOW
    }

    /// The room that the other cloth between a guide and the body takes, when each sheet keeps
    /// the distance `apart` from the next one.
    pub(super) fn below(&self, guide: usize, apart: f32) -> f32 {
        (self.over[guide].iter())
            .map(|&lower| self.thickness[usize::from(lower)] + apart)
            .sum()
    }

    /// The room that the other cloth on a guide takes.
    pub(super) fn above(&self, guide: usize, apart: f32) -> f32 {
        (self.over.iter().zip(&self.thickness))
            .filter(|(over, _)| over.contains(&(guide as u16)))
            .map(|(_, thick)| thick + apart)
            .sum()
    }

    /// Whether a limb always lies outside of a loose part, as an arm beside a skirt.
    pub(super) fn stays_out(&self, guide: usize, limb: usize) -> bool {
        self.skirt[guide] && matches!(limb, 1 | 2)
    }

    /// Whether a loose part always lies around the outside of a limb, as a skirt and a cape
    /// around the trunk and the legs, and a sleeve around its arm.
    pub(super) fn encloses(&self, guide: usize, limb: usize) -> bool {
        match self.hangs[guide] {
            Hangs::Skirt | Hangs::Cape => !matches!(limb, 1 | 2),
            Hangs::Sleeve => self.arm[guide] == limb,
        }
    }

    /// The number of guide points.
    pub fn points(&self) -> usize {
        self.of.len()
    }

    /// The guides' triangles.
    pub(super) fn sheets(&mut self, dress: &Dress) {
        let mut sides: BTreeMap<[u16; 2], Vec<u16>> = BTreeMap::new();
        for (at, guide) in dress.guides.iter().enumerate() {
            let first = self.of.len() as u16;
            self.first.push(first);
            self.hangs.push(guide.hangs);
            self.thickness.push(guide.thickness);
            self.of.extend(guide.sheet.points.iter().map(|_| at as u16));
            self.held.extend(&guide.held);
            self.arm.push(arm(dress, guide));
            for t in &guide.sheet.triangles {
                let t = t.map(|k| k as u16 + first);
                self.triangles.push(t);
                for k in 0..3 {
                    let (a, b) = (t[k], t[(k + 1) % 3]);
                    sides
                        .entry([a.min(b), a.max(b)])
                        .or_default()
                        .push(t[(k + 2) % 3]);
                }
            }
        }
        self.first.push(self.of.len() as u16);
        let mut ring = vec![Vec::new(); self.of.len()];
        let mut open = vec![false; self.of.len()];
        let mut at_rim = |a: u16, b: u16| {
            let hangs = [a, b].iter().any(|&k| self.held[usize::from(k)] < 1.0);
            let rim = hangs && sides[&[a.min(b), a.max(b)]].len() == 1;
            if rim {
                open[usize::from(a)] = true;
                open[usize::from(b)] = true;
            }
            u8::from(rim)
        };
        self.rims = (self.triangles.iter())
            .map(|t| {
                (0..3)
                    .map(|k| at_rim(t[(k + 1) % 3], t[(k + 2) % 3]) << k)
                    .sum()
            })
            .collect();
        for (rim, t) in self.rims.iter_mut().zip(&self.triangles) {
            *rim |= (0..3)
                .map(|k| u8::from(open[usize::from(t[k])]) << (3 + k))
                .sum::<u8>();
        }
        for (&[a, b], tops) in &sides {
            self.edges.push(Edge { a, b, down: 0 });
            ring[usize::from(a)].push(b);
            ring[usize::from(b)].push(a);
            if let &[c, d] = tops.as_slice()
                && c != d
            {
                let ends = [a, b, c, d];
                let free = ends.iter().any(|&k| self.held[usize::from(k)] < 1.0);
                if free && self.hangs[usize::from(self.of[usize::from(a)])] == Hangs::Skirt {
                    self.hinges.push(ends);
                }
                self.folds.push([c.min(d), c.max(d)]);
            }
        }
        self.folds.sort_unstable();
        self.folds.dedup();
        self.hinges.sort_unstable();
        for near in ring {
            let start = self.ring.len() as u32;
            self.ring.extend(near);
            self.rings.push((start, self.ring.len() as u32));
        }
    }

    /// Finds how every free point hangs from the held ones.
    fn hang(&mut self, dress: &Dress) {
        let points: Vec<Vec3> = (dress.guides.iter())
            .flat_map(|g| g.sheet.points.iter().copied())
            .collect();
        let skirts = (points.iter().zip(&self.of))
            .filter(|(_, guide)| self.hangs[usize::from(**guide)] == Hangs::Skirt);
        let (back, front) = skirts.fold((f32::MAX, f32::MIN), |(back, front), (p, _)| {
            (back.min(p.y), front.max(p.y))
        });
        let ahead = |p: &Vec3| {
            if p.y > 0.5 * (back + front) {
                1.0
            } else {
                -1.0
            }
        };
        self.front = points.iter().map(ahead).collect();
        let held: Vec<u16> = (0..self.of.len() as u16)
            .filter(|&k| self.held[usize::from(k)] >= 1.0)
            .collect();
        // The way from the nearest held point to each point.
        let (far, _) = self.ways(&points, &held);
        for edge in &mut self.edges {
            let (a, b) = (far[usize::from(edge.a)], far[usize::from(edge.b)]);
            // Two points in the same row share the work.
            let least = 0.35 * points[usize::from(edge.a)].distance(points[usize::from(edge.b)]);
            edge.down = match b - a {
                d if d > least => 1,
                d if d < -least => -1,
                _ => 0,
            };
        }
        let depth = |e: &Edge| far[usize::from(e.a)].min(far[usize::from(e.b)]);
        let of = &self.of;
        self.edges.sort_by(|x, y| {
            (of[usize::from(x.a)].cmp(&of[usize::from(y.a)])).then(depth(x).total_cmp(&depth(y)))
        });
        // Each free point keeps to its three nearest held points.
        let mut near: Vec<Vec<(f32, Tether)>> = vec![Vec::new(); self.of.len()];
        for &h in &held {
            let (far, from) = self.ways(&points, &[h]);
            for k in 0..self.of.len() {
                if self.held[k] >= 1.0 || !far[k].is_finite() {
                    continue;
                }
                let mut way = vec![k as u16];
                let mut at = k as u16;
                while at != h {
                    at = from[usize::from(at)];
                    way.push(at);
                }
                let tether = Tether {
                    free: k as u16,
                    held: h,
                    way,
                };
                near[k].push((far[k], tether));
            }
        }
        self.root = (0..self.of.len() as u16).collect();
        for (root, mut list) in self.root.iter_mut().zip(near) {
            list.sort_by(|a, b| a.0.total_cmp(&b.0));
            *root = list.first().map_or(*root, |(_, tether)| tether.held);
            self.tethers
                .extend(list.into_iter().take(3).map(|(_, tether)| tether));
        }
    }

    /// The length of the shortest way along the edges from any of `starts` to
    /// each point, and the point before it on that way.
    fn ways(&self, points: &[Vec3], starts: &[u16]) -> (Vec<f32>, Vec<u16>) {
        let mut far = vec![f32::INFINITY; points.len()];
        let mut from = vec![NONE; points.len()];
        let mut open = BinaryHeap::new();
        for &s in starts {
            far[usize::from(s)] = 0.0;
            open.push(Next {
                far: 0.0,
                at: u32::from(s),
            });
        }
        while let Some(Next { far: d, at }) = open.pop() {
            if d > far[at as usize] {
                continue;
            }
            let (start, end) = self.rings[at as usize];
            for &k in &self.ring[start as usize..end as usize] {
                let to = d + points[at as usize].distance(points[usize::from(k)]);
                if to < far[usize::from(k)] {
                    far[usize::from(k)] = to;
                    from[usize::from(k)] = at as u16;
                    open.push(Next {
                        far: to,
                        at: u32::from(k),
                    });
                }
            }
        }
        (far, from)
    }

    /// Chooses the points of the fine meshes that are worked out on their
    /// own, and the samples among them.
    fn follow(&mut self, dress: &Dress) -> Result<(), String> {
        let count = self.of.len();
        let cell = |p: Vec3, size: f32| (p / size).floor().as_ivec3().to_array();
        let mut seams = Vec::new();
        // A coat can have several meshes, and a point at the border of two meshes comes once in
        // each of them. `copies` has the drawn points of all meshes, each with its mesh, its
        // number and its prime point.
        let mut copies: HashMap<[i32; 3], Vec<(usize, usize, u32)>> = HashMap::new();
        for (number, fine) in dress.fine.iter().enumerate() {
            let n = fine.mesh.points.len();
            let sizes = [
                fine.links.len(),
                fine.carry.len(),
                fine.share.len(),
                fine.mesh.normals.len(),
            ];
            if sizes != [n; 4] {
                return Err(format!("the links of the fine mesh {number} do not fit it"));
            }
            if (fine.links.iter().flatten()).any(|&k| k as usize >= count) {
                return Err(format!(
                    "the fine mesh {number} follows a point that does not exist"
                ));
            }
            let mut boxes: HashMap<[i32; 3], Vec<u32>> = HashMap::new();
            let thickest = SIDES * self.thickness.iter().copied().fold(0.0, f32::max);
            let mut drawn = Vec::new();
            for i in 0..n {
                if fine.share[i] <= 0.0 {
                    continue;
                }
                let p = fine.mesh.points[i];
                let guide = self.of[fine.links[i][0] as usize];
                let normal = fine.mesh.normals[i].normalize_or_zero();
                let deep = SIDES * self.thickness[usize::from(guide)];
                let size = TWIN.max(thickest);
                let at = cell(p, size);
                let twin = cube(at)
                    .filter_map(|key| boxes.get(&key))
                    .flatten()
                    .copied()
                    .filter(|&k| {
                        let prime = &self.prime[k as usize];
                        let j = prime.point as usize;
                        let way = fine.mesh.points[j] - p;
                        let along = way.dot(normal);
                        // The other side of the cloth lies behind the point. What lies before it
                        // is the next flap.
                        let near = if fine.mesh.normals[j].dot(normal) < -0.7 {
                            (-deep..=LIES).contains(&along)
                                && way.distance_squared(normal * along) < TWIN * TWIN
                        } else {
                            way.length_squared() < TWIN * TWIN
                        };
                        near && self.of[fine.links[j][0] as usize] == guide
                            && (fine.share[j] - fine.share[i]).abs() < 0.08
                    })
                    .min_by(|&a, &b| {
                        let far = |k: u32| {
                            let j = self.prime[k as usize].point as usize;
                            fine.mesh.points[j].distance_squared(p)
                        };
                        far(a).total_cmp(&far(b))
                    });
                let prime = twin.unwrap_or_else(|| {
                    self.prime.push(Prime {
                        mesh: number as u16,
                        point: i as u32,
                        like: i as u32,
                        sample: NONE,
                        leads: false,
                    });
                    let new = self.prime.len() as u32 - 1;
                    boxes.entry(at).or_default().push(new);
                    new
                });
                // The copies of one point follow the same prime point, so the cloth does not tear
                // between two meshes. The other prime points stay, because the samples come
                // from them.
                let at = cell(p, TWIN);
                let prime = cube(at)
                    .filter_map(|key| copies.get(&key))
                    .flatten()
                    .find(|&&(mesh, j, _)| {
                        let other = &dress.fine[mesh];
                        other.mesh.points[j].distance_squared(p) < COPY * COPY
                            && other.links[j] == fine.links[i]
                            && other.carry[j] == fine.carry[i]
                            && (other.share[j] - fine.share[i]).abs() < 0.001
                    })
                    .map_or(prime, |&(_, _, prime)| prime);
                copies.entry(at).or_default().push((number, i, prime));
                drawn.push(Drawn {
                    point: i as u32,
                    prime,
                });
            }
            self.drawn.push(drawn);
            // The bones alone carry the points of the seam. The loose cloth next to them
            // starts where they are. Such a point has no guide points of its own, so it takes
            // those of the loosest point beside it.
            let mut beside = vec![NONE_AT_ALL; n];
            for t in &fine.mesh.triangles {
                let t = t.map(|i| i as usize);
                let loosest = (t.into_iter())
                    .max_by(|&a, &b| fine.share[a].total_cmp(&fine.share[b]))
                    .filter(|&i| fine.share[i] > 0.0);
                let Some(loosest) = loosest else {
                    continue;
                };
                for i in t.into_iter().filter(|&i| fine.share[i] <= 0.0) {
                    let last = beside[i];
                    if last == NONE_AT_ALL || fine.share[last] < fine.share[loosest] {
                        beside[i] = loosest;
                    }
                }
            }
            let mut taken: HashMap<[i32; 3], Vec<(Vec3, u16)>> = HashMap::new();
            for i in (0..n).filter(|&i| beside[i] != NONE_AT_ALL) {
                let p = fine.mesh.points[i];
                let guide = self.of[fine.links[beside[i]][0] as usize];
                let at = cell(p, TWIN);
                let twin = cube(at)
                    .filter_map(|key| taken.get(&key))
                    .flatten()
                    .any(|(q, of)| *of == guide && q.distance_squared(p) < TWIN * TWIN);
                if !twin {
                    taken.entry(at).or_default().push((p, guide));
                    seams.push(Prime {
                        mesh: number as u16,
                        point: i as u32,
                        like: beside[i] as u32,
                        sample: NONE,
                        leads: false,
                    });
                }
            }
        }
        if self.prime.is_empty() {
            return Err("no fine mesh follows a guide".into());
        }
        self.pick(dress);
        self.sort();
        self.find_faces(dress);
        self.prime.extend(seams);
        self.wide.resize(self.prime.len(), 0.0);
        self.spans.resize(self.prime.len(), (0, 0));
        self.join(dress);
        self.mix(dress);
        Ok(())
    }

    /// Finds the triangles between the prime points. Both sides of the cloth have the same
    /// ones, so each of them counts once.
    fn find_faces(&mut self, dress: &Dress) {
        /// The middle of a shorter edge is at most 2.5 mm deep in a round thigh when both of its
        /// ends lie on the skin, in metres.
        const LONG: f32 = 0.04;
        let mut known = HashSet::new();
        let mut spans: Vec<(u32, u32)> = Vec::new();
        self.wide = vec![0.0; self.prime.len()];
        for (number, (fine, drawn)) in dress.fine.iter().zip(&self.drawn).enumerate() {
            let mut of = vec![NONE_AT_ALL; fine.mesh.points.len()];
            for own in drawn {
                of[own.point as usize] = own.prime as usize;
            }
            for t in &fine.mesh.triangles {
                let own = t.map(|i| of[i as usize]);
                let [a, b, c] = own;
                if own.contains(&NONE_AT_ALL) || a == b || b == c || a == c {
                    continue;
                }
                let mut key = own;
                key.sort_unstable();
                if !known.insert(key) {
                    continue;
                }
                let own_side = t.map(|i| fine.mesh.normals[i as usize]);
                let [p, q, r] = t.map(|i| fine.mesh.points[i as usize]);
                let turned = (q - p).cross(r - p).dot(own_side.iter().sum()) < 0.0;
                let side: [f32; 3] = std::array::from_fn(|k| {
                    let prime = &self.prime[own[k]];
                    let mesh = usize::from(prime.mesh);
                    let normal = dress.fine[mesh].mesh.normals[prime.point as usize];
                    let itself = (mesh, prime.point) == (number, t[k]);
                    let same = itself || normal.dot(own_side[k]) > 0.0;
                    if same != turned { 1.0 } else { -1.0 }
                });
                self.faces.push((own.map(|k| k as u32), side));
                let longest = p.distance(q).max(q.distance(r)).max(r.distance(p));
                self.long.push((own.map(|k| k as u32), longest));
                for (k, (at, next)) in [(p, q), (q, r), (r, p)].into_iter().enumerate() {
                    let (ends, long) = ([own[k], own[(k + 1) % 3]], at.distance(next));
                    for own in ends {
                        self.wide[own] = self.wide[own].max(long);
                    }
                    if long > LONG {
                        let [a, b] = ends.map(|k| k as u32);
                        spans.extend([(a, b), (b, a)]);
                    }
                }
            }
        }
        // Two triangles share most edges.
        spans.sort_unstable();
        spans.dedup();
        self.span = spans.iter().map(|(_, end)| *end).collect();
        self.spans = (0..self.prime.len())
            .map(|k| {
                let to = |k| spans.partition_point(|(start, _)| (*start as usize) < k) as u32;
                (to(k), to(k + 1))
            })
            .collect();
        // Each triangle comes once for each sample that it has a corner of.
        let of = |k: u32| self.prime[k as usize].sample;
        let mut all: Vec<(u16, ([u32; 3], f32))> = Vec::new();
        for &(face, rest) in &self.long {
            let mut samples = face.map(of);
            samples.sort_unstable();
            all.extend(
                samples
                    .chunk_by(|a, b| a == b)
                    .map(|s| (s[0], (face, rest))),
            );
        }
        all.sort_by_key(|(sample, _)| *sample);
        self.long = all.iter().map(|(_, face)| *face).collect();
        self.longs = (0..self.samples.len())
            .map(|s| {
                let to = |s| all.partition_point(|(sample, _)| usize::from(*sample) < s) as u32;
                (to(s), to(s + 1))
            })
            .collect();
    }

    /// Adds the way out of each face to its corners, with its area as the weight.
    pub(super) fn add_faces(&self, place: impl Fn(usize) -> Vec3A, across: &mut [Vec3A]) {
        for (face, side) in &self.faces {
            let face = face.map(|k| k as usize);
            let [a, b, c] = face.map(&place);
            let way = (b - a).cross(c - a);
            face.into_iter()
                .zip(side)
                .for_each(|(k, side)| across[k] += way * *side);
        }
    }

    /// Puts the prime points of each sample side by side, and the leading ones first.
    fn sort(&mut self) {
        let mut order: Vec<u32> = (0..self.prime.len() as u32).collect();
        order.sort_by_key(|&k| {
            let prime = &self.prime[k as usize];
            (prime.sample, !prime.leads, k)
        });
        let mut new = vec![0u32; order.len()];
        for (at, &k) in order.iter().enumerate() {
            new[k as usize] = at as u32;
        }
        self.prime = order.iter().map(|&k| self.prime[k as usize]).collect();
        for sample in &mut self.samples {
            sample.prime = new[sample.prime as usize];
        }
        for drawn in self.drawn.iter_mut().flatten() {
            drawn.prime = new[drawn.prime as usize];
        }
        self.follows = (order.iter())
            .map(|&k| self.follows[k as usize])
            .map(|(links, weights)| (links.map(|k| new[k as usize]), weights))
            .collect();
        self.flocks = vec![(0, 0); self.samples.len()];
        self.leads = self.flocks.clone();
        for (at, prime) in self.prime.iter().enumerate() {
            let s = usize::from(prime.sample);
            let Some(range) = self.flocks.get_mut(s) else {
                continue;
            };
            if range.0 == range.1 {
                *range = (at as u32, at as u32);
                self.leads[s] = *range;
            }
            range.1 = at as u32 + 1;
            if prime.leads {
                self.leads[s].1 = range.1;
            }
        }
        self.led_by = (self.leads.iter().zip(&self.flocks))
            .map(|(&(_, start), &(_, end))| {
                let links = (self.follows[start as usize..end as usize].iter())
                    .flat_map(|(links, _)| links.map(|k| self.prime[k as usize].sample));
                let mut samples: Vec<u16> = links.collect();
                samples.sort_unstable();
                samples.dedup();
                samples
            })
            .collect();
    }

    /// Finds the samples around each prime point. The weights go to 0 at the
    /// distance of the next sample, so they change smoothly over the cloth.
    fn mix(&mut self, dress: &Dress) {
        /// Closer to a sample than this, the sample counts nearly alone.
        const CLOSE: f32 = 0.03;
        let place = |k: &Prime| dress.fine[usize::from(k.mesh)].mesh.points[k.point as usize];
        self.blend = (self.prime.iter())
            .map(|prime| {
                // A link that is not needed names the own sample with a weight of 0.
                let (mut links, mut weights) = ([prime.sample; 4], [0.0; 4]);
                let Some(near) = self.sample_near.get(usize::from(prime.sample)) else {
                    return (links, weights);
                };
                let mut list: Vec<(f32, u16)> = (near.iter().copied())
                    .chain([prime.sample])
                    .filter(|&s| s != NONE)
                    .map(|s| {
                        let sample = &self.prime[self.samples[usize::from(s)].prime as usize];
                        (place(sample).distance(place(prime)), s)
                    })
                    .collect();
                list.sort_by(|a, b| a.0.total_cmp(&b.0));
                let end = list.get(4).map_or(f32::MAX, |x| x.0) + 1e-4;
                for (at, &(far, s)) in list.iter().take(4).enumerate() {
                    links[at] = s;
                    weights[at] = (1.0 - far / end).powi(2) / (far * far + CLOSE * CLOSE);
                }
                let sum: f32 = weights.iter().sum::<f32>().max(1e-9);
                (links, weights.map(|w| w / sum))
            })
            .collect();
    }

    /// Finds the seam points next to each prime point between a seam and the
    /// free cloth. The drawn cloth goes along with the seam points of all its meshes. A sample
    /// goes along with those of its own mesh.
    fn join(&mut self, dress: &Dress) {
        let share = |k: &Prime| dress.fine[usize::from(k.mesh)].share[k.point as usize];
        let place = |k: &Prime| dress.fine[usize::from(k.mesh)].mesh.points[k.point as usize];
        let of = self.of.clone();
        let guide =
            |k: &Prime| of[dress.fine[usize::from(k.mesh)].links[k.like as usize][0] as usize];
        let all: Vec<u32> = (0..self.prime.len() as u32)
            .filter(|&k| share(&self.prime[k as usize]) <= 0.0)
            .collect();
        self.seam = vec![([NONE; 3], [0.0; 3]); self.prime.len()];
        self.sample_seam = vec![([NONE; 3], [0.0; 3]); self.samples.len()];
        let mut slot: HashMap<u32, u16> = HashMap::new();
        let samples: Vec<usize> = self.samples.iter().map(|s| s.prime as usize).collect();
        let primes: Vec<usize> = (0..self.prime.len()).collect();
        for (wanted, own) in [(true, samples), (false, primes)] {
            for (at, k) in own.into_iter().enumerate() {
                let prime = &self.prime[k];
                let own = share(prime);
                if own <= 0.0 || own >= 1.0 {
                    continue;
                }
                let mut near: Vec<(f32, u32)> = (all.iter())
                    .map(|&s| (&self.prime[s as usize], s))
                    .filter(|(seam, _)| !wanted || seam.mesh == prime.mesh)
                    .filter(|(seam, _)| guide(seam) == guide(prime))
                    .map(|(seam, s)| (place(seam).distance(place(prime)), s))
                    .collect();
                near.sort_by(|a, b| a.0.total_cmp(&b.0));
                // A seam point at the border of two meshes comes once in each of them.
                near.dedup_by(|b, a| {
                    let [a, b] = [a.1, b.1].map(|s| place(&self.prime[s as usize]));
                    a.distance_squared(b) < COPY * COPY
                });
                // The weights go to 0 at the distance of the next one, so they
                // change smoothly along the seam.
                let end = near.get(3).map_or(f32::MAX, |x| x.0) + 1e-4;
                let (mut links, mut weights) = ([NONE; 3], [0.0; 3]);
                for (n, &(far, s)) in near.iter().take(3).enumerate() {
                    let next = self.seams.len() as u16;
                    links[n] = *slot.entry(s).or_insert_with(|| {
                        self.seams.push(s);
                        next
                    });
                    weights[n] = 1.0 - far / end;
                }
                let sum: f32 = weights.iter().sum::<f32>().max(1e-9);
                let seam = if wanted {
                    &mut self.sample_seam[at]
                } else {
                    &mut self.seam[k]
                };
                *seam = (links, weights.map(|w| w / sum));
            }
            if wanted {
                self.sample_seams = self.seams.len();
            }
        }
    }

    /// The normal of the guide at each of its points, on the side that points
    /// away from the body.
    fn away(&mut self, dress: &Dress) -> Vec<Vec3> {
        let points: Vec<Vec3> = (dress.guides.iter())
            .flat_map(|g| g.sheet.points.iter().copied())
            .collect();
        let mut normals = vec![Vec3::ZERO; points.len()];
        // How much the normals of each guide point away from the skin.
        let mut votes = vec![0.0f32; dress.guides.len()];
        for t in &self.triangles {
            let [a, b, c] = t.map(|k| points[usize::from(k)]);
            let n = (b - a).cross(c - a);
            t.iter().for_each(|&k| normals[usize::from(k)] += n);
        }
        for (k, (p, n)) in points.iter().zip(&mut normals).enumerate() {
            *n = n.normalize_or_zero();
            let skin = (dress.skin.points.iter())
                .min_by(|a, b| a.distance_squared(*p).total_cmp(&b.distance_squared(*p)));
            if let Some(skin) = skin {
                votes[usize::from(self.of[k])] += (*p - *skin).dot(*n);
            }
        }
        self.outward = votes
            .iter()
            .map(|&vote| if vote < 0.0 { -1.0 } else { 1.0 })
            .collect();
        for (n, &guide) in normals.iter_mut().zip(&self.of) {
            *n *= self.outward[usize::from(guide)];
        }
        normals
    }

    /// The slits that end inside the cloth, such as the vent at the back of a skirt. Two
    /// open edges meet at the end of such a slit, and the cloth lies all around it.
    fn slits(&self, points: &[Vec3], normals: &[Vec3]) -> Vec<Slit> {
        /// The end of a slit has more cloth around it than this, in radians. A point at a
        /// straight edge has half a turn, and a corner of the cloth has less.
        const AROUND: f32 = 5.0;
        let mut angle = vec![0.0f32; points.len()];
        let mut edges: HashMap<[u16; 2], u32> = HashMap::new();
        for t in &self.triangles {
            for k in 0..3 {
                let [a, b, c] = [0, 1, 2].map(|by| t[(k + by) % 3]);
                let way = |to: u16| points[usize::from(to)] - points[usize::from(a)];
                angle[usize::from(a)] += way(b).angle_between(way(c));
                *edges.entry([a.min(b), a.max(b)]).or_default() += 1;
            }
        }
        (0..points.len())
            .filter(|&k| angle[k] > AROUND)
            .filter_map(|k| {
                let sides = (edges.iter())
                    .filter(|(ends, count)| **count == 1 && ends.contains(&(k as u16)))
                    .map(|(ends, _)| usize::from(ends[0] + ends[1]) - k)
                    .map(|to| (points[to] - points[k]).normalize_or_zero());
                let along = sides.sum::<Vec3>().normalize_or_zero();
                (along != Vec3::ZERO).then(|| Slit {
                    end: points[k],
                    along,
                    across: along.cross(normals[k]).normalize_or_zero(),
                })
            })
            .collect()
    }

    /// The guide points that are no more than two edges away from each one, in order. The
    /// two sides of a slit lie close to each other at rest, but they move apart.
    fn joined(&self) -> Vec<Vec<u16>> {
        let ring = |k: u16| {
            let (start, end) = self.rings[usize::from(k)];
            self.ring[start as usize..end as usize].iter().copied()
        };
        (0..self.of.len() as u16)
            .map(|k| {
                let mut near: Vec<u16> = (ring(k).flat_map(ring)).chain(ring(k)).collect();
                near.push(k);
                near.sort_unstable();
                near.dedup();
                near
            })
            .collect()
    }

    /// Whether another sheet hangs over each prime point and over the cloth around it.
    fn hides(&self, points: &[Vec3], place: impl Fn(&Prime) -> (u16, Vec3, Vec3)) -> Vec<bool> {
        /// The outer sheet lies at most this far away, and at most this far inside, in metres.
        const ABOVE: f32 = 0.15;
        const INSIDE: f32 = 0.02;
        let outer = |upper: u16, lower: u16| {
            let [upper, lower] = [upper, lower].map(usize::from);
            self.skirt[upper] && self.skirt[lower] && self.hangs[upper] > self.hangs[lower]
        };
        let over = |guide: u16| -> Vec<[Vec3; 3]> {
            (self.triangles.iter())
                .filter(|t| outer(self.of[usize::from(t[0])], guide))
                .map(|t| t.map(|k| points[usize::from(k)]))
                .collect()
        };
        let over: Vec<Vec<[Vec3; 3]>> = (0..self.hangs.len() as u16).map(over).collect();
        let below = |guide: u16, p: Vec3, up: Vec3| {
            let from = p - up * INSIDE;
            (over[usize::from(guide)].iter()).any(|t| hit(from, up * (ABOVE + INSIDE), t))
        };
        (self.prime.iter().map(place))
            .map(|(guide, p, up)| {
                let (x, y) = up.any_orthonormal_pair();
                let ways = [Vec3::ZERO, x, y, -x, -y];
                (ways.iter()).all(|way| below(guide, p + *way * BEHIND, up))
            })
            .collect()
    }

    /// Picks the samples: points of the fine meshes that lie evenly on the
    /// cloth. A sample stands only for the cloth that it is connected to.
    fn pick(&mut self, dress: &Dress) {
        let guides = dress.guides.len();
        let points: Vec<Vec3> = (dress.guides.iter())
            .flat_map(|g| g.sheet.points.iter().copied())
            .collect();
        let away = self.away(dress);
        let slits = self.slits(&points, &away);
        let joined = self.joined();
        // Whether two places on the cloth hang together. Each has its main guide point and
        // its place on the guide, because the two sides of a slit may lie on each other in
        // the fine mesh.
        let joined = |(a, p): (u16, Vec3), (b, q): (u16, Vec3)| {
            joined[usize::from(a)].binary_search(&b).is_ok()
                && !slits.iter().any(|slit| slit.parts(p, q))
        };
        let place = |prime: &Prime| {
            let fine = &dress.fine[usize::from(prime.mesh)];
            let i = prime.point as usize;
            let (links, carry) = (&fine.links[i], &fine.carry[i]);
            let most = (0..4)
                .max_by(|&a, &b| carry[a].total_cmp(&carry[b]))
                .unwrap_or(0);
            let main = links[most] as usize;
            let outer = if fine.mesh.normals[i].dot(away[main]) < 0.0 {
                -1.0
            } else {
                1.0
            };
            (
                fine.mesh.points[i],
                fine.mesh.normals[i] * outer,
                outer,
                (main as u16, on_guide(links, carry, &points)),
            )
        };
        let hides = self.hides(&points, |prime| {
            let fine = &dress.fine[usize::from(prime.mesh)];
            let guide = self.of[fine.links[prime.point as usize][0] as usize];
            let (p, n, ..) = place(prime);
            (guide, p, n)
        });
        let mut members: Vec<Vec<u32>> = vec![Vec::new(); guides];
        for (at, prime) in self.prime.iter().enumerate() {
            let fine = &dress.fine[usize::from(prime.mesh)];
            let guide = self.of[fine.links[prime.point as usize][0] as usize];
            members[usize::from(guide)].push(at as u32);
        }
        self.follows = vec![([0; 4], [0.0; 4]); self.prime.len()];
        let mut near = Vec::new();
        let mut patch = Vec::new();
        for (guide, members) in members.iter().enumerate() {
            let start = self.samples.len();
            let coat = self.skirt[guide] && self.hangs[guide] == Hangs::Cape;
            let usual = if coat { COAT } else { SAMPLE };
            let open = dress.guides[guide].test_gap.unwrap_or(usual);
            let covered = open.max(COVERED);
            self.apart = self.apart.max(covered);
            // The points farthest down the cloth come first, so that hems and
            // corners get samples.
            let first = usize::from(self.first[guide]);
            let end = usize::from(self.first[guide + 1]);
            let rim = open_points(&self.triangles, first..end);
            let near_rim = |p: Vec3| {
                (rim.iter())
                    .map(|&k| {
                        let points = &dress.guides[guide].sheet.points;
                        points[k - first].distance_squared(p)
                    })
                    .fold(f32::MAX, f32::min)
            };
            let mut order: Vec<(f32, u32)> = (members.iter())
                .filter(|&&k| {
                    let prime = &self.prime[k as usize];
                    dress.fine[usize::from(prime.mesh)].share[prime.point as usize] > 0.3
                })
                .map(|&k| (near_rim(place(&self.prime[k as usize]).0), k))
                .collect();
            order.sort_by(|a, b| a.0.total_cmp(&b.0));
            let mut taken: HashMap<[i32; 3], Vec<Taken>> = HashMap::new();
            for (_, k) in order {
                let (p, _, outer, main) = place(&self.prime[k as usize]);
                let apart = if hides[k as usize] { covered } else { open };
                let cell = (p / covered).floor().as_ivec3().to_array();
                let close =
                    cube(cell)
                        .filter_map(|key| taken.get(&key))
                        .flatten()
                        .any(|(q, other)| {
                            q.distance_squared(p) < apart * apart && joined(main, *other)
                        });
                if close {
                    continue;
                }
                taken.entry(cell).or_default().push((p, main));
                self.samples.push(Sample {
                    prime: k,
                    guide: guide as u16,
                    main: main.0,
                    outer,
                    apart,
                });
            }
            let prime = &self.prime;
            self.samples[start..].sort_by_key(|s| along(place(&prime[s.prime as usize]).0));
            let own: Vec<(Vec3, Vec3, (u16, Vec3))> = (self.samples[start..].iter())
                .map(|s| place(&self.prime[s.prime as usize]))
                .map(|(p, n, _, main)| (p, n, main))
                .collect();
            // Each point of the cloth goes to the sample next to it.
            for &k in members {
                let (p, n, _, main) = place(&self.prime[k as usize]);
                let best = (own.iter().enumerate())
                    .map(|(at, (q, m, other))| {
                        let turned = if n.dot(*m) < 0.2 { 0.0025 } else { 0.0 };
                        let apart = if joined(main, *other) { 0.0 } else { 1.0 };
                        (q.distance_squared(p) + turned + apart, at)
                    })
                    .min_by(|a, b| a.0.total_cmp(&b.0));
                self.prime[k as usize].sample = best.map_or(NONE, |(_, at)| (start + at) as u16);
            }
            let spots: Vec<Spot> = (members.iter())
                .map(|&k| place(&self.prime[k as usize]))
                .map(|(place, normal, outer, main)| Spot {
                    place,
                    normal: normal * outer,
                    main,
                })
                .collect();
            // The samples lead, and then the points at the open edges come first.
            let sampled: Vec<u32> = self.samples[start..].iter().map(|s| s.prime).collect();
            let mut order: Vec<(bool, f32, u32)> = (members.iter().zip(&spots).enumerate())
                .map(|(at, (k, spot))| (!sampled.contains(k), near_rim(spot.place), at as u32))
                .collect();
            order.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
            let order: Vec<u32> = order.iter().map(|x| x.2).collect();
            let rarer: Vec<f32> = (members.iter())
                .map(|&k| {
                    if hides[k as usize] {
                        RARER
                    } else if coat {
                        COAT_RARER
                    } else {
                        1.0
                    }
                })
                .collect();
            let follows = lead(&spots, &rarer, &order, joined);
            for (at, (&k, (links, weights))) in members.iter().zip(follows).enumerate() {
                self.prime[k as usize].leads = links[0] as usize == at;
                self.follows[k as usize] = (links.map(|k| members[k as usize]), weights);
            }
            for (p, n, main) in &own {
                let mut list: Vec<(f32, u16)> = (own.iter().enumerate())
                    .filter(|(_, (_, m, other))| n.dot(*m) > 0.0 && joined(*main, *other))
                    .map(|(at, (q, ..))| (q.distance_squared(*p), (start + at) as u16))
                    .collect();
                list.sort_by(|a, b| a.0.total_cmp(&b.0));
                near.push(first_of(list.iter().skip(1).map(|x| x.1)));
                patch.push(first_of(list.iter().map(|x| x.1)));
            }
            let samples = &self.samples[start..];
            self.at_edge
                .extend(own.iter().zip(samples).map(|((p, _, main), sample)| {
                    near_rim(*p) < (0.7 * sample.apart).powi(2) || {
                        // A point whose neighbours all lie on one side.
                        let mean = (own.iter())
                            .filter(|(q, _, other)| {
                                q.distance_squared(*p) < (1.8 * sample.apart).powi(2)
                                    && joined(*main, *other)
                            })
                            .fold((Vec3::ZERO, 0.0), |(sum, n), (q, ..)| (sum + *q, n + 1.0));
                        (mean.0 / mean.1).distance(*p) > 0.45 * sample.apart
                    }
                }));
            for k in first..end {
                let p = dress.guides[guide].sheet.points[k - first];
                let best = (own.iter().enumerate())
                    .map(|(at, (q, _, main))| {
                        let apart = if joined((k as u16, p), *main) {
                            0.0
                        } else {
                            1.0
                        };
                        (q.distance_squared(p) + apart, at)
                    })
                    .min_by(|a, b| a.0.total_cmp(&b.0))
                    .map_or(NONE, |(_, at)| (start + at) as u16);
                self.guide_sample.push(best);
            }
        }
        self.sample_near = near;
        self.sample_patch = patch;
    }

    /// Finds which guide lies on which other one.
    fn layers(&mut self, dress: &Dress) {
        /// Two sheets that come closer than this at rest touch each other in
        /// motion, in metres.
        const CLOSE: f32 = 0.45;
        let place = |s: &Sample| {
            let prime = &self.prime[s.prime as usize];
            let mesh = &dress.fine[usize::from(prime.mesh)].mesh;
            (
                mesh.points[prime.point as usize],
                mesh.normals[prime.point as usize] * s.outer,
            )
        };
        let guides = dress.guides.len();
        let own: Vec<Vec<(Vec3, Vec3)>> = (0..guides)
            .map(|g| {
                (self.samples.iter())
                    .filter(|s| usize::from(s.guide) == g)
                    .map(place)
                    .collect()
            })
            .collect();
        // How far the points of one sheet lie outside of another one, on
        // average, where the two lie over each other.
        let above = |a: usize, b: usize| {
            let mut heights = Vec::new();
            for (p, _) in &own[a] {
                let best = (own[b].iter()).min_by(|x, y| {
                    x.0.distance_squared(*p)
                        .total_cmp(&y.0.distance_squared(*p))
                });
                if let Some((q, n)) = best {
                    let way = *p - *q;
                    let up = way.dot(*n);
                    if (way - up * *n).length() < 1.2 * SAMPLE && up.abs() < 0.15 {
                        heights.push(up);
                    }
                }
            }
            (heights.len() > 4).then(|| heights.iter().sum::<f32>() / heights.len() as f32)
        };
        let gap = |a: usize, b: usize| {
            (own[a].iter())
                .flat_map(|(p, _)| own[b].iter().map(move |(q, _)| p.distance_squared(*q)))
                .fold(f32::MAX, f32::min)
                .sqrt()
        };
        // Whether two skirts have the legs between them.
        let mean = |a: usize| own[a].iter().map(|(_, n)| *n).sum::<Vec3>();
        let face =
            |a: usize, b: usize| self.skirt[a] && self.skirt[b] && mean(a).dot(mean(b)) < 0.0;
        self.over = vec![Vec::new(); guides];
        self.facing = vec![Vec::new(); guides];
        for a in 0..guides {
            for b in 0..a {
                if own[a].is_empty() || own[b].is_empty() || gap(a, b) > CLOSE {
                    continue;
                }
                let (upper, lower) = match self.hangs[a].cmp(&self.hangs[b]) {
                    std::cmp::Ordering::Greater => (a, b),
                    std::cmp::Ordering::Less => (b, a),
                    // Two skirts lie over each other only when they do so at
                    // rest. The halves of a coat hang side by side.
                    std::cmp::Ordering::Equal => match (above(a, b), above(b, a)) {
                        (Some(x), _) if x > 0.002 => (a, b),
                        (_, Some(x)) if x > 0.002 => (b, a),
                        _ => {
                            if face(a, b) {
                                self.facing[a].push(b as u16);
                                self.facing[b].push(a as u16);
                            }
                            continue;
                        }
                    },
                };
                self.over[upper].push(lower as u16);
            }
        }
    }
}

impl Cut {
    /// Divides the lists among the guides, and puts the guides in order.
    fn divide(&mut self) {
        let guides = self.hangs.len();
        let range = |of: &mut dyn Iterator<Item = u16>, guide: usize| {
            let (mut start, mut end) = (0, 0);
            for (at, own) in of.enumerate() {
                if usize::from(own) < guide {
                    start = at + 1;
                }
                if usize::from(own) <= guide {
                    end = at + 1;
                }
            }
            start..end.max(start)
        };
        let of = |k: u16| self.of[usize::from(k)];
        let (mut below, mut above) = (0, 0);
        let mut parts: Vec<Part> = Vec::new();
        for guide in 0..guides {
            let samples = range(&mut self.samples.iter().map(|s| s.guide), guide);
            let part = Part {
                guide: guide as u16,
                triangles: range(&mut self.triangles.iter().map(|t| of(t[0])), guide),
                edges: range(&mut self.edges.iter().map(|e| of(e.a)), guide),
                folds: range(&mut self.folds.iter().map(|f| of(f[0])), guide),
                fours: 0..0,
                flats: 0..0,
                hinges: range(&mut self.hinges.iter().map(|h| of(h[0])), guide),
                tethers: range(&mut self.tethers.iter().map(|t| of(t.free)), guide),
                below,
                above,
                beacons: samples.clone().step_by(12).map(|s| s as u16).collect(),
                faces: self.arm[guide] < LIMBS
                    || !self.over[guide].is_empty()
                    || !self.facing[guide].is_empty()
                    || self.over.iter().flatten().any(|&g| usize::from(g) == guide),
                samples,
            };
            below += part.samples.len() * self.over[guide].len();
            above += self.under(guide);
            parts.push(part);
        }
        for part in &mut parts {
            self.group(part);
        }
        let mut done = vec![false; guides];
        while !parts.is_empty() {
            let ready = |part: &Part| {
                (self.over[usize::from(part.guide)].iter()).all(|&g| done[usize::from(g)])
            };
            // Guides that lie on each other in a circle go one after the
            // other as they come.
            let at = parts.iter().position(ready).unwrap_or(0);
            let part = parts.remove(at);
            done[usize::from(part.guide)] = true;
            self.parts.push(part);
        }
    }

    /// How many samples lie below a guide. A sleeve is a closed tube, so no corner of other
    /// cloth comes out of it.
    pub(super) fn under(&self, guide: usize) -> usize {
        let inside = |of: &u16| self.over[guide].contains(of) || self.facing[guide].contains(of);
        (self.samples.iter())
            .filter(|s| self.arm[guide] == LIMBS && inside(&s.guide))
            .count()
    }

    /// Puts the edges and the folds of a guide into groups of four.
    fn group(&mut self, part: &mut Part) {
        let count = self.of.len();
        let held = |k: u16| self.held[usize::from(k)];
        // A held point never moves.
        let shares = |a: u16, b: u16, own: [f32; 2]| {
            if held(a) >= 1.0 {
                [0.0, free(held(b))]
            } else if held(b) >= 1.0 {
                [1.0, 0.0]
            } else {
                own
            }
        };
        let edges = &self.edges[part.edges.clone()];
        let pairs: Vec<Pair> = (edges.iter())
            .map(|e| ([e.a, e.b], shares(e.a, e.b, [0.5; 2])))
            .collect();
        let start = self.fours.len();
        self.fours
            .extend(Four::group(&pairs, part.edges.start, count));
        part.fours = start..self.fours.len();
        for four in &self.fours[part.fours.clone()] {
            let down = four.pairs.map(|k| {
                self.edges.get(usize::from(k)).map_or([0.0; 2], |e| {
                    let own = match e.down {
                        1 => [0.0, 1.0],
                        -1 => [1.0, 0.0],
                        _ => [0.5; 2],
                    };
                    shares(e.a, e.b, own)
                })
            });
            self.fours_down
                .push([0, 1].map(|side| f32x4::new(down.map(|own| own[side]))));
        }
        let pairs: Vec<Pair> = (self.folds[part.folds.clone()].iter())
            .map(|&[a, b]| ([a, b], shares(a, b, [0.5; 2])))
            .collect();
        let start = self.flats.len();
        self.flats
            .extend(Four::group(&pairs, part.folds.start, count));
        part.flats = start..self.flats.len();
    }
}

/// The arm that holds a sleeve. `LIMBS` for all other guides.
fn arm(dress: &Dress, guide: &Guide) -> usize {
    let mut parts = [0.0f32; LIMBS + 1];
    let sheet = &guide.sheet;
    for ((joints, weights), held) in sheet.joints.iter().zip(&sheet.weights).zip(&guide.held) {
        for (&joint, weight) in joints.iter().zip(weights).filter(|_| *held >= 1.0) {
            if let Some(joint) = dress.joints.get(joint as usize) {
                parts[usize::from(joint.limb).min(LIMBS - 1)] += weight;
            }
        }
    }
    match guide.hangs {
        Hangs::Sleeve if parts[1] + parts[2] > 0.0 => {
            if parts[1] > parts[2] {
                1
            } else {
                2
            }
        }
        _ => LIMBS,
    }
}

/// The joints in the middle of an arm, from the shoulder down. The hand is the
/// joint with the most fingers, and the line ends in the middle of them.
fn arm_axis(dress: &Dress, limb: u8) -> Vec<Vec<usize>> {
    let own = |k: usize| dress.joints[k].limb == limb && dress.joints[k].bind.is_some();
    let children = |k: usize| -> Vec<usize> {
        (0..dress.joints.len())
            .filter(|&c| own(c) && dress.joints[c].parent == Some(k))
            .filter(|&c| dress.joints[c].helps.is_none())
            .collect()
    };
    // All skin of a forearm can hang on its helper bones. One of them then tells where its joint
    // lies.
    let stands_for = |k: usize| {
        let share = |c: usize| (dress.joints[c].helps.filter(|h| h.0 == k)).map(|h| h.1);
        (0..dress.joints.len())
            .filter(|&c| own(c) && share(c).is_some())
            .max_by(|&a, &b| share(a).unwrap_or(0.0).total_cmp(&share(b).unwrap_or(0.0)))
    };
    let hand = (0..dress.joints.len())
        .filter(|&k| own(k))
        .map(|k| (children(k).len(), k))
        .max_by_key(|&(count, k)| (count, std::cmp::Reverse(k)));
    let Some((_, hand)) = hand else {
        return Vec::new();
    };
    let mut line = vec![children(hand)];
    let mut at = Some(hand);
    while let Some(k) = at.filter(|_| line.len() < 8) {
        if own(k) {
            line.push(vec![k]);
        } else if let Some(k) = stands_for(k) {
            line.push(vec![k]);
        }
        at = dress.joints[k].parent;
    }
    line.retain(|list| !list.is_empty());
    line.reverse();
    line
}

/// The joints in the middle of a leg, from the hip down to the last one.
fn leg_axis(dress: &Dress, limb: u8) -> Vec<Vec<usize>> {
    let own = |k: usize| {
        let joint = &dress.joints[k];
        joint.limb == limb && joint.bind.is_some() && joint.helps.is_none()
    };
    let chain = |k: usize| -> Vec<usize> {
        let up = std::iter::successors(Some(k), |&k| dress.joints[k].parent);
        up.take(dress.joints.len()).filter(|&k| own(k)).collect()
    };
    (0..dress.joints.len())
        .filter(|&k| own(k))
        .map(chain)
        .max_by_key(Vec::len)
        .map(|chain| chain.into_iter().rev().map(|k| vec![k]).collect())
        .unwrap_or_else(Vec::new)
}

/// The next point of a search along the edges, the nearest first.
struct Next {
    far: f32,
    at: u32,
}

impl PartialEq for Next {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other).is_eq()
    }
}

impl Eq for Next {}

impl PartialOrd for Next {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Next {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        (other.far.total_cmp(&self.far)).then(other.at.cmp(&self.at))
    }
}

/// A slit that ends inside the cloth.
struct Slit {
    end: Vec3,
    /// The way from its end to the edge of the cloth, and the way from one side to the other.
    along: Vec3,
    across: Vec3,
}

impl Slit {
    /// Whether the slit lies between two places on the guide.
    fn parts(&self, p: Vec3, q: Vec3) -> bool {
        let (p, q) = (p - self.end, q - self.end);
        let (a, b) = (p.dot(self.across), q.dot(self.across));
        a * b < 0.0 && p.lerp(q, a / (a - b)).dot(self.along) > 0.0
    }
}

/// The place on the guide of a point that these guide points carry.
fn on_guide(links: &[u32; 4], carry: &[f32; 4], points: &[Vec3]) -> Vec3 {
    let all = links.iter().zip(carry);
    let sum: Vec3 = all.clone().map(|(&k, &w)| points[k as usize] * w).sum();
    sum / all.map(|(_, w)| w).sum::<f32>().max(1e-6)
}

/// The first numbers of a list in an array of fixed size.
fn first_of<const N: usize>(list: impl Iterator<Item = u16>) -> [u16; N] {
    let mut out = [NONE; N];
    for (slot, x) in out.iter_mut().zip(list) {
        *slot = x;
    }
    out
}

/// Whether the way `way` from `p` goes through a triangle.
fn hit(p: Vec3, way: Vec3, &[a, b, c]: &[Vec3; 3]) -> bool {
    let (u, v, w) = (a - p, b - p, c - p);
    let sides = [u.cross(v), v.cross(w), w.cross(u)].map(|side| side.dot(way));
    let whole: f32 = sides.iter().sum();
    let one = sides.iter().all(|side| *side >= 0.0) || sides.iter().all(|side| *side <= 0.0);
    let far = (u * sides[1] + v * sides[2] + w * sides[0]).dot(way) / whole;
    one && whole != 0.0 && (0.0..=way.length_squared()).contains(&far)
}

/// A number for a place, so that places close to each other mostly get numbers
/// close to each other: the bits of its box along the three axes, in turn.
fn along(p: Vec3) -> u32 {
    let cell = ((p + 3.0) / 0.02)
        .clamp(Vec3::ZERO, Vec3::splat(1023.0))
        .as_uvec3();
    (0..10).fold(0, |out, bit| {
        let own = |x: u32, shift: u32| (x >> bit & 1) << (3 * bit + shift);
        out | own(cell.x, 0) | own(cell.y, 1) | own(cell.z, 2)
    })
}

/// The boxes around a box, with the box itself.
pub(super) fn cube([x, y, z]: [i32; 3]) -> impl Iterator<Item = [i32; 3]> {
    (x - 1..=x + 1).flat_map(move |x| {
        (y - 1..=y + 1).flat_map(move |y| (z - 1..=z + 1).map(move |z| [x, y, z]))
    })
}

/// The neighbours of each of `n` points along the triangles, as the start of
/// each point's list, and the lists.
/// `seams` are pairs of points that are neighbours without a triangle.
fn around(n: usize, triangles: &[[u32; 3]], seams: &[[u32; 2]]) -> (Vec<u32>, Vec<u32>) {
    let mut pairs: Vec<(u32, u32)> = (triangles.iter())
        .flat_map(|&[a, b, c]| [(a, b), (b, a), (b, c), (c, b), (c, a), (a, c)])
        .chain(seams.iter().flat_map(|&[a, b]| [(a, b), (b, a)]))
        .collect();
    pairs.sort_unstable();
    pairs.dedup();
    let mut start = vec![0u32; n + 1];
    for &(a, _) in &pairs {
        start[a as usize + 1] += 1;
    }
    for k in 0..n {
        start[k + 1] += start[k];
    }
    (start, pairs.into_iter().map(|(_, b)| b).collect())
}

/// The radius of the ball inside a body that touches its surface at `p`, with
/// the normal `n`, and also at `q`.
pub(super) fn ball(p: Vec3, n: Vec3, q: Vec3) -> f32 {
    let way = p - q;
    let up = way.dot(n);
    if up > 1e-4 {
        way.length_squared() / (2.0 * up)
    } else {
        f32::MAX
    }
}

/// Joins the open edges of a surface to the parts of it that lie next to them
/// without a common point. The skin ends below the hem of the underwear in
/// this way. A hand that hangs beside a thigh has no common skin with it, so only parts of
/// the same limb are joined, or a limb and the trunk. `limb` tells the limb of a point.
fn seams(mesh: &Skinned, triangles: &[[u32; 3]], limb: impl Fn(u32) -> u8) -> Vec<[u32; 2]> {
    /// How far a hem may lie from the skin, in metres.
    const FAR: f32 = 0.025;
    let n = mesh.points.len();
    // The connected parts of the surface.
    let mut part: Vec<u32> = (0..n as u32).collect();
    fn top(part: &mut [u32], mut k: u32) -> u32 {
        while part[k as usize] != k {
            part[k as usize] = part[part[k as usize] as usize];
            k = part[k as usize];
        }
        k
    }
    let mut sides: HashMap<[u32; 2], u32> = HashMap::new();
    for t in triangles {
        for k in 0..3 {
            let (a, b) = (t[k], t[(k + 1) % 3]);
            *sides.entry([a.min(b), a.max(b)]).or_default() += 1;
            let (a, b) = (top(&mut part, a), top(&mut part, b));
            part[a as usize] = b;
        }
    }
    let mut open: Vec<u32> = sides
        .into_iter()
        .filter(|x| x.1 == 1)
        .flat_map(|(side, _)| side)
        .collect();
    open.sort_unstable();
    open.dedup();
    let cell = |p: Vec3| (p / FAR).floor().as_ivec3().to_array();
    let mut boxes: HashMap<[i32; 3], Vec<u32>> = HashMap::new();
    let mut used: Vec<u32> = triangles.iter().flatten().copied().collect();
    used.sort_unstable();
    used.dedup();
    for i in used {
        boxes
            .entry(cell(mesh.points[i as usize]))
            .or_default()
            .push(i);
    }
    let mut out = Vec::new();
    for i in open {
        let (p, n) = (mesh.points[i as usize], mesh.normals[i as usize]);
        let own = top(&mut part, i);
        let joins = |k: u32| limb(i) == limb(k) || limb(i) == 0 || limb(k) == 0;
        let best = cube(cell(p))
            .filter_map(|key| boxes.get(&key))
            .flatten()
            .filter(|&&k| mesh.normals[k as usize].dot(n) > 0.3 && joins(k))
            .map(|&k| (mesh.points[k as usize].distance_squared(p), k))
            .filter(|&(far, k)| far < FAR * FAR && top(&mut part, k) != own)
            .min_by(|a, b| a.0.total_cmp(&b.0));
        out.extend(best.map(|(_, k)| [i, k]));
    }
    out
}

/// The points of a sheet that lie at an open edge.
fn open_points(triangles: &[[u16; 3]], own: std::ops::Range<usize>) -> Vec<usize> {
    let mut sides: HashMap<[u16; 2], u32> = HashMap::new();
    for t in triangles {
        for k in 0..3 {
            let (a, b) = (t[k], t[(k + 1) % 3]);
            *sides.entry([a.min(b), a.max(b)]).or_default() += 1;
        }
    }
    let mut out: Vec<usize> = (sides.into_iter())
        .filter(|&(_, times)| times == 1)
        .flat_map(|(side, _)| side.map(usize::from))
        .filter(|k| own.contains(k))
        .collect();
    out.sort_unstable();
    out.dedup();
    out
}

impl Skin {
    /// Chooses points that stand for the skin. They lie evenly, closer to
    /// each other on thin limbs, and they know their neighbours along the
    /// skin.
    fn new(dress: &Dress) -> Skin {
        let mesh = &dress.skin;
        let n = mesh.points.len();
        // Points at the same place count as one.
        let mut places: HashMap<[i32; 3], u32> = HashMap::new();
        let one: Vec<u32> = (mesh.points.iter().enumerate())
            .map(|(i, p)| {
                let key = (*p / 2e-5).round().as_ivec3().to_array();
                *places.entry(key).or_insert(i as u32)
            })
            .collect();
        let triangles: Vec<[u32; 3]> = (mesh.triangles.iter())
            .map(|t| t.map(|k| one[k as usize]))
            .filter(|[a, b, c]| a != b && b != c && c != a)
            .collect();
        let node = |i: u32| {
            let (joints, weights) = (mesh.joints[i as usize], mesh.weights[i as usize]);
            let most = (0..4)
                .max_by(|&a, &b| weights[a].total_cmp(&weights[b]))
                .unwrap_or(0);
            joints[most] as usize
        };
        let joint = |i: u32| dress.joints[node(i)];
        let seams = seams(mesh, &triangles, |i| joint(i).limb);
        let around = around(n, &triangles, &seams);
        let used: Vec<u32> = (0..n as u32)
            .filter(|&i| around.0[i as usize] < around.0[i as usize + 1])
            .collect();
        // The first pass takes the points farthest from the middle of the
        // body's thin parts first, so that finger tips and toes are kept.
        let mut boxes: HashMap<[i32; 3], Vec<u32>> = HashMap::new();
        let mut out = Skin::default();
        let widest = (dress.joints.iter()).map(|j| j.grain).fold(0.01, f32::max);
        let cell = |p: Vec3| (p / widest).floor().as_ivec3().to_array();
        let mut order = used.clone();
        // An even order over the whole body that does not follow the rows of
        // the mesh.
        order.sort_by_key(|i| i.wrapping_mul(2_654_435_761));
        for i in order {
            let p = mesh.points[i as usize];
            let grain = joint(i).grain;
            let key = cell(p);
            let close = cube(key)
                .filter_map(|key| boxes.get(&key))
                .flatten()
                .any(|&k| {
                    let other = out.source[k as usize];
                    let normal = mesh.normals[i as usize].dot(mesh.normals[other as usize]);
                    normal > -0.2 && mesh.points[other as usize].distance_squared(p) < grain * grain
                });
            if close {
                continue;
            }
            boxes.entry(key).or_default().push(out.source.len() as u32);
            out.source.push(i);
        }
        // Neighbours lie close to each other in the lists too, because the
        // solver reads many of them together.
        out.source
            .sort_by_key(|&i| (joint(i).limb, along(mesh.points[i as usize])));
        out.limb = out
            .source
            .iter()
            .map(|&i| joint(i).limb.min(LIMBS as u8 - 1))
            .collect();
        // The area of each point: the nearest one along the skin.
        let mut far = vec![f32::INFINITY; n];
        let mut home = vec![NONE; n];
        let mut open = BinaryHeap::new();
        for (k, &i) in out.source.iter().enumerate() {
            far[i as usize] = 0.0;
            home[i as usize] = k as u16;
            open.push(Next { far: 0.0, at: i });
        }
        while let Some(Next { far: d, at }) = open.pop() {
            if d > far[at as usize] {
                continue;
            }
            let i = at as usize;
            for &k in &around.1[around.0[i] as usize..around.0[i + 1] as usize] {
                let to = d + mesh.points[i].distance(mesh.points[k as usize]);
                if to < far[k as usize] {
                    far[k as usize] = to;
                    home[k as usize] = home[i];
                    open.push(Next { far: to, at: k });
                }
            }
        }
        let count = out.source.len();
        let mut sides: Vec<Vec<u16>> = vec![Vec::new(); count];
        for &i in &used {
            let own = home[i as usize];
            for &k in &around.1[around.0[i as usize] as usize..around.0[i as usize + 1] as usize] {
                let other = home[k as usize];
                if own != other && own != NONE && other != NONE {
                    sides[usize::from(own)].push(other);
                }
            }
        }
        for list in &mut sides {
            list.sort_unstable();
            list.dedup();
        }
        let place = |k: u16| mesh.points[out.source[usize::from(k)] as usize];
        for k in 0..count as u16 {
            let p = place(k);
            let by_distance = |list: &mut Vec<u16>| {
                list.sort_by(|&a, &b| {
                    (place(a).distance_squared(p)).total_cmp(&place(b).distance_squared(p))
                });
            };
            let mut near = sides[usize::from(k)].clone();
            by_distance(&mut near);
            let mut wide: Vec<u16> = (near.iter())
                .flat_map(|&a| sides[usize::from(a)].iter().copied())
                .chain(near.iter().copied())
                .filter(|&a| a != k)
                .collect();
            wide.sort_unstable();
            wide.dedup();
            by_distance(&mut wide);
            let step = (near.iter().take(6))
                .map(|&a| place(a).distance(p))
                .sum::<f32>()
                / near.len().clamp(1, 6) as f32;
            out.reach.push((1.55 * step).clamp(0.015, 0.09));
            // At the border of a limb, the next points of the limb take the free places.
            let beyond = wide.iter().filter(|a| !near.contains(a));
            let next = first_of(
                (near.iter().chain(beyond))
                    .copied()
                    .filter(|&a| out.limb[usize::from(a)] == out.limb[usize::from(k)])
                    .take(near.len()),
            );
            out.near.push(next);
            out.patch.push(first_of(std::iter::once(k).chain(wide)));
        }
        out.span(mesh);
        out.group(mesh);
        // Points at the same place have the same home.
        for i in 0..n {
            home[i] = home[one[i] as usize];
        }
        out.home = home;
        out.clothe(dress, widest);
        out
    }

    /// Finds the point on the far side of the body that is closest to being
    /// opposite of each point: the largest ball inside the body that touches
    /// the point also touches the other one.
    fn span(&mut self, mesh: &Skinned) {
        let own: Vec<(Vec3, Vec3)> = (self.source.iter())
            .map(|&i| {
                (
                    mesh.points[i as usize],
                    mesh.normals[i as usize].normalize_or(Vec3::Z),
                )
            })
            .collect();
        self.across = (own.iter())
            .map(|(p, n)| {
                (own.iter().enumerate())
                    .filter(|(_, (_, m))| n.dot(*m) < -0.2)
                    .map(|(at, (q, _))| (ball(*p, *n, *q), at as u16))
                    .min_by(|a, b| a.0.total_cmp(&b.0))
                    .map_or(NONE, |(_, at)| at)
            })
            .collect();
    }

    /// Puts the points into groups, so that a whole group far from all cloth
    /// can be left out.
    fn group(&mut self, mesh: &Skinned) {
        /// The size of a group, in metres.
        const SIZE: f32 = 0.15;
        let place = |k: usize| mesh.points[self.source[k] as usize];
        let count = self.source.len();
        let mut of = vec![usize::MAX; count];
        let mut middles: Vec<usize> = Vec::new();
        for k in 0..count {
            let close = (middles.iter())
                .any(|&m| self.limb[m] == self.limb[k] && place(m).distance(place(k)) < SIZE);
            if !close {
                middles.push(k);
            }
        }
        let mut groups: Vec<(u16, Vec<u16>)> = Vec::new();
        for &m in &middles {
            groups.push((m as u16, Vec::new()));
        }
        for (k, own) in of.iter_mut().enumerate() {
            let best = (middles.iter().enumerate())
                .filter(|&(_, &m)| self.limb[m] == self.limb[k])
                .min_by(|a, b| {
                    (place(*a.1).distance_squared(place(k)))
                        .total_cmp(&place(*b.1).distance_squared(place(k)))
                })
                .map_or(0, |(at, _)| at);
            *own = best;
            groups[best].1.push(k as u16);
        }
        self.group = of.iter().map(|&at| at as u16).collect();
        // The points lie in the order of the limbs, and so do the groups.
        self.of_limb = std::array::from_fn(|limb| {
            let first = |limb: usize| {
                groups.partition_point(|(m, _)| usize::from(self.limb[usize::from(*m)]) < limb)
            };
            first(limb)..first(limb + 1)
        });
        self.groups = groups;
    }

    /// Finds the point of the skin below each point of the garments.
    fn clothe(&mut self, dress: &Dress, widest: f32) {
        let mesh = &dress.skin;
        let size = widest.max(WORN);
        let cell = |p: Vec3| (p / size).floor().as_ivec3().to_array();
        let mut boxes: HashMap<[i32; 3], Vec<u16>> = HashMap::new();
        for (k, &i) in self.source.iter().enumerate() {
            let p = mesh.points[i as usize];
            boxes.entry(cell(p)).or_default().push(k as u16);
        }
        for p in &dress.worn.points {
            let best = cube(cell(*p))
                .filter_map(|key| boxes.get(&key))
                .flatten()
                .map(|&k| {
                    (
                        mesh.points[self.source[usize::from(k)] as usize].distance_squared(*p),
                        k,
                    )
                })
                .min_by(|a, b| a.0.total_cmp(&b.0))
                .filter(|(far, _)| *far < (WORN + widest) * (WORN + widest));
            self.home.push(best.map_or(NONE, |(_, k)| k));
        }
    }
}
