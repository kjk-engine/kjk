//! The cells of a joined player's set in the game. The host names each cell that
//! the player may need. This module loads it beside the frames (`cell_loader`),
//! gives its level to the client, spawns its scene hidden, and shows the scene
//! when the player's character is in the cell.
//!
//! **What is drawn.** The render world lights one area at a time, so the game
//! draws the cell with the player's own character. The cell behind a doorway is
//! drawn with it while the camera sees through the doorway
//! (`game_render::doorway_view`). A crossing puts another scene in. The views
//! go on when the player saw the cell through the doorway (`behind`), and they
//! start over otherwise, as after a module change. A crossing needs no loading
//! screen when the scene is already spawned.
//!
//! **The scene that was left** stays, hidden, with the creatures and the clothes
//! that the views put into it (`left_scenes`). A player who turns round, or whom
//! the host puts back, sees it again at once. When there is no room for it, it
//! is taken down, and the cell is loaded once more. A cell for which a character
//! waits takes the place of a hidden scene that nobody waits for.
//!
//! **A cell behind a doorway** near the character can be seen before anybody goes
//! into it (`doorways`). It gets its entities before the other cells for which
//! nobody waits, and it takes the place of their scenes ([`NetCells::look_into`]).
//! The nearest one may also be one scene more than there are otherwise.
//!
//! **When video memory is short**, no hidden scene is spawned, and those that are
//! there are turned away (`ActiveScenes::turn_away`). A scene that was turned away
//! gets its entities again only after a pause ([`NoRoom`]), when its bytes fit.
//! Until then the player goes into its cell behind a loading screen.
//!
//! **A client that is not ready.** The host keeps a portal closed until the
//! player's client has the cell behind it. When a character waits there for
//! [`PATIENCE`], the player sees the loading screen of that module.
//!
//! **A scene that cannot be loaded again.** The client told the host that it has
//! the cell, so the host lets the character in. The game tries the scene again
//! after [`PAUSE`]. When the character is in the cell and the scene failed
//! [`TRIES`] times, the session ends with a message.
//!
//! A session in the classic form has no cells, and nothing here runs in it.

use std::collections::BTreeMap;
use std::sync::{Arc, PoisonError};
use std::time::{Duration, Instant};

use bevy::ecs::system::NonSendMarker;
use bevy::prelude::*;
use net::session::ClientEvent;
use net::session::cells_msg::CellPlace;
use net::session::client::cells::{CellView, Stage};
use sim::{CellId, CraftAtPort, InGalaxy, Level, Seat};
use vfs::resolver::Resolver;

use crate::active_scenes::{ActiveScenes, RenderCell, RenderOrigin, TurnedAway};
use crate::cell_frames::{CellFrames, Crossing};
use crate::cell_loader::{
    DressedScene, LoadedModule, LoadsModules, ModuleLoader, SpaceLevel, SpaceRequest,
};
use crate::doorways::{SeenDoorway, SeenDoorways};
use crate::hardware_budget::HardwareBudget;
use crate::lifecycle::LoadingScreen;
use crate::made::Forecast;
use crate::net_join::{Joined, log_built};
use crate::play::Wear;
use crate::scene::ControlledAt;
use crate::sim_host::{Lifecycle, Loading, OwnView, PlaceTold, SceneSwap};
use crate::stream_loader::{StreamPriority, drop_off_thread};
use crate::video_memory::{self, Pressure};

/// How long a character waits at a closed portal before the player sees the
/// loading screen.
pub const PATIENCE: Duration = Duration::from_secs(4);

/// The scene of the cell behind a doorway comes before others when the character
/// is no further away from the doorway than this, in metres.
pub const NEAR_M: f32 = 30.0;

/// More scenes than this never have entities at the same time (`ActiveScenes::can_admit_hidden`).
const MOST_SCENES: usize = 1 + crate::preload::MAX_STANDBY_CELLS;

/// How often the scene of a cell whose level is here may fail to load.
pub const TRIES: u32 = 3;

/// The pause before such a scene is loaded again.
pub const PAUSE: Duration = Duration::from_secs(2);

/// How often the pause of a scene that was turned away is doubled ([`NoRoom`]).
/// The longest one is 64 seconds.
pub const DOUBLED: u32 = 5;

/// Why the player cannot go into a cell that is no module.
pub const CANNOT_LOAD: &str = "this version of the game cannot load the host's place";

/// The scene of a cell that is not shown.
#[derive(Default)]
enum Scene {
    /// It is not here, or the run draws nothing.
    #[default]
    None,
    /// It is loaded, and has no entities.
    Loaded(DressedScene),
    /// Its entities are spawned, hidden.
    Spawned(Spawned),
}

struct Spawned {
    render: RenderCell,
    seated: Seated,
}

/// The players in the scene of a cell.
#[derive(Default)]
pub struct Seated {
    /// Their bodies among the models of the scene. None once the scene was
    /// shown, because the views know them from then on.
    pub bodies: Option<Vec<usize>>,
    /// What each of them wears there.
    pub wears: Vec<Wear>,
}

/// The loads of a cell's scene that failed, one after another.
struct Failed {
    times: u32,
    last: Instant,
    why: String,
}

/// Video memory was too short for a cell's scene, `times` times since the cell
/// was shown last. The pause is [`PAUSE`] the first time, and twice as long each
/// time after that, up to [`DOUBLED`] times.
struct NoRoom {
    times: u32,
    until: Instant,
    /// The bytes that the scene needs, as far as they are known.
    bytes: u64,
}

impl NoRoom {
    fn after(before: Option<NoRoom>, bytes: u64, now: Instant) -> NoRoom {
        let before = before.map_or((0, 0), |before| (before.times, before.bytes));
        NoRoom {
            times: before.0 + 1,
            until: now + PAUSE * 2u32.pow(before.0.min(DOUBLED)),
            bytes: if bytes == 0 { before.1 } else { bytes },
        }
    }

    /// Whether the scene may be tried again at `now`.
    fn is_over(&self, now: Instant) -> bool {
        now >= self.until && video_memory::fits_hidden(self.bytes)
    }
}

/// How much the player's character needs a cell.
#[derive(Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
enum Need {
    #[default]
    Later,
    /// It waits for the cell.
    Waits,
    /// It is in the cell.
    Home,
}

