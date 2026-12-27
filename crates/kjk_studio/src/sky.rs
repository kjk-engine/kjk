//! The Sky window and the `sky` commands: every number of the area's sky
//! file (`docs/SKY.md`), changed in the drawn scene at once. The area is not
//! spawned again, because the game reads its suns and its sky each frame
//! (`kjk_game::sky_now`).
//!
//! The changes are kept in a draft (`SkyDraft`) until they are saved as
//! `sky/<module>.toml` in the project. A sky file of another mod is not
//! written: the project gets a file of its own, with that mod's preset filled
//! in, and the project's file then wins.

use std::path::PathBuf;
use std::sync::Arc;

use bevy::prelude::*;
use bevy_egui::egui;
use kjk_game::scene::ActiveScenes;
use kjk_game::sky_file::{Body, Sky};
use kjk_game::sky_now::{Reader, SkyNow, Suns, light_placed, seen_at};
use toml_edit::{Array, ArrayOfTables, DocumentMut, Item, Table, Value};

use crate::state::EditorState;

pub(crate) mod lanes;

/// The area's sky file as the window has it.
pub(crate) struct SkyDraft {
    /// The module it is of. Another module drawn lets the draft go.
    module: String,
    document: DocumentMut,
    /// The document's sky, which the scene is drawn with.
    sky: Arc<Sky>,
    /// The text last read or saved.
    saved: String,
    /// Where it was read from, or none for a new file.
    source: Option<String>,
}

impl SkyDraft {
    pub(crate) fn unsaved(&self) -> bool {
        self.document.to_string() != self.saved
    }
}

/// The draft of the drawn area's sky, made from its sky file the first time.
/// An area without one starts with the suns its light has now.
fn draft(state: &mut EditorState) -> Result<&mut SkyDraft, String> {
    let suns = state.suns_now;
    let module = state.editor.project.module.clone();
    if state
        .sky_draft
        .as_ref()
        .is_none_or(|draft| draft.module != module)
    {
        let data = state.area_data.clone().ok_or("No area is drawn yet.")?;
        let (document, source) = match data.sky_document() {
            Some(document) => (document?, data.sky_file().map(|file| file.label())),
            None => (new_document(&suns), None),
        };
        let sky = Sky::of(document.as_table())?;
        state.sky_draft = Some(SkyDraft {
            module,
            saved: document.to_string(),
            document,
            sky: Arc::new(sky),
            source,
        });
    }
    state
        .sky_draft
        .as_mut()
        .ok_or_else(|| "No sky is open.".into())
}

/// A sky file with the suns `suns` and nothing else, so that it changes
/// nothing until it is edited.
fn new_document(suns: &Suns) -> DocumentMut {
    let mut document = DocumentMut::new();
    let mut list = ArrayOfTables::new();
    for sun in suns.iter() {
        let toward = Vec3::new(sun.way.x, -sun.way.z, sun.way.y);
        let level = sun.colour.powf(1.0 / kjk_game::stored_fill::GAMMA);
        let mut table = Table::new();
        table["toward"] = numbers(&toward.to_array().map(f64::from));
        table["colour"] = numbers(&level.to_array().map(f64::from));
        list.push(table);
    }
    if !list.is_empty() {
        document["sun"] = Item::ArrayOfTables(list);
    }
    document
}

/// `value` with four digits after the point, as a person writes it.
fn short(value: f64) -> f64 {
    (value * 1e4).round() / 1e4
}

fn numbers(values: &[f64]) -> Item {
    match values {
        [value] => toml_edit::value(short(*value)),
        values => Item::Value(Value::Array(
            values.iter().map(|value| short(*value)).collect::<Array>(),
        )),
    }
}

/// A change of the sky file.
#[derive(Clone, Debug)]
pub(crate) enum Change {
    /// The key at a place such as `air.dust`, `soft_light` or `sun.1.colour`.
    Set(String, Item),
    /// Takes the key at a place out of the file, so it has its default again.
    Unset(String),
    /// The sun, moon or body put at a bearing and a height over the horizon, in
    /// degrees.
    Place(String, f32, f32),
    AddSun,
    /// A moon or a planet that is only seen.
    AddBody,
    Remove(String),
    Lane(lanes::LaneChange),
}

impl Change {
    fn number(place: &str, value: f64) -> Change {
        Change::Set(place.into(), numbers(&[value]))
    }
}

