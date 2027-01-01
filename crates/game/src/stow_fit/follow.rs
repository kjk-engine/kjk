//! A weapon on the back that follows the body under it (`Follow`).
//!
//! The weapon hangs on the upper back. The hips of a person who stands at ease
//! move by up to 8 cm against the upper back, and more when the person kneels.
//! A long blade that kept its place on the upper back would sink into the hips.
//! So the weapon starts from the place where it was laid in the rest pose
//! (`super::Rests::laid`). In each frame it then rests on two points of the
//! clothes as they are posed now, as a strap would pull it against the back. The
//! strap pulls at the middle of the part that lies over the body, because the
//! upper end of a rifle or a sword reaches above the shoulder.
//!
//! The hilts on the belt have a way of their own (`super::StandOff`).

use bevy::prelude::*;

use super::SUNK_BY;
use super::clothes::ClothesMount;

/// How far the lower end may turn toward the body and away from it, in degrees.
const TURN: (f32, f32) = (-12.0, 25.0);

/// How far the weapon may move in and out from its laid place, in metres.
const SHIFT: (f32, f32) = (-0.06, 0.20);

/// The strap pulls at these places, in metres from the middle of the part that
/// lies over the body. The weapon takes the mean of the turns that they ask for.
/// With one place alone it would turn at once when a point of the clothes passes
/// that middle.
const PULLS: [f32; 5] = [-0.12, -0.06, 0.0, 0.06, 0.12];

/// How many halvings find a turn: 14 find it to 0.003 degrees.
const TURN_HALVINGS: usize = 14;

/// The points of the clothes that lie up to this far beside the weapon count
/// too, because the hips also move sideways, in metres. A point must stand out
/// by as much more as it lies beside the weapon.
const BESIDE: f32 = 0.08;

/// The strap holds the weapon against the trunk. Clothes farther below the
/// weapon's node than this do not count for the middle of the part that lies
/// over the body, in metres.
const TRUNK: f32 = 0.60;

/// The height of a slice of the weapon, in metres.
const SLICE: f32 = 0.02;

/// The side of a weapon that faces the body, in slices along the map's up.
#[derive(Debug, Clone, PartialEq)]
struct Underside {
    /// The height of the lowest slice.
    low: f32,
    /// For each slice how far the weapon reaches across, and how far out its
    /// nearest point to the body lies.
    slices: Vec<[f32; 3]>,
}

impl Underside {
    fn new(points: &[Vec3], (out, across): (Vec3, Vec3)) -> Option<Self> {
        let heights = || points.iter().map(|point| point.z);
        let (low, high) = (heights().reduce(f32::min)?, heights().reduce(f32::max)?);
        let count = ((high - low) / SLICE).floor() as usize + 1;
        let mut slices: Vec<Option<[f32; 3]>> = vec![None; count];
        for point in points {
            let (beside, height) = (point.dot(across), point.dot(out));
            let at = (((point.z - low) / SLICE) as usize).min(count - 1);
            let slice = slices[at].get_or_insert([beside, beside, height]);
            *slice = [
                slice[0].min(beside),
                slice[1].max(beside),
                slice[2].min(height),
            ];
        }
        // A slice without a point lies between its neighbours.
        let known: Vec<(usize, [f32; 3])> = (slices.iter().enumerate())
            .filter_map(|(at, slice)| Some((at, (*slice)?)))
            .collect();
        let slices = (0..count).map(|at| {
            let next = known.partition_point(|(other, _)| *other < at);
            let (upper, last) = known[next.min(known.len() - 1)];
            let (lower, first) = known[next.saturating_sub(1)];
            let share = (at as f32 - lower as f32) / (upper as f32 - lower as f32).max(1.0);
            std::array::from_fn(|n| first[n] + (last[n] - first[n]) * share.clamp(0.0, 1.0))
        });
        Some(Self {
            low,
            slices: slices.collect(),
        })
    }

    /// The weapon at the height `z`: how far it reaches across, and how far out
    /// its side to the body lies. None above and below the weapon.
    fn at(&self, z: f32) -> Option<[f32; 3]> {
        let at = (z - self.low) / SLICE - 0.5;
        if at < -0.5 || at > self.slices.len() as f32 - 0.5 {
            return None;
        }
        let at = at.clamp(0.0, (self.slices.len() - 1) as f32);
        let (first, share) = (self.slices[at as usize], at.fract());
        let next = self.slices[(at as usize + 1).min(self.slices.len() - 1)];
        Some(std::array::from_fn(|n| {
            first[n] + (next[n] - first[n]) * share
        }))
    }

