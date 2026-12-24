//! What mods hear and tell each other (`kjk sim probes --only "mod events"`): events with
//! filters and limits, values in the save, services, conditions of conversations and costs.
//!
//! The checks are `session::interop_probes`. They need two WASM modules: the one of the sample
//! `samples/mods/bounty-prices` and the test guest `relay` (`crates/wasm_host/guests`). This
//! file builds them. Without the Rust target `wasm32-unknown-unknown` the group has one check
//! that says why the others were skipped. An installed game is not needed.

use std::path::{Path, PathBuf};

use session::interop_probes::Modules;
use sim::probe::Checks;

use crate::cli_mod_wasm::{cargo_build, target_dir, target_ready};

const PRICES: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../samples/mods/bounty-prices/wasm"
);
const RELAY: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../crates/wasm_host/guests/relay"
);

fn built(id: &str, source: &str) -> Result<PathBuf, String> {
    let source = Path::new(source);
    cargo_build(source, &target_dir(id, source))
}

pub fn probes() -> Checks {
    if let Err(why) = target_ready(Path::new(PRICES)) {
        return vec![("modules", Ok(format!("{why}: skipped")))];
    }
    let modules = built("bounty-prices", PRICES).and_then(|prices| {
        let relay = built("relay", RELAY)?;
        Ok(Modules { prices, relay })
    });
    match modules {
        Ok(modules) => session::interop_probes::probes(&modules),
        Err(why) => vec![("modules", Err(why))],
    }
}
