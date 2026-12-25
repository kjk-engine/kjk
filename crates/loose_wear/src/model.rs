//! The solvers set up once for a body model: its cloth sheet, its strands
//! and its hair, from the loose bones that the finder (`asset_ja::loose`)
//! reads in the model and its clips.
//!
//! - Its capes, robe panels and flaps (`SHEET_KINDS`), and a skirt in its
//!   legs mesh, are one cloth sheet. On a model whose garments make no
//!   sheet, `solver_rig` gives the kinds in `SIMULATED` to the strand
//!   solver. Every other loose bone keeps its clips' keys.

use std::collections::{HashMap, HashSet};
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
/// A piece of a mesh is a skirt when its deduplicated triangles below the
/// hips with a corner farther than `SKIRT_AWAY` from both legs (and carried
/// by half or more by thighs and shins) cover at least `SKIRT_AREA` (m²) and
/// include at least `SKIRT_LEAST` unique welded vertices. Pieces that are the
/// only geometry drawing bare thighs or shins (no separate trousers underneath)
/// must additionally reach below the knees (`SKIRT_BELOW_KNEE_LEAST`), so a
/// hip-level overhang welded onto bare trousers and boots stays on its skin
/// while knee-length tunics over separate trousers still simulate as cloth.
const SKIRT_AWAY: f32 = 0.12;
const SKIRT_AREA: f32 = 0.25;
const SKIRT_LEAST: usize = 30;
const SKIRT_BELOW_KNEE_LEAST: usize = 15;
/// A vertex carried almost wholly by a foot and its descendants (toes) is
/// boot geometry rather than a shin-blended robe hem, so it never hangs from
/// the pelvis even when merged into a skirt piece alongside separate boots.
const PURE_FOOT_WEIGHT: f32 = 0.85;
/// Vertices this far above the hips with no weight on the pelvis or legs
/// belong to the upper body (chest, arms, head) in a merged whole-body mesh
/// and stay outside a legs skirt.
const UPPER_BODY_ABOVE_HIPS: f32 = 0.25;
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
    /// The loose cloth of remade garments (`crate::dressed`).
    pub garments: Option<crate::dressed::Garments>,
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
        let check_legs = !worn(&SHEET_KINDS).is_empty() || has_legs_skirt(&ir.name);
        let legs_hangs = match check_legs {
            true => find_legs_skirts(ir),
            false => vec![Vec::new(); ir.meshes.len()],
        };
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
            let drawn = Drawn::new(ir, &garment, &legs_hangs);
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
        let sheet = (body.as_ref())
            .and_then(|body| skirt(ir, &found, &skeleton, body, &profile, &legs_hangs));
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
            garments: None,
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

    /// The model of a body whose only loose parts are remade garments.
    pub(crate) fn of_garments(ir: &ModelIr, garments: crate::dressed::Garments) -> Model {
        Model {
            name: ir.name.to_ascii_lowercase(),
            solver: None,
            sheet: None,
            garments: Some(garments),
            bones: Vec::new(),
            hoods: Vec::new(),
            feet: Vec::new(),
            hair: None,
            nodes: ir.nodes.len(),
            head: None,
        }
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
/// skirt (`find_legs_skirts`). `None` when it has none.
fn skirt(
    ir: &ModelIr,
    found: &finder::Rig,
    skeleton: &Skeleton,
    body: &Body,
    profile: &crate::profiles::Profile,
    legs_hangs: &[Vec<Option<f32>>],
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
    if trees.is_empty() && legs_hangs.iter().all(Vec::is_empty) {
        return None;
    }
    let mut meshes = Vec::new();
    let sheets: Vec<Sheet> = (ir.meshes.iter().enumerate())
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
                hangs: legs_hangs.get(index).map_or_else(Vec::new, Clone::clone),
            })
        })
        .collect();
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

/// One leg's bones for legs-skirt detection and bare-leg checking.
struct LegBones {
    thigh: usize,
    shin: usize,
    foot: usize,
    /// `foot` and all of its descendants (e.g. `lfoott_g`, `rfoott_g`).
    foot_subtree: Vec<usize>,
}

