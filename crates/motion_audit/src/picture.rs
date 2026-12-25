//! Pictures of posed bodies, drawn without a graphics card: for a quick look
//! at a clip from several sides. Studio and the game have the last word.

use glam::{Affine3A, Vec2, Vec3};

use crate::figure::{Figure, Part};
use crate::subject::cloth;

/// A picture with a depth for each pixel.
pub struct Canvas {
    pub wide: usize,
    pub high: usize,
    pub pixels: Vec<[u8; 3]>,
    depth: Vec<f32>,
}

/// Where the picture is taken from.
#[derive(Debug, Clone, Copy)]
pub struct Camera {
    /// What it looks at.
    pub at: Vec3,
    /// The way from there to the camera.
    pub from: Vec3,
    /// How much of the world is seen from the bottom to the top (metres).
    pub tall: f32,
}

impl Camera {
    fn axes(&self) -> [Vec3; 3] {
        let back = self.from.normalize_or(Vec3::Y);
        let up = if back.z.abs() > 0.95 {
            Vec3::Y
        } else {
            Vec3::Z
        };
        let right = up.cross(back).normalize_or(Vec3::X);
        [right, back.cross(right), back]
    }
}

pub const SKIN: [f32; 3] = [0.86, 0.66, 0.56];
pub const CLOTH: [f32; 3] = [0.25, 0.32, 0.45];
pub const METAL: [f32; 3] = [0.45, 0.47, 0.50];
pub const BLADE: [f32; 3] = [0.95, 0.25, 0.2];

/// The triangle with its front on the side of `way`.
fn towards([a, b, c]: [Vec3; 3], way: Vec3) -> [Vec3; 3] {
    if (b - a).cross(c - a).dot(way) < 0.0 {
        [a, c, b]
    } else {
        [a, b, c]
    }
}

impl Canvas {
    pub fn new(wide: usize, high: usize) -> Canvas {
        Canvas {
            wide,
            high,
            pixels: vec![[236, 238, 240]; wide * high],
            depth: vec![f32::MIN; wide * high],
        }
    }

    /// Draws triangles with a normal at each corner into the part of the
    /// picture that starts at column `left` and is `wide` columns wide.
    pub fn draw(
        &mut self,
        (left, wide): (usize, usize),
        camera: &Camera,
        triangles: impl Iterator<Item = ([Vec3; 3], [Vec3; 3])>,
        colour: [f32; 3],
    ) {
        let [right, up, back] = camera.axes();
        let scale = self.high as f32 / camera.tall;
        let middle = Vec2::new(left as f32 + wide as f32 / 2.0, self.high as f32 / 2.0);
        let seen = |p: Vec3| {
            let off = p - camera.at;
            (
                middle + Vec2::new(off.dot(right), -off.dot(up)) * scale,
                off.dot(back),
            )
        };
        let light = (right * -0.5 + up * 0.7 + back * 0.8).normalize();
        for (points, normals) in triangles {
            // The inside of the skin shows darker and red.
            let way = (points[1] - points[0]).cross(points[2] - points[0]);
            let inside = way.normalize_or_zero().dot(back) < -0.15;
            let [a, b, c] = points.map(seen);
            let whole = (b.0 - a.0).perp_dot(c.0 - a.0);
            if whole.abs() < 1e-6 {
                continue;
            }
            let low =
                a.0.min(b.0)
                    .min(c.0)
                    .floor()
                    .max(Vec2::new(left as f32, 0.0));
            let high = a.0.max(b.0).max(c.0).ceil().min(Vec2::new(
                (left + wide) as f32 - 1.0,
                self.high as f32 - 1.0,
            ));
            if high.x < low.x || high.y < low.y {
                continue;
            }
            for y in low.y as usize..=high.y as usize {
                for x in low.x as usize..=high.x as usize {
                    let p = Vec2::new(x as f32 + 0.5, y as f32 + 0.5);
                    let u = (b.0 - p).perp_dot(c.0 - p) / whole;
                    let v = (c.0 - p).perp_dot(a.0 - p) / whole;
                    let w = 1.0 - u - v;
                    if u < 0.0 || v < 0.0 || w < 0.0 {
                        continue;
                    }
                    let depth = u * a.1 + v * b.1 + w * c.1;
                    let index = y * self.wide + x;
                    if depth <= self.depth[index] {
                        continue;
                    }
                    self.depth[index] = depth;
                    let normal =
                        (normals[0] * u + normals[1] * v + normals[2] * w).normalize_or_zero();
                    let shade = 0.32
                        + 0.68 * normal.dot(light).abs().min(1.0) * if inside { 0.3 } else { 1.0 };
                    let rim = 1.0 - 0.35 * (1.0 - normal.dot(back).abs()).powi(3);
                    self.pixels[index] = [0, 1, 2].map(|i| {
                        let tint = if inside && i > 0 { 0.35 } else { 1.0 };
                        ((colour[i] * shade * rim * tint).clamp(0.0, 1.0).powf(0.75) * 255.0) as u8
                    });
                }
            }
        }
    }

