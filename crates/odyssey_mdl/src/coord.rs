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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn orthogonal_matrix_is_exact_inverse() {
        let m = kotor_to_gltf_mat4();
        let inv = gltf_to_kotor_mat4();
        assert!((m.determinant() - 1.0).abs() < 1e-6);
        let prod = m * inv;
        for c in 0..4 {
            for r in 0..4 {
                let expected = if r == c { 1.0 } else { 0.0 };
                assert!((prod.col(c)[r] - expected).abs() < 1e-6);
            }
        }
    }

    #[test]
    fn vec3_and_quat_roundtrip_and_equivariance() {
        let p_k = Vec3::new(0.37, -1.25, 0.89);
        let q_k = Quat::from_euler(glam::EulerRot::XYZ, 0.4, -0.7, 1.1).normalize();
        let wxyz = [q_k.w, q_k.x, q_k.y, q_k.z];

        // Round-trip vector.
        let p_g = kotor_to_gltf_vec3(p_k.to_array());
        let p_back = gltf_to_kotor_vec3(p_g);
        assert!((Vec3::from_array(p_back) - p_k).length() < 1e-6);

        // Round-trip quaternion.
        let q_g_arr = kotor_wxyz_to_gltf_xyzw(wxyz);
        let q_back = gltf_xyzw_to_kotor_wxyz(q_g_arr);
        let dot =
            wxyz[0] * q_back[0] + wxyz[1] * q_back[1] + wxyz[2] * q_back[2] + wxyz[3] * q_back[3];
        assert!(dot.abs() > 1.0 - 1e-6);

        // Equivariance: M * (q_k * p_k) == q_g * (M * p_k).
        let lhs = Vec3::from_array(kotor_to_gltf_vec3((q_k * p_k).to_array()));
        let q_g = Quat::from_xyzw(q_g_arr[0], q_g_arr[1], q_g_arr[2], q_g_arr[3]);
        let rhs = q_g * Vec3::from_array(p_g);
        assert!((lhs - rhs).length() < 1e-5, "lhs={lhs:?} rhs={rhs:?}");
    }

    #[test]
    fn transform_conjugation_matches_trs() {
        let pos = [0.25, -0.5, 1.4];
        let q = Quat::from_euler(glam::EulerRot::YXZ, 0.3, -0.9, 0.5).normalize();
        let wxyz = [q.w, q.x, q.y, q.z];
        let m_k = kotor_trs_mat4(pos, wxyz);
        let m_g = kotor_to_gltf_transform(m_k);

        let pos_g = Vec3::from_array(kotor_to_gltf_vec3(pos));
        let q_g_arr = kotor_wxyz_to_gltf_xyzw(wxyz);
        let q_g = Quat::from_xyzw(q_g_arr[0], q_g_arr[1], q_g_arr[2], q_g_arr[3]);
        let expected_g = Mat4::from_rotation_translation(q_g, pos_g);

        for c in 0..4 {
            assert!((m_g.col(c) - expected_g.col(c)).length() < 1e-5);
        }
        let m_back = gltf_to_kotor_transform(m_g);
        for c in 0..4 {
            assert!((m_back.col(c) - m_k.col(c)).length() < 1e-5);
        }
    }
}
