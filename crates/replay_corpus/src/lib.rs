//! The parts of `cargo xtask replay-corpus` that need neither `kjk` nor the
//! games' data: reading the corpus's list (`data/replay-corpus/corpus.json`)
//! and a corpus's manifest, choosing what a check replays and judging it,
//! keeping a manifest's other entries when only some are recorded again,
//! finding the run folders one `kjk` process made, and reading the step
//! times of `kjk sim rates`. The approved tests check this logic in CI
//! (`replay_corpus_*`). The runs themselves need the games' data and stay
//! in `xtask` (docs/EQUIVALENCE.md, "Replay corpus").

use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;

/// The environment variables of `kjk sim replay` all begin with this. A run
/// of the corpus clears every one it inherits, so that only its entry's
/// `replay_env` reaches it.
pub const REPLAY_VARS: &str = "KJK_REPLAY_";

/// The line of a playthrough's log that names its run folder.
const RUN_LINE: &str = "transcript and recording: ";

/// One scripted run of the corpus.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    pub args: Vec<String>,
    /// Environment variables `kjk sim replay` needs to rebuild the level the
    /// run played in (`KJK_REPLAY_STAGE`, `KJK_REPLAY_HOSTILE`).
    pub replay_env: BTreeMap<String, String>,
    /// Recordings that do not replay even on the build that made them, by
    /// route and file name, each with the reason it is left out.
    pub known_unstable: BTreeMap<String, String>,
}

/// The names `--only` lists, joined by commas. An empty list is refused,
/// because it would run nothing and pass.
pub fn only_names(text: &str) -> Result<BTreeSet<String>, String> {
    let names: BTreeSet<String> = text
        .split(',')
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(String::from)
        .collect();
    if names.is_empty() {
        return Err("--only needs at least one entry name".into());
    }
    Ok(names)
}

/// A JSON object of strings as a map. Anything else is an empty map.
pub fn string_map(value: &Value) -> BTreeMap<String, String> {
    value
        .as_object()
        .into_iter()
        .flatten()
        .filter_map(|(key, value)| Some((key.clone(), value.as_str()?.to_string())))
        .collect()
}

fn strings(value: &Value) -> Vec<String> {
    value
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|word| word.as_str().map(String::from))
        .collect()
}

/// The first name of `only` that `names` does not hold, as an error.
fn unknown_name<'a>(
    only: Option<&BTreeSet<String>>,
    names: impl Iterator<Item = &'a str> + Clone,
    what: &str,
) -> Result<(), String> {
    match only.and_then(|only| {
        only.iter()
            .find(|name| !names.clone().any(|known| known == name.as_str()))
    }) {
        Some(unknown) => Err(format!(
            "{what} has no entry {unknown} (it has {})",
            names.collect::<Vec<_>>().join(", ")
        )),
        None => Ok(()),
    }
}

/// The corpus's entries, those `only` names when it is given. Refused when
/// the list is missing or empty, when an entry has no name or no
/// arguments, when two entries share a name, and when `only` names an entry
/// the corpus does not have.
pub fn entries(corpus: &Value, only: Option<&BTreeSet<String>>) -> Result<Vec<Entry>, String> {
    let all: Vec<Entry> = corpus["entries"]
        .as_array()
        .filter(|list| !list.is_empty())
        .ok_or("corpus.json: no `entries` list, or an empty one")?
        .iter()
        .map(|entry| Entry {
            name: entry["name"].as_str().unwrap_or("").to_string(),
            args: strings(&entry["args"]),
            replay_env: string_map(&entry["replay_env"]),
            known_unstable: string_map(&entry["known_unstable"]),
        })
        .collect();
    if let Some(entry) = all
        .iter()
        .find(|entry| entry.name.is_empty() || entry.args.is_empty())
    {
        return Err(format!(
            "corpus.json: an entry without a name or args ({:?})",
            entry.name
        ));
    }
    let mut seen = BTreeSet::new();
    if let Some(twice) = all.iter().find(|entry| !seen.insert(entry.name.as_str())) {
        return Err(format!("corpus.json: two entries are named {}", twice.name));
    }
    unknown_name(
        only,
        all.iter().map(|entry| entry.name.as_str()),
        "corpus.json",
    )?;
    Ok(all
        .into_iter()
        .filter(|entry| only.is_none_or(|only| only.contains(&entry.name)))
        .collect())
}

/// One recording a check replays.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Planned {
    pub entry: String,
    /// The file, relative to the entry's folder.
    pub file: String,
    /// The hash its run ended at.
    pub end: String,
    pub replay_env: BTreeMap<String, String>,
}

