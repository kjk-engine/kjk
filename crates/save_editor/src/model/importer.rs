//! The import window's model: what the window shows, and what each of the
//! player's choices does, with no window (`ui::import` draws it).
//!
//! The window lists the saves of the original games that the discovery
//! (`model::vanilla`) finds. The player picks one, or chooses a save's
//! folder or a `.zip` file. "Check" reads the whole save and translates it
//! with kjk's install of its game, and the window shows the import's
//! report. "Import" builds the kjk save, runs the import's four checks and
//! writes the save into kjk's saves folder. The discovery, the reading of a
//! chosen save, the check and the import each run on a thread of their own,
//! so the window keeps drawing while they work.
//!
//! The steps themselves are a `Steps`. The editor uses `Real`, which runs
//! the same steps as the command line (`model::import`). Tests use steps of
//! their own.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::sync::{Arc, Mutex};

use save_import::build;
use save_import::{Install, Refusal, Report};
use vfs::Game;

use super::import::{self, Checked, Translated};
use super::vanilla::{self, Found, Place, Surroundings};

/// What the window's steps do. Each runs on a thread of its own.
pub trait Steps: Send + Sync + 'static {
    /// What a check leaves for the import.
    type Ticket: Send + Sync + 'static;
    /// The places looked in, and the saves found in them.
    fn find(&self) -> Finding;
    /// The saves at a folder or a `.zip` the player chose.
    fn chosen(&self, path: &Path) -> Vec<Found>;
    /// The save at `path` read and translated.
    fn check(&self, path: &Path) -> Check<Self::Ticket>;
    /// The checked save built, checked and written into the kjk saves
    /// folder `root`, with `report` (the report as text) kept in kjk's logs.
    fn import(&self, ticket: &Self::Ticket, report: &str, root: &Path) -> Result<Written, Stop>;
}

/// The places the discovery looked in, and the saves it found.
#[derive(Debug, Clone, Default)]
pub struct Finding {
    pub places: Vec<Place>,
    pub saves: Vec<Found>,
}

/// Why the window cannot go on, and what the player can do about it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stop {
    pub why: String,
    pub advice: String,
}

/// What a check came to.
pub enum Check<T> {
    /// The check could not finish.
    Stopped(Stop),
    /// The import's report. The import may go on when there is a ticket,
    /// and is refused when there is none.
    Reported {
        report: Report,
        /// The name the new save will have.
        name: Option<String>,
        ticket: Option<T>,
    },
}

/// A save the import wrote.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Written {
    /// The new save's id in the saves folder `root`.
    pub id: String,
    pub name: String,
    pub root: PathBuf,
    /// What the restore could not bring back, and what the checks noted.
    pub notes: Vec<String>,
}

/// Where the window is, after the player's last choice.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Stage {
    /// No save is picked.
    Choosing,
    /// A folder or a `.zip` the player chose is being read.
    Reading,
    /// A save is picked, and its information is shown.
    Picked,
    /// The picked save is being read whole and translated.
    Checking,
    /// The check could not finish.
    Stopped(Stop),
    /// The report is shown, and the import is refused.
    Refused,
    /// The report is shown, and the save can be imported.
    Ready,
    /// The save is being built, checked and written.
    Importing,
    /// The save was written.
    Imported(Written),
    /// A check of the build failed, or the save could not be written.
    Failed(Stop),
}

/// The report the window shows: the typed report, and the same as text
/// for copying.
#[derive(Debug, Clone)]
pub struct Shown {
    pub report: Report,
    pub text: String,
    /// The name the new save will have.
    pub name: Option<String>,
}

/// A step running on its own thread.
enum Job<T> {
    Reading(Receiver<Vec<Found>>),
    Checking(Receiver<Check<T>>),
    Importing(Receiver<Result<Written, Stop>>),
}

/// The import window's state.
pub struct Importer<S: Steps> {
    steps: Arc<S>,
    /// The discovery, while it runs.
    looking: Option<Receiver<Finding>>,
    /// The places looked in.
    pub places: Vec<Place>,
    /// The saves listed: those the player chose first, then those found,
    /// the newest first.
    pub saves: Vec<Found>,
    /// The save picked, by its place in `saves`.
    pub picked: Option<usize>,
    pub stage: Stage,
    /// The report of the last check of the picked save.
    pub report: Option<Shown>,
    ticket: Option<Arc<S::Ticket>>,
    job: Option<Job<S::Ticket>>,
    /// A save written that the editor has not opened yet.
    written: Option<Written>,
}

/// The advice for a save that does not read or does not make sense.
pub const DAMAGED: &str =
    "The save may be damaged. Try another save, such as an earlier save of the same game.";

/// The advice when a check of the build fails.
pub const REPORT_IT: &str = "Nothing was written, and your original save is unchanged. Copy the report with the button below and post it in the bug reports on kjk's Discord, so kjk can learn to import this save.";

