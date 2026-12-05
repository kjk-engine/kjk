//! The solvers set up once for a body model: its cloth sheet, its strands
//! and its hair, from the loose bones that the finder (`asset_ja::loose`)
//! reads in the model and its clips.
//!
//! - Its capes, robe panels and flaps (`SHEET_KINDS`), and a skirt in its
//!   legs mesh, are one cloth sheet. On a model whose garments make no
//!   sheet, `solver_rig` gives the kinds in `SIMULATED` to the strand
//!   solver. Every other loose bone keeps its clips' keys.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use asset_ja::loose::{self as finder, Kind};
use asset_odyssey::anim::AnimationIr;
use asset_odyssey::model::ModelIr;
use glam::{Mat4, Vec3};
use loose::{
    Body, Class, Fabric, Frame, Link, Pattern, Place, Point, Rig, Settings, Sheet, Skeleton,
    Solver, Worn,
};
use ragdoll::Template;
use std::sync::Arc;
use tracing::{info, warn};

/// The kinds of garment the strand solver moves on a model whose garments
/// make no cloth sheet. Sleeves and armour keep playing their clips' keys
/// until they are tuned for the solver.
const SIMULATED: [Kind; 3] = [Kind::Cape, Kind::RobeSkirt, Kind::Hood];

const BESIDE_SHEET: [Kind; 1] = [Kind::Hood];

/// A hood's targets follow its clip's keys by how far the keys turn its
/// bones from their rest frames (degrees): not at all up to `KEYS_FAKE`,
/// wholly from `finder::FLOURISH_TURN`, and smoothly in between. The keys of
/// every clip but the ones that pull a hood up or down turn it at most 33
/// degrees, and only imitate physics. Those that pull it up or down turn it
/// 139 to 156 degrees, and the hood blends into them as they start.
pub(crate) const KEYS_FAKE: f32 = 33.0;

/// Each forearm's node and its hand's, which a cape keeps off
/// (`loose::Body::hand`).
const HANDS: [(&str, &str); 2] = [("lforearm_g", "lhand_g"), ("rforearm_g", "rhand_g")];

/// The kinds of garment whose meshes are one cloth sheet (`loose::Cloth`).
/// A KOTOR 2 robe's panels hang from the trunk as a cape's do, so the
/// finder's label does not choose the solver.
const SHEET_KINDS: [Kind; 3] = [Kind::Cape, Kind::RobeSkirt, Kind::Flap];

/// The starts of the names of the body models whose robe skirt is part of
/// their legs mesh, with no bones of its own: KOTOR 1's Jedi robes. Their
/// skirt is a cloth sheet (`legs_skirt`).
const LEGS_SKIRTS: [&str; 2] = ["pmbj", "pfbj"];
/// A piece of a legs mesh is a skirt when at least `SKIRT_LEAST` of its
/// vertices lie farther than `SKIRT_AWAY` from both legs, below the hips,
/// and the thighs and the shins carry each of them by half or more. The
/// boots, and trousers inside a robe, hug the legs.
const SKIRT_LEAST: usize = 30;
const SKIRT_AWAY: f32 = 0.12;
/// How much of a legs skirt vertex's weight on the legs hangs from the
/// pelvis (`loose::Sheet::hangs`). A vertex nearer than `HANG_NEAR` to a
/// leg keeps all of its weight on the leg. A vertex farther than
/// `HANG_FAR` from both legs hangs all of it from the pelvis. The share
/// grows smoothly in between. The robe's sides hug the legs, and a skirt
/// that hung whole from the pelvis would cut through a thigh in a wide
/// stance.
const HANG_NEAR: f32 = 0.08;
const HANG_FAR: f32 = 0.15;
/// The share also grows smoothly from nothing at the hips to its full
/// value this far below them (metres), so that the rows of the robe above
/// and below the hips do not part when a thigh rises.
const HANG_DROP: f32 = 0.1;

fn bones_of(tree: &finder::Tree) -> impl Iterator<Item = usize> + '_ {
    tree.points
        .iter()
        .filter(|point| !point.tip)
        .map(|point| point.node)
}

