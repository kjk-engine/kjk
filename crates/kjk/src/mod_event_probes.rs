//! What mods hear and tell each other (`kjk sim probes --only "mod events"`), and what they do
//! with a campaign (`"mod campaigns"`): events with filters and limits, values and tables in
//! the save, services, conditions of conversations, systems, trades, prices and costs. The group
//! `"mod factions"` changes fame, ranks, duels and groups. The group `"mod interactions"` holds
//! characters in a move, makes them unconscious and hides them, and plays the sample Stealth
//! Takedowns. The group `"mod screens"` opens screens of mods for players and fills their
//! tables. The group `"mod vehicles"` drives vehicles whose handling a module works out, and
//! uses parts whose effect is in a module.
//!
//! The checks are `session::interop_probes`, `session::campaign_probes`,
//! `session::faction_probes`, `session::interact_probes`, `session::screen_probes`,
//! `session::takedown_probes`, `session::throng_probes`, `sim_probes::mod_probes`,
//! `sim_probes::interact_probes`, `sim_probes::screen_probes` and `vehicle_probes::mods`. They need the WASM
//! modules of the samples `bounty-prices`, `dynamic-economy`, `faction-ledger`,
//! `stealth-takedown`, `podracer`, `cloak` and `customs` and the test guests `relay`, `broker`, `arbiter`, `warden`, `usher`,
//! `throng`, `painter`, `mechanic`, `spotter` and `crowd` (`crates/wasm_host/guests`). This file builds
//! them. Without the Rust target `wasm32-unknown-unknown` each group says why its checks were
//! skipped. An installed game is not needed.

use std::path::{Path, PathBuf};

use std::process::ExitCode;
use std::sync::Arc;

use session::interop_probes::Modules;
use sim::action::Action;
use sim::probe::mod_game::Game;
use sim::probe::{Checks, check};

use crate::cli_mod::{ModTemplate, OutputFormat, exec_check, exec_new};
use crate::cli_mod_pkg::{PackCompression, exec_pack, exec_test};
use crate::cli_mod_wasm::{build, cargo_build, target_dir, target_ready};

const PRICES: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../samples/mods/bounty-prices/wasm"
);
const ECONOMY: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../samples/mods/dynamic-economy/wasm"
);
const BROKER: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../crates/wasm_host/guests/broker"
);
const ARBITER: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../crates/wasm_host/guests/arbiter"
);
const WARDEN: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../crates/wasm_host/guests/warden"
);
const USHER: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../crates/wasm_host/guests/usher"
);
const THRONG: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../crates/wasm_host/guests/throng"
);
const GUILDS: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../samples/mods/faction-ledger/wasm"
);
const PAINTER: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../crates/wasm_host/guests/painter"
);
const RELAY: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../crates/wasm_host/guests/relay"
);

const TAKEDOWN: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../samples/mods/stealth-takedown/wasm"
);
const TAKEDOWN_VIEW: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../samples/mods/stealth-takedown/view_wasm"
);
const RACER: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../samples/mods/podracer/wasm"
);
const CUSTOMS: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../samples/mods/customs/wasm"
);
const CUSTOMS_VIEW: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../samples/mods/customs/view_wasm"
);
const CLOAK: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../samples/mods/cloak/wasm");
const MECHANIC: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../crates/wasm_host/guests/mechanic"
);
const CROWD: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../crates/wasm_host/guests/crowd"
);
const SPOTTER: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../crates/wasm_host/guests/spotter"
);

fn built(id: &str, source: &str) -> Result<PathBuf, String> {
    let source = Path::new(source);
    cargo_build(source, &target_dir(id, source))
}

/// The checks of `of` with the built modules.
fn with_modules(of: fn(&Modules) -> Checks) -> Checks {
    if let Err(why) = target_ready(Path::new(PRICES)) {
        return vec![("modules", Ok(format!("{why}: skipped")))];
    }
    let modules = || {
        Ok(Modules {
            prices: built("bounty-prices", PRICES)?,
            guilds: built("faction-ledger", GUILDS)?,
            relay: built("relay", RELAY)?,
            broker: built("broker", BROKER)?,
            arbiter: built("arbiter", ARBITER)?,
            warden: built("warden", WARDEN)?,
            usher: built("usher", USHER)?,
            throng: built("throng", THRONG)?,
            painter: built("painter", PAINTER)?,
            economy: built("dynamic-economy", ECONOMY)?,
        })
    };
    match modules() {
        Ok(modules) => of(&modules),
        Err(why) => vec![("modules", Err(why))],
    }
}

pub fn events() -> Checks {
    with_modules(session::interop_probes::probes)
}