/// How much the scene of a cell is needed, the most needed one first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Rank {
    /// A character waits for the cell.
    Urgent,
    /// It is behind the doorway with this number, counted from the character.
    Near(usize),
    /// Nobody waits for it, and nobody can look into it.
    Idle,
}

struct Cell {
    place: CellPlace,
    /// Where it is in the galaxy, if the host has told it.
    in_galaxy: Option<InGalaxy>,
    /// The crafts at the ports that lead into it, as the host told them last.
    ports: Arc<[CraftAtPort]>,
    /// A character waits for the cell.
    urgent: bool,
    need: Need,
    level: Option<Result<Level, String>>,
    resolver: Option<Arc<Resolver>>,
    /// The templates of the creatures that play may make (`made::Forecast`).
    made: Vec<String>,
    scene: Scene,
    failed: Option<Failed>,
    no_room: Option<NoRoom>,
    screen: Option<LoadingScreen>,
    /// What the client was told already.
    told_level: bool,
    told_scene: bool,
    /// The client does not know the cell any more.
    has_left: bool,
    /// Since when a character waits and the client is not ready.
    waited_since: Option<Instant>,
}

impl Cell {
    fn new(place: CellPlace) -> Cell {
        Cell {
            place,
            in_galaxy: None,
            ports: Arc::default(),
            urgent: false,
            need: Need::Later,
            level: None,
            resolver: None,
            made: Vec::new(),
            scene: Scene::None,
            failed: None,
            no_room: None,
            screen: None,
            told_level: false,
            told_scene: false,
            has_left: false,
            waited_since: None,
        }
    }

    /// The client does not know the cell any more. If it is named again, the
    /// client has to be told everything again.
    fn leave(&mut self) {
        self.has_left = true;
        (self.told_level, self.told_scene) = (false, false);
        self.ports = Arc::default();
    }

    /// The name of its module. None for a place of another kind.
    fn module(&self) -> Option<&str> {
        match &self.place {
            CellPlace::Module(request) => Some(&request.module),
            CellPlace::Record(_) | CellPlace::Space { .. } | CellPlace::Inside { .. } => None,
        }
    }

    /// Whether the game makes its level from the level of another place.
    fn is_made(&self) -> bool {
        matches!(
            self.place,
            CellPlace::Space { .. } | CellPlace::Inside { .. }
        )
    }

    /// Whether it is the room inside of a ship.
    fn is_inside(&self) -> bool {
        matches!(self.place, CellPlace::Inside { .. })
    }

    /// Whether `level` is the level of its place. No run begins in open space or in the room
    /// inside of a ship, because their levels are made from another one.
    fn is_of(&self, level: &Level) -> bool {
        let is_it = |name: &str| name.eq_ignore_ascii_case(level.name());
        match &self.place {
            CellPlace::Module(request) => {
                let module = level.module().map(|module| module.name.as_str());
                module.is_some_and(|name| name.eq_ignore_ascii_case(&request.module))
            }
            CellPlace::Record(name) => is_it(name),
            CellPlace::Space { .. } | CellPlace::Inside { .. } => false,
        }
    }

    /// Its level is here, and its scene in a run that draws.
    fn is_here(&self, draws: bool) -> bool {
        matches!(self.level, Some(Ok(_))) && (!draws || !matches!(self.scene, Scene::None))
    }

    /// Whether the client can say that it is ready for the cell. A scene without
    /// room for its entities counts, because a loading screen covers the time in
    /// which they are spawned.
    fn can_be_drawn(&self, draws: bool, scenes: Option<&ActiveScenes>) -> bool {
        match &self.scene {
            Scene::None => !draws && self.level.is_some(),
            Scene::Loaded(_) => true,
            Scene::Spawned(_) => scenes.is_some_and(|scenes| self.has_entities(scenes)),
        }
    }

    /// Whether the entities of its scene are there.
    fn has_entities(&self, scenes: &ActiveScenes) -> bool {
        matches!(&self.scene, Scene::Spawned(spawned) if scenes.is_hidden(spawned.render))
    }

    /// Its scene was taken down at `now`. `turned_away` is there when video memory
    /// was short.
    fn lose_scene(&mut self, turned_away: Option<TurnedAway>, now: Instant) {
        let lost = std::mem::take(&mut self.scene);
        let Some(TurnedAway { scene, bytes }) = turned_away else {
            return;
        };
        self.no_room = Some(NoRoom::after(self.no_room.take(), bytes, now));
        if let (Some(scene), Scene::Spawned(Spawned { seated, .. })) = (scene, lost) {
            self.scene = Scene::Loaded(DressedScene {
                scene,
                bodies: seated.bodies.unwrap_or(Vec::new()),
                wears: seated.wears,
            });
        }
    }

    /// Whether video memory allows another try with its scene at `now`.
    fn may_have_room(&self, now: Instant) -> bool {
        self.no_room.as_ref().is_none_or(|room| room.is_over(now))
    }

    /// Takes what the loader made of it. A cell whose scene is gone is loaded
    /// again only for the scene. The client has its level already, and keeps it.
    fn take(&mut self, loaded: Result<LoadedModule, String>, now: Instant) {
        let has_level = matches!(self.level, Some(Ok(_)));
        match loaded {
            Ok(loaded) => {
                self.failed = None;
                self.resolver = loaded.resolver;
                self.made = loaded.made;
                self.scene = loaded.scene.map_or(Scene::None, Scene::Loaded);
                if !has_level {
                    self.level = Some(Ok(loaded.level));
                }
            }
            Err(why) if has_level => {
                let times = self.failed.as_ref().map_or(1, |failed| failed.times + 1);
                let last = now;
                self.failed = Some(Failed { times, last, why });
            }
            Err(why) => self.level = Some(Err(why)),
        }
    }

    /// Whether its scene may be loaded at `now`. After [`TRIES`] failures it may
    /// not, until the character needs the cell more than before. A scene without
    /// room in video memory waits only while the character does not need it.
    fn may_load(&mut self, is_home: bool, now: Instant) -> bool {
        let need = match (is_home, self.urgent) {
            (true, _) => Need::Home,
            (false, true) => Need::Waits,
            (false, false) => Need::Later,
        };
        if need > self.need {
            self.failed = None;
        }
        self.need = need;
        let may_again = |failed: &Failed| failed.times < TRIES && now >= failed.last + PAUSE;
        self.failed.as_ref().is_none_or(may_again)
            && (need > Need::Later || self.may_have_room(now))
    }
}

