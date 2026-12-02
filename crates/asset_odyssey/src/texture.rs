//! Textures ready for upload: mip chains in stored row order, as DXT
//! blocks where the GPU can sample them as they are, else RGBA8.
//!
//! Rows are kept as the file stores them (bottom row first for TPC). The
//! games handed the stored rows to Direct3D, where the first row is v = 0,
//! so uploading the same rows and keeping the models' UVs as they are
//! samples the same texels the games did. DXT blocks are stored in that
//! same row order, so they upload unchanged.

use fmt_odyssey::dxt;
use fmt_odyssey::texture::{Mip, PixelFormat, Texture};
use fmt_odyssey::txi::Txi;

/// TXI `blending`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Blending {
    #[default]
    Default,
    Additive,
    PunchThrough,
}

/// What a texture tells the material, from its format and TXI.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TextureFacts {
    /// The image has alpha to draw by (`Texture::has_alpha`): RGBA and DXT5
    /// (xoreos and reone; DXT1 is uploaded as RGB by both, so its one-bit
    /// alpha is dropped), with some texel less than opaque.
    pub alpha: bool,
    /// Every texel of the first level is completely transparent (`alpha == 0`).
    pub all_transparent: bool,
    pub blending: Blending,
    pub decal: bool,
    /// Drawn from both sides though not a decal (a JA shader's `cull
    /// none`); KOTOR's TXI has no such word.
    pub two_sided: bool,
    pub alpha_mean: Option<f32>,
    /// The number KOTOR's executable sorts its textures by (`sort_key`), as
    /// `TextureIr::from_texture` works it out. `None` for a texture made by
    /// hand, which sorts as 1.
    pub sort_key: Option<f32>,
    /// `envmaptexture`, else `bumpyshinytexture` (xoreos reads both and the
    /// env map wins).
    pub envmap: Option<String>,
    /// `bumpmaptexture`: its alpha is then a mask, not coverage (reone
    /// `MeshSceneNode::isTransparent`).
    pub bumpmap: Option<String>,
    /// `bumpmapscaling`: optional scalar intensity for `bumpmaptexture`.
    pub bump_scale: Option<f32>,
    /// `isbumpmap 1`: true when this texture itself is declared as a bump map.
    pub is_bumpmap: bool,
    /// A `blending` value that is not one of the three spellings xoreos
    /// matches exactly (it compares case-sensitively).
    pub odd_blending: Option<String>,
    /// A flip-book: `proceduretype cycle`, with `numx × numy` frames at
    /// `fps`.
    pub cycle: Option<(u32, f32)>,
    /// A JA shader's animated map (`animMap`, `oneShotAnimMap`): its
    /// frames stacked down the texture (`FrameStrip`).
    pub strip: Option<FrameStrip>,
    /// Sampled clamped to its edges rather than repeated: a JA shader's
    /// `clampmap` or `clampAnimMap` (`GL_CLAMP`).
    pub clamp: bool,
    /// `wateralpha` in `(0, 1]`: below 1, both games' executables draw its env
    /// map alone, as its bump map turns it, at full light and blended by this
    /// alpha (`material::Surface`'s `water`); the diffuse texture is not drawn.
    /// Equal to 1 (`== 1.0`), Phase 5 uses it to enhance opaque ocean water.
    pub water_alpha: Option<f32>,
}

/// An animated map's frames, stacked top to bottom in one texture: how
/// many, how many a second, and whether it plays once and holds its last
/// (`oneShotAnimMap`) rather than looping.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FrameStrip {
    pub frames: u32,
    pub fps: f32,
    pub once: bool,
}

impl FrameStrip {
    /// The frame showing `seconds` into its time (as JA's
    /// renderer picks it): none before it starts, a one-shot's last
    /// once it is over, else round again.
    pub fn frame(&self, seconds: f32) -> u32 {
        let index = (seconds * self.fps).floor().max(0.0) as u32;
        if self.once {
            index.min(self.frames.saturating_sub(1))
        } else {
            index % self.frames.max(1)
        }
    }
}

