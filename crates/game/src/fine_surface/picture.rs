//! The four small repeating pictures of the fine surface (`fine_surface`),
//! worked out from formulas. This file needs nothing of the engine, so a
//! small program can write the pictures out to be looked at.
//!
//! Each picture is `SIDE` texels wide and has every smaller level down to one
//! texel. A texel holds:
//!
//! - red and green: the slope of the relief along the two axes of the
//!   texture. 0.5 is flat, and 0 and 1 are the steepest slope of the family
//!   (`Family::steepest`).
//! - blue: how light or dark the texel is. The mean of a picture is 0.5, so
//!   a surface that is far away keeps its colour.
//! - alpha: how much the slopes vary inside the texel, as a share of the
//!   square of the steepest slope. It is 0 in the first level. The smaller
//!   levels lose their slopes and gain this number, and the shader turns it
//!   into roughness.

use crate::skin_micro::{hash2, periodic_grad_noise, smoothstep};

/// The width and the height of each picture, in texels.
pub const SIDE: usize = 512;
/// How many levels each picture has: 512, 256, and so on down to 1.
pub const LEVELS: u32 = 10;

/// What a dot of a garment or a weapon can be made of. The `_rm` map's alpha
/// names the family (`Family::alpha`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Family {
    /// Painted plates, bare metal, hard plastic and glass: fine scratches and
    /// a very faint uneven surface.
    Hard,
    /// Leather and rubber: a grain of small round cells.
    Leather,
    /// Shirts and suits: a fine plain weave.
    FineCloth,
    /// Jedi robes, belts and scarves: a coarse plain weave of uneven threads.
    CoarseCloth,
}

impl Family {
    /// In the order of the picture's layers.
    pub const ALL: [Family; 4] = [
        Family::Hard,
        Family::Leather,
        Family::FineCloth,
        Family::CoarseCloth,
    ];

    /// The alpha of the `_rm` map that names it, from 0 to 255.
    pub const fn alpha(self) -> u8 {
        255 - 85 * self as u8
    }

    /// How many threads or grains of the family lie across its picture.
    pub const fn across(self) -> f32 {
        match self {
            // Millimetres: scratches have no size that repeats.
            Family::Hard => 120.0,
            Family::Leather => LEATHER_CELLS as f32,
            Family::FineCloth => FINE_THREADS as f32,
            Family::CoarseCloth => COARSE_THREADS as f32,
        }
    }

    /// The slope that red or green stand for at 0 and at 1.
    pub const fn steepest(self) -> f32 {
        match self {
            Family::Hard => 0.12,
            Family::Leather => 0.60,
            Family::FineCloth => 0.95,
            Family::CoarseCloth => 1.10,
        }
    }

    /// How much the light and dark of the picture change the colour, as a
    /// share of the stored colour from its darkest to its lightest texel.
    pub const fn shade(self) -> f32 {
        match self {
            Family::Hard => 0.008,
            Family::Leather => 0.20,
            Family::FineCloth => 0.26,
            Family::CoarseCloth => 0.34,
        }
    }
}

const LEATHER_CELLS: i32 = 40;
const FINE_THREADS: i32 = 64;
const COARSE_THREADS: i32 = 40;

/// The relief of one family: each texel's height in texels, and how light it
/// is before the mean is settled.
struct Relief {
    height: Vec<f32>,
    light: Vec<f32>,
}

fn each_texel(mut at: impl FnMut(f32, f32) -> (f32, f32)) -> Relief {
    let (mut height, mut light) = (Vec::new(), Vec::new());
    for y in 0..SIDE {
        for x in 0..SIDE {
            let (h, l) = at(
                (x as f32 + 0.5) / SIDE as f32,
                (y as f32 + 0.5) / SIDE as f32,
            );
            height.push(h);
            light.push(l);
        }
    }
    Relief { height, light }
}

