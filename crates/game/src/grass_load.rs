//! What the grass makes from an area while the area loads, off the main
//! thread: each tuft's ground light and the lightmap and texture under it,
//! and the flora's shapes and chosen plants (`prepare`). The area's loader
//! (`viewer`) calls it, and the grass's crate (`game_grass`) draws what it
//! made. Also the two resources that kjk Studio and the loader change and
//! the grass reads: `FloraRedraw` and `FloraView`.

use asset_odyssey::grass::Tuft;
use bevy::prelude::*;

use crate::scene;
use crate::viewer::SceneGrass;

/// Changed when the loaded scene's grass was placed again without the
/// scene changing (`viewer::rebuild_flora`): the grass is spawned again.
#[derive(Resource, Default)]
pub struct FloraRedraw(pub u64);

/// How the shaped grass is drawn: as plants, or as a map of the plants,
/// unlit and with no fade, for a look at where each grows. The game always
/// draws plants. kjk Studio's `flora view` command chooses.
#[derive(Resource, Default, Clone, Copy, Debug, PartialEq, Eq)]
pub enum FloraView {
    #[default]
    Plants,
    /// Each layer in the colour of its height: feet pale green, hips
    /// yellow, head red, above blue.
    Layers,
    /// Each plant kind in its flora file's `map` colour.
    Kinds,
}

/// Each tuft's ground light: the self-illumination of the mesh drawn under
/// it, where that mesh has no lightmap. Such a mesh of a room is lit by its
/// self-illumination and the lights meant for static meshes
/// (`odyssey.wesl`), and the walkmesh the tufts grow on is often another
/// mesh with none. `drawn` are the meshes the floor is drawn with, the same
/// that `ground_lightmap` reads: the room's own meshes can differ from them,
/// and a tuft judged over another floor than its neighbour's took another
/// light, which showed as blocks where their cards cross. A tuft over a
/// lightmapped mesh, or over no mesh within `GROUND_REACH_M`, takes the
/// light of the nearest tuft over a mesh with none, or full light when no
/// tuft is. Where its patch lights it from the lightmap, the shader does
/// not read this light; where it does not, the tuft is lit as its
/// neighbours are, not at full light.
pub fn ground_light(
    drawn: &[asset_odyssey::model::MeshIr],
    tufts: &[Tuft],
    under: &[Option<Under>],
) -> Vec<[f32; 3]> {
    let own: Vec<Option<[f32; 3]>> = (under.iter())
        .map(|under| {
            let mesh = &drawn[under.as_ref()?.mesh];
            mesh.lightmap.is_none().then_some(mesh.self_illum)
        })
        .collect();
    let at = |i: usize| Vec3::from_array(tufts[i].position);
    let over = Nearest::new(
        (0..tufts.len())
            .filter(|&i| own[i].is_some())
            .map(at)
            .collect(),
    );
    let lights: Vec<[f32; 3]> = own.iter().flatten().copied().collect();
    crate::wall_shape::on_all_cores(tufts.len(), TUFTS_A_TASK, |i| {
        own[i].unwrap_or_else(|| over.of(at(i)).map_or([1.0; 3], |nearest| lights[nearest]))
    })
}

/// The texture of the mesh drawn under each tuft (`under`, among `drawn`)
/// and the tuft's place on it, for the flora's pieces that take the floor's
/// colour (`flora::Kind::floor`). None over no mesh.
pub fn ground_texture(
    drawn: &[asset_odyssey::model::MeshIr],
    under: &[Option<Under>],
) -> Vec<Option<(String, [f32; 2])>> {
    (under.iter())
        .map(|under| {
            let under = under.as_ref()?;
            let mesh = &drawn[under.mesh];
            let name = mesh.texture.as_deref()?.to_ascii_lowercase();
            if mesh.uv1.len() != mesh.positions.len() {
                return None;
            }
            let [a, b, c] = under
                .corners
                .map(|i| Vec2::from_array(mesh.uv1[i as usize]));
            Some((name, (a + (b - a) * under.u + (c - a) * under.v).to_array()))
        })
        .collect()
}

/// The place a tuft over a drawn mesh with no lightmap takes on the
/// patch's ground lightmap: off the map, so that the shader lights that
/// tuft as it lights a patch with no lightmap (`GROUND_UNLIT` in
/// `grass.wesl`), as KOTOR lights that mesh.
pub const GROUND_UNLIT: [f32; 2] = [-8.0, -8.0];

/// Whether a tuft's place on its patch's ground lightmap is `GROUND_UNLIT`.
pub fn is_ground_unlit(place: [f32; 2]) -> bool {
    place[0] < -4.0
}

