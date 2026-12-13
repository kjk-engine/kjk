//! A humanoid's feet planted on the floor under them: on a slope or a step,
//! each foot is set on the floor under its own ankle and turned to it, the
//! body lowered so the downhill leg reaches without stretching, and each
//! leg bent to its foot (`asset_ja::rig::two_bone`). View only: the sim's
//! box, its skeleton and what its blades cut are untouched.
//!
//! - **Where:** each foot traces the sim's collision straight down at its
//!   ankle, from the hip's height (`TRACE_FROM_M` over the ground the body
//!   stands on, so an uphill foot already sunk into a ramp still finds its
//!   floor above it) to `SHEER_M` under it. Its offset is that floor's
//!   height less the ground's (`ground_lean::on_slope`'s stand: on a level
//!   ledge the box's own height, so a foot over the edge is not pulled
//!   off it). A foot that finds no floor, or one more than `SHEER_M`
//!   below, keeps an offset of none.
//! - **The body:** lowered by the lowest offset (`MOST_DROP_M` at most,
//!   less with a weapon out or crouched, by the caller). The drop is read
//!   before the body is posed (`Feet::lowered`), so a hand's reach for the
//!   sim's blade and a gun's aim, both found from where the body stands,
//!   make up for it (`cast::place`).
//! - **The legs:** each ankle goes up by its offset and the drop, keeping
//!   the clip's own lift of the foot, plus what the foot's tilt needs to
//!   keep its sole on the floor. The knee bends in the leg's own plane,
//!   forward (the way the foot points) when the leg is straight.
//! - **The feet:** each turned from upright toward its floor's up, at most
//!   `MOST_TILT_DEG`, the less the higher the clip lifts the foot
//!   (`TILT_LIFT_M`), so a foot swinging across a step does not twist.
//!   The turn is made in the model's space, never taking the foot node's
//!   own axes for the floor's (ported armour turns its ankles' nodes).
//! - **Easing:** offsets, the feet's tilts, the drop and the share planted
//!   (a body that jumps, rolls or falls lets go; one that lands takes it
//!   again) all ease with a time constant of `EASE_S`.
//!
//! - **The floor:** the rooms' drawn floor (`drawn_floor`) where it is
//!   near the collision's (`DRAWN_NEAR_M`), else the collision's: the
//!   walkmesh is coarser than the drawn ground, and the collision leaves
//!   out drawn floor within a step of it.
//!
//! `KJK_FOOT_PLANT=off` or `KJK_AUDIT_OFF=feet` leaves it out;
//! `KJK_FOOT_PLANT=collision` plants on the collision alone.

use bevy::prelude::*;

use crate::cast::Rest;
use crate::ground_lean::Floor;
use crate::transforms::Transforms;

/// How far (metres) a foot's floor may stand over or under the ground its
/// body stands on: further, the foot goes only so far.
pub const MOST_OFFSET_M: f32 = 0.30;
/// How far (metres) under the ground a foot's floor may be and still be its
/// floor: further, the foot hangs over a drop (a ledge, a walkway's edge)
/// and keeps the ground's height.
pub const SHEER_M: f32 = 0.35;
/// How far (metres) a body is lowered at most out of a fight.
pub const MOST_DROP_M: f32 = 0.25;
/// How far (metres) a body with a weapon out is lowered at most: a visual
/// cap on how low a fighting stance squats on a steep slope. Its reach and
/// aim make up for any drop (`Feet::lowered`).
pub const MOST_DROP_ARMED_M: f32 = 0.15;
/// The share of the drop a crouching body takes, so its folded knees do not
/// fold through its hips.
pub const CROUCH_SHARE: f32 = 0.5;
/// How far (degrees) a foot turns from upright toward its floor at most.
pub const MOST_TILT_DEG: f32 = 30.0;
/// How high (metres) the clip lifts a foot over where it stands at rest
/// before its tilt starts to fade, and from where it has none.
pub const TILT_LIFT_M: (f32, f32) = (0.04, 0.12);
/// The time constant (seconds) everything planted eases with: as the
/// floor lean's (`ground_lean`).
pub const EASE_S: f32 = rules::creatures::ground::EASE_MS / 1000.0;
/// From how far (metres) from the camera a body's feet start to let go of
/// the floor, and from where they are not planted at all.
pub const FADE_M: (f32, f32) = (20.0, 25.0);
/// How far (metres) over the ground a foot's trace starts: clears a 45°
/// walkable slope without catching high overhead tabletops/ledges.
pub const TRACE_FROM_M: f32 = 0.45;
/// How strongly a nearly straight leg's knee leans forward (metres: a leg
/// bent by more than this keeps its own side), as `rig`'s elbow hangs.
const KNEE_HANG_M: f32 = 0.02;
/// How finely (metres) a foot's trace is kept: an ankle that moves less
/// than this across, over ground that moves less up or down, finds the
/// same floor without tracing again.
const CACHE_STEP_M: f32 = 0.02;
/// An offset smaller than this (metres) is none: the sim's box rests a
/// hair over its floor.
const DEADBAND_M: f32 = 0.004;
/// How far (metres) a sole reaches before and behind its ankle: what a foot
/// turned short of its floor (at `MOST_TILT_DEG`, or swinging) needs lifting
/// by so its toe or heel stays out of the floor.
const FOOT_HALF_M: f32 = 0.12;
/// Below this, a share or an offset counts as none (a body settled back).
const SETTLED: f32 = 1e-4;

