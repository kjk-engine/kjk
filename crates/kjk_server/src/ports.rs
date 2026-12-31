//! The world of the program. Every planet has a port, which is a flat field. New players begin
//! in the port that the settings name for their universe, and ships stand there. They board a
//! ship, fly into space and jump to the star systems of the other universes. The other ports
//! only run while somebody is there or flies down to them.
//!
//! A server needs no files of a game. When the settings name the folders of KOTOR, ships can
//! also land in the areas of KOTOR 1, and doors and scripts lead the players from there into all of
//! its other areas. With mods for KOTOR 2 these are the areas of KOTOR 2.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::sync::Arc;

use net::session::InstallRequest;
use net::wire::GameFingerprint;
use record::{RecordPatch, parse_record_toml};
use rules::RuleBook;
use server_port::Content;
use server_port::cells::{self, Area, FIRST as PORT, GameAreas, Made, PortCells};
use server_port::files::{self, AreaFiles, GameFiles};
use session::portraits::Portraits;
use sim::hooks::ModHooks;
use sim::motion::AnimTable;
use sim::{Beginning, CellFrame, CellId, DetQuat, Level, Origin, Seat, Universe, WorldConfig};
use sim_core::campaign::{DefeatRule, SessionRules};
use sim_core::{CraftPos, IdShare, InternId, Medium, PartInstanceId};
use sim_world::craft::RigidState;
use sim_world::engine::{Engine, EngineError, Register};
use space_api::SpacePlugins;
use universe_host::host::Cells;
use vehicle_api::VehicleModels;
use vfs::Game;

use crate::{Profiled, Program, Settings, World, mods};

/// The owner of the records in the files that the settings name.
const OWNER: &str = "kjk.settings";
/// The new players stand in rows of so many, so many metres apart.
const IN_A_ROW: u8 = 8;
const APART_M: f32 = 1.5;
/// The ships stand side by side, so many metres apart. The first one is so far in front of
/// the players.
const SHIPS_APART_M: f32 = server_port::APART_M;
const TO_SHIPS_M: f32 = 14.0;
/// The middle of a ship is so high above the ground. It then settles on it.
const SHIP_HIGH_M: f32 = 3.0;

/// What happens when nobody of a group stands any more and no mod says anything else. No player
/// can load a save of a server, so the players wake up where the area begins.
pub(crate) const DEFEAT: DefeatRule = DefeatRule::SafePlace;

/// What mods add to a server. The game of each player needs the same mods. [`Self::of`] reads the
/// mods that the settings name, and a program of a project can make them by itself.
#[derive(Default)]
pub struct Mods {
    /// Their code and the rules of the session.
    pub hooks: Option<Arc<dyn ModHooks>>,
    /// The records of each mod with its id, in the load order of the mods. The records in the
    /// settings come after them.
    pub records: Vec<(String, Vec<RecordPatch>)>,
    /// What the server consists of, when the project has crates of its own ([`engine`]). The
    /// program of a player's game needs the same ones.
    pub engine: Option<Engine>,
    /// The ways to move that vehicles can have. Without them there are only those of the engine.
    pub vehicles: Option<VehicleModels>,
    /// The rules for travel and trade, and the generators of galaxies. Without them there are
    /// only those of the engine.
    pub space: Option<SpacePlugins>,
    /// What else the mods of the settings bring. Only [`Self::of`] makes it.
    pub profile: Option<Profiled>,
}

impl Mods {
    /// Whether the server has nothing that the game `kjk` does not have.
    fn is_none(&self) -> bool {
        self.hooks.is_none()
            && self.records.is_empty()
            && self.engine.is_none()
            && self.vehicles.is_none()
            && self.space.is_none()
    }
}

/// What a server consists of: the crates of kjk, which the game `kjk` has as well, and then
/// `parts`, which are the crates of a project.
pub fn engine(parts: &[Register]) -> Result<Engine, EngineError> {
    let own: [Register; 5] = [
        combat_builtin::register,
        faction_builtin::register,
        vehicle_builtin::register,
        space_builtin::register,
        space_kotor::register,
    ];
    Engine::of(own.iter().chain(parts).copied())
}

/// The star systems, the vehicles, the factions and the animations that come with kjk, with the
/// changes of the mods and of the settings.
pub struct Ports {
    settings: Settings,
    /// The game whose star systems and areas are in the world.
    game: Game,
    rules: Arc<RuleBook>,
    /// What the players' games are asked for ([`World::mods`]).
    asks: Option<GameFingerprint>,
    /// The areas of the game, and what reads them.
    areas: Vec<Area>,
    files: Option<Arc<dyn AreaFiles>>,
    /// Where the new players of each universe begin.
    ports: Vec<Level>,
    /// The ports of all planets.
    others: Vec<(InternId, Level)>,
    /// The areas in generated star systems.
    made: Made,
    program: Option<Box<MakesProgram>>,
}

