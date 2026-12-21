//! Opportunistic KOTOR transition preloading controller (`PreloadController`, PR 1.3).
//!
//! Two safe triggers driven through `StreamLoader`:
//! 1. **Co-op `ReadyCheck` (`P1High`, all tiers):** fires immediately when
//!    `Snapshot::ready` proposes a module exit (rate-limited against repeated
//!    re-proposals). Warms `AreaCache` on Potato and `AreaCache + LoadedScene`
//!    on Standard/High.
//! 2. **Filtered proximity exits (`P2Normal`, Standard/High default on; Potato
//!    default off):** scans doors/triggers within `R_PRELOAD_M = 12 m`,
//!    strictly excluding unlinked (`LinkedToFlags == 0`), locked, plot-gated
//!    closed doors, closed static doors, non-transition triggers (`Type != 1`),
//!    self-module links, and cutscene/held walks. Caps multi-exit hubs to
//!    **at most 1 concurrent speculative ticket** with distance + heading
//!    scoring and `12 m` / `18 m` + `5 s` (625 ticks) hysteresis.
//!
//! Safety invariants:
//! - Disabled unconditionally during replay playback.
//! - Paused during `Snapshot::in_combat` on Potato tier.
//! - Skipped/cancelled whenever live `MemAvailable < 1.5 GiB`.
//! - Never computes `HintAsk` and never mutates `Authority::declined`.

use std::sync::Arc;

use bevy::prelude::Resource;
use sim::module::{ObjectData, ObjectKind};
use sim::{Kind, Level, Seat, SimId, Snapshot};

use crate::hardware_budget::{HardwareBudget, StreamingTier};
use crate::lifecycle::Installer;
use crate::stream_loader::{CellKey, PlanTicket, StreamLoader, StreamPriority};

/// Maximum number of standby cells (`1` warm render cell + `1` queued sim-warm
/// cell) kept behind the active primary cell (`PR 1.3 Guardrail`).
pub const MAX_STANDBY_CELLS: usize = 2;

/// Distance (metres) at which a valid exit becomes eligible for speculative
/// preloading.
pub const R_PRELOAD_M: f32 = 12.0;

/// Distance (metres) beyond which an already-preloaded exit starts its cancel
/// cooldown timer (spatial hysteresis).
pub const R_CANCEL_M: f32 = 18.0;

/// Ticks (5 seconds at 125 Hz) the player must stay beyond `R_CANCEL_M` before
/// an unused speculative ticket is cancelled (temporal hysteresis).
pub const T_CANCEL_TICKS: u64 = 625;

/// Frame-time dwell (seconds) a non-hovered proximity exit must remain the top
/// candidate before a speculative ticket is issued, suppressing walk-past
/// churn in dense hubs (`PR 1.3 Guardrail`, `H8`).
pub const DWELL_SECS: f32 = 0.30;

/// Shortened frame-time dwell (seconds) when the player explicitly hovers or
/// targets an exit (`H7`: still strictly gated by `EXIT_SWITCH_COOLDOWN_TICKS`).
pub const HOVER_DWELL_SECS: f32 = 0.064;

/// Cosine of the look-cone half-angle (`cos(45°) ≈ 0.7071`) used to tie-break
/// equidistant doors in dense multi-exit hubs (`PR 1.3 Guardrail`).
pub const LOOK_CONE_COS: f32 = std::f32::consts::FRAC_1_SQRT_2;

/// Maximum camera pitch magnitude (`60° ≈ 1.0472 rad`) for look-cone scoring.
/// Above this pitch (top-down camera), look-cone scoring is skipped so a
/// near-zero horizontal projection never introduces NaN or jitter (`H9`).
pub const LOOK_PITCH_MAX_RAD: f32 = std::f32::consts::FRAC_PI_3;

/// Score stickiness margin (metres) given to the currently dwelling candidate
/// so small walk/camera jitters never restart dwell unless a rival exit beats
/// it by at least `1.0 m` (`M5`).
pub const DWELL_RESET_MARGIN_M: f32 = 1.0;

/// Score bonus (metres) given to an exit within the camera's look cone.
pub const LOOK_CONE_BONUS_M: f32 = 2.0;

/// Score bonus (metres) given to an exit currently hovered by the RTwP cursor
/// or targeted by the action crosshair.
pub const HOVER_SCORE_BONUS_M: f32 = 3.5;

