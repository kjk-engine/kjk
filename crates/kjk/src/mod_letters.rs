//! The letters in a mod's texts. The games keep a text as single bytes, and
//! their fonts have one picture for each byte. `kjk mod check` finds a letter
//! that the game cannot show.

use std::cell::OnceCell;

use fmt_odyssey::text::CodePage;
use fmt_odyssey::written_bytes;
use mod_assets::Failure;
use record::{FieldValue, unwritable};
use vfs::Discovery;

use crate::mod_checks::{Checked, lines_of, value_of};
use crate::mod_names::values;

/// Runs `see` for every text in `value`.
fn each_text<'a>(value: &'a FieldValue, see: &mut dyn FnMut(&'a str)) {
    match value {
        FieldValue::Str(text) => see(text),
        FieldValue::Table(fields) => fields.values().for_each(|value| each_text(value, see)),
        FieldValue::Array(values) => values.iter().for_each(|value| each_text(value, see)),
        _ => {}
    }
}

/// A line of a TOML file without the comment at its end.
fn without_comment(line: &str) -> &str {
    let mut quote = None;
    let mut escaped = false;
    for (at, letter) in line.char_indices() {
        match (quote, letter) {
            _ if escaped => escaped = false,
            (Some('"'), '\\') => escaped = true,
            (Some(open), _) if open == letter => quote = None,
            (None, '"' | '\'') => quote = Some(letter),
            (None, '#') => return &line[..at],
            _ => {}
        }
    }
    line
}

/// The code page of the player's game, or `None` without the game.
fn installed_page(checked: &Checked, discovery: &Discovery) -> Option<CodePage> {
    let install = kjk_game::installs::open(discovery, checked.manifest.game).ok()?;
    let talk = install.base().ok()?.talk.get()?;
    Some(CodePage::of(&talk))
}

/// The first letter of `text` that the game cannot show, and why. `byte` is the
/// byte of a letter in the mod, in a game with the given code page. `page` is
/// asked for only when the text has such a letter or a letter of one language.
fn hidden<'a>(
    text: &'a str,
    page: &dyn Fn() -> Option<CodePage>,
    byte: fn(CodePage, char) -> Option<u8>,
    otherwise: &str,
) -> Option<(&'a str, String)> {
    let nowhere = |letter: char| unwritable(letter.encode_utf8(&mut [0; 4])).is_some();
    let shown = |letter: char, page: CodePage| {
        byte(page, letter).is_some_and(|byte| page.char(byte) == letter)
    };
    let letter = text.chars().find(|&letter| {
        !letter.is_ascii() && (nowhere(letter) || page().is_some_and(|page| !shown(letter, page)))
    })?;
    let why = match nowhere(letter) {
        true => {
            "the game has no picture of it and shows a question mark. Use other words or another sign. The games have the letters of Western Europe and of Russian, dashes, curly quotes and the ellipsis"
        }
        false => otherwise,
    };
    let word = text.split_whitespace().find(|word| word.contains(letter));
    let why = format!("the text has the letter {letter:?}, but {why}");
    Some((word.unwrap_or(text), why))
}

/// The first letter of each text in the mod's records and text files that the
/// game cannot show. The game is opened only for a text with such a letter.
pub fn letters_checked(checked: &Checked, discovery: &Discovery) -> Vec<Failure> {
    let installed = OnceCell::new();
    let page = || *installed.get_or_init(|| installed_page(checked, discovery));
    let mut found: Vec<Failure> = Vec::new();
    for (_, patch) in checked.patches {
        let mut texts = Vec::new();
        for value in patch.fields.values().flat_map(values) {
            each_text(value, &mut |text| texts.push(text));
        }
        let file = checked.own_path(&patch.source_file);
        let written = |_, letter: char| written_bytes(letter.encode_utf8(&mut [0; 4])).pop();
        let otherwise = "the game on this computer shows another letter in its place, because the game has another language";
        for text in texts {
            let Some((word, why)) = hidden(text, &page, written, otherwise) else {
                continue;
            };
            let line = checked.line(file, &patch.record.to_string(), &|line| {
                without_comment(line).contains(word)
            });
            let file = file.to_string();
            found.push(Failure { file, line, why });
        }
    }
    let source = record::ModSource::Dir(checked.dir.to_path_buf());
    let files = source.texts("text", ".toml", false);
    for (file, text) in files.into_iter().flatten() {
        let lines = record::parse_text_toml(&text, &file, &checked.manifest.id);
        for line in lines.into_iter().flatten() {
            let otherwise = "the game on this computer does not start with this mod, because the game has another language without that letter";
            let Some((_, why)) = hidden(&line.text, &page, CodePage::byte, otherwise) else {
                continue;
            };
            let mut numbered = lines_of(&text);
            let named = numbered.find(|(_, own)| value_of(own, &line.key).is_some());
            found.push(Failure {
                file: file.clone(),
                line: named.map(|(line, _)| line),
                why,
            });
        }
    }
    found.dedup();
    found
}
