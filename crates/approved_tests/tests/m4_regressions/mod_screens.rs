//! The screens of mods (`kjk.view_tables@1`): who has one open, the rows of its tables, and what
//! the mod hears of the player.

/// The checks of `sim_probes::screen_probes`. The mod there is native code, so they need neither the
/// script engine nor the WASM host. `kjk sim probes --only "mod screens"` runs them too,
/// together with those of a script, of the modules and of the samples Dynamic Economy and Faction
/// Ledger. `ui_probes::probes::mod_screen` checks what the player sees.
#[test]
fn players_use_the_screens_of_mods() {
    approved_tests::init_stage_plugins();
    let checks = sim_probes::screen_probes::probes();
    assert_eq!(checks.len(), 11);
    let wrong: Vec<String> = checks
        .into_iter()
        .filter_map(|(name, result)| Some(format!("{name}: {}", result.err()?)))
        .collect();
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
