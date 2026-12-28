//! Where the playable ground ends, how far the drawn ground goes on beyond
//! it, and what can be seen from it.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use bevy::math::{Vec2, Vec3};

use crate::area::{Area, Mesh, Room};

/// The eye of a standing character over its soles (metres).
pub const EYE_M: f32 = 1.7;

/// The highest the view gets over the ground: the camera behind a character
/// at the top of the third rank of Force Jump, which reaches a ledge of
/// 10.6 m (`kjk collision audit`).
pub const JUMP_EYE_M: f32 = 13.0;

/// A field of numbers seen from above, one a cell. A cell without one is NaN.
pub struct Grid {
    pub low: Vec2,
    pub cell: f32,
    pub wide: usize,
    pub high: usize,
    pub values: Vec<f32>,
}

impl Grid {
    pub fn new(low: Vec2, high: Vec2, cell: f32) -> Grid {
        let size = ((high - low) / cell).ceil().max(Vec2::ONE);
        let (wide, tall) = (size.x as usize + 1, size.y as usize + 1);
        Grid {
            low,
            cell,
            wide,
            high: tall,
            values: vec![f32::NAN; wide * tall],
        }
    }

    pub fn index(&self, at: Vec2) -> Option<usize> {
        let cell = ((at - self.low) / self.cell).floor();
        (cell.x >= 0.0
            && cell.y >= 0.0
            && (cell.x as usize) < self.wide
            && (cell.y as usize) < self.high)
            .then(|| cell.y as usize * self.wide + cell.x as usize)
    }

    pub fn at(&self, at: Vec2) -> Option<f32> {
        (self.index(at).map(|i| self.values[i])).filter(|v| !v.is_nan())
    }

    pub fn middle(&self, i: usize) -> Vec2 {
        self.low + (Vec2::new((i % self.wide) as f32, (i / self.wide) as f32) + 0.5) * self.cell
    }

    /// The cells at the outer end of what is laid in.
    pub fn rim_cells(&self) -> Vec<usize> {
        let outside = self.outside();
        (0..self.values.len())
            .filter(|i| !self.values[*i].is_nan() && self.beside(*i).any(|beside| outside[beside]))
            .collect()
    }

    /// Lays a triangle in, keeping the highest height of each cell.
    pub fn lay(&mut self, [a, b, c]: [Vec3; 3]) {
        let low = a.min(b).min(c).truncate();
        let high = a.max(b).max(c).truncate();
        let first = ((low - self.low) / self.cell).floor().max(Vec2::ZERO);
        let last = ((high - self.low) / self.cell).floor();
        if last.x < 0.0 || last.y < 0.0 {
            return;
        }
        for y in first.y as usize..=(last.y as usize).min(self.high - 1) {
            for x in first.x as usize..=(last.x as usize).min(self.wide - 1) {
                let i = y * self.wide + x;
                if let Some(z) = height_in([a, b, c], self.middle(i)) {
                    self.values[i] = self.values[i].max(z);
                }
            }
        }
    }

    /// Lays in points all over a triangle, so that an upright wall counts,
    /// which has no area from above.
    fn lay_upright(&mut self, [a, b, c]: [Vec3; 3]) {
        let longest = a.distance(b).max(b.distance(c)).max(c.distance(a));
        let steps = (longest / (self.cell * 0.5)).ceil().clamp(1.0, 2000.0) as usize;
        for i in 0..=steps {
            for j in 0..=steps - i {
                let share = |n: usize| n as f32 / steps as f32;
                let at = a + (b - a) * share(i) + (c - a) * share(j);
                if let Some(i) = self.index(at.truncate()) {
                    self.values[i] = self.values[i].max(at.z);
                }
            }
        }
    }

    /// The cells without a number that join the grid's border. The others lie
    /// in holes, such as a pool or the floor of a building.
    pub fn outside(&self) -> Vec<bool> {
        let mut outside = vec![false; self.values.len()];
        let mut stack: Vec<usize> = (0..self.values.len())
            .filter(|i| {
                let (x, y) = (i % self.wide, i / self.wide);
                x == 0 || y == 0 || x == self.wide - 1 || y == self.high - 1
            })
            .collect();
        while let Some(i) = stack.pop() {
            if outside[i] || !self.values[i].is_nan() {
                continue;
            }
            outside[i] = true;
            stack.extend(self.beside(i));
        }
        outside
    }

