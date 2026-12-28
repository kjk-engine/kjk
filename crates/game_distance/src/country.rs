//! Green country: rounded hills, rivers in valleys they have cut, and grass
//! whose colour follows the shape of the ground (`distance_file::Hills`,
//! `River`, `Cover`).

use bevy::math::{Vec2, Vec3};
use kjk_game::distance_file::{Cliff, Cover, Land, Mound, Open, Shape};

use crate::land::{noise, smooth};

/// A smooth field from -1 to 1 whose slopes are as smooth as itself.
fn swell(p: Vec2, seed: u32) -> f32 {
    let cell = p.floor();
    let t = p - cell;
    let s = t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
    let lean = |dx: f32, dy: f32| {
        let corner = cell + Vec2::new(dx, dy);
        // The field of `noise` holds one random number at each whole place.
        let way = Vec2::from_angle(noise(corner, seed) * std::f32::consts::TAU * 2.0);
        way.dot(t - Vec2::new(dx, dy))
    };
    let low = lean(0.0, 0.0) + (lean(1.0, 0.0) - lean(0.0, 0.0)) * s.x;
    let high = lean(0.0, 1.0) + (lean(1.0, 1.0) - lean(0.0, 1.0)) * s.x;
    (low + (high - low) * s.y) * 1.55
}

/// 0 in a fold and about 1 on the back between two folds. `sharp` is how
/// narrow the fold is.
fn back(p: Vec2, seed: u32, sharp: f32) -> f32 {
    let v = swell(p, seed);
    ((v * v + sharp * sharp).sqrt() - sharp) * 1.7
}

/// The height of rounded hills: broad backs, with smaller spurs and folds on
/// their flanks that end in the valleys.
pub fn hills(shape: &Shape, p: Vec2, seed: u32) -> f32 {
    let wide = (shape.length_m[0] + shape.length_m[1]) * 0.5;
    let uneven = (shape.length_m[1] - shape.length_m[0]) / wide;
    // The hills lie across `wind`, longer than they are wide.
    let along = Vec2::from_array(shape.wind)
        .normalize_or(Vec2::new(0.45, 0.89))
        .perp();
    let bend = Vec2::new(
        noise(p / (wide * 1.9), seed + 1) - 0.5,
        noise(p / (wide * 1.9), seed + 2) - 0.5,
    );
    let q = p + bend * wide * (0.9 + 0.9 * uneven);
    let q = Vec2::new(q.dot(along) / 1.55, q.perp_dot(along)) / wide;
    let main = back(q, seed + 3, 0.30);
    let spurs = back(q * 2.23 + bend * 0.8, seed + 4, 0.24);
    // Folds are deepest half way up and leave the tops round.
    let flank = main * (1.35 - main).max(0.0) * 1.6;
    let shape_of = main * 0.95 + flank * 0.30 * (spurs - 0.25);
    let tall = noise(p / (wide * 2.2), seed + 6);
    let tall =
        shape.height_m[0] + (shape.height_m[1] - shape.height_m[0]) * smooth(tall * 1.5 - 0.25);
    shape_of.max(0.0) * tall
}

/// How high `mound` stands over the plain at `p`.
pub fn mound(mound: &Mound, p: Vec2, seed: u32) -> f32 {
    let [long, wide] = mound.size_m.map(|m| m.max(20.0) * 0.5);
    let from = p - Vec2::from_array(mound.at);
    if from.length() > long.max(wide) * 1.5 {
        return 0.0;
    }
    let bend = Vec2::new(
        noise(p / (wide * 1.3), seed + 1) - 0.5,
        noise(p / (wide * 1.3), seed + 2) - 0.5,
    );
    let q = Vec2::from_angle(-mound.turn.to_radians()).rotate(from + bend * wide * 0.7);
    let out = (q / Vec2::new(long, wide)).length();
    let dome = smooth(1.0 - out);
    let main = dome * (1.0 + 0.25 * (1.0 - dome));
    // The folds run down from the crest.
    let spurs = back(q / (wide * 0.62) + bend, seed + 3, 0.24);
    let flank = dome * (1.0 - dome) * 4.0;
    // The crest rises and falls along its length.
    let crest = 0.90 + 0.20 * noise(Vec2::new(q.x / (wide * 1.4), 0.5), seed + 4);
    (main * crest + flank * 0.20 * mound.folds * (spurs - 0.45)).max(0.0) * mound.height_m
}

