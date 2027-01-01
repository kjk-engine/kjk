//! The loose cloth of a hero body in remade garments.
//!
//! An outfit's file has a guide for each loose part (`character_gen::cloth`).
//! This module turns the dressed body and its guides into the input of the
//! solver (`loose::drape`), and the result into a `Model` like the one of
//! KOTOR's own robes.
//!
//! `BodySurface` is made once when the clothes change. `Model::dressed` is
//! made again after each move of a slider, so it must be quick.

use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

use asset_odyssey::model::{MeshIr, ModelIr};
use character_gen::cloth::{ABOVE, Kind, WornGuide};
use character_gen::dressing::whole_name;
use glam::{Mat4, Vec3};
use loose::drape::{Cut, Dress, Fine, Guide, Hangs, Joint, Pattern, Rules, Skinned, Wool};
use tracing::warn;

use crate::hilt::lift::Hips;
use crate::model::Model;
use crate::skin::to_mat4;
use crate::skull::Skull;

/// The solver's cloth for a dressed body, and where its points are drawn.
#[derive(Debug, Clone)]
pub struct Garments {
    pub pattern: Arc<Pattern>,
    pub wool: Wool,
    /// For each fine mesh of the pattern, its place in the model.
    pub meshes: Vec<ClothMesh>,
    /// The meshes of the smaller models that show the same cloth
    /// (`Model::with_level`).
    pub smaller: Vec<SmallerMesh>,
    /// The points of the skirts that a hilt on the belt may lie on.
    pub hips: Hips,
}

/// A mesh of the model that cloth moves.
#[derive(Debug, Clone, PartialEq)]
pub struct ClothMesh {
    /// Its place in `ModelIr::meshes`.
    pub mesh: usize,
    /// Its node.
    pub node: usize,
    /// How many points the mesh has.
    pub count: usize,
    /// The points that the cloth moves, in the order of
    /// `loose::drape::Drape::drawn`. `u32::MAX` stands for a point that the
    /// model does not have any more (`Model::compacted`).
    pub points: Vec<u32>,
}

/// A mesh of a smaller model of the same body. The solver does not know it.
/// Each of its points shows one of the points of the full model.
#[derive(Debug, Clone, PartialEq)]
pub struct SmallerMesh {
    /// The number of the model that it belongs to. The full model has 0.
    pub level: usize,
    pub node: usize,
    /// How many points the mesh has.
    pub count: usize,
    /// The points that the cloth moves.
    pub points: Vec<u32>,
    /// For each of them, the fine mesh of the pattern and the place in
    /// `loose::drape::Drape::drawn` that it shows.
    pub from: Vec<[u32; 2]>,
}

/// The parts of a dressed body that the cloth lies on. It is made before the
/// clothes hide any triangle, because the skin below the clothes counts too.
#[derive(Debug, Clone)]
pub struct BodySurface {
    /// The meshes of the skin and the underwear, by their places in
    /// `ModelIr::meshes`, with all of their triangles.
    skin: Vec<(usize, Vec<[u32; 3]>)>,
    /// The meshes of the garments, and other meshes that lie on the skin.
    worn: Vec<usize>,
    /// The meshes that follow a guide.
    fine: Vec<usize>,
    /// The head and the neck, with the node that they hang on. None when no loose cloth
    /// comes near them.
    head: Option<(usize, Skull)>,
    cut: Arc<Cut>,
}

/// A point of the full model: its place, its normal, and its mesh and its number there.
type Known = (Vec3, Vec3, [u32; 2]);

impl BodySurface {
    /// Looks at the body `ir` in its clothes. `worn` has the places of the
    /// meshes of each outfit, as `dressing::add_outfit` gives them. This
    /// must come before `dressing::hide`. The head has the usual size.
    pub fn of(ir: &ModelIr, worn: &[Range<usize>], guides: &[WornGuide]) -> Result<Self, String> {
        Self::with_head(ir, Skull::default(), worn, guides)
    }