/// The solver's input for the trees of `found` whose kind is in `kinds`.
/// The finder gives each point's values in the solver's own terms. Its
/// links name a tree and a point, which become the point's number in the
/// solver's one list. A link to a tree that is left out is dropped. The
/// finder links only strands of the same kind, so no link is lost between
/// two kept trees.
fn solver_rig(found: &finder::Rig, kinds: &[Kind]) -> Rig {
    let mut first = vec![None; found.trees.len()];
    let mut count = 0;
    for (index, tree) in found.trees.iter().enumerate() {
        if kinds.contains(&tree.kind) {
            first[index] = Some(count);
            count += tree.points.len();
        }
    }
    let flat = |(tree, point): (usize, usize)| first[tree].map(|first| first + point);
    let mut rig = Rig::default();
    for (tree, base) in found.trees.iter().zip(&first) {
        let Some(base) = *base else { continue };
        for point in &tree.points {
            let place = match point.parent.filter(|_| point.tip) {
                Some(joint) => Place::Tip {
                    point: base + joint,
                    offset: Vec3::from_array(point.offset),
                },
                None => Place::Joint(point.node),
            };
            let values = point.physics;
            rig.points.push(Point {
                place,
                freedom: values.freedom,
                max_distance: values.max_distance,
                stretch: values.stretch,
                bend: values.bend,
                drive: values.drive,
                damping: values.damping,
                inertia: values.inertia,
                aero: values.aero,
                thickness: values.radius,
                hang: values.hang,
            });
        }
    }
    rig.links = (found.links.iter())
        .filter_map(|link| {
            Some(Link {
                a: flat(link.a)?,
                b: flat(link.b)?,
                compliance: link.compliance,
            })
        })
        .collect();
    rig
}

/// The solvers set up for one body model, at rest. Each body that wears
/// the model starts from a copy.
pub struct Model {
    /// The body model's name, lowercase.
    pub name: String,
    /// The strands: the hoods, and the capes and robe skirts that are not
    /// a sheet.
    pub(crate) solver: Option<Solver>,
    pub(crate) sheet: Option<Skirt>,
    /// The bones the solvers move, and their rest frames in their parents'.
    /// The strand solver turns its own. A sheet's bones stay at rest, so
    /// that the skin they carry outside the sheet meets it.
    pub(crate) bones: Vec<(usize, Frame)>,
    /// The hood bones, and their rest frames, whose targets follow the
    /// clips that pull a hood up or down (`KEYS_REAL`).
    pub(crate) hoods: Vec<(usize, Frame)>,
    /// The node of each foot.
    pub(crate) feet: Vec<usize>,
    /// Its hair and other danglymeshes on the strand solver.
    pub hair: Option<crate::hair::Hairdo>,
    /// The body model's number of nodes. A hairdo's skeleton has the head
    /// model's after them.
    pub(crate) nodes: usize,
    /// The head model's name, lowercase, when the hair is on its nodes.
    pub head: Option<String>,
}

/// A body model's garments as a cloth sheet: its pattern, made once per model, and
/// the mesh of the model (an index into `ModelIr::meshes`) that each of its
/// sheets is.
pub struct Skirt {
    pub pattern: Arc<Pattern>,
    pub fabric: Fabric,
    pub meshes: Vec<usize>,
    /// Each sheet's node and its number of vertices, to find its mesh's
    /// entity in play.
    pub sheets: Vec<(usize, usize)>,
    /// Each sheet's vertices that are a skirt in a legs mesh, and the share
    /// of each that hangs from the pelvis (`loose::Sheet::hangs`).
    pub hangs: Vec<Vec<Option<f32>>>,
}