/// The advice when kjk's saves folder is not known.
pub const NO_SAVES_FOLDER: &str = "Close this window. Choose kjk's saves folder with \"Choose folder…\" above the editor's list of kjk saves. Then open this window again and import the save.";

/// What the player can do about `refusal`, when the refusal's own words do
/// not say it.
pub fn advice(refusal: &Refusal) -> Option<&'static str> {
    match refusal {
        Refusal::MissingModule { .. } | Refusal::UnreadModule { .. } => None,
        Refusal::WrongGame { .. } => {
            Some("Import the save again from this window, which opens the right game for it.")
        }
        Refusal::GameUnclear | Refusal::Broken { .. } | Refusal::NoPlayer | Refusal::NoModule => {
            Some(DAMAGED)
        }
    }
}

/// What a step's thread did, waited for when `block`: `None` while it
/// runs, its result once it has one, and `Some(None)` when it ended without
/// one, which only a panic does.
fn arrival<T>(receive: &Receiver<T>, block: bool) -> Option<Option<T>> {
    let got = if block {
        receive.recv().map_err(|_| TryRecvError::Disconnected)
    } else {
        receive.try_recv()
    };
    match got {
        Ok(value) => Some(Some(value)),
        Err(TryRecvError::Empty) => None,
        Err(TryRecvError::Disconnected) => Some(None),
    }
}

/// What the window says when a step's thread ended without a result.
pub fn fault() -> Stop {
    Stop {
        why: "The editor stopped working on this save because of a fault in the editor. Nothing was written, and your original save is unchanged.".into(),
        advice: "Post what you did in the bug reports on kjk's Discord, so the fault can be fixed. You can try another save meanwhile.".into(),
    }
}

/// `work` run on a thread of its own; its result arrives on the receiver.
fn spawn<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Receiver<T> {
    let (send, receive) = channel();
    std::thread::spawn(move || {
        let _ = send.send(work());
    });
    receive
}

impl<S: Steps> Importer<S> {
    /// The window as it opens: the discovery starts at once.
    pub fn new(steps: S) -> Importer<S> {
        let steps = Arc::new(steps);
        let finder = Arc::clone(&steps);
        Importer {
            looking: Some(spawn(move || finder.find())),
            steps,
            places: Vec::new(),
            saves: Vec::new(),
            picked: None,
            stage: Stage::Choosing,
            report: None,
            ticket: None,
            job: None,
            written: None,
        }
    }

    /// The window's steps.
    pub fn steps(&self) -> &S {
        &self.steps
    }

    /// Whether the discovery still runs.
    pub fn looking(&self) -> bool {
        self.looking.is_some()
    }

