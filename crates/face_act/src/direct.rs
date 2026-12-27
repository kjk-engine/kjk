//! Makes the script of a line from a few notes about how it is meant: the
//! feeling from a word on, and in which way the character says it. The games
//! have more than 26,000 recorded lines, so most scripts are made here and
//! not by hand. Where the eyes go, how the brows ask and when the head shakes
//! follows what studies of speakers found (docs/FACE.md).

use std::collections::BTreeMap;

use crate::act::{Dice, phrases, sighs, stresses};
use crate::cues::Emotion;
use crate::line::{Gaze, Line, Moment, Mood, Way};

/// The words that a speaker may shake or nod the head on.
const NO: [&str; 16] = [
    "no", "not", "never", "nothing", "nobody", "none", "can't", "cannot", "don't", "won't",
    "isn't", "doesn't", "didn't", "wasn't", "neither", "nor",
];
const YES: [&str; 9] = [
    "yes",
    "yeah",
    "indeed",
    "certainly",
    "agreed",
    "exactly",
    "absolutely",
    "definitely",
    "sure",
];
/// A question that begins with one of these wants more than a yes or a no. The
/// brows come down for it, and they go up for the other kind.
const ASKS: [&str; 9] = [
    "who", "what", "when", "where", "why", "how", "which", "whose", "what's",
];

/// A pause of this length (seconds) begins a new thought. The eyes move and the
/// brows let go.
const THOUGHT_S: f32 = 0.24;
/// The eyes only leave the listener in phrases at least this long (seconds).
const LEAVES_S: f32 = 0.75;
/// How much less often they leave in a phrase that follows the one before it
/// without a pause. People who speak look elsewhere for 40% of the time.
const LEAVES_LESS: f32 = 0.65;
/// Notes say how strong a feeling is in the voice, and most of them lie
/// between 0.2 and 0.5. On a face that is hardly visible, so it shows this
/// power of them: the first for a feeling that smiles, the second for anger
/// and fear, and the third for every other one.
const SHOWS: [f32; 3] = [0.8, 0.38, 0.5];
/// The head shakes at most once in this time (seconds), and for this long.
const SHAKES_EVERY_S: f32 = 4.0;
const SHAKES_S: f32 = 0.55;
/// The head takes a pose of its own in every phrase at least this long
/// (seconds): how far (degrees) it turns with the eyes that leave, how far it
/// turns when they stay, and how much its nod and its tilt vary. Blind judges
/// called half of these angles stiff.
const POSES_S: f32 = 0.45;
const POSES_DEG: [f32; 4] = [4.0, 5.4, 4.0, 4.4];
/// The eyes start away from the listener only for a feeling whose eyes leave
/// at least this often. Everyone else begins with the listener. A word that
/// counts within this time (seconds) after the start of a phrase keeps them
/// there too, because nobody looks aside on it.
const SHY_LEAVES: f32 = 0.75;
const COUNTS_SOON_S: f32 = 0.5;
/// A line that starts with the eyes away has them less far to the side, and
/// they come back within this time (seconds). Blind judges took a longer look
/// for a stiff stare.
const STARTS_ASIDE: f32 = 0.6;
const STARTS_AWAY_S: f32 = 1.0;
/// How much of the first feeling already shows in a neutral start of a line.
const FORESHADOWS: f32 = 0.45;
/// What mockery adds to the face: a smile on one side, one raised brow and
/// narrow eyes.
const MOCKS_SMIRK: f32 = 0.22;
/// Scorn and a smirk lift one side of the mouth. A character who does that in
/// every other line looks like a caricature. So only this share of the lines
/// that call for it has it, and of the lines that mock someone. The note must
/// give the feeling at least the third number.
const SNEERS: [f32; 3] = [0.35, 0.6, 0.25];
/// The least length (seconds) of a pause in which it shows.
const SNEERS_PAUSE_S: f32 = 0.3;
/// How long (seconds) it takes to come, how long after the start of that it
/// begins to go, and how long that takes.
const SNEERS_S: [f32; 3] = [0.35, 0.75, 0.6];
/// What the face shows of it in the rest of the time: how much of the
/// one-sided mouth, and how much of feelings that move both sides alike.
const LEVEL: f32 = 0.18;
const LEVEL_SCORN: [(&str, f32); 2] = [("angry", 0.35), ("disgusted", 0.2)];
const LEVEL_SMIRK: [(&str, f32); 1] = [("smile", 0.45)];
/// How much a character on duty looks away, turns the head to a new pose, moves
/// the brows, how lively the voice makes the face, and how far the head moves
/// besides its poses, as shares of the usual.
const ON_DUTY: [f32; 5] = [0.3, 0.45, 0.6, 0.8, 0.5];
const MOCKS_BROWS: [f32; 3] = [0.2, 0.5, 0.1];
const MOCKS_LIDS: f32 = 0.18;
/// How often the brows go along with a new thought, and with a phrase that
/// follows the one before it without a pause.
const BROWS: [f32; 2] = [0.8, 0.4];
/// How much more the word that counts is stressed: at least, and by how much
/// at most in a line with a strong feeling. An actor picks such words too.
const STRESSES: [f32; 2] = [1.1, 0.25];
/// It takes another one with the word that counts when that comes at least this
/// long (seconds) after the first and before the end.
const POSES_AGAIN_S: [f32; 2] = [0.55, 0.3];
/// How much of a feeling stays in the face when the next one begins. Nobody
/// drops their anger from one word to the next.
const LINGERS: f32 = 0.35;
/// A smile grows by this factor when the voice has ended, because the lips are
/// free again. A sad or frightened face keeps its inner brows up by the second
/// number, and a smiling one lifts both ends of the brows by the third.
const GROWS_AFTER: f32 = 1.25;
const PLEADS_AFTER: f32 = 0.22;
const LIFTS_AFTER: f32 = 0.12;
/// How often a sad, shy or frightened speaker bows the head and looks down on
/// the word that counts, and how far (degrees) the head goes down.
const BOWS: f32 = 0.5;
const BOWS_DEG: f32 = 3.5;
/// Where the eyes of someone who sighs in scorn go (degrees), and how long
/// (seconds) they stay up before the lids close over them.
const ROLLS_DEG: [f32; 2] = [11.0, 8.5];
const ROLLS_S: f32 = 0.55;

