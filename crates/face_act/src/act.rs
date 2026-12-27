//! The performance of a line: speech, feelings, head, eyes and blinks put
//! together. The numbers for the head, the brows and the blinks come from
//! studies of filmed speakers and from our own measurements of such films
//! (docs/FACE.md).

use std::collections::BTreeMap;

use crate::cues::Emotion;
use crate::direct::direct;
use crate::laugh::{self, Heard, Laugh};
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
        Emotion::Smile => (GLAD, 1.05),
        Emotion::Polite => (GLAD, 0.7),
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
const VARIES_UNDIRECTED: f32 = 0.72;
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
const UNEVEN_SPEECH: f32 = 0.2;
/// How much of it a silent mouth keeps. Closed lips with one corner higher look
/// like a smirk that nobody meant.
const UNEVEN_SILENT: f32 = 0.5;
/// The share of a one-sided pull on the mouth, as in a smirk, that goes as the
/// lips open, and over what opening (eye distances). Open lips that are pulled
/// to one side look like a slanted hole.
const SLANT_GOES: (f32, f32) = (0.8, 0.09);

/// A speaker parts the lips to breathe in before the voice begins: how long
/// (seconds) before the first sound they start to, and when they are open.
const PARTS_S: (f32, f32) = (0.42, 0.03);
/// How far they part for a breath of depth 1. Filmed speakers have the mouth
/// about 60% as open just before the voice as in their widest vowels.
const BREATH_GAP: f32 = 0.11;
/// How far a deep breath raises the head (degrees) and the brows.
const BREATH_DEG: f32 = 1.2;
const BREATH_BROWS: f32 = 0.2;
/// The voice, the phrases and the breath lift the brows freely up to this
/// strength, or up to that of the script. Above it only this part counts.
/// Blind judges found brows that rose twice as far exaggerated.
const BROWS_FREELY: (f32, f32) = (0.5, 0.35);
/// How much of the weaker one goes when the inner brows rise under a frown.
const BROWS_YIELD: f32 = 0.55;

/// Speakers change the face from phrase to phrase, not only on single words.
/// In 8 filmed conversations most of the movement of the brows is slower than
/// one change a second. How strongly a phrase raises the brows, how strongly
/// it lowers them, and how long (seconds) they take to get there.
const PHRASE_BROWS: (f32, f32) = (0.36, 0.24);
/// The share of the lowering that a speaker without anger shows. The brows of
/// friendly speakers hardly go below their resting place, because that is a
/// glare.
const LOWERS_KINDLY: f32 = 0.25;
const PHRASE_BROWS_S: f32 = 0.6;
/// How much stronger or weaker a phrase makes the smile and the cheeks, as a
/// share of what is there and as a strength of its own.
const PHRASE_CHEEKS: (f32, f32) = (0.22, 0.06);
/// How far a phrase that is a semitone higher than the line raises the brows.
const PHRASE_PITCH: f32 = 0.22;
/// A stressed word raises the inner and the outer ends of the brows so far.
/// They go up faster (seconds) than they come down.
const STRESS_BROWS: (f32, f32) = (0.2, 0.25);
const STRESS_BROWS_S: (f32, f32) = (0.13, 0.24);

/// Every syllable moves the brows and the lids a little, now one way and now
/// the other: how strongly the controls, and for how long (seconds).
const BEAT_BROWS: f32 = 0.07;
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
const PAUSE_GAP: f32 = 0.055;
/// A pause longer than the second number (seconds) shuts the lips softly, and
/// one shorter than the first does not. Lips that stay a hair apart show a thin
/// white strip of the teeth.
const PAUSE_SHUTS_S: (f32, f32) = (0.5, 0.9);
/// How far the lips come together in the middle of a pause, how long (seconds)
/// they take for it and to part again, and from what length of the pause on
/// they do. Lips that stand still through a pause look as if the face had
/// stopped.
const PAUSE_DIPS: f32 = 0.8;
const PAUSE_DIPS_S: (f32, f32) = (0.3, 0.26);
const PAUSE_DIPS_FROM_S: (f32, f32) = (0.24, 0.42);
/// How much of the open mouth of a feeling is gone a second after the last
/// word. Teeth that go on showing look as if the face had stopped.
const ENDS_SHUT: f32 = 0.85;
/// How much of a smile that showed the teeth goes as the lips close over them
/// after the last word. Filmed speakers who shut their lips after a glad line
/// keep a mouth 0.04 to 0.08 eye distances wider than at rest, and those whose
/// teeth still show 0.08 to 0.17. A full smile on shut lips is a long slit.
const SMILE_EASES: f32 = 0.6;
/// How much of a broad smile closes neither way. The smile counts as broad from
/// the first to the second opening (eye distances) that the feeling gives the
/// lips. Two thirds of the filmed glad speakers still show their teeth 0.6
/// seconds after the last word.
const BEAMS: f32 = 0.8;
/// How long (seconds) such a mouth takes from the last sound to that smile. It
/// goes there directly and does not close in between.
const BEAMS_OVER_S: f32 = 0.22;
const BEAMS_FROM: (f32, f32) = (0.06, 0.11);
/// How far the corners of a speaking mouth sink with closed lips, and how
/// much further for each eye distance that it opens.
const CORNERS_LOWEST: (f32, f32) = (-0.004, 0.05);
/// How much lower the corners go with the opening mouth of someone who is sad
/// or angry. In 87 films of sad speech they are 0.017 lower with the lips 0.25
/// apart than with the lips 0.05 apart.
const CORNERS_FALL: f32 = 0.05;
/// From how far apart the lips are on a wide sound draws the corners apart
/// less, over what distance, and how much less.
const SPREAD_GAP: (f32, f32) = (0.08, 0.09);
const SPREAD_LESS: f32 = 0.75;
/// How much of the opening goes from the upper lip to the lower one. Real
/// speakers open the mouth mostly downwards. An upper lip that rises over low
/// corners looks sulky.
const LIPS_LOWER: f32 = 0.016;
/// How far the corners rise with an open mouth against the pull of the jaw.
const CORNERS_LIFT: f32 = 0.012;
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
/// A grieving speaker widens the lips this much less, and the corners do not go
/// up. Otherwise an "ee" looks like a smile.
const GRIEF_SPREADS_LESS: f32 = 0.5;
/// How much of these two lifts of the corners is missing in someone who is sad,
/// angry or afraid. With the whole of it a word such as "dead" gets a smile.
const GRIM_LEVEL: (f32, f32) = (0.6, 0.9);
/// How narrow a mouth is at most without a muscle that pushes the lips
/// forward: with closed lips, and further for each eye distance that they are
/// apart. Closed narrow lips are a pout.
const NARROW: (f32, f32) = (0.015, 1.0);
const NARROW_MOST: f32 = 0.1;
/// How much of the push of a round sound stays in a full smile.
const PURSE_SMILES: f32 = 0.55;
/// How much of the width of a smile stays under a round sound. The round sounds
/// of glad speakers are 0.1 eye distances wider than those of the same speakers
/// without a feeling. A smile that goes on every "oo" looks switched off.
const ROUND_SMILES: f32 = 0.33;
/// How little the corners and the upper lip of a smiling speaker move with the
/// sounds. In the "door" of 48 glad sentences the mouth got narrower, but the
/// corners, the cheeks and the sides of the nose stayed up.
const SMILE_STEADIES: f32 = 0.75;
/// How far the lips move toward each other for a W, against what shuts them,
/// and how far apart (eye distances) they stay.
const COVER_TOWARD: f32 = 0.34;
const COVER_GAP: f32 = 0.05;
/// The same for a mouth that is closed and silent, which just meets. A smile
/// lifts the upper lip a hair, and the teeth would show as a thin white line.
const CLOSED_TOWARD: (f32, f32) = (0.13, 1.4);
/// How far `lips_toward` goes until the lips of a closed mouth meet, and how
/// much further for each eye distance that the other muscles hold them apart.
const LIPS_MEET: (f32, f32) = (0.16, 2.7);
/// How the nostrils and the cheeks go along with a speaking mouth. The first
/// number is there all the time, and the others are for each eye distance that
/// the lips are apart and that the upper lip is raised. The cheeks rise with
/// the corners of the mouth. In 8 filmed conversations the nose moves by 0.05
/// and the cheeks by 0.047 of their full strength while people speak. A face
/// where only the lips move looks like a mask.
const NOSE_SPEAKS: [f32; 3] = [0.03, 0.5, 1.2];
const CHEEKS_SPEAK: f32 = 1.0;
/// How far a speaker draws the corners of the mouth in, always and with a full
/// smile. In the same films it is 0.17, and 0.24 more in a glad voice.
const DIMPLES_SPEAK: (f32, f32) = (0.06, 0.24);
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
/// How loud (dB) a breath in a silence is from which on the lips part for it,
/// over how many dB they go on to part, and how far (eye distances). A sigh
/// or a gasp in the recording needs an open mouth, and no word tells of it.
const SIGH_DB: (f32, f32) = (-38.0, 18.0);
const SIGH_GAP: f32 = 0.125;
/// A silence this long (seconds) may hold one.
const SILENCE_S: f32 = 0.25;
/// A sigh that the head and the eyes go along with is louder than this (dB).
const SIGH_LOUD_DB: f32 = -27.0;
/// How much more the head drifts after the last word than under the voice.
const ENDS_DRIFTING: f32 = 1.2;

