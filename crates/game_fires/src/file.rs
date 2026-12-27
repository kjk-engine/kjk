//! An area's fires file, `fires/<module>.toml` in a mod, and the volumes
//! it names. The latest mod in the load order that has the file wins.
//!
//! `[[volume]]` is one burning place: `file` names its volume beside the
//! fires file, and the other keys set how it is drawn (`Look`). A volume made
//! for no place of its own also takes `at`, `scale` and `delay`, so many small
//! fires share one file. `[[light]]` is the light a fire throws on what stands
//! round it, or that of a lamp (`Glow::fitted`). `[[embers]]` are glowing
//! specks or soot in the wind, and `[[shimmer]]` is hot air. `[replace]` lists
//! the KOTOR emitters that the fires take the place of: the `room` that holds
//! them and the names of their `nodes`. Places are in the area's space, in
//! metres.
//!
//! A volume holds the frames of a simulation in a box that is turned to the
//! wind: the smoke and the flames, how the gas moves, the light that reaches
//! each place, and which blocks of the box are empty.

use std::collections::BTreeSet;
#[cfg(feature = "disk-shaders")]
use std::path::PathBuf;

use bevy::prelude::*;
use bevy::render::render_resource::TextureFormat;
use kjk_game::look_file::{number, vec3};
use kjk_game::viewer::LoadedScene;
use record::ModSource;
use vfs::kjkm::MAX_ENTRY_UNCOMPRESSED;

const MAGIC: &[u8; 8] = b"KJKVOL04";
const WORDS: usize = 16;
const NUMBERS: usize = 12;

/// The frames of one kind of data, laid side by side in one 3D picture.
#[derive(Clone, Copy, Debug)]
pub struct Sheet {
    /// The whole picture's size.
    pub size: UVec3,
    /// How many frames lie side by side along x.
    pub across: u32,
    pub format: TextureFormat,
}

/// A volume's file as read.
pub struct Volume {
    /// The box's size in cells.
    pub cells: UVec3,
    pub frames: u32,
    /// The box's corner in the area's space, the way its x axis runs and the
    /// size of a cell in metres.
    pub corner: Vec3,
    pub turn: Vec2,
    pub cell: f32,
    pub fps: f32,
    /// The opacity per metre of the thickest smoke.
    pub thick: f32,
    /// The speed that the fullest movement stands for, in metres a second.
    pub fastest: f32,
    /// The smoke and flames, the movement, the light and the full blocks.
    pub sheets: [Sheet; 4],
    pub bytes: Vec<u8>,
}

/// How a volume is drawn.
#[derive(Clone, Copy, Debug)]
pub struct Look {
    /// The share of the light that the smoke throws back.
    pub smoke: Vec3,
    pub sun_gain: f32,
    /// The light that reaches the smoke from the open sky.
    pub sky: Vec3,
    /// The light of the fire on the smoke round it.
    pub glow: Vec3,
    pub flame: f32,
    /// How deep the finer billows cut into the smoke's edge, and their size.
    pub detail: f32,
    pub detail_m: f32,
    pub thicker: f32,
    /// Whether the area's distance fog lies over it. KOTOR's own smoke takes
    /// none, and neither do models whose header does not ask for it.
    pub fogged: bool,
}

/// A light that a fire throws.
#[derive(Clone, Debug)]
pub struct Glow {
    pub at: Vec3,
    pub reach: f32,
    pub colour: Vec3,
    pub strength: f32,
    /// How much it flickers.
    pub waver: f32,
    /// Where the fitted lights are drawn, it is one of them
    /// (`fitted_lights::live_lamps`). It then takes far less of the graphics
    /// card's time than a light of a fight, which every other one is.
    pub fitted: bool,
}

/// One burning place: a volume, where it stands and how it is drawn.
#[derive(Clone, Copy, Debug)]
pub struct Place {
    /// Which of the area's volumes it plays.
    pub volume: usize,
    pub at: Vec3,
    pub scale: f32,
    /// How many seconds it runs ahead of the others, so that no two fires of
    /// one file move alike.
    pub delay: f32,
    pub look: Look,
}

