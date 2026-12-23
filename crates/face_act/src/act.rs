//! The performance of a line: speech, feelings, head, eyes and blinks put
//! together. The numbers for the head, the brows and the blinks come from
//! studies of filmed speakers and from our own measurements of such films
//! (docs/FACE.md).

use std::collections::BTreeMap;

use crate::cues::Emotion;
use crate::line::{Line, Moment};
use crate::lips::{
    self, CORNER, GAP, JAW, LOWER, OUT, THICK_LOWER, THICK_UPPER, UPPER, WIDTH, plateau, smooth,
};
use crate::muscles::{self, Muscles};
use crate::take::Take;

/// How many moments a take has a second.
const RATE: f32 = 60.0;
/// How long (seconds) the performance goes on after the recording. The mouth
/// and the head need that long to come to rest.
const AFTER_S: f32 = 1.0;
/// How a feeling changes the mouth of somebody who speaks. It comes from the
/// same films as the table of the sounds.
struct Tone {
    /// How much larger each measure moves with a strong feeling, and how far
    /// the whole mouth shifts.
    gain: lips::Mouth,
    shift: lips::Mouth,
    /// The table is an average of many people, so it moves less than any one
    /// of them. This much further from its middle each measure goes.
    size: lips::Mouth,
}

const PLAIN: Tone = Tone {
    gain: [1.0; lips::MEASURES],
    shift: [0.0; lips::MEASURES],
    size: [1.35, 1.3, 1.4, 1.5, 1.15, 1.1, 1.35, 1.5, 1.6],
};
const GLAD: Tone = Tone {
    gain: [1.23, 1.4, 1.34, 1.6, 1.8, 1.4, 1.8, 1.21, 1.6],
    shift: [
        0.043, 0.025, 0.004, 0.005, 0.108, 0.074, 0.022, 0.003, -0.02,
    ],
    size: [1.25, 1.15, 1.25, 1.3, 0.9, 1.05, 1.1, 1.3, 1.5],
};
const SAD: Tone = Tone {
    gain: [0.93, 0.86, 0.96, 1.1, 1.08, 0.69, 1.06, 0.9, 1.6],
    shift: [
        0.017, -0.01, 0.02, 0.019, -0.002, -0.024, -0.002, 0.01, -0.005,
    ],
    size: [1.35, 1.45, 1.35, 1.45, 1.25, 1.6, 1.6, 1.6, 1.4],
};
const ANGRY: Tone = Tone {
    gain: [1.48, 1.31, 1.44, 1.74, 2.3, 1.03, 1.94, 1.3, 1.68],
    shift: [
        0.02, -0.01, 0.024, 0.016, -0.007, -0.019, -0.004, 0.009, -0.013,
    ],
    size: [1.35, 1.5, 1.45, 1.45, 1.3, 1.9, 1.8, 1.3, 1.5],
};
const AFRAID: Tone = Tone {
    gain: [0.95, 1.02, 0.97, 1.14, 1.4, 0.75, 1.21, 1.08, 1.42],
    shift: [
        0.044, -0.012, 0.045, 0.03, -0.015, -0.033, -0.007, 0.01, -0.001,
    ],
    size: [1.55, 1.5, 1.65, 1.8, 1.3, 1.9, 1.6, 1.5, 1.6],
};

/// What a feeling does to a speaking mouth, if the films say so, and how much
/// of it each feeling has.
fn tone(emotion: Emotion) -> Option<(Tone, f32)> {
    Some(match emotion {
        Emotion::Sad => (SAD, 1.0),
        Emotion::Afraid | Emotion::Surprised => (AFRAID, 1.0),
        Emotion::Angry | Emotion::Disgusted | Emotion::Pain => (ANGRY, 1.0),
        Emotion::Happy | Emotion::Grin | Emotion::Laughing => (GLAD, 1.0),
        Emotion::Smile => (GLAD, 0.75),
        Emotion::Polite => (GLAD, 0.45),
        _ => return None,
    })
}

/// The gain, the shift and the size of a mouth that speaks with these
/// feelings, and the share of them that the films know. A feeling of 0.8
/// counts as strong.
fn toned(feel: &BTreeMap<String, f32>) -> ([lips::Mouth; 3], f32) {
    let mut all = [PLAIN.gain, PLAIN.shift, PLAIN.size];
    let (mut known, mut whole) = (0.0, 0.0);
    for (name, amount) in feel {
        let Some(emotion) = Emotion::named(name) else {
            continue;
        };
        whole += amount;
        let Some((to, of)) = tone(emotion) else {
            continue;
        };
        known += amount;
        let share = (amount / 0.8 * of).clamp(0.0, 1.25);
        for (all, (to, plain)) in all.iter_mut().zip([
            (to.gain, PLAIN.gain),
            (to.shift, PLAIN.shift),
            (to.size, PLAIN.size),
        ]) {
            for (m, value) in all.iter_mut().enumerate() {
                *value += (to[m] - plain[m]) * share;
            }
        }
    }
    (all, if whole > 0.0 { known / whole } else { 0.0 })
}

/// Where no script says what the character feels, the sound alone tells how
/// far the mouth opens. Actors open it about a quarter further than the
/// speakers in the films of the table do when they are equally loud.
const OPENS_UNDIRECTED: f32 = 1.25;
/// The sound tells little about the rest, and a guess that is too large looks
/// worse than one that is too small. So the opening varies this much less, and
/// the corners of the mouth move apart only this far.
const VARIES_UNDIRECTED: f32 = 0.85;
const WIDTH_UNDIRECTED: f32 = 0.7;

/// Whether a script says what the character feels.
fn directed(line: &Line) -> bool {
    line.acting.iter().any(|moment| moment.feel.is_some())
}

/// How strong the feelings are together, from 0 to 1.
fn heat(feel: &BTreeMap<String, f32>) -> f32 {
    feel.values().sum::<f32>().clamp(0.0, 1.0)
}

/// How much of what a feeling does to each measure of the mouth stays while
/// the character speaks.
const FELT_IN_SPEECH: lips::Mouth = [0.35, 0.55, 0.35, 0.3, 0.75, 0.85, 0.7, 0.5, 0.5];

/// How much a feeling comes and goes while it lasts, and how much stronger
/// it shows where the voice is 10 dB louder.
const WAVERS: f32 = 0.1;
const SWELLS: f32 = 0.35;

/// How much less a full smile gives way to a rounded sound, from 0 to 1.
const SMILE_STAYS: f32 = 0.9;

/// How much more one side of the face moves than the other: always, and
/// changing slowly. Nobody's face is quite even.
const UNEVEN: (f32, f32) = (0.07, 0.08);
/// The share of this that a mouth keeps while it speaks.
const UNEVEN_SPEECH: f32 = 0.4;

