//! What mods do to characters (`kjk.interact@1`): moves of two characters, unconscious
//! characters, stealth, noise and blows, in real-time combat.

/// The checks of `sim_probes::interact_probes`. The mod there is native code, so they need neither the
/// script engine nor the WASM host. `kjk sim probes --only "mod interactions"` runs them too,
/// together with those of a script, of a module and of the sample Stealth Takedowns.
#[test]
fn mods_hold_and_faint_characters() {
    approved_tests::init_stage_plugins();
    let checks = sim_probes::interact_probes::probes();
    assert_eq!(checks.len(), 10);
    let wrong: Vec<String> = checks
        .into_iter()
        .filter_map(|(name, result)| Some(format!("{name}: {}", result.err()?)))
        .collect();
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