fn leg_bones(ir: &ModelIr) -> Option<[LegBones; 2]> {
    let parent = |node: usize| ir.nodes[node].parent;
    let legs: Vec<LegBones> = ["lfoot_g", "rfoot_g"]
        .iter()
        .filter_map(|name| {
            let foot = ir.node_index(name)?;
            let shin = parent(foot)?;
            let thigh = parent(shin)?;
            let foot_subtree = (0..ir.nodes.len())
                .filter(|&n| std::iter::successors(Some(n), |&k| parent(k)).any(|k| k == foot))
                .collect();
            Some(LegBones {
                thigh,
                shin,
                foot,
                foot_subtree,
            })
        })
        .collect();
    legs.try_into().ok()
}

/// Total weight on `nodes` for `vertex` in `skin`.
fn weight_on(skin: &asset_odyssey::model::SkinIr, vertex: usize, nodes: &[usize]) -> f32 {
    let (Some(slots), Some(weights)) = (
        skin.vertex_joints.get(vertex),
        skin.vertex_weights.get(vertex),
    ) else {
        return 0.0;
    };
    slots
        .iter()
        .zip(weights)
        .filter(|&(&slot, _)| {
            skin.joints
                .get(usize::from(slot))
                .is_some_and(|node| nodes.contains(node))
        })
        .map(|(_, &weight)| weight)
        .sum()
}

struct MeshSkirt {
    hangs: Vec<Option<f32>>,
    piece_of: Vec<usize>,
    below_knee_pieces: HashSet<usize>,
}

/// Finds legs-skirt hang shares for every mesh of `ir`, attenuates bare
/// thighs/shins/feet that no other mesh draws, drops hip-only bare-leg pieces
/// that lack below-knee skirt coverage, and prunes connected pieces whose
/// vertices all quantize to zero hang share. Computed once per model and
/// shared by `Drawn::new` and `skirt`.
fn find_legs_skirts(ir: &ModelIr) -> Vec<Vec<Option<f32>>> {
    let Some(legs) = leg_bones(ir) else {
        return vec![Vec::new(); ir.meshes.len()];
    };
    let place = |node: usize| {
        crate::skin::to_mat4(&ir.nodes[node].world)
            .w_axis
            .truncate()
    };
    let hips = legs
        .iter()
        .map(|leg| place(leg.thigh).z)
        .fold(f32::MIN, f32::max);
    let knees = legs
        .iter()
        .map(|leg| place(leg.shin).z)
        .fold(f32::MIN, f32::max);
    let pelvis = ir.node_index(asset_odyssey::hooks::PELVIS);

    let mut per_mesh: Vec<MeshSkirt> = (0..ir.meshes.len())
        .map(|index| mesh_legs_skirt(ir, index, &legs, pelvis, hips, knees))
        .collect();
    if per_mesh.iter().all(|s| s.hangs.is_empty()) {
        return vec![Vec::new(); ir.meshes.len()];
    }

    let (bare_groups, bare_leg_nodes, bare_nodes) = bare_legs(ir, &legs, &per_mesh);
    if !bare_nodes.is_empty() {
        info!(
            "{}: {} legs drawn by the legs skirt alone, which stays on them",
            ir.name, bare_groups
        );
        for (mesh, skirt) in ir.meshes.iter().zip(&mut per_mesh) {
            if skirt.hangs.is_empty() {
                continue;
            }
            let Some(skin) = mesh.skin.as_ref() else {
                continue;
            };
            // A piece that draws bare thighs/shins (no separate trousers) must
            // actually reach below the knees (Nihilus pattern); hip overhangs
            // welded onto bare trousers + boots are dropped before cloth setup.
            let drop_pieces: HashSet<usize> = if bare_leg_nodes.is_empty() {
                HashSet::new()
            } else {
                skirt
                    .hangs
                    .iter()
                    .enumerate()
                    .filter(|&(v, hang)| {
                        hang.is_some()
                            && !skirt.below_knee_pieces.contains(&skirt.piece_of[v])
                            && weight_on(skin, v, &bare_leg_nodes) >= 0.5
                    })
                    .map(|(v, _)| skirt.piece_of[v])
                    .collect()
            };
            for (vertex, hang) in skirt.hangs.iter_mut().enumerate() {
                if let Some(share) = hang {
                    if drop_pieces.contains(&skirt.piece_of[vertex]) {
                        *hang = None;
                    } else {
                        let on_bare = weight_on(skin, vertex, &bare_nodes);
                        *share *= 1.0 - on_bare.min(1.0);
                    }
                }
            }
        }
    }

    // Prune connected pieces whose vertices all quantize to zero hang share,
    // so inert meshes or merged non-hanging pieces stay GPU-skinned.
    for skirt in &mut per_mesh {
        if skirt.hangs.is_empty() {
            continue;
        }
        let active_pieces: HashSet<usize> = skirt
            .hangs
            .iter()
            .enumerate()
            .filter(|(_, hang)| hang.is_some_and(|share| loose::quantize_hang(share) > 0.0))
            .map(|(v, _)| skirt.piece_of[v])
            .collect();
        if active_pieces.is_empty() {
            skirt.hangs.clear();
            continue;
        }
        for (v, hang) in skirt.hangs.iter_mut().enumerate() {
            if !active_pieces.contains(&skirt.piece_of[v]) {
                *hang = None;
            }
        }
    }

    per_mesh.into_iter().map(|s| s.hangs).collect()
}

