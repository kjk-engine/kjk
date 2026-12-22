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
//! did, or as its own file says.
//!
//! A file whose geometry a mod also makes solid, by a walkmesh or by
//! collision boxes (`areas/<module>.toml`), marks one of its meshes with
//! `kjk_solid`. Collision is part of the simulation and never depends on a
//! player's lighting, so such a file, a room's own or a part, is drawn under
//! every lighting. Without a bake, its meshes are drawn without their new
//! lightmaps. A room's own file that names a new lightmap and is not solid is
//! left out there, as before, and the solid parts are drawn with KOTOR's room.
//! An added mesh of a solid file may give `kjk_glow`, three numbers from 0 to
//! 1: the self-illumination it shows without a bake. A room's mesh without a
//! lightmap has no other light on the sides that face away from the sun, so
//! those would be black. When two files replace or hide the same
//! mesh, the later one wins,
//! and this is reported. A file that gives a mesh back unchanged, as a
//! whole room written by `kjk export-room` does, does not count.
//!
//! Every file, of a room, a part or a model, may hold at most
//! `MOST_TRIANGLES` triangles, whatever the original's count is. The
//! ceiling only stops a file that is clearly a mistake, such as a raw
//! sculpt. A packed mod also keeps the limit of 32 MiB for each of its
//! files (`vfs::kjkm`), so a bigger file works only in a mod folder.
//!
//! An added mesh may name a lightmap that no mesh of the room's own model
//! names (`new_lightmaps`), such as a ground that had none. The game files
//! hold no picture of it, so only a bake can light it. A room with such a
//! lightmap is drawn replaced only under a bake (`Spawner`), and detail-bake
//! bakes it.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex, OnceLock};

use asset_odyssey::model::{MeshIr, ModelIr};
use bevy::log::{info, warn};

use crate::area_data::AreaData;

/// The most triangles one replacement file may hold.
pub const MOST_TRIANGLES: usize = 2_000_000;

/// The most bytes read of one replacement file: room for `MOST_TRIANGLES`
/// triangles that share no corners, at 144 bytes each, and the file's JSON.
const MOST_BYTES: u64 = MOST_TRIANGLES as u64 * 160;

/// A built replacement, by when each of the files it was built from last
/// changed.
type Built = (Vec<Option<std::time::SystemTime>>, Option<Drawn>);

/// A replacement's meshes, and the generated trunks among them by the same
/// index.
type Drawn = (Arc<Vec<MeshIr>>, Arc<Vec<Option<Trunk>>>);

/// A tree trunk that a generator made, as its mesh's extras (`kjk_trunk`)
/// and its corners (`_KJK_RISE_M`) describe it. The bark reads its texture
/// coordinates by these (`surface_bark::shaped`).
#[derive(Clone, Debug, PartialEq)]
pub struct Trunk {
    /// The length in metres of the trunk's ring at 1.3 m over its foot.
    /// Its U runs from 0 to 1 once around every ring.
    pub girth_m: f32,
    /// How many units of its V make a metre along the trunk.
    pub v_per_m: f32,
    /// Each corner's height in metres over the ground under it, or empty
    /// when the file gave none.
    pub rise_m: Vec<f32>,
    /// Where the trunk's roots and buttresses run into the ground, as the
    /// generator gave them (`root_tips`), in the mesh's own space. The floor
    /// bake starts a painted root at each (`floor_pieces`).
    pub root_tips: Vec<RootTip>,
    /// Where the trunk stands, as the generator gave it, or none when the
    /// file gave no foot. The rock shaping keeps KOTOR's rock around it
    /// (`wall_shape::Hold`).
    pub foot: Option<TrunkFoot>,
}

/// The foot of a generated trunk, in the mesh's own space.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TrunkFoot {
    pub at: [f32; 3],
    /// The trunk's axis, of length 1.
    pub axis: [f32; 3],
    /// How high the fork is over the foot along the axis, in metres.
    pub fork_m: f32,
}