/// Minimum interval (seconds, ~10 Hz) between proximity exit rescans when no
/// `ReadyCheck` or hover target change occurred (`M6`).
pub const PRELOAD_TICK_INTERVAL_SECS: f32 = 0.10;

/// Minimum ticks between re-issuing a `ReadyCheck` preload for the same module.
const READY_RATE_LIMIT_TICKS: u64 = 250;

/// Minimum real-time seconds (3.0 s) between switching proximity preload targets
/// in a dense multi-exit hub so camera/walk/cursor oscillation cannot churn
/// tickets — measured in real frame time so paused players can still preload a
/// newly hovered exit after the cooldown elapses (`M4`, `Medium #7`).
pub const EXIT_SWITCH_COOLDOWN_SECS: f32 = 3.0;

/// Equivalent tick count (3 s at 125 Hz) retained for diagnostics/documentation.
pub const EXIT_SWITCH_COOLDOWN_TICKS: u64 = 375;

/// Stickiness bonus (metres) given to the currently tracked exit in multi-exit
/// hubs so small camera/walk jitters do not thrash between adjacent doors.
const HUB_STICKINESS_M: f32 = 1.5;

/// Camera look & pointer-hover intent consumed by [`PreloadController`]
/// (`PR 1.3 Guardrail`, `H9`, `M4`).
///
/// Populated automatically in `sim_host::advance` from `FlyCamera` yaw/pitch,
/// `ModCursor::pick` (RTwP cursor hover), and `Targeted::object` (action
/// crosshair target), and writable directly by mods or headless probes.
#[derive(Resource, Default, Debug, Clone, Copy, PartialEq)]
pub struct PreloadIntent {
    /// Camera horizontal yaw in game space (radians; forward XY = `[yaw.cos(), yaw.sin()]`).
    pub camera_yaw: Option<f32>,
    /// Camera vertical pitch in radians; ignored for look-cone when `pitch.abs() > LOOK_PITCH_MAX_RAD`.
    pub camera_pitch: Option<f32>,
    /// Entity currently hovered by the cursor or targeted by the crosshair.
    pub hovered_entity: Option<SimId>,
}

/// A validated proximity exit candidate.
#[derive(Debug, Clone, PartialEq)]
pub struct ExitCandidate {
    pub module: String,
    pub distance_m: f32,
    pub score: f32,
    pub hovered: bool,
}

/// Telemetry counters for Spike 6 assertions.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PreloadStats {
    pub ready_check_issued: u64,
    pub exit_issued: u64,
    pub cancelled_hysteresis: u64,
    pub suppressed_replay: u64,
    pub suppressed_low_mem: u64,
    pub suppressed_combat: u64,
}

/// Evaluates whether a single door or trigger object is a genuinely reachable
/// module exit (filtering out all KOTOR false-positive doors/triggers).
pub fn is_preloadable_exit(
    current_module: &str,
    facts: &ObjectData,
    state: &sim::ObjectState,
) -> Option<String> {
    if !matches!(facts.kind, ObjectKind::Door | ObjectKind::Trigger) {
        return None;
    }
    let link = facts.exit()?;
    if link.module.is_empty() || link.module.eq_ignore_ascii_case(current_module) {
        return None;
    }
    if facts.kind == ObjectKind::Door {
        // Locked doors fire FailToOpen / Conversation instead of transitioning.
        if state.locked(facts.opens) {
            return None;
        }
        // Plot-gated closed doors cannot be opened until story flags change.
        if facts.toughness.plot && state.state == 0 {
            return None;
        }
        // Closed static doors (`Opens::Never`) cannot be used by the player;
        // they only transition once opened by a script (`state != 0`).
        if facts.is_static_door() && state.state == 0 {
            return None;
        }
    }
    Some(link.module.to_ascii_lowercase())
}

/// Pure, deterministic proximity exit selector over a live `Snapshot` + `Level`.
///
/// Returns the single best preloadable exit within `R_PRELOAD_M` (or up to
/// `R_CANCEL_M` for `current_target` hysteresis). Returns `None` during
/// cutscenes/held world conversations or minigames.
pub fn select_proximity_exit(
    snapshot: &Snapshot,
    level: &Level,
    seat: Seat,
    current_target: Option<&str>,
) -> Option<ExitCandidate> {
    select_proximity_exit_with_intent(
        snapshot,
        level,
        seat,
        current_target,
        None,
        &PreloadIntent::default(),
    )
}

