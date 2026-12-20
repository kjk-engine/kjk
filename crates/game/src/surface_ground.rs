//! The floor material table: one entry per kind of ground (a dune sand, a
//! track mud), game-wide, that the layers of an area's ground file can name
//! instead of repeating its keys (`ground`).
//!
//! The table is read from `surface/ground.toml` in the latest mod folder that
//! has one, as the rock walls' material file is. It is a file of its own, so
//! that a folder can carry its ground materials without hiding another
//! folder's rock and bark.
//!
//! The file:
//!
//! ```toml
//! [[ground]]
//! name = "dune-sand"
//! # The original floor textures this material stands for. It switches
//! # nothing on: an area still needs its own ground file.
//! textures = ["lta_flr01a"]
//! # Its look: the picture and its pbr next to this file, the metres one
//! # repeat covers, and its hex tiling (as a ground file's layer has them).
//! picture = "sand/dune.png"
//! pbr = "sand/dune_pbr.png"
//! tile_m = 2.4
//! hex = 0.5
//! hex_turn = 0.03
//! # How deep a boot presses into it, from 0 (not at all) to 1.
//! soft = 0.9
//! # The particles a landing throws and the sound of a step on it, from Jedi
//! # Academy's kinds: dirt, sand, snow, mud, gravel, grass, stone, metal,
//! # wood, rug or water.
//! dust = "sand"
//! sound = "sand"
//! ```
//!
//! A layer of a ground file names its material with `material =
//! "dune-sand"`. Any key of the material may be repeated in the layer, and
//! the layer's value wins in that area. A key that neither gives keeps the
//! ground file's default. A layer that names no material reads as before.

use std::path::{Path, PathBuf};

use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FileToml {
    #[serde(default)]
    ground: Vec<EntryToml>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EntryToml {
    name: String,
    #[serde(default)]
    textures: Vec<String>,
    picture: Option<String>,
    pbr: Option<String>,
    tile_m: Option<f32>,
    hex: Option<f32>,
    hex_turn: Option<f32>,
    soft: Option<f32>,
    dust: Option<String>,
    sound: Option<String>,
}

/// One material of the table. A key it does not give is none, and the
/// layer's own key or the ground file's default stands.
#[derive(Clone, Debug, PartialEq)]
pub struct GroundMaterial {
    pub name: String,
    /// The original floor textures it stands for, in lower case.
    pub textures: Vec<String>,
    /// Its picture and its pbr, next to the table.
    pub picture: Option<PathBuf>,
    pub pbr: Option<PathBuf>,
    pub tile_m: Option<f32>,
    pub hex: Option<f32>,
    pub hex_turn: Option<f32>,
    /// How deep a boot presses into it, from 0 to 1.
    pub soft: Option<f32>,
    /// The particles a landing on it throws.
    pub dust: Option<collision::Ground>,
    /// The sound of a step on it.
    pub sound: Option<collision::Ground>,
}

/// The floor material table.
#[derive(Clone, Debug, PartialEq)]
pub struct GroundMaterials {
    pub file: PathBuf,
    pub materials: Vec<GroundMaterial>,
}

/// The table under the mod folder `root`, when it has one.
pub(crate) fn file_of(root: &Path) -> Option<PathBuf> {
    Some(root.join("surface").join("ground.toml")).filter(|p| p.is_file())
}

/// The ground kind named `name`, from Jedi Academy's kinds.
pub fn ground_kind(name: &str) -> Result<collision::Ground, String> {
    use collision::Ground as G;
    Ok(match name {
        "dirt" => G::Dirt,
        "sand" => G::Sand,
        "snow" => G::Snow,
        "mud" => G::Mud,
        "gravel" => G::Gravel,
        "grass" => G::Grass,
        "stone" => G::Stone,
        "metal" => G::Metal,
        "wood" => G::Wood,
        "rug" => G::Rug,
        "water" => G::Water,
        _ => {
            return Err(format!(
                "`{name}` is not a ground kind: dirt, sand, snow, mud, gravel, grass, stone, metal, wood, rug or water"
            ));
        }
    })
}

impl GroundMaterials {
    pub fn read(file: &Path) -> Result<GroundMaterials, String> {
        let text = std::fs::read_to_string(file).map_err(|e| e.to_string())?;
        GroundMaterials::parse(&text, file)
    }

    #[doc(hidden)]
    pub fn parse(text: &str, file: &Path) -> Result<GroundMaterials, String> {
        let parsed: FileToml = toml::from_str(text).map_err(|e| e.to_string())?;
        let folder = file.parent().unwrap_or(Path::new("."));
        let mut materials: Vec<GroundMaterial> = Vec::new();
        for e in parsed.ground {
            let name = e.name;
            if materials.iter().any(|m| m.name == name) {
                return Err(format!("two materials are named `{name}`"));
            }
            if let Some(t) = e.tile_m
                && !(0.1..=50.0).contains(&t)
            {
                return Err(format!("material `{name}`: `tile_m` is from 0.1 to 50"));
            }
            if let Some(t) = e.hex_turn
                && !(0.0..=1.0).contains(&t)
            {
                return Err(format!("material `{name}`: `hex_turn` is from 0 to 1"));
            }
            if let Some(s) = e.soft
                && !(0.0..=1.0).contains(&s)
            {
                return Err(format!("material `{name}`: `soft` is from 0 to 1"));
            }
            let kind = |k: Option<String>| {
                k.map(|k| ground_kind(&k))
                    .transpose()
                    .map_err(|why| format!("material `{name}`: {why}"))
            };
            materials.push(GroundMaterial {
                textures: e.textures.iter().map(|t| t.to_ascii_lowercase()).collect(),
                picture: e.picture.as_deref().map(|p| folder.join(p)),
                pbr: e.pbr.as_deref().map(|p| folder.join(p)),
                tile_m: e.tile_m,
                hex: e.hex,
                hex_turn: e.hex_turn,
                soft: e.soft,
                dust: kind(e.dust)?,
                sound: kind(e.sound)?,
                name,
            });
        }
        Ok(GroundMaterials {
            file: file.to_path_buf(),
            materials,
        })
    }

    /// The material named `name`.
    pub fn get(&self, name: &str) -> Option<&GroundMaterial> {
        self.materials.iter().find(|m| m.name == name)
    }
}
