//! The shaped trees of an area (`bark_shape`), baked once into the bark's
//! mod folder (`surface/shapes/<area>-bark.bin`) and drawn from there.
//!
//! `kjk bake-bark` shapes every tree the bark takes and writes the result.
//! The game and kjk Studio read the file when the area loads and do no
//! shaping. The file is written as the rock walls' bake is (`wall_bake`):
//! each shaped mesh is keyed by a BLAKE3 hash of what it was made from.
//! Those are the bark's shape numbers and the bytes of its picture, the
//! bark's textures and mesh names, every room mesh in the game's space and
//! the walkable ground, and the mesh itself. A bake whose keys do not match
//! what the area loads now is stale. A tree the bake does not hold, as one a
//! room part changed, is drawn unshaped while the others are drawn from the
//! bake, so a part never takes the outline off the area's other trees. A
//! stale or missing bake is never drawn:
//! the trees are drawn as KOTOR's meshes with smoothed normals, and one loud
//! line in the log (and in kjk Studio's agent link) says why and how to bake
//! them again. A corner's `contact` holds its rise
//! (`surface_bark::BARK_RISE_M`).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Instant;

use asset_odyssey::model::MeshIr;
use bevy::math::{Mat4, Vec3};

use crate::bark_shape::{BarkShape, Heights, Walk};
use crate::surface_bark::Bark;
use crate::viewer::{AreaRooms, Placed, RoomView};
use crate::wall_bake::{AreaKey, Bake, Entry, Key};
use crate::wall_shape::RoomMesh;

/// The version of the shaping's output. Raise it with any change to
/// `bark_shape` that moves a corner, so every older bake turns stale.
pub const FORMAT: &str = "kjk bark shape 1";

const MAGIC: &[u8; 8] = b"KJKBARK1";

/// A stamp of the shaping code, `bark_shape.rs`, as `wall_bake`'s.
pub fn shaping_code() -> Key {
    static CODE: std::sync::LazyLock<Key> = std::sync::LazyLock::new(|| {
        let mut code = blake3::Hasher::new();
        for line in include_str!("bark_shape.rs").lines() {
            let line = line.split_once("//").map_or(line, |(code, _)| code).trim();
            if !line.is_empty() {
                code.update(line.as_bytes());
                code.update(b"\n");
            }
        }
        *code.finalize().as_bytes()
    });
    *CODE
}

/// The bake of `area` in the mod folder `root`.
pub fn file_in(root: &Path, area: &str) -> PathBuf {
    root.join("surface")
        .join("shapes")
        .join(format!("{}-bark.bin", area.to_ascii_lowercase()))
}

/// The shape `bark` asks for, or none when it asks for no shaping.
pub fn shape_of(bark: &Bark) -> Option<BarkShape> {
    (bark.outline_m > 0.0).then_some(BarkShape {
        outline_m: bark.outline_m,
        near_piece_m: bark.near_piece_m,
        near_m: bark.near_m,
        far_piece_m: bark.far_piece_m,
        far_m: bark.far_m,
        tile_m: bark.rock.tile_m,
        up_stretch: bark.up_stretch,
    })
}

/// The hash of the bark's picture file, whose heights move the corners.
fn picture_key(bark: &Bark) -> Result<Key, String> {
    let bytes = std::fs::read(&bark.rock.picture)
        .map_err(|e| format!("{}: {e}", bark.rock.picture.display()))?;
    Ok(*blake3::hash(&bytes).as_bytes())
}

fn numbers_key(shape: &BarkShape, picture: &Key) -> Key {
    let mut h = blake3::Hasher::new();
    h.update(FORMAT.as_bytes());
    for n in [
        shape.outline_m,
        shape.near_piece_m,
        shape.near_m,
        shape.far_piece_m,
        shape.far_m,
        shape.tile_m,
        shape.up_stretch,
    ] {
        h.update(&n.to_bits().to_le_bytes());
    }
    h.update(picture);
    *h.finalize().as_bytes()
}

