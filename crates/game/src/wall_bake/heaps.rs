//! Sculpt the already subdivided bank in game space. A low lobe sinks
//! beneath the floor, exposing the litter and stones in front of the rock.
//! A high one swells across the middle but stays buried at the outer edge.
use bevy::math::{Mat4, Vec3};

use crate::flora_rules::{drift, smooth};
use crate::wall_shape::Shaped;

// Gentle shelves anywhere on the cliff have contact 0.36. Only the
// actual floor can give a lower value (wall_shape::contact_at).
const LIMIT: f32 = 0.35;

fn lift(p: Vec3, contact: f32, scale: f32) -> f32 {
    let xy = p.truncate();
    let broad = drift(xy, 1.22, 413);
    let clods = drift(xy, 0.42, 937);
    let wash = smooth(0.29, 0.74, 0.68 * broad + 0.32 * clods);
    let toe = smooth(0.0, 0.17, contact);
    let shoulder = 1.0 - smooth(0.16, LIMIT, contact);
    let grit = drift(xy, 0.21, 1123) - 0.5;
    scale * shoulder * (toe * (0.32 * wash + 0.12 * grit) - 0.33 * (1.0 - wash))
}

pub(super) fn displace(wall: &mut Shaped, to_game: Mat4, scale: f32) {
    if scale <= 0.0 || wall.contact.iter().all(|&c| c >= LIMIT) {
        return;
    }
    let mesh = &mut wall.mesh;
    let to_local = to_game.inverse();
    let mut before = vec![Vec3::ZERO; wall.contact.len()];
    let mut after = vec![Vec3::ZERO; wall.contact.len()];
    let mut raised = mesh.positions.clone();
    for (pos, &contact) in raised.iter_mut().zip(&wall.contact) {
        if contact < LIMIT {
            let p = to_game.transform_point3(Vec3::from_array(*pos));
            let dz = lift(p, contact, scale);
            *pos = to_local.transform_point3(p + Vec3::Z * dz).to_array();
        }
    }
    // Rotate the original smoothed normals by the change in local slope.
    // Keep the rock's baked smoothing even at a split texture edge.
    for tri in mesh.indices.as_chunks::<3>().0 {
        let ids = tri.map(|i| i as usize);
        if ids.iter().all(|&i| wall.contact[i] >= LIMIT) {
            continue;
        }
        let area = |positions: &[[f32; 3]]| {
            let [a, b, c] = ids.map(|i| Vec3::from_array(positions[i]));
            (b - a).cross(c - a)
        };
        let old = area(&mesh.positions);
        let new = area(&raised);
        for i in ids {
            before[i] += old;
            after[i] += new;
        }
    }
    for ((normal, old), new) in mesh.normals.iter_mut().zip(before).zip(after) {
        if let (Some(a), Some(b)) = (old.try_normalize(), new.try_normalize()) {
            let n = Vec3::from_array(*normal);
            *normal = (n + (b - a) * n.dot(a).signum()).normalize_or(n).to_array();
        }
    }
    mesh.positions = raised;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn heaps_leave_the_toe_buried_and_high_shelves_alone() {
        let mut raised = false;
        let mut lowered = false;
        for i in -100..100 {
            let p = Vec3::new(i as f32 * 0.16, 3.2, 0.0);
            assert!(lift(p, 0.0, 0.4) <= 0.0);
            assert_eq!(lift(p, 0.36, 0.4), 0.0);
            let dz = lift(p, 0.16, 0.4);
            raised |= dz > 0.04;
            lowered |= dz < -0.04;
        }
        assert!(raised && lowered);
    }
}
