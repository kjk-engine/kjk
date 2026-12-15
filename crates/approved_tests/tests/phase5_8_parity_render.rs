//! The render parity fixes of `PARITY-FIXES.md` (R4), each checked against
//! the behaviour that its section describes.

/// Prints each probe's finding and fails when any probe failed or fewer
/// than `at_least` ran.
#[cfg(feature = "rig")]
fn probed<N: AsRef<str>>(what: &str, checks: &[(N, Result<String, String>)], at_least: usize) {
    for (name, result) in checks {
        let name = name.as_ref();
        match result {
            Ok(detail) => println!("ok   {name}: {detail}"),
            Err(detail) => println!("FAIL {name}: {detail}"),
        }
    }
    let failed: Vec<&str> = checks
        .iter()
        .filter(|(_, result)| result.is_err())
        .map(|(name, _)| name.as_ref())
        .collect();
    assert!(checks.len() >= at_least, "{what} probes went missing");
    assert!(failed.is_empty(), "{what} probes failed: {failed:?}");
}

/// R4. When a conversation cuts the camera to a new view, the rooms of the
/// new view show on the frame of the cut. K1 shows them one frame later,
/// and this is a deliberate difference. A move of more than 1 metre or a
/// turn of more than 0.18 radians is a cut. A smaller move leaves the rooms
/// to the next frame's culling, as before. Needs `--features rig`, because
/// the view's code is in the game's library.
#[test]
fn camera_cut_rooms() {
    approved_tests::init_stage_plugins();
    #[cfg(not(feature = "rig"))]
    println!("camera_cut_rooms skipped: run with --features rig (builds kjk's library)");
    #[cfg(feature = "rig")]
    probed("camera cut rooms", &kjk::probes::camera_cut_rooms(), 3);
}
