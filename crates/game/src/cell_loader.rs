//! Loads the modules of cells beside a running game, on the background workers
//! of the [`StreamLoader`]. A joined player's game loads the cells that its host
//! names (`net_cells`), and a host the cells that its players need
//! ([`HostLoader`]). The module that everybody waits for behind a loading
//! screen is loaded by `sim_host::Job` instead.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::sync::{Arc, Mutex, PoisonError};

use net::session::InstallRequest;
use sim::{CellId, InGalaxy, InternId, Level, WorldConfig};
use vfs::resolver::Resolver;

use crate::drawn_floor::DrawnFloor;
use crate::host_cells::{LoadedCell, LoadsCells};
use crate::lifecycle::{Installer, LoadingScreen};
use crate::light_probes::SampleHeights;
use crate::net_join::planned;
use crate::play::{BodyScene, Wear, compose};
use crate::server_ports;
use crate::stream_loader::{
    CellKey, FaultPhase, PlanTarget, PlanTicket, StreamLoader, StreamPriority, WarmOutcome,
    check_fault,
};
use crate::viewer::LoadedScene;

/// A module's scene with a body for each player.
#[derive(Default)]
pub struct DressedScene {
    pub scene: Box<LoadedScene>,
    /// Which models of the scene are the players' bodies, by seat.
    pub bodies: Vec<usize>,
    /// What the bodies wear (`play::Redressed::wears`).
    pub wears: Vec<Wear>,
}

/// A module that is loaded for a cell.
pub struct LoadedModule {
    pub level: Level,
    /// `PreparedCellData::digest`. Open space and a port have no files, and there it is zero.
    pub digest: [u8; 32],
    /// None in a run that draws nothing.
    pub scene: Option<DressedScene>,
    pub resolver: Option<Arc<Resolver>>,
    /// The templates of the creatures that play may make here (`made::Forecast`).
    pub made: Vec<String>,
}

/// What a loader did since it was asked last.
#[derive(Default)]
pub struct Progress {
    /// The loading screens of modules on which a worker began to work.
    pub screens: Vec<(CellId, LoadingScreen)>,
    /// The modules that are loaded, or why they could not be.
    pub done: Vec<(CellId, Result<LoadedModule, String>)>,
}

/// Loads modules for cells beside the frames. A cell has at most one job.
pub trait LoadsModules: Send + Sync {
    /// Loads the module of `request` for `cell`. Asking again for the same
    /// module changes at most the priority.
    fn start(&mut self, cell: CellId, request: &InstallRequest, priority: StreamPriority);

    /// Makes the scene of `space` for `cell`, and its level if that is not known. The cell is
    /// open space or the room inside of a ship.
    fn start_space(&mut self, cell: CellId, space: &SpaceRequest, priority: StreamPriority);

    /// Makes the port `name` of a server without game files for `cell` (`server_ports`).
    fn start_port(&mut self, cell: CellId, name: &str, priority: StreamPriority);

    /// Nobody needs `cell` any more.
    fn cancel(&mut self, cell: CellId);

    fn poll(&mut self) -> Progress;
}

/// A cell of open space to load, or the room inside of a ship that flies there.
#[derive(Clone)]
pub struct SpaceRequest {
    pub level: SpaceLevel,
    /// The record of the ship, when the cell is its room.
    pub inside: Option<InternId>,
    /// Where the cell is in the galaxy, if the host has told it.
    pub at: Option<InGalaxy>,
}

/// Where the level of open space comes from.
#[derive(Clone)]
pub enum SpaceLevel {
    /// It is known.
    Known(Box<Level>),
    /// It is this module's level with nothing in it (`Level::as_open_space`).
    Like(InstallRequest),
    /// It is that of a port with nothing in it.
    LikePort(String),
}

/// What a job loads.
#[derive(Clone)]
enum Wanted {
    Module(InstallRequest),
    Space(SpaceRequest),
    Port(String),
}

/// What a job tells its loader.
enum News {
    Screen(Box<LoadingScreen>),
    Loaded(Box<Result<LoadedModule, String>>),
}

struct Job {
    wanted: Wanted,
    priority: StreamPriority,
    ticket: PlanTicket,
    news: Mutex<Receiver<News>>,
    /// The module's loading screen is here, so a worker works on the job.
    begun: bool,
}

/// Loads modules on the workers of the [`StreamLoader`].
pub struct ModuleLoader {
    installer: Arc<Installer>,
    /// The bodies of the players. None in a run that draws nothing. Its jobs
    /// load neither scenes nor loading screens.
    body: Option<Arc<BodyScene>>,
    jobs: BTreeMap<CellId, Job>,
}

impl ModuleLoader {
    pub fn new(installer: Arc<Installer>, body: Option<Arc<BodyScene>>) -> ModuleLoader {
        ModuleLoader {
            installer,
            body,
            jobs: BTreeMap::new(),
        }
    }

