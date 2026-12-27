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
//! - **The Classic mode:** in `OdysseyNative` the gait draws every looping
//!   clip the animation driver picks (`session::odyssey_anim::select_base_clip`),
//!   armed or not. These include the combat-ready stance (`g2r1`), the
//!   weapon walks and runs (`walkss`, `runss`), the injured stand, walk and
//!   run (`pauseinj`, `walkinj`, `runinj`) and the status loops.
//! - **Facing** (the owner's call): moving, the body turns to the way it
//!   goes, as KOTOR's characters do (KOTOR has no strafing), at
//!   `TURN_DEG_S`. Standing, it faces as JA's legs do (the view, as they
//!   turn to it). In a living area everybody but the players turns as fast
//!   as a person does (`Gait::calm`).
//! - **Blending:** when the wanted clip changes, the new clip fades in and
//!   every other clip fades out over the new clip's own transition time
//!   (`Animator::transition`), as KOTOR's `Gob::PlayAnimation` does. A new
//!   clip starts at the same point of its cycle as the clip it replaces.
//!   Entering the gait from JA's pose, and leaving it for JA's pose, takes
//!   `EASE_S`. KOTOR has no JA pose, so its transition times do not apply
//!   there. A body seen for the first time starts in its clip at full
//!   weight, with no fade from JA's pose. The weights are laid over the JA
//!   pose as one weighted mean (`shown`).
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

/// Seconds the gait takes to take the body over from JA's pose, and to
/// hand it back.
const EASE_S: f32 = 0.25;
/// Upper bound (seconds) on blending from a walk or run into a plain standing
/// pause clip (`pause1`, `pause2`, etc.). KOTOR's MDL pause clips often carry
/// a 0.5–1.0 s `transition`, so capping them prevents a decelerating stride
/// from drifting in slow motion into idle.
const STOP_EASE_S: f32 = 0.24;
/// Minimum blend duration (seconds) when settling from locomotion into a
/// weapon combat ready stance (`g1r1`–`g9r1`, `b1r1`–`b9r1`, `creadyr`),
/// giving the arms and torso a full, smooth transition instead of snapping up.
const COMBAT_STOP_EASE_S: f32 = 0.30;
/// Gentle coast speed (m/s) carried by a fading-out walk or run layer while
/// blending into a standing stance, so the outgoing stride settles naturally
/// instead of freezing rigid mid-step once ground velocity reaches zero.
const STOP_COAST_MPS: f32 = 0.85;
/// How fast the body turns to where it goes (degrees a second).
const TURN_DEG_S: f32 = 720.0;
/// Within this many degrees of JA's legs, catch-up turning stops.
const CATCH_UP_DEG: f32 = 0.5;
/// Below this (metres a second) the body is not going anywhere to face.
const MOVING: f32 = 0.3;
/// The body's own clips, in `GaitClips::clips` order.
pub const NAMES: [&str; 3] = ["pause1", "walk", "run"];
/// The role of a stand clip, and the index of `pause1` in `NAMES`.
pub const PAUSE: usize = 0;
/// The role of a walk clip, and the index of `walk` in `NAMES`.
pub const WALK: usize = 1;
/// The role of a run clip, and the index of `run` in `NAMES`.
pub const RUN: usize = 2;

/// A body's gait clips and its strides (metres a walk and a run cycle
/// cover).
#[derive(Clone, Default)]
pub struct GaitClips {
    pub clips: [Option<Arc<AnimationIr>>; 3],
    pub strides: [f32; 2],
}

/// The JA body's animation as a gait clip (its index in `NAMES`), if its
/// legs stand, walk or run plainly forwards and its torso goes along: playing
/// what the legs play, or a gun's ready pose (drawn as the legs' with the
/// gun away). A torso of its own (a Force hand's hold, a push) is JA's: the
/// clip, over the whole body, would hang its arms.
pub fn of_body(legs: Anim, torso: Anim) -> Option<usize> {
    let along =
        torso == legs || matches!(torso, Anim::TORSO_WEAPONREADY2 | Anim::TORSO_WEAPONREADY3);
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

/// Gait clip selection for `odyssey_native` bodies (Classic KOTOR mode):
/// follows `legs` and actual ground speed directly without rejecting when JA's
/// `torso` carries an armed ready pose or `Move::carried` only updates lower
/// legs, so chasing enemies and moving armed never slide across the floor.
pub fn of_odyssey_body(legs: Anim, speed_mps: f32) -> Option<usize> {
    match legs {
        Anim::BOTH_RUN1 => Some(RUN),
        Anim::BOTH_WALK1 => Some(WALK),
        Anim::BOTH_STAND1 | Anim::BOTH_STAND1IDLE1 | Anim::BOTH_STAND2 => {
            if speed_mps > 2.2 {
                Some(RUN)
            } else if speed_mps > MOVING {
                Some(WALK)
            } else {
                Some(PAUSE)
            }
        }
        _ if speed_mps > 2.2 => Some(RUN),
        _ if speed_mps > MOVING => Some(WALK),
        _ => Some(PAUSE),
    }
}

/// The clip a gait wants to show: what the body does (`role`, one of
/// `PAUSE`, `WALK` and `RUN`) and the clip to show for it. With no clip of
/// its own (`clip` none), the gait shows the body's own clip for the role
/// (`NAMES`).
#[derive(Clone, Copy)]
pub struct Wanted<'a> {
    pub role: usize,
    pub clip: Option<&'a Animator>,
}

