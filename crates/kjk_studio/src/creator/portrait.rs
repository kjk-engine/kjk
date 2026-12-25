//! Small portraits of characters for the creator's buttons. They are drawn on
//! the CPU from the same bank, skin recipe and hair as the live character.

use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, PoisonError, Weak};

use asset_odyssey::model::MeshIr;
use bevy::math::{Mat3, Vec2, Vec3};
use bevy_egui::egui;
use vfs::resolver::Resolver;

use super::bank::{Bank, BankSum, Changes};
use super::file::{KeyValue, Keys, Person};
use super::hair::{self, Style};
use super::look::{self, Rgba};
use super::regions::Regions;
use super::shape::{Bound, whole_name};
use super::skin::{Folders, Mixer};
use super::{weigh, worker};

/// Pixels along each side.
const SIDE: usize = 168;
/// Each pixel is the average of this many squared.
const FINE: usize = 2;
/// Texels along each side of the skin and hair pictures.
const TEXELS: usize = 1024;

/// The skin pictures in memory, shared by all portraits of one round.
pub(super) type SharedMixer = Arc<Mutex<Option<Mixer>>>;

/// Finds the shared pictures again for the next portrait. Only the portraits
/// that wait to be drawn hold the pictures, which take about 150 MB, so the
/// memory is free again after the last one.
#[derive(Default)]
pub(super) struct KeptMixer(Mutex<Weak<Mutex<Option<Mixer>>>>);

impl KeptMixer {
    pub(super) fn take(&self) -> SharedMixer {
        let mut kept = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        kept.upgrade().unwrap_or_else(|| {
            let new = SharedMixer::default();
            *kept = Arc::downgrade(&new);
            new
        })
    }
}

/// Everything that a portrait needs, so that another thread can draw it.
pub(super) struct Sitter {
    pub(super) bank: Arc<Bank>,
    pub(super) regions: Arc<Regions>,
    pub(super) head: Bound,
    pub(super) person: Person,
    pub(super) styles: Vec<PathBuf>,
    pub(super) skin: Option<Folders>,
    pub(super) eye: Option<PathBuf>,
    pub(super) brow: Option<PathBuf>,
    pub(super) lash: Option<PathBuf>,
    pub(super) resolver: Resolver,
    pub(super) mixer: SharedMixer,
}

/// A picture with rows from the top and what its colour is multiplied by.
struct Paint {
    picture: Option<Rgba>,
    tint: [f32; 3],
    /// The picture's own colour is only light and dark, and this is the
    /// colour.
    color: Option<[f32; 3]>,
    gloss: f32,
}

impl Paint {
    fn sample(&self, uv: Vec2) -> [f32; 4] {
        let Some(picture) = &self.picture else {
            return [self.tint[0], self.tint[1], self.tint[2], 1.0];
        };
        let x = (uv.x.rem_euclid(1.0) * picture.width as f32) as usize;
        let y = ((1.0 - uv.y).rem_euclid(1.0) * picture.height as f32) as usize;
        let at = (y.min(picture.height - 1) * picture.width + x.min(picture.width - 1)) * 4;
        let texel = [0, 1, 2, 3].map(|i| f32::from(picture.data[at + i]) / 255.0);
        let rgb = match self.color {
            Some(color) => {
                let light = (texel[0] + texel[1] + texel[2]) / 3.0 / 0.6;
                color.map(|x| x * light)
            }
            None => [texel[0], texel[1], texel[2]],
        };
        [
            rgb[0] * self.tint[0],
            rgb[1] * self.tint[1],
            rgb[2] * self.tint[2],
            texel[3],
        ]
    }
}

fn color_of(keys: &Keys, key: &str) -> Option<[f32; 3]> {
    match keys.get(key) {
        Some(KeyValue::Color(c)) => Some(*c),
        _ => None,
    }
}

/// Half the picture again and again until it is at most `TEXELS` wide.
fn small(mut picture: Rgba) -> Rgba {
    while picture.width.max(picture.height) > TEXELS {
        let (w, h) = ((picture.width / 2).max(1), (picture.height / 2).max(1));
        picture = Rgba {
            data: look::halved(&picture.data, (picture.width, picture.height), false),
            width: w,
            height: h,
        };
    }
    picture
}

