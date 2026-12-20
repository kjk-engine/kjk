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

use sim::module::{ObjectData, ObjectKind};
use sim::{Kind, Level, Seat, Snapshot};

use crate::hardware_budget::{HardwareBudget, StreamingTier};
use crate::lifecycle::Installer;
use crate::stream_loader::{CellKey, PlanTicket, StreamLoader, StreamPriority};

/// Distance (metres) at which a valid exit becomes eligible for speculative
/// preloading.
pub const R_PRELOAD_M: f32 = 12.0;

/// Distance (metres) beyond which an already-preloaded exit starts its cancel
/// cooldown timer (spatial hysteresis).
pub const R_CANCEL_M: f32 = 18.0;

/// Ticks (5 seconds at 125 Hz) the player must stay beyond `R_CANCEL_M` before
/// an unused speculative ticket is cancelled (temporal hysteresis).
pub const T_CANCEL_TICKS: u64 = 625;

/// Minimum ticks between re-issuing a `ReadyCheck` preload for the same module.
const READY_RATE_LIMIT_TICKS: u64 = 250;

/// Minimum ticks (3 s at 125 Hz) between switching proximity preload targets
/// in a dense multi-exit hub so camera/walk oscillation cannot churn tickets (M4).
const EXIT_SWITCH_COOLDOWN_TICKS: u64 = 375;

/// Stickiness bonus (metres) given to the currently tracked exit in multi-exit
/// hubs so small camera/walk jitters do not thrash between adjacent doors.
const HUB_STICKINESS_M: f32 = 1.5;

/// A validated proximity exit candidate.
#[derive(Debug, Clone, PartialEq)]
pub struct ExitCandidate {
    pub module: String,
    pub distance_m: f32,
    pub score: f32,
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
        // Lower score wins: distance minus small heading-alignment & stickiness
        // bonuses so hubs converge smoothly on the exit the player walks toward.
        let flat = (dx * dx + dy * dy).sqrt().max(0.001);
        let heading_bonus = facing.map_or(0.0, |f| {
            let dot = ((dx / flat) * f[0] + (dy / flat) * f[1]).clamp(-1.0, 1.0);
            dot.max(0.0) * 1.5
        });
        let stickiness = if is_current { HUB_STICKINESS_M } else { 0.0 };
        let score = dist - heading_bonus - stickiness;
        if best.as_ref().is_none_or(|b| score < b.score) {
            best = Some(ExitCandidate {
                module: target_mod,
                distance_m: dist,
                score,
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
    last_exit_switch_tick: Option<u64>,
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
        StreamLoader::global().clear_warm_scene();
    }

    /// Called when a real `Snapshot::transition` starts for `target_module`.
    /// Cancels any non-matching speculative ticket so `P0Critical` owns the machine.
    pub fn on_transition(&mut self, target_module: &str) {
        let matches = self
            .current_target
            .as_ref()
            .is_some_and(|k| k.module.eq_ignore_ascii_case(target_module));
        if !matches {
            self.active_ticket = None;
        }
        self.current_target = None;
        self.away_since_tick = None;
    }

    /// Evaluates preload triggers after a live simulation step.
    pub fn tick(
        &mut self,
        installer: &Arc<Installer>,
        snapshot: &Snapshot,
        level: &Level,
        seat: Seat,
        is_replay: bool,
        want_scene_allowed: bool,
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

        // Trigger 1: Co-op ReadyCheck (100% accurate target, all tiers).
        if let Some(ready) = &snapshot.ready
            && !ready.module.is_empty()
        {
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

        let cur_mod = self.current_target.as_ref().map(|k| k.module.as_str());
        match select_proximity_exit(snapshot, level, seat, cur_mod) {
            Some(cand) if cand.distance_m <= R_PRELOAD_M => {
                self.away_since_tick = None;
                let key = CellKey::module(installer.game, &cand.module);
                if self.current_target.as_ref() != Some(&key) {
                    let cooled_down = self.current_target.is_none()
                        || self.last_exit_switch_tick.is_none_or(|prev| {
                            snapshot.tick.saturating_sub(prev) >= EXIT_SWITCH_COOLDOWN_TICKS
                        });
                    if cooled_down {
                        let want_scene = want_scene_allowed && budget.speculative_render;
                        let ticket = installer.plan_ahead(
                            &cand.module,
                            StreamPriority::P2Normal,
                            want_scene,
                        );
                        self.active_ticket = Some(ticket);
                        self.current_target = Some(key);
                        self.last_exit_switch_tick = Some(snapshot.tick);
                        self.stats.exit_issued += 1;
                    }
                }
            }
            Some(_) => {
                // Inside the 12 m..=18 m hysteresis band for current_target: keep warm.
                self.away_since_tick = None;
            }
            None => {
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
    if ok {
        Ok(())
    } else {
        Err("preload exit filter invariant failed".into())
    }
}
