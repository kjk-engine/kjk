//! Writes a character's shape into the model files of its body and its head.
//!
//! The files of the plain body and head stay the base: their bones, hooks and
//! clips do not change. Only points, normals and the bones at rest move, the
//! hair comes on, and the textures get new names. `shape::Bound` works out
//! the full models here as it does in the window.

use std::collections::{BTreeSet, HashMap};
use std::ops::Range;
use std::sync::Arc;

use asset_odyssey::model::{Matrix, MeshIr, ModelIr};
use bevy::math::{Mat3, Quat, Vec3};
use character_gen::dressing;
use character_gen::helper_joints::{self, HelperJoint};
use character_gen::wardrobe::{BodyFile, Hat};
use fmt_odyssey::ResType;
use fmt_odyssey::mdl::{CONTROLLER_POSITION, Face, Mesh, Model, Node, Skin, renamed};
use fmt_odyssey::mdl_write::{AdjacencyMode, GameTarget, WriteOptions, write_model};
use odyssey_mdl::check::{CheckOptions, check_model};
use vfs::resolver::Resolver;

use super::bank::{Bank, BankSum, Changes, Side};
use super::clothes::{Dressed, Loaded, Shaped, tuck};
use super::file::Outfit;
use super::follow::Follow;
use super::hair::{self, Style};
use super::shape::{Bound, bones_of, place_bones};

/// The endings of the full model and of the two models for a distance.
pub(super) const LEVELS: [&str; 3] = ["", "_lod1", "_lod2"];

/// The bare body that the packed bodies also hold. A baked body leaves it
/// out, because the character wears its underwear.
pub(super) const BARE: &str = "mhr_body_bare";

pub(super) use character_gen::wardrobe::GARMENT;

/// One model file, before and after its change.
struct Work {
    file: Model,
    game: GameTarget,
    base: ModelIr,
    now: ModelIr,
    /// The place of each node in the file. Clothes can move a bone that only
    /// they use, and then `base` has the new place too.
    places: Vec<[f32; 3]>,
    /// The helper joints of the clothes. The file has no place for them.
    joints: Vec<HelperJoint>,
}

/// The bytes of a finished model, and the model as the engine reads it.
pub(super) struct Made {
    /// The name without folder and ending.
    pub(super) name: String,
    pub(super) mdl: Vec<u8>,
    pub(super) mdx: Vec<u8>,
    pub(super) ir: ModelIr,
}

/// The clothes that a bake puts on.
pub(super) struct Clothes {
    /// What is worn, and its colours.
    pub(super) asked: Outfit,
    pub(super) body: Option<Arc<BodyFile>>,
    pub(super) outfits: Vec<Arc<Loaded>>,
    pub(super) hat: Option<Arc<Hat>>,
}

/// The outfits on one model, with the places of their meshes.
type Worn = Vec<(Arc<Loaded>, Range<usize>)>;

/// What a bake needs for the models of one side.
pub(super) struct Order<'a> {
    pub(super) resolver: &'a Resolver,
    pub(super) bank: &'a Bank,
    pub(super) sum: &'a BankSum,
    /// The weights that the sum was made with.
    pub(super) weights: &'a [f32],
    pub(super) clothes: &'a Clothes,
    pub(super) side: Side,
    /// The model that the character is made from.
    pub(super) from: &'a str,
    /// The new model's name.
    pub(super) name: &'a str,
    /// The hair and the beard at both of their levels.
    pub(super) styles: &'a [[Style; 2]],
    /// The new name of each texture.
    pub(super) texture: &'a (dyn Fn(&str) -> String + Sync),
}

