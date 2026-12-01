//! Quick pictures of a replay: chosen frames of the body and its robe from
//! the side, drawn on the CPU without the game, so that a change to the
//! solvers can be looked at before any recording.
//!
//! Each frame is drawn in its own square, looking at the pelvis from where
//! the game's side camera stands (`KJK_SIDE_CAM`'s yaw), with an
//! orthographic view `VIEW_HEIGHT` metres tall.
//! The robe is drawn in `ROBE`, the rest of the body in `SKIN`, each
//! triangle lit by its face's turn toward the viewer. The squares of one
//! row are the frames in time order. The first row is this build, and a
//! second row is the build that `Options::against` exported, when there is
//! one. Each square shows its game time in its top left corner.

use glam::{Mat4, Vec3};
use image::{Rgb, RgbImage};

use crate::replay::Seen;

/// The height of the world in one square (metres).
const VIEW_HEIGHT: f32 = 2.6;
const BACKGROUND: [u8; 3] = [236, 233, 226];
const SKIN: [f32; 3] = [150.0, 150.0, 160.0];
const ROBE: [f32; 3] = [170.0, 110.0, 60.0];
const LEGS: [u8; 3] = [230, 0, 200];
/// The radius of a leg's line in the game look (metres).
const LEG_RADIUS: f32 = 0.03;
/// The colour of the hair's strands, drawn over the meshes.
const HAIR: [u8; 3] = [30, 190, 230];
/// The colour of the leg vertices poking through the robe, by cause
/// (`replay::pokes::Cause`): the skinned place inside in red, between the
/// corners in yellow, an opening of the robe in cyan, a sunk corner in
/// green, hidden by another garment in the clips' own skin in magenta, a
/// corner that rests close to the leg in white, and past the fit in blue.
const POKES: [[u8; 3]; 7] = [
    [230, 20, 20],
    [250, 210, 0],
    [0, 200, 230],
    [0, 200, 60],
    [200, 0, 255],
    [255, 255, 255],
    [30, 60, 255],
];

const MESH_COLOURS: [[f32; 3]; 6] = [
    [180.0, 110.0, 60.0],
    [60.0, 140.0, 200.0],
    [200.0, 70.0, 70.0],
    [90.0, 170.0, 90.0],
    [200.0, 180.0, 60.0],
    [150.0, 90.0, 190.0],
];

/// The share of a triangle's colour that its lighting does not change.
const AMBIENT: f32 = 0.35;

/// Where the pictures look from and how large they are.
#[derive(Debug, Clone, Copy)]
pub struct Camera {
    /// Where the view looks from, as the yaw of `KJK_SIDE_CAM`: degrees
    /// around the world's up axis from the world's +X axis.
    pub yaw: f32,
    /// The side of one square (pixels).
    pub size: u32,
    /// Draw as the game does: the back faces culled, and the legs' lines
    /// in `LEGS` under the meshes, so that a leg that nothing covers shows.
    /// A last row then draws the clips' own skin the same way.
    pub game: bool,
}

/// One frame drawn: its game time and its squares, one for each row.
struct Shot {
    ms: f64,
    rows: Vec<RgbImage>,
}

/// The frames of a replay that the pictures show, collected while it runs
/// (`take`).
pub struct Sheet {
    camera: Camera,
    /// The game times wanted (milliseconds), in order.
    wanted: Vec<f64>,
    shots: Vec<Shot>,
}

impl Sheet {
    pub fn new(camera: Camera, mut seconds: Vec<f64>) -> Sheet {
        seconds.sort_by(f64::total_cmp);
        Sheet {
            camera,
            wanted: seconds.into_iter().map(|s| s * 1000.0).collect(),
            shots: Vec::new(),
        }
    }

    /// Draws the frame `seen` when it is the first frame at or after the
    /// next wanted game time.
    pub fn take(&mut self, seen: &Seen) {
        let Some(&next) = self.wanted.get(self.shots.len()) else {
            return;
        };
        if seen.ms < next {
            return;
        }
        let (mut first, depth) = drawn(seen, seen.solved, self.camera);
        if self.camera.game {
            mark(&mut first, &depth, seen, self.camera);
        }
        let mut rows = vec![first];
        if let Some(against) = seen.against {
            rows.push(draw(seen, against, self.camera));
        }
        if self.camera.game {
            rows.push(draw(seen, seen.animated, self.camera));
        }
        self.shots.push(Shot { ms: seen.ms, rows });
    }

