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
use sim::{CellId, Level, WorldConfig};
use vfs::resolver::Resolver;

use crate::drawn_floor::DrawnFloor;
use crate::host_cells::{LoadedCell, LoadsCells};
use crate::lifecycle::{Installer, LoadingScreen};
use crate::light_probes::SampleHeights;
use crate::net_join::planned;
use crate::play::{BodyScene, Wear, compose};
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
    /// `PreparedCellData::digest`.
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

    /// Nobody needs `cell` any more.
    fn cancel(&mut self, cell: CellId);

    fn poll(&mut self) -> Progress;
}

/// What a job tells its loader.
enum News {
    Screen(Box<LoadingScreen>),
    Loaded(Box<Result<LoadedModule, String>>),
}

struct Job {
    request: InstallRequest,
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
}

impl LoadsModules for ModuleLoader {
    /// A job that no worker has begun is started again when `priority` is higher
    /// now.
    fn start(&mut self, cell: CellId, request: &InstallRequest, priority: StreamPriority) {
        let runs = self
            .jobs
            .get(&cell)
            .is_some_and(|job| job.request == *request && (job.begun || job.priority <= priority));
        if runs {
            return;
        }
        let (sender, news) = channel();
        let (installer, body, asked) = (self.installer.clone(), self.body.clone(), request.clone());
        let target = PlanTarget {
            installer: installer.clone(),
            key: CellKey::module(installer.game, &request.module),
            want_scene: body.is_some(),
        };
        let work = move |cancel: &AtomicBool| {
            load(&installer, body.as_deref(), &asked, cancel, &sender);
        };
        let job = Job {
            request: request.clone(),
            priority,
            ticket: StreamLoader::global().run_ahead(target, priority, Box::new(work)),
            news: Mutex::new(news),
            begun: false,
        };
        self.jobs.insert(cell, job);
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
                    again.push((*cell, job.request.clone(), job.priority));
                }
            }
            false
        });
        for (cell, request, priority) in again {
            self.start(cell, &request, priority);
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
    let scene = render.scene.zip(body).map(|(scene, body)| {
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
    });
    Ok(LoadedModule {
        level: cell.plan.level,
        digest: cell.digest,
        scene,
        resolver: render.resolver,
        made: cell.plan.facts.made,
    })
}

/// Loads the cells of a host's game (`host_cells::GameCells`), which are all
/// modules.
pub struct HostLoader {
    modules: ModuleLoader,
    /// The module of each cell that the game knows, and what its world starts
    /// with.
    known: BTreeMap<CellId, (InstallRequest, WorldConfig)>,
}

impl HostLoader {
    pub fn new(
        installer: Arc<Installer>,
        known: BTreeMap<CellId, (InstallRequest, WorldConfig)>,
    ) -> HostLoader {
        HostLoader {
            modules: ModuleLoader::new(installer, None),
            known,
        }
    }
}

impl LoadsCells for HostLoader {
    fn begin(&mut self, cell: CellId, _: &CellKey) {
        let (request, _) = &self.known[&cell];
        self.modules.start(cell, request, StreamPriority::P1High);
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
