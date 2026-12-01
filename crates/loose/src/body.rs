//! The character's body as the loose points meet it. It is the 14 ragdoll
//! capsules of `ragdoll::Template::fit`, posed every frame from the
//! animated skeleton, with a backstop on the trunk and a floor.
//!
//! Many garment vertices start inside a capsule in the rest pose. Most of
//! them are where a robe is tied to the body at the back and the lower
//! back. Each point therefore gets its own radius for each capsule it
//! meets. It is the capsule's radius plus the garment's thickness, or the
//! point's rest distance from the capsule's axis less 0.5 cm, whichever is
//! smaller. A point that starts inside a capsule then stays where it
//! started, and is never thrown out on the first frame.

use glam::Vec3;
use ragdoll::{Group, Solid, Template, closest_on_segment};

use crate::Frame;

/// A capsule: the segment between its two ends, and its radius.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Capsule {
    pub(crate) ends: [Vec3; 2],
    pub(crate) radius: f32,
}

/// One capsule that a point or a bone meets, and how far from the
/// capsule's axis it keeps.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Contact {
    /// The capsule's index in the body's parts.
    pub(crate) capsule: usize,
    pub(crate) radius: f32,
    /// The radius kept from the ragdoll's capsule, without the part's fit
    /// to the body as it is drawn (`Body::fit`). The fit beyond it holds
    /// only as far out as the point's skinned place lies (`Contact::now`).
    pub(crate) bare: f32,
}

impl Contact {
    /// The radius kept from `capsule` while the point's skinned place is
    /// `target`. The original skin lays a KOTOR 1 robe closer to the shins
    /// than their armour as the legs move. Held to the fit there, the robe
    /// fought its skinned place and never kept still.
    pub(crate) fn now(&self, capsule: &Capsule, target: Vec3) -> f32 {
        if self.radius <= self.bare {
            return self.radius;
        }
        let [a, b] = capsule.ends;
        let skinned = target.distance(closest_on_segment(target, a, b)) - INSIDE_MARGIN;
        self.radius.min(skinned).max(self.bare)
    }
}

/// What each point collides with.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Collision {
    pub(crate) contacts: Vec<Vec<Contact>>,
    /// A trunk capsule (pelvis, belly or chest) that keeps each point on
    /// its own side of the body. A point found more than half the radius
    /// deep in it, on the far side of its axis from the point's target, is
    /// put back on the target's side. It is not pushed out through the far
    /// side. A fast move that took a point into the body therefore never
    /// leaves it behind the body. A point that goes around the outside of
    /// the body is never held back. A cape does that when the body hangs
    /// upside down.
    pub(crate) backstops: Vec<Option<Contact>>,
    /// The capsules that the bone from each point's parent to the point
    /// meets. Without them, two points can stay outside a leg while the
    /// bone between them cuts through it.
    pub(crate) segments: Vec<Vec<Contact>>,
}

/// One capsule of the body, on its node.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Part {
    pub(crate) node: usize,
    /// The capsule's ends in its node's frame.
    pub(crate) ends: [Vec3; 2],
    pub(crate) radius: f32,
    /// The radius that takes in the limb as it is drawn, which a cape keeps
    /// off (`Body::cover`). It is never less than `radius`.
    pub(crate) drawn: f32,
    /// The radius at each end that takes in the body as it is drawn
    /// (`Body::fit`), which a garment keeps off. Between the ends it runs
    /// straight from one to the other. It is never less than `radius`.
    pub(crate) fitted: [f32; 2],
    pub(crate) parent: Option<usize>,
    /// The pelvis, the belly and the chest.
    pub(crate) trunk: bool,
    /// The ragdoll part's name, for the trace's log.
    pub(crate) name: &'static str,
    /// A thigh, a shin or a foot.
    pub(crate) leg: bool,
    /// The head.
    pub(crate) head: bool,
    /// A hand as it is drawn, which only capes meet (`Body::hand`).
    pub(crate) cape_only: bool,
}

/// The body's capsules, each fixed to a node of the skeleton.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Body {
    pub(crate) parts: Vec<Part>,
}