pub fn vehicles() -> Checks {
    if let Err(why) = target_ready(Path::new(RACER)) {
        return vec![("modules", Ok(format!("{why}: skipped")))];
    }
    let modules = || {
        Ok(vehicle_probes::mods::Modules {
            racer: built("podracer", RACER)?,
            cloak: built("cloak", CLOAK)?,
            customs: built("customs", CUSTOMS)?,
            customs_view: built("customs", CUSTOMS_VIEW)?,
            mechanic: built("mechanic", MECHANIC)?,
            crowd: built("crowd", CROWD)?,
            spotter: built("spotter", SPOTTER)?,
        })
    };
    match modules() {
        Ok(modules) => vehicle_probes::mods::probes(&modules, &[]),
        Err(why) => vec![("modules", Err(why))],
    }
}

/// The checks with mods of native code come first.
pub fn campaigns() -> Checks {
    let mut checks = ::sim_probes::mod_probes::probes();
    checks.extend(::sim_probes::guest_probes::probes());
    checks.extend(with_modules(session::campaign_probes::probes));
    checks.push(("the template of a script", script_template()));
    checks.push(("the template of a system", system_template()));
    checks.push(("kjk mod test plays the mod", tested()));
    checks
}

pub fn factions() -> Checks {
    with_modules(session::faction_probes::probes)
}

pub fn fifty() -> Checks {
    with_modules(session::throng_probes::probes)
}

/// The checks with a mod of native code come first.
pub fn screens() -> Checks {
    let mut checks = ::sim_probes::screen_probes::probes();
    checks.extend(with_modules(session::screen_probes::probes));
    checks
}

/// The checks with a mod of native code come first.
pub fn interactions() -> Checks {
    let mut checks = ::sim_probes::interact_probes::probes();
    checks.extend(with_modules(session::interact_probes::probes));
    checks.extend(takedowns());
    checks
}

fn takedowns() -> Checks {
    if let Err(why) = target_ready(Path::new(TAKEDOWN)) {
        return vec![(
            "the sample Stealth Takedowns",
            Ok(format!("{why}: skipped")),
        )];
    }
    let modules = || {
        Ok(session::takedown_probes::Modules {
            rules: built("stealth-takedown", TAKEDOWN)?,
            view: built("stealth-takedown", TAKEDOWN_VIEW)?,
        })
    };
    match modules() {
        Ok(modules) => session::takedown_probes::probes(&modules, |level| {
            level.with_combat_modes(combat_builtin::combat_modes())
        }),
        Err(why) => vec![("the sample Stealth Takedowns", Err(why))],
    }
}

/// A mod that `kjk mod new` made. Its folder goes away with it.
struct NewMod(PathBuf);

impl NewMod {
    fn new(template: ModTemplate) -> Result<Self, String> {
        let name = format!("kjk-new-{}-{}", template.as_str(), std::process::id());
        let folder = std::env::temp_dir().join(name);
        let _ = std::fs::remove_dir_all(&folder);
        match exec_new(&folder, template, "k1", Some("newmod"), None) {
            (ExitCode::SUCCESS, _) => Ok(Self(folder)),
            (_, why) => Err(why),
        }
    }

    /// What `kjk mod check --strict` says. A warning is an error there.
    fn checked(&self) -> Result<(), String> {
        match exec_check(&self.0, OutputFormat::Text, true) {
            (ExitCode::SUCCESS, _) => Ok(()),
            (_, why) => Err(why),
        }
    }

    /// A game with one player and the mod.
    fn game(&self) -> Result<Game, String> {
        let roots = std::slice::from_ref(&self.0);
        let mods = session::mod_hooks::opened(roots, &rules::RuleBook::defaults())?;
        Game::with_mods(1, Arc::new(mods))
    }
}

