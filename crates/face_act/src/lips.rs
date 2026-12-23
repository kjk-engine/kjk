//! How the lips and the jaw move for the sounds of a line. Every sound pulls
//! each measure of the mouth to a target. It begins to pull before it is
//! heard and lets go after it, so a sound is shaped by its neighbours and the
//! mouth prepares for what comes next. The numbers in `speech.json` were
//! fitted to films of 13 people who speak (docs/FACE.md).

use std::collections::BTreeMap;
use std::sync::OnceLock;

use serde::Deserialize;

use crate::line::Line;

/// What is measured of a mouth, in distances between the eyes and against
/// the resting face.
pub const MEASURES: usize = 9;
pub const GAP: usize = 0;
pub const UPPER: usize = 1;
pub const LOWER: usize = 2;
pub const JAW: usize = 3;
pub const WIDTH: usize = 4;
pub const CORNER: usize = 5;
pub const OUT: usize = 6;
pub const THICK_UPPER: usize = 7;
pub const THICK_LOWER: usize = 8;

pub type Mouth = [f32; MEASURES];

/// One sound's pull on every measure.
#[derive(Debug, Clone, Deserialize)]
struct Sound {
    /// Where it pulls the measure to.
    target: Mouth,
    /// How hard it pulls against its neighbours (a logarithm).
    pull: Mouth,
    /// How long (seconds) before its start and after its end it pulls half
    /// as hard, and how softly the pull comes and goes.
    lead: Mouth,
    lag: Mouth,
    comes: Mouth,
    goes: Mouth,
    /// How much further it goes for each 10 dB.
    louder: Mouth,
}

#[derive(Debug, Deserialize)]
struct Table {
    sounds: BTreeMap<String, Sound>,
    /// How much further the mouth goes for each 10 dB at that very moment.
    now: Mouth,
}

fn table() -> &'static Table {
    static TABLE: OnceLock<Table> = OnceLock::new();
    TABLE.get_or_init(|| {
        serde_json::from_str(include_str!("speech.json")).expect("the crate's own table")
    })
}

/// The sounds that the lips close for, and those that need the lower lip at
/// the upper teeth.
pub const SHUTS: [&str; 3] = ["B", "M", "P"];
pub const TUCKS: [&str; 2] = ["F", "V"];
/// Those that the teeth close for.
pub const HISSES: [&str; 6] = ["S", "Z", "SH", "ZH", "CH", "JH"];
pub const PAUSE: &str = "SIL";

/// How the mouth moves in a line.
#[derive(Debug, Clone, Default)]
pub struct Movement {
    /// The mouth at each moment.
    pub mouth: Vec<Mouth>,
    /// How far the lips are held shut, and the lower lip against the teeth.
    pub seal: Vec<f32>,
    pub tuck: Vec<f32>,
    /// How far the teeth are held together.
    pub teeth: Vec<f32>,
    /// How much the line is spoken at that moment, from 0 in a long pause to 1.
    pub speaks: Vec<f32>,
}

fn log_sigmoid(x: f32) -> f32 {
    -(1.0 + (-x.clamp(-60.0, 60.0)).exp()).ln()
}

/// The opening is never less than nothing, and nears it softly.
pub(crate) fn above_nothing(gap: f32) -> f32 {
    (1.0 + (gap * 60.0).min(60.0).exp()).ln() / 60.0
}

