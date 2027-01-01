//! The props and panels that a mod places in a KOTOR area (`level_data`),
//! drawn in the area's scene. Play draws the ones in force for the module from
//! `LevelData` (`add_from_level_data`); Studio draws its own props and panels.
//!
//! A Jedi Academy prop's model is an MD3 from Jedi Academy's `base/`
//! archives. Its surfaces become meshes of one node, in Jedi Academy's
//! units turned to metres (`collision::UNIT`) and scaled by the prop's
//! scale. Its textures are read through the surfaces' shaders, as the Jedi
//! Academy viewer reads them (`viewer_ja::textures`).
//!
//! A KOTOR prop's model is one of the area's own game's models
//! (`kotor_model`), drawn at rest: its meshes are moved to where its nodes
//! hold them and become meshes of one node, so it scales and is lit as a
//! Jedi Academy prop is. A panel is a box with one of the game's textures
//! (`panel_mesh`).

use std::collections::{BTreeMap, HashSet};

use asset_odyssey::model::{IDENTITY, MeshIr, ModelIr, NodeIr};
use asset_odyssey::texture::TextureIr;
use level_data::area::{Panel, Prop, Source};
use vfs::resolver::Resolver;

use crate::level_data::{BakeSource, LevelData};
use crate::viewer::{LoadedScene, Placed};
use crate::viewer_ja::Files;

/// Either a prop (`[[prop]]`) or a panel (`[[panel]]`) from `level_data`.
#[derive(Clone, Copy, Debug)]
pub enum SceneProp<'a> {
    Prop(&'a Prop),
    Panel(&'a Panel),
}

impl<'a> SceneProp<'a> {
    pub fn name(&self) -> &'a str {
        match self {
            SceneProp::Prop(prop) => &prop.name,
            SceneProp::Panel(panel) => &panel.name,
        }
    }

    pub fn position(&self) -> [f32; 3] {
        match self {
            SceneProp::Prop(prop) => prop.position,
            SceneProp::Panel(panel) => panel.position,
        }
    }

    pub fn yaw(&self) -> f32 {
        match self {
            SceneProp::Prop(prop) => prop.yaw,
            SceneProp::Panel(panel) => panel.yaw,
        }
    }

    pub fn scale(&self) -> f32 {
        match self {
            SceneProp::Prop(prop) => prop.scale,
            SceneProp::Panel(panel) => panel.scale,
        }
    }

    pub fn is_ja(&self) -> bool {
        matches!(self, SceneProp::Prop(prop) if prop.source == Source::Ja)
    }

    pub fn kind_prefix(&self) -> &'static str {
        match self {
            SceneProp::Prop(_) => "prop:",
            SceneProp::Panel(_) => "panel:",
        }
    }

    pub fn key(&self) -> String {
        match self {
            SceneProp::Prop(prop) => prop.key(),
            SceneProp::Panel(panel) => panel.key(),
        }
    }

    pub fn shape_key(&self) -> String {
        match self {
            SceneProp::Prop(prop) => prop.key(),
            SceneProp::Panel(panel) => panel.shape_key(),
        }
    }
}

/// The light a prop gives itself, 0 to 1 of its texture's own colour, where
/// the room's light at it is not known (`room_glow`): an area whose rooms
/// have no lightmaps, or a prop over no room's floor. A KOTOR room is lit
/// by its lightmaps, which a Jedi Academy prop has none of, and the area's
/// ambient light alone leaves a prop nearly black.
const PROP_GLOW: f32 = 0.45;

/// How much stronger a baked lightmap shows than it is stored
/// (`BAKED_GAIN` in `odyssey_bindings.wesl`).
const BAKED_GAIN: f32 = 2.0;

/// How far over the floor (metres) a prop's light is read: where the light
/// probes stand (`light_probes`).
const PROBE_RISE: f32 = 1.0;

/// How far (metres) under and over a prop its room's floor is looked for.
const FLOOR_BELOW: f32 = 3.0;
const FLOOR_ABOVE: f32 = 0.5;

/// The room's light at a prop whose resolved floor sample is `floor`, as a glow.
fn room_glow(scene: &LoadedScene, floor: Option<(usize, bevy::math::Vec3)>) -> Option<[f32; 3]> {
    let (room, sample) = floor?;
    let probe = scene
        .probes
        .light_at(&scene.rooms, Some(room), sample)
        .ok()?;
    let light = probe.light;
    if probe.hybrid {
        return Some(
            light[crate::light_probes::FROM_ABOVE]
                .clamp(bevy::math::Vec3::ZERO, bevy::math::Vec3::ONE)
                .powf(1.0 / crate::stored_fill::GAMMA)
                .to_array(),
        );
    }
    use crate::light_mode::Mode;
    let kept = match scene.lighting_mode {
        Mode::Off => 1.0,
        Mode::Baked => BAKED_GAIN,
        Mode::Live => 0.5,
        Mode::LampsOnly => 0.0,
    };
    Some(
        (light[crate::light_probes::FROM_ABOVE] * kept)
            .min(bevy::math::Vec3::ONE)
            .to_array(),
    )
}