/// A cliff with the way it faces.
pub struct Wall<'a> {
    pub cliff: &'a Cliff,
    /// To the right along its foot, and back from it.
    pub right: Vec2,
    back: Vec2,
    seed: u32,
}

impl Wall<'_> {
    pub fn all(land: &Land, middle: Vec2) -> Vec<Wall<'_>> {
        (land.cliffs.iter().enumerate())
            .map(|(n, cliff)| {
                let back = (Vec2::from_array(cliff.at) - middle).normalize_or(Vec2::X);
                let back = Vec2::from_angle(cliff.turn.to_radians()).rotate(back);
                Wall {
                    cliff,
                    right: -back.perp(),
                    back,
                    seed: land.seed.wrapping_add(500 + 20 * n as u32),
                }
            })
            .collect()
    }

    /// The place `along` metres to the right of the middle of the foot, and
    /// `back` metres behind the wall there.
    pub fn place(&self, along: f32, back: f32) -> Vec2 {
        Vec2::from_array(self.cliff.at) + self.right * along + self.back * (self.line(along) + back)
    }

    /// How far back the wall stands at `along`: its folds, and the notch of a
    /// waterfall.
    fn line(&self, along: f32) -> f32 {
        let one = |across: f32, k: u32| noise(Vec2::new(along / across, 0.5), self.seed + k);
        let bow = along / (self.cliff.wide_m * 0.5).max(1.0);
        let notch = if self.cliff.fall_m > 0.0 {
            let off = along - self.fall_along();
            16.0 * (-(off / self.cliff.fall_m).powi(2)).exp()
        } else {
            0.0
        };
        150.0 * (one(260.0, 1) - 0.5) + 66.0 * (one(74.0, 2) - 0.5) + 170.0 * bow * bow + notch
    }

    pub fn fall_along(&self) -> f32 {
        self.cliff.fall_at.clamp(-0.8, 0.8) * self.cliff.wide_m * 0.5
    }

    /// The height over the plain at `p`, and how much of the place is bare
    /// wall.
    pub fn at(&self, p: Vec2) -> (f32, f32) {
        let from = p - Vec2::from_array(self.cliff.at);
        let (along, behind) = (from.dot(self.right), from.dot(self.back));
        let half = self.cliff.wide_m * 0.5;
        let deep = self.cliff.deep_m.max(50.0);
        if along.abs() > half * 1.05 || behind < -520.0 || behind > deep + 520.0 {
            return (0.0, 0.0);
        }
        // Its top is almost level, and its ends sink into the land.
        let ends = smooth((1.0 - along.abs() / half) / 0.16);
        let one = |across: f32, k: u32| noise(Vec2::new(along / across, 3.5), self.seed + k);
        let uneven = 0.93 + 0.10 * one(420.0, 3) + 0.04 * (one(70.0, 4) - 0.5);
        let high = self.cliff.height_m * ends * uneven;
        let back = behind - self.line(along);
        const THICK_M: f32 = 26.0;
        let up = back / THICK_M;
        // A slope of fallen earth and grass leads up to the foot.
        let foot = 0.20 * smooth(1.0 + back / 130.0);
        let wall = foot + (1.0 - foot) * smooth(up);
        let sinks = 1.0 - smooth((back - THICK_M) / deep);
        let bare = smooth((up + 0.20) / 0.25) * smooth((1.10 - up) / 0.22);
        (high * wall * sinks, bare * smooth((high - 8.0) / 16.0))
    }
}

