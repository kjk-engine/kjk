//! The agent bridge: a state file the catalogue keeps up to date, a command
//! file it reads, and a log of every change with its source (docs/UI-LOOP.md,
//! "Working with the catalogue"). An agent uses them on a catalogue that is
//! open in a window without touching the window.

use std::io::{Read, Seek, Write};
use std::path::{Path, PathBuf};
use std::time::Instant;
use ui::catalogue::why;

use serde_json::{Value, json};

/// How often the command file is looked at, in seconds.
const POLL: f32 = 0.1;

pub struct Bridge {
    /// This catalogue's entry among the pointers, removed when it exits.
    pointer: PathBuf,
    pub state: PathBuf,
    pub commands: PathBuf,
    pub log: PathBuf,
    started: Instant,
    /// How far into the command file the catalogue has read.
    offset: u64,
    /// How many commands it has read.
    pub read: u64,
    waited: f32,
    /// What the last command did, as the state file says it.
    pub last: Value,
    /// Lines written to the log so far.
    logged: u64,
}

impl Bridge {
    /// The three files in `folder`, empty, and a pointer to them in
    /// `pointers`, a file named for this process. A pointer of a process
    /// that is gone is removed, as a crash leaves it.
    pub fn open(folder: &Path, pointers: &Path) -> Result<Bridge, String> {
        std::fs::create_dir_all(folder).map_err(|error| why(folder, error))?;
        let folder = std::fs::canonicalize(folder).map_err(|error| why(folder, error))?;
        let pointer = pointers.join(format!("{}.json", std::process::id()));
        let bridge = Bridge {
            pointer,
            state: folder.join("state.json"),
            commands: folder.join("commands.txt"),
            log: folder.join("log.jsonl"),
            started: Instant::now(),
            offset: 0,
            read: 0,
            waited: 0.0,
            last: Value::Null,
            logged: 0,
        };
        for path in [&bridge.commands, &bridge.log] {
            std::fs::write(path, "").map_err(|error| why(path, error))?;
        }
        let paths = json!({
            "state": bridge.state,
            "commands": bridge.commands,
            "log": bridge.log,
            "pid": std::process::id(),
        });
        std::fs::create_dir_all(pointers).map_err(|error| why(pointers, error))?;
        forget_dead(pointers);
        std::fs::write(&bridge.pointer, paths.to_string() + "\n")
            .map_err(|error| why(&bridge.pointer, error))?;
        Ok(bridge)
    }

    /// One line of the log: the change, where it came from and its details.
    pub fn log(&mut self, source: &str, change: &str, detail: Value) {
        let line = json!({
            "n": self.logged,
            "seconds": (self.started.elapsed().as_secs_f64() * 100.0).round() / 100.0,
            "source": source,
            "change": change,
            "detail": detail,
        });
        self.logged += 1;
        let written = std::fs::OpenOptions::new()
            .append(true)
            .open(&self.log)
            .and_then(|mut file| writeln!(file, "{line}"));
        if let Err(error) = written {
            bevy::log::warn!(target: "catalogue", "{}: {error}", self.log.display());
        }
    }

    /// The command lines written since the last look, at most every
    /// `POLL` seconds. A last line without its newline is left for the next
    /// look, and a file that became shorter is read from its start.
    pub fn new_commands(&mut self, dt: f32) -> Vec<String> {
        self.waited += dt;
        if self.waited < POLL {
            return Vec::new();
        }
        self.waited = 0.0;
        let Ok(mut file) = std::fs::File::open(&self.commands) else {
            return Vec::new();
        };
        let length = file.metadata().map_or(0, |meta| meta.len());
        if length < self.offset {
            self.offset = 0;
        }
        if length == self.offset || file.seek(std::io::SeekFrom::Start(self.offset)).is_err() {
            return Vec::new();
        }
        let mut text = Vec::new();
        if file.read_to_end(&mut text).is_err() {
            return Vec::new();
        }
        let whole = text
            .iter()
            .rposition(|byte| *byte == b'\n')
            .map_or(0, |at| at + 1);
        self.offset += whole as u64;
        let lines: Vec<String> = String::from_utf8_lossy(&text[..whole])
            .lines()
            .map(|line| line.trim().to_string())
            .filter(|line| !line.is_empty() && !line.starts_with('#'))
            .collect();
        self.read += lines.len() as u64;
        lines
    }

