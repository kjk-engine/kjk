//! Textures ready for upload: mip chains in stored row order, as DXT
//! blocks where the GPU can sample them as they are, else RGBA8.
//!
//! Rows are kept as the file stores them (bottom row first for TPC). The
//! games handed the stored rows to Direct3D, where the first row is v = 0,
//! so uploading the same rows and keeping the models' UVs as they are
//! samples the same texels the games did. DXT blocks are stored in that
//! same row order, so they upload unchanged.

use fmt_odyssey::DetFloat as _;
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

/// The `TextureFacts::sort_key` of a see-through layer that lies on the floor:
/// it is drawn after the rooms and before every see-through object. That of a
/// texture read from a file is always finite (`sort_key`).
pub const ON_THE_FLOOR: f32 = f32::INFINITY;

/// What a texture tells the material, from its format and TXI.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TextureFacts {
    /// The image has alpha to draw by (`Texture::has_alpha`): RGBA and DXT5
    /// (xoreos and reone; DXT1 is uploaded as RGB by both, so its one-bit
    /// alpha is dropped), with some texel less than opaque.
    pub alpha: bool,
    /// Every texel of the first level is completely transparent (`alpha == 0`).
    pub all_transparent: bool,
    /// Whether the first level's alpha is close to on or off. A texel is clear when its alpha is
    /// below 16, solid when it is 240 or more, and in between otherwise. The texture counts as
    /// binary when it has at least one clear texel and one solid texel, and at most 2% of its
    /// texels are in between. Enhanced lighting can then draw an `OpaqueAlpha` surface with this
    /// texture as a `Cutout` without changing how it looks.
    pub binary_alpha: bool,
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
    /// Cached result of [`looks_like_tangent_normal_map`] so post-strip
    /// metadata queries remain accurate after CPU pixels are released.
    pub tangent_normal: Option<bool>,
    /// Cached result of `_rm` paint-coat detection so post-strip metadata
    /// queries remain accurate after CPU pixels are released.
    pub rm_has_coat: Option<bool>,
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
    /// The numbers a texture pack sets in a companion map's TXI to tune how
    /// kjk draws the texture it belongs to, as keyword and value (the game
    /// crate's `material_maps::Tuning`). An ordinary texture holds only the
    /// keys of a surface kind (an eye, hair or a film of water) that its own
    /// TXI sets.
    pub tuning: Vec<(String, f32)>,
    /// The texture whose pixels this one takes (`kjk_share` in its TXI), by its
    /// name in lower case. The scene then keeps one image for both.
    pub shares: Option<String>,
    /// `kjk_coverage` in the TXI: the alpha at which the smaller levels keep
    /// the first level's share of covered texels.
    pub coverage: Option<f32>,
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
        let index = (seconds * self.fps).floor().fmax(0.0) as u32;
        if self.once {
            index.min(self.frames.saturating_sub(1))
        } else {
            index % self.frames.max(1)
        }
    }
}

impl TextureFacts {
    /// Whether the texture is added to the picture (TXI `blending
    /// additive`, in any case). It can then only make what is behind it
    /// brighter, and its black shows nothing.
    pub fn adds_light(&self) -> bool {
        self.blending == Blending::Additive
            || (self.odd_blending.as_deref())
                .is_some_and(|value| value.eq_ignore_ascii_case("additive"))
    }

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
            binary_alpha: false,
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
            tangent_normal: None,
            rm_has_coat: None,
            odd_blending,
            cycle: txi
                .cycle()
                .and_then(|(x, y, fps)| Some((x.checked_mul(y)?, fps))),
            strip: None,
            clamp: false,
            water_alpha: txi
                .number("wateralpha")
                .filter(|alpha| alpha.is_finite() && *alpha > 0.0 && *alpha <= 1.0),
            tuning: Vec::new(),
            shares: None,
            coverage: (txi.number("kjk_coverage")).filter(|cutoff| *cutoff > 0.0 && *cutoff < 1.0),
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
    /// A normal map's red and green (BC5). The shader works out the blue, and
    /// takes the alpha as 0 (`stored_normal` in `odyssey_helpers.wesl`).
    Bc5,
    /// Red, green, blue and alpha in high quality (BC7).
    Bc7,
}

impl Encoding {
    /// Whether the levels are blocks of 4 by 4 texels.
    pub fn is_blocks(self) -> bool {
        !matches!(self, Encoding::Rgba8 | Encoding::Rgba16Float)
    }
}

