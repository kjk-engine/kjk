//! Puts clothes and hats on a loaded model.
//!
//! An outfit and a hat are models of their own. This module adds their meshes
//! to the body or to the head, so that one skeleton moves everything. It also
//! takes out the triangles that the clothes hide. Every pass of the engine
//! draws the same triangles, so they are gone in the picture, in the shadow
//! and in the depth prepass.

use std::collections::{BTreeMap, HashMap};
use std::ops::Range;

use asset_odyssey::model::{Matrix, MeshIr, ModelIr, NodeIr, SkinIr, invert_rigid, multiply};
use glam::{Mat3, Mat4, Vec3};

use crate::wardrobe::{BodyFile, GARMENT, Hat, Hidden, OutfitFile, TriangleMap};

/// The endings of the names of the full model and of the two smaller ones.
pub const ENDINGS: [&str; 3] = ["", "_lod1", "_lod2"];

/// The name of the full model, and the detail level of the model `name`.
pub fn level_of(name: &str) -> (&str, usize) {
    for (level, ending) in ENDINGS.iter().enumerate().skip(1) {
        let cut = name.len().saturating_sub(ending.len());
        if name.is_char_boundary(cut) && name[cut..].eq_ignore_ascii_case(ending) {
            return (&name[..cut], level);
        }
    }
    (name, 0)
}

/// The name of a mesh without the ending that the packer gives the pieces of
/// a mesh with many bones: `mhr_underwear` for `mhr_underwear_p2`.
pub fn whole_name(node: &str) -> &str {
    match node.rsplit_once("_p") {
        Some((name, number))
            if !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit()) =>
        {
            name
        }
        _ => node,
    }
}

/// Adds the garments of the model `outfit` to a body with the same skeleton.
/// Returns the places of the new meshes in `body.meshes`.
pub fn add_outfit(body: &mut ModelIr, outfit: &ModelIr) -> Result<Range<usize>, String> {
    let known: HashMap<String, usize> = (body.nodes.iter().enumerate())
        .map(|(at, node)| (node.name.to_ascii_lowercase(), at))
        .collect();
    let find = |node: usize| -> Result<usize, String> {
        let name = &outfit.nodes[node].name;
        known
            .get(&name.to_ascii_lowercase())
            .copied()
            .ok_or_else(|| {
                format!(
                    "The clothes {} need the bone {name}, and the body {} does not have it.",
                    outfit.name, body.name
                )
            })
    };
    let mut made = Vec::new();
    for mesh in &outfit.meshes {
        let host = &outfit.nodes[mesh.node];
        if !host.name.to_ascii_lowercase().starts_with(GARMENT) {
            continue;
        }
        let mut mesh = mesh.clone();
        if let Some(skin) = &mut mesh.skin {
            for joint in &mut skin.joints {
                *joint = find(*joint)?;
            }
        }
        let host = NodeIr {
            parent: host.parent.map(find).transpose()?,
            ..host.clone()
        };
        made.push((host, mesh));
    }
    if made.is_empty() {
        return Err(format!("The model {} has no clothes.", outfit.name));
    }
    let start = body.meshes.len();
    for (host, mut mesh) in made {
        mesh.node = body.nodes.len();
        body.nodes.push(host);
        body.meshes.push(mesh);
    }
    Ok(start..body.meshes.len())
}

/// How many triangles were taken out, and what the person should know.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Cut {
    pub skin: usize,
    pub clothes: usize,
    pub notes: Vec<String>,
}

/// Takes the triangles that the worn outfits hide out of a dressed body.
/// `level` is the detail level of the body, and `places` tells where the
/// meshes of each outfit are.
pub fn hide(
    ir: &mut ModelIr,
    level: usize,
    body: &BodyFile,
    worn: &[(&OutfitFile, Range<usize>)],
) -> Result<Cut, String> {
    let files: Vec<&OutfitFile> = worn.iter().map(|(file, _)| *file).collect();
    let hidden = Hidden::of(body, &files)?;
    let own = worn.first().map_or(ir.meshes.len(), |(_, at)| at.start);
    let mut cut = Cut::default();
    cut.skin = take(
        ir,
        0..own,
        body.levels.get(level),
        &hidden,
        "",
        &mut cut.notes,
    );
    for (file, at) in worn {
        let maps = file.levels.get(level);
        let name = &file.info.name;
        cut.clothes += take(ir, at.clone(), maps, &hidden, name, &mut cut.notes);
    }
    Ok(cut)
}

