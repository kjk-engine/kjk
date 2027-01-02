//! Runs the checks of vehicles that the WASM modules of mods work on, without the game. The
//! argument is the folder with the built modules of `samples/mods/{podracer,cloak,customs}` and
//! the guests `mechanic`, `spotter` and `crowd`. Words after the folder choose the checks whose
//! names have one of them, and the word `costs` measures times too:
//! `cargo run --release -p vehicle_probes --features mods --example mods -- FOLDER [WORD...]`
//! With words, only the checks run whose names contain one of them. A word that is in no name is
//! an error. The word `fuel` measures how long a unit of fuel takes, and runs nothing else
//! (experiment E11).
//!
//! What the checks say is equal on every system. With `KJK_VEHICLE_MOD_DIGESTS` it is also
//! written into that file, so that the workflow `wasm-determinism` can compare the systems.

use std::path::PathBuf;
use std::process::ExitCode;

use vehicle_probes::mods;

fn main() -> ExitCode {
    vehicle_probes::begin();
    let Some(folder) = std::env::args_os().nth(1).map(PathBuf::from) else {
        eprintln!("the folder with the modules is missing");
        return ExitCode::FAILURE;
    };
    let only: Vec<String> = std::env::args().skip(2).collect();
    let modules = mods::Modules {
        racer: folder.join("podracer.wasm"),
        cloak: folder.join("cloak.wasm"),
        customs: folder.join("customs.wasm"),
        customs_view: folder.join("customs_view.wasm"),
        mechanic: folder.join("mechanic.wasm"),
        crowd: folder.join("crowd.wasm"),
        spotter: folder.join("spotter.wasm"),
    };
    let mut passed = true;
    let mut all = String::new();
    let checks = match only.as_slice() {
        [word] if word == "fuel" => mods::fuel_goal(&modules),
        only => mods::probes(&modules, only),
    };
    for (name, result) in checks {
        let (word, said) = match &result {
            Ok(said) => ("pass", said),
            Err(why) => ("FAIL", why),
        };
        println!("  {word}  {name}: {said}");
        all += &format!("{word} {name}: {said}\n");
        passed &= result.is_ok();
    }
    // A time is different in each run, so it is no part of what the systems compare.
    if only.is_empty() || only.iter().any(|word| word == "costs") {
        match mods::cost_of_driving(&modules) {
            Ok(said) => eprintln!("  {said}"),
            Err(why) => eprintln!("  the driving was not measured: {why}"),
        }
        match mods::cost_of_crowd(&modules) {
            Ok(said) => eprintln!("  {said}"),
            Err(why) => eprintln!("  the battle was not measured: {why}"),
        }
    }
    if let Some(file) = std::env::var_os("KJK_VEHICLE_MOD_DIGESTS")
        && let Err(why) = std::fs::write(&file, all)
    {
        eprintln!("{}: {why}", std::path::Path::new(&file).display());
        return ExitCode::FAILURE;
    }
    if passed {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
