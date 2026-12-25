//! Finds the high edges of an area that the wind tears sand off, while the
//! area loads.
//!
//! The drawn rooms are laid into a map of the highest thing at each place. A
//! cell of the map is a lip when the wind comes to it over a flat top, and
//! what lies behind it is well below. Lips that stand free and high, and
//! corners first, become places (`Place`), some way apart from each other.

use bevy::prelude::*;
use distance::area::Room;

const CELL_M: f32 = 0.25;
const MOST_CELLS: usize = 2800;
/// How far beyond the walkable ground the map reaches, and how high above it
/// a thing still counts.
const MARGIN_M: f32 = 60.0;
const HIGHEST_M: f32 = 90.0;
/// A triangle wider than this is no part of a building or a rock.
const WIDEST_M: f32 = 120.0;
/// How far a lip's cells may lie from its middle.
const HALF_LIP_M: f32 = 3.4;

/// An edge that sand blows off, in game space.
#[derive(Clone, Copy, Debug)]
pub struct Place {
    pub from: Vec3,
    pub to: Vec3,
    pub strength: f32,
    /// How much of each sun's light reaches the sand at the edge, and at a
    /// half and at the end of its way.
    pub lit: [Vec3; 2],
}

/// What an area's file asks for.
#[derive(Clone, Debug)]
pub struct Wanted {
    pub count: usize,
    pub apart_m: f32,
    pub least_height_m: f32,
    pub reach_m: f32,
    /// How long an edge gets where it goes on past what was found, in metres.
    pub edge_m: f32,
    /// Places set by hand, as their two ends and their strength.
    pub added: Vec<(Vec3, Vec3, f32)>,
    /// Where no place is, as a middle and a radius.
    pub kept_free: Vec<(Vec3, f32)>,
}

/// The highest thing at each place, in game space.
pub(crate) struct Tops {
    low: Vec2,
    wide: usize,
    deep: usize,
    z: Vec<f32>,
}

impl Tops {
    pub(crate) fn of(rooms: &[Room], left_out: &dyn Fn(&str) -> bool) -> Option<Tops> {
        let (mut low, mut high) = (Vec3::MAX, Vec3::MIN);
        for corner in rooms.iter().flat_map(|room| &room.floor).flatten() {
            low = low.min(*corner);
            high = high.max(*corner);
        }
        if low.x > high.x {
            return None;
        }
        let from = low.truncate() - MARGIN_M;
        let size = ((high.truncate() + MARGIN_M - from) / CELL_M).ceil();
        let (wide, deep) = (size.x as usize, size.y as usize);
        if wide > MOST_CELLS || deep > MOST_CELLS {
            return None;
        }
        let mut tops = Tops {
            low: from,
            wide,
            deep,
            z: vec![f32::NEG_INFINITY; wide * deep],
        };
        for mesh in rooms.iter().flat_map(|room| &room.meshes) {
            let kept = (mesh.texture.as_deref()).is_some_and(|name| !left_out(name));
            if mesh.moves.is_some() || !kept {
                continue;
            }
            for corners in &mesh.triangles {
                tops.lay(corners, high.z + HIGHEST_M);
            }
        }
        Some(tops)
    }

    /// Lays more triangles over what is there.
    pub(crate) fn lay_all(&mut self, triangles: &[[Vec3; 3]]) {
        for corners in triangles {
            self.lay(corners, f32::INFINITY);
        }
    }

    fn raise(&mut self, x: usize, y: usize, z: f32) {
        if x < self.wide && y < self.deep {
            let top = &mut self.z[y * self.wide + x];
            *top = top.max(z);
        }
    }