fn take(
    ir: &mut ModelIr,
    meshes: Range<usize>,
    maps: Option<&Vec<TriangleMap>>,
    hidden: &Hidden,
    outfit: &str,
    notes: &mut Vec<String>,
) -> usize {
    let mut gone = 0;
    for mesh in &mut ir.meshes[meshes] {
        let name = &ir.nodes[mesh.node].name;
        let map = maps.and_then(|maps| maps.iter().find(|m| m.mesh.eq_ignore_ascii_case(name)));
        // A mesh without triangles was taken out before, such as the bare body.
        let Some(map) = map.filter(|_| !mesh.indices.is_empty()) else {
            continue;
        };
        let Some(hidden) = hidden.on(map.surface, outfit) else {
            continue;
        };
        if !map.fits(&mesh.indices) {
            notes.push(format!(
                "The mesh {name} is not the one that the clothes were made for, so nothing of it \
                 is hidden. Write the clothes again."
            ));
            continue;
        }
        let mut kept = map.kept(&mesh.indices, hidden);
        gone += (mesh.indices.len() - kept.len()) / 3;
        // A mesh must have a triangle. This one has no area, so it is not
        // drawn.
        if kept.is_empty() {
            kept = vec![0; 3];
        }
        mesh.indices = kept;
    }
    gone
}

/// Takes the points out of a mesh that none of its triangles uses. A model
/// file does not need them. Returns the old number of each point that is
/// left.
pub fn drop_unused(mesh: &mut MeshIr) -> Vec<u32> {
    let mut used = mesh.indices.clone();
    used.sort_unstable();
    used.dedup();
    if used.len() == mesh.positions.len() {
        return used;
    }
    fn pick<T: Copy>(list: &mut Vec<T>, used: &[u32]) {
        if !list.is_empty() {
            *list = used.iter().map(|&at| list[at as usize]).collect();
        }
    }
    pick(&mut mesh.positions, &used);
    pick(&mut mesh.normals, &used);
    pick(&mut mesh.uv1, &used);
    pick(&mut mesh.uv2, &used);
    if let Some(skin) = &mut mesh.skin {
        pick(&mut skin.vertex_joints, &used);
        pick(&mut skin.vertex_weights, &used);
    }
    for index in &mut mesh.indices {
        *index = used.binary_search(index).unwrap_or(0) as u32;
    }
    used
}

/// Gives the meshes `at` of an outfit their colours. A mesh keeps its colour
/// in the place where a model file has its diffuse colour, and the engine
/// multiplies the light that the picture sends back by it. `colors` gives the
/// colour that a part should get, as a screen shows it.
pub fn tint(
    ir: &mut ModelIr,
    at: Range<usize>,
    file: &OutfitFile,
    colors: impl Fn(&str) -> Option<[f32; 3]>,
) {
    for mesh in &mut ir.meshes[at] {
        let name = whole_name(&ir.nodes[mesh.node].name);
        mesh.diffuse = (file.info.tint_of(name))
            .and_then(|part| file.info.tints.get(part))
            .and_then(|part| Some(part.dye(colors(&part.name)?)))
            .unwrap_or([1.0; 3]);
    }
}

/// How far the smaller models move a point of the skin inward for each layer
/// of cloth over it, in metres. The full model needs no move.
const TUCK: [f32; 3] = [0.0, 0.004, 0.008];

/// The points of a smaller model that lie below cloth.
///
/// A smaller model has large, flat triangles. Where the cloth ends, the flat
/// triangles of the skin and of the cloth cut through each other. The covered
/// points move a few millimetres inward, so that the cloth stays on top.
#[derive(Debug, Clone, Default)]
pub struct Tuck {
    /// The mesh, the point, and how far it moves inward.
    points: Vec<(u32, u32, f32)>,
}

