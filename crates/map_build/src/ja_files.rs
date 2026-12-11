//! Jedi Academy archive, shader and texture reading helpers shared between
//! `map_build` and `game::viewer_ja` (decision D16).
//!
//! These helpers live in `map_build` rather than `asset_ja` because they need
//! `vfs`, `store` and `image`, and `asset_ja` (and crates that depend on it,
//! such as `session`) stay free of those.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::OnceLock;

use asset_odyssey::texture::{Encoding, FrameStrip, TextureFacts, TextureIr};
use fmt_ja::pk3::Pk3Entry;
use store::{Key, Store};
use vfs::ja::{JaResolved, JaSource, JaStack, Pk3File};
use vfs::{DirIndex, Discovery, Game, Install};

/// Jedi Academy's files after pk3 precedence, from a discovery.
pub fn stack(discovery: &Discovery) -> Result<JaStack, String> {
    let install = discovery.get(Game::JediAcademy).ok_or(format!(
        "ja: not found (set {})",
        Game::JediAcademy.env_var()
    ))?;
    stack_from_install(install)
}

/// Jedi Academy's files after pk3 precedence, from an explicit install.
pub fn stack_from_install(install: &Install) -> Result<JaStack, String> {
    let index = DirIndex::of_install(install).map_err(|error| error.to_string())?;
    Ok(JaStack::open(&index))
}

/// Jedi Academy's files after pk3 precedence, from a root directory holding
/// `base/` (for synthetic test installs).
pub fn stack_from_root(root: &Path) -> Result<JaStack, String> {
    let index = DirIndex::build(root).map_err(|error| error.to_string())?;
    Ok(JaStack::open(&index))
}

pub struct Files<'a> {
    stack: &'a JaStack,
    all: BTreeMap<&'a str, JaResolved>,
    /// Where large archive entries are kept unpacked, when it opens.
    store: Option<Store>,
    shaders: OnceLock<BTreeMap<String, ShaderLook>>,
}

/// What a model surface's shader gives its look: the texture of its
/// surface's own stage (`picture_stage`; an animated map's first frame),
/// whether it is drawn from both sides (`cull none`, `disable` or
/// `twosided`; `cull back`, which draws only the back, is drawn from both
/// sides too), and whether that stage clamps its texture (`clampmap`,
/// `clampAnimMap`), adds its colour (`blendFunc GL_ONE GL_ONE`), or is
/// drawn over an earlier stage by its alpha (`opaque`).
#[derive(Clone, Debug, PartialEq)]
struct ShaderLook {
    texture: String,
    two_sided: bool,
    clamp: bool,
    additive: bool,
    /// The stage is blended by its alpha over an earlier one, such as a
    /// reflection of the room (`tcGen environment`). Its alpha says how
    /// much of the reflection shows, not where the surface has holes, so
    /// the surface is drawn opaque.
    opaque: bool,
    anim: Option<AnimMap>,
    /// The texture of the shader's second stage, when that stage has a
    /// `map` or `clampmap` that names a file. The saber trail's core is
    /// drawn with it (`second_stage`).
    second: Option<String>,
}

/// Added to a shader's name to ask for the texture of its second stage.
const SECOND_STAGE: &str = "#2";

/// The name that asks for the texture of `shader`'s second stage.
pub fn second_stage(shader: &str) -> String {
    format!("{shader}{SECOND_STAGE}")
}

/// A shader's texture that is one colour (`$whiteimage` with
/// `rgbGen const ( R G B )`): this, then the three numbers from 0 to 1.
const COLOUR: &str = "$colour ";

/// One stage of a shader as `picture_stage` weighs it.
struct Stage {
    /// The file, whether it clamps, and its frames when it is animated.
    picture: (String, bool, Option<AnimMap>),
    /// A reflection (`tcGen environment`).
    environment: bool,
    /// A stage laid over the surface: a detail map or a glow.
    extra: bool,
    blend: Option<(String, String)>,
}