/// The lightmap of the meshes drawn under the room's grass, and each tuft's
/// place on it, where the walkmesh the grass grows on has no lightmap but
/// a mesh drawn under it has one. A new lightmap of the room's replacement
/// (`replacement::new_lightmaps`) comes first, else the meshes' own, as
/// KOTOR's rooms carry them. Of those, the patch takes the lightmap that
/// the most tufts stand over. A tuft over a mesh with no lightmap takes
/// `GROUND_UNLIT`. A tuft over no mesh, or over a mesh with another
/// lightmap, takes the place of the nearest tuft that has one. `None` when
/// no tuft is over a lightmap.
pub fn ground_lightmap(
    ir: &asset_odyssey::model::ModelIr,
    drawn: &[asset_odyssey::model::MeshIr],
    origin: [f32; 3],
    tufts: &[Tuft],
    under: &[Option<Under>],
) -> Option<(String, Vec<[f32; 2]>)> {
    let is_any = |mesh: &asset_odyssey::model::MeshIr| {
        mesh.lightmap.is_some() && mesh.uv2.len() == mesh.positions.len()
    };
    let new = crate::replacement::new_lightmaps(ir, drawn);
    let is_new = |mesh: &asset_odyssey::model::MeshIr| {
        mesh.lightmap.as_deref().is_some_and(|name| {
            new.iter()
                .any(|known| known.name.eq_ignore_ascii_case(name))
        }) && mesh.uv2.len() == mesh.positions.len()
    };
    let found = lightmap_under(drawn, tufts, under, is_new)
        .or_else(|| lightmap_under(drawn, tufts, under, is_any));
    // A test (`KJK_GRASS_LIGHT_LOG`): how many of the patch's tufts stand
    // over each kind of mesh, and which lightmap the patch takes.
    if std::env::var_os("KJK_GRASS_LIGHT_LOG").is_some() {
        let mut over_none = 0;
        let mut over: std::collections::BTreeMap<String, usize> = Default::default();
        for under in under.iter() {
            let Some(under) = under else {
                over_none += 1;
                continue;
            };
            let mesh = &drawn[under.mesh];
            let key = format!(
                "{}/{}",
                mesh.texture.as_deref().unwrap_or("-"),
                mesh.lightmap.as_deref().unwrap_or("-")
            );
            *over.entry(key).or_default() += 1;
        }
        let unlit = found.as_ref().map_or(0, |(_, places)| {
            places.iter().filter(|p| is_ground_unlit(**p)).count()
        });
        bevy::log::info!(
            "grass light: room at {origin:?}, {} tufts, {over_none} over no mesh, over {over:?}, lightmap {:?}, {unlit} lit as unlit ground",
            tufts.len(),
            found.as_ref().map(|f| &f.0),
        );
    }
    found
}

/// The lightmap that `takes` the meshes under the most tufts, and each
/// tuft's place on it, as `ground_lightmap` gives them.
fn lightmap_under(
    drawn: &[asset_odyssey::model::MeshIr],
    tufts: &[Tuft],
    under: &[Option<Under>],
    takes: impl Fn(&asset_odyssey::model::MeshIr) -> bool,
) -> Option<(String, Vec<[f32; 2]>)> {
    // Each mesh's lightmap among those taken, by its number in `names`.
    let mut names: Vec<String> = Vec::new();
    let lightmaps: Vec<Option<usize>> = (drawn.iter())
        .map(|mesh| {
            let name = (mesh.lightmap.as_deref())
                .filter(|_| takes(mesh))?
                .to_ascii_lowercase();
            Some(names.iter().position(|n| *n == name).unwrap_or_else(|| {
                names.push(name);
                names.len() - 1
            }))
        })
        .collect();
    let mut counts = vec![0usize; names.len()];
    for under in under.iter().flatten() {
        if let Some(lightmap) = lightmaps[under.mesh] {
            counts[lightmap] += 1;
        }
    }
    let taken = (0..names.len())
        .filter(|&n| counts[n] > 0)
        .max_by(|&a, &b| {
            counts[a]
                .cmp(&counts[b])
                .then_with(|| names[b].cmp(&names[a]))
        })?;
    let places: Vec<Option<[f32; 2]>> = under
        .iter()
        .map(|under| {
            let under = under.as_ref()?;
            let mesh = &drawn[under.mesh];
            if mesh.lightmap.is_none() {
                return Some(GROUND_UNLIT);
            }
            if lightmaps[under.mesh] != Some(taken) {
                return None;
            }
            let [a, b, c] = under
                .corners
                .map(|i| Vec2::from_array(mesh.uv2[i as usize]));
            Some((a + (b - a) * under.u + (c - a) * under.v).to_array())
        })
        .collect();
    let flat = |i: usize| Vec3::new(tufts[i].position[0], tufts[i].position[1], 0.0);
    let known = Nearest::new(
        (0..tufts.len())
            .filter(|&i| places[i].is_some())
            .map(flat)
            .collect(),
    );
    let known_places: Vec<[f32; 2]> = places.iter().flatten().copied().collect();
    let places = crate::wall_shape::on_all_cores(tufts.len(), TUFTS_A_TASK, |i| {
        places[i].unwrap_or_else(|| {
            known
                .of(flat(i))
                .map_or([0.0; 2], |nearest| known_places[nearest])
        })
    });
    Some((names.swap_remove(taken), places))
}

/// Points on a grid of cells seen from above, for the nearest one of them.
struct Nearest {
    points: Vec<Vec3>,
    cell: f32,
    low: Vec2,
    size: [i64; 2],
    /// Where each cell's points start in `order`, and where the last ends.
    starts: Vec<u32>,
    /// The points' numbers, cell by cell.
    order: Vec<u32>,
}

impl Nearest {
    /// The most cells of the grid.
    const CELLS: f32 = 65536.0;

