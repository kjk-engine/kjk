//! View-only Living World Ambient Director and Reactive Contact System (M2).
//!
//! Runs strictly on the presentation side (`Cast::place_all`) with zero effect
//! on simulation state, AI, collision, or co-op determinism:
//! - **Choreographed ambient life:** loads `living-world/modules/<module>/choreography.json`
//!   (+ `scene_dump.json`) when an area loads, driving natural partner
//!   turn-taking, console tinkering, prop inspection, cantina life, and calm
//!   staggered idle accents (never robotically looping 3-second full-body clips).
//! - **Reactive world ("everything reacts to everything"):** detects walking or
//!   sprinting contact between players/companions and idle NPCs to fire
//!   directional shoulder/torso recoils (`bolt_flinch`), annoyed head glares
//!   (`Gaze`), and brief annoyed reactions; also turns nearby bystander heads
//!   toward sudden lightsaber ignitions or nearby combat.
//! - **Instant yield:** returns `Directive::none()` the exact frame an NPC
//!   moves, fights, enters dialogue/cutscene, draws a weapon, or runs a real
//!   script `ActionPlayAnimation`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use bevy::prelude::Vec3;
use sim::SimId;
use sim::combat::Location;
use sim::combat::idle::Acting;

use crate::head_look::{self, Gaze};

use super::schema::{BehaviorPreset, ChoreographyPack, SceneDump, Tone, validate_pack};

// Native KOTOR 1 + TSL `ANIMATION_*` constants (present in `SCRIPTED_CLIPS`).
const ANIM_TLK_NORM: u16 = 5;
const ANIM_TLK_PLEAD: u16 = 6;
const ANIM_TLK_FORCE: u16 = 7;
const ANIM_TLK_LAUGH: u16 = 8;
const ANIM_TLK_SAD: u16 = 9;
const ANIM_GET_MID: u16 = 11;
const ANIM_PAUSE_TIRED: u16 = 12;
const ANIM_PAUSE_DRUNK: u16 = 13;
const ANIM_USE_COMP_LP: u16 = 15;
const ANIM_DANCE: u16 = 16;
const ANIM_WELD: u16 = 25;
const ANIM_TALK_INJ: u16 = 27;
const ANIM_TINKER_KNEEL: u16 = 33;
const ANIM_MEDITATE_SIT: u16 = 35;
const ANIM_SIT_CHAIR: u16 = 36;
const ANIM_SIT_DRINK: u16 = 37;
const ANIM_MEDITATE_STAND: u16 = 46;
// Fire-and-forget one-shots (>= 100: play once cleanly, return to calm pause).
const ANIM_HTURN_L: u16 = 100;
const ANIM_HTURN_R: u16 = 101;
const ANIM_SCRATCH_HEAD: u16 = 102;
const ANIM_BORED: u16 = 103;
const ANIM_SALUTE: u16 = 104;
const ANIM_GREETING: u16 = 106;
const ANIM_USE_COMP: u16 = 113;

/// Horizontal distance (metres) below which a moving actor bumps an idle NPC.
const BUMP_RADIUS_M: f32 = 0.78;
/// Minimum horizontal speed (m/s) of the bumper to trigger a physical bump.
const BUMP_MIN_SPEED_MPS: f32 = 0.55;
/// Cooldown (ms) before the same NPC can be bumped again (prevents stun-lock).
const BUMP_COOLDOWN_MS: f64 = 2400.0;
/// How long (ms) the directional shoulder/chest flinch impulse stays active.
const BUMP_FLINCH_WINDOW_MS: f64 = 450.0;
/// How long (ms) the bumped NPC glares at the bumper.
const BUMP_GLARE_MS: f64 = 1800.0;
/// Radius (metres) within which bystanders glance toward an armed/fighting actor.
const COMMOTION_RADIUS_M: f32 = 7.5;

/// Whether Living World ambient & reactive behavior is enabled this run.
/// Controlled by `KJK_LIVING_WORLD` (`off`/`0`/`no`/`false` disables it).
pub fn enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        !std::env::var("KJK_LIVING_WORLD").is_ok_and(|v| {
            matches!(
                v.trim().to_ascii_lowercase().as_str(),
                "off" | "0" | "no" | "false"
            )
        })
    })
}

