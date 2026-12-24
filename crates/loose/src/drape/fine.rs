//! The drawn points of the fine meshes.
//!
//! Each point follows up to four guide points. A guide point carries it by
//! its place and by its turn, so the cloth between the guide points is round
//! and shows no edge of the guide. The normal comes from the same sum, as the
//! sum of the turns.
//!
//! The lining and the other side of a seam lie less than 3 mm from another
//! point. They take the place and the turn of that point.

use glam::{Affine3A, Mat3A, Quat, Vec3, Vec3A, Vec4};
use wide::f32x4;

use super::cut::{LIMBS, NONE};
use super::limb::smooth;
use super::pattern::{Carried, Pattern, Rest, SOFT, axes, walk};
use super::relax::{LAST, LONGEST, strain};
use super::skin::{Field, Found, Patch, Seen, at_least, dot, measure, out, unit};
use super::solve::{AWAY, BELOW, below, free, held_on, limit, seams, turns, walk_side};
use super::{Drape, TICK, orthogonal};
use crate::Frame;

/// A drawn point is pushed all the way out of the body up to the first depth, in metres. A
/// point at the second depth is not pushed at all, because it may be on the far side of a
/// limb. The push gets smaller between the two, so neighbours stay together.
const DEEP: [f32; 2] = [0.02, 0.045];

/// The same depths where the way out of the limb is also the way to the outer side of the
/// cloth.
const SURE: [f32; 2] = [0.045, 0.07];

/// A push shorter than this moves only the one point that needs it, in metres.
const LEAST: f32 = 0.0003;

/// Where the solver let a sample this deep into a limb, or on its other side, no
/// point around the sample is pushed, in metres.
const INSIDE: f32 = 0.01;

/// The largest speed of the cloth against the body that the part of a step before a frame
/// goes on with, in metres per second. A sudden push is faster and ends at once.
const FASTEST: f32 = 5.0;

/// The most passes that bring the edges back to their lengths between two steps.
const PASSES: u32 = 12;

/// How far the skin may lie above its own tangent plane a few centimetres
/// away, in metres.
const BENT: f32 = 0.012;

/// The skin that was found says nothing about a point that lies farther beside it than
/// this, as a share of the width of the area that counts.
const BESIDE: f32 = 0.8;

/// A prime point as it is drawn.
#[derive(Debug, Clone, Copy, Default)]
struct Placed {
    place: Vec3A,
    normal: Vec3A,
}

/// The cloth as it is drawn in the present frame.
///
/// A frame lies between two steps, so it has a pose of its own. Nothing here goes back
/// into the simulation. Otherwise the cloth would move differently at each frame rate.
#[derive(Debug, Clone, Default)]
pub(super) struct Shown {
    // The body in the present frame, when it is not the one of the last step.
    world: Vec<Frame>,
    bones: Vec<Affine3A>,
    target: Vec<Vec3A>,
    borne: Vec<Quat>,
    pub guide: Vec<Vec3A>,
    normal: Vec<Vec3A>,
    turn: Vec<Quat>,
    spin: Vec<(Mat3A, Vec3A)>,
    /// What each guide point does with a point at rest.
    carry: Vec<Affine3A>,
    /// The lengths of the edges, in the order of `Cut::fours`.
    lengths: Vec<f32x4>,
    seams: Vec<Vec3A>,
    skin: Field,
    prime: Vec<Placed>,
    /// The skin that the search for each sample and limb found, where the solver did not
    /// look for it.
    found: Vec<[Found; LIMBS]>,
    /// The points that lie too deep, and the push that each sample needs.
    hits: Vec<Hit>,
    lift: Vec<Vec3A>,
    /// How far each prime point is pushed.
    raised: Vec<Vec3A>,
    /// The samples with points that are pushed.
    busy: Vec<u16>,
    pub drawn: Vec<Vec<(Vec3, Vec3)>>,
}

/// A sample that lies on a sample of other cloth.
#[derive(Debug, Clone, Copy)]
pub(super) struct Layer {
    pub upper: u16,
    pub lower: u16,
    pub normal: Vec3A,
    /// What the way from the lower sample to the upper one along the normal lacks to the
    /// distance between the two layers.
    pub height: f32,
    /// The distance that the two keep.
    pub room: f32,
    /// Which push of the guide points moves the upper sample by 1.
    pub scale: f32,
}

