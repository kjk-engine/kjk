//! The pipe of a running kjk Studio.
//!
//! On macOS and Linux it is a Unix socket, and on Windows a named pipe. Only
//! the player's own account can open it, and nothing listens on the network.
//! Each link folder has one pipe, so a named Studio has a pipe of its own.
//!
//! The Studio that has the pipe keeps a lock on the file `studio.lock` in the
//! link folder. The system takes the lock back when that Studio ends or
//! crashes, so a socket file that stayed behind never stops the next Studio.

use std::fs::{File, OpenOptions, TryLockError};
use std::io;
use std::path::{Path, PathBuf};

#[cfg(unix)]
#[path = "pipe_unix.rs"]
mod system;
#[cfg(windows)]
#[path = "pipe_windows.rs"]
mod system;

pub use system::Stream;

/// The file in the link folder that the Studio with the pipe keeps locked.
const LOCK: &str = "studio.lock";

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
