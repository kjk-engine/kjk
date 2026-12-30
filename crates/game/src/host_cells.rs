//! The game's cells for the host's loop ([`UniverseHost`]): which cell the
//! players are told of, and when it is loaded, becomes active and is stored.
//!
//! [`StreamPolicy`] decides. A cell that a player is sent or needs is pinned. A
//! cell that nobody needs any more goes through the policy's cooldown first, so
//! it is not loaded again when a player comes back soon. When a character waits
//! for a cell and every place is taken, a cell that is only near a player goes
//! at once. It is loaded again, and runs when there is room. The policy's
//! barrier at a portal is not used here: in a session with several cells every
//! portal waits for the players' clients (`sim::Universe::set_portals_wait`).
//!
//! A campaign whose ships fly uses these cells (`campaign_cells`), and so do the
//! probes and the city experiment. The space stage has cells of its own
//! (`server_port::cells`).
//!
//! [`UniverseHost`]: universe_host::host::UniverseHost

use std::collections::{BTreeMap, BTreeSet};

use net::session::msg::InstallRequest;
use net::session::server::CellAbout;
use sim::{CellFrame, CellId, InternId, Level, WorldConfig};
use universe_host::host::{CellChange, Cells, NewCell, Used};

use crate::stream_loader::CellKey;
use crate::stream_policy::{
    CellApproachSample, CellKeepAlivePins, CellResidencyState, StreamPolicy, StreamPolicyAction,
    StreamPolicyConfig,
};

/// A cell that the game knows.
pub struct KnownCell {
    pub key: CellKey,
    pub frame: CellFrame,
    pub about: CellAbout,
}

/// What a cell needs to become active.
pub struct LoadedCell {
    pub level: Level,
    pub config: WorldConfig,
    /// `PreparedCellData::digest`, which a recording contains.
    pub digest: [u8; 32],
}

/// Loads cells while the host steps.
pub trait LoadsCells: Send {
    fn begin(&mut self, cell: CellId, key: &CellKey);

    /// The game got to know the module of `request`, which `cell` has from now on.
    fn learn(&mut self, cell: CellId, request: &InstallRequest) {
        let _ = (cell, request);
    }

    /// Nobody needs the cell any more. It can still be among the finished ones.
    fn cancel(&mut self, cell: CellId);

    /// The cells that are loaded since the last call, or could not be.
    fn finished(&mut self) -> Vec<(CellId, Result<LoadedCell, String>)>;
}

/// The cells of a game.
pub struct GameCells {
    policy: StreamPolicy,
    loader: Box<dyn LoadsCells>,
    known: BTreeMap<CellId, KnownCell>,
    loaded: BTreeMap<CellId, LoadedCell>,
    /// The cells that could not be loaded or did not become active. The host
    /// does not try again.
    broken: BTreeSet<CellId>,
    /// The areas where ships can land, by their records of the kind `site`.
    sites: BTreeMap<InternId, CellId>,
    /// The cells of the areas that ships fly down to.
    wanted: BTreeSet<CellId>,
    /// The last tick after which `choose` was asked.
    tick: u64,
}

impl GameCells {
    /// `active` are the cells of the universe before its first tick, which are
    /// among the known ones.
    pub fn new(
        config: StreamPolicyConfig,
        known: BTreeMap<CellId, KnownCell>,
        active: &[CellId],
        loader: Box<dyn LoadsCells>,
    ) -> GameCells {
        // No scene is made on the host for a cell that only players elsewhere
        // see, so no cell waits for the GPU.
        let mut policy = StreamPolicy::new(config.without_scenes());
        for cell in active {
            policy.seed_active(*cell, known[cell].key.clone(), 0);
        }
        GameCells {
            policy,
            loader,
            known,
            loaded: BTreeMap::new(),
            broken: BTreeSet::new(),
            sites: BTreeMap::new(),
            wanted: BTreeSet::new(),
            tick: 0,
        }
    }

    /// Ships that fly down to `site` land in `cell`, which the game knows.
    pub fn add_site(&mut self, site: InternId, cell: CellId) {
        self.sites.insert(site, cell);
    }

    /// Whether the game knows a cell for `site`.
    pub fn has_site(&self, site: InternId) -> bool {
        self.sites.contains_key(&site)
    }

    /// The game got to know the module of `request`, where ships that fly down to `site` land.
    pub fn learn(
        &mut self,
        (site, cell): (InternId, CellId),
        known: KnownCell,
        of: &InstallRequest,
    ) {
        self.loader.learn(cell, of);
        self.add(cell, known);
        self.add_site(site, cell);
    }

    /// The game got to know another cell, such as the inside of a new ship.
    pub fn add(&mut self, cell: CellId, known: KnownCell) {
        self.known.insert(cell, known);
    }

    /// `cell`, which the game knows, is loaded before the next `choose`, although no player is
    /// told of it yet. This is said again before each `choose` as long as somebody needs it.
    pub fn want(&mut self, cell: CellId) {
        self.wanted.insert(cell);
    }

    /// The cells that could not be used.
    pub fn broken(&self) -> &BTreeSet<CellId> {
        &self.broken
    }

