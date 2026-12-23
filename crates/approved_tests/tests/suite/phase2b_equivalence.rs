//! Phase 2B.0 approved tests: converting replay reader, first-party snapshot
//! hash, and converted replay corpus verdicts without game data
//! (`docs/EQUIVALENCE.md`).

use std::collections::BTreeMap;
use std::sync::Arc;

use replay_corpus::{ConvertedOutcome, checkpoints_dir, converted_verdict, judge_converted};
use sim::determinism::{RECORD_EVERY, Run, Setup, pilot};
use sim::{CheckpointPoint, Recorder, Recording, Snapshot, SnapshotHash, StepReason};

#[test]
fn phase2b_converting_reader_reads_current_version_and_plays_converted() {
    approved_tests::init_stage_plugins();
    let setup = Setup::pinned();
    let mut run = Run::new(&setup);
    let level = approved_tests::arena();
    let mut recorder = Recorder::new(
        setup.rate.hz(),
        run.last.clone(),
        &level,
        RECORD_EVERY,
        run.world.stance_ids(),
    );
    for tick in 1..=300 {
        let input = pilot(setup.pilot, tick, setup.world.seats);
        let snap = run.step(&input, StepReason::Authority);
        recorder.record(setup.rate.msec(tick), &input, snap);
    }
    let recording = recorder.finish(&run.last);
    let encoded = recording.encode();

    let decoded = Recording::decode_converting(&encoded).expect("current version decodes");
    assert_eq!(decoded, recording);

    // Collect checkpoints via play_keeping_checkpoints and verify them via play_converted.
    let mut kept: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    let rules = Arc::new(rules::RuleBook::defaults());
    let end = decoded
        .play_keeping_checkpoints(
            &level,
            &mut |ann| Err(format!("unexpected install {}", ann.module)),
            &mut |_| {},
            &mut |point, snap| {
                kept.insert(point.file_name(), snap.encode());
                Ok(())
            },
            true,
            &rules,
        )
        .expect("keeping checkpoints succeeds");
    assert!(kept.contains_key(&CheckpointPoint::End(end.tick).file_name()));

    let (converted_end, checked) = decoded
        .play_converted(
            &level,
            &mut |ann| Err(format!("unexpected install {}", ann.module)),
            &mut |_| {},
            &mut |point| {
                let Some(bytes) = kept.get(&point.file_name()) else {
                    return Ok(None);
                };
                let snap = Snapshot::decode_any(bytes).map_err(|e| e.to_string())?;
                Ok(Some(snap.first_party_hash()))
            },
            true,
            &rules,
        )
        .expect("converted replay matches kept checkpoints");
    assert_eq!(converted_end.first_party_hash(), end.first_party_hash());
    assert_eq!(checked, kept.len());

    // Tampering with one checkpoint causes play_converted to report a divergence.
    let divergence = decoded
        .play_converted(
            &level,
            &mut |ann| Err(format!("unexpected install {}", ann.module)),
            &mut |_| {},
            &mut |point| match point {
                CheckpointPoint::End(_) => Ok(Some(SnapshotHash([0xFF; 32]))),
                _ => {
                    let Some(bytes) = kept.get(&point.file_name()) else {
                        return Ok(None);
                    };
                    let snap = Snapshot::decode_any(bytes).map_err(|e| e.to_string())?;
                    Ok(Some(snap.first_party_hash()))
                }
            },
            true,
            &rules,
        )
        .expect_err("wrong end hash diverges");
    assert_eq!(divergence.tick, end.tick);
    assert!(divergence.reason.is_none());
}

#[test]
fn phase2b_first_party_hash_ignores_version_and_tracks_state() {
    approved_tests::init_stage_plugins();
    let (_, sink) = sim::fixtures::kitchen_sink();
    let snap = sink.snapshot.clone();
    let fp1 = snap.first_party_hash();
    // Re-encoding and decoding produces the exact same first-party hash.
    let decoded = Snapshot::decode_any(&snap.encode()).expect("decodes");
    assert_eq!(decoded.first_party_hash(), fp1);
    // Changing state changes the first-party hash.
    let mut changed = snap.clone();
    changed.tick += 1;
    assert_ne!(changed.first_party_hash(), fp1);
    // The head version is not part of first_party_hash: an older fixture
    // decoded and re-encoded to the current version keeps the same
    // first-party hash as the decoded snapshot itself.
    let dir = approved_tests::workspace().join(sim::fixtures::DIR);
    let mut older_checked = 0;
    for entry in std::fs::read_dir(&dir).expect("fixtures dir") {
        let path = entry.expect("entry").path();
        if path.extension().is_none_or(|ext| ext != "kjkv") {
            continue;
        }
        let name = path
            .file_name()
            .expect("name")
            .to_string_lossy()
            .to_string();
        let Some(versions) = sim::fixtures::versions_of(&name) else {
            continue;
        };
        if sim::fixtures::refused(versions) {
            continue;
        }
        let bytes = std::fs::read(&path).expect("read fixture");
        let save = sim::Save::decode(&bytes).expect("decode old save");
        let again = Snapshot::decode_any(&save.snapshot.encode()).expect("re-decode");
        assert_eq!(
            save.snapshot.first_party_hash(),
            again.first_party_hash(),
            "first-party hash stays stable across conversion for {name}"
        );
        older_checked += 1;
    }
    assert!(older_checked > 0, "checked at least one saved fixture");
}

