//! `cargo xtask replay-corpus`: proves that a branch steps the sim as its
//! base commit does, on the games' own data.
//!
//! The corpus (`data/replay-corpus/corpus.json`) is a list of scripted
//! `kjk` runs that write recordings (`*.kjkr`). It is a list of runs and not
//! a folder of recordings, because a recording holds its start snapshot and
//! the snapshot's format changes often. A recording made on last week's
//! `main` does not load on this week's.
//!
//! ```text
//! cargo xtask replay-corpus record --out DIR [--only NAME,...] [--kjk PATH] [--jobs N]
//! cargo xtask replay-corpus check --from DIR [--only NAME,...] [--kjk PATH] [--jobs N]
//! ```
//!
//! `record` runs on a build of the merge base. It runs every entry as
//! `kjk --mute ARGS` in the repository's root, copies every recording that
//! the entry's run folders hold into `DIR/<entry>/`, and replays each one
//! once on the same build. A recording that does not replay to its own end
//! on the build that made it is not deterministic, and `record` fails. It
//! then runs `kjk sim rates` and writes `DIR/manifest.json`: the commit, each
//! entry's recordings with their end hashes, and the step times.
//!
//! `check` runs on a build of the branch. It replays every recording of the
//! manifest with `kjk --mute sim replay`, with the entry's `replay_env` set,
//! and fails when any recording diverges or when it replayed none. It also
//! prints the step times of the branch beside those of the manifest.
//!
//! Both halves run as many `kjk` processes at once as `--jobs` says (half
//! the processor's cores by default). Each run's folders are found by the
//! process id in their names, so runs side by side, and any other `kjk` run
//! in the same checkout, never take each other's folders.
//!
//! The logic that needs neither `kjk` nor game data is in the
//! `replay_corpus` crate, which the approved tests check in CI.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use ::replay_corpus::{self as corpus, Cost, Entry};
use serde_json::{Value, json};

use crate::repo_root;

const USAGE: &str = "usage: cargo xtask replay-corpus record --out DIR | check --from DIR [--converted] [--only NAME,...] [--kjk PATH] [--jobs N]";

/// The step time measure stored in the manifest (`kjk sim rates`).
const RATES: [&str; 6] = ["sim", "rates", "--hz", "125", "--entities", "40,160"];

/// Keep every 50th periodic tick checkpoint (every 5,000 ticks, about 40 s of
/// sim time), plus every module install and the end, LZ4-compressed. Keeping
/// every 100-tick checkpoint uncompressed filled >25 GiB on disk because
/// late-game snapshots include the full visited-module stash.
const KEEP_EVERY: usize = 50;

/// The options both halves take.
struct Options {
    dir: PathBuf,
    only: Option<BTreeSet<String>>,
    kjk: Option<PathBuf>,
    jobs: usize,
    converted: bool,
}

pub fn run(args: &[String]) -> Result<(), String> {
    let (verb, rest) = args.split_first().ok_or(USAGE)?;
    let dir_flag = match verb.as_str() {
        "record" => "--out",
        "check" => "--from",
        _ => return Err(USAGE.into()),
    };
    let mut options = Options {
        dir: PathBuf::new(),
        only: None,
        kjk: None,
        jobs: std::thread::available_parallelism().map_or(1, |cores| (cores.get() / 2).max(1)),
        converted: false,
    };
    let mut words = rest.iter();
    while let Some(flag) = words.next() {
        if flag == "--converted" {
            if verb != "check" {
                return Err(format!("--converted is only an option of check\n{USAGE}"));
            }
            options.converted = true;
            continue;
        }
        let value = words
            .next()
            .ok_or_else(|| format!("{flag} needs a value"))?;
        match flag.as_str() {
            "--only" => options.only = Some(corpus::only_names(value)?),
            "--kjk" => options.kjk = Some(PathBuf::from(value)),
            "--jobs" => {
                options.jobs = value
                    .parse()
                    .ok()
                    .filter(|jobs| *jobs > 0)
                    .ok_or(format!("--jobs {value}: a number from 1"))?;
            }
            _ if flag == dir_flag => options.dir = PathBuf::from(value),
            _ => return Err(format!("{flag}: not an option of {verb}\n{USAGE}")),
        }
    }
    if options.dir.as_os_str().is_empty() {
        return Err(format!("{verb} needs {dir_flag} DIR\n{USAGE}"));
    }
    if std::env::var_os("KJK_SETTINGS").is_none() {
        return Err(
            "set KJK_SETTINGS to a scratch copy of the settings file first (docs/EQUIVALENCE.md)"
                .into(),
        );
    }
    let kjk = match options.kjk.clone() {
        Some(path) => path,
        None => crate::duo::build()?,
    };
    if verb == "record" {
        record(&options, &kjk)
    } else {
        check(&options, &kjk)
    }
}

