//! The pictures and material keys of a character: eyes, brows, lashes, hair
//! and skin. The keys are the ones of `tools/hero_human/stage.py`.

use std::path::{Path, PathBuf};

use asset_odyssey::texture::{Encoding, TextureFacts, TextureIr};
use fmt_odyssey::texture::Texture;

use super::file::{Gender, KeyValue, Keys, Look};
use super::skin::Folders;

/// The `skin_tone` that the packed textures of the head and the body have,
/// from `SKIN` in `tools/hero_human/stage.py`. The body gets this times the tone
/// that the face is painted with, so another number here shows as an edge at
/// the neck.
pub(crate) const SKIN_TONE: [f32; 3] = [1.0, 0.98, 0.965];

/// The skin keys that the head and the body share, before a character's own.
pub(crate) const SKIN_KEYS: [(&str, KeyValue); 7] = [
    ("skin_sss", KeyValue::Number(0.30)),
    ("skin_sheen", KeyValue::Number(0.24)),
    ("skin_micro_scale", KeyValue::Number(64.0)),
    ("skin_micro_strength", KeyValue::Number(0.085)),
    ("skin_oil_roughness", KeyValue::Number(0.28)),
    ("skin_oil_strength", KeyValue::Number(0.36)),
    ("skin_tone", KeyValue::Color(SKIN_TONE)),
];

/// The colours that the sports underwear comes in.
pub(crate) const UNDERWEAR: [(&str, &str, [u8; 3]); 5] = [
    ("charcoal", "Charcoal", [52, 53, 58]),
    ("navy", "Navy", [34, 44, 78]),
    ("burgundy", "Burgundy", [96, 30, 42]),
    ("olive", "Olive", [84, 88, 58]),
    ("sand", "Sand", [176, 156, 128]),
];

/// The folder of a mod that holds the pictures of the skin mix, the brows,
/// the lashes and the eyes.
pub(crate) const SKIN_FOLDER: &str = "mpfb_skins";

/// A finished skin that a face can start from.
#[derive(Debug, Clone, PartialEq, serde::Deserialize)]
#[serde(default)]
pub(crate) struct Finished {
    /// The name of its folder.
    #[serde(skip)]
    pub(crate) name: String,
    /// The name that people read.
    pub(crate) label: String,
    /// The gender that its neck fits. Without one it is offered to both.
    pub(crate) gender: Option<Gender>,
    /// The recipe's tone that gives the skin its natural colour.
    pub(crate) tone: [f32; 3],
    /// How deep the skin folds when the face moves, from 0 for a young face
    /// to 1 for an old one.
    pub(crate) folds: f32,
}

impl Default for Finished {
    fn default() -> Self {
        Self {
            name: String::new(),
            label: String::new(),
            gender: None,
            tone: [1.0; 3],
            folds: 0.0,
        }
    }
}

/// The folders where the creator looks for pictures, the mod's own first.
#[derive(Debug, Clone, Default)]
pub(crate) struct Library {
    /// `mpfb_skins` folders of the mounted mods.
    mods: Vec<PathBuf>,
    /// The `hero` folder of the tools, which holds the pictures while they
    /// are not in a mod yet.
    hero: Option<PathBuf>,
}

impl Library {
    pub(crate) fn find(mods: &[PathBuf]) -> Self {
        let own = |dir: &PathBuf| Some(dir.join(SKIN_FOLDER)).filter(|p| p.is_dir());
        let given = std::env::var_os("KJK_HERO_DIR").map(PathBuf::from);
        let beside = mods
            .iter()
            .flat_map(|dir| dir.ancestors().skip(1))
            .flat_map(|dir| [dir.to_path_buf(), dir.join("hero")]);
        let work = crate::mpfb::find_mpfb_work_dir().map(|dir| dir.join("hero"));
        Self {
            mods: mods.iter().filter_map(own).collect(),
            hero: given
                .into_iter()
                .chain(beside)
                .chain(work)
                .find(|dir| dir.join("textures/shared").is_dir()),
        }
    }

