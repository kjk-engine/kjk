//! What cameras round the body see that they should not see: the skin or the
//! clothes from their inside (a fold that stands open, a limb that turned
//! inside out), and skin that the clothes cover at rest.

use std::collections::{HashMap, HashSet};

use glam::{Affine3A, Vec2, Vec3};

use crate::figure::{Figure, Part};

/// The size of one pixel (metres).
const PIXEL: f32 = 0.004;
/// How far the camera sees to each side of the hips (metres).
const REACH: f32 = 1.25;
/// The ways from the body to the cameras.
pub const VIEWS: [(&str, Vec3); 6] = [
    ("front", Vec3::new(0.35, 1.0, 0.12)),
    ("right side", Vec3::new(1.0, 0.05, 0.05)),
    ("back", Vec3::new(-0.35, -1.0, 0.12)),
    ("left side", Vec3::new(-1.0, 0.05, 0.05)),
    ("above", Vec3::new(0.4, 0.7, 0.9)),
    ("above and behind", Vec3::new(-0.4, -0.7, 0.9)),
];
/// A surface that faces the camera less than this is only an outline.
const FACES: f32 = 0.15;
/// The edge of the skin round the neck lies this near to the head's node at
/// rest (metres).
const NECK: f32 = 0.16;

/// The largest wrong place that one camera sees.
#[derive(Debug, Clone, Copy, Default)]
pub struct Hole {
    /// Square centimetres.
    pub area: f32,
    pub view: usize,
    /// Its middle in the world.
    pub at: Vec3,
    /// The point of the body that is nearest to its middle.
    pub point: usize,
}

/// The surfaces that are looked at, and the open edge of the neck. The head
/// is a model of its own, whose neck closes the body's.
pub struct Looked {
    hips: usize,
    triangles: Vec<[u32; 3]>,
    /// Whether each triangle is skin that the clothes cover at rest.
    covered: Vec<bool>,
    neck: Vec<[u32; 2]>,
}

impl Looked {
    /// `covered` has the points of the skin under the clothes.
    pub fn new(figure: &Figure, covered: &HashSet<u32>) -> Option<Looked> {
        let hook = Vec3::from(figure.rest_nodes()[figure.node("headhook")?].translation);
        let mut triangles = Vec::new();
        let mut uses = HashMap::new();
        let key = |i: u32| {
            (figure.rest[i as usize] * 1e5)
                .round()
                .as_ivec3()
                .to_array()
        };
        for layer in
            (figure.layers.iter()).filter(|l| !matches!(figure.parts[l.points.start], Part::Head))
        {
            for t in &layer.triangles {
                triangles.push(*t);
                for s in 0..3 {
                    let (a, b) = (t[s], t[(s + 1) % 3]);
                    let (x, y) = (key(a), key(b));
                    uses.entry(if x < y { (x, y) } else { (y, x) })
                        .or_insert((0, [a, b]))
                        .0 += 1;
                }
            }
        }
        let near = |i: u32| figure.rest[i as usize].distance(hook) < NECK;
        let neck = (uses.into_values())
            .filter(|(count, [a, b])| *count == 1 && near(*a) && near(*b))
            .map(|(_, edge)| edge)
            .collect();
        Some(Looked {
            hips: figure.node("pelvis_g")?,
            covered: (triangles.iter())
                .map(|t: &[u32; 3]| t.iter().all(|i| covered.contains(i)))
                .collect(),
            triangles,
            neck,
        })
    }
}

/// The largest place where a camera sees the inside of the body.
pub fn largest(looked: &Looked, nodes: &[Affine3A], posed: &[Vec3]) -> Hole {
    look(looked, nodes, posed, |_, way| way < -FACES)
}

/// The largest place where a camera sees skin that the clothes should cover.
pub fn uncovered(looked: &Looked, nodes: &[Affine3A], posed: &[Vec3]) -> Hole {
    look(looked, nodes, posed, |triangle, way| {
        looked.covered[triangle] && way > 0.0
    })
}

