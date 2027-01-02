//! kjk Studio's headless core, with no Bevy and no egui: editing helpers
//! for KOTOR areas, templates, dialogues, journals, items, scripts, logic
//! blocks, skill checks, navigation edits, and level data.
//!
//! Imported from PR #767's `crates/level_edit` (`c85128f65`) without the
//! removed mod system or global state, and built over `level_data` and
//! `engine_api = "0.4"` mod folders.

pub mod agent_link;
pub mod area;
pub mod bake_print;
pub mod bake_serve;
pub mod blocks;
pub mod bus;
pub mod checks;
pub mod clip;
pub mod dialog;
pub mod editor;
pub mod export;
pub mod fields;
pub mod git;
pub mod import;
pub mod item_props;
pub mod items;
pub mod journal;
pub mod keep;
pub mod launch;
pub mod levels;
pub mod links;
pub mod look;
pub mod mod_files;
pub mod nav;
pub mod places;
pub mod project;
pub mod records;
pub mod recover;
pub mod scripts;
pub mod settings;
pub mod table;
pub mod template;
pub mod toml_merge;
pub mod tools;

use std::path::PathBuf;

pub use area::{
    AreaFile, BoxRole, CollisionBox, Effect, Entry, EntryKind, EntryRef, Fixture, KindsFile, Lamp,
    Light, LightKind, LinkKind, NavLink, Panel, Prop, Shine, Source, Sun,
};
pub use bus::{Command, CommandBus, CommandOutcome, CommandSource};
pub use editor::{Edit, Editor, Target};
pub use git::{Entry as GitEntry, Kind};
pub use look::Look;
pub use project::{Level, OtherArea, Problem, Project, Stock, TestPlayMode};
pub use record::shown::{Shown, Thing};
pub use template::{Change, Template};

/// The default folder that holds Studio projects, as `var` (the
/// environment) gives it: `studio/projects` in kjk's own folder
/// (`store::kjk_folder`), unless `KJK_STUDIO_PROJECTS` overrides it.
pub fn projects_folder(var: impl Fn(&str) -> Option<String>) -> Option<PathBuf> {
    var("KJK_STUDIO_PROJECTS")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .or_else(|| store::kjk_folder(&var).map(|folder| folder.join("studio").join("projects")))
}

/// The Studio machine-local data folder (`studio` under kjk's folder) for
/// recovery copies, temporary test-play profiles, test-play saves, agent
/// link folders, key bindings and thumbnails.
pub fn studio_folder(var: impl Fn(&str) -> Option<String>) -> Option<PathBuf> {
    store::kjk_folder(&var).map(|folder| folder.join("studio"))
}

/// Windows reserved device stems that cannot name a file on Windows.
pub fn is_windows_reserved(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or(name);
    matches!(
        stem.to_ascii_lowercase().as_str(),
        "con"
            | "prn"
            | "aux"
            | "nul"
            | "com1"
            | "com2"
            | "com3"
            | "com4"
            | "com5"
            | "com6"
            | "com7"
            | "com8"
            | "com9"
            | "lpt1"
            | "lpt2"
            | "lpt3"
            | "lpt4"
            | "lpt5"
            | "lpt6"
            | "lpt7"
            | "lpt8"
            | "lpt9"
    )
}

/// Whether `name` can name a project: 1 to 64 characters, each a letter, a
/// digit, `-` or `_`, and not a Windows reserved device name.
pub fn valid_name(name: &str) -> bool {
    (1..=64).contains(&name.len())
        && !is_windows_reserved(name)
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// What is wrong with `name` as the name of a level or an area that a
/// project or a mod keeps files of, if anything is. Such a name is 1 to 32
/// characters, each a lowercase letter, a digit, `_` or `-`, and not a
/// Windows reserved device name.
pub fn file_name_problem(name: &str) -> Option<String> {
    let fits = (1..=32).contains(&name.len())
        && !is_windows_reserved(name)
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-');
    (!fits).then(|| {
        format!(
            "Invalid file name {name:?}: use 1–32 lowercase letters, digits, hyphens, or \
                 underscores."
        )
    })
}

/// Whether `name` can be the name of a game's resource: 1 to 16
/// characters, each a letter, a digit, `_`, `-`, `+` or `!`, and not a
/// Windows reserved device name.
pub fn resource_name(name: &str) -> bool {
    (1..=16).contains(&name.len())
        && !is_windows_reserved(name)
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '+' | '!'))
}

/// Whether `name` with an ending is one file of a folder: it is not empty,
/// not a Windows reserved device name, and holds no separator, no drive's
/// colon and no control character.
pub fn one_file(name: &str) -> bool {
    !name.is_empty()
        && !is_windows_reserved(name)
        && name != "."
        && name != ".."
        && !name
            .chars()
            .any(|c| matches!(c, '/' | '\\' | ':') || c.is_control())
}

// The path check moved into `agent_guard` (plan section 11.4).
pub use agent_guard::inside;

/// A text a person typed, as the bytes a game file keeps it in
/// (Windows-1252).
pub fn game_bytes(text: &str) -> Vec<u8> {
    text.chars()
        .map(|character| (fmt_odyssey::CodePage::Western.byte(character)).unwrap_or(b'?'))
        .collect()
}

/// A game file's text (`game_bytes`) as the letters it stands for, to show
/// and to edit.
pub fn game_text(bytes: &[u8]) -> String {
    fmt_odyssey::CodePage::Western.readable(bytes)
}

/// `text` as a TOML string: in double quotes, with `"`, `\` and control
/// characters escaped as TOML escapes them.
pub fn quoted(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            c if c.is_control() => out.push_str(&format!("\\u{:04X}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// The default folder of the project `name` (`projects_folder`), refused
/// when `name` cannot name a project.
pub fn folder_of(name: &str, var: impl Fn(&str) -> Option<String>) -> Result<PathBuf, String> {
    if !valid_name(name) {
        return Err(format!(
            "Invalid project name {name:?}: use 1–64 letters, digits, hyphens, or underscores."
        ));
    }
    projects_folder(var)
        .map(|projects| projects.join(name))
        .ok_or("no folder for projects: set KJK_STUDIO_PROJECTS or KJK_HOME".into())
}
