//! Rooms cut from Jedi Academy levels, built as KOTOR rooms in memory.
//!
//! Ported from `crates/game/src/ja_made.rs` and `crates/level_edit/src/ja_rooms.rs`
//! at commit `c85128f65`, without process-global state.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use asset_ja::level_rooms::{Cut, RoomCuts, Shape};
use asset_odyssey::model::ModelIr;
use asset_odyssey::texture::{Encoding, TextureIr};
use collision::Ground;
use fmt_odyssey::ResType;
use fmt_odyssey::bwm::{WalkFace, Walkmesh};
use fmt_odyssey::mdl::WrittenMesh;
use level_data::cut::CutFile;

use crate::ja_files::{Files, additive_shaders, level_path, sky_box_names, textures};

/// The walk material of a built room's drawn meshes: stone
/// (`surfacemat.2da`). The walkmesh's faces have their own
/// (`material_of`).
const FLOOR: u32 = 4;

/// The most vertices a mesh of a model may have: a face numbers its
/// vertices with 16 bits.
const MOST_VERTICES: usize = u16::MAX as usize;

/// How far a new map's Jedi Academy sky box's sides are from the viewer,
/// in metres. The box moves with the camera (`sky_box`), so it only has to
/// lie past every room.
pub const SKY_REACH: f32 = 2000.0;

/// The digest of a Jedi Academy level's bytes, as a cut file names it.
pub fn level_digest(bytes: &[u8]) -> String {
    blake3::hash(bytes).to_hex().to_string()
}

/// The name of the KOTOR room that kjk builds from room `room` of the
/// level `level` (its path, `maps/t1_sour.bsp`): `ja` and 14 letters and
/// digits of a digest of the two.
pub fn room_resref(level: &str, room: &str) -> String {
    let key = format!("{}#{room}", level.to_ascii_lowercase());
    let digest = blake3::hash(key.as_bytes()).to_hex();
    format!("ja{}", &digest[..14])
}

/// Whether `name` is a lightmap a Jedi Academy room is built with: its
/// light atlas (`jl`), a lightmap kept beside its level (`jb`), or a copy
/// of either for a room placed twice in a map (`lm`,
/// `crate::kotor::own_lightmap`), each 16 characters. The light probes
/// read such a lightmap whole.
pub fn whole_lightmap(name: &str) -> bool {
    name.len() == 16
        && ["jl", "jb", "lm"].iter().any(|kind| name.starts_with(kind))
        && name[2..].bytes().all(|byte| byte.is_ascii_hexdigit())
}

/// The KOTOR walk material (`surfacemat.2da`'s row) closest to a Jedi
/// Academy floor's ground. KOTOR has no snow, sand or gravel: those are
/// stone and dirt, and their textures' names say the rest
/// (`texture_name`, `collision_odyssey::ground`).
fn material_of(ground: Ground) -> u32 {
    match ground {
        Ground::Dirt | Ground::Sand | Ground::Gravel => 1,
        Ground::Grass => 3,
        Ground::Wood => 5,
        Ground::Water => 6,
        Ground::Rug => 9,
        Ground::Metal => 10,
        Ground::Mud => 13,
        Ground::Unknown | Ground::Snow | Ground::Stone => FLOOR,
    }
}

/// The name of the texture of the shader `shader` whose ground is
/// `ground`: a word KOTOR's ground rule reads in a texture's name
/// (`collision_odyssey::ground`), where the ground needs one, then letters
/// and digits of a digest of the shader, 16 characters in all.
fn texture_name(shader: &str, ground: Ground) -> String {
    let word = match ground {
        Ground::Snow => "jsnw",
        Ground::Sand => "jsand",
        Ground::Gravel => "jgravel",
        Ground::Mud => "jmud",
        Ground::Water => "jwater",
        Ground::Metal => "j_met",
        _ => "jt",
    };
    let digest = level_digest(shader.as_bytes());
    format!("{word}{}", &digest[..16 - word.len()])
}

/// 14 letters and digits of a digest of `bytes`, after `kind`: a name that
/// fits a resref's 16 characters.
fn named(kind: &str, bytes: &[u8]) -> String {
    format!("{kind}{}", &level_digest(bytes)[..14])
}

