//! The shaped rock walls of an area, baked once into a mod folder
//! (`surface/shapes/<area>.bin`) and drawn from there.
//!
//! A bake can also be split into one file per room, in the folder
//! `surface/shapes/<area>/`. A mod packer refuses a single file over
//! 32 MiB, and the bake of a large area can pass that. Each room file is a
//! whole bake file that holds only that room's meshes, with the same area
//! key, so the split loses nothing. When a mod folder holds both forms, the
//! single file wins.
//!
//! The shaping (`wall_shape`) cuts every rock wall into small pieces and
//! pushes them into the rock. It is too slow to run while an area loads, so
//! `kjk bake-walls` runs it once and writes the result next to the rock's
//! material file. The game and kjk Studio read the file when the area loads
//! and do no shaping.
//!
//! The file says what it was made from. Its area key is a BLAKE3 hash of
//! the shape's numbers, the rock's and the floor's textures, and every room
//! mesh in the game's space. Each shaped mesh carries a key of its own
//! input, so the meshes of a mod's room replacement are covered too. A bake
//! whose keys do not match what the area loads now is stale. A stale or
//! missing bake is never drawn: the walls are drawn unshaped, and one loud
//! line in the log (and in kjk Studio's agent link) says why and how to
//! bake them again.

mod heaps;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use asset_odyssey::model::MeshIr;
use bevy::math::{Mat4, Vec3};

use crate::surface_walls::Rock;
use crate::viewer::{AreaRooms, Placed, RoomView};
use crate::wall_shape::{AreaShape, Hold, RoomMesh, Shape};

/// The version of the shaping's output. Raise it with any change to
/// `wall_shape` that moves a corner, so every older bake turns stale.
pub const FORMAT: &str = "kjk wall shape 3";

/// A stamp of the shaping code, `wall_shape.rs`: a hash of its text without
/// its comments and blank space. A bake carries the stamp of the code that
/// made it (`Bake::code`). A development build, which reads its shaders from
/// disk, treats a bake made by other shaping code as stale, so an edit of
/// the shaping shows. A player's build ignores the stamp, and a bake stays
/// valid for it until `FORMAT` is raised. The shaping uses only `bevy::math`
/// and the standard library, so this file holds everything it does.
pub fn shaping_code() -> Key {
    static CODE: std::sync::LazyLock<Key> = std::sync::LazyLock::new(|| {
        let mut code = blake3::Hasher::new();
        for line in include_str!("wall_shape.rs").lines() {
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

const MAGIC: &[u8; 8] = b"KJKWALL1";

/// A BLAKE3 hash.
pub type Key = [u8; 32];

/// The bake of `area` in the mod folder `root`.
pub fn file_in(root: &Path, area: &str) -> PathBuf {
    root.join("surface")
        .join("shapes")
        .join(format!("{}.bin", area.to_ascii_lowercase()))
}

/// The folder of `area`'s bake split one file per room, in the mod folder
/// `root`.
pub fn room_folder_in(root: &Path, area: &str) -> PathBuf {
    root.join("surface")
        .join("shapes")
        .join(area.to_ascii_lowercase())
}

/// The files of `area`'s bake in the mod folder `root`: its single file, or
/// else every room file of its room folder, in name order. Empty when the
/// folder has neither.
pub fn files_in(root: &Path, area: &str) -> Vec<PathBuf> {
    let single = file_in(root, area);
    if single.is_file() {
        return vec![single];
    }
    let Ok(read) = std::fs::read_dir(room_folder_in(root, area)) else {
        return Vec::new();
    };
    let mut files: Vec<PathBuf> = read
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| path.is_file() && path.extension().is_some_and(|e| e == "bin"))
        .collect();
    files.sort();
    files
}

/// The file name, without `.bin`, that a room's meshes go into when a bake
/// is split per room: the room's name in lower case, with any character
/// other than a letter, a digit, `-` or `_` turned into `_`.
pub fn room_file_stem(room: &str) -> String {
    let stem: String = room
        .to_ascii_lowercase()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if stem.is_empty() { "_".into() } else { stem }
}

/// The shape the rock asks for, or none when it asks for no shaping.
pub fn shape_of(rock: &Rock) -> Option<Shape> {
    (rock.shape_depth_m > 0.0).then_some(Shape {
        depth: rock.shape_depth_m,
        size: rock.shape_size_m,
        layer: rock.shape_layer_m,
        step: rock.shape_step_m,
        bank_width: rock.bank_width_m,
        bank_height: rock.bank_height_m,
    })
}

/// What an area's bake was made from, each part hashed apart, so a stale
/// bake can say which part changed.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct AreaKey {
    pub numbers: Key,
    pub textures: Key,
    pub rooms: Key,
}

impl AreaKey {
    /// The key of shaping with `shape` the walls of `textures` among
    /// `rooms`, whose foot blends into the floor of `floor`.
    pub fn of<'a>(
        shape: Shape,
        textures: &[String],
        floor: &[String],
        rooms: impl Iterator<Item = RoomMesh<'a>>,
    ) -> AreaKey {
        let mut numbers = blake3::Hasher::new();
        numbers.update(FORMAT.as_bytes());
        for n in [
            shape.depth,
            shape.size,
            shape.layer,
            shape.step,
            shape.bank_width,
            shape.bank_height,
        ] {
            numbers.update(&n.to_bits().to_le_bytes());
        }
        let mut names = blake3::Hasher::new();
        for list in [textures, floor] {
            names.update(&(list.len() as u64).to_le_bytes());
            for t in list {
                put_str(&mut names, &t.to_ascii_lowercase());
            }
        }
        let mut meshes = blake3::Hasher::new();
        for room in rooms {
            hash_mesh(&mut meshes, &room);
        }
        AreaKey {
            numbers: *numbers.finalize().as_bytes(),
            textures: *names.finalize().as_bytes(),
            rooms: *meshes.finalize().as_bytes(),
        }
    }

    // Only opt-in bakes depend on the extra shaping pass.
    fn heaped(mut self, amount: f32) -> Self {
        if amount > 0.0 {
            let mut h = blake3::Hasher::new();
            h.update(&self.numbers);
            h.update(b"soil heaps 1");
            h.update(&amount.to_le_bytes());
            self.numbers = *h.finalize().as_bytes();
        }
        self
    }

    /// The parts of `self` that differ from `other`, in words.
    fn changes(&self, other: &AreaKey) -> Vec<&'static str> {
        let mut changed = Vec::new();
        if self.numbers != other.numbers {
            changed.push("the rock's shape numbers, the shaping's version or the feet of the generated trunks");
        }
        if self.textures != other.textures {
            changed.push("the rock's or the floor's textures");
        }
        if self.rooms != other.rooms {
            changed.push("the area's room meshes");
        }
        changed
    }

    /// The key of the same shaping with the rock held around the trunks of
    /// `holds` (`wall_shape::Hold`). A bake of an area with no generated
    /// trunk keeps its old key.
    pub fn holding(mut self, holds: &[Hold]) -> AreaKey {
        if holds.is_empty() {
            return self;
        }
        let mut h = blake3::Hasher::new();
        h.update(&self.numbers);
        h.update(b"trunk holds");
        for hold in holds {
            for n in hold.foot.to_array().into_iter().chain(hold.axis.to_array()) {
                h.update(&n.to_bits().to_le_bytes());
            }
            h.update(&hold.radius.to_bits().to_le_bytes());
            h.update(&hold.fork.to_bits().to_le_bytes());
        }
        self.numbers = *h.finalize().as_bytes();
        self
    }

    pub fn all(&self) -> Key {
        let mut h = blake3::Hasher::new();
        for part in [&self.numbers, &self.textures, &self.rooms] {
            h.update(part);
        }
        *h.finalize().as_bytes()
    }
}