/// `wrong` tells the number of a triangle and how much it faces the camera.
fn look(
    looked: &Looked,
    nodes: &[Affine3A],
    posed: &[Vec3],
    wrong: impl Fn(usize, f32) -> bool,
) -> Hole {
    let hips = Vec3::from(nodes[looked.hips].translation);
    let ring = || looked.neck.iter().flatten().map(|&i| posed[i as usize]);
    let middle = ring().sum::<Vec3>() / ring().count().max(1) as f32;
    let side = (2.0 * REACH / PIXEL) as usize;
    let mut depth = vec![f32::MIN; side * side];
    let mut inside = vec![u32::MAX; side * side];
    let mut best = Hole::default();
    for (view, (_, from)) in VIEWS.iter().enumerate() {
        depth.fill(f32::MIN);
        inside.fill(u32::MAX);
        let back = from.normalize();
        let right = Vec3::Z.cross(back).normalize();
        let up = back.cross(right);
        let seen = |p: Vec3| {
            let off = p - hips;
            let flat = Vec2::new(off.dot(right), -off.dot(up)) / PIXEL;
            (flat + Vec2::splat(side as f32 / 2.0), off.dot(back))
        };
        let mut cover = |points: [Vec3; 3], tag: u32| {
            fill(side, points.map(seen), |index, far| {
                if far > depth[index] {
                    depth[index] = far;
                    inside[index] = tag;
                }
            });
        };
        for (number, triangle) in looked.triangles.iter().enumerate() {
            let points = triangle.map(|i| posed[i as usize]);
            let way = (points[1] - points[0])
                .cross(points[2] - points[0])
                .normalize_or_zero()
                .dot(back);
            let tag = if wrong(number, way) {
                triangle[0]
            } else {
                u32::MAX
            };
            cover(points, tag);
        }
        for edge in &looked.neck {
            let [a, b] = edge.map(|i| posed[i as usize]);
            cover([a, b, middle], u32::MAX);
        }
        let Some((pixels, point)) = patch(side, &mut inside) else {
            continue;
        };
        let area = pixels as f32 * (PIXEL * 100.0).powi(2);
        if area > best.area {
            best = Hole {
                area,
                view,
                at: posed[point],
                point,
            };
        }
    }
    best
}

/// Calls `one` with every pixel of a triangle and its depth.
fn fill(side: usize, [a, b, c]: [(Vec2, f32); 3], mut one: impl FnMut(usize, f32)) {
    let whole = (b.0 - a.0).perp_dot(c.0 - a.0);
    if whole.abs() < 1e-6 {
        return;
    }
    let low = a.0.min(b.0).min(c.0).floor().max(Vec2::ZERO);
    let high = (a.0.max(b.0).max(c.0).ceil()).min(Vec2::splat(side as f32 - 1.0));
    if high.x < low.x || high.y < low.y {
        return;
    }
    for y in low.y as usize..=high.y as usize {
        for x in low.x as usize..=high.x as usize {
            let p = Vec2::new(x as f32 + 0.5, y as f32 + 0.5);
            let u = (b.0 - p).perp_dot(c.0 - p) / whole;
            let v = (c.0 - p).perp_dot(a.0 - p) / whole;
            let w = 1.0 - u - v;
            if u >= 0.0 && v >= 0.0 && w >= 0.0 {
                one(y * side + x, u * a.1 + v * b.1 + w * c.1);
            }
        }
    }
}

/// The largest patch of marked pixels: how many, and the mark in its middle.
/// Clears the marks.
fn patch(side: usize, marks: &mut [u32]) -> Option<(usize, usize)> {
    let mut best: Option<(usize, usize)> = None;
    let mut open = Vec::new();
    for start in 0..marks.len() {
        if marks[start] == u32::MAX {
            continue;
        }
        let mut found = vec![(start, marks[start])];
        marks[start] = u32::MAX;
        open.push(start);
        while let Some(at) = open.pop() {
            let (x, y) = (at % side, at / side);
            let near = [
                (x > 0).then(|| at - 1),
                (x + 1 < side).then_some(at + 1),
                (y > 0).then(|| at.wrapping_sub(side)),
                (y + 1 < side).then_some(at + side),
            ];
            for next in near.into_iter().flatten() {
                if marks[next] != u32::MAX {
                    found.push((next, marks[next]));
                    marks[next] = u32::MAX;
                    open.push(next);
                }
            }
        }
        if best.is_none_or(|(count, _)| found.len() > count) {
            found.sort_unstable();
            best = Some((found.len(), found[found.len() / 2].1 as usize));
        }
    }
    best
}
