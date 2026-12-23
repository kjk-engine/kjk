//! The Heat and the Eyes window and their commands, `heat set` and `eyes set`:
//! the numbers of the tables `[heat]` and `[eyes]` in the area's look file
//! (`docs/WEATHER-AND-FOG.md`), changed in the drawn scene at once.
//!
//! Both tables stand in one file, so the windows share one draft of it. It is
//! kept until it is saved as `looks/<module>.toml` in the project. When the
//! file came from another mod, the project gets a copy of it.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use bevy::prelude::*;
use bevy_egui::egui;
use kjk_game::look_file::{Look, number};
use kjk_game::scene::ActiveScenes;
use kjk_game::temporal::Temporal;
use toml_edit::{DocumentMut, Item, Table};

use crate::state::EditorState;

/// A number: the key, the label, what it does, the value without the key, and
/// the least and the most that the game takes.
type Number = (&'static str, &'static str, &'static str, f32, [f32; 2]);

/// A table of the look file with a window of its own.
pub(crate) struct Part {
    /// The table's name, which its commands begin with.
    key: &'static str,
    title: &'static str,
    /// What the window says in an area without the table.
    none: &'static str,
    /// The numbers that a new table gets.
    first: &'static [(&'static str, f64)],
    /// What the window says of the view under MSAA, and of any view.
    msaa: Option<&'static str>,
    view: Option<&'static str>,
    numbers: &'static [Number],
}

pub(crate) const HEAT: Part = Part {
    key: "heat",
    title: "Heat",
    none: "This area has no hot air.",
    first: &[("hotter_by", 25.0)],
    msaa: Some("This view cannot show the heat. Start Studio with KJK_AA=taa to see it."),
    view: None,
    numbers: &HEAT_NUMBERS,
};

pub(crate) const EYES: Part = Part {
    key: "eyes",
    title: "Eyes",
    none: "In this area, the picture does not adapt to the light.",
    first: &[("adapt", 1.0)],
    msaa: None,
    view: Some("In this view, people get paler in the sun. In the game they keep their colours."),
    numbers: &EYES_NUMBERS,
};

const EYES_NUMBERS: [Number; 5] = [
    (
        "darkest",
        "Darkest",
        "The eyes get used to nothing darker than this. It is linear light, where 1 is white.",
        0.02,
        [0.0005, 4.0],
    ),
    (
        "brightest",
        "Brightest",
        "The eyes get used to nothing brighter than this. In a place this bright, the settled picture is the same as without the eyes.",
        0.23,
        [0.001, 16.0],
    ),
    (
        "adapt",
        "Adapting",
        "How strongly the picture follows the eyes. It sets how blinding a step into the sun is, and how dark a step into the shade.",
        1.0,
        [0.0, 3.0],
    ),
    (
        "glare",
        "Glare",
        "How strongly the suns and sunlit walls glare. 0 turns the glare off.",
        0.0,
        [0.0, 4.0],
    ),
    (
        "bleach",
        "Bleaching",
        "How strongly sunlit walls and ground lose their colour. 0 turns this off.",
        0.0,
        [0.0, 2.0],
    ),
];

const HEAT_NUMBERS: [Number; 6] = [
    (
        "hotter_by",
        "Warmth",
        "How many degrees Celsius hotter sunlit ground is than the air. The waves, their speed and the mirage follow from it.",
        25.0,
        [0.0, 60.0],
    ),
    (
        "strength",
        "Waves",
        "How strongly the waves are exaggerated. 0 turns the heat off.",
        1.0,
        [0.0, 4.0],
    ),
    (
        "mirage",
        "Mirage",
        "How strongly the mirage is exaggerated. 1 shows it only where a real one could be, and 0 turns it off.",
        1.0,
        [0.0, 20.0],
    ),
    (
        "height_m",
        "Height",
        "How high the hot air stands, in metres.",
        1.5,
        [0.2, 10.0],
    ),
    (
        "wave_m",
        "Wave width",
        "How wide a wave is 20 metres away, in metres.",
        1.1,
        [0.1, 10.0],
    ),
    (
        "start_m",
        "Starts at",
        "Nothing wavers nearer than this, in metres.",
        8.0,
        [2.0, 200.0],
    ),
];

pub(crate) struct Draft {
    /// The module it is of. Another module drawn lets the draft go.
    module: String,
    document: DocumentMut,
    /// The text last read or saved, and the file it stands in.
    saved: String,
    path: Option<PathBuf>,
    written: Option<SystemTime>,
    /// The drawn scene has not taken the last change yet.
    fresh: bool,
    /// The view's anti-aliasing lets it draw the heat (`game_heat`).
    drawable: bool,
}

