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

use super::cut::{Hangs, LIMBS, NONE};
use super::gown::keeps_out;
use super::limb::smooth;
use super::pattern::{Carried, Pattern, RAISED, RESTS, Rest, SOFT, walk};
use super::press::{Rod, SHEET};
use super::relax::{LAST, LONGEST, UNDER, strain};
use super::skin::{
    Field, Found, Patch, Seen, Wide, at_least, bend, dot, measure, out, spread, unit, widen,
};
use super::solve::{
    AWAY, BELOW, DIFFERS, HIDDEN, NEAR, below, cross, free, held_on, limit, seams, turns, walk_side,
};
use super::{Drape, TICK, orthogonal};
use crate::Frame;

/// A drawn point is pushed all the way out of the body up to the first depth, in metres. A
/// point at the second depth is not pushed at all, because it may be on the far side of a
/// limb. The push gets smaller between the two, so neighbours stay together.
const DEEP: [f32; 2] = [0.02, 0.045];

/// The same depths where the way out of the limb is also the way to the outer side of the
/// cloth.
const SURE: [f32; 2] = [0.045, 0.07];

/// The same depths for a boot. Each point looks for the skin of the boot next to it, so the way
/// out is right as far as the middle of the boot.
const FIRM: [f32; 2] = [0.035, 0.055];

/// A push shorter than this moves only the one point that needs it, in metres.
const LEAST: f32 = 0.0003;

/// A point that is this far above a surface after the first push is not looked at again, in
/// metres.
const CLEARS: f32 = 0.002;

/// After a push longer than this together with the cloth around it, a point measures again which
/// way leads out of the limb, in metres.
const CARRIED: f32 = 0.01;

/// Two surfaces face each other when the cosine between their normals is below the negative
/// of this.
const FACING: f32 = 0.2;

/// Cloth in the crease between two parts of the body comes out of the crease when the way is
/// shorter than the first number. It stays there when the way is longer than the second one.
/// In metres.
const CREASE: [f32; 2] = [0.05, 0.08];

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
pub(super) const BESIDE: f32 = 0.8;

/// The inner side follows the smooth normal of a point when the cosine between it and the
/// way out of the triangles there is not below this.
const STRAIGHT: f32 = 0.95;

/// A prime point as it is drawn.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Placed {
    pub place: Vec3A,
    pub normal: Vec3A,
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
    wide: Vec<Wide>,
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
    /// The middle of each group of the skin.
    middles: Vec<Vec3A>,
    prime: Vec<Placed>,
    /// Where the guides carry the leading points, and then how far the body moved each of
    /// them, and whether it moved any of a sample.
    moved: Vec<Placed>,
    moves: Vec<bool>,
    /// The skin that the search for each sample and limb found, where the solver did not
    /// look for it.
    found: Vec<[Found; LIMBS]>,
    /// The points that lie too deep, and the push that each sample needs.
    hits: Vec<Hit>,
    lift: Vec<Vec3A>,
    /// The surfaces around each sample that lies between two of them.
    pinches: Vec<Sides>,
    /// The points that lie close to such a surface after the first push, and the place of
    /// their surfaces in `pinches`.
    tight: Vec<(u32, u16)>,
    /// The surfaces around each other sample of a skirt.
    open: Vec<(u16, Near)>,
    /// How far each prime point is pushed.
    raised: Vec<Vec3A>,
    /// For each prime point that went a long way, the skin that pushed it.
    pushed_by: Vec<u16>,
    /// The points that an arm or a weapon pressed closer to a leg, with the skin below them.
    pressed: Vec<(u32, u16)>,
    /// The samples with long triangles that have a boot close by, and the skin next to them.
    close: Vec<(u16, [u16; LIMBS + 1])>,
    /// The way from the drawn middle of each sample to its place in the solver.
    gaps: Vec<Vec3A>,
    /// For each coat over a skirt, the triangle of the coat over each point of the skirt.
    tucked: Vec<Vec<u16>>,
    /// The samples with points that are pushed.
    busy: Vec<u16>,
    /// The way out of the drawn triangles around each prime point.
    across: Vec<Vec3A>,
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
    /// Whether the point lies between two surfaces that face each other. `left` is then
    /// below 0 when there is still room to the surface.
    pinched: bool,
    /// Whether the point goes all the way out of this surface, however deep it then lies in
    /// the other one.
    first: bool,
    /// The place of its surfaces in `Shown::pinches`.
    pinch: u16,
    /// The skin next to the sample, for a point that measures again.
    point: u16,
    /// The height above the skin that the point needs, the depths of its push, and the share of
    /// the push that it takes.
    height: f32,
    depths: [f32; 2],
    share: f32,
}

/// One of the surfaces around a sample that is caught between them.
#[derive(Debug, Clone)]
struct Side {
    patch: Patch,
    reach: f32,
    /// The depth of the full push, and the depth without any push.
    depths: [f32; 2],
    first: bool,
    /// The point of the skin next to the sample.
    point: usize,
}

type Sides = [Option<Side>; LIMBS + 1];

/// The surfaces next to a sample, and the depth of the full push and without any push in each.
type Near = [Option<(Surface, [f32; 2])>; LIMBS + 1];

/// The skin of one limb next to a sample.
#[derive(Debug, Clone)]
struct Surface {
    limb: usize,
    /// The point of the skin next to the sample.
    point: usize,
    height: f32,
    normal: Vec3A,
}

/// How far a point goes that lies `deep` in the skin. The push begins softly. `depths` are
/// the depth of the full push and the depth without any push. A point above the skin has a
/// push below 0.
#[inline]
fn push_of(deep: f32, [full, none]: [f32; 2]) -> f32 {
    let push = if deep <= 0.0 {
        deep
    } else if deep < 2.0 * SOFT {
        deep * deep / (4.0 * SOFT)
    } else {
        deep - SOFT
    };
    push * ((none - deep) / (none - full)).min(1.0)
}

/// The height of a point above a foot, the way out, and how far it lies beside the skin. A
/// boot has corners, so each point looks for the skin next to it, and so does a point that went a
/// long way. `start` is the skin next to its sample.
fn on_foot(pattern: &Pattern, skin: &Field, start: usize, p: Vec3A) -> (f32, Vec3A, f32) {
    let own = &pattern.cut.skin;
    let k = usize::from(walk(&own.near, &skin.place, start as u16, p, 12));
    let (far, normal) = measure(skin, &own.patch[k], own.reach[k], p);
    let beside = (p.distance_squared(skin.place[k]) - far * far).max(0.0);
    (far, normal, beside.sqrt())
}