/// A speaker parts the lips to breathe in before the voice begins: how long
/// (seconds) before the first sound they start to, and when they are open.
const PARTS_S: (f32, f32) = (0.42, 0.03);
/// How far they part for a breath of depth 1.
const BREATH_GAP: f32 = 0.16;
/// How far a deep breath raises the head (degrees) and the brows.
const BREATH_DEG: f32 = 1.2;
const BREATH_BROWS: f32 = 0.12;

/// Every syllable moves the brows and the lids a little, now one way and now
/// the other: how strongly the controls, and for how long (seconds).
const BEAT_BROWS: f32 = 0.05;
const BEAT_LIDS: f32 = 0.05;
const BEAT_S: f32 = 0.09;

/// The head is heavy and the face is soft. Each movement is spread over this
/// time (seconds), so nothing starts or stops at once: the head, the lips and
/// the jaw, and the rest of the face.
const HEAD_SOFT_S: f32 = 0.085;
const LIPS_SOFT_S: f32 = 0.024;
const FACE_SOFT_S: f32 = 0.05;
/// How much of what a script says about liveliness goes to the head.
const HEAD_LIVELY: f32 = 0.4;
/// How far (eye distances) the lips stay apart in a pause within a line. The
/// mouth of a speaker who goes on in a moment does not shut.
const PAUSE_GAP: f32 = 0.035;
/// How far the corners of a speaking mouth sink with closed lips, and how
/// much further for each eye distance that it opens.
const CORNERS_LOWEST: (f32, f32) = (0.012, 0.14);
/// While the lips are shut for a B, M or P, the mouth is no narrower than this
/// and its corners are no lower than the second number. Lips that are narrow,
/// thick and low at the corners are the pout of a small child.
const SHUT_NARROW: f32 = 0.005;
const SHUT_LOW: f32 = 0.006;
/// The share of a feeling's low corners and raised chin that a speaker shows.
/// The whole of it is for a face that keeps silent. On a mouth that speaks it
/// pushes the lower lip out like that of a sulking child, and an adult shows a
/// feeling with the brows and the eyes.
const SULKS: f32 = 0.4;
/// How far the upper lip comes down for an open sound at most.
const UPPER_LOWEST: f32 = 0.03;
/// How much wider the mouth gets for an "ee" or an "ay" than the table of the
/// sounds says, and how far its corners rise with it. The table is a mean over
/// quick sentences. Speakers in close-up spread the lips further, and without
/// it every open mouth looks like an O.
const SPREAD_WIDE: f32 = 0.075;
const SPREAD_UP: f32 = 0.018;
/// How narrow a rounded mouth is at most.
const ROUND_NARROW: f32 = 0.16;
/// The share of the opening that an S, a T or an SH keeps. The lower lip
/// covers the lower teeth.
const TEETH_OPEN: f32 = 0.7;
/// How far the mouth of a character opens, against the actors in the films.
/// Their sentences are single and strongly acted. A strong feeling opens the
/// mouth further, up to the second number.
const OPENS_DIRECTED: (f32, f32) = (0.85, 0.95);

/// Speakers begin a line with the head raised a little and end it with the
/// head lowered: how far (degrees) each way.
const FALLS_DEG: f32 = 2.0;

/// A speaker who looks at someone looks from one eye to the other and at the
/// mouth. These are the places (degrees), and how often each has its turn.
const GLANCES: [([f32; 2], f32); 3] =
    [([-2.3, 0.5], 0.42), ([2.3, 0.4], 0.42), ([0.2, -4.2], 0.16)];
/// How long (seconds) the eyes stay at one of them.
const GLANCE_S: (f32, f32) = (0.3, 1.5);

/// A pause of this length (seconds) ends a phrase, and one of the second
/// length lets the character take a breath.
const PHRASE_S: f32 = 0.16;
const BREATH_S: f32 = 0.42;

/// How far (degrees) an ordinary stress moves the head, how far each phrase
/// turns, raises and tilts it, and how far a semitone of the voice does.
const STRESS_DEG: f32 = 2.4;
const PHRASE_DEG: [f32; 3] = [2.5, 1.2, 1.7];
const SEMITONE_DEG: [f32; 3] = [0.2, 0.45, 0.25];
/// The same for 1 dB of its loudness.
const DECIBEL_DEG: [f32; 3] = [0.0, 0.11, 0.06];
/// Quieter than this (decibels) moves the head no further.
const QUIET_DB: f32 = -20.0;
/// The share of a look that the head goes along with, to the side and up or
/// down.
const HEAD_LOOKS: [f32; 2] = [0.34, 0.2];

/// Blinks while speaking: about one in this many seconds, and never two
/// within the second number.
const BLINK_EVERY_S: f32 = 2.6;
const BLINK_LEAST_S: f32 = 1.6;
/// How often a second blink follows at once, and how much slower than the
/// fastest the slowest blink is.
const BLINK_TWICE: f32 = 0.06;
const BLINK_SLOWER: f32 = 0.6;

/// How much further a vowel opens the mouth under a full stress.
const STRESS_OPENS: f32 = 0.3;

/// The share of the first feeling that shows before the character draws
/// breath to speak. The rest comes with the breath.
const BEFORE_VOICE: f32 = 0.7;

/// A strong sadness or fear makes the chin, the lips and the inner brows
/// tremble: from which strength on, how much, and how often in a second.
const TREMBLES_FROM: f32 = 0.7;
const TREMBLES: f32 = 0.16;
const TREMBLE_HZ: f32 = 6.3;

/// How far apart the lips stay after the last word, or in a pause, of someone
/// with these feelings. The expressions that open the mouth do so themselves.
fn parted(feel: &BTreeMap<String, f32>) -> f32 {
    let of = |name: &String| match Emotion::named(name) {
        Some(Emotion::Angry | Emotion::Pain) => 0.1,
        Some(Emotion::Sad) => 0.045,
        Some(Emotion::Afraid | Emotion::Surprised) => 0.05,
        _ => 0.0,
    };
    feel.iter()
        .map(|(name, amount)| amount.min(1.0) * of(name))
        .sum()
}

/// The strength of every control at one moment, by its name with its side.
type Strengths = BTreeMap<String, f32>;

fn sides(name: &str) -> Vec<String> {
    const MIDDLE: [&str; 9] = [
        "jaw_drop",
        "jaw_thrust",
        "jaw_sideways_left",
        "jaw_sideways_right",
        "lips_toward",
        "chin_raiser_b",
        "chin_raiser_t",
        "mouth_left",
        "mouth_right",
    ];
    let whole = MIDDLE.contains(&name)
        || name.starts_with("tongue")
        || name.ends_with("_l")
        || name.ends_with("_r");
    if whole {
        vec![name.to_string()]
    } else {
        vec![format!("{name}_l"), format!("{name}_r")]
    }
}

