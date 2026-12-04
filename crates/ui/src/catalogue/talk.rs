//! The game's talk table, as captures name its lines in place of its words.

/// A line of the game's talk table, as a capture file names it in place of
/// its words. `unbraced` says that the words are the line's with what it
/// holds in braces taken out, as the games show it
/// (`fmt_odyssey::tlk::unbraced`). `trimmed` says that the spaces at its
/// start and end are taken out too, as the games show a journal entry or
/// an item's description.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TalkLine {
    pub strref: u32,
    pub unbraced: bool,
    pub trimmed: bool,
}

impl TalkLine {
    /// The words of the line whose own words are `text`, as `self` shows
    /// them.
    fn shown(&self, text: &[u8]) -> Vec<u8> {
        let words = if self.unbraced {
            fmt_odyssey::tlk::unbraced(text)
        } else {
            text.to_vec()
        };
        if self.trimmed {
            words.trim_ascii().to_vec()
        } else {
            words
        }
    }
}

/// The game's talk table, as captures are written and read with it.
pub trait Talk {
    /// The line whose words, as the game shows them, are `words`.
    fn line_of(&self, words: &[u8]) -> Option<TalkLine>;
    /// The words of `line`, as the game shows them.
    fn words_of(&self, line: TalkLine) -> Option<Vec<u8>>;
    /// The code page the words are written in, to read the words that the
    /// view model holds as text, such as a save's area name.
    fn code_page(&self) -> fmt_odyssey::text::CodePage;
    /// Whether a line may start where `words` start. `pieces` looks for a
    /// line's end only where one may start, so a table whose lines all
    /// start the same way spares it the search.
    fn may_start(&self, _words: &[u8]) -> bool {
        true
    }
    /// The line with tokens (`<CUSTOM0>`) that `words` start with, its
    /// tokens filled, as the game fills "Experience Points (XP) Received:
    /// <CUSTOM0>" with an amount: how many of `words` it takes, the line
    /// and what each token is filled with. The longest is found.
    fn filled_at(&self, _words: &[u8]) -> Option<(usize, TalkLine, Vec<Vec<u8>>)> {
        None
    }
    /// The line that starts with a token, as "<FullName> is laying in the
    /// med-bay", whose words after that token `words` start with, its other
    /// tokens filled: how many of `words` it takes, the line and what fills
    /// each token after the first. The longest is found. A line found
    /// without the spaces its words after the token start with is
    /// `trimmed`: its first token was filled with nothing.
    fn led_at(&self, _words: &[u8]) -> Option<(usize, TalkLine, Vec<Vec<u8>>)> {
        None
    }
    /// The words of `line`, its tokens filled with `fillings` in turn, and
    /// the spaces at their ends taken out when the line is `trimmed`.
    fn filled_words(&self, line: TalkLine, fillings: &[Vec<u8>]) -> Option<Vec<u8>> {
        let words = self.words_of(line)?;
        let parts = token_parts(&words);
        (parts.len() == fillings.len() + 1).then(|| {
            let mut filled = parts[0].to_vec();
            for (filling, part) in fillings.iter().zip(&parts[1..]) {
                filled.extend(filling);
                filled.extend(*part);
            }
            if line.trimmed {
                filled.trim_ascii().to_vec()
            } else {
                filled
            }
        })
    }
}

/// `words` cut at their tokens (`<CUSTOM0>`, `<FullName>`): the words
/// before the first token, between each two and after the last.
fn token_parts(words: &[u8]) -> Vec<&[u8]> {
    let mut parts = Vec::new();
    let mut from = 0;
    let mut at = 0;
    while at < words.len() {
        let token = (words[at] == b'<')
            .then(|| {
                let length = words[at + 1..]
                    .iter()
                    .position(|byte| !(byte.is_ascii_alphanumeric() || *byte == b'_'))?;
                (length > 0 && words.get(at + 1 + length) == Some(&b'>')).then_some(length + 2)
            })
            .flatten();
        match token {
            Some(length) => {
                parts.push(&words[from..at]);
                at += length;
                from = at;
            }
            None => at += 1,
        }
    }
    parts.push(&words[from..]);
    parts
}

