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
//!
//! A file with `kjk_unbaked` on one of its meshes is drawn only without a
//! bake, by the same rules. So a mod can show solid geometry in one file
//! under a bake, and in another, made to look right beside KOTOR's own
//! meshes, under Classic lighting.
//!
//! When two files replace or hide the same mesh, the later one wins, and
//! this is reported. A file that gives a mesh back unchanged, as a
//! whole room written by `kjk export-room` does, does not count.
//!
//! Every file, of a room, a part or a model, may hold at most
//! `MOST_TRIANGLES` triangles, whatever the original's count is. The
//! ceiling only stops a file that is clearly a mistake, such as a raw
//! sculpt. A packed mod also keeps the limit of 32 MiB for each of its
//! files (`vfs::kjkm`), so a bigger file works only in a mod folder.
//!
//! An added mesh may carry how the area's wind moves it (`cloth_wind`), in
//! two attributes of its own. Only drawing reads them (`cloth_winds`).
//!
//! An added mesh may bring lighter versions of itself, which the game draws
//! where the camera is too far away to tell (`game_render`'s `room_lods`).
//! Each is a mesh of the same file with `kjk_lod`, such as
//! `{"of": "hull-a", "error_m": 0.02}`. `of` is the name of the added mesh,
//! and `error_m` says how far in metres the lighter surface lies from the
//! full one at most. A lighter version takes the texture and the lightmap of
//! its full mesh. In place of positions and texture coordinates of its own,
//! it may give the number of each of its corners among the full mesh's
//! (`_KJK_OF`), which makes the file much smaller. Only drawing reads it (`lighter_meshes`). Bakes and every
//! other reader of the room see the full mesh alone.
//!
//! A room's file or part may also be a text file, `rooms/<room>.toml` or
//! `rooms/<room>/<part>.toml`, that places models which many rooms share
//! (`shared_model`). It follows the same rules as a `.glb` in its place, and
//! `rooms/<room>.toml` is read after `rooms/<room>.glb`.
//!
//! An added mesh may name a lightmap that no mesh of the room's own model
//! names (`new_lightmaps`), such as a ground that had none. The game files
//! hold no picture of it, so only a bake can light it. A room with such a
//! lightmap is drawn replaced only under a bake (`Spawner`), and detail-bake
//! bakes it.

use std::collections::{BTreeMap, HashMap};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::{Arc, LazyLock, Mutex};

use asset_odyssey::model::{DanglyIr, Matrix, MeshIr, ModelIr, SkinIr, invert_rigid};
use bevy::log::{info, warn};

use crate::area_data::AreaData;
use crate::cloth_wind::ClothWind;
use crate::level_data::FileRevision;
use crate::moving_parts::Moves;
use crate::shared_model::{Group, Stand};
use crate::viewer::LruCache;

/// The most triangles one replacement file may hold.
pub const MOST_TRIANGLES: usize = 2_000_000;

/// The most bytes read of one replacement file: room for `MOST_TRIANGLES`
/// triangles that share no corners, at 144 bytes each, and the file's JSON.
pub(crate) const MOST_BYTES: u64 = MOST_TRIANGLES as u64 * 160;

/// A built replacement, by the revision of each of the files it was built
/// from.
type Built = (Vec<FileRevision>, Option<Drawn>);

/// The most built replacements that the cache keeps, and the most bytes that
/// their meshes take. The replacement used longest ago leaves first, so a
/// long session that visits many areas does not keep every area's
/// replacements. One remastered area's rooms take several hundred megabytes,
/// and a room that does not stay is built again at each question about it.
const CACHE_MOST: (usize, usize) = (4096, 1 << 30);

/// The replacements built so far, by their files' names, their model's name
/// and the print of its meshes (`model_print`).
static CACHE: LazyLock<Mutex<LruCache<String, Built>>> =
    LazyLock::new(|| Mutex::new(LruCache::new(CACHE_MOST.0, CACHE_MOST.1)));

/// Forgets the replacements built so far. A long bake that has read the rooms
/// it needs gives back their memory this way.
pub fn forget_built() {
    if let Ok(mut cache) = CACHE.lock() {
        *cache = LruCache::new(CACHE_MOST.0, CACHE_MOST.1);
    }
}