impl Sitter {
    /// Draws the portrait. None when the head cannot be drawn.
    pub(super) fn draw(self) -> Option<egui::ColorImage> {
        let look = &self.person.look;
        let mut weights = Vec::new();
        weigh(&self.bank, &self.person, &mut weights);
        let mut sum = BankSum::new(&self.bank, Arc::clone(&self.regions));
        sum.set(&self.bank, &weights);
        let mut ir = (*self.head.base).clone();
        let all = Changes::all(&self.bank);
        self.head.apply(&self.bank, &sum, &all, &mut ir);
        // The textures of the hair and the beard, and their keys.
        let mut worn: Vec<(String, Keys)> = Vec::new();
        for style in (self.styles.iter()).filter_map(|path| Style::read_level(path, 1).ok()) {
            let points = hair::fitted(&style, &self.bank, &sum, &self.head);
            hair::wear(&mut ir, &style, &points, &style.texture);
            let mut keys: Keys =
                serde_json::from_value(style.keys.clone().into()).unwrap_or_else(|_| Keys::new());
            keys.extend(
                look.keys(style.kind.part())
                    .cloned()
                    .unwrap_or_else(Keys::new),
            );
            worn.push((style.texture, keys));
        }
        let tone = color_of(&look.skin_keys, "skin_tone").unwrap_or(super::look::SKIN_TONE);
        let paint = |picture: Option<Rgba>, tint: [f32; 3], gloss: f32| Paint {
            picture: picture.map(small),
            tint,
            color: None,
            gloss,
        };
        let face = paint(self.face(), tone, 0.10);
        let read = |path: &Option<PathBuf>| Rgba::read(path.as_ref()?).ok();
        let eye_tint = color_of(&look.eye_keys, "eye_tint").unwrap_or([1.0; 3]);
        // The white of an eye is brighter in its picture than on a face.
        let eye = paint(read(&self.eye), eye_tint.map(|x| x * 0.8), 0.15);
        let strands = |picture: Option<Rgba>, keys: &Keys| Paint {
            color: color_of(keys, "hair_color"),
            ..paint(
                picture,
                color_of(keys, "hair_tint").unwrap_or([1.0; 3]),
                0.2,
            )
        };
        let brow = strands(read(&self.brow), &look.brow_keys);
        let lash = strands(read(&self.lash), &look.lash_keys);
        let packed = |name: &str| {
            let ir = kjk_game::viewer::texture(&self.resolver, name)?;
            top_down(&ir.cap_mips(TEXELS as u32).unwrap_or(ir))
        };
        let hair: Vec<(String, Paint)> = (worn.iter())
            .flat_map(|(texture, keys)| {
                [texture.clone(), format!("{texture}l")].map(|name| {
                    let paint = strands(packed(&name), keys);
                    (name, paint)
                })
            })
            .collect();
        let gold = Paint {
            picture: None,
            tint: [0.70, 0.55, 0.30],
            color: None,
            gloss: 0.6,
        };
        let mut sheet = Canvas::new(&ir.meshes, &ir);
        for pass in 0..2 {
            for mesh in &ir.meshes {
                let name = ir.nodes[mesh.node].name.to_ascii_lowercase();
                let name = whole_name(&name);
                let texture = mesh.texture.as_deref().unwrap_or("");
                let found = if name == "hd_face" {
                    Some((&face, false))
                } else if name == "hd_eyewet" {
                    // The film of tears is clear.
                    None
                } else if name.starts_with("hd_eye") {
                    Some((&eye, false))
                } else if name == "hd_lash" {
                    Some((&lash, true))
                } else if name.contains("brow") {
                    Some((&brow, true))
                } else if name == "hd_gold" {
                    Some((&gold, false))
                } else {
                    (hair.iter().find(|(own, _)| own == texture)).map(|(_, paint)| (paint, true))
                };
                if let Some((paint, clear)) = found
                    && clear == (pass == 1)
                {
                    sheet.draw(mesh, paint, clear);
                }
            }
        }
        Some(sheet.finish())
    }

    fn face(&self) -> Option<Rgba> {
        let folders = self.skin.as_ref()?;
        let mut mixer = self.mixer.lock().unwrap_or_else(PoisonError::into_inner);
        let mixer = worker::open(&mut mixer, folders).ok()?;
        let never = AtomicBool::new(false);
        let wanted = [true, false, false];
        let maps = mixer.engine(&self.person.skin, TEXELS, wanted, &never);
        Some(Rgba {
            width: TEXELS,
            height: TEXELS,
            data: maps.ok()?.color?,
        })
    }
}

/// The largest level of a loaded texture, with its rows from the top.
fn top_down(ir: &asset_odyssey::texture::TextureIr) -> Option<Rgba> {
    let plain = ir.decoded();
    let level = plain.mips.into_iter().next()?;
    let (width, height) = (plain.width as usize, plain.height as usize);
    let data: Vec<u8> = (level.chunks_exact(width * 4).rev().flatten().copied()).collect();
    (data.len() == width * height * 4).then_some(Rgba {
        width,
        height,
        data,
    })
}

/// The picture while it is drawn. The camera is far away, a little to the
/// side of the face.
struct Canvas {
    size: usize,
    color: Vec<[f32; 3]>,
    depth: Vec<f32>,
    turn: Mat3,
    middle: Vec3,
    /// Pixels for each metre.
    scale: f32,
}

