//! A spoken line that a face performs (`face_act::perform`, docs/FACE.md): its
//! feelings, its stresses, its laughs, and the file that holds the result.

use face_act::act::{phrases, stresses};
use face_act::laugh::Mouth;
use face_act::take::{sample, sample_all};
use face_act::{Line, Take, perform};

fn line() -> Line {
    Line::parse(
        r#"{"text": "my papa", "length": 1.2, "rate": 10,
          "sounds": [["SIL", 0], ["M", 0.2], ["AY", 0.28], ["P", 0.45], ["AA", 0.53], ["P", 0.7], ["AH", 0.78], ["SIL", 0.9]],
          "words": [["my", 0.2, 0.45], ["papa", 0.45, 0.9]],
          "loudness": [-50, -50, -6, -2, -8, -1, 0, -6, -3, -30, -50, -50],
          "pitch": [0, 0, 0, 1, 2, 4, 5, 3, -2, -3, -3, -3],
          "acting": [{"at": "", "feel": {"sad": 0.5}}, {"at": "papa", "feel": {"happy": 0.6}, "look": "down", "stress": 1.4}]}"#,
    )
    .unwrap()
}

#[test]
fn a_line_is_performed_the_same_way_every_time() {
    let take = perform(&line());
    assert_eq!(take, perform(&line()));
    let count = take.head.len();
    assert!(take.controls.values().all(|curve| curve.len() == count));
    assert!(
        [take.gaze.len(), take.lids.len(), take.seal.len()]
            .iter()
            .all(|n| *n == count)
    );
}

#[test]
fn feelings_change_at_their_word() {
    let take = perform(&line());
    let at = |name: &str, t: f32| {
        take.controls
            .get(name)
            .map_or(0.0, |curve| curve[((t + take.lead) * take.rate) as usize])
    };
    assert!(at("inner_brow_raiser_l", 0.0) > 0.15);
    assert!(at("lip_corner_puller_l", 0.0) < 0.1);
    assert!(at("lip_corner_puller_l", 1.1) > 0.3);
    assert!(take.gaze[((1.0 + take.lead) * take.rate) as usize][1] < -10.0);
}

/// "Ha ha" with four beats, and then the line from above.
fn laughing_line() -> Line {
    Line::parse(
        r#"{"text": "Ha ha! my papa", "length": 3.4, "rate": 10,
          "sounds": [["SIL", 0], ["HH", 0.3], ["AA", 0.4], ["HH", 0.8], ["AA", 0.9], ["SIL", 1.5],
            ["M", 2.2], ["AY", 2.28], ["P", 2.45], ["AA", 2.53], ["P", 2.7], ["AH", 2.78], ["SIL", 2.9]],
          "words": [["Ha", 0.3, 0.8], ["ha", 0.8, 1.5], ["my", 2.2, 2.45], ["papa", 2.45, 2.9]],
          "loudness": [-50, -50, -50, -3, -6, -4, -7, -5, -8, -6, -9, -8, -12, -20, -30, -40, -50, -50, -50,
            -50, -50, -50, -6, -2, -8, -1, 0, -6, -3, -30, -50, -50, -50, -50],
          "pitch": [0, 0, 0, 5, 4, 5, 4, 4, 3, 3, 2, 2, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 2, 4, 5, 3, -2, -3, 0, 0, 0, 0, 0],
          "laughs": [{"from": 0.3, "to": 1.6, "by": 0.8,
            "beats": [[0.32, 1.0], [0.55, 0.8], [0.8, 0.7], [1.05, 0.5]]}],
          "moods": [{"at": 0, "feel": {"laughing": 0.7}}, {"at": 2, "feel": {"sad": 0.6}}]}"#,
    )
    .unwrap()
}

fn at(take: &Take, name: &str, seconds: f32) -> f32 {
    let n = ((seconds + take.lead) * take.rate) as usize;
    take.controls.get(name).map_or(0.0, |curve| curve[n])
}

#[test]
fn a_laugh_in_a_line_keeps_the_mouth_open_and_the_eyes_narrow() {
    let line = laughing_line();
    let take = perform(&line);
    let film = |name: &str| -> Vec<f32> {
        (0..100)
            .map(|n| at(&take, name, 0.55 + 0.009 * n as f32))
            .collect()
    };
    let jaw = film("jaw_drop");
    let (least, most) = (jaw.iter()).fold((f32::MAX, 0.0f32), |(a, b), x| (a.min(*x), b.max(*x)));
    // Spoken as words, "ha ha" would shut and open the mouth.
    assert!(least > 0.12 && least > 0.6 * most, "from {least} to {most}");
    assert!(film("lip_corner_puller_l").iter().all(|by| *by > 0.3));
    // Nobody blinks, and nothing pulls the eyes wide open.
    let eyes = film("eyes_closed_l");
    assert!(eyes.iter().all(|by| *by < 0.35), "{eyes:?}");
    assert!(film("upper_lid_raiser_l").iter().all(|by| *by < 0.03));
    assert!(film("cheek_raiser_l").iter().all(|by| *by > 0.6));
}