/// Precomputed 2D room AABBs for fast floor queries across props (finding 61).
struct RoomFloorBounds {
    room: usize,
    min_x: f32,
    max_x: f32,
    min_y: f32,
    max_y: f32,
}

struct FloorIndex {
    rooms: Vec<RoomFloorBounds>,
}

impl FloorIndex {
    fn new(scene: &LoadedScene) -> Self {
        let mut rooms = Vec::with_capacity(scene.rooms.len());
        for (index, room) in scene.rooms.iter().enumerate() {
            if room.floor.is_empty() {
                continue;
            }
            let (mut min_x, mut max_x) = (f32::INFINITY, f32::NEG_INFINITY);
            let (mut min_y, mut max_y) = (f32::INFINITY, f32::NEG_INFINITY);
            for tri in &room.floor {
                for p in tri {
                    min_x = min_x.min(p[0]);
                    max_x = max_x.max(p[0]);
                    min_y = min_y.min(p[1]);
                    max_y = max_y.max(p[1]);
                }
            }
            rooms.push(RoomFloorBounds {
                room: index,
                min_x,
                max_x,
                min_y,
                max_y,
            });
        }
        FloorIndex { rooms }
    }

    /// Where a prop standing at `at` reads its light: the room and the place a
    /// metre over the floor (`PROBE_RISE`). Skips rooms whose 2D AABB does not
    /// contain `(at[0], at[1])` before scanning triangles, and only scans for
    /// the nearest floor centroid when no floor lies directly under `at`.
    fn floor_for(&self, scene: &LoadedScene, at: [f32; 3]) -> Option<(usize, bevy::math::Vec3)> {
        let mut near: Option<(usize, f32)> = None;
        let mut under: Option<(usize, f32)> = None;
        for bounds in &self.rooms {
            if at[0] < bounds.min_x
                || at[0] > bounds.max_x
                || at[1] < bounds.min_y
                || at[1] > bounds.max_y
            {
                continue;
            }
            for [a, b, c] in &scene.rooms[bounds.room].floor {
                if let Some(z) = crate::scene::height_at(*a, *b, *c, at[0], at[1])
                    && z <= at[2] + FLOOR_ABOVE
                {
                    if z >= at[2] - FLOOR_BELOW && near.is_none_or(|(_, higher)| z > higher) {
                        near = Some((bounds.room, z));
                    }
                    if under.is_none_or(|(_, higher)| z > higher) {
                        under = Some((bounds.room, z));
                    }
                }
            }
        }
        let rise = |x: f32, y: f32, z: f32| bevy::math::Vec3::new(x, y, z + PROBE_RISE);
        if let Some((room, z)) = near.or(under) {
            return Some((room, rise(at[0], at[1], z)));
        }
        let mut nearest: Option<(usize, f32, [f32; 3])> = None;
        for bounds in &self.rooms {
            let dx = if at[0] < bounds.min_x {
                bounds.min_x - at[0]
            } else if at[0] > bounds.max_x {
                at[0] - bounds.max_x
            } else {
                0.0
            };
            let dy = if at[1] < bounds.min_y {
                bounds.min_y - at[1]
            } else if at[1] > bounds.max_y {
                at[1] - bounds.max_y
            } else {
                0.0
            };
            if nearest.is_some_and(|(_, closer, _)| dx * dx + dy * dy >= closer) {
                continue;
            }
            for [a, b, c] in &scene.rooms[bounds.room].floor {
                let middle: [f32; 3] =
                    std::array::from_fn(|axis| (a[axis] + b[axis] + c[axis]) / 3.0);
                let away = (middle[0] - at[0]).powi(2) + (middle[1] - at[1]).powi(2);
                if nearest.is_none_or(|(_, closer, _)| away < closer) {
                    nearest = Some((bounds.room, away, middle));
                }
            }
        }
        nearest.map(|(room, _, [x, y, z])| (room, rise(x, y, z)))
    }
}

/// The side of a triangle's block in a prop's grid lightmap, in texels.
const GRID_BLOCK: usize = 2;

/// Lights the prop `made` (placed as `prop`) with the Jedi Academy light
/// `light` of the room it stands in, whose yaw is `room_yaw` (degrees), as
/// Jedi Academy lights a model: each corner takes the ambient light and
/// the directed light by how much its normal faces it
/// (`ModelLight::shade`). The light is stored as a lightmap of its own,
/// named `name`, a block of 2 by 2 texels for each triangle with its
/// corners' light, as the level's converter stores a model's light in a
/// room. Each mesh's corners are made its triangles' own, so each has its
/// place in the lightmap. The prop then glows not at all: its lightmap is
/// its light, as a room's is.
fn lit_by_grid(
    made: &mut Placed,
    prop: SceneProp<'_>,
    (light, room_yaw): (&asset_ja::light_grid::ModelLight, f32),
    name: &str,
) -> TextureIr {
    let (sin, cos) = collision::trig::sin_cos_deg(-room_yaw);
    let to_level = |n: [f32; 3]| [cos * n[0] - sin * n[1], sin * n[0] + cos * n[1], n[2]];
    let scale = prop.scale();
    let shade = |normal: [f32; 3], _: bevy::math::Vec3| {
        light.shade(to_level(normal).map(|part| part * scale))
    };
    lit_per_corner(made, name, &shade)
}