/// A drawn point below the surface of a limb: its place in `Cut::prime`, its sample,
/// how far it must still go, and the way out.
#[derive(Debug, Clone, Copy)]
struct Hit {
    prime: u32,
    sample: u16,
    left: f32,
    way: Vec3A,
}

impl Shown {
    pub(super) fn new(pattern: &Pattern) -> Shown {
        let count = pattern.points();
        Shown {
            world: Vec::new(),
            bones: Vec::new(),
            target: pattern.guide.clone(),
            borne: vec![Quat::IDENTITY; count],
            guide: pattern.guide.clone(),
            normal: pattern.guide_normal.clone(),
            turn: vec![Quat::IDENTITY; count],
            spin: vec![(Mat3A::IDENTITY, Vec3A::ZERO); count],
            carry: Vec::new(),
            lengths: Vec::new(),
            seams: vec![Vec3A::ZERO; pattern.cut.seams.len()],
            skin: pattern.skin.clone(),
            prime: vec![Placed::default(); pattern.prime.len()],
            found: vec![[Found::NOTHING; LIMBS]; pattern.cut.samples.len()],
            hits: Vec::new(),
            lift: vec![Vec3A::ZERO; pattern.cut.samples.len()],
            raised: vec![Vec3A::ZERO; pattern.prime.len()],
            busy: Vec::new(),
            drawn: (pattern.cut.drawn.iter())
                .map(|list| vec![(Vec3::ZERO, Vec3::Z); list.len()])
                .collect(),
        }
    }

    /// Forgets the skin that was found, because the cloth or the body has a new shape or
    /// a new place.
    pub(super) fn forget(&mut self) {
        self.found.fill([Found::NOTHING; LIMBS]);
    }

    /// Pushes the drawn points out of the body. Each sample takes the largest push
    /// that a point around it needs, and all points around it go along, so that the
    /// cloth keeps its lengths. What is left after a few rounds is pushed alone.
    fn raise(&mut self, pattern: &Pattern) {
        const ROUNDS: u32 = 2;
        let cut = &pattern.cut;
        if self.hits.is_empty() {
            return;
        }
        // Only the points around these samples can move.
        self.busy.clear();
        let still = |lift: &[Vec3A], s: u16| s == NONE || lift[usize::from(s)] == Vec3A::ZERO;
        for (s, near) in cut.sample_near.iter().enumerate() {
            if !still(&self.lift, s as u16) || !near.iter().all(|&s| still(&self.lift, s)) {
                let (start, end) = cut.flocks[s];
                self.raised[start as usize..end as usize].fill(Vec3A::ZERO);
                self.busy.push(s as u16);
            }
        }
        for round in 0..ROUNDS {
            if round > 0 {
                for &s in &self.busy {
                    self.lift[usize::from(s)] = Vec3A::ZERO;
                }
                for hit in &self.hits {
                    let left = hit.left - self.raised[hit.prime as usize].dot(hit.way);
                    let lift = &mut self.lift[usize::from(hit.sample)];
                    if left > 0.0 && left * left > lift.length_squared() {
                        *lift = hit.way * left;
                    }
                }
            }
            for &s in &self.busy {
                let near = &cut.sample_near[usize::from(s)];
                if still(&self.lift, s) && near.iter().all(|&s| still(&self.lift, s)) {
                    continue;
                }
                let (start, end) = cut.flocks[usize::from(s)];
                let all = start as usize..end as usize;
                let rests = &pattern.prime[all.clone()];
                for ((raised, blend), rest) in self.raised[all.clone()]
                    .iter_mut()
                    .zip(&cut.blend[all])
                    .zip(rests)
                {
                    let ([a, b, c, d], w) = (blend.0.map(|s| self.lift[usize::from(s)]), &blend.1);
                    *raised += ((a * w[0] + b * w[1]) + (c * w[2] + d * w[3])) * rest.share;
                }
            }
        }
        for &s in &self.busy {
            let (start, end) = cut.flocks[usize::from(s)];
            let all = start as usize..end as usize;
            for (placed, raised) in self.prime[all.clone()].iter_mut().zip(&self.raised[all]) {
                let far = raised.length();
                if far > 0.0 {
                    placed.lean(*raised / far, far);
                    placed.place += *raised;
                }
            }
        }
        for hit in &self.hits {
            let k = hit.prime as usize;
            let left = hit.left - self.raised[k].dot(hit.way);
            if left > 0.0 {
                self.prime[k].lean(hit.way, left);
                self.prime[k].place += hit.way * left;
            }
        }
    }
}

