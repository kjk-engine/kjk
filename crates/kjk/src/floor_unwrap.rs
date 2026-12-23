//! `kjk unwrap-floors <module> --textures <names> --out <mod folder>`: gives
//! the floors of a module's rooms that KOTOR drew with no lightmap a new
//! lightmap, so that `kjk detail-bake` can light them. Natural floors, such
//! as Dxun's mud and grass, often have none: the game lights them by their
//! self-illumination alone, and a bake leaves them as they were.
//!
//! In each room, every mesh drawn with one of the textures and with no
//! lightmap is hidden (its replacement has no triangles), and a copy of it
//! is added (`kjk_add`, with the hidden mesh as its template) that draws
//! with a new lightmap, `<room>_gr`. The copy's lightmap coordinates are
//! the mesh seen from above. Each mesh gets its own rectangle of the
//! lightmap, so that meshes over one another share no texel, at one scale
//! for the whole room. A projection from above does not change when the
//! floor's shape moves by a few centimetres, so a later reshaping of the
//! floor keeps its lightmap.
//!
//! A mesh drawn with one of the `--sides` textures, such as a crate or a
//! wall, is laid out from the side its faces look to instead
//! (`side_charts`). Seen from above, its upright faces would cover no
//! texel. Each group of joined triangles that face mostly one of the six
//! ways gets its own rectangle, seen along that way. The files go to `<out>/rooms/<room>.glb`
//! (`kjk_game::replacement`), each with `<room>.unwrap.json` beside it.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use asset_odyssey::model::{IDENTITY, MeshIr, ModelIr};
use asset_odyssey::module::ModuleIr;
use kjk_game::model_glb::{self, GlbMesh};
use kjk_game::modules::ResolverSource;
use kjk_game::viewer;
use serde_json::{Value, json};
use vfs::resolver::{Resolver, TextureQuality};
use vfs::{DirIndex, Discovery, Game};

/// The name in the files' `generator`, so that a later run knows the files
/// it may write over.
const GENERATOR: &str = "kjk unwrap-floors";
/// A triangle is steep when its normal is less than this far up. A steep
/// triangle seen from above covers few texels, so its light is coarse.
const STEEP_UP: f32 = 0.5;

pub fn run(
    discovery: &Discovery,
    game: &str,
    module: &str,
    textures: &[String],
    sides: &[String],
    gap_m: f32,
    out: &Path,
) -> ExitCode {
    match unwrap(discovery, game, module, textures, sides, gap_m, out) {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("unwrap-floors: {why}");
            ExitCode::FAILURE
        }
    }
}

fn unwrap(
    discovery: &Discovery,
    game: &str,
    module: &str,
    textures: &[String],
    sides: &[String],
    gap_m: f32,
    out: &Path,
) -> Result<(), String> {
    if textures.is_empty() && sides.is_empty() {
        return Err("give the floor textures with --textures, for example dxn_grs6,dxn_dirt2".into());
    }
    let textures: Vec<String> = textures.iter().map(|t| t.to_ascii_lowercase()).collect();
    let sides: Vec<String> = sides.iter().map(|t| t.to_ascii_lowercase()).collect();
    let game = Game::from_key(game)
        .filter(|game| *game != Game::JediAcademy)
        .ok_or("use k1 or tsl")?;
    let install = discovery
        .get(game)
        .ok_or_else(|| format!("{}: not found (set {})", game.key(), game.env_var()))?;
    let index = DirIndex::of_install(install).map_err(|e| e.to_string())?;
    let resolver = Resolver::open(game, &index, Some(module), TextureQuality::High)
        .map_err(|e| e.to_string())?;
    let built = ModuleIr::build(module, &ResolverSource(&resolver))
        .map_err(|e| format!("{module}: {e:?}"))?;
    let rooms_out = out.join("rooms");
    let mut written = 0;
    for room in built.areas.iter().flat_map(|area| area.rooms.iter()) {
        let name = room.model.to_ascii_lowercase();
        let (ir, _) = viewer::room_for_export(&resolver, &room.model)?;
        let Some(ir) = ir else {
            continue;
        };
        let Some(unwrapped) = unwrap_room(&ir, &name, &textures, &sides, gap_m) else {
            continue;
        };
        let path = rooms_out.join(format!("{name}.glb"));
        refuse_foreign(&path)?;
        write(&path, &unwrapped.glb)?;
        let report_path = rooms_out.join(format!("{name}.unwrap.json"));
        let report = serde_json::to_vec_pretty(&unwrapped.report).map_err(|e| e.to_string())?;
        write(&report_path, &report)?;
        outln!(
            "{name}: lightmap {}, {:.0} m to a side, {} meshes, {} triangles, {} of them steep",
            unwrapped.lightmap,
            unwrapped.side_m,
            unwrapped.meshes,
            unwrapped.triangles,
            unwrapped.steep,
        );
        if let Some(side_m) = unwrapped.report["side_lightmap_m"].as_f64() {
            outln!("{name}: lightmap {name}_sd for the meshes laid out from the sides, {side_m:.0} m to a side");
        }
        written += 1;
    }
    outln!("{written} rooms written to {}", rooms_out.display());
    Ok(())
}