fn names_key(bark: &Bark) -> Key {
    let mut h = blake3::Hasher::new();
    for list in [&bark.rock.textures, &bark.meshes] {
        h.update(&(list.len() as u64).to_le_bytes());
        for t in list {
            h.update(&(t.len() as u64).to_le_bytes());
            h.update(t.to_ascii_lowercase().as_bytes());
        }
    }
    *h.finalize().as_bytes()
}

fn rooms_key(rooms: &[RoomView], models: &[Placed]) -> Key {
    let mut h = blake3::Hasher::new();
    for mesh in crate::wall_bake::room_meshes(rooms, models) {
        crate::wall_bake::hash_mesh(&mut h, &mesh);
    }
    for t in rooms.iter().flat_map(|room| room.floor.iter()) {
        for v in t.as_flattened() {
            h.update(&v.to_bits().to_le_bytes());
        }
    }
    *h.finalize().as_bytes()
}

/// The area's key for `bark`, its shape and its picture's hash.
fn area_key(
    bark: &Bark,
    shape: &BarkShape,
    picture: &Key,
    rooms: &[RoomView],
    models: &[Placed],
) -> AreaKey {
    AreaKey {
        numbers: numbers_key(shape, picture),
        textures: names_key(bark),
        rooms: rooms_key(rooms, models),
    }
}

/// A tree the bark takes: a room's own mesh, or a mod's replacement of it.
struct Tree {
    room: String,
    mesh: usize,
    part: MeshIr,
    to_game: Mat4,
}

fn trees(
    rooms: &[RoomView],
    models: &[Placed],
    area_data: &crate::area_data::AreaData,
    bark: &Bark,
) -> Vec<Tree> {
    let mut out = Vec::new();
    for placed in rooms
        .iter()
        .filter_map(|room| room.model)
        .map(|index| &models[index])
    {
        let rest = crate::scene::node_rest_transforms(&placed.ir.nodes);
        let frame = crate::scene::placement(placed);
        let replaced = crate::replacement::draw_meshes(area_data, &placed.ir, true);
        // A trunk a generator made has its outline in its mesh already.
        let generated = crate::replacement::generated_trunks(area_data, &placed.ir);
        let lists = std::iter::once((placed.ir.meshes.as_slice(), None))
            .chain(replaced.as_deref().map(|meshes| (meshes.as_slice(), generated.as_deref())));
        for (meshes, trunks) in lists {
            for (mesh, part) in meshes.iter().enumerate() {
                let node = placed.ir.nodes.get(part.node).map_or("", |n| n.name.as_str());
                if !bark.takes(part.texture.as_deref(), node) {
                    continue;
                }
                if trunks.is_some_and(|trunks| trunks.get(mesh).is_some_and(Option::is_some)) {
                    continue;
                }
                out.push(Tree {
                    room: placed.ir.name.to_ascii_lowercase(),
                    mesh,
                    part: part.clone(),
                    to_game: frame * rest.get(part.node).copied().unwrap_or(Mat4::IDENTITY),
                });
            }
        }
    }
    out
}

/// The heights of `bark`'s picture: its alpha, from 0 to 1.
fn heights_of(bark: &Bark) -> Result<Heights, String> {
    let picture = image::open(&bark.rock.picture)
        .map_err(|e| format!("{}: {e}", bark.rock.picture.display()))?
        .to_rgba8();
    let (w, h) = picture.dimensions();
    let values = picture.pixels().map(|p| f32::from(p[3]) / 255.0).collect();
    Ok(Heights::new(w as usize, h as usize, values))
}

/// What `bake` did.
pub struct Report {
    pub meshes: usize,
    pub corners: u64,
    pub triangles: u64,
    pub triangles_before: u64,
    /// For each tree: its room, its mesh's number, its triangles before and
    /// after, and how far its corners are from the walkable ground (the
    /// nearest, the median and the furthest).
    pub trees: Vec<(String, u32, usize, usize, [f32; 3])>,
}