/// A corner whose light from above is less than this share of the middle
/// value of its prop's corners read a pocket the rest of the prop is not in
/// (`lit_by_probes`).
const POCKET_SHARE: f32 = 0.35;

/// Lights the prop `made` under a bake that does not hold it, from the
/// light probes' six sides (`AreaProbes::light_at`, which holds the baked
/// lightmaps' light).
fn lit_by_probes(
    made: &mut Placed,
    base: &[bevy::math::Vec3; 6],
    light_near: &dyn Fn(bevy::math::Vec3) -> Option<[bevy::math::Vec3; 6]>,
    name: &str,
) -> TextureIr {
    use bevy::math::Vec3;
    let frame = crate::scene::placement(made);
    let luma = |light: Vec3| light.dot(Vec3::new(0.2126, 0.7152, 0.0722));
    let key = |at: Vec3| ((at.x * 100.0).round() as i64, (at.y * 100.0).round() as i64);
    let mut read: BTreeMap<(i64, i64), Option<[Vec3; 6]>> = BTreeMap::new();
    for mesh in &made.ir.meshes {
        for &at in &mesh.indices {
            let Some(point) = mesh.positions.get(at as usize) else {
                continue;
            };
            let at = frame.transform_point3(Vec3::from_array(*point));
            read.entry(key(at)).or_insert_with(|| light_near(at));
        }
    }
    let mut above: Vec<f32> = (read.values().flatten())
        .map(|light| luma(light[crate::light_probes::FROM_ABOVE]))
        .collect();
    above.sort_by(f32::total_cmp);
    let middle = above.get(above.len() / 2).copied().unwrap_or(0.0);
    let reading = |at: Vec3| -> [Vec3; 6] {
        match read.get(&key(at)).copied().flatten() {
            Some(light)
                if luma(light[crate::light_probes::FROM_ABOVE]) >= POCKET_SHARE * middle =>
            {
                light
            }
            _ => *base,
        }
    };
    let shade = |normal: [f32; 3], at: Vec3| {
        let light = reading(at);
        let [x, y, z] = normal;
        let length = (x * x + y * y + z * z).sqrt();
        if length <= 0.0 {
            return [0u8; 3];
        }
        let [x, y, z] = [x / length, y / length, z / length];
        let east_west = if x > 0.0 { light[0] } else { light[1] };
        let up_down = if z > 0.0 { light[2] } else { light[3] };
        let north_south = if y > 0.0 { light[5] } else { light[4] };
        let lit = east_west * x * x + up_down * z * z + north_south * y * y;
        lit.to_array()
            .map(|part| (part * 255.0).round().clamp(0.0, 255.0) as u8)
    };
    lit_per_corner(made, name, &shade)
}

/// Gives the prop `made` a lightmap of its own named `name`, laid out as a
/// block of 2 by 2 texels for each triangle. Returns the lightmap's side in
/// texels.
pub fn lay_out(made: &mut Placed, name: &str) -> usize {
    let triangles: usize = (made.ir.meshes.iter())
        .map(|mesh| mesh.indices.len() / 3)
        .sum();
    let across = (triangles as f32).sqrt().ceil().max(1.0) as usize;
    let side = across * GRID_BLOCK;
    let mut block = 0usize;
    for mesh in &mut made.ir.meshes {
        let mut positions = Vec::with_capacity(mesh.indices.len());
        let (mut normals, mut uv1, mut uv2) = (Vec::new(), Vec::new(), Vec::new());
        for triangle in mesh.indices.as_chunks::<3>().0 {
            let (Some(&p0), Some(&p1), Some(&p2)) = (
                mesh.positions.get(triangle[0] as usize),
                mesh.positions.get(triangle[1] as usize),
                mesh.positions.get(triangle[2] as usize),
            ) else {
                continue;
            };
            let tri_positions = [p0, p1, p2];
            let (left, top) = (block % across * GRID_BLOCK, block / across * GRID_BLOCK);
            for (corner, &at) in triangle.iter().enumerate() {
                let at = at as usize;
                positions.push(tri_positions[corner]);
                normals.push(mesh.normals.get(at).copied().unwrap_or([0.0, 0.0, 1.0]));
                uv1.push(mesh.uv1.get(at).copied().unwrap_or([0.0; 2]));
                let (column, row) = (corner % 2, corner / 2);
                uv2.push([
                    (left + column) as f32 / side as f32 + 0.5 / side as f32,
                    (top + row) as f32 / side as f32 + 0.5 / side as f32,
                ]);
            }
            block += 1;
        }
        mesh.indices = (0..positions.len() as u32).collect();
        mesh.positions = positions;
        mesh.normals = normals;
        mesh.uv1 = uv1;
        mesh.uv2 = uv2;
        mesh.lightmap = Some(name.to_string());
        mesh.self_illum = [0.0; 3];
    }
    side
}