fn read_json(path: &Path) -> Result<Value, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))
}

/// `work` done on every item, as many at once as `jobs`, the results in
/// the items' order.
fn parallel<T: Sync, R: Send>(jobs: usize, items: &[T], work: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let next = AtomicUsize::new(0);
    let mut done: Vec<(usize, R)> = std::thread::scope(|scope| {
        let workers: Vec<_> = (0..jobs.min(items.len()))
            .map(|_| {
                scope.spawn(|| {
                    let mut done = Vec::new();
                    loop {
                        let at = next.fetch_add(1, Ordering::Relaxed);
                        let Some(item) = items.get(at) else {
                            return done;
                        };
                        done.push((at, work(item)));
                    }
                })
            })
            .collect();
        workers
            .into_iter()
            .flat_map(|worker| worker.join().expect("a corpus worker panicked"))
            .collect()
    });
    done.sort_by_key(|(at, _)| *at);
    done.into_iter().map(|(_, result)| result).collect()
}

fn runs_dir() -> PathBuf {
    repo_root().join("kjk-artifacts/runs")
}

/// The run folders `kjk` has made in the repository's root so far.
fn run_folders() -> BTreeSet<PathBuf> {
    std::fs::read_dir(runs_dir())
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.is_dir())
        .collect()
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map_or(String::new(), |name| name.to_string_lossy().to_string())
}

/// The `*.log` files directly in `folder`.
fn logs_in(folder: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "log"))
        .collect()
}

/// The run folders process `pid` made since `before`: the one named by its
/// process id, and the ones its logs name (a chain's playthroughs, which
/// run as processes of their own).
fn own_folders(before: &BTreeSet<PathBuf>, pid: u32) -> Vec<PathBuf> {
    let mut own: Vec<PathBuf> = run_folders()
        .difference(before)
        .filter(|folder| corpus::run_pid(&file_name(folder)) == Some(pid))
        .cloned()
        .collect();
    let named: Vec<PathBuf> = own
        .iter()
        .flat_map(|folder| logs_in(folder))
        .filter_map(|log| std::fs::read_to_string(log).ok())
        .flat_map(|text| corpus::named_runs(&text))
        .map(|name| runs_dir().join(name))
        .filter(|folder| folder.is_dir())
        .collect();
    for folder in named {
        if !own.contains(&folder) {
            own.push(folder);
        }
    }
    own
}

fn remove(folders: &[PathBuf]) {
    for folder in folders {
        let _ = std::fs::remove_dir_all(folder);
    }
}

/// What one `kjk --mute ARGS` run left: whether it exited with success, its
/// output, the run folders it made, and how long it took.
struct Ran {
    success: bool,
    output: String,
    folders: Vec<PathBuf>,
    seconds: f64,
}