/// What a feeling does to the rest of the acting.
struct Manner {
    /// How often the eyes leave the listener at a new thought, and where they
    /// go (degrees to the left or right, and up).
    leaves: f32,
    to: [f32; 2],
    /// How the head is held: up, and tilted to one side.
    head: [f32; 2],
    /// How lively the head and the brows are, and how deep the breath is.
    lively: f32,
    breath: f32,
    /// How the brows stress a thought: the inner ends, the outer ends, and how
    /// far they are lowered.
    brows: [f32; 3],
}

fn manner(emotion: Option<Emotion>) -> Manner {
    let of = |leaves, to, head, lively, breath, brows| Manner {
        leaves,
        to,
        head,
        lively,
        breath,
        brows,
    };
    match emotion {
        Some(Emotion::Sad | Emotion::Pain) => of(
            0.85,
            [8.0, -14.0],
            [-3.0, 2.0],
            1.25,
            0.75,
            [0.35, 0.0, 0.05],
        ),
        Some(Emotion::Afraid) => of(0.8, [15.0, -11.0], [-0.5, 0.0], 1.35, 1.0, [0.3, 0.0, 0.25]),
        Some(Emotion::Surprised) => of(0.4, [12.0, 5.0], [1.5, 0.0], 1.3, 0.9, [0.15, 0.2, 0.0]),
        Some(Emotion::Angry) => of(0.4, [14.0, -5.0], [-2.5, 0.0], 1.35, 0.95, [0.0, 0.0, 0.35]),
        Some(Emotion::Disgusted) => of(0.6, [16.0, 2.0], [1.0, 1.5], 1.1, 0.7, [0.0, 0.0, 0.25]),
        Some(Emotion::Contempt | Emotion::Smirk) => {
            of(0.6, [14.0, 6.0], [1.0, 3.5], 1.15, 0.6, [0.0, 0.2, 0.15])
        }
        Some(Emotion::Happy | Emotion::Grin | Emotion::Laughing) => {
            of(0.5, [12.0, 6.0], [0.5, 3.0], 1.35, 0.8, [0.2, 0.2, 0.0])
        }
        Some(Emotion::Shy) => of(0.9, [8.0, -18.0], [-3.0, 3.0], 1.0, 0.6, [0.2, 0.1, 0.0]),
        Some(Emotion::Smile | Emotion::Polite) => {
            of(0.55, [11.0, -7.0], [-0.5, 4.0], 1.1, 0.65, [0.2, 0.18, 0.0])
        }
        None => of(0.6, [11.0, 4.0], [0.0, 2.0], 1.15, 0.65, [0.16, 0.2, 0.06]),
    }
}

