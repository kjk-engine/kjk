//! The outline of a mesh whose texture is see-through in places, such as a
//! tree's sheet of leaves. A ray cannot read a texture, so it would be stopped
//! by the whole sheet. The outline is a mesh of the texture's solid parts
//! alone. It stands in the ray structures in the sheet's place, and a ray then
//! passes between the leaves in every pass that traces.

use bevy::math::{Vec2, Vec3};

/// The solid parts of a texture, as rectangles in its texels.
pub struct Solid {
    size: Vec2,
    /// The lower and the upper corner of each.
    parts: Vec<(Vec2, Vec2)>,
}

/// The most copies of a texture across one triangle that are cut out. A
/// triangle with more keeps its whole shape.
const COPIES: f32 = 64.0;

/// The length in metres that a texel of an outline stands for at least. The
/// edge of a sun's shadow is wider than this a few metres behind a leaf, so
/// finer outlines only make more triangles.
const LEAST_TEXEL_M: f32 = 0.04;

/// The alpha of a texture made smaller, so that a texel of it is at least
/// `LEAST_TEXEL_M` long on the triangles `indices` of a mesh: the width, the
/// height, the alpha, and the least alpha that counts as solid. The share of
/// the texture that is solid stays the same, so thin leaves do not vanish.
/// `None` when the triangles show too little of it to have an outline.
pub fn coarse(
    (mut width, mut height): (usize, usize),
    alpha: impl Fn(usize) -> u8,
    cut: u8,
    (positions, uv, indices): (&[[f32; 3]], &[[f32; 2]], &[u32]),
) -> Option<(usize, usize, Vec<u8>, u8)> {
    let (mut metres, mut copies) = (0.0f64, 0.0f64);
    for triangle in indices.as_chunks::<3>().0 {
        let corner = |i: u32| {
            let at = Vec3::from_array(*positions.get(i as usize)?);
            Some((at, Vec2::from_array(*uv.get(i as usize)?)))
        };
        if let [Some(a), Some(b), Some(c)] = triangle.map(corner) {
            metres += f64::from((b.0 - a.0).cross(c.0 - a.0).length());
            copies += f64::from((b.1 - a.1).perp_dot(c.1 - a.1).abs());
        }
    }
    if metres <= 0.0 || copies <= 0.0 {
        return None;
    }
    let side = (metres / copies).sqrt() as f32;
    let mut texels: Vec<u8> = (0..width * height).map(alpha).collect();
    let solid = texels.iter().filter(|&&a| a >= cut).count();
    let share = solid as f32 / texels.len().max(1) as f32;
    while side / (width.max(height) as f32) < LEAST_TEXEL_M {
        let (w, h) = ((width / 2).max(1), (height / 2).max(1));
        if (w, h) == (width, height) {
            return None;
        }
        let (dx, dy) = (width / w, height / h);
        texels = (0..w * h)
            .map(|i| {
                let (x, y) = (i % w * dx, i / w * dy);
                let sum: usize = (0..dx * dy)
                    .map(|k| usize::from(texels[(y + k / dx) * width + x + k % dx]))
                    .sum();
                (sum / (dx * dy)) as u8
            })
            .collect();
        (width, height) = (w, h);
    }
    let mut sorted = texels.clone();
    sorted.sort_unstable_by(|a, b| b.cmp(a));
    let kept = ((share * texels.len() as f32).round() as usize).clamp(1, texels.len());
    let cut = sorted[kept - 1].max(1);
    Some((width, height, texels, cut))
}

