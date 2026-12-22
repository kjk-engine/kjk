//! Where a run writes its files (`runs`, `artifacts`), and the report a
//! verb prints and keeps (`Report`).

use bevy::prelude::*;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// Where what the runs write goes (run folders, checkpoints, extracts,
/// caches), under the working folder.
pub fn artifacts() -> &'static Path {
    Path::new("kjk-artifacts")
}

/// How many of its runs' folders a player's build keeps.
pub const KEPT_RUNS: usize = 10;

/// Where every run's folder is made: under the working folder, or in a
/// player's build the user's own folder's `logs`.
pub fn runs() -> PathBuf {
    if cfg!(feature = "checks") {
        return artifacts().join("runs");
    }
    crate::settings::folder().map_or_else(|| artifacts().join("runs"), |folder| folder.join("logs"))
}

/// A player's build's oldest runs removed, so `keep` are left beside the
/// one about to be made, and the recent crashes (`crash::kept`). Their
/// names sort by their start.
pub(crate) fn prune_runs(runs: &Path, keep: usize) {
    let folders = crate::crash::run_folders(runs);
    let kept = crate::crash::kept(folders.clone(), keep, SystemTime::now());
    for folder in folders.iter().filter(|folder| !kept.contains(folder)) {
        let _ = std::fs::remove_dir_all(folder);
    }
}

/// A probe's checks, and its scenes' replays.
#[derive(Default)]
pub struct Report {
    checks: Vec<(String, bool)>,
    replays: Vec<(&'static str, bool)>,
}

impl Report {
    /// A line of the report, and whether it holds.
    pub fn check(&mut self, pass: bool, what: String) {
        outln!("    [{}] {what}", if pass { "ok" } else { "FAIL" });
        self.checks.push((what, pass));
    }

    /// Whether scene `name`'s recording replayed to its end.
    #[cfg(feature = "probes")]
    pub fn replayed(&mut self, name: &'static str, same: bool) {
        self.replays.push((name, same));
    }

    /// The last check (every replay the same, when there were scenes), the
    /// count, and `facts` with the checks written to `facts.json`.
    pub fn finish(mut self, mut facts: serde_json::Value) -> std::process::ExitCode {
        if !self.replays.is_empty() {
            let replayed = self.replays.iter().all(|(_, same)| *same);
            let each = self
                .replays
                .iter()
                .map(|(name, same)| format!("{name}: {}", if *same { "same" } else { "DIFFERENT" }))
                .collect::<Vec<_>>()
                .join(", ");
            self.check(
                replayed,
                format!("every scene's recording replays to its end ({each})"),
            );
        }
        let failed = self.checks.iter().filter(|(_, pass)| !pass).count();
        outln!("  {} checks, {failed} failed", self.checks.len());
        facts["checks"] = self
            .checks
            .iter()
            .map(|(what, pass)| serde_json::json!({"what": what, "pass": pass}))
            .collect();
        facts["failed"] = failed.into();
        write_facts(facts);
        if failed == 0 {
            std::process::ExitCode::SUCCESS
        } else {
            std::process::ExitCode::FAILURE
        }
    }
}

/// Writes `facts` to `facts.json` in a new run folder, and says where;
/// the folder.
pub fn write_facts(facts: serde_json::Value) -> Option<std::path::PathBuf> {
    let folder = match create_run_folder() {
        Ok(folder) => folder,
        Err(error) => {
            eprintln!("cannot create the run folder: {error}");
            return None;
        }
    };
    write_facts_in(&folder, facts);
    Some(folder)
}

/// Writes `facts` to `facts.json` in `folder`, and says where.
pub fn write_facts_in(folder: &Path, mut facts: serde_json::Value) {
    facts["git"] = crate::build_stamp().git_sha.into();
    let path = folder.join("facts.json");
    let text = serde_json::to_string_pretty(&facts).expect("json values serialize");
    match std::fs::write(&path, text) {
        Ok(()) => eprintln!("facts: {}", path.display()),
        Err(error) => eprintln!("{}: {error}", path.display()),
    }
}

/// A folder named after the start time (UTC) and the process id.
pub fn create_run_folder() -> std::io::Result<PathBuf> {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs());
    let (days, seconds) = (now / 86_400, now % 86_400);
    let (year, month, day) = saves::civil_from_days(days as i64);
    let name = format!(
        "{year:04}{month:02}{day:02}-{:02}{:02}{:02}-{}",
        seconds / 3600,
        seconds / 60 % 60,
        seconds % 60,
        std::process::id()
    );
    let runs = runs();
    if !cfg!(feature = "checks") {
        prune_runs(&runs, KEPT_RUNS - 1);
    }
    let folder = runs.join(name);
    std::fs::create_dir_all(&folder)?;
    Ok(folder)
}
