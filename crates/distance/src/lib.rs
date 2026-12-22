//! The tools of the far view, which is everything a player sees but can never
//! reach (`docs/DISTANCE.md`).
//!
//! - `inspect` reports what a level draws beyond its playable ground, and
//!   draws it from above.
//! - `check` takes pictures all the way round from places a player can
//!   reach, with the original beside the level as a profile's mods draw it.
//!
//! All coordinates are the game's: metres, with Z up. A bearing is in
//! degrees counterclockwise from +X, as the `camera` and `photo on`
//! commands take it.

pub mod area;
pub mod check;
pub mod ground;
pub mod inspect;
pub mod map;
pub mod panorama;
pub mod places;
mod text;

/// The bearing of `way` in degrees, from 0 to 360.
pub fn bearing(way: bevy::math::Vec2) -> f32 {
    way.y.atan2(way.x).to_degrees().rem_euclid(360.0)
}

/// The eight directions' names by bearing. +Y is north, as the area map has
/// it before its own turn.
pub fn side(bearing: f32) -> &'static str {
    const SIDES: [&str; 8] = [
        "east",
        "northeast",
        "north",
        "northwest",
        "west",
        "southwest",
        "south",
        "southeast",
    ];
    SIDES[(bearing.rem_euclid(360.0) / 45.0).round() as usize % 8]
}

/// `value` with one decimal, for the reports.
pub(crate) fn tenth(value: f32) -> f64 {
    (f64::from(value) * 10.0).round() / 10.0
}