/// The part of the face that a control belongs to: the brows, the eyes and
/// cheeks, or the mouth.
fn part(name: &str) -> usize {
    if name.contains("brow") {
        0
    } else if name.contains("lid") || name.contains("cheek") || name.starts_with("eyes") {
        1
    } else {
        2
    }
}

/// Numbers that look random and are the same for the same line every time.
struct Dice(u64);

impl Dice {
    fn new(line: &Line) -> Dice {
        let text = (line.text.bytes()).chain(line.sounds.iter().flat_map(|s| s.0.bytes()));
        Dice(text.fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
        }))
    }

    /// From 0 to 1.
    fn roll(&mut self) -> f32 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((z ^ (z >> 31)) >> 40) as f32 / (1u64 << 24) as f32
    }

    /// From -1 to 1, and never close to 0.
    fn side(&mut self) -> f32 {
        let size = 0.45 + 0.55 * self.roll();
        if self.roll() < 0.5 { -size } else { size }
    }
}

/// One change of a track: when it begins, how long it takes, what it leads
/// to, and the feeling whose parts come one after another.
struct Change {
    start: f32,
    over: f32,
    to: Strengths,
    of: Option<Emotion>,
}

/// Strengths that change from one entry to the next.
#[derive(Default)]
struct Track(Vec<Change>);

impl Track {
    fn at(&self, t: f32) -> Strengths {
        let mut now = Strengths::new();
        for change in self.0.iter().take_while(|change| change.start <= t) {
            let share = |control: &str| {
                let (from, to) = change.of.map_or((0.0, 1.0), |of| of.beat(control).rise);
                let over = change.over.max(0.02);
                smooth((t - change.start - from * over) / ((to - from) * over))
            };
            for (name, value) in &mut now {
                *value *= 1.0 - share(name);
            }
            for (name, value) in &change.to {
                *now.entry(name.clone()).or_default() += share(name) * value;
            }
        }
        now
    }
}

/// A number that changes from one entry to the next: when each change begins,
/// how long it takes, and what it leads to.
struct Level<const N: usize>(Vec<(f32, f32, [f32; N])>);

impl<const N: usize> Level<N> {
    fn at(&self, t: f32) -> [f32; N] {
        let mut now = [0.0; N];
        for (start, over, to) in &self.0 {
            let share = smooth((t - start) / over.max(0.02));
            for (now, to) in now.iter_mut().zip(to) {
                *now += (to - *now) * share;
            }
        }
        now
    }
}

/// The strengths of the feelings in `feel`, and the strongest of them.
fn feelings(feel: &BTreeMap<String, f32>) -> (Strengths, Option<Emotion>) {
    let mut all = Strengths::new();
    let mut most: Option<(f32, Emotion)> = None;
    for (name, amount) in feel {
        let Some(emotion) = Emotion::named(name) else {
            continue;
        };
        if most.is_none_or(|(was, _)| *amount > was) {
            most = Some((*amount, emotion));
        }
        // The script says where the eyes look.
        let own = (emotion.controls().iter()).filter(|(name, _)| !name.starts_with("eyes_look"));
        for (control, strength) in own {
            for name in sides(control) {
                let value = all.entry(name).or_default();
                *value += amount * strength * (1.0 - *value);
            }
        }
    }
    (all, most.map(|(_, emotion)| emotion))
}

/// A syllable that the voice stresses.
#[derive(Debug, Clone, Copy)]
struct Stress {
    at: f32,
    /// 1 is an ordinary stress.
    by: f32,
    /// Whether it is the strongest of its phrase.
    main: bool,
}

/// The stretches of a line between its pauses.
fn phrases(line: &Line) -> Vec<(f32, f32)> {
    let mut out: Vec<(f32, f32)> = Vec::new();
    let mut paused = f32::INFINITY;
    for (name, start, end) in line.spans() {
        if name == lips::PAUSE {
            paused = end - start;
            continue;
        }
        match out.last_mut() {
            Some(last) if paused < PHRASE_S => last.1 = end,
            _ => out.push((start, end)),
        }
        paused = 0.0;
    }
    out
}

/// The syllables that stand out by their loudness, their pitch and their
/// length, changed as the script says.
fn stresses(line: &Line, phrases: &[(f32, f32)]) -> Vec<Stress> {
    let vowels: Vec<(f32, [f32; 3])> = line
        .spans()
        .filter(|(name, ..)| name.starts_with(['A', 'E', 'I', 'O', 'U']))
        .map(|(_, start, end)| {
            let middle = (start + end) / 2.0;
            let phrase = phrases.iter().find(|p| p.0 <= middle && middle <= p.1);
            // The voice sinks along a phrase, so its height counts against
            // what is usual at that place.
            let sinks = phrase.map_or(0.0, |p| 1.5 - 3.0 * (middle - p.0) / (p.1 - p.0).max(0.2));
            let of = [
                line.loudness_at(middle),
                line.pitch_at(middle) - sinks,
                (end - start).min(0.3),
            ];
            (middle, of)
        })
        .collect();
    let count = vowels.len().max(1) as f32;
    let mean: [f32; 3] =
        std::array::from_fn(|n| vowels.iter().map(|vowel| vowel.1[n]).sum::<f32>() / count);
    let spread: [f32; 3] = std::array::from_fn(|n| {
        let squares = vowels
            .iter()
            .map(|vowel| (vowel.1[n] - mean[n]).powi(2))
            .sum::<f32>();
        (squares / count).sqrt().max(1e-3)
    });
    let score = |vowel: &(f32, [f32; 3])| {
        let z: [f32; 3] = std::array::from_fn(|n| (vowel.1[n] - mean[n]) / spread[n]);
        0.45 * z[0] + 0.5 * z[1] + 0.45 * z[2]
    };
    let scores: Vec<f32> = vowels.iter().map(score).collect();
    let mut found: Vec<Stress> = Vec::new();
    for (vowel, by) in vowels.iter().zip(&scores) {
        let near =
            (vowels.iter().zip(&scores)).filter(|(other, _)| (other.0 - vowel.0).abs() < 0.3);
        if *by > 0.1 && near.into_iter().all(|(_, other)| other <= by) {
            found.push(Stress {
                at: vowel.0,
                by: (0.6 + 0.35 * by).clamp(0.4, 1.5),
                main: false,
            });
        }
    }
    for moment in &line.acting {
        let (Some(by), Some((start, end))) = (moment.stress, line.place(&moment.at)) else {
            continue;
        };
        found.retain(|stress| stress.at < start - 0.05 || stress.at > end + 0.05);
        let within =
            (vowels.iter().zip(&scores)).filter(|(vowel, _)| start <= vowel.0 && vowel.0 <= end);
        let at =
            (within.max_by(|a, b| a.1.total_cmp(b.1))).map_or((start + end) / 2.0, |(v, _)| v.0);
        if by > 0.0 {
            found.push(Stress {
                at,
                by,
                main: false,
            });
        }
    }
    found.sort_by(|a, b| a.at.total_cmp(&b.at));
    for (from, to) in phrases {
        let within = found
            .iter_mut()
            .filter(|stress| (*from..=*to).contains(&stress.at));
        if let Some(most) = within.max_by(|a, b| a.by.total_cmp(&b.by)) {
            most.main = true;
        }
    }
    found
}