/// How high the land may stand so that a river's bends show (`Open`).
pub struct Sight {
    eye: Vec3,
    /// For each way round, the distance of the water seen there and its rise
    /// over run. Beside a bend that rise grows, so the land climbs again.
    ways: Vec<Vec<(f32, f32)>>,
}

const SIGHT_WAYS: usize = 1440;

impl Sight {
    fn new(river: &River, open: &Open) -> Sight {
        let eye = Vec3::from_array(open.eye);
        let mut ways = vec![Vec::new(); SIGHT_WAYS];
        // Beside a bend the land may rise again, so far each way.
        const ASIDE: i32 = 24;
        const RISES: f32 = 0.0011;
        for step in &river.steps {
            for side in [-0.7, 0.0, 0.7] {
                let at = step.at + step.way.perp() * step.half * side - eye.truncate();
                let away = at.length();
                if !(60.0..open.to_m).contains(&away) {
                    continue;
                }
                let turn = at.to_angle().rem_euclid(std::f32::consts::TAU);
                let way = (turn / std::f32::consts::TAU * SIGHT_WAYS as f32) as i32;
                for aside in -ASIDE..=ASIDE {
                    let to = (way + aside).rem_euclid(SIGHT_WAYS as i32) as usize;
                    let slope = (step.z - eye.z) / away + RISES * aside.abs() as f32;
                    ways[to].push((away, slope));
                }
            }
        }
        Sight { eye, ways }
    }

    /// The highest that the land may stand at `p`.
    pub fn most(&self, p: Vec2) -> Option<f32> {
        let from = p - self.eye.truncate();
        let away = from.length();
        let turn = from.to_angle().rem_euclid(std::f32::consts::TAU) / std::f32::consts::TAU;
        let way = ((turn * SIGHT_WAYS as f32) as usize).min(SIGHT_WAYS - 1);
        (self.ways[way].iter())
            .filter(|(water, _)| *water > away + 12.0)
            // The mesh strays from the land by up to 2 pixels.
            .map(|(_, slope)| self.eye.z + slope * away - 0.7 - 0.0024 * away)
            .min_by(f32::total_cmp)
    }
}

/// How much higher than the base the plain lies `from_edge` metres out.
pub fn rise(curve: &[[f32; 2]], from_edge: f32) -> f32 {
    let Some(first) = curve.first() else {
        return 0.0;
    };
    if from_edge <= first[0] {
        return first[1];
    }
    for pair in curve.windows(2) {
        let ([a, za], [b, zb]) = (pair[0], pair[1]);
        if from_edge < b {
            return za + (zb - za) * (from_edge - a) / (b - a);
        }
    }
    curve[curve.len() - 1][1]
}

/// A place on a river's middle line: where it is, half its width, the height
/// of its water, and how hard it bends (above 0 to the left).
#[derive(Clone, Copy)]
struct Step {
    at: Vec2,
    half: f32,
    z: f32,
    bends: f32,
    way: Vec2,
}

pub struct River {
    steps: Vec<Step>,
    /// The middle and the reach of each run of `RUN` steps.
    runs: Vec<(Vec2, f32)>,
    valley_m: f32,
    bluff_m: f32,
    seed: u32,
    /// The middle of the area that sees it.
    middle: Vec2,
    open: Option<Open>,
}

const RUN: usize = 16;

/// How far a river's valley reaches into high or low land at most, beyond
/// `valley_m`.
const MOST_SIDE_M: f32 = 520.0;

/// What a river does to a place.
pub struct Cut {
    pub z: f32,
    /// How much of the place is a bare wall of earth.
    pub earth: f32,
    /// The metres to the water's edge, below 0 in the water.
    pub off: f32,
}

