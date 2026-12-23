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

/// The sounds that the lips close for.
pub const SHUTS: [&str; 3] = ["B", "M", "P"];
/// Those that the teeth close for.
pub const HISSES: [&str; 6] = ["S", "Z", "SH", "ZH", "CH", "JH"];
pub const PAUSE: &str = "SIL";
/// The sounds that a speaker makes with the corners of the mouth apart, and
/// how far apart they go for each, from 0 to 1.
const SPREADS: [(&str, f32); 16] = [
    ("IY", 1.0),
    ("EY", 1.0),
    ("IH", 0.8),
    ("EH", 0.8),
    ("AE", 0.8),
    ("Y", 0.6),
    ("AY", 0.45),
    ("S", 0.5),
    ("Z", 0.5),
    ("T", 0.35),
    ("D", 0.35),
    ("N", 0.35),
    ("F", 0.45),
    ("V", 0.45),
    ("K", 0.3),
    ("L", 0.3),
];
/// How long (seconds) the corners take to go apart and to come back.
const SPREAD_SOFT_S: f32 = 0.09;

/// How the mouth moves in a line.
#[derive(Debug, Clone, Default)]
pub struct Movement {
    /// The mouth at each moment.
    pub mouth: Vec<Mouth>,
    /// How far apart (eye distances) the lips are at least, whatever the feeling
    /// does to them.
    pub least: Vec<f32>,
    /// How far the lips are held shut, and the lower lip against the teeth.
    pub seal: Vec<f32>,
    pub tuck: Vec<f32>,
    /// How far the teeth are held together.
    pub teeth: Vec<f32>,
    /// How far the corners of the mouth are apart, from 0 to 1.
    pub spread: Vec<f32>,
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
    /// Whether the lips are shut, and not the lower lip at the teeth.
    shuts: bool,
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
                shuts: names == SHUTS,
            }
        })
        .collect()
}

/// Two holds that follow each other closely, like the two M in "time you
/// make" or the F and the M in "from", let go and come faster, so the mouth
/// still opens between them. Returns the middle of each such opening and how
/// long (seconds) it lasts.
fn part_between(
    spans: &[(&str, f32, f32)],
    shuts: &mut [Hold],
    tucks: &mut [Hold],
) -> Vec<(f32, f32)> {
    let mut all: Vec<&mut Hold> = shuts.iter_mut().chain(tucks).collect();
    all.sort_by(|a, b| a.from.total_cmp(&b.from));
    let mut parts = Vec::new();
    for n in 1..all.len() {
        let between = all[n].from - all[n - 1].to;
        let sound = spans.iter().any(|(_, start, end)| {
            let middle = (start + end) / 2.0;
            all[n - 1].to < middle && middle < all[n].from
        });
        if !sound && all[n - 1].shuts == all[n].shuts {
            // The M and the P in "seem possible" are one closing of the lips.
            all[n - 1].to = all[n - 1].to.max(all[n].from);
        } else if between > 2.0 * FASTEST_S {
            all[n - 1].goes = all[n - 1].goes.min(between / 2.0);
            all[n].comes = all[n].comes.min(between / 2.0);
            if between < PARTS_S {
                parts.push(((all[n].from + all[n - 1].to) / 2.0, between));
            }
        }
    }
    parts
}

/// Two closed sounds that lie closer together than this (seconds) have a
/// short opening between them.
const PARTS_S: f32 = 0.16;
/// How wide that opening is at least (eye distances) for each second between
/// the two sounds, and at most.
const PARTS_GAP: (f32, f32) = (0.8, 0.055);
/// Nobody speaks a vowel through closed lips, so the mouth is at least this
/// open (eye distances) in each of them. Faces with full lips need it in quiet
/// words.
const VOWEL_GAP: f32 = 0.04;
/// The same for a W, which is round but never shut.
const W_GAP: f32 = 0.03;
const VOWELS: [&str; 15] = [
    "AA", "AE", "AH", "AO", "AW", "AY", "EH", "ER", "EY", "IH", "IY", "OW", "OY", "UH", "UW",
];

