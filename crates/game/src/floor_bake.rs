//! The shaped floors of an area (`floor_shape`), baked once into a mod
//! folder and drawn from there: the meshes in `ground/<area>.shape.bin`,
//! and the water the basins hold when full in `ground/<area>.water.png`
//! with its place in `ground/<area>.water.toml`.
//!
//! The meshes use the wall bake's container (`wall_bake::Bake`), in a file
//! of their own, so a floor bake and a wall bake are made and shipped
//! apart. The floor bake's key is a BLAKE3 hash of the ground file's
//! `[shape]` numbers, the floor's textures and every room mesh in the
//! game's space, and each shaped mesh carries a key of its own input, as
//! the wall bake's do. A stale or missing bake is never drawn: the floors
//! keep KOTOR's flat faces, and one line in the log says why and how to
//! bake them again.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use asset_odyssey::model::MeshIr;
use bevy::math::{Mat4, Vec2, Vec3};

use crate::floor_shape::{FloorField, FloorShape, WaterMap};
use crate::viewer::{Placed, RoomView};
use crate::wall_bake::{AreaKey, Bake, Entry, Key, candidates, mesh_key, room_meshes};
use crate::wall_shape::RoomMesh;

/// The version of the floor shaping's output. Raise it with any change to
/// `floor_shape` that moves a corner, so every older bake turns stale.
pub const FORMAT: &str = "kjk floor shape 1";

/// The side of the measures' cells the shaping reads, in metres.
const MEASURE_CELL_M: f32 = 0.25;

/// The metres one step of the water map's 8-bit depth stands for: it holds
/// up to 6.4 cm.
pub const WATER_STEP_M: f32 = 0.00025;

