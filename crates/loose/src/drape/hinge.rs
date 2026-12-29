//! A skirt does not fold shut.
//!
//! Two triangles of a guide that lie flat on each other come through each other in the drawn
//! cloth, and the player sees its inner side as a dark hole. `Cut::folds` keeps the far corners
//! of the two triangles apart. This holds long slanted triangles open only a little, because
//! their far corners are also far apart along the edge, and that distance stays in a shut fold.
//! A `Hinge` measures only how open the fold is.
//!
//! Coats and capes have no hinges. A coat is open in front and may fold sharply over a leg that
//! comes up. Hinges make it too stiff for that, and the leg comes through.

use glam::Vec3A;

use super::limb::smooth;
use super::solve::free;

/// Wool folds at most until the measure of a hinge is this share of its value at rest, in front
/// and behind. For cloth that is flat at rest, these are angles of 53 and 74 degrees between the
/// two sides. The front folds more sharply, because it lies in the lap. When a thigh comes up to
/// the chest there, a stiffer skirt lets the chest through.
const SHUT: [f32; 2] = [0.45, 0.6];

/// The back begins at the middle of the body and has its full value from here on, in metres.
const BEHIND: f32 = 0.08;

/// How much of what is missing to that one pass gives back.
const STIFF: f32 = 0.5;

/// An edge between two triangles of a skirt.
///
/// Let `u` be the way from the line of the edge to one far corner, at a right angle to the edge,
/// and `v` the way to the other one. Then `u / |u| - v / |v|` is a sum of the four corners with
/// fixed weights. Its length is 2 in flat cloth and 0 in a shut fold, whatever the shape of the
/// two triangles is.
#[derive(Debug, Clone, Copy)]
pub(super) struct Hinge {
    /// The ends of the edge, and the two far corners.
    ends: [u16; 4],
    weights: [f32; 4],
    /// How far each point goes when the sum has to change by 1.
    gives: [f32; 4],
    /// The least length of the sum.
    least: f32,
}

impl Hinge {
    /// `guide` has the points at rest, and `held` how far the bones carry each of them.
    pub(super) fn new(ends: [u16; 4], guide: &[Vec3A], held: &[f32]) -> Hinge {
        /// No side of a triangle is shorter, in metres.
        const THIN: f32 = 0.001;
        let corners = ends.map(|k| guide[usize::from(k)]);
        let [a, b, c, d] = corners;
        let long = (b - a).length().max(THIN);
        let along = (b - a) / long;
        // Where each far corner stands along the edge, as a share of the edge, and one over its
        // distance from the edge.
        let [(s, p), (t, q)] = [c, d].map(|far| {
            let x = (far - a).dot(along);
            (x / long, 1.0 / (far - a - along * x).length().max(THIN))
        });
        let weights = [q * (1.0 - t) - p * (1.0 - s), q * t - p * s, p, -q];
        let [front, back] = SHUT;
        let behind = smooth(-0.5 * (a.y + b.y) / BEHIND);
        let free = ends.map(|k| free(held[usize::from(k)]));
        let all: f32 = (weights.iter().zip(free))
            .map(|(w, free)| w * w * free)
            .sum();
        Hinge {
            ends,
            weights,
            gives: std::array::from_fn(|k| weights[k] * free[k] / all.max(1e-6)),
            least: (front + (back - front) * behind) * across(&weights, corners).length(),
        }
    }

    /// Opens the fold when it is too far shut.
    #[inline]
    pub(super) fn open(&self, place: &mut [Vec3A]) {
        let ends = self.ends.map(usize::from);
        let way = across(&self.weights, ends.map(|k| place[k]));
        let far = way.length_squared();
        if far >= self.least * self.least {
            return;
        }
        let far = far.sqrt().max(1e-6);
        let push = way * ((self.least - far) * STIFF / far);
        for (k, give) in ends.into_iter().zip(self.gives) {
            place[k] += push * give;
        }
    }
}

/// The sum of four corners with their weights.
#[inline]
fn across(w: &[f32; 4], [a, b, c, d]: [Vec3A; 4]) -> Vec3A {
    (a * w[0] + b * w[1]) + (c * w[2] + d * w[3])
}