#[test]
fn phase2b_converted_verdict_handles_same_diverged_and_missing() {
    approved_tests::init_stage_plugins();
    assert_eq!(
        checkpoints_dir("run-1/inputs.kjkr"),
        "run-1/inputs.checkpoints"
    );
    assert_eq!(checkpoints_dir("pilot"), "pilot.checkpoints");

    assert_eq!(
        judge_converted(true, true, 500, 3, None, "ok"),
        ConvertedOutcome::Same {
            ticks: 500,
            checkpoints: 3,
        }
    );
    assert_eq!(
        judge_converted(false, false, 0, 0, None, ""),
        ConvertedOutcome::MissingCheckpoints
    );
    assert_eq!(
        judge_converted(true, true, 500, 0, None, ""),
        ConvertedOutcome::MissingCheckpoints
    );
    assert_eq!(
        judge_converted(
            true,
            false,
            500,
            1,
            Some(250),
            "replay: 500 ticks\n  DIVERGED by tick 250: recorded aa, replayed bb\n"
        ),
        ConvertedOutcome::Diverged {
            tick: Some(250),
            detail: "DIVERGED by tick 250: recorded aa, replayed bb".to_string(),
        }
    );

    assert!(converted_verdict(3, &[], &[]).is_ok());
    assert!(converted_verdict(0, &[], &[]).is_err());
    assert!(converted_verdict(2, &["a/x.kjkr".to_string()], &[]).is_err());
    assert!(converted_verdict(2, &[], &["b/y.kjkr".to_string()]).is_err());
}

#[test]
fn announcement_v6_decodes_component_digests_under_converting_reader() {
    approved_tests::init_stage_plugins();
    let ground = approved_tests::proving_ground();
    let mut world =
        sim::SimWorld::new(sim::WorldConfig::one_seat(), ground.clone()).expect("proving ground");
    let snap = world.snapshot();
    let mut ann = sim::Announcement::new(&ground, None, &snap).expect("announcement");
    ann.component_digests = vec![(
        "sith-bleed".into(),
        "bleed".into(),
        [1, 2, 3, 4, 5, 6, 7, 8],
    )];
    // Clear v7-only fields (`anim_parts` and `voice_durations`), which encode as
    // two trailing zero bytes, so stripping those two bytes yields an exact v6
    // wire payload.
    ann.anim_parts = None;
    ann.voice_durations = None;
    // Pin explicit version 6 in the encoded bytes (as written by Phase 2B),
    // ensuring `decode_converting` reads `component_digests` against the fixed
    // threshold (`COMPONENT_DIGESTS_SINCE = 6`) even after future install bumps.
    let encoded_v7 = ann.encode();
    let mut bytes_v6 = encoded_v7[..encoded_v7.len() - 2].to_vec();
    bytes_v6[4..8].copy_from_slice(&6u32.to_le_bytes());
    let decoded = sim::Announcement::decode_converting(&bytes_v6)
        .expect("v6 announcement must decode with all component digests consumed");
    assert_eq!(decoded, ann);

    // A v5 announcement (without trailing component_digests or v7 fields)
    // decodes with an empty digest list.
    ann.component_digests.clear();
    let encoded_empty = ann.encode();
    // Strip the trailing 2-byte u16 count (0) and 2-byte v7 flags (0, 0), and
    // set the version header to 5.
    let mut bytes_v5 = encoded_empty[..encoded_empty.len() - 4].to_vec();
    bytes_v5[4..8].copy_from_slice(&5u32.to_le_bytes());
    let decoded_v5 = sim::Announcement::decode_converting(&bytes_v5)
        .expect("v5 announcement must decode without component digests");
    assert_eq!(decoded_v5, ann);
}
