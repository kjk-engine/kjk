//! Live mod-folder asset watcher for `kjk-studio`.
//!
//! Watches only enabled loose mod folders (`--mod`, `--profile`, or the active
//! Studio project's mod folder) recursively — never the read-only game
//! install. Uses a two-snapshot stability check (two identical `(path, size,
//! mtime)` scans 60 ms apart) plus a 250 ms polling fallback so multi-file
//! bursts (`.mdx` + `.mdl`, `kjk mdl pack`, Blender exports) never trigger
//! torn reads.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, UNIX_EPOCH};

use bevy::prelude::*;
use notify::{Event, RecommendedWatcher, RecursiveMode, Watcher};

/// Two consecutive snapshots must match after at least this quiet window
/// before a reload fires.
const STABILITY_WINDOW: Duration = Duration::from_millis(60);

/// Periodic fallback poll interval in case OS filesystem events drop.
const FALLBACK_POLL: Duration = Duration::from_millis(250);

/// File identity used for stability & diff checks: `(byte_len, mtime_nanos)`.
type FileStamp = (u64, u128);

/// A settled batch of filesystem changes detected in watched mod folders.
#[derive(Debug, Clone)]
pub(crate) struct WatchChange {
    /// Files whose size or modification timestamp changed.
    pub(crate) modified: Vec<PathBuf>,
    /// Newly created files.
    pub(crate) added: Vec<PathBuf>,
    /// Deleted files.
    pub(crate) removed: Vec<PathBuf>,
}

impl WatchChange {
    /// Every path touched (modified, added, or removed), suitable for
    /// `kjk_game::viewer::forget`.
    pub(crate) fn all_paths(&self) -> Vec<PathBuf> {
        let mut out =
            Vec::with_capacity(self.modified.len() + self.added.len() + self.removed.len());
        out.extend(self.modified.iter().cloned());
        out.extend(self.added.iter().cloned());
        out.extend(self.removed.iter().cloned());
        out
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.modified.is_empty() && self.added.is_empty() && self.removed.is_empty()
    }

    /// True when any `.2da` or `.tlk` table was touched, requiring
    /// `Resolver::remount_mod_folders(..., restack_tables = true)`.
    pub(crate) fn touches_tables(&self) -> bool {
        self.all_paths().iter().any(|p| {
            p.extension().and_then(|e| e.to_str()).is_some_and(|ext| {
                ext.eq_ignore_ascii_case("2da") || ext.eq_ignore_ascii_case("tlk")
            })
        })
    }

    /// True when ONLY existing `.tpc`/`.tga` image files were modified (no
    /// added/removed files, no `.mdl`/`.mdx`/`.txi`/`.2da`/`.toml`), eligible
    /// for Tier-1 ultra-fast in-place GPU texture pixel swap.
    pub(crate) fn is_in_place_texture_edit(&self) -> bool {
        self.added.is_empty()
            && self.removed.is_empty()
            && !self.modified.is_empty()
            && self.modified.iter().all(|p| {
                p.extension().and_then(|e| e.to_str()).is_some_and(|ext| {
                    ext.eq_ignore_ascii_case("tpc") || ext.eq_ignore_ascii_case("tga")
                })
            })
    }

    /// True when ONLY `models/*.toml` (eyelid/speech config) and `models/*.kjkface`
    /// (face file) files were touched, eligible for instant sidecar reload without
    /// rebuilding meshes.
    pub(crate) fn is_model_toml_only(&self) -> bool {
        let paths = self.all_paths();
        !paths.is_empty() && paths.iter().all(|p| is_model_toml(p))
    }
}

fn is_model_toml(path: &Path) -> bool {
    let is_toml = path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("toml") || ext.eq_ignore_ascii_case("kjkface"));
    if !is_toml {
        return false;
    }
    path.parent()
        .and_then(|p| p.file_name())
        .and_then(|n| n.to_str())
        .is_some_and(|dir| dir.eq_ignore_ascii_case("models"))
}

/// Returns `true` when `path` should be ignored by the asset watcher (editor
/// metadata, VCS folders, atomic temp files, Blender saves).
pub(crate) fn should_ignore_path(path: &Path) -> bool {
    for component in path.components() {
        let Some(name) = component.as_os_str().to_str() else {
            continue;
        };
        if name.eq_ignore_ascii_case(".git") || name.eq_ignore_ascii_case(".kjk-studio") {
            return true;
        }
    }
    let Some(file_name) = path.file_name().and_then(|n| n.to_str()) else {
        return true;
    };
    let lower = file_name.to_ascii_lowercase();
    if lower.starts_with('~')
        || lower == ".ds_store"
        || lower == "thumbs.db"
        || lower.ends_with(".tmp")
        || lower.contains(".tmp.")
        || lower.ends_with(".part")
        || lower.ends_with(".bak")
        || lower.ends_with(".new")
        || lower.ends_with(".swp")
        || lower.ends_with(".swo")
        || lower.ends_with(".blend")
        || lower.contains(".blend")
    {
        return true;
    }
    false
}

/// Live asset watcher resource stored in Studio's Bevy world.
#[derive(Resource)]
pub(crate) struct AssetWatcher {
    folders: Vec<PathBuf>,
    _watcher: Option<RecommendedWatcher>,
    dirty: Arc<AtomicBool>,
    baseline: BTreeMap<PathBuf, FileStamp>,
    pending: Option<(Instant, BTreeMap<PathBuf, FileStamp>)>,
    last_poll: Instant,
    pub(crate) enabled: bool,
}

