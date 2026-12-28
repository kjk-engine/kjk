//! The cells of a campaign whose ships fly (`campaign_host`): every module of the game that a
//! player goes to or that a ship lands in. A module gets a cell when somebody needs it for the
//! first time, and it keeps that cell for the rest of the campaign, also in the saves.
//!
//! The game loads a module beside the running world. When nobody needs it any more, the
//! universe stores its cell with everything that happened there.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use net::session::cells_msg::CellPlace;
use net::session::msg::InstallRequest;
use net::session::server::CellAbout;
use sim::{CellFrame, CellId, InternId, Level, WorldConfig};
use space_api::UniverseCatalog;
use universe_host::host::{CellChange, Cells, Used};

use crate::cell_loader::{LoadedModule, LoadsModules, ModuleLoader};
use crate::host_cells::{GameCells, KnownCell, LoadedCell, LoadsCells};
use crate::lifecycle::Installer;
use crate::net_join::planned;
use crate::server_ports;
use crate::stream_loader::{CellKey, StreamPriority};
use crate::stream_policy::StreamPolicyConfig;

/// The cell of the module in which a campaign begins. The others have the numbers after it.
pub const FIRST: CellId = CellId(0);
/// The modules are so far apart in the coordinates of the universe, in millimetres.
const APART_MM: i64 = 100_000_000;

/// Where the cell of a module is in the coordinates of the universe.
pub fn frame(cell: CellId) -> CellFrame {
    CellFrame::at_mm(cell, [i64::from(cell.0) * APART_MM, 0, 0])
}

/// The modules that have a cell, with what a player's game loads for each. The host's thread
/// adds to them, and the player's game reads them for a save.
#[derive(Clone, Debug, Default)]
pub struct Known(Arc<Mutex<BTreeMap<CellId, InstallRequest>>>);

impl Known {
    pub fn new(cells: BTreeMap<CellId, InstallRequest>) -> Self {
        Self(Arc::new(Mutex::new(cells)))
    }

    fn lock(&self) -> MutexGuard<'_, BTreeMap<CellId, InstallRequest>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn all(&self) -> BTreeMap<CellId, InstallRequest> {
        self.lock().clone()
    }

    fn get(&self, cell: CellId) -> Option<InstallRequest> {
        self.lock().get(&cell).cloned()
    }

    /// The cell of `module`, if it has one.
    pub fn cell_of(&self, module: &str) -> Option<CellId> {
        (self.lock().iter())
            .find(|(_, known)| known.module.eq_ignore_ascii_case(module))
            .map(|(cell, _)| *cell)
    }

    /// Gives a new cell to the module of `request`.
    pub(crate) fn add(&self, request: InstallRequest) -> CellId {
        let mut cells = self.lock();
        let last = cells.keys().next_back();
        let cell = last.map_or(FIRST, |last| CellId(last.0 + 1));
        cells.insert(cell, request);
        cell
    }
}

/// How many players a module is planned for that nobody has been to.
#[derive(Clone, Debug)]
pub struct Players {
    /// How many play now. The host's thread keeps it up to date.
    pub now: Arc<AtomicU8>,
    /// The modules that the party left before the campaign had several cells, by their names
    /// in small letters. Each is planned again for as many players as then.
    pub before: BTreeMap<String, u8>,
    /// How many seats the session has.
    pub seats: u8,
}

/// Loads the modules of the cells that the campaign knows.
struct CampaignLoader {
    modules: ModuleLoader,
    known: Known,
    config: WorldConfig,
}

impl LoadsCells for CampaignLoader {
    fn begin(&mut self, cell: CellId, _: &CellKey) {
        let Some(request) = self.known.get(cell) else {
            return;
        };
        let priority = StreamPriority::P1High;
        match server_port::is_port(&request.module) {
            true => self.modules.start_port(cell, &request.module, priority),
            false => self.modules.start(cell, &request, priority),
        }
    }

    fn cancel(&mut self, cell: CellId) {
        self.modules.cancel(cell);
    }

    fn finished(&mut self) -> Vec<(CellId, Result<LoadedCell, String>)> {
        let config = self.config;
        let loaded = |loaded: LoadedModule| LoadedCell {
            level: loaded.level,
            config,
            digest: loaded.digest,
        };
        (self.modules.poll().done.into_iter())
            .map(|(cell, module)| (cell, module.map(loaded)))
            .collect()
    }
}