/// Pure, deterministic proximity exit selector incorporating camera look-cone
/// (pitch-guarded at `LOOK_PITCH_MAX_RAD`), hover/target bonus, and dwell
/// hysteresis stickiness (`PR 1.3 Guardrail`, `H7`, `H9`, `M5`).
pub fn select_proximity_exit_with_intent(
    snapshot: &Snapshot,
    level: &Level,
    seat: Seat,
    current_target: Option<&str>,
    dwell_target: Option<&str>,
    intent: &PreloadIntent,
) -> Option<ExitCandidate> {
    let place = snapshot.place.as_ref()?;
    if place.module.is_empty() || snapshot.minigame.is_some() {
        return None;
    }
    // Cutscene / locked conversation hold suppresses door/trigger transitions.
    if snapshot.holds_world() {
        return None;
    }

    // Locate the controlled actor for `seat` (leading companion or own avatar).
    let actor = snapshot
        .leading
        .filter(|_| seat.0 == 0)
        .and_then(|id| snapshot.entities.iter().find(|e| e.id == id))
        .or_else(|| {
            snapshot
                .entities
                .iter()
                .find(|e| matches!(e.kind, Kind::Avatar(s) if s == seat))
        })?;
    let player_pos = actor.position;
    let vlen =
        (actor.velocity[0] * actor.velocity[0] + actor.velocity[1] * actor.velocity[1]).sqrt();
    let facing = if vlen > 0.1 {
        Some([actor.velocity[0] / vlen, actor.velocity[1] / vlen])
    } else {
        None
    };

    // Yaw-based look direction in game XY space (`FlyCamera`: `[yaw.cos(), yaw.sin()]`),
    // ignored when pitched steeper than 60° so top-down cameras never distort scoring (`H9`).
    let look_dir = match (intent.camera_yaw, intent.camera_pitch) {
        (Some(yaw), pitch)
            if yaw.is_finite()
                && pitch.is_none_or(|p| p.is_finite() && p.abs() <= LOOK_PITCH_MAX_RAD) =>
        {
            Some([yaw.cos(), yaw.sin()])
        }
        _ => None,
    };

    let objects = sim::Instances::in_snapshot(level, snapshot);
    let mut best: Option<ExitCandidate> = None;

    for entity in &snapshot.entities {
        let Some(obj_state) = entity.object else {
            continue;
        };
        let Some(facts) = objects.of_entity(entity) else {
            continue;
        };
        let Some(target_mod) = is_preloadable_exit(&place.module, facts, &obj_state) else {
            continue;
        };
        let dx = entity.position[0] - player_pos[0];
        let dy = entity.position[1] - player_pos[1];
        let dz = entity.position[2] - player_pos[2];
        let dist = (dx * dx + dy * dy + dz * dz).sqrt();
        let is_current = current_target.is_some_and(|cur| cur.eq_ignore_ascii_case(&target_mod));
        let limit = if is_current { R_CANCEL_M } else { R_PRELOAD_M };
        if dist > limit {
            continue;
        }
        // Lower score wins: distance minus heading, look-cone, hover, and
        // active/dwell stickiness bonuses so dense hubs converge cleanly.
        let flat = (dx * dx + dy * dy).sqrt().max(0.001);
        let nx = dx / flat;
        let ny = dy / flat;
        let heading_bonus = facing.map_or(0.0, |f| {
            let dot = (nx * f[0] + ny * f[1]).clamp(-1.0, 1.0);
            dot.max(0.0) * 1.5
        });
        let look_bonus = look_dir.map_or(0.0, |l| {
            let dot = (nx * l[0] + ny * l[1]).clamp(-1.0, 1.0);
            if dot >= LOOK_CONE_COS {
                let t = ((dot - LOOK_CONE_COS) / (1.0 - LOOK_CONE_COS)).clamp(0.0, 1.0);
                LOOK_CONE_BONUS_M * (0.5 + 0.5 * t)
            } else {
                0.0
            }
        });
        let hovered = intent.hovered_entity == Some(entity.id);
        let hover_bonus = if hovered { HOVER_SCORE_BONUS_M } else { 0.0 };
        let stickiness = if is_current {
            HUB_STICKINESS_M
        } else if dwell_target.is_some_and(|d| d.eq_ignore_ascii_case(&target_mod)) {
            DWELL_RESET_MARGIN_M
        } else {
            0.0
        };
        let score = dist - heading_bonus - look_bonus - hover_bonus - stickiness;
        if best.as_ref().is_none_or(|b| score < b.score) {
            best = Some(ExitCandidate {
                module: target_mod,
                distance_m: dist,
                score,
                hovered,
            });
        }
    }
    best
}