/// How the guide points turn a point of the cloth, each by its weight.
#[inline]
fn turned(own: &Carried, carry: &[Affine3A]) -> Mat3A {
    Mat3A::from_cols(
        own.sum(|k| carry[k].matrix3.x_axis),
        own.sum(|k| carry[k].matrix3.y_axis),
        own.sum(|k| carry[k].matrix3.z_axis),
    )
}

/// The plane that touches the skin below the middle of a flock, for four points at a
/// time.
struct Plane {
    middle: [f32x4; 3],
    normal: [f32x4; 3],
    height: f32x4,
}

impl Plane {
    #[inline]
    fn of(middle: Vec3A, normal: Vec3A, height: f32) -> Plane {
        let same = |v: Vec3A| [v.x, v.y, v.z].map(f32x4::splat);
        Plane {
            middle: same(middle),
            normal: same(normal),
            height: f32x4::splat(height),
        }
    }

    /// The numbers of the points that do not lie clearly above the skin, among up to four.
    #[inline]
    fn low(&self, flock: &[Placed], rests: &[Rest]) -> impl Iterator<Item = usize> + use<> {
        let get = |k: usize| {
            f32x4::new(
                flock
                    .get(k)
                    .map_or(Vec4::splat(AWAY), |p| p.place.extend(0.0))
                    .to_array(),
            )
        };
        let [x, y, z, _] = f32x4::transpose([get(0), get(1), get(2), get(3)]);
        let way = [x - self.middle[0], y - self.middle[1], z - self.middle[2]];
        let up = dot(way, self.normal);
        let room = f32x4::new(std::array::from_fn(|k| {
            rests.get(k).map_or(-AWAY * AWAY, |rest| rest.room)
        }));
        let bent = ((dot(way, way) - up * up) * f32x4::splat(8.0)).fast_min(f32x4::splat(BENT));
        let clear = (self.height + up)
            .simd_gt(room + bent + f32x4::splat(2.0 * SOFT))
            .to_bitmask();
        (0..4).filter(move |k| clear & (1 << k) == 0)
    }
}

impl Placed {
    /// Cloth that is pushed out lies on the body there, so it turns to the body's
    /// normal. Cloth that spans a gap faces another way than the body next to it, and it keeps
    /// its own normal. The same is true for the sides of a fold.
    fn lean(&mut self, way: Vec3A, push: f32) {
        /// The cosine of the angle between the two normals, from which cloth starts to lie on
        /// the body, and from which it lies on it fully.
        const LIES: [f32; 2] = [0.4, 0.8];
        let along = self.normal.dot(way);
        let side = way * along.signum();
        let lies = smooth((along.abs() - LIES[0]) / (LIES[1] - LIES[0]));
        let lean = (push / 0.012).min(0.7) * lies;
        self.normal = self.normal.lerp(side, lean).normalize_or(self.normal);
    }
}