    /// Every folder that may hold the shared pictures.
    fn shared(&self) -> impl Iterator<Item = PathBuf> + '_ {
        (self.mods.iter().map(|dir| dir.join("shared")))
            .chain(self.hero.iter().map(|dir| dir.join("textures/shared")))
    }

    /// The path of a shared picture, such as `brow_arched`.
    pub(crate) fn picture(&self, name: &str) -> Option<PathBuf> {
        self.shared()
            .map(|dir| dir.join(format!("{name}.png")))
            .find(|path| path.is_file())
    }

    /// The names of the pictures of a kind (`eye`, `brow` or `lash`).
    pub(crate) fn pictures(&self, kind: &str) -> Vec<String> {
        let start = format!("{kind}_");
        let mut names: Vec<String> = self
            .shared()
            .filter_map(|dir| std::fs::read_dir(dir).ok())
            .flatten()
            .flatten()
            .filter_map(|file| {
                let path = file.path();
                let stem = path.file_stem()?.to_str()?;
                let right = path.extension().is_some_and(|e| e == "png")
                    && stem.starts_with(&start)
                    && !stem.ends_with("_height")
                    && !stem.ends_with("_normal")
                    && (kind != "eye" || stem.ends_with("_color"));
                right.then(|| stem.to_string())
            })
            .collect();
        names.sort();
        names.dedup();
        names
    }

    /// The finished skins that a face of this gender can start from, by their
    /// labels.
    pub(crate) fn skins(&self, gender: Gender) -> Vec<Finished> {
        let folders = (self.mods.iter().map(|dir| dir.join("chars")))
            .chain(self.hero.iter().map(|dir| dir.join("textures/chars")));
        let mut names: Vec<String> = folders
            .filter_map(|dir| std::fs::read_dir(dir).ok())
            .flatten()
            .flatten()
            .filter(|dir| dir.path().join("face_color.png").is_file())
            .filter_map(|dir| dir.file_name().into_string().ok())
            .collect();
        names.sort();
        names.dedup();
        let mut skins: Vec<Finished> = (names.iter())
            .filter_map(|name| self.finished(name))
            .filter(|skin| skin.gender.is_none_or(|of| of == gender))
            .collect();
        skins.sort_by(|a, b| a.label.cmp(&b.label));
        skins
    }

    /// The finished skin `name`, with what its `skin.json` says about it.
    pub(crate) fn finished(&self, name: &str) -> Option<Finished> {
        let dir = self.skin_folder(&format!("chars/{name}"))?;
        let mut skin: Finished = std::fs::read(dir.join("skin.json"))
            .ok()
            .and_then(|text| serde_json::from_slice(&text).ok())
            .unwrap_or_default();
        name.clone_into(&mut skin.name);
        if skin.label.is_empty() {
            let mut letters = name.chars();
            let first = letters.next().map(|c| c.to_ascii_uppercase());
            skin.label = first.into_iter().chain(letters).collect();
        }
        Some(skin)
    }

    /// The hair styles that are only painted on the scalp.
    pub(crate) fn painted_hair(&self) -> Vec<String> {
        let packed = (self.mods.iter())
            .filter_map(|dir| std::fs::read_dir(dir.join("scalp")).ok())
            .flatten()
            .flatten()
            .filter_map(|file| Some(file.path().file_stem()?.to_str()?.to_string()));
        let made = (self.hero.iter())
            .filter_map(|dir| std::fs::read_dir(dir.join("hair")).ok())
            .flatten()
            .flatten()
            .filter(|dir| dir.path().join("scalp_hair.png").is_file())
            .filter(|dir| !dir.path().join("hair.npz").is_file())
            .filter_map(|dir| dir.file_name().into_string().ok());
        let mut names: Vec<String> = packed.chain(made).collect();
        names.sort();
        names.dedup();
        names
    }

    fn skin_folder(&self, name: &str) -> Option<PathBuf> {
        (self.mods.iter().map(|dir| dir.join(name)))
            .chain(self.hero.iter().map(|dir| dir.join("textures").join(name)))
            .find(|dir| dir.join("face_color.png").is_file())
    }

    /// The mask of the hair that is painted on the skin below a beard.
    pub(crate) fn stubble(&self, beard: &str) -> Option<PathBuf> {
        if beard.is_empty() {
            return None;
        }
        (self.mods.iter())
            .map(|dir| dir.join("stubble").join(format!("{beard}.png")))
            .chain(
                (self.hero.iter()).map(|dir| dir.join("beards").join(beard).join("skin_hair.png")),
            )
            .find(|path| path.is_file())
    }

    /// The scalp mask of a hair style.
    pub(crate) fn scalp(&self, style: &str) -> Option<PathBuf> {
        if style.is_empty() {
            return None;
        }
        (self.mods.iter())
            .map(|dir| dir.join("scalp").join(format!("{style}.png")))
            .chain(
                (self.hero.iter()).map(|dir| dir.join("hair").join(style).join("scalp_hair.png")),
            )
            .find(|path| path.is_file())
    }

    /// The folders of a face's skin. `base` is the name of a finished
    /// character's skin, or an empty text for the plain skin.
    pub(crate) fn folders(&self, gender: Gender, base: &str, look: &Look) -> Option<Folders> {
        let plain = self.skin_folder(gender.prefix());
        let own = (!base.is_empty())
            .then(|| self.skin_folder(&format!("chars/{base}")))
            .flatten();
        let face = own.or_else(|| plain.clone())?;
        let layers = [Some(&face), plain.as_ref()]
            .into_iter()
            .flatten()
            .map(|dir| dir.join("layers"))
            .find(|dir| dir.is_dir())?;
        Some(Folders {
            face,
            layers,
            scalp: self.scalp(&look.hair),
            stubble: self.stubble(&look.beard),
        })
    }

    pub(crate) fn describe(&self) -> String {
        let mut lines: Vec<String> = (self.mods.iter())
            .map(|dir| dir.display().to_string())
            .collect();
        lines.extend(self.hero.iter().map(|dir| dir.display().to_string()));
        lines.join(", ")
    }
}