/// Manages opportunistic KOTOR transition preloading for a live session.
#[derive(Default)]
pub struct PreloadController {
    active_ticket: Option<PlanTicket>,
    current_target: Option<CellKey>,
    away_since_tick: Option<u64>,
    last_ready: Option<(String, u64)>,
    /// Accumulated real frame seconds since controller start (`Medium #7`).
    clock_secs: f64,
    /// `clock_secs` when the last proximity exit ticket was issued.
    last_exit_switch_secs: Option<f64>,
    /// Candidate currently accumulating frame-time dwell (`(module, elapsed_secs)`).
    dwell_candidate: Option<(String, f32)>,
    /// Accumulated real frame seconds since the last throttled proximity scan (`M6`).
    throttle_accum_secs: f32,
    /// Most recently observed hovered entity so hover changes wake scans immediately.
    last_hovered: Option<SimId>,
    stats: PreloadStats,
}

impl PreloadController {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn stats(&self) -> PreloadStats {
        self.stats
    }

    pub fn current_target(&self) -> Option<&CellKey> {
        self.current_target.as_ref()
    }

    pub fn has_active_ticket(&self) -> bool {
        self.active_ticket
            .as_ref()
            .is_some_and(|t| !t.is_done() && !t.is_cancelled())
    }

    /// Cancels any active speculative ticket and drops any staged warm scene
    /// off-thread immediately (M3).
    pub fn clear(&mut self) {
        self.active_ticket = None;
        self.current_target = None;
        self.away_since_tick = None;
        self.dwell_candidate = None;
        self.throttle_accum_secs = 0.0;
        StreamLoader::global().clear_warm_scene();
    }

    /// Called when a real `Snapshot::transition` starts for `target_module`.
    /// Cancels any non-matching speculative ticket so `P0Critical` owns the machine.
    pub fn on_transition(&mut self, target_module: &str) {
        let matches = self
            .current_target
            .as_ref()
            .and_then(CellKey::module_name)
            .is_some_and(|m| m.eq_ignore_ascii_case(target_module));
        if !matches {
            self.active_ticket = None;
        }
        self.current_target = None;
        self.away_since_tick = None;
        self.dwell_candidate = None;
        self.throttle_accum_secs = 0.0;
    }

    /// Evaluates preload triggers after a live simulation step (convenience
    /// wrapper with default `PreloadIntent` and full `DWELL_SECS` step).
    pub fn tick(
        &mut self,
        installer: &Arc<Installer>,
        snapshot: &Snapshot,
        level: &Level,
        seat: Seat,
        is_replay: bool,
        want_scene_allowed: bool,
    ) {
        self.tick_with_intent(
            installer,
            snapshot,
            level,
            seat,
            is_replay,
            want_scene_allowed,
            DWELL_SECS,
            &PreloadIntent::default(),
        );
    }

