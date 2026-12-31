//! Host-authoritative multi-cell residency controller (`PR 4.3b` / `M4-17` / `H13`).
//!
//! Governs cell lifecycle transitions cleanly with spatial + temporal hysteresis,
//! keep-alive pins, the universe's own limit of active cells
//! (`UniverseMode::max_active_cells`, the same on every machine),
//! and a last-resort deterministic portal-barrier fallback (`HoldPortalBarrier`) if an
//! avatar sprints into a mandatory seam before off-thread `PreparedCellData` finishes.
//!
//! State machine:
//! `Unloaded -> Preparing -> CpuReady -> (GpuStaging -> ResidentHidden ->) Active -> Cooldown -> Demoting -> Unloaded`

use std::collections::BTreeMap;

use bevy::prelude::Resource;
use sim::{CellId, DEFAULT_ACTIVE_CELLS, MAX_ACTIVE_CELLS, OutOfLimits, UniverseMode, within};

use crate::hardware_budget::{GpuStreamingClass, HardwareBudget};
use crate::stream_loader::CellKey;

/// Minimum temporal grace before an unpinned active cell can be demoted (5 s at 125 Hz).
pub const MIN_COOLDOWN_TICKS: u64 = 625;

/// Maximum temporal grace before an unpinned active cell can be demoted (10 s at 125 Hz).
pub const MAX_COOLDOWN_TICKS: u64 = 1250;

/// The most metres, seconds, or metres per second in a [`StreamPolicyConfig`].
/// It is far above every useful number, and it keeps out infinity.
const MOST: f32 = 100_000.0;

/// Lifecycle state of one cell managed by [`StreamPolicy`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CellResidencyState {
    Unloaded,
    Preparing,
    CpuReady,
    GpuStaging,
    ResidentHidden,
    Active,
    Cooldown { remaining_ticks: u64 },
    Demoting,
}

impl CellResidencyState {
    /// Whether this cell currently counts against the active-sim residency cap.
    pub const fn counts_toward_active_cap(self) -> bool {
        matches!(self, Self::Active | Self::Cooldown { .. } | Self::Demoting)
    }

    /// Whether this cell's CPU-side `PreparedCellData` is already ready for
    /// in-band activation without blocking a mandatory portal seam.
    pub const fn is_cpu_ready_or_active(self) -> bool {
        matches!(
            self,
            Self::CpuReady
                | Self::GpuStaging
                | Self::ResidentHidden
                | Self::Active
                | Self::Cooldown { .. }
        )
    }
}

/// Spatial, temporal, and hardware-budget parameters for [`StreamPolicy`].
/// Only [`StreamPolicyConfig::new`] makes one, so its numbers are always within
/// their limits.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StreamPolicyConfig {
    /// Distance (m) from a portal seam at which a ready cell activates into `Universe`.
    r_activate_m: f32,
    /// Preload distance (m). It is at least `1.25 * r_activate_m`, and at least
    /// as far as a player at the highest speed gets while a cell loads.
    pub(crate) r_preload_m: f32,
    /// Unload/cooldown entry distance (m), at least `1.35 * r_preload_m`.
    pub(crate) r_unload_m: f32,
    /// Cooldown grace period (in 125 Hz ticks) before demoting an unpinned cell (`625..=1250`).
    pub(crate) cooldown_ticks: u64,
    /// The universe's limit of simultaneously active cells
    /// (`1..=sim::MAX_ACTIVE_CELLS`).
    pub(crate) max_active_cells: u16,
    /// Whether GPU background staging (`CpuReady -> GpuStaging -> ResidentHidden`) is enabled.
    gpu_staging_enabled: bool,
}

impl Default for StreamPolicyConfig {
    fn default() -> Self {
        Self::with(DEFAULT_ACTIVE_CELLS, true).expect("the usual numbers are within their limits")
    }
}