/// Looks at the long triangles close to a leg, when a corner went a long way or when the triangle
/// is stretched. The pushes spread the corners around a boot, and the boot would show through the
/// flat triangle between them. A triangle goes out as a whole, and its neighbours are looked at
/// again after that.
fn clear_long(
    pattern: &Pattern,
    close: &[(u16, [u16; LIMBS + 1])],
    (hits, raised): (&[Hit], &[Vec3A]),
    by: &mut Vec<u16>,
    prime: &mut [Placed],
    skin: &Field,
) {
    const ROUNDS: u32 = 3;
    /// How far each place in a triangle has to be above the skin, in metres.
    const NEED: f32 = 0.004;
    /// A triangle with an edge longer than this can lie across a heel, in metres.
    const LONG: f32 = 0.05;
    /// A triangle that is this many times as long as at rest is looked at too.
    const STRETCHED: f32 = 1.25;
    /// How deep such a triangle may lie, in metres. A deeper one may be on the far side of the
    /// leg.
    const SHALLOW: f32 = 0.02;
    /// The steps between the places in a triangle along each edge.
    const STEPS: u32 = 5;
    /// How far the surface of the body can be from the skin point next to it, in metres.
    const BETWEEN: f32 = 0.01;
    if close.is_empty() {
        return;
    }
    let cut = &pattern.cut;
    by.resize(prime.len(), NONE);
    let far = |hit: &&Hit| {
        pattern.skin_firm[usize::from(hit.point)]
            && raised[hit.prime as usize].length_squared() > CARRIED * CARRIED
    };
    let mut moved: Vec<(u32, Vec3A, u16)> = (hits.iter().filter(far))
        .map(|hit| (hit.prime, Vec3A::ZERO, hit.point))
        .collect();
    for round in 0..ROUNDS {
        for &(k, _, point) in &moved {
            by[k as usize] = point;
        }
        let mut pushes: Vec<(u32, Vec3A, u16)> = Vec::new();
        for (s, legs) in close {
            let (start, end) = cut.longs[usize::from(*s)];
            for &(face, rest) in &cut.long[start as usize..end as usize] {
                let own = face.map(|k| k as usize);
                let pushed = || own.iter().map(|&k| by[k]).find(|&point| point != NONE);
                if round > 0 && pushed().is_none() {
                    continue;
                }
                let [a, b, c] = own.map(|k| prime[k].place);
                let longest = (a.distance_squared(b))
                    .max(b.distance_squared(c))
                    .max(c.distance_squared(a));
                if longest < LONG * LONG {
                    continue;
                }
                let pushed = pushed();
                if pushed.is_none() && longest < (STRETCHED * rest).powi(2) {
                    continue;
                }
                let middle = (a + b + c) / 3.0;
                let wide = [a, b, c].map(|p| p.distance_squared(middle));
                let wide = wide.into_iter().fold(0.0, f32::max);
                let mut most = (0.0, Vec3A::ZERO, NONE);
                let mut done = NONE;
                let starts = std::iter::once((pushed.unwrap_or(NONE), DEEP[1]))
                    .chain(legs.iter().map(|&point| (point, SHALLOW)));
                for (start, limit) in starts.filter(|(start, _)| *start != NONE) {
                    let mut at = walk(&cut.skin.near, &skin.place, start, middle, 12);
                    // Only a place that is at least this far from the middle can be too low. Most
                    // triangles have none.
                    let clear = skin.place[usize::from(at)].distance(middle) - BETWEEN - NEED;
                    let clear = clear.max(0.0).powi(2);
                    if at == done || clear > wide || !pattern.skin_firm[usize::from(at)] {
                        continue;
                    }
                    done = at;
                    for i in 0..=STEPS {
                        for j in 0..=STEPS - i {
                            let k = STEPS - i - j;
                            let p = (a * i as f32 + b * j as f32 + c * k as f32) / STEPS as f32;
                            if p.distance_squared(middle) < clear {
                                continue;
                            }
                            at = walk(&cut.skin.near, &skin.place, at, p, 12);
                            let near = usize::from(at);
                            let above = (p - skin.place[near]).dot(skin.normal[near]);
                            if above > NEED + BETWEEN {
                                continue;
                            }
                            let (patch, reach) = (&cut.skin.patch[near], cut.skin.reach[near]);
                            let (height, way) = measure(skin, patch, reach, p);
                            let lacks = NEED - height;
                            if lacks > most.0 && lacks < limit {
                                most = (lacks, way, at);
                            }
                        }
                    }
                }
                if most.0 > 0.0 {
                    pushes.extend(face.map(|k| (k, most.1 * most.0, most.2)));
                }
            }
        }
        for (k, ..) in moved.drain(..) {
            by[k as usize] = NONE;
        }
        if pushes.is_empty() {
            break;
        }
        pushes.sort_by_key(|push| push.0);
        for same in pushes.chunk_by(|a, b| a.0 == b.0) {
            let most = (same.iter().copied())
                .max_by(|a, b| a.1.length_squared().total_cmp(&b.1.length_squared()));
            let Some((k, push, _)) = most else { continue };
            prime[k as usize].place += push;
            moved.extend(most);
        }
    }
}

/// Looks at the long edges that go from a place that an arm presses down to one beside it. The
/// pressed end lies on the leg, and a straight edge from there cuts into a round thigh or a knee.
/// Its other end goes out until the middle of the edge is clear, or until it comes to an arm or a
/// weapon. An end that lies inside an arm already stays there, because it would cover a part of
/// the arm.
fn clear_pressed(
    pattern: &Pattern,
    (pressed, rods): (&[(u32, u16)], &[Rod]),
    by: &mut Vec<u16>,
    prime: &mut [Placed],
    skin: &Field,
) {
    /// How far the middle of an edge has to be above the skin, in metres.
    const NEED: f32 = 0.002;
    /// A deeper place is not looked at, in metres. It may be on the far side of the leg.
    const SHALLOW: f32 = 0.02;
    /// An end goes at most this far, in metres.
    const MOST: f32 = 0.03;
    if pressed.is_empty() {
        return;
    }
    let cut = &pattern.cut;
    by.resize(prime.len(), NONE);
    for &(k, below) in pressed {
        by[k as usize] = below;
    }
    let mut pushes: Vec<(u32, Vec3A)> = Vec::new();
    for &(k, below) in pressed {
        let (from, to) = cut.spans[k as usize];
        let start = prime[k as usize].place;
        let (ground, up) = (
            skin.place[usize::from(below)],
            skin.normal[usize::from(below)],
        );
        for &end in &cut.span[from as usize..to as usize] {
            let middle = 0.5 * (start + prime[end as usize].place);
            // A leg is round, so what lies above the skin of the pressed end is clear.
            if by[end as usize] != NONE || (middle - ground).dot(up) > NEED {
                continue;
            }
            let near = usize::from(walk(&cut.skin.near, &skin.place, below, middle, 12));
            if cut.skin.limb[near] <= 2 || pattern.skin_firm[near] {
                continue;
            }
            let (patch, reach) = (&cut.skin.patch[near], cut.skin.reach[near]);
            let (height, way, aside) = Patch::of(skin, patch, reach).measure(middle);
            let lacks = NEED - height;
            if lacks > 0.0 && lacks < SHALLOW && aside <= BESIDE * reach {
                // The middle goes half as far as the end.
                pushes.push((end, way * (2.0 * lacks).min(MOST)));
            }
        }
    }
    for &(k, _) in pressed {
        by[k as usize] = NONE;
    }
    pushes.sort_by_key(|push| push.0);
    for same in pushes.chunk_by(|a, b| a.0 == b.0) {
        let most =
            (same.iter()).max_by(|a, b| a.1.length_squared().total_cmp(&b.1.length_squared()));
        if let Some(&(k, push)) = most {
            let push = push * pattern.prime[k as usize].share;
            let place = &mut prime[k as usize].place;
            let sample = &cut.samples[cut.prime[k as usize].sample as usize];
            let above = cut.above(usize::from(sample.guide), SHEET);
            let lets = rods.iter().map(|rod| rod.lets(*place, push, above));
            *place += push * lets.fold(1.0, f32::min);
        }
    }
}

