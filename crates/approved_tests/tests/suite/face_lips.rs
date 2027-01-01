//! The lips of somebody who speaks (`face_act::lips`) and the muscles that
//! move them (`face_act::muscles`, docs/FACE.md).

use face_act::Line;
use face_act::lips::{GAP, JAW, MEASURES, VOWEL_GAP, WIDTH, movement};
use face_act::muscles::{Muscles, names};

fn line(sounds: &[(&str, f32)], length: f32) -> Line {
    Line {
        length,
        sounds: sounds.iter().map(|(s, t)| (s.to_string(), *t)).collect(),
        ..Line::default()
    }
}

#[test]
fn the_lips_shut_on_every_b_m_and_p() {
    let said = [
        ("SIL", 0.0),
        ("M", 0.5),
        ("AA", 0.58),
        ("P", 0.75),
        ("AA", 0.82),
        ("SIL", 1.0),
    ];
    let times: Vec<f32> = (0..240).map(|n| n as f32 / 100.0).collect();
    let moved = movement(&line(&said, 1.4), &times);
    for middle in [54, 78] {
        assert!(
            moved.seal[middle] > 0.99,
            "{:?}",
            &moved.seal[middle - 5..middle + 5]
        );
    }
    assert!(moved.mouth[66][GAP] > 0.12, "{:?}", moved.mouth[66]);
    assert!(moved.seal[66] < 0.4);
    // The mouth closes slowly after the last sound.
    assert!(moved.mouth[110][GAP] > 0.03, "{:?}", moved.mouth[110]);
    assert!(moved.mouth[10][GAP] < 0.02 && moved.mouth[239][GAP] < 0.02);
}

#[test]
fn the_lips_part_between_two_m_close_together() {
    // "time you make"
    let said = [
        ("AY", 0.4),
        ("M", 0.582),
        ("Y", 0.658),
        ("UW", 0.701),
        ("M", 0.724),
        ("EY", 0.782),
        ("SIL", 0.9),
    ];
    let times: Vec<f32> = (0..120).map(|n| n as f32 / 100.0).collect();
    let moved = movement(&line(&said, 1.2), &times);
    assert!(moved.seal[62] > 0.99 && moved.seal[74] > 0.99);
    assert!(moved.seal[68] < 0.1, "{:?}", &moved.seal[60..76]);
}

#[test]
fn the_lips_part_between_an_f_and_an_m() {
    // "from a"
    let said = [
        ("SIL", 0.0),
        ("F", 0.503),
        ("R", 0.593),
        ("AH", 0.623),
        ("M", 0.643),
        ("AH", 0.714),
        ("SIL", 0.9),
    ];
    let times: Vec<f32> = (0..120).map(|n| n as f32 / 100.0).collect();
    let moved = movement(&line(&said, 1.2), &times);
    assert!(moved.tuck[54] > 0.99 && moved.seal[67] > 0.99);
    let held = moved.tuck[60].max(moved.seal[60]);
    assert!(
        held < 0.1,
        "{:?} {:?}",
        &moved.tuck[53..67],
        &moved.seal[53..67]
    );
}

#[test]
fn a_v_right_after_a_b_reaches_the_teeth() {
    // "obvious"
    let said = [
        ("SIL", 0.0),
        ("AA", 0.3),
        ("B", 0.4),
        ("V", 0.44),
        ("IY", 0.46),
        ("AH", 0.54),
        ("SIL", 0.7),
    ];
    let times: Vec<f32> = (0..1000).map(|n| n as f32 / 1000.0).collect();
    let moved = movement(&line(&said, 1.0), &times);
    let most = |of: &[f32]| of.iter().copied().fold(0.0, f32::max);
    assert!(most(&moved.seal[380..450]) > 0.99);
    assert!(most(&moved.tuck[410..480]) > 0.99);
}