/// One foot's procedural turn-in-place pivot adjustment in model space.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct StepFoot {
    /// Counter-yaw (radians about +Z) around the body's vertical axis: keeps
    /// planted boots anchored while the hips begin turning, then unwinds
    /// smoothly while lifted.
    pub yaw_rad: f32,
    /// Vertical boot clearance lift (metres, `>= 0`) during a pivot step.
    pub lift_m: f32,
    /// Subtle toe-down pitch (radians, `>= 0`) during swing clearance.
    pub toe_pitch_rad: f32,
}

/// Extra view-side leg adjustments from `loco_weight` composed inside
/// `Feet::plant` so slope planting, landing squash, start/stop stride warping
/// and turn-in-place stepping share one unified two-bone IK solve.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FootAdjust {
    /// Downward pelvis compression (metres, `>= 0`) compensated vertically.
    pub extra_drop: f32,
    /// Fore-aft stride amplitude multiplier (`<= 1.0`; `1.0` leaves the clip untouched).
    pub stride_scale: f32,
    /// Horizontal fore-aft direction in model space for `stride_scale`.
    pub stride_dir: Vec3,
    /// Per-foot (`[left, right]`) turn-in-place pivot state.
    pub steps: [StepFoot; 2],
}

impl Default for FootAdjust {
    fn default() -> Self {
        FootAdjust {
            extra_drop: 0.0,
            stride_scale: 1.0,
            stride_dir: Vec3::Y,
            steps: [StepFoot::default(); 2],
        }
    }
}

impl FootAdjust {
    pub fn is_noop(&self) -> bool {
        self.extra_drop < SETTLED
            && (1.0 - self.stride_scale).abs() < SETTLED
            && self.steps.iter().all(|s| {
                s.yaw_rad.abs() < SETTLED && s.lift_m < SETTLED && s.toe_pitch_rad.abs() < SETTLED
            })
    }
}

/// The legs of a body's model: for each, the nodes from the model's root
/// down to the thigh, and the thigh, shin and foot nodes (`lthigh_g`,
/// `lshin_g`, `lfoot_g`; the right's), each hanging from the one before,
/// with how high the ankle stands over the soles at rest.
#[derive(Debug, Clone)]
pub struct Legs {
    sides: [Leg; 2],
}

#[derive(Debug, Clone)]
struct Leg {
    /// The thigh's ancestors, from the model's root down.
    above: Vec<usize>,
    thigh: usize,
    shin: usize,
    foot: usize,
    /// Metres, the model's space at rest.
    sole: f32,
    /// Rest distance between thigh and ankle (metres, clamped to `>= 0.2`) for
    /// size-independent lift ratios.
    leg_length: f32,
    /// The foot's turn in the model's space at rest.
    foot_rest: Quat,
}

/// The legs' node names, left then right.
const LEG_NODES: [[&str; 3]; 2] = [
    ["lthigh_g", "lshin_g", "lfoot_g"],
    ["rthigh_g", "rshin_g", "rfoot_g"],
];