/// Moves the points between two surfaces on after the first push. A surface is not flat, and a
/// heel is so small that a point soon comes past its end. So each point looks at the surfaces
/// again from its new place.
fn squeeze(
    pattern: &Pattern,
    (pinches, tight): (&[Sides], &[(u32, u16)]),
    prime: &mut [Placed],
    skin: &Field,
) {
    const ROUNDS: u32 = 3;
    let mut wants: Vec<(Vec3A, f32, bool)> = Vec::new();
    for &(at, pinch) in tight {
        let sides = &pinches[usize::from(pinch)];
        let sample = usize::from(pattern.cut.prime[at as usize].sample);
        let guide = usize::from(pattern.cut.samples[sample].guide);
        let (placed, rest) = (&mut prime[at as usize], &pattern.prime[at as usize]);
        for _ in 0..ROUNDS {
            wants.clear();
            for side in sides.iter().flatten() {
                let (far, way, aside) = if pattern.skin_firm[side.point] {
                    on_foot(pattern, skin, side.point, placed.place)
                } else {
                    side.patch.measure(placed.place)
                };
                let deep = rest.room - far - pattern.belt(skin, guide, side.point, placed.place);
                if aside <= BESIDE * side.reach && deep <= side.depths[1] {
                    wants.push((way, deep * rest.share, side.first));
                }
            }
            if wants.iter().all(|want| want.1 <= LEAST) {
                break;
            }
            let push = between(
                Vec3A::ZERO,
                wants.iter().copied(),
                pattern.rules[guide].crease,
            );
            let far = push.length();
            if far <= LEAST {
                break;
            }
            placed.lean(push / far, far);
            placed.place += push;
        }
    }
}

/// A push out of one part of the body takes the points around it along. Some of them then lie in
/// another part to which they had enough room before, as in the thigh in front of the chest of a
/// character who rolls. Those points go back out of it.
fn give_back(
    pattern: &Pattern,
    open: &[(u16, Near)],
    (busy, raised): (&[u16], &[Vec3A]),
    prime: &mut [Placed],
    skin: &Field,
) {
    let cut = &pattern.cut;
    for (s, surfaces) in open.iter().filter(|(s, _)| busy.binary_search(s).is_ok()) {
        let sample = usize::from(*s);
        let guide = usize::from(cut.samples[sample].guide);
        let (start, end) = cut.leads[sample];
        for &(Surface { point, normal, .. }, _) in surfaces.iter().flatten() {
            let mut patch = None;
            for k in start as usize..end as usize {
                let toward = -raised[k].dot(normal);
                if toward <= LEAST {
                    continue;
                }
                let around = || Patch::of(skin, &cut.skin.patch[point], cut.skin.reach[point]);
                let (placed, rest) = (&mut prime[k], &pattern.prime[k]);
                let (far, way, aside) = if pattern.skin_firm[point] {
                    on_foot(pattern, skin, point, placed.place)
                } else {
                    patch.get_or_insert_with(around).measure(placed.place)
                };
                let deep = rest.room - far - pattern.belt(skin, guide, point, placed.place);
                let back = deep.min(toward) * rest.share;
                if aside <= BESIDE * cut.skin.reach[point] && deep <= DEEP[1] && back > LEAST {
                    placed.lean(way, back);
                    placed.place += way * back;
                }
            }
        }
    }
}

/// Brings the points out of the body that go with the leading ones. Where the cloth lies around
/// a shin, the leading points around such a point are outside, and it is still in the skin.
fn keep_out(pattern: &Pattern, open: &[(u16, Near)], prime: &mut [Placed], skin: &Field) {
    let cut = &pattern.cut;
    for (s, surfaces) in open {
        let sample = usize::from(*s);
        let guide = usize::from(cut.samples[sample].guide);
        if cut.is_covered(cut.samples[sample].guide) {
            continue;
        }
        let all = cut.leads[sample].1 as usize..cut.flocks[sample].1 as usize;
        let (flock, rests) = (&mut prime[all.clone()], &pattern.prime[all]);
        for (surface, depths) in surfaces.iter().flatten() {
            let k = surface.point;
            let plane = Plane::of(skin.place[k], skin.normal[k], 0.0);
            let mut patch = None;
            for (flock, rests) in flock.chunks_mut(4).zip(rests.chunks(4)) {
                let low = plane.low(flock, rests);
                for at in low {
                    let (placed, rest) = (&mut flock[at], &rests[at]);
                    let around = || Patch::of(skin, &cut.skin.patch[k], cut.skin.reach[k]);
                    let (far, way, aside) = if pattern.skin_firm[k] {
                        on_foot(pattern, skin, k, placed.place)
                    } else {
                        patch.get_or_insert_with(around).measure(placed.place)
                    };
                    let deep = rest.room - far - pattern.belt(skin, guide, k, placed.place);
                    let push = deep.min(depths[0]) * rest.share;
                    if aside <= BESIDE * cut.skin.reach[k] && deep <= depths[1] && push > LEAST {
                        placed.lean(way, push);
                        placed.place += way * push;
                    }
                }
            }
        }
    }
}

/// The way out of the crease in which two surfaces meet, as the heel and the seat of a character
/// who kneels, and how much of it counts. A point that only goes to the middle between the two
/// lies in both of them, and they would show in front of the cloth before they meet.
fn out_of_crease(
    from: Vec3A,
    sides: impl Iterator<Item = (Vec3A, f32, bool)> + Clone,
) -> Option<(Vec3A, f32)> {
    let sides = || (sides.clone()).map(|(way, left, _)| (way, left - from.dot(way)));
    let (a, deep) = sides()
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .filter(|side| side.1 > 0.0)?;
    let (b, other) = sides()
        .filter(|side| side.0.dot(a) < -FACING)
        .max_by(|a, b| a.1.total_cmp(&b.1))?;
    // The shortest way that brings the point out of both. Surfaces that lie flat on each other
    // have none.
    let cosine = a.dot(b);
    let per = 1.0 - cosine * cosine;
    let (x, y) = (deep - cosine * other, other - cosine * deep);
    if per < 0.05 || x < 0.0 || y < 0.0 {
        return None;
    }
    let way = (a * x + b * y) / per;
    let [full, none] = CREASE;
    let counts = smooth((none - way.length()) / (none - full));
    (counts > 0.0).then_some((way, counts))
}