impl Model {
    /// The solvers for `ir`'s garments and hoods, or `None` when it has
    /// none. `head` is the head model hung at its `headhook`, whose
    /// danglymeshes join the body's (`comb`). `clips` are the clips that
    /// play on the model. They set how far each point may stray
    /// (`asset_ja::loose::physics`). The points feel the pelvis's movement
    /// through the world only in part, and the rest of the body's in full.
    /// `game` chooses the profiles file (`profiles`). Without it, the body
    /// gets what the cloth finds on its own.
    pub fn new(
        ir: &ModelIr,
        head: Option<&ModelIr>,
        clips: &[&AnimationIr],
        game: Option<vfs::Game>,
    ) -> Option<Model> {
        let profile = match game {
            Some(game) => crate::profiles::of(game, &ir.name),
            None => crate::profiles::Profile::default(),
        };
        let found = finder::rig(ir, clips);
        let worn = |kinds: &[Kind]| -> Vec<usize> {
            (found.trees.iter())
                .filter(|tree| kinds.contains(&tree.kind))
                .flat_map(bones_of)
                .collect()
        };
        if worn(&SHEET_KINDS).is_empty()
            && worn(&SIMULATED).is_empty()
            && !has_legs_skirt(&ir.name)
            && !crate::hair::has_locks(ir, head)
        {
            return None;
        }
        let Some(pelvis) = ir.node_index(asset_odyssey::hooks::PELVIS) else {
            warn!("{}: no robe solver without a pelvis", ir.name);
            return None;
        };
        let rest = crate::skin::rest_of(ir);
        let skeleton = Skeleton {
            parents: rest.iter().map(|(parent, ..)| *parent).collect(),
            rest: rest
                .iter()
                .map(|&(_, translation, rotation)| Frame::new(translation, rotation))
                .collect(),
            anchor: pelvis,
        };
        let body = crate::skin::fitted(ir, &rest, |skeleton| {
            Template::fit(&ragdoll::humanoid::PLAN, skeleton)
        })
        .inspect_err(|why| warn!("{}: robes without the body's capsules: {why}", ir.name))
        .ok()
        .map(|template| {
            let mut body = Body::new(&template);
            for (part, node) in body.feet() {
                let to_node = crate::skin::to_mat4(&ir.nodes[node].world).inverse();
                let points: Vec<Vec3> = (skinned_on(ir, node).into_iter())
                    .map(|p| to_node.transform_point3(p))
                    .collect();
                body.wrap(part, &points);
            }
            let garment = worn(&[SHEET_KINDS.as_slice(), SIMULATED.as_slice()].concat());
            let drawn = Drawn::new(ir, &garment);
            let parents: Vec<Option<usize>> = ir.nodes.iter().map(|node| node.parent).collect();
            for part in 0..body.parts() {
                if body.fitted_ends(part) == [false; 2] {
                    continue;
                }
                let node = body.node_of(part);
                let nodes: Vec<usize> = (0..ir.nodes.len())
                    .filter(|&n| body.part_of(&parents, n) == Some(part))
                    .collect();
                let from_node = crate::skin::to_mat4(&ir.nodes[node].world);
                let to_node = from_node.inverse();
                let axis = body
                    .ends_of(part)
                    .map(|end| from_node.transform_point3(end));
                let points: Vec<Vec3> = (drawn.under(&nodes, axis).into_iter())
                    .map(|p| to_node.transform_point3(p))
                    .collect();
                body.fit(part, &points);
                let surface: Vec<Vec3> = (drawn.surface(&nodes, axis).into_iter())
                    .map(|p| to_node.transform_point3(p))
                    .collect();
                body.shape(part, &surface);
            }
            let arms = body.arms();
            for &(part, node) in &arms {
                let to_node = crate::skin::to_mat4(&ir.nodes[node].world).inverse();
                let points: Vec<Vec3> = (skinned_on(ir, node).into_iter())
                    .map(|p| to_node.transform_point3(p))
                    .collect();
                body.cover(part, &points);
            }
            let node = |name: &str| ir.node_index(name);
            for (forearm, hand) in HANDS {
                let (Some(forearm), Some(hand)) = (node(forearm), node(hand)) else {
                    continue;
                };
                let Some(&(arm, _)) = arms.iter().find(|&&(_, n)| n == forearm) else {
                    continue;
                };
                let to_hand = crate::skin::to_mat4(&ir.nodes[hand].world).inverse();
                let wrist = |n: usize| crate::skin::to_mat4(&ir.nodes[n].world).w_axis.truncate();
                let way = to_hand.transform_vector3(wrist(hand) - wrist(forearm));
                let under: Vec<usize> = (0..ir.nodes.len())
                    .filter(|&n| {
                        std::iter::successors(Some(n), |&n| ir.nodes[n].parent).any(|n| n == hand)
                    })
                    .collect();
                let points: Vec<Vec3> = (skinned_by(ir, &under).into_iter())
                    .map(|p| to_hand.transform_point3(p))
                    .collect();
                body.hand(arm, hand, way, &points);
            }
            for (name, offset) in &profile.offsets {
                if !body.offset(name, *offset) {
                    warn!("{}: the robe profiles name no body part {name:?}", ir.name);
                }
            }
            body
        });
        let feet = (body.iter())
            .flat_map(|body| body.feet())
            .map(|(_, node)| node)
            .collect();
        let settings = Settings {
            trace: traced().is_some(),
            ..Settings::default()
        };
        let hair = crate::hair::hairdo((ir, head), &skeleton, body.as_ref(), settings);
        let sheet = (body.as_ref()).and_then(|body| skirt(ir, &found, &skeleton, body, &profile));
        let kinds: &[Kind] = match sheet {
            Some(_) => &BESIDE_SHEET,
            None => &SIMULATED,
        };
        let rig = solver_rig(&found, kinds);
        let solver = match rig.points.is_empty() {
            true => None,
            false => Some(
                Solver::new(&rig, &skeleton, body, settings)
                    .inspect_err(|why| warn!("{}: no robe solver: {why}", ir.name))
                    .ok(),
            ),
        };
        let solver = solver.flatten();
        if settings.trace
            && let Some(solver) = &solver
        {
            info!("loose trace {}:\n{}", ir.name, solver.describe());
        }
        if solver.is_none() && sheet.is_none() && hair.is_none() {
            return None;
        }
        let at_rest = |node: usize| (node, Frame::new(rest[node].1, rest[node].2));
        let mut bones = worn(kinds);
        if sheet.is_some() {
            bones.extend(worn(&SHEET_KINDS));
        }
        let bones = bones.into_iter().map(at_rest).collect();
        let hoods = worn(&[Kind::Hood]).into_iter().map(at_rest).collect();
        Some(Model {
            name: ir.name.to_ascii_lowercase(),
            solver,
            sheet,
            bones,
            hoods,
            feet,
            head: (hair.as_ref())
                .filter(|hair| !hair.head_rest.is_empty())
                .and(head)
                .map(|head| head.name.to_ascii_lowercase()),
            hair,
            nodes: ir.nodes.len(),
        })
    }