/// One room's replacement file and what it holds.
struct Unwrapped {
    glb: Vec<u8>,
    report: Value,
    lightmap: String,
    side_m: f32,
    meshes: usize,
    triangles: usize,
    steep: usize,
}

/// A floor mesh by its index in the room, with its corners and normals in
/// the world.
type FloorMesh = (usize, Vec<[f32; 3]>, Vec<[f32; 3]>);

/// The room `ir`'s floors with a lightmap from above, and its meshes drawn
/// with `sides` with a lightmap from the sides (`side_charts`), or `None`
/// when it has no such mesh with no lightmap.
fn unwrap_room(ir: &ModelIr, room: &str, textures: &[String], sides: &[String], gap_m: f32) -> Option<Unwrapped> {
    let floors: Vec<FloorMesh> = (ir.meshes.iter().enumerate())
        .filter(|(_, mesh)| is_floor(mesh, textures) || is_floor(mesh, sides))
        .map(|(i, mesh)| {
            let world = ir.nodes.get(mesh.node).map_or(IDENTITY, |node| node.world);
            let positions = (mesh.positions.iter()).map(|p| model_glb::transform_point(&world, *p)).collect();
            let normals = (mesh.normals.iter()).map(|d| model_glb::transform_dir(&world, *d)).collect();
            (i, positions, normals)
        })
        .collect();
    if floors.is_empty() {
        return None;
    }
    let lightmap = format!("{room}_gr");
    // A mesh laid out from the sides gets its charts, packed together into
    // one block, which the room's packing places as one rectangle.
    let charted: Vec<Option<Charted>> = (floors.iter())
        .map(|(i, positions, normals)| {
            is_floor(&ir.meshes[*i], sides).then(|| side_charts(&ir.meshes[*i], positions, normals))
        })
        .collect();
    let boxes: Vec<[f32; 4]> = (floors.iter().zip(&charted))
        .map(|((i, positions, _), charted)| match charted {
            Some(charted) => [0.0, 0.0, charted.side, charted.side],
            None => used_box(&ir.meshes[*i].indices, positions),
        })
        .collect();
    // The floors share the lightmap `<room>_gr`, and the meshes laid out
    // from the sides share a second one, `<room>_sd`, so that the floors'
    // texels stay as fine as without them. A lightmap has at most 2048
    // texels to a side, and the Dune Sea's town wall and crates would have
    // made the sand's texels half as large again.
    let sizes: Vec<[f32; 2]> = boxes.iter().map(|b| [b[2] - b[0], b[3] - b[1]]).collect();
    let mut corners = vec![[0.0; 2]; floors.len()];
    let mut sides_m = [0.0f32; 2];
    for (group, sided) in [false, true].into_iter().enumerate() {
        let members: Vec<usize> = (0..floors.len()).filter(|&k| charted[k].is_some() == sided).collect();
        if members.is_empty() {
            continue;
        }
        let its_sizes: Vec<[f32; 2]> = members.iter().map(|&k| sizes[k]).collect();
        let (its_corners, its_side) = shelf_pack(&its_sizes, gap_m);
        for (&k, corner) in members.iter().zip(its_corners) {
            corners[k] = corner;
        }
        sides_m[group] = its_side;
    }
    let side_lightmap = format!("{room}_sd");
    let mut glb = Vec::new();
    let mut listed = Vec::new();
    let (mut triangles, mut steep) = (0, 0);
    for ((((i, positions, normals), b), corner), charted) in floors.iter().zip(&boxes).zip(&corners).zip(&charted) {
        let mesh = &ir.meshes[*i];
        let texture = mesh.texture.as_deref().unwrap_or("");
        let node = ir.nodes.get(mesh.node).map_or("", |node| node.name.as_str());
        let its_steep = steep_triangles(&mesh.indices, positions);
        triangles += mesh.indices.len() / 3;
        steep += its_steep;
        // The room's own mesh, with no triangles, so that only the copy draws.
        glb.push(GlbMesh {
            name: format!("kjk:{i:03}:{node}"),
            material: model_glb::material_name(Some(texture), None),
            extras: json!({"kjk_index": i}),
            positions: positions.clone(),
            normals: normals.clone(),
            uv1: mesh.uv1.clone(),
            uv2: Vec::new(),
            indices: Vec::new(),
            rise_m: Vec::new(),
        });
        let side = sides_m[usize::from(charted.is_some())];
        let its_lightmap = if charted.is_some() { &side_lightmap } else { &lightmap };
        let (copy_positions, copy_normals, copy_uv1, uv2, copy_indices) = match charted {
            Some(charted) => (
                charted.positions.clone(),
                charted.normals.clone(),
                charted.uv1.clone(),
                (charted.uv.iter())
                    .map(|uv| [(uv[0] + corner[0]) / side, (uv[1] + corner[1]) / side])
                    .collect(),
                charted.indices.clone(),
            ),
            None => (
                positions.clone(),
                normals.clone(),
                mesh.uv1.clone(),
                (positions.iter())
                    .map(|p| [(p[0] - b[0] + corner[0]) / side, (p[1] - b[1] + corner[1]) / side])
                    .collect(),
                mesh.indices.clone(),
            ),
        };
        glb.push(GlbMesh {
            name: format!("kjk:{i:03}:{node}_gr"),
            material: model_glb::material_name(Some(texture), Some(its_lightmap)),
            extras: json!({"kjk_add": true, "template": i}),
            positions: copy_positions,
            normals: copy_normals,
            uv1: copy_uv1,
            uv2,
            indices: copy_indices,
            rise_m: Vec::new(),
        });
        listed.push(json!({
            "kjk_index": i,
            "node": node,
            "texture": texture,
            "triangles": mesh.indices.len() / 3,
            "steep_triangles": its_steep,
            "box_m": b,
            "charts": charted.as_ref().map(|charted| charted.charts),
            "lightmap": its_lightmap,
        }));
    }
    let report = json!({
        "room": room,
        "lightmap": lightmap,
        "side_m": sides_m[0],
        "side_lightmap": (sides_m[1] > 0.0).then_some(&side_lightmap),
        "side_lightmap_m": (sides_m[1] > 0.0).then_some(sides_m[1]),
        "meshes": listed,
    });
    Some(Unwrapped {
        glb: model_glb::write_glb(&glb, json!({"room": room, "generator": GENERATOR})),
        report,
        lightmap,
        side_m: sides_m[0],
        meshes: floors.len(),
        triangles,
        steep,
    })
}