/// What looking up an install's talk table by words needs, made once from
/// the table (`TalkTable::with` reuses it, so that a program that stages
/// many stories does not make it again for each).
#[derive(Clone)]
pub struct TalkIndex {
    code_page: fmt_odyssey::text::CodePage,
    lines: std::collections::HashMap<Vec<u8>, TalkLine>,
    /// The lines with tokens, by their words before the first token, with
    /// their words after each token.
    filled: std::collections::HashMap<Vec<u8>, Vec<Filled>>,
    /// The lines that start with a token, by the first `LED_KEY` bytes of
    /// their words after it, with and without the spaces at their start,
    /// with their words after each token.
    led: std::collections::HashMap<Vec<u8>, Vec<Filled>>,
}

type Filled = (TalkLine, Vec<Vec<u8>>);

/// How many bytes of a line's words after its leading token find it. A
/// line with fewer is not found.
const LED_KEY: usize = 8;

impl TalkIndex {
    /// `tlk`'s lines by their words. Where two lines have the same words,
    /// the first one is named. A line's own words are found before another
    /// line's words with braces taken out, and those before any line's
    /// words with the spaces at its ends taken out.
    pub fn new(tlk: &fmt_odyssey::tlk::Tlk) -> TalkIndex {
        let entries = (tlk.entries.iter().enumerate())
            .filter_map(|(strref, entry)| Some((u32::try_from(strref).ok()?, entry)))
            .chain(tlk.lent.iter().map(|(strref, entry)| (*strref, entry)));
        let texts: Vec<(u32, &[u8])> = entries
            .filter(|(_, entry)| entry.text.len() >= MIN_WORDS)
            .map(|(strref, entry)| (strref, entry.text.as_slice()))
            .collect();
        // Each way a line may be shown, in the order its words are found.
        let ways = [(false, false), (true, false), (false, true), (true, true)];
        let mut lines = std::collections::HashMap::new();
        for (at, &(unbraced, trimmed)) in ways.iter().enumerate() {
            for &(strref, text) in &texts {
                let line = TalkLine {
                    strref,
                    unbraced,
                    trimmed,
                };
                let shown = line.shown(text);
                let earlier = ways[..at].iter().any(|&(unbraced, trimmed)| {
                    let line = TalkLine {
                        strref,
                        unbraced,
                        trimmed,
                    };
                    line.shown(text) == shown
                });
                if !earlier && shown.len() >= MIN_WORDS {
                    lines.entry(shown).or_insert(line);
                }
            }
        }
        let mut filled: std::collections::HashMap<_, Vec<_>> = std::collections::HashMap::new();
        let mut led: std::collections::HashMap<_, Vec<_>> = std::collections::HashMap::new();
        for &(strref, text) in &texts {
            let mut seen: Vec<Vec<u8>> = Vec::new();
            for (unbraced, trimmed) in ways {
                let line = TalkLine {
                    strref,
                    unbraced,
                    trimmed,
                };
                let words = line.shown(text);
                if seen.contains(&words) {
                    continue;
                }
                seen.push(words.clone());
                let parts = token_parts(&words);
                if parts.len() < 2 {
                    continue;
                }
                let after: Vec<Vec<u8>> = parts[1..].iter().map(|part| part.to_vec()).collect();
                if words_like(parts[0]) {
                    filled
                        .entry(parts[0].to_vec())
                        .or_default()
                        .push((line, after));
                } else if parts[0].is_empty() && words_like(parts[1]) {
                    let spaced = parts[1].get(..LED_KEY);
                    let unspaced = parts[1].trim_ascii_start().get(..LED_KEY);
                    let keys = [spaced, unspaced.filter(|key| Some(*key) != spaced)];
                    for key in keys.into_iter().flatten() {
                        led.entry(key.to_vec())
                            .or_default()
                            .push((line, after.clone()));
                    }
                }
            }
        }
        TalkIndex {
            code_page: fmt_odyssey::text::CodePage::of(tlk),
            lines,
            filled,
            led,
        }
    }
}

