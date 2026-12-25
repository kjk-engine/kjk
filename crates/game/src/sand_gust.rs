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
/// How far a swept stretch lies over the field's mean height, in the field's
/// own steps.
const SWEPT: f32 = 1700.0;
/// Two distances that no place of an area reaches.
const NEVER_M: Vec2 = Vec2::new(1.0e6, 2.0e6);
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
    #[serde(default)]
    swell_shade_m: f32,
}

fn lasts_s() -> f32 {
    9.0
}

fn one() -> f32 {
    1.0
}

fn yes() -> bool {
    true
}

// The Dune Sea's own numbers, which follow the place of the sandcrawler and of
// the first view.
fn sand_ends_m() -> [f32; 2] {
    [42.0, 58.0]
}

fn crests_end_m() -> [f32; 2] {
    [24.0, 38.0]
}

fn calm_side_m() -> [f32; 2] {
    [11.0, 20.0]
}

fn swept_at() -> [f32; 2] {
    [2.65, -2.85]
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
    /// The most that the gusts move the edge of a swell's painted shade, in
    /// metres.
    pub swell_shade_m: f32,
    /// The field's samples a metre and its mean height in its own steps.
    pub per_m: f32,
    pub mean_height: f32,
    pub centre: Vec2,
    /// The way it blows, of length 1.
    pub wind: Vec2,
}

impl SandGust {
    pub(crate) fn read(
        table: SandGustToml,
        sand: &crate::sand_relief::Sand,
        wind: [f32; 2],
    ) -> Result<SandGust, String> {
        let wind = Vec2::from_array(wind);
        if wind.length() < 0.1 {
            return Err("`[sand_gust]` needs a `sand_wind`".into());
        }
        if !(table.first_s >= 0.0 && table.every_s >= SETTLED_S + 20.0 && table.lasts_s >= 2.0) {
            return Err(format!(
                "`[sand_gust]`: `first_s` is at least 0, `lasts_s` 2 and `every_s` {}",
                SETTLED_S + 20.0
            ));
        }
        for (key, [from, to]) in [
            ("sand_ends_m", table.sand_ends_m),
            ("crests_end_m", table.crests_end_m),
            ("calm_side_m", table.calm_side_m),
        ] {
            if from >= to {
                return Err(format!(
                    "`[sand_gust]`: `{key}` is two distances, the second past the first"
                ));
            }
        }
        let calm = |[from, to]: [f32; 2]| {
            if table.calm_places {
                Vec2::new(from, to)
            } else {
                NEVER_M
            }
        };
        Ok(SandGust {
            first_s: table.first_s,
            every_s: table.every_s,
            lasts_s: table.lasts_s,
            veil: table.veil.clamp(0.0, 4.0),
            ripples: table.ripples.clamp(0.0, 1.0),
            swell_shade_m: table.swell_shade_m.clamp(0.0, 2.5),
            per_m: sand.per_m,
            mean_height: sand.field.mean(),
            centre: sand.centre,
            wind: wind.normalize(),
        })
    }

    /// The area's seconds at which gust `n` reaches the ripples' centre, as
    /// `strong_when` in `gusts.wesl`.
    fn when(&self, n: f32) -> f32 {
        let late = if n > 0.5 {
            0.22 * self.every_s * random(n as i32 * 7 + 3)
        } else {
            0.0
        };
        self.first_s + n * self.every_s + late
    }

    /// The number of the last gust that reached a place `along` metres down
    /// the wind from the centre, and the seconds since it did.
    fn since(&self, along: f32, seconds: f32) -> (f32, f32) {
        let run = seconds - along / GUST_SPEED;
        let mut n = ((run - self.first_s) / self.every_s).floor();
        if run < self.when(n) {
            n -= 1.0;
        }
        (n, run - self.when(n))
    }

    /// How hard the gust blows at `at`, from 0 to 1, as `strong_gust` in
    /// `gusts.wesl`.
    pub fn strength(&self, at: Vec2, seconds: f32) -> f32 {
        self.blows(at, seconds, false)
    }

