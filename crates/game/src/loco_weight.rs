//! View-side locomotion weight and inertia for humanoid characters:
//! acceleration pitch, centripetal turn banking, upper-body turn lag, and
//! spring-damped landing/braking compression, with counter-stabilized head
//! horizon tracking.
//!
//! - **Acceleration & braking pitch:** accelerating into a run pitches the
//!   spine forward (`ACCEL_PITCH_DEG`); sustained running keeps an athletic
//!   forward drive (`RUN_PITCH_DEG`); hard deceleration pitches back into a
//!   weighted braking settle.
//! - **Turn banking:** horizontal acceleration in the body's frame (which
//!   naturally combines centripetal turn force `v x omega` and lateral strafe
//!   push-off) banks the spine into the turn (`BANK_ROLL_DEG`).
//! - **Upper-body turn lag:** rapid facing turns induce a brief, damped
//!   counter-twist (`TWIST_DEG`) so the hips lead and the shoulders follow
//!   with mass.
//! - **Landing & stop compression:** touching down after airtime injects a
//!   downward velocity impulse into a vertical pelvis spring (`squash_m`),
//!   paired with a cohesive forward landing-absorption pitch. Hard stops from
//!   a run add a subtle micro-settle (`STOP_SQUASH_M`). The vertical drop
//!   feeds into `foot_plant` so both knees bend via two-bone IK while the feet
//!   stay planted on the floor.
//! - **Head stabilization:** after the spine leans, the head node (`hturn_g`
//!   or `head_g`, above the collar seam) counter-rotates to keep the eyes
//!   level and looking into turns, restored before `head_look::Head::undo` on
//!   the next frame so nothing compounds.
//! - **Discipline:** smoothly eases out during cutscenes, conversations,
//!   first person, ragdolls, rolls, flips, and active saber cuts/locks;
//!   tightens upper-body lean while aiming down sights so sights stay steady.
//!
//! View only: the sim's movement, skeleton and blade traces are untouched.
//! `KJK_LOCO_WEIGHT=off` or `KJK_AUDIT_OFF=loco_weight` disables it.

use std::f32::consts::{PI, TAU};

use asset_ja::rig::audit_off;
use bevy::prelude::*;
use serde_json::{Value, json};

use crate::cast::{Rest, edit, turn_in_model, turn_under};
use crate::foot_plant::{FootAdjust, StepFoot};
use crate::transforms::Transforms;

/// Largest time step (seconds) integrated in one frame. Larger jumps reset the
/// velocity tracker so level loads, pauses and teleports never inject spikes.
const MAX_DT_S: f32 = 0.25;
/// Single-frame horizontal jump (metres) treated as a teleport reset.
const TELEPORT_M: f32 = 2.5;
/// Low-pass time constant (seconds) smoothing finite-differenced acceleration
/// against 125 Hz sim tick quantization.
const ACCEL_SMOOTH_S: f32 = 0.045;
/// Low-pass time constant (seconds) smoothing yaw rate.
const YAW_SMOOTH_S: f32 = 0.040;
/// Low-pass time constant (seconds) smoothing terrain floor normals across
/// faceted ramps and steps.
const FLOOR_SMOOTH_S: f32 = 0.080;
/// Low-pass time constant (seconds) smoothing start/stop stride warping.
const STRIDE_SMOOTH_S: f32 = 0.070;
/// Maximum acceleration magnitude (m/s^2) fed to the lean springs.
const MAX_ACCEL_MPS2: f32 = 18.0;
/// Maximum yaw rate (rad/s) fed to the turn-lag spring.
const MAX_YAW_RATE_RAD_S: f32 = 10.0;
/// Time constant (seconds) for gating the effect in and out cleanly.
const SHARE_EASE_S: f32 = 0.14;
/// Threshold below which spring state snaps cleanly to zero.
const SETTLED: f32 = 1e-4;

/// Acceleration (m/s^2) that produces full acceleration pitch.
const ACCEL_NORM_MPS2: f32 = 11.0;
/// Peak forward pitch from acceleration (degrees; negative is braking back).
const ACCEL_PITCH_DEG: f32 = 8.5;
/// Peak backward pitch during hard braking (degrees).
const BRAKE_PITCH_DEG: f32 = 6.8;
/// Speed (m/s) above which steady athletic forward run lean begins.
const RUN_LEAN_START_MPS: f32 = 1.5;
/// Full running speed (m/s, matching JA's ground run speed in KOTOR metres) for
/// steady run lean.
const RUN_LEAN_FULL_MPS: f32 = 5.4;
/// Steady forward drive lean at full run speed (degrees).
const RUN_PITCH_DEG: f32 = 4.5;
/// Additional forward pitch coupled to landing compression at peak squash.
const LAND_PITCH_DEG: f32 = 6.5;
/// Hard clamp on total spine pitch (degrees, [back, forward]).
const PITCH_CLAMP_DEG: (f32, f32) = (-8.0, 12.5);

/// Lateral acceleration (m/s^2) that produces full turn bank.
const BANK_NORM_MPS2: f32 = 10.5;
/// Peak lateral bank angle into turns and strafes (degrees).
const BANK_ROLL_DEG: f32 = 11.0;
/// Hard clamp on total spine roll (degrees).
const ROLL_CLAMP_DEG: f32 = 12.5;

/// Seconds of yaw-rate lag converted into counter-twist.
const TWIST_LAG_S: f32 = 0.065;
/// Hard clamp on upper-body yaw lag twist (degrees).
const TWIST_CLAMP_DEG: f32 = 8.5;

