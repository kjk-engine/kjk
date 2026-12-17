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

use glam::{Mat4, Quat, Vec3};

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
    let n = Quat::from_xyzw(q[0], q[1], q[2], q[3]).normalize();
    let v = gltf_to_kotor_vec3([n.x, n.y, n.z]);
    [n.w, v[0], v[1], v[2]]
}

/// Converts a glTF quaternion `[x, y, z, w]` to a KOTOR quaternion `(x, y, z, w)`.
#[inline]
pub fn gltf_xyzw_to_kotor_xyzw(q: [f32; 4]) -> [f32; 4] {
    let n = Quat::from_xyzw(q[0], q[1], q[2], q[3]).normalize();
    let v = gltf_to_kotor_vec3([n.x, n.y, n.z]);
    [v[0], v[1], v[2], n.w]
}

/// The orthogonal basis-change matrix `M` (`KOTOR -> glTF`).
#[inline]
pub fn kotor_to_gltf_mat4() -> Mat4 {
    Mat4::from_cols_array_2d(&[
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 0.0, -1.0, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 0.0, 1.0],
    ])
}

/// The inverse basis-change matrix `M^-1 = M^T` (`glTF -> KOTOR`).
#[inline]
pub fn gltf_to_kotor_mat4() -> Mat4 {
    kotor_to_gltf_mat4().transpose()
}

/// Conjugates a rigid/affine matrix from KOTOR space to glTF space: `M * A * M^-1`.
#[inline]
pub fn kotor_to_gltf_transform(m: Mat4) -> Mat4 {
    kotor_to_gltf_mat4() * m * gltf_to_kotor_mat4()
}

/// Conjugates a rigid/affine matrix from glTF space to KOTOR space: `M^-1 * A * M`.
#[inline]
pub fn gltf_to_kotor_transform(m: Mat4) -> Mat4 {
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

/// Converts a KOTOR TRS (`position`, `orientation` as `(w, x, y, z)`) to a `Mat4` in KOTOR space.
#[inline]
pub fn kotor_trs_mat4(pos: [f32; 3], orient_wxyz: [f32; 4]) -> Mat4 {
    let q = Quat::from_xyzw(
        orient_wxyz[1],
        orient_wxyz[2],
        orient_wxyz[3],
        orient_wxyz[0],
    )
    .normalize();
    Mat4::from_rotation_translation(q, Vec3::from_array(pos))
}
