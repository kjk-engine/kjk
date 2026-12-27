//! The lights of an area's fires file (`fires/<area>.toml`): its `[[light]]`
//! tables. `game_fires` draws them as the lights of a fight. A lamp's light
//! (`Glow::fitted`) is drawn as one of the area's fitted lights where those
//! are drawn (`game_render`'s `fitted_lights::live_lamps`), which takes far
//! less of the graphics card's time.

use bevy::prelude::*;

use crate::look_file::{number, vec3};

/// The light that a fire or a lamp throws on what stands round it, in the
/// area's space.
#[derive(Clone, Copy, Debug)]
pub struct Glow {
    pub at: Vec3,
    pub reach: f32,
    pub colour: Vec3,
    pub strength: f32,
    /// How much it flickers.
    pub waver: f32,
    /// How much it lights the air, as a fitted light.
    pub air: f32,
    pub fitted: bool,
}

/// The lights of the fires file `document`. One without a place is left out.
pub fn glows(document: &toml_edit::Table) -> Vec<Glow> {
    (document.get("light"))
        .and_then(toml_edit::Item::as_array_of_tables)
        .into_iter()
        .flatten()
        .filter_map(|entry| {
            let get = |key: &str, or: f32| number(entry, key).unwrap_or(or);
            Some(Glow {
                at: Vec3::from_array(vec3(entry, "at")?),
                reach: get("reach", 8.0).max(0.1),
                colour: Vec3::from_array(vec3(entry, "colour").unwrap_or([1.0, 0.55, 0.2])),
                strength: get("strength", 1.0),
                waver: get("waver", 0.3),
                air: get("air", 1.0),
                fitted: entry.get("fitted").and_then(toml_edit::Item::as_bool) == Some(true),
            })
        })
        .collect()
}