/// A `blendFunc` line's two factors (lower-case), with `add`, `blend` and
/// `filter` spelt out as the factors they stand for.
fn blend_of(line: &[String]) -> Option<(String, String)> {
    let words: Vec<String> = line
        .get(1..)?
        .iter()
        .map(|w| w.to_ascii_lowercase())
        .collect();
    match words.as_slice() {
        [one] if one == "add" => Some(("gl_one".into(), "gl_one".into())),
        [one] if one == "blend" => Some(("gl_src_alpha".into(), "gl_one_minus_src_alpha".into())),
        [one] if one == "filter" => Some(("gl_dst_color".into(), "gl_zero".into())),
        [src, dst, ..] => Some((src.clone(), dst.clone())),
        _ => None,
    }
}

/// The look of `shader`, from the stage that shows its surface's own
/// picture. That is its first stage with a picture that is not a
/// reflection (`tcGen environment`), a detail map, a glow, or a colour
/// added on top (`blendFunc GL_ONE GL_ONE`); else its first stage with a
/// picture. Many of Hoth's walls start with a reflection
/// (`textures/common/environ1`), and showed it in place of the wall.
/// `$lightmap` is never a picture. `$whiteimage` with a constant colour
/// is that colour (`COLOUR`). `None` for a shader with no picture.
fn picture_stage(shader: &fmt_ja::shader::Shader) -> Option<ShaderLook> {
    let mut stages = Vec::new();
    for stage in &shader.stages {
        let (mut picture, mut white, mut colour) = (None, false, None);
        let (mut environment, mut extra, mut blend) = (false, false, None);
        for line in stage {
            let Some(keyword) = line.first().map(|word| word.to_ascii_lowercase()) else {
                continue;
            };
            match keyword.as_str() {
                "map" | "clampmap" => match line.get(1) {
                    Some(path) if path.eq_ignore_ascii_case("$whiteimage") => white = true,
                    Some(path) if !path.starts_with('$') => {
                        picture = Some((fmt_ja::game_path(path), keyword == "clampmap", None));
                    }
                    _ => {}
                },
                "animmap" | "clampanimmap" | "oneshotanimmap" => {
                    let Some(fps) = line.get(1).and_then(|fps| fps.parse::<f32>().ok()) else {
                        continue;
                    };
                    let frames: Vec<String> = (line.iter().skip(2))
                        .take(MAX_ANIM_FRAMES)
                        .map(|path| fmt_ja::game_path(path))
                        .collect();
                    if let Some(first) = frames.first().cloned() {
                        let anim = AnimMap {
                            fps,
                            once: keyword == "oneshotanimmap",
                            frames,
                        };
                        picture = Some((first, keyword == "clampanimmap", Some(anim)));
                    }
                }
                "tcgen" => {
                    environment |= line
                        .get(1)
                        .is_some_and(|how| how.eq_ignore_ascii_case("environment"));
                }
                "detail" | "glow" => extra = true,
                "blendfunc" => blend = blend_of(line),
                "rgbgen"
                    if line
                        .get(1)
                        .is_some_and(|how| how.eq_ignore_ascii_case("const")) =>
                {
                    let parts: Vec<f32> = (line.iter().skip(2))
                        .flat_map(|word| word.split(['(', ')']))
                        .filter_map(|part| part.trim().parse::<f32>().ok())
                        .collect();
                    if let [red, green, blue, ..] = parts[..] {
                        colour = Some([red, green, blue]);
                    }
                }
                _ => {}
            }
        }
        if picture.is_none()
            && white
            && let Some([red, green, blue]) = colour
        {
            picture = Some((format!("{COLOUR}{red} {green} {blue}"), false, None));
        }
        if let Some(picture) = picture {
            stages.push(Stage {
                picture,
                environment,
                extra,
                blend,
            });
        }
    }
    let adds = |blend: &Option<(String, String)>| {
        blend
            .as_ref()
            .is_some_and(|(source, target)| source == "gl_one" && target == "gl_one")
    };
    let index = (stages.iter())
        .position(|stage| !stage.environment && !stage.extra && !adds(&stage.blend))
        .or_else(|| (!stages.is_empty()).then_some(0))?;
    let chosen = stages.swap_remove(index);
    let by_alpha = (chosen.blend.as_ref()).is_some_and(|(source, _)| source == "gl_src_alpha");
    let two_sided = shader.directives.iter().any(|line| {
        line.first()
            .is_some_and(|word| word.eq_ignore_ascii_case("cull"))
            && line.get(1).is_some_and(|how| {
                [
                    "none",
                    "disable",
                    "twosided",
                    "back",
                    "backside",
                    "backsided",
                ]
                .iter()
                .any(|word| how.eq_ignore_ascii_case(word))
            })
    });
    // The texture of the shader's second stage, which the saber trail's
    // core is drawn with (`second_stage`).
    let second = shader.stages.get(1).and_then(|stage| {
        stage.iter().find_map(|line| {
            let keyword = line.first()?.to_ascii_lowercase();
            if keyword != "map" && keyword != "clampmap" {
                return None;
            }
            let path = line.get(1).filter(|path| !path.starts_with('$'))?;
            Some(fmt_ja::game_path(path))
        })
    });
    let (texture, clamp, anim) = chosen.picture;
    Some(ShaderLook {
        texture,
        two_sided,
        clamp,
        additive: adds(&chosen.blend),
        opaque: index > 0 && by_alpha,
        anim,
        second,
    })
}