/// The table that holds the key at `place`, and the key.
fn table_at<'a>(
    document: &'a mut DocumentMut,
    place: &str,
) -> Result<(&'a mut Table, String), String> {
    let words: Vec<&str> = place.split('.').collect();
    match words.as_slice() {
        [key] => Ok((document.as_table_mut(), key.to_string())),
        [list @ ("sun" | "moon" | "body" | "lane" | "ship"), at, key] => Ok((
            light_at(document, &format!("{list}.{at}"))?,
            key.to_string(),
        )),
        [table, key] => {
            let own = document
                .entry(table)
                .or_insert_with(|| Item::Table(Table::new()))
                .as_table_mut()
                .ok_or_else(|| format!("{table} is not a table of a sky file"))?;
            Ok((own, key.to_string()))
        }
        _ => Err(format!("{place} is not a place in a sky file")),
    }
}

/// The table `sun.1`, `moon.1`, `body.1`, `lane.2`, `ship.1` and so on.
fn light_at<'a>(document: &'a mut DocumentMut, place: &str) -> Result<&'a mut Table, String> {
    let missing = || format!("The sky has no {}.", place.replace('.', " "));
    let (list, at) = place.split_once('.').ok_or_else(missing)?;
    let at: usize = at.parse().map_err(|_| missing())?;
    document
        .get_mut(list)
        .and_then(Item::as_array_of_tables_mut)
        .and_then(|list| list.get_mut(at.checked_sub(1)?))
        .ok_or_else(missing)
}

fn push(document: &mut DocumentMut, list: &str, table: Table) -> Result<(), String> {
    document
        .entry(list)
        .or_insert_with(|| Item::ArrayOfTables(ArrayOfTables::new()))
        .as_array_of_tables_mut()
        .ok_or_else(|| format!("`{list}` is not a list"))?
        .push(table);
    Ok(())
}

fn change_document(document: &mut DocumentMut, change: &Change) -> Result<(), String> {
    match change {
        Change::Set(place, value) => {
            let (table, key) = table_at(document, place)?;
            table[&key] = value.clone();
        }
        Change::Unset(place) => {
            let (table, key) = table_at(document, place)?;
            table.remove(&key);
        }
        Change::Place(light, bearing, height) => {
            let toward = light_placed(*bearing, *height).to_array().map(f64::from);
            light_at(document, light)?["toward"] = numbers(&toward);
        }
        Change::AddSun => {
            let mut table = Table::new();
            let toward = light_placed(0.0, 45.0).to_array().map(f64::from);
            table["toward"] = numbers(&toward);
            table["colour"] = numbers(&[0.7, 0.65, 0.55]);
            push(document, "sun", table)?;
        }
        Change::AddBody => {
            let mut table = Table::new();
            let toward = light_placed(0.0, 35.0).to_array().map(f64::from);
            table["toward"] = numbers(&toward);
            table["size_deg"] = numbers(&[3.0]);
            push(document, "body", table)?;
        }
        Change::Lane(change) => lanes::change(document, change)?,
        Change::Remove(light) => {
            light_at(document, light)?;
            let (list, at) = light.split_once('.').ok_or("no such light")?;
            let at: usize = at.parse().map_err(|_| "no such light")?;
            if let Some(lights) = document[list].as_array_of_tables_mut() {
                lights.remove(at - 1);
            }
        }
    }
    Ok(())
}

/// Makes `change` in the draft and in the drawn scene. A change that the
/// game would refuse in a sky file changes nothing.
pub(crate) fn apply(state: &mut EditorState, change: &Change) -> Result<(), String> {
    let draft = draft(state)?;
    let mut document = draft.document.clone();
    change_document(&mut document, change)?;
    let sky = Sky::of(document.as_table())?;
    draft.document = document;
    draft.sky = Arc::new(sky);
    Ok(())
}

/// The file the project saves its sky in.
fn own_file(state: &EditorState) -> PathBuf {
    let project = &state.editor.project;
    project
        .folder
        .join("sky")
        .join(format!("{}.toml", project.module))
}

/// Writes the draft to the project.
pub(crate) fn save(state: &mut EditorState) -> Result<(), String> {
    let path = own_file(state);
    let folder = state.editor.project.folder.clone();
    let Some(draft) = state.sky_draft.as_mut().filter(|draft| draft.unsaved()) else {
        return Ok(());
    };
    let text = draft.document.to_string();
    studio_core::mod_files::write(&folder, &path, text.as_bytes())?;
    draft.saved = text;
    draft.source = Some(path.display().to_string());
    state.say(format!("Saved the sky to {}.", path.display()));
    Ok(())
}

/// Goes back to the sky as it was last read or saved.
pub(crate) fn revert(state: &mut EditorState) {
    let Some(draft) = state.sky_draft.as_mut() else {
        return;
    };
    let saved = draft.saved.parse::<DocumentMut>().ok();
    let saved = saved.and_then(|document| Some((Sky::of(document.as_table()).ok()?, document)));
    match saved {
        Some((sky, document)) => {
            draft.sky = Arc::new(sky);
            draft.document = document;
        }
        None => state.sky_draft = None,
    }
}

