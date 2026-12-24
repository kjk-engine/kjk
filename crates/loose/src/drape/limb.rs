//! The lines through the middle of the arms and the legs.
//!
//! The cloth of a sleeve lies around the line through the middle of its arm. So
//! this line tells on which side of the arm each part of the sleeve belongs,
//! also when the arm swings faster than the sleeve can follow. And no line may
//! go through any cloth, so a leg stays below its skirt.

use glam::{Quat, Vec3A};
use wide::f32x4;

use super::cut::{LIMBS, NONE, Part};
use super::pattern::Pattern;
use super::skin::{Found, Seen, dot, measure, on_line};
use super::solve::{AWAY, Contact, Facing, NEAR, Ride, SLACK, free};
use super::{Drape, TICK};

/// The line through a limb has at most this many pieces. The arm of a hero body
/// has five: two for the upper arm, the forearm, the hand and the fingers.
pub(super) const PIECES: usize = 6;

/// How much worse a point of the arm is for a sleeve when it faces the other
/// way than the cloth, in square metres.
const TURNED: f32 = 0.02;

/// How much worse it is when it belongs to the other half of a bent arm, in square metres.
const ELSEWHERE: f32 = 0.02;

/// Skin of an arm lies at most this far from the line through its middle, in metres.
const THICKEST: f32 = 0.09;

/// A sleeve may turn around its arm. But when a sample lies on the side of the arm that is
/// opposite to its own, the arm went through the sleeve. This is the least cosine between
/// the two sides.
const OPPOSITE: f32 = -0.5;

/// In a bent elbow, the cloth of the forearm lies close to the upper arm, and it
/// does not belong around it. So cloth keeps its full distance only from the
/// pieces of the line that run the same way as its own piece. This is the least
/// cosine between the two.
const SAME_WAY: f32 = 0.7;

/// How deep the cloth may lie in the arm in the crease of the elbow, in metres.
pub(super) const CREASED: f32 = 0.03;

/// The distance that a sleeve keeps from the other pieces of the line, and all
/// cloth from the limbs that it does not lie around, in metres.
pub(super) const BENT: f32 = 0.012;

/// The time after the last movement of the body in which cloth is brought back, in seconds.
/// After it the cloth comes to rest in any case, also where the limb still goes through it.
const CAUGHT: f32 = 0.6;

/// A line goes through a triangle when the two are closer than this, in metres.
const CROSSED: f32 = 1e-4;

/// A line that passes a triangle in its own plane may come to either side of it, when it
/// is this far away, in metres.
const BESIDE: f32 = 0.03;

/// Cloth that a limb went through goes back to its side of it, until the two are this far
/// apart, in metres.
const PARTED: f32 = 0.25;

/// The speed at which cloth comes out of a limb when it starts a step inside, in
/// metres per second.
const OUT: f32 = 1.0;

/// A place on a triangle of a guide that must stay outside of a limb.
#[derive(Debug, Clone, Copy)]
pub(super) struct Core {
    points: [u16; 3],
    /// Where the place lies in the triangle, and the same for the free points
    /// alone.
    whole: [f32; 3],
    weights: [f32; 3],
    normal: Vec3A,
    plane: f32,
    scale: f32,
}

/// The inner side of a bent elbow. The forearm and the upper arm are pressed together
/// there, and the cloth between them has no room. It may lie in the arm, where nobody
/// can see it.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Crease {
    elbow: Vec3A,
    inner: Vec3A,
    amount: f32,
    /// How far from the elbow the two halves of the arm touch each other, in metres.
    reach: f32,
}

impl Crease {
    pub(super) fn of(line: &[Vec3A]) -> Crease {
        /// How thick an arm is next to the elbow, from its middle to its skin, in metres.
        const THICK: f32 = 0.045;
        let bend = |k: usize| (line[k] - line[k - 1]).angle_between(line[k + 1] - line[k]);
        // The hand and the fingers have no crease that matters.
        (1..line.len().saturating_sub(3))
            .map(|k| (bend(k), k))
            .max_by(|a, b| a.0.total_cmp(&b.0))
            .map_or(Crease::default(), |(angle, k)| {
                let way = |to: usize| (line[to] - line[k]).normalize_or_zero();
                Crease {
                    elbow: line[k],
                    inner: (way(k - 1) + way(k + 1)).normalize_or_zero(),
                    amount: smooth((angle - 0.6) / 0.6),
                    reach: THICK / (0.5 * angle).cos().max(0.2),
                }
            })
    }

