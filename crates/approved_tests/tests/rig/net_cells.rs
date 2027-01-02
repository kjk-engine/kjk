//! The cells of a joined player's set in the game (`game::net_cells`): what is
//! loaded, what the client hears of it, which scene is shown, and when the
//! loading screen comes up. The test loads nothing itself and draws nothing.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use kjk_game::active_scenes::{ActiveScenes, CellRenderState, CellSceneEntry, RenderCell};
use kjk_game::cell_loader::{
    DressedScene, LoadedModule, LoadsModules, Progress, SpaceLevel, SpaceRequest,
};
use kjk_game::lifecycle::LoadingScreen;
use kjk_game::net_cells::{
    Awaited, CANNOT_LOAD, DOUBLED, Entered, NetCells, PATIENCE, PAUSE, Screen, TRIES, Told,
};
use kjk_game::stream_loader::StreamPriority;
use net::session::cells_msg::CellPlace;
use net::session::client::cells::{CellView, Stage};
use net::session::msg::Welcome;
use net::session::{ClientEvent, InstallRequest};
use sim::module::ModuleData;
use sim::motion::AnimTable;
use sim::{CellId, DetQuat, InGalaxy, Level, Seat};

const A: CellId = CellId(0);
const B: CellId = CellId(1);
const C: CellId = CellId(2);

/// What the loader was asked, and what it answers next.
#[derive(Default)]
struct Loads {
    runs: BTreeMap<CellId, StreamPriority>,
    starts: usize,
    /// The last cell of open space that it was asked for. It says whether the game knew the
    /// level, and where the cell is in the galaxy.
    space: Option<(CellId, bool, Option<InGalaxy>)>,
    /// The last port of a server that it was asked for, or that it was asked to make space like.
    port: Option<(CellId, String)>,
    cancelled: Vec<CellId>,
    next: Progress,
}

struct Loader(Arc<Mutex<Loads>>);

impl LoadsModules for Loader {
    fn start(&mut self, cell: CellId, _: &InstallRequest, priority: StreamPriority) {
        let mut loads = self.0.lock().expect("one thread");
        loads.starts += usize::from(loads.runs.insert(cell, priority).is_none());
    }

    fn start_space(&mut self, cell: CellId, space: &SpaceRequest, priority: StreamPriority) {
        let mut loads = self.0.lock().expect("one thread");
        loads.starts += usize::from(loads.runs.insert(cell, priority).is_none());
        let is_known = matches!(space.level, SpaceLevel::Known(_));
        loads.space = Some((cell, is_known, space.at));
        if let SpaceLevel::LikePort(name) = &space.level {
            loads.port = Some((cell, name.clone()));
        }
    }

    fn start_port(&mut self, cell: CellId, name: &str, priority: StreamPriority) {
        let mut loads = self.0.lock().expect("one thread");
        loads.starts += usize::from(loads.runs.insert(cell, priority).is_none());
        loads.port = Some((cell, name.to_string()));
    }

    fn cancel(&mut self, cell: CellId) {
        let mut loads = self.0.lock().expect("one thread");
        if loads.runs.remove(&cell).is_some() {
            loads.cancelled.push(cell);
        }
    }

    fn poll(&mut self) -> Progress {
        let mut loads = self.0.lock().expect("one thread");
        let next = std::mem::take(&mut loads.next);
        for (cell, _) in &next.done {
            loads.runs.remove(cell);
        }
        next
    }
}

fn name(cell: CellId) -> String {
    format!("module{}", cell.0)
}

fn level(cell: CellId) -> Level {
    let floor = Arc::new(collision::BoxWorld::floor(100.0, 0.0, 1.0));
    let ground = approved_tests::proving_ground();
    let module = ModuleData {
        name: name(cell),
        ..ModuleData::clone(ground.module().expect("a module"))
    };
    Level::new(&name(cell), floor, Arc::new(AnimTable::stand_in())).with_module(module)
}

fn request(cell: CellId) -> InstallRequest {
    InstallRequest {
        game: "k1".into(),
        module: name(cell),
        arrival: String::new(),
        seats: 2,
        players: 2,
    }
}