/// A mesh drawn with one of `textures`, with no lightmap and some
/// triangles, that a replacement may stand in for.
fn is_floor(mesh: &MeshIr, textures: &[String]) -> bool {
    let texture = mesh.texture.as_deref().map(str::to_ascii_lowercase);
    texture.is_some_and(|t| textures.contains(&t))
        && mesh.lightmap.is_none()
        && !mesh.indices.is_empty()
        && mesh.skin.is_none()
        && mesh.dangly.is_none()
        && !mesh.referenced
}

/// The box from above (x and y, least then most) of the corners that the
/// triangles use.
fn used_box(indices: &[u32], positions: &[[f32; 3]]) -> [f32; 4] {
    let mut b = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
    for &i in indices {
        let p = positions[i as usize];
        b = [b[0].min(p[0]), b[1].min(p[1]), b[2].max(p[0]), b[3].max(p[1])];
    }
    b
}

/// How many triangles face less than `STEEP_UP` upward.
fn steep_triangles(indices: &[u32], positions: &[[f32; 3]]) -> usize {
    (indices.as_chunks::<3>().0.iter())
        .filter(|tri| {
            let [a, b, c] = [0, 1, 2].map(|k| bevy::math::Vec3::from_array(positions[tri[k] as usize]));
            let normal = (b - a).cross(c - a);
            let length = normal.length();
            length > 0.0 && normal.z.abs() / length < STEEP_UP
        })
        .count()
}

/// The metres between two charts of one mesh laid out from the sides: two
/// texels of a lightmap whose texel covers about 0.2 m, so that the bake's
/// filling of the edges does not reach the next chart.
const CHART_GAP_M: f32 = 0.5;