/// A sky box built to draw: its model and its six pictures.
#[derive(Debug, Clone)]
pub struct BuiltSky {
    pub model: ModelIr,
    pub textures: BTreeMap<String, TextureIr>,
}

/// The sky box `farbox` built for the new map `module`: its model, named
/// as the scene keeps sky boxes round the camera (`asset_ja::sky`), and
/// its six pictures, which clamp at their edges.
pub fn build_sky(files: &Files, module: &str, farbox: &str) -> Result<BuiltSky, String> {
    let pictures = asset_ja::sky::SIDES.map(|side| format!("{farbox}_{side}"));
    let (mut loaded, missing) = textures(files, pictures.iter());
    if !missing.is_empty() {
        return Err(format!("Jedi Academy has no {}", missing.join(", ")));
    }
    for texture in loaded.values_mut() {
        texture.facts.clamp = true;
    }
    Ok(BuiltSky {
        model: asset_ja::sky::model(module, pictures, SKY_REACH),
        textures: loaded,
    })
}

/// Every Jedi Academy sky box a new map can show (`sky_box_names`).
pub fn sky_boxes(files: &Files) -> Vec<String> {
    sky_box_names(files)
}

/// The cuts that `kept` holds, as the cutter takes them: the rest of the
/// level is room 0, and each cut room follows in the order it was made.
pub fn room_cuts(kept: &CutFile) -> Result<RoomCuts, String> {
    let names: Vec<String> = std::iter::once(kept.rest.clone())
        .chain(kept.rooms.iter().cloned())
        .collect();
    let mut cuts = Vec::with_capacity(kept.cuts.len());
    for cut in &kept.cuts {
        let index = kept
            .rooms
            .iter()
            .position(|name| name == &cut.room)
            .ok_or_else(|| format!("{}: cut names unknown room {:?}", kept.level, cut.room))?;
        cuts.push(Cut {
            room: index + 1,
            shape: Shape {
                points: cut.points.clone(),
                up: cut.up,
                down: cut.down,
                margin: cut.margin,
            },
        });
    }
    Ok(RoomCuts { names, cuts })
}

/// One room cut from a Jedi Academy level and built as KOTOR resources.
#[derive(Debug, Clone)]
pub struct BuiltJaRoom {
    pub level: String,
    pub room: String,
    /// The name of the room's model and walkmesh (`room_resref`).
    pub resref: String,
    /// Where the room's origin lies in the level, in metres.
    pub from: [f32; 3],
    /// The triangles the room's model draws.
    pub triangles: usize,
    /// The triangles of the room's walkmesh.
    pub floor: usize,
    /// Every resource of this room: its MDL, MDX, WOK, textures (TGA and
    /// additive TXI) and lightmaps (TGA).
    pub files: Vec<(String, ResType, Vec<u8>)>,
}

/// Built rooms and light grid for one Jedi Academy level.
#[derive(Debug, Clone)]
pub struct BuiltJaLevel {
    pub path: String,
    pub digest: String,
    pub light_grid: Arc<fmt_ja::bsp::LightGrid>,
    pub rooms: Vec<BuiltJaRoom>,
    pub notes: Vec<String>,
}