impl Solid {
    /// The parts of a texture of `width` by `height` texels whose alpha is at
    /// least `cut`. `None` when it is solid or clear everywhere.
    pub fn of(width: usize, height: usize, alpha: impl Fn(usize) -> u8, cut: u8) -> Option<Solid> {
        let solid = |x: usize, y: usize| alpha(y * width + x) >= cut;
        let mut done: Vec<(Vec2, Vec2)> = Vec::new();
        // The parts that reach down to the row before: their first and last
        // column, and the row they start in.
        let mut open: Vec<(usize, usize, usize)> = Vec::new();
        let corner = |x: usize, y: usize| Vec2::new(x as f32, y as f32);
        for y in 0..=height {
            let mut runs = Vec::new();
            let mut x = 0;
            while y < height && x < width {
                if !solid(x, y) {
                    x += 1;
                    continue;
                }
                let first = x;
                while x < width && solid(x, y) {
                    x += 1;
                }
                runs.push((first, x));
            }
            open.retain(|&(first, end, from)| {
                let goes_on = runs.contains(&(first, end));
                if !goes_on {
                    done.push((corner(first, from), corner(end, y)));
                }
                goes_on
            });
            for (first, end) in runs {
                if !open.iter().any(|part| (part.0, part.1) == (first, end)) {
                    open.push((first, end, y));
                }
            }
        }
        let size = corner(width, height);
        let whole = done.len() == 1 && done[0] == (Vec2::ZERO, size);
        (!done.is_empty() && !whole).then_some(Solid { size, parts: done })
    }

    /// The solid parts of the triangles `indices` of a mesh: their corners,
    /// each one's place on the texture, and their triangles.
    pub fn cut_out(
        &self,
        (positions, uv, indices): (&[[f32; 3]], &[[f32; 2]], &[u32]),
    ) -> (Vec<[f32; 3]>, Vec<[f32; 2]>, Vec<u32>) {
        let mut out = (Vec::new(), Vec::new(), Vec::new());
        for triangle in indices.as_chunks::<3>().0 {
            let corner = |i: u32| {
                let at = Vec3::from_array(*positions.get(i as usize)?);
                Some((at, Vec2::from_array(*uv.get(i as usize)?) * self.size))
            };
            let [Some(a), Some(b), Some(c)] = triangle.map(corner) else {
                continue;
            };
            self.cut_triangle([a, b, c], &mut out);
        }
        out
    }

    fn cut_triangle(
        &self,
        [a, b, c]: [(Vec3, Vec2); 3],
        out: &mut (Vec<[f32; 3]>, Vec<[f32; 2]>, Vec<u32>),
    ) {
        let (ab, ac) = (b.1 - a.1, c.1 - a.1);
        let area = ab.perp_dot(ac);
        let mut add = |shape: &[(Vec3, Vec2)]| {
            let first = out.0.len() as u32;
            for (at, place) in shape {
                out.0.push(at.to_array());
                out.1.push((*place / self.size).to_array());
            }
            for i in 2..shape.len() as u32 {
                out.2.extend([first, first + i - 1, first + i]);
            }
        };
        let low = a.1.min(b.1).min(c.1);
        let high = a.1.max(b.1).max(c.1);
        let (first, last) = ((low / self.size).floor(), (high / self.size).ceil());
        let copies = (last - first).max(Vec2::ONE);
        if area.abs() < 1e-4 || !area.is_finite() || copies.element_product() > COPIES {
            add(&[a, b, c]);
            return;
        }
        let mut shape = Vec::new();
        for row in 0..copies.y as usize {
            for column in 0..copies.x as usize {
                let copy = (first + Vec2::new(column as f32, row as f32)) * self.size;
                for (from, to) in &self.parts {
                    let (from, to) = (*from + copy, *to + copy);
                    if to.cmple(low).any() || from.cmpge(high).any() {
                        continue;
                    }
                    shape.clear();
                    shape.extend([a.1, b.1, c.1]);
                    for (axis, edge, side) in [
                        (0, from.x, 1.0),
                        (0, to.x, -1.0),
                        (1, from.y, 1.0),
                        (1, to.y, -1.0),
                    ] {
                        shape = cut_at(&shape, axis, edge, side);
                    }
                    if shape.len() < 3 {
                        continue;
                    }
                    let placed: Vec<(Vec3, Vec2)> = (shape.iter())
                        .map(|&place| {
                            let way = place - a.1;
                            let (s, t) = (way.perp_dot(ac) / area, ab.perp_dot(way) / area);
                            (a.0 + (b.0 - a.0) * s + (c.0 - a.0) * t, place)
                        })
                        .collect();
                    add(&placed);
                }
            }
        }
    }
}

