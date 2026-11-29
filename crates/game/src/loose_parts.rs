//! Robe skirts and capes moved by the robe and cape solver (`loose`) in
//! play, for https://github.com/kjk-engine/roadmap/issues/5. The solver
//! runs in the view only and never reaches the sim.
//!
//! - The loose bone finder (`asset_ja::loose`) reads each body model once,
//!   when it is loaded, with the clips of its supermodel chain (`worn`).
//!   Its capes, robe panels and flaps (`SHEET_KINDS`), and a skirt in its
//!   legs mesh, are one cloth sheet. On a model whose garments make no
//!   sheet, `solver_rig` gives the kinds in `SIMULATED` to the strand
//!   solver. Every other loose bone keeps its clips' keys.
//! - The solver works on top of the models. It never changes a model or a
//!   clip as they are read. The clips still key the bones it moves, and the
//!   solver reads each of those bones at its rest frame under its animated
//!   parent instead (`Wearing::step`). That is the bone's target, which the
//!   solver turns part of the way toward straight down
//!   (`loose::Point::hang`).
//! - The cast lists the bodies it posed this frame (`Worn`). One system,
//!   after every system that writes bone transforms and before Bevy
//!   propagates them, steps each listed body's solver by game time and
//!   blends the new turns of its loose bones over the clips' turns. A body
//!   the cast did not pose is left as it is. A fallen body is posed while
//!   its ragdoll falls, so its robe falls with it toward its rest pose. Once
//!   it lies still, the cast stops posing it and its robe keeps its last
//!   shape.
//! - A body's points go back to their target pose when it was not posed the
//!   frame before, when its model changes, when it moves more than 5 m in
//!   one frame (the solver's own test), and when a cutscene cuts to its
//!   next staged line.
//! - The area's wind (`wind`) blows on each body's cloth and strands, read
//!   once a frame at the body's place. Its air drag meets that moving air
//!   instead of still air, so an interior, whose wind is still, adds none.
//!
//! `KJK_LOOSE=off` turns the solver off for the run. The clips then play
//! their keys on every loose bone.
//!
//! The options' Cloth physics (`ClothPhysics`) chooses which bodies the
//! solver moves. At Off, it moves none. At Low, it moves only the players'
//! own characters. At Medium, it moves the bodies near the camera at the
//! full rate and those farther away at `REDUCED_RATE`, and leaves those far
//! away or out of view to their clips (`Tier`). At High, it moves every
//! body at the full rate. A body that starts or stops being moved blends
//! between its clips and the solver over `BLEND_SECONDS`. Every level
//! changes in play, Off included, because a body on its clips draws its
//! model as the game's data has it.
//!
//! Each loader keeps the solvers it made once per model name
//! (`Wearables`), beside the models it read.

use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Instant;

use asset_ja::loose::{self as finder, Kind};
use asset_odyssey::anim::AnimationIr;
use asset_odyssey::model::ModelIr;
use bevy::prelude::*;
use bevy::tasks::ComputeTaskPool;
use console::{DumpDue, DumpFacts};
use loose::{
    Body, Cloth, Fabric, Frame, Gusts, Link, Pattern, Place, Point, Puff, Rig, Settings, Sheet,
    Skeleton, Solver, Tress,
};
use vfs::resolver::Resolver;

use crate::blasts::Blasts;
use crate::loose_view::Loose;
use crate::scene::DrawnBlades;
use crate::wind::Wind;
use ragdoll::Template;

mod comb;
mod drape;
pub mod replay;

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
const KEYS_FAKE: f32 = 33.0;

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

pub(crate) fn wanted() -> bool {
    static WANTED: OnceLock<bool> = OnceLock::new();
    *WANTED.get_or_init(|| std::env::var("KJK_LOOSE").as_deref() != Ok("off"))
}

/// Whether a solver moves the loose bones in this run. The game sets it
/// from `wanted` when its plugin is built, and the viewers from `--sim`
/// when they load their model (`viewed`). Both happen before any clip is
/// bound.
static SOLVING: AtomicBool = AtomicBool::new(false);

pub(crate) fn solve_in_this_run(on: bool) {
    SOLVING.store(on, Ordering::Relaxed);
}

fn running() -> bool {
    SOLVING.load(Ordering::Relaxed)
}

/// The options' Cloth physics (`display.cloth`): which bodies the solver
/// moves, and how often.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ClothPhysics {
    /// No solver. Robes and capes move as in the original games.
    Off,
    /// Only the players' own characters, at the full rate.
    Low,
    /// The bodies near the camera at the full rate, those farther away at
    /// `REDUCED_RATE`, and none far away or out of view (`Tier`).
    #[default]
    Medium,
    /// Every body at the full rate.
    High,
}

impl ClothPhysics {
    /// The value named by a value from the settings file.
    pub fn named(value: &str) -> ClothPhysics {
        match value {
            "off" => ClothPhysics::Off,
            "low" => ClothPhysics::Low,
            "high" => ClothPhysics::High,
            _ => ClothPhysics::Medium,
        }
    }

    /// Its value in the settings file.
    pub fn name(self) -> &'static str {
        match self {
            ClothPhysics::Off => "off",
            ClothPhysics::Low => "low",
            ClothPhysics::Medium => "medium",
            ClothPhysics::High => "high",
        }
    }
}

/// How a body's robe moves this frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Tier {
    /// Stepped at the solver's full rate, 240 substeps a second.
    Full,
    /// Stepped at `REDUCED_RATE`.
    Reduced,
    /// Not stepped. The robe follows its clips.
    Animated,
}

/// How long a body takes to blend from its clips to the solver, or back
/// (seconds of game time). A quarter of a second is 15 frames at 60 frames
/// a second. A robe that swings 60 degrees from its rest pose turns back
/// about 4 degrees a frame, which reads as the robe settling, not as a
/// jump.
const BLEND_SECONDS: f32 = 0.25;

/// At Medium, a body this close to the camera (metres) is stepped at the
/// full rate. At the game's view angle of 55 degrees, a body of 1.8 m is
/// then at least 14% of the frame's height (150 pixels of 1080), and its
/// robe about 75. The solver's limits against passing through the body
/// were tuned at the full rate, and a robe this large shows a leg through
/// it.
const FULL_WITHIN: f32 = 12.0;

/// At Medium, a body this close to the camera (metres), and farther than
/// `FULL_WITHIN`, is stepped at `REDUCED_RATE`. Its robe is then 35 to 75
/// pixels tall in a frame 1080 pixels high, so a few centimetres of cloth
/// in a leg is one or two pixels. It is within the cast's `POSE_RANGE` of
/// 30 m, past which a body is posed only every few frames and could not be
/// stepped every frame anyway. Past it the robe follows its clips.
const REDUCED_WITHIN: f32 = 25.0;