impl TextureFacts {
    pub fn from_txi(txi: &Txi, alpha: bool) -> TextureFacts {
        let joined = |keyword: &str| txi.get(keyword).map(|values| values.join(" "));
        let (blending, odd_blending) = match joined("blending").as_deref() {
            None | Some("default") => (Blending::Default, None),
            Some("additive") => (Blending::Additive, None),
            Some("punchthrough") => (Blending::PunchThrough, None),
            Some(other) => (Blending::Default, Some(other.to_string())),
        };
        // A bool as xoreos reads it: "1", or true/yes/y/on in any case.
        let bool_flag = |keyword: &str| {
            joined(keyword).is_some_and(|value| {
                value == "1"
                    || ["true", "yes", "y", "on"]
                        .iter()
                        .any(|word| value.eq_ignore_ascii_case(word))
            })
        };
        let decal = bool_flag("decal");
        let is_bumpmap = bool_flag("isbumpmap");
        let name = |keyword: &str| {
            joined(keyword)
                .map(|value| value.trim().to_ascii_lowercase())
                .filter(|value| !value.is_empty())
        };
        TextureFacts {
            alpha,
            all_transparent: false,
            blending,
            decal,
            two_sided: false,
            alpha_mean: txi.number("alphamean"),
            sort_key: None,
            envmap: name("envmaptexture").or_else(|| name("bumpyshinytexture")),
            bumpmap: name("bumpmaptexture"),
            bump_scale: txi
                .number("bumpmapscaling")
                .filter(|scale| scale.is_finite() && *scale >= 0.0),
            is_bumpmap,
            odd_blending,
            cycle: txi
                .cycle()
                .and_then(|(x, y, fps)| Some((x.checked_mul(y)?, fps))),
            strip: None,
            clamp: false,
            water_alpha: txi
                .number("wateralpha")
                .filter(|alpha| alpha.is_finite() && *alpha > 0.0 && *alpha <= 1.0),
        }
    }
}

/// How a `TextureIr`'s levels are encoded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Encoding {
    Rgba8,
    /// Linear HDR RGBA16Float (`.klm` baked lightmaps).
    Rgba16Float,
    /// DXT1 blocks as stored (BC1), none using its transparent texel.
    Bc1,
    /// DXT1 blocks as stored, some using their transparent texel: the games
    /// drew DXT1 as RGB, so that texel is opaque black, as only a sampler
    /// that takes alpha as 1 sees it (the scene's material does; other
    /// uses decode them).
    Bc1Holes,
    /// DXT5 blocks as stored (BC3).
    Bc3,
}

#[derive(Debug, Clone)]
pub struct TextureIr {
    pub width: u32,
    pub height: u32,
    pub encoding: Encoding,
    /// Largest first; each in `encoding`, rows in stored order.
    pub mips: Vec<Vec<u8>>,
    pub cube: bool,
    pub frames: usize,
    pub facts: TextureFacts,
    /// A cube map's six faces (each a mip chain like `mips`), as stored;
    /// empty otherwise.
    pub faces: Vec<Vec<Vec<u8>>>,
    /// A flip-book's frames (each a mip chain like `mips`; the first is
    /// `mips`); empty otherwise.
    pub frame_mips: Vec<Vec<Vec<u8>>>,
}

/// The number KOTOR's executable sorts a texture by when it draws a room's
/// meshes, the highest first. The executable reads the TXI first and the TPC
/// afterwards, and the TPC's header float replaces the number the TXI's
/// `alphamean` gave. The key is therefore the float in a TPC's header, and the
/// TXI's `alphamean` only for a texture that has no TPC header. A texture
/// with neither, and stored uncompressed, gets the mean alpha of its pixels,
/// 1 when they have no alpha. A compressed texture with neither gets 1. The
/// executable starts the number at exactly -1 and takes that value as "no
/// number", so a header float of -1 counts as none, and it does not fall
/// back to the TXI.
fn sort_key(texture: &Texture, txi_key: Option<f32>) -> f32 {
    if let Some(key) = texture
        .header_key
        .or(txi_key)
        .filter(|key| key.is_finite() && *key != -1.0)
    {
        return key;
    }
    let level = texture.layers.first().and_then(|chain| chain.first());
    match (texture.format, level) {
        (PixelFormat::Rgba8, Some(level)) => {
            let pixels = level.data.as_chunks::<4>().0;
            if pixels.is_empty() {
                return 1.0;
            }
            let sum: u64 = pixels.iter().map(|pixel| u64::from(pixel[3])).sum();
            sum as f32 / (pixels.len() * 255) as f32
        }
        _ => 1.0,
    }
}