/// A mesh laid out from the sides: its corners, each chart's corners copied
/// so that no corner is shared by two charts, each corner's place on the
/// charts' block in metres, and the block's side.
struct Charted {
    positions: Vec<[f32; 3]>,
    normals: Vec<[f32; 3]>,
    uv1: Vec<[f32; 2]>,
    uv: Vec<[f32; 2]>,
    indices: Vec<u32>,
    side: f32,
    charts: usize,
}

/// Lays out the mesh `mesh`, with its corners and normals in the world, from
/// the sides. Each triangle faces mostly one of the six ways along the
/// axes. Triangles that face the same way and share a corner's place belong
/// to one chart, seen along that way. A crate's six faces become six charts,
/// and so do the faces of each crate in a pile. The charts are packed into
/// one square block.
fn side_charts(mesh: &MeshIr, positions: &[[f32; 3]], normals: &[[f32; 3]]) -> Charted {
    use bevy::math::Vec3;
    let triangles: Vec<[u32; 3]> = (mesh.indices.as_chunks::<3>().0.iter())
        .filter(|tri| tri.iter().all(|&k| (k as usize) < positions.len()))
        .copied()
        .collect();
    let way = |tri: &[u32; 3]| {
        let [a, b, c] = tri.map(|k| Vec3::from_array(positions[k as usize]));
        let n = (b - a).cross(c - a);
        let axis = (0..3).max_by(|&x, &y| n[x].abs().total_cmp(&n[y].abs())).unwrap_or(2);
        axis * 2 + usize::from(n[axis] < 0.0)
    };
    let ways: Vec<usize> = triangles.iter().map(way).collect();
    // Joins the triangles of one way that share a corner's place, a
    // millimetre apart at most.
    let key = |k: u32| positions[k as usize].map(|v| (v * 1000.0).round() as i64);
    let mut parent: Vec<usize> = (0..triangles.len()).collect();
    fn root(parent: &mut [usize], mut t: usize) -> usize {
        while parent[t] != t {
            parent[t] = parent[parent[t]];
            t = parent[t];
        }
        t
    }
    let mut first = std::collections::HashMap::new();
    for (t, tri) in triangles.iter().enumerate() {
        for &k in tri {
            let other = *first.entry((key(k), ways[t])).or_insert(t);
            let (a, b) = (root(&mut parent, t), root(&mut parent, other));
            parent[a] = b;
        }
    }
    let mut charts: std::collections::BTreeMap<usize, Vec<usize>> = Default::default();
    for t in 0..triangles.len() {
        let r = root(&mut parent, t);
        charts.entry(r).or_default().push(t);
    }
    // Each chart's corners, seen along its way, from its box's corner.
    let mut out = Charted {
        positions: Vec::new(),
        normals: Vec::new(),
        uv1: Vec::new(),
        uv: Vec::new(),
        indices: Vec::new(),
        side: 0.0,
        charts: charts.len(),
    };
    let mut sizes = Vec::new();
    let mut starts = Vec::new();
    for tris in charts.values() {
        let axis = ways[tris[0]] / 2;
        let (u, v) = match axis {
            0 => (1, 2),
            1 => (0, 2),
            _ => (0, 1),
        };
        let start = out.positions.len();
        let mut copied = std::collections::HashMap::new();
        for &t in tris {
            for &k in &triangles[t] {
                let at = *copied.entry(k).or_insert_with(|| {
                    let p = positions[k as usize];
                    out.positions.push(p);
                    out.normals.push(normals.get(k as usize).copied().unwrap_or([0.0, 0.0, 1.0]));
                    out.uv1.extend(mesh.uv1.get(k as usize).copied());
                    out.uv.push([p[u], p[v]]);
                    out.positions.len() - 1
                });
                out.indices.push(at as u32);
            }
        }
        let placed = &mut out.uv[start..];
        let least = placed.iter().fold([f32::MAX; 2], |m, p| [m[0].min(p[0]), m[1].min(p[1])]);
        let most = placed.iter().fold([f32::MIN; 2], |m, p| [m[0].max(p[0]), m[1].max(p[1])]);
        for p in placed.iter_mut() {
            *p = [p[0] - least[0], p[1] - least[1]];
        }
        sizes.push([most[0] - least[0], most[1] - least[1]]);
        starts.push(start);
    }
    if out.uv1.len() != out.positions.len() {
        out.uv1.clear();
    }
    let (corners, side) = shelf_pack(&sizes, CHART_GAP_M);
    let ends: Vec<usize> = starts.iter().skip(1).copied().chain([out.positions.len()]).collect();
    for ((start, end), corner) in starts.iter().zip(&ends).zip(&corners) {
        for p in &mut out.uv[*start..*end] {
            *p = [p[0] + corner[0], p[1] + corner[1]];
        }
    }
    out.side = side;
    out
}