/// An install's talk table, with its lines looked up by their words.
pub struct TalkTable<'a> {
    tlk: &'a fmt_odyssey::tlk::Tlk,
    index: std::borrow::Cow<'a, TalkIndex>,
}

impl<'a> TalkTable<'a> {
    pub fn new(tlk: &'a fmt_odyssey::tlk::Tlk) -> TalkTable<'a> {
        TalkTable {
            tlk,
            index: std::borrow::Cow::Owned(TalkIndex::new(tlk)),
        }
    }

    /// `tlk` looked up through `index`, which `TalkIndex::new` made from it.
    pub fn with(tlk: &'a fmt_odyssey::tlk::Tlk, index: &'a TalkIndex) -> TalkTable<'a> {
        TalkTable {
            tlk,
            index: std::borrow::Cow::Borrowed(index),
        }
    }
}

impl Talk for TalkTable<'_> {
    fn line_of(&self, words: &[u8]) -> Option<TalkLine> {
        self.index.lines.get(words).copied()
    }

    fn filled_at(&self, words: &[u8]) -> Option<(usize, TalkLine, Vec<Vec<u8>>)> {
        let mut found: Option<(usize, TalkLine, Vec<Vec<u8>>)> = None;
        for before in MIN_WORDS..=words.len() {
            for (line, after) in self
                .index
                .filled
                .get(&words[..before])
                .into_iter()
                .flatten()
            {
                if let Some((end, fillings)) = fill(words, before, after)
                    && found.as_ref().is_none_or(|(longest, ..)| end > *longest)
                {
                    found = Some((end, *line, fillings));
                }
            }
        }
        found
    }

    fn led_at(&self, words: &[u8]) -> Option<(usize, TalkLine, Vec<Vec<u8>>)> {
        let mut found: Option<(usize, TalkLine, Vec<Vec<u8>>)> = None;
        let candidates = words.get(..LED_KEY).and_then(|key| self.index.led.get(key));
        for (line, after) in candidates.into_iter().flatten() {
            let Some((first, rest)) = after.split_first() else {
                continue;
            };
            let unspaced = first.trim_ascii_start();
            let (first, line) = if words.starts_with(first) {
                (first.as_slice(), *line)
            } else if unspaced.len() < first.len() && words.starts_with(unspaced) {
                (
                    unspaced,
                    TalkLine {
                        trimmed: true,
                        ..*line
                    },
                )
            } else {
                continue;
            };
            if let Some((end, fillings)) = fill(words, first.len(), rest)
                && found.as_ref().is_none_or(|(longest, ..)| end > *longest)
            {
                found = Some((end, line, fillings));
            }
        }
        found
    }

    fn words_of(&self, line: TalkLine) -> Option<Vec<u8>> {
        Some(line.shown(self.tlk.text(line.strref)?))
    }

    fn code_page(&self) -> fmt_odyssey::text::CodePage {
        self.index.code_page
    }
}

/// Where a line's words after each token, `after`, stand in `words` from
/// `at`: the end of the last, and what fills each token. A token is filled
/// up to the first place its next words stand, or, for a token that ends
/// the line, up to the end of the word. A token may be filled with
/// nothing, as with a name the game left empty.
fn fill(words: &[u8], mut at: usize, after: &[Vec<u8>]) -> Option<(usize, Vec<Vec<u8>>)> {
    let mut fillings = Vec::new();
    for next in after {
        let rest = &words[at..];
        let length = if next.is_empty() {
            rest.iter()
                .position(u8::is_ascii_whitespace)
                .unwrap_or(rest.len())
        } else {
            (0..rest.len()).find(|&length| rest[length..].starts_with(next))?
        };
        fillings.push(rest[..length].to_vec());
        at += length + next.len();
    }
    Some((at, fillings))
}