#[test]
fn the_lips_are_apart_in_a_short_vowel() {
    // the end of "Revan"
    let said = [
        ("EH", 0.4),
        ("V", 0.47),
        ("AH", 0.53),
        ("N", 0.58),
        ("SIL", 0.7),
    ];
    let moved = movement(&line(&said, 1.0), &[0.555]);
    assert!(moved.least[0] > 0.9 * VOWEL_GAP, "{:?}", moved.least);
    assert!(moved.mouth[0][GAP] >= moved.least[0]);
}

#[test]
fn an_s_before_oo_is_rounder_than_before_ee() {
    let word = |vowel| {
        let said = [("SIL", 0.0), ("S", 0.5), (vowel, 0.62), ("SIL", 0.8)];
        movement(&line(&said, 1.2), &[0.57]).mouth[0]
    };
    let (sue, see) = (word("UW"), word("IY"));
    assert!(sue[WIDTH] < see[WIDTH] - 0.03, "{sue:?} {see:?}");
}

#[test]
fn an_r_beside_the_vowel_of_talk_rounds_the_lips() {
    let word = |first, last| {
        let said = [
            ("SIL", 0.0),
            (first, 0.5),
            ("AO", 0.58),
            (last, 0.7),
            ("SIL", 0.8),
        ];
        let moved = movement(&line(&said, 1.2), &[0.64]);
        (moved.purse[0][0], moved.mouth[0][GAP])
    };
    // The beginnings of "strong" and "door", and the one of "talk".
    let (strong, door, talk) = (word("R", "NG"), word("D", "R"), word("T", "K"));
    assert!(strong.0 > 0.5 && door.0 > 0.5, "{strong:?} {door:?}");
    assert!(talk.0 < 0.05 && talk.1 > door.1, "{talk:?}");
}

#[test]
fn a_w_pushes_the_lips_forward_and_an_m_does_not() {
    // "warm"
    let said = [
        ("SIL", 0.0),
        ("W", 0.5),
        ("AO", 0.6),
        ("R", 0.7),
        ("M", 0.78),
        ("SIL", 0.9),
    ];
    let moved = movement(&line(&said, 1.2), &[0.3, 0.55, 0.83]);
    assert_eq!(moved.purse[0][0], 0.0);
    assert!(moved.purse[1][0] > 0.99 && moved.purse[1][2] > 0.2);
    assert!(moved.purse[2][0] < 0.05, "{:?}", moved.purse);
}

#[test]
fn a_rested_mouth_needs_no_muscle() {
    let mut muscles = Muscles::default();
    let none = vec![0.0; names().count()];
    assert!(
        muscles
            .solve(&[0.0; MEASURES], &none, 0.0, &[])
            .iter()
            .all(|x| *x < 1e-3)
    );
}

#[test]
fn opposed_muscles_do_not_pull_together() {
    let mut muscles = Muscles::default();
    let none = vec![0.0; names().count()];
    // Full lips and low corners at an ordinary width.
    let mouth = [0.0, 0.0, 0.0, 0.0, 0.0, -0.1, 0.0, 0.1, 0.1];
    let found = muscles.solve(&mouth, &none, 0.0, &[]).to_vec();
    let of = |name: &str| found[names().position(|control| control == name).unwrap()];
    assert!(of("lip_pucker").min(of("lip_stretcher")) < 0.1, "{found:?}");
}

#[test]
fn what_the_muscles_do_is_found_again() {
    let mut muscles = Muscles::default();
    let jaw = names().position(|name| name == "jaw_drop").unwrap();
    let mut done = vec![0.0; names().count()];
    done[jaw] = 0.4;
    let mouth = muscles.shape(&done);
    assert!(mouth[GAP] > 0.1 && mouth[JAW] > 0.08);
    let found = muscles
        .solve(&mouth, &vec![0.0; names().count()], 0.0, &[])
        .to_vec();
    let again = muscles.shape(&found);
    assert!((again[GAP] - mouth[GAP]).abs() < 0.02, "{found:?}");
}