/// The faintly uneven surface of a plate, and the fine scratches of use.
fn hard() -> Relief {
    let side = SIDE as f32;
    let mut relief = each_texel(|u, v| {
        let warp = 0.02 * periodic_grad_noise(u, v, 5, 5, 11);
        let wide = periodic_grad_noise(u + warp, v, 5, 5, 21);
        let mid = periodic_grad_noise(u, v + warp, 13, 13, 22);
        let small = periodic_grad_noise(u, v, 34, 34, 23);
        let grain = periodic_grad_noise(u, v, 150, 150, 24);
        let dull = periodic_grad_noise(u + warp, v - warp, 9, 9, 25);
        let spots = periodic_grad_noise(u, v, 60, 60, 26);
        (
            0.36 * wide + 0.17 * mid + 0.060 * small + 0.020 * grain,
            0.34 * dull + 0.16 * mid + 0.16 * spots,
        )
    });
    // Each scratch is a line with a little bend. It is deepest in its middle,
    // and it breaks off here and there.
    const SCRATCHES: i32 = 620;
    for k in 0..SCRATCHES {
        let (x0, y0) = hash2(k, 1, 31);
        let (turn, long) = hash2(k, 2, 31);
        let (deep, bend) = hash2(k, 3, 31);
        let (wide, _) = hash2(k, 4, 31);
        let angle = turn * std::f32::consts::PI;
        // From 4 to 34 millimetres, and most of them are short.
        let length = (4.0 + 30.0 * long * long * long) / 120.0 * side;
        // Most scratches are only seen where light glances off them, and a
        // few are deep.
        let depth = 0.014 + 0.13 * deep.powi(5);
        let width = 0.62 + 0.55 * wide;
        let steps = (length * 1.5) as i32;
        let reach = 2;
        let mut done = Vec::new();
        for s in 0..=steps {
            let t = s as f32 / steps as f32;
            let along = (t - 0.5) * length;
            let aside = (bend - 0.5) * 0.04 * length * (4.0 * (t - 0.5) * (t - 0.5) - 1.0);
            let (sin, cos) = angle.sin_cos();
            let px = x0 * side + along * cos - aside * sin;
            let py = y0 * side + along * sin + aside * cos;
            let (kept, _) = hash2(k, 10 + (t * length / 9.0) as i32, 32);
            let strong = (1.0 - (2.0 * t - 1.0).powi(4)) * (0.25 + 0.75 * kept);
            for dy in -reach..=reach {
                for dx in -reach..=reach {
                    let (tx, ty) = (px.floor() + dx as f32, py.floor() + dy as f32);
                    let (ex, ey) = (tx + 0.5 - px, ty + 0.5 - py);
                    let off = (-ex * sin + ey * cos).abs() / width;
                    if off < 1.6 {
                        let at = (ty as i32).rem_euclid(SIDE as i32) as usize * SIDE
                            + (tx as i32).rem_euclid(SIDE as i32) as usize;
                        done.push((at, strong * (-off * off).exp()));
                    }
                }
            }
        }
        // A texel that several steps reach is cut once.
        done.sort_by(|a, b| a.0.cmp(&b.0).then(b.1.total_cmp(&a.1)));
        done.dedup_by_key(|cut| cut.0);
        for (at, cut) in done {
            relief.height[at] -= depth * cut;
            relief.light[at] += 2.6 * depth * cut;
        }
    }
    relief
}

/// The two nearest of the points strewn over a grid of `cells` by `cells`,
/// as distances in cells, and a number of the nearest one's own.
fn cells(u: f32, v: f32, cells: i32, seed: u32) -> (f32, f32, f32) {
    let (fx, fy) = (u * cells as f32, v * cells as f32);
    let (cx, cy) = (fx.floor() as i32, fy.floor() as i32);
    let (mut first, mut second, mut own) = (9.0_f32, 9.0_f32, 0.0);
    for dy in -2..=2 {
        for dx in -2..=2 {
            let (ix, iy) = ((cx + dx).rem_euclid(cells), (cy + dy).rem_euclid(cells));
            let (rx, ry) = hash2(ix, iy, seed);
            let ex = (cx + dx) as f32 + 0.5 + 0.86 * (rx - 0.5) - fx;
            let ey = (cy + dy) as f32 + 0.5 + 0.86 * (ry - 0.5) - fy;
            let far = (ex * ex + ey * ey).sqrt();
            if far < first {
                second = first;
                first = far;
                own = hash2(ix, iy, seed ^ 0x77).0;
            } else if far < second {
                second = far;
            }
        }
    }
    (first, second, own)
}

