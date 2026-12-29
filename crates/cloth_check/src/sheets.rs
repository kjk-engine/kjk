//! The layers of a garment that come through each other.
//!
//! Loose cloth is drawn with an outer side and an inner side, and a sheet can lie on another
//! sheet, such as a pocket on a skirt. This measure looks at the same views as `seen`.
//! It counts the dots where the inner side of a sheet lies outside of its own outer side,
//! and the dots where a sheet comes through the one that covers it at rest.

use std::collections::HashMap;

use glam::Vec3;

use crate::seen::{Kind, Mesh, SAME, SIZE, Side, fill};

/// A sheet covers another one at rest when it lies at most this far above it, in metres.
const COVERS: f32 = 0.015;

/// An inner side that lies less than this outside of the outer side throws no shadow on it, in
/// metres. The game compares depths in a shadow picture with a margin of 0.002 of the picture's
/// depth. This margin is 4 mm for a person, and the light can fall in at an angle.
const SHADES: f32 = 0.002;

/// No sheet, or no triangle.
const NONE: u16 = u16::MAX;

/// How many layers of cloth count at a dot, and a place without a layer.
const DEEP: usize = 6;
const EMPTY: (f32, bool) = (f32::MIN, false);

/// A triangle of the loose cloth.
#[derive(Debug, Clone, Copy)]
struct Flap {
    mesh: usize,
    corners: [u32; 3],
    guide: u16,
    /// The sheet that it belongs to, and the sheet that covers it at rest.
    sheet: u16,
    cover: u16,
    /// Whether it belongs to the outer side of the cloth.
    outer: bool,
}

/// The loose cloth of a garment as sheets.
pub struct Sheets {
    flaps: Vec<Flap>,
    /// For each sheet, whether it covers another one.
    covers: Vec<bool>,
}

/// The nearest thing at each dot, and its number.
struct Near(Vec<(f32, u16)>);

impl Near {
    fn new() -> Near {
        Near(vec![(f32::MIN, NONE); SIZE * SIZE])
    }

    fn take(&mut self, at: usize, depth: f32, what: u16) {
        if depth > self.0[at].0 {
            self.0[at] = (depth, what);
        }
    }
}

/// The pictures that are used again from frame to frame.
pub struct Leaves {
    /// The triangles that face the viewer, and those that face away, with their numbers.
    front: Near,
    back: Near,
    /// The sheets that cover others, and the triangles that are covered, with the number of
    /// the cover.
    cover: Near,
    under: Near,
    /// What is wrong at each dot.
    pub wrong: Vec<Wrong>,
    /// The nearest layers of loose cloth that face the viewer at each dot, the nearest first,
    /// and whether each is an inner side.
    layers: Vec<[(f32, bool); DEEP]>,
    /// The dots where the cloth comes through itself (`Sheets::folds`).
    pub folds: Vec<bool>,
    /// The dots that have a layer.
    drawn: Vec<u32>,
    list: Vec<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wrong {
    Nothing,
    /// The inner side lies outside, but so little that nobody sees it.
    Hardly,
    Inner,
    Sheet,
}

impl Leaves {
    pub fn new() -> Leaves {
        Leaves {
            front: Near::new(),
            back: Near::new(),
            cover: Near::new(),
            under: Near::new(),
            wrong: vec![Wrong::Nothing; SIZE * SIZE],
            layers: vec![[EMPTY; DEEP]; SIZE * SIZE],
            folds: vec![false; SIZE * SIZE],
            drawn: Vec::new(),
            list: Vec::new(),
        }
    }
}

impl Sheets {
    /// Finds the sheets among the triangles that the game draws. `place` gives the place of
    /// a point of a mesh at rest.
    pub fn new(meshes: &[Mesh], place: impl Fn(usize, u32) -> Vec3) -> Sheets {
        let mut flaps = Vec::new();
        let mut ids: HashMap<[i32; 3], usize> = HashMap::new();
        let mut above: Vec<usize> = Vec::new();
        fn top(above: &mut [usize], mut k: usize) -> usize {
            while above[k] != k {
                above[k] = above[above[k]];
                k = above[k];
            }
            k
        }
        let mut first = Vec::new();
        for mesh in meshes {
            for &(corners, kind) in &mesh.triangles {
                let (guide, out) = match kind {
                    Kind::Outer(guide) => (guide, true),
                    Kind::Lining(guide) => (guide, false),
                    _ => continue,
                };
                // Points at the same place belong together.
                let own = corners.map(|k| {
                    let key = (place(mesh.mesh, k) * 2e4).round().as_ivec3().to_array();
                    *ids.entry(key).or_insert_with(|| {
                        above.push(above.len());
                        above.len() - 1
                    })
                });
                for pair in [[own[0], own[1]], [own[0], own[2]]] {
                    let [a, b] = pair.map(|k| top(&mut above, k));
                    above[a] = b;
                }
                first.push(own[0]);
                flaps.push(Flap {
                    mesh: mesh.mesh,
                    corners,
                    guide: u16::from(guide),
                    sheet: NONE,
                    cover: NONE,
                    outer: out,
                });
            }
        }
        let mut numbers: HashMap<usize, u16> = HashMap::new();
        for (flap, k) in flaps.iter_mut().zip(first) {
            let next = numbers.len() as u16;
            flap.sheet = *numbers.entry(top(&mut above, k)).or_insert(next);
        }
        let mut covers = vec![false; numbers.len()];
        let rest: Vec<([Vec3; 3], Vec3, Vec3)> = (flaps.iter())
            .map(|flap| {
                let p = flap.corners.map(|k| place(flap.mesh, k));
                let way = (p[1] - p[0]).cross(p[2] - p[0]).normalize_or_zero();
                (p, (p[0] + p[1] + p[2]) / 3.0, way)
            })
            .collect();
        for k in 0..flaps.len() {
            if !flaps[k].outer {
                continue;
            }
            let (_, middle, way) = rest[k];
            let mut best = COVERS;
            for (j, (p, _, other)) in rest.iter().enumerate() {
                if flaps[j].sheet == flaps[k].sheet || !flaps[j].outer || other.dot(way) < 0.3 {
                    continue;
                }
                let up = (p[0] - middle).dot(*other) / other.dot(way);
                if !(0.0..best).contains(&up) {
                    continue;
                }
                let hit = middle + way * up;
                let inside =
                    (0..3).all(|i| (p[(i + 1) % 3] - p[i]).cross(hit - p[i]).dot(*other) >= 0.0);
                if inside {
                    best = up;
                    flaps[k].cover = flaps[j].sheet;
                }
            }
            if flaps[k].cover != NONE {
                covers[usize::from(flaps[k].cover)] = true;
            }
        }
        Sheets { flaps, covers }
    }