    /// `strength`, or how hard the gust would blow at `at` if it were as wide
    /// as the area.
    fn blows(&self, at: Vec2, seconds: f32, everywhere: bool) -> f32 {
        let rel = at - self.centre;
        let over = rel.dot(self.wind.perp());
        let (n, since) = self.since(rel.dot(self.wind), seconds);
        if n < 0.0 {
            return 0.0;
        }
        let k = n as i32 * 7;
        let wave = crate::area_wind::noise;
        let since = since - 1.3 * wave(over * 0.13 + n * 5.3);
        if since <= 0.0 || since >= self.lasts_s {
            return 0.0;
        }
        let (force, middle, half) = if n < 0.5 {
            (1.0, 0.0, 125.0)
        } else {
            (
                0.62 + 0.38 * random(k + 4),
                (random(k + 5) - 0.5) * 110.0,
                60.0 + 70.0 * random(k + 6),
            )
        };
        let aside = (over - middle).abs() + 9.0 * wave(over * 0.21 + n * 3.1);
        let aside = if everywhere {
            1.0
        } else {
            1.0 - smooth(0.7 * half, half, aside)
        };
        let waves = wave(since * 0.8 + 0.6 * (over * 0.17).sin() + n * 11.0);
        let waves = 0.82 + 0.18 * smooth(0.25, 0.7, waves);
        let front = (-since * 0.6).exp();
        let profile =
            smooth(0.0, 0.9, since) * (1.0 - smooth(self.lasts_s - 3.5, self.lasts_s, since));
        force * aside * profile * (waves + (1.0 - waves) * front)
    }

    /// How much of a surge passes `at`, from 0 to 1, as `strong_surge` in
    /// `gusts.wesl`.
    pub fn surge(&self, at: Vec2, seconds: f32) -> f32 {
        const SURGE_S: f32 = 3.4;
        let wave = crate::area_wind::noise;
        let rel = at - self.centre;
        let over = rel.dot(self.wind.perp());
        let (n, since) = self.since(rel.dot(self.wind), seconds);
        let since = since - 1.3 * wave(over * 0.13 + n * 5.3);
        if n < 0.0 || since <= 0.0 {
            return 0.0;
        }
        let last = (since / SURGE_S).floor();
        [last, last - 1.0]
            .into_iter()
            .filter(|one| *one >= 0.0)
            .map(|one| {
                let own = one * 13.7 + n * 41.0;
                let late = 0.9 * wave(over * 0.17 + own)
                    + 0.30 * wave(over * 0.75 + own)
                    + 0.12 * wave(over * 2.6 + own);
                let t = since - one * SURGE_S - late;
                // The first one is no thicker than the others, and dies more
                // slowly.
                let (most, dies) = if one < 0.5 { (0.80, 0.85) } else { (1.0, 0.62) };
                let force = most * (0.72 + 0.28 * wave(over * 0.06 + own + 5.0));
                force * smooth(0.0, 0.45, t) * (-(t - 0.75).max(0.0) / dies).exp()
            })
            .fold(0.0, f32::max)
    }

    /// How hard a dune's crest at `at` smokes. The far crests catch one after
    /// the other, the farthest first, each some seconds before the next.
    pub fn smoke(&self, at: Vec2, seconds: f32) -> f32 {
        let rel = at - self.centre;
        let along = rel.dot(self.wind);
        let at = self.seen_from(at);
        let grown = self.grown(at, seconds, false);
        let across = rel.dot(self.wind.perp());
        // Before something large, such as the crawler, a crest would lay a strip
        // of dust along its foot.
        let past = |ends: Vec2, far: f32| smooth(ends.x, ends.y, far);
        let far = past(self.crests_end_m, rel.length()) * smooth(-35.0, -12.0, along);
        let rise = past(self.calm_side_m, -across) * smooth(-6.0, 5.0, along);
        // The high crests far off to the side stand clear of it.
        let clear = smooth(45.0, 60.0, across);
        let open = (1.0 - far * (1.0 - clear)) * (1.0 - rise);
        // Their plume stays low, where it is thick and golden. Thin sand before
        // the sky looks white.
        grown * (0.55 + 0.45 * self.surge(at, seconds)) * open * (1.0 - 0.42 * clear * far)
    }

    /// Where the gust's front is when it takes the sand up at `at`. Far up the
    /// wind that is later than it passes there, as `smoke` says.
    fn seen_from(&self, at: Vec2) -> Vec2 {
        let along = (at - self.centre).dot(self.wind);
        let seen = if along < -40.0 {
            0.3 * (along + 40.0) - 40.0
        } else {
            along
        };
        at + self.wind * (seen - along)
    }