/// What the client is told of a cell.
pub enum Told {
    Level(CellId, Result<Box<Level>, String>),
    Scene(CellId),
}

/// The cell that the player's character came into.
pub struct Entered {
    pub level: Level,
    pub resolver: Option<Arc<Resolver>>,
    pub made: Vec<String>,
    /// The players in the scene. None in a run that draws nothing.
    pub seated: Option<Seated>,
    /// The cell that was shown before.
    pub left: Option<CellId>,
    /// The entities of the scene were there before, so the picture is whole at
    /// once.
    pub was_spawned: bool,
}

/// What the player waits for behind the loading screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Awaited {
    Cell(CellId),
    /// The area with this name, to which the player's ship flies down. Its cell may not be known
    /// yet.
    Area(String),
    /// Open space or the room inside of a ship, in which a loaded save was made. Its cell is not
    /// known yet.
    Space,
}

/// What the loading screen does for the cells.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Screen {
    Same,
    /// It comes up for this.
    Up(Awaited),
    /// The player waits for no cell any more.
    Down,
}

/// The cells of a player's set.
pub struct NetCells {
    /// None in a run that loads no modules.
    loader: Option<Box<dyn LoadsModules>>,
    /// The run draws the cells.
    draws: bool,
    /// The most scenes that have entities at the same time.
    most_scenes: usize,
    cells: BTreeMap<CellId, Cell>,
    /// Open space like each level that was in the session, by the name of that level. A ship
    /// that takes off from there flies in it.
    spaces: BTreeMap<String, Level>,
    /// The cell that is shown. None in the classic form, and when the level on
    /// the screen is that of no cell in the set.
    shown: Option<CellId>,
    /// The cells behind the doorways near the character, the nearest one first.
    near: Vec<CellId>,
    /// The last place in the galaxy that the host told of the cell that is shown.
    last_place: Option<InGalaxy>,
    /// The scenes whose entities are taken away next.
    gone: Vec<RenderCell>,
    /// What the loading screen is up for.
    waits_for: Option<Awaited>,
    /// The host loads another area for everybody. Until that is done, the client still names the
    /// cells of the world that ends.
    installs: bool,
    /// The save that was loaded last was made in no area, and no cell was shown since then.
    begins_in_space: bool,
    /// Since when the player's character is in no cell that the client knows.
    nowhere_since: Option<Instant>,
    counts: Counts,
    frames: CellFrames,
}

/// What happened in the session so far.
#[derive(Debug, Clone, Copy, Default, serde::Serialize)]
pub struct Counts {
    /// How often another cell came in.
    pub entered: u32,
    /// How often its entities were spawned before.
    pub were_spawned: u32,
    /// How often the loading screen came up.
    pub screens: u32,
}

impl NetCells {
    pub fn new(loader: Option<Box<dyn LoadsModules>>, draws: bool, most_scenes: usize) -> NetCells {
        NetCells {
            loader,
            draws,
            most_scenes,
            cells: BTreeMap::new(),
            spaces: BTreeMap::new(),
            shown: None,
            near: Vec::new(),
            last_place: None,
            gone: Vec::new(),
            waits_for: None,
            installs: false,
            begins_in_space: false,
            nowhere_since: None,
            counts: Counts::default(),
            frames: CellFrames::default(),
        }
    }

    /// The cells of a run that loads its modules with `lifecycle`.
    pub(crate) fn of(lifecycle: Option<&Lifecycle>) -> NetCells {
        let body = lifecycle.and_then(|lifecycle| lifecycle.body.clone());
        let draws = body.is_some();
        let loader = lifecycle.map(|lifecycle| {
            let loader = ModuleLoader::new(lifecycle.installer.clone(), body);
            Box::new(loader) as Box<dyn LoadsModules>
        });
        let most_scenes = HardwareBudget::current().max_resident_render_cells;
        NetCells::new(loader, draws, most_scenes)
    }

    /// Whether there is nothing to do, as in every session with one cell.
    pub fn is_idle(&self) -> bool {
        self.cells.is_empty() && self.gone.is_empty() && !self.begins_in_space
    }

    /// For the report of the run. None in the classic form.
    pub fn counts(&self) -> Option<Counts> {
        self.shown.map(|_| self.counts)
    }

    /// The cells of the player's set for a dump, each with what is here of it.
    pub fn facts(&self) -> Vec<serde_json::Value> {
        let fact = |(cell, had): (&CellId, &Cell)| {
            serde_json::json!({
                "cell": cell.0,
                "level": had.level.as_ref().is_some_and(Result::is_ok),
                "scene": match &had.scene {
                    _ if self.shown == Some(*cell) => "shown",
                    Scene::None => "none",
                    Scene::Loaded(_) => "loaded",
                    Scene::Spawned(_) => "spawned",
                },
                "needed": format!("{:?}", self.rank(*cell, had)),
                "has_left": had.has_left,
            })
        };
        self.cells.iter().map(fact).collect()
    }

    /// The frames around each time that another cell came in.
    pub fn crossings(&self) -> &[Crossing] {
        self.frames.crossings()
    }

    /// The names of the modules of the cells that may be shown next.
    pub fn next_modules(&self) -> Vec<&str> {
        let others = (self.cells.iter()).filter(|(cell, _)| self.shown != Some(**cell));
        others
            .filter_map(|(_, had)| had.level.as_ref()?.as_ref().ok()?.module())
            .map(|module| module.name.as_str())
            .collect()
    }

    /// Whether the loading screen is up because the player waits for a cell.
    pub fn waits(&self) -> bool {
        self.waits_for.is_some()
    }

    /// The game goes on from a save. With `in_space` the save was made in open space or in the
    /// room inside of a ship. The run loads the area that this space is like first, and the player
    /// does not see it.
    pub fn begin_from_save(&mut self, in_space: bool) {
        self.begins_in_space = in_space;
    }

    /// Whether [`NetCells::follow`] shows `home`, the cell with the player's
    /// character, in this frame. `here` is the level that is shown. When it
    /// cannot, the views keep the last picture of the cell before, because the
    /// snapshots of `home` do not fit its level.
    pub fn shows(&mut self, home: Option<CellId>, here: &Level) -> bool {
        if self.installs {
            return home.is_none();
        }
        self.adopt_first(home, here);
        home.is_none_or(|home| {
            let cell = self.cells.get(&home);
            self.shown == Some(home) || cell.is_some_and(|cell| cell.is_here(self.draws))
        })
    }

