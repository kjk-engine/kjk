//! The ground of an area seen from above, and how hot the suns make it. It is
//! worked out while the area loads.

use bevy::prelude::*;
use distance::area::Room;
use distance::ground::Grid;

const CELL_M: f32 = 1.0;
/// How far beyond the walkable ground the map reaches.
const MARGIN_M: f32 = 120.0;
const MOST_CELLS: usize = 2000;
/// Ground does not rise more than this from one cell to the next. What does
/// is a wall.
const STEP_M: f32 = 1.0;
/// How much heat ground in full shade gives, where sunlit ground gives 1.
const IN_SHADE: f32 = 0.15;
/// The air over the ground mixes over about this many cells.
const MIXES: usize = 2;

/// In game space. A row of `cells` goes along X.
pub struct HeatMap {
    pub low: Vec2,
    pub size: UVec2,
    /// The ground's height, and its heat from 0 to 1.
    pub cells: Vec<Vec2>,
}

impl HeatMap {
    /// How many metres the map covers.
    pub fn extent(&self) -> Vec2 {
        self.size.as_vec2() * CELL_M
    }

    /// `suns` are the ways toward the suns and their brightness.
    pub fn of(rooms: &[Room], sky_rooms: &[String], suns: &[(Vec3, f32)]) -> Option<HeatMap> {
        let floors = || rooms.iter().flat_map(|room| &room.floor);
        let (mut low, mut high) = (Vec3::MAX, Vec3::MIN);
        for corner in floors().flatten() {
            low = low.min(*corner);
            high = high.max(*corner);
        }
        if low.x > high.x {
            return None;
        }
        let grid = || {
            Grid::new(
                low.truncate() - MARGIN_M,
                high.truncate() + MARGIN_M,
                CELL_M,
            )
        };
        let mut floor = grid();
        if floor.wide > MOST_CELLS || floor.high > MOST_CELLS {
            return None;
        }
        for face in floors() {
            floor.lay(*face);
        }
        // The painted surroundings stand over everything and shade nothing.
        let longest = (high - low).truncate().max_element();
        let mut tops = grid();
        for room in rooms.iter().filter(|room| !sky_rooms.contains(&room.name)) {
            for mesh in &room.meshes {
                let backdrop =
                    room.floor.is_empty() && (mesh.high - mesh.low).max_element() >= longest;
                if backdrop || mesh.moves.is_some() {
                    continue;
                }
                for face in &mesh.triangles {
                    tops.lay(*face);
                }
            }
        }
        let (wide, tall) = (floor.wide, floor.high);
        let (heights, open) = spread(&floor, &tops);
        let all: f32 = suns
            .iter()
            .map(|(way, bright)| bright * way.z.max(0.0))
            .sum();
        let mut heat: Vec<f32> = (0..wide * tall)
            .map(|i| {
                if !open[i] || all <= 0.0 {
                    return 0.0;
                }
                let at = floor.middle(i).extend(heights[i] + 0.3);
                let lit: f32 = (suns.iter())
                    .filter(|(way, _)| way.z > 0.0 && lit(&tops, at, *way))
                    .map(|(way, bright)| bright * way.z)
                    .sum();
                IN_SHADE + (1.0 - IN_SHADE) * lit / all
            })
            .collect();
        for _ in 0..MIXES {
            heat = mixed(&heat, wide, tall);
        }
        Some(HeatMap {
            low: floor.low,
            size: UVec2::new(wide as u32, tall as u32),
            cells: (heights.into_iter().zip(heat))
                .map(|(height, heat)| Vec2::new(height, heat))
                .collect(),
        })
    }
}

/// The ground's height at every cell, and whether the cell is open ground. It
/// goes out from the walkable floor over everything drawn that joins it
/// without a wall. A cell with a building on it takes the height beside it.
fn spread(floor: &Grid, tops: &Grid) -> (Vec<f32>, Vec<bool>) {
    let (wide, tall) = (floor.wide, floor.high);
    let mut heights = floor.values.clone();
    let mut open: Vec<bool> = heights.iter().map(|z| !z.is_nan()).collect();
    let mut edge: Vec<usize> = (0..heights.len()).filter(|i| open[*i]).collect();
    while !edge.is_empty() {
        let mut next = Vec::new();
        for i in edge {
            let (x, y) = (i % wide, i / wide);
            let beside = [
                (x > 0).then(|| i - 1),
                (x + 1 < wide).then(|| i + 1),
                (y > 0).then(|| i - wide),
                (y + 1 < tall).then(|| i + wide),
            ];
            for n in beside.into_iter().flatten() {
                if !heights[n].is_nan() {
                    continue;
                }
                let top = tops.values[n];
                let joins = (top - heights[i]).abs() <= STEP_M;
                heights[n] = if joins { top } else { heights[i] };
                // Where nothing is drawn, the ground is taken to go on.
                open[n] = joins || top.is_nan();
                next.push(n);
            }
        }
        edge = next;
    }
    (heights, open)
}

/// Whether the light that comes from `way` reaches `at`.
fn lit(tops: &Grid, at: Vec3, way: Vec3) -> bool {
    (1..160).all(|step| {
        let p = at + way * (step as f32 * 0.75);
        tops.at(p.truncate()).is_none_or(|top| top < p.z)
    })
}

/// Each cell as the mean of the nine round it.
fn mixed(cells: &[f32], wide: usize, tall: usize) -> Vec<f32> {
    (0..cells.len())
        .map(|i| {
            let (x, y) = (i % wide, i / wide);
            let (mut sum, mut count) = (0.0, 0.0);
            for v in y.saturating_sub(1)..=(y + 1).min(tall - 1) {
                for u in x.saturating_sub(1)..=(x + 1).min(wide - 1) {
                    sum += cells[v * wide + u];
                    count += 1.0;
                }
            }
            sum / count
        })
        .collect()
}