impl Draft {
    pub(crate) fn unsaved(&self) -> bool {
        self.document.to_string() != self.saved
    }

    fn table(&self, part: &Part) -> Option<&Table> {
        self.document.get(part.key)?.as_table()
    }
}

fn written(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

fn draft(state: &mut EditorState) -> Result<&mut Draft, String> {
    let module = state.editor.project.module.to_ascii_lowercase();
    // A file that somebody else changed is read again, unless that would lose
    // changes.
    let keep = (state.look_draft.as_ref()).is_some_and(|draft| {
        draft.module == module
            && (draft.unsaved() || draft.path.as_deref().and_then(written) == draft.written)
    });
    if !keep {
        let data = state.area_data.clone().ok_or("No area is drawn yet.")?;
        let mods: Vec<&Path> = data.mod_dirs().collect();
        let path = (mods.into_iter().rev())
            .map(|root| root.join("looks").join(format!("{module}.toml")))
            .find(|path| path.is_file());
        let saved = path.as_deref().map_or(Ok(String::new()), |path| {
            std::fs::read_to_string(path).map_err(|error| format!("{}: {error}", path.display()))
        })?;
        let document = saved
            .parse::<DocumentMut>()
            .map_err(|error| error.to_string())?;
        state.look_draft = Some(Draft {
            module,
            document,
            saved,
            written: path.as_deref().and_then(written),
            path,
            fresh: false,
            drawable: true,
        });
    }
    (state.look_draft.as_mut()).ok_or_else(|| "No look file is open.".into())
}

/// Sets the number `key` of the part's table, and makes the table when the file
/// has none.
fn set(state: &mut EditorState, part: &Part, key: &str, value: f64) -> Result<(), String> {
    let &(.., [least, most]) = (part.numbers.iter())
        .find(|(name, ..)| *name == key)
        .ok_or_else(|| {
            let keys: Vec<&str> = part.numbers.iter().map(|(name, ..)| *name).collect();
            format!(
                "{key} is no number of [{}]: use {}",
                part.key,
                keys.join(", ")
            )
        })?;
    if !(f64::from(least)..=f64::from(most)).contains(&value) {
        return Err(format!("{key} goes from {least} to {most}"));
    }
    let draft = draft(state)?;
    let table = draft
        .document
        .entry(part.key)
        .or_insert_with(|| Item::Table(Table::new()))
        .as_table_mut()
        .ok_or_else(|| format!("{} is not a table", part.key))?;
    let value = toml_edit::value((value * 1e4).round() / 1e4);
    match table.get_mut(key).and_then(Item::as_value_mut) {
        // The comment after the number stays.
        Some(old) => {
            let around = old.decor().clone();
            if let Item::Value(mut new) = value {
                *new.decor_mut() = around;
                *old = new;
            }
        }
        None => table[key] = value,
    }
    draft.fresh = true;
    Ok(())
}

/// Writes the draft to the project.
pub(crate) fn save(state: &mut EditorState) -> Result<(), String> {
    let folder = state.editor.project.folder.join("looks");
    let Some(draft) = state.look_draft.as_mut().filter(|draft| draft.unsaved()) else {
        return Ok(());
    };
    let path = folder.join(format!("{}.toml", draft.module));
    let failed = |error: std::io::Error| format!("{}: {error}", path.display());
    std::fs::create_dir_all(&folder).map_err(failed)?;
    let text = draft.document.to_string();
    let fresh = path.with_extension("toml.new");
    std::fs::write(&fresh, &text).map_err(failed)?;
    std::fs::rename(&fresh, &path).map_err(failed)?;
    draft.saved = text;
    draft.written = written(&path);
    let said = format!("Saved the look file to {}.", path.display());
    draft.path = Some(path);
    state.say(said);
    Ok(())
}

/// Goes back to the look file as it was last read or saved.
fn revert(state: &mut EditorState) {
    if let Some(draft) = state.look_draft.as_mut()
        && let Ok(document) = draft.saved.parse()
    {
        draft.document = document;
        draft.fresh = true;
    }
}

/// Hands the draft's look to the drawn scene.
pub(crate) fn show_draft(
    mut state: ResMut<EditorState>,
    scenes: Option<ResMut<ActiveScenes>>,
    temporal: Option<Res<Temporal>>,
) {
    let state = state.bypass_change_detection();
    let (Some(mut scenes), Some(draft)) = (scenes, state.look_draft.as_mut()) else {
        return;
    };
    draft.drawable = temporal.is_none_or(|temporal| temporal.used.msaa() == Msaa::Off);
    let Some(loaded) = scenes.bypass_change_detection().primary_mut() else {
        return;
    };
    if draft.fresh && draft.module.eq_ignore_ascii_case(loaded.area_data.area()) {
        draft.fresh = false;
        let look = Arc::new(Look::of(draft.document.as_table().clone()));
        loaded.look = Look::drawn(Some(look), kjk_game::light_mode::classic());
    }
}

/// `heat set KEY VALUE`, `heat show`, `heat save` and `heat revert`, and the
/// same with `eyes`. Saving and reverting take the whole look file. Gives what
/// to answer.
pub(crate) fn command(
    state: &mut EditorState,
    part: &Part,
    words: &[&str],
) -> Result<String, String> {
    let name = part.key;
    match words {
        ["show"] => Ok(draft(state)?.table(part).map_or_else(
            || format!("the area has no [{name}]"),
            |table| format!("[{name}]\n{table}"),
        )),
        ["save"] => save(state).map(|()| "the look file is saved".into()),
        ["revert"] => {
            revert(state);
            Ok("the look is as its file has it".into())
        }
        ["set", key, value] => {
            let value = (value.parse::<f64>().ok())
                .filter(|value| value.is_finite())
                .ok_or_else(|| format!("{value} is not a number"))?;
            set(state, part, key, value)?;
            Ok(format!("[{name}] is changed"))
        }
        _ => Err(format!(
            "{name} set KEY VALUE (such as {name} set {} {}), {name} show, {name} save or {name} \
             revert",
            part.numbers[0].0, part.numbers[0].3
        )),
    }
}

pub(crate) fn windows(ctx: &egui::Context, state: &mut EditorState) {
    if state.show_heat {
        state.show_heat = window(ctx, state, &HEAT);
    }
    if state.show_eyes {
        state.show_eyes = window(ctx, state, &EYES);
    }
}

/// Draws the part's window. Gives whether it stays open.
fn window(ctx: &egui::Context, state: &mut EditorState, part: &Part) -> bool {
    let mut open = true;
    let mut changes: Vec<(&str, f64)> = Vec::new();
    let mut asked = None;
    let opened = draft(state).map(|draft| {
        let values: Option<Vec<f32>> = draft.table(part).map(|table| {
            (part.numbers.iter())
                .map(|(key, _, _, usual, _)| number(table, key).unwrap_or(*usual))
                .collect()
        });
        (values, draft.unsaved(), draft.drawable)
    });
    egui::Window::new(part.title)
        .open(&mut open)
        .default_pos([330.0, 90.0])
        .show(ctx, |ui| {
            let (values, unsaved, drawable) = match &opened {
                Ok(opened) => opened,
                Err(why) => {
                    ui.label(why);
                    return;
                }
            };
            ui.horizontal(|ui| {
                for what in ["Save", "Revert"] {
                    let button = ui.add_enabled(*unsaved, egui::Button::new(what));
                    if button
                        .on_hover_text(
                            "This takes the whole look file, with the heat and the eyes.",
                        )
                        .clicked()
                    {
                        asked = Some(what);
                    }
                }
            });
            for note in part.msaa.filter(|_| !drawable).into_iter().chain(part.view) {
                ui.label(note);
            }
            let Some(values) = values else {
                ui.label(part.none);
                if ui.button("Add").clicked() {
                    changes.extend_from_slice(part.first);
                }
                return;
            };
            ui.spacing_mut().slider_width = 180.0;
            egui::Grid::new(part.key).num_columns(2).show(ui, |ui| {
                for ((key, label, hint, _, [least, most]), value) in part.numbers.iter().zip(values)
                {
                    let mut value = *value;
                    ui.label(*label).on_hover_text(*hint);
                    // A range of many sizes, such as 0.0005 to 4, needs even
                    // steps for each of them.
                    let wide = *least > 0.0 && most / least > 1000.0;
                    let slider = egui::Slider::new(&mut value, *least..=*most)
                        .logarithmic(wide)
                        .max_decimals(if wide { 4 } else { 2 });
                    if ui.add(slider).changed() {
                        changes.push((key, f64::from(value)));
                    }
                    ui.end_row();
                }
            });
        });
    for (key, value) in changes {
        if let Err(why) = set(state, part, key, value) {
            state.say(why);
        }
    }
    match asked {
        Some("Save") => {
            if let Err(why) = save(state) {
                state.say(why);
            }
        }
        Some(_) => revert(state),
        None => {}
    }
    open
}