/// Runs `kjk --mute ARGS` in the repository's root with `env` added and
/// every inherited `KJK_REPLAY_*` variable cleared, its saves in `saves`
/// unless `KJK_SAVES` is set.
fn kjk_run(kjk: &Path, args: &[String], env: &BTreeMap<String, String>, saves: &Path) -> Ran {
    let before = run_folders();
    let began = Instant::now();
    let mut command = Command::new(kjk);
    command.current_dir(repo_root()).arg("--mute").args(args);
    for name in
        corpus::replay_vars(std::env::vars_os().map(|(name, _)| name.to_string_lossy().to_string()))
    {
        command.env_remove(name);
    }
    command
        .envs(env)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if std::env::var_os("KJK_SAVES").is_none() {
        command.env("KJK_SAVES", saves);
    }
    let (success, output, pid) = match command.spawn() {
        Ok(child) => {
            let pid = child.id();
            match child.wait_with_output() {
                Ok(out) => (
                    out.status.success(),
                    format!(
                        "{}{}",
                        String::from_utf8_lossy(&out.stdout),
                        String::from_utf8_lossy(&out.stderr)
                    ),
                    Some(pid),
                ),
                Err(error) => (false, format!("{}: {error}", kjk.display()), Some(pid)),
            }
        }
        Err(error) => (false, format!("{}: {error}", kjk.display()), None),
    };
    Ran {
        success,
        output,
        folders: pid.map_or_else(Vec::new, |pid| own_folders(&before, pid)),
        seconds: began.elapsed().as_secs_f64(),
    }
}

/// Every `*.kjkr` file under `folder`, in name order.
fn recordings_under(folder: &Path, found: &mut Vec<PathBuf>) {
    let mut paths: Vec<PathBuf> = std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .collect();
    paths.sort();
    for path in paths {
        if path.is_dir() {
            recordings_under(&path, found);
        } else if path.extension().is_some_and(|ext| ext == "kjkr") {
            found.push(path);
        }
    }
}

/// The route each playthrough run folder played, for a chain: a chain
/// writes each route's log as `<route>.log` in its own run folder, and the
/// log names the playthrough's run folder.
fn routes_of(folders: &[PathBuf]) -> BTreeMap<String, String> {
    let mut routes = BTreeMap::new();
    for log in folders.iter().flat_map(|folder| logs_in(folder)) {
        let (Some(route), Ok(text)) = (log.file_stem(), std::fs::read_to_string(&log)) else {
            continue;
        };
        for run in corpus::named_runs(&text) {
            routes.insert(run, route.to_string_lossy().to_string());
        }
    }
    routes
}

/// What `kjk sim replay` said of one recording, read from its `facts.json`.
struct Replayed {
    same: bool,
    end: String,
    ticks: u64,
    checkpoints_checked: usize,
    divergence: Option<u64>,
    seconds: f64,
    output: String,
}

/// The facts of a run that writes `facts.json` into its run folder.
fn facts_of(ran: &Ran) -> Value {
    ran.folders
        .iter()
        .find_map(|folder| std::fs::read_to_string(folder.join("facts.json")).ok())
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or(Value::Null)
}