/// Per-NPC view-side directives emitted by [`Director`] each frame.
#[derive(Debug, Clone, Default)]
pub struct Directive {
    /// Synthetic idle/reaction animation (only used when real `acting` & `talk`
    /// are both `None`).
    pub acting: Option<Acting>,
    /// Smooth head/neck gaze target (only used when real `talk_look` &
    /// close-player `glancing` are both `None`, except bump glare which
    /// overrides passive glancing).
    pub(crate) gaze: Option<Gaze>,
    /// True when `gaze` comes from a reactive bump glare or combat startle and
    /// should take priority over passive player-passing glance.
    pub urgent_gaze: bool,
    /// Directional bump recoil impulses to append to `bolt_flinch`.
    pub flinches: Vec<(Location, Vec3, f32)>,
}

impl Directive {
    /// World-space target point of `gaze`, if any.
    pub fn gaze_target(&self) -> Option<Vec3> {
        self.gaze.map(|g| g.at)
    }
}

/// Snapshot of one living body passed into [`Director::prepare`] each frame.
#[derive(Debug, Clone, Copy)]
pub struct ActorSample {
    pub id: SimId,
    /// Area instance index for placed creatures (`Kind::Object(Creature, idx)`).
    pub instance_index: Option<usize>,
    pub origin: [f32; 3],
    pub head_world: Vec3,
    pub facing_rad: f32,
    pub is_player_or_party: bool,
    pub armed_or_fighting: bool,
    pub idle_eligible: bool,
}

#[derive(Debug, Clone)]
struct LoadedAssignment {
    npc_id: String,
    preset: BehaviorPreset,
    tone: Option<Tone>,
    partner_instances: Vec<usize>,
    group_seed: u64,
    group_rank: usize,
    group_size: usize,
    target_prop_pos: Option<[f32; 3]>,
}

#[derive(Debug, Clone)]
struct LoadedModule {
    by_instance: BTreeMap<usize, LoadedAssignment>,
}

#[derive(Debug, Clone, Copy)]
struct BumpState {
    at_ms: f64,
    bumper: SimId,
    location: Location,
    way: Vec3,
    reaction_anim: u16,
}

/// View-only Living World runtime attached to `Cast`.
#[derive(Default)]
pub struct Director {
    loaded_module_name: String,
    loaded: Option<LoadedModule>,
    prev_positions: BTreeMap<SimId, ([f32; 3], f64)>,
    bumps: BTreeMap<SimId, BumpState>,
    instance_to_sim: BTreeMap<usize, SimId>,
    heads: BTreeMap<SimId, Vec3>,
    commotion_sources: Vec<(SimId, Vec3)>,
}

impl Director {
    /// Injects an in-memory `SceneDump` + `ChoreographyPack` directly (useful
    /// for deterministic tests and runtime mod packs).
    pub fn load_in_memory(&mut self, scene: &SceneDump, pack: &ChoreographyPack) -> bool {
        let rep = validate_pack(scene, pack);
        if !rep.is_valid() {
            return false;
        }
        self.loaded_module_name = scene.module.to_ascii_lowercase();
        self.loaded = Some(index_pack(scene, pack));
        self.prev_positions.clear();
        self.bumps.clear();
        true
    }

