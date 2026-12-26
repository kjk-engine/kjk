//! The textures of a baked character. Most are copies of the plain body's
//! and head's textures with the character's material keys. The face's skin
//! and the chosen eyes, brows and lashes are packed anew.

use std::collections::BTreeSet;
use std::path::Path;
use std::sync::atomic::AtomicBool;

use fmt_odyssey::ResType;
use fmt_odyssey::texture::{PixelFormat, Texture};
use fmt_odyssey::tpc_write::{TpcWriteOptions, write_tpc};
use kjk_game::material_maps::COMPANION_SUFFIXES;
use vfs::resolver::Resolver;

use super::file::{Keys, Look, Person};
use super::glb::side_by_side;
use super::hair::StyleKind;
use super::look::{self, Library, Rgba};
use super::skin::{Folders, Recipe};
use super::worker::{self, WHICH, Which};

/// How a texture of the character is made.
enum Source {
    /// The texture `from` of the plain body or head.
    Copy { from: String, keys: Option<Keys> },
    Picture {
        picture: Rgba,
        format: PixelFormat,
        normal: bool,
        /// The texture whose text the new one takes over.
        text: Option<String>,
        keys: Option<Keys>,
    },
}

pub(super) struct Painter<'a> {
    pub(super) resolver: &'a Resolver,
    pub(super) library: &'a Library,
    pub(super) person: &'a Person,
    /// The name of the plain body's model.
    pub(super) body: &'a str,
    /// The textures of the hair and the beard that are worn.
    pub(super) styles: Vec<(StyleKind, &'a str)>,
    /// The new names: the body, and the start of the head's textures.
    pub(super) new_body: &'a str,
    pub(super) start: &'a str,
}

