//! The shortcuts that make battles of many ships fast change nothing in a battle.

use sim::probe::Checks;

/// Fails with the text of every check that did not pass.
fn all_pass(checks: Checks) {
    let failed: Vec<String> = checks
        .into_iter()
        .filter_map(|(name, result)| Some(format!("{name}: {}", result.err()?)))
        .collect();
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}

/// The search for close hulls finds the same ones as a test of every hull. A battle in which
/// the game keeps what it knows about the parts of the ships has the same worlds as one in
/// which it works them out in every tick. A pilot knows the nearest missile behind the ship.
#[test]
fn the_shortcuts_of_large_battles_change_nothing() {
    all_pass(vehicle_probes::large_battles::probes());
}