/// A shader's look by the name a surface gives it. A model's surface may
/// name its shader with the picture's extension
/// (`textures/hoth/h_outground_3_b.tga`), and Jedi Academy finds the
/// shader without it, as it is named in its file.
fn look_of<'s>(shaders: &'s BTreeMap<String, ShaderLook>, name: &str) -> Option<&'s ShaderLook> {
    shaders.get(name).or_else(|| {
        let (stem, extension) = name.rsplit_once('.')?;
        (!extension.contains('/')).then(|| shaders.get(stem))?
    })
}

/// The shaders among `names` whose own stage adds its colour to what lies
/// behind it (`blendFunc GL_ONE GL_ONE`, `picture_stage`).
pub fn additive_shaders(files: &Files, names: &[String]) -> BTreeSet<String> {
    let shaders = shader_textures(files);
    (names.iter())
        .filter(|name| look_of(shaders, name).is_some_and(|look| look.additive))
        .cloned()
        .collect()
}

/// A stage's animated map (`animMap`, `clampAnimMap`, `oneShotAnimMap`):
/// its frames a second, whether it plays once, and its frames' files (at
/// most eight, as JA's shader parser keeps).
#[derive(Clone, Debug, PartialEq)]
struct AnimMap {
    fps: f32,
    once: bool,
    frames: Vec<String>,
}

/// The most frames JA's shaders keep for an animated map.
const MAX_ANIM_FRAMES: usize = 8;

/// Compressed entries this large and larger are read from the store
/// unpacked (`docs/IMPORT.md`, the JA pack): the skeleton's animations
/// (`_humanoid.gla`, 11.8 MB) took tens of milliseconds to inflate, and
/// hundreds on a busy machine, each time a run read them.
const UNPACKED_FROM: u32 = 1 << 20;

const UNPACKED: &str = "import/ja/unpacked";