/// The mark in a texture's tuning after which the creator's own keys stand.
const MARK: &str = "kjk_creator";

/// Puts a character's keys over the ones that a texture's file has. A later
/// key wins. True when something changed.
pub(crate) fn set_keys<'a>(
    facts: &mut TextureFacts,
    keys: impl IntoIterator<Item = (&'a str, KeyValue)>,
) -> bool {
    let mark = facts.tuning.iter().position(|(key, _)| key == MARK);
    let own = mark.unwrap_or(facts.tuning.len());
    let mut next: Vec<(String, f32)> = vec![(MARK.into(), 0.0)];
    for (key, value) in keys {
        match value {
            KeyValue::Number(x) => next.push((key.into(), x)),
            KeyValue::Color(c) => {
                next.extend(
                    ["r", "g", "b"]
                        .iter()
                        .zip(c)
                        .map(|(channel, x)| (format!("{key}.{channel}"), x)),
                );
            }
        }
    }
    if facts.tuning[own..] == next[..] || (next.len() == 1 && mark.is_none()) {
        return false;
    }
    facts.tuning.truncate(own);
    facts.tuning.extend(next);
    true
}

pub(crate) fn pairs(keys: &Keys) -> impl Iterator<Item = (&str, KeyValue)> {
    keys.iter().map(|(key, value)| (key.as_str(), *value))
}

/// Keys as the lines that end a texture file, after the lines `first`. A key
/// takes the place of the same key in `first`.
pub(crate) fn txi<'a>(first: &str, keys: impl IntoIterator<Item = (&'a str, KeyValue)>) -> String {
    let mut lines: Vec<String> = first
        .split(['\n', ';'])
        .map(|line| line.trim().to_string())
        .filter(|line| !line.is_empty())
        .collect();
    for (key, value) in keys {
        lines.retain(|line| line.split(' ').next() != Some(key));
        lines.push(match value {
            KeyValue::Number(x) => format!("{key} {x}"),
            KeyValue::Color([r, g, b]) => format!("{key} {r} {g} {b}"),
        });
    }
    let mut text = lines.join("\n");
    text.push('\n');
    text
}

