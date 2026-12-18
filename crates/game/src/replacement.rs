//! Room and model replacement: a mod may give a room or a placeable's (or a
//! door's) model new geometry, as `rooms/<room>.glb` or `models/<model>.glb`
//! (`area_data::AreaData::replacement_file`). `kjk export-room` and `kjk
//! export-model` write the file to start from (`model_glb`).
//!
//! The replacement is drawn only. The room's or the model's own meshes keep
//! their lights, light probes, walkmesh, collision, emitters and clips. A
//! mesh of the file with `kjk_index` replaces that mesh of the model, which
//! keeps its texture and lightmap. A mesh with `kjk_index` and no triangles
//! hides that mesh. A mesh with `kjk_add` is added after the model's own,
//! taking the node and settings of its `template` mesh and its own texture
//! and lightmap. Every original mesh keeps its index. A room or model
//! without a file in the mods is drawn as it is, and a file that does not
//! fit its model is reported and left out.
//!
//! A room may also have parts, `rooms/<room>/<part>.glb`
//! (`AreaData::room_parts`), so that two tools can each replace meshes of
//! one room in their own file, such as the floor unwrap (`kjk
//! unwrap-floors`) and the trees (`kjk room-part`). The parts are read
//! with the same rules, after the room's own file, in the order of their
//! names. A room's parts apply only where a bake lights the area
//! (`unbaked_meshes`), so under Classic lighting the room is drawn as KOTOR
//! did, or as its own file says. When two files replace or hide the same
//! mesh, the later one wins,
//! and this is reported. A file that gives a mesh back unchanged, as a
//! whole room written by `kjk export-room` does, does not count.
//!
//! A room's replacement may hold at most four times the room's own
//! triangles, and never more than 60,000. The meshes that the area's bark
//! takes (`surface_bark`), such as Dxun's trees, are counted apart, against
//! `BARK_TRIANGLES_PER_TREE` for each mesh of the room's own that the bark
//! takes, so a room can draw generated trunks.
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

use crate::area_data::AreaData;
use crate::surface_bark::Bark;

/// The triangles a room's replacement may give each of the room's own
/// meshes that the bark takes: a generated trunk of up to 25,000
/// triangles, the 10,000 more of its foot's detail, and KOTOR's limbs.
pub const BARK_TRIANGLES_PER_TREE: usize = 40_000;

/// A built replacement, by when each of the files it was built from last
/// changed and the print of the walls' files, whose bark sets its cap.
type Built = (Vec<Option<std::time::SystemTime>>, u64, Option<Arc<Vec<MeshIr>>>);

/// The meshes the room or model `ir` is drawn with, when a mod replaces it:
/// its own meshes with the files' in their place, and the files' added
/// meshes after them. `None` draws the model's own. A result is kept until
/// one of its files changes, so the loader thread can build it first.
pub fn draw_meshes(area_data: &AreaData, ir: &ModelIr, is_room: bool) -> Option<Arc<Vec<MeshIr>>> {
    built(area_data, ir, is_room, true)
}

/// The meshes room or model `ir` is drawn with where no bake lights the
/// area, as under Classic lighting: as `draw_meshes`, but with the room's
/// own file alone. A room's parts never apply there, so Classic lighting
/// draws a room as KOTOR did, or as its own file says.
pub fn unbaked_meshes(area_data: &AreaData, ir: &ModelIr, is_room: bool) -> Option<Arc<Vec<MeshIr>>> {
    built(area_data, ir, is_room, false)
}