/// Hands the draft's sky to the drawn scene, or the sky file's own when there
/// is no draft. `SkyNow` takes it in the same frame.
pub(crate) fn show_draft(
    mut state: ResMut<EditorState>,
    scenes: Option<ResMut<ActiveScenes>>,
    now: Res<SkyNow>,
) {
    let Some(mut scenes) = scenes else { return };
    let Some(loaded) = scenes.bypass_change_detection().primary_mut() else {
        return;
    };
    let suns = now.suns(Reader::Editor);
    if state.suns_now != suns {
        state.suns_now = suns;
    }
    let drafted = (state.sky_draft.as_ref())
        .filter(|draft| draft.module.eq_ignore_ascii_case(loaded.area_data.area()))
        .map(|draft| Arc::clone(&draft.sky));
    let wanted = drafted
        .or_else(|| loaded.area_data.sky())
        .filter(|_| !kjk_game::light_mode::classic());
    let same = match (&loaded.sky.file, &wanted) {
        (Some(a), Some(b)) => Arc::ptr_eq(a, b),
        (None, None) => true,
        _ => false,
    };
    if !same {
        loaded.sky.file = wanted;
    }
}

/// What the `sky` commands take.
const USAGE: &str = "sky set PLACE VALUE... (such as sky set air.dust 4, sky set sun.1.colour 0.7 0.6 0.5, sky set draw calculated), sky unset PLACE, sky place sun.1 BEARING HEIGHT, sky add sun, sky add body, sky add lane X Y Z, sky remove sun.2, sky point LANE POINT X Y Z, sky lane 2 or sky lane off, sky show, sky save or sky revert";

/// `sky ...`, from the console and the agent link. Gives what to answer.
pub(crate) fn command(state: &mut EditorState, words: &[&str]) -> Result<String, String> {
    let read = |word: &str| -> Result<f64, String> {
        (word.parse::<f64>().ok())
            .filter(|value| value.is_finite())
            .ok_or_else(|| format!("{word} is not a number"))
    };
    let change = match words {
        ["show"] => return Ok(draft(state)?.document.to_string()),
        ["save"] => return save(state).map(|()| "the sky is saved".into()),
        ["revert"] => {
            revert(state);
            return Ok("the sky is as its file has it".into());
        }
        ["add", "sun"] => Change::AddSun,
        ["add", "body"] => Change::AddBody,
        ["add", "lane", x, y, z] => {
            Change::Lane(lanes::LaneChange::Add([read(x)?, read(y)?, read(z)?]))
        }
        ["lane", which] => {
            state.sky_lanes.lane = which.parse::<usize>().ok().and_then(|n| n.checked_sub(1));
            state.sky_lanes.point = None;
            state.sky_lanes.shown = true;
            return Ok("the lane is chosen".into());
        }
        ["point", lane, point, x, y, z] => {
            let index = |word: &str| {
                (word.parse::<usize>().ok().and_then(|n| n.checked_sub(1)))
                    .ok_or_else(|| format!("{word} is not a number from 1"))
            };
            Change::Lane(lanes::LaneChange::Move(
                index(lane)?,
                index(point)?,
                [read(x)?, read(y)?, read(z)?],
            ))
        }
        ["remove", light] => Change::Remove(light.to_string()),
        ["place", light, bearing, height] => Change::Place(
            light.to_string(),
            read(bearing)? as f32,
            read(height)? as f32,
        ),
        ["unset", place] => Change::Unset(place.to_string()),
        ["set", "draw", how] => Change::Set("draw".into(), toml_edit::value(*how)),
        ["set", "replaces", rooms @ ..] => Change::Set(
            "replaces".into(),
            Item::Value(Value::Array(rooms.iter().copied().collect())),
        ),
        ["set", place, values @ ..] if !values.is_empty() => {
            let values: Vec<f64> = values
                .iter()
                .map(|word| read(word))
                .collect::<Result<_, _>>()?;
            Change::Set(place.to_string(), numbers(&values))
        }
        _ => return Err(USAGE.into()),
    };
    apply(state, &change)?;
    Ok("the sky is changed".into())
}

/// A number of the file as a slider.
struct Slider<'a> {
    place: &'a str,
    label: &'a str,
    hint: &'a str,
    range: std::ops::RangeInclusive<f64>,
    log: bool,
}

