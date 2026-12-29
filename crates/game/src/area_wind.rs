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
/// How fast a gust crosses the area, in metres a second. As in `gusts.wesl`.
pub const GUST_SPEED: f32 = 6.5;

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

fn weather(scene: &LoadedScene) -> Option<&toml_edit::Table> {
    scene.look.as_deref()?.table.get("weather")?.as_table()
}

/// The wind that the area's look file or its ground file sets.
fn set_by_area(scene: &LoadedScene) -> Option<Vec2> {
    let sand = || {
        let wind = Vec2::from_array(scene.ground.as_ref()?.ground.sand_wind);
        (wind != Vec2::ZERO).then_some(wind)
    };
    weather(scene)
        .and_then(|table| vec2(table, "wind"))
        .map(Vec2::from_array)
        .or_else(sand)
}

impl AreaWind {
    pub fn of(scene: &LoadedScene) -> AreaWind {
        let weather = weather(scene);
        let wind = set_by_area(scene)
            .unwrap_or_else(|| Vec2::ONE.normalize() * scene.weather.area.wind.clamp(0, 2) as f32);
        let set = |key| weather.and_then(|table| number(table, key));
        AreaWind {
            wind,
            gust_length_m: set("gust_length").map_or(GUST_LENGTH_M, |v| v.clamp(4.0, 500.0)),
            gust_calm: set("gust_calm").map_or(GUST_CALM, |v| v.clamp(0.0, 1.0)),
        }
    }
}

/// The wind of an area's plants, as `grass.wesl` reads it: xy its way times
/// the area's `WindPower`, z the length of the area's gusts and w how much
/// blows between two of them. z is 0 where the plants have gusts of their own
/// (`flora::Wind::shared`).
pub fn of_plants(scene: &LoadedScene) -> Vec4 {
    let grass = scene.grass.as_ref();
    let power = grass.map_or(1.0, |grass| grass.wind);
    let even = Vec2::ONE.normalize();
    let flora = grass.and_then(|grass| grass.flora.as_ref());
    let shared = flora.and_then(|flora| flora.wind.shared);
    if !shared.unwrap_or_else(|| set_by_area(scene).is_some()) {
        return (even * power).extend(0.0).extend(0.0);
    }
    let own = AreaWind::of(scene);
    (own.wind.normalize_or(even) * power)
        .extend(own.gust_length_m)
        .extend(own.gust_calm)
}

impl AreaWind {
    /// How strong the gust is at `at` (game space) and `seconds`, from 0 to
    /// 1. The same as `gust_at` of `gusts.wesl`.
    pub fn gust(&self, at: Vec2, seconds: f32) -> f32 {
        let way = self.wind.normalize_or_zero();
        let over = at.x * way.y - at.y * way.x;
        let wave = (at.dot(way) - seconds * GUST_SPEED) / self.gust_length_m;
        let t = ((noise(wave + 0.35 * (over * 0.13).sin()) - 0.35) / 0.45).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    }
}

/// A random number from 0 to 1 for `n`, the same as in `gusts.wesl`.
pub fn hash(n: i32) -> f32 {
    let mut x = n
        .cast_unsigned()
        .wrapping_mul(747_796_405)
        .wrapping_add(2_891_336_453);
    x = ((x >> ((x >> 28) + 4)) ^ x).wrapping_mul(277_803_737);
    x = (x >> 22) ^ x;
    (x >> 8) as f32 / 16_777_216.0
}

/// Smooth noise from 0 to 1, the same as in `gusts.wesl`.
pub fn noise(x: f32) -> f32 {
    let cell = x.floor();
    let u = x - cell;
    let (a, b) = (hash(cell as i32), hash(cell as i32 + 1));
    a + (b - a) * u * u * (3.0 - 2.0 * u)
}