/// Minimum airtime (seconds) before touchdown triggers landing compression.
const LAND_MIN_AIR_S: f32 = 0.08;
/// Minimum downward landing speed (m/s) before touchdown compresses the body.
const LAND_MIN_SPEED_MPS: f32 = 1.2;
/// Landing speed (m/s) above `LAND_MIN_SPEED_MPS` for maximum compression.
const LAND_FULL_SPEED_MPS: f32 = 7.5;
/// Peak downward pelvis compression on a heavy landing (metres).
const LAND_MAX_SQUASH_M: f32 = 0.11;
/// Hard-stop deceleration threshold (m/s^2) for braking micro-settle.
const STOP_DECEL_START_MPS2: f32 = 3.5;
/// Deceleration range (m/s^2) for full braking micro-settle.
const STOP_DECEL_SPAN_MPS2: f32 = 10.0;
/// Peak downward pelvis micro-settle on a hard stop (metres).
const STOP_SQUASH_M: f32 = 0.032;
/// Maximum total vertical compression (metres).
pub const MAX_SQUASH_M: f32 = 0.12;
/// Share of compression kept while armed, matching `foot_plant`'s discipline.
const ARMED_SQUASH_SHARE: f32 = 0.72;
/// Share of compression kept while crouched, so knees never fold through hips.
const CROUCH_SQUASH_SHARE: f32 = 0.5;

/// Spring tuning `(omega_rad_s, damping_ratio)`.
const PITCH_SPRING: (f32, f32) = (11.0, 0.86);
const ROLL_SPRING: (f32, f32) = (10.5, 0.88);
const TWIST_SPRING: (f32, f32) = (13.0, 0.90);
const SQUASH_SPRING: (f32, f32) = (16.0, 0.80);

/// Spine distribution between lower back (`torso_g`) and chest (`torsoupr_g`).
const LOWER_PITCH_SHARE: f32 = 0.46;
const LOWER_ROLL_SHARE: f32 = 0.48;
const LOWER_TWIST_SHARE: f32 = 0.45;

/// Fraction of spine lean kept on the head (the remainder is counter-rotated
/// out so the eyes stay level and look ahead into turns).
const HEAD_KEEP_PITCH: f32 = 0.35;
const HEAD_KEEP_ROLL: f32 = 0.22;
const HEAD_KEEP_TWIST: f32 = 0.30;

/// Upper-body lean multipliers by combat posture.
const ARMED_UPPER_SCALE: f32 = 0.76;
const AIM_UPPER_SCALE: f32 = 0.30;
const AIM_TWIST_SCALE: f32 = 0.15;

/// Slope posture lean: fraction of terrain slope angle transferred into spine
/// pitch while climbing/descending (moving vs standing), and subtle uphill
/// cross-slope balance bank.
const SLOPE_UP_MOVE_SHARE: f32 = 0.38;
const SLOPE_UP_STAND_SHARE: f32 = 0.15;
const SLOPE_DOWN_MOVE_SHARE: f32 = 0.28;
const SLOPE_DOWN_STAND_SHARE: f32 = 0.12;
const SLOPE_SIDE_SHARE: f32 = 0.15;
const SLOPE_PITCH_CLAMP_DEG: (f32, f32) = (-7.5, 9.5);
const SLOPE_ROLL_CLAMP_DEG: f32 = 3.5;
/// Speed (m/s) over which slope posture ramps from standing balance to moving climb.
const SLOPE_MOVE_SPEED_MPS: f32 = 1.4;

/// Start/stop stride warping: speed (m/s) at which run/walk clips play at full
/// unwarped stride amplitude, and minimum amplitude during slow starts/stops.
const RUN_STRIDE_FULL_MPS: f32 = 4.5;
const RUN_STRIDE_MIN: f32 = 0.35;
const WALK_STRIDE_FULL_MPS: f32 = 1.9;
const WALK_STRIDE_MIN: f32 = 0.45;

/// Procedural turn-in-place stepping constants.
/// Below this horizontal speed (m/s) a grounded character counts as turning in place.
const TURN_STAND_SPEED_MPS: f32 = 0.25;
/// Planted boot counter-yaw threshold (degrees) that triggers a pivot step.
const STEP_TRIGGER_DEG: f32 = 28.0;
/// Smaller threshold (degrees) for the trailing foot to follow and square the stance.
const STEP_FOLLOW_DEG: f32 = 12.0;
/// Maximum planted boot counter-yaw lag (degrees) before clamping.
const MAX_PLANT_LAG_DEG: f32 = 34.0;
/// Duration (seconds) of one normal turn-in-place pivot step (faster during spins).
const STEP_DURATION_S: f32 = 0.34;
const STEP_FAST_DURATION_S: f32 = 0.25;
/// Vertical boot clearance (metres) at the apex of a turn-in-place step.
const STEP_LIFT_M: f32 = 0.036;
/// Subtle toe-down angle (degrees) at the apex of a turn-in-place step.
const STEP_TOE_DEG: f32 = 3.5;
/// Subtle lateral weight-shift roll (degrees) toward the planted pivot foot.
const STEP_SHIFT_ROLL_DEG: f32 = 1.4;
/// Brief pelvis settle dip (metres) when a turn-in-place step plants.
const STEP_PLANT_DIP_M: f32 = 0.004;

/// Whether the current locomotion clip takes running, walking, or stationary strides.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum StrideKind {
    #[default]
    None,
    Walk,
    Run,
}

impl StrideKind {
    /// Classifies JA's legs animation name for start/stop stride warping.
    pub fn of_legs(name: &str) -> StrideKind {
        if name.starts_with("BOTH_RUN") {
            StrideKind::Run
        } else if name.starts_with("BOTH_WALK") || name.starts_with("BOTH_CROUCH1WALK") {
            StrideKind::Walk
        } else {
            StrideKind::None
        }
    }
}

/// Whether JA's legs animation `name` participates in locomotion weight and
/// inertia: every grounded locomotion pose (`foot_plant::on_feet`) plus normal
/// jumps and airtime so `share` stays primed for touchdown absorption (never
/// rolls, flips, knockdowns, kicks, deaths, sitting or sleeping).
pub fn locomotion_anim(name: &str) -> bool {
    crate::foot_plant::on_feet(name)
        || name.starts_with("BOTH_JUMP")
        || name.starts_with("BOTH_FORCEJUMP")
        || name.starts_with("BOTH_INAIR")
}

