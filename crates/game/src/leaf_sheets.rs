//! The simple form of a mesh of leaves: each leaf, a sheet of many triangles
//! that covers a rectangle of the picture, becomes the two triangles between
//! the four corners of its sheet, and the thin stalks are left out. The new
//! leaves are made larger until the plant hides as much as before, because a
//! curved leaf loses area when it is made flat. The leaves are found from the
//! mesh alone. The blades of grass have a form of their own (`grass_blades`'s
//! `simple`).

use std::collections::HashMap;

use bevy::prelude::*;

/// A part with less than this share of the largest part's area is a stalk.
const STALK_SHARE: f32 = 0.25;
/// Two triangles stand for a leaf when they keep this share of its area.
const AREA_KEPT: f32 = 0.5;
/// The squares along one side of the grid that `hidden` draws on.
const GRID: usize = 160;
/// The rounds in which the new leaves' size is matched, and the most it grows.
const ROUNDS: usize = 4;
const GROWS: f32 = 1.6;

/// A mesh as three corners a triangle, with each corner's place (metres) and
/// its place on the picture.
#[derive(Clone, Copy)]
pub struct Triangles<'a> {
    pub places: &'a [[f32; 3]],
    pub uvs: &'a [[f32; 2]],
}

/// The simple form of a mesh, also of one made of strips
/// (`grass_blades::strips`).
pub struct SimpleLeaves {
    /// Its corners: the mesh's own corner that each comes from, and its new
    /// place (metres). Empty when the mesh is not made of such leaves.
    pub corners: Vec<(u32, Vec3)>,
    /// Three numbers of `corners` a triangle.
    pub triangles: Vec<u32>,
    /// Where each of the mesh's own corners lies on the simple form. A stalk's
    /// lie at its middle. Empty for a mesh of strips.
    pub moved: Vec<Vec3>,
    /// The side (metres) of a square as large as one leaf.
    pub wide: f32,
}

pub fn simplify(shape: Triangles) -> SimpleLeaves {
    let place = |corner: usize| Vec3::from_array(shape.places[corner]);
    let across = |t: usize| {
        let (a, b, c) = (place(3 * t), place(3 * t + 1), place(3 * t + 2));
        0.5 * (b - a).cross(c - a)
    };
    let parts: Vec<(Vec<usize>, f32)> = parts_of(shape)
        .into_iter()
        .map(|part| {
            let area = part.iter().map(|&t| across(t).length()).sum();
            (part, area)
        })
        .collect();
    let largest = parts.iter().map(|part| part.1).fold(0.0, f32::max);
    let (kept, stalks): (Vec<_>, Vec<_>) =
        (parts.into_iter()).partition(|part| part.1 >= STALK_SHARE * largest);
    let parts = kept;
    let mean = parts.iter().map(|part| part.1).sum::<f32>() / parts.len().max(1) as f32;
    let sheets = parts
        .iter()
        .map(|(part, area)| {
            let sheet = sheet_of(shape, part)?;
            let [a, b, c, d] = sheet.map(place);
            let (one, two) = (0.5 * (b - a).cross(c - a), 0.5 * (c - a).cross(d - a));
            if one.length() + two.length() < AREA_KEPT * area {
                return None;
            }
            // The leaf keeps its front.
            let front: Vec3 = part.iter().map(|&t| across(t)).sum();
            let [a, b, c, d] = sheet;
            Some(if (one + two).dot(front) >= 0.0 {
                [a, b, c, d]
            } else {
                [a, d, c, b]
            })
        })
        .collect::<Option<Vec<_>>>()
        .unwrap_or_default();
    let grown = |by: f32| -> Vec<(u32, Vec3)> {
        sheets
            .iter()
            .flat_map(|sheet| {
                let middle = sheet.iter().map(|&corner| place(corner)).sum::<Vec3>() / 4.0;
                sheet.map(|corner| (corner as u32, middle + (place(corner) - middle) * by))
            })
            .collect()
    };
    let triangles: Vec<u32> = (0..sheets.len() as u32)
        .flat_map(|sheet| [0, 1, 2, 0, 2, 3].map(|corner| 4 * sheet + corner))
        .collect();
    let whole: Vec<Vec3> = shape.places.iter().map(|&p| Vec3::from_array(p)).collect();
    let size = GROWS * whole.iter().map(|p| p.length()).fold(1e-6, f32::max);
    let before = hidden(&whole, size);
    let mut by = 1.0;
    for _ in 0..ROUNDS {
        let now: Vec<Vec3> = triangles.iter().map(|&i| grown(by)[i as usize].1).collect();
        let after = hidden(&now, size).max(1);
        by = (by * (before as f32 / after as f32).sqrt()).clamp(1.0, GROWS);
    }
    let corners = grown(by);
    let mut moved = Vec::new();
    if !sheets.is_empty() {
        moved = whole;
        for (stalk, _) in &stalks {
            let own = || stalk.iter().flat_map(|&t| 3 * t..3 * t + 3);
            let middle = own().map(place).sum::<Vec3>() / (3 * stalk.len()) as f32;
            for corner in own() {
                moved[corner] = middle;
            }
        }
        for (((part, _), sheet), new) in parts.iter().zip(&sheets).zip(corners.as_chunks::<4>().0) {
            let uv = |corner: usize| Vec2::from_array(shape.uvs[corner]);
            // The sheet's sides on the picture, from its first corner.
            let (one, two) = (uv(sheet[1]) - uv(sheet[0]), uv(sheet[3]) - uv(sheet[0]));
            let [a, b, c, d] = new.map(|corner| corner.1);
            for corner in part.iter().flat_map(|&t| 3 * t..3 * t + 3) {
                let at = uv(corner) - uv(sheet[0]);
                let x = (at.dot(one) / one.length_squared().max(1e-12)).clamp(0.0, 1.0);
                let y = (at.dot(two) / two.length_squared().max(1e-12)).clamp(0.0, 1.0);
                // On the one or the other of the sheet's two triangles.
                moved[corner] = if x >= y {
                    a + (b - a) * x + (c - b) * y
                } else {
                    a + (d - a) * y + (c - d) * x
                };
                let own = (0..4).find(|&k| shape.places[sheet[k]] == shape.places[corner]);
                if let Some(k) = own {
                    moved[corner] = new[k].1;
                }
            }
        }
    }
    SimpleLeaves {
        corners,
        triangles,
        moved,
        wide: mean.sqrt(),
    }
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
fn parts_of(shape: Triangles) -> Vec<Vec<usize>> {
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

/// The corners of `part` nearest to the four corners of its place on the
/// picture, in order round it.
fn sheet_of(shape: Triangles, part: &[usize]) -> Option<[usize; 4]> {
    let corners: Vec<usize> = part.iter().flat_map(|&t| 3 * t..3 * t + 3).collect();
    let uv = |corner: usize| Vec2::from_array(shape.uvs[corner]);
    let low = corners.iter().map(|&c| uv(c)).reduce(Vec2::min)?;
    let high = corners.iter().map(|&c| uv(c)).reduce(Vec2::max)?;
    let nearest = |to: Vec2| {
        corners
            .iter()
            .copied()
            .min_by(|&a, &b| uv(a).distance(to).total_cmp(&uv(b).distance(to)))
    };
    let sheet = [
        nearest(low)?,
        nearest(Vec2::new(high.x, low.y))?,
        nearest(high)?,
        nearest(Vec2::new(low.x, high.y))?,
    ];
    let apart = (0..4).all(|i| (0..i).all(|j| shape.places[sheet[i]] != shape.places[sheet[j]]));
    apart.then_some(sheet)
}
