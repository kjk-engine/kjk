//! The shape of the head and the neck that loose cloth collides with.
//!
//! A hero body ends at the collar, because its head is a model of its own that hangs at
//! `headhook`. A hood, a collar and a wide sleeve need something to lie on there. So this
//! module makes a smooth, closed shape around the neck and the skull with its hair. A
//! hood slides better over it than over a real face with a nose and ears.

use asset_odyssey::model::ModelIr;
use glam::{Vec2, Vec3};
use loose::drape::Skinned;

use crate::skin::to_mat4;

/// The number of rings from the collar to the crown, and of points in a ring.
const RINGS: usize = 14;
const AROUND: usize = 20;

/// Loose cloth farther away from the head than this at rest never comes near it, in
/// metres.
const REACH: f32 = 0.35;

/// A neck and a skull, in metres from the place where the head hangs. X goes to the
/// right, Y to the front and Z up.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Skull {
    /// Half of the width and half of the depth of the neck, and how far forward its
    /// middle lies.
    pub neck: Vec2,
    pub neck_ahead: f32,
    /// The middle of the skull with its hair, and half of its width, depth and height.
    pub middle: Vec3,
    pub half: Vec3,
}

impl Default for Skull {
    /// The mean of the hero heads.
    fn default() -> Skull {
        Skull {
            neck: Vec2::new(0.048, 0.070),
            neck_ahead: 0.020,
            middle: Vec3::new(0.0, 0.022, 0.156),
            half: Vec3::new(0.086, 0.106, 0.111),
        }
    }
}

impl Skull {
    /// Fits the shape to a head model, which hangs with its root at `headhook`. None when
    /// the model has too few points.
    pub fn of(head: &ModelIr) -> Option<Skull> {
        let points: Vec<Vec3> = (head.meshes.iter())
            .flat_map(|mesh| {
                let place = to_mat4(&head.nodes[mesh.node].world);
                (mesh.positions.iter()).map(move |p| place.transform_point3(Vec3::from_array(*p)))
            })
            .collect();
        let crown = share_of(points.iter().map(|p| p.z), 0.995)?;
        // The skull is the part above the mouth, and the neck the part below the chin.
        let skull = || points.iter().filter(|p| p.z > 0.45 * crown);
        let neck = || (points.iter()).filter(|p| p.z > 0.08 * crown && p.z < 0.25 * crown);
        let wide = share_of(skull().map(|p| p.x.abs()), 0.97)?;
        let (back, front) = (
            share_of(skull().map(|p| p.y), 0.015)?,
            share_of(skull().map(|p| p.y), 0.985)?,
        );
        let low = 0.17 * crown;
        let half = Vec3::new(wide, 0.5 * (front - back), 0.5 * (crown - low));
        // Long hair on the shoulders does not count for the neck.
        let plain = Skull::default();
        let near = |p: &&Vec3| p.x.abs() < 0.09 && p.y.abs() < 0.11;
        let around = |get: fn(&Vec3) -> f32, at| share_of(neck().filter(near).map(get), at);
        let neck = match (
            around(|p| p.x.abs(), 0.8),
            around(|p| p.y, 0.1),
            around(|p| p.y, 0.9),
        ) {
            (Some(x), Some(back), Some(front)) => {
                (Vec2::new(x, 0.5 * (front - back)), 0.5 * (front + back))
            }
            _ => (plain.neck, plain.neck_ahead),
        };
        let usual = |own: f32, usual: f32| own.clamp(0.75 * usual, 1.6 * usual);
        Some(Skull {
            neck: Vec2::new(usual(neck.0.x, plain.neck.x), usual(neck.0.y, plain.neck.y)),
            neck_ahead: neck.1.clamp(-0.03, 0.05),
            middle: Vec3::new(0.0, 0.5 * (front + back), 0.5 * (crown + low)),
            half: Vec3::new(
                usual(half.x, plain.half.x),
                usual(half.y, plain.half.y),
                usual(half.z, plain.half.z),
            ),
        })
    }

