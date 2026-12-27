//! Captures of play: what the stories draw of the view model at one moment
//! of a real run.

use super::talk::{Talk, game_words, name_lines, words_for_lines};
use super::{captures, why};

/// One moment of play as the UI saw it: its view model, and the window it
/// was drawn in, in logical pixels. The view model places what follows a
/// point in the world, such as the floating target block, in shares of the
/// window, so a story draws it over the same spot at every size.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Capture {
    /// The game it was taken in, written as its key (`k1`, `tsl`). Its
    /// words are lines of that game's talk table.
    #[serde(with = "crate::vm::game")]
    pub game: vfs::Game,
    pub window: [f32; 2],
    pub scale_factor: f32,
    /// The screens of the stack when it was taken, bottom first, as
    /// `screens::open` names them. They choose which pages' fields it keeps
    /// (`Capture::of`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub screens: Vec<String>,
    pub view: crate::vm::ViewModel,
}

/// The pages that draw the whole of the member shown. The other pages of
/// the in-game menu draw only what the tab bar shows of it
/// (`tab_bar_part`).
const WHOLE_MEMBER: [&str; 4] = ["equip", "inventory", "character", "abilities"];

/// What the tab bar of the in-game menu shows of the member shown
/// (`screens::tabs`): its portrait, health, Force points, name, classes
/// and level.
fn tab_bar_part(member: &crate::vm::CharacterView) -> crate::vm::CharacterView {
    crate::vm::CharacterView {
        portrait: member.portrait.clone(),
        hp: member.hp,
        fp: member.fp,
        name: member.name.clone(),
        classes: member.classes.clone(),
        level: member.level,
        ..crate::vm::CharacterView::default()
    }
}

/// The settings a capture keeps, by the start of their keys. The display's
/// and the feedback's options change what is drawn over play. The key
/// bindings, the camera, the sound and the machine's id do not.
const SETTINGS_KEPT: [&str; 2] = ["display.", "feedback."];

impl Capture {
    /// `view` of `game` as drawn in a window of `window` logical pixels, on
    /// a display of `scale_factor` physical pixels to each, with `screens`
    /// open. It keeps only what the stories of captures draw: what stands
    /// over play, the galaxy map, the pad in use and the settings of
    /// `SETTINGS_KEPT`, and what the screens open draw of the pages of the
    /// in-game menu, the store, a container, a computer and the benches.
    /// The key bindings, the logs and the saves on disk are left out. A
    /// story that needs another field adds it here.
    pub fn of(
        view: &crate::vm::ViewModel,
        game: vfs::Game,
        window: [f32; 2],
        scale_factor: f32,
        screens: &[String],
    ) -> Capture {
        let settings = (view.settings.iter())
            .filter(|(key, _)| SETTINGS_KEPT.iter().any(|start| key.starts_with(start)))
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect();
        let open = |names: &[&str]| {
            screens
                .iter()
                .any(|screen| names.contains(&screen.as_str()))
        };
        let pages = screens
            .iter()
            .any(|screen| crate::screens::tabs::under_tabs(screen));
        let character = match (open(&WHOLE_MEMBER), pages) {
            (true, _) => view.character.clone(),
            (false, true) => view.character.as_ref().map(tab_bar_part),
            (false, false) => None,
        };
        Capture {
            game,
            window,
            scale_factor,
            screens: screens.to_vec(),
            view: crate::vm::ViewModel {
                settings,
                session_rules: view.session_rules.clone(),
                pad_names: view.pad_names.clone(),
                pad_kind: view.pad_kind.clone(),
                pad_playing: view.pad_playing,
                hud: view.hud.clone(),
                camera_feed: view.camera_feed,
                target: view.target.clone(),
                transition: view.transition.clone(),
                crosshair: view.crosshair,
                dot_hidden: view.dot_hidden,
                reticle: view.reticle,
                melee_out: view.melee_out,
                hitmark: view.hitmark,
                block_reticle: view.block_reticle,
                perfect_mark: view.perfect_mark,
                bark: view.bark.clone(),
                floaties: view.floaties.clone(),
                overhead: view.overhead.clone(),
                arena: view.arena.clone(),
                arena_panel: view.arena_panel.clone(),
                sandbox: crate::vm::SandboxView {
                    god: view.sandbox.god,
                    ..Default::default()
                },
                wheel: view.wheel.clone(),
                summaries: view.summaries.clone(),
                dialog: view.dialog.clone(),
                requests: view.requests.clone(),
                calls: view.calls.clone(),
                galaxy: view.galaxy.clone(),
                pages: view.pages.clone(),
                pages_datapad: view.pages_datapad,
                character,
                party: if pages {
                    view.party.clone()
                } else {
                    Vec::new()
                },
                viewed: if pages { view.viewed } else { 0 },
                map: open(&["map"]).then(|| view.map.clone()).flatten(),
                journal: if open(&["journal"]) {
                    view.journal.clone()
                } else {
                    Vec::new()
                },
                bar_setup: open(&["action_bar"])
                    .then(|| view.bar_setup.clone())
                    .flatten(),
                store: open(&["store"]).then(|| view.store.clone()).flatten(),
                loot: open(&["container"]).then(|| view.loot.clone()).flatten(),
                computer: open(&["computer"]).then(|| view.computer.clone()).flatten(),
                upgrades: if open(&["upgrade", "upgrade_select"]) {
                    view.upgrades.clone()
                } else {
                    Vec::new()
                },
                workbench: open(&["upgrade", "upgrade_select", "workbench", "chemical"])
                    .then(|| view.workbench.clone())
                    .flatten(),
                here: open(&["options_in_game"])
                    .then(|| view.here.clone())
                    .flatten(),
                load_in_play: open(&["options_in_game"]) && view.load_in_play,
                ..crate::vm::ViewModel::default()
            },
        }
    }

