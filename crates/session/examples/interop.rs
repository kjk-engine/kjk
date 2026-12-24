//! Runs the checks of what mods hear and tell each other alone, without the game. The arguments
//! are the built modules of `samples/mods/bounty-prices` and `crates/wasm_host/guests/relay`:
//! `cargo run --release -p session --features probes --example interop -- PRICES.wasm RELAY.wasm`
//!
//! What the checks say is equal on every system. With `KJK_INTEROP_DIGESTS` it is also written
//! into that file, so that the workflow `wasm-determinism` can compare the systems.

use std::process::ExitCode;

fn main() -> ExitCode {
    let mut paths = std::env::args_os().skip(1).map(std::path::PathBuf::from);
    let (Some(prices), Some(relay)) = (paths.next(), paths.next()) else {
        eprintln!("the paths of the two modules are missing");
        return ExitCode::FAILURE;
    };
    let mut passed = true;
    let mut all = String::new();
    for (name, result) in
        session::interop_probes::probes(&session::interop_probes::Modules { prices, relay })
    {
        let (word, said) = match &result {
            Ok(said) => ("pass", said),
            Err(why) => ("FAIL", why),
        };
        println!("  {word}  {name}: {said}");
        all += &format!("{word} {name}: {said}\n");
        passed &= result.is_ok();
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
