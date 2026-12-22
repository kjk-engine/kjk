//! kjk's own layout files (docs/UI-LAYOUTS.md, "Layout files"). A file is either an
//! override of a KOTOR layout or a standalone layout, and both are read into
//! the same `Gui` that a `.gui` is read into, so the stack, the painter and
//! the catalogue treat them alike.
//!
//! A file names KOTOR's resources by name only (textures, fonts, the parts it
//! copies) and holds no game art and no game text. Words are either kjk's
//! own or a talk table line given by its number.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use fmt_odyssey::gui::{Border, Control, Gui, Image, Kind, MoveTo, Rect, Text, align};
use toml_edit::{DocumentMut, Item, TableLike};

/// The folder of the layout files, from the repository's root.
pub const LAYOUTS: &str = "data/ui/layouts";

/// The prefix of the name a screen gives its layout when the layout is a
/// standalone file: `kjk:test_screen` is `data/ui/layouts/test_screen.toml`.
pub const PREFIX: &str = "kjk:";

/// The setting that turns the overrides of KOTOR's layouts on (`true`) and
/// off (`false`, and when it is not set).
pub const OVERRIDES: &str = "ui.layout_overrides";

/// The frame KOTOR 2's full-screen layouts are made for, which a standalone
/// layout has unless it says otherwise.
const FRAME: [i32; 2] = [800, 600];

/// The layout files' folder in the checkout (`catalogue::root`).
pub fn folder() -> PathBuf {
    crate::catalogue::root().join(LAYOUTS)
}

/// The file that overrides KOTOR's layout `name`, if there is one.
pub fn override_path(name: &str) -> PathBuf {
    folder().join(format!("{}.toml", name.to_ascii_lowercase()))
}

/// The file of the standalone layout `name` (written with its `kjk:`
/// prefix), if the name has one.
pub fn standalone_path(name: &str) -> Option<PathBuf> {
    let file = name.strip_prefix(PREFIX)?;
    let plain = file
        .chars()
        .all(|letter| letter.is_ascii_alphanumeric() || letter == '_' || letter == '-');
    plain.then(|| folder().join(format!("{file}.toml")))
}

/// The standalone layouts that the game's own screens draw, as they were
/// when this was built. A build that runs away from its checkout has no
/// folder of layout files, and reads these copies instead.
const BUILT_IN: [(&str, &str); 5] = [
    (
        "graphics_datapad",
        include_str!("../../../data/ui/layouts/graphics_datapad.toml"),
    ),
    (
        "graphics_page",
        include_str!("../../../data/ui/layouts/graphics_page.toml"),
    ),
    (
        "layout_test",
        include_str!("../../../data/ui/layouts/layout_test.toml"),
    ),
    (
        "mouse_keyboard",
        include_str!("../../../data/ui/layouts/mouse_keyboard.toml"),
    ),
    (
        "pad_presets",
        include_str!("../../../data/ui/layouts/pad_presets.toml"),
    ),
];

/// The text of the standalone layout `name` (with its `kjk:` prefix), and
/// the file's name for messages: the checkout's file, or else the copy
/// built in (`BUILT_IN`). None when the name names neither.
pub fn standalone_text(name: &str) -> Option<Result<(String, String), String>> {
    let path = standalone_path(name)?;
    let label = format!("{}.toml", name.trim_start_matches(PREFIX));
    if path.exists() {
        return Some(
            std::fs::read_to_string(&path)
                .map(|text| (label.clone(), text))
                .map_err(|error| format!("{label}: {error}")),
        );
    }
    let built_in = BUILT_IN
        .iter()
        .find(|(file, _)| Some(*file) == name.strip_prefix(PREFIX))?;
    Some(Ok((label, built_in.1.to_string())))
}

/// Embedded first-party layout TOML text for shipped binaries that lack a
/// checkout on disk.
pub fn embedded_layout(name: &str) -> Option<&'static str> {
    let key = name.trim_start_matches(PREFIX).to_ascii_lowercase();
    match key.as_str() {
        "graphics_datapad" => Some(include_str!(
            "../../../data/ui/layouts/graphics_datapad.toml"
        )),
        "graphics_page" => Some(include_str!("../../../data/ui/layouts/graphics_page.toml")),
        "layout_test" => Some(include_str!("../../../data/ui/layouts/layout_test.toml")),
        "mouse_keyboard" => Some(include_str!("../../../data/ui/layouts/mouse_keyboard.toml")),
        "pad_presets" => Some(include_str!("../../../data/ui/layouts/pad_presets.toml")),
        "optionsmain" => Some(include_str!("../../../data/ui/layouts/optionsmain.toml")),
        _ => None,
    }
}

/// Where a standalone layout is placed in the window (`dock` in its file).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dock {
    /// Against the window's left edge, at the window's height. The world
    /// stays visible to its right: the stack draws no veil, no black bars
    /// and none of the screens under it.
    Left,
}

/// Field-level conflict reported when two enabled mods write the same field on
/// the same control of a layout.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LayoutConflict {
    pub layout: String,
    pub tag: String,
    pub field: String,
    pub earlier_mod: String,
    pub winner_mod: String,
}

/// Isolated failure in one mod's `ui/<layout>.toml` layer. Earlier valid layers
/// and the stock screen remain open and intact.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LayoutError {
    pub mod_id: String,
    pub file: String,
    pub control: Option<String>,
    pub message: String,
}

/// The names that `data/ui/tokens.json` gives colours and fonts. Reading
/// the file also checks its tokens of kjk's own types (`token_types`).
#[derive(Debug, Clone, Default)]
pub struct Tokens {
    colours: BTreeMap<String, [f32; 3]>,
    fonts: BTreeMap<String, String>,
    /// The text size a font token gives with its font
    /// (`com.kjk.bitmapFont.size`).
    font_sizes: BTreeMap<String, f32>,
}

impl Tokens {
    /// Constructs a `Tokens` table directly from runtime `UiTokens` maps.
    pub fn from_parts(
        colours: BTreeMap<String, [f32; 3]>,
        fonts: BTreeMap<String, String>,
        font_sizes: BTreeMap<String, f32>,
    ) -> Tokens {
        Tokens {
            colours,
            fonts,
            font_sizes,
        }
    }

    /// The tokens of the checkout, or the copy this was built with where
    /// the file is not there.
    pub fn read() -> Result<Tokens, String> {
        let path = crate::catalogue::root().join("data/ui/tokens.json");
        let text = std::fs::read_to_string(&path)
            .unwrap_or_else(|_| include_str!("../../../data/ui/tokens.json").to_string());
        Tokens::parse(&text)
    }

    pub fn parse(text: &str) -> Result<Tokens, String> {
        let json: serde_json::Value =
            serde_json::from_str(text).map_err(|error| format!("tokens.json: {error}"))?;
        let mut tokens = Tokens::default();
        walk(&json["color"], "color", &mut |name, value| {
            let components = value["$value"]["components"].as_array()?;
            let get = |i: usize| components.get(i)?.as_f64().map(|c| c as f32);
            tokens
                .colours
                .insert(name.to_string(), [get(0)?, get(1)?, get(2)?]);
            Some(())
        });
        let mut wrong = Vec::new();
        walk(&json["font"], "font", &mut |name, value| {
            tokens
                .fonts
                .insert(name.to_string(), value["$value"].as_str()?.to_string());
            let size = &value["$extensions"]["com.kjk.bitmapFont"]["size"];
            match size.as_f64().map(|size| size as f32) {
                Some(size) if TEXT_SIZES.contains(&size) => {
                    tokens.font_sizes.insert(name.to_string(), size);
                }
                Some(_) => wrong.push(name.to_string()),
                None if !size.is_null() => wrong.push(name.to_string()),
                None => {}
            }
            Some(())
        });
        if let Some(name) = wrong.first() {
            return Err(format!(
                "tokens.json: {name}: a font's `size` is a number from {} to {}",
                TEXT_SIZES.start(),
                TEXT_SIZES.end()
            ));
        }
        crate::token_types::all(&json).map_err(|why| format!("tokens.json: {why}"))?;
        Ok(tokens)
    }

    /// A colour as a file writes it: a token (`color.tsl-layout.base`), a
    /// hex colour (`#1ab28c`) or three numbers from 0 to 1.
    pub(crate) fn colour(&self, item: &Item) -> Result<[f32; 3], String> {
        if let Some(array) = item.as_array() {
            let numbers: Vec<f32> = array
                .iter()
                .map(|value| value.as_float().or(value.as_integer().map(|n| n as f64)))
                .collect::<Option<Vec<f64>>>()
                .unwrap_or(Vec::new())
                .into_iter()
                .map(|value| value as f32)
                .collect();
            return match numbers[..] {
                [r, g, b] if [r, g, b].iter().all(|n| (0.0..=1.0).contains(n)) => Ok([r, g, b]),
                _ => Err("a colour in numbers is three of them, [r, g, b], from 0 to 1".into()),
            };
        }
        let name = item
            .as_str()
            .ok_or("a colour is a token, a hex colour or three numbers")?;
        if let Some(hex) = name.strip_prefix('#') {
            let bytes = (hex.len() == 6)
                .then(|| u32::from_str_radix(hex, 16).ok())
                .flatten()
                .ok_or(format!("{name:?} is not a hex colour like #1ab28c"))?;
            return Ok([16, 8, 0].map(|shift| ((bytes >> shift) & 0xff) as f32 / 255.0));
        }
        self.colours.get(name).copied().ok_or_else(|| {
            format!(
                "unknown colour token {name:?}; the tokens are {}",
                names(self.colours.keys())
            )
        })
    }

