//! View-side 8-way directional locomotion blender driven by clean-room glTF
//! 2.0 humanoid clips (`gltf_anim`).
//!
//! When `KJK_LOCO_PACK` points to a `.glb` / `.gltf` file, a folder of clips,
//! or `clean_room` (the built-in procedural glTF 2.0 reference pack), this
//! module replaces KOTOR's turn-to-travel `gait` with an *ARC Raiders*-style
//! view-facing directional locomotion blendspace:
//! - Characters stay oriented toward their aim/view heading while strafing,
//!   moving diagonally, or backpedaling.
//! - Walk and run clips share a single distance-driven normalized stride phase
//!   (`0..1`) so blending neighboring directions or speeds stays foot-strike
//!   phase-locked.
//! - Optional `start_f` and `stop_f` transition clips fire smoothly on
//!   rest-to-run and run-to-rest transitions.
//! - Yields cleanly to combat attacks, Force moves, jumps, rolls, cutscenes,
//!   and conversations; composes underneath `foot_plant`, `head_look`, and
//!   `loco_weight`.
//!
//! View only: the sim's movement, skeleton and blade traces are untouched.

use std::collections::BTreeMap;
use std::f32::consts::{PI, TAU};
use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock};

use asset_odyssey::anim::AnimationIr;
use asset_odyssey::model::ModelIr;
use bevy::prelude::{Entity, Quat, Transform, Vec3};
use serde_json::{Value, json};
use sim::motion::Anim;

use crate::gltf_anim::{
    ClipMotion, GltfDocument, RetargetOptions, measure_clip_motion, retarget_clip,
};
use crate::scene::Animator;
use crate::transforms::Transforms;

/// Direction slots in counter-clockwise order from forward (+0°):
/// F, FL, L, BL, B, BR, R, FR.
pub const DIR_COUNT: usize = 8;
const DIR_ANGLES_RAD: [f32; DIR_COUNT] = [
    0.0,
    std::f32::consts::FRAC_PI_4,
    std::f32::consts::FRAC_PI_2,
    3.0 * std::f32::consts::FRAC_PI_4,
    PI,
    -3.0 * std::f32::consts::FRAC_PI_4,
    -std::f32::consts::FRAC_PI_2,
    -std::f32::consts::FRAC_PI_4,
];

/// Time constant (seconds) easing overall directional locomotion weight in/out.
const EASE_S: f32 = 0.18;
/// Speed thresholds (m/s) for idle -> walk -> run blending.
const MOVE_SPEED_MPS: f32 = 0.25;
const WALK_SPEED_MPS: f32 = 2.1;
const RUN_SPEED_MPS: f32 = 4.2;
/// Minimum measured stance speed (m/s) for a clip to occupy a `Run` slot;
/// slower clips are automatically demoted to `Walk` so slow walk animations
/// never skate at sprint speed.
const MIN_RUN_CLIP_MPS: f32 = 1.5;
/// Above this ground speed (m/s), backpedaling without a dedicated high-speed
/// `run_b` clip yields cleanly to JA's native high-speed `BOTH_RUNBACK1`
/// (with hysteresis on both speed and angle so stairs/ramps never oscillate).
const BACKPEDAL_YIELD_ENTER_MPS: f32 = 2.25;
const BACKPEDAL_YIELD_EXIT_MPS: f32 = 1.95;
const BACKPEDAL_YIELD_ENTER_RAD: f32 = 115.0 * PI / 180.0;
const BACKPEDAL_YIELD_EXIT_RAD: f32 = 102.0 * PI / 180.0;
/// Maximum UE5-style lower-body orientation warp angle (radians) toward travel
/// when the run blendspace lacks a dedicated lateral clip. Capped at 64° with
/// 70% chest counter-rotation (~45° total waist/rib twist) so KOTOR's two-bone
/// spine never pinches the belt/jacket hem or flares the trailing arm while
/// keeping `FootLock` well within its horizontal reach envelope.
const MAX_WARP_RAD: f32 = 64.0 * PI / 180.0;
/// Stride distances (metres per full 2-step cycle) fallback when a clip's
/// stance motion cannot be measured cleanly.
const WALK_STRIDE_FWD_M: f32 = 1.65;
const WALK_STRIDE_SIDE_M: f32 = 1.35;
const WALK_STRIDE_BACK_M: f32 = 1.25;
const RUN_STRIDE_FWD_M: f32 = 3.05;
const RUN_STRIDE_SIDE_M: f32 = 2.30;
const RUN_STRIDE_BACK_M: f32 = 2.00;
/// Direction-aware cadence ceilings (full 2-step cycles per second) so faster
/// game movement relies on realistic athletic stride length rather than frantic
/// pogo-hop foot speed. Walk ceilings stay calm and unhurried.
const MAX_CPS_FWD: f32 = 1.62;
const MAX_CPS_SIDE: f32 = 1.48;
const MAX_CPS_BACK: f32 = 1.40;
const MAX_CPS_WALK_FWD: f32 = 0.90;
const MAX_CPS_WALK_SIDE: f32 = 0.88;
const MAX_CPS_WALK_BACK: f32 = 0.86;
/// Maximum facing catch-up rate (degrees/s) while moving.
const TURN_DEG_S: f32 = 720.0;
/// Idle turn-in-place deadzone (degrees): inside this angle from the planted
/// feet, root yaw stays 100% frozen while the head and upper chest track the
/// cursor; crossing this angle triggers an explicit pivot step.
const TURN_IN_PLACE_DEADZONE_DEG: f32 = 45.0;
const TURN_STEP_DURATION_S: f32 = 0.42;
const TURN_STEP_FAST_DURATION_S: f32 = 0.30;
/// Foot-lock contact pinning thresholds (metres): tuned so low-clearance walks
/// (~3.5–5 cm swing lift) unlock cleanly in mid-air rather than dragging a pin
/// into the next touchdown.
const PIN_LOCK_SOLE_M: f32 = 0.018;
const PIN_UNLOCK_SOLE_M: f32 = 0.032;
const PIN_MAX_DRIFT_M: f32 = 0.50;
const PIN_MAX_PULL_M: f32 = 0.42;
const PIN_KNEE_HANG_M: f32 = 0.02;

/// Raw source glTF pack loaded once per run from `KJK_LOCO_PACK`.
pub struct LocoPack {
    pub label: String,
    pub sources: Vec<(GltfDocument, Vec<(String, usize)>)>,
    cache: Mutex<BTreeMap<String, Arc<DirClips>>>,
}

/// Global pack loaded once from `KJK_LOCO_PACK` (if configured).
pub fn configured_pack() -> Option<&'static Arc<LocoPack>> {
    static PACK: OnceLock<Option<Arc<LocoPack>>> = OnceLock::new();
    PACK.get_or_init(|| {
        let raw = std::env::var("KJK_LOCO_PACK").ok()?;
        let trimmed = raw.trim();
        if trimmed.is_empty()
            || matches!(
                trimmed.to_ascii_lowercase().as_str(),
                "off" | "0" | "no" | "false"
            )
        {
            return None;
        }
        match LocoPack::load(trimmed) {
            Ok(pack) => {
                bevy::log::info!(
                    target: "dir_loco",
                    "loaded directional locomotion pack '{}' ({} clip entries)",
                    pack.label,
                    pack.clip_count()
                );
                Some(Arc::new(pack))
            }
            Err(err) => {
                bevy::log::warn!(target: "dir_loco", "KJK_LOCO_PACK='{}' failed: {err}", trimmed);
                None
            }
        }
    })
    .as_ref()
}

impl LocoPack {
    /// Loads a pack from `"clean_room"`, a `.glb`/`.gltf` file, or a directory
    /// of `.glb`/`.gltf` files.
    pub fn load(spec: &str) -> Result<LocoPack, String> {
        if spec.eq_ignore_ascii_case("clean_room") || spec.eq_ignore_ascii_case("builtin") {
            // Round-trip through real binary GLB serialization so the exact
            // production GLB parser is exercised.
            let bytes = crate::gltf_anim::write_glb(&crate::gltf_anim::clean_room_loco_pack());
            let doc = GltfDocument::from_bytes(&bytes, None)?;
            let entries = doc
                .clips
                .iter()
                .enumerate()
                .map(|(i, c)| (c.name.to_ascii_lowercase(), i))
                .collect();
            return Ok(LocoPack {
                label: "clean_room".into(),
                sources: vec![(doc, entries)],
                cache: Mutex::new(BTreeMap::new()),
            });
        }
        Self::from_path(Path::new(spec))
    }

    pub fn from_path(path: &Path) -> Result<LocoPack, String> {
        let mut sources = Vec::new();
        if path.is_dir() {
            let mut files: Vec<_> = std::fs::read_dir(path)
                .map_err(|e| format!("{}: {e}", path.display()))?
                .filter_map(Result::ok)
                .map(|e| e.path())
                .filter(|p| {
                    p.extension().and_then(|e| e.to_str()).is_some_and(|ext| {
                        ext.eq_ignore_ascii_case("glb") || ext.eq_ignore_ascii_case("gltf")
                    })
                })
                .collect();
            files.sort();
            for file in files {
                let doc = GltfDocument::from_path(&file)?;
                let stem = file
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("clip")
                    .to_ascii_lowercase();
                let entries =
                    if doc.clips.len() == 1 && classify_clip_slot(&doc.clips[0].name).is_none() {
                        vec![(stem, 0)]
                    } else {
                        doc.clips
                            .iter()
                            .enumerate()
                            .map(|(i, c)| (c.name.to_ascii_lowercase(), i))
                            .collect()
                    };
                if !entries.is_empty() {
                    sources.push((doc, entries));
                }
            }
        } else {
            let doc = GltfDocument::from_path(path)?;
            let entries = doc
                .clips
                .iter()
                .enumerate()
                .map(|(i, c)| (c.name.to_ascii_lowercase(), i))
                .collect();
            sources.push((doc, entries));
        }
        if sources.is_empty() {
            return Err(format!("{}: no glTF animation clips found", path.display()));
        }
        Ok(LocoPack {
            label: path.display().to_string(),
            sources,
            cache: Mutex::new(BTreeMap::new()),
        })
    }

    pub fn clip_count(&self) -> usize {
        self.sources.iter().map(|(_, e)| e.len()).sum()
    }

    /// Retargets every recognized locomotion slot onto KOTOR `model`, caching
    /// per distinct model name so multiple bodies share the retargeted clips.
    pub fn retarget_cached(&self, model: &ModelIr) -> Arc<DirClips> {
        let key = model.name.to_ascii_lowercase();
        if let Ok(guard) = self.cache.lock()
            && let Some(cached) = guard.get(&key)
        {
            return cached.clone();
        }
        let built = Arc::new(self.retarget_for(model));
        if let Ok(mut guard) = self.cache.lock() {
            guard.insert(key, built.clone());
        }
        built
    }