impl Wanted<'_> {
    /// The body's own clip for `role`.
    pub fn own(role: usize) -> Wanted<'static> {
        Wanted { role, clip: None }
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

/// Cubic Hermite smoothstep (`0..=1 -> 0..=1`) with zero start/end slope so
/// pose blends ease in and settle cleanly without abrupt angular velocity
/// snaps. For any two complementary linear weights (`w + (1 - w) = 1`),
/// `smoothstep(w) + smoothstep(1 - w) == 1` identically.
#[inline]
pub(crate) fn smoothstep(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Whether `name` is an Odyssey weapon combat ready stance (`g1r1`..`g9r1`,
/// `b1r1`..`b9r1`, or creature `creadyr`).
fn is_ready_stance(name: &str) -> bool {
    if name.eq_ignore_ascii_case("creadyr") {
        return true;
    }
    let bytes = name.as_bytes();
    bytes.len() == 4
        && matches!(bytes[0], b'g' | b'G' | b'b' | b'B')
        && (b'1'..=b'9').contains(&bytes[1])
        && matches!(bytes[2], b'r' | b'R')
        && bytes[3] == b'1'
}

/// How fast (degrees a second) a person who moves at `speed` (metres a
/// second) turns, with `left` degrees to go: faster on the run, and slower
/// near the end.
fn turns_at_most(left: f32, speed: f32) -> f32 {
    const STANDING: f32 = 200.0;
    const PER_MPS: f32 = 80.0;
    const NEAR_END: [f32; 2] = [80.0, 8.0];
    (STANDING + PER_MPS * speed).min(NEAR_END[0] + NEAR_END[1] * left.abs())
}

/// `angle` (degrees) wrapped into −180 to 180.
pub(crate) fn wrap(angle: f32) -> f32 {
    (angle + 180.0).rem_euclid(360.0) - 180.0
}

/// One clip the gait shows: the clip, what it shows the body doing, its
/// weight over the JA pose and how far into it the body is (seconds).
struct Layer {
    clip: Animator,
    role: usize,
    weight: f32,
    at: f32,
}

/// A body's gait: its own clips bound to its nodes, and the clips it shows
/// now, each with its weight and how far into it the body is.
pub struct Gait {
    clips: [Option<Animator>; 3],
    strides: [f32; 2],
    /// The clips shown, oldest first. The wanted clip fades in and the
    /// others fade out. A clip that has faded out is dropped.
    layers: Vec<Layer>,
    /// The fade under way: the name of the clip it fades in (none when JA's
    /// pose comes back) and the seconds it takes. The time is chosen when
    /// the fade starts and kept to its end, so the fade keeps one speed.
    fade: Option<(Option<String>, f32)>,
    /// Where the body faces (game degrees), turning to where it goes.
    facing: Option<f32>,
    /// True after all gait weights hit zero until `facing` catches up to
    /// JA's `legs_yaw`, so root yaw never snaps on exit.
    catching_up: bool,
    last_ms: Option<f64>,
    /// Whether it turns as fast as a person does (`turns_at_most`), as in a
    /// living area, and not as fast as a player's body.
    pub calm: bool,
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
            layers: Vec::new(),
            fade: None,
            facing: None,
            catching_up: false,
            last_ms: None,
            calm: false,
        }
    }

    /// At `ms`, the body's own clip for role `wanted` plays (none: JA's
    /// pose). See `follow_with`.
    #[cfg(feature = "probes")]
    pub fn follow(
        &mut self,
        wanted: Option<usize>,
        motion: Motion,
        catch_up: bool,
        ms: f64,
        heard: &mut Vec<crate::clip_events::Heard>,
    ) {
        self.follow_with(wanted.map(Wanted::own), motion, catch_up, ms, heard);
    }

    /// At `ms`, `wanted` plays (none: JA's pose), the body moving so, pushing
    /// any authored `snd_Footstep` events passed this frame into `heard`.
    /// `catch_up`: unarmed characters smooth root yaw back to `motion.legs`
    /// after gait weights reach zero.
    pub fn follow_with(
        &mut self,
        wanted: Option<Wanted<'_>>,
        motion: Motion,
        catch_up: bool,
        ms: f64,
        heard: &mut Vec<crate::clip_events::Heard>,
    ) {
        let first = self.last_ms.is_none();
        let seconds = self
            .last_ms
            .map_or(0.0, |last| ((ms - last) / 1000.0) as f32);
        self.last_ms = Some(ms);
        let seconds = seconds.clamp(0.0, 0.25);
        if !catch_up {
            self.catching_up = false;
        }
        let shown = self.want(wanted);
        // A body seen for the first time is already in its clip. A fade from
        // JA's pose would need time to pass, and under a held clock (`anim`)
        // none passes, so the body would keep JA's pose, its arms out.
        if first && let Some(index) = shown {
            self.layers[index].weight = 1.0;
        }
        let active = !self.layers.is_empty();
        // One who turns as people do also does so with no clip of its walk: the
        // legs of who begins to run are turned at once.
        if !active && !self.catching_up && !self.calm {
            self.facing = Some(motion.legs);
        }
        // Moving, it faces the way it goes; standing or under JA's pose, as
        // JA's legs do.
        let role = shown.map(|index| self.layers[index].role);
        let going = role.is_some_and(|role| role != PAUSE) && motion.speed > MOVING;
        let target = if going { motion.travel } else { motion.legs };
        let facing = self.facing.unwrap_or(target);
        let turn = wrap(target - facing);
        let most = seconds
            * match self.calm {
                true => turns_at_most(turn, motion.speed),
                false => TURN_DEG_S,
            };
        self.facing = Some(wrap(facing + turn.clamp(-most, most)));
        let ease_s = self.fade_seconds(shown);
        for (index, layer) in self.layers.iter_mut().enumerate() {
            let target = if shown == Some(index) { 1.0 } else { 0.0 };
            layer.weight = ease(layer.weight, target, seconds / ease_s.max(1e-3));
        }
        // A clip that has faded out is dropped. The wanted clip stays, at
        // its new place in the list.
        let (mut index, mut kept, mut kept_shown) = (0, 0, None);
        self.layers.retain(|layer| {
            let is_shown = shown == Some(index);
            index += 1;
            let keep = layer.weight > 0.0 || is_shown;
            if keep {
                kept_shown = kept_shown.or(is_shown.then_some(kept));
                kept += 1;
            }
            keep
        });
        let shown = kept_shown;
        let still_active = !self.layers.is_empty();
        self.catching_up = catch_up
            && !still_active
            && self
                .facing
                .is_some_and(|f| wrap(motion.legs - f).abs() > CATCH_UP_DEG);
        let dominant = shown
            .filter(|&index| self.layers[index].role != PAUSE)
            .or_else(|| self.dominant_step());
        let stopping_to_pause = shown.is_some_and(|index| self.layers[index].role == PAUSE);
        for (index, layer) in self.layers.iter_mut().enumerate() {
            let length = layer.clip.length().max(1e-3);
            let advance = match layer.role {
                PAUSE => seconds,
                role => {
                    let speed = if stopping_to_pause && Some(index) != shown {
                        motion.speed.max(STOP_COAST_MPS * layer.weight)
                    } else {
                        motion.speed
                    };
                    by_stride(speed, seconds, self.strides[role - 1], length)
                }
            };
            let before = layer.at;
            layer.at = (layer.at + advance).rem_euclid(length);
            if Some(index) == dominant && motion.speed > MOVING && advance > 0.0 {
                heard.extend(
                    crate::model_fx::passed(layer.clip.clip(), before, layer.at)
                        .filter_map(crate::clip_events::Heard::of)
                        .filter(|event| *event == crate::clip_events::Heard::Footstep),
                );
            }
        }
    }

    /// The layer of the clip `wanted` names, added at weight 0 if it is not
    /// shown yet. A new clip starts at the same point of its cycle as the
    /// clip that shows most, as KOTOR's `CSWCObject::SetAnimation` starts
    /// it. None when no clip is wanted, or the body has no clip for it.
    fn want(&mut self, wanted: Option<Wanted<'_>>) -> Option<usize> {
        let wanted = wanted?;
        let own = self.clips.get(wanted.role).and_then(Option::as_ref);
        let clip = wanted.clip.or(own)?;
        let found = (self.layers.iter()).position(|layer| layer.clip.name() == clip.name());
        if let Some(index) = found {
            self.layers[index].role = wanted.role;
            return Some(index);
        }
        let at = (self.layers.iter())
            .max_by(|a, b| a.weight.total_cmp(&b.weight))
            .map_or(0.0, |layer| {
                layer.at / layer.clip.length().max(1e-3) * clip.length()
            });
        self.layers.push(Layer {
            clip: clip.clone(),
            role: wanted.role,
            weight: 0.0,
            at,
        });
        Some(self.layers.len() - 1)
    }

    /// The seconds the fade to layer `shown` takes (none: to JA's pose).
    ///
    /// When the wanted clip replaces another clip, it comes in over its own
    /// transition time, and the other clips go out as fast, as in KOTOR.
    /// When it takes the body over from JA's pose, it comes in over
    /// `EASE_S`. With no clip wanted, JA's pose comes back over `EASE_S`
    /// too. The time is chosen on the frame the fade starts and kept until
    /// another clip is wanted. So the fade keeps one speed even when the old
    /// clip reaches weight 0 and is dropped before the new clip shows in full.
    fn fade_seconds(&mut self, shown: Option<usize>) -> f32 {
        let name = shown.map(|index| self.layers[index].clip.name());
        if let Some((fading, seconds)) = &self.fade
            && fading.as_deref() == name
        {
            return *seconds;
        }
        let replaces = (self.layers.iter().enumerate())
            .any(|(index, layer)| shown != Some(index) && layer.weight > 0.0);
        let stopping = shown.is_some_and(|index| self.layers[index].role == PAUSE)
            && (self.layers.iter().enumerate()).any(|(index, layer)| {
                shown != Some(index) && layer.role != PAUSE && layer.weight > 0.0
            });
        let mut seconds = shown
            .filter(|_| replaces)
            .map_or(EASE_S, |index| self.layers[index].clip.transition());
        if stopping {
            if name.is_some_and(is_ready_stance) {
                seconds = seconds.clamp(COMBAT_STOP_EASE_S, 0.35);
            } else {
                seconds = seconds.min(STOP_EASE_S);
            }
        }
        self.fade = Some((name.map(str::to_string), seconds));
        seconds
    }

    /// The walk or run that shows most, at half its weight or more.
    fn dominant_step(&self) -> Option<usize> {
        (self.layers.iter().enumerate())
            .filter(|(_, layer)| layer.role != PAUSE && layer.weight >= 0.5)
            .max_by(|(_, a), (_, b)| a.weight.total_cmp(&b.weight))
            .map(|(index, _)| index)
    }

    /// Whether the dominant active locomotion clip carries authored `snd_Footstep`
    /// events so `ambience` should use `ClipSteps` instead of `FootTracker`.
    pub fn has_step_events(&self) -> bool {
        let dominant = (self.layers.iter())
            .filter(|layer| layer.role != PAUSE && layer.weight > 0.0)
            .max_by(|a, b| a.weight.total_cmp(&b.weight));
        dominant.is_some_and(|layer| {
            layer.clip.clip().events.iter().any(|(_, name)| {
                crate::clip_events::Heard::of(name) == Some(crate::clip_events::Heard::Footstep)
            })
        })
    }

    /// Where the body faces (game degrees) while a clip shows or catches up.
    pub fn facing(&self) -> Option<f32> {
        self.facing
            .filter(|_| self.layers.iter().any(|layer| layer.weight > 0.0) || self.catching_up)
    }

    /// Each clip's weight over the JA pose, by name (for `dump`).
    pub fn facts(&self) -> serde_json::Value {
        (self.layers.iter())
            .filter(|layer| layer.weight > 0.0)
            .map(|layer| {
                (
                    layer.clip.name().to_string(),
                    serde_json::json!(layer.weight),
                )
            })
            .collect::<serde_json::Map<_, _>>()
            .into()
    }

    /// Each clip shown, by name, with its weight over the JA pose.
    pub fn weights(&self) -> impl Iterator<Item = (&str, f32)> {
        (self.layers.iter())
            .filter(|layer| layer.weight > 0.0)
            .map(|layer| (layer.clip.name(), layer.weight))
    }

    /// The clips to lay over the JA pose, in order, each with how far in it
    /// is and the share it takes of what is laid so far: together the
    /// smoothstep-eased weighted mean of the JA pose and the clips.
    pub fn shown(&self) -> Vec<(&Animator, f32, f32)> {
        let total: f32 = self
            .layers
            .iter()
            .map(|layer| smoothstep(layer.weight))
            .sum();
        let mut laid = (1.0 - total).max(0.0);
        let mut shown = Vec::new();
        for layer in self.layers.iter().filter(|layer| layer.weight > 0.0) {
            let weight = smoothstep(layer.weight);
            if weight <= 0.0 {
                continue;
            }
            laid += weight;
            shown.push((&layer.clip, layer.at, weight / laid));
        }
        shown
    }
}