    /// Every font token's name and the font it names.
    pub fn fonts(&self) -> impl Iterator<Item = (&str, &str)> {
        (self.fonts.iter()).map(|(token, font)| (token.as_str(), font.as_str()))
    }

    /// The text size the font token `name` gives, if it gives one.
    pub fn font_size(&self, name: &str) -> Option<f32> {
        self.font_sizes.get(name).copied()
    }

    /// A font as a file writes it: a token (`font.body`) or the name of
    /// KOTOR's font resource (`dialogfont16x16`).
    pub(crate) fn font(&self, name: &str) -> Result<String, String> {
        if name.starts_with("font.") {
            return self.fonts.get(name).cloned().ok_or_else(|| {
                format!(
                    "unknown font token {name:?}; the tokens are {}",
                    names(self.fonts.keys())
                )
            });
        }
        Ok(name.to_ascii_lowercase())
    }
}

fn walk(
    at: &serde_json::Value,
    path: &str,
    leaf: &mut dyn FnMut(&str, &serde_json::Value) -> Option<()>,
) {
    let Some(map) = at.as_object() else {
        return;
    };
    for (key, value) in map {
        if key.starts_with('$') {
            continue;
        }
        let name = format!("{path}.{key}");
        if value.get("$value").is_some() {
            leaf(&name, value);
        } else {
            walk(value, &name, leaf);
        }
    }
}

fn names<'a>(names: impl Iterator<Item = &'a String>) -> String {
    names.cloned().collect::<Vec<_>>().join(", ")
}

/// What a control's words are: kjk's own, or a talk table line.
#[derive(Debug, Clone, PartialEq)]
pub enum Words {
    Own(String),
    Strref(u32),
}

/// A frame that a control is drawn with, as the file gives it: the fields it
/// writes, which replace those of the frame it changes.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct BorderSpec {
    pub corner: Option<String>,
    pub edge: Option<String>,
    pub fill: Option<String>,
    pub fill_style: Option<i32>,
    pub dimension: Option<i32>,
    pub inner_offset: Option<i32>,
    pub inner_offset_y: Option<i32>,
    pub color: Option<[f32; 3]>,
    pub pulsing: Option<bool>,
}

/// The text sizes a layout or a font token may ask for, as a share of the
/// font's own size.
pub const TEXT_SIZES: std::ops::RangeInclusive<f32> = 0.5..=4.0;

/// The four ways a control's frame can be drawn.
const BORDERS: [&str; 4] = ["border", "hilight", "selected", "hilight_selected"];

/// One control in a file: the fields it writes. A field it leaves out stays
/// as the KOTOR control has it (an override) or as the control's part has
/// it (a standalone layout).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Spec {
    pub tag: String,
    pub kind: Option<Kind>,
    /// `LAYOUT:TAG`, the KOTOR control this one starts as a copy of.
    pub part: Option<(String, String)>,
    pub parent: Option<String>,
    /// Left, top, width and height, in the layout's pixels.
    pub rect: [Option<i32>; 4],
    pub remove: bool,
    pub words: Option<Words>,
    pub font: Option<String>,
    pub align: Option<i32>,
    pub text_color: Option<[f32; 3]>,
    pub borders: [Option<BorderSpec>; 4],
    /// Changes to each of the four frames the control has, under those
    /// `borders` gives.
    pub frames: Option<BorderSpec>,
    /// The kjk component the control is drawn as, with its options
    /// (`crate::components`).
    pub component: Option<fmt_odyssey::gui::Component>,
    /// Up, down, left and right, as tags (`None`: no control).
    pub move_to: Option<[Option<Option<String>>; 4]>,
    pub looping: Option<bool>,
    pub padding: Option<i32>,
    /// What only kjk's own layouts give (`fmt_odyssey::gui::Own`): the
    /// fields a file writes.
    pub own: OwnSpec,
    /// The fields of KOTOR's `.gui` that a control rarely changes: its own
    /// colour and opacity, a list box's scroll bar side and row height, a
    /// progress bar's direction, fill frame and value, and the picture of
    /// a slider's or scroll bar's thumb.
    pub more: More,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct OwnSpec {
    pub text_size: Option<f32>,
    pub lit_by: Option<Vec<String>>,
    pub lit_as_chosen: Option<bool>,
    pub hint: Option<String>,
    pub hint_color: Option<[f32; 3]>,
    pub prompt: Option<String>,
    pub pulse: Option<bool>,
    pub bind_text: Option<String>,
    pub bind_strref: Option<String>,
    pub bind_progress: Option<String>,
    pub bind_visible: Option<String>,
    pub bind_color: Option<String>,
    pub on_press: Option<String>,
    pub bind_icon: Option<String>,
    pub bind_pos: Option<String>,
    pub bind_size: Option<String>,
    pub bind_edge: Option<String>,
    pub bind_behind: Option<String>,
    pub on_right_click: Option<String>,
    pub on_wheel_up: Option<String>,
    pub on_wheel_down: Option<String>,
    pub unhide: Option<bool>,
    pub when_mode_active: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct More {
    pub color: Option<[f32; 3]>,
    pub alpha: Option<f32>,
    pub left_scrollbar: Option<bool>,
    pub start_from_left: Option<bool>,
    /// The current value and the largest.
    pub value: Option<(i32, i32)>,
    pub thumb: Option<String>,
    pub progress: Option<BorderSpec>,
    pub row_height: Option<i32>,
}

/// What a standalone layout's root is.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RootSpec {
    pub frame: [i32; 2],
    /// `LAYOUT`, the KOTOR layout whose root's frame and colour this one
    /// starts as a copy of.
    pub like: Option<String>,
    pub border: Option<BorderSpec>,
    pub color: Option<[f32; 3]>,
    pub dock: Option<Dock>,
}

/// A layout file, read.
#[derive(Debug, Clone, PartialEq)]
pub enum File {
    /// Changes to KOTOR's layout `base`.
    Override { base: String, controls: Vec<Spec> },
    /// A layout with no KOTOR base.
    Standalone {
        name: String,
        root: RootSpec,
        controls: Vec<Spec>,
    },
}

pub const BORDER_FIELDS: [&str; 9] = [
    "corner",
    "edge",
    "fill",
    "fill_style",
    "dimension",
    "inner_offset",
    "inner_offset_y",
    "color",
    "pulsing",
];
const KINDS: [(&str, Kind); 8] = [
    ("panel", Kind::Panel),
    ("label", Kind::Label),
    ("button", Kind::Button),
    ("check_box", Kind::CheckBox),
    ("slider", Kind::Slider),
    ("scroll_bar", Kind::ScrollBar),
    ("progress", Kind::Progress),
    ("list_box", Kind::ListBox),
];

/// The tag a kind is written with.
pub fn kind_name(kind: Kind) -> Option<&'static str> {
    KINDS
        .iter()
        .find(|(_, known)| *known == kind)
        .map(|(name, _)| *name)
}

/// Reads fields of one table, naming the file and the table in every error.
struct Reader<'a> {
    file: &'a str,
    what: String,
    table: &'a dyn TableLike,
}

impl<'a> Reader<'a> {
    fn fail(&self, why: impl std::fmt::Display) -> String {
        format!("{}: {}: {why}", self.file, self.what)
    }

    fn known(&self, fields: &[&[&str]]) -> Result<(), String> {
        let known: Vec<&str> = fields
            .iter()
            .flat_map(|group| group.iter().copied())
            .collect();
        match self.table.iter().find(|(key, _)| !known.contains(key)) {
            Some((key, _)) => Err(self.fail(format!(
                "unknown field `{key}`; the fields are {}",
                known.join(", ")
            ))),
            None => Ok(()),
        }
    }

    fn item(&self, key: &str) -> Option<&'a Item> {
        self.table.get(key)
    }

    fn text(&self, key: &str) -> Result<Option<String>, String> {
        match self.item(key) {
            None => Ok(None),
            Some(item) => item
                .as_str()
                .map(|text| Some(text.to_string()))
                .ok_or(self.fail(format!("`{key}` is not text"))),
        }
    }

    fn int(&self, key: &str) -> Result<Option<i32>, String> {
        match self.item(key) {
            None => Ok(None),
            Some(item) => item
                .as_integer()
                .and_then(|n| i32::try_from(n).ok())
                .map(Some)
                .ok_or(self.fail(format!("`{key}` is not a whole number"))),
        }
    }

    fn number(&self, key: &str) -> Result<Option<f32>, String> {
        match self.item(key) {
            None => Ok(None),
            Some(item) => (item.as_float().or(item.as_integer().map(|n| n as f64)))
                .map(|n| Some(n as f32))
                .ok_or(self.fail(format!("`{key}` is not a number"))),
        }
    }

    /// One tag or a list of them.
    fn tags(&self, key: &str) -> Result<Option<Vec<String>>, String> {
        let Some(item) = self.item(key) else {
            return Ok(None);
        };
        if let Some(tag) = item.as_str() {
            return Ok(Some(vec![tag.to_string()]));
        }
        let wrong = || self.fail(format!("`{key}` is a tag or a list of tags"));
        let tags: Option<Vec<String>> = (item.as_array().ok_or_else(wrong)?.iter())
            .map(|tag| tag.as_str().map(str::to_string))
            .collect();
        tags.filter(|tags| !tags.is_empty())
            .map(Some)
            .ok_or_else(wrong)
    }

    /// An event spec (`on_press`, `on_right_click`, `on_wheel_up`,
    /// `on_wheel_down`) in its canonical form (`crate::bus::canonical_event`).
    fn event(&self, key: &str) -> Result<Option<String>, String> {
        let Some(raw) = self.text(key)? else {
            return Ok(None);
        };
        crate::bus::canonical_event(&raw).map(Some).ok_or(self.fail(format!(
            "`{key}` is {raw:?}; expected \"<sim_mod_id>:<input_id>\", \"view:<input_id>:<number>\", or a built-in \"@dialog:*\" or \"@hud:*\" action"
        )))
    }

    fn flag(&self, key: &str) -> Result<Option<bool>, String> {
        match self.item(key) {
            None => Ok(None),
            Some(item) => item
                .as_bool()
                .map(Some)
                .ok_or(self.fail(format!("`{key}` is not true or false"))),
        }
    }

    fn colour(&self, key: &str, tokens: &Tokens) -> Result<Option<[f32; 3]>, String> {
        match self.item(key) {
            None => Ok(None),
            Some(item) => tokens
                .colour(item)
                .map(Some)
                .map_err(|why| self.fail(format!("`{key}`: {why}"))),
        }
    }

    fn sub(&self, key: &str) -> Result<Option<Reader<'a>>, String> {
        match self.item(key) {
            None => Ok(None),
            Some(item) => {
                let table = item
                    .as_table_like()
                    .ok_or(self.fail(format!("`{key}` is not a table")))?;
                Ok(Some(Reader {
                    file: self.file,
                    what: format!("{}, {key}", self.what),
                    table,
                }))
            }
        }
    }
}