fn place(cell: CellId) -> CellPlace {
    CellPlace::Module(request(cell))
}

/// The game of a player who is in A, and whose session has several cells.
struct Game {
    cells: NetCells,
    loads: Arc<Mutex<Loads>>,
    scenes: Option<ActiveScenes>,
    here: Level,
    views: BTreeMap<CellId, CellView>,
    home: Option<CellId>,
    /// The time of the next frame.
    now: Instant,
}

impl Game {
    fn new(draws: bool, most_scenes: usize) -> Game {
        let loads = Arc::new(Mutex::new(Loads::default()));
        let loader = Box::new(Loader(loads.clone()));
        let mut game = Game {
            cells: NetCells::new(Some(loader), draws, most_scenes),
            loads,
            scenes: draws.then(ActiveScenes::default),
            here: level(A),
            views: BTreeMap::new(),
            home: Some(A),
            now: Instant::now(),
        };
        if let Some(scenes) = &mut game.scenes {
            // The area that the run loaded before it joined.
            let area = scenes.allocate_cell(None);
            scenes.replace_primary(area, None, None, Box::default(), [0; 3]);
        }
        game.need(A, true);
        game
    }

    /// The game after its first frame with several cells.
    fn playing(draws: bool, most_scenes: usize) -> Game {
        let mut game = Game::new(draws, most_scenes);
        game.add_entities();
        assert_eq!(game.frame().0, ["level 0", "scene 0"]);
        game.is_ready(A);
        game
    }

    /// The client told the host that it loaded `cell`.
    fn is_ready(&mut self, cell: CellId) {
        self.views.get_mut(&cell).expect("a named cell").stage = Stage::Ready;
    }

    fn need(&mut self, cell: CellId, urgent: bool) {
        self.cells.hear(&ClientEvent::NeedCell {
            cell,
            place: place(cell),
            urgent,
        });
        let view = CellView {
            cell,
            epoch: Some(1),
            stage: Stage::Receiving,
            urgent,
            newest: None,
        };
        self.views.insert(cell, view);
    }

    fn leave(&mut self, cell: CellId) {
        self.cells.hear(&ClientEvent::CellLeft { cell });
        self.views.remove(&cell);
    }

    fn finish(&mut self, cell: CellId, works: bool) {
        let scene = self.scenes.is_some().then(DressedScene::default);
        let loaded = LoadedModule {
            level: level(cell),
            digest: [0; 32],
            scene,
            resolver: None,
            made: vec![name(cell)],
        };
        let loaded = works.then_some(loaded).ok_or("a broken file".to_string());
        self.loads().next.done.push((cell, loaded));
    }