/// One level of `width` by `height` texels as RGBA8, whatever its `encoding`.
/// A lightmap's half floats are encoded for the screen
/// (`lightmap::decode_rgba16f`). DXT1 has no alpha, so it comes out opaque.
/// `None` when `data` is too short.
pub fn level_rgba(encoding: Encoding, data: &[u8], width: usize, height: usize) -> Option<Vec<u8>> {
    match encoding {
        Encoding::Rgba8 => data.get(..width * height * 4).map(<[u8]>::to_vec),
        Encoding::Rgba16Float => crate::lightmap::decode_rgba16f(data, width, height),
        Encoding::Bc1 | Encoding::Bc1Holes => {
            let mut rgba = dxt::decode(data, width, height, false)?;
            for pixel in rgba.as_chunks_mut::<4>().0 {
                pixel[3] = 255;
            }
            Some(rgba)
        }
        Encoding::Bc3 => dxt::decode(data, width, height, true),
        Encoding::Bc5 => dxt::decode_bc5(data, width, height),
        Encoding::Bc7 => dxt::decode_bc7(data, width, height),
    }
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
        let width = texture.width() as u32;
        let height = texture.height() as u32;
        if alpha
            && !texture.cube
            && !facts.all_transparent
            && let Some(mip0) = mips.first()
        {
            facts.binary_alpha = is_binary_alpha(encoding, width, height, mip0);
        }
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
        let is_cube = faces.len() == 6;
        let mut frame_mips = Vec::new();
        if !is_cube && texture.layers.len() > 1 {
            for index in 0..texture.layers.len() {
                frame_mips.push(layer(index)?);
            }
        }
        let mut ir = TextureIr {
            faces,
            frame_mips,
            width,
            height,
            encoding,
            mips,
            cube: is_cube,
            frames: if is_cube { 1 } else { texture.layers.len() },
            facts,
        };
        if ir.facts.is_bumpmap {
            ir.cache_tangent_normal();
        }
        Some(ir)
    }

    /// Fast-path conversion for companion PBR data maps (`_n`, `_rm`, `_h`,
    /// `_g`), which are sampled directly as linear data and never participate
    /// in alpha sorting or punch-through cutout classification. Skips full-mip
    /// alpha scans (`has_alpha`, `all_transparent`, `sort_key`,
    /// `is_binary_alpha`), cutting 4K BC3/RGBA8 reload latency dramatically.
    pub fn from_companion_texture(texture: &Texture, loose_txi: Option<&Txi>) -> Option<TextureIr> {
        let encoding = encoding(texture);
        let txi = loose_txi.unwrap_or(&texture.txi);
        let facts = TextureFacts::from_txi(txi, false);
        let make_mips = !texture.mips_stored
            && encoding == Encoding::Rgba8
            && txi.number("mipmap") != Some(0.0);
        let chain = texture.layers.first()?;
        let mut mips = Vec::with_capacity(chain.len());
        if make_mips && let [first] = chain.as_slice() {
            let rgba = texture.stored_rgba(0, 0)?;
            mips = made_mips(rgba, first.width, first.height);
        } else {
            for (level, mip) in chain.iter().enumerate() {
                if encoding != Encoding::Rgba8 {
                    mips.push(blocks(texture.format, mip)?.to_vec());
                } else {
                    mips.push(texture.stored_rgba(0, level)?);
                }
            }
        }
        Some(TextureIr {
            faces: Vec::new(),
            frame_mips: Vec::new(),
            width: texture.width() as u32,
            height: texture.height() as u32,
            encoding,
            mips,
            cube: false,
            frames: 1,
            facts,
        })
    }

    /// The number KOTOR's executable draws its textures in the order of,
    /// the highest first (`sort_key`).
    pub fn sort_key(&self) -> f32 {
        self.facts.sort_key.unwrap_or(1.0)
    }

    /// The width and height of a level in texels.
    pub fn level_size(&self, level: usize) -> (usize, usize) {
        let side = |side: u32| (side as usize >> level).max(1);
        (side(self.width), side(self.height))
    }

    /// The largest stored level with no side over `limit` texels, else the
    /// smallest one: its RGBA8 pixels, width and height. For a look at a
    /// texture's colours that need not read every texel.
    pub fn small_rgba(&self, limit: usize) -> Option<(Vec<u8>, usize, usize)> {
        let fits = |&level: &usize| {
            let (width, height) = self.level_size(level);
            width.max(height) <= limit
        };
        let level = (0..self.mips.len())
            .find(fits)
            .or(self.mips.len().checked_sub(1))?;
        let (width, height) = self.level_size(level);
        let rgba = level_rgba(self.encoding, &self.mips[level], width, height)?;
        Some((rgba, width, height))
    }

    /// The same texture with its levels as RGBA8, for a GPU without BC
    /// formats.
    pub fn decoded(&self) -> TextureIr {
        if !self.encoding.is_blocks() {
            return self.clone();
        }
        let chain = |mips: &Vec<Vec<u8>>| -> Vec<Vec<u8>> {
            mips.iter()
                .enumerate()
                .map(|(level, data)| {
                    let (width, height) = self.level_size(level);
                    level_rgba(self.encoding, data, width, height)
                        .expect("block levels are sized when they are kept")
                })
                .collect()
        };
        TextureIr {
            encoding: Encoding::Rgba8,
            mips: chain(&self.mips),
            frame_mips: self.frame_mips.iter().map(chain).collect(),
            faces: self.faces.iter().map(chain).collect(),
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
        if fitted.encoding.is_blocks() && (!fits(&fitted) || !whole_blocks) {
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

    /// Drops whole stored mip levels from the top until the longest side is at
    /// most `max_side`, without ever decoding compressed BC textures to RGBA8.
    /// Returns `None` when the texture already fits, has only one mip level, or
    /// dropping another level would break 4x4 BC block alignment.
    pub fn cap_mips(&self, max_side: u32) -> Option<TextureIr> {
        let limit = max_side.max(1);
        if self.width.max(self.height) <= limit || self.mips.len() <= 1 {
            return None;
        }
        let is_bc = self.encoding.is_blocks();
        let min_chain_len = std::iter::once(self.mips.len())
            .chain(self.faces.iter().map(Vec::len))
            .chain(self.frame_mips.iter().map(Vec::len))
            .min()
            .unwrap_or(0);
        if min_chain_len <= 1 {
            return None;
        }
        let mut width = self.width;
        let mut height = self.height;
        let mut drop = 0usize;
        while width.max(height) > limit && drop + 1 < min_chain_len {
            let next_w = (width >> 1).max(1);
            let next_h = (height >> 1).max(1);
            if is_bc && (!next_w.is_multiple_of(4) || !next_h.is_multiple_of(4)) {
                break;
            }
            width = next_w;
            height = next_h;
            drop += 1;
        }
        if drop == 0 {
            return None;
        }
        Some(TextureIr {
            width,
            height,
            encoding: self.encoding,
            mips: self.mips[drop..].to_vec(),
            cube: self.cube,
            frames: self.frames,
            facts: self.facts.clone(),
            faces: self.faces.iter().map(|c| c[drop..].to_vec()).collect(),
            frame_mips: self.frame_mips.iter().map(|c| c[drop..].to_vec()).collect(),
        })
    }

    /// `change` on the mip chain of the image, each cube face and each
    /// flip-book frame.
    fn each_chain(&mut self, mut change: impl FnMut(&mut Vec<Vec<u8>>)) {
        change(&mut self.mips);
        self.faces.iter_mut().for_each(&mut change);
        self.frame_mips.iter_mut().for_each(&mut change);
    }

    /// Whether this texture is a 6-face cubemap. Remains accurate even after
    /// CPU pixel buffers (`faces`) are stripped.
    pub fn is_cube(&self) -> bool {
        self.cube || self.faces.len() == 6
    }

    /// Whether this texture still carries CPU pixel buffers (as opposed to
    /// having been pixel-stripped after GPU upload to save host RAM).
    pub fn has_pixels(&self) -> bool {
        if self.width == 0 || self.height == 0 {
            return false;
        }
        if self.is_cube() {
            self.faces.len() == 6
                && self
                    .faces
                    .iter()
                    .all(|face| !face.is_empty() && !face[0].is_empty())
        } else {
            !self.mips.is_empty() && !self.mips[0].is_empty()
        }
    }

    /// Returns a pixel-stripped copy preserving dimensions, encoding,
    /// cube/frame metadata, and `TextureFacts` without cloning CPU pixels.
    pub fn metadata_shell(&self) -> TextureIr {
        TextureIr {
            width: self.width,
            height: self.height,
            encoding: self.encoding,
            mips: Vec::new(),
            cube: self.is_cube(),
            frames: self.frames,
            facts: self.facts.clone(),
            faces: Vec::new(),
            frame_mips: Vec::new(),
        }
    }

    /// Computes and caches [`looks_like_tangent_normal_map`] on `self.facts`
    /// while CPU pixels are still present.
    pub fn cache_tangent_normal(&mut self) {
        if self.facts.tangent_normal.is_none() && self.has_pixels() {
            self.facts.tangent_normal = Some(detect_tangent_normal_map(self));
        }
    }

    /// Whether this texture carries alpha mip chains eligible for Enhanced cutout coverage rescaling.
    /// A texture whose levels keep their coverage already (`TextureFacts::coverage`) needs none.
    /// BC7 blocks cannot be rescaled in place, so `kjk mdl tex` does it when it writes them.
    pub fn can_rescale_alpha_mips(&self) -> bool {
        !self.is_cube()
            && self.facts.coverage.is_none()
            && self.facts.alpha
            && !self.facts.all_transparent
            && self.mips.len() > 1
            && matches!(self.encoding, Encoding::Rgba8 | Encoding::Bc3)
    }

    /// Approximate GPU byte size of this texture's resident mip chain(s).
    pub fn mips_byte_size(&self) -> usize {
        if !self.frame_mips.is_empty() {
            self.frame_mips
                .iter()
                .flat_map(|chain| chain.iter())
                .map(Vec::len)
                .sum()
        } else {
            self.mips.iter().map(Vec::len).sum()
        }
    }

    /// Scales up the alpha of every level after the first, in `mips` and in each flip-book frame.
    /// The scale is chosen per level so that the share of texels above `cutoff` matches the first
    /// level. Without it, a thin cut-out such as a fence thins out and vanishes at a distance.
    /// The first level is not changed. BC3 blocks are rewritten in place, so the texture takes the
    /// same memory as before.
    pub fn rescale_alpha_mips_for_coverage(&mut self, cutoff: f32, max_scale: f32) {
        if !self.can_rescale_alpha_mips() {
            return;
        }
        let width = self.width as usize;
        let height = self.height as usize;
        let encoding = self.encoding;
        rescale_chain(&mut self.mips, width, height, encoding, cutoff, max_scale);
        for chain in &mut self.frame_mips {
            rescale_chain(chain, width, height, encoding, cutoff, max_scale);
        }
    }
}

/// Decodes one 8-byte BC3 (DXT5) alpha sub-block into 16 texel alpha bytes.
pub fn decode_bc3_alpha_block(block: &[u8; 8]) -> [u8; 16] {
    let a0 = block[0];
    let a1 = block[1];
    let (x, y) = (u32::from(a0), u32::from(a1));
    let mut palette = [a0, a1, 0, 0, 0, 0, 0, 0];
    if a0 > a1 {
        for i in 1..7u32 {
            palette[i as usize + 1] = (((7 - i) * x + i * y) / 7) as u8;
        }
    } else {
        for i in 1..5u32 {
            palette[i as usize + 1] = (((5 - i) * x + i * y) / 5) as u8;
        }
        palette[6] = 0;
        palette[7] = 255;
    }
    let bits = block[2..8]
        .iter()
        .enumerate()
        .fold(0u64, |acc, (i, &byte)| acc | (u64::from(byte) << (8 * i)));
    let mut out = [0u8; 16];
    for (i, dst) in out.iter_mut().enumerate() {
        *dst = palette[((bits >> (3 * i)) & 7) as usize];
    }
    out
}

/// Returns one 8-byte BC3 alpha sub-block with both endpoints multiplied by `scale`. A block in
/// the 8-value mode (`a0 > a1`) stays in that mode. If it switched to the 6-value mode, index 6
/// would read as alpha 0 and punch holes in the texture.
pub fn rewrite_bc3_alpha_block(block: &[u8; 8], scale: f32) -> [u8; 8] {
    let a0 = block[0];
    let a1 = block[1];
    let a0_scaled = (f32::from(a0) * scale).round().clamp(0.0, 255.0) as u8;
    let a1_scaled = (f32::from(a1) * scale).round().clamp(0.0, 255.0) as u8;
    if a0 > a1 {
        if a0_scaled == 255 && a1_scaled == 255 {
            // Both endpoints saturated to 255: switch all 16 indices to 0 (`a0` = 255) so
            // 6-value mode literal index `6` (= 0) cannot punch holes.
            [255, 255, 0, 0, 0, 0, 0, 0]
        } else if a0_scaled == a1_scaled {
            // Keep 8-value mode (`a0' > a1'`) without flipping index 6/7 meanings.
            let adj_a1 = a0_scaled.saturating_sub(1);
            [
                a0_scaled, adj_a1, block[2], block[3], block[4], block[5], block[6], block[7],
            ]
        } else {
            [
                a0_scaled, a1_scaled, block[2], block[3], block[4], block[5], block[6], block[7],
            ]
        }
    } else {
        // Original 6-value mode: preserve `a0' <= a1'` and literal indices 6 (0) & 7 (255).
        let clamped_a0 = a0_scaled.min(a1_scaled);
        [
            clamped_a0, a1_scaled, block[2], block[3], block[4], block[5], block[6], block[7],
        ]
    }
}

fn is_binary_alpha(encoding: Encoding, width: u32, height: u32, mip0: &[u8]) -> bool {
    let (w, h) = (width as usize, height as usize);
    if w == 0 || h == 0 {
        return false;
    }
    let mut clear = 0usize;
    let mut mid = 0usize;
    let mut solid = 0usize;
    let mut tally = |alpha: u8| {
        if alpha < 16 {
            clear += 1;
        } else if alpha >= 240 {
            solid += 1;
        } else {
            mid += 1;
        }
    };
    match encoding {
        Encoding::Rgba8 => {
            if mip0.len() < w * h * 4 {
                return false;
            }
            for px in mip0[..w * h * 4].as_chunks::<4>().0 {
                tally(px[3]);
            }
        }
        Encoding::Bc3 => {
            let blocks_x = w.div_ceil(4);
            let blocks_y = h.div_ceil(4);
            if mip0.len() < blocks_x * blocks_y * 16 {
                return false;
            }
            for by in 0..blocks_y {
                for bx in 0..blocks_x {
                    let block = &mip0[(by * blocks_x + bx) * 16..][..16];
                    let alpha_block: [u8; 8] = block[..8].try_into().expect("8-byte alpha block");
                    let alphas = decode_bc3_alpha_block(&alpha_block);
                    for py in 0..4 {
                        let y = by * 4 + py;
                        if y >= h {
                            break;
                        }
                        for px in 0..4 {
                            let x = bx * 4 + px;
                            if x >= w {
                                break;
                            }
                            tally(alphas[py * 4 + px]);
                        }
                    }
                }
            }
        }
        Encoding::Bc7 => {
            let Some(histogram) = dxt::bc7_alpha_histogram(mip0, w, h) else {
                return false;
            };
            clear = histogram[..16].iter().sum();
            mid = histogram[16..240].iter().sum();
            solid = histogram[240..].iter().sum();
        }
        Encoding::Rgba16Float | Encoding::Bc1 | Encoding::Bc1Holes | Encoding::Bc5 => {
            return false;
        }
    }
    let total = clear + mid + solid;
    total > 0 && clear > 0 && solid > 0 && mid * 100 <= total * 2
}

fn mip_coverage(
    encoding: Encoding,
    data: &[u8],
    width: usize,
    height: usize,
    thresh: u8,
    scale: f32,
) -> f32 {
    if width == 0 || height == 0 {
        return 0.0;
    }
    let mut covered = 0usize;
    let mut total = 0usize;
    match encoding {
        Encoding::Rgba8 => {
            let count = (width * height).min(data.len() / 4);
            for px in data[..count * 4].as_chunks::<4>().0 {
                let scaled = (f32::from(px[3]) * scale).round().clamp(0.0, 255.0) as u8;
                covered += usize::from(scaled > thresh);
                total += 1;
            }
        }
        Encoding::Bc3 => {
            let blocks_x = width.div_ceil(4);
            let blocks_y = height.div_ceil(4);
            if data.len() < blocks_x * blocks_y * 16 {
                return 0.0;
            }
            for by in 0..blocks_y {
                for bx in 0..blocks_x {
                    let block = &data[(by * blocks_x + bx) * 16..][..16];
                    let alpha_block: [u8; 8] = block[..8].try_into().expect("8-byte alpha block");
                    let eval_block = if (scale - 1.0).abs() <= 1e-6 {
                        alpha_block
                    } else {
                        rewrite_bc3_alpha_block(&alpha_block, scale)
                    };
                    let alphas = decode_bc3_alpha_block(&eval_block);
                    for py in 0..4 {
                        let y = by * 4 + py;
                        if y >= height {
                            break;
                        }
                        for px in 0..4 {
                            let x = bx * 4 + px;
                            if x >= width {
                                break;
                            }
                            covered += usize::from(alphas[py * 4 + px] > thresh);
                            total += 1;
                        }
                    }
                }
            }
        }
        _ => return 0.0,
    }
    if total == 0 {
        0.0
    } else {
        covered as f32 / total as f32
    }
}

fn rescale_chain(
    chain: &mut [Vec<u8>],
    width: usize,
    height: usize,
    encoding: Encoding,
    cutoff: f32,
    max_scale: f32,
) {
    if chain.len() <= 1 {
        return;
    }
    // The shader keeps a texel whose alpha is above `cutoff`. A texel counts
    // as covered here when its 8-bit alpha is above this threshold, so the
    // threshold is the largest 8-bit alpha the shader cuts (89 for 0.35).
    let thresh = (cutoff * 255.0).floor().clamp(0.0, 254.0) as u8;
    let target = mip_coverage(encoding, &chain[0], width, height, thresh, 1.0);
    if target <= 0.0 || target >= 1.0 {
        return;
    }
    let max_scale = max_scale.fmax(1.0);
    for (level, data) in chain.iter_mut().enumerate().skip(1) {
        let mw = (width >> level).max(1);
        let mh = (height >> level).max(1);
        let base_cov = mip_coverage(encoding, data, mw, mh, thresh, 1.0);
        if base_cov >= target {
            continue;
        }
        let max_cov = mip_coverage(encoding, data, mw, mh, thresh, max_scale);
        let chosen = if max_cov <= target {
            max_scale
        } else {
            let mut lo = 1.0_f32;
            let mut hi = max_scale;
            let mut best = max_scale;
            for _ in 0..12 {
                let mid = 0.5 * (lo + hi);
                let cov = mip_coverage(encoding, data, mw, mh, thresh, mid);
                if cov >= target {
                    best = mid;
                    hi = mid;
                } else {
                    lo = mid;
                }
            }
            // The smallest scale found that reaches the first level's
            // coverage. A scale below it would leave less coverage, and a
            // fence one texel wide would then vanish at a distance.
            best
        };
        if chosen <= 1.0 + 1e-4 {
            continue;
        }
        match encoding {
            Encoding::Rgba8 => {
                for px in data.as_chunks_mut::<4>().0 {
                    px[3] = (f32::from(px[3]) * chosen).round().clamp(0.0, 255.0) as u8;
                }
            }
            Encoding::Bc3 => {
                let blocks_x = mw.div_ceil(4);
                let blocks_y = mh.div_ceil(4);
                for block in data
                    .as_chunks_mut::<16>()
                    .0
                    .iter_mut()
                    .take(blocks_x * blocks_y)
                {
                    let alpha_block: [u8; 8] = block[..8].try_into().expect("8-byte alpha block");
                    let rewritten = rewrite_bc3_alpha_block(&alpha_block, chosen);
                    block[..8].copy_from_slice(&rewritten);
                }
            }
            _ => {}
        }
    }
}

/// Returns true when a bump/normal texture looks like an RGB tangent-space
/// normal map (predominantly blue Z+ normals around `(128, 128, 255)`) rather
/// than a grayscale heightmap where `R == G == B`.
///
/// Uses the cached value in [`TextureFacts::tangent_normal`] when available so
/// post-strip metadata queries remain accurate.
pub fn looks_like_tangent_normal_map(ir: &TextureIr) -> bool {
    if let Some(cached) = ir.facts.tangent_normal {
        return cached;
    }
    detect_tangent_normal_map(ir)
}

fn detect_tangent_normal_map(ir: &TextureIr) -> bool {
    if ir.is_cube() || ir.mips.is_empty() || ir.encoding == Encoding::Rgba16Float {
        return false;
    }
    // BC5 holds nothing but normals.
    if ir.encoding == Encoding::Bc5 {
        return true;
    }
    let decoded;
    let decoded_small;
    let rgba: &[u8] = match ir.encoding {
        Encoding::Rgba8 => &ir.mips[0],
        Encoding::Bc1 | Encoding::Bc1Holes | Encoding::Bc3 => {
            decoded = ir.decoded();
            let Some(first) = decoded.mips.first() else {
                return false;
            };
            first
        }
        Encoding::Bc7 => {
            let Some((small, ..)) = ir.small_rgba(256) else {
                return false;
            };
            decoded_small = small;
            &decoded_small
        }
        Encoding::Bc5 | Encoding::Rgba16Float => return false,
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
    mean_b > 175.0 && (mean_b - mean_r.fmax(mean_g)) > 45.0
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
        PixelFormat::Bc5 if every_level(|_| true) => Encoding::Bc5,
        PixelFormat::Bc7 if every_level(|_| true) => Encoding::Bc7,
        _ => Encoding::Rgba8,
    }
}
