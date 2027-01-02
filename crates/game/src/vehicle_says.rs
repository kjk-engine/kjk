//! What the display tells somebody in a vehicle, or on foot at one, for some seconds: why the host
//! refused something, and what was in an object in space that the ship used.
//!
//! The same words are in the list of messages, but a pilot does not have that list open.

/// How long the words stay, in seconds.
const SHOWN_S: f32 = 6.0;
/// How long after the use key an answer of the host is still about the vehicle that a character
/// on foot wanted to enter, in seconds.
const ANSWER_S: f32 = 2.0;
/// How many messages are there at the same time.
const MOST: usize = 3;

/// The messages of the display.
#[derive(Debug, Default)]
pub struct VehicleSays {
    /// Each with how many seconds it stays. The newest one is the last one.
    lines: Vec<(String, f32)>,
    /// For how many seconds an answer is still about a vehicle that the player wants to enter.
    waits_s: f32,
    /// How many messages the host has sent so far.
    heard: usize,
}

impl VehicleSays {
    /// Shows `words` for some seconds. Words that are there already stay longer.
    pub fn say(&mut self, words: String) {
        self.lines.retain(|(own, _)| *own != words);
        self.lines.push((words, SHOWN_S));
        let old = self.lines.len().saturating_sub(MOST);
        self.lines.drain(..old);
    }

    /// The player on foot wants to enter a vehicle, so the next answer of the host is shown.
    pub fn asks(&mut self) {
        self.waits_s = ANSWER_S;
    }

    /// The host `told` this. The player reads it in a vehicle, and on foot after [`Self::asks`].
    pub(crate) fn hear(&mut self, told: &[String], sits: bool) {
        // Words in brackets are for the makers of mods, such as "[a script has a mistake]".
        let told = told
            .iter()
            .map(|words| words.trim())
            .filter(|words| !words.is_empty() && !words.starts_with('['));
        for words in told {
            self.heard += 1;
            if sits || self.waits_s > 0.0 {
                self.say(words.to_string());
            }
        }
    }

    /// The host sent `words` to somebody in a vehicle, for the checks of the display.
    #[cfg(feature = "probes")]
    pub fn tell(&mut self, words: &str) {
        self.hear(&[words.to_string()], true);
    }

    /// `seconds` go by.
    pub(crate) fn pass(&mut self, seconds: f32) {
        self.waits_s = (self.waits_s - seconds).max(0.0);
        for (_, left) in &mut self.lines {
            *left -= seconds;
        }
        self.lines.retain(|(_, left)| *left > 0.0);
    }

    /// How many messages the host has sent so far.
    pub fn heard(&self) -> usize {
        self.heard
    }

    /// The words that are there now, each message on its own line.
    pub fn words(&self) -> Option<String> {
        let lines: Vec<&str> = self.lines.iter().map(|(words, _)| words.as_str()).collect();
        (!lines.is_empty()).then(|| lines.join("\n"))
    }
}