/// The key of shaping `mesh` in an area of key `area`.
pub fn mesh_key(area: &AreaKey, mesh: &RoomMesh) -> Key {
    let mut h = blake3::Hasher::new();
    h.update(&area.all());
    hash_mesh(&mut h, mesh);
    *h.finalize().as_bytes()
}

fn put_str(h: &mut blake3::Hasher, s: &str) {
    h.update(&(s.len() as u64).to_le_bytes());
    h.update(s.as_bytes());
}

pub(crate) fn hash_mesh(h: &mut blake3::Hasher, mesh: &RoomMesh) {
    for v in mesh.to_game.to_cols_array() {
        h.update(&v.to_bits().to_le_bytes());
    }
    let part = mesh.part;
    put_str(h, part.texture.as_deref().unwrap_or(""));
    h.update(&(part.positions.len() as u64).to_le_bytes());
    put_rows(h, &part.positions);
    h.update(&(part.normals.len() as u64).to_le_bytes());
    put_rows(h, &part.normals);
    for uv in [&part.uv1, &part.uv2] {
        h.update(&(uv.len() as u64).to_le_bytes());
        put_rows(h, uv);
    }
    h.update(&(part.indices.len() as u64).to_le_bytes());
    put_words(h, part.indices.iter().copied());
}

fn put_rows<const N: usize>(h: &mut blake3::Hasher, rows: &[[f32; N]]) {
    put_words(h, rows.as_flattened().iter().map(|v| v.to_bits()));
}

/// Hashes `words` in blocks, which blake3 works on many times faster than on
/// four bytes at a time. The hash is the same.
fn put_words(h: &mut blake3::Hasher, words: impl Iterator<Item = u32>) {
    let mut block = [0u8; 16 * 1024];
    let mut filled = 0;
    for word in words {
        block[filled..filled + 4].copy_from_slice(&word.to_le_bytes());
        filled += 4;
        if filled == block.len() {
            h.update(&block);
            filled = 0;
        }
    }
    h.update(&block[..filled]);
}

#[cfg(test)]
mod hash_tests {
    use super::*;

    #[test]
    fn blocks_hash_like_single_numbers() {
        for count in [0, 1, 1365, 1366, 4096, 9001] {
            let rows: Vec<[f32; 3]> = (0..count)
                .map(|i| [i as f32 * 0.37, -(i as f32), 1.0 / (i as f32 + 1.0)])
                .collect();
            let mut blocks = blake3::Hasher::new();
            put_rows(&mut blocks, &rows);
            let mut single = blake3::Hasher::new();
            for v in rows.as_flattened() {
                single.update(&v.to_bits().to_le_bytes());
            }
            assert_eq!(blocks.finalize(), single.finalize());
        }
    }
}

/// Every room mesh of a scene in the game's space, as the spawn places it.
pub fn room_meshes<'a>(rooms: &[RoomView], models: &'a [Placed]) -> Vec<RoomMesh<'a>> {
    let mut out = Vec::new();
    for placed in rooms
        .iter()
        .filter_map(|room| room.model)
        .map(|index| &models[index])
    {
        let rest = crate::scene::node_rest_transforms(&placed.ir.nodes);
        let frame = crate::scene::placement(placed);
        for part in &placed.ir.meshes {
            out.push(RoomMesh {
                part,
                to_game: frame * rest.get(part.node).copied().unwrap_or(Mat4::IDENTITY),
            });
        }
    }
    out
}

/// The feet of the trunks a generator made among `rooms`' meshes, in the
/// game's space, where the rock keeps KOTOR's place (`wall_shape::Hold`).
pub fn trunk_holds(
    rooms: &[RoomView],
    models: &[Placed],
    area_data: &crate::area_data::AreaData,
) -> Vec<Hold> {
    let mut out = Vec::new();
    for placed in rooms.iter().filter_map(|room| room.model).map(|index| &models[index]) {
        let Some(trunks) = crate::replacement::generated_trunks(area_data, &placed.ir) else {
            continue;
        };
        let Some(drawn) = crate::replacement::draw_meshes(area_data, &placed.ir, true) else {
            continue;
        };
        let rest = crate::scene::node_rest_transforms(&placed.ir.nodes);
        let frame = crate::scene::placement(placed);
        for (mesh, trunk) in drawn.iter().zip(trunks.iter()) {
            let Some((trunk, foot)) = trunk.as_ref().and_then(|t| t.foot.map(|f| (t, f))) else {
                continue;
            };
            let to_game = frame * rest.get(mesh.node).copied().unwrap_or(Mat4::IDENTITY);
            out.push(Hold {
                foot: to_game.transform_point3(Vec3::from_array(foot.at)),
                axis: to_game.transform_vector3(Vec3::from_array(foot.axis)).normalize_or(Vec3::Z),
                radius: trunk.girth_m / std::f32::consts::TAU,
                fork: foot.fork_m,
            });
        }
    }
    out
}

/// A rock wall mesh the spawn may shape: a room's own, or a mod's
/// replacement of it (`replacement`).
pub struct Candidate {
    pub room: String,
    pub mesh: usize,
    pub part: MeshIr,
    pub to_game: Mat4,
}

impl Candidate {
    pub fn room_mesh(&self) -> RoomMesh<'_> {
        RoomMesh {
            part: &self.part,
            to_game: self.to_game,
        }
    }
}