/// How much longer the head is made at the top than the ragdoll's
/// (metres). The ragdoll's head starts at the neck and reaches the eyes,
/// and a robe's skirt thrown over the head in a flip went through the
/// skull above them.
const CROWN: f32 = 0.12;
/// The fewest points a part is refitted around (`Body::wrap`).
const WRAP_LEAST: usize = 8;
/// The largest radius of a refitted part (metres).
const WRAP_MOST: f32 = 0.10;
/// The most that `Body::fit` grows a part's radius at each end (metres).
const FIT_MOST: f32 = 0.06;

/// How much less than its rest distance from a capsule's axis a point
/// keeps, when it starts closer than the capsule's radius (metres).
pub(crate) const INSIDE_MARGIN: f32 = 0.005;
/// A contact with a smaller radius than this keeps nothing out.
pub(crate) const SMALLEST: f32 = 0.002;

impl Body {
    /// The capsules of a fitted ragdoll. Parts that are boxes (a droid's
    /// plates) are left out.
    pub fn new(template: &Template) -> Body {
        let mut index_of = vec![None; template.parts.len()];
        let mut parts = Vec::new();
        for (index, part) in template.parts.iter().enumerate() {
            let Solid::Capsule { ends, radius } = part.solid else {
                continue;
            };
            index_of[index] = Some(parts.len());
            parts.push(Part {
                node: part.node,
                ends,
                radius,
                drawn: radius,
                fitted: [radius; 2],
                parent: part.parent.and_then(|parent| index_of[parent]),
                trunk: part.group == Group::Core,
                name: part.name,
                leg: matches!(part.group, Group::LegLeft | Group::LegRight),
                head: part.group == Group::Head,
                cape_only: false,
            });
        }
        for part in parts.iter_mut().filter(|part| part.head) {
            let [a, b] = part.ends;
            part.ends[1] = b + (b - a).normalize_or_zero() * CROWN;
        }
        Body { parts }
    }

