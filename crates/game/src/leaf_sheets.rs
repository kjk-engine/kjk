//! The simple form of a mesh of leaves. Each leaf, a sheet of many triangles
//! that covers a piece of the picture, becomes a short strip that follows its
//! bend, with two triangles a step. A flat leaf takes one step, and a thin stalk
//! may be left out.
//!
//! The mesh alone decides. For each number of steps the detail that is lost is
//! measured: how far the leaf's points lie from the strip. More steps cost more
//! triangles far away, but less detail is lost, so the plant can take its simple
//! form nearer. The form that sends the fewest triangles over a field of the
//! plant is taken (`cost`). A mesh that gains too little keeps its full form.
//!
//! The new leaves are made larger or smaller until the plant hides as much as
//! before. The blades of grass have a form of their own (`grass_blades`'s
//! `simple`).

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use bevy::prelude::*;

/// The most steps of one leaf.
const MOST_STEPS: usize = 8;
/// A plant takes its simple form where the detail it loses is this many pixels
/// large.
const LOST_PX: f32 = 0.5;
/// The switch to the simple form is a leaf's width in pixels (`flora_cull`'s
/// `LEAF_SIMPLE_PX`, 4), so a plant counts as one with leaves this many times
/// as wide as its lost detail.
const LEAF_OF_DETAIL: f32 = 4.0 / LOST_PX;
/// The field `cost` stands for: how far its plants reach (metres), and the
/// pixels a metre covers at one metre (1080 lines at 60 degrees).
const FIELD_M: f32 = 40.0;
const FIELD_PX: f32 = 935.0;
/// The simple form must save at least a fifth of the field's triangles.
const WORTH: f32 = 0.8;
/// How many limits of lost detail are tried, each this many times the last.
const LIMITS: usize = 16;
const LIMIT_STEP: f32 = 1.25;
/// The squares along one side of the grid that `hidden` draws on.
const GRID: usize = 160;
/// The rounds in which the new leaves' size is matched, and how far it may go.
const ROUNDS: usize = 4;
const SHRINKS: f32 = 0.7;
const GROWS: f32 = 1.6;

/// A mesh as three corners a triangle, with each corner's place and its place
/// on the picture.
#[derive(Clone, Copy)]
pub struct Triangles<'a> {
    pub places: &'a [[f32; 3]],
    pub uvs: &'a [[f32; 2]],
}

/// The simple form of a mesh, also of one made of strips
/// (`grass_blades::strips`).
#[derive(Clone)]
pub struct SimpleLeaves {
    /// Its corners: the mesh's own corner that each comes from, and its new
    /// place. Empty when the mesh keeps its full form.
    pub corners: Vec<(u32, Vec3)>,
    /// Three numbers of `corners` a triangle.
    pub triangles: Vec<u32>,
    /// The mesh's own corners of each strip, two at each step's end. Empty for a
    /// mesh of strips, as is `moved`.
    pub strips: Vec<Vec<[usize; 2]>>,
    /// Where each of the mesh's own corners lies on the simple form. Those of a
    /// part that is left out lie on a line along it.
    pub moved: Vec<Vec3>,
    /// The width of the leaves, by which the plant's place on the screen is
    /// judged (`LEAF_OF_DETAIL`).
    pub wide: f32,
}

impl SimpleLeaves {
    const NONE: SimpleLeaves = SimpleLeaves {
        corners: Vec::new(),
        triangles: Vec::new(),
        strips: Vec::new(),
        moved: Vec::new(),
        wide: 0.0,
    };
}

/// A connected part of the mesh.
struct Part {
    corners: Vec<usize>,
    area: f32,
    middle: Vec3,
    /// The way along it.
    along: Vec3,
    /// For each number of steps from 0 (left out) on, its strip and the detail
    /// it loses.
    strips: Vec<(Vec<[usize; 2]>, f32)>,
}