/// Makes what looks at the universe with the number that it gets.
type MakesProgram = dyn Fn(u16) -> Result<Box<dyn Program>, String> + Send + Sync;

/// Opens the files of a game for a world with these ports.
type Opens<'a> = &'a dyn Fn(&server_port::Ports, &Engine) -> Result<Arc<dyn AreaFiles>, String>;

/// The area or the port `level` with the mods of the server. Nobody has files of Jedi Academy
/// here, so all fights are those of KOTOR.
fn of_server(level: Level, hooks: &Option<Arc<dyn ModHooks>>, engine: &Engine) -> Level {
    let rules = SessionRules {
        defeat: DEFEAT,
        ..SessionRules::default()
    };
    level
        .with_session_rules(rules)
        .with_combat_modes(engine.combat_modes().clone())
        .with_stage_plugins(engine.stages())
        .with_odyssey_only(true)
        .with_mods(hooks.clone())
}

/// Reads areas of a game as the levels of this world.
struct WorldAreas {
    ports: Arc<server_port::Ports>,
    files: Arc<dyn AreaFiles>,
    hooks: Option<Arc<dyn ModHooks>>,
    engine: Engine,
}

impl AreaFiles for WorldAreas {
    fn has(&self, module: &str) -> bool {
        self.files.has(module)
    }

    fn modules(&self) -> Vec<String> {
        self.files.modules()
    }

    fn faces(&self) -> Option<Portraits> {
        self.files.faces()
    }

    fn level(&self, request: &InstallRequest) -> Result<Level, String> {
        let level = self.files.level(request)?;
        let level = self.ports.with_records(level);
        Ok(of_server(level, &self.hooks, &self.engine))
    }
}

impl Ports {
    /// The world with the mods that the settings name.
    pub fn new(settings: &Settings) -> Result<Self, String> {
        Self::with_mods(settings, Mods::of(settings, None)?)
    }

    /// The same for a server with the mods of a project.
    pub fn with_mods(settings: &Settings, mut mods: Mods) -> Result<Self, String> {
        let opened = mods.profile.as_mut().and_then(|own| own.files.take());
        let opened = RefCell::new(opened);
        let open = settings.games.as_ref().map(|[one, two]| {
            move |ports: &server_port::Ports,
                  engine: &Engine|
                  -> Result<Arc<dyn AreaFiles>, String> {
                let files = match opened.take() {
                    Some(files) => files,
                    None => GameFiles::open(Game::Kotor1, [one, two], None)?,
                };
                Ok(Arc::new(files.areas(ports)?.with_areas(engine.registry())))
            }
        });
        let open = open.as_ref().map(|open| open as Opens<'_>);
        Self::with_files(settings, mods, open)
    }

    /// The same with the areas that `open` finds, when there is one.
    pub(crate) fn with_files(
        settings: &Settings,
        mods: Mods,
        open: Option<Opens<'_>>,
    ) -> Result<Self, String> {
        let is_plain = mods.is_none() && settings.records.is_empty();
        let profile = mods.profile;
        if settings.mods.is_some() && profile.is_none() {
            return Err(
                "the settings name mods. The program has to read them with `Mods::of`".into(),
            );
        }
        let asks = match &profile {
            Some(own) => Some(mods::entry(own.same.as_ref())),
            None => is_plain.then(|| mods::entry(None)),
        };
        let engine = match mods.engine {
            Some(engine) => engine,
            None => engine(&[]).map_err(|error| error.to_string())?,
        };
        engine.check_several_cells()?;
        // What reads an area of KOTOR makes its level with the parts of the program. They are
        // not known otherwise, and the area then does not load.
        sim::set_default_stage_plugins(engine.stages());
        let (game, rules, records) = match profile {
            Some(own) => (own.game, own.rules, own.records),
            None => (
                Game::Kotor1,
                Arc::new(RuleBook::defaults()),
                content_catalog::records_of(&engine, Game::Kotor1)?,
            ),
        };
        let mut own = Vec::new();
        for file in &settings.records {
            let name = file.display().to_string();
            let text = std::fs::read_to_string(file).map_err(|why| format!("{name}: {why}"))?;
            own.extend(parse_record_toml(&text, &name)?);
        }
        let mut patches = mods.records;
        patches.push((OWNER.to_string(), own));
        let records = records.with(&patches)?;
        let vehicles = (mods.vehicles)
            .or_else(|| engine.registry::<VehicleModels>().cloned())
            .unwrap_or_else(VehicleModels::default);
        let space = mods.space.unwrap_or_else(|| SpacePlugins::of(&engine));
        let content = Content {
            game,
            records,
            vehicles: &vehicles,
            space: &space,
            area: None,
        };
        let anims = Arc::new(AnimTable::stand_in());
        let made = Arc::new(match open {
            Some(_) => server_port::Ports::beside_areas(content, anims)?,
            None => server_port::Ports::new(content, anims)?,
        });
        check_names(settings, &made)?;
        let hooks = mods.hooks;
        let files = open.map(|open| open(&made, &engine)).transpose()?;
        let files = files.map(|files| -> Arc<dyn AreaFiles> {
            Arc::new(WorldAreas {
                ports: Arc::clone(&made),
                files,
                hooks: hooks.clone(),
                engine: engine.clone(),
            })
        });
        let mut areas = Vec::new();
        if let Some(files) = &files {
            areas = cells::areas(made.stars(), "");
            if let Some(gone) = areas.iter().find(|area| !files.has(&area.module)) {
                return Err(format!("{} has no area `{}`", title(game), gone.module));
            }
            areas = cells::with_modules(areas, &files.modules());
        }
        let tables = files
            .as_ref()
            .map(|files| files.level(&files::tables(game)));
        let tables = tables.transpose()?;
        let port = move |level: Level| {
            let level = of_server(level, &hooks, &engine);
            match &tables {
                Some(area) => level.with_tables_of(area),
                None => level,
            }
        };
        let first = |own: &crate::UniverseSettings| port(made.level(&own.planet));
        let other = |planet: &String| (server_port::site(planet), port(made.level(planet)));
        let (ports, others) = (
            settings.universes.iter().map(first).collect(),
            made.planets().iter().map(other).collect(),
        );
        let stars = Arc::clone(made.stars());
        let made = move |name: &str| Some(port(made.made(name)?));
        Ok(Self {
            settings: settings.clone(),
            game,
            rules,
            asks,
            ports,
            others,
            made: Made::of(&stars, made),
            areas,
            files,
            program: None,
        })
    }

    /// The same world with a program of a project, which `make` makes for each universe that
    /// runs ([`World::program`]).
    #[must_use]
    pub fn with_program(
        mut self,
        make: impl Fn(u16) -> Result<Box<dyn Program>, String> + Send + Sync + 'static,
    ) -> Self {
        self.program = Some(Box::new(make));
        self
    }

    /// The name of the game whose star systems and areas are in the world.
    pub fn game(&self) -> &'static str {
        title(self.game)
    }