    /// The capsules of the legs (the thighs, the shins and the feet): each
    /// one's node, its ends in the node's frame, and its radius.
    pub fn legs(&self) -> impl Iterator<Item = (usize, [Vec3; 2], f32)> + '_ {
        (self.parts.iter())
            .filter(|part| part.leg)
            .map(|part| (part.node, part.ends, part.radius))
    }

    /// Every capsule of the body, the legs first, in the order of `legs`:
    /// each one's node, its ends in the node's frame, and its radius.
    pub fn capsules(&self) -> impl Iterator<Item = (usize, [Vec3; 2], f32)> + '_ {
        let leg = self.parts.iter().filter(|part| part.leg);
        let rest = self.parts.iter().filter(|part| !part.leg);
        leg.chain(rest)
            .map(|part| (part.node, part.ends, part.radius))
    }

    /// Each foot's part and node: the leg parts with no leg part below them.
    pub fn feet(&self) -> Vec<(usize, usize)> {
        (0..self.parts.len())
            .filter(|&part| {
                self.parts[part].leg
                    && !(self.parts.iter()).any(|other| other.leg && other.parent == Some(part))
            })
            .map(|part| (part, self.parts[part].node))
            .collect()
    }

    /// Whether part `part` is a shin or a foot: a leg part that hangs from
    /// another leg part.
    pub(crate) fn lower_leg(&self, part: usize) -> bool {
        let leg = |part: usize| self.parts.get(part).is_some_and(|p| p.leg);
        leg(part) && self.parts[part].parent.is_some_and(leg)
    }

    /// Part `part` refitted around `points`, in its node's frame, along its
    /// own axis. The axis moves to pass through the points' middle, the
    /// ends reach the points' farthest extent along it, and the radius
    /// takes in every point, up to `WRAP_MOST`. A ragdoll's foot
    /// runs from the ankle joint over the toes, with a radius of at most
    /// 5 cm, while a boot lies mostly below the ankle and is deeper than
    /// that. A robe that lies against the ragdoll's foot lets the sole and
    /// the heel of a boot kicked up behind show through its back.
    pub fn wrap(&mut self, part: usize, points: &[Vec3]) {
        let Some(part) = self.parts.get_mut(part) else {
            return;
        };
        let [a, b] = part.ends;
        let Some(way) = (b - a).try_normalize() else {
            return;
        };
        if points.len() < WRAP_LEAST {
            return;
        }
        let middle = points.iter().sum::<Vec3>() / points.len() as f32;
        let along = |p: Vec3| (p - middle).dot(way);
        let radius = (points.iter())
            .map(|&p| (p - middle - way * along(p)).length())
            .fold(0.0, f32::max)
            .min(WRAP_MOST);
        let (low, high) = (points.iter())
            .map(|&p| along(p))
            .fold((f32::MAX, f32::MIN), |(l, h), t| (l.min(t), h.max(t)));
        let (low, high) = if high - low > 2.0 * radius {
            (low + radius, high - radius)
        } else {
            let mid = (low + high) / 2.0;
            (mid, mid)
        };
        part.ends = [middle + way * low, middle + way * high];
        part.radius = radius;
        part.drawn = radius;
        part.fitted = [radius; 2];
    }

    /// Part `part`'s radius at each end (`Part::fitted`) grown to take in
    /// `points`, the body's vertices that it stands in for, in its node's
    /// frame. The two radii are the smallest whose straight run between the
    /// ends takes in every point beside the axis, up to `FIT_MOST` more
    /// than the ragdoll's radius. The ragdoll's capsules are fitted inside
    /// the flesh. A robe resting on them let a knee pad or an armour plate
    /// come through it, while the cloth around stayed on top. Points beyond
    /// the ends are left out, since the next part stands in for them.
    pub fn fit(&mut self, part: usize, points: &[Vec3]) {
        let grows = self.fitted_ends(part);
        let Some(part) = self.parts.get_mut(part) else {
            return;
        };
        let [a, b] = part.ends;
        let ab = b - a;
        let length = ab.length_squared();
        if length < 1e-12 || points.len() < WRAP_LEAST {
            return;
        }
        let beside: Vec<(f32, f32)> = (points.iter())
            .filter_map(|&p| {
                let share = (p - a).dot(ab) / length;
                (0.0..=1.0)
                    .contains(&share)
                    .then(|| (share, p.distance(a + ab * share)))
            })
            .collect();
        let least = part.fitted;
        let most = [0, 1].map(|end| match grows[end] {
            true => least[end] + FIT_MOST,
            false => least[end],
        });
        // The far end's radius that the near end's radius `near` needs.
        let far = |near: f32| {
            (beside.iter())
                .filter(|&&(share, _)| share > 1e-3)
                .map(|&(share, d)| (d - near * (1.0 - share)) / share)
                .fold(least[1], f32::max)
        };
        let start = (beside.iter())
            .filter(|&&(share, _)| share <= 1e-3)
            .map(|&(_, d)| d)
            .fold(least[0], f32::max);
        // The sum of the radii is convex in the near one, so the least sum
        // is found by narrowing the range in thirds.
        let (mut low, mut high) = (start, most[0].max(start));
        for _ in 0..60 {
            let (m1, m2) = (low + (high - low) / 3.0, high - (high - low) / 3.0);
            match m1 + far(m1) <= m2 + far(m2) {
                true => high = m2,
                false => low = m1,
            }
        }
        let near = (low + high) / 2.0;
        part.fitted = [near.min(most[0]), far(near).min(most[1])];
    }

    /// Part `part`'s radius at the share `share` of the way along its axis
    /// (`Part::fitted`).
    pub(crate) fn radius_at(&self, part: usize, share: f32) -> f32 {
        let [near, far] = self.parts[part].fitted;
        near + (far - near) * share.clamp(0.0, 1.0)
    }

    /// Each arm's parts and their nodes: the parts that are neither the
    /// trunk, the head nor a leg, nor a hand added by `Body::hand`.
    pub fn arms(&self) -> Vec<(usize, usize)> {
        (self.parts.iter().enumerate())
            .filter(|(_, part)| !part.trunk && !part.head && !part.leg && !part.cape_only)
            .map(|(index, part)| (index, part.node))
            .collect()
    }

    /// A part for the hand on node `node` that hangs from the arm's part
    /// `arm`, wrapped around `points` along `way`, both in the node's frame
    /// (`Body::wrap`). Only capes meet it. The forearm's part stops at the
    /// wrist, and a cape thrown over a raised arm went through the hand.
    /// Lengthening the forearm instead pushed a robe's skirt off the
    /// hands that hang beside it, and left the legs bare.
    pub fn hand(&mut self, arm: usize, node: usize, way: Vec3, points: &[Vec3]) {
        let Some(way) = way.try_normalize() else {
            return;
        };
        if points.len() < WRAP_LEAST || arm >= self.parts.len() {
            return;
        }
        self.parts.push(Part {
            node,
            ends: [Vec3::ZERO, way],
            radius: 0.0,
            drawn: 0.0,
            fitted: [0.0; 2],
            parent: Some(arm),
            trunk: false,
            name: "hand",
            leg: false,
            head: false,
            cape_only: true,
        });
        self.wrap(self.parts.len() - 1, points);
    }

    /// Part `part`'s drawn radius (`Part::drawn`) grown out to the farthest
    /// of `points` from its axis, in its node's frame, up to `WRAP_MOST`. A
    /// ragdoll's arm is fitted inside the flesh, while a cape thrown over a
    /// shoulder must pass around the sleeve that is drawn. Points beyond
    /// the part's ends are left out, so that a shoulder pad or a cuff does
    /// not widen the whole arm.
    pub fn cover(&mut self, part: usize, points: &[Vec3]) {
        let Some(part) = self.parts.get_mut(part) else {
            return;
        };
        if points.len() < WRAP_LEAST {
            return;
        }
        let [a, b] = part.ends;
        let ab = b - a;
        let between =
            |p: Vec3| (0.0..=1.0).contains(&((p - a).dot(ab) / ab.length_squared().max(1e-12)));
        part.drawn = (points.iter())
            .filter(|&&p| between(p))
            .map(|&p| p.distance(closest_on_segment(p, a, b)))
            .fold(part.drawn, f32::max)
            .min(part.drawn.max(WRAP_MOST));
    }

    /// How many parts the body has.
    pub fn parts(&self) -> usize {
        self.parts.len()
    }

    /// Which ends of part `part` `Body::fit` grows: both ends of a thigh
    /// and the knee end of a shin. The hem of a robe hangs around the
    /// ankle and slides past the boot as the leg moves. A shin grown to
    /// take in a KOTOR 1 boot's cuff held the hem out like a bell, so the
    /// legs showed under it and it never kept still.
    pub fn fitted_ends(&self, part: usize) -> [bool; 2] {
        let Some(p) = self.parts.get(part) else {
            return [false; 2];
        };
        let foot = self.feet().iter().any(|&(f, _)| f == part);
        match (p.leg && !foot, self.lower_leg(part)) {
            (true, false) => [true, true],
            (true, true) => [true, false],
            (false, _) => [false, false],
        }
    }

    /// Part `part`'s ends in its node's frame.
    pub fn ends_of(&self, part: usize) -> [Vec3; 2] {
        self.parts[part].ends
    }

    /// The node that part `part` is fixed to.
    pub fn node_of(&self, part: usize) -> usize {
        self.parts[part].node
    }

    /// The part that owns node `node`: the part of the nearest node at or
    /// above it.
    pub fn part_of(&self, parents: &[Option<usize>], node: usize) -> Option<usize> {
        let mut at = node;
        loop {
            if let Some(part) = self.parts.iter().position(|part| part.node == at) {
                return Some(part);
            }
            at = (*parents.get(at)?)?;
        }
    }

    /// The capsules where the skeleton's `frames` put their nodes.
    pub(crate) fn pose(&self, frames: impl Fn(usize) -> Frame, posed: &mut Vec<Capsule>) {
        posed.clear();
        posed.extend(self.parts.iter().map(|part| {
            let frame = frames(part.node);
            Capsule {
                ends: part.ends.map(|end| frame.point(end)),
                radius: part.radius,
            }
        }));
    }
}