/// The meshes simplified so far. Plants of several kinds and sizes share a mesh,
/// so its parts are measured once, and each choice of steps is built once. Several
/// threads may ask at the same time.
#[derive(Default)]
pub struct Meshes(Mutex<HashMap<Vec<u32>, Arc<OnceLock<Mesh>>>>);

/// A mesh's places and connected parts, and the simple forms made of them, by
/// each part's steps.
struct Mesh {
    whole: Vec<Vec3>,
    parts: Vec<Part>,
    forms: Mutex<HashMap<Vec<usize>, SimpleLeaves>>,
}

impl Meshes {
    /// The simple form of `shape`, whose places are `metres` metres each on the
    /// plants as they stand.
    pub fn simplify(&self, shape: Triangles, metres: f32) -> SimpleLeaves {
        let places = shape.places.iter().flatten();
        let bits = places.chain(shape.uvs.iter().flatten());
        let key: Vec<u32> = bits.map(|number| number.to_bits()).collect();
        let mesh = {
            let mut meshes = self.0.lock().unwrap_or_else(PoisonError::into_inner);
            meshes.entry(key).or_default().clone()
        };
        mesh.get_or_init(|| Mesh::of(shape)).simplify(metres)
    }
}

impl Mesh {
    fn of(shape: Triangles) -> Mesh {
        let whole: Vec<Vec3> = shape.places.iter().map(|&p| Vec3::from_array(p)).collect();
        let parts = connected(shape)
            .iter()
            .map(|triangles| Part::of(shape, &whole, triangles))
            .collect();
        Mesh {
            whole,
            parts,
            forms: Mutex::default(),
        }
    }

    fn simplify(&self, metres: f32) -> SimpleLeaves {
        let Some((steps, lost)) = chosen(&self.parts, self.whole.len() / 3, metres) else {
            return SimpleLeaves::NONE;
        };
        let mut forms = self.forms.lock().unwrap_or_else(PoisonError::into_inner);
        forms
            .entry(steps)
            .or_insert_with_key(|steps| form_of(&self.whole, &self.parts, steps, lost))
            .clone()
    }
}

/// The simple form in which each of `parts` takes its number of `steps`, and
/// `lost` is lost in all.
fn form_of(whole: &[Vec3], parts: &[Part], steps: &[usize], lost: f32) -> SimpleLeaves {
    let kept: Vec<(&Part, &[[usize; 2]])> = parts
        .iter()
        .zip(steps)
        .filter(|(_, steps)| **steps > 0)
        .map(|(part, &steps)| (part, part.strips[steps].0.as_slice()))
        .collect();
    let grown = |by: f32| -> Vec<(u32, Vec3)> {
        kept.iter()
            .flat_map(|(part, strip)| {
                strip.iter().flatten().map(move |&corner| {
                    let from = whole[corner] - part.middle;
                    (corner as u32, part.middle + from * by)
                })
            })
            .collect()
    };
    let mut triangles: Vec<u32> = Vec::new();
    let mut first = 0;
    for (_, strip) in &kept {
        for step in 0..strip.len() as u32 - 1 {
            let l = first + 2 * step;
            triangles.extend([l, l + 1, l + 3, l, l + 3, l + 2]);
        }
        first += 2 * strip.len() as u32;
    }
    let size = GROWS * whole.iter().map(|p| p.length()).fold(1e-6, f32::max);
    let before = hidden(whole, size);
    let mut by = 1.0;
    for _ in 0..ROUNDS {
        let corners = grown(by);
        let now: Vec<Vec3> = triangles.iter().map(|&i| corners[i as usize].1).collect();
        let after = hidden(&now, size).max(1);
        by = (by * (before as f32 / after as f32).sqrt()).clamp(SHRINKS, GROWS);
    }
    if by >= GROWS {
        return SimpleLeaves::NONE;
    }
    let mut moved = whole.to_vec();
    for (part, &steps) in parts.iter().zip(steps) {
        let strip = &part.strips[steps].0;
        for &corner in &part.corners {
            let from = whole[corner];
            moved[corner] = if steps == 0 {
                part.middle + part.along * (from - part.middle).dot(part.along)
            } else {
                part.middle + (nearest(from, strip, whole) - part.middle) * by
            };
        }
    }
    SimpleLeaves {
        corners: grown(by),
        triangles,
        strips: kept.iter().map(|(_, strip)| strip.to_vec()).collect(),
        moved,
        wide: LEAF_OF_DETAIL * lost,
    }
}