/// Builds the rooms of `cut_file` (only those named in `wanted`, when it
/// names some) from `files`. Refuses a level whose bytes have a different
/// digest than `cut_file.digest`.
pub fn build_ja_rooms(
    files: &Files,
    cut_file: &CutFile,
    wanted: Option<&BTreeSet<String>>,
) -> Result<BuiltJaLevel, String> {
    let path = level_path(&cut_file.level);
    let bytes = files
        .read(&path)
        .ok_or_else(|| format!("{path}: not in Jedi Academy's archives"))?;
    let digest = level_digest(&bytes);
    if !cut_file.digest.eq_ignore_ascii_case(&digest) {
        return Err(format!(
            "The installed {path} is not the file its rooms were cut from."
        ));
    }
    let bsp = fmt_ja::bsp::parse(&bytes).map_err(|error| format!("{path}: {error}"))?;
    let cuts = room_cuts(cut_file)?;
    let cutter = cuts.cutter();
    let md3 = |model: &str| fmt_ja::md3::parse(&files.read(model)?).ok();
    let collision = asset_ja::level_collision::collision(&bsp);
    // Each shader's ground, by the material the compiler keeps for it.
    let grounds: BTreeMap<String, Ground> = (bsp.shaders.iter())
        .map(|shader| {
            let ground = asset_ja::level_collision::ground_of(shader.surface_flags);
            (fmt_ja::game_path(&shader.name), ground)
        })
        .collect();
    // Whether each shader stops a body. A shader the level names twice
    // stops one when either does.
    let mut stops: BTreeMap<String, bool> = BTreeMap::new();
    for shader in &bsp.shaders {
        *stops
            .entry(fmt_ja::game_path(&shader.name))
            .or_insert(false) |= asset_ja::level_collision::stops(shader.content_flags);
    }
    let mut notes = Vec::new();
    for name in wanted.into_iter().flatten() {
        if !cuts.names.contains(name) {
            notes.push(format!("{path}: the cut has no room {name:?}"));
        }
    }

    let numbers: Vec<usize> = (0..cuts.names.len())
        .filter(|index| wanted.is_none_or(|wanted| wanted.contains(&cuts.names[*index])))
        .collect();
    let light_grid = Arc::new(bsp.light_grid.clone());

    let mut cut_rooms = Vec::new();
    for drawn in asset_ja::level::rooms(&path, &bsp, &md3, &cutter, &numbers) {
        let name = cuts.names[drawn.room].clone();
        let room_floor = cutter.room_part(&collision.floor, &collision.floor_ground, drawn.room);
        cut_rooms.push((name, drawn, room_floor));
    }
    let shaders: Vec<String> = (cut_rooms.iter())
        .flat_map(|(_, drawn, _)| &drawn.model.meshes)
        .filter_map(|mesh| mesh.texture.clone())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let (decoded, missing) = textures(files, &shaders);
    if !missing.is_empty() {
        notes.push(format!(
            "{path}: {} shaders have no picture: {}",
            missing.len(),
            missing.join(", ")
        ));
    }
    let additive = additive_shaders(files, &shaders);
    let mut texture_names = BTreeMap::new();
    let mut encoded_textures: BTreeMap<String, Vec<(String, ResType, Vec<u8>)>> = BTreeMap::new();
    for shader in &shaders {
        let ground = grounds.get(shader).copied().unwrap_or(Ground::Stone);
        let resref = texture_name(shader, ground);
        if let Some(texture) = decoded.get(shader) {
            match encode_tga(texture) {
                Some(bytes) => {
                    let mut entries = vec![(resref.clone(), ResType::TGA, bytes)];
                    if additive.contains(shader) {
                        entries.push((
                            resref.clone(),
                            ResType::TXI,
                            b"blending additive\r\n".to_vec(),
                        ));
                    }
                    encoded_textures.insert(shader.clone(), entries);
                }
                None => notes.push(format!("{shader}: its picture is not plain colour")),
            }
        }
        texture_names.insert(shader.clone(), resref);
    }
    let two_sided: BTreeSet<&String> = (decoded.iter())
        .filter(|(_, texture)| texture.facts.two_sided)
        .map(|(shader, _)| shader)
        .collect();

    let mut built = Vec::new();
    for (name, drawn, room_floor) in cut_rooms {
        let resref = room_resref(&path, &name);
        let mut room_files: Vec<(String, ResType, Vec<u8>)> = Vec::new();
        let mut seen_keys: BTreeSet<(String, ResType)> = BTreeSet::new();

        // Collect this room's own shader textures.
        let room_shaders: BTreeSet<&String> = drawn
            .model
            .meshes
            .iter()
            .filter_map(|mesh| mesh.texture.as_ref())
            .collect();
        for shader in room_shaders {
            if let Some(entries) = encoded_textures.get(shader) {
                for (tex_resref, restype, bytes) in entries {
                    if seen_keys.insert((tex_resref.clone(), *restype)) {
                        room_files.push((tex_resref.clone(), *restype, bytes.clone()));
                    }
                }
            }
        }

        // The lightmaps: the atlas, and the pages kept beside the level.
        let mut light_names = BTreeMap::new();
        let atlas = named(
            "jl",
            drawn.light.mips.first().map_or(&[][..], Vec::as_slice),
        );
        if seen_keys.insert((atlas.clone(), ResType::TGA)) {
            match encode_tga(&drawn.light) {
                Some(bytes) => room_files.push((atlas.clone(), ResType::TGA, bytes)),
                None => notes.push(format!("{path}: its light is not plain colour")),
            }
        }
        light_names.insert(asset_ja::level::light_name(&path), atlas);
        for page in &drawn.beside {
            let jb_resref = named("jb", format!("{path}#{page}").as_bytes());
            let picture = asset_ja::level::beside_path(&path, *page);
            if seen_keys.insert((jb_resref.clone(), ResType::TGA)) {
                let (loaded, _) = textures(files, std::iter::once(&picture));
                match loaded.get(&picture).and_then(encode_tga) {
                    Some(bytes) => room_files.push((jb_resref.clone(), ResType::TGA, bytes)),
                    None => notes.push(format!("{picture}: not found")),
                }
            }
            light_names.insert(asset_ja::level::beside_name(&path, *page), jb_resref);
        }

        let from = origin(&drawn.model, &room_floor);
        let meshes = written_meshes(
            &resref,
            &drawn.model,
            (&texture_names, &light_names),
            (&two_sided, &stops),
        );
        let triangles = (meshes.iter()).map(|mesh| mesh.triangles.len()).sum();
        let (mdl, mdx) = fmt_odyssey::mdl::written(&resref, &meshes)
            .map_err(|error| format!("{path}, room {name}: {error}"))?;
        let walkmesh = walkmesh(&room_floor);
        room_files.push((resref.clone(), ResType::MDL, mdl));
        room_files.push((resref.clone(), ResType::MDX, mdx));
        room_files.push((resref.clone(), ResType::WOK, walkmesh.write()));
        if triangles == 0 {
            notes.push(format!("{path}: the room {name:?} draws nothing"));
        }
        built.push(BuiltJaRoom {
            level: path.clone(),
            room: name,
            resref,
            from,
            triangles,
            floor: walkmesh.faces.len(),
            files: room_files,
        });
    }
    Ok(BuiltJaLevel {
        path,
        digest,
        light_grid,
        rooms: built,
        notes,
    })
}

