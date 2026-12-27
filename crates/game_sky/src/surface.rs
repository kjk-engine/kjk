//! The face of a moon that is only seen, made once as a picture: its basins
//! with their dark plains, its craters and their rays. The box's shader
//! (`sky_dome.wesl`) then reads the picture once for each pixel and lights it
//! from where the sun stands, so a moving sun makes nothing again.
//!
//! The picture shows the half that faces the eye, as seen from far away. Red
//! and green hold how steeply the ground rises to the right and up, blue how
//! bright it is, and alpha how much of it is a dark plain.

/// The numbers of the sky file that a face is made from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Surface {
    pub seed: u32,
    /// The share of the face that dark plains cover, about.
    pub plains: f32,
    /// How many craters, against the Earth's moon.
    pub craters: f32,
    /// How high the ground stands, against the Earth's moon.
    pub relief: f32,
    /// How far time has worn the craters down, from 0 to 1.
    pub wear: f32,
    /// How many long, fine cracks run through its ice. 0 is a moon of rock.
    pub cracks: f32,
}

/// The slope that a full red or green stands for (`SLOPE` in the shader).
const SLOPE: f32 = 1.0;
/// Blue is the brightness divided by this (`BRIGHTEST` in the shader).
const BRIGHTEST: f32 = 2.0;

fn hash(mut v: u32) -> u32 {
    v = (v ^ (v >> 16)).wrapping_mul(0x7feb_352d);
    v = (v ^ (v >> 15)).wrapping_mul(0x846c_a68b);
    v ^ (v >> 16)
}

/// Numbers from 0 to 1 that follow from a seed.
struct Dice(u32);

impl Dice {
    fn roll(&mut self) -> f32 {
        self.0 = self.0.wrapping_add(0x9e37_79b9);
        hash(self.0) as f32 / u32::MAX as f32
    }

    /// A place on the half that faces the eye, and a little beyond its edge.
    fn place(&mut self) -> [f32; 3] {
        let z = self.roll() * 1.15 - 0.15;
        let turn = self.roll() * std::f32::consts::TAU;
        let r = (1.0 - z * z).max(0.0).sqrt();
        [r * turn.cos(), r * turn.sin(), z]
    }
}

