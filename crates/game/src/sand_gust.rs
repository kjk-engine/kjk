//! The strong gust that crosses an area's sand now and then, from the ground
//! file's `[sand_gust]` table. A rough trial.
//!
//! One gust does everything: it tears a veil of grains off the crests of
//! the swells (`game_blown_sand`), it fills the boots' prints
//! (`footprints`), and under it single stretches of the ripples sink where
//! they stand. Other crests form there over the next minute. The new crests
//! are the old field bent by up to half a ripple, so they join the crests
//! around them.
//!
//! `sand_maps.wesl` has the same formulas. It redraws the ripples' field, and
//! the game works out the same heights for the feet (`SandFloor::ripple`).

use std::sync::RwLock;

use bevy::math::{IVec2, Vec2, Vec4};
use bevy::prelude::Resource;
use serde::Deserialize;

use crate::area_wind::GUST_SPEED;
use crate::sand_relief::RippleField;

/// The ripples change within this distance of the field's centre, in metres
/// along and across the wind.
pub const LIVE_M: f32 = 16.0;
/// The seconds after a gust reaches a place until its ripples are whole.
pub const SETTLED_S: f32 = 56.0;

/// A ground file's `[sand_gust]` table.
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SandGustToml {
    first_s: f32,
    every_s: f32,
    #[serde(default = "lasts_s")]
    lasts_s: f32,
    #[serde(default = "one")]
    veil: f32,
    #[serde(default = "one")]
    ripples: f32,
}

fn lasts_s() -> f32 {
    9.0
}

fn one() -> f32 {
    1.0
}

/// An area's strong gusts.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SandGust {
    /// The seconds from the area's first frame until the first gust reaches
    /// the ripples' centre, and from one gust to the next.
    pub first_s: f32,
    pub every_s: f32,
    /// How long it blows at one place, in seconds.
    pub lasts_s: f32,
    /// How dense the veil off the crests is.
    pub veil: f32,
    /// The share of the ripples' change, from 0 (none) to 1.
    pub ripples: f32,
    /// The field's samples a metre and its mean height in its own steps.
    pub per_m: f32,
    pub mean_height: f32,
    pub centre: Vec2,
    /// The way it blows, of length 1.
    pub wind: Vec2,
}

impl SandGust {
    pub(crate) fn read(table: SandGustToml, sand: &crate::sand_relief::Sand, wind: [f32; 2]) -> Result<SandGust, String> {
        let wind = Vec2::from_array(wind);
        if wind.length() < 0.1 {
            return Err("`[sand_gust]` needs a `sand_wind`".into());
        }
        if !(table.first_s >= 0.0 && table.every_s >= SETTLED_S + 20.0 && table.lasts_s >= 2.0) {
            return Err(format!("`[sand_gust]`: `first_s` is at least 0, `lasts_s` 2 and `every_s` {}", SETTLED_S + 20.0));
        }
        Ok(SandGust {
            first_s: table.first_s,
            every_s: table.every_s,
            lasts_s: table.lasts_s,
            veil: table.veil.clamp(0.0, 4.0),
            ripples: table.ripples.clamp(0.0, 1.0),
            per_m: sand.per_m,
            mean_height: sand.field.mean(),
            centre: sand.centre,
            wind: wind.normalize(),
        })
    }

    /// The gusts that have reached `at` at `seconds`, less one, and the
    /// seconds since the last of them did.
    pub fn since(&self, at: Vec2, seconds: f32) -> (f32, f32) {
        let along = (at - self.centre).dot(self.wind);
        let run = seconds - self.first_s - along / GUST_SPEED;
        let n = (run / self.every_s).floor();
        (n, run - n * self.every_s)
    }

    /// How hard the gust blows at `at`, from 0 to 1.
    pub fn strength(&self, at: Vec2, seconds: f32) -> f32 {
        let (n, since) = self.since(at, seconds);
        let over = (at - self.centre).dot(self.wind.perp());
        // Its front is no straight line, and it comes in waves.
        let since = since - 0.9 * noise(Vec2::new(over * 0.16, n), 21);
        if n < 0.0 || since < 0.0 {
            return 0.0;
        }
        let waves = 0.68 + 0.32 * smooth(0.25, 0.7, noise(Vec2::new(since * 0.75, over * 0.11 + n * 9.0), 22));
        smooth(0.0, 1.5, since) * (1.0 - smooth(self.lasts_s - 4.0, self.lasts_s, since)) * waves
    }

    /// `strength` averaged over the time from one gust to the next.
    pub fn mean(&self) -> f32 {
        0.84 * (self.lasts_s - 3.0) / self.every_s
    }

    /// Whether some ripples within `LIVE_M` change at `seconds`.
    pub fn changes(&self, seconds: f32) -> bool {
        let run = seconds - self.first_s + 1.5 * LIVE_M / GUST_SPEED;
        self.ripples > 0.0
            && run >= 0.0
            && run.rem_euclid(self.every_s) < SETTLED_S + 3.0 * LIVE_M / GUST_SPEED
    }

    /// `Gust` in `sand_maps.wesl`.
    pub fn row(&self, seconds: f32) -> Vec4 {
        Vec4::new(seconds - self.first_s, self.every_s, self.ripples, 0.0)
    }