    /// The run already shows `cell`, whose level is `level`. A player who joins
    /// a session with several cells starts like this.
    pub fn begin_in(&mut self, cell: CellId, place: CellPlace, level: Level) {
        self.need(cell, place, true);
        self.adopt(cell, level);
    }

    /// Takes the client's news of the cells.
    pub fn hear(&mut self, event: &ClientEvent) {
        match event {
            ClientEvent::NeedCell {
                cell,
                place,
                urgent,
            } => self.need(*cell, place.clone(), *urgent),
            // It is of the cell that is shown.
            ClientEvent::Place(_) | ClientEvent::Ports(_) => {
                if let Some(shown) = self.shown {
                    self.hear_of(shown, event);
                }
            }
            ClientEvent::InCell { cell, event } => self.hear_of(*cell, event),
            ClientEvent::CellLeft { cell } => {
                if let Some(cell) = self.cells.get_mut(cell) {
                    cell.leave();
                }
            }
            // The client joined its host again, which names the cells again.
            ClientEvent::Welcome(_) => {
                self.installs = false;
                self.cells.values_mut().for_each(Cell::leave);
                self.forget_ports();
            }
            // The session goes on in the classic form.
            ClientEvent::Installing(_) | ClientEvent::NeedLevel(_) => {
                self.installs = matches!(event, ClientEvent::Installing(_));
                self.shown = None;
                self.last_place = None;
                self.waits_for = None;
                self.cells.values_mut().for_each(Cell::leave);
                self.forget_left();
            }
            // The other area is there, or the host has given it up.
            ClientEvent::Installed { .. } | ClientEvent::Resumed { .. } => self.installs = false,
            _ => {}
        }
    }

    /// Takes what the host told of `cell`.
    fn hear_of(&mut self, cell: CellId, event: &ClientEvent) {
        if matches!(event, ClientEvent::Ports(_)) {
            // The host remembers only the last list that it told.
            self.forget_ports();
        }
        let Some(cell) = self.cells.get_mut(&cell) else {
            return;
        };
        match event {
            ClientEvent::Place(place) => cell.in_galaxy = Some(*place),
            ClientEvent::Ports(crafts) => cell.ports = crafts.as_slice().into(),
            _ => {}
        }
    }

    fn forget_ports(&mut self) {
        for cell in self.cells.values_mut() {
            cell.ports = Arc::default();
        }
    }

    fn need(&mut self, cell: CellId, place: CellPlace, urgent: bool) {
        let is_known = self.cells.get(&cell).is_some_and(|had| had.place == place);
        if !is_known {
            debug!(target: "net", cell = cell.0, ?place, "a cell came into the player's set");
            self.shown = self.shown.filter(|shown| *shown != cell);
            self.forget(cell);
        }
        let had = self.cells.entry(cell).or_insert_with(|| Cell::new(place));
        (had.urgent, had.has_left) = (urgent, false);
    }

    /// Drops the cells that left the set. The one that is shown stays until
    /// another one is.
    fn forget_left(&mut self) {
        let left = |(cell, had): (&CellId, &Cell)| {
            (had.has_left && self.shown != Some(*cell)).then_some(*cell)
        };
        let left: Vec<CellId> = self.cells.iter().filter_map(left).collect();
        for cell in left {
            self.forget(cell);
        }
    }

    fn forget(&mut self, cell: CellId) {
        if let Some(loader) = &mut self.loader {
            loader.cancel(cell);
        }
        debug!(target: "net", cell = cell.0, "a cell left the player's set");
        match self.cells.remove(&cell).map(|had| had.scene) {
            Some(Scene::Loaded(scene)) => drop_off_thread(scene),
            Some(Scene::Spawned(spawned)) => self.gone.push(spawned.render),
            Some(Scene::None) | None => {}
        }
    }

    /// `cell` is the one that the run already shows, with the level `level`.
    fn adopt(&mut self, cell: CellId, level: Level) {
        self.shown = Some(cell);
        self.begins_in_space = false;
        if let Some(loader) = &mut self.loader {
            loader.cancel(cell);
        }
        if let Some(had) = self.cells.get_mut(&cell) {
            had.level = Some(Ok(level));
        }
    }

    /// The character at `at` can look through `doorways` of the cell that is shown.
    pub fn look_into(&mut self, doorways: &SeenDoorways, at: Option<Vec3>) {
        self.near.clear();
        let Some(at) = at.filter(|_| !doorways.0.is_empty()) else {
            return;
        };
        let away = |doorway: &SeenDoorway| Vec3::from(doorway.at.translation).distance(at);
        let mut all: Vec<(f32, CellId)> = (doorways.0.iter())
            .map(|doorway| (away(doorway), doorway.cell))
            .filter(|(away, _)| *away <= NEAR_M)
            .collect();
        all.sort_by(|(a, _), (b, _)| a.total_cmp(b));
        for (_, cell) in all {
            if !self.near.contains(&cell) {
                self.near.push(cell);
            }
        }
    }

    /// Goes on with every cell, without waiting for anything. `views` are the
    /// cells that the client knows, `home` is the one with the player's
    /// character, and `here` is the level that is shown at `now`. Returns what the
    /// client has to be told, and the cell that is shown from now on, if it is
    /// another one.
    pub fn follow(
        &mut self,
        views: &[CellView],
        home: Option<CellId>,
        (here, now): (&Level, Instant),
        mut scenes: Option<&mut ActiveScenes>,
    ) -> (Vec<Told>, Option<Entered>) {
        let home = home.filter(|_| !self.installs);
        if let Some(scenes) = scenes.as_deref_mut() {
            for render in self.gone.drain(..) {
                scenes.evict_cell(render, false);
            }
            let mut turned_away = scenes.take_turned_away();
            for had in self.cells.values_mut() {
                if let Scene::Spawned(own) = &had.scene
                    && !scenes.contains(own.render)
                {
                    let turned_away = turned_away.remove(&own.render);
                    had.lose_scene(turned_away, now);
                }
            }
            if !turned_away.is_empty() {
                drop_off_thread(turned_away);
            }
        }
        if self.begins_in_space {
            self.remember(here);
        }
        self.adopt_first(home, here);
        self.load(home, now);
        if let Some(scenes) = scenes.as_deref_mut() {
            self.spawn_waiting(scenes, now);
        }
        let told = self.news(views, scenes.as_deref());
        let entered = home
            .filter(|home| self.shown != Some(*home))
            .and_then(|home| self.enter(home, scenes));
        // Without a home the client is joining, and the host names its cells
        // again.
        if home.is_some() {
            self.forget_left();
        }
        (told, entered)
    }

