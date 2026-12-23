//! The Far haze window and the `distance set` commands: the numbers of
//! `[haze]` in the area's far view file (`docs/DISTANCE.md`), changed in the
//! drawn scene at once. The land's shader reads them each frame, so nothing is
//! built again.
//!
//! The changes are kept in a draft until they are saved as
//! `distance/<module>.toml` in the project. When the file came from another
//! mod, the project gets a copy of it and of the landmarks' models that it
//! names.

use std::path::PathBuf;

use bevy::prelude::*;
use bevy_egui::egui;
use kjk_game::distance_file::{self, Distance, Haze};
use kjk_game::scene::ActiveScenes;
use toml_edit::{DocumentMut, Item, Table};

use crate::state::EditorState;

pub(crate) struct Draft {
    /// The module it is of. Another module drawn lets the draft go.
    module: String,
    document: DocumentMut,
    file: Distance,
    haze: Haze,
    /// The text last read or saved.
    saved: String,
    /// The folder of the file it was read from.
    folder: PathBuf,
}

impl Draft {
    pub(crate) fn unsaved(&self) -> bool {
        self.document.to_string() != self.saved
    }
}

fn read(text: &str) -> Result<(DocumentMut, Distance, Haze), String> {
    let document = text
        .parse::<DocumentMut>()
        .map_err(|error| error.to_string())?;
    let file = Distance::parse(text)?;
    let haze = file.haze.ok_or("The far view's file has no [haze].")?;
    Ok((document, file, haze))
}

fn draft(state: &mut EditorState) -> Result<&mut Draft, String> {
    let module = state.editor.project.module.clone();
    if (state.far_haze.as_ref()).is_none_or(|draft| draft.module != module) {
        let data = state.area_data.clone().ok_or("No area is drawn yet.")?;
        let mods: Vec<&std::path::Path> = data.mod_dirs().collect();
        let (folder, _) = distance_file::find(mods.into_iter(), &module)
            .ok_or("This area has no far view file.")??;
        let path = folder.join(file_name(&module));
        let text = std::fs::read_to_string(&path)
            .map_err(|error| format!("{}: {error}", path.display()))?;
        let (document, file, haze) = read(&text)?;
        state.far_haze = Some(Draft {
            module,
            document,
            file,
            haze,
            saved: text,
            folder,
        });
    }
    (state.far_haze.as_mut()).ok_or_else(|| "No far view is open.".into())
}

fn file_name(module: &str) -> String {
    format!("{}.toml", module.to_ascii_lowercase())
}

/// Sets the number at `place`, such as `drift.speed` or `rock`, in `[haze]`.
/// A change that the game would refuse in a file changes nothing.
fn set(state: &mut EditorState, place: &str, value: f64) -> Result<(), String> {
    let draft = draft(state)?;
    let mut document = draft.document.clone();
    let mut table = document["haze"]
        .as_table_mut()
        .ok_or("[haze] is not a table")?;
    let mut words: Vec<&str> = place.split('.').collect();
    let key = words.pop().ok_or("a number needs a name")?;
    for word in words {
        table = table
            .entry(word)
            .or_insert_with(|| Item::Table(Table::new()))
            .as_table_mut()
            .ok_or_else(|| format!("{word} is not a table of [haze]"))?;
    }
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
    let (document, file, haze) = read(&document.to_string())?;
    (draft.document, draft.file, draft.haze) = (document, file, haze);
    Ok(())
}

/// Writes the draft to the project.
pub(crate) fn save(state: &mut EditorState) -> Result<(), String> {
    let folder = (state.editor.project.folder).join(distance_file::FOLDER);
    let Some(draft) = state.far_haze.as_mut().filter(|draft| draft.unsaved()) else {
        return Ok(());
    };
    let path = folder.join(file_name(&draft.module));
    let failed = |error: std::io::Error| format!("{}: {error}", path.display());
    std::fs::create_dir_all(&folder).map_err(failed)?;
    if folder != draft.folder {
        for mark in &draft.file.landmarks {
            let to = folder.join(&mark.model);
            if to.exists() {
                continue;
            }
            if let Some(parent) = to.parent() {
                std::fs::create_dir_all(parent).map_err(failed)?;
            }
            std::fs::copy(draft.folder.join(&mark.model), &to)
                .map_err(|error| format!("{}: {error}", to.display()))?;
        }
    }
    let text = draft.document.to_string();
    let fresh = path.with_extension("toml.new");
    std::fs::write(&fresh, &text).map_err(failed)?;
    std::fs::rename(&fresh, &path).map_err(failed)?;
    draft.saved = text;
    draft.folder = folder;
    state.say(format!("Saved the far haze to {}.", path.display()));
    Ok(())
}

