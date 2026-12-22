//! Runs this program a second time for a test game or for pictures. The
//! second process has its own kjk folder and a time limit, so a mod that
//! crashes or hangs the game does not stop the first process.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// The variable with the number of seconds after which a child process ends
/// itself.
const LIMIT_VAR: &str = "KJK_RUN_LIMIT";

/// How much longer than its parent the child waits before it ends itself. It
/// does so only when the parent is gone.
const GRACE: Duration = Duration::from_secs(10);

/// One run of this program.
pub struct ChildRun<'a> {
    pub args: Vec<OsString>,
    /// The working folder. The run's output goes to `log.txt` in it.
    pub folder: &'a Path,
    /// The kjk folder of the run, with its settings, saves and logs.
    pub home: &'a Path,
    pub limit: Duration,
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

    /// The same as [`ChildRun::wait`] for the program `program`.
    pub fn wait_for(&self, program: &Path, waiting: &mut dyn FnMut()) -> Result<Ended, String> {
        let said = |error: std::io::Error| error.to_string();
        std::fs::create_dir_all(self.home).map_err(said)?;
        let log = self.folder.join("log.txt");
        let out =
            std::fs::File::create(&log).map_err(|error| format!("{}: {error}", log.display()))?;
        let mut child = Command::new(program)
            .args(&self.args)
            .current_dir(self.folder)
            .env("KJK_HOME", self.home)
            .env("KJK_SETTINGS", self.home.join("settings.json"))
            .env("KJK_SAVES", self.home.join("saves"))
            .env("KJK_STORE", kjk_game::installs::mod_store().root())
            .env(LIMIT_VAR, self.limit.as_secs().to_string())
            .stdin(Stdio::null())
            .stdout(out.try_clone().map_err(said)?)
            .stderr(out)
            .spawn()
            .map_err(said)?;
        let started = Instant::now();
        let status = loop {
            if let Some(status) = child.try_wait().map_err(said)? {
                break Some(status);
            }
            if started.elapsed() > self.limit {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
            waiting();
            std::thread::sleep(Duration::from_millis(100));
        };
        let bytes = std::fs::read(&log).map_err(said)?;
        let log = String::from_utf8_lossy(&bytes).into_owned();
        let failure = match status {
            None => Some(format!(
                "The game did not end after {} seconds, so kjk stopped it.",
                self.limit.as_secs()
            )),
            Some(status) if status.success() => None,
            Some(status) => Some(format!("The game ended with an error ({status}).")),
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
