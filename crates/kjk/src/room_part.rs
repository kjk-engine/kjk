//! `kjk room-part <module> --part <name> [--from <folder>] [--hide
//! <room>:<node>,...] --out <mod folder>`: writes a part of each of a
//! module's rooms, `rooms/<room>/<part>.glb` (`kjk_game::replacement`). A
//! part replaces or hides meshes of its room in a file of its own, so that
//! several tools, such as the floor unwrap and the trees, can each change
//! one room.
//!
//! Every `.glb` file in `--from` stands in for the meshes of one node of
//! one room. Its `asset.extras` name the room (`room`) and the node
//! (`replaces`). Its meshes are in the room's model space, as `kjk
//! export-room` writes it, with their texture as their material and their
//! own lightmap layout (UV2). The part hides every mesh of that node and
//! adds the file's meshes, each with the node's first mesh as its template.
//! The added meshes of a room share one new lightmap, `<room>_tr`, which
//! only a bake lights (`kjk detail-bake`). Each file gets its own rectangle
//! of it, all at one texel size.
//!
//! `--hide <room>:<node>` hides every mesh of that node and adds nothing in
//! its place. Each part goes with `<part>.part.json` beside it, which lists
//! what it hides and adds.

use std::collections::BTreeMap;
use std::path::Path;
use std::process::ExitCode;

use asset_odyssey::model::ModelIr;
use asset_odyssey::module::ModuleIr;
use kjk_game::model_glb::{self, GlbMesh};
use kjk_game::modules::ResolverSource;
use kjk_game::viewer;
use serde_json::{Value, json};
use vfs::resolver::{Resolver, TextureQuality};
use vfs::{DirIndex, Discovery, Game};

use crate::floor_unwrap::{shelf_pack, write};

/// The name in the files' `generator`, so that a later run knows the files
/// it may write over.
const GENERATOR: &str = "kjk room-part";

/// What the command was asked to write.
pub struct Asked<'a> {
    pub game: &'a str,
    pub module: &'a str,
    pub part: &'a str,
    pub from: Option<&'a Path>,
    pub hide: &'a [String],
    pub gap_m: f32,
    pub out: &'a Path,
}

pub fn run(discovery: &Discovery, asked: &Asked) -> ExitCode {
    match write_parts(discovery, asked) {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("room-part: {why}");
            ExitCode::FAILURE
        }
    }
}

/// A file of `--from`: the node it stands in for and its meshes.
pub struct Stand {
    /// The file's name, for the report.
    pub file: String,
    /// The room's node whose meshes it takes the place of, lower case.
    pub replaces: String,
    pub meshes: Vec<GlbMesh>,
}

fn write_parts(discovery: &Discovery, asked: &Asked) -> Result<(), String> {
    let part = asked.part.trim().to_ascii_lowercase();
    if part.is_empty() || !part.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') {
        return Err("give the part a name of letters, digits, `_` and `-` with --part".into());
    }
    let mut by_room: BTreeMap<String, (Vec<String>, Vec<Stand>)> = BTreeMap::new();
    for spec in asked.hide {
        let (room, node) = spec
            .split_once(':')
            .ok_or_else(|| format!("--hide {spec}: write it as <room>:<node>"))?;
        let entry = by_room.entry(room.trim().to_ascii_lowercase()).or_default();
        entry.0.push(node.trim().to_ascii_lowercase());
    }
    if let Some(from) = asked.from {
        for (room, stand) in read_stands(from)? {
            by_room.entry(room).or_default().1.push(stand);
        }
    }
    if by_room.is_empty() {
        return Err("nothing to write: give --from or --hide".into());
    }
    let game = Game::from_key(asked.game)
        .filter(|game| *game != Game::JediAcademy)
        .ok_or("use k1 or tsl")?;
    let install = discovery
        .get(game)
        .ok_or_else(|| format!("{}: not found (set {})", game.key(), game.env_var()))?;
    let index = DirIndex::of_install(install).map_err(|e| e.to_string())?;
    let resolver = Resolver::open(game, &index, Some(asked.module), TextureQuality::High)
        .map_err(|e| e.to_string())?;
    let built = ModuleIr::build(asked.module, &ResolverSource(&resolver))
        .map_err(|e| format!("{}: {e:?}", asked.module))?;
    let rooms: Vec<String> = (built.areas.iter().flat_map(|area| area.rooms.iter()))
        .map(|room| room.model.to_ascii_lowercase())
        .collect();
    for room in by_room.keys() {
        if !rooms.contains(room) {
            return Err(format!("{room} is not a room of {}", asked.module));
        }
    }
    for (room, (hide, stands)) in &by_room {
        let (ir, _) = viewer::room_for_export(&resolver, room)?;
        let ir = ir.ok_or_else(|| format!("{room}: the room's model does not read"))?;
        let made = part_of_room(&ir, room, hide, stands, asked.gap_m)?;
        let folder = asked.out.join("rooms").join(room);
        let path = folder.join(format!("{part}.glb"));
        refuse_foreign(&path)?;
        let bytes = model_glb::write_glb(&made.meshes, json!({"room": room, "part": part, "generator": GENERATOR}));
        write(&path, &bytes)?;
        let report = serde_json::to_vec_pretty(&made.report).map_err(|e| e.to_string())?;
        write(&folder.join(format!("{part}.part.json")), &report)?;
        outln!(
            "{room}: {} meshes hidden, {} added, {} triangles, in {}",
            made.hidden,
            made.added,
            made.triangles,
            path.display()
        );
    }
    Ok(())
}