impl Order<'_> {
    /// Makes the full model and the models for a distance. `notes` tells what
    /// the person should know.
    pub(super) fn make(&self, notes: &mut Vec<String>) -> Result<Vec<Made>, String> {
        let mut full = self.read("")?.ok_or_else(|| self.missing(""))?;
        let worn = self.dress(&mut full, 0)?;
        let mut shaped = Shaped::new(self.bank, self.side, &full.base, None, &worn)?;
        let (sum, all) = ((self.sum, self.weights), Changes::all(self.bank));
        shaped.apply(self.bank, sum, &all, true, &mut full.now);
        let mut lower = Vec::new();
        for (number, level) in LEVELS.iter().enumerate().skip(1) {
            let Some(mut work) = self.read(level)? else {
                notes.push(format!("There is no model {}{level}.", self.from));
                continue;
            };
            let worn = self.dress(&mut work, number)?;
            let follow = Follow::find(&full.base, &work.base);
            let old = (&full.base, &full.now);
            let moved = follow.apply(old, &work.base, &mut work.now, None);
            tuck(self.side, &work.base, &worn).apply(&mut work.now, &moved);
            let lost = follow.lost;
            if lost > 0 {
                notes.push(format!(
                    "{lost} points of {}{level} are not points of the full model. They follow \
                     the nearest one.",
                    self.from
                ));
            }
            let bones = bones_of(self.bank, self.side, &work.base);
            place_bones(&bones, self.sum, &work.base, &mut work.now);
            lower.push((number, work, worn));
        }
        let mut made = Vec::new();
        for (level, work, worn) in std::iter::once((0, full, worn)).chain(lower) {
            made.push(self.finish(level, work, worn, &shaped.bound, notes)?);
        }
        Ok(made)
    }

    /// Adds the garments at a detail level to the body.
    fn dress(&self, work: &mut Work, level: usize) -> Result<Worn, String> {
        let mut worn = Worn::new();
        if self.side == Side::Head {
            return Ok(worn);
        }
        for loaded in &self.clothes.outfits {
            let name = format!("{}{}", loaded.file.info.model, LEVELS[level]);
            let own = kjk_game::viewer::model(self.resolver, &name)?
                .ok_or_else(|| format!("The model {name} was not found."))?;
            let heads = &loaded.file.info.joints;
            helper_joints::add_outfit(&mut work.base, &own, heads)?;
            let (at, joints) = helper_joints::add_outfit(&mut work.now, &own, heads)?;
            work.joints.extend(joints);
            worn.push((Arc::clone(loaded), at));
        }
        Ok(worn)
    }

    /// Takes the hidden triangles out of the body and its clothes, and colours
    /// the clothes. Returns the meshes of the clothes.
    fn cut(&self, level: usize, work: &mut Work, worn: Worn) -> Result<Vec<usize>, String> {
        let Some(body) = self.clothes.body.as_ref().filter(|_| !worn.is_empty()) else {
            return Ok(Vec::new());
        };
        let files: Vec<_> = (worn.iter())
            .map(|(loaded, at)| (&loaded.file, at.clone()))
            .collect();
        let cut = dressing::hide(&mut work.now, level, body, &files)?;
        if let Some(note) = cut.notes.into_iter().next() {
            return Err(note);
        }
        let meshes: Vec<usize> = files.into_iter().flat_map(|(_, at)| at).collect();
        let dressed = Dressed {
            asked: self.clothes.asked.clone(),
            outfits: worn,
            ..Dressed::default()
        };
        dressed.tint_body(&mut work.now);
        for &mesh in &meshes {
            dressing::drop_unused(&mut work.now.meshes[mesh]);
        }
        Ok(meshes)
    }

    fn missing(&self, level: &str) -> String {
        format!("The model {}{level} was not found.", self.from)
    }

    fn read(&self, level: &str) -> Result<Option<Work>, String> {
        let name = format!("{}{level}", self.from);
        let Some(mdl) = self.resolver.read(&name, ResType::MDL) else {
            return Ok(None);
        };
        let mdx = (self.resolver.read(&name, ResType::MDX))
            .ok_or_else(|| format!("{name}.mdx was not found."))?;
        let mut file = Model::parse(&mdl, &mdx).map_err(|e| format!("{name}: {e}"))?;
        take_out(&mut file, |node| node.starts_with(BARE));
        let base = ModelIr::from_model(&file);
        Ok(Some(Work {
            game: GameTarget::detect(&mdl),
            now: base.clone(),
            places: base.nodes.iter().map(|node| node.translation).collect(),
            base,
            file,
            joints: Vec::new(),
        }))
    }

    fn finish(
        &self,
        level: usize,
        mut work: Work,
        worn: Worn,
        head: &Bound,
        notes: &mut Vec<String>,
    ) -> Result<Made, String> {
        let name = format!("{}{}", self.name, LEVELS[level]);
        let failed = |e: String| format!("The model {name} could not be written. {e}");
        helper_joints::fold(&mut work.now, &work.joints);
        let mut added = self.cut(level, &mut work, worn).map_err(failed)?;
        // A mesh of which nothing is left has one triangle without an area.
        let empty: BTreeSet<String> = (work.now.meshes.iter())
            .filter(|mesh| mesh.indices.iter().all(|i| *i == mesh.indices[0]))
            .map(|mesh| work.now.nodes[mesh.node].name.to_ascii_lowercase())
            .collect();
        write_back(&mut work);
        for styles in self.styles {
            let style = &styles[usize::from(level > 0)];
            let points = hair::fitted(style, self.bank, self.sum, head);
            let worn = hair::wear(&mut work.now, style, &points, &style.texture);
            if worn.meshes.is_empty() {
                return Err(failed(format!(
                    "The head does not have all the bones that {} follows.",
                    style.id
                )));
            }
            added.extend(worn.meshes.iter().map(|(mesh, _)| *mesh));
        }
        if let Some(hat) = self
            .clothes
            .hat
            .as_ref()
            .filter(|_| self.side == Side::Head)
        {
            let own = kjk_game::viewer::model(self.resolver, &hat.model)?
                .ok_or_else(|| failed(format!("The model {} was not found.", hat.model)))?;
            let worn = dressing::add_hat(&mut work.now, hat, &own).map_err(failed)?;
            added.extend(worn.meshes.iter().map(|(mesh, ..)| *mesh));
            let dressed = Dressed {
                asked: self.clothes.asked.clone(),
                hat: Some((Arc::clone(hat), worn)),
                ..Dressed::default()
            };
            dressed.place_hat(self.bank, self.weights, true, &mut work.now);
            dressed.tint_hat(&mut work.now);
        }
        if !added.is_empty() {
            add_meshes(&mut work.file, &work.now, added.into_iter()).map_err(failed)?;
        }
        if !empty.is_empty() {
            take_out(&mut work.file, |node| empty.contains(node));
            if level == 0 {
                notes.push(match empty.len() {
                    1 => format!(
                        "The clothes hide one mesh of {name} completely, so the model does not \
                         have it."
                    ),
                    count => format!(
                        "The clothes hide {count} meshes of {name} completely, so the model does \
                         not have them."
                    ),
                });
            }
        }
        rename_textures(&mut work.file.root, self.texture);
        let options = WriteOptions {
            adjacency: AdjacencyMode::Compute,
            recompute_face_planes: true,
            recompute_bounds: true,
            ..WriteOptions::for_game(work.game)
        };
        let (mdl, mdx) = write_model(&work.file, &options).map_err(|e| failed(e.to_string()))?;
        let mdl = renamed(&mdl, &name).map_err(|e| failed(e.to_string()))?;
        let again = Model::parse(&mdl, &mdx).map_err(|e| failed(e.to_string()))?;
        let mut rules = CheckOptions::replacement();
        rules.allow_bone_drift = true;
        let report = check_model(&again, None, &rules);
        if !report.passed {
            let faults: Vec<String> = (report.errors.iter())
                .map(|e| format!("{}: {}", e.node.as_deref().unwrap_or("model"), e.message))
                .collect();
            return Err(failed(faults.join("; ")));
        }
        Ok(Made {
            ir: ModelIr::from_model(&again),
            name,
            mdl,
            mdx,
        })
    }
}

