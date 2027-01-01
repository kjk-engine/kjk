//! The passes over the edges and the contacts of a guide.
//!
//! Four edges are worked on at the same time. The four have no point in common, and
//! they keep the order from the held points down as well as they can, because the
//! weight of the cloth goes that way.

use glam::{Vec3A, Vec4};
use wide::f32x4;

use super::cut::{NONE, Part};
use super::gown::hold_out;
use super::limb::{Core, push_cores};
use super::pattern::Pattern;
use super::skin::dot;
use super::solve::{Contact, free};
use super::{Drape, Wool};

/// How far ahead in the list the other three pairs may lie.
const AHEAD: usize = 48;

/// The most rounds at the end of a step. Each round shortens the edges that are too long
/// and pushes the samples out of everything again. They stop as soon as both hold.
const ENDS: u32 = 12;

/// A sample may stay this deep below a surface, in metres.
const GOOD: f32 = 0.001;

/// In the closed fold between a thigh and the belly, two surfaces press on the same cloth and
/// both cannot hold. More rounds only push it to and fro there. So the rounds stop when a
/// sample is still deeper than this, in metres, and the last rounds left at least this share of
/// the depth.
const PINCHED: f32 = 0.020;
const STAYS: f32 = 0.9;

/// The rounds also stop when neither the depth nor the lengths get better by the rest of this
/// share.
const SAME: f32 = 0.97;

/// A sample that is this far above a surface does not reach it within a few passes, in metres.
const ABOVE: f32 = 0.006;

/// So many rounds go by until all contacts are looked at again.
const ALL: u32 = 4;

/// Where both cannot hold, the lengths count. These are the most passes for them alone,
/// and the greatest length after them, as a share of the length at rest.
pub(super) const LAST: u32 = 80;
pub(super) const LONGEST: f32 = 1.045;

/// These passes make an edge that is longer than `LONGEST` this much shorter than that, as a
/// share of the length at rest. Without it, edges that pull at each other only creep toward the
/// greatest length, and the passes go on for no visible difference.
pub(super) const UNDER: f32 = 0.002;

/// Four pairs of guide points without a common point.
#[derive(Debug, Clone)]
pub(super) struct Four {
    a: [u16; 4],
    b: [u16; 4],
    /// The places of the pairs in their list. `NONE` fills up the last ones.
    pub pairs: [u16; 4],
    /// The share of a change that each end takes.
    pub shares: [f32x4; 2],
}

/// Two points of a guide, and the share of a change that each of them takes.
pub(super) type Pair = ([u16; 2], [f32; 2]);

impl Four {
    /// Puts pairs of points together. `first` is the number of the first pair in its
    /// list, and `count` the number of all points. Behind them lie two more points, which
    /// fill up a group with fewer than four pairs. They are 1 m apart and never move.
    pub(super) fn group(pairs: &[Pair], first: usize, count: usize) -> Vec<Four> {
        let mut left: Vec<usize> = (0..pairs.len()).collect();
        let mut out = Vec::new();
        while !left.is_empty() {
            let mut own = vec![left.remove(0)];
            let mut at = 0;
            while own.len() < 4 && at < left.len().min(AHEAD) {
                let [a, b] = pairs[left[at]].0;
                let apart = |k: &usize| !pairs[*k].0.contains(&a) && !pairs[*k].0.contains(&b);
                if own.iter().all(apart) {
                    own.push(left.remove(at));
                } else {
                    at += 1;
                }
            }
            let get = |k: usize| own.get(k).map(|&k| pairs[k]);
            let end = |side: usize| {
                std::array::from_fn(|k| {
                    get(k).map_or((count + side) as u16, |(ends, _)| ends[side])
                })
            };
            let share = |side: usize| {
                f32x4::new(std::array::from_fn(|k| {
                    get(k).map_or(0.0, |(_, shares)| shares[side])
                }))
            };
            out.push(Four {
                a: end(0),
                b: end(1),
                pairs: std::array::from_fn(|k| own.get(k).map_or(NONE, |&k| (first + k) as u16)),
                shares: [share(0), share(1)],
            });
        }
        out
    }