impl Legs {
    /// The legs of a model whose node `i` is named `names[i]` and stands at
    /// rest as `rest[i]` has it; none for a model without both, each node
    /// hanging from the one before it (a droid's or a beast's legs).
    pub fn of<'a>(names: impl Fn(usize) -> Option<&'a str>, rest: &Rest) -> Option<Legs> {
        let find = |name: &str| {
            (0..rest.len()).find(|&at| names(at).is_some_and(|n| n.eq_ignore_ascii_case(name)))
        };
        let model = |node: usize| -> Transform {
            let mut chain = vec![node];
            while let Some(parent) = chain.last().and_then(|&at| rest.get(at)?.0) {
                chain.push(parent);
            }
            (chain.iter().rev()).fold(Transform::IDENTITY, |above, &at| {
                let (_, translation, rotation) = rest[at];
                above
                    .mul_transform(Transform::from_translation(translation).with_rotation(rotation))
            })
        };
        let leg = |[thigh, shin, foot]: [&str; 3]| -> Option<Leg> {
            let (thigh, shin, foot) = (find(thigh)?, find(shin)?, find(foot)?);
            if rest[shin].0 != Some(thigh) || rest[foot].0 != Some(shin) {
                return None;
            }
            let mut above = Vec::new();
            let mut parent = rest[thigh].0;
            while let Some(at) = parent {
                above.push(at);
                parent = rest[at].0;
            }
            above.reverse();
            let ankle = model(foot);
            let hip = model(thigh);
            Some(Leg {
                above,
                thigh,
                shin,
                foot,
                sole: ankle.translation.z.max(0.0),
                leg_length: hip.translation.distance(ankle.translation).max(0.2),
                foot_rest: ankle.rotation,
            })
        };
        let [left, right] = LEG_NODES;
        Some(Legs {
            sides: [leg(left)?, leg(right)?],
        })
    }
}

/// How far (metres) the drawn floor under a foot (`drawn_floor`) may
/// stand from the collision's for the foot to stand on it: further, it is
/// something else drawn there (a console's top, a ledge's lip) and the foot
/// keeps the collision's floor. The collision leaves out drawn floor
/// within a step of its walkmesh, about 0.46 m; a stair's steps stand up
/// to half a step from its ramp.
pub const DRAWN_NEAR_M: f32 = 0.25;

/// The floor a foot stands on, from the collision's (`collision`) and the
/// rooms' drawn one (`drawn`) under it: the drawn one where it is within
/// `DRAWN_NEAR_M` of the collision's, else the collision's.
pub fn standing_floor(collision: Option<Floor>, drawn: Option<Floor>) -> Option<Floor> {
    match (collision, drawn) {
        (Some(collision), Some(drawn)) if (drawn.z - collision.z).abs() <= DRAWN_NEAR_M => {
            Some(drawn)
        }
        (collision, _) => collision,
    }
}

/// Whether feet stand on the rooms' drawn floors where they are near the
/// collision's (`standing_floor`): not with `KJK_FOOT_PLANT=collision`,
/// which plants them on the collision alone, to compare. Read once.
pub fn on_drawn_floors() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        !std::env::var("KJK_FOOT_PLANT")
            .is_ok_and(|value| value.trim().eq_ignore_ascii_case("collision"))
    })
}

/// Whether feet are planted at all this run: not with `KJK_FOOT_PLANT=off`
/// nor with `feet` among `KJK_AUDIT_OFF`'s layers. Read once.
pub fn enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let off = std::env::var("KJK_FOOT_PLANT").is_ok_and(|value| {
            matches!(
                value.trim().to_ascii_lowercase().as_str(),
                "off" | "0" | "no" | "false"
            )
        });
        !off && !asset_ja::rig::audit_off("feet")
    })
}

/// Whether JA's legs animation `name` stands on its feet as planting takes
/// them: not a knockdown, a get-up or a grapple's fall, a kick, a flip, a
/// jump, a wall run, a roll or a death.
pub fn on_feet(name: &str) -> bool {
    const OFF: &[&str] = &[
        "BOTH_KNOCKDOWN",
        "BOTH_PLAYER_PA_",
        "BOTH_KYLE_",
        "BOTH_A7_KICK_",
        "BOTH_A7_HILT",
        "BOTH_FLIP",
        "BOTH_WALL",
        "BOTH_BUTTERFLY",
        "BOTH_ARIAL",
        "BOTH_CARTWHEEL",
        "BOTH_FJSS",
        "BOTH_FORCELEAP",
        "BOTH_FORCELONGLEAP",
        "BOTH_FORCEWALL",
        "BOTH_JUMP",
        "BOTH_FORCEJUMP",
        "BOTH_INAIR",
        "BOTH_ROLL",
        "BOTH_DEATH",
        "BOTH_DEAD",
        "BOTH_CHOKE",
        "BOTH_SWIM",
        "BOTH_SIT",
        "BOTH_SLEEP",
    ];
    !(name.contains("GETUP") || OFF.iter().any(|off| name.starts_with(off)))
}