/// A point as the collision sees it: its rest place, its parent's rest
/// place, whether it is pinned, and the garment's thickness around it.
pub(crate) struct Resting {
    pub(crate) thickness: f32,
    pub(crate) at: Vec3,
    pub(crate) parent_at: Option<Vec3>,
    pub(crate) pinned: bool,
    /// Part of a cape, which keeps off the limbs as they are drawn
    /// (`Part::drawn`).
    pub(crate) cape: bool,
}

/// What each point meets: every part of the body. `rest` is the capsules in
/// the rest pose. With only the parts near the robe's waist, a skirt thrown
/// over the head in a flip passed through it.
pub(crate) fn contacts(points: &[Resting], body: &Body, rest: &[Capsule]) -> Collision {
    let mut collision = Collision::default();
    for resting in points {
        let candidates: Vec<usize> = (0..body.parts.len())
            .filter(|&part| resting.cape || !body.parts[part].cape_only)
            .collect();
        let thick = resting.thickness;
        let from_axis = |capsule: usize, at: Vec3| {
            let [a, b] = rest[capsule].ends;
            at.distance(closest_on_segment(at, a, b))
        };
        let radius = |capsule: usize, at: Vec3| {
            let fitted = body.radius_at(capsule, axis_share(at, &rest[capsule]));
            match resting.cape {
                true => body.parts[capsule].drawn.max(fitted),
                false => fitted,
            }
        };
        let bare = |capsule: usize| match resting.cape {
            true => body.parts[capsule].drawn,
            false => rest[capsule].radius,
        };
        let keep = |capsule: usize, on: Vec3, from_axis: f32| Contact {
            capsule,
            radius: (radius(capsule, on) + thick).min(from_axis - INSIDE_MARGIN),
            bare: (bare(capsule) + thick).min(from_axis - INSIDE_MARGIN),
        };
        let surface = |capsule: usize| from_axis(capsule, resting.at) - rest[capsule].radius;
        let useful = |contact: &Contact| contact.radius > SMALLEST;
        let (contacts, segments, backstop) = if resting.pinned {
            (Vec::new(), Vec::new(), None)
        } else {
            let contacts = candidates
                .iter()
                .map(|&capsule| keep(capsule, resting.at, from_axis(capsule, resting.at)))
                .filter(useful)
                .collect();
            let segments = resting.parent_at.map_or(Vec::new(), |parent| {
                candidates
                    .iter()
                    .map(|&capsule| {
                        let [a, b] = rest[capsule].ends;
                        let (_, on_bone, on_axis) = closest_between((parent, resting.at), (a, b));
                        keep(capsule, on_axis, on_bone.distance(on_axis))
                    })
                    .filter(useful)
                    .collect()
            });
            let backstop = (0..body.parts.len())
                .filter(|&part| body.parts[part].trunk)
                .min_by(|&a, &b| surface(a).total_cmp(&surface(b)))
                .map(|capsule| keep(capsule, resting.at, from_axis(capsule, resting.at)))
                .filter(useful);
            (contacts, segments, backstop)
        };
        collision.contacts.push(contacts);
        collision.segments.push(segments);
        collision.backstops.push(backstop);
    }
    collision
}

