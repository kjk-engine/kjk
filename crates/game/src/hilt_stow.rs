//! How a holstered lightsaber hangs from its belt loop on the hip. This is
//! the view alone: nothing here reaches the sim.
//!
//! - **The hilt's shape** (`HiltStowShape`) is measured once from the hilt
//!   model as the player sees it, after its blade planes are gone and after
//!   a Jedi Academy hilt took its place. A hilt's blade runs up its model's
//!   +Z. Hung on the belt, its −Z end is the upper end and its +Z end is
//!   the lower one.
//! - **Distances to the body.** `closest_between_tapered` measures how far
//!   a hilt's axis is from a tapered capsule (two spheres of different
//!   sizes and the cone that joins them), the shape the hips, thighs and
//!   shins are fitted with.
//! - **The body** (`HipRig`) is measured once per body model in its rest
//!   pose: where each side's belt loop is, and the capsules of its hips,
//!   thighs and shins. They are fitted to the outer 98% of the vertices,
//!   not to the 65% a ragdoll's capsules hold, so that a hilt resting on
//!   them stays outside the skin and outside a K1 robe's skirt. A TSL
//!   robe's coat or skirt, which has bones of its own, is left out: the
//!   hilt hangs under it.
//! - **The resting pose** (`hang::rest_pose`) is worked out each frame from
//!   the posed body: the hilt leans back and out as its kind does, and
//!   turns further out as little as keeps it clear of the hips and legs.
//! - **The swing** (`swing::Swing`) hangs the hilt from its loop as a rigid
//!   rod stepped 240 times a second. It feels part of the pelvis's starts,
//!   stops and turns, is pulled back toward its resting pose, stays in a
//!   cone about it and is pushed out of the body. `KJK_HILT_SWAY=off`
//!   (`SWAY_VAR`) keeps every hilt at its resting pose.

use asset_odyssey::model::ModelIr;
use bevy::prelude::*;

use crate::viewer::BladeSpec;

/// What kind of lightsaber a hilt is, for how it hangs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HiltKind {
    /// One blade.
    Single,
    /// One blade shorter than a regular lightsaber's (`weapons::arm`).
    Short,
    /// Two blades, one at each end.
    Double,
    /// One main blade and side blades across the hilt (`BladeSpec::follows`).
    Crossguard,
}

/// A hilt's shape, measured in its model's space (metres), for hanging it
/// from the belt.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HiltStowShape {
    pub kind: HiltKind,
    /// Where the hilt's axis crosses the model's XY plane. The axis runs
    /// along +Z through this point (the first blade's start).
    pub axis: Vec2,
    /// The hilt's lowest Z, its upper end on the belt.
    pub z_top: f32,
    /// The hilt's highest Z, its lower end on the belt.
    pub z_bot: f32,
    /// `z_bot − z_top`.
    pub length: f32,
    /// How far most of the hilt reaches out from its axis
    /// (`RADIUS_SHARE` of its vertices lie within it).
    pub radius: f32,
    /// How far the hilt reaches out from its axis near the loop's height
    /// (`COLLAR_SHARE` of the vertices within `COLLAR_BAND` of it). The
    /// loop is tied at this distance from the axis, on the side facing the
    /// body.
    pub collar_radius: f32,
    /// How far below the hilt's upper end the loop is tied.
    pub d_above: f32,
    /// How far below the loop the hilt's centre of percussion is: where a
    /// rigid rod pivoted at the loop swings as a point weight would. For a
    /// uniform rod it is two thirds of the length below the pivot.
    pub percussion: f32,
    /// The turn about the hilt's axis (radians) that puts its thinnest side
    /// against the body, or a crossguard's side blades fore and aft.
    pub roll: f32,
    /// The hilt had no usable mesh, and `FALLBACK_HALF` and
    /// `FALLBACK_RADIUS` stand in for its measurements.
    pub fallback: bool,
}

/// The share of a hilt's vertices that lie within its `radius` of its
/// axis. The rest are switches and other small parts that stick out.
const RADIUS_SHARE: f32 = 0.95;

/// The smallest and largest radius a hilt is given (metres).
const RADIUS_RANGE: (f32, f32) = (0.014, 0.040);

