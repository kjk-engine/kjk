//! The `kjk` runs the editor starts and waits for: a bake, an audit, a try
//! of a script or a conversation. Each runs on a thread of its own while
//! the editor keeps working. The editor keeps them here so that it stops
//! them when it closes (`stop_all`). A run left going would bake or step on
//! for a result that no editor is there to take.
//!
//! Play and walk mode are not kept here. They open a window of their own,
//! which the person closes.

use std::io::Read;
use std::process::{Child, Command, Output, Stdio};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use mod_manager::access;

/// The `--profile=...` argument passed to `kjk` child processes so they mount
/// the Studio project's temporary profile directly without modifying any game
/// install.
pub fn profile_arg(path: &std::path::Path) -> std::ffi::OsString {
    let mut arg = std::ffi::OsString::from("--profile=");
    arg.push(path);
    arg
}

/// The runs going now, plus a `stopped` latch set by `stop_all()` so concurrent
/// spawns cannot leak past shutdown or project switch (finding 49).
struct Running {
    stopped: bool,
    /// How many times `stop_all` ran. A run that started before a
    /// `stop_all` and its `reset_stopped` both ended is stopped too.
    stops: u64,
    children: Vec<Arc<Mutex<Child>>>,
}

static RUNNING: Mutex<Running> = Mutex::new(Running {
    stopped: false,
    stops: 0,
    children: Vec::new(),
});

/// How often a run is asked whether it has ended.
const EVERY: Duration = Duration::from_millis(50);

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Everything `pipe` gives until it closes, read on a thread of its own, so
/// a run that writes much to one pipe does not wait on the other.
fn read_all<R: Read + Send + 'static>(pipe: Option<R>) -> std::thread::JoinHandle<Vec<u8>> {
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        if let Some(mut pipe) = pipe {
            let _ = pipe.read_to_end(&mut bytes);
        }
        bytes
    })
}

/// Runs `command` to its end and gives what it wrote, as `Command::output`
/// does. Hides any console window on Windows (finding 43) and honors
/// `stop_all()` without spawning leaks (finding 49).
///
/// Studio reads the answer itself, also when an AI started Studio. So the
/// program must not take Studio for an AI, whose answers have another form.
pub fn output(mut command: Command) -> std::io::Result<Output> {
    for (name, _) in access::AI_TOOL_VARS {
        command.env_remove(name);
    }
    command.env("KJK_ACTOR", access::PROGRAMS[0]);
    let (stops, stopped) = {
        let running = lock(&RUNNING);
        (running.stops, running.stopped)
    };
    if stopped {
        return Err(std::io::Error::new(
            std::io::ErrorKind::Interrupted,
            "Studio is stopping child processes",
        ));
    }
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child = command.spawn()?;
    let stdout = read_all(child.stdout.take());
    let stderr = read_all(child.stderr.take());
    let child = Arc::new(Mutex::new(child));
    {
        let mut running = lock(&RUNNING);
        if running.stopped || running.stops != stops {
            drop(running);
            let mut guard = lock(&child);
            let _ = guard.kill();
            let _ = guard.wait();
            return Err(std::io::Error::new(
                std::io::ErrorKind::Interrupted,
                "Studio stopped child processes",
            ));
        }
        running.children.push(child.clone());
    }
    let status = loop {
        match lock(&child).try_wait() {
            Ok(Some(status)) => break Ok(status),
            Ok(None) => std::thread::sleep(EVERY),
            Err(error) => break Err(error),
        }
    };
    lock(&RUNNING)
        .children
        .retain(|kept| !Arc::ptr_eq(kept, &child));
    Ok(Output {
        status: status?,
        stdout: stdout.join().unwrap_or_else(|_| Vec::new()),
        stderr: stderr.join().unwrap_or_else(|_| Vec::new()),
    })
}

/// Starts `command` with its input and its outputs piped, and keeps it
/// with the runs that `stop_all` stops, for a child that stays open, such
/// as a bake that stays open for its area. Hides any console window on
/// Windows.
pub fn spawn_kept(mut command: Command) -> std::io::Result<Arc<Mutex<Child>>> {
    let (stops, stopped) = {
        let running = lock(&RUNNING);
        (running.stops, running.stopped)
    };
    if stopped {
        return Err(std::io::Error::new(
            std::io::ErrorKind::Interrupted,
            "Studio is stopping child processes",
        ));
    }
    command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let child = Arc::new(Mutex::new(command.spawn()?));
    // `stop_all` may have run while the child started. It is then stopped
    // here, as `output` does, so that no run outlives the switch or the
    // close that stopped the others.
    let mut running = lock(&RUNNING);
    if running.stopped || running.stops != stops {
        drop(running);
        let mut guard = lock(&child);
        let _ = guard.kill();
        let _ = guard.wait();
        return Err(std::io::Error::new(
            std::io::ErrorKind::Interrupted,
            "Studio stopped child processes",
        ));
    }
    running.children.push(child.clone());
    Ok(child)
}

/// Stops a child that `spawn_kept` started, and forgets it.
pub fn stop_kept(child: &Arc<Mutex<Child>>) {
    lock(&RUNNING)
        .children
        .retain(|kept| !Arc::ptr_eq(kept, child));
    let mut guard = lock(child);
    let _ = guard.kill();
    let _ = guard.wait();
}

/// Stops every run still going, waits for each killed child outside the
/// `RUNNING` lock, and latches `stopped` so concurrent threads cannot spawn
/// new children until `reset_stopped()` is called (finding 49).
pub fn stop_all() {
    let children = {
        let mut running = lock(&RUNNING);
        running.stopped = true;
        running.stops += 1;
        std::mem::take(&mut running.children)
    };
    for child in children {
        let mut guard = lock(&child);
        let _ = guard.kill();
        let _ = guard.wait();
    }
}

/// Clears the `stopped` latch after an in-process project/level switch.
pub fn reset_stopped() {
    lock(&RUNNING).stopped = false;
}
