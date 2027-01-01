//! Where the body of a clip overlaps itself, such as a chest that lies in the lap or a hand in
//! the hip.
//!
//! The clip alone moves the skin and the garments that the body carries, and two parts of them
//! may go through each other. Loose cloth that lies on one of the parts then goes through the
//! other one, and it has no other place. A spot where the body shows through the cloth is no
//! fault of the cloth when the two cross each other beside such a line.

use glam::Vec3;

use crate::seen::{Kind, Mesh};

/// The line where two parts go through each other lies at most this far from the place where
/// the cloth crosses the body, in metres. In a roll, the outer side of a coat between the chest
/// and the thigh lies 6 to 14 mm above the thigh.
const BESIDE: f32 = 0.015;

/// Two triangles belong to different parts when they are farther from each other than this at
/// rest, in metres. A fold of a sleeve and a belt on the trousers are therefore no overlap.
const APART: f32 = 0.050;

/// So much of the edge of a spot has to lie beside an overlap.
const MOST: f32 = 0.75;

type Triangle = [Vec3; 3];

/// The skin and the garments that the body carries.
pub struct Overlap {
    triangles: Vec<Own>,
}

struct Own {
    mesh: usize,
    points: [u32; 3],
    /// Its middle at rest.
    rest: Vec3,
    /// Whether it belongs to a leg.
    leg: bool,
}

impl Overlap {
    /// `rest` gives the point of a mesh at rest.
    pub fn new(meshes: &[Mesh], rest: impl Fn(usize, u32) -> Vec3) -> Overlap {
        let own = |mesh: usize, points: [u32; 3], kind| match kind {
            Kind::Body(limb, _) => Some(Own {
                mesh,
                points,
                rest: points.map(|k| rest(mesh, k)).iter().sum::<Vec3>() / 3.0,
                leg: limb > 2,
            }),
            _ => None,
        };
        let triangles = (meshes.iter())
            .flat_map(|mesh| {
                mesh.triangles
                    .iter()
                    .map(move |(t, kind)| (mesh.mesh, t, kind))
            })
            .filter_map(|(mesh, t, kind)| own(mesh, *t, *kind))
            .collect();
        Overlap { triangles }
    }

    /// Whether the body overlaps itself beside most of these places.
    pub fn explains(&self, posed: &[Vec<(Vec3, Vec3)>], places: &[Vec3]) -> bool {
        let bounds = |points: &[Vec3]| {
            (points.iter()).fold((Vec3::MAX, Vec3::MIN), |(low, high), p| {
                (low.min(*p), high.max(*p))
            })
        };
        let (low, high) = bounds(places);
        let near: Vec<(Triangle, &Own)> = (self.triangles.iter())
            .map(|own| (own.points.map(|k| posed[own.mesh][k as usize].0), own))
            .filter(|(t, _)| {
                let (from, to) = bounds(t);
                from.cmple(high + BESIDE).all() && to.cmpge(low - BESIDE).all()
            })
            .collect();
        let beside = |place: &&Vec3| {
            let own: Vec<_> = (near.iter())
                .filter(|(t, _)| {
                    let (from, to) = bounds(t);
                    place.distance(place.clamp(from, to)) <= BESIDE
                })
                .collect();
            own.iter().enumerate().any(|(k, (a, one))| {
                (own[k + 1..].iter()).any(|(b, other)| {
                    // Cloth can lie around both legs, so two legs that touch are no reason.
                    !(one.leg && other.leg)
                        && one.rest.distance(other.rest) > APART
                        && normal(a).dot(normal(b)) < 0.0
                        && crossing(a, b)
                            .is_some_and(|[from, to]| to_line(**place, from, to) <= BESIDE)
                })
            })
        };
        !places.is_empty()
            && places.iter().filter(beside).count() as f32 >= MOST * places.len() as f32
    }
}

/// The outer side of a triangle. Its length is twice the area.
fn normal([a, b, c]: &Triangle) -> Vec3 {
    (*b - *a).cross(*c - *a)
}

/// The distance from `p` to the line between two points.
fn to_line(p: Vec3, from: Vec3, to: Vec3) -> f32 {
    let way = to - from;
    let part = (p - from).dot(way) / way.length_squared().max(1e-12);
    p.distance(from + way * part.clamp(0.0, 1.0))
}

/// The ends of the line where two triangles go through each other.
fn crossing(a: &Triangle, b: &Triangle) -> Option<[Vec3; 2]> {
    // On which side of the other triangle the points lie.
    let sides = |t: &Triangle, other: &Triangle| t.map(|p| normal(other).dot(p - other[0]));
    let one_side = |s: &[f32; 3]| s.iter().all(|s| *s > 0.0) || s.iter().all(|s| *s < 0.0);
    let (from_b, from_a) = (sides(a, b), sides(b, a));
    if one_side(&from_b) || one_side(&from_a) {
        return None;
    }
    let mut ends = [Vec3::ZERO; 2];
    let mut found = 0;
    for (t, sides, other) in [(a, from_b, b), (b, from_a, a)] {
        for (k, next) in [(0, 1), (1, 2), (2, 0)] {
            if (sides[k] > 0.0) == (sides[next] > 0.0) {
                continue;
            }
            let hit = t[k].lerp(t[next], sides[k] / (sides[k] - sides[next]));
            let inside = |k: usize| (other[(k + 1) % 3] - other[k]).cross(hit - other[k]);
            if (0..3).all(|k| inside(k).dot(normal(other)) >= 0.0) && found < 2 {
                ends[found] = hit;
                found += 1;
            }
        }
    }
    (found == 2).then_some(ends)
}