    /// The lengths of the pairs, from the list of all of them. `none` is for the pairs
    /// that only fill up.
    #[inline]
    pub(super) fn lengths(&self, list: &[f32], none: f32) -> f32x4 {
        f32x4::new(
            self.pairs
                .map(|k| list.get(usize::from(k)).copied().unwrap_or(none)),
        )
    }

    /// The way from the first end to the second one.
    #[inline]
    pub(super) fn way(&self, place: &[Vec3A]) -> [f32x4; 3] {
        let get = |k: usize| {
            let way = place[usize::from(self.b[k])] - place[usize::from(self.a[k])];
            f32x4::new(Vec4::from((way, 0.0)).to_array())
        };
        let [x, y, z, _] = f32x4::transpose([get(0), get(1), get(2), get(3)]);
        [x, y, z]
    }

    /// Moves the two ends towards each other along `way`, by `share` of it in all.
    #[inline]
    fn close(&self, place: &mut [Vec3A], way: [f32x4; 3], share: f32x4, shares: &[f32x4; 2]) {
        let [u, v] = [share * shares[0], share * shares[1]];
        let turn = |s: f32x4| f32x4::transpose([way[0] * s, way[1] * s, way[2] * s, f32x4::ZERO]);
        let (up, down) = (turn(u), turn(v));
        for k in 0..4 {
            place[usize::from(self.a[k])] += Vec3A::from_vec4(Vec4::from_array(up[k].to_array()));
            place[usize::from(self.b[k])] -= Vec3A::from_vec4(Vec4::from_array(down[k].to_array()));
        }
    }
}

/// A contact as the passes need it: what the guide points do to the sample, and the
/// surface as seen from the part of the place that they do not move.
#[derive(Debug, Clone, Copy)]
pub(super) struct Press {
    links: [u16; 4],
    weights: [f32; 4],
    /// How much of a push each guide point takes.
    gives: [f32; 4],
    normal: Vec3A,
    from: Vec3A,
    height: f32,
    grip: f32,
}

impl Press {
    fn new(pattern: &Pattern, contact: &Contact, offset: Vec3A) -> Press {
        let own = &pattern.sample_rest[contact.sample as usize];
        Press {
            links: own.links,
            weights: own.carry,
            gives: std::array::from_fn(|k| {
                own.carry[k] * contact.scale * free(pattern.cut.held[usize::from(own.links[k])])
            }),
            normal: contact.normal,
            from: contact.from - offset,
            height: contact.plane - offset.dot(contact.normal),
            grip: contact.grip,
        }
    }
}

/// Pushes the samples out of the surfaces that they met, and lets them rub. The answer
/// is the greatest depth of a sample. `close` gets the contacts that count in the next passes.
fn push_out(
    presses: &[Press],
    place: &mut [Vec3A],
    pushed: &mut [Vec3A],
    mut close: Option<&mut Vec<Press>>,
) -> f32 {
    let mut deepest = 0.0f32;
    if let Some(close) = &mut close {
        close.clear();
    }
    for press in presses {
        let ids = press.links.map(usize::from);
        let w = &press.weights;
        let p = (place[ids[0]] * w[0] + place[ids[1]] * w[1])
            + (place[ids[2]] * w[2] + place[ids[3]] * w[3]);
        let depth = press.height - p.dot(press.normal);
        if let Some(close) = close.as_mut().filter(|_| depth > -ABOVE) {
            close.push(*press);
        }
        if depth <= 0.0 {
            continue;
        }
        deepest = deepest.max(depth);
        let mut push = press.normal * depth;
        let moved = p - press.from;
        let side = moved - press.normal * press.normal.dot(moved);
        let long = side.length();
        if long > 1e-7 {
            push -= side * (press.grip * depth / long).min(1.0);
        }
        for (k, share) in ids.into_iter().zip(press.gives) {
            place[k] += push * share;
            pushed[k] += push * share;
        }
    }
    deepest
}

