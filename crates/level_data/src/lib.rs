//! The files that kjk Studio adds to a mod (plan section 5.4). They live in
//! five folders of a mod:
//!
//! - `areas/<module>.toml`, what a mod adds to an area ([`area`]);
//! - `maps/<module>.toml`, a new map as a recipe ([`map`]);
//! - `lighting/kinds.toml`, changed light fitting kinds ([`kinds`]);
//! - `bakes/<module>/`, kept lightmap bakes, which this crate only names;
//! - `ja/cuts/<level>.toml`, Jedi Academy room cuts ([`cut`]).
//!
//! This crate holds their schemas, readers, writers and checks, the merge
//! of several mods' files ([`merge`]), the simulation part of each file
//! with its digest, and the rule that says whether a file changes the
//! simulation. It reads no files. A caller hands it each file's path
//! inside the mod and its bytes. A mod needs `engine_api = "0.4"` and a
//! capability for each folder ([`Capability`]).

pub mod area;
pub mod cut;
mod fields;
pub mod kinds;
pub mod map;
pub mod merge;

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

pub use area::AreaFile;
pub use cut::CutFile;
pub use fields::{LONGEST_NAME, RESREF_LEN};
pub use kinds::KindsFile;
pub use map::MapFile;
pub use merge::{Change, Merged, merge_areas, merge_kinds, merge_unit};

/// Deterministic maximum of two `f32` values using plain comparisons so
/// `(-0.0, +0.0)` yields `+0.0` identically on x86_64 and aarch64.
#[inline]
pub fn fmax(a: f32, b: f32) -> f32 {
    if a.is_nan() {
        b
    } else if b.is_nan() || a > b {
        a
    } else if b > a || !a.is_sign_positive() {
        b
    } else {
        a
    }
}

/// Deterministic minimum of two `f32` values using plain comparisons so
/// `(-0.0, +0.0)` yields `-0.0` identically on x86_64 and aarch64.
#[inline]
pub fn fmin(a: f32, b: f32) -> f32 {
    if a.is_nan() {
        b
    } else if b.is_nan() || a < b {
        a
    } else if b < a || !a.is_sign_negative() {
        b
    } else {
        a
    }
}

/// Deterministic maximum of two `f64` values using plain comparisons.
#[inline]
pub fn fmax_f64(a: f64, b: f64) -> f64 {
    if a.is_nan() {
        b
    } else if b.is_nan() || a > b {
        a
    } else if b > a || !a.is_sign_positive() {
        b
    } else {
        a
    }
}

/// Deterministic minimum of two `f64` values using plain comparisons.
#[inline]
pub fn fmin_f64(a: f64, b: f64) -> f64 {
    if a.is_nan() {
        b
    } else if b.is_nan() || a < b {
        a
    } else if b < a || !a.is_sign_negative() {
        b
    } else {
        a
    }
}

/// Extension methods providing deterministic `fmax`/`fmin` on `f32` and `f64`.
pub trait DetFloat: Copy {
    fn fmax(self, other: Self) -> Self;
    fn fmin(self, other: Self) -> Self;
}

impl DetFloat for f32 {
    #[inline]
    fn fmax(self, other: f32) -> f32 {
        fmax(self, other)
    }

    #[inline]
    fn fmin(self, other: f32) -> f32 {
        fmin(self, other)
    }
}

impl DetFloat for f64 {
    #[inline]
    fn fmax(self, other: f64) -> f64 {
        fmax_f64(self, other)
    }

    #[inline]
    fn fmin(self, other: f64) -> f64 {
        fmin_f64(self, other)
    }
}

/// The `schema_version` of every level file.
pub const SCHEMA_VERSION: i64 = 1;

/// The top folders of a mod that hold level files.
pub const FOLDERS: [&str; 5] = ["areas", "maps", "lighting", "bakes", "ja"];