/// How strongly the face shows the feelings of a note. Together they are never
/// stronger than one whole feeling.
fn shown(mood: &Mood) -> BTreeMap<String, f32> {
    let feel = &mood.feel;
    let power = |name: &str| match Emotion::named(name) {
        Some(
            Emotion::Smile
            | Emotion::Polite
            | Emotion::Shy
            | Emotion::Smirk
            | Emotion::Happy
            | Emotion::Grin
            | Emotion::Laughing,
        ) => SHOWS[0],
        Some(Emotion::Angry | Emotion::Afraid) => SHOWS[1],
        _ => SHOWS[2],
    };
    let shown = |(name, by): (&String, &f32)| (name.clone(), by.clamp(0.0, 1.0).powf(power(name)));
    // A shy face smiles, which does not go with grief or fear.
    let grave = (feel.keys()).any(|name| {
        matches!(
            Emotion::named(name),
            Some(Emotion::Sad | Emotion::Pain | Emotion::Afraid)
        )
    });
    let on_duty = mood.way == Some(Way::Formal);
    let fits = |name: &String| match Emotion::named(name) {
        Some(Emotion::Shy) => !grave && !on_duty,
        Some(Emotion::Smile | Emotion::Polite | Emotion::Smirk) => !on_duty,
        _ => true,
    };
    let mut all: BTreeMap<String, f32> = (feel.iter())
        .filter(|(name, _)| fits(name))
        .map(shown)
        .collect();
    // The recording says where the character laughs. Around that they are glad.
    if let Some(laughs) = all.remove(Emotion::Laughing.name()) {
        let glad = all.entry(Emotion::Happy.name().into()).or_insert(0.0);
        *glad = glad.max(laughs);
    }
    if mood.way == Some(Way::Mocks) {
        let smirk = all.entry("smirk".into()).or_insert(0.0);
        *smirk = smirk.max(MOCKS_SMIRK);
    }
    let sum: f32 = all.values().sum();
    let less = if sum > 1.0 { 1.0 / sum } else { 1.0 };
    all.into_iter()
        .map(|(name, by)| (name, by * less))
        .collect()
}

/// `feel` with both sides of the mouth nearly alike. Scorn becomes a cold look,
/// and a smirk becomes a small smile.
fn level(mut feel: BTreeMap<String, f32>) -> BTreeMap<String, f32> {
    for (one_sided, both) in [
        ("contempt", LEVEL_SCORN.as_slice()),
        ("smirk", LEVEL_SMIRK.as_slice()),
    ] {
        let Some(by) = feel.get_mut(one_sided) else {
            continue;
        };
        let was = *by;
        *by *= LEVEL;
        for (name, share) in both {
            let by = feel.entry((*name).to_string()).or_insert(0.0);
            *by = by.max(share * was);
        }
    }
    feel
}

/// The moment in which one side of the mouth goes up, and the one in which it
/// comes down again: at most once in a line. While someone speaks, the sounds
/// need the lips. So it comes in the pause after a phrase or after the last
/// word, as with people who enjoy what they have just said.
fn sneer(line: &Line, phrases: &[(f32, f32)], dice: &mut Dice) -> Vec<Moment> {
    let [share, mocking, least] = SNEERS;
    let (chance, which) = (dice.roll(), dice.roll());
    // The end of a phrase, and when the lips are needed again.
    let free = phrases.iter().enumerate().filter_map(|(n, (_, end))| {
        let next = phrases.get(n + 1).map_or(f32::INFINITY, |next| next.0);
        (next - end >= SNEERS_PAUSE_S).then_some((*end, next))
    });
    let free: Vec<(f32, f32)> = free.collect();
    let mut fits = Vec::new();
    for (n, mood) in line.moods.iter().enumerate() {
        let strong = ["contempt", "smirk"].map(|name| mood.feel.get(name).copied().unwrap_or(0.0));
        let mocks = mood.way == Some(Way::Mocks);
        let calls = mocks || strong[0].max(strong[1]) >= least;
        let chances = if mocks { mocking } else { share };
        if !calls || mood.way == Some(Way::Formal) || chance > chances {
            continue;
        }
        let starts = |mood: &Mood| line.words.get(mood.at).map(|word| word.1);
        let Some(begins) = starts(mood) else { continue };
        let ends = (line.moods.get(n + 1).and_then(starts)).unwrap_or(f32::INFINITY);
        let inside = |(at, _): &&(f32, f32)| begins < *at && *at < ends;
        fits.extend(
            free.iter()
                .filter(inside)
                .map(|&(at, next)| (n, at, next.min(ends))),
        );
    }
    let Some(&(n, at, next)) = fits.get((which * fits.len() as f32) as usize) else {
        return Vec::new();
    };
    let feel = match n {
        0 => shown(&line.moods[0]),
        n => after(&line.moods[n - 1], &line.moods[n]),
    };
    let moment = |at: f32, over: f32, feel| Moment {
        at: format!("@{:.2}", at.max(0.0)),
        early: 0.0,
        over,
        feel: Some(feel),
        ..Moment::default()
    };
    let comes = at - 0.4 * SNEERS_S[0];
    let goes = comes + SNEERS_S[1];
    let mut moments = vec![moment(comes, SNEERS_S[0], feel.clone())];
    // A feeling that begins with the next phrase ends it as well.
    let another = (line.moods.get(n + 1)).and_then(|mood| line.words.get(mood.at));
    if another.is_none_or(|word| word.1 > next.min(goes) + 0.3) {
        moments.push(moment(goes, SNEERS_S[2], level(feel)));
    }
    moments
}