    /// How much a place lies in the crease, from 0 to 1.
    pub(super) fn at(&self, p: Vec3A) -> f32 {
        if self.amount <= 0.0 {
            return 0.0;
        }
        let way = p - self.elbow;
        let far = way.length();
        self.amount
            * smooth((way.dot(self.inner) / far.max(1e-6) - 0.35) / 0.35)
            * smooth((self.reach + 0.02 - far) / 0.03)
    }
}

/// Goes smoothly from 0 to 1.
pub(super) fn smooth(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

impl Drape {
    /// As `touch_limb`, for the arm that goes through the sleeve of the
    /// sample. The cloth lies around the line through the middle of the arm,
    /// so the way from this line to the sample is the way out. In a stroke, the
    /// arm goes farther in one step than it is thick, so the way at the start of
    /// the step counts. The point of the skin that was next to the sample at rest tells
    /// the side of the arm where it belongs. A sample on the opposite side comes back.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn touch_own_arm(
        &mut self,
        pattern: &Pattern,
        s: usize,
        limb: usize,
        middle: u16,
        was: Vec3A,
        p: Vec3A,
        base: &Contact,
    ) {
        let skin = &pattern.cut.skin;
        let room = pattern.sample_room[s][limb];
        let line = &self.lines[limb - 1];
        let own = along(line, usize::from(pattern.sample_around[s]));
        let nearest = |all: bool| {
            (line.iter())
                .filter(|piece| all || own.dot(piece.along) > SAME_WAY)
                .map(|piece| (piece, was - on_line(was, piece.was)))
                .min_by(|(_, a), (_, b)| a.length_squared().total_cmp(&b.length_squared()))
        };
        let Some((mut piece, mut gap)) = nearest(false) else {
            return;
        };
        // A sample that slid past the elbow lies around the other half of the arm.
        if gap.dot(piece.along_before()).abs() > 1e-3
            && let Some(other) = nearest(true)
        {
            (piece, gap) = other;
        }
        let own = piece.along;
        let core = on_line(p, piece.now);
        let mut way = (piece.turn * gap).normalize_or(base.outer);
        let home = pattern.sample_home[s];
        if home != NONE && self.skin.place[usize::from(home)].x < 0.5 * AWAY {
            let side = self.skin.normal[usize::from(home)];
            let side = (side - piece.along * piece.along.dot(side)).normalize_or(way);
            if way.dot(side) < OPPOSITE {
                way = side;
            }
        }
        self.ways[s][limb] = way.into();
        // The skin straight ahead on this way.
        let cost = |k: u16| {
            let k = usize::from(k);
            let gap = self.skin.place[k] - core;
            let up = gap.dot(way);
            let turned = (0.1 - self.skin.normal[k].dot(way)).max(0.0);
            let other = along(line, usize::from(pattern.skin_piece[k])).dot(own) <= SAME_WAY;
            let other = if other { ELSEWHERE } else { 0.0 };
            gap.length_squared() - up * up - 0.002 * up + TURNED * turned + other
        };
        let (mut seed, mut least) = (middle, cost(middle));
        for start in [self.seeds[s][limb], home] {
            if start != NONE && self.skin.place[usize::from(start)].x < 0.5 * AWAY {
                let new = cost(start);
                if new < least {
                    (least, seed) = (new, start);
                }
            }
        }
        for _ in 0..12 {
            let at = seed;
            for &k in skin.near[usize::from(at)]
                .iter()
                .take_while(|&&k| k != NONE)
            {
                let new = cost(k);
                if new < least {
                    (least, seed) = (new, k);
                }
            }
            if seed == at {
                break;
            }
        }
        self.seeds[s][limb] = seed;
        let k = usize::from(seed);
        let (mut far, mut normal) = ((p - self.skin.place[k]).dot(way), way);
        if far > 0.03 {
            self.found[s][limb] = Found::away(&self.skin, seed, p, (0.7 * far).min(0.8 * NEAR));
            return;
        }
        // Close to the skin, its own form counts.
        let near = measure(&self.skin, &skin.patch[k], skin.reach[k], p);
        if near.0.abs() < 0.5 * skin.reach[k] && near.1.dot(way) > 0.4 {
            (far, normal) = near;
        }
        if far > room + SLACK {
            return;
        }
        self.found[s][limb] = Found::new(&self.skin, seed, p, (far, normal));
        self.contacts.push(
            Contact {
                normal,
                from: was + self.slid[k],
                plane: p.dot(normal) - far + room - CREASED * self.creases[limb - 1].at(p),
                limb: limb as u8,
                ..*base
            }
            .gently(self.wool.out * self.haste),
        );
    }

    /// At a bent elbow, the loose cloth around the forearm comes to the upper arm too, and
    /// the cloth around the upper arm to the forearm. This finds the skin of that other half
    /// of the arm. Cloth with no room between the two sinks into the other half.
    pub(super) fn touch_other_half(
        &mut self,
        pattern: &Pattern,
        s: usize,
        limb: usize,
        was: Vec3A,
        p: Vec3A,
        base: &Contact,
    ) {
        let room = pattern.sample_room[s][limb].max(0.0);
        let contact = |point: u16, normal: Vec3A, far: f32| {
            Contact {
                normal,
                from: was + self.slid[usize::from(point)],
                plane: p.dot(normal) - far + room,
                limb: limb as u8,
                yields: true,
                ..*base
            }
            .gently(self.wool.out * self.haste)
        };
        let found = self.found_beyond[s];
        match found.seen(&self.skin, p, room + SLACK) {
            Seen::Away => return,
            Seen::At(far, normal) => {
                if far <= room + SLACK {
                    let contact = contact(found.point, normal, far);
                    self.contacts.push(contact);
                }
                return;
            }
            Seen::Lost => {}
        }
        self.found_beyond[s] = Found::NOTHING;
        let line = &self.lines[limb - 1];
        let own = along(line, usize::from(pattern.sample_around[s]));
        let gaps = (line.iter())
            .filter(|piece| own.dot(piece.along) <= SAME_WAY)
            .map(|piece| (piece, was - on_line(was, piece.was)));
        let Some((piece, gap)) =
            gaps.min_by(|(_, a), (_, b)| a.length_squared().total_cmp(&b.length_squared()))
        else {
            return;
        };
        if gap.length_squared() > THICKEST * THICKEST {
            return;
        }
        let way = (piece.turn * gap).normalize_or(base.outer);
        let start = match self.seeds[s][limb] {
            NONE => pattern.sample_home[s],
            seed => seed,
        };
        if start == NONE {
            return;
        }
        let point = self.nearby.nearest(limb, Facing::ANY, start, p);
        let k = usize::from(point);
        if along(line, usize::from(pattern.skin_piece[k])).dot(own) > SAME_WAY {
            return;
        }
        let skin = &pattern.cut.skin;
        let (far, normal) = measure(&self.skin, &skin.patch[k], skin.reach[k], p);
        if normal.dot(way) < 0.3 {
            return;
        }
        if far <= room + SLACK {
            let contact = contact(point, normal, far);
            self.contacts.push(contact);
        }
        self.found_beyond[s] = Found::new(&self.skin, point, p, (far, normal));
    }

    /// Keeps the sleeves from sliding up over the elbows.
    pub(super) fn slide(&mut self, pattern: &Pattern) {
        for slide in &pattern.slides {
            let k = usize::from(slide.point);
            let along = along(
                &self.lines[usize::from(slide.limb) - 1],
                usize::from(slide.piece),
            );
            let up = (self.target[k] - self.place[k]).dot(along);
            self.place[k] += along * (up - slide.most).max(0.0);
        }
    }

    /// Finds the triangles of a guide that come close to the line through the
    /// middle of an arm or a leg. The samples may lie on both sides of a thin
    /// wrist with nothing between them, but the triangles have no gaps, so an
    /// arm stays in its sleeve and a leg below its skirt.
    pub(super) fn touch_cores(&mut self, pattern: &Pattern, part: &Part) {
        self.cores.clear();
        if !self.wool.on_body {
            return;
        }
        let guide = usize::from(part.guide);
        // A triangle does not meet a limb in this step when the two are farther apart than
        // they move against each other. So all ways are those besides the way of the whole
        // body, which in a flip is much longer.
        let [last, now] = self.swings;
        let clears = self.core_clear[part.triangles.clone()].iter_mut();
        self.moves.clear();
        self.moves.extend(
            (pattern.cut.triangles[part.triangles.clone()].iter())
                .zip(clears)
                .map(|(ids, clear)| {
                    let ids = ids.map(usize::from);
                    let gone = Moves::of(ids.map(|k| self.strayed[k]));
                    let goes = Moves::of(ids.map(|k| self.place[k] - self.ride.at(self.start[k])));
                    let left = f32x4::new(*clear) - last.against(&gone);
                    *clear = left.to_array();
                    Moves {
                        near: left.simd_le(now.against(&goes)).to_bitmask(),
                        ..goes
                    }
                }),
        );
        for limb in 1..LIMBS {
            // In some clips a hand lies in the hip. The line through it goes through the
            // skirt there, and this is right.
            if pattern.cut.stays_out(guide, limb) {
                continue;
            }
            let astray = self.find_cores(pattern, part, limb);
            self.astray[guide][limb - 1] = astray;
            // The cloth does not come to rest around a limb that goes through it.
            if astray && self.caught < CAUGHT {
                self.stirred = self.stirred.max(0.7);
            }
        }
    }

    /// Does this for one limb, and keeps the side of the cloth that each piece of the line
    /// lies on. The answer tells whether the line lies on the wrong side somewhere.
    fn find_cores(&mut self, pattern: &Pattern, part: &Part, limb: usize) -> bool {
        let cut = &pattern.cut;
        let guide = usize::from(part.guide);
        let line = &self.lines[limb - 1];
        let sleeve = cut.arm[guide] == limb;
        let encloses = cut.encloses(guide, limb);
        let bare = usize::from(pattern.bare[guide][limb - 1]);
        let slow = OUT * self.haste * TICK;
        let back = self.wool.out * self.haste * TICK;
        let rows = Rows::of(line);
        // While the limb goes through the cloth somewhere, no other place tells its side.
        let sure = !self.astray[guide][limb - 1];
        let mut astray = false;
        for (t, moves) in part.triangles.clone().zip(&self.moves) {
            let sides = &mut self.sides[t][limb - 1];
            if moves.near & (1 << (limb - 1)) == 0 {
                if sure && !sleeve {
                    *sides = [Side::Unknown; PIECES];
                }
                continue;
            }
            let ids = cut.triangles[t];
            let free = ids.map(|k| free(cut.held[usize::from(k)]));
            if free == [0.0; 3] {
                self.core_clear[t][limb - 1] = f32::MAX;
                continue;
            }
            let was = ids.map(|k| self.start[usize::from(k)]);
            let middle = (was[0] + was[1] + was[2]) / 3.0;
            let size = was
                .map(|p| p.distance_squared(middle))
                .into_iter()
                .fold(0.0, f32::max)
                .sqrt();
            let own = along(line, usize::from(pattern.around[t][limb - 1]));
            // The side of the cloth that faces away from the body, at a place on the
            // triangle.
            let outer = |p: [Vec3A; 3], weights: [f32; 3]| {
                let face = (p[1] - p[0]).cross(p[2] - p[0]).normalize_or_zero();
                let round = ids.map(|k| self.normal[usize::from(k)]);
                (face + mix(round, weights)).normalize_or(face) * cut.outward[guide]
            };
            let mut push = |weights: [f32; 3], normal: Vec3A, plane: f32| {
                let sum: f32 = (0..3).map(|k| weights[k] * weights[k] * free[k]).sum();
                if sum >= 0.02 {
                    self.cores.push(Core {
                        points: ids,
                        whole: weights,
                        weights: std::array::from_fn(|k| weights[k] * free[k]),
                        normal,
                        plane,
                        scale: (1.0 / sum).min(4.0),
                    });
                }
            };
            let mut least = f32::MAX;
            let far = rows.distances(middle);
            for (at, piece) in line.iter().take(PIECES).enumerate() {
                let side = &mut sides[at];
                let room = pattern.cores[t][limb - 1][at];
                // The cloth always lies around the pieces that run the same way as its own.
                let around = encloses && at < bare && own.dot(piece.along) > SAME_WAY;
                if sleeve && !around {
                    // The other half of a bent arm presses into the cloth in the crease.
                    least = least.min(far[at] - size - room - SLACK);
                    continue;
                }
                let passed = matches!(side, Side::Passed(_));
                let gap = far[at] - size - room - SLACK;
                if gap > moves.apart + moves.long + piece.most && !passed {
                    least = least.min(gap);
                    side.leave(sure && !around);
                    continue;
                }
                // How far the two move against each other.
                let went = moves.apart
                    + (piece.strays.map(|way| way.distance(moves.way)).into_iter())
                        .fold(0.0, f32::max);
                if gap > went && !passed {
                    least = least.min(gap);
                    side.leave(sure && !around);
                    continue;
                }
                // The triangle lies at least as far away as its closest corner along the way
                // from the line to its middle.
                let near = on_line(middle, piece.was);
                let up = (middle - near).normalize_or_zero();
                let low = was[0].dot(up).min(was[1].dot(up)).min(was[2].dot(up));
                let top = piece.was[0].dot(up).max(piece.was[1].dot(up));
                let gap = low - top - room - SLACK;
                if gap > went && !passed {
                    least = least.min(gap);
                    side.leave(sure && !around);
                    continue;
                }
                // The two closest places at the start of the step stay a pair
                // in the step, and the way between them turns with the limb.
                let (from, weights) = across(piece.was, was);
                let gap = mix(was, weights) - from;
                let far = gap.length();
                let normal = outer(was, weights);
                // Beside an open edge of the cloth and beyond the end of the limb, the line
                // may come to the other side. A shin that swings back below a short skirt
                // comes to its outside.
                let ends = [at == 0 || at == bare, at + 1 == line.len()];
                let open = at_rim(cut.rims[t], weights)
                    || (0..2).any(|k| ends[k] && from.distance_squared(piece.was[k]) < 1e-8);
                if sleeve {
                    // The samples bring a sleeve back that its arm went through.
                    if far <= CROSSED || gap.dot(normal) < -0.5 * far {
                        least = 0.0;
                        *side = Side::Unknown;
                        continue;
                    }
                    *side = Side::Known(1.0);
                } else {
                    side.look(gap.dot(normal), far, (open, sure, around));
                }
                if let Side::Passed(own) = *side {
                    // The cloth goes back past the line to its own side.
                    least = 0.0;
                    astray = true;
                    let normal = normal * own;
                    let deep = if far <= CROSSED {
                        let beyond = piece.was.map(|end| (end - from).dot(normal));
                        beyond[0].max(beyond[1])
                    } else {
                        BENT - gap.dot(normal)
                    };
                    let up = (piece.turn * gap).dot(normal) + deep.min(back);
                    push(weights, normal, piece.moved(from).dot(normal) + up);
                    continue;
                }
                least = least.min(far - room - SLACK);
                if far - room - SLACK > went || far <= CROSSED {
                    continue;
                }
                let place = ids.map(|k| self.place[usize::from(k)]);
                // The line may go through another place of the triangle in this step.
                if let Side::Known(own) = *side
                    && far < went
                {
                    let (from, weights) = across(piece.now, place);
                    let gap = mix(place, weights) - from;
                    let normal = outer(place, weights) * own;
                    let up = gap.dot(normal);
                    let crossed = gap.length() <= CROSSED;
                    if !at_rim(cut.rims[t], weights) && (crossed || up < -0.5 * gap.length()) {
                        let beyond = piece.now.map(|end| (end - from).dot(normal));
                        let beyond = beyond[0].max(beyond[1]).clamp(0.0, went);
                        let deep = if crossed { beyond } else { 0.0 };
                        let plane = from.dot(normal) + deep + room.min(far + slow);
                        push(weights, normal, plane);
                    }
                }
                let way = piece.turn * (gap / far);
                let height = piece.moved(from).dot(way) + room.min(far + slow);
                if mix(place, weights).dot(way) <= height + SLACK {
                    push(weights, way, height);
                }
            }
            self.core_clear[t][limb - 1] = least;
        }
        astray
    }
}