    /// As `of`, for a body with a head of its own shape (`Skull::of`).
    pub fn with_head(
        ir: &ModelIr,
        skull: Skull,
        worn: &[Range<usize>],
        guides: &[WornGuide],
    ) -> Result<Self, String> {
        let garment = |mesh: usize| worn.iter().any(|at| at.contains(&mesh));
        let name = |mesh: &MeshIr| ir.nodes[mesh.node].name.to_ascii_lowercase();
        let own: Vec<(usize, String)> = (ir.meshes.iter().enumerate())
            .filter(|(at, mesh)| !garment(*at) && mesh.skin.is_some())
            .map(|(at, mesh)| (at, name(mesh)))
            .collect();
        // The packed hero bodies have the skin twice, once with the shape
        // that it has in clothes and once bare.
        let is = |part: &'static str| move |(_, name): &&(usize, String)| name.contains(part);
        // The skin in clothes has a hole below the underwear, so the
        // underwear stands for the skin there.
        let under: Vec<usize> = own.iter().filter(is("underwear")).map(|x| x.0).collect();
        let mut skin: Vec<usize> = own.iter().filter(is("body_clothed")).map(|x| x.0).collect();
        if !skin.is_empty() {
            skin.extend(&under);
        } else {
            skin = own.iter().filter(is("body")).map(|x| x.0).collect();
        }
        if skin.is_empty() {
            skin = own.iter().map(|x| x.0).collect();
        }
        let below = |at: usize| under.contains(&at) && !skin.contains(&at);
        let mut fine: Vec<usize> = guides
            .iter()
            .flat_map(|guide| guide.meshes.iter().map(|mesh| mesh.mesh))
            .collect();
        fine.sort_unstable();
        fine.dedup();
        let worn = (0..ir.meshes.len())
            .filter(|&at| ir.meshes[at].skin.is_some())
            .filter(|&at| garment(at) || below(at))
            .collect();
        let head = (ir.node_index(asset_odyssey::hooks::HEAD_HOOK)).filter(|&hook| {
            let hook = place_of(ir, hook);
            (guides.iter())
                .any(|own| skull.matters(hook, &own.points, own.guide.kind == Kind::Skirt))
        });
        let mut surface = BodySurface {
            skin: (skin.into_iter())
                .map(|at| (at, ir.meshes[at].indices.as_chunks::<3>().0.to_vec()))
                .collect(),
            worn,
            fine,
            head: head.map(|hook| (hook, skull)),
            cut: Arc::default(),
        };
        let dress = surface.dress(ir, guides, true)?;
        surface.cut = Arc::new(Cut::new(&dress)?);
        Ok(surface)
    }

