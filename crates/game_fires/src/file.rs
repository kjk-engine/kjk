//! An area's fires file, `fires/<module>.toml` in a mod folder, and the
//! volumes it names. The latest mod in the load order that has the file wins.
//!
//! `[[volume]]` is one burning place: `file` names its volume beside the
//! fires file, and the other keys set how it is drawn (`Look`). `[[light]]`
//! is the light a fire throws on what stands round it. `[replace]` lists the
//! KOTOR emitters that the fires take the place of: the `room` that holds
//! them and the names of their `nodes`. Places are in the area's space, in
//! metres.
//!
//! A volume holds the frames of a simulation in a box that is turned to the
//! wind: the smoke and the flames, how the gas moves, the light that reaches
//! each place, and which blocks of the box are empty.

use std::collections::BTreeSet;
use std::path::Path;

use bevy::prelude::*;
use kjk_game::look_file::{number, vec3};
use kjk_game::viewer::LoadedScene;

const MAGIC: &[u8; 8] = b"KJKVOL02";
const WORDS: usize = 16;
const NUMBERS: usize = 12;

/// The frames of one kind of data, laid side by side in one 3D picture.
#[derive(Clone, Copy, Debug)]
pub struct Sheet {
    /// The whole picture's size.
    pub size: UVec3,
    /// How many frames lie side by side along x.
    pub across: u32,
    pub channels: u32,
}

/// A volume's file as read.
pub struct Volume {
    pub look: Look,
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
}

/// A light that a fire throws.
#[derive(Clone, Debug)]
pub struct Glow {
    pub at: Vec3,
    pub reach: f32,
    pub colour: Vec3,
    pub strength: f32,
    pub waver: f32,
}

/// An area's fires.
pub struct AreaFires {
    pub volumes: Vec<Volume>,
    pub glows: Vec<Glow>,
    /// The emitters they take the place of, by model and node.
    pub replaced: BTreeSet<(usize, String)>,
}

pub fn read(scene: &LoadedScene) -> Option<AreaFires> {
    let relative = format!("fires/{}.toml", scene.area_data.area());
    let path = scene
        .area_data
        .mod_dirs()
        .map(|dir| dir.join(&relative))
        .filter(|path| path.is_file())
        .last()?;
    match parse(&path, scene) {
        Ok(fires) => Some(fires),
        Err(why) => {
            warn!("fires {relative}: {why}");
            None
        }
    }
}

fn parse(path: &Path, scene: &LoadedScene) -> Result<AreaFires, String> {
    let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    let document: toml_edit::DocumentMut = text.parse().map_err(|e| format!("{e}"))?;
    let table = document.as_table();
    let tables = |key: &str| {
        table
            .get(key)
            .and_then(|v| v.as_array_of_tables())
            .into_iter()
            .flat_map(|array| array.iter())
    };
    let folder = path.parent().unwrap_or(Path::new("."));
    let mut volumes = Vec::new();
    for entry in tables("volume") {
        let name = entry
            .get("file")
            .and_then(|v| v.as_str())
            .ok_or("a volume names no file")?;
        if name.contains(['/', '\\']) {
            return Err(format!("the volume {name} is not beside the fires file"));
        }
        let bytes = std::fs::read(folder.join(name)).map_err(|e| format!("{name}: {e}"))?;
        volumes.push(volume(look(entry), bytes).map_err(|e| format!("{name}: {e}"))?);
    }
    let glows = tables("light")
        .filter_map(|entry| {
            Some(Glow {
                at: Vec3::from_array(vec3(entry, "at")?),
                reach: number(entry, "reach").unwrap_or(8.0).max(0.1),
                colour: Vec3::from_array(vec3(entry, "colour").unwrap_or([1.0, 0.55, 0.2])),
                strength: number(entry, "strength").unwrap_or(1.0),
                waver: number(entry, "waver").unwrap_or(0.3),
            })
        })
        .collect();
    let mut replaced = BTreeSet::new();
    if let Some(replace) = table.get("replace").and_then(|v| v.as_table()) {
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
        volumes,
        glows,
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
    }
}

fn volume(look: Look, mut bytes: Vec<u8>) -> Result<Volume, String> {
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
    let sheet = |x, y, z, across, channels| Sheet {
        size: UVec3::new(x, y, z),
        across,
        channels,
    };
    let sheets = [
        sheet(w[4], w[5], cells.z, w[6], w[10]),
        sheet(w[7], w[8], cells.z / 2, w[9], 4),
        sheet(w[7], w[8], cells.z / 2, w[9], 4),
        sheet(w[11], w[12], cells.z.div_ceil(8), w[13], 1),
    ];
    let small =
        |s: &Sheet| s.size.min_element() > 0 && s.size.max_element() <= 2048 && s.across > 0;
    if w[3] == 0 || !sheets.iter().all(small) || !(1..=2).contains(&w[10]) {
        return Err("its sizes make no sense".into());
    }
    if f.iter().any(|x| !x.is_finite()) || f[5] <= 0.0 || f[6] <= 0.0 {
        return Err("its numbers make no sense".into());
    }
    let size: u64 = sheets.iter().map(Sheet::bytes).sum();
    if (bytes.len() - head) as u64 != size {
        return Err(format!("{} bytes in place of {size}", bytes.len() - head));
    }
    bytes.drain(..head);
    Ok(Volume {
        look,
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
        self.size.as_u64vec3().element_product() * u64::from(self.channels)
    }
}
