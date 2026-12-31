//! Arms and weapons that press a skirt against the body, in the drawn cloth.
//!
//! The solver knows the cloth at one place for every 4 cm. A hand and a hilt are not much
//! wider than that, so the drawn cloth beside them would still stand up and go through their
//! sides. Real cloth lies in a shallow valley there: it goes below the arm, and it leaves the
//! arm at a slope.

use glam::{Affine3A, Vec3A, Vec4};
use wide::f32x4;

use super::Drape;
use super::cut::{LIMBS, NONE};
use super::fine::{BESIDE, Placed};
use super::gown::keeps_out;
use super::limb::smooth;
use super::pattern::{MIDDLE, Pattern, line, walk};
use super::skin::{Field, Found, Patch, dot, on_line};
use super::solve::{AWAY, Bed, ends, limit};
use crate::Frame;

/// The slope at which the cloth leaves the arm or the weapon, as the sine, the cosine and the
/// tangent of its angle.
const SLOPE: [f32; 3] = [0.707, 0.707, 1.0];

/// No arm is thicker than this with a wide sleeve, from its middle to its skin, in metres. The
/// elbow of a robe with wide sleeves is 72 to 95 mm thick.
pub(super) const SLEEVE: f32 = 0.095;

/// No hand and no arm without a wide sleeve is thicker than this, in metres.
pub(super) const HAND: f32 = 0.065;

/// The most that a piece of an arm can be thick. `at` is its number among all `pieces`, and the
/// last two are the hand. `sleeve` is the most for the others.
pub(super) fn thickest(at: usize, pieces: usize, sleeve: f32) -> f32 {
    if at + 2 < pieces { sleeve } else { HAND }
}

/// The valley ends this far beside the arm or the weapon, and it gets flatter over the last
/// part of the way, in metres.
const WIDE: f32 = 0.08;
const FADES: f32 = 0.03;

/// How far from the cloth the body still counts, in metres.
const DEEP: f32 = 0.07;

/// Cloth that is less than this far below the arm goes down too. All of it lies in a layer of
/// half this thickness then, and it keeps the order of its folds there. In metres.
const LAYER: f32 = 0.004;

/// The thickness of the same layer on the body, where the folds are pressed flat, in metres.
const FLAT: f32 = 0.0005;

/// The outer side of the cloth keeps this distance from the arm or the weapon, in metres.
const CLEAR: f32 = 0.0012;

/// Two sheets of cloth below an arm lie this far apart beyond half of their thickness, in
/// metres.
pub(super) const SHEET: f32 = 0.003;

/// A straight piece of an arm, or a weapon.
pub(super) struct Rod {
    ends: [Vec3A; 2],
    along: Vec3A,
    radius: f32,
    /// The arm that it belongs to, and 0 for a weapon.
    limb: usize,
    /// The number of the weapon.
    prop: usize,
    /// The most that a piece of an arm can be thick.
    most: f32,
}

/// The plane that touches the body below a sample.
#[derive(Clone, Copy)]
pub(super) struct Ground {
    pub point: u16,
    normal: Vec3A,
    height: f32,
}

/// What a sample tells the drawn points about the body below it.
#[derive(Clone, Copy)]
struct Below {
    ground: Ground,
    /// The plane of the ground: its normal, and its height over the origin.
    plane: Vec4,
}

impl Below {
    /// `ground` is the body below the sample at `middle`, when there is any closer than `far`.
    /// `outer` is the outer side of the cloth there.
    fn of(ground: Option<Ground>, middle: Vec3A, outer: Vec3A, far: f32) -> Below {
        let (point, way, left) = ground.map_or((NONE, -outer, far), |ground| {
            (ground.point, -ground.normal, ground.height)
        });
        let bed = Bed::of(way, left, -outer);
        Below {
            ground: Ground {
                point,
                normal: -bed.way,
                height: bed.left,
            },
            plane: (-bed.way).extend(bed.left + middle.dot(bed.way)),
        }
    }
}

impl Rod {
    fn new(ends: [Vec3A; 2], radius: f32, limb: usize) -> Rod {
        Rod {
            ends,
            along: (ends[1] - ends[0]).normalize_or_zero(),
            radius,
            limb,
            prop: 0,
            most: radius,
        }
    }