impl<'a> Files<'a> {
    /// Every folder's files: `base/`'s, then a mod folder's over them.
    pub fn new(stack: &'a JaStack) -> Files<'a> {
        Files::of(stack, stack.all(), Store::open())
    }

    /// `base/`'s files alone, as JA itself reads them: everything the sim
    /// is built from (the body, its skeleton and `animation.cfg`, the
    /// sabers' blades) and all the view draws but a mod's hilts and
    /// stances, so a mod folder (Movie Duels) changes nothing else.
    pub fn base(stack: &'a JaStack) -> Files<'a> {
        Files::of(stack, stack.base(), Store::open())
    }

    /// Every folder's files, using an explicit store (or none) for shader and
    /// large-entry caches.
    pub fn with_store(stack: &'a JaStack, store: Option<Store>) -> Files<'a> {
        Files::of(stack, stack.all(), store)
    }

    fn of(
        stack: &'a JaStack,
        all: BTreeMap<&'a str, JaResolved>,
        store: Option<Store>,
    ) -> Files<'a> {
        Files {
            stack,
            all,
            store,
            shaders: OnceLock::new(),
        }
    }

    /// Whether `name` (a `.sab` block's) is among these files' sabers.
    pub fn has_saber(&self, name: &str) -> bool {
        self.all
            .keys()
            .filter(|path| path.starts_with("ext_data/sabers/") && path.ends_with(".sab"))
            .any(|path| {
                self.read(path)
                    .is_some_and(|bytes| asset_ja::saber(&bytes, name).is_some())
            })
    }

    /// Whether `name` (normalized with `fmt_ja::game_path`) is present in
    /// these files.
    pub fn contains(&self, name: &str) -> bool {
        let name = fmt_ja::game_path(name);
        self.all.contains_key(name.as_str())
    }

    /// Every file's name, as kept (lower case).
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.all.keys().copied()
    }

    pub fn read(&self, name: &str) -> Option<Vec<u8>> {
        let name = fmt_ja::game_path(name);
        let found = self.all.get(name.as_str())?;
        if let (Some(store), JaSource::Pk3 { pk3, entry }) = (&self.store, found.source) {
            let pak = &self.stack.pk3s[pk3];
            let entry = &pak.entries[entry];
            if entry.method != 0 && entry.size >= UNPACKED_FROM {
                return unpacked(store, pak, entry);
            }
        }
        self.stack.read(&name, found.source).ok()
    }

    pub fn store(&self) -> Option<&Store> {
        self.store.as_ref()
    }

    /// What a file holds, cheaply, for keys: an archive entry's CRC and
    /// sizes, a loose file's size and time.
    pub fn identity(&self, name: &str) -> Vec<u8> {
        let Some(found) = self.all.get(name) else {
            return Vec::new();
        };
        match found.source {
            JaSource::Pk3 { pk3, entry } => {
                let entry = &self.stack.pk3s[pk3].entries[entry];
                [entry.crc, entry.size, entry.compressed]
                    .iter()
                    .flat_map(|value| value.to_le_bytes())
                    .collect()
            }
            JaSource::Loose { folder } => {
                let meta = self
                    .stack
                    .loose_path(name, folder)
                    .and_then(|path| std::fs::metadata(path).ok());
                let modified = meta
                    .as_ref()
                    .and_then(|meta| meta.modified().ok())
                    .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
                    .map_or(0, |since| since.as_nanos());
                let mut out = meta.map_or(0, |meta| meta.len()).to_le_bytes().to_vec();
                out.extend(modified.to_le_bytes());
                out
            }
        }
    }

    /// Exact identities of every named file in order, for cache keys:
    /// missing files encode tag `0`; PK3 entries encode tag `1` plus the
    /// archive's lowercased name, length, mtime (queried once per archive)
    /// and the entry's CRC, uncompressed size and compressed size; loose
    /// files encode tag `2` plus their length and mtime.
    pub fn file_identities(&self, names: &[String]) -> Vec<u8> {
        let mut pk3_mtimes: std::collections::HashMap<usize, u128> =
            std::collections::HashMap::new();
        let mut out = Vec::new();
        for name in names {
            out.extend_from_slice(&(name.len() as u32).to_le_bytes());
            out.extend_from_slice(name.as_bytes());
            let key = fmt_ja::game_path(name);
            match self.all.get(key.as_str()).map(|found| found.source) {
                None => out.push(0),
                Some(JaSource::Pk3 { pk3, entry }) => {
                    let pak = &self.stack.pk3s[pk3];
                    let entry = &pak.entries[entry];
                    let modified = *pk3_mtimes.entry(pk3).or_insert_with(|| {
                        std::fs::metadata(&pak.path)
                            .and_then(|meta| meta.modified())
                            .ok()
                            .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
                            .map_or(0, |since| since.as_nanos())
                    });
                    out.push(1);
                    let pak_name = pak.name.to_ascii_lowercase();
                    out.extend_from_slice(&(pak_name.len() as u32).to_le_bytes());
                    out.extend_from_slice(pak_name.as_bytes());
                    out.extend_from_slice(&pak.len.to_le_bytes());
                    out.extend_from_slice(&modified.to_le_bytes());
                    out.extend_from_slice(&entry.crc.to_le_bytes());
                    out.extend_from_slice(&entry.size.to_le_bytes());
                    out.extend_from_slice(&entry.compressed.to_le_bytes());
                }
                Some(JaSource::Loose { folder }) => {
                    let meta = self
                        .stack
                        .loose_path(&key, folder)
                        .and_then(|path| std::fs::metadata(path).ok());
                    let modified = meta
                        .as_ref()
                        .and_then(|meta| meta.modified().ok())
                        .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
                        .map_or(0, |since| since.as_nanos());
                    out.push(2);
                    out.extend_from_slice(&meta.map_or(0, |meta| meta.len()).to_le_bytes());
                    out.extend_from_slice(&modified.to_le_bytes());
                }
            }
        }
        out
    }
}

/// `entry` of `pak` from the store, else inflated (and kept). Keyed by the
/// archive's name, length and time and the entry's name, sizes and CRC:
/// an archive that changes reads its entries again.
fn unpacked(store: &Store, pak: &Pk3File, entry: &Pk3Entry) -> Option<Vec<u8>> {
    let modified = std::fs::metadata(&pak.path)
        .and_then(|meta| meta.modified())
        .ok()
        .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |since| since.as_nanos());
    let key = Key::of(
        "ja-unpacked-v1",
        &[
            pak.name.to_ascii_lowercase().as_bytes(),
            &pak.len.to_le_bytes(),
            &modified.to_le_bytes(),
            entry.name.as_bytes(),
            &entry.crc.to_le_bytes(),
            &entry.size.to_le_bytes(),
            &entry.compressed.to_le_bytes(),
        ],
    );
    if let Some(bytes) = store
        .get(UNPACKED, &key)
        .filter(|bytes| bytes.len() == entry.size as usize)
    {
        return Some(bytes);
    }
    let bytes = pak.read(entry).ok()?;
    let _ = store.put(UNPACKED, &key, &bytes);
    Some(bytes)
}