    /// The number of sheets, and of triangles that lie below another sheet at rest.
    pub fn count(&self) -> (usize, usize) {
        let under = self.flaps.iter().filter(|flap| flap.cover != NONE).count();
        (self.covers.len(), under)
    }

    /// Looks at one side. `hidden` tells what depth lies in front of the cloth at a dot. Gives
    /// the dots with an inner side that one sees outside, the dots with a sheet that comes
    /// through another one, and all dots with an inner side outside.
    pub fn look(
        &self,
        leaves: &mut Leaves,
        posed: &[Vec<(Vec3, Vec3)>],
        side: &Side,
        hidden: impl Fn(usize) -> f32,
    ) -> [usize; 3] {
        let Leaves {
            front,
            back,
            cover,
            under,
            wrong,
            list,
            ..
        } = leaves;
        for near in [&mut *front, back, cover, under] {
            near.0.fill((f32::MIN, NONE));
        }
        wrong.fill(Wrong::Nothing);
        for (number, flap) in self.flaps.iter().enumerate() {
            let number = number as u16;
            let p = (flap.corners).map(|k| side.at(posed[flap.mesh][k as usize].0));
            // Y goes down in the picture, so a triangle that faces the viewer has an area
            // below 0.
            let area =
                (p[1].x - p[0].x) * (p[2].y - p[0].y) - (p[1].y - p[0].y) * (p[2].x - p[0].x);
            if area >= 0.0 {
                fill(p, |at, z, _| back.take(at, z, number));
                continue;
            }
            let covers = self.covers[usize::from(flap.sheet)];
            fill(p, |at, z, _| {
                front.take(at, z, number);
                if covers {
                    cover.take(at, z, flap.sheet);
                }
                if flap.cover != NONE {
                    under.take(at, z, flap.cover);
                }
            });
        }
        // How far the covered sheet lies in front of its cover at a dot.
        let gap = |at: usize| {
            let ((low, of), (high, sheet)) = (under.0[at], cover.0[at]);
            (of != NONE && of == sheet && (low - high).abs() < SAME).then_some(low - high)
        };
        let mut found = [0, 0, 0];
        for (at, wrong) in wrong.iter_mut().enumerate() {
            let ((out, one), (inside, two)) = (front.0[at], back.0[at]);
            if one == NONE || two == NONE || inside <= out.max(hidden(at)) || inside - out > SAME {
                continue;
            }
            let (one, two) = (self.flaps[usize::from(one)], self.flaps[usize::from(two)]);
            if one.guide != two.guide {
                continue;
            }
            found[2] += 1;
            // The game does not draw a triangle from behind. So the viewer sees the inner side
            // where the outer side is turned around, and otherwise only its shadow.
            let turned = two.outer && !one.outer;
            *wrong = Wrong::Hardly;
            if turned || inside - out > SHADES {
                *wrong = Wrong::Inner;
                found[0] += 1;
            }
        }
        // A covered sheet counts where its spot ends at a line at which the two cross.
        let mut done = vec![false; SIZE * SIZE];
        for start in 0..SIZE * SIZE {
            if done[start] || !gap(start).is_some_and(|gap| gap > 0.0) {
                continue;
            }
            list.clear();
            list.push(start as u32);
            done[start] = true;
            let (mut next, mut crosses) = (0, false);
            while let Some(&at) = list.get(next) {
                next += 1;
                let at = at as usize;
                let (x, y) = (at % SIZE, at / SIZE);
                let around = [
                    (x > 0).then(|| at - 1),
                    (x + 1 < SIZE).then(|| at + 1),
                    (y > 0).then(|| at - SIZE),
                    (y + 1 < SIZE).then(|| at + SIZE),
                ];
                for to in around.into_iter().flatten() {
                    let near = (under.0[at].0 - under.0[to].0).abs() < SAME;
                    match gap(to).filter(|_| near) {
                        Some(gap) if gap <= 0.0 => crosses = true,
                        Some(_) if !done[to] => {
                            done[to] = true;
                            list.push(to as u32);
                        }
                        _ => {}
                    }
                }
            }
            if crosses {
                for at in list.iter().map(|&at| at as usize) {
                    if under.0[at].0 > hidden(at) {
                        wrong[at] = Wrong::Sheet;
                        found[1] += 1;
                    }
                }
            }
        }
        found
    }