/// Stand-in words for each line (`talk 123`, `talk 123 unbraced trimmed`), for a
/// check that reads captures without an install. It finds the lines of the
/// words it gives back.
pub struct StandInTalk;

impl Talk for StandInTalk {
    fn line_of(&self, words: &[u8]) -> Option<TalkLine> {
        let words = std::str::from_utf8(words).ok()?.strip_prefix("talk ")?;
        let (words, trimmed) = match words.strip_suffix(" trimmed") {
            Some(words) => (words, true),
            None => (words, false),
        };
        let (strref, unbraced) = match words.strip_suffix(" unbraced") {
            Some(strref) => (strref, true),
            None => (words, false),
        };
        Some(TalkLine {
            strref: strref.parse().ok()?,
            unbraced,
            trimmed,
        })
    }

    fn words_of(&self, line: TalkLine) -> Option<Vec<u8>> {
        let unbraced = if line.unbraced { " unbraced" } else { "" };
        let trimmed = if line.trimmed { " trimmed" } else { "" };
        Some(format!("talk {}{unbraced}{trimmed}", line.strref).into_bytes())
    }

    fn filled_words(&self, line: TalkLine, fillings: &[Vec<u8>]) -> Option<Vec<u8>> {
        let mut words = self.words_of(line)?;
        for filling in fillings {
            words.extend(b" with ");
            words.extend(filling);
        }
        Some(words)
    }

    fn code_page(&self) -> fmt_odyssey::text::CodePage {
        fmt_odyssey::text::CodePage::Western
    }

    fn may_start(&self, words: &[u8]) -> bool {
        words.starts_with(b"talk ")
    }
}

/// The fewest bytes a run of words has for a capture to name its line.
/// Shorter runs, such as a slot's key "1", are left as they are.
const MIN_WORDS: usize = 3;

/// The key a capture file names a line of the talk table by.
const TALK_KEY: &str = "$talk";

/// The key of what fills each token of a line (`<CUSTOM0>`), as text.
const FILLED_KEY: &str = "filled";

/// The key of the parts of words joined from lines of the talk table and
/// kjk's own words, such as a line of the conversation log ("Trask: ..."),
/// a reply ("1. ...") or a status summary's row ("... Received: 200").
const PARTS_KEY: &str = "$parts";

/// The view model's field written as it is: the game's settings, kjk's
/// own keys and values.
const PLAIN: &str = "settings";

/// The fields whose text of one word may be the game's: a save's area name
/// and its name, and the lines of the logs. Elsewhere, text of one word is
/// a name of kjk's, such as an item's kind ("Weapon") or a pad's button
/// ("Start"), even when the talk table has a line with those words.
const WORD_FIELDS: [&str; 5] = ["area", "name", "dialog_log", "combat_log", "feedback"];

/// A piece of a run of words: a line of the talk table, or words that are
/// in no line.
#[derive(Debug, Clone, PartialEq)]
enum Piece {
    /// A line, and what fills each of its tokens.
    Line(TalkLine, Vec<Vec<u8>>),
    Words(Vec<u8>),
}