/// The place on a triangle with these shares of its corners.
#[inline]
fn mix(p: [Vec3A; 3], weights: [f32; 3]) -> Vec3A {
    p[0] * weights[0] + p[1] * weights[1] + p[2] * weights[2]
}

/// Whether a place on a triangle lies at an open edge of the cloth. `rims` is the entry of
/// `Cut::rims`.
#[inline]
fn at_rim(rims: u8, weights: [f32; 3]) -> bool {
    (0..3).any(|k| {
        (weights[k] < 0.02 && rims & (1 << k) != 0) || (weights[k] > 0.98 && rims & (8 << k) != 0)
    })
}

/// The side of a triangle on which it lies as seen from a piece of the line through a
/// limb. It is 1 when the triangle lies farther out than the line, as a skirt around a
/// leg, and -1 when it lies closer to the body.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Side {
    /// The two were apart, so the line may come to either side.
    Unknown,
    Known(f32),
    /// The line went through the cloth. The triangle belongs on this side of it.
    Passed(f32),
}

/// The sides of one triangle for each limb and each piece of its line.
pub(super) type Sides = [[Side; PIECES]; LIMBS - 1];

/// Cloth that was just put on lies around the body.
pub(super) const BELOW: Sides = [[Side::Known(1.0); PIECES]; LIMBS - 1];