/// A stamp of the floor shaping code, `floor_shape.rs` and
/// `floor_pieces.rs`, as
/// `wall_bake::shaping_code` is of the walls'.
pub fn shaping_code() -> Key {
    static CODE: std::sync::LazyLock<Key> = std::sync::LazyLock::new(|| {
        let mut code = blake3::Hasher::new();
        for line in include_str!("floor_shape.rs")
            .lines()
            .chain(include_str!("floor_pieces.rs").lines())
        {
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

/// The floor bake of `area` in the mod folder `root`.
pub fn file_in(root: &Path, area: &str) -> PathBuf {
    root.join("ground")
        .join(format!("{}.shape.bin", area.to_ascii_lowercase()))
}

/// The water map next to the floor bake `file`, and its place.
pub fn water_files(file: &Path) -> (PathBuf, PathBuf) {
    let stem = file
        .file_name()
        .and_then(|n| n.to_str())
        .and_then(|n| n.strip_suffix(".shape.bin"))
        .unwrap_or("area")
        .to_string();
    let dir = file.parent().map_or_else(PathBuf::new, Path::to_path_buf);
    (
        dir.join(format!("{stem}.water.png")),
        dir.join(format!("{stem}.water.toml")),
    )
}

/// The root tips of the trunks a generator made among `rooms`' meshes
/// (`replacement::RootTip`), seen from above in game space, where the
/// roots' rules with `from = "trunks"` start.
pub fn trunk_tips(
    rooms: &[RoomView],
    models: &[Placed],
    area_data: &crate::area_data::AreaData,
) -> Vec<crate::floor_pieces::TrunkTip> {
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
            let Some(trunk) = trunk else {
                continue;
            };
            let to_game = frame * rest.get(mesh.node).copied().unwrap_or(Mat4::IDENTITY);
            for tip in &trunk.root_tips {
                let at = to_game.transform_point3(Vec3::from_array(tip.pos));
                let dir = to_game.transform_vector3(Vec3::from_array(tip.dir));
                out.push(crate::floor_pieces::TrunkTip {
                    at: at.truncate(),
                    dir: dir.truncate().normalize_or_zero(),
                    width_m: tip.width_m,
                });
            }
        }
    }
    out
}

/// The key of shaping with `shape` the floor of `textures` among `rooms`,
/// with `tips` the root tips of the trunks a generator made.
pub fn area_key<'a>(
    shape: &FloorShape,
    pieces: Option<&str>,
    tips: &[crate::floor_pieces::TrunkTip],
    textures: &[String],
    rooms: impl Iterator<Item = RoomMesh<'a>>,
) -> AreaKey {
    let mut numbers = blake3::Hasher::new();
    numbers.update(FORMAT.as_bytes());
    for n in shape.numbers() {
        numbers.update(&n.to_bits().to_le_bytes());
    }
    // The roots' and stones' rules (`floor_pieces`), when the area has
    // them: a bake without them keeps its old key.
    if let Some(pieces) = pieces {
        numbers.update(b"pieces");
        numbers.update(pieces.as_bytes());
    }
    // A bake of an area with no generated trunk keeps its old key.
    if !tips.is_empty() {
        numbers.update(b"trunk tips");
        for tip in tips {
            for n in [tip.at.x, tip.at.y, tip.dir.x, tip.dir.y, tip.width_m] {
                numbers.update(&n.to_bits().to_le_bytes());
            }
        }
    }
    let mut names = blake3::Hasher::new();
    names.update(&(textures.len() as u64).to_le_bytes());
    for t in textures {
        let t = t.to_ascii_lowercase();
        names.update(&(t.len() as u64).to_le_bytes());
        names.update(t.as_bytes());
    }
    let mut meshes = blake3::Hasher::new();
    for room in rooms {
        crate::wall_bake::hash_mesh(&mut meshes, &room);
    }
    AreaKey {
        numbers: *numbers.finalize().as_bytes(),
        textures: *names.finalize().as_bytes(),
        rooms: *meshes.finalize().as_bytes(),
    }
}

/// What the floor shaping needs of an area beyond its rooms: its walkable
/// faces with their materials, the surfaces' table and its doors and
/// trigger zones.
pub struct WalkInputs {
    pub faces: Vec<(u32, [[f32; 3]; 3])>,
    pub surfaces: Option<collision_odyssey::Surfaces>,
    pub gates: Vec<crate::grass_blades::Gate>,
}

/// What `bake` did.
pub struct Report {
    /// The roots and pieces placed (`floor_pieces`), when the area has
    /// their rules.
    pub placed: Option<crate::floor_pieces::Placed>,
    pub meshes: usize,
    pub corners: u64,
    pub wet_cells: usize,
    pub deepest_m: f32,
    pub took_ms: u64,
}

/// Shapes the floor of the rooms `rooms`, drawn by `models`, with the
/// ground that `area_data`'s files hold now: the meshes and the water map.
pub fn bake(
    rooms: &[RoomView],
    models: &[Placed],
    area_data: &crate::area_data::AreaData,
    walk: &WalkInputs,
) -> Result<(Bake, WaterMap, Report), String> {
    let started = Instant::now();
    let ground = area_data
        .ground()
        .ok_or("no mod of the profile has a ground file for the area")?;
    let shape = ground
        .shape
        .ok_or("the ground file has no [shape] table, so the floor asks for no shaping")?;
    let textures: Vec<String> = ground.textures.iter().map(|t| t.to_ascii_lowercase()).collect();
    let rules = area_data.ground_pieces();
    let tips = trunk_tips(rooms, models, area_data);
    let key = area_key(
        &shape,
        rules.as_ref().map(|r| r.text.as_str()),
        &tips,
        &textures,
        room_meshes(rooms, models).into_iter(),
    );
    let all = candidates(rooms, models, area_data, &textures, &[]);
    let mut seen = std::collections::HashSet::new();
    let unique: Vec<(Key, &crate::wall_bake::Candidate)> = all
        .iter()
        .map(|c| (mesh_key(&key, &c.room_mesh()), c))
        .filter(|(k, _)| seen.insert(*k))
        .collect();
    if unique.is_empty() {
        return Err("no room mesh has the ground's textures".into());
    }
    let floor: Vec<[Vec3; 3]> = unique
        .iter()
        .flat_map(|(_, c)| {
            let at = |i: u32| c.to_game.transform_point3(Vec3::from_array(c.part.positions[i as usize]));
            let n = c.part.positions.len();
            c.part
                .indices
                .as_chunks::<3>()
                .0
                .iter()
                .filter(move |t| t.iter().all(|&i| (i as usize) < n))
                .map(move |t| [at(t[0]), at(t[1]), at(t[2])])
                .collect::<Vec<_>>()
        })
        .collect();
    let grid = crate::ground::shape_grid(
        &walk.faces,
        walk.surfaces.as_ref(),
        &walk.gates,
        MEASURE_CELL_M,
    )
    .ok_or("the area has no walkable face")?;
    let mut field = FloorField::new(shape, grid, &floor);
    let placed = match &rules {
        Some(rules) => {
            // The rooms' steep faces near the shaped floor, so a piece that
            // asks for rock behind it finds it.
            let rock = crate::floor_pieces::Rock::new(room_meshes(rooms, models).iter().flat_map(|m| {
                let n = m.part.positions.len();
                let at = |i: u32| m.to_game.transform_point3(Vec3::from_array(m.part.positions[i as usize]));
                m.part
                    .indices
                    .as_chunks::<3>()
                    .0
                    .iter()
                    .filter(move |t| t.iter().all(|&i| (i as usize) < n))
                    .map(move |t| [at(t[0]), at(t[1]), at(t[2])])
                    .collect::<Vec<_>>()
            }));
            let placed = crate::floor_pieces::place(rules, &field, &rock, &tips)?;
            field.pieces = Some(crate::floor_pieces::Pieces::new(placed.clone()));
            Some(placed)
        }
        None => None,
    };
    let shaped = crate::wall_shape::on_all_cores(unique.len(), 1, |i| {
        let c = unique[i].1;
        crate::floor_shape::shape_mesh(&field, &c.part, c.to_game)
    });
    let mut entries = HashMap::new();
    let mut corners = 0u64;
    for ((k, candidate), shaped) in unique.iter().zip(shaped) {
        let Some(mesh) = shaped else {
            continue;
        };
        let n = mesh.positions.len();
        corners += n as u64;
        entries.insert(
            *k,
            Entry {
                room: candidate.room.clone(),
                mesh: candidate.mesh as u32,
                positions: mesh.positions,
                normals: mesh.normals,
                uv1: mesh.uv1,
                uv2: mesh.uv2,
                indices: mesh.indices,
                contact: vec![0.0; n],
                kept_contact: Vec::new(),
            },
        );
    }
    let water = crate::floor_shape::water(&field).ok_or("no floor lies near the track")?;
    let wet_cells = water.depth.iter().filter(|&&d| d > 0.0005).count();
    let deepest_m = water.depth.iter().copied().fold(0.0, f32::max);
    let report = Report {
        placed,
        meshes: entries.len(),
        corners,
        wet_cells,
        deepest_m,
        took_ms: started.elapsed().as_millis() as u64,
    };
    let bake = Bake {
        key,
        took_ms: report.took_ms,
        corners,
        entries,
        code: Some(shaping_code()),
    };
    Ok((bake, water, report))
}

/// Writes `water` as an 8-bit picture of its depth in `WATER_STEP_M` steps
/// (its first row the lowest Y) and its place, next to the floor bake
/// `file`.
pub fn write_water(file: &Path, water: &WaterMap) -> Result<(), String> {
    let (picture, place) = water_files(file);
    let pixels: Vec<u8> = water
        .depth
        .iter()
        .map(|d| (d / WATER_STEP_M).round().clamp(0.0, 255.0) as u8)
        .collect();
    let image = image::GrayImage::from_raw(water.width as u32, water.height as u32, pixels)
        .ok_or("the water map's size does not match its cells")?;
    image
        .save(&picture)
        .map_err(|e| format!("{}: {e}", picture.display()))?;
    let text = format!(
        "# Where the water map {} lies: its first pixel's corner in the game's\n# X and Y, its cells' side, and the metres one step of its depth stands for.\nmin = [{}, {}]\ncell_m = {}\nwidth = {}\nheight = {}\nstep_m = {}\n",
        picture.file_name().and_then(|n| n.to_str()).unwrap_or(""),
        water.min.x,
        water.min.y,
        water.cell,
        water.width,
        water.height,
        WATER_STEP_M
    );
    std::fs::write(&place, text).map_err(|e| format!("{}: {e}", place.display()))
}

/// Where a water map lies (`write_water`).
#[derive(Clone, Copy, Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WaterPlace {
    pub min: [f32; 2],
    pub cell_m: f32,
    pub width: u32,
    pub height: u32,
    pub step_m: f32,
}