/// Shader name → its look (`ShaderLook`; a texture is a stage's file, not
/// `$lightmap` or `$whiteimage`): read once a run, and kept in the
/// store, keyed by every shader file's name and contents' CRC and size and
/// this code (`KJK_JA_SHADERS`), as reading them all took tens of
/// milliseconds.
fn shader_textures<'f>(files: &'f Files) -> &'f BTreeMap<String, ShaderLook> {
    files.shaders.get_or_init(|| {
        let names: Vec<&str> = files
            .all
            .keys()
            .copied()
            .filter(|name| name.starts_with("shaders/") && name.ends_with(".shader"))
            .collect();
        let Some(store) = &files.store else {
            return read_shader_textures(files, &names);
        };
        let mut identity = Vec::new();
        for name in &names {
            identity.extend(name.as_bytes());
            identity.push(0);
            identity.extend(files.identity(name));
        }
        let key = Key::of(
            &format!("ja-shader-textures/{}", env!("KJK_JA_SHADERS")),
            &[&identity],
        );
        let kind = "import/ja/shader-textures";
        if let Some(map) = store.get(kind, &key).and_then(|bytes| {
            let text = String::from_utf8(bytes).ok()?;
            text.lines()
                .map(|line| {
                    let (shader, texture, sides, flags, second, anim) =
                        match line.split('\t').collect::<Vec<_>>()[..] {
                            [shader, texture, sides, flags, second] => {
                                (shader, texture, sides, flags, second, None)
                            }
                            [shader, texture, sides, flags, second, fps, once, frames] => (
                                shader,
                                texture,
                                sides,
                                flags,
                                second,
                                Some(AnimMap {
                                    fps: fps.parse().ok()?,
                                    once: once == "1",
                                    frames: frames.split('|').map(str::to_string).collect(),
                                }),
                            ),
                            _ => return None,
                        };
                    Some((
                        shader.to_string(),
                        ShaderLook {
                            texture: texture.to_string(),
                            two_sided: sides == "2",
                            clamp: flags.contains('c'),
                            additive: flags.contains('a'),
                            opaque: flags.contains('o'),
                            anim,
                            second: Some(second.to_string()).filter(|second| !second.is_empty()),
                        },
                    ))
                })
                .collect::<Option<BTreeMap<_, _>>>()
        }) {
            return map;
        }
        let map = read_shader_textures(files, &names);
        let text: String = map
            .iter()
            .map(|(shader, look)| {
                let sides = if look.two_sided { 2 } else { 1 };
                let anim = look.anim.as_ref().map_or(String::new(), |anim| {
                    format!(
                        "\t{}\t{}\t{}",
                        anim.fps,
                        u8::from(anim.once),
                        anim.frames.join("|")
                    )
                });
                // The look's switches as letters: clamps, adds, opaque.
                let flags: String = [(look.clamp, 'c'), (look.additive, 'a'), (look.opaque, 'o')]
                    .into_iter()
                    .map(|(on, letter)| if on { letter } else { '-' })
                    .collect();
                let second = look.second.as_deref().unwrap_or("");
                format!(
                    "{shader}\t{}\t{sides}\t{flags}\t{second}{anim}\n",
                    look.texture
                )
            })
            .collect();
        let _ = store.put(kind, &key, text.as_bytes());
        map
    })
}