/// The light Jedi Academy's renderer gives a model standing at `at` (game
/// space, metres) in a placed Jedi Academy room whose level has `grid`,
/// together with `yaw` (degrees), which turns a direction of the map into
/// one of the level.
pub fn sample_grid_light(
    grid: &fmt_ja::bsp::LightGrid,
    from: [f32; 3],
    position: [f32; 3],
    yaw: f32,
    at: [f32; 3],
) -> (asset_ja::light_grid::ModelLight, f32) {
    // The map places the room's `from` at its position, turned by its yaw,
    // so a place of the map is `from` plus its offset turned back.
    let (sin, cos) = collision::trig::sin_cos_deg(yaw);
    let [x, y, z] = std::array::from_fn(|axis| at[axis] - position[axis]);
    let local = [cos * x + sin * y, -sin * x + cos * y, z];
    let units: [f32; 3] = std::array::from_fn(|axis| (from[axis] + local[axis]) / collision::UNIT);
    let light = asset_ja::light_grid::light_at(grid, [units[0], units[1], units[2] + 1.0]);
    (light, yaw)
}

/// Where a built room's origin lies in the level: the middle of its floor
/// seen from above, at the floor's lowest point. A room with no floor
/// takes its drawn part's middle and lowest point.
fn origin(model: &ModelIr, floor: &[([[f32; 3]; 3], Ground)]) -> [f32; 3] {
    let corners: Vec<[f32; 3]> = if floor.is_empty() {
        (model.meshes.iter())
            .flat_map(|mesh| mesh.positions.iter().copied())
            .collect()
    } else {
        floor.iter().flat_map(|(corners, _)| *corners).collect()
    };
    if corners.is_empty() {
        return [0.0; 3];
    }
    let (mut low, mut high) = ([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]);
    for corner in &corners {
        for axis in 0..3 {
            low[axis] = collision::vector::fmin(low[axis], corner[axis]);
            high[axis] = collision::vector::fmax(high[axis], corner[axis]);
        }
    }
    [(low[0] + high[0]) / 2.0, (low[1] + high[1]) / 2.0, low[2]]
}