impl AssetWatcher {
    /// Starts watching `folders` recursively. If OS watching fails, falls back
    /// cleanly to 250 ms polling without failing startup.
    pub(crate) fn start(folders: Vec<PathBuf>, enabled: bool) -> Self {
        let dirty = Arc::new(AtomicBool::new(false));
        let watcher = if enabled && !folders.is_empty() {
            let flag = Arc::clone(&dirty);
            match notify::recommended_watcher(move |event: notify::Result<Event>| {
                let touched = match event {
                    Err(_) => true,
                    Ok(ev) => {
                        !ev.kind.is_access()
                            && (ev.paths.is_empty()
                                || ev.paths.iter().any(|p| !should_ignore_path(p)))
                    }
                };
                if touched {
                    flag.store(true, Ordering::Release);
                }
            }) {
                Ok(mut w) => {
                    for folder in &folders {
                        if folder.is_dir()
                            && let Err(why) = w.watch(folder, RecursiveMode::Recursive)
                        {
                            warn!(
                                target: "studio",
                                "watch: cannot watch {}, falling back to polling: {why}",
                                folder.display()
                            );
                        }
                    }
                    Some(w)
                }
                Err(why) => {
                    warn!(
                        target: "studio",
                        "watch: OS watcher unavailable, using 250 ms polling: {why}"
                    );
                    None
                }
            }
        } else {
            None
        };
        let baseline = snapshot_folders(&folders);
        Self {
            folders,
            _watcher: watcher,
            dirty,
            baseline,
            pending: None,
            last_poll: Instant::now(),
            enabled,
        }
    }

    /// True while a filesystem burst is still settling (used to hold back
    /// `shot view` until the incoming write finishes).
    pub(crate) fn is_settling(&self) -> bool {
        self.enabled && (self.pending.is_some() || self.dirty.load(Ordering::Acquire))
    }

    /// Polls for settled changes. Returns `Some(WatchChange)` once two
    /// consecutive snapshots `STABILITY_WINDOW` apart agree and differ from the
    /// last loaded baseline.
    pub(crate) fn poll(&mut self) -> Option<WatchChange> {
        if !self.enabled || self.folders.is_empty() {
            return None;
        }
        let now = Instant::now();
        let was_dirty = self.dirty.swap(false, Ordering::AcqRel);
        let fallback_due = now.duration_since(self.last_poll) >= FALLBACK_POLL;
        let pending_due = self
            .pending
            .as_ref()
            .is_some_and(|(since, _)| now.duration_since(*since) >= STABILITY_WINDOW);
        if !was_dirty && !fallback_due && !pending_due {
            return None;
        }
        self.last_poll = now;
        let current = snapshot_folders(&self.folders);
        if current == self.baseline {
            self.pending = None;
            return None;
        }
        if let Some((since, ref prev)) = self.pending {
            if *prev == current && now.duration_since(since) >= STABILITY_WINDOW {
                let change = diff_snapshots(&self.baseline, &current);
                self.baseline = current;
                self.pending = None;
                return (!change.is_empty()).then_some(change);
            }
            if *prev != current {
                self.pending = Some((now, current));
            }
        } else {
            self.pending = Some((now, current));
        }
        None
    }

    /// Immediately snapshots the watched folders and returns any diff against
    /// the last loaded baseline (used for manual `reload` / `F5`).
    pub(crate) fn force_scan(&mut self) -> WatchChange {
        let current = snapshot_folders(&self.folders);
        let change = diff_snapshots(&self.baseline, &current);
        self.baseline = current;
        self.pending = None;
        self.dirty.store(false, Ordering::Release);
        self.last_poll = Instant::now();
        change
    }
}

fn snapshot_folders(folders: &[PathBuf]) -> BTreeMap<PathBuf, FileStamp> {
    let mut map = BTreeMap::new();
    for root in folders {
        if root.is_dir() {
            walk_dir(root, &mut map);
        }
    }
    map
}

fn walk_dir(dir: &Path, out: &mut BTreeMap<PathBuf, FileStamp>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if file_type.is_dir() {
            if let Some(name) = path.file_name().and_then(|n| n.to_str())
                && (name.eq_ignore_ascii_case(".git") || name.eq_ignore_ascii_case(".kjk-studio"))
            {
                continue;
            }
            walk_dir(&path, out);
        } else if file_type.is_file()
            && !should_ignore_path(&path)
            && let Ok(meta) = entry.metadata()
        {
            let modified = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map_or(0, |d| d.as_nanos());
            out.insert(path, (meta.len(), modified));
        }
    }
}

fn diff_snapshots(
    before: &BTreeMap<PathBuf, FileStamp>,
    after: &BTreeMap<PathBuf, FileStamp>,
) -> WatchChange {
    let mut modified = Vec::new();
    let mut added = Vec::new();
    let mut removed = Vec::new();
    for (path, stamp) in after {
        match before.get(path) {
            None => added.push(path.clone()),
            Some(old) if old != stamp => modified.push(path.clone()),
            Some(_) => {}
        }
    }
    for path in before.keys() {
        if !after.contains_key(path) {
            removed.push(path.clone());
        }
    }
    WatchChange {
        modified,
        added,
        removed,
    }
}