/// How much farther a body may go (metres) before it drops to the next
/// tier, so that a body that stands at the line does not switch back and
/// forth every frame.
const TIER_MARGIN: f32 = 1.0;

/// The solver's substeps per second for a body at `Tier::Reduced`, half of
/// the full 240. It was tested on the 14 records of play that weigh the
/// solver against passing through the body (`replay::replay_rate`). At 240
/// they gave 1 frame of 12,569 with 10 or more robe corners sunk in the
/// body, and 1,119 frames with 3 or more boot vertices through the robe's
/// back. At 120 they gave 0 and 1,353. At 80 they gave 5 and 1,464. At 120
/// the robe sinks no more, and a boot shows through it in 10.8% of the
/// frames instead of 8.9%. At `FULL_WITHIN` and farther, a few boot
/// vertices through the robe are a pixel or two.
const REDUCED_RATE: f32 = 120.0;

/// The solver's full substeps per second (`loose::Settings::rate`).
const FULL_RATE: f32 = 240.0;

/// At Medium, a body counts as in view while a sphere this large (metres)
/// around its middle touches the camera's view. A body just past the
/// frame's edge is then still moved, so that one that comes into view is
/// already moving.
const IN_VIEW_RADIUS: f32 = 2.5;

/// The levels that `KJK_CLOTH_AT` sets during the run, a debugging aid to
/// record a body blending between its clips and the solver. Each is a game
/// time in seconds and a level, such as `3:off,5:high`.
fn scheduled_levels() -> &'static [(f64, ClothPhysics)] {
    static LEVELS: OnceLock<Vec<(f64, ClothPhysics)>> = OnceLock::new();
    LEVELS.get_or_init(|| {
        let Ok(spec) = std::env::var("KJK_CLOTH_AT") else {
            return Vec::new();
        };
        let mut levels: Vec<(f64, ClothPhysics)> = (spec.split(','))
            .filter_map(|one| {
                let (at, level) = one.split_once(':')?;
                Some((at.trim().parse().ok()?, ClothPhysics::named(level.trim())))
            })
            .collect();
        levels.sort_by(|a, b| a.0.total_cmp(&b.0));
        levels
    })
}

/// Where the camera was last frame, in game space (metres), and what it
/// saw, for Medium's tiers.
pub(crate) struct Seen {
    pub(crate) eye: Vec3,
    pub(crate) sees: Option<bevy::camera::primitives::Frustum>,
}

/// The tier of a body at `level`, standing at `at` (game space, metres).
/// `was` is its tier last frame, and `seen` the camera.
fn tier(level: ClothPhysics, (player, at): (bool, Vec3), seen: Option<&Seen>, was: Tier) -> Tier {
    match level {
        ClothPhysics::Off => Tier::Animated,
        ClothPhysics::Low if player => Tier::Full,
        ClothPhysics::Low => Tier::Animated,
        ClothPhysics::High => Tier::Full,
        ClothPhysics::Medium => {
            let Some(seen) = seen.filter(|_| !player) else {
                return Tier::Full;
            };
            let kept = |tier: Tier| if was <= tier { TIER_MARGIN } else { 0.0 };
            let in_view = seen.sees.is_none_or(|sees| {
                let sphere = bevy::camera::primitives::Sphere {
                    center: (crate::scene::game_to_bevy() * (at + Vec3::Z)).into(),
                    radius: IN_VIEW_RADIUS + kept(Tier::Reduced),
                };
                sees.intersects_sphere(&sphere, true)
            });
            let distance = at.distance(seen.eye);
            if !in_view {
                Tier::Animated
            } else if distance <= FULL_WITHIN + kept(Tier::Full) {
                Tier::Full
            } else if distance <= REDUCED_WITHIN + kept(Tier::Reduced) {
                Tier::Reduced
            } else {
                Tier::Animated
            }
        }
    }
}

/// Turns the solver on or off for a viewer's run, from its loose part
/// options, before it reads its model. A viewer without them leaves the
/// run as it was.
pub(crate) fn solve_in_viewer(loose: Option<&Loose>) {
    if let Some(loose) = loose {
        solve_in_this_run(loose.sim);
    }
}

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
pub(crate) struct Model {
    /// The body model's name, lowercase.
    name: String,
    /// The strands: the hoods, and the capes and robe skirts that are not
    /// a sheet.
    solver: Option<Solver>,
    sheet: Option<Skirt>,
    /// The bones the solvers move, and their rest frames in their parents'.
    /// The strand solver turns its own. A sheet's bones stay at rest, so
    /// that the skin they carry outside the sheet meets it.
    bones: Vec<(usize, Frame)>,
    /// The hood bones, and their rest frames, whose targets follow the
    /// clips that pull a hood up or down (`KEYS_REAL`).
    hoods: Vec<(usize, Frame)>,
    /// The node of each foot.
    feet: Vec<usize>,
    /// Its hair and other danglymeshes on the strand solver.
    hair: Option<comb::Hairdo>,
    /// The body model's number of nodes. A hairdo's skeleton has the head
    /// model's after them.
    nodes: usize,
}

/// A body model's garments as a cloth sheet: its pattern, made once per model, and
/// the mesh of the model (an index into `ModelIr::meshes`) that each of its
/// sheets is.
pub(crate) struct Skirt {
    pub(crate) pattern: Arc<Pattern>,
    pub(crate) meshes: Vec<usize>,
    /// Each sheet's node and its number of vertices, to find its mesh's
    /// entity in play.
    pub(crate) sheets: Vec<(usize, usize)>,
    /// Each sheet's vertices that are a skirt in a legs mesh, and the share
    /// of each that hangs from the pelvis (`loose::Sheet::hangs`).
    pub(crate) hangs: Vec<Vec<Option<f32>>>,
}