/// An area's water map as the game draws it.
pub struct Water {
    pub place: WaterPlace,
    /// Its depths, one byte a cell, the first row the lowest Y.
    pub depth: Vec<u8>,
}

impl Water {
    /// Does any cell under the plant's circular footprint exceed its
    /// tolerance? Test the cell rectangle so narrow streams between the
    /// root and leaf tips count even when the rim itself is dry.
    pub fn flooded(&self, p: Vec2, radius: f32, limit: f32) -> bool {
        if self.at(p) > limit {
            return true;
        }
        if radius <= 0.0 || !radius.is_finite() {
            return false;
        }
        let c = (p - Vec2::from_array(self.place.min)) / self.place.cell_m;
        let r = radius / self.place.cell_m;
        let lo = (c - Vec2::splat(r)).floor().as_uvec2();
        let hi = (c + Vec2::splat(r)).ceil().as_uvec2();
        for y in lo.y..hi.y.min(self.place.height) {
            let dy = ((y as f32 + 0.5 - c.y).abs() - 0.5).max(0.0);
            let row = y as usize * self.place.width as usize;
            for x in lo.x..hi.x.min(self.place.width) {
                if f32::from(self.depth[row + x as usize]) * self.place.step_m > limit {
                    let dx = ((x as f32 + 0.5 - c.x).abs() - 0.5).max(0.0);
                    if dx * dx + dy * dy < r * r {
                        return true;
                    }
                }
            }
        }
        false
    }