    /// Updates module pack loading, bump detection, and commotion tracking
    /// once per frame before posing bodies.
    pub fn prepare(&mut self, module_name: &str, ms: f64, actors: &[ActorSample]) {
        if !enabled() {
            return;
        }
        let norm_mod = module_name.to_ascii_lowercase();
        if self.loaded_module_name != norm_mod {
            self.loaded_module_name = norm_mod.clone();
            self.loaded = load_module_pack(&norm_mod);
            self.prev_positions.clear();
            self.bumps.clear();
        }

        self.instance_to_sim.clear();
        self.heads.clear();
        self.commotion_sources.clear();

        // Compute horizontal velocities for moving players/party members.
        let mut movers: Vec<(SimId, [f32; 3], Vec3, f32)> = Vec::new();
        for a in actors {
            if let Some(inst) = a.instance_index {
                self.instance_to_sim.insert(inst, a.id);
            }
            self.heads.insert(a.id, a.head_world);
            if a.armed_or_fighting {
                self.commotion_sources.push((a.id, a.head_world));
            }
            if a.is_player_or_party {
                if let Some(&(prev_pos, prev_ms)) = self.prev_positions.get(&a.id) {
                    let dt = ((ms - prev_ms) / 1000.0) as f32;
                    if dt > 0.001 && dt < 0.5 {
                        let vx = (a.origin[0] - prev_pos[0]) / dt;
                        let vy = (a.origin[1] - prev_pos[1]) / dt;
                        let speed = (vx * vx + vy * vy).sqrt();
                        if speed >= BUMP_MIN_SPEED_MPS {
                            movers.push((a.id, a.origin, Vec3::new(vx, vy, 0.0), speed));
                        }
                    }
                }
                self.prev_positions.insert(a.id, (a.origin, ms));
            }
        }

        // Detect player/companion bumps into friendly idle NPCs.
        for npc in actors {
            if !npc.idle_eligible || npc.is_player_or_party {
                continue;
            }
            if let Some(prev) = self.bumps.get(&npc.id)
                && ms - prev.at_ms < BUMP_COOLDOWN_MS
            {
                continue;
            }
            for &(bumper_id, b_pos, b_vel, _speed) in &movers {
                if bumper_id == npc.id {
                    continue;
                }
                let dx = npc.origin[0] - b_pos[0];
                let dy = npc.origin[1] - b_pos[1];
                let dz = (npc.origin[2] - b_pos[2]).abs();
                let dist = (dx * dx + dy * dy).sqrt();
                if dist <= BUMP_RADIUS_M && dz < 1.2 {
                    let away = Vec3::new(dx, dy, 0.0)
                        .try_normalize()
                        .unwrap_or_else(|| b_vel.normalize_or_zero());
                    // Require bumper to be moving roughly toward the NPC (not
                    // walking cleanly away from them).
                    let vel_dir = b_vel.normalize_or_zero();
                    if vel_dir.dot(away) < 0.15 {
                        continue;
                    }
                    let (location, reaction_anim) =
                        classify_bump_side(npc.facing_rad, away, npc.id.0 as u64 ^ (ms as u64));
                    self.bumps.insert(
                        npc.id,
                        BumpState {
                            at_ms: ms,
                            bumper: bumper_id,
                            location,
                            way: (away + vel_dir * 0.4).normalize_or_zero(),
                            reaction_anim,
                        },
                    );
                    break;
                }
            }
        }

        // Expire old bump records cleanly.
        self.bumps
            .retain(|_, b| ms >= b.at_ms && ms - b.at_ms <= BUMP_COOLDOWN_MS);
    }

    /// Computes this frame's view-only Living World directives for one creature.
    pub fn directive(&self, actor: &ActorSample, ms: f64, head_arc: (f32, f32)) -> Directive {
        if !enabled() || !actor.idle_eligible || actor.is_player_or_party {
            return Directive::default();
        }
        let mut out = Directive::default();

        // 1. Reactive bump recoil + glare + annoyed one-shot reaction.
        if let Some(bump) = self.bumps.get(&actor.id) {
            let age = ms - bump.at_ms;
            if age >= 0.0 && age <= BUMP_FLINCH_WINDOW_MS {
                out.flinches
                    .push((bump.location, bump.way, bump.at_ms as f32));
            }
            if age >= 0.0
                && age <= BUMP_GLARE_MS
                && let Some(&bumper_head) = self.heads.get(&bump.bumper)
            {
                out.gaze = Some(Gaze {
                    at: bumper_head,
                    arc: (head_arc.0.max(65.0), head_arc.1),
                    speed: 240.0,
                });
                out.urgent_gaze = true;
            }
            if age >= 120.0 && age <= 1550.0 {
                out.acting = Some(Acting {
                    animation: bump.reaction_anim,
                    since: (bump.at_ms + 120.0) as u64,
                    ms: 1400,
                });
                return out;
            }
        }

        // 2. Nearby commotion / lightsaber ignition glance (within 7.5m).
        if out.gaze.is_none() {
            let my_pos = Vec3::from_array(actor.origin);
            let nearest = self
                .commotion_sources
                .iter()
                .filter(|&&(src_id, _)| src_id != actor.id)
                .filter_map(|&(_, head)| {
                    let d2 = Vec3::new(head.x - my_pos.x, head.y - my_pos.y, 0.0).length_squared();
                    (d2 <= COMMOTION_RADIUS_M * COMMOTION_RADIUS_M).then_some((d2, head))
                })
                .min_by(|a, b| a.0.total_cmp(&b.0));
            if let Some((_, target_head)) = nearest {
                out.gaze = Some(Gaze {
                    at: target_head,
                    arc: head_arc,
                    speed: head_look::TALK_TURN_DEG_S,
                });
                out.urgent_gaze = true;
            }
        }

        // 3. Choreographed module preset (or subtle default idle variety).
        let assigned = actor
            .instance_index
            .and_then(|inst| self.loaded.as_ref()?.by_instance.get(&inst));

        match assigned {
            Some(entry) if entry.preset == BehaviorPreset::DoNotTouch => {
                // Respect safety-locked NPCs for ambient clips (bumps & gaze
                // above still work naturally when idle).
            }
            Some(entry) => {
                let seed = hash_u64(entry.npc_id.as_bytes());
                out.acting = eval_preset_acting(entry, seed, ms);
                if out.gaze.is_none() {
                    out.gaze = self.eval_preset_gaze(entry, head_arc, ms);
                }
            }
            None => {
                // Universal subtle idle variety so un-choreographed rooms still
                // breathe organically rather than freezing like statues.
                let seed = mix64(actor.id.0 as u64 ^ 0x9E37_79B9_7F4A_7C15);
                out.acting = eval_casual_variety(seed, ms);
            }
        }

        out
    }