/// Moves a point out of all surfaces around it, from the push `from` on. Each surface has
/// its way out, the push that it wants, and whether it is a foot. Between two surfaces that
/// face each other and leave no room, the point ends in the middle. But a boot is hard, and
/// the point always ends outside of it. With `crease`, the point comes out of both surfaces
/// where they meet close by.
fn between(
    from: Vec3A,
    sides: impl Iterator<Item = (Vec3A, f32, bool)> + Clone,
    crease: bool,
) -> Vec3A {
    const ROUNDS: u32 = 6;
    let mut push = from;
    for _ in 0..ROUNDS {
        let left = |(way, left, _): (Vec3A, f32, bool)| (way, left - push.dot(way));
        let sides = || sides.clone().map(left);
        let Some((way, most)) = sides().max_by(|a, b| a.1.total_cmp(&b.1)) else {
            break;
        };
        let other = (sides().filter(|side| side.0.dot(way) < -FACING))
            .map(|side| side.1)
            .fold(f32::MIN, f32::max);
        let step = most.min(0.5 * (most - other));
        if step <= 0.1 * LEAST {
            break;
        }
        push += way * step;
    }
    for (way, left, _) in sides.clone().filter(|side| side.2) {
        let more = (left - push.dot(way)).max(0.0);
        // How deep the point would then lie in the flesh on the other side.
        let deep = (sides.clone().filter(|side| !side.2))
            .map(|(other, left, _)| {
                (left - (push + way * more).dot(other)) * (-way.dot(other)).max(0.0)
            })
            .fold(0.0, f32::max);
        push += way * (more - (deep - HIDDEN).max(0.0)).max(0.0);
    }
    if crease && let Some((way, counts)) = out_of_crease(from, sides) {
        push = push.lerp(from + way, counts);
    }
    push
}