    /// Where a place lies as the rod sees it. `up` is the direction in which its valley opens,
    /// away from the body for cloth below the rod.
    #[inline]
    fn sees(&self, p: Vec3A, up: Vec3A) -> Seat {
        let way = p - on_line(p, self.ends);
        let (high, far) = (way.dot(up), way.length_squared());
        Seat {
            far,
            high,
            beside: (far - high * high).max(0.0).sqrt(),
        }
    }

    /// How much of a push a place may follow before its cloth comes to the rod, from 0 to 1.
    /// `above` is how thick the cloth is above the place. A place in the rod does not move.
    pub(super) fn lets(&self, p: Vec3A, push: Vec3A, above: f32) -> f32 {
        let far = |p: Vec3A| p.distance(on_line(p, self.ends)) - self.radius - CLEAR - above;
        let (from, to) = (far(p), far(p + push));
        if from <= 0.0 {
            0.0
        } else if to >= 0.0 {
            1.0
        } else {
            from / (from - to)
        }
    }

    /// The rod for `Valley::takes`, with cloth on it that has its middle `clear` above it.
    fn valley(&self, clear: f32) -> Valley {
        let whole = self.ends[1] - self.ends[0];
        let radius = self.radius + clear;
        Valley {
            from: self.ends[0].to_array().map(f32x4::splat),
            whole: whole.to_array().map(f32x4::splat),
            per: f32x4::splat(1.0 / whole.length_squared().max(1e-12)),
            low: f32x4::splat(radius / SLOPE[1]),
            round: f32x4::splat(radius * radius),
            inside: f32x4::splat((radius * SLOPE[0]) * (radius * SLOPE[0])),
            near: f32x4::splat((radius + WIDE) * (radius + WIDE)),
        }
    }

    /// How much the valley counts at a place, when `radius` is the distance from the middle of
    /// the rod to the cloth on it.
    #[inline]
    fn counts(&self, seat: &Seat, up: Vec3A, radius: f32) -> f32 {
        // Cloth that hangs freely far from the rod stays as it is. And a rod that points at the
        // body has no valley.
        let apart = seat.far.sqrt() - radius;
        smooth((radius + WIDE - seat.beside) / FADES)
            * smooth((WIDE - apart) / FADES)
            * smooth((0.9 - self.along.dot(up).abs()) / 0.3)
    }
}

/// The valley of a rod, for four places at a time.
struct Valley {
    from: [f32x4; 3],
    whole: [f32x4; 3],
    /// One over the square of the length of the rod.
    per: f32x4,
    /// How deep the slope would go below the middle of the rod.
    low: f32x4,
    /// The squares of the distance from the middle of the rod to the cloth on it, of the width
    /// of the round part, and of the width of the whole valley.
    round: f32x4,
    inside: f32x4,
    near: f32x4,
}

impl Valley {
    /// Whether each of four places lies in the valley or less than `LAYER` below it, one bit for
    /// each. `up` is as in `Rod::sees`, for each of them.
    #[inline]
    fn takes(&self, p: &[f32x4; 3], up: &[f32x4; 3]) -> u32 {
        let gap: [f32x4; 3] = std::array::from_fn(|k| p[k] - self.from[k]);
        let at = (dot(gap, self.whole) * self.per)
            .fast_max(f32x4::ZERO)
            .fast_min(f32x4::ONE);
        let way: [f32x4; 3] = std::array::from_fn(|k| gap[k] - self.whole[k] * at);
        let high = dot(way, *up);
        let beside = (dot(way, way) - high * high).fast_max(f32x4::ZERO);
        let near = beside.simd_lt(self.near);
        if near.none() {
            return 0;
        }
        // The round part of the valley, and its slope. The valley is the lower one of the two.
        let slope = beside.sqrt() * f32x4::splat(SLOPE[2]) - self.low;
        let round = (self.round - beside).fast_max(f32x4::ZERO).sqrt();
        let valley = beside.simd_lt(self.inside).select(-round, slope);
        (near & (high - valley).simd_gt(f32x4::splat(-LAYER))).to_bitmask()
    }
}

/// Four rods side by side, to find the ones that are close to a sample.
struct Rods {
    from: [f32x4; 3],
    way: [f32x4; 3],
    /// The square of the length, which is above 0.
    long: f32x4,
    radius: f32x4,
}