    /// The body as the solver sees it. The triangles of the fine meshes are
    /// needed only when the cloth is cut.
    fn dress(&self, ir: &ModelIr, guides: &[WornGuide], cut: bool) -> Result<Dress, String> {
        let anchor = (ir.node_index(asset_odyssey::hooks::PELVIS))
            .ok_or_else(|| format!("{} has no pelvis", ir.name))?;
        let mut joints = joints(ir);
        let mut skin = Skinned::default();
        for (at, triangles) in &self.skin {
            let first = skin.points.len() as u32;
            append(ir, *at, &mut skin, &mut joints)?;
            if cut {
                skin.triangles
                    .extend(triangles.iter().map(|t| t.map(|k| k + first)));
            }
        }
        if let Some((hook, skull)) = self.head {
            let first = skin.points.len() as u32;
            let head = skull.mesh(place_of(ir, hook), hook as u32);
            if joints[hook].bind.is_none() {
                joints[hook].bind = Some(to_mat4(&ir.nodes[hook].world).inverse());
            }
            skin.points.extend(head.points);
            skin.normals.extend(head.normals);
            skin.joints.extend(head.joints);
            skin.weights.extend(head.weights);
            if cut {
                (skin.triangles).extend(head.triangles.iter().map(|t| t.map(|k| k + first)));
            }
        }
        // Each point of a fine mesh goes with the guide that carries most of
        // it.
        let mut fine = Vec::with_capacity(self.fine.len());
        let mut worn = Skinned::default();
        let mut on_top = Vec::new();
        for &at in &self.fine {
            let mut mesh = Skinned::default();
            append(ir, at, &mut mesh, &mut joints)?;
            if cut {
                mesh.triangles
                    .extend(ir.meshes[at].indices.as_chunks::<3>().0);
            }
            let n = mesh.points.len();
            let mut out = Fine {
                mesh,
                links: vec![[0; 4]; n],
                carry: vec![[1.0, 0.0, 0.0, 0.0]; n],
                share: vec![0.0; n],
            };
            let mut first = 0;
            for guide in guides {
                for own in guide.meshes.iter().filter(|own| own.mesh == at) {
                    if own.share.len() != n {
                        return Err(format!("the links of the mesh {at} do not fit it"));
                    }
                    for i in 0..n {
                        if own.share[i] > out.share[i] {
                            out.links[i] = own.links[i].map(|k| k + first);
                            out.carry[i] = own.weights[i];
                            out.share[i] = own.share[i];
                        }
                    }
                }
                first += guide.points.len() as u32;
            }
            let bones = |i: usize| out.share[i] == 0.0;
            lay_on(guides, at, &out.mesh, bones, (&mut worn, &mut on_top))?;
            fine.push(out);
        }
        for &at in self.worn.iter().filter(|at| !self.fine.contains(at)) {
            let mut mesh = Skinned::default();
            append(ir, at, &mut mesh, &mut joints)?;
            lay_on(guides, at, &mesh, |_| true, (&mut worn, &mut on_top))?;
        }
        let nodes: HashMap<String, u32> = (ir.nodes.iter().enumerate())
            .map(|(at, node)| (node.name.to_ascii_lowercase(), at as u32))
            .collect();
        let guides = (guides.iter())
            .map(|worn| {
                let guide = &worn.guide;
                // A file may name bones that carry none of its points, and
                // the body need not have those.
                let mut bones = vec![0u32; guide.bones.len()];
                for (k, name) in guide.bones.iter().enumerate() {
                    let carries = (guide.joints.iter().zip(&guide.weights))
                        .any(|(j, w)| (0..4).any(|slot| w[slot] > 0.0 && j[slot] as usize == k));
                    if !carries {
                        continue;
                    }
                    bones[k] = (nodes.get(name).copied())
                        .ok_or_else(|| format!("{}: the body has no bone {name}", guide.name))?;
                    if joints[bones[k] as usize].bind.is_none() {
                        return Err(format!("{}: no mesh hangs on the bone {name}", guide.name));
                    }
                }
                Ok(Guide {
                    hangs: match guide.kind {
                        Kind::Skirt => Hangs::Skirt,
                        Kind::Sleeve => Hangs::Sleeve,
                        Kind::Cape => Hangs::Cape,
                    },
                    sheet: Skinned {
                        points: worn.points.clone(),
                        normals: Vec::new(),
                        triangles: guide.triangles.clone(),
                        joints: guide
                            .joints
                            .iter()
                            .map(|j| j.map(|k| bones[k as usize]))
                            .collect(),
                        weights: guide.weights.clone(),
                    },
                    held: guide.held.clone(),
                    thickness: guide.thickness,
                    test_gap: guide.test_gap,
                    lap: guide.lap,
                })
            })
            .collect::<Result<Vec<Guide>, String>>()?;
        Ok(Dress {
            guides,
            fine,
            skin,
            worn,
            on_top,
            joints,
            anchor,
        })
    }

    /// The cloth on the body `ir` with its present shape.
    pub fn garments(&self, ir: &ModelIr, guides: &[WornGuide]) -> Result<Garments, String> {
        let dress = self.dress(ir, guides, false)?;
        let mut pattern = Pattern::new(&self.cut, &dress)?;
        for (at, worn) in guides.iter().enumerate() {
            if let Some(fold) = worn.guide.fold {
                pattern.stiffen(at, fold);
            }
            let &character_gen::cloth::Guide {
                arm,
                crease,
                hilt,
                spread,
                web,
                ..
            } = &*worn.guide;
            let rules = Rules {
                arm,
                crease,
                hilt,
                spread,
                web,
            };
            pattern.follow(at, rules);
        }
        let pattern = Arc::new(pattern);
        let meshes: Vec<ClothMesh> = (self.fine.iter().enumerate())
            .map(|(k, &mesh)| ClothMesh {
                mesh,
                node: ir.meshes[mesh].node,
                count: ir.meshes[mesh].positions.len(),
                points: pattern.drawn(k).collect(),
            })
            .collect();
        let skirts = (guides.iter().enumerate()).filter(|(at, _)| pattern.is_skirt(*at));
        let hips = Hips::of(ir, skirts.map(|(_, worn)| worn), &meshes);
        Ok(Garments {
            pattern,
            wool: Wool::default(),
            hips,
            meshes,
            smaller: Vec::new(),
        })
    }
}

