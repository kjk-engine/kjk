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
//! # The metres of the area's relief range its picture's height uses.
//! height_m = 0.02
//! # How deep a boot presses into it, from 0 (not at all) to 1.
//! soft = 0.9
//! # Whether it is loose sand (false). A print in loose sand has a soft bank
//! # around it and stays dry and warm. In a ground file with a `sand_wind`
//! # where no layer is loose, every print is one in loose sand.
//! loose = true
//! # The particles a landing throws and the sound of a step on it, from Jedi
//! # Academy's kinds: dirt, sand, snow, mud, gravel, grass, stone, metal,
//! # wood, rug or water.
//! dust = "sand"
//! sound = "sand"
//! # The look of a boot's print in it (`[print.<name>]` below), `mud` when
//! # left out.
//! print = "loose"
//! ```
//!
//! A print look gives the numbers that shape a character's print in the
//! ground (`footprints`, `ground_stamps.wesl`). Every key is optional, and a
//! key left out keeps the value of the engine's own look `mud`, which is how
//! every print looked before the table existed. The name `mud` is the
//! engine's and a table cannot redefine it.
//!
//! ```toml
//! [print.loose]
//! # How much deeper than its picture's depth the boot presses (1.41), and
//! # the deepest a print may be, as a share of that depth (1.2).
//! press = 1.41
//! deepest = 1.2
//! # The highest the rim of pushed-up ground stands, in metres (0.014), and
//! # how strongly it rises (1).
//! rim_m = 0.014
//! rim = 1.0
//! # How far past the sole the rim reaches and where its inner edge lies,
//! # as the levels of the press mask's blur it reads (4.1 and 2.45).
//! rim_reach = 4.1
//! rim_edge = 2.45
//! # How much the rim breaks into clumps (1), and how much the print's
//! # walls slump toward its floor (1).
//! clumps = 1.0
//! slump = 1.0
//! # How much of the sole's tread shows (0.75). A layer of loose sand shows none.
//! tread = 0.75
//! # How deep a walking and a running step press, as shares of the full
//! # press (0.6 and 0.8).
//! walk = 0.6
//! run = 0.8
//! # How old a new print looks, from 0 (sharp) to 1: its age on dry ground,
//! # and how much wet ground adds (0.1 and 0.3).
//! age = [0.1, 0.3]
//! # How much of a wet print fills with water (0.85 of the ground's
//! # wetness), how many seconds the water takes to rise (4), and the most
//! # pool water a print can be made under, in metres (0.02).
//! fill = 0.85
//! rise_s = 4.0
//! pool_m = 0.02
//! # How much the print flattens the ground's own relief (0.85).
//! flatten = 0.85
//! # The roughness of the pressed ground (0.56), the colour the bed under
//! # a print's water is multiplied by (0.68, 0.61, 0.53), and how much of
//! # the sky that water mirrors (1).
//! roughness = 0.56
//! bed = [0.68, 0.61, 0.53]
//! mirror = 1.0
//! # How much paler than the ground a print is, as a share of the ground's
//! # mean colour (0.2 is 20% brighter). At 0, the default, a print darkens
//! # the ground. Loose sand does not read it.
//! pale = 0.0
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
    #[serde(default)]
    print: std::collections::BTreeMap<String, PrintToml>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PrintToml {
    press: Option<f32>,
    deepest: Option<f32>,
    rim_m: Option<f32>,
    rim: Option<f32>,
    rim_reach: Option<f32>,
    rim_edge: Option<f32>,
    clumps: Option<f32>,
    slump: Option<f32>,
    tread: Option<f32>,
    walk: Option<f32>,
    run: Option<f32>,
    age: Option<[f32; 2]>,
    fill: Option<f32>,
    rise_s: Option<f32>,
    pool_m: Option<f32>,
    flatten: Option<f32>,
    roughness: Option<f32>,
    bed: Option<[f32; 3]>,
    mirror: Option<f32>,
    pale: Option<f32>,
}