    pub fn bones(&self) -> &[(usize, Frame)] {
        &self.bones
    }

    pub fn sheet(&self) -> Option<&Skirt> {
        self.sheet.as_ref()
    }

    /// The number of the head model's nodes, with its root, when the
    /// model's hair is on them. A body that wears it lists them after its
    /// own (`Wearer::nodes`).
    pub fn head_nodes(&self) -> Option<usize> {
        let hair = self.hair.as_ref()?;
        (!hair.head_rest.is_empty()).then_some(hair.head_rest.len())
    }
}

/// The raw `KJK_CLOTH_TUNE` string (validated once).
fn tune_spec() -> &'static str {
    static SPEC: OnceLock<String> = OnceLock::new();
    SPEC.get_or_init(|| {
        let Ok(spec) = std::env::var("KJK_CLOTH_TUNE") else {
            return String::new();
        };
        let (_, unknown) = Fabric::with(&spec);
        if !unknown.is_empty() {
            warn!("KJK_CLOTH_TUNE does not understand {unknown:?}");
        }
        spec
    })
}

/// The cloth's values, with those that `KJK_CLOTH_TUNE` names changed
/// (`loose::Fabric::with`), a tuning aid.
pub fn fabric() -> Fabric {
    static FABRIC: OnceLock<Fabric> = OnceLock::new();
    *FABRIC.get_or_init(|| Fabric::with(tune_spec()).0)
}

/// Resolves a body's `Fabric` from defaults, its profile `[<body>.fabric]`,
/// and `KJK_CLOTH_TUNE` (which always wins).
fn fabric_for(overrides: &crate::profiles::FabricOverride) -> Fabric {
    let base = overrides.apply(Fabric::default());
    let spec = tune_spec();
    if spec.is_empty() {
        base
    } else {
        base.apply_spec(spec).0
    }
}

fn has_legs_skirt(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    LEGS_SKIRTS.iter().any(|start| name.starts_with(start))
}

/// The garments of `ir` as one cloth sheet: the outer side of the skin
/// that the bones of its capes, robe panels and flaps carry, or of its legs
/// skirt (`legs_skirt`). `None` when it has none.
fn skirt(
    ir: &ModelIr,
    found: &finder::Rig,
    skeleton: &Skeleton,
    body: &Body,
    profile: &crate::profiles::Profile,
) -> Option<Skirt> {
    let overrides = &profile.garments;
    let trees: Vec<Worn> = (found.trees.iter())
        .filter_map(|tree| {
            let class = match tree.kind {
                Kind::Cape => Class::Cape,
                Kind::RobeSkirt => Class::RobeSkirt,
                Kind::Flap => Class::Flap,
                _ => return None,
            };
            let bones: Vec<usize> = bones_of(tree).collect();
            Some(Worn {
                name: ir.nodes[*bones.first()?].name.clone(),
                class,
                bones,
            })
        })
        .collect();
    let hung_from: Vec<usize> = (found.trees.iter())
        .filter(|tree| SHEET_KINDS.contains(&tree.kind))
        .flat_map(|tree| [tree.anchor, tree.attach])
        .collect();
    let legs = !trees.is_empty() || has_legs_skirt(&ir.name);
    if !legs {
        return None;
    }
    let mut meshes = Vec::new();
    let mut sheets: Vec<Sheet> = (ir.meshes.iter().enumerate())
        .filter_map(|(index, mesh)| {
            let skin = mesh.skin.as_ref()?;
            let count = mesh.positions.len();
            if skin.vertex_joints.len() != count || skin.vertex_weights.len() != count {
                return None;
            }
            meshes.push(index);
            let normals = match mesh.normals.len() == count {
                true => mesh.normals.iter().copied().map(Vec3::from_array).collect(),
                false => vec![Vec3::Z; count],
            };
            Some(Sheet {
                name: ir.nodes[mesh.node].name.clone(),
                positions: mesh
                    .positions
                    .iter()
                    .copied()
                    .map(Vec3::from_array)
                    .collect(),
                normals,
                triangles: mesh.indices.as_chunks::<3>().0.to_vec(),
                joints: skin.joints.clone(),
                inverse_binds: (skin.inverse_binds.iter())
                    .map(crate::skin::to_mat4)
                    .collect(),
                skin: (skin.vertex_joints.iter())
                    .zip(&skin.vertex_weights)
                    .map(|(joints, weights)| std::array::from_fn(|k| (joints[k], weights[k])))
                    .collect(),
                hangs: match legs_skirt(ir, index) {
                    hangs if hangs.iter().any(Option::is_some) => hangs,
                    _ => Vec::new(),
                },
            })
        })
        .collect();
    let bare = bare_legs(ir, &sheets);
    if !bare.is_empty() {
        info!(
            "{}: {} legs drawn by the legs skirt alone, which stays on them",
            ir.name,
            bare.len()
        );
    }
    for sheet in &mut sheets {
        let Sheet {
            hangs,
            skin,
            joints,
            ..
        } = sheet;
        for (hang, skin) in hangs.iter_mut().zip(skin.iter()) {
            let on_bare: f32 = (skin.iter())
                .filter(|&&(bone, _)| {
                    (joints.get(usize::from(bone))).is_some_and(|node| bare.contains(node))
                })
                .map(|&(_, weight)| weight)
                .sum();
            if let Some(share) = hang {
                *share *= 1.0 - on_bare.min(1.0);
            }
        }
    }
    let hangs: Vec<Vec<Option<f32>>> = sheets.iter().map(|sheet| sheet.hangs.clone()).collect();
    let in_legs = hangs.iter().flatten().filter(|hang| hang.is_some()).count();
    let cloth_fabric = fabric_for(&profile.fabric);
    let pattern = Pattern::new(
        &sheets,
        skeleton,
        body,
        (&trees, &hung_from, overrides),
        &cloth_fabric,
        &Settings::default(),
    )
    .inspect_err(|why| warn!("{}: no cloth sheet: {why}", ir.name))
    .ok()?;
    if pattern.free() == 0 {
        warn!(
            "{}: no cloth sheet: no particle of the garments is free",
            ir.name
        );
        return None;
    }
    if pattern.stranded() > 0 {
        info!(
            "{}: {} particles of the cloth sheet hang from no pinned particle, so the skin carries them",
            ir.name,
            pattern.stranded()
        );
    }
    info!(
        "{}: a cloth sheet of {} particles, {} free, {} triangles, {} vertices that follow it, and {} vertices of a skirt in a legs mesh",
        ir.name,
        pattern.particles(),
        pattern.free(),
        pattern.triangles(),
        pattern.followers(),
        in_legs
    );
    let sheets = (meshes.iter())
        .map(|&index| (ir.meshes[index].node, ir.meshes[index].positions.len()))
        .collect();
    Some(Skirt {
        pattern: Arc::new(pattern),
        fabric: cloth_fabric,
        meshes,
        sheets,
        hangs,
    })
}