    fn loads(&self) -> std::sync::MutexGuard<'_, Loads> {
        self.loads.lock().expect("one thread")
    }

    /// One frame. Returns what the client heard, such as `level 1`, and the cell
    /// that came in.
    fn frame(&mut self) -> (Vec<String>, Option<Entered>) {
        let views: Vec<CellView> = self.views.values().copied().collect();
        if let Some(scenes) = &mut self.scenes {
            // The scene world took them down in the frame before.
            scenes.take_pending_teardowns();
        }
        let shows = self.cells.shows(self.home, &self.here);
        let here = (&self.here, self.now);
        let (told, entered) = (self.cells).follow(&views, self.home, here, self.scenes.as_mut());
        if let Some(entered) = &entered {
            self.here = entered.level.clone();
        }
        // The views get the snapshots of a cell only with its level.
        let is_here = self.home.is_none_or(|home| self.here.name() == name(home));
        assert!(!shows || is_here, "{:?}", self.home);
        let told = told.iter().map(|told| match told {
            Told::Level(cell, Ok(level)) => {
                assert_eq!(level.name(), name(*cell));
                format!("level {}", cell.0)
            }
            Told::Level(cell, Err(why)) => format!("no level {}: {why}", cell.0),
            Told::Scene(cell) => format!("scene {}", cell.0),
        });
        (told.collect(), entered)
    }

    /// The scene world adds the entities of the cells that wait for them.
    fn add_entities(&mut self) {
        for (_, entry) in self.scenes.iter_mut().flat_map(ActiveScenes::iter_mut) {
            if let CellRenderState::PendingSpawn { hidden } = entry.state {
                entry.state = match hidden {
                    true => CellRenderState::ResidentHidden,
                    false => CellRenderState::Active,
                };
            }
        }
    }

    /// Loads `cell`, and gives its scene entities when there is room for it.
    fn bring(&mut self, cell: CellId) {
        self.frame();
        self.finish(cell, true);
        self.frame();
        self.add_entities();
        self.frame();
    }

    /// The scene of `cell` goes. `turn_away` takes it down.
    fn lose(&mut self, cell: CellId, turn_away: fn(&mut ActiveScenes, RenderCell) -> bool) {
        let scenes = self.scenes.as_mut().expect("it draws");
        let own = |(render, entry): (&RenderCell, &CellSceneEntry)| {
            (entry.sim_cell == Some(cell)).then_some(*render)
        };
        let render = scenes.iter().find_map(own).expect("it is spawned");
        assert!(turn_away(scenes, render));
    }

    fn take_down(&mut self, cell: CellId) {
        self.lose(cell, |scenes, render| scenes.evict_cell(render, false));
    }

    /// Video memory is short, and the scene of `cell` goes.
    fn turn_away(&mut self, cell: CellId) {
        self.lose(cell, |scenes, render| scenes.turn_away(render, 1));
    }

    /// The cells whose scenes have entities, beside the area that the run loaded
    /// first.
    fn spawned(&self) -> Vec<CellId> {
        let scenes = self.scenes.iter().flat_map(ActiveScenes::iter);
        let mut cells: Vec<CellId> = scenes.filter_map(|(_, entry)| entry.sim_cell).collect();
        cells.sort_unstable();
        cells
    }

    /// How many scenes have entities and are not taken down.
    fn residents(&self) -> usize {
        self.scenes.as_ref().map_or(0, ActiveScenes::resident_count)
    }

    fn screen(&mut self, now: Instant) -> Screen {
        let views: Vec<CellView> = self.views.values().copied().collect();
        self.cells.screen(&views, self.home, None, now)
    }
}

/// A named cell is loaded, its scene is spawned hidden, and the client hears of
/// both. The character walks in and out again, from one frame to the next. No
/// scene is loaded again for that, and no loading screen comes up.
#[test]
fn a_cell_is_loaded_before_the_character_enters_it() {
    for draws in [true, false] {
        let mut game = Game::playing(draws, 3);
        assert_eq!(game.loads().starts, 0, "A is what the run shows");

        game.need(B, false);
        assert!(game.frame().0.is_empty());
        assert_eq!(game.loads().runs[&B], StreamPriority::P2Normal);
        game.need(B, true);
        game.frame();
        assert_eq!(game.loads().runs[&B], StreamPriority::P1High);

        game.finish(B, true);
        let told = game.frame().0;
        if draws {
            assert_eq!(told, ["level 1"], "the scene has no entities yet");
            assert!(game.frame().0.is_empty());
            game.add_entities();
            assert_eq!(game.frame().0, ["scene 1"]);
        } else {
            assert_eq!(told, ["level 1", "scene 1"]);
        }

        // B stays in the set while the character goes there and comes back.
        for (home, left) in [(B, A), (A, B), (B, A), (A, B)] {
            assert_eq!(game.cells.next_modules(), [name(home)]);
            game.home = Some(home);
            let (told, entered) = game.frame();
            assert!(told.is_empty(), "{told:?}");
            let entered = entered.expect("the cell comes in");
            assert!(entered.was_spawned);
            assert_eq!(
                (entered.level.name(), entered.left),
                (&*name(home), Some(left))
            );
            assert_eq!(game.screen(Instant::now()), Screen::Same);
            assert_eq!(game.residents(), if draws { 2 } else { 0 });
        }
        assert!(game.frame().1.is_none(), "it comes in once");
        assert_eq!(game.loads().starts, 1);
        let counts = game.cells.counts().expect("cells");
        assert_eq!(
            (counts.entered, counts.were_spawned, counts.screens),
            (4, 4, 0)
        );
    }
}

