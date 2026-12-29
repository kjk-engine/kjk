//! FSR's context is destroyed once the player leaves FSR (issue 1220), which
//! `kjk sim probes --only "fsr context"` also checks.

#[cfg(feature = "rig")]
#[test]
fn context_let_go_after_leaving_fsr() {
    let checks = kjk_game::fsr_release_probes();
    assert!(checks.len() >= 7, "only {} checks", checks.len());
    let failed: Vec<_> = checks
        .into_iter()
        .filter_map(|(name, result)| result.err().map(|why| (name, why)))
        .collect();
    assert!(failed.is_empty(), "failed: {failed:?}");
}