/// The largest level of a packed texture, and the material keys in its text.
/// This is the only place where the creator reads the texels of a packed
/// texture.
pub(crate) fn texels(bytes: &[u8]) -> Result<(Rgba, Vec<(String, f32)>), String> {
    let mut texture = Texture::parse_tpc(bytes).map_err(|e| e.to_string())?;
    for layer in &mut texture.layers {
        layer.truncate(1);
    }
    let tuning = kjk_game::material_maps::tuning_of(&texture.txi);
    let ir = TextureIr::from_texture(&texture, None).ok_or("a texture does not decode")?;
    let mut ir = ir.decoded();
    let (width, height) = (ir.width as usize, ir.height as usize);
    let stored = ir.mips.drain(..).next().ok_or("a texture is empty")?;
    // Packed textures store the bottom row first.
    let data = (stored.chunks_exact(width * 4).rev())
        .flatten()
        .copied()
        .collect();
    let picture = Rgba {
        width,
        height,
        data,
    };
    Ok((picture, tuning))
}

/// A picture with four channels, rows from the top.
#[derive(Debug, Clone)]
pub(crate) struct Rgba {
    pub(crate) width: usize,
    pub(crate) height: usize,
    pub(crate) data: Vec<u8>,
}

impl Rgba {
    pub(crate) fn read(path: &Path) -> Result<Self, String> {
        let picture = image::open(path)
            .map_err(|e| format!("{}: {e}", path.display()))?
            .into_rgba8();
        Ok(Self {
            width: picture.width() as usize,
            height: picture.height() as usize,
            data: picture.into_raw(),
        })
    }
}

/// What a texture tells the material about its alpha, as the texture loader
/// finds it in the packed file.
pub(crate) fn picture_facts(picture: &Rgba, alpha: bool) -> TextureFacts {
    let mut facts = TextureFacts {
        sort_key: Some(1.0),
        ..TextureFacts::default()
    };
    if !alpha {
        return facts;
    }
    let (mut sum, mut clear, mut solid, mut between) = (0u64, 0usize, 0usize, 0usize);
    for texel in picture.data.as_chunks::<4>().0 {
        sum += u64::from(texel[3]);
        match texel[3] {
            0..16 => clear += 1,
            240.. => solid += 1,
            _ => between += 1,
        }
    }
    let count = picture.data.len() / 4;
    facts.alpha = sum < count as u64 * 255;
    facts.all_transparent = sum == 0;
    facts.binary_alpha = clear > 0 && solid > 0 && between * 50 <= count;
    facts.sort_key = Some(sum as f32 / (count * 255).max(1) as f32);
    facts
}

/// A texture as the engine has it after it read the packed file of `picture`,
/// with all of its smaller levels. `normal` keeps the length of the normals.
pub(crate) fn texture(picture: &Rgba, normal: bool, facts: TextureFacts) -> TextureIr {
    let (mut width, mut height) = (picture.width, picture.height);
    let row = width * 4;
    // Packed textures store the bottom row first.
    let mut level: Vec<u8> = Vec::with_capacity(picture.data.len());
    for line in picture.data.chunks_exact(row).rev() {
        level.extend_from_slice(line);
    }
    if normal {
        super::skin::bands(&mut level, row, |_, rows| {
            for texel in rows.as_chunks_mut::<4>().0 {
                let n = unit(direction(texel));
                texel[..3].copy_from_slice(&n);
            }
        });
    }
    let mut mips = Vec::new();
    while width > 1 || height > 1 {
        let next = halved(&level, (width, height), normal);
        mips.push(std::mem::replace(&mut level, next));
        (width, height) = ((width / 2).max(1), (height / 2).max(1));
    }
    mips.push(level);
    TextureIr {
        width: picture.width as u32,
        height: picture.height as u32,
        encoding: Encoding::Rgba8,
        mips,
        cube: false,
        frames: 1,
        facts,
        faces: Vec::new(),
        frame_mips: Vec::new(),
    }
}

fn direction(texel: &[u8]) -> [f32; 3] {
    [0, 1, 2].map(|axis| f32::from(texel[axis]) * (2.0 / 255.0) - 1.0)
}

fn unit(n: [f32; 3]) -> [u8; 3] {
    let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
    let n = if len > 1e-6 {
        n.map(|x| x / len)
    } else {
        [0.0, 0.0, 1.0]
    };
    n.map(|x| ((x * 0.5 + 0.5).clamp(0.0, 1.0) * 255.0).round() as u8)
}

