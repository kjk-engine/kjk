//! The floors the rooms draw, for what is drawn on them (`foot_plant`): a
//! body's feet stand on the floor the player sees, not only on the sim's
//! collision. KOTOR's walkmesh is coarser than its drawn ground (the Dune
//! Sea's dunes), and the collision leaves out drawn floor within a step of
//! the walkmesh (`collision_odyssey`'s floor clutter: the dunes' sand, a
//! stair's steps over its ramp), so a foot set on the collision floats over
//! the drawn ground or sinks into it. View only, built once per scene from
//! the rooms' opaque meshes that face up enough to stand on, and from the
//! ground a mod adds to them (`added_floors`).
//!
//! The floors are kept in a grid of `CELL_M` squares seen from above, each
//! with the triangles over it, so the floor under a point costs the few
//! triangles of its square.

use asset_odyssey::model::MeshIr;
use bevy::math::{IVec2, Vec2, Vec3};
use collision::player::WALKABLE_NORMAL_Z;

use crate::ground_lean::Floor;
use crate::viewer::LoadedScene;

/// The side (metres) of a grid square.
const CELL_M: f32 = 1.0;

/// The drawn floors of a scene's rooms (game space).
#[derive(Debug, Default)]
pub struct DrawnFloor {
    triangles: Vec<[Vec3; 3]>,
    /// The squares, by their corner in `CELL_M` steps: the triangles over
    /// each, by their place in `triangles`.
    cells: std::collections::HashMap<IVec2, Vec<u32>>,
}

/// Extra margin (metres) around a room's walkable floor bounds when indexing
/// drawn floor triangles, so nearby stairs/clutter are covered while huge
/// distant skybox/backdrop triangles cannot explode the 1 m cell grid.
const ROOM_BOUNDS_PAD_M: f32 = 4.0;

impl DrawnFloor {
    /// The floors `scene`'s rooms draw: the triangles of each room's opaque
    /// meshes whose up is walkable (`WALKABLE_NORMAL_Z`), placed where the
    /// room stands. A room with no walkable floor of its own (a sky, a
    /// backdrop) draws none.
    pub fn of(scene: &LoadedScene) -> DrawnFloor {
        let mut floor = DrawnFloor::default();
        for room in scene.rooms.iter().filter(|room| !room.floor.is_empty()) {
            let Some(placed) = room.model.and_then(|model| scene.models.get(model)) else {
                continue;
            };
            let mut walk_low = Vec2::splat(f32::INFINITY);
            let mut walk_high = Vec2::splat(f32::NEG_INFINITY);
            for tri in &room.floor {
                for p in tri {
                    let xy = Vec2::new(p[0], p[1]);
                    walk_low = walk_low.min(xy);
                    walk_high = walk_high.max(xy);
                }
            }
            let bounds = (
                ((walk_low - Vec2::splat(ROOM_BOUNDS_PAD_M)) / CELL_M)
                    .floor()
                    .as_ivec2(),
                ((walk_high + Vec2::splat(ROOM_BOUNDS_PAD_M)) / CELL_M)
                    .floor()
                    .as_ivec2(),
            );
            let placement = crate::scene::placement(placed);
            let replaced = if scene.baked {
                crate::replacement::draw_meshes(&scene.area_data, &placed.ir, true)
            } else {
                crate::replacement::unbaked_meshes(&scene.area_data, &placed.ir, true)
            };
            for mesh in placed
                .ir
                .meshes
                .iter()
                .chain(added_floors(&placed.ir.meshes, replaced.as_deref()))
                // Opaque, and drawn: a room's untextured shadow mesh (a
                // shadow box's lid) is not (`crate::surface::mesh_drawn`).
                .filter(|mesh| {
                    mesh.transparency_hint == 0
                        && !(mesh.shadow && mesh.texture.is_none() && mesh.lightmap.is_none())
                })
            {
                let Some(node) = placed.ir.nodes.get(mesh.node) else {
                    continue;
                };
                let place = placement * crate::scene::to_mat4(&node.world);
                let corner = |i: u32| {
                    let at = mesh.positions.get(i as usize)?;
                    Some(place.transform_point3(Vec3::from_array(*at)))
                };
                for &[i, j, k] in mesh.indices.as_chunks::<3>().0 {
                    let (Some(a), Some(b), Some(c)) = (corner(i), corner(j), corner(k)) else {
                        continue;
                    };
                    floor.add_bounded([a, b, c], Some(bounds));
                }
            }
        }
        floor
    }

