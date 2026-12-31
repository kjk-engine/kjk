//! The files of the screens of mods, `ui/screens/<name>.toml` (docs/modding-sdk/screens.md).
//! Such a file is a layout file of its own (`layout_files`) with a table `[screen]`, which says
//! how the game shows the screen.

use toml_edit::{DocumentMut, Item, Table, value};
use vfs::mod_layer::ModLayer;

use crate::layout_files::{self, File, LayoutError, Tokens, Words};

/// The folder of the files in a mod.
pub const FOLDER: &str = "ui/screens/";
/// What stands before the name of such a screen where a screen names its layout
/// (`Screen::layout`), such as `modscreen:my-mod:market`.
pub const PREFIX: &str = "modscreen:";
/// The label that shows the title of the screen.
pub const TITLE: &str = "LBL_TITLE";

/// The most bytes of the name of a screen, without its mod.
const MOST_NAME_BYTES: usize = 48;

/// What the mouse does while the screen is open.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Cursor {
    /// The cursor shows.
    #[default]
    Free,
    /// The cursor is hidden, for a screen that the player uses with the keys or a controller.
    Locked,
    /// The cursor shows. While the right button is held, it hides and the mouse turns the
    /// camera.
    FreeRmbLook,
}

/// Whether the world waits while the screen is open.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Pause {
    /// The world goes on.
    None,
    /// The world waits in a game played alone, as it does for the game's own menus.
    #[default]
    SinglePlayerOnly,
    /// The world waits in a game played alone. In a game with others the host calls a break
    /// when they open the screen. Another player's screen stops nobody.
    HostPause,
}

/// A screen of a mod.
#[derive(Debug, Clone, PartialEq)]
pub struct ScreenFile {
    /// The mod and the name, such as `my-mod:market`.
    pub id: String,
    /// What the label [`TITLE`] shows. It is `None` when the file gives that label words of its
    /// own.
    pub title: Option<String>,
    pub cursor: Cursor,
    pub pause: Pause,
    pub close_on_esc: bool,
    /// The input of the mod that opens the screen (`[inputs.<id>]` in `mod.toml`).
    pub open_input: Option<String>,
    pub layout: File,
}

impl ScreenFile {
    /// The mod that the screen belongs to.
    pub fn owner(&self) -> &str {
        self.id.split_once(':').map_or("", |(owner, _)| owner)
    }
}

/// Whether `name` can name a screen.
pub fn is_name(name: &str) -> bool {
    let is_right = |byte: u8| {
        byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'_' | b'-' | b'.')
    };
    (1..=MOST_NAME_BYTES).contains(&name.len()) && name.bytes().all(is_right)
}

/// The name of the screen whose file is `relative` in its mod, such as `ui/screens/market.toml`.
pub fn name_of_file(relative: &str) -> Option<&str> {
    let name = relative.strip_prefix(FOLDER)?.strip_suffix(".toml")?;
    is_name(name).then_some(name)
}

fn known(table: &Table, label: &str) -> Result<(), String> {
    const FIELDS: [&str; 6] = [
        "id",
        "title",
        "cursor",
        "pause_policy",
        "close_on_esc",
        "open_input",
    ];
    match table.iter().find(|(key, _)| !FIELDS.contains(key)) {
        Some((key, _)) => Err(format!(
            "{label}: [screen]: unknown field `{key}`; the fields are {}",
            FIELDS.join(", ")
        )),
        None => Ok(()),
    }
}

/// One of the words in `words`, or the default when the file does not give `key`.
fn word<T: Copy + Default>(table: &Table, key: &str, words: &[(&str, T)]) -> Result<T, String> {
    let Some(item) = table.get(key) else {
        return Ok(T::default());
    };
    let found = item.as_str().and_then(|text| {
        let word = words.iter().find(|(word, _)| *word == text);
        word.map(|(_, meant)| *meant)
    });
    found.ok_or_else(|| {
        let words: Vec<&str> = words.iter().map(|(word, _)| *word).collect();
        format!("`{key}` is one of {}", words.join(", "))
    })
}

fn text(table: &Table, key: &str) -> Result<Option<String>, String> {
    let read = |item: &Item| item.as_str().map(str::to_string);
    let wrong = || format!("`{key}` is not text");
    table
        .get(key)
        .map(|item| read(item).ok_or_else(wrong))
        .transpose()
}

/// Whether the file gives the label [`TITLE`] words of its own. A label that is made from a
/// `part` begins with the words of that part. They do not count, because the file did not choose
/// them.
fn has_own_title(layout: &File) -> bool {
    let (File::Override { controls, .. } | File::Standalone { controls, .. }) = layout;
    controls.iter().any(|spec| {
        let own = &spec.own;
        let is_bound = own.bind_text.is_some() || own.bind_strref.is_some();
        spec.tag == TITLE && (spec.words.is_some() || is_bound)
    })
}