fn read_shader_textures(files: &Files, names: &[&str]) -> BTreeMap<String, ShaderLook> {
    let mut out = BTreeMap::new();
    for name in names {
        let Some(bytes) = files.read(name) else {
            continue;
        };
        let Ok(parsed) = fmt_ja::shader::parse(&bytes) else {
            continue;
        };
        for shader in parsed.shaders {
            if let Some(look) = picture_stage(&shader) {
                out.entry(shader.name).or_insert(look);
            }
        }
    }
    out
}

/// The `blendFunc` of the first stage that has one, for each named shader
/// (lower-case), as its two factors (lower-case); `add` and `blend` spelt
/// out as the factors they stand for.
pub fn blend_funcs(files: &Files, names: &[String]) -> BTreeMap<String, (String, String)> {
    let mut out = BTreeMap::new();
    let shader_files: Vec<&str> = files
        .all
        .keys()
        .copied()
        .filter(|name| name.starts_with("shaders/") && name.ends_with(".shader"))
        .collect();
    for file in shader_files {
        let Some(bytes) = files.read(file) else {
            continue;
        };
        let Ok(parsed) = fmt_ja::shader::parse(&bytes) else {
            continue;
        };
        for shader in parsed.shaders {
            if !names.contains(&shader.name) || out.contains_key(&shader.name) {
                continue;
            }
            let func = shader.stages.iter().flatten().find_map(|line| {
                let keyword = line.first()?.to_ascii_lowercase();
                if keyword != "blendfunc" {
                    return None;
                }
                blend_of(line)
            });
            if let Some(func) = func {
                out.insert(shader.name, func);
            }
        }
    }
    out
}

/// A texture by path, trying the name as given and then `.tga`, `.jpg` and
/// `.png` in place of its extension (the engine's image loader looks for
/// the name without extension). TGA has no signature to guess it by, so
/// it is decoded by its extension.
pub fn texture(files: &Files, path: &str) -> Option<TextureIr> {
    let stem = path.rsplit_once('.').map_or(path, |(stem, _)| stem);
    let (found, bytes) = [path.to_string()]
        .into_iter()
        .chain(["tga", "jpg", "png"].map(|ext| format!("{stem}.{ext}")))
        .find_map(|candidate| files.read(&candidate).map(|bytes| (candidate, bytes)))?;
    let decoded = if found.to_ascii_lowercase().ends_with(".tga") {
        image::load_from_memory_with_format(&bytes, image::ImageFormat::Tga).ok()?
    } else {
        image::load_from_memory(&bytes).ok()?
    };
    let alpha = decoded.color().has_alpha();
    let rgba = decoded.to_rgba8();
    Some(TextureIr {
        width: rgba.width(),
        height: rgba.height(),
        encoding: Encoding::Rgba8,
        mips: vec![rgba.into_raw()],
        cube: false,
        frames: 1,
        facts: TextureFacts {
            alpha,
            ..TextureFacts::default()
        },
        faces: Vec::new(),
        frame_mips: Vec::new(),
    })
}

