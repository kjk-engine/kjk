//! The opening round a gun's trigger, found from the gun's shape. The index
//! finger goes into it, and the other fingers stay under it.

use glam::Vec3;

use crate::near::Field;

/// Guns lie in the plane of their barrel (Y) and their up (Z). The opening is
/// looked for this far round the grip (metres).
const ROUND: f32 = 0.13;
const CELL: f32 = 0.003;
const COUNT: usize = (2.0 * ROUND / CELL) as usize;
/// The bow round the trigger is thin, so what is this near to it counts as it.
const BOW: f32 = 0.002;
/// The size of an opening (square metres).
const SIZE: (f32, f32) = (1.2e-4, 40e-4);
/// How far the opening goes on to both sides of the gun (metres).
const SIDE: f32 = 0.035;

#[derive(Debug, Clone)]
pub struct Guard {
    /// The middle of the opening.
    pub middle: Vec3,
    /// How far each cell is from the opening, less than nothing inside it.
    far: Vec<f32>,
}

fn at(cell: usize) -> Vec3 {
    let one = |i: usize| (i as f32 + 0.5) * CELL - ROUND;
    Vec3::new(0.0, one(cell % COUNT), one(cell / COUNT))
}

fn beside(cell: usize) -> impl Iterator<Item = usize> {
    let (y, z) = ((cell % COUNT) as i32, (cell / COUNT) as i32);
    [(1, 0), (-1, 0), (0, 1), (0, -1)]
        .into_iter()
        .filter_map(move |(a, b)| {
            let (y, z) = (y + a, z + b);
            let inside = |v: i32| (0..COUNT as i32).contains(&v);
            (inside(y) && inside(z)).then_some(z as usize * COUNT + y as usize)
        })
}

impl Guard {
    /// `None` for a gun without an opening round its trigger.
    pub fn of(gun: &Field) -> Option<Guard> {
        let open: Vec<bool> = (0..COUNT * COUNT).map(|c| gun.at(at(c)) > BOW).collect();
        let mut seen = vec![false; open.len()];
        let mut holes: Vec<Vec<usize>> = Vec::new();
        for from in 0..open.len() {
            if !open[from] || seen[from] {
                continue;
            }
            // The cells that hang together with `from`.
            let mut found = vec![from];
            seen[from] = true;
            let mut next = 0;
            while next < found.len() {
                for other in beside(found[next]) {
                    if open[other] && !seen[other] {
                        seen[other] = true;
                        found.push(other);
                    }
                }
                next += 1;
            }
            // The air round the gun is no opening.
            let edge = |c: &usize| beside(*c).count() < 4;
            if !found.iter().any(edge) {
                holes.push(found);
            }
        }
        let middle =
            |cells: &[usize]| cells.iter().map(|&c| at(c)).sum::<Vec3>() / cells.len() as f32;
        let size = |cells: &[usize]| cells.len() as f32 * CELL * CELL;
        // The nearest one to the grip, with what the trigger parts from it.
        let main = (holes.iter())
            .filter(|h| (SIZE.0..SIZE.1).contains(&size(h)))
            .min_by(|a, b| middle(a).length().total_cmp(&middle(b).length()))
            .map(|h| middle(h))?;
        let hole: Vec<usize> = (holes.into_iter())
            .filter(|h| middle(h).distance(main) < 0.025 && size(h) < SIZE.1)
            .flatten()
            .collect();
        let mut inside = vec![false; open.len()];
        for &cell in &hole {
            inside[cell] = true;
        }
        let rim: Vec<usize> = (hole.iter().copied())
            .filter(|&c| beside(c).any(|o| !inside[o]))
            .collect();
        let far = (0..open.len())
            .map(|c| {
                let near = rim
                    .iter()
                    .map(|&r| at(r).distance(at(c)))
                    .fold(f32::MAX, f32::min);
                if inside[c] {
                    -near - 0.5 * CELL
                } else {
                    near - 0.5 * CELL
                }
            })
            .collect();
        Some(Guard {
            middle: middle(&hole),
            far,
        })
    }

    /// The front end of the opening (metres along the barrel).
    pub fn front(&self) -> f32 {
        let inside = self.far.iter().enumerate().filter(|(_, far)| **far < 0.0);
        inside
            .map(|(cell, _)| at(cell).y)
            .fold(self.middle.y, f32::max)
    }

    /// How far `p` is from the opening, seen from the side of the gun. Less
    /// than nothing in it.
    pub fn from(&self, p: Vec3) -> f32 {
        if p.x.abs() > SIDE {
            return ROUND;
        }
        let cell = |v: f32| ((v + ROUND) / CELL).floor();
        let (y, z) = (cell(p.y), cell(p.z));
        let inside = |v: f32| (0.0..COUNT as f32).contains(&v);
        if !inside(y) || !inside(z) {
            return ROUND;
        }
        self.far[z as usize * COUNT + y as usize]
    }
}
