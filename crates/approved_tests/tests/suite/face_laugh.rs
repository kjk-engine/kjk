//! How somebody laughs, with and without a recording (`face_act::laugh`,
//! docs/FACE.md).

use face_act::laugh::{Heard, LIDS, LIDS_BACK, Laugh, Mouth, follow, laugh};

const RATE: usize = 120;

fn film(seed: u64, seconds: usize) -> Vec<Laugh> {
    (0..seconds * RATE)
        .map(|n| laugh(seed, n as f32 / RATE as f32))
        .collect()
}

fn range(of: impl Iterator<Item = f32>) -> f32 {
    let (least, most) = of.fold((f32::MAX, f32::MIN), |(a, b), x| (a.min(x), b.max(x)));
    most - least
}

#[test]
fn a_laughing_head_swings_wide_and_never_jumps() {
    for seed in 0..60 {
        let film = film(seed, 12);
        for (axis, (least, most)) in [(9.0, 24.0), (7.0, 20.0), (7.0, 20.0)].iter().enumerate() {
            let range = range(film.iter().map(|now| now.head[axis]));
            assert!(
                range > *least && range < *most,
                "{seed}: axis {axis} moves by {range}"
            );
            for pair in film.windows(2) {
                let speed = (pair[1].head[axis] - pair[0].head[axis]).abs() * RATE as f32;
                assert!(
                    speed < 140.0,
                    "{seed}: axis {axis} turns at {speed} degrees a second"
                );
            }
        }
    }
}

#[test]
fn it_starts_from_a_still_head() {
    for seed in 0..60 {
        let now = laugh(seed, 0.0);
        assert_eq!((now.head, now.eyes, now.lids), ([0.0; 3], 0.0, 0.0));
        assert_eq!((now.trunk, now.shoulders), ([0.0; 3], [0.0; 2]));
    }
}

#[test]
fn no_two_bouts_are_alike() {
    // The head of a clockwork would come back to the same place after the
    // same time. This compares each second with those that follow.
    for seed in 0..20 {
        let film = film(seed, 12);
        for shift in (RATE / 2..5 * RATE).step_by(RATE / 20) {
            let off: f32 = (film.iter().zip(&film[shift..]))
                .map(|(a, b)| (0..3).map(|n| (a.head[n] - b.head[n]).powi(2)).sum::<f32>())
                .sum::<f32>()
                / (film.len() - shift) as f32;
            assert!(off.sqrt() > 1.5, "{seed}: repeats after {shift} pictures");
        }
    }
}

#[test]
fn the_mouth_springs_open_and_keeps_its_shape() {
    for seed in 0..60 {
        let film = film(seed, 12);
        let opens = film[..RATE].iter().map(|now| now.mouth).fold(0.0, f32::max);
        assert!(opens > 1.1, "{seed}: opens {opens}");
        let mut stays: Vec<f32> = film[RATE..].iter().map(|now| now.mouth).collect();
        stays.sort_by(f32::total_cmp);
        let at = |share: f32| stays[(share * (stays.len() - 1) as f32) as usize];
        assert!(at(0.0) > 0.68 * at(0.5), "{seed}: closes to {}", at(0.0));
        assert!(at(1.0) < 1.35 * at(0.5), "{seed}: opens to {}", at(1.0));
    }
}

#[test]
fn the_eyes_stay_in_their_squint() {
    for seed in 0..60 {
        for now in &film(seed, 12)[RATE..] {
            assert!((LIDS * LIDS_BACK..=LIDS).contains(&now.lids));
            assert!((0.0..0.3).contains(&now.eyes), "{seed}: {}", now.eyes);
        }
    }
}

#[test]
fn the_trunk_swings_and_the_shoulders_shake() {
    for seed in 0..60 {
        let film = film(seed, 12);
        let leans = range(film.iter().map(|now| now.trunk[1]));
        assert!((7.0..22.0).contains(&leans), "{seed}: leans by {leans}");
        let sways = range(film.iter().map(|now| now.trunk[2]));
        assert!((8.0..18.0).contains(&sways), "{seed}: sways by {sways}");
        let shoulders: Vec<f32> = film.iter().map(|now| now.shoulders[0]).collect();
        assert!(shoulders.iter().all(|up| (-0.012..0.04).contains(up)));
        let shakes = (shoulders.windows(3))
            .filter(|three| three[0] < three[1] && three[1] >= three[2])
            .count();
        assert!((18..45).contains(&shakes), "{seed}: {shakes} in 12 seconds");
    }
}