impl StreamPolicyConfig {
    /// The policy with these numbers. A number outside of its limits is an error.
    /// `max_speed_mps` is the highest speed (m/s) at which a player travels, and
    /// `worst_case_sim_load_s` is how long (s) a cell loads at most.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        r_activate_m: f32,
        r_preload_m: f32,
        r_unload_m: f32,
        max_speed_mps: f32,
        worst_case_sim_load_s: f32,
        cooldown_ticks: u64,
        max_active_cells: u16,
        gpu_staging_enabled: bool,
    ) -> Result<Self, OutOfLimits> {
        let mode = UniverseMode::multi_cell(max_active_cells)?;
        let ticks = MIN_COOLDOWN_TICKS..=MAX_COOLDOWN_TICKS;
        let from = |what, given, least: f32| within(what, given, least..=MOST);
        let speed = from("the highest speed", max_speed_mps, 0.0)?;
        let loading_s = from("the longest loading time", worst_case_sim_load_s, 0.0)?;
        let r_activate_m = from("the distance that activates a cell", r_activate_m, 1.0)?;
        let least_preload_m = (r_activate_m * 1.25).max(r_activate_m + speed * loading_s);
        let r_preload_m = from(
            "the distance that loads a cell",
            r_preload_m,
            least_preload_m,
        )?;
        let least_unload_m = r_preload_m * 1.35;
        Ok(Self {
            r_activate_m,
            r_preload_m,
            r_unload_m: from(
                "the distance that unloads a cell",
                r_unload_m,
                least_unload_m,
            )?,
            cooldown_ticks: within("the ticks before a cell unloads", cooldown_ticks, ticks)?,
            max_active_cells: mode.max_active_cells(),
            gpu_staging_enabled,
        })
    }

    /// The usual distances and times.
    fn with(max_active_cells: u16, gpu_staging_enabled: bool) -> Result<Self, OutOfLimits> {
        Self::new(
            8.0,
            16.0,
            26.0,
            9.0,
            0.75,
            750,
            max_active_cells,
            gpu_staging_enabled,
        )
    }

    /// The policy for a universe of the given mode. The hardware decides
    /// whether the GPU gets a cell in the background (`H13`). It does not decide
    /// how many cells are active, because everybody in a session has to step
    /// the same ones.
    pub fn for_universe(
        mode: UniverseMode,
        budget: &HardwareBudget,
        gpu: &GpuStreamingClass,
    ) -> Result<Self, OutOfLimits> {
        Self::with(
            mode.max_active_cells(),
            gpu.allows_background_staging(budget),
        )
    }

    /// The policy of a host whose universe says before each tick how many cells can be
    /// active ([`StreamPolicy::set_active_budget`]). The policy has no lower limit of its
    /// own. The space around a ship and the room in which somebody stands count too, so an
    /// area behind a port of a station would find no free place with a low limit.
    pub fn for_host() -> Self {
        Self::with(MAX_ACTIVE_CELLS, false).expect("the usual numbers are within their limits")
    }

    /// The same policy for a host that makes no scenes of its cells, so that no
    /// cell waits for the graphics card.
    pub fn without_scenes(self) -> Self {
        Self {
            gpu_staging_enabled: false,
            ..self
        }
    }

    /// How many ticks a cell that nobody needs stays active.
    pub fn cooldown_ticks(&self) -> u64 {
        self.cooldown_ticks
    }
}

/// Keep-alive pins preventing a cell from entering `Cooldown` or being demoted.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CellKeepAlivePins {
    /// Any player seat is currently inside this cell.
    pub occupied_seats: bool,
    /// Active melee / JA single-authority band engagement or cross-seam fight.
    pub active_seam_engagement: bool,
    /// Referenced as a parent or child moving frame by another active cell.
    pub parent_or_child_frame: bool,
    /// Scripted / quest keep-alive pin.
    pub quest_pin: bool,
    /// A player of a session with several cells is sent the cell, or will be.
    pub in_a_players_set: bool,
    /// The same, but only because the cell is behind an open doorway that is
    /// near, or was. It goes when a character waits in a doorway to another cell
    /// and there is no other place for that one.
    pub near_a_player: bool,
}

impl CellKeepAlivePins {
    pub const fn any(self) -> bool {
        self.occupied_seats
            || self.active_seam_engagement
            || self.parent_or_child_frame
            || self.quest_pin
            || self.in_a_players_set
            || self.near_a_player
    }

    /// Whether the cell can go for one that a character waits for (`waited_for`)
    /// or for another one.
    fn lets_go(mut self, waited_for: bool) -> bool {
        self.near_a_player &= !waited_for;
        !self.any()
    }
}

