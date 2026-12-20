//! Split long floor triangles where silt gathers, then roll the open
//! boundary down into the rock. The ground material uses world coordinates.
use super::Fans;
use bevy::math::{Mat4, Vec2, Vec3};
use kjk_game::flora_rules::{drift, smooth};
use kjk_game::wall_bake::Entry;
use std::collections::HashMap;

fn vertex(e: &mut Entry, a: usize, b: usize) -> u32 {
    let index = e.positions.len() as u32;
    e.positions.push(
        (Vec3::from_array(e.positions[a]).midpoint(Vec3::from_array(e.positions[b]))).to_array(),
    );
    e.normals.push(
        (Vec3::from_array(e.normals[a]) + Vec3::from_array(e.normals[b]))
            .normalize_or(Vec3::from_array(e.normals[a]))
            .to_array(),
    );
    e.contact.push(0.);
    for uv in [&mut e.uv1, &mut e.uv2] {
        if !uv.is_empty() {
            uv.push(
                Vec2::from_array(uv[a])
                    .midpoint(Vec2::from_array(uv[b]))
                    .to_array(),
            );
        }
    }
    index
}

fn fill(fans: &Fans, p: Vec3) -> f32 {
    fans.height(p.truncate(), Some(p.z))
}

// Always bisect the longest side of a triangle that needs detail.
// Splitting a shorter side can keep generating long slivers indefinitely.
// Unsplit neighbours outside the fill keep their original planar edges.
fn refine(e: &mut Entry, m: Mat4, fans: &Fans) {
    let mut mids = HashMap::new();
    let mut todo = std::mem::take(&mut e.indices);
    while todo.len() >= 3 {
        let n = todo.len() - 3;
        let mut tri = [todo[n], todo[n + 1], todo[n + 2]];
        todo.truncate(n);
        let points = tri.map(|i| m.transform_point3(Vec3::from_array(e.positions[i as usize])));
        let mut side = None;
        let mut longest = 0.32 * 0.32;
        for i in 0..3 {
            let a = points[i];
            let b = points[(i + 1) % 3];
            let d = a.distance_squared(b);
            if d > longest {
                longest = d;
                side = Some(i);
            }
        }
        if let Some(i) = side
            && (0..3).any(|j| {
                let a = points[j];
                let b = points[(j + 1) % 3];
                let steps = (a.distance(b) / 0.30).ceil().clamp(1.0, 128.0) as usize;
                (0..=steps).any(|k| fill(fans, a.lerp(b, k as f32 / steps as f32)) > 0.0)
            })
        {
            tri.rotate_left(i);
            let [a, b, c] = tri;
            let mid = *mids
                .entry((a.min(b), a.max(b)))
                .or_insert_with(|| vertex(e, a as usize, b as usize));
            todo.extend([a, mid, c, mid, b, c]);
        } else {
            e.indices.extend(tri);
        }
    }
}