enum ReplayMode<'a> {
    Exact,
    KeepCheckpoints(&'a Path),
    Converted(&'a Path),
}

fn replay(
    kjk: &Path,
    file: &Path,
    env: &BTreeMap<String, String>,
    saves: &Path,
    mode: ReplayMode<'_>,
) -> Result<Replayed, String> {
    let mut args = vec![
        "sim".to_string(),
        "replay".to_string(),
        file.display().to_string(),
    ];
    match mode {
        ReplayMode::Exact => {}
        ReplayMode::KeepCheckpoints(dir) => {
            args.push("--keep-checkpoints".to_string());
            args.push(dir.display().to_string());
            args.push("--keep-every".to_string());
            args.push(KEEP_EVERY.to_string());
        }
        ReplayMode::Converted(dir) => {
            args.push("--converted".to_string());
            args.push(dir.display().to_string());
        }
    }
    let ran = kjk_run(kjk, &args, env, saves);
    // A recording refused before it plays (its level cannot be made) leaves
    // no facts. It counts as diverged, and the output says why.
    let facts = facts_of(&ran);
    remove(&ran.folders);
    let same = facts["result"] == "same";
    if same != ran.success {
        return Err(format!(
            "{}: kjk sim replay said {} but exited with {}",
            file.display(),
            facts["result"],
            if ran.success { "success" } else { "failure" }
        ));
    }
    Ok(Replayed {
        same,
        end: facts["end"].as_str().unwrap_or("").to_string(),
        ticks: facts["ticks"].as_u64().unwrap_or(0),
        checkpoints_checked: facts["checkpoints_checked"].as_u64().unwrap_or(0) as usize,
        divergence: facts["divergence_tick"].as_u64(),
        seconds: ran.seconds,
        output: ran.output,
    })
}

/// Total bytes of files under `dir`, split into `(non_checkpoint_bytes, checkpoint_bytes)`.
fn corpus_disk_bytes(dir: &Path) -> (u64, u64) {
    fn walk(path: &Path, in_checkpoints: bool, base: &mut u64, checkpoints: &mut u64) {
        let Ok(entries) = std::fs::read_dir(path) else {
            return;
        };
        for entry in entries.flatten() {
            let p = entry.path();
            if p.is_dir() {
                let is_cp = in_checkpoints
                    || p.file_name()
                        .and_then(|n| n.to_str())
                        .is_some_and(|n| n.ends_with(".checkpoints"));
                walk(&p, is_cp, base, checkpoints);
            } else if let Ok(meta) = entry.metadata() {
                if in_checkpoints {
                    *checkpoints += meta.len();
                } else {
                    *base += meta.len();
                }
            }
        }
    }
    let (mut base, mut checkpoints) = (0, 0);
    walk(dir, false, &mut base, &mut checkpoints);
    (base, checkpoints)
}

fn dir_has_checkpoints(dir: &Path) -> bool {
    std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .any(|entry| entry.path().extension().is_some_and(|ext| ext == "kjks"))
}

/// The step times of `kjk sim rates`, read from its `facts.json`.
fn rates(kjk: &Path, saves: &Path) -> Result<Vec<Cost>, String> {
    let args: Vec<String> = RATES.iter().map(|word| (*word).to_string()).collect();
    let ran = kjk_run(kjk, &args, &BTreeMap::new(), saves);
    let facts = facts_of(&ran);
    remove(&ran.folders);
    if !ran.success {
        return Err(format!("kjk {} failed:\n{}", RATES.join(" "), ran.output));
    }
    corpus::costs(&facts)
}

fn git_text(args: &[&str]) -> String {
    crate::git(args).map_or_else(
        |error| format!("unknown ({error})"),
        |bytes| String::from_utf8_lossy(&bytes).trim().to_string(),
    )
}

/// One entry's run: its folder in the corpus, the run, and the recordings
/// copied from it.
struct EntryRun {
    folder: PathBuf,
    success: bool,
    seconds: f64,
    files: Vec<PathBuf>,
    routes: BTreeMap<String, String>,
}

/// Runs `entry` and copies its recordings and logs into its folder under
/// `dir`, as `<run folder>/<file>` so that two runs' `inputs.kjkr` stay
/// apart. The run folders are removed after.
fn run_entry(dir: &Path, kjk: &Path, entry: &Entry, saves: &Path) -> Result<EntryRun, String> {
    let folder = dir.join(&entry.name);
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).map_err(|e| format!("{}: {e}", folder.display()))?;
    let folder = std::path::absolute(&folder).map_err(|e| format!("{}: {e}", folder.display()))?;
    // `{out}` in an entry's arguments is the entry's own folder, for a verb
    // that writes its recording where it is told.
    let args: Vec<String> = entry
        .args
        .iter()
        .map(|word| word.replace("{out}", &folder.display().to_string()))
        .collect();
    println!("record {}: kjk --mute {}", entry.name, args.join(" "));
    let ran = kjk_run(kjk, &args, &BTreeMap::new(), saves);
    let _ = std::fs::write(folder.join("run.log"), &ran.output);
    let mut files = Vec::new();
    recordings_under(&folder, &mut files);
    for run in &ran.folders {
        let mut found = Vec::new();
        recordings_under(run, &mut found);
        let copies = folder.join(file_name(run));
        for source in found.iter().chain(&logs_in(run)) {
            let copy = copies.join(file_name(source));
            std::fs::create_dir_all(&copies)
                .and_then(|()| std::fs::copy(source, &copy).map(drop))
                .map_err(|e| format!("{}: {e}", copy.display()))?;
            if found.contains(source) {
                files.push(copy);
            }
        }
    }
    let routes = routes_of(&ran.folders);
    remove(&ran.folders);
    println!(
        "record {}: {} recording(s); the run exited with {} after {:.1} s",
        entry.name,
        files.len(),
        if ran.success { "success" } else { "failure" },
        ran.seconds
    );
    // A run that ends with a failed check (a blocked goal, a companion that
    // strayed) still recorded what it played.
    if files.is_empty() {
        return Err(format!(
            "{}: the run wrote no recording; its output is in {}",
            entry.name,
            folder.join("run.log").display()
        ));
    }
    Ok(EntryRun {
        folder,
        success: ran.success,
        seconds: ran.seconds,
        files,
        routes,
    })
}

