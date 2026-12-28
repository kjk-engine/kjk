//! How much of a sun reaches each twig past the buildings, the land, the
//! trunks and the other trees. None of these move, so it is worked out once
//! for a place of the sun, away from the frame, and kept with the twig. The
//! leaves then need no rays for the sun.
//!
//! For each tree the level is drawn into a small map as the sun sees it. Each
//! cell of the map holds how near to the sun the nearest solid thing is.

use std::sync::Arc;

use asset_odyssey::model::MeshIr;
use asset_odyssey::texture::Blending;
use bevy::prelude::*;
use kjk_game::crowns;
use kjk_game::scene;
use kjk_game::viewer::LoadedScene;

use crate::build::{AreaCrowns, TWIG_VECS, WOOD_VECS};

/// The side of a map's cell, in metres.
const CELL_M: f32 = 0.08;
/// A twig takes the mean of this many cells to each side.
const ROUND: i32 = 2;
/// What stands less than this in front of a twig is the branch it grows on.
const OWN_M: f32 = 0.15;

/// The share of each sun for every twig and every piece of wood.
pub struct Outside {
    pub twigs: Vec<[f32; 2]>,
    pub wood: Vec<[f32; 2]>,
}

/// What a sun sees of the space round one tree.
struct Map {
    low: Vec2,
    size: IVec2,
    /// The place of the tree's farthest twig on the way to the sun.
    back: f32,
    near: Vec<f32>,
}

impl Map {
    fn round(points: impl Iterator<Item = Vec3>) -> Option<Map> {
        let (low, high) = points.fold((Vec3::MAX, Vec3::MIN), |(low, high), p| {
            (low.min(p), high.max(p))
        });
        if low.x > high.x {
            return None;
        }
        let spare = CELL_M * (ROUND + 1) as f32;
        let size = ((high - low).truncate() + 2.0 * spare) / CELL_M;
        let size = size.ceil().as_ivec2() + 1;
        Some(Map {
            low: low.truncate() - spare,
            size,
            back: low.z,
            near: vec![f32::MIN; (size.x * size.y) as usize],
        })
    }

    /// Draws a triangle, whose corners are seen from the sun.
    fn draw(&mut self, corners: [Vec3; 3]) {
        let [a, b, c] = corners.map(|p| (p.truncate() - self.low) / CELL_M);
        let nearest = corners.iter().map(|p| p.z).fold(f32::MIN, f32::max);
        let low = a.min(b).min(c).ceil().as_ivec2().max(IVec2::ZERO);
        let high = (a.max(b).max(c).floor().as_ivec2()).min(self.size - 1);
        let whole = (b - a).perp_dot(c - a);
        if nearest <= self.back || low.cmpgt(high).any() || whole.abs() < 1e-9 {
            return;
        }
        for y in low.y..=high.y {
            for x in low.x..=high.x {
                let p = Vec2::new(x as f32, y as f32);
                let v = (p - a).perp_dot(c - a) / whole;
                let w = (b - a).perp_dot(p - a) / whole;
                if v < 0.0 || w < 0.0 || v + w > 1.0 {
                    continue;
                }
                let z = corners[0].z * (1.0 - v - w) + corners[1].z * v + corners[2].z * w;
                let cell = &mut self.near[(y * self.size.x + x) as usize];
                *cell = cell.max(z);
            }
        }
    }

    /// The share of the sun that reaches `p`.
    fn share(&self, p: Vec3) -> f32 {
        let at = ((p.truncate() - self.low) / CELL_M).round().as_ivec2();
        let mut free = 0;
        for y in -ROUND..=ROUND {
            for x in -ROUND..=ROUND {
                let cell = (at + IVec2::new(x, y)).clamp(IVec2::ZERO, self.size - 1);
                free +=
                    i32::from(self.near[(cell.y * self.size.x + cell.x) as usize] < p.z + OWN_M);
            }
        }
        free as f32 / (2 * ROUND + 1).pow(2) as f32
    }
}

/// A mesh of a room that stops the light. The scene itself must stay free for
/// changes while the shares are worked out, so this holds no part of it.
pub struct Solid {
    place: Mat4,
    mesh: Shape,
}

enum Shape {
    /// One of a mod's meshes, which stay shared.
    Shared(Arc<Vec<MeshIr>>, usize),
    Own(Vec<[f32; 3]>, Vec<u32>),
}

impl Solid {
    fn parts(&self) -> (&[[f32; 3]], &[u32]) {
        match &self.mesh {
            Shape::Shared(all, k) => (&all[*k].positions, &all[*k].indices),
            Shape::Own(positions, indices) => (positions, indices),
        }
    }
}