/// The `.glb` files of `folder`, by their room, in the order of their names.
fn read_stands(folder: &Path) -> Result<Vec<(String, Stand)>, String> {
    let mut names: Vec<_> = std::fs::read_dir(folder)
        .map_err(|e| format!("{}: {e}", folder.display()))?
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("glb")))
        .collect();
    names.sort();
    let mut out = Vec::new();
    for path in names {
        let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let extras = model_glb::asset_extras(&bytes).unwrap_or(Value::Null);
        let field = |key: &str| {
            extras[key]
                .as_str()
                .map(|value| value.trim().to_ascii_lowercase())
                .filter(|value| !value.is_empty())
                .ok_or_else(|| format!("{}: its asset.extras name no `{key}`", path.display()))
        };
        let room = field("room")?;
        let replaces = field("replaces")?;
        let meshes = model_glb::read_glb(&bytes).map_err(|e| format!("{}: {e}", path.display()))?;
        let file = path.file_name().map_or(String::new(), |name| name.to_string_lossy().into_owned());
        out.push((room, Stand { file, replaces, meshes }));
    }
    Ok(out)
}

/// One room's part and what it holds.
pub struct Made {
    pub meshes: Vec<GlbMesh>,
    pub report: Value,
    pub hidden: usize,
    pub added: usize,
    pub triangles: usize,
}