/// The mean of each measure of the mouth while the line is spoken.
fn middle_of(moved: &lips::Movement) -> lips::Mouth {
    let spoken: Vec<&lips::Mouth> = (moved.mouth.iter().zip(&moved.speaks))
        .filter(|(_, speaks)| **speaks > 0.98)
        .map(|(mouth, _)| mouth)
        .collect();
    std::array::from_fn(|m| {
        spoken.iter().map(|mouth| mouth[m]).sum::<f32>() / spoken.len().max(1) as f32
    })
}

fn bell(t: f32, at: f32, wide: f32) -> f32 {
    (-0.5 * ((t - at) / wide).powi(2)).exp()
}

/// The part of the jaw's opening that an F or V takes away.
const TUCK_CLOSES: f32 = 0.4;

/// How far a blink that began `since` seconds ago closes the eye. The lids
/// close in 0.065 seconds, stay shut for 0.02 and open in 0.16.
fn blinked(since: f32) -> f32 {
    if since < 0.085 {
        smooth(since / 0.065)
    } else {
        let left = 1.0 - ((since - 0.085) / 0.16).clamp(0.0, 1.0);
        left * left * (3.0 - 2.0 * left)
    }
}

/// The mean of `of` around `t`, to follow the voice as slowly as a head does.
fn slowly(of: impl Fn(f32) -> f32, t: f32, wide: f32) -> f32 {
    const STEPS: i32 = 6;
    let (mut sum, mut total) = (0.0, 0.0);
    for step in -STEPS..=STEPS {
        let by = step as f32 / STEPS as f32;
        let weight = 1.0 - by * by;
        sum += weight * of(t + by * wide);
        total += weight;
    }
    sum / total
}

/// Two digits after the point.
fn short(value: f32) -> f32 {
    (value * 100.0).round() / 100.0
}

/// A curve with each moment spread over its neighbours as a bell `wide`
/// seconds wide. It does not come later than before.
fn softened(curve: &[f32], wide: f32) -> Vec<f32> {
    let wide = wide * RATE;
    let far = (3.0 * wide).ceil() as usize;
    let bell: Vec<f32> = (0..=far)
        .map(|n| (-0.5 * (n as f32 / wide).powi(2)).exp())
        .collect();
    (0..curve.len())
        .map(|n| {
            let near = n.saturating_sub(far)..(n + far + 1).min(curve.len());
            let (mut sum, mut total) = (0.0, 0.0);
            for m in near {
                let weight = bell[m.abs_diff(n)];
                sum += weight * curve[m];
                total += weight;
            }
            sum / total
        })
        .collect()
}

struct Acting {
    felt: Track,
    held: Track,
    speak: Level<1>,
    /// What the feeling does to the mouth's movements: the gain, the shift
    /// and the size, and the share of the feelings that this tells about.
    toned: [Level<{ lips::MEASURES }>; 3],
    known: Level<1>,
    /// How strong the feelings are together.
    heat: Level<1>,
    /// How far the lips stay apart in a pause.
    parted: Level<1>,
    /// The same as the script says it, also before the voice begins.
    apart: Level<1>,
    /// How much the face trembles.
    trembles: Level<1>,
    lively: Level<1>,
    head: Level<3>,
    shake: Level<1>,
    /// Where the eyes look: when they leave, and where they go.
    looks: Vec<(f32, [f32; 2])>,
    /// The same for the small way from one part of a face to another.
    glances: Vec<(f32, [f32; 2])>,
    /// When the voice begins after a breath, and how deep the breath is.
    breaths: Vec<(f32, f32)>,
    blinks: Vec<f32>,
    /// Stretches without a blink.
    stares: Vec<(f32, f32)>,
}

fn when(line: &Line, moment: &Moment) -> Option<f32> {
    let (start, _) = line.place(&moment.at)?;
    Some(if moment.at.is_empty() {
        -line.lead
    } else {
        start - moment.early
    })
}

impl Acting {
    fn read(line: &Line) -> Acting {
        let begins = -line.lead - 1.0;
        let mut size = PLAIN.size;
        if !directed(line) {
            for m in [GAP, UPPER, LOWER, JAW] {
                size[m] *= VARIES_UNDIRECTED;
            }
            size[WIDTH] = WIDTH_UNDIRECTED;
        }
        let mut acting = Acting {
            felt: Track::default(),
            held: Track::default(),
            speak: Level(vec![(begins, 0.0, [1.0])]),
            toned: [PLAIN.gain, PLAIN.shift, size].map(|of| Level(vec![(begins, 0.0, of)])),
            known: Level(vec![(begins, 0.0, [0.0])]),
            heat: Level(vec![(begins, 0.0, [0.0])]),
            parted: Level(vec![(begins, 0.0, [0.0])]),
            apart: Level(vec![(begins, 0.0, [0.0])]),
            trembles: Level(vec![(begins, 0.0, [0.0])]),
            lively: Level(vec![(begins, 0.0, [1.0])]),
            head: Level(Vec::new()),
            shake: Level(Vec::new()),
            looks: Vec::new(),
            glances: Vec::new(),
            breaths: Vec::new(),
            blinks: Vec::new(),
            stares: Vec::new(),
        };
        for moment in &line.acting {
            let Some(start) = when(line, moment) else {
                continue;
            };
            let (over, first) = (moment.over, moment.at.is_empty());
            if let Some(feel) = &moment.feel {
                let (to, of) = feelings(feel);
                // What the character feels from the start is there already.
                let start = if first { begins - over } else { start };
                let (all, known) = toned(feel);
                for (level, to) in acting.toned.iter_mut().zip(all) {
                    level.0.push((start, over, to));
                }
                acting.known.0.push((start, over, [known]));
                acting.heat.0.push((start, over, [heat(feel)]));
                acting.parted.0.push((start, over, [parted(feel)]));
                let shakes: f32 = (feel.iter())
                    .filter(|(name, _)| {
                        let of = Emotion::named(name);
                        matches!(of, Some(Emotion::Sad | Emotion::Afraid))
                    })
                    .map(|(_, amount)| amount)
                    .sum();
                let shakes = ((shakes - TREMBLES_FROM) / (1.0 - TREMBLES_FROM)).clamp(0.0, 1.0);
                acting.trembles.0.push((start, over, [shakes]));
                if first {
                    let some = to
                        .iter()
                        .map(|(name, value)| (name.clone(), value * BEFORE_VOICE))
                        .collect();
                    acting.felt.0.push(Change {
                        start,
                        over,
                        to: some,
                        of,
                    });
                }
                let (start, over) = if first { (-0.42, 0.4) } else { (start, over) };
                acting.felt.0.push(Change {
                    start,
                    over,
                    to,
                    of,
                });
            }
            if let Some(hold) = &moment.hold {
                let to = (hold.iter())
                    .flat_map(|(name, value)| sides(name).into_iter().map(|name| (name, *value)))
                    .collect();
                acting.held.0.push(Change {
                    start,
                    over,
                    to,
                    of: None,
                });
            }
            if let Some(parts) = moment.parts {
                let start = if first { begins - over } else { start };
                acting.apart.0.push((start, over, [parts]));
            }
            if let Some(size) = moment.speak {
                acting.speak.0.push((start, over, [size]));
            }
            if let Some(lively) = moment.lively {
                acting.lively.0.push((start, over, [lively]));
            }
            if let Some(head) = moment.head {
                let start = if first { begins - over } else { start };
                acting.head.0.push((start, over.max(0.35), head));
            }
            if let Some(shake) = moment.shake {
                acting.shake.0.push((start, 0.25, [shake]));
            }
            if let Some(look) = &moment.look {
                acting
                    .looks
                    .push((if first { begins } else { start }, look.degrees()));
            }
            if let Some(depth) = moment.breath {
                let word = line.place(&moment.at).map_or(0.0, |word| word.0);
                acting.breaths.push((word, depth));
            }
            match moment.blink {
                Some(true) => acting.blinks.push(start),
                Some(false) => {
                    let (from, to) = line.place(&moment.at).unwrap_or_default();
                    acting.stares.push((from - 0.5, to + 0.35));
                }
                None => {}
            }
        }
        acting
    }