    /// Evaluates preload triggers using live frame-time `dt_secs` (advances
    /// even during RTwP pauses, `H8`) and camera/hover [`PreloadIntent`]
    /// (`H7`, `H9`, `M4`, `M5`, `M6`).
    #[allow(clippy::too_many_arguments)]
    pub fn tick_with_intent(
        &mut self,
        installer: &Arc<Installer>,
        snapshot: &Snapshot,
        level: &Level,
        seat: Seat,
        is_replay: bool,
        want_scene_allowed: bool,
        dt_secs: f32,
        intent: &PreloadIntent,
    ) {
        if is_replay {
            self.stats.suppressed_replay += 1;
            self.clear();
            return;
        }

        let loader = StreamLoader::global();
        loader.expire_stale_warm_scene();

        let budget = HardwareBudget::current();
        if !budget.has_memory_headroom() {
            self.stats.suppressed_low_mem += 1;
            self.clear();
            return;
        }

        if budget.tier == StreamingTier::Potato && snapshot.in_combat {
            self.stats.suppressed_combat += 1;
            self.clear();
            return;
        }

        // Trigger 1: Co-op ReadyCheck (100% accurate target, all tiers, never throttled).
        if let Some(ready) = &snapshot.ready
            && !ready.module.is_empty()
        {
            self.dwell_candidate = None;
            let target_mod = ready.module.to_ascii_lowercase();
            let key = CellKey::module(installer.game, &target_mod);
            let rate_limited = self.last_ready.as_ref().is_some_and(|(m, tick)| {
                *m == target_mod && snapshot.tick.saturating_sub(*tick) < READY_RATE_LIMIT_TICKS
            });
            let already_same = self.current_target.as_ref() == Some(&key);
            if !already_same && !rate_limited {
                let want_scene = want_scene_allowed && budget.speculative_render;
                let ticket = installer.plan_ahead(&target_mod, StreamPriority::P1High, want_scene);
                self.active_ticket = Some(ticket);
                self.current_target = Some(key);
                self.away_since_tick = None;
                self.last_ready = Some((target_mod, snapshot.tick));
                self.stats.ready_check_issued += 1;
            }
            return;
        }

        // Trigger 2: Filtered proximity exits (Standard/High default on; Potato off).
        if !budget.speculative_exits {
            return;
        }

        let dt = if dt_secs.is_finite() {
            dt_secs.clamp(0.0, 0.5)
        } else {
            0.0
        };
        self.clock_secs += f64::from(dt);
        let hover_changed = intent.hovered_entity != self.last_hovered;
        self.last_hovered = intent.hovered_entity;
        self.throttle_accum_secs += dt;
        // Throttle idle proximity scans to ~10 Hz (`M6`), waking immediately on
        // hover change or sooner when actively dwelling on a hovered exit (`Low #11`).
        let wake_interval = if intent.hovered_entity.is_some() && self.dwell_candidate.is_some() {
            HOVER_DWELL_SECS
        } else {
            PRELOAD_TICK_INTERVAL_SECS
        };
        if !hover_changed && self.throttle_accum_secs < wake_interval {
            return;
        }
        let step_dt = std::mem::take(&mut self.throttle_accum_secs);

        let cur_mod = self.current_target.as_ref().and_then(CellKey::module_name);
        let dwell_mod = self.dwell_candidate.as_ref().map(|(m, _)| m.as_str());
        match select_proximity_exit_with_intent(snapshot, level, seat, cur_mod, dwell_mod, intent) {
            Some(cand) if cand.distance_m <= R_PRELOAD_M => {
                self.away_since_tick = None;
                let key = CellKey::module(installer.game, &cand.module);
                if self.current_target.as_ref() == Some(&key) {
                    self.dwell_candidate = None;
                    return;
                }
                // `Low #11`: Start brand-new candidates at 0.0 s (never credit
                // the full arrival `step_dt`) and cap each scan's dwell credit
                // to `PRELOAD_TICK_INTERVAL_SECS` so a single frame hitch cannot
                // fire an un-dwelt walk-past door.
                let credit = step_dt.min(PRELOAD_TICK_INTERVAL_SECS);
                let elapsed = match &mut self.dwell_candidate {
                    Some((tracked, elapsed)) if tracked == &cand.module => {
                        *elapsed += credit;
                        *elapsed
                    }
                    _ => {
                        self.dwell_candidate = Some((cand.module.clone(), 0.0));
                        0.0
                    }
                };
                let required_dwell = if cand.hovered {
                    HOVER_DWELL_SECS
                } else {
                    DWELL_SECS
                };
                if elapsed + 1e-5 < required_dwell {
                    return;
                }
                // `H7` + `Medium #7`: Even hovered exits MUST respect the 3.0 s
                // real-time switch cooldown (works cleanly during RTwP pauses
                // while preventing cursor-sweep churn across dense hubs).
                let cooled_down = self.current_target.is_none()
                    || self.last_exit_switch_secs.is_none_or(|prev| {
                        (self.clock_secs - prev) + 1e-5 >= f64::from(EXIT_SWITCH_COOLDOWN_SECS)
                    });
                if cooled_down {
                    let want_scene = want_scene_allowed && budget.speculative_render;
                    let ticket =
                        installer.plan_ahead(&cand.module, StreamPriority::P2Normal, want_scene);
                    self.active_ticket = Some(ticket);
                    self.current_target = Some(key);
                    self.last_exit_switch_secs = Some(self.clock_secs);
                    self.dwell_candidate = None;
                    self.stats.exit_issued += 1;
                }
            }
            Some(_) => {
                // Inside the 12 m..=18 m hysteresis band for current_target: keep warm.
                self.away_since_tick = None;
                self.dwell_candidate = None;
            }
            None => {
                self.dwell_candidate = None;
                // Outside 18 m (or no valid exit): apply 5 s temporal grace before cancel.
                if self.current_target.is_some() {
                    let since = *self.away_since_tick.get_or_insert(snapshot.tick);
                    if snapshot.tick.saturating_sub(since) >= T_CANCEL_TICKS {
                        self.clear();
                        self.stats.cancelled_hysteresis += 1;
                    }
                }
            }
        }
    }
}