    fn lay(&mut self, corners: &[Vec3; 3], highest: f32) {
        let [a, b, c] = corners.map(|p| ((p.truncate() - self.low) / CELL_M).extend(p.z));
        let (low, high) = (a.min(b).min(c), a.max(b).max(c));
        let outside =
            high.x < 0.0 || high.y < 0.0 || low.x >= self.wide as f32 || low.y >= self.deep as f32;
        let widest = (high - low).truncate().max_element();
        if outside || high.z > highest || widest > WIDEST_M / CELL_M {
            return;
        }
        for p in [a, b, c] {
            if p.x >= 0.0 && p.y >= 0.0 {
                self.raise(p.x as usize, p.y as usize, p.z);
            }
        }
        if widest < 1.0 {
            return;
        }
        for (p, q) in [(a, b), (b, c), (c, a)] {
            let steps = ((q - p).truncate().length() * 2.0).ceil().max(1.0);
            for step in 0..=steps as usize {
                let at = p.lerp(q, step as f32 / steps);
                if at.x >= 0.0 && at.y >= 0.0 {
                    self.raise(at.x as usize, at.y as usize, at.z);
                }
            }
        }
        let double = (b - a).truncate().perp_dot((c - a).truncate());
        if double.abs() < 1e-6 {
            return;
        }
        let first = low.max(Vec3::ZERO);
        for y in first.y as usize..=(high.y as usize).min(self.deep - 1) {
            for x in first.x as usize..=(high.x as usize).min(self.wide - 1) {
                let p = Vec2::new(x as f32 + 0.5, y as f32 + 0.5);
                let v = (p - a.truncate()).perp_dot((c - a).truncate()) / double;
                let w = (b - a).truncate().perp_dot(p - a.truncate()) / double;
                if v >= 0.0 && w >= 0.0 && v + w <= 1.0 {
                    self.raise(x, y, a.z + v * (b.z - a.z) + w * (c.z - a.z));
                }
            }
        }
    }

    /// The highest thing at `p`, far below everything where there is none.
    pub(crate) fn at(&self, p: Vec2) -> f32 {
        let cell = ((p - self.low) / CELL_M).floor();
        if cell.min_element() < 0.0 {
            return f32::NEG_INFINITY;
        }
        let (x, y) = (cell.x as usize, cell.y as usize);
        if x >= self.wide || y >= self.deep {
            return f32::NEG_INFINITY;
        }
        self.z[y * self.wide + x]
    }

    /// Whether the light that comes from `way` reaches `p`.
    pub(crate) fn lit(&self, p: Vec3, way: Vec3) -> bool {
        (1..240).all(|step| {
            let at = p + way * (step as f32 * 0.5);
            self.at(at.truncate()) < at.z
        })
    }

    /// The next place of the edge that passes `at`, one cell along `way`.
    fn next_of_edge(&self, at: Vec3, way: Vec2, flow: Vec2) -> Option<Vec3> {
        let beside = at.truncate() + way * CELL_M;
        [2.0_f32, 1.0, 0.0, -1.0, -2.0].iter().find_map(|cells| {
            let p = beside + flow * (*cells * CELL_M);
            let z = self.at(p);
            let edge = (z - at.z).abs() < 0.35 && self.at(p + flow) < z - 1.5;
            edge.then(|| p.extend(z))
        })
    }

    /// How good a lip the cell at `p` is for a wind that blows toward
    /// `flow`, or `None` when it is none.
    fn lip(&self, p: Vec2, flow: Vec2, wanted: &Wanted) -> Option<f32> {
        let z = self.at(p);
        if z == f32::NEG_INFINITY {
            return None;
        }
        let ahead = |m: f32| self.at(p + flow * m);
        // It ends here, and falls away.
        if ahead(0.6) > z - 0.8 || ahead(1.2) > z - 2.0 {
            return None;
        }
        // A flat top lies before it, where sand can lie.
        if [0.3_f32, 0.6].iter().any(|m| (ahead(-m) - z).abs() > 0.3) {
            return None;
        }
        // Nothing stands in the sand's way.
        let steps = (wanted.reach_m / 0.5) as usize;
        if (4..steps).any(|n| ahead(n as f32 * 0.5) > z - 0.6) {
            return None;
        }
        let foot = (0..24).map(|n| ahead(1.0 + n as f32 * 0.25));
        let foot = foot
            .filter(|foot| foot.is_finite())
            .fold(f32::INFINITY, f32::min);
        let height = if foot.is_finite() {
            z - foot
        } else {
            return None;
        };
        if height < wanted.least_height_m {
            return None;
        }
        // The wind reaches it.
        let open = [2.0, 4.0, 7.0, 11.0, 16.0, 23.0, 32.0]
            .iter()
            .filter(|m| ahead(-**m) < z + 0.4 + 0.12 * **m)
            .count() as f32
            / 7.0;
        if open < 0.7 {
            return None;
        }
        let side = flow.perp();
        let corner = [-1.0_f32, 1.0].iter().any(|way| {
            [1.2, 2.0, 2.8]
                .iter()
                .any(|m| self.at(p + side * (*way * *m)) < z - 2.0)
        });
        Some(open + 0.5 * (height / 12.0).min(1.5) + if corner { 1.0 } else { 0.0 })
    }
}