    fn new(points: Vec<Vec3>) -> Nearest {
        let (low, high) = points
            .iter()
            .fold((Vec2::INFINITY, Vec2::NEG_INFINITY), |(low, high), p| {
                (low.min(p.truncate()), high.max(p.truncate()))
            });
        let span = (high - low).max(Vec2::ZERO);
        let cell = (span.x * span.y / Self::CELLS).sqrt();
        let cell = cell.max(span.max_element() / Self::CELLS).max(0.25);
        let mut grid = Nearest {
            size: [span.x, span.y].map(|span| (span / cell) as i64 + 1),
            cell,
            low,
            starts: Vec::new(),
            order: vec![0; points.len()],
            points,
        };
        let cells: Vec<usize> = (grid.points.iter())
            .map(|point| {
                let [x, y] = grid.cell_of(point.truncate());
                (y * grid.size[0] + x) as usize
            })
            .collect();
        let mut starts = vec![0u32; (grid.size[0] * grid.size[1]) as usize + 1];
        for cell in &cells {
            starts[cell + 1] += 1;
        }
        for cell in 1..starts.len() {
            starts[cell] += starts[cell - 1];
        }
        let mut next = starts.clone();
        for (number, cell) in (0..).zip(cells) {
            grid.order[next[cell] as usize] = number;
            next[cell] += 1;
        }
        grid.starts = starts;
        grid
    }

    /// The cell of `at`, or for a point beside the grid the cell nearest it.
    fn cell_of(&self, at: Vec2) -> [i64; 2] {
        let cell = (at - self.low) / self.cell;
        [
            (cell.x as i64).clamp(0, self.size[0] - 1),
            (cell.y as i64).clamp(0, self.size[1] - 1),
        ]
    }

    /// The number of the point nearest `at`, the first of those as near.
    fn of(&self, at: Vec3) -> Option<usize> {
        let [x, y] = self.cell_of(at.truncate());
        let mut best: Option<(f32, u32)> = None;
        for ring in 0..self.size[0].max(self.size[1]) {
            // A point of this ring is at least `ring - 1` cells away. The
            // slack is for the rounding of the distances.
            let least = (ring - 1).max(0) as f32 * self.cell;
            if best.is_some_and(|(nearest, _)| least * least * 0.999 > nearest) {
                break;
            }
            for row in (y - ring).max(0)..=(y + ring).min(self.size[1] - 1) {
                let whole = row == y - ring || row == y + ring;
                let step = if whole || ring == 0 { 1 } else { 2 * ring };
                for column in (x - ring..=x + ring).step_by(step as usize) {
                    if column < 0 || column >= self.size[0] {
                        continue;
                    }
                    let cell = (row * self.size[0] + column) as usize;
                    for &number in
                        &self.order[self.starts[cell] as usize..self.starts[cell + 1] as usize]
                    {
                        let distance = at.distance_squared(self.points[number as usize]);
                        if best.is_none_or(|(nearest, first)| {
                            (distance.total_cmp(&nearest).then(number.cmp(&first))).is_lt()
                        }) {
                            best = Some((distance, number));
                        }
                    }
                }
            }
        }
        best.map(|(_, number)| number as usize)
    }
}

/// The triangle drawn under a tuft: the number of its mesh, its corners, and
/// the tuft's place on it.
pub struct Under {
    mesh: usize,
    corners: [u32; 3],
    u: f32,
    v: f32,
}

/// The side of the cells `under_tufts` sorts the triangles into, in metres.
const UNDER_CELL_M: f32 = 2.0;