impl Rods {
    fn of(rods: &[Rod]) -> Rods {
        let all = |get: &dyn Fn(&Rod) -> f32, none: f32| {
            f32x4::new(std::array::from_fn(|k| rods.get(k).map_or(none, get)))
        };
        let way = |rod: &Rod| rod.ends[1] - rod.ends[0];
        Rods {
            from: std::array::from_fn(|axis| all(&|rod| rod.ends[0][axis], AWAY)),
            way: std::array::from_fn(|axis| all(&|rod| way(rod)[axis], 0.0)),
            long: all(&|rod| way(rod).length_squared().max(1e-12), 1.0),
            radius: all(&|rod| rod.radius, 0.0),
        }
    }

    /// The rods that are closer to a place than `room`. Each has one bit in the answer.
    #[inline]
    fn near(&self, p: Vec3A, room: f32) -> u32 {
        let p = p.to_array().map(f32x4::splat);
        let from: [f32x4; 3] = std::array::from_fn(|k| p[k] - self.from[k]);
        let at = (dot(from, self.way) / self.long)
            .fast_max(f32x4::ZERO)
            .fast_min(f32x4::ONE);
        let gap: [f32x4; 3] = std::array::from_fn(|k| from[k] - self.way[k] * at);
        let far = self.radius + f32x4::splat(room);
        dot(gap, gap).simd_lt(far * far).to_bitmask()
    }
}

/// A place next to a rod.
#[derive(Clone, Copy)]
struct Seat {
    /// The square of the distance from the middle of the rod.
    far: f32,
    /// How high it lies over the middle of the rod, and how far beside it.
    high: f32,
    beside: f32,
}

impl Seat {
    /// How high the place lies over the valley. `radius` is the distance from the middle of the
    /// rod to the cloth on it.
    #[inline]
    fn over(&self, radius: f32) -> f32 {
        let [sine, cosine, tangent] = SLOPE;
        let valley = if self.beside < radius * sine {
            -(radius * radius - self.beside * self.beside).sqrt()
        } else {
            self.beside * tangent - radius / cosine
        };
        self.high - valley
    }
}

impl Drape {
    /// The arms and the weapons that may press a skirt, for the pose with these bones and
    /// this skin.
    pub(super) fn rods(
        &self,
        pattern: &Pattern,
        (bones, skin): (&[Affine3A], &Field),
        world: &[Frame],
    ) -> Vec<Rod> {
        let mut rods = Vec::new();
        if !pattern.cut.skirt.contains(&true) {
            return rods;
        }
        for limb in 1..3 {
            let line = line(&pattern.axes[limb - 1], |bone, rest| {
                bones[usize::from(bone)].transform_point3a(rest)
            });
            let pieces = line.windows(2).zip(&pattern.arm_thick[limb - 1]);
            rods.extend(pieces.enumerate().map(|(at, (w, thick))| Rod {
                most: thickest(at, line.len() - 1, pattern.sleeve[limb - 1]),
                ..Rod::new([w[0], w[1]], *thick, limb)
            }));
            // The last piece ends at the tips of the fingers.
            let Some(hand) = rods.last_mut().filter(|_| line.len() > 1) else {
                continue;
            };
            let far = (pattern.hands[limb - 1].iter())
                .map(|&k| skin.place[usize::from(k)])
                .filter(|p| p.x < 0.5 * AWAY)
                .map(|p| (p - hand.ends[0]).dot(hand.along))
                .fold(f32::MIN, f32::max);
            if far > 0.0 {
                hand.ends[1] = hand.ends[0] + hand.along * far;
            }
        }
        let props = (self.props.iter().zip(&self.now.hung).enumerate())
            .filter(|(_, (hung, _))| !hung.on_belt);
        rods.extend(props.map(|(prop, (hung, own))| {
            let frame = world[usize::from(hung.above)].then(*own);
            let rod = Rod::new(ends(frame, hung.prop.ends), hung.prop.radius, 0);
            Rod { prop, ..rod }
        }));
        rods
    }

    /// The body below a sample.
    pub(super) fn ground_of(
        &self,
        pattern: &Pattern,
        skin: &Field,
        (s, middle): (usize, Vec3A),
        found: &mut [Found; LIMBS],
    ) -> Option<Ground> {
        // Only a part of the body that is nearer than the last one counts.
        let mut far = pattern.flock_size[s] + DEEP;
        let mut ground = None;
        for limb in [0, 3, 4] {
            if self.is_away(pattern, s, limb, far) {
                continue;
            }
            let own = &mut found[limb];
            if let Some((point, height, normal)) =
                self.surface(pattern, skin, (s, limb), middle, far, own)
                && !pattern.is_above(usize::from(pattern.cut.samples[s].guide), point)
            {
                far = height;
                ground = Some(Ground {
                    point: point as u16,
                    normal,
                    height,
                });
            }
        }
        ground
    }