/// Specks that the hot air carries off.
#[derive(Clone, Debug)]
pub struct Embers {
    pub at: Vec3,
    pub radius: f32,
    pub count: u32,
    pub life: f32,
    pub rise: f32,
    /// How far they swirl off their way (metres).
    pub spread: f32,
    pub size: f32,
    pub colour: Vec3,
    pub opacity: f32,
}

/// Hot air over a fire, from `at` upward (metres).
#[derive(Clone, Copy, Debug)]
pub struct Shimmer {
    pub at: Vec3,
    pub width: f32,
    pub height: f32,
}

/// An area's fires.
pub struct AreaFires {
    /// The fires file they were read from, when it is a file of its own and
    /// not one of a packed mod.
    #[cfg(feature = "disk-shaders")]
    pub path: Option<PathBuf>,
    /// The names of the volumes' files, in the order of `volumes`.
    #[cfg(feature = "disk-shaders")]
    pub names: Vec<String>,
    pub volumes: Vec<Volume>,
    pub places: Vec<Place>,
    pub embers: Vec<Embers>,
    pub shimmers: Vec<Shimmer>,
    pub glows: Vec<Glow>,
    /// The emitters they take the place of, by model and node.
    pub replaced: BTreeSet<(usize, String)>,
}

pub fn read(scene: &LoadedScene) -> Option<AreaFires> {
    let file = scene.area_data.fires_file()?;
    match parse(&file.source, &file.path, scene) {
        Ok(fires) => Some(fires),
        Err(why) => {
            warn!("fires {}: {why}", file.label());
            None
        }
    }
}

/// A file has a packed mod's limit in a mod folder too, so that a mod which
/// works as a folder can be packed.
const MOST_BYTES: u64 = MAX_ENTRY_UNCOMPRESSED as u64;

fn document(text: &str) -> Result<toml_edit::DocumentMut, String> {
    text.parse().map_err(|e| format!("{e}"))
}

fn tables<'a>(
    document: &'a toml_edit::DocumentMut,
    key: &str,
) -> impl Iterator<Item = &'a toml_edit::Table> {
    document
        .get(key)
        .and_then(|v| v.as_array_of_tables())
        .into_iter()
        .flat_map(|array| array.iter())
}

/// The places and the lights of the fires file `text`, when it names the
/// files that `fires` holds, in the same order.
#[cfg(feature = "disk-shaders")]
pub fn again(text: &str, fires: &AreaFires) -> Result<(Vec<Place>, Vec<Glow>), String> {
    let document = document(text)?;
    let (names, places) = places(&document)?;
    if names != fires.names {
        return Err("another volume needs the area to load again".into());
    }
    Ok((places, glows(&document)))
}

/// The files the volumes name, each once, and where they are played.
fn places(document: &toml_edit::DocumentMut) -> Result<(Vec<String>, Vec<Place>), String> {
    let mut names: Vec<String> = Vec::new();
    let mut places = Vec::new();
    for entry in tables(document, "volume") {
        let name = entry
            .get("file")
            .and_then(|v| v.as_str())
            .ok_or("a volume names no file")?;
        if name.contains(['/', '\\']) {
            return Err(format!("the volume {name} is not beside the fires file"));
        }
        let volume = names.iter().position(|n| n == name).unwrap_or_else(|| {
            names.push(name.to_string());
            names.len() - 1
        });
        places.push(Place {
            volume,
            at: vec3(entry, "at").map_or(Vec3::ZERO, Vec3::from_array),
            scale: number(entry, "scale").unwrap_or(1.0).clamp(0.05, 20.0),
            delay: number(entry, "delay").unwrap_or(0.0),
            look: look(entry),
        });
    }
    Ok((names, places))
}