    /// Whether the job of `cell` goes on, because it is the same as the one that is asked for.
    fn runs(&self, cell: CellId, priority: StreamPriority, is_same: impl Fn(&Job) -> bool) -> bool {
        let goes_on = |job: &Job| is_same(job) && (job.begun || job.priority <= priority);
        self.jobs.get(&cell).is_some_and(goes_on)
    }

    fn begin(&mut self, cell: CellId, wanted: Wanted, priority: StreamPriority) {
        let (sender, news) = channel();
        let (installer, body, asked) = (self.installer.clone(), self.body.clone(), wanted.clone());
        // The workers only take modules. The name of a job for open space is that of no module.
        let name = match &wanted {
            Wanted::Module(request) => request.module.clone(),
            Wanted::Space(_) => space_name(cell),
            Wanted::Port(name) => name.clone(),
        };
        let target = PlanTarget {
            installer: installer.clone(),
            key: CellKey::module(installer.game, &name),
            want_scene: body.is_some(),
        };
        let work = move |cancel: &AtomicBool| {
            let body = body.as_deref();
            let loaded = match &asked {
                Wanted::Module(asked) => return load(&installer, body, asked, cancel, &sender),
                Wanted::Space(asked) => prepare_space(&installer, body, &space_name(cell), asked),
                Wanted::Port(name) => prepare_port(&installer, body, name),
            };
            if !cancel.load(Ordering::Acquire) {
                let _ = sender.send(News::Loaded(Box::new(loaded)));
            }
        };
        let job = Job {
            wanted,
            priority,
            ticket: StreamLoader::global().run_ahead(target, priority, Box::new(work)),
            news: Mutex::new(news),
            begun: false,
        };
        self.jobs.insert(cell, job);
    }
}

impl LoadsModules for ModuleLoader {
    /// A job that no worker has begun is started again when `priority` is higher
    /// now.
    fn start(&mut self, cell: CellId, request: &InstallRequest, priority: StreamPriority) {
        let is_same = |job: &Job| matches!(&job.wanted, Wanted::Module(had) if had == request);
        if !self.runs(cell, priority, is_same) {
            self.begin(cell, Wanted::Module(request.clone()), priority);
        }
    }

    fn start_space(&mut self, cell: CellId, space: &SpaceRequest, priority: StreamPriority) {
        let is_same =
            |job: &Job| matches!(&job.wanted, Wanted::Space(had) if had.inside == space.inside);
        if !self.runs(cell, priority, is_same) {
            self.begin(cell, Wanted::Space(space.clone()), priority);
        }
    }

    fn start_port(&mut self, cell: CellId, name: &str, priority: StreamPriority) {
        let is_same = |job: &Job| matches!(&job.wanted, Wanted::Port(had) if had == name);
        if !self.runs(cell, priority, is_same) {
            self.begin(cell, Wanted::Port(name.to_string()), priority);
        }
    }

    fn cancel(&mut self, cell: CellId) {
        self.jobs.remove(&cell);
    }

    /// A job that something else cancelled, such as a foreground load, is
    /// started again.
    fn poll(&mut self) -> Progress {
        let mut progress = Progress::default();
        let mut again = Vec::new();
        self.jobs.retain(|cell, job| {
            loop {
                let news = job.news.get_mut().unwrap_or_else(PoisonError::into_inner);
                match news.try_recv() {
                    Ok(News::Screen(screen)) => {
                        job.begun = true;
                        progress.screens.push((*cell, *screen));
                    }
                    Ok(News::Loaded(loaded)) => {
                        progress.done.push((*cell, *loaded));
                        return false;
                    }
                    Err(TryRecvError::Empty) => return true,
                    Err(TryRecvError::Disconnected) => break,
                }
            }
            // The job ended without a module. The ticket soon says why.
            match job.ticket.try_recv() {
                None => return true,
                Some(WarmOutcome::Failed { error, .. }) => progress.done.push((*cell, Err(error))),
                Some(WarmOutcome::Cancelled { .. } | WarmOutcome::Ready { .. }) => {
                    again.push((*cell, job.wanted.clone(), job.priority));
                }
            }
            false
        });
        for (cell, wanted, priority) in again {
            self.begin(cell, wanted, priority);
        }
        progress
    }
}

/// Loads a module on a background worker.
fn load(
    installer: &Installer,
    body: Option<&BodyScene>,
    asked: &InstallRequest,
    cancel: &AtomicBool,
    news: &Sender<News>,
) {
    if body.is_some() {
        let screen = installer.loading_screen(&asked.module, None);
        let _ = news.send(News::Screen(Box::new(screen)));
    }
    if check_fault(FaultPhase::Plan, cancel) {
        return;
    }
    let loaded = prepare(installer, body, asked);
    // The error of a plan that was cancelled halfway is not the module's.
    if !cancel.load(Ordering::Acquire) {
        let _ = news.send(News::Loaded(Box::new(loaded)));
    }
}

