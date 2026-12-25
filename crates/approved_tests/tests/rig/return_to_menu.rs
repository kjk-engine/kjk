//! Approved rig tests for in-process return to the main menu (`session_flow`).

#[test]
fn in_process_return_to_menu_probes() {
    let checks = kjk_game::session_flow::return_to_menu_probes();
    for (name, result) in &checks {
        match result {
            Ok(detail) => println!("ok   {name}: {detail}"),
            Err(detail) => println!("FAIL {name}: {detail}"),
        }
    }
    let failed: Vec<&str> = checks
        .iter()
        .filter(|(_, result)| result.is_err())
        .map(|(name, _)| *name)
        .collect();
    assert!(checks.len() >= 2, "return-to-menu probes went missing");
    assert!(
        failed.is_empty(),
        "return-to-menu probes failed: {failed:?}"
    );
}

#[test]
fn cross_campaign_player_clip_isolation() {
    let checks = kjk_game::play::cross_campaign_clip_probes();
    for (name, result) in &checks {
        match result {
            Ok(detail) => println!("ok   {name}: {detail}"),
            Err(detail) => println!("FAIL {name}: {detail}"),
        }
    }
    let failed: Vec<&str> = checks
        .iter()
        .filter(|(_, result)| result.is_err())
        .map(|(name, _)| *name)
        .collect();
    assert!(checks.len() >= 2, "cross-campaign clip probes went missing");
    assert!(
        failed.is_empty(),
        "cross-campaign clip probes failed: {failed:?}"
    );
}