/// For each tuft, the triangle of `meshes` (meshes of `ir`'s nodes) whose
/// height under or over the tuft is the nearest, within `GROUND_REACH_M`.
pub fn under_tufts(
    ir: &asset_odyssey::model::ModelIr,
    meshes: &[asset_odyssey::model::MeshIr],
    origin: [f32; 3],
    tufts: &[Tuft],
) -> Vec<Option<Under>> {
    const GROUND_REACH_M: f32 = 1.0;
    let rest = crate::scene::node_rest_transforms(&ir.nodes);
    let shift = Vec3::from_array(origin);
    let cell = |p: Vec2| {
        (
            (p.x / UNDER_CELL_M).floor() as i32,
            (p.y / UNDER_CELL_M).floor() as i32,
        )
    };
    // Only the triangles in a cell with a tuft are kept.
    let mut cells: bevy::platform::collections::HashMap<(i32, i32), u32> = Default::default();
    let cell_of: Vec<u32> = (tufts.iter())
        .map(|tuft| {
            let count = cells.len() as u32;
            *(cells.entry(cell(Vec2::new(tuft.position[0], tuft.position[1])))).or_insert(count)
        })
        .collect();
    let Some((low, high)) = cells.keys().fold(None, |all, &(x, y)| {
        let ((lx, ly), (hx, hy)) = all.unwrap_or(((x, y), (x, y)));
        Some(((lx.min(x), ly.min(y)), (hx.max(x), hy.max(y))))
    }) else {
        return Vec::new();
    };
    type Triangle = ([Vec3; 3], usize, [u32; 3]);
    let of_meshes = crate::wall_shape::on_all_cores(meshes.len(), 8, |number| {
        let mesh = &meshes[number];
        let mut found: Vec<(u32, Triangle)> = Vec::new();
        if mesh.skinned {
            return found;
        }
        let place = rest.get(mesh.node).copied().unwrap_or(Mat4::IDENTITY);
        let points: Vec<Vec3> = (mesh.positions.iter())
            .map(|point| place.transform_point3(Vec3::from_array(*point)) + shift)
            .collect();
        for corners in mesh.indices.as_chunks::<3>().0 {
            let [Some(&a), Some(&b), Some(&c)] = corners.map(|i| points.get(i as usize)) else {
                continue;
            };
            let [fa, fb, fc] = [a, b, c].map(Vec3::truncate);
            let (lx, ly) = cell(fa.min(fb).min(fc));
            let (hx, hy) = cell(fa.max(fb).max(fc));
            if (hx - lx) * (hy - ly) > 4096 {
                continue;
            }
            for x in lx.max(low.0)..=hx.min(high.0) {
                for y in ly.max(low.1)..=hy.min(high.1) {
                    if let Some(&cell) = cells.get(&(x, y)) {
                        found.push((cell, ([a, b, c], number, *corners)));
                    }
                }
            }
        }
        found
    });
    let mut starts = vec![0u32; cells.len() + 1];
    for (cell, _) in of_meshes.iter().flatten() {
        starts[*cell as usize + 1] += 1;
    }
    for cell in 1..starts.len() {
        starts[cell] += starts[cell - 1];
    }
    let mut next = starts.clone();
    let none: Triangle = ([Vec3::ZERO; 3], 0, [0; 3]);
    let mut triangles = vec![none; starts[cells.len()] as usize];
    for (cell, triangle) in of_meshes.into_iter().flatten() {
        let slot = &mut next[cell as usize];
        triangles[*slot as usize] = triangle;
        *slot += 1;
    }
    crate::wall_shape::on_all_cores(tufts.len(), TUFTS_A_TASK, |i| {
        let at = Vec3::from_array(tufts[i].position);
        let cell = cell_of[i] as usize;
        let mut best: Option<(f32, Under)> = None;
        for &([a, b, c], mesh, corners) in
            &triangles[starts[cell] as usize..starts[cell + 1] as usize]
        {
            let (v0, v1, p) = ((b - a).truncate(), (c - a).truncate(), (at - a).truncate());
            let det = v0.x * v1.y - v1.x * v0.y;
            if det.abs() < 1e-8 {
                continue;
            }
            let u = (p.x * v1.y - v1.x * p.y) / det;
            let v = (v0.x * p.y - p.x * v0.y) / det;
            if u < -1e-4 || v < -1e-4 || u + v > 1.0001 {
                continue;
            }
            let gap = (a.z + u * (b.z - a.z) + v * (c.z - a.z) - at.z).abs();
            if gap < GROUND_REACH_M && best.as_ref().is_none_or(|(g, _)| gap < *g) {
                best = Some((
                    gap,
                    Under {
                        mesh,
                        corners,
                        u,
                        v,
                    },
                ));
            }
        }
        best.map(|(_, under)| under)
    })
}

/// The plants of the layers that stand taller than one layer, for how much
/// they hide the soil at a point (`flora::Place::covered`): each plant's point
/// and how far about it it hides the soil (`Flora::covers`), laid out cell by
/// cell on a grid.
struct Cover {
    /// The side of a cell, in metres.
    cell: f32,
    /// The grid's lowest cell, and how many cells it has each way.
    low: [i64; 2],
    size: [i64; 2],
    /// Where each cell's plants start in `plants`, and where the last ends.
    starts: Vec<u32>,
    plants: Vec<(Vec2, f32)>,
    /// The widest reach of a plant, in cells.
    reach: i64,
}

/// The side of `Cover`'s cells, in metres. Plants so far apart that the grid
/// would have more than `COVER_CELLS_MOST` cells get wider ones.
const COVER_CELL_M: f32 = 1.0;
const COVER_CELLS_MOST: i64 = 1 << 22;

impl Cover {
    /// The plants `chosen` of the layers that stand taller than `layer`
    /// (`flora::Layer::height`). A layer as tall does not count: seen from
    /// above, the soil shows between the blades of a carpet of short grass.
    fn of(
        grass: &SceneGrass,
        chosen: &[Option<Vec<u8>>],
        flora: &crate::flora::Flora,
        layer: usize,
    ) -> Cover {
        let mut plants = Vec::new();
        for (patch, kinds) in grass.patches.iter().zip(chosen) {
            let (Some(blades), Some(kinds)) = (&patch.blades, kinds) else {
                continue;
            };
            for (i, tuft) in blades.tufts.iter().enumerate() {
                let other = usize::from(blades.layer[i]);
                if kinds[i] == crate::flora::NONE
                    || flora.layers[other].height as u32 <= flora.layers[layer].height as u32
                {
                    continue;
                }
                let at = Vec2::new(tuft.position[0], tuft.position[1]);
                plants.push((at, flora.covers(kinds[i], tuft.size)));
            }
        }
        Cover::on_grid(&plants)
    }