/// Lights the prop `made` by `shade`, kept as a lightmap of its own named
/// `name` (`lay_out`).
fn lit_per_corner(
    made: &mut Placed,
    name: &str,
    shade: &dyn Fn([f32; 3], bevy::math::Vec3) -> [u8; 3],
) -> TextureIr {
    use bevy::math::Vec3;
    let side = lay_out(made, name);
    let across = side / GRID_BLOCK;
    let mut rgba = vec![255u8; side * side * 4];
    let frame = crate::scene::placement(made);
    let mut block = 0usize;
    for mesh in &made.ir.meshes {
        for (positions, normals) in
            (mesh.positions.as_chunks::<3>().0.iter()).zip(mesh.normals.as_chunks::<3>().0)
        {
            let (left, top) = (block % across * GRID_BLOCK, block / across * GRID_BLOCK);
            let colours: [[u8; 3]; 3] = std::array::from_fn(|corner| {
                let normal = frame.transform_vector3(Vec3::from_array(normals[corner]));
                let at = frame.transform_point3(Vec3::from_array(positions[corner]));
                shade(normal.to_array(), at)
            });
            let fourth: [u8; 3] = std::array::from_fn(|channel| {
                ((u16::from(colours[1][channel]) + u16::from(colours[2][channel])) / 2) as u8
            });
            for (texel, colour) in [colours[0], colours[1], colours[2], fourth]
                .iter()
                .enumerate()
            {
                let (x, y) = (left + texel % 2, top + texel / 2);
                let at = (y * side + x) * 4;
                rgba[at..at + 3].copy_from_slice(colour);
            }
            block += 1;
        }
    }
    lightmap_of(side as u32, side as u32, rgba)
}

/// A lightmap of `width` by `height` texels from its RGBA bytes.
fn lightmap_of(width: u32, height: u32, rgba: Vec<u8>) -> TextureIr {
    TextureIr {
        width,
        height,
        encoding: asset_odyssey::texture::Encoding::Rgba8,
        mips: vec![rgba],
        cube: false,
        frames: 1,
        facts: asset_odyssey::texture::TextureFacts::default(),
        faces: Vec::new(),
        frame_mips: Vec::new(),
    }
}

/// The collision-free name of the lightmap a bake gives `prop`
/// (`kjk detail-bake`). Appends an 8-hex-digit BLAKE3 suffix over the prop's
/// kind and full un-sanitized name so names differing only in case,
/// punctuation, or kind (`Prop` vs `Panel`) never collide (finding 79).
pub fn baked_name(prop: SceneProp<'_>) -> String {
    let sanitized: String = (prop.name().chars())
        .map(|c| match c {
            'a'..='z' | 'A'..='Z' | '0'..='9' | '-' | '_' => c.to_ascii_lowercase(),
            _ => '_',
        })
        .collect();
    let kind_tag = match prop {
        SceneProp::Prop(_) => "prop:",
        SceneProp::Panel(_) => "panel:",
    };
    let mut hasher = blake3::Hasher::new();
    hasher.update(kind_tag.as_bytes());
    hasher.update(prop.name().as_bytes());
    let hash = hasher.finalize();
    let bytes = hash.as_bytes();
    format!(
        "jprop_{sanitized}_{:02x}{:02x}{:02x}{:02x}",
        bytes[0], bytes[1], bytes[2], bytes[3]
    )
}

/// The file beside a bake's lightmaps that lists the props it baked
/// (`kjk detail-bake`).
pub const BAKED_PROPS: &str = "props.txt";

/// The line of `BAKED_PROPS` for `prop`, whose lightmap is `name`.
pub fn baked_line(prop: SceneProp<'_>, name: &str) -> String {
    let [x, y, z] = prop.position();
    format!(
        "{name} {x:.3} {y:.3} {z:.3} {:.2} {:.3} {}",
        prop.yaw(),
        prop.scale(),
        prop.shape_key()
    )
}

/// A [`BakeSource`] and its `BAKED_PROPS` lines indexed into a `HashSet` for
/// O(1) lookup per prop (finding 61).
struct BakedProps {
    source: BakeSource,
    lines: HashSet<String>,
}

/// Reads `BAKED_PROPS` from each bake source in `bakes` (last winning first).
fn baked_props(bakes: &[BakeSource]) -> Vec<BakedProps> {
    bakes
        .iter()
        .rev()
        .filter_map(|source| {
            let text = source.read_text(BAKED_PROPS)?;
            let lines: HashSet<String> = text
                .lines()
                .map(str::trim)
                .filter(|line| !line.is_empty() && !line.starts_with('#'))
                .map(str::to_string)
                .collect();
            Some(BakedProps {
                source: source.clone(),
                lines,
            })
        })
        .collect()
}