/// The closest points of the segments `p` and `q`: the share of the way
/// along `p` of its closest point, then the two points.
pub(crate) fn closest_between((p0, p1): (Vec3, Vec3), (q0, q1): (Vec3, Vec3)) -> (f32, Vec3, Vec3) {
    const TINY: f32 = 1e-12;
    let (dp, dq, r) = (p1 - p0, q1 - q0, p0 - q0);
    let (a, e, f) = (dp.length_squared(), dq.length_squared(), dq.dot(r));
    let (s, t) = if a <= TINY && e <= TINY {
        (0.0, 0.0)
    } else if a <= TINY {
        (0.0, (f / e).clamp(0.0, 1.0))
    } else {
        let c = dp.dot(r);
        if e <= TINY {
            ((-c / a).clamp(0.0, 1.0), 0.0)
        } else {
            let b = dp.dot(dq);
            let denominator = a * e - b * b;
            let s = if denominator > TINY {
                ((b * f - c * e) / denominator).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let t = (b * s + f) / e;
            if t < 0.0 {
                ((-c / a).clamp(0.0, 1.0), 0.0)
            } else if t > 1.0 {
                (((b - c) / a).clamp(0.0, 1.0), 1.0)
            } else {
                (s, t)
            }
        }
    };
    (s, p0 + dp * s, q0 + dq * t)
}

/// What pushed a point out of the body in a substep: a capsule, or the
/// floor when `capsule` is `None`, the way out, and the share of the way
/// along the capsule's axis where the point left it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Touched {
    pub(crate) capsule: Option<usize>,
    pub(crate) normal: Vec3,
    pub(crate) along: f32,
}

