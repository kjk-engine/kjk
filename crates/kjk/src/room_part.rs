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
//! adds the file's meshes, each with the node's first mesh as its template
//! and its own extras kept. The added meshes of a room's part share one new
//! lightmap, which only a bake lights (`kjk detail-bake`): `<room>_tr` for
//! the part `trunks`, and `<room>_<part>` for any other. Each mesh gets its
//! own rectangle of it, all at one texel size.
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
    /// The tips of the trunk's roots, as the file's `asset.extras` give
    /// them (`root_tips`), or null. They go on its trunk mesh's `kjk_trunk`,
    /// where the floor bake reads them (`replacement::RootTip`).
    pub root_tips: Value,
}

fn write_parts(discovery: &Discovery, asked: &Asked) -> Result<(), String> {
    let part = asked.part.trim().to_ascii_lowercase();
    if part.is_empty() || !part.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') {
        return Err("give the part a name of letters, digits, `_` and `-` with --part".into());
    }
    // The trunks' lightmap is `<room>_tr`, as the plan names it. Any other
    // part gets a lightmap named after itself, so two parts never share one.
    let suffix = if part == "trunks" { "tr".to_string() } else { part.clone() };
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
        let made = part_of_room(&ir, room, &suffix, hide, stands, asked.gap_m)?;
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
        let root_tips = extras["root_tips"].clone();
        out.push((room, Stand { file, replaces, meshes, root_tips }));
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
pub fn part_of_room(
    ir: &ModelIr,
    room: &str,
    suffix: &str,
    hide: &[String],
    stands: &[Stand],
    gap_m: f32,
) -> Result<Made, String> {
    let lightmap = &format!("{room}_{suffix}");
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
    // Each added mesh's rectangle of the lightmap, in metres: its layout's
    // box times the metres one unit of its layout covers. Every mesh gets
    // its own, so two meshes of one file may each use the whole layout.
    let mut drawn: Vec<(usize, usize, Layout)> = Vec::new();
    for (s, stand) in stands.iter().enumerate() {
        for (k, mesh) in stand.meshes.iter().enumerate() {
            if mesh.indices.is_empty() {
                continue;
            }
            drawn.push((s, k, layout_of(stand, mesh)?));
        }
    }
    let sizes: Vec<[f32; 2]> = (drawn.iter())
        .map(|(_, _, l)| [(l.high[0] - l.low[0]) * l.metres, (l.high[1] - l.low[1]) * l.metres])
        .collect();
    let (corners, side) = shelf_pack(&sizes, gap_m);
    let mut added = 0;
    let mut triangles = 0;
    for (s, stand) in stands.iter().enumerate() {
        let found = hide_node(&stand.replaces, &mut out)?;
        let template = found[0];
        let mut names = Vec::new();
        for ((_, k, l), corner) in drawn.iter().zip(&corners).filter(|((of, _, _), _)| *of == s) {
            let mesh = &stand.meshes[*k];
            let texture = mesh.material.split_once('|').map_or(mesh.material.as_str(), |(texture, _)| texture);
            if texture.is_empty() {
                return Err(format!("{}: mesh {} names no texture", stand.file, mesh.name));
            }
            let uv2 = (mesh.uv2.iter())
                .map(|t| {
                    [
                        ((t[0] - l.low[0]) * l.metres + corner[0]) / side,
                        ((t[1] - l.low[1]) * l.metres + corner[1]) / side,
                    ]
                })
                .collect();
            let name = format!("kjk:{template:03}:{}_{suffix}{k}", stand.replaces);
            names.push(json!({"mesh": name, "metres_per_unit": l.metres}));
            // The mesh's own extras are kept, for the systems that read the
            // facts a generator wrote on it.
            let mut extras = if mesh.extras.is_object() { mesh.extras.clone() } else { json!({}) };
            extras["kjk_add"] = json!(true);
            extras["template"] = json!(template);
            if extras["kjk_trunk"].is_object() && stand.root_tips.is_array() {
                extras["kjk_trunk"]["root_tips"] = stand.root_tips.clone();
            }
            if let Some(extras) = extras.as_object_mut() {
                extras.remove("kjk_index");
            }
            out.push(GlbMesh {
                name,
                material: model_glb::material_name(Some(texture), Some(lightmap)),
                extras,
                positions: mesh.positions.clone(),
                normals: mesh.normals.clone(),
                uv1: mesh.uv1.clone(),
                uv2,
                indices: mesh.indices.clone(),
                rise_m: mesh.rise_m.clone(),
            });
            added += 1;
            triangles += mesh.indices.len() / 3;
        }
        listed.push(json!({
            "node": stand.replaces,
            "from": stand.file,
            "hidden": found,
            "added": names,
        }));
    }
    let report = json!({
        "room": room,
        "lightmap": (!drawn.is_empty()).then_some(lightmap),
        "side_m": (!drawn.is_empty()).then_some(side),
        "nodes": listed,
    });
    Ok(Made { meshes: out, report, hidden: hidden.len(), added, triangles })
}

/// A mesh's lightmap layout: its box, and how many metres one unit of it
/// covers.
struct Layout {
    low: [f32; 2],
    high: [f32; 2],
    metres: f32,
}

/// The lightmap layout of `mesh` of the file `stand`, from its triangles'
/// areas in the room and in the layout.
fn layout_of(stand: &Stand, mesh: &GlbMesh) -> Result<Layout, String> {
    let n = mesh.positions.len();
    if mesh.uv2.len() != n {
        return Err(format!("{}: mesh {} has no lightmap layout (UV2)", stand.file, mesh.name));
    }
    if !mesh.indices.len().is_multiple_of(3) || mesh.indices.iter().any(|&i| i as usize >= n) {
        return Err(format!("{}: mesh {} has bad indices", stand.file, mesh.name));
    }
    let (mut world, mut layout) = (0.0f64, 0.0f64);
    let mut low = [f32::MAX; 2];
    let mut high = [f32::MIN; 2];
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
    if layout <= 0.0 {
        return Err(format!("{}: mesh {} covers none of its lightmap layout", stand.file, mesh.name));
    }
    Ok(Layout { low, high, metres: (world / layout).sqrt() as f32 })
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
