//! The corners of the feet against a skirt.
//!
//! The solver knows the cloth at one place for every 4 cm. The heel of a boot is a wedge that
//! is not much wider than that, so it could go through the cloth between two of these places.
//! Therefore each corner of a foot is also tested against the smooth surface through them.

use glam::Vec3A;
use wide::f32x4;

use super::Drape;
use super::cut::{Cut, LIMBS, NONE, Part};
use super::pattern::{Pattern, line, walk};
use super::skin::{Field, dot, measure};
use super::solve::{AWAY, Contact, EVERY, HIDDEN, SLACK};

/// The four ends of the feet: the heel and the toes of each leg.
pub(super) const ENDS: usize = 4;

/// The skin of a foot has a corner where a point sticks out this far from its neighbours, in
/// metres.
pub(super) const CORNER: f32 = 0.003;

/// A corner that is farther than this from the cloth has no side of it, in metres.
const FAR: f32 = 0.05;

/// A corner that went this far through the cloth stays there, in metres.
const LOST: f32 = 0.03;

/// A foot belongs below the skirt. A corner that comes to the cloth is on the outside only if it
/// is this far above it, in metres. The hem often swings down over a corner that was just beside
/// it, and such a corner first seems to be a few millimetres outside.
const OUTSIDE: f32 = 0.010;

/// A foot is fast when it moves farther than this in one step, as a share of the distance between
/// two places of the cloth.
const LEAPS: f32 = 0.5;

/// The corners of a foot come and go while the hem swings beside it. For this many ticks, the
/// foot stays on the side of the cloth where its last corner was.
const KEEPS: u32 = 24;

/// Cloth with normals that differ by a greater angle than this belongs to different flaps.
/// This is the cosine.
const SAME_WAY: f32 = 0.5;

/// A corner looks at the whole garment once in this many searches.
const SEARCH: usize = 2;

/// The place of the ankle in the line through a leg.
const ANKLE: usize = 2;

/// The corners of the feet as one garment knows them.
#[derive(Debug, Clone, Default)]
pub(super) struct Feet {
    /// The sample next to each corner.
    seeds: Vec<u16>,
    /// The side of the cloth on which each corner is: 1 below it, -1 outside of it, and 0 when
    /// that is not known.
    sides: Vec<f32>,
    /// The normal of the cloth next to each corner in the last step.
    normals: Vec<Vec3A>,
    /// The last side of each end of a foot, with the normal of the cloth there and the time.
    last: [Option<(f32, Vec3A, u32)>; ENDS],
    /// The contacts of the last search, each with the skin at its corner.
    kept: Vec<(u16, Contact)>,
}

impl Feet {
    pub(super) fn forget(&mut self) {
        self.seeds.clear();
        self.sides.clear();
        self.normals.clear();
        self.last = [None; ENDS];
        self.kept.clear();
    }
}

/// A corner next to the cloth.
struct Near {
    corner: usize,
    sample: usize,
    far: f32,
    normal: Vec3A,
}