    fn eval_preset_gaze(
        &self,
        entry: &LoadedAssignment,
        head_arc: (f32, f32),
        ms: f64,
    ) -> Option<Gaze> {
        // Look at active conversation partner (cycling smoothly in trios).
        if !entry.partner_instances.is_empty() {
            let pick = if entry.partner_instances.len() == 1 {
                0
            } else {
                ((ms as u64 / 5500) as usize) % entry.partner_instances.len()
            };
            let partner_inst = entry.partner_instances[pick];
            let partner_sim = *self.instance_to_sim.get(&partner_inst)?;
            let partner_head = *self.heads.get(&partner_sim)?;
            return Some(Gaze {
                at: partner_head,
                arc: head_arc,
                speed: head_look::TALK_TURN_DEG_S,
            });
        }
        // Look toward the prop being worked on / inspected.
        if let Some(prop) = entry.target_prop_pos {
            return Some(Gaze {
                at: Vec3::new(prop[0], prop[1], prop[2] + 0.9),
                arc: head_arc,
                speed: head_look::GLANCE_TURN_DEG_S,
            });
        }
        None
    }
}

/// Classifies which shoulder/side of the NPC was bumped relative to their
/// facing yaw, picking the matching `Location` and annoyed glance clip.
pub fn classify_bump_side(facing_rad: f32, push_way: Vec3, salt: u64) -> (Location, u16) {
    // KOTOR facing: forward is `(-sin(yaw), cos(yaw))` or `(cos(yaw), sin(yaw))`
    // (`at.view[1]` is radians where 0 faces +X; left is +90°).
    let fwd = Vec3::new(facing_rad.cos(), facing_rad.sin(), 0.0);
    let left = Vec3::new(-facing_rad.sin(), facing_rad.cos(), 0.0);
    let side = push_way.dot(left); // >0 means pushed toward left -> struck on right side
    let front = push_way.dot(fwd); // >0 means pushed forward -> struck from behind
    let loc = if front > 0.55 {
        Location::Back
    } else if front < -0.55 {
        Location::Chest
    } else if side > 0.0 {
        Location::ArmRight
    } else {
        Location::ArmLeft
    };
    let reaction = match loc {
        Location::ArmLeft => ANIM_HTURN_L,
        Location::ArmRight => ANIM_HTURN_R,
        _ => {
            if salt & 1 == 0 {
                ANIM_SCRATCH_HEAD
            } else {
                ANIM_HTURN_L
            }
        }
    };
    (loc, reaction)
}