fn border_spec(reader: &Reader, tokens: &Tokens) -> Result<BorderSpec, String> {
    reader.known(&[&BORDER_FIELDS])?;
    Ok(BorderSpec {
        corner: reader.text("corner")?,
        edge: reader.text("edge")?,
        fill: reader.text("fill")?,
        fill_style: reader.int("fill_style")?,
        dimension: reader.int("dimension")?,
        inner_offset: reader.int("inner_offset")?,
        inner_offset_y: reader.int("inner_offset_y")?,
        color: reader.colour("color", tokens)?,
        pulsing: reader.flag("pulsing")?,
    })
}

fn part(reader: &Reader, key: &str) -> Result<Option<(String, String)>, String> {
    let Some(text) = reader.text(key)? else {
        return Ok(None);
    };
    match text.split_once(':') {
        Some((layout, tag)) if !layout.is_empty() && !tag.is_empty() => {
            Ok(Some((layout.to_string(), tag.to_string())))
        }
        _ => Err(reader.fail(format!(
            "`{key}` is {text:?}, and a part is written LAYOUT:TAG, as optionsmain:BTN_BACK"
        ))),
    }
}

fn alignment(reader: &Reader) -> Result<Option<i32>, String> {
    let Some(words) = reader.text("align")? else {
        return Ok(None);
    };
    let mut bits = 0;
    for word in words.split_whitespace() {
        bits |= match word {
            "left" => align::LEFT,
            "centre" | "center" => align::CENTRE,
            "right" => align::RIGHT,
            "top" => align::TOP,
            "middle" => align::MIDDLE,
            "bottom" => align::BOTTOM,
            other => {
                return Err(reader.fail(format!(
                    "`align` has {other:?}; the words are left, centre, right, top, middle and bottom"
                )));
            }
        };
    }
    Ok(Some(bits))
}

fn move_to(reader: &Reader) -> Result<Option<[Option<Option<String>>; 4]>, String> {
    let Some(links) = reader.sub("move_to")? else {
        return Ok(None);
    };
    links.known(&[&["up", "down", "left", "right"]])?;
    let mut out: [Option<Option<String>>; 4] = Default::default();
    for (at, key) in ["up", "down", "left", "right"].into_iter().enumerate() {
        out[at] = links.text(key)?.map(|tag| (tag != "none").then_some(tag));
    }
    Ok(Some(out))
}

fn component(
    reader: &Reader,
    tokens: &Tokens,
) -> Result<Option<fmt_odyssey::gui::Component>, String> {
    let options = reader.sub("options")?;
    let Some(name) = reader.text("component")? else {
        return match options {
            Some(_) => Err(reader.fail("`options` set up a component, and it has no `component`")),
            None => Ok(None),
        };
    };
    let kind = crate::components::named(&name).ok_or_else(|| {
        reader.fail(format!(
            "component {name:?} is none of {}",
            crate::components::names()
        ))
    })?;
    let mut read = Vec::new();
    for (key, value) in options.iter().flat_map(|options| options.table.iter()) {
        let value = (kind.read(key, value, tokens))
            .map_err(|why| reader.fail(format!("options: {why}")))?;
        read.push((key.to_string(), value));
    }
    Ok(Some(fmt_odyssey::gui::Component {
        name,
        options: read,
    }))
}

/// A field of a control in a layout file: its name, and how it reads into
/// the control's `Spec`. A field may read others beside it, as `text`
/// reads `strref` too.
pub struct Field {
    pub name: &'static str,
    read: fn(&Reader, &Tokens, &mut Spec) -> Result<(), String>,
}

/// A field read with another one (`Field::read`).
fn read_with_another(_: &Reader, _: &Tokens, _: &mut Spec) -> Result<(), String> {
    Ok(())
}