/// Self-check of false-positive door/trigger filters (invoked by M1 probes).
#[cfg(feature = "probes")]
pub fn verify_invariants() -> Result<(), String> {
    use sim::module::{Link, Opens, Toughness};

    fn make_door(target: &str, opens: Opens, plot: bool) -> ObjectData {
        let mut d = ObjectData::unknown("door", [0.0; 3], 0.0);
        d.kind = ObjectKind::Door;
        d.opens = opens;
        d.toughness = Toughness {
            plot,
            ..Toughness::default()
        };
        if !target.is_empty() {
            d.link = Some(Link {
                module: target.to_string(),
                tag: String::new(),
                destination: None,
            });
        }
        d
    }

    let closed = sim::ObjectState::default();
    let open = sim::ObjectState {
        state: 1,
        ..sim::ObjectState::default()
    };
    let mut placeable = make_door("tar_m02af", Opens::Yes, false);
    placeable.kind = ObjectKind::Placeable;

    let ok = is_preloadable_exit("tar_m02aa", &make_door("", Opens::Yes, false), &closed).is_none()
        && is_preloadable_exit(
            "tar_m02aa",
            &make_door("TAR_M02AA", Opens::Yes, false),
            &closed,
        )
        .is_none()
        && is_preloadable_exit(
            "tar_m02aa",
            &make_door("tar_m02af", Opens::Locked, false),
            &closed,
        )
        .is_none()
        && is_preloadable_exit(
            "tar_m02aa",
            &make_door("tar_m02af", Opens::Yes, true),
            &closed,
        )
        .is_none()
        && is_preloadable_exit(
            "tar_m02aa",
            &make_door("tar_m02af", Opens::Never, false),
            &closed,
        )
        .is_none()
        && is_preloadable_exit(
            "tar_m02aa",
            &make_door("tar_m02af", Opens::Never, false),
            &open,
        )
        .as_deref()
            == Some("tar_m02af")
        && is_preloadable_exit(
            "tar_m02aa",
            &make_door("tar_m02af", Opens::Yes, false),
            &closed,
        )
        .as_deref()
            == Some("tar_m02af")
        && is_preloadable_exit("tar_m02aa", &placeable, &closed).is_none();
    if !ok {
        return Err("preload exit filter invariant failed".into());
    }

    // S2 PR 1.3 Guardrail invariants: look-cone tie-break, top-down pitch guard,
    // hover priority, dwell reset margin, and MAX_STANDBY_CELLS constant.
    if MAX_STANDBY_CELLS != 2 {
        return Err(format!(
            "MAX_STANDBY_CELLS must be 2, got {MAX_STANDBY_CELLS}"
        ));
    }
    // Verify every StreamingTier respects `1 + MAX_STANDBY_CELLS` (`Low #10`).
    for tier in [
        StreamingTier::Potato,
        StreamingTier::Standard,
        StreamingTier::High,
    ] {
        let cap = HardwareBudget::preset(tier, 16 * (1 << 30), 8 * (1 << 30), 8, None)
            .max_resident_render_cells;
        if cap > 1 + MAX_STANDBY_CELLS {
            return Err(format!(
                "tier {tier:?} max_resident_render_cells={cap} exceeds 1 + MAX_STANDBY_CELLS"
            ));
        }
    }
    let mut d_east = make_door("dest_east", Opens::Yes, false);
    d_east.tag = "door_east".into();
    d_east.position = [6.0, 0.0, 0.0];
    let mut d_north = make_door("dest_north", Opens::Yes, false);
    d_north.tag = "door_north".into();
    d_north.position = [0.0, 6.0, 0.0];
    let mut d_west = make_door("dest_west", Opens::Yes, false);
    d_west.tag = "door_west".into();
    d_west.position = [-6.0, 0.0, 0.0];
    let mod_data = sim::module::ModuleData {
        game: "k1".into(),
        name: "hub_mod".into(),
        title: String::new(),
        area: "hub_area".into(),
        area_title: String::new(),
        area_tag: String::new(),
        entry: sim::module::Spot {
            position: [0.0, 0.0, 0.0],
            yaw: 0.0,
        },
        placements: vec![
            sim::module::Placement::Own(d_east),
            sim::module::Placement::Own(d_north),
            sim::module::Placement::Own(d_west),
        ],
        templates: Default::default(),
        repute: Default::default(),
        force_costs: Vec::new(),
        force_items: Vec::new(),
        globals: Default::default(),
        module_scripts: Vec::new(),
        area_scripts: Vec::new(),
        minutes_per_hour: 2,
        players: 1,
        map: None,
        traps: Vec::new(),
        bags: Vec::new(),
        area_stealth: Default::default(),
        ranges: Default::default(),
        encounter_tables: Default::default(),
        disable_transit: false,
        unescapable: false,
        force: Default::default(),
    };
    let level = Level::arena().with_module(mod_data);
    let mut world = sim::SimWorld::new(sim::WorldConfig::one_seat(), level.clone())
        .map_err(|e| format!("S2 hub SimWorld failed: {e:?}"))?;
    let snap = world.snapshot();
    let west_id = snap
        .entities
        .iter()
        .find(|e| e.object.is_some() && (e.position[0] + 6.0).abs() < 0.2)
        .map(|e| e.id)
        .ok_or("S2 missing west door entity")?;

    // 1. Equidistant hub: yaw = pi/2 (+Y north) MUST select `dest_north` via look cone.
    let look_north = PreloadIntent {
        camera_yaw: Some(std::f32::consts::FRAC_PI_2),
        camera_pitch: Some(0.0),
        hovered_entity: None,
    };
    let picked_north =
        select_proximity_exit_with_intent(&snap, &level, Seat(0), None, None, &look_north)
            .ok_or("S2 look_north returned None")?;
    if picked_north.module != "dest_north" {
        return Err(format!(
            "S2 look-cone failed: expected dest_north, got {}",
            picked_north.module
        ));
    }

    // 2. Top-down pitch (> 60°, `H9`): look-cone bonus MUST be suppressed (no NaN, score == dist).
    let top_down = PreloadIntent {
        camera_yaw: Some(std::f32::consts::FRAC_PI_2),
        camera_pitch: Some(1.35),
        hovered_entity: None,
    };
    let picked_td =
        select_proximity_exit_with_intent(&snap, &level, Seat(0), None, None, &top_down)
            .ok_or("S2 top_down returned None")?;
    if !picked_td.score.is_finite() || (picked_td.score - picked_td.distance_m).abs() > 1e-3 {
        return Err(format!(
            "S2 H9 pitch guard failed: score={} dist={}",
            picked_td.score, picked_td.distance_m
        ));
    }

    // 3. Hover overrides look-cone even when looking east while hovering west door.
    let hover_west = PreloadIntent {
        camera_yaw: Some(0.0),
        camera_pitch: Some(0.0),
        hovered_entity: Some(west_id),
    };
    let picked_hover =
        select_proximity_exit_with_intent(&snap, &level, Seat(0), None, None, &hover_west)
            .ok_or("S2 hover_west returned None")?;
    if picked_hover.module != "dest_west" || !picked_hover.hovered {
        return Err(format!(
            "S2 hover failed: expected hovered dest_west, got {picked_hover:?}"
        ));
    }

    // 4. Dwell reset margin (`M5`, `Low #12`): tracking the LAST placement
    // (`dest_west`, which otherwise loses tie-breaks to `dest_east`) MUST win
    // via `DWELL_RESET_MARGIN_M`!
    let sticky = select_proximity_exit_with_intent(
        &snap,
        &level,
        Seat(0),
        None,
        Some("dest_west"),
        &PreloadIntent::default(),
    )
    .ok_or("S2 dwell stickiness returned None")?;
    if sticky.module != "dest_west" {
        return Err(format!(
            "S2 M5 dwell stickiness failed: expected dest_west, got {}",
            sticky.module
        ));
    }
    Ok(())
}
