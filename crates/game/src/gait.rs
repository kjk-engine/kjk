//! A player's body, and a humanoid creature's, out of a fight moves as
//! KOTOR's own characters do: its
//! body's clips (`pause1`, `walk`, `run`, found through its supermodel
//! chain, so a woman's are the female ones) laid over the JA pose that
//! drives it everywhere else.
//!
//! - **When:** alive, its weapons away (`weapons::armed`), no script's
//!   animation playing, and its legs in JA's plain standing (its idle
//!   too), walking or running, forwards or sideways (`BOTH_STAND1`,
//!   `BOTH_STAND1IDLE1`, `BOTH_WALK1`, `BOTH_RUN1`) with the torso going
//!   along (`of_body`): the KOTOR clip of the same. Anything else (going
//!   backwards, a fight, a jump, a roll, a Force move, a Force hand cast
//!   standing) is JA's: KOTOR has no backpedal, and its walk or run
//!   reversed looks wrong, so going backwards shows JA's own backpedal
//!   (`BOTH_WALKBACK1`, `BOTH_RUNBACK1`).
//! - **Facing** (the owner's call): moving, the body turns to the way it
//!   goes, as KOTOR's characters do (KOTOR has no strafing), at
//!   `TURN_DEG_S`. Standing, it faces as JA's legs do (the view, as they
//!   turn to it).
//! - **Blending:** each clip's weight over the JA pose eases to 1 or 0
//!   over `EASE_S`, so going from standing to walking cross-fades the two
//!   clips and leaving the gait fades back into JA's pose; the weights are
//!   laid over the JA pose as one weighted mean (`shown`).
//! - **Timing:** standing plays at its own pace; walking and running
//!   advance by the distance covered, a cycle per stride
//!   (`appearance.2da`'s `walkdist`, `rundist`), so the feet keep to the
//!   floor at any speed.
//!
//! Render only: the sim moves the character, this draws it.

use std::sync::Arc;

use asset_odyssey::anim::AnimationIr;
use sim::motion::Anim;

use crate::scene::Animator;

/// Seconds a clip takes to come in or go out.
const EASE_S: f32 = 0.25;
/// How fast the body turns to where it goes (degrees a second).
const TURN_DEG_S: f32 = 720.0;
/// Within this many degrees of JA's legs, catch-up turning stops.
const CATCH_UP_DEG: f32 = 0.5;
/// Below this (metres a second) the body is not going anywhere to face.
const MOVING: f32 = 0.3;
/// The clips, in `GaitClips::clips` order.
pub const NAMES: [&str; 3] = ["pause1", "walk", "run"];
const PAUSE: usize = 0;
const WALK: usize = 1;
const RUN: usize = 2;

/// A body's gait clips and its strides (metres a walk and a run cycle
/// cover).
#[derive(Clone, Default)]
pub struct GaitClips {
    pub clips: [Option<Arc<AnimationIr>>; 3],
    pub strides: [f32; 2],
}

/// The JA body's animation as a gait clip (its index in `NAMES`), if its
/// legs stand, walk or run plainly forwards and its torso goes along: playing
/// what the legs play, a plain locomotion/idle pose lagging by one sim tick
/// (`motion::Move::carried` / `Move::run`), or a gun's ready pose (drawn as
/// the legs' with the gun away). A torso of its own (a Force hand's hold, a
/// push, a saber swing) is JA's: the clip, over the whole body, would hang its
/// arms.
pub fn of_body(legs: Anim, torso: Anim) -> Option<usize> {
    let along = torso == legs
        || matches!(
            torso,
            Anim::BOTH_STAND1
                | Anim::BOTH_STAND1IDLE1
                | Anim::BOTH_WALK1
                | Anim::BOTH_RUN1
                | Anim::TORSO_WEAPONREADY2
                | Anim::TORSO_WEAPONREADY3
        );
    if !along {
        return None;
    }
    match legs {
        Anim::BOTH_STAND1 | Anim::BOTH_STAND1IDLE1 => Some(PAUSE),
        Anim::BOTH_WALK1 => Some(WALK),
        Anim::BOTH_RUN1 => Some(RUN),
        _ => None,
    }
}

