//! Client-only facial animation settings (`game::model_file`) and opt-in
//! speech coarticulation (`game::speech`). Built with `--features rig`, as
//! they read the game's library.

use audio::Clip;
use fmt_odyssey::lip::Lip;
use glam::{Quat, Vec3};
use kjk_game::model_file;
use kjk_game::speech;

#[test]
fn model_file_parses_eyelids_and_speech() {
    let settings = model_file::parse(
        "[eyelids]\ngain = 1.48\nmax_turn = 30.5\n\n[speech]\ncoarticulation = true\n",
    )
    .expect("valid model settings");
    assert!(settings.eyelids.is_some());
    assert!(settings.speech);

    let empty = model_file::parse("").expect("empty model settings");
    assert!(empty.eyelids.is_none());
    assert!(!empty.speech);

    let out_of_range =
        model_file::parse("[eyelids]\ngain = 3.5\nmax_turn = 30.0\n").expect("parses table");
    assert!(out_of_range.eyelids.is_none());
}

#[test]
fn lid_gain_scales_caps_and_preserves_turns_past_cap() {
    let gain = model_file::parse("[eyelids]\ngain = 1.5\nmax_turn = 30.0\n")
        .and_then(|s| s.eyelids)
        .expect("lid gain");
    let rest = Quat::IDENTITY.to_array();
    let angle_of = |q: [f32; 4]| {
        let q = Quat::from_array(q);
        let q = if q.w < 0.0 { -q } else { q };
        2.0 * q.xyz().length().atan2(q.w).to_degrees()
    };

    // 16 deg * 1.5 = 24 deg (under 30 deg cap).
    let small = Quat::from_axis_angle(Vec3::X, 16.0_f32.to_radians()).to_array();
    let turned = gain.turn(rest, small);
    assert!((angle_of(turned) - 24.0).abs() < 1e-3);

    // 25 deg * 1.5 = 37.5 deg -> capped at 30 deg.
    let mid = Quat::from_axis_angle(Vec3::X, 25.0_f32.to_radians()).to_array();
    let capped = gain.turn(rest, mid);
    assert!((angle_of(capped) - 30.0).abs() < 1e-3);

    // 36 deg already past cap -> preserved unchanged.
    let deep = Quat::from_axis_angle(Vec3::X, 36.0_f32.to_radians()).to_array();
    let kept = gain.turn(rest, deep);
    assert!((angle_of(kept) - 36.0).abs() < 1e-3);
}

#[test]
fn speech_weights_normalize_and_preserve_bilabial_closure() {
    let lip = Lip {
        length: 1.0,
        keys: vec![(0.0, 0), (0.20, 3), (0.35, 11), (0.50, 3), (0.80, 0)],
    };
    let w_vowel = speech::weights(&lip, 0.20, false);
    let sum: f32 = w_vowel.iter().sum();
    assert!((sum - 1.0).abs() < 1e-5, "sum was {sum}");
    assert!(w_vowel[3] > 0.5);

    // At the B/M/P key (shape 11), bilabial closure dominates despite adjacent open vowels.
    let w_bmp_lips = speech::weights(&lip, 0.35, false);
    let w_bmp_jaw = speech::weights(&lip, 0.35, true);
    assert!(w_bmp_lips[11] > 0.99, "lips B/M/P seal: {}", w_bmp_lips[11]);
    assert!(w_bmp_jaw[11] > 0.99, "jaw B/M/P seal: {}", w_bmp_jaw[11]);
}

#[test]
fn model_file_parse_rejects_malformed_and_boundary_values() {
    assert!(model_file::parse("not = [valid toml").is_none());

    // Boundary rejections for eyelid gain/cap.
    for bad in [
        "[eyelids]\ngain = 0.99\nmax_turn = 30.0\n",
        "[eyelids]\ngain = 2.01\nmax_turn = 30.0\n",
        "[eyelids]\ngain = 1.5\nmax_turn = -0.1\n",
        "[eyelids]\ngain = 1.5\nmax_turn = 60.1\n",
    ] {
        let parsed = model_file::parse(bad).expect("table parses");
        assert!(parsed.eyelids.is_none(), "expected rejection for: {bad}");
    }

    // Valid inclusive boundaries and explicit coarticulation = false.
    let low = model_file::parse(
        "[eyelids]\ngain = 1.0\nmax_turn = 0.0\n[speech]\ncoarticulation = false\n",
    )
    .expect("low boundary");
    assert!(low.eyelids.is_some());
    assert!(!low.speech);

    let high = model_file::parse("[eyelids]\ngain = 2.0\nmax_turn = 60.0\n").expect("high");
    assert!(high.eyelids.is_some());
}

