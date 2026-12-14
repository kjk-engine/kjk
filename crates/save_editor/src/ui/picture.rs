//! Pictures of the import window without a window, for looking at it on a
//! machine whose screen must not be used: `KJK_EDITOR_PICTURES=<folder>`
//! draws the editor with the window "Import a KOTOR save" in each of its
//! states, paints egui's triangles on the CPU, writes one PNG for each
//! state into the folder, and exits. The import runs for real, so the
//! folder kjk writes into (`KJK_SAVES`, `KJK_HOME`) should be a scratch
//! folder. The editor's other picture, `KJK_EDITOR_SHOT`, needs a window.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use egui::epaint::{ClippedPrimitive, Primitive, Vertex};
use egui::{Color32, TextureId};
use save_editor::model::importer::{Importer, Real, Stage};

use crate::ui::import::ImportWindow;
use crate::ui::{App, Loading};

/// The editor's size in points, as its window opens, and the pixels to a
/// point.
const SIZE: egui::Vec2 = egui::vec2(1100.0, 680.0);
const SCALE: f32 = 1.5;

/// Frames drawn before each picture, so the windows have their sizes.
const SETTLE: usize = 4;

/// The textures egui made, by id: their sizes and premultiplied pixels.
#[derive(Default)]
struct Textures(HashMap<TextureId, ([usize; 2], Vec<Color32>)>);

impl Textures {
    fn update(&mut self, deltas: &egui::TexturesDelta) {
        for (id, delta) in deltas
            .set
            .iter()
            .flat_map(|(id, set)| set.iter().map(move |delta| (id, delta)))
        {
            let egui::ImageData::Color(image) = &delta.image;
            let Some([left, top]) = delta.pos else {
                self.0.insert(*id, (image.size, image.pixels.clone()));
                continue;
            };
            let Some((size, pixels)) = self.0.get_mut(id) else {
                continue;
            };
            for (y, row) in image.pixels.chunks_exact(image.size[0]).enumerate() {
                let start = (top + y) * size[0] + left;
                if let Some(target) = pixels.get_mut(start..start + row.len()) {
                    target.copy_from_slice(row);
                }
            }
        }
        for id in &deltas.free {
            self.0.remove(id);
        }
    }

    /// Texture `id` at `uv`, filtered between its four nearest pixels, as
    /// premultiplied red, green, blue and alpha from 0 to 1. A texture egui
    /// has not made is white.
    fn sample(&self, id: TextureId, uv: egui::Pos2) -> [f32; 4] {
        let Some(([width, height], pixels)) = self.0.get(&id) else {
            return [1.0; 4];
        };
        let (x, y) = (uv.x * *width as f32 - 0.5, uv.y * *height as f32 - 0.5);
        let (fx, fy) = (x - x.floor(), y - y.floor());
        let at = |dx: f32, dy: f32| {
            let column = ((x.floor() + dx).max(0.0) as usize).min(width - 1);
            let row = ((y.floor() + dy).max(0.0) as usize).min(height - 1);
            pixels[row * width + column]
                .to_array()
                .map(|c| f32::from(c) / 255.0)
        };
        let mix =
            |a: [f32; 4], b: [f32; 4], t: f32| std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t);
        mix(
            mix(at(0.0, 0.0), at(1.0, 0.0), fx),
            mix(at(0.0, 1.0), at(1.0, 1.0), fx),
            fy,
        )
    }
}

/// The picture being painted: premultiplied red, green, blue and alpha
/// from 0 to 1 for each pixel, the top row first.
struct Canvas {
    width: usize,
    height: usize,
    pixels: Vec<[f32; 4]>,
}

/// Twice the signed area of the triangle `a`, `b`, `q`.
fn edge(a: egui::Pos2, b: egui::Pos2, q: egui::Pos2) -> f32 {
    (b.x - a.x) * (q.y - a.y) - (b.y - a.y) * (q.x - a.x)
}

impl Canvas {
    fn new(width: usize, height: usize) -> Canvas {
        Canvas {
            width,
            height,
            pixels: vec![[0.0; 4]; width * height],
        }
    }

