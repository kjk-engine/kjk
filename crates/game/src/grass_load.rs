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
    ir: &asset_odyssey::model::ModelIr,
    drawn: &[asset_odyssey::model::MeshIr],
    origin: [f32; 3],
    tufts: &[Tuft],
) -> Vec<[f32; 3]> {
    let own: Vec<Option<[f32; 3]>> = under_tufts(ir, drawn, origin, tufts)
        .into_iter()
        .map(|under| {
            under.and_then(|under| {
                let mesh = &drawn[under.mesh];
                mesh.lightmap.is_none().then_some(mesh.self_illum)
            })
        })
        .collect();
    let over: Vec<usize> = (0..tufts.len()).filter(|&i| own[i].is_some()).collect();
    (0..tufts.len())
        .map(|i| {
            own[i].unwrap_or_else(|| {
                let at = Vec3::from_array(tufts[i].position);
                over.iter()
                    .min_by(|&&a, &&b| {
                        let da = at.distance_squared(Vec3::from_array(tufts[a].position));
                        let db = at.distance_squared(Vec3::from_array(tufts[b].position));
                        da.total_cmp(&db)
                    })
                    .and_then(|&nearest| own[nearest])
                    .unwrap_or([1.0; 3])
            })
        })
        .collect()
}

/// The texture of the mesh drawn under each tuft (among `drawn`, meshes of
/// `ir`'s nodes) and the tuft's place on it, for the flora's pieces that
/// take the floor's colour (`flora::Kind::floor`). None over no mesh.
pub fn ground_texture(
    ir: &asset_odyssey::model::ModelIr,
    drawn: &[asset_odyssey::model::MeshIr],
    origin: [f32; 3],
    tufts: &[Tuft],
) -> Vec<Option<(String, [f32; 2])>> {
    under_tufts(ir, drawn, origin, tufts)
        .into_iter()
        .map(|under| {
            let under = under?;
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
) -> Option<(String, Vec<[f32; 2]>)> {
    let under = under_tufts(ir, drawn, origin, tufts);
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
    let found = lightmap_under(drawn, tufts, &under, is_new)
        .or_else(|| lightmap_under(drawn, tufts, &under, is_any));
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
    let lightmap_of = |under: &Under| {
        let mesh = &drawn[under.mesh];
        takes(mesh)
            .then(|| mesh.lightmap.as_deref().map(str::to_ascii_lowercase))
            .flatten()
    };
    let mut counts: std::collections::BTreeMap<String, usize> = Default::default();
    for under in under.iter().flatten() {
        if let Some(lightmap) = lightmap_of(under) {
            *counts.entry(lightmap).or_default() += 1;
        }
    }
    let name = counts
        .into_iter()
        .max_by(|a, b| a.1.cmp(&b.1).then_with(|| b.0.cmp(&a.0)))?
        .0;
    let places: Vec<Option<[f32; 2]>> = under
        .iter()
        .map(|under| {
            let under = under.as_ref()?;
            let mesh = &drawn[under.mesh];
            if mesh.lightmap.is_none() {
                return Some(GROUND_UNLIT);
            }
            if lightmap_of(under).as_deref() != Some(name.as_str()) {
                return None;
            }
            let [a, b, c] = under
                .corners
                .map(|i| Vec2::from_array(mesh.uv2[i as usize]));
            Some((a + (b - a) * under.u + (c - a) * under.v).to_array())
        })
        .collect();
    let known: Vec<(Vec2, [f32; 2])> = (tufts.iter().zip(&places))
        .filter_map(|(tuft, place)| {
            Some((Vec2::new(tuft.position[0], tuft.position[1]), (*place)?))
        })
        .collect();
    let places = crate::wall_shape::on_all_cores(tufts.len(), TUFTS_A_TASK, |i| {
        let tuft = &tufts[i];
        places[i].unwrap_or_else(|| {
            let at = Vec2::new(tuft.position[0], tuft.position[1]);
            (known.iter())
                .min_by(|x, y| {
                    x.0.distance_squared(at)
                        .total_cmp(&y.0.distance_squared(at))
                })
                .map_or([0.0; 2], |nearest| nearest.1)
        })
    });
    Some((name, places))
}

/// The triangle of `meshes` drawn under a tuft: its mesh, its corners, and
/// the tuft's place on it.
struct Under {
    mesh: usize,
    corners: [u32; 3],
    u: f32,
    v: f32,
}

/// For each tuft, the triangle of `meshes` (meshes of `ir`'s nodes) whose
/// height under or over the tuft is the nearest, within `GROUND_REACH_M`.
fn under_tufts(
    ir: &asset_odyssey::model::ModelIr,
    meshes: &[asset_odyssey::model::MeshIr],
    origin: [f32; 3],
    tufts: &[Tuft],
) -> Vec<Option<Under>> {
    const CELL_M: f32 = 2.0;
    const GROUND_REACH_M: f32 = 1.0;
    let rest = crate::scene::node_rest_transforms(&ir.nodes);
    let shift = Vec3::from_array(origin);
    let cell = |p: Vec2| ((p.x / CELL_M).floor() as i32, (p.y / CELL_M).floor() as i32);
    let mut triangles: Vec<([Vec3; 3], usize, [u32; 3])> = Vec::new();
    let mut grid: std::collections::HashMap<(i32, i32), Vec<u32>> = Default::default();
    for (number, mesh) in meshes.iter().enumerate() {
        if mesh.skinned || mesh.positions.is_empty() {
            continue;
        }
        let place = rest.get(mesh.node).copied().unwrap_or(Mat4::IDENTITY);
        for corners in mesh.indices.as_chunks::<3>().0 {
            let Some(points) = corners
                .iter()
                .map(|&i| mesh.positions.get(i as usize).copied())
                .collect::<Option<Vec<_>>>()
            else {
                continue;
            };
            let points: [Vec3; 3] = std::array::from_fn(|k| {
                place.transform_point3(Vec3::from_array(points[k])) + shift
            });
            let low = points[0]
                .truncate()
                .min(points[1].truncate())
                .min(points[2].truncate());
            let high = points[0]
                .truncate()
                .max(points[1].truncate())
                .max(points[2].truncate());
            let (lx, ly) = cell(low);
            let (hx, hy) = cell(high);
            if (hx - lx) * (hy - ly) > 4096 {
                continue;
            }
            let index = triangles.len() as u32;
            triangles.push((points, number, *corners));
            for x in lx..=hx {
                for y in ly..=hy {
                    grid.entry((x, y)).or_default().push(index);
                }
            }
        }
    }
    crate::wall_shape::on_all_cores(tufts.len(), TUFTS_A_TASK, |i| {
        let tuft = &tufts[i];
        let at = Vec3::from_array(tuft.position);
        let mut best: Option<(f32, Under)> = None;
        for &index in grid.get(&cell(at.truncate())).into_iter().flatten() {
            let ([a, b, c], mesh, corners) = triangles[index as usize];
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

/// The plant (an index of the flora's kinds, or `flora::NONE`) of each
/// shaped tuft of each patch, by its layer's rules
/// (`flora::Layer::choose`). A tuft's light is the light under it, ranked
/// among the tufts the layers grow on the walkmesh: 0 the darkest, 1 the
/// brightest. A tuft beside the walkmesh takes the rank its light would
/// have among them. A plant above the hip (`flora::HIP_M`) is left out
/// within its layer's `clear_m` of a path, a door or a trigger zone.
fn choose_plants(
    textures: &std::collections::BTreeMap<String, asset_odyssey::texture::TextureIr>,
    grass: &SceneGrass,
    flora: &crate::flora::Flora,
) -> Vec<Option<Vec<u8>>> {
    let beside = |layer: u8| {
        flora
            .layers
            .get(usize::from(layer))
            .is_some_and(|l| matches!(l.ground, crate::flora::Ground::Beside { .. }))
    };
    let lights: Vec<Vec<f32>> = grass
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
        .collect();
    // The ranks among the tufts on the walkmesh, in the patches' order.
    let mut on_walk = Vec::new();
    for (patch, light) in grass.patches.iter().zip(&lights) {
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
        .zip(&lights)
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
        for ((patch, kinds), light) in grass.patches.iter().zip(&chosen).zip(&lights) {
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
    let Some(art) = textures.get(&grass.texture) else {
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
        (Some(flora), Some(_)) => choose_plants(textures, grass, flora),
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