/// While another scene is there, the views add their models to the scene that is
/// shown in parts, over many frames. Without another scene they add all of them
/// at once, because the scene came behind a loading screen.
#[test]
fn the_views_have_little_time_beside_another_scene() {
    for has_other in [false, true] {
        let mut game = Game::playing(true, 3);
        if has_other {
            game.need(B, false);
            game.bring(B);
        }
        let mut slice = game.scenes.as_ref().expect("it draws").slice();
        assert!(slice.has_room(), "the first part is always done");
        // Longer than the time in one frame on every hardware tier.
        std::thread::sleep(Duration::from_millis(5));
        slice.end_part();
        assert_eq!(slice.has_room(), !has_other);
    }
}

/// A scene goes for a scene that is needed more. It is loaded again, so that
/// the player can still go there without waiting for the disk.
#[test]
fn a_scene_that_was_taken_down_is_loaded_again() {
    let urgent = |game: &mut Game| {
        game.need(C, true);
        game.bring(C);
        vec![C]
    };
    let crosses = |game: &mut Game| {
        game.need(C, false);
        game.bring(C);
        game.home = Some(C);
        assert!(!game.frame().1.expect("the cell comes in").was_spawned);
        vec![C]
    };
    let short_of_memory = |game: &mut Game| {
        game.take_down(B);
        game.frame();
        vec![]
    };
    let cases: [fn(&mut Game) -> Vec<CellId>; 3] = [urgent, crosses, short_of_memory];
    for (number, change) in cases.into_iter().enumerate() {
        let mut game = Game::playing(true, 2);
        game.need(B, false);
        game.bring(B);
        assert_eq!(game.spawned(), [B]);
        assert_eq!(change(&mut game), game.spawned(), "case {number}");
        assert!(game.residents() <= 2, "case {number}");
        game.frame();
        assert!(game.loads().runs.contains_key(&B), "case {number}");
    }
}

/// Video memory runs short each time the scene of B is there, and the game turns
/// it away. The pause before the next try is twice as long each time, up to a
/// limit. A scene that was never shown needs no second load. One that was shown
/// is loaded again after the pause, or at once when a character waits for it. The
/// character can enter the cell at any time. A loading screen covers that.
#[test]
fn a_scene_without_room_is_tried_after_a_pause() {
    let moment = Duration::from_millis(1);
    for (was_shown, urgent) in [(false, false), (false, true), (true, false), (true, true)] {
        let mut game = Game::playing(true, 3);
        game.need(B, urgent);
        game.bring(B);
        if was_shown {
            for home in [B, A] {
                game.home = Some(home);
                assert!(game.frame().1.is_some());
            }
        }
        game.is_ready(B);
        // The scene that is loaded again was not shown, so one round is enough.
        let rounds = if was_shown { 1 } else { DOUBLED + 3 };
        let mut loads = 1;
        for number in 0..rounds {
            game.turn_away(B);
            assert!(game.frame().0.is_empty());
            assert!(!game.spawned().contains(&B), "try {number}");
            let loads_now = was_shown && urgent;
            assert_eq!(game.loads().runs.contains_key(&B), loads_now);
            if loads_now {
                game.finish(B, true);
                loads += 1;
            }
            game.now += PAUSE * 2u32.pow(number.min(DOUBLED)) - moment;
            game.frame();
            assert!(!game.spawned().contains(&B), "the pause of try {number}");
            game.now += moment;
            game.frame();
            if was_shown && !urgent {
                assert!(game.loads().runs.contains_key(&B), "after the pause");
                game.finish(B, true);
                loads += 1;
                game.frame();
            }
            assert!(game.spawned().contains(&B), "after the pause of {number}");
            game.add_entities();
        }
        assert_eq!(game.loads().starts, loads, "{was_shown} {urgent}");

        game.turn_away(B);
        game.home = Some(B);
        assert!(!game.frame().1.expect("the cell comes in").was_spawned);
    }
}