/// The tip of one of a generated trunk's roots or buttresses: where it
/// meets the ground, the way it runs on, and how wide it is there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RootTip {
    pub pos: [f32; 3],
    /// Level, in the mesh's own space.
    pub dir: [f32; 3],
    pub width_m: f32,
}

impl Trunk {
    /// The trunk that the mesh `g` of a file describes, if any. The file
    /// gives its foot and root tips in the room's space, as its corners;
    /// `to_mesh` takes them into the mesh's own space, as the corners are.
    fn of(
        g: &crate::model_glb::GlbMesh,
        to_mesh: &asset_odyssey::model::Matrix,
    ) -> Result<Option<Trunk>, String> {
        use crate::model_glb::{transform_dir, transform_point};
        let facts = &g.extras["kjk_trunk"];
        if facts.is_null() {
            return Ok(None);
        }
        let girth_m = facts["girth_m"].as_f64().unwrap_or(0.0) as f32;
        if girth_m.is_nan() || girth_m <= 0.05 || girth_m >= 100.0 {
            return Err(format!("{}: kjk_trunk needs a girth_m from 0.05 to 100 metres", g.name));
        }
        let v_per_m = facts["v_per_m"].as_f64().unwrap_or(1.0) as f32;
        if v_per_m.is_nan() || v_per_m <= 0.001 || v_per_m >= 1000.0 {
            return Err(format!("{}: kjk_trunk's v_per_m is from 0.001 to 1000", g.name));
        }
        if g.rise_m.iter().any(|rise| !rise.is_finite()) {
            return Err(format!("{}: a corner's height over the ground is not a number", g.name));
        }
        let rise_m = if g.rise_m.len() == g.positions.len() {
            g.rise_m.clone()
        } else {
            Vec::new()
        };
        let mut root_tips = Vec::new();
        for tip in facts["root_tips"].as_array().into_iter().flatten() {
            let three = |key: &str| -> Option<[f32; 3]> {
                let list = tip[key].as_array()?;
                let n = |i: usize| list.get(i).and_then(serde_json::Value::as_f64).map(|v| v as f32);
                Some([n(0)?, n(1)?, n(2).unwrap_or(0.0)])
            };
            let (Some(pos), Some(dir)) = (three("pos"), three("dir")) else {
                return Err(format!("{}: a root tip needs a pos and a dir", g.name));
            };
            let width_m = tip["width_m"].as_f64().unwrap_or(0.0) as f32;
            if pos.iter().chain(&dir).any(|v| !v.is_finite()) || !(0.005..=5.0).contains(&width_m) {
                return Err(format!("{}: a root tip's numbers are out of range (width_m from 0.005 to 5)", g.name));
            }
            root_tips.push(RootTip {
                pos: transform_point(to_mesh, pos),
                dir: transform_dir(to_mesh, dir),
                width_m,
            });
        }
        let three = |key: &str| -> Option<[f32; 3]> {
            let list = facts[key].as_array()?;
            let n = |i: usize| list.get(i).and_then(serde_json::Value::as_f64).map(|v| v as f32);
            Some([n(0)?, n(1)?, n(2)?])
        };
        let foot = match (three("foot"), three("axis")) {
            (Some(at), Some(axis)) => {
                let length = axis.iter().map(|v| v * v).sum::<f32>().sqrt();
                let fork_m = facts["fork_m"].as_f64().unwrap_or(0.0) as f32;
                if at.iter().chain(&axis).chain([&fork_m]).any(|v| !v.is_finite())
                    || !(0.5..=2.0).contains(&length)
                    || !(0.0..=100.0).contains(&fork_m)
                {
                    return Err(format!(
                        "{}: kjk_trunk's foot, axis or fork_m is out of range (an axis about 1 long, fork_m from 0 to 100 metres)",
                        g.name
                    ));
                }
                Some(TrunkFoot {
                    at: transform_point(to_mesh, at),
                    axis: transform_dir(to_mesh, axis.map(|v| v / length)),
                    fork_m,
                })
            }
            _ => None,
        };
        Ok(Some(Trunk { girth_m, v_per_m, rise_m, root_tips, foot }))
    }
}

