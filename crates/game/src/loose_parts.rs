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
//! - Every turned bone goes back to the pose its clips gave it before the
//!   cast poses the bodies again (`Turned`), on every frame, a body's
//!   frames out of the cast's posing included. A held bone, which no clip
//!   keys this frame, such as Kreia's hood, therefore starts each frame from
//!   the last clip that keyed it, never from the solver's own turn. A solver
//!   that read its own turn back as a clip's key would follow it further
//!   each time, until the hood hung over the face.
//! - A body's points go back to their target pose when it was not posed the
//!   frame before, when its model changes, when it moves more than 5 m in
//!   one frame (the solver's own test), and when a cutscene cuts to its
//!   next staged line.
//! - The area's wind (`wind`) blows on each body's cloth and strands, read
//!   once a frame at the body's place. Its air drag meets that moving air
//!   instead of still air, so an interior, whose wind is still, adds none.
//!
//! - A hilt that hangs from the belt lies on a remade skirt and on the floor.
//!   The skirt does not feel it, and the hilt turns outward about its loop
//!   after each step until it lies on the cloth of the same frame
//!   (`loose_wear::hilt::lift`, `Hanging`).
//!
//! `KJK_LOOSE=off` turns the solver off for the run. The clips then play
//! their keys on every loose bone.
//!
//! The options' Cloth physics (`ClothPhysics`) chooses which bodies the
//! solver moves. At Off, it moves none. At Low, it moves every player's
//! own character (never capped, even in co-op). At Medium, it moves every
//! player plus closest in-view NPCs up to `MAX_ACTIVE_MEDIUM` total bodies
//! (full rate within `FULL_WITHIN`, `REDUCED_RATE` out to `REDUCED_WITHIN`).
//! At High, it moves every player plus closest NPCs up to `MAX_ACTIVE_HIGH`
//! total bodies at the full rate. Demoted or out-of-range bodies stop
//! stepping immediately (never exceeding the active cap) and smoothly settle
//! from their last solved pose back to their clips over `BLEND_SECONDS`. Every
//! level changes in play, Off included, because a body on its clips draws its
//! model as the game's data has it.
//!
//! Each loader keeps the solvers it made once per model name
//! (`Wearables`), beside the models it read.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Instant;

use asset_odyssey::anim::AnimationIr;
use asset_odyssey::model::ModelIr;
use bevy::prelude::*;
use bevy::tasks::ComputeTaskPool;
use console::{DumpDue, DumpFacts};
use loose::drape::Prop;
use loose::{Frame, Puff, Tress};
use loose_wear::hilt::hang::Pose;
use loose_wear::hilt::lift::{Lift, Under};
pub(crate) use loose_wear::model::Model;
use loose_wear::model::{Trace, traced, tune};
pub(crate) use loose_wear::wearing::{FULL_RATE, Wearing};
use vfs::resolver::Resolver;

use self::sewn::Sewn;
use crate::blasts::Blasts;
use crate::loose_view::Loose;
use crate::scene::DrawnBlades;
use crate::weapons::HangingHilt;
use crate::wind::Wind;

mod comb;
mod drape;
#[cfg(feature = "probes")]
pub mod probes;
mod sewn;
pub use comb::Combing;
pub use drape::Draping;

