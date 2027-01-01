//! Finds cloth that is torn along the border of two meshes.
//!
//! The game draws a garment as several meshes, and a point at the border of two of them comes
//! once in each mesh. Points with a hard edge or a seam of the picture also come more than once.
//! All copies must be drawn at the same place, or the viewer sees a slit in the cloth. The other
//! numbers do not find such a slit, because no triangle lies across it and no body comes through.

use std::collections::HashMap;

use glam::Vec3;

use crate::cast::Cast;

/// Two points closer than this at rest can be copies of one point, in metres.
const SAME: f32 = 0.0001;

/// Two copies of one point of the loose cloth, each as its mesh and its number there.
pub struct Copies(Vec<[(usize, usize); 2]>);

impl Copies {
    /// Two points are copies when they lie at the same place at rest and the same points of the
    /// guide carry them in the same way. The two sides of a slit hang on other points of the
    /// guide, so a slit may open.
    pub fn new(cast: &Cast) -> Copies {
        let mut pairs = Vec::new();
        for guide in &cast.guides {
            let mut cells: HashMap<[i32; 3], Vec<(usize, usize, usize)>> = HashMap::new();
            for (at, own) in guide.meshes.iter().enumerate() {
                let places = &cast.ir.meshes[own.mesh].positions;
                let mut drawn: Vec<u32> = cast.drawn[own.mesh].iter().flatten().copied().collect();
                drawn.sort_unstable();
                drawn.dedup();
                for k in drawn.into_iter().map(|k| k as usize) {
                    if own.share[k] <= 0.0 {
                        continue;
                    }
                    let place = Vec3::from_array(places[k]);
                    let cell = (place / (10.0 * SAME)).round().as_ivec3();
                    for by in 0..27 {
                        let key = cell + glam::IVec3::new(by % 3 - 1, by / 3 % 3 - 1, by / 9 - 1);
                        for &(from, mesh, j) in cells.get(&key.to_array()).into_iter().flatten() {
                            let other = &guide.meshes[from];
                            let far = Vec3::from_array(cast.ir.meshes[mesh].positions[j]);
                            if far.distance(place) < SAME
                                && other.links[j] == own.links[k]
                                && other.weights[j] == own.weights[k]
                                && (other.share[j] - own.share[k]).abs() < 0.001
                            {
                                pairs.push([(mesh, j), (own.mesh, k)]);
                            }
                        }
                    }
                    cells
                        .entry(cell.to_array())
                        .or_default()
                        .push((at, own.mesh, k));
                }
            }
        }
        Copies(pairs)
    }

    /// The largest distance between two copies in a frame, in metres.
    pub fn apart(&self, posed: &[Vec<(Vec3, Vec3)>]) -> f32 {
        let place = |(mesh, k): (usize, usize)| posed[mesh][k].0;
        (self.0.iter())
            .map(|&[a, b]| place(a).distance_squared(place(b)))
            .fold(0.0, f32::max)
            .sqrt()
    }
}