/// Whether locomotion weight and inertia are enabled this run. Read once.
pub fn enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let off = std::env::var("KJK_LOCO_WEIGHT").is_ok_and(|value| {
            matches!(
                value.trim().to_ascii_lowercase().as_str(),
                "off" | "0" | "no" | "false"
            )
        });
        !off && !audit_off("loco_weight")
    })
}

/// Exact analytical damped harmonic oscillator (`x'' + 2*z*w*x' + w^2*(x - target) = 0`),
/// unconditionally stable for any positive `dt`.
#[derive(Debug, Default, Clone, Copy)]
struct Spring {
    value: f32,
    vel: f32,
}

impl Spring {
    fn step(&mut self, target: f32, dt: f32, (omega, zeta): (f32, f32)) -> f32 {
        if dt <= 0.0 || omega <= 0.0 {
            return self.value;
        }
        let x0 = self.value - target;
        let v0 = self.vel;
        let (x, v) = if zeta < 1.0 - 1e-4 {
            let wd = omega * (1.0 - zeta * zeta).sqrt();
            let decay = (-zeta * omega * dt).exp();
            let (s, c) = (wd * dt).sin_cos();
            let a = x0;
            let b = (v0 + zeta * omega * x0) / wd;
            let x = decay * (a * c + b * s);
            let v = decay * ((b * wd - a * zeta * omega) * c - (a * wd + b * zeta * omega) * s);
            (x, v)
        } else if zeta > 1.0 + 1e-4 {
            let root = omega * (zeta * zeta - 1.0).sqrt();
            let r1 = -omega * zeta + root;
            let r2 = -omega * zeta - root;
            let c1 = (v0 - r2 * x0) / (r1 - r2);
            let c2 = x0 - c1;
            let e1 = (r1 * dt).exp();
            let e2 = (r2 * dt).exp();
            let x = c1 * e1 + c2 * e2;
            let v = c1 * r1 * e1 + c2 * r2 * e2;
            (x, v)
        } else {
            let decay = (-omega * dt).exp();
            let a = x0;
            let b = v0 + omega * x0;
            let x = decay * (a + b * dt);
            let v = decay * (b - omega * (a + b * dt));
            (x, v)
        };
        self.value = target + x;
        self.vel = v;
        if self.value.abs() < SETTLED && self.vel.abs() < SETTLED && target.abs() < SETTLED {
            self.value = 0.0;
            self.vel = 0.0;
        }
        self.value
    }

    fn reset(&mut self) {
        self.value = 0.0;
        self.vel = 0.0;
    }

    fn settled(&self) -> bool {
        self.value.abs() < SETTLED && self.vel.abs() < SETTLED
    }
}

/// Shortest signed angular difference `to - from` in `(-PI, PI]`.
fn wrap_pi(angle: f32) -> f32 {
    let mut a = (angle + PI).rem_euclid(TAU) - PI;
    if a <= -PI {
        a += TAU;
    }
    a
}

/// What one frame's update reads from the body's snapshot and pose state.
#[derive(Debug, Clone, Copy)]
pub struct Sample {
    /// Body position (game space, metres).
    pub position: Vec3,
    /// Body velocity (game space, m/s).
    pub velocity: Vec3,
    /// Body facing yaw (radians, game space: 0 is +X, PI/2 is +Y).
    pub facing_rad: f32,
    /// Whether the sim considers the body grounded this frame.
    pub on_ground: bool,
    /// Whether locomotion weight is allowed at all (alive, on feet, not in a
    /// cutscene/conversation/roll/flip/grapple/first-person).
    pub active: bool,
    /// Distance fade share (0..=1, matching `foot_plant::near_share`).
    pub near: f32,
    /// Whether the character currently holds a weapon out.
    pub armed: bool,
    /// Whether the character is crouched.
    pub crouched: bool,
    /// Blaster aim raise share (0..=1).
    pub raise_share: f32,
    /// Whether a saber move is actively cutting, locked, or guarding.
    pub saber_locked: bool,
    /// Whether vertical pelvis compression can be absorbed by `foot_plant`.
    pub can_squash: bool,
    /// Walkable ground surface normal (game space, unit vector; `None` = level/airborne).
    pub floor_normal: Option<Vec3>,
    /// Current locomotion stride family for start/stop stride warping.
    pub stride_kind: StrideKind,
    /// Current view time (ms).
    pub ms: f64,
}

/// Resolved spine turns (radians, model space), vertical drop (metres), and
/// leg adjustments for this frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Output {
    /// Forward lean (radians; positive leans +Z toward +Y, i.e. `-X` rotation).
    pub pitch_rad: f32,
    /// Lateral bank (radians; positive leans +Z toward +X, i.e. `+Y` rotation).
    pub roll_rad: f32,
    /// Upper-body yaw lag (radians; positive turns CCW about `+Z`).
    pub twist_rad: f32,
    /// Downward pelvis compression (metres, `>= 0`).
    pub squash_m: f32,
    /// Head stabilization share (0..=1; fades out when aiming down sights).
    pub head_stabilize: f32,
    /// Fore-aft stride amplitude multiplier (`<= 1.0`; `1.0` = unwarped).
    pub stride_scale: f32,
    /// Per-foot (`[left, right]`) turn-in-place pivot adjustments.
    pub steps: [StepFoot; 2],
}

impl Default for Output {
    fn default() -> Self {
        Output {
            pitch_rad: 0.0,
            roll_rad: 0.0,
            twist_rad: 0.0,
            squash_m: 0.0,
            head_stabilize: 0.0,
            stride_scale: 1.0,
            steps: [StepFoot::default(); 2],
        }
    }
}

