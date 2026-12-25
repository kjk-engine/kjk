//! A list of clips to turn into KOTOR clips, one on each line, with tabs
//! between the columns: the new name, the file, the clip in the file (or
//! `-`), what kind of move it is, what the hands hold, words such as
//! `in_place`, `loop`, `gait`, `air` or `1.5-3.2` (the part to use, in
//! seconds), and a file with the skeleton at rest for a clip without a body.

/// One line of the list.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Entry {
    pub name: String,
    pub file: String,
    pub clip: Option<String>,
    /// As the audit names its groups (`run`, `saber`).
    pub group: String,
    pub held: String,
    pub words: Vec<String>,
    /// The file that has the skeleton at rest.
    pub rest: Option<String>,
}

impl Entry {
    pub fn has(&self, word: &str) -> bool {
        self.words.iter().any(|w| w == word)
    }

    /// The part of the clip that is used, in seconds.
    pub fn part(&self) -> Option<(f32, f32)> {
        self.words.iter().find_map(|w| {
            let (from, to) = w.split_once('-')?;
            Some((from.parse().ok()?, to.parse().ok()?))
        })
    }
}

pub fn read(text: &str) -> Result<Vec<Entry>, String> {
    (text.lines().enumerate())
        .filter(|(_, line)| !line.trim().is_empty() && !line.starts_with('#'))
        .map(|(i, line)| {
            let mut columns = line.split('\t').map(str::trim);
            let (Some(name), Some(file)) = (columns.next(), columns.next()) else {
                return Err(format!(
                    "line {}: a name and a file, with a tab between them",
                    i + 1
                ));
            };
            let mut next = || {
                columns
                    .next()
                    .filter(|c| !c.is_empty() && *c != "-")
                    .map(str::to_string)
            };
            Ok(Entry {
                name: name.into(),
                file: file.into(),
                clip: next(),
                group: next().unwrap_or_else(|| "other".into()),
                held: next().unwrap_or_else(|| "nothing".into()),
                words: next()
                    .unwrap_or_default()
                    .split_whitespace()
                    .map(str::to_string)
                    .collect(),
                rest: next(),
            })
        })
        .collect()
}
