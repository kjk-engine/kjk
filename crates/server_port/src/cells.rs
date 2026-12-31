//! Which areas of a world with ports run. The first area, where the players begin, always runs.
//! The other ports only run while somebody is there or flies down to them. The same is true for
//! the areas of a game, when the world has some ([`Area`]).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};

use net::session::InstallRequest;
use net::session::cells_msg::CellPlace;
use net::session::server::CellAbout;
use session::portraits::Portraits;
use sim::combat::Sheet;
use sim::{CellFrame, CellId, FIRST_OWN_CELL, Level, NewCharacter, Seat, WorldConfig};
use sim_core::InternId;
use space_api::UniverseCatalog;
use universe_host::host::{CellChange, Cells, NewCell, Used};

use crate::files::{self, AreaFiles};

/// The cell of the area where the players begin. The ports of the planets have the numbers after
/// it. The universe makes the cells in space.
pub const FIRST: CellId = CellId(0);
/// The ports are so far apart in the coordinates of the universe, in millimetres.
const PORTS_APART_MM: i64 = 100_000_000;
/// A port in which nobody is ends after so many ticks.
const UNUSED: u64 = 1_250;
/// A port that could not run is tried again after so many ticks.
const TRIES_AFTER: u64 = 125;

/// The areas of a game have the numbers from this one on. The ports have lower ones.
pub const FIRST_AREA: u32 = 10_000;
/// The areas without landing places have the numbers from this one on ([`with_modules`]).
const FIRST_MODULE: u32 = 1 << 20;
/// They have so many numbers.
const MODULES: u32 = 1 << 20;
/// The areas are so far apart in the coordinates of the universe, in millimetres. The ports are
/// on the other side.
const AREAS_APART_MM: i64 = -100_000_000;

/// Whether `cell` is an area of a game, and neither a port nor a cell that the universe made.
pub fn is_area(cell: CellId) -> bool {
    (FIRST_AREA..FIRST_OWN_CELL).contains(&cell.0)
}

/// An area of a game.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Area {
    pub cell: CellId,
    /// The record of its landing places. Players come into an area without one only through a door
    /// or a script.
    pub site: Option<InternId>,
    pub module: String,
}

impl Area {
    /// Where the area is in the universe.
    pub fn frame(&self) -> CellFrame {
        let nth = i64::from(self.cell.0 - FIRST_AREA) + 1;
        CellFrame::at_mm(self.cell, [nth * AREAS_APART_MM, 0, 0])
    }

    /// What the host and the players' games load for it. `game` is the name of the game.
    pub fn request(&self, game: &str) -> InstallRequest {
        InstallRequest {
            game: game.to_string(),
            module: self.module.clone(),
            arrival: String::new(),
            seats: 1,
            players: 1,
        }
    }

    /// What the players are told of it.
    pub fn about(&self, game: &str) -> CellAbout {
        CellAbout {
            place: CellPlace::Module(self.request(game)),
            level: None,
        }
    }
}

/// The areas of a game in `stars` where ships can land, and those behind a dock port of a station.
/// The area `first`, where the players begin, and the ports are not among them.
pub fn areas(stars: &UniverseCatalog, first: &str) -> Vec<Area> {
    let behind = stars.ports().filter_map(|port| port.record.site.as_deref());
    let behind: BTreeSet<InternId> = behind.map(InternId::of).collect();
    let sites = stars.sites().filter(|site| site.of.is_some());
    let sites = sites
        .filter(|site| !site.record.landings.is_empty() || behind.contains(&site.id))
        .filter(|site| site.area != first && !crate::is_port(&site.area));
    (FIRST_AREA..)
        .zip(sites)
        .map(|(number, site)| Area {
            cell: CellId(number),
            site: Some(site.id),
            module: site.area.clone(),
        })
        .collect()
}

/// `areas` and all the others of the game, whose names are `modules`. The number of each of these
/// comes from its name. It is therefore the same in every save, also when the game gets another
/// area later.
pub fn with_modules(mut areas: Vec<Area>, modules: &[String]) -> Vec<Area> {
    let known: BTreeSet<&str> = areas.iter().map(|area| area.module.as_str()).collect();
    let new: BTreeSet<String> = modules
        .iter()
        .map(|name| name.to_ascii_lowercase())
        .collect();
    let new: Vec<String> = (new.into_iter())
        .filter(|name| !known.contains(name.as_str()))
        .collect();
    let mut taken = BTreeSet::new();
    for module in new {
        let from = (InternId::of(&module).0 % u64::from(MODULES)) as u32;
        // Two names can come to the same number. The second one then takes the next free one.
        let mut free = (0..MODULES).map(|step| (from + step) % MODULES);
        let Some(number) = free.find(|number| taken.insert(*number)) else {
            break;
        };
        areas.push(Area {
            cell: CellId(FIRST_MODULE + number),
            site: None,
            module,
        });
    }
    areas
}