/// The feelings of `now` with what is left of those in `before`.
fn after(before: &Mood, now: &Mood) -> BTreeMap<String, f32> {
    let mut feel = shown(now);
    for (name, by) in shown(before) {
        let left = feel.entry(name).or_insert(0.0);
        *left = left.max(LINGERS * by);
    }
    let sum: f32 = feel.values().sum();
    if sum > 1.0 {
        feel.values_mut().for_each(|by| *by /= sum);
    }
    feel
}

/// The strongest feeling and the strength of all of them.
fn strongest(feel: &BTreeMap<String, f32>) -> (Option<Emotion>, f32) {
    let known = (feel.iter()).filter_map(|(name, by)| Some((Emotion::named(name)?, *by)));
    let most = known.max_by(|a, b| a.1.total_cmp(&b.1));
    (
        most.map(|(emotion, _)| emotion),
        feel.values().sum::<f32>().clamp(0.0, 1.0),
    )
}

/// What stands behind each word of the line in its text: `?`, `!`, `...` and
/// so on.
fn marks(line: &Line) -> Vec<String> {
    let mut marks = vec![String::new(); line.words.len()];
    let mut rest = line.text.as_str();
    for (n, (word, ..)) in line.words.iter().enumerate() {
        let Some(at) = rest.to_ascii_lowercase().find(&word.to_ascii_lowercase()) else {
            continue;
        };
        // A word that the search finds far ahead is another one.
        if at > 40 {
            continue;
        }
        rest = &rest[at + word.len()..];
        let ends = rest
            .find(|c: char| c.is_alphanumeric() || c == '\'')
            .unwrap_or(rest.len());
        marks[n] = rest[..ends].trim().to_string();
    }
    marks
}

/// The name by which a script calls the word number `at`.
fn called(line: &Line, at: usize) -> String {
    let name = &line.words[at].0;
    let same = |word: &(String, f32, f32)| word.0.eq_ignore_ascii_case(name);
    match line.words[..at].iter().filter(|word| same(word)).count() {
        0 => name.clone(),
        before => format!("{name}#{}", before + 1),
    }
}