/// Places rectangles (width and height in metres) on rows, the tallest
/// first, with `gap_m` around each, in a square about as wide as their
/// area asks. Gives each rectangle's corner and the square's side.
pub(crate) fn shelf_pack(sizes: &[[f32; 2]], gap_m: f32) -> (Vec<[f32; 2]>, f32) {
    let area: f32 = sizes.iter().map(|[w, h]| (w + gap_m) * (h + gap_m)).sum();
    let widest = sizes.iter().map(|[w, _]| *w).fold(0.0, f32::max);
    let width = (widest + gap_m).max(area.sqrt());
    let mut order: Vec<usize> = (0..sizes.len()).collect();
    order.sort_by(|&a, &b| sizes[b][1].total_cmp(&sizes[a][1]));
    let mut corners = vec![[0.0; 2]; sizes.len()];
    let (mut x, mut y, mut row) = (gap_m, gap_m, 0.0f32);
    for i in order {
        let [w, h] = sizes[i];
        if x + w + gap_m > width && x > gap_m {
            x = gap_m;
            y += row + gap_m;
            row = 0.0;
        }
        corners[i] = [x, y];
        x += w + gap_m;
        row = row.max(h);
    }
    (corners, width.max(y + row + gap_m))
}

/// Refuses to write over a room file that this command did not write, such
/// as a remodelled room.
fn refuse_foreign(path: &Path) -> Result<(), String> {
    let Ok(bytes) = std::fs::read(path) else {
        return Ok(());
    };
    let ours = model_glb::asset_extras(&bytes)
        .is_some_and(|extras| extras["generator"].as_str() == Some(GENERATOR));
    if ours {
        Ok(())
    } else {
        Err(format!("{} exists and was not written by {GENERATOR}, so it is left as it is", path.display()))
    }
}

pub(crate) fn write(path: &PathBuf, bytes: &[u8]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    std::fs::write(path, bytes).map_err(|e| format!("{}: {e}", path.display()))
}

/// A mesh of one triangle with `texture`, for the checks.
#[cfg(any(test, feature = "probes"))]
fn mesh(texture: &str) -> MeshIr {
    MeshIr {
        node: 0,
        positions: vec![[0.0, 0.0, 0.0], [4.0, 0.0, 0.0], [0.0, 2.0, 1.0]],
        normals: vec![[0.0, 0.0, 1.0]; 3],
        uv1: vec![[0.0; 2]; 3],
        uv2: Vec::new(),
        indices: vec![0, 1, 2],
        texture: Some(texture.into()),
        lightmap: None,
        transparency_hint: 0,
        skinned: false,
        shadow: false,
        self_illum: [0.0; 3],
        alpha: 1.0,
        ambient: [1.0; 3],
        diffuse: [1.0; 3],
        uv_scroll: None,
        dangly: None,
        referenced: false,
        skin: None,
    }
}