/// The rows of four numbers a print look takes in the shader
/// (`PrintLook::rows`).
pub const PRINT_ROWS: usize = 5;

/// The numbers that shape a character's print in the ground: how deep it
/// presses, its rim, its walls, its water and how it shades. `MUD` holds
/// the numbers every print had before the table existed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PrintLook {
    pub press: f32,
    pub deepest: f32,
    pub rim_m: f32,
    pub rim: f32,
    pub rim_reach: f32,
    pub rim_edge: f32,
    pub clumps: f32,
    pub slump: f32,
    pub tread: f32,
    pub walk: f32,
    pub run: f32,
    pub age: [f32; 2],
    pub fill: f32,
    pub rise_s: f32,
    pub pool_m: f32,
    pub flatten: f32,
    pub roughness: f32,
    pub bed: [f32; 3],
    pub mirror: f32,
    pub pale: f32,
}

impl PrintLook {
    /// The engine's own look, `mud`.
    pub const MUD: PrintLook = PrintLook {
        press: 1.41,
        deepest: 1.2,
        rim_m: 0.014,
        rim: 1.0,
        rim_reach: 4.1,
        rim_edge: 2.45,
        clumps: 1.0,
        slump: 1.0,
        tread: 0.75,
        walk: 0.6,
        run: 0.8,
        age: [0.1, 0.3],
        fill: 0.85,
        rise_s: 4.0,
        pool_m: 0.02,
        flatten: 0.85,
        roughness: 0.56,
        bed: [0.68, 0.61, 0.53],
        mirror: 1.0,
        pale: 0.0,
    };

    /// The look as the shader reads it (`print_looks` in
    /// `ground_compose.wesl`), `PRINT_ROWS` rows of four numbers.
    pub fn rows(&self) -> [[f32; 4]; PRINT_ROWS] {
        [
            [self.press, self.deepest, self.rim_m, self.rim],
            [self.rim_reach, self.rim_edge, self.clumps, self.slump],
            [self.tread, self.rise_s, self.flatten, self.roughness],
            [self.bed[0], self.bed[1], self.bed[2], self.mirror],
            [self.pale, 0.0, 0.0, 0.0],
        ]
    }

