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
const ANIM_TAUNT: u16 = 107;
const ANIM_USE_COMP: u16 = 113;

/// Horizontal distance (metres) below which a moving actor bumps a standing NPC.
/// Must exceed two human collision-capsule radii (~0.85–1.0 m) so walking into
/// someone triggers reliably at shoulder contact.
const BUMP_RADIUS_M: f32 = 1.15;
/// Minimum horizontal approach speed (m/s) to trigger a physical bump.
const BUMP_MIN_SPEED_MPS: f32 = 0.30;
/// Window (ms) over which recent approach velocity is remembered so collision
/// deceleration on the contact frame does not swallow the bump.
const BUMP_MOMENTUM_WINDOW_MS: f64 = 250.0;
/// Cooldown (ms) before the same NPC can be bumped again (prevents stun-lock).
const BUMP_COOLDOWN_MS: f64 = 2200.0;
/// How long (ms) the directional bump stagger + torso shove stays active.
const BUMP_RECOIL_MS: f64 = 700.0;
/// Peak view-only root stagger displacement (metres) when bumped.
const BUMP_STAGGER_M: f32 = 0.16;
/// Peak torso lean angle (degrees) away from the bumper.
const BUMP_TORSO_LEAN_DEG: f32 = 26.0;
/// Peak shoulder-twist yaw (degrees) when clipped on the left or right shoulder.
const BUMP_SHOULDER_TWIST_DEG: f32 = 22.0;
/// How long (ms) the bumped NPC glares at the bumper.
const BUMP_GLARE_MS: f64 = 2400.0;
/// Radius (metres) within which bystanders glance toward an armed/fighting actor.
const COMMOTION_RADIUS_M: f32 = 7.5;
/// Radius (metres) within which idle NPCs glance at a passing player/companion.
const PASSERBY_GLANCE_M: f32 = 4.2;
/// Closer radius (metres) where even conversing NPCs briefly glance at the player.
const PASSERBY_CLOSE_M: f32 = 2.2;
/// Maximum distance (metres) at which a conversation partner counts as present.
const PARTNER_MAX_DIST_M: f32 = 2.5;
/// Smooth view-only body turn rate (degrees/sec) for pair/prop orientation.
const BODY_TURN_DEG_S: f32 = 120.0;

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