    /// It takes the wind some seconds to raise the sand to its full height.
    fn grown(&self, at: Vec2, seconds: f32, everywhere: bool) -> f32 {
        let blows = |ago: f32| self.blows(at, seconds - ago, everywhere);
        0.4 * blows(0.0) + 0.3 * blows(1.2) + 0.3 * blows(2.4)
    }

    /// How hard the high edge at `at`, of a rock or a roof, smokes. It starts
    /// with the dunes' crests around it. Every gust reaches it, and the calm
    /// places of the open sand do not count up there.
    pub fn smoke_off_edge(&self, at: Vec2, seconds: f32) -> f32 {
        let at = self.seen_from(at);
        self.grown(at, seconds, true) * (0.55 + 0.45 * self.surge(at, seconds))
    }

    /// `strength` averaged over the time from one gust to the next.
    pub fn mean(&self) -> f32 {
        0.62 * (self.lasts_s - 3.0) / self.every_s
    }

    /// Whether some ripples within `LIVE_M` change at `seconds`.
    pub fn changes(&self, seconds: f32) -> bool {
        let cross = 1.5 * LIVE_M / GUST_SPEED;
        let (n, since) = self.since(0.0, seconds + cross);
        self.ripples > 0.0 && n >= 0.0 && since < SETTLED_S + 2.0 * cross
    }

    /// Whether the shade of some swell on the ripples' field changes at
    /// `seconds`.
    pub fn moves_shade(&self, seconds: f32) -> bool {
        let cross = 1.5 * 32.0 / GUST_SPEED;
        let (n, since) = self.since(0.0, seconds + cross);
        self.swell_shade_m > 0.0 && n >= 0.0 && since < self.lasts_s + 1.3 + 2.0 * cross
    }

    /// `StrongGust` in `gusts.wesl`.
    pub fn rows(&self, seconds: f32) -> [Vec4; 2] {
        [
            Vec4::new(self.centre.x, self.centre.y, self.wind.x, self.wind.y),
            Vec4::new(seconds, self.first_s, self.every_s, self.lasts_s),
        ]
    }

    /// What the cloth's shader reads (`cloth_wind.wesl`): the seconds since
    /// the last gust's front passed the world's origin, its force, and how
    /// long it lasts.
    pub fn front(&self, seconds: f32) -> [f32; 3] {
        let (n, since) = self.since(0.0, seconds);
        let force = if n < 0.0 {
            0.0
        } else if n < 0.5 {
            1.0
        } else {
            0.62 + 0.38 * random(n as i32 * 7 + 4)
        };
        [
            since + self.centre.dot(self.wind) / GUST_SPEED,
            force,
            self.lasts_s,
        ]
    }

    /// How much of gust `n` reaches the ground `over` metres to the side of
    /// the centre, as `strong_reach` in `gusts.wesl`.
    fn reach(n: f32, over: f32) -> f32 {
        let k = n as i32 * 7;
        let (middle, half) = if n < 0.5 {
            (0.0, 125.0)
        } else {
            ((random(k + 5) - 0.5) * 110.0, 60.0 + 70.0 * random(k + 6))
        };
        let aside = (over - middle).abs() + 9.0 * crate::area_wind::noise(over * 0.21 + n * 3.1);
        1.0 - smooth(0.7 * half, half, aside)
    }

    /// How strong the ripples stand at `p` on the swells whose shade the gusts
    /// moved, as `blown_form` in `sand_maps.wesl`. `still` is their strength
    /// before any gust.
    pub(crate) fn swell_keep(&self, p: Vec2, seconds: f32, still: f32) -> f32 {
        use crate::sand_relief::{SWELL_SPACING_M, SandFloor};
        let (n, since) = self.since(p.x, seconds);
        let inside = 1.0 - smooth(26.0, 31.0, p.abs().max_element());
        if self.swell_shade_m <= 0.0 || n < 0.0 || inside <= 0.0 {
            return still;
        }
        let since = since - 1.3 * crate::area_wind::noise(p.y * 0.13 + n * 5.3);
        let now = smooth(0.6, self.lasts_s - 2.0, since);
        let [large, small] = SandFloor::lines(p);
        let keep = |(run, size): (f32, f32), train: usize| {
            self.train_keep(run, SWELL_SPACING_M[train], size, p.y, train, n, now)
        };
        still + (keep(large, 0) * keep(small, 1) - still) * inside
    }

