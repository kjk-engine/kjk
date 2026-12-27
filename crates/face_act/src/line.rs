//! A spoken line with everything that its performance is made from: the
//! sounds and words with their times, how loud and how high the voice is, and
//! what the actor does at which word. Each line has one small file.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::laugh::Heard;
use crate::lips::PAUSE;
use crate::take::sample;

/// One thing that the actor does, from a word on.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Moment {
    /// The word it belongs to, as it is written. `truth#2` is the second
    /// `truth` of the line. An empty word is the start of the line, and `.`
    /// is its end. `@2.5` is 2.5 seconds after the start, for a sigh or a
    /// laugh that is no word.
    #[serde(default)]
    pub at: String,
    /// How long (seconds) before the word begins it happens. A face moves a
    /// little before the voice.
    #[serde(default = "early")]
    pub early: f32,
    /// How long (seconds) the change takes.
    #[serde(default = "change")]
    pub over: f32,
    /// The feelings from here on and how strong each is, from 0 to 1. They
    /// replace those before.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub feel: Option<BTreeMap<String, f32>>,
    /// Single controls from here on. They replace those before.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hold: Option<BTreeMap<String, f32>>,
    /// Where the eyes look: `you`, `down`, `away`, `aside`, `up`, or two
    /// numbers, the degrees to the left and up.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub look: Option<Gaze>,
    /// How the head is held: degrees to the left, up, and tilted left.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub head: Option<[f32; 3]>,
    /// How much the head and the brows stress the word: 1 is an ordinary
    /// stress, and 0 takes away the one that the voice would give it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stress: Option<f32>,
    /// How large the mouth moves from here on. 1 is ordinary speech.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speak: Option<f32>,
    /// How lively the head follows the voice from here on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lively: Option<f32>,
    /// How far the head moves on its own and with the voice from here on. 1 is
    /// ordinary. Someone on duty holds it rather still.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sways: Option<f32>,
    /// Blinks here (true), or does not blink near here (false).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blink: Option<bool>,
    /// Takes a breath that ends here, as deep as this number.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub breath: Option<f32>,
    /// How far the lips stay apart in the pauses from here on, as a share of
    /// the distance between the pupils. Someone who cries or pants does not
    /// close the mouth (0.1 to 0.25).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parts: Option<f32>,
    /// Shakes (below 0: nods) the head from here on, this many degrees.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shake: Option<f32>,
}

/// How the character means what they say, as far as it changes where they look
/// and how they hold themselves.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Way {
    /// Tells of something that they see before them again.
    Recalls,
    /// Searches for words, or is not sure.
    Hesitates,
    /// Tells someone what to do.
    Orders,
    Threatens,
    /// Speaks quietly of something that not everyone may hear.
    Confides,
    /// Does not mean it, or makes fun of someone.
    Mocks,
    /// Is on duty and keeps a serious face, as a guard or an officer does.
    Formal,
}

/// A note about how a part of the line is meant. `direct::direct` makes the
/// script from these where nobody has written one.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Mood {
    /// The number of the word with which it begins. The first is 0.
    #[serde(default)]
    pub at: usize,
    /// The feelings and how strong each is. None at all is a calm face.
    #[serde(default)]
    pub feel: BTreeMap<String, f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub way: Option<Way>,
}

fn early() -> f32 {
    0.12
}