    /// Finds the cell that the run shows when a session with one cell became one
    /// with several. It is the one whose module is that of `here`. When no cell
    /// has that module, the run shows none of the cells yet.
    fn adopt_first(&mut self, home: Option<CellId>, here: &Level) {
        let Some(home) = home.filter(|_| self.shown.is_none()) else {
            return;
        };
        self.remember(here);
        let mut all = std::iter::once(home).chain(self.cells.keys().copied());
        let is_here = |cell: &CellId| self.cells.get(cell).is_some_and(|had| had.is_of(here));
        let first = all.find(is_here).or_else(|| {
            // The session is on a test's level. Open space and the room inside of a ship have no
            // module either, but no area has their level.
            let is_made = self.cells.get(&home).is_some_and(Cell::is_made)
                || here.is_open_space()
                || sim::is_inside(here.name());
            (here.module().is_none() && !is_made).then_some(home)
        });
        if let Some(first) = first {
            self.adopt(first, here.clone());
        }
    }

    /// The cell that the run goes to, when the client says that it is `home`. While a ship moves
    /// to another server, its first server has the characters no more, and the client names any
    /// other cell. The run stays in the cell that it shows then, for [`PATIENCE`] at most. So a
    /// player inside of the ship sees no other place before the next server has the character.
    pub fn goes_to(
        &mut self,
        home: Option<CellId>,
        has_character: bool,
        now: Instant,
    ) -> Option<CellId> {
        let is_other = self.shown.is_some() && home.is_some() && home != self.shown;
        if has_character || !is_other {
            self.nowhere_since = None;
            return home;
        }
        let since = *self.nowhere_since.get_or_insert(now);
        home.filter(|_| now.saturating_duration_since(since) >= PATIENCE)
    }

    /// The run knows `level` now, so it can load open space like it.
    pub fn remember(&mut self, level: &Level) {
        remember(&mut self.spaces, level);
    }

    /// The cell that is shown. The classic form has none.
    pub fn shown(&self) -> Option<CellId> {
        self.shown
    }

    /// Where the cell that is shown is in the galaxy, if the host has told it.
    pub fn in_galaxy(&self) -> Option<InGalaxy> {
        self.cells.get(&self.shown?)?.in_galaxy
    }

    /// The last place in the galaxy that the host told of `cell`. It tells that only of the cell
    /// with the character.
    pub fn place_of(&self, cell: CellId) -> Option<InGalaxy> {
        self.cells.get(&cell)?.in_galaxy
    }

    /// The crafts at the ports that lead into the cell that is shown.
    pub fn ports(&self) -> Arc<[CraftAtPort]> {
        let shown = self.shown.and_then(|shown| self.cells.get(&shown));
        shown.map_or_else(Arc::default, |cell| Arc::clone(&cell.ports))
    }

    /// The level of `cell`, when it is here.
    pub fn level(&self, cell: CellId) -> Option<&Level> {
        self.cells.get(&cell)?.level.as_ref()?.as_ref().ok()
    }

    /// Whether `cell` is open space. The client may not know the cell.
    pub fn is_open_space(&self, cell: CellId) -> Option<bool> {
        let place = &self.cells.get(&cell)?.place;
        Some(matches!(place, CellPlace::Space { .. }))
    }

    /// Why the scene of `home`, the cell with the player's character, cannot be
    /// shown, after the last try.
    pub fn gave_up(&self, home: Option<CellId>) -> Option<&str> {
        let home = home.filter(|home| self.shown != Some(*home))?;
        let failed = self.cells.get(&home)?.failed.as_ref()?;
        (failed.times >= TRIES).then_some(&*failed.why)
    }

    /// Takes what is loaded, and starts to load what is missing.
    fn load(&mut self, home: Option<CellId>, now: Instant) {
        self.last_place = self.in_galaxy().or(self.last_place);
        let Some(loader) = &mut self.loader else {
            for cell in self.cells.values_mut() {
                cell.level
                    .get_or_insert_with(|| Err("this run plans no modules".into()));
            }
            return;
        };
        let progress = loader.poll();
        for (cell, screen) in progress.screens {
            if let Some(cell) = self.cells.get_mut(&cell) {
                cell.screen = Some(screen);
            }
        }
        for (cell, loaded) in progress.done {
            if let Err(why) = &loaded {
                error!(target: "net", cell = cell.0, "cannot load a cell: {why}");
            }
            if let Ok(loaded) = &loaded {
                remember(&mut self.spaces, &loaded.level);
            }
            if let Some(had) = self.cells.get_mut(&cell) {
                had.take(loaded, now);
            }
        }
        for (cell, had) in &mut self.cells {
            let has_no_level = matches!(had.level, Some(Err(_)));
            let is_shown = self.shown == Some(*cell);
            let may_load = had.may_load(home == Some(*cell), now);
            if had.has_left || has_no_level || is_shown || !may_load || had.is_here(self.draws) {
                continue;
            }
            let priority = match had.urgent {
                true => StreamPriority::P1High,
                false => StreamPriority::P2Normal,
            };
            let own = had.level.as_ref().and_then(|level| level.as_ref().ok());
            let mut inside = None;
            let like = match &had.place {
                CellPlace::Module(request) => {
                    loader.start(*cell, request, priority);
                    continue;
                }
                CellPlace::Space { like } => like.as_deref(),
                CellPlace::Inside { ship, like } => {
                    inside = Some(*ship);
                    like.as_deref()
                }
                CellPlace::Record(name) if server_port::is_port(name) => {
                    loader.start_port(*cell, name, priority);
                    continue;
                }
                CellPlace::Record(_) => None,
            };
            let is_like = || self.spaces.get(&name_of(like?)?);
            let known = own.or_else(is_like);
            let level = match (known, like) {
                (Some(level), _) => SpaceLevel::Known(Box::new(level.clone())),
                (None, Some(CellPlace::Module(request))) => SpaceLevel::Like(request.clone()),
                (None, Some(CellPlace::Record(name))) if server_port::is_port(name) => {
                    SpaceLevel::LikePort(name.clone())
                }
                (None, _) => {
                    had.level = Some(Err(CANNOT_LOAD.into()));
                    continue;
                }
            };
            // The host tells the place only of the cell with the character. The rooms of two
            // docked ships and the space around them are at one place, so the sky of such a cell
            // is right before the character comes into it.
            let at = had.in_galaxy.or(self.last_place);
            let space = SpaceRequest { level, inside, at };
            loader.start_space(*cell, &space, priority);
        }
    }