/// One recording `record` replays once on the build that made it.
struct Made<'a> {
    entry: &'a Entry,
    copy: PathBuf,
    file: String,
    route: Option<String>,
    key: String,
}

fn record(options: &Options, kjk: &Path) -> Result<(), String> {
    let entries = corpus_entries(options.only.as_ref())?;
    let path = options.dir.join("manifest.json");
    let commit = git_text(&["rev-parse", "HEAD"]);
    // `--only` records some entries again and keeps the manifest's others,
    // which must then be of this same commit.
    let old = match &options.only {
        Some(_) if path.exists() => {
            let old = read_json(&path)?;
            corpus::merged(&old, &commit, Vec::new())?;
            Some(old)
        }
        _ => None,
    };
    let saves = options.dir.join("saves");
    std::fs::create_dir_all(&saves).map_err(|e| format!("{}: {e}", saves.display()))?;
    let began = Instant::now();
    let runs = parallel(options.jobs, &entries, |entry| {
        run_entry(&options.dir, kjk, entry, &saves)
    })
    .into_iter()
    .collect::<Result<Vec<_>, String>>()?;
    let mut made = Vec::new();
    for (entry, run) in entries.iter().zip(&runs) {
        for copy in &run.files {
            let file = copy
                .strip_prefix(&run.folder)
                .unwrap_or(copy)
                .to_string_lossy()
                .replace('\\', "/");
            let route = copy
                .parent()
                .and_then(|folder| run.routes.get(&file_name(folder)))
                .cloned();
            made.push(Made {
                entry,
                copy: copy.clone(),
                key: corpus::unstable_key(route.as_deref(), &file),
                file,
                route,
            });
        }
    }
    println!(
        "record: replaying {} recording(s) (keeping checkpoints)",
        made.len()
    );
    let replayed = parallel(options.jobs, &made, |made| {
        let cp_dir = options
            .dir
            .join(&made.entry.name)
            .join(corpus::checkpoints_dir(&made.file));
        let _ = std::fs::remove_dir_all(&cp_dir);
        let result = replay(
            kjk,
            &made.copy,
            &made.entry.replay_env,
            &saves,
            ReplayMode::KeepCheckpoints(&cp_dir),
        );
        if let Ok(ref rep) = result
            && !rep.same
        {
            let _ = std::fs::remove_dir_all(&cp_dir);
        }
        result
    })
    .into_iter()
    .collect::<Result<Vec<_>, String>>()?;
    let mut fresh = Vec::new();
    let mut unstable = Vec::new();
    for (entry, run) in entries.iter().zip(&runs) {
        let (mut recordings, mut left_out) = (Vec::new(), Vec::new());
        for (made, replayed) in made.iter().zip(&replayed) {
            if made.entry.name != entry.name {
                continue;
            }
            println!(
                "  {}/{} ({}): {} ticks, ends at {}; replayed on this build: {} ({:.1} s)",
                entry.name,
                made.file,
                made.key,
                replayed.ticks,
                replayed.end,
                if replayed.same { "same" } else { "DIVERGED" },
                replayed.seconds
            );
            if replayed.same {
                recordings.push(json!({
                    "file": made.file,
                    "route": made.route,
                    "ticks": replayed.ticks,
                    "end": replayed.end,
                }));
                continue;
            }
            println!("    {}", replayed.output.trim().replace('\n', "\n    "));
            // A recording that diverges on the build that made it is left
            // out of the check. It fails `record` unless the corpus says why.
            let reason = entry.known_unstable.get(&made.key);
            if reason.is_none() {
                unstable.push(format!("{}/{}", entry.name, made.key));
            }
            left_out.push(json!({
                "file": made.file,
                "key": made.key,
                "divergence_tick": replayed.divergence,
                "reason": reason,
            }));
        }
        fresh.push(json!({
            "name": entry.name,
            "args": entry.args,
            "replay_env": entry.replay_env,
            "run_succeeded": run.success,
            "run_seconds": run.seconds,
            "recordings": recordings,
            "left_out": left_out,
        }));
    }
    println!("record: kjk --mute {}", RATES.join(" "));
    let costs = rates(kjk, &saves)?;
    let entries_json = match &old {
        Some(old) => corpus::merged(old, &commit, fresh)?,
        None => fresh,
    };
    let (base_bytes, cp_bytes) = corpus_disk_bytes(&options.dir);
    let manifest = json!({
        "commit": commit,
        "changed_files": git_text(&["status", "--porcelain", "--untracked-files=no"]),
        "kjk": kjk.display().to_string(),
        "seconds": began.elapsed().as_secs_f64(),
        "corpus_bytes": base_bytes,
        "checkpoints_bytes": cp_bytes,
        "rates": corpus::costs_json(&RATES.join(" "), &costs),
        "entries": entries_json,
    });
    for line in corpus::compare(&manifest["rates"], &costs) {
        println!("  {line}");
    }
    std::fs::write(
        &path,
        serde_json::to_string_pretty(&manifest).expect("json values serialize"),
    )
    .map_err(|e| format!("{}: {e}", path.display()))?;
    let count: usize = manifest["entries"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|entry| entry["recordings"].as_array().map_or(0, Vec::len))
        .sum();
    let mb = |b: u64| b as f64 / (1024.0 * 1024.0);
    println!(
        "record: {count} recording(s) in the manifest, {} entries run in {:.0} s; disk {:.1} MiB without checkpoints, {:.1} MiB checkpoints ({:.1} MiB total); manifest {}",
        entries.len(),
        began.elapsed().as_secs_f64(),
        mb(base_bytes),
        mb(cp_bytes),
        mb(base_bytes + cp_bytes),
        path.display()
    );
    if unstable.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "record: {} recording(s) did not replay on the build that made them: {}",
            unstable.len(),
            unstable.join(", ")
        ))
    }
}