    /// Lays the drawn cloth of a skirt over the heels and the toes like a tent. A boot has
    /// corners that are smaller than the way between two samples. If each point only went to
    /// the nearest side of the boot, the corner would stick out between them. `normals` are
    /// those of the guide points.
    pub(super) fn cover_feet(
        &self,
        pattern: &Pattern,
        skin: &Field,
        normals: &[Vec3A],
        prime: &mut [Placed],
    ) {
        /// The cloth is level at least and at most this far around a corner, and then it falls off
        /// as steeply as this, in metres and as a tangent.
        const LEVEL: [f32; 2] = [0.010, 0.030];
        const FALLS: f32 = 2.0;
        /// The boot sticks out at most this far. When it sticks out twice as far, it goes
        /// through an opening, and the cloth is not pushed at all. In metres.
        const OUT: f32 = 0.035;
        /// A corner that lies this deep in the flesh cannot be seen, in metres.
        const HIDES: f32 = 0.006;
        /// The middle of the foot must lie this far on one side of the cloth, in metres.
        const SIDE: f32 = 0.02;
        /// A boot is at most this much higher between two of its points, in metres.
        const ROUND: f32 = 0.01;
        let cut = &pattern.cut;
        if !cut.skirt.contains(&true) {
            return;
        }
        let outer = |s: usize| {
            let sample = &cut.samples[s];
            normals[usize::from(sample.main)] * cut.outward[usize::from(sample.guide)]
        };
        let mut near: Vec<[f32x4; 3]> = Vec::new();
        let mut all: Vec<[f32x4; 3]> = Vec::new();
        let mut close: Vec<usize> = Vec::new();
        let mut stands: Vec<f32x4> = Vec::new();
        let mut hidden: Vec<Option<bool>> = Vec::new();
        let mut points: Vec<(usize, Vec3A, [f32x4; 3], [f32x4; 3])> = Vec::new();
        // How high the corners stand over a place, next to it. `stands` keeps the greatest height
        // of each corner over all places.
        // A corner below the middle of a drawn triangle would stick out if the cloth was not level
        // as far as the three points of the triangle.
        let reach = |near: &[[f32x4; 3]],
                     (at, own, up): (usize, &[f32x4; 3], &[f32x4; 3]),
                     stands: &mut [f32x4]| {
            let room = f32x4::splat(pattern.prime[at].room);
            let level = f32x4::splat((MIDDLE * cut.wide[at]).clamp(LEVEL[0], LEVEL[1]));
            let mut most = f32x4::splat(f32::MIN);
            for (q, stands) in near.iter().zip(stands) {
                let gap: [f32x4; 3] = std::array::from_fn(|k| q[k] - own[k]);
                let high = dot(gap, *up);
                // Most corners are below the cloth, and then they do not stand over the place.
                if (high + room).simd_le(f32x4::ZERO).all() {
                    continue;
                }
                let beside = (dot(gap, gap) - high * high).fast_max(f32x4::ZERO);
                let falls = (beside.sqrt() - level).fast_max(f32x4::ZERO);
                let over = high - f32x4::splat(FALLS) * falls + room;
                *stands = stands.fast_max(over);
                most = most.fast_max(over);
            }
            most.to_array().into_iter().fold(f32::MIN, f32::max)
        };
        // Four corners of the foot at a time.
        let fours = |list: &mut dyn Iterator<Item = Vec3A>, near: &mut Vec<[f32x4; 3]>| {
            near.clear();
            while let Some(first) = list.next() {
                let mut four = [first; 4].map(|p| f32x4::new(p.extend(0.0).to_array()));
                for own in &mut four[1..] {
                    let Some(p) = list.next() else { break };
                    *own = f32x4::new(p.extend(0.0).to_array());
                }
                let [x, y, z, _] = f32x4::transpose(four);
                near.push([x, y, z]);
            }
        };
        for limb in 3..LIMBS {
            let mut foot: Vec<Vec3A> = (pattern.feet[limb - 3].iter())
                .map(|&k| skin.place[usize::from(k)])
                .filter(|p| p.x < 0.5 * AWAY)
                .collect();
            if foot.is_empty() {
                continue;
            }
            let middle = foot.iter().sum::<Vec3A>() / foot.len() as f32;
            let long = (foot.iter().map(|p| p.distance_squared(middle))).fold(0.0, f32::max);
            let long = long.sqrt();
            // The points of a foot are farther from each other than the tent is wide at its top. So
            // the middle between two of them holds it up too. The boot is round there.
            foot.extend(pattern.foot_edges[limb - 3].iter().filter_map(|edge| {
                let [a, b] = edge.map(|k| skin.place[usize::from(k)]);
                let [up_a, up_b] = edge.map(|k| skin.normal[usize::from(k)]);
                let way = b - a;
                let round = up_b * way.dot(up_b) - up_a * way.dot(up_a);
                (a.x < 0.5 * AWAY && b.x < 0.5 * AWAY)
                    .then(|| 0.5 * (a + b) + limit(round * 0.125, ROUND))
            }));
            hidden.clear();
            hidden.resize(foot.len(), None);
            fours(&mut foot.iter().copied(), &mut all);
            for (s, &(start, end)) in cut.flocks.iter().enumerate() {
                if start == end || !cut.skirt[usize::from(cut.samples[s].guide)] {
                    continue;
                }
                let place = prime[cut.samples[s].prime as usize].place;
                let size = pattern.flock_size[s];
                if place.distance(middle) > long + size + 2.0 * OUT {
                    continue;
                }
                let way = outer(s);
                let side = (place - middle).dot(way);
                if side.abs() < SIDE {
                    continue;
                }
                let far = size + LEVEL[1] + 2.0 * OUT;
                close.clear();
                let from = place.to_array().map(f32x4::splat);
                for (row, q) in all.iter().enumerate() {
                    let gap: [f32x4; 3] = std::array::from_fn(|k| q[k] - from[k]);
                    let mut bits = dot(gap, gap).simd_lt(f32x4::splat(far * far)).to_bitmask();
                    while bits != 0 {
                        let k = 4 * row + bits.trailing_zeros() as usize;
                        close.extend((k < foot.len()).then_some(k));
                        bits &= bits - 1;
                    }
                }
                if close.is_empty() {
                    continue;
                }
                fours(&mut close.iter().map(|&k| foot[k]), &mut near);
                stands.clear();
                stands.resize(near.len(), f32x4::splat(f32::MIN));
                let counts = side.signum() * smooth((side.abs() - SIDE) / SIDE);
                points.clear();
                let own = start as usize..end as usize;
                for ((at, prime), (samples, weights)) in
                    own.clone().zip(&prime[own.clone()]).zip(&cut.blend[own])
                {
                    let way = (samples.iter().zip(weights).filter(|(s, _)| **s != NONE))
                        .map(|(&s, &w)| outer(usize::from(s)) * w)
                        .sum::<Vec3A>()
                        .normalize_or(way)
                        * side.signum();
                    let p = prime.place;
                    let ([px, py, pz], up) = (p.to_array(), way.to_array().map(f32x4::splat));
                    let own = [px, py, pz].map(f32x4::splat);
                    if reach(&near, (at, &own, &up), &mut stands) > 0.0 {
                        points.push((at, way, own, up));
                    }
                }
                if points.is_empty() {
                    continue;
                }
                // Only the corners that stand over a point and can be seen count.
                let mut seen = (close.iter().enumerate())
                    .filter(|(at, _)| stands[at / 4].to_array()[at % 4] > 0.0)
                    .filter_map(|(_, &k)| {
                        let deep = || self.in_flesh(pattern, skin, s, foot[k]) > HIDES;
                        (!*hidden[k].get_or_insert_with(deep)).then_some(foot[k])
                    });
                fours(&mut seen, &mut near);
                for &(at, way, own, up) in &points {
                    let rest = &pattern.prime[at];
                    let over = reach(&near, (at, &own, &up), &mut stands);
                    if over > 0.0 {
                        let share = ((2.0 * OUT - over) / OUT).clamp(0.0, 1.0);
                        prime[at].place += way * (over * share * counts.abs() * rest.share);
                    }
                }
            }
        }
    }