/// The shins and thighs of `ir` that no mesh draws but its legs skirt: no
/// vertex of `sheets` outside a legs skirt is carried by one by half or
/// more, and no mesh hangs on one. Nihilus's robe is the only thing on his legs,
/// while a KOTOR 1 Jedi robe has boot-and-shin pieces under its skirt. A
/// skirt vertex loses the share of its hanging that a bare leg carries, so
/// it stays on the leg as in the original model.
fn bare_legs(ir: &ModelIr, sheets: &[Sheet]) -> Vec<usize> {
    let shins: Vec<usize> = ["lfoot_g", "rfoot_g"]
        .iter()
        .filter_map(|name| ir.nodes[ir.node_index(name)?].parent)
        .collect();
    let thighs = shins.iter().filter_map(|&shin| ir.nodes[shin].parent);
    let legs: Vec<usize> = shins.iter().copied().chain(thighs).collect();
    legs.into_iter()
        .filter(|&leg| {
            let held = (sheets.iter())
                .flat_map(|sheet| {
                    (sheet.skin.iter().enumerate()).filter(|&(vertex, skin)| {
                        sheet.hangs.get(vertex).copied().flatten().is_none()
                            && skin.iter().any(|&(bone, weight)| {
                                weight >= 0.5 && sheet.joints.get(usize::from(bone)) == Some(&leg)
                            })
                    })
                })
                .count();
            !ir.meshes.iter().any(|mesh| mesh.node == leg) && held == 0
        })
        .collect()
}