fn slider(ui: &mut egui::Ui, changes: &mut Vec<Change>, value: f64, slider: Slider) {
    let mut value = value;
    ui.label(slider.label).on_hover_text(slider.hint);
    let control = egui::Slider::new(&mut value, slider.range)
        .logarithmic(slider.log)
        .smallest_positive(0.001)
        .max_decimals(4)
        .clamping(egui::SliderClamping::Never);
    if ui.add(control).changed() {
        changes.push(Change::number(slider.place, value));
    }
    ui.end_row();
}

/// A colour of the file, whose parts are the levels a screen shows.
fn colour(
    ui: &mut egui::Ui,
    changes: &mut Vec<Change>,
    (place, label, hint): (&str, &str, &str),
    value: [f64; 3],
) {
    let mut rgb = value.map(|part| part as f32);
    ui.label(label).on_hover_text(hint);
    ui.horizontal(|ui| {
        // The button takes linear light.
        let gamma = kjk_game::stored_fill::GAMMA;
        let mut shown = rgb.map(|level| level.powf(gamma));
        let mut changed = ui.color_edit_button_rgb(&mut shown).changed();
        if changed {
            rgb = shown.map(|light| light.powf(1.0 / gamma));
        }
        for part in &mut rgb {
            changed |= ui
                .add(
                    egui::DragValue::new(part)
                        .speed(0.002)
                        .range(0.0..=4.0)
                        .max_decimals(3),
                )
                .changed();
        }
        if changed {
            changes.push(Change::Set(place.into(), numbers(&rgb.map(f64::from))));
        }
    });
    ui.end_row();
}

fn grid(ui: &mut egui::Ui, name: &str, inside: impl FnOnce(&mut egui::Ui)) {
    egui::Grid::new(name).num_columns(2).show(ui, inside);
}

/// The Sky window.
pub(crate) fn window(ctx: &egui::Context, state: &mut EditorState) {
    if !state.show_sky {
        return;
    }
    let mut open = true;
    let mut changes: Vec<Change> = Vec::new();
    let mut asked: Option<&'static str> = None;
    let problems: Vec<String> = crate::workspace::sky_problems(state).collect();
    let opened = draft(state).map(|draft| {
        (
            Arc::clone(&draft.sky),
            draft.source.clone(),
            draft.unsaved(),
            draft.document.contains_key("soft_light"),
        )
    });
    egui::Window::new("Sky")
        .open(&mut open)
        .default_pos([330.0, 90.0])
        .default_size([440.0, 640.0])
        .show(ctx, |ui| {
            let (sky, source, unsaved, has_soft_light) = match &opened {
                Ok(opened) => opened,
                Err(why) => {
                    ui.colored_label(crate::theme::ERROR, why);
                    return;
                }
            };
            let from = source.as_deref().map_or_else(
                || "This area has no sky file. It starts with the suns of its light.".into(),
                |source| format!("From {source}"),
            );
            ui.label(egui::RichText::new(from).small().weak());
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(*unsaved, egui::Button::new("Save sky"))
                    .on_hover_text("Save the sky to this project's sky folder.")
                    .clicked()
                {
                    asked = Some("save");
                }
                if ui
                    .add_enabled(*unsaved, egui::Button::new("Revert"))
                    .on_hover_text("Go back to the sky as it was last saved.")
                    .clicked()
                {
                    asked = Some("revert");
                }
            });
            // Below the controls and always there, so that a problem that comes
            // up during a drag does not move the slider from the pointer.
            egui::Panel::bottom("sky problems").show(ui, |ui| {
                for problem in &problems {
                    ui.colored_label(crate::theme::ERROR, problem);
                }
            });
            ui.horizontal(|ui| {
                let tab = &mut state.sky_lanes.shown;
                ui.selectable_value(tab, false, "Sky");
                ui.selectable_value(tab, true, "Traffic")
                    .on_hover_text("The ships that fly over the area.");
            });
            ui.separator();
            ui.spacing_mut().slider_width = 180.0;
            egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                if state.sky_lanes.shown {
                    lanes::section(ui, &mut changes, sky, &mut state.sky_lanes);
                    return;
                }
                lights(ui, &mut changes, sky);
                bodies(ui, &mut changes, sky);
                egui::CollapsingHeader::new("Soft light").show(ui, |ui| {
                    grid(ui, "sky soft light", |ui| {
                        colour(
                            ui,
                            &mut changes,
                            ("soft_light", "Color", "What a surface that sees the whole sky shows of it. Bake the lighting again to see it."),
                            sky.soft_light.unwrap_or([0.0; 3]),
                        );
                        slider(ui, &mut changes, sky.shadow_width.unwrap_or(0.0), Slider {
                            place: "shadow_width",
                            label: "Shadow width",
                            hint: "Half the width of each sun for the bake, in radians. More makes softer baked shadows.",
                            range: 0.0..=0.1,
                            log: false,
                        });
                    });
                    if !has_soft_light {
                        ui.label(egui::RichText::new("The bake gets no soft light until a color is set.").small().weak());
                    }
                });
                look(ui, &mut changes, sky);
            });
        });
    state.show_sky = open;
    match asked {
        Some("save") => {
            if let Err(why) = save(state) {
                state.say(why);
            }
        }
        Some(_) => revert(state),
        None => {}
    }
    for change in changes {
        if let Err(why) = apply(state, &change) {
            state.say(why);
        }
    }
}