/// The next smaller level of a picture whose sides are powers of two.
pub(crate) fn halved(data: &[u8], (width, height): (usize, usize), normal: bool) -> Vec<u8> {
    let (w, h) = ((width / 2).max(1), (height / 2).max(1));
    let (step_x, step_y) = (width / w, height / h);
    let mut out = vec![0u8; w * h * 4];
    super::skin::bands(&mut out, w * 4, |from, rows| {
        for (y, line) in rows.chunks_exact_mut(w * 4).enumerate() {
            for (x, out) in line.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                let count = (step_x * step_y) as u32;
                let mut sum = [0u32; 4];
                let mut n = [0.0f32; 3];
                for dy in 0..step_y {
                    for dx in 0..step_x {
                        let at = (((from + y) * step_y + dy) * width + x * step_x + dx) * 4;
                        let texel = &data[at..at + 4];
                        for (sum, x) in sum.iter_mut().zip(texel) {
                            *sum += u32::from(*x);
                        }
                        if normal {
                            let d = direction(texel);
                            n = [n[0] + d[0], n[1] + d[1], n[2] + d[2]];
                        }
                    }
                }
                *out = sum.map(|x| ((x + count / 2) / count) as u8);
                if normal {
                    out[..3].copy_from_slice(&unit(n));
                }
            }
        }
    });
    out
}

/// The maps of a brow, found in its picture: the way of the hairs from root
/// to tip, and a map that tells the hairs apart.
pub(crate) fn strand_maps(brow: &Rgba) -> (Rgba, Rgba) {
    let (w, h) = (brow.width, brow.height);
    let alpha: Vec<f32> = (brow.data.as_chunks::<4>().0.iter())
        .map(|texel| f32::from(texel[3]) / 255.0)
        .collect();
    let soft = blurred(&alpha, w, 1.0);
    let at = |x: usize, y: usize| soft[y * w + x];
    let slope = |low: f32, high: f32, steps: usize| (high - low) / steps.max(1) as f32;
    let (mut xx, mut yy, mut xy) = (vec![0.0; w * h], vec![0.0; w * h], vec![0.0; w * h]);
    for y in 0..h {
        for x in 0..w {
            let (left, right) = (x.saturating_sub(1), (x + 1).min(w - 1));
            let (up, down) = (y.saturating_sub(1), (y + 1).min(h - 1));
            let gx = slope(at(left, y), at(right, y), right - left);
            let gy = slope(at(x, up), at(x, down), down - up);
            let i = y * w + x;
            (xx[i], yy[i], xy[i]) = (gx * gx, gy * gy, gx * gy);
        }
    }
    let size = w as f32 / 1024.0;
    let [xx, yy, xy] = [&xx, &yy, &xy].map(|a| blurred(a, w, 7.0 * size));
    let mut ways = [vec![0.0f32; w * h], vec![0.0f32; w * h]];
    for i in 0..w * h {
        // Hairs run across the steepest change. Brow hairs grow upward and
        // outward, and the outer end of the brow lies at the picture's right.
        let turn = 0.5 * (2.0 * xy[i]).atan2(xx[i] - yy[i]) + std::f32::consts::FRAC_PI_2;
        let (dx, dy) = (turn.cos(), turn.sin());
        let back = if dx * 0.8 - dy * 0.6 < 0.0 { -1.0 } else { 1.0 };
        let strength = back * (xx[i] + yy[i]);
        ways[0][i] = dx * strength;
        ways[1][i] = dy * strength;
    }
    let [dx, dy] = ways.map(|a| blurred(&a, w, 5.0 * size));
    let noise = blurred(&noise(w * h), w, 2.5 * size);
    let spread = (noise.iter().map(|x| x * x).sum::<f32>() / noise.len() as f32).sqrt();
    let byte = |x: f32| (x.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
    let picture = |texel: &dyn Fn(usize) -> [u8; 4]| Rgba {
        width: w,
        height: h,
        data: (0..w * h).flat_map(texel).collect(),
    };
    let flow = picture(&|i| {
        let len = dx[i].hypot(dy[i]).max(1e-12);
        [
            byte(dx[i] / len * 0.5 + 0.5),
            byte(dy[i] / len * 0.5 + 0.5),
            255,
            255,
        ]
    });
    let rm = picture(&|i| [128, byte(0.5 + 0.2 * noise[i] / spread), 255, 140]);
    (flow, rm)
}

/// Random numbers around zero that are the same every time.
fn noise(count: usize) -> Vec<f32> {
    let mut random = super::random::Random::new(5);
    (0..count).map(|_| random.normal()).collect()
}

/// `data`, rows of `w` numbers, blurred by a Gaussian of `sigma` texels. The
/// picture goes on as its own mirror image beyond its edges.
fn blurred(data: &[f32], w: usize, sigma: f32) -> Vec<f32> {
    let reach = (4.0 * sigma + 0.5) as usize;
    let mut kernel: Vec<f32> = (0..=2 * reach)
        .map(|k| {
            let x = (k as f32 - reach as f32) / sigma;
            (-0.5 * x * x).exp()
        })
        .collect();
    let sum: f32 = kernel.iter().sum();
    kernel.iter_mut().for_each(|k| *k /= sum);
    let h = data.len() / w;
    let mirror = |i: isize, n: usize| -> usize {
        let n = n as isize;
        let i = i.rem_euclid(2 * n);
        (if i < n { i } else { 2 * n - 1 - i }) as usize
    };
    let mut wide = vec![0.0f32; w * h];
    super::skin::bands(&mut wide, w, |from, rows| {
        let mut line = vec![0.0f32; w + 2 * reach];
        for (y, out) in rows.chunks_exact_mut(w).enumerate() {
            let src = &data[(from + y) * w..][..w];
            for (k, x) in line.iter_mut().enumerate() {
                *x = src[mirror(k as isize - reach as isize, w)];
            }
            for (x, out) in out.iter_mut().enumerate() {
                *out = line[x..=x + 2 * reach]
                    .iter()
                    .zip(&kernel)
                    .map(|(a, b)| a * b)
                    .sum();
            }
        }
    });
    let mut out = vec![0.0f32; w * h];
    super::skin::bands(&mut out, w, |from, rows| {
        for (y, out) in rows.chunks_exact_mut(w).enumerate() {
            for (k, weight) in kernel.iter().enumerate() {
                let row = mirror((from + y + k) as isize - reach as isize, h);
                for (out, x) in out.iter_mut().zip(&wide[row * w..][..w]) {
                    *out += x * weight;
                }
            }
        }
    });
    out
}

/// A named colour for a key.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Swatch {
    pub(crate) id: &'static str,
    pub(crate) label: &'static str,
    pub(crate) value: [f32; 3],
}