    /// Adds the breaths and the blinks that the script leaves to the actor.
    fn fill(&mut self, line: &Line, phrases: &[(f32, f32)], dice: &mut Dice) {
        let mut ended = f32::NEG_INFINITY;
        for (start, end) in phrases {
            let told = self.breaths.iter().any(|(at, _)| (at - start).abs() < 0.4);
            if start - ended > BREATH_S && !told {
                self.breaths.push((*start, 0.55 + 0.35 * dice.roll()));
            }
            ended = *end;
        }
        let far =
            |blinks: &[f32], at: f32, least: f32| blinks.iter().all(|b| (b - at).abs() > least);
        let stares = self.stares.clone();
        let free = |at: f32| stares.iter().all(|(from, to)| at < *from || at > *to);
        // With a large movement of the eyes, and where a phrase ends.
        let mut from = [0.0f32; 2];
        for (at, to) in &self.looks {
            let way = (to[0] - from[0]).hypot(to[1] - from[1]);
            if way > 8.0 && free(*at) && far(&self.blinks, *at, BLINK_LEAST_S) {
                self.blinks.push(at - 0.02);
            }
            from = *to;
        }
        for (_, end) in phrases {
            let at = end + 0.02 + 0.12 * dice.roll();
            if free(at) && far(&self.blinks, at, BLINK_LEAST_S) && dice.roll() < 0.85 {
                self.blinks.push(at);
            }
        }
        // Where they are still too few, between two words.
        loop {
            self.blinks.sort_by(f32::total_cmp);
            let edges = [-line.lead - 0.6]
                .into_iter()
                .chain(self.blinks.iter().copied());
            let next = (self.blinks.iter().copied()).chain([line.length + 0.8]);
            let wide = (edges.zip(next))
                .filter(|(a, b)| b - a > 1.55 * BLINK_EVERY_S)
                .find_map(|(a, b)| {
                    let middle = a + (0.38 + 0.24 * dice.roll()) * (b - a);
                    (line.words.iter())
                        .map(|(_, start, _)| start - 0.03)
                        .filter(|at| at - a > BLINK_LEAST_S && b - at > BLINK_LEAST_S && free(*at))
                        .min_by(|x, y| (x - middle).abs().total_cmp(&(y - middle).abs()))
                });
            match wide {
                Some(at) => self.blinks.push(at),
                None => break,
            }
        }
    }

    /// When each blink begins, and how much longer than the fastest it takes.
    /// No two are alike, and now and then a second one follows at once.
    fn lids(&self, dice: &mut Dice) -> Vec<(f32, f32)> {
        let mut lids = Vec::new();
        for at in &self.blinks {
            let slower = dice.roll();
            let pace = 0.9 + BLINK_SLOWER * slower * slower;
            lids.push((*at, pace));
            if dice.roll() < BLINK_TWICE {
                lids.push((
                    at + 0.25 * pace + 0.12 * dice.roll(),
                    0.9 + 0.2 * dice.roll(),
                ));
            }
        }
        lids
    }

    /// Lets the eyes go from one part of the listener's face to another.
    fn glance(&mut self, line: &Line, dice: &mut Dice) {
        let mut at = -line.lead - dice.roll();
        while at < line.length + AFTER_S {
            let mut roll = dice.roll();
            let place = GLANCES.iter().find(|(_, share)| {
                roll -= share;
                roll < 0.0
            });
            let to = place.map_or(GLANCES[0].0, |(to, _)| *to);
            let off = [dice.roll() - 0.5, dice.roll() - 0.5];
            self.glances.push((at, [to[0] + off[0], to[1] + off[1]]));
            // Mostly short, and now and then a long one.
            let long = dice.roll();
            at += GLANCE_S.0 + (GLANCE_S.1 - GLANCE_S.0) * long * long;
        }
    }

    /// Where the eyes look at `t`. They jump there in a few hundredths of a
    /// second.
    fn look(&self, t: f32) -> [f32; 2] {
        let (far, near) = (Acting::jump(&self.looks, t), Acting::jump(&self.glances, t));
        [far[0] + near[0], far[1] + near[1]]
    }

    fn jump(looks: &[(f32, [f32; 2])], t: f32) -> [f32; 2] {
        let mut now = [0.0; 2];
        for (start, to) in looks {
            let way = (to[0] - now[0]).hypot(to[1] - now[1]);
            let share = smooth((t - start) / (0.022 + 0.0024 * way));
            for (now, to) in now.iter_mut().zip(to) {
                *now += (to - *now) * share;
            }
        }
        now
    }

    /// How much of the way the head goes along with the eyes. It leaves a
    /// little later and takes its time.
    fn along(&self, t: f32) -> [f32; 2] {
        let mut now = [0.0; 2];
        for (start, to) in &self.looks {
            let share = smooth((t - start - 0.05) / 0.5);
            for ((now, to), along) in now.iter_mut().zip(to).zip(HEAD_LOOKS) {
                *now += (to * along - *now) * share;
            }
        }
        now
    }
}