/// For each vertex of mesh `mesh` of `ir` that is part of a skirt in a
/// legs mesh, the share of its weight on the legs that hangs from the
/// pelvis (`HANG_NEAR`, `HANG_FAR`, `HANG_DROP`). The mesh is cut into
/// its pieces, with the vertices that rest at one place welded. A piece is a skirt when it
/// has `SKIRT_LEAST` vertices far from the legs (`SKIRT_AWAY`). Each leg is
/// the line from the hip to the knee and the ankle.
fn legs_skirt(ir: &ModelIr, mesh: usize) -> Vec<Option<f32>> {
    let mesh = &ir.meshes[mesh];
    let Some(skin) = mesh.skin.as_ref() else {
        return Vec::new();
    };
    let world = |node: usize| crate::skin::to_mat4(&ir.nodes[node].world);
    let place = |node: usize| world(node).w_axis.truncate();
    let parent = |node: usize| ir.nodes[node].parent;
    let legs: Vec<[usize; 3]> = ["lfoot_g", "rfoot_g"]
        .iter()
        .filter_map(|name| {
            let foot = ir.node_index(name)?;
            let shin = parent(foot)?;
            Some([parent(shin)?, shin, foot])
        })
        .collect();
    if legs.len() != 2 {
        return Vec::new();
    }
    let hips = legs
        .iter()
        .map(|leg| place(leg[0]).z)
        .fold(f32::MIN, f32::max);
    let binds: Vec<Mat4> = (skin.joints.iter().zip(&skin.inverse_binds))
        .map(|(&node, bind)| world(node) * crate::skin::to_mat4(bind))
        .collect();
    let count = mesh.positions.len();
    let mut at = Vec::with_capacity(count);
    let mut far = Vec::with_capacity(count);
    let mut shares = Vec::with_capacity(count);
    for (vertex, p) in mesh.positions.iter().enumerate() {
        let (Some(slots), Some(weights)) = (
            skin.vertex_joints.get(vertex),
            skin.vertex_weights.get(vertex),
        ) else {
            return Vec::new();
        };
        let mut placed = Mat4::ZERO;
        let mut on_legs = 0.0;
        for (&slot, &weight) in slots.iter().zip(weights) {
            let slot = usize::from(slot);
            if let Some(bind) = binds.get(slot) {
                placed += *bind * weight;
            }
            if (skin.joints.get(slot))
                .is_some_and(|node| legs.iter().any(|leg| leg[..2].contains(node)))
            {
                on_legs += weight;
            }
        }
        let p = placed.transform_point3(Vec3::from_array(*p));
        let away_from = |segments: &[(usize, usize)]| {
            (legs.iter())
                .flat_map(|leg| segments.iter().map(move |&(a, b)| (leg[a], leg[b])))
                .map(|(a, b)| {
                    let (a, b) = (place(a), place(b));
                    p.distance(ragdoll::closest_on_segment(p, a, b))
                })
                .fold(f32::MAX, f32::min)
        };
        let away = away_from(&[(0, 1), (1, 2)]);
        far.push(on_legs >= 0.5 && p.z < hips && away > SKIRT_AWAY);
        let ease = |t: f32| {
            let t = t.clamp(0.0, 1.0);
            t * t * (3.0 - 2.0 * t)
        };
        shares.push(
            ease((away - HANG_NEAR) / (HANG_FAR - HANG_NEAR)) * ease((hips - p.z) / HANG_DROP),
        );
        at.push(p);
    }
    let mut piece: Vec<usize> = (0..count).collect();
    fn root(piece: &mut [usize], mut v: usize) -> usize {
        while piece[v] != v {
            piece[v] = piece[piece[v]];
            v = piece[v];
        }
        v
    }
    let mut first_at: HashMap<[i32; 3], usize> = HashMap::new();
    let key = |p: Vec3| (p * 1e4).round().as_ivec3().to_array();
    let joins = (mesh.indices.as_chunks::<3>().0.iter())
        .flat_map(|t| {
            [
                (t[0] as usize, t[1] as usize),
                (t[1] as usize, t[2] as usize),
            ]
        })
        .chain((0..count).map(|v| (v, *first_at.entry(key(at[v])).or_insert(v))));
    for (a, b) in joins.collect::<Vec<_>>() {
        let (a, b) = (root(&mut piece, a), root(&mut piece, b));
        piece[a] = b;
    }
    let mut far_in = vec![0usize; count];
    for v in (0..count).filter(|&v| far[v]) {
        far_in[root(&mut piece, v)] += 1;
    }
    (0..count)
        .map(|v| (far_in[root(&mut piece, v)] >= SKIRT_LEAST).then_some(shares[v]))
        .collect()
}

/// Every vertex of `ir`'s skinned meshes that node `node` carries with a
/// weight of at least one half, where it rests in model space. A boot is
/// the vertices on its foot.
fn skinned_on(ir: &ModelIr, node: usize) -> Vec<Vec3> {
    skinned_by(ir, &[node])
}

/// How far out from the body a garment is looked for over a vertex
/// (metres), by `Drawn::under`.
const COVER_OUT: f32 = 0.6;

/// The vertices of `ir`'s skinned meshes at rest in model space, and the
/// garments' triangles, to fit the body's parts to the body as it is drawn
/// (`loose::Body::fit`).
struct Drawn {
    /// Each vertex that is not part of a garment, with its bones and
    /// weights.
    vertices: Vec<(Vec3, Vec<(usize, f32)>)>,
    /// The triangles with a corner in a garment.
    garments: Vec<[Vec3; 3]>,
    /// The triangles with no corner in a garment, by their corners' places
    /// in `vertices`.
    triangles: Vec<[usize; 3]>,
}

