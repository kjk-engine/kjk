//! The cells of a joined player's set in the game. The host names each cell that
//! the player may need. This module loads it beside the frames (`cell_loader`),
//! gives its level to the client, spawns its scene hidden, and shows the scene
//! when the player's character is in the cell.
//!
//! **What is drawn.** The render world lights one area at a time, so the game
//! draws only the cell with the player's own character. A crossing puts another
//! scene in and starts every view over, as a module change does. It needs no
//! loading screen when the scene is already spawned.
//!
//! **The scene that was left** is taken down. The views put the creatures and
//! the clothes that they made into the scene that they draw, and cannot take
//! them out again. A cell that stays in the set is loaded once more, so that the
//! player can go back.
//!
//! **A client that is not ready.** The host keeps a portal closed until the
//! player's client has the cell behind it. When a character waits there for
//! [`PATIENCE`], the player sees the loading screen of that module.
//!
//! A session in the classic form has no cells, and nothing here runs in it.

use std::collections::BTreeMap;
use std::sync::{Arc, PoisonError};
use std::time::{Duration, Instant};

use bevy::prelude::*;
use net::session::ClientEvent;
use net::session::cells_msg::CellPlace;
use net::session::client::cells::{CellView, Stage};
use sim::{CellId, Level};
use vfs::resolver::Resolver;

use crate::active_scenes::{ActiveScenes, CellRenderState, RenderCell};
use crate::cell_loader::{DressedScene, LoadedModule, LoadsModules, ModuleLoader};
use crate::hardware_budget::HardwareBudget;
use crate::lifecycle::LoadingScreen;
use crate::net_join::{Joined, log_built};
use crate::play::Wear;
use crate::sim_host::{Lifecycle, Loading, SceneSwap};
use crate::stream_loader::{StreamPriority, drop_off_thread};
use crate::video_memory::{Pressure, pressure};

/// How long a character waits at a closed portal before the player sees the
/// loading screen.
pub const PATIENCE: Duration = Duration::from_secs(4);

/// Why the player cannot go into a cell that is no module.
pub const CANNOT_LOAD: &str = "this version of the game cannot load the host's place";

/// The scene of a cell that is not shown.
enum Scene {
    /// It is not here, or the run draws nothing.
    None,
    /// It is loaded, and has no entities.
    Loaded(DressedScene),
    /// Its entities are spawned, hidden.
    Spawned(Spawned),
}

struct Spawned {
    render: RenderCell,
    bodies: Vec<usize>,
    wears: Vec<Wear>,
}

struct Cell {
    place: CellPlace,
    /// A character waits for the cell.
    urgent: bool,
    level: Option<Result<Level, String>>,
    resolver: Option<Arc<Resolver>>,
    /// The templates of the creatures that play may make (`made::Forecast`).
    made: Vec<String>,
    scene: Scene,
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
            urgent: false,
            level: None,
            resolver: None,
            made: Vec::new(),
            scene: Scene::None,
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
    }

    /// The name of its module. None for a place of another kind.
    fn module(&self) -> Option<&str> {
        match &self.place {
            CellPlace::Module(request) => Some(&request.module),
            CellPlace::Record(_) | CellPlace::Space { .. } => None,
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
        let Scene::Spawned(spawned) = &self.scene else {
            return false;
        };
        let entry = scenes.entry(spawned.render);
        entry.is_some_and(|entry| entry.state == CellRenderState::ResidentHidden)
    }

    fn take(&mut self, loaded: Result<LoadedModule, String>) {
        match loaded {
            Ok(loaded) => {
                self.resolver = loaded.resolver;
                self.made = loaded.made;
                self.scene = loaded.scene.map_or(Scene::None, Scene::Loaded);
                // A cell that was left is loaded again for its scene. The client
                // has its level already.
                if !matches!(self.level, Some(Ok(_))) {
                    self.level = Some(Ok(loaded.level));
                }
            }
            Err(why) => self.level = Some(Err(why)),
        }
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
    /// The players' bodies in the scene, and what they wear. None in a run that
    /// draws nothing.
    pub bodies: Option<(Vec<usize>, Vec<Wear>)>,
    /// The entities of the scene were there before, so the picture is whole at
    /// once.
    pub was_spawned: bool,
}

/// What the loading screen does for the cells.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Screen {
    Same,
    /// It comes up for this cell.
    Up(CellId),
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
    /// The cell that is shown. None in the classic form, and when the level on
    /// the screen is that of no cell in the set.
    shown: Option<CellId>,
    /// The scenes whose entities are taken away next.
    gone: Vec<RenderCell>,
    /// The cell for which the loading screen is up.
    waits_for: Option<CellId>,
    counts: Counts,
    /// When the last cell came in.
    entered_at: Option<Instant>,
    /// When this frame began.
    began: Option<Instant>,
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
    /// The longest frame in the second after a cell came in, and the longest of
    /// all the others since the first cell was shown. It is the time of the main
    /// thread from the first system to the last, in milliseconds.
    pub longest_after_entering_ms: f64,
    pub longest_other_ms: f64,
}