/// Every field of a control, in the order they are read. A new field is an
/// entry here, a field of `Spec` and what it changes in `change`.
/// docs/UI-LAYOUTS.md, "The fields of a control", names every one, which
/// the probe `layout_fields_documented` checks.
pub const FIELDS: &[Field] = &[
    Field {
        name: "tag",
        read: |reader, _, spec| {
            spec.tag = (reader.text("tag")?).ok_or(reader.fail("a control has no `tag`"))?;
            Ok(())
        },
    },
    Field {
        name: "kind",
        read: |reader, _, spec| {
            let Some(name) = reader.text("kind")? else {
                return Ok(());
            };
            spec.kind = Some(
                (KINDS.iter())
                    .find(|(known, _)| *known == name)
                    .map(|(_, kind)| *kind)
                    .ok_or_else(|| {
                        reader.fail(format!(
                            "kind {name:?} is none of {}",
                            KINDS.map(|(name, _)| name).join(", ")
                        ))
                    })?,
            );
            Ok(())
        },
    },
    Field {
        name: "text",
        read: |reader, _, spec| {
            spec.words = match (reader.text("text")?, reader.int("strref")?) {
                (Some(_), Some(_)) => return Err(reader.fail("`text` and `strref` are both given")),
                (Some(own), None) => Some(Words::Own(own)),
                (None, Some(n)) => Some(Words::Strref(
                    u32::try_from(n).map_err(|_| reader.fail("`strref` is below 0"))?,
                )),
                (None, None) => None,
            };
            Ok(())
        },
    },
    Field {
        name: "strref",
        read: read_with_another,
    },
    Field {
        name: "border",
        read: |reader, tokens, spec| border_at(reader, tokens, spec, 0),
    },
    Field {
        name: "hilight",
        read: |reader, tokens, spec| border_at(reader, tokens, spec, 1),
    },
    Field {
        name: "selected",
        read: |reader, tokens, spec| border_at(reader, tokens, spec, 2),
    },
    Field {
        name: "hilight_selected",
        read: |reader, tokens, spec| border_at(reader, tokens, spec, 3),
    },
    Field {
        name: "frames",
        read: |reader, tokens, spec| {
            spec.frames = frame_table(reader, tokens, "frames")?;
            Ok(())
        },
    },
    Field {
        name: "font",
        read: |reader, tokens, spec| {
            if let Some(name) = reader.text("font")? {
                spec.font = Some(tokens.font(&name).map_err(|why| reader.fail(why))?);
            }
            Ok(())
        },
    },
    Field {
        name: "part",
        read: |reader, _, spec| {
            spec.part = part(reader, "part")?;
            Ok(())
        },
    },
    Field {
        name: "parent",
        read: |reader, _, spec| {
            spec.parent = reader.text("parent")?;
            Ok(())
        },
    },
    Field {
        name: "left",
        read: |reader, _, spec| {
            spec.rect[0] = reader.int("left")?;
            Ok(())
        },
    },
    Field {
        name: "top",
        read: |reader, _, spec| {
            spec.rect[1] = reader.int("top")?;
            Ok(())
        },
    },
    Field {
        name: "width",
        read: |reader, _, spec| {
            spec.rect[2] = reader.int("width")?;
            Ok(())
        },
    },
    Field {
        name: "height",
        read: |reader, _, spec| {
            spec.rect[3] = reader.int("height")?;
            Ok(())
        },
    },
    Field {
        name: "remove",
        read: |reader, _, spec| {
            spec.remove = reader.flag("remove")?.unwrap_or(false);
            Ok(())
        },
    },
    Field {
        name: "align",
        read: |reader, _, spec| {
            spec.align = alignment(reader)?;
            Ok(())
        },
    },
    Field {
        name: "text_color",
        read: |reader, tokens, spec| {
            spec.text_color = reader.colour("text_color", tokens)?;
            Ok(())
        },
    },
    Field {
        name: "component",
        read: |reader, tokens, spec| {
            spec.component = component(reader, tokens)?;
            Ok(())
        },
    },
    Field {
        name: "options",
        read: read_with_another,
    },
    Field {
        name: "move_to",
        read: |reader, _, spec| {
            spec.move_to = move_to(reader)?;
            Ok(())
        },
    },
    Field {
        name: "looping",
        read: |reader, _, spec| {
            spec.looping = reader.flag("looping")?;
            Ok(())
        },
    },
    Field {
        name: "padding",
        read: |reader, _, spec| {
            spec.padding = reader.int("padding")?;
            Ok(())
        },
    },
    Field {
        name: "text_size",
        read: |reader, tokens, spec| {
            spec.own.text_size = match reader.number("text_size")? {
                Some(size) if !TEXT_SIZES.contains(&size) => {
                    return Err(reader.fail(format!(
                        "`text_size` is a share of the font's own size, from {} to {}",
                        TEXT_SIZES.start(),
                        TEXT_SIZES.end()
                    )));
                }
                Some(size) => Some(size),
                None => (reader.text("font")?).and_then(|font| tokens.font_size(&font)),
            };
            Ok(())
        },
    },
    Field {
        name: "lit_as",
        read: |reader, _, spec| {
            spec.own.lit_as_chosen = match reader.text("lit_as")?.as_deref() {
                None => None,
                Some("focused") => Some(false),
                Some("chosen") => Some(true),
                Some(other) => {
                    return Err(
                        reader.fail(format!("`lit_as` is {other:?}; it is focused or chosen"))
                    );
                }
            };
            Ok(())
        },
    },
    Field {
        name: "prompt",
        read: |reader, _, spec| {
            let prompt = reader.text("prompt")?;
            if let Some(prompt) = prompt
                .as_deref()
                .filter(|prompt| !crate::icons::is_chord(prompt))
            {
                return Err(reader.fail(format!(
                    "`prompt` is {prompt:?}, which names no pad button; a button is named as the settings name it, as South, LeftTrigger or LB+North"
                )));
            }
            spec.own.prompt = prompt;
            Ok(())
        },
    },
    Field {
        name: "lit_by",
        read: |reader, _, spec| {
            spec.own.lit_by = reader.tags("lit_by")?;
            Ok(())
        },
    },
    Field {
        name: "hint",
        read: |reader, _, spec| {
            spec.own.hint = reader.text("hint")?;
            Ok(())
        },
    },
    Field {
        name: "hint_color",
        read: |reader, tokens, spec| {
            spec.own.hint_color = reader.colour("hint_color", tokens)?;
            Ok(())
        },
    },
    Field {
        name: "pulse",
        read: |reader, _, spec| {
            spec.own.pulse = reader.flag("pulse")?;
            Ok(())
        },
    },
    Field {
        name: "bind_text",
        read: |reader, _, spec| {
            spec.own.bind_text = reader.text("bind_text")?;
            Ok(())
        },
    },
    Field {
        name: "bind_strref",
        read: |reader, _, spec| {
            spec.own.bind_strref = reader.text("bind_strref")?;
            Ok(())
        },
    },
    Field {
        name: "bind_progress",
        read: |reader, _, spec| {
            spec.own.bind_progress = reader.text("bind_progress")?;
            Ok(())
        },
    },
    Field {
        name: "bind_visible",
        read: |reader, _, spec| {
            spec.own.bind_visible = reader.text("bind_visible")?;
            Ok(())
        },
    },
    Field {
        name: "bind_color",
        read: |reader, _, spec| {
            spec.own.bind_color = reader.text("bind_color")?;
            Ok(())
        },
    },
    Field {
        name: "on_press",
        read: |reader, _, spec| {
            spec.own.on_press = reader.event("on_press")?;
            Ok(())
        },
    },
    Field {
        name: "on_right_click",
        read: |reader, _, spec| {
            spec.own.on_right_click = reader.event("on_right_click")?;
            Ok(())
        },
    },
    Field {
        name: "on_wheel_up",
        read: |reader, _, spec| {
            spec.own.on_wheel_up = reader.event("on_wheel_up")?;
            Ok(())
        },
    },
    Field {
        name: "on_wheel_down",
        read: |reader, _, spec| {
            spec.own.on_wheel_down = reader.event("on_wheel_down")?;
            Ok(())
        },
    },
    Field {
        name: "bind_icon",
        read: |reader, _, spec| {
            spec.own.bind_icon = reader.text("bind_icon")?;
            Ok(())
        },
    },
    Field {
        name: "bind_pos",
        read: |reader, _, spec| {
            spec.own.bind_pos = reader.text("bind_pos")?;
            Ok(())
        },
    },
    Field {
        name: "bind_size",
        read: |reader, _, spec| {
            spec.own.bind_size = reader.text("bind_size")?;
            Ok(())
        },
    },
    Field {
        name: "bind_edge",
        read: |reader, _, spec| {
            spec.own.bind_edge = reader.text("bind_edge")?;
            Ok(())
        },
    },
    Field {
        name: "bind_behind",
        read: |reader, _, spec| {
            spec.own.bind_behind = reader.text("bind_behind")?;
            Ok(())
        },
    },
    Field {
        name: "unhide",
        read: |reader, _, spec| {
            spec.own.unhide = reader.flag("unhide")?;
            Ok(())
        },
    },
    Field {
        name: "when_mode_active",
        read: |reader, _, spec| {
            let Some(item) = reader.item("when_mode_active") else {
                return Ok(());
            };
            spec.own.when_mode_active = match (item.as_bool(), item.as_str()) {
                (Some(true), _) => Some(String::new()),
                (Some(false), _) => None,
                (_, Some(mod_id)) => Some(crate::bus::normalize_mod_id(mod_id).ok_or(
                    reader.fail(format!("`when_mode_active` is {mod_id:?}, not a mod id")),
                )?),
                _ => {
                    return Err(reader.fail("`when_mode_active` is true, false or a mod id"));
                }
            };
            Ok(())
        },
    },
    Field {
        name: "alpha",
        read: |reader, _, spec| {
            let Some(item) = reader.item("alpha") else {
                return Ok(());
            };
            let alpha = (item.as_float().or(item.as_integer().map(|n| n as f64)))
                .filter(|alpha| (0.0..=1.0).contains(alpha))
                .ok_or(reader.fail("`alpha` is a number from 0 to 1"))?;
            spec.more.alpha = Some(alpha as f32);
            Ok(())
        },
    },
    Field {
        name: "value",
        read: |reader, _, spec| {
            let Some(item) = reader.item("value") else {
                return Ok(());
            };
            let numbers: Vec<i32> = (item.as_array().into_iter().flatten())
                .map(|n| n.as_integer().and_then(|n| i32::try_from(n).ok()))
                .collect::<Option<_>>()
                .unwrap_or(Vec::new());
            spec.more.value = match numbers[..] {
                [current, most] => Some((current, most)),
                _ => return Err(reader.fail("`value` is [current, largest], as [3, 10]")),
            };
            Ok(())
        },
    },
    Field {
        name: "color",
        read: |reader, tokens, spec| {
            spec.more.color = reader.colour("color", tokens)?;
            Ok(())
        },
    },
    Field {
        name: "left_scrollbar",
        read: |reader, _, spec| {
            spec.more.left_scrollbar = reader.flag("left_scrollbar")?;
            Ok(())
        },
    },
    Field {
        name: "start_from_left",
        read: |reader, _, spec| {
            spec.more.start_from_left = reader.flag("start_from_left")?;
            Ok(())
        },
    },
    Field {
        name: "thumb",
        read: |reader, _, spec| {
            spec.more.thumb = reader.text("thumb")?;
            Ok(())
        },
    },
    Field {
        name: "progress",
        read: |reader, tokens, spec| {
            spec.more.progress = frame_table(reader, tokens, "progress")?;
            Ok(())
        },
    },
    Field {
        name: "row_height",
        read: |reader, _, spec| {
            spec.more.row_height = reader.int("row_height")?;
            Ok(())
        },
    },
];

/// The frame table `key` of a control, if the file gives one.
fn frame_table(reader: &Reader, tokens: &Tokens, key: &str) -> Result<Option<BorderSpec>, String> {
    match reader.sub(key)? {
        Some(inner) => Ok(Some(border_spec(&inner, tokens)?)),
        None => Ok(None),
    }
}

/// The frame of `BORDERS` at `at`, if the file gives it.
fn border_at(reader: &Reader, tokens: &Tokens, spec: &mut Spec, at: usize) -> Result<(), String> {
    spec.borders[at] = frame_table(reader, tokens, BORDERS[at])?;
    Ok(())
}

fn control_spec(reader: &Reader, tokens: &Tokens) -> Result<Spec, String> {
    let names: Vec<&str> = FIELDS.iter().map(|field| field.name).collect();
    reader.known(&[&names])?;
    let mut spec = Spec::default();
    for field in FIELDS {
        (field.read)(reader, tokens, &mut spec)?;
    }
    Ok(spec)
}

fn controls(document: &DocumentMut, file: &str, tokens: &Tokens) -> Result<Vec<Spec>, String> {
    let tables = |key: &str| -> Result<Vec<&toml_edit::Table>, String> {
        match document.get(key) {
            None => Ok(Vec::new()),
            Some(item) => Ok(item
                .as_array_of_tables()
                .ok_or(format!("{file}: `{key}` is not written [[{key}]]"))?
                .iter()
                .collect()),
        }
    };
    // The controls and the repeats, in the order the file writes them.
    let mut written: Vec<(bool, &toml_edit::Table)> = (tables("control")?.into_iter())
        .map(|table| (false, table))
        .chain(tables("repeat")?.into_iter().map(|table| (true, table)))
        .collect();
    written.sort_by_key(|(_, table)| table.position().unwrap_or(isize::MAX));
    let mut specs: Vec<Spec> = Vec::new();
    let mut place = |table: &dyn TableLike, what: String| -> Result<(), String> {
        let reader = Reader { file, what, table };
        let spec = control_spec(&reader, tokens)?;
        if specs
            .iter()
            .any(|known| known.tag.eq_ignore_ascii_case(&spec.tag))
        {
            return Err(reader.fail("a second control has this tag"));
        }
        specs.push(spec);
        Ok(())
    };
    let (mut repeats, mut plain) = (0, 0);
    for (repeated, table) in written {
        if !repeated {
            plain += 1;
            let tag = table.get("tag").and_then(Item::as_str).unwrap_or("");
            let what = if tag.is_empty() {
                format!("control {plain}")
            } else {
                format!("control {tag}")
            };
            place(table, what)?;
            continue;
        }
        repeats += 1;
        let reader = Reader {
            file,
            what: format!("repeat {repeats}"),
            table,
        };
        for (copy, control) in repeat(&reader)? {
            let tag = control.get("tag").and_then(Item::as_str).unwrap_or("");
            place(
                &control,
                format!("control {tag} (repeat {repeats}, copy {copy})"),
            )?;
        }
    }
    Ok(specs)
}