impl Drawn {
    /// A vertex is part of a garment when the garment's bones `garment`
    /// carry it by half or more, or when it is in a legs skirt
    /// (`legs_skirt`).
    fn new(ir: &ModelIr, garment: &[usize]) -> Drawn {
        let world = |node: usize| crate::skin::to_mat4(&ir.nodes[node].world);
        let mut drawn = Drawn {
            vertices: Vec::new(),
            garments: Vec::new(),
            triangles: Vec::new(),
        };
        for (index, mesh) in ir.meshes.iter().enumerate() {
            let Some(skin) = mesh.skin.as_ref() else {
                continue;
            };
            let skirt = legs_skirt(ir, index);
            let binds: Vec<Mat4> = (skin.joints.iter().zip(&skin.inverse_binds))
                .map(|(&node, bind)| world(node) * crate::skin::to_mat4(bind))
                .collect();
            let mut at = Vec::with_capacity(mesh.positions.len());
            let mut worn = Vec::with_capacity(mesh.positions.len());
            let mut kept = Vec::with_capacity(mesh.positions.len());
            for (vertex, p) in mesh.positions.iter().enumerate() {
                let (Some(slots), Some(weights)) = (
                    skin.vertex_joints.get(vertex),
                    skin.vertex_weights.get(vertex),
                ) else {
                    return drawn;
                };
                let mut placed = Mat4::ZERO;
                let mut bones = Vec::new();
                for (&slot, &weight) in slots.iter().zip(weights) {
                    let slot = usize::from(slot);
                    if let Some(bind) = binds.get(slot) {
                        placed += *bind * weight;
                    }
                    if let Some(&joint) = skin.joints.get(slot) {
                        bones.push((joint, weight));
                    }
                }
                let p = placed.transform_point3(Vec3::from_array(*p));
                let on_garment: f32 = (bones.iter())
                    .filter(|(joint, _)| garment.contains(joint))
                    .map(|(_, weight)| weight)
                    .sum();
                let in_garment =
                    on_garment >= 0.5 || skirt.get(vertex).copied().flatten().is_some();
                kept.push((!in_garment).then_some(drawn.vertices.len()));
                if !in_garment {
                    drawn.vertices.push((p, bones));
                }
                at.push(p);
                worn.push(in_garment);
            }
            for t in mesh.indices.as_chunks::<3>().0 {
                let t = t.map(|v| v as usize);
                if t.iter().any(|&v| worn[v]) {
                    drawn.garments.push(t.map(|v| at[v]));
                } else if let [Some(a), Some(b), Some(c)] = t.map(|v| kept[v]) {
                    drawn.triangles.push([a, b, c]);
                }
            }
        }
        drawn
    }

    /// Whether vertex `vertex` is one that the nodes `nodes` together carry
    /// by half or more.
    fn carried(&self, vertex: usize, nodes: &[usize]) -> bool {
        let carried: f32 = (self.vertices[vertex].1.iter())
            .filter(|(joint, _)| nodes.contains(joint))
            .map(|(_, weight)| weight)
            .sum();
        carried >= 0.5
    }

    /// Whether a garment covers vertex `vertex`: a garment lies farther out
    /// from the segment `axis` than the vertex, and none lies between them.
    /// A belt drawn over a robe is not covered, so that the robe is not
    /// pushed out past it.
    fn covered(&self, vertex: usize, axis: [Vec3; 2]) -> bool {
        let p = self.vertices[vertex].0;
        let on_axis = ragdoll::closest_on_segment(p, axis[0], axis[1]);
        let Some(way) = (p - on_axis).try_normalize() else {
            return false;
        };
        let meets =
            |from: Vec3, to: Vec3| (self.garments.iter()).any(|t| segment_crosses(from, to, t));
        meets(p, p + way * COVER_OUT) && !meets(on_axis, p)
    }

    /// The vertices that the nodes `nodes` together carry by half or more
    /// and that a garment covers around the segment `axis` (`covered`).
    fn under(&self, nodes: &[usize], axis: [Vec3; 2]) -> Vec<Vec3> {
        (0..self.vertices.len())
            .filter(|&v| self.carried(v, nodes) && self.covered(v, axis))
            .map(|v| self.vertices[v].0)
            .collect()
    }

    /// Points spread over the triangles that have a corner the nodes
    /// `nodes` carry by half or more and whose corners a garment all covers
    /// around the segment `axis`. A low leg has few vertices, and a plate
    /// that the robe meets between them is still the leg.
    fn surface(&self, nodes: &[usize], axis: [Vec3; 2]) -> Vec<Vec3> {
        let mut covered: Vec<Option<bool>> = vec![None; self.vertices.len()];
        let mut is_covered = |v: usize| *covered[v].get_or_insert_with(|| self.covered(v, axis));
        let mut points = Vec::new();
        for &t in &self.triangles {
            if !t.iter().any(|&v| self.carried(v, nodes)) || !t.iter().all(|&v| is_covered(v)) {
                continue;
            }
            let [a, b, c] = t.map(|v| self.vertices[v].0);
            for i in 0..=SURFACE_STEPS {
                for j in 0..=SURFACE_STEPS - i {
                    let (u, w) = (i as f32, j as f32);
                    let n = SURFACE_STEPS as f32;
                    points.push(a + (b - a) * (u / n) + (c - a) * (w / n));
                }
            }
        }
        points
    }
}