/// The files with a fixed name that a bake folder may hold.
pub const BAKE_NAMES: [&str; 12] = [
    "fill.txt",
    "floor.txt",
    "unlit.txt",
    "unlit_maps.txt",
    "indirect.txt",
    "sky.txt",
    "stored.txt",
    "placeables.txt",
    "props.txt",
    "probes-hybrid.txt",
    "probes-hybrid.bin",
    "fingerprint.txt",
];

/// The ending of a picture that says where a lightmap's light comes from.
const DIRECTION_ENDING: &str = ".dir.png";

/// The endings of the other files a bake folder may hold. Each such file
/// has a name before its ending, such as `m13aa_01a.klm`. `.dir.png` stands
/// before `.png`, because a file has the first ending that fits it.
pub const BAKE_ENDINGS: [&str; 3] = [DIRECTION_ENDING, ".klm", ".png"];

/// The ending in `BAKE_ENDINGS` of `file`, a name in lower case. `None` for
/// a file with another ending, or with no name before it.
fn bake_ending(file: &str) -> Option<&'static str> {
    let end = BAKE_ENDINGS.into_iter().find(|end| file.ends_with(end))?;
    (file.len() > end.len()).then_some(end)
}

/// Whether `file`, a name inside a bake folder, is one a bake folder may
/// hold. These are the files of a bake that the game reads.
pub fn is_bake_file(file: &str) -> bool {
    let file = file.to_ascii_lowercase();
    BAKE_NAMES.contains(&file.as_str()) || bake_ending(&file).is_some()
}

/// The folder of a bake that holds its light in parts, one folder for each
/// (`kjk detail-bake --day`), and the file in it that lists them.
pub const PARTS_FOLDER: &str = "day";
pub const PARTS_INDEX: &str = "day.toml";

/// Whether `path`, a path inside a bake folder, is one a bake may hold: one
/// of its files, the list of its parts, or a file of one of them.
fn is_bake_path(path: &str) -> bool {
    match path.split('/').collect::<Vec<_>>()[..] {
        [file] => is_bake_file(file),
        [PARTS_FOLDER, file] => file == PARTS_INDEX,
        [PARTS_FOLDER, part, file] => !part.is_empty() && is_bake_file(file),
        _ => false,
    }
}

/// Whether `file`, a name inside a bake folder, is a baked lightmap.
pub fn is_baked_lightmap(file: &str) -> bool {
    bake_ending(&file.to_ascii_lowercase()).is_some_and(|end| end != DIRECTION_ENDING)
}

/// A capability a mod declares under `[capabilities]` for its level files
/// (decision D2).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Capability {
    /// `areas/`.
    Areas,
    /// `lighting/` and `bakes/`.
    Lighting,
    /// `maps/`.
    Maps,
    /// `ja/`, and any Jedi Academy prop, effect, room or sky in `areas/`
    /// or `maps/`.
    JaAssets,
}

impl Capability {
    pub const ALL: [Capability; 4] = [
        Capability::Areas,
        Capability::Lighting,
        Capability::Maps,
        Capability::JaAssets,
    ];

    /// Its key under `[capabilities]`.
    pub fn key(self) -> &'static str {
        match self {
            Capability::Areas => "areas",
            Capability::Lighting => "lighting",
            Capability::Maps => "maps",
            Capability::JaAssets => "ja_assets",
        }
    }
}

/// A level file of a mod, known by its path inside the mod.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum LevelPath {
    /// `areas/<module>.toml`.
    Area(String),
    /// `maps/<module>.toml`.
    Map(String),
    /// `lighting/kinds.toml`.
    Kinds,
    /// A file of `bakes/<module>/`.
    Bake { module: String, file: String },
    /// `ja/cuts/<stem>.toml`, whose stem is [`cut::file_stem`] of its level.
    Cut(String),
}

/// `rest` without `.toml`, when it is a file directly in its folder.
fn toml_stem(rest: &str) -> Option<String> {
    let stem = rest.strip_suffix(".toml")?;
    (!stem.is_empty() && !stem.contains('/')).then(|| stem.to_string())
}