    /// Spawns the scenes for which there is room, hidden. Those that a character
    /// waits for come first, and then those behind the doorways near the character.
    /// None is spawned while video memory is short. The character then goes into the
    /// cell behind a loading screen.
    fn spawn_waiting(&mut self, scenes: &mut ActiveScenes, now: Instant) {
        if video_memory::pressure() != Pressure::Normal {
            return;
        }
        let waits = |cell: &CellId| {
            let had = self.cells.get(cell)?;
            let waits = matches!(had.scene, Scene::Loaded(_)) && had.may_have_room(now);
            waits.then_some((self.rank(*cell, had), *cell))
        };
        let mut waiting: Vec<(Rank, CellId)> = self.cells.keys().filter_map(waits).collect();
        waiting.sort();
        for (rank, cell) in waiting {
            let most = self.most_with(cell);
            let has_room = scenes.can_admit_hidden(most).unwrap_or(false);
            if !has_room && !self.make_room(scenes, rank) {
                return;
            }
            if let Some(had) = self.cells.get_mut(&cell)
                && let Scene::Loaded(scene) = std::mem::take(&mut had.scene)
            {
                had.scene = Scene::Spawned(spawn(scenes, cell, scene));
            }
        }
    }

    /// The most scenes that have entities at the same time when that of `cell` is among them. The
    /// scene behind the nearest doorway comes on top of the others. Open space around the own ship
    /// keeps its scene then, because the player needs it when the character sits down at the
    /// controls.
    fn most_with(&self, cell: CellId) -> usize {
        let is_spawned = |near: &CellId| {
            let had = self.cells.get(near);
            had.is_some_and(|had| matches!(had.scene, Scene::Spawned(_)))
        };
        let nearest = self.near.first();
        self.most_scenes_when(nearest.is_some_and(|near| *near == cell || is_spawned(near)))
    }

    /// The most scenes with entities, and whether one of them is behind a doorway. A computer that
    /// draws one scene alone has no scene behind a doorway.
    fn most_scenes_when(&self, one_is_behind: bool) -> usize {
        match one_is_behind && self.most_scenes > 1 {
            true => (self.most_scenes + 1).min(MOST_SCENES),
            false => self.most_scenes,
        }
    }

    /// How much the scene of `cell` is needed.
    fn rank(&self, cell: CellId, had: &Cell) -> Rank {
        if had.urgent {
            return Rank::Urgent;
        }
        let near = self.near.iter().position(|near| *near == cell);
        near.map_or(Rank::Idle, Rank::Near)
    }

    /// Takes down a hidden scene that is needed less than one of the rank `rank`.
    /// Returns whether there was one.
    fn make_room(&mut self, scenes: &mut ActiveScenes, rank: Rank) -> bool {
        let idle = (self.cells.iter())
            .filter(|(_, had)| matches!(had.scene, Scene::Spawned(_)))
            .map(|(cell, had)| (self.rank(*cell, had), *cell))
            .filter(|(own, _)| *own > rank);
        // Of the scenes that nobody needs, the first one goes.
        let last = idle.max_by_key(|(rank, cell)| (*rank, std::cmp::Reverse(*cell)));
        let Some(had) = last.and_then(|(_, cell)| self.cells.get_mut(&cell)) else {
            return false;
        };
        if let Scene::Spawned(spawned) = std::mem::take(&mut had.scene) {
            debug!(target: "net", scene = ?spawned.render, "a hidden scene makes room for another");
            scenes.evict_cell(spawned.render, false);
        }
        true
    }

    /// What the client does not know yet of the cells in its set.
    fn news(&mut self, views: &[CellView], scenes: Option<&ActiveScenes>) -> Vec<Told> {
        let mut told = Vec::new();
        for CellView { cell, .. } in views {
            let is_shown = self.shown == Some(*cell);
            let Some(had) = self.cells.get_mut(cell) else {
                continue;
            };
            if let Some(level) = had.level.as_ref().filter(|_| !had.told_level) {
                told.push(Told::Level(*cell, level.clone().map(Box::new)));
                had.told_level = true;
            }
            if !had.told_scene && (is_shown || had.can_be_drawn(self.draws, scenes)) {
                told.push(Told::Scene(*cell));
                had.told_scene = true;
            }
        }
        told
    }

    /// Shows `home`, if its level and its scene are here.
    fn enter(&mut self, home: CellId, scenes: Option<&mut ActiveScenes>) -> Option<Entered> {
        let had = (self.cells.get_mut(&home)).filter(|cell| cell.is_here(self.draws))?;
        let level = had.level.clone()?.ok()?;
        let (resolver, made) = (had.resolver.clone(), had.made.clone());
        let left = self.shown.filter(|left| self.cells.contains_key(left));
        let (mut seated, mut was_spawned) = (None, true);
        if let Some(scenes) = scenes.filter(|_| self.draws) {
            let had = self.cells.get_mut(&home)?;
            was_spawned = had.has_entities(scenes);
            had.no_room = None;
            let spawned = match std::mem::take(&mut had.scene) {
                Scene::None => return None,
                Scene::Loaded(scene) => spawn(scenes, home, scene),
                Scene::Spawned(spawned) => spawned,
            };
            self.show(spawned.render, (home, left), scenes);
            seated = Some(spawned.seated);
        }
        let entered = Entered {
            level,
            resolver,
            made,
            seated,
            left,
            was_spawned,
        };
        self.stay_in_place(left, home);
        self.shown = Some(home);
        self.begins_in_space = false;
        self.frames.enter(home.0);
        self.counts.entered += 1;
        self.counts.were_spawned += u32::from(was_spawned);
        Some(entered)
    }

    /// The character goes from the cell `left` into `home`. When one of them is the room inside of
    /// a ship and the other one is another such room or the space around it, both are at one place
    /// of the galaxy. The sky then stays as it is until the host tells the place of `home`.
    fn stay_in_place(&mut self, left: Option<CellId>, home: CellId) {
        let Some(left) = left.and_then(|left| self.cells.get(&left)) else {
            return;
        };
        let (place, was_inside) = (left.in_galaxy, left.is_inside());
        let flew = left.is_made();
        if let Some(had) = self.cells.get_mut(&home)
            && ((flew && had.is_inside()) || (was_inside && had.is_made()))
        {
            had.in_galaxy = place.or(had.in_galaxy);
        }
    }