pub(super) fn shape(e: &mut Entry, m: Mat4, fans: &Fans, sites: &mut Vec<Vec3>) -> u64 {
    let count = e.positions.len();
    refine(e, m, fans);
    let at = |i: u32| m.transform_point3(Vec3::from_array(e.positions[i as usize]));
    // Group split UV seams by position. Internal edges occur twice.
    let key = |p: Vec3| (p * 1000.).round().as_ivec3().to_array();
    let heights: Vec<_> = (0..e.positions.len())
        .map(|i| fill(fans, at(i as u32)))
        .collect();
    // Floor bakes otherwise have zero contact. Carry the local silt
    // cover into shading without changing the level puddle bed.
    for (contact, &height) in e.contact.iter_mut().zip(&heights) {
        *contact = smooth(0.01, 0.115, height);
    }
    let mut edges = HashMap::new();
    for tri in e.indices.chunks_exact(3) {
        for i in 0..3 {
            let (a, b, c) = (tri[i], tri[(i + 1) % 3], tri[(i + 2) % 3]);
            let (p, q) = (at(a), at(b));
            if heights[a as usize].max(heights[b as usize]) < 0.025 {
                continue;
            }
            let (u, v) = (key(p), key(q));
            let out = (q - p).truncate().perp().normalize_or_zero();
            let out = -out * out.dot((at(c) - p).truncate()).signum();
            edges
                .entry((u.min(v), u.max(v)))
                .and_modify(|e| *e = None)
                .or_insert(Some((a, b, out)));
        }
    }
    let mut rim: Vec<_> = edges.into_values().flatten().collect();
    rim.sort_unstable_by_key(|&(a, b, _)| (a, b));
    let mut normals = HashMap::new();
    for &(a, b, out) in &rim {
        for i in [a, b] {
            *normals.entry(key(at(i))).or_insert(Vec2::ZERO) += out;
        }
    }
    // A single low sample between two high ones would pinch the crest
    // into teeth. Filter the reach along the same open edge.
    let mut cover: Vec<_> = heights.iter().map(|&h| smooth(0.01, 0.12, h)).collect();
    for _ in 0..3 {
        let mut sums = HashMap::new();
        for &(a, b, _) in &rim {
            for (i, j) in [(a, b), (b, a)] {
                let (sum, n) = sums.entry(i as usize).or_insert((0.0, 0.0));
                *sum += cover[j as usize];
                *n += 1.0;
            }
        }
        for (i, (sum, n)) in sums {
            cover[i] = 0.5 * (cover[i] + sum / n);
        }
    }
    let inverse = m.inverse();
    let mut extra = HashMap::new();
    for (a, b, _) in rim {
        let [[aa, outer_a], [bb, outer_b]] = [a, b].map(|i| {
            *extra.entry(i).or_insert_with(|| {
                let j = i as usize;
                let p = m.transform_point3(Vec3::from_array(e.positions[j]));
                let dir = normals[&key(p)].normalize_or_zero();
                // Keep a crest above the low wall lip before tucking
                // the outer edge down behind it.
                let amount = cover[j];
                let pocket = drift(p.truncate(), 0.53, 412);
                let reach = 0.30 + 0.22 * pocket;
                let crest = (dir * (0.63 * reach)).extend(0.025 + 0.085 * pocket);
                let end = (dir * reach).extend(-0.15);
                [crest, end].map(|offset| {
                    let id = vertex(e, j, j);
                    e.contact[id as usize] = amount;
                    e.positions[id as usize] =
                        inverse.transform_point3(p + amount * offset).to_array();
                    id
                })
            })
        });
        if cover[a as usize].min(cover[b as usize]) > 0.56 {
            let [p, q, r] =
                [a, b, aa].map(|i| m.transform_point3(Vec3::from_array(e.positions[i as usize])));
            let n = (q - p).cross(r - p).normalize_or_zero();
            if n.z.abs() > 0.68 && p.distance(q) > 0.045 {
                sites.push((p + q + r) / 3.0);
            }
        }
        e.indices
            .extend([b, a, aa, b, aa, bb, bb, aa, outer_a, bb, outer_a, outer_b]);
    }
    (e.positions.len() - count) as u64
}

#[cfg(test)]
mod tests {
    use super::*;

    fn floor() -> Entry {
        Entry {
            room: String::new(),
            mesh: 0,
            positions: vec![[-1.3, 0., 0.], [1.3, 0., 0.], [0., 1., 0.]],
            normals: vec![Vec3::Z.to_array(); 3],
            uv1: vec![[0., 0.], [1., 0.], [0.5, 1.]],
            uv2: Vec::new(),
            indices: vec![0, 1, 2],
            contact: vec![0.; 3],
            kept_contact: Vec::new(),
        }
    }

    #[test]
    fn fill_between_distant_endpoints_extends_the_floor_into_the_wall() {
        let mut e = floor();
        let mut fans = Fans::default();
        assert_eq!(shape(&mut e, Mat4::IDENTITY, &fans, &mut Vec::new()), 0);
        fans.add(Vec3::ZERO, 0.6, 0.24);
        let added = shape(&mut e, Mat4::IDENTITY, &fans, &mut Vec::new());
        let n = e.positions.len();
        assert_eq!(added, (n - 3) as u64);
        assert!(e.positions.iter().any(|p| p[1] < -0.10 && p[2] < 0.));
        assert!(
            e.positions
                .iter()
                .any(|p| p[0].abs() < 0.01 && p[1].abs() < 0.01)
        );
        assert_eq!(e.normals.len(), n);
        assert_eq!(e.uv1.len(), n);
        assert_eq!(e.contact.len(), n);
        assert!(e.contact.iter().all(|v| (0.0..=1.0).contains(v)));
        assert!(e.contact.iter().any(|&v| v > 0.9));
        assert_eq!(e.contact[0], 0.0);
        assert!(e.uv2.is_empty());
        assert!(e.indices.iter().all(|&i| (i as usize) < n));
    }
}