    fn beside(&self, i: usize) -> impl Iterator<Item = usize> + use<> {
        let (x, y, wide, high) = (i % self.wide, i / self.wide, self.wide, self.high);
        [
            (x > 0).then(|| i - 1),
            (x + 1 < wide).then(|| i + 1),
            (y > 0).then(|| i - wide),
            (y + 1 < high).then(|| i + wide),
        ]
        .into_iter()
        .flatten()
    }
}

fn height_in([a, b, c]: [Vec3; 3], at: Vec2) -> Option<f32> {
    let (ab, ac, ap) = ((b - a).truncate(), (c - a).truncate(), at - a.truncate());
    let area = ab.perp_dot(ac);
    if area.abs() < 1e-9 {
        return None;
    }
    let (v, w) = (ap.perp_dot(ac) / area, ab.perp_dot(ap) / area);
    (v >= -1e-4 && w >= -1e-4 && v + w <= 1.0002).then_some(a.z + (b.z - a.z) * v + (c.z - a.z) * w)
}

/// A place on the line where the playable ground ends.
#[derive(Clone, Copy)]
pub struct Edge {
    pub at: Vec3,
    /// The way out of the level.
    pub out: Vec2,
}

/// What a mesh of the level is to the far view.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// It carries the playable ground's texture.
    Ground,
    /// A wall or a lid of painted surroundings, in a room nobody walks in and
    /// at least as long as the playable ground.
    Backdrop,
    /// A clip flies it through the level or around it.
    Moving,
    Thing,
}

pub struct Ground {
    /// The walkable faces that the entry's face joins.
    pub walk: Vec<[Vec3; 3]>,
    /// How many walkable faces it does not join.
    pub apart: usize,
    /// The outer end of the playable ground, in pieces `[from, to]`.
    pub outline: Vec<([Vec3; 2], Vec2)>,
    /// The ends around what stands inside the playable ground.
    pub inner: Vec<[Vec3; 2]>,
    /// The outer end, one place every few metres.
    pub edges: Vec<Edge>,
    pub walk_grid: Grid,
    /// The drawn ground's height, and the height of everything drawn but
    /// the backdrop and what moves.
    pub drawn: Grid,
    pub solid: Grid,
    pub kinds: Vec<Vec<Kind>>,
    /// The places a player can stand on, a few metres apart, at their soles.
    pub stands: Vec<Vec3>,
    /// Where the drawn ground ends.
    pub rim: Vec<Vec3>,
}

/// The metres between two places of `Ground::edges`.
pub const EDGE_STEP_M: f32 = 5.0;
const STAND_STEP_M: f32 = 6.0;
const RIM_STEP_M: f32 = 8.0;

impl Ground {
    pub fn of(area: &Area) -> Result<Ground, String> {
        Ground::with(area, &[])
    }