/// A replacement's meshes, and by the same index the generated trunks among
/// them, their lighter versions, how the wind moves them and how they move by
/// themselves.
#[derive(Clone)]
struct Drawn {
    meshes: Arc<Vec<MeshIr>>,
    trunks: Arc<Vec<Option<Trunk>>>,
    lighter: Arc<Vec<Vec<LighterMesh>>>,
    winds: Arc<Vec<Option<ClothWind>>>,
    moves: Arc<Vec<Option<Arc<Moves>>>>,
}

/// A mesh of a file, with the numbers of how the wind moves it
/// (`cloth_wind::REACH` and `cloth_wind::TILT`).
pub(crate) type FileMesh = (crate::model_glb::GlbMesh, (Vec<[f32; 4]>, Vec<[f32; 4]>));

/// The meshes of the `.glb` file `bytes`, without its walkmesh.
pub(crate) fn read_meshes(bytes: &[u8]) -> Result<Vec<FileMesh>, String> {
    let file = crate::model_glb::GlbFile::open(bytes)?;
    let fours = |key| file.fours(key).map(Vec::into_iter);
    let blown = fours(crate::cloth_wind::REACH)?.zip(fours(crate::cloth_wind::TILT)?);
    let mut glb: Vec<FileMesh> = file.meshes()?.into_iter().zip(blown).collect();
    glb.retain(|(g, _)| g.extras["kjk_walkmesh"].as_bool() != Some(true) && g.name != "WALKMESH");
    Ok(glb)
}

/// A lighter version of a mesh, drawn in its place from far away.
#[derive(Clone, Debug)]
pub struct LighterMesh {
    pub mesh: MeshIr,
    /// How far in metres its surface lies from the full mesh's at most.
    pub error_m: f32,
    /// How the wind moves it.
    pub wind: Option<ClothWind>,
}

/// The name of the mesh that `g` is a lighter version of, and its error in
/// metres, or `None` when `g` is no lighter version.
fn lighter_of(g: &crate::model_glb::GlbMesh) -> Result<Option<(String, f32)>, String> {
    let facts = &g.extras["kjk_lod"];
    if facts.is_null() {
        return Ok(None);
    }
    let of = facts["of"].as_str().ok_or_else(|| format!("{}: kjk_lod names no mesh (of)", g.name))?;
    let error_m = facts["error_m"].as_f64().unwrap_or(0.0) as f32;
    if !error_m.is_finite() || error_m <= 0.0 {
        return Err(format!("{}: kjk_lod needs an error_m over 0 metres", g.name));
    }
    Ok(Some((of.to_string(), error_m)))
}

/// A tree trunk that a generator made, as its mesh's extras (`kjk_trunk`)
/// and its corners (`_KJK_RISE_M`) describe it. The bark reads its texture
/// coordinates by these (`surface_bark::shaped`).
/// The bake gives a trunk's lightmap a finer texel than a room's.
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
    built(area_data, ir, is_room, true).map(|drawn| drawn.meshes)
}

/// How the wind moves the meshes that `draw_meshes` (with `baked`) or
/// `unbaked_meshes` gives for `ir`, by the same index. `None` when it moves
/// none of them.
pub fn cloth_winds(
    area_data: &AreaData,
    ir: &ModelIr,
    is_room: bool,
    baked: bool,
) -> Option<Arc<Vec<Option<ClothWind>>>> {
    let winds = built(area_data, ir, is_room, baked)?.winds;
    winds.iter().any(Option::is_some).then_some(winds)
}

/// How the meshes that `draw_meshes` (with `baked`) or `unbaked_meshes` gives
/// for room `ir` move by themselves (`moving_parts`), by the same index, each
/// in its mesh's own space. `None` when none does.
pub fn moving_parts(area_data: &AreaData, ir: &ModelIr, baked: bool) -> Option<Arc<Vec<Option<Arc<Moves>>>>> {
    let moves = built(area_data, ir, true, baked)?.moves;
    moves.iter().any(Option::is_some).then_some(moves)
}

/// The lighter versions of the meshes that `draw_meshes` (with `baked`) or
/// `unbaked_meshes` gives for `ir`, by the same index, each mesh's from the
/// closest to the full mesh to the farthest. `None` when it has none.
pub fn lighter_meshes(
    area_data: &AreaData,
    ir: &ModelIr,
    is_room: bool,
    baked: bool,
) -> Option<Arc<Vec<Vec<LighterMesh>>>> {
    let lighter = built(area_data, ir, is_room, baked)?.lighter;
    lighter.iter().any(|levels| !levels.is_empty()).then_some(lighter)
}