    /// The middle and the half widths of the shape at a height.
    fn ring(&self, z: f32) -> (f32, Vec2) {
        let up = (z - self.middle.z) / self.half.z;
        let round = (1.0 - up * up).max(0.0).sqrt();
        let skull = Vec2::new(self.half.x, self.half.y) * round;
        if z >= self.middle.z {
            return (self.middle.y, skull);
        }
        // Below the ears, the skull goes over into the neck.
        let wide = skull.max(self.neck);
        let share =
            ((wide.y - self.neck.y) / (self.half.y - self.neck.y).max(1e-3)).clamp(0.0, 1.0);
        (
            self.neck_ahead + (self.middle.y - self.neck_ahead) * share,
            wide,
        )
    }

    /// The shape as a mesh that the node `joint` carries. The head hangs at `hook`.
    pub fn mesh(&self, hook: Vec3, joint: u32) -> Skinned {
        let top = self.middle.z + self.half.z;
        let mut out = Skinned::default();
        let point = |ring: usize, k: usize| {
            // The rings lie closer together near the crown.
            let share = (ring as f32 / RINGS as f32 * std::f32::consts::FRAC_PI_2).sin();
            let z = top * share;
            let (ahead, wide) = self.ring(z.min(top - 1e-4));
            let (sin, cos) = (k as f32 / AROUND as f32 * std::f32::consts::TAU).sin_cos();
            Vec3::new(wide.x * cos, ahead + wide.y * sin, z)
        };
        for ring in 0..RINGS {
            for k in 0..AROUND {
                let p = point(ring, k);
                let along = point(ring, (k + 1) % AROUND) - point(ring, (k + AROUND - 1) % AROUND);
                let up = point(ring + 1, k) - point(ring.saturating_sub(1), k);
                out.points.push(hook + p);
                out.normals.push(along.cross(up).normalize_or(Vec3::Z));
            }
        }
        out.points.push(hook + Vec3::new(0.0, self.middle.y, top));
        out.normals.push(Vec3::Z);
        let crown = (RINGS * AROUND) as u32;
        let at = |ring: usize, k: usize| (ring * AROUND + k % AROUND) as u32;
        for ring in 0..RINGS {
            for k in 0..AROUND {
                if ring + 1 == RINGS {
                    out.triangles.push([at(ring, k), at(ring, k + 1), crown]);
                } else {
                    let (a, b) = (at(ring, k), at(ring, k + 1));
                    let (c, d) = (at(ring + 1, k), at(ring + 1, k + 1));
                    out.triangles.extend([[a, b, d], [a, d, c]]);
                }
            }
        }
        out.joints = vec![[joint, 0, 0, 0]; out.points.len()];
        out.weights = vec![[1.0, 0.0, 0.0, 0.0]; out.points.len()];
        out
    }

    /// Whether a loose part with these points may come near a head that hangs at `hook`. A flip
    /// or a fall can turn a skirt over the waist. It then reaches as far above its upper edge as
    /// it hangs below it at rest.
    pub(crate) fn matters(&self, hook: Vec3, cloth: &[Vec3], skirt: bool) -> bool {
        let middle = hook + self.middle;
        let near = |p: &Vec3| p.distance(middle) < self.half.max_element() + REACH;
        let ends = (cloth.iter()).fold([f32::MAX, f32::MIN], |ends, p| {
            [ends[0].min(p.z), ends[1].max(p.z)]
        });
        let turned = 2.0 * ends[1] - ends[0];
        cloth.iter().any(near) || skirt && turned > middle.z - self.half.z
    }
}

/// The value that this share of a list does not exceed. None for a list with fewer than
/// eight numbers.
fn share_of(list: impl Iterator<Item = f32>, share: f32) -> Option<f32> {
    let mut list: Vec<f32> = list.collect();
    list.sort_by(f32::total_cmp);
    let at = (share * list.len().saturating_sub(1) as f32) as usize;
    list.get(at).copied().filter(|_| list.len() >= 8)
}