impl Drape {
    /// Works out the drawn points, `ahead` seconds after the last step.
    pub(super) fn show(&mut self, pattern: &Pattern, ahead: f32, floor: f32) {
        let mut shown = std::mem::take(&mut self.shown);
        let cut = &pattern.cut;
        let ahead = ahead.min(TICK);
        shown.guide.clone_from(&self.place);
        shown.turn.clone_from(&self.turn);
        let moves = ahead > 1e-5;
        if moves {
            let model = self.now.model.unwrap_or(Frame::IDENTITY);
            let local = |k: usize| self.now.locals[k];
            pattern.bend(model, local, (&mut shown.world, &mut shown.bones));
            pattern.aim(&shown.bones, &mut shown.target, &mut shown.borne);
            // An edge that the step left too long stays as it is while the cloth comes to
            // rest. The drawn cloth would otherwise change with the time that is left from
            // frame to frame, and it would seem to shake.
            let most = LONGEST;
            let stays = f32x4::splat(1.0 - smooth(2.0 * self.stirred));
            let count = shown.guide.len();
            shown.guide.extend([Vec3A::ZERO, Vec3A::X]);
            let (guide, lengths) = (&shown.guide, &mut shown.lengths);
            lengths.clear();
            lengths.extend((cut.fours.iter().zip(&pattern.fours)).map(|(four, rest)| {
                let way = four.way(guide);
                let over = (dot(way, way).sqrt() / most - *rest).fast_max(f32x4::ZERO);
                *rest + over * stays
            }));
            for (k, p) in shown.guide[..count].iter_mut().enumerate() {
                *p = if cut.held[k] >= 1.0 {
                    shown.target[k]
                } else {
                    // The cloth goes with the body, and it goes on in the way that it moved
                    // against the body in the last step.
                    // What brought it out of the body has no speed.
                    let gone = self.gone[k] - self.eased[k];
                    let against = gone - (self.target[k] - self.before[k]);
                    let along = shown.target[k] - self.target[k];
                    *p + along + limit(against, FASTEST * TICK) * (ahead / TICK)
                };
            }
            for pass in 0..PASSES {
                let down = Some(&cut.fours_down[..]).filter(|_| pass % 2 == 0);
                let apart = self.lift_layers(pattern, &mut shown.guide);
                let long = strain(&mut shown.guide, &cut.fours, down, &shown.lengths, most);
                if apart && long == 0.0 {
                    break;
                }
            }
            for pass in 0..LAST {
                let down = Some(&cut.fours_down[..]).filter(|_| pass % 2 == 0);
                if strain(&mut shown.guide, &cut.fours, down, &shown.lengths, most) == 0.0 {
                    break;
                }
            }
            shown.guide.truncate(count);
            for (g, (middle, all)) in cut.skin.groups.iter().enumerate() {
                if self.awake[g] == 0 {
                    all.iter()
                        .for_each(|&k| shown.skin.place[usize::from(k)] = Vec3A::splat(AWAY));
                    continue;
                }
                let load = (pattern.skin_load).matrix(usize::from(*middle), &shown.bones);
                shown.skin.back[g] = orthogonal(load.matrix3).transpose();
                for &k in all {
                    let k = usize::from(k);
                    let (p, n) = (pattern.skin.place[k], pattern.skin.normal[k]);
                    let (p, n) = pattern.skin_load.carry(k, &shown.bones, p, n);
                    (shown.skin.place[k], shown.skin.normal[k]) = (p, unit(n));
                }
            }
        }
        let (bones, target, borne) = if moves {
            (&shown.bones, &shown.target, &shown.borne)
        } else {
            (&self.bones, &self.target, &self.borne)
        };
        if self.weight < 1.0 {
            for (p, carried) in shown.guide.iter_mut().zip(target) {
                *p = carried.lerp(*p, self.weight);
            }
        }
        turns(
            pattern,
            &shown.guide,
            borne,
            (&mut shown.normal, &mut shown.turn, &mut shown.spin),
            smooth(2.0 * self.stirred),
        );
        let places = (shown.spin.as_slice(), shown.guide.as_slice());
        seams(pattern, bones, places, &mut shown.seams);
        shown.carry.clear();
        (shown.carry).extend(
            (shown.spin.iter().zip(&shown.guide)).map(|((turn, back), p)| Affine3A {
                matrix3: *turn,
                translation: *back + *p,
            }),
        );
        let carry = &shown.carry;
        let skin = if moves { &shown.skin } else { &self.skin };
        for (prime, placed) in shown.prime.iter_mut().enumerate() {
            *placed = place_prime(pattern, bones, (carry, &shown.seams), prime);
        }
        let ground = self.ground(floor) + 0.002;
        shown.hits.clear();
        shown.lift.fill(Vec3A::ZERO);
        for (s, &(start, end)) in cut.flocks.iter().enumerate() {
            let middle = shown.prime[cut.samples[s].prime as usize].place;
            let flock = &shown.prime[start as usize..end as usize];
            if flock.is_empty() {
                continue;
            }
            let rests = &pattern.prime[start as usize..end as usize];
            // The points of the flock count only this close to the skin.
            let size = pattern.flock_size[s] + pattern.sample_room[s][0] + BENT;
            for limb in 0..LIMBS {
                if self.seeds[s][limb] == NONE {
                    continue;
                }
                let gives = self.ceded[s][limb];
                let last = &mut shown.found[s][limb];
                let Some((k, height, normal)) =
                    self.surface(pattern, skin, (s, limb), middle, size, last)
                else {
                    continue;
                };
                let mut patch = None;
                let arm = cut.arm[usize::from(cut.samples[s].guide)];
                let own = if arm == limb {
                    1.0 - self.creases[limb - 1].at(middle)
                } else {
                    1.0
                };
                let mut lift = Vec3A::ZERO;
                // A limb that came through from the inside.
                let guide = usize::from(cut.samples[s].guide);
                let outer = shown.normal[usize::from(cut.samples[s].main)] * cut.outward[guide];
                let [full, none] = if cut.encloses(guide, limb) && normal.dot(outer) > 0.3 {
                    SURE
                } else {
                    DEEP
                };
                // The plane below the middle tells enough for the points that lie clearly
                // above it.
                let plane = Plane::of(middle, normal, height);
                let low = (flock.chunks(4).zip(rests.chunks(4)).enumerate()).flat_map(
                    |(row, (flock, rests))| plane.low(flock, rests).map(move |k| 4 * row + k),
                );
                for at in low {
                    let (placed, rest) = (&flock[at], &rests[at]);
                    let around = || Patch::of(skin, &cut.skin.patch[k], cut.skin.reach[k]);
                    let (far, way, aside) = patch.get_or_insert_with(around).measure(placed.place);
                    if aside > BESIDE * cut.skin.reach[k] {
                        continue;
                    }
                    let keeps = if arm < LIMBS && arm != limb {
                        rest.loose
                    } else {
                        own
                    };
                    let deep = rest.room + SOFT - far - gives;
                    if deep <= 0.0 || deep > none {
                        continue;
                    }
                    let push = if deep < 2.0 * SOFT {
                        deep * deep / (4.0 * SOFT)
                    } else {
                        deep - SOFT
                    };
                    let share = ((none - deep) / (none - full)).min(1.0);
                    let push = push * share * rest.share * keeps;
                    let at = start + at as u32;
                    shown.hits.push(Hit {
                        prime: at,
                        sample: s as u16,
                        left: push,
                        way,
                    });
                    if push > lift.length() {
                        lift = way * push;
                    }
                }
                // A smaller push does not pull the cloth around it.
                if lift.length_squared() > LEAST * LEAST {
                    shown.lift[s] += lift;
                }
            }
        }
        shown.raise(pattern);
        for (s, &(start, end)) in cut.flocks.iter().enumerate() {
            if shown.prime[cut.samples[s].prime as usize].place.z
                - pattern.flock_size[s]
                - 2.0 * SURE[1]
                < ground
            {
                for placed in &mut shown.prime[start as usize..end as usize] {
                    placed.place.z = placed.place.z.max(ground);
                }
            }
        }
        for ((list, beside), drawn) in cut.drawn.iter().zip(&pattern.beside).zip(&mut shown.drawn) {
            for ((point, beside), drawn) in list.iter().zip(beside).zip(drawn) {
                let placed = &shown.prime[point.prime as usize];
                let n = placed.normal;
                *drawn = if beside.plain {
                    (
                        out(placed.place + n * beside.offset[2]),
                        out(n * beside.normal[2]),
                    )
                } else {
                    let own = &pattern.carried[point.prime as usize];
                    let along = turned(own, &shown.carry) * axes(own.normal)[0];
                    let x = (along - n * n.dot(along)).normalize_or(n.any_orthonormal_vector());
                    let y = n.cross(x);
                    let turn = |v: [f32; 3]| x * v[0] + y * v[1] + n * v[2];
                    (
                        out(placed.place + turn(beside.offset)),
                        out(turn(beside.normal).normalize_or(n)),
                    )
                };
            }
        }
        self.shown = shown;
    }