/// The part of room `ir` (named `room`) that hides the meshes of the nodes
/// `hide` and puts `stands` in the place of theirs, with `gap_m` metres
/// between two files' rectangles of the new lightmap.
pub fn part_of_room(ir: &ModelIr, room: &str, hide: &[String], stands: &[Stand], gap_m: f32) -> Result<Made, String> {
    let node_name = |node: usize| ir.nodes.get(node).map_or("", |node| node.name.as_str());
    let meshes_of = |node: &str| -> Result<Vec<usize>, String> {
        let found: Vec<usize> = (ir.meshes.iter().enumerate())
            .filter(|(_, mesh)| node_name(mesh.node).eq_ignore_ascii_case(node) && !mesh.indices.is_empty())
            .map(|(i, _)| i)
            .collect();
        if found.is_empty() {
            return Err(format!("{room} has no drawn mesh on a node named {node}"));
        }
        if let Some(&i) = found.iter().find(|&&i| {
            let mesh = &ir.meshes[i];
            mesh.skin.is_some() || mesh.dangly.is_some() || mesh.referenced
        }) {
            return Err(format!("{room}: mesh {i} of {node} is skinned, dangly or referenced"));
        }
        Ok(found)
    };
    let lightmap = format!("{room}_tr");
    let mut out = Vec::new();
    let mut hidden: Vec<usize> = Vec::new();
    let mut listed = Vec::new();
    let mut hide_node = |node: &str, out: &mut Vec<GlbMesh>| -> Result<Vec<usize>, String> {
        let found = meshes_of(node)?;
        for &i in &found {
            if hidden.contains(&i) {
                return Err(format!("{room}: mesh {i} of {node} is hidden twice"));
            }
            hidden.push(i);
            let mesh = &ir.meshes[i];
            out.push(GlbMesh {
                name: format!("kjk:{i:03}:{node}"),
                material: model_glb::material_name(mesh.texture.as_deref(), mesh.lightmap.as_deref()),
                extras: json!({"kjk_index": i}),
                ..Default::default()
            });
        }
        Ok(found)
    };
    for node in hide {
        let found = hide_node(node, &mut out)?;
        listed.push(json!({"node": node, "hidden": found, "added": []}));
    }
    // Each file's rectangle of the lightmap, in metres: its layout's box
    // times the metres one unit of its layout covers.
    let mut boxes = Vec::new();
    for stand in stands {
        let (low, high, metres) = layout_scale(stand)?;
        boxes.push((low, high, metres));
    }
    let sizes: Vec<[f32; 2]> = (boxes.iter())
        .map(|(low, high, metres)| [(high[0] - low[0]) * metres, (high[1] - low[1]) * metres])
        .collect();
    let (corners, side) = shelf_pack(&sizes, gap_m);
    let mut added = 0;
    let mut triangles = 0;
    for ((stand, (low, _, metres)), corner) in stands.iter().zip(&boxes).zip(&corners) {
        let found = hide_node(&stand.replaces, &mut out)?;
        let template = found[0];
        let mut names = Vec::new();
        for (k, mesh) in stand.meshes.iter().enumerate() {
            let texture = mesh.material.split_once('|').map_or(mesh.material.as_str(), |(texture, _)| texture);
            if texture.is_empty() {
                return Err(format!("{}: mesh {} names no texture", stand.file, mesh.name));
            }
            let uv2 = (mesh.uv2.iter())
                .map(|t| [((t[0] - low[0]) * metres + corner[0]) / side, ((t[1] - low[1]) * metres + corner[1]) / side])
                .collect();
            let name = format!("kjk:{template:03}:{}_tr{k}", stand.replaces);
            names.push(name.clone());
            out.push(GlbMesh {
                name,
                material: model_glb::material_name(Some(texture), Some(&lightmap)),
                extras: json!({"kjk_add": true, "template": template}),
                positions: mesh.positions.clone(),
                normals: mesh.normals.clone(),
                uv1: mesh.uv1.clone(),
                uv2,
                indices: mesh.indices.clone(),
            });
            added += 1;
            triangles += mesh.indices.len() / 3;
        }
        listed.push(json!({
            "node": stand.replaces,
            "from": stand.file,
            "hidden": found,
            "added": names,
            "metres_per_unit": metres,
        }));
    }
    let report = json!({
        "room": room,
        "lightmap": (!stands.is_empty()).then_some(&lightmap),
        "side_m": (!stands.is_empty()).then_some(side),
        "nodes": listed,
    });
    Ok(Made { meshes: out, report, hidden: hidden.len(), added, triangles })
}

/// The box of a file's lightmap layout, and how many metres one unit of it
/// covers, from its triangles' areas in the room and in the layout.
fn layout_scale(stand: &Stand) -> Result<([f32; 2], [f32; 2], f32), String> {
    let (mut world, mut layout) = (0.0f64, 0.0f64);
    let mut low = [f32::MAX; 2];
    let mut high = [f32::MIN; 2];
    for mesh in &stand.meshes {
        if mesh.indices.is_empty() {
            continue;
        }
        if mesh.uv2.len() != mesh.positions.len() {
            return Err(format!("{}: mesh {} has no lightmap layout (UV2)", stand.file, mesh.name));
        }
        for &[a, b, c] in mesh.indices.as_chunks::<3>().0 {
            let [pa, pb, pc] = [a, b, c].map(|i| bevy::math::Vec3::from_array(mesh.positions[i as usize]));
            let [ta, tb, tc] = [a, b, c].map(|i| bevy::math::Vec2::from_array(mesh.uv2[i as usize]));
            world += f64::from((pb - pa).cross(pc - pa).length());
            layout += f64::from((tb - ta).perp_dot(tc - ta).abs());
            for t in [ta, tb, tc] {
                low = [low[0].min(t.x), low[1].min(t.y)];
                high = [high[0].max(t.x), high[1].max(t.y)];
            }
        }
    }
    if layout <= 0.0 {
        return Err(format!("{}: no triangle covers any of its lightmap layout", stand.file));
    }
    Ok((low, high, (world / layout).sqrt() as f32))
}

/// Refuses to write over a part that this command did not write.
fn refuse_foreign(path: &Path) -> Result<(), String> {
    let Ok(bytes) = std::fs::read(path) else {
        return Ok(());
    };
    let ours = model_glb::asset_extras(&bytes).is_some_and(|extras| extras["generator"].as_str() == Some(GENERATOR));
    if ours {
        Ok(())
    } else {
        Err(format!("{} exists and was not written by {GENERATOR}, so it is left as it is", path.display()))
    }
}