/// The second load of a cell can fail. The client keeps the level that it has,
/// and the scene is tried again after a pause. The tries start over when the
/// character waits for the cell, and when it is in the cell. The game gives up
/// when it is in the cell and no try worked.
#[test]
fn a_scene_that_cannot_be_loaded_again_is_tried_a_few_times() {
    let moment = Duration::from_millis(1);
    for last_works in [true, false] {
        let mut game = Game::playing(true, 2);
        game.need(B, false);
        game.bring(B);
        game.is_ready(B);
        game.take_down(B);
        let later: fn(&mut Game) = |_| {};
        let waits: fn(&mut Game) = |game| game.need(B, true);
        let is_there: fn(&mut Game) = |game| game.home = Some(B);
        for (needs, is_last) in [(later, false), (waits, false), (is_there, true)] {
            needs(&mut game);
            for number in 1..=TRIES {
                assert!(game.frame().1.is_none());
                assert_eq!(game.cells.gave_up(game.home), None);
                assert!(game.loads().runs.contains_key(&B), "try {number}");
                game.finish(B, is_last && last_works && number == TRIES);
                let (told, entered) = game.frame();
                assert!(told.is_empty(), "{told:?}");
                assert!(!game.loads().runs.contains_key(&B), "the pause");
                if let Some(entered) = entered {
                    assert_eq!(entered.level.name(), name(B));
                }
                game.now += PAUSE - moment;
                game.frame();
                assert!(!game.loads().runs.contains_key(&B), "the pause");
                game.now += moment;
            }
            game.frame();
            assert!(!game.loads().runs.contains_key(&B), "no more tries");
        }
        let why = (!last_works).then_some("a broken file");
        assert_eq!(game.cells.gave_up(game.home), why);
        assert_eq!(game.here.name() == name(B), last_works);
    }
}

/// The loading screen comes up when a character waits too long at a portal, and
/// when it is in a cell that is not here. The picture of the cell before stays
/// until then.
#[test]
fn a_cell_that_is_late_gets_a_loading_screen() {
    let begun = Instant::now();
    let moment = Duration::from_millis(1);
    for crosses in [false, true] {
        let mut game = Game::playing(true, 3);
        game.need(B, !crosses);
        game.frame();
        assert_eq!(game.screen(begun), Screen::Same);
        if crosses {
            game.home = Some(B);
            assert!(game.frame().1.is_none());
            assert_eq!(game.screen(begun), Screen::Up(Awaited::Cell(B)));
        } else {
            assert_eq!(game.screen(begun + PATIENCE - moment), Screen::Same);
            assert_eq!(game.screen(begun + PATIENCE), Screen::Up(Awaited::Cell(B)));
        }
        assert!(game.cells.waits());
        let later = begun + 2 * PATIENCE;
        assert_eq!(game.screen(later), Screen::Same, "it is up already");

        game.finish(B, true);
        let entered = game.frame().1;
        if crosses {
            // Its entities were not there before.
            assert!(!entered.expect("the cell comes in").was_spawned);
        } else {
            assert!(entered.is_none());
            assert_eq!(game.screen(later), Screen::Same, "the client is not ready");
            game.is_ready(B);
        }
        assert_eq!(game.screen(later), Screen::Down);
        assert!(!game.cells.waits());
        assert_eq!(game.cells.counts().expect("cells").screens, 1);
    }
}

/// The cell that is shown stays on the screen while the client waits for a new
/// keyframe of it, however long that takes.
#[test]
fn the_shown_cell_needs_no_loading_screen() {
    let begun = Instant::now();
    let mut game = Game::playing(true, 3);
    game.need(A, true);
    for now in [begun, begun + 2 * PATIENCE] {
        assert!(game.frame().1.is_none());
        assert_eq!(game.screen(now), Screen::Same);
    }
}

