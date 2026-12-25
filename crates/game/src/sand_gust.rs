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
    #[serde(default)]
    gusts_before: u32,
    #[serde(default = "yes")]
    calm_places: bool,
    #[serde(default = "sand_ends_m")]
    sand_ends_m: [f32; 2],
    #[serde(default = "crests_end_m")]
    crests_end_m: [f32; 2],
    #[serde(default = "calm_side_m")]
    calm_side_m: [f32; 2],
    still_at: Option<[f32; 2]>,
    #[serde(default = "still_m")]
    still_m: [f32; 2],
    #[serde(default = "swept_at")]
    swept_at: [f32; 2],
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

fn still_m() -> [f32; 2] {
    [10.0, 20.0]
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
    /// How many gusts have walked the swells before the area starts.
    pub gusts_before: u32,
    /// How far from the ripples' centre, beside it and down the wind, the
    /// flying sand and the smoke of the crests start to end and are gone.
    pub sand_ends_m: Vec2,
    pub crests_end_m: Vec2,
    /// How far to the right of the wind a calm strip starts down the wind from
    /// the centre, and where it is fully calm.
    pub calm_side_m: Vec2,
    /// A place in game space where no sand of the gust flies, such as a cave,
    /// and how far from it the sand starts and is all there. The distances are
    /// below 0 where there is none.
    pub still_at: Vec2,
    pub still_m: Vec2,
    /// The middle of the wide stretch of ripples that every gust sweeps, in
    /// metres along and across the wind from the centre.
    pub swept_at: Vec2,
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
            ("still_m", table.still_m),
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
            gusts_before: table.gusts_before.min(1000),
            sand_ends_m: calm(table.sand_ends_m),
            crests_end_m: calm(table.crests_end_m),
            calm_side_m: calm(table.calm_side_m),
            still_at: Vec2::from_array(table.still_at.unwrap_or_default()),
            still_m: match table.still_at {
                Some(_) => Vec2::from_array(table.still_m),
                None => Vec2::new(-2.0, -1.0),
            },
            swept_at: Vec2::from_array(table.swept_at),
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

    /// How much of gust `n` reaches the ground `over` metres to the side of
    /// the centre, as `strength` has it.
    fn reach(&self, n: f32, over: f32) -> f32 {
        let k = n as i32 * 7;
        let (middle, half) = if n < 0.5 {
            (0.0, 125.0)
        } else {
            ((random(k + 5) - 0.5) * 110.0, 60.0 + 70.0 * random(k + 6))
        };
        let aside = (over - middle).abs() + 9.0 * crate::area_wind::noise(over * 0.21 + n * 3.1);
        1.0 - smooth(0.7 * half, half, aside)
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

    /// How far the last gust has done its work, as `strong_worked` in
    /// `gusts.wesl`.
    pub fn worked(&self, along: f32, over: f32, seconds: f32) -> f32 {
        const SURGE_S: f32 = 3.4;
        let wave = crate::area_wind::noise;
        let (n, since) = self.since(along, seconds);
        if n < 0.0 {
            return 1.0;
        }
        let since = since - 1.3 * wave(over * 0.13 + n * 5.3);
        let surges = ((self.lasts_s - 1.0) / SURGE_S).floor().max(1.0) as i32;
        let worked: f32 = (0..surges)
            .map(|one| {
                let own = one as f32 * 13.7 + n * 41.0;
                let late = 0.9 * wave(over * 0.17 + own)
                    + 0.30 * wave(over * 0.75 + own)
                    + 0.12 * wave(over * 2.6 + own);
                smooth(0.15, 1.35, since - one as f32 * SURGE_S - late)
            })
            .sum();
        worked / surges as f32
    }

    /// The number of the last gust that has reached any part of the ripples'
    /// field.
    pub fn newest(&self, seconds: f32) -> i32 {
        self.since(-1.5 * 32.0, seconds).0 as i32
    }

    /// How far the swells have walked at `y` metres across the wind for a place
    /// `along` metres down it.
    fn done(&self, along: f32, over: f32, seconds: f32, newest: i32) -> f32 {
        let n = self.since(along, seconds).0 as i32;
        match n.cmp(&newest) {
            std::cmp::Ordering::Less => 0.0,
            std::cmp::Ordering::Equal => self.worked(along, over, seconds),
            std::cmp::Ordering::Greater => 1.0,
        }
    }

    /// For each train of swells at `p` (metres along and across the wind): the
    /// way from the trough, the spacing, the size, and how far the swell and
    /// the one up the wind have walked.
    pub fn swells(&self, p: Vec2, seconds: f32) -> [(f32, f32, f32, [f32; 2]); 2] {
        use crate::sand_relief::{PAINTED_CREST, PAINTED_SHADE, SWELL_SPACING_M, SandFloor};
        let newest = self.newest(seconds);
        let walk = Walk::now(self, newest);
        let done = self.done(p.x, p.y, seconds, newest);
        let lines = SandFloor::lines(p);
        std::array::from_fn(|train| {
            let (run, size) = lines[train];
            let spacing = SWELL_SPACING_M[train];
            let shade = PAINTED_SHADE[0] + (PAINTED_SHADE[1] - PAINTED_SHADE[0]) * size;
            let turn = run / spacing - PAINTED_CREST + 1.0 - shade;
            let cell = turn.floor();
            let walked = [cell, cell - 1.0].map(|cell| walk.at(p.y, cell as i32, train, done));
            (turn - cell, spacing, size, walked)
        })
    }

    /// How strong the ripples stand at `p` on the swells that the gusts have
    /// walked, as `blown_form` in `sand_maps.wesl`. `still` is their strength
    /// before any gust.
    pub fn swell_keep(&self, p: Vec2, seconds: f32, still: f32) -> f32 {
        let inside = 1.0 - smooth(26.0, 31.0, p.abs().max_element());
        if self.swell_shade_m <= 0.0 || inside <= 0.0 {
            return still;
        }
        let most = self.swell_shade_m;
        let [large, small] = self.swells(p, seconds).map(|(f, spacing, size, walked)| {
            let own = swell_keep(f, spacing, size, walked[0], most);
            if f * spacing > most {
                own
            } else {
                own.min(swell_keep(f + 1.0, spacing, size, walked[1], most))
            }
        });
        still + (large * small - still) * inside
    }

    /// How far down the wind the edge of the swell at `p` has moved, in metres.
    pub fn edge_moved(&self, p: Vec2, seconds: f32) -> f32 {
        let inside = 1.0 - smooth(26.0, 31.0, p.abs().max_element());
        if self.swell_shade_m <= 0.0 || inside <= 0.0 {
            return 0.0;
        }
        let swells = self.swells(p, seconds);
        let (f, _, _, walked) = swells[usize::from(swells[1].2 > swells[0].2)];
        // Just behind a trough the nearest edge is the one up the wind.
        let q = walked[usize::from(f < 0.3)].rem_euclid(1.0);
        inside * self.swell_shade_m * q * (1.0 - smooth(0.70, 1.0, q))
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

/// `blown_edge` in `ground_compose.wesl`: the ripples' strength.
fn edge_keep(f: f32, size: f32, edge: f32, foot: f32) -> f32 {
    use crate::sand_relief::PAINTED_SHADE;
    let shade = PAINTED_SHADE[0] + (PAINTED_SHADE[1] - PAINTED_SHADE[0]) * size;
    let back = (1.0 - shade + edge).clamp(0.35, 0.97);
    if f < back {
        return 1.0
            - size * (0.16 * (1.0 - smooth(0.04, 0.24, f)) + 0.06 * smooth(back - 0.14, back, f));
    }
    let long = (shade + foot - edge).max(0.08);
    let down = (1.0 - (f - back) / long).max(0.0);
    let fall = 1.0 - down;
    let bare = smooth(0.32, 0.80, 1.4 * size * down) * smooth(0.0, 0.08, fall);
    let keep = (1.0 - size * (0.06 + 0.10 * fall)) * (1.0 - 0.45 * bare);
    if f >= 1.0 {
        1.0 + (keep - 1.0) * smooth(0.0, 0.15, down)
    } else {
        keep
    }
}

/// `blown_swell` in `ground_compose.wesl`: the ripples' strength.
fn swell_keep(f: f32, spacing: f32, size: f32, walked: f32, most: f32) -> f32 {
    let q = walked - walked.floor();
    let fresh = smooth(0.70, 1.0, q);
    let bow = (std::f32::consts::PI * q).sin();
    let foot = most * (0.6 * q - 0.45 * bow * bow) / spacing;
    let old = edge_keep(f, size, most * q / spacing, foot);
    if fresh <= 0.0 {
        return old;
    }
    let grown = edge_keep(f, size, 0.0, 0.0);
    (old + (1.0 - old) * fresh).min(1.0 + (grown - 1.0) * fresh)
}

/// How far the gusts have walked each swell, in rounds (`blown_swell` in
/// `ground_compose.wesl`), before the gust `newest` and after it. It is worked
/// out once a gust.
#[derive(Clone, Debug)]
pub struct Walk {
    of: SandGust,
    pub newest: i32,
    /// How many gusts are in `sums`.
    count: i32,
    /// The rounds that each swell of each train has walked as a whole.
    sums: Vec<f32>,
    /// The table for the shader: a row for each swell, the large train first.
    pub table: Vec<[f32; 2]>,
}

impl Walk {
    pub const ROWS: usize = 134;
    pub const CELLS: usize = 16;
    const STEP_M: f32 = 0.5;
    const FROM_M: f32 = -33.0;
    const FIRST: i32 = -10;
    /// Chooses which swell walks in which gust. With this one the swell beside
    /// the Dune Sea's first view goes on for more than ten gusts.
    const SEED: i32 = 7392;

    /// The table while gust `newest` is the last that came.
    pub fn now(gust: &SandGust, newest: i32) -> std::sync::Arc<Walk> {
        static KEPT: RwLock<Option<std::sync::Arc<Walk>>> = RwLock::new(None);
        let kept = (KEPT.read())
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        if let Some(walk) = &kept
            && walk.of == *gust
            && walk.newest == newest
        {
            return walk.clone();
        }
        let before = kept.filter(|walk| walk.of == *gust && walk.newest < newest);
        let walk = std::sync::Arc::new(Walk::after(gust, newest, before.as_deref()));
        *KEPT
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(walk.clone());
        walk
    }

    fn after(gust: &SandGust, newest: i32, before: Option<&Walk>) -> Walk {
        let cells = 2 * Walk::CELLS;
        let (mut count, mut sums) = before.map_or_else(
            || (0, vec![0.0; cells * Walk::ROWS]),
            |walk| (walk.count, walk.sums.clone()),
        );
        let salt = |gusts: i32, row: usize| Walk::SEED + 16 * gusts + 8 * (row / Walk::CELLS) as i32;
        let cell = |row: usize| (row % Walk::CELLS) as i32 + Walk::FIRST;
        let over = |i: usize| Walk::FROM_M + Walk::STEP_M * i as f32;
        let bent = |sums: &[f32], gusts: i32| -> Vec<f32> {
            // Each gust also bends the edge anew.
            let share = if gusts > 0 { 0.42 } else { 0.0 };
            (0..cells * Walk::ROWS)
                .map(|at| {
                    let (row, i) = (at / Walk::ROWS, at % Walk::ROWS);
                    let place = Vec2::new(over(i) / 6.5, cell(row) as f32);
                    (sums[at] + share * (noise(place, salt(gusts, row) + 1) - 0.5)).max(0.0)
                })
                .collect()
        };
        let after = gust.gusts_before as i32 + newest + 1;
        let earlier = (after - 1).max(gust.gusts_before as i32);
        let mut old = None;
        while count < after {
            if count == earlier {
                old = Some(bent(&sums, count));
            }
            for (row, line) in sums.chunks_mut(Walk::ROWS).enumerate() {
                let own = hash(IVec2::new(cell(row), 7), salt(count, row));
                let step = 0.20 * smooth(0.12, 0.75, own);
                for (i, sum) in line.iter_mut().enumerate() {
                    let n = count - gust.gusts_before as i32;
                    *sum += step * if n < 0 { 1.0 } else { gust.reach(n as f32, over(i)) };
                }
            }
            count += 1;
        }
        let new = bent(&sums, count);
        let old = old.unwrap_or_else(|| new.clone());
        Walk {
            of: *gust,
            newest,
            count,
            sums,
            table: old.into_iter().zip(new).map(|(old, new)| [old, new]).collect(),
        }
    }

    fn at(&self, y: f32, cell: i32, train: usize, done: f32) -> f32 {
        let at = (y - Walk::FROM_M) / Walk::STEP_M;
        let i = at.floor();
        let row = (cell - Walk::FIRST).clamp(0, Walk::CELLS as i32 - 1) as usize;
        let line = (row + Walk::CELLS * train) * Walk::ROWS;
        let texel = |i: f32| self.table[line + (i as usize).min(Walk::ROWS - 1)];
        let (a, b, u) = (texel(i), texel(i + 1.0), at - i);
        let [old, new] = [0, 1].map(|n| a[n] + (b[n] - a[n]) * u);
        old + (new - old) * done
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

/// The gusts of the area that is drawn.
#[derive(Clone, Copy)]
struct Now {
    gust: SandGust,
    /// Bevy's wrapped clock at the area's first frame, and when it was last
    /// read.
    from: f32,
    last: f32,
    /// How often the clock has started again since.
    turns: f32,
}

impl Now {
    /// After how many seconds Bevy's clock starts again.
    const TURN_S: f32 = 3600.0;

    fn turns(&self, clock: f32) -> f32 {
        // It has started again when it stands far before the last reading.
        if clock < self.last - 0.5 * Now::TURN_S {
            self.turns + 1.0
        } else {
            self.turns
        }
    }

    /// The area's own seconds at `clock`, which never start again.
    fn seconds(&self, clock: f32) -> f32 {
        (clock - self.from + self.turns(clock) * Now::TURN_S).max(0.0)
    }
}

/// A static, because the approved test builds `SandFloor` by hand.
static NOW: RwLock<Option<Now>> = RwLock::new(None);

/// Starts the clock of an area's gusts, or stops it.
pub(crate) fn start(gust: Option<SandGust>, clock: f32) {
    *NOW.write()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = gust.map(|gust| Now {
        gust,
        from: clock,
        last: clock,
        turns: 0.0,
    });
}

/// Notes the clock of a new frame.
pub(crate) fn tick(clock: f32) {
    let mut now = NOW
        .write()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(now) = now.as_mut() {
        now.turns = now.turns(clock);
        now.last = clock;
    }
}

/// The gusts of the area that is drawn, and its own seconds at `clock`.
pub fn at(clock: f32) -> Option<(SandGust, f32)> {
    let now = *NOW
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    now.map(|now| (now.gust, now.seconds(clock)))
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_areas_seconds_go_on_when_the_clock_starts_again() {
        let mut now = Now {
            gust: gust(),
            from: 3500.0,
            last: 3500.0,
            turns: 0.0,
        };
        let mut before = 0.0;
        for frame in 1..=800 {
            let clock = (3500.0 + 10.0 * frame as f32) % Now::TURN_S;
            let seconds = now.seconds(clock);
            assert!((seconds - before - 10.0).abs() < 0.01, "at {clock}: {seconds}");
            now.turns = now.turns(clock);
            now.last = clock;
            before = seconds;
        }
    }

    #[test]
    fn a_table_is_the_same_whether_gusts_came_one_by_one_or_at_once() {
        let gust = gust();
        let mut walk = Walk::after(&gust, -1, None);
        assert!(walk.table.iter().all(|both| *both == [0.0; 2]));
        for newest in 0..30 {
            let old: Vec<f32> = walk.table.iter().map(|both| both[1]).collect();
            walk = Walk::after(&gust, newest, Some(&walk));
            assert!(walk.table.iter().zip(&old).all(|(both, old)| both[0] == *old));
        }
        assert_eq!(walk.table, Walk::after(&gust, 29, None).table);
    }

    fn gust() -> SandGust {
        SandGust {
            first_s: 30.0,
            every_s: 110.0,
            lasts_s: 12.0,
            veil: 1.0,
            ripples: 1.0,
            swell_shade_m: 1.3,
            gusts_before: 0,
            sand_ends_m: Vec2::from_array(sand_ends_m()),
            crests_end_m: Vec2::from_array(crests_end_m()),
            calm_side_m: Vec2::from_array(calm_side_m()),
            still_at: Vec2::ZERO,
            still_m: Vec2::new(-2.0, -1.0),
            swept_at: Vec2::from_array(swept_at()),
            per_m: 128.0,
            mean_height: 20000.0,
            centre: Vec2::ZERO,
            wind: Vec2::new(-0.94, 0.34).normalize(),
        }
    }
}