/// The sliders of a direction. Gives its new bearing and height after a change.
fn direction_sliders(
    ui: &mut egui::Ui,
    [azimuth, elevation]: [&str; 2],
    lowest: f32,
    toward: [f64; 3],
) -> Option<(f32, f32)> {
    let (mut bearing, mut height) = seen_at(toward);
    ui.label(azimuth)
        .on_hover_text("Horizontal angle in degrees (counter-clockwise from east).");
    let turned = ui.add(
        egui::Slider::new(&mut bearing, -180.0..=180.0)
            .suffix("°")
            .max_decimals(1)
            .clamping(egui::SliderClamping::Never),
    );
    ui.end_row();
    ui.label(elevation)
        .on_hover_text("Angle above the horizon (90° = directly overhead).");
    let raised = ui.add(
        egui::Slider::new(&mut height, lowest..=89.9)
            .suffix("°")
            .max_decimals(1)
            .clamping(egui::SliderClamping::Never),
    );
    ui.end_row();
    (turned.changed() || raised.changed()).then_some((bearing, height))
}

/// Where the light or body `at` stands.
fn place_sliders(ui: &mut egui::Ui, changes: &mut Vec<Change>, at: &str, toward: [f64; 3]) {
    if let Some((bearing, height)) = direction_sliders(ui, ["Azimuth", "Elevation"], -20.0, toward)
    {
        changes.push(Change::Place(at.to_string(), bearing, height));
    }
}

/// What lights the body `at`: the first sun, or a direction of its own.
fn phase(ui: &mut egui::Ui, changes: &mut Vec<Change>, at: &str, body: &Body, sky: &Sky) {
    let place = format!("{at}.lit_from");
    let mut own = body.lit_from.is_some();
    ui.label("Own light")
        .on_hover_text("Sets the phase by hand. Without it the first sun lights the body.");
    if ui.checkbox(&mut own, "").changed() {
        changes.push(if own {
            let sun = sky.lights.first().filter(|light| !light.moon);
            let from = sun.map_or(body.toward.map(|part| -part), |sun| sun.toward);
            Change::Set(place.clone(), numbers(&from))
        } else {
            Change::Unset(place.clone())
        });
    }
    ui.end_row();
    if let Some(from) = body.lit_from
        && let Some((bearing, height)) =
            direction_sliders(ui, ["Light azimuth", "Light elevation"], -89.9, from)
    {
        let from = light_placed(bearing, height).to_array().map(f64::from);
        changes.push(Change::Set(place, numbers(&from)));
    }
}