/// A texture of one texel of the colour `colour` (`COLOUR`'s three
/// numbers from 0 to 1).
fn one_colour(colour: &str) -> Option<TextureIr> {
    let parts: Vec<f32> = (colour.split_whitespace())
        .filter_map(|part| part.parse().ok())
        .collect();
    let [red, green, blue] = parts[..] else {
        return None;
    };
    let byte = |part: f32| (part.clamp(0.0, 1.0) * 255.0).round() as u8;
    Some(TextureIr {
        width: 1,
        height: 1,
        encoding: Encoding::Rgba8,
        mips: vec![vec![byte(red), byte(green), byte(blue), 255]],
        cube: false,
        frames: 1,
        facts: TextureFacts::default(),
        faces: Vec::new(),
        frame_mips: Vec::new(),
    })
}

/// An animated map's frames decoded and stacked top to bottom, each at the
/// first's size (`FrameStrip`); a frame that does not load is left out.
fn frame_strip(files: &Files, anim: &AnimMap) -> Option<TextureIr> {
    let frames: Vec<TextureIr> = anim
        .frames
        .iter()
        .filter_map(|frame| texture(files, frame))
        .collect();
    let first = frames.first()?;
    let (width, height) = (first.width, first.height);
    let mut rgba = Vec::with_capacity(frames.len() * (width * height * 4) as usize);
    for frame in &frames {
        let image = image::RgbaImage::from_raw(frame.width, frame.height, frame.mips[0].clone())?;
        let sized = if (frame.width, frame.height) == (width, height) {
            image
        } else {
            image::imageops::resize(&image, width, height, image::imageops::FilterType::Triangle)
        };
        rgba.extend(sized.into_raw());
    }
    Some(TextureIr {
        height: height * frames.len() as u32,
        mips: vec![rgba],
        facts: TextureFacts {
            alpha: frames.iter().any(|frame| frame.facts.alpha),
            strip: Some(FrameStrip {
                frames: frames.len() as u32,
                fps: anim.fps,
                once: anim.once,
            }),
            ..TextureFacts::default()
        },
        ..first.clone()
    })
}

/// Shader or texture names decoded through the shaders' first stages.
pub fn textures<'n>(
    files: &Files,
    names: impl IntoIterator<Item = &'n String>,
) -> (BTreeMap<String, TextureIr>, Vec<String>) {
    let shaders = shader_textures(files);
    let mut textures = BTreeMap::new();
    let mut missing = Vec::new();
    for name in names {
        if textures.contains_key(name) || missing.contains(name) {
            continue;
        }
        let second = name.strip_suffix(SECOND_STAGE);
        let look = match second {
            Some(shader) => shaders.get(shader),
            None => look_of(shaders, name),
        };
        let file = match (second, look) {
            (
                Some(_),
                Some(ShaderLook {
                    second: Some(file), ..
                }),
            ) => file.as_str(),
            (Some(_), _) => {
                missing.push(name.clone());
                continue;
            }
            (None, Some(look)) => look.texture.as_str(),
            (None, None) => name.as_str(),
        };
        let decoded = match look
            .filter(|_| second.is_none())
            .and_then(|look| look.anim.as_ref())
        {
            Some(anim) => frame_strip(files, anim),
            None => match file.strip_prefix(COLOUR) {
                Some(colour) => one_colour(colour),
                None => texture(files, file),
            },
        };
        match decoded {
            Some(mut decoded) => {
                decoded.facts.two_sided = look.is_some_and(|look| look.two_sided);
                decoded.facts.clamp = look.is_some_and(|look| look.clamp) || second.is_some();
                if second.is_none() && look.is_some_and(|look| look.opaque) {
                    decoded.facts.alpha = false;
                }
                textures.insert(name.clone(), decoded);
            }
            None => missing.push(name.clone()),
        }
    }
    (textures, missing)
}

