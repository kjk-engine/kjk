//! Three-component vector arithmetic over `[f32; 3]`, for the crates that
//! build and trace collision (and those that share its types), so each
//! keeps the same rounding: only `+ - * /` and `sqrt` (`docs/SIM.md`).

pub fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

pub fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// Deterministic maximum of two `f32` values using plain comparisons so
/// `(-0.0, +0.0)` yields `+0.0` identically on x86_64 and aarch64.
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

/// Deterministic minimum of two `f32` values using plain comparisons so
/// `(-0.0, +0.0)` yields `-0.0` identically on x86_64 and aarch64.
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

/// Deterministic maximum of two `f64` values using plain comparisons so
/// `(-0.0, +0.0)` yields `+0.0` identically on x86_64 and aarch64.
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

/// Deterministic minimum of two `f64` values using plain comparisons so
/// `(-0.0, +0.0)` yields `-0.0` identically on x86_64 and aarch64.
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

/// `v` at unit length, or `None` when it is too short to have a direction.
pub fn normalize(v: [f32; 3]) -> Option<[f32; 3]> {
    let length = dot(v, v).sqrt();
    (length > 1e-6).then(|| [v[0] / length, v[1] / length, v[2] / length])
}
