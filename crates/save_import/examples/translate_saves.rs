//! Translates every original KOTOR or KOTOR 2 save under some folders and
//! writes each save's import report to an output folder. It prints the
//! known mods each install has, how long each save took, and a count of
//! each refusal and each kind of fact. For each folder given, it prints how
//! many of its saves show each set of known mods, and how many of them the
//! import refused.
//!
//! `cargo run --release -p save_import --example translate_saves -- <out> <folder>...`
//!
//! A save folder is a folder with `GLOBALVARS.res`, `PARTYTABLE.res`,
//! `savenfo.res` or `SAVEGAME.sav` in it. The tool only reads the saves.
//! It finds the games' installs as kjk does, from the `KJK_*` environment
//! variables and then the usual install folders.

use std::collections::BTreeMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use save_import::mods::Fingerprint;
use save_import::{Install, Refusal, Report};
use vfs::Game;

/// The files that make a folder a save folder, in lowercase.
const SAVE_FILES: [&str; 4] = [
    "globalvars.res",
    "partytable.res",
    "savenfo.res",
    "savegame.sav",
];

/// Every save folder under `root`, `root` itself included, sorted.
fn save_folders(root: &Path, found: &mut Vec<PathBuf>) {
    let Ok(listing) = std::fs::read_dir(root) else {
        return;
    };
    let mut is_save = false;
    let mut inner = Vec::new();
    for entry in listing.flatten() {
        let path = entry.path();
        if path.is_dir() {
            inner.push(path);
        } else if SAVE_FILES.contains(&entry.file_name().to_string_lossy().to_lowercase().as_str())
        {
            is_save = true;
        }
    }
    if is_save {
        found.push(root.to_path_buf());
    }
    inner.sort();
    for folder in inner {
        save_folders(&folder, found);
    }
}

/// The name of a fact's or a refusal's kind: its debug text up to the
/// first space or bracket.
fn kind(debug: String) -> String {
    debug
        .split([' ', '(', '{'])
        .next()
        .unwrap_or("")
        .to_string()
}

fn main() {
    let args: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    let Some((out, roots)) = args.split_first() else {
        eprintln!("usage: translate_saves <out folder> <save folder>...");
        std::process::exit(2);
    };
    std::fs::create_dir_all(out).expect("create the output folder");
    let discovery = vfs::discover(|name| std::env::var(name).ok());
    let installs: Vec<(Game, Result<Install, String>)> = [Game::Kotor1, Game::Kotor2]
        .into_iter()
        .map(|game| {
            let started = Instant::now();
            let install = Install::open(&discovery, game);
            println!(
                "{game:?} install: {} in {} ms",
                if install.is_ok() { "read" } else { "missing" },
                started.elapsed().as_millis()
            );
            if let Ok(install) = &install {
                print_mods("  ", &install.fingerprint());
            }
            (game, install)
        })
        .collect();

    let mut saves = Vec::new();
    let mut of_root = Vec::new();
    for (number, root) in roots.iter().enumerate() {
        save_folders(root, &mut saves);
        of_root.resize(saves.len(), number);
    }
    // For each folder given, how many saves show each set of known mods,
    // and how many the import refused.
    let mut tallies: Vec<(BTreeMap<String, usize>, usize)> = vec![Default::default(); roots.len()];

    let mut index = String::new();
    let mut kinds: BTreeMap<String, usize> = BTreeMap::new();
    let mut refusals: BTreeMap<String, usize> = BTreeMap::new();
    let mut times: Vec<(Duration, usize)> = Vec::new();
    let mut panics = 0;
    let mut unread = 0;
    for (number, path) in saves.iter().enumerate() {
        let started = Instant::now();
        let report = match fmt_odyssey::save::read_path(path) {
            Err(error) => {
                unread += 1;
                format!("The save could not be read. {error}\n")
            }
            Ok(save) => {
                let outcome = catch_unwind(AssertUnwindSafe(|| {
                    let mut report = Report::default();
                    match save_import::game_of(&save) {
                        Err(refusal) => {
                            report.refusal = Some(refusal);
                            (report, None)
                        }
                        Ok(game) => {
                            let install = installs
                                .iter()
                                .find(|(of, _)| *of == game)
                                .map(|(_, install)| install);
                            match install {
                                Some(Ok(install)) => {
                                    let translation = save_import::translate(&save, install);
                                    (translation.report, Some(translation.mods.save))
                                }
                                Some(Err(why)) => {
                                    report.refusal = Some(Refusal::Broken {
                                        part: "the install".into(),
                                        why: why.clone(),
                                    });
                                    (report, None)
                                }
                                None => unreachable!("both games' installs are opened"),
                            }
                        }
                    }
                }));
                match outcome {
                    Err(_) => {
                        panics += 1;
                        "The translation panicked.\n".to_string()
                    }
                    Ok((report, mods)) => {
                        let tally = &mut tallies[of_root[number]];
                        if let Some(refusal) = &report.refusal {
                            *refusals.entry(kind(format!("{refusal:?}"))).or_default() += 1;
                            tally.1 += 1;
                        }
                        let mods = mods.unwrap_or_else(Fingerprint::default);
                        let names = match mods.names() {
                            names if names.is_empty() => "no known mod".to_string(),
                            names => names.join(" and "),
                        };
                        *tally.0.entry(names).or_default() += 1;
                        for fact in &report.facts {
                            *kinds.entry(kind(format!("{fact:?}"))).or_default() += 1;
                        }
                        let mut evidence = String::new();
                        for found in &mods.mods {
                            evidence.push_str(&format!("  {}\n", found.evidence()));
                        }
                        format!(
                            "{}: {}\n\nThe known mods of the save's game:\n{evidence}\n{report}",
                            report.game.unwrap_or("?"),
                            path.display()
                        )
                    }
                }
            }
        };
        let took = started.elapsed();
        times.push((took, number));
        index.push_str(&format!(
            "{number:04}\t{}\t{}\n",
            took.as_millis(),
            path.display()
        ));
        std::fs::write(out.join(format!("{number:04}.txt")), report).expect("write a report");
    }
    std::fs::write(out.join("index.tsv"), index).expect("write the index");

    println!(
        "{} saves, {unread} not read, {panics} panicked",
        saves.len()
    );
    for (root, (mods, refused)) in roots.iter().zip(&tallies) {
        println!("{}: {refused} refused", root.display());
        for (names, count) in mods {
            println!("  {names}: {count}");
        }
    }
    println!("Refusals:");
    for (name, count) in &refusals {
        println!("  {name}: {count}");
    }
    println!("Facts:");
    for (name, count) in &kinds {
        println!("  {name}: {count}");
    }
    times.sort();
    if let (Some(first), Some(last)) = (times.first(), times.last()) {
        let total: Duration = times.iter().map(|(took, _)| *took).sum();
        println!(
            "Times: least {} ms, median {} ms, most {} ms (save {:04}), total {} s",
            first.0.as_millis(),
            times[times.len() / 2].0.as_millis(),
            last.0.as_millis(),
            last.1,
            total.as_secs_f32()
        );
    }
}

/// Prints each known mod of `mods` and its evidence on a line of its own.
fn print_mods(indent: &str, mods: &Fingerprint) {
    if mods.mods.is_empty() {
        println!("{indent}no known mod");
    }
    for found in &mods.mods {
        println!("{indent}{}", found.evidence());
    }
}