    /// Retargets every recognized locomotion slot onto KOTOR `model`.
    ///
    /// Runs a kinematic direction & speed audit (`measure_clip_motion`) on
    /// every directional clip so mirrored strafe packs (authored from a front
    /// camera view) are auto-corrected to true character-space directions and
    /// slow walk clips never masquerade as high-speed runs.
    pub fn retarget_for(&self, model: &ModelIr) -> DirClips {
        let mut out = DirClips::default();
        let opts = RetargetOptions::default();
        for (doc, entries) in &self.sources {
            for (name, idx) in entries {
                let Some(slot) = classify_clip_slot(name) else {
                    continue;
                };
                let Some(clip) = doc.clips.get(*idx) else {
                    continue;
                };
                match retarget_clip(doc, clip, model, opts) {
                    Ok(ir) => {
                        let motion = measure_clip_motion(model, &ir);
                        let arc = Arc::new(ir);
                        match slot {
                            ClipSlot::Idle => out.idle = Some(arc),
                            ClipSlot::StartF => out.start_f = Some(arc),
                            ClipSlot::StopF => out.stop_f = Some(arc),
                            ClipSlot::TurnL90 => out.turn_l_90 = Some(arc),
                            ClipSlot::TurnR90 => out.turn_r_90 = Some(arc),
                            ClipSlot::Run(raw_d) | ClipSlot::Walk(raw_d) => {
                                let is_run = matches!(slot, ClipSlot::Run(_));
                                let d = audit_clip_direction(name, raw_d, motion);
                                if is_run
                                    && motion.stance_samples >= 4
                                    && motion.authored_speed_mps < MIN_RUN_CLIP_MPS
                                {
                                    bevy::log::warn!(
                                        target: "dir_loco",
                                        "clip '{name}' measured speed {:.2} m/s < {MIN_RUN_CLIP_MPS:.1} m/s; demoting from run_{} to walk_{}",
                                        motion.authored_speed_mps,
                                        dir_label(d),
                                        dir_label(d),
                                    );
                                    if out.walk[d].is_none() {
                                        out.walk[d] = Some(arc);
                                        out.walk_motion[d] = motion;
                                    }
                                } else if is_run {
                                    // Prefer the higher-speed clip when multiple files target the same Run slot.
                                    let replace = out.run[d].is_none()
                                        || motion.authored_speed_mps
                                            > out.run_motion[d].authored_speed_mps;
                                    if replace {
                                        out.run[d] = Some(arc);
                                        out.run_motion[d] = motion;
                                    }
                                } else {
                                    out.walk[d] = Some(arc);
                                    out.walk_motion[d] = motion;
                                }
                            }
                        }
                    }
                    Err(err) => {
                        bevy::log::debug!(target: "dir_loco", "skip clip '{name}': {err}");
                    }
                }
            }
        }
        out
    }
}