/// The thighs, shins, and foot subtrees of `ir` that no mesh draws outside a
/// legs skirt: no vertex outside `per_mesh`'s legs skirts carries the group by
/// half or more (summed across the group, so a foot+toe split weight still
/// counts), and no rigid mesh hangs on any node of the group. Returns
/// `(bare_group_count, bare_thigh_and_shin_nodes, all_bare_nodes)`.
fn bare_legs(
    ir: &ModelIr,
    legs: &[LegBones; 2],
    per_mesh: &[MeshSkirt],
) -> (usize, Vec<usize>, Vec<usize>) {
    let groups: [(bool, &[usize]); 6] = [
        (true, std::slice::from_ref(&legs[0].shin)),
        (true, std::slice::from_ref(&legs[1].shin)),
        (true, std::slice::from_ref(&legs[0].thigh)),
        (true, std::slice::from_ref(&legs[1].thigh)),
        (false, legs[0].foot_subtree.as_slice()),
        (false, legs[1].foot_subtree.as_slice()),
    ];
    let mut bare_groups = 0usize;
    let mut bare_leg_nodes = Vec::new();
    let mut bare_nodes = Vec::new();
    for (is_leg, group) in groups {
        if ir.meshes.iter().any(|mesh| group.contains(&mesh.node)) {
            continue;
        }
        let held = ir.meshes.iter().zip(per_mesh).any(|(mesh, skirt)| {
            let Some(skin) = mesh.skin.as_ref() else {
                return false;
            };
            (0..mesh.positions.len()).any(|vertex| {
                skirt.hangs.get(vertex).copied().flatten().is_none()
                    && weight_on(skin, vertex, group) >= 0.5
            })
        });
        if !held {
            bare_groups += 1;
            if is_leg {
                bare_leg_nodes.extend_from_slice(group);
            }
            bare_nodes.extend_from_slice(group);
        }
    }
    (bare_groups, bare_leg_nodes, bare_nodes)
}