/// The recordings of `manifest` that a check replays, those of the
/// entries `only` names when it is given. Refused when the manifest has no
/// entries, when `only` names an entry the manifest does not have, and when
/// no recording is left to replay, so that a check never passes having
/// replayed nothing.
pub fn planned(manifest: &Value, only: Option<&BTreeSet<String>>) -> Result<Vec<Planned>, String> {
    let entries = manifest["entries"]
        .as_array()
        .ok_or("manifest.json: no `entries` list")?;
    let name = |entry: &'_ Value| entry["name"].as_str().unwrap_or("").to_string();
    let names: Vec<String> = entries.iter().map(name).collect();
    unknown_name(only, names.iter().map(String::as_str), "manifest.json")?;
    let planned: Vec<Planned> = entries
        .iter()
        .filter(|entry| only.is_none_or(|only| only.contains(&name(entry))))
        .flat_map(|entry| {
            let replay_env = string_map(&entry["replay_env"]);
            entry["recordings"]
                .as_array()
                .into_iter()
                .flatten()
                .map(move |recording| Planned {
                    entry: name(entry),
                    file: recording["file"].as_str().unwrap_or("").to_string(),
                    end: recording["end"].as_str().unwrap_or("").to_string(),
                    replay_env: replay_env.clone(),
                })
        })
        .collect();
    if planned.is_empty() {
        return Err("manifest.json: the entries chosen hold no recording to replay".into());
    }
    if let Some(bad) = planned
        .iter()
        .find(|p| p.file.is_empty() || p.end.is_empty())
    {
        return Err(format!(
            "manifest.json: a recording of {} without a file or an end hash",
            bad.entry
        ));
    }
    Ok(planned)
}

/// A check's verdict: it passes only when at least one recording was
/// replayed and every recording replayed was the same.
pub fn verdict(same: usize, diverged: &[String]) -> Result<(), String> {
    if !diverged.is_empty() {
        return Err(format!("check: diverged: {}", diverged.join(", ")));
    }
    if same == 0 {
        return Err("check: no recording was replayed".into());
    }
    Ok(())
}

/// The folder holding kept checkpoint snapshots beside `recording` (relative
/// to its entry folder): `<stem>.checkpoints`.
pub fn checkpoints_dir(recording: &str) -> String {
    match recording.strip_suffix(".kjkr") {
        Some(stem) => format!("{stem}.checkpoints"),
        None => format!("{recording}.checkpoints"),
    }
}

/// The outcome of replaying one recording in `--converted` mode.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConvertedOutcome {
    Same {
        ticks: u64,
        checkpoints: usize,
    },
    Diverged {
        tick: Option<u64>,
        detail: String,
    },
    MissingCheckpoints,
}

/// Classifies one `--converted` replay result. A run with no checkpoints
/// checked counts as missing checkpoints rather than passing silently.
pub fn judge_converted(
    has_checkpoints: bool,
    same: bool,
    ticks: u64,
    checkpoints_checked: usize,
    divergence: Option<u64>,
    output: &str,
) -> ConvertedOutcome {
    if !has_checkpoints {
        return ConvertedOutcome::MissingCheckpoints;
    }
    if same && checkpoints_checked > 0 {
        return ConvertedOutcome::Same {
            ticks,
            checkpoints: checkpoints_checked,
        };
    }
    let detail = output
        .lines()
        .find(|line| line.contains("DIVERGED"))
        .or_else(|| output.lines().find(|line| !line.trim().is_empty()))
        .unwrap_or("")
        .trim()
        .to_string();
    if same && checkpoints_checked == 0 {
        return ConvertedOutcome::MissingCheckpoints;
    }
    ConvertedOutcome::Diverged {
        tick: divergence,
        detail,
    }
}

/// A `--converted` check's verdict: passes only when every recording had
/// checkpoints, at least one was replayed, and none diverged.
pub fn converted_verdict(
    same: usize,
    diverged: &[String],
    missing: &[String],
) -> Result<(), String> {
    if !missing.is_empty() {
        return Err(format!(
            "check --converted: missing checkpoints: {}",
            missing.join(", ")
        ));
    }
    if !diverged.is_empty() {
        return Err(format!(
            "check --converted: diverged: {}",
            diverged.join(", ")
        ));
    }
    if same == 0 {
        return Err("check --converted: no recording was replayed".into());
    }
    Ok(())
}

/// The entries of a manifest recorded again for only some entries
/// (`record --only`): the old manifest's entries in their order, each named
/// in `fresh` replaced by its new one, then the new entries it lacked.
/// Refused when the old manifest was recorded on another commit, because
/// one manifest must hold recordings of one build.
pub fn merged(old: &Value, commit: &str, fresh: Vec<Value>) -> Result<Vec<Value>, String> {
    let was = old["commit"].as_str().unwrap_or("");
    if was != commit {
        return Err(format!(
            "manifest.json was recorded on {was}, not on {commit}: record every entry, or into a new folder"
        ));
    }
    let mut fresh: BTreeMap<String, Value> = fresh
        .into_iter()
        .map(|entry| (entry["name"].as_str().unwrap_or("").to_string(), entry))
        .collect();
    let mut entries: Vec<Value> = old["entries"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|entry| {
            fresh
                .remove(entry["name"].as_str().unwrap_or(""))
                .unwrap_or_else(|| entry.clone())
        })
        .collect();
    entries.extend(fresh.into_values());
    Ok(entries)
}

/// The names among `inherited` that a run of the corpus must clear
/// (`REPLAY_VARS`).
pub fn replay_vars(inherited: impl Iterator<Item = String>) -> Vec<String> {
    inherited
        .filter(|name| name.starts_with(REPLAY_VARS))
        .collect()
}