    /// The game times of the frames drawn (seconds).
    pub fn times(&self) -> Vec<f64> {
        self.shots.iter().map(|shot| shot.ms / 1000.0).collect()
    }

    /// The squares in one picture, the frames left to right.
    pub fn picture(&self) -> RgbImage {
        let size = self.camera.size;
        let rows = self.shots.iter().map(|s| s.rows.len()).max().unwrap_or(1) as u32;
        let columns = self.shots.len().max(1) as u32;
        let mut out = RgbImage::from_pixel(size * columns, size * rows, Rgb(BACKGROUND));
        for (column, shot) in self.shots.iter().enumerate() {
            for (row, square) in shot.rows.iter().enumerate() {
                image::imageops::replace(
                    &mut out,
                    square,
                    i64::from(column as u32 * size),
                    i64::from(row as u32 * size),
                );
            }
            write_time(&mut out, (column as u32 * size + 4, 4), shot.ms / 1000.0);
        }
        out
    }
}

/// Where the view of `camera` puts the point `p` of `seen`: across and
/// down the square in pixels, and its depth. `KJK_PICTURE_LEGS=1` shows
/// the legs close up, a view 1.4 m tall centred 0.5 m below the pelvis.
fn projection(seen: &Seen, camera: Camera) -> (Vec3, impl Fn(Vec3) -> (f32, f32, f32) + Copy) {
    let size = camera.size as f32;
    let pelvis = seen.world[seen.pelvis].w_axis.truncate();
    let turn = camera.yaw.to_radians();
    let toward = Vec3::new(turn.cos(), turn.sin(), 0.0);
    let across = Vec3::Z.cross(toward);
    let (height, centre) = match std::env::var_os("KJK_PICTURE_LEGS") {
        Some(_) => (1.4, pelvis - Vec3::Z * 0.5),
        None => (VIEW_HEIGHT, pelvis + Vec3::Z * VIEW_HEIGHT * 0.05),
    };
    let scale = size / height;
    let project = move |p: Vec3| {
        let d = p - centre;
        (
            size / 2.0 + d.dot(across) * scale,
            size / 2.0 - d.z * scale,
            -d.dot(toward),
        )
    };
    (toward, project)
}

/// How far behind the nearest surface drawn a poking vertex may be and
/// still be marked (metres).
const MARK_DEPTH: f32 = 0.01;

/// The leg vertices poking through the robe (`Seen::pokes`) that the view
/// sees, marked on `out` in their cause's colour (`POKES`). `depth` is the depth of each pixel
/// drawn.
fn mark(out: &mut RgbImage, depth: &[f32], seen: &Seen, camera: Camera) {
    let (_, project) = projection(seen, camera);
    for &(p, cause) in seen.pokes {
        let (x, y, z) = project(p);
        let (Ok(px), Ok(py)) = (u32::try_from(x as i64), u32::try_from(y as i64)) else {
            continue;
        };
        if px >= out.width() || py >= out.height() {
            continue;
        }
        if z > depth[(py * out.width() + px) as usize] + MARK_DEPTH {
            continue;
        }
        for dy in -3..=3 {
            for dx in -3..=3 {
                let (x, y) = (x as i64 + dx, y as i64 + dy);
                if (0..out.width() as i64).contains(&x) && (0..out.height() as i64).contains(&y) {
                    out.put_pixel(x as u32, y as u32, Rgb(POKES[cause.min(POKES.len() - 1)]));
                }
            }
        }
    }
}

/// The body of `seen`, with its skinned meshes where `skinned` places them,
/// drawn in one square.
fn draw(seen: &Seen, skinned: &[Vec<Vec3>], camera: Camera) -> RgbImage {
    drawn(seen, skinned, camera).0
}