    /// `also` names textures that are ground too, wherever they lie.
    pub fn with(area: &Area, also: &[String]) -> Result<Ground, String> {
        let faces: Vec<[Vec3; 3]> = (area.rooms.iter())
            .flat_map(|room| room.floor.iter().copied())
            .collect();
        let start = (faces.iter().enumerate())
            .min_by(|(_, a), (_, b)| gap_to(a, area.entry).total_cmp(&gap_to(b, area.entry)))
            .map(|(i, _)| i)
            .ok_or("the level has no walkable ground")?;
        let mut by_side: HashMap<Side, Vec<usize>> = HashMap::new();
        for (i, face) in faces.iter().enumerate() {
            for side in sides(face) {
                by_side.entry(side).or_default().push(i);
            }
        }
        let mut reached = vec![false; faces.len()];
        let mut stack = vec![start];
        while let Some(i) = stack.pop() {
            if std::mem::replace(&mut reached[i], true) {
                continue;
            }
            stack.extend(
                sides(&faces[i])
                    .iter()
                    .flat_map(|side| by_side[side].iter().copied()),
            );
        }
        let walk: Vec<[Vec3; 3]> = (faces.iter().zip(&reached))
            .filter(|(_, reached)| **reached)
            .map(|(face, _)| *face)
            .collect();
        let (low, high) = span(walk.iter().flatten().copied());
        let margin = Vec2::splat(4.0);
        let mut walk_grid = Grid::new(low.truncate() - margin, high.truncate() + margin, 0.5);
        for face in &walk {
            walk_grid.lay(*face);
        }

        let longest = (high - low).truncate().max_element();
        let mut on_floor: BTreeMap<&str, f32> = BTreeMap::new();
        for (texture, triangle) in (area.rooms.iter())
            .flat_map(|room| &room.meshes)
            .flat_map(|m| {
                m.triangles
                    .iter()
                    .map(|t| (m.texture.as_deref().unwrap_or(""), t))
            })
        {
            let middle = (triangle[0] + triangle[1] + triangle[2]) / 3.0;
            if (walk_grid.at(middle.truncate())).is_some_and(|z| (z - middle.z).abs() < 0.5) {
                *on_floor.entry(texture).or_insert(0.0) += flat_area(triangle);
            }
        }
        let floor_area: f32 = walk.iter().map(flat_area).sum();
        let ground_textures: BTreeSet<&str> = (on_floor.into_iter())
            .filter(|(_, area)| *area >= floor_area * 0.05)
            .map(|(texture, _)| texture)
            .collect();
        let kind = |room: &Room, mesh: &Mesh| {
            let size = (mesh.high - mesh.low).max_element();
            let texture = mesh.texture.as_deref().unwrap_or("");
            if also.iter().any(|name| name.eq_ignore_ascii_case(texture)) {
                Kind::Ground
            } else if room.floor.is_empty() && size >= longest {
                Kind::Backdrop
            } else if mesh.moves.is_some() && room.floor.is_empty() {
                Kind::Moving
            } else if ground_textures.contains(texture) {
                Kind::Ground
            } else {
                Kind::Thing
            }
        };
        let kinds: Vec<Vec<Kind>> = (area.rooms.iter())
            .map(|room| room.meshes.iter().map(|mesh| kind(room, mesh)).collect())
            .collect();
        let meshes = || {
            (area.rooms.iter().zip(&kinds))
                .flat_map(|(room, kinds)| room.meshes.iter().zip(kinds.iter().copied()))
        };
        let solids = || meshes().filter(|(_, k)| matches!(k, Kind::Ground | Kind::Thing));
        let (all_low, all_high) = span(
            solids()
                .flat_map(|(mesh, _)| [mesh.low, mesh.high])
                .chain([low, high]),
        );
        let new = || {
            Grid::new(
                all_low.truncate() - margin,
                all_high.truncate() + margin,
                1.0,
            )
        };
        let (mut drawn, mut solid) = (new(), new());
        for (mesh, kind) in solids() {
            for triangle in &mesh.triangles {
                solid.lay(*triangle);
                if kind == Kind::Ground {
                    drawn.lay(*triangle);
                } else {
                    solid.lay_upright(*triangle);
                }
            }
        }

        let outside = walk_grid.outside();
        let mut counts: HashMap<Side, usize> = HashMap::new();
        for side in walk.iter().flat_map(sides) {
            *counts.entry(side).or_insert(0) += 1;
        }
        let (mut outline, mut inner) = (Vec::new(), Vec::new());
        for face in &walk {
            for (n, side) in sides(face).iter().enumerate() {
                let (a, b, c) = (face[n], face[(n + 1) % 3], face[(n + 2) % 3]);
                let along = (b - a).truncate();
                if counts[side] != 1 || along.length() < 0.01 {
                    continue;
                }
                let mut out = along.perp().normalize();
                if out.dot((c - a).truncate()) > 0.0 {
                    out = -out;
                }
                let beyond = (a.midpoint(b)).truncate() + out * 0.9;
                match walk_grid.index(beyond) {
                    Some(i) if !walk_grid.values[i].is_nan() => {}
                    Some(i) if !outside[i] => inner.push([a, b]),
                    _ => outline.push(([a, b], out)),
                }
            }
        }
        let mut edges: Vec<Edge> = Vec::new();
        for ([a, b], out) in &outline {
            let pieces = (a.distance(*b) / 1.0).ceil().max(1.0) as usize;
            for i in 0..pieces {
                let at = a.lerp(*b, (i as f32 + 0.5) / pieces as f32);
                if edges.iter().all(|edge| edge.at.distance(at) >= EDGE_STEP_M) {
                    edges.push(Edge { at, out: *out });
                }
            }
        }

        let mut stands = Vec::new();
        let steps = (high - low) / STAND_STEP_M;
        for y in 0..=steps.y as usize {
            for x in 0..=steps.x as usize {
                let at = low.truncate() + Vec2::new(x as f32, y as f32) * STAND_STEP_M;
                if let Some(z) = walk_grid.at(at) {
                    stands.push(at.extend(z));
                }
            }
        }

        let outside = drawn.outside();
        let mut rim: Vec<Vec3> = Vec::new();
        for i in 0..drawn.values.len() {
            let z = drawn.values[i];
            if z.is_nan() || !drawn.beside(i).any(|beside| outside[beside]) {
                continue;
            }
            let at = drawn.middle(i).extend(z);
            if rim.iter().all(|had| had.distance(at) >= RIM_STEP_M) {
                rim.push(at);
            }
        }
        Ok(Ground {
            apart: faces.len() - walk.len(),
            walk,
            outline,
            inner,
            edges,
            walk_grid,
            drawn,
            solid,
            kinds,
            stands,
            rim,
        })
    }