impl TextureIr {
    /// Layer 0 of a parsed texture. `None` when a level does not decode.
    /// `loose_txi`, when given, replaces the texture's own TXI. Callers pass
    /// the TXI `fmt_odyssey::texture::texture_txi` picks: a loose `.txi`,
    /// else the TPC's own, else for a TGA the TXI of the TPC it replaces.
    ///
    /// A TGA stores no mip levels below its image, so they are made here
    /// (`made_mips`). Without them a mod's texture shimmered at a distance,
    /// and more so under a temporal resolve. A TXI with `mipmap 0` asks for
    /// none. The games give that line to every texture they ship with one
    /// level only (their screens' art, fonts and icons), and to none of
    /// those with a mip chain. A stored mip chain, a TPC's, is kept as it
    /// is, and so is a TGA's first level.
    pub fn from_texture(texture: &Texture, loose_txi: Option<&Txi>) -> Option<TextureIr> {
        let alpha = texture.has_alpha();
        let encoding = encoding(texture);
        let txi = loose_txi.unwrap_or(&texture.txi);
        let mut facts = TextureFacts::from_txi(txi, alpha);
        facts.all_transparent = texture.all_transparent();
        facts.sort_key = Some(sort_key(texture, facts.alpha_mean));
        let make_mips = !texture.mips_stored
            && encoding == Encoding::Rgba8
            && txi.number("mipmap") != Some(0.0);
        let layer = |index: usize| -> Option<Vec<Vec<u8>>> {
            let mut mips = Vec::new();
            let chain = texture.layers.get(index)?;
            if make_mips && let [first] = chain.as_slice() {
                let mut rgba = texture.stored_rgba(index, 0)?;
                if !alpha {
                    for pixel in rgba.as_chunks_mut::<4>().0 {
                        pixel[3] = 255;
                    }
                }
                return Some(made_mips(rgba, first.width, first.height));
            }
            for (level, mip) in chain.iter().enumerate() {
                if encoding != Encoding::Rgba8 {
                    mips.push(blocks(texture.format, mip)?.to_vec());
                    continue;
                }
                let mut rgba = texture.stored_rgba(index, level)?;
                if !alpha {
                    for pixel in rgba.as_chunks_mut::<4>().0 {
                        pixel[3] = 255;
                    }
                }
                mips.push(rgba);
            }
            Some(mips)
        };
        let mips = layer(0)?;
        // A cube map's faces go up as stored, in their stored order and
        // rows: so stored, every cube the games ship (the Upper City's
        // skyline, the Hawk's bay, the Endar Spire's halls, Onderon's) reads
        // as one seamless view of the game's world, Z up (+X, -X, +Y, -Y,
        // then the sky, then the ground), which is how the shader looks
        // them up.
        let mut faces = Vec::new();
        if texture.cube && texture.layers.len() == 6 {
            for index in 0..6 {
                faces.push(layer(index)?);
            }
        }
        let mut frame_mips = Vec::new();
        if !texture.cube && texture.layers.len() > 1 {
            for index in 0..texture.layers.len() {
                frame_mips.push(layer(index)?);
            }
        }
        Some(TextureIr {
            faces,
            frame_mips,
            width: texture.width() as u32,
            height: texture.height() as u32,
            encoding,
            mips,
            cube: texture.cube,
            frames: if texture.cube {
                1
            } else {
                texture.layers.len()
            },
            facts,
        })
    }

    /// The number KOTOR's executable draws its textures in the order of,
    /// the highest first (`sort_key`).
    pub fn sort_key(&self) -> f32 {
        self.facts.sort_key.unwrap_or(1.0)
    }

    /// The same texture with its levels as RGBA8, for a GPU without BC
    /// formats.
    pub fn decoded(&self) -> TextureIr {
        let dxt5 = match self.encoding {
            Encoding::Rgba8 | Encoding::Rgba16Float => return self.clone(),
            Encoding::Bc1 | Encoding::Bc1Holes => false,
            Encoding::Bc3 => true,
        };
        let chain = |mips: &Vec<Vec<u8>>| -> Vec<Vec<u8>> {
            mips.iter()
                .enumerate()
                .map(|(level, data)| {
                    let width = (self.width as usize >> level).max(1);
                    let height = (self.height as usize >> level).max(1);
                    let mut rgba = dxt::decode(data, width, height, dxt5)
                        .expect("block levels are sized when they are kept");
                    // DXT1 has no alpha: a transparent texel is opaque black.
                    if !dxt5 {
                        for pixel in rgba.as_chunks_mut::<4>().0 {
                            pixel[3] = 255;
                        }
                    }
                    rgba
                })
                .collect()
        };
        TextureIr {
            encoding: Encoding::Rgba8,
            mips: chain(&self.mips),
            frame_mips: self.frame_mips.iter().map(chain).collect(),
            faces: self.faces.clone(),
            facts: self.facts.clone(),
            ..*self
        }
    }