/// How far above and below the loop's height (metres) the vertices are
/// that the collar's radius is measured from.
const COLLAR_BAND: f32 = 0.02;

/// The share of the collar band's vertices that lie within the collar's
/// radius.
const COLLAR_SHARE: f32 = 0.90;

/// The smallest and largest collar radius (metres).
const COLLAR_RANGE: (f32, f32) = (0.008, 0.040);

/// The loop is tied this part of the hilt's length below its upper end:
/// a tenth on a single hilt, so 90% of it hangs below the loop, and a
/// fifth on a double-bladed hilt, which otherwise hangs too low on the
/// leg (the owner's ruling, 2026-11-29).
const LOOP_PART: f32 = 0.10;
const LOOP_PART_DOUBLE: f32 = 0.20;

/// The nearest and farthest the loop is tied below the hilt's upper end
/// (metres), and the farthest on a double-bladed hilt. The farthest keeps
/// a long staff from standing up more than that above the belt.
const LOOP_BELOW_TOP: (f32, f32) = (0.020, 0.075);
const LOOP_BELOW_TOP_DOUBLE: f32 = 0.15;

/// A hilt measured shorter or longer than this (metres) is taken to be a
/// broken model, and the fallback shape is used.
const LENGTH_RANGE: (f32, f32) = (0.05, 1.00);

/// The fallback shape reaches this far (metres) above and below the
/// model's origin along Z.
const FALLBACK_HALF: f32 = 0.14;

/// The fallback shape's radius (metres).
const FALLBACK_RADIUS: f32 = 0.02;

/// The centre of percussion of a uniform rod pivoted at one end lies this
/// share of its length from the pivot.
const PERCUSSION_SHARE: f32 = 2.0 / 3.0;

/// The value at `share` (0 to 1) of `values` sorted, by nearest rank.
fn percentile(values: &mut [f32], share: f32) -> Option<f32> {
    if values.is_empty() {
        return None;
    }
    values.sort_by(f32::total_cmp);
    let at = ((values.len() - 1) as f32 * share).round() as usize;
    Some(values[at])
}

impl HiltStowShape {
    /// The shape of hilt model `ir` (its blade planes already gone), whose
    /// blades are `blades` (main blades first, then side blades) and which
    /// `short` says is a short lightsaber's.
    pub fn of(ir: &ModelIr, blades: &[BladeSpec], short: bool) -> HiltStowShape {
        let mains = blades
            .iter()
            .filter(|blade| blade.follows.is_none())
            .count();
        let side = blades.iter().find(|blade| blade.follows.is_some());
        let kind = match (mains, side, short) {
            (2.., _, _) => HiltKind::Double,
            (_, Some(_), _) => HiltKind::Crossguard,
            (_, None, true) => HiltKind::Short,
            _ => HiltKind::Single,
        };
        let axis = blades.first().map_or(Vec2::ZERO, |blade| {
            Vec2::new(blade.origin[0], blade.origin[1])
        });
        let points: Vec<Vec3> = ir
            .meshes
            .iter()
            .flat_map(|mesh| crate::weapons::in_model(ir, mesh).positions)
            .map(Vec3::from_array)
            .collect();
        let (z_top, z_bot) = points
            .iter()
            .fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), p| {
                (lo.min(p.z), hi.max(p.z))
            });
        let length = z_bot - z_top;
        let fallback = !(LENGTH_RANGE.0..=LENGTH_RANGE.1).contains(&length);
        let (z_top, z_bot, length) = if fallback {
            (-FALLBACK_HALF, FALLBACK_HALF, 2.0 * FALLBACK_HALF)
        } else {
            (z_top, z_bot, length)
        };
        let out = |p: &Vec3| (p.truncate() - axis).length();
        let radius = if fallback {
            FALLBACK_RADIUS
        } else {
            let mut all: Vec<f32> = points.iter().map(out).collect();
            percentile(&mut all, RADIUS_SHARE)
                .unwrap_or(FALLBACK_RADIUS)
                .clamp(RADIUS_RANGE.0, RADIUS_RANGE.1)
        };
        let (part, farthest) = match kind {
            HiltKind::Double => (LOOP_PART_DOUBLE, LOOP_BELOW_TOP_DOUBLE),
            _ => (LOOP_PART, LOOP_BELOW_TOP.1),
        };
        let d_above = (part * length).clamp(LOOP_BELOW_TOP.0, farthest);
        let loop_z = z_top + d_above;
        let mut band: Vec<f32> = points
            .iter()
            .filter(|p| (p.z - loop_z).abs() <= COLLAR_BAND)
            .map(out)
            .collect();
        let collar_radius = percentile(&mut band, COLLAR_SHARE)
            .unwrap_or(radius)
            .clamp(COLLAR_RANGE.0, COLLAR_RANGE.1);
        let roll = match side {
            // The side blade's way across the hilt turned onto +Y, which
            // hangs fore and aft.
            Some(side) => {
                let across = Vec2::new(side.dir[0], side.dir[1]);
                if across.length_squared() < 1e-6 {
                    0.0
                } else {
                    std::f32::consts::FRAC_PI_2 - across.to_angle()
                }
            }
            // The thinner of the hilt's X and Y sides turned onto +X, which
            // faces the body.
            None => {
                let (lo, hi) = points.iter().fold(
                    (Vec2::splat(f32::INFINITY), Vec2::splat(f32::NEG_INFINITY)),
                    |(lo, hi), p| (lo.min(p.truncate()), hi.max(p.truncate())),
                );
                let size = hi - lo;
                if !fallback && size.y < size.x {
                    std::f32::consts::FRAC_PI_2
                } else {
                    0.0
                }
            }
        };
        HiltStowShape {
            kind,
            axis,
            z_top,
            z_bot,
            length,
            radius,
            collar_radius,
            d_above,
            percussion: PERCUSSION_SHARE * (length - d_above),
            roll,
            fallback,
        }
    }

    /// The hilt's length below the loop.
    pub fn below(&self) -> f32 {
        self.length - self.d_above
    }
}