    /// The field's height at sample `at` in its own steps, as `gust_field`
    /// in `sand_maps.wesl`.
    pub(crate) fn field(&self, field: &RippleField, at: IVec2, seconds: f32) -> f32 {
        let per_m = self.per_m;
        let still = f32::from(field.at(at));
        let half = Vec2::new(field.width as f32, field.height as f32) * 0.5;
        let p = (at.as_vec2() - half) / per_m;
        let run = seconds - self.first_s - p.x / GUST_SPEED;
        let n = (run / self.every_s).floor();
        let part = patch(p) * self.ripples;
        if n < 0.0 || part <= 0.0 {
            return still;
        }
        let since = run - n * self.every_s;
        let read = |bent: Vec2| {
            let q = (p + bent) * per_m + half;
            let c = q.floor();
            let u = q - c;
            let h = |x, y| f32::from(field.at(c.as_ivec2() + IVec2::new(x, y)));
            let low = h(0, 0) + (h(1, 0) - h(0, 0)) * u.x;
            let high = h(0, 1) + (h(1, 1) - h(0, 1)) * u.x;
            low + (high - low) * u.y
        };
        let flat = self.mean_height;
        let [old, new] = weights(p, part, since);
        flat + (read(bend(p, part, n)) - flat) * old + (read(bend(p, part, n + 1.0)) - flat) * new
    }
}

/// Where the ripples change: patches of a metre or two.
fn patch(p: Vec2) -> f32 {
    let edge = 1.0 - smooth(LIVE_M - 2.5, LIVE_M - 0.7, p.abs().max_element());
    if edge <= 0.0 {
        return 0.0;
    }
    let v = 0.7 * noise(p / Vec2::new(2.3, 1.9), 5) + 0.3 * noise(p / Vec2::new(0.9, 0.8), 6);
    edge * smooth(0.44, 0.67, v)
}

/// How far the field is bent after `n` gusts, in metres.
fn bend(p: Vec2, part: f32, n: f32) -> Vec2 {
    if n < 0.5 {
        return Vec2::ZERO;
    }
    let salt = n as i32 * 2;
    let along = 0.068 * n.rem_euclid(2.0) + 0.05 * (noise(p / Vec2::new(1.3, 1.1), 40 + salt) - 0.5);
    let across = 0.24 * (noise(p / 1.5, 41 + salt) - 0.5);
    part * Vec2::new(along, across)
}

/// How much of the old and of the new ripples stands, `since` seconds after
/// the gust came. Every stretch of crest has a moment of its own.
fn weights(p: Vec2, part: f32, since: f32) -> [f32; 2] {
    let wander = noise(p / Vec2::new(0.7, 0.5), 9);
    let wander2 = noise(p / Vec2::new(0.5, 0.7), 11);
    let own = noise(Vec2::new(p.x / 0.15 + 1.0 * wander, p.y / 0.45 + 0.8 * wander2), 7);
    let own = ((own - 0.12) / 0.76).clamp(0.0, 1.0);
    let from = since - 2.0 - 30.0 * own;
    let sunk = smooth(0.0, 7.0, from);
    let risen = smooth(0.0, 7.0 + 9.0 * noise(p / Vec2::new(0.3, 0.5), 10), from - 2.0);
    let inside = smooth(0.0, 0.3, part);
    let old = (1.0 - risen) * (1.0 - inside) + (1.0 - 0.68 * sunk - 0.32 * risen) * inside;
    [old, risen]
}

fn smooth(lo: f32, hi: f32, v: f32) -> f32 {
    let t = ((v - lo) / (hi - lo)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn hash(at: IVec2, salt: i32) -> f32 {
    let n = at.x.cast_unsigned().wrapping_mul(1_597_334_677)
        ^ at.y.cast_unsigned().wrapping_mul(3_812_015_801)
        ^ salt.cast_unsigned().wrapping_mul(2_798_796_415);
    crate::area_wind::hash(n.cast_signed())
}

fn noise(p: Vec2, salt: i32) -> f32 {
    let c = p.floor();
    let u = p - c;
    let u = u * u * (3.0 - 2.0 * u);
    let c = c.as_ivec2();
    let h = |x, y| hash(c + IVec2::new(x, y), salt);
    let low = h(0, 0) + (h(1, 0) - h(0, 0)) * u.x;
    let high = h(0, 1) + (h(1, 1) - h(0, 1)) * u.x;
    low + (high - low) * u.y
}

/// The gusts of the area that is drawn, and Bevy's wrapped clock at its first
/// frame. A static, because the approved test builds `SandFloor` by hand.
static NOW: RwLock<Option<(SandGust, f32)>> = RwLock::new(None);

/// Starts the clock of an area's gusts, or stops it.
pub(crate) fn start(gust: Option<SandGust>, clock: f32) {
    *NOW.write().unwrap_or_else(std::sync::PoisonError::into_inner) = gust.map(|g| (g, clock));
}

/// The gusts of the area that is drawn, and its own seconds at `clock`.
pub fn at(clock: f32) -> Option<(SandGust, f32)> {
    let now = *NOW.read().unwrap_or_else(std::sync::PoisonError::into_inner);
    now.map(|(g, from)| (g, (clock - from).rem_euclid(3600.0)))
}

/// The gusts now, for the render world.
#[derive(Resource, bevy::render::extract_resource::ExtractResource, Clone, Copy, Debug, Default)]
#[extract_app(bevy::render::RenderApp)]
pub struct SandGustNow(pub Option<(SandGust, f32)>);