/// Deterministic, non-repetitive state machine turning a `BehaviorPreset` into
/// smooth, naturally paced `Acting` accents layered over calm standing.
fn eval_preset_acting(entry: &LoadedAssignment, seed: u64, ms: f64) -> Option<Acting> {
    let now_ms = ms.max(0.0) as u64;
    let phase = (seed % 9000) as u64;

    match entry.preset {
        BehaviorPreset::DoNotTouch => None,

        BehaviorPreset::CasualIdleVariety => eval_casual_variety(seed, ms),

        BehaviorPreset::PairConversation | BehaviorPreset::TrioHuddle => {
            // Shared 5.5s turn-taking slots across the conversation group.
            let slot_len: u64 = 5500;
            let shifted = now_ms.saturating_add(entry.group_seed % slot_len);
            let slot = shifted / slot_len;
            let slot_start = (slot * slot_len).saturating_sub(entry.group_seed % slot_len);
            let in_slot = now_ms.saturating_sub(slot_start);
            let speaker_rank = (slot as usize) % entry.group_size.max(1);
            let roll = mix64(seed ^ slot.wrapping_mul(0x517C_C1B7_2722_0A95));

            if speaker_rank == entry.group_rank {
                // Active speaker gestures for ~2.6s, then relaxes into calm
                // standing for the rest of the slot (never a robotic loop!).
                let gesture_ms: u32 = 2400 + ((roll % 900) as u32);
                if in_slot < u64::from(gesture_ms) {
                    let anim = pick_talk_anim(entry.tone, roll);
                    return Some(Acting {
                        animation: anim,
                        since: slot_start,
                        ms: gesture_ms,
                    });
                }
                None
            } else {
                // Listener stays calm most of the slot, occasionally reacting
                // mid-slot (head turn, scratch head, or brief laugh/nod).
                if roll % 3 == 0 && in_slot >= 1600 && in_slot < 3400 {
                    let anim = match (entry.tone, (roll >> 4) % 3) {
                        (Some(Tone::Lively), 0) => ANIM_TLK_LAUGH,
                        (Some(Tone::Drunk), 0) => ANIM_PAUSE_DRUNK,
                        (_, 0) => ANIM_HTURN_L,
                        (_, 1) => ANIM_HTURN_R,
                        _ => ANIM_SCRATCH_HEAD,
                    };
                    return Some(Acting {
                        animation: anim,
                        since: slot_start + 1600,
                        ms: 1700,
                    });
                }
                None
            }
        }

        BehaviorPreset::WorkConsole => {
            let cycle: u64 = 12_500;
            let t = (now_ms + phase) % cycle;
            let cycle_start = now_ms.saturating_sub(t);
            if t < 7500 {
                Some(Acting {
                    animation: ANIM_USE_COMP_LP,
                    since: cycle_start,
                    ms: 7500,
                })
            } else if t < 9500 {
                let anim = if ((now_ms / cycle) ^ seed) & 1 == 0 {
                    ANIM_HTURN_L
                } else {
                    ANIM_HTURN_R
                };
                Some(Acting {
                    animation: anim,
                    since: cycle_start + 7500,
                    ms: 1800,
                })
            } else if t < 11_500 {
                Some(Acting {
                    animation: ANIM_USE_COMP,
                    since: cycle_start + 9500,
                    ms: 1800,
                })
            } else {
                None
            }
        }

        BehaviorPreset::TinkerRepair => {
            let cycle: u64 = 13_000;
            let t = (now_ms + phase) % cycle;
            let cycle_start = now_ms.saturating_sub(t);
            let work_anim = if seed & 1 == 0 {
                ANIM_WELD
            } else {
                ANIM_TINKER_KNEEL
            };
            if t < 8000 {
                Some(Acting {
                    animation: work_anim,
                    since: cycle_start,
                    ms: 8000,
                })
            } else if t < 10_200 {
                Some(Acting {
                    animation: ANIM_SCRATCH_HEAD,
                    since: cycle_start + 8000,
                    ms: 2000,
                })
            } else {
                None
            }
        }

        BehaviorPreset::InspectProp => {
            let cycle: u64 = 11_000;
            let t = (now_ms + phase) % cycle;
            let cycle_start = now_ms.saturating_sub(t);
            let roll = mix64(seed ^ (now_ms / cycle));
            if t < 3200 {
                let anim = match roll % 3 {
                    0 => ANIM_GET_MID,
                    1 => ANIM_SCRATCH_HEAD,
                    _ => ANIM_HTURN_L,
                };
                Some(Acting {
                    animation: anim,
                    since: cycle_start,
                    ms: 3000,
                })
            } else {
                None
            }
        }

        BehaviorPreset::MerchantAttend => {
            let cycle: u64 = 10_000;
            let t = (now_ms + phase) % cycle;
            let cycle_start = now_ms.saturating_sub(t);
            let roll = mix64(seed ^ (now_ms / cycle));
            if t < 2800 {
                let anim = match roll % 4 {
                    0 => ANIM_GREETING,
                    1 => ANIM_TLK_NORM,
                    2 => ANIM_HTURN_R,
                    _ => ANIM_SCRATCH_HEAD,
                };
                Some(Acting {
                    animation: anim,
                    since: cycle_start,
                    ms: 2600,
                })
            } else {
                None
            }
        }

        BehaviorPreset::GuardWatch => {
            let cycle: u64 = 11_500;
            let t = (now_ms + phase) % cycle;
            let cycle_start = now_ms.saturating_sub(t);
            let roll = mix64(seed ^ (now_ms / cycle));
            if t < 2400 {
                let anim = match roll % 5 {
                    0 => ANIM_HTURN_L,
                    1 => ANIM_HTURN_R,
                    2 => ANIM_SALUTE,
                    _ => ANIM_BORED,
                };
                Some(Acting {
                    animation: anim,
                    since: cycle_start,
                    ms: 2200,
                })
            } else {
                None
            }
        }

        BehaviorPreset::CantinaPatron => {
            let cycle: u64 = 12_000;
            let t = (now_ms + phase) % cycle;
            let cycle_start = now_ms.saturating_sub(t);
            let roll = mix64(seed ^ (now_ms / cycle));
            match entry.tone {
                Some(Tone::Drunk) => Some(Acting {
                    animation: if t < 9000 {
                        ANIM_PAUSE_DRUNK
                    } else {
                        ANIM_TLK_LAUGH
                    },
                    since: if t < 9000 {
                        cycle_start
                    } else {
                        cycle_start + 9000
                    },
                    ms: if t < 9000 { 9000 } else { 2600 },
                }),
                Some(Tone::Lively) if t < 4500 => Some(Acting {
                    animation: if roll % 3 == 0 {
                        ANIM_DANCE
                    } else {
                        ANIM_TLK_LAUGH
                    },
                    since: cycle_start,
                    ms: 4200,
                }),
                _ => eval_casual_variety(seed, ms),
            }
        }

        BehaviorPreset::SitRelax => Some(Acting {
            animation: if matches!(entry.tone, Some(Tone::Drunk | Tone::Lively)) {
                ANIM_SIT_DRINK
            } else {
                ANIM_SIT_CHAIR
            },
            since: 0,
            ms: u32::MAX,
        }),

        BehaviorPreset::Meditate => Some(Acting {
            animation: if seed & 1 == 0 {
                ANIM_MEDITATE_SIT
            } else {
                ANIM_MEDITATE_STAND
            },
            since: 0,
            ms: u32::MAX,
        }),

        BehaviorPreset::InjuredOrExhausted => Some(Acting {
            animation: if seed & 1 == 0 {
                ANIM_PAUSE_TIRED
            } else {
                ANIM_TALK_INJ
            },
            since: 0,
            ms: u32::MAX,
        }),
    }
}