    /// What is being done, in words, while a step runs.
    pub fn busy(&self) -> Option<&'static str> {
        match self.stage {
            Stage::Reading => Some("Reading the save…"),
            Stage::Checking => {
                Some("Reading the whole save and comparing it with kjk's install of the game…")
            }
            Stage::Importing => {
                Some("Building the new save and checking it. This can take a minute…")
            }
            _ => None,
        }
    }

    /// The save picked, if any.
    pub fn picked(&self) -> Option<&Found> {
        self.saves.get(self.picked?)
    }

    /// Whether "Check" may be pressed: a save that reads is picked, and no
    /// step runs.
    pub fn can_check(&self) -> bool {
        self.busy().is_none() && self.picked().is_some_and(|found| found.summary.is_ok())
    }

    /// Whether "Import" may be pressed: the picked save was checked, and
    /// its import is not refused.
    pub fn can_import(&self) -> bool {
        self.stage == Stage::Ready
    }

    /// Whether the player may pick another save or choose one: no step
    /// runs.
    pub fn can_pick(&self) -> bool {
        self.busy().is_none()
    }

    /// Save `index` of the list picked. Its information is shown, and any
    /// report of another save is put away.
    pub fn pick(&mut self, index: usize) {
        if !self.can_pick() || index >= self.saves.len() {
            return;
        }
        self.picked = Some(index);
        self.stage = Stage::Picked;
        self.report = None;
        self.ticket = None;
    }

    /// The folder or `.zip` at `path`, which the player chose, read. Its
    /// saves go to the top of the list, and the first is picked.
    pub fn choose(&mut self, path: PathBuf) {
        if !self.can_pick() {
            return;
        }
        let steps = Arc::clone(&self.steps);
        self.job = Some(Job::Reading(spawn(move || steps.chosen(&path))));
        self.stage = Stage::Reading;
        self.report = None;
        self.ticket = None;
    }

    /// The picked save checked: read whole and translated.
    pub fn check(&mut self) {
        if !self.can_check() {
            return;
        }
        let Some(path) = self.picked().map(|found| found.path.clone()) else {
            return;
        };
        let steps = Arc::clone(&self.steps);
        self.job = Some(Job::Checking(spawn(move || steps.check(&path))));
        self.stage = Stage::Checking;
        self.report = None;
        self.ticket = None;
    }

    /// The checked save imported into the kjk saves folder `root`. Without
    /// one, the import stops and says how to choose it.
    pub fn import(&mut self, root: Option<&Path>) {
        if !self.can_import() {
            return;
        }
        let (Some(ticket), Some(shown)) = (self.ticket.clone(), self.report.as_ref()) else {
            return;
        };
        let Some(root) = root.map(Path::to_path_buf) else {
            self.stage = Stage::Failed(Stop {
                why: "kjk's saves folder is not known, so the save cannot be written.".into(),
                advice: NO_SAVES_FOLDER.into(),
            });
            return;
        };
        let (steps, text) = (Arc::clone(&self.steps), shown.text.clone());
        self.job = Some(Job::Importing(spawn(move || {
            steps.import(&ticket, &text, &root)
        })));
        self.stage = Stage::Importing;
    }

    /// The steps that finished since the last frame, taken in; whether any
    /// did.
    pub fn poll(&mut self) -> bool {
        self.take_in(false)
    }

    /// Every step that runs, waited for and taken in: for tests, and for
    /// pictures of the window.
    pub fn wait(&mut self) {
        self.take_in(true);
    }

    /// The steps that finished taken in, waiting for them when `block`;
    /// whether any finished. A step whose thread ended without a result
    /// failed with a fault of the editor.
    fn take_in(&mut self, block: bool) -> bool {
        let mut arrived = false;
        if let Some(finding) = self
            .looking
            .as_ref()
            .and_then(|looking| arrival(looking, block))
        {
            self.found(finding.unwrap_or_else(Finding::default));
            arrived = true;
        }
        let finished = match &self.job {
            Some(Job::Reading(receive)) => arrival(receive, block).map(|got| got.map(Done::Read)),
            Some(Job::Checking(receive)) => {
                arrival(receive, block).map(|got| got.map(Done::Checked))
            }
            Some(Job::Importing(receive)) => {
                arrival(receive, block).map(|got| got.map(Done::Imported))
            }
            None => None,
        };
        if let Some(done) = finished {
            self.job = None;
            match done {
                Some(done) => self.done(done),
                None => self.stage = Stage::Failed(fault()),
            }
            arrived = true;
        }
        arrived
    }

    /// The save the import wrote, taken once, so the editor can open it.
    pub fn take_written(&mut self) -> Option<Written> {
        self.written.take()
    }

    /// The discovery's finding taken in. The saves the player chose stay at
    /// the top, and the picked save stays picked.
    fn found(&mut self, finding: Finding) {
        self.looking = None;
        self.places = finding.places;
        let picked = self.picked().map(|found| found.path.clone());
        for save in finding.saves {
            if !self.saves.iter().any(|known| known.path == save.path) {
                self.saves.push(save);
            }
        }
        self.picked =
            picked.and_then(|path| self.saves.iter().position(|found| found.path == path));
    }

    fn done(&mut self, done: Done<S::Ticket>) {
        match done {
            Done::Read(chosen) => {
                let count = chosen.len();
                self.saves
                    .retain(|known| !chosen.iter().any(|save| save.path == known.path));
                self.saves.splice(0..0, chosen);
                self.picked = (count > 0).then_some(0);
                self.stage = if count > 0 {
                    Stage::Picked
                } else {
                    Stage::Choosing
                };
            }
            Done::Checked(Check::Stopped(stop)) => self.stage = Stage::Stopped(stop),
            Done::Checked(Check::Reported {
                report,
                name,
                ticket,
            }) => {
                self.stage = match ticket {
                    Some(_) => Stage::Ready,
                    None => Stage::Refused,
                };
                self.ticket = ticket.map(Arc::new);
                self.report = Some(Shown {
                    text: report.to_string(),
                    report,
                    name,
                });
            }
            Done::Imported(Ok(written)) => {
                self.ticket = None;
                self.written = Some(written.clone());
                self.stage = Stage::Imported(written);
            }
            Done::Imported(Err(stop)) => self.stage = Stage::Failed(stop),
        }
    }
}

/// A step's result.
enum Done<T> {
    Read(Vec<Found>),
    Checked(Check<T>),
    Imported(Result<Written, Stop>),
}

/// The steps the editor runs: the discovery on this computer, and the
/// import as the command line runs it.
pub struct Real {
    /// The installs of the games kjk knows. The player can choose another
    /// install while the window is open.
    discovery: Mutex<Arc<vfs::Discovery>>,
    around: Surroundings,
    logs: Option<PathBuf>,
    /// kjk's installs of the games, opened once each, because opening one
    /// reads every template of the game.
    installs: Mutex<BTreeMap<&'static str, Arc<Install>>>,
}

