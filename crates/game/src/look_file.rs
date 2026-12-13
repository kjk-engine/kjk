//! An area's look file: `looks/<module>.toml` in a mod of the profile,
//! which a texture pack, a remaster or a kjk Studio project ships to tune
//! how its area is drawn. The latest mod in the load order that has the
//! file wins, whether it is a mod folder or a packed mod
//! (`Resolver::mod_file`). An area without one is drawn with the defaults.
//! The file is read once per area load, on the loader thread, and kept in
//! `LoadedScene::look`. Never read by `sim`.

use bevy::prelude::*;
use vfs::resolver::Resolver;

/// The look file of `module` from the profile's mods, when one has it. A
/// file that does not read or does not parse is reported and left out.
pub fn load(resolver: &Resolver, module: &str) -> Option<toml_edit::DocumentMut> {
    let module = module.trim().to_ascii_lowercase();
    if module.is_empty() {
        return None;
    }
    let relative = format!("looks/{module}.toml");
    let (name, bytes) = resolver.mod_file(&relative)?;
    let place = format!("mod/{name}/{relative}");
    let text = match bytes.and_then(|bytes| String::from_utf8(bytes).map_err(|e| e.to_string())) {
        Ok(text) => text,
        Err(error) => {
            warn!("look file {place}: {error}");
            return None;
        }
    };
    match text.parse() {
        Ok(document) => {
            info!("look file: {place}");
            Some(document)
        }
        Err(error) => {
            warn!("look file {place}: {error}");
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