    /// Loads every area of the game where ships can land, and says why one does not load. The
    /// answer is how many there are.
    pub fn check_areas(&self) -> Result<usize, String> {
        let areas = self.areas.iter().filter(|area| area.site.is_some());
        let mut count = 0;
        for area in areas {
            self.area(area)?;
            count += 1;
        }
        Ok(count)
    }

    fn area(&self, area: &Area) -> Result<Level, String> {
        let files = self.files.as_ref().ok_or_else(|| {
            format!(
                "the save has the area {} of KOTOR, and this server does not have it. Give the settings the folders of KOTOR again (`kotor1` and `kotor2`)",
                area.module
            )
        })?;
        files.level(&area.request(self.game.key()))
    }

    /// Puts the ships into the first port of a new universe. They are not a part of its level,
    /// because the game of a player makes the level without the settings.
    pub(crate) fn add_ships(&self, universe: &mut Universe) -> Result<(), String> {
        let catalog = Arc::clone(self.port(0).vehicles());
        let ship = catalog.vehicle(InternId::of(&self.settings.ship));
        let ship = ship.ok_or("the vehicle for the ports is gone")?;
        for nth in 0..self.settings.ships {
            let at = CraftPos::from_metres(ship_at(nth).map(f64::from));
            let at = at.ok_or("a ship is out of reach")?;
            let body = RigidState::at(at, DetQuat::IDENTITY);
            // The universe gives the parts their numbers.
            let craft = catalog.new_craft(ship, body, Medium::Air, PartInstanceId::default);
            let added = universe.spawn_craft_in_cell(PORT, &craft);
            added.ok_or("no number is left for a ship")?;
        }
        Ok(())
    }

    fn port(&self, nth: u16) -> &Level {
        &self.ports[usize::from(nth)]
    }

    /// The star systems that belong to other universes than `nth`, each with its universe.
    fn elsewhere(&self, nth: u16) -> BTreeMap<InternId, u16> {
        let universes = self.settings.universes.iter();
        let named: BTreeMap<InternId, u16> = (0..)
            .zip(universes)
            .flat_map(|(nth, one)| {
                one.systems
                    .iter()
                    .map(move |name| (InternId::of(name), nth))
            })
            .collect();
        let systems = self.port(nth).universe();
        let mut all: BTreeMap<InternId, u16> = (systems.systems())
            .map(|system| (system.id, named.get(&system.id).copied().unwrap_or(0)))
            .collect();
        all.retain(|_, owner| *owner != nth);
        all
    }
}