impl Side {
    /// Forgets the side after a clear separation.
    #[inline]
    fn leave(&mut self, apart: bool) {
        if apart {
            *self = Side::Unknown;
        }
    }

    /// Looks where the triangle lies now. It is `far` away from the line, and `up` of that
    /// is along its normal. `open` tells whether the closest place lies at an open edge of
    /// the cloth or at an end of the limb, `sure` whether the limb went through the cloth
    /// nowhere else, and `around` whether the cloth always lies around this piece.
    fn look(&mut self, up: f32, far: f32, (open, sure, around): (bool, bool, bool)) {
        let crossed = far <= CROSSED;
        let own = match *self {
            Side::Known(own) | Side::Passed(own) => own,
            Side::Unknown => 0.0,
        };
        // Beside a triangle, the line lies on no side of it.
        let now = match up {
            _ if crossed => 0.0,
            up if up.abs() > 0.5 * far => up.signum(),
            _ => 0.0,
        };
        *self = if around {
            // Cloth that hangs beside a raised leg may face the other way than the leg
            // lies. So only a line that was on the right side can have gone through.
            match *self {
                _ if crossed => Side::Passed(1.0),
                _ if now > 0.0 => Side::Known(1.0),
                Side::Unknown => Side::Unknown,
                Side::Known(_) if now == 0.0 && far > BESIDE => Side::Unknown,
                Side::Passed(_) if now == 0.0 || far > PARTED => Side::Unknown,
                _ if now == 0.0 || open => *self,
                _ => Side::Passed(1.0),
            }
        } else if crossed {
            Side::Passed(if own == 0.0 { 1.0 } else { own })
        } else if now == 0.0 {
            match open || far > BESIDE {
                true if sure => Side::Unknown,
                _ => *self,
            }
        } else if own == 0.0 {
            if sure {
                Side::Known(now)
            } else {
                Side::Unknown
            }
        } else if now == own || open && sure || far > PARTED {
            Side::Known(now)
        } else if open {
            *self
        } else {
            Side::Passed(own)
        };
    }
}