#[test]
fn the_jolts_shake_the_head_more_than_the_jaw_and_are_uneven() {
    let mut sizes = Vec::new();
    for seed in 0..60 {
        let film = film(seed, 12);
        for three in film.windows(3) {
            let [a, b, c] = [0, 1, 2].map(|n| three[n].shakes[0]);
            if a < b && b >= c && b > 0.02 {
                sizes.push(b);
            }
        }
    }
    sizes.sort_by(f32::total_cmp);
    let at = |share: f32| sizes[(share * sizes.len() as f32) as usize];
    assert!(at(0.9) > 3.0 * at(0.25), "{} and {}", at(0.25), at(0.9));
}

/// Seven "ha", a breath, and four more.
fn heard() -> Heard {
    let first = (0..7).map(|n| (1.0 + 0.2 * n as f32, 1.0 - 0.1 * n as f32));
    let second = (0..4).map(|n| (3.1 + 0.22 * n as f32, 0.6 - 0.1 * n as f32));
    Heard {
        from: 1.0,
        to: 4.0,
        by: 0.8,
        beats: first.chain(second).collect(),
        mouth: Mouth::Open,
    }
}

#[test]
fn a_heard_laugh_has_the_bouts_of_its_recording() {
    let bouts = heard().bouts();
    assert_eq!(bouts.len(), 2);
    let counts: Vec<usize> = (bouts.iter()).map(|bout| bout.jolts(1).len()).collect();
    assert_eq!(counts, [7, 4]);
    // A roaring laugh without a breath still has more than one bout.
    let long = Heard {
        to: 7.0,
        beats: (0..30).map(|n| (1.0 + 0.2 * n as f32, 1.0)).collect(),
        ..heard()
    };
    assert!(long.bouts().iter().all(|bout| bout.long < 3.2));
    // A single "heh", and a laugh in which no "ha" was found.
    for beats in [vec![(1.0, 1.0)], Vec::new()] {
        assert_eq!(Heard { beats, ..heard() }.bouts().len(), 1);
    }
}

#[test]
fn every_strong_ha_of_a_recording_shakes_the_face() {
    let heard = heard();
    for seed in 0..60 {
        for &(at, by) in heard.beats.iter().filter(|beat| beat.1 > 0.5) {
            let shakes = |t: f32| follow(seed, &heard, t).shakes[0];
            let peak = (0..30).map(|n| shakes(at + 0.01 * n as f32));
            let peak = peak.fold(0.0, f32::max);
            assert!(peak > 0.6 * by * by, "{seed}: {peak} at {at}");
        }
    }
}

#[test]
fn a_heard_laugh_never_jumps() {
    let heard = heard();
    for seed in 0..60 {
        let film: Vec<Laugh> = (0..6 * RATE)
            .map(|n| follow(seed, &heard, n as f32 / RATE as f32))
            .collect();
        for pair in film.windows(2) {
            for axis in 0..3 {
                let speed = (pair[1].head[axis] - pair[0].head[axis]).abs() * RATE as f32;
                assert!(speed < 140.0, "{seed}: {speed} degrees a second");
            }
            let opens = (pair[1].mouth - pair[0].mouth).abs() * RATE as f32;
            assert!(opens < 14.0, "{seed}: the mouth opens by {opens} a second");
        }
    }
}

#[test]
fn a_long_laugh_costs_no_jump_when_old_bouts_are_dropped() {
    for n in 0..4000 {
        let (a, b) = (laugh(3, n as f32 * 0.05), laugh(3, n as f32 * 0.05 + 0.005));
        for axis in 0..3 {
            assert!((a.head[axis] - b.head[axis]).abs() < 0.8);
        }
        assert!((a.mouth - b.mouth).abs() < 0.12 && (a.eyes - b.eyes).abs() < 0.1);
    }
}