    /// The depth at `p` (game space, seen from above), in metres.
    pub fn at(&self, p: Vec2) -> f32 {
        let c = (p - Vec2::from_array(self.place.min)) / self.place.cell_m;
        let (x, y) = (c.x.floor() as i64, c.y.floor() as i64);
        if x < 0 || y < 0 || x >= self.place.width as i64 || y >= self.place.height as i64 {
            return 0.0;
        }
        f32::from(self.depth[y as usize * self.place.width as usize + x as usize]) * self.place.step_m
    }
}

/// The floors' shapes as an area draws them: from its bake, or none when
/// the bake is missing or stale.
pub struct FloorShapes {
    textures: Vec<String>,
    key: AreaKey,
    bake: Option<Bake>,
    /// The water its basins hold when full.
    pub water: Option<Water>,
    /// The roots and pieces the bake placed (`floor_pieces`).
    pub placed: Option<std::sync::Arc<crate::floor_pieces::Placed>>,
    /// The line the log shows about the bake.
    pub note: String,
    missed: AtomicUsize,
}

impl FloorShapes {
    /// The shapes of the floors of `area`, whose ground's `[shape]` table
    /// is `shape` over the floor of `textures`, read from `file` when a mod
    /// has one. None when the ground asks for no shaping.
    #[allow(clippy::too_many_arguments)]
    pub fn load(
        area: &str,
        shape: Option<&FloorShape>,
        pieces: Option<&str>,
        textures: &[String],
        rooms: &[RoomView],
        models: &[Placed],
        area_data: &crate::area_data::AreaData,
        file: Option<&Path>,
    ) -> Option<FloorShapes> {
        let started = Instant::now();
        let shape = shape?;
        let textures: Vec<String> = textures.iter().map(|t| t.to_ascii_lowercase()).collect();
        let tips = trunk_tips(rooms, models, area_data);
        let key = area_key(shape, pieces, &tips, &textures, room_meshes(rooms, models).into_iter());
        let again = format!("Bake them with `kjk bake-floor {area} --profile PROFILE.toml`.");
        let (bake, note) = match file {
            None => (
                None,
                format!("floor: {area} has no floor shape bake (ground/{area}.shape.bin in a mod): its floors keep their flat faces. {again}"),
            ),
            Some(file) => match std::fs::read(file)
                .map_err(|e| e.to_string())
                .and_then(|bytes| Bake::decode(&bytes))
            {
                Err(why) => (
                    None,
                    format!("floor: the floor shape bake {} does not read ({why}): the floors of {area} keep their flat faces. {again}", file.display()),
                ),
                Ok(bake) => {
                    let stale = bake.key.numbers != key.numbers
                        || bake.key.textures != key.textures
                        || bake.key.rooms != key.rooms;
                    let old_code = cfg!(feature = "disk-shaders")
                        && bake.code.is_some_and(|code| code != shaping_code());
                    if stale {
                        (None, format!("floor: the floor shape bake {} is stale: the ground's [shape] numbers, the floor's textures or the room meshes changed since it was made. The floors of {area} keep their flat faces. {again}", file.display()))
                    } else if old_code {
                        (None, format!("floor: the floor shape bake {} is stale: the shaping code (floor_shape.rs) changed since it was made. The floors of {area} keep their flat faces. {again}", file.display()))
                    } else {
                        let note = format!("floor: floor shape bake {}: {}", file.display(), bake.summary());
                        (Some(bake), note)
                    }
                }
            },
        };
        let water = bake.is_some().then(|| file.and_then(read_water)).flatten();
        // What the bake placed, read only when the bake is drawn and the
        // area has the rules it was placed from.
        let placed = (bake.is_some() && pieces.is_some())
            .then(|| {
                let file = crate::floor_pieces::placed_file(file?);
                crate::floor_pieces::Placed::read(&file)
                    .map_err(|why| bevy::log::warn!("floor pieces: {why}"))
                    .ok()
            })
            .flatten()
            .map(std::sync::Arc::new);
        let note = format!(
            "{note}{} ({:.0} ms)",
            match &water {
                Some(w) => format!(", water map of {} by {} cells", w.place.width, w.place.height),
                None => String::new(),
            },
            started.elapsed().as_secs_f64() * 1000.0
        );
        Some(FloorShapes {
            textures,
            key,
            bake,
            water,
            placed,
            note,
            missed: AtomicUsize::new(0),
        })
    }