impl Model {
    /// The solvers for `ir`'s garments and hoods, or `None` when it has
    /// none. `head` is the head model hung at its `headhook`, whose
    /// danglymeshes join the body's (`comb`). `clips` are the clips that
    /// play on the model. They set how far each point may stray
    /// (`asset_ja::loose::physics`). The points feel the pelvis's movement
    /// through the world only in part, and the rest of the body's in full.
    pub(crate) fn new(
        ir: &ModelIr,
        head: Option<&ModelIr>,
        clips: &[&AnimationIr],
    ) -> Option<Model> {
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
            && !comb::has_locks(ir, head)
        {
            return None;
        }
        let Some(pelvis) = ir.node_index(asset_odyssey::hooks::PELVIS) else {
            warn!("{}: no robe solver without a pelvis", ir.name);
            return None;
        };
        let rest = crate::cast::rest_of(ir);
        let skeleton = Skeleton {
            parents: rest.iter().map(|(parent, ..)| *parent).collect(),
            rest: rest
                .iter()
                .map(|&(_, translation, rotation)| Frame::new(translation, rotation))
                .collect(),
            anchor: pelvis,
        };
        let body = crate::ragdolls::fitted(ir, &rest, |skeleton| {
            Template::fit(&ragdoll::humanoid::PLAN, skeleton)
        })
        .inspect_err(|why| warn!("{}: robes without the body's capsules: {why}", ir.name))
        .ok()
        .map(|template| {
            let mut body = Body::new(&template);
            for (part, node) in body.feet() {
                let to_node = crate::scene::to_mat4(&ir.nodes[node].world).inverse();
                let points: Vec<Vec3> = (skinned_on(ir, node).into_iter())
                    .map(|p| to_node.transform_point3(p))
                    .collect();
                body.wrap(part, &points);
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
        let hair = comb::hairdo((ir, head), &skeleton, body.as_ref(), settings);
        let sheet = (body.as_ref()).and_then(|body| skirt(ir, &found, &skeleton, body));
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
            hair,
            nodes: ir.nodes.len(),
        })
    }

    pub(crate) fn bones(&self) -> &[(usize, Frame)] {
        &self.bones
    }

    pub(crate) fn sheet(&self) -> Option<&Skirt> {
        self.sheet.as_ref()
    }

    /// The number of the head model's nodes, with its root, when the
    /// model's hair is on them. A body that wears it lists them after its
    /// own (`Wearer::nodes`).
    pub(crate) fn head_nodes(&self) -> Option<usize> {
        let hair = self.hair.as_ref()?;
        (!hair.head_rest.is_empty()).then_some(hair.head_rest.len())
    }
}

/// The cloth's values, with those that `KJK_CLOTH_TUNE` names changed
/// (`loose::Fabric::with`), a tuning aid.
pub(crate) fn fabric() -> Fabric {
    static FABRIC: OnceLock<Fabric> = OnceLock::new();
    *FABRIC.get_or_init(|| {
        let spec = std::env::var("KJK_CLOTH_TUNE").unwrap_or(String::new());
        let (fabric, unknown) = Fabric::with(&spec);
        if !unknown.is_empty() {
            warn!("KJK_CLOTH_TUNE does not understand {unknown:?}");
        }
        fabric
    })
}

fn has_legs_skirt(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    LEGS_SKIRTS.iter().any(|start| name.starts_with(start))
}

/// The garments of `ir` as one cloth sheet: the outer side of the skin
/// that the bones of its capes, robe panels and flaps carry, or of its legs
/// skirt (`legs_skirt`). `None` when it has none.
fn skirt(ir: &ModelIr, found: &finder::Rig, skeleton: &Skeleton, body: &Body) -> Option<Skirt> {
    let garment: Vec<usize> = (found.trees.iter())
        .filter(|tree| SHEET_KINDS.contains(&tree.kind))
        .flat_map(bones_of)
        .collect();
    let hung_from: Vec<usize> = (found.trees.iter())
        .filter(|tree| SHEET_KINDS.contains(&tree.kind))
        .flat_map(|tree| [tree.anchor, tree.attach])
        .collect();
    let legs = !garment.is_empty() || has_legs_skirt(&ir.name);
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
                    .map(crate::scene::to_mat4)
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
    let bare = bare_shins(ir, &sheets);
    if !bare.is_empty() {
        info!(
            "{}: {} shins drawn by the legs skirt alone, which stays on them",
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
    let pattern = Pattern::new(
        &sheets,
        skeleton,
        body,
        (&garment, &hung_from),
        &fabric(),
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
        meshes,
        sheets,
        hangs,
    })
}

/// The shins of `ir` that no mesh draws but its legs skirt: no vertex of
/// `sheets` outside a legs skirt carries one by half or more, and no mesh
/// hangs on one. Nihilus's robe is the only thing on his shins, while a
/// KOTOR 1 Jedi robe has boot-and-shin pieces under its skirt. A skirt
/// vertex loses the share of its hanging that a bare shin carries, so it
/// stays on the shin as in the original model.
fn bare_shins(ir: &ModelIr, sheets: &[Sheet]) -> Vec<usize> {
    let shins = ["lfoot_g", "rfoot_g"]
        .iter()
        .filter_map(|name| ir.nodes[ir.node_index(name)?].parent);
    shins
        .filter(|&shin| {
            !ir.meshes.iter().any(|mesh| mesh.node == shin)
                && !sheets.iter().any(|sheet| {
                    (sheet.skin.iter().enumerate()).any(|(vertex, skin)| {
                        sheet.hangs.get(vertex).copied().flatten().is_none()
                            && skin.iter().any(|&(bone, weight)| {
                                weight >= 0.5 && sheet.joints.get(usize::from(bone)) == Some(&shin)
                            })
                    })
                })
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
    let world = |node: usize| crate::scene::to_mat4(&ir.nodes[node].world);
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
        .map(|(&node, bind)| world(node) * crate::scene::to_mat4(bind))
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
        let away = (legs.iter())
            .flat_map(|leg| [(leg[0], leg[1]), (leg[1], leg[2])])
            .map(|(a, b)| {
                let (a, b) = (place(a), place(b));
                p.distance(ragdoll::closest_on_segment(p, a, b))
            })
            .fold(f32::MAX, f32::min);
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
    let world = |node: usize| crate::scene::to_mat4(&ir.nodes[node].world);
    let mut points = Vec::new();
    for mesh in &ir.meshes {
        let Some(skin) = mesh.skin.as_ref() else {
            continue;
        };
        let binds: Vec<Mat4> = (skin.joints.iter().zip(&skin.inverse_binds))
            .map(|(&node, bind)| world(node) * crate::scene::to_mat4(bind))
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
                if skin.joints.get(slot) == Some(&node) {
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
fn tune() {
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
struct Trace {
    file: Mutex<std::fs::File>,
    from: f64,
    to: f64,
}

fn traced() -> Option<&'static Trace> {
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

/// The animated skeleton that each solved body's solver read, a measuring
/// aid: `KJK_LOOSE_RECORD` (the file). Each step of each body writes one
/// JSON line (`State::write_record`), and `replay` steps the solver again
/// on them without the game, the same way every time.
fn recorded() -> Option<&'static Mutex<std::fs::File>> {
    static RECORDED: OnceLock<Option<Mutex<std::fs::File>>> = OnceLock::new();
    RECORDED
        .get_or_init(|| {
            let path = std::env::var("KJK_LOOSE_RECORD").ok()?;
            (std::fs::File::create(&path))
                .inspect_err(|why| warn!("the robe record {path} does not open: {why}"))
                .ok()
                .map(Mutex::new)
        })
        .as_ref()
}

/// The points of one body solved this frame and its root entity, for the
/// overlay (`loose_view::debug_overlay`). With several bodies, which one it
/// is may change from frame to frame.
#[derive(Resource, Default)]
pub(crate) struct DebugView {
    pub(crate) view: Option<loose::View>,
    pub(crate) root: Option<Entity>,
}

/// The solvers a loader has made, by model name in lower case (`worn`).
/// Each loader keeps its own, beside its cache of the models it read.
pub(crate) type Wearables = BTreeMap<String, Option<Arc<Model>>>;

/// The solver of the body model `ir` in play, or `None` while the solver
/// is off or when the model has no garment or hood. It is made once per
/// model name and kept in `made`, from the clips of the model's supermodel
/// chain (`cache` and `resolver` read it), so every body that wears the
/// model gets the same values.
pub(crate) fn worn(
    (cache, made): (&mut BTreeMap<String, Option<ModelIr>>, &mut Wearables),
    resolver: &Resolver,
    (ir, head): (&ModelIr, Option<&str>),
) -> Result<Option<Arc<Model>>, String> {
    if !running() {
        return Ok(None);
    }
    let head = head.filter(|head| !head.eq_ignore_ascii_case("none"));
    let name = match head {
        Some(head) => format!("{} {}", ir.name, head).to_ascii_lowercase(),
        None => ir.name.to_ascii_lowercase(),
    };
    if let Some(model) = made.get(&name) {
        return Ok(model.clone());
    }
    let head = match head {
        Some(head) => crate::viewer::cached(cache, resolver, head)?,
        None => None,
    };
    let chain = crate::viewer::chain_clips(cache, resolver, ir)?;
    let clips: Vec<&AnimationIr> = chain.iter().collect();
    let model = Model::new(ir, head.as_ref(), &clips).map(Arc::new);
    made.insert(name, model.clone());
    Ok(model)
}

/// The options of a viewer that shows `ir`, with the clips of its
/// supermodel chain when `--sim` asks for the solver. A viewer with any of
/// the loose part options turns the solver on or off for the run here.
pub(crate) fn viewed(
    loose: Option<&Loose>,
    cache: &mut BTreeMap<String, Option<ModelIr>>,
    resolver: &Resolver,
    ir: &ModelIr,
) -> Result<Option<Loose>, String> {
    let sim = loose.is_some_and(|loose| loose.sim);
    solve_in_viewer(loose);
    Ok(match loose {
        Some(loose) if sim => Some(Loose {
            chain: crate::viewer::chain_clips(cache, resolver, ir)?,
            ..loose.clone()
        }),
        loose => loose.cloned(),
    })
}

/// A body that wears a model the solver moves: the model's solver and the
/// body's node entities, by node. When the model's hair is on its head
/// (`Model::hair_on_head`), the head model's root entity and its node
/// entities follow the body's.
#[derive(Clone)]
pub(crate) struct Wearer {
    pub(crate) model: Arc<Model>,
    pub(crate) nodes: Arc<[Entity]>,
}

/// A body the cast posed this frame (`Cast::draw`).
pub(crate) struct Worn {
    /// The model's root entity, which the cast places in the world.
    pub(crate) root: Entity,
    pub(crate) wearer: Wearer,
    /// The game time the body was posed at (ms).
    pub(crate) ms: f64,
    /// The height of the floor last found under the body (metres).
    pub(crate) floor: Option<f32>,
    /// Whether the body is a player's own character.
    pub(crate) player: bool,
    /// The character the body draws, whose stair steps the solvers carry
    /// it through (`Wearing::step`).
    pub(crate) id: sim::SimId,
}

/// One body's solvers between frames, in play or in a viewer, and the
/// turns of its loose bones from its last step.
pub(crate) struct Wearing {
    pub(crate) solver: Option<Solver>,
    pub(crate) cloth: Option<Cloth>,
    pub(crate) tress: Option<Tress>,
    /// The body model's number of nodes, which its solvers read. The
    /// tress also reads the head's after them.
    nodes: usize,
    /// The rest frames of the head model's root and nodes, for a body
    /// listed without them.
    head_rest: Vec<Frame>,
    bones: Vec<(usize, Frame)>,
    hoods: Vec<(usize, Frame)>,
    locals: Vec<Frame>,
    /// Each node's frame as the clips pose it, before the solvers.
    clip: Vec<Frame>,
    turns: Vec<(Entity, Frame)>,
    substeps: u32,
    reset: bool,
    wind: Vec3,
    gusts: Gusts,
}

impl Wearing {
    pub(crate) fn new(model: &Model) -> Wearing {
        Wearing {
            solver: model.solver.clone(),
            cloth: (model.sheet.as_ref())
                .map(|sheet| Cloth::new(sheet.pattern.clone(), fabric(), Settings::default())),
            tress: (model.hair.as_ref()).map(|hair| Tress::new(hair.tresses.clone())),
            nodes: model.nodes,
            head_rest: (model.hair.as_ref()).map_or(Vec::new(), |hair| hair.head_rest.clone()),
            bones: model.bones.clone(),
            hoods: model.hoods.clone(),
            locals: Vec::new(),
            clip: Vec::new(),
            turns: Vec::new(),
            substeps: 0,
            reset: false,
            wind: Vec3::ZERO,
            gusts: Gusts::default(),
        }
    }

    /// One step of `seconds` of game time. With `None`, the points go back
    /// to their target pose instead. `model` is the model's place in the
    /// world, `floor` the floor's height, and `risen` how far the body
    /// stepped up or down stairs since the last step (metres,
    /// `loose::Cloth::rise`). `nodes` are the body's node
    /// entities, and `local` reads one's animated transform.
    ///
    /// The clips still key the bones the solvers move. Nearly all of those
    /// keys only imitate physics, so the solvers read each moved bone at
    /// its rest frame under its animated parent, which is its target.
    pub(crate) fn step(
        &mut self,
        seconds: Option<f32>,
        (model, floor, risen): (Frame, Option<f32>, f32),
        nodes: &[Entity],
        local: impl Fn(Entity) -> Option<Frame>,
    ) {
        self.locals.clear();
        (self.locals).extend(
            nodes
                .iter()
                .map(|&node| local(node).unwrap_or(Frame::IDENTITY)),
        );
        let listed = self.locals.len().saturating_sub(self.nodes);
        self.locals.truncate(self.nodes + self.head_rest.len());
        (self.locals).extend(self.head_rest.iter().skip(listed).copied());
        self.clip.clone_from(&self.locals);
        at_rest(&self.bones, &mut self.locals);
        let turned = (self.hoods.iter())
            .filter_map(|&(node, rest)| {
                Some(rest.rotation.angle_between(self.clip.get(node)?.rotation))
            })
            .fold(0.0, f32::max)
            .to_degrees();
        let t = ((turned - KEYS_FAKE) / (finder::FLOURISH_TURN - KEYS_FAKE)).clamp(0.0, 1.0);
        let keyed = t * t * (3.0 - 2.0 * t);
        for &(node, rest) in &self.hoods {
            if let (Some(local), Some(clip)) = (self.locals.get_mut(node), self.clip.get(node)) {
                *local = Frame::new(
                    rest.translation.lerp(clip.translation, keyed),
                    rest.rotation.slerp(clip.rotation, keyed),
                );
            }
        }
        self.solve(seconds, (model, floor, risen));
        self.turns.clear();
        let locals = &self.locals;
        self.turns.extend(
            (self.bones.iter())
                .filter_map(|&(node, _)| Some((*nodes.get(node)?, *locals.get(node)?))),
        );
    }

    /// The area's wind at the body after `seconds` more of game time (metres
    /// per second, game space), eased in over `WIND_EASING`. The area's
    /// gusts change from one whole metre to the next, so a running body
    /// would otherwise meet a new gust about five times a second. With
    /// `None`, as after a reset, the body meets `wind` at once. Every solver
    /// of the body starts the step from the body's gusts, so they meet the
    /// same gusts at the same point.
    pub(crate) fn blow(&mut self, wind: Vec3, seconds: Option<f32>) {
        let eased = match seconds {
            Some(seconds) => self
                .wind
                .lerp(wind, 1.0 - (-seconds.max(0.0) / WIND_EASING).exp()),
            None => wind,
        };
        self.set_wind(eased);
        if let Some(solver) = &mut self.solver {
            solver.set_gusts(self.gusts);
        }
        if let Some(cloth) = &mut self.cloth {
            cloth.set_gusts(self.gusts);
        }
        if let Some(tress) = &mut self.tress {
            tress.set_gusts(self.gusts);
        }
        self.gusts.advance(eased, seconds.unwrap_or(0.0).max(0.0));
    }

    /// Each of the body model's nodes' frames in its parent's after the last
    /// step, without the head's.
    pub(crate) fn body_locals(&self) -> &[Frame] {
        &self.locals[..self.nodes.min(self.locals.len())]
    }

    /// The wind blowing through the world for the next steps (metres per
    /// second, game space), as `loose::Cloth::set_wind`.
    pub(crate) fn set_wind(&mut self, wind: Vec3) {
        self.wind = wind;
        if let Some(solver) = &mut self.solver {
            solver.set_wind(wind);
        }
        if let Some(cloth) = &mut self.cloth {
            cloth.set_wind(wind);
        }
        if let Some(tress) = &mut self.tress {
            tress.set_wind(wind);
        }
    }

    /// The puffs of air near the body for the next steps (game space), as
    /// `loose::Cloth::set_puffs`.
    pub(crate) fn set_puffs(&mut self, puffs: &[Puff]) {
        if let Some(solver) = &mut self.solver {
            solver.set_puffs(puffs);
        }
        if let Some(cloth) = &mut self.cloth {
            cloth.set_puffs(puffs);
        }
        if let Some(tress) = &mut self.tress {
            tress.set_puffs(puffs);
        }
    }

    /// Steps both solvers on `self.locals`.
    fn solve(&mut self, seconds: Option<f32>, (model, floor, risen): (Frame, Option<f32>, f32)) {
        self.substeps = 0;
        self.reset = false;
        if let Some(solver) = &mut self.solver {
            if seconds.is_none() {
                solver.reset();
            }
            solver.rise(risen);
            let body = &self.locals[..self.nodes.min(self.locals.len())];
            let step = solver.step(seconds.unwrap_or(0.0), model, body, floor);
            self.substeps = step.substeps;
            self.reset = step.reset;
            for &(node, turn) in step.turns {
                if let Some(local) = self.locals.get_mut(node) {
                    local.rotation = turn;
                }
            }
        }
        if let Some(cloth) = &mut self.cloth {
            if seconds.is_none() {
                cloth.reset();
            }
            cloth.rise(risen);
            let body = &self.locals[..self.nodes.min(self.locals.len())];
            let step = cloth.step(seconds.unwrap_or(0.0), model, body, floor);
            self.substeps = self.substeps.max(step.substeps);
            self.reset |= step.reset;
        }
        if let Some(tress) = &mut self.tress {
            if seconds.is_none() {
                tress.reset();
            }
            tress.rise(risen);
            let (substeps, reset) = tress.step(seconds.unwrap_or(0.0), model, &self.locals, floor);
            self.substeps = self.substeps.max(substeps);
            self.reset |= reset;
        }
    }

    /// One step as `step`, on `locals` already read, for the replay. The
    /// moved bones of `locals` take their solved frames.
    pub(crate) fn step_locals(
        &mut self,
        seconds: Option<f32>,
        ground: (Frame, Option<f32>, f32),
        locals: &mut Vec<Frame>,
    ) {
        std::mem::swap(&mut self.locals, locals);
        at_rest(&self.bones, &mut self.locals);
        self.solve(seconds, ground);
        std::mem::swap(&mut self.locals, locals);
    }

    /// The sheet's drawn vertices `weight` of the way from the clips' skin
    /// to the cloth, for a body that blends between them.
    pub(crate) fn blend_drawn(&mut self, model: Frame, weight: f32) {
        if let Some(cloth) = &mut self.cloth {
            cloth.blend_drawn(model, &self.clip[..self.nodes.min(self.clip.len())], weight);
        }
    }

    /// Each loose bone's entity and its new local frame: its solved turn, or
    /// its target when the strand solver does not turn it, and its rest
    /// frame when a sheet carries it.
    pub(crate) fn turns(&self) -> &[(Entity, Frame)] {
        &self.turns
    }

    pub(crate) fn points(&self) -> usize {
        self.solver.as_ref().map_or(0, Solver::len)
            + self.tress.as_ref().map_or(0, Tress::len)
            + self
                .cloth
                .as_ref()
                .map_or(0, |cloth| cloth.pattern().particles())
    }

    pub(crate) fn substeps(&self) -> u32 {
        self.substeps
    }

    pub(crate) fn reset(&self) -> bool {
        self.reset
    }

    pub(crate) fn rate(&self) -> f32 {
        (self.solver.as_ref().map(Solver::rate))
            .or(self.cloth.as_ref().map(Cloth::rate))
            .or(self.tress.as_ref().map(Tress::rate))
            .unwrap_or(FULL_RATE)
    }

    pub(crate) fn set_rate(&mut self, rate: f32) {
        if let Some(solver) = &mut self.solver {
            solver.set_rate(rate);
        }
        if let Some(cloth) = &mut self.cloth {
            cloth.set_rate(rate);
        }
        if let Some(tress) = &mut self.tress {
            tress.set_rate(rate);
        }
    }
}

/// Each bone the solver moves, of `bones`, set to its rest frame in
/// `locals`, each node's animated frame in its parent's. The clips still
/// key those bones, and nearly all of their keys only imitate physics.
pub(crate) fn at_rest(bones: &[(usize, Frame)], locals: &mut [Frame]) {
    for &(node, rest) in bones {
        if let Some(local) = locals.get_mut(node) {
            *local = rest;
        }
    }
}

/// A body's solver in play, with the frame and the game time (ms) it was
/// last solved at.
struct State {
    wearer: Wearer,
    wearing: Wearing,
    last: Option<(u64, f64)>,
    /// How much the solver's turns weigh against the clips', from 0 to 1.
    weight: f32,
    tier: Tier,
    /// The game time the body was last posed at (ms).
    posed: Option<f64>,
    /// Whether the solvers stepped it this frame.
    stepped: bool,
    /// Whether the solvers stepped it this frame without going back to
    /// the target pose.
    moved: bool,
    /// The puffs of air near the body this frame (`Blasts::near`).
    puffs: Vec<Puff>,
}

impl State {
    fn new(wearer: &Wearer) -> State {
        State {
            wearing: Wearing::new(&wearer.model),
            wearer: wearer.clone(),
            last: None,
            weight: 0.0,
            tier: Tier::Animated,
            posed: None,
            stepped: false,
            moved: false,
            puffs: Vec::new(),
        }
    }

    /// Moves the body to `tier` for the frame posed at `ms`, and its weight
    /// toward the tier's by the game time since it was last posed. Returns
    /// whether the solver steps it this frame.
    fn enter(&mut self, tier: Tier, ms: f64) -> bool {
        let seconds = self.posed.map_or(0.0, |was| ((ms - was) / 1000.0) as f32);
        self.posed = Some(ms);
        let wanted = if tier == Tier::Animated { 0.0 } else { 1.0 };
        let change = (seconds.max(0.0) / BLEND_SECONDS).min(1.0);
        self.weight += (wanted - self.weight).clamp(-change, change);
        self.tier = tier;
        let rate = if tier == Tier::Reduced {
            REDUCED_RATE
        } else {
            FULL_RATE
        };
        if self.wearing.rate() != rate {
            self.wearing.set_rate(rate);
        }
        tier != Tier::Animated || self.weight > 0.0
    }

    /// A step to the game time of `worn` in frame `frame`. The points go
    /// back to their target pose after a frame the body was not solved in,
    /// and on a cut.
    fn step(
        &mut self,
        worn: &Worn,
        (frame, cut): (u64, bool),
        (transforms, histories, (wind, blasts)): (
            &Query<&mut Transform>,
            &Histories,
            (&Wind, &Blasts),
        ),
    ) {
        let Ok(placed) = transforms.get(worn.root) else {
            return;
        };
        let was = (self.last)
            .filter(|&(last, _)| last + 1 == frame && !cut)
            .map(|(_, ms)| ms);
        let seconds = was.map(|ms| ((worn.ms - ms) / 1000.0) as f32);
        let risen = was.map_or(0.0, |ms| {
            crate::first_person::stepped(histories.of(worn.id), worn.id, (ms, worn.ms))
        });
        self.last = Some((frame, worn.ms));
        let model = Frame::new(placed.translation, placed.rotation);
        let ground = (model, worn.floor, risen);
        self.wearing
            .blow(area_wind(wind, model.translation), seconds);
        blasts.near(model.translation, worn.ms, &mut self.puffs);
        self.wearing.set_puffs(&self.puffs);
        self.wearing
            .step(seconds, ground, &self.wearer.nodes, |node| {
                let t = transforms.get(node).ok()?;
                Some(Frame::new(t.translation, t.rotation))
            });
        self.wearing.blend_drawn(model, self.weight);
        if let Some(traced) = traced() {
            self.write_trace(traced, worn, (frame, seconds), model);
        }
        if let Some(file) = recorded() {
            self.write_record(file, worn, (seconds, model, risen));
        }
    }

    /// The step's line of the record (`recorded`): the body's model, its
    /// root entity, the game time, the seconds stepped (`null` for a reset),
    /// the model's place, the floor, the wind, and each node's frame in its
    /// parent's after the step, seven numbers each (place, then turn). The bones the
    /// solvers move are there as they drew them, and the clip's own keys for
    /// them are not written. A replay therefore holds a hood at rest where
    /// its clip pulls it up or down.
    fn write_record(
        &self,
        file: &Mutex<std::fs::File>,
        worn: &Worn,
        (seconds, model, risen): (Option<f32>, Frame, f32),
    ) {
        use std::io::Write;
        let frame = |f: &Frame| {
            let (t, q) = (f.translation, f.rotation);
            [t.x, t.y, t.z, q.x, q.y, q.z, q.w]
        };
        let line = serde_json::json!({
            "model": self.wearer.model.name,
            "body": worn.root.to_bits(),
            "ms": worn.ms,
            "dt": seconds,
            "root": frame(&model),
            "floor": worn.floor,
            "risen": risen,
            "wind": self.wearing.wind.to_array(),
            "v2": true,
            "locals": self.wearing.body_locals().iter().flat_map(frame).collect::<Vec<f32>>(),
        });
        let mut file = file.lock().unwrap_or_else(|e| e.into_inner());
        let _ = writeln!(file, "{line}");
    }

    /// The frame's line of the trace, and the lines of its substeps when
    /// the game time is within the trace's span. The frame's line gives the
    /// body's root entity, the game time, the model's place and facing, and
    /// the pelvis's place and turn in the world.
    fn write_trace(
        &self,
        trace: &Trace,
        worn: &Worn,
        (frame, seconds): (u64, Option<f32>),
        model: Frame,
    ) {
        use std::io::Write;
        let mut file = trace.file.lock().unwrap_or_else(|e| e.into_inner());
        let pelvis = (self.wearing.solver.as_ref()).map_or(model, |solver| solver.view().anchor);
        let (axis, angle) = pelvis.rotation.to_axis_angle();
        let facing = model.rotation * Vec3::Y;
        let v = |p: Vec3| format!("[{:.4},{:.4},{:.4}]", p.x, p.y, p.z);
        let _ = writeln!(
            file,
            "{{\"body\":{},\"frame\":{frame},\"ms\":{:.2},\"dt\":{},\"substeps\":{},\"reset\":{},\"floor\":{},\"model\":{},\"yaw\":{:.2},\"root\":{},\"root_axis\":[{:.3},{:.3},{:.3}],\"root_angle\":{:.2}}}",
            worn.root.index(),
            worn.ms,
            seconds.map_or("null".into(), |s| format!("{s:.5}")),
            self.wearing.substeps,
            self.wearing.reset,
            worn.floor.map_or("null".into(), |f| format!("{f:.4}")),
            v(model.translation),
            facing.y.atan2(facing.x).to_degrees(),
            v(pelvis.translation),
            axis.x,
            axis.y,
            axis.z,
            angle.to_degrees()
        );
        if (trace.from..=trace.to).contains(&(worn.ms / 1000.0)) {
            for line in (self.wearing.solver.iter()).flat_map(|solver| solver.trace()) {
                let _ = writeln!(file, "{line}");
            }
        }
    }
}

/// The snapshots the cast drew the bodies from this frame, for each body's
/// stair steps (`first_person::stepped`). A joined guest draws its own
/// character from its own prediction, the others from the host's.
#[derive(Default)]
struct Histories {
    all: Vec<Arc<sim::Snapshot>>,
    own: Vec<Arc<sim::Snapshot>>,
    own_id: Option<sim::SimId>,
}

impl Histories {
    fn of(&self, id: sim::SimId) -> &[Arc<sim::Snapshot>] {
        match self.own_id == Some(id) {
            true => &self.own,
            false => &self.all,
        }
    }
}

/// The bodies the cast posed this frame, with what the solver did over
/// the run, for the dumps.
#[derive(Resource, Default)]
pub(crate) struct Solving {
    worn: Vec<Worn>,
    histories: Histories,
    cut: bool,
    seen: Option<Seen>,
    states: HashMap<Entity, State>,
    frame: u64,
    totals: Totals,
    /// The character whose posed time timed the blades' moves last frame
    /// (`Blasts::see_blades`). Another character's time can be ahead or
    /// behind, so a change of it starts the blades' history over.
    blade_clock: Option<sim::SimId>,
}

impl Solving {
    /// The bodies the cast posed this frame, the snapshots it drew them
    /// from (`own` for the own character's predicted body), whether a
    /// cutscene cut to another staged line, and the camera. `solve` steps
    /// them later in the frame.
    pub(crate) fn posed(
        &mut self,
        (worn, history, own): (
            Vec<Worn>,
            &[Arc<sim::Snapshot>],
            Option<&crate::cast::Own<'_>>,
        ),
        cut: bool,
        seen: Option<Seen>,
    ) {
        self.worn = worn;
        let histories = &mut self.histories;
        histories.all.clear();
        histories.all.extend_from_slice(history);
        histories.own.clear();
        histories.own_id = own.map(|own| own.id);
        if let Some(own) = own {
            histories.own.extend_from_slice(own.history);
        }
        self.cut = cut;
        self.seen = seen;
    }

    /// Each body with a cloth sheet that the solvers keep: its root, its
    /// skirt, its node entities, its cloth, whether the solvers stepped it
    /// this frame, and whether it moved without going back to its target
    /// pose.
    fn sheets(&self) -> impl Iterator<Item = (Entity, &Skirt, &[Entity], &Cloth, (bool, bool))> {
        self.states.iter().filter_map(|(&root, state)| {
            let skirt = state.wearer.model.sheet()?;
            let cloth = state.wearing.cloth.as_ref()?;
            let flags = (state.stepped, state.moved);
            Some((root, skirt, &*state.wearer.nodes, cloth, flags))
        })
    }

    fn hairdos(
        &self,
    ) -> impl Iterator<Item = (Entity, &comb::Hairdo, &[Entity], &Tress, (bool, bool))> {
        self.states.iter().filter_map(|(&root, state)| {
            let hairdo = state.wearer.model.hair.as_ref()?;
            let tress = state.wearing.tress.as_ref()?;
            let flags = (state.stepped, state.moved);
            Some((root, hairdo, &*state.wearer.nodes, tress, flags))
        })
    }

    /// The hairdo and the node entities of body `root`, when it has locks
    /// that the solvers keep.
    fn hairdo_of(&self, root: Entity) -> Option<(&comb::Hairdo, &[Entity])> {
        let state = self.states.get(&root)?;
        state.wearing.tress.as_ref()?;
        Some((state.wearer.model.hair.as_ref()?, &*state.wearer.nodes))
    }

    /// The skirt and the node entities of body `root`, when it has a cloth
    /// sheet that the solvers keep.
    fn sheet_of(&self, root: Entity) -> Option<(&Skirt, &[Entity])> {
        let state = self.states.get(&root)?;
        state.wearing.cloth.as_ref()?;
        Some((state.wearer.model.sheet()?, &*state.wearer.nodes))
    }
}

#[derive(Default)]
struct Totals {
    ms: f64,
    frames: u64,
    bodies: u64,
    points: u64,
    substeps: u64,
    resets: u64,
    reduced: u64,
    blending: u64,
    animated: u64,
}

/// How long a body takes to meet most of a change in the area's wind
/// (seconds, `Wearing::blow`).
const WIND_EASING: f32 = 0.4;

/// The area's wind on cloth, against the wind manager's own numbers. A
/// `WindPower` of 1 gives 0.25 to 0.7 of them on Dantooine's open ground,
/// which no robe shows. The games do not read them as metres a second
/// either: their sway takes 20 times them (`dangly`).
const CLOTH_WIND_GAIN: f32 = 5.0;

/// The area's wind that a body at `at` (game space) meets (metres a
/// second). `KJK_WIND_GAIN` replaces `CLOTH_WIND_GAIN`, a tuning aid.
pub(crate) fn area_wind(wind: &Wind, at: Vec3) -> Vec3 {
    static GAIN: OnceLock<f32> = OnceLock::new();
    let gain = *GAIN.get_or_init(|| {
        let set = std::env::var("KJK_WIND_GAIN").ok();
        let gain = (set.as_deref())
            .and_then(|gain| gain.parse::<f32>().ok())
            .filter(|gain| gain.is_finite() && *gain >= 0.0);
        if set.is_some() && gain.is_none() {
            warn!("KJK_WIND_GAIN must be a finite number of 0 or more");
        }
        gain.unwrap_or(CLOTH_WIND_GAIN)
    });
    wind.at(at, 1.0) * gain
}

/// Steps the solver of every body the cast posed this frame that its tier
/// moves (`tier`), and turns its loose bones by the body's weight. Bodies
/// are solved in parallel on the compute pool from `cast::PARALLEL_FROM`
/// of them. A body back on its clips is forgotten, and a body on its clips
/// gets no solver until its tier moves it. Its first step then starts
/// from its target pose.
pub(crate) fn solve(
    mut debug_view: ResMut<DebugView>,
    mut solving: ResMut<Solving>,
    mut transforms: Query<&mut Transform>,
    mut level: ResMut<ClothPhysics>,
    (mut facts, dump_due): (ResMut<DumpFacts>, Res<DumpDue>),
    (wind, mut blasts, blades): (Res<Wind>, ResMut<Blasts>, Res<DrawnBlades>),
) {
    let started = Instant::now();
    let solving = &mut *solving;
    solving.frame += 1;
    let (frame, cut) = (solving.frame, std::mem::take(&mut solving.cut));
    let worn = std::mem::take(&mut solving.worn);
    let seen = solving.seen.take();
    let clock = worn.iter().find(|one| !one.player).or(worn.first());
    match clock {
        Some(one) if solving.blade_clock == Some(one.id) => blasts.see_blades(&blades.0, one.ms),
        Some(one) => {
            blasts.forget_blades();
            blasts.see_blades(&blades.0, one.ms);
        }
        None => blasts.forget_blades(),
    }
    solving.blade_clock = clock.map(|one| one.id);
    if let Some(one) = worn.first()
        && let Some(&(_, scheduled)) = (scheduled_levels().iter())
            .rev()
            .find(|(at, _)| *at * 1000.0 <= one.ms)
        && level.set_if_neq(scheduled)
    {
        info!(
            "cloth physics {} at {:.2} s",
            scheduled.name(),
            one.ms / 1000.0
        );
    }
    let states = &mut solving.states;
    states.retain(|&root, _| transforms.contains(root));
    let mut index: HashMap<Entity, (&Worn, Tier)> = HashMap::with_capacity(worn.len());
    let mut animated = 0;
    for one in &worn {
        let Ok(placed) = transforms.get(one.root) else {
            continue;
        };
        let was = states
            .get(&one.root)
            .map_or(Tier::Animated, |state| state.tier);
        let tier = tier(*level, (one.player, placed.translation), seen.as_ref(), was);
        if tier == Tier::Animated && !states.contains_key(&one.root) {
            animated += 1;
            continue;
        }
        index.insert(one.root, (one, tier));
        let state = states
            .entry(one.root)
            .or_insert_with(|| State::new(&one.wearer));
        if !Arc::ptr_eq(&state.wearer.model, &one.wearer.model)
            || !Arc::ptr_eq(&state.wearer.nodes, &one.wearer.nodes)
        {
            *state = State::new(&one.wearer);
        }
    }
    for state in states.values_mut() {
        state.stepped = false;
        state.moved = false;
    }
    let mut jobs: Vec<(&Worn, &mut State)> = states
        .iter_mut()
        .filter_map(|(root, state)| {
            let &(one, tier) = index.get(root)?;
            if state.enter(tier, one.ms) {
                Some((one, state))
            } else {
                animated += 1;
                None
            }
        })
        .collect();
    let world = (&transforms, &solving.histories, (&*wind, &*blasts));
    match ComputeTaskPool::try_get().filter(|_| jobs.len() >= crate::cast::PARALLEL_FROM) {
        Some(pool) => {
            let size = jobs.len().div_ceil(pool.thread_num() * 4).max(1);
            pool.scope(|scope| {
                for chunk in jobs.chunks_mut(size) {
                    scope.spawn(async move {
                        for (one, state) in chunk {
                            state.step(one, (frame, cut), world);
                        }
                    });
                }
            });
        }
        None => {
            for (one, state) in &mut jobs {
                state.step(one, (frame, cut), world);
            }
        }
    }
    for (_, state) in &mut jobs {
        state.stepped = true;
        state.moved = !state.wearing.reset();
    }
    let totals = &mut solving.totals;
    for (_, state) in &jobs {
        totals.bodies += 1;
        totals.points += state.wearing.points() as u64;
        totals.substeps += u64::from(state.wearing.substeps());
        totals.resets += u64::from(state.wearing.reset());
        totals.reduced += u64::from(state.tier == Tier::Reduced);
        totals.blending += u64::from(state.weight < 1.0);
    }
    totals.animated += animated;
    if let Some((one, state)) = jobs.first().filter(|_| crate::loose_view::overlaid())
        && let Some(solver) = &state.wearing.solver
    {
        debug_view.view = Some(solver.view());
        debug_view.root = Some(one.root);
    }
    for (_, state) in jobs {
        let weight = state.weight;
        for &(entity, solved) in state.wearing.turns() {
            if let Ok(mut transform) = transforms.get_mut(entity) {
                transform.rotation = transform.rotation.slerp(solved.rotation, weight);
                transform.translation = transform.translation.lerp(solved.translation, weight);
            }
        }
    }
    states.retain(|_, state| state.tier != Tier::Animated || state.weight > 0.0);

    totals.ms += started.elapsed().as_secs_f64() * 1000.0;
    totals.frames += 1;
    if dump_due.0 {
        facts.0.insert(
            "loose".into(),
            serde_json::json!({
                "on": running(),
                "ms_sum": totals.ms,
                "frames": totals.frames,
                "bodies_sum": totals.bodies,
                "points_sum": totals.points,
                "substeps_sum": totals.substeps,
                "resets_sum": totals.resets,
                "reduced_sum": totals.reduced,
                "blending_sum": totals.blending,
                "animated_sum": totals.animated,
                "level": level.name(),
            }),
        );
    }
}

/// Every system that writes the transforms of a body's bones. The solver
/// reads the final pose after all of them.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct PosesBones;

/// Robes and capes in play.
pub(crate) struct LoosePartsPlugin;

impl Plugin for LoosePartsPlugin {
    fn build(&self, app: &mut App) {
        solve_in_this_run(wanted());
        tune();
        app.init_resource::<Solving>()
            .init_resource::<DebugView>()
            .init_resource::<drape::Draping>()
            .init_resource::<comb::Combing>()
            .init_resource::<ClothPhysics>()
            .add_systems(
                PostUpdate,
                (crate::loose_view::debug_overlay, drape::drape, comb::comb)
                    .after(bevy::transform::TransformSystems::Propagate),
            )
            .configure_sets(
                PostUpdate,
                (crate::play_view::Drawn, crate::own_fx::Drawn).in_set(PosesBones),
            )
            .add_systems(
                PostUpdate,
                solve
                    .after(PosesBones)
                    .before(bevy::transform::TransformSystems::Propagate),
            );
    }
}