impl Shown {
    pub(super) fn new(pattern: &Pattern) -> Shown {
        let count = pattern.points();
        Shown {
            world: Vec::new(),
            bones: Vec::new(),
            wide: Vec::new(),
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
            middles: Vec::new(),
            prime: vec![Placed::default(); pattern.prime.len()],
            moved: vec![Placed::default(); pattern.prime.len()],
            moves: Vec::new(),
            found: vec![[Found::NOTHING; LIMBS]; pattern.cut.samples.len()],
            hits: Vec::new(),
            lift: vec![Vec3A::ZERO; pattern.cut.samples.len()],
            pinches: Vec::new(),
            tight: Vec::new(),
            open: Vec::new(),
            raised: vec![Vec3A::ZERO; pattern.prime.len()],
            pushed_by: Vec::new(),
            pressed: Vec::new(),
            close: Vec::new(),
            gaps: Vec::new(),
            tucked: Vec::new(),
            busy: Vec::new(),
            across: Vec::new(),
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
    fn raise(&mut self, pattern: &Pattern, skin: &Field) {
        const ROUNDS: u32 = 2;
        let cut = &pattern.cut;
        if self.hits.is_empty() {
            return;
        }
        // A point whose sample stays where it is would keep the push of an earlier frame.
        for hit in &self.hits {
            self.raised[hit.prime as usize] = Vec3A::ZERO;
        }
        // Only the points around these samples can move.
        self.busy.clear();
        let still = |lift: &[Vec3A], s: u16| s == NONE || lift[usize::from(s)] == Vec3A::ZERO;
        for (s, near) in cut.sample_near.iter().enumerate() {
            if !still(&self.lift, s as u16) || !near.iter().all(|&s| still(&self.lift, s)) {
                let (start, end) = cut.leads[s];
                self.raised[start as usize..end as usize].fill(Vec3A::ZERO);
                self.busy.push(s as u16);
            }
        }
        for round in 0..ROUNDS {
            if round > 0 {
                self.measure_again(pattern, skin);
                for &s in &self.busy {
                    self.lift[usize::from(s)] = Vec3A::ZERO;
                }
                for hit in self.hits.iter().filter(|hit| !hit.pinched) {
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
                let (start, end) = cut.leads[usize::from(s)];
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
        self.measure_again(pattern, skin);
        for &s in &self.busy {
            let (start, end) = cut.leads[usize::from(s)];
            let all = start as usize..end as usize;
            for (placed, raised) in self.prime[all.clone()].iter_mut().zip(&self.raised[all]) {
                let far = raised.length_squared();
                if far > LEAST * LEAST {
                    let far = far.sqrt();
                    placed.lean(*raised / far, far);
                }
                placed.place += *raised;
            }
        }
        for hits in self
            .hits
            .chunk_by(|a, b| a.pinched && b.pinched && a.prime == b.prime)
        {
            let hit = &hits[0];
            let k = hit.prime as usize;
            if hit.pinched {
                let sides = hits.iter().map(|hit| (hit.way, hit.left, hit.first));
                let guide = cut.samples[usize::from(hit.sample)].guide;
                let crease = pattern.rules[usize::from(guide)].crease;
                let whole = between(self.raised[k], sides, crease);
                let push = whole - self.raised[k];
                // A point that now lies well above all surfaces is done.
                let near = |hit: &Hit| hit.left - whole.dot(hit.way) > -CLEARS;
                if hits.iter().any(near) {
                    self.tight.push((hit.prime, hit.pinch));
                }
                let far = push.length();
                if far > 0.0 {
                    self.prime[k].lean(push / far, far);
                    self.prime[k].place += push;
                }
                continue;
            }
            let left = hit.left - self.raised[k].dot(hit.way);
            if left > 0.0 {
                self.prime[k].lean(hit.way, left);
                self.prime[k].place += hit.way * left;
            }
        }
    }
}

impl Shown {
    /// Measures the points again that went a long way together with the cloth around them. When a
    /// fast boot is suddenly deep in the cloth, the ways out lead to all of its sides. With the
    /// ways from before the push, the corners of one triangle would come out on two sides of the
    /// boot, and the boot would show through the triangle.
    fn measure_again(&mut self, pattern: &Pattern, skin: &Field) {
        /// The cosine of the greatest angle between the way that a point went and its own way out.
        const STRAIGHT_OUT: f32 = 0.9;
        for hit in self.hits.iter_mut().filter(|hit| !hit.pinched) {
            let raised = self.raised[hit.prime as usize];
            let long = raised.length_squared();
            // A point that went straight out of a thigh or an arm still has the right way.
            let point = usize::from(hit.point);
            let straight = || {
                let along = raised.dot(hit.way);
                !pattern.skin_firm[point]
                    && pattern.cut.skin.limb[point] != 0
                    && along > 0.0
                    && along * along > STRAIGHT_OUT * STRAIGHT_OUT * long
            };
            if long < CARRIED * CARRIED || straight() {
                continue;
            }
            let p = self.prime[hit.prime as usize].place + raised;
            let (far, way, _) = on_foot(pattern, skin, usize::from(hit.point), p);
            let deep = hit.height - far;
            let push = if deep > hit.depths[1] {
                0.0
            } else {
                push_of(deep, hit.depths) * hit.share
            };
            hit.left = raised.dot(way) + push;
            hit.way = way;
        }
    }

    /// Takes the other points along with the leading ones, in the skirts that a coat covers or
    /// in all other cloth.
    fn follow(&mut self, pattern: &Pattern, covered: bool) {
        let cut = &pattern.cut;
        let counts = |s: usize| cut.is_covered(cut.samples[s].guide) == covered;
        self.moves.resize(cut.leads.len(), false);
        for (s, &(start, end)) in cut.leads.iter().enumerate() {
            if !counts(s) {
                continue;
            }
            let all = start as usize..end as usize;
            let mut any = false;
            for (moved, placed) in self.moved[all.clone()].iter_mut().zip(&self.prime[all]) {
                *moved = Placed {
                    place: placed.place - moved.place,
                    normal: placed.normal - moved.normal,
                };
                any |= moved.place != Vec3A::ZERO;
            }
            self.moves[s] = any;
        }
        for (s, (led_by, (&(_, start), &(_, end)))) in
            (cut.led_by.iter().zip(cut.leads.iter().zip(&cut.flocks))).enumerate()
        {
            if !counts(s) || !led_by.iter().any(|&s| self.moves[usize::from(s)]) {
                continue;
            }
            let all = start as usize..end as usize;
            for (placed, (links, w)) in self.prime[all.clone()].iter_mut().zip(&cut.follows[all]) {
                let [a, b, c, d] = links.map(|k| &self.moved[k as usize]);
                placed.place +=
                    (a.place * w[0] + b.place * w[1]) + (c.place * w[2] + d.place * w[3]);
                let turned =
                    (a.normal * w[0] + b.normal * w[1]) + (c.normal * w[2] + d.normal * w[3]);
                placed.normal = (placed.normal + turned).normalize_or(placed.normal);
            }
        }
    }
}

/// Four vectors side by side. All of this gives the same numbers as `Vec3A` does.
#[derive(Clone, Copy)]
struct Four([f32x4; 3]);

impl Four {
    #[inline]
    fn of(get: impl Fn(usize) -> Vec3A) -> Four {
        let [x, y, z, _] = f32x4::transpose(std::array::from_fn(|k| {
            f32x4::new(get(k).extend(0.0).to_array())
        }));
        Four([x, y, z])
    }

    #[inline]
    fn each(&self) -> [Vec3A; 4] {
        let [x, y, z] = self.0;
        f32x4::transpose([x, y, z, f32x4::ZERO]).map(|v| Vec3A::from_vec4(v.to_array().into()))
    }

    #[inline]
    fn by(&self, scale: f32x4) -> Four {
        Four(self.0.map(|v| v * scale))
    }

    #[inline]
    fn and(&self, other: &Four) -> Four {
        Four(std::array::from_fn(|k| self.0[k] + other.0[k]))
    }

    #[inline]
    fn less(&self, other: &Four) -> Four {
        Four(std::array::from_fn(|k| self.0[k] - other.0[k]))
    }

    /// Each vector with the length 1, and which of them have no direction.
    #[inline]
    fn unit(&self) -> (Four, f32x4) {
        let scale = f32x4::ONE / dot(self.0, self.0).sqrt();
        let lost = !(scale.simd_gt(f32x4::ZERO) & scale.simd_lt(f32x4::splat(f32::INFINITY)));
        (self.by(scale), lost)
    }

    /// Each vector with the length 1, or the other one where it has no direction.
    #[inline]
    fn unit_or(&self, other: &Four) -> Four {
        let (unit, lost) = self.unit();
        Four(std::array::from_fn(|k| lost.select(other.0[k], unit.0[k])))
    }

    /// The same with any vector across `normal` in the place of one without a direction.
    #[inline]
    fn unit_or_else(&self, normal: &Four) -> Four {
        let (unit, lost) = self.unit();
        if lost.to_bitmask() == 0 {
            return unit;
        }
        let (own, normal) = (unit.each(), normal.each());
        Four::of(|k| {
            if lost.to_bitmask() & (1 << k) == 0 {
                own[k]
            } else {
                normal[k].any_orthonormal_vector()
            }
        })
    }
}

/// How the guide points turn a point of the cloth and move it, each by its weight.
#[inline]
fn turned(own: &Carried, carry: &[Affine3A]) -> (Mat3A, Vec3A) {
    own.turned(carry, |by| (&by.matrix3, by.translation))
}

/// The drawn cloth on the floor. When a roll puts the body a few centimetres below the floor,
/// the cloth follows it there, but the player sees the floor. So the cloth is pressed into a
/// thin layer on the floor, in which all sheets keep their order.
struct Flat {
    ground: f32,
    floor: f32,
    /// Cloth above this height stays as it is.
    end: f32,
}

impl Flat {
    /// The thickness of the layer, as a share of how far the cloth goes below the floor.
    const LAYER: f32 = 0.25;

    /// The jumps of Jedi Academy turn the body around a point that the game lifts. A body that
    /// is this far below the floor is only there in the clip, in metres. The cloth goes back to
    /// its own place between the two depths.
    const LIFTED: [f32; 2] = [0.10, 0.20];

    fn new(ground: f32, floor: f32) -> Flat {
        let deep = floor - ground;
        if !deep.is_finite() || deep <= 0.0 {
            return Flat {
                ground,
                floor: ground,
                end: ground,
            };
        }
        let [from, to] = Flat::LIFTED;
        let floor = floor - deep * smooth((deep - from) / (to - from));
        Flat {
            ground,
            floor,
            end: floor + (floor - ground) * Flat::LAYER,
        }
    }

    /// Where cloth at this height above the lowered ground is drawn.
    #[inline]
    fn of(&self, height: f32) -> f32 {
        let whole = self.end - self.ground;
        if height >= self.end || whole <= 0.0 {
            return height;
        }
        self.floor + (height - self.ground) * (self.end - self.floor) / whole
    }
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
            rests
                .get(k)
                .map_or(-AWAY * AWAY, |rest| rest.room + rest.sag)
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
        self.bend_skin(pattern);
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
                let down = (pass % 2 == 0).then_some(&cut.fours_down[..]);
                let apart = self.lift_layers(pattern, &mut shown.guide);
                let long = strain(
                    &mut shown.guide,
                    &cut.fours,
                    down,
                    &shown.lengths,
                    [most, 0.0],
                );
                if apart && long == 0.0 {
                    break;
                }
            }
            for pass in 0..LAST {
                let down = (pass % 2 == 0).then_some(&cut.fours_down[..]);
                let most = [most, UNDER];
                if strain(&mut shown.guide, &cut.fours, down, &shown.lengths, most) == 0.0 {
                    break;
                }
            }
            shown.guide.truncate(count);
            widen(&shown.bones, &mut shown.wide);
            for (g, (middle, all)) in cut.skin.groups.iter().enumerate() {
                if self.awake[g] == 0 {
                    all.iter()
                        .for_each(|&k| shown.skin.place[usize::from(k)] = Vec3A::splat(AWAY));
                    continue;
                }
                let load = (pattern.skin_load).matrix(usize::from(*middle), &shown.bones);
                shown.skin.back[g] = orthogonal(load.matrix3).transpose();
                for row in pattern.skin_rows.of_group[g].clone() {
                    let (place, normal) = pattern.skin_rows.carry(row, &shown.wide);
                    let ids = pattern.skin_rows.ids(row);
                    spread(&mut shown.skin.place, ids, place);
                    spread(&mut shown.skin.normal, ids, normal);
                }
            }
            shown.middles.clear();
            (shown.middles)
                .extend((cut.skin.groups.iter()).map(|(k, _)| shown.skin.place[usize::from(*k)]));
            shown.skin.bent.clone_from(&self.skin.bent);
            bend(
                &cut.skin,
                &pattern.group_size,
                &self.awake,
                (&self.middles, &self.skin.back),
                (&shown.middles, &shown.skin.back),
                &mut shown.skin.bent,
            );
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
        for &(start, end) in &cut.leads {
            let all = start as usize..end as usize;
            shown.moved[all.clone()].copy_from_slice(&shown.prime[all]);
        }
        self.go_to_samples(
            pattern,
            (&shown.guide, borne),
            &mut shown.gaps,
            &mut shown.prime,
        );
        let world = if moves { &shown.world } else { &self.world };
        let rods = self.rods(pattern, (bones, skin), world);
        let ground = self.ground(floor) + 0.002;
        // A skirt lies on the body, and the layer would push it into a trunk that lies below the
        // floor. So its layer lies no higher than the lowest point of the trunk.
        let trunk = (cut.skin.groups.iter().zip(&self.middles))
            .filter(|((k, _), _)| cut.skin.limb[usize::from(*k)] == 0)
            .fold(floor + 0.002, |low, (_, p)| low.min(p.z));
        let [skirt, coat] =
            [trunk.max(ground), floor + 0.002].map(|floor| Flat::new(ground, floor));
        shown.hits.clear();
        shown.pinches.clear();
        shown.open.clear();
        shown.close.clear();
        shown.tight.clear();
        shown.lift.fill(Vec3A::ZERO);
        let laps = self.laps(pattern);
        for (s, &(start, end)) in cut.leads.iter().enumerate() {
            let middle = shown.prime[cut.samples[s].prime as usize].place;
            let flock = &shown.prime[start as usize..end as usize];
            if flock.is_empty() {
                continue;
            }
            let rests = &pattern.prime[start as usize..end as usize];
            // The points of the flock count only this close to the skin.
            let size = pattern.flock_size[s] + pattern.sample_room[s][0] + BENT;
            let guide = usize::from(cut.samples[s].guide);
            // The last one is the other part of a bent leg or trunk.
            let surfaces: [Option<Surface>; LIMBS + 1] = std::array::from_fn(|part| {
                let (k, height, normal) = if part == LIMBS {
                    if !cut.skirt[guide] {
                        return None;
                    }
                    self.other_part(pattern, skin, s, middle, size)
                } else if self.presses(pattern, guide, part) || self.is_away(pattern, s, part, size)
                {
                    // `press` keeps a skirt below the arms.
                    None
                } else {
                    let last = &mut shown.found[s][part];
                    self.surface(pattern, skin, (s, part), middle, size, last)
                }?;
                Some(Surface {
                    limb: if part < LIMBS {
                        part
                    } else {
                        usize::from(cut.skin.limb[k])
                    },
                    point: k,
                    height,
                    normal,
                })
            });
            let (start_long, end_long) = cut.longs[s];
            if start_long < end_long {
                let legs = surfaces.each_ref().map(|surface| match surface {
                    Some(surface) if pattern.skin_firm[surface.point] => surface.point as u16,
                    _ => NONE,
                });
                if legs != [NONE; LIMBS + 1] {
                    shown.close.push((s as u16, legs));
                }
            }
            let outer = shown.normal[usize::from(cut.samples[s].main)] * cut.outward[guide];
            // A limb that came through from the inside. A fast shin moves 4 cm between the last
            // step and the frame, and the cloth is not on its other side because of that.
            let depths = |surface: &Surface| {
                let k = surface.point;
                let step = if moves {
                    let way = skin.place[k] - self.skin.place[k];
                    (way - (middle - self.cloth.place[s])).dot(surface.normal)
                } else {
                    0.0
                };
                let step = step.clamp(0.0, FASTEST * TICK);
                let depths = if cut.encloses(guide, surface.limb)
                    && !pattern.is_above(guide, k)
                    && surface.normal.dot(outer) > 0.3
                {
                    SURE
                } else if pattern.skin_firm[k] {
                    FIRM
                } else {
                    DEEP
                };
                depths.map(|depth| depth + step)
            };
            let faces =
                |a: &Surface| (surfaces.iter().flatten()).any(|b| a.normal.dot(b.normal) < -FACING);
            if cut.skirt[guide] && surfaces.iter().flatten().any(faces) {
                // As in the solver, the cloth lies on the part that its inner side faces, unless
                // it is turned over the waist. It stays outside of a boot in any case.
                let firm = |surface: &Surface| pattern.skin_firm[surface.point];
                let first = |a: &Surface| {
                    let wins = |b: &Surface| {
                        !self.turned[guide]
                            && !firm(b)
                            && a.normal.dot(b.normal) < -FACING
                            && (a.normal - b.normal).dot(outer) > DIFFERS
                    };
                    firm(a) || surfaces.iter().flatten().any(wins)
                };
                let sides = surfaces.each_ref().map(|surface| {
                    surface.as_ref().map(|surface| {
                        let (k, reach) = (surface.point, cut.skin.reach[surface.point]);
                        Side {
                            patch: Patch::of(skin, &cut.skin.patch[k], reach),
                            reach,
                            depths: depths(surface),
                            first: first(surface),
                            point: k,
                        }
                    })
                });
                let mut most = [(Vec3A::ZERO, f32::MIN, false); LIMBS + 1];
                for (at, (placed, rest)) in flock.iter().zip(rests).enumerate() {
                    for (side, most) in (sides.iter().zip(&mut most))
                        .filter_map(|(side, m)| Some((side.as_ref()?, m)))
                    {
                        let (far, way, aside) = if pattern.skin_firm[side.point] {
                            on_foot(pattern, skin, side.point, placed.place)
                        } else {
                            side.patch.measure(placed.place)
                        };
                        let belt = pattern.belt(skin, guide, side.point, placed.place);
                        let deep = keeps_out(rest.room, laps[guide]) + SOFT - far - belt;
                        if aside > BESIDE * side.reach || deep > side.depths[1] {
                            continue;
                        }
                        let left = push_of(deep, side.depths) * rest.share;
                        shown.hits.push(Hit {
                            prime: start + at as u32,
                            sample: s as u16,
                            left,
                            way,
                            pinched: true,
                            first: side.first,
                            pinch: shown.pinches.len() as u16,
                            point: side.point as u16,
                            height: deep + far,
                            depths: side.depths,
                            share: rest.share,
                        });
                        if left > most.1 {
                            *most = (way, left, side.first);
                        }
                    }
                }
                let most = most.iter().copied().filter(|m| m.1 > f32::MIN);
                shown.lift[s] = between(Vec3A::ZERO, most, pattern.rules[guide].crease);
                shown.pinches.push(sides);
                continue;
            }
            for surface in surfaces.iter().flatten() {
                let &Surface {
                    limb,
                    point: k,
                    height,
                    normal,
                } = surface;
                let gives = if pattern.skin_firm[k] {
                    0.0
                } else {
                    self.ceded[s][limb]
                };
                let mut patch = None;
                let arm = cut.arm[usize::from(cut.samples[s].guide)];
                let own = if arm == limb {
                    1.0 - self.creases[limb - 1].at(middle)
                } else {
                    1.0
                };
                let mut lift = Vec3A::ZERO;
                let depths = depths(surface);
                // The plane below the middle tells enough for the points that lie clearly
                // above it.
                let plane = Plane::of(
                    middle,
                    normal,
                    height - pattern.belt(skin, guide, k, middle) - (RESTS + RAISED) * laps[guide],
                );
                let low = (flock.chunks(4).zip(rests.chunks(4)).enumerate()).flat_map(
                    |(row, (flock, rests))| plane.low(flock, rests).map(move |k| 4 * row + k),
                );
                for at in low {
                    let (placed, rest) = (&flock[at], &rests[at]);
                    let around = || Patch::of(skin, &cut.skin.patch[k], cut.skin.reach[k]);
                    let (far, way, aside) = if pattern.skin_firm[k] {
                        on_foot(pattern, skin, k, placed.place)
                    } else {
                        patch.get_or_insert_with(around).measure(placed.place)
                    };
                    if aside > BESIDE * cut.skin.reach[k] {
                        continue;
                    }
                    let keeps = if arm < LIMBS && arm != limb {
                        rest.loose
                    } else {
                        own
                    };
                    let belt = pattern.belt(skin, guide, k, placed.place);
                    let sag = if limb > 0 { rest.sag } else { 0.0 };
                    let deep = keeps_out(rest.room, laps[guide]) + sag + SOFT - far - belt - gives;
                    // The room for a flat triangle says nothing about the side of a boot on which
                    // the point lies. With a long triangle, it is several centimetres. In a thigh,
                    // cloth that deep stays, or it would come out over the hands in the lap.
                    let more = if pattern.skin_firm[k] { sag } else { 0.0 };
                    let depths = depths.map(|depth| depth + more);
                    if deep <= 0.0 || deep > depths[1] {
                        continue;
                    }
                    let share = rest.share * keeps;
                    let push = push_of(deep, depths) * share;
                    let at = start + at as u32;
                    shown.hits.push(Hit {
                        prime: at,
                        sample: s as u16,
                        left: push,
                        way,
                        pinched: false,
                        first: false,
                        pinch: 0,
                        point: k as u16,
                        height: deep + far,
                        depths,
                        share,
                    });
                    if push > lift.length() {
                        lift = way * push;
                    }
                }
                // A smaller push does not pull the cloth around it.
                let push = lift.length();
                if push > LEAST {
                    // Two limbs next to each other push the same way, and one push is enough.
                    let done = shown.lift[s].dot(lift / push).max(0.0);
                    shown.lift[s] += lift * ((push - done).max(0.0) / push);
                }
            }
            if cut.skirt[guide] && surfaces.iter().any(Option::is_some) {
                let near = surfaces.map(|surface| {
                    surface.map(|surface| {
                        let depths = depths(&surface);
                        (surface, depths)
                    })
                });
                shown.open.push((s as u16, near));
            }
        }
        let own = std::mem::take(&mut shown.skin);
        shown.raise(pattern, if moves { &own } else { &self.skin });
        shown.skin = own;
        let tight = (&shown.pinches[..], &shown.tight[..]);
        let skin = if moves { &shown.skin } else { &self.skin };
        squeeze(pattern, tight, &mut shown.prime, skin);
        if !shown.hits.is_empty() {
            let raised = (&shown.busy[..], &shown.raised[..]);
            give_back(pattern, &shown.open, raised, &mut shown.prime, skin);
        }
        // This comes after `raise`, because the points there go up together with their
        // neighbours, and also those below an arm.
        let below = (skin, &rods[..], &shown.normal[..]);
        let near = (&mut shown.found, &mut shown.pressed);
        self.press(pattern, below, &mut shown.prime, near.0, near.1);
        self.tent(pattern, (&rods, &shown.normal), &mut shown.prime);
        shown.follow(pattern, false);
        if !cut.covers.is_empty() {
            let skin = if moves { &shown.skin } else { &self.skin };
            self.tuck(
                pattern,
                (skin, &shown.normal),
                &mut shown.prime,
                &mut shown.tucked,
                &mut shown.found,
            );
            shown.follow(pattern, true);
        }
        let skin = if moves { &shown.skin } else { &self.skin };
        keep_out(pattern, &shown.open, &mut shown.prime, skin);
        self.cover_feet(pattern, skin, &shown.normal, &mut shown.prime);
        let by = &mut shown.pushed_by;
        clear_pressed(pattern, (&shown.pressed, &rods), by, &mut shown.prime, skin);
        let went = (&shown.hits[..], &shown.raised[..]);
        clear_long(pattern, &shown.close, went, by, &mut shown.prime, skin);
        for (s, &(start, end)) in cut.flocks.iter().enumerate() {
            let guide = usize::from(cut.samples[s].guide);
            let flat = match cut.hangs[guide] {
                Hangs::Cape if cut.skirt[guide] => &coat,
                _ => &skirt,
            };
            if shown.prime[cut.samples[s].prime as usize].place.z
                - pattern.flock_size[s]
                - 2.0 * SURE[1]
                < flat.end
            {
                let all = start as usize..end as usize;
                for (placed, rest) in shown.prime[all.clone()].iter_mut().zip(&pattern.prime[all]) {
                    let low = placed.place.z.max(ground);
                    placed.place.z = low + (flat.of(low) - low) * rest.share;
                }
            }
        }
        shown.across.clear();
        shown.across.resize(shown.prime.len(), Vec3A::ZERO);
        cut.add_faces(|k| shown.prime[k].place, &mut shown.across);
        // The inner side lies below the triangles of the outer side. In a tight fold the
        // smooth normal can point somewhere else.
        for ((ways, flock), straight) in (shown.across.chunks_mut(4))
            .zip(shown.prime.chunks(4))
            .zip(pattern.straight.chunks(4))
        {
            let normal = Four::of(|k| flock.get(k).map_or(Vec3A::Z, |placed| placed.normal));
            let real = Four::of(|k| ways.get(k).copied().unwrap_or(Vec3A::Z)).unit_or(&normal);
            let straight = f32x4::new(std::array::from_fn(|k| straight.get(k).map_or(0.0, |s| *s)));
            let bent = ((straight - dot(real.0, normal.0)) / f32x4::splat(STRAIGHT))
                .fast_max(f32x4::ZERO)
                .fast_min(f32x4::ONE);
            let bent = bent * bent * (f32x4::splat(3.0) - f32x4::splat(2.0) * bent);
            let way = normal
                .by(f32x4::ONE - bent)
                .and(&real.by(bent))
                .unit_or(&real);
            ways.iter_mut()
                .zip(way.each())
                .for_each(|(own, way)| *own = way);
        }
        let turn = |[x, y, n]: [Vec3A; 3], v: [f32; 3]| x * v[0] + y * v[1] + n * v[2];
        for (points, drawn) in pattern.points.iter().zip(&mut shown.drawn) {
            for point in &points.plain {
                let (placed, k) = (&shown.prime[point.prime as usize], point.prime as usize);
                drawn[point.at as usize] = (
                    out(placed.place + shown.across[k] * point.height),
                    out(placed.normal * point.side),
                );
            }
            // The outer side, the inner side and the border of a plate share their prime
            // points, so the turn of each prime point is worked out once.
            let mut beside = points.beside.iter();
            for four in points.turning.chunks(4) {
                let get = |k: usize| four.get(k).unwrap_or(&four[0]);
                let along = Four::of(|k| {
                    let own = get(k);
                    turned(&pattern.carried[own.prime as usize], &shown.carry).0 * own.axis
                });
                let around = |n: Four| {
                    let x = along.less(&n.by(dot(n.0, along.0))).unit_or_else(&n);
                    [x.each(), Four(cross(&n.0, &x.0)).each(), n.each()]
                };
                let across = around(Four::of(|k| shown.across[get(k).prime as usize]));
                let normal = around(Four::of(|k| shown.prime[get(k).prime as usize].normal));
                for (k, own) in four.iter().enumerate() {
                    let place = shown.prime[own.prime as usize].place;
                    let [across, normal] = [&across, &normal].map(|axes| axes.map(|axis| axis[k]));
                    for point in beside.by_ref().take(own.count as usize) {
                        drawn[point.at as usize] = (
                            out(place + turn(across, point.offset)),
                            out(turn(normal, point.normal).normalize_or(normal[2])),
                        );
                    }
                }
            }
        }
        self.shown = shown;
    }

    /// Brings the drawn cloth to the places where the solver has the samples.
    ///
    /// The solver tests a sample with the turn that the cloth has at the start of a step. The
    /// drawn cloth has the turn at the end. The two are the same in calm cloth, but where a
    /// fold flips over, the drawn cloth would jump several centimetres away from the place
    /// that was tested, for example into a thigh.
    fn go_to_samples(
        &self,
        pattern: &Pattern,
        (guide, borne): (&[Vec3A], &[Quat]),
        gaps: &mut Vec<Vec3A>,
        prime: &mut [Placed],
    ) {
        /// A smaller gap stays, and a gap of the second size is closed, in metres.
        const GAP: [f32; 2] = [0.002, 0.006];
        let cut = &pattern.cut;
        gaps.clear();
        gaps.extend(cut.samples.iter().enumerate().map(|(s, sample)| {
            if pattern.sample_free[s] < 0.02 {
                return Vec3A::ZERO;
            }
            let main = usize::from(sample.main);
            // The body turned on since the step.
            let turn = borne[main] * self.borne[main].inverse();
            let own = turn * self.offsets[s] + pattern.sample_rest[s].sum(|k| guide[k]);
            let gap = own - prime[sample.prime as usize].place;
            gap * (smooth((gap.length() - GAP[0]) / (GAP[1] - GAP[0])) * self.weight)
        }));
        for (s, &(start, end)) in cut.leads.iter().enumerate() {
            let still = |s: u16| s == NONE || gaps[usize::from(s)] == Vec3A::ZERO;
            if still(s as u16) && cut.sample_near[s].iter().all(|&s| still(s)) {
                continue;
            }
            let own = start as usize..end as usize;
            let rests = cut.blend[own.clone()]
                .iter()
                .zip(&pattern.prime[own.clone()]);
            for (prime, ((samples, weights), rest)) in prime[own].iter_mut().zip(rests) {
                let way = (samples.iter().zip(weights).filter(|(s, _)| **s != NONE))
                    .map(|(&s, &w)| gaps[usize::from(s)] * w)
                    .sum::<Vec3A>();
                prime.place += way * rest.share;
            }
        }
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

    /// Whether a limb is surely farther than `far` from a sample, as the last step saw them. The
    /// two may have moved a little against each other since then.
    #[inline]
    pub(super) fn is_away(&self, pattern: &Pattern, s: usize, limb: usize, far: f32) -> bool {
        const MOVES: f32 = 0.02;
        let main = usize::from(pattern.cut.samples[s].main);
        self.seeds[s][limb] == NONE || self.room[main][limb].gap > far + self.slack[s] + MOVES
    }

    /// As `surface`, for the second part of a bent leg or trunk that touches a skirt.
    fn other_part(
        &self,
        pattern: &Pattern,
        skin: &Field,
        s: usize,
        middle: Vec3A,
        size: f32,
    ) -> Option<(usize, f32, Vec3A)> {
        let found = self.found_beyond[s];
        let side = found.way_out(skin)?;
        let (k, far, normal) = match found.seen(skin, middle, size) {
            Seen::Away => return None,
            Seen::At(far, normal) => (usize::from(found.point), far, normal),
            Seen::Perhaps(..) | Seen::Lost => {
                let own = &pattern.cut.skin;
                let k = walk_side(&own.near, skin, found.point, middle, side);
                let k = usize::from(k);
                let guide = usize::from(pattern.cut.samples[s].guide);
                let (far, normal) = pattern.height(skin, guide, k, middle);
                (k, far, normal)
            }
        };
        (far < size && normal.dot(side) > 0.3).then_some((k, far, normal))
    }

    /// The point of a limb's skin next to a sample, with the height of the sample above
    /// the skin and the normal there. None when all of the points around the sample lie
    /// clearly above it.
    #[inline]
    pub(super) fn surface(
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
                Seen::Perhaps(..) | Seen::Lost => {}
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
        // Skin that no cloth is near has no place. The distance to it says nothing about the
        // time when it has one again.
        if skin.place[k].x > 0.5 * AWAY {
            return None;
        }
        let far = middle.distance(skin.place[k]);
        // Skin that is farther than `NEAR` from all cloth is not carried along, so this search
        // does not see it. When it ends 30 cm away, it only tells that nothing is close. With a
        // larger number here, a leg that swings toward the cloth would stay unseen.
        let clear = at_least(far, own.reach[k]).clamp(0.0, 0.8 * NEAR);
        // The search went over to another limb, which has its own search.
        let other = usize::from(own.limb[k]);
        if other != limb && self.seeds[s][other] != NONE {
            *last = Found::new(skin, k as u16, middle, (AWAY, Vec3A::ZERO));
            return None;
        }
        if far > size + own.reach[k] {
            *last = Found::away(skin, k as u16, middle, clear);
            return None;
        }
        // Next to the border of a limb, the cloth can lie beside its skin and not above it. At
        // the seat, the skin of the thigh ends below the trunk and faces down there.
        let way = middle - skin.place[k];
        if !below(way, skin.normal[k], size + 0.02, BELOW * own.reach[k]) {
            *last = Found::away(skin, k as u16, middle, clear);
            return None;
        }
        // A part of the body that is new to this cloth has no side yet. When its skin faces the
        // same way as the outer side of the cloth, it came through from the inside.
        let cut = &pattern.cut;
        let guide = usize::from(cut.samples[s].guide);
        let (far, normal) = pattern.height(skin, guide, k, middle);
        let inside = || cut.encloses(guide, limb) && !pattern.is_above(guide, k);
        let side = if side == Vec3A::ZERO && inside() {
            self.normal[usize::from(cut.samples[s].main)] * cut.outward[guide]
        } else {
            side
        };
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
    let (turn, way) = turned(own, carry);
    let mut place = turn * own.hung + way;
    let mut normal = turn * own.normal;
    if own.bone != u32::MAX {
        let load = pattern.prime_load.matrix(own.bone as usize, bones);
        place = if own.share > 0.0 {
            place + held_on(own, &pattern.cut.seam[prime], seams)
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
