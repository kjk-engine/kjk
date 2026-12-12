//! Which rooms a fight's light reaches. A fight's light is a bolt, a
//! blade, a flash or a power (`material::LIGHT_COMBAT`). It lights only
//! the rooms linked with the room it is in, so it does not light the far
//! side of a wall. Room culling draws the rooms linked with the camera's
//! room by the same rule (`linked`).
//!
//! What a scene's rooms give the lights is worked out once, when the scene
//! is spawned (`FightRooms::new`): each room's mask of the rooms its lights
//! do not reach, and the bounds used to find a light's room quickly.

use bevy::prelude::*;

use crate::material::VIS_ROOMS;
use crate::viewer::RoomView;

/// How far above a light a floor may lie (metres) and still count as the
/// floor under it. A bolt skimming a ramp flies a little below the ramp's
/// higher end.
const FLOOR_ABOVE_LIGHT: f32 = 0.5;

/// How far below a light a floor may lie (metres) and still count as the
/// floor of the room the light is in. A light higher than this over a
/// floor is over a pit, a drop or ground nobody walks on. The room whose
/// bounds hold it is taken instead, not a room far below.
const FLOOR_BELOW_LIGHT: f32 = 4.0;

/// Whether a room is only seen. A room is only seen when the game ships
/// it no walkable floor and its walkmesh read without error. Skies,
/// backdrops and set pieces are such rooms. No VIS lists them.
pub(crate) fn seen_only(room: &RoomView) -> bool {
    room.floor.is_empty() && room.floor_error.is_none()
}

/// Whether room `from`'s VIS lists room `to`.
fn lists(rooms: &[RoomView], from: usize, to: usize) -> bool {
    rooms[from]
        .visible
        .iter()
        .any(|name| name.eq_ignore_ascii_case(&rooms[to].name))
}

/// Whether room `b` is linked with room `a`. A room is linked with itself
/// and with every room either of their VIS lists names. K1 makes every link
/// mutual, so a link one way counts both ways. A room that is only seen is
/// linked with every room, because no VIS lists it. In an area with no VIS
/// file every room is linked with every room, because KOTOR 2 then turns
/// its room culling off. Culling draws the rooms linked with the camera's
/// room. A fight's light lights the rooms linked with its own.
pub(crate) fn linked(rooms: &[RoomView], a: usize, b: usize) -> bool {
    a == b || rooms[a].sees_all || lists(rooms, a, b) || lists(rooms, b, a) || seen_only(&rooms[b])
}

/// Side length (metres) of each cell in a room floor's 2D spatial grid.
const FLOOR_GRID_CELL: f32 = 4.0;

/// Coarse 2D grid over a room's walkable floor triangles so `room_of` only tests
/// the handful of triangles overlapping `(at.x, at.y)` instead of the whole room.
struct FloorGrid {
    origin: Vec2,
    inv_cell: f32,
    cols: usize,
    rows: usize,
    /// `(offset, len)` into `tris` for each cell.
    cells: Vec<(u32, u32)>,
    /// Indices into `RoomView::floor`.
    tris: Vec<u32>,
}

impl FloorGrid {
    fn build(floor: &[[[f32; 3]; 3]], low: Vec3, high: Vec3) -> Self {
        let span_x = (high.x - low.x).max(0.0);
        let span_y = (high.y - low.y).max(0.0);
        let cell = FLOOR_GRID_CELL.max(span_x / 64.0).max(span_y / 64.0);
        let inv_cell = 1.0 / cell;
        let cols = ((span_x * inv_cell).floor() as usize + 1).max(1);
        let rows = ((span_y * inv_cell).floor() as usize + 1).max(1);
        let origin = Vec2::new(low.x, low.y);
        let mut buckets: Vec<Vec<u32>> = vec![Vec::new(); cols * rows];
        for (tri_idx, [a, b, c]) in floor.iter().enumerate() {
            let min_x = a[0].min(b[0]).min(c[0]);
            let max_x = a[0].max(b[0]).max(c[0]);
            let min_y = a[1].min(b[1]).min(c[1]);
            let max_y = a[1].max(b[1]).max(c[1]);
            let c0 = (((min_x - origin.x) * inv_cell).floor() as isize).clamp(0, cols as isize - 1)
                as usize;
            let c1 = (((max_x - origin.x) * inv_cell).floor() as isize).clamp(0, cols as isize - 1)
                as usize;
            let r0 = (((min_y - origin.y) * inv_cell).floor() as isize).clamp(0, rows as isize - 1)
                as usize;
            let r1 = (((max_y - origin.y) * inv_cell).floor() as isize).clamp(0, rows as isize - 1)
                as usize;
            for r in r0..=r1 {
                for col in c0..=c1 {
                    buckets[r * cols + col].push(tri_idx as u32);
                }
            }
        }
        let mut cells = Vec::with_capacity(cols * rows);
        let mut tris = Vec::new();
        for bucket in buckets {
            let start = tris.len() as u32;
            let len = bucket.len() as u32;
            tris.extend(bucket);
            cells.push((start, len));
        }
        Self {
            origin,
            inv_cell,
            cols,
            rows,
            cells,
            tris,
        }
    }