/// Per-tick observation of one candidate cell's proximity and pin status.
#[derive(Clone, Debug, PartialEq)]
pub struct CellApproachSample {
    pub cell_id: CellId,
    pub key: CellKey,
    /// Closest distance (m) from any player seat to this cell's portal seam (`0.0` if inside).
    pub distance_to_seam_m: f32,
    /// True when an avatar has reached the mandatory crossing threshold of this portal.
    pub mandatory_seam_reached: bool,
    pub pins: CellKeepAlivePins,
}

/// Deterministic host action emitted by [`StreamPolicy::evaluate_tick`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StreamPolicyAction {
    /// Kick off off-thread campaign-independent `PreparedCellData` build.
    BeginPrepare { cell_id: CellId, key: CellKey },
    /// Cancel an in-flight off-thread prepare because the player walked well outside `R_unload`.
    CancelPrepare { cell_id: CellId },
    /// Stage GPU resources into a hidden resident render cell (`ActiveScenes::mount_hidden`).
    BeginGpuStage { cell_id: CellId, key: CellKey },
    /// Activate the cell in-band on `UniverseStepper` (`StepCmd::ActivateCell`) and record in `.kjkr`.
    ActivateCell { cell_id: CellId, key: CellKey },
    /// Demote the cell in-band on `UniverseStepper` (`StepCmd::DemoteCell`) and record in `.kjkr`.
    DemoteCell { cell_id: CellId },
    /// Evict the hidden/demoted render cell from `ActiveScenes`.
    EvictRender { cell_id: CellId },
    /// Last-resort deterministic portal-barrier fallback: an avatar reached a mandatory
    /// seam before `PreparedCellData` finished; hold traversal cleanly until `ReleasePortalBarrier`.
    HoldPortalBarrier { cell_id: CellId },
    /// Release a previously held portal barrier once the target cell is ready/active.
    ReleasePortalBarrier { cell_id: CellId },
}

/// Internal tracking record for one cell in [`StreamPolicy`].
#[derive(Clone, Debug)]
pub struct CellResidencyRecord {
    pub key: CellKey,
    pub state: CellResidencyState,
    pub last_active_tick: u64,
    pub last_distance_m: f32,
    pub barrier_held: bool,
    pub pins: CellKeepAlivePins,
    /// The cell could not be stored. No other cell takes its place before this
    /// tick, so the host does not ask again in every tick.
    stays_until: u64,
    /// A character waits for the cell, and no active cell can go for it.
    no_room: bool,
}

/// Host-authoritative multi-cell residency controller (`PR 4.3b` / `M4-17`).
#[derive(Resource, Clone, Debug)]
pub struct StreamPolicy {
    config: StreamPolicyConfig,
    cells: BTreeMap<CellId, CellResidencyRecord>,
    /// Active cells managed outside `StreamPolicy` (for example universe-owned
    /// living space cells) that still count against `max_active_cells`.
    living_active: usize,
    /// Optional host-reported `max_active_cells` cap tightening `config.max_active_cells`.
    host_max_active: Option<usize>,
    prepare_starts: u64,
    activations: u64,
    demotions: u64,
    barrier_holds: u64,
}

impl Default for StreamPolicy {
    fn default() -> Self {
        Self::new(StreamPolicyConfig::default())
    }
}

impl StreamPolicy {
    pub fn new(config: StreamPolicyConfig) -> Self {
        Self {
            config,
            cells: BTreeMap::new(),
            living_active: 0,
            host_max_active: None,
            prepare_starts: 0,
            activations: 0,
            demotions: 0,
            barrier_holds: 0,
        }
    }

    /// Reports how many active slots are held outside `StreamPolicy` (such as
    /// universe-owned living cells) and the universe's `max_active_cells` cap.
    pub fn set_active_budget(&mut self, living: usize, max_active: usize) {
        self.living_active = living;
        self.host_max_active = Some(max_active);
    }

    pub fn config(&self) -> &StreamPolicyConfig {
        &self.config
    }

    pub fn state(&self, cell_id: CellId) -> CellResidencyState {
        self.cells
            .get(&cell_id)
            .map_or(CellResidencyState::Unloaded, |r| r.state)
    }