/// How long (seconds) the lips take to close for a B, M or P and to part
/// again, and how long they are shut at least.
const SHUT_SOFT_S: f32 = 0.06;
const SHUT_LEAST_S: f32 = 0.034;
/// How much earlier (seconds) than the middle of the sound the lips are shut.
/// The bones and the picture take about that long to follow.
const HELD_EARLY_S: f32 = 0.013;
/// The same for the lower lip at the teeth.
const TUCK_SOFT_S: f32 = 0.05;
const TUCK_LEAST_S: f32 = 0.04;
const F_EARLY_S: f32 = 0.026;
/// A V is shorter than an F, and the lip leaves the teeth later after it.
const V_EARLY_S: f32 = 0.038;
/// The lips never close or part faster than in this many seconds.
const FASTEST_S: f32 = 0.03;
/// The same for the jaw, which is slower.
const TEETH_SOFT_S: f32 = 0.1;
const TEETH_LEAST_S: f32 = 0.05;
/// Pauses up to the first number (seconds) do not close the mouth, and those
/// from the second number on let it rest.
const PAUSES_S: (f32, f32) = (0.18, 0.5);
/// How long (seconds) the mouth takes to come to rest after the last sound
/// before a pause, and how long before the next sound it gets ready again.
const SETTLES_S: f32 = 0.55;
const READIES_S: f32 = 0.34;

/// How long (seconds) the silence lasts before and after a line.
const ROUND_S: f32 = 2.0;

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
            first.2 = -ROUND_S;
        } else {
            let start = first.2;
            sounds.insert(0, (PAUSE, pause, -ROUND_S, start, -2.5));
        }
    }
    if let Some(last) = sounds.last_mut() {
        if last.0 == PAUSE {
            last.3 += ROUND_S;
        } else {
            let end = last.3;
            sounds.push((PAUSE, pause, end, end + ROUND_S, -2.5));
        }
    }
    let spans: Vec<(&str, f32, f32)> = sounds.iter().map(|s| (s.0, s.2, s.3)).collect();
    let mut shuts = holds(&spans, &SHUTS, SHUT_SOFT_S, SHUT_LEAST_S, HELD_EARLY_S);
    let mut tucks = holds(&spans, &["F"], TUCK_SOFT_S, TUCK_LEAST_S, F_EARLY_S);
    tucks.extend(holds(&spans, &["V"], TUCK_SOFT_S, TUCK_LEAST_S, V_EARLY_S));
    let parts = part_between(&spans, &mut shuts, &mut tucks);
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
        let most = |holds: &[Hold]| holds.iter().map(|h| h.at(t)).fold(0.0, f32::max);
        let seal = most(&shuts);
        let between = parts.iter().map(|&(middle, long)| {
            let gap = (PARTS_GAP.0 * long).min(PARTS_GAP.1);
            gap * plateau(t, middle, middle, 0.6 * long)
        });
        let vowels = (spans.iter().filter(|s| VOWELS.contains(&s.0))).map(|&(_, start, end)| {
            let quarter = 0.25 * (end - start);
            VOWEL_GAP * plateau(t, start + quarter, end - quarter, quarter + 0.02)
        });
        let rounds = (spans.iter().filter(|s| s.0 == "W"))
            .map(|&(_, start, end)| W_GAP * plateau(t, start, end, 0.05));
        let least = between.chain(vowels).chain(rounds).fold(0.0, f32::max);
        let more = (least - mouth[GAP]).max(0.0) * (1.0 - seal);
        mouth[GAP] += more;
        mouth[LOWER] += more;
        mouth[JAW] += 0.5 * more;
        moved.mouth.push(mouth);
        moved.least.push(least);
        moved.seal.push(seal);
        moved.tuck.push(most(&tucks).min(1.0 - seal));
        moved.teeth.push(most(&hisses));
        let spread = spans.iter().filter_map(|&(name, start, end)| {
            let (_, far) = SPREADS.iter().find(|(of, _)| *of == name)?;
            // The second half of an "ay" is an "ee".
            let start = if name == "AY" {
                (start + end) / 2.0
            } else {
                start
            };
            Some(far * plateau(t, start + 0.02, end - 0.02, SPREAD_SOFT_S))
        });
        moved.spread.push(spread.fold(0.0, f32::max));
        let quiet = (sounds.iter().filter(|s| s.0 == PAUSE))
            .map(|s| {
                let deep = smooth((s.3 - s.2 - PAUSES_S.0) / (PAUSES_S.1 - PAUSES_S.0));
                deep * smooth((t - s.2) / SETTLES_S) * smooth((s.3 - t) / READIES_S)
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
}