    /// How far a point of the clothes stands out over the side of the weapon that
    /// faces the body. A point beside the weapon or below its end counts for less.
    fn over(&self, point: Vec3, (out, across): (Vec3, Vec3)) -> Option<f32> {
        let [left, right, height] = self.at(point.z.max(self.low))?;
        let beside = point.dot(across);
        let beside = (left - beside).max(beside - right).max(0.0);
        let apart = beside.hypot((self.low - point.z).max(0.0));
        (apart <= BESIDE).then(|| point.dot(out) - apart - height)
    }
}

/// How one weapon on the back follows the clothes under it.
#[derive(Debug, Clone)]
pub struct Follow {
    mount: ClothesMount,
    /// The laid place in the space of the map.
    laid: Transform,
    under: Underside,
    /// The middle of the part that lies over the body, on the side that faces it.
    /// The weapon turns about it.
    middle: Vec3,
    /// The points of the clothes that can come to lie under the weapon, by their
    /// place in `Clothes::points`.
    near: Vec<u16>,
}

impl Follow {
    /// `laid` is the place under the weapon's node that `Rests::laid` gave, and
    /// `outline` the outermost points of the weapon in its own space.
    pub fn new(mount: ClothesMount, laid: Transform, outline: &[Vec3]) -> Option<Self> {
        let clothes = mount.clothes;
        let ways = (clothes.out, clothes.across);
        let laid = Transform::from_matrix(clothes.into * laid.to_matrix());
        let points: Vec<Vec3> = (outline.iter())
            .map(|point| laid.transform_point(*point))
            .collect();
        let under = Underside::new(&points, ways)?;
        let covered = (clothes.points.iter())
            .filter(|(at, _)| at.z > -TRUNK && under.over(*at, ways).is_some())
            .map(|(at, _)| at.z);
        let ends = covered.fold(None, |ends: Option<(f32, f32)>, z| {
            let (low, high) = ends.unwrap_or((z, z));
            Some((low.min(z), high.max(z)))
        });
        let middle = ends.map(|(low, high)| (low + high) / 2.0)?;
        let middle = Vec3::Z * middle + clothes.out * under.at(middle)?[2];
        // A point beside the weapon can come to lie under it. One that is farther
        // away does not.
        let near = (clothes.points.iter().enumerate())
            .filter(|(_, (at, _))| {
                let [left, right, _] = under.at(at.z.max(under.low)).unwrap_or([0.0; 3]);
                let beside = at.dot(clothes.across);
                beside > left - 2.0 * BESIDE && beside < right + 2.0 * BESIDE
            })
            .map(|(at, _)| at as u16)
            .collect();
        Some(Self {
            mount,
            laid,
            under,
            middle,
            near,
        })
    }

    /// The place of the weapon under its node, with the body posed as `local`
    /// says. `local` gives the place under its parent for a node, by its entity
    /// and its number in the model. None when a node is gone.
    pub fn place(&self, local: impl Fn(Entity, usize) -> Option<Transform>) -> Option<Transform> {
        let clothes = self.mount.clothes;
        let ways = (clothes.out, clothes.across);
        // Where the points of the clothes are now: how far below the middle, and
        // how far out over the laid weapon.
        let points: Vec<(f32, f32)> = (self.mount.posed(&self.near, local)?)
            .filter_map(|point| {
                let over = self.under.over(point, ways)? - SUNK_BY;
                Some((self.middle.z - point.z, over))
            })
            .collect();
        let slope = PULLS
            .map(|pull| rests_at(&points, pull))
            .iter()
            .sum::<f32>();
        let slope = slope / PULLS.len() as f32;
        let shift = (points.iter())
            .map(|(below, over)| over - below * slope)
            .reduce(f32::max)?
            .clamp(SHIFT.0, SHIFT.1);
        let axis = Vec3::Z.cross(clothes.out).normalize_or_zero();
        let mut turned = self.laid;
        turned.rotate_around(self.middle, Quat::from_axis_angle(axis, -slope.atan()));
        turned.translation += clothes.out * shift;
        let place = Transform::from_matrix(clothes.into.inverse() * turned.to_matrix());
        Some(Transform {
            scale: self.laid.scale,
            ..place
        })
    }
}