    pub fn is_barrier_held(&self, cell_id: CellId) -> bool {
        self.cells.get(&cell_id).is_some_and(|r| r.barrier_held)
    }

    /// Whether a character waits for a cell that is loaded, and all active cells
    /// have to stay.
    pub fn has_no_room(&self, cell_id: CellId) -> bool {
        let waits = |r: &CellResidencyRecord| r.no_room && r.state != CellResidencyState::Active;
        self.cells.get(&cell_id).is_some_and(waits)
    }

    pub fn prepare_starts(&self) -> u64 {
        self.prepare_starts
    }

    pub fn activations(&self) -> u64 {
        self.activations
    }

    pub fn demotions(&self) -> u64 {
        self.demotions
    }

    pub fn barrier_holds(&self) -> u64 {
        self.barrier_holds
    }

    /// Number of cells currently counted against `config.max_active_cells`
    /// (`Active`, `Cooldown`, or `Demoting`).
    pub fn active_cell_count(&self) -> usize {
        self.cells
            .values()
            .filter(|r| r.state.counts_toward_active_cap())
            .count()
    }

    /// Registers an already-active initial cell (e.g. `CellId::ROOT` at game start).
    pub fn seed_active(&mut self, cell_id: CellId, key: CellKey, tick: u64) {
        self.cells.insert(
            cell_id,
            CellResidencyRecord {
                key,
                state: CellResidencyState::Active,
                last_active_tick: tick,
                last_distance_m: 0.0,
                barrier_held: false,
                pins: CellKeepAlivePins {
                    occupied_seats: true,
                    ..CellKeepAlivePins::default()
                },
                stays_until: 0,
                no_room: false,
            },
        );
    }

    /// Called when off-thread `StreamLoader` finishes building `PreparedCellData`.
    pub fn notify_cpu_ready(&mut self, cell_id: CellId) {
        if let Some(rec) = self.cells.get_mut(&cell_id)
            && rec.state == CellResidencyState::Preparing
        {
            rec.state = CellResidencyState::CpuReady;
        }
    }

    /// Called when off-thread `StreamLoader` fails or is cancelled.
    pub fn notify_prepare_failed(&mut self, cell_id: CellId) {
        if let Some(rec) = self.cells.get_mut(&cell_id)
            && rec.state == CellResidencyState::Preparing
        {
            rec.state = CellResidencyState::Unloaded;
        }
    }

    /// Called when hidden GPU staging finishes (`ActiveScenes::mount_hidden` ready).
    pub fn notify_gpu_resident(&mut self, cell_id: CellId) {
        if let Some(rec) = self.cells.get_mut(&cell_id)
            && rec.state == CellResidencyState::GpuStaging
        {
            rec.state = CellResidencyState::ResidentHidden;
        }
    }

    /// Called when `UniverseStepper` confirms in-band `ActivateCell` completed (`M9`).
    pub fn notify_activated(&mut self, cell_id: CellId, tick: u64) {
        if let Some(rec) = self.cells.get_mut(&cell_id)
            && matches!(
                rec.state,
                CellResidencyState::CpuReady
                    | CellResidencyState::GpuStaging
                    | CellResidencyState::ResidentHidden
                    | CellResidencyState::Active
            )
        {
            rec.state = CellResidencyState::Active;
            rec.last_active_tick = tick;
        }
    }

    /// Called when a cell did not become active after `ActivateCell`.
    pub fn notify_activation_failed(&mut self, cell_id: CellId) {
        if let Some(rec) = self.cells.get_mut(&cell_id) {
            rec.state = CellResidencyState::Unloaded;
            rec.no_room = false;
        }
    }

    /// The cells that are being loaded, are loaded or are active, by rising id.
    pub fn resident(&self) -> impl Iterator<Item = CellId> {
        let resident = |rec: &CellResidencyRecord| rec.state != CellResidencyState::Unloaded;
        (self.cells.iter())
            .filter(move |(_, rec)| resident(rec))
            .map(|(&cell_id, _)| cell_id)
    }