/// The areas of a game that a server loads when ships fly down to them, or when players go there
/// through a door or a script. Each area is loaded on a thread of its own, so the universe goes on
/// meanwhile.
pub struct GameAreas {
    game: &'static str,
    files: Arc<dyn AreaFiles>,
    all: BTreeMap<CellId, Area>,
    /// The areas that are being loaded now.
    loads: BTreeSet<CellId>,
    /// The areas that are loaded and do not run yet.
    loaded: BTreeMap<CellId, Level>,
    /// The areas that cannot be loaded. The server does not try again.
    broken: BTreeSet<CellId>,
    /// Why areas could not be loaded, until somebody asks for it.
    troubles: Vec<(CellId, String)>,
    tells: Sender<(CellId, Result<Level, String>)>,
    hears: Receiver<(CellId, Result<Level, String>)>,
}

impl GameAreas {
    /// The areas `all` of the game with the name `game`, which are in `files`.
    pub fn new(game: &'static str, files: Arc<dyn AreaFiles>, all: &[Area]) -> Self {
        let (tells, hears) = channel();
        Self {
            game,
            files,
            all: all.iter().map(|area| (area.cell, area.clone())).collect(),
            loads: BTreeSet::new(),
            loaded: BTreeMap::new(),
            broken: BTreeSet::new(),
            troubles: Vec::new(),
            tells,
            hears,
        }
    }

    /// Takes what the threads have loaded. An area that is not among the `needed` ones any more
    /// is dropped.
    fn take(&mut self, needed: &BTreeSet<CellId>) {
        for (cell, level) in self.hears.try_iter() {
            self.loads.remove(&cell);
            match level {
                Ok(level) => {
                    self.loaded.insert(cell, level);
                }
                Err(why) => {
                    self.broken.insert(cell);
                    self.troubles.push((cell, why));
                }
            }
        }
        self.loaded.retain(|cell, _| needed.contains(cell));
    }

    /// The area `cell`, when it is loaded. Otherwise a thread begins to load it.
    fn new_cell(&mut self, cell: CellId) -> Option<CellChange> {
        let area = self.all.get(&cell)?;
        if let Some(level) = self.loaded.remove(&cell) {
            return Some(CellChange::Activate(Box::new(NewCell {
                cell,
                frame: area.frame(),
                digest: files::digest(&level),
                level,
                config: WorldConfig::one_seat(),
            })));
        }
        if !self.broken.contains(&cell) && self.loads.insert(cell) {
            let (files, tells) = (Arc::clone(&self.files), self.tells.clone());
            let request = area.request(self.game);
            std::thread::spawn(move || {
                let level = files.level(&request);
                if let Ok(level) = &level {
                    // They are kept with the level, and the tick that takes it needs them.
                    level.digests();
                }
                // The universe can have ended meanwhile.
                let _ = tells.send((cell, level));
            });
        }
        None
    }
}

/// The cells of a world with ports, for its host.
pub struct PortCells<B> {
    /// The name of the first area.
    first: String,
    /// Where the player in a seat begins in the first area, in which direction the character
    /// looks, and what it is.
    begins: B,
    /// The ports of the other planets, each with the record of its landing places.
    others: BTreeMap<CellId, (InternId, Level)>,
    areas: Option<GameAreas>,
    faces: Option<Portraits>,
    /// Ships fly down to these, or players wait for them.
    wanted: BTreeSet<CellId>,
    /// Since when nobody is in a port that runs.
    unused: BTreeMap<CellId, u64>,
    /// When a port could not run.
    failed: BTreeMap<CellId, u64>,
    tick: u64,
}

/// The port with the number `cell` in a world whose other ports are `others`. The first area is
/// not one of them.
pub fn other(others: &[(InternId, Level)], cell: CellId) -> Option<&(InternId, Level)> {
    others.get((cell.0 as usize).checked_sub(1)?)
}

impl<B> PortCells<B>
where
    B: Fn(Seat) -> ([f32; 3], f32, Sheet) + Send,
{
    /// The cells of a world whose players begin in the area `first`. `others` are the ports of
    /// all planets with the records of their landing places. The first area can be one of them.
    pub fn new(first: &str, others: &[(InternId, Level)], begins: B) -> Self {
        let others = (1..).map(CellId).zip(others.iter().cloned());
        Self {
            first: first.to_string(),
            begins,
            others: others
                .filter(|(_, (_, level))| level.name() != first)
                .collect(),
            areas: None,
            faces: None,
            wanted: BTreeSet::new(),
            unused: BTreeMap::new(),
            failed: BTreeMap::new(),
            tick: 0,
        }
    }

    /// A new player gets one of `faces`.
    #[must_use]
    pub fn with_faces(self, faces: Option<Portraits>) -> Self {
        Self { faces, ..self }
    }

    /// Ships can land in `areas` too, and players can go there through a door or a script.
    #[must_use]
    pub fn with_areas(self, areas: Option<GameAreas>) -> Self {
        Self { areas, ..self }
    }
}

impl<B> PortCells<B> {
    /// The area of a game that has the number `cell`.
    fn area(&self, cell: CellId) -> Option<&Area> {
        self.areas.as_ref()?.all.get(&cell)
    }