    fn on_grid(plants: &[(Vec2, f32)]) -> Cover {
        let hides = |(at, reach): &&(Vec2, f32)| at.is_finite() && *reach > 0.0;
        let (mut low, mut high) = (Vec2::INFINITY, Vec2::NEG_INFINITY);
        let mut widest = 0.0f32;
        for (at, reach) in plants.iter().filter(hides) {
            (low, high) = (low.min(*at), high.max(*at));
            widest = widest.max(*reach);
        }
        let mut cover = Cover {
            cell: COVER_CELL_M,
            low: [0; 2],
            size: [0; 2],
            starts: vec![0],
            plants: Vec::new(),
            reach: 0,
        };
        if low.x > high.x {
            return cover;
        }
        loop {
            let (first, last) = (cover.cell_of(low), cover.cell_of(high));
            cover.low = first;
            cover.size = [0, 1].map(|way| last[way].saturating_sub(first[way]).saturating_add(1));
            if cover.size[0].saturating_mul(cover.size[1]) <= COVER_CELLS_MOST {
                break;
            }
            cover.cell *= 2.0;
        }
        cover.reach = (widest / cover.cell).ceil() as i64;
        let place = |cover: &Cover, at: Vec2| {
            let [x, y] = cover.cell_of(at);
            ((y - cover.low[1]) * cover.size[0] + x - cover.low[0]) as usize
        };
        let mut starts = vec![0u32; (cover.size[0] * cover.size[1]) as usize + 1];
        for (at, _) in plants.iter().filter(hides) {
            starts[place(&cover, *at) + 1] += 1;
        }
        for cell in 1..starts.len() {
            starts[cell] += starts[cell - 1];
        }
        let mut next = starts.clone();
        cover.plants = vec![(Vec2::ZERO, 0.0); starts[starts.len() - 1] as usize];
        for plant in plants.iter().filter(hides) {
            let slot = &mut next[place(&cover, plant.0)];
            cover.plants[*slot as usize] = *plant;
            *slot += 1;
        }
        cover.starts = starts;
        cover
    }

    fn cell_of(&self, at: Vec2) -> [i64; 2] {
        [
            (at.x / self.cell).floor() as i64,
            (at.y / self.cell).floor() as i64,
        ]
    }

    /// How much the plants hide the soil at `at` (game space), from 0 to 1:
    /// the most any one plant hides it. A plant hides it fully within half
    /// its reach of its point, and not at all past its reach.
    fn at(&self, at: [f32; 3]) -> f32 {
        let at = Vec2::new(at[0], at[1]);
        let [x, y] = self.cell_of(at);
        let [x, y] = [x.saturating_sub(self.low[0]), y.saturating_sub(self.low[1])];
        let (from, to) = (
            x.saturating_sub(self.reach).max(0),
            x.saturating_add(self.reach).min(self.size[0] - 1),
        );
        if from > to {
            return 0.0;
        }
        let mut most = 0.0f32;
        for row in
            y.saturating_sub(self.reach).max(0)..=y.saturating_add(self.reach).min(self.size[1] - 1)
        {
            let row = row * self.size[0];
            let plants = self.starts[(row + from) as usize] as usize
                ..self.starts[(row + to) as usize + 1] as usize;
            for (point, reach) in &self.plants[plants] {
                most = most.max(hidden(*point, *reach, at));
            }
        }
        most
    }
}

/// How much a plant at `point` that hides the soil `reach` metres about it
/// hides it at `at`.
fn hidden(point: Vec2, reach: f32, at: Vec2) -> f32 {
    let d = point.distance(at);
    let t = ((d - 0.5 * reach) / (0.5 * reach)).clamp(0.0, 1.0);
    1.0 - t * t * (3.0 - 2.0 * t)
}

#[cfg(test)]
mod cover_tests {
    use super::*;

    #[test]
    fn nearest_is_the_first_of_the_nearest_points() {
        let mut state = 0x2545_f491_4f6c_dd1d_u64;
        let mut next = move || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state >> 40) as f32 / (1u64 << 24) as f32
        };
        // Crowded and sparse points, a line of them, one, and none.
        for (count, wide, high) in [
            (2000, 50.0, 40.0),
            (60, 900.0, 5.0),
            (300, 300.0, 0.0),
            (1, 1.0, 1.0),
            (0, 1.0, 1.0),
        ] {
            let points: Vec<Vec3> = (0..count)
                .map(|_| {
                    let at = Vec3::new(next() * wide, next() * high, next() * 4.0);
                    // Rounded points share places, so some are as near.
                    if next() < 0.5 { at.round() } else { at }
                })
                .collect();
            let grid = Nearest::new(points.clone());
            for _ in 0..4000 {
                let at = Vec3::new(next() * wide * 1.6, next() * (high + 9.0), next() * 4.0);
                let at = (at - Vec3::new(wide * 0.3, 4.0, 0.0)).round();
                let whole = (0..points.len()).min_by(|&a, &b| {
                    at.distance_squared(points[a])
                        .total_cmp(&at.distance_squared(points[b]))
                });
                assert_eq!(grid.of(at), whole);
            }
        }
    }

    #[test]
    fn the_grid_gives_what_a_search_of_every_plant_gives() {
        let mut state = 0x2545_f491_4f6c_dd1d_u64;
        let mut next = move || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state >> 40) as f32 / (1u64 << 24) as f32
        };
        // Crowded plants, a few far apart, plants too far apart for cells of
        // one metre, and none.
        for (count, side) in [(900, 40.0), (12, 300.0), (6, 90_000.0), (0, 1.0)] {
            let plants: Vec<(Vec2, f32)> = (0..count)
                .map(|_| {
                    let at = Vec2::new(next(), next()) * side - Vec2::splat(side * 0.4);
                    let at = if next() < 0.2 { at.round() } else { at };
                    (at, if next() < 0.1 { 0.0 } else { next() * 3.0 })
                })
                .collect();
            let cover = Cover::on_grid(&plants);
            for n in 0..20_000 {
                let at = match plants.get(n % (2 * plants.len()).max(1)) {
                    Some((point, _)) => *point + Vec2::new(next(), next()) * 4.0 - 2.0,
                    None => Vec2::new(next(), next()) * (side + 20.0) - side * 0.4 - 10.0,
                };
                let whole = (plants.iter())
                    .filter(|(_, reach)| *reach > 0.0)
                    .fold(0.0f32, |most, (point, reach)| {
                        most.max(hidden(*point, *reach, at))
                    });
                assert_eq!(cover.at([at.x, at.y, 0.0]).to_bits(), whole.to_bits());
            }
        }
    }
}