/// The level of the module of `request`, without its scene. This takes as long as loading the
/// module takes.
pub fn level(installer: &Installer, request: &InstallRequest) -> Result<Level, String> {
    if server_port::is_port(&request.module) {
        return server_ports::level(installer, &request.module);
    }
    Ok(installer.prepare(&planned(request), false)?.plan.level)
}

/// The cells of a campaign, for its host.
pub struct CampaignCells {
    cells: GameCells,
    installer: Arc<Installer>,
    stars: Arc<UniverseCatalog>,
    known: Known,
    players: Players,
}

impl CampaignCells {
    /// `known` are the modules that have a cell already, and `active` are the cells among them
    /// that run. The worlds of the others begin with `config`.
    pub fn new(
        installer: &Arc<Installer>,
        stars: Arc<UniverseCatalog>,
        (known, active): (Known, &[CellId]),
        players: Players,
        config: WorldConfig,
    ) -> Self {
        let loader = CampaignLoader {
            modules: ModuleLoader::new(Arc::clone(installer), None),
            known: known.clone(),
            config,
        };
        let cells = (known.all().iter())
            .map(|(cell, request)| (*cell, about(installer, *cell, request)))
            .collect();
        Self {
            cells: GameCells::new(
                StreamPolicyConfig::default(),
                cells,
                active,
                Box::new(loader),
            ),
            installer: Arc::clone(installer),
            stars,
            known,
            players,
        }
    }

    /// The cell of `module`. There is none when the game does not have the module.
    fn cell_of(&mut self, module: &str) -> Option<CellId> {
        if let Some(cell) = self.known.cell_of(module) {
            return Some(cell);
        }
        let module = module.to_ascii_lowercase();
        let is_there = server_port::is_port(&module)
            || (self.installer.base_resolver())
                .is_ok_and(|base| base.has_module(self.installer.index(), &module));
        if !is_there {
            return None;
        }
        let before = self.players.before.get(&module).copied();
        let players = before.unwrap_or_else(|| self.players.now.load(Ordering::Relaxed).max(1));
        let request = InstallRequest {
            game: self.installer.key().to_string(),
            module,
            arrival: String::new(),
            seats: self.players.seats,
            players,
        };
        let cell = self.known.add(request.clone());
        (self.cells).add(cell, about(&self.installer, cell, &request));
        Some(cell)
    }
}

/// What the game knows of the cell of a module.
fn about(installer: &Installer, cell: CellId, request: &InstallRequest) -> KnownCell {
    let place = match server_port::is_port(&request.module) {
        true => CellPlace::Record(request.module.clone()),
        false => CellPlace::Module(request.clone()),
    };
    KnownCell {
        key: CellKey::module(installer.game, &request.module),
        frame: frame(cell),
        about: CellAbout { place, level: None },
    }
}

impl Cells for CampaignCells {
    fn about(&mut self, cell: CellId) -> Option<CellAbout> {
        self.cells.about(cell)
    }

    fn choose(
        &mut self,
        tick: u64,
        used: &BTreeMap<CellId, Used>,
        active: &BTreeSet<CellId>,
    ) -> Vec<CellChange> {
        self.cells.choose(tick, used, active)
    }

    fn sites_wanted(&mut self, sites: &[InternId]) {
        let stars = Arc::clone(&self.stars);
        for site in sites.iter().filter_map(|site| stars.site(*site)) {
            if let Some(cell) = self.cell_of(&site.record.module) {
                self.cells.want(cell);
            }
        }
    }

    fn modules_wanted(&mut self, modules: &[String]) -> Vec<String> {
        let mut missing = Vec::new();
        for module in modules {
            match self.cell_of(module) {
                Some(cell) if !self.cells.broken().contains(&cell) => self.cells.want(cell),
                _ => missing.push(module.clone()),
            }
        }
        missing
    }

    fn active_budget(&mut self, living: usize, max_active: usize) {
        self.cells.active_budget(living, max_active);
    }

    fn failed(&mut self, cell: CellId, error: &str) {
        self.cells.failed(cell, error);
    }

    fn not_stored(&mut self, cell: CellId, error: &str) {
        self.cells.not_stored(cell, error);
    }

    fn has_no_room(&self, cell: CellId) -> bool {
        self.cells.has_no_room(cell)
    }
}