fn eval_casual_variety(seed: u64, ms: f64) -> Option<Acting> {
    let now_ms = ms.max(0.0) as u64;
    let cycle: u64 = 13_000 + (seed % 5000);
    let phase = (seed >> 8) % cycle;
    let t = (now_ms + phase) % cycle;
    let cycle_start = now_ms.saturating_sub(t);
    if t < 2200 {
        let roll = mix64(seed ^ (now_ms / cycle));
        let anim = match roll % 4 {
            0 => ANIM_HTURN_L,
            1 => ANIM_HTURN_R,
            2 => ANIM_SCRATCH_HEAD,
            _ => ANIM_BORED,
        };
        Some(Acting {
            animation: anim,
            since: cycle_start,
            ms: 2100,
        })
    } else {
        None
    }
}

fn pick_talk_anim(tone: Option<Tone>, roll: u64) -> u16 {
    match tone {
        Some(Tone::Lively) => match roll % 3 {
            0 => ANIM_TLK_LAUGH,
            1 => ANIM_TLK_NORM,
            _ => ANIM_GREETING,
        },
        Some(Tone::Tense) => match roll % 3 {
            0 => ANIM_TLK_FORCE,
            1 => ANIM_TLK_PLEAD,
            _ => ANIM_TLK_NORM,
        },
        Some(Tone::Subdued) => match roll % 2 {
            0 => ANIM_TLK_SAD,
            _ => ANIM_TLK_NORM,
        },
        Some(Tone::Drunk) => match roll % 2 {
            0 => ANIM_PAUSE_DRUNK,
            _ => ANIM_TLK_LAUGH,
        },
        _ => match roll % 3 {
            0 | 1 => ANIM_TLK_NORM,
            _ => ANIM_TLK_LAUGH,
        },
    }
}

