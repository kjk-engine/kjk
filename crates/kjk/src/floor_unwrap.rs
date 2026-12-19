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
//! floor keeps its lightmap. The files go to `<out>/rooms/<room>.glb`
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
    gap_m: f32,
    out: &Path,
) -> ExitCode {
    match unwrap(discovery, game, module, textures, gap_m, out) {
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
    gap_m: f32,
    out: &Path,
) -> Result<(), String> {
    if textures.is_empty() {
        return Err("give the floor textures with --textures, for example dxn_grs6,dxn_dirt2".into());
    }
    let textures: Vec<String> = textures.iter().map(|t| t.to_ascii_lowercase()).collect();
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
        let Some(unwrapped) = unwrap_room(&ir, &name, &textures, gap_m) else {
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

/// The room `ir`'s floors with a lightmap from above, or `None` when it has
/// no mesh drawn with `textures` and no lightmap.
fn unwrap_room(ir: &ModelIr, room: &str, textures: &[String], gap_m: f32) -> Option<Unwrapped> {
    let floors: Vec<FloorMesh> = (ir.meshes.iter().enumerate())
        .filter(|(_, mesh)| is_floor(mesh, textures))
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
    let boxes: Vec<[f32; 4]> = (floors.iter())
        .map(|(i, positions, _)| used_box(&ir.meshes[*i].indices, positions))
        .collect();
    let sizes: Vec<[f32; 2]> = boxes.iter().map(|b| [b[2] - b[0], b[3] - b[1]]).collect();
    let (corners, side) = shelf_pack(&sizes, gap_m);
    let mut glb = Vec::new();
    let mut listed = Vec::new();
    let (mut triangles, mut steep) = (0, 0);
    for (((i, positions, normals), b), corner) in floors.iter().zip(&boxes).zip(&corners) {
        let mesh = &ir.meshes[*i];
        let texture = mesh.texture.as_deref().unwrap_or("");
        let node = ir.nodes.get(mesh.node).map_or("", |node| node.name.as_str());
        let uv2: Vec<[f32; 2]> = (positions.iter())
            .map(|p| [(p[0] - b[0] + corner[0]) / side, (p[1] - b[1] + corner[1]) / side])
            .collect();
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
        glb.push(GlbMesh {
            name: format!("kjk:{i:03}:{node}_gr"),
            material: model_glb::material_name(Some(texture), Some(&lightmap)),
            extras: json!({"kjk_add": true, "template": i}),
            positions: positions.clone(),
            normals: normals.clone(),
            uv1: mesh.uv1.clone(),
            uv2,
            indices: mesh.indices.clone(),
            rise_m: Vec::new(),
        });
        listed.push(json!({
            "kjk_index": i,
            "node": node,
            "texture": texture,
            "triangles": mesh.indices.len() / 3,
            "steep_triangles": its_steep,
            "box_m": b,
        }));
    }
    let report = json!({"room": room, "lightmap": lightmap, "side_m": side, "meshes": listed});
    Some(Unwrapped {
        glb: model_glb::write_glb(&glb, json!({"room": room, "generator": GENERATOR})),
        report,
        lightmap,
        side_m: side,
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

    #[test]
    fn a_floor_is_hidden_and_copied_with_a_lightmap_from_above() {
        let ir = ModelIr {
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
        let done = unwrap_room(&ir, "room", &["dxn_grs6".into()], 1.0).unwrap();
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