/// The part of the convex `shape` where its coordinate `axis` is over `edge`,
/// or under it for a `side` of -1.
fn cut_at(shape: &[Vec2], axis: usize, edge: f32, side: f32) -> Vec<Vec2> {
    let over = |place: Vec2| (place[axis] - edge) * side;
    let mut kept = Vec::with_capacity(shape.len() + 1);
    for (i, &place) in shape.iter().enumerate() {
        let next = shape[(i + 1) % shape.len()];
        let (here, there) = (over(place), over(next));
        if here >= 0.0 {
            kept.push(place);
        }
        if (here > 0.0 && there < 0.0) || (here < 0.0 && there > 0.0) {
            kept.push(place + (next - place) * (here / (here - there)));
        }
    }
    kept
}

#[cfg(test)]
mod tests {
    use super::*;

    fn area(mesh: &(Vec<[f32; 3]>, Vec<[f32; 2]>, Vec<u32>)) -> f32 {
        (mesh.2.as_chunks::<3>().0.iter())
            .map(|t| {
                let [a, b, c] = t.map(|i| Vec3::from_array(mesh.0[i as usize]));
                (b - a).cross(c - a).length() * 0.5
            })
            .sum()
    }

    /// A sheet of 2 by 2 metres that shows the texture twice across and up.
    fn sheet() -> ([[f32; 3]; 4], [[f32; 2]; 4], [u32; 6]) {
        (
            [
                [0.0, 0.0, 1.0],
                [2.0, 0.0, 1.0],
                [2.0, 2.0, 1.0],
                [0.0, 2.0, 1.0],
            ],
            [[0.0, 0.0], [2.0, 0.0], [2.0, 2.0], [0.0, 2.0]],
            [0, 1, 2, 0, 2, 3],
        )
    }

    #[test]
    fn an_outline_covers_as_much_as_the_texture_is_solid() {
        // One quarter and one more texel of an 8 by 8 texture are solid.
        let alpha = |i: usize| {
            let (x, y) = (i % 8, i / 8);
            if (x < 4 && y < 4) || (x, y) == (6, 6) {
                255
            } else {
                0
            }
        };
        let solid = Solid::of(8, 8, alpha, 128).unwrap();
        assert_eq!(solid.parts.len(), 2);
        let (positions, uv, indices) = sheet();
        let mesh = solid.cut_out((&positions, &uv, &indices));
        assert!((area(&mesh) - 4.0 * 17.0 / 64.0).abs() < 1e-4);
        assert!(mesh.0.iter().all(|at| at[2] == 1.0));
        // Every corner lies on a solid part of the texture or on its edge.
        for [u, v] in &mesh.1 {
            let (x, y) = (u.rem_euclid(1.0) * 8.0, v.rem_euclid(1.0) * 8.0);
            let near =
                |at: f32, from: f32, to: f32| (from..=to).contains(&at) || at < 1e-3 || at > 7.999;
            assert!(
                (near(x, -0.01, 4.01) && near(y, -0.01, 4.01))
                    || (near(x, 5.99, 7.01) && near(y, 5.99, 7.01))
            );
        }
    }

    #[test]
    fn a_small_sheet_takes_a_coarser_outline_of_the_same_share() {
        // Stripes of leaves, one texel of four wide, on a 64 by 64 texture.
        let alpha = |i: usize| if i % 64 % 32 < 8 { 255 } else { 0 };
        let (positions, uv, indices) = sheet();
        for (size, side) in [(8.0f32, 64), (1.0, 8)] {
            let positions = positions.map(|p| p.map(|c| c * size / 2.0));
            let sheet = (&positions[..], &uv[..], &indices[..]);
            let (width, height, texels, cut) = coarse((64, 64), alpha, 128, sheet).unwrap();
            assert_eq!((width, height), (side, side));
            let solid = texels.iter().filter(|&&a| a >= cut).count();
            assert_eq!(solid * 4, width * height);
            assert!(size / 2.0 / width as f32 >= LEAST_TEXEL_M);
        }
        // A blade of grass throws no shadow of its own.
        let positions = positions.map(|p| p.map(|c| c * 0.01));
        assert!(coarse((64, 64), alpha, 128, (&positions, &uv, &indices)).is_none());
    }

    #[test]
    fn a_solid_or_a_clear_texture_has_no_outline() {
        assert!(Solid::of(4, 4, |_| 255, 128).is_none());
        assert!(Solid::of(4, 4, |_| 0, 128).is_none());
    }
}
