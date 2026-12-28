//! A collision world made of axis-aligned boxes: flat floors, walls, steps
//! and ledges to trace against before the level collision exists, and for
//! probes. Each box is a brush of its six axial planes, clipped by the
//! brush clip every world shares (`brush::clip`, `docs/TRACE-SPEC.md`).

use crate::brush::{self, InOrder, Swept};
use crate::{CollisionWorld, Contents, Extents, Plane, Surface, Trace};

/// One solid box.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Solid {
    pub min: [f32; 3],
    pub max: [f32; 3],
    pub contents: Contents,
    pub surface: Surface,
    /// The entity it belongs to, if not the level.
    pub entity: Option<u32>,
}

impl Solid {
    /// A box of level geometry.
    pub fn level(min: [f32; 3], max: [f32; 3]) -> Solid {
        Solid {
            min,
            max,
            contents: Contents::SOLID,
            surface: Surface::default(),
            entity: None,
        }
    }

    /// Its six planes, facing out: +X, −X, +Y, −Y, +Z, −Z.
    fn planes(&self) -> [Plane; 6] {
        crate::brushes::axial(self.min, self.max)
    }
}

/// Boxes, traced in the order they were added (the first of equal hits
/// wins, so the result never depends on anything but the list).
#[derive(Debug, Clone, Default)]
pub struct BoxWorld {
    pub solids: Vec<Solid>,
}

impl BoxWorld {
    pub fn new() -> BoxWorld {
        BoxWorld::default()
    }

    /// A floor: the box under `z` over the square `half` metres round the
    /// origin, `depth` deep.
    pub fn floor(half: f32, z: f32, depth: f32) -> BoxWorld {
        BoxWorld {
            solids: vec![Solid::level([-half, -half, z - depth], [half, half, z])],
        }
    }

    pub fn with(mut self, solid: Solid) -> BoxWorld {
        self.solids.push(solid);
        self
    }

    /// Where a body that is `height` metres high can stand on the first `count` boxes, as the
    /// triangles of a navigation mesh (`nav::NavMesh`). The other boxes are only in its way. A
    /// place counts only when nothing is in the way of the body there and when a box is above it,
    /// so the roof of a closed room does not count.
    pub fn floors(&self, count: usize, height: f32) -> Vec<[[f32; 3]; 3]> {
        const TOUCH_M: f32 = 0.001;
        let mut faces = Vec::new();
        for (nth, floor) in self.solids.iter().take(count).enumerate() {
            let z = floor.max[2];
            let mut free = vec![[floor.min[0], floor.min[1], floor.max[0], floor.max[1]]];
            for (other, solid) in self.solids.iter().enumerate() {
                let is_over = solid.max[2] > z + TOUCH_M && solid.min[2] < z + height - TOUCH_M;
                // Of two boxes with the same top at the same place, the first one has it.
                let is_same = other < nth && (solid.max[2] - z).abs() <= TOUCH_M;
                if other != nth && (is_over || is_same) {
                    let hole = [solid.min[0], solid.min[1], solid.max[0], solid.max[1]];
                    free = without(&free, hole);
                }
            }
            for [left, near, right, far] in free {
                let middle = [(left + right) / 2.0, (near + far) / 2.0];
                let is_roofed = self.solids.iter().any(|roof| {
                    let is_there =
                        |axis: usize| (roof.min[axis]..=roof.max[axis]).contains(&middle[axis]);
                    roof.min[2] >= z + height - TOUCH_M && is_there(0) && is_there(1)
                });
                if is_roofed {
                    let corner = |x: f32, y: f32| [x, y, z];
                    let (a, b) = (corner(left, near), corner(right, far));
                    faces.push([a, corner(right, near), b]);
                    faces.push([a, b, corner(left, far)]);
                }
            }
        }
        faces
    }
}

/// The rectangles `all` without what is in `hole`. The numbers of a rectangle are its smallest X
/// and Y and its largest X and Y.
fn without(all: &[[f32; 4]], hole: [f32; 4]) -> Vec<[f32; 4]> {
    let mut left = Vec::with_capacity(all.len());
    for one in all {
        let meets = one[0] < hole[2] && hole[0] < one[2] && one[1] < hole[3] && hole[1] < one[3];
        if !meets {
            left.push(*one);
            continue;
        }
        let mut rest = *one;
        for axis in 0..2 {
            if rest[axis] < hole[axis] {
                let mut part = rest;
                part[axis + 2] = hole[axis];
                rest[axis] = hole[axis];
                left.push(part);
            }
            if rest[axis + 2] > hole[axis + 2] {
                let mut part = rest;
                part[axis] = hole[axis + 2];
                rest[axis + 2] = hole[axis + 2];
                left.push(part);
            }
        }
    }
    left
}

impl CollisionWorld for BoxWorld {
    fn trace(&self, start: [f32; 3], end: [f32; 3], extents: &Extents, mask: Contents) -> Trace {
        let swept = Swept::Box {
            mins: extents.mins,
            maxs: extents.maxs,
        };
        let reach = (extents.mins, extents.maxs);
        let mut found = InOrder::new(end);
        for solid in self
            .solids
            .iter()
            .filter(|s| s.contents.intersects(mask))
            .filter(|s| crate::reaches(start, end, reach, &s.min, &s.max))
        {
            let clip = brush::clip(&solid.planes(), start, end, &swept);
            if found.add(clip, start, (solid.contents, solid.surface, solid.entity)) {
                break;
            }
        }
        found.finish(start, end)
    }

    fn point_contents(&self, point: [f32; 3], mask: Contents) -> Contents {
        self.solids
            .iter()
            .filter(|s| s.contents.intersects(mask))
            .filter(|s| (0..3).all(|i| point[i] >= s.min[i] && point[i] <= s.max[i]))
            .fold(Contents::NONE, |all, s| all | s.contents)
    }

    fn is_empty(&self) -> bool {
        self.solids.is_empty()
    }
}