impl Model {
    /// The loose cloth of the dressed body `ir`, with the guides and the
    /// surface that were made for it. None when the body has no loose cloth,
    /// or when its files do not fit, which the log then says.
    pub fn dressed(ir: &ModelIr, guides: &[WornGuide], surface: &BodySurface) -> Option<Model> {
        let garments = (surface.garments(ir, guides))
            .inspect_err(|why| warn!("{}: no loose cloth: {why}", ir.name))
            .ok()?;
        Some(Model::of_garments(ir, garments))
    }

    /// Changes the numbers of the meshes and the points to those of a model
    /// without the hidden points. For each mesh of the new model, `kept` has
    /// its number in the old one and the old numbers of its points.
    pub fn compacted(mut self, kept: &[(usize, &[u32])], ir: &ModelIr) -> Model {
        let Some(garments) = &mut self.garments else {
            return self;
        };
        for cloth in &mut garments.meshes {
            let Some(new) = kept.iter().position(|(old, _)| *old == cloth.mesh) else {
                // All of its triangles are hidden.
                cloth.points.fill(u32::MAX);
                cloth.mesh = usize::MAX;
                continue;
            };
            let mut numbers = vec![u32::MAX; cloth.count];
            for (at, &old) in kept[new].1.iter().enumerate() {
                if let Some(slot) = numbers.get_mut(old as usize) {
                    *slot = at as u32;
                }
            }
            for point in &mut cloth.points {
                *point = numbers.get(*point as usize).copied().unwrap_or(u32::MAX);
            }
            cloth.mesh = new;
            cloth.count = kept[new].1.len();
            cloth.node = ir.meshes.get(new).map_or(cloth.node, |mesh| mesh.node);
        }
        self
    }
}

/// A point of a smaller model lies at most this far from its point of the full
/// one, in metres.
const NEAR: f32 = 0.0025;

impl Model {
    /// Lets the smaller model `ir` of the same body show the cloth too. `own` is
    /// the full model that `Garments::meshes` counts on, with the same sliders.
    pub fn with_level(mut self, own: &ModelIr, level: usize, ir: &ModelIr) -> Model {
        let Some(garments) = &mut self.garments else {
            return self;
        };
        let cell = |p: Vec3| (p / NEAR).floor().as_ivec3();
        let name = |ir: &ModelIr, mesh: usize| {
            whole_name(&ir.nodes[ir.meshes[mesh].node].name.to_ascii_lowercase()).to_string()
        };
        let place_of = |ir: &ModelIr, mesh: usize| to_mat4(&ir.nodes[ir.meshes[mesh].node].world);
        // The points of the full model that the cloth moves, by their places.
        let mut known: HashMap<[i32; 3], Vec<Known>> = HashMap::new();
        let mut names = Vec::new();
        for (k, cloth) in garments.meshes.iter().enumerate() {
            let Some(mesh) = own.meshes.get(cloth.mesh) else {
                names.push(String::new());
                continue;
            };
            names.push(name(own, cloth.mesh));
            let world = place_of(own, cloth.mesh);
            for (at, &point) in cloth.points.iter().enumerate() {
                let Some((p, n)) =
                    (mesh.positions.get(point as usize)).zip(mesh.normals.get(point as usize))
                else {
                    continue;
                };
                let p = world.transform_point3(Vec3::from_array(*p));
                let n = world.transform_vector3(Vec3::from_array(*n));
                known
                    .entry(cell(p).to_array())
                    .or_default()
                    .push((p, n, [k as u32, at as u32]));
            }
        }
        for (index, mesh) in ir.meshes.iter().enumerate() {
            let own_name = name(ir, index);
            if mesh.skin.is_none() || !names.contains(&own_name) {
                continue;
            }
            let world = place_of(ir, index);
            let mut made = SmallerMesh {
                level,
                node: mesh.node,
                count: mesh.positions.len(),
                points: Vec::new(),
                from: Vec::new(),
            };
            for (point, (p, n)) in mesh.positions.iter().zip(&mesh.normals).enumerate() {
                let p = world.transform_point3(Vec3::from_array(*p));
                let n = world.transform_vector3(Vec3::from_array(*n));
                // The two sides of a cloth lie close to each other, so the way
                // that a point faces counts as well.
                let far =
                    |q: Vec3, m: Vec3| q.distance(p) + if m.dot(n) < 0.0 { NEAR } else { 0.0 };
                let at = cell(p);
                let around = || -1..=1;
                let nearest = around()
                    .flat_map(|x| around().flat_map(move |y| around().map(move |z| [x, y, z])))
                    .filter_map(|[x, y, z]| known.get(&[at.x + x, at.y + y, at.z + z]))
                    .flatten()
                    .filter(|(q, _, [k, _])| {
                        q.distance_squared(p) <= NEAR * NEAR && names[*k as usize] == own_name
                    })
                    .min_by(|a, b| far(a.0, a.1).total_cmp(&far(b.0, b.1)));
                if let Some((.., from)) = nearest {
                    made.points.push(point as u32);
                    made.from.push(*from);
                }
            }
            if !made.points.is_empty() {
                garments.smaller.push(made);
            }
        }
        self
    }
}