/// A label that shows a value of the mod is empty until the mod sends the value. Without this, a
/// label that is made from a `part` shows the words of that part, such as "Music Volume".
fn without_borrowed_words(layout: &mut File) {
    let (File::Override { controls, .. } | File::Standalone { controls, .. }) = layout;
    for spec in controls {
        let is_borrowed = spec.part.is_some() && spec.words.is_none();
        if is_borrowed && spec.own.bind_text.is_some() {
            spec.words = Some(Words::Own(String::new()));
        }
    }
}

/// Reads the screen `name` of the mod `owner` from the text of its file. `label` names the file
/// in messages.
pub fn parse(
    (owner, name): (&str, &str),
    label: &str,
    source: &str,
    tokens: &Tokens,
) -> Result<ScreenFile, String> {
    let mut document: DocumentMut = source.parse().map_err(|why| format!("{label}: {why}"))?;
    let Some(Item::Table(table)) = document.remove("screen") else {
        return Err(format!("{label}: it has no table [screen]"));
    };
    known(&table, label)?;
    let fail = |why: String| format!("{label}: [screen]: {why}");
    let id = format!("{owner}:{name}");
    if text(&table, "id")
        .map_err(fail)?
        .is_some_and(|own| own != id)
    {
        return Err(fail(format!(
            "`id` is not \"{id}\", which its mod and its file say"
        )));
    }
    let cursors = [
        ("free", Cursor::Free),
        ("locked", Cursor::Locked),
        ("free_rmb_look", Cursor::FreeRmbLook),
    ];
    let pauses = [
        ("none", Pause::None),
        ("single_player_only", Pause::SinglePlayerOnly),
        ("host_pause", Pause::HostPause),
    ];
    let close_on_esc = match table.get("close_on_esc") {
        None => true,
        Some(item) => (item.as_bool())
            .ok_or_else(|| fail("`close_on_esc` is not true or false".to_string()))?,
    };
    if document.contains_key("override") {
        return Err(format!(
            "{label}: a screen has a layout of its own, not an `override`"
        ));
    }
    if !document.contains_key("layout") {
        document.insert("layout", value(name));
    }
    let mut layout = layout_files::read_document(label, &document, tokens)?;
    without_borrowed_words(&mut layout);
    Ok(ScreenFile {
        title: (text(&table, "title").map_err(fail)?).filter(|_| !has_own_title(&layout)),
        cursor: word(&table, "cursor", &cursors).map_err(fail)?,
        pause: word(&table, "pause_policy", &pauses).map_err(fail)?,
        close_on_esc,
        open_input: text(&table, "open_input").map_err(fail)?,
        id,
        layout,
    })
}

/// Reads the screen `name` of the mod `owner`, whose files are in `layer`.
fn read(
    layer: &ModLayer,
    (owner, name): (&str, &str),
    tokens: &Tokens,
) -> Result<ScreenFile, String> {
    let file = format!("{FOLDER}{name}.toml");
    let label = format!("{owner}/{file}");
    let (entry, _) = (layer.get(&file)).ok_or_else(|| format!("{label}: no such file"))?;
    let bytes = entry.read().map_err(|why| format!("{label}: {why}"))?;
    let text = String::from_utf8(bytes).map_err(|why| format!("{label}: {why}"))?;
    parse((owner, name), &label, &text, tokens)
}

/// The screens of the mods in `layers`, in the order of the mods, and what is wrong with the
/// files that do not read. A screen belongs to the id of its mod. The name of the layer in the
/// profile does not matter.
pub fn of_layers(layers: &[ModLayer], tokens: &Tokens) -> (Vec<ScreenFile>, Vec<LayoutError>) {
    let (mut found, mut faults) = (Vec::new(), Vec::new());
    for layer in layers {
        let mut names: Vec<String> = (layer.files().iter())
            .filter_map(|(path, _, _)| name_of_file(path))
            .map(str::to_string)
            .collect();
        if names.is_empty() {
            continue;
        }
        names.sort();
        let owner = layer.mod_id();
        for name in names {
            match read(layer, (&owner, &name), tokens) {
                Ok(screen) => found.push(screen),
                Err(message) => faults.push(LayoutError {
                    mod_id: owner.clone(),
                    file: format!("{owner}/{FOLDER}{name}.toml"),
                    control: None,
                    message,
                }),
            }
        }
    }
    (found, faults)
}

/// The screen `name` of the mod `owner`, which is in one of `layers`.
pub fn of_mod(
    layers: &[ModLayer],
    (owner, name): (&str, &str),
    tokens: &Tokens,
) -> Result<ScreenFile, String> {
    let layer = (layers.iter().find(|layer| layer.mod_id() == owner))
        .ok_or_else(|| format!("the mod {owner:?} is not on"))?;
    read(layer, (owner, name), tokens)
}