/// How a triangle of a guide moves in a step besides the way of the whole body.
#[derive(Debug, Clone, Copy)]
pub(super) struct Moves {
    /// The way of its middle with its length, and how much its points differ from that
    /// at most.
    way: Vec3A,
    long: f32,
    apart: f32,
    /// The limbs that it may meet, one bit for each.
    near: u32,
}

impl Moves {
    #[inline]
    fn of(ways: [Vec3A; 3]) -> Moves {
        let way = (ways[0] + ways[1] + ways[2]) / 3.0;
        let far = ways.map(|own| own.distance_squared(way));
        let apart = far[0].max(far[1]).max(far[2]).sqrt();
        Moves {
            way,
            long: way.length(),
            apart,
            near: 0,
        }
    }
}

/// How the arms and the legs move in a step: the mean way of the joints of each, and how
/// much a joint differs from that at most.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Swing {
    way: [f32x4; 3],
    apart: f32x4,
}

impl Swing {
    pub(super) fn of(lines: &[Vec<Piece>; LIMBS - 1]) -> Swing {
        let all = lines.each_ref().map(|line| {
            let ways = || line.iter().flat_map(|piece| piece.strays);
            let way = ways().sum::<Vec3A>() / (2 * line.len()).max(1) as f32;
            (way, ways().map(|own| own.distance(way)).fold(0.0, f32::max))
        });
        Swing {
            way: std::array::from_fn(|axis| f32x4::new(all.map(|(way, _)| way[axis]))),
            apart: f32x4::new(all.map(|(_, apart)| apart)),
        }
    }