/// `draw`, with the depth of each pixel.
fn drawn(seen: &Seen, skinned: &[Vec<Vec3>], camera: Camera) -> (RgbImage, Vec<f32>) {
    let size = camera.size;
    let mut out = RgbImage::from_pixel(size, size, Rgb(BACKGROUND));
    let mut depth = vec![f32::INFINITY; (size * size) as usize];
    let (toward, project) = projection(seen, camera);
    let across = Vec3::Z.cross(toward);
    if camera.game {
        for (a, b) in legs(seen) {
            let way = (b - a).normalize_or_zero();
            let side = (way.cross(toward).try_normalize()).unwrap_or(across) * LEG_RADIUS;
            let up = toward.cross(across) * LEG_RADIUS;
            let caps = [a, b].map(|end| {
                let r = across * LEG_RADIUS;
                [end - r - up, end + r - up, end + r + up, end - r + up]
            });
            for quad in [[a - side, a + side, b + side, b - side], caps[0], caps[1]] {
                let quad = quad.map(&project);
                fill(&mut out, &mut depth, [quad[0], quad[1], quad[2]], LEGS);
                fill(&mut out, &mut depth, [quad[0], quad[2], quad[3]], LEGS);
            }
        }
    }
    for (index, mesh) in seen.ir.meshes.iter().enumerate() {
        if mesh.referenced {
            continue;
        }
        let placed: Vec<Vec3> = match skinned.get(index).filter(|at| !at.is_empty()) {
            Some(at) => at.clone(),
            None if mesh.skin.is_none() => {
                let node: Mat4 = seen.world[mesh.node];
                (mesh.positions.iter())
                    .map(|&p| node.transform_point3(Vec3::from_array(p)))
                    .collect()
            }
            None => continue,
        };
        let loose = seen.loose.get(index).map_or(&[][..], Vec::as_slice);
        for t in mesh.indices.as_chunks::<3>().0 {
            let [a, b, c] = t.map(|v| v as usize);
            let (Some(&pa), Some(&pb), Some(&pc)) = (placed.get(a), placed.get(b), placed.get(c))
            else {
                continue;
            };
            let robe = [a, b, c]
                .iter()
                .any(|&v| loose.get(v).is_some_and(|&share| share >= 0.5));
            let normal = (pb - pa).cross(pc - pa).normalize_or_zero();
            if camera.game && normal.dot(toward) < 0.0 {
                continue;
            }
            let light = AMBIENT + (1.0 - AMBIENT) * normal.dot(toward).abs();
            // `KJK_PICTURE_MESHES=1` gives each robe mesh its own colour, to
            // tell a cape from the skirt under it.
            let base = match robe && std::env::var_os("KJK_PICTURE_MESHES").is_some() {
                true => MESH_COLOURS[index % MESH_COLOURS.len()],
                false if robe => ROBE,
                false => SKIN,
            };
            let colour = base.map(|c| (c * light).min(255.0) as u8);
            fill(
                &mut out,
                &mut depth,
                [project(pa), project(pb), project(pc)],
                colour,
            );
        }
    }
    for &[a, b] in seen.hair {
        let (a, b) = (project(a), project(b));
        let steps =
            ((b.0 - a.0).abs().max((b.1 - a.1).abs()).ceil() as usize).clamp(1, 4 * size as usize);
        for k in 0..=steps {
            let t = k as f32 / steps as f32;
            let (x, y) = (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t);
            for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                let (x, y) = (x as i64 + dx, y as i64 + dy);
                if (0..size as i64).contains(&x) && (0..size as i64).contains(&y) {
                    out.put_pixel(x as u32, y as u32, Rgb(HAIR));
                }
            }
        }
    }
    (out, depth)
}

/// The side of a square of the bare legs measure (`bare_legs`), in
/// pixels, each about 2 cm.
const MEASURE_SIZE: u32 = 128;

/// The leg pixels of `seen` that its solved meshes leave bare and the
/// clips' own skin covers, drawn as the game draws them from the four
/// sides of the body, summed, and the same for the other build's meshes
/// when the frame has them. Nihilus has no legs under his robe, so a leg
/// that the robe leaves bare is a hole in him where the leg should be.
pub fn bare_legs(seen: &Seen) -> (usize, Option<usize>) {
    let mut ours = 0;
    let mut theirs = seen.against.map(|_| 0);
    for yaw in [0.0f32, 90.0, 180.0, 270.0] {
        let camera = Camera {
            yaw,
            size: MEASURE_SIZE,
            game: true,
        };
        let animated = draw(seen, seen.animated, camera);
        let bare = |meshes: &[Vec<Vec3>]| {
            (draw(seen, meshes, camera).pixels().zip(animated.pixels()))
                .filter(|(solved, animated)| solved.0 == LEGS && animated.0 != LEGS)
                .count()
        };
        ours += bare(seen.solved);
        if let (Some(count), Some(against)) = (theirs.as_mut(), seen.against) {
            *count += bare(against);
        }
    }
    (ours, theirs)
}