/// The path of a level in Jedi Academy's archives: `t1_sour`,
/// `maps/t1_sour` and `maps/t1_sour.bsp` all name `maps/t1_sour.bsp`, and
/// `mp/ffa3` names `maps/mp/ffa3.bsp`.
pub fn level_path(name: &str) -> String {
    let path = fmt_ja::game_path(name);
    let path = if path.starts_with("maps/") {
        path
    } else {
        format!("maps/{path}")
    };
    if path.ends_with(".bsp") {
        path
    } else {
        format!("{path}.bsp")
    }
}

/// The six pictures of the sky shader `shader`, as the scene names
/// textures: the box its `skyParms` names (`env/desert` gives
/// `env/desert_rt` and the others). A shader whose box is `-` draws only
/// clouds, which are not drawn here: its first stage's picture stands on
/// every side instead.
pub fn sky_pictures(files: &Files, shader: &str) -> Option<[String; 6]> {
    let shader_files: Vec<&str> = (files.all.keys().copied())
        .filter(|name| name.starts_with("shaders/") && name.ends_with(".shader"))
        .collect();
    for file in shader_files {
        let Some(parsed) = files
            .read(file)
            .and_then(|bytes| fmt_ja::shader::parse(&bytes).ok())
        else {
            continue;
        };
        let Some(found) = parsed
            .shaders
            .into_iter()
            .find(|found| found.name == shader)
        else {
            continue;
        };
        let word =
            |line: &Vec<String>, at: usize| line.get(at).map(|word| word.to_ascii_lowercase());
        let farbox = (found.directives.iter())
            .find(|line| word(line, 0).as_deref() == Some("skyparms"))
            .and_then(|line| word(line, 1));
        if let Some(farbox) = farbox.filter(|farbox| farbox != "-") {
            let base = fmt_ja::game_path(&farbox);
            return Some(asset_ja::sky::SIDES.map(|side| format!("{base}_{side}")));
        }
        let first = (found.stages.iter().flatten()).find_map(|line| {
            matches!(word(line, 0).as_deref(), Some("map" | "clampmap"))
                .then(|| word(line, 1))
                .flatten()
        })?;
        return Some(std::array::from_fn(|_| fmt_ja::game_path(&first)));
    }
    None
}

/// Every sky box Jedi Academy's shaders name (`skyParms`) whose six
/// pictures the archives hold: the name the pictures share
/// (`textures/skies/hoth`), sorted.
pub fn sky_box_names(files: &Files) -> Vec<String> {
    let mut boxes = BTreeSet::new();
    let shader_files: Vec<&str> = (files.all.keys().copied())
        .filter(|name| name.starts_with("shaders/") && name.ends_with(".shader"))
        .collect();
    for file in shader_files {
        let Some(parsed) = files
            .read(file)
            .and_then(|bytes| fmt_ja::shader::parse(&bytes).ok())
        else {
            continue;
        };
        for shader in parsed.shaders {
            for line in &shader.directives {
                if line
                    .first()
                    .is_some_and(|word| word.eq_ignore_ascii_case("skyparms"))
                    && let Some(farbox) = line.get(1).filter(|farbox| *farbox != "-")
                {
                    boxes.insert(fmt_ja::game_path(farbox));
                }
            }
        }
    }
    let has_picture = |name: &str| {
        ["tga", "jpg", "png"].iter().any(|extension| {
            files
                .all
                .contains_key(format!("{name}.{extension}").as_str())
        })
    };
    (boxes.into_iter())
        .filter(|farbox| {
            (asset_ja::sky::SIDES.iter()).all(|side| has_picture(&format!("{farbox}_{side}")))
        })
        .collect()
}