/// Brings the edges back to their lengths, and flattens the folds. An edge may have any length
/// between its rest, which is the share `closed` of `short`, and `short`. A soft pull brings it
/// to its rest.
fn straighten(
    place: &mut [Vec3A],
    (edges, short, closed): (&[Four], &[f32x4], &[f32x4]),
    (folds, flat): (&[Four], &[f32x4]),
    wool: &Wool,
) {
    let (grow, squeeze) = (
        f32x4::splat(1.0 + 0.4 * wool.stretch),
        f32x4::splat(wool.squeeze),
    );
    let (none, least) = (f32x4::ZERO, f32x4::splat(1e-6));
    for ((four, rest), closed) in edges.iter().zip(short).zip(closed) {
        let way = four.way(place);
        let far = dot(way, way).sqrt();
        // Both ends give way by the same amount. If the lower one gave way more, a push
        // at the top would throw the hem.
        let long = (far - *rest * grow).fast_max(none);
        let pull = long + (far - *rest * *closed).fast_min(none) * squeeze;
        four.close(place, way, pull / far.fast_max(least), &four.shares);
    }
    let (soft, stop) = (f32x4::splat(wool.fold), f32x4::splat(0.6));
    let half = f32x4::splat(0.5);
    for (four, rest) in folds.iter().zip(flat) {
        let way = four.way(place);
        let far = dot(way, way);
        if far.simd_ge(*rest * *rest).all() {
            continue;
        }
        // A soft pull to the flat shape, and a hard stop before the cloth folds onto
        // itself.
        let far = far.sqrt();
        let push = ((*rest - far) * soft)
            .fast_max((*rest * stop - far) * half)
            .fast_max(none);
        four.close(place, way, -push / far.fast_max(least), &four.shares);
    }
}

/// Shortens the edges that are too long. `down` has the shares of `Cut::fours_down`, with
/// which only the lower end of an edge moves, so that the edges above it keep their
/// lengths. Without it, both ends move. An edge longer than `most` becomes as long as `most`
/// less `under`, all of them as a share of its length at rest. The answer is the greatest length
/// that an edge had, as such a share, or 0 when none was too long.
pub(super) fn strain(
    place: &mut [Vec3A],
    edges: &[Four],
    down: Option<&[[f32x4; 2]]>,
    rest: &[f32x4],
    [most, under]: [f32; 2],
) -> f32 {
    let mut longest = f32x4::ZERO;
    let [none, most, under] = [0.0, most, under].map(f32x4::splat);
    for (k, (four, rest)) in edges.iter().zip(rest).enumerate() {
        let way = four.way(place);
        let (far, most) = (dot(way, way), *rest * most);
        if (most * most).simd_ge(far).all() {
            continue;
        }
        let shares = down.map_or(&four.shares, |down| &down[k]);
        let far = far.sqrt().fast_max(f32x4::splat(1e-6));
        // The body alone sets the length between two held points.
        let moves = (shares[0] + shares[1]).simd_gt(none);
        let over = (far - most).fast_max(none);
        let long = over.simd_gt(none);
        let over = over + (long & (*rest * under));
        longest = longest.fast_max((moves & long).select(far / *rest, none));
        four.close(place, way, over / far, shares);
    }
    longest.to_array().into_iter().fold(0.0, f32::max)
}