/// The value behind `lock`, also after a thread panicked while holding it.
fn locked<T>(lock: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    lock.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// A copy of `discovery`, which has no `Clone` of its own.
fn copied(discovery: &vfs::Discovery) -> Arc<vfs::Discovery> {
    Arc::new(vfs::Discovery {
        installs: discovery.installs.clone(),
        refusals: discovery.refusals.clone(),
    })
}

impl Real {
    /// The steps on this computer, with the installs `discovery` found,
    /// keeping the reports in kjk's `logs` folder.
    pub fn new(discovery: &vfs::Discovery) -> Real {
        Real::with(discovery, Surroundings::here(discovery), import::logs())
    }

    /// The steps with the installs `discovery` found, looking for saves
    /// with `around` and keeping the reports in `logs`.
    pub fn with(discovery: &vfs::Discovery, around: Surroundings, logs: Option<PathBuf>) -> Real {
        Real {
            discovery: Mutex::new(copied(discovery)),
            around,
            logs,
            installs: Mutex::new(BTreeMap::new()),
        }
    }

    /// The installs in `discovery` used from the next check on, after the
    /// player chose an install in the editor. A check that runs keeps the
    /// installs it started with.
    pub fn use_discovery(&self, discovery: &vfs::Discovery) {
        *locked(&self.discovery) = copied(discovery);
        locked(&self.installs).clear();
    }

    /// The installs of the games kjk knows now.
    fn discovery(&self) -> Arc<vfs::Discovery> {
        Arc::clone(&locked(&self.discovery))
    }

    /// kjk's install of `game`, opened the first time it is asked for. The
    /// opening runs without the lock, so choosing an install meanwhile does
    /// not wait for it. An install opened from installs the player has
    /// since replaced is used once and not kept.
    fn install(&self, game: Game) -> Result<Arc<Install>, String> {
        if let Some(install) = locked(&self.installs).get(game.key()) {
            return Ok(Arc::clone(install));
        }
        let discovery = self.discovery();
        let install = Arc::new(Install::open(&discovery, game)?);
        let mut installs = locked(&self.installs);
        if Arc::ptr_eq(&discovery, &self.discovery()) {
            installs.insert(game.key(), Arc::clone(&install));
        }
        Ok(install)
    }
}

/// A game's name for the player.
fn game_name(game: Game) -> &'static str {
    save_import::report::game_name(game.key())
}

impl Steps for Real {
    type Ticket = Translated;

    fn find(&self) -> Finding {
        let places = vanilla::places(&self.around);
        Finding {
            saves: vanilla::find(&places),
            places,
        }
    }

    fn chosen(&self, path: &Path) -> Vec<Found> {
        vanilla::chosen(path)
    }

    fn check(&self, path: &Path) -> Check<Translated> {
        match import::check(path, |game| self.install(game)) {
            Checked::Unread(why) => Check::Stopped(Stop {
                why: format!("The save could not be read. Its file {why}."),
                advice: DAMAGED.into(),
            }),
            Checked::NoInstall { game, why } => Check::Stopped(Stop {
                why: match self.discovery().get(game) {
                    None => format!(
                        "This is a {name} save, and kjk has not found {name} on this computer. kjk needs the game's own files to import a save of it.",
                        name = game_name(game)
                    ),
                    Some(_) => format!(
                        "This is a {name} save, and kjk's install of {name} could not be read ({why}).",
                        name = game_name(game)
                    ),
                },
                advice: format!(
                    "Choose the folder {} is installed in with \"Choose install…\" at the top of the editor, then check the save again.",
                    game_name(game)
                ),
            }),
            Checked::Refused(report) => Check::Reported {
                report,
                name: None,
                ticket: None,
            },
            Checked::Translated(translated) => {
                let report = translated.translation.report.clone();
                let name = Some(translated.translation.header.name.clone());
                Check::Reported {
                    ticket: report.refusal.is_none().then_some(*translated),
                    report,
                    name,
                }
            }
        }
    }

    fn import(&self, ticket: &Translated, report: &str, root: &Path) -> Result<Written, Stop> {
        let built = import::build(ticket, &self.discovery()).map_err(|failure| Stop {
            why: failure.to_string(),
            advice: REPORT_IT.into(),
        })?;
        let text = format!("{report}\n{}", built.text());
        let id = build::write(&built, root, self.logs.as_deref(), &text).map_err(|why| Stop {
            why: format!("The save could not be written. {why}"),
            advice: "Check that kjk's saves folder can be written to and that the disk has free space, then import again.".into(),
        })?;
        Ok(Written {
            id,
            name: built.meta.name.clone(),
            root: root.to_path_buf(),
            notes: built.lost.iter().chain(&built.notes).cloned().collect(),
        })
    }
}