impl Painter<'_> {
    fn prefix(&self) -> &'static str {
        self.person.gender.prefix()
    }

    /// The part of a plain texture's name after the start that the new name
    /// replaces, such as `eye` or `hrl`.
    fn part<'n>(&self, texture: &'n str) -> Option<(&'static str, &'n str)> {
        if let Some(rest) = texture.strip_prefix(self.prefix()) {
            return Some(("head", rest.strip_prefix('_')?));
        }
        let style = (self.styles.iter())
            .find_map(|(kind, style)| Some((kind.part(), texture.strip_prefix(style)?)));
        if style.is_some() {
            return style;
        }
        Some(("body", texture.strip_prefix(self.body)?))
    }

    /// The new name of a plain texture.
    pub(super) fn name(&self, texture: &str) -> String {
        match self.part(texture) {
            Some(("head", part)) => format!("{}_{part}", self.start),
            Some(("hair", part)) => format!("{}_{}{part}", self.start, StyleKind::Hair.texture()),
            Some(("beard", part)) => {
                format!("{}_{}{part}", self.start, StyleKind::Beard.texture())
            }
            Some((_, part)) => format!("{}{part}", self.new_body),
            None => texture.into(),
        }
    }

    /// The character's keys for a texture. `ending` is the ending of a
    /// companion map.
    fn keys(&self, texture: &str, ending: &str) -> Option<Keys> {
        let look = &self.person.look;
        let body = self.person.body_keys();
        let keys = match (self.part(texture)?, ending) {
            (("head", "eye"), "_rm") => &look.eye_keys,
            (("head", "brow"), "_rm") => &look.brow_keys,
            (("head", "lash"), "") => &look.lash_keys,
            (("head", "face"), "_rm") => &look.skin_keys,
            (("body", _), "_rm") => &body,
            (("hair", "" | "l"), "_rm") => &look.hair_keys,
            (("beard", "" | "l"), "_rm") => &look.beard_keys,
            _ => return None,
        };
        Some(keys.clone())
    }

    /// Writes the textures `used` under their new names into `folder`, and
    /// returns the names of the files.
    pub(super) fn paint(
        &self,
        used: &BTreeSet<String>,
        folder: &Path,
    ) -> Result<Vec<String>, String> {
        let mut jobs: Vec<(String, Source)> = Vec::new();
        for texture in used {
            if self.part(texture).is_none() {
                continue;
            }
            let own = self.pictures(texture)?;
            let new = self.name(texture);
            let endings = std::iter::once("").chain(COMPANION_SUFFIXES);
            for ending in endings {
                if own.iter().any(|(made, _)| *made == ending) {
                    continue;
                }
                let mut from = format!("{texture}{ending}");
                if ending.is_empty() && *texture == format!("{}_undw", self.prefix()) {
                    from = format!("{texture}_{}", self.person.look.underwear);
                }
                if self.resolver.find(&from, ResType::TPC).is_none() {
                    if ending.is_empty() {
                        return Err(format!("The texture {from} was not found."));
                    }
                    continue;
                }
                let keys = self.keys(texture, ending);
                jobs.push((format!("{new}{ending}"), Source::Copy { from, keys }));
            }
            jobs.extend(
                own.into_iter()
                    .map(|(ending, source)| (format!("{new}{ending}"), source)),
            );
        }
        side_by_side(4, jobs, |(name, source)| {
            let bytes = self.pack(source)?;
            let file = format!("{name}.tpc");
            odyssey_mdl::write_file_atomic(&folder.join(&file), &bytes)?;
            Ok(file)
        })
    }

    /// Copies the pictures of the clothes into `folder`. They keep their
    /// names, because all characters share them. A folder that has them
    /// already is left as it is.
    pub(super) fn clothes(
        &self,
        used: &BTreeSet<String>,
        folder: &Path,
    ) -> Result<Vec<String>, String> {
        let mut files = Vec::new();
        for texture in used.iter().filter(|texture| self.part(texture).is_none()) {
            for ending in std::iter::once("").chain(COMPANION_SUFFIXES) {
                let file = format!("{texture}{ending}.tpc");
                if folder.join(&file).is_file() {
                    continue;
                }
                let name = format!("{texture}{ending}");
                match self.resolver.read(&name, ResType::TPC) {
                    Some(bytes) => {
                        odyssey_mdl::write_file_atomic(&folder.join(&file), &bytes)?;
                        files.push(file);
                    }
                    None if ending.is_empty() => {
                        return Err(format!("The texture {texture} was not found."));
                    }
                    None => {}
                }
            }
        }
        Ok(files)
    }

    fn text(&self, texture: &str) -> Result<(Vec<u8>, usize), String> {
        let bytes = (self.resolver.read(texture, ResType::TPC))
            .ok_or_else(|| format!("The texture {texture} was not found."))?;
        let packed = Texture::parse_tpc(&bytes).map_err(|e| format!("{texture}: {e}"))?;
        let levels = packed.layers.iter().flatten().map(|mip| mip.data.len());
        let end = (128 + levels.sum::<usize>()).min(bytes.len());
        Ok((bytes, end))
    }

    fn pack(&self, source: Source) -> Result<Vec<u8>, String> {
        let keyed = |text: &[u8], keys: &Option<Keys>| {
            let keys = keys.iter().flat_map(look::pairs);
            look::txi(&String::from_utf8_lossy(text), keys)
        };
        match source {
            Source::Copy { from, keys } => {
                let (mut bytes, end) = self.text(&from)?;
                if keys.as_ref().is_some_and(|keys| !keys.is_empty()) {
                    let text = keyed(&bytes[end..], &keys);
                    bytes.truncate(end);
                    bytes.extend_from_slice(text.as_bytes());
                }
                Ok(bytes)
            }
            Source::Picture {
                picture,
                format,
                normal,
                text,
                keys,
            } => {
                let text = match text {
                    Some(texture) => {
                        let (bytes, end) = self.text(&texture)?;
                        Some(keyed(&bytes[end..], &keys))
                    }
                    None => None,
                };
                let options = TpcWriteOptions {
                    format,
                    mipmaps: true,
                    normal_map: normal,
                    txi: text.filter(|text| !text.trim().is_empty()),
                    header_key: None,
                };
                write_tpc(picture.width, picture.height, &picture.data, &options)
                    .map_err(|e| e.to_string())
            }
        }
    }

    /// The pictures of a texture that the character has changed, by the
    /// ending of their names.
    fn pictures(&self, texture: &str) -> Result<Vec<(&'static str, Source)>, String> {
        let plain = Look::plain(self.person.gender);
        let look = &self.person.look;
        let Some(("head", part)) = self.part(texture) else {
            return Ok(Vec::new());
        };
        let source = |picture, format, ending: &str, normal| Source::Picture {
            picture,
            format,
            normal,
            text: Some(format!("{texture}{ending}")),
            keys: self.keys(texture, ending),
        };
        let read = |name: &str| {
            let path = (self.library.picture(name))
                .ok_or_else(|| format!("The picture {name}.png was not found."))?;
            Rgba::read(&path)
        };
        Ok(match part {
            "face" => return self.face(texture),
            "eye" if look.eye != plain.eye => {
                vec![("", source(read(&look.eye)?, PixelFormat::Rgb8, "", false))]
            }
            "lash" if look.lash != plain.lash => {
                vec![("", source(read(&look.lash)?, PixelFormat::Rgba8, "", false))]
            }
            "brow" if look.brow != plain.brow => {
                let brow = read(&look.brow)?;
                let (flow, rm) = look::strand_maps(&brow);
                let format = PixelFormat::Rgba8;
                vec![
                    ("", source(brow, format, "", false)),
                    ("_n", source(flow, format, "_n", true)),
                    ("_rm", source(rm, format, "_rm", false)),
                ]
            }
            _ => Vec::new(),
        })
    }

    /// The skin of the face at its full size. A plain skin is the one that
    /// the plain head already has.
    fn face(&self, texture: &str) -> Result<Vec<(&'static str, Source)>, String> {
        let person = self.person;
        if person.skin == Recipe::default() {
            return Ok(Vec::new());
        }
        let folders: Folders = (self.library)
            .folders(person.gender, &person.skin.base, &person.look)
            .ok_or("The skin pictures were not found.")?;
        let mut mixer = None;
        let mixer = worker::open(&mut mixer, &folders)?;
        let size = mixer.full_size();
        let maps = mixer.engine(&person.skin, size, [true; 3], &AtomicBool::new(false))?;
        let pictures = [maps.color, maps.normal, maps.rm].into_iter().zip(WHICH);
        Ok(pictures
            .filter_map(|(data, which)| {
                let (ending, format) = match which {
                    Which::Color => ("", PixelFormat::Rgb8),
                    Which::Normal => ("_n", PixelFormat::Rgba8),
                    Which::Rm => ("_rm", PixelFormat::Rgba8),
                };
                let picture = Rgba {
                    width: size,
                    height: size,
                    data: data?,
                };
                Some((
                    ending,
                    Source::Picture {
                        picture,
                        format,
                        normal: which == Which::Normal,
                        text: Some(format!("{texture}{ending}")),
                        keys: self.keys(texture, ending),
                    },
                ))
            })
            .collect())
    }
}
