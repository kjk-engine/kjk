//! Room and model replacement: a mod may give a room or a placeable's (or a
//! door's) model new geometry, as `rooms/<room>.glb` or `models/<model>.glb`
//! (`LevelData::replacement_files`). `kjk export-room` and `kjk
//! export-model` write the file to start from (`model_glb`).
//!
//! The replacement is drawn only. The room's or the model's own meshes keep
//! their lights, light probes, walkmesh, collision, emitters and clips. A
//! mesh of the file with `kjk_index` replaces that mesh of the model, which
//! keeps its texture and lightmap. A mesh with `kjk_add` is added after the
//! model's own, taking the node and settings of its `template` mesh and its
//! own texture and lightmap. Every original mesh keeps its index. A room or
//! model without a file in the mods is drawn as it is, and a file that does
//! not fit its model is reported and left out.
//!
//! An added mesh may name a lightmap that no mesh of the room's own model
//! names (`new_lightmaps`), such as a ground that had none. The game files
//! hold no picture of it, so only a bake can light it. A room with such a
//! lightmap is drawn replaced only under a bake (`Spawner`), and detail-bake
//! bakes it.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

use asset_odyssey::model::{MeshIr, ModelIr};
use bevy::log::{info, warn};

use crate::level_data::LevelData;

/// The file that replaces room or model `name`, if a mod has one.
fn file_of<'a>(
    level_data: &'a LevelData,
    name: &str,
    is_room: bool,
) -> Option<&'a crate::level_data::ModFileRef> {
    let folder = if is_room { "rooms" } else { "models" };
    let key = format!("{folder}/{}.glb", name.trim().to_ascii_lowercase());
    level_data.replacement_files.get(&key)
}

/// A built replacement, by the file it was built from and when that file
/// last changed.
type Built = (Option<std::time::SystemTime>, Option<Arc<Vec<MeshIr>>>);

/// The meshes the room or model `ir` is drawn with, when a mod replaces it:
/// its own meshes with the file's in their place, and the file's added
/// meshes after them. `None` draws the model's own. A result is kept until
/// its file changes, so the loader thread can build it first.
pub fn draw_meshes(
    level_data: &LevelData,
    ir: &ModelIr,
    is_room: bool,
) -> Option<Arc<Vec<MeshIr>>> {
    let file = file_of(level_data, &ir.name, is_room)?;
    static CACHE: OnceLock<Mutex<HashMap<String, Built>>> = OnceLock::new();
    let key = format!("{}|{}", file.label(), ir.name.to_ascii_lowercase());
    let stamp = file.modified();
    let cache = CACHE.get_or_init(Default::default);
    if let Ok(cache) = cache.lock()
        && let Some((when, hit)) = cache.get(&key)
        && *when == stamp
    {
        return hit.clone();
    }
    let built = file
        .read()
        .and_then(|bytes| build_draw_override(ir, &bytes, is_room));
    let kind = if is_room { "room" } else { "model" };
    let result = match built {
        Ok(meshes) => {
            info!(
                "replacement: the {kind} {} draws {} meshes from {}",
                ir.name,
                meshes.len(),
                file.label()
            );
            Some(Arc::new(meshes))
        }
        Err(why) => {
            warn!(
                "replacement: {}: {why}, so the original {kind} is drawn",
                file.label()
            );
            None
        }
    };
    if let Ok(mut cache) = cache.lock() {
        cache.insert(key, (stamp, result.clone()));
    }
    result
}

/// A lightmap that a room's replacement gives its added meshes and that no
/// mesh of the room's own model names, such as the lightmap of a ground
/// that had none and was given lightmap coordinates. The game files hold
/// no picture of it, so only a bake can light it.
#[derive(Clone, Debug, PartialEq)]
pub struct NewLightmap {
    /// Lower case.
    pub name: String,
    /// The self-illumination of the room's own mesh that the added mesh
    /// takes the place of (same node and texture), which is the light that
    /// mesh showed. Black when there is none.
    pub shown: [f32; 3],
}

/// The new lightmaps of the meshes `drawn` that replace room `ir`'s.
pub fn new_lightmaps(ir: &ModelIr, drawn: &[MeshIr]) -> Vec<NewLightmap> {
    let own: std::collections::BTreeSet<String> = (ir.meshes.iter())
        .filter_map(|mesh| mesh.lightmap.as_deref())
        .map(str::to_ascii_lowercase)
        .collect();
    let mut out: Vec<NewLightmap> = Vec::new();
    for mesh in drawn.iter().skip(ir.meshes.len()) {
        let Some(name) = mesh.lightmap.as_deref().map(str::to_ascii_lowercase) else {
            continue;
        };
        if own.contains(&name) || out.iter().any(|known| known.name == name) {
            continue;
        }
        let shown = (ir.meshes.iter())
            .find(|stock| {
                stock.node == mesh.node && stock.texture == mesh.texture && stock.lightmap.is_none()
            })
            .map_or([0.0; 3], |stock| stock.self_illum);
        out.push(NewLightmap { name, shown });
    }
    out
}