/// The generated trunks among the meshes `draw_meshes` gives for room `ir`,
/// by the same index, or `None` when it has none.
pub fn generated_trunks(area_data: &AreaData, ir: &ModelIr) -> Option<Arc<Vec<Option<Trunk>>>> {
    let trunks = built(area_data, ir, true, true)?.trunks;
    trunks.iter().any(Option::is_some).then_some(trunks)
}

/// The meshes room or model `ir` is drawn with where no bake lights the
/// area, as under Classic lighting: as `draw_meshes`, but with the room's
/// own file alone. A room's parts never apply there, so Classic lighting
/// draws a room as KOTOR did, or as its own file says. The files that a mod
/// also makes solid (`kjk_solid`) are the exception: they apply there too,
/// without their new lightmaps.
pub fn unbaked_meshes(area_data: &AreaData, ir: &ModelIr, is_room: bool) -> Option<Arc<Vec<MeshIr>>> {
    built(area_data, ir, is_room, false).map(|drawn| drawn.meshes)
}

/// Whether one of the meshes of the file `bytes` (a `.glb`) has the extra
/// `mark`: `kjk_solid` for geometry that a mod also makes solid,
/// `kjk_unbaked` for a file that is drawn only without a bake.
fn has_mark(bytes: &[u8], mark: &str) -> bool {
    let word = format!("\"{mark}\"");
    let Some(&[a, b, c, d]) = bytes.get(12..16) else {
        return false;
    };
    let Some(json) = bytes.get(20..) else {
        return false;
    };
    let length = json.len().min(u32::from_le_bytes([a, b, c, d]) as usize);
    json[..length].windows(word.len()).any(|at| at == word.as_bytes())
}