    fn from_toml(name: &str, t: &PrintToml) -> Result<PrintLook, String> {
        let m = PrintLook::MUD;
        let look = PrintLook {
            press: t.press.unwrap_or(m.press),
            deepest: t.deepest.unwrap_or(m.deepest),
            rim_m: t.rim_m.unwrap_or(m.rim_m),
            rim: t.rim.unwrap_or(m.rim),
            rim_reach: t.rim_reach.unwrap_or(m.rim_reach),
            rim_edge: t.rim_edge.unwrap_or(m.rim_edge),
            clumps: t.clumps.unwrap_or(m.clumps),
            slump: t.slump.unwrap_or(m.slump),
            tread: t.tread.unwrap_or(m.tread),
            walk: t.walk.unwrap_or(m.walk),
            run: t.run.unwrap_or(m.run),
            age: t.age.unwrap_or(m.age),
            fill: t.fill.unwrap_or(m.fill),
            rise_s: t.rise_s.unwrap_or(m.rise_s),
            pool_m: t.pool_m.unwrap_or(m.pool_m),
            flatten: t.flatten.unwrap_or(m.flatten),
            roughness: t.roughness.unwrap_or(m.roughness),
            bed: t.bed.unwrap_or(m.bed),
            mirror: t.mirror.unwrap_or(m.mirror),
            pale: t.pale.unwrap_or(m.pale),
        };
        let checks: [(&str, f32, f32, f32); 20] = [
            ("press", look.press, 0.0, 4.0),
            ("deepest", look.deepest, 0.0, 4.0),
            ("rim_m", look.rim_m, 0.0, 0.1),
            ("rim", look.rim, 0.0, 4.0),
            ("rim_reach", look.rim_reach, 0.0, 8.0),
            ("rim_edge", look.rim_edge, 0.0, 8.0),
            ("clumps", look.clumps, 0.0, 4.0),
            ("slump", look.slump, 0.0, 4.0),
            ("tread", look.tread, 0.0, 2.0),
            ("walk", look.walk, 0.0, 1.0),
            ("run", look.run, 0.0, 1.0),
            ("age", look.age[0].max(look.age[1]), 0.0, 1.0),
            ("fill", look.fill, 0.0, 1.0),
            ("rise_s", look.rise_s, 0.1, 600.0),
            ("pool_m", look.pool_m, 0.0, 1.0),
            ("flatten", look.flatten, 0.0, 1.0),
            ("roughness", look.roughness, 0.0, 1.0),
            (
                "bed",
                look.bed[0].max(look.bed[1]).max(look.bed[2]),
                0.0,
                2.0,
            ),
            ("mirror", look.mirror, 0.0, 4.0),
            ("pale", look.pale, 0.0, 1.0),
        ];
        for (key, v, lo, hi) in checks {
            if !(lo..=hi).contains(&v) {
                return Err(format!("print `{name}`: `{key}` is from {lo} to {hi}"));
            }
        }
        if look.age[0] < 0.0 || look.age[1] < 0.0 || look.bed.iter().any(|b| *b < 0.0) {
            return Err(format!("print `{name}`: `age` and `bed` are not under 0"));
        }
        Ok(look)
    }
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
    height_m: Option<f32>,
    soft: Option<f32>,
    loose: Option<bool>,
    dust: Option<String>,
    sound: Option<String>,
    print: Option<String>,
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
    /// The metres of an area's relief range its picture's height uses
    /// (`ground::Layer::height_m`).
    pub height_m: Option<f32>,
    /// How deep a boot presses into it, from 0 to 1.
    pub soft: Option<f32>,
    /// Whether it is loose sand (`ground::Layer::loose`).
    pub loose: Option<bool>,
    /// The particles a landing on it throws.
    pub dust: Option<collision::Ground>,
    /// The sound of a step on it.
    pub sound: Option<collision::Ground>,
    /// The look of a print in it (`GroundMaterials::print`).
    pub print: Option<String>,
}

/// The floor material table.
#[derive(Clone, Debug, PartialEq)]
pub struct GroundMaterials {
    pub file: PathBuf,
    pub materials: Vec<GroundMaterial>,
    /// The print looks the file defines, by name, without the engine's own
    /// `mud`.
    pub prints: std::collections::BTreeMap<String, PrintLook>,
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
        let mut prints = std::collections::BTreeMap::new();
        for (name, t) in &parsed.print {
            if name == "mud" {
                return Err(
                    "the print look `mud` is the engine's own; name yours another way".into(),
                );
            }
            prints.insert(name.clone(), PrintLook::from_toml(name, t)?);
        }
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
            if let Some(h) = e.height_m
                && !(0.0..=0.3).contains(&h)
            {
                return Err(format!("material `{name}`: `height_m` is from 0 to 0.3"));
            }
            if let Some(s) = e.soft
                && !(0.0..=1.0).contains(&s)
            {
                return Err(format!("material `{name}`: `soft` is from 0 to 1"));
            }
            if let Some(p) = &e.print
                && p != "mud"
                && !prints.contains_key(p)
            {
                return Err(format!("material `{name}`: no print look is named `{p}`"));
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
                height_m: e.height_m,
                soft: e.soft,
                loose: e.loose,
                dust: kind(e.dust)?,
                sound: kind(e.sound)?,
                print: e.print,
                name,
            });
        }
        Ok(GroundMaterials {
            file: file.to_path_buf(),
            materials,
            prints,
        })
    }

    /// The print look named `name`: the engine's own `mud`, or one the file
    /// defines.
    pub fn print(&self, name: &str) -> Option<PrintLook> {
        if name == "mud" {
            return Some(PrintLook::MUD);
        }
        self.prints.get(name).copied()
    }

    /// The material named `name`.
    pub fn get(&self, name: &str) -> Option<&GroundMaterial> {
        self.materials.iter().find(|m| m.name == name)
    }
}