impl River {
    /// The rivers of `land` around an area with its middle at `middle`.
    pub fn all(land: &Land, middle: Vec2) -> Vec<River> {
        (land.rivers.iter().enumerate())
            .map(|(n, river)| {
                let line = &river.line;
                let get = |i: isize| line[i.clamp(0, line.len() as isize - 1) as usize];
                let mut steps: Vec<Step> = Vec::new();
                for i in 0..line.len() as isize - 1 {
                    let [a, b, c, d] = [get(i - 1), get(i), get(i + 1), get(i + 2)];
                    let long = Vec2::new(c[0] - b[0], c[1] - b[1]).length();
                    let count = (long / b[2].clamp(4.0, 10.0)).ceil().max(1.0) as usize;
                    for k in 0..count {
                        let t = k as f32 / count as f32;
                        let smoothed = |m: usize| {
                            0.5 * (2.0 * b[m]
                                + (c[m] - a[m]) * t
                                + (2.0 * a[m] - 5.0 * b[m] + 4.0 * c[m] - d[m]) * t * t
                                + (3.0 * b[m] - a[m] - 3.0 * c[m] + d[m]) * t * t * t)
                        };
                        steps.push(Step {
                            at: Vec2::new(smoothed(0), smoothed(1)),
                            half: smoothed(2).max(1.0),
                            // The water never runs up between two places.
                            z: b[3] + (c[3] - b[3]) * t,
                            bends: 0.0,
                            way: Vec2::X,
                        });
                    }
                }
                let count = steps.len();
                for i in 0..count {
                    let (a, c) = (i.saturating_sub(6), (i + 6).min(count - 1));
                    let (into, out) = (steps[i].at - steps[a].at, steps[c].at - steps[i].at);
                    steps[i].way = (into + out).normalize_or(Vec2::X);
                    steps[i].bends = into
                        .normalize_or(steps[i].way)
                        .perp_dot(out.normalize_or(steps[i].way));
                }
                // A bend starts and ends slowly, so its walls do not step.
                let bends: Vec<f32> = (0..count)
                    .map(|i| {
                        let beside = i.saturating_sub(12)..(i + 13).min(count);
                        let wide = beside.len() as f32;
                        steps[beside].iter().map(|s| s.bends).sum::<f32>() / wide
                    })
                    .collect();
                for (step, bends) in steps.iter_mut().zip(bends) {
                    step.bends = bends;
                }
                let runs = (steps.chunks(RUN))
                    .map(|run| {
                        let middle = run.iter().map(|s| s.at).sum::<Vec2>() / run.len() as f32;
                        let reach = (run.iter())
                            .map(|s| s.at.distance(middle) + s.half)
                            .fold(0.0, f32::max);
                        (middle, reach)
                    })
                    .collect();
                River {
                    steps,
                    runs,
                    valley_m: river.valley_m,
                    bluff_m: river.bluff_m,
                    seed: land.seed.wrapping_add(300 + 20 * n as u32),
                    middle,
                    open: river.open,
                }
            })
            .collect()
    }

    pub fn sight(&self) -> Option<Sight> {
        self.open.as_ref().map(|open| Sight::new(self, open))
    }

    /// How far out a river still changes the land.
    fn reach(&self) -> f32 {
        self.valley_m * 1.9 + MOST_SIDE_M
    }