/// The slope of a straight weapon that is pulled against `points` at `pull`
/// metres below `Follow::middle`: how far out it goes for each metre down. Each
/// point says how far below the middle it lies and how far out. The weapon comes as
/// near to the body at `pull` as the points let it, so it rests on one point
/// above that place and one below.
fn rests_at(points: &[(f32, f32)], pull: f32) -> f32 {
    let [mut low, mut high] = [TURN.0, TURN.1].map(|degrees| degrees.to_radians().tan());
    for _ in 0..TURN_HALVINGS {
        let slope = (low + high) / 2.0;
        // The point that holds the weapon off at this slope.
        let holds = (points.iter())
            .map(|(below, over)| (below - pull, over - (below - pull) * slope))
            .max_by(|a, b| a.1.total_cmp(&b.1));
        match holds {
            Some((below, _)) if below > 0.0 => low = slope,
            _ => high = slope,
        }
    }
    (low + high) / 2.0
}

/// A flat back of which the upper part moves with one node and the hips with
/// another, and a box that lies on it. The hips move out and in by 5 cm, and the
/// box must then rest on their upper edge. When the hips move in, the lowest of the
/// strap's places has nothing under it, and the box leans in a little.
#[cfg(feature = "probes")]
pub(super) fn follows_the_hips() -> Result<String, String> {
    use super::BACK_PART;
    use loose_wear::hilt::clothes::Clothes;

    use crate::hilt_stow::Bound;

    const HIPS: usize = 2;
    let nothing = (0, 0.0, Vec3::ZERO);
    let points: Vec<(Vec3, Bound)> = (-10..=10)
        .flat_map(|x| (-18..=24).map(move |z| (x as f32 * 0.02, z as f32 * 0.02 + 0.01)))
        .map(|(x, z)| {
            let at = Vec3::new(x, -0.10, z);
            let node = if z < 0.0 { HIPS } else { 1 };
            let by = [(node, 1.0, at), nothing, nothing, nothing];
            (at, Bound { by })
        })
        .collect();
    let same = Mat4::IDENTITY;
    let clothes = Clothes::new(
        &[None, Some(0), Some(0)],
        &points,
        1,
        (same, same),
        BACK_PART,
    )
    .ok_or("no back was made")?;
    let mount = ClothesMount::of(Box::leak(Box::new(clothes)), &[Entity::PLACEHOLDER; 3])
        .ok_or("the back has no nodes")?;
    let outline: Vec<Vec3> = (-35..=35)
        .flat_map(|z| [-0.02, 0.02].map(|x| (x, z as f32 * 0.01)))
        .flat_map(|(x, z)| [-0.02, 0.02].map(|y| Vec3::new(x, y, z)))
        .collect();
    let laid = Transform::from_xyz(0.0, -0.12 + SUNK_BY, 0.10);
    let follow = Follow::new(mount, laid, &outline).ok_or("the box does not lie on the back")?;
    // How far the side toward the body stands off the back at the hips' upper
    // edge, and how far the upper end moved.
    let with_hips = |out: f32| {
        let hips = Transform::from_xyz(0.0, -out, 0.0);
        let place = follow.place(|_, node| {
            Some(if node == HIPS {
                hips
            } else {
                Transform::IDENTITY
            })
        })?;
        let [top, low] = [0.35, -0.10].map(|z| place.transform_point(Vec3::new(0.0, 0.02, z)));
        let moved = top.distance(laid.transform_point(Vec3::new(0.0, 0.02, 0.35)));
        Some((-low.y - (0.10 + out), moved))
    };
    let (rest, out, inward) = (with_hips(0.0), with_hips(0.05), with_hips(-0.05));
    crate::probe_kit::check(
        rest.is_some_and(|(gap, moved)| gap.abs() < 0.003 && moved < 0.001)
            && out.is_some_and(|(gap, moved)| (-0.006..0.012).contains(&gap) && moved < 0.05)
            && inward.is_some_and(|(_, moved)| moved < 0.025),
        format!(
            "gap at the hips and way of the upper end in metres, \
             at rest {rest:?}, hips 5 cm out {out:?}, 5 cm in {inward:?}"
        ),
    )
}