    /// The strength in `blown_train`.
    #[allow(clippy::too_many_arguments)]
    fn train_keep(
        &self,
        run: f32,
        spacing: f32,
        whole: f32,
        y: f32,
        train: usize,
        last: f32,
        now: f32,
    ) -> f32 {
        use crate::sand_relief::{PAINTED_CREST, PAINTED_SHADE};
        let shade = PAINTED_SHADE[0] + (PAINTED_SHADE[1] - PAINTED_SHADE[0]) * whole;
        let turn = run / spacing - PAINTED_CREST + 1.0 - shade;
        let cell = turn.floor();
        let swell = |f: f32, cell: f32| {
            let [edge, foot, grown] = self.moved(y, cell, train, last, now);
            let size = (whole * (1.0 + grown)).min(1.0);
            let back = (1.0 - shade + edge / spacing).clamp(0.35, 0.97);
            let long = (shade + (foot - edge) / spacing).max(0.08);
            if f < back {
                return 1.0
                    - size
                        * (0.16 * (1.0 - smooth(0.04, 0.24, f))
                            + 0.06 * smooth(back - 0.14, back, f));
            }
            let down = (1.0 - (f - back) / long).max(0.0);
            let fall = 1.0 - down;
            let bare = smooth(0.32, 0.80, 1.4 * size * down) * smooth(0.0, 0.08, fall);
            (1.0 - size * (0.06 + 0.10 * fall)) * (1.0 - 0.45 * bare)
        };
        let f = turn - cell;
        let own = swell(f, cell);
        if f * spacing > self.swell_shade_m {
            return own;
        }
        own.min(swell(f + 1.0, cell - 1.0))
    }

    /// `swell_moved` in `sand_maps.wesl`, without the sharpness.
    fn moved(&self, y: f32, cell: f32, train: usize, last: f32, now: f32) -> [f32; 3] {
        let most = self.swell_shade_m;
        let mut moved = [0.0; 3];
        for k in 0..=last as i32 {
            let salt = 500 + 16 * k + 8 * train as i32;
            let at = |metres: f32, salt: i32| noise(Vec2::new(y / metres, cell), salt);
            let blown = Self::reach(k as f32, y) * if k == last as i32 { now } else { 1.0 };
            let pull = 0.65 * blown * smooth(0.30, 0.55, at(6.0, salt));
            if pull <= 0.0 {
                continue;
            }
            let edge = (1.55 * at(3.7, salt + 1) - 0.35).clamp(-0.35, 1.0)
                + 0.22 * (at(1.1, salt + 2) - 0.5);
            let foot = 1.2 * at(4.5, salt + 3) - 0.3;
            let goal = [most * edge, most * foot, 0.52 * at(5.0, salt + 4) - 0.30];
            for (moved, goal) in moved.iter_mut().zip(goal) {
                *moved += (goal - *moved) * pull;
            }
        }
        moved
    }

    /// The field's height at sample `at` in its own steps, as `gust_field`
    /// in `sand_maps.wesl`.
    pub(crate) fn field(&self, field: &RippleField, at: IVec2, seconds: f32) -> f32 {
        let per_m = self.per_m;
        let still = f32::from(field.at(at));
        let half = Vec2::new(field.width as f32, field.height as f32) * 0.5;
        let p = (at.as_vec2() - half) / per_m;
        let (n, since) = self.since(p.x, seconds);
        let part = patch(p, self.swept_at) * self.ripples;
        if n < 0.0 || part <= 0.0 {
            return still;
        }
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
        let [old, new, fine] = weights(p, part, since);
        // The hollows fill, so a swept stretch lies as high as the crests' backs.
        flat + SWEPT * 50.0 * fine
            + (read(bend(p, part, n)) - flat) * old
            + (read(bend(p, part, n + 1.0)) - flat) * new
            + (read(finer(p) - p) - flat) * fine
    }
}

