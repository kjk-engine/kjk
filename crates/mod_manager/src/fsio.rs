//! Atomic writes and the advisory lock (plan section 5.5).

use std::ffi::OsStr;
use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{self, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use serde::Serialize;
use serde::de::DeserializeOwned;

static TEMP_SEQ: AtomicU64 = AtomicU64::new(0);

/// How many times a rename or a delete is tried. Windows refuses both while
/// another program has the file open, so kjk waits a little and tries again.
const TRIES: u32 = if cfg!(windows) { 8 } else { 1 };

/// How old a temporary file is when nobody writes it any more.
const LEFT_AFTER: Duration = Duration::from_secs(60);

/// Runs `step` until it works, at most [`TRIES`] times, with a short wait
/// between tries.
fn retried(mut step: impl FnMut() -> io::Result<()>) -> io::Result<()> {
    let mut tries = 0;
    loop {
        match step() {
            Ok(()) => return Ok(()),
            Err(_) if tries + 1 < TRIES => {
                tries += 1;
                std::thread::sleep(Duration::from_millis(25 * u64::from(tries)));
            }
            Err(error) => return Err(error),
        }
    }
}

/// Renames `from` to `to`. On Windows the rename is tried again while
/// another program has either path open.
pub fn rename(from: &Path, to: &Path) -> io::Result<()> {
    retried(|| fs::rename(from, to))
}

/// Deletes the file `path`. A file that does not exist counts as deleted.
/// On Windows the delete is tried again while another program has the file
/// open.
pub fn remove_file(path: &Path) -> io::Result<()> {
    retried(|| match fs::remove_file(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        other => other,
    })
}

/// A name that no other temporary file or folder of this program has: the
/// process ID, a counter and the time in nanoseconds, after `prefix`.
pub fn unique_name(prefix: &str) -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_nanos());
    format!(
        "{prefix}{}-{}-{nanos}",
        std::process::id(),
        TEMP_SEQ.fetch_add(1, Ordering::Relaxed)
    )
}

/// Writes `bytes` to `path` through a temporary file in the same folder and
/// a rename. A reader sees the old file or the new file, never part of one.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let dir = path
        .parent()
        .filter(|dir| !dir.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    fs::create_dir_all(dir)?;
    let name = path
        .file_name()
        .map_or("file".into(), |name| name.to_string_lossy());
    let temp = dir.join(format!(".{}.tmp", unique_name(&format!("{name}."))));
    let written = File::create(&temp).and_then(|mut file| {
        file.write_all(bytes)?;
        file.sync_all()
    });
    let renamed = written.and_then(|()| rename(&temp, path));
    if renamed.is_err() {
        let _ = fs::remove_file(&temp);
    }
    renamed
}

/// Writes `bytes` to the new file `path`, and fails with `AlreadyExists` when
/// there is a file, a folder or a link with that name. It first makes an
/// empty file, which reserves the name, and then writes it with
/// [`write_atomic`].
pub fn write_new(path: &Path, bytes: &[u8]) -> io::Result<()> {
    OpenOptions::new().write(true).create_new(true).open(path)?;
    let written = write_atomic(path, bytes);
    if written.is_err() {
        let _ = fs::remove_file(path);
    }
    written
}

/// A folder for files that kjk writes later. kjk follows the links in the
/// folder's path once, when it makes this value. After that it refuses a link
/// in the place of a folder, and it replaces a link in the place of a file. So
/// a link that somebody makes in the meantime does not lead a file to another
/// place.
#[derive(Clone, Debug)]
pub struct WriteFolder(PathBuf);

impl WriteFolder {
    /// The folder `path`, which can be a new one.
    pub fn at(path: &Path) -> io::Result<WriteFolder> {
        let found = agent_guard::resolved(path).map_err(io::Error::other)?;
        Ok(WriteFolder(found))
    }

    /// The folder without links in its path.
    pub fn path(&self) -> &Path {
        &self.0
    }

    /// Makes the folder and every folder above it that is not there.
    pub fn make(&self) -> io::Result<()> {
        make_folders(&self.0)
    }

