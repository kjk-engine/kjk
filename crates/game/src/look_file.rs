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
/// file exists. A file that does not read or does not parse is reported and
/// left out.
pub fn load(module: &str) -> Option<toml_edit::DocumentMut> {
    let module = module.trim().to_ascii_lowercase();
    if module.is_empty() {
        return None;
    }
    let path = root()?.join("looks").join(format!("{module}.toml"));
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return None,
        Err(error) => {
            warn!("look file {}: {error}", path.display());
            return None;
        }
    };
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
/// integer. A key that holds something else, or a number that is not
/// finite, is reported and left out.
pub fn number(table: &toml_edit::Table, key: &str) -> Option<f32> {
    let value = table.get(key)?.as_value().and_then(finite);
    if value.is_none() {
        warn!("look file: {key} is not a number, its default is kept");
    }
    value
}

/// Three numbers `key` holds in `table` as an array `[x, y, z]`, such as a
/// position. A key that holds anything else is reported and left out.
pub fn vec3(table: &toml_edit::Table, key: &str) -> Option<[f32; 3]> {
    let item = table.get(key)?;
    let value = item
        .as_array()
        .filter(|array| array.len() == 3)
        .and_then(|array| {
            Some([
                finite(array.get(0)?)?,
                finite(array.get(1)?)?,
                finite(array.get(2)?)?,
            ])
        });
    if value.is_none() {
        warn!("look file: {key} is not an array of three numbers, it is left out");
    }
    value
}

/// `value` as a finite number, whether written as a float or an integer.
fn finite(value: &toml_edit::Value) -> Option<f32> {
    value
        .as_float()
        .map(|value| value as f32)
        .or_else(|| value.as_integer().map(|value| value as f32))
        .filter(|value| value.is_finite())
}