    /// The floors among `triangles` (game space).
    pub fn of_triangles(triangles: impl IntoIterator<Item = [Vec3; 3]>) -> DrawnFloor {
        let mut floor = DrawnFloor::default();
        for corners in triangles {
            floor.add_bounded(corners, None);
        }
        floor
    }

    /// Keeps `corners` if it faces up enough to stand on, in every square
    /// it lies over (clamped to `bounds` when provided).
    fn add_bounded(&mut self, corners: [Vec3; 3], bounds: Option<(IVec2, IVec2)>) {
        let [a, b, c] = corners;
        let Some(up) = (b - a).cross(c - a).try_normalize() else {
            return;
        };
        if up.z < WALKABLE_NORMAL_Z {
            return;
        }
        let mut low = (a.min(b).min(c).truncate() / CELL_M).floor().as_ivec2();
        let mut high = (a.max(b).max(c).truncate() / CELL_M).floor().as_ivec2();
        if let Some((min_cell, max_cell)) = bounds {
            if high.x < min_cell.x
                || low.x > max_cell.x
                || high.y < min_cell.y
                || low.y > max_cell.y
            {
                return;
            }
            low = low.max(min_cell);
            high = high.min(max_cell);
        }
        let index = self.triangles.len() as u32;
        self.triangles.push(corners);
        for x in low.x..=high.x {
            for y in low.y..=high.y {
                self.cells.entry(IVec2::new(x, y)).or_default().push(index);
            }
        }
    }

    /// How many triangles it keeps.
    pub fn len(&self) -> usize {
        self.triangles.len()
    }

    /// Whether it keeps none.
    pub fn is_empty(&self) -> bool {
        self.triangles.is_empty()
    }

    /// The highest drawn floor straight down from `from` (game space,
    /// metres) no lower than the height `bottom`: its height and its up.
    pub fn below(&self, from: Vec3, bottom: f32) -> Option<Floor> {
        let at = from.truncate();
        let cell = (at / CELL_M).floor().as_ivec2();
        let mut found: Option<Floor> = None;
        for &index in self.cells.get(&cell).into_iter().flatten() {
            let [a, b, c] = self.triangles[index as usize];
            let Some(z) = height_over(at, [a, b, c]) else {
                continue;
            };
            if z > from.z || z < bottom || found.is_some_and(|f| f.z >= z) {
                continue;
            }
            let normal = (b - a).cross(c - a).normalize_or(Vec3::Z);
            found = Some(Floor { z, normal });
        }
        found
    }
}

/// The meshes a mod adds to a room (`replacement`) that lie on its ground,
/// such as sand banked against a wall: each stands on the node of one of the
/// room's `own` meshes and is drawn with that mesh's texture. `drawn` holds
/// the room's own meshes first, then the added ones.
fn added_floors<'a>(
    own: &'a [MeshIr],
    drawn: Option<&'a Vec<MeshIr>>,
) -> impl Iterator<Item = &'a MeshIr> {
    (drawn.into_iter().flatten().skip(own.len())).filter(|added| {
        added.texture.is_some()
            && (own.iter()).any(|mesh| mesh.node == added.node && mesh.texture == added.texture)
    })
}

/// The height of the triangle `[a, b, c]` over `at` seen from above, where
/// `at` lies within it.
fn height_over(at: Vec2, [a, b, c]: [Vec3; 3]) -> Option<f32> {
    let (a2, b2, c2) = (a.truncate(), b.truncate(), c.truncate());
    let area = (b2 - a2).perp_dot(c2 - a2);
    if area.abs() < 1e-9 {
        return None;
    }
    let u = (c2 - b2).perp_dot(at - b2) / area;
    let v = (a2 - c2).perp_dot(at - c2) / area;
    let w = 1.0 - u - v;
    const EDGE: f32 = -1e-5;
    (u >= EDGE && v >= EDGE && w >= EDGE).then_some(u * a.z + v * b.z + w * c.z)
}