fn title(game: Game) -> &'static str {
    match game {
        Game::Kotor2 => "KOTOR 2",
        _ => "KOTOR 1",
    }
}

/// Where the ship `nth` stands in the first port.
pub(crate) fn ship_at(nth: u8) -> [f32; 3] {
    [f32::from(nth) * SHIPS_APART_M, TO_SHIPS_M, SHIP_HIGH_M]
}

/// Where the player in `seat` begins.
fn player_at(seat: Seat) -> [f32; 3] {
    let (row, place) = (seat.0 / IN_A_ROW, seat.0 % IN_A_ROW);
    [f32::from(place) * APART_M, -f32::from(row) * APART_M, 0.0]
}

/// Every record that the settings name is there.
fn check_names(settings: &Settings, made: &server_port::Ports) -> Result<(), String> {
    let systems = made.stars();
    if made
        .vehicles()
        .vehicle(InternId::of(&settings.ship))
        .is_none()
    {
        return Err(format!("there is no vehicle `{}`", settings.ship));
    }
    for (nth, one) in settings.universes.iter().enumerate() {
        let missing =
            (one.systems.iter()).find(|name| systems.system(InternId::of(name)).is_none());
        if let Some(name) = missing {
            return Err(format!("universe {nth}: there is no star system `{name}`"));
        }
        let planet = InternId::of(&one.planet);
        let home = systems.systems().find(|one| one.places.contains(&planet));
        let home = home.filter(|_| made.planets().contains(&one.planet));
        let home = home.ok_or_else(|| {
            format!(
                "universe {nth}: there is no planet, moon or station `{}`",
                one.planet
            )
        })?;
        let owner = (settings.universes.iter())
            .position(|one| (one.systems.iter()).any(|name| InternId::of(name) == home.id))
            .unwrap_or(0);
        if owner != nth {
            return Err(format!(
                "universe {nth}: `{}` is in a star system of the universe {owner}",
                one.planet
            ));
        }
    }
    Ok(())
}

impl World for Ports {
    fn begin(&self, nth: u16, clock: (u64, u64)) -> Result<Universe, String> {
        let settings = self.settings.universe(nth)?;
        let mut universe = Universe::of_server(Beginning {
            share: IdShare {
                nth,
                of: self.settings.universes.len() as u16,
            },
            clock,
            max_active_cells: self.settings.cells,
            seats: self.settings.seats,
            root: CellFrame::root(PORT),
            level: self.port(nth).clone(),
            config: WorldConfig::one_seat(),
            rules: Arc::clone(&self.rules),
        })?;
        self.add_ships(&mut universe)?;
        universe.set_space_lives(true);
        universe.set_home_in_space(Some(Origin::At(InternId::of(&settings.planet))));
        Ok(universe)
    }

    fn level_of(
        &self,
        nth: u16,
        cell: CellId,
        place: Option<&CellFrame>,
        _: &str,
    ) -> Result<Level, String> {
        if let Some(area) = self.areas.iter().find(|area| area.cell == cell) {
            return self.area(area);
        }
        if let Some(area) = place.and_then(|place| self.made.area(place)) {
            return match self.made.port(&area.module) {
                Some(port) => Ok(port),
                None => self.area(&area),
            };
        }
        if cells::is_area(cell) {
            return Err(format!(
                "the save has the area {} of KOTOR, and this server does not have it. Give the settings the folders of KOTOR again (`kotor1` and `kotor2`)",
                cell.0
            ));
        }
        Ok(match (cell, cells::other(&self.others, cell)) {
            (PORT, _) => self.port(nth).clone(),
            (_, Some((_, level))) => level.clone(),
            _ => self.port(nth).as_open_space(),
        })
    }

    fn cells(&self, nth: u16) -> Box<dyn Cells> {
        let begins = |seat| (player_at(seat), 90.0, WorldConfig::one_seat().sheet);
        let first = self.port(nth).name();
        let areas = self
            .files
            .as_ref()
            .map(|files| GameAreas::new(self.game.key(), Arc::clone(files), &self.areas));
        let faces = self.files.as_ref().and_then(|files| files.faces());
        let cells = PortCells::new(first, &self.others, begins).with_areas(areas);
        Box::new(cells.with_faces(faces).with_made(self.made.clone()))
    }

    fn settle(&self, nth: u16, universe: &mut Universe) {
        universe.set_elsewhere(self.elsewhere(nth));
        universe.set_space_traffic(self.settings.traffic);
    }

    fn rules(&self) -> Arc<RuleBook> {
        Arc::clone(&self.rules)
    }

    fn mods(&self) -> Option<GameFingerprint> {
        self.asks.clone()
    }

    fn program(&self, nth: u16) -> Result<Option<Box<dyn Program>>, String> {
        self.program.as_ref().map(|make| make(nth)).transpose()
    }
}