/// The script of `line`, from its moods.
pub fn direct(line: &Line) -> Vec<Moment> {
    let line = &line.without_laughs();
    if line.words.is_empty() {
        return opens(line).into_iter().collect();
    }
    let mut dice = Dice::new(line);
    let phrases = phrases(line);
    let stresses = stresses(line, &phrases);
    let marks = marks(line);
    let mood_at = |word: usize| {
        (line.moods.iter())
            .rfind(|mood| mood.at <= word)
            .or(line.moods.first())
    };
    let mut script: Vec<Moment> = opens(line).into_iter().collect();
    let sneer = sneer(line, &phrases, &mut Dice(dice.0 ^ 0x51ee_7a11_0c0c_a11f));
    let mut side = if dice.roll() < 0.5 { -1.0f32 } else { 1.0 };
    let first = mood_at(0);
    let shy = first.is_some_and(|mood| {
        let (emotion, _) = strongest(&mood.feel);
        manner(emotion).leaves > SHY_LEAVES
            || matches!(mood.way, Some(Way::Recalls | Way::Hesitates))
    });
    if let Some(open) = script.first_mut() {
        let manner = manner(first.and_then(|mood| strongest(&mood.feel).0));
        // Nobody begins a sentence with the face straight ahead and level.
        let mut own = Dice(dice.0 ^ 0x2545_f491_4f6c_dd1d);
        let turn = side * POSES_DEG[1] * (0.4 + 0.6 * own.roll());
        if let Some(head) = &mut open.head {
            head[0] = if shy { turn } else { -turn };
            head[1] += 0.5 * POSES_DEG[2] * own.side();
            head[2] = head[2] * -side + 0.7 * POSES_DEG[3] * own.side();
        }
        open.look = Some(if shy {
            Gaze::Degrees([STARTS_ASIDE * side * manner.to[0], manner.to[1]])
        } else {
            Gaze::Named("you".into())
        });
    }
    let mut away = shy;
    // Whether the eyes stay away until the next phrase begins.
    let mut stays = false;
    let mut shaken = f32::NEG_INFINITY;
    let mut asked = false;
    let tilt = if dice.roll() < 0.5 { -1.0f32 } else { 1.0 };
    let last_phrase = phrases.len().saturating_sub(1);
    // Every change from one note to the next, and the moment that it becomes.
    let turns = line.moods.windows(2);
    let turn = |two: &[Mood], dice: &mut Dice| {
        let mood = &two[1];
        let to = manner(strongest(&mood.feel).0);
        Moment {
            at: called(line, mood.at),
            early: 0.22,
            over: 0.45,
            feel: Some(level(after(&two[0], mood))),
            lively: Some(to.lively),
            sways: sways(two[0].way, mood.way),
            head: Some([2.5 * dice.side(), to.head[0], to.head[1] * dice.side()]),
            ..Moment::default()
        }
    };
    // The first word whose notes the script does not have yet.
    let mut told = 0;
    for (n, (start, end)) in phrases.iter().enumerate() {
        let words: Vec<usize> = (0..line.words.len())
            .filter(|at| {
                let middle = 0.5 * (line.words[*at].1 + line.words[*at].2);
                *start <= middle && middle <= *end
            })
            .collect();
        let (Some(&from), Some(&to)) = (words.first(), words.last()) else {
            continue;
        };
        let mood = mood_at(from);
        let (emotion, strength) = mood.map_or((None, 0.0), |mood| strongest(&mood.feel));
        let way = mood.and_then(|mood| mood.way);
        let mut manner = manner(emotion);
        let on_duty = way == Some(Way::Formal);
        let moves = if on_duty { ON_DUTY[1] } else { 1.0 };
        if on_duty {
            manner.brows = manner.brows.map(|by| by * ON_DUTY[2]);
            manner.head = [0.5, 0.0];
        }
        let paused = n == 0 || start - phrases[n - 1].1 > THOUGHT_S;
        let main = (stresses.iter())
            .filter(|stress| stress.main && *start <= stress.at && stress.at <= *end)
            .map(|stress| stress.at)
            .next();
        let word_of = |at: f32| {
            (words.iter().copied())
                .find(|word| line.words[*word].2 >= at)
                .unwrap_or(to)
        };

        // The feeling changes where the notes say so, also at a laugh before
        // this phrase.
        for two in turns.clone().filter(|two| (told..=to).contains(&two[1].at)) {
            script.push(turn(two, &mut dice));
        }
        told = to + 1;

        // The eyes leave the listener at the start of a thought and come back
        // with the word that counts.
        let long = end - start;
        let leaves = match way {
            Some(Way::Orders | Way::Threatens) => 0.0,
            Some(Way::Recalls | Way::Hesitates) => manner.leaves + 0.3,
            Some(Way::Confides) => manner.leaves + 0.1,
            Some(Way::Formal) => manner.leaves * ON_DUTY[0],
            _ => manner.leaves,
        };
        let leaves = leaves * if paused { 1.0 } else { LEAVES_LESS };
        let muses = matches!(way, Some(Way::Recalls | Way::Hesitates | Way::Confides));
        let soon = main.is_some_and(|at| at - start < COUNTS_SOON_S);
        let begins = (n > 0 || long > 2.0 * LEAVES_S) && (muses || !soon);
        if begins && long > LEAVES_S && !away && dice.roll() < leaves {
            side = if dice.roll() < 0.7 { -side } else { side };
            let size = 0.7 + 0.5 * dice.roll();
            let grim = matches!(
                emotion,
                Some(Emotion::Angry | Emotion::Contempt | Emotion::Disgusted)
            );
            let up = if way == Some(Way::Recalls) && manner.to[1] > -5.0 && !grim {
                9.0
            } else {
                manner.to[1]
            };
            script.push(Moment {
                at: called(line, from),
                early: 0.16,
                look: Some(Gaze::Degrees([side * manner.to[0] * size, up * size])),
                ..Moment::default()
            });
            away = true;
        }
        let pose = |turn: f32, dice: &mut Dice| {
            [
                moves * turn * (0.7 + 0.6 * dice.roll()),
                manner.head[0] + moves * POSES_DEG[2] * dice.side(),
                manner.head[1] * tilt + moves * POSES_DEG[3] * dice.side(),
            ]
        };
        if n > 0 && long > POSES_S {
            let turn = if away {
                side * POSES_DEG[0]
            } else {
                POSES_DEG[1] * dice.side()
            };
            script.push(Moment {
                at: called(line, from),
                early: 0.1,
                over: 0.6,
                head: Some(pose(turn, &mut dice)),
                ..Moment::default()
            });
        }
        let humble = matches!(
            emotion,
            Some(Emotion::Sad | Emotion::Pain | Emotion::Afraid | Emotion::Shy)
        );
        let muses = humble || muses;
        if away && !stays && muses && n != 0 && n != last_phrase && long < 1.8 && dice.roll() < 0.6
        {
            // Someone who is with their own thoughts finishes the phrase there.
            stays = true;
        } else if away {
            let back = if stays {
                *start
            } else {
                main.filter(|at| at - start > 0.5)
                    .unwrap_or(start + 0.6 * long)
            };
            stays = false;
            let back = if n == last_phrase {
                back.min(end - 0.35)
            } else {
                back
            };
            let back = if n == 0 {
                back.min(start + STARTS_AWAY_S)
            } else {
                back
            };
            script.push(Moment {
                at: called(line, word_of(back)),
                early: 0.1,
                over: 0.55,
                look: Some(Gaze::Named("you".into())),
                head: Some(pose(side, &mut dice)),
                ..Moment::default()
            });
            away = false;
        } else if let Some(at) = main
            && humble
            && at - start > 0.3
            && end - at > 0.25
            && way != Some(Way::Orders)
            && dice.roll() < BOWS
        {
            // The eyes come up again with the next phrase.
            let [turn, up, tilts] = pose(POSES_DEG[1] * side, &mut dice);
            script.push(Moment {
                at: called(line, word_of(at)),
                early: 0.1,
                over: 0.6,
                look: Some(Gaze::Degrees([0.6 * side * manner.to[0], manner.to[1]])),
                head: Some([turn, up - BOWS_DEG, tilts]),
                ..Moment::default()
            });
            away = true;
        } else if let Some(at) = main
            && at - start > POSES_AGAIN_S[0]
            && end - at > POSES_AGAIN_S[1]
        {
            script.push(Moment {
                at: called(line, word_of(at)),
                early: 0.12,
                over: 0.55,
                head: Some(pose(POSES_DEG[1] * dice.side(), &mut dice)),
                ..Moment::default()
            });
        }

        // The brows stress a thought, or they ask.
        let ends = (from..=to).rev().find(|word| !marks[*word].is_empty());
        let asks = ends.is_some_and(|word| marks[word].contains('?'));
        let brows = if asks {
            // Back to the word with which the sentence began.
            let begins = (0..=to)
                .rev()
                .skip(1)
                .find(|word| marks[*word].contains(['.', '?', '!', ',']))
                .map_or(0, |word| word + 1);
            let first = line.words[begins].0.to_ascii_lowercase();
            asked = true;
            Some(if ASKS.contains(&first.as_str()) {
                [0.12, 0.1, 0.22]
            } else {
                [0.3, 0.36, 0.0]
            })
        } else if dice.roll() < if paused { BROWS[0] } else { BROWS[1] } {
            Some(manner.brows.map(|by| by * (0.7 + 0.6 * dice.roll())))
        } else if asked || paused {
            asked = false;
            Some([0.0; 3])
        } else {
            None
        };
        let mocks = way == Some(Way::Mocks);
        let brows = if mocks && !asks {
            Some(MOCKS_BROWS.map(|by| by * (0.7 + 0.6 * dice.roll())))
        } else {
            brows
        };
        if let Some([inner, outer, lowers]) = brows {
            // A smirk raises one brow, and an ordinary face nearly the same.
            let one = mocks || matches!(emotion, Some(Emotion::Smirk | Emotion::Contempt));
            let one = one && !sneer.is_empty();
            let right = if one { 0.25 } else { 1.0 };
            let hold = [
                ("inner_brow_raiser_l", inner),
                ("inner_brow_raiser_r", inner * right),
                ("outer_brow_raiser_l", outer),
                ("outer_brow_raiser_r", outer * right),
                ("brow_lowerer", lowers),
                ("lid_tightener", if mocks { MOCKS_LIDS } else { 0.0 }),
            ];
            let at = if asks {
                main.map_or(from, word_of)
            } else {
                from
            };
            script.push(Moment {
                at: called(line, at),
                early: 0.15,
                over: 0.35,
                hold: Some(
                    (hold.into_iter())
                        .filter(|(_, by)| *by > 0.01)
                        .map(|(name, by)| (name.to_string(), by))
                        .collect(),
                ),
                ..Moment::default()
            });
        }

        // The head says no, or yes.
        for &word in &words {
            let (name, begins, _) = &line.words[word];
            let name = name.to_ascii_lowercase();
            let no = NO.contains(&name.as_str());
            if !(no || YES.contains(&name.as_str())) || begins - shaken < SHAKES_EVERY_S {
                continue;
            }
            // A "no" of its own shakes the head more often than a "not".
            let own = matches!(name.as_str(), "no" | "never" | "yes" | "yeah");
            if dice.roll() > if own { 0.75 } else { 0.4 } {
                continue;
            }
            let by = (1.5 + 1.2 * strength) * if no { 1.0 } else { -0.8 };
            script.push(Moment {
                at: called(line, word),
                shake: Some(by),
                ..Moment::default()
            });
            script.push(Moment {
                at: format!("@{:.2}", begins + SHAKES_S),
                early: 0.0,
                shake: Some(0.0),
                ..Moment::default()
            });
            shaken = *begins;
        }

        // Someone who calls out or gives an order stresses it more.
        let calls = ends.is_some_and(|word| marks[word].contains('!'));
        if let Some(at) = main {
            let calls = calls || matches!(way, Some(Way::Orders | Way::Threatens));
            script.push(Moment {
                at: called(line, word_of(at)),
                stress: Some(if calls {
                    1.35
                } else {
                    STRESSES[0] + STRESSES[1] * strength * dice.roll()
                }),
                blink: calls.then_some(false),
                ..Moment::default()
            });
        }
    }
    // A line may end in a laugh, with a feeling of its own.
    let count = line.words.len();
    for two in turns.filter(|two| (told..count).contains(&two[1].at)) {
        script.push(turn(two, &mut dice));
    }
    // Someone who sighs in scorn rolls the eyes, and everyone else looks down.
    let sighs = sighs(line);
    for (n, at) in sighs.iter().copied().enumerate() {
        let word = (line.words.iter())
            .rposition(|word| word.1 < at)
            .unwrap_or(0);
        let (emotion, _) = mood_at(word).map_or((None, 0.0), |mood| strongest(&mood.feel));
        let scorns = matches!(
            emotion,
            Some(Emotion::Contempt | Emotion::Smirk | Emotion::Angry | Emotion::Disgusted)
        );
        // Nobody rolls the eyes twice in one line.
        if scorns && n + 1 < sighs.len() {
            continue;
        }
        let up = if scorns { 1.0 } else { -1.0 };
        let moment = |at: f32| Moment {
            at: format!("@{at:.2}"),
            early: 0.0,
            ..Moment::default()
        };
        script.push(Moment {
            look: Some(Gaze::Degrees([side * ROLLS_DEG[0], up * ROLLS_DEG[1]])),
            head: Some([side * 4.0, 2.5 * up, 1.5 * tilt]),
            over: 0.5,
            ..moment((at - 0.15).max(0.0))
        });
        script.push(Moment {
            look: Some(Gaze::Degrees([side * 0.6 * ROLLS_DEG[0], -8.0])),
            head: Some([side * 2.5, -3.0, 2.0 * tilt]),
            over: 0.7,
            blink: Some(true),
            ..moment(at + ROLLS_S)
        });
        let next = (line.words.iter()).find(|word| word.1 > at);
        let back = next.map_or(at + 2.2 * ROLLS_S, |word| word.1);
        script.push(Moment {
            look: Some(Gaze::Named("you".into())),
            ..moment(back.max(at + 1.6 * ROLLS_S))
        });
    }
    // The feeling stays when the voice has ended, and the brows let go.
    if let Some(last) = line.moods.last() {
        let (emotion, strength) = strongest(&last.feel);
        let Manner {
            head: [up, tilts],
            to: [aside, _],
            ..
        } = manner(emotion);
        // A sad, shy or frightened speaker looks down after the last word, and
        // half of those who feel scorn look away. Everyone else waits for the
        // answer.
        let look = match emotion {
            Some(Emotion::Sad | Emotion::Pain | Emotion::Shy | Emotion::Afraid) => {
                Some(Gaze::Degrees([0.6 * side * aside, -14.0]))
            }
            Some(Emotion::Contempt | Emotion::Smirk | Emotion::Disgusted) if dice.roll() < 0.5 => {
                Some(Gaze::Degrees([side * aside, -3.0]))
            }
            _ => None,
        };
        let sinks = if look.is_some() { 1.5 } else { 0.0 };
        let mut feel = match line.moods.as_slice() {
            [.., before, last] => after(before, last),
            _ => shown(last),
        };
        let mut hold = BTreeMap::new();
        match emotion {
            Some(Emotion::Sad | Emotion::Pain | Emotion::Afraid) => {
                hold.insert("inner_brow_raiser".to_string(), PLEADS_AFTER);
            }
            Some(Emotion::Smile | Emotion::Polite | Emotion::Shy | Emotion::Happy) => {
                feel.values_mut()
                    .for_each(|by| *by = (*by * GROWS_AFTER).min(1.0));
                hold.insert("inner_brow_raiser".to_string(), LIFTS_AFTER);
                hold.insert("outer_brow_raiser".to_string(), LIFTS_AFTER);
            }
            _ => {}
        }
        script.push(Moment {
            at: ".".into(),
            early: 0.0,
            over: 1.1,
            look,
            head: Some([side, up - 1.0 - 1.5 * strength - sinks, tilts * tilt]),
            feel: Some(level(feel)),
            hold: Some(hold),
            blink: (dice.roll() < 0.4).then_some(true),
            ..Moment::default()
        });
    }
    // A script lists its feelings in the order of their times.
    for moment in sneer {
        let time = |moment: &Moment| line.place(&moment.at).map(|(at, _)| at - moment.early);
        let before = |other: &Moment| other.feel.is_some() && time(other) <= time(&moment);
        let after = script.iter().rposition(before).map_or(0, |n| n + 1);
        script.insert(after, moment);
    }
    script
}