impl Drop for NewMod {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The last thing that went wrong in the code of the mod.
fn fault(game: &Game) -> Option<String> {
    let costs = game.world.mod_costs();
    (costs.into_iter()).find_map(|cost| cost.events.last_fault.or(cost.system.last_fault))
}

/// The party buys three blades for 110 credits each, and gets 10 credits back for each 100.
fn script_template() -> Result<String, String> {
    let new = NewMod::new(ModTemplate::Script)?;
    new.checked()?;
    let mut game = new.game()?;
    let store = game.store.0;
    let blade = game.give(store, "blade", 1, true)?;
    let mut credits = vec![game.credits(0)];
    game.open_store(game.players[0]);
    for _ in 0..3 {
        game.step([(0, Action::Buy { store, item: blade })]);
        // The answer to the trade comes on a later tick.
        game.steps(3);
        credits.push(game.credits(0));
    }
    check(
        credits == [1_000, 900, 800, 700] && fault(&game).is_none(),
        format!("The party has {credits:?} credits. {:?}", fault(&game)),
    )
}

/// `kjk mod test` plays the mod in a folder and in a package. It fails for a script that keeps a
/// number in a variable, because a loaded save does not bring that number back, for a script
/// that the game cannot load, and for one whose calls all fail.
fn tested() -> Result<String, String> {
    let new = NewMod::new(ModTemplate::Script)?;
    let test = |path: &Path| -> Result<(bool, serde_json::Value), String> {
        let (code, report) = exec_test(path, false, true, true, false, OutputFormat::Json);
        let report = serde_json::from_str(&report).map_err(|why| why.to_string())?;
        Ok((code == ExitCode::SUCCESS, report))
    };
    let is_called = |report: &serde_json::Value| {
        let checks = report["checks"].as_array();
        checks.is_some_and(|all| {
            all.len() == 2 && all.iter().all(|check| check["calls"].as_u64() > Some(0))
        })
    };
    let (is_good, good) = test(&new.0)?;
    let package = new.0.with_extension("kjkmod");
    let form = OutputFormat::Text;
    let packed = match exec_pack(&new.0, Some(&package), PackCompression::Store, None, form) {
        (ExitCode::SUCCESS, _) => test(&package),
        (_, why) => Err(why),
    };
    let _ = std::fs::remove_file(&package);
    let (is_packed_good, packed) = packed?;
    let written = |script: &str| {
        std::fs::write(new.0.join("scripts/main.rhai"), script).map_err(|why| why.to_string())?;
        test(&new.0)
    };
    let (is_forgetful_good, forgetful) =
        written("let heard = 0;\nfn on_event(ctx) { heard += 1; kv_set(\"heard\", heard); }\n")?;
    let (is_broken_good, broken) = written("fn on_event(ctx) {")?;
    // Every call fails in the same way, so the states are equal.
    let (is_failing_good, failing) = written("fn on_event(ctx) { throw \"no\"; }\n")?;
    // Only some of the calls for events fail, for example those that need a fact.
    let (is_partly_good, partly) = written(
        "fn on_event(ctx) {\n    let heard = kv_get(\"heard\");\n    kv_set(\"heard\", if heard == () { 1 } else { heard + 1 });\n    if ctx.tick % 20 == 0 { throw \"no\"; }\n}\n",
    )?;
    let has_faults = partly["checks"][0]["failed_calls"].as_u64() > Some(0);
    let failed = |report: &serde_json::Value| report["diagnostics"].as_array().map(Vec::len);
    check(
        is_good
            && is_called(&good)
            && is_packed_good
            && is_called(&packed)
            && !is_forgetful_good
            && failed(&forgetful) == Some(2)
            && !is_broken_good
            && failed(&broken) == Some(2)
            && !is_failing_good
            && failed(&failing) == Some(2)
            && is_partly_good
            && has_faults,
        format!(
            "The template: {}. Packed: {}. A script that keeps a number in a variable: {}. A script with a mistake: {}. A script that always fails: {}. A script that fails for some events: {}",
            good["checks"],
            packed["checks"],
            forgetful["diagnostics"],
            broken["diagnostics"],
            failing["diagnostics"],
            partly["checks"]
        ),
    )
}

/// Runs the three-shops scenario on the scaffolded `ModTemplate::System` mod in `new`.
fn run_system_shops(new: &NewMod, label: &str) -> Result<String, String> {
    let mut game = new.game().map_err(|why| format!("{label}: {why}"))?;
    let start = game.credits(0);
    game.step([(0, Action::SkipTime { seconds: 3_600 })]);
    // Ten seconds of play and an hour of the clock.
    game.steps(1_250);
    let waits = game.credits(0);
    let mut enter = || {
        let player = Some(game.players[0]);
        game.tell(
            "module.entered",
            &[("module", "other_area")],
            [player, None],
        );
        game.steps(3);
        game.credits(0)
    };
    let (paid, again) = (enter(), enter());
    check(
        [waits, paid, again] == [start, start + 360, start + 360] && fault(&game).is_none(),
        format!(
            "{label}: The party has {start} credits, {waits} after an hour, {paid} in the next area and {again} in the one after it. {:?}",
            fault(&game)
        ),
    )
}

/// The three shops earn 360 credits in an hour, and the party gets them when it comes into an
/// area. Verifies the committed prebuilt `system.wasm` directly before rebuilding from source.
fn system_template() -> Result<String, String> {
    let new = NewMod::new(ModTemplate::System)?;
    let prebuilt_path = new.0.join("system.wasm");
    let prebuilt_len = std::fs::metadata(&prebuilt_path)
        .map_err(|why| format!("prebuilt {} missing: {why}", prebuilt_path.display()))?
        .len();
    if prebuilt_len == 0 {
        return Err(format!("prebuilt {} is empty", prebuilt_path.display()));
    }
    // Validate and run the committed prebuilt `system.wasm` BEFORE `build()` overwrites it,
    // so stale or invalid committed bytes fail this probe immediately.
    new.checked()
        .map_err(|why| format!("prebuilt system.wasm failed check: {why}"))?;
    let prebuilt = run_system_shops(&new, "prebuilt system.wasm")?;

    if let Err(why) = target_ready(Path::new(PRICES)) {
        return Ok(format!("{prebuilt}; rebuild skipped ({why})"));
    }
    build(&new.0)?;
    new.checked()
        .map_err(|why| format!("rebuilt system.wasm failed check: {why}"))?;
    let rebuilt = run_system_shops(&new, "rebuilt system.wasm")?;
    Ok(format!("{prebuilt}; {rebuilt}"))
}