    /// How far each limb and a triangle move against each other at most.
    #[inline]
    fn against(&self, moves: &Moves) -> f32x4 {
        let way = [moves.way.x, moves.way.y, moves.way.z].map(f32x4::splat);
        let gap: [f32x4; 3] = std::array::from_fn(|axis| self.way[axis] - way[axis]);
        dot(gap, gap).sqrt() + self.apart + f32x4::splat(moves.apart)
    }
}

/// One piece of the line through the middle of a limb in one step.
#[derive(Debug, Clone, Copy)]
pub(super) struct Piece {
    /// Its two ends at the start and at the end of the step.
    was: [Vec3A; 2],
    now: [Vec3A; 2],
    /// How it turned.
    turn: Quat,
    /// The ways of its two ends besides the way of the whole body, and the longer one.
    strays: [Vec3A; 2],
    most: f32,
    /// Its direction at the end of the step.
    along: Vec3A,
}

impl Piece {
    /// Its direction at the start of the step.
    fn along_before(&self) -> Vec3A {
        (self.was[1] - self.was[0]).normalize_or_zero()
    }

    /// Where a place on the piece is at the end of the step.
    fn moved(&self, p: Vec3A) -> Vec3A {
        let [a, b] = self.was;
        let share = (p - a).dot(b - a) / (b - a).length_squared().max(1e-12);
        self.now[0].lerp(self.now[1], share)
    }
}

