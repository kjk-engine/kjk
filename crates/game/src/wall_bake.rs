//! The shaped rock walls of an area, baked once into a mod folder
//! (`surface/shapes/<area>.bin`) and drawn from there.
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

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use asset_odyssey::model::MeshIr;
use bevy::math::{Mat4, Vec3};

use crate::surface_walls::Rock;
use crate::viewer::{AreaRooms, Placed, RoomView};
use crate::wall_shape::{AreaShape, RoomMesh, Shape};

/// The version of the shaping's output. Raise it with any change to
/// `wall_shape` that moves a corner, so every older bake turns stale.
pub const FORMAT: &str = "kjk wall shape 2";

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

    /// The parts of `self` that differ from `other`, in words.
    fn changes(&self, other: &AreaKey) -> Vec<&'static str> {
        let mut changed = Vec::new();
        if self.numbers != other.numbers {
            changed.push("the rock's shape numbers or the shaping's version");
        }
        if self.textures != other.textures {
            changed.push("the rock's or the floor's textures");
        }
        if self.rooms != other.rooms {
            changed.push("the area's room meshes");
        }
        changed
    }

    fn all(&self) -> Key {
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

fn hash_mesh(h: &mut blake3::Hasher, mesh: &RoomMesh) {
    for v in mesh.to_game.to_cols_array() {
        h.update(&v.to_bits().to_le_bytes());
    }
    let part = mesh.part;
    put_str(h, part.texture.as_deref().unwrap_or(""));
    h.update(&(part.positions.len() as u64).to_le_bytes());
    for p in &part.positions {
        put_floats(h, p);
    }
    h.update(&(part.normals.len() as u64).to_le_bytes());
    for n in &part.normals {
        put_floats(h, n);
    }
    for uv in [&part.uv1, &part.uv2] {
        h.update(&(uv.len() as u64).to_le_bytes());
        for t in uv {
            put_floats(h, t);
        }
    }
    h.update(&(part.indices.len() as u64).to_le_bytes());
    for i in &part.indices {
        h.update(&i.to_le_bytes());
    }
}

fn put_floats(h: &mut blake3::Hasher, values: &[f32]) {
    for v in values {
        h.update(&v.to_bits().to_le_bytes());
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
/// the room's own or as its replacement.
pub fn candidates(
    rooms: &[RoomView],
    models: &[Placed],
    area_data: &crate::area_data::AreaData,
    textures: &[String],
) -> Vec<Candidate> {
    let rock = |part: &MeshIr| {
        part.texture
            .as_deref()
            .is_some_and(|t| textures.iter().any(|w| w.eq_ignore_ascii_case(t)))
    };
    let mut out = Vec::new();
    for placed in rooms
        .iter()
        .filter_map(|room| room.model)
        .map(|index| &models[index])
    {
        let rest = crate::scene::node_rest_transforms(&placed.ir.nodes);
        let frame = crate::scene::placement(placed);
        let replaced = crate::replacement::draw_meshes(area_data, &placed.ir, true);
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
    textures: Vec<String>,
    floor: Vec<String>,
    rooms: Vec<RoomMesh<'a>>,
    candidates: Vec<Candidate>,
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
            floor: area_data.ground().map_or_else(Vec::new, |g| g.textures),
            rooms: room_meshes(rooms, models),
            candidates: candidates(rooms, models, area_data, &textures),
            textures: rock.textures,
        })
    }

    fn key(&self) -> AreaKey {
        let rooms = self.rooms.iter().map(|r| RoomMesh {
            part: r.part,
            to_game: r.to_game,
        });
        AreaKey::of(self.shape, &self.textures, &self.floor, rooms)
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
pub fn floor_glow(floor: &[String], rooms: &[RoomView], models: &[Placed]) -> Option<[f32; 3]> {
    let (mut baked, mut unbaked) = (0usize, 0usize);
    let mut glow = [0.0f64; 3];
    for mesh in room_meshes(rooms, models) {
        let part = mesh.part;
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
    let area = area.walkable(&walk);
    let build_ms = started.elapsed().as_secs_f64() * 1000.0;
    let shaping = Instant::now();
    let shaped = area.shape_all(&targets);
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
            put_planes(
                &mut w,
                e.positions.as_flattened().iter().map(|v| v.to_bits()),
            );
            put_planes(&mut w, e.normals.as_flattened().iter().map(|v| v.to_bits()));
            put_planes(&mut w, e.uv1.as_flattened().iter().map(|v| v.to_bits()));
            put_planes(&mut w, e.uv2.as_flattened().iter().map(|v| v.to_bits()));
            put_planes(&mut w, e.indices.iter().copied());
            put_planes(&mut w, e.contact.iter().map(|v| v.to_bits()));
            put_planes(&mut w, e.kept_contact.iter().map(|v| v.to_bits()));
            lz4_flex::compress_prepend_size(&w)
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
            let raw = lz4_flex::decompress_size_prepended(packed[i].1)
                .map_err(|e| format!("a mesh does not decompress: {e}"))?;
            let mut r = Reader { bytes: &raw, at: 0 };
            let floats = |r: &mut Reader| -> Result<Vec<f32>, String> {
                Ok(r.planes()?.into_iter().map(f32::from_bits).collect())
            };
            let room = String::from_utf8_lossy(r.bytes()?).into_owned();
            let mesh = r.u32()?;
            Ok::<_, String>((
                packed[i].0,
                Entry {
                    room,
                    mesh,
                    positions: floats(&mut r)?.as_chunks::<3>().0.to_vec(),
                    normals: floats(&mut r)?.as_chunks::<3>().0.to_vec(),
                    uv1: floats(&mut r)?.as_chunks::<2>().0.to_vec(),
                    uv2: floats(&mut r)?.as_chunks::<2>().0.to_vec(),
                    indices: r.planes()?,
                    contact: floats(&mut r)?,
                    kept_contact: floats(&mut r)?,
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
    key: AreaKey,
    bake: Option<Bake>,
    /// The line the log and kjk Studio show about the bake.
    pub note: String,
    /// Shaped meshes the spawn found no entry for.
    missed: AtomicUsize,
}

impl WallShapes {
    /// The shapes of the walls of `scene`'s area, whose rock is `rock`,
    /// read from `file` when a mod has one. None when the rock asks for no
    /// shaping. Says in the log what it found.
    pub fn load(
        area: &str,
        rock: &Rock,
        floor: &[String],
        rooms: &[RoomView],
        models: &[Placed],
        area_data: &crate::area_data::AreaData,
        file: Option<&Path>,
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
            &rock.textures,
            floor,
            room_meshes(rooms, models).into_iter(),
        );
        let again = format!("Bake them with `kjk bake-walls {area} --profile PROFILE.toml`.");
        let (bake, note) = match file {
            None => (
                None,
                format!(
                    "walls: {area} has no wall shape bake (surface/shapes/{area}.bin in a mod): its rock walls are drawn unshaped. {again}"
                ),
            ),
            Some(file) => {
                let read = std::fs::read(file)
                    .map_err(|e| e.to_string())
                    .and_then(|bytes| Bake::decode(&bytes));
                match read {
                    Err(why) => (
                        None,
                        format!(
                            "walls: the wall shape bake {} does not read ({why}): the rock walls of {area} are drawn unshaped. {again}",
                            file.display()
                        ),
                    ),
                    Ok(bake) => {
                        let changes = key.changes(&bake.key);
                        let missing = candidates(rooms, models, area_data, &textures)
                            .iter()
                            .filter(|c| !bake.entries.contains_key(&mesh_key(&key, &c.room_mesh())))
                            .count();
                        let summary = bake.summary();
                        if !changes.is_empty() {
                            (
                                None,
                                format!(
                                    "walls: the wall shape bake {} is stale ({summary}): {} changed since it was made. The rock walls of {area} are drawn unshaped. {again}",
                                    file.display(),
                                    changes.join(" and ")
                                ),
                            )
                        } else if cfg!(feature = "disk-shaders")
                            && bake.code.is_some_and(|code| code != shaping_code())
                        {
                            (
                                None,
                                format!(
                                    "walls: the wall shape bake {} is stale ({summary}): the shaping code (wall_shape.rs) changed since it was made. The rock walls of {area} are drawn unshaped. {again}",
                                    file.display()
                                ),
                            )
                        } else if missing > 0 {
                            (
                                None,
                                format!(
                                    "walls: the wall shape bake {} is stale ({summary}): {missing} rock wall meshes the area draws are not in it, as a room replacement changed. The rock walls of {area} are drawn unshaped. {again}",
                                    file.display()
                                ),
                            )
                        } else {
                            let note =
                                format!("walls: wall shape bake {}: {summary}", file.display());
                            (Some(bake), note)
                        }
                    }
                }
            }
        };
        if bake.is_some() {
            bevy::log::info!("{note} (read in {:.2} s)", started.elapsed().as_secs_f64());
        } else {
            bevy::log::warn!("{note}");
        }
        Some(WallShapes {
            textures,
            key,
            bake,
            note,
            missed: AtomicUsize::new(0),
        })
    }

    /// The shapes of `bake`, made in the running program (`redo`) for the
    /// rooms of `area` and its rock's `textures`.
    pub fn of_bake(area: &str, textures: &[String], bake: Bake) -> WallShapes {
        let note = format!(
            "walls: the rock walls of {area} were shaped in the running program: {}",
            bake.summary()
        );
        bevy::log::info!("{note}");
        WallShapes {
            textures: textures.iter().map(|t| t.to_ascii_lowercase()).collect(),
            key: bake.key,
            bake: Some(bake),
            note,
            missed: AtomicUsize::new(0),
        }
    }

    /// Whether `part` is a rock wall the rock asks to shape.
    pub fn shapes(&self, part: &MeshIr) -> bool {
        part.texture
            .as_deref()
            .is_some_and(|t| self.textures.iter().any(|w| w.eq_ignore_ascii_case(t)))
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

    /// How many meshes the spawn looked for in the bake and did not find.
    pub fn missed(&self) -> usize {
        self.missed.load(Ordering::Relaxed)
    }

    /// Starts the count of `missed` again, for a new spawn.
    pub fn forget_missed(&self) {
        self.missed.store(0, Ordering::Relaxed);
    }
}