/// Procedural view-only physical recoil emitted when an NPC is bumped.
#[derive(Debug, Clone, Copy, Default)]
pub struct BumpRecoil {
    /// Horizontal world-space (metres, game XY) root stagger offset.
    pub root_offset: Vec3,
    /// Normalized horizontal shove direction in game space (away from bumper).
    pub shove_dir: Vec3,
    /// Torso lean angle (radians) along `shove_dir`.
    pub torso_lean_rad: f32,
    /// Torso Z-twist angle (radians; positive = twist CCW) for shoulder clips.
    pub shoulder_twist_rad: f32,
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
    /// Visible procedural stagger + torso/shoulder shove when physically bumped.
    pub bump_recoil: Option<BumpRecoil>,
    /// Smooth view-only body yaw override (degrees, KOTOR game convention: 0 = +X,
    /// +90 = +Y) so paired NPCs face each other, prop workers face their prop,
    /// and bumped NPCs turn toward the bumper without snapping.
    pub facing_deg: Option<f32>,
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
    /// True when the NPC is standing idle and free for ambient presets.
    pub idle_eligible: bool,
    /// True when the NPC is standing/alive and free for reactive bumps &
    /// passerby eye contact (includes script-locked cantina patrons who aren't
    /// currently moving, fighting, or in dialogue).
    pub bump_eligible: bool,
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
    facing_override_deg: Option<f32>,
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
    /// Short-window peak horizontal velocity for each moving player/party member
    /// so collision deceleration at the exact contact frame still fires bumps.
    recent_vel: BTreeMap<SimId, (Vec3, f32, f64)>,
    /// Smooth view-only body yaw state per NPC (`(current_yaw_deg, last_ms)`).
    smoothed_yaw: BTreeMap<SimId, (f32, f64)>,
    bumps: BTreeMap<SimId, BumpState>,
    instance_to_sim: BTreeMap<usize, SimId>,
    origins: BTreeMap<SimId, [f32; 3]>,
    heads: BTreeMap<SimId, Vec3>,
    /// Active player/party actors this frame: `(id, origin, head_world, speed)`.
    players: Vec<(SimId, [f32; 3], Vec3, f32)>,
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
        self.recent_vel.clear();
        self.smoothed_yaw.clear();
        self.bumps.clear();
        true
    }

    /// Updates module pack loading, bump detection, commotion tracking, and
    /// smooth view-only body facing once per frame before posing bodies.
    pub fn prepare(&mut self, module_name: &str, ms: f64, actors: &[ActorSample]) {
        if !enabled() {
            return;
        }
        let norm_mod = module_name.to_ascii_lowercase();
        if self.loaded_module_name != norm_mod {
            self.loaded_module_name = norm_mod.clone();
            self.loaded = load_module_pack(&norm_mod);
            self.prev_positions.clear();
            self.recent_vel.clear();
            self.smoothed_yaw.clear();
            self.bumps.clear();
        }

        self.instance_to_sim.clear();
        self.origins.clear();
        self.heads.clear();
        self.players.clear();
        self.commotion_sources.clear();

        // Compute horizontal velocities (with 250ms peak momentum buffer) for
        // moving players/party members.
        let mut movers: Vec<(SimId, [f32; 3], Vec3, f32)> = Vec::new();
        for a in actors {
            if let Some(inst) = a.instance_index {
                self.instance_to_sim.insert(inst, a.id);
            }
            self.origins.insert(a.id, a.origin);
            self.heads.insert(a.id, a.head_world);
            if a.armed_or_fighting {
                self.commotion_sources.push((a.id, a.head_world));
            }
            if a.is_player_or_party {
                let mut cur_speed = 0.0f32;
                let mut cur_vel = Vec3::ZERO;
                if let Some(&(prev_pos, prev_ms)) = self.prev_positions.get(&a.id) {
                    let dt = ((ms - prev_ms) / 1000.0) as f32;
                    if dt > 0.001 && dt < 0.5 {
                        let vx = (a.origin[0] - prev_pos[0]) / dt;
                        let vy = (a.origin[1] - prev_pos[1]) / dt;
                        cur_speed = (vx * vx + vy * vy).sqrt();
                        cur_vel = Vec3::new(vx, vy, 0.0);
                    }
                }
                self.prev_positions.insert(a.id, (a.origin, ms));

                // Update short momentum window so decelerating against a
                // collision capsule still preserves approach momentum.
                let (eff_vel, eff_speed) = if cur_speed >= BUMP_MIN_SPEED_MPS {
                    self.recent_vel.insert(a.id, (cur_vel, cur_speed, ms));
                    (cur_vel, cur_speed)
                } else if let Some(&(rv, rs, rms)) = self.recent_vel.get(&a.id)
                    && ms >= rms
                    && ms - rms <= BUMP_MOMENTUM_WINDOW_MS
                {
                    (rv, rs)
                } else {
                    (cur_vel, cur_speed)
                };

                self.players.push((a.id, a.origin, a.head_world, eff_speed));
                if eff_speed >= BUMP_MIN_SPEED_MPS {
                    movers.push((a.id, a.origin, eff_vel, eff_speed));
                }
            }
        }

        // Detect player/companion bumps into any standing friendly/neutral NPC.
        for npc in actors {
            if !npc.bump_eligible || npc.is_player_or_party {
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
                if dist <= BUMP_RADIUS_M && dz < 1.3 {
                    let away = Vec3::new(dx, dy, 0.0)
                        .try_normalize()
                        .unwrap_or_else(|| b_vel.normalize_or_zero());
                    // Require bumper to be moving roughly toward or brushing
                    // past the NPC (not walking cleanly away).
                    let vel_dir = b_vel.normalize_or_zero();
                    if vel_dir.dot(away) < 0.05 {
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

        // Smoothly step view-only body facing for bumped NPCs and choreographed
        // pair/prop NPCs so they orient naturally without ever snapping.
        for npc in actors {
            if (!npc.idle_eligible && !npc.bump_eligible) || npc.is_player_or_party {
                self.smoothed_yaw.remove(&npc.id);
                continue;
            }
            let bumped = self
                .bumps
                .get(&npc.id)
                .is_some_and(|b| ms >= b.at_ms && ms - b.at_ms <= BUMP_GLARE_MS);
            let Some(desired) = self.desired_facing_deg(npc, ms) else {
                self.smoothed_yaw.remove(&npc.id);
                continue;
            };
            let current_deg = npc.facing_rad.to_degrees();
            let entry = self.smoothed_yaw.entry(npc.id).or_insert((current_deg, ms));
            let dt = ((ms - entry.1) / 1000.0).clamp(0.0, 0.25) as f32;
            entry.1 = ms;
            let delta = wrap_deg(desired - entry.0);
            let rate = if bumped { 220.0 } else { BODY_TURN_DEG_S };
            let max_step = rate * dt;
            if delta.abs() <= max_step {
                entry.0 = desired;
            } else {
                entry.0 = wrap_deg(entry.0 + delta.signum() * max_step);
            }
        }

        // Expire old bump records cleanly.
        self.bumps
            .retain(|_, b| ms >= b.at_ms && ms - b.at_ms <= BUMP_COOLDOWN_MS);
    }

    /// Computes this frame's view-only Living World directives for one creature.
    pub fn directive(&self, actor: &ActorSample, ms: f64, head_arc: (f32, f32)) -> Directive {
        if !enabled() || actor.is_player_or_party || (!actor.idle_eligible && !actor.bump_eligible)
        {
            return Directive::default();
        }
        let mut out = Directive::default();

        // 1. Reactive bump stagger + torso shove + glare + annoyed reaction.
        if actor.bump_eligible
            && let Some(bump) = self.bumps.get(&actor.id)
        {
            let age = ms - bump.at_ms;
            if age >= 0.0 && age <= BUMP_RECOIL_MS {
                out.flinches
                    .push((bump.location, bump.way, bump.at_ms as f32));
                if matches!(bump.location, Location::ArmLeft | Location::ArmRight) {
                    out.flinches
                        .push((Location::Chest, bump.way, bump.at_ms as f32));
                }
                // Fast rise (0..130ms), smooth cosine recovery (130..700ms).
                let env = bump_envelope(age as f32, 130.0, BUMP_RECOIL_MS as f32);
                let twist_sign = match bump.location {
                    Location::ArmLeft => -1.0,
                    Location::ArmRight => 1.0,
                    _ => 0.0,
                };
                out.bump_recoil = Some(BumpRecoil {
                    root_offset: bump.way * (BUMP_STAGGER_M * env),
                    shove_dir: bump.way,
                    torso_lean_rad: (BUMP_TORSO_LEAN_DEG * env).to_radians(),
                    shoulder_twist_rad: (BUMP_SHOULDER_TWIST_DEG * twist_sign * env).to_radians(),
                });
            }
            if age >= 0.0
                && age <= BUMP_GLARE_MS
                && let Some(&bumper_head) = self.heads.get(&bump.bumper)
            {
                if let Some(&(yaw_deg, _)) = self.smoothed_yaw.get(&actor.id) {
                    out.facing_deg = Some(yaw_deg);
                }
                out.gaze = Some(Gaze {
                    at: bumper_head,
                    arc: (head_arc.0.min(50.0), head_arc.1.min(22.0)),
                    speed: 240.0,
                });
                out.urgent_gaze = true;
            }
            if age >= 140.0 && age <= 1800.0 {
                out.acting = Some(Acting {
                    animation: bump.reaction_anim,
                    since: (bump.at_ms + 140.0) as u64,
                    ms: 1600,
                });
                return out;
            }
        }

        // 2. Nearby commotion / lightsaber ignition glance (within 7.5m).
        if out.gaze.is_none() && actor.bump_eligible {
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
                    arc: (head_arc.0.min(50.0), head_arc.1.min(22.0)),
                    speed: head_look::TALK_TURN_DEG_S,
                });
                out.urgent_gaze = true;
            }
        }

        // 3. Choreographed module preset (only when `idle_eligible`).
        let assigned = actor
            .instance_index
            .and_then(|inst| self.loaded.as_ref()?.by_instance.get(&inst));
        let in_active_pair = assigned.is_some_and(|e| {
            matches!(
                e.preset,
                BehaviorPreset::PairConversation | BehaviorPreset::TrioHuddle
            ) && self.has_present_partner(actor, e)
        });

        // 4. Natural passerby eye contact when a player/companion walks past.
        if out.gaze.is_none() && actor.bump_eligible {
            let max_r = if in_active_pair {
                PASSERBY_CLOSE_M
            } else {
                PASSERBY_GLANCE_M
            };
            if let Some(player_head) = self.nearest_visible_player(actor, max_r) {
                out.gaze = Some(Gaze {
                    at: player_head,
                    arc: (head_arc.0.min(42.0), head_arc.1.min(20.0)),
                    speed: 120.0,
                });
                out.urgent_gaze = true;
            }
        }

        if !actor.idle_eligible {
            return out;
        }

        if let Some(&(yaw_deg, _)) = self.smoothed_yaw.get(&actor.id) {
            out.facing_deg = Some(yaw_deg);
        }

        let player_near_front = self.nearest_visible_player(actor, 3.5).is_some();

        match assigned {
            Some(entry) if entry.preset == BehaviorPreset::DoNotTouch => {
                // Respect safety-locked NPCs for ambient clips (bumps & gaze
                // above still work naturally when standing).
            }
            Some(entry) => {
                let seed = hash_u64(entry.npc_id.as_bytes());
                let partner_present = self.has_present_partner(actor, entry);
                out.acting =
                    eval_preset_acting(entry, seed, ms, partner_present, player_near_front);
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

    fn has_present_partner(&self, actor: &ActorSample, entry: &LoadedAssignment) -> bool {
        entry.partner_instances.iter().any(|&p_inst| {
            let Some(&p_sim) = self.instance_to_sim.get(&p_inst) else {
                return false;
            };
            let Some(&p_pos) = self.origins.get(&p_sim) else {
                return false;
            };
            let dx = p_pos[0] - actor.origin[0];
            let dy = p_pos[1] - actor.origin[1];
            let dz = (p_pos[2] - actor.origin[2]).abs();
            dx.hypot(dy) <= PARTNER_MAX_DIST_M && dz < 1.5
        })
    }

    fn nearest_visible_player(&self, actor: &ActorSample, max_dist: f32) -> Option<Vec3> {
        let yaw = self
            .smoothed_yaw
            .get(&actor.id)
            .map_or(actor.facing_rad, |&(deg, _)| deg.to_radians());
        let fwd = Vec3::new(yaw.cos(), yaw.sin(), 0.0);
        // Natural human forward cone: +/- 50 deg (cos(50 deg) ≈ 0.643) so necks
        // never twist awkwardly over the shoulder.
        const MIN_COS: f32 = 0.64;
        let max_d2 = max_dist * max_dist;
        self.players
            .iter()
            .filter_map(|&(pid, p_orig, p_head, p_speed)| {
                if pid == actor.id {
                    return None;
                }
                let dx = p_orig[0] - actor.origin[0];
                let dy = p_orig[1] - actor.origin[1];
                let dz = (p_orig[2] - actor.origin[2]).abs();
                let d2 = dx * dx + dy * dy;
                if d2 > max_d2 || d2 < 0.01 || dz > 1.8 {
                    return None;
                }
                // If standing still far away (>2.8m), don't stare constantly.
                if d2 > 2.8 * 2.8 && p_speed < 0.20 {
                    return None;
                }
                let dir = Vec3::new(dx, dy, 0.0).normalize_or_zero();
                if fwd.dot(dir) < MIN_COS {
                    return None;
                }
                Some((d2, p_head))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, head)| head)
    }

    fn desired_facing_deg(&self, actor: &ActorSample, ms: f64) -> Option<f32> {
        // When bumped, smoothly turn shoulders toward the bumper so they don't
        // twist their neck backward to glare.
        if actor.bump_eligible
            && let Some(bump) = self.bumps.get(&actor.id)
            && ms >= bump.at_ms
            && ms - bump.at_ms <= BUMP_GLARE_MS
            && let Some(&b_pos) = self.origins.get(&bump.bumper)
        {
            let dx = b_pos[0] - actor.origin[0];
            let dy = b_pos[1] - actor.origin[1];
            if dx.hypot(dy) > 0.15 {
                return Some(dy.atan2(dx).to_degrees());
            }
        }
        if !actor.idle_eligible {
            return None;
        }
        let inst = actor.instance_index?;
        let entry = self.loaded.as_ref()?.by_instance.get(&inst)?;
        if entry.preset == BehaviorPreset::DoNotTouch {
            return None;
        }
        if let Some(yaw) = entry.facing_override_deg {
            return Some(wrap_deg(yaw));
        }
        // Turn pair/trio members to actually face their conversation partner.
        if matches!(
            entry.preset,
            BehaviorPreset::PairConversation | BehaviorPreset::TrioHuddle
        ) && !entry.partner_instances.is_empty()
        {
            let pick = if entry.partner_instances.len() == 1 {
                0
            } else {
                ((ms as u64 / 5500) as usize) % entry.partner_instances.len()
            };
            let p_inst = entry.partner_instances[pick];
            let p_sim = *self.instance_to_sim.get(&p_inst)?;
            let p_pos = *self.origins.get(&p_sim)?;
            let dx = p_pos[0] - actor.origin[0];
            let dy = p_pos[1] - actor.origin[1];
            let dist = dx.hypot(dy);
            if dist > 0.2 && dist <= PARTNER_MAX_DIST_M {
                return Some(dy.atan2(dx).to_degrees());
            }
        }
        // Turn console/prop workers to face their target placeable.
        if matches!(
            entry.preset,
            BehaviorPreset::WorkConsole
                | BehaviorPreset::InspectProp
                | BehaviorPreset::TinkerRepair
        ) && let Some(prop) = entry.target_prop_pos
        {
            let dx = prop[0] - actor.origin[0];
            let dy = prop[1] - actor.origin[1];
            if dx.hypot(dy) > 0.2 {
                return Some(dy.atan2(dx).to_degrees());
            }
        }
        None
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
    let reaction = if salt & 1 == 0 {
        ANIM_TAUNT
    } else {
        ANIM_TLK_FORCE
    };
    (loc, reaction)
}

fn bump_envelope(age_ms: f32, rise_ms: f32, total_ms: f32) -> f32 {
    if age_ms <= 0.0 || age_ms >= total_ms {
        0.0
    } else if age_ms < rise_ms {
        let t = age_ms / rise_ms;
        // Fast ease-out impact.
        1.0 - (1.0 - t) * (1.0 - t)
    } else {
        let t = (age_ms - rise_ms) / (total_ms - rise_ms);
        0.5 * (1.0 + (std::f32::consts::PI * t).cos())
    }
}

/// Deterministic, non-repetitive state machine turning a `BehaviorPreset` into
/// smooth, naturally paced `Acting` accents layered over calm standing.
fn eval_preset_acting(
    entry: &LoadedAssignment,
    seed: u64,
    ms: f64,
    partner_present: bool,
    player_near_front: bool,
) -> Option<Acting> {
    let now_ms = ms.max(0.0) as u64;
    let phase = (seed % 9000) as u64;

    match entry.preset {
        BehaviorPreset::DoNotTouch => None,

        BehaviorPreset::CasualIdleVariety => eval_casual_variety(seed, ms),

        BehaviorPreset::PairConversation | BehaviorPreset::TrioHuddle => {
            // Never talk into empty air if the partner moved away or died.
            if !partner_present {
                return eval_casual_variety(seed, ms);
            }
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
            if t < 2600 {
                // Only wave/greet when a player is actually in front of the
                // shopkeeper; never talk into empty air.
                let anim = if player_near_front && roll % 2 == 0 {
                    ANIM_GREETING
                } else {
                    match roll % 3 {
                        0 => ANIM_HTURN_R,
                        1 => ANIM_SCRATCH_HEAD,
                        _ => ANIM_BORED,
                    }
                };
                Some(Acting {
                    animation: anim,
                    since: cycle_start,
                    ms: 2400,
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
                    animation: ANIM_PAUSE_DRUNK,
                    since: cycle_start,
                    ms: 11_000,
                }),
                Some(Tone::Lively) if t < 4500 => Some(Acting {
                    animation: if roll % 2 == 0 {
                        ANIM_DANCE
                    } else {
                        ANIM_BORED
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
            animation: ANIM_PAUSE_TIRED,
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
                facing_override_deg: a.facing_override_deg,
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

fn wrap_deg(mut deg: f32) -> f32 {
    while deg > 180.0 {
        deg -= 360.0;
    }
    while deg < -180.0 {
        deg += 360.0;
    }
    deg
}