#[test]
fn a_soft_laugh_keeps_the_lips_together_or_a_little_apart() {
    let [open, parted, closed] = [Mouth::Open, Mouth::Parted, Mouth::Closed].map(|mouth| {
        let mut line = laughing_line();
        line.laughs[0].mouth = mouth;
        perform(&line)
    });
    let most = |take: &Take, name: &str| {
        let at = |t: f32| ((t + take.lead) * take.rate) as usize;
        let curve = take.controls.get(name);
        curve.map_or(0.0, |curve| {
            curve[at(0.5)..at(1.3)].iter().copied().fold(0.0, f32::max)
        })
    };
    for control in ["jaw_drop", "lower_lip_depressor_l"] {
        let [wide, little, none] = [&open, &parted, &closed].map(|take| most(take, control));
        assert!(none < 0.03, "{control} opens the closed mouth by {none}");
        assert!(
            little > 0.03 && little < 0.6 * wide,
            "{control} opens the mouth by {little} and {wide}"
        );
    }
    // The eyes, the head and the trunk laugh as much as with an open mouth.
    for take in [&parted, &closed] {
        let [cheeks, usual] = [take, &open].map(|take| most(take, "cheek_raiser_l"));
        assert!((cheeks - usual).abs() < 0.15, "{cheeks} and {usual}");
        assert_eq!((&take.head, &take.trunk), (&open.head, &open.trunk));
    }
}

#[test]
fn the_body_laughs_only_while_the_voice_does() {
    let take = perform(&laughing_line());
    assert_eq!(take.trunk.len(), take.head.len());
    assert_eq!(take.shoulders.len(), take.head.len());
    let up = |from: f32, to: f32| {
        let n = |t: f32| ((t + take.lead) * take.rate) as usize;
        (take.shoulders[n(from)..n(to)].iter()).fold(0.0f32, |most, up| most.max(up[0].abs()))
    };
    assert!(up(0.3, 1.6) > 0.004, "{}", up(0.3, 1.6));
    assert!(up(3.0, 3.3) < 0.001, "{}", up(3.0, 3.3));
    let quiet = perform(&line());
    assert!(quiet.trunk.is_empty() && quiet.shoulders.is_empty());
}

#[test]
fn the_lips_meet_for_the_word_after_a_laugh() {
    let take = perform(&laughing_line());
    let seal = |t: f32| take.seal[((t + take.lead) * take.rate) as usize];
    assert!(seal(2.24) > 0.5, "{}", seal(2.24));
    // The sadness of the note after the laugh has come.
    assert!(at(&take, "inner_brow_raiser_l", 2.6) > 0.12);
}

#[test]
fn a_line_may_be_only_a_laugh() {
    let line = Line::parse(
        r#"{"text": "Ha ha ha!", "length": 1.6, "rate": 10,
          "sounds": [["SIL", 0]], "words": [],
          "loudness": [-50, -3, -6, -4, -7, -5, -8, -6, -9, -8, -12, -20, -30, -40, -50, -50],
          "pitch": [0, 5, 4, 5, 4, 4, 3, 3, 2, 2, 1, 0, 0, 0, 0, 0],
          "laughs": [{"from": 0.1, "to": 1.2, "by": 0.9, "beats": [[0.1, 1.0], [0.35, 0.8], [0.6, 0.7]]}],
          "moods": [{"at": 0, "feel": {"happy": 0.7}}]}"#,
    )
    .unwrap();
    let take = perform(&line);
    assert!(at(&take, "jaw_drop", 0.7) > 0.12);
    assert!(at(&take, "jaw_drop", 1.55) < 0.5 * at(&take, "jaw_drop", 0.7));
}

#[test]
fn a_laugh_outside_of_the_line_is_refused() {
    let wrong = r#"{"text": "", "length": 1, "sounds": [], "words": [],
      "laughs": [{"from": 0.5, "to": 2.0, "by": 1.0}]}"#;
    assert!(Line::parse(wrong).is_err());
}

#[test]
fn the_script_moves_a_stress() {
    let line = line();
    let found = stresses(&line, &phrases(&line));
    assert!(
        found.iter().any(|stress| stress.by == 1.4 && stress.main),
        "{found:?}"
    );
}

#[test]
fn a_take_is_read_between_its_values() {
    let take = Take::parse(
        r#"{"rate": 10, "controls": {"jaw_drop": [0, 1, 0]}, "head": [[0, 0, 0], [10, 0, 0]]}"#,
    )
    .unwrap();
    assert!((take.length() - 0.2).abs() < 1e-6);
    assert!((sample(&take.controls["jaw_drop"], 0.5) - 0.5).abs() < 1e-6);
    assert_eq!(sample(&take.controls["jaw_drop"], 9.0), 0.0);
    assert_eq!(sample_all(&take.head, 0.5), Some([5.0, 0.0, 0.0]));
    assert!(take.blinks && !take.free_eyes);
}

#[test]
fn an_empty_take_is_refused() {
    assert!(Take::parse(r#"{"rate": 10, "controls": {}}"#).is_err());
    assert!(Take::parse(r#"{"rate": 0, "controls": {"jaw_drop": [0, 1]}}"#).is_err());
}
