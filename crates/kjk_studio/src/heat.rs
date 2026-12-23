//! The Heat window and the `heat set` commands: the numbers of the `[heat]`
//! table in the area's look file (`docs/WEATHER-AND-FOG.md`, "Heat"), changed
//! in the drawn scene at once.
//!
//! The changes are kept in a draft until they are saved as
//! `looks/<module>.toml` in the project. When the file came from another mod,
//! the project gets a copy of it.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use bevy::prelude::*;
use bevy_egui::egui;
use kjk_game::look_file::{Look, number};
use kjk_game::scene::SceneContent;
use kjk_game::temporal::Temporal;
use toml_edit::{DocumentMut, Item, Table};

use crate::state::EditorState;

/// The numbers: the key, the label, what it does, the value without the key,
/// and the least and the most that the game takes.
const NUMBERS: [(&str, &str, &str, f32, [f32; 2]); 6] = [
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

    fn heat(&self) -> Option<&Table> {
        self.document.get("heat")?.as_table()
    }
}

fn written(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

fn draft(state: &mut EditorState) -> Result<&mut Draft, String> {
    let module = state.editor.project.module.to_ascii_lowercase();
    // A file that somebody else changed is read again, unless that would lose
    // changes.
    let keep = (state.heat.as_ref()).is_some_and(|draft| {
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
        state.heat = Some(Draft {
            module,
            document,
            saved,
            written: path.as_deref().and_then(written),
            path,
            fresh: false,
            drawable: true,
        });
    }
    (state.heat.as_mut()).ok_or_else(|| "No look file is open.".into())
}

/// Sets the number `key` of `[heat]`, and makes the table when the file has
/// none.
fn set(state: &mut EditorState, key: &str, value: f64) -> Result<(), String> {
    let &(.., [least, most]) = (NUMBERS.iter())
        .find(|(name, ..)| *name == key)
        .ok_or_else(|| {
            let keys = NUMBERS.map(|(name, ..)| name).join(", ");
            format!("{key} is no number of the heat: use {keys}")
        })?;
    if !(f64::from(least)..=f64::from(most)).contains(&value) {
        return Err(format!("{key} goes from {least} to {most}"));
    }
    let draft = draft(state)?;
    let table = draft
        .document
        .entry("heat")
        .or_insert_with(|| Item::Table(Table::new()))
        .as_table_mut()
        .ok_or("heat is not a table")?;
    let value = toml_edit::value((value * 1e3).round() / 1e3);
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
    let Some(draft) = state.heat.as_mut().filter(|draft| draft.unsaved()) else {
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
    let said = format!("Saved the heat to {}.", path.display());
    draft.path = Some(path);
    state.say(said);
    Ok(())
}

/// Goes back to the look file as it was last read or saved.
fn revert(state: &mut EditorState) {
    if let Some(draft) = state.heat.as_mut()
        && let Ok(document) = draft.saved.parse()
    {
        draft.document = document;
        draft.fresh = true;
    }
}

/// Hands the draft's look to the drawn scene.
pub(crate) fn show_draft(
    mut state: ResMut<EditorState>,
    scene: Option<ResMut<SceneContent>>,
    temporal: Option<Res<Temporal>>,
) {
    let state = state.bypass_change_detection();
    let (Some(mut scene), Some(draft)) = (scene, state.heat.as_mut()) else {
        return;
    };
    draft.drawable = temporal.is_none_or(|temporal| temporal.used.msaa() == Msaa::Off);
    let loaded = &mut scene.bypass_change_detection().0;
    if draft.fresh && draft.module.eq_ignore_ascii_case(loaded.area_data.area()) {
        draft.fresh = false;
        let look = Arc::new(Look::of(draft.document.as_table().clone()));
        loaded.look = Look::drawn(Some(look), kjk_game::light_mode::classic());
    }
}

/// `heat set KEY VALUE`, `heat show`, `heat save` and `heat revert`. Gives
/// what to answer.
pub(crate) fn command(state: &mut EditorState, words: &[&str]) -> Result<String, String> {
    match words {
        ["show"] => Ok(draft(state)?
            .heat()
            .map_or("the area has no heat".into(), |table| {
                format!("[heat]\n{table}")
            })),
        ["save"] => save(state).map(|()| "the heat is saved".into()),
        ["revert"] => {
            revert(state);
            Ok("the heat is as its file has it".into())
        }
        ["set", key, value] => {
            let value = (value.parse::<f64>().ok())
                .filter(|value| value.is_finite())
                .ok_or_else(|| format!("{value} is not a number"))?;
            set(state, key, value)?;
            Ok("the heat is changed".into())
        }
        _ => Err(
            "heat set KEY VALUE (such as heat set strength 0.5), heat show, heat save or heat \
             revert"
                .into(),
        ),
    }
}

pub(crate) fn window(ctx: &egui::Context, state: &mut EditorState) {
    if !state.show_heat {
        return;
    }
    let mut open = true;
    let mut changes: Vec<(&str, f64)> = Vec::new();
    let mut asked = None;
    let opened = draft(state).map(|draft| {
        let values = (draft.heat())
            .map(|table| NUMBERS.map(|(key, _, _, usual, _)| number(table, key).unwrap_or(usual)));
        (values, draft.unsaved(), draft.drawable)
    });
    egui::Window::new("Heat")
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
                    if ui.add_enabled(*unsaved, egui::Button::new(what)).clicked() {
                        asked = Some(what);
                    }
                }
            });
            if !drawable {
                ui.label("This view cannot show the heat. Start Studio with KJK_AA=taa to see it.");
            }
            let Some(values) = values else {
                ui.label("This area has no hot air.");
                if ui.button("Add heat").clicked() {
                    changes.push(("hotter_by", 25.0));
                }
                return;
            };
            ui.spacing_mut().slider_width = 180.0;
            egui::Grid::new("heat").num_columns(2).show(ui, |ui| {
                for ((key, label, hint, _, [least, most]), value) in NUMBERS.iter().zip(values) {
                    let mut value = *value;
                    ui.label(*label).on_hover_text(*hint);
                    let slider = egui::Slider::new(&mut value, *least..=*most).max_decimals(2);
                    if ui.add(slider).changed() {
                        changes.push((key, f64::from(value)));
                    }
                    ui.end_row();
                }
            });
        });
    for (key, value) in changes {
        if let Err(why) = set(state, key, value) {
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
    state.show_heat = open;
}