    /// How deep a point of a boot lies inside the trunk or a leg, as the heel of a character who
    /// sits on it. The answer is 0 outside of both. `s` is a sample close to it.
    pub(super) fn in_flesh(&self, pattern: &Pattern, skin: &Field, s: usize, p: Vec3A) -> f32 {
        let own = &pattern.cut.skin;
        let deep = |limb: usize| {
            let seed = self.seeds[s][limb];
            if seed == NONE {
                return 0.0;
            }
            let k = usize::from(walk(&own.near, &skin.place, seed, p, 16));
            let (far, _, aside) = Patch::of(skin, &own.patch[k], own.reach[k]).measure(p);
            let counts = !pattern.skin_firm[k] && aside <= BESIDE * own.reach[k];
            if counts { -far } else { 0.0 }
        };
        [0, 3, 4].map(deep).into_iter().fold(0.0, f32::max)
    }

    /// How much of the cloth around a drawn point lies over a weapon.
    fn lies_over(&self, pattern: &Pattern, guide: usize, at: usize, rod: &Rod) -> f32 {
        if !self.is_under(guide, rod) {
            return 0.0;
        }
        let (samples, weights) = &pattern.cut.blend[at];
        let (mut over, mut all) = (0.0, 0.0);
        for (&s, &w) in samples.iter().zip(weights).filter(|(s, _)| **s != NONE) {
            let side = self.over[usize::from(s) * self.props.len() + rod.prop];
            over += if side > 0 { w } else { 0.0 };
            all += if side != 0 { w } else { 0.0 };
        }
        over / f32::max(all, 1e-6)
    }