    /// Shows the scene `render` of `home`. The scene of the cell `left` stays,
    /// hidden, when there is room for it.
    fn show(
        &mut self,
        render: RenderCell,
        (home, left): (CellId, Option<CellId>),
        scenes: &mut ActiveScenes,
    ) {
        // The cell that the character left through a doorway is still seen through it.
        let is_near = |cell: &CellId| self.near.contains(cell);
        let is_doorway = is_near(&home) || left.as_ref().is_some_and(is_near);
        let most = self.most_scenes_when(is_doorway);
        // The new scene is counted already.
        let has_room = |scenes: &ActiveScenes| scenes.resident_count() <= most;
        let left = left.filter(|left| !self.cells[left].has_left);
        let stays = left.is_some() && (has_room(scenes) || self.make_room(scenes, Rank::Near(0)));
        debug!(
            target: "net",
            left = left.map(|cell| cell.0),
            stays,
            scenes = scenes.resident_count(),
            most,
            "the scene of the cell that the character left"
        );
        let old = scenes.promote_primary(render, Some(home), stays, false);
        if let Some((left, render)) = left.zip(old).filter(|_| stays)
            && let Some(had) = self.cells.get_mut(&left)
        {
            let seated = Seated::default();
            had.scene = Scene::Spawned(Spawned { render, seated });
        }
    }

    /// The run used these with the scene of `left` while that cell was shown. It
    /// needs them when the character comes back.
    fn put_back(
        &mut self,
        left: CellId,
        resolver: Option<Arc<Resolver>>,
        made: Vec<String>,
        wears: Vec<Wear>,
    ) {
        let Some(had) = self.cells.get_mut(&left) else {
            return;
        };
        (had.resolver, had.made) = (resolver, made);
        if let Scene::Spawned(spawned) = &mut had.scene {
            spawned.seated.wears = wears;
        }
    }

    /// What each player wears in the hidden scene of `cell`. The wardrobe changes it when it
    /// dresses them there.
    pub fn wears_in(&mut self, cell: CellId) -> Option<&mut Vec<Wear>> {
        match &mut self.cells.get_mut(&cell)?.scene {
            Scene::Spawned(spawned) => Some(&mut spawned.seated.wears),
            Scene::None | Scene::Loaded(_) => None,
        }
    }

    /// What the loading screen does at `now`. It comes up when a character
    /// waited for [`PATIENCE`] at a closed portal, and when the character is in a
    /// cell that cannot be shown yet. It is also up while the player's ship flies down to the
    /// area `landing`.
    pub fn screen(
        &mut self,
        views: &[CellView],
        home: Option<CellId>,
        landing: Option<String>,
        now: Instant,
    ) -> Screen {
        let home = home.filter(|_| !self.installs);
        for view in views {
            if let Some(cell) = self.cells.get_mut(&view.cell) {
                let waits = view.urgent && view.stage != Stage::Ready;
                cell.waited_since = waits.then(|| cell.waited_since.unwrap_or(now));
            }
        }
        let shown = self.shown;
        let waits = |(cell, had): (&CellId, &Cell)| {
            let waited = now.saturating_duration_since(had.waited_since?);
            (waited >= PATIENCE && shown != Some(*cell)).then_some(*cell)
        };
        let wanted = home
            .filter(|_| shown != home)
            .or_else(|| self.cells.iter().find_map(waits))
            .map(Awaited::Cell)
            .or(landing.map(Awaited::Area))
            .or(self.begins_in_space.then_some(Awaited::Space));
        // The screen of an area, or of a save, stays as it is when the cell comes.
        let is_same = match (&wanted, &self.waits_for) {
            (Some(Awaited::Cell(cell)), Some(Awaited::Area(area))) => {
                let module = self.cells.get(cell).and_then(Cell::module);
                module.is_some_and(|module| module.eq_ignore_ascii_case(area))
            }
            (Some(Awaited::Cell(_)), Some(Awaited::Space)) => true,
            (new, had) => new == had,
        };
        if is_same {
            self.waits_for = wanted;
            return Screen::Same;
        }
        self.counts.screens += u32::from(wanted.is_some());
        self.waits_for.clone_from(&wanted);
        wanted.map_or(Screen::Down, Screen::Up)
    }

    /// The loading screen of the module of `cell`, as far as it is here.
    pub fn loading(&self, cell: CellId, images: u32) -> Loading {
        let had = self.cells.get(&cell);
        let module = had.and_then(Cell::module).unwrap_or("").to_string();
        Loading::of_module(module, had.and_then(|had| had.screen.clone()), images)
    }
}

/// The key of a level or of a place with files in `NetCells::spaces`.
fn name_of(place: &CellPlace) -> Option<String> {
    match place {
        CellPlace::Module(request) => Some(request.module.to_ascii_lowercase()),
        CellPlace::Record(name) => Some(name.to_ascii_lowercase()),
        CellPlace::Space { .. } | CellPlace::Inside { .. } => None,
    }
}

fn remember(spaces: &mut BTreeMap<String, Level>, level: &Level) {
    if !level.is_open_space() && !sim::is_inside(level.name()) {
        let name = level.name().to_ascii_lowercase();
        spaces.entry(name).or_insert_with(|| level.as_open_space());
    }
}

/// Adds the entities of `dressed`, hidden.
fn spawn(scenes: &mut ActiveScenes, cell: CellId, dressed: DressedScene) -> Spawned {
    let render = scenes.allocate_cell(None);
    // Everything is drawn in the frame of the cell that is shown.
    scenes.mount_hidden(render, None, dressed.scene, [0; 3]);
    if let Some(entry) = scenes.entry_mut(render) {
        entry.sim_cell = Some(cell);
        entry.bodies.clone_from(&dressed.bodies);
    }
    Spawned {
        render,
        seated: Seated {
            bodies: Some(dressed.bodies),
            wears: dressed.wears,
        },
    }
}

/// The first system of a frame. With [`end_frame`] it times the frame. Both run
/// on the main thread, whose processor time they read.
pub(crate) fn begin_frame(mut joined: ResMut<Joined>, _: NonSendMarker) {
    joined.cells.frames.begin();
}