/// The steps of each part, and the detail lost by them, that send the fewest
/// triangles over a field. Each limit of lost detail gives every part the fewest
/// steps that keep to it.
fn chosen(parts: &[Part], full: usize, metres: f32) -> Option<(Vec<usize>, f32)> {
    let least = |part: &Part| {
        part.strips
            .iter()
            .map(|s| s.1)
            .fold(f32::INFINITY, f32::min)
    };
    let limit = parts.iter().map(least).fold(0.0, f32::max);
    if !limit.is_finite() {
        return None;
    }
    let all: f32 = parts.iter().map(|part| part.area).sum();
    (0..LIMITS)
        .map(|k| {
            let limit = limit.max(1e-6) * LIMIT_STEP.powi(k as i32);
            let steps: Vec<usize> = parts
                .iter()
                .map(|part| part.strips.iter().position(|s| s.1 <= limit).unwrap_or(0))
                .collect();
            let lost = parts
                .iter()
                .zip(&steps)
                .map(|(part, &steps)| part.area * part.strips[steps].1.powi(2))
                .sum::<f32>();
            (steps, (lost / all.max(1e-12)).sqrt())
        })
        .filter(|(steps, _)| steps.iter().any(|steps| *steps > 0))
        .map(|(steps, lost)| {
            let simple = 2 * steps.iter().sum::<usize>();
            (cost(full, simple, lost * metres), steps, lost)
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .filter(|(cost, ..)| *cost < WORTH * full as f32)
        .map(|(_, steps, lost)| (steps, lost))
}

/// The mean triangles of a plant in a field that reaches `FIELD_M` from the
/// camera, when it has `simple` triangles from where `lost` metres are
/// `LOST_PX` pixels large, and `full` nearer.
fn cost(full: usize, simple: usize, lost: f32) -> f32 {
    let near = (lost * FIELD_PX / LOST_PX / FIELD_M).powi(2).min(1.0);
    near * full as f32 + (1.0 - near) * simple as f32
}

impl Part {
    fn of(shape: Triangles, whole: &[Vec3], triangles: &[usize]) -> Part {
        let corners: Vec<usize> = triangles.iter().flat_map(|&t| 3 * t..3 * t + 3).collect();
        let across = |t: usize| {
            0.5 * (whole[3 * t + 1] - whole[3 * t]).cross(whole[3 * t + 2] - whole[3 * t])
        };
        let area: f32 = triangles.iter().map(|&t| across(t).length()).sum();
        let front: Vec3 = triangles.iter().map(|&t| across(t)).sum();
        let middle = corners.iter().map(|&c| whole[c]).sum::<Vec3>() / corners.len() as f32;
        let farthest = |from: Vec3| {
            corners
                .iter()
                .map(|&c| whole[c])
                .max_by(|a, b| a.distance(from).total_cmp(&b.distance(from)))
                .unwrap_or(from)
        };
        let end = farthest(middle);
        let length = farthest(end) - end;
        // Its triangles share their corners' places, so each place is measured
        // once.
        let mut own: HashMap<[u32; 3], usize> = HashMap::new();
        let mut points = Vec::new();
        let point_of: Vec<usize> = corners
            .iter()
            .map(|&c| {
                *own.entry(whole[c].to_array().map(f32::to_bits))
                    .or_insert_with(|| {
                        points.push(whole[c]);
                        points.len() - 1
                    })
            })
            .collect();
        // Left out, a part loses its width.
        let mut strips = vec![(Vec::new(), area / length.length().max(1e-9))];
        if let Some(flat) = flattened(shape, whole, &corners) {
            for steps in 1..=MOST_STEPS {
                let mut strip = strip_of(&corners, &flat, steps);
                // The leaf keeps its front.
                let facing: Vec3 = strip
                    .windows(2)
                    .map(|w| {
                        let [a, b, c, d] = [w[0][0], w[0][1], w[1][0], w[1][1]].map(|c| whole[c]);
                        (d - a).cross(c - b)
                    })
                    .sum();
                if facing.dot(front) < 0.0 {
                    for pair in &mut strip {
                        pair.swap(0, 1);
                    }
                }
                let far: Vec<f32> = points
                    .iter()
                    .map(|&point| point.distance_squared(nearest(point, &strip, whole)))
                    .collect();
                let lost = point_of.iter().map(|&point| far[point]).sum::<f32>();
                strips.push((strip, (lost / corners.len() as f32).sqrt()));
            }
        }
        Part {
            corners,
            area,
            middle,
            along: length.normalize_or(Vec3::Z),
            strips,
        }
    }
}

/// Each of a part's `corners` laid flat: x across the part and y along it, in
/// lengths of the leaf. `None` when the part has no extent on the picture.
fn flattened(shape: Triangles, whole: &[Vec3], corners: &[usize]) -> Option<Vec<Vec2>> {
    let uv = |corner: usize| Vec2::from_array(shape.uvs[corner]);
    // How long a step of 1 on the picture is on the leaf, each way.
    let (mut long, mut all) = (Vec2::ZERO, 0.0);
    for t in corners.as_chunks::<3>().0 {
        let (one, two) = (uv(t[1]) - uv(t[0]), uv(t[2]) - uv(t[0]));
        let (p, q) = (whole[t[1]] - whole[t[0]], whole[t[2]] - whole[t[0]]);
        let turn = one.perp_dot(two);
        if turn.abs() < 1e-12 {
            continue;
        }
        let area = p.cross(q).length();
        let ways = Vec2::new(
            ((p * two.y - q * one.y) / turn).length(),
            ((q * one.x - p * two.x) / turn).length(),
        );
        long += ways * area;
        all += area;
    }
    if all <= 0.0 {
        return None;
    }
    long /= all;
    let flat: Vec<Vec2> = corners.iter().map(|&c| uv(c) * long).collect();
    let middle = flat.iter().sum::<Vec2>() / flat.len() as f32;
    let (mut xx, mut xy, mut yy) = (0.0, 0.0, 0.0);
    for p in flat.iter().map(|p| *p - middle) {
        xx += p.x * p.x;
        xy += p.x * p.y;
        yy += p.y * p.y;
    }
    let along = Vec2::from_angle(0.5 * (2.0 * xy).atan2(xx - yy));
    Some(
        flat.iter()
            .map(|p| Vec2::new(along.perp_dot(*p - middle), along.dot(*p - middle)))
            .collect(),
    )
}

/// A strip of `steps` steps along a part, from its own `corners`, which lie at
/// `flat`: the two outermost corners near each step's end. A single step takes
/// the corners nearest to those of the part's box.
fn strip_of(corners: &[usize], flat: &[Vec2], steps: usize) -> Vec<[usize; 2]> {
    let low = flat.iter().copied().reduce(Vec2::min).unwrap_or(Vec2::ZERO);
    let high = flat.iter().copied().reduce(Vec2::max).unwrap_or(Vec2::ZERO);
    let least = |of: &dyn Fn(Vec2) -> f32| {
        let at = (0..flat.len()).min_by(|&a, &b| of(flat[a]).total_cmp(&of(flat[b])));
        corners[at.unwrap_or(0)]
    };
    (0..=steps)
        .map(|k| {
            let y = low.y + (high.y - low.y) * k as f32 / steps as f32;
            if steps == 1 {
                [low.x, high.x].map(|x| least(&|p: Vec2| p.distance(Vec2::new(x, y))))
            } else {
                [1.0, -1.0].map(|side| least(&|p: Vec2| side * p.x + (p.y - y).abs()))
            }
        })
        .collect()
}

/// The point of the strip `strip` nearest to `from`.
fn nearest(from: Vec3, strip: &[[usize; 2]], whole: &[Vec3]) -> Vec3 {
    let mut best = (f32::INFINITY, from);
    for pair in strip.windows(2) {
        let [a, b, c, d] = [pair[0][0], pair[0][1], pair[1][0], pair[1][1]].map(|c| whole[c]);
        for triangle in [[a, b, d], [a, d, c]] {
            let at = nearest_on(from, triangle);
            let far = at.distance_squared(from);
            if far < best.0 {
                best = (far, at);
            }
        }
    }
    best.1
}

fn nearest_on(from: Vec3, [a, b, c]: [Vec3; 3]) -> Vec3 {
    let normal = (b - a).cross(c - a);
    let square = normal.length_squared();
    if square > 1e-18 {
        let x = (from - a).cross(c - a).dot(normal) / square;
        let y = (b - a).cross(from - a).dot(normal) / square;
        if x >= 0.0 && y >= 0.0 && x + y <= 1.0 {
            return a + (b - a) * x + (c - a) * y;
        }
    }
    [(a, b), (b, c), (c, a)]
        .map(|(a, b)| {
            let way = b - a;
            let t = (from - a).dot(way) / way.length_squared().max(1e-18);
            a + way * t.clamp(0.0, 1.0)
        })
        .into_iter()
        .min_by(|p, q| {
            p.distance_squared(from)
                .total_cmp(&q.distance_squared(from))
        })
        .unwrap_or(a)
}

/// How many squares the triangles `places` hide, seen from six sides, on a
/// grid that reaches `size` metres from the middle.
fn hidden(places: &[Vec3], size: f32) -> usize {
    let scale = 0.5 * GRID as f32 / size;
    let mut hidden = 0;
    for side in 0..6 {
        let turn = Quat::from_rotation_z(side as f32 * std::f32::consts::FRAC_PI_3)
            * Quat::from_rotation_x((side % 3) as f32 * 0.6);
        let mut grid = vec![false; GRID * GRID];
        for triangle in places.as_chunks::<3>().0 {
            let t = triangle.map(|p| ((turn * p).xz() * scale) + Vec2::splat(0.5 * GRID as f32));
            let last = Vec2::splat(GRID as f32 - 1.0);
            let low = t[0].min(t[1]).min(t[2]).floor().max(Vec2::ZERO);
            let high = t[0].max(t[1]).max(t[2]).ceil().min(last);
            for y in low.y as usize..=high.y as usize {
                for x in low.x as usize..=high.x as usize {
                    let at = Vec2::new(x as f32 + 0.5, y as f32 + 0.5);
                    let edge = |i: usize| (t[(i + 1) % 3] - t[i]).perp_dot(at - t[i]);
                    let edges = [edge(0), edge(1), edge(2)];
                    if edges.iter().all(|e| *e >= 0.0) || edges.iter().all(|e| *e <= 0.0) {
                        grid[y * GRID + x] = true;
                    }
                }
            }
        }
        hidden += grid.iter().filter(|square| **square).count();
    }
    hidden
}

/// The triangles of each connected part of `shape`.
fn connected(shape: Triangles) -> Vec<Vec<usize>> {
    fn root(of: &mut [usize], mut i: usize) -> usize {
        while of[i] != i {
            of[i] = of[of[i]];
            i = of[i];
        }
        i
    }
    let count = shape.places.len() / 3;
    let mut of: Vec<usize> = (0..count).collect();
    let mut at: HashMap<[u32; 3], usize> = HashMap::new();
    for t in 0..count {
        for corner in 3 * t..3 * t + 3 {
            let other = *at
                .entry(shape.places[corner].map(f32::to_bits))
                .or_insert(t);
            let (a, b) = (root(&mut of, t), root(&mut of, other));
            of[a] = b;
        }
    }
    let mut parts: std::collections::BTreeMap<usize, Vec<usize>> = Default::default();
    for t in 0..count {
        parts.entry(root(&mut of, t)).or_default().push(t);
    }
    parts.into_values().collect()
}