    /// `state` written whole, so that a reader never sees half of it.
    pub fn write_state(&self, state: &Value) {
        let text = serde_json::to_string_pretty(state).unwrap_or_else(|_| "{}".into()) + "\n";
        let temporary = self.state.with_extension("json.tmp");
        let written = std::fs::write(&temporary, text)
            .and_then(|()| std::fs::rename(&temporary, &self.state));
        if let Err(error) = written {
            bevy::log::warn!(target: "catalogue", "{}: {error}", self.state.display());
        }
    }
}

impl Drop for Bridge {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.pointer);
    }
}

/// The pointers in `pointers` whose process is not running any more, taken
/// away.
fn forget_dead(pointers: &Path) {
    use sysinfo::{Pid, ProcessesToUpdate, System};
    let Ok(entries) = std::fs::read_dir(pointers) else {
        return;
    };
    let mut system = System::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(pid) = (path.file_stem().and_then(|stem| stem.to_str()))
            .filter(|_| path.extension().is_some_and(|ext| ext == "json"))
            .and_then(|stem| stem.parse::<u32>().ok())
        else {
            continue;
        };
        let pid = Pid::from_u32(pid);
        system.refresh_processes(ProcessesToUpdate::Some(&[pid]), true);
        if system.process(pid).is_none() {
            let _ = std::fs::remove_file(&path);
        }
    }
}

/// The agent's command lines, numbered from the first the bridge read, and
/// which of them run this frame. The screens are drawn after the frame's
/// commands, so a `save` that comes after another command or a reload in
/// the same frame waits for the next frame, with the lines after it.
/// Otherwise its replay would be compared with the frame drawn before the
/// commands.
#[derive(Default)]
pub struct Queue {
    held: Vec<(u64, String)>,
    undrawn: bool,
}

impl Queue {
    /// The lines that run this frame: those held from the last frame, then
    /// `new`, the first of which is line `first`. `reloaded` says that a
    /// story was staged again this frame before the commands.
    pub fn due(&mut self, first: u64, new: Vec<String>, reloaded: bool) -> Vec<(u64, String)> {
        let mut lines = std::mem::take(&mut self.held)
            .into_iter()
            .chain((first..).zip(new));
        self.undrawn |= reloaded;
        let mut due = Vec::new();
        while let Some((n, line)) = lines.next() {
            if self.undrawn && line.split(' ').next() == Some("save") {
                self.held = std::iter::once((n, line)).chain(lines).collect();
                break;
            }
            self.undrawn = true;
            due.push((n, line));
        }
        due
    }

    /// The screens drawn after every line that ran.
    pub fn drawn(&mut self) {
        self.undrawn = false;
    }
}

/// The queue in frames of a model catalogue, where a step changes the
/// screens and a frame draws them after its commands. Every save must find
/// the screens drawn after every step before it, and every line must run
/// once, in the order it came.
#[cfg(feature = "probes")]
pub fn probes() -> sim::probe::Checks {
    let step = "step key Down";
    let frames = |arrivals: &[&[&str]], reloads: &[usize]| -> Result<String, String> {
        let mut queue = Queue::default();
        let (mut shown, mut drawn, mut read, mut ran) = (0, 0, 0, Vec::new());
        let mut frame = 0;
        while frame < arrivals.len() || !queue.held.is_empty() {
            let new: Vec<String> = (arrivals.get(frame).copied().unwrap_or(&[]))
                .iter()
                .map(|line| line.to_string())
                .collect();
            let first = read + 1;
            read += new.len() as u64;
            let reloaded = reloads.contains(&frame);
            shown += usize::from(reloaded);
            for (n, line) in queue.due(first, new, reloaded) {
                if line == "save" && drawn != shown {
                    return Err(format!(
                        "frame {frame}: the save of line {n} compares a frame drawn before {} change(s)",
                        shown - drawn
                    ));
                }
                shown += usize::from(line != "save");
                ran.push(n);
            }
            drawn = shown;
            queue.drawn();
            frame += 1;
            if frame > arrivals.len() + 2 {
                return Err(format!("lines still held after frame {frame}"));
            }
        }
        let order: Vec<u64> = (1..=read).collect();
        sim::probe::check(ran == order, format!("{frame} frames ran lines {ran:?}"))
    };
    vec![
        (
            "save_after_steps_in_one_frame_waits",
            frames(&[&[step, step, "save"]], &[]),
        ),
        (
            "save_waits_with_the_lines_after_it",
            frames(&[&[step, "save", step, "save"], &[step]], &[]),
        ),
        (
            "save_alone_in_a_frame_runs_at_once",
            frames(&[&[step, step], &["save"]], &[]),
        ),
        ("save_after_a_reload_waits", frames(&[&["save"]], &[0])),
    ]
}