/// Colours for clothes. The cloth keeps its folds and its pattern, and its
/// middle colour becomes the one that was chosen.
pub(crate) const CLOTH_COLORS: [Swatch; 16] = [
    swatch("white", "White", [0.90, 0.89, 0.86]),
    swatch("grey", "Grey", [0.52, 0.52, 0.53]),
    swatch("charcoal", "Charcoal", [0.22, 0.23, 0.25]),
    swatch("black", "Black", [0.10, 0.10, 0.11]),
    swatch("navy", "Navy", [0.13, 0.19, 0.34]),
    swatch("blue", "Blue", [0.22, 0.39, 0.68]),
    swatch("teal", "Teal", [0.16, 0.43, 0.44]),
    swatch("green", "Green", [0.22, 0.42, 0.25]),
    swatch("olive", "Olive", [0.36, 0.38, 0.22]),
    swatch("sand", "Sand", [0.76, 0.66, 0.48]),
    swatch("brown", "Brown", [0.38, 0.26, 0.17]),
    swatch("burgundy", "Burgundy", [0.39, 0.11, 0.15]),
    swatch("red", "Red", [0.68, 0.16, 0.15]),
    swatch("orange", "Orange", [0.84, 0.45, 0.17]),
    swatch("yellow", "Yellow", [0.88, 0.73, 0.26]),
    swatch("purple", "Purple", [0.37, 0.23, 0.48]),
];

const fn swatch(id: &'static str, label: &'static str, value: [f32; 3]) -> Swatch {
    Swatch { id, label, value }
}