const REPEAT_FIELDS: [&str; 4] = ["count", "step", "columns", "control"];

/// The most copies a `[[repeat]]` table writes out.
const MOST_REPEATS: i32 = 1024;

/// The controls a `[[repeat]]` table writes out (docs/UI.md, "Repeated
/// controls"): each of its controls `count` times, by copy, with `#` in
/// tags and links read as the copy's number, `left` and `top` moved by the
/// step, and a list of words read one to a copy.
fn repeat(reader: &Reader) -> Result<Vec<(usize, toml_edit::Table)>, String> {
    reader.known(&[&REPEAT_FIELDS])?;
    let count = reader
        .int("count")?
        .filter(|count| (1..=MOST_REPEATS).contains(count))
        .ok_or(reader.fail(format!("a repeat needs a `count` from 1 to {MOST_REPEATS}")))?
        as usize;
    let pair = |key: &str| -> Result<Option<[i32; 2]>, String> {
        let Some(item) = reader.item(key) else {
            return Ok(None);
        };
        let numbers: Vec<i32> = (item.as_array().into_iter().flatten())
            .map(|n| n.as_integer().and_then(|n| i32::try_from(n).ok()))
            .collect::<Option<_>>()
            .unwrap_or(Vec::new());
        match numbers[..] {
            [x, y] => Ok(Some([x, y])),
            _ => Err(reader.fail(format!("`{key}` is two whole numbers, as [0, 22]"))),
        }
    };
    let step = pair("step")?.unwrap_or([0, 0]);
    let columns = match reader.int("columns")? {
        None => None,
        Some(columns) if columns > 0 => Some(columns as usize),
        Some(_) => return Err(reader.fail("`columns` is 1 or more")),
    };
    let controls = reader
        .item("control")
        .and_then(Item::as_array_of_tables)
        .filter(|controls| !controls.is_empty())
        .ok_or(reader.fail("a repeat has its controls in [[repeat.control]] tables"))?;
    for control in controls {
        let tag = control.get("tag").and_then(Item::as_str).unwrap_or("");
        if !tag.contains('#') {
            return Err(reader.fail(format!(
                "control {tag:?}: a repeated control's tag has a `#`, which each copy writes as its number, as LBL_ROW#"
            )));
        }
        for (key, moves) in [("left", step[0]), ("top", step[1])] {
            if moves != 0 && control.get(key).is_none() {
                return Err(reader.fail(format!(
                    "control {tag}: the step moves `{key}`, so the control writes its `{key}`"
                )));
            }
        }
    }
    let mut out = Vec::new();
    for copy in 0..count {
        let (column, line) = match columns {
            Some(columns) => (copy % columns, copy / columns),
            None => (copy, copy),
        };
        let moved = [(step[0], column), (step[1], line)].map(|(step, times)| {
            i32::try_from(times)
                .ok()
                .and_then(|times| step.checked_mul(times))
        });
        let [Some(moved_left), Some(moved_top)] = moved else {
            return Err(reader.fail("the step moves the copies too far"));
        };
        let moved = [moved_left, moved_top];
        for control in controls {
            let mut table = control.clone();
            numbered(&mut table, copy);
            for (key, by) in [("left", moved[0]), ("top", moved[1])] {
                if let Some(at) = table.get(key).and_then(Item::as_integer) {
                    let at = (at.checked_add(i64::from(by)))
                        .ok_or(reader.fail("the step moves the copies too far"))?;
                    table.insert(key, toml_edit::value(at));
                }
            }
            for key in ["text", "strref"] {
                let Some(list) = table.get(key).and_then(Item::as_array) else {
                    continue;
                };
                if list.len() != count {
                    return Err(reader.fail(format!(
                        "control {}: `{key}` lists {} values, one for each of the {count} copies",
                        control.get("tag").and_then(Item::as_str).unwrap_or(""),
                        list.len()
                    )));
                }
                let one = list.get(copy).cloned().expect("one value a copy");
                table.insert(key, Item::Value(one));
            }
            out.push((copy, table));
        }
    }
    Ok(out)
}

/// Writes `#` as `copy` in the tags, bindings, and press actions of a repeated
/// control: its own, its parent's, its focus links', those that light it, and
/// any `bind_*` / `on_press` templates (expanded before `on_press` validation).
fn numbered(table: &mut toml_edit::Table, copy: usize) {
    let number = |item: &mut Item| {
        if let Some(text) = item.as_str().filter(|text| text.contains('#')) {
            *item = toml_edit::value(text.replace('#', &copy.to_string()));
        }
    };
    for key in [
        "tag",
        "parent",
        "bind_text",
        "bind_strref",
        "bind_visible",
        "bind_progress",
        "bind_color",
        "bind_icon",
        "bind_pos",
        "bind_size",
        "bind_edge",
        "bind_behind",
        "on_press",
        "on_right_click",
        "on_wheel_up",
        "on_wheel_down",
    ] {
        if let Some(item) = table.get_mut(key) {
            number(item);
        }
    }
    if let Some(item) = table.get_mut("lit_by") {
        number(item);
        if let Some(list) = item.as_array_mut() {
            for tag in list.iter_mut() {
                if let Some(text) = tag.as_str().filter(|text| text.contains('#')) {
                    *tag = text.replace('#', &copy.to_string()).into();
                }
            }
        }
    }
    if let Some(links) = table.get_mut("move_to").and_then(Item::as_table_like_mut) {
        for (_, link) in links.iter_mut() {
            if let Some(text) = link.as_str().filter(|text| text.contains('#')) {
                *link = toml_edit::value(text.replace('#', &copy.to_string()));
            }
        }
    }
}

/// The layout file `text`, named `file` in messages.
pub fn parse(file: &str, text: &str, tokens: &Tokens) -> Result<File, String> {
    let document: DocumentMut = text.parse().map_err(|error| format!("{file}: {error}"))?;
    let top = Reader {
        file,
        what: "the file".to_string(),
        table: document.as_table(),
    };
    top.known(&[&[
        "override", "layout", "frame", "dock", "root", "control", "repeat",
    ]])?;
    let controls = controls(&document, file, tokens)?;
    match (top.text("override")?, top.text("layout")?) {
        (Some(_), Some(_)) => Err(top.fail("`override` and `layout` are both given")),
        (None, None) => Err(top.fail(
            "it has neither `override = \"KOTOR LAYOUT\"` nor `layout = \"NAME\"` at its top",
        )),
        (Some(base), None) => {
            if top.item("root").is_some()
                || top.item("frame").is_some()
                || top.item("dock").is_some()
            {
                return Err(top.fail("an override has no `root`, `frame` or `dock`"));
            }
            Ok(File::Override { base, controls })
        }
        (None, Some(name)) => {
            let mut root = RootSpec {
                frame: FRAME,
                ..RootSpec::default()
            };
            if let Some(frame) = top.item("frame") {
                let numbers: Vec<i32> = frame
                    .as_array()
                    .map(|array| {
                        array
                            .iter()
                            .map(|n| n.as_integer().and_then(|n| i32::try_from(n).ok()))
                            .collect::<Option<_>>()
                            .unwrap_or(Vec::new())
                    })
                    .unwrap_or_else(Vec::new);
                root.frame = match numbers[..] {
                    [width, height] if width > 0 && height > 0 => [width, height],
                    _ => return Err(top.fail("`frame` is [width, height], as [800, 600]")),
                };
            }
            root.dock = match top.text("dock")?.as_deref() {
                None => None,
                Some("left") => Some(Dock::Left),
                Some(_) => return Err(top.fail("`dock` is \"left\"")),
            };
            if let Some(inner) = top.sub("root")? {
                inner.known(&[&["like", "border", "color"]])?;
                root.like = inner.text("like")?;
                root.color = inner.colour("color", tokens)?;
                if let Some(border) = inner.sub("border")? {
                    root.border = Some(border_spec(&border, tokens)?);
                }
            }
            Ok(File::Standalone {
                name,
                root,
                controls,
            })
        }
    }
}

/// The KOTOR layouts a file copies parts or its root from, read by name.
pub type Parts<'a> = dyn FnMut(&str) -> Result<Gui, String> + 'a;

fn border_of(base: Option<&Border>, spec: &BorderSpec) -> Border {
    let mut border = base.cloned().unwrap_or_else(Border::default);
    if let Some(corner) = &spec.corner {
        border.corner = corner.to_ascii_lowercase();
    }
    if let Some(edge) = &spec.edge {
        border.edge = edge.to_ascii_lowercase();
    }
    if let Some(fill) = &spec.fill {
        border.fill = fill.to_ascii_lowercase();
    }
    border.fill_style = spec.fill_style.unwrap_or(border.fill_style);
    border.dimension = spec.dimension.unwrap_or(border.dimension);
    border.inner_offset = spec.inner_offset.unwrap_or(border.inner_offset);
    border.inner_offset_y = spec.inner_offset_y.or(border.inner_offset_y);
    border.color = spec.color.or(border.color);
    border.pulsing = spec.pulsing.unwrap_or(border.pulsing);
    border
}

fn shift(control: &mut Control, dx: i32, dy: i32) {
    control.extent.left += dx;
    control.extent.top += dy;
    for inner in control
        .children
        .iter_mut()
        .chain(control.proto.as_deref_mut())
        .chain(control.scrollbar.as_deref_mut())
    {
        shift(inner, dx, dy);
    }
}