/// The place of a node at rest.
fn place_of(ir: &ModelIr, node: usize) -> Vec3 {
    to_mat4(&ir.nodes[node].world).w_axis.truncate()
}

/// The skeleton as the cloth sees it, without the bind matrices.
fn joints(ir: &ModelIr) -> Vec<Joint> {
    let mut out: Vec<Joint> = Vec::with_capacity(ir.nodes.len());
    let find = |name: &str| (ir.nodes.iter()).position(|node| node.name.eq_ignore_ascii_case(name));
    for node in &ir.nodes {
        let name = node.name.to_ascii_lowercase();
        let side = u8::from(name.starts_with('r'));
        let has = |parts: &[&str]| parts.iter().any(|part| name.contains(part));
        let sided = name.starts_with('l') || name.starts_with('r');
        // The trunk is limb 0, the arms are 1 and 2, the legs 3 and 4.
        let (limb, grain) = if sided && has(&["hand", "fngr", "finger", "thumb"]) {
            (1 + side, 0.020)
        } else if sided && has(&["forearm"]) {
            (1 + side, 0.022)
        } else if sided && has(&["bicep"]) {
            (1 + side, 0.026)
        } else if sided && has(&["foot", "toe"]) {
            (3 + side, 0.024)
        } else if sided && has(&["shin"]) {
            (3 + side, 0.026)
        } else if sided && has(&["thigh"]) {
            (3 + side, 0.030)
        } else {
            // A helper bone belongs to the limb that it hangs on.
            match node.parent.and_then(|parent| out.get(parent)) {
                Some(parent) if parent.limb != 0 => (parent.limb, parent.grain),
                _ => (0, 0.032),
            }
        };
        out.push(Joint {
            parent: node.parent,
            bind: None,
            limb,
            grain,
            helps: helps(&name, find).or_else(|| {
                let parent = node.parent.filter(|_| name.get(1..5) == Some("hlp_"))?;
                Some((parent, 1.0))
            }),
        });
    }
    out
}

/// For a helper bone of the new bodies: the bone that turns at its joint, and the share of its
/// turn that the helper bone takes, as in `body_motion::drive`. The other helper bones move with
/// their parents in the poses that the cloth knows.
fn helps(name: &str, find: impl Fn(&str) -> Option<usize>) -> Option<(usize, f32)> {
    let (side, rest) = (name.get(..1)?, name.get(1..)?);
    let own = |turns: &str| find(&format!("{side}{turns}"));
    match rest {
        "hlp_hip_g" => Some((own("thigh_g")?, 0.5)),
        "hlp_knee_g" => Some((own("shin_g")?, 0.5)),
        "hlp_shoulder_g" => Some((own("bicep_g")?, 0.5)),
        "hlp_elbow_g" => Some((own("forearm_g")?, 0.5)),
        "hlp_wrist_g" => Some((own("hand_g")?, 0.5)),
        _ => {
            let part = rest.strip_prefix("hlp_upper")?.strip_suffix("_g")?;
            let parts = 2.0 + f32::from(u8::from(own("hlp_upper2_g").is_some()));
            Some((own("bicepl_g")?, part.parse::<f32>().ok()? / parts))
        }
    }
}