/// `words` as the lines of `talk` it holds and the words between them. A
/// line is found where it stands between the ends of words, longest
/// first from each place, so "hit" is not found inside "white". Among
/// other words, a line of one word is left as words, so that kjk's own
/// "Attack bonus for 6 seconds" keeps its "Attack" and "seconds". A line
/// that starts with a token takes the word just before its other words as
/// what fills that token, or nothing when a space is just before them.
fn pieces(words: &[u8], talk: &dyn Talk) -> Vec<Piece> {
    if let Some(line) = Some(words)
        .filter(|words| words_like(words))
        .and_then(|words| talk.line_of(words))
    {
        return vec![Piece::Line(line, Vec::new())];
    }
    let word = |at: usize| words.get(at).is_some_and(u8::is_ascii_alphanumeric);
    let starts = |at: usize| at == 0 || !word(at - 1);
    let ends = |at: usize| at == words.len() || !word(at);
    let mut pieces = Vec::new();
    let mut between = Vec::new();
    let mut at = 0;
    while at < words.len() {
        // Each line found from here: where it ends, the line, what fills
        // its tokens, and how many bytes before here it takes as well.
        let whole = (starts(at) && talk.may_start(&words[at..]))
            .then(|| {
                ((at + MIN_WORDS..=words.len()).rev())
                    .filter(|&end| ends(end) && words_like(&words[at..end]))
                    .filter(|&end| words[at..end].iter().any(u8::is_ascii_whitespace))
                    .find_map(|end| Some((end, talk.line_of(&words[at..end])?, Vec::new(), 0)))
            })
            .flatten();
        let filled = (starts(at) && talk.may_start(&words[at..]))
            .then(|| talk.filled_at(&words[at..]))
            .flatten()
            .map(|(length, line, fillings)| (at + length, line, fillings, 0));
        let led = talk.led_at(&words[at..]).and_then(|(length, line, rest)| {
            // A trimmed line's first token was filled with nothing, and its
            // spaces taken out, so it starts the words.
            let first = match line.trimmed {
                true if at > 0 => return None,
                true => between.len(),
                false => {
                    (between.iter().rposition(u8::is_ascii_whitespace)).map_or(0, |space| space + 1)
                }
            };
            let mut fillings = vec![between[first..].to_vec()];
            fillings.extend(rest);
            Some((at + length, line, fillings, between.len() - first))
        });
        let found = [whole, filled, led]
            .into_iter()
            .flatten()
            .reduce(|longest, other| if other.0 > longest.0 { other } else { longest });
        match found {
            Some((end, line, fillings, before)) => {
                between.truncate(between.len() - before);
                if !between.is_empty() {
                    pieces.push(Piece::Words(std::mem::take(&mut between)));
                }
                pieces.push(Piece::Line(line, fillings));
                at = end;
            }
            None => {
                between.push(words[at]);
                at += 1;
            }
        }
    }
    if !between.is_empty() {
        pieces.push(Piece::Words(between));
    }
    pieces
}

/// Whether `bytes` may be words of the game's: at least `MIN_WORDS` of them
/// and a letter among them. A pair of numbers, such as a character's
/// health and its most, is not.
fn words_like(bytes: &[u8]) -> bool {
    bytes.len() >= MIN_WORDS && bytes.iter().any(u8::is_ascii_alphabetic)
}

/// The words `value` holds, and whether it holds them as text: a list of
/// numbers from 0 to 255 in the game's code page, or text. Text of one word
/// holds words only in a field of `WORD_FIELDS` (`word_field`). A list of
/// other numbers, or text with a letter outside the code page, holds none.
fn words_in(
    value: &serde_json::Value,
    word_field: bool,
    code_page: fmt_odyssey::text::CodePage,
) -> Option<(Vec<u8>, bool)> {
    use serde_json::Value;
    match value {
        Value::Array(items) => (items.iter())
            .map(|item| item.as_u64().and_then(|byte| u8::try_from(byte).ok()))
            .collect::<Option<Vec<u8>>>()
            .map(|bytes| (bytes, false)),
        Value::String(text) if word_field || text.contains(char::is_whitespace) => (text.chars())
            .map(|ch| code_page.byte(ch))
            .collect::<Option<Vec<u8>>>()
            .map(|bytes| (bytes, true)),
        _ => None,
    }
    .filter(|(bytes, _)| words_like(bytes))
}

/// Each run of words in `value` that holds lines of `talk` written as
/// those lines and the words between them.
pub(super) fn name_lines(value: &mut serde_json::Value, talk: &dyn Talk) {
    named_lines(value, false, talk);
}