/// The grain of leather: round cells of uneven size with creases between
/// them, and smaller cells on top.
fn leather() -> Relief {
    let texels = SIDE as f32 / LEATHER_CELLS as f32;
    each_texel(|u, v| {
        let wx = 0.010 * periodic_grad_noise(u, v, 18, 18, 41)
            + 0.004 * periodic_grad_noise(u, v, 55, 55, 42);
        let wy = 0.010 * periodic_grad_noise(u, v, 18, 18, 43)
            + 0.004 * periodic_grad_noise(u, v, 55, 55, 44);
        let (a1, a2, own) = cells(u + wx, v + wy, LEATHER_CELLS, 45);
        let (b1, b2, _) = cells(u + wy, v + wx, LEATHER_CELLS * 5 / 2, 46);
        // Some places are smoother than others, where hands and use wore them.
        let worn = 0.62 + 0.75 * periodic_grad_noise(u, v, 6, 6, 47);
        let round = smoothstep(0.0, 0.50, a2 - a1);
        let little = smoothstep(0.0, 0.55, b2 - b1);
        let grain = periodic_grad_noise(u, v, 130, 130, 48);
        let height = texels
            * (0.105 * round * (0.7 + 0.6 * own) * worn.clamp(0.25, 1.1)
                + 0.030 * little
                + 0.012 * grain);
        let light = 0.75 * round + 0.22 * little + 0.18 * (own - 0.5) + 0.10 * grain;
        (height, light)
    })
}

/// How a cloth is woven.
struct Weave {
    threads: i32,
    /// The mean width of a thread, as a share of the room it has.
    wide: f32,
    /// How much the width of a thread changes along its length.
    uneven: f32,
    /// How far a thread wanders to the side.
    wander: f32,
    /// How much the threads differ in their colour.
    dye: f32,
    /// How strongly the twisted fibres of a thread show.
    twist: f32,
    /// How strongly loose fibres show.
    fuzz: f32,
    seed: u32,
}

/// Cloth of two sets of threads. Each thread goes over one of the others and
/// under the next.
fn cloth(w: &Weave) -> Relief {
    let n = w.threads;
    let texels = SIDE as f32 / n as f32;
    // A thread near the place `across`, at `along` its length, both in
    // threads: how far the place is from its middle as a share of its half
    // width, its number, its half width, and its colour.
    let thread = |across: f32, along: f32, seed: u32| {
        let k = across.floor() as i32;
        let (mut best, mut out) = (9.0_f32, (0.0, 0, 0.5, 0.0));
        for i in k - 1..=k + 1 {
            let own = i.rem_euclid(n);
            let (r1, r2) = hash2(own, 0, seed);
            let row = (own as f32 + 0.5) / n as f32;
            let at = along / n as f32;
            // Along the thread the noise changes slowly, and from one thread
            // to the next it is new.
            let slub = periodic_grad_noise(at + r1, row, n / 5, n, seed + 1);
            let slow = periodic_grad_noise(at + r2, row, n / 11, n, seed + 2);
            let side = periodic_grad_noise(at + r2, row, n / 3, n, seed + 3);
            let half =
                0.5 * w.wide * (1.0 + w.uneven * (1.1 * slub + 0.6 * slow + 0.5 * (r1 - 0.5)));
            let middle = i as f32 + 0.5 + w.wander * (side + 0.4 * (r2 - 0.5));
            let off = (across - middle) / half;
            if off.abs() < best {
                best = off.abs();
                let dye = w.dye * (0.9 * (r2 - 0.5) + 0.4 * slow + 0.7 * slub);
                out = (off, i, half, dye);
            }
        }
        out
    };
    each_texel(|u, v| {
        let (x, y) = (u * n as f32, v * n as f32);
        let (ax, i, a_half, a_dye) = thread(x, y, w.seed);
        let (by, j, b_half, b_dye) = thread(y, x, w.seed + 50);
        let sign = |k: i32| if k.rem_euclid(2) == 0 { 1.0 } else { -1.0 };
        let pi = std::f32::consts::PI;
        // A thread rises where it goes over another one.
        let crimp = 0.13;
        let a_rise = crimp * sign(i) * (pi * (y - 0.5)).cos();
        let b_rise = -crimp * sign(j) * (pi * (x - 0.5)).cos();
        let round = |off: f32, half: f32| {
            let d = (1.0 - off * off).max(0.0);
            0.62 * half * d.powf(0.8)
        };
        // The fibres of a thread are twisted, so they cross it aslant.
        let twisted = |off: f32, along: f32| {
            w.twist * (2.0 * pi * (along * 1.6 + off * 0.8)).sin() * (1.0 - off * off).max(0.0)
        };
        let a = if ax.abs() < 1.0 {
            a_rise + round(ax, a_half) + twisted(ax, y)
        } else {
            -0.20
        };
        let b = if by.abs() < 1.0 {
            b_rise + round(by, b_half) + twisted(by, x)
        } else {
            -0.20
        };
        // Where two threads touch, the upper one's edge is a little soft.
        let blend = 0.05;
        let share = smoothstep(-blend, blend, a - b);
        let top = a * share + b * (1.0 - share);
        let fuzz = periodic_grad_noise(u, v, 2 * n + 21, 2 * n + 21, w.seed + 71)
            + 0.8 * periodic_grad_noise(u + v, u - v, n + 9, 3 * n + 1, w.seed + 72);
        let dye = a_dye * share + b_dye * (1.0 - share);
        // Less light reaches the places between the threads.
        let light = 0.9 * smoothstep(-0.18, 0.34, top) + dye + 0.5 * w.fuzz * fuzz;
        (texels * (top.max(-0.16) + 0.10 * w.fuzz * fuzz), light)
    })
}