impl Tuck {
    /// Finds the covered points of a dressed body as its file has it. `worn`
    /// has the places of the meshes of each outfit, from the inside out.
    pub fn find(base: &ModelIr, worn: &[Range<usize>]) -> Self {
        /// The side of the boxes that sort the triangles, in metres.
        const BOX: f32 = 0.04;
        /// Cloth covers a point when it is this close above it, in metres.
        const ROOM: f32 = 0.03;
        /// Cloth that already lies below the skin by this much still counts.
        const BELOW: f32 = 0.015;
        let step = TUCK[level_of(&base.name).1];
        if step == 0.0 {
            return Self::default();
        }
        // The skin is layer 0 and the underwear is layer 1.
        let layer = |mesh: usize| match worn.iter().position(|at| at.contains(&mesh)) {
            Some(at) => at + 2,
            None => {
                let name = &base.nodes[base.meshes[mesh].node].name;
                usize::from(name.to_ascii_lowercase().contains("underwear"))
            }
        };
        let places: Vec<Mat4> = (base.meshes.iter())
            .map(|mesh| to_mat4(&base.nodes[mesh.node].world))
            .collect();
        let cell = |p: Vec3| (p / BOX).floor().as_ivec3();
        let boxes = |low: Vec3, high: Vec3| {
            let (low, high) = (cell(low), cell(high));
            (low.x..=high.x).flat_map(move |x| {
                (low.y..=high.y).flat_map(move |y| (low.z..=high.z).map(move |z| [x, y, z]))
            })
        };
        let mut cloth: HashMap<[i32; 3], Vec<(usize, [Vec3; 3])>> = HashMap::new();
        for (at, mesh) in base.meshes.iter().enumerate() {
            let layer = layer(at);
            if layer == 0 {
                continue;
            }
            for triangle in mesh.indices.as_chunks::<3>().0 {
                let corners = triangle.map(|i| {
                    places[at].transform_point3(Vec3::from_array(mesh.positions[i as usize]))
                });
                let [a, b, c] = corners;
                for key in boxes(a.min(b).min(c), a.max(b).max(c)) {
                    cloth.entry(key).or_default().push((layer, corners));
                }
            }
        }
        let mut points = Vec::new();
        for (at, mesh) in base.meshes.iter().enumerate() {
            let own = layer(at);
            for (i, (p, n)) in mesh.positions.iter().zip(&mesh.normals).enumerate() {
                let out = places[at].transform_vector3(Vec3::from_array(*n));
                let Some(out) = out.try_normalize() else {
                    continue;
                };
                let start = places[at].transform_point3(Vec3::from_array(*p)) - out * BELOW;
                let end = start + out * (ROOM + BELOW);
                let mut above: Vec<usize> = boxes(start.min(end), start.max(end))
                    .filter_map(|key| cloth.get(&key))
                    .flatten()
                    .filter(|(layer, corners)| {
                        *layer > own
                            && meets(start, out, corners).is_some_and(|far| far <= ROOM + BELOW)
                    })
                    .map(|(layer, _)| *layer)
                    .collect();
                above.sort_unstable();
                above.dedup();
                if !above.is_empty() {
                    let depth = step * above.len().min(2) as f32;
                    points.push((at as u32, i as u32, depth));
                }
            }
        }
        Self { points }
    }

    /// Moves the covered points of `meshes` inward. Their places must be the
    /// ones that the sliders gave.
    pub fn apply(&self, ir: &mut ModelIr, meshes: &[usize]) {
        for &(mesh, point, depth) in &self.points {
            if !meshes.contains(&(mesh as usize)) {
                continue;
            }
            let (mesh, point) = (&mut ir.meshes[mesh as usize], point as usize);
            let inward = Vec3::from_array(mesh.normals[point]).normalize_or_zero() * -depth;
            let place = &mut mesh.positions[point];
            *place = (Vec3::from_array(*place) + inward).to_array();
        }
    }

    /// How many points move.
    pub fn len(&self) -> usize {
        self.points.len()
    }

    pub fn is_empty(&self) -> bool {
        self.points.is_empty()
    }
}

/// How far a ray goes until it meets a triangle from either side. The length
/// of `way` is 1.
fn meets(from: Vec3, way: Vec3, [a, b, c]: &[Vec3; 3]) -> Option<f32> {
    let (ab, ac) = (*b - *a, *c - *a);
    let side = way.cross(ac);
    let flat = ab.dot(side);
    if flat.abs() < 1e-12 {
        return None;
    }
    let to = from - *a;
    let u = to.dot(side) / flat;
    let turned = to.cross(ab);
    let v = way.dot(turned) / flat;
    let far = ac.dot(turned) / flat;
    (u >= 0.0 && v >= 0.0 && u + v <= 1.0 && far >= 0.0).then_some(far)
}