/// The meshes of room or model `ir` from its files, with the room's parts
/// when `with_parts`.
fn built(area_data: &AreaData, ir: &ModelIr, is_room: bool, with_parts: bool) -> Option<Arc<Vec<MeshIr>>> {
    let parts = if is_room && with_parts {
        area_data.room_parts(&ir.name)
    } else {
        Vec::new()
    };
    let files: Vec<_> = (area_data.replacement_file(&ir.name, is_room).into_iter())
        .chain(parts)
        .collect();
    if files.is_empty() {
        return None;
    }
    static CACHE: OnceLock<Mutex<HashMap<String, Built>>> = OnceLock::new();
    let labels: Vec<String> = files.iter().map(|file| file.label()).collect();
    let key = format!("{}|{}", labels.join(";"), ir.name.to_ascii_lowercase());
    let stamps: Vec<_> = files.iter().map(|file| file.modified()).collect();
    let walls = if is_room { area_data.walls_print() } else { 0 };
    let cache = CACHE.get_or_init(Default::default);
    if let Ok(cache) = cache.lock()
        && let Some((when, print, hit)) = cache.get(&key)
        && *when == stamps
        && *print == walls
    {
        return hit.clone();
    }
    let bark = if is_room {
        (area_data.bark())
            .inspect_err(|why| warn!("replacement: the bark: {why}"))
            .ok()
            .flatten()
    } else {
        None
    };
    let kind = if is_room { "room" } else { "model" };
    let mut fit = Fit::new(ir, is_room, bark.as_ref());
    let mut fitted = Vec::new();
    for (file, label) in files.iter().zip(&labels) {
        match file.read().and_then(|bytes| fit.apply(&bytes, label)) {
            Ok(()) => fitted.push(label.as_str()),
            Err(why) => warn!("replacement: {label}: {why}, so it is left out"),
        }
    }
    let result = fit.done().map(|meshes| {
        info!(
            "replacement: the {kind} {} draws {} meshes from {}",
            ir.name,
            meshes.len(),
            fitted.join(", ")
        );
        Arc::new(meshes)
    });
    if result.is_none() {
        warn!("replacement: no file of the {kind} {} fits, so the original is drawn", ir.name);
    }
    if let Ok(mut cache) = cache.lock() {
        cache.insert(key, (stamps, walls, result.clone()));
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
pub fn room_new_lightmaps(area_data: &AreaData, ir: &ModelIr) -> Vec<NewLightmap> {
    draw_meshes(area_data, ir, true).map_or_else(Vec::new, |drawn| new_lightmaps(ir, &drawn))
}

/// A room's or a model's meshes as its files replace them, one file after
/// another.
struct Fit<'a> {
    ir: &'a ModelIr,
    is_room: bool,
    bark: Option<&'a Bark>,
    /// The model's own meshes, with the files' in their place.
    own: Vec<MeshIr>,
    /// The meshes the files add.
    added: Vec<MeshIr>,
    /// The file that replaced or hid each of the model's own meshes.
    by: HashMap<usize, String>,
    /// How many files fitted.
    fitted: usize,
}

impl<'a> Fit<'a> {
    fn new(ir: &'a ModelIr, is_room: bool, bark: Option<&'a Bark>) -> Fit<'a> {
        Fit {
            ir,
            is_room,
            bark,
            own: ir.meshes.clone(),
            added: Vec::new(),
            by: HashMap::new(),
            fitted: 0,
        }
    }

    /// The meshes drawn, or `None` when no file fitted.
    fn done(self) -> Option<Vec<MeshIr>> {
        let mut out = self.own;
        out.extend(self.added);
        (self.fitted > 0).then_some(out)
    }

    /// The name of the node of mesh `mesh`.
    fn node_name(&self, mesh: &MeshIr) -> &str {
        self.ir.nodes.get(mesh.node).map_or("", |node| node.name.as_str())
    }

    /// Whether the area's bark takes `mesh`.
    fn is_bark(&self, mesh: &MeshIr) -> bool {
        (self.bark).is_some_and(|bark| bark.takes(mesh.texture.as_deref(), self.node_name(mesh)))
    }

    /// Refuses meshes over the caps: the bark's meshes against
    /// `BARK_TRIANGLES_PER_TREE` for each of the room's own, and the rest
    /// against the room's or the model's cap.
    fn check_caps(&self, own: &[MeshIr], added: &[MeshIr]) -> Result<(), String> {
        let original: usize = self.ir.meshes.iter().map(|m| m.indices.len() / 3).sum();
        let cap = if self.is_room {
            (original * 4).min(60_000)
        } else {
            (original.max(250) * 6).min(60_000)
        };
        let trees = self.ir.meshes.iter().filter(|m| self.is_bark(m)).count();
        let bark_cap = trees * BARK_TRIANGLES_PER_TREE;
        let (mut rest, mut bark) = (0, 0);
        for mesh in own.iter().chain(added) {
            let triangles = mesh.indices.len() / 3;
            if self.is_bark(mesh) {
                bark += triangles;
            } else {
                rest += triangles;
            }
        }
        if rest > cap {
            return Err(format!("{rest} triangles over the cap of {cap}"));
        }
        if bark > bark_cap {
            return Err(format!(
                "{bark} triangles of bark over the cap of {bark_cap} for {trees} trees"
            ));
        }
        Ok(())
    }

    /// Fits the file `bytes`, named `label`, on what the files before it
    /// made. A file that does not fit changes nothing.
    fn apply(&mut self, bytes: &[u8], label: &str) -> Result<(), String> {
        let mut own = self.own.clone();
        let mut added = self.added.clone();
        let slots = fit_file(self.ir, bytes, &mut own, &mut added)?;
        self.check_caps(&own, &added)?;
        // A file that gives a mesh back unchanged, as a whole room written
        // by `kjk export-room` does, does not claim it. A later file that
        // gives a changed mesh back as it was is not reported either.
        let changed = |slot: &usize| !same_shape(&own[*slot], &self.ir.meshes[*slot]);
        for slot in slots.into_iter().filter(changed) {
            let Some(before) = self.by.insert(slot, label.to_string()) else {
                continue;
            };
            if before != label {
                warn!(
                    "replacement: {before} and {label} both replace mesh {slot} ({}) of {}, and the later, {label}, is drawn",
                    self.node_name(&self.ir.meshes[slot]),
                    self.ir.name
                );
            }
        }
        self.own = own;
        self.added = added;
        self.fitted += 1;
        Ok(())
    }
}

