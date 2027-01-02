//! The journal: a file with one line for everything that happened in a universe. Somebody who runs
//! the server can look up in it who did what.
//!
//! The simulation never waits for the disk. The journal hands the lines of a tick to a thread, and
//! the thread writes them.

use std::fmt::Write as _;
use std::fs::{File, OpenOptions};
use std::io::{Read as _, Seek as _, SeekFrom, Write as _};
use std::path::Path;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread::JoinHandle;

use kjk_server::{Landed, Program, Running};

/// The line before the first event after each start of the server. After a crash the universe goes on from its last
/// save, so the ticks since then come a second time. The later lines are the right ones.
const STARTED: &str = "started";

/// Writes down everything that happens in one universe.
pub struct Journal {
    lines: Option<Sender<String>>,
    thread: Option<JoinHandle<()>>,
}

impl Journal {
    /// Opens the journal of the universe `nth` in `folder`, or makes a new one.
    pub fn open(folder: &Path, nth: u16) -> Result<Self, String> {
        std::fs::create_dir_all(folder)
            .map_err(|why| format!("the folder {}: {why}", folder.display()))?;
        let path = folder.join(format!("journal-{nth}.txt"));
        let named = |why: std::io::Error| format!("the journal {}: {why}", path.display());
        let file = (OpenOptions::new().create(true).read(true).append(true)).open(&path);
        let file = file.map_err(named)?;
        let (lines, written) = channel();
        let thread = std::thread::Builder::new()
            .name("journal".to_string())
            .spawn(move || writes(file, &written))
            .map_err(named)?;
        Ok(Self {
            lines: Some(lines),
            thread: Some(thread),
        })
    }
}

/// Whether the last line has no end, because the server crashed while it was written.
fn is_cut_off(file: &mut File) -> std::io::Result<bool> {
    if file.metadata()?.len() == 0 {
        return Ok(false);
    }
    let mut last = [0];
    file.seek(SeekFrom::End(-1))?;
    file.read_exact(&mut last)?;
    Ok(last != *b"\n")
}

/// Another process can have the universe while this one waits for it, and that one writes into the
/// same file. So nothing is written before the first events come.
fn writes(mut file: File, lines: &Receiver<String>) {
    let mut has_begun = false;
    for lines in lines {
        let begun = match has_begun {
            true => Ok(()),
            false => begins(&mut file),
        };
        match begun.and_then(|()| file.write_all(lines.as_bytes())) {
            Ok(()) => has_begun = true,
            Err(why) => eprintln!("the journal was not written: {why}"),
        }
    }
}

fn begins(file: &mut File) -> std::io::Result<()> {
    let end = if is_cut_off(file)? { "\n" } else { "" };
    file.write_all(format!("{end}{STARTED}\n").as_bytes())
}

impl Journal {
    /// Each event is a line with its tick, its cell, its topic, who it is about and its facts, with
    /// a tab between two of them. Characters and vehicles have their permanent numbers, which
    /// nobody else ever gets.
    fn note(&self, landed: &[Landed]) {
        let mut lines = String::new();
        for event in landed.iter().flat_map(|tick| &tick.events) {
            let who = event.permanent_ids().into_iter().flatten();
            let who: Vec<String> = who.map(|id| id.0.to_string()).collect();
            let facts = String::from_utf8_lossy(&event.payload);
            let facts = facts.replace(char::is_control, " ");
            // Writing into a text cannot fail.
            let _ = writeln!(
                lines,
                "{}\t{}\t{}\t{}\t{facts}",
                event.tick,
                event.cell.0,
                event.topic,
                who.join(" "),
            );
        }
        if let Some(journal) = self.lines.as_ref().filter(|_| !lines.is_empty()) {
            // The thread only ends when it panics, and then nothing is written any more.
            let _ = journal.send(lines);
        }
    }
}

impl Program for Journal {
    fn after(&mut self, landed: &[Landed], _: &mut Running<'_>) {
        self.note(landed);
    }

    fn end(&mut self, landed: &[Landed]) {
        self.note(landed);
    }
}

/// The last lines are written before the program ends.
impl Drop for Journal {
    fn drop(&mut self) {
        self.lines = None;
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