/// Scripted/conversation clips (by name) during which a body does not stand on
/// both feet: sitting, meditating on the ground, kneeling, lying, dying,
/// disabled/stunned loops, or rolls. Everything else (talks, greetings, Force
/// powers, grenade/saber throws, scripted swings, dancing) keeps feet planted.
const NON_STANDING_CLIPS: &[&str] = &[
    "animloop01",
    "animloop02",
    "animloop03",
    "animloop04",
    "animloop05",
    "meditatesit",
    "meditate",
    "disablemine",
    "setmine",
    "getfromgnd",
    "kdtlkangry",
    "kdtlksad",
    "collapsestand",
    "dead",
    "dead3",
    "die",
    "cdie",
    "prone",
    "sleep",
    "collapselp",
    "spasm",
    "talkprone",
    "talkpronedie",
    "choke",
    "whirlwind",
    "paralyzed",
    "disabled",
    "diveroll",
];

/// Whether the clip named `name` (a script's or a conversation's) stands on
/// both feet: anything other than cutscene stunt clips (`cut001`…) and
/// `NON_STANDING_CLIPS`.
pub fn standing_clip(name: &str) -> bool {
    let cut = name.len() >= 6
        && name.as_bytes()[..3].eq_ignore_ascii_case(b"cut")
        && name.as_bytes()[3..6].iter().all(u8::is_ascii_digit);
    !cut && !NON_STANDING_CLIPS
        .iter()
        .any(|off| off.eq_ignore_ascii_case(name))
}

/// Whether JA's legs animation `name` is one of its stances on a slope
/// (`LEGS_LEFTUP1`, `LEGS_S1_RUP3`, …): the sim's legs already lift the
/// uphill foot, which planting does itself, so that lift is taken off.
pub fn slope_stance(name: &str) -> bool {
    name.starts_with("LEGS_")
}

/// The share (0 to 1) of planting a body `distance` metres from the camera
/// takes: whole within `FADE_M`'s first, none past its second.
pub fn near_share(distance: f32) -> f32 {
    let (whole, none) = FADE_M;
    ((none - distance) / (none - whole)).clamp(0.0, 1.0)
}

/// The share (0 to 1) of its tilt a foot the clip lifts `lift` metres
/// keeps (`TILT_LIFT_M`), easing out smoothly.
fn stance_share(lift: f32) -> f32 {
    let (from, to) = TILT_LIFT_M;
    let t = ((lift - from) / (to - from)).clamp(0.0, 1.0);
    1.0 - t * t * (3.0 - 2.0 * t)
}

/// `up` turned back toward upright to at most `MOST_TILT_DEG` from it.
fn clamp_tilt(up: Vec3) -> Vec3 {
    let most = MOST_TILT_DEG.to_radians();
    let angle = up.angle_between(Vec3::Z);
    if angle <= most {
        return up;
    }
    Vec3::Z.slerp(up, most / angle).normalize_or(Vec3::Z)
}

/// `value` eased toward `target` over `seconds` with `EASE_S`'s time
/// constant.
fn ease(value: f32, target: f32, seconds: f32) -> f32 {
    value + (target - value) * (1.0 - (-seconds / EASE_S).exp())
}

/// One foot's planting as last eased, and the floor last found under it.
#[derive(Debug, Clone, Copy)]
struct Foot {
    /// World-space floor height (game space, metres) eased for this foot so
    /// walking up/down slopes does not lag behind the body's changing ground.
    floor_z: Option<f32>,
    /// Previous ankle XY (world metres) and traced walkable floor normal, used
    /// to project `floor_z` along continuous slopes before easing.
    slope_at: Option<(bevy::math::Vec2, Vec3)>,
    /// Eased share (0 to 1) of planting currently applied to this foot.
    share: f32,
    /// Its up, game space.
    up: Vec3,
    /// Where its trace was made (`CACHE_STEP_M` steps across and up) and
    /// what it found.
    traced: Option<(IVec3, Option<Floor>)>,
}

impl Default for Foot {
    fn default() -> Self {
        Foot {
            floor_z: None,
            slope_at: None,
            share: 0.0,
            up: Vec3::Z,
            traced: None,
        }
    }
}