    /// Keeps cloth that lay on other cloth at the end of the last step above it, when each of
    /// the two goes on in its own way. The answer is whether nothing had to move.
    fn lift_layers(&self, pattern: &Pattern, guide: &mut [Vec3A]) -> bool {
        let mut apart = true;
        for layer in &self.layers {
            let (upper, lower) = (usize::from(layer.upper), usize::from(layer.lower));
            let was = self.cloth.place[upper] - self.cloth.place[lower];
            let least = (was.dot(layer.normal) + layer.height).min(layer.room);
            // The step left the two crossed.
            if least < 0.0 {
                continue;
            }
            let own = &pattern.sample_rest[upper];
            let place = |s: usize| self.offsets[s] + pattern.sample_rest[s].sum(|k| guide[k]);
            let way = place(upper) - place(lower);
            let lacks = least - way.dot(layer.normal) - layer.height;
            if lacks <= LEAST {
                continue;
            }
            apart = false;
            let push = layer.normal * (lacks * layer.scale);
            for (&k, &w) in own.links.iter().zip(&own.carry) {
                let k = usize::from(k);
                guide[k] += push * (w * free(pattern.cut.held[k]));
            }
        }
        apart
    }

    /// The point of a limb's skin next to a sample, with the height of the sample above
    /// the skin and the normal there. None when all of the points around the sample lie
    /// clearly above it.
    #[inline]
    fn surface(
        &self,
        pattern: &Pattern,
        skin: &Field,
        (s, limb): (usize, usize),
        middle: Vec3A,
        size: f32,
        last: &mut Found,
    ) -> Option<(usize, f32, Vec3A)> {
        for found in [&self.found[s][limb], last] {
            match found.seen(skin, middle, size) {
                Seen::Away => return None,
                Seen::At(far, normal) => {
                    let found = (usize::from(found.point), far, normal);
                    return (far < size).then_some(found);
                }
                Seen::Lost => {}
            }
        }
        *last = Found::NOTHING;
        let seed = self.seeds[s][limb];
        if seed == NONE {
            return None;
        }
        let own = &pattern.cut.skin;
        // The solver chose a side of the limb, and the drawn points keep to it.
        let side = Vec3A::from(self.ways[s][limb]);
        let k = usize::from(if side == Vec3A::ZERO {
            walk(&own.near, &skin.place, seed, middle, 4)
        } else {
            walk_side(&own.near, skin, seed, middle, side)
        });
        let far = middle.distance(skin.place[k]);
        // The search went over to another limb, which has its own search.
        let other = usize::from(own.limb[k]);
        if other != limb && self.seeds[s][other] != NONE {
            *last = Found::new(skin, k as u16, middle, (AWAY, Vec3A::ZERO));
            return None;
        }
        if far > size + own.reach[k] {
            *last = Found::away(skin, k as u16, middle, at_least(far, own.reach[k]).max(0.0));
            return None;
        }
        // Next to the border of a limb, the cloth can lie beside its skin and not above it. At
        // the seat, the skin of the thigh ends below the trunk and faces down there.
        let way = middle - skin.place[k];
        if !below(way, skin.normal[k], size + 0.02, BELOW * own.reach[k]) {
            *last = Found::away(skin, k as u16, middle, at_least(far, own.reach[k]).max(0.0));
            return None;
        }
        let (far, normal) = measure(skin, &own.patch[k], own.reach[k], middle);
        if far < -INSIDE && normal.dot(side) < 0.3 {
            *last = Found::new(skin, k as u16, middle, (AWAY, normal));
            return None;
        }
        *last = Found::new(skin, k as u16, middle, (far, normal));
        (far < size).then_some((k, far, normal))
    }
}

/// Where the guides carry a prime point. Its normal turns as the guide points around it
/// do, each by its weight. So the light goes evenly over the edges between them.
#[inline]
fn place_prime(
    pattern: &Pattern,
    bones: &[Affine3A],
    (carry, seams): (&[Affine3A], &[Vec3A]),
    prime: usize,
) -> Placed {
    let own = &pattern.carried[prime];
    let turn = turned(own, carry);
    let mut place = turn * own.hung + own.sum(|k| carry[k].translation);
    let mut normal = turn * own.normal;
    if own.bone != u32::MAX {
        let load = pattern.prime_load.matrix(own.bone as usize, bones);
        place = if own.share > 0.0 {
            place + held_on(pattern, prime, own, seams)
        } else {
            load.transform_point3a(pattern.prime[prime].place)
        };
        normal = (load.matrix3 * own.normal).lerp(normal, own.share);
    }
    Placed {
        place,
        normal: unit(normal),
    }
}