impl Drape {
    /// Keeps the corners of the feet on their side of a skirt.
    pub(super) fn touch_feet(&mut self, pattern: &Pattern, part: &Part) {
        let cut = &pattern.cut;
        let guide = usize::from(part.guide);
        if !cut.skirt[guide] || !self.wool.on_body || part.samples.is_empty() {
            return;
        }
        let mut feet = std::mem::take(&mut self.feet[guide]);
        let gentle = self.wool.out * self.haste;
        // A foot can be past a place of the cloth one step after a search. When it is slow, the
        // places next to it hold the hem already, and the old push would lift it. A fast foot
        // leaps over several places, and only this push keeps the hem out of the way of the
        // shin that follows. But it ends where the hem meets the other leg.
        let ends = |&(k, contact): &(u16, Contact)| {
            let s = contact.sample as usize;
            let place = self.offsets[s] + pattern.sample_rest[s].sum(|k| self.place[k]);
            let way = self.skin.place[usize::from(k)] - place;
            let up = way.dot(contact.normal);
            let apart = cut.samples[s].apart;
            if way.length_squared() - up * up <= apart * apart {
                return Some(contact);
            }
            let slid = self.slid[usize::from(k)];
            if slid.reject_from_normalized(contact.normal).length() < LEAPS * apart {
                return None;
            }
            let own = usize::from(cut.skin.limb[usize::from(k)]);
            let push = |contact: &Contact| contact.plane - place.dot(contact.normal);
            let over = (self.contacts.iter())
                .filter(|other| {
                    let limb = usize::from(other.limb);
                    other.sample == contact.sample
                        && limb < LIMBS
                        && limb != own
                        && other.normal.dot(contact.normal) < -0.3
                })
                .map(|other| push(&contact) + push(other))
                .fold(0.0, f32::max);
            Some(Contact {
                plane: contact.plane - over,
                ..contact
            })
        };
        if self.is_quick() {
            // The step between two searches goes on with what the last one found.
            for (k, contact) in &mut feet.kept {
                let slid = self.slid[usize::from(*k)];
                contact.plane += slid.dot(contact.normal);
                contact.from = self.cloth.place[contact.sample as usize] + slid;
            }
            let meets: Vec<Contact> = (feet.kept.iter())
                .filter_map(|kept| Some(ends(kept)?.gently(gentle)))
                .collect();
            self.contacts.extend(meets);
            self.feet[guide] = feet;
            return;
        }
        feet.kept.clear();
        feet.seeds.resize(pattern.corners.len(), NONE);
        feet.sides.resize(pattern.corners.len(), 0.0);
        feet.normals.resize(pattern.corners.len(), Vec3A::ZERO);
        let mut ahead = std::mem::take(&mut self.ahead);
        let mut ready = false;
        for end in 0..ENDS {
            let own = || (pattern.corners.iter().enumerate()).filter(|(_, c)| c.1 == end);
            // Most feet are far below the garment.
            let place = |c: &(u16, usize)| self.skin.place[usize::from(c.0)];
            let some = own().next().map_or(Vec3A::splat(AWAY), |(_, c)| place(c));
            let size = (own().map(|(_, c)| place(c).distance(some))).fold(0.0, f32::max);
            if size > 1.0 || self.cloth_near(pattern, some) > size + FAR + pattern.cut.apart {
                own().for_each(|(c, _)| feet.sides[c] = 0.0);
                feet.last[end] = None;
                continue;
            }
            if !ready {
                self.look_ahead(pattern, part, &mut ahead);
                ready = true;
            }
            let near: Vec<Near> = own()
                .filter_map(|(corner, &(k, _))| {
                    let p = self.skin.place[usize::from(k)];
                    let search = ((self.clock / EVERY) as usize + corner).is_multiple_of(SEARCH);
                    let seed = &mut feet.seeds[corner];
                    let found = self.next_to(pattern, part, &ahead, seed, search, p);
                    let near = found.map(|(sample, far, normal)| Near {
                        corner,
                        sample,
                        far,
                        normal,
                    });
                    // The corner may have come to another flap.
                    let same = (near.as_ref())
                        .is_some_and(|near| near.normal.dot(feet.normals[corner]) > SAME_WAY);
                    if !same {
                        feet.sides[corner] = 0.0;
                    }
                    near
                })
                .collect();
            // The corners that meet the same cloth are all on one side of it. The two flaps
            // beside a vent can lie on different sides of a foot. The corners that have a side
            // from the last search decide for those that just came to the cloth. A foot that swings
            // fast can cut through the cloth when it is first seen. It then belongs below the
            // cloth, unless more than two thirds of its corners are on the outside.
            let known: Vec<bool> = (near.iter())
                .map(|near| feet.sides[near.corner] != 0.0)
                .collect();
            for (near, _) in near.iter().zip(&known).filter(|(_, known)| !**known) {
                let outside = near.far > OUTSIDE;
                feet.sides[near.corner] = if outside { -1.0 } else { 1.0 };
            }
            let last = feet.last[end].filter(|(.., clock)| self.clock - clock <= KEEPS);
            let sides: Vec<f32> = near
                .iter()
                .map(|own| {
                    let same = || {
                        (near.iter().zip(&known))
                            .filter(|(near, _)| near.normal.dot(own.normal) > SAME_WAY)
                    };
                    let any = same().any(|(_, known)| *known);
                    // The hem of a flap that lies on the calf is below the heel. When it swings
                    // up over the heel, the foot is no longer outside of the cloth.
                    let covered = same().any(|(near, _)| near.far < -OUTSIDE);
                    if let Some((side, normal, _)) = last
                        && !any
                        && normal.dot(own.normal) > SAME_WAY
                    {
                        return if covered { 1.0 } else { side };
                    }
                    let most: f32 = same()
                        .filter(|(_, known)| **known || !any)
                        .map(|(near, _)| match feet.sides[near.corner] {
                            side if side > 0.0 && !any => 2.0,
                            side => side,
                        })
                        .sum();
                    if most < 0.0 && !covered { -1.0 } else { 1.0 }
                })
                .collect();
            for (near, side) in near.iter().zip(sides) {
                feet.sides[near.corner] = if near.far * side > LOST { 0.0 } else { side };
                feet.normals[near.corner] = near.normal;
                if feet.sides[near.corner] != 0.0 {
                    feet.last[end] = Some((side, near.normal, self.clock));
                }
                if let Some(contact) =
                    self.touch_foot(pattern, &ahead, near, feet.sides[near.corner])
                {
                    feet.kept.push((pattern.corners[near.corner].0, contact));
                    self.contacts.push(contact.gently(gentle));
                }
            }
        }
        self.ahead = ahead;
        self.feet[guide] = feet;
    }