fn prepare(
    installer: &Installer,
    body: Option<&BodyScene>,
    asked: &InstallRequest,
) -> Result<LoadedModule, String> {
    let prepared = installer.prepare(&planned(asked), body.is_some())?;
    // A client compares the level with the host's in a frame. The digests are
    // kept with the level, so they are computed here.
    prepared.plan.level.digests();
    let (cell, render) = prepared.split();
    let scene = (render.scene.zip(body)).map(|(scene, body)| dress(scene, body));
    Ok(LoadedModule {
        level: cell.plan.level,
        digest: cell.digest,
        scene,
        resolver: render.resolver,
        made: cell.plan.facts.made,
    })
}

/// Puts the players' bodies into a scene.
fn dress(scene: LoadedScene, body: &BodyScene) -> DressedScene {
    let dressed = body.dressed.lock().unwrap_or_else(PoisonError::into_inner);
    let wears = dressed.wears.clone();
    drop(dressed);
    let (mut scene, bodies) = compose(Some(scene), body, None);
    // The frame that shows the cell needs these.
    let floor = DrawnFloor::of(&scene);
    let heights = SampleHeights::of(&scene.models);
    scene.builds.insert(Arc::new(floor));
    scene.builds.insert(Arc::new(heights));
    DressedScene {
        scene: Box::new(scene),
        bodies,
        wears,
    }
}

/// The name of the scene of the cell `cell` in open space, or of the room inside of a ship. The box
/// of the stars has it too. The box is turned by its name (`SkyBodies`), so two cells never have the
/// same one.
fn space_name(cell: CellId) -> String {
    format!("space{}", cell.0)
}

/// Makes a cell of open space or the room inside of a ship.
fn prepare_space(
    installer: &Installer,
    body: Option<&BodyScene>,
    name: &str,
    asked: &SpaceRequest,
) -> Result<LoadedModule, String> {
    let level = match &asked.level {
        SpaceLevel::Known(level) => Level::clone(level),
        SpaceLevel::Like(request) => {
            let prepared = installer.prepare(&planned(request), false)?;
            prepared.plan.level.as_open_space()
        }
        SpaceLevel::LikePort(port) => server_ports::level(installer, port)?.as_open_space(),
    };
    let level = match asked.inside {
        Some(ship) => (level.inside_of(ship)).ok_or("this game has no room for the ship")?,
        None => level,
    };
    let at = asked.at.as_ref();
    let scene = || match asked.inside {
        Some(ship) => crate::ship_inside::scene(name, &level, ship, at),
        None => crate::space_view::scene(name, level.universe(), at),
    };
    let scene = body.map(|body| dress(scene(), body));
    Ok(without_files(installer, level, scene))
}

/// Makes the port `name`.
fn prepare_port(
    installer: &Installer,
    body: Option<&BodyScene>,
    name: &str,
) -> Result<LoadedModule, String> {
    let level = server_ports::level(installer, name)?;
    // The host tells the galaxy's time when the player is there (`port_sky`).
    let scene = body.map(|body| dress(server_ports::scene(&level, 0), body));
    Ok(without_files(installer, level, scene))
}

/// A cell that is not a module.
fn without_files(installer: &Installer, level: Level, scene: Option<DressedScene>) -> LoadedModule {
    level.digests();
    LoadedModule {
        level,
        digest: [0; 32],
        scene,
        resolver: installer.base_resolver().ok().cloned().map(Arc::new),
        made: Vec::new(),
    }
}

/// Loads the cells of a host's game (`host_cells::GameCells`), which are all
/// modules.
pub struct HostLoader {
    modules: ModuleLoader,
    /// The module of each cell that the game knows, and what its world starts
    /// with.
    known: BTreeMap<CellId, (InstallRequest, WorldConfig)>,
    /// The worlds of the modules that the game gets to know later start with this.
    config: WorldConfig,
}

impl HostLoader {
    pub fn new(
        installer: Arc<Installer>,
        known: BTreeMap<CellId, (InstallRequest, WorldConfig)>,
        config: WorldConfig,
    ) -> HostLoader {
        HostLoader {
            modules: ModuleLoader::new(installer, None),
            known,
            config,
        }
    }
}

impl LoadsCells for HostLoader {
    fn begin(&mut self, cell: CellId, _: &CellKey) {
        let (request, _) = &self.known[&cell];
        self.modules.start(cell, request, StreamPriority::P1High);
    }

    fn learn(&mut self, cell: CellId, request: &InstallRequest) {
        self.known.insert(cell, (request.clone(), self.config));
    }

    fn cancel(&mut self, cell: CellId) {
        self.modules.cancel(cell);
    }

    fn finished(&mut self) -> Vec<(CellId, Result<LoadedCell, String>)> {
        let loaded = |cell: CellId, loaded: LoadedModule| LoadedCell {
            level: loaded.level,
            config: self.known[&cell].1,
            digest: loaded.digest,
        };
        (self.modules.poll().done.into_iter())
            .map(|(cell, module)| (cell, module.map(|module| loaded(cell, module))))
            .collect()
    }
}