    /// Tells the policy what happened since the last tick.
    fn note(&mut self, tick: u64, active: &BTreeSet<CellId>) {
        for (cell, loaded) in self.loader.finished() {
            // An answer to a load that was cancelled comes too late, also when
            // it is an error.
            if self.policy.state(cell) != CellResidencyState::Preparing {
                continue;
            }
            match loaded {
                Ok(loaded) => {
                    self.loaded.insert(cell, loaded);
                    self.policy.notify_cpu_ready(cell);
                }
                Err(error) => {
                    bevy::log::error!("cell {}: {error}", cell.0);
                    self.policy.notify_prepare_failed(cell);
                    self.broken.insert(cell);
                }
            }
        }
        let resident: Vec<CellId> = self.policy.resident().collect();
        for cell in resident {
            match self.policy.state(cell) {
                CellResidencyState::Active if active.contains(&cell) => {
                    self.policy.notify_activated(cell, tick);
                }
                CellResidencyState::Demoting if !active.contains(&cell) => {
                    self.policy.notify_demoted(cell);
                }
                _ => {}
            }
        }
    }

    /// What the policy has to know of the cells that players use and of those
    /// that are not stored yet. The other cells of the game are not looked at.
    fn samples(&self, used: &BTreeMap<CellId, Used>) -> Vec<CellApproachSample> {
        let cells = used.keys().chain(&self.wanted).copied();
        let cells: BTreeSet<CellId> = cells.chain(self.policy.resident()).collect();
        let known = (cells.into_iter())
            .filter(|cell| !self.broken.contains(cell))
            .filter_map(|cell| Some((cell, self.known.get(&cell)?)));
        known
            .map(|(cell, known)| {
                let used = used.get(&cell);
                let is_wanted = self.wanted.contains(&cell);
                let near = !is_wanted && used.is_some_and(|used| used.is_only_near());
                let is_needed = used.is_some() || is_wanted;
                CellApproachSample {
                    cell_id: cell,
                    key: known.key.clone(),
                    distance_to_seam_m: if is_needed { 0.0 } else { f32::INFINITY },
                    mandatory_seam_reached: used.is_some_and(|used| used.waited_for),
                    pins: CellKeepAlivePins {
                        occupied_seats: used.is_some_and(|used| used.occupied),
                        in_a_players_set: is_needed && !near,
                        near_a_player: near,
                        ..CellKeepAlivePins::default()
                    },
                }
            })
            .collect()
    }
}

impl Cells for GameCells {
    fn about(&mut self, cell: CellId) -> Option<CellAbout> {
        Some(self.known.get(&cell)?.about.clone())
    }

    fn active_budget(&mut self, living: usize, max_active: usize) {
        self.policy.set_active_budget(living, max_active);
    }

    fn choose(
        &mut self,
        tick: u64,
        used: &BTreeMap<CellId, Used>,
        active: &BTreeSet<CellId>,
    ) -> Vec<CellChange> {
        self.tick = tick;
        self.note(tick, active);
        let samples = self.samples(used);
        self.wanted.clear();
        let mut changes = Vec::new();
        for action in self.policy.evaluate_tick(tick, &samples) {
            match action {
                StreamPolicyAction::BeginPrepare { cell_id, key } => {
                    bevy::log::debug!(target: "net", cell = cell_id.0, "the host loads a cell");
                    self.loader.begin(cell_id, &key);
                }
                StreamPolicyAction::CancelPrepare { cell_id } => self.loader.cancel(cell_id),
                StreamPolicyAction::ActivateCell { cell_id, .. } => {
                    bevy::log::debug!(target: "net", cell = cell_id.0, "the host starts a cell");
                    let loaded = self.loaded.remove(&cell_id).expect("the cell is loaded");
                    changes.push(CellChange::Activate(Box::new(NewCell {
                        cell: cell_id,
                        frame: self.known[&cell_id].frame,
                        level: loaded.level,
                        config: loaded.config,
                        digest: loaded.digest,
                    })));
                }
                StreamPolicyAction::DemoteCell { cell_id } => {
                    bevy::log::debug!(target: "net", cell = cell_id.0, "the host stores a cell");
                    changes.push(CellChange::Store(cell_id));
                }
                // There are no scenes here, and the portals wait by themselves.
                StreamPolicyAction::BeginGpuStage { .. }
                | StreamPolicyAction::EvictRender { .. }
                | StreamPolicyAction::HoldPortalBarrier { .. }
                | StreamPolicyAction::ReleasePortalBarrier { .. } => {}
            }
        }
        // What was loaded for nobody is dropped again.
        let policy = &self.policy;
        self.loaded
            .retain(|cell, _| policy.state(*cell) == CellResidencyState::CpuReady);
        changes
    }

    fn sites_wanted(&mut self, sites: &[(InternId, String)]) -> Vec<String> {
        let mut missing = Vec::new();
        for (site, area) in sites {
            match self.sites.get(site) {
                Some(cell) if !self.broken.contains(cell) => {
                    self.wanted.insert(*cell);
                }
                _ => missing.push(area.clone()),
            }
        }
        missing
    }

    fn failed(&mut self, cell: CellId, error: &str) {
        self.policy.notify_activation_failed(cell);
        if error.contains("max_active_cells") {
            bevy::log::warn!("cell {}: {error}", cell.0);
        } else {
            bevy::log::error!("cell {}: {error}", cell.0);
            self.broken.insert(cell);
        }
    }

    fn not_stored(&mut self, cell: CellId, error: &str) {
        bevy::log::warn!("cell {} still runs: {error}", cell.0);
        self.policy.notify_demotion_refused(cell, self.tick);
    }

    fn has_no_room(&self, cell: CellId) -> bool {
        self.policy.has_no_room(cell)
    }
}
