//! `kjk golden list` and `kjk golden run`: executes Golden KOTOR Scenarios
//! (`data/golden/*.toml`) against real KOTOR 1 / TSL installs via headless
//! `kjk play`, evaluates all `[[expect]]` JSON-pointer assertions against the
//! emitted `<dump>.json` files, and writes `report.json` + `SUMMARY.md`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command as ProcessCommand, ExitCode, Stdio};
use std::time::{Duration, Instant};

use fmt_odyssey::ResType;
use fmt_odyssey::twoda::TwoDa;
use golden::report::{Outcome, SuiteReport};
use golden::scenario::{self, Scenario};
use serde_json::Value;
use vfs::{Discovery, Game};

const SCENARIO_TIMEOUT: Duration = Duration::from_secs(180);

pub fn list() -> ExitCode {
    let scenarios = match load_scenarios() {
        Ok(s) => s,
        Err(e) => {
            eprintln!("golden list: {e}");
            return ExitCode::FAILURE;
        }
    };
    if scenarios.is_empty() {
        outln!("No golden scenarios found under data/golden/");
        return ExitCode::SUCCESS;
    }
    for s in scenarios {
        outln!(
            "{:<24} games=[{}] tiers=[{}]  {}",
            s.name,
            s.games.join(","),
            s.tiers.join(","),
            s.title
        );
    }
    ExitCode::SUCCESS
}