/// A speaker who looks at someone looks from one eye to the other and at the
/// mouth. These are the places (degrees), and how often each has its turn.
const GLANCES: [([f32; 2], f32); 3] =
    [([-2.3, 0.5], 0.42), ([2.3, 0.4], 0.42), ([0.2, -4.2], 0.16)];
/// How long (seconds) a look away lasts at least, and from how far (degrees)
/// it is one.
const LOOK_LEAST_S: f32 = 0.8;
const LOOK_AWAY_DEG: f32 = 6.0;
/// How long (seconds) the eyes stay at one of them.
const GLANCE_S: (f32, f32) = (0.55, 2.2);

/// A pause of this length (seconds) ends a phrase, and one of the second
/// length lets the character take a breath.
const PHRASE_S: f32 = 0.16;
const BREATH_S: f32 = 0.42;

/// Actors who say one short sentence hold the head rather still, and people who
/// tell something do not. In 8 filmed conversations the head nods over 8
/// degrees in 2 seconds and over 18 degrees in 8 seconds. The first of the two
/// numbers of each movement below is for a line that takes no longer than the
/// first of these times (seconds), and the second is for one that takes at
/// least the second.
const LONG_S: (f32, f32) = (3.0, 5.5);
/// How far (degrees) an ordinary stress moves the head, how far each phrase
/// turns, raises and tilts it, and how far a semitone of the voice does.
const STRESS_DEG: f32 = 2.4;
const PHRASE_DEG: [(f32, f32); 3] = [(4.8, 5.2), (1.9, 1.9), (3.6, 4.6)];
/// How long (seconds) the head takes for such a turn. Real speakers turn and
/// tilt the head far, but slowly.
const PHRASE_TURN_S: f32 = 1.05;
const SEMITONE_DEG: [f32; 3] = [0.36, 0.7, 0.5];
/// A phrase longer than this (seconds) takes a second pose on the way.
const POSE_S: f32 = 1.7;
/// The same for 1 dB of its loudness.
const DECIBEL_DEG: [f32; 3] = [0.05, 0.2, 0.13];
/// The height of the voice, its loudness and the stresses add up to a nod
/// that comes near to this many degrees, but not over it. In short sentences
/// with a strong feeling, filmed speakers nod 3 to 16 degrees from the highest
/// to the lowest place.
const NODS_MOST: (f32, f32) = (6.0, 16.0);
/// The same for how far the voice tilts the head to the side.
const TILTS_MOST: (f32, f32) = (2.5, 8.0);
/// Quieter than this (decibels) moves the head no further.
const QUIET_DB: f32 = -20.0;
/// The share of a look that the head goes along with, to the side and up or
/// down.
const HEAD_LOOKS: [f32; 2] = [0.5, 0.36];

/// Blinks while speaking: about one in this many seconds, and never two
/// within the second number.
const BLINK_EVERY_S: f32 = 2.6;
const BLINK_LEAST_S: f32 = 1.15;
/// The longest time without a blink, against the first number.
const BLINK_MOST: f32 = 1.5;
/// How much slower than the fastest the slowest blink is, and how much slower
/// all of them are for someone who is very sad.
const BLINK_SLOWER: f32 = 0.6;
const BLINK_HEAVY: f32 = 0.45;
/// How much longer the least time between two blinks is in someone who grieves.
const BLINK_SELDOM: f32 = 0.9;
/// Nobody blinks on the word that they stress: how far (seconds) from it.
const BLINK_STRESS_S: f32 = 0.22;

/// How much further a vowel opens the mouth under a full stress.
const STRESS_OPENS: f32 = 0.3;

/// A laugh comes into the face this long (seconds) before its first "ha", and
/// it takes this long to be there.
const LAUGH_COMES_S: (f32, f32) = (0.26, 0.3);
/// How long (seconds) the mouth takes to let go of a laugh at the end of a
/// line and before the next word, and how long it takes at least.
const LAUGH_SHUTS_S: (f32, f32, f32) = (0.95, 0.5, 0.12);
/// How long (seconds) the eyes and the cheeks go on smiling, and how much of
/// the smile the mouth keeps for that time.
const LAUGH_FADES_S: f32 = 1.3;
const LAUGH_SMILES_ON: f32 = 0.45;
/// How strong the smile, the open mouth, the movement of the body and the
/// squint are in the quietest laugh, as shares of those in the loudest one. The
/// squint loses the least, because wide eyes do not laugh.
const LAUGH_LEAST: [f32; 4] = [0.5, 0.3, 0.3, 0.9];
/// How much further the upper lids come down in a laugh of a line than in
/// `laugh`, because its bouts are often too short for the eyes to get narrow.
/// The second number adds to it for each degree that the eyes look up, to a
/// most of `LAUGH_BOWED_DEG`. The eyes of a bowed head look up at the listener,
/// and that raises the lids.
const LAUGH_NARROWS: [f32; 2] = [0.05, 0.015];
const LAUGH_BOWED_DEG: f32 = 10.0;
/// Eyes that look down so far (degrees) are narrow already.
const LAUGH_BACK_DEG: f32 = 9.0;
/// How much of the brows of another feeling stays in a laugh. Someone who
/// laughs bitterly goes on frowning.
const LAUGH_BROWS_STAY: f32 = 0.4;
/// Nobody blinks from this long (seconds) before a laugh until this long after
/// it. Eyes that open or shut look as if they had stopped laughing.
const LAUGH_STARES_S: (f32, f32) = (0.3, 0.35);

/// The share of the first feeling that shows before the character draws
/// breath to speak. The rest comes with the breath.
const BEFORE_VOICE: f32 = 0.7;

/// A strong sadness or fear makes the chin, the lips and the inner brows
/// tremble: from which strength on, how much, and how often in a second.
const TREMBLES_FROM: f32 = 0.7;
const TREMBLES: f32 = 0.16;
const TREMBLE_HZ: f32 = 6.3;

/// The mouth opens freely up to the first size, in eye distances. Above it,
/// louder syllables open it less and less, and never by more than the second
/// size. The widest openings of the filmed speakers lie between 0.14 and 0.36.
const OPENS_FREELY: (f32, f32) = (0.25, 0.11);
/// Averages make every mouth lazy. The sounds of the table that open the mouth
/// further than the first number open it by the second number more for each eye
/// distance above that. The "a" of "has" then opens the lips about 0.27, as in
/// the films, and between two closed sounds they move as far as those of the
/// speakers.
const WIDENS: (f32, f32) = (0.09, 0.4);
/// The share of this that is gone in grief, because a sad speaker hardly opens
/// the mouth.
const WIDENS_GRIEF: f32 = 0.8;
/// The same for a line without a script. Nothing says there how lively the
/// speaker is, so the mouth stays closer to the average.
const WIDENS_UNDIRECTED: f32 = 0.25;