    /// Counts the dots where a fold of the cloth comes through the cloth in front of it. The
    /// viewer then sees the inner side as a hole with a torn edge. Such a dot shows an inner
    /// side, an outer side that faces the viewer lies close behind it, and its spot ends at a
    /// line where the two layers change their order. A hem that is turned over crosses nothing.
    pub fn folds(
        &self,
        leaves: &mut Leaves,
        posed: &[Vec<(Vec3, Vec3)>],
        side: &Side,
        hidden: impl Fn(usize) -> f32,
    ) -> usize {
        let Leaves {
            layers,
            folds,
            drawn,
            list,
            ..
        } = leaves;
        for at in drawn.drain(..).map(|at| at as usize) {
            layers[at] = [EMPTY; DEEP];
            folds[at] = false;
        }
        for flap in &self.flaps {
            let p = (flap.corners).map(|k| side.at(posed[flap.mesh][k as usize].0));
            let area =
                (p[1].x - p[0].x) * (p[2].y - p[0].y) - (p[1].y - p[0].y) * (p[2].x - p[0].x);
            if area >= 0.0 {
                continue;
            }
            fill(p, |at, z, _| {
                let own = &mut layers[at];
                if own[0].0 == f32::MIN {
                    drawn.push(at as u32);
                }
                if z > own[DEEP - 1].0 {
                    let k = own.iter().position(|layer| z > layer.0).unwrap_or(DEEP - 1);
                    own.copy_within(k..DEEP - 1, k + 1);
                    own[k] = (z, !flap.outer);
                }
            });
        }
        // The layer that the viewer sees, and whether an outer side lies close behind an inner one.
        let sees = |at: usize| Some(layers[at][0]).filter(|(z, _)| *z > hidden(at));
        let over = |at: usize| {
            sees(at).is_some_and(|(z, inner)| {
                inner && (layers[at][1..].iter()).any(|(low, inner)| !inner && z - low < SAME)
            })
        };
        let behind = |at: usize, inner: bool, near: f32| {
            (layers[at][1..].iter()).any(|(z, own)| *own == inner && (z - near).abs() < SAME)
        };
        list.clear();
        for at in drawn.iter().map(|&at| at as usize) {
            let right = (at % SIZE + 1 < SIZE).then_some(at + 1);
            let below = (at / SIZE + 1 < SIZE).then_some(at + SIZE);
            for to in [right, below].into_iter().flatten() {
                let (Some(one), Some(two)) = (sees(at), sees(to)) else {
                    continue;
                };
                let (a, z, b, far) = match (one.1, two.1) {
                    (true, false) => (at, one.0, to, two.0),
                    (false, true) => (to, two.0, at, one.0),
                    _ => continue,
                };
                if over(a) && behind(a, false, far) && behind(b, true, z) && !folds[a] {
                    folds[a] = true;
                    list.push(a as u32);
                }
            }
        }
        let mut next = 0;
        while let Some(&at) = list.get(next) {
            next += 1;
            let at = at as usize;
            let (x, y) = (at % SIZE, at / SIZE);
            let around = [
                (x > 0).then(|| at - 1),
                (x + 1 < SIZE).then(|| at + 1),
                (y > 0).then(|| at - SIZE),
                (y + 1 < SIZE).then(|| at + SIZE),
            ];
            for to in around.into_iter().flatten() {
                if !folds[to] && over(to) && (layers[to][0].0 - layers[at][0].0).abs() < SAME {
                    folds[to] = true;
                    list.push(to as u32);
                }
            }
        }
        list.len()
    }
}