    /// egui's triangles painted over the canvas in order, each mesh in its
    /// clip rectangle, at `scale` pixels to a point.
    fn paint(&mut self, primitives: &[ClippedPrimitive], textures: &Textures, scale: f32) {
        for primitive in primitives {
            let Primitive::Mesh(mesh) = &primitive.primitive else {
                continue;
            };
            let clip = primitive.clip_rect * scale;
            let clip = [
                clip.min.x.max(0.0) as usize,
                clip.min.y.max(0.0) as usize,
                (clip.max.x.ceil().max(0.0) as usize).min(self.width),
                (clip.max.y.ceil().max(0.0) as usize).min(self.height),
            ];
            for triangle in mesh.indices.as_chunks::<3>().0 {
                let corner = |n: usize| mesh.vertices.get(triangle[n] as usize);
                if let (Some(a), Some(b), Some(c)) = (corner(0), corner(1), corner(2)) {
                    self.triangle([a, b, c], clip, mesh.texture_id, textures, scale);
                }
            }
        }
    }

    fn triangle(
        &mut self,
        corners: [&Vertex; 3],
        [left, top, right, bottom]: [usize; 4],
        texture: TextureId,
        textures: &Textures,
        scale: f32,
    ) {
        let [a, b, c] = corners.map(|vertex| vertex.pos * scale);
        let area = edge(a, b, c);
        if area.abs() < 1e-6 {
            return;
        }
        let low = |values: [f32; 3]| {
            values.into_iter().fold(f32::MAX, f32::min).floor().max(0.0) as usize
        };
        let high =
            |values: [f32; 3]| values.into_iter().fold(f32::MIN, f32::max).ceil().max(0.0) as usize;
        let (x0, x1) = (
            low([a.x, b.x, c.x]).max(left),
            high([a.x, b.x, c.x]).min(right),
        );
        let (y0, y1) = (
            low([a.y, b.y, c.y]).max(top),
            high([a.y, b.y, c.y]).min(bottom),
        );
        let colors = corners.map(|vertex| vertex.color.to_array().map(|c| f32::from(c) / 255.0));
        for y in y0..y1 {
            for x in x0..x1 {
                let q = egui::pos2(x as f32 + 0.5, y as f32 + 0.5);
                let weights = [
                    edge(b, c, q) / area,
                    edge(c, a, q) / area,
                    edge(a, b, q) / area,
                ];
                if weights.iter().any(|weight| *weight < 0.0) {
                    continue;
                }
                let uv = corners
                    .iter()
                    .zip(weights)
                    .fold(egui::Pos2::ZERO, |uv, (vertex, weight)| {
                        uv + vertex.uv.to_vec2() * weight
                    });
                let sampled = textures.sample(texture, uv);
                let source: [f32; 4] = std::array::from_fn(|i| {
                    (0..3).map(|n| colors[n][i] * weights[n]).sum::<f32>() * sampled[i]
                });
                let target = &mut self.pixels[y * self.width + x];
                for i in 0..4 {
                    target[i] = source[i] + target[i] * (1.0 - source[3]);
                }
            }
        }
    }

    /// The canvas written as a PNG.
    fn save(&self, path: &Path) -> Result<(), String> {
        let bytes: Vec<u8> = self
            .pixels
            .iter()
            .flat_map(|[r, g, b, a]| {
                let straight = |c: f32| if *a > 0.0 { c / a } else { 0.0 };
                [straight(*r), straight(*g), straight(*b), *a]
                    .map(|c| (c.clamp(0.0, 1.0) * 255.0).round() as u8)
            })
            .collect();
        image::RgbaImage::from_raw(self.width as u32, self.height as u32, bytes)
            .ok_or("the picture's size does not match its pixels")?
            .save(path)
            .map_err(|error| format!("{} could not be written: {error}", path.display()))
    }
}

/// The editor drawn without a window, and the pictures written of it.
struct Pictures {
    ctx: egui::Context,
    app: App,
    textures: Textures,
    folder: PathBuf,
    written: Vec<PathBuf>,
}