/// Only so many scenes have entities at a time. The scene for which a character
/// waits comes first. One without room waits in memory, and the client still
/// hears that it can enter the cell.
#[test]
fn few_scenes_have_entities_at_the_same_time() {
    for (most, spawned) in [(1, vec![]), (2, vec![C]), (3, vec![B, C])] {
        let mut game = Game::playing(true, most);
        game.need(B, false);
        game.need(C, true);
        game.frame();
        for cell in [B, C] {
            game.finish(cell, true);
        }
        let mut told = game.frame().0;
        game.add_entities();
        told.extend(game.frame().0);
        told.sort_unstable();
        assert_eq!(told, ["level 1", "level 2", "scene 1", "scene 2"]);
        assert_eq!(game.residents(), 1 + spawned.len(), "at most {most}");
        assert_eq!(game.spawned(), spawned, "at most {most}");

        for (home, left) in [(C, A), (B, C)] {
            game.home = Some(home);
            let entered = game.frame().1.expect("the cell comes in");
            let was_spawned = spawned.contains(&home);
            assert_eq!(entered.was_spawned, was_spawned, "at most {most}");
            // The scene that was left stays when there can be two.
            assert_eq!(game.residents(), most);
            assert_eq!(game.spawned().contains(&left), most > 1 && left != A);
            // The host says that nobody waits for it any more.
            game.need(left, false);
        }
    }
}

/// A cell that nobody needs any more is not loaded, and its scene goes. When the
/// session goes on in the classic form, all of them go.
#[test]
fn a_cell_that_leaves_the_set_is_dropped() {
    for (is_loaded, ends) in [(false, false), (true, false), (false, true), (true, true)] {
        let mut game = Game::playing(true, 3);
        game.need(B, false);
        game.frame();
        if is_loaded {
            game.finish(B, true);
            game.frame();
            assert_eq!(game.residents(), 2);
        }
        if ends {
            game.cells.hear(&ClientEvent::Installing(request(C)));
            game.views.clear();
            game.home = None;
        } else {
            game.leave(B);
        }
        game.frame();
        game.frame();
        assert_eq!(game.loads().cancelled.len(), usize::from(!is_loaded));
        assert_eq!(game.residents(), 1, "loaded: {is_loaded}, ends: {ends}");
        assert_eq!(game.cells.is_idle(), ends);

        // It is loaded again when it is needed again.
        if !ends {
            game.need(B, false);
            game.frame();
            assert_eq!(game.loads().starts, 2);
        }
    }
}

/// The cell that the character left can leave the set at the same time. It is
/// not loaded once more.
#[test]
fn a_cell_that_was_shown_can_leave_at_once() {
    let mut game = Game::playing(true, 3);
    game.need(B, true);
    game.frame();
    game.finish(B, true);
    game.frame();
    game.add_entities();
    game.leave(A);
    game.home = Some(B);
    assert!(game.frame().1.is_some());
    game.frame();
    assert_eq!((game.loads().starts, game.residents()), (1, 1));

    // It is a new cell when it is named again.
    game.need(A, false);
    game.frame();
    game.finish(A, true);
    assert_eq!(game.frame().0, ["level 0"]);
}