/// `name_lines` on `value`, which is in a field of `WORD_FIELDS` when
/// `word_field`.
fn named_lines(value: &mut serde_json::Value, word_field: bool, talk: &dyn Talk) {
    use serde_json::Value;
    if let Some((words, text)) = words_in(value, word_field, talk.code_page()) {
        let pieces = pieces(&words, talk);
        if pieces.iter().any(|piece| matches!(piece, Piece::Line(..))) {
            *value = named(&pieces, text, talk);
            return;
        }
    }
    match value {
        Value::Array(items) => {
            (items.iter_mut()).for_each(|item| named_lines(item, word_field, talk))
        }
        Value::Object(fields) => (fields.iter_mut())
            .filter(|(key, _)| *key != PLAIN)
            .for_each(|(key, field)| named_lines(field, WORD_FIELDS.contains(&key.as_str()), talk)),
        _ => {}
    }
}

/// `pieces` as a capture file names them: one line as `{"$talk": 123}`,
/// several pieces as `{"$parts": [...]}` with the words between lines as
/// text. `text` says that they stand for text rather than for bytes.
fn named(pieces: &[Piece], text: bool, talk: &dyn Talk) -> serde_json::Value {
    let line_named = |line: &TalkLine, fillings: &[Vec<u8>]| {
        let mut named = serde_json::Map::new();
        named.insert(TALK_KEY.into(), line.strref.into());
        if line.unbraced {
            named.insert("unbraced".into(), true.into());
        }
        if line.trimmed {
            named.insert("trimmed".into(), true.into());
        }
        if !fillings.is_empty() {
            let fillings = (fillings.iter())
                .map(|filling| talk.code_page().readable(filling).into())
                .collect();
            named.insert(FILLED_KEY.into(), serde_json::Value::Array(fillings));
        }
        named
    };
    let mut named = match pieces {
        [Piece::Line(line, fillings)] => line_named(line, fillings),
        _ => {
            let parts = (pieces.iter())
                .map(|piece| match piece {
                    Piece::Line(line, fillings) => {
                        serde_json::Value::Object(line_named(line, fillings))
                    }
                    Piece::Words(words) => talk.code_page().readable(words).into(),
                })
                .collect();
            serde_json::Map::from_iter([(PARTS_KEY.to_string(), serde_json::Value::Array(parts))])
        }
    };
    if text {
        named.insert("text".into(), true.into());
    }
    serde_json::Value::Object(named)
}

/// The words of a line `named` names, read from `talk`.
fn line_words(
    named: &serde_json::Map<String, serde_json::Value>,
    talk: &dyn Talk,
) -> Result<Vec<u8>, String> {
    use serde_json::Value;
    let strref = named
        .get(TALK_KEY)
        .and_then(Value::as_u64)
        .ok_or(format!("{named:?}: not a line"))?;
    let line = TalkLine {
        strref: u32::try_from(strref).map_err(|_| format!("{strref}: not a line"))?,
        unbraced: named
            .get("unbraced")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        trimmed: named
            .get("trimmed")
            .and_then(Value::as_bool)
            .unwrap_or(false),
    };
    let missing =
        || format!("line {strref} is not in this install's talk table, or has other tokens");
    match named.get(FILLED_KEY) {
        None => talk.words_of(line).ok_or_else(missing),
        Some(fillings) => {
            let fillings = (fillings.as_array().into_iter().flatten())
                .map(|filling| bytes_of(filling, talk))
                .collect::<Result<Vec<_>, _>>()?;
            talk.filled_words(line, &fillings).ok_or_else(missing)
        }
    }
}

/// The words of `text`, written as text in the game's code page.
fn bytes_of(text: &serde_json::Value, talk: &dyn Talk) -> Result<Vec<u8>, String> {
    let text = text.as_str().ok_or(format!("{text}: not text"))?;
    (text.chars())
        .map(|ch| talk.code_page().byte(ch))
        .collect::<Option<Vec<u8>>>()
        .ok_or(format!("{text:?} is not in the game's code page"))
}