/// For so long the frames count as those after a cell came in.
const AFTER_ENTERING: Duration = Duration::from_secs(1);

impl NetCells {
    pub fn new(loader: Option<Box<dyn LoadsModules>>, draws: bool, most_scenes: usize) -> NetCells {
        NetCells {
            loader,
            draws,
            most_scenes,
            cells: BTreeMap::new(),
            shown: None,
            gone: Vec::new(),
            waits_for: None,
            counts: Counts::default(),
            entered_at: None,
            began: None,
        }
    }

    /// Counts how long the frame took that began with [`begin_frame`].
    fn end_frame(&mut self, now: Instant) {
        let Some(began) = self.began.take().filter(|_| self.shown.is_some()) else {
            return;
        };
        let entered = self.entered_at;
        let is_after = entered.is_some_and(|at| now.duration_since(at) < AFTER_ENTERING);
        let longest = match is_after {
            true => &mut self.counts.longest_after_entering_ms,
            false => &mut self.counts.longest_other_ms,
        };
        *longest = longest.max(now.duration_since(began).as_secs_f64() * 1e3);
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
        self.cells.is_empty() && self.gone.is_empty()
    }

    /// For the report of the run. None in the classic form.
    pub fn counts(&self) -> Option<Counts> {
        self.shown.map(|_| self.counts)
    }

    /// Whether the loading screen is up because the player waits for a cell.
    pub fn waits(&self) -> bool {
        self.waits_for.is_some()
    }