/// How far the head moves from here on, if that changes.
fn sways(before: Option<Way>, now: Option<Way>) -> Option<f32> {
    let on_duty = |way| way == Some(Way::Formal);
    (on_duty(before) || on_duty(now)).then_some(if on_duty(now) { ON_DUTY[4] } else { 1.0 })
}

/// The start of the line: the first feeling, and the breath before the voice.
fn opens(line: &Line) -> Option<Moment> {
    let mood = line.moods.first()?;
    let mut feel = shown(mood);
    if feel.is_empty()
        && let Some(next) = line.moods.get(1)
    {
        feel = shown(next);
        feel.values_mut().for_each(|by| *by *= FORESHADOWS);
    }
    let (emotion, strength) = strongest(&mood.feel);
    let manner = manner(emotion);
    let quiet = match mood.way {
        Some(Way::Confides | Way::Hesitates) => 0.85,
        Some(Way::Formal) => ON_DUTY[3],
        _ => 1.0,
    };
    Some(Moment {
        feel: Some(level(feel)),
        lively: Some((1.0 + (manner.lively - 1.0) * (0.5 + strength)) * quiet),
        sways: sways(None, mood.way),
        breath: Some(manner.breath * (0.75 + 0.35 * strength)),
        head: Some([0.0, manner.head[0], manner.head[1]]),
        early: 0.12,
        over: 0.4,
        ..Moment::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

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
        let sways = |way| direct(&told("angry", 0.3, way))[0].sways;
        assert_eq!(sways(Some(Way::Formal)), Some(ON_DUTY[4]));
        assert_eq!(sways(None), None);
        assert_eq!(super::sways(Some(Way::Formal), None), Some(1.0));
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
}