/// Each line of the talk table `value` names, alone or among parts,
/// swapped back for its words.
pub(super) fn words_for_lines(
    value: &mut serde_json::Value,
    talk: &dyn Talk,
) -> Result<(), String> {
    use serde_json::Value;
    match value {
        Value::Object(fields)
            if fields.contains_key(TALK_KEY) || fields.contains_key(PARTS_KEY) =>
        {
            let words = match fields.get(PARTS_KEY) {
                None => line_words(fields, talk)?,
                Some(parts) => {
                    let parts = parts
                        .as_array()
                        .ok_or(format!("{PARTS_KEY} is not a list"))?;
                    let mut words = Vec::new();
                    for part in parts {
                        match part {
                            Value::Object(line) => words.extend(line_words(line, talk)?),
                            Value::String(_) => words.extend(bytes_of(part, talk)?),
                            _ => return Err(format!("{part}: not a line or words")),
                        }
                    }
                    words
                }
            };
            *value = if fields.get("text").and_then(Value::as_bool).unwrap_or(false) {
                Value::String(talk.code_page().readable(&words))
            } else {
                Value::Array(words.into_iter().map(Value::from).collect())
            };
            Ok(())
        }
        Value::Object(fields) => fields
            .values_mut()
            .try_for_each(|field| words_for_lines(field, talk)),
        Value::Array(items) => items
            .iter_mut()
            .try_for_each(|item| words_for_lines(item, talk)),
        _ => Ok(()),
    }
}

/// Where the text of a capture file, `text`, holds words of `talk`'s
/// lines rather than naming those lines, each as the field's path and its
/// words. A capture holds none: this is the check that it does, against
/// the talk table of each game installed.
pub fn game_words(text: &str, talk: &dyn Talk) -> Result<Vec<String>, String> {
    fn walk(
        value: &serde_json::Value,
        (path, word_field): (&str, bool),
        talk: &dyn Talk,
        found: &mut Vec<String>,
    ) {
        use serde_json::Value;
        let check = |value: &Value, path: &str| {
            if let Some((words, _)) = words_in(value, word_field, talk.code_page())
                && (pieces(&words, talk).iter()).any(|piece| matches!(piece, Piece::Line(..)))
            {
                Some(format!("{path}: {:?}", talk.code_page().readable(&words)))
            } else {
                None
            }
        };
        match value {
            Value::Object(fields) if fields.contains_key(TALK_KEY) => {
                let fillings = fields.get(FILLED_KEY).and_then(Value::as_array);
                for (at, filling) in fillings.into_iter().flatten().enumerate() {
                    found.extend(check(filling, &format!("{path}.{FILLED_KEY}[{at}]")));
                }
            }
            Value::Object(fields) if fields.contains_key(PARTS_KEY) => {
                for (at, part) in (fields[PARTS_KEY].as_array().into_iter().flatten()).enumerate() {
                    let path = format!("{path}.{PARTS_KEY}[{at}]");
                    match part {
                        Value::String(_) => {
                            found.extend(check(part, &path));
                        }
                        _ => walk(part, (&path, word_field), talk, found),
                    }
                }
            }
            Value::Object(fields) => {
                for (key, field) in fields.iter().filter(|(key, _)| *key != PLAIN) {
                    let word_field = WORD_FIELDS.contains(&key.as_str());
                    walk(field, (&format!("{path}.{key}"), word_field), talk, found);
                }
            }
            Value::Array(items) => {
                if let Some(words) = check(value, path) {
                    found.push(words);
                } else {
                    for (at, item) in items.iter().enumerate() {
                        walk(item, (&format!("{path}[{at}]"), word_field), talk, found);
                    }
                }
            }
            Value::String(_) => {
                found.extend(check(value, path));
            }
            _ => {}
        }
    }
    let value: serde_json::Value = serde_json::from_str(text).map_err(|error| error.to_string())?;
    let mut found = Vec::new();
    walk(&value, ("", false), talk, &mut found);
    Ok(found)
}