    /// Whether [`NetCells::follow`] shows `home`, the cell with the player's
    /// character, in this frame. `here` is the level that is shown. When it
    /// cannot, the views keep the last picture of the cell before, because the
    /// snapshots of `home` do not fit its level.
    pub fn shows(&mut self, home: Option<CellId>, here: &Level) -> bool {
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
            ClientEvent::CellLeft { cell } => {
                if let Some(cell) = self.cells.get_mut(cell) {
                    cell.leave();
                }
            }
            // The client joined its host again, which names the cells again.
            ClientEvent::Welcome(_) => self.cells.values_mut().for_each(Cell::leave),
            // The session goes on in the classic form.
            ClientEvent::Installing(_) | ClientEvent::NeedLevel(_) => {
                self.shown = None;
                self.waits_for = None;
                self.cells.values_mut().for_each(Cell::leave);
                self.forget_left();
            }
            _ => {}
        }
    }

    fn need(&mut self, cell: CellId, place: CellPlace, urgent: bool) {
        let is_known = self.cells.get(&cell).is_some_and(|had| had.place == place);
        if !is_known {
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
        match self.cells.remove(&cell).map(|had| had.scene) {
            Some(Scene::Loaded(scene)) => drop_off_thread(scene),
            Some(Scene::Spawned(spawned)) => self.gone.push(spawned.render),
            Some(Scene::None) | None => {}
        }
    }

    /// `cell` is the one that the run already shows, with the level `level`.
    fn adopt(&mut self, cell: CellId, level: Level) {
        self.shown = Some(cell);
        if let Some(loader) = &mut self.loader {
            loader.cancel(cell);
        }
        if let Some(had) = self.cells.get_mut(&cell) {
            had.level = Some(Ok(level));
        }
    }

    /// Goes on with every cell, without waiting for anything. `views` are the
    /// cells that the client knows, `home` is the one with the player's
    /// character, and `here` is the level that is shown. Returns what the client
    /// has to be told, and the cell that is shown from now on, if it is another
    /// one.
    pub fn follow(
        &mut self,
        views: &[CellView],
        home: Option<CellId>,
        here: &Level,
        mut scenes: Option<&mut ActiveScenes>,
    ) -> (Vec<Told>, Option<Entered>) {
        if let Some(scenes) = scenes.as_deref_mut() {
            for render in self.gone.drain(..) {
                scenes.evict_cell(render, false);
            }
        }
        self.adopt_first(home, here);
        self.load();
        if let Some(scenes) = scenes.as_deref_mut() {
            self.spawn_waiting(scenes);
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
        let mut all = std::iter::once(home).chain(self.cells.keys().copied());
        let first = match here.module() {
            // The session is on a test's level.
            None => Some(home),
            Some(module) => all.find(|cell| {
                let had = self.cells.get(cell).and_then(Cell::module);
                had.is_some_and(|had| had.eq_ignore_ascii_case(&module.name))
            }),
        };
        if let Some(first) = first {
            self.adopt(first, here.clone());
        }
    }

    /// Takes what is loaded, and starts to load what is missing.
    fn load(&mut self) {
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
            if let Some(had) = self.cells.get_mut(&cell) {
                had.take(loaded);
            }
        }
        for (cell, had) in &mut self.cells {
            let has_failed = matches!(had.level, Some(Err(_)));
            let is_shown = self.shown == Some(*cell);
            if had.has_left || has_failed || is_shown || had.is_here(self.draws) {
                continue;
            }
            let CellPlace::Module(request) = &had.place else {
                had.level = Some(Err(CANNOT_LOAD.into()));
                continue;
            };
            let priority = match had.urgent {
                true => StreamPriority::P1High,
                false => StreamPriority::P2Normal,
            };
            loader.start(*cell, request, priority);
        }
    }

    /// Spawns the scenes for which there is room, hidden. Those that a character
    /// waits for come first. The others are not spawned while video memory is
    /// short.
    fn spawn_waiting(&mut self, scenes: &mut ActiveScenes) {
        for urgent in [true, false] {
            if !urgent && pressure() != Pressure::Normal {
                return;
            }
            for (cell, had) in &mut self.cells {
                if had.urgent != urgent || !matches!(had.scene, Scene::Loaded(_)) {
                    continue;
                }
                if !scenes.can_admit_hidden(self.most_scenes).unwrap_or(false) {
                    return;
                }
                if let Scene::Loaded(scene) = std::mem::replace(&mut had.scene, Scene::None) {
                    had.scene = Scene::Spawned(spawn(scenes, *cell, scene));
                }
            }
        }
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
        let (mut bodies, mut was_spawned) = (None, true);
        if let Some(scenes) = scenes.filter(|_| self.draws) {
            was_spawned = had.has_entities(scenes);
            let spawned = match std::mem::replace(&mut had.scene, Scene::None) {
                Scene::None => return None,
                Scene::Loaded(scene) => spawn(scenes, home, scene),
                Scene::Spawned(spawned) => spawned,
            };
            scenes.promote_primary(spawned.render, Some(home), false, false);
            bodies = Some((spawned.bodies, spawned.wears));
        }
        let entered = Entered {
            level,
            resolver: had.resolver.clone(),
            made: had.made.clone(),
            bodies,
            was_spawned,
        };
        self.shown = Some(home);
        self.entered_at = Some(Instant::now());
        self.counts.entered += 1;
        self.counts.were_spawned += u32::from(was_spawned);
        Some(entered)
    }

    /// What the loading screen does at `now`. It comes up when a character
    /// waited for [`PATIENCE`] at a closed portal, and when the character is in a
    /// cell that cannot be shown yet.
    pub fn screen(&mut self, views: &[CellView], home: Option<CellId>, now: Instant) -> Screen {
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
            .or_else(|| self.cells.iter().find_map(waits));
        if wanted == self.waits_for {
            return Screen::Same;
        }
        self.waits_for = wanted;
        self.counts.screens += u32::from(wanted.is_some());
        wanted.map_or(Screen::Down, Screen::Up)
    }

    /// The loading screen of the module of `cell`, as far as it is here.
    pub fn loading(&self, cell: CellId, images: u32) -> Loading {
        let had = self.cells.get(&cell);
        let module = had.and_then(Cell::module).unwrap_or("").to_string();
        Loading::of_module(module, had.and_then(|had| had.screen.clone()), images)
    }
}