/// How many steps along each edge `Drawn::surface` spreads its points.
const SURFACE_STEPS: usize = 5;

/// Whether the segment `p`..`q` passes through the triangle `t`.
fn segment_crosses(p: Vec3, q: Vec3, [a, b, c]: &[Vec3; 3]) -> bool {
    let normal = (*b - *a).cross(*c - *a);
    let (dp, dq) = ((p - *a).dot(normal), (q - *a).dot(normal));
    if dp * dq > 0.0 || dp == dq {
        return false;
    }
    let hit = p + (q - p) * (dp / (dp - dq));
    let (ab, ac, ah) = (*b - *a, *c - *a, hit - *a);
    let (d00, d01, d11) = (ab.dot(ab), ab.dot(ac), ac.dot(ac));
    let (d20, d21) = (ah.dot(ab), ah.dot(ac));
    let denominator = d00 * d11 - d01 * d01;
    if denominator.abs() < 1e-12 {
        return false;
    }
    let v = (d11 * d20 - d01 * d21) / denominator;
    let w = (d00 * d21 - d01 * d20) / denominator;
    v > 1e-6 && w > 1e-6 && v + w < 1.0 - 1e-6
}

/// Every vertex of `ir`'s skinned meshes that the nodes `nodes` together
/// carry with a weight of at least one half, where it rests in model space.
fn skinned_by(ir: &ModelIr, nodes: &[usize]) -> Vec<Vec3> {
    let world = |node: usize| crate::skin::to_mat4(&ir.nodes[node].world);
    let mut points = Vec::new();
    for mesh in &ir.meshes {
        let Some(skin) = mesh.skin.as_ref() else {
            continue;
        };
        let binds: Vec<Mat4> = (skin.joints.iter().zip(&skin.inverse_binds))
            .map(|(&node, bind)| world(node) * crate::skin::to_mat4(bind))
            .collect();
        for (vertex, p) in mesh.positions.iter().enumerate() {
            let (Some(slots), Some(weights)) = (
                skin.vertex_joints.get(vertex),
                skin.vertex_weights.get(vertex),
            ) else {
                continue;
            };
            let mut placed = Mat4::ZERO;
            let mut on_node = 0.0;
            for (&slot, &weight) in slots.iter().zip(weights) {
                let slot = usize::from(slot);
                if let Some(bind) = binds.get(slot) {
                    placed += *bind * weight;
                }
                if (skin.joints.get(slot)).is_some_and(|joint| nodes.contains(joint)) {
                    on_node += weight;
                }
            }
            if on_node >= 0.5 {
                points.push(placed.transform_point3(Vec3::from_array(*p)));
            }
        }
    }
    points
}

/// The robe and cape values changed for the run, a tuning aid:
/// `KJK_LOOSE_TUNE` (`asset_ja::loose::physics::tune`).
pub fn tune() {
    let Ok(spec) = std::env::var("KJK_LOOSE_TUNE") else {
        return;
    };
    let not_understood = finder::physics::tune(&spec);
    info!("robes and capes tuned: {spec}");
    if !not_understood.is_empty() {
        warn!("KJK_LOOSE_TUNE does not understand {not_understood:?}");
    }
}

/// The robe solver's trace, a debugging aid, from `KJK_LOOSE_TRACE` (the
/// file), `KJK_LOOSE_TRACE_FROM` and `KJK_LOOSE_TRACE_TO` (the span of game
/// time, in seconds). Each step of each body then writes one JSON line,
/// and each of its substeps within the span writes another
/// (`loose::Settings::trace`). The log lists each traced model's points
/// and what they meet.
pub struct Trace {
    pub file: Mutex<std::fs::File>,
    pub from: f64,
    pub to: f64,
}

pub fn traced() -> Option<&'static Trace> {
    static TRACED: OnceLock<Option<Trace>> = OnceLock::new();
    TRACED
        .get_or_init(|| {
            let path = std::env::var("KJK_LOOSE_TRACE").ok()?;
            let file = (std::fs::OpenOptions::new().create(true).append(true))
                .open(&path)
                .inspect_err(|why| warn!("the robe trace {path} does not open: {why}"))
                .ok()?;
            let seconds = |name: &str| std::env::var(name).ok()?.parse::<f64>().ok();
            Some(Trace {
                file: Mutex::new(file),
                from: seconds("KJK_LOOSE_TRACE_FROM").unwrap_or(0.0),
                to: seconds("KJK_LOOSE_TRACE_TO").unwrap_or(f64::MAX),
            })
        })
        .as_ref()
}