fn embers(document: &toml_edit::DocumentMut) -> Vec<Embers> {
    tables(document, "embers")
        .filter_map(|entry| {
            let get = |key: &str, or: f32| number(entry, key).unwrap_or(or).max(0.0);
            Some(Embers {
                at: Vec3::from_array(vec3(entry, "at")?),
                radius: get("radius", 1.0),
                count: get("count", 30.0).min(400.0) as u32,
                life: get("life", 4.0).max(0.1),
                rise: get("rise", 4.0),
                spread: get("spread", 1.5),
                size: get("size", 0.04),
                colour: Vec3::from_array(vec3(entry, "colour").unwrap_or([6.0, 1.8, 0.3])),
                opacity: get("opacity", 0.9).min(1.0),
            })
        })
        .collect()
}

fn shimmers(document: &toml_edit::DocumentMut) -> Vec<Shimmer> {
    tables(document, "shimmer")
        .filter_map(|entry| {
            Some(Shimmer {
                at: Vec3::from_array(vec3(entry, "at")?),
                width: number(entry, "width").unwrap_or(2.0).max(0.1),
                height: number(entry, "height").unwrap_or(4.0).max(0.1),
            })
        })
        .collect()
}

fn glows(document: &toml_edit::DocumentMut) -> Vec<Glow> {
    tables(document, "light")
        .filter_map(|entry| {
            Some(Glow {
                at: Vec3::from_array(vec3(entry, "at")?),
                reach: number(entry, "reach").unwrap_or(8.0).max(0.1),
                colour: Vec3::from_array(vec3(entry, "colour").unwrap_or([1.0, 0.55, 0.2])),
                strength: number(entry, "strength").unwrap_or(1.0),
                waver: number(entry, "waver").unwrap_or(0.3),
                fitted: entry.get("fitted").and_then(toml_edit::Item::as_bool) == Some(true),
            })
        })
        .collect()
}

fn parse(source: &ModSource, relative: &str, scene: &LoadedScene) -> Result<AreaFires, String> {
    let document = document(&source.read_to_string(relative, MOST_BYTES)?)?;
    let (names, places) = places(&document)?;
    let volumes = names
        .iter()
        .map(|name| {
            let bytes = source
                .read_file(&format!("fires/{name}"), MOST_BYTES)
                .map_err(|e| format!("{name}: {e}"))?;
            volume(bytes).map_err(|e| format!("{name}: {e}"))
        })
        .collect::<Result<Vec<_>, String>>()?;
    let mut replaced = BTreeSet::new();
    if let Some(replace) = document.get("replace").and_then(|v| v.as_table()) {
        let room = replace.get("room").and_then(|v| v.as_str()).unwrap_or("");
        let nodes: Vec<&str> = replace
            .get("nodes")
            .and_then(|v| v.as_array())
            .into_iter()
            .flat_map(|names| names.iter().filter_map(|name| name.as_str()))
            .collect();
        for own in &scene.own_fx {
            let Some(placed) = scene.models.get(own.model) else {
                continue;
            };
            if !placed.ir.name.eq_ignore_ascii_case(room) {
                continue;
            }
            for emitter in &own.fx.emitters {
                if nodes.iter().any(|n| n.eq_ignore_ascii_case(&emitter.node)) {
                    replaced.insert((own.model, emitter.node.clone()));
                }
            }
        }
        if replaced.len() < nodes.len() {
            warn!(
                "fires: {} of the {} emitters to replace are in room {room}",
                replaced.len(),
                nodes.len()
            );
        }
    }
    Ok(AreaFires {
        #[cfg(feature = "disk-shaders")]
        path: match source {
            ModSource::Dir(root) => Some(root.join(relative)),
            ModSource::Archive(_) => None,
        },
        volumes,
        #[cfg(feature = "disk-shaders")]
        names,
        places,
        embers: embers(&document),
        shimmers: shimmers(&document),
        glows: glows(&document),
        replaced,
    })
}