impl Output {
    pub fn is_zero(&self) -> bool {
        self.pitch_rad.abs() < SETTLED
            && self.roll_rad.abs() < SETTLED
            && self.twist_rad.abs() < SETTLED
            && self.squash_m.abs() < SETTLED
            && (1.0 - self.stride_scale).abs() < SETTLED
            && self.steps.iter().all(|s| {
                s.yaw_rad.abs() < SETTLED && s.lift_m < SETTLED && s.toe_pitch_rad.abs() < SETTLED
            })
    }
}

/// Two-foot procedural turn-in-place step state machine.
#[derive(Debug, Default, Clone, Copy)]
struct TurnStep {
    /// Per-foot counter-yaw (radians) anchoring planted boots while hips turn.
    foot_yaw: [f32; 2],
    /// Currently swinging foot: `(foot_idx, t_0_to_1, start_yaw)`.
    stepping: Option<(usize, f32, f32)>,
    /// Last foot that completed a step (alternates L -> R -> L during spins).
    last_foot: Option<usize>,
    /// Smooth fade weight (0..=1) so entering/leaving standing never pops.
    weight: f32,
    /// Brief pelvis settle dip (metres) on step touchdown.
    settle_dip: f32,
    /// Lateral balance roll (radians) shifting gently over the pivot foot.
    shift_roll: f32,
}

impl TurnStep {
    fn reset(&mut self) {
        *self = TurnStep::default();
    }

    fn update(
        &mut self,
        delta_yaw: f32,
        yaw_rate: f32,
        standing: bool,
        dt: f32,
    ) -> ([StepFoot; 2], f32, f32) {
        let ease_tau = if standing { 0.06 } else { 0.08 };
        let alpha = 1.0 - (-dt / ease_tau).exp();
        let target_w = if standing { 1.0 } else { 0.0 };
        self.weight += (target_w - self.weight) * alpha;
        if !standing && self.weight < SETTLED {
            self.reset();
            return ([StepFoot::default(); 2], 0.0, 0.0);
        }

        let max_lag = MAX_PLANT_LAG_DEG.to_radians();
        let trigger = STEP_TRIGGER_DEG.to_radians();
        let follow = STEP_FOLLOW_DEG.to_radians();

        if standing {
            let step_dy = delta_yaw.clamp(-0.5, 0.5);
            for foot in 0..2 {
                if self.stepping.is_none_or(|(active, _, _)| active != foot) {
                    self.foot_yaw[foot] = (self.foot_yaw[foot] - step_dy).clamp(-max_lag, max_lag);
                }
            }

            if let Some((foot, mut t, start_yaw)) = self.stepping {
                let fast = ((yaw_rate.abs() - 1.5) / 2.5).clamp(0.0, 1.0);
                let dur = STEP_DURATION_S + (STEP_FAST_DURATION_S - STEP_DURATION_S) * fast;
                t += dt / dur;
                if t >= 1.0 {
                    self.foot_yaw[foot] = 0.0;
                    self.stepping = None;
                    self.last_foot = Some(foot);
                    self.settle_dip = STEP_PLANT_DIP_M;
                } else {
                    let s = t * t * (3.0 - 2.0 * t);
                    self.foot_yaw[foot] = start_yaw * (1.0 - s);
                    self.stepping = Some((foot, t, start_yaw));
                }
            }

            if self.stepping.is_none() {
                let l_abs = self.foot_yaw[0].abs();
                let r_abs = self.foot_yaw[1].abs();
                let peak = l_abs.max(r_abs);
                if peak >= trigger {
                    let foot = match self.last_foot {
                        Some(prev) if self.foot_yaw[1 - prev].abs() >= follow => 1 - prev,
                        _ => {
                            // Turning left (foot_yaw < 0) leads with left foot (0);
                            // turning right (foot_yaw > 0) leads with right foot (1).
                            let avg = 0.5 * (self.foot_yaw[0] + self.foot_yaw[1]);
                            usize::from(avg > 0.0)
                        }
                    };
                    self.stepping = Some((foot, 0.0, self.foot_yaw[foot]));
                } else if yaw_rate.abs() < 0.2 {
                    // Finish squaring the trailing foot if one foot already stepped.
                    let diff = (self.foot_yaw[0] - self.foot_yaw[1]).abs();
                    if diff >= follow && peak >= follow {
                        let foot = usize::from(r_abs > l_abs);
                        self.stepping = Some((foot, 0.0, self.foot_yaw[foot]));
                    } else {
                        let relax = 1.0 - (-dt / 0.22).exp();
                        for fy in &mut self.foot_yaw {
                            *fy *= 1.0 - relax;
                            if fy.abs() < SETTLED {
                                *fy = 0.0;
                            }
                        }
                    }
                }
            }
        }

        let dip_decay = 1.0 - (-dt / 0.07).exp();
        self.settle_dip *= 1.0 - dip_decay;
        if self.settle_dip < SETTLED {
            self.settle_dip = 0.0;
        }

        let target_shift = match self.stepping {
            Some((foot, t, _)) => {
                // Left lifted (0) shifts weight right (+); right lifted (1) shifts left (-).
                let dir = if foot == 0 { 1.0 } else { -1.0 };
                dir * (PI * t).sin() * STEP_SHIFT_ROLL_DEG.to_radians()
            }
            None => 0.0,
        };
        let shift_alpha = 1.0 - (-dt / 0.05).exp();
        self.shift_roll += (target_shift - self.shift_roll) * shift_alpha;
        if self.shift_roll.abs() < SETTLED && target_shift == 0.0 {
            self.shift_roll = 0.0;
        }

        let w = self.weight;
        let mut steps = [StepFoot::default(); 2];
        for (i, out) in steps.iter_mut().enumerate() {
            out.yaw_rad = self.foot_yaw[i] * w;
            if let Some((foot, t, _)) = self.stepping
                && foot == i
            {
                let arc = (PI * t).sin().max(0.0);
                out.lift_m = arc.powf(1.2) * STEP_LIFT_M * w;
                out.toe_pitch_rad = arc * STEP_TOE_DEG.to_radians() * w;
            }
        }
        (steps, self.settle_dip * w, self.shift_roll * w)
    }