    /// The floor's lines every 20 cm round `at`, and its edge from the side.
    pub fn floor(&mut self, view: (usize, usize), camera: &Camera, at: Vec3) {
        let from = Vec3::new((at.x / 0.2).round() * 0.2, (at.y / 0.2).round() * 0.2, 0.0);
        let mut lines = Vec::new();
        for i in -6..=6 {
            let off = i as f32 * 0.2;
            for (way, across) in [(Vec3::X, Vec3::Y), (Vec3::Y, Vec3::X)] {
                let a = from + across * off - way * 1.2;
                let b = from + across * off + way * 1.2;
                let half = across * 0.0025 + Vec3::Z * 0.0;
                let thick = Vec3::Z * 0.0025;
                lines.push([a - half, b - half, b + half]);
                lines.push([a - half, b + half, a + half]);
                lines.push([a - thick, b - thick, b]);
                lines.push([a - thick, b, a]);
            }
        }
        let up = [camera.axes()[2]; 3];
        self.draw(
            view,
            camera,
            lines.into_iter().map(|t| (towards(t, up[0]), up)),
            [0.45, 0.6, 0.45],
        );
    }

    pub fn figure(
        &mut self,
        view: (usize, usize),
        camera: &Camera,
        figure: &Figure,
        nodes: &[Affine3A],
    ) {
        self.parts(view, camera, (figure, nodes), |_| true);
    }

    /// Only the parts of the body that are `wanted`.
    pub fn parts(
        &mut self,
        view: (usize, usize),
        camera: &Camera,
        (figure, nodes): (&Figure, &[Affine3A]),
        wanted: impl Fn(Part) -> bool,
    ) {
        let (mut points, mut normals) = (Vec::new(), Vec::new());
        figure.skin(nodes, &mut points);
        figure.normals(nodes, &mut normals);
        for layer in &figure.layers {
            let colour = if cloth(&layer.name) { CLOTH } else { SKIN };
            let of = |t: &[u32; 3]| {
                (
                    t.map(|i| points[i as usize]),
                    t.map(|i| normals[i as usize]),
                )
            };
            let seen = |t: &&[u32; 3]| t.iter().all(|&i| wanted(figure.parts[i as usize]));
            self.draw(
                view,
                camera,
                layer.triangles.iter().filter(seen).map(of),
                colour,
            );
        }
    }

    pub fn solid(
        &mut self,
        view: (usize, usize),
        camera: &Camera,
        node: Affine3A,
        triangles: &[[Vec3; 3]],
        colour: [f32; 3],
    ) {
        let of = |t: &[Vec3; 3]| {
            let t = t.map(|p| node.transform_point3(p));
            let mut normal = (t[1] - t[0]).cross(t[2] - t[0]).normalize_or_zero();
            if normal.dot(camera.from) < 0.0 {
                normal = -normal;
            }
            (towards(t, normal), [normal; 3])
        };
        self.draw(view, camera, triangles.iter().map(of), colour);
    }

    /// A blade as a thin ribbon that faces the camera.
    pub fn line(&mut self, view: (usize, usize), camera: &Camera, [a, b]: [Vec3; 2], half: f32) {
        let across = (b - a).cross(camera.from).normalize_or_zero() * half;
        let up = [camera.axes()[2]; 3];
        let ribbon = [
            [a - across, b - across, b + across],
            [a - across, b + across, a + across],
        ];
        self.draw(
            view,
            camera,
            ribbon.into_iter().map(|t| (towards(t, up[0]), up)),
            BLADE,
        );
    }

    /// Lays another picture into this one.
    pub fn paste(&mut self, other: &Canvas, (x, y): (usize, usize)) {
        for row in 0..other.high.min(self.high.saturating_sub(y)) {
            let count = other.wide.min(self.wide.saturating_sub(x));
            let to = (y + row) * self.wide + x;
            let from = row * other.wide;
            self.pixels[to..to + count].copy_from_slice(&other.pixels[from..from + count]);
        }
    }

    pub fn save(&self, path: &std::path::Path) -> Result<(), String> {
        let told = |e: &dyn std::fmt::Display| format!("{}: {e}", path.display());
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder).map_err(|e| told(&e))?;
        }
        image::save_buffer(
            path,
            &self.pixels.concat(),
            self.wide as u32,
            self.high as u32,
            image::ExtendedColorType::Rgb8,
        )
        .map_err(|e| told(&e))
    }
}