/// A tapered capsule: the spheres of `radii` about `ends` and the cone that
/// joins them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tapered {
    pub ends: [Vec3; 2],
    pub radii: [f32; 2],
}

/// The nearest a segment comes to a tapered capsule (`closest_between_tapered`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Closest {
    /// Where on the segment, from its start (0) to its end (1).
    pub t: f32,
    /// The point on the segment.
    pub point: Vec3,
    /// How far that point is outside the capsule's surface (metres); less
    /// than 0 inside it.
    pub distance: f32,
    /// The way out of the capsule from that point (unit length).
    pub normal: Vec3,
}

impl Tapered {
    /// How far `p` is outside the capsule's surface (less than 0 inside),
    /// and the way out from it. The capsule is every sphere between its two
    /// end spheres, its centre and radius moving evenly from one end to the
    /// other; the nearest sphere to `p` is where the distance to the centre
    /// less the radius is least.
    pub fn distance(&self, p: Vec3) -> (f32, Vec3) {
        let [a, b] = self.ends;
        let [ra, rb] = self.radii;
        let along = b - a;
        let length = along.length();
        let (x, normal_from) = if length < 1e-6 {
            (0.0, a)
        } else {
            let unit = along / length;
            let q = p - a;
            let h = q.dot(unit);
            let rho = (q - unit * h).length();
            // The radius changes by `slope` for each metre along the axis.
            // The nearest sphere sits `rho · slope / √(1 − slope²)` past
            // `p`'s foot on the axis: toward the larger end.
            let slope = ((rb - ra) / length).clamp(-0.999, 0.999);
            let x = (h + rho * slope / (1.0 - slope * slope).sqrt()).clamp(0.0, length);
            (x, a + unit * x)
        };
        let radius = ra + (rb - ra) * if length < 1e-6 { 0.0 } else { x / length };
        let away = p - normal_from;
        let gap = away.length();
        let normal = if gap > 1e-6 { away / gap } else { Vec3::Z };
        (gap - radius, normal)
    }
}

/// How many golden-section steps `closest_between_tapered` takes. Each one
/// narrows the search by 38%, so 18 narrow it to under a five-thousandth
/// of the segment: 0.1 mm of a 60 cm hilt. With 40 steps a hilt took
/// about twice as long a frame.
const SEARCH_STEPS: usize = 18;