/// Where the ripples change: wide stretches with torn edges that follow the
/// crests. Between them the old ripples stand.
fn patch(p: Vec2, swept_at: Vec2) -> f32 {
    let edge = 1.0 - smooth(LIVE_M - 2.5, LIVE_M - 0.7, p.abs().max_element());
    if edge <= 0.0 {
        return 0.0;
    }
    // Groups of old ripples stand inside them too.
    let stays = 0.8 * noise(p / Vec2::new(2.1, 2.4), 463) + 0.2 * noise(p / Vec2::new(0.35, 1.2), 8);
    let v = 0.58 * noise(p / Vec2::new(5.0, 4.0), 3608)
        + 0.27 * noise(p / Vec2::new(1.7, 1.9), 6)
        + 0.15 * noise(p / Vec2::new(0.30, 1.3), 5);
    // One wide stretch in the open always goes.
    let off = (p - swept_at) / Vec2::new(2.0, 2.7);
    let wide = 1.0 - smooth(0.88, 1.01, off.length() + 0.9 * (v - 0.5));
    edge * (smooth(0.47, 0.61, v) * (1.0 - smooth(0.55, 0.67, stays))).max(wide)
}

/// How far the field is bent after `n` gusts, in metres.
fn bend(p: Vec2, part: f32, n: f32) -> Vec2 {
    if n < 0.5 {
        return Vec2::ZERO;
    }
    let salt = n as i32 * 2;
    let along =
        0.068 * n.rem_euclid(2.0) + 0.05 * (noise(p / Vec2::new(2.0, 2.4), 40 + salt) - 0.5);
    let across = 0.30 * (noise(p / 3.0, 41 + salt) - 0.5);
    part * Vec2::new(along, across)
}

/// Where the small fresh ripples of a swept stretch are read in the field: the
/// same ripples, 3 times finer, and mirrored so that they stay near its middle.
fn finer(p: Vec2) -> Vec2 {
    let q = p * 3.0 / 20.0;
    (q - 2.0 * (q * 0.5 + 0.5).floor()).abs() * 20.0 - 10.0
}

/// How much of the old and of the new ripples stands, `since` seconds after
/// the gust came. Every stretch of crest has a moment of its own.
fn weights(p: Vec2, part: f32, since: f32) -> [f32; 3] {
    let wander = noise(p / Vec2::new(0.7, 0.5), 9);
    let wander2 = noise(p / Vec2::new(0.5, 0.7), 11);
    let own = noise(
        Vec2::new(p.x / 0.55 + 1.0 * wander, p.y / 1.10 + 0.8 * wander2),
        7,
    );
    let own = ((own - 0.12) / 0.76).clamp(0.0, 1.0);
    let sunk = smooth(0.0, 3.5, since - 0.8 - 4.5 * own);
    let late = noise(p / Vec2::new(1.6, 2.2), 10);
    let risen = smooth(0.0, 13.0, since - 7.0 - 9.0 * late);
    let inside = smooth(0.0, 0.9, part);
    let old = (1.0 - risen) * (1.0 - inside) + (1.0 - 0.91 * sunk - 0.09 * risen) * inside;
    [old, risen, 0.02 * sunk * (1.0 - risen) * inside]
}

use crate::area_wind::hash as random;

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
    *NOW.write()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = gust.map(|g| (g, clock));
}

/// The gusts of the area that is drawn, and its own seconds at `clock`.
pub fn at(clock: f32) -> Option<(SandGust, f32)> {
    let now = *NOW
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    now.map(|(g, from)| (g, (clock - from).rem_euclid(3600.0)))
}

/// Where characters stand on the sand, in game X and Y.
static STANDS: RwLock<Vec<Vec2>> = RwLock::new(Vec::new());

pub(crate) fn stand(at: impl Iterator<Item = Vec2>) {
    let mut stands = STANDS
        .write()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    stands.clear();
    stands.extend(at);
}

/// The four characters nearest to `near`, with 1 in w for each that there is.
pub fn standing(near: Vec2) -> [Vec4; 4] {
    let stands = STANDS
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut all: Vec<Vec2> = stands.clone();
    all.sort_by(|a, b| {
        a.distance_squared(near)
            .total_cmp(&b.distance_squared(near))
    });
    std::array::from_fn(|n| {
        all.get(n)
            .map_or(Vec4::ZERO, |p| Vec4::new(p.x, p.y, 0.0, 1.0))
    })
}

/// The gusts now, for the render world.
#[derive(
    Resource, bevy::render::extract_resource::ExtractResource, Clone, Copy, Debug, Default,
)]
#[extract_app(bevy::render::RenderApp)]
pub struct SandGustNow(pub Option<(SandGust, f32)>);