fn relief(family: Family) -> Relief {
    match family {
        Family::Hard => hard(),
        Family::Leather => leather(),
        Family::FineCloth => cloth(&Weave {
            threads: FINE_THREADS,
            wide: 0.90,
            uneven: 0.26,
            wander: 0.12,
            dye: 0.22,
            twist: 0.0,
            fuzz: 0.45,
            seed: 100,
        }),
        Family::CoarseCloth => cloth(&Weave {
            threads: COARSE_THREADS,
            wide: 0.93,
            uneven: 0.44,
            wander: 0.20,
            dye: 0.26,
            twist: 0.030,
            fuzz: 0.75,
            seed: 300,
        }),
    }
}

/// Every level of the picture of `family`, the largest first, as the bytes of
/// red, green, blue and alpha. The second answer is the slope that 98% of the
/// texels stay under.
pub fn levels(family: Family) -> (Vec<u8>, f32) {
    let Relief { height, light } = relief(family);
    let at = |x: usize, y: usize| height[(y % SIDE) * SIDE + x % SIDE];
    let mean = light.iter().sum::<f32>() / light.len() as f32;
    let spread = {
        let mut off: Vec<f32> = light.iter().map(|l| (l - mean).abs()).collect();
        off.sort_by(f32::total_cmp);
        off[off.len() * 97 / 100].max(1e-4)
    };
    let mut steep = Vec::with_capacity(SIDE * SIDE);
    let mut level: Vec<[f32; 4]> = Vec::with_capacity(SIDE * SIDE);
    for y in 0..SIDE {
        for x in 0..SIDE {
            let sx = (at(x + 1, y) - at(x + SIDE - 1, y)) * 0.5;
            let sy = (at(x, y + 1) - at(x, y + SIDE - 1)) * 0.5;
            steep.push((sx * sx + sy * sy).sqrt());
            let (sx, sy) = (
                (sx / family.steepest()).clamp(-1.0, 1.0),
                (sy / family.steepest()).clamp(-1.0, 1.0),
            );
            let l = ((light[y * SIDE + x] - mean) / spread * 0.45).clamp(-0.5, 0.5);
            level.push([sx, sy, l, sx * sx + sy * sy]);
        }
    }
    steep.sort_by(f32::total_cmp);
    let steep = steep[steep.len() * 98 / 100];

    let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    let mut bytes = Vec::with_capacity(level_bytes());
    let mut side = SIDE;
    loop {
        for &[sx, sy, l, s2] in &level {
            let varies = (s2 - (sx * sx + sy * sy)).max(0.0);
            bytes.extend_from_slice(&[
                byte(sx * 0.5 + 0.5),
                byte(sy * 0.5 + 0.5),
                byte(l + 0.5),
                byte(varies),
            ]);
        }
        if side == 1 {
            break;
        }
        let half = side / 2;
        level = (0..half * half)
            .map(|k| {
                let (x, y) = (2 * (k % half), 2 * (k / half));
                let four = [
                    level[y * side + x],
                    level[y * side + x + 1],
                    level[(y + 1) * side + x],
                    level[(y + 1) * side + x + 1],
                ];
                [0, 1, 2, 3].map(|c| four.iter().map(|p| p[c]).sum::<f32>() * 0.25)
            })
            .collect();
        side = half;
    }
    (bytes, steep)
}

/// How many bytes all levels of one picture take.
pub const fn level_bytes() -> usize {
    let (mut side, mut bytes) = (SIDE, 0);
    while side > 0 {
        bytes += side * side * 4;
        side /= 2;
    }
    bytes
}