/// The last system of a frame. A frame behind a loading screen is not counted.
pub(crate) fn end_frame(
    mut joined: ResMut<Joined>,
    loading: Res<Loading>,
    scenes: Option<Res<ActiveScenes>>,
    _: NonSendMarker,
) {
    let counts = joined.cells.shown.is_some() && !loading.active;
    let spawns = scenes.is_some_and(|scenes| scenes.is_spawning());
    joined.cells.frames.end(counts, spawns);
}

/// Moves the origin of the picture along with the origin of the shown cell, so that nothing
/// that is drawn changes its place.
pub(crate) fn follow_origin(own: Res<OwnView>, origin: Option<ResMut<RenderOrigin>>) {
    if let (Some(way), Some(mut origin)) = (own.moved, origin) {
        origin.follow_frame(way);
    }
}

/// Where the character of `seat` is among the doorways of this frame. `last` is the place in the
/// last picture (`ControlledAt`). In the frame after a step through a doorway, that is a place of the
/// cell that the character left, and it can be far from every doorway of the shown one.
pub(crate) fn place_among_doorways(own: &OwnView, seat: Seat, last: Option<Vec3>) -> Option<Vec3> {
    own.drawn_feet(seat).or(last)
}

/// Goes on with the cells after each frame of the client (`net_join::advance`).
#[allow(clippy::too_many_arguments)]
pub(crate) fn follow(
    mut joined: ResMut<Joined>,
    mut swap: ResMut<SceneSwap>,
    mut loading: ResMut<Loading>,
    mut scenes: Option<ResMut<ActiveScenes>>,
    forecast: Option<ResMut<Forecast>>,
    (mut notices, mut own): (Option<ResMut<crate::loot::Told>>, ResMut<OwnView>),
    (doorways, character): (Option<Res<SeenDoorways>>, Option<Res<ControlledAt>>),
    mut commands: Commands,
) {
    if joined.cells.is_idle() {
        return;
    }
    let joined = &mut *joined;
    if let Some(doorways) = doorways {
        let last = character.and_then(|character| character.0);
        let at = place_among_doorways(&own, joined.joining.seat, last);
        joined.cells.look_into(&doorways, at);
    }
    let now = joined.joining.now();
    let mut client = joined.joining.client();
    let seat = joined.joining.seat;
    let has_character = (client.authority()).is_some_and(|world| world.body(seat).is_some());
    let (views, home) = (client.cells(), client.home_cell());
    let home = joined.cells.goes_to(home, has_character, Instant::now());
    let here = (&joined.level, Instant::now());
    let (told, entered) = (joined.cells).follow(&views, home, here, scenes.as_deref_mut());
    let tells = !told.is_empty();
    for told in told {
        match told {
            Told::Level(cell, level) => {
                if let Ok(level) = &level {
                    log_built(level);
                }
                client.provide_cell(now, cell, level.map(|level| *level));
            }
            Told::Scene(cell) => client.scene_ready(now, cell),
        }
    }
    drop(client);
    if tells {
        joined.joining.wake();
    }
    if let Some(why) = joined.cells.gave_up(home) {
        let why = format!("the next area could not be loaded ({why})");
        joined.end(why, notices.as_deref_mut());
        return;
    }
    let landing = crate::landing_view::loading(&own, &joined.level);
    match joined.cells.screen(&views, home, landing, Instant::now()) {
        Screen::Up(Awaited::Area(area)) => {
            info!(target: "net", area, "the player's ship waits for an area");
            let lifecycle = joined.lifecycle.as_ref();
            let screen = lifecycle.map(|own| own.installer.loading_screen(&area, None));
            *loading = Loading::of_module(area, screen, loading.images);
        }
        Screen::Up(Awaited::Cell(cell)) => {
            info!(target: "net", cell = cell.0, "the player waits for a cell");
            *loading = joined.cells.loading(cell, loading.images);
        }
        // The screen of the area that the save belongs to is up already.
        Screen::Up(Awaited::Space) => {
            info!(target: "net", "the player waits for the space in which the save was made");
        }
        // The screen of a cell that comes in goes away when the picture is whole.
        Screen::Down if entered.is_none() => {
            (loading.active, loading.committed) = (false, None);
        }
        Screen::Down | Screen::Same => {}
    }
    if joined.cells.begins_in_space {
        (loading.active, loading.committed) = (true, None);
    }
    let told = joined.cells.in_galaxy();
    if own.place.map(|place| place.told) != told {
        let since_ms = own.presented.current().time_ms;
        own.place = told.map(|told| PlaceTold { told, since_ms });
    }
    let ports = joined.cells.ports();
    if own.ports != ports {
        own.ports = ports;
    }
    let Some(entered) = entered else {
        return;
    };
    info!(
        target: "net",
        cell = home.map(|cell| cell.0),
        level = entered.level.name(),
        spawned = entered.was_spawned,
        "the player came into another cell"
    );
    if !entered.was_spawned || loading.active {
        loading.active = true;
        loading.progress = 1.0;
        loading.committed = Some(Instant::now());
    }
    let next = Forecast::new(entered.level.name(), entered.made);
    let made = match forecast {
        Some(mut now) => std::mem::replace(&mut *now, next).templates,
        None => {
            commands.insert_resource(next);
            Vec::new()
        }
    };
    joined.level = entered.level.clone();
    joined.generation += 1;
    let scene = entered.seated.is_some();
    let Seated { bodies, wears } = entered.seated.unwrap_or_else(Seated::default);
    // A player who changed clothes after the scene was made is dressed again
    // (`wardrobe`).
    let body = joined.lifecycle.as_ref().and_then(|own| own.body.as_ref());
    let wore = body.filter(|_| scene).map(|body| {
        let mut dressed = body.dressed.lock().unwrap_or_else(PoisonError::into_inner);
        std::mem::replace(&mut dressed.wears, wears)
    });
    let now = SceneSwap {
        generation: joined.generation,
        session_generation: joined.session_generation,
        cell_rev: swap.cell_rev,
        scene,
        body: bodies,
        level: entered.level,
        resolver: entered.resolver,
        step: None,
    };
    let was = std::mem::replace(&mut *swap, now);
    if let Some(left) = entered.left {
        (joined.cells).put_back(left, was.resolver, made, wore.unwrap_or_else(Vec::new));
    }
}