impl LevelPath {
    /// The level file at `rel`, a path inside a mod with `/` between
    /// folders. `None` when `rel` is outside the five level folders, and an
    /// error when it is inside one but is not a file that folder may hold.
    pub fn of(rel: &str) -> Option<Result<LevelPath, String>> {
        let rel = rel.to_ascii_lowercase();
        let (top, rest) = rel.split_once('/')?;
        let wrong = |holds: &str| Err(format!("{rel}: the {top}/ folder holds only {holds}"));
        let path = match top {
            "areas" => toml_stem(rest).map(LevelPath::Area),
            "maps" => toml_stem(rest).map(LevelPath::Map),
            "lighting" => (rest == "kinds.toml").then_some(LevelPath::Kinds),
            "bakes" => rest.split_once('/').and_then(|(module, file)| {
                let known = !module.is_empty() && is_bake_path(file);
                known.then(|| LevelPath::Bake {
                    module: module.to_string(),
                    file: file.to_string(),
                })
            }),
            "ja" => rest
                .strip_prefix("cuts/")
                .and_then(toml_stem)
                .map(LevelPath::Cut),
            _ => return None,
        };
        Some(path.map_or_else(
            || match top {
                "areas" | "maps" => wrong("<module>.toml files"),
                "lighting" => wrong("kinds.toml"),
                "bakes" => wrong(&format!(
                    "a folder for each module, with the files {} and files ending in {}, and the parts of a day's light in {PARTS_FOLDER}/",
                    BAKE_NAMES.join(", "),
                    BAKE_ENDINGS.join(", ")
                )),
                _ => wrong("cuts/<level>.toml files"),
            },
            Ok,
        ))
    }

    /// The capability that the folder of this file needs.
    pub fn capability(&self) -> Capability {
        match self {
            LevelPath::Area(_) => Capability::Areas,
            LevelPath::Map(_) => Capability::Maps,
            LevelPath::Kinds | LevelPath::Bake { .. } => Capability::Lighting,
            LevelPath::Cut(_) => Capability::JaAssets,
        }
    }

    /// Whether the file's bytes must be read to check it. A bake's files
    /// are not read here.
    pub fn is_read(&self) -> bool {
        !matches!(self, LevelPath::Bake { .. })
    }
}

/// Refuses a module name that is empty, longer than `longest`, or has a
/// character other than a lowercase letter, a digit or `_`.
pub(crate) fn check_module(module: &str, longest: usize) -> Result<(), String> {
    fields::check_resref("the file", "module", module, longest)
}

/// A level file, read and checked.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum LevelFile {
    Area(AreaFile),
    Map(MapFile),
    Kinds(KindsFile),
    Cut(CutFile),
    /// A file of a bake, which is not read.
    Bake,
}

impl LevelFile {
    /// Reads and checks the file at `path` from its bytes. An area file
    /// and a map file must name their own module, and a cut file its own
    /// level, as their file names say.
    pub fn read(path: &LevelPath, bytes: &[u8]) -> Result<LevelFile, String> {
        if !path.is_read() {
            if let LevelPath::Bake { module, .. } = path {
                check_module(module, RESREF_LEN)?;
            }
            return Ok(LevelFile::Bake);
        }
        let text =
            std::str::from_utf8(bytes).map_err(|_| "the file is not UTF-8 text".to_string())?;
        let named = |inside: &str, outside: &str| match inside == outside {
            true => Ok(()),
            false => Err(format!(
                "the file names {inside:?}, and its file name must then be {inside}.toml, not {outside}.toml"
            )),
        };
        Ok(match path {
            LevelPath::Area(module) => {
                let area = AreaFile::parse(text)?;
                named(&area.module, module)?;
                LevelFile::Area(area)
            }
            LevelPath::Map(module) => {
                let map = MapFile::parse(text)?;
                named(&map.module, module)?;
                LevelFile::Map(map)
            }
            LevelPath::Kinds => LevelFile::Kinds(KindsFile::parse(text)?),
            LevelPath::Cut(stem) => {
                let cut = CutFile::parse(text)?;
                named(&cut::file_stem(&cut.level), stem)?;
                LevelFile::Cut(cut)
            }
            LevelPath::Bake { .. } => LevelFile::Bake,
        })
    }