/// Decodes one baked lightmap named `name` (`.klm` preferred, else `.png`)
/// from `source`. When `keep_mips` is false, a decoded `.klm` keeps only its
/// first mip level so tightly packed per-triangle blocks do not bleed.
pub(crate) fn decode_baked_lightmap(
    source: &BakeSource,
    name: &str,
    keep_mips: bool,
) -> Option<TextureIr> {
    let klm_file = format!("{name}.klm");
    if let Some(bytes) = source.read(&klm_file) {
        match asset_odyssey::lightmap::decode_klm(&bytes) {
            Some(mut lightmap) => {
                if !keep_mips {
                    lightmap.mips.truncate(1);
                }
                return Some(lightmap);
            }
            None => {
                bevy::log::warn!(
                    "baked lightmap {klm_file} in {} does not read",
                    source.label()
                );
            }
        }
    }
    let png_file = format!("{name}.png");
    if let Some(bytes) = source.read(&png_file) {
        match image::load_from_memory(&bytes) {
            Ok(picture) => {
                let picture = picture.into_rgba8();
                let mut lightmap =
                    lightmap_of(picture.width(), picture.height(), picture.into_raw());
                lightmap.facts.clamp = true;
                return Some(lightmap);
            }
            Err(error) => {
                bevy::log::warn!(
                    "baked lightmap {png_file} in {} does not read: {error}",
                    source.label()
                );
            }
        }
    }
    None
}

/// The lightmap a bake gives `prop`, read exclusively through [`BakeSource`].
fn baked_lightmap(prop: SceneProp<'_>, bakes: &[BakedProps]) -> Option<TextureIr> {
    let name = baked_name(prop);
    let line = baked_line(prop, &name);
    for BakedProps { source, lines } in bakes {
        if !lines.contains(&line) {
            continue;
        }
        if let Some(lightmap) = decode_baked_lightmap(source, &name, false) {
            return Some(lightmap);
        }
    }
    None
}

/// A prop's model read once: its meshes at scale 1 (metres) and the
/// textures they name.
#[derive(Clone)]
pub struct PropModel {
    pub ir: ModelIr,
    pub textures: BTreeMap<String, TextureIr>,
}

/// Each vertex's normal: the sum of the normals of the faces that use it,
/// each as long as its face is large, made one long. `triangles` wind
/// counter-clockwise seen from outside (`wound`).
fn normals(positions: &[[f32; 3]], triangles: &[[u32; 3]]) -> Vec<[f32; 3]> {
    let mut sums = vec![[0.0f32; 3]; positions.len()];
    for triangle in triangles {
        let [a, b, c] = triangle.map(|at| positions.get(at as usize).copied());
        let (Some(a), Some(b), Some(c)) = (a, b, c) else {
            continue;
        };
        let u = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
        let v = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
        let n = [
            u[1] * v[2] - u[2] * v[1],
            u[2] * v[0] - u[0] * v[2],
            u[0] * v[1] - u[1] * v[0],
        ];
        for at in triangle {
            if let Some(sum) = sums.get_mut(*at as usize) {
                for axis in 0..3 {
                    sum[axis] += n[axis];
                }
            }
        }
    }
    sums.into_iter()
        .map(|sum| {
            let length = (sum[0] * sum[0] + sum[1] * sum[1] + sum[2] * sum[2]).sqrt();
            if length > 0.0 {
                sum.map(|value| value / length)
            } else {
                [0.0, 0.0, 1.0]
            }
        })
        .collect()
}

/// An MD3 surface's triangles as the scene draws them (flipped from clockwise
/// to counter-clockwise).
fn wound(triangles: &[[u32; 3]]) -> Vec<[u32; 3]> {
    triangles.iter().map(|&[a, b, c]| [a, c, b]).collect()
}

/// An MD3 as a model of one node, in metres. A surface named as JA's tags
/// are (`tag_…`) or with no triangles is left out.
pub fn model(name: &str, md3: &fmt_ja::md3::Md3) -> ModelIr {
    let meshes = md3
        .surfaces
        .iter()
        .filter(|surface| !surface.name.to_ascii_lowercase().starts_with("tag_"))
        .filter(|surface| !surface.triangles.is_empty())
        .map(|surface| (surface, wound(&surface.triangles)))
        .map(|(surface, triangles)| MeshIr {
            node: 0,
            positions: surface
                .positions
                .iter()
                .map(|point| point.map(|value| value * collision::UNIT))
                .collect(),
            normals: normals(&surface.positions, &triangles),
            uv1: surface.uvs.clone(),
            uv2: Vec::new(),
            indices: triangles.iter().flatten().copied().collect(),
            texture: surface
                .shaders
                .first()
                .map(|shader| fmt_ja::game_path(shader))
                .filter(|shader| !shader.is_empty()),
            lightmap: None,
            transparency_hint: 0,
            skinned: false,
            shadow: true,
            self_illum: [PROP_GLOW; 3],
            alpha: 1.0,
            ambient: [1.0; 3],
            diffuse: [1.0; 3],
            uv_scroll: None,
            skin: None,
            dangly: None,
            referenced: false,
        })
        .collect();
    ModelIr {
        id: 0,
        name: name.to_string(),
        supermodel: None,
        nodes: vec![NodeIr {
            name: name.to_string(),
            parent: None,
            translation: [0.0; 3],
            rotation: [0.0, 0.0, 0.0, 1.0],
            world: IDENTITY,
            animated: false,
        }],
        meshes,
        lights: Vec::new(),
        emitters: Vec::new(),
        animations: Vec::new(),
        animation_scale: 1.0,
        affected_by_fog: true,
        refusals: Vec::new(),
        folded: Vec::new(),
        face: None,
    }
}