/// The meshes of a hat in the head model.
#[derive(Debug, Clone, Default)]
pub struct WornHat {
    /// Each mesh, with its points and normals on the base head, in metres on
    /// our body.
    pub meshes: Vec<(usize, Vec<Vec3>, Vec<Vec3>)>,
}

/// A place in the head model, from a place in metres on our body. `hook` is
/// the place of the head model's origin.
fn in_head(p: Vec3, hook: [f32; 3]) -> [f32; 3] {
    [hook[0] - p.x, p.z - hook[2], p.y - hook[1]]
}

/// Adds the model of a hat to the head model `head`. The hat is stiff, so all
/// its points hang on one bone.
pub fn add_hat(head: &mut ModelIr, hat: &Hat, model: &ModelIr) -> Result<WornHat, String> {
    let bone = (head.nodes.iter())
        .position(|node| node.name.eq_ignore_ascii_case(&hat.hook))
        .ok_or_else(|| {
            format!(
                "The hat {} hangs on the bone {}, and the head {} does not have it.",
                hat.name, hat.hook, head.name
            )
        })?;
    let like = (head.meshes.iter().find(|mesh| mesh.skin.is_some()))
        .map(|mesh| (head.nodes[mesh.node].clone(), mesh.referenced));
    let (host, referenced) = like.ok_or("The head has no skinned mesh.")?;
    let origin = Vec3::from_array(hat.origin);
    let mut worn = WornHat::default();
    for (number, mesh) in model.meshes.iter().enumerate() {
        let world = &model.nodes[mesh.node].world;
        // The hat's file has the axes of the game: X to the character's
        // right, Y to the front and Z up.
        let turn = |p: &[f32; 3], w: f32| {
            let [x, y, z] = [0, 1, 2].map(|r| {
                world[r][0] * p[0] + world[r][1] * p[1] + world[r][2] * p[2] + world[r][3] * w
            });
            Vec3::new(-x, z, y)
        };
        let points: Vec<Vec3> = (mesh.positions.iter())
            .map(|p| origin + turn(p, 1.0))
            .collect();
        let normals: Vec<Vec3> = mesh.normals.iter().map(|n| turn(n, 0.0)).collect();
        let bind = multiply(&invert_rigid(&head.nodes[bone].world), &host.world);
        let count = points.len();
        let node = head.nodes.len();
        head.nodes.push(NodeIr {
            name: format!("{GARMENT}hat_{number}"),
            ..host.clone()
        });
        worn.meshes.push((head.meshes.len(), points, normals));
        head.meshes.push(MeshIr {
            node,
            skinned: true,
            referenced,
            skin: Some(SkinIr {
                joints: vec![bone],
                inverse_binds: vec![bind],
                rest_inverse_binds: vec![bind],
                vertex_joints: vec![[0; 4]; count],
                vertex_weights: vec![[1.0, 0.0, 0.0, 0.0]; count],
            }),
            dangly: None,
            ..mesh.clone()
        });
    }
    if worn.meshes.is_empty() {
        return Err(format!("The model {} of the hat is empty.", hat.model));
    }
    Ok(worn)
}

impl WornHat {
    /// Puts the hat at its place on a head. `moved` comes from `Hat::matrix`,
    /// and `hook` is the place of the head model's origin.
    pub fn place(&self, moved: Mat4, hook: [f32; 3], ir: &mut ModelIr) {
        let turn = Mat3::from_mat4(moved).inverse().transpose();
        for (mesh, points, normals) in &self.meshes {
            let mesh = &mut ir.meshes[*mesh];
            for (out, p) in mesh.positions.iter_mut().zip(points) {
                *out = in_head(moved.transform_point3(*p), hook);
            }
            for (out, n) in mesh.normals.iter_mut().zip(normals) {
                let n = (turn * *n).normalize_or_zero();
                *out = [-n.x, n.z, n.y];
            }
        }
    }