/// How much of a silent expression's open jaw and raised chin is left around
/// the words. A speaker who is surprised parts the lips when the line ends,
/// and the mouth does not hang open. A chin that pushes up the lower lip after
/// sad words looks like the pout of a child.
const FELT_AROUND: [(&str, f32); 2] = [("jaw_drop", 0.35), ("chin_raiser_b", 0.3)];

/// How far apart the lips stay after the last word, or in a pause, of someone
/// with these feelings. The expressions that open the mouth do so themselves.
fn parted(feel: &BTreeMap<String, f32>) -> f32 {
    let of = |name: &String| match Emotion::named(name) {
        Some(Emotion::Pain) => 0.1,
        Some(Emotion::Afraid | Emotion::Surprised) => 0.06,
        _ => 0.0,
    };
    feel.iter()
        .map(|(name, amount)| amount.min(1.0) * of(name))
        .sum()
}

/// How the brows, the eyes, the cheeks and the nose show a feeling while the
/// character speaks, where that differs from the silent expression. A silent
/// face shows sadness with heavy lids. The filmed actors keep their eyes open
/// as they speak, and a glad speaker's cheeks stay up (docs/FACE.md).
fn spoken(emotion: Emotion) -> &'static [(&'static str, f32)] {
    match emotion {
        // The slanted brows carry the grief. A frown over heavy lids looks
        // tired or annoyed, so the muscle that lowers the brows does little.
        Emotion::Sad => &[
            ("eyes_closed", 0.1),
            ("lid_tightener", 0.05),
            ("inner_brow_raiser", 1.2),
            ("brow_lowerer", 0.32),
        ],
        Emotion::Angry => &[
            ("lid_tightener", 0.42),
            ("upper_lid_raiser", 0.42),
            ("cheek_raiser", 0.12),
            ("nose_wrinkler", 0.24),
            ("lip_pressor", 0.3),
        ],
        Emotion::Afraid => &[
            ("lid_tightener", 0.28),
            ("brow_lowerer", 0.4),
            ("inner_brow_raiser", 1.1),
            ("outer_brow_raiser", 0.2),
        ],
        Emotion::Polite => &[
            ("cheek_raiser", 0.22),
            ("lid_tightener", 0.1),
            ("inner_brow_raiser", 0.1),
            ("outer_brow_raiser", 0.09),
        ],
        // The cheeks of a glad speaker rise, but the eyes hardly get narrower.
        Emotion::Smile => &[
            ("cheek_raiser", 0.42),
            ("lid_tightener", 0.04),
            ("upper_lid_raiser", 0.1),
        ],
        Emotion::Happy => &[
            ("cheek_raiser", 0.52),
            ("lid_tightener", 0.0),
            ("upper_lid_raiser", 0.25),
        ],
        Emotion::Smirk => &[("cheek_raiser_r", 0.08), ("lid_tightener_r", 0.08)],
        Emotion::Disgusted => &[("eyes_closed", 0.12), ("lid_tightener", 0.2)],
        // A pain that somebody talks about is grief more than an ache.
        Emotion::Pain => &[
            ("eyes_closed", 0.04),
            ("lid_tightener", 0.2),
            ("cheek_raiser", 0.18),
            ("nose_wrinkler", 0.12),
            ("inner_brow_raiser", 0.9),
        ],
        _ => &[],
    }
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

/// The strength of a control as the mean of its sides.
fn mean(now: &Strengths, name: &str) -> f32 {
    let of = sides(name);
    let sum: f32 = of.iter().filter_map(|side| now.get(side)).sum();
    sum / of.len() as f32
}

/// How strong a control gets at most. The inner ends of the brows of a grieving
/// actor stand 5% of the eye distance higher against the outer ends than in
/// the same actor's glad lines. The whole of the muscle reaches only two thirds
/// of that together with a small frown.
fn most(name: &str) -> f32 {
    if name.starts_with("inner_brow_raiser") {
        1.3
    } else {
        1.0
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
pub(crate) struct Dice(pub(crate) u64);

impl Dice {
    pub(crate) fn new(line: &Line) -> Dice {
        let text = (line.text.bytes()).chain(line.sounds.iter().flat_map(|s| s.0.bytes()));
        Dice(text.fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
        }))
    }

    /// From 0 to 1.
    pub(crate) fn roll(&mut self) -> f32 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((z ^ (z >> 31)) >> 40) as f32 / (1u64 << 24) as f32
    }

    /// From -1 to 1, and never close to 0.
    pub(crate) fn side(&mut self) -> f32 {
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

/// The strengths of the feelings in `feel`, and the strongest of them. `aloud`
/// is for a face that speaks.
fn feelings(feel: &BTreeMap<String, f32>, aloud: bool) -> (Strengths, Option<Emotion>) {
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
        let aloud = if aloud { spoken(emotion) } else { &[] };
        let told = |name: &str| aloud.iter().any(|(of, _)| *of == name);
        let own = (emotion.controls().iter())
            .filter(|(name, _)| !name.starts_with("eyes_look") && !told(name))
            .chain(aloud);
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
pub(crate) struct Stress {
    pub at: f32,
    /// 1 is an ordinary stress.
    pub by: f32,
    /// Whether it is the strongest of its phrase.
    pub main: bool,
}

/// The stretches of a line between its pauses.
pub(crate) fn phrases(line: &Line) -> Vec<(f32, f32)> {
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
pub(crate) fn stresses(line: &Line, phrases: &[(f32, f32)]) -> Vec<Stress> {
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
/// close in 0.065 seconds, stay shut for 0.02 and open in 0.17. They open fast
/// and arrive slowly. Lids that stay half open look sleepy or drunk.
fn blinked(since: f32) -> f32 {
    if since < 0.085 {
        smooth(since / 0.065)
    } else {
        let left = 1.0 - ((since - 0.085) / 0.17).clamp(0.0, 1.0);
        left * left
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

/// The value itself when it is small, and never more than `most`.
fn limited(value: f32, most: f32) -> f32 {
    value / (1.0 + (value / most).powi(2)).sqrt()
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

/// The silences of the line that may hold a breath, with the one at its end. A
/// laugh is none.
fn silences(line: &Line) -> Vec<(f32, f32)> {
    let mut found: Vec<(f32, f32)> = (line.spans())
        .filter(|(name, ..)| *name == lips::PAUSE)
        .map(|(_, start, end)| (start, end))
        .collect();
    for laugh in &line.laughs {
        found = (found.into_iter())
            .flat_map(|(start, end)| {
                if laugh.to <= start || end <= laugh.from {
                    [(start, end), (end, end)]
                } else {
                    [(start, laugh.from), (laugh.to, end)]
                }
            })
            .collect();
    }
    found.retain(|(start, end)| end - start > SILENCE_S);
    found
}

/// How much of a laugh shows at one moment.
struct Shows {
    /// In the mouth, and in the rest of the face and the body.
    mouth: f32,
    face: f32,
}

/// How much of `heard` shows at `t`. `next` is when the next word begins.
fn shows(heard: &Heard, next: Option<f32>, t: f32) -> Shows {
    let comes = smooth((t - heard.from + LAUGH_COMES_S.0) / LAUGH_COMES_S.1);
    let (at_end, before_word, least) = LAUGH_SHUTS_S;
    let shuts = next.map_or(at_end, |next| (next - heard.to).clamp(least, before_word));
    // The last "ha" already fades while the mouth begins to close.
    let from = heard.to - 0.25 * shuts;
    Shows {
        mouth: comes * (1.0 - smooth((t - from) / shuts)),
        face: comes * (1.0 - smooth((t - heard.to) / LAUGH_FADES_S)),
    }
}

/// Lays a laugh over the strengths `now` of a face.
fn laugh_over(now: &mut Strengths, by: f32, shows: &Shows, laugh: &Laugh) {
    let by = by.clamp(0.0, 1.0);
    let [smiles, opens, _, squints] = LAUGH_LEAST.map(|least| least + (1.0 - least) * by);
    let share = |control: &str| if part(control) == 1 { squints } else { smiles };
    // What the mouth did before is gone, and the brows keep a part of it. The
    // muscle that holds the eyes wide open lets go.
    for (name, value) in now.iter_mut() {
        *value *= 1.0
            - match part(name) {
                0 => shows.face * (1.0 - LAUGH_BROWS_STAY),
                1 if name.starts_with("upper_lid_raiser") => shows.face,
                1 => 0.0,
                _ => shows.mouth,
            };
    }
    for (control, strength) in Emotion::Laughing.controls() {
        let parts = ["jaw_drop", "lower_lip", "upper_lip", "lip_stretcher"];
        let is_open = parts.iter().any(|name| control.starts_with(name));
        let share = if is_open { opens } else { share(control) };
        let strength = strength * laugh.factor(control) * share;
        for side in sides(control) {
            let value = now.entry(side).or_default();
            match part(control) {
                // Brows and cheeks that are up already go no higher and do not
                // come down for a laugh.
                0 | 1 => *value += (strength - *value).max(0.0) * shows.face,
                _ if is_open => *value += strength * shows.mouth,
                _ => {
                    *value += strength * shows.mouth;
                    // The smile stays for a while after the mouth has closed.
                    let stays = LAUGH_SMILES_ON * strength * shows.face;
                    *value += (stays - *value).max(0.0);
                }
            }
        }
    }
    for (control, strength) in laugh.more() {
        for side in sides(control) {
            let value = now.entry(side).or_default();
            *value += strength * share(control) * shows.face * (1.0 - value.clamp(0.0, 1.0));
        }
    }
    for value in now.values_mut() {
        *value = value.min(1.0);
    }
}

/// When the character sighs or gasps aloud between the words.
pub(crate) fn sighs(line: &Line) -> Vec<f32> {
    (silences(line).into_iter())
        .filter(|(start, _)| *start > 0.0)
        .filter_map(|(start, end)| {
            // The first moments still belong to the last sound.
            let steps = ((end - start - 0.14) / 0.02).max(0.0) as usize;
            (0..steps)
                .map(|n| start + 0.14 + 0.02 * n as f32)
                .find(|t| slowly(|t| line.loudness_at(t), *t, 0.05) > SIGH_LOUD_DB)
        })
        .collect()
}

struct Acting {
    felt: Track,
    /// The same feelings on a face that speaks.
    voiced: Track,
    /// How angry the character is. Stress deepens an angry frown.
    glares: Level<1>,
    /// How sad the character is. The blinks of a sad person are slow.
    grieves: Level<1>,
    /// How much grief or fear slants the brows.
    mourns: Level<1>,
    /// How little the character has to smile about.
    grim: Level<1>,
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
    /// How far the head moves, as a share of the usual.
    sways: Level<1>,
    /// Whether the character laughs at the end of the line.
    laughs: bool,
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

/// Lets every look away last for a while. Eyes that leave for a moment and jump
/// back look like a fault: people who talk look away for 0.8 seconds and more
/// in most of the time that they look away.
fn held_looks(looks: &[(f32, [f32; 2])]) -> Vec<(f32, [f32; 2])> {
    let mut held: Vec<(f32, [f32; 2])> = Vec::new();
    for (n, &(start, to)) in looks.iter().enumerate() {
        let least = held.last().map_or(start, |&(from, was)| {
            let away = was[0].hypot(was[1]) > LOOK_AWAY_DEG;
            if away { from + LOOK_LEAST_S } else { start }
        });
        let start = start.max(least);
        // A later look has begun by then.
        if looks.get(n + 1).is_some_and(|next| next.0 <= start) {
            continue;
        }
        held.push((start, to));
    }
    held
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
            voiced: Track::default(),
            glares: Level(vec![(begins, 0.0, [0.0])]),
            grieves: Level(vec![(begins, 0.0, [0.0])]),
            mourns: Level(vec![(begins, 0.0, [0.0])]),
            grim: Level(vec![(begins, 0.0, [0.0])]),
            held: Track::default(),
            speak: Level(vec![(begins, 0.0, [1.0])]),
            toned: [PLAIN.gain, PLAIN.shift, size].map(|of| Level(vec![(begins, 0.0, of)])),
            known: Level(vec![(begins, 0.0, [0.0])]),
            heat: Level(vec![(begins, 0.0, [0.0])]),
            parted: Level(vec![(begins, 0.0, [0.0])]),
            apart: Level(vec![(begins, 0.0, [0.0])]),
            trembles: Level(vec![(begins, 0.0, [0.0])]),
            lively: Level(vec![(begins, 0.0, [1.0])]),
            sways: Level(vec![(begins, 0.0, [1.0])]),
            laughs: false,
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
                let (mut to, of) = feelings(feel, false);
                acting.laughs = of == Some(Emotion::Laughing);
                if !acting.laughs {
                    for (name, share) in FELT_AROUND {
                        if let Some(value) = to.get_mut(name) {
                            *value *= share;
                        }
                    }
                }
                let glares = |(name, by): (&String, &f32)| match Emotion::named(name) {
                    Some(Emotion::Angry | Emotion::Disgusted) => *by,
                    _ => 0.0,
                };
                let glares: f32 = feel.iter().map(glares).sum();
                // What the character feels from the start is there already.
                let start = if first { begins - over } else { start };
                let (all, known) = toned(feel);
                for (level, to) in acting.toned.iter_mut().zip(all) {
                    level.0.push((start, over, to));
                }
                acting.known.0.push((start, over, [known]));
                acting.heat.0.push((start, over, [heat(feel)]));
                acting.glares.0.push((start, over, [glares.min(1.0)]));
                let grieves =
                    (feel.iter()).filter(|(name, _)| Emotion::named(name) == Some(Emotion::Sad));
                let grieves: f32 = grieves.map(|(_, by)| by).sum();
                acting.grieves.0.push((start, over, [grieves.min(1.0)]));
                let mourns = |(name, by): (&String, &f32)| match Emotion::named(name)? {
                    Emotion::Sad | Emotion::Pain => Some(*by),
                    Emotion::Afraid => Some(0.7 * by),
                    _ => None,
                };
                let mourns: f32 = feel.iter().filter_map(mourns).sum();
                acting.mourns.0.push((start, over, [mourns.min(1.0)]));
                let grim = |(name, by): (&String, &f32)| match Emotion::named(name)? {
                    Emotion::Sad
                    | Emotion::Angry
                    | Emotion::Afraid
                    | Emotion::Disgusted
                    | Emotion::Pain => Some(*by),
                    _ => None,
                };
                let grim: f32 = feel.iter().filter_map(grim).sum();
                acting.grim.0.push((start, over, [(grim / 0.6).min(1.0)]));
                acting.voiced.0.push(Change {
                    start,
                    over,
                    to: feelings(feel, true).0,
                    of,
                });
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
            if let Some(sways) = moment.sways {
                let start = if first { begins - over } else { start };
                acting.sways.0.push((start, over, [sways]));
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
                    let (from, to) = line.place(&moment.at).unwrap_or((0.0, 0.0));
                    // At the end of the line it holds for the silence after it.
                    let after = if moment.at == "." { 1.2 } else { 0.35 };
                    acting.stares.push((from - 0.5, to + after));
                }
                None => {}
            }
        }
        acting.looks = held_looks(&acting.looks);
        acting
    }

    /// Adds the breaths and the blinks that the script leaves to the actor.
    fn fill(&mut self, line: &Line, phrases: &[(f32, f32)], stresses: &[Stress], dice: &mut Dice) {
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
        // Someone who grieves blinks slowly and seldom.
        let grieves = Level(self.grieves.0.clone());
        let least = |at: f32| BLINK_LEAST_S * (1.0 + BLINK_SELDOM * grieves.at(at)[0]);
        let stares = self.stares.clone();
        let free = |at: f32| stares.iter().all(|(from, to)| at < *from || at > *to);
        // With a large movement of the eyes, and where a phrase ends.
        let mut from = [0.0f32; 2];
        for (at, to) in &self.looks {
            let way = (to[0] - from[0]).hypot(to[1] - from[1]);
            let large = way > 14.0 || (way > 8.0 && dice.roll() < 0.4);
            if large && free(*at) && far(&self.blinks, *at, least(*at)) {
                self.blinks.push(at - 0.02);
            }
            from = *to;
        }
        for (n, (_, end)) in phrases.iter().enumerate() {
            // A blink with every last word would look like a habit. It comes a
            // little later then, while the face comes to rest.
            let last = n + 1 == phrases.len();
            let (after, often) = if last { (0.2, 0.55) } else { (0.02, 0.85) };
            let at = end + after + (0.12 + 0.4 * f32::from(last)) * dice.roll();
            if free(at) && far(&self.blinks, at, least(at)) && dice.roll() < often {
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
                .filter(|(a, b)| b - a > BLINK_MOST * BLINK_EVERY_S)
                .find_map(|(a, b)| {
                    let middle = a + (0.38 + 0.24 * dice.roll()) * (b - a);
                    (line.words.iter())
                        .map(|(_, start, _)| start - 0.03)
                        .filter(|at| at - a > BLINK_LEAST_S && b - at > BLINK_LEAST_S && free(*at))
                        .filter(|at| {
                            let far = |stress: &Stress| (stress.at - at).abs() > BLINK_STRESS_S;
                            stresses.iter().filter(|stress| stress.by > 0.9).all(far)
                        })
                        .min_by(|x, y| (x - middle).abs().total_cmp(&(y - middle).abs()))
                });
            match wide {
                Some(at) => self.blinks.push(at),
                None => break,
            }
        }
    }

    /// When each blink begins, and how much longer than the fastest it takes.
    /// No two are alike.
    fn lids(&self, dice: &mut Dice) -> Vec<(f32, f32)> {
        (self.blinks.iter())
            .map(|at| {
                let slower = dice.roll();
                let heavy = self.grieves.at(*at)[0];
                let pace = 1.05 + BLINK_SLOWER * slower * slower;
                (*at, pace * (1.0 + BLINK_HEAVY * heavy))
            })
            .collect()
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
            let share = smooth((t - start - 0.03) / 0.45);
            for ((now, to), along) in now.iter_mut().zip(to).zip(HEAD_LOOKS) {
                *now += (to * along - *now) * share;
            }
        }
        now
    }
}

/// Plays `line` as its script says. A line that has only notes about its moods
/// gets a script made from them.
pub fn perform(line: &Line) -> Take {
    if (line.spans())
        .any(|(name, start, end)| name != lips::PAUSE && line.laughs_at(0.5 * (start + end)))
    {
        return perform(&line.without_laughs());
    }
    if line.acting.is_empty() && !line.moods.is_empty() {
        return perform(&Line {
            acting: direct(line),
            moods: Vec::new(),
            ..line.clone()
        });
    }
    let count = ((line.lead + line.length + AFTER_S) * RATE).ceil() as usize + 1;
    let times: Vec<f32> = (0..count).map(|n| n as f32 / RATE - line.lead).collect();
    let mut dice = Dice::new(line);
    let phrases = phrases(line);
    let stresses = stresses(line, &phrases);
    let mut acting = Acting::read(line);
    for laugh in &line.laughs {
        let (before, after) = LAUGH_STARES_S;
        let quiet = (laugh.from - before, laugh.to + after);
        acting.blinks.retain(|at| *at < quiet.0 || *at > quiet.1);
        acting.stares.push(quiet);
    }
    acting.fill(line, &phrases, &stresses, &mut dice);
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
        let to = [2.8, 1.2, 2.6].map(|most| most * dice.side());
        stands.0.push((-line.lead - 2.0, 0.1, to));
    }
    let takes = match (phrases.first(), phrases.last()) {
        (Some(first), Some(last)) => last.1 - first.0,
        _ => 0.0,
    };
    let long = smooth((takes - LONG_S.0) / (LONG_S.1 - LONG_S.0));
    let far = |(short, long_line): (f32, f32)| short + (long_line - short) * long;
    let mut before = 1.0f32;
    let mut poses: Vec<(f32, f32)> = Vec::new();
    for (start, end) in &phrases {
        poses.push((*start - 0.22, 1.0));
        if directed(line) && end - start > POSE_S {
            // On to the next pose with the stress nearest to the middle.
            let middle = 0.5 * (start + end);
            let near = (stresses.iter().map(|stress| stress.at))
                .min_by(|a, b| (a - middle).abs().total_cmp(&(b - middle).abs()))
                .filter(|at| (at - middle).abs() < 0.3 * (end - start));
            poses.push((near.unwrap_or(middle) - 0.35, 0.7));
        }
    }
    for &(start, size) in &poses {
        let turn = if dice.roll() < 0.72 {
            -before.signum()
        } else {
            before.signum()
        } * dice.side().abs();
        before = turn;
        let to = [
            turn * far(PHRASE_DEG[0]),
            dice.side() * far(PHRASE_DEG[1]),
            dice.side() * far(PHRASE_DEG[2]),
        ];
        stands
            .0
            .push((start, PHRASE_TURN_S, to.map(|to| to * size)));
    }
    // The brows and the cheeks change with the phrases too. They have numbers
    // of their own, so the head does not depend on them.
    let mut own = Dice(Dice::new(line).0 ^ 0x5bd1_e995_7b7d_159d);
    let mut tints = Level::<2>(Vec::new());
    if directed(line) {
        let height = |from: f32, to: f32| {
            let steps = 24;
            let at = |n: usize| from + (to - from) * (n as f32 + 0.5) / steps as f32;
            (0..steps).map(|n| line.pitch_at(at(n))).sum::<f32>() / steps as f32
        };
        tints
            .0
            .push((-line.lead - 2.0, 0.1, [0.35 * own.side(), 0.5 * own.side()]));
        let mut before = own.side();
        for (n, (start, _)) in poses.iter().enumerate() {
            let end = poses.get(n + 1).map_or(line.length, |next| next.0);
            // Now up and now down, and up with a high voice.
            let turn = if own.roll() < 0.7 {
                -before.signum()
            } else {
                before.signum()
            } * own.side().abs();
            before = turn;
            let brows = 0.75 * turn + PHRASE_PITCH * height(*start + 0.2, end);
            let to = [brows.clamp(-1.0, 1.0), own.side()];
            tints.0.push((start + 0.05, PHRASE_BROWS_S, to));
        }
        let last = tints.at(line.length);
        let after = [0.35 * last[0], 0.3 * last[1]];
        tints.0.push((line.length + 0.15, 1.3, after));
    }
    // After the last word the head stays about where it is and goes on
    // drifting. Nobody returns to a middle place.
    let last = stands.at(line.length);
    let after = [1.6, 1.0, 1.6].map(|most| most * dice.side());
    let after = std::array::from_fn(|axis| 0.7 * last[axis] + after[axis]);
    stands.0.push((line.length - 0.1, 1.7, after));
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
    // The pauses between the first sound and the last.
    let gaps: Vec<(f32, f32)> = (phrases.windows(2))
        .map(|pair| (pair[0].1, pair[1].0))
        .collect();
    let silences = silences(line);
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
    // Every laugh, and when the next word begins after it.
    let laughs: Vec<(&Heard, Option<f32>)> = (line.laughs.iter())
        .map(|heard| {
            let speaks = |(name, start, _): &(&str, f32, f32)| {
                *name != lips::PAUSE && *start > heard.to - 0.05
            };
            (heard, line.spans().find(speaks).map(|span| span.1))
        })
        .collect();
    let laugh_seed = Dice::new(line).0;
    let laughing = |t: f32| {
        (laughs.iter().enumerate()).filter_map(move |(n, &(heard, next))| {
            let shows = shows(heard, next, t);
            (shows.face > 0.0).then(|| {
                let seed = laugh_seed.wrapping_add(n as u64);
                (heard.by, shows, laugh::follow(seed, heard, t))
            })
        })
    };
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
        // Between the first sound and the last it is the mouth of a speaker.
        // The brows and the eyes are those of a speaker all the time, so the
        // feeling neither jumps nor fades with the last word.
        let aloud = plateau(t, talk.0, talk.1, 0.45);
        let share = |name: &str| if part(name) == 2 { aloud } else { 1.0 };
        for (name, value) in &mut now {
            *value *= 1.0 - share(name);
        }
        for (name, value) in acting.voiced.at(t) {
            let share = share(&name);
            *now.entry(name).or_default() += value * share;
        }
        // The feeling follows the voice, and each part of the face wavers in
        // its own way.
        let heat = acting.heat.at(t)[0];
        let voice = slowly(|t| line.loudness_at(t).max(-24.0), t, 0.18);
        let swell = SWELLS * ((voice + 9.0) / 10.0).clamp(-0.6, 0.7) * speaks;
        for (name, value) in &mut now {
            let part = part(name);
            let wavers = 0.6 * wave(part, t) + 0.4 * wave(3 + part, t);
            *value = (*value * (1.0 + WAVERS * wavers + swell)).min(most(name));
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

        let told = now.clone();

        // The brows go up with some of the stresses, also out of a frown.
        let frown = now.get("brow_lowerer_l").copied().unwrap_or(0.0);
        let glares = smooth(acting.glares.at(t)[0] / 0.6);
        // Raised outer ends would wipe the grief off the brows.
        let mourns = smooth(acting.mourns.at(t)[0] / 0.6);
        for (stress, (_, _, roll)) in stresses.iter().zip(&ways) {
            if stress.by < 0.85 || (!stress.main && *roll > 0.45) {
                continue;
            }
            let wide = if t < stress.at {
                STRESS_BROWS_S.0
            } else {
                STRESS_BROWS_S.1
            };
            let by = stress.by * lively * (1.2 + heat) * bell(t, stress.at, wide);
            if by < 0.01 {
                continue;
            }
            // Someone who is angry frowns harder on the word and opens the
            // eyes at it.
            lay(&mut now, "brow_lowerer", 0.2 * by * glares);
            lay(&mut now, "upper_lid_raiser", 0.12 * by * glares);
            let by = by * (1.0 - glares);
            if frown > 0.3 {
                for side in sides("brow_lowerer") {
                    if let Some(value) = now.get_mut(&side) {
                        *value *= 1.0 - (0.35 * by).min(0.7) * (1.0 - mourns);
                    }
                }
            }
            let stern = smooth(frown / 0.25) * (1.0 - mourns);
            let inner = STRESS_BROWS.0 * by * (1.0 - 0.6 * stern);
            lay(&mut now, "inner_brow_raiser", inner);
            lay(
                &mut now,
                "outer_brow_raiser",
                STRESS_BROWS.1 * by * (1.0 - mourns),
            );
        }
        let [brows, cheeks] = tints.at(t).map(|tint| tint * lively.min(1.3));
        let (up, down) = (brows.max(0.0), (-brows).max(0.0));
        let mut scale = |name: &str, by: f32| {
            for side in sides(name) {
                if let Some(value) = now.get_mut(&side) {
                    *value = (*value * by).min(most(&side));
                }
            }
        };
        // A frown gets weaker as the brows rise, and it gets stronger where
        // others would only lower them.
        scale("brow_lowerer", 1.0 - 0.45 * up + 0.3 * down * glares);
        scale("inner_brow_raiser", 1.0 - (0.35 - 0.2 * mourns) * down);
        scale("outer_brow_raiser", 1.0 - 0.5 * down);
        for name in ["lip_corner_puller", "cheek_raiser", "dimpler"] {
            scale(name, 1.0 + PHRASE_CHEEKS.0 * cheeks);
        }
        let raised = PHRASE_BROWS.0 * up * (1.0 - glares);
        // Raised inner ends over a frown would beg for pity.
        let stern = smooth(frown / 0.25) * (1.0 - mourns);
        let inner = raised * (1.0 - 0.3 * mourns) * (1.0 - 0.8 * stern);
        lay(&mut now, "inner_brow_raiser", inner);
        lay(&mut now, "outer_brow_raiser", raised * (1.0 - mourns));
        lay(&mut now, "upper_lid_raiser", 0.2 * raised);
        // Grief that turns into a frown looks like suspicion.
        let lowered = PHRASE_BROWS.1
            * down
            * (LOWERS_KINDLY + (1.0 - LOWERS_KINDLY) * glares)
            * (1.0 - mourns);
        lay(&mut now, "brow_lowerer", lowered);
        lay(&mut now, "lid_tightener", 0.4 * lowered);
        let lifted = PHRASE_CHEEKS.1 * cheeks.max(0.0);
        lay(&mut now, "cheek_raiser", lifted);
        lay(
            &mut now,
            "lip_corner_puller",
            0.7 * lifted * (1.0 - glares.max(mourns)),
        );

        let (mut air, mut lifts) = (0.0f32, 0.0f32);
        for (start, depth) in &acting.breaths {
            let parts = smooth((t - start + PARTS_S.0) / (PARTS_S.0 - PARTS_S.1));
            air = air.max(depth * parts * (1.0 - smooth((t - start) / 0.12)));
            lifts += depth * bell(t, start - 0.08, 0.2);
        }
        let lift = BREATH_BROWS * lifts.min(1.2);
        if frown > 0.3 {
            lay(&mut now, "outer_brow_raiser", 0.5 * lift * (1.0 - mourns));
        } else {
            lay(&mut now, "inner_brow_raiser", lift);
            lay(&mut now, "outer_brow_raiser", lift * (1.0 - mourns));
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

        // The voice, a new phrase and a breath may all lift the brows at once.
        for name in ["inner_brow_raiser", "outer_brow_raiser"] {
            for side in sides(name) {
                if let Some(value) = now.get_mut(&side) {
                    let free = told.get(&side).copied().unwrap_or(0.0).max(BROWS_FREELY.0);
                    *value = value.min(free + BROWS_FREELY.1 * (*value - free).max(0.0));
                }
            }
        }
        // Raised inner ends and a frown wipe each other out, and the face looks
        // as if it felt nothing. The stronger of the two wins.
        let [inner, frowns] = [sides("inner_brow_raiser"), sides("brow_lowerer")];
        for (inner, frowns) in inner.iter().zip(&frowns) {
            let [up, down] = [inner, frowns].map(|side| now.get(side).copied().unwrap_or(0.0));
            let wins = (up - down) / (up + down).max(0.05);
            for (side, wins) in [(frowns, wins), (inner, -wins)] {
                if let Some(value) = now.get_mut(side) {
                    *value *= 1.0 - BROWS_YIELD * smooth(wins / 0.35);
                }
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
        let ended = if acting.laughs {
            0.0
        } else {
            smooth((t - talk.1 - 0.25) / 0.5)
        };
        let mut beams = 0.0;
        if t > talk.1 && !acting.laughs {
            let felt: Vec<f32> = mouth_names.iter().map(|name| mean(&now, name)).collect();
            let teeth = smooth(muscles.shape(&felt)[GAP] / 0.1);
            // The smile lets go with the voice, before the lips meet.
            let broad = (muscles.shape(&felt)[GAP] - BEAMS_FROM.0) / (BEAMS_FROM.1 - BEAMS_FROM.0);
            beams = BEAMS * smooth(broad) * smooth(mean(&now, "lip_corner_puller") / 0.3);
            let eases = (1.0 - beams)
                * smooth((t - talk.1) / 0.5)
                * teeth
                * smooth(mean(&now, "lip_corner_puller") / 0.3);
            // Only a smile with open lips stretches them.
            for (name, by) in [
                ("lip_corner_puller", SMILE_EASES),
                ("dimpler", SMILE_EASES),
                ("cheek_raiser", SMILE_EASES),
                ("lip_stretcher", 1.0),
            ] {
                for side in sides(name) {
                    if let Some(value) = now.get_mut(&side) {
                        *value *= 1.0 - by * eases;
                    }
                }
            }
        }
        let ended = ENDS_SHUT * ended * (1.0 - beams);
        let both = |name: &str| mean(&now, name);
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
            } else if m == WIDTH {
                own *= 1.0 - GRIEF_SPREADS_LESS * mourns;
            } else if [CORNER, UPPER].contains(&m) {
                own -= (own - around) * SMILE_STEADIES * smile * speaks * (1.0 - shut);
            }
            let shift = shift[m] * (1.0 - 0.6 * round * f32::from(!opens));
            own * gain[m] + shift * speaks + shape[m] * stays
        });
        for m in [GAP, UPPER, LOWER, JAW] {
            mouth[m] *= 1.0 - ended;
        }
        let beaming = beams / BEAMS * smooth((t - talk.1) / BEAMS_OVER_S);
        for m in 0..mouth.len() {
            mouth[m] += (shape[m] - mouth[m]) * beaming;
        }
        if directed(line) {
            let opens = OPENS_DIRECTED.0 + (OPENS_DIRECTED.1 - OPENS_DIRECTED.0) * heat;
            let opens = opens * (1.0 - (1.0 - TEETH_OPEN) * moved.teeth[n]);
            for m in [GAP, UPPER, LOWER, JAW] {
                mouth[m] *= 1.0 - (1.0 - opens) * speaks;
            }
        }
        if mouth[GAP] > WIDENS.0 {
            let by = if directed(line) {
                WIDENS.1 * (1.0 - WIDENS_GRIEF * mourns)
            } else {
                WIDENS_UNDIRECTED
            };
            let widens = 1.0 + by * (mouth[GAP] - WIDENS.0) / mouth[GAP];
            for m in [GAP, UPPER, LOWER, JAW] {
                mouth[m] *= 1.0 + (widens - 1.0) * speaks;
            }
        }
        let (free, rest) = OPENS_FREELY;
        if mouth[GAP] > free {
            let eased = free + rest * (1.0 - (-(mouth[GAP] - free) / rest).exp());
            let eased = eased / mouth[GAP];
            for m in [GAP, UPPER, LOWER, JAW] {
                mouth[m] *= 1.0 - (1.0 - eased) * speaks;
            }
        }
        // Someone who is silent with a closed mouth has it quite closed.
        // The mouth of the last sound closes slowly, so it is not shut yet.
        let opens = shape[GAP].max(moved.mouth[n][GAP]) * (1.0 - ended);
        let closes = (1.0 - speaks) * (1.0 - smooth((opens - 0.002) / 0.022));
        mouth[GAP] = lips::above_nothing(mouth[GAP]) * (1.0 - closes);
        // For a W the jaw goes down a little behind lips that nearly touch.
        let cover = moved.cover[n] * speaks;
        let open = smooth(mouth[GAP] / 0.07) * speaks * (1.0 - cover);
        mouth[UPPER] -= LIPS_LOWER * open;
        mouth[LOWER] += LIPS_LOWER * open;
        let grim = acting.grim.at(t)[0];
        mouth[CORNER] += CORNERS_LIFT * open * (1.0 - GRIM_LEVEL.0 * grim);
        if speaks > 0.5 {
            // No lips come closer together or lower than this.
            let narrow = NARROW.0 + NARROW.1 * mouth[GAP];
            mouth[WIDTH] = mouth[WIDTH].max(-narrow.min(NARROW_MOST));
            let slope = CORNERS_LOWEST.1 + CORNERS_FALL * grim;
            let lowest = CORNERS_LOWEST.0 + slope * mouth[GAP];
            mouth[CORNER] = mouth[CORNER].max(-lowest);
        }
        // An open mouth is hardly wider than a closed one, except in a smile.
        // Drawn far apart, open lips look like a grin.
        let far_open = smooth((mouth[GAP] - SPREAD_GAP.0) / SPREAD_GAP.1) * (1.0 - smile);
        let spread = moved.spread[n] * speaks * speak * (1.0 - SPREAD_LESS * far_open);
        mouth[WIDTH] += SPREAD_WIDE * spread * (1.0 - GRIEF_SPREADS_LESS * mourns);
        mouth[CORNER] += SPREAD_UP * spread * (1.0 - (GRIM_LEVEL.1 * grim).max(mourns));
        // Every round sound pushes the lips forward, also next to a wide one or
        // in a smile. The rest of the mouth is found around that.
        let [purse, draws, turns] = moved.purse[n];
        let purse = purse * speaks * (1.0 - moved.tuck[n]);
        let stays = speak.min(1.15) * (1.0 - (1.0 - PURSE_SMILES) * smile);
        let told = [
            ("lip_pucker", draws * stays, purse),
            ("lip_funneler", turns * stays, purse),
        ];
        let pushed: Vec<f32> = (mouth_names.iter())
            .map(|name| told.iter().find(|of| of.0 == *name).map_or(0.0, |of| of.1))
            .collect();
        let pushed = muscles.shape(&pushed);
        for m in [WIDTH, OUT, THICK_UPPER, THICK_LOWER] {
            mouth[m] += (pushed[m] - mouth[m]) * purse;
        }
        mouth[WIDTH] += ROUND_SMILES * shape[WIDTH].max(0.0) * smooth(smile / 0.3) * purse;
        // The jaw makes room for the lips that come together over it.
        mouth[GAP] += cover * COVER_TOWARD / LIPS_MEET.1;
        mouth[LOWER] += cover * COVER_TOWARD / LIPS_MEET.1;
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
        let long = (gaps.iter())
            .map(|(start, end)| {
                let long = (end - start - PAUSE_SHUTS_S.0) / (PAUSE_SHUTS_S.1 - PAUSE_SHUTS_S.0);
                smooth(long) * plateau(t, *start, *end, 0.1)
            })
            .fold(0.0, f32::max);
        let dips = (gaps.iter())
            .map(|(start, end)| {
                let (from, to) = PAUSE_DIPS_FROM_S;
                let dips = PAUSE_DIPS * smooth((end - start - from) / (to - from));
                let (shuts, parts) = PAUSE_DIPS_S;
                dips * smooth((t - start) / shuts) * smooth((end - t) / parts)
            })
            .fold(0.0, f32::max);
        let goes_on = plateau(t, talk.0, talk.1, 0.2) * (1.0 - long) * (1.0 - dips);
        let goes_on = PAUSE_GAP * goes_on;
        // A smile that stays open after the last word does not close first.
        let stays = smooth((t - talk.1 + 0.1) / BEAMS_OVER_S) * smooth(smile / 0.3);
        let quiet = (1.0 - speaks).max(stays);
        let rests = rests.max(acting.apart.at(t)[0]).max(goes_on) * quiet;
        // After the last word the lips come together again, slowly.
        let rests = rests * (1.0 - ended);
        let sighs = (silences.iter())
            .map(|(start, end)| smooth((t - start - 0.05) / 0.1) * smooth((end + 0.1 - t) / 0.12))
            .fold(0.0, f32::max);
        let sighs = if sighs > 0.0 {
            let loud = slowly(|t| line.loudness_at(t), t, 0.06);
            sighs * smooth((loud - SIGH_DB.0) / SIGH_DB.1)
        } else {
            0.0
        };
        // Nobody opens the mouth wide for a breath and only then rounds the
        // lips for the W that comes after it.
        let least = (BREATH_GAP * air * (1.0 + 0.6 * heat) * (1.0 - 0.7 * purse))
            .max(rests * breathes)
            .max(SIGH_GAP * sighs);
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
                    value * (1.0 - 0.9 * speaks * (1.0 - moved.seal[n]))
                } else if ["jaw_drop", "lower_lip_depressor", "upper_lip_raiser"].contains(name) {
                    value * (1.0 - 0.6 * speaks) * (1.0 - shut) * (1.0 - ended)
                } else {
                    value * (1.0 - (0.25 + 0.45 * round) * speaks)
                }
            })
            .collect();
        let found = (muscles.solve(&mouth, &near, moved.teeth[n], &told)).to_vec();
        let slant = 1.0 - SLANT_GOES.0 * smooth(mouth[GAP] / SLANT_GOES.1);
        for (c, name) in mouth_names.iter().enumerate() {
            // What the feeling does to one side more than to the other stays.
            for side in sides(name) {
                let more = now.get(&side).copied().unwrap_or(0.0) - of_feeling[c];
                let more = more * slant;
                now.insert(side, (found[c] + more).clamp(0.0, 1.0));
            }
        }
        let along = [
            (
                "nose_wrinkler",
                NOSE_SPEAKS[0]
                    + NOSE_SPEAKS[1] * mouth[GAP].max(0.0)
                    + NOSE_SPEAKS[2] * mouth[UPPER].max(0.0)
                    + 0.015 * wave(3, 1.7 * t),
            ),
            (
                "cheek_raiser",
                CHEEKS_SPEAK * mouth[CORNER].max(0.0) + 0.02 + 0.02 * wave(7, 1.4 * t),
            ),
            (
                "dimpler",
                (DIMPLES_SPEAK.0 + DIMPLES_SPEAK.1 * smile + 0.03 * wave(6, 1.9 * t))
                    * (1.0 - moved.round[n]),
            ),
        ];
        for (name, by) in along {
            for side in sides(name) {
                let value = now.entry(side).or_default();
                *value += by.max(0.0) * speaks * (1.0 - *value);
            }
        }
        let closes = closes * (1.0 - smooth(least / 0.03));
        if cover > 0.0 || closes > 0.0 {
            let jaw = now.get("jaw_drop").copied().unwrap_or(0.0);
            let toward = cover * COVER_TOWARD + closes * (CLOSED_TOWARD.0 + CLOSED_TOWARD.1 * jaw);
            let whole = now.entry("lips_toward".into()).or_default();
            *whole += toward;
            // Closed lips stop where they meet. Further on, they would slide
            // over each other.
            let apart = muscles.shape(&found)[GAP].max(0.0);
            let meets = LIPS_MEET.0 + LIPS_MEET.1 * apart;
            *whole -= (*whole - meets).max(0.0) * (1.0 - speaks);
            // Those of a speaker stay a little apart, or a W looks like a B.
            let nears = (meets - LIPS_MEET.1 * COVER_GAP).max(0.0);
            *whole -= (*whole - nears).max(0.0) * speaks;
        }
        for (by, shows, laugh) in laughing(t) {
            laugh_over(&mut now, by, &shows, &laugh);
        }
        for (name, value) in &mut now {
            let left = match name.as_bytes() {
                [.., b'_', b'l'] => 1.0,
                [.., b'_', b'r'] => -1.0,
                _ => continue,
            };
            let part = part(name);
            let keeps = if part == 2 {
                UNEVEN_SILENT - (UNEVEN_SILENT - UNEVEN_SPEECH) * speaks
            } else {
                1.0
            };
            let lean = keeps * (leans[part] + UNEVEN.1 * wave(6 + part, t));
            *value = (*value * (1.0 + left * lean * lively.min(1.3))).clamp(0.0, most(name));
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
        // Someone who has said the last word still breathes and moves.
        let drifts = 1.0 + ENDS_DRIFTING * smooth((t - talk.1) / 0.5);
        let mut head = [
            stand[0]
                + SEMITONE_DEG[0] * height * before
                + drifts * (0.7 * wave(1, t) + 0.15 * wave(4, t)),
            stand[1] + drifts * (0.6 * wave(2, t) + 0.15 * wave(5, t)),
            stand[2]
                + limited(
                    SEMITONE_DEG[2] * height + DECIBEL_DEG[2] * loud,
                    if directed(line) {
                        far(TILTS_MOST)
                    } else {
                        f32::INFINITY
                    },
                ) * side_of_voice
                + drifts * 0.5 * wave(0, t),
        ];
        let mut nods = SEMITONE_DEG[1] * height + DECIBEL_DEG[1] * loud;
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
            nods += by * moves;
            head[0] += 0.6 * by * side * bell(t, stress.at + 0.07, 0.22);
            head[2] += 0.22 * by * (roll - 0.5) * 2.0 * bell(t, stress.at + 0.1, 0.25);
        }
        if directed(line) {
            let through = ((t - talk.0) / (talk.1 - talk.0).max(0.1)).clamp(0.0, 1.0);
            let shows = smooth((t - talk.0 + 0.4) / 0.4) * (1.0 - smooth((t - talk.1 - 0.1) / 0.9));
            nods += FALLS_DEG * (1.0 - 2.0 * through) * shows;
            nods = limited(nods, far(NODS_MOST));
        }
        head[1] += nods;
        let lively = 1.0 + HEAD_LIVELY * (lively - 1.0);
        let lively = lively * acting.sways.at(t)[0];
        for (axis, head) in head.iter_mut().enumerate() {
            *head = *head * lively + posed[axis] + if axis < 2 { along[axis] } else { 0.0 };
        }
        head[1] += BREATH_DEG * lifts;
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
    // A laugh has the movement of a heavy head already.
    if !laughs.is_empty() {
        let mut narrows = vec![0.0f32; count];
        for (n, (&t, head)) in times.iter().zip(&mut take.head).enumerate() {
            let (mut trunk, mut shoulders) = ([0.0f32; 3], [0.0f32; 2]);
            let mut shown = 0.0f32;
            for (by, shows, laugh) in laughing(t) {
                shown = shown.max(shows.face);
                let least = LAUGH_LEAST[2];
                let by = (least + (1.0 - least) * by.clamp(0.0, 1.0)) * shows.face;
                let add = |to: &mut [f32], of: &[f32]| {
                    to.iter_mut().zip(of).for_each(|(to, of)| *to += of * by);
                };
                add(head, &laugh.head);
                add(&mut trunk, &laugh.trunk);
                add(&mut shoulders, &laugh.shoulders);
            }
            let up = take.gaze[n][1] - head[1] - trunk[1];
            let bowed = LAUGH_NARROWS[1] * up.clamp(0.0, LAUGH_BOWED_DEG);
            let back = 1.0 - smooth(-up / LAUGH_BACK_DEG);
            narrows[n] = shown * (LAUGH_NARROWS[0] + bowed) * back;
            *head = head.map(short);
            take.trunk.push(trunk.map(short));
            take.shoulders
                .push(shoulders.map(|up| (up * 1e4).round() / 1e4));
        }
        for side in sides("eyes_closed") {
            let curve = (take.controls.entry(side)).or_insert_with(|| vec![0.0; count]);
            for (shut, narrows) in curve.iter_mut().zip(&narrows) {
                *shut += narrows * (1.0 - *shut);
            }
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
        let n = ((seconds + take.lead) * RATE) as usize;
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
        let (least, most) =
            (jaw.iter()).fold((f32::MAX, 0.0f32), |(a, b), x| (a.min(*x), b.max(*x)));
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
    fn the_body_laughs_only_while_the_voice_does() {
        let take = perform(&laughing_line());
        assert_eq!(take.trunk.len(), take.head.len());
        assert_eq!(take.shoulders.len(), take.head.len());
        let up = |from: f32, to: f32| {
            let n = |t: f32| ((t + take.lead) * RATE) as usize;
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
        let seal = |t: f32| take.seal[((t + take.lead) * RATE) as usize];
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
}