/// The client hears why a cell cannot be loaded, once.
#[test]
fn the_client_hears_why_a_cell_cannot_be_loaded() {
    let broken = |game: &mut Game| {
        game.need(B, true);
        game.frame();
        game.finish(B, false);
    };
    let no_module = |game: &mut Game| {
        game.need(B, true);
        game.cells.hear(&ClientEvent::NeedCell {
            cell: B,
            place: CellPlace::Record("a ship".into()),
            urgent: true,
        });
    };
    let no_loader = |game: &mut Game| {
        game.cells = NetCells::new(None, true, 3);
        game.need(A, true);
        game.need(B, true);
    };
    type Case = (fn(&mut Game), &'static str);
    let cases: [Case; 3] = [
        (broken, "a broken file"),
        (no_module, CANNOT_LOAD),
        (no_loader, "this run plans no modules"),
    ];
    for (change, why) in cases {
        let mut game = Game::playing(true, 3);
        change(&mut game);
        let told = game.frame().0;
        let expected = format!("no level 1: {why}");
        assert!(told.contains(&expected), "{told:?}");
        assert!(game.frame().0.is_empty());
        let starts = game.loads().starts;
        game.frame();
        assert_eq!(game.loads().starts, starts, "it is not tried again");
    }
}

/// The run shows the cell whose module is the level on its screen, even when the
/// character is already behind the portal. When no cell has that module, the
/// cell with the character is loaded.
#[test]
fn the_first_cell_is_the_one_that_the_run_shows() {
    let mut quick = Game::new(true, 3);
    quick.need(B, true);
    quick.home = Some(B);
    let (told, entered) = quick.frame();
    assert_eq!(told, ["level 0", "scene 0"]);
    assert!(entered.is_none(), "B is not loaded");
    assert!(quick.loads().runs.keys().eq([&B]));

    // A client that joined its host again has to hear everything again. The
    // host names the same cells, or another module for one of them.
    let welcome = ClientEvent::Welcome(Welcome {
        seat: Seat(1),
        seats: 2,
        hz: 125,
        every: 2,
        tick: 500,
        epoch: 0,
        token: 9,
        stances: false,
        collision: 0,
        allow_client_mods: true,
        ja_assets: false,
        host_target: net::wire::PeerTarget::default(),
    });
    for other_module in [false, true] {
        let mut game = Game::playing(true, 3);
        game.cells.hear(&welcome);
        game.cells.hear(&ClientEvent::NeedCell {
            cell: A,
            place: place(if other_module { C } else { A }),
            urgent: true,
        });
        let told = game.frame().0;
        if other_module {
            assert!(told.is_empty(), "{told:?}");
            assert!(game.loads().runs.keys().eq([&A]));
            assert_eq!(game.screen(Instant::now()), Screen::Up(Awaited::Cell(A)));
        } else {
            assert_eq!(told, ["level 0", "scene 0"]);
            assert!(game.loads().runs.is_empty());
        }
    }
}

/// The loading screen's picture is there as soon as the module's load began.
#[test]
fn a_screen_of_a_module_is_kept() {
    let mut game = Game::playing(true, 3);
    game.need(B, true);
    let screen = LoadingScreen {
        title: Some("a hint".into()),
        ..LoadingScreen::default()
    };
    game.loads().next.screens.push((B, screen));
    game.frame();
    let loading = game.cells.loading(B, 4);
    assert_eq!(loading.title.as_deref(), Some("a hint"));
    assert_eq!((loading.module.as_str(), loading.images), ("module1", 5));
}

/// A cell in open space gets the level of the area that its ship left, with nothing in it. The
/// game loads that area for it only when it has never had it. The host says where the cell is in
/// the galaxy, and the sky is made for that place.
#[test]
fn a_cell_in_space_is_like_the_area_that_the_ship_left() {
    let in_space = |like: Option<CellId>| ClientEvent::NeedCell {
        cell: B,
        place: CellPlace::Space {
            like: like.map(|cell| Box::new(place(cell))),
        },
        urgent: true,
    };
    let at = InGalaxy {
        spot: None,
        rot: DetQuat::IDENTITY,
        galaxy_ms: 1_000,
    };
    for (like, is_known) in [(A, true), (C, false)] {
        let mut game = Game::playing(false, 3);
        game.need(B, true);
        game.cells.hear(&in_space(Some(like)));
        game.cells.hear(&ClientEvent::InCell {
            cell: B,
            event: Box::new(ClientEvent::Place(at)),
        });
        assert!(game.frame().0.is_empty());
        assert_eq!(game.loads().space, Some((B, is_known, Some(at))));

        let space = LoadedModule {
            level: level(like).as_open_space(),
            digest: [0; 32],
            scene: None,
            resolver: None,
            made: Vec::new(),
        };
        game.loads().next.done.push((B, Ok(space)));
        let views: Vec<CellView> = game.views.values().copied().collect();
        let here = (&game.here, game.now);
        let (told, _) = (game.cells).follow(&views, Some(A), here, None);
        assert!(
            told.iter()
                .any(|told| matches!(told, Told::Level(B, Ok(level)) if level.is_open_space()))
        );

        // The character goes there, and the game knows where it is.
        let (_, entered) = (game.cells).follow(&views, Some(B), here, None);
        assert!(entered.expect("the cell comes in").level.is_open_space());
        assert_eq!(game.cells.in_galaxy(), Some(at));
    }

    // Space that is like nothing has no files, and cannot be shown.
    let mut game = Game::playing(false, 3);
    game.need(B, true);
    game.cells.hear(&in_space(None));
    let told = game.frame().0;
    assert!(
        told.contains(&format!("no level 1: {CANNOT_LOAD}")),
        "{told:?}"
    );
}

/// A ship takes a player in one of its areas to another server. The first server has the character
/// no more, and the client names open space until the next one has it. The game stays in the area
/// meanwhile, but not for ever.
#[test]
fn a_player_in_an_area_of_a_ship_stays_there_during_a_change_of_server() {
    let mut game = Game::playing(false, 3);
    game.need(B, true);
    let start = game.now;
    let cells = &mut game.cells;
    assert_eq!(cells.goes_to(Some(B), false, start), None);
    assert_eq!(cells.goes_to(Some(B), false, start + PATIENCE / 2), None);
    // The next server has the character in the same area.
    assert_eq!(cells.goes_to(Some(A), true, start + PATIENCE), Some(A));
    // The wait begins again, and it has an end.
    let later = start + PATIENCE * 2;
    assert_eq!(cells.goes_to(Some(B), false, later), None);
    assert_eq!(cells.goes_to(Some(B), false, later + PATIENCE), Some(B));
    // A character who walks into another cell does not wait.
    assert_eq!(cells.goes_to(Some(B), true, later), Some(B));
}

/// The game showed open space last, and the character is in an area now. The game loads that area
/// and does not take the level of open space for it.
#[test]
fn an_area_never_gets_the_level_of_open_space() {
    let mut game = Game::playing(false, 3);
    game.need(B, true);
    let in_space = |like: CellId| ClientEvent::NeedCell {
        cell: B,
        place: CellPlace::Space {
            like: Some(Box::new(place(like))),
        },
        urgent: true,
    };
    game.cells.hear(&in_space(A));
    game.frame();
    let level = level(A).as_open_space();
    let space = LoadedModule {
        level: level.clone(),
        digest: [0; 32],
        scene: None,
        resolver: None,
        made: Vec::new(),
    };
    game.loads().next.done.push((B, Ok(space)));
    let views: Vec<CellView> = game.views.values().copied().collect();
    let (_, entered) = (game.cells).follow(&views, Some(B), (&level, game.now), None);
    assert!(entered.expect("open space comes in").level.is_open_space());

    // The space of the next server is like another area, so the game shows no known cell.
    game.cells.hear(&in_space(C));
    game.need(C, true);
    let views: Vec<CellView> = game.views.values().copied().collect();
    let (told, entered) = (game.cells).follow(&views, Some(C), (&level, game.now), None);
    assert!(!told.iter().any(|told| matches!(told, Told::Level(C, _))));
    assert!(entered.is_none());
}

/// The area of a server without game files is a port. The game gets only its name and makes the
/// port by itself, and also the open space above it. Another area that is only a name cannot be
/// shown.
#[test]
fn a_port_of_a_server_is_made_from_its_name() {
    let port = || CellPlace::Record("port0123456789ab".into());
    let above = CellPlace::Space {
        like: Some(Box::new(port())),
    };
    for place in [port(), above] {
        let mut game = Game::playing(false, 3);
        game.need(B, true);
        game.cells.hear(&ClientEvent::NeedCell {
            cell: B,
            place,
            urgent: true,
        });
        assert!(game.frame().0.is_empty());
        let asked = Some((B, "port0123456789ab".to_string()));
        assert_eq!(game.loads().port, asked);
    }

    let mut game = Game::playing(false, 3);
    game.need(B, true);
    game.cells.hear(&ClientEvent::NeedCell {
        cell: B,
        place: CellPlace::Record("somewhere".into()),
        urgent: true,
    });
    let told = game.frame().0;
    assert!(
        told.contains(&format!("no level 1: {CANNOT_LOAD}")),
        "{told:?}"
    );
    assert_eq!(game.loads().port, None);
}