/// Takes the nodes with certain names out of a model, with everything below
/// them. A skin has one entry for each node of its model, so the entries of
/// the lost nodes go too.
fn take_out(model: &mut Model, gone: impl Fn(&str) -> bool + Copy) {
    fn mark(node: &Node, gone: impl Fn(&str) -> bool + Copy, lost: bool, keep: &mut Vec<bool>) {
        let lost = lost || gone(&node.name.to_ascii_lowercase());
        keep.push(!lost);
        for child in &node.children {
            mark(child, gone, lost, keep);
        }
    }
    fn cut(node: &mut Node, gone: impl Fn(&str) -> bool + Copy, keep: &[bool]) {
        (node.children).retain(|child| !gone(&child.name.to_ascii_lowercase()));
        if let Some(skin) = node.mesh.as_mut().and_then(|mesh| mesh.skin.as_mut()) {
            kept(&mut skin.bone_map, keep);
            kept(&mut skin.q_bones, keep);
            kept(&mut skin.t_bones, keep);
        }
        for child in &mut node.children {
            cut(child, gone, keep);
        }
    }
    fn kept<T>(list: &mut Vec<T>, keep: &[bool]) {
        let mut at = 0;
        list.retain(|_| {
            at += 1;
            keep.get(at - 1).copied().unwrap_or(true)
        });
    }
    let mut keep = Vec::new();
    mark(&model.root, gone, false, &mut keep);
    if keep.contains(&false) {
        cut(&mut model.root, gone, &keep);
    }
}

