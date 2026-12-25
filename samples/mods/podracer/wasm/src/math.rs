//! Vectors of three numbers. `core` has no square root for a module yet, so it is here too.

pub type Vec3 = [f32; 3];

pub fn add(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

pub fn scale(v: Vec3, by: f32) -> Vec3 {
    v.map(|part| part * by)
}

pub fn dot(a: Vec3, b: Vec3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub fn cross(a: Vec3, b: Vec3) -> Vec3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// `v` without its part along `normal`.
pub fn across(v: Vec3, normal: Vec3) -> Vec3 {
    add(v, scale(normal, -dot(v, normal)))
}

/// The square root. The first guess halves the exponent, and each step doubles the number of
/// right digits.
pub fn sqrt(x: f32) -> f32 {
    if x <= 0.0 {
        return 0.0;
    }
    let mut root = f32::from_bits((x.to_bits() >> 1) + 0x1fbd_1df5);
    for _ in 0..3 {
        root = 0.5 * (root + x / root);
    }
    root
}

/// `v` with a length of 1. `None` when it is too short to have a direction.
pub fn unit(v: Vec3) -> Option<Vec3> {
    let length = sqrt(dot(v, v));
    (length > 1e-4).then(|| scale(v, 1.0 / length))
}

pub fn clamp(x: f32, least: f32, most: f32) -> f32 {
    if x < least {
        least
    } else if x > most {
        most
    } else {
        x
    }
}
