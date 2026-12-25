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
//! one room in their own file, such as an unwrap of the floors and
//! generated trees. The parts are read
//! with the same rules, after the room's own file, in the order of their
//! names. A room's parts apply only where a bake lights the area
//! (`unbaked_meshes`), so under Classic lighting the room is drawn as KOTOR
//! did, or as its own file says. When two files replace or hide the same
//! mesh, the later one wins,
//! and this is reported. A file that gives a mesh back unchanged, as a
//! whole room written by `kjk export-room` does, does not count.
//!
//! A room's replacement may hold at most four times the room's own
//! triangles, and never more than 60,000. A model's may hold six times its
//! own, counted as at least 250, and never more than 60,000.
//!
//! An added mesh may name a lightmap that no mesh of the room's own model
//! names (`new_lightmaps`), such as a ground that had none. The game files
//! hold no picture of it, so only a bake can light it. A room with such a
//! lightmap is drawn replaced only under a bake (`Spawner`), and detail-bake
//! bakes it.

use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::{Arc, LazyLock, Mutex};

use asset_odyssey::model::{DanglyIr, MeshIr, ModelIr, SkinIr};
use bevy::log::{info, warn};

use crate::area_data::AreaData;
use crate::level_data::FileRevision;
use crate::viewer::LruCache;

/// A built replacement, by the revision of each of the files it was built
/// from.
type Built = (Vec<FileRevision>, Option<Drawn>);

/// The most built replacements that the cache keeps, and the most bytes that
/// their meshes take. The replacement used longest ago leaves first, so a
/// long session that visits many areas does not keep every area's
/// replacements.
const CACHE_MOST: (usize, usize) = (4096, 128 << 20);

/// The replacements built so far, by their files' names, their model's name
/// and the print of its meshes (`model_print`).
static CACHE: LazyLock<Mutex<LruCache<String, Built>>> =
    LazyLock::new(|| Mutex::new(LruCache::new(CACHE_MOST.0, CACHE_MOST.1)));

/// A replacement's meshes, and the generated trunks among them by the same
/// index.
type Drawn = (Arc<Vec<MeshIr>>, Arc<Vec<Option<Trunk>>>);

/// A tree trunk that a generator made, as its mesh's extras (`kjk_trunk`)
/// and its corners (`_KJK_RISE_M`) describe it. The bake gives a trunk's
/// lightmap a finer texel than a room's.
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
    /// generator gave them (`root_tips`), in the mesh's own space.
    pub root_tips: Vec<RootTip>,
    /// Where the trunk stands, as the generator gave it, or none when the
    /// file gave no foot.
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
            return Err(format!(
                "the trunk {} needs a girth (girth_m) from 0.05 to 100 metres in its kjk_trunk facts",
                g.name
            ));
        }
        let v_per_m = facts["v_per_m"].as_f64().unwrap_or(1.0) as f32;
        if v_per_m.is_nan() || v_per_m <= 0.001 || v_per_m >= 1000.0 {
            return Err(format!(
                "the trunk {} needs a v_per_m from 0.001 to 1000 in its kjk_trunk facts",
                g.name
            ));
        }
        if g.rise_m.iter().any(|rise| !rise.is_finite()) {
            return Err(format!(
                "a corner of the mesh {} has a height over the ground (_KJK_RISE_M) that is not a number",
                g.name
            ));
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
                let n = |i: usize| {
                    list.get(i)
                        .and_then(serde_json::Value::as_f64)
                        .map(|v| v as f32)
                };
                Some([n(0)?, n(1)?, n(2).unwrap_or(0.0)])
            };
            let (Some(pos), Some(dir)) = (three("pos"), three("dir")) else {
                return Err(format!(
                    "a root tip of the trunk {} has no place (pos) or no way (dir)",
                    g.name
                ));
            };
            let width_m = tip["width_m"].as_f64().unwrap_or(0.0) as f32;
            if pos.iter().chain(&dir).any(|v| !v.is_finite()) || !(0.005..=5.0).contains(&width_m) {
                return Err(format!(
                    "a root tip of the trunk {} has a number out of range. Its width (width_m) is from 0.005 to 5 metres",
                    g.name
                ));
            }
            root_tips.push(RootTip {
                pos: transform_point(to_mesh, pos),
                dir: transform_dir(to_mesh, dir),
                width_m,
            });
        }
        let three = |key: &str| -> Option<[f32; 3]> {
            let list = facts[key].as_array()?;
            let n = |i: usize| {
                list.get(i)
                    .and_then(serde_json::Value::as_f64)
                    .map(|v| v as f32)
            };
            Some([n(0)?, n(1)?, n(2)?])
        };
        let foot = match (three("foot"), three("axis")) {
            (Some(at), Some(axis)) => {
                let length = axis.iter().map(|v| v * v).sum::<f32>().sqrt();
                let fork_m = facts["fork_m"].as_f64().unwrap_or(0.0) as f32;
                if at
                    .iter()
                    .chain(&axis)
                    .chain([&fork_m])
                    .any(|v| !v.is_finite())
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
        Ok(Some(Trunk {
            girth_m,
            v_per_m,
            rise_m,
            root_tips,
            foot,
        }))
    }
}

