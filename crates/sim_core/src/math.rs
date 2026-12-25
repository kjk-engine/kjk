//! The sim's vector helpers and JA's short angles, built from `+ - * /`,
//! `sqrt`, comparisons and rounding to whole numbers alone, so every
//! platform computes the same bits (`docs/SIM.md`). The trigonometry is
//! `collision::trig`'s, which `sim::math` re-exports beside these
//! functions: one implementation for the sim and the level it moves in.

pub type Vec3 = [f32; 3];

#[inline]
pub fn dot(a: Vec3, b: Vec3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

#[inline]
pub fn add(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

#[inline]
pub fn sub(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

#[inline]
pub fn scale(a: Vec3, s: f32) -> Vec3 {
    [a[0] * s, a[1] * s, a[2] * s]
}

/// `a + b * s` (`VectorMA`), rounded after the product as two operations.
#[inline]
pub fn mad(a: Vec3, s: f32, b: Vec3) -> Vec3 {
    [a[0] + b[0] * s, a[1] + b[1] * s, a[2] + b[2] * s]
}

#[inline]
pub fn cross(a: Vec3, b: Vec3) -> Vec3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

#[inline]
pub fn length(a: Vec3) -> f32 {
    dot(a, a).sqrt()
}

/// The velocity of a thing that bounces off a surface with `normal`, as
/// Jedi Academy's half bounce works. The velocity is reflected off the
/// surface and keeps `keep` of its speed. The result is `None` when the
/// thing comes to rest instead. It comes to rest when the surface is rated
/// above `floor` (0 for a wall, 1 for a level floor) and the bounced speed is
/// below `rest_speed`.
#[inline]
pub fn bounce(
    velocity: Vec3,
    normal: Vec3,
    keep: f32,
    rest_speed: f32,
    floor: f32,
) -> Option<Vec3> {
    let dot: f32 = (0..3).map(|axis| velocity[axis] * normal[axis]).sum();
    let out: Vec3 = std::array::from_fn(|axis| (velocity[axis] - 2.0 * dot * normal[axis]) * keep);
    let speed = (out[0] * out[0] + out[1] * out[1] + out[2] * out[2]).sqrt();
    (normal[2] <= floor || speed >= rest_speed).then_some(out)
}

/// `a`'s length seen from above (its x and y).
#[inline]
pub fn flat_length(a: Vec3) -> f32 {
    (a[0] * a[0] + a[1] * a[1]).sqrt()
}

/// How far apart `a` and `b` are seen from above: across the floor.
#[inline]
pub fn flat_distance(a: Vec3, b: Vec3) -> f32 {
    flat_length(sub(a, b))
}

/// Scales `a` to unit length in place and returns its length; a zero
/// vector stays zero (`VectorNormalize`: one reciprocal, three products).
#[inline]
pub fn normalize(a: &mut Vec3) -> f32 {
    let length = length(*a);
    if length != 0.0 {
        let inverse = 1.0 / length;
        *a = scale(*a, inverse);
    }
    length
}

/// A JA short angle (65 536 to the turn) in degrees (`SHORT2ANGLE`).
#[inline]
pub fn short_to_degrees(short: i16) -> f32 {
    f32::from(short) * (360.0 / 65_536.0)
}

/// Deterministic maximum of two `f32` values using plain comparisons.
///
/// Unlike `f32::max`, which lowers to LLVM `maxnum` and returns `-0.0` on x86
/// versus `+0.0` (`fmaxnm`) on ARM for `(-0.0, +0.0)`, this always returns
/// `+0.0` when one operand is `-0.0` and the other is `+0.0`.
#[inline]
pub fn fmax(a: f32, b: f32) -> f32 {
    if a.is_nan() {
        b
    } else if b.is_nan() || a > b {
        a
    } else if b > a || !a.is_sign_positive() {
        b
    } else {
        a
    }
}

/// Deterministic minimum of two `f32` values using plain comparisons.
///
/// Always returns `-0.0` when one operand is `-0.0` and the other is `+0.0`,
/// matching across x86_64 and aarch64.
#[inline]
pub fn fmin(a: f32, b: f32) -> f32 {
    if a.is_nan() {
        b
    } else if b.is_nan() || a < b {
        a
    } else if b < a || !a.is_sign_negative() {
        b
    } else {
        a
    }
}

/// Deterministic clamp of `x` to `[lo, hi]` built from `fmax` and `fmin`.
#[inline]
pub fn fclamp(x: f32, lo: f32, hi: f32) -> f32 {
    fmin(fmax(x, lo), hi)
}

/// Deterministic maximum of two `f64` values using plain comparisons.
#[inline]
pub fn fmax_f64(a: f64, b: f64) -> f64 {
    if a.is_nan() {
        b
    } else if b.is_nan() || a > b {
        a
    } else if b > a || !a.is_sign_positive() {
        b
    } else {
        a
    }
}

/// Deterministic minimum of two `f64` values using plain comparisons.
#[inline]
pub fn fmin_f64(a: f64, b: f64) -> f64 {
    if a.is_nan() {
        b
    } else if b.is_nan() || a < b {
        a
    } else if b < a || !a.is_sign_negative() {
        b
    } else {
        a
    }
}

/// Extension methods providing deterministic `fmax`/`fmin` on `f32` and `f64`
/// without x86 `maxnum` vs ARM `fmaxnm` `-0.0`/`+0.0` divergence.
pub trait DetFloat: Copy {
    fn fmax(self, other: Self) -> Self;
    fn fmin(self, other: Self) -> Self;
}

impl DetFloat for f32 {
    #[inline]
    fn fmax(self, other: f32) -> f32 {
        fmax(self, other)
    }

    #[inline]
    fn fmin(self, other: f32) -> f32 {
        fmin(self, other)
    }
}

impl DetFloat for f64 {
    #[inline]
    fn fmax(self, other: f64) -> f64 {
        fmax_f64(self, other)
    }

    #[inline]
    fn fmin(self, other: f64) -> f64 {
        fmin_f64(self, other)
    }
}

/// Degrees to a JA short angle, truncated and wrapped (`ANGLE2SHORT`).
#[inline]
pub fn degrees_to_short(degrees: f32) -> i16 {
    ((degrees * 65_536.0 / 360.0) as i32 & 0xffff) as u16 as i16
}