/// The process id a run folder's name ends with
/// (`YYYYMMDD-HHMMSS-PID`, `runtime::create_run_folder`).
pub fn run_pid(folder: &str) -> Option<u32> {
    let (_, pid) = folder.rsplit_once('-')?;
    pid.parse().ok()
}

/// The run folders, by name, that a playthrough's log names
/// (`transcript and recording: <folder>`): a chain's log names the folder
/// of each playthrough it ran.
pub fn named_runs(log: &str) -> Vec<String> {
    log.lines()
        .filter_map(|line| line.strip_prefix(RUN_LINE))
        .filter_map(|path| {
            let name = path.trim().trim_end_matches(['/', '\\']);
            let name = name.rsplit(['/', '\\']).next()?;
            (!name.is_empty()).then(|| name.to_string())
        })
        .collect()
}

/// How `known_unstable` names a recording: by its route and file name
/// (`star_forge_dark/inputs.kjkr`) when the run was a route of a chain,
/// because a chain names each route's run folder by the time of the run,
/// and else by its path in the entry's folder.
pub fn unstable_key(route: Option<&str>, path: &str) -> String {
    let file = path.rsplit('/').next().unwrap_or(path);
    route.map_or_else(|| path.to_string(), |route| format!("{route}/{file}"))
}

/// One cell of `kjk sim rates`: the step times at an entity count and a
/// rate, in microseconds.
#[derive(Debug, Clone, PartialEq)]
pub struct Cost {
    pub entities: u64,
    pub hz: u64,
    pub mean_us: f64,
    pub p99_us: f64,
    pub max_us: f64,
}

/// The cells of a `kjk sim rates` run, from its `facts.json`, or from a
/// manifest's `rates` object. Refused when there are none.
pub fn costs(facts: &Value) -> Result<Vec<Cost>, String> {
    let number = |cell: &Value, key: &str| {
        cell[key]
            .as_f64()
            .ok_or(format!("sim rates: a cell without {key}"))
    };
    let costs = facts["costs"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|cell| {
            Ok(Cost {
                entities: number(cell, "entities")? as u64,
                hz: number(cell, "hz")? as u64,
                mean_us: number(cell, "mean_us")?,
                p99_us: number(cell, "p99_us")?,
                max_us: number(cell, "max_us")?,
            })
        })
        .collect::<Result<Vec<_>, String>>()?;
    if costs.is_empty() {
        return Err("sim rates: no step costs in its facts".into());
    }
    Ok(costs)
}

/// The step times of the manifest (`base`) beside this build's (`now`),
/// one line a cell, with the change of the mean. A manifest recorded before
/// the step times were kept as numbers holds the lines `kjk sim rates`
/// printed, and those are shown as they are.
pub fn compare(base: &Value, now: &[Cost]) -> Vec<String> {
    if let Some(lines) = base.as_array() {
        let mut out = vec!["the manifest's (its printed lines):".to_string()];
        out.extend(
            lines
                .iter()
                .map(|line| format!("  {}", line.as_str().unwrap_or(""))),
        );
        out.push("this build's:".to_string());
        out.extend(now.iter().map(|cost| {
            format!(
                "  {} entities at {} Hz: mean {:.1}, p99 {:.1}, max {:.1}",
                cost.entities, cost.hz, cost.mean_us, cost.p99_us, cost.max_us
            )
        }));
        return out;
    }
    let mut out = vec![format!(
        "{:>8} {:>5} {:>17} {:>17} {:>17} {:>8}",
        "entities", "Hz", "mean (base/now)", "p99 (base/now)", "max (base/now)", "mean"
    )];
    let base = match costs(base) {
        Ok(base) => base,
        Err(error) => {
            out.insert(
                0,
                format!("the manifest's step times are not read: {error}"),
            );
            Vec::new()
        }
    };
    for cost in now {
        let was = base
            .iter()
            .find(|was| was.entities == cost.entities && was.hz == cost.hz);
        let pair = |base: Option<f64>, now: f64| match base {
            Some(base) => format!("{base:.1}/{now:.1}"),
            None => format!("-/{now:.1}"),
        };
        let change = was.map_or("-".to_string(), |was| {
            format!("{:+.1}%", (cost.mean_us / was.mean_us - 1.0) * 100.0)
        });
        out.push(format!(
            "{:>8} {:>5} {:>17} {:>17} {:>17} {:>8}",
            cost.entities,
            cost.hz,
            pair(was.map(|was| was.mean_us), cost.mean_us),
            pair(was.map(|was| was.p99_us), cost.p99_us),
            pair(was.map(|was| was.max_us), cost.max_us),
            change
        ));
    }
    out
}

/// `costs` as a manifest keeps them.
pub fn costs_json(command: &str, costs: &[Cost]) -> Value {
    serde_json::json!({
        "command": command,
        "costs": costs.iter().map(|cost| serde_json::json!({
            "entities": cost.entities,
            "hz": cost.hz,
            "mean_us": cost.mean_us,
            "p99_us": cost.p99_us,
            "max_us": cost.max_us,
        })).collect::<Vec<_>>(),
    })
}