/// Makes a list box's row and scroll bar follow a change of its size from
/// `was`: the row as wide as the box less what it left before, and the
/// scroll bar as tall, kept as far from the box's right edge (or its left,
/// where it stood in the left half).
fn fit_inner(control: &mut Control, was: Rect) {
    let now = control.extent;
    let (wider, taller) = (now.width - was.width, now.height - was.height);
    if wider == 0 && taller == 0 {
        return;
    }
    if let Some(proto) = control.proto.as_deref_mut() {
        proto.extent.width = (proto.extent.width + wider).max(1);
    }
    if let Some(bar) = control.scrollbar.as_deref_mut() {
        let right = bar.extent.left + bar.extent.width / 2 > was.left + was.width / 2;
        if right {
            bar.extent.left += wider;
        }
        bar.extent.height = (bar.extent.height + taller).max(1);
    }
}

/// The control `tag` among `controls` or inside one of them, to change.
pub(crate) fn find_mut<'g>(controls: &'g mut [Control], tag: &str) -> Option<&'g mut Control> {
    for control in controls {
        if control.tag.eq_ignore_ascii_case(tag) {
            return Some(control);
        }
        if let Some(found) = find_mut(&mut control.children, tag) {
            return Some(found);
        }
    }
    None
}

/// Takes the control `tag` out of `controls` (or out of one of their
/// children), and returns its id and the ids of the controls inside it.
fn take(controls: &mut Vec<Control>, tag: &str) -> Option<Vec<i32>> {
    fn ids(control: &Control, into: &mut Vec<i32>) {
        into.push(control.id);
        for inner in control
            .children
            .iter()
            .chain(control.proto.as_deref())
            .chain(control.scrollbar.as_deref())
        {
            ids(inner, into);
        }
    }
    if let Some(at) = controls
        .iter()
        .position(|control| control.tag.eq_ignore_ascii_case(tag))
    {
        let mut taken = Vec::new();
        ids(&controls.remove(at), &mut taken);
        return Some(taken);
    }
    controls
        .iter_mut()
        .find_map(|control| take(&mut control.children, tag))
}

fn forget_links(controls: &mut [Control], id: i32) {
    for control in controls {
        if let Some(links) = control.moveto.as_mut() {
            for link in [
                &mut links.up,
                &mut links.down,
                &mut links.left,
                &mut links.right,
            ] {
                if *link == id {
                    *link = -1;
                }
            }
        }
        forget_links(&mut control.children, id);
    }
}

fn renumber(control: &mut Control, next: &mut i32, parent: i32) {
    control.id = *next;
    control.parent = parent;
    *next += 1;
    control.moveto = None;
    let own = control.id;
    for inner in control
        .children
        .iter_mut()
        .chain(control.proto.as_deref_mut())
        .chain(control.scrollbar.as_deref_mut())
    {
        renumber(inner, next, own);
    }
}

fn next_id(controls: &[Control]) -> i32 {
    fn highest(controls: &[Control]) -> i32 {
        controls
            .iter()
            .map(|control| {
                highest(&control.children)
                    .max(control.id)
                    .max(control.proto.as_deref().map_or(-1, |proto| proto.id))
                    .max(control.scrollbar.as_deref().map_or(-1, |bar| bar.id))
            })
            .max()
            .unwrap_or(-1)
    }
    highest(controls) + 1
}

fn tags_of(gui: &Gui) -> String {
    let tags: Vec<&str> = gui.walk().map(|control| control.tag.as_str()).collect();
    let shown = tags.iter().take(24).copied().collect::<Vec<_>>().join(", ");
    if tags.len() > 24 {
        format!("{shown}, and {} more", tags.len() - 24)
    } else {
        shown
    }
}

/// The changes `spec` makes to `control`.
fn change(control: &mut Control, spec: &Spec, words: &dyn Fn(&str) -> Vec<u8>) {
    let [left, top, width, height] = spec.rect;
    let (dx, dy) = (
        left.map_or(0, |left| left - control.extent.left),
        top.map_or(0, |top| top - control.extent.top),
    );
    if dx != 0 || dy != 0 {
        shift(control, dx, dy);
    }
    let was = control.extent;
    control.extent.width = width.unwrap_or(was.width);
    control.extent.height = height.unwrap_or(was.height);
    fit_inner(control, was);
    if let Some(kind) = spec.kind {
        control.kind = kind;
    }
    for (at, slot) in [
        &mut control.border,
        &mut control.hilight,
        &mut control.selected,
        &mut control.hilight_selected,
    ]
    .into_iter()
    .enumerate()
    {
        if let (Some(frame), Some(every)) = (slot.as_ref(), &spec.frames) {
            *slot = Some(border_of(Some(frame), every));
        }
        if let Some(border) = &spec.borders[at] {
            *slot = Some(border_of(slot.as_ref(), border));
        }
    }
    if spec.words.is_some()
        || spec.font.is_some()
        || spec.align.is_some()
        || spec.text_color.is_some()
    {
        let text = control.text.get_or_insert_with(|| Text {
            alignment: align::CENTRE | align::MIDDLE,
            ..Text::default()
        });
        match &spec.words {
            Some(Words::Own(own)) => {
                text.text = words(own);
                text.strref = None;
            }
            Some(Words::Strref(n)) => {
                text.text = Vec::new();
                text.strref = Some(*n);
            }
            None => {}
        }
        if let Some(font) = &spec.font {
            text.font = font.clone();
        }
        text.alignment = spec.align.unwrap_or(text.alignment);
        text.color = spec.text_color.or(text.color);
    }
    let (own, wanted) = (&mut control.own, &spec.own);
    own.text_size = wanted.text_size.or(own.text_size);
    if let Some(tags) = &wanted.lit_by {
        own.lit_by = tags.clone();
    }
    own.lit_as_chosen = wanted.lit_as_chosen.unwrap_or(own.lit_as_chosen);
    if let Some(hint) = &wanted.hint {
        own.hint = Some(words(hint));
    }
    own.hint_color = wanted.hint_color.or(own.hint_color);
    own.prompt = wanted.prompt.clone().or(own.prompt.take());
    own.pulse = wanted.pulse.or(own.pulse);
    own.bind_text = wanted.bind_text.clone().or(own.bind_text.take());
    own.bind_strref = wanted.bind_strref.clone().or(own.bind_strref.take());
    own.bind_progress = wanted.bind_progress.clone().or(own.bind_progress.take());
    own.bind_visible = wanted.bind_visible.clone().or(own.bind_visible.take());
    own.bind_color = wanted.bind_color.clone().or(own.bind_color.take());
    own.on_press = wanted.on_press.clone().or(own.on_press.take());
    own.bind_icon = wanted.bind_icon.clone().or(own.bind_icon.take());
    own.bind_pos = wanted.bind_pos.clone().or(own.bind_pos.take());
    own.bind_size = wanted.bind_size.clone().or(own.bind_size.take());
    own.bind_edge = wanted.bind_edge.clone().or(own.bind_edge.take());
    own.bind_behind = wanted.bind_behind.clone().or(own.bind_behind.take());
    own.on_right_click = (wanted.on_right_click.clone()).or(own.on_right_click.take());
    own.on_wheel_up = wanted.on_wheel_up.clone().or(own.on_wheel_up.take());
    own.on_wheel_down = wanted.on_wheel_down.clone().or(own.on_wheel_down.take());
    own.unhide = wanted.unhide.unwrap_or(own.unhide);
    own.when_mode_active = (wanted.when_mode_active.clone()).or(own.when_mode_active.take());
    control.looping = spec.looping.unwrap_or(control.looping);
    control.padding = spec.padding.unwrap_or(control.padding);
    if let Some(component) = &spec.component {
        control.component = Some(Box::new(component.clone()));
    }
    let more = &spec.more;
    control.color = more.color.or(control.color);
    control.alpha = more.alpha.or(control.alpha);
    control.left_scrollbar = more.left_scrollbar.unwrap_or(control.left_scrollbar);
    control.start_from_left = more.start_from_left.or(control.start_from_left);
    control.value = more.value.or(control.value);
    if let Some(thumb) = &more.thumb {
        let image = control.thumb.get_or_insert_with(Image::default);
        image.image = thumb.to_ascii_lowercase();
    }
    if let Some(progress) = &more.progress {
        control.progress = Some(border_of(control.progress.as_ref(), progress));
    }
    if let (Some(height), Some(proto)) = (more.row_height, control.proto.as_deref_mut()) {
        proto.extent.height = height;
    }
}

/// Where a new control goes: the layout's own controls, or the children of
/// the control `parent`.
fn container<'g>(gui: &'g mut Gui, parent: Option<&str>) -> Result<&'g mut Vec<Control>, String> {
    let Some(tag) = parent else {
        return Ok(&mut gui.controls);
    };
    if gui.find(tag).is_none() {
        return Err(format!(
            "its parent {tag:?} is not in the layout; its controls are {}",
            tags_of(gui)
        ));
    }
    Ok(&mut find_mut(&mut gui.controls, tag)
        .expect("it was found")
        .children)
}

struct Context<'a, 'p> {
    file: &'a str,
    tokens_font: String,
    parts: &'a mut Parts<'p>,
    loaded: BTreeMap<String, Gui>,
}

impl Context<'_, '_> {
    fn part(&mut self, (layout, tag): &(String, String)) -> Result<Control, String> {
        if !self.loaded.contains_key(layout) {
            let gui = (self.parts)(layout).map_err(|why| format!("part {layout}:{tag}: {why}"))?;
            self.loaded.insert(layout.clone(), gui);
        }
        let gui = &self.loaded[layout];
        gui.find(tag).cloned().ok_or_else(|| {
            format!(
                "part {layout}:{tag}: the layout has no control {tag}; its controls are {}",
                tags_of(gui)
            )
        })
    }
}