/// The moons and planets that are only seen.
fn bodies(ui: &mut egui::Ui, changes: &mut Vec<Change>, sky: &Sky) {
    if !sky.calculated && sky.bodies.is_empty() {
        return;
    }
    for (index, body) in sky.bodies.iter().enumerate() {
        let at = format!("body.{}", index + 1);
        egui::CollapsingHeader::new(format!("Body {}", index + 1))
            .default_open(true)
            .show(ui, |ui| {
                grid(ui, &at, |ui| {
                    place_sliders(ui, changes, &at, body.toward);
                    let place = |key: &str| format!("{at}.{key}");
                    phase(ui, changes, &at, body, sky);
                    let hint = "What its lit side shows.";
                    colour(ui, changes, (&place("colour"), "Color", hint), body.colour);
                    let hint = "What its dark plains show, against its color.";
                    let plains = place("plains_colour");
                    colour(
                        ui,
                        changes,
                        (&plains, "Plains color", hint),
                        body.plains_colour,
                    );
                    for (key, label, value, range, hint) in [
                        (
                            "size_deg",
                            "Size",
                            body.size_deg,
                            0.1..=20.0,
                            "How wide it is seen, in degrees. The Earth's moon is 0.53.",
                        ),
                        (
                            "dark_side",
                            "Dark side",
                            body.dark_side,
                            0.0..=1.0,
                            "The share of its light that its dark side shows too.",
                        ),
                        (
                            "plains",
                            "Plains",
                            body.plains,
                            0.0..=1.0,
                            "The share of its face that dark plains cover, about.",
                        ),
                        (
                            "craters",
                            "Craters",
                            body.craters,
                            0.0..=4.0,
                            "How many craters it has. The Earth's moon is 1.",
                        ),
                        (
                            "relief",
                            "Relief",
                            body.relief,
                            0.0..=4.0,
                            "How high its ground stands. The Earth's moon is 1.",
                        ),
                        (
                            "wear",
                            "Wear",
                            body.wear,
                            0.0..=1.0,
                            "How far time has worn the craters down. A worn moon has no bright rays.",
                        ),
                        (
                            "cracks",
                            "Cracks",
                            body.cracks,
                            0.0..=4.0,
                            "How many long, fine cracks run through its ice. 0 is a moon of rock.",
                        ),
                        (
                            "seed",
                            "Face",
                            body.seed,
                            0.0..=100.0,
                            "Another whole number gives another face.",
                        ),
                    ] {
                        slider(
                            ui,
                            changes,
                            value,
                            Slider {
                                place: &place(key),
                                label,
                                hint,
                                range,
                                log: false,
                            },
                        );
                    }
                });
                if ui.small_button("Remove").clicked() {
                    changes.push(Change::Remove(at.clone()));
                }
            });
    }
    if ui
        .button("Add body")
        .on_hover_text("A moon or a planet that is seen and gives the area no light.")
        .clicked()
    {
        changes.push(Change::AddBody);
    }
}

/// The suns and the moons.
fn lights(ui: &mut egui::Ui, changes: &mut Vec<Change>, sky: &Sky) {
    let mut counts = [0; 2];
    for light in &sky.lights {
        let list = if light.moon { "moon" } else { "sun" };
        counts[usize::from(light.moon)] += 1;
        let at = format!("{list}.{}", counts[usize::from(light.moon)]);
        let title = format!(
            "{} {}",
            if light.moon { "Moon" } else { "Sun" },
            counts[usize::from(light.moon)]
        );
        egui::CollapsingHeader::new(title)
            .default_open(true)
            .show(ui, |ui| {
                grid(ui, &at, |ui| {
                    place_sliders(ui, changes, &at, light.toward);
                    let place = |key: &str| format!("{at}.{key}");
                    colour(
                        ui,
                        changes,
                        (
                            &place("colour"),
                            "Color",
                            "What a surface that faces it shows of its light.",
                        ),
                        light.colour,
                    );
                    let disc = place("disc_colour");
                    let hint = "The color of the disc and of the glare around it.";
                    let own = light.disc_colour.unwrap_or(light.colour);
                    colour(ui, changes, (&disc, "Disc color", hint), own);
                    for (key, label, value, range, log, hint) in [
                        (
                            "size_deg",
                            "Disc size",
                            light.size_deg,
                            0.0..=8.0,
                            false,
                            "How wide its disc is seen, in degrees. The halo and the glow grow with it. The Earth's sun is 0.53.",
                        ),
                        (
                            "brightness",
                            "Disc brightness",
                            light.brightness,
                            0.0..=200.0,
                            true,
                            "The disc against its light on a surface.",
                        ),
                        (
                            "halo",
                            "Halo",
                            light.halo,
                            0.0..=0.5,
                            true,
                            "The tight halo at the disc's edge, against the disc.",
                        ),
                        (
                            "halo_widths",
                            "Halo width",
                            light.halo_widths,
                            0.05..=10.0,
                            true,
                            "How far from the disc's edge the halo falls to a third, in widths of the disc.",
                        ),
                        (
                            "glow",
                            "Glow",
                            light.glow,
                            0.0..=0.5,
                            true,
                            "The wide glow around the disc, against the disc.",
                        ),
                        (
                            "glow_widths",
                            "Glow width",
                            light.glow_widths,
                            0.05..=30.0,
                            true,
                            "How far from the disc's middle the glow falls to half, in widths of the disc.",
                        ),
                    ] {
                        slider(
                            ui,
                            changes,
                            value,
                            Slider {
                                place: &place(key),
                                label,
                                hint,
                                range,
                                log,
                            },
                        );
                    }
                });
                if ui.small_button("Remove").clicked() {
                    changes.push(Change::Remove(at.clone()));
                }
            });
    }
    if sky.lights.len() < kjk_game::sky_file::MOST_LIGHTS && ui.button("Add sun").clicked() {
        changes.push(Change::AddSun);
    }
}

