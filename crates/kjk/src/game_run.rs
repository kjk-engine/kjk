//! One run of the game as a child process, for the commands that start the
//! game to look at it (`bench`, `graphics_check`): both of its pipes read
//! so a full one never stalls it, stopped after a time limit, and its run
//! folder found from the line it prints.

use std::path::PathBuf;
use std::process::{Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};

/// What a finished run left.
pub struct Ran {
    /// The run's own folder (`kjk-artifacts/runs/…`): its log, dumps and
    /// pictures.
    pub folder: PathBuf,
    /// How it ended, or `None` when the time limit stopped it.
    pub status: Option<ExitStatus>,
}

/// `command` run until it ends or `limit` passes.
pub fn run(mut command: Command, limit: Duration) -> Result<Ran, String> {
    let mut child = command
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| error.to_string())?;
    let started = Instant::now();
    let mut stdout = child.stdout.take().ok_or("no stdout")?;
    let mut stderr = child.stderr.take().ok_or("no stderr")?;
    let out = std::thread::spawn(move || {
        let mut text = String::new();
        let _ = std::io::Read::read_to_string(&mut stdout, &mut text);
        text
    });
    let err = std::thread::spawn(move || {
        let mut text = String::new();
        let _ = std::io::Read::read_to_string(&mut stderr, &mut text);
        text
    });
    let status = loop {
        if let Some(status) = child.try_wait().map_err(|error| error.to_string())? {
            break Some(status);
        }
        if started.elapsed() > limit {
            let _ = child.kill();
            let _ = child.wait();
            break None;
        }
        std::thread::sleep(Duration::from_millis(250));
    };
    let text = out.join().unwrap_or(String::new()) + &err.join().unwrap_or(String::new());
    let folder = crate::run_folder::run_folder(&text)
        .ok_or_else(|| format!("named no run folder (exit {status:?})"))?;
    Ok(Ran { folder, status })
}