impl Pictures {
    /// The editor drawn a few frames, and the last frame written as
    /// `<name>.png`.
    fn take(&mut self, name: &str) -> Result<(), String> {
        let mut primitives = Vec::new();
        let mut scale = SCALE;
        for _ in 0..SETTLE {
            let mut input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, SIZE)),
                ..egui::RawInput::default()
            };
            input
                .viewports
                .entry(egui::ViewportId::ROOT)
                .or_default()
                .native_pixels_per_point = Some(SCALE);
            let app = &mut self.app;
            let output = self.ctx.run_ui(input, |ui| {
                app.frame(ui);
            });
            self.textures.update(&output.textures_delta);
            scale = output.pixels_per_point;
            primitives = self.ctx.tessellate(output.shapes, scale);
        }
        let size = SIZE * scale;
        let mut canvas = Canvas::new(size.x.round() as usize, size.y.round() as usize);
        canvas.paint(&primitives, &self.textures, scale);
        let path = self.folder.join(format!("{name}.png"));
        canvas.save(&path)?;
        eprintln!("saved {}", path.display());
        self.written.push(path);
        Ok(())
    }

    fn model(&mut self) -> &mut Importer<Real> {
        &mut self
            .app
            .importer
            .get_or_insert_with(|| ImportWindow::new(&self.app.discovery))
            .model
    }

    /// The first save listed that `wanted` accepts, picked; whether there
    /// was one.
    fn pick(&mut self, wanted: impl Fn(&save_editor::model::vanilla::Found) -> bool) -> bool {
        let model = self.model();
        let Some(index) = model.saves.iter().position(wanted) else {
            return false;
        };
        model.pick(index);
        true
    }
}

/// The pictures of the import window's states written into `folder`.
pub fn pictures(
    folder: &Path,
    fonts: save_editor::model::fonts::Fonts,
) -> Result<Vec<PathBuf>, String> {
    std::fs::create_dir_all(folder)
        .map_err(|error| format!("{} could not be made: {error}", folder.display()))?;
    let ctx = egui::Context::default();
    super::use_fonts(&ctx, fonts);
    let mut app = App::new(&ctx);
    // The installs' names and pictures, read before the first picture.
    for loading in app.catalogs.values_mut() {
        if let Loading::Pending(receive) = loading
            && let Ok(result) = receive.recv()
        {
            *loading = Loading::Ready(result.map(Box::new));
        }
    }
    let mut pictures = Pictures {
        ctx,
        app,
        textures: Textures::default(),
        folder: folder.to_path_buf(),
        written: Vec::new(),
    };
    pictures.model();
    pictures.take("01-looking")?;
    pictures.model().wait();
    pictures.take("02-found")?;
    if pictures.pick(|found| found.summary.is_err()) {
        pictures.take("03-damaged")?;
    }
    let installed: Vec<vfs::Game> = pictures
        .app
        .discovery
        .installs
        .iter()
        .map(|install| install.game)
        .collect();
    let without = |found: &save_editor::model::vanilla::Found| {
        found
            .summary
            .as_ref()
            .is_ok_and(|summary| !installed.contains(&summary.game))
    };
    if pictures.pick(without) {
        pictures.model().check();
        pictures.model().wait();
        pictures.take("04-no-install")?;
    }
    let importable = |found: &save_editor::model::vanilla::Found| {
        found
            .summary
            .as_ref()
            .is_ok_and(|summary| installed.contains(&summary.game))
    };
    if pictures.pick(importable) {
        pictures.take("05-picked")?;
        pictures.model().check();
        pictures.take("06-checking")?;
        pictures.model().wait();
        pictures.take("07-report")?;
        if pictures.model().stage == Stage::Ready {
            let root = pictures.app.root.clone();
            pictures.model().import(root.as_deref());
            pictures.take("08-importing")?;
            pictures.model().wait();
            pictures.take("09-imported")?;
        }
    }
    if let Some(window) = pictures.app.importer.as_mut() {
        window.places_open = Some(true);
        pictures.take("10-folders")?;
    }
    Ok(pictures.written)
}