    /// Whether any cloth of a skirt lies over a weapon.
    fn is_under(&self, guide: usize, rod: &Rod) -> bool {
        let slot = guide * self.props.len() + rod.prop;
        rod.limb == 0 && self.under.get(slot).is_some_and(|under| *under)
    }

    /// Lays the drawn cloth of a skirt over the weapons below it, like a tent. `normals` are those
    /// of the guide points.
    pub(super) fn tent(
        &self,
        pattern: &Pattern,
        (rods, normals): (&[Rod], &[Vec3A]),
        prime: &mut [Placed],
    ) {
        /// The cloth is level this far beside the middle of the weapon, in metres. Without this,
        /// the flat triangles between the drawn points cut a little into the round weapon.
        const LEVEL: f32 = 0.005;
        if !self.under.contains(&true) {
            return;
        }
        let cut = &pattern.cut;
        let outer = |s: u16| {
            let sample = &cut.samples[usize::from(s)];
            normals[usize::from(sample.main)] * cut.outward[usize::from(sample.guide)]
        };
        for (s, &(start, end)) in cut.leads.iter().enumerate() {
            let guide = usize::from(cut.samples[s].guide);
            if start == end || !cut.skirt[guide] {
                continue;
            }
            let clear = CLEAR + cut.below(guide, SHEET);
            let middle = prime[cut.samples[s].prime as usize].place;
            for rod in rods.iter().filter(|rod| self.is_under(guide, rod)) {
                let radius = rod.radius + clear;
                let far = pattern.flock_size[s] + radius + WIDE;
                if on_line(middle, rod.ends).distance_squared(middle) >= far * far {
                    continue;
                }
                let own = start as usize..end as usize;
                for (at, placed) in own.clone().zip(&mut prime[own]) {
                    let (samples, weights) = &cut.blend[at];
                    let up = (samples.iter().zip(weights).filter(|(s, _)| **s != NONE))
                        .map(|(&s, &w)| outer(s) * w)
                        .sum::<Vec3A>()
                        .normalize_or(outer(s as u16));
                    let mut seat = rod.sees(placed.place, -up);
                    seat.beside = (seat.beside - LEVEL).max(0.0);
                    let over = seat.over(radius) + LAYER;
                    if over > 0.0 && seat.beside < radius + WIDE {
                        let lift = over * over / (over + 0.5 * LAYER);
                        let counts =
                            rod.counts(&seat, up, radius) * self.lies_over(pattern, guide, at, rod);
                        placed.place += up * (lift * counts * pattern.prime[at].share);
                    }
                }
            }
        }
    }