/// How many tufts one task of `on_all_cores` works on at a time.
const TUFTS_A_TASK: usize = 1024;

/// The light under each shaped tuft of each patch, by which its plant is
/// chosen: its place's on the patch's lightmap, or the brightness of its
/// ground where it has none.
fn lights_under(
    textures: &std::collections::BTreeMap<String, asset_odyssey::texture::TextureIr>,
    grass: &SceneGrass,
) -> Vec<Vec<f32>> {
    grass
        .patches
        .iter()
        .map(|patch| {
            let Some(blades) = &patch.blades else {
                return Vec::new();
            };
            let map = patch
                .lightmap
                .as_ref()
                .or(patch.ground_lightmap.as_ref())
                .and_then(|name| textures.get(name));
            let map = map.map(crate::grass_blades::LightMap::new);
            crate::wall_shape::on_all_cores(blades.tufts.len(), TUFTS_A_TASK, |i| {
                let uv = blades.tufts[i].lightmap_uv;
                (map.as_ref())
                    .filter(|_| !is_ground_unlit(uv))
                    .and_then(|map| map.at(uv))
                    .unwrap_or_else(|| {
                        let g = blades.ground.get(i).copied().unwrap_or([1.0; 3]);
                        0.299 * g[0] + 0.587 * g[1] + 0.114 * g[2]
                    })
            })
        })
        .collect()
}