/// Where props' models and textures are read from: Jedi Academy's
/// archives for a Jedi Academy prop, and the area's own game for a KOTOR
/// prop and for a panel.
#[derive(Clone, Copy)]
pub struct Sources<'a> {
    pub ja: Option<&'a Files<'a>>,
    pub game: Option<&'a Resolver>,
}

/// `prop`'s model, read from where its source keeps it. A panel's is a panel
/// of the default size with its texture: `placed` shapes it.
pub fn read_prop(sources: Sources, prop: SceneProp<'_>) -> Result<PropModel, String> {
    let game = || {
        sources
            .game
            .ok_or_else(|| "its game is not open".to_string())
    };
    match prop {
        SceneProp::Prop(prop) if prop.source == Source::Ja => match sources.ja {
            Some(files) => read(files, &prop.model),
            None => Err("Jedi Academy is not installed".to_string()),
        },
        SceneProp::Prop(prop) => kotor_model(game()?, &prop.model),
        SceneProp::Panel(panel) => panel_model(game()?, &panel.texture),
    }
}

/// A point moved by a node's matrix (`NodeIr::world`).
fn moved(matrix: &asset_odyssey::model::Matrix, point: [f32; 3], translate: bool) -> [f32; 3] {
    [0, 1, 2].map(|row| {
        (0..3).map(|k| matrix[row][k] * point[k]).sum::<f32>()
            + if translate { matrix[row][3] } else { 0.0 }
    })
}

/// The game's model `name` as scenery, with its textures: its drawn meshes
/// at rest, each moved to where its node holds it, as meshes of one node.
pub fn kotor_model(resolver: &Resolver, name: &str) -> Result<PropModel, String> {
    let read = crate::viewer::model(resolver, name)?
        .ok_or_else(|| format!("the game has no model {name}"))?;
    let meshes: Vec<MeshIr> = (read.meshes.iter())
        .filter(|mesh| !mesh.referenced)
        .map(|mesh| {
            let world = read
                .nodes
                .get(mesh.node)
                .map_or(IDENTITY, |node| node.world);
            let mut flat = mesh.clone();
            flat.node = 0;
            flat.positions = (mesh.positions.iter())
                .map(|point| moved(&world, *point, true))
                .collect();
            flat.normals = (mesh.normals.iter())
                .map(|normal| moved(&world, *normal, false))
                .collect();
            flat.lightmap = None;
            flat.uv2 = Vec::new();
            flat.skinned = false;
            flat.skin = None;
            flat.dangly = None;
            flat
        })
        .collect();
    if meshes.is_empty() {
        return Err(format!("the model {name} has no mesh to draw"));
    }
    let ir = ModelIr {
        meshes,
        ..one_node(name)
    };
    let (textures, _) = crate::viewer::textures(resolver, [&Placed::at(ir.clone(), [0.0; 3])]);
    Ok(PropModel { ir, textures })
}

/// The box round `model`'s meshes (its own space, metres): its low and its
/// high corner.
pub fn bounds(model: &PropModel) -> Option<([f32; 3], [f32; 3])> {
    let mut points = (model.ir.meshes.iter()).flat_map(|mesh| mesh.positions.iter().copied());
    let first = points.next()?;
    Some(points.fold((first, first), |(low, high), point| {
        (
            [0, 1, 2].map(|axis| low[axis].min(point[axis])),
            [0, 1, 2].map(|axis| high[axis].max(point[axis])),
        )
    }))
}

/// A panel's model with the game's texture `texture`.
pub fn panel_model(resolver: &Resolver, texture: &str) -> Result<PropModel, String> {
    let read = crate::viewer::texture(resolver, texture)
        .ok_or_else(|| format!("the game has no texture {texture}"))?;
    let (size, tile) = level_data::area::NEW_PANEL;
    Ok(PropModel {
        ir: ModelIr {
            meshes: vec![panel_mesh(texture, size, tile, [0.0; 2])],
            ..one_node(texture)
        },
        textures: BTreeMap::from([(texture.to_string(), read)]),
    })
}