/// How the body moves this frame: metres a second over the floor, the way
/// it goes and the way JA's legs face (game degrees).
#[derive(Debug, Clone, Copy)]
pub struct Motion {
    pub speed: f32,
    pub travel: f32,
    pub legs: f32,
}

/// `weight` moved `step` toward `target`, not past it.
pub fn ease(weight: f32, target: f32, step: f32) -> f32 {
    if weight < target {
        (weight + step).min(target)
    } else {
        (weight - step).max(target)
    }
}

/// How far (seconds) into a walk or run cycle `length` s long, which covers
/// `stride` m, a body moving at `speed` m/s for `seconds` goes: a cycle a
/// stride, so the feet keep to the floor.
pub fn by_stride(speed: f32, seconds: f32, stride: f32, length: f32) -> f32 {
    speed * seconds / stride.max(0.1) * length
}

/// `angle` (degrees) wrapped into −180 to 180.
fn wrap(angle: f32) -> f32 {
    (angle + 180.0).rem_euclid(360.0) - 180.0
}

/// A body's gait: its clips bound to its nodes, each one's weight and how
/// far into it it is.
pub struct Gait {
    clips: [Option<Animator>; 3],
    strides: [f32; 2],
    weights: [f32; 3],
    at: [f32; 3],
    /// Where the body faces (game degrees), turning to where it goes.
    facing: Option<f32>,
    /// True after all gait weights hit zero until `facing` catches up to
    /// JA's `legs_yaw`, so root yaw never snaps on exit.
    catching_up: bool,
    last_ms: Option<f64>,
}

impl Gait {
    /// `clips` bound to the nodes of the body `placed` spawned as.
    pub fn bound(
        placed: &crate::viewer::Placed,
        clips: &GaitClips,
        nodes: &[bevy::prelude::Entity],
    ) -> Box<Gait> {
        let bound = clips.clips.each_ref().map(|clip| {
            clip.as_ref()
                .and_then(|clip| crate::scene::animator(placed, clip, nodes))
        });
        Box::new(Gait::new(bound, clips.strides))
    }

    pub fn new(clips: [Option<Animator>; 3], strides: [f32; 2]) -> Gait {
        Gait {
            clips,
            strides,
            weights: [0.0; 3],
            at: [0.0; 3],
            facing: None,
            catching_up: false,
            last_ms: None,
        }
    }

    /// At `ms`, `wanted` plays (none: JA's pose), the body moving so, pushing
    /// any authored `snd_Footstep` events passed this frame into `heard`.
    /// `catch_up`: unarmed characters smooth root yaw back to `motion.legs`
    /// after gait weights reach zero.
    pub fn follow(
        &mut self,
        wanted: Option<usize>,
        motion: Motion,
        catch_up: bool,
        ms: f64,
        heard: &mut Vec<crate::clip_events::Heard>,
    ) {
        let seconds = self
            .last_ms
            .map_or(0.0, |last| ((ms - last) / 1000.0) as f32);
        self.last_ms = Some(ms);
        let seconds = seconds.clamp(0.0, 0.25);
        if !catch_up {
            self.catching_up = false;
        }
        let wanted = wanted.filter(|&clip| self.clips[clip].is_some());
        let active = self.weights.iter().any(|&w| w > 0.0) || wanted.is_some();
        if !active && !self.catching_up {
            self.facing = Some(motion.legs);
        }
        // Moving, it faces the way it goes; standing or under JA's pose, as
        // JA's legs do.
        let going = wanted.is_some_and(|clip| clip != PAUSE) && motion.speed > MOVING;
        let target = if going { motion.travel } else { motion.legs };
        let facing = self.facing.unwrap_or(target);
        let turn = wrap(target - facing);
        let most = TURN_DEG_S * seconds;
        self.facing = Some(wrap(facing + turn.clamp(-most, most)));
        for (clip, weight) in self.weights.iter_mut().enumerate() {
            let target = if wanted == Some(clip) { 1.0 } else { 0.0 };
            *weight = ease(*weight, target, seconds / EASE_S);
        }
        let still_active = self.weights.iter().any(|&w| w > 0.0);
        self.catching_up = catch_up
            && !still_active
            && self
                .facing
                .is_some_and(|f| wrap(motion.legs - f).abs() > CATCH_UP_DEG);
        let dominant = wanted
            .filter(|&clip| clip == WALK || clip == RUN)
            .or_else(|| {
                [WALK, RUN]
                    .into_iter()
                    .filter(|&clip| self.clips[clip].is_some() && self.weights[clip] >= 0.5)
                    .max_by(|&a, &b| self.weights[a].total_cmp(&self.weights[b]))
            });
        for (clip, at) in self.at.iter_mut().enumerate() {
            let Some(animator) = &self.clips[clip] else {
                continue;
            };
            let length = animator.length().max(1e-3);
            let advance = match clip {
                PAUSE => seconds,
                _ => by_stride(motion.speed, seconds, self.strides[clip - 1], length),
            };
            let before = *at;
            *at = (*at + advance).rem_euclid(length);
            if Some(clip) == dominant && motion.speed > MOVING && advance > 0.0 {
                heard.extend(
                    crate::model_fx::passed(animator.clip(), before, *at)
                        .filter_map(crate::clip_events::Heard::of)
                        .filter(|event| *event == crate::clip_events::Heard::Footstep),
                );
            }
        }
    }