/// Plays `line` as its script says.
pub fn perform(line: &Line) -> Take {
    let count = ((line.lead + line.length + AFTER_S) * RATE).ceil() as usize + 1;
    let times: Vec<f32> = (0..count).map(|n| n as f32 / RATE - line.lead).collect();
    let mut dice = Dice::new(line);
    let phrases = phrases(line);
    let stresses = stresses(line, &phrases);
    let mut acting = Acting::read(line);
    acting.fill(line, &phrases, &mut dice);
    let lids = if directed(line) {
        acting.glance(line, &mut dice);
        acting.lids(&mut dice)
    } else {
        acting.blinks.iter().map(|at| (*at, 1.0)).collect()
    };

    // Each phrase has a pose of the head of its own, and each stress its own
    // way: up, or a nod for the main one.
    let mut stands = Level::<3>(Vec::new());
    if directed(line) {
        // Nobody waits for their line with the head quite straight.
        let to = [2.0, 1.2, 1.4].map(|most| most * dice.side());
        stands.0.push((-line.lead - 2.0, 0.1, to));
    }
    let mut before = 1.0f32;
    for (start, _) in &phrases {
        let turn = if dice.roll() < 0.72 {
            -before.signum()
        } else {
            before.signum()
        } * dice.side().abs();
        before = turn;
        let to = [
            turn * PHRASE_DEG[0],
            dice.side() * PHRASE_DEG[1],
            dice.side() * PHRASE_DEG[2],
        ];
        stands.0.push((start - 0.22, 0.62, to));
    }
    let after = [2.0, 1.0, 1.4].map(|most| most * dice.side());
    stands.0.push((line.length - 0.05, 0.9, after));
    let ways: Vec<(f32, f32, f32)> = (stresses.iter())
        .map(|stress| {
            let nods = stress.main || dice.roll() < 0.3;
            (if nods { -1.0 } else { 0.8 }, dice.side(), dice.roll())
        })
        .collect();
    let waves: [(f32, f32); 9] = std::array::from_fn(|n| {
        let speed = [0.31, 0.43, 0.27, 0.93, 1.13, 0.77, 0.23, 0.34, 0.47][n];
        (
            speed * (0.9 + 0.2 * dice.roll()),
            dice.roll() * std::f32::consts::TAU,
        )
    });
    let wave = |n: usize, t: f32| (waves[n].0 * std::f32::consts::TAU * t + waves[n].1).sin();

    // The side that moves more, for the brows, the eyes and cheeks, and the mouth.
    let leans: [f32; 3] = std::array::from_fn(|_| dice.side() * UNEVEN.0);

    // From the first sound to the last.
    let talk = (line.spans())
        .filter(|(name, ..)| *name != lips::PAUSE)
        .fold((line.length, 0.0f32), |talk, (_, start, end)| {
            (talk.0.min(start), talk.1.max(end))
        });
    // Every syllable, with the small movements that go with it.
    let beats: Vec<(f32, [f32; 3])> = (line.spans())
        .filter(|(name, ..)| name.starts_with(['A', 'E', 'I', 'O', 'U']))
        .map(|(_, start, end)| {
            let at = 0.5 * (start + end);
            (at, std::array::from_fn(|_| dice.side()))
        })
        .collect();
    // The side to which the head tilts as the voice rises.
    let side_of_voice = dice.side();

    let mut moved = lips::movement(line, &times);
    let effort = if directed(line) {
        1.0
    } else {
        OPENS_UNDIRECTED * line.effort.clamp(0.5, 2.2)
    };
    for mouth in &mut moved.mouth {
        for m in [GAP, UPPER, LOWER, JAW] {
            mouth[m] *= effort;
        }
    }
    // The place around which speech moves each measure.
    let middle = middle_of(&moved);
    let mut muscles = Muscles::default();
    let mouth_names: Vec<&str> = muscles::names().collect();
    let mut take = Take {
        rate: RATE,
        lead: line.lead,
        blinks: false,
        darts: !directed(line),
        drifts: false,
        ..Take::default()
    };
    for (n, &t) in times.iter().enumerate() {
        let speaks = moved.speaks[n];
        let lively = acting.lively.at(t)[0];
        let mut now = acting.felt.at(t);
        // The feeling follows the voice, and each part of the face wavers in
        // its own way.
        let heat = acting.heat.at(t)[0];
        let voice = slowly(|t| line.loudness_at(t).max(-24.0), t, 0.18);
        let swell = SWELLS * ((voice + 9.0) / 10.0).clamp(-0.6, 0.7) * speaks;
        for (name, value) in &mut now {
            let part = part(name);
            let wavers = 0.6 * wave(part, t) + 0.4 * wave(3 + part, t);
            *value = (*value * (1.0 + WAVERS * wavers + swell)).min(1.0);
        }
        let lay = |now: &mut Strengths, name: &str, value: f32| {
            for name in sides(name) {
                let was = now.entry(name).or_default();
                *was += value * (1.0 - was.clamp(0.0, 1.0));
            }
        };
        if directed(line) {
            for name in ["lip_corner_depressor", "chin_raiser_b", "chin_raiser_t"] {
                for side in sides(name) {
                    if let Some(value) = now.get_mut(&side) {
                        *value *= SULKS;
                    }
                }
            }
        }
        for (name, value) in acting.held.at(t) {
            lay(&mut now, &name, value);
        }

        // The brows go up with some of the stresses, also out of a frown.
        let frown = now.get("brow_lowerer_l").copied().unwrap_or(0.0);
        for (stress, (_, _, roll)) in stresses.iter().zip(&ways) {
            if stress.by < 0.85 || (!stress.main && *roll > 0.45) {
                continue;
            }
            let by = stress.by * lively * (1.2 + heat) * bell(t, stress.at - 0.01, 0.105);
            if by < 0.01 {
                continue;
            }
            if frown > 0.3 {
                for side in sides("brow_lowerer") {
                    if let Some(value) = now.get_mut(&side) {
                        *value *= 1.0 - (0.35 * by).min(0.7);
                    }
                }
            }
            lay(&mut now, "inner_brow_raiser", 0.15 * by);
            lay(&mut now, "outer_brow_raiser", 0.2 * by);
        }

        let (mut air, mut lifts) = (0.0f32, 0.0f32);
        for (start, depth) in &acting.breaths {
            let parts = smooth((t - start + PARTS_S.0) / (PARTS_S.0 - PARTS_S.1));
            air = air.max(depth * parts * (1.0 - smooth((t - start) / 0.12)));
            lifts += depth * bell(t, start - 0.08, 0.2);
        }
        let lift = BREATH_BROWS * lifts.min(1.2);
        if frown > 0.3 {
            lay(&mut now, "outer_brow_raiser", 0.5 * lift);
        } else {
            lay(&mut now, "inner_brow_raiser", lift);
            lay(&mut now, "outer_brow_raiser", lift);
        }
        let mut beat = [0.0f32; 3];
        for (at, by) in beats.iter().filter(|(at, _)| (t - at).abs() < 0.3) {
            for (n, (beat, by)) in beat.iter_mut().zip(by).enumerate() {
                *beat += by * lively * bell(t, at - 0.03 + 0.02 * n as f32, BEAT_S);
            }
        }
        for (name, by) in [
            ("inner_brow_raiser", BEAT_BROWS * (beat[0] + 0.5 * beat[1])),
            ("outer_brow_raiser", BEAT_BROWS * (beat[0] - 0.3 * beat[1])),
            ("brow_lowerer", -0.7 * BEAT_BROWS * beat[0]),
            ("upper_lid_raiser", BEAT_LIDS * beat[2]),
            ("lid_tightener", -BEAT_LIDS * beat[2]),
        ] {
            if by > 0.002 {
                lay(&mut now, name, by);
            }
        }

        let shakes = acting.trembles.at(t)[0];
        if shakes > 0.0 {
            // It comes and goes, and it is never quite even.
            let turn = std::f32::consts::TAU * TREMBLE_HZ * t;
            let comes = (0.5 + 0.7 * wave(3, t) + 0.5 * wave(7, 3.0 * t)).clamp(0.0, 1.0);
            let by = TREMBLES * shakes * comes;
            let [one, two] = [
                0.5 + 0.5 * (turn + 1.5 * wave(4, t)).sin(),
                0.5 + 0.5 * (1.23 * turn + 2.0 * wave(5, t)).sin(),
            ];
            lay(&mut now, "chin_raiser_b", by * one * (1.0 - 0.5 * speaks));
            lay(&mut now, "lip_stretcher", 0.6 * by * two);
            lay(&mut now, "inner_brow_raiser", 0.5 * by * two);
        }

        // The mouth: speech, the feeling and the breath together.
        let shut = moved.seal[n].max(moved.tuck[n]);
        let both = |name: &str| {
            let of = sides(name);
            let sum: f32 = of
                .iter()
                .map(|side| now.get(side).copied().unwrap_or(0.0))
                .sum();
            sum / of.len() as f32
        };
        let of_feeling: Vec<f32> = mouth_names.iter().map(|name| both(name)).collect();
        let shape = muscles.shape(&of_feeling);
        let speak = acting.speak.at(t)[0];
        let [gain, shift, size] = [0, 1, 2].map(|n| acting.toned[n].at(t));
        // Where the films know the feeling, a speaking mouth does what they
        // say, and otherwise it keeps a part of the expression.
        let unknown = 1.0 - acting.known.at(t)[0];
        let opens_more = if directed(line) {
            let by = |stress: &Stress| (stress.by - 0.5).max(0.0) * bell(t, stress.at, 0.07);
            1.0 + STRESS_OPENS * stresses.iter().map(by).sum::<f32>().min(1.3)
        } else {
            1.0
        };
        // A smile gives way to a rounded sound, but a happy speaker rounds the
        // lips less and goes on smiling.
        let round = (moved.mouth[n][WIDTH] / -0.16).clamp(0.0, 1.0);
        let smile = both("lip_corner_puller").clamp(0.0, 1.0);
        let round = round * (1.0 - SMILE_STAYS * smile);
        let mut mouth: lips::Mouth = std::array::from_fn(|m| {
            let stays = 1.0 - speaks * (1.0 - FELT_IN_SPEECH[m] * unknown);
            let opens = [GAP, UPPER, LOWER].contains(&m);
            let stays = if opens {
                stays * (1.0 - shut)
            } else {
                stays * (1.0 - 0.6 * round * speaks)
            };
            let around = middle[m] * speaks;
            let stressed = if [GAP, LOWER, JAW].contains(&m) {
                opens_more
            } else {
                1.0
            };
            let mut own = around + (moved.mouth[n][m] - around) * size[m] * speak * stressed;
            if m == WIDTH && own < 0.0 {
                own *= 1.0 - SMILE_STAYS * smile;
            }
            let shift = shift[m] * (1.0 - 0.6 * round * f32::from(!opens));
            own * gain[m] + shift * speaks + shape[m] * stays
        });
        if directed(line) {
            let opens = OPENS_DIRECTED.0 + (OPENS_DIRECTED.1 - OPENS_DIRECTED.0) * heat;
            let opens = opens * (1.0 - (1.0 - TEETH_OPEN) * moved.teeth[n]);
            for m in [GAP, UPPER, LOWER, JAW] {
                mouth[m] *= 1.0 - (1.0 - opens) * speaks;
            }
        }
        mouth[GAP] = lips::above_nothing(mouth[GAP]);
        if speaks > 0.5 {
            // No lips come closer together or lower than this.
            mouth[WIDTH] = mouth[WIDTH].max(-ROUND_NARROW);
            let lowest = CORNERS_LOWEST.0 + CORNERS_LOWEST.1 * mouth[GAP];
            mouth[CORNER] = mouth[CORNER].max(-lowest);
        }
        let spread = moved.spread[n] * speaks * speak;
        mouth[WIDTH] += SPREAD_WIDE * spread;
        mouth[CORNER] += SPREAD_UP * spread;
        // Lips that shut for a sound do so at about their resting width.
        let sealed = moved.seal[n];
        mouth[WIDTH] += (-SHUT_NARROW - mouth[WIDTH]).max(0.0) * sealed;
        mouth[CORNER] += (-SHUT_LOW - mouth[CORNER]).max(0.0) * sealed;
        for m in [THICK_UPPER, THICK_LOWER, OUT] {
            mouth[m] -= mouth[m].max(0.0) * sealed;
        }
        // The rig brings the two lips together. No muscle has to pull the
        // upper one down for it.
        mouth[UPPER] = mouth[UPPER].max(-UPPER_LOWEST * (1.0 - sealed));
        mouth[LOWER] *= 1.0 - sealed;
        // The lips are apart before the voice begins, and with a strong
        // feeling they do not quite close after it.
        let breathes = 1.0 + 0.3 * wave(0, 1.3 * t);
        let rests = acting.parted.at(t)[0] * smooth((t - talk.0) / 0.2);
        let goes_on = PAUSE_GAP * plateau(t, talk.0, talk.1, 0.2) * smooth(1.6 * breathes - 0.7);
        let rests = rests.max(acting.apart.at(t)[0]).max(goes_on) * (1.0 - speaks);
        let least = (BREATH_GAP * air * (1.0 + 0.6 * heat)).max(rests * breathes);
        let least = least.max(moved.least[n]);
        let more = (least - mouth[GAP]).max(0.0) * (1.0 - shut);
        mouth[GAP] += more;
        mouth[UPPER] += 0.14 * more;
        mouth[LOWER] += 0.86 * more;
        mouth[JAW] += 0.55 * more;
        // A raised upper lip alone opens the mouth on no vowel. The lower lip
        // leaves the teeth too.
        let more = (0.5 * moved.least[n] - mouth[LOWER]).max(0.0) * (1.0 - shut);
        mouth[LOWER] += more;
        mouth[GAP] += more;
        mouth[JAW] += 0.55 * more;
        // The jaw comes up with the lower lip, so the lip is deepest in the
        // middle of an F or V and not after it.
        mouth[JAW] -= TUCK_CLOSES * moved.tuck[n] * mouth[JAW].max(0.0);
        let near: Vec<f32> = (mouth_names.iter().zip(&of_feeling))
            .map(|(name, value)| {
                if ["lip_pressor", "lip_tightener"].contains(name) {
                    // Someone who presses the lips together does so most of all
                    // while they are shut.
                    value * (1.0 - 0.6 * speaks * (1.0 - moved.seal[n]))
                } else if ["jaw_drop", "lower_lip_depressor", "upper_lip_raiser"].contains(name) {
                    value * (1.0 - 0.6 * speaks) * (1.0 - shut)
                } else {
                    value * (1.0 - (0.25 + 0.45 * round) * speaks)
                }
            })
            .collect();
        let found = muscles.solve(&mouth, &near, moved.teeth[n]).to_vec();
        for (c, name) in mouth_names.iter().enumerate() {
            // What the feeling does to one side more than to the other stays.
            for side in sides(name) {
                let more = now.get(&side).copied().unwrap_or(0.0) - of_feeling[c];
                now.insert(side, (found[c] + more).clamp(0.0, 1.0));
            }
        }
        for (name, value) in &mut now {
            let left = match name.as_bytes() {
                [.., b'_', b'l'] => 1.0,
                [.., b'_', b'r'] => -1.0,
                _ => continue,
            };
            let part = part(name);
            let keeps = if part == 2 {
                1.0 - (1.0 - UNEVEN_SPEECH) * speaks
            } else {
                1.0
            };
            let lean = keeps * (leans[part] + UNEVEN.1 * wave(6 + part, t));
            *value = (*value * (1.0 + left * lean * lively.min(1.3))).clamp(0.0, 1.0);
        }
        for (name, value) in &now {
            let curve = (take.controls.entry(name.clone())).or_insert_with(|| vec![0.0; count]);
            curve[n] = *value;
        }

        // The head: the script's pose, the phrase's own, the voice's height
        // and loudness, and the stresses.
        let stand = stands.at(t);
        let height = slowly(|t| line.pitch_at(t), t, 0.3) * speaks;
        // In a pause within the line the head sinks a little. Before and after
        // the line the voice does not move it.
        let talks = plateau(t, talk.0, talk.1, 0.5);
        let loud = (slowly(|t| line.loudness_at(t).max(QUIET_DB), t, 0.4) + 9.0) * talks;
        let along = acting.along(t);
        let posed = acting.head.at(t);
        let mut head = [
            stand[0] + SEMITONE_DEG[0] * height * before + 0.7 * wave(1, t) + 0.15 * wave(4, t),
            stand[1]
                + SEMITONE_DEG[1] * height
                + DECIBEL_DEG[1] * loud
                + 0.6 * wave(2, t)
                + 0.15 * wave(5, t),
            stand[2]
                + (SEMITONE_DEG[2] * height + DECIBEL_DEG[2] * loud) * side_of_voice
                + 0.5 * wave(0, t),
        ];
        for (stress, (way, side, roll)) in stresses.iter().zip(&ways) {
            // Only some of the stresses move the head.
            let share = if stress.main || stress.by > 1.1 {
                1.0
            } else {
                0.35
            };
            let by = STRESS_DEG * stress.by.min(1.3) * share;
            let moves = if *way < 0.0 {
                // A nod: a little up before it, down on the syllable, and back.
                0.3 * bell(t, stress.at - 0.26, 0.13) - bell(t, stress.at + 0.04, 0.15)
            } else {
                way * bell(t, stress.at + 0.05, 0.19)
            };
            head[1] += by * moves;
            head[0] += 0.6 * by * side * bell(t, stress.at + 0.07, 0.22);
            head[2] += 0.22 * by * (roll - 0.5) * 2.0 * bell(t, stress.at + 0.1, 0.25);
        }
        let lively = 1.0 + HEAD_LIVELY * (lively - 1.0);
        for (axis, head) in head.iter_mut().enumerate() {
            *head = *head * lively + posed[axis] + if axis < 2 { along[axis] } else { 0.0 };
        }
        head[1] += BREATH_DEG * lifts;
        if directed(line) {
            let through = ((t - talk.0) / (talk.1 - talk.0).max(0.1)).clamp(0.0, 1.0);
            let shows = smooth((t - talk.0 + 0.4) / 0.4) * (1.0 - smooth((t - talk.1 - 0.1) / 0.9));
            head[1] += FALLS_DEG * (1.0 - 2.0 * through) * shows;
        }
        let shake = acting.shake.at(t)[0];
        let swing = shake.abs() * (t * std::f32::consts::TAU * 1.7).sin();
        head[usize::from(shake < 0.0)] += swing;
        take.head.push(head);
        take.gaze.push(acting.look(t).map(short));
        let shut = (lids.iter())
            .filter(|(at, _)| t >= *at)
            .map(|(at, pace)| blinked((t - at) / pace));
        take.lids.push(short(shut.fold(0.0, f32::max)));
        take.seal.push(short(moved.seal[n]));
        take.tuck.push(short(moved.tuck[n]));
    }
    for axis in 0..3 {
        let turns: Vec<f32> = take.head.iter().map(|head| head[axis]).collect();
        for (head, turn) in take.head.iter_mut().zip(softened(&turns, HEAD_SOFT_S)) {
            head[axis] = short(turn);
        }
    }
    for (name, curve) in &mut take.controls {
        let soft = if part(name) == 2 {
            LIPS_SOFT_S
        } else {
            FACE_SOFT_S
        };
        *curve = softened(curve, soft)
            .iter()
            .map(|value| (value * 1000.0).round() / 1000.0)
            .collect();
    }
    take.controls
        .retain(|_, curve| curve.iter().any(|value| *value > 0.004));
    take
}

#[cfg(test)]
mod tests {
    use super::*;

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
                .map_or(0.0, |curve| curve[((t + take.lead) * RATE) as usize])
        };
        assert!(at("inner_brow_raiser_l", 0.0) > 0.15);
        assert!(at("lip_corner_puller_l", 0.0) < 0.1);
        assert!(at("lip_corner_puller_l", 1.1) > 0.3);
        assert!(take.gaze[((1.0 + take.lead) * RATE) as usize][1] < -10.0);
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
}