/// The checks of the side layout (`kjk::probes::side_charts`), on a box of
/// 2 by 1 by 1 m made here, 8 corners shared by its 12 triangles: it is
/// laid out as 6 charts, one for each face, with each face's 4 corners
/// copied (24 corners, 36 indices), and no two faces' rectangles overlap
/// or leave the block.
#[cfg(feature = "probes")]
pub fn side_chart_probes() -> sim::probe::Checks {
    let positions: Vec<[f32; 3]> = (0..8)
        .map(|c| [2.0 * (c & 1) as f32, ((c >> 1) & 1) as f32, ((c >> 2) & 1) as f32])
        .collect();
    let faces: [[u32; 4]; 6] = [[0, 2, 6, 4], [1, 5, 7, 3], [0, 4, 5, 1], [2, 3, 7, 6], [0, 1, 3, 2], [4, 6, 7, 5]];
    let indices: Vec<u32> = faces.iter().flat_map(|[a, b, c, d]| [*a, *b, *c, *a, *c, *d]).collect();
    let mut cube = mesh("crate");
    cube.positions = positions.clone();
    cube.normals = vec![[0.0, 0.0, 1.0]; 8];
    cube.uv1 = vec![[0.0; 2]; 8];
    cube.indices = indices;
    let charted = side_charts(&cube, &positions, &cube.normals);
    let counts = (charted.charts, charted.positions.len(), charted.uv1.len(), charted.indices.len());
    let counted = if counts == (6, 24, 24, 36) {
        Ok("6 charts, 24 corners, 36 indices".to_string())
    } else {
        Err(format!("charts, corners, uv1 and indices are {counts:?}, not (6, 24, 24, 36)"))
    };
    let mut rects: Vec<[f32; 4]> = Vec::new();
    let mut apart = Ok(format!("6 faces apart on a block of {:.2} m", charted.side));
    for face in charted.indices.chunks(6) {
        let uv: Vec<[f32; 2]> = face.iter().map(|&k| charted.uv[k as usize]).collect();
        let least = uv.iter().fold([f32::MAX; 2], |m, p| [m[0].min(p[0]), m[1].min(p[1])]);
        let most = uv.iter().fold([f32::MIN; 2], |m, p| [m[0].max(p[0]), m[1].max(p[1])]);
        if most[0] > charted.side + 1e-4 || most[1] > charted.side + 1e-4 {
            apart = Err(format!("{least:?}..{most:?} leaves the block of {}", charted.side));
        }
        for r in &rects {
            let clear = most[0] <= r[0] + 1e-4 || r[2] <= least[0] + 1e-4 || most[1] <= r[1] + 1e-4 || r[3] <= least[1] + 1e-4;
            if !clear {
                apart = Err(format!("{least:?}..{most:?} overlaps {r:?}"));
            }
        }
        rects.push([least[0], least[1], most[0], most[1]]);
    }
    vec![("a box has a chart for each face", counted), ("the faces' charts do not overlap", apart)]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packed_rectangles_do_not_overlap_and_fit_the_square() {
        let sizes = [[10.0, 4.0], [3.0, 8.0], [6.0, 6.0], [1.0, 1.0]];
        let (corners, side) = shelf_pack(&sizes, 1.0);
        for (i, (a, sa)) in corners.iter().zip(&sizes).enumerate() {
            assert!(a[0] + sa[0] <= side && a[1] + sa[1] <= side);
            for (b, sb) in corners.iter().zip(&sizes).skip(i + 1) {
                let apart = a[0] + sa[0] + 1.0 <= b[0] + 1e-4
                    || b[0] + sb[0] + 1.0 <= a[0] + 1e-4
                    || a[1] + sa[1] + 1.0 <= b[1] + 1e-4
                    || b[1] + sb[1] + 1.0 <= a[1] + 1e-4;
                assert!(apart, "{a:?} {sa:?} and {b:?} {sb:?} are closer than the gap");
            }
        }
    }

    #[test]
    fn a_floor_is_hidden_and_copied_with_a_lightmap_from_above() {
        let ir = ModelIr {
            id: 0,
            name: "room".into(),
            supermodel: None,
            nodes: Vec::new(),
            meshes: vec![mesh("dxn_rock"), mesh("DXN_GRS6")],
            lights: Vec::new(),
            emitters: Vec::new(),
            animations: Vec::new(),
            animation_scale: 1.0,
            affected_by_fog: false,
            refusals: Vec::new(),
            folded: Vec::new(),
        };
        let done = unwrap_room(&ir, "room", &["dxn_grs6".into()], &[], 1.0).unwrap();
        let meshes = model_glb::read_glb(&done.glb).unwrap();
        assert_eq!(meshes.len(), 2);
        assert_eq!(meshes[0].extras["kjk_index"], 1);
        assert!(meshes[0].indices.is_empty());
        assert_eq!(meshes[1].material, "DXN_GRS6|room_gr");
        assert_eq!(meshes[1].extras["template"], 1);
        let side = done.side_m;
        assert_eq!(meshes[1].uv2[0], [1.0 / side, 1.0 / side]);
        assert_eq!(meshes[1].uv2[1], [5.0 / side, 1.0 / side]);
        assert_eq!(meshes[1].uv2[2], [1.0 / side, 3.0 / side]);
        assert_eq!(done.steep, 0);
        let extras = model_glb::asset_extras(&done.glb).unwrap();
        assert_eq!(extras["generator"], GENERATOR);
    }
}
