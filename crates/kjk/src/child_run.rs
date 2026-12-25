//! Runs this program a second time for a test game or for pictures. The
//! second process has its own kjk folder and a time limit, so a mod that
//! crashes or hangs the game does not stop the first process.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};

/// The variable with the number of seconds after which a child process ends
/// itself.
const LIMIT_VAR: &str = "KJK_RUN_LIMIT";

/// How much longer than its parent the child waits before it ends itself. It
/// does so only when the parent is gone.
const GRACE: Duration = Duration::from_secs(10);

/// The time between two looks at a run.
const TICK: Duration = Duration::from_millis(100);

/// One run of this program.
pub struct ChildRun<'a> {
    pub args: Vec<OsString>,
    /// The working folder. The run's output goes to `log.txt` in it.
    pub folder: &'a Path,
    /// The kjk folder of the run, with its saves and logs.
    pub home: &'a Path,
    /// The file with the settings of the run. Without the file, the run has
    /// kjk's own settings.
    pub settings: PathBuf,
    /// How long the run may take, or `None` for a game that a person plays,
    /// which also has sound.
    pub limit: Option<Duration>,
}

/// When a run that goes on by itself counts as open.
pub struct Open<'a> {
    /// Whether the run has begun.
    pub ready: &'a dyn Fn() -> bool,
    /// How long the run may take to begin.
    pub within: Duration,
    /// How long the run must go on after that.
    pub more: Duration,
}

/// Stops `child`.
fn stop(child: &mut Child) {
    let _ = child.kill();
    let _ = child.wait();
}

/// How a run ended.
pub struct Ended {
    /// Everything that the run printed.
    pub log: String,
    /// The folder that the run made for its pictures and dumps.
    pub run_folder: Option<PathBuf>,
    /// Why the run did not end as it should.
    pub failure: Option<String>,
}

impl ChildRun<'_> {
    /// Runs this program and waits for its end, or stops it after the limit.
    /// It calls `waiting` several times a second in the meantime.
    pub fn wait(&self, waiting: &mut dyn FnMut()) -> Result<Ended, String> {
        let program = std::env::current_exe().map_err(|error| error.to_string())?;
        self.wait_for(&program, waiting)
    }

    /// Runs this program and leaves it open. The answer is `None` once
    /// `open.ready` says that the run has begun and it goes on for
    /// `open.more`. A run that ends before that is answered as
    /// [`ChildRun::wait`] does. A run that does not begin within
    /// `open.within` is stopped.
    pub fn leave_open(
        &self,
        waiting: &mut dyn FnMut(),
        open: &Open,
    ) -> Result<Option<Ended>, String> {
        let program = std::env::current_exe().map_err(|error| error.to_string())?;
        self.leave_open_for(&program, waiting, open)
    }

    /// The same as [`ChildRun::leave_open`] for the program `program`.
    pub fn leave_open_for(
        &self,
        program: &Path,
        waiting: &mut dyn FnMut(),
        open: &Open,
    ) -> Result<Option<Ended>, String> {
        let mut child = self.start(program)?;
        let started = Instant::now();
        let mut since = None;
        loop {
            if let Some(status) = child.try_wait().map_err(|error| error.to_string())? {
                return self.ended(Some(status), None).map(Some);
            }
            if since.is_none() && (open.ready)() {
                since = Some(Instant::now());
            }
            if since.is_none() && started.elapsed() > open.within {
                stop(&mut child);
                return self.ended(None, Some(open.within)).map(Some);
            }
            if since.is_some_and(|since| since.elapsed() > open.more) {
                // The system keeps an ended process until somebody asks how it
                // ended.
                std::thread::spawn(move || child.wait());
                return Ok(None);
            }
            waiting();
            std::thread::sleep(TICK);
        }
    }

    fn log(&self) -> PathBuf {
        self.folder.join("log.txt")
    }

    fn start(&self, program: &Path) -> Result<Child, String> {
        let said = |error: std::io::Error| error.to_string();
        std::fs::create_dir_all(self.home).map_err(said)?;
        let log = self.log();
        let out =
            std::fs::File::create(&log).map_err(|error| format!("{}: {error}", log.display()))?;
        let mut command = Command::new(program);
        command
            .args(&self.args)
            .current_dir(self.folder)
            .envs(kjk_game::install_vars())
            .env("KJK_HOME", self.home)
            .env("KJK_SETTINGS", &self.settings)
            .env("KJK_SAVES", self.home.join("saves"))
            .env("KJK_STORE", kjk_game::installs::mod_store().root())
            .stdin(Stdio::null())
            .stdout(out.try_clone().map_err(said)?)
            .stderr(out)
            .env(kjk_game::splash::NO_SPLASH, "1");
        if let Some(limit) = self.limit {
            command
                .env(LIMIT_VAR, limit.as_secs().to_string())
                .env(kjk_game::sound::MUTE, "1");
        }
        command.spawn().map_err(said)
    }

    /// The same as [`ChildRun::wait`] for the program `program`.
    pub fn wait_for(&self, program: &Path, waiting: &mut dyn FnMut()) -> Result<Ended, String> {
        let said = |error: std::io::Error| error.to_string();
        let mut child = self.start(program)?;
        let started = Instant::now();
        let (status, late) = loop {
            if let Some(status) = child.try_wait().map_err(said)? {
                break (Some(status), None);
            }
            if let Some(limit) = self.limit.filter(|limit| started.elapsed() > *limit) {
                stop(&mut child);
                break (None, Some(limit));
            }
            waiting();
            std::thread::sleep(TICK);
        };
        self.ended(status, late)
    }

    /// How a run ended, with the status `status` or because it took longer
    /// than `late`.
    fn ended(&self, status: Option<ExitStatus>, late: Option<Duration>) -> Result<Ended, String> {
        let bytes = std::fs::read(self.log()).map_err(|error| error.to_string())?;
        let log = String::from_utf8_lossy(&bytes).into_owned();
        let failure = match (status, late) {
            (_, Some(limit)) => Some(format!(
                "The game did not {} after {} seconds, so kjk stopped it.",
                if self.limit.is_some() { "end" } else { "begin" },
                limit.as_secs()
            )),
            (Some(status), _) if !status.success() => {
                Some(format!("The game ended with an error ({status})."))
            }
            _ => None,
        };
        Ok(Ended {
            run_folder: crate::run_folder::run_folder(&log).map(|folder| self.folder.join(folder)),
            log,
            failure,
        })
    }
}

/// In a child process, starts the clock that ends it when its parent is no
/// longer there to do that.
pub fn end_when_late() {
    let limit = std::env::var(LIMIT_VAR)
        .ok()
        .and_then(|text| text.parse().ok());
    if let Some(limit) = limit.map(Duration::from_secs) {
        std::thread::spawn(move || {
            std::thread::sleep(limit + GRACE);
            eprintln!("the run took too long");
            std::process::exit(124);
        });
    }
}