/// Puts the changes and the new controls `specs` give into `gui`.
fn apply_controls(gui: &mut Gui, specs: &[Spec], context: &mut Context) -> Result<(), String> {
    let words = |own: &str| crate::strings::bytes(own);
    let mut links: Vec<(String, [Option<Option<String>>; 4])> = Vec::new();
    let mut added_tags = std::collections::BTreeSet::new();
    let file = context.file;
    for spec in specs {
        let why = |what: String| format!("{file}: control {}: {what}", spec.tag);
        if spec.remove {
            let ids = take(&mut gui.controls, &spec.tag).ok_or_else(|| {
                why(format!(
                    "the layout has no such control to remove; its controls are {}",
                    tags_of(gui)
                ))
            })?;
            for id in ids {
                forget_links(&mut gui.controls, id);
            }
            continue;
        }
        if gui.find(&spec.tag).is_some() {
            if spec.part.is_some() {
                return Err(why(
                    "the layout has this control already, and a `part` is for a new one".into(),
                ));
            }
            let control = find_mut(&mut gui.controls, &spec.tag).expect("it was found");
            if !added_tags.contains(&spec.tag) {
                control.own.patched_existing = true;
            }
            change(control, spec, &words);
        } else {
            added_tags.insert(spec.tag.clone());
            if spec.kind.is_none() && spec.part.is_none() {
                return Err(why(format!(
                    "no such control, and a new one needs a `kind` or a `part`; the controls are {}",
                    tags_of(gui)
                )));
            }
            let mut control = match &spec.part {
                Some(part) => context.part(part).map_err(&why)?,
                None => Control {
                    parent: -1,
                    ..Control::default()
                },
            };
            let mut next = next_id(&gui.controls);
            renumber(&mut control, &mut next, -1);
            control.tag = spec.tag.clone();
            control.parent = -1;
            if spec.part.is_none() {
                control.extent = Rect {
                    left: 0,
                    top: 0,
                    width: 100,
                    height: 30,
                };
            }
            let rect = spec.rect;
            let at = Rect {
                left: rect[0].unwrap_or(control.extent.left),
                top: rect[1].unwrap_or(control.extent.top),
                ..control.extent
            };
            let (dx, dy) = (at.left - control.extent.left, at.top - control.extent.top);
            shift(&mut control, dx, dy);
            let mut rest = spec.clone();
            rest.rect = [None, None, rect[2], rect[3]];
            if control.text.is_none() && spec.words.is_some() && spec.font.is_none() {
                rest.font = Some(context.tokens_font.clone());
            }
            change(&mut control, &rest, &words);
            if let Some(parent) = spec.parent.as_deref().and_then(|tag| gui.find(tag)) {
                control.parent = parent.id;
            }
            container(gui, spec.parent.as_deref())
                .map_err(&why)?
                .push(control);
        }
        if let Some(to) = &spec.move_to {
            links.push((spec.tag.clone(), to.clone()));
        }
    }
    for spec in specs {
        let mut lit_by = spec.own.lit_by.iter().flatten();
        if let Some(other) = lit_by.find(|other| gui.find(other).is_none()) {
            return Err(format!(
                "{}: control {}: lit_by names {other}, which is not in the layout; its controls are {}",
                context.file,
                spec.tag,
                tags_of(gui)
            ));
        }
    }
    for (tag, to) in links {
        let mut ids = [None; 4];
        for (at, link) in to.iter().enumerate() {
            ids[at] = match link {
                None => None,
                Some(None) => Some(-1),
                Some(Some(other)) => Some(
                    gui.find(other)
                        .map(|control| control.id)
                        .ok_or_else(|| {
                            format!(
                                "{}: control {tag}: move_to leads to {other}, which is not in the layout; its controls are {}",
                                context.file,
                                tags_of(gui)
                            )
                        })?,
                ),
            };
        }
        let Some(control) = find_mut(&mut gui.controls, &tag) else {
            return Err(format!(
                "{}: control {tag}: it has a move_to, but a later control removes it or its parent",
                context.file
            ));
        };
        let old = control.moveto.unwrap_or(MoveTo {
            up: -1,
            down: -1,
            left: -1,
            right: -1,
        });
        control.moveto = Some(MoveTo {
            up: ids[0].unwrap_or(old.up),
            down: ids[1].unwrap_or(old.down),
            left: ids[2].unwrap_or(old.left),
            right: ids[3].unwrap_or(old.right),
        });
    }
    Ok(())
}

/// The override `file` applied to `gui`, KOTOR's layout.
pub fn apply_override(
    gui: &mut Gui,
    layout: &str,
    name: &str,
    file: &File,
    tokens: &Tokens,
    parts: &mut Parts,
) -> Result<(), String> {
    let File::Override { base, controls } = file else {
        return Err(format!("{name}: a standalone layout, not an override"));
    };
    if !base.eq_ignore_ascii_case(layout) {
        return Err(format!(
            "{name}: it overrides {base}, and a file is named for the layout it overrides ({layout})"
        ));
    }
    let mut context = Context {
        file: name,
        tokens_font: tokens.font("font.body")?,
        parts,
        loaded: BTreeMap::new(),
    };
    apply_controls(gui, controls, &mut context)
}

/// The layout a standalone `file` builds.
pub fn standalone_gui(
    name: &str,
    file: &File,
    tokens: &Tokens,
    parts: &mut Parts,
) -> Result<Gui, String> {
    let File::Standalone {
        name: layout,
        root,
        controls,
    } = file
    else {
        return Err(format!("{name}: an override, not a standalone layout"));
    };
    let mut gui = Gui {
        tag: layout.clone(),
        extent: Rect {
            left: 0,
            top: 0,
            width: root.frame[0],
            height: root.frame[1],
        },
        border: None,
        color: root.color,
        alpha: None,
        controls: Vec::new(),
        unread: Vec::new(),
    };
    let mut context = Context {
        file: name,
        tokens_font: tokens.font("font.body")?,
        parts,
        loaded: BTreeMap::new(),
    };
    if let Some(like) = &root.like {
        let base =
            (context.parts)(like).map_err(|why| format!("{name}: root like {like}: {why}"))?;
        gui.border = base.border.clone();
        gui.color = root.color.or(base.color);
        gui.alpha = base.alpha;
    }
    if let Some(border) = &root.border {
        gui.border = Some(border_of(gui.border.as_ref(), border));
    }
    apply_controls(&mut gui, controls, &mut context)?;
    Ok(gui)
}

/// The text of a layout file written from KOTOR's layout `gui`, so that its
/// controls can be copied and changed. It holds names and numbers only: a
/// control's own words are left out, and its talk table line is kept.
pub fn export(gui: &Gui, name: &str) -> String {
    use std::fmt::Write;
    let mut out = format!(
        "# KOTOR's {name}, written out as a standalone layout.\nlayout = \"{name}_copy\"\nframe = [{}, {}]\n",
        gui.frame().0,
        gui.frame().1
    );
    let border = |out: &mut String, key: &str, border: &Border| {
        let _ = writeln!(
            out,
            "{key} = {{ corner = {:?}, edge = {:?}, fill = {:?}, fill_style = {}, dimension = {}, inner_offset = {} }}",
            border.corner,
            border.edge,
            border.fill,
            border.fill_style,
            border.dimension,
            border.inner_offset
        );
    };
    for control in gui.walk() {
        let _ = write!(out, "\n[[control]]\ntag = {:?}\n", control.tag);
        if let Some(kind) = kind_name(control.kind) {
            let _ = writeln!(out, "kind = {kind:?}");
        }
        let Rect {
            left,
            top,
            width,
            height,
        } = control.extent;
        let _ = writeln!(
            out,
            "left = {left}\ntop = {top}\nwidth = {width}\nheight = {height}"
        );
        if let Some(text) = &control.text {
            if !text.font.is_empty() {
                let _ = writeln!(out, "font = {:?}", text.font);
            }
            if let Some(strref) = text.strref {
                let _ = writeln!(out, "strref = {strref}");
            }
        }
        for (key, slot) in BORDERS.into_iter().zip([
            &control.border,
            &control.hilight,
            &control.selected,
            &control.hilight_selected,
        ]) {
            if let Some(slot) = slot {
                border(&mut out, key, slot);
            }
        }
    }
    out
}

/// Which layouts the screens shown are drawn from, in words for the
/// catalogue's status bar: a standalone layout, an override that is applied,
/// an override that is off, or KOTOR's layouts as they are.
pub fn describe<'a>(layouts: impl Iterator<Item = &'a str>, on: bool) -> String {
    let mut said: Vec<String> = Vec::new();
    for name in layouts {
        let line = if let Some(own) = name.strip_prefix(PREFIX) {
            format!("kjk's {own}")
        } else if !override_path(name).is_file() {
            continue;
        } else if on {
            format!("kjk's override of {name}")
        } else {
            format!("KOTOR's {name}, override off")
        };
        if !said.contains(&line) {
            said.push(line);
        }
    }
    if said.is_empty() {
        "KOTOR's".to_string()
    } else {
        said.join(", ")
    }
}

/// Reads a layout file from `path`.
pub fn read(path: &Path, tokens: &Tokens) -> Result<File, String> {
    let name = path
        .file_name()
        .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
    let text = std::fs::read_to_string(path).map_err(|error| format!("{name}: {error}"))?;
    parse(&name, &text, tokens)
}

