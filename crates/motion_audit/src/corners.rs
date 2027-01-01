//! Single points that stand out of the moved skin, or are pressed into it. A
//! limb gets a corner there, although every point follows its bones.

use std::collections::{BTreeSet, HashMap};

use body_motion::figure::Figure;
use glam::Vec3;

/// The skin as one surface. A model has several points where its texture has
/// a seam.
pub struct Skin {
    /// One of the model's points for each point of the surface.
    pub first: Vec<u32>,
    triangles: Vec<[u32; 3]>,
    near: Vec<Vec<u32>>,
    /// How far each point rises over the middle of its neighbours at rest.
    rest: Vec<f32>,
}

impl Skin {
    pub fn new(figure: &Figure, rest: &[Vec3]) -> Skin {
        let mut one: HashMap<[i32; 3], u32> = HashMap::new();
        let mut first = Vec::new();
        let mut triangles = Vec::new();
        for layer in (figure.layers.iter()).filter(|l| !crate::subject::cloth(&l.name)) {
            for corner in &layer.triangles {
                let t = corner.map(|i| {
                    let cell = (rest[i as usize] * 2.0e4).round().to_array();
                    *one.entry(cell.map(|v| v as i32)).or_insert_with(|| {
                        first.push(i);
                        first.len() as u32 - 1
                    })
                });
                if t[0] != t[1] && t[1] != t[2] && t[2] != t[0] {
                    triangles.push(t);
                }
            }
        }
        let mut near = vec![BTreeSet::new(); first.len()];
        for t in &triangles {
            for (a, b) in [(0, 1), (1, 2), (2, 0)] {
                near[t[a] as usize].insert(t[b]);
                near[t[b] as usize].insert(t[a]);
            }
        }
        let near = near.into_iter().map(|n| n.into_iter().collect()).collect();
        let mut skin = Skin {
            first,
            triangles,
            near,
            rest: Vec::new(),
        };
        skin.rest = skin.rises(rest);
        skin
    }

    fn rises(&self, posed: &[Vec3]) -> Vec<f32> {
        let at: Vec<Vec3> = self.first.iter().map(|&i| posed[i as usize]).collect();
        let mut normals = vec![Vec3::ZERO; at.len()];
        for t in &self.triangles {
            let [a, b, c] = t.map(|i| at[i as usize]);
            let normal = (b - a).cross(c - a);
            for &i in t {
                normals[i as usize] += normal;
            }
        }
        (0..at.len())
            .map(|i| {
                let near = &self.near[i];
                let sum: Vec3 = near.iter().map(|&j| at[j as usize]).sum();
                (at[i] - sum / near.len().max(1) as f32).dot(normals[i].normalize_or_zero())
            })
            .collect()
    }

    /// The way out of the skin at one of its points.
    pub fn way_out(&self, posed: &[Vec3], point: usize) -> Vec3 {
        let place = |i: u32| posed[self.first[i as usize] as usize];
        (self.triangles.iter())
            .filter(|t| t.contains(&(point as u32)))
            .map(|t| (place(t[1]) - place(t[0])).cross(place(t[2]) - place(t[0])))
            .sum::<Vec3>()
            .normalize_or(Vec3::Z)
    }

    /// How much more each point stands out of its neighbourhood than at rest,
    /// beyond what its neighbours do (metres). A joint that bends evenly has
    /// about 0.
    pub fn corners(&self, posed: &[Vec3]) -> Vec<f32> {
        let more: Vec<f32> = (self.rises(posed).iter().zip(&self.rest))
            .map(|(now, rest)| now - rest)
            .collect();
        (0..more.len())
            .map(|i| {
                let near = &self.near[i];
                let sum: f32 = near.iter().map(|&j| more[j as usize]).sum();
                more[i] - sum / near.len().max(1) as f32
            })
            .collect()
    }
}