/// Each leg's lines, from the hip to the knee and from the knee to the
/// ankle, where the nodes of `seen` are.
fn legs(seen: &Seen) -> Vec<(Vec3, Vec3)> {
    let at = |node: usize| seen.world[node].w_axis.truncate();
    let parent = |node: usize| seen.ir.nodes[node].parent;
    (["lfoot_g", "rfoot_g"].iter())
        .filter_map(|name| {
            let foot = seen.ir.node_index(name)?;
            let shin = parent(foot)?;
            let thigh = parent(shin)?;
            Some([(at(thigh), at(shin)), (at(shin), at(foot))])
        })
        .flatten()
        .collect()
}

/// One triangle filled where it is nearer than what is drawn.
fn fill(out: &mut RgbImage, depth: &mut [f32], t: [(f32, f32, f32); 3], colour: [u8; 3]) {
    let (width, height) = (out.width() as i32, out.height() as i32);
    let [(x0, y0, z0), (x1, y1, z1), (x2, y2, z2)] = t;
    let area = (x1 - x0) * (y2 - y0) - (x2 - x0) * (y1 - y0);
    if area.abs() < 1e-6 {
        return;
    }
    let left = x0.min(x1).min(x2).floor().max(0.0) as i32;
    let right = (x0.max(x1).max(x2).ceil() as i32).min(width - 1);
    let top = y0.min(y1).min(y2).floor().max(0.0) as i32;
    let bottom = (y0.max(y1).max(y2).ceil() as i32).min(height - 1);
    for y in top..=bottom {
        for x in left..=right {
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            let w0 = ((x1 - px) * (y2 - py) - (x2 - px) * (y1 - py)) / area;
            let w1 = ((x2 - px) * (y0 - py) - (x0 - px) * (y2 - py)) / area;
            let w2 = 1.0 - w0 - w1;
            if w0 < 0.0 || w1 < 0.0 || w2 < 0.0 {
                continue;
            }
            let z = w0 * z0 + w1 * z1 + w2 * z2;
            let slot = (y * width + x) as usize;
            if z < depth[slot] {
                depth[slot] = z;
                out.put_pixel(x as u32, y as u32, Rgb(colour));
            }
        }
    }
}

/// The digits 0 to 9 and a point, 3 pixels wide and 5 high, a row of bits
/// each.
const DIGITS: [[u8; 5]; 11] = [
    [7, 5, 5, 5, 7],
    [2, 6, 2, 2, 7],
    [7, 1, 7, 4, 7],
    [7, 1, 7, 1, 7],
    [5, 5, 7, 1, 1],
    [7, 4, 7, 1, 7],
    [7, 4, 7, 5, 7],
    [7, 1, 1, 1, 1],
    [7, 5, 7, 5, 7],
    [7, 5, 7, 1, 7],
    [0, 0, 0, 0, 2],
];

/// The game time `seconds`, to a hundredth, written at `at` in pixels 3
/// times the font's size.
fn write_time(out: &mut RgbImage, at: (u32, u32), seconds: f64) {
    const SCALE: u32 = 3;
    let text = format!("{seconds:.2}");
    for (k, ch) in text.chars().enumerate() {
        let glyph = match ch {
            '.' => DIGITS[10],
            ch => match ch.to_digit(10) {
                Some(d) => DIGITS[d as usize],
                None => continue,
            },
        };
        for (row, bits) in glyph.iter().enumerate() {
            for column in 0..3u32 {
                if bits >> (2 - column) & 1 == 0 {
                    continue;
                }
                for dy in 0..SCALE {
                    for dx in 0..SCALE {
                        let x = at.0 + (k as u32 * 4 + column) * SCALE + dx;
                        let y = at.1 + row as u32 * SCALE + dy;
                        if x < out.width() && y < out.height() {
                            out.put_pixel(x, y, Rgb([20, 20, 20]));
                        }
                    }
                }
            }
        }
    }
}