/// Every mesh of the rooms with one of `textures` (lower case), drawn as
/// the room's own or as its replacement, but those whose node name matches
/// one of `except`'s patterns (`surface_walls::excepted`).
pub fn candidates(
    rooms: &[RoomView],
    models: &[Placed],
    area_data: &crate::area_data::AreaData,
    textures: &[String],
    except: &[String],
) -> Vec<Candidate> {
    let mut out = Vec::new();
    for placed in rooms
        .iter()
        .filter_map(|room| room.model)
        .map(|index| &models[index])
    {
        let rest = crate::scene::node_rest_transforms(&placed.ir.nodes);
        let frame = crate::scene::placement(placed);
        let replaced = crate::replacement::draw_meshes(area_data, &placed.ir, true);
        let rock = |part: &MeshIr| {
            let node = placed.ir.nodes.get(part.node).map_or("", |n| n.name.as_str());
            crate::surface_walls::takes(textures, except, part.texture.as_deref(), node)
        };
        let lists = std::iter::once(placed.ir.meshes.as_slice())
            .chain(replaced.as_deref().map(Vec::as_slice));
        for meshes in lists {
            for (mesh, part) in meshes.iter().enumerate().filter(|(_, part)| rock(part)) {
                out.push(Candidate {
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

/// One shaped mesh of a bake.
pub struct Entry {
    /// The room and its mesh's number, for messages.
    pub room: String,
    pub mesh: u32,
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub uv1: Vec<[f32; 2]>,
    pub uv2: Vec<[f32; 2]>,
    pub indices: Vec<u32>,
    /// `wall_shape`'s contact of each shaped corner.
    pub contact: Vec<f32>,
    /// The contact of each corner of the mesh unshaped, for a spawn that
    /// keeps its shape (`AreaShape::contacts`).
    pub kept_contact: Vec<f32>,
}

/// An area's bake.
pub struct Bake {
    pub key: AreaKey,
    /// How long the shaping took, in milliseconds.
    pub took_ms: u64,
    pub corners: u64,
    pub entries: HashMap<Key, Entry>,
    /// The stamp of the shaping code that made it (`shaping_code`), or none
    /// for a bake made before bakes carried one.
    pub code: Option<Key>,
}

/// What `bake` did.
pub struct Report {
    pub meshes: usize,
    pub corners: u64,
    pub build_ms: f64,
    pub shape_ms: f64,
    pub searches_outside: usize,
}

/// The inputs of an area's shaping: the shape, the rock's textures, the
/// floor's, the room meshes and the candidates.
struct Inputs<'a> {
    shape: Shape,
    bank_heaps: f32,
    textures: Vec<String>,
    except: Vec<String>,
    floor: Vec<String>,
    rooms: Vec<RoomMesh<'a>>,
    candidates: Vec<Candidate>,
    holds: Vec<Hold>,
}

impl<'a> Inputs<'a> {
    fn of(
        rooms: &[RoomView],
        models: &'a [Placed],
        area_data: &crate::area_data::AreaData,
    ) -> Result<Inputs<'a>, String> {
        let rock = area_data
            .rock()?
            .ok_or("no mod of the profile has a rock material file (surface/materials.toml)")?;
        let shape =
            shape_of(&rock).ok_or("the rock asks for no shaping (its shape_depth_m is 0)")?;
        let textures: Vec<String> = rock
            .textures
            .iter()
            .map(|t| t.to_ascii_lowercase())
            .collect();
        Ok(Inputs {
            shape,
            bank_heaps: rock.bank_heaps,
            floor: area_data.ground().map_or_else(Vec::new, |g| g.textures),
            rooms: room_meshes(rooms, models),
            candidates: candidates(rooms, models, area_data, &textures, &rock.except),
            holds: trunk_holds(rooms, models, area_data),
            textures: rock.textures,
            except: rock.except,
        })
    }

    fn key(&self) -> AreaKey {
        let rooms = self.rooms.iter().map(|r| RoomMesh {
            part: r.part,
            to_game: r.to_game,
        });
        AreaKey::of(
            self.shape,
            &keyed(&self.textures, &self.except),
            &self.floor,
            rooms,
        )
        .holding(&self.holds)
        .heaped(self.bank_heaps)
    }

    /// The candidates by their key, each key once, in order.
    fn unique(&self, key: &AreaKey) -> Vec<(Key, &Candidate)> {
        let mut seen = std::collections::HashSet::new();
        self.candidates
            .iter()
            .map(|c| (mesh_key(key, &c.room_mesh()), c))
            .filter(|(k, _)| seen.insert(*k))
            .collect()
    }
}

/// The rock's textures as the bake's key holds them: its `textures`, then
/// each of its `except` patterns behind a `!`. A rock without exceptions
/// keeps the key it had before they existed.
pub fn keyed(textures: &[String], except: &[String]) -> Vec<String> {
    (textures.iter().cloned())
        .chain(except.iter().map(|e| format!("!{e}")))
        .collect()
}

/// The floor's textures: the ground system's, which the foot of a wall
/// blends into.
pub fn floor_textures(ground: Option<&crate::ground::AreaGround>) -> Vec<String> {
    ground.map_or_else(Vec::new, |g| g.ground.textures.clone())
}

/// The glow that lights the floors drawn with `floor` (the ground's
/// textures), when most of them, counted by their triangles, have no
/// lightmap of their own: their self-illumination, averaged by triangles.
/// KOTOR left some floors unbaked, such as `402dxn`'s corridor, and lit
/// them by that glow, while the rock walls around them have a lightmap.
/// `drawn` gives the meshes a room is drawn with where they are not its
/// model's own: a replacement that gives such floors a lightmap of their
/// own, drawn under a bake that lights it (`replacement::new_lightmaps`).
/// Those floors then count as baked. Counted by the model's own meshes,
/// they kept the soil bank at the walls' foot on the floors' dim glow,
/// and it showed as a dark trench beside the baked floor (Neon judge,
/// 2026-12-18).
pub fn floor_glow(
    floor: &[String],
    rooms: &[RoomView],
    models: &[Placed],
    drawn: &dyn Fn(&Placed) -> Option<std::sync::Arc<Vec<MeshIr>>>,
) -> Option<[f32; 3]> {
    let (mut baked, mut unbaked) = (0usize, 0usize);
    let mut glow = [0.0f64; 3];
    let placed_rooms = rooms
        .iter()
        .filter_map(|room| room.model)
        .map(|index| &models[index]);
    for placed in placed_rooms {
        let replaced = drawn(placed);
        let parts = replaced
            .as_deref()
            .map_or(placed.ir.meshes.as_slice(), |meshes| meshes.as_slice());
        for part in parts {
            let is_floor = part
                .texture
                .as_deref()
                .is_some_and(|t| floor.iter().any(|f| f.eq_ignore_ascii_case(t)));
            if !is_floor {
                continue;
            }
            let triangles = part.indices.len() / 3;
            if part.lightmap.is_some() && part.uv2.len() == part.positions.len() {
                baked += triangles;
            } else {
                unbaked += triangles;
                for (sum, c) in glow.iter_mut().zip(part.self_illum) {
                    *sum += f64::from(c) * triangles as f64;
                }
            }
        }
    }
    (unbaked > baked).then(|| glow.map(|sum| (sum / unbaked as f64) as f32))
}

/// Shapes the rock walls of `area` (`wall_shape`) into a bake.
pub fn bake(area: &AreaRooms) -> Result<(Bake, Report), String> {
    bake_rooms(&area.rooms, &area.models, &area.area_data)
}

/// Shapes the rock walls of the rooms `rooms`, drawn by `models`, with the
/// rock and the ground that `area_data`'s files hold now, into a bake.
pub fn bake_rooms(
    rooms: &[RoomView],
    models: &[Placed],
    area_data: &crate::area_data::AreaData,
) -> Result<(Bake, Report), String> {
    let started = Instant::now();
    let walk: Vec<[Vec3; 3]> = rooms
        .iter()
        .flat_map(|room| room.floor.iter())
        .map(|t| t.map(Vec3::from_array))
        .collect();
    let inputs = Inputs::of(rooms, models, area_data)?;
    let key = inputs.key();
    let unique = inputs.unique(&key);
    if unique.is_empty() {
        return Err("no room mesh has the rock's textures".into());
    }
    let targets: Vec<RoomMesh> = unique.iter().map(|(_, c)| c.room_mesh()).collect();
    let rooms = inputs.rooms.iter().map(|r| RoomMesh {
        part: r.part,
        to_game: r.to_game,
    });
    let area = AreaShape::build(
        inputs.shape,
        &inputs.textures,
        &inputs.floor,
        rooms,
        &targets,
    );
    let area = area.walkable(&walk).holding(inputs.holds.clone());
    let build_ms = started.elapsed().as_secs_f64() * 1000.0;
    let shaping = Instant::now();
    let mut shaped = area.shape_all(&targets);
    if inputs.bank_heaps > 0.0 && inputs.shape.bank_width > 0.0 {
        let scale = inputs.bank_heaps * inputs.shape.bank_height.min(0.55);
        for (wall, target) in shaped.iter_mut().zip(&targets) {
            heaps::displace(wall, target.to_game, scale);
        }
    }
    let kept: Vec<Vec<f32>> = targets
        .iter()
        .map(|t| area.contacts(t.part, t.to_game))
        .collect();
    let shape_ms = shaping.elapsed().as_secs_f64() * 1000.0;
    let mut entries = HashMap::new();
    let mut corners = 0u64;
    for (((k, candidate), shaped), kept_contact) in unique.iter().zip(shaped).zip(kept) {
        corners += shaped.mesh.positions.len() as u64;
        entries.insert(
            *k,
            Entry {
                room: candidate.room.clone(),
                mesh: candidate.mesh as u32,
                positions: shaped.mesh.positions,
                normals: shaped.mesh.normals,
                uv1: shaped.mesh.uv1,
                uv2: shaped.mesh.uv2,
                indices: shaped.mesh.indices,
                contact: shaped.contact,
                kept_contact,
            },
        );
    }
    let report = Report {
        meshes: entries.len(),
        corners,
        build_ms,
        shape_ms,
        searches_outside: area.searches_outside(),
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

impl Bake {
    /// The file's bytes: a magic word and a header, then each mesh
    /// compressed apart, its numbers in byte planes (all first bytes, then
    /// all second bytes, ...), which compress far better than whole numbers.
    pub fn encode(&self) -> Vec<u8> {
        let mut out = MAGIC.to_vec();
        put_bytes(&mut out, FORMAT.as_bytes());
        for part in [&self.key.numbers, &self.key.textures, &self.key.rooms] {
            out.extend_from_slice(part);
        }
        out.extend_from_slice(&self.took_ms.to_le_bytes());
        out.extend_from_slice(&self.corners.to_le_bytes());
        let mut keys: Vec<&Key> = self.entries.keys().collect();
        keys.sort();
        out.extend_from_slice(&(keys.len() as u32).to_le_bytes());
        let packed = crate::wall_shape::on_all_cores(keys.len(), 1, |i| {
            let e = &self.entries[keys[i]];
            let mut w = Vec::new();
            put_bytes(&mut w, e.room.as_bytes());
            w.extend_from_slice(&e.mesh.to_le_bytes());
            if let Some(packed) = pack_mesh(e) {
                w.push(MESH_PACKED);
                w.extend_from_slice(&packed);
                return miniz_oxide::deflate::compress_to_vec(&w, DEFLATE_LEVEL);
            }
            w.push(MESH_LISTS);
            put_steps(&mut w, e.positions.as_flattened(), 3, POSITION_STEPS);
            put_normals(&mut w, &e.normals);
            put_steps(&mut w, e.uv1.as_flattened(), 2, UV_STEPS);
            put_steps(&mut w, e.uv2.as_flattened(), 2, LIGHTMAP_STEPS);
            put_ints(&mut w, e.indices.iter().map(|&i| i as i32), 1);
            put_steps(&mut w, &e.contact, 1, CONTACT_STEPS);
            put_steps(&mut w, &e.kept_contact, 1, CONTACT_STEPS);
            miniz_oxide::deflate::compress_to_vec(&w, DEFLATE_LEVEL)
        });
        for (k, body) in keys.into_iter().zip(packed) {
            out.extend_from_slice(k);
            put_bytes(&mut out, &body);
        }
        // The stamp comes last, so a build that reads no stamp reads the
        // bake as before.
        if let Some(code) = &self.code {
            out.extend_from_slice(code);
        }
        out
    }

    /// The bake in `bytes`, or why it does not read.
    pub fn decode(bytes: &[u8]) -> Result<Bake, String> {
        let body = bytes
            .strip_prefix(MAGIC)
            .ok_or("it is not a wall shape bake")?;
        let mut r = Reader { bytes: body, at: 0 };
        let format = String::from_utf8_lossy(r.bytes()?).into_owned();
        if format != FORMAT {
            return Err(format!(
                "it was made by another version of the shaping (`{format}`; this build draws `{FORMAT}`)"
            ));
        }
        let key = AreaKey {
            numbers: r.key()?,
            textures: r.key()?,
            rooms: r.key()?,
        };
        let took_ms = r.u64()?;
        let corners = r.u64()?;
        let count = r.u32()?;
        let mut packed = Vec::with_capacity(count as usize);
        for _ in 0..count {
            packed.push((r.key()?, r.bytes()?));
        }
        let code = r.key().ok();
        let entries = crate::wall_shape::on_all_cores(packed.len(), 1, |i| {
            let raw = miniz_oxide::inflate::decompress_to_vec(packed[i].1)
                .map_err(|e| format!("a mesh does not decompress: {e:?}"))?;
            let mut r = Reader { bytes: &raw, at: 0 };
            let room = String::from_utf8_lossy(r.bytes()?).into_owned();
            let mesh = r.u32()?;
            match r.take(1)?[0] {
                MESH_PACKED => return Ok((packed[i].0, unpack_mesh(&mut r, room, mesh)?)),
                MESH_LISTS => {}
                other => return Err(format!("a mesh is of an unknown kind ({other})")),
            }
            Ok::<_, String>((
                packed[i].0,
                Entry {
                    room,
                    mesh,
                    positions: r.steps(3, POSITION_STEPS)?.as_chunks::<3>().0.to_vec(),
                    normals: r.normals()?,
                    uv1: r.steps(2, UV_STEPS)?.as_chunks::<2>().0.to_vec(),
                    uv2: r.steps(2, LIGHTMAP_STEPS)?.as_chunks::<2>().0.to_vec(),
                    indices: r.ints(1)?.into_iter().map(|i| i as u32).collect(),
                    contact: r.steps(1, CONTACT_STEPS)?,
                    kept_contact: r.steps(1, CONTACT_STEPS)?,
                },
            ))
        })
        .into_iter()
        .collect::<Result<HashMap<_, _>, _>>()?;
        Ok(Bake {
            key,
            took_ms,
            corners,
            entries,
            code,
        })
    }

    /// The bake's numbers, for the log: its meshes, corners and time.
    pub fn summary(&self) -> String {
        format!(
            "{} meshes and {} corners, shaped in {:.1} s",
            self.entries.len(),
            self.corners,
            self.took_ms as f64 / 1000.0
        )
    }

    /// The bake file `bytes` split into one file per room, each named by
    /// `room_file_stem`, in name order. Each mesh keeps its bytes exactly.
    /// Every room file carries the whole bake's header (its key, time and
    /// corner count) and its code stamp, so `merge` can check that the room
    /// files belong together.
    pub fn split_rooms(bytes: &[u8]) -> Result<Vec<(String, Vec<u8>)>, String> {
        let body = bytes
            .strip_prefix(MAGIC)
            .ok_or("it is not a wall shape bake")?;
        let mut r = Reader { bytes: body, at: 0 };
        let format = r.bytes()?;
        if format != FORMAT.as_bytes() {
            return Err(format!(
                "it was made by another version of the shaping (`{}`; this build splits `{FORMAT}`)",
                String::from_utf8_lossy(format)
            ));
        }
        let header_start = r.at;
        r.take(3 * 32 + 8 + 8)?;
        let header = &body[header_start..r.at];
        let count = r.u32()?;
        let mut rooms: std::collections::BTreeMap<String, Vec<(Key, &[u8])>> =
            std::collections::BTreeMap::new();
        for _ in 0..count {
            let key = r.key()?;
            let packed = r.bytes()?;
            let raw = miniz_oxide::inflate::decompress_to_vec(packed)
                .map_err(|e| format!("a mesh does not decompress: {e:?}"))?;
            let room = String::from_utf8_lossy(Reader { bytes: &raw, at: 0 }.bytes()?).into_owned();
            rooms
                .entry(room_file_stem(&room))
                .or_default()
                .push((key, packed));
        }
        let code = r.key().ok();
        Ok(rooms
            .into_iter()
            .map(|(stem, meshes)| {
                let mut out = MAGIC.to_vec();
                put_bytes(&mut out, FORMAT.as_bytes());
                out.extend_from_slice(header);
                out.extend_from_slice(&(meshes.len() as u32).to_le_bytes());
                for (key, packed) in meshes {
                    out.extend_from_slice(&key);
                    put_bytes(&mut out, packed);
                }
                if let Some(code) = &code {
                    out.extend_from_slice(code);
                }
                (stem, out)
            })
            .collect())
    }

    /// One bake from the room files of a split bake (`split_rooms`), or why
    /// they do not belong together: they must share their area key, time,
    /// corner count and code stamp, and no mesh may be in two of them.
    pub fn merge(parts: Vec<Bake>) -> Result<Bake, String> {
        let mut parts = parts.into_iter();
        let mut whole = parts.next().ok_or("it has no room files")?;
        for part in parts {
            if part.key != whole.key
                || part.took_ms != whole.took_ms
                || part.corners != whole.corners
                || part.code != whole.code
            {
                return Err("its room files come from different bakes".into());
            }
            for (key, entry) in part.entries {
                if whole.entries.insert(key, entry).is_some() {
                    return Err("a mesh is in two of its room files".into());
                }
            }
        }
        Ok(whole)
    }

    /// The bake in the files `files`: one bake file, or the room files of a
    /// split bake, merged.
    pub fn read_files(files: &[PathBuf]) -> Result<Bake, String> {
        let parts = files
            .iter()
            .map(|file| {
                std::fs::read(file)
                    .map_err(|e| e.to_string())
                    .and_then(|bytes| Bake::decode(&bytes))
                    .map_err(|why| format!("{}: {why}", file.display()))
            })
            .collect::<Result<Vec<_>, _>>()?;
        Bake::merge(parts)
    }
}

/// How `files` are named in the log: the one file's path, or the room
/// folder and its count of room files.
fn shown(files: &[PathBuf]) -> String {
    match files {
        [one] => one.display().to_string(),
        many => format!(
            "{} ({} room files)",
            many.first()
                .and_then(|f| f.parent())
                .map_or_else(String::new, |p| p.display().to_string()),
            many.len()
        ),
    }
}

// Format 3 stores each number only as finely as it matters: a corner's
// place to a quarter of a millimetre, a texture coordinate to 1/4096 of a
// repeat, a lightmap coordinate to 1/65536, the soil's contact to 1/65536,
// and a normal in two 16-bit numbers (octahedral). Each number is a whole
// count of those steps, written as its difference from the same number of
// the corner before, so neighbours that lie close write small numbers,
// which compress far better. A list that does not fit the steps is written
// whole, as format 2 wrote it.

/// How hard deflate works on each mesh, from 1 to 10.
const DEFLATE_LEVEL: u8 = 9;
/// Steps a metre for a corner's place.
const POSITION_STEPS: f32 = 4096.0;
/// Steps a repeat for a texture coordinate.
const UV_STEPS: f32 = 4096.0;
/// Steps across a lightmap.
const LIGHTMAP_STEPS: f32 = 65536.0;
/// Steps from no contact with the soil to full contact.
const CONTACT_STEPS: f32 = 65536.0;
/// The largest count of steps a list may hold, so its differences stay
/// within an `i32`.
const MOST_STEPS: f32 = (1 << 29) as f32;

/// A mesh written by `pack_mesh`.
const MESH_PACKED: u8 = 2;
/// A mesh written as lists (`put_steps`), when it does not fit `pack_mesh`.
const MESH_LISTS: u8 = 1;

/// One corner of a shaped mesh in steps, for meshoptimizer's vertex codec.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct PackedCorner {
    at: [i32; 3],
    normal: [i16; 2],
    uv1: [i32; 2],
    uv2: [i32; 2],
    contact: u16,
    spare: u16,
}

/// Whether the mesh has texture coordinates (bit 0) and lightmap
/// coordinates (bit 1).
const HAS_UV1: u8 = 1;
const HAS_UV2: u8 = 2;

/// `e` packed with meshoptimizer's codecs (Kapoulkine, "meshoptimizer",
/// vertex and index buffer compression): its corners as `PackedCorner`s
/// and its triangles, which the shaping put in the vertex cache's order
/// (`wall_shape::simplify`). None when a number does not fit its steps, a
/// normal is not of unit length, or a list is not one a corner.
fn pack_mesh(e: &Entry) -> Option<Vec<u8>> {
    let n = e.positions.len();
    let fits = |v: f32, steps: f32| v.is_finite() && (v * steps).abs() < MOST_STEPS;
    let unit = |p: &[f32; 3]| {
        let len = Vec3::from_array(*p).length();
        len.is_finite() && (len - 1.0).abs() < 1.0e-3
    };
    let ok = e.normals.len() == n
        && e.contact.len() == n
        && (e.uv1.is_empty() || e.uv1.len() == n)
        && (e.uv2.is_empty() || e.uv2.len() == n)
        && e.positions
            .as_flattened()
            .iter()
            .all(|&v| fits(v, POSITION_STEPS))
        && e.uv1.as_flattened().iter().all(|&v| fits(v, UV_STEPS))
        && e.uv2
            .as_flattened()
            .iter()
            .all(|&v| fits(v, LIGHTMAP_STEPS))
        && e.contact.iter().all(|&c| (0.0..=1.0).contains(&c))
        && e.normals.iter().all(unit)
        && e.indices.len().is_multiple_of(3)
        && e.indices.iter().all(|&i| (i as usize) < n);
    if !ok {
        return None;
    }
    let step = |v: f32, steps: f32| (v * steps).round() as i32;
    let corners: Vec<PackedCorner> = (0..n)
        .map(|i| {
            let [x, y] = octahedral(Vec3::from_array(e.normals[i]));
            let p = e.positions[i];
            let uv1 = e.uv1.get(i).copied().unwrap_or([0.0; 2]);
            let uv2 = e.uv2.get(i).copied().unwrap_or([0.0; 2]);
            PackedCorner {
                at: p.map(|v| step(v, POSITION_STEPS)),
                normal: [(x * 32767.0).round() as i16, (y * 32767.0).round() as i16],
                uv1: uv1.map(|v| step(v, UV_STEPS)),
                uv2: uv2.map(|v| step(v, LIGHTMAP_STEPS)),
                contact: (e.contact[i] * 65535.0).round() as u16,
                spare: 0,
            }
        })
        .collect();
    let vertices = meshopt::encode_vertex_buffer(&corners).ok()?;
    let indices = meshopt::encode_index_buffer(&e.indices, n).ok()?;
    let mut w = Vec::new();
    w.push(if e.uv1.is_empty() { 0 } else { HAS_UV1 } | if e.uv2.is_empty() { 0 } else { HAS_UV2 });
    w.extend_from_slice(&(n as u32).to_le_bytes());
    w.extend_from_slice(&(e.indices.len() as u32).to_le_bytes());
    put_bytes(&mut w, &vertices);
    put_bytes(&mut w, &indices);
    put_steps(&mut w, &e.kept_contact, 1, CONTACT_STEPS);
    Some(w)
}

/// The mesh `pack_mesh` wrote.
fn unpack_mesh(r: &mut Reader, room: String, mesh: u32) -> Result<Entry, String> {
    let has = r.take(1)?[0];
    let n = r.u32()? as usize;
    let index_count = r.u32()? as usize;
    let corners: Vec<PackedCorner> = meshopt::decode_vertex_buffer(r.bytes()?, n)
        .map_err(|e| format!("a mesh's corners do not decode: {e:?}"))?;
    let indices: Vec<u32> = meshopt::decode_index_buffer(r.bytes()?, index_count)
        .map_err(|e| format!("a mesh's triangles do not decode: {e:?}"))?;
    if indices.iter().any(|&i| i as usize >= n) {
        return Err("a mesh's triangle names a corner it does not have".into());
    }
    let kept_contact = r.steps(1, CONTACT_STEPS)?;
    let unstep = |v: i32, steps: f32| v as f32 / steps;
    Ok(Entry {
        room,
        mesh,
        positions: corners
            .iter()
            .map(|c| c.at.map(|v| unstep(v, POSITION_STEPS)))
            .collect(),
        normals: corners
            .iter()
            .map(|c| {
                unfold_octahedral([c.normal[0] as f32 / 32767.0, c.normal[1] as f32 / 32767.0])
                    .to_array()
            })
            .collect(),
        uv1: if has & HAS_UV1 != 0 {
            corners
                .iter()
                .map(|c| c.uv1.map(|v| unstep(v, UV_STEPS)))
                .collect()
        } else {
            Vec::new()
        },
        uv2: if has & HAS_UV2 != 0 {
            corners
                .iter()
                .map(|c| c.uv2.map(|v| unstep(v, LIGHTMAP_STEPS)))
                .collect()
        } else {
            Vec::new()
        },
        indices,
        contact: corners.iter().map(|c| c.contact as f32 / 65535.0).collect(),
        kept_contact,
    })
}

/// A list written whole, as bits in byte planes.
const LIST_WHOLE: u8 = 0;
/// A list written as differences of whole counts of steps.
const LIST_STEPS: u8 = 1;

fn zigzag(v: i32) -> u32 {
    ((v << 1) ^ (v >> 31)) as u32
}

fn unzigzag(u: u32) -> i32 {
    ((u >> 1) as i32) ^ -((u & 1) as i32)
}

/// `values`, rows of `n` numbers, each written as its difference from the
/// same number of the row before.
fn put_ints(w: &mut Vec<u8>, values: impl Iterator<Item = i32>, n: usize) {
    let mut before = vec![0i32; n];
    let diffs: Vec<u32> = values
        .enumerate()
        .map(|(k, v)| {
            let d = v.wrapping_sub(before[k % n]);
            before[k % n] = v;
            zigzag(d)
        })
        .collect();
    put_planes(w, diffs.iter().copied());
}

/// `values`, rows of `n` numbers, as whole counts of 1/`steps`, or whole
/// when one does not fit.
fn put_steps(w: &mut Vec<u8>, values: &[f32], n: usize, steps: f32) {
    if values
        .iter()
        .all(|v| v.is_finite() && (v * steps).abs() < MOST_STEPS)
    {
        w.push(LIST_STEPS);
        put_ints(w, values.iter().map(|v| (v * steps).round() as i32), n);
    } else {
        w.push(LIST_WHOLE);
        put_planes(w, values.iter().map(|v| v.to_bits()));
    }
}

/// `normals` packed in two 16-bit numbers each (octahedral), or whole when
/// one is not of unit length.
fn put_normals(w: &mut Vec<u8>, normals: &[[f32; 3]]) {
    let unit = |n: &[f32; 3]| {
        let len = Vec3::from_array(*n).length();
        len.is_finite() && (len - 1.0).abs() < 1.0e-3
    };
    if normals.iter().all(unit) {
        w.push(LIST_STEPS);
        put_ints(
            w,
            normals.iter().flat_map(|n| {
                let [x, y] = octahedral(Vec3::from_array(*n));
                [(x * 32767.0).round() as i32, (y * 32767.0).round() as i32]
            }),
            2,
        );
    } else {
        w.push(LIST_WHOLE);
        put_planes(w, normals.as_flattened().iter().map(|v| v.to_bits()));
    }
}

/// A unit vector folded onto the square from -1 to 1 (Cigolle and others,
/// "A Survey of Efficient Representations for Independent Unit Vectors").
fn octahedral(n: Vec3) -> [f32; 2] {
    let n = n / (n.x.abs() + n.y.abs() + n.z.abs());
    let sign = |v: f32| if v < 0.0 { -1.0 } else { 1.0 };
    if n.z >= 0.0 {
        [n.x, n.y]
    } else {
        [(1.0 - n.y.abs()) * sign(n.x), (1.0 - n.x.abs()) * sign(n.y)]
    }
}

/// The unit vector `octahedral` folded.
fn unfold_octahedral([x, y]: [f32; 2]) -> Vec3 {
    let z = 1.0 - x.abs() - y.abs();
    let sign = |v: f32| if v < 0.0 { -1.0 } else { 1.0 };
    let (x, y) = if z < 0.0 {
        ((1.0 - y.abs()) * sign(x), (1.0 - x.abs()) * sign(y))
    } else {
        (x, y)
    };
    Vec3::new(x, y, z).normalize()
}

fn put_bytes(w: &mut Vec<u8>, bytes: &[u8]) {
    w.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
    w.extend_from_slice(bytes);
}

/// `values` as their count, then their first bytes, then their second
/// bytes, and so on.
fn put_planes(w: &mut Vec<u8>, values: impl ExactSizeIterator<Item = u32> + Clone) {
    w.extend_from_slice(&(values.len() as u32).to_le_bytes());
    for plane in 0..4 {
        w.extend(values.clone().map(|v| v.to_le_bytes()[plane]));
    }
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], String> {
        let end = self
            .at
            .checked_add(n)
            .filter(|&end| end <= self.bytes.len())
            .ok_or("it is cut short")?;
        let out = &self.bytes[self.at..end];
        self.at = end;
        Ok(out)
    }

    fn u32(&mut self) -> Result<u32, String> {
        Ok(u32::from_le_bytes(
            self.take(4)?.try_into().expect("4 bytes"),
        ))
    }

    fn u64(&mut self) -> Result<u64, String> {
        Ok(u64::from_le_bytes(
            self.take(8)?.try_into().expect("8 bytes"),
        ))
    }

    fn key(&mut self) -> Result<Key, String> {
        Ok(self.take(32)?.try_into().expect("32 bytes"))
    }

    fn bytes(&mut self) -> Result<&'a [u8], String> {
        let n = self.u32()? as usize;
        self.take(n)
    }

    /// Numbers written by `put_ints`.
    fn ints(&mut self, n: usize) -> Result<Vec<i32>, String> {
        let mut before = vec![0i32; n];
        Ok(self
            .planes()?
            .into_iter()
            .enumerate()
            .map(|(k, d)| {
                let v = before[k % n].wrapping_add(unzigzag(d));
                before[k % n] = v;
                v
            })
            .collect())
    }

    /// Numbers written by `put_steps`.
    fn steps(&mut self, n: usize, steps: f32) -> Result<Vec<f32>, String> {
        match self.take(1)?[0] {
            LIST_STEPS => Ok(self
                .ints(n)?
                .into_iter()
                .map(|v| v as f32 / steps)
                .collect()),
            LIST_WHOLE => Ok(self.planes()?.into_iter().map(f32::from_bits).collect()),
            other => Err(format!("a list is of an unknown kind ({other})")),
        }
    }

    /// Normals written by `put_normals`.
    fn normals(&mut self) -> Result<Vec<[f32; 3]>, String> {
        match self.take(1)?[0] {
            LIST_STEPS => Ok(self
                .ints(2)?
                .as_chunks::<2>()
                .0
                .iter()
                .map(|[x, y]| {
                    unfold_octahedral([*x as f32 / 32767.0, *y as f32 / 32767.0]).to_array()
                })
                .collect()),
            LIST_WHOLE => Ok(self
                .planes()?
                .into_iter()
                .map(f32::from_bits)
                .collect::<Vec<f32>>()
                .as_chunks::<3>()
                .0
                .to_vec()),
            other => Err(format!("a list of normals is of an unknown kind ({other})")),
        }
    }

    /// Numbers written by `put_planes`.
    fn planes(&mut self) -> Result<Vec<u32>, String> {
        let n = self.u32()? as usize;
        let raw = self.take(n.checked_mul(4).ok_or("it is cut short")?)?;
        Ok((0..n)
            .map(|i| u32::from_le_bytes([raw[i], raw[n + i], raw[2 * n + i], raw[3 * n + i]]))
            .collect())
    }
}

/// The rock walls' shapes as an area draws them: from its bake, or none
/// when the bake is missing or stale.
pub struct WallShapes {
    /// The rock's textures, in lower case.
    textures: Vec<String>,
    /// The node name patterns of the meshes the rock leaves alone.
    except: Vec<String>,
    key: AreaKey,
    bake: Option<Bake>,
    /// The line the log and kjk Studio show about the bake.
    pub note: String,
    /// Shaped meshes the spawn found no entry for.
    missed: AtomicUsize,
}

impl WallShapes {
    /// The shapes of the walls of `scene`'s area, whose rock is `rock`,
    /// read from `files` (`files_in`) when a mod has a bake. None when the
    /// rock asks for no shaping. Says in the log what it found.
    pub fn load(
        area: &str,
        rock: &Rock,
        floor: &[String],
        rooms: &[RoomView],
        models: &[Placed],
        area_data: &crate::area_data::AreaData,
        files: &[PathBuf],
    ) -> Option<WallShapes> {
        let started = Instant::now();
        let shape = shape_of(rock)?;
        let textures: Vec<String> = rock
            .textures
            .iter()
            .map(|t| t.to_ascii_lowercase())
            .collect();
        let key = AreaKey::of(
            shape,
            &keyed(&rock.textures, &rock.except),
            floor,
            room_meshes(rooms, models).into_iter(),
        )
        .holding(&trunk_holds(rooms, models, area_data))
        .heaped(rock.bank_heaps);
        let again = format!("Bake them with `kjk bake-walls {area} --profile PROFILE.toml`.");
        let shown = shown(files);
        let (bake, note) = match files {
            [] => (
                None,
                format!(
                    "walls: {area} has no wall shape bake (surface/shapes/{area}.bin, or one file per room in surface/shapes/{area}/, in a mod): its rock walls are drawn unshaped. {again}"
                ),
            ),
            files => match Bake::read_files(files) {
                Err(why) => (
                    None,
                    format!(
                        "walls: the wall shape bake {shown} does not read ({why}): the rock walls of {area} are drawn unshaped. {again}"
                    ),
                ),
                Ok(bake) => {
                    let changes = key.changes(&bake.key);
                    let missing = candidates(rooms, models, area_data, &textures, &rock.except)
                        .iter()
                        .filter(|c| !bake.entries.contains_key(&mesh_key(&key, &c.room_mesh())))
                        .count();
                    let summary = bake.summary();
                    if !changes.is_empty() {
                        (
                            None,
                            format!(
                                "walls: the wall shape bake {shown} is stale ({summary}): {} changed since it was made. The rock walls of {area} are drawn unshaped. {again}",
                                changes.join(" and ")
                            ),
                        )
                    } else if cfg!(feature = "disk-shaders")
                        && bake.code.is_some_and(|code| code != shaping_code())
                    {
                        (
                            None,
                            format!(
                                "walls: the wall shape bake {shown} is stale ({summary}): the shaping code (wall_shape.rs) changed since it was made. The rock walls of {area} are drawn unshaped. {again}"
                            ),
                        )
                    } else if missing > 0 {
                        (
                            None,
                            format!(
                                "walls: the wall shape bake {shown} is stale ({summary}): {missing} rock wall meshes the area draws are not in it, as a room replacement changed. The rock walls of {area} are drawn unshaped. {again}"
                            ),
                        )
                    } else {
                        let note = format!("walls: wall shape bake {shown}: {summary}");
                        (Some(bake), note)
                    }
                }
            },
        };
        if bake.is_some() {
            bevy::log::info!("{note} (read in {:.2} s)", started.elapsed().as_secs_f64());
        } else {
            bevy::log::warn!("{note}");
        }
        Some(WallShapes {
            textures,
            except: rock.except.clone(),
            key,
            bake,
            note,
            missed: AtomicUsize::new(0),
        })
    }

    /// The shapes of `bake`, made in the running program (`redo`) for the
    /// rooms of `area` and its rock's `textures`.
    pub fn of_bake(area: &str, textures: &[String], except: &[String], bake: Bake) -> WallShapes {
        let note = format!(
            "walls: the rock walls of {area} were shaped in the running program: {}",
            bake.summary()
        );
        bevy::log::info!("{note}");
        WallShapes {
            textures: textures.iter().map(|t| t.to_ascii_lowercase()).collect(),
            except: except.to_vec(),
            key: bake.key,
            bake: Some(bake),
            note,
            missed: AtomicUsize::new(0),
        }
    }

    /// Whether `part`, of the node named `node`, is a rock wall the rock
    /// asks to shape.
    pub fn shapes(&self, part: &MeshIr, node: &str) -> bool {
        crate::surface_walls::takes(&self.textures, &self.except, part.texture.as_deref(), node)
    }

    fn entry(&self, part: &MeshIr, to_game: Mat4) -> Option<&Entry> {
        let bake = self.bake.as_ref()?;
        let found = bake
            .entries
            .get(&mesh_key(&self.key, &RoomMesh { part, to_game }));
        if found.is_none() {
            self.missed.fetch_add(1, Ordering::Relaxed);
        }
        found
    }

    /// The rock wall `part` (`to_game` taking it to the game's space)
    /// shaped, with its tangents (`wall_shape::tangents`), from the bake.
    /// None when the walls are drawn unshaped, or the bake has no such mesh.
    pub fn shaped(&self, part: &MeshIr, to_game: Mat4) -> Option<(MeshIr, Vec<[f32; 4]>)> {
        let entry = self.entry(part, to_game)?;
        let mut mesh = part.clone();
        mesh.positions.clone_from(&entry.positions);
        mesh.normals.clone_from(&entry.normals);
        mesh.uv1.clone_from(&entry.uv1);
        mesh.uv2.clone_from(&entry.uv2);
        mesh.indices.clone_from(&entry.indices);
        let tangents = crate::wall_shape::tangents(&mesh.normals, &entry.contact);
        Some((mesh, tangents))
    }

    /// The tangents of the rock wall `part` drawn with its own shape.
    pub fn kept(&self, part: &MeshIr, to_game: Mat4) -> Option<Vec<[f32; 4]>> {
        let entry = self.entry(part, to_game)?;
        Some(crate::wall_shape::tangents(
            &part.normals,
            &entry.kept_contact,
        ))
    }

    /// Whether the walls are drawn from a bake.
    pub fn baked(&self) -> bool {
        self.bake.is_some()
    }

    /// The area key the wall shapes were built or loaded against.
    pub fn area_key(&self) -> &AreaKey {
        &self.key
    }

    /// The shaped bake entry and mesh key of `part` (`to_game` taking it to
    /// the game's space), or none when unbaked or absent.
    pub fn entry_of(&self, part: &MeshIr, to_game: Mat4) -> Option<(Key, &Entry)> {
        let bake = self.bake.as_ref()?;
        let key = mesh_key(&self.key, &RoomMesh { part, to_game });
        bake.entries.get(&key).map(|entry| (key, entry))
    }

    /// How many meshes the spawn looked for in the bake and did not find.
    pub fn missed(&self) -> usize {
        self.missed.load(Ordering::Relaxed)
    }

    /// Starts the count of `missed` again, for a new spawn.
    pub fn forget_missed(&self) {
        self.missed.store(0, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A bake read back from its bytes keeps every corner within half a
    /// step of where it was, every normal within a few hundredths of a
    /// degree, and every index as it was.
    #[test]
    fn a_bake_reads_back_within_its_steps() {
        let corners = 500;
        let at = |i: usize, k: f32| ((i as f32 * 0.731 + k).sin() * 37.0) + k;
        let entry = Entry {
            room: "room".into(),
            mesh: 3,
            positions: (0..corners)
                .map(|i| [at(i, 1.0), at(i, 2.0), at(i, 3.0)])
                .collect(),
            normals: (0..corners)
                .map(|i| {
                    Vec3::new(at(i, 4.0), at(i, 5.0), at(i, 6.0) - 20.0)
                        .normalize()
                        .to_array()
                })
                .collect(),
            uv1: (0..corners).map(|i| [at(i, 7.0), at(i, 8.0)]).collect(),
            uv2: (0..corners)
                .map(|i| [(i as f32 / 500.0), 1.0 - i as f32 / 500.0])
                .collect(),
            indices: (0..corners as u32 * 3).map(|i| (i * 7) % 500).collect(),
            contact: (0..corners).map(|i| i as f32 / 500.0).collect(),
            kept_contact: vec![0.25; 10],
        };
        let key = [7u8; 32];
        let bake = Bake {
            key: AreaKey {
                numbers: [1; 32],
                textures: [2; 32],
                rooms: [3; 32],
            },
            took_ms: 12,
            corners: corners as u64,
            entries: HashMap::from([(key, entry)]),
            code: Some([9; 32]),
        };
        let read = Bake::decode(&bake.encode()).expect("the bake reads back");
        let (was, now) = (&bake.entries[&key], &read.entries[&key]);
        let near = |a: &[f32], b: &[f32], steps: f32| {
            a.len() == b.len()
                && a.iter()
                    .zip(b)
                    .all(|(x, y)| (x - y).abs() <= 0.5 / steps + 1.0e-6)
        };
        assert!(near(
            was.positions.as_flattened(),
            now.positions.as_flattened(),
            POSITION_STEPS
        ));
        assert!(near(
            was.uv1.as_flattened(),
            now.uv1.as_flattened(),
            UV_STEPS
        ));
        assert!(near(
            was.uv2.as_flattened(),
            now.uv2.as_flattened(),
            LIGHTMAP_STEPS
        ));
        assert!(near(&was.contact, &now.contact, CONTACT_STEPS));
        assert!(near(&was.kept_contact, &now.kept_contact, CONTACT_STEPS));
        // The index codec may start a triangle at another of its corners,
        // which keeps its winding.
        let turned = |t: &[u32; 3]| {
            let k = (0..3).min_by_key(|&k| t[k]).expect("three corners");
            [t[k], t[(k + 1) % 3], t[(k + 2) % 3]]
        };
        let triangles = |i: &[u32]| i.as_chunks::<3>().0.iter().map(turned).collect::<Vec<_>>();
        assert_eq!(triangles(&was.indices), triangles(&now.indices));
        for (a, b) in was.normals.iter().zip(&now.normals) {
            let cos = Vec3::from_array(*a).dot(Vec3::from_array(*b));
            assert!(
                cos > 0.99999,
                "a normal turned by {} degrees",
                cos.acos().to_degrees()
            );
        }
        assert_eq!(read.code, bake.code);
    }

    /// A mesh that does not fit the packed form, here one with a normal of
    /// no length, is written as lists and still reads back.
    #[test]
    fn a_mesh_that_does_not_pack_reads_back_as_lists() {
        let entry = Entry {
            room: "room".into(),
            mesh: 0,
            positions: vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
            normals: vec![[0.0, 0.0, 1.0], [0.0, 0.0, 0.0], [0.0, 0.0, 1.0]],
            uv1: Vec::new(),
            uv2: Vec::new(),
            indices: vec![0, 1, 2],
            contact: vec![0.0, 0.5, 1.0],
            kept_contact: Vec::new(),
        };
        assert!(pack_mesh(&entry).is_none());
        let bake = Bake {
            key: AreaKey {
                numbers: [0; 32],
                textures: [0; 32],
                rooms: [0; 32],
            },
            took_ms: 0,
            corners: 3,
            entries: HashMap::from([([1; 32], entry)]),
            code: None,
        };
        let read = Bake::decode(&bake.encode()).expect("the bake reads back");
        let now = &read.entries[&[1; 32]];
        assert_eq!(now.normals[1], [0.0, 0.0, 0.0]);
        assert_eq!(now.indices, vec![0, 1, 2]);
        assert!(now.uv1.is_empty() && now.uv2.is_empty());
    }

    /// A bake split one file per room reads back, merged, as the same
    /// meshes as the whole file, and its room files carry the whole bake's
    /// header. Room files of two different bakes do not merge.
    #[test]
    fn a_bake_split_per_room_merges_back() {
        let triangle = |room: &str, x: f32| Entry {
            room: room.into(),
            mesh: 0,
            positions: vec![[x, 0.0, 0.0], [x + 1.0, 0.0, 0.0], [x, 1.0, 0.0]],
            normals: vec![[0.0, 0.0, 1.0]; 3],
            uv1: vec![[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]],
            uv2: vec![[0.0, 0.0], [0.5, 0.0], [0.0, 0.5]],
            indices: vec![0, 1, 2],
            contact: vec![0.0, 0.5, 1.0],
            kept_contact: vec![0.25; 3],
        };
        let bake = |took_ms| Bake {
            key: AreaKey {
                numbers: [1; 32],
                textures: [2; 32],
                rooms: [3; 32],
            },
            took_ms,
            corners: 9,
            entries: HashMap::from([
                ([1; 32], triangle("401DXNA", 0.0)),
                ([2; 32], triangle("401dxnb", 5.0)),
                ([3; 32], triangle("401dxnb", 9.0)),
            ]),
            code: Some([9; 32]),
        };
        let whole = bake(12).encode();
        let rooms = Bake::split_rooms(&whole).expect("the bake splits");
        let stems: Vec<&str> = rooms.iter().map(|(stem, _)| stem.as_str()).collect();
        assert_eq!(stems, ["401dxna", "401dxnb"]);
        let parts: Vec<Bake> = rooms
            .iter()
            .map(|(_, bytes)| Bake::decode(bytes).expect("a room file reads"))
            .collect();
        assert_eq!(parts[1].entries.len(), 2);
        let merged = Bake::merge(parts).expect("the room files merge");
        let read = Bake::decode(&whole).expect("the whole bake reads");
        assert_eq!(merged.summary(), read.summary());
        assert!(merged.key == read.key && merged.code == read.code);
        for (key, entry) in &read.entries {
            let now = &merged.entries[key];
            assert_eq!(now.room, entry.room);
            assert_eq!(now.positions, entry.positions);
            assert_eq!(now.indices, entry.indices);
            assert_eq!(now.contact, entry.contact);
        }
        let other = Bake::split_rooms(&bake(13).encode()).expect("the bake splits");
        let mixed = vec![
            Bake::decode(&rooms[0].1).expect("a room file reads"),
            Bake::decode(&other[1].1).expect("a room file reads"),
        ];
        assert!(Bake::merge(mixed).is_err());
    }
}
