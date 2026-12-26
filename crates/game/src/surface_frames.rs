//! The directions that an eye and hair are lit by, one for each vertex, as
//! the mesh's tangents. They are worked out from the mesh's places and its
//! texture coordinates as it is made, so a model file needs nothing more
//! than those. A skin turns a tangent as it turns a normal, so an eye that
//! looks aside and hair that swings keep the right ones.
//!
//! The main shader reads them in `odyssey_eye.wesl` and `odyssey_hair.wesl`.

use std::collections::HashMap;

use asset_odyssey::model::MeshIr;
use bevy::math::{DMat4, DVec3, DVec4, Vec2, Vec3};

use crate::material_maps::SurfaceKind;

/// The tangents of a mesh whose surface is of `kind`. None for a surface
/// that reads none, and for a mesh without texture coordinates.
pub fn tangents(part: &MeshIr, kind: SurfaceKind) -> Option<Vec<[f32; 4]>> {
    if part.uv1.len() != part.positions.len() || part.indices.is_empty() {
        return None;
    }
    match kind {
        SurfaceKind::Plain | SurfaceKind::Fine => None,
        SurfaceKind::Eye => Some(eye_axes(part)),
        SurfaceKind::WetLine | SurfaceKind::Hair => Some(strand_tangents(part)),
    }
}

/// The power of the eye texture's layout: a place at the angle t from the
/// optical axis lies 0.5 * (t / pi)^0.7 from the texture's centre.
const LAYOUT_POWER: f32 = 0.7;

/// Vertices nearer the optical axis than this angle, in radians, lie on the
/// cornea. It bulges out of the eyeball, so they do not count in the fit.
const CORNEA_ANGLE: f32 = 0.55;

/// Each vertex's eyeball's optical axis in xyz, pointing out through the
/// pupil. w is 1, or -1 where the texture is mirrored on the eyeball. A mesh
/// may hold any number of eyeballs. The axis of a piece that is no eyeball
/// is 0, and the shader then uses the surface's normal.
fn eye_axes(part: &MeshIr) -> Vec<[f32; 4]> {
    let pieces = pieces(part);
    // For each piece, the sums of the least squares fit of its places to
    // `centre + directions * q`, where q is the place on a unit eyeball that
    // the texture's layout gives.
    let mut sums: HashMap<usize, (DMat4, [DVec4; 3], u32)> = HashMap::new();
    for (vertex, (place, uv)) in part.positions.iter().zip(&part.uv1).enumerate() {
        let from = Vec2::from_array(*uv) - Vec2::splat(0.5);
        let radius = from.length();
        let angle = std::f32::consts::PI * (2.0 * radius).clamp(0.0, 1.0).powf(1.0 / LAYOUT_POWER);
        if angle < CORNEA_ANGLE {
            continue;
        }
        let way = from / radius;
        let q = DVec4::new(
            f64::from(angle.sin() * way.x),
            f64::from(angle.sin() * way.y),
            f64::from(angle.cos()),
            1.0,
        );
        let (square, right, count) =
            (sums.entry(pieces[vertex])).or_insert((DMat4::ZERO, [DVec4::ZERO; 3], 0));
        *square += DMat4::from_cols(q * q.x, q * q.y, q * q.z, q);
        for (sum, value) in right.iter_mut().zip(place) {
            *sum += q * f64::from(*value);
        }
        *count += 1;
    }
    let axes: HashMap<usize, [f32; 4]> = (sums.into_iter())
        .filter_map(|(piece, (square, right, count))| {
            let size = f64::from(count);
            if count < 8 || (square * (1.0 / size)).determinant().abs() < 1e-7 {
                return None;
            }
            let fit = right.map(|sum| square.inverse() * sum);
            let column = |c: usize| DVec3::new(fit[0][c], fit[1][c], fit[2][c]);
            let axis = column(2).try_normalize()?;
            let mirrored = axis.cross(column(0)).dot(column(1)) > 0.0;
            let axis = axis.as_vec3();
            let hand = if mirrored { -1.0 } else { 1.0 };
            Some((piece, [axis.x, axis.y, axis.z, hand]))
        })
        .collect();
    (pieces.iter())
        .map(|piece| axes.get(piece).copied().unwrap_or([0.0, 0.0, 0.0, 1.0]))
        .collect()
}

/// The number of the piece each vertex is in. Two vertices are in one piece
/// when triangles join them, or when they lie at the same place.
fn pieces(part: &MeshIr) -> Vec<usize> {
    fn root(parent: &mut [usize], mut at: usize) -> usize {
        while parent[at] != at {
            parent[at] = parent[parent[at]];
            at = parent[at];
        }
        at
    }
    let count = part.positions.len();
    let mut parent: Vec<usize> = (0..count).collect();
    let mut first: HashMap<[u32; 3], usize> = HashMap::new();
    for (vertex, place) in part.positions.iter().enumerate() {
        // Adding 0 makes -0 and 0 the same place.
        let same = *(first.entry(place.map(|v| (v + 0.0).to_bits()))).or_insert(vertex);
        let (a, b) = (root(&mut parent, vertex), root(&mut parent, same));
        parent[a] = b;
    }
    for corners in part.indices.as_chunks::<3>().0 {
        let [a, b, c] = corners.map(|corner| corner as usize);
        if a.max(b).max(c) < count {
            let into = root(&mut parent, a);
            for other in [b, c] {
                let from = root(&mut parent, other);
                parent[from] = into;
            }
        }
    }
    (0..count).map(|at| root(&mut parent, at)).collect()
}

/// The way the texture's v runs along the surface at each vertex, in xyz. On
/// a hair card that is a strand's direction from its root to its tip. w is
/// the side the texture's u runs to: 1 along `cross(xyz, normal)`, or -1
/// against it.
fn strand_tangents(part: &MeshIr) -> Vec<[f32; 4]> {
    let count = part.positions.len();
    let mut along = vec![Vec3::ZERO; count];
    let mut across = vec![Vec3::ZERO; count];
    for corners in part.indices.as_chunks::<3>().0 {
        let at = corners.map(|corner| corner as usize);
        if at.iter().any(|&corner| corner >= count) {
            continue;
        }
        let [p0, p1, p2] = at.map(|corner| Vec3::from_array(part.positions[corner]));
        let [t0, t1, t2] = at.map(|corner| Vec2::from_array(part.uv1[corner]));
        let (e1, e2, d1, d2) = (p1 - p0, p2 - p0, t1 - t0, t2 - t0);
        let turn = d1.perp_dot(d2);
        let area = e1.cross(e2).length();
        if turn.abs() < 1e-12 || area < 1e-14 {
            continue;
        }
        let sign = turn.signum();
        let v_way = (e2 * d1.x - e1 * d2.x).normalize_or_zero() * (sign * area);
        let u_way = (e1 * d2.y - e2 * d1.y).normalize_or_zero() * (sign * area);
        for corner in at {
            along[corner] += v_way;
            across[corner] += u_way;
        }
    }
    (0..count)
        .map(|vertex| {
            let normal = (part.normals.get(vertex)).map_or(Vec3::Z, |n| Vec3::from_array(*n));
            let way = along[vertex].normalize_or(normal.any_orthogonal_vector());
            let side = way.cross(normal).dot(across[vertex]);
            [way.x, way.y, way.z, if side < 0.0 { -1.0 } else { 1.0 }]
        })
        .collect()
}