    /// Ties the hat to its bone where the bone is now. The model's nodes must
    /// have their new places.
    pub fn bind(&self, ir: &mut ModelIr) {
        for (mesh, ..) in &self.meshes {
            let host = ir.nodes[ir.meshes[*mesh].node].world;
            let Some(skin) = &mut ir.meshes[*mesh].skin else {
                continue;
            };
            for (bind, &bone) in skin.inverse_binds.iter_mut().zip(&skin.joints) {
                *bind = multiply(&invert_rigid(&ir.nodes[bone].world), &host);
            }
        }
    }

    /// Multiplies the hat's picture by a dye.
    pub fn tint(&self, dye: [f32; 3], ir: &mut ModelIr) {
        for (mesh, ..) in &self.meshes {
            ir.meshes[*mesh].diffuse = dye;
        }
    }
}

/// Which way an object lies on a slot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hang {
    /// The long side points down, as a pistol in a holster on a thigh.
    Down,
    /// The same, but the upper end lies near the slot, as a lightsaber hangs
    /// on a belt.
    Belt,
    /// The long side points up, as a rifle on a back.
    Up,
    /// The object keeps the axes of its own model.
    AsMade,
}

/// How far the upper end of an object stands above the middle of a slot on
/// the belt, in metres. The rest hangs below the belt.
const ABOVE_BELT: f32 = 0.07;

/// How equipment lies on the slot `name`.
pub fn hang(name: &str) -> Hang {
    match name {
        "belt_left" | "belt_right" => Hang::Belt,
        "back" => Hang::Up,
        "head" | "face" => Hang::AsMade,
        _ => Hang::Down,
    }
}

/// The matrix that lays an object against the plane of a slot: X to the
/// side, Y up, Z away from the body. The points are the object's own. The
/// object's thinnest side points away from the body, its back touches the
/// plane, and its middle lies on the middle of the slot. A long object on a
/// belt hangs lower.
pub fn laid(points: impl Iterator<Item = Vec3> + Clone, hang: Hang) -> Option<Mat4> {
    let low = points.clone().reduce(Vec3::min)?;
    let high = points.reduce(Vec3::max)?;
    let size = high - low;
    let turn = if hang == Hang::AsMade {
        // The axes of the game: X to the character's right, Y to the front
        // and Z up.
        Mat3::from_cols(Vec3::NEG_X, Vec3::Z, Vec3::Y)
    } else {
        let mut axes = [0, 1, 2];
        axes.sort_by(|a, b| size[*a].total_cmp(&size[*b]));
        let [thin, _, long] = axes;
        // The rows of the turn are the object's axes that become the side,
        // the height and the distance from the body.
        let up = Vec3::AXES[long] * if hang == Hang::Up { 1.0 } else { -1.0 };
        let out = Vec3::AXES[thin];
        Mat3::from_cols(up.cross(out), up, out).transpose()
    };
    let middle = (low + high) / 2.0;
    let back = [low, high].map(|p| (turn * p).z);
    let mut place = -(turn * middle).truncate().extend(back[0].min(back[1]));
    if hang == Hang::Belt {
        let half = size.max_element() / 2.0;
        place.y += (ABOVE_BELT - half).min(0.0);
    }
    Some(Mat4::from_translation(place) * Mat4::from_mat3(turn))
}

/// The points of a model at rest, in the model's own space.
pub fn points(ir: &ModelIr) -> impl Iterator<Item = Vec3> + Clone + '_ {
    ir.meshes.iter().flat_map(|mesh| {
        let world = to_mat4(&ir.nodes[mesh.node].world);
        (mesh.positions.iter()).map(move |p| world.transform_point3(Vec3::from_array(*p)))
    })
}

/// The matrix `m`, which is stored row by row, as glam has it.
pub fn to_mat4(m: &Matrix) -> Mat4 {
    Mat4::from_cols_array_2d(m).transpose()
}

/// For each bone that a model's skins use, the matrix that takes a point of
/// the meshes at rest into the space of the bone.
pub fn binds_of(ir: &ModelIr) -> BTreeMap<usize, Mat4> {
    let mut binds = BTreeMap::new();
    for skin in ir.meshes.iter().filter_map(|mesh| mesh.skin.as_ref()) {
        for (joint, bind) in skin.joints.iter().zip(&skin.inverse_binds) {
            binds.entry(*joint).or_insert_with(|| to_mat4(bind));
        }
    }
    binds
}