    /// The file's text, or `None` for a bake's file, which is not read.
    pub fn write(&self) -> Option<String> {
        match self {
            LevelFile::Area(area) => Some(area.write()),
            LevelFile::Map(map) => Some(map.write()),
            LevelFile::Kinds(kinds) => Some(kinds.write()),
            LevelFile::Cut(cut) => Some(cut.write()),
            LevelFile::Bake => None,
        }
    }

    /// Whether the file changes the simulation. An area file does when it
    /// has a box, a solid prop or panel, or a link. A map and a cut always
    /// do. Light kinds and bakes never do.
    pub fn changes_sim(&self) -> bool {
        match self {
            LevelFile::Area(area) => area.changes_sim(),
            LevelFile::Map(_) | LevelFile::Cut(_) => true,
            LevelFile::Kinds(_) | LevelFile::Bake => false,
        }
    }

    /// The digest of the file's simulation part, or `None` when the file
    /// does not change the simulation.
    pub fn sim_digest(&self) -> Option<[u8; 32]> {
        match self {
            LevelFile::Area(area) => area.sim_digest(),
            LevelFile::Map(map) => Some(map.sim_digest()),
            LevelFile::Cut(cut) => Some(cut.sim_digest()),
            LevelFile::Kinds(_) | LevelFile::Bake => None,
        }
    }

    /// The capabilities a mod needs for this file at `path`.
    pub fn capabilities(&self, path: &LevelPath) -> Vec<Capability> {
        match self {
            LevelFile::Area(area) => area.capabilities(),
            LevelFile::Map(map) => map.capabilities(),
            _ => vec![path.capability()],
        }
    }
}

/// What a mod's level files need and do, from [`summarize`].
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LevelSummary {
    /// How many level files the mod has.
    pub files: usize,
    /// The capabilities the files need.
    pub needs: BTreeSet<Capability>,
    /// Whether any file changes the simulation.
    pub changes_sim: bool,
}

/// The values of `results`, or all of their errors, one on a line.
pub fn every<T>(results: impl IntoIterator<Item = Result<T, String>>) -> Result<Vec<T>, String> {
    let (mut good, mut errors) = (Vec::new(), Vec::new());
    for result in results {
        match result {
            Ok(value) => good.push(value),
            Err(error) => errors.push(error),
        }
    }
    match errors.is_empty() {
        true => Ok(good),
        false => Err(errors.join("\n")),
    }
}

/// Reads and checks every level file among `paths`, the files of a mod by
/// their paths inside it. `read` gives the bytes of one file. Paths outside
/// the level folders are skipped. The error names every bad file.
pub fn summarize<'a>(
    paths: impl IntoIterator<Item = &'a str>,
    mut read: impl FnMut(&str) -> Result<Vec<u8>, String>,
) -> Result<LevelSummary, String> {
    let mut summary = LevelSummary::default();
    let level_paths = paths
        .into_iter()
        .filter_map(|rel| Some((rel, LevelPath::of(rel)?)));
    let files = level_paths.map(|(rel, path)| {
        let path = path?;
        let bytes = match path.is_read() {
            true => read(rel)?,
            false => Vec::new(),
        };
        let file = LevelFile::read(&path, &bytes).map_err(|error| format!("{rel}: {error}"))?;
        Ok((path, file))
    });
    for (path, file) in every(files)? {
        summary.files += 1;
        summary.needs.extend(file.capabilities(&path));
        summary.changes_sim |= file.changes_sim();
    }
    Ok(summary)
}