/// A panel's mesh: a box `size` long along X, Y and Z, its underside's
/// middle at the origin, drawn with `texture`.
pub fn panel_mesh(texture: &str, size: [f32; 3], tile: f32, offset: [f32; 2]) -> MeshIr {
    let half = [size[0] * 0.5, size[1] * 0.5];
    let middle = [0.0, 0.0, size[2] * 0.5];
    const FACES: [([f32; 3], [f32; 3]); 6] = [
        ([1.0, 0.0, 0.0], [0.0, 0.0, 1.0]),
        ([-1.0, 0.0, 0.0], [0.0, 0.0, 1.0]),
        ([0.0, 1.0, 0.0], [0.0, 0.0, 1.0]),
        ([0.0, -1.0, 0.0], [0.0, 0.0, 1.0]),
        ([0.0, 0.0, 1.0], [0.0, 1.0, 0.0]),
        ([0.0, 0.0, -1.0], [0.0, 1.0, 0.0]),
    ];
    let reach = [half[0], half[1], size[2] * 0.5];
    let dot = |a: [f32; 3], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let tile = tile.max(level_data::area::TILES.0);
    let mut positions = Vec::with_capacity(24);
    let mut normals = Vec::with_capacity(24);
    let mut uv1 = Vec::with_capacity(24);
    let mut indices = Vec::with_capacity(36);
    for (normal, up) in FACES {
        let right = [
            up[1] * normal[2] - up[2] * normal[1],
            up[2] * normal[0] - up[0] * normal[2],
            up[0] * normal[1] - up[1] * normal[0],
        ];
        let along = |way: [f32; 3]| dot(way.map(f32::abs), reach);
        let first = positions.len() as u32;
        for (side, height) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
            let point: [f32; 3] = std::array::from_fn(|axis| {
                middle[axis]
                    + normal[axis] * along(normal)
                    + right[axis] * along(right) * side
                    + up[axis] * along(up) * height
            });
            positions.push(point);
            normals.push(normal);
            uv1.push([
                dot(point, right) / tile + offset[0],
                dot(point, up) / tile + offset[1],
            ]);
        }
        indices.extend([first, first + 1, first + 2, first, first + 2, first + 3]);
    }
    MeshIr {
        node: 0,
        positions,
        normals,
        uv1,
        uv2: Vec::new(),
        indices,
        texture: Some(texture.to_string()),
        lightmap: None,
        transparency_hint: 0,
        skinned: false,
        shadow: true,
        self_illum: [PROP_GLOW; 3],
        alpha: 1.0,
        ambient: [1.0; 3],
        diffuse: [1.0; 3],
        uv_scroll: None,
        skin: None,
        dangly: None,
        referenced: false,
    }
}

/// A model named `name` with one node at rest and nothing else.
fn one_node(name: &str) -> ModelIr {
    ModelIr {
        id: 0,
        name: name.to_string(),
        supermodel: None,
        nodes: vec![NodeIr {
            name: name.to_string(),
            parent: None,
            translation: [0.0; 3],
            rotation: [0.0, 0.0, 0.0, 1.0],
            world: IDENTITY,
            animated: false,
        }],
        meshes: Vec::new(),
        lights: Vec::new(),
        emitters: Vec::new(),
        animations: Vec::new(),
        animation_scale: 1.0,
        affected_by_fog: true,
        refusals: Vec::new(),
        folded: Vec::new(),
        face: None,
    }
}

/// The model at `path` in Jedi Academy's archives, with its textures.
pub fn read(files: &Files, path: &str) -> Result<PropModel, String> {
    let bytes = files
        .read(path)
        .ok_or(format!("{path}: not in Jedi Academy's archives"))?;
    let md3 = fmt_ja::md3::parse(&bytes).map_err(|error| format!("{path}: {error}"))?;
    let ir = model(path, &md3);
    let names: Vec<String> = ir.meshes.iter().filter_map(|m| m.texture.clone()).collect();
    let (textures, _) = crate::viewer_ja::textures(files, &names);
    Ok(PropModel { ir, textures })
}

/// `prop` placed: its model scaled, at its position, turned by its yaw. A
/// panel's model is shaped here, to its own size, tile and offset.
pub fn placed(model: &PropModel, prop: SceneProp<'_>) -> Placed {
    let mut ir = model.ir.clone();
    match prop {
        SceneProp::Panel(panel) => {
            let size = panel.size.map(|side| side * panel.scale);
            ir.meshes = vec![panel_mesh(&panel.texture, size, panel.tile, panel.offset)];
        }
        SceneProp::Prop(prop) => {
            for mesh in &mut ir.meshes {
                for point in &mut mesh.positions {
                    *point = point.map(|value| value * prop.scale);
                }
            }
        }
    }
    Placed {
        facing: prop.yaw().to_radians(),
        ..Placed::at(ir, prop.position())
    }
}