    /// How far the cloth is at least from a place.
    fn cloth_near(&self, pattern: &Pattern, p: Vec3A) -> f32 {
        let at = [p.x, p.y, p.z].map(f32x4::splat);
        (self.rows.iter().zip(&pattern.guide_reach))
            .map(|(row, reach)| {
                let way = std::array::from_fn(|k| row[k] - at[k]);
                dot(way, way).sqrt() - *reach
            })
            .fold(f32x4::splat(AWAY), f32x4::fast_min)
            .to_array()
            .into_iter()
            .fold(AWAY, f32::min)
    }

    /// Where the samples of a part are before the passes of this step.
    fn look_ahead(&self, pattern: &Pattern, part: &Part, ahead: &mut Field) {
        ahead.place.resize(self.cloth.place.len(), Vec3A::ZERO);
        ahead.normal.resize(self.cloth.place.len(), Vec3A::Z);
        for s in part.samples.clone() {
            ahead.place[s] = self.offsets[s] + pattern.sample_rest[s].sum(|k| self.place[k]);
            ahead.normal[s] = if part.faces {
                self.cloth.normal[s]
            } else {
                self.normal[usize::from(pattern.cut.samples[s].main)]
                    * pattern.cut.outward[usize::from(part.guide)]
            };
        }
    }

    /// The sample next to `p`, how far `p` is outside of the cloth there, and the normal of
    /// the cloth. None when `p` is far from the cloth or lies beyond its rim.
    fn next_to(
        &self,
        pattern: &Pattern,
        part: &Part,
        cloth: &Field,
        seed: &mut u16,
        search: bool,
        p: Vec3A,
    ) -> Option<(usize, f32, Vec3A)> {
        let cut = &pattern.cut;
        if p.x > 0.5 * AWAY {
            return None;
        }
        // The way from sample to sample does not lead over a vent, so all flaps are searched.
        if *seed == NONE || search {
            let far = |k: usize| cloth.place[k].distance_squared(p);
            *seed = (part.samples.clone()).min_by(|&a, &b| far(a).total_cmp(&far(b)))? as u16;
        }
        *seed = walk(&cut.sample_near, &cloth.place, *seed, p, 16);
        let k = usize::from(*seed);
        let way = p - cloth.place[k];
        let up = way.dot(cloth.normal[k]);
        let apart = cut.samples[k].apart;
        let reach = 1.55 * apart;
        if up.abs() > FAR || way.length_squared() - up * up > apart * apart {
            return None;
        }
        if cut.at_edge[k] && beyond(pattern, cloth, k, way) {
            return None;
        }
        let (far, normal) = measure(cloth, &cut.sample_patch[k], reach, p);
        (far.abs() < FAR).then_some((k, far, normal))
    }