    /// The same texture with no side longer than `limit` texels, for a GPU
    /// that takes nothing larger. `None` when it already fits.
    ///
    /// A mod can ship an image larger than any GPU takes. The Swoop Monitor
    /// Replacement Pack's console screen is a sheet of 22 frames, 22528
    /// texels wide, and a GPU with a limit of 16384 refused it. That ended
    /// the game. The texture's largest levels are dropped first, as long as
    /// a smaller level follows. A texture left with one level that is still
    /// too large is decoded to RGBA8. It is then halved until it fits, each
    /// new texel the average of the two by two texels it covers. Every cube
    /// face and every flip-book frame is reduced in the same way.
    pub fn within(&self, limit: u32) -> Option<TextureIr> {
        let fits = |texture: &TextureIr| texture.width.max(texture.height) <= limit.max(1);
        if fits(self) {
            return None;
        }
        let mut fitted = self.clone();
        while !fits(&fitted) && fitted.mips.len() > 1 {
            fitted.each_chain(|chain| {
                chain.remove(0);
            });
            fitted.width = (fitted.width >> 1).max(1);
            fitted.height = (fitted.height >> 1).max(1);
        }
        let whole_blocks = fitted.width.is_multiple_of(4) && fitted.height.is_multiple_of(4);
        if !matches!(fitted.encoding, Encoding::Rgba8 | Encoding::Rgba16Float)
            && (!fits(&fitted) || !whole_blocks)
        {
            fitted = fitted.decoded();
        }
        while !fits(&fitted) {
            let (width, height) = (fitted.width as usize, fitted.height as usize);
            let is_f16 = fitted.encoding == Encoding::Rgba16Float;
            fitted.each_chain(|chain| {
                chain.truncate(1);
                chain[0] = if is_f16 {
                    crate::lightmap::halve_rgba16f(&chain[0], width, height)
                } else {
                    halved(&chain[0], width, height)
                };
            });
            fitted.width = (fitted.width >> 1).max(1);
            fitted.height = (fitted.height >> 1).max(1);
        }
        Some(fitted)
    }

    /// `change` on the mip chain of the image, each cube face and each
    /// flip-book frame.
    fn each_chain(&mut self, mut change: impl FnMut(&mut Vec<Vec<u8>>)) {
        change(&mut self.mips);
        self.faces.iter_mut().for_each(&mut change);
        self.frame_mips.iter_mut().for_each(&mut change);
    }
}

/// Returns true when a bump/normal texture looks like an RGB tangent-space
/// normal map (predominantly blue Z+ normals around `(128, 128, 255)`) rather
/// than a grayscale heightmap where `R == G == B`.
pub fn looks_like_tangent_normal_map(ir: &TextureIr) -> bool {
    if ir.cube || ir.mips.is_empty() || ir.encoding == Encoding::Rgba16Float {
        return false;
    }
    let decoded;
    let rgba: &[u8] = match ir.encoding {
        Encoding::Rgba8 => &ir.mips[0],
        Encoding::Bc1 | Encoding::Bc1Holes | Encoding::Bc3 => {
            decoded = ir.decoded();
            let Some(first) = decoded.mips.first() else {
                return false;
            };
            first
        }
        Encoding::Rgba16Float => return false,
    };
    let texels = rgba.as_chunks::<4>().0;
    if texels.is_empty() {
        return false;
    }
    let step = (texels.len() / 256).max(1);
    let mut sum_r = 0u64;
    let mut sum_g = 0u64;
    let mut sum_b = 0u64;
    let mut count = 0u64;
    for px in texels.iter().step_by(step).take(256) {
        sum_r += u64::from(px[0]);
        sum_g += u64::from(px[1]);
        sum_b += u64::from(px[2]);
        count += 1;
    }
    if count == 0 {
        return false;
    }
    let mean_r = sum_r as f32 / count as f32;
    let mean_g = sum_g as f32 / count as f32;
    let mean_b = sum_b as f32 / count as f32;
    mean_b > 175.0 && (mean_b - mean_r.max(mean_g)) > 45.0
}