#[test]
fn lid_gain_handles_zero_turn_and_antipodal_quaternions() {
    let gain = model_file::parse("[eyelids]\ngain = 1.5\nmax_turn = 35.0\n")
        .and_then(|s| s.eyelids)
        .expect("lid gain");
    let rest = Quat::IDENTITY.to_array();
    // Zero delta stays unchanged.
    assert_eq!(gain.turn(rest, rest), rest);

    // Antipodal (-q) represents the same 12 deg turn and must still scale to 18 deg.
    let q = Quat::from_axis_angle(Vec3::X, 12.0_f32.to_radians());
    let neg_q = (-q).to_array();
    let turned = Quat::from_array(gain.turn(rest, neg_q));
    let turned = if turned.w < 0.0 { -turned } else { turned };
    let deg = 2.0 * turned.xyz().length().atan2(turned.w).to_degrees();
    assert!((deg - 18.0).abs() < 1e-3, "expected 18 deg, got {deg}");
}

#[test]
fn clip_rms_10ms_tracks_amplitude_and_non_multiple_sample_rates() {
    // 44.1 kHz is not divisible by 100 Hz; 0.20 s should yield 20 bins.
    let rate = 44_100u32;
    let half = (rate / 10) as usize; // 0.10 s loud, 0.10 s quiet
    let mut frames = Vec::with_capacity(half * 2);
    frames.extend(std::iter::repeat_n([0.5_f32, 0.5_f32], half));
    frames.extend(std::iter::repeat_n([0.0_f32, 0.0_f32], half));
    let clip = Clip::from_stereo(rate, frames);
    let bins = clip.rms_10ms();
    assert_eq!(bins.len(), 20);
    for &b in &bins[..9] {
        assert!((b - 0.5).abs() < 1e-4, "expected 0.5 RMS, got {b}");
    }
    for &b in &bins[11..] {
        assert!(b.abs() < 1e-6, "expected 0.0 RMS, got {b}");
    }

    // Rates below 100 Hz return empty cleanly.
    let slow = Clip::from_stereo(50, vec![[0.5, 0.5]; 10]);
    assert!(slow.rms_10ms().is_empty());
}

#[test]
fn speech_envelope_tracks_loud_vs_silent_and_empty_clip() {
    let rate = 22_050u32;
    let seg = (rate / 2) as usize; // 0.5 s loud, 0.5 s silent
    let mut frames = Vec::with_capacity(seg * 2);
    frames.extend(std::iter::repeat_n([0.6_f32, 0.6_f32], seg));
    frames.extend(std::iter::repeat_n([0.0_f32, 0.0_f32], seg));
    let env = speech::Envelope::new(&Clip::from_stereo(rate, frames));

    let loud = env.at(0.25);
    let silent = env.at(0.85);
    assert!(loud > 0.75 && loud <= 1.0, "loud envelope was {loud}");
    assert!(silent < 0.05, "silent envelope was {silent}");

    let empty_env = speech::Envelope::new(&Clip::from_stereo(22_050, Vec::new()));
    assert_eq!(empty_env.at(0.1), 0.0);
}

#[test]
fn speech_weights_jaw_integrates_wider_than_lips_and_handles_oob_shapes() {
    // Sharp vowel pulse at t = 0.50 s between rest keys.
    let lip = Lip {
        length: 1.0,
        keys: vec![(0.0, 0), (0.48, 0), (0.50, 3), (0.52, 0), (1.0, 0)],
    };
    // 40 ms before the pulse, the wider jaw kernel (29 ms step) anticipates more than lips (17 ms).
    let w_jaw = speech::weights(&lip, 0.46, true);
    let w_lips = speech::weights(&lip, 0.46, false);
    assert!(
        w_jaw[3] > w_lips[3],
        "expected jaw anticipation ({}) > lips ({})",
        w_jaw[3],
        w_lips[3]
    );

    // Deterministic / seek-safe: re-evaluating at any timestamp is bit-identical.
    assert_eq!(w_jaw, speech::weights(&lip, 0.46, true));

    // Out-of-range shape index (>= 16) clamps safely to slot 0 and keeps weights normalized.
    let oob = Lip {
        length: 0.5,
        keys: vec![(0.0, 99), (0.5, 250)],
    };
    let w_oob = speech::weights(&oob, 0.25, false);
    let sum: f32 = w_oob.iter().sum();
    assert!((sum - 1.0).abs() < 1e-5);
    assert!((w_oob[0] - 1.0).abs() < 1e-5);
}