/// The new lightmaps of room `ir`'s replacement, empty when it has none.
pub fn room_new_lightmaps(level_data: &LevelData, ir: &ModelIr) -> Vec<NewLightmap> {
    draw_meshes(level_data, ir, true).map_or_else(Vec::new, |drawn| new_lightmaps(ir, &drawn))
}

/// The meshes of the file `bytes` fitted to the model `ir`.
fn build_draw_override(ir: &ModelIr, bytes: &[u8], is_room: bool) -> Result<Vec<MeshIr>, String> {
    use crate::model_glb::{read_glb, transform_dir, transform_point};
    use asset_odyssey::model::invert_rigid;
    let glb = read_glb(bytes)?;
    let original: usize = ir.meshes.iter().map(|m| m.indices.len() / 3).sum();
    let cap = if is_room {
        (original * 4).min(60_000)
    } else {
        (original.max(250) * 6).min(60_000)
    };
    let mut out = ir.meshes.clone();
    let mut added = Vec::new();
    let opt = |s: &str| (!s.is_empty()).then(|| s.to_string());
    for g in &glb {
        if g.extras["kjk_walkmesh"].as_bool() == Some(true) || g.name == "WALKMESH" {
            continue;
        }
        let n = g.positions.len();
        if g.indices.iter().any(|&i| i as usize >= n) || !g.indices.len().is_multiple_of(3) {
            return Err(format!("{}: bad indices", g.name));
        }
        let is_add = g.extras["kjk_add"].as_bool() == Some(true);
        let slot = if is_add {
            g.extras["template"].as_u64()
        } else {
            g.extras["kjk_index"].as_u64()
        }
        .map(|i| i as usize)
        .ok_or_else(|| format!("{}: no kjk_index or template", g.name))?;
        let template = ir
            .meshes
            .get(slot)
            .ok_or_else(|| format!("{}: mesh {slot} out of range", g.name))?;
        if template.skin.is_some() || template.dangly.is_some() || template.referenced {
            return Err(format!(
                "{}: mesh {slot} is skinned, dangly or referenced",
                g.name
            ));
        }
        let (texture, lightmap) = g
            .material
            .split_once('|')
            .unwrap_or((g.material.as_str(), ""));
        if !is_add && (opt(texture) != template.texture || opt(lightmap) != template.lightmap) {
            return Err(format!(
                "{}: material {} does not match mesh {slot}",
                g.name, g.material
            ));
        }
        let inv = ir
            .nodes
            .get(template.node)
            .map_or(asset_odyssey::model::IDENTITY, |node| {
                invert_rigid(&node.world)
            });
        let mut mesh = template.clone();
        mesh.positions = g
            .positions
            .iter()
            .map(|p| transform_point(&inv, *p))
            .collect();
        mesh.normals = (0..n)
            .map(|i| transform_dir(&inv, g.normals.get(i).copied().unwrap_or([0.0, 0.0, 1.0])))
            .collect();
        let uv = |src: &[[f32; 2]]| {
            (0..n)
                .map(|i| src.get(i).copied().unwrap_or([0.0; 2]))
                .collect()
        };
        mesh.uv1 = if template.uv1.is_empty() && !is_add {
            Vec::new()
        } else {
            uv(&g.uv1)
        };
        mesh.uv2 = if template.uv2.is_empty() && !is_add {
            Vec::new()
        } else {
            uv(&g.uv2)
        };
        if template.lightmap.is_some() && !is_add && g.uv2.len() != n {
            return Err(format!("{}: lightmapped mesh without UV2", g.name));
        }
        mesh.indices = g.indices.clone();
        if is_add {
            mesh.texture = opt(texture);
            mesh.lightmap = opt(lightmap);
            mesh.self_illum = [0.0; 3];
            mesh.uv_scroll = None;
            added.push(mesh);
        } else {
            out[slot] = mesh;
        }
    }
    out.extend(added);
    let total: usize = out.iter().map(|m| m.indices.len() / 3).sum();
    if total > cap {
        return Err(format!("{total} triangles over the cap of {cap}"));
    }
    Ok(out)
}