    /// Whether the dominant active locomotion clip carries authored `snd_Footstep`
    /// events so `ambience` should use `ClipSteps` instead of `FootTracker`.
    pub fn has_step_events(&self) -> bool {
        let dominant = [WALK, RUN]
            .into_iter()
            .filter(|&clip| self.clips[clip].is_some() && self.weights[clip] > 0.0)
            .max_by(|&a, &b| self.weights[a].total_cmp(&self.weights[b]));
        dominant.is_some_and(|clip| {
            self.clips[clip].as_ref().is_some_and(|animator| {
                animator.clip().events.iter().any(|(_, name)| {
                    crate::clip_events::Heard::of(name) == Some(crate::clip_events::Heard::Footstep)
                })
            })
        })
    }

    /// Where the body faces (game degrees) while a clip shows or catches up.
    pub fn facing(&self) -> Option<f32> {
        self.facing
            .filter(|_| self.weights.iter().any(|weight| *weight > 0.0) || self.catching_up)
    }

    /// Each clip's weight over the JA pose, by name (for `dump`).
    pub fn facts(&self) -> serde_json::Value {
        NAMES
            .iter()
            .zip(self.weights)
            .filter(|(_, weight)| *weight > 0.0)
            .map(|(name, weight)| (name.to_string(), serde_json::json!(weight)))
            .collect::<serde_json::Map<_, _>>()
            .into()
    }

    /// The clips to lay over the JA pose, in order, each with how far in it
    /// is and the share it takes of what is laid so far: together the
    /// weighted mean of the JA pose and the clips.
    pub fn shown(&self) -> Vec<(&Animator, f32, f32)> {
        let mut laid = (1.0 - self.weights.iter().sum::<f32>()).max(0.0);
        let mut shown = Vec::new();
        for (clip, &weight) in self.weights.iter().enumerate() {
            let Some(animator) = self.clips[clip].as_ref().filter(|_| weight > 0.0) else {
                continue;
            };
            laid += weight;
            shown.push((animator, self.at[clip], weight / laid));
        }
        shown
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn of_body_tolerates_one_tick_locomotion_torso_lag() {
        assert_eq!(of_body(Anim::BOTH_WALK1, Anim::BOTH_STAND1), Some(WALK));
        assert_eq!(
            of_body(Anim::BOTH_WALK1, Anim::BOTH_STAND1IDLE1),
            Some(WALK)
        );
        assert_eq!(of_body(Anim::BOTH_RUN1, Anim::BOTH_WALK1), Some(RUN));
        assert_eq!(of_body(Anim::BOTH_STAND1, Anim::BOTH_WALK1), Some(PAUSE));
        // Upper-body combat/Force poses must still drop gait so JA arms play.
        assert_eq!(
            of_body(Anim::BOTH_WALK1, Anim::BOTH_FORCE_2HANDEDLIGHTNING_HOLD),
            None
        );
        assert_eq!(of_body(Anim::BOTH_RUN1, Anim::TORSO_DROPWEAP1), None);
    }
}