/// For each vertex of mesh `mesh` of `ir` that is part of a skirt in a
/// legs mesh, the share of its weight on the legs that hangs from the
/// pelvis (`HANG_NEAR`, `HANG_FAR`, `HANG_DROP`), together with each vertex's
/// welded connected-component root and which components also reach below the
/// knees. A piece is a candidate skirt when its deduplicated triangles below
/// the hips with a corner far from the legs (`SKIRT_AWAY`) cover at least
/// `SKIRT_AREA` and include at least `SKIRT_LEAST` unique welded vertices.
fn mesh_legs_skirt(
    ir: &ModelIr,
    mesh: usize,
    legs: &[LegBones; 2],
    pelvis: Option<usize>,
    hips: f32,
    knees: f32,
) -> MeshSkirt {
    let empty = || MeshSkirt {
        hangs: Vec::new(),
        piece_of: Vec::new(),
        below_knee_pieces: HashSet::new(),
    };
    let mesh = &ir.meshes[mesh];
    let Some(skin) = mesh.skin.as_ref() else {
        return empty();
    };
    let count = mesh.positions.len();
    if skin.vertex_joints.len() != count || skin.vertex_weights.len() != count {
        return empty();
    }
    let world = |node: usize| crate::skin::to_mat4(&ir.nodes[node].world);
    let place = |node: usize| world(node).w_axis.truncate();
    let leg_segments: [[Vec3; 2]; 4] = [
        [place(legs[0].thigh), place(legs[0].shin)],
        [place(legs[0].shin), place(legs[0].foot)],
        [place(legs[1].thigh), place(legs[1].shin)],
        [place(legs[1].shin), place(legs[1].foot)],
    ];
    let binds: Vec<Mat4> = (skin.joints.iter().zip(&skin.inverse_binds))
        .map(|(&node, bind)| world(node) * crate::skin::to_mat4(bind))
        .collect();
    let mut at = Vec::with_capacity(count);
    let mut hip_far = Vec::with_capacity(count);
    let mut knee_far = Vec::with_capacity(count);
    let mut shares = Vec::with_capacity(count);
    let mut upper_body = Vec::with_capacity(count);
    for (vertex, p) in mesh.positions.iter().enumerate() {
        let slots = &skin.vertex_joints[vertex];
        let weights = &skin.vertex_weights[vertex];
        let mut placed = Mat4::ZERO;
        let mut on_legs = 0.0;
        let mut on_foot = 0.0;
        let mut on_pelvis = 0.0;
        for (&slot, &weight) in slots.iter().zip(weights) {
            let slot = usize::from(slot);
            if let Some(bind) = binds.get(slot) {
                placed += *bind * weight;
            }
            if let Some(&node) = skin.joints.get(slot) {
                if legs.iter().any(|leg| leg.thigh == node || leg.shin == node) {
                    on_legs += weight;
                }
                if legs.iter().any(|leg| leg.foot_subtree.contains(&node)) {
                    on_foot += weight;
                }
                if pelvis == Some(node) {
                    on_pelvis += weight;
                }
            }
        }
        let p = placed.transform_point3(Vec3::from_array(*p));
        let away = leg_segments
            .iter()
            .map(|&[a, b]| p.distance(ragdoll::closest_on_segment(p, a, b)))
            .fold(f32::MAX, f32::min);
        let far = on_legs >= 0.5 && p.z < hips && away > SKIRT_AWAY;
        hip_far.push(far);
        knee_far.push(far && p.z < knees);
        let ease = |t: f32| {
            let t = t.clamp(0.0, 1.0);
            t * t * (3.0 - 2.0 * t)
        };
        let share = if on_foot >= PURE_FOOT_WEIGHT {
            0.0
        } else {
            ease((away - HANG_NEAR) / (HANG_FAR - HANG_NEAR)) * ease((hips - p.z) / HANG_DROP)
        };
        shares.push(share);
        upper_body.push(
            p.z > hips + UPPER_BODY_ABOVE_HIPS
                && on_legs == 0.0
                && on_foot == 0.0
                && on_pelvis == 0.0,
        );
        at.push(p);
    }

    // Weld coincident positions first so union-find and metrics are invariant
    // to UV-seam splits and unindexed triangle-soup exports.
    let key = |p: Vec3| (p * 1e4).round().as_ivec3().to_array();
    let mut weld_map: HashMap<[i32; 3], usize> = HashMap::with_capacity(count);
    let mut weld_of = Vec::with_capacity(count);
    let mut unique_count = 0usize;
    for &p in &at {
        let id = *weld_map.entry(key(p)).or_insert_with(|| {
            let id = unique_count;
            unique_count += 1;
            id
        });
        weld_of.push(id);
    }

    let mut piece: Vec<usize> = (0..unique_count).collect();
    fn root(piece: &mut [usize], mut v: usize) -> usize {
        while piece[v] != v {
            piece[v] = piece[piece[v]];
            v = piece[v];
        }
        v
    }
    for t in mesh.indices.as_chunks::<3>().0 {
        let [ia, ib, ic] = t.map(|v| v as usize);
        if ia >= count || ib >= count || ic >= count {
            continue;
        }
        let [a, b, c] = [weld_of[ia], weld_of[ib], weld_of[ic]];
        for (u, v) in [(a, b), (b, c)] {
            let (ru, rv) = (root(&mut piece, u), root(&mut piece, v));
            piece[ru] = rv;
        }
    }

    // Deduplicate triangles sharing the same three welded corners so
    // double-sided card meshes do not count double.
    let mut seen_tris: HashSet<[usize; 3]> = HashSet::new();
    let mut far_area = vec![0.0f32; unique_count];
    let mut bk_area = vec![0.0f32; unique_count];
    for t in mesh.indices.as_chunks::<3>().0 {
        let [ia, ib, ic] = t.map(|v| v as usize);
        if ia >= count || ib >= count || ic >= count {
            continue;
        }
        let mut corners = [weld_of[ia], weld_of[ib], weld_of[ic]];
        if corners[0] == corners[1] || corners[1] == corners[2] || corners[0] == corners[2] {
            continue;
        }
        corners.sort_unstable();
        if !seen_tris.insert(corners) {
            continue;
        }
        let any_far = hip_far[ia] || hip_far[ib] || hip_far[ic];
        let any_bk = knee_far[ia] || knee_far[ib] || knee_far[ic];
        if any_far || any_bk {
            let area = 0.5 * (at[ib] - at[ia]).cross(at[ic] - at[ia]).length();
            let comp = root(&mut piece, weld_of[ia]);
            if any_far {
                far_area[comp] += area;
            }
            if any_bk {
                bk_area[comp] += area;
            }
        }
    }

    let mut far_welded = vec![false; unique_count];
    let mut bk_welded = vec![false; unique_count];
    for v in 0..count {
        if hip_far[v] {
            far_welded[weld_of[v]] = true;
        }
        if knee_far[v] {
            bk_welded[weld_of[v]] = true;
        }
    }
    let mut uniq_far = vec![0usize; unique_count];
    let mut uniq_bk = vec![0usize; unique_count];
    for w in 0..unique_count {
        let comp = root(&mut piece, w);
        if far_welded[w] {
            uniq_far[comp] += 1;
        }
        if bk_welded[w] {
            uniq_bk[comp] += 1;
        }
    }

    let mut below_knee_pieces = HashSet::new();
    let mut any_skirt = false;
    let mut piece_of = Vec::with_capacity(count);
    let mut hangs = Vec::with_capacity(count);
    for v in 0..count {
        let comp = root(&mut piece, weld_of[v]);
        piece_of.push(comp);
        if bk_area[comp] >= SKIRT_AREA && uniq_bk[comp] >= SKIRT_BELOW_KNEE_LEAST {
            below_knee_pieces.insert(comp);
        }
        let is_skirt =
            far_area[comp] >= SKIRT_AREA && uniq_far[comp] >= SKIRT_LEAST && !upper_body[v];
        if is_skirt {
            any_skirt = true;
            hangs.push(Some(shares[v]));
        } else {
            hangs.push(None);
        }
    }
    if !any_skirt {
        return empty();
    }
    MeshSkirt {
        hangs,
        piece_of,
        below_knee_pieces,
    }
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
    /// (`find_legs_skirts`).
    fn new(ir: &ModelIr, garment: &[usize], legs_hangs: &[Vec<Option<f32>>]) -> Drawn {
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
            let skirt = legs_hangs.get(index).map_or(&[][..], Vec::as_slice);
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