/// The pieces of a line at the start of a step side by side, to find how far a point
/// lies from each of them.
struct Rows([([f32x4; 3], [f32x4; 3], f32x4); PIECES.div_ceil(4)]);

impl Rows {
    fn of(line: &[Piece]) -> Rows {
        Rows(std::array::from_fn(|row| {
            let all = |get: &dyn Fn(&Piece) -> f32| {
                f32x4::new(std::array::from_fn(|k| {
                    line.get(4 * row + k).map_or(0.0, get)
                }))
            };
            let way = |piece: &Piece| piece.was[1] - piece.was[0];
            (
                std::array::from_fn(|axis| all(&|piece| piece.was[0][axis])),
                std::array::from_fn(|axis| all(&|piece| way(piece)[axis])),
                all(&|piece| 1.0 / way(piece).length_squared().max(1e-12)),
            )
        }))
    }

    fn distances(&self, p: Vec3A) -> [f32; PIECES] {
        let p = [p.x, p.y, p.z].map(f32x4::splat);
        let far = self.0.map(|(start, way, per)| {
            let from: [f32x4; 3] = std::array::from_fn(|axis| p[axis] - start[axis]);
            let at = (dot(from, way) * per)
                .fast_max(f32x4::ZERO)
                .fast_min(f32x4::ONE);
            let gap: [f32x4; 3] = std::array::from_fn(|axis| from[axis] - way[axis] * at);
            dot(gap, gap).sqrt().to_array()
        });
        std::array::from_fn(|k| far[k / 4][k % 4])
    }
}

/// The pieces between the joints `now` of the line through a limb. The joints
/// were at the places in `was` at the start of the step.
pub(super) fn pieces(was: &[Vec3A], now: &[Vec3A], ride: &Ride) -> Vec<Piece> {
    let was = if was.len() == now.len() { was } else { now };
    (was.windows(2).zip(now.windows(2)))
        .map(|(was, now)| {
            let way = |p: &[Vec3A]| (p[1] - p[0]).normalize_or(Vec3A::Z).into();
            let strays = [0, 1].map(|k| now[k] - ride.at(was[k]));
            Piece {
                was: [was[0], was[1]],
                now: [now[0], now[1]],
                turn: Quat::from_rotation_arc(way(was), way(now)),
                strays,
                most: strays[0].length().max(strays[1].length()),
                along: (now[1] - now[0]).normalize_or_zero(),
            }
        })
        .collect()
}