/// Writes the points, normals and bones of `now` into the file's nodes. The
/// nodes of a `ModelIr` have the same order as the nodes of its file.
fn write_back(work: &mut Work) {
    let meshes: HashMap<usize, usize> = (work.now.meshes.iter().enumerate())
        .map(|(at, mesh)| (mesh.node, at))
        .collect();
    let mut at = 0;
    let (base, now, places) = (&work.base, &work.now, &work.places);
    each(&mut work.file.root, &mut |node| {
        let (old, new) = (places[at], now.nodes[at].translation);
        let mesh = (meshes.get(&at)).map(|&mesh| (&now.meshes[mesh], &base.meshes[mesh]));
        at += 1;
        if old != new {
            let d = [new[0] - old[0], new[1] - old[1], new[2] - old[2]];
            node.position = new;
            for keys in &mut node.controllers {
                if keys.kind == CONTROLLER_POSITION && keys.columns == 3 && !keys.bezier {
                    for row in keys.values.as_chunks_mut::<3>().0 {
                        *row = [row[0] + d[0], row[1] + d[1], row[2] + d[2]];
                    }
                }
            }
        }
        let (Some(file), Some((mesh, old_mesh))) = (&mut node.mesh, mesh) else {
            return;
        };
        file.positions.clone_from(&mesh.positions);
        file.normals.clone_from(&mesh.normals);
        if mesh.indices.len() != old_mesh.indices.len() {
            write_cut(file, mesh);
        }
        if let (Some(file), Some(skin)) = (&mut file.skin, &mesh.skin) {
            for (&joint, bind) in skin.joints.iter().zip(&skin.inverse_binds) {
                if let Some(t) = file.t_bones.get_mut(joint) {
                    *t = [bind[0][3], bind[1][3], bind[2][3]];
                }
            }
        }
    });
}

/// Writes a mesh that lost triangles into its node, without the points that
/// only those triangles had.
fn write_cut(file: &mut Mesh, mesh: &MeshIr) {
    let mut cut = mesh.clone();
    let used = dressing::drop_unused(&mut cut);
    let material = file.faces.first().map_or(0, |face| face.material);
    file.positions = cut.positions;
    file.normals = cut.normals;
    file.uv1 = cut.uv1;
    file.uv2 = cut.uv2;
    // The mesh came from a file, so its numbers fit into 16 bits.
    file.indices = cut.indices.iter().map(|i| *i as u16).collect();
    file.faces = faces(&file.indices, material);
    if let Some(skin) = &mut file.skin {
        skin.weights = used.iter().map(|&at| skin.weights[at as usize]).collect();
        skin.bones = used.iter().map(|&at| skin.bones[at as usize]).collect();
    }
}

/// The faces of a mesh. The writer works out their planes and neighbours.
fn faces(indices: &[u16], material: u32) -> Vec<Face> {
    (indices.as_chunks::<3>().0.iter())
        .map(|vertices| Face {
            normal: [0.0, 0.0, 1.0],
            distance: 0.0,
            material,
            adjacent: [u16::MAX; 3],
            vertices: *vertices,
        })
        .collect()
}

/// Runs `work` on a node and on all nodes below it, each before its children.
fn each(node: &mut Node, work: &mut impl FnMut(&mut Node)) {
    work(node);
    for child in &mut node.children {
        each(child, work);
    }
}

fn first_skin(node: &Node) -> Option<&Node> {
    if node.mesh.as_ref().is_some_and(|mesh| mesh.skin.is_some()) {
        return Some(node);
    }
    node.children.iter().find_map(first_skin)
}

/// Adds meshes of `ir` to the file as the last children of its root. Their
/// nodes are the last ones of `ir` too.
fn add_meshes(
    file: &mut Model,
    ir: &ModelIr,
    meshes: impl Iterator<Item = usize>,
) -> Result<(), String> {
    let like = first_skin(&file.root)
        .cloned()
        .ok_or("The model has no skinned mesh.")?;
    let (mut highest, mut nodes) = (0, 0);
    each(&mut file.root, &mut |node| {
        highest = highest.max(node.number);
        nodes += 1;
    });
    let meshes: Vec<usize> = meshes.collect();
    let all = nodes + meshes.len();
    if all != ir.nodes.len() {
        return Err("The file and the model do not have the same nodes.".into());
    }
    for (k, mesh) in meshes.into_iter().enumerate() {
        let mesh = &ir.meshes[mesh];
        let made = file_mesh(mesh, all, like.mesh.as_ref())
            .ok_or("A mesh of the hair or of the clothes is too large for a model file.")?;
        file.root.children.push(Node {
            number: highest + 1 + k as u16,
            name: ir.nodes[mesh.node].name.clone(),
            mesh: Some(made),
            children: Vec::new(),
            ..like.clone()
        });
    }
    each(&mut file.root, &mut |node| {
        if let Some(skin) = node.mesh.as_mut().and_then(|mesh| mesh.skin.as_mut()) {
            skin.bone_map.resize(all, -1.0);
            skin.q_bones.resize(all, [1.0, 0.0, 0.0, 0.0]);
            skin.t_bones.resize(all, [0.0; 3]);
        }
    });
    Ok(())
}