    /// The land's height at `p`, which is `z` without the river.
    pub fn cut(&self, p: Vec2, z: f32) -> Option<Cut> {
        // The nearest place on the line, and the height of all the water round
        // it. Where two bends lie close to each other, the land between them
        // goes over from the height of one to that of the other, and so does
        // the water in a bend that is narrower than the river is wide.
        let mut near = f32::MAX;
        let mut here = (0, 0.0);
        let (mut heights, mut outer, mut behind, mut weights) = (0.0, 0.0, 0.0, 0.0);
        for (n, (middle, reach)) in self.runs.iter().enumerate() {
            if middle.distance(p) - reach > self.reach() {
                continue;
            }
            for i in n * RUN..((n + 1) * RUN).min(self.steps.len() - 1) {
                let (a, b) = (self.steps[i], self.steps[i + 1]);
                let along = b.at - a.at;
                let t = ((p - a.at).dot(along) / along.length_squared().max(0.01)).clamp(0.0, 1.0);
                let off = p.distance(a.at + along * t) - (a.half + (b.half - a.half) * t);
                if off < near {
                    (near, here) = (off, (i, t));
                }
                let weight = along.length() / (off.max(0.0) + 4.0).powi(4);
                heights += weight * (a.z + (b.z - a.z) * t);
                // The outer side of a bend lies against the hill, and the
                // inner side has flat meadows.
                let across = a.way.perp_dot(p - a.at);
                let bends = a.bends + (b.bends - a.bends) * t;
                outer += weight * smooth((-across.signum() * bends) * 2.2 + 0.10);
                let out = (a.at - self.middle).normalize_or(Vec2::X);
                behind += weight * (p - a.at).normalize_or(out).dot(out);
                weights += weight;
            }
        }
        if near == f32::MAX {
            return None;
        }
        let (step, next, t) = (self.steps[here.0], self.steps[here.0 + 1], here.1);
        let half = step.half + (next.half - step.half) * t;
        let water = heights / weights;
        let outer = outer / weights;
        // Walls stand on the far bank, where they face the area. On the near
        // one they would hide the water.
        let behind = smooth((behind / weights + 0.05) / 0.45);
        let off = near;
        let off = off + (noise(p / (half * 2.4), self.seed) - 0.5) * half * 0.45;
        if off <= 0.0 {
            return Some(Cut {
                z: water,
                earth: 0.0,
                off,
            });
        }
        if off > self.reach() {
            return Some(Cut { z, earth: 0.0, off });
        }
        let broken = smooth((noise(p / 260.0, self.seed + 1) - 0.40) / 0.16);
        let ragged = 0.75 + 0.5 * noise(p / 95.0, self.seed + 2);
        let valley = self.valley_m * ragged * (1.45 - 1.0 * outer);
        let floor = water + 0.35 * smooth(off / 5.0) + 0.012 * off;
        // Where a bend has cut into the land, its bank is a high shoulder.
        let shoulder = floor + self.bluff_m * (0.75 + 0.7 * noise(p / 160.0, self.seed + 5));
        let raised = behind * outer * broken * smooth(1.0 - (off - 60.0) / 260.0);
        let z = z + (z.max(shoulder) - z) * raised;
        // A high hill needs a long slope down to the river. Land that lies
        // lower than the water falls away from it more gently still.
        let side = ((z - floor) * 2.6).max((floor - z) * 11.0);
        let wide_m = valley + side.min(MOST_SIDE_M);
        let slope = floor + (z - floor) * smooth(off / wide_m);
        let steep = behind * outer * broken * smooth((z - floor) / 12.0);
        if self.bluff_m <= 0.0 || steep <= 0.0 {
            return Some(Cut {
                z: slope,
                earth: 0.0,
                off,
            });
        }
        let foot = 5.0 + 9.0 * noise(p / 31.0, self.seed + 3);
        // Wider rivers lie farther out, where the land's grid is coarser.
        let wide = 6.0 + 5.0 * noise(p / 17.0, self.seed + 4) + 0.25 * half;
        let up = (off - foot) / wide;
        let high =
            ((z - floor) * 0.80).min(self.bluff_m * (0.6 + 0.6 * noise(p / 160.0, self.seed + 5)));
        let wall = floor + high * smooth(up);
        let wall = wall + (z - wall).max(0.0) * smooth((off - foot - wide) / valley.max(40.0));
        let earth = steep * smooth((up + 0.25) / 0.3) * smooth((1.08 - up) / 0.2);
        Some(Cut {
            z: slope + (slope.max(wall) - slope) * steep,
            earth: earth * smooth((high - 3.0) / 4.0),
            off,
        })
    }
}