impl Canvas {
    fn new(meshes: &[MeshIr], ir: &asset_odyssey::model::ModelIr) -> Self {
        // The head fills the picture from the chin to the top of the hair.
        let (mut low, mut high) = (f32::INFINITY, f32::NEG_INFINITY);
        let mut front = f32::NEG_INFINITY;
        for mesh in meshes {
            let name = ir.nodes[mesh.node].name.to_ascii_lowercase();
            for p in &mesh.positions {
                high = high.max(p[2]);
                if name.starts_with("hd_eye") {
                    low = low.min(p[2]);
                    front = front.max(p[1]);
                }
            }
        }
        // The chin is about 12 centimetres below the eyes.
        low -= 0.135;
        high += 0.012;
        let size = SIDE * FINE;
        Self {
            size,
            color: vec![[0.155, 0.16, 0.175]; size * size],
            depth: vec![f32::NEG_INFINITY; size * size],
            turn: Mat3::from_rotation_z(22f32.to_radians()),
            middle: Vec3::new(0.0, front - 0.08, (low + high) * 0.5),
            scale: size as f32 / (high - low).clamp(0.2, 0.6),
        }
    }

    /// A place on the picture, and how near it is.
    fn place(&self, p: [f32; 3]) -> Vec3 {
        let p = self.turn * (Vec3::from_array(p) - self.middle);
        let half = self.size as f32 * 0.5;
        // The face looks along +Y, and -X is the character's left.
        Vec3::new(half - p.x * self.scale, half - p.z * self.scale, p.y)
    }

    fn draw(&mut self, mesh: &MeshIr, paint: &Paint, clear: bool) {
        let points: Vec<Vec3> = mesh.positions.iter().map(|p| self.place(*p)).collect();
        let normals: Vec<Vec3> = (mesh.normals.iter())
            .map(|n| self.turn * Vec3::from_array(*n))
            .collect();
        if normals.len() != points.len() || mesh.uv1.len() != points.len() {
            return;
        }
        let mut faces: Vec<[usize; 3]> = (mesh.indices.as_chunks::<3>().0.iter())
            .map(|f| f.map(|i| i as usize))
            .collect();
        if clear {
            let near = |f: &[usize; 3]| points[f[0]].z + points[f[1]].z + points[f[2]].z;
            faces.sort_by(|a, b| near(a).total_cmp(&near(b)));
        }
        let main = Vec3::new(-0.45, 0.72, 0.52).normalize();
        let fill = Vec3::new(0.75, 0.55, 0.1).normalize();
        for [a, b, c] in faces {
            let (p, q, r) = (points[a], points[b], points[c]);
            let area = (q.x - p.x) * (r.y - p.y) - (r.x - p.x) * (q.y - p.y);
            if area.abs() < 1e-6 {
                continue;
            }
            let span = |low: f32, high: f32| {
                let last = self.size as f32 - 1.0;
                (low.floor().clamp(0.0, last) as usize)..=(high.ceil().clamp(0.0, last) as usize)
            };
            for y in span(p.y.min(q.y).min(r.y), p.y.max(q.y).max(r.y)) {
                for x in span(p.x.min(q.x).min(r.x), p.x.max(q.x).max(r.x)) {
                    let (u, v) = (x as f32 + 0.5, y as f32 + 0.5);
                    let i = ((q.x - u) * (r.y - v) - (r.x - u) * (q.y - v)) / area;
                    let j = ((r.x - u) * (p.y - v) - (p.x - u) * (r.y - v)) / area;
                    let k = 1.0 - i - j;
                    if i < 0.0 || j < 0.0 || k < 0.0 {
                        continue;
                    }
                    let z = p.z * i + q.z * j + r.z * k;
                    let at = y * self.size + x;
                    if z < self.depth[at] {
                        continue;
                    }
                    let uv = |n: usize| Vec2::from_array(mesh.uv1[n]);
                    let texel = paint.sample(uv(a) * i + uv(b) * j + uv(c) * k);
                    let n = normals[a] * i + normals[b] * j + normals[c] * k;
                    let mut n = n.normalize_or_zero();
                    if clear && n.y < 0.0 {
                        n = -n;
                    }
                    let soft = |light: Vec3| ((n.dot(light) + 0.25) / 1.25).max(0.0);
                    let light = 0.22 + 0.86 * soft(main) + 0.22 * soft(fill);
                    let half = (main + Vec3::Y).normalize();
                    let shine = n.dot(half).max(0.0).powi(24) * paint.gloss;
                    let share = if clear { texel[3] } else { 1.0 };
                    let color = &mut self.color[at];
                    for axis in 0..3 {
                        let lit = texel[axis] * light + shine * 0.5;
                        color[axis] += (lit - color[axis]) * share;
                    }
                    if share > 0.5 {
                        self.depth[at] = z;
                    }
                }
            }
        }
    }

    fn finish(self) -> egui::ColorImage {
        let mut out = Vec::with_capacity(SIDE * SIDE);
        for y in 0..SIDE {
            for x in 0..SIDE {
                let mut sum = Vec3::ZERO;
                for dy in 0..FINE {
                    for dx in 0..FINE {
                        let at = (y * FINE + dy) * self.size + x * FINE + dx;
                        sum += Vec3::from_array(self.color[at]);
                    }
                }
                let c = (sum / (FINE * FINE) as f32).to_array();
                let [r, g, b] = c.map(|x| (x.clamp(0.0, 1.0) * 255.0) as u8);
                out.push(egui::Color32::from_rgb(r, g, b));
            }
        }
        egui::ColorImage::new([SIDE, SIDE], out)
    }
}