/// A skinned mesh as a model file holds it. `nodes` is the number of the
/// model's nodes. The settings that hair and clothes do not have come from
/// `like`.
fn file_mesh(mesh: &MeshIr, nodes: usize, like: Option<&Mesh>) -> Option<Mesh> {
    let small = |i: &u32| u16::try_from(*i).ok();
    let indices: Vec<u16> = mesh.indices.iter().map(small).collect::<Option<_>>()?;
    let like = like?.clone();
    let material = like.faces.first().map_or(0, |face| face.material);
    let skin = mesh.skin.as_ref()?;
    // The parts of one skin have the bones of their neighbours too
    // (`ModelIr::lend_joints`). A file has only the bones that a point uses,
    // because it holds at most 16 for each mesh.
    let mut used = vec![false; skin.joints.len()];
    for (joints, weights) in skin.vertex_joints.iter().zip(&skin.vertex_weights) {
        for (&slot, _) in joints.iter().zip(weights).filter(|(_, w)| **w > 0.0) {
            *used.get_mut(usize::from(slot))? = true;
        }
    }
    let place = |slot: usize| used[..slot].iter().filter(|on| **on).count() as f32;
    let places: Vec<f32> = (0..used.len()).map(place).collect();
    let mut bones = Skin {
        bone_map: vec![-1.0; nodes],
        q_bones: vec![[1.0, 0.0, 0.0, 0.0]; nodes],
        t_bones: vec![[0.0; 3]; nodes],
        weights: skin.vertex_weights.clone(),
        bones: (skin.vertex_joints.iter().zip(&skin.vertex_weights))
            .map(|(joints, weights)| {
                let slot = |k: usize| {
                    if weights[k] > 0.0 {
                        places[usize::from(joints[k])]
                    } else {
                        -1.0
                    }
                };
                [slot(0), slot(1), slot(2), slot(3)]
            })
            .collect(),
    };
    for (slot, (&joint, bind)) in skin.joints.iter().zip(&skin.inverse_binds).enumerate() {
        if !used[slot] {
            continue;
        }
        let (turn, place) = parts(bind);
        *bones.bone_map.get_mut(joint)? = places[slot];
        bones.q_bones[joint] = [turn.w, turn.x, turn.y, turn.z];
        bones.t_bones[joint] = place;
    }
    Some(Mesh {
        textures: [
            mesh.texture.clone().unwrap_or_else(String::new),
            like.textures[1].clone(),
            like.textures[2].clone(),
            like.textures[3].clone(),
        ],
        transparency_hint: mesh.transparency_hint,
        shadow: mesh.shadow,
        positions: mesh.positions.clone(),
        normals: mesh.normals.clone(),
        uv1: mesh.uv1.clone(),
        uv2: Vec::new(),
        faces: faces(&indices, material),
        indices,
        ambient: mesh.ambient,
        diffuse: mesh.diffuse,
        skin: Some(bones),
        dangly: None,
        aabb: None,
        ..like
    })
}

/// The turn and the move of a matrix that does nothing else.
fn parts(m: &Matrix) -> (Quat, [f32; 3]) {
    let column = |c: usize| Vec3::new(m[0][c], m[1][c], m[2][c]);
    let turn = Mat3::from_cols(column(0), column(1), column(2));
    (
        Quat::from_mat3(&turn).normalize(),
        [m[0][3], m[1][3], m[2][3]],
    )
}

fn rename_textures(root: &mut Node, name: &(dyn Fn(&str) -> String + Sync)) {
    each(root, &mut |node| {
        if let Some(mesh) = &mut node.mesh {
            let old = mesh.textures[0].to_ascii_lowercase();
            if !old.is_empty() && old != "null" {
                mesh.textures[0] = name(&old);
            }
        }
    });
}
