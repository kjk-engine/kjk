//! An area's look file: `<KJK_REMASTER>/looks/<module>.toml`, which a
//! texture pack or a remaster ships to tune how its area is drawn. Without
//! `KJK_REMASTER`, or without a file for the area, every area is drawn with
//! the defaults. Never read by `sim`.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use bevy::prelude::*;

/// The folder `KJK_REMASTER` names, when it is set and not empty.
pub fn root() -> Option<&'static Path> {
    static ROOT: OnceLock<Option<PathBuf>> = OnceLock::new();
    ROOT.get_or_init(|| {
        std::env::var_os("KJK_REMASTER")
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
    })
    .as_deref()
}

/// The look file of `module`, read anew, when `KJK_REMASTER` is set and the
/// file exists. A file that does not parse is reported and left out.
pub fn load(module: &str) -> Option<toml_edit::DocumentMut> {
    let module = module.trim().to_ascii_lowercase();
    if module.is_empty() {
        return None;
    }
    let path = root()?.join("looks").join(format!("{module}.toml"));
    let text = std::fs::read_to_string(&path).ok()?;
    match text.parse() {
        Ok(document) => {
            info!("look file: {}", path.display());
            Some(document)
        }
        Err(error) => {
            warn!("look file {}: {error}", path.display());
            None
        }
    }
}

/// The number `key` holds in `table`, whether written as a float or as an
/// integer.
pub fn number(table: &toml_edit::Table, key: &str) -> Option<f32> {
    let item = table.get(key)?;
    item.as_float()
        .map(|value| value as f32)
        .or_else(|| item.as_integer().map(|value| value as f32))
}