    fn cell_tris(&self, x: f32, y: f32) -> &[u32] {
        let col = (((x - self.origin.x) * self.inv_cell).floor() as isize)
            .clamp(0, self.cols as isize - 1) as usize;
        let row = (((y - self.origin.y) * self.inv_cell).floor() as isize)
            .clamp(0, self.rows as isize - 1) as usize;
        let (start, len) = self.cells[row * self.cols + col];
        &self.tris[start as usize..(start + len) as usize]
    }
}

/// What a scene's rooms give a fight's light, worked out once per scene.
#[derive(Default)]
pub(crate) struct FightRooms {
    /// For each room, the rooms a light in it does not reach, as
    /// `GpuLight::unseen`'s bits.
    unseen: Vec<UVec4>,
    /// Each room's walkable floor: its lowest and highest corner, game
    /// space. `None` for a room with no floor.
    floors: Vec<Option<(Vec3, Vec3)>>,
    /// Per-room 2D triangle grid matching `floors`.
    floor_grids: Vec<Option<FloorGrid>>,
    /// Each room's model's lowest and highest corner, game space.
    bounds: Vec<Option<(Vec3, Vec3)>>,
}

impl FightRooms {
    /// The masks and bounds of `rooms`, whose models span `bounds`.
    pub(crate) fn new(rooms: &[RoomView], bounds: &[Option<(Vec3, Vec3)>]) -> FightRooms {
        let unseen = (0..rooms.len())
            .map(|here| {
                let mut bits = [0u32; 4];
                for room in 0..rooms.len().min(VIS_ROOMS) {
                    if !linked(rooms, here, room) {
                        bits[room / 32] |= 1 << (room % 32);
                    }
                }
                UVec4::from_array(bits)
            })
            .collect();
        let floors: Vec<Option<(Vec3, Vec3)>> = rooms
            .iter()
            .map(|room| {
                room.floor
                    .iter()
                    .flatten()
                    .map(|corner| Vec3::from_array(*corner))
                    .fold(None, |span, corner| match span {
                        None => Some((corner, corner)),
                        Some((low, high)) => Some((corner.min(low), corner.max(high))),
                    })
            })
            .collect();
        let floor_grids = rooms
            .iter()
            .zip(&floors)
            .map(|(room, span)| span.map(|(low, high)| FloorGrid::build(&room.floor, low, high)))
            .collect();
        FightRooms {
            unseen,
            floors,
            floor_grids,
            bounds: bounds.to_vec(),
        }
    }

    /// The rooms a fight's light in room `room` does not reach. A room the
    /// scene does not have reaches everything.
    pub(crate) fn unseen(&self, room: usize) -> UVec4 {
        self.unseen.get(room).copied().unwrap_or(UVec4::ZERO)
    }

    /// The room a fight's light at `at` (game space) is in. That is the
    /// room whose floor is under it: the highest floor at its x and y that
    /// lies no more than `FLOOR_ABOVE_LIGHT` above it and no more than
    /// `FLOOR_BELOW_LIGHT` below it. Over no such floor (a pit, a table, a
    /// ledge off the walkmesh), it is the smallest room whose model's
    /// bounds hold the light. Outside every room it is in none, and then
    /// it reaches every room.
    pub(crate) fn room_of(&self, rooms: &[RoomView], at: Vec3) -> Option<usize> {
        let mut best: Option<(usize, f32)> = None;
        for (index, room) in rooms.iter().enumerate() {
            let Some(Some((low, high))) = self.floors.get(index) else {
                continue;
            };
            let over = at.x >= low.x && at.x <= high.x && at.y >= low.y && at.y <= high.y;
            if !over || low.z > at.z + FLOOR_ABOVE_LIGHT || high.z < at.z - FLOOR_BELOW_LIGHT {
                continue;
            }
            if let Some(Some(grid)) = self.floor_grids.get(index) {
                for &tri_idx in grid.cell_tris(at.x, at.y) {
                    let [a, b, c] = room.floor[tri_idx as usize];
                    let Some(z) = crate::scene::height_at(a, b, c, at.x, at.y) else {
                        continue;
                    };
                    let near = z <= at.z + FLOOR_ABOVE_LIGHT && z >= at.z - FLOOR_BELOW_LIGHT;
                    if near && best.is_none_or(|(_, top)| z > top) {
                        best = Some((index, z));
                    }
                }
            } else {
                for [a, b, c] in &room.floor {
                    let Some(z) = crate::scene::height_at(*a, *b, *c, at.x, at.y) else {
                        continue;
                    };
                    let near = z <= at.z + FLOOR_ABOVE_LIGHT && z >= at.z - FLOOR_BELOW_LIGHT;
                    if near && best.is_none_or(|(_, top)| z > top) {
                        best = Some((index, z));
                    }
                }
            }
        }
        if let Some((index, _)) = best {
            return Some(index);
        }
        let volume = |(low, high): (Vec3, Vec3)| (high - low).max(Vec3::ZERO).element_product();
        self.bounds
            .iter()
            .enumerate()
            .filter_map(|(index, bounds)| Some((index, (*bounds)?)))
            .filter(|(_, (low, high))| at.cmpge(*low).all() && at.cmple(*high).all())
            .min_by(|a, b| volume(a.1).total_cmp(&volume(b.1)))
            .map(|(index, _)| index)
    }
}

#[cfg(feature = "probes")]
pub mod probes;