/// The meshes of the rooms that stop the light.
pub fn solid(scene: &LoadedScene) -> Vec<Solid> {
    let mut out = Vec::new();
    let replaced = crowns::replaced(&scene.area_data);
    let sky = scene.area_data.look().map(|look| look.sky_rooms.clone());
    let sky = sky.unwrap_or_else(Vec::new);
    let see_through = |name: &str| {
        scene
            .textures
            .get(&name.to_ascii_lowercase())
            .is_some_and(|texture| {
                let facts = &texture.facts;
                facts.blending != Blending::Default
                    || facts.decal
                    || facts.alpha && facts.envmap.is_none() && facts.bumpmap.is_none()
            })
    };
    for room in &scene.rooms {
        let Some(model) = room.model else { continue };
        if sky.iter().any(|sky| sky.eq_ignore_ascii_case(&room.name)) {
            continue;
        }
        let placed = &scene.models[model];
        let rest = scene::node_rest_transforms(&placed.ir.nodes);
        let frame = scene::placement(placed);
        let drawn = kjk_game::replacement::draw_meshes(&scene.area_data, &placed.ir, true);
        let parts = drawn.as_deref().unwrap_or(&placed.ir.meshes);
        for (k, part) in parts.iter().enumerate() {
            let texture = part.texture.as_deref();
            let node = (placed.ir.nodes.get(part.node)).map_or("", |node| node.name.as_str());
            if part.skinned
                || part.dangly.is_some()
                || part.alpha < 0.99
                || room.floor.is_empty() && part.lightmap.is_none()
                || texture.is_some_and(see_through)
                || (replaced.iter()).any(|mesh| mesh.is(&placed.ir.name, node, texture))
            {
                continue;
            }
            let place = frame * rest.get(part.node).copied().unwrap_or(Mat4::IDENTITY);
            let mesh = match &drawn {
                Some(all) => Shape::Shared(all.clone(), k),
                None => Shape::Own(part.positions.clone(), part.indices.clone()),
            };
            out.push(Solid { place, mesh });
        }
    }
    out
}

pub fn of(area: &AreaCrowns, level: &[Solid], ways: [Vec3; 2]) -> Outside {
    let mut out = Outside {
        twigs: vec![[1.0; 2]; area.twig_count],
        wood: vec![[1.0; 2]; area.wood_count],
    };
    let twig = |k: usize| Vec3::from_slice(&area.twigs[k * TWIG_VECS][..3]);
    let wood = |k: usize| {
        let own = &area.wood[k * WOOD_VECS..][..2];
        (Vec3::from_slice(&own[0][..3]) + Vec3::from_slice(&own[1][..3])) * 0.5
    };
    // From game space to a space that looks from the sun, with z toward it.
    let views = ways
        .map(|way| Mat3::from_quat(Quat::from_rotation_arc(way.normalize_or(Vec3::Z), Vec3::Z)));
    let mut maps: Vec<[Option<Map>; 2]> = (area.trees.iter())
        .map(|tree| {
            [0, 1].map(|sun| {
                let all = tree
                    .twigs
                    .clone()
                    .map(twig)
                    .chain(tree.wood.clone().map(wood));
                Map::round(
                    all.filter(|_| ways[sun] != Vec3::ZERO)
                        .map(|p| views[sun] * p),
                )
            })
        })
        .collect();
    for solid in level {
        let (corners, indices) = solid.parts();
        for (sun, view) in views
            .iter()
            .enumerate()
            .filter(|(sun, _)| ways[*sun] != Vec3::ZERO)
        {
            let place = Mat4::from_mat3(*view) * solid.place;
            let seen: Vec<Vec3> = (corners.iter())
                .map(|&p| place.transform_point3(Vec3::from_array(p)))
                .collect();
            let (low, high) = (seen.iter()).fold((Vec3::MAX, Vec3::MIN), |(low, high), p| {
                (low.min(*p), high.max(*p))
            });
            for map in maps.iter_mut().filter_map(|maps| maps[sun].as_mut()) {
                let far = map.low + map.size.as_vec2() * CELL_M;
                if high.z <= map.back
                    || high.truncate().cmplt(map.low).any()
                    || low.truncate().cmpgt(far).any()
                {
                    continue;
                }
                for three in indices.as_chunks::<3>().0 {
                    let [Some(&a), Some(&b), Some(&c)] = three.map(|k| seen.get(k as usize)) else {
                        continue;
                    };
                    map.draw([a, b, c]);
                }
            }
        }
    }
    for (number, tree) in area.trees.iter().enumerate() {
        for (sun, (way, view)) in ways.into_iter().zip(views).enumerate() {
            let Some(map) = &maps[number][sun] else {
                continue;
            };
            let share = |at: Vec3| {
                let others = area.trees.iter().enumerate().filter(|(k, _)| *k != number);
                map.share(view * at)
                    * others
                        .map(|(_, other)| other.shade.behind(at, way))
                        .product::<f32>()
            };
            for k in tree.twigs.clone() {
                out.twigs[k][sun] = share(twig(k));
            }
            for k in tree.wood.clone() {
                out.wood[k][sun] = share(wood(k));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wall_before_the_sun_shades_what_is_behind_it() {
        let points = [Vec3::ZERO, Vec3::new(2.0, 0.0, 0.0)];
        let mut map = Map::round(points.into_iter()).expect("two points");
        let wall = |z: f32| {
            [
                Vec3::new(1.0, -9.0, z),
                Vec3::new(9.0, 0.0, z),
                Vec3::new(1.0, 9.0, z),
            ]
        };
        map.draw(wall(-1.0));
        assert_eq!(map.share(points[1]), 1.0, "it is behind the twig");
        map.draw(wall(5.0));
        assert_eq!((map.share(points[0]), map.share(points[1])), (1.0, 0.0));
        let edge = map.share(Vec3::new(1.0, 0.0, 0.0));
        assert!(edge > 0.2 && edge < 0.8, "{edge}");
    }
}