/// How rain has furrowed a slope that leans toward `lean`, from -1 in a furrow
/// to 1 on the rib beside it. The furrows are about `wide` metres apart and run
/// down the slope.
pub fn furrows(p: Vec2, lean: Vec2, wide: f32, seed: u32) -> f32 {
    let across = lean.normalize_or(Vec2::X).perp();
    let q = p / wide;
    let cell = q.floor();
    let (mut sum, mut weights) = (0.0, 0.0);
    for i in 0..16 {
        let corner = cell + Vec2::new((i % 4) as f32 - 1.0, (i / 4) as f32 - 1.0);
        let place = corner + 0.2 + 0.6 * Vec2::new(noise(corner, seed), noise(corner, seed + 1));
        let from = q - place;
        let weight = (-2.4 * from.length_squared()).exp();
        let phase = from.dot(across) * std::f32::consts::TAU + 6.0 * noise(corner, seed + 2);
        sum += weight * phase.cos();
        weights += weight;
    }
    sum / weights.max(1e-4)
}

/// What the shape of the ground says about the grass on it.
pub struct Lie {
    /// How far the place lies over what is round it, as a slope: over 0 on a
    /// crest and below 0 in a hollow.
    pub over: f32,
    /// The same for a wider round.
    pub over_wide: f32,
    /// How much more than level ground it faces the sun's side.
    pub sunny: f32,
    /// The metres to the nearest water.
    pub off: f32,
    /// How far it is from the area's own ground.
    pub near_m: f32,
    /// How much riper it is than the rest (`Mound::ripe`).
    pub ripe: f32,
}