/// The meshes the room or model `ir` is drawn with, when a mod replaces it:
/// its own meshes with the files' in their place, and the files' added
/// meshes after them. `None` draws the model's own. A result is kept until
/// one of its files changes, so the loader thread can build it first.
pub fn draw_meshes(area_data: &AreaData, ir: &ModelIr, is_room: bool) -> Option<Arc<Vec<MeshIr>>> {
    built(area_data, ir, is_room, true).map(|(meshes, _)| meshes)
}

/// The generated trunks among the meshes `draw_meshes` gives for room `ir`,
/// by the same index, or `None` when it has none.
pub fn generated_trunks(area_data: &AreaData, ir: &ModelIr) -> Option<Arc<Vec<Option<Trunk>>>> {
    let (_, trunks) = built(area_data, ir, true, true)?;
    trunks.iter().any(Option::is_some).then_some(trunks)
}

/// The meshes room or model `ir` is drawn with where no bake lights the
/// area, as under Classic lighting: as `draw_meshes`, but with the room's
/// own file alone. A room's parts never apply there, so Classic lighting
/// draws a room as KOTOR did, or as its own file says. The files that a mod
/// also makes solid (`kjk_solid`) are the exception: they apply there too,
/// without their new lightmaps.
pub fn unbaked_meshes(area_data: &AreaData, ir: &ModelIr, is_room: bool) -> Option<Arc<Vec<MeshIr>>> {
    built(area_data, ir, is_room, false).map(|(meshes, _)| meshes)
}

/// Whether the file `bytes` (a `.glb`) says that a mod also makes its
/// geometry solid: one of its meshes has `kjk_solid`.
fn is_solid(bytes: &[u8]) -> bool {
    const WORD: &[u8] = b"\"kjk_solid\"";
    let Some(&[a, b, c, d]) = bytes.get(12..16) else {
        return false;
    };
    let json = bytes.get(20..).unwrap_or_default();
    let length = json.len().min(u32::from_le_bytes([a, b, c, d]) as usize);
    json[..length].windows(WORD.len()).any(|word| word == WORD)
}

/// Takes the lightmaps that room or model `ir` does not name itself from the
/// meshes `added`.
fn unlight(ir: &ModelIr, added: &mut [MeshIr]) {
    for mesh in added {
        let own = (ir.meshes.iter().filter_map(|own| own.lightmap.as_deref()))
            .any(|name| (mesh.lightmap.as_deref()).is_some_and(|m| m.eq_ignore_ascii_case(name)));
        if !own {
            mesh.lightmap = None;
        }
    }
}