/// The meshes of a built room's model: each mesh of `model`, in the
/// level's own coordinates, named after the room, with its texture and its
/// lightmap named as the room's files name them (`names`: by shader, and
/// by the converter's lightmap name). A mesh of more vertices than a mesh
/// may have is split. A mesh drawn from both sides (`two_sided`) has each
/// triangle twice, once each way. A mesh whose shader does not stop a
/// body (`stops`) has a transparency hint of 1.
fn written_meshes(
    resref: &str,
    model: &ModelIr,
    (textures, lights): (&BTreeMap<String, String>, &BTreeMap<String, String>),
    (two_sided, stops): (&BTreeSet<&String>, &BTreeMap<String, bool>),
) -> Vec<WrittenMesh> {
    let mut written = Vec::new();
    for mesh in &model.meshes {
        let shader = mesh.texture.clone().unwrap_or_else(String::new);
        let mut triangles: Vec<[u32; 3]> = mesh.indices.as_chunks::<3>().0.to_vec();
        if two_sided.contains(&shader) {
            let back: Vec<[u32; 3]> = triangles.iter().map(|&[a, b, c]| [a, c, b]).collect();
            triangles.extend(back);
        }
        let template = WrittenMesh {
            name: String::new(),
            texture: textures.get(&shader).cloned().unwrap_or_else(String::new),
            lightmap: (mesh.lightmap.as_ref())
                .and_then(|light| lights.get(light))
                .cloned()
                .unwrap_or_else(String::new),
            positions: Vec::new(),
            normals: Vec::new(),
            uv1: Vec::new(),
            uv2: Vec::new(),
            triangles: Vec::new(),
            material: FLOOR,
            transparency_hint: u32::from(!stops.get(&shader).copied().unwrap_or(true)),
        };
        // The vertices of the piece being made, by their number in the
        // mesh.
        let mut numbers: HashMap<u32, u16> = HashMap::new();
        let mut piece = template.clone();
        for triangle in triangles {
            if piece.positions.len() + 3 > MOST_VERTICES {
                written.push(std::mem::replace(&mut piece, template.clone()));
                numbers.clear();
            }
            let mut corners = [0u16; 3];
            for (slot, &vertex) in corners.iter_mut().zip(&triangle) {
                *slot = *numbers.entry(vertex).or_insert_with(|| {
                    let at = vertex as usize;
                    let position = mesh.positions[at];
                    piece.positions.push(position);
                    piece.normals.push(mesh.normals[at]);
                    piece.uv1.push(mesh.uv1[at]);
                    piece.uv2.push(mesh.uv2[at]);
                    (piece.positions.len() - 1) as u16
                });
            }
            piece.triangles.push(corners);
        }
        if !piece.triangles.is_empty() {
            written.push(piece);
        }
    }
    for (number, mesh) in written.iter_mut().enumerate() {
        mesh.name = format!("{resref}_{number}");
    }
    written
}

