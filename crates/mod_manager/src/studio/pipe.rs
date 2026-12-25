//! The pipe of a running kjk Studio.
//!
//! On macOS and Linux it is a Unix socket, and on Windows a named pipe. Only
//! the player's own account can open it, and nothing listens on the network.
//! Each link folder has one pipe, so a named Studio has a pipe of its own.
//!
//! The Studio that has the pipe keeps a lock on the file `studio.lock` in the
//! link folder. The system takes the lock back when that Studio ends or
//! crashes, so a socket file that stayed behind never stops the next Studio.
//!
//! No end of the pipe waits for ever for the other one. A read of a [`Stream`]
//! waits for [`SLICE`] at most, and a write for [`WRITE`]. A [`Reader`] reads
//! until its own limit.

use std::fs::{File, OpenOptions, TryLockError};
use std::io::{self, ErrorKind, Read};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

#[cfg(unix)]
#[path = "pipe_unix.rs"]
mod system;
#[cfg(windows)]
#[path = "pipe_windows.rs"]
mod system;

pub use system::Stream;

/// The file in the link folder that the Studio with the pipe keeps locked.
const LOCK: &str = "studio.lock";

/// How long one read of a [`Stream`] waits. Then it ends with the error
/// `TimedOut`, and the reader looks whether it still has to wait.
const SLICE: Duration = Duration::from_millis(250);

/// How long one write waits for a program that does not read.
const WRITE: Duration = Duration::from_secs(10);

/// Why this Studio has no pipe.
#[derive(Debug)]
pub enum NoPipe {
    /// Another Studio uses the link folder.
    Taken,
    Failed(String),
}

/// The pipe's end in kjk Studio.
pub struct Listener {
    pipe: system::Listener,
    _lock: File,
}

impl Listener {
    /// Opens the pipe of the link folder `folder`, and makes the folder first.
    pub fn open(folder: &Path) -> Result<Listener, NoPipe> {
        let failed = |why: io::Error| NoPipe::Failed(why.to_string());
        std::fs::create_dir_all(folder).map_err(failed)?;
        let lock = (OpenOptions::new().create(true).truncate(false).write(true))
            .open(folder.join(LOCK))
            .map_err(failed)?;
        match lock.try_lock() {
            Ok(()) => {}
            Err(TryLockError::WouldBlock) => return Err(NoPipe::Taken),
            Err(TryLockError::Error(why)) => return Err(failed(why)),
        }
        Ok(Listener {
            pipe: system::Listener::open(folder).map_err(failed)?,
            _lock: lock,
        })
    }

    /// Where the pipe is, for `live.json`.
    pub fn place(&self) -> &Path {
        self.pipe.place()
    }

    /// Waits for the next program that opens the pipe.
    pub fn accept(&self) -> io::Result<Stream> {
        self.pipe.accept()
    }
}

/// Reads from the pipe until a limit, or until this end of the pipe closes.
pub struct Reader {
    stream: Stream,
    /// When the wait for the other end is over. Without it, the other end may
    /// be quiet for as long as it likes.
    pub until: Option<Instant>,
    closing: Arc<AtomicBool>,
}

impl Reader {
    /// A reader of `stream` that also ends when `closing` becomes true.
    pub fn new(stream: Stream, closing: Arc<AtomicBool>) -> Reader {
        Reader {
            stream,
            until: None,
            closing,
        }
    }
}

impl Read for Reader {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        loop {
            match self.stream.read(buffer) {
                // Unix says `WouldBlock` for a read that waited long enough.
                Err(why) if [ErrorKind::TimedOut, ErrorKind::WouldBlock].contains(&why.kind()) => {}
                read => return read,
            }
            if self.closing.load(Ordering::Relaxed) {
                return Err(ErrorKind::ConnectionAborted.into());
            }
            if self.until.is_some_and(|until| Instant::now() >= until) {
                return Err(ErrorKind::TimedOut.into());
            }
        }
    }
}

/// Opens the pipe of the Studio that uses the link folder `folder`. `named`
/// is the place that Studio wrote into `live.json`.
pub fn connect(folder: &Path, named: Option<&Path>) -> io::Result<Stream> {
    system::connect(folder, named)
}

/// A short name for the link folder `folder` that no other folder has.
fn short_name(folder: &Path) -> String {
    let whole: PathBuf = std::fs::canonicalize(folder).unwrap_or_else(|_| folder.to_path_buf());
    let whole = whole.to_string_lossy();
    // Windows takes a path in capitals and in small letters for the same.
    let whole = if cfg!(windows) {
        whole.to_lowercase()
    } else {
        whole.into_owned()
    };
    blake3::hash(whole.as_bytes()).to_hex()[..16].to_string()
}