/// The meshes of room or model `ir` from its files, with all of the room's
/// parts when `with_parts`, else only with the solid ones (`is_solid`) and
/// without a room file that only a bake can light.
fn built(area_data: &AreaData, ir: &ModelIr, is_room: bool, with_parts: bool) -> Option<Drawn> {
    let own_file = area_data.replacement_file(&ir.name, is_room);
    let own_files = usize::from(own_file.is_some());
    let parts = if is_room { area_data.room_parts(&ir.name) } else { Vec::new() };
    let files: Vec<_> = own_file.into_iter().chain(parts).collect();
    if files.is_empty() {
        return None;
    }
    static CACHE: OnceLock<Mutex<HashMap<String, Built>>> = OnceLock::new();
    let labels: Vec<String> = files.iter().map(|file| file.label()).collect();
    let key = format!("{}|{}|{with_parts}", labels.join(";"), ir.name.to_ascii_lowercase());
    let stamps: Vec<_> = files.iter().map(|file| file.modified()).collect();
    let cache = CACHE.get_or_init(Default::default);
    if let Ok(cache) = cache.lock()
        && let Some((when, hit)) = cache.get(&key)
        && *when == stamps
    {
        return hit.clone();
    }
    let kind = if is_room { "room" } else { "model" };
    let mut fit = Fit::new(ir);
    let mut fitted = Vec::new();
    let mut tried = false;
    for (at, (file, label)) in files.iter().zip(&labels).enumerate() {
        let read = file.read_up_to(MOST_BYTES).and_then(|bytes| {
            if with_parts {
                return fit.apply(&bytes, label).map(|()| true);
            }
            let solid = is_solid(&bytes);
            if at >= own_files && !solid {
                return Ok(false);
            }
            let first = fit.added.len();
            let before = (is_room && !solid).then(|| fit.clone());
            fit.unbaked = solid;
            fit.apply(&bytes, label)?;
            if let Some(before) = before
                && !new_lightmaps(ir, &fit.drawn()).is_empty()
            {
                fit = before;
                return Ok(false);
            }
            if solid {
                // With no bake, nothing lights a new lightmap.
                unlight(ir, &mut fit.added[first..]);
            }
            Ok(true)
        });
        tried |= !matches!(read, Ok(false));
        match read {
            Ok(true) => fitted.push(label.as_str()),
            Ok(false) => {}
            Err(why) => warn!("replacement: {label}: {why}, so it is left out"),
        }
    }
    let result = fit.done().map(|(meshes, trunks)| {
        info!(
            "replacement: the {kind} {} draws {} meshes from {}",
            ir.name,
            meshes.len(),
            fitted.join(", ")
        );
        (Arc::new(meshes), Arc::new(trunks))
    });
    if result.is_none() && tried {
        warn!("replacement: no file of the {kind} {} fits, so the original is drawn", ir.name);
    }
    if let Ok(mut cache) = cache.lock() {
        cache.insert(key, (stamps, result.clone()));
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
    /// The lightmap of the room's own mesh that the added mesh takes the
    /// place of (same node and texture), when that mesh had one, such as a
    /// tree's trunk. A bake starts the new lightmap from its light.
    pub stands_for: Option<String>,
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
        let stands_for = (ir.meshes.iter())
            .find(|stock| stock.node == mesh.node && stock.texture == mesh.texture)
            .and_then(|stock| stock.lightmap.as_deref())
            .map(str::to_ascii_lowercase);
        out.push(NewLightmap { name, shown, stands_for });
    }
    out
}

/// The textures of the meshes that the files of room (`is_room`) or model
/// `ir` add, which no mesh of its own names, with how many added meshes use
/// each. The game's data does not lead to them, so the area's load asks for
/// them here.
pub fn added_textures(area_data: &AreaData, ir: &ModelIr, is_room: bool) -> BTreeMap<String, usize> {
    let mut names = BTreeMap::new();
    let Some(drawn) = draw_meshes(area_data, ir, is_room) else {
        return names;
    };
    for mesh in drawn.iter().skip(ir.meshes.len()) {
        if let Some(name) = &mesh.texture
            && !ir.meshes.iter().any(|own| own.texture.as_ref() == Some(name))
        {
            *names.entry(name.clone()).or_insert(0) += 1;
        }
    }
    names
}

/// The new lightmaps of room `ir`'s replacement, empty when it has none.
pub fn room_new_lightmaps(area_data: &AreaData, ir: &ModelIr) -> Vec<NewLightmap> {
    draw_meshes(area_data, ir, true).map_or_else(Vec::new, |drawn| new_lightmaps(ir, &drawn))
}

/// A room's or a model's meshes as its files replace them, one file after
/// another.
#[derive(Clone)]
struct Fit<'a> {
    ir: &'a ModelIr,
    /// The model's own meshes, with the files' in their place.
    own: Vec<MeshIr>,
    /// The meshes the files add.
    added: Vec<MeshIr>,
    /// The generated trunks among `own` and among `added`, by index.
    trunks: (Vec<Option<Trunk>>, Vec<Option<Trunk>>),
    /// The file that replaced or hid each of the model's own meshes.
    by: HashMap<usize, String>,
    /// How many files fitted.
    fitted: usize,
    /// Whether the added meshes show the light that their file gives them
    /// for an area with no bake (`kjk_glow`).
    unbaked: bool,
}

