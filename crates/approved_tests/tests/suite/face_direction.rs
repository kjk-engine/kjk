//! The script that is made from the moods of a line (`face_act::direct`,
//! docs/FACE.md).

use std::collections::BTreeMap;

use face_act::Line;
use face_act::direct::{ON_DUTY, direct, marks, sways};
use face_act::line::{Moment, Mood, Way};

fn line() -> Line {
    Line::parse(
        r#"{"text": "I am not here. Did you see her?", "length": 3.0, "rate": 2,
          "sounds": [["SIL", 0], ["AY", 0.2], ["AE", 0.4], ["AA", 0.6], ["IH", 0.9], ["SIL", 1.2], ["IH", 1.7], ["UW", 1.9], ["IY", 2.1], ["ER", 2.4], ["SIL", 2.7]],
          "words": [["I", 0.2, 0.4], ["am", 0.4, 0.6], ["not", 0.6, 0.9], ["here", 0.9, 1.2], ["Did", 1.7, 1.9], ["you", 1.9, 2.1], ["see", 2.1, 2.4], ["her", 2.4, 2.7]],
          "loudness": [-50, -6, -3, -50, -4, -5, -50], "pitch": [0, 0, 1, 0, 2, 4, 0],
          "moods": [{"feel": {"sad": 0.5}}, {"at": 4, "feel": {"afraid": 0.6}}]}"#,
    )
    .unwrap()
}

#[test]
fn a_script_names_words_that_the_line_has() {
    let line = line();
    let script = direct(&line);
    assert!(script.iter().all(|moment| line.place(&moment.at).is_some()));
    assert!(
        script
            .iter()
            .any(|moment| moment.at == "Did" && moment.feel.is_some())
    );
}

#[test]
fn a_question_raises_the_brows() {
    let script = direct(&line());
    let asks = |moment: &Moment| {
        let hold = moment.hold.as_ref()?;
        hold.get("outer_brow_raiser_l").copied()
    };
    assert!(
        script.iter().filter_map(asks).any(|by| by > 0.3),
        "{script:?}"
    );
}

fn told(name: &str, by: f32, way: Option<Way>) -> Line {
    let feel = BTreeMap::from([(name.to_string(), by)]);
    Line {
        moods: vec![Mood { at: 0, feel, way }],
        ..line()
    }
}

#[test]
fn one_side_of_the_mouth_goes_up_at_most_once_and_not_for_long() {
    let most = |moment: &Moment| {
        let feel = moment.feel.as_ref()?;
        feel.get("contempt").copied()
    };
    let mut lines = 0;
    for n in 0..200 {
        let mut line = told("contempt", 0.6, None);
        line.text.push_str(&" ".repeat(n));
        let script = direct(&line);
        let strong: Vec<usize> = (0..script.len())
            .filter(|n| most(&script[*n]).is_some_and(|by| by > 0.3))
            .collect();
        assert!(strong.len() <= 1, "{script:?}");
        if let [at] = strong[..] {
            lines += 1;
            let time = |n: usize| line.place(&script[n].at).unwrap().0;
            let next = (at + 1..script.len()).find(|n| script[*n].feel.is_some());
            assert!(time(next.unwrap()) - time(at) < 1.0, "{script:?}");
        }
    }
    assert!((40..100).contains(&lines), "{lines} of 200 lines");
}

#[test]
fn somebody_on_duty_holds_the_head_rather_still() {
    let swings = |way| direct(&told("angry", 0.3, way))[0].sways;
    assert_eq!(swings(Some(Way::Formal)), Some(ON_DUTY[4]));
    assert_eq!(swings(None), None);
    assert_eq!(sways(Some(Way::Formal), None), Some(1.0));
}

#[test]
fn nobody_smiles_on_duty() {
    for name in ["polite", "smile", "smirk"] {
        let script = direct(&told(name, 0.6, Some(Way::Formal)));
        let feels = script.iter().filter_map(|moment| moment.feel.as_ref());
        assert!(feels.flatten().all(|(_, by)| *by < 0.01), "{script:?}");
    }
}

#[test]
fn the_marks_behind_the_words_are_found() {
    let marks = marks(&line());
    assert_eq!((marks[3].as_str(), marks[7].as_str()), (".", "?"));
}