pub fn run(
    discovery: &Discovery,
    target_game: &str,
    only: Option<&str>,
    keep: bool,
    json_out: bool,
) -> ExitCode {
    let scenarios = match load_scenarios() {
        Ok(s) => s,
        Err(e) => {
            eprintln!("golden run: {e}");
            return ExitCode::FAILURE;
        }
    };
    let filter: Option<Vec<String>> = only.map(|raw| {
        raw.split(',')
            .map(|s| s.trim().to_ascii_lowercase())
            .filter(|s| !s.is_empty())
            .collect()
    });
    let games_wanted: Vec<&str> = match target_game.to_ascii_lowercase().as_str() {
        "k1" => vec!["k1"],
        "tsl" | "k2" => vec!["tsl"],
        "all" => vec!["k1", "tsl"],
        other => {
            eprintln!("golden run: unknown game `{other}` (use k1, tsl, or all)");
            return ExitCode::from(2);
        }
    };

    let exe = match std::env::current_exe() {
        Ok(p) => p,
        Err(e) => {
            eprintln!("golden run: cannot locate current executable: {e}");
            return ExitCode::FAILURE;
        }
    };

    let mut tables_cache: BTreeMap<String, Result<InstallTables, String>> = BTreeMap::new();
    let mut report = SuiteReport::default();

    for scenario in &scenarios {
        if let Some(ref only_list) = filter
            && !only_list
                .iter()
                .any(|f| scenario.name.to_ascii_lowercase().contains(f))
        {
            continue;
        }
        if !scenario.tiers.iter().any(|t| t == "install") {
            continue;
        }
        for &game_key in &games_wanted {
            if !scenario.games.iter().any(|g| g == game_key) {
                continue;
            }
            let Some(stage) = scenario.stages.get(game_key) else {
                report.outcomes.push(Outcome {
                    name: scenario.name.clone(),
                    game: game_key.to_string(),
                    tier: "install".to_string(),
                    passed: false,
                    skipped: Some(format!("no [stage.{game_key}] section")),
                    failures: Vec::new(),
                });
                continue;
            };
            let tables = tables_cache
                .entry(game_key.to_string())
                .or_insert_with(|| load_tables(discovery, game_key));
            let tables = match tables {
                Ok(t) => t,
                Err(reason) => {
                    report.outcomes.push(Outcome {
                        name: scenario.name.clone(),
                        game: game_key.to_string(),
                        tier: "install".to_string(),
                        passed: false,
                        skipped: Some(reason.clone()),
                        failures: Vec::new(),
                    });
                    continue;
                }
            };
            let outcome = run_one(&exe, scenario, game_key, stage, tables, keep);
            if !json_out {
                let tag = if let Some(ref why) = outcome.skipped {
                    format!("SKIP ({why})")
                } else if outcome.passed {
                    "PASS".to_string()
                } else {
                    format!("FAIL ({} errors)", outcome.failures.len())
                };
                outln!("[{tag}] {} ({game_key})", outcome.name);
                for f in &outcome.failures {
                    outln!("    - {f}");
                }
            }
            report.outcomes.push(outcome);
        }
    }

    if json_out {
        if let Ok(text) = serde_json::to_string_pretty(&report) {
            outln!("{text}");
        }
    } else {
        let out_dir = PathBuf::from("kjk-artifacts").join("golden");
        let _ = std::fs::create_dir_all(&out_dir);
        if let Ok(json) = serde_json::to_string_pretty(&report) {
            let _ = std::fs::write(out_dir.join("report.json"), json);
        }
        let _ = std::fs::write(out_dir.join("SUMMARY.md"), report.summary_md());
        let passed = report.outcomes.iter().filter(|o| o.passed).count();
        let skipped = report
            .outcomes
            .iter()
            .filter(|o| o.skipped.is_some())
            .count();
        let failed = report
            .outcomes
            .iter()
            .filter(|o| !o.passed && o.skipped.is_none())
            .count();
        outln!(
            "\nGolden summary: {passed} passed, {failed} failed, {skipped} skipped (wrote {})",
            out_dir.join("SUMMARY.md").display()
        );
    }

    if report.any_failed() {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

struct InstallTables {
    spells: Option<TwoDa>,
    feats: Option<TwoDa>,
    traps: Option<TwoDa>,
}

impl InstallTables {
    fn lookup(&self, kind: &str, label: &str) -> Option<usize> {
        let table = match kind {
            "spell" => self.spells.as_ref()?,
            "feat" => self.feats.as_ref()?,
            "trap" => self.traps.as_ref()?,
            _ => return None,
        };
        table.find("label", label)
    }
}

fn load_tables(discovery: &Discovery, game_key: &str) -> Result<InstallTables, String> {
    let game = match game_key {
        "k1" => Game::Kotor1,
        "tsl" => Game::Kotor2,
        _ => return Err(format!("unknown game {game_key}")),
    };
    let install = kjk_game::installs::open(discovery, game)
        .map_err(|e| format!("{game_key} not installed: {e}"))?;
    let resolver = install
        .resolver(None)
        .map_err(|e| format!("{game_key} resolver error: {e}"))?;
    let load_2da = |name: &str| {
        let bytes = resolver.read(name, ResType::TWO_DA)?;
        TwoDa::parse(&bytes).ok()
    };
    Ok(InstallTables {
        spells: load_2da("spells"),
        feats: load_2da("feat"),
        traps: load_2da("traps"),
    })
}

fn run_one(
    exe: &Path,
    scenario: &Scenario,
    game_key: &str,
    stage: &scenario::Stage,
    tables: &InstallTables,
    keep: bool,
) -> Outcome {
    let raw_script = format!(
        "{}\n{}\nquit\n",
        scenario.prelude.trim(),
        scenario.steps.trim()
    );
    let expanded = match scenario::expand_placeholders(&raw_script, |k, lbl| tables.lookup(k, lbl))
    {
        Ok(s) => s,
        Err(e) => {
            return Outcome {
                name: scenario.name.clone(),
                game: game_key.to_string(),
                tier: "install".to_string(),
                passed: false,
                skipped: None,
                failures: vec![format!("placeholder expansion failed ({game_key}): {e}")],
            };
        }
    };
    let cmds = expanded
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .collect::<Vec<_>>()
        .join("; ");

    if let Some(ref profile) = stage.profile
        && !Path::new(profile).exists()
    {
        return Outcome {
            name: scenario.name.clone(),
            game: game_key.to_string(),
            tier: "install".to_string(),
            passed: false,
            skipped: Some(format!("missing profile `{profile}`")),
            failures: Vec::new(),
        };
    }

    let mut cmd = ProcessCommand::new(exe);
    cmd.arg("play")
        .arg("--stage")
        .arg(&stage.module)
        .arg("--headless")
        .arg("--size")
        .arg("1280x720")
        .arg("--cmds")
        .arg(&cmds)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(ref arrive) = stage.arrive {
        cmd.arg("--arrive").arg(arrive);
    }
    if let Some(ref at) = stage.at {
        cmd.arg("--at").arg(at);
    }
    if let Some(ref class) = stage.class {
        cmd.arg("--class").arg(class);
    }
    if let Some(ref profile) = stage.profile {
        cmd.arg("--profile").arg(profile);
    }
    for tag in &stage.hostile {
        cmd.arg("--hostile").arg(tag);
    }
    for tag in &stage.ally {
        cmd.arg("--ally").arg(tag);
    }

    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            return Outcome {
                name: scenario.name.clone(),
                game: game_key.to_string(),
                tier: "install".to_string(),
                passed: false,
                skipped: None,
                failures: vec![format!("failed to spawn child: {e}")],
            };
        }
    };

    let started = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Ok(status),
            Ok(None) => {
                if started.elapsed() > SCENARIO_TIMEOUT {
                    let _ = child.kill();
                    let _ = child.wait();
                    break Err("scenario timed out after 180s".to_string());
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(e) => break Err(format!("wait error: {e}")),
        }
    };

    let output = child.wait_with_output().ok();
    let combined_log = output.as_ref().map_or_else(String::new, |o| {
        format!(
            "{}\n{}",
            String::from_utf8_lossy(&o.stdout),
            String::from_utf8_lossy(&o.stderr)
        )
    });

    if combined_log.contains("no suitable GPU") || combined_log.contains("refuse software adapter")
    {
        return Outcome {
            name: scenario.name.clone(),
            game: game_key.to_string(),
            tier: "install".to_string(),
            passed: false,
            skipped: Some("no GPU adapter".to_string()),
            failures: Vec::new(),
        };
    }

    let run_dir = crate::run_folder::run_folder(&combined_log);

    match status {
        Err(msg) => {
            if !keep && let Some(ref dir) = run_dir {
                let _ = std::fs::remove_dir_all(dir);
            }
            return Outcome {
                name: scenario.name.clone(),
                game: game_key.to_string(),
                tier: "install".to_string(),
                passed: false,
                skipped: None,
                failures: vec![msg],
            };
        }
        Ok(st) if !st.success() => {
            let tail: Vec<String> = combined_log
                .lines()
                .rev()
                .take(20)
                .map(str::to_string)
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect();
            if !keep && let Some(ref dir) = run_dir {
                let _ = std::fs::remove_dir_all(dir);
            }
            return Outcome {
                name: scenario.name.clone(),
                game: game_key.to_string(),
                tier: "install".to_string(),
                passed: false,
                skipped: None,
                failures: vec![
                    format!("child exited with {st}"),
                    format!("tail:\n{}", tail.join("\n")),
                ],
            };
        }
        Ok(_) => {}
    }

    let Some(dir) = run_dir else {
        return Outcome {
            name: scenario.name.clone(),
            game: game_key.to_string(),
            tier: "install".to_string(),
            passed: false,
            skipped: None,
            failures: vec!["could not find run folder in child log".to_string()],
        };
    };

    let mut dumps: BTreeMap<String, Value> = BTreeMap::new();
    if let Ok(entries) = std::fs::read_dir(&dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) == Some("json")
                && let Some(stem) = path.file_stem().and_then(|s| s.to_str())
                && let Ok(text) = std::fs::read_to_string(&path)
                && let Ok(val) = serde_json::from_str::<Value>(&text)
            {
                dumps.insert(stem.to_string(), val);
            }
        }
    }

    let failures = scenario::evaluate(scenario, game_key, &dumps);
    if !keep && failures.is_empty() {
        let _ = std::fs::remove_dir_all(&dir);
    }

    Outcome {
        name: scenario.name.clone(),
        game: game_key.to_string(),
        tier: "install".to_string(),
        passed: failures.is_empty(),
        skipped: None,
        failures,
    }
}

fn load_scenarios() -> Result<Vec<Scenario>, String> {
    let dir = Path::new("data/golden");
    if !dir.exists() {
        return Ok(Vec::new());
    }
    let mut paths: Vec<PathBuf> = std::fs::read_dir(dir)
        .map_err(|e| format!("reading {}: {e}", dir.display()))?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("toml"))
        .collect();
    paths.sort();
    let mut out = Vec::with_capacity(paths.len());
    for path in paths {
        out.push(scenario::load(&path)?);
    }
    Ok(out)
}