/// A walkmesh of the triangles `floor` (metres, wound counter-clockwise
/// seen from above), every face walkable, of the material its ground
/// gives (`material_of`). Corners closer than a tenth of a
/// millimetre are one vertex. Each face's neighbours are the faces that
/// share an edge with it, and the outline is every edge that no other face
/// shares. The walkmesh has no search tree: kjk does not read one.
fn walkmesh(floor: &[([[f32; 3]; 3], Ground)]) -> Walkmesh {
    let mut vertices: Vec<[f32; 3]> = Vec::new();
    let mut by_place: HashMap<[i64; 3], u32> = HashMap::new();
    let mut faces = Vec::new();
    for &(corners, ground) in floor {
        let numbers = corners.map(|corner| {
            let key = corner.map(|part| (f64::from(part) * 10_000.0).round() as i64);
            *by_place.entry(key).or_insert_with(|| {
                vertices.push(corner);
                (vertices.len() - 1) as u32
            })
        });
        if numbers[0] == numbers[1] || numbers[1] == numbers[2] || numbers[0] == numbers[2] {
            continue;
        }
        let [a, b, c] = numbers.map(|number| vertices[number as usize].map(f64::from));
        let u: [f64; 3] = std::array::from_fn(|axis| b[axis] - a[axis]);
        let v: [f64; 3] = std::array::from_fn(|axis| c[axis] - a[axis]);
        let normal = [
            u[1] * v[2] - u[2] * v[1],
            u[2] * v[0] - u[0] * v[2],
            u[0] * v[1] - u[1] * v[0],
        ];
        let length = (normal.iter().map(|part| part * part).sum::<f64>()).sqrt();
        if length <= 1e-9 {
            continue;
        }
        let normal = normal.map(|part| part / length);
        let distance = -(normal[0] * a[0] + normal[1] * a[1] + normal[2] * a[2]);
        faces.push(WalkFace {
            vertices: numbers,
            material: material_of(ground),
            normal: normal.map(|part| part as f32),
            distance: distance as f32,
        });
    }
    // Each edge's faces, by its two vertices in either order.
    let mut sides: HashMap<(u32, u32), Vec<usize>> = HashMap::new();
    for (face, walk) in faces.iter().enumerate() {
        for side in 0..3 {
            let (a, b) = (walk.vertices[side], walk.vertices[(side + 1) % 3]);
            sides
                .entry((a.min(b), a.max(b)))
                .or_default()
                .push(face * 3 + side);
        }
    }
    let mut adjacency = vec![[-1i32; 3]; faces.len()];
    let mut edges = Vec::new();
    for ((face, walk), neighbours) in faces.iter().enumerate().zip(&mut adjacency) {
        for (side, neighbour) in neighbours.iter_mut().enumerate() {
            let (a, b) = (walk.vertices[side], walk.vertices[(side + 1) % 3]);
            let other = sides[&(a.min(b), a.max(b))]
                .iter()
                .copied()
                .find(|&other| other / 3 != face);
            match other {
                Some(other) => *neighbour = other as i32,
                None => edges.push(((face * 3 + side) as i32, -1)),
            }
        }
    }
    let perimeters = if edges.is_empty() {
        Vec::new()
    } else {
        vec![edges.len() as u32]
    };
    Walkmesh {
        area: true,
        use_positions: [[0.0; 3]; 4],
        position: [0.0; 3],
        vertices,
        faces,
        aabb: Vec::new(),
        adjacency,
        edges,
        perimeters,
        aabb_word: 0,
    }
}

/// `texture`'s first picture as an uncompressed 32-bit TGA, its rows in
/// the order the texture keeps them (kjk reads a TGA's rows as they are
/// stored, `fmt_odyssey::texture`). A texture of frames stacked one under
/// another gives its first. When `texture.facts.alpha` is `false` (for
/// example a reflection-masked opaque Jedi Academy wall whose raw alpha
/// channel holds reflection weights), every written alpha byte is `255` so
/// KOTOR does not treat the wall as transparent (finding 13). `None` for a
/// texture that is not plain colour, or larger than a TGA holds.
pub fn encode_tga(texture: &TextureIr) -> Option<Vec<u8>> {
    if texture.encoding != Encoding::Rgba8 {
        return None;
    }
    let frames = texture.facts.strip.map_or(1, |strip| strip.frames.max(1));
    let (width, height) = (texture.width, texture.height / frames);
    let (wide, high) = (u16::try_from(width).ok()?, u16::try_from(height).ok()?);
    let texels = texture.mips.first()?;
    let count = width as usize * height as usize;
    let texels = texels.get(..count * 4)?;
    let opaque = !texture.facts.alpha;
    let mut out = Vec::with_capacity(18 + count * 4);
    out.extend_from_slice(&[0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    out.extend_from_slice(&wide.to_le_bytes());
    out.extend_from_slice(&high.to_le_bytes());
    out.extend_from_slice(&[32, 8]);
    for &[red, green, blue, alpha] in texels.as_chunks::<4>().0 {
        let alpha = if opaque { 255 } else { alpha };
        out.extend_from_slice(&[blue, green, red, alpha]);
    }
    Some(out)
}