/// Natural hair colours, as the colour that a hair picture takes on.
pub(crate) const HAIR_COLORS: [Swatch; 12] = [
    swatch("black", "Black", [0.055, 0.048, 0.046]),
    swatch("dark_brown", "Dark brown", [0.115, 0.080, 0.062]),
    swatch("brown", "Brown", [0.190, 0.128, 0.092]),
    swatch("light_brown", "Light brown", [0.300, 0.205, 0.138]),
    swatch("dark_blond", "Dark blond", [0.420, 0.315, 0.205]),
    swatch("blond", "Blond", [0.600, 0.470, 0.310]),
    swatch("platinum", "Platinum", [0.760, 0.690, 0.580]),
    swatch("auburn", "Auburn", [0.255, 0.105, 0.065]),
    swatch("red", "Red", [0.440, 0.175, 0.080]),
    swatch("grey", "Grey", [0.400, 0.390, 0.380]),
    swatch("silver", "Silver", [0.620, 0.620, 0.620]),
    swatch("white", "White", [0.850, 0.840, 0.820]),
];

/// Skin colours, as what the pale base skin is multiplied by. `Person` splits
/// them into `SKIN_TONE` and the tone of the recipe.
pub(crate) const SKIN_TONES: [Swatch; 8] = [
    swatch("porcelain", "Porcelain", [1.040, 1.039, 1.042]),
    swatch("fair", "Fair", SKIN_TONE),
    swatch("beige", "Beige", [0.940, 0.882, 0.830]),
    swatch("olive", "Olive", [0.860, 0.794, 0.714]),
    swatch("tan", "Tan", [0.760, 0.676, 0.608]),
    swatch("brown", "Brown", [0.600, 0.529, 0.492]),
    swatch("dark_brown", "Dark brown", [0.460, 0.412, 0.391]),
    swatch("deep", "Deep", [0.330, 0.299, 0.289]),
];

pub(crate) const LIP_COLORS: [Swatch; 8] = [
    swatch("natural", "Natural", [0.62, 0.36, 0.34]),
    swatch("rose", "Rose", [0.66, 0.30, 0.32]),
    swatch("coral", "Coral", [0.76, 0.34, 0.27]),
    swatch("red", "Red", [0.62, 0.08, 0.09]),
    swatch("wine", "Wine", [0.34, 0.07, 0.11]),
    swatch("plum", "Plum", [0.33, 0.13, 0.22]),
    swatch("nude", "Nude", [0.68, 0.46, 0.39]),
    swatch("black", "Black", [0.06, 0.05, 0.05]),
];

pub(crate) const EYE_PAINT: [Swatch; 6] = [
    swatch("taupe", "Taupe", [0.36, 0.25, 0.24]),
    swatch("smoke", "Smoke", [0.13, 0.12, 0.13]),
    swatch("bronze", "Bronze", [0.47, 0.29, 0.17]),
    swatch("rose", "Rose", [0.58, 0.30, 0.31]),
    swatch("plum", "Plum", [0.29, 0.14, 0.24]),
    swatch("teal", "Teal", [0.12, 0.30, 0.33]),
];

/// The named colours for a layer of the skin.
pub(crate) fn layer_swatches(layer: &str) -> &'static [Swatch] {
    match layer {
        "lipstick" | "blush" => &LIP_COLORS,
        "eyeshadow" | "eyeliner" | "smoky_eye" => &EYE_PAINT,
        "scalp_hair" | "stubble" => &HAIR_COLORS,
        _ => &[],
    }
}

/// The value of a key that a texture's file has, without the character's own
/// one.
pub(crate) fn own_key(facts: &TextureFacts, key: &str) -> Option<KeyValue> {
    let tuning = &facts.tuning;
    let own = tuning.iter().position(|(name, _)| name == MARK);
    let tuning = &tuning[..own.unwrap_or(tuning.len())];
    let find = |name: &str| {
        (tuning.iter().rev())
            .find(|(key, _)| key == name)
            .map(|(_, x)| *x)
    };
    find(key).map(KeyValue::Number).or_else(|| {
        Some(KeyValue::Color([
            find(&format!("{key}.r"))?,
            find(&format!("{key}.g"))?,
            find(&format!("{key}.b"))?,
        ]))
    })
}