    /// Puts the drawn cloth of a skirt below the arms and the weapons. `normals` are those of the
    /// guide points. `pressed` gets the points that came closer to a leg, with the skin below them.
    pub(super) fn press(
        &self,
        pattern: &Pattern,
        (skin, rods, normals): (&Field, &[Rod], &[Vec3A]),
        prime: &mut [Placed],
        found: &mut [[Found; LIMBS]],
        pressed: &mut Vec<(u32, u16)>,
    ) {
        /// The way over the valley grows at most this much faster than the way between two
        /// places. The body turns a little from sample to sample, which adds the second number,
        /// in metres.
        const STEEP: f32 = 1.5;
        const TURNS: f32 = 0.02;
        /// A point that goes down by more than this may take a long triangle into a leg.
        const FAR: f32 = 0.002;
        pressed.clear();
        if rods.is_empty() {
            return;
        }
        let cut = &pattern.cut;
        let middles: Vec<Vec3A> = (cut.samples.iter())
            .map(|sample| prime[sample.prime as usize].place)
            .collect();
        let mut grounds: Vec<Option<Below>> = vec![None; middles.len()];
        let mut seats: Vec<(&Rod, Seat)> = Vec::with_capacity(rods.len());
        let mut close: Vec<&Rod> = Vec::with_capacity(rods.len());
        let fours: Vec<Rods> = rods.chunks(4).map(Rods::of).collect();
        // The points that a rod may take down, with the plane of the body below each of them and
        // one bit for each of the close rods that do it.
        let mut low: Vec<(usize, Vec4, f32, u32)> = Vec::new();
        let mut valleys: Vec<Valley> = Vec::with_capacity(rods.len());
        let laps = self.laps(pattern);
        // The room below and above the cloth of a guide. The samples of a guide follow each other.
        let mut rooms = (usize::MAX, 0.0, 0.0);
        for (s, &(start, end)) in cut.leads.iter().enumerate() {
            let guide = usize::from(cut.samples[s].guide);
            if start == end || !cut.skirt[guide] {
                continue;
            }
            if rooms.0 != guide {
                rooms = (
                    guide,
                    cut.below(guide, SHEET),
                    CLEAR + cut.above(guide, SHEET),
                );
            }
            let (_, below_it, clear) = rooms;
            let (middle, size) = (middles[s], pattern.flock_size[s]);
            close.clear();
            for (own, four) in rods.chunks(4).zip(&fours) {
                let near = four.near(middle, size + WIDE);
                close.extend((own.iter().enumerate()).filter_map(|(k, rod)| {
                    let presses = || rod.limb == 0 || self.presses(pattern, guide, rod.limb);
                    (near & (1 << k) != 0 && presses()).then_some(rod)
                }));
            }
            if close.is_empty() {
                continue;
            }
            let mut ground_at = |s: usize| {
                let own = &mut found[s];
                *grounds[s].get_or_insert_with(|| {
                    let sample = &cut.samples[s];
                    let outer =
                        normals[usize::from(sample.main)] * cut.outward[usize::from(sample.guide)];
                    let ground = self.ground_of(pattern, skin, (s, middles[s]), own);
                    let far = pattern.flock_size[s] + DEEP;
                    Below::of(ground, middles[s], outer, far)
                })
            };
            let ground = ground_at(s).ground;
            close.retain(|rod| {
                let seat = rod.sees(middle, ground.normal);
                seat.over(rod.radius + clear) > -LAYER - STEEP * size - TURNS
            });
            if close.is_empty() {
                continue;
            }
            valleys.clear();
            valleys.extend(close.iter().map(|rod| rod.valley(clear)));
            let below = usize::from(ground.point);
            let mut patch = None;
            let mut arms = [const { None }; 2];
            low.clear();
            for first in (start as usize..end as usize).step_by(4) {
                // The body goes smoothly from sample to sample.
                let count = (end as usize - first).min(4);
                let mut planes = [(Vec4::ZERO, 0.0); 4];
                for (at, (plane, sum)) in (first..first + count).zip(&mut planes) {
                    let (samples, weights) = &cut.blend[at];
                    for (&s, &w) in samples.iter().zip(weights) {
                        if s == NONE || w <= 0.0 {
                            continue;
                        }
                        let below = ground_at(usize::from(s));
                        *plane += below.plane * w;
                        *sum += w;
                    }
                }
                let [x, y, z, _] =
                    f32x4::transpose(planes.map(|(plane, _)| f32x4::new(plane.to_array())));
                let long = dot([x, y, z], [x, y, z]).fast_max(f32x4::splat(1e-12));
                let scale = f32x4::ONE / long.sqrt();
                let up = [x * scale, y * scale, z * scale];
                let [x, y, z, _] = f32x4::transpose(std::array::from_fn(|k| {
                    let p = prime[(first + k).min(end as usize - 1)].place;
                    f32x4::new(p.extend(0.0).to_array())
                }));
                let mut by = [0u32; 4];
                for (own, valley) in valleys.iter().enumerate() {
                    let mut bits = valley.takes(&[x, y, z], &up);
                    while bits != 0 {
                        by[bits.trailing_zeros() as usize] |= 1 << own;
                        bits &= bits - 1;
                    }
                }
                low.extend((0..count).filter_map(|k| {
                    let (plane, sum) = planes[k];
                    (by[k] != 0 && sum > 0.0).then_some((first + k, plane, sum, by[k]))
                }));
            }
            for &(at, plane, sum, by) in &low {
                let (placed, rest) = (&mut prime[at], &pattern.prime[at]);
                let p = placed.place;
                let (up, mut far) = (Vec3A::from_vec4(plane), plane.dot(p.extend(1.0)) / sum);
                let up = up.normalize_or(Vec3A::Z);
                seats.clear();
                let by = close.iter().enumerate().filter(|(k, _)| by & (1 << k) != 0);
                seats.extend(by.filter_map(|(_, &rod)| {
                    let seat = rod.sees(p, up);
                    let radius = rod.radius + clear;
                    (seat.beside < radius + WIDE && seat.over(radius) > -LAYER)
                        .then_some((rod, seat))
                }));
                // The planes of the samples lie above a round thigh between them. So the skin
                // below the point counts.
                let around = |k: usize| Patch::of(skin, &cut.skin.patch[k], cut.skin.reach[k]);
                let mut leg = NONE;
                if ground.point != NONE {
                    let (mut own, mut normal, aside) =
                        patch.get_or_insert_with(|| around(below)).measure(p);
                    let mut k = below;
                    if aside > BESIDE * cut.skin.reach[k] {
                        k = usize::from(walk(&cut.skin.near, &skin.place, ground.point, p, 12));
                        (own, normal, _) = around(k).measure(p);
                    }
                    if normal.dot(up) > 0.5 && cut.encloses(guide, usize::from(cut.skin.limb[k])) {
                        far = own + pattern.belt(skin, guide, k, p);
                        if cut.skin.limb[k] > 2 {
                            leg = k as u16;
                        }
                    }
                }
                // The heights go into the layer below the valley, and none of them changes
                // places with another one.
                let into = |over: f32, layer: f32| over.max(0.0).powi(2) / (over.max(0.0) + layer);
                // The body holds the cloth up.
                let most = into(far - keeps_out(rest.room, laps[guide]) - below_it, FLAT);
                if most <= 0.0 {
                    continue;
                }
                let mut drop = 0.0f32;
                // How far the point is from the skin of each arm.
                let mut apart = [None; 2];
                for (rod, seat) in &seats {
                    let mut radius = rod.radius;
                    if rod.limb > 0 {
                        let arm = arms[rod.limb - 1].get_or_insert_with(|| {
                            let far = size + pattern.sleeve[rod.limb - 1] + WIDE;
                            let seed = self.seeds[s][rod.limb];
                            (seed != NONE)
                                .then(|| walk(&cut.skin.near, &skin.place, seed, middle, 12))
                                .filter(|&k| {
                                    let place = skin.place[usize::from(k)];
                                    place.distance_squared(middle) < far * far
                                })
                                .map(|k| (k, around(usize::from(k))))
                        });
                        let Some((k, patch)) = arm.as_mut() else {
                            continue;
                        };
                        let far = *apart[rod.limb - 1].get_or_insert_with(|| {
                            let (far, _, aside) = patch.measure(p);
                            if aside > BESIDE * cut.skin.reach[usize::from(*k)] {
                                // The points next to this one mostly lie on the same skin.
                                *k = walk(&cut.skin.near, &skin.place, *k, p, 12);
                                *patch = around(usize::from(*k));
                                return patch.measure(p).0;
                            }
                            far
                        });
                        radius = (seat.far.sqrt() - far).clamp(0.01, rod.most);
                    }
                    let over = seat.over(radius + clear);
                    let goes = into(over + LAYER, 0.5 * LAYER).min(most);
                    if goes <= drop {
                        continue;
                    }
                    let tent = self.lies_over(pattern, guide, at, rod);
                    let counts = rod.counts(seat, up, radius + clear) * (1.0 - tent);
                    drop = drop.max(goes * counts);
                }
                placed.place -= up * (drop * rest.share);
                if leg != NONE && drop * rest.share > FAR {
                    pressed.push((at as u32, leg));
                }
            }
        }
    }
}