/// The plant (an index of the flora's kinds, or `flora::NONE`) of each
/// shaped tuft of each patch, by its layer's rules
/// (`flora::Layer::choose`). A tuft's light is the light under it, ranked
/// among the tufts the layers grow on the walkmesh: 0 the darkest, 1 the
/// brightest. A tuft beside the walkmesh takes the rank its light would
/// have among them. A plant above the hip (`flora::HIP_M`) is left out
/// within its layer's `clear_m` of a path, a door or a trigger zone.
fn choose_plants(
    lights: &[Vec<f32>],
    grass: &SceneGrass,
    flora: &crate::flora::Flora,
) -> Vec<Option<Vec<u8>>> {
    let beside = |layer: u8| {
        flora
            .layers
            .get(usize::from(layer))
            .is_some_and(|l| matches!(l.ground, crate::flora::Ground::Beside { .. }))
    };
    // The ranks among the tufts on the walkmesh, in the patches' order.
    let mut on_walk = Vec::new();
    for (patch, light) in grass.patches.iter().zip(lights) {
        if let Some(blades) = &patch.blades {
            on_walk.extend(
                light
                    .iter()
                    .zip(&blades.layer)
                    .filter(|(_, layer)| !beside(**layer))
                    .map(|(l, _)| *l),
            );
        }
    }
    let (ranks, sorted) = crate::grass_blades::ranked(&on_walk);
    let rank_of = |light: f32| {
        let below = sorted.partition_point(|x| *x < light);
        below as f32 / sorted.len().saturating_sub(1).max(1) as f32
    };
    // Each walkmesh tuft's light rank, in the patches' order.
    let mut at = 0;
    let tuft_ranks: Vec<Vec<f32>> = grass
        .patches
        .iter()
        .zip(lights)
        .map(|(patch, light)| {
            let Some(blades) = &patch.blades else {
                return Vec::new();
            };
            let mut of_patch = crate::wall_shape::on_all_cores(light.len(), TUFTS_A_TASK, |i| {
                if beside(blades.layer[i]) {
                    rank_of(light[i])
                } else {
                    0.0
                }
            });
            for (rank, layer) in of_patch.iter_mut().zip(&blades.layer) {
                if !beside(*layer) {
                    *rank = ranks[at];
                    at += 1;
                }
            }
            of_patch
        })
        .collect();
    let choose_one = |patch: usize, i: usize, covered: f32| -> u8 {
        let Some(blades) = &grass.patches[patch].blades else {
            return crate::flora::NONE;
        };
        let layer_index = blades.layer[i];
        let layer = &flora.layers[usize::from(layer_index)];
        let Some(f) = blades.fields.get(i).copied() else {
            return crate::flora::NONE;
        };
        let tuft = &blades.tufts[i];
        let measures = [
            f.water,
            f.obstacle,
            f.path,
            f.up,
            tuft_ranks[patch][i],
            f.walk,
            f.gate,
            f.track,
            f.across,
            f.trunk,
        ];
        let at = Vec2::new(tuft.position[0], tuft.position[1]);
        let kind = layer.choose(&crate::flora::Place {
            green: flora.green.as_ref().map_or(0.0, |g| g.at(&measures, at)),
            measures,
            at: tuft.position,
            covered,
            barred: f.submerged || (beside(layer_index) && f.over_walk),
        });
        if kind != crate::flora::NONE
            && layer.clear_m > 0.0
            && flora.top_m(kind, tuft.size) > crate::flora::HIP_M
            && f.path.min(f.gate) < layer.clear_m
        {
            return crate::flora::NONE;
        }
        kind
    };
    let mut chosen: Vec<Option<Vec<u8>>> = grass
        .patches
        .iter()
        .enumerate()
        .map(|(patch, p)| {
            let blades = p.blades.as_ref()?;
            Some(crate::wall_shape::on_all_cores(
                blades.tufts.len(),
                TUFTS_A_TASK,
                |i| choose_one(patch, i, 0.0),
            ))
        })
        .collect();
    // A layer whose rules read `covered` is chosen again once the plants of
    // the layers taller than it are known: the tallest first.
    let mut reading: Vec<usize> = (0..flora.layers.len())
        .filter(|&layer| flora.layers[layer].reads_covered)
        .collect();
    reading.sort_by_key(|&layer| std::cmp::Reverse(flora.layers[layer].height as u32));
    for layer in reading {
        let cover = Cover::of(grass, &chosen, flora, layer);
        for (patch, p) in grass.patches.iter().enumerate() {
            let Some(blades) = &p.blades else { continue };
            let of_layer: Vec<usize> = (0..blades.tufts.len())
                .filter(|&i| usize::from(blades.layer[i]) == layer)
                .collect();
            let again = crate::wall_shape::on_all_cores(of_layer.len(), TUFTS_A_TASK, |n| {
                let i = of_layer[n];
                choose_one(patch, i, cover.at(blades.tufts[i].position))
            });
            if let Some(Some(kinds)) = chosen.get_mut(patch) {
                for (i, kind) in of_layer.into_iter().zip(again) {
                    kinds[i] = kind;
                }
            }
        }
    }
    // A test (`KJK_FLORA_LOG`): where every plant of the layers that cast
    // grows, and how many plants each layer grows.
    if std::env::var_os("KJK_FLORA_LOG").is_some() {
        let mut counts = vec![0usize; flora.layers.len()];
        for (patch, kinds) in grass.patches.iter().zip(&chosen) {
            let (Some(blades), Some(kinds)) = (&patch.blades, kinds) else {
                continue;
            };
            for (i, tuft) in blades.tufts.iter().enumerate() {
                if kinds[i] == crate::flora::NONE {
                    continue;
                }
                let layer = usize::from(blades.layer[i]);
                counts[layer] += 1;
                if flora.layers[layer].shadows {
                    let [x, y, z] = tuft.position;
                    info!(
                        "flora plant {} {} {x:.2} {y:.2} {z:.2} {:.2}",
                        flora.layers[layer].name,
                        flora.kinds[usize::from(kinds[i])].name,
                        flora.top_m(kinds[i], tuft.size)
                    );
                }
            }
        }
        for (layer, count) in flora.layers.iter().zip(counts) {
            info!("flora layer {} grows {count} plants", layer.name);
        }
    }
    if std::env::var_os("KJK_GRASS_SHOWCASE").is_some() {
        let (mut medium, mut ground) = (Vec::new(), Vec::new());
        for ((patch, kinds), light) in grass.patches.iter().zip(&chosen).zip(lights) {
            let (Some(blades), Some(kinds)) = (&patch.blades, kinds) else {
                continue;
            };
            for (i, tuft) in blades.tufts.iter().enumerate() {
                if blades.layer[i] == 0 {
                    ground.push(tuft.position);
                } else if let Some(kind) = flora.kinds.get(usize::from(kinds[i])) {
                    medium.push((tuft.position, kind.cell as u8, rank_of(light[i])));
                }
            }
        }
        crate::grass_blades::log_showcase(&grass.texture, &medium, &ground);
    }
    chosen
}

/// What drawing the flora needs apart from the entities: the shapes of
/// each group of kinds, each layer's slots, the kind chosen for every tuft,
/// and each plant's group. It is made from the textures, the grass and its
/// flora alone, so it can be made in the background (`prepare`).
pub struct PreparedFlora {
    pub groups: Vec<crate::grass_blades::Shapes>,
    pub group_of: Vec<usize>,
    pub flora_kinds: Vec<Option<Vec<u8>>>,
    pub slots: Vec<Vec<u8>>,
    /// Each group's own picture and its list of shapes, as drawn.
    pub group_images: Vec<Option<Image>>,
    pub group_bytes: Vec<Vec<u8>>,
    /// Each group's relief of its leaves (`grass_blades::Shapes::relief`).
    pub group_reliefs: Vec<Option<Image>>,
    /// Each group's maps of its leaves (`grass_blades::Shapes::maps`).
    pub group_maps: Vec<Option<Image>>,
}

/// A `PreparedFlora` that a `SceneGrass` carries. Two are equal when they
/// are the same one.
#[derive(Clone)]
pub struct Prepared(pub std::sync::Arc<PreparedFlora>);

impl std::fmt::Debug for Prepared {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Prepared({} groups)", self.0.groups.len())
    }
}

impl PartialEq for Prepared {
    fn eq(&self, other: &Prepared) -> bool {
        std::sync::Arc::ptr_eq(&self.0, &other.0)
    }
}

