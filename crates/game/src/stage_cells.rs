//! The areas of a world with ports that has areas of a KOTOR game too (`own_host`). A ship can
//! land in every area whose record has landing places. The game loads such an area when a ship
//! flies down to it, and it ends some time after everybody has left.
//!
//! The players stay in this world. A door or a script that leads to another module does nothing
//! (`UniverseHost::stay`).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use net::session::cells_msg::CellPlace;
use net::session::msg::InstallRequest;
use net::session::server::CellAbout;
use sim::combat::Sheet;
use sim::{CellFrame, CellId, InternId, NewCharacter, Seat, WorldConfig};
use space_api::UniverseCatalog;
use universe_host::host::{CellChange, Cells, Used};

use crate::cell_loader::HostLoader;
use crate::host_cells::{GameCells, KnownCell, LoadsCells};
use crate::lifecycle::Installer;
use crate::stream_loader::CellKey;
use crate::stream_policy::StreamPolicyConfig;

/// The areas have the numbers from this one on. The ports have lower ones.
const FIRST: u32 = 10_000;
/// The areas are so far apart in the coordinates of the universe, in millimetres. The ports are
/// on the other side.
const APART_MM: i64 = -100_000_000;

/// An area of a game where ships can land.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Area {
    pub cell: CellId,
    /// The record of its landing places.
    pub site: InternId,
    pub module: String,
}

/// The areas of a game in `stars` where ships can land. The stage `stage` and the ports are not
/// among them.
pub fn areas(stars: &UniverseCatalog, stage: &str) -> Vec<Area> {
    let sites = stars.landable().filter(|site| {
        let module = &site.record.module;
        module != stage && !server_port::is_port(module)
    });
    (FIRST..)
        .zip(sites)
        .map(|(number, site)| Area {
            cell: CellId(number),
            site: site.id,
            module: site.record.module.clone(),
        })
        .collect()
}

/// The ports and the areas of a game together.
pub struct StageCells {
    ports: Box<dyn Cells>,
    areas: GameCells,
    /// The cells of the areas.
    own: BTreeSet<CellId>,
    /// How many cells the universe runs by itself, and how many can run.
    budget: (usize, usize),
}

impl StageCells {
    /// `ports` has everything but the `areas`, which `installer` loads.
    pub fn new(
        ports: Box<dyn Cells>,
        areas: &[Area],
        installer: &Arc<Installer>,
        sheet: Sheet,
    ) -> Self {
        let config = WorldConfig {
            sheet,
            ..WorldConfig::one_seat()
        };
        let to_load = |area: &Area| (area.cell, (request(installer.key(), area), config));
        let loader = HostLoader::new(Arc::clone(installer), areas.iter().map(to_load).collect());
        let game = installer.game;
        let key = |module: &str| CellKey::module(game, module);
        Self::with_loader(ports, areas, (installer.key(), &key), Box::new(loader))
    }

    /// The same with another `loader`. `game` and `key` are the names of the game and of its
    /// modules.
    pub fn with_loader(
        ports: Box<dyn Cells>,
        areas: &[Area],
        (game, key): (&str, &dyn Fn(&str) -> CellKey),
        loader: Box<dyn LoadsCells>,
    ) -> Self {
        let known = |(nth, area): (i64, &Area)| {
            let known = KnownCell {
                key: key(&area.module),
                frame: CellFrame::at_mm(area.cell, [nth * APART_MM, 0, 0]),
                about: CellAbout {
                    place: CellPlace::Module(request(game, area)),
                    level: None,
                },
            };
            (area.cell, known)
        };
        let known: BTreeMap<CellId, KnownCell> = (1..).zip(areas).map(known).collect();
        let own = known.keys().copied().collect();
        let mut cells = GameCells::new(StreamPolicyConfig::default(), known, &[], loader);
        for area in areas {
            cells.add_site(area.site, area.cell);
        }
        Self {
            ports,
            areas: cells,
            own,
            budget: (0, usize::from(sim::MAX_ACTIVE_CELLS)),
        }
    }

    /// The part that has `cell`.
    fn of(&mut self, cell: CellId) -> &mut dyn Cells {
        if self.own.contains(&cell) {
            &mut self.areas
        } else {
            &mut *self.ports
        }
    }
}

/// What a player's game loads for `area`.
fn request(game: &str, area: &Area) -> InstallRequest {
    InstallRequest {
        game: game.to_string(),
        module: area.module.clone(),
        arrival: String::new(),
        seats: 1,
        players: 1,
    }
}

impl Cells for StageCells {
    fn about(&mut self, cell: CellId) -> Option<CellAbout> {
        self.of(cell).about(cell)
    }

    fn choose(
        &mut self,
        tick: u64,
        used: &BTreeMap<CellId, Used>,
        active: &BTreeSet<CellId>,
    ) -> Vec<CellChange> {
        let mut changes = self.ports.choose(tick, used, active);
        // The ports need room too.
        let ports = (active.iter())
            .filter(|cell| !self.own.contains(cell) && cell.0 < sim::FIRST_OWN_CELL)
            .count();
        let (living, most) = self.budget;
        self.areas.active_budget(living + ports, most);
        changes.extend(self.areas.choose(tick, used, active));
        changes
    }

    fn sites_wanted(&mut self, sites: &[InternId]) {
        self.ports.sites_wanted(sites);
        self.areas.sites_wanted(sites);
    }

    fn active_budget(&mut self, living: usize, max_active: usize) {
        self.budget = (living, max_active);
        self.ports.active_budget(living, max_active);
    }

    fn new_character(&mut self, seat: Seat, active: &BTreeSet<CellId>) -> Option<NewCharacter> {
        self.ports.new_character(seat, active)
    }

    fn failed(&mut self, cell: CellId, error: &str) {
        self.of(cell).failed(cell, error);
    }

    fn not_stored(&mut self, cell: CellId, error: &str) {
        self.of(cell).not_stored(cell, error);
    }

    fn has_no_room(&self, cell: CellId) -> bool {
        if self.own.contains(&cell) {
            self.areas.has_no_room(cell)
        } else {
            self.ports.has_no_room(cell)
        }
    }
}