    fn settled(&self) -> bool {
        self.stepping.is_none()
            && self.foot_yaw.iter().all(|y| y.abs() < SETTLED)
            && self.settle_dip < SETTLED
            && self.shift_roll.abs() < SETTLED
    }
}

/// Per-body locomotion weight and inertia state.
#[derive(Debug)]
pub struct LocoWeight {
    last_ms: Option<f64>,
    last_pos: Vec3,
    last_vel: Vec3,
    last_facing: f32,
    was_on_ground: bool,
    air_time_s: f32,
    air_peak_down_mps: f32,
    accel_world: Vec3,
    yaw_rate: f32,
    floor_normal: Vec3,
    stride_scale: f32,
    share: f32,
    upper_scale: f32,
    pitch: Spring,
    roll: Spring,
    twist: Spring,
    squash: Spring,
    turn_step: TurnStep,
    last_slope_pitch_deg: f32,
    mocap_weight: f32,
    last_output: Output,
    /// Head node rotation as last written by `apply_spine`, and what it held
    /// before, so `undo_head` restores it cleanly before `head_look::Head::undo`.
    head_written: Option<(Entity, Quat, Quat)>,
}

impl Default for LocoWeight {
    fn default() -> Self {
        LocoWeight {
            last_ms: None,
            last_pos: Vec3::ZERO,
            last_vel: Vec3::ZERO,
            last_facing: 0.0,
            was_on_ground: false,
            air_time_s: 0.0,
            air_peak_down_mps: 0.0,
            accel_world: Vec3::ZERO,
            yaw_rate: 0.0,
            floor_normal: Vec3::Z,
            stride_scale: 1.0,
            share: 0.0,
            upper_scale: 1.0,
            pitch: Spring::default(),
            roll: Spring::default(),
            twist: Spring::default(),
            squash: Spring::default(),
            turn_step: TurnStep::default(),
            last_slope_pitch_deg: 0.0,
            mocap_weight: 0.0,
            last_output: Output::default(),
            head_written: None,
        }
    }
}

impl LocoWeight {
    /// Resets tracking state (e.g. on respawn, teleport, or model swap).
    pub fn forget(&mut self) {
        *self = LocoWeight::default();
    }

    /// Reports the active directional mocap blend weight (`0..=1`) so
    /// `loco_weight` does not stack steady running lean, downward head pitch,
    /// or procedural foot warping on top of real mocap locomotion.
    pub fn set_mocap_weight(&mut self, weight: f32) {
        self.mocap_weight = weight.clamp(0.0, 1.0);
    }

    /// Restores the head node rotation written on the previous frame when no
    /// other pose has overwritten it since. Must run before `head_look::Head::undo`.
    pub(crate) fn undo_head<T: Transforms>(&mut self, transforms: &mut T) {
        if let Some((entity, written, from)) = self.head_written.take()
            && transforms
                .read(entity)
                .is_some_and(|t| t.rotation == written)
        {
            edit(transforms, entity, |t| t.rotation = from);
        }
    }

    /// Last frame's applied downward pelvis compression (metres).
    pub fn applied_squash(&self) -> f32 {
        self.last_output.squash_m
    }

    /// Last frame's computed output.
    pub fn output(&self) -> Output {
        self.last_output
    }

    /// Unified leg adjustments for `foot_plant::Feet::plant`.
    pub fn foot_adjust(&self, forward_model: Vec3) -> FootAdjust {
        FootAdjust {
            extra_drop: self.last_output.squash_m,
            stride_scale: self.last_output.stride_scale,
            stride_dir: forward_model,
            steps: self.last_output.steps,
        }
    }

