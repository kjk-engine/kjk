//! Loads a Jedi Academy Ghoul2 model for the viewer (`kjk view ja <path>`):
//! the GLM, the GLA its header names, the `model_default.skin` beside it,
//! each surface's shader resolved to its first `map` stage, and the
//! textures decoded. Optionally `animation.cfg` sequences to loop.

use std::collections::BTreeMap;
use std::sync::{Arc, OnceLock};

use asset_odyssey::anim::AnimationIr;
use asset_odyssey::model::ModelIr;
use asset_odyssey::texture::{Encoding, FrameStrip, TextureFacts, TextureIr};
use fmt_ja::animation_cfg::AnimationConfig;
use fmt_ja::ghoul2::{Gla, Glm};
use fmt_ja::pk3::Pk3Entry;
use store::{Key, Store};
use vfs::ja::{JaResolved, JaSource, JaStack, Pk3File};
use vfs::{DirIndex, Discovery, Game};

use crate::viewer::{BladeSpec, EffectBlend, LoadedScene, Placed, SaberColor};

/// JA's files after pk3 precedence.
pub fn stack(discovery: &Discovery) -> Result<JaStack, String> {
    let install = discovery.get(Game::JediAcademy).ok_or(format!(
        "ja: not found (set {})",
        Game::JediAcademy.env_var()
    ))?;
    let index = DirIndex::of_install(install).map_err(|error| error.to_string())?;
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
pub(crate) fn second_stage(shader: &str) -> String {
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
pub(crate) fn additive_shaders(
    files: &Files,
    names: &[String],
) -> std::collections::BTreeSet<String> {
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
        Files::of(stack, stack.all())
    }

    /// `base/`'s files alone, as JA itself reads them: everything the sim
    /// is built from (the body, its skeleton and `animation.cfg`, the
    /// sabers' blades) and all the view draws but a mod's hilts and
    /// stances, so a mod folder (Movie Duels) changes nothing else.
    pub fn base(stack: &'a JaStack) -> Files<'a> {
        Files::of(stack, stack.base())
    }

    fn of(stack: &'a JaStack, all: BTreeMap<&'a str, JaResolved>) -> Files<'a> {
        Files {
            stack,
            all,
            store: Store::open(),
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
}

impl Files<'_> {
    pub(crate) fn store(&self) -> Option<&Store> {
        self.store.as_ref()
    }

    /// What a file holds, cheaply, for keys: an archive entry's CRC and
    /// sizes, a loose file's size and time.
    pub(crate) fn identity(&self, name: &str) -> Vec<u8> {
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
    pub(crate) fn file_identities(&self, names: &[String]) -> Vec<u8> {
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
                    "{shader}	{}	{sides}	{flags}	{second}{anim}
",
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
pub(crate) fn blend_funcs(files: &Files, names: &[String]) -> BTreeMap<String, (String, String)> {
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

/// How each effect shader (lower-case) blends: additive or by alpha, from
/// its first stage's `blendFunc`; anything else is drawn additive, with a
/// note.
pub(crate) fn effect_blends(
    files: &Files,
    names: Vec<String>,
    notes: &mut Vec<String>,
) -> BTreeMap<String, EffectBlend> {
    let funcs = blend_funcs(files, &names);
    names
        .into_iter()
        .map(|name| {
            let blend = match funcs.get(&name).map(|(s, d)| (s.as_str(), d.as_str())) {
                Some(("gl_one", "gl_one")) => EffectBlend::Add,
                Some(("gl_src_alpha", "gl_one_minus_src_alpha")) => EffectBlend::Alpha,
                Some(("gl_dst_color", "gl_src_color")) => EffectBlend::Modulate,
                other => {
                    notes.push(format!("{name}: blend {other:?} drawn as GL_ONE GL_ONE"));
                    EffectBlend::Add
                }
            };
            (name, blend)
        })
        .collect()
}

/// An effect file (`effects/….efx`) as templates; what it asks for that
/// is not supported, or its absence, goes to the notes.
pub(crate) fn effect_file(
    files: &Files,
    path: &str,
    notes: &mut Vec<String>,
) -> asset_ja::fx::Effect {
    let parsed = files
        .read(path)
        .ok_or(format!("{path}: not found"))
        .and_then(|bytes| fmt_ja::efx::parse(&bytes).map_err(|e| format!("{path}: {e}")));
    match parsed {
        Ok(group) => {
            let effect = asset_ja::fx::effect(&group);
            if !effect.unsupported.is_empty() {
                notes.push(format!(
                    "{path}: not supported: {}",
                    effect.unsupported.join(", ")
                ));
            }
            effect
        }
        Err(error) => {
            notes.push(error);
            asset_ja::fx::Effect::default()
        }
    }
}

/// A texture by path, trying the name as given and then `.tga`, `.jpg` and
/// `.png` in place of its extension (the engine's image loader looks for
/// the name without extension). TGA has no signature to guess it by, so
/// it is decoded by its extension.
fn texture(files: &Files, path: &str) -> Option<TextureIr> {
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

/// A GLM, the GLA its header names, and the GLA's path.
pub fn glm_and_gla(files: &Files, path: &str) -> Result<(Glm, Gla, String), String> {
    let path = fmt_ja::game_path(path);
    let glm_bytes = files.read(&path).ok_or(format!("{path}: not found"))?;
    let glm = Glm::parse(&glm_bytes).map_err(|error| format!("{path}: {error:?}"))?;
    let gla_path = format!("{}.gla", fmt_ja::game_path(&glm.animation));
    let gla_bytes = files
        .read(&gla_path)
        .ok_or(format!("{gla_path}: not found"))?;
    let gla = Gla::parse(&gla_bytes).map_err(|error| format!("{gla_path}: {error:?}"))?;
    Ok((glm, gla, gla_path))
}

/// The `animation.cfg` beside a GLA.
pub fn animation_cfg(files: &Files, gla_path: &str) -> Result<AnimationConfig, String> {
    let cfg_path = format!(
        "{}/animation.cfg",
        gla_path.rsplit_once('/').map_or("", |(folder, _)| folder)
    );
    files
        .read(&cfg_path)
        .map(|bytes| AnimationConfig::parse(&bytes))
        .ok_or(format!("{cfg_path}: not found"))
}

/// `animation.cfg` sequences beside a GLA, comma-separated, each optionally
/// `NAME:blend_ms`, played one after another (`asset_ja::chain`) and baked
/// every 5 ms through the Ghoul2 player.
pub(crate) fn sequences(
    files: &Files,
    gla: &Gla,
    gla_path: &str,
    wanted: &str,
) -> Result<AnimationIr, String> {
    Ok(sequences_cued(files, gla, gla_path, wanted, false)?.0)
}

/// `sequences`, with when each one starts: (ms, animation name). With
/// `quirks`, the player reproduces its reference quirks
/// (`asset_ja::g2::Player::quirks`) and deaths start unblended
/// (`asset_ja::blend_ms`).
pub(crate) fn sequences_cued(
    files: &Files,
    gla: &Gla,
    gla_path: &str,
    wanted: &str,
    quirks: bool,
) -> Result<(AnimationIr, Vec<(f32, String)>), String> {
    let cfg = animation_cfg(files, gla_path)?;
    let entries: Vec<&str> = wanted.split(',').map(str::trim).collect();
    let moves: Vec<(&fmt_ja::animation_cfg::Sequence, f32)> = entries
        .iter()
        .enumerate()
        .map(|(i, entry)| {
            let before = i
                .checked_sub(1)
                .map(|j| entries[j].split(':').next().unwrap_or(entries[j]));
            let (name, blend) = match entry.split_once(':') {
                Some((name, blend)) => (
                    name,
                    blend
                        .parse::<f32>()
                        .map_err(|_| format!("{entry}: blend is not a number"))?,
                ),
                None => (*entry, asset_ja::blend_ms(before, entry, quirks)),
            };
            let sequence = cfg
                .sequences
                .iter()
                .find(|s| s.name.eq_ignore_ascii_case(name))
                .ok_or(format!("{name}: not in animation.cfg"))?;
            Ok((sequence, blend))
        })
        .collect::<Result<_, String>>()?;
    let (cues, length) =
        asset_ja::chain(gla, &moves).ok_or(format!("{wanted}: frames past the GLA"))?;
    let started = cues
        .iter()
        .map(|cue| (cue.at_ms, cue.sequence.name.clone()))
        .collect();
    let mut player = asset_ja::g2::Player::new(gla);
    player.quirks = quirks;
    Ok((
        asset_ja::g2::bake_with(player, &cues, length, 5.0, wanted),
        started,
    ))
}

pub(crate) fn skin_beside(files: &Files, model: &str) -> BTreeMap<String, String> {
    let folder = model.rsplit_once('/').map_or("", |(folder, _)| folder);
    files
        .read(&format!("{folder}/model_default.skin"))
        .map(|bytes| asset_ja::parse_skin(&bytes))
        .unwrap_or_else(BTreeMap::new)
}

pub fn load(
    discovery: &Discovery,
    path: &str,
    sequence: Option<&str>,
    saber: Option<&str>,
) -> Result<LoadedScene, String> {
    let stack = stack(discovery)?;
    let files = Files::new(&stack);
    let (glm, gla, gla_path) = glm_and_gla(&files, path)?;
    let path = fmt_ja::game_path(path);
    let mut ir = asset_ja::model(&glm, &gla, &skin_beside(&files, &path));
    let clip = match sequence {
        None => None,
        Some(wanted) => Some(Arc::new(sequences(&files, &gla, &gla_path, wanted)?)),
    };
    if let Some(clip) = &clip {
        ir.animations.push((**clip).clone());
    }

    // An animated model stands on the floor above its origin.
    let floor = if clip.is_some() {
        asset_ja::ORIGIN_HEIGHT
    } else {
        0.0
    };
    let mut models = vec![Placed {
        ir,
        offset: [0.0, 0.0, floor],
        facing: 0.0,
        is_static: false,
        attach: None,
        hook: None,
        hook_local: None,
        clip,
        envmap: None,
        room_glow: false,
    }];
    let mut blades = Vec::new();
    let mut notes = Vec::new();
    if let Some(name) = saber {
        let (hilt, hilt_blades, note) = hilt(&files, name)?;
        let hand = asset_ja::bolt(&glm, "*r_hand").ok_or("*r_hand: no such tag")?;
        notes.push(format!(
            "{note}; *r_hand on bone {} (rigid {})",
            hand.bone, hand.rigid
        ));
        models.push(Placed {
            ir: hilt,
            offset: [0.0; 3],
            facing: 0.0,
            is_static: false,
            attach: None,
            hook: Some((0, hand.bone + 1)),
            hook_local: Some(hand.matrix),
            clip: None,
            envmap: None,
            room_glow: false,
        });
        let model = models.len() - 1;
        blades.extend(hilt_blades.into_iter().map(|b| BladeSpec { model, ..b }));
    }
    let (textures, missing) = textures(&files, &scene_textures(&models, &blades));
    Ok(LoadedScene {
        name: path.clone(),
        models,
        textures,
        missing,
        missing_body_textures: Vec::new(),
        default_envmap: None,
        probes: Default::default(),
        entry: None,
        missing_models: Vec::new(),
        rooms: Vec::new(),
        own_fx: Vec::new(),
        instances: 0,
        creatures: 0,
        creature_refusals: Vec::new(),
        missing_clips: Vec::new(),
        creature_notes: notes,
        weapons: 0,
        ambient: [0.2; 3],
        fog: None,
        cameras: Vec::new(),
        map: None,
        cutscene_models: BTreeMap::new(),
        lit: false,
        blades,
        shown: Vec::new(),
        effects: crate::viewer::Effects::default(),
        doors: Vec::new(),
        instance_models: BTreeMap::new(),
        lamps: Vec::new(),
        creature_views: Vec::new(),
        arms: BTreeMap::new(),
        ..LoadedScene::default()
    })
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

/// A Jedi Academy level for the viewer (`kjk view ja maps/t1_sour.bsp`):
/// its surfaces and its static models as one model, lit by the level's own
/// stored light (`asset_ja::level`), with the camera at the player's start. A shader
/// whose first blend adds its colour to what is behind it (a glow, a
/// light's halo) is drawn additive. The scene's notes say what was drawn
/// and what was left out.
pub fn load_level(discovery: &Discovery, name: &str) -> Result<LoadedScene, String> {
    let parts = level_parts(discovery, name)?;
    let tally = &parts.tally;
    let notes = vec![
        format!(
            "{} triangles in {} meshes, {} lightmaps",
            tally.triangles,
            parts.model.meshes.len(),
            parts.bsp.lightmaps.len(),
        ),
        format!(
            "surfaces: {} with a lightmap in the level, {} with a lightmap kept beside it, {} lit by their vertices, {} curved",
            tally.lightmapped, tally.kept_beside, tally.vertex_lit, tally.patches,
        ),
        format!(
            "static models: {} placed with {} triangles, {} left out",
            tally.static_models, tally.static_triangles, tally.static_missing,
        ),
        format!(
            "left out: {} sky surfaces, {} never drawn, {} of fog, {} flares, {} of a kind not known",
            tally.sky, tally.not_drawn, tally.fog, tally.flares, tally.unknown,
        ),
    ];
    let mut scene = level_scene(
        parts.path,
        parts.model,
        parts.sky,
        parts.doors,
        parts.textures,
        parts.start,
        notes,
    );
    scene.missing = parts.missing;
    Ok(scene)
}

/// The scene of a level: its model, lit by its own stored light through
/// `textures`, its sky's box when it has one, and its doors, the camera at
/// the player's start. Door `n` is the scene's door of object `n`, as a
/// level's module numbers them (`stage::ja_module`), and its model is among
/// the last of the scene's.
pub fn level_scene(
    name: String,
    model: ModelIr,
    sky: Option<ModelIr>,
    doors: Vec<asset_ja::level::DoorModel>,
    textures: BTreeMap<String, TextureIr>,
    start: Option<([f32; 3], [f32; 2])>,
    notes: Vec<String>,
) -> LoadedScene {
    let placed = |ir: ModelIr| Placed {
        ir,
        offset: [0.0; 3],
        facing: 0.0,
        is_static: true,
        attach: None,
        hook: None,
        hook_local: None,
        clip: None,
        envmap: None,
        room_glow: false,
    };
    let mut models: Vec<Placed> = std::iter::once(model).chain(sky).map(placed).collect();
    let first_door = models.len();
    let door_views = (doors.into_iter().enumerate())
        .map(|(number, door)| {
            models.push(placed(door.model));
            crate::viewer::DoorView {
                object: number as u32,
                model: first_door + number,
                opening: [Some(Arc::new(door.opening)), None],
                closing: [Some(Arc::new(door.closing)), None],
                busted: None,
                fx: None,
            }
        })
        .collect::<Vec<_>>();
    LoadedScene {
        name,
        instances: door_views.len(),
        doors: door_views,
        models,
        textures,
        entry: start,
        creature_notes: notes,
        ambient: [0.2; 3],
        lit: false,
        ..LoadedScene::default()
    }
}

/// A level read from Jedi Academy's archives: its file as parsed, the
/// model the scene draws of it, and that model's textures with the level's
/// light atlas among them.
pub struct LevelParts {
    /// The level's path in the archives (`maps/t1_sour.bsp`).
    pub path: String,
    /// The digest of the level's file (`level_edit::ja_rooms::digest`).
    pub digest: String,
    pub bsp: fmt_ja::bsp::Bsp,
    pub model: ModelIr,
    pub textures: BTreeMap<String, TextureIr>,
    /// Shaders the model names whose texture was not found.
    pub missing: Vec<String>,
    /// Where a player starts (metres, at the feet) and the way they face.
    pub start: Option<([f32; 3], [f32; 2])>,
    /// The sky's box (`asset_ja::sky`), when the level's sky shader names
    /// pictures the game's files hold.
    pub sky: Option<ModelIr>,
    /// The level's doors, each a model of its own.
    pub doors: Vec<asset_ja::level::DoorModel>,
    pub tally: asset_ja::level::Tally,
}

/// The six pictures of the sky shader `shader`, as the scene names
/// textures: the box its `skyParms` names (`env/desert` gives
/// `env/desert_rt` and the others). A shader whose box is `-` draws only
/// clouds, which are not drawn here: its first stage's picture stands on
/// every side instead.
fn sky_pictures(files: &Files, shader: &str) -> Option<[String; 6]> {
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
pub(crate) fn sky_box_names(files: &Files) -> Vec<String> {
    let mut boxes = std::collections::BTreeSet::new();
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

/// The level `name` (`level_path`), read and made ready to draw.
pub fn level_parts(discovery: &Discovery, name: &str) -> Result<LevelParts, String> {
    let stack = stack(discovery)?;
    let files = Files::new(&stack);
    let path = level_path(name);
    let bytes = files
        .read(&path)
        .ok_or(format!("{path}: not in Jedi Academy's archives"))?;
    let bsp = fmt_ja::bsp::parse(&bytes).map_err(|error| format!("{path}: {error}"))?;
    let md3 = |model: &str| fmt_ja::md3::parse(&files.read(model)?).ok();
    let level = asset_ja::level::level(&path, &bsp, &md3, &asset_ja::level::Paint::Shaders);

    let names: Vec<String> = (level.model.meshes.iter())
        .chain(level.doors.iter().flat_map(|door| &door.model.meshes))
        .filter_map(|mesh| mesh.texture.clone())
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect();
    let (mut textures, missing) = textures(&files, &names);
    for shader in additive_shaders(&files, &names) {
        if let Some(texture) = textures.get_mut(&shader) {
            texture.facts.blending = asset_odyssey::texture::Blending::Additive;
        }
    }
    textures.insert(asset_ja::level::light_name(&path), level.light);
    let mut missing = missing;
    let pictures = level
        .sky
        .first()
        .and_then(|shader| sky_pictures(&files, shader));
    let sky = pictures.map(|pictures| {
        let (mut loaded, lacking) = self::textures(&files, pictures.iter());
        // Clamped, so no side shows a seam of the side across from it.
        for texture in loaded.values_mut() {
            texture.facts.clamp = true;
        }
        missing.extend(lacking);
        textures.extend(loaded);
        asset_ja::sky::model(&path, pictures, asset_ja::sky::reach(&bsp))
    });
    for page in &level.beside {
        let picture = asset_ja::level::beside_path(&path, *page);
        match texture(&files, &picture) {
            Some(light) => {
                textures.insert(asset_ja::level::beside_name(&path, *page), light);
            }
            None => missing.push(picture),
        }
    }
    Ok(LevelParts {
        path,
        digest: level_edit::ja_rooms::digest(&bytes),
        bsp,
        model: level.model,
        textures,
        missing,
        start: level.start,
        sky,
        doors: level.doors,
        tally: level.tally,
    })
}

/// Every texture the models' meshes and the blades name.
pub(crate) fn scene_textures<'m>(
    models: impl IntoIterator<Item = &'m Placed>,
    blades: &[BladeSpec],
) -> Vec<String> {
    models
        .into_iter()
        .flat_map(|placed| {
            placed
                .ir
                .meshes
                .iter()
                .filter_map(|mesh| mesh.texture.clone())
        })
        .chain(blades.iter().flat_map(|b| {
            [
                b.glow.clone(),
                b.core.clone(),
                b.trail_texture.clone(),
                second_stage(&b.trail_texture),
            ]
        }))
        .collect()
}

/// A saber's `.sab` block (searched in every `ext_data/sabers/*.sab`) and
/// its hilt's GLM.
pub fn saber_and_hilt(files: &Files, name: &str) -> Result<(asset_ja::Saber, Glm), String> {
    let saber = files
        .all
        .keys()
        .filter(|path| path.starts_with("ext_data/sabers/") && path.ends_with(".sab"))
        .find_map(|path| asset_ja::saber(&files.read(path)?, name))
        .ok_or(format!("saber {name}: no .sab block"))?;
    let hilt_bytes = files
        .read(&saber.model)
        .ok_or(format!("{}: not found", saber.model))?;
    let hilt = Glm::parse(&hilt_bytes).map_err(|error| format!("{}: {error:?}", saber.model))?;
    Ok((saber, hilt))
}

/// Where a blade leaves its hilt and which way it runs, from its
/// `*bladeN` bolt: along the bolt's negative X. The axis is single-player's
/// (negative X, noting the GLM exporter turned the tag); multiplayer reads
/// negative Y of a bolt its query has turned a quarter, the same axis (QUIRKS.md Q-0002).
pub(crate) fn blade_axis(bolt: &asset_ja::Bolt) -> ([f32; 3], [f32; 3]) {
    let m = bolt.matrix;
    ([m[0][3], m[1][3], m[2][3]], [-m[0][0], -m[1][0], -m[2][0]])
}

/// A saber from its `.sab` block: the hilt model and its blade from the
/// hilt's `*blade1` bolt (`blade_axis`), blue (the engine's default
/// colour). A saber with more blades has a `*bladeN` bolt for each; those
/// from the first missing tag on are left out, as JA leaves them
/// (`asset_ja::blade_tags`, said so in the note). The blades' `model` is
/// left 0 for the caller to set.
pub(crate) fn hilt(files: &Files, name: &str) -> Result<(ModelIr, Vec<BladeSpec>, String), String> {
    let (saber, hilt) = saber_and_hilt(files, name)?;
    let hilt_gla = if hilt.animation.eq_ignore_ascii_case("*default") {
        asset_ja::default_gla(&hilt.name)
    } else {
        let path = format!("{}.gla", hilt.animation.to_ascii_lowercase());
        Gla::parse(&files.read(&path).ok_or(format!("{path}: not found"))?)
            .map_err(|error| format!("{path}: {error:?}"))?
    };
    let tags = asset_ja::blade_tags(&hilt, saber.lengths.len());
    let blades: Vec<BladeSpec> = tags
        .iter()
        .zip(&saber.lengths)
        .filter_map(|(tag, &length)| {
            let (origin, dir) = blade_axis(&asset_ja::bolt(&hilt, tag)?);
            Some(BladeSpec::new(
                origin,
                dir,
                length,
                saber.radius,
                SaberColor::Blue,
            ))
        })
        .collect();
    // No tag, no blade: the hilt is still held.
    let untagged: Vec<String> = (tags.len() + 1..=saber.lengths.len())
        .map(|n| format!("*blade{n}"))
        .collect();
    let mut note = format!(
        "saber {}: hilt {}, blades {:?}, radius {}, blade axes {:?}",
        saber.name,
        saber.model,
        saber.lengths,
        saber.radius,
        blades.iter().map(|b| b.dir).collect::<Vec<_>>()
    );
    if !untagged.is_empty() {
        note.push_str(&format!(
            ", no blade for the missing {}",
            untagged.join(", ")
        ));
    }
    Ok((
        asset_ja::model(&hilt, &hilt_gla, &skin_beside(files, &saber.model)),
        blades,
        note,
    ))
}
