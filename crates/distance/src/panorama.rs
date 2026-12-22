//! Pictures all the way round. A strip's columns are bearings, from 180
//! degrees at its left end down to -180 at its right, and its rows are the
//! slope of the view.

use bevy::math::{Vec2, Vec3};
use image::{Rgb, RgbImage};

use crate::area::Mesh;

/// How a strip lays bearings and slopes on its pixels.
#[derive(Clone, Copy)]
pub struct Strip {
    pub px_per_degree: f32,
    /// The lowest and the highest angle over the horizontal (degrees).
    pub low: f32,
    pub high: f32,
}

impl Strip {
    pub fn wide(&self) -> u32 {
        (360.0 * self.px_per_degree) as u32
    }

    fn px_per_slope(&self) -> f32 {
        self.px_per_degree.to_degrees()
    }

    pub fn tall(&self) -> u32 {
        ((slope(self.high) - slope(self.low)) * self.px_per_slope()) as u32
    }

    /// The column of a bearing.
    pub fn x(&self, bearing: f32) -> f32 {
        (180.0 - bearing).rem_euclid(360.0) * self.px_per_degree
    }

    /// The row of an angle over the horizontal.
    pub fn y(&self, angle: f32) -> f32 {
        (slope(self.high) - slope(angle)) * self.px_per_slope()
    }

    /// The bearing and the slope at a pixel's middle.
    fn way(&self, x: u32, y: u32) -> (f32, f32) {
        (
            180.0 - (x as f32 + 0.5) / self.px_per_degree,
            slope(self.high) - (y as f32 + 0.5) / self.px_per_slope(),
        )
    }
}

fn slope(angle: f32) -> f32 {
    angle.to_radians().tan()
}

/// The bearings of the four square views that `join` puts together.
pub const VIEWS: [f32; 4] = [0.0, 90.0, 180.0, 270.0];

/// Joins four square views, 90 degrees wide, taken level at `VIEWS`.
pub fn join(views: &[RgbImage; 4], strip: Strip) -> RgbImage {
    RgbImage::from_fn(strip.wide(), strip.tall(), |x, y| {
        let (bearing, slope) = strip.way(x, y);
        let view = (bearing.rem_euclid(360.0) / 90.0).round() as usize % 4;
        let turn = (bearing - VIEWS[view] + 180.0).rem_euclid(360.0) - 180.0;
        let turn = turn.to_radians();
        let half = views[view].width() as f32 / 2.0;
        let px = half - turn.tan() * half - 0.5;
        let py = half - slope / turn.cos() * half - 0.5;
        between(&views[view], px, py)
    })
}

fn between(from: &RgbImage, x: f32, y: f32) -> Rgb<u8> {
    let at = |x: f32, y: f32| {
        let side = |v: f32, most: u32| (v.max(0.0) as u32).min(most - 1);
        from.get_pixel(side(x, from.width()), side(y, from.height()))
            .0
    };
    let (left, top) = (x.floor(), y.floor());
    let (fx, fy) = (x - left, y - top);
    let corners = [
        (at(left, top), (1.0 - fx) * (1.0 - fy)),
        (at(left + 1.0, top), fx * (1.0 - fy)),
        (at(left, top + 1.0), (1.0 - fx) * fy),
        (at(left + 1.0, top + 1.0), fx * fy),
    ];
    Rgb(std::array::from_fn(|i| {
        (corners.iter())
            .map(|(texel, share)| f32::from(texel[i]) * share)
            .sum::<f32>()
            .round() as u8
    }))
}

/// `meshes` alone, with their textures and no light, from `eye`.
pub fn draw(meshes: &[&Mesh], eye: Vec3, strip: Strip) -> RgbImage {
    let triangles: Vec<(&Mesh, usize)> = (meshes.iter())
        .flat_map(|mesh| (0..mesh.triangles.len()).map(move |i| (*mesh, i)))
        .collect();
    RgbImage::from_fn(strip.wide(), strip.tall(), |x, y| {
        let (bearing, slope) = strip.way(x, y);
        let way = Vec2::from_angle(bearing.to_radians()).extend(slope);
        let hit = (triangles.iter())
            .filter_map(|(mesh, i)| {
                let (far, v, w) = meet(eye, way, mesh.triangles[*i])?;
                let [a, b, c] = mesh.uvs[*i];
                let uv = a * (1.0 - v - w) + b * v + c * w;
                let texel = (mesh.picture.as_ref())
                    .map_or([mesh.mean[0], mesh.mean[1], mesh.mean[2], 255], |p| {
                        p.at(uv)
                    });
                (texel[3] > 100).then_some((far, texel))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0));
        hit.map_or(Rgb([30, 30, 34]), |(_, [r, g, b, _])| Rgb([r, g, b]))
    })
}

fn meet(eye: Vec3, way: Vec3, [a, b, c]: [Vec3; 3]) -> Option<(f32, f32, f32)> {
    let (ab, ac) = (b - a, c - a);
    let p = way.cross(ac);
    let det = ab.dot(p);
    if det.abs() < 1e-9 {
        return None;
    }
    let from = eye - a;
    let v = from.dot(p) / det;
    let q = from.cross(ab);
    let w = way.dot(q) / det;
    let far = ac.dot(q) / det;
    (v >= -1e-5 && w >= -1e-5 && v + w <= 1.00001 && far > 0.01).then_some((far, v, w))
}

#[cfg(test)]
mod tests {
    use super::*;

    const STRIP: Strip = Strip {
        px_per_degree: 4.0,
        low: -20.0,
        high: 20.0,
    };

    #[test]
    fn a_bearing_lands_on_its_column_and_the_views_join() {
        assert_eq!(STRIP.x(0.0), 720.0);
        assert_eq!(STRIP.x(90.0), 360.0);
        // Each view is one colour, with a white column at its middle.
        let views = std::array::from_fn(|n| {
            RgbImage::from_fn(401, 401, |x, _| match x {
                199..=201 => Rgb([255; 3]),
                _ => Rgb([n as u8 * 60; 3]),
            })
        });
        let joined = join(&views, STRIP);
        let level = STRIP.y(0.0) as u32;
        for (n, bearing) in VIEWS.into_iter().enumerate() {
            let x = STRIP.x(bearing) as u32 % STRIP.wide();
            assert!(
                joined.get_pixel(x, level).0[0] > 200,
                "the middle of view {n}"
            );
            let beside = STRIP.x(bearing + 30.0) as u32;
            assert_eq!(joined.get_pixel(beside, level).0[0], n as u8 * 60);
        }
    }
}