/// An RGBA8 level of `width` × `height` at half its size (one texel at
/// least), each texel the average of the two by two it covers, rounded
/// down. A last odd row or column is left out.
pub fn halved(rgba: &[u8], width: usize, height: usize) -> Vec<u8> {
    let (half_width, half_height) = ((width / 2).max(1), (height / 2).max(1));
    let texel = |x: usize, y: usize| {
        let at = (y.min(height - 1) * width + x.min(width - 1)) * 4;
        &rgba[at..at + 4]
    };
    let mut out = Vec::with_capacity(half_width * half_height * 4);
    for y in 0..half_height {
        for x in 0..half_width {
            let quad = [
                texel(2 * x, 2 * y),
                texel(2 * x + 1, 2 * y),
                texel(2 * x, 2 * y + 1),
                texel(2 * x + 1, 2 * y + 1),
            ];
            for channel in 0..4 {
                let sum: u32 = quad.iter().map(|texel| u32::from(texel[channel])).sum();
                out.push((sum / 4) as u8);
            }
        }
    }
    out
}

/// An RGBA8 image of `width` × `height` and each level below it, down to
/// one texel. Each level is half the size of the one above it (one texel
/// at least), and each of its texels is the average of the stored values of
/// the two by two texels it covers, every channel alike and alpha too. A
/// last odd row or column is left out. That is how the games' own TPCs
/// were made: of about 2,900 stock TPCs in each game, their stored second
/// level is nearer this average than one averaged as light (decoded,
/// averaged, encoded again) in all but about 2.5%, and nearer than one whose
/// colours count by their alpha. Their cut-outs' alpha is this average too,
/// not one scaled to keep the first level's coverage. The first level is
/// returned unchanged. Every level after the first costs a quarter of the
/// one before, so the whole chain costs about a third more than one pass
/// over the first level.
pub fn made_mips(rgba: Vec<u8>, width: usize, height: usize) -> Vec<Vec<u8>> {
    let (mut width, mut height) = (width.max(1), height.max(1));
    let mut levels = vec![rgba];
    while width > 1 || height > 1 {
        let above = levels.last().expect("the first level");
        levels.push(averaged(above, width, height));
        (width, height) = ((width / 2).max(1), (height / 2).max(1));
    }
    levels
}

/// One level of `made_mips` from the level above it.
fn averaged(rgba: &[u8], width: usize, height: usize) -> Vec<u8> {
    let (half_width, half_height) = ((width / 2).max(1), (height / 2).max(1));
    let texels = rgba.as_chunks::<4>().0;
    let row = |y: usize| &texels[y.min(height - 1) * width..][..width];
    let mut out = Vec::with_capacity(half_width * half_height * 4);
    for y in 0..half_height {
        let (top, bottom) = (row(2 * y), row(2 * y + 1));
        for x in 0..half_width {
            let (left, right) = (2 * x, (2 * x + 1).min(width - 1));
            let quad = [top[left], top[right], bottom[left], bottom[right]];
            for channel in 0..4 {
                let sum: u32 = quad.iter().map(|texel| u32::from(texel[channel])).sum();
                out.push(((sum + 2) / 4) as u8);
            }
        }
    }
    out
}

/// A level's blocks: the first level's data can run past them when the
/// TPC declares a larger first image.
fn blocks(format: PixelFormat, mip: &Mip) -> Option<&[u8]> {
    mip.data.get(..format.size(mip.width, mip.height))
}

/// DXT blocks go to the GPU as they are where it samples them as the games
/// did. Not for a cube map (its faces are turned texel by texel), nor a
/// size that is not whole blocks (wgpu asks it of the first level). A DXT1
/// with a transparent texel is marked (`Bc1Holes`): the games drew DXT1 as
/// RGB.
fn encoding(texture: &Texture) -> Encoding {
    let whole_blocks = texture.width().is_multiple_of(4) && texture.height().is_multiple_of(4);
    let every_level = |keep: fn(&[u8]) -> bool| {
        let mut levels = texture.layers.iter().flatten();
        levels.all(|mip| blocks(texture.format, mip).is_some_and(keep))
    };
    match texture.format {
        _ if texture.cube || !whole_blocks => Encoding::Rgba8,
        PixelFormat::Dxt1 if every_level(|data| !dxt::has_holes(data)) => Encoding::Bc1,
        PixelFormat::Dxt1 if every_level(|_| true) => Encoding::Bc1Holes,
        PixelFormat::Dxt5 if every_level(|_| true) => Encoding::Bc3,
        _ => Encoding::Rgba8,
    }
}