    /// Advances the locomotion springs to `sample.ms` and returns the pose
    /// offsets to apply this frame.
    pub fn step(&mut self, sample: Sample) -> Output {
        let Some(prev_ms) = self.last_ms else {
            self.seed(sample);
            self.last_output = Output::default();
            return self.last_output;
        };
        let dt = ((sample.ms - prev_ms) / 1000.0) as f32;
        if dt <= 0.0 {
            return self.last_output;
        }
        let jumped = sample
            .position
            .truncate()
            .distance(self.last_pos.truncate())
            > TELEPORT_M;
        if dt > MAX_DT_S || jumped {
            self.seed(sample);
            self.pitch.reset();
            self.roll.reset();
            self.twist.reset();
            self.squash.reset();
            self.turn_step.reset();
            self.last_slope_pitch_deg = 0.0;
            self.last_output = Output::default();
            return self.last_output;
        }

        // Update airtime and detect touchdown impulse.
        let mut landing_speed = 0.0f32;
        if !sample.on_ground {
            self.air_time_s += dt;
            let down = (-sample.velocity.z).max(0.0);
            self.air_peak_down_mps = self.air_peak_down_mps.max(down);
        } else {
            if !self.was_on_ground && self.air_time_s >= LAND_MIN_AIR_S {
                landing_speed = self.air_peak_down_mps;
            }
            self.air_time_s = 0.0;
            self.air_peak_down_mps = 0.0;
        }

        // Filtered world horizontal acceleration, facing yaw rate, and floor normal.
        let raw_accel = ((sample.velocity - self.last_vel) / dt).with_z(0.0);
        let raw_accel = raw_accel.clamp_length_max(MAX_ACCEL_MPS2);
        let a_alpha = 1.0 - (-dt / ACCEL_SMOOTH_S).exp();
        self.accel_world = self.accel_world.lerp(raw_accel, a_alpha);

        let delta_yaw = wrap_pi(sample.facing_rad - self.last_facing);
        let raw_yaw_rate = (delta_yaw / dt).clamp(-MAX_YAW_RATE_RAD_S, MAX_YAW_RATE_RAD_S);
        let y_alpha = 1.0 - (-dt / YAW_SMOOTH_S).exp();
        self.yaw_rate += (raw_yaw_rate - self.yaw_rate) * y_alpha;

        let target_normal = sample
            .floor_normal
            .filter(|n| sample.on_ground && n.z > 0.5 && n.is_finite())
            .map_or(Vec3::Z, |n| n.normalize_or(Vec3::Z));
        let f_alpha = 1.0 - (-dt / FLOOR_SMOOTH_S).exp();
        self.floor_normal = self
            .floor_normal
            .lerp(target_normal, f_alpha)
            .normalize_or(Vec3::Z);

        self.last_ms = Some(sample.ms);
        self.last_pos = sample.position;
        self.last_vel = sample.velocity;
        self.last_facing = sample.facing_rad;
        self.was_on_ground = sample.on_ground;

        // Smoothly gate overall share and combat posture scale.
        let target_share = if sample.active {
            sample.near.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let gate_alpha = 1.0 - (-dt / SHARE_EASE_S).exp();
        self.share += (target_share - self.share) * gate_alpha;
        if self.share < SETTLED && target_share == 0.0 {
            self.share = 0.0;
        }

        let target_upper = if sample.saber_locked {
            0.0
        } else if sample.raise_share > 0.0 {
            let base = if sample.armed { ARMED_UPPER_SCALE } else { 1.0 };
            base + (AIM_UPPER_SCALE - base) * sample.raise_share.clamp(0.0, 1.0)
        } else if sample.armed {
            ARMED_UPPER_SCALE
        } else {
            1.0
        };
        self.upper_scale += (target_upper - self.upper_scale) * gate_alpha;

        // Body-space motion decomposition in game space (facing_rad = 0 is +X,
        // PI/2 is +Y; right = forward x +Z). Independent of whether body.root
        // or the pelvis carries the facing yaw.
        let (sin_f, cos_f) = sample.facing_rad.sin_cos();
        let world_fwd = Vec3::new(cos_f, sin_f, 0.0);
        let world_right = Vec3::new(sin_f, -cos_f, 0.0);
        let v_fwd = sample.velocity.dot(world_fwd);
        let speed = sample.velocity.truncate().length();
        let a_fwd = self.accel_world.dot(world_fwd);
        let a_right = self.accel_world.dot(world_right);

        // Inject landing absorption impulse on grounded touchdown.
        if landing_speed >= LAND_MIN_SPEED_MPS && sample.active && sample.can_squash {
            let severity = ((landing_speed - LAND_MIN_SPEED_MPS) / LAND_FULL_SPEED_MPS)
                .clamp(0.0, 1.0)
                .powf(0.85);
            let cap = self.squash_cap(sample);
            // For a damped spring (omega, zeta=0.8), peak displacement from an
            // initial velocity v0 is roughly v0 / (omega * 2.35).
            let peak = (severity * LAND_MAX_SQUASH_M).min(cap);
            let impulse_vel = peak * SQUASH_SPRING.0 * 2.35;
            self.squash.vel = self.squash.vel.max(impulse_vel);
            // Pair the touchdown dip with a subtle forward chest absorption kick.
            let land_pitch_vel = (severity * LAND_PITCH_DEG).to_radians() * PITCH_SPRING.0 * 1.4;
            self.pitch.vel += land_pitch_vel * self.upper_scale;
        }

        // Procedural turn-in-place stepping when standing still on feet.
        // Disabled while directional mocap drives the lower body so `foot_plant`
        // never fights `dir_loco::FootLock`.
        let standing_turn = sample.active
            && sample.on_ground
            && sample.can_squash
            && self.mocap_weight < 0.5
            && speed < TURN_STAND_SPEED_MPS
            && !sample.saber_locked
            && !sample.crouched;
        let (steps, step_dip_m, step_shift_roll) =
            self.turn_step
                .update(delta_yaw, self.yaw_rate, standing_turn, dt);

        // Start/stop stride warping: shorten fore-aft stride amplitude smoothly
        // whenever ground speed is below the clip's natural pace.
        let target_stride =
            if sample.active && sample.on_ground && sample.can_squash && self.mocap_weight < 0.5 {
                match sample.stride_kind {
                    StrideKind::Run => (speed / RUN_STRIDE_FULL_MPS).clamp(RUN_STRIDE_MIN, 1.0),
                    StrideKind::Walk => (speed / WALK_STRIDE_FULL_MPS).clamp(WALK_STRIDE_MIN, 1.0),
                    StrideKind::None => 1.0,
                }
            } else {
                1.0
            };
        let s_alpha = 1.0 - (-dt / STRIDE_SMOOTH_S).exp();
        self.stride_scale += (target_stride - self.stride_scale) * s_alpha;
        if (1.0 - self.stride_scale).abs() < SETTLED && target_stride == 1.0 {
            self.stride_scale = 1.0;
        }
        let stride_scale = 1.0 + (self.stride_scale - 1.0) * self.share;

        // Compute target angles when grounded and active.
        let mut slope_pitch_deg = 0.0f32;
        let (target_pitch, target_roll, target_twist, target_squash) = if sample.active
            && sample.on_ground
        {
            // Terrain slope posture lean (uphill climbs lean forward, downhill
            // descents brace back, cross-slopes counter-bank gently uphill).
            let nz = self.floor_normal.z.max(0.5);
            let fwd_slope_deg = (-self.floor_normal.dot(world_fwd) / nz).atan().to_degrees();
            let side_slope_deg = (-self.floor_normal.dot(world_right) / nz)
                .atan()
                .to_degrees();
            let move_t = (speed / SLOPE_MOVE_SPEED_MPS).clamp(0.0, 1.0);
            slope_pitch_deg = if fwd_slope_deg >= 0.0 {
                let share =
                    SLOPE_UP_STAND_SHARE + (SLOPE_UP_MOVE_SHARE - SLOPE_UP_STAND_SHARE) * move_t;
                (fwd_slope_deg * share).clamp(0.0, SLOPE_PITCH_CLAMP_DEG.1)
            } else {
                let share = SLOPE_DOWN_STAND_SHARE
                    + (SLOPE_DOWN_MOVE_SHARE - SLOPE_DOWN_STAND_SHARE) * move_t;
                (fwd_slope_deg * share).clamp(SLOPE_PITCH_CLAMP_DEG.0, 0.0)
            };
            let slope_roll_deg = (side_slope_deg * SLOPE_SIDE_SHARE)
                .clamp(-SLOPE_ROLL_CLAMP_DEG, SLOPE_ROLL_CLAMP_DEG);

            // Acceleration / braking pitch (softened under mocap so real
            // locomotion clips don't double-hunch forward on sprint starts).
            let accel_scale = 1.0 - 0.55 * self.mocap_weight;
            let accel_pitch = if a_fwd >= 0.0 {
                (a_fwd / ACCEL_NORM_MPS2).clamp(0.0, 1.0) * ACCEL_PITCH_DEG * accel_scale
            } else {
                (a_fwd / ACCEL_NORM_MPS2).clamp(-1.0, 0.0) * BRAKE_PITCH_DEG * accel_scale
            };
            // Steady forward drive lean at running speed; suppressed under
            // directional mocap whose clips already carry human forward lean.
            let run_t = ((v_fwd - RUN_LEAN_START_MPS) / (RUN_LEAN_FULL_MPS - RUN_LEAN_START_MPS))
                .clamp(0.0, 1.0);
            let drive = ((a_fwd + 4.0) / 3.0).clamp(0.0, 1.0);
            let run_pitch = run_t * run_t * drive * RUN_PITCH_DEG * (1.0 - self.mocap_weight);
            // Couple landing compression to a cohesive forward crouch-absorb pitch.
            let land_pitch =
                (self.squash.value / LAND_MAX_SQUASH_M).clamp(0.0, 1.0) * LAND_PITCH_DEG;
            let pitch = (accel_pitch + run_pitch + land_pitch + slope_pitch_deg)
                .clamp(PITCH_CLAMP_DEG.0, PITCH_CLAMP_DEG.1)
                .to_radians();

            // Lateral turn bank, strafe push-off, cross-slope balance, and pivot-foot shift.
            let roll = ((a_right / BANK_NORM_MPS2).clamp(-1.0, 1.0) * BANK_ROLL_DEG
                + slope_roll_deg
                + step_shift_roll.to_degrees())
            .clamp(-ROLL_CLAMP_DEG, ROLL_CLAMP_DEG)
            .to_radians();

            // Upper-body yaw lag (shoulders trail hips slightly on sharp turns).
            let twist_scale = 1.0 + (AIM_TWIST_SCALE - 1.0) * sample.raise_share.clamp(0.0, 1.0);
            let twist = (-self.yaw_rate * TWIST_LAG_S * twist_scale)
                .clamp(-TWIST_CLAMP_DEG.to_radians(), TWIST_CLAMP_DEG.to_radians());

            // Hard-stop braking micro-settle plus subtle turn-step touchdown settle.
            let stop_squash = if sample.can_squash && a_fwd < -STOP_DECEL_START_MPS2 && speed > 0.35
            {
                let brake =
                    ((-a_fwd - STOP_DECEL_START_MPS2) / STOP_DECEL_SPAN_MPS2).clamp(0.0, 1.0);
                brake * STOP_SQUASH_M
            } else {
                0.0
            };
            (pitch, roll, twist, stop_squash + step_dip_m)
        } else {
            (0.0, 0.0, 0.0, 0.0)
        };
        self.last_slope_pitch_deg = slope_pitch_deg;

        let pitch_val = self.pitch.step(target_pitch, dt, PITCH_SPRING);
        let roll_val = self.roll.step(target_roll, dt, ROLL_SPRING);
        let twist_val = self.twist.step(target_twist, dt, TWIST_SPRING);
        let squash_raw = self.squash.step(target_squash, dt, SQUASH_SPRING);
        // Never rebound upward above the floor.
        if self.squash.value < 0.0 {
            self.squash.value = 0.0;
            if self.squash.vel < 0.0 {
                self.squash.vel = 0.0;
            }
        }

        let upper = self.share * self.upper_scale;
        let squash_cap = self.squash_cap(sample);
        let squash_m = if sample.can_squash {
            (squash_raw.max(0.0) * self.share).clamp(0.0, squash_cap)
        } else {
            0.0
        };

        let pitch_rad = (pitch_val * upper).clamp(
            PITCH_CLAMP_DEG.0.to_radians(),
            PITCH_CLAMP_DEG.1.to_radians(),
        );
        let roll_rad =
            (roll_val * upper).clamp(-ROLL_CLAMP_DEG.to_radians(), ROLL_CLAMP_DEG.to_radians());
        let twist_rad =
            (twist_val * upper).clamp(-TWIST_CLAMP_DEG.to_radians(), TWIST_CLAMP_DEG.to_radians());

        let head_stabilize = (1.0 - sample.raise_share.clamp(0.0, 1.0)) * self.share;

        self.last_output = Output {
            pitch_rad,
            roll_rad,
            twist_rad,
            squash_m,
            head_stabilize,
            stride_scale,
            steps,
        };
        self.last_output
    }

    fn seed(&mut self, sample: Sample) {
        self.last_ms = Some(sample.ms);
        self.last_pos = sample.position;
        self.last_vel = sample.velocity;
        self.last_facing = sample.facing_rad;
        self.was_on_ground = sample.on_ground;
        self.air_time_s = 0.0;
        self.air_peak_down_mps = 0.0;
        self.accel_world = Vec3::ZERO;
        self.yaw_rate = 0.0;
        self.floor_normal = sample
            .floor_normal
            .filter(|n| sample.on_ground && n.z > 0.5 && n.is_finite())
            .map_or(Vec3::Z, |n| n.normalize_or(Vec3::Z));
        self.stride_scale = 1.0;
        self.last_slope_pitch_deg = 0.0;
        self.share = if sample.active {
            sample.near.clamp(0.0, 1.0)
        } else {
            0.0
        };
        self.upper_scale = if sample.saber_locked {
            0.0
        } else if sample.armed {
            ARMED_UPPER_SCALE
        } else {
            1.0
        };
    }

    fn squash_cap(&self, sample: Sample) -> f32 {
        let mut cap = MAX_SQUASH_M;
        if sample.armed {
            cap *= ARMED_SQUASH_SHARE;
        }
        if sample.crouched {
            cap *= CROUCH_SQUASH_SHARE;
        }
        cap
    }

    /// Applies the spine lean (across `spine = [torso_g, torsoupr_g]`) and
    /// counter-stabilizes the head (`head = Some((above, node))`) in model space.
    /// `forward_model` is the horizontal unit vector the character faces in
    /// model space (`Vec3::Y` when `body.root` carries facing, or the rotated
    /// facing vector when JA's pelvis carries it).
    ///
    /// Runs after `head_look::Head::turn` (so `head_look`'s spine straightening
    /// does not attenuate JA poses differently from KOTOR gait) and before
    /// rifle `reaim` / `regrip` (so raised guns stay locked on target).
    pub(crate) fn apply_spine<T: Transforms>(
        &mut self,
        (nodes, rest): (&[Entity], &Rest),
        spine: [Option<usize>; 2],
        forward_model: Vec3,
        head: Option<(&[Entity], Entity)>,
        transforms: &mut T,
    ) {
        self.head_written = None;
        let out = self.last_output;
        if out.pitch_rad.abs() < SETTLED
            && out.roll_rad.abs() < SETTLED
            && out.twist_rad.abs() < SETTLED
        {
            return;
        }
        let fwd = forward_model.with_z(0.0).normalize_or(Vec3::Y);
        let right = fwd.cross(Vec3::Z).normalize_or(Vec3::X);
        let turn_of = |pitch: f32, roll: f32, twist: f32| {
            // Right-hand rule about horizontal `right`: negative angle tilts +Z
            // toward `fwd` (forward lean). Positive angle about `fwd` tilts +Z
            // toward `right` (bank right). Positive angle about +Z twists CCW.
            (Quat::from_rotation_z(twist)
                * Quat::from_axis_angle(fwd, roll)
                * Quat::from_axis_angle(right, -pitch))
            .normalize()
        };

        let applied_spine = match spine {
            [Some(lower), Some(upper)] if lower != upper => {
                let q_lower = turn_of(
                    out.pitch_rad * LOWER_PITCH_SHARE,
                    out.roll_rad * LOWER_ROLL_SHARE,
                    out.twist_rad * LOWER_TWIST_SHARE,
                );
                let q_upper = turn_of(
                    out.pitch_rad * (1.0 - LOWER_PITCH_SHARE),
                    out.roll_rad * (1.0 - LOWER_ROLL_SHARE),
                    out.twist_rad * (1.0 - LOWER_TWIST_SHARE),
                );
                turn_in_model(transforms, (nodes, rest), lower, q_lower);
                turn_in_model(transforms, (nodes, rest), upper, q_upper);
                (q_upper * q_lower).normalize()
            }
            [Some(single), None] | [None, Some(single)] | [Some(single), Some(_)] => {
                let q = turn_of(out.pitch_rad, out.roll_rad, out.twist_rad);
                turn_in_model(transforms, (nodes, rest), single, q);
                q
            }
            [None, None] => return,
        };

        if out.head_stabilize > SETTLED
            && let Some((above, head_node)) = head
            && let Some(from) = transforms.read(head_node).map(|t| t.rotation)
        {
            let head_keep_pitch = HEAD_KEEP_PITCH * (1.0 - self.mocap_weight);
            let keep = turn_of(
                out.pitch_rad * head_keep_pitch,
                out.roll_rad * HEAD_KEEP_ROLL,
                out.twist_rad * HEAD_KEEP_TWIST,
            );
            let full_counter = (keep * applied_spine.inverse()).normalize();
            let counter = Quat::IDENTITY
                .slerp(full_counter, out.head_stabilize.clamp(0.0, 1.0))
                .normalize();
            turn_under(transforms, above, head_node, counter);
            if let Some(written) = transforms.read(head_node).map(|t| t.rotation) {
                self.head_written = Some((head_node, written, from));
            }
        }
    }

    /// Telemetry for `dump` (`characters.roster[].loco_weight`).
    pub fn facts(&self) -> Value {
        json!({
            "pitch_deg": self.last_output.pitch_rad.to_degrees(),
            "roll_deg": self.last_output.roll_rad.to_degrees(),
            "twist_deg": self.last_output.twist_rad.to_degrees(),
            "squash_m": self.last_output.squash_m,
            "slope_pitch_deg": self.last_slope_pitch_deg,
            "stride_scale": self.last_output.stride_scale,
            "turn_step_lift_mm": [
                self.last_output.steps[0].lift_m * 1000.0,
                self.last_output.steps[1].lift_m * 1000.0,
            ],
            "turn_step_yaw_deg": [
                self.last_output.steps[0].yaw_rad.to_degrees(),
                self.last_output.steps[1].yaw_rad.to_degrees(),
            ],
            "share": self.share,
        })
    }

    /// Whether every spring has settled back to rest.
    pub fn settled(&self) -> bool {
        self.pitch.settled()
            && self.roll.settled()
            && self.twist.settled()
            && self.squash.settled()
            && self.turn_step.settled()
            && self.last_output.is_zero()
    }
}