impl<'a> Fit<'a> {
    fn new(ir: &'a ModelIr) -> Fit<'a> {
        Fit {
            ir,
            own: ir.meshes.clone(),
            added: Vec::new(),
            trunks: (vec![None; ir.meshes.len()], Vec::new()),
            by: HashMap::new(),
            fitted: 0,
            unbaked: false,
        }
    }

    /// The room's own meshes as the files so far replace them, then the
    /// added ones.
    fn drawn(&self) -> Vec<MeshIr> {
        self.own.iter().chain(&self.added).cloned().collect()
    }

    /// The meshes drawn and the generated trunks among them, or `None` when
    /// no file fitted.
    fn done(self) -> Option<(Vec<MeshIr>, Vec<Option<Trunk>>)> {
        let mut out = self.own;
        out.extend(self.added);
        let (mut trunks, added) = self.trunks;
        trunks.extend(added);
        (self.fitted > 0).then_some((out, trunks))
    }

    /// The name of the node of mesh `mesh`.
    fn node_name(&self, mesh: &MeshIr) -> &str {
        self.ir.nodes.get(mesh.node).map_or("", |node| node.name.as_str())
    }

    /// Fits the file `bytes`, named `label`, on what the files before it
    /// made. A file that does not fit changes nothing.
    fn apply(&mut self, bytes: &[u8], label: &str) -> Result<(), String> {
        let mut own = self.own.clone();
        let mut added = self.added.clone();
        let mut trunks = self.trunks.clone();
        let slots = fit_file(self.ir, bytes, (&mut own, &mut added), &mut trunks, self.unbaked)?;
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
        self.trunks = trunks;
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

/// The self-illumination that the added mesh `g` shows with no bake
/// (`kjk_glow`), or black when its file gives none.
fn glow(g: &crate::model_glb::GlbMesh) -> Result<[f32; 3], String> {
    let value = &g.extras["kjk_glow"];
    if value.is_null() {
        return Ok([0.0; 3]);
    }
    serde_json::from_value::<[f32; 3]>(value.clone())
        .ok()
        .filter(|rgb| rgb.iter().all(|v| (0.0..=1.0).contains(v)))
        .ok_or_else(|| format!("{}: kjk_glow is three numbers from 0 to 1", g.name))
}

/// Fits the meshes of the file `bytes` to the model `ir`: each mesh with
/// `kjk_index` takes the place of its mesh in `own`, and each with
/// `kjk_add` goes on the end of `added`. Gives the indices of the meshes
/// of `own` it replaced or hid. A generated trunk's facts go in `trunks`,
/// by the same index as its mesh.
fn fit_file(
    ir: &ModelIr,
    bytes: &[u8],
    (own, added): (&mut [MeshIr], &mut Vec<MeshIr>),
    trunks: &mut (Vec<Option<Trunk>>, Vec<Option<Trunk>>),
    unbaked: bool,
) -> Result<Vec<usize>, String> {
    use crate::model_glb::{read_glb, transform_dir, transform_point};
    use asset_odyssey::model::invert_rigid;
    let mut glb = read_glb(bytes)?;
    glb.retain(|g| g.extras["kjk_walkmesh"].as_bool() != Some(true) && g.name != "WALKMESH");
    let triangles: usize = glb.iter().map(|g| g.indices.len() / 3).sum();
    if triangles > MOST_TRIANGLES {
        return Err(format!(
            "the file holds {triangles} triangles, and a replacement file may hold at most {MOST_TRIANGLES}"
        ));
    }
    let mut slots = Vec::new();
    let opt = |s: &str| (!s.is_empty()).then(|| s.to_string());
    for g in &glb {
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
            mesh.texture = opt(&texture.to_ascii_lowercase());
            mesh.lightmap = opt(lightmap);
            mesh.self_illum = if unbaked { glow(g)? } else { [0.0; 3] };
            mesh.uv_scroll = None;
            added.push(mesh);
            trunks.1.push(Trunk::of(g, &inv)?);
        } else {
            own[slot] = mesh;
            trunks.0[slot] = Trunk::of(g, &inv)?;
            slots.push(slot);
        }
    }
    Ok(slots)
}