/// Whether two meshes draw the same triangles at the same places, within a
/// tenth of a millimetre, with the same normals and texture coordinates.
fn same_shape(a: &MeshIr, b: &MeshIr) -> bool {
    let near = |x: &[f32], y: &[f32]| x.iter().zip(y).all(|(x, y)| (x - y).abs() <= 1e-4);
    a.indices == b.indices
        && a.positions.len() == b.positions.len()
        && a.normals.len() == b.normals.len()
        && a.uv1.len() == b.uv1.len()
        && a.uv2.len() == b.uv2.len()
        && near(a.positions.as_flattened(), b.positions.as_flattened())
        && near(a.normals.as_flattened(), b.normals.as_flattened())
        && near(a.uv1.as_flattened(), b.uv1.as_flattened())
        && near(a.uv2.as_flattened(), b.uv2.as_flattened())
}

/// Fits the meshes of the file `bytes` to the model `ir`: each mesh with
/// `kjk_index` takes the place of its mesh in `own`, and each with
/// `kjk_add` goes on the end of `added`. Gives the indices of the meshes
/// of `own` it replaced or hid.
fn fit_file(
    ir: &ModelIr,
    bytes: &[u8],
    own: &mut [MeshIr],
    added: &mut Vec<MeshIr>,
) -> Result<Vec<usize>, String> {
    use crate::model_glb::{read_glb, transform_dir, transform_point};
    use asset_odyssey::model::invert_rigid;
    let glb = read_glb(bytes)?;
    let mut slots = Vec::new();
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
        let hides = !is_add && g.indices.is_empty();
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
        if !is_add
            && !hides
            && (opt(texture) != template.texture || opt(lightmap) != template.lightmap)
        {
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
        if template.lightmap.is_some() && !is_add && !hides && g.uv2.len() != n {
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
            own[slot] = mesh;
            slots.push(slot);
        }
    }
    Ok(slots)
}