fn load_module_pack(module: &str) -> Option<LoadedModule> {
    let dir = find_module_dir(module)?;
    let dump_text = std::fs::read_to_string(dir.join("scene_dump.json")).ok()?;
    let pack_text = std::fs::read_to_string(dir.join("choreography.json")).ok()?;
    let scene: SceneDump = serde_json::from_str(&dump_text).ok()?;
    let pack: ChoreographyPack = serde_json::from_str(&pack_text).ok()?;

    let rep = validate_pack(&scene, &pack);
    if !rep.is_valid() {
        bevy::log::warn!(
            module,
            errors = rep.error_count(),
            "living_world: ignoring invalid choreography.json"
        );
        return None;
    }

    let indexed = index_pack(&scene, &pack);
    bevy::log::info!(
        module,
        assignments = indexed.by_instance.len(),
        "living_world: loaded choreography pack"
    );
    Some(indexed)
}

fn index_pack(scene: &SceneDump, pack: &ChoreographyPack) -> LoadedModule {
    let id_to_instance: BTreeMap<&str, usize> = scene
        .npcs
        .iter()
        .map(|n| (n.id.as_str(), n.instance_index))
        .collect();
    let prop_pos: BTreeMap<&str, [f32; 3]> = scene
        .placeables
        .iter()
        .map(|p| (p.id.as_str(), p.position))
        .collect();

    let mut by_instance = BTreeMap::new();
    for a in &pack.assignments {
        let Some(&inst) = id_to_instance.get(a.npc_id.as_str()) else {
            continue;
        };
        let partner_instances: Vec<usize> = a
            .partner_ids
            .iter()
            .filter_map(|pid| id_to_instance.get(pid.as_str()).copied())
            .collect();
        let mut group: Vec<&str> = Vec::with_capacity(1 + a.partner_ids.len());
        group.push(a.npc_id.as_str());
        for pid in &a.partner_ids {
            group.push(pid.as_str());
        }
        group.sort_unstable();
        let group_rank = group.iter().position(|&x| x == a.npc_id).unwrap_or(0);
        let group_seed = group.iter().fold(0xCBF2_9CE4_8422_2325u64, |acc, s| {
            mix64(acc ^ hash_u64(s.as_bytes()))
        });
        let target_prop_pos = a
            .target_placeable_id
            .as_deref()
            .and_then(|pid| prop_pos.get(pid).copied());

        by_instance.insert(
            inst,
            LoadedAssignment {
                npc_id: a.npc_id.clone(),
                preset: a.preset,
                tone: a.tone,
                partner_instances,
                group_seed,
                group_rank,
                group_size: group.len(),
                target_prop_pos,
            },
        );
    }

    LoadedModule { by_instance }
}

fn find_module_dir(module: &str) -> Option<PathBuf> {
    if let Ok(root) = std::env::var("KJK_LIVING_WORLD_DIR") {
        let p = Path::new(&root).join(module);
        if p.join("choreography.json").is_file() {
            return Some(p);
        }
    }
    let local = Path::new("living-world/modules").join(module);
    if local.join("choreography.json").is_file() {
        return Some(local);
    }
    None
}

fn hash_u64(bytes: &[u8]) -> u64 {
    let mut h = 0xCBF2_9CE4_8422_2325u64;
    for &b in bytes {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0000_0100_0000_01B3);
    }
    mix64(h)
}

fn mix64(mut x: u64) -> u64 {
    x ^= x >> 30;
    x = x.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x ^= x >> 27;
    x = x.wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^ (x >> 31)
}