/// Adds the points of the mesh `at` that some cloth lies over to `worn`, and for each of them the
/// guides that lie below it to `on_top` (`Dress::on_top`). A cloth is not laid over the points on
/// top of it. A belt lies on top of a skirt and below a coat, so it counts for the body when one of
/// the two lies on it. `counts` tells which points the bones alone carry.
fn lay_on(
    guides: &[WornGuide],
    at: usize,
    mesh: &Skinned,
    counts: impl Fn(usize) -> bool,
    (worn, on_top): (&mut Skinned, &mut Vec<u8>),
) -> Result<(), String> {
    let n = mesh.points.len();
    let mut below = vec![false; n];
    let mut above = vec![0u8; n];
    for (number, guide) in guides.iter().enumerate() {
        let Some(share) = guide.share_of(at) else {
            below.fill(true);
            continue;
        };
        if share.len() != n {
            return Err(format!("the links of the mesh {at} do not fit it"));
        }
        for (i, share) in share.iter().enumerate() {
            if *share != ABOVE {
                below[i] = true;
            } else if number < 8 {
                above[i] |= 1 << number;
            }
        }
    }
    for i in (0..n).filter(|&i| below[i] && counts(i)) {
        on_top.push(above[i]);
        worn.points.push(mesh.points[i]);
        worn.joints.push(mesh.joints[i]);
        worn.weights.push(mesh.weights[i]);
    }
    Ok(())
}

/// Adds the points of a skinned mesh, in the space of the model, and notes
/// the bind matrices of its bones.
fn append(ir: &ModelIr, at: usize, out: &mut Skinned, joints: &mut [Joint]) -> Result<(), String> {
    let mesh = &ir.meshes[at];
    let name = || &ir.nodes[mesh.node].name;
    let skin = mesh
        .skin
        .as_ref()
        .ok_or_else(|| format!("the mesh {} has no bones", name()))?;
    let n = mesh.positions.len();
    if [
        mesh.normals.len(),
        skin.vertex_joints.len(),
        skin.vertex_weights.len(),
    ] != [n; 3]
    {
        return Err(format!("the mesh {} lacks normals or weights", name()));
    }
    let place = to_mat4(&ir.nodes[mesh.node].world);
    let back = place.inverse();
    for (&node, bind) in skin.joints.iter().zip(&skin.inverse_binds) {
        let joint = joints
            .get_mut(node)
            .ok_or_else(|| format!("the mesh {} has a wrong bone", name()))?;
        if joint.bind.is_none() {
            joint.bind = Some(to_mat4(bind) * back);
        }
    }
    let plain = place.abs_diff_eq(Mat4::IDENTITY, 1e-6);
    let points = mesh.positions.iter().map(|p| Vec3::from_array(*p));
    let normals = mesh.normals.iter().map(|n| Vec3::from_array(*n));
    if plain {
        out.points.extend(points);
        out.normals.extend(normals);
    } else {
        out.points.extend(points.map(|p| place.transform_point3(p)));
        out.normals
            .extend(normals.map(|n| place.transform_vector3(n)));
    }
    let nodes: Vec<u32> = skin.joints.iter().map(|&node| node as u32).collect();
    for (ids, weights) in skin.vertex_joints.iter().zip(&skin.vertex_weights) {
        let mut joints = [0u32; 4];
        for slot in 0..4 {
            if weights[slot] > 0.0 {
                joints[slot] = *(nodes.get(usize::from(ids[slot])))
                    .ok_or_else(|| format!("the mesh {} has a wrong bone", name()))?;
            }
        }
        out.joints.push(joints);
        out.weights.push(*weights);
    }
    Ok(())
}