/// Where the plants of `grass`'s flora stand (game space, seen from above),
/// from the kinds `prepared` chose: every plant of a layer above the first,
/// the one that carpets the ground.
pub fn standing_plants(grass: &SceneGrass, prepared: &PreparedFlora) -> Vec<Vec2> {
    let mut out = Vec::new();
    for (patch, kinds) in grass.patches.iter().zip(&prepared.flora_kinds) {
        let (Some(blades), Some(kinds)) = (&patch.blades, kinds) else {
            continue;
        };
        for (i, tuft) in blades.tufts.iter().enumerate() {
            if blades.layer[i] > 0 && kinds[i] != crate::flora::NONE {
                out.push(Vec2::new(tuft.position[0], tuft.position[1]));
            }
        }
    }
    out
}

/// The shapes and the chosen kinds of `grass`'s flora, using `textures` for
/// the grass texture and the lightmaps.
pub fn prepare(
    textures: &std::collections::BTreeMap<String, asset_odyssey::texture::TextureIr>,
    grass: &SceneGrass,
) -> PreparedFlora {
    Unprepared::of(textures, grass).prepare(grass)
}

/// What `prepare` reads from an area's textures. With it, the plants can be
/// prepared while the rest of the load changes the textures.
pub struct Unprepared {
    /// The grass texture, unless it did not decode.
    art: Option<asset_odyssey::texture::TextureIr>,
    lights: Vec<Vec<f32>>,
}

impl Unprepared {
    pub fn of(
        textures: &std::collections::BTreeMap<String, asset_odyssey::texture::TextureIr>,
        grass: &SceneGrass,
    ) -> Unprepared {
        let art = textures.get(&grass.texture).cloned();
        let lights = match (&art, &grass.flora) {
            (Some(_), Some(_)) => lights_under(textures, grass),
            _ => Vec::new(),
        };
        Unprepared { art, lights }
    }

    /// The shapes and the chosen kinds of the grass this was made of.
    pub fn prepare(&self, grass: &SceneGrass) -> PreparedFlora {
        prepare_with(self, grass)
    }
}

fn prepare_with(Unprepared { art, lights }: &Unprepared, grass: &SceneGrass) -> PreparedFlora {
    let empty = PreparedFlora {
        groups: Vec::new(),
        group_of: Vec::new(),
        flora_kinds: Vec::new(),
        slots: Vec::new(),
        group_images: Vec::new(),
        group_bytes: Vec::new(),
        group_reliefs: Vec::new(),
        group_maps: Vec::new(),
    };
    // A texture that did not decode draws nothing rather than white quads.
    let Some(art) = art else {
        return empty;
    };
    // The area's flora (`flora`) draws its layers from its sheet; without
    // a file, a prototype shape may be asked for, for a test.
    let flora = grass.flora.as_ref();
    let clock = std::time::Instant::now();
    let (shapes, slots) = match flora {
        Some(flora) => match crate::grass_blades::Shapes::flora(flora, art, grass.quad_size) {
            Some(shapes) => {
                let (shapes, slots) = shapes.with_layers(flora, grass.quad_size);
                (Some(shapes), slots)
            }
            None => {
                warn!("flora: the sheet {} does not read", flora.sheet.display());
                (None, Vec::new())
            }
        },
        None => (
            crate::grass_blades::shape()
                .filter(|_| crate::grass_blades::density().is_some())
                .and_then(|shape| crate::grass_blades::Shapes::new(shape, art)),
            Vec::new(),
        ),
    };
    info!("flora timing: shapes {} ms", clock.elapsed().as_millis());
    // The flora's plants follow the ground (`flora::Layer::choose`): the
    // light under each tuft, ranked across the area, and its fields.
    let flora_kinds: Vec<Option<Vec<u8>>> = match (flora, &shapes) {
        (Some(flora), Some(_)) => choose_plants(lights, grass, flora),
        _ => Vec::new(),
    };
    info!(
        "flora timing: choose {} ms (cumulative)",
        clock.elapsed().as_millis()
    );
    // Each group of the flora's kinds (`grass_blades::Shapes::split`) is
    // drawn apart: the sheet's cards, and each kind that is a real mesh or
    // blades, with its own shapes and picture.
    let group_of: Vec<usize> = match (flora, &shapes) {
        (Some(flora), Some(shapes)) => (0..flora.kinds.len())
            .map(|plant| shapes.group_of(plant as u8))
            .collect(),
        _ => Vec::new(),
    };
    let groups: Vec<crate::grass_blades::Shapes> =
        shapes.map_or_else(Vec::new, |shapes| shapes.split());
    let group_images = groups
        .iter()
        .map(|shapes| shapes.art.as_ref().map(scene::image))
        .collect();
    let group_bytes = groups.iter().map(|shapes| shapes.bytes()).collect();
    let group_reliefs = groups
        .iter()
        .map(|shapes| shapes.relief.as_ref().map(scene::image))
        .collect();
    let group_maps = groups
        .iter()
        .map(|shapes| shapes.maps.as_ref().map(scene::image))
        .collect();
    info!(
        "flora timing: pictures and lists {} ms (cumulative)",
        clock.elapsed().as_millis()
    );
    PreparedFlora {
        groups,
        group_of,
        flora_kinds,
        slots,
        group_images,
        group_bytes,
        group_reliefs,
        group_maps,
    }
}