/// The places of an area, the best first. `flow` is the way the wind blows,
/// `suns` the ways toward the suns. All in game space. `left_out` names the
/// textures of what no sand lies on, such as cloth.
pub fn find(
    rooms: &[Room],
    left_out: &dyn Fn(&str) -> bool,
    flow: Vec2,
    suns: [Option<Vec3>; 2],
    wanted: &Wanted,
) -> Vec<Place> {
    let Some(tops) = Tops::of(rooms, left_out) else {
        return Vec::new();
    };
    let middle = |x: usize, y: usize| tops.low + (Vec2::new(x as f32, y as f32) + 0.5) * CELL_M;
    let mut lips: Vec<(f32, Vec3)> = (0..tops.deep)
        .flat_map(|y| (0..tops.wide).map(move |x| (x, y)))
        .filter_map(|(x, y)| {
            let p = middle(x, y);
            Some((tops.lip(p, flow, wanted)?, p.extend(tops.at(p))))
        })
        .collect();
    lips.sort_by(|a, b| b.0.total_cmp(&a.0));
    // How much of each sun reaches the sand on its way from an edge.
    let lit = |from: Vec3, to: Vec3| {
        suns.map(|sun| {
            sun.map_or(Vec3::ZERO, |sun| {
                Vec3::from_array([0.2, 0.5, 1.0].map(|share: f32| {
                    let seen = [0.1, 0.3, 0.5, 0.7, 0.9].iter().filter(|across| {
                        let at =
                            from.lerp(to, **across) + (flow * share * wanted.reach_m).extend(0.15);
                        tops.lit(at, sun)
                    });
                    seen.count() as f32 / 5.0
                }))
            })
        })
    };
    let mut ends: Vec<(Vec3, Vec3, f32)> = wanted.added.clone();
    let free = |p: Vec3, ends: &[(Vec3, Vec3, f32)]| {
        ends.iter()
            .all(|(a, b, _)| p.distance(a.midpoint(*b)) > wanted.apart_m)
            && (wanted.kept_free.iter()).all(|(at, radius)| p.distance(*at) > *radius)
    };
    for (_, lip) in &lips {
        if ends.len() >= wanted.count + wanted.added.len() {
            break;
        }
        if !free(*lip, &ends) {
            continue;
        }
        let near: Vec<Vec3> = (lips.iter().map(|(_, p)| *p))
            .filter(|p| p.truncate().distance(lip.truncate()) < HALF_LIP_M)
            .filter(|p| (p.z - lip.z).abs() < 0.45)
            .collect();
        // The line through them, from the way they are spread.
        let mean = near.iter().sum::<Vec3>() / near.len() as f32;
        let (mut xx, mut xy, mut yy) = (0.0, 0.0, 0.0);
        for p in &near {
            let d = (*p - mean).truncate();
            xx += d.x * d.x;
            xy += d.x * d.y;
            yy += d.y * d.y;
        }
        let way = Vec2::from_angle(0.5 * (2.0 * xy).atan2(xx - yy));
        let (mut from, mut to) = (0.0_f32, 0.0_f32);
        for p in &near {
            let along = (*p - mean).truncate().dot(way);
            from = from.min(along);
            to = to.max(along);
        }
        if near.len() < 5 || to - from < 1.0 {
            continue;
        }
        let end = |along: f32| {
            let p = mean.truncate() + way * along;
            let z = (near.iter())
                .min_by(|a, b| {
                    let far = |q: &Vec3| q.truncate().distance_squared(p);
                    far(a).total_cmp(&far(b))
                })
                .map_or(mean.z, |q| q.z);
            p.extend(z)
        };
        let (mut from, mut to) = (end(from), end(to));
        // The edge goes on to both sides, as far as it is one edge.
        let (mut back, mut on) = (true, true);
        while (back || on) && from.distance(to) < wanted.edge_m {
            if back {
                match tops.next_of_edge(from, -way, flow) {
                    Some(next) => from = next,
                    None => back = false,
                }
            }
            if on {
                match tops.next_of_edge(to, way, flow) {
                    Some(next) => to = next,
                    None => on = false,
                }
            }
        }
        // Nobody would see sand that flies in the shade all the way.
        let light: Vec3 = lit(from, to).into_iter().sum();
        if suns.iter().any(Option::is_some) && light.max_element() < 0.35 {
            continue;
        }
        ends.push((from, to, 1.0));
    }
    ends.into_iter()
        .map(|(from, to, strength)| Place {
            from,
            to,
            strength,
            lit: lit(from, to),
        })
        .collect()
}