/// Shapes the trees of `area` with the bark its files hold now.
pub fn bake(area: &AreaRooms) -> Result<(Bake, Report), String> {
    let started = Instant::now();
    let bark = area
        .area_data
        .bark()?
        .ok_or("no mod of the profile has a bark in its material file (surface/materials.toml)")?;
    let shape = shape_of(&bark).ok_or("the bark asks for no shaping (its outline_m is 0)")?;
    let picture = picture_key(&bark)?;
    let key = area_key(&bark, &shape, &picture, &area.rooms, &area.models);
    let heights = heights_of(&bark)?;
    let walk = Walk::new(
        area.rooms
            .iter()
            .flat_map(|room| room.floor.iter())
            .map(|t| t.map(Vec3::from_array))
            .collect(),
    );
    let mut seen = std::collections::HashSet::new();
    let trees: Vec<(Key, Tree)> = trees(&area.rooms, &area.models, &area.area_data, &bark)
        .into_iter()
        .map(|t| {
            let k = crate::wall_bake::mesh_key(
                &key,
                &RoomMesh {
                    part: &t.part,
                    to_game: t.to_game,
                },
            );
            (k, t)
        })
        .filter(|(k, _)| seen.insert(*k))
        .collect();
    if trees.is_empty() {
        return Err("no room mesh is a tree the bark takes".into());
    }
    let shaped = crate::wall_shape::on_all_cores(trees.len(), 1, |i| {
        let tree = &trees[i].1;
        let scale = crate::surface_bark::repeats_per_unit(&bark, &tree.part, tree.to_game)?;
        Some(crate::bark_shape::shape(
            &shape,
            &heights,
            &walk,
            &tree.part,
            tree.to_game,
            scale,
            crate::surface_bark::BARK_RISE_M,
        ))
    });
    let mut entries = HashMap::new();
    let (mut corners, mut triangles, mut before) = (0u64, 0u64, 0u64);
    let mut lines = Vec::new();
    for ((k, tree), shaped) in trees.iter().zip(shaped) {
        let Some(shaped) = shaped else {
            continue;
        };
        corners += shaped.mesh.positions.len() as u64;
        triangles += (shaped.mesh.indices.len() / 3) as u64;
        before += (tree.part.indices.len() / 3) as u64;
        lines.push((
            tree.room.clone(),
            tree.mesh as u32,
            tree.part.indices.len() / 3,
            shaped.mesh.indices.len() / 3,
            shaped.distances,
        ));
        entries.insert(
            *k,
            Entry {
                room: tree.room.clone(),
                mesh: tree.mesh as u32,
                positions: shaped.mesh.positions,
                normals: shaped.mesh.normals,
                uv1: shaped.mesh.uv1,
                uv2: shaped.mesh.uv2,
                indices: shaped.mesh.indices,
                contact: shaped.rise,
                kept_contact: Vec::new(),
            },
        );
    }
    let report = Report {
        meshes: entries.len(),
        corners,
        triangles,
        triangles_before: before,
        trees: lines,
    };
    let bake = Bake {
        key,
        took_ms: started.elapsed().as_millis() as u64,
        corners,
        entries,
        code: Some(shaping_code()),
    };
    Ok((bake, report))
}

/// The bytes of `bake`'s file.
pub fn encode(bake: &Bake) -> Vec<u8> {
    bake.encode_as(MAGIC, FORMAT)
}

/// The trees' shapes as an area draws them: from its bake, or none when
/// the bake is missing or stale.
pub struct BarkShapes {
    key: AreaKey,
    /// The hash of the bark's picture when the area loaded.
    picture: Key,
    bake: Option<Bake>,
    /// The line the log and kjk Studio show about the bake.
    pub note: String,
}