impl Drape {
    /// Brings the edges of a guide back to their lengths, and its samples out of
    /// everything that they met. `floor` is the height of the floor.
    pub(super) fn relax(&mut self, pattern: &Pattern, part: &Part, passes: u32, floor: f32) {
        let cut = &pattern.cut;
        let wool = self.wool;
        let guide = usize::from(part.guide);
        let spread = pattern.rules[guide].spread;
        // Without this rule, the struts of a short skirt give way everywhere, as in the lap.
        let lap = if spread { self.lap(cut, guide) } else { 1.0 };
        let mut place = std::mem::take(&mut self.work);
        place.clear();
        place.extend_from_slice(&self.place);
        place.extend([Vec3A::ZERO, Vec3A::X]);
        self.presses.clear();
        (self.presses).extend(
            self.contacts
                .iter()
                .map(|contact| Press::new(pattern, contact, self.offsets[contact.sample as usize])),
        );
        let (presses, cores): (&[Press], &[Core]) = (&self.presses, &self.cores);
        let close = &mut self.close_presses;
        let pushed = &mut self.pushed;
        let own = part.fours.clone();
        let (edges, down) = (&cut.fours[own.clone()], &cut.fours_down[own.clone()]);
        let (short, closed) = (&self.short[own.clone()], &pattern.closed[own]);
        let struts = &pattern.struts[usize::from(part.guide)];
        let wool = Wool {
            fold: (pattern.stiff.get(usize::from(part.guide)).copied())
                .flatten()
                .unwrap_or(wool.fold),
            ..wool
        };
        let folds = part.flats.clone();
        let folds = (&cut.flats[folds.clone()], &pattern.flats[folds]);
        let hinges = if spread {
            &pattern.hinges[part.hinges.clone()]
        } else {
            &[]
        };
        let most = 1.0 + wool.stretch;
        for pass in 0..passes {
            if pass % 2 == 1 {
                hold_out(struts, &mut place, floor, lap);
            }
            // The tethers carry the weight up to the held points at once. They
            // change little after that.
            let tethers = if pass % 3 == 0 {
                part.tethers.clone()
            } else {
                0..0
            };
            for (tether, rest) in cut.tethers[tethers.clone()]
                .iter()
                .zip(&pattern.tethers[tethers])
            {
                let (free, from) = (usize::from(tether.free), place[usize::from(tether.held)]);
                let way = place[free] - from;
                let far = way.length_squared();
                let rest = rest * most;
                if far > rest * rest {
                    place[free] = from + way * (rest / far.sqrt());
                }
            }
            let folds = if pass % 2 == 0 {
                folds
            } else {
                (&[][..], &[][..])
            };
            straighten(&mut place, (edges, short, closed), folds, &wool);
            if pass % 2 == 1 {
                hinges.iter().for_each(|hinge| hinge.open(&mut place));
            }
            // The passes at the start only bring the sheet together.
            if pass > 0 || passes < 3 {
                if pass <= 1 {
                    push_out(presses, &mut place, pushed, Some(close));
                } else {
                    push_out(close, &mut place, pushed, None);
                }
                push_cores(cores, &mut place, pushed);
            }
        }
        let most = 1.0 + 1.6 * wool.stretch;
        // The depth and the length of the last two rounds.
        let mut before = [(f32::MAX, f32::MAX); 2];
        for round in 0..ENDS {
            let way = (round % 2 == 0).then_some(down);
            let long = strain(&mut place, edges, way, short, [most, 0.0]);
            let all = round.is_multiple_of(ALL);
            let deep = if all {
                push_out(presses, &mut place, pushed, Some(close))
            } else {
                push_out(close, &mut place, pushed, None)
            };
            let deep = deep.max(push_cores(cores, &mut place, pushed));
            if long <= LONGEST && deep < GOOD {
                break;
            }
            // The two kinds of rounds take turns, and each is compared with the last one of
            // its kind.
            let over = (long - LONGEST).max(0.0);
            let last = std::mem::replace(&mut before[round as usize % 2], (deep, over));
            if round % 2 == 1 {
                let stays = deep > SAME * last.0 && over >= SAME * last.1;
                if stays || (deep > PINCHED && deep > STAYS * last.0) {
                    break;
                }
            }
        }
        for pass in 0..LAST {
            let way = (pass % 2 == 0).then_some(down);
            if strain(&mut place, edges, way, short, [LONGEST, UNDER]) == 0.0 {
                break;
            }
        }
        let count = self.place.len();
        self.place.copy_from_slice(&place[..count]);
        self.work = place;
        self.calm_down(pattern, part);
    }
}
