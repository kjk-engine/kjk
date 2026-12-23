//! The folders in which kjk keeps the pictures of `kjk mod preview` and
//! `kjk mod try`, and in which the test games run. The player never has to
//! empty them, because kjk removes the oldest ones by itself.

use std::collections::BTreeSet;
use std::fs::{self, File, OpenOptions, TryLockError};
use std::io;
use std::ops::Deref;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::{Error, Paths, Result, fsio};

/// How many days kjk keeps the pictures of a run.
pub const KEPT_DAYS: u64 = 7;

/// How many bytes the pictures of all runs together may have. The newest run
/// of each mod stays also when they have more.
pub const KEPT_BYTES: u64 = 1 << 30;

/// The name of the kjk folder of the test games in [`Paths::trials`].
const HOME: &str = "home";

/// The name of the folder of the small pictures in [`Paths::trials`].
const COVERS: &str = "covers";

/// The small picture of the last preview or trial of the mod `id` in My
/// mods. The launcher shows it beside the mod.
pub fn cover(paths: &Paths, id: &str) -> PathBuf {
    paths.trials().join(COVERS).join(format!("{id}.jpg"))
}

/// The kjk folder of the test games. A test game has its settings, saves and
/// logs there, so that it changes nothing of the player's.
pub fn home(paths: &Paths) -> PathBuf {
    paths.trials().join(HOME)
}

/// The folder of one run of `kjk mod preview` or `kjk mod try`. kjk does not
/// remove it while this value lives.
pub struct RunFolder {
    path: PathBuf,
    _in_use: InUse,
}

impl Deref for RunFolder {
    type Target = Path;

    fn deref(&self) -> &Path {
        &self.path
    }
}

/// Marks the folder of a run as in use until the value is dropped or the
/// program ends. The first process of a run has such a mark, and so has the
/// test game, which can go on after the first process.
pub struct InUse {
    _file: File,
}

/// The file in the folder of a run with the mark of [`InUse`].
const MARK: &str = "in-use.lock";

/// Marks the folder `folder` of a run as in use.
pub fn in_use(folder: &Path) -> io::Result<InUse> {
    let file = open_mark(folder, true)?;
    file.lock_shared()?;
    Ok(InUse { _file: file })
}

fn open_mark(folder: &Path, create: bool) -> io::Result<File> {
    (OpenOptions::new()
        .create(create)
        .truncate(false)
        .write(true))
    .open(folder.join(MARK))
}

/// Whether a process has the mark of the folder `folder`.
fn is_in_use(folder: &Path) -> bool {
    open_mark(folder, false)
        .is_ok_and(|file| matches!(file.try_lock(), Err(TryLockError::WouldBlock)))
}

/// Makes an empty folder for the pictures of the mod `id`, and removes the
/// folders that kjk no longer keeps ([`kept`]).
pub fn new_folder(paths: &Paths, id: &str) -> Result<RunFolder> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let trials = paths.trials();
    // Two runs can begin at the same time. So the name has the process and a
    // counter too.
    let name = format!(
        "{}.{}.{}-{id}",
        fsio::now_micros(),
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    );
    let folder = trials.join(name);
    let failed = |error| Error::io(folder.display(), error);
    fs::create_dir_all(&trials).map_err(failed)?;
    fs::create_dir(&folder).map_err(failed)?;
    let path = fs::canonicalize(&folder).map_err(failed)?;
    let made = RunFolder {
        _in_use: in_use(&path).map_err(failed)?,
        path,
    };
    remove_old(&trials);
    Ok(made)
}

/// The folder of an earlier run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Earlier {
    pub path: PathBuf,
    /// The mod's ID.
    pub id: String,
    /// When the run began, in microseconds since the Unix epoch.
    pub began: u64,
    pub bytes: u64,
}

impl Earlier {
    /// The run in the folder `path`, whose name has the time and the mod's
    /// ID.
    fn at(path: PathBuf) -> Option<Earlier> {
        let name = path.file_name()?.to_str()?;
        let (run, id) = name.split_once('-')?;
        let began = run.split('.').next()?.parse().ok()?;
        Some(Earlier {
            id: id.to_string(),
            began,
            bytes: size_of(&path),
            path,
        })
    }
}

/// The bytes of all files in `folder`.
fn size_of(folder: &Path) -> u64 {
    (fs::read_dir(folder).into_iter().flatten().flatten())
        .map(|entry| match entry.metadata() {
            Ok(data) if data.is_dir() => size_of(&entry.path()),
            Ok(data) => data.len(),
            Err(_) => 0,
        })
        .sum()
}

/// Which of the runs `runs` kjk keeps at the time `now`, in microseconds since
/// the Unix epoch: the newest run of each mod, and the runs of the last
/// [`KEPT_DAYS`] days, the newest ones first, until all of them together have
/// [`KEPT_BYTES`].
pub fn kept(mut runs: Vec<Earlier>, now: u64) -> Vec<Earlier> {
    runs.sort_by(|a, b| (b.began, &b.path).cmp(&(a.began, &a.path)));
    let mut seen = BTreeSet::new();
    let newest: Vec<bool> = runs.iter().map(|run| seen.insert(run.id.clone())).collect();
    let sized = runs.iter().zip(&newest);
    let mut bytes: u64 = (sized.filter(|(_, newest)| **newest))
        .map(|(run, _)| run.bytes)
        .sum();
    let oldest = now.saturating_sub(KEPT_DAYS * 24 * 60 * 60 * 1_000_000);
    let mut room = true;
    let mut newest = newest.into_iter();
    runs.retain(|run| {
        if newest.next() == Some(true) {
            return true;
        }
        room &= run.began >= oldest && bytes + run.bytes <= KEPT_BYTES;
        if room {
            bytes += run.bytes;
        }
        room
    });
    runs
}

/// Removes the folders in `trials` that kjk does not keep and that no process
/// uses.
fn remove_old(trials: &Path) {
    let runs: Vec<Earlier> = (fs::read_dir(trials).into_iter().flatten().flatten())
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .filter_map(|entry| Earlier::at(entry.path()))
        .collect();
    let kept = kept(runs.clone(), fsio::now_micros());
    for old in runs.iter().filter(|run| !kept.contains(run)) {
        if !is_in_use(&old.path) {
            let _ = fs::remove_dir_all(&old.path);
        }
    }
}