    /// Pushes the cloth next to a corner of a foot, so that the corner stays on its side.
    fn touch_foot(
        &self,
        pattern: &Pattern,
        cloth: &Field,
        near: &Near,
        side: f32,
    ) -> Option<Contact> {
        let k = near.sample;
        let stiff = pattern.sample_free[k];
        if side == 0.0 {
            return None;
        }
        let room = pattern.cut.thickness[usize::from(pattern.cut.samples[k].guide)];
        let corner = self.skin.place[usize::from(pattern.corners[near.corner].0)];
        let hidden = (self.in_flesh(pattern, &self.skin, k, corner) - HIDDEN).max(0.0);
        let left = near.far * side + room - hidden;
        let normal = near.normal * side;
        // How much closer the two may come before the next search.
        let slid = self.slid[usize::from(pattern.corners[near.corner].0)];
        let closes = (slid - (cloth.place[k] - self.cloth.place[k])).dot(normal);
        if left < -SLACK - closes.max(0.0) * (EVERY - 1) as f32 || stiff < 0.02 {
            return None;
        }
        Some(Contact {
            normal,
            from: self.cloth.place[k] + slid,
            sample: k as u32,
            scale: (1.0 / stiff).min(4.0),
            plane: cloth.place[k].dot(normal) + left,
            grip: 0.0,
            outer: near.normal,
            yields: false,
            limb: LIMBS as u8,
            firm: true,
            eases: 0.0,
        })
    }
}

impl Pattern {
    /// Finds the corners of a foot. `limb` is its leg.
    pub(super) fn find_corners(&mut self, cut: &Cut, limb: usize) {
        /// The toes begin this far in front of the ankle, in metres.
        const TOES: f32 = 0.04;
        let place = &self.skin.place;
        let own = || {
            (0..place.len()).filter(|&k| self.skin_firm[k] && usize::from(cut.skin.limb[k]) == limb)
        };
        let line = line(&self.axes[limb - 1], |_, rest| rest);
        let Some(&ankle) = line.get(ANKLE) else {
            return;
        };
        let level = |p: Vec3A| Vec3A::new(p.x - ankle.x, p.y - ankle.y, 0.0);
        let ahead = own()
            .map(|k| level(place[k]))
            .max_by(|a, b| a.length().total_cmp(&b.length()))
            .unwrap_or(Vec3A::ZERO)
            .normalize_or_zero();
        let corners: Vec<(u16, usize)> = own()
            .filter(|&k| {
                let near = &cut.skin.near[k];
                let count = near.iter().take_while(|&&near| near != NONE).count();
                let sum: Vec3A = (near[..count].iter())
                    .map(|&near| place[usize::from(near)])
                    .sum();
                let middle = sum / count.max(1) as f32;
                (place[k] - middle).dot(self.skin.normal[k]) > CORNER
            })
            .map(|k| {
                let toes = level(place[k]).dot(ahead) > TOES;
                (k as u16, 2 * (limb - 3) + usize::from(toes))
            })
            .collect();
        self.corners.extend(corners);
    }
}

/// Whether a way from the sample `k` leads out over the rim of the cloth.
fn beyond(pattern: &Pattern, cloth: &Field, k: usize, way: Vec3A) -> bool {
    let (mut inner, mut count) = (Vec3A::ZERO, 0.0);
    for &near in (pattern.cut.sample_near[k].iter()).take_while(|&&near| near != NONE) {
        inner += cloth.place[usize::from(near)] - cloth.place[k];
        count += 1.0;
    }
    let normal = cloth.normal[k];
    let inner = inner / f32::max(count, 1.0);
    let inner = inner - normal * normal.dot(inner);
    let side = way - normal * normal.dot(way);
    -side.dot(inner) > 0.3 * pattern.cut.samples[k].apart * inner.length()
}