/// The colour of the grass at `p` (stored levels).
pub fn grass(cover: &Cover, p: Vec2, lie: &Lie, seed: u32) -> [f32; 3] {
    let drift = cover.drift_m;
    // Drifts run into each other, longer than they are wide.
    let bend = noise(p / (drift * 2.1), seed + 71) - 0.5;
    let q = Vec2::new(p.x * 0.5 + p.y * 0.2, p.y - p.x * 0.35) / drift + bend * 1.3;
    let patch = 0.6 * noise(q, seed + 72) + 0.4 * noise(q * 2.7 + 5.0, seed + 73);
    let wet = (1.0 - lie.off / (drift * 0.9)).clamp(0.0, 1.0);
    // 0 is a hollow and 1 is a crest. Dry crests and slopes that face the sun ripen, and folds stay green.
    let ripe =
        0.42 + cover.ripe + lie.ripe + 0.9 * lie.over + 4.2 * lie.over_wide + 1.35 * (patch - 0.5)
            - 0.42 * wet;
    let ripe = (ripe + 0.45 * lie.sunny).clamp(0.0, 1.0);
    let mix = |a: [f32; 3], b: [f32; 3], t: f32| -> [f32; 3] {
        std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
    };
    let own = if ripe < 0.5 {
        mix(cover.low, cover.slope, smooth(ripe * 2.0))
    } else {
        mix(cover.slope, cover.high, smooth(ripe * 2.0 - 1.0))
    };
    let ragged = 0.7 + 0.6 * noise(p / 70.0, seed + 74);
    mix(
        cover.near,
        own,
        smooth(lie.near_m / (cover.near_m * ragged).max(1.0)),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use kjk_game::distance_file::Distance;

    fn river() -> River {
        let file = Distance::parse(
            "[land]\nreach_m = 1000\nbase_m = 0\ncolour = [0.5, 0.5, 0.5]\n\
             [[land.river]]\nvalley_m = 60\nbluff_m = 12\n\
             line = [[0, 0, 10, 0], [300, 0, 10, 6], [600, 200, 10, 12]]",
        )
        .expect("the file reads");
        River::all(
            file.land.as_ref().expect("it has land"),
            Vec2::new(0.0, 500.0),
        )
        .remove(0)
    }

    #[test]
    fn a_river_lies_at_its_height_and_leaves_far_hills_alone() {
        let river = river();
        // The line curves between its points, so the middle comes from the river.
        for step in &river.steps {
            let water = river.cut(step.at, 40.0).expect("near");
            assert!(water.off < 0.0, "off {} at {}", water.off, step.at);
            assert!(
                (water.z - step.z).abs() < 0.6,
                "z {} at {}",
                water.z,
                step.at
            );
        }
        let hill = river.cut(Vec2::new(150.0, -900.0), 40.0);
        assert!(hill.is_none_or(|cut| (cut.z - 40.0).abs() < 1e-3));
    }

    #[test]
    fn the_land_beside_a_river_has_no_steps() {
        let river = river();
        let mut last = None;
        for i in 0..2400 {
            let at = Vec2::new(420.0, -400.0 + i as f32 * 0.5);
            let z = river.cut(at, 30.0).map_or(30.0, |cut| cut.z);
            if let Some(last) = last {
                let step: f32 = z - last;
                assert!(step.abs() < 1.6, "a step of {step} m at {at}");
            }
            last = Some(z);
        }
    }

    #[test]
    fn land_before_a_bend_stays_under_the_line_of_sight() {
        let mut river = river();
        assert!(river.sight().is_none());
        let eye = Vec3::new(300.0, -600.0, 3.0);
        river.open = Some(Open {
            eye: eye.to_array(),
            to_m: 900.0,
        });
        let sight = river.sight().expect("it has an eye");
        let bend = river.steps[river.steps.len() / 2];
        let half_way = eye.truncate().lerp(bend.at, 0.5);
        let most = sight.most(half_way).expect("water lies behind it");
        assert!(most < eye.z + (bend.z - eye.z) * 0.5 + 0.1, "most {most}");
        // Nothing holds the land behind the river, or behind the eye.
        assert!(sight.most(bend.at + Vec2::new(0.0, 200.0)).is_none());
        assert!(sight.most(Vec2::new(300.0, -900.0)).is_none());
    }

    #[test]
    fn a_mound_stands_at_its_place_and_a_cliff_faces_the_area() {
        let file = Distance::parse(
            "[land]\nreach_m = 5000\nbase_m = 0\ncolour = [0.5, 0.5, 0.5]\n\
             [[land.mound]]\nat = [900, 0]\nheight_m = 60\nsize_m = [500, 300]\n\
             [[land.cliff]]\nat = [0, 3000]\nheight_m = 100\nwide_m = 900\ndeep_m = 600\n\
             colour = [0.8, 0.7, 0.6]",
        )
        .expect("the file reads");
        let land = file.land.as_ref().expect("it has land");
        let top = mound(&land.mounds[0], Vec2::new(900.0, 0.0), 1);
        assert!((25.0..95.0).contains(&top), "top {top}");
        assert_eq!(mound(&land.mounds[0], Vec2::new(0.0, 0.0), 1), 0.0);
        let walls = Wall::all(land, Vec2::ZERO);
        let before = walls[0].at(walls[0].place(0.0, -200.0));
        let behind = walls[0].at(walls[0].place(0.0, 60.0));
        assert_eq!(before.0, 0.0);
        assert!(behind.0 > 40.0, "behind {}", behind.0);
    }

    #[test]
    fn the_plain_rises_along_its_curve() {
        let curve = [[0.0, 0.0], [100.0, 10.0], [300.0, 50.0]];
        assert_eq!(rise(&curve, -5.0), 0.0);
        assert_eq!(rise(&curve, 200.0), 30.0);
        assert_eq!(rise(&curve, 900.0), 50.0);
        assert_eq!(rise(&[], 900.0), 0.0);
    }
}
