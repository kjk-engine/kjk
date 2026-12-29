//! Exact invertible orthogonal coordinate conversion between KOTOR (Odyssey)
//! right-handed Z-up space and glTF 2.0 right-handed Y-up space.
//!
//! KOTOR: `+X` right, `+Y` forward, `+Z` up.
//! glTF:  `+X` right, `+Y` up, `-Z` forward (`+Z` back).
//!
//! The basis change is `M = R_x(-90°)` (matching `kjk`'s `game_to_bevy`):
//! - `M * (x, y, z)_kotor = (x, z, -y)_gltf`
//! - `M^-1 * (x, y, z)_gltf = (x, -z, y)_kotor`
//!
//! Because `M` is a signed axis permutation with `det(M) = +1`, it is
//! bit-exact on IEEE-754 floats, preserves right-handed triangle winding,
//! and conjugates quaternions without trigonometric rounding.
//!
//! Matrices and rotations are computed with `f64` numbers (`DMat4`, `DQuat`)
//! and rounded to `f32` once, at the end. glam computes its `f32` types with
//! the processor's vector instructions. Those round differently on an ARM Mac
//! and on an x86 PC. glam computes the `f64` types one number at a time, so
//! every computer gets the same bytes for the same model. Co-op relies on
//! that, because players compare their mods by their files' bytes.

use glam::{DMat4, DQuat, DVec3};

/// Converts a 3D point or direction vector from KOTOR Z-up to glTF Y-up.
#[inline]
pub fn kotor_to_gltf_vec3(v: [f32; 3]) -> [f32; 3] {
    [v[0], v[2], -v[1]]
}

/// Converts a 3D point or direction vector from glTF Y-up to KOTOR Z-up.
#[inline]
pub fn gltf_to_kotor_vec3(v: [f32; 3]) -> [f32; 3] {
    [v[0], -v[2], v[1]]
}

/// Converts a KOTOR quaternion stored as `(w, x, y, z)` to a glTF quaternion `[x, y, z, w]`.
#[inline]
pub fn kotor_wxyz_to_gltf_xyzw(q: [f32; 4]) -> [f32; 4] {
    let v = kotor_to_gltf_vec3([q[1], q[2], q[3]]);
    [v[0], v[1], v[2], q[0]]
}

/// Converts a KOTOR quaternion stored as `(x, y, z, w)` to a glTF quaternion `[x, y, z, w]`.
#[inline]
pub fn kotor_xyzw_to_gltf_xyzw(q: [f32; 4]) -> [f32; 4] {
    let v = kotor_to_gltf_vec3([q[0], q[1], q[2]]);
    [v[0], v[1], v[2], q[3]]
}

/// Converts a glTF quaternion `[x, y, z, w]` to a KOTOR quaternion `(w, x, y, z)`.
#[inline]
pub fn gltf_xyzw_to_kotor_wxyz(q: [f32; 4]) -> [f32; 4] {
    let [x, y, z, w] = gltf_xyzw_to_kotor_xyzw(q);
    [w, x, y, z]
}

/// Converts a glTF quaternion `[x, y, z, w]` to a KOTOR quaternion `(x, y, z, w)`.
#[inline]
pub fn gltf_xyzw_to_kotor_xyzw(q: [f32; 4]) -> [f32; 4] {
    let [x, y, z, w] = unit_quat(q).to_array().map(|v| v as f32);
    let v = gltf_to_kotor_vec3([x, y, z]);
    [v[0], v[1], v[2], w]
}

/// The rotation `(x, y, z, w)` with length 1. Numbers that are no rotation,
/// such as four zeroes, become the rotation that turns nothing.
#[inline]
pub fn unit_quat(xyzw: [f32; 4]) -> DQuat {
    let q = DQuat::from_array(xyzw.map(f64::from));
    match q.length_recip() {
        scale if scale.is_finite() && scale > 0.0 => q * scale,
        _ => DQuat::IDENTITY,
    }
}

/// The rotation `(w, x, y, z)` that turns +Z to `direction`, which has
/// length 1.
#[inline]
pub fn rotation_from_z(direction: [f32; 3]) -> [f32; 4] {
    let to = wide(direction);
    // Half a turn has no single axis. Any axis across Z does it.
    if to.z < -0.999_999_9 {
        return [0.0, 1.0, 0.0, 0.0];
    }
    let axis = DVec3::Z.cross(to);
    let q = DQuat::from_xyzw(axis.x, axis.y, axis.z, 1.0 + to.z).normalize();
    [q.w, q.x, q.y, q.z].map(|v| v as f32)
}

/// `v` as three `f64` numbers.
#[inline]
pub fn wide(v: [f32; 3]) -> DVec3 {
    DVec3::from_array(v.map(f64::from))
}

/// `v` rounded to three `f32` numbers.
#[inline]
pub fn narrow(v: DVec3) -> [f32; 3] {
    v.to_array().map(|c| c as f32)
}

/// The orthogonal basis-change matrix `M` (`KOTOR -> glTF`).
#[inline]
pub fn kotor_to_gltf_mat4() -> DMat4 {
    DMat4::from_cols_array_2d(&[
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 0.0, -1.0, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 0.0, 1.0],
    ])
}

/// The inverse basis-change matrix `M^-1 = M^T` (`glTF -> KOTOR`).
#[inline]
pub fn gltf_to_kotor_mat4() -> DMat4 {
    kotor_to_gltf_mat4().transpose()
}

/// Conjugates a rigid/affine matrix from KOTOR space to glTF space: `M * A * M^-1`.
#[inline]
pub fn kotor_to_gltf_transform(m: DMat4) -> DMat4 {
    kotor_to_gltf_mat4() * m * gltf_to_kotor_mat4()
}

/// Conjugates a rigid/affine matrix from glTF space to KOTOR space: `M^-1 * A * M`.
#[inline]
pub fn gltf_to_kotor_transform(m: DMat4) -> DMat4 {
    gltf_to_kotor_mat4() * m * kotor_to_gltf_mat4()
}

/// Converts a KOTOR UV (bottom-left origin) to a glTF UV (top-left origin).
#[inline]
pub fn kotor_to_gltf_uv(uv: [f32; 2]) -> [f32; 2] {
    [uv[0], 1.0 - uv[1]]
}

/// Converts a glTF UV (top-left origin) to a KOTOR UV (bottom-left origin).
#[inline]
pub fn gltf_to_kotor_uv(uv: [f32; 2]) -> [f32; 2] {
    [uv[0], 1.0 - uv[1]]
}

/// Converts a KOTOR TRS (`position`, `orientation` as `(w, x, y, z)`) to a matrix in KOTOR space.
#[inline]
pub fn kotor_trs_mat4(pos: [f32; 3], orient_wxyz: [f32; 4]) -> DMat4 {
    let [w, x, y, z] = orient_wxyz;
    DMat4::from_rotation_translation(unit_quat([x, y, z, w]), wide(pos))
}

/// The place and the rotation `(w, x, y, z)` of the matrix `m`, which moves
/// and turns and does nothing else.
#[inline]
pub fn mat4_to_kotor_trs(m: DMat4) -> ([f32; 3], [f32; 4]) {
    let (_, q, t) = m.to_scale_rotation_translation();
    let q = q.normalize();
    (narrow(t), [q.w, q.x, q.y, q.z].map(|v| v as f32))
}