fn smooth(from: f32, to: f32, x: f32) -> f32 {
    let t = ((x - from) / (to - from)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// Gradient noise, about -1 to 1.
fn noise(p: [f32; 3], seed: u32) -> f32 {
    let cell = p.map(f32::floor);
    let at = [p[0] - cell[0], p[1] - cell[1], p[2] - cell[2]];
    let ease = at.map(|t| t * t * t * (t * (t * 6.0 - 15.0) + 10.0));
    let mut sum = 0.0;
    for corner in 0..8u32 {
        let step = [corner & 1, (corner >> 1) & 1, corner >> 2];
        let mut mixed = seed;
        let mut weight = 1.0;
        for axis in 0..3 {
            mixed = hash(mixed ^ (cell[axis] as i32 + step[axis] as i32) as u32);
            weight *= if step[axis] == 1 {
                ease[axis]
            } else {
                1.0 - ease[axis]
            };
        }
        let away = |axis: usize| at[axis] - step[axis] as f32;
        let side = |bit: u32, value: f32| if mixed & bit == 0 { value } else { -value };
        let slope = match mixed % 3 {
            0 => side(8, away(0)) + side(16, away(1)),
            1 => side(8, away(1)) + side(16, away(2)),
            _ => side(8, away(2)) + side(16, away(0)),
        };
        sum += weight * slope;
    }
    sum
}

fn layers(p: [f32; 3], count: u32, seed: u32) -> f32 {
    let (mut sum, mut size, mut share) = (0.0, 1.0, 0.5);
    for layer in 0..count {
        sum += share * noise(p.map(|v| v * size), seed.wrapping_add(layer * 101));
        size *= 2.03;
        share *= 0.5;
    }
    sum
}

/// What the picture is made from, for each of its texels.
#[derive(Clone, Copy, Default)]
struct Ground {
    height: f32,
    bright: f32,
    plain: f32,
}

struct Crater {
    middle: [f32; 3],
    radius: f32,
    /// 0 for one that is worn down, 1 for a fresh one.
    fresh: f32,
    rays: bool,
    seed: u32,
}

/// The way of the texel (`x`, `y`) from the moon's middle.
fn place_of(x: usize, y: usize, size: usize) -> [f32; 3] {
    let along = |i: usize| (i as f32 + 0.5) / size as f32 * 2.0 - 1.0;
    let (x, y) = (along(x), -along(y));
    let r = x.hypot(y);
    if r < 1.0 {
        [x, y, (1.0 - r * r).sqrt()]
    } else {
        [x / r, y / r, 0.0]
    }
}

/// Hands each row of `ground` to `make`, on all the processor's cores.
fn each_texel(ground: &mut [Ground], size: usize, make: impl Fn([f32; 3], &mut Ground) + Sync) {
    let threads = std::thread::available_parallelism().map_or(4, |count| count.get());
    let rows = size.div_ceil(threads);
    std::thread::scope(|scope| {
        for (part, chunk) in ground.chunks_mut(rows * size).enumerate() {
            let make = &make;
            scope.spawn(move || {
                for (i, texel) in chunk.iter_mut().enumerate() {
                    make(place_of(i % size, part * rows + i / size, size), texel);
                }
            });
        }
    });
}

/// Digs `crater` into the ground: a bowl, or a flat floor with a peak in a
/// wide one, a rim, the ground it threw out, and its rays.
fn dig(ground: &mut [Ground], size: usize, crater: &Crater, relief: f32) {
    let reach = crater.radius * if crater.rays { 14.0 } else { 2.4 };
    let texel = |v: f32| ((v + 1.0) * 0.5 * size as f32).clamp(0.0, size as f32) as usize;
    let [cx, cy, cz] = crater.middle;
    let r = crater.radius;
    let wide = smooth(0.03, 0.10, r);
    let depth = r * mix(0.34, 0.13, wide) * mix(0.30, 1.0, crater.fresh);
    let rim = depth * 0.28;
    // Two ways along the ground, to tell the rays apart by their turn.
    let side = {
        let long = cx.hypot(cz).max(1e-4);
        [cz / long, 0.0, -cx / long]
    };
    let up = [
        cy * side[2] - cz * side[1],
        cz * side[0] - cx * side[2],
        cx * side[1] - cy * side[0],
    ];
    for y in texel(-cy - reach)..texel(-cy + reach) {
        for x in texel(cx - reach)..texel(cx + reach) {
            let p = place_of(x, y, size);
            let off = [p[0] - cx, p[1] - cy, p[2] - cz];
            let far = (off[0] * off[0] + off[1] * off[1] + off[2] * off[2]).sqrt();
            let mut d = far / r;
            if far > reach {
                continue;
            }
            let ground = &mut ground[y * size + x];
            let round = |v: [f32; 3]| v[0] * off[0] + v[1] * off[1] + v[2] * off[2];
            let (a, b) = (round(side) / far.max(1e-5), round(up) / far.max(1e-5));
            // No rim is a perfect circle.
            d *= 1.0 + 0.10 * noise([a * 2.2, b * 2.2, 0.5], crater.seed);
            if d < 2.4 {
                let bowl = mix(d * d, smooth(0.55, 1.0, d), wide) - 1.0;
                let peak = wide * 0.35 * (1.0 - smooth(0.0, 0.22, d));
                let inside = depth * (bowl + peak) + rim;
                let outside = rim * ((2.4 - d) / 1.4).max(0.0).powi(3);
                ground.height += relief * if d < 1.0 { inside } else { outside };
                let wall = smooth(0.55, 0.9, d) * (1.0 - smooth(1.0, 1.5, d));
                ground.bright +=
                    crater.fresh * 0.16 * wall - 0.05 * wide * (1.0 - smooth(0.4, 0.7, d));
            }
            if crater.rays {
                let streak = noise([a * 6.0, b * 6.0, 3.5], crater.seed ^ 77)
                    + 0.6 * noise([a * 15.0, b * 15.0, 7.5], crater.seed ^ 78);
                let broken = 0.75 + 0.5 * noise(p.map(|v| v * 22.0), crater.seed ^ 79);
                let fade = (1.0 - far / reach).powi(2);
                let blanket = 0.35 * (1.0 - smooth(1.2, 3.2, d));
                ground.bright +=
                    0.75 * smooth(0.05, 0.55, streak) * broken * fade * smooth(0.9, 1.6, d)
                        + blanket;
            }
        }
    }
}

/// A long crack in the ice: a part of a circle around the moon.
struct Crack {
    /// The way that the circle lies square to, and how far from the middle.
    axis: [f32; 3],
    off: f32,
    middle: [f32; 3],
    long: f32,
    wide: f32,
    dark: f32,
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// Draws the cracks: a dark line with a low ridge along each side.
fn crack(ground: &mut [Ground], size: usize, dice: &mut Dice, surface: &Surface, seed: u32) {
    let cracks: Vec<Crack> = (0..(150.0 * surface.cracks) as usize)
        .map(|_| {
            let middle = dice.place();
            // Through `middle`, in a chance direction.
            let other = dice.place();
            let cross = [
                middle[1] * other[2] - middle[2] * other[1],
                middle[2] * other[0] - middle[0] * other[2],
                middle[0] * other[1] - middle[1] * other[0],
            ];
            let bent = [0, 1, 2].map(|axis| cross[axis] + middle[axis] * (dice.roll() - 0.5) * 0.9);
            let length = dot(bent, bent).sqrt().max(1e-3);
            let axis = bent.map(|v| v / length);
            let large = dice.roll().powi(4);
            Crack {
                off: dot(axis, middle),
                axis,
                middle,
                long: mix(0.25, 1.3, dice.roll()),
                wide: mix(0.0020, 0.0085, large),
                dark: mix(0.35, 1.0, dice.roll()),
            }
        })
        .collect();
    each_texel(ground, size, |p, texel| {
        let sway = 0.05 * layers(p.map(|v| v * 1.7), 3, seed ^ 61)
            + 0.006 * layers(p.map(|v| v * 14.0), 3, seed ^ 67);
        for crack in &cracks {
            let from = (dot(crack.axis, p) - crack.off + sway).abs() / crack.wide;
            if from > 3.5 {
                continue;
            }
            let away = [0, 1, 2].map(|axis| p[axis] - crack.middle[axis]);
            let end = 1.0 - smooth(0.6, 1.0, dot(away, away).sqrt() / crack.long);
            let line = (-from * from * 0.7).exp() * end;
            let ridge = (-(from - 1.7).powi(2) * 2.0).exp() * end;
            texel.plain = texel.plain.max(crack.dark * line);
            texel.bright += 0.10 * ridge;
            texel.height += surface.relief * crack.wide * (0.22 * ridge - 0.22 * line);
        }
    });
}

/// The face of `surface` as a picture of `size` by `size` texels.
pub fn face(surface: &Surface, size: usize) -> Vec<u8> {
    let seed = hash(surface.seed.wrapping_mul(7919));
    let mut dice = Dice(seed);
    let plains = surface.plains.clamp(0.0, 1.0);
    // The basins that later filled with dark lava lie in groups.
    let group = dice.place();
    let basins: Vec<([f32; 3], f32)> = (0..9)
        .map(|_| {
            let own = dice.place();
            let pull = 0.45 * dice.roll();
            let p = [0, 1, 2].map(|axis| mix(own[axis], group[axis], pull));
            let long = (p[0] * p[0] + p[1] * p[1] + p[2] * p[2]).sqrt().max(1e-3);
            (p.map(|v| v / long), mix(0.16, 0.46, dice.roll()))
        })
        .collect();
    let mut ground = vec![Ground::default(); size * size];
    each_texel(&mut ground, size, |p, texel| {
        let bend = |shift: f32| layers([p[0] * 2.3 + shift, p[1] * 2.3, p[2] * 2.3], 4, seed ^ 11);
        let bent = [
            p[0] + 0.16 * bend(0.0),
            p[1] + 0.16 * bend(17.0),
            p[2] + 0.16 * bend(31.0),
        ];
        let mut deep = 0.0f32;
        for (middle, radius) in &basins {
            let off = [0, 1, 2].map(|axis| bent[axis] - middle[axis]);
            let far = (off[0] * off[0] + off[1] * off[1] + off[2] * off[2]).sqrt();
            deep = deep.max(1.0 - far / (radius * 2.0));
        }
        let shore = deep + 0.55 * layers(p.map(|v| v * 3.4), 8, seed ^ 23);
        let level = mix(0.95, 0.05, plains);
        texel.plain = if plains > 0.0 {
            smooth(level - 0.06, level + 0.16, shore)
        } else {
            0.0
        };
        texel.height = surface.relief * 0.035 * layers(p.map(|v| v * 5.0), 7, seed ^ 37);
        texel.bright = 1.0 + 0.30 * layers(p.map(|v| v * 2.7), 7, seed ^ 41);
    });
    // Each step to half the size holds four times as many craters.
    let count = (2600.0 * surface.craters.max(0.0)) as usize;
    let mut old = Vec::with_capacity(count);
    for _ in 0..count {
        let radius = (0.0075 / dice.roll().max(1e-3).sqrt()).min(0.17);
        old.push(Crater {
            middle: dice.place(),
            radius,
            fresh: dice.roll().powi(2) * (1.0 - surface.wear),
            rays: false,
            seed: hash(dice.0),
        });
    }
    // The wide ones are the oldest.
    old.sort_by(|a, b| b.radius.total_cmp(&a.radius));
    for crater in &old {
        dig(&mut ground, size, crater, surface.relief);
    }
    // The lava drowned what lay in the plains.
    each_texel(&mut ground, size, |p, texel| {
        let flat = surface.relief * 0.006 * layers(p.map(|v| v * 9.0), 4, seed ^ 53);
        texel.height = mix(
            texel.height,
            flat - 0.012 * surface.relief,
            texel.plain * 0.94,
        );
        let lava = 1.0 + 0.55 * layers(p.map(|v| v * 4.0), 7, seed ^ 59);
        texel.bright = mix(texel.bright, lava, texel.plain * 0.8);
    });
    if surface.cracks > 0.0 {
        crack(&mut ground, size, &mut dice, surface, seed);
    }
    let young = 1.0 - surface.wear;
    for number in 0..(150.0 * surface.craters.max(0.0) * young) as u32 {
        let rays = (number as f32) < (5.0 * young * surface.craters.min(1.0)).round();
        let radius = if rays {
            mix(0.018, 0.045, dice.roll())
        } else {
            (0.007 / dice.roll().max(1e-2).sqrt()).min(0.04)
        };
        let crater = Crater {
            middle: dice.place(),
            radius,
            fresh: young,
            rays,
            seed: hash(dice.0),
        };
        dig(&mut ground, size, &crater, surface.relief);
    }
    let mut picture = Vec::with_capacity(size * size * 4);
    let step = 2.0 / size as f32;
    let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
    for y in 0..size {
        for x in 0..size {
            let height = |x: usize, y: usize| ground[y * size + x].height;
            let (left, right) = (x.saturating_sub(1), (x + 1).min(size - 1));
            let (above, below) = (y.saturating_sub(1), (y + 1).min(size - 1));
            let across = (height(right, y) - height(left, y)) / (step * (right - left) as f32);
            let upward = (height(x, above) - height(x, below)) / (step * (below - above) as f32);
            let texel = &ground[y * size + x];
            // At the edge of the disc the picture squeezes every slope together.
            let facing = smooth(0.0, 0.35, place_of(x, y, size)[2]);
            let (across, upward) = (across * facing, upward * facing);
            picture.extend([
                byte(across / SLOPE * 0.5 + 0.5),
                byte(upward / SLOPE * 0.5 + 0.5),
                byte(texel.bright / BRIGHTEST),
                byte(texel.plain),
            ]);
        }
    }
    picture
}

/// Adds the smaller copies of a picture of `size` by `size` texels behind it,
/// each half as wide, down to one texel. Gives how many pictures it then has.
pub fn add_smaller(picture: &mut Vec<u8>, size: usize) -> u32 {
    let (mut from, mut wide, mut count) = (picture.len() - size * size * 4, size, 1);
    while wide > 1 {
        let half = wide / 2;
        let start = picture.len();
        for y in 0..half {
            for x in 0..half {
                for part in 0..4 {
                    let at = |x: usize, y: usize| picture[from + (y * wide + x) * 4 + part] as u32;
                    let sum = at(2 * x, 2 * y)
                        + at(2 * x + 1, 2 * y)
                        + at(2 * x, 2 * y + 1)
                        + at(2 * x + 1, 2 * y + 1);
                    picture.push(((sum + 2) / 4) as u8);
                }
            }
        }
        (from, wide, count) = (start, half, count + 1);
    }
    count
}