/// A body's feet as planted, carried from frame to frame: how far the body
/// is lowered (eased, and toward what), each foot's planting, and when it
/// was last eased (sim ms).
#[derive(Debug, Clone, Default)]
pub struct Feet {
    drop: f32,
    wanted: f32,
    feet: [Foot; 2],
    lowered_ms: Option<f64>,
    planted_ms: Option<f64>,
    /// What the last planting did (`plant`), for the dumps.
    last: Option<Planted>,
    /// Each leg's thigh, shin and foot as the last planting wrote them, and
    /// as they stood before: a node no pose wrote since (one its clip does
    /// not key, `cast::held_nodes`) is put back before it is bent again, so
    /// the bends never add up from frame to frame.
    written: [[Option<(Quat, Quat)>; 3]; 2],
}

/// What `Feet::plant` did, for probes and dumps: how far the body was
/// lowered, each foot's offset and tilt (degrees) as drawn, and how far
/// each ankle was moved (metres).
#[derive(Debug, Clone, Copy, Default, serde::Serialize)]
pub struct Planted {
    pub drop: f32,
    pub offsets: [f32; 2],
    pub tilts: [f32; 2],
    pub moved: [f32; 2],
    /// Unbent animation lifts (`lfoot_g`, `rfoot_g` metres above rest sole)
    /// measured before knee bending.
    #[serde(skip)]
    pub clip_lifts: [f32; 2],
}

impl Feet {
    /// How far (metres) the body is lowered at `ms`: the drop eased toward
    /// what the last planting wanted. Read before the body is posed, so
    /// what is found from where it stands (a reach, an aim) makes up for it.
    pub fn lowered(&mut self, ms: f64) -> f32 {
        let seconds = self
            .lowered_ms
            .map_or(0.0, |was| ((ms - was) / 1000.0).clamp(0.0, 0.25)) as f32;
        self.lowered_ms = Some(ms);
        self.drop = ease(self.drop, self.wanted, seconds);
        if self.drop < SETTLED && self.wanted == 0.0 {
            self.drop = 0.0;
        }
        self.drop
    }

    /// How far (metres) the legs as last planted are lowered for: what a body
    /// not posed this frame stands lowered by, its legs as they were.
    pub fn applied(&self) -> f32 {
        self.last.map_or(0.0, |planted| planted.drop)
    }

    /// Forgets the floors found: a door or a bridge moved.
    pub fn forget(&mut self) {
        for foot in &mut self.feet {
            foot.traced = None;
            foot.slope_at = None;
        }
    }

    /// What the last planting did, for the dumps: none for a body settled
    /// back, its feet not planted.
    pub fn facts(&self) -> serde_json::Value {
        serde_json::to_value(self.last).unwrap_or(serde_json::Value::Null)
    }

    /// Whether nothing is planted, nor easing back.
    pub fn settled(&self) -> bool {
        self.drop == 0.0
            && self.wanted == 0.0
            && self
                .feet
                .iter()
                .all(|foot| foot.share < SETTLED && foot.up.angle_between(Vec3::Z) < SETTLED)
    }

    /// Clears cached planting result when planting did not run this frame.
    pub(crate) fn clear_last(&mut self) {
        self.last = None;
    }

    /// The last unbent clip lifts (`[left, right]` normalized by leg length),
    /// if planted this frame.
    pub fn clip_lifts(&self, legs: &Legs) -> Option<[f32; 2]> {
        self.last.map(|planted| {
            [
                planted.clip_lifts[0] / legs.sides[0].leg_length,
                planted.clip_lifts[1] / legs.sides[1].leg_length,
            ]
        })
    }