pub(crate) fn smooth(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// 1 between `from` and `to`, with ramps of `soft` seconds outside.
pub(crate) fn plateau(t: f32, from: f32, to: f32, soft: f32) -> f32 {
    smooth(1.0 - (from - t).max(t - to).max(0.0) / soft)
}

/// When a part of the mouth is held for one sound, and how long (seconds) it
/// takes to get there and to let go again.
struct Hold {
    from: f32,
    to: f32,
    comes: f32,
    goes: f32,
}

impl Hold {
    fn at(&self, t: f32) -> f32 {
        smooth(
            1.0 - ((self.from - t) / self.comes)
                .max((t - self.to) / self.goes)
                .max(0.0),
        )
    }
}

/// The holds for the sounds in `names`, in order.
fn holds(
    spans: &[(&str, f32, f32)],
    names: &[&str],
    soft: f32,
    least: f32,
    early: f32,
) -> Vec<Hold> {
    (spans.iter())
        .filter(|(name, ..)| names.contains(name))
        .map(|&(_, start, end)| {
            let middle = (start + end) / 2.0 - early;
            let half = (0.36 * (end - start)).max(least / 2.0);
            Hold {
                from: middle - half,
                to: middle + half,
                comes: soft,
                goes: soft,
            }
        })
        .collect()
}

/// Two holds that follow each other closely, like the two M in "time you
/// make" or the F and the M in "from", let go and come faster, so the mouth
/// still opens between them.
fn part_between(shuts: &mut [Hold], tucks: &mut [Hold]) {
    let mut all: Vec<&mut Hold> = shuts.iter_mut().chain(tucks).collect();
    all.sort_by(|a, b| a.from.total_cmp(&b.from));
    for n in 1..all.len() {
        let between = all[n].from - all[n - 1].to;
        if between > 2.0 * FASTEST_S {
            all[n - 1].goes = all[n - 1].goes.min(between / 2.0);
            all[n].comes = all[n].comes.min(between / 2.0);
        }
    }
}

/// How long (seconds) the lips take to close for a B, M or P and to part
/// again, and how long they are shut at least.
const SHUT_SOFT_S: f32 = 0.06;
const SHUT_LEAST_S: f32 = 0.034;
/// How much earlier (seconds) than the middle of the sound the lips are shut.
/// The bones and the picture take about that long to follow.
const HELD_EARLY_S: f32 = 0.013;
/// The same for the lower lip at the teeth.
const TUCK_SOFT_S: f32 = 0.07;
const TUCK_LEAST_S: f32 = 0.04;
/// The lips never close or part faster than in this many seconds.
const FASTEST_S: f32 = 0.03;
/// The same for the jaw, which is slower.
const TEETH_SOFT_S: f32 = 0.1;
const TEETH_LEAST_S: f32 = 0.05;
/// Pauses up to the first number (seconds) do not close the mouth, and those
/// from the second number on let it rest.
const PAUSES_S: (f32, f32) = (0.18, 0.5);

/// The movement of the mouth in `line` at each of `times` (seconds from the
/// start of the recording). It is as large as the filmed people made it on
/// average.
pub fn movement(line: &Line, times: &[f32]) -> Movement {
    let table = table();
    let pause = &table.sounds[PAUSE];
    // Silence goes on before the first sound and after the last.
    let mut sounds: Vec<(&str, &Sound, f32, f32, f32)> = Vec::new();
    for (name, start, end) in line.spans() {
        let sound = table.sounds.get(name).unwrap_or(pause);
        let loud = line.loudness_at((start + end) / 2.0) / 10.0;
        sounds.push((name, sound, start, end, loud.clamp(-2.5, 0.5)));
    }
    if let Some(first) = sounds.first_mut() {
        if first.0 == PAUSE {
            first.2 = -1.0;
        } else {
            let start = first.2;
            sounds.insert(0, (PAUSE, pause, -1.0, start, -2.5));
        }
    }
    if let Some(last) = sounds.last_mut() {
        if last.0 == PAUSE {
            last.3 += 1.0;
        } else {
            let end = last.3;
            sounds.push((PAUSE, pause, end, end + 1.0, -2.5));
        }
    }
    let spans: Vec<(&str, f32, f32)> = sounds.iter().map(|s| (s.0, s.2, s.3)).collect();
    let mut shuts = holds(&spans, &SHUTS, SHUT_SOFT_S, SHUT_LEAST_S, HELD_EARLY_S);
    let mut tucks = holds(&spans, &TUCKS, TUCK_SOFT_S, TUCK_LEAST_S, HELD_EARLY_S);
    part_between(&mut shuts, &mut tucks);
    let hisses = holds(&spans, &HISSES, TEETH_SOFT_S, TEETH_LEAST_S, 0.0);
    let mut moved = Movement::default();
    for &t in times {
        let near = || (sounds.iter()).filter(|s| s.2 - 0.6 < t && t < s.3 + 0.6);
        let now = (line.loudness_at(t) / 10.0).clamp(-2.5, 0.5);
        let mut mouth = [0.0; MEASURES];
        for (m, out) in mouth.iter_mut().enumerate() {
            let force = |s: &(&str, &Sound, f32, f32, f32)| {
                s.1.pull[m]
                    + log_sigmoid((t - s.2 + s.1.lead[m]) / s.1.comes[m])
                    + log_sigmoid((s.3 - t + s.1.lag[m]) / s.1.goes[m])
            };
            let most = near().map(force).fold(f32::NEG_INFINITY, f32::max);
            let (mut sum, mut total) = (0.0, 0.0);
            for s in near() {
                let share = (force(s) - most).exp();
                sum += share * s.1.target[m] * (1.0 + s.1.louder[m] * s.4);
                total += share;
            }
            *out = sum / total.max(1e-9) * (1.0 + table.now[m] * now);
        }
        mouth[GAP] = above_nothing(mouth[GAP]);
        moved.mouth.push(mouth);
        let most = |holds: &[Hold]| holds.iter().map(|h| h.at(t)).fold(0.0, f32::max);
        let seal = most(&shuts);
        moved.seal.push(seal);
        moved.tuck.push(most(&tucks).min(1.0 - seal));
        moved.teeth.push(most(&hisses));
        let quiet = (sounds.iter().filter(|s| s.0 == PAUSE))
            .map(|s| {
                let deep = smooth((s.3 - s.2 - PAUSES_S.0) / (PAUSES_S.1 - PAUSES_S.0));
                deep * plateau(t, s.2 + 0.16, s.3 - 0.12, 0.14)
            })
            .fold(0.0, f32::max);
        moved.speaks.push(1.0 - quiet);
    }
    // At rest the mouth is as the resting face has it.
    for (mouth, speaks) in moved.mouth.iter_mut().zip(&moved.speaks) {
        for value in mouth.iter_mut() {
            *value *= speaks;
        }
    }
    moved
}

#[cfg(test)]
mod tests {
    use super::*;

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
        let times: Vec<f32> = (0..140).map(|n| n as f32 / 100.0).collect();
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
        assert!(moved.mouth[10][GAP] < 0.02 && moved.mouth[139][GAP] < 0.02);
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
    fn an_s_before_oo_is_rounder_than_before_ee() {
        let word = |vowel| {
            let said = [("SIL", 0.0), ("S", 0.5), (vowel, 0.62), ("SIL", 0.8)];
            movement(&line(&said, 1.2), &[0.57]).mouth[0]
        };
        let (sue, see) = (word("UW"), word("IY"));
        assert!(sue[WIDTH] < see[WIDTH] - 0.03, "{sue:?} {see:?}");
    }
}