/// The calculated sky's air, its ground and its colours.
fn look(ui: &mut egui::Ui, changes: &mut Vec<Change>, sky: &Sky) {
    ui.separator();
    let mut calculated = sky.calculated;
    if ui
        .checkbox(&mut calculated, "Calculated sky")
        .on_hover_text(
            "Draw a sky worked out from the air and the suns, in place of the game's sky rooms.",
        )
        .changed()
    {
        let how = if calculated { "calculated" } else { "original" };
        changes.push(Change::Set("draw".into(), toml_edit::value(how)));
    }
    if !sky.calculated {
        return;
    }
    let mut rooms = sky.replaces.join(", ");
    ui.horizontal(|ui| {
        ui.label("Replaces")
            .on_hover_text("The game's sky rooms that are hidden, with commas between them.");
        let response = ui.add(egui::TextEdit::singleline(&mut rooms).desired_width(220.0));
        if response.changed() {
            let names: Array = rooms
                .split(',')
                .map(str::trim)
                .filter(|name| !name.is_empty())
                .collect();
            changes.push(Change::Set(
                "replaces".into(),
                Item::Value(Value::Array(names)),
            ));
        }
    });
    let air = &sky.air;
    egui::CollapsingHeader::new("Air").default_open(true).show(ui, |ui| {
        grid(ui, "sky air", |ui| {
            for (place, label, value, range, log, hint) in [
                ("air.brightness", "Brightness", air.brightness, 0.0..=5.0, false, "How bright the sky is against the suns' light."),
                ("air.white_suns", "White suns", air.white_suns, 0.0..=1.0, false, "How far the suns that light the air are white. Warm suns turn the sky gray."),
                ("air.gas", "Gas", air.gas, 0.0..=10.0, true, "The gas that makes a sky blue. 1 is the Earth's."),
                ("air.dust", "Dust", air.dust, 0.0..=50.0, true, "The dust that bleaches the horizon and glows around the suns. 1 is clear air on the Earth."),
                ("air.dust_height_km", "Dust height", air.dust_height_km, 0.05..=10.0, true, "How high the dust reaches, in kilometers."),
                ("air.dust_forward", "Dust glare", air.dust_forward, 0.0..=0.98, false, "More makes a brighter, smaller haze around the suns."),
                ("air.coarse_dust", "Coarse dust", air.coarse_dust, 0.0..=1.0, false, "The share of the dust's light that coarse grains send almost straight on. It makes the fierce glare around a sun."),
                ("air.coarse_forward", "Coarse glare", air.coarse_forward, 0.8..=0.98, false, "More makes that glare brighter and smaller."),
                ("air.high_dust", "High dust", air.high_dust, 0.0..=50.0, true, "A second layer of dust high up, which pales the sky overhead. 0 leaves it out."),
                ("air.high_dust_height_km", "High dust height", air.high_dust_height_km, 1.0..=40.0, false, "Where the high dust is thickest, in kilometers."),
                ("air.high_dust_depth_km", "High dust depth", air.high_dust_depth_km, 0.1..=20.0, true, "How far above and below that height it ends, in kilometers."),
                ("air.high_dust_forward", "High dust glare", air.high_dust_forward, 0.0..=0.98, false, "More makes the high dust brighter around the suns."),
                ("air.ozone", "Ozone", air.ozone, 0.0..=10.0, true, "Deepens the blue overhead."),
                ("air.gas_height_km", "Gas height", air.gas_height_km, 0.5..=30.0, true, "How high the gas reaches, in kilometers."),
                ("air.planet_km", "Planet radius", air.planet_km, 500.0..=20_000.0, true, "In kilometers. A small planet has a thin band of haze."),
            ] {
                slider(ui, changes, value, Slider { place, label, hint, range, log });
            }
            colour(ui, changes, ("air.gas_colour", "Gas color", "What the gas's own color is times. White is the Earth's air."), air.gas_colour);
            colour(ui, changes, ("air.dust_colour", "Dust color", "The share of each color the dust scatters, up to 1. It absorbs the rest."), air.dust_colour);
            colour(ui, changes, ("air.high_dust_colour", "High dust color", "The share of each color the high dust scatters, up to 1. It absorbs the rest."), air.high_dust_colour);
        });
    });
    let stars = &sky.stars;
    egui::CollapsingHeader::new("Stars").show(ui, |ui| {
        grid(ui, "sky stars", |ui| {
            for (place, label, value, range, log, hint) in [
                (
                    "stars.brightness",
                    "Brightness",
                    stars.brightness,
                    0.0..=5.0,
                    true,
                    "The light of the brightest star. 0 draws none.",
                ),
                (
                    "stars.amount",
                    "Amount",
                    stars.amount,
                    0.0..=1.0,
                    false,
                    "How many stars there are.",
                ),
                (
                    "stars.band",
                    "Galaxy",
                    stars.band,
                    0.0..=1.0,
                    true,
                    "The light of the galaxy's band across the sky.",
                ),
                (
                    "stars.from_deg",
                    "Hidden below",
                    stars.from_deg,
                    0.1..=60.0,
                    false,
                    "How far over the horizon the air dims the stars, in degrees.",
                ),
            ] {
                slider(
                    ui,
                    changes,
                    value,
                    Slider {
                        place,
                        label,
                        hint,
                        range,
                        log,
                    },
                );
            }
        });
    });
    egui::CollapsingHeader::new("Night eye").show(ui, |ui| {
        grid(ui, "sky night eye", |ui| {
            slider(
                ui,
                changes,
                sky.night_eye.strength,
                Slider {
                    place: "night_eye.strength",
                    label: "Strength",
                    hint: "How far dark places lose their color at night, as they do to the eye. By day it does nothing.",
                    range: 0.0..=1.0,
                    log: false,
                },
            );
            let label = ("night_eye.colour", "Color", "The hue of what the eye sees in the dark.");
            colour(ui, changes, label, sky.night_eye.colour);
        });
    });
    egui::CollapsingHeader::new("Mood")
        .default_open(true)
        .show(ui, |ui| {
            grid(ui, "sky mood", |ui| {
                colour(
                    ui,
                    changes,
                    (
                        "top.colour",
                        "Top color",
                        "What the sky shows straight up at a strength of 1.",
                    ),
                    sky.top.colour,
                );
                slider(
                    ui,
                    changes,
                    sky.top.strength,
                    Slider {
                        place: "top.strength",
                        label: "Top strength",
                        hint: "0 keeps the calculated color.",
                        range: 0.0..=1.0,
                        log: false,
                    },
                );
                slider(
                    ui,
                    changes,
                    sky.top_reach,
                    Slider {
                        place: "top.reach",
                        label: "Top falloff",
                        hint: "More keeps the pull closer to the top.",
                        range: 0.05..=4.0,
                        log: true,
                    },
                );
                colour(
                    ui,
                    changes,
                    (
                        "zenith.colour",
                        "Zenith color",
                        "What the clear sky shows high up at a strength of 1. The light around the suns stays.",
                    ),
                    sky.zenith.colour,
                );
                slider(
                    ui,
                    changes,
                    sky.zenith.strength,
                    Slider {
                        place: "zenith.strength",
                        label: "Zenith strength",
                        hint: "0 leaves the sky high up as it is.",
                        range: 0.0..=1.0,
                        log: false,
                    },
                );
                slider(
                    ui,
                    changes,
                    sky.zenith_from_deg,
                    Slider {
                        place: "zenith.from_deg",
                        label: "Zenith starts",
                        hint: "The height over the horizon where the zenith color starts, in degrees.",
                        range: 0.0..=60.0,
                        log: false,
                    },
                );
                slider(
                    ui,
                    changes,
                    sky.zenith_full_deg,
                    Slider {
                        place: "zenith.full_deg",
                        label: "Zenith is whole",
                        hint: "The height over the horizon where the zenith color is whole, in degrees.",
                        range: 5.0..=90.0,
                        log: false,
                    },
                );
                colour(
                    ui,
                    changes,
                    (
                        "horizon.colour",
                        "Horizon color",
                        "What the sky shows just over the horizon at a strength of 1.",
                    ),
                    sky.horizon.colour,
                );
                slider(
                    ui,
                    changes,
                    sky.horizon.strength,
                    Slider {
                        place: "horizon.strength",
                        label: "Horizon strength",
                        hint: "0 keeps the calculated color.",
                        range: 0.0..=1.0,
                        log: false,
                    },
                );
                slider(
                    ui,
                    changes,
                    sky.horizon_height_deg,
                    Slider {
                        place: "horizon.height_deg",
                        label: "Horizon height",
                        hint: "How high over the horizon the pull reaches, in degrees.",
                        range: 0.1..=45.0,
                        log: true,
                    },
                );
                colour(
                    ui,
                    changes,
                    (
                        "ground.colour",
                        "Far ground",
                        "The flat ground from the area to the horizon.",
                    ),
                    sky.ground,
                );
                slider(
                    ui,
                    changes,
                    sky.ground_veil_deg,
                    Slider {
                        place: "ground.veil_deg",
                        label: "Ground haze",
                        hint: "How far below the horizon dust hides the far ground, in degrees.",
                        range: 0.0..=30.0,
                        log: true,
                    },
                );
            });
        });
}