    /// Called when `UniverseStepper` confirms in-band `DemoteCell` completed.
    pub fn notify_demoted(&mut self, cell_id: CellId) {
        if let Some(rec) = self.cells.get_mut(&cell_id)
            && rec.state == CellResidencyState::Demoting
        {
            rec.state = CellResidencyState::Unloaded;
            rec.barrier_held = false;
        }
    }

    /// Called when a cell was not stored after `DemoteCell` in `tick`. It is
    /// active again, and it is stored after another cooldown.
    pub fn notify_demotion_refused(&mut self, cell_id: CellId, tick: u64) {
        if let Some(rec) = self.cells.get_mut(&cell_id)
            && rec.state == CellResidencyState::Demoting
        {
            rec.state = CellResidencyState::Active;
            rec.stays_until = tick + self.config.cooldown_ticks;
        }
    }

    /// Evaluates one simulation tick deterministically (sorted by `CellId`) and emits
    /// all host residency actions while strictly enforcing spatial/temporal hysteresis,
    /// keep-alive pins, `max_active_cells`, and deterministic portal-barrier fallback.
    pub fn evaluate_tick(
        &mut self,
        tick: u64,
        samples: &[CellApproachSample],
    ) -> Vec<StreamPolicyAction> {
        let mut sorted: Vec<&CellApproachSample> = samples.iter().collect();
        sorted.sort_by_key(|s| s.cell_id);

        let r_preload = self.config.r_preload_m;
        let r_activate = self.config.r_activate_m;
        let r_unload = self.config.r_unload_m;
        let cooldown_ticks = self.config.cooldown_ticks;
        let gpu_stage = self.config.gpu_staging_enabled;

        let mut actions = Vec::new();

        // Pass 1: update observations, decay cooldowns, handle cancellations & demotions
        // so freed slots are immediately available before Pass 2 activations.
        for sample in &sorted {
            let rec = self
                .cells
                .entry(sample.cell_id)
                .or_insert_with(|| CellResidencyRecord {
                    key: sample.key.clone(),
                    state: CellResidencyState::Unloaded,
                    last_active_tick: tick,
                    last_distance_m: sample.distance_to_seam_m,
                    barrier_held: false,
                    pins: sample.pins,
                    stays_until: 0,
                    no_room: false,
                });
            rec.no_room &= sample.mandatory_seam_reached && rec.state != CellResidencyState::Active;
            rec.key = sample.key.clone();
            rec.last_distance_m = sample.distance_to_seam_m;
            rec.pins = sample.pins;

            // Mandatory-seam deterministic portal-barrier fallback (`S7` / `M4-17` / `M9`):
            // Hold barrier whenever a mandatory seam is reached and the cell is NOT YET
            // `Active` (never lift prematurely at `CpuReady` before activation succeeds!).
            if sample.mandatory_seam_reached && rec.state != CellResidencyState::Active {
                if !rec.barrier_held {
                    rec.barrier_held = true;
                    self.barrier_holds += 1;
                    actions.push(StreamPolicyAction::HoldPortalBarrier {
                        cell_id: sample.cell_id,
                    });
                }
            } else if rec.barrier_held && rec.state == CellResidencyState::Active {
                rec.barrier_held = false;
                actions.push(StreamPolicyAction::ReleasePortalBarrier {
                    cell_id: sample.cell_id,
                });
            }

            match rec.state {
                CellResidencyState::Active => {
                    if !sample.pins.any() && sample.distance_to_seam_m >= r_unload {
                        rec.state = CellResidencyState::Cooldown {
                            remaining_ticks: cooldown_ticks,
                        };
                    } else {
                        rec.last_active_tick = tick;
                    }
                }
                CellResidencyState::Cooldown { remaining_ticks } => {
                    // Spatial hysteresis re-entry: returning inside `r_unload` (or
                    // acquiring any keep-alive pin) immediately cancels cooldown -> 0 thrash!
                    if sample.pins.any() || sample.distance_to_seam_m < r_unload {
                        rec.state = CellResidencyState::Active;
                        rec.last_active_tick = tick;
                    } else if remaining_ticks <= 1 {
                        rec.state = CellResidencyState::Demoting;
                        self.demotions += 1;
                        actions.push(StreamPolicyAction::DemoteCell {
                            cell_id: sample.cell_id,
                        });
                        actions.push(StreamPolicyAction::EvictRender {
                            cell_id: sample.cell_id,
                        });
                    } else {
                        rec.state = CellResidencyState::Cooldown {
                            remaining_ticks: remaining_ticks - 1,
                        };
                    }
                }
                CellResidencyState::Preparing => {
                    if !sample.pins.any()
                        && !sample.mandatory_seam_reached
                        && sample.distance_to_seam_m >= r_unload
                    {
                        rec.state = CellResidencyState::Unloaded;
                        actions.push(StreamPolicyAction::CancelPrepare {
                            cell_id: sample.cell_id,
                        });
                    }
                }
                CellResidencyState::CpuReady
                | CellResidencyState::GpuStaging
                | CellResidencyState::ResidentHidden => {
                    if !sample.pins.any()
                        && !sample.mandatory_seam_reached
                        && sample.distance_to_seam_m >= r_unload
                    {
                        let had_render = matches!(
                            rec.state,
                            CellResidencyState::GpuStaging | CellResidencyState::ResidentHidden
                        );
                        rec.state = CellResidencyState::Unloaded;
                        if had_render {
                            actions.push(StreamPolicyAction::EvictRender {
                                cell_id: sample.cell_id,
                            });
                        }
                    }
                }
                CellResidencyState::Unloaded | CellResidencyState::Demoting => {}
            }
        }

        // Pass 2: preloads, GPU staging, and cap-checked activations. A cell for
        // which a character waits goes first, so no other one takes a free slot.
        // The first step of a new cell takes longer than its other ones, so only
        // one cell becomes active in a tick.
        sorted.sort_by_key(|s| !s.mandatory_seam_reached);
        let activations_before = self.activations;
        for sample in &sorted {
            let Some(state) = self.cells.get(&sample.cell_id).map(|r| r.state) else {
                continue;
            };
            let wants_preload = sample.distance_to_seam_m <= r_preload
                || sample.mandatory_seam_reached
                || sample.pins.any();
            let wants_activate = sample.distance_to_seam_m <= r_activate
                || sample.mandatory_seam_reached
                || sample.pins.any();

            match state {
                CellResidencyState::CpuReady
                | CellResidencyState::GpuStaging
                | CellResidencyState::ResidentHidden
                    if wants_activate && self.activations > activations_before => {}
                CellResidencyState::Unloaded if wants_preload => {
                    if let Some(rec) = self.cells.get_mut(&sample.cell_id) {
                        rec.state = CellResidencyState::Preparing;
                    }
                    self.prepare_starts += 1;
                    actions.push(StreamPolicyAction::BeginPrepare {
                        cell_id: sample.cell_id,
                        key: sample.key.clone(),
                    });
                }
                CellResidencyState::CpuReady => {
                    if wants_activate {
                        if self.ensure_active_slot(sample, tick, &mut actions) {
                            if let Some(rec) = self.cells.get_mut(&sample.cell_id) {
                                rec.state = CellResidencyState::Active;
                                rec.last_active_tick = tick;
                                if rec.barrier_held {
                                    rec.barrier_held = false;
                                    actions.push(StreamPolicyAction::ReleasePortalBarrier {
                                        cell_id: sample.cell_id,
                                    });
                                }
                            }
                            self.activations += 1;
                            actions.push(StreamPolicyAction::ActivateCell {
                                cell_id: sample.cell_id,
                                key: sample.key.clone(),
                            });
                        } else if sample.mandatory_seam_reached {
                            // M9: all active slots are pinned — keep the portal barrier held!
                            if let Some(rec) = self.cells.get_mut(&sample.cell_id)
                                && !rec.barrier_held
                            {
                                rec.barrier_held = true;
                                self.barrier_holds += 1;
                                actions.push(StreamPolicyAction::HoldPortalBarrier {
                                    cell_id: sample.cell_id,
                                });
                            }
                        }
                    } else if gpu_stage && wants_preload {
                        if let Some(rec) = self.cells.get_mut(&sample.cell_id) {
                            rec.state = CellResidencyState::GpuStaging;
                        }
                        actions.push(StreamPolicyAction::BeginGpuStage {
                            cell_id: sample.cell_id,
                            key: sample.key.clone(),
                        });
                    }
                }
                CellResidencyState::GpuStaging | CellResidencyState::ResidentHidden
                    if wants_activate && self.ensure_active_slot(sample, tick, &mut actions) =>
                {
                    if let Some(rec) = self.cells.get_mut(&sample.cell_id) {
                        rec.state = CellResidencyState::Active;
                        rec.last_active_tick = tick;
                        if rec.barrier_held {
                            rec.barrier_held = false;
                            actions.push(StreamPolicyAction::ReleasePortalBarrier {
                                cell_id: sample.cell_id,
                            });
                        }
                    }
                    self.activations += 1;
                    actions.push(StreamPolicyAction::ActivateCell {
                        cell_id: sample.cell_id,
                        key: sample.key.clone(),
                    });
                }
                _ => {}
            }
        }

        actions
    }