    /// The cell of the area or the port with the name `module`. There is none when the server
    /// does not have it.
    fn cell_of(&self, module: &str) -> Option<CellId> {
        let is_it = |name: &str| name.eq_ignore_ascii_case(module);
        if is_it(&self.first) {
            return Some(FIRST);
        }
        let ports = self
            .others
            .iter()
            .map(|(cell, (_, level))| (*cell, level.name()));
        let areas = self.areas.iter().flat_map(|areas| areas.all.values());
        let mut all = ports.chain(areas.map(|area| (area.cell, area.module.as_str())));
        all.find(|(_, name)| is_it(name)).map(|(cell, _)| cell)
    }

    /// Whether the area `cell` did not load before.
    fn is_broken(&self, cell: CellId) -> bool {
        self.areas
            .as_ref()
            .is_some_and(|areas| areas.broken.contains(&cell))
    }

    /// Whether `cell` is a port or an area that does not always run.
    fn has(&self, cell: CellId) -> bool {
        self.others.contains_key(&cell) || self.area(cell).is_some()
    }

    fn new_cell(&mut self, cell: CellId) -> Option<CellChange> {
        let Some((_, level)) = self.others.get(&cell) else {
            return self.areas.as_mut()?.new_cell(cell);
        };
        Some(CellChange::Activate(Box::new(NewCell {
            cell,
            frame: CellFrame::at_mm(cell, [i64::from(cell.0) * PORTS_APART_MM, 0, 0]),
            level: level.clone(),
            config: WorldConfig::one_seat(),
            digest: level.id().digest,
        })))
    }
}

impl<B> Cells for PortCells<B>
where
    B: Fn(Seat) -> ([f32; 3], f32, Sheet) + Send,
{
    fn about(&mut self, cell: CellId) -> Option<CellAbout> {
        if let Some((area, areas)) = self.area(cell).zip(self.areas.as_ref()) {
            return Some(area.about(areas.game));
        }
        let other = self.others.get(&cell);
        let name = other.map_or(self.first.as_str(), |(_, level)| level.name());
        Some(CellAbout {
            place: CellPlace::Record(name.to_string()),
            level: None,
        })
    }

    fn choose(
        &mut self,
        tick: u64,
        used: &BTreeMap<CellId, Used>,
        active: &BTreeSet<CellId>,
    ) -> Vec<CellChange> {
        self.tick = tick;
        let mut needed = std::mem::take(&mut self.wanted);
        needed.extend(used.keys().filter(|cell| self.has(**cell)));
        if let Some(areas) = &mut self.areas {
            areas.take(&needed);
        }
        (self.failed).retain(|_, failed| tick - *failed < TRIES_AFTER);
        let new = needed.difference(active);
        let new: Vec<CellId> = new
            .filter(|cell| !self.failed.contains_key(cell))
            .copied()
            .collect();
        let new = new.into_iter().filter_map(|cell| self.new_cell(cell));
        let mut changes: Vec<CellChange> = new.collect();
        (self.unused).retain(|cell, _| active.contains(cell) && !needed.contains(cell));
        for cell in active.difference(&needed) {
            if !self.has(*cell) {
                continue;
            }
            let since = *self.unused.entry(*cell).or_insert(tick);
            if tick - since >= UNUSED {
                changes.push(CellChange::Store(*cell));
            }
        }
        changes
    }

    fn sites_wanted(&mut self, sites: &[(InternId, String)]) {
        let ports = self.others.iter().map(|(cell, (site, _))| (*cell, *site));
        let areas = self.areas.iter().flat_map(|areas| areas.all.values());
        let all = ports.chain(areas.filter_map(|area| Some((area.cell, area.site?))));
        let wanted = all.filter(|(_, site)| sites.iter().any(|(wanted, _)| wanted == site));
        let wanted: Vec<CellId> = wanted.map(|(cell, _)| cell).collect();
        self.wanted.extend(wanted);
    }

    fn modules_wanted(&mut self, modules: &[String]) -> Vec<String> {
        let mut missing = Vec::new();
        for module in modules {
            match self.cell_of(module).filter(|cell| !self.is_broken(*cell)) {
                Some(cell) => {
                    self.wanted.insert(cell);
                }
                None => missing.push(module.clone()),
            }
        }
        missing
    }

    fn new_character(&mut self, seat: Seat, active: &BTreeSet<CellId>) -> Option<NewCharacter> {
        let (at, yaw, sheet) = active.contains(&FIRST).then(|| (self.begins)(seat))?;
        Some(NewCharacter {
            cell: FIRST,
            at,
            yaw,
            sheet,
            persona: (self.faces.as_ref()).and_then(|faces| faces.default(seat, None)),
        })
    }

    fn troubles(&mut self) -> Vec<(CellId, String)> {
        let troubles = self.areas.as_mut().map(|areas| &mut areas.troubles);
        troubles.map_or_else(Vec::new, std::mem::take)
    }

    // The host says it too (`HostEvent::Failed`).
    fn failed(&mut self, cell: CellId, _: &str) {
        self.failed.insert(cell, self.tick);
    }
}