/// Adds the entities of `dressed`, hidden.
fn spawn(scenes: &mut ActiveScenes, cell: CellId, dressed: DressedScene) -> Spawned {
    let render = scenes.allocate_cell(None);
    // Everything is drawn in the frame of the cell that is shown.
    scenes.mount_hidden(render, None, dressed.scene, [0; 3]);
    if let Some(entry) = scenes.entry_mut(render) {
        entry.sim_cell = Some(cell);
    }
    Spawned {
        render,
        bodies: dressed.bodies,
        wears: dressed.wears,
    }
}

/// The first system of a frame. With [`end_frame`] it times the frame.
pub(crate) fn begin_frame(mut joined: ResMut<Joined>) {
    joined.cells.began = Some(Instant::now());
}

/// The last system of a frame.
pub(crate) fn end_frame(mut joined: ResMut<Joined>) {
    joined.cells.end_frame(Instant::now());
}

/// Goes on with the cells after each frame of the client (`net_join::advance`).
pub(crate) fn follow(
    mut joined: ResMut<Joined>,
    mut swap: ResMut<SceneSwap>,
    mut loading: ResMut<Loading>,
    mut scenes: Option<ResMut<ActiveScenes>>,
    mut commands: Commands,
) {
    if joined.cells.is_idle() {
        return;
    }
    let joined = &mut *joined;
    let now = joined.joining.now();
    let mut client = joined.joining.client();
    let (views, home) = (client.cells(), client.home_cell());
    let (told, entered) = (joined.cells).follow(&views, home, &joined.level, scenes.as_deref_mut());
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
    match joined.cells.screen(&views, home, Instant::now()) {
        Screen::Up(cell) => {
            info!(target: "net", cell = cell.0, "the player waits for a cell");
            *loading = joined.cells.loading(cell, loading.images);
        }
        // The screen of a cell that comes in goes away when the picture is whole.
        Screen::Down if entered.is_none() => {
            (loading.active, loading.committed) = (false, None);
        }
        Screen::Down | Screen::Same => {}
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
    commands.insert_resource(crate::made::Forecast::new(
        entered.level.name(),
        entered.made,
    ));
    joined.level = entered.level.clone();
    joined.generation += 1;
    let (bodies, wears) = entered.bodies.unzip();
    // A player who changed clothes after the scene was made is dressed again
    // (`wardrobe`).
    let body = joined.lifecycle.as_ref().and_then(|own| own.body.as_ref());
    if let (Some(body), Some(wears)) = (body, wears) {
        let mut dressed = body.dressed.lock().unwrap_or_else(PoisonError::into_inner);
        dressed.wears = wears;
    }
    *swap = SceneSwap {
        generation: joined.generation,
        session_generation: joined.session_generation,
        cell_rev: swap.cell_rev,
        scene: bodies.is_some(),
        body: bodies,
        level: entered.level,
        resolver: entered.resolver,
    };
}