/// Goes back to the haze as it was last read or saved.
fn revert(state: &mut EditorState) {
    if let Some(draft) = state.far_haze.as_mut()
        && let Ok((document, file, haze)) = read(&draft.saved)
    {
        (draft.document, draft.file, draft.haze) = (document, file, haze);
    }
}

/// Hands the draft's haze to the drawn scene.
pub(crate) fn show_draft(state: Res<EditorState>, scenes: Option<ResMut<ActiveScenes>>) {
    let (Some(mut scenes), Some(draft)) = (scenes, state.far_haze.as_ref()) else {
        return;
    };
    let Some(loaded) = scenes.bypass_change_detection().primary_mut() else {
        return;
    };
    if draft.module.eq_ignore_ascii_case(loaded.area_data.area())
        && let Some(fog) = loaded.fog.as_mut()
        && fog.haze != Some(draft.haze)
    {
        fog.haze = Some(draft.haze);
    }
}

/// `distance set PLACE VALUE`, `distance show`, `distance save` and
/// `distance revert`. Gives what to answer.
pub(crate) fn command(state: &mut EditorState, words: &[&str]) -> Result<String, String> {
    match words {
        ["show"] => Ok(draft(state)?.document.to_string()),
        ["save"] => save(state).map(|()| "the far haze is saved".into()),
        ["revert"] => {
            revert(state);
            Ok("the far haze is as its file has it".into())
        }
        ["set", place, value] => {
            let value = (value.parse::<f64>().ok())
                .filter(|value| value.is_finite())
                .ok_or_else(|| format!("{value} is not a number"))?;
            set(state, place, value)?;
            Ok("the far haze is changed".into())
        }
        _ => Err(
            "distance set PLACE VALUE (such as distance set drift.strength 0.5), distance show, \
             distance save or distance revert"
                .into(),
        ),
    }
}

pub(crate) fn window(ctx: &egui::Context, state: &mut EditorState) {
    if !state.show_far_haze {
        return;
    }
    let mut open = true;
    let mut changes: Vec<(&str, f64)> = Vec::new();
    let mut asked = None;
    let opened = draft(state).map(|draft| (draft.haze, draft.unsaved()));
    egui::Window::new("Far haze")
        .open(&mut open)
        .default_pos([330.0, 90.0])
        .show(ctx, |ui| {
            let (haze, unsaved) = match &opened {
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
            ui.spacing_mut().slider_width = 180.0;
            egui::Grid::new("far haze").num_columns(2).show(ui, |ui| {
                for (place, label, hint, value, most) in [
                    ("rock", "Haze on rock", "How much of the haze the far rock takes. Less makes it darker and richer.", haze.rock, 1.0),
                    ("drift.strength", "Dust", "How uneven the drifting veils of dust make the haze. 0 turns them off.", haze.drift.strength, 1.0),
                    ("drift.speed", "Dust speed", "How fast the veils go, as a multiple of the area's wind.", haze.drift.speed, 6.0),
                    ("shimmer.strength", "Hot air", "How far low far things waver, in pixels of a screen 1080 pixels high. 0 turns it off.", haze.shimmer.strength, 6.0),
                    ("shimmer.speed", "Hot air speed", "How fast they waver.", haze.shimmer.speed, 4.0),
                    ("shimmer.mirage", "Mirage", "How bright the strip under a far thing gets now and then. 0 turns it off.", haze.shimmer.mirage, 1.0),
                ] {
                    let mut value = value;
                    ui.label(label).on_hover_text(hint);
                    let slider = egui::Slider::new(&mut value, 0.0..=most).max_decimals(3);
                    if ui.add(slider).changed() {
                        changes.push((place, f64::from(value)));
                    }
                    ui.end_row();
                }
            });
        });
    for (place, value) in changes {
        if let Err(why) = set(state, place, value) {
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
    state.show_far_haze = open;
}