    /// It as a capture file holds it: JSON, laid out for a reader, with
    /// every line of the game's talk table that `talk` finds in its words
    /// named in place of the words (`name_lines`). The view model's fields
    /// that are as a new one's are left out. It fails when the file
    /// would still hold the game's words, or would not read back the same.
    pub fn text(&self, talk: &dyn Talk) -> Result<String, String> {
        let mut value = serde_json::to_value(self).map_err(|error| error.to_string())?;
        let unset = serde_json::to_value(crate::vm::ViewModel::default())
            .map_err(|error| error.to_string())?;
        if let Some(view) = value
            .get_mut("view")
            .and_then(serde_json::Value::as_object_mut)
        {
            view.retain(|field, value| unset.get(field) != Some(value));
        }
        name_lines(&mut value, talk);
        let mut text = String::new();
        laid_out(&value, 0, &mut text);
        text.push('\n');
        let left = game_words(&text, talk)?;
        if !left.is_empty() {
            return Err(format!(
                "it would hold the game's words: {}",
                left.join("; ")
            ));
        }
        if Capture::read(&text, talk)? != *self {
            return Err("it would read otherwise once written".into());
        }
        Ok(text)
    }

    /// A capture file's text, read, each line of the talk table it names
    /// read from `talk`.
    pub fn read(text: &str, talk: &dyn Talk) -> Result<Capture, String> {
        let mut value: serde_json::Value =
            serde_json::from_str(text).map_err(|error| error.to_string())?;
        words_for_lines(&mut value, talk)?;
        serde_json::from_value(value).map_err(|error| error.to_string())
    }
}

pub(super) fn capture_file(folder: &std::path::Path, name: &str) -> std::path::PathBuf {
    folder.join(format!("{name}.json"))
}

/// The folder `ui capture` writes into: `folder` when one is given, else
/// the captures' folder of the checkout (`root`). A build
/// away from its checkout has no such folder, so it must be given one.
pub fn capture_folder(folder: Option<&std::path::Path>) -> Result<std::path::PathBuf, String> {
    if let Some(folder) = folder {
        return Ok(folder.to_path_buf());
    }
    let checkout = captures();
    if checkout.is_dir() {
        Ok(checkout)
    } else {
        Err(format!(
            "{} is not here, as in a build away from its checkout: name a folder, as `ui capture NAME FOLDER`",
            checkout.display()
        ))
    }
}

pub fn read_capture(
    folder: &std::path::Path,
    name: &str,
    talk: &dyn Talk,
) -> Result<Capture, String> {
    let path = capture_file(folder, name);
    let text = std::fs::read_to_string(&path).map_err(|error| why(&path, error))?;
    Capture::read(&text, talk).map_err(|error| why(&path, error))
}

/// The path of the file written.
pub fn write_capture(
    folder: &std::path::Path,
    name: &str,
    capture: &Capture,
    talk: &dyn Talk,
) -> Result<std::path::PathBuf, String> {
    if name.is_empty()
        || !name
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '-' || ch == '_')
    {
        return Err(format!(
            "{name:?}: a capture's name is letters, digits, - and _"
        ));
    }
    let text = capture.text(talk)?;
    std::fs::create_dir_all(folder).map_err(|error| why(folder, error))?;
    let path = capture_file(folder, name);
    std::fs::write(&path, text).map_err(|error| why(&path, error))?;
    Ok(path)
}

/// The widest line `laid_out` writes a value on whole.
const LINE: usize = 100;

/// `value` as JSON laid out for a reader, indented by two spaces a level.
/// An array or object that fits on one line is written on one, and so is
/// the list of a text's parts (`$parts`), however long. Written one item a
/// line, the parts of the long descriptions of an inventory's items took
/// twice the room of the words.
fn laid_out(value: &serde_json::Value, depth: usize, out: &mut String) {
    use serde_json::Value;
    let compact = value.to_string();
    let parts = value
        .as_array()
        .is_some_and(|_| out.trim_end().ends_with("\"$parts\":"));
    let nested = matches!(value, Value::Array(items) if !items.is_empty())
        || matches!(value, Value::Object(fields) if !fields.is_empty());
    if !nested || parts || depth * 2 + compact.len() <= LINE {
        out.push_str(&compact);
        return;
    }
    let indent = |depth: usize, out: &mut String| out.extend(std::iter::repeat_n("  ", depth));
    match value {
        Value::Array(items) => {
            out.push_str("[\n");
            for (at, item) in items.iter().enumerate() {
                indent(depth + 1, out);
                laid_out(item, depth + 1, out);
                out.push_str(if at + 1 < items.len() { ",\n" } else { "\n" });
            }
            indent(depth, out);
            out.push(']');
        }
        Value::Object(fields) => {
            out.push_str("{\n");
            for (at, (key, item)) in fields.iter().enumerate() {
                indent(depth + 1, out);
                out.push_str(&Value::String(key.clone()).to_string());
                out.push_str(": ");
                laid_out(item, depth + 1, out);
                out.push_str(if at + 1 < fields.len() { ",\n" } else { "\n" });
            }
            indent(depth, out);
            out.push('}');
        }
        _ => out.push_str(&compact),
    }
}