/// The point of segment `from`–`to` nearest the surface of `capsule`. The
/// distance to a convex shape changes along a straight line with a single
/// lowest point, so a golden-section search finds it.
pub fn closest_between_tapered(from: Vec3, to: Vec3, capsule: &Tapered) -> Closest {
    let at = |t: f32| capsule.distance(from.lerp(to, t)).0;
    let golden = (5.0_f32.sqrt() - 1.0) / 2.0;
    let (mut lo, mut hi) = (0.0_f32, 1.0_f32);
    let mut left = hi - golden * (hi - lo);
    let mut right = lo + golden * (hi - lo);
    let (mut at_left, mut at_right) = (at(left), at(right));
    for _ in 0..SEARCH_STEPS {
        if at_left < at_right {
            hi = right;
            right = left;
            at_right = at_left;
            left = hi - golden * (hi - lo);
            at_left = at(left);
        } else {
            lo = left;
            left = right;
            at_left = at_right;
            right = lo + golden * (hi - lo);
            at_right = at(right);
        }
    }
    // The search narrows on the inside; the segment's own ends are tried
    // as well, where the lowest point often is.
    let t = [0.0, (lo + hi) / 2.0, 1.0]
        .into_iter()
        .min_by(|&a, &b| at(a).total_cmp(&at(b)))
        .unwrap_or(0.0);
    let point = from.lerp(to, t);
    let (distance, normal) = capsule.distance(point);
    Closest {
        t,
        point,
        distance,
        normal,
    }
}

pub mod fit;
pub mod hang;
mod rig;
mod skin;
pub(crate) use skin::{BodySkin, Bound};
#[cfg(feature = "probes")]
pub(crate) use {probes::plain_sabers, skin::Gridded};
pub mod swing;
pub use rig::HipRig;

#[cfg(feature = "probes")]
pub use probes::probes;

#[cfg(feature = "probes")]
mod probes;
#[cfg(feature = "probes")]
mod rest_probes;
#[cfg(feature = "probes")]
mod swing_probes;

/// The developers' switch that turns the swing off (`KJK_HILT_SWAY=off`):
/// a hilt then stays at its resting pose, to compare the two.
pub const SWAY_VAR: &str = "KJK_HILT_SWAY";

/// Whether hilts swing on their loops (`SWAY_VAR`), read once.
pub fn sways() -> bool {
    static SWAYS: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *SWAYS.get_or_init(|| {
        std::env::var(SWAY_VAR)
            .ok()
            .is_none_or(|value| !value.eq_ignore_ascii_case("off"))
    })
}

/// Where a body hangs lightsaber hilts from its belt: its rig and the
/// entities of the nodes the rig names (`HipRig`).
#[derive(Clone, Copy, Debug)]
pub struct HipMount {
    pub rig: &'static HipRig,
    pub pelvis: Entity,
    pub thighs: [Entity; 2],
    pub shins: [Entity; 2],
}

impl HipMount {
    /// The mount of `rig` on a body whose nodes are `nodes` (by model node
    /// index), if the body has them all.
    pub fn of(rig: &'static HipRig, nodes: &[Entity]) -> Option<HipMount> {
        let node = |index: usize| nodes.get(index).copied();
        Some(HipMount {
            rig,
            pelvis: node(rig.pelvis)?,
            thighs: [node(rig.thighs[0])?, node(rig.thighs[1])?],
            shins: [node(rig.shins[0])?, node(rig.shins[1])?],
        })
    }

    /// The body around a hilt of `shape` on `side`, as `transforms` pose it
    /// now, with the world's down at `down` in the hip frame.
    pub fn around(
        &self,
        shape: &HiltStowShape,
        side: usize,
        transforms: &Query<&mut Transform>,
        down: Vec3,
    ) -> Option<hang::Around> {
        let thigh = *transforms.get(self.thighs[side]).ok()?;
        let shin = *transforms.get(self.shins[side]).ok()?;
        Some(hang::Around::of(self.rig, shape, side, (thigh, shin), down))
    }

    /// The world's down (`world_down`, Bevy's space) in the hip frame,
    /// for a pelvis turned by `pelvis` in the world.
    pub fn down(&self, pelvis: Quat, world_down: Vec3) -> Vec3 {
        ((pelvis * self.rig.turn).inverse() * world_down)
            .try_normalize()
            .unwrap_or(Vec3::NEG_Z)
    }
}