/// The direction of a piece of the line through a limb.
fn along(line: &[Piece], piece: usize) -> Vec3A {
    line.get(piece).map_or(Vec3A::ZERO, |piece| piece.along)
}

/// Pushes the triangles of a guide off the lines through the limbs. The answer is the
/// greatest depth of a triangle.
pub(super) fn push_cores(cores: &[Core], place: &mut [Vec3A], pushed: &mut [Vec3A]) -> f32 {
    let mut deepest = 0.0f32;
    for core in cores {
        let ids = core.points.map(usize::from);
        let p: Vec3A = (0..3).map(|k| place[ids[k]] * core.whole[k]).sum();
        let depth = core.plane - p.dot(core.normal);
        if depth > 0.0 {
            deepest = deepest.max(depth);
            for k in 0..3 {
                let push = core.normal * (depth * core.scale * core.weights[k]);
                place[ids[k]] += push;
                pushed[ids[k]] += push;
            }
        }
    }
    deepest
}

/// The closest places of a line and a triangle: the one on the line, and the
/// weights of the three points for the one on the triangle.
pub(super) fn across([a, b]: [Vec3A; 2], p: [Vec3A; 3]) -> (Vec3A, [f32; 3]) {
    let (u, v) = (p[1] - p[0], p[2] - p[0]);
    let normal = u.cross(v);
    let whole = normal.length_squared().max(1e-12);
    // The place of a point of the plane in the triangle, if it lies inside.
    let inside = |q: Vec3A| {
        let way = q - p[0];
        let y = way.cross(v).dot(normal) / whole;
        let z = u.cross(way).dot(normal) / whole;
        (y >= 0.0 && z >= 0.0 && y + z <= 1.0).then_some([1.0 - y - z, y, z])
    };
    let (up, down) = ((a - p[0]).dot(normal), (b - p[0]).dot(normal));
    if up * down < 0.0 {
        let q = a + (b - a) * (up / (up - down));
        if let Some(weights) = inside(q) {
            return (q, weights);
        }
    }
    let mut best = (f32::MAX, a, [1.0, 0.0, 0.0]);
    for (end, height) in [(a, up), (b, down)] {
        if let Some(weights) = inside(end) {
            let far = height * height / whole;
            if far < best.0 {
                best = (far, end, weights);
            }
        }
    }
    // The closest places of two lines (Ericson, "Real-Time Collision Detection",
    // 2005), for all three sides of the triangle at once.
    let way = b - a;
    let long = way.length_squared().max(1e-12);
    let next = [p[1], p[2], p[0]];
    let three = |v: [Vec3A; 3]| {
        [0, 1, 2].map(|axis| f32x4::new([v[0][axis], v[1][axis], v[2][axis], v[2][axis]]))
    };
    let same = |v: Vec3A| [v.x, v.y, v.z].map(f32x4::splat);
    let (corner, side) = (three(p), three(std::array::from_fn(|k| next[k] - p[k])));
    let (start, line) = (same(a), same(way));
    let between: [f32x4; 3] = std::array::from_fn(|axis| start[axis] - corner[axis]);
    let (none, one) = (f32x4::ZERO, f32x4::ONE);
    let clamp = |x: f32x4| x.fast_max(none).fast_min(one);
    let (e, f) = (
        dot(side, side).fast_max(f32x4::splat(1e-12)),
        dot(side, between),
    );
    let (g, h) = (dot(line, between), dot(line, side));
    let flat = (e * long - h * h).fast_max(f32x4::splat(1e-12));
    let s = clamp((h * f - g * e) / flat);
    let t = clamp((h * s + f) / e);
    // The best place on the line for the place on the side.
    let s = clamp((h * t - g) / long);
    let gap: [f32x4; 3] =
        std::array::from_fn(|axis| between[axis] + line[axis] * s - side[axis] * t);
    let (far, s, t) = (dot(gap, gap).to_array(), s.to_array(), t.to_array());
    for k in 0..3 {
        if far[k] < best.0 {
            let mut weights = [0.0; 3];
            weights[k] = 1.0 - t[k];
            weights[(k + 1) % 3] = t[k];
            best = (far[k], a + way * s[k], weights);
        }
    }
    (best.1, best.2)
}