/// Adds `props` to `scene`, reading each model once into `cache`. When
/// `grid_light` is given, props standing in a Jedi Academy room (outside a
/// bake) are lit by that room's Jedi Academy light grid (`lit_by_grid`).
/// Returns each prop's model index in the scene (`None` for one that does not
/// read) and why each that does not read.
pub fn add(
    scene: &mut LoadedScene,
    sources: Sources,
    bake_sources: &[BakeSource],
    grid_light: Option<(&map_build::MapProvider, &str)>,
    cache: &mut BTreeMap<String, Result<PropModel, String>>,
    props: &[SceneProp<'_>],
) -> (Vec<Option<usize>>, Vec<String>) {
    let mut indices = Vec::new();
    let mut notes = Vec::new();
    let under_bake = scene.lighting_mode == crate::light_mode::Mode::Baked;
    let bakes = if under_bake && !props.is_empty() {
        baked_props(bake_sources)
    } else {
        Vec::new()
    };
    let floor_index = (!props.is_empty()).then(|| FloorIndex::new(scene));
    for &prop in props {
        let key = prop.key();
        if !cache.contains_key(&key) {
            cache.insert(key.clone(), read_prop(sources, prop));
        }
        match &cache[&key] {
            Ok(model) => {
                for (name, texture) in &model.textures {
                    scene
                        .textures
                        .entry(name.clone())
                        .or_insert_with(|| texture.clone());
                }
                indices.push(Some(scene.models.len()));
                let mut made = placed(model, prop);
                let from_bake = under_bake.then(|| baked_lightmap(prop, &bakes)).flatten();
                if let Some(lightmap) = from_bake {
                    let name = baked_name(prop);
                    lay_out(&mut made, &name);
                    scene.textures.insert(name, lightmap);
                    made.room_glow = true;
                    scene.models.push(made);
                    continue;
                }
                let floor = floor_index
                    .as_ref()
                    .and_then(|idx| idx.floor_for(scene, prop.position()));
                // A prop in a room cut from a Jedi Academy level is lit by
                // that level's light grid while rooms show their stored light.
                // Under a bake, the bake's probes replace the grid.
                let grid =
                    (!under_bake)
                        .then_some(grid_light)
                        .flatten()
                        .and_then(|(provider, module)| {
                            let (room_idx, _) = floor?;
                            let room = scene.rooms.get(room_idx)?;
                            provider.grid_light(module, &room.name, prop.position())
                        });
                let baked = if under_bake {
                    floor.and_then(|(room, sample)| {
                        scene
                            .probes
                            .light_at(&scene.rooms, Some(room), sample)
                            .ok()
                            .filter(|probe| !probe.hybrid)
                            .map(|probe| probe.light)
                    })
                } else {
                    None
                };
                match (grid, baked) {
                    (Some((light, room_yaw)), _) => {
                        let name = format!("{}{}#grid", prop.kind_prefix(), prop.name());
                        let lightmap = lit_by_grid(&mut made, prop, (&light, room_yaw), &name);
                        scene.textures.insert(name, lightmap);
                        made.room_glow = true;
                    }
                    (None, Some(light)) => {
                        let name = format!("{}{}#baked", prop.kind_prefix(), prop.name());
                        let light_near = |at: bevy::math::Vec3| {
                            let (room, sample) = floor?;
                            let at = bevy::math::Vec3::new(at.x, at.y, sample.z);
                            scene
                                .probes
                                .light_at(&scene.rooms, Some(room), at)
                                .ok()
                                .filter(|probe| !probe.hybrid)
                                .map(|probe| probe.light)
                        };
                        let lightmap = lit_by_probes(&mut made, &light, &light_near, &name);
                        scene.textures.insert(name, lightmap);
                        made.room_glow = true;
                    }
                    (None, None) => {
                        let glow = room_glow(scene, floor).unwrap_or([PROP_GLOW; 3]);
                        for mesh in &mut made.ir.meshes {
                            mesh.self_illum = glow;
                        }
                        made.room_glow = true;
                    }
                }
                scene.models.push(made);
            }
            Err(why) => {
                notes.push(format!("prop {}: {why}", prop.name()));
                indices.push(None);
            }
        }
    }
    (indices, notes)
}

/// Adds the props and panels of `module` from `level_data` to `scene`,
/// reading baked prop lightmaps only through `bake_sources`.
pub fn add_from_level_data(
    scene: &mut LoadedScene,
    resolver: &Resolver,
    level_data: &LevelData,
    module: &str,
    bake_sources: &[BakeSource],
) {
    let Some(area) = level_data.area(module) else {
        return;
    };
    let props: Vec<SceneProp<'_>> = area
        .props
        .iter()
        .map(SceneProp::Prop)
        .chain(area.panels.iter().map(SceneProp::Panel))
        .collect();
    if props.is_empty() {
        return;
    }
    let stack = props
        .iter()
        .any(|prop| prop.is_ja())
        .then(|| level_data.ja_stack())
        .and_then(|res| match res {
            Ok(stack) => Some(stack),
            Err(why) => {
                bevy::log::warn!("the level's Jedi Academy props are not drawn: {why}");
                None
            }
        });
    let files = stack.as_deref().map(Files::base);
    let sources = Sources {
        ja: files.as_ref(),
        game: Some(resolver),
    };
    let grid_light = level_data
        .map_provider()
        .map(|provider| (provider.as_ref(), module));
    let mut cache = BTreeMap::new();
    let (_, notes) = add(scene, sources, bake_sources, grid_light, &mut cache, &props);
    for note in notes {
        bevy::log::warn!("{note}");
    }
}