/// Returns the list of field names explicitly written by `spec` (for exact
/// field-level conflict tracking across mod layout layers).
pub fn written_fields(spec: &Spec) -> Vec<&'static str> {
    let mut fields = Vec::new();
    if spec.remove {
        fields.push("remove");
    }
    if spec.kind.is_some() {
        fields.push("kind");
    }
    if spec.part.is_some() {
        fields.push("part");
    }
    if spec.parent.is_some() {
        fields.push("parent");
    }
    for (slot, name) in spec.rect.iter().zip(["left", "top", "width", "height"]) {
        if slot.is_some() {
            fields.push(name);
        }
    }
    if spec.words.is_some() {
        fields.push("text");
    }
    if spec.font.is_some() {
        fields.push("font");
    }
    if spec.align.is_some() {
        fields.push("align");
    }
    if spec.text_color.is_some() {
        fields.push("text_color");
    }
    for (slot, name) in
        spec.borders
            .iter()
            .zip(["border", "hilight", "selected", "hilight_selected"])
    {
        if slot.is_some() {
            fields.push(name);
        }
    }
    if spec.frames.is_some() {
        fields.push("frames");
    }
    if spec.component.is_some() {
        fields.push("component");
    }
    if spec.move_to.is_some() {
        fields.push("move_to");
    }
    if spec.looping.is_some() {
        fields.push("looping");
    }
    if spec.padding.is_some() {
        fields.push("padding");
    }
    if spec.own.text_size.is_some() {
        fields.push("text_size");
    }
    if spec.own.lit_by.is_some() {
        fields.push("lit_by");
    }
    if spec.own.lit_as_chosen.is_some() {
        fields.push("lit_as_chosen");
    }
    if spec.own.hint.is_some() {
        fields.push("hint");
    }
    if spec.own.hint_color.is_some() {
        fields.push("hint_color");
    }
    if spec.own.prompt.is_some() {
        fields.push("prompt");
    }
    if spec.own.pulse.is_some() {
        fields.push("pulse");
    }
    if spec.own.bind_text.is_some() {
        fields.push("bind_text");
    }
    if spec.own.bind_strref.is_some() {
        fields.push("bind_strref");
    }
    if spec.own.bind_progress.is_some() {
        fields.push("bind_progress");
    }
    if spec.own.bind_visible.is_some() {
        fields.push("bind_visible");
    }
    if spec.own.bind_color.is_some() {
        fields.push("bind_color");
    }
    if spec.own.on_press.is_some() {
        fields.push("on_press");
    }
    for (name, written) in [
        ("bind_icon", spec.own.bind_icon.is_some()),
        ("bind_pos", spec.own.bind_pos.is_some()),
        ("bind_size", spec.own.bind_size.is_some()),
        ("bind_edge", spec.own.bind_edge.is_some()),
        ("bind_behind", spec.own.bind_behind.is_some()),
        ("on_right_click", spec.own.on_right_click.is_some()),
        ("on_wheel_up", spec.own.on_wheel_up.is_some()),
        ("on_wheel_down", spec.own.on_wheel_down.is_some()),
        ("unhide", spec.own.unhide.is_some()),
        ("when_mode_active", spec.own.when_mode_active.is_some()),
    ] {
        if written {
            fields.push(name);
        }
    }
    if spec.more.color.is_some() {
        fields.push("color");
    }
    if spec.more.alpha.is_some() {
        fields.push("alpha");
    }
    if spec.more.left_scrollbar.is_some() {
        fields.push("left_scrollbar");
    }
    if spec.more.start_from_left.is_some() {
        fields.push("start_from_left");
    }
    if spec.more.value.is_some() {
        fields.push("value");
    }
    if spec.more.thumb.is_some() {
        fields.push("thumb");
    }
    if spec.more.progress.is_some() {
        fields.push("progress");
    }
    if spec.more.row_height.is_some() {
        fields.push("row_height");
    }
    fields
}

/// Layers enabled mods' `ui/<layout>.toml` override files onto `gui` in
/// ascending profile load order.
///
/// Each mod file is parsed and applied to a cloned working `Gui` so a
/// malformed mod file (or a delete-then-edit error) is isolated into `errors`
/// and never drops the screen or corrupts earlier valid layers. Disjoint field
/// edits on the same control compose cleanly; overlapping `(tag, field)` writes
/// record a [`LayoutConflict`] naming both mods (last mod wins).
pub fn apply_mod_layers(
    gui: &mut Gui,
    layout: &str,
    layers: &[(&str, &Path)],
    tokens: &Tokens,
    parts: &mut Parts,
) -> (Vec<LayoutConflict>, Vec<LayoutError>) {
    let mut parsed = Vec::new();
    let mut errors = Vec::new();
    for &(mod_id, path) in layers {
        let label = format!("{mod_id}/ui/{}.toml", layout.to_ascii_lowercase());
        let file = match std::fs::read_to_string(path)
            .map_err(|err| format!("{label}: {err}"))
            .and_then(|text| parse(&label, &text, tokens))
        {
            Ok(file) => file,
            Err(message) => {
                errors.push(LayoutError {
                    mod_id: mod_id.to_string(),
                    file: label,
                    control: None,
                    message,
                });
                continue;
            }
        };
        if !matches!(file, File::Override { .. }) {
            errors.push(LayoutError {
                mod_id: mod_id.to_string(),
                file: label,
                control: None,
                message: "expected an override layout (`override = ...`), not a standalone layout"
                    .to_string(),
            });
            continue;
        }
        parsed.push((mod_id, label, file));
    }
    let refs: Vec<(&str, &str, &File)> = parsed
        .iter()
        .map(|(id, label, file)| (*id, label.as_str(), file))
        .collect();
    let (conflicts, mut apply_errors) = apply_parsed_mod_layers(gui, layout, &refs, tokens, parts);
    errors.append(&mut apply_errors);
    (conflicts, errors)
}

/// Applies pre-parsed `File::Override` mod layers onto `gui` in ascending
/// precedence, isolating malformed layers and recording field-level conflicts.
pub(crate) fn apply_parsed_mod_layers(
    gui: &mut Gui,
    layout: &str,
    layers: &[(&str, &str, &File)],
    tokens: &Tokens,
    parts: &mut Parts,
) -> (Vec<LayoutConflict>, Vec<LayoutError>) {
    let mut owners: BTreeMap<(String, &'static str), String> = BTreeMap::new();
    let mut conflicts = Vec::new();
    let mut errors = Vec::new();

    for &(mod_id, label, file) in layers {
        let File::Override { ref controls, .. } = *file else {
            continue;
        };

        let mut candidate = gui.clone();
        if let Err(message) = apply_override(&mut candidate, layout, label, file, tokens, parts) {
            let control = controls
                .iter()
                .find(|spec| message.contains(&spec.tag))
                .map(|spec| spec.tag.clone());
            errors.push(LayoutError {
                mod_id: mod_id.to_string(),
                file: label.to_string(),
                control,
                message,
            });
            continue;
        }

        // Layer succeeded: commit to `gui` and record field ownership/conflicts.
        *gui = candidate;
        for spec in controls {
            let tag_lower = spec.tag.to_ascii_lowercase();
            for field in written_fields(spec) {
                if let Some(earlier) = owners.insert((tag_lower.clone(), field), mod_id.to_string())
                    && earlier != mod_id
                {
                    conflicts.push(LayoutConflict {
                        layout: layout.to_ascii_lowercase(),
                        tag: spec.tag.clone(),
                        field: field.to_string(),
                        earlier_mod: earlier,
                        winner_mod: mod_id.to_string(),
                    });
                }
            }
        }
    }

    (conflicts, errors)
}

/// The tags a `[[repeat]]` writes for one of its controls, named as the
/// file names it: `Numbered::new("SLI_ROW#", 10)` is `SLI_ROW0` to
/// `SLI_ROW9`. A screen keeps one for each repeated control in place of a
/// list of its tags.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Numbered {
    pub tag: &'static str,
    pub count: usize,
}

impl Numbered {
    pub const fn new(tag: &'static str, count: usize) -> Numbered {
        Numbered { tag, count }
    }

    /// The tag of copy `copy`, from 0.
    pub fn tag(self, copy: usize) -> &'static str {
        static TAGS: std::sync::Mutex<BTreeMap<(&str, usize), &str>> =
            std::sync::Mutex::new(BTreeMap::new());
        let mut tags = TAGS
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        tags.entry((self.tag, copy))
            .or_insert_with(|| Box::leak(self.tag.replace('#', &copy.to_string()).into()))
    }

    /// Every copy's tag, in order.
    pub fn tags(self) -> impl Iterator<Item = &'static str> {
        (0..self.count).map(move |copy| self.tag(copy))
    }

    /// Which copy `tag` is, if it is one.
    pub fn copy(self, tag: &str) -> Option<usize> {
        let (before, after) = self.tag.split_once('#')?;
        let number = tag
            .get(..before.len())
            .filter(|start| start.eq_ignore_ascii_case(before))
            .and(tag.get(before.len()..tag.len().checked_sub(after.len())?))
            .filter(|_| {
                tag.get(tag.len() - after.len()..)
                    .is_some_and(|end| end.eq_ignore_ascii_case(after))
            })?;
        let copy: usize = number
            .bytes()
            .all(|digit| digit.is_ascii_digit())
            .then(|| number.parse().ok())
            .flatten()?;
        (copy < self.count && number == copy.to_string()).then_some(copy)
    }
}

/// Which copy of a repeat `tag` is, and which of the repeat's `controls`
/// it is a copy of: `SLI_ROW3` is `(3, 1)` in `[LBL_ROW#, SLI_ROW#]`.
pub fn copy_of(tag: &str, controls: &[Numbered]) -> Option<(usize, usize)> {
    controls
        .iter()
        .enumerate()
        .find_map(|(which, control)| Some((control.copy(tag)?, which)))
}