impl Touched {
    /// A point now at `at` that capsule `index`, posed as `capsule`, pushed
    /// out.
    pub(crate) fn capsule(index: usize, capsule: &Capsule, at: Vec3) -> Option<Touched> {
        let [a, b] = capsule.ends;
        let normal = (at - closest_on_segment(at, a, b)).try_normalize()?;
        Some(Touched {
            capsule: Some(index),
            normal,
            along: axis_share(at, capsule),
        })
    }

    pub(crate) fn floor(up: Vec3) -> Touched {
        Touched {
            capsule: None,
            normal: up,
            along: 0.0,
        }
    }
}

impl Touched {
    /// How far the surface that pushed a point moved in the substep. It is
    /// measured as the point's own move is, against the world for the
    /// share `inertia` of the anchor's movement `felt` that the point
    /// feels. The anchor moved by `delta`. A capsule's place is taken at
    /// the point's share of its axis at the start and the end of the
    /// substep (`was` and `now`). The floor stays still in the world, and
    /// `at` is where the point met it.
    ///
    /// Measured in the anchor's space instead, a capsule that the body
    /// carries upward keeps a point on it from leaving it, and a robe
    /// cannot lift as the body slows at the top of a jump.
    pub(crate) fn surface_moved(
        &self,
        (was, now): (&[Capsule], &[Capsule]),
        (delta, felt, inertia): (Frame, Frame, f32),
        at: Vec3,
    ) -> Vec3 {
        let carried = |p: Vec3| p + (felt.point(p) - p) * inertia;
        let Some(index) = self.capsule else {
            return delta.point(at) - carried(at);
        };
        let (Some(was), Some(now)) = (was.get(index), now.get(index)) else {
            return Vec3::ZERO;
        };
        let on = |c: &Capsule| c.ends[0].lerp(c.ends[1], self.along);
        on(now) - carried(on(was))
    }
}

pub(crate) fn axis_share(p: Vec3, capsule: &Capsule) -> f32 {
    let [a, b] = capsule.ends;
    let ab = b - a;
    ((p - a).dot(ab) / ab.length_squared().max(1e-12)).clamp(0.0, 1.0)
}

/// A point's place in the substep before, `previous`, after a contact
/// pushed it `depth` along `normal` to `now`, while the surface it touched
/// moved by `surface`. The point keeps none of its speed out of the
/// surface beyond the surface's own. A push of 15 cm in one substep at
/// 240 a second would otherwise leave it a false speed of 36 m/s. Its speed
/// along the surface, against the surface's, loses at most `friction` times
/// the depth in the substep, so the friction does not hang on the rate of
/// the substeps (Macklin and others, "Unified Particle Physics for
/// Real-Time Applications", 2014). A moving leg therefore carries the
/// cloth that rests on it instead of braking it.
pub(crate) fn respond(
    (previous, now): (Vec3, Vec3),
    (normal, depth, surface): (Vec3, f32, Vec3),
    friction: f32,
) -> Vec3 {
    let relative = now - previous - surface;
    let out = relative.dot(normal);
    let mut previous = previous;
    if out > 0.0 {
        previous += normal * out;
    }
    let sliding = relative - normal * out;
    let length = sliding.length();
    if length > 1e-9 {
        previous += sliding * ((friction * depth).min(length) / length);
    }
    previous
}