/// Audits a clip's measured stance-foot direction against its filename slot.
/// If the measured ground travel vector opposes the expected slot direction
/// (`cos(delta) < -0.5`, e.g. camera-mirrored left/right strafes), remaps it
/// to the closest matching directional slot.
fn audit_clip_direction(name: &str, expected_dir: usize, motion: ClipMotion) -> usize {
    if motion.stance_samples < 4 || motion.authored_speed_mps < 0.15 {
        return expected_dir;
    }
    let expected_ang = DIR_ANGLES_RAD[expected_dir];
    let alignment = wrap_rad(motion.implied_dir_rad - expected_ang).cos();
    if alignment >= -0.5 {
        return expected_dir;
    }
    let best = (0..DIR_COUNT)
        .min_by(|&a, &b| {
            let da = wrap_rad(motion.implied_dir_rad - DIR_ANGLES_RAD[a]).abs();
            let db = wrap_rad(motion.implied_dir_rad - DIR_ANGLES_RAD[b]).abs();
            da.total_cmp(&db)
        })
        .unwrap_or(expected_dir);
    bevy::log::warn!(
        target: "dir_loco",
        "clip '{name}' stance feet imply travel dir {:.1}° (expected '{}' {:.1}°); remapping to '{}'",
        motion.implied_dir_rad.to_degrees(),
        dir_label(expected_dir),
        expected_ang.to_degrees(),
        dir_label(best),
    );
    best
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ClipSlot {
    Idle,
    Run(usize),
    Walk(usize),
    StartF,
    StopF,
    TurnL90,
    TurnR90,
}

fn classify_clip_slot(raw: &str) -> Option<ClipSlot> {
    let n = raw.trim().to_ascii_lowercase().replace(['-', ' '], "_");
    if n == "idle" || n == "stand" || n == "loco_idle" {
        return Some(ClipSlot::Idle);
    }
    if n == "start_f" || n == "run_start" || n == "start" {
        return Some(ClipSlot::StartF);
    }
    if n == "stop_f" || n == "run_stop" || n == "stop" {
        return Some(ClipSlot::StopF);
    }
    if n == "turn_l_90" || n == "turn_left_90" || n == "turn_l" || n == "turn_left" {
        return Some(ClipSlot::TurnL90);
    }
    if n == "turn_r_90" || n == "turn_right_90" || n == "turn_r" || n == "turn_right" {
        return Some(ClipSlot::TurnR90);
    }
    let (is_run, tail) = if let Some(t) = n.strip_prefix("run_") {
        (true, t)
    } else if let Some(t) = n.strip_prefix("sprint_") {
        (true, t)
    } else if let Some(t) = n.strip_prefix("jog_") {
        (true, t)
    } else if let Some(t) = n.strip_prefix("walk_") {
        (false, t)
    } else if n == "run" {
        (true, "f")
    } else if n == "walk" {
        (false, "f")
    } else {
        return None;
    };
    let dir = match tail {
        "f" | "fwd" | "forward" => 0,
        "fl" | "fwd_l" | "forward_left" => 1,
        "l" | "left" | "strafe_l" | "strafe_left" => 2,
        "bl" | "bwd_l" | "back_left" => 3,
        "b" | "bwd" | "back" | "backward" => 4,
        "br" | "bwd_r" | "back_right" => 5,
        "r" | "right" | "strafe_r" | "strafe_right" => 6,
        "fr" | "fwd_r" | "forward_right" => 7,
        _ => return None,
    };
    Some(if is_run {
        ClipSlot::Run(dir)
    } else {
        ClipSlot::Walk(dir)
    })
}

/// Retargeted `AnimationIr` directional locomotion clips for one KOTOR body model.
#[derive(Clone, Default)]
pub struct DirClips {
    pub idle: Option<Arc<AnimationIr>>,
    pub run: [Option<Arc<AnimationIr>>; DIR_COUNT],
    pub walk: [Option<Arc<AnimationIr>>; DIR_COUNT],
    pub run_motion: [ClipMotion; DIR_COUNT],
    pub walk_motion: [ClipMotion; DIR_COUNT],
    pub start_f: Option<Arc<AnimationIr>>,
    pub stop_f: Option<Arc<AnimationIr>>,
    pub turn_l_90: Option<Arc<AnimationIr>>,
    pub turn_r_90: Option<Arc<AnimationIr>>,
}

impl DirClips {
    pub fn is_empty(&self) -> bool {
        self.idle.is_none()
            && self.run.iter().all(Option::is_none)
            && self.walk.iter().all(Option::is_none)
    }

    pub fn iter_all(&self) -> impl Iterator<Item = &Arc<AnimationIr>> {
        self.idle
            .iter()
            .chain(self.run.iter().flatten())
            .chain(self.walk.iter().flatten())
            .chain(self.start_f.iter())
            .chain(self.stop_f.iter())
            .chain(self.turn_l_90.iter())
            .chain(self.turn_r_90.iter())
    }
}

/// Whether JA's legs/torso state allows directional locomotion blending
/// (plain standing, walking, running, or backpedaling without an upper-body
/// attack/Force override).
pub fn allowed_anims(legs: Anim, torso: Anim) -> bool {
    let legs_ok = matches!(
        legs,
        Anim::BOTH_STAND1
            | Anim::BOTH_STAND1IDLE1
            | Anim::BOTH_WALK1
            | Anim::BOTH_WALKBACK1
            | Anim::BOTH_RUN1
            | Anim::BOTH_RUNBACK1
    );
    let torso_ok = torso == legs
        || matches!(
            torso,
            Anim::BOTH_STAND1
                | Anim::BOTH_STAND1IDLE1
                | Anim::BOTH_WALK1
                | Anim::BOTH_WALKBACK1
                | Anim::BOTH_RUN1
                | Anim::BOTH_RUNBACK1
                | Anim::TORSO_WEAPONREADY2
                | Anim::TORSO_WEAPONREADY3
        );
    legs_ok && torso_ok
}

/// Per-frame motion input to `DirLoco::follow`.
#[derive(Debug, Clone, Copy)]
pub struct DirMotion {
    /// Horizontal speed (m/s).
    pub speed: f32,
    /// World travel yaw (degrees: 0 is +X, 90 is +Y).
    pub travel_deg: f32,
    /// Character's desired view/aim yaw (degrees).
    pub view_deg: f32,
    /// Whether directional locomotion is active this frame.
    pub active: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OneShot {
    Start,
    Stop,
}

/// Active idle turn-in-place pivot step state.
#[derive(Debug, Clone, Copy)]
struct TurnStep {
    /// `+1.0` for CCW (left), `-1.0` for CW (right).
    sign: f32,
    start_face_deg: f32,
    target_face_deg: f32,
    elapsed: f32,
    duration: f32,
}

/// Cached foot chains for sub-millimeter post-blend floor clearance.
struct FloorGuard {
    /// Animated vertical root node(s) (`[travel_idx]` when `travel_root` is
    /// animated, or `[pelvis_g, torso_g]` when it is not) plus each node's
    /// parent chain.
    roots: Vec<(Entity, Vec<Entity>)>,
    feet: Vec<(Vec<Entity>, f32, Quat)>,
}

impl FloorGuard {
    fn from_model(ir: &ModelIr, nodes: &[Entity]) -> Option<Self> {
        let pelvis_idx = ir.node_index("pelvis_g")?;
        // Lift the lowest common ancestor of `pelvis_g` and `torso_g` (`rootdummy`
        // on real KOTOR rigs) when animated, else both `pelvis_g` and `torso_g`,
        // matching `gltf_anim::retarget_clip` so damping/lifting always targets
        // the actual animated vertical track(s).
        let travel_idx = crate::gltf_anim::travel_root(ir, pelvis_idx);
        let chain_entities = |mut idx: usize| -> Option<Vec<Entity>> {
            let mut chain = Vec::new();
            loop {
                chain.push(*nodes.get(idx)?);
                match ir.nodes[idx].parent {
                    Some(p) if p < ir.nodes.len() => idx = p,
                    _ => break,
                }
                if chain.len() > ir.nodes.len() {
                    return None;
                }
            }
            chain.reverse();
            Some(chain)
        };
        let mut roots = Vec::with_capacity(2);
        let push_root = |idx: usize, roots: &mut Vec<(Entity, Vec<Entity>)>| {
            if let Some(&ent) = nodes.get(idx) {
                let pchain = ir.nodes[idx]
                    .parent
                    .and_then(&chain_entities)
                    .unwrap_or_default();
                roots.push((ent, pchain));
            }
        };
        if ir.nodes[travel_idx].animated {
            push_root(travel_idx, &mut roots);
        } else {
            push_root(pelvis_idx, &mut roots);
            if let Some(torso_idx) = ir.node_index("torso_g")
                && torso_idx != pelvis_idx
            {
                push_root(torso_idx, &mut roots);
            }
        }
        if roots.is_empty() {
            return None;
        }
        let rest_pose = |mut idx: usize| -> (Vec3, Quat) {
            let mut chain = Vec::new();
            loop {
                chain.push(idx);
                match ir.nodes[idx].parent {
                    Some(p) if p < ir.nodes.len() => idx = p,
                    _ => break,
                }
                if chain.len() > ir.nodes.len() {
                    break;
                }
            }
            let mut pos = Vec3::ZERO;
            let mut rot = Quat::IDENTITY;
            for n in chain.into_iter().rev() {
                let node = &ir.nodes[n];
                pos += rot * Vec3::from_array(node.translation);
                let [x, y, z, w] = node.rotation;
                rot = (rot * Quat::from_xyzw(x, y, z, w).normalize()).normalize();
            }
            (pos, rot)
        };
        let mut feet = Vec::with_capacity(2);
        for name in ["lfoot_g", "rfoot_g"] {
            if let Some(f_idx) = ir.node_index(name)
                && let Some(chain) = chain_entities(f_idx)
            {
                let (rpos, rrot) = rest_pose(f_idx);
                feet.push((chain, rpos.z.max(0.0), rrot));
            }
        }
        if feet.is_empty() {
            return None;
        }
        Some(FloorGuard { roots, feet })
    }

    /// Shifts every animated vertical root node by `dz` metres in model space.
    fn shift_roots_z(&self, dz: f32, transforms: &mut impl Transforms) {
        if dz.abs() <= 1e-6 {
            return;
        }
        for (ent, pchain) in &self.roots {
            let mut parent_rot = Quat::IDENTITY;
            for &pe in pchain {
                if let Some(pt) = transforms.read(pe) {
                    parent_rot = (parent_rot * pt.rotation).normalize();
                }
            }
            let shift_local = parent_rot.inverse() * Vec3::new(0.0, 0.0, dz);
            transforms.set(*ent, |now| {
                let mut next = *now;
                next.translation += shift_local;
                next
            });
        }
    }

    /// Smoothly damps high-frequency vertical pelvis bounce during locomotion
    /// so upper-body/head bob stays composed (UE5 GASP style). Returns the
    /// applied model-space vertical shift (`dz`, metres); any resulting
    /// stance-foot floor dip is absorbed by knee bend in
    /// `FootLock::keep_feet_above_floor` rather than pushing the pelvis back up.
    fn damp_pelvis_bob(
        &self,
        pelvis_z_avg: &mut Option<f32>,
        damp_share: f32,
        dt: f32,
        transforms: &mut impl Transforms,
    ) -> f32 {
        let Some((ent, pchain)) = self.roots.first() else {
            return 0.0;
        };
        let Some(tr) = transforms.read(*ent) else {
            return 0.0;
        };
        let mut parent_rot = Quat::IDENTITY;
        for &pe in pchain {
            if let Some(pt) = transforms.read(pe) {
                parent_rot = (parent_rot * pt.rotation).normalize();
            }
        }
        let world_z = (parent_rot * tr.translation).z;
        let avg = match *pelvis_z_avg {
            Some(prev) if dt > 0.0 => {
                let alpha = 1.0 - (-dt / 0.35).exp();
                prev + (world_z - prev) * alpha
            }
            _ => world_z,
        };
        *pelvis_z_avg = Some(avg);
        if damp_share <= 1e-3 {
            return 0.0;
        }
        let dz = (avg - world_z) * damp_share.clamp(0.0, 0.72);
        self.shift_roots_z(dz, transforms);
        dz
    }

    fn enforce(&self, weight: f32, transforms: &mut impl Transforms) {
        let w = weight.clamp(0.0, 1.0);
        if w <= 1e-4 {
            return;
        }
        let mut min_sole = f32::INFINITY;
        for (chain, rest_ankle_z, rest_rot) in &self.feet {
            let Some(&foot_ent) = chain.last() else {
                continue;
            };
            let mut pos = Vec3::ZERO;
            let mut rot = Quat::IDENTITY;
            let mut parent_rot = Quat::IDENTITY;
            let mut ok = true;
            for (idx, &ent) in chain.iter().enumerate() {
                let Some(tr) = transforms.read(ent) else {
                    ok = false;
                    break;
                };
                if idx + 1 == chain.len() {
                    parent_rot = rot;
                }
                pos += rot * tr.translation;
                rot = (rot * tr.rotation).normalize();
            }
            if !ok {
                continue;
            }
            let mut delta_rot = (rot * rest_rot.inverse()).normalize();
            let ankle_sole = pos.z - *rest_ankle_z;
            let mut toe_z = pos.z + (delta_rot * Vec3::new(0.0, 0.17, -*rest_ankle_z)).z;
            let mut heel_z = pos.z + (delta_rot * Vec3::new(0.0, -0.07, -*rest_ankle_z)).z;
            // When the ankle itself is above the floor and only the pitched toe
            // or heel dips below z = 0 (e.g. toe-off push-off), level the foot
            // bone directly instead of yanking the entire pelvis and head up.
            if ankle_sole >= -0.002 && (toe_z < 0.0 || heel_z < 0.0) {
                let fwd = (delta_rot * Vec3::Y).normalize_or(Vec3::Y);
                let right = fwd.cross(Vec3::Z).normalize_or(Vec3::X);
                let pitch = if toe_z < 0.0 && toe_z <= heel_z {
                    ((-toe_z) / 0.17).clamp(0.0, 0.99).asin() + 0.015
                } else if heel_z < 0.0 {
                    -(((-heel_z) / 0.07).clamp(0.0, 0.99).asin() + 0.015)
                } else {
                    0.0
                };
                if pitch.abs() > 1e-4 {
                    let q_level = Quat::from_axis_angle(right, pitch * w);
                    let new_rot = (q_level * rot).normalize();
                    let new_local = (parent_rot.inverse() * new_rot).normalize();
                    transforms.set(foot_ent, |now| {
                        let mut next = *now;
                        next.rotation = new_local;
                        next
                    });
                    delta_rot = (new_rot * rest_rot.inverse()).normalize();
                    toe_z = pos.z + (delta_rot * Vec3::new(0.0, 0.17, -*rest_ankle_z)).z;
                    heel_z = pos.z + (delta_rot * Vec3::new(0.0, -0.07, -*rest_ankle_z)).z;
                }
            }
            min_sole = min_sole.min(ankle_sole).min(toe_z).min(heel_z);
        }
        if !min_sole.is_finite() || min_sole >= 0.0 {
            return;
        }
        self.shift_roots_z(-min_sole * w, transforms);
    }
}

/// Cached spine and travel-root chains for UE5-style Orientation Warping:
/// rotates the lower body (`travel_root`) toward the travel heading while
/// counter-rotating `torso_g`, `torsoupr_g`, and `neck_g` back toward the
/// character's view heading.
struct OrientationWarp {
    travel_root: Entity,
    travel_parent_chain: Vec<Entity>,
    /// `(entity, parent_chain, counter_share)` ordered parent-to-child.
    counter_nodes: Vec<(Entity, Vec<Entity>, f32)>,
    /// Upper chest node (`torsoupr_g` or `torso_g`) for subtle athletic strafe counter-tilt.
    upper_chest: Option<(Entity, Vec<Entity>)>,
}

impl OrientationWarp {
    fn from_model(ir: &ModelIr, nodes: &[Entity]) -> Option<Self> {
        let pelvis_idx = ir.node_index("pelvis_g")?;
        let travel_idx = crate::gltf_anim::travel_root(ir, pelvis_idx);
        let travel_root = *nodes.get(travel_idx)?;
        let travel_parent_chain = ir.nodes[travel_idx]
            .parent
            .and_then(|p| entity_chain(ir, nodes, p))
            .unwrap_or_default();

        // Counter-rotate the spine 70% back toward view_deg (32% lower torso,
        // 38% upper torso) so the chest carries a natural ~30% athletic lead
        // (~19° at 64° warp) into the strafe without wringing the low-poly
        // waist seam or flaring the trailing arm; `neck_g` (when present)
        // finishes aligning gaze 100%.
        let mut counter_nodes = Vec::with_capacity(3);
        let candidates: [(&[&str], f32); 3] = [
            (&["torso_g"], 0.32),
            (&["torsoupr_g"], 0.38),
            (&["neck_g"], 0.30),
        ];
        for (names, share) in candidates {
            let found = names.iter().find_map(|name| ir.node_index(name));
            if let Some(idx) = found
                && let Some(&ent) = nodes.get(idx)
            {
                let parent_chain = ir.nodes[idx]
                    .parent
                    .and_then(|p| entity_chain(ir, nodes, p))
                    .unwrap_or_default();
                counter_nodes.push((ent, parent_chain, share));
            }
        }
        let upper_chest = ["torsoupr_g", "torso_g"].iter().find_map(|name| {
            let idx = ir.node_index(name)?;
            let &ent = nodes.get(idx)?;
            let parent_chain = ir.nodes[idx]
                .parent
                .and_then(|p| entity_chain(ir, nodes, p))
                .unwrap_or_default();
            Some((ent, parent_chain))
        });
        Some(OrientationWarp {
            travel_root,
            travel_parent_chain,
            counter_nodes,
            upper_chest,
        })
    }

    fn apply(&self, warp_rad: f32, transforms: &mut impl Transforms) {
        if warp_rad.abs() < 1e-4 {
            return;
        }
        let q_warp = Quat::from_rotation_z(warp_rad);
        let parent_rot = chain_rotation(&self.travel_parent_chain, transforms);
        let delta_local = (parent_rot.inverse() * q_warp * parent_rot).normalize();
        transforms.set(self.travel_root, |now| {
            let mut next = *now;
            // Rotate both orientation and horizontal hip sway into the warped heading.
            next.rotation = (delta_local * next.rotation).normalize();
            let xy = Vec3::new(next.translation.x, next.translation.y, 0.0);
            let warped_xy = delta_local * xy;
            next.translation.x = warped_xy.x;
            next.translation.y = warped_xy.y;
            next
        });
        // Counter-rotate spine & neck back toward model +Y (view_deg).
        for &(ent, ref parent_chain, share) in &self.counter_nodes {
            let q_back = Quat::from_rotation_z(-warp_rad * share);
            let p_rot = chain_rotation(parent_chain, transforms);
            let local_back = (p_rot.inverse() * q_back * p_rot).normalize();
            transforms.set(ent, |now| {
                let mut next = *now;
                next.rotation = (local_back * next.rotation).normalize();
                next
            });
        }
    }

    fn apply_upper_lead(&self, lead_rad: f32, transforms: &mut impl Transforms) {
        if lead_rad.abs() < 1e-4 {
            return;
        }
        // Lead an idle turn with the chest/shoulders (`torso_g` + `torsoupr_g`)
        // toward `view_deg` while leaving `neck_g` to `head_look`'s cursor gaze
        // so the head and torso layer smoothly without double-turning the neck.
        for &(ent, ref parent_chain, share) in self.counter_nodes.iter().take(2) {
            let q_lead = Quat::from_rotation_z(lead_rad * (share * 1.15));
            let p_rot = chain_rotation(parent_chain, transforms);
            let local_lead = (p_rot.inverse() * q_lead * p_rot).normalize();
            transforms.set(ent, |now| {
                let mut next = *now;
                next.rotation = (local_lead * next.rotation).normalize();
                next
            });
        }
    }

    /// Applies subtle UE5 GASP-style athletic upper-body counter-tilt during fast
    /// lateral strafing (opposite shoulder roll around model forward `+Y`) so
    /// high-speed strafes feel dynamically counterbalanced rather than upright.
    fn apply_strafe_balance(&self, roll_rad: f32, transforms: &mut impl Transforms) {
        if roll_rad.abs() < 1e-4 {
            return;
        }
        let Some((ent, ref parent_chain)) = self.upper_chest else {
            return;
        };
        let q_roll = Quat::from_rotation_y(roll_rad);
        let p_rot = chain_rotation(parent_chain, transforms);
        let local_roll = (p_rot.inverse() * q_roll * p_rot).normalize();
        transforms.set(ent, |now| {
            let mut next = *now;
            next.rotation = (local_roll * next.rotation).normalize();
            next
        });
    }
}

/// Cached two-bone leg chain for world-space contact pinning (`FootLock`).
struct LockLeg {
    above: Vec<Entity>,
    thigh: Entity,
    shin: Entity,
    foot: Entity,
    rest_ankle_z: f32,
    foot_rest: Quat,
}

#[derive(Default, Clone, Copy)]
struct FootPin {
    locked: bool,
    /// True after a stance pin breaks (due to drift/reach/swing) until the
    /// foot lifts cleanly off the floor or the character stops — prevents
    /// 60 Hz lock-unlock-relock jitter during backpedaling and strafing.
    must_lift: bool,
    pin_world: Vec3,
    prev_clip_model: Option<Vec3>,
    weight: f32,
}

/// World-space stance foot contact pinning using analytical two-bone leg IK.
struct FootLock {
    legs: [LockLeg; 2],
    pins: [FootPin; 2],
    last_root_world: Option<Vec3>,
}

impl FootLock {
    fn from_model(ir: &ModelIr, nodes: &[Entity]) -> Option<Self> {
        let build = |names: [&str; 3]| -> Option<LockLeg> {
            let t_idx = ir.node_index(names[0])?;
            let s_idx = ir.node_index(names[1])?;
            let f_idx = ir.node_index(names[2])?;
            let above = ir.nodes[t_idx]
                .parent
                .and_then(|p| entity_chain(ir, nodes, p))
                .unwrap_or_default();
            let (f_pos, f_rot) = rest_pose_ir(ir, f_idx);
            Some(LockLeg {
                above,
                thigh: *nodes.get(t_idx)?,
                shin: *nodes.get(s_idx)?,
                foot: *nodes.get(f_idx)?,
                rest_ankle_z: f_pos.z.max(0.0),
                foot_rest: f_rot,
            })
        };
        let left = build(["lthigh_g", "lshin_g", "lfoot_g"])?;
        let right = build(["rthigh_g", "rshin_g", "rfoot_g"])?;
        Some(FootLock {
            legs: [left, right],
            pins: [FootPin::default(); 2],
            last_root_world: None,
        })
    }

    fn reset(&mut self) {
        self.pins = [FootPin::default(); 2];
        self.last_root_world = None;
    }

    /// Analytical UE5-style Stride Warping: scales each foot's horizontal
    /// displacement from the hip along the travel direction to match ground
    /// speed at a calm athletic cadence, with a gentle forward-reach bias on
    /// the leading foot during forward running so steps plant clearly in front
    /// of the pelvis rather than dropping straight beneath it.
    fn apply_stride_warp(
        &self,
        rel_dir: f32,
        stride_scale: f32,
        fwd_run_share: f32,
        weight: f32,
        transforms: &mut impl Transforms,
    ) {
        if weight <= 1e-3 || ((stride_scale - 1.0).abs() < 0.01 && fwd_run_share < 0.05) {
            return;
        }
        // Model space: +Y forward (rel_dir=0), -X left (rel_dir=+PI/2).
        let travel_dir = bevy::prelude::Vec2::new(-rel_dir.sin(), rel_dir.cos());
        for leg in &self.legs {
            let Some((parent, thigh, shin, ankle)) = read_leg_chain(leg, transforms) else {
                continue;
            };
            let upper_len = thigh.translation.distance(shin.translation);
            let lower_len = shin.translation.distance(ankle.translation);
            let max_reach = (upper_len + lower_len) * 0.985;
            if max_reach <= 0.1 {
                continue;
            }
            let rel_xy = (ankle.translation - thigh.translation).truncate();
            let along = rel_xy.dot(travel_dir);
            let perp = rel_xy - travel_dir * along;
            let lead_boost = if along > 0.0 {
                1.0 + 0.14 * fwd_run_share
            } else {
                1.0
            };
            let eff_scale = 1.0 + ((stride_scale * lead_boost).min(1.36) - 1.0) * weight;
            let warped_xy = thigh.translation.truncate() + travel_dir * (along * eff_scale) + perp;
            let mut target = Vec3::new(warped_xy.x, warped_xy.y, ankle.translation.z);
            let from_hip = target - thigh.translation;
            let dist = from_hip.length();
            if dist > max_reach && dist > 1e-4 {
                target = thigh.translation + from_hip * (max_reach / dist);
            }
            if target.distance(ankle.translation) < 1e-4 {
                continue;
            }
            let forward = (ankle.rotation * leg.foot_rest.inverse()) * Vec3::Y;
            if let Some([first, second]) = asset_ja::rig::two_bone(
                [thigh.translation, shin.translation, ankle.translation],
                target,
                forward * PIN_KNEE_HANG_M,
                None,
            ) {
                let new_thigh = (first * thigh.rotation).normalize();
                let new_shin = (second * first * shin.rotation).normalize();
                if let Some(t) = transforms.write(leg.thigh) {
                    t.rotation = (parent.rotation.inverse() * new_thigh).normalize();
                }
                if let Some(t) = transforms.write(leg.shin) {
                    t.rotation = (new_thigh.inverse() * new_shin).normalize();
                }
                if let Some(t) = transforms.write(leg.foot) {
                    t.rotation = (new_shin.inverse() * ankle.rotation).normalize();
                }
            }
        }
    }

    /// Absorbs small stance-ankle floor penetration caused by `damp_pelvis_bob`
    /// via gentle 2-bone knee bend instead of letting `FloorGuard::enforce`
    /// shove the pelvis back upward. Capped to `max_lift` (the downward bob
    /// damping magnitude) so clip transitions never trigger sudden IK jumps.
    fn keep_feet_above_floor(&self, weight: f32, max_lift: f32, transforms: &mut impl Transforms) {
        let w = weight.clamp(0.0, 1.0);
        if w <= 1e-3 || max_lift <= 1e-4 {
            return;
        }
        for leg in &self.legs {
            let Some((parent, thigh, shin, ankle)) = read_leg_chain(leg, transforms) else {
                continue;
            };
            let min_ankle_z = leg.rest_ankle_z + 0.001;
            if ankle.translation.z >= min_ankle_z {
                continue;
            }
            let lift = ((min_ankle_z - ankle.translation.z) * w).min(max_lift);
            if lift <= 1e-4 {
                continue;
            }
            let target = Vec3::new(
                ankle.translation.x,
                ankle.translation.y,
                ankle.translation.z + lift,
            );
            let forward = (ankle.rotation * leg.foot_rest.inverse()) * Vec3::Y;
            if let Some([first, second]) = asset_ja::rig::two_bone(
                [thigh.translation, shin.translation, ankle.translation],
                target,
                forward * PIN_KNEE_HANG_M,
                None,
            ) {
                let new_thigh = (first * thigh.rotation).normalize();
                let new_shin = (second * first * shin.rotation).normalize();
                if let Some(t) = transforms.write(leg.thigh) {
                    t.rotation = (parent.rotation.inverse() * new_thigh).normalize();
                }
                if let Some(t) = transforms.write(leg.shin) {
                    t.rotation = (new_thigh.inverse() * new_shin).normalize();
                }
                if let Some(t) = transforms.write(leg.foot) {
                    t.rotation = (new_shin.inverse() * ankle.rotation).normalize();
                }
            }
        }
    }

    /// Procedural alternating two-foot pivot step lift used during idle
    /// Turn-in-Place when a pack has no dedicated `turn_l_90`/`turn_r_90` clip,
    /// so turning in place always lifts and re-plants each boot cleanly.
    fn apply_turn_step_lift(
        &self,
        sign: f32,
        u: f32,
        weight: f32,
        transforms: &mut impl Transforms,
    ) {
        if weight <= 1e-3 {
            return;
        }
        // Lead foot (left=0 when turning left, right=1 when turning right) lifts
        // during the first half of the pivot; trailing foot squares up second.
        let lead_idx = if sign > 0.0 { 0 } else { 1 };
        let trail_idx = 1 - lead_idx;
        let phase_lift = |start: f32, end: f32, peak_m: f32| -> f32 {
            if u <= start || u >= end {
                0.0
            } else {
                let t = (u - start) / (end - start);
                (PI * t).sin().powf(1.2) * peak_m * weight
            }
        };
        let lifts = [
            (lead_idx, phase_lift(0.05, 0.58, 0.055)),
            (trail_idx, phase_lift(0.46, 0.96, 0.045)),
        ];
        for (idx, lift_z) in lifts {
            if lift_z <= 1e-4 {
                continue;
            }
            let leg = &self.legs[idx];
            let Some((parent, thigh, shin, ankle)) = read_leg_chain(leg, transforms) else {
                continue;
            };
            let target = ankle.translation + Vec3::new(0.0, 0.0, lift_z);
            let forward = (ankle.rotation * leg.foot_rest.inverse()) * Vec3::Y;
            if let Some([first, second]) = asset_ja::rig::two_bone(
                [thigh.translation, shin.translation, ankle.translation],
                target,
                forward * PIN_KNEE_HANG_M,
                None,
            ) {
                let new_thigh = (first * thigh.rotation).normalize();
                let new_shin = (second * first * shin.rotation).normalize();
                if let Some(t) = transforms.write(leg.thigh) {
                    t.rotation = (parent.rotation.inverse() * new_thigh).normalize();
                }
                if let Some(t) = transforms.write(leg.shin) {
                    t.rotation = (new_thigh.inverse() * new_shin).normalize();
                }
                if let Some(t) = transforms.write(leg.foot) {
                    t.rotation = (new_shin.inverse() * ankle.rotation).normalize();
                }
            }
        }
    }

    fn apply(
        &mut self,
        root_world: Vec3,
        root_yaw_rad: f32,
        dt: f32,
        active_weight: f32,
        transforms: &mut impl Transforms,
    ) {
        let root_delta = self.last_root_world.map(|prev| root_world - prev);
        if let Some(delta) = root_delta
            && delta.length() > 1.0
        {
            self.pins = [FootPin::default(); 2];
        }
        self.last_root_world = Some(root_world);

        let root_rot = Quat::from_rotation_z(root_yaw_rad - std::f32::consts::FRAC_PI_2);
        let to_model = root_rot.inverse();
        let root_model_vel = if dt > 1e-4 {
            root_delta.map_or(Vec3::ZERO, |d| to_model * (d / dt))
        } else {
            Vec3::ZERO
        };
        let root_speed = root_model_vel.truncate().length();
        let root_model_dir = if root_speed > 1e-3 {
            root_model_vel.truncate() / root_speed
        } else {
            bevy::prelude::Vec2::ZERO
        };
        let lock_alpha = if dt > 0.0 {
            1.0 - (-dt / 0.025).exp()
        } else {
            1.0
        };
        // Smooth release (~55 ms normal, ~38 ms in forward swing) so stance pins
        // never snap the ankle in one frame while still freeing forward swing.
        let unlock_alpha = if dt > 0.0 {
            1.0 - (-dt / 0.055).exp()
        } else {
            1.0
        };
        let swing_unlock_alpha = if dt > 0.0 {
            1.0 - (-dt / 0.038).exp()
        } else {
            1.0
        };

        for (leg, pin) in self.legs.iter().zip(&mut self.pins) {
            let Some((parent, thigh, shin, ankle)) = read_leg_chain(leg, transforms) else {
                continue;
            };
            let upper_len = thigh.translation.distance(shin.translation);
            let lower_len = shin.translation.distance(ankle.translation);
            let max_reach = (upper_len + lower_len) * 0.995;
            let unlock_reach = (upper_len + lower_len) * 1.015;
            let mut contact_sole_z = 1.0f32;
            let mut foot_in_swing = false;

            if active_weight <= 0.12 {
                // Smoothly ease any residual pin out instead of skipping IK on
                // frame 1 (prevents 1-frame leg snap on sudden stop or yield).
                pin.locked = false;
                pin.must_lift = false;
                pin.prev_clip_model = None;
                pin.weight *= 1.0 - unlock_alpha;
            } else {
                let clip_model_vel = if dt > 1e-4 {
                    pin.prev_clip_model
                        .map_or(Vec3::ZERO, |prev| (ankle.translation - prev) / dt)
                } else {
                    Vec3::ZERO
                };
                pin.prev_clip_model = Some(ankle.translation);
                // A stance foot sweeps opposite to body travel in model space; a
                // swinging foot rushes *with* body travel and must never be pinned.
                let in_swing = root_speed > 0.25
                    && clip_model_vel.truncate().dot(root_model_dir) > root_speed * 0.25;
                foot_in_swing = in_swing;

                let delta_rot = (ankle.rotation * leg.foot_rest.inverse()).normalize();
                let ankle_sole = ankle.translation.z - leg.rest_ankle_z;
                let toe_z =
                    ankle.translation.z + (delta_rot * Vec3::new(0.0, 0.17, -leg.rest_ankle_z)).z;
                let heel_z =
                    ankle.translation.z + (delta_rot * Vec3::new(0.0, -0.07, -leg.rest_ankle_z)).z;
                let sole_z = ankle_sole.min(toe_z).min(heel_z);
                contact_sole_z = sole_z;

                if sole_z > PIN_UNLOCK_SOLE_M || root_speed < 0.15 {
                    pin.must_lift = false;
                }

                let ankle_world = root_world + root_rot * ankle.translation;

                if !pin.locked {
                    if !pin.must_lift && !in_swing && sole_z < PIN_LOCK_SOLE_M {
                        pin.locked = true;
                        // If a prior unlock decay is still active, anchor from the
                        // current blended world ankle position so re-locking has
                        // zero 1-frame snap; let `lock_alpha` ramp weight smoothly.
                        pin.pin_world = if pin.weight > 0.05 {
                            ankle_world.lerp(pin.pin_world, pin.weight)
                        } else {
                            ankle_world
                        };
                    }
                } else {
                    let mut target_model = to_model * (pin.pin_world - root_world);
                    target_model.z = ankle.translation.z;
                    let drift_xy = (target_model - ankle.translation).truncate().length();
                    let reach = thigh.translation.distance(target_model);
                    if in_swing
                        || sole_z > PIN_UNLOCK_SOLE_M
                        || drift_xy > PIN_MAX_DRIFT_M
                        || reach > unlock_reach
                    {
                        pin.locked = false;
                        // Require the foot to lift into swing before locking again
                        // so stance-limit breaks never oscillate at 60 Hz.
                        if drift_xy > PIN_MAX_DRIFT_M || reach > unlock_reach || in_swing {
                            pin.must_lift = true;
                        }
                    }
                }

                let target_w = if pin.locked { active_weight } else { 0.0 };
                let alpha = if pin.locked {
                    lock_alpha
                } else if in_swing {
                    swing_unlock_alpha
                } else {
                    unlock_alpha
                };
                pin.weight += (target_w - pin.weight) * alpha;
            }
            if pin.weight <= 1e-3 {
                pin.weight = 0.0;
                continue;
            }

            let mut target_model = to_model * (pin.pin_world - root_world);
            target_model.z = ankle.translation.z;
            let mut pull_xy = (target_model - ankle.translation).truncate();
            // Smoothly shed backward drag as an unlocked swing foot accelerates
            // forward (continuous at weight=1 so frame 1 of unlock never snaps).
            if !pin.locked && foot_in_swing && root_speed > 0.25 {
                let along_travel = pull_xy.dot(root_model_dir);
                if along_travel < 0.0 {
                    let keep = pin.weight * pin.weight;
                    pull_xy -= root_model_dir * (along_travel * (1.0 - keep));
                    target_model.x = ankle.translation.x + pull_xy.x;
                    target_model.y = ankle.translation.y + pull_xy.y;
                }
            }
            let pull_len = pull_xy.length();
            if pull_len > 1e-4 {
                // Soft asymptotic clamp avoids any sharp corner kink at PIN_MAX_PULL_M.
                let soft_len = PIN_MAX_PULL_M * (pull_len / PIN_MAX_PULL_M).tanh();
                let scale = soft_len / pull_len;
                target_model.x = ankle.translation.x + pull_xy.x * scale;
                target_model.y = ankle.translation.y + pull_xy.y * scale;
            }
            let from_hip = target_model - thigh.translation;
            let from_hip_len = from_hip.length();
            if from_hip_len > max_reach && from_hip_len > 1e-4 {
                target_model = thigh.translation + from_hip * (max_reach / from_hip_len);
            }
            let wanted = ankle.translation.lerp(target_model, pin.weight);
            let need_ik = wanted.distance(ankle.translation) >= 1e-4;
            let mut new_shin = shin.rotation;
            if need_ik {
                let forward = (ankle.rotation * leg.foot_rest.inverse()) * Vec3::Y;
                if let Some([first, second]) = asset_ja::rig::two_bone(
                    [thigh.translation, shin.translation, ankle.translation],
                    wanted,
                    forward * PIN_KNEE_HANG_M,
                    None,
                ) {
                    let new_thigh = (first * thigh.rotation).normalize();
                    new_shin = (second * first * shin.rotation).normalize();
                    if let Some(t) = transforms.write(leg.thigh) {
                        t.rotation = (parent.rotation.inverse() * new_thigh).normalize();
                    }
                    if let Some(t) = transforms.write(leg.shin) {
                        t.rotation = (new_thigh.inverse() * new_shin).normalize();
                    }
                }
            }
            // Gently level the planted sole flush with the floor during full
            // contact (pure pitch/roll swing, preserving yaw) so heel and toe
            // both sit grounded without heel-walking or rigid snapping.
            let contact_t = (1.0 - (contact_sole_z.max(0.0) / 0.032)).clamp(0.0, 1.0);
            let level_w = (pin.weight * contact_t * 0.78).clamp(0.0, 0.85);
            let new_foot = if level_w > 1e-3 {
                let delta_foot = (ankle.rotation * leg.foot_rest.inverse()).normalize();
                let foot_up = (delta_foot * Vec3::Z).normalize_or(Vec3::Z);
                let swing_flat = Quat::from_rotation_arc(foot_up, Vec3::Z);
                let leveled = (swing_flat * ankle.rotation).normalize();
                ankle.rotation.slerp(leveled, level_w).normalize()
            } else {
                ankle.rotation.normalize()
            };
            if let Some(t) = transforms.write(leg.foot) {
                t.rotation = (new_shin.inverse() * new_foot).normalize();
            }
        }
    }
}

fn entity_chain(ir: &ModelIr, nodes: &[Entity], mut idx: usize) -> Option<Vec<Entity>> {
    let mut chain = Vec::new();
    loop {
        chain.push(*nodes.get(idx)?);
        match ir.nodes[idx].parent {
            Some(p) if p < ir.nodes.len() => idx = p,
            _ => break,
        }
        if chain.len() > ir.nodes.len() {
            return None;
        }
    }
    chain.reverse();
    Some(chain)
}

fn rest_pose_ir(ir: &ModelIr, mut idx: usize) -> (Vec3, Quat) {
    let mut chain = Vec::new();
    loop {
        chain.push(idx);
        match ir.nodes[idx].parent {
            Some(p) if p < ir.nodes.len() => idx = p,
            _ => break,
        }
        if chain.len() > ir.nodes.len() {
            break;
        }
    }
    let mut pos = Vec3::ZERO;
    let mut rot = Quat::IDENTITY;
    for n in chain.into_iter().rev() {
        let node = &ir.nodes[n];
        pos += rot * Vec3::from_array(node.translation);
        let [x, y, z, w] = node.rotation;
        rot = (rot * Quat::from_xyzw(x, y, z, w).normalize()).normalize();
    }
    (pos, rot)
}

fn chain_rotation(chain: &[Entity], transforms: &impl Transforms) -> Quat {
    let mut rot = Quat::IDENTITY;
    for &ent in chain {
        if let Some(tr) = transforms.read(ent) {
            rot = (rot * tr.rotation).normalize();
        }
    }
    rot
}

fn read_leg_chain(
    leg: &LockLeg,
    transforms: &impl Transforms,
) -> Option<(Transform, Transform, Transform, Transform)> {
    let mut parent = Transform::IDENTITY;
    for &ent in &leg.above {
        parent = parent.mul_transform(*transforms.read(ent)?);
    }
    let thigh = parent.mul_transform(*transforms.read(leg.thigh)?);
    let shin = thigh.mul_transform(*transforms.read(leg.shin)?);
    let ankle = shin.mul_transform(*transforms.read(leg.foot)?);
    Some((parent, thigh, shin, ankle))
}

/// Bound per-character directional locomotion blendspace instance.
pub struct DirLoco {
    idle: Option<Animator>,
    run: [Option<Animator>; DIR_COUNT],
    walk: [Option<Animator>; DIR_COUNT],
    run_motion: [ClipMotion; DIR_COUNT],
    walk_motion: [ClipMotion; DIR_COUNT],
    start_f: Option<Animator>,
    stop_f: Option<Animator>,
    turn_l_90: Option<Animator>,
    turn_r_90: Option<Animator>,
    floor_guard: Option<FloorGuard>,
    orientation_warp: Option<OrientationWarp>,
    foot_lock: Option<FootLock>,
    /// Overall blend weight over the underlying JA pose (0..=1).
    weight: f32,
    /// Shared normalized stride phase (0..1) across all walk/run clips.
    phase: f32,
    /// Idle clip time (seconds).
    idle_at: f32,
    /// Smoothed movement share (0 = idle, 1 = moving).
    move_share: f32,
    /// Smoothed run share (0 = walk, 1 = run).
    run_share: f32,
    /// Effective run share after accounting for populated run/walk slots.
    effective_run_share: f32,
    /// Smoothed relative travel angle (radians, 0 = fwd, +PI/2 = left).
    rel_dir: f32,
    /// Smoothed UE5-style lower-body orientation warp angle (radians).
    warp_rad: f32,
    /// Smoothed upper-body lead yaw (radians) toward view during idle turns.
    idle_lead_rad: f32,
    /// Smoothed upper-torso counter-tilt roll (radians) during fast strafing.
    strafe_roll_rad: f32,
    /// Smoothed analytical stride warp multiplier (`0.85..=1.48`).
    stride_scale: f32,
    /// Current effective cadence in full 2-step cycles/sec (for telemetry & probes).
    cadence_cps: f32,
    /// Low-pass smoothed pelvis Z height (metres) for backpedal bob damping.
    pelvis_z_avg: Option<f32>,
    /// Active idle turn-in-place pivot step.
    turn_step: Option<TurnStep>,
    /// Current facing yaw (degrees) smoothly tracking view_deg.
    facing: Option<f32>,
    /// Active start/stop transition clip and elapsed seconds.
    oneshot: Option<(OneShot, f32)>,
    was_moving: bool,
    was_fast: bool,
    backpedal_yielded: bool,
    last_ms: Option<f64>,
    last_dt: f32,
    /// Cached per-frame active `(slot_index, weight)` for run and walk layers.
    run_dirs: [(usize, f32); 2],
    run_dir_count: usize,
    walk_dirs: [(usize, f32); 2],
    walk_dir_count: usize,
}

impl DirLoco {
    /// Binds retargeted `DirClips` onto a spawned KOTOR body's node entities.
    pub fn bound(
        placed: &crate::viewer::Placed,
        clips: &DirClips,
        nodes: &[Entity],
    ) -> Option<Box<DirLoco>> {
        Self::bound_ir(&placed.ir, clips, nodes)
    }

    /// Binds retargeted `DirClips` directly from a `ModelIr` and node entities.
    pub fn bound_ir(ir: &ModelIr, clips: &DirClips, nodes: &[Entity]) -> Option<Box<DirLoco>> {
        if clips.is_empty() {
            return None;
        }
        let bind = |c: &Option<Arc<AnimationIr>>| {
            let clip = c.as_ref().filter(|clip| clip.length > 0.0)?;
            crate::scene::unbound(ir, clip)?.bind(nodes)
        };
        let loco = DirLoco {
            idle: bind(&clips.idle),
            run: clips.run.each_ref().map(bind),
            walk: clips.walk.each_ref().map(bind),
            run_motion: clips.run_motion,
            walk_motion: clips.walk_motion,
            start_f: bind(&clips.start_f),
            stop_f: bind(&clips.stop_f),
            turn_l_90: bind(&clips.turn_l_90),
            turn_r_90: bind(&clips.turn_r_90),
            floor_guard: FloorGuard::from_model(ir, nodes),
            orientation_warp: OrientationWarp::from_model(ir, nodes),
            foot_lock: FootLock::from_model(ir, nodes),
            weight: 0.0,
            phase: 0.0,
            idle_at: 0.0,
            move_share: 0.0,
            run_share: 0.0,
            effective_run_share: 0.0,
            rel_dir: 0.0,
            warp_rad: 0.0,
            idle_lead_rad: 0.0,
            strafe_roll_rad: 0.0,
            stride_scale: 1.0,
            cadence_cps: 0.0,
            pelvis_z_avg: None,
            turn_step: None,
            facing: None,
            oneshot: None,
            was_moving: false,
            was_fast: false,
            backpedal_yielded: false,
            last_ms: None,
            last_dt: 0.0,
            run_dirs: [(0, 0.0); 2],
            run_dir_count: 0,
            walk_dirs: [(0, 0.0); 2],
            walk_dir_count: 0,
        };
        if loco.idle.is_none()
            && loco.run.iter().all(Option::is_none)
            && loco.walk.iter().all(Option::is_none)
        {
            return None;
        }
        Some(Box::new(loco))
    }

    /// Advances the directional blendspace to `ms`.
    pub fn follow(&mut self, motion: DirMotion, ms: f64) {
        let dt = self
            .last_ms
            .map_or(0.0, |was| ((ms - was) / 1000.0).clamp(0.0, 0.25) as f32);
        self.last_ms = Some(ms);
        self.last_dt = dt;

        let moving = motion.speed >= MOVE_SPEED_MPS;
        // While moving, track `view_deg` crisply and cancel any idle turn step.
        // While standing still, freeze `root_yaw` completely inside the ±45°
        // deadzone (feet stay 100% planted while head + upper torso track the
        // cursor); crossing ±45° triggers an explicit Turn-in-Place pivot step.
        let cur_face = self.facing.unwrap_or(motion.view_deg);
        let next_face = if moving {
            self.turn_step = None;
            let diff = wrap_deg(motion.view_deg - cur_face);
            let max_turn = TURN_DEG_S * dt.max(1e-3);
            wrap_deg(cur_face + diff.clamp(-max_turn, max_turn))
        } else {
            let diff = wrap_deg(motion.view_deg - cur_face);
            if self.turn_step.is_none() && diff.abs() >= TURN_IN_PLACE_DEADZONE_DEG {
                let dur = if diff.abs() > 120.0 {
                    TURN_STEP_FAST_DURATION_S
                } else {
                    TURN_STEP_DURATION_S
                };
                self.turn_step = Some(TurnStep {
                    sign: diff.signum(),
                    start_face_deg: cur_face,
                    target_face_deg: motion.view_deg,
                    elapsed: 0.0,
                    duration: dur,
                });
            }
            if let Some(mut step) = self.turn_step {
                step.elapsed += dt;
                // Follow continued panning in the same turn direction cleanly.
                let from_start = wrap_deg(motion.view_deg - step.start_face_deg);
                if from_start * step.sign > 15.0 {
                    step.target_face_deg = motion.view_deg;
                }
                let u = (step.elapsed / step.duration.max(1e-3)).clamp(0.0, 1.0);
                let s = u * u * (3.0 - 2.0 * u);
                let step_delta = wrap_deg(step.target_face_deg - step.start_face_deg);
                let stepped = wrap_deg(step.start_face_deg + step_delta * s);
                self.turn_step = (u < 1.0).then_some(step);
                stepped
            } else {
                cur_face
            }
        };

        let raw_rel_dir = if moving {
            wrap_deg(motion.travel_deg - next_face).to_radians()
        } else {
            self.rel_dir
        };

        // High-speed backpedal yield with hysteresis: if the pack lacks a
        // dedicated high-speed `run_b` clip, cleanly yield to JA's native
        // high-speed `BOTH_RUNBACK1` rather than moonwalking a slow walk clip.
        if !motion.active || self.run[4].is_some() {
            self.backpedal_yielded = false;
        } else if !self.backpedal_yielded {
            if motion.speed > BACKPEDAL_YIELD_ENTER_MPS
                && raw_rel_dir.abs() > BACKPEDAL_YIELD_ENTER_RAD
            {
                self.backpedal_yielded = true;
            }
        } else if motion.speed < BACKPEDAL_YIELD_EXIT_MPS
            || raw_rel_dir.abs() < BACKPEDAL_YIELD_EXIT_RAD
        {
            self.backpedal_yielded = false;
        }
        let yield_backpedal = self.backpedal_yielded;
        let effective_active = motion.active && !yield_backpedal;

        // Direction-aware walk/run speed thresholds matching calibrated
        // directional movement speeds (forward 5.21 m/s, strafe 3.12 m/s,
        // backpedal 2.50 m/s) so pure strafe and backpedal runs cleanly select
        // their dedicated run clips while walk speeds stay pure walk.
        let (dir_sin, dir_cos) = raw_rel_dir.sin_cos();
        let cos2 = dir_cos * dir_cos;
        let sin2 = dir_sin * dir_sin;
        let dir_walk_mps = if dir_cos >= 0.0 {
            cos2 * WALK_SPEED_MPS + sin2 * 1.45
        } else {
            cos2 * 1.25 + sin2 * 1.45
        };
        let dir_run_mps = if dir_cos >= 0.0 {
            cos2 * RUN_SPEED_MPS + sin2 * 2.75
        } else {
            cos2 * 2.20 + sin2 * 2.75
        };
        let target_move = if moving { 1.0 } else { 0.0 };
        let target_run = ((motion.speed - dir_walk_mps) / (dir_run_mps - dir_walk_mps).max(0.25))
            .clamp(0.0, 1.0);

        let was_invisible = self.weight <= 1e-4;
        let target_w = if effective_active { 1.0 } else { 0.0 };
        let w_step = if dt > 0.0 { dt / EASE_S } else { 1.0 };
        self.weight = crate::gait::ease(self.weight, target_w, w_step);
        if !effective_active && self.weight <= 1e-4 {
            self.weight = 0.0;
            self.oneshot = None;
            self.turn_step = None;
            self.run_dir_count = 0;
            self.walk_dir_count = 0;
            self.warp_rad = 0.0;
            self.idle_lead_rad = 0.0;
            self.strafe_roll_rad = 0.0;
            self.stride_scale = 1.0;
            self.cadence_cps = 0.0;
            self.pelvis_z_avg = None;
            // Keep motion state synced while yielded so re-entry (e.g.
            // `BOTH_RUNBACK1` -> `S + walk`) never leaks stale `run_share = 1.0`.
            self.move_share = target_move;
            self.run_share = target_run;
            self.rel_dir = raw_rel_dir;
            self.facing = Some(motion.view_deg);
            if let Some(lock) = &mut self.foot_lock {
                lock.reset();
            }
            return;
        }
        // On the exact frame we begin fading back in from 0 weight, snap
        // speed/direction shares to current motion (zero discontinuity since
        // weight starts at 0) so prior sprint state never bleeds into walk.
        if was_invisible && effective_active {
            self.move_share = target_move;
            self.run_share = target_run;
            self.rel_dir = raw_rel_dir;
            self.warp_rad = 0.0;
            self.idle_lead_rad = 0.0;
            self.strafe_roll_rad = 0.0;
            self.stride_scale = 1.0;
            self.turn_step = None;
        }
        self.facing = Some(next_face);

        let fast = motion.speed >= WALK_SPEED_MPS * 1.15;
        let dir_alpha = if dt > 0.0 {
            1.0 - (-dt / 0.075).exp()
        } else {
            1.0
        };
        // When fading out into `BOTH_RUNBACK1`, freeze `rel_dir` instead of
        // sweeping through +/-90° and spiking hip warp. For direct strafe
        // reversals (`A +90° <-> D -90°`), always arc through forward (`0°`)
        // instead of whipping across the rear `+/-180°` branch cut.
        if !yield_backpedal {
            let mut d_ang = wrap_rad(raw_rel_dir - self.rel_dir);
            if d_ang.abs() > 165.0_f32.to_radians()
                && self.rel_dir.abs() < 120.0_f32.to_radians()
                && raw_rel_dir.abs() < 120.0_f32.to_radians()
            {
                d_ang = if self.rel_dir >= 0.0 {
                    -d_ang.abs()
                } else {
                    d_ang.abs()
                };
            }
            let max_d_ang = 450.0_f32.to_radians() * dt.max(1e-3);
            self.rel_dir =
                wrap_rad(self.rel_dir + (d_ang * dir_alpha).clamp(-max_d_ang, max_d_ang));
        }

        // Trigger start_f / stop_f one-shots on crisp forward transitions.
        if effective_active {
            if !self.was_moving && moving && self.rel_dir.abs() < 0.7 && self.start_f.is_some() {
                self.oneshot = Some((OneShot::Start, 0.0));
            } else if self.was_fast && !moving && self.stop_f.is_some() {
                self.oneshot = Some((OneShot::Stop, 0.0));
            }
        }
        self.was_moving = moving;
        self.was_fast = fast;

        if let Some((kind, ref mut t)) = self.oneshot {
            let len = match kind {
                OneShot::Start => self.start_f.as_ref().map_or(0.0, Animator::length),
                OneShot::Stop => self.stop_f.as_ref().map_or(0.0, Animator::length),
            };
            *t += dt;
            if len <= 1e-4 || *t >= len {
                self.oneshot = None;
            }
        }

        // Smooth speed blend shares.
        let speed_alpha = if dt > 0.0 {
            1.0 - (-dt / 0.12).exp()
        } else {
            1.0
        };
        self.move_share += (target_move - self.move_share) * speed_alpha;
        self.run_share += (target_run - self.run_share) * speed_alpha;

        // Bracket `run` and `walk` layers independently so a sparse high-speed
        // run pack (e.g. `run_f` only) never falls back to a slow `walk_l/r`
        // clip at sprint speed.
        let run_avail: [bool; DIR_COUNT] = std::array::from_fn(|i| self.run[i].is_some());
        let walk_avail: [bool; DIR_COUNT] = std::array::from_fn(|i| self.walk[i].is_some());
        let (r_dirs, r_cnt) = bracket_directions(self.rel_dir, run_avail);
        let (w_dirs, w_cnt) = bracket_directions(self.rel_dir, walk_avail);
        self.run_dirs = r_dirs;
        self.run_dir_count = r_cnt;
        self.walk_dirs = w_dirs;
        self.walk_dir_count = w_cnt;

        // Never blend a forward-only `run_f` clip into a backward walk when
        // the run layer's authored direction opposes `rel_dir` (> 105°..118°).
        let run_raw_err = layer_raw_gap(self.rel_dir, &self.run_dirs[..self.run_dir_count]).abs();
        let run_dir_ok = if w_cnt > 0 {
            let lo = 105.0_f32.to_radians();
            let hi = 118.0_f32.to_radians();
            if run_raw_err <= lo {
                1.0
            } else if run_raw_err >= hi {
                0.0
            } else {
                1.0 - (run_raw_err - lo) / (hi - lo)
            }
        } else {
            1.0
        };
        self.effective_run_share = match (w_cnt > 0, r_cnt > 0) {
            (true, true) => self.run_share * run_dir_ok,
            (false, true) => 1.0,
            (true, false) => 0.0,
            (false, false) => 0.0,
        };

        // UE5-style Orientation Warping: compute the angular gap between the
        // desired travel direction and each active layer's authored direction.
        // Taper smoothly to 0 while yielding into `BOTH_RUNBACK1`.
        let run_gap = layer_warp_gap(self.rel_dir, &self.run_dirs[..self.run_dir_count]);
        let walk_gap = layer_warp_gap(self.rel_dir, &self.walk_dirs[..self.walk_dir_count]);
        let raw_warp = if yield_backpedal {
            0.0
        } else {
            walk_gap * (1.0 - self.effective_run_share) + run_gap * self.effective_run_share
        };
        let target_warp = raw_warp * self.move_share * self.weight;
        let warp_alpha = if dt > 0.0 {
            1.0 - (-dt / 0.08).exp()
        } else {
            1.0
        };
        self.warp_rad += (target_warp - self.warp_rad) * warp_alpha;
        let target_idle_lead = if !moving && !yield_backpedal {
            wrap_deg(motion.view_deg - next_face)
                .to_radians()
                .clamp(-0.55, 0.55)
                * (1.0 - self.move_share)
                * self.weight
        } else {
            0.0
        };
        self.idle_lead_rad += (target_idle_lead - self.idle_lead_rad) * warp_alpha;
        // Subtle UE5 GASP-style athletic upper-torso counterbalance roll (±4.2°)
        // during fast lateral strafing: tilts upper shoulders slightly opposite
        // to the lateral push while preserving `loco_weight` turn banking.
        let strafe_sin = self.rel_dir.sin();
        let target_strafe_roll = if !yield_backpedal {
            strafe_sin.signum()
                * strafe_sin.abs().powf(1.5)
                * 4.2_f32.to_radians()
                * self.effective_run_share
                * self.move_share
                * self.weight
        } else {
            0.0
        };
        self.strafe_roll_rad += (target_strafe_roll - self.strafe_roll_rad) * warp_alpha;

        // Weighted authored cycle duration and measured ground stride of the
        // currently blended clips.
        let mut len_sum = 0.0f32;
        let mut len_w = 0.0f32;
        let mut stride_sum = 0.0f32;
        let mut stride_w = 0.0f32;
        let walk_layer_w = 1.0 - self.effective_run_share;
        let run_layer_w = self.effective_run_share;
        for &(dir_idx, dw) in &self.walk_dirs[..self.walk_dir_count] {
            let w = dw * walk_layer_w;
            if w > 1e-4
                && let Some(clip) = &self.walk[dir_idx]
            {
                len_sum += clip.length() * w;
                len_w += w;
                let m = self.walk_motion[dir_idx];
                if m.stance_samples >= 4 && m.stride_m >= 0.30 {
                    stride_sum += m.stride_m * w;
                    stride_w += w;
                }
            }
        }
        for &(dir_idx, dw) in &self.run_dirs[..self.run_dir_count] {
            let w = dw * run_layer_w;
            if w > 1e-4
                && let Some(clip) = &self.run[dir_idx]
            {
                len_sum += clip.length() * w;
                len_w += w;
                let m = self.run_motion[dir_idx];
                if m.stance_samples >= 4 && m.stride_m >= 0.30 {
                    stride_sum += m.stride_m * w;
                    stride_w += w;
                }
            }
        }
        let authored_len = if len_w > 1e-4 {
            (len_sum / len_w).max(0.25)
        } else {
            0.75
        };

        // Fallback directional stride heuristic when a clip lacks stance data.
        let fwd_w = self.rel_dir.cos().max(0.0);
        let back_w = (-self.rel_dir.cos()).max(0.0);
        let side_w = self.rel_dir.sin().abs();
        let norm_dir = (fwd_w + back_w + side_w).max(1e-4);
        let fallback_walk =
            (fwd_w * WALK_STRIDE_FWD_M + side_w * WALK_STRIDE_SIDE_M + back_w * WALK_STRIDE_BACK_M)
                / norm_dir;
        let fallback_run =
            (fwd_w * RUN_STRIDE_FWD_M + side_w * RUN_STRIDE_SIDE_M + back_w * RUN_STRIDE_BACK_M)
                / norm_dir;
        let fallback_stride =
            fallback_walk + (fallback_run - fallback_walk) * self.effective_run_share;
        let stride = if stride_w > 1e-4 {
            (stride_sum / stride_w).max(0.35)
        } else {
            fallback_stride
        };

        // Project travel velocity onto the effective (clip + warp) leg axis so
        // phase advancement matches physical foot sweep along the floor.
        let residual_gap = (raw_warp - self.warp_rad).abs();
        let axis_speed = motion.speed * residual_gap.cos().max(0.5);
        if moving && dt > 0.0 {
            let native_cps = 1.0 / authored_len;
            let desired_cps = axis_speed / stride;
            // Calm, direction-aware athletic cadence ceilings (forward <= 1.62,
            // strafe <= 1.48, backpedal <= 1.40 cyc/s). Any residual speed delta
            // is absorbed cleanly by analytical Stride Warping rather than
            // frantic foot turnover.
            let run_max_cps = if dir_cos >= 0.0 {
                cos2 * MAX_CPS_FWD + sin2 * MAX_CPS_SIDE
            } else {
                cos2 * MAX_CPS_BACK + sin2 * MAX_CPS_SIDE
            };
            let walk_max_cps = if dir_cos >= 0.0 {
                cos2 * MAX_CPS_WALK_FWD + sin2 * MAX_CPS_WALK_SIDE
            } else {
                cos2 * MAX_CPS_WALK_BACK + sin2 * MAX_CPS_WALK_SIDE
            };
            let dir_max_cps =
                walk_max_cps + (run_max_cps - walk_max_cps) * self.effective_run_share;
            let max_cps = (native_cps * 1.25).min(dir_max_cps).max(native_cps * 0.70);
            let cps = desired_cps.clamp(native_cps * 0.60, max_cps);
            self.cadence_cps = cps;
            self.phase = (self.phase + cps * dt).rem_euclid(1.0);
            let covered_speed = (stride * cps).max(0.15);
            let raw_stride = (axis_speed / covered_speed).clamp(0.85, 1.32);
            self.stride_scale += (raw_stride - self.stride_scale) * speed_alpha;
        } else if dt > 0.0 {
            self.cadence_cps *= 1.0 - speed_alpha;
            if self.move_share > 0.02 && self.cadence_cps > 0.05 {
                self.phase = (self.phase + self.cadence_cps * dt).rem_euclid(1.0);
            } else {
                self.cadence_cps = 0.0;
            }
            self.stride_scale += (1.0 - self.stride_scale) * speed_alpha;
        }
        if let Some(idle) = &self.idle {
            let len = idle.length().max(1e-3);
            self.idle_at = (self.idle_at + dt).rem_euclid(len);
        }
    }

    /// Facing yaw (game degrees) while directional locomotion owns the body.
    pub fn facing(&self) -> Option<f32> {
        self.facing.filter(|_| self.weight > 0.0)
    }

    /// Current lower-body orientation warp angle in degrees (for telemetry and probes).
    pub fn warp_deg(&self) -> f32 {
        self.warp_rad.to_degrees()
    }

    /// Current overall directional locomotion blend weight (`0..=1`).
    pub fn weight(&self) -> f32 {
        self.weight
    }

    /// Current effective cadence in full 2-step cycles per second.
    pub fn cadence_cps(&self) -> f32 {
        self.cadence_cps
    }

    /// Current analytical stride warp multiplier.
    pub fn stride_scale(&self) -> f32 {
        self.stride_scale
    }

    /// Whether an idle turn-in-place pivot step is currently executing.
    pub fn turning_in_place(&self) -> bool {
        self.turn_step.is_some()
    }

    /// Number of feet currently contact-pinned by `FootLock` (`0..=2`).
    pub fn pinned_feet(&self) -> usize {
        self.foot_lock
            .as_ref()
            .map_or(0, |l| l.pins.iter().filter(|p| p.locked).count())
    }

    /// Weighted clips to lay over the JA pose, matching `Gait::shown()`'s contract.
    pub fn shown(&self) -> Vec<(&Animator, f32, f32)> {
        if self.weight <= 1e-4 {
            return Vec::new();
        }
        let mut raw: Vec<(&Animator, f32, f32)> = Vec::with_capacity(6);

        // Idle contribution (with optional real mocap Turn-in-Place overlay).
        let idle_w = (1.0 - self.move_share) * self.weight;
        if idle_w > 1e-4 {
            let turn_clip = self.turn_step.and_then(|step| {
                let clip = if step.sign > 0.0 {
                    self.turn_l_90.as_ref()
                } else {
                    self.turn_r_90.as_ref()
                }?;
                let u = (step.elapsed / step.duration.max(1e-3)).clamp(0.0, 1.0);
                let s = (PI * u).sin();
                let env = s * s;
                Some((clip, u * clip.length(), env))
            });
            if let Some((clip, at, env)) = turn_clip {
                let base_idle = idle_w * (1.0 - env);
                if base_idle > 1e-4
                    && let Some(idle) = &self.idle
                {
                    raw.push((idle, self.idle_at, base_idle));
                }
                let turn_w = idle_w * env;
                if turn_w > 1e-4 {
                    raw.push((clip, at, turn_w));
                }
            } else if let Some(idle) = &self.idle {
                raw.push((idle, self.idle_at, idle_w));
            }
        }

        // Directional walk/run phase-locked contributions (separate layers).
        let loco_w = self.move_share * self.weight;
        if loco_w > 1e-4 {
            let walk_w = loco_w * (1.0 - self.effective_run_share);
            let run_w = loco_w * self.effective_run_share;
            if walk_w > 1e-4 {
                for &(dir_idx, dw) in &self.walk_dirs[..self.walk_dir_count] {
                    let w = walk_w * dw;
                    if w > 1e-4
                        && let Some(w_clip) = &self.walk[dir_idx]
                    {
                        raw.push((w_clip, self.phase * w_clip.length(), w));
                    }
                }
            }
            if run_w > 1e-4 {
                for &(dir_idx, dw) in &self.run_dirs[..self.run_dir_count] {
                    let w = run_w * dw;
                    if w > 1e-4
                        && let Some(r_clip) = &self.run[dir_idx]
                    {
                        raw.push((r_clip, self.phase * r_clip.length(), w));
                    }
                }
            }
        }

        // Optional start/stop one-shot overlay (smooth bell envelope).
        if let Some((kind, t)) = self.oneshot {
            let clip = match kind {
                OneShot::Start => self.start_f.as_ref(),
                OneShot::Stop => self.stop_f.as_ref(),
            };
            if let Some(clip) = clip {
                let u = (t / clip.length().max(1e-3)).clamp(0.0, 1.0);
                let env = (PI * u).sin().powf(0.75) * 0.65 * self.weight;
                if env > 1e-4 {
                    raw.push((clip, t, env));
                }
            }
        }

        // Convert raw weights into sequential `pose_over` blend factors matching `Gait::shown`.
        let sum: f32 = raw.iter().map(|&(_, _, w)| w).sum();
        let mut laid = (1.0 - sum.min(1.0)).max(0.0);
        let norm = if sum > 1.0 { 1.0 / sum } else { 1.0 };
        let mut out = Vec::with_capacity(raw.len());
        for (anim, at, w) in raw {
            let wn = w * norm;
            laid += wn;
            out.push((anim, at, (wn / laid.max(1e-6)).clamp(0.0, 1.0)));
        }
        out
    }

    /// Applies post-blend view-side corrections in exact order:
    /// 1. UE5-style Orientation Warping + idle upper-body lead + strafe balance.
    /// 2. Backpedal pelvis vertical bob damping (`FloorGuard::damp_pelvis_bob`).
    /// 3. Analytical Stride Warping (forward reach + speed matching) or idle
    ///    Turn-in-Place procedural step lift when no turn mocap clip is bound.
    /// 4. Sub-millimeter floor clearance guard (`FloorGuard`).
    /// 5. World-space stance foot contact pinning (`FootLock` 2-bone leg IK).
    /// 6. Final floor clearance re-check so IK never dips a toe below `z = 0`.
    pub(crate) fn apply_post_pose(
        &mut self,
        root_world: Vec3,
        root_yaw_rad: f32,
        transforms: &mut impl Transforms,
    ) {
        if self.weight <= 1e-4 {
            if let Some(lock) = &mut self.foot_lock {
                lock.reset();
            }
            return;
        }
        if let Some(warp) = &self.orientation_warp {
            warp.apply(self.warp_rad, transforms);
            warp.apply_upper_lead(self.idle_lead_rad, transforms);
            warp.apply_strafe_balance(self.strafe_roll_rad, transforms);
        }
        let mut bob_dz = 0.0f32;
        if let Some(guard) = &self.floor_guard {
            let walk_damp = 0.62 * (1.0 - self.effective_run_share);
            let run_damp = 0.42 * self.effective_run_share;
            let back_extra = (-self.rel_dir.cos()).max(0.0) * 0.20;
            let bob_damp = (walk_damp + run_damp + back_extra).min(0.68)
                * self.move_share
                * self.weight
                * self.weight;
            bob_dz =
                guard.damp_pelvis_bob(&mut self.pelvis_z_avg, bob_damp, self.last_dt, transforms);
        }
        if let Some(lock) = &self.foot_lock {
            let fwd_run_share =
                self.rel_dir.cos().max(0.0) * self.effective_run_share * self.move_share;
            lock.apply_stride_warp(
                self.rel_dir,
                self.stride_scale,
                fwd_run_share,
                self.weight * self.move_share,
                transforms,
            );
            lock.keep_feet_above_floor(
                self.weight * self.weight * self.move_share,
                (-bob_dz).max(0.0) + 0.004,
                transforms,
            );
            // When executing an idle Turn-in-Place step on a pack that lacks a
            // dedicated `turn_l_90`/`turn_r_90` clip, lift and square the boots
            // in an alternating two-step pivot arc so the character never spins
            // rigidly with glued soles.
            if let Some(step) = self.turn_step {
                let has_clip = if step.sign > 0.0 {
                    self.turn_l_90.is_some()
                } else {
                    self.turn_r_90.is_some()
                };
                if !has_clip {
                    let u = (step.elapsed / step.duration.max(1e-3)).clamp(0.0, 1.0);
                    lock.apply_turn_step_lift(
                        step.sign,
                        u,
                        self.weight * (1.0 - self.move_share),
                        transforms,
                    );
                }
            }
        }
        if let Some(guard) = &self.floor_guard {
            guard.enforce(1.0, transforms);
        }
        if let Some(lock) = &mut self.foot_lock {
            let turn_lock_w = if self.turn_step.is_some() {
                self.weight * (1.0 - self.move_share)
            } else {
                0.0
            };
            lock.apply(
                root_world,
                root_yaw_rad,
                self.last_dt,
                (self.weight * self.weight * self.move_share).max(turn_lock_w),
                transforms,
            );
        }
        if let Some(guard) = &self.floor_guard {
            guard.enforce(1.0, transforms);
        }
    }

    /// Prevents post-blend crossfade chord-shortening from dipping either boot
    /// (ankle, heel, or pitched toe) below the model's floor plane (`z = 0`).
    pub(crate) fn enforce_floor(&self, transforms: &mut impl Transforms) {
        if self.weight <= 1e-4 {
            return;
        }
        if let Some(guard) = &self.floor_guard {
            guard.enforce(1.0, transforms);
        }
    }

    /// Telemetry for `dump` (`characters.roster[].dir_loco`).
    pub fn facts(&self) -> Value {
        let mut dirs: BTreeMap<String, f32> = BTreeMap::new();
        for &(i, w) in &self.walk_dirs[..self.walk_dir_count] {
            let ww = w * (1.0 - self.effective_run_share);
            if ww > 1e-3 {
                *dirs.entry(dir_label(i).to_string()).or_insert(0.0) += ww;
            }
        }
        for &(i, w) in &self.run_dirs[..self.run_dir_count] {
            let rw = w * self.effective_run_share;
            if rw > 1e-3 {
                *dirs.entry(dir_label(i).to_string()).or_insert(0.0) += rw;
            }
        }
        json!({
            "weight": self.weight,
            "phase": self.phase,
            "move_share": self.move_share,
            "run_share": self.effective_run_share,
            "rel_dir_deg": self.rel_dir.to_degrees(),
            "warp_deg": self.warp_rad.to_degrees(),
            "stride_scale": self.stride_scale,
            "cadence_cps": self.cadence_cps,
            "turning_in_place": self.turn_step.is_some(),
            "dirs": dirs,
        })
    }
}

/// Returns the signed angular gap from a layer's blended clip direction to `rel_dir`.
fn layer_raw_gap(rel_dir: f32, dirs: &[(usize, f32)]) -> f32 {
    if dirs.is_empty() {
        return 0.0;
    }
    let (mut sx, mut sy) = (0.0f32, 0.0f32);
    for &(i, w) in dirs {
        sx += DIR_ANGLES_RAD[i].cos() * w;
        sy += DIR_ANGLES_RAD[i].sin() * w;
    }
    if sx * sx + sy * sy < 1e-6 {
        return 0.0;
    }
    wrap_rad(rel_dir - sy.atan2(sx))
}

/// Computes the clamped orientation warp angle needed to align a layer's
/// authored clip direction with `rel_dir`. Smoothly tapers to 0 across the
/// rear boundary (`105°..130°`) so hips never snap across `±180°`.
fn layer_warp_gap(rel_dir: f32, dirs: &[(usize, f32)]) -> f32 {
    let gap = layer_raw_gap(rel_dir, dirs);
    let abs_gap = gap.abs();
    let taper_lo = 105.0_f32.to_radians();
    let taper_hi = 130.0_f32.to_radians();
    let taper = if abs_gap <= taper_lo {
        1.0
    } else if abs_gap >= taper_hi {
        0.0
    } else {
        1.0 - (abs_gap - taper_lo) / (taper_hi - taper_lo)
    };
    gap.clamp(-MAX_WARP_RAD, MAX_WARP_RAD) * taper
}

fn dir_label(idx: usize) -> &'static str {
    const NAMES: [&str; DIR_COUNT] = ["f", "fl", "l", "bl", "b", "br", "r", "fr"];
    NAMES.get(idx).copied().unwrap_or("f")
}

/// Finds the two nearest populated directional slots bracketing `angle` around
/// the unit circle and returns their normalized weights.
pub fn bracket_directions(angle: f32, avail: [bool; DIR_COUNT]) -> ([(usize, f32); 2], usize) {
    let populated: Vec<(usize, f32)> = (0..DIR_COUNT)
        .filter(|&i| avail[i])
        .map(|i| (i, DIR_ANGLES_RAD[i]))
        .collect();
    if populated.is_empty() {
        return ([(0, 0.0); 2], 0);
    }
    if populated.len() == 1 {
        return ([(populated[0].0, 1.0), (0, 0.0)], 1);
    }

    // Find closest CCW neighbor (positive angular distance) and closest CW neighbor (negative).
    let mut best_ccw: Option<(usize, f32)> = None;
    let mut best_cw: Option<(usize, f32)> = None;
    for &(idx, a) in &populated {
        let d = wrap_rad(a - angle);
        if d.abs() < 1e-4 {
            return ([(idx, 1.0), (0, 0.0)], 1);
        }
        let ccw = if d >= 0.0 { d } else { d + TAU };
        let cw = if d <= 0.0 { -d } else { TAU - d };
        if best_ccw.is_none_or(|(_, prev)| ccw < prev) {
            best_ccw = Some((idx, ccw));
        }
        if best_cw.is_none_or(|(_, prev)| cw < prev) {
            best_cw = Some((idx, cw));
        }
    }
    match (best_cw, best_ccw) {
        (Some((i_cw, d_cw)), Some((i_ccw, d_ccw))) if i_cw != i_ccw => {
            let span = (d_cw + d_ccw).max(1e-5);
            let w_ccw = (d_cw / span).clamp(0.0, 1.0);
            let w_cw = 1.0 - w_ccw;
            ([(i_cw, w_cw), (i_ccw, w_ccw)], 2)
        }
        (Some((i, _)), _) | (_, Some((i, _))) => ([(i, 1.0), (0, 0.0)], 1),
        (None, None) => ([(0, 0.0); 2], 0),
    }
}

fn wrap_deg(angle: f32) -> f32 {
    (angle + 180.0).rem_euclid(360.0) - 180.0
}

fn wrap_rad(angle: f32) -> f32 {
    let mut a = (angle + PI).rem_euclid(TAU) - PI;
    if a <= -PI {
        a += TAU;
    }
    a
}
