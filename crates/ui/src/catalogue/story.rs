//! The story files: a module's status, notes and stories.

use toml_edit::{DocumentMut, Item};

use super::{GAMES, Input, Step, game, why};

/// Where a screen stands in the audit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    NotStarted,
    NeedsWork,
    Audited,
}

impl Status {
    pub const ALL: [Status; 3] = [Status::NotStarted, Status::NeedsWork, Status::Audited];

    /// As a story file writes it.
    pub fn name(self) -> &'static str {
        match self {
            Status::NotStarted => "not started",
            Status::NeedsWork => "needs work",
            Status::Audited => "audited",
        }
    }
}

impl std::fmt::Display for Status {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.name())
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Story {
    pub name: String,
    /// The screen as `screens::open` names it.
    pub screen: String,
    pub steps: Vec<Step>,
    /// The games it is drawn on, `GAMES` unless the file names some.
    pub games: Vec<vfs::Game>,
    /// Why a session did not start, for the message screen.
    pub error: Option<String>,
    /// The captures of play it starts from with the mouse (`Capture`), by
    /// game and by name in `data/ui/captures`. A story is one situation,
    /// such as a hostile target held, and each game has its own capture of
    /// it. Without captures, the story starts from stand-ins.
    pub capture: std::collections::BTreeMap<vfs::Game, String>,
    /// The captures it starts from with a controller: the same moments
    /// captured while a pad played. The game fills the action bar and the
    /// key hints for the input in use, so each input needs its own capture.
    pub pad_capture: std::collections::BTreeMap<vfs::Game, String>,
}

impl Story {
    /// The capture it starts from on `game` with `input`, by name, and
    /// whether it is drawn so at all. A story without captures starts from
    /// stand-ins everywhere. A story with captures is drawn only where it
    /// has one.
    pub fn capture_for(&self, game: vfs::Game, input: Input) -> Option<Option<&str>> {
        if self.capture.is_empty() && self.pad_capture.is_empty() {
            return Some(None);
        }
        let captures = match input {
            Input::Mouse => &self.capture,
            Input::Pad => &self.pad_capture,
        };
        captures.get(&game).map(|name| Some(name.as_str()))
    }
}

/// A module's story file.
#[derive(Debug, Clone, PartialEq)]
pub struct Stories {
    pub module: String,
    pub status: Status,
    pub notes: String,
    pub stories: Vec<Story>,
}

pub fn parse(module: &str, text: &str) -> Result<Stories, String> {
    let why = |what: &str| format!("{module}: {what}");
    let document: DocumentMut = text.parse().map_err(|error| why(&format!("{error}")))?;
    let words = |item: Option<&Item>, field: &str| -> Result<Option<String>, String> {
        match item {
            None => Ok(None),
            Some(item) => (item.as_str().map(|text| Some(text.to_string())))
                .ok_or(why(&format!("{field} is not text"))),
        }
    };
    let list = |item: Option<&Item>, field: &str| -> Result<Option<Vec<String>>, String> {
        let Some(item) = item else {
            return Ok(None);
        };
        let array = item
            .as_array()
            .ok_or(why(&format!("{field} is not a list")))?;
        (array.iter())
            .map(|value| {
                (value.as_str().map(str::to_string)).ok_or(why(&format!("{field} holds no text")))
            })
            .collect::<Result<Vec<String>, String>>()
            .map(Some)
    };
    let by_game = |item: Option<&Item>,
                   field: &str|
     -> Result<std::collections::BTreeMap<vfs::Game, String>, String> {
        let Some(item) = item else {
            return Ok(Default::default());
        };
        let table = item.as_table_like().ok_or(why(&format!(
            "{field} is not a table of games, as {{ k1 = \"…\", tsl = \"…\" }}"
        )))?;
        table
            .iter()
            .map(|(key, name)| {
                let game = game(key).map_err(|error| why(&format!("{field}.{error}")))?;
                let name = name
                    .as_str()
                    .ok_or(why(&format!("{field}.{key} is not text")))?;
                Ok((game, name.to_string()))
            })
            .collect()
    };
    let status = words(document.get("status"), "status")?.ok_or(why("no status"))?;
    let status = (Status::ALL.into_iter())
        .find(|known| known.name() == status)
        .ok_or_else(|| {
            let names: Vec<&str> = Status::ALL.iter().map(|known| known.name()).collect();
            why(&format!("status {status:?} is not one of {names:?}"))
        })?;
    let notes = words(document.get("notes"), "notes")?.unwrap_or_else(String::new);
    let mut stories = Vec::new();
    if let Some(tables) = document.get("story") {
        let tables = tables
            .as_array_of_tables()
            .ok_or(why("story is not [[story]]"))?;
        for table in tables {
            let name = words(table.get("name"), "name")?.ok_or(why("a story has no name"))?;
            let screen =
                words(table.get("screen"), "screen")?.ok_or(why(&format!("{name}: no screen")))?;
            let games = match list(table.get("games"), "games")? {
                None => GAMES.to_vec(),
                Some(keys) => (keys.iter())
                    .map(|key| game(key).map_err(|error| why(&format!("{name}: game {error}"))))
                    .collect::<Result<_, _>>()?,
            };
            if stories.iter().any(|story: &Story| story.name == name) {
                return Err(why(&format!("two stories named {name}")));
            }
            if let Some(same) = stories
                .iter()
                .find(|story: &&Story| slug(&story.name) == slug(&name))
            {
                return Err(why(&format!(
                    "the stories {:?} and {name:?} have the same slug {:?}, so `--story` and the list could not tell them apart",
                    same.name,
                    slug(&name)
                )));
            }
            let steps = (list(table.get("steps"), "steps")?
                .unwrap_or_else(Vec::new)
                .iter())
            .map(|step| {
                step.parse()
                    .map_err(|error| why(&format!("{name}: {error}")))
            })
            .collect::<Result<_, _>>()?;
            stories.push(Story {
                steps,
                error: words(table.get("error"), "error")?,
                capture: by_game(table.get("capture"), "capture")?,
                pad_capture: by_game(table.get("pad_capture"), "pad_capture")?,
                name,
                screen,
                games,
            });
        }
    }
    Ok(Stories {
        module: module.to_string(),
        status,
        notes,
        stories,
    })
}

/// Every story file in `folder`, by module name.
pub fn read_all(folder: &std::path::Path) -> Result<Vec<Stories>, String> {
    let mut files: Vec<_> = std::fs::read_dir(folder)
        .map_err(|error| why(folder, error))?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.extension()
                .is_some_and(|extension| extension == "toml")
        })
        .collect();
    files.sort();
    (files.iter())
        .map(|path| {
            let module = path
                .file_stem()
                .map(|stem| stem.to_string_lossy().into_owned());
            let text = std::fs::read_to_string(path).map_err(|error| why(path, error))?;
            parse(&module.unwrap_or_else(String::new), &text)
        })
        .collect()
}

/// A story's name as a file name: lower case, a dash for each run of
/// anything but letters and digits.
pub fn slug(name: &str) -> String {
    let mut out = String::new();
    for ch in name.to_lowercase().chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch);
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    out.trim_matches('-').to_string()
}