fn look(entry: &toml_edit::Table) -> Look {
    let get = |key: &str, or: f32| number(entry, key).unwrap_or(or).max(0.0);
    let colour = |key: &str, or: [f32; 3]| Vec3::from_array(vec3(entry, key).unwrap_or(or));
    Look {
        smoke: colour("smoke", [0.05, 0.045, 0.04]),
        sun_gain: get("sun_gain", 1.0),
        sky: colour("sky", [0.10, 0.12, 0.17]),
        glow: colour("glow", [6.0, 2.0, 0.4]),
        flame: get("flame", 1.0),
        detail: get("detail", 0.4),
        detail_m: get("detail_m", 2.0).max(0.05),
        thicker: get("thicker", 1.0),
        fogged: entry
            .get("fogged")
            .and_then(|v| v.as_bool())
            .unwrap_or(false),
    }
}

fn volume(mut bytes: Vec<u8>) -> Result<Volume, String> {
    let head = MAGIC.len() + (WORDS + NUMBERS) * 4;
    if bytes.len() < head || &bytes[..MAGIC.len()] != MAGIC {
        return Err("not a volume of this version".into());
    }
    let four = |n: usize| {
        let at = MAGIC.len() + n * 4;
        [bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]
    };
    let w: Vec<u32> = (0..WORDS).map(|n| u32::from_le_bytes(four(n))).collect();
    let f: Vec<f32> = (WORDS..WORDS + NUMBERS)
        .map(|n| f32::from_le_bytes(four(n)))
        .collect();
    let cells = UVec3::new(w[0], w[1], w[2]);
    let sheet = |x, y, z, across, format| Sheet {
        size: UVec3::new(x, y, z),
        across,
        format,
    };
    let gas = if w[10] == 2 {
        TextureFormat::Bc5RgUnorm
    } else {
        TextureFormat::Bc4RUnorm
    };
    let sheets = [
        sheet(w[4], w[5], cells.z, w[6], gas),
        sheet(
            w[14],
            w[15],
            cells.z / 4,
            w[14] / (cells.x / 4).max(1),
            TextureFormat::Rgba8Unorm,
        ),
        sheet(w[7], w[8], cells.z / 2, w[9], TextureFormat::Bc7RgbaUnorm),
        sheet(
            w[11],
            w[12],
            cells.z.div_ceil(8),
            w[13],
            TextureFormat::R8Unorm,
        ),
    ];
    let small =
        |s: &Sheet| s.size.min_element() > 0 && s.size.max_element() <= 2048 && s.across > 0;
    if w[3] == 0 || !sheets.iter().all(small) || !(1..=2).contains(&w[10]) {
        return Err("its sizes make no sense".into());
    }
    if f.iter().any(|x| !x.is_finite()) || f[5] <= 0.0 || f[6] <= 0.0 {
        return Err("its numbers make no sense".into());
    }
    if sheets.iter().any(|s| {
        let (width, height) = s.format.block_dimensions();
        s.size.x % width != 0 || s.size.y % height != 0
    }) {
        return Err("its pictures do not fill whole blocks".into());
    }
    let size: u64 = sheets.iter().map(Sheet::bytes).sum();
    if (bytes.len() - head) as u64 != size {
        return Err(format!("{} bytes in place of {size}", bytes.len() - head));
    }
    bytes.drain(..head);
    Ok(Volume {
        cells,
        frames: w[3],
        corner: Vec3::new(f[0], f[1], f[2]),
        turn: Vec2::new(f[3], f[4]),
        cell: f[5],
        fps: f[6],
        thick: f[7],
        fastest: f[8],
        sheets,
        bytes,
    })
}

impl Sheet {
    pub fn bytes(&self) -> u64 {
        let (width, height) = self.format.block_dimensions();
        let block = self.format.block_copy_size(None).unwrap_or(1);
        u64::from(self.size.x / width)
            * u64::from(self.size.y / height)
            * u64::from(self.size.z)
            * u64::from(block)
    }
}
