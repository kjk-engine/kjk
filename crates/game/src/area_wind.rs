//! The wind that blows over an area, and its gusts. Everything the wind
//! moves by an area's own files reads it here, so that all of it blows the
//! same way: the cloth (`cloth_wind`) and the sand blown off high edges.
//!
//! The wind is the first of these that the area has: the `wind` of the
//! `[weather]` table of its look file, the `sand_wind` of its ground file,
//! and the `WindPower` of its ARE.
//!
//! A gust is a wave that crosses the area with the wind. `gusts.wesl` works
//! out how strong it is at a place and a time, so every shader that asks
//! gets the same gust. The `[weather]` table may set two numbers of it:
//! `gust_length`, how long a gust is in metres, and `gust_calm`, how much
//! still blows between two gusts, from 0 to 1.

use bevy::prelude::*;

use crate::look_file::{number, vec2};
use crate::viewer::LoadedScene;

/// The gusts of an area whose look file does not set them.
const GUST_LENGTH_M: f32 = 16.0;
const GUST_CALM: f32 = 0.45;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AreaWind {
    /// Game space, metres a second.
    pub wind: Vec2,
    pub gust_length_m: f32,
    pub gust_calm: f32,
}

impl Default for AreaWind {
    fn default() -> AreaWind {
        AreaWind {
            wind: Vec2::ZERO,
            gust_length_m: GUST_LENGTH_M,
            gust_calm: GUST_CALM,
        }
    }
}

impl AreaWind {
    pub fn of(scene: &LoadedScene) -> AreaWind {
        let weather = (scene.look.as_deref())
            .and_then(|look| look.table.get("weather"))
            .and_then(|weather| weather.as_table());
        let sand = || {
            let wind = Vec2::from_array(scene.ground.as_ref()?.ground.sand_wind);
            (wind != Vec2::ZERO).then_some(wind)
        };
        let wind = weather
            .and_then(|table| vec2(table, "wind"))
            .map(Vec2::from_array)
            .or_else(sand)
            .unwrap_or_else(|| {
                Vec2::ONE.normalize() * scene.weather.area.wind.clamp(0, 2) as f32
            });
        let set = |key| weather.and_then(|table| number(table, key));
        AreaWind {
            wind,
            gust_length_m: set("gust_length").map_or(GUST_LENGTH_M, |v| v.clamp(4.0, 500.0)),
            gust_calm: set("gust_calm").map_or(GUST_CALM, |v| v.clamp(0.0, 1.0)),
        }
    }
}