    /// Ensures there is room under `max_active` before activating the cell of `entering`.
    /// Evicts the lowest-priority unpinned `Cooldown` cell (or farthest unpinned `Active`
    /// cell) if at capacity; returns `false` if every active cell is pinned!
    /// When a character waits for the cell, one that is only near a player can go too.
    fn ensure_active_slot(
        &mut self,
        entering: &CellApproachSample,
        tick: u64,
        actions: &mut Vec<StreamPolicyAction>,
    ) -> bool {
        let policy_cap = usize::from(self.config.max_active_cells);
        let total_cap = self
            .host_max_active
            .map_or(policy_cap, |cap| cap.min(policy_cap));
        let max_active = total_cap.saturating_sub(self.living_active);
        let active = self.active_cell_count();
        if active < max_active {
            return true;
        }
        // A cell on its way out leaves a free slot once `notify_demoted` confirms
        // it, so asking again before then must not send a second cell away.
        let demoting = (self.cells.values())
            .filter(|rec| rec.state == CellResidencyState::Demoting)
            .count();
        if active - demoting < max_active {
            return false;
        }
        let waited_for = entering.mandatory_seam_reached;
        let can_go = |cid: CellId, rec: &CellResidencyRecord| {
            cid != entering.cell_id && rec.pins.lets_go(waited_for) && rec.stays_until <= tick
        };
        // Prefer evicting an unpinned `Cooldown` cell with the lowest remaining ticks.
        let cooldown_victim = self
            .cells
            .iter()
            .filter(|&(&cid, rec)| {
                can_go(cid, rec) && matches!(rec.state, CellResidencyState::Cooldown { .. })
            })
            .min_by_key(|&(&cid, rec)| {
                let rem = match rec.state {
                    CellResidencyState::Cooldown { remaining_ticks } => remaining_ticks,
                    _ => u64::MAX,
                };
                (rem, cid)
            })
            .map(|(&cid, _)| cid);

        // Otherwise evict the farthest unpinned `Active` cell (deterministic tie-break by `CellId`).
        let victim = cooldown_victim.or_else(|| {
            self.cells
                .iter()
                .filter(|&(&cid, rec)| can_go(cid, rec) && rec.state == CellResidencyState::Active)
                .max_by(|(cid_a, a), (cid_b, b)| {
                    let near = |rec: &CellResidencyRecord| rec.pins.near_a_player;
                    (near(b).cmp(&near(a)))
                        .then_with(|| a.last_distance_m.total_cmp(&b.last_distance_m))
                        .then_with(|| cid_a.cmp(cid_b))
                })
                .map(|(&cid, _)| cid)
        });

        if let Some(rec) = self.cells.get_mut(&entering.cell_id) {
            rec.no_room = waited_for && victim.is_none();
        }
        let Some(victim_id) = victim else {
            return false;
        };
        if let Some(rec) = self.cells.get_mut(&victim_id) {
            rec.state = CellResidencyState::Demoting;
        }
        self.demotions += 1;
        actions.push(StreamPolicyAction::DemoteCell { cell_id: victim_id });
        actions.push(StreamPolicyAction::EvictRender { cell_id: victim_id });
        // Note: `Demoting` still counts against `max_active` until `notify_demoted`
        // confirms the cell is off `Universe`, so wait for confirmation before activating
        // the new cell (strictly preserving `active_cells <= max_active_cells`!).
        false
    }
}