    /// Plants the feet of the body `legs` (its nodes `nodes`) at `ms`, its
    /// root drawn at `root` (game space, lowered by `Feet::lowered`) over
    /// the ground at height `ground` (game space, before the drop): `share`
    /// of the way (0 to 1: whether it stands on its feet, how near the
    /// camera), lowering it `most_drop` metres at most. `floor` finds the
    /// walkable floor straight down from a point (game space) to a height,
    /// as the sim traces it. Run after the body is posed (its clips laid),
    /// before its head is turned. `slope` (0 to 1) is how much of the pose
    /// is JA's slope stance (`slope_stance`), whose own lift of the uphill
    /// foot is taken off. A body settled back with a share of none costs
    /// nothing.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn plant<T: Transforms>(
        &mut self,
        legs: &Legs,
        nodes: &[Entity],
        (root, ground): (Transform, f32),
        (share, most_drop, slope, adjust): (f32, f32, f32, FootAdjust),
        floor: &mut dyn FnMut(Vec3, f32) -> Option<Floor>,
        ms: f64,
        transforms: &mut T,
    ) -> Option<Planted> {
        // A body planted for the first time (just drawn) has its feet set at
        // once; its drop, read before this frame's pose, is taken whole from
        // the next frame on.
        let first = self.planted_ms.is_none();
        let seconds = self
            .planted_ms
            .map_or(1e3, |was| ((ms - was) / 1000.0).clamp(0.0, 0.25)) as f32;
        self.planted_ms = Some(ms);
        let share = share.clamp(0.0, 1.0);
        let extra_drop = adjust.extra_drop.max(0.0);
        let stride_scale = adjust.stride_scale.clamp(0.30, 1.0);
        let stride_dir = adjust.stride_dir.with_z(0.0).normalize_or(Vec3::Y);
        if share <= 0.0 && adjust.is_noop() && self.settled() {
            self.wanted = 0.0;
            self.last = None;
            return None;
        }
        self.unwrite(legs, nodes, transforms);
        let to_model = root.rotation.inverse();
        let model_up = (to_model * Vec3::Z).normalize_or(Vec3::Z);
        let mut planted = Planted {
            drop: self.drop,
            ..Planted::default()
        };
        let mut wanted_offsets = [0.0f32; 2];
        let mut posed: [Option<Eased>; 2] = [None, None];
        for (side, leg) in legs.sides.iter().enumerate() {
            let Some(chain) = Chain::read(leg, nodes, transforms) else {
                continue;
            };
            let ankle = root.transform_point(chain.ankle.translation);
            // How high the clip lifts the foot over where it stands at rest;
            // a slope stance's lift taken off.
            let lift = chain.ankle.translation.dot(model_up) - leg.sole;
            planted.clip_lifts[side] = lift;
            let lifted = lift * slope.clamp(0.0, 1.0);
            let lift = lift - lifted;
            let foot = &mut self.feet[side];
            let target = if share > 0.0 {
                let key = (Vec3::new(ankle.x, ankle.y, ground) / CACHE_STEP_M)
                    .round()
                    .as_ivec3();
                let found = match foot.traced {
                    Some((at, found)) if at == key => found,
                    _ => {
                        let from = Vec3::new(ankle.x, ankle.y, ground + TRACE_FROM_M);
                        let found = floor(from, ground - SHEER_M - CACHE_STEP_M);
                        foot.traced = Some((key, found));
                        found
                    }
                };
                match found {
                    Some(found) if found.z - ground >= -SHEER_M => {
                        let raw = found.z - ground;
                        let offset = (raw.abs() - DEADBAND_M).max(0.0).copysign(raw);
                        let offset = offset.clamp(-MOST_OFFSET_M, MOST_OFFSET_M);
                        let up = clamp_tilt(found.normal);
                        let tilt = stance_share(lift + adjust.steps[side].lift_m) * share;
                        Some((
                            offset,
                            ground + offset,
                            Vec3::Z.slerp(up, tilt).normalize_or(Vec3::Z),
                            Vec3::Z.slerp(found.normal, share).normalize_or(Vec3::Z),
                            found.normal,
                        ))
                    }
                    _ => None,
                }
            } else {
                None
            };
            let ankle_xy = ankle.truncate();
            let (wanted_offset, floor_z, target_up, floor_up, traced_normal) = match target {
                Some((offset, z, up, floor_up, normal)) => {
                    (offset * share, z, up, floor_up, Some(normal))
                }
                None => (0.0, ground, Vec3::Z, Vec3::Z, None),
            };
            let target_share = if share > 0.0 { share } else { 0.0 };
            foot.share = if first {
                target_share
            } else {
                ease(foot.share, target_share, seconds)
            };
            if share <= 0.0 {
                foot.slope_at = None;
                if foot.share < SETTLED {
                    foot.share = 0.0;
                    foot.floor_z = None;
                }
            } else {
                let slope_dz = match (foot.slope_at, traced_normal) {
                    (Some((was_xy, was_normal)), Some(now_normal))
                        if was_normal.angle_between(now_normal) < 0.1
                            && now_normal.z >= collision::player::WALKABLE_NORMAL_Z =>
                    {
                        let d = ankle_xy - was_xy;
                        -(was_normal.x * d.x + was_normal.y * d.y) / was_normal.z
                    }
                    _ => 0.0,
                };
                foot.slope_at = traced_normal.map(|n| (ankle_xy, n));
                foot.floor_z = Some(match foot.floor_z {
                    Some(was) if !first => ease(was + slope_dz, floor_z, seconds),
                    _ => floor_z,
                });
            }
            let eased = 1.0 - (-seconds / EASE_S).exp();
            foot.up = if first {
                target_up
            } else {
                foot.up.lerp(target_up, eased).normalize_or(Vec3::Z)
            };
            let offset = foot
                .floor_z
                .map_or(0.0, |z| (z - ground).clamp(-MOST_OFFSET_M, MOST_OFFSET_M))
                * foot.share;
            wanted_offsets[side] = wanted_offset;
            posed[side] = Some((chain, offset, foot.up, (lift, lifted), floor_up));
        }
        let lowest = wanted_offsets.into_iter().fold(0.0f32, f32::min);
        self.wanted = (-lowest).clamp(0.0, most_drop.max(0.0));
        for (side, leg) in legs.sides.iter().enumerate() {
            let Some((chain, offset, up, (lift, lifted), floor_up)) = posed[side].take() else {
                continue;
            };
            let step = adjust.steps[side];
            // The sole stays on the floor as the foot turns about its ankle;
            // a foot turned short of its floor lifts its toe or heel clear.
            let short = up.angle_between(floor_up);
            let tilt_lift = leg.sole * (1.0 / up.z.max(0.5) - 1.0)
                + FOOT_HALF_M * short.sin() * stance_share(lift + step.lift_m);
            let warp = (1.0 - stride_scale).abs() >= SETTLED;
            let stride_delta = if warp {
                let along = (chain.ankle.translation - chain.thigh.translation).dot(stride_dir);
                stride_dir * (along * (stride_scale - 1.0))
            } else {
                Vec3::ZERO
            };
            let stride_lift_drop = if warp && lift > 0.0 {
                lift * (1.0 - stride_scale) * 0.45
            } else {
                0.0
            };
            let step_yaw = Quat::from_rotation_z(step.yaw_rad);
            let step_xy_delta = if step.yaw_rad.abs() >= SETTLED {
                let pivot_xy = Vec3::new(chain.ankle.translation.x, chain.ankle.translation.y, 0.0);
                (step_yaw * pivot_xy) - pivot_xy
            } else {
                Vec3::ZERO
            };
            let rise = offset + self.drop + extra_drop + tilt_lift - lifted - stride_lift_drop
                + step.lift_m;
            let tilt = Quat::from_rotation_arc(model_up, (to_model * up).normalize_or(model_up));
            let toe_turn = if step.toe_pitch_rad.abs() >= SETTLED {
                let foot_fwd = (chain.ankle.rotation * leg.foot_rest.inverse()) * Vec3::Y;
                let foot_right = foot_fwd.cross(model_up).normalize_or(Vec3::X);
                Quat::from_axis_angle(foot_right, -step.toe_pitch_rad)
            } else {
                Quat::IDENTITY
            };
            let foot_rot = (tilt * step_yaw * toe_turn).normalize();
            planted.offsets[side] = offset;
            planted.tilts[side] = up.angle_between(Vec3::Z).to_degrees();
            let wanted = chain.ankle.translation + stride_delta + step_xy_delta + model_up * rise;
            if wanted.distance(chain.ankle.translation) < SETTLED
                && foot_rot.angle_between(Quat::IDENTITY) < SETTLED
            {
                continue;
            }
            if let Some(moved) = chain.bend(leg, nodes, (wanted, foot_rot), transforms) {
                planted.moved[side] = moved;
                self.written[side] = chain.written(leg, nodes, transforms);
            }
        }
        if first {
            self.drop = self.wanted;
        }
        self.last = Some(planted);
        Some(planted)
    }
}