/// The corpus's entries, those `only` names when it is given.
fn corpus_entries(only: Option<&BTreeSet<String>>) -> Result<Vec<Entry>, String> {
    corpus::entries(
        &read_json(&repo_root().join("data/replay-corpus/corpus.json"))?,
        only,
    )
}

fn check(options: &Options, kjk: &Path) -> Result<(), String> {
    let manifest = read_json(&options.dir.join("manifest.json"))?;
    let planned = corpus::planned(&manifest, options.only.as_ref())?;
    let saves = options.dir.join("saves");
    std::fs::create_dir_all(&saves).map_err(|e| format!("{}: {e}", saves.display()))?;
    println!(
        "check{}: recordings made on {}, replayed on {}, {} at once",
        if options.converted {
            " --converted"
        } else {
            ""
        },
        manifest["commit"].as_str().unwrap_or("?"),
        git_text(&["rev-parse", "HEAD"]),
        options.jobs
    );
    let began = Instant::now();
    if options.converted {
        let results = parallel(options.jobs, &planned, |planned| {
            let entry_dir = options.dir.join(&planned.entry);
            let full = entry_dir.join(&planned.file);
            let cp_dir = entry_dir.join(corpus::checkpoints_dir(&planned.file));
            if !dir_has_checkpoints(&cp_dir) {
                return Ok((false, None));
            }
            replay(
                kjk,
                &full,
                &planned.replay_env,
                &saves,
                ReplayMode::Converted(&cp_dir),
            )
            .map(|rep| (true, Some(rep)))
        });
        let (mut same, mut diverged, mut missing) = (0usize, Vec::new(), Vec::new());
        for (planned, result) in planned.iter().zip(results) {
            let (has_cp, replayed) = result?;
            let label = format!("{}/{}", planned.entry, planned.file);
            let outcome = match replayed {
                Some(ref rep) => corpus::judge_converted(
                    has_cp,
                    rep.same,
                    rep.ticks,
                    rep.checkpoints_checked,
                    rep.divergence,
                    &rep.output,
                ),
                None => corpus::ConvertedOutcome::MissingCheckpoints,
            };
            match outcome {
                corpus::ConvertedOutcome::Same { ticks, checkpoints } => {
                    same += 1;
                    let seconds = replayed.as_ref().map_or(0.0, |r| r.seconds);
                    println!(
                        "  {label}: same (first-party, {checkpoints} checkpoints), {ticks} ticks ({seconds:.1} s)"
                    );
                }
                corpus::ConvertedOutcome::MissingCheckpoints => {
                    println!("  {label}: NOT REPLAYED: missing checkpoints");
                    missing.push(label);
                }
                corpus::ConvertedOutcome::Diverged { tick, detail } => {
                    match tick {
                        Some(_) => println!("  {label}: {detail}"),
                        None => println!("  {label}: NOT REPLAYED: {detail}"),
                    }
                    diverged.push(label);
                }
            }
        }
        println!(
            "check: kjk --mute {} (the manifest's beside this build's)",
            RATES.join(" ")
        );
        for line in corpus::compare(&manifest["rates"], &rates(kjk, &saves)?) {
            println!("  {line}");
        }
        println!(
            "check --converted: {same} recording(s) the same, {} diverged, {} missing checkpoints, in {:.0} s",
            diverged.len(),
            missing.len(),
            began.elapsed().as_secs_f64()
        );
        return corpus::converted_verdict(same, &diverged, &missing);
    }
    let replayed = parallel(options.jobs, &planned, |planned| {
        let full = options.dir.join(&planned.entry).join(&planned.file);
        replay(kjk, &full, &planned.replay_env, &saves, ReplayMode::Exact)
    });
    let (mut same, mut diverged) = (0usize, Vec::new());
    for (planned, replayed) in planned.iter().zip(replayed) {
        let replayed = replayed?;
        let label = format!("{}/{}", planned.entry, planned.file);
        if replayed.same && replayed.end == planned.end {
            same += 1;
            println!(
                "  {label}: same, {} ticks ({:.1} s)",
                replayed.ticks, replayed.seconds
            );
            continue;
        }
        let line = replayed
            .output
            .lines()
            .find(|line| line.contains("DIVERGED"))
            .or_else(|| replayed.output.lines().find(|line| !line.trim().is_empty()))
            .unwrap_or("")
            .trim()
            .to_string();
        match replayed.divergence {
            Some(_) => println!("  {label}: {line}"),
            None if replayed.same => println!(
                "  {label}: ends at {}, the manifest says {}",
                replayed.end, planned.end
            ),
            None => println!("  {label}: NOT REPLAYED: {line}"),
        }
        diverged.push(label);
    }
    println!(
        "check: kjk --mute {} (the manifest's beside this build's)",
        RATES.join(" ")
    );
    for line in corpus::compare(&manifest["rates"], &rates(kjk, &saves)?) {
        println!("  {line}");
    }
    println!(
        "check: {same} recording(s) the same, {} diverged, in {:.0} s",
        diverged.len(),
        began.elapsed().as_secs_f64()
    );
    corpus::verdict(same, &diverged)
}
