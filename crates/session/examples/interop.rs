//! Runs the checks of what mods hear and tell each other alone, without the game. The arguments
//! are the folder with the built modules of `samples/mods/bounty-prices`,
//! `samples/mods/dynamic-economy`, `samples/mods/faction-ledger` and
//! `samples/mods/stealth-takedown`, and the guests `relay`,
//! `broker`, `arbiter`, `warden`, `usher`, `throng` and `painter`:
//! `cargo run --release -p session --features probes --example interop -- FOLDER`
//!
//! With the name of a group after the folder, such as `screens`, only that group runs. The group
//! `fuel` measures times, so it runs only when it is named (experiment E11). A name that no group
//! has is an error.
//!
//! What the checks say is equal on every system. With `KJK_INTEROP_DIGESTS` it is also written
//! into that file, so that the workflow `wasm-determinism` can compare the systems.

use std::process::ExitCode;

fn main() -> ExitCode {
    let Some(folder) = std::env::args_os().nth(1).map(std::path::PathBuf::from) else {
        eprintln!("the folder with the modules is missing");
        return ExitCode::FAILURE;
    };
    sim::set_default_stage_plugins(combat_builtin::stage_plugins());
    let mut passed = true;
    let mut all = String::new();
    let modules = session::interop_probes::Modules {
        prices: folder.join("bounty_prices.wasm"),
        guilds: folder.join("faction_ledger.wasm"),
        relay: folder.join("relay.wasm"),
        broker: folder.join("broker.wasm"),
        arbiter: folder.join("arbiter.wasm"),
        warden: folder.join("warden.wasm"),
        usher: folder.join("usher.wasm"),
        throng: folder.join("throng.wasm"),
        painter: folder.join("painter.wasm"),
        economy: folder.join("dynamic_economy.wasm"),
    };
    let takedown = session::takedown_probes::Modules {
        rules: folder.join("stealth_takedown.wasm"),
        view: folder.join("stealth_takedown_view.wasm"),
    };
    let takedowns = || {
        session::takedown_probes::probes(&takedown, |level| {
            level.with_combat_modes(combat_builtin::combat_modes())
        })
    };
    let groups: [(&str, &dyn Fn() -> sim::probe::Checks); 11] = [
        ("events", &|| session::interop_probes::probes(&modules)),
        ("campaigns", &|| session::campaign_probes::probes(&modules)),
        ("factions", &|| session::faction_probes::probes(&modules)),
        ("interactions", &|| {
            session::interact_probes::probes(&modules)
        }),
        ("screens", &|| session::screen_probes::probes(&modules)),
        ("fifty", &|| session::throng_probes::probes(&modules)),
        ("takedowns", &takedowns),
        // What mods do with a campaign and with characters, with mods of native code.
        ("native campaigns", &sim_probes::mod_probes::probes),
        ("native interactions", &sim_probes::interact_probes::probes),
        ("native screens", &sim_probes::screen_probes::probes),
        ("fuel", &|| session::interop_probes::fuel_goal(&modules)),
    ];
    let only = std::env::args().nth(2);
    let is_group = |name: &str| groups.iter().any(|(group, _)| *group == name);
    if let Err(why) = sim::probe::all_fit(only.as_slice(), is_group) {
        eprintln!("{why}");
        return ExitCode::FAILURE;
    }
    let is_wanted = |name: &str| match only.as_deref() {
        Some(only) => only == name,
        None => name != "fuel",
    };
    let wanted = groups.iter().filter(|(name, _)| is_wanted(name));
    for (name, result) in wanted.flat_map(|(_, probes)| probes()) {
        let (word, said) = match &result {
            Ok(said) => ("pass", said),
            Err(why) => ("FAIL", why),
        };
        println!("  {word}  {name}: {said}");
        all += &format!("{word} {name}: {said}\n");
        passed &= result.is_ok();
    }
    if only.is_some() {
        return if passed {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        };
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
    match sim_probes::mod_probes::times() {
        Ok(said) => eprintln!("  {said}"),
        Err(why) => eprintln!("  the events and relations were not measured: {why}"),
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