/// Reads the posed `[left, right]` foot lifts (normalized by leg length) from
/// unbent humanoid leg transforms when `Feet::plant` was not run.
pub(crate) fn legs_clip_lifts<T: Transforms>(
    legs: &Legs,
    nodes: &[Entity],
    root: Entity,
    transforms: &T,
) -> Option<[f32; 2]> {
    let model_up = transforms.read(root).map_or(Vec3::Z, |t| {
        (t.rotation.inverse() * Vec3::Z).normalize_or(Vec3::Z)
    });
    let mut lifts = [0.0f32; 2];
    for (side, leg) in legs.sides.iter().enumerate() {
        let chain = Chain::read(leg, nodes, transforms)?;
        lifts[side] = (chain.ankle.translation.dot(model_up) - leg.sole) / leg.leg_length;
    }
    Some(lifts)
}

/// A leg as posed, with its foot's planting as eased this frame: its
/// offset (metres), its up (game space), how high the clip lifts it and how
/// much of that lift a slope stance's is (metres), and its floor's up.
type Eased = (Chain, f32, Vec3, (f32, f32), Vec3);

/// A leg as posed, in the model's space: the thigh's parent, the thigh,
/// the shin and the foot (`ankle`), each placed.
struct Chain {
    parent: Transform,
    thigh: Transform,
    shin: Transform,
    ankle: Transform,
    /// The thigh's, shin's and foot's own turns, as read.
    locals: [Quat; 3],
}