fn is_placements(file: &crate::level_data::ModFileRef) -> bool {
    file.path.to_ascii_lowercase().ends_with(".toml")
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

/// What a replacement file holds for the drawing that asks.
enum Found {
    /// A model of its own.
    WholeModel,
    /// Meshes for another drawing, with a bake or without one.
    LeftOut,
    Meshes { groups: Vec<Group>, solid: bool },
}

/// Reads one file of `built`. `own` tells the file of the whole room from its
/// parts.
fn read_file(
    area_data: &AreaData,
    file: &crate::level_data::ModFileRef,
    is_room: bool,
    with_parts: bool,
    own: bool,
) -> Result<Found, String> {
    let bytes = file.read_up_to(MOST_BYTES)?;
    // A `.glb` that names no mesh of the game's model is a model of its
    // own. The game already has it as a `.mdl` (`mod_assets`).
    if !is_room && mod_assets::is_whole_model(&bytes) {
        return Ok(Found::WholeModel);
    }
    let placements = is_placements(file).then(|| crate::shared_model::Placements::parse(&bytes)).transpose()?;
    let unbaked = placements.as_ref().map_or_else(|| has_mark(&bytes, "kjk_unbaked"), |p| p.unbaked);
    let solid = unbaked || placements.as_ref().map_or_else(|| has_mark(&bytes, "kjk_solid"), |p| p.solid);
    let wanted = if with_parts { !unbaked } else { own || solid };
    if !wanted {
        return Ok(Found::LeftOut);
    }
    let groups = match &placements {
        Some(placements) => placements.meshes(area_data)?,
        None => vec![(None, read_meshes(&bytes)?)],
    };
    Ok(Found::Meshes { groups, solid })
}

/// The meshes of room or model `ir` from its files, with all of the room's
/// parts when `with_parts`, else only with those marked `kjk_solid` or `kjk_unbaked` and
/// without a room file that only a bake can light.
fn built(area_data: &AreaData, ir: &ModelIr, is_room: bool, with_parts: bool) -> Option<Drawn> {
    let placements = is_room.then(|| area_data.room_placements(&ir.name)).flatten();
    let mut files: Vec<_> =
        area_data.replacement_file(&ir.name, is_room).into_iter().chain(placements).collect();
    let own_files = files.len();
    if is_room {
        files.extend(area_data.room_parts(&ir.name));
    }
    if files.is_empty() {
        return None;
    }
    let labels: Vec<String> = files.iter().map(|file| file.label()).collect();
    // Two models of the same name, such as a game's own and a mod's
    // override, fit a file differently, so the key holds the print of the
    // model's meshes. Each load gives a model another `ModelIr::id`, so the
    // key leaves that out. A model made in code has no identity, shares no
    // cache, and is fitted each time.
    let mut key = format!(
        "{}|{}|{with_parts}|{:016x}",
        labels.join(";"),
        ir.name.to_ascii_lowercase(),
        model_print(ir)
    );
    let mut stamps: Vec<FileRevision> = files.iter().map(|file| file.revision()).collect();
    if files.iter().any(|file| is_placements(file)) {
        for shared in area_data.shared_models() {
            key = format!("{key}|{}", shared.label());
            stamps.push(shared.revision());
        }
    }
    if ir.id != 0
        && let Ok(mut cache) = CACHE.lock()
        && let Some((when, hit)) = cache.get(&key)
        && *when == stamps
    {
        return hit.clone();
    }
    let kind = if is_room { "room" } else { "model" };
    let found = crate::wall_shape::on_all_cores(files.len(), 1, |at| {
        read_file(area_data, files[at], is_room, with_parts, at < own_files)
    });
    let mut fit = Fit::new(ir);
    let mut fitted = Vec::new();
    let mut tried = false;
    let mut whole_model = false;
    for (read, label) in found.into_iter().zip(&labels) {
        let read = read.and_then(|found| {
            let (groups, solid) = match found {
                Found::WholeModel => {
                    whole_model = true;
                    return Ok(false);
                }
                Found::LeftOut => return Ok(false),
                Found::Meshes { groups, solid } => (groups, solid),
            };
            if with_parts {
                return fit.take(groups, label).map(|()| true);
            }
            let first = fit.added.len();
            let before = (is_room && !solid).then(|| fit.clone());
            fit.take(groups, label)?;
            if let Some(before) = before
                && !new_lightmaps(ir, &fit.drawn()).is_empty()
            {
                fit = before;
                return Ok(false);
            }
            if solid {
                // With no bake, nothing lights a new lightmap.
                unlight(ir, &mut fit.added[first..]);
                for level in fit.lighter[first..].iter_mut().flatten() {
                    unlight(ir, std::slice::from_mut(&mut level.mesh));
                }
            }
            Ok(true)
        });
        tried |= !matches!(read, Ok(false));
        match read {
            Ok(true) => fitted.push(label.as_str()),
            Ok(false) => {}
            Err(why) => warn!("replacement: the file {label} is left out, because {why}."),
        }
    }
    let result = fit.done().inspect(|drawn| {
        info!(
            "replacement: the {kind} {} draws {} meshes from {}",
            ir.name,
            drawn.meshes.len(),
            fitted.join(", ")
        );
    });
    if result.is_none() && tried && !whole_model {
        warn!("replacement: no file of the {kind} {} fits, so the original is drawn", ir.name);
    }
    if ir.id != 0
        && let Ok(mut cache) = CACHE.lock()
    {
        let bytes = result.as_ref().map_or(0, drawn_byte_size);
        cache.insert(key, (stamps, result.clone()), bytes);
    }
    result
}

/// About how many bytes the meshes, their lighter versions and the trunks of
/// a replacement take.
fn drawn_byte_size(drawn: &Drawn) -> usize {
    let lighter = drawn.lighter.iter().flatten().map(|level| &level.mesh);
    let meshes: usize = (drawn.meshes.iter().chain(lighter))
        .map(crate::viewer::mesh_byte_size)
        .sum();
    let trunks: usize = (drawn.trunks.iter().flatten())
        .map(|trunk| size_of_val(trunk.rise_m.as_slice()) + size_of_val(trunk.root_tips.as_slice()))
        .sum();
    meshes + trunks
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
    /// The lighter versions of the meshes `added`, by index.
    lighter: Vec<Vec<LighterMesh>>,
    /// The generated trunks among `own` and among `added`, by index.
    trunks: (Vec<Option<Trunk>>, Vec<Option<Trunk>>),
    /// How the wind moves the meshes `added`, by index.
    winds: Vec<Option<ClothWind>>,
    /// How the meshes `added` move by themselves, by index.
    moves: Vec<Option<Arc<Moves>>>,
    /// The file that replaced or hid each of the model's own meshes.
    by: HashMap<usize, String>,
    /// How many files fitted.
    fitted: usize,
}

impl<'a> Fit<'a> {
    fn new(ir: &'a ModelIr) -> Fit<'a> {
        Fit {
            ir,
            own: ir.meshes.clone(),
            added: Vec::new(),
            lighter: Vec::new(),
            trunks: (vec![None; ir.meshes.len()], Vec::new()),
            winds: Vec::new(),
            moves: Vec::new(),
            by: HashMap::new(),
            fitted: 0,
        }
    }

    /// The room's own meshes as the files so far replace them, then the
    /// added ones.
    fn drawn(&self) -> Vec<MeshIr> {
        self.own.iter().chain(&self.added).cloned().collect()
    }

    /// What is drawn, or `None` when no file fitted.
    fn done(self) -> Option<Drawn> {
        let mut out = self.own;
        let mut lighter = vec![Vec::new(); out.len()];
        lighter.extend(self.lighter);
        let mut winds = vec![None; out.len()];
        winds.extend(self.winds);
        let mut moves = vec![None; out.len()];
        moves.extend(self.moves);
        out.extend(self.added);
        let (mut trunks, added) = self.trunks;
        trunks.extend(added);
        (self.fitted > 0).then(|| Drawn {
            meshes: Arc::new(out),
            trunks: Arc::new(trunks),
            lighter: Arc::new(lighter),
            winds: Arc::new(winds),
            moves: Arc::new(moves),
        })
    }

    /// The name of the node of mesh `mesh`.
    fn node_name(&self, mesh: &MeshIr) -> &str {
        self.ir
            .nodes
            .get(mesh.node)
            .map_or("", |node| node.name.as_str())
    }

    /// Fits the meshes of one file, named `label`, on what the files before
    /// it made. Each group of meshes is moved to where it stands. A file
    /// that does not fit changes nothing.
    fn take(&mut self, groups: Vec<Group>, label: &str) -> Result<(), String> {
        let triangles: usize = groups.iter().flat_map(|(_, group)| group).map(|(g, _)| g.indices.len() / 3).sum();
        if triangles > MOST_TRIANGLES {
            return Err(format!(
                "the file holds {triangles} triangles, and a replacement file may hold at most {MOST_TRIANGLES}"
            ));
        }
        let mut file = Fitted::default();
        for (stand, group) in groups {
            fit_meshes(self.ir, group, stand.as_ref(), &mut file)?;
            debug_assert_eq!(file.moves.len(), file.added.len());
        }
        // A file that gives a mesh back unchanged, as a whole room written
        // by `kjk export-room` does, does not claim it. A later file that
        // gives a changed mesh back as it was is not reported either.
        let changed = |slot: &usize| {
            let last = file.own.iter().rfind(|(at, ..)| at == slot);
            last.is_some_and(|(_, mesh, _)| !same_shape(mesh, &self.ir.meshes[*slot]))
        };
        let slots: Vec<usize> = file.own.iter().map(|(slot, ..)| *slot).filter(changed).collect();
        for slot in slots {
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
        for (slot, mesh, trunk) in file.own {
            self.own[slot] = mesh;
            self.trunks.0[slot] = trunk;
        }
        self.added.extend(file.added);
        self.lighter.extend(file.lighter);
        self.trunks.1.extend(file.trunks);
        self.winds.extend(file.winds);
        self.moves.extend(file.moves);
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

/// What one file gives a model.
#[derive(Default)]
struct Fitted {
    /// The meshes that take the place of the model's own, by their index,
    /// each with its facts as a generated trunk.
    own: Vec<(usize, MeshIr, Option<Trunk>)>,
    /// The meshes it adds, and by the same index their lighter versions,
    /// their facts as generated trunks, how the wind moves them and how they
    /// move by themselves.
    added: Vec<MeshIr>,
    lighter: Vec<Vec<LighterMesh>>,
    trunks: Vec<Option<Trunk>>,
    winds: Vec<Option<ClothWind>>,
    moves: Vec<Option<Arc<Moves>>>,
}

/// Fits the meshes `glb` of a file to the model `ir`: each mesh with
/// `kjk_index` takes the place of its mesh or hides it, and each with
/// `kjk_add` is added, with its lighter versions (`kjk_lod`). The meshes of a
/// shared model stand at `stand`, under the model's first node, and take no
/// settings from a mesh of its own.
fn fit_meshes(
    ir: &ModelIr,
    glb: Vec<FileMesh>,
    stand: Option<&Stand>,
    file: &mut Fitted,
) -> Result<(), String> {
    let first = file.added.len();
    let Fitted { own, added, lighter, trunks, winds, moves } = file;
    use crate::model_glb::{transform_dir, transform_point};
    let neutral = placed_mesh();
    // Where a point and a direction of the file lie in the mesh's own space.
    let point = |inv: &Matrix, p: [f32; 3]| transform_point(inv, stand.map_or(p, |stand| stand.point(p)));
    let dir = |inv: &Matrix, d: [f32; 3]| transform_dir(inv, stand.map_or(d, |stand| stand.dir(d)));
    let whole_way =
        |inv: &Matrix| stand.map_or(*inv, |stand| asset_odyssey::model::multiply(inv, &stand.matrix()));
    let mut levels = Vec::new();
    let mut full = Vec::with_capacity(glb.len());
    for g in glb {
        match lighter_of(&g.0)? {
            Some((of, error_m)) => levels.push((g, of, error_m)),
            None => full.push(g),
        }
    }
    let glb = full;
    // The added meshes of this file by name, for their lighter versions.
    let mut named: HashMap<String, usize> = HashMap::new();
    // Only the way of a movement is turned, not its length.
    let turned = |inv: &asset_odyssey::model::Matrix, v: [f32; 3]| {
        [0, 1, 2].map(|r| (0..3).map(|c| inv[r][c] * v[c]).sum())
    };
    let opt = |s: &str| (!s.is_empty()).then(|| s.to_string());
    for (g, blown) in glb {
        let g = &g;
        let n = g.positions.len();
        if g.indices.iter().any(|&i| i as usize >= n) || !g.indices.len().is_multiple_of(3) {
            return Err(format!(
                "the mesh {} has a triangle list that is not whole or that names a corner it does not have",
                g.name
            ));
        }
        let is_add = g.extras["kjk_add"].as_bool() == Some(true);
        let hides = !is_add && g.indices.is_empty();
        let slot = if stand.is_some() {
            Some(0)
        } else if is_add {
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
        let template = (stand.is_some().then_some(&neutral))
            .or_else(|| ir.meshes.get(slot))
            .ok_or_else(|| {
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
            .map(|p| point(&inv, *p))
            .collect();
        mesh.normals = (0..n)
            .map(|i| dir(&inv, g.normals.get(i).copied().unwrap_or([0.0, 0.0, 1.0])))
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
            mesh.texture = opt(&texture.to_ascii_lowercase());
            mesh.lightmap = opt(lightmap).map(|name| name.to_ascii_lowercase());
            mesh.self_illum = [0.0; 3];
            if stand.is_some() {
                mesh.alpha = g.extras["alpha"].as_f64().unwrap_or(1.0) as f32;
            }
            mesh.uv_scroll = None;
            named.insert(g.name.clone(), added.len());
            added.push(mesh);
            lighter.push(Vec::new());
            trunks.push(Trunk::of(g, &whole_way(&inv))?);
            winds.push(ClothWind::read(&g.name, n, blown, |v| turned(&whole_way(&inv), v))?);
            let own = stand.and_then(|stand| stand.moves_of(&g.name));
            moves.push(own.map(|own| Arc::new(own.in_space(&whole_way(&inv)))));
        } else {
            own.push((slot, mesh, Trunk::of(g, &whole_way(&inv))?));
        }
    }
    for ((g, blown), of, error_m) in levels {
        let index = *named
            .get(&of)
            .ok_or_else(|| format!("{}: the file adds no mesh {of}", g.name))?;
        let n = g.positions.len();
        if g.indices.iter().any(|&i| i as usize >= n) || !g.indices.len().is_multiple_of(3) {
            return Err(format!("{}: bad indices", g.name));
        }
        let mut mesh = added[index].clone();
        let whole = |given: usize, used: bool| !used || given == n;
        if g.normals.len() != n
            || !whole(g.uv1.len(), !mesh.uv1.is_empty())
            || !whole(g.uv2.len(), mesh.lightmap.is_some())
        {
            return Err(format!("{}: a corner lacks its normal or a texture coordinate", g.name));
        }
        let inv = (ir.nodes.get(mesh.node))
            .map_or(asset_odyssey::model::IDENTITY, |node| invert_rigid(&node.world));
        mesh.positions = g.positions.iter().map(|p| point(&inv, *p)).collect();
        mesh.normals = g.normals.iter().map(|v| dir(&inv, *v)).collect();
        mesh.uv2 = if g.uv2.len() == n { g.uv2 } else { vec![[0.0; 2]; n] };
        mesh.uv1 = if g.uv1.len() == n { g.uv1 } else { vec![[0.0; 2]; n] };
        mesh.indices = g.indices;
        let wind = ClothWind::read(&g.name, n, blown, |v| turned(&whole_way(&inv), v))?;
        // A larger copy of the model is off by more.
        let error_m = error_m * stand.map_or(1.0, |stand| stand.size as f32);
        lighter[index].push(LighterMesh { mesh, error_m, wind });
    }
    for levels in &mut lighter[first..] {
        levels.sort_by(|a, b| a.error_m.total_cmp(&b.error_m));
    }
    Ok(())
}

/// The settings of a shared model's mesh, before its points.
fn placed_mesh() -> MeshIr {
    MeshIr {
        node: 0,
        positions: Vec::new(),
        normals: Vec::new(),
        uv1: Vec::new(),
        uv2: Vec::new(),
        indices: Vec::new(),
        texture: None,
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model_glb::{GlbMesh, write_glb};
    use asset_odyssey::model::{IDENTITY, NodeIr};
    use serde_json::{Value, json};

    fn room() -> ModelIr {
        ModelIr {
            id: 0,
            name: "room".into(),
            supermodel: None,
            nodes: vec![NodeIr {
                name: "hull".into(),
                parent: None,
                translation: [0.0; 3],
                rotation: [0.0, 0.0, 0.0, 1.0],
                world: IDENTITY,
                animated: false,
            }],
            meshes: vec![MeshIr {
                node: 0,
                positions: vec![[0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
                normals: vec![[0.0, 0.0, 1.0]; 3],
                uv1: vec![[0.0; 2]; 3],
                uv2: Vec::new(),
                indices: vec![0, 1, 2],
                texture: Some("hull".into()),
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
            }],
            lights: Vec::new(),
            emitters: Vec::new(),
            animations: Vec::new(),
            animation_scale: 1.0,
            affected_by_fog: false,
            refusals: Vec::new(),
            folded: Vec::new(),
        }
    }

    /// A mesh of `triangles` triangles.
    fn mesh(name: &str, extras: Value, triangles: usize) -> GlbMesh {
        let corners = triangles * 3;
        GlbMesh {
            name: name.into(),
            material: "paint|light".into(),
            extras,
            positions: (0..corners).map(|i| [i as f32, (i % 3) as f32, 0.0]).collect(),
            normals: vec![[0.0, 0.0, 1.0]; corners],
            uv1: vec![[0.25; 2]; corners],
            uv2: vec![[0.75; 2]; corners],
            indices: (0..corners as u32).collect(),
            ..Default::default()
        }
    }

    fn fitted(meshes: &[GlbMesh]) -> Result<Vec<Vec<LighterMesh>>, String> {
        let ir = room();
        let mut fit = Fit::new(&ir);
        fit.take(vec![(None, read_meshes(&write_glb(meshes, json!({})))?)], "file")?;
        let drawn = fit.done().expect("the file fits");
        assert_eq!(drawn.meshes.len(), drawn.lighter.len());
        assert_eq!(drawn.meshes.len(), drawn.trunks.len());
        Ok(drawn.lighter.to_vec())
    }

    fn full(name: &str) -> GlbMesh {
        mesh(name, json!({"kjk_add": true, "template": 0}), 8)
    }

    fn lighter(name: &str, of: &str, error_m: f32, triangles: usize) -> GlbMesh {
        mesh(name, json!({"kjk_lod": {"of": of, "error_m": error_m}}), triangles)
    }

    #[test]
    fn lighter_versions_go_with_their_mesh_and_are_not_drawn_as_meshes() {
        let levels = fitted(&[
            lighter("b-far", "b", 0.2, 1),
            full("a"),
            full("b"),
            lighter("b-near", "b", 0.02, 4),
        ])
        .unwrap();
        assert_eq!(levels.len(), 3, "the room's own mesh, a and b");
        assert!(levels[0].is_empty() && levels[1].is_empty());
        let sizes: Vec<usize> = levels[2].iter().map(|l| l.mesh.indices.len() / 3).collect();
        assert_eq!(sizes, [4, 1], "from the closest to the full mesh to the farthest");
        assert_eq!(levels[2][0].mesh.texture.as_deref(), Some("paint"));
        assert_eq!(levels[2][0].mesh.lightmap.as_deref(), Some("light"));
    }

    #[test]
    fn a_lighter_version_that_fits_no_mesh_refuses_the_file() {
        assert!(fitted(&[full("a"), lighter("far", "c", 0.1, 1)]).is_err(), "no mesh c");
        assert!(fitted(&[full("a"), lighter("far", "a", 0.0, 1)]).is_err(), "no error");
    }

    /// A file of 16-bit numbers, whose lighter version names its corners
    /// among the full mesh's.
    #[test]
    fn a_packed_file_gives_the_same_corners() {
        let mut bin: Vec<u8> = Vec::new();
        for corner in [[-32767i16, 0, 0], [32767, 0, 0], [0, 32767, 0], [0, 0, 32767]] {
            for value in corner {
                bin.extend(value.to_le_bytes());
            }
            bin.extend([0, 0]);
        }
        for _ in 0..4 {
            for value in [0i16, 0, 32767, 0] {
                bin.extend(value.to_le_bytes());
            }
        }
        for corner in 0..4u16 {
            bin.extend((corner * 21845).to_le_bytes());
            bin.extend(0u16.to_le_bytes());
        }
        for value in [0u16, 1, 2, 0, 2, 3, 3, 1, 0, 0] {
            bin.extend(value.to_le_bytes());
        }
        let accessor = |view: usize, kind: &str, of: u32, count: usize, normalized: bool| {
            json!({"bufferView": view, "componentType": of, "type": kind, "count": count, "normalized": normalized})
        };
        let doc = json!({
            "asset": {"version": "2.0"},
            "nodes": [{"mesh": 0, "scale": [2.0, 4.0, 8.0], "translation": [10.0, 0.0, -1.0]}, {"mesh": 1}],
            "materials": [{"name": "paint|light"}],
            "meshes": [
                {"name": "a", "extras": {"kjk_add": true, "template": 0}, "primitives": [{
                    "attributes": {"POSITION": 0, "NORMAL": 1, "TEXCOORD_0": 2, "TEXCOORD_1": 2}, "indices": 3, "material": 0}]},
                {"name": "far", "extras": {"kjk_lod": {"of": "a", "error_m": 0.1}}, "primitives": [{
                    "attributes": {"_KJK_OF": 4, "NORMAL": 5}, "indices": 6, "material": 0}]},
            ],
            "accessors": [
                accessor(0, "VEC3", 5122, 4, true), accessor(1, "VEC3", 5122, 4, true),
                accessor(2, "VEC2", 5123, 4, true), accessor(3, "SCALAR", 5123, 6, false),
                accessor(4, "SCALAR", 5123, 3, false), accessor(1, "VEC3", 5122, 3, true),
                accessor(5, "SCALAR", 5123, 3, false),
            ],
            "bufferViews": [
                {"buffer": 0, "byteOffset": 0, "byteLength": 32, "byteStride": 8},
                {"buffer": 0, "byteOffset": 32, "byteLength": 32, "byteStride": 8},
                {"buffer": 0, "byteOffset": 64, "byteLength": 16},
                {"buffer": 0, "byteOffset": 80, "byteLength": 12},
                {"buffer": 0, "byteOffset": 92, "byteLength": 6},
                {"buffer": 0, "byteOffset": 80, "byteLength": 6},
            ],
            "buffers": [{"byteLength": bin.len()}],
        });
        let mut text = doc.to_string().into_bytes();
        text.resize(text.len().next_multiple_of(4), b' ');
        let mut file = Vec::new();
        for word in [u32::from_le_bytes(*b"glTF"), 2, (28 + text.len() + bin.len()) as u32, text.len() as u32] {
            file.extend(word.to_le_bytes());
        }
        file.extend(b"JSON");
        file.extend(&text);
        file.extend((bin.len() as u32).to_le_bytes());
        file.extend(b"BIN\0");
        file.extend(&bin);

        let ir = room();
        let mut fit = Fit::new(&ir);
        fit.take(vec![(None, read_meshes(&file).unwrap())], "file").unwrap();
        let Drawn { meshes: drawn, lighter, .. } = fit.done().unwrap();
        assert_eq!(drawn[1].positions, [[8.0, 0.0, -1.0], [12.0, 0.0, -1.0], [10.0, 4.0, -1.0], [10.0, 0.0, 7.0]]);
        assert_eq!(drawn[1].normals[0], [0.0, 0.0, 1.0]);
        let far = &lighter[1][0].mesh;
        assert_eq!(far.positions, [drawn[1].positions[3], drawn[1].positions[1], drawn[1].positions[0]]);
        assert_eq!(far.uv1, [drawn[1].uv1[3], drawn[1].uv1[1], drawn[1].uv1[0]]);
        assert_eq!(far.indices, [0, 1, 2]);
    }
}
