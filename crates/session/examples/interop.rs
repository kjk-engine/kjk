//! Runs the checks of what mods hear and tell each other alone, without the game. The arguments
//! are the folder with the built modules of `samples/mods/bounty-prices`,
//! `samples/mods/dynamic-economy` and the guests `relay`, `broker` and `arbiter`:
//! `cargo run --release -p session --features probes --example interop -- FOLDER`
//!
//! What the checks say is equal on every system. With `KJK_INTEROP_DIGESTS` it is also written
//! into that file, so that the workflow `wasm-determinism` can compare the systems.

use std::process::ExitCode;

fn main() -> ExitCode {
    let Some(folder) = std::env::args_os().nth(1).map(std::path::PathBuf::from) else {
        eprintln!("the folder with the modules is missing");
        return ExitCode::FAILURE;
    };
    let mut passed = true;
    let mut all = String::new();
    let modules = session::interop_probes::Modules {
        prices: folder.join("bounty_prices.wasm"),
        relay: folder.join("relay.wasm"),
        broker: folder.join("broker.wasm"),
        arbiter: folder.join("arbiter.wasm"),
        economy: folder.join("dynamic_economy.wasm"),
    };
    let mut checks = session::interop_probes::probes(&modules);
    checks.extend(session::campaign_probes::probes(&modules));
    checks.extend(session::faction_probes::probes(&modules));
    // What mods do with a campaign, with mods of native code.
    checks.extend(sim::mod_probes::probes());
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
    match session::campaign_probes::cost_of_scan(&modules) {
        Ok(said) => eprintln!("  {said}"),
        Err(why) => eprintln!("  the scan was not measured: {why}"),
    }
    match session::campaign_probes::cost_of_fuel(&modules) {
        Ok(said) => eprintln!("  {said}"),
        Err(why) => eprintln!("  the fuel was not measured: {why}"),
    }
    match session::interop_probes::cost_of_samples(&modules) {
        Ok(said) => eprintln!("  {said}"),
        Err(why) => eprintln!("  the samples were not measured: {why}"),
    }
    if let Some(file) = std::env::var_os("KJK_INTEROP_DIGESTS")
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