impl BarkShapes {
    /// The shapes of the trees of `area`, whose bark is `bark`, read from
    /// `file` when a mod has one. None when the bark asks for no shaping.
    /// Says in the log what it found.
    pub fn load(
        area: &str,
        bark: &Bark,
        rooms: &[RoomView],
        models: &[Placed],
        area_data: &crate::area_data::AreaData,
        file: Option<&Path>,
    ) -> Option<BarkShapes> {
        let started = Instant::now();
        let shape = shape_of(bark)?;
        let picture = match picture_key(bark) {
            Ok(k) => k,
            Err(why) => {
                bevy::log::warn!("bark: the trees are drawn unshaped: {why}");
                return None;
            }
        };
        let key = area_key(bark, &shape, &picture, rooms, models);
        let again = format!("Bake them with `kjk bake-bark {area} --profile PROFILE.toml`.");
        let mut missed = 0;
        let (bake, note) = match file {
            None => (
                None,
                format!(
                    "bark: {area} has no bark shape bake (surface/shapes/{area}-bark.bin in a mod): its trees are drawn unshaped. {again}"
                ),
            ),
            Some(file) => {
                let read = std::fs::read(file)
                    .map_err(|e| e.to_string())
                    .and_then(|bytes| Bake::decode_as(&bytes, MAGIC, FORMAT, "a bark shape bake"));
                match read {
                    Err(why) => (
                        None,
                        format!(
                            "bark: the bark shape bake {} does not read ({why}): the trees of {area} are drawn unshaped. {again}",
                            file.display()
                        ),
                    ),
                    Ok(bake) => {
                        let mut changed = Vec::new();
                        if bake.key.numbers != key.numbers {
                            changed.push("the bark's shape numbers, its picture or the shaping's version");
                        }
                        if bake.key.textures != key.textures {
                            changed.push("the bark's textures or mesh names");
                        }
                        if bake.key.rooms != key.rooms {
                            changed.push("the area's room meshes or walkable ground");
                        }
                        let missing = trees(rooms, models, area_data, bark)
                            .iter()
                            .filter(|t| {
                                !bake.entries.contains_key(&crate::wall_bake::mesh_key(
                                    &key,
                                    &RoomMesh {
                                        part: &t.part,
                                        to_game: t.to_game,
                                    },
                                ))
                            })
                            .count();
                        let summary = bake.summary();
                        if !changed.is_empty() {
                            (
                                None,
                                format!(
                                    "bark: the bark shape bake {} is stale ({summary}): {} changed since it was made. The trees of {area} are drawn unshaped. {again}",
                                    file.display(),
                                    changed.join(" and ")
                                ),
                            )
                        } else if cfg!(feature = "disk-shaders")
                            && bake.code.is_some_and(|code| code != shaping_code())
                        {
                            (
                                None,
                                format!(
                                    "bark: the bark shape bake {} is stale ({summary}): the shaping code (bark_shape.rs) changed since it was made. The trees of {area} are drawn unshaped. {again}",
                                    file.display()
                                ),
                            )
                        } else if missing > 0 {
                            missed = missing;
                            (
                                Some(bake),
                                format!(
                                    "bark: bark shape bake {}: {summary}. {missing} trees the area draws are not in it, as a room replacement changed them, so those trees are drawn unshaped and the others from the bake. {again}",
                                    file.display()
                                ),
                            )
                        } else {
                            let note = format!("bark: bark shape bake {}: {summary}", file.display());
                            (Some(bake), note)
                        }
                    }
                }
            }
        };
        if bake.is_some() && missed == 0 {
            bevy::log::info!("{note} (read in {:.2} s)", started.elapsed().as_secs_f64());
        } else {
            bevy::log::warn!("{note}");
        }
        Some(BarkShapes {
            key,
            picture,
            bake,
            note,
        })
    }

    /// The shaped tree `part` (`to_game` taking it to the game's space),
    /// from the bake, when it holds it and `bark`'s shape numbers are still
    /// those it was made with.
    pub fn entry(&self, bark: &Bark, part: &MeshIr, to_game: Mat4) -> Option<&Entry> {
        let bake = self.bake.as_ref()?;
        let shape = shape_of(bark)?;
        if numbers_key(&shape, &self.picture) != self.key.numbers {
            return None;
        }
        bake.entries
            .get(&crate::wall_bake::mesh_key(&self.key, &RoomMesh { part, to_game }))
    }

    /// The key under which the bake holds the shaped tree `part`.
    pub fn entry_key(&self, part: &MeshIr, to_game: Mat4) -> Key {
        crate::wall_bake::mesh_key(&self.key, &RoomMesh { part, to_game })
    }

    /// Whether the trees are drawn from a bake.
    pub fn baked(&self) -> bool {
        self.bake.is_some()
    }
}