impl Feet {
    /// Puts back each leg node no pose wrote since the last planting wrote
    /// it (`written`).
    fn unwrite<T: Transforms>(&mut self, legs: &Legs, nodes: &[Entity], transforms: &mut T) {
        for (leg, written) in legs.sides.iter().zip(&mut self.written) {
            for (&node, was) in [leg.thigh, leg.shin, leg.foot].iter().zip(written) {
                let Some((written, from)) = was.take() else {
                    continue;
                };
                if let Some(t) = nodes.get(node).and_then(|&e| transforms.write(e))
                    && t.rotation == written
                {
                    t.rotation = from;
                }
            }
        }
    }
}

impl Chain {
    /// The thigh's, shin's and foot's turns as they stand now, each with its
    /// turn as this chain read it (`Feet::written`).
    fn written<T: Transforms>(
        &self,
        leg: &Leg,
        nodes: &[Entity],
        transforms: &T,
    ) -> [Option<(Quat, Quat)>; 3] {
        let before = self.locals;
        let now = |node: usize| transforms.read(*nodes.get(node)?).map(|t| t.rotation);
        [leg.thigh, leg.shin, leg.foot]
            .map(now)
            .into_iter()
            .zip(before)
            .map(|(now, before)| now.map(|now| (now, before)))
            .collect::<Vec<_>>()
            .try_into()
            .unwrap_or([None; 3])
    }

    fn read<T: Transforms>(leg: &Leg, nodes: &[Entity], transforms: &T) -> Option<Chain> {
        let local = |at: usize| transforms.read(*nodes.get(at)?).copied();
        let parent = (leg.above.iter()).try_fold(Transform::IDENTITY, |above, &at| {
            Some(above.mul_transform(local(at)?))
        })?;
        let own = [local(leg.thigh)?, local(leg.shin)?, local(leg.foot)?];
        let thigh = parent.mul_transform(own[0]);
        let shin = thigh.mul_transform(own[1]);
        let ankle = shin.mul_transform(own[2]);
        Some(Chain {
            parent,
            thigh,
            shin,
            ankle,
            locals: own.map(|t| t.rotation),
        })
    }

    /// Bends the leg so its ankle comes to `wanted` (the model's space), the
    /// foot keeping its turn in the model's space but for `tilt`: how far
    /// (metres) the ankle moved.
    fn bend<T: Transforms>(
        &self,
        leg: &Leg,
        nodes: &[Entity],
        (wanted, tilt): (Vec3, Quat),
        transforms: &mut T,
    ) -> Option<f32> {
        // A straight leg's knee goes the way its foot points (tracking turn-in-place yaw).
        let forward = (tilt * self.ankle.rotation * leg.foot_rest.inverse()) * Vec3::Y;
        let [first, second] = asset_ja::rig::two_bone(
            [
                self.thigh.translation,
                self.shin.translation,
                self.ankle.translation,
            ],
            wanted,
            forward * KNEE_HANG_M,
            None,
        )?;
        let thigh = (first * self.thigh.rotation).normalize();
        let shin = (second * first * self.shin.rotation).normalize();
        let foot = (tilt * self.ankle.rotation).normalize();
        let set = |transforms: &mut T, at: usize, rotation: Quat| {
            if let Some(t) = nodes.get(at).and_then(|&e| transforms.write(e)) {
                t.rotation = rotation.normalize();
            }
        };
        set(
            transforms,
            leg.thigh,
            self.parent.rotation.inverse() * thigh,
        );
        set(transforms, leg.shin, thigh.inverse() * shin);
        set(transforms, leg.foot, shin.inverse() * foot);
        let moved = Chain::read(leg, nodes, transforms)?;
        Some(moved.ankle.translation.distance(self.ankle.translation))
    }
}
