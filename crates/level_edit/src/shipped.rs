//! The additions kjk ships for the games' own levels
//! (`docs/LEVEL-EDIT.md`, "Additions that ship with kjk"): one file a
//! level, `data/areas/<game>/<module>.toml`, built into the program
//! (`build.rs`).
//!
//! A file is a level's kjk-only content (`area::KjkArea`) with the level's
//! `module` and `area` named at its top, as a mod's `kjk-area-<area>.toml`
//! is. It holds what needs no file of its own: props, panels, collision
//! boxes, links between floors and Jedi Academy's ambient effects. A prop
//! names a model of Jedi Academy or of the level's own game, and a panel
//! names a texture of the level's own game. kjk reads each from the
//! player's own installs, so the file holds nothing of the games.
//!
//! A level's shipped additions are in force while no mod and no project
//! changes that level (`active`). A mod or a project that holds the level
//! takes their place with its own kjk-only content. The level editor starts
//! a new project of the level with them, so the project keeps them.
//!
//! Lights and lamps placed by hand ship in kjk's light data
//! (`data/lights/fittings.toml`), not here. Anything that is an object of
//! the level, a template, a script or a conversation is a file of the game,
//! which only a mod brings (`mods`).

use std::path::{Path, PathBuf};

use crate::area::KjkArea;

include!(concat!(env!("OUT_DIR"), "/areas.rs"));

/// A level's shipped additions.
#[derive(Debug, Clone, PartialEq)]
pub struct Shipped {
    /// `k1` or `tsl`.
    pub game: String,
    /// The level's module, lowercase: the file's name.
    pub module: String,
    /// The level's area, lowercase.
    pub area: String,
    pub kjk: KjkArea,
    /// A digest of the file's text. A level's baked collision is keyed by
    /// it (`active::digest`), so changed additions never meet an old bake.
    pub digest: [u8; 32],
}

/// The folder of the shipped files, under kjk's `data/`.
pub const FOLDER: &str = "areas";

/// The file of `game`'s `module` under the data folder `data`.
pub fn path(data: &Path, game: &str, module: &str) -> PathBuf {
    data.join(FOLDER)
        .join(game.to_ascii_lowercase())
        .join(format!("{}.toml", module.to_ascii_lowercase()))
}

/// The module and the area a file's text names at its top, each lowercase,
/// and its kjk-only content.
pub fn named(text: &str) -> Result<(String, String, KjkArea), String> {
    let document: toml_edit::DocumentMut = text.parse().map_err(|error| format!("{error}"))?;
    let named = |key: &str| {
        (document.get(key).and_then(toml_edit::Item::as_str))
            .map(str::to_ascii_lowercase)
            .filter(|name| !name.is_empty())
            .ok_or(format!("it names no {key}"))
    };
    Ok((named("module")?, named("area")?, KjkArea::parse(text)?))
}

/// The shipped additions that `text` holds, the file of `game`'s `module`.
/// The file must name that module, and it may hold only what ships
/// (`kept`).
pub fn parse(game: &str, module: &str, text: &str) -> Result<Shipped, String> {
    let (named_module, area, kjk) = named(text)?;
    if named_module != module.to_ascii_lowercase() {
        return Err(format!(
            "it names the module {named_module}, and its name is {module}"
        ));
    }
    let (kept, left) = kept(&kjk);
    if !left.is_empty() {
        return Err(format!("it holds {}", left.join(", ")));
    }
    Ok(Shipped {
        game: game.to_ascii_lowercase(),
        module: named_module,
        area,
        kjk: kept,
        digest: *blake3::hash(text.as_bytes()).as_bytes(),
    })
}

/// What of `kjk` ships: its props and panels, its boxes, its links and its
/// ambient effects. With it, what it leaves out, each named in a few words:
/// lights and lamps, which ship in the light data, and the sun.
pub fn kept(kjk: &KjkArea) -> (KjkArea, Vec<String>) {
    let mut left = Vec::new();
    let mut count = |many: usize, one: &str, more: &str| {
        if many == 1 {
            left.push(format!("1 {one}"));
        } else if many > 1 {
            left.push(format!("{many} {more}"));
        }
    };
    count(kjk.lights.len(), "light", "lights");
    count(kjk.lamps.len(), "lamp", "lamps");
    count(usize::from(kjk.sun.is_some()), "sun", "suns");
    let kept = KjkArea {
        props: kjk.props.clone(),
        boxes: kjk.boxes.clone(),
        effects: kjk.effects.clone(),
        links: kjk.links.clone(),
        ..KjkArea::default()
    };
    (kept, left)
}

/// The text of the file for `module`'s area `area` with the additions
/// `kjk` (what `kept` keeps of a level's content).
pub fn text(module: &str, area: &str, kjk: &KjkArea) -> String {
    format!(
        "# Additions to a level that ship with kjk (docs/LEVEL-EDIT.md,\n\
         # \"Additions that ship with kjk\"). Published from the level editor.\n\
         module = {}\narea = {}\n\n{}",
        crate::quoted(&module.to_ascii_lowercase()),
        crate::quoted(&area.to_ascii_lowercase()),
        kjk.write()
    )
}

/// Every shipped file built into the program, and why each file that does
/// not read is left out.
pub fn read() -> (Vec<Shipped>, Vec<String>) {
    let mut levels = Vec::new();
    let mut notes = Vec::new();
    for (game, module, text) in FILES {
        match parse(game, module, text) {
            Ok(level) => levels.push(level),
            Err(why) => notes.push(format!("data/{FOLDER}/{game}/{module}.toml: {why}")),
        }
    }
    (levels, notes)
}

/// The shipped additions of `game`'s `module`, read from the files built
/// into the program: what the level editor starts a new project of that
/// level with.
pub fn of(game: &str, module: &str) -> Option<Shipped> {
    FILES
        .iter()
        .find(|(a_game, a_module, _)| {
            a_game.eq_ignore_ascii_case(game) && a_module.eq_ignore_ascii_case(module)
        })
        .and_then(|(game, module, text)| parse(game, module, text).ok())
}