    /// The corners of the box around the playable ground.
    pub fn span(&self) -> (Vec3, Vec3) {
        span(self.walk.iter().flatten().copied())
    }

    pub fn middle(&self) -> Vec2 {
        let (low, high) = self.span();
        low.midpoint(high).truncate()
    }

    /// Whether an eye at `eye` sees `target`, past everything drawn but the
    /// backdrop.
    pub fn sees(&self, eye: Vec3, target: Vec3) -> bool {
        let way = target - eye;
        let far = way.truncate().length();
        let steps = ((far - 2.0).max(0.0) * 2.0) as usize;
        (2..=steps).all(|step| {
            let at = eye + way * (step as f32 * 0.5 / far);
            self.solid.at(at.truncate()).is_none_or(|z| z <= at.z)
        })
    }

    /// The angle over the horizontal (degrees) up to which what is drawn,
    /// but the backdrop, covers the view from an eye over `soles` toward
    /// `bearing`.
    pub fn covered(&self, soles: Vec3, bearing: f32) -> f32 {
        let way = Vec2::from_angle(bearing.to_radians());
        let far = self.solid.wide.max(self.solid.high) * 3 / 2;
        let steepest = (2..far)
            .filter_map(|step| {
                let z = self.solid.at(soles.truncate() + way * step as f32)?;
                Some((z - soles.z - EYE_M) / step as f32)
            })
            .fold(f32::MIN, f32::max);
        steepest.max(-1.0).atan().to_degrees()
    }

    /// What is drawn from `edge` outward.
    pub fn beyond(&self, edge: &Edge) -> Beyond {
        let mut end = 0.0;
        let mut heights = Vec::new();
        let mut gap = 0;
        for step in 1..self.drawn.wide.max(self.drawn.high) {
            let at = edge.at.truncate() + edge.out * step as f32;
            match self.drawn.at(at) {
                Some(z) => {
                    end = step as f32;
                    heights.push((step as f32, z - edge.at.z));
                    gap = 0;
                }
                None if self.solid.at(at).is_some() => gap = 0,
                None => gap += 1,
            }
            if gap > 3 {
                break;
            }
        }
        let highest = (heights.iter().copied())
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .unwrap_or((0.0, 0.0));
        let last = heights.last().map_or(0.0, |(_, z)| *z);
        Beyond {
            ground_m: end,
            end_height_m: last,
            crest_m: highest.1,
            crest_at_m: highest.0,
        }
    }
}

/// The drawn ground beyond one place of the edge. Heights are over the edge.
pub struct Beyond {
    pub ground_m: f32,
    pub end_height_m: f32,
    pub crest_m: f32,
    pub crest_at_m: f32,
}

type Side = [[i32; 3]; 2];

