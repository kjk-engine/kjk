//! A Tier-1 mod's power shapes (`powers/*.toml`). Each `[[power]]` entry
//! says that a `spells.2da` row, named by its label, casts as one of the
//! engine's power shapes at a level:
//!
//! ```toml
//! [[power]]
//! row = "STORM_BOLT"
//! shape = "lightning"
//! level = 2
//! ```
//!
//! This module reads the files and checks their form. Which shape names
//! exist and which of them a mod row may take is the engine's
//! (`sim::combat::force::SHAPE_NAMES` and `force::refusal`), and `kjk mod
//! check` reports both.

use std::fs;
use std::path::{Path, PathBuf};

use toml_edit::{DocumentMut, Item, TableLike};
pub use vfs::profile::PowerShape;

/// The keys of one `[[power]]` entry.
const KEYS: [&str; 3] = ["row", "shape", "level"];

/// The power shapes of one `powers/*.toml` file's text, declared by the mod
/// `by`. `display` names the file in errors.
pub fn parse_power_toml(text: &str, display: &str, by: &str) -> Result<Vec<PowerShape>, String> {
    let doc: DocumentMut = text
        .parse()
        .map_err(|err| format!("{display}: invalid TOML: {err}"))?;
    if let Some((key, _)) = doc.iter().find(|(key, _)| *key != "power") {
        return Err(format!(
            "{display}: unknown top-level key `{key}`. Only `[[power]]` entries are allowed"
        ));
    }
    let Some(entries) = doc.get("power") else {
        return Ok(Vec::new());
    };
    let entries = entries
        .as_array_of_tables()
        .ok_or_else(|| format!("{display}: `power` must be an array of tables (`[[power]]`)"))?;
    entries
        .iter()
        .enumerate()
        .map(|(at, entry)| shape(entry, &format!("{display}: power {}", at + 1), by))
        .collect()
}

/// One `[[power]]` entry.
fn shape(entry: &dyn TableLike, display: &str, by: &str) -> Result<PowerShape, String> {
    if let Some((key, _)) = entry.iter().find(|(key, _)| !KEYS.contains(key)) {
        return Err(format!(
            "{display}: unknown key `{key}`. The keys are `row`, `shape` and `level`"
        ));
    }
    let text = |key: &str| {
        entry
            .get(key)
            .and_then(Item::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string)
            .ok_or_else(|| format!("{display}: `{key}` must be a non-empty string"))
    };
    let level = entry
        .get("level")
        .and_then(Item::as_integer)
        .ok_or_else(|| format!("{display}: `level` must be an integer"))?;
    let level = u8::try_from(level)
        .ok()
        .filter(|level| (1..=3).contains(level))
        .ok_or_else(|| format!("{display}: `level` is {level}, but it must be 1, 2 or 3"))?;
    Ok(PowerShape {
        row: text("row")?,
        shape: text("shape")?.to_ascii_lowercase(),
        level,
        by: by.to_string(),
    })
}

/// The `powers/*.toml` files of the mod folder `mod_dir`, as `(relative
/// path, full path)` pairs sorted by name. None when the mod has no
/// `powers` folder.
pub fn power_files(mod_dir: &Path) -> Result<Vec<(String, PathBuf)>, String> {
    toml_files(mod_dir, "powers")
}

/// The `.toml` files directly inside the folder `folder` of the mod folder
/// `mod_dir`, as `(relative path, full path)` pairs sorted by name. None
/// when the mod has no such folder.
pub(crate) fn toml_files(mod_dir: &Path, folder: &str) -> Result<Vec<(String, PathBuf)>, String> {
    let dir = mod_dir.join(folder);
    if !dir.is_dir() {
        return Ok(Vec::new());
    }
    let mut files: Vec<(String, PathBuf)> = fs::read_dir(&dir)
        .map_err(|err| format!("reading {}: {err}", dir.display()))?
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| {
            path.is_file()
                && path
                    .extension()
                    .and_then(|ext| ext.to_str())
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("toml"))
        })
        .filter_map(|path| {
            let name = path.file_name()?.to_str()?.to_string();
            Some((format!("{folder}/{name}"), path))
        })
        .collect();
    files.sort();
    Ok(files)
}

/// Every power shape the mod `by` in `mod_dir` declares, file by file in
/// name order.
pub fn mod_power_shapes(mod_dir: &Path, by: &str) -> Result<Vec<PowerShape>, String> {
    let mut shapes = Vec::new();
    for (rel, full) in power_files(mod_dir)? {
        let text = fs::read_to_string(&full)
            .map_err(|err| format!("reading {}: {err}", full.display()))?;
        shapes.extend(parse_power_toml(&text, &format!("{by}/{rel}"), by)?);
    }
    Ok(shapes)
}

/// Deterministic BLAKE3 digest of all declared `powers/*.toml` power shapes.
pub fn power_shapes_digest(shapes: &[PowerShape]) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"kjk-power-shapes-v1\n");
    for s in shapes {
        for part in [s.by.as_str(), s.row.as_str(), s.shape.as_str()] {
            hasher.update(&(part.len() as u64).to_le_bytes());
            hasher.update(part.as_bytes());
        }
        hasher.update(&[s.level]);
    }
    *hasher.finalize().as_bytes()
}