/// The meshes the room or model `ir` is drawn with, when a mod replaces it:
/// its own meshes with the files' in their place, and the files' added
/// meshes after them. `None` draws the model's own. A result is kept until
/// one of its files changes, so the loader thread can build it first. Two
/// loads of the same model share it.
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
/// draws a room as KOTOR did, or as its own file says.
pub fn unbaked_meshes(
    area_data: &AreaData,
    ir: &ModelIr,
    is_room: bool,
) -> Option<Arc<Vec<MeshIr>>> {
    built(area_data, ir, is_room, false).map(|(meshes, _)| meshes)
}

/// The meshes of room or model `ir` from its files, with the room's parts
/// when `with_parts`.
fn built(area_data: &AreaData, ir: &ModelIr, is_room: bool, with_parts: bool) -> Option<Drawn> {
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
    let labels: Vec<String> = files.iter().map(|file| file.label()).collect();
    // Two models of the same name, such as a game's own and a mod's
    // override, fit a file differently, so the key holds the print of the
    // model's meshes. Each load gives a model another `ModelIr::id`, so the
    // key leaves that out. A model made in code has no identity, shares no
    // cache, and is fitted each time.
    let key = format!(
        "{}|{}|{:016x}",
        labels.join(";"),
        ir.name.to_ascii_lowercase(),
        model_print(ir)
    );
    let stamps: Vec<FileRevision> = files.iter().map(|file| file.revision()).collect();
    if ir.id != 0
        && let Ok(mut cache) = CACHE.lock()
        && let Some((when, hit)) = cache.get(&key)
        && *when == stamps
    {
        return hit.clone();
    }
    let kind = if is_room { "room" } else { "model" };
    let mut fit = Fit::new(ir, is_room);
    let mut fitted = Vec::new();
    let mut whole_model = false;
    for (file, label) in files.iter().zip(&labels) {
        let bytes = file.read();
        // A `.glb` that names no mesh of the game's model is a model of its
        // own. The game already has it as a `.mdl` (`mod_assets`).
        if !is_room && bytes.as_deref().is_ok_and(mod_assets::is_whole_model) {
            whole_model = true;
            continue;
        }
        match bytes.and_then(|bytes| fit.apply(&bytes, label)) {
            Ok(()) => fitted.push(label.as_str()),
            Err(why) => warn!("replacement: the file {label} is left out, because {why}."),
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
    if result.is_none() && !whole_model {
        warn!(
            "replacement: no file of the {kind} {} fits, so the original is drawn",
            ir.name
        );
    }
    if ir.id != 0
        && let Ok(mut cache) = CACHE.lock()
    {
        let bytes = result.as_ref().map_or(0, drawn_byte_size);
        cache.insert(key, (stamps, result.clone()), bytes);
    }
    result
}

/// About how many bytes the meshes and the trunks of a replacement take.
fn drawn_byte_size((meshes, trunks): &Drawn) -> usize {
    let meshes: usize = meshes.iter().map(crate::viewer::mesh_byte_size).sum();
    let trunks: usize = (trunks.iter().flatten())
        .map(|trunk| size_of_val(trunk.rise_m.as_slice()) + size_of_val(trunk.root_tips.as_slice()))
        .sum();
    meshes + trunks
}

/// The most triangles a replacement of room (`is_room`) or model `ir` may
/// hold: four times the room's own triangles, or six times the model's own
/// counted as at least 250, and never more than 60,000.
pub fn triangle_cap(ir: &ModelIr, is_room: bool) -> usize {
    let original: usize = ir.meshes.iter().map(|mesh| mesh.indices.len() / 3).sum();
    if is_room {
        (original * 4).min(60_000)
    } else {
        (original.max(250) * 6).min(60_000)
    }
}

/// A print of the meshes of model `ir` and of where their nodes stand. A
/// replacement copies what it does not replace from the model, so every part
/// of a mesh counts.
fn model_print(ir: &ModelIr) -> u64 {
    let mut hasher = DefaultHasher::new();
    for mesh in &ir.meshes {
        if let Some(node) = ir.nodes.get(mesh.node) {
            print_numbers(&mut hasher, node.world.as_flattened());
        }
        print_mesh(&mut hasher, mesh);
    }
    hasher.finish()
}

/// Adds the bits of `numbers`, and how many they are, to a print.
fn print_numbers(hasher: &mut DefaultHasher, numbers: &[f32]) {
    numbers.len().hash(hasher);
    for number in numbers {
        hasher.write_u32(number.to_bits());
    }
}

/// Adds every part of `mesh` to a print. It names each field, so that a new
/// field of a mesh does not compile until it is added here.
fn print_mesh(hasher: &mut DefaultHasher, mesh: &MeshIr) {
    let MeshIr {
        node,
        positions,
        normals,
        uv1,
        uv2,
        indices,
        texture,
        lightmap,
        transparency_hint,
        skinned,
        shadow,
        self_illum,
        alpha,
        ambient,
        diffuse,
        uv_scroll,
        skin,
        dangly,
        referenced,
    } = mesh;
    (node, indices, texture, lightmap, transparency_hint).hash(hasher);
    (skinned, shadow, referenced).hash(hasher);
    (uv_scroll.is_some(), skin.is_some(), dangly.is_some()).hash(hasher);
    for numbers in [
        positions.as_flattened(),
        normals.as_flattened(),
        uv1.as_flattened(),
        uv2.as_flattened(),
        &[*alpha],
        self_illum,
        ambient,
        diffuse,
        uv_scroll.as_ref().map_or(&[], |scroll| scroll.as_slice()),
    ] {
        print_numbers(hasher, numbers);
    }
    if let Some(SkinIr {
        joints,
        inverse_binds,
        rest_inverse_binds,
        vertex_joints,
        vertex_weights,
    }) = skin
    {
        (joints, vertex_joints).hash(hasher);
        print_numbers(hasher, inverse_binds.as_flattened().as_flattened());
        print_numbers(hasher, rest_inverse_binds.as_flattened().as_flattened());
        print_numbers(hasher, vertex_weights.as_flattened());
    }
    if let Some(DanglyIr {
        displacement,
        tightness,
        period,
        constraints,
        rest,
    }) = dangly
    {
        print_numbers(hasher, &[*displacement, *tightness, *period]);
        print_numbers(hasher, constraints);
        print_numbers(hasher, rest.as_flattened());
    }
}

/// Whether `name` can name a texture or a lightmap that a replacement adds.
/// The bake writes a lightmap to a file of that name, so the name holds
/// only letters, digits, `_` and `-`, and at most 64 of them.
pub fn safe_map_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-')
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

impl NewLightmap {
    /// The colour the new lightmap shows until a bake lights it: the mean
    /// of the lightmap it stands for (`stands_for`, given decoded as
    /// `stood_for`), else the light its mesh showed (`shown`). The game's
    /// stored picture and the bake's starting texels both take it.
    pub fn fallback(&self, stood_for: Option<&asset_odyssey::texture::TextureIr>) -> [f32; 3] {
        (self.stands_for.as_ref())
            .and(stood_for)
            .and_then(crate::stored_fill::StoredTexels::of)
            .map_or(self.shown, |texels| texels.mean())
            .map(|v| v.clamp(0.0, 1.0))
    }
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
        out.push(NewLightmap {
            name,
            shown,
            stands_for,
        });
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
}

impl<'a> Fit<'a> {
    fn new(ir: &'a ModelIr, is_room: bool) -> Fit<'a> {
        Fit {
            ir,
            is_room,
            own: ir.meshes.clone(),
            added: Vec::new(),
            trunks: (vec![None; ir.meshes.len()], Vec::new()),
            by: HashMap::new(),
            fitted: 0,
        }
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
        self.ir
            .nodes
            .get(mesh.node)
            .map_or("", |node| node.name.as_str())
    }

    /// Refuses meshes over the room's or the model's cap (`triangle_cap`).
    fn check_caps(&self, own: &[MeshIr], added: &[MeshIr]) -> Result<(), String> {
        let cap = triangle_cap(self.ir, self.is_room);
        let triangles: usize = own
            .iter()
            .chain(added)
            .map(|mesh| mesh.indices.len() / 3)
            .sum();
        if triangles > cap {
            return Err(format!(
                "it holds {triangles} triangles, and the cap for this {} is {cap}",
                if self.is_room { "room" } else { "model" }
            ));
        }
        Ok(())
    }

    /// Fits the file `bytes`, named `label`, on what the files before it
    /// made. A file that does not fit changes nothing.
    fn apply(&mut self, bytes: &[u8], label: &str) -> Result<(), String> {
        let mut own = self.own.clone();
        let mut added = self.added.clone();
        let mut trunks = self.trunks.clone();
        let slots = fit_file(self.ir, bytes, (&mut own, &mut added), &mut trunks)?;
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

/// Refuses an added mesh `g` whose maps cannot be used: a texture or a
/// lightmap with a name that is not safe (`safe_map_name`), a texture
/// without a texture coordinate for every corner, or a lightmap without a
/// lightmap coordinate for every corner.
fn check_added(g: &crate::model_glb::GlbMesh, texture: &str, lightmap: &str) -> Result<(), String> {
    let n = g.positions.len();
    for (kind, name, coordinates) in [
        ("texture", texture, g.uv1.len()),
        ("lightmap", lightmap, g.uv2.len()),
    ] {
        if name.is_empty() {
            continue;
        }
        if !safe_map_name(name) {
            return Err(format!(
                "the added mesh {} names the {kind} {name:?}. A map's name may hold only letters, digits, _ and -, and at most 64 of them",
                g.name
            ));
        }
        if coordinates != n {
            return Err(format!(
                "the added mesh {} has a {kind}, but only {coordinates} of its {n} corners have coordinates for it",
                g.name
            ));
        }
    }
    Ok(())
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
            return Err(format!(
                "the mesh {} has a triangle list that is not whole or that names a corner it does not have",
                g.name
            ));
        }
        let is_add = g.extras["kjk_add"].as_bool() == Some(true);
        let hides = !is_add && g.indices.is_empty();
        let slot = if is_add {
            g.extras["template"].as_u64()
        } else {
            g.extras["kjk_index"].as_u64()
        }
        .map(|i| i as usize)
        .ok_or_else(|| {
            format!(
                "the mesh {} names no mesh of the model to replace (kjk_index) or to copy (template)",
                g.name
            )
        })?;
        let template = ir.meshes.get(slot).ok_or_else(|| {
            format!(
                "the mesh {} names mesh {slot}, which the model does not have",
                g.name
            )
        })?;
        if template.skin.is_some() || template.dangly.is_some() || template.referenced {
            return Err(format!(
                "the mesh {} names mesh {slot}, which is skinned, dangly or referenced, so it cannot be replaced",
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
                "the mesh {} has the material {}, which is not the texture and lightmap of mesh {slot}",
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
            return Err(format!(
                "the mesh {} has a lightmap, but not every corner has a lightmap coordinate (a second UV set)",
                g.name
            ));
        }
        if is_add {
            check_added(g, texture, lightmap)?;
        }
        mesh.indices = g.indices.clone();
        if is_add {
            mesh.texture = opt(texture);
            mesh.lightmap = opt(lightmap).map(|name| name.to_ascii_lowercase());
            mesh.self_illum = [0.0; 3];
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