/// A face's three sides, each named by its ends to the nearest 2 cm.
fn sides(face: &[Vec3; 3]) -> [Side; 3] {
    let name = |p: Vec3| (p * 50.0).round().to_array().map(|v| v as i32);
    let side = |a: Vec3, b: Vec3| {
        let (a, b) = (name(a), name(b));
        if a <= b { [a, b] } else { [b, a] }
    };
    [
        side(face[0], face[1]),
        side(face[1], face[2]),
        side(face[2], face[0]),
    ]
}

fn flat_area([a, b, c]: &[Vec3; 3]) -> f32 {
    ((*b - *a).truncate().perp_dot((*c - *a).truncate())).abs() * 0.5
}

fn gap_to(face: &[Vec3; 3], at: Vec3) -> f32 {
    match height_in(*face, at.truncate()) {
        Some(z) => (z - at.z).abs(),
        None => 10.0 + ((face[0] + face[1] + face[2]) / 3.0).distance(at),
    }
}

pub fn span(points: impl Iterator<Item = Vec3>) -> (Vec3, Vec3) {
    points.fold((Vec3::MAX, Vec3::MIN), |(l, h), p| (l.min(p), h.max(p)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn square(from: Vec2, side: f32, z: f32) -> Vec<[Vec3; 3]> {
        let at = |x: f32, y: f32| (from + Vec2::new(x, y) * side).extend(z);
        vec![
            [at(0.0, 0.0), at(1.0, 0.0), at(1.0, 1.0)],
            [at(0.0, 0.0), at(1.0, 1.0), at(0.0, 1.0)],
        ]
    }

    /// 40 m of playable ground in the middle of 100 m of drawn ground.
    fn area() -> Area {
        let drawn = square(Vec2::splat(-30.0), 100.0, 0.0);
        let (low, high) = span(drawn.iter().flatten().copied());
        Area {
            game: "k1".into(),
            module: "test".into(),
            entry: Vec3::new(20.0, 20.0, 0.0),
            entry_bearing: 0.0,
            rooms: vec![Room {
                name: "test_01".into(),
                floor: square(Vec2::ZERO, 40.0, 0.0),
                meshes: vec![Mesh {
                    node: "ground".into(),
                    texture: Some("sand".into()),
                    mean: [0; 3],
                    picture: None,
                    uvs: vec![[Vec2::ZERO; 3]; drawn.len()],
                    triangles: drawn,
                    moves: None,
                    low,
                    high,
                }],
            }],
        }
    }

    #[test]
    fn the_edge_is_the_playable_grounds_and_the_drawn_ground_goes_on() {
        let ground = Ground::of(&area()).expect("the level has ground");
        assert_eq!(ground.outline.len(), 4);
        assert!(ground.inner.is_empty());
        assert_eq!(ground.kinds, vec![vec![Kind::Ground]]);
        for edge in &ground.edges {
            let beyond = ground.beyond(edge);
            assert!(
                (29.0..=31.0).contains(&beyond.ground_m),
                "{}",
                beyond.ground_m
            );
        }
    }

    #[test]
    fn a_wall_hides_what_is_behind_it() {
        let mut area = area();
        let ground = Ground::of(&area).expect("the level has ground");
        let (here, there) = (Vec3::new(20.0, 20.0, EYE_M), Vec3::new(69.0, 20.5, 0.0));
        assert!(ground.sees(here, there));
        // An upright wall, which has no area from above.
        let wall = [
            Vec3::new(50.0, -20.0, 0.0),
            Vec3::new(50.0, 60.0, 0.0),
            Vec3::new(50.0, 20.0, 20.0),
        ];
        let (low, high) = span(wall.into_iter());
        area.rooms[0].meshes.push(Mesh {
            node: "wall".into(),
            texture: Some("brick".into()),
            mean: [0; 3],
            picture: None,
            triangles: vec![wall],
            uvs: vec![[Vec2::ZERO; 3]],
            moves: None,
            low,
            high,
        });
        let ground = Ground::of(&area).expect("the level has ground");
        assert!(!ground.sees(here, there));
        assert!(ground.covered(here - Vec3::Z * EYE_M, 0.0) > 5.0);
    }
}
