//! An island whose walls the edge walls lowered, for the containment audit.

use crate::UNIT;
use crate::player::HALF_WIDTH;

/// An island whose walls the edge walls lowered. It is a hole in the walkable
/// floor that is filled with non-walkable faces, with floor all round it. A
/// spot over it is inside the level (`edges::islands`, `COLLISION.md`).
#[derive(Debug, Clone, PartialEq)]
pub struct Island {
    /// The corners of the loop of the floor's outline round it, x and y.
    pub ring: Vec<[f32; 2]>,
    /// The height of the loop's lowest corner.
    pub low: f32,
    /// The height of the highest solid over it.
    pub top: f32,
}

impl Island {
    /// Whether feet here stand over the island. Some point of the player's
    /// box, up to a half width from the feet, lies within the loop. The feet
    /// are no lower than a metre under the loop's lowest corner. They are no
    /// higher than a metre over the solid's top, so a wall's top counts.
    pub fn holds(&self, feet: [f32; 3]) -> bool {
        self.holds_with(feet, HALF_WIDTH)
    }

    /// [`Self::holds`] with a caller-supplied body `half_width` in JA units
    /// (from [`rules::RuleBook`]).
    pub fn holds_with(&self, feet: [f32; 3], half_width: f32) -> bool {
        if feet[2] < self.low - 1.0 || feet[2] > self.top + 1.0 {
            return false;
        }
        let half = half_width * UNIT;
        [-half, 0.0, half]
            .iter()
            .flat_map(|&dx| [-half, 0.0, half].map(|dy| (dx, dy)))
            .any(|(dx, dy)| {
                let (x, y) = (feet[0] + dx, feet[1] + dy);
                let mut inside = false;
                for k in 0..self.ring.len() {
                    let (p, q) = (self.ring[k], self.ring[(k + 1) % self.ring.len()]);
                    if (p[1] > y) != (q[1] > y)
                        && x < p[0] + (y - p[1]) / (q[1] - p[1]) * (q[0] - p[0])
                    {
                        inside = !inside;
                    }
                }
                inside
            })
    }
}