pub(crate) fn wanted() -> bool {
    static WANTED: OnceLock<bool> = OnceLock::new();
    *WANTED.get_or_init(|| std::env::var("KJK_LOOSE").as_deref() != Ok("off"))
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
pub enum Tier {
    /// Stepped at the solver's full rate, 240 substeps a second while the
    /// body moves fast and fewer otherwise (`loose::Settings::rate`).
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

/// How long remade cloth goes along with a body that has just appeared (ms of
/// game time). The game sets a character down, turns it to where it has to
/// look and turns its twisted trunk back. A turn of 90 degrees takes 125 ms
/// and would throw a cape far to the side in the first pictures.
const GOES_ALONG_MS: f64 = 250.0;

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

/// The fewest bodies that are solved in parallel. One body's step takes
/// some tenths of a millisecond, which is far longer than waking a thread,
/// so two bodies already gain. The cast poses a character in much less, and
/// starts later (`cast::PARALLEL_FROM`).
const PARALLEL_FROM: usize = 2;

/// Global active-character cap for `loose_wear` cloth/hair simulation per
/// `ClothPhysics` tier, keeping 20-30 character cantina crowds within budget.
/// Players' own characters are NEVER capped (even in 64-seat co-op); overflow
/// NPC bodies stop stepping immediately and smoothly blend from their last
/// solved pose back to their clips over `BLEND_SECONDS`.
pub const MAX_ACTIVE_LOW: usize = 4;
pub const MAX_ACTIVE_MEDIUM: usize = 6;
pub const MAX_ACTIVE_HIGH: usize = 12;

/// Maximum simultaneously simulated `loose_wear` characters for `level`
/// (excluding any extra players beyond the cap, since players are never capped).
pub const fn max_active_cloth_bodies(level: ClothPhysics) -> usize {
    match level {
        ClothPhysics::Off => 0,
        ClothPhysics::Low => MAX_ACTIVE_LOW,
        ClothPhysics::Medium => MAX_ACTIVE_MEDIUM,
        ClothPhysics::High => MAX_ACTIVE_HIGH,
    }
}

/// One candidate body evaluated for the global `loose_wear` active-character cap.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CrowdCandidate {
    pub root: Entity,
    pub player: bool,
    pub distance: f32,
    pub was_active: bool,
    pub tier: Tier,
}

/// Applies the global active-character cap for `level` in place, demoting
/// overflow NPC bodies to `Tier::Animated` and returning the number demoted.
///
/// Priority order:
/// 1. Players' own characters are NEVER capped (exempt even if active players > cap).
/// 2. Higher simulation tier (`Full` before `Reduced`).
/// 3. Closer effective distance (`TIER_MARGIN` hysteresis bonus for bodies
///    already active last frame so equal-distance NPCs never thrash).
/// 4. Deterministic entity bit tie-break.
pub fn apply_crowd_cap(level: ClothPhysics, candidates: &mut [CrowdCandidate]) -> usize {
    let cap = max_active_cloth_bodies(level);
    let active_players = candidates
        .iter()
        .filter(|c| c.player && c.tier != Tier::Animated)
        .count();
    let npc_budget = cap.saturating_sub(active_players);
    let mut npc_indices: Vec<usize> = candidates
        .iter()
        .enumerate()
        .filter_map(|(idx, c)| (!c.player && c.tier != Tier::Animated).then_some(idx))
        .collect();
    if npc_indices.len() <= npc_budget {
        return 0;
    }
    npc_indices.sort_by(|&a, &b| {
        let ca = candidates[a];
        let cb = candidates[b];
        let da = (ca.distance - if ca.was_active { TIER_MARGIN } else { 0.0 }).max(0.0);
        let db = (cb.distance - if cb.was_active { TIER_MARGIN } else { 0.0 }).max(0.0);
        ca.tier
            .cmp(&cb.tier)
            .then_with(|| da.total_cmp(&db))
            .then_with(|| ca.root.to_bits().cmp(&cb.root.to_bits()))
    });
    let mut capped = 0;
    for &idx in &npc_indices[npc_budget..] {
        candidates[idx].tier = Tier::Animated;
        capped += 1;
    }
    capped
}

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

impl Seen {
    /// Whether the camera saw a body that stands at `at` (game space), with
    /// `margin` metres more around the body.
    fn shows(&self, at: Vec3, margin: f32) -> bool {
        self.sees.is_none_or(|sees| {
            let sphere = bevy::camera::primitives::Sphere {
                center: (crate::scene::game_to_bevy() * (at + Vec3::Z)).into(),
                radius: IN_VIEW_RADIUS + margin,
            };
            sees.intersects_sphere(&sphere, true)
        })
    }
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
            let in_view = seen.shows(at, kept(Tier::Reduced));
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

/// The animated skeleton that each solved body's solver read, a measuring
/// aid: `KJK_LOOSE_RECORD` (the file). Each step of each body writes one
/// frame of a binary record (`loose_wear::record`, `State::write_record`),
/// and `loose-replay` steps the solvers again on them without the game, the
/// same way every time.
fn recorded() -> Option<&'static Mutex<std::fs::File>> {
    static RECORDED: OnceLock<Option<Mutex<std::fs::File>>> = OnceLock::new();
    RECORDED
        .get_or_init(|| {
            use std::io::Write;
            let path = std::env::var("KJK_LOOSE_RECORD").ok()?;
            (std::fs::File::create(&path))
                .and_then(|mut file| file.write_all(loose_wear::record::MAGIC).map(|()| file))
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

/// The solvers a loader has made, by model name in lower case (`worn`), and
/// whether this loader builds solvers at all (`KJK_LOOSE=off` turns them off).
/// Keeping the switch on each loader avoids any startup race with
/// `LoosePartsPlugin::build` when `play::load` runs on a background thread.
pub(crate) struct Wearables {
    solving: bool,
    made: BTreeMap<String, Option<Arc<Model>>>,
}

impl Default for Wearables {
    fn default() -> Wearables {
        Wearables::in_play()
    }
}

impl Wearables {
    pub(crate) fn in_play() -> Wearables {
        Wearables {
            solving: wanted(),
            made: BTreeMap::new(),
        }
    }
}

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
    if !made.solving {
        static LOGGED: AtomicBool = AtomicBool::new(false);
        if !LOGGED.swap(true, Ordering::Relaxed) {
            info!("loose cloth solver is off for this loader; bodies stay on their clips");
        }
        return Ok(None);
    }
    let head = head.filter(|head| !head.eq_ignore_ascii_case("none"));
    let name = match head {
        Some(head) => format!("{} {}", ir.name, head).to_ascii_lowercase(),
        None => ir.name.to_ascii_lowercase(),
    };
    if let Some(model) = made.made.get(&name) {
        return Ok(model.clone());
    }
    let head = match head {
        Some(head) => crate::viewer::cached(cache, resolver, head)?,
        None => None,
    };
    let chain = crate::viewer::chain_clips(cache, resolver, ir)?;
    let clips: Vec<&AnimationIr> = chain.iter().collect();
    let model = Model::new(ir, head.as_ref(), &clips, Some(resolver.game)).map(Arc::new);
    made.made.insert(name, model.clone());
    Ok(model)
}

/// The options of a viewer that shows `ir`, with the clips of its
/// supermodel chain when `--sim` asks for the solver.
pub(crate) fn viewed(
    loose: Option<&Loose>,
    cache: &mut BTreeMap<String, Option<ModelIr>>,
    resolver: &Resolver,
    ir: &ModelIr,
) -> Result<Option<Loose>, String> {
    let sim = loose.is_some_and(|loose| loose.sim);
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
    /// The game time the other characters are posed at (ms). The main
    /// character is posed ahead of them, at `ms`. The air of another
    /// character's blast is timed by this one, so that it leaves the caster
    /// as the cast is drawn.
    pub(crate) shared_ms: f64,
    /// The weapons that the loose cloth of a remade outfit keeps off
    /// (`weapons::Wielded::weapon_capsules`).
    pub(crate) weapons: Vec<(Entity, [Vec3; 2], f32)>,
    /// The height of the floor last found under the body (metres).
    pub(crate) floor: Option<f32>,
    /// Whether the body is a player's own character.
    pub(crate) player: bool,
    /// The character the body draws, whose stair steps the solvers carry
    /// it through (`Wearing::step`).
    pub(crate) id: sim::SimId,
}

/// A body's solver in play, with the frame and the game time (ms) it was
/// last solved at.
struct State {
    wearer: Wearer,
    wearing: Wearing,
    last: Option<(u64, f64)>,
    /// The game time of the body's first step (ms).
    first: Option<f64>,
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
    /// The loose bones' clip poses under the solver's turns.
    turned: Turned,
    /// The hilts on the belt.
    hilts: Vec<Hanging>,
}

/// A hilt on the belt of a body with a remade skirt.
struct Hanging {
    own: HangingHilt,
    lift: Lift,
    /// How it lies on the skirt, once the skirt was moved.
    lies: Option<Pose>,
}

impl Hanging {
    /// The hilt as sleeves and capes keep off it.
    fn prop(&self, nodes: &[Entity]) -> Option<Prop> {
        let (top, bottom) = self.lies.unwrap_or(self.own.pose).ends(&self.own.shape);
        Some(Prop {
            node: nodes.iter().position(|own| *own == self.own.node)?,
            ends: [top, bottom].map(|p| self.own.rig.turn * p),
            radius: self.own.shape.radius,
        })
    }

    /// Lays the hilt on the skirt and on the floor after a step of `seconds`.
    fn lay(&mut self, under: Under, seconds: Option<f32>) {
        let hilt = (&self.own.shape, self.own.rig, self.own.side);
        self.lies = Some(self.lift.follow(hilt, self.own.pose, under, seconds));
    }

    /// Puts the model `weight` of the way from how it hangs to how it lies.
    fn show(&self, weight: f32, transforms: &mut Query<&mut Transform>) {
        let (Some(lies), hangs) = (self.lies.filter(|_| weight > 0.0), self.own.pose) else {
            return;
        };
        let pose = Pose::about(
            hangs.top.lerp(lies.top, weight),
            (hangs.along.lerp(lies.along, weight)).normalize_or(lies.along),
            hangs.out.lerp(lies.out, weight),
        );
        if let Ok(mut transform) = transforms.get_mut(self.own.root) {
            *transform = crate::hilt_stow::placed(&pose, &self.own.shape, self.own.rig);
        }
    }
}

/// A body's loose bones as the clips posed them, under the solver's turns.
/// While a solved turn is on a bone, `clips` holds the bone's pose from the
/// clips, and `undo` puts it back before the cast poses the bodies again.
/// A held bone (`cast::held_nodes`) that no clip keys this frame then starts
/// from the last clip's key, not from the solver's last turn.
#[derive(Default)]
struct Turned {
    /// Each turned bone and its pose from the clips.
    clips: Vec<(Entity, Vec3, Quat)>,
    /// Each turned bone and its solved pose, as `undo` took it off this
    /// frame.
    solved: Vec<(Entity, Vec3, Quat)>,
}

impl Turned {
    /// Puts every turned bone back on its pose from the clips, and keeps its
    /// solved pose for `keep`.
    fn undo(&mut self, transforms: &mut Query<&mut Transform>) {
        self.solved.clear();
        for &(entity, translation, rotation) in &self.clips {
            if let Ok(mut transform) = transforms.get_mut(entity) {
                (self.solved).push((entity, transform.translation, transform.rotation));
                transform.translation = translation;
                transform.rotation = rotation;
            }
        }
    }

    /// Turns each bone of `turns` `weight` of the way from its pose from the
    /// clips to its solved pose. Its pose from the clips is kept for `undo`.
    fn turn(
        &mut self,
        turns: impl Iterator<Item = (Entity, Frame)>,
        weight: f32,
        transforms: &mut Query<&mut Transform>,
    ) {
        self.clips.clear();
        self.solved.clear();
        for (entity, solved) in turns {
            if let Ok(mut transform) = transforms.get_mut(entity) {
                (self.clips).push((entity, transform.translation, transform.rotation));
                transform.rotation = transform.rotation.slerp(solved.rotation, weight);
                transform.translation = transform.translation.lerp(solved.translation, weight);
            }
        }
    }

    /// Blends from the current clip pose toward the last solved pose by `weight`
    /// without stepping the solver (used when a capped or out-of-range body
    /// smoothly settles back onto its clips).
    fn blend_keep(&mut self, weight: f32, transforms: &mut Query<&mut Transform>) {
        if weight <= 0.0 {
            self.clips.clear();
            self.solved.clear();
            return;
        }
        let mut next_clips = Vec::with_capacity(self.solved.len());
        for &(entity, solved_t, solved_r) in &self.solved {
            if let Ok(mut transform) = transforms.get_mut(entity) {
                next_clips.push((entity, transform.translation, transform.rotation));
                transform.translation = transform.translation.lerp(solved_t, weight);
                transform.rotation = transform.rotation.slerp(solved_r, weight);
            }
        }
        self.clips = next_clips;
    }

    /// Puts back the solved poses `undo` took off this frame, for a body the
    /// solver did not step: a ragdoll lying still, or a body out of the
    /// cast's posing. Its robe keeps its shape instead of snapping to the
    /// clips. The poses from the clips stay for the next frame's `undo`.
    fn keep(&mut self, transforms: &mut Query<&mut Transform>) {
        for (entity, translation, rotation) in self.solved.drain(..) {
            if let Ok(mut transform) = transforms.get_mut(entity) {
                transform.translation = translation;
                transform.rotation = rotation;
            }
        }
    }
}

impl State {
    fn new(wearer: &Wearer) -> State {
        State {
            wearing: Wearing::new(&wearer.model),
            wearer: wearer.clone(),
            last: None,
            first: None,
            weight: 0.0,
            tier: Tier::Animated,
            posed: None,
            stepped: false,
            moved: false,
            puffs: Vec::new(),
            turned: Turned::default(),
            hilts: Vec::new(),
        }
    }

    /// Takes the hilts that hang from the belt in this frame. One that hung
    /// there before goes on from where it lay.
    fn hang(&mut self, hilts: impl Iterator<Item = HangingHilt>) {
        let mut before = std::mem::take(&mut self.hilts);
        self.hilts.extend(hilts.map(|own| {
            let was = before.iter().position(|was| was.own.root == own.root);
            let (lift, lies) = match was.map(|at| before.swap_remove(at)) {
                Some(was) => (was.lift, was.lies),
                None => (Lift::default(), None),
            };
            Hanging { own, lift, lies }
        }));
    }

    /// Whether the body's solver is kept: it is moved, or it still blends
    /// back to its clips.
    fn kept(&self) -> bool {
        self.tier != Tier::Animated || self.weight > 0.0
    }

    /// Moves the body to `tier` for the frame posed at `ms`, and its weight
    /// toward the tier's by the game time since it was last posed. Returns
    /// whether the solver actively steps this frame (`tier != Tier::Animated`).
    /// Demoted bodies (`Tier::Animated`) do NOT step; they smoothly settle from
    /// their last solved pose via `Turned::blend_keep`, so active job count
    /// never exceeds the crowd cap!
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
        self.tier != Tier::Animated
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
        blasts.near(
            (worn.id, model.translation),
            (worn.ms, worn.shared_ms),
            &mut self.puffs,
        );
        self.wearing.set_puffs(&self.puffs);
        if self.wearer.model.garments.is_some() {
            let nodes = &self.wearer.nodes;
            let props: Vec<Prop> = (worn.weapons.iter())
                .filter_map(|&(node, ends, radius)| {
                    let node = nodes.iter().position(|own| *own == node)?;
                    Some(Prop { node, ends, radius })
                })
                .collect();
            let belt: Vec<Prop> = (self.hilts.iter())
                .filter_map(|hilt| hilt.prop(nodes))
                .collect();
            self.wearing.set_weapons(&props, &belt);
        }
        self.wearing.set_weight(self.weight);
        if worn.ms - *self.first.get_or_insert(worn.ms) <= GOES_ALONG_MS {
            self.wearing.go_along();
        }
        self.wearing
            .step(seconds, ground, &self.wearer.nodes, |node| {
                let t = transforms.get(node).ok()?;
                Some(Frame::new(t.translation, t.rotation))
            });
        self.wearing.blend_drawn(model, self.weight);
        if let Some(garments) = &self.wearer.model.garments {
            let under = Under {
                garments,
                wearing: &self.wearing,
                model,
                floor: worn.floor,
            };
            let gone = seconds.filter(|_| !self.wearing.reset());
            self.hilts.iter_mut().for_each(|hilt| hilt.lay(under, gone));
        }
        if let Some(traced) = traced() {
            self.write_trace(traced, worn, (frame, seconds), model);
        }
        if let Some(file) = recorded() {
            self.write_record(file, worn, (seconds, model, risen));
        }
    }

    /// The step's frame of the record (`recorded`): the body's model, its
    /// root entity, the game time, the seconds stepped (none for a reset),
    /// the model's place, the floor, the wind, and each node's frame in its
    /// parent's after the step, with the head model's after the body's when
    /// its hair is on them. The bones the solvers move are there as
    /// they drew them, and the clip's own keys for them are not written. A
    /// replay therefore holds a hood at rest where its clip pulls it up or
    /// down.
    fn write_record(
        &self,
        file: &Mutex<std::fs::File>,
        worn: &Worn,
        (seconds, model, risen): (Option<f32>, Frame, f32),
    ) {
        let frame = |f: &Frame| {
            let (t, q) = (f.translation, f.rotation);
            [t.x, t.y, t.z, q.x, q.y, q.z, q.w]
        };
        let step = loose_wear::record::Step {
            model: self.wearer.model.name.clone(),
            body: Some(worn.root.to_bits()),
            ms: worn.ms,
            dt: seconds,
            floor: worn.floor,
            risen,
            wind: Some(self.wearing.wind().to_array()),
            v2: true,
            root: frame(&model),
            locals: match &self.wearer.model.head {
                Some(_) => self.wearing.locals().iter().flat_map(frame).collect(),
                None => self.wearing.body_locals().iter().flat_map(frame).collect(),
            },
            puffs: self.puffs.clone(),
            head: self.wearer.model.head.clone(),
        };
        static FAILED: AtomicBool = AtomicBool::new(false);
        let mut file = file.lock().unwrap_or_else(|e| e.into_inner());
        if let Err(why) = loose_wear::record::write(&mut *file, &step)
            && !FAILED.swap(true, Ordering::Relaxed)
        {
            warn!("the robe record stops being written: {why}");
        }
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
            self.wearing.substeps(),
            self.wearing.reset(),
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
pub struct Solving {
    worn: Vec<Worn>,
    /// The hilts on the belts, each with the root entity of its body.
    hanging: Vec<(Entity, HangingHilt)>,
    histories: Histories,
    cut: bool,
    seen: Option<Seen>,
    states: HashMap<Entity, State>,
    /// All known skirt wearers by body root (including capped/Off/Low NPCs), so
    /// waist dismemberment can build `open_verts` from the model's skirt mask
    /// even when no live GPU drape is active.
    skirt_wearers: HashMap<Entity, Wearer>,
    /// The bodies in view whose remade clothes the bones alone carried in the
    /// last frame, because no solver stepped them (`Tier::Animated`).
    stiff: HashSet<Entity>,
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

    /// The hilts that hang from the belts in this frame, each with the root
    /// entity of its body, as `Wielded::hang_hilts` placed them.
    pub(crate) fn hang(&mut self, hanging: Vec<(Entity, HangingHilt)>) {
        self.hanging = hanging;
    }

    /// Stops the cloth/strand solver for a severed body so its robe freezes
    /// in its cut-frame billowed shape and never re-drapes over sliced meshes.
    /// Returns a per-vertex open-cloth mask for a skinned skirt mesh under
    /// `mesh_parent` on `body_root`, even when the body is capped or cloth
    /// physics is off and no live GPU drape is attached.
    pub fn skirt_open_mask(
        &self,
        body_root: Entity,
        mesh_parent: Entity,
        vertex_count: usize,
    ) -> Option<Vec<bool>> {
        let wearer = self.skirt_wearers.get(&body_root)?;
        let sheet = sewn::sheets(&wearer.model).find(|sheet| {
            sheet.count == vertex_count
                && wearer.nodes.get(sheet.node).copied() == Some(mesh_parent)
                && !sheet.points.is_empty()
        })?;
        let mut mask = vec![false; vertex_count];
        for &v in sheet.points {
            if let Some(slot) = mask.get_mut(v as usize) {
                *slot = true;
            }
        }
        Some(mask)
    }

    pub fn freeze_severed(&mut self, root: Entity) {
        self.states.remove(&root);
        self.worn.retain(|w| w.root != root);
    }

    /// Each body with cloth that the solvers keep: its root, its cloth, its
    /// node entities, whether the solvers stepped it this frame, and whether
    /// it moved without going back to its target pose.
    fn sheets(&self) -> impl Iterator<Item = (Entity, Sewn<'_>, &[Entity], (bool, bool))> {
        self.states.iter().filter_map(|(&root, state)| {
            let sewn = Sewn::of(&state.wearer.model, &state.wearing)?;
            let flags = (state.stepped, state.moved);
            Some((root, sewn, &*state.wearer.nodes, flags))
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

    /// The cloth and the node entities of body `root`, when it has cloth that
    /// the solvers keep.
    fn sheet_of(&self, root: Entity) -> Option<(Sewn<'_>, &[Entity])> {
        let state = self.states.get(&root)?;
        let sewn = Sewn::of(&state.wearer.model, &state.wearing)?;
        Some((sewn, &*state.wearer.nodes))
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
    capped: u64,
}

/// The area's wind on cloth, against the wind manager's own numbers. A
/// `WindPower` of 1 gives 0.25 to 0.7 of them on Dantooine's open ground,
/// which no robe shows. The games do not read them as metres a second
/// either: their sway takes 20 times them (`dangly`).
const CLOTH_WIND_GAIN: f32 = 5.0;

/// The area's wind that a body at `at` (game space) meets (metres a
/// second). `KJK_WIND_GAIN` replaces `CLOTH_WIND_GAIN`, a tuning aid.
pub fn area_wind(wind: &Wind, at: Vec3) -> Vec3 {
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

/// Puts every loose bone the solver turned back on its pose from the clips
/// before the cast poses the bodies (`Turned::undo`), as `figure.head.undo`
/// does for the head's look.
fn undo_turns(mut solving: ResMut<Solving>, mut transforms: Query<&mut Transform>) {
    for state in solving.states.values_mut() {
        state.turned.undo(&mut transforms);
    }
}

/// Steps the solver of every body the cast posed this frame that its tier
/// moves (`tier`), and turns its loose bones by the body's weight. Bodies
/// are solved in parallel on the compute pool from `PARALLEL_FROM` of
/// them. A body back on its clips is forgotten, and a body on its clips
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
    let hanging = std::mem::take(&mut solving.hanging);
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
    let skirt_wearers = &mut solving.skirt_wearers;
    let stiff = &mut solving.stiff;
    states.retain(|&root, _| transforms.contains(root));
    skirt_wearers.retain(|&root, _| transforms.contains(root));
    let mut candidates: Vec<(usize, CrowdCandidate)> = Vec::with_capacity(worn.len());
    for (wi, one) in worn.iter().enumerate() {
        if one.wearer.model.sheet().is_some() || one.wearer.model.garments.is_some() {
            skirt_wearers.insert(one.root, one.wearer.clone());
        }
        let Ok(placed) = transforms.get(one.root) else {
            continue;
        };
        let was = states
            .get(&one.root)
            .map_or(Tier::Animated, |state| state.tier);
        let t = tier(*level, (one.player, placed.translation), seen.as_ref(), was);
        let distance = seen
            .as_ref()
            .map_or(0.0, |s| placed.translation.distance(s.eye));
        candidates.push((
            wi,
            CrowdCandidate {
                root: one.root,
                player: one.player,
                distance,
                was_active: was != Tier::Animated,
                tier: t,
            },
        ));
    }
    let mut flat: Vec<CrowdCandidate> = candidates.iter().map(|&(_, c)| c).collect();
    let capped = apply_crowd_cap(*level, &mut flat);
    let mut index: HashMap<Entity, (&Worn, Tier)> = HashMap::with_capacity(flat.len());
    let mut animated = 0;
    for ((wi, _), cand) in candidates.iter().zip(flat.iter()) {
        let one = &worn[*wi];
        let tier = cand.tier;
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
        // The clips pose a KOTOR robe as if it hung, so it can blend from
        // them. Remade clothes have only the shape that they were sewn in, and
        // nobody may see that shape fall down when a body appears.
        let remade = one.wearer.model.garments.is_some();
        let starts = state.tier == Tier::Animated && tier != Tier::Animated;
        if remade && starts && (cut || !stiff.contains(&one.root)) {
            state.weight = 1.0;
        }
    }
    stiff.clear();
    for ((wi, _), cand) in candidates.iter().zip(flat.iter()) {
        let one = &worn[*wi];
        let shown = || {
            let at = transforms.get(one.root).map(|placed| placed.translation);
            (seen.as_ref()).is_none_or(|seen| at.is_ok_and(|at| seen.shows(at, 0.0)))
        };
        if cand.tier == Tier::Animated && one.wearer.model.garments.is_some() && shown() {
            stiff.insert(one.root);
        }
    }
    for (root, state) in states.iter_mut() {
        state.stepped = false;
        state.moved = false;
        let own = hanging.iter().filter(|(body, _)| body == root);
        state.hang(own.map(|(_, hilt)| *hilt));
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
    match ComputeTaskPool::try_get().filter(|_| jobs.len() >= PARALLEL_FROM) {
        Some(pool) => {
            jobs.sort_unstable_by_key(|(_, state)| {
                (state.tier, std::cmp::Reverse(state.wearing.points()))
            });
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
    totals.capped += capped as u64;
    if let Some((one, state)) = jobs.first().filter(|_| crate::loose_view::overlaid())
        && let Some(solver) = &state.wearing.solver
    {
        debug_view.view = Some(solver.view());
        debug_view.root = Some(one.root);
    }
    for (_, state) in jobs {
        let nodes = &state.wearer.nodes;
        let turns = (state.wearing.turns().iter())
            .filter_map(|&(node, solved)| Some((*nodes.get(node)?, solved)));
        (state.turned).turn(turns, state.weight, &mut transforms);
    }
    // A body the solver did not step either blends smoothly from its last
    // solved pose back to its clips (`Tier::Animated` while `weight > 0`), or
    // keeps its last solved shape (e.g. ragdoll lying still / unposed). A body
    // whose solver is dropped stays on its clips.
    states.retain(|_, state| {
        let kept = state.kept();
        if kept && !state.stepped {
            if state.tier == Tier::Animated {
                state.turned.blend_keep(state.weight, &mut transforms);
            } else {
                state.turned.keep(&mut transforms);
            }
        }
        for hilt in state.hilts.iter().filter(|_| kept) {
            hilt.show(state.weight, &mut transforms);
        }
        kept
    });

    totals.ms += started.elapsed().as_secs_f64() * 1000.0;
    totals.frames += 1;
    if dump_due.0 {
        facts.0.insert(
            "loose".into(),
            serde_json::json!({
                "on": wanted(),
                "ms_sum": totals.ms,
                "frames": totals.frames,
                "bodies_sum": totals.bodies,
                "points_sum": totals.points,
                "substeps_sum": totals.substeps,
                "resets_sum": totals.resets,
                "reduced_sum": totals.reduced,
                "blending_sum": totals.blending,
                "animated_sum": totals.animated,
                "capped_sum": totals.capped,
                "cap": max_active_cloth_bodies(*level),
                "level": level.name(),
            }),
        );
    }
}

/// Every system that writes the transforms of a body's bones. The solver
/// reads the final pose after all of them.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct PosesBones;

/// Cloth draping and hair combing after transform propagation.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct Draped;

/// Robes and capes in play.
pub(crate) struct LoosePartsPlugin;

pub(crate) fn uninstall(world: &mut World) {
    if let Some(mut r) = world.get_resource_mut::<Solving>() {
        *r = Solving::default();
    }
    if let Some(mut r) = world.get_resource_mut::<DebugView>() {
        *r = DebugView::default();
    }
    if let Some(mut r) = world.get_resource_mut::<drape::Draping>() {
        *r = drape::Draping::default();
    }
    if let Some(mut r) = world.get_resource_mut::<comb::Combing>() {
        *r = comb::Combing::default();
    }
}

impl Plugin for LoosePartsPlugin {
    fn build(&self, app: &mut App) {
        tune();
        app.init_resource::<Solving>()
            .init_resource::<DebugView>()
            .init_resource::<drape::Draping>()
            .init_resource::<comb::Combing>()
            .init_resource::<ClothPhysics>()
            .add_systems(
                PostUpdate,
                (drape::drape, comb::comb)
                    .in_set(Draped)
                    .after(bevy::transform::TransformSystems::Propagate),
            )
            .configure_sets(
                PostUpdate,
                (crate::play_view::Drawn, crate::scene::OwnFxDrawn).in_set(PosesBones),
            )
            .add_systems(
                PostUpdate,
                (
                    undo_turns.before(PosesBones),
                    solve
                        .after(PosesBones)
                        .before(bevy::transform::TransformSystems::Propagate),
                ),
            );
    }
}