    /// Whether `part` is a floor this shapes.
    pub fn shapes(&self, part: &MeshIr) -> bool {
        part.texture
            .as_deref()
            .is_some_and(|t| self.textures.iter().any(|w| w.eq_ignore_ascii_case(t)))
    }

    /// The floor `part` (`to_game` taking it to the game's space) as the
    /// bake shaped it. None when the floors keep their flat faces, or the
    /// bake did not shape this one (it lies far from the track).
    pub fn shaped(&self, part: &MeshIr, to_game: Mat4) -> Option<MeshIr> {
        let bake = self.bake.as_ref()?;
        let entry = bake
            .entries
            .get(&mesh_key(&self.key, &RoomMesh { part, to_game }))?;
        let mut mesh = part.clone();
        mesh.positions.clone_from(&entry.positions);
        mesh.normals.clone_from(&entry.normals);
        mesh.uv1.clone_from(&entry.uv1);
        mesh.uv2.clone_from(&entry.uv2);
        mesh.indices.clone_from(&entry.indices);
        Some(mesh)
    }

    /// Whether the floors are drawn from a bake.
    pub fn baked(&self) -> bool {
        self.bake.is_some()
    }

    /// The area key the floor shapes were built or loaded against.
    pub fn area_key(&self) -> &AreaKey {
        &self.key
    }

    /// The shaped bake entry of `part` (`to_game` taking it to the game's
    /// space), or none when unbaked or absent.
    pub fn entry_of(&self, part: &MeshIr, to_game: Mat4) -> Option<&Entry> {
        let bake = self.bake.as_ref()?;
        bake.entries
            .get(&mesh_key(&self.key, &RoomMesh { part, to_game }))
    }

    /// How many meshes the spawn looked for in the bake and did not find.
    pub fn missed(&self) -> usize {
        self.missed.load(Ordering::Relaxed)
    }
}

/// The water map next to the floor bake `file`, or none when it is missing
/// or does not read.
fn read_water(file: &Path) -> Option<Water> {
    let (picture, place) = water_files(file);
    let place: WaterPlace = toml::from_str(&std::fs::read_to_string(&place).ok()?)
        .map_err(|e| bevy::log::warn!("floor: {}: {e}", place.display()))
        .ok()?;
    let image = image::open(&picture)
        .map_err(|e| bevy::log::warn!("floor: {}: {e}", picture.display()))
        .ok()?
        .into_luma8();
    if image.width() != place.width || image.height() != place.height {
        bevy::log::warn!(
            "floor: {} is {} by {}, not the {} by {} its place file says",
            picture.display(),
            image.width(),
            image.height(),
            place.width,
            place.height
        );
        return None;
    }
    Some(Water {
        place,
        depth: image.into_raw(),
    })
}
