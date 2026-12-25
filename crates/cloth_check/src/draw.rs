//! Pictures of a frame from four sides, drawn on the CPU.

use glam::Vec3;
use image::{Rgb, RgbImage};

/// A mesh to draw: its points with their normals, its triangles and its
/// colour.
pub struct Piece {
    pub points: Vec<(Vec3, Vec3)>,
    pub triangles: Vec<[u32; 3]>,
    pub colour: [f32; 3],
}

const BACKGROUND: [u8; 3] = [236, 236, 232];

/// The views, each as the way from the body to the viewer.
const VIEWS: [Vec3; 4] = [Vec3::Y, Vec3::X, Vec3::NEG_Y, Vec3::NEG_X];

/// Draws the pieces from the front, the right, the back and the left, side by
/// side. `middle` is the middle of the picture and `height` its height in
/// metres.
pub fn draw(
    pieces: &[Piece],
    middle: Vec3,
    height: f32,
    size: u32,
    marks: &[(Vec3, [u8; 3])],
) -> RgbImage {
    let wide = size * 7 / 8;
    let mut out = RgbImage::from_pixel(wide * 4, size, Rgb(BACKGROUND));
    for (at, view) in VIEWS.iter().enumerate() {
        side(
            &mut out,
            (at as u32 * wide, wide),
            pieces,
            (*view, middle, height),
            marks,
        );
    }
    out
}

fn side(
    out: &mut RgbImage,
    (left, wide): (u32, u32),
    pieces: &[Piece],
    (view, middle, height): (Vec3, Vec3, f32),
    marks: &[(Vec3, [u8; 3])],
) {
    let tall = out.height();
    let scale = tall as f32 / height;
    let across = Vec3::Z.cross(view);
    let project = |p: Vec3| {
        let d = p - middle;
        Vec3::new(
            wide as f32 / 2.0 + d.dot(across) * scale,
            tall as f32 / 2.0 - d.z * scale,
            d.dot(view),
        )
    };
    let light = (view * 0.6 + across * 0.45 + Vec3::Z * 0.75).normalize();
    let mut depth = vec![f32::MIN; (wide * tall) as usize];
    for piece in pieces {
        let flat: Vec<Vec3> = piece.points.iter().map(|x| project(x.0)).collect();
        for t in &piece.triangles {
            let [a, b, c] = t.map(|k| flat[k as usize]);
            let [na, nb, nc] = t.map(|k| piece.points[k as usize].1);
            let area = (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x);
            if area.abs() < 1e-9 {
                continue;
            }
            let (low, high) = (a.min(b).min(c), a.max(b).max(c));
            let (x0, x1) = (
                (low.x - 0.5).ceil().max(0.0) as u32,
                (high.x + 0.5).min(wide as f32) as u32,
            );
            let (y0, y1) = (
                (low.y - 0.5).ceil().max(0.0) as u32,
                (high.y + 0.5).min(tall as f32) as u32,
            );
            for y in y0..y1 {
                for x in x0..x1 {
                    let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
                    let v = ((px - a.x) * (c.y - a.y) - (py - a.y) * (c.x - a.x)) / area;
                    let w = ((b.x - a.x) * (py - a.y) - (b.y - a.y) * (px - a.x)) / area;
                    let u = 1.0 - v - w;
                    if u < 0.0 || v < 0.0 || w < 0.0 {
                        continue;
                    }
                    let z = a.z * u + b.z * v + c.z * w;
                    let slot = &mut depth[(y * wide + x) as usize];
                    if z <= *slot {
                        continue;
                    }
                    *slot = z;
                    let n = (na * u + nb * v + nc * w).normalize_or(view);
                    // The back of a surface is drawn darker, so that a
                    // turned mesh shows.
                    let shade = match n.dot(view) >= 0.0 {
                        true => 0.30 + 0.75 * n.dot(light).max(0.0),
                        false => 0.12 + 0.30 * (-n).dot(light).max(0.0),
                    };
                    let colour = piece.colour.map(|x| (x * shade).clamp(0.0, 255.0) as u8);
                    out.put_pixel(left + x, y, Rgb(colour));
                }
            }
        }
    }
    for (p, colour) in marks {
        let q = project(*p);
        for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
            let (x, y) = (q.x as i64 + dx, q.y as i64 + dy);
            if (0..i64::from(wide)).contains(&x) && (0..i64::from(tall)).contains(&y) {
                let at = (y as u32 * wide + x as u32) as usize;
                if depth[at] <= q.z + 0.012 {
                    out.put_pixel(left + x as u32, y as u32, Rgb(*colour));
                }
            }
        }
    }
}