    /// Writes `bytes` to the file `file` in the folder, which can name folders
    /// in it, with [`write_atomic`].
    pub fn write(&self, file: impl AsRef<Path>, bytes: &[u8]) -> io::Result<()> {
        let file = file.as_ref();
        let inside = |part| matches!(part, Component::Normal(_));
        if file.as_os_str().is_empty() || !file.components().all(inside) {
            let why = format!("{} is not the name of a file in the folder", file.display());
            return Err(io::Error::new(io::ErrorKind::InvalidInput, why));
        }
        let whole = self.0.join(file);
        make_folders(whole.parent().unwrap_or(&self.0))?;
        write_atomic(&whole, bytes)
    }

    /// Deletes the temporary files of [`write_atomic`] for the file `file` in
    /// the folder that a stopped program left there. A file that is younger
    /// than [`LEFT_AFTER`] can belong to a program that still writes it.
    pub fn remove_left(&self, file: &OsStr) {
        let start = format!(".{}.", file.to_string_lossy());
        let left = |entry: &fs::DirEntry| {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            let number = name
                .strip_prefix(&start)
                .and_then(|name| name.strip_suffix(".tmp"));
            let ours =
                number.is_some_and(|number| number.chars().all(|c| c.is_ascii_digit() || c == '-'));
            let age = || entry.metadata().ok()?.modified().ok()?.elapsed().ok();
            ours && age().is_some_and(|age| age > LEFT_AFTER)
        };
        for entry in fs::read_dir(&self.0).into_iter().flatten().flatten() {
            if left(&entry) {
                let _ = remove_file(&entry.path());
            }
        }
    }
}

/// Makes `folder` and the folders above it that are not there. A link in the
/// place of one of them is an error.
fn make_folders(folder: &Path) -> io::Result<()> {
    let mut all: Vec<&Path> = folder.ancestors().collect();
    all.reverse();
    for one in all {
        let wrong = |what: &str| io::Error::other(format!("{} is {what}", one.display()));
        match one.symlink_metadata() {
            Ok(found) if found.is_symlink() => return Err(wrong("a symbolic link")),
            Ok(found) if !found.is_dir() => return Err(wrong("not a folder")),
            Ok(_) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => match fs::create_dir(one) {
                // Another program made the folder in the meantime.
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                made => made?,
            },
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

/// Writes `value` as pretty JSON with [`write_atomic`].
pub fn write_json(path: &Path, value: &impl Serialize) -> io::Result<()> {
    let mut text = serde_json::to_string_pretty(value).map_err(io::Error::other)?;
    text.push('\n');
    write_atomic(path, text.as_bytes())
}

/// The JSON value in `path`, or `None` when the file does not exist.
pub fn read_json<T: DeserializeOwned>(path: &Path) -> io::Result<Option<T>> {
    match fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .map(Some)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

/// The operating system's advisory lock on a file, held until the value is
/// dropped. The system lets go of it when the process ends, so a crash never
/// leaves the lock taken.
pub struct Lock {
    file: File,
}

fn open_lock_file(path: &Path) -> io::Result<File> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path)
}

impl Lock {
    /// Takes the lock on `path`, waiting while another process has it.
    pub fn acquire(path: &Path) -> io::Result<Lock> {
        let file = open_lock_file(path)?;
        file.lock()?;
        Ok(Lock { file })
    }

    /// Takes the lock on `path` when it becomes free within `wait`. The
    /// answer is `None` when another process still has it after that.
    pub fn acquire_within(path: &Path, wait: Duration) -> io::Result<Option<Lock>> {
        let file = open_lock_file(path)?;
        let started = Instant::now();
        loop {
            match file.try_lock() {
                Ok(()) => return Ok(Some(Lock { file })),
                Err(TryLockError::WouldBlock) if started.elapsed() < wait => {
                    std::thread::sleep(Duration::from_millis(10));
                }
                Err(TryLockError::WouldBlock) => return Ok(None),
                Err(TryLockError::Error(error)) => return Err(error),
            }
        }
    }
}

impl Drop for Lock {
    fn drop(&mut self) {
        let _ = self.file.unlock();
    }
}

fn since_epoch() -> std::time::Duration {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or(Duration::ZERO)
}

/// Seconds since the Unix epoch.
pub fn now() -> u64 {
    since_epoch().as_secs()
}

/// Microseconds since the Unix epoch.
pub fn now_micros() -> u64 {
    u64::try_from(since_epoch().as_micros()).unwrap_or(u64::MAX)
}