fn change() -> f32 {
    0.4
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Gaze {
    Named(String),
    Degrees([f32; 2]),
}

impl Gaze {
    /// Degrees to the left and up.
    pub fn degrees(&self) -> [f32; 2] {
        match self {
            Gaze::Degrees(degrees) => *degrees,
            Gaze::Named(name) => match name.as_str() {
                "down" => [-3.0, -16.0],
                "away" => [-17.0, -7.0],
                "aside" => [15.0, 1.0],
                "up" => [7.0, 11.0],
                _ => [0.0, 0.0],
            },
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Line {
    /// The text, for the reader.
    #[serde(default)]
    pub text: String,
    /// How long (seconds) the recording is.
    pub length: f32,
    /// Each sound with the moment it begins, in the ARPAbet's names. It lasts
    /// until the next one. `SIL` is a pause.
    pub sounds: Vec<(String, f32)>,
    /// Each word with its beginning and end.
    #[serde(default)]
    pub words: Vec<(String, f32, f32)>,
    /// How many values `loudness` and `pitch` have a second.
    #[serde(default)]
    pub rate: f32,
    /// How loud the voice is, in decibels against its loud syllables.
    #[serde(default)]
    pub loudness: Vec<f32>,
    /// How high it is, in semitones against its middle. Between the voiced
    /// sounds the curve goes on from one to the next.
    #[serde(default)]
    pub pitch: Vec<f32>,
    /// How long (seconds) before the recording the performance begins. The
    /// face takes a breath and shows the feeling before the voice.
    #[serde(default = "lead")]
    pub lead: f32,
    /// How much further the mouth opens than in an ordinary voice. It is heard
    /// in the recording: a voice that is used with more force has stronger
    /// high tones in its vowels. A script that names feelings decides instead.
    #[serde(default = "ordinary")]
    pub effort: f32,
    #[serde(default)]
    pub acting: Vec<Moment>,
    /// How the parts of the line are meant, in order. They only count where
    /// `acting` is empty.
    #[serde(default)]
    pub moods: Vec<Mood>,
    /// Where the character laughs in the recording. The face laughs there, and
    /// it does not speak the "ha ha" of the text.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub laughs: Vec<Heard>,
}

fn ordinary() -> f32 {
    1.0
}

fn lead() -> f32 {
    0.6
}

impl Line {
    pub fn parse(text: &str) -> Result<Line, String> {
        let line: Line = serde_json::from_str(text).map_err(|error| error.to_string())?;
        if !(line.length.is_finite() && line.length > 0.0 && line.length < 600.0) {
            return Err("the line has no length".into());
        }
        if line.sounds.windows(2).any(|pair| pair[1].1 < pair[0].1) {
            return Err("the sounds are not in order".into());
        }
        if (line.laughs.iter()).any(|laugh| {
            let fits = laugh.from < laugh.to && laugh.to <= line.length + 0.1;
            !(fits && laugh.from >= 0.0 && laugh.by.is_finite())
        }) {
            return Err("a laugh lies outside of the line".into());
        }
        Ok(line)
    }

    /// The same line with a pause in place of every sound that is a laugh.
    pub fn without_laughs(&self) -> Line {
        let mut sounds: Vec<(String, f32)> = Vec::new();
        for (name, start, end) in self.spans() {
            let name = if self.laughs_at(0.5 * (start + end)) {
                PAUSE
            } else {
                name
            };
            if name != PAUSE || sounds.last().is_none_or(|last| last.0 != PAUSE) {
                sounds.push((name.to_string(), start));
            }
        }
        Line {
            sounds,
            ..self.clone()
        }
    }

    /// Whether the character laughs at that moment.
    pub fn laughs_at(&self, seconds: f32) -> bool {
        (self.laughs.iter()).any(|laugh| laugh.from <= seconds && seconds <= laugh.to)
    }

    /// Each sound with its beginning and end.
    pub fn spans(&self) -> impl Iterator<Item = (&str, f32, f32)> {
        self.sounds.iter().enumerate().map(|(at, (name, start))| {
            let end = self.sounds.get(at + 1).map_or(self.length, |next| next.1);
            (name.as_str(), *start, end.max(*start + 0.005))
        })
    }

    /// Decibels against the loud syllables. 0 for a line that has none.
    pub fn loudness_at(&self, seconds: f32) -> f32 {
        if self.loudness.is_empty() {
            return 0.0;
        }
        sample(&self.loudness, seconds * self.rate)
    }

    pub fn pitch_at(&self, seconds: f32) -> f32 {
        sample(&self.pitch, seconds * self.rate)
    }

    /// When the word that `moment` belongs to begins and ends. None when the
    /// line has no such word.
    pub fn place(&self, at: &str) -> Option<(f32, f32)> {
        if at.is_empty() {
            return Some((0.0, 0.0));
        }
        if at == "." {
            return Some((self.length, self.length));
        }
        if let Some(seconds) = at.strip_prefix('@') {
            let seconds = seconds.parse::<f32>().ok()?;
            return seconds.is_finite().then_some((seconds, seconds));
        }
        let (name, number) = match at.split_once('#') {
            Some((name, number)) => (name, number.parse::<usize>().ok()?),
            None => (at, 1),
        };
        (self.words.iter())
            .filter(|(word, ..)| word.eq_ignore_ascii_case(name))
            .nth(number.checked_sub(1)?)
            .map(|(_, start, end)| (*start, *end))
    }
}
