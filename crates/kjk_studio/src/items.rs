//! Adventure window and custom item editor (name, description, value, properties).

#![allow(clippy::too_many_arguments)]
use bevy_egui::egui;
use fmt_odyssey::ResType;
use studio_core::{Kind, Target};

use crate::details::row_name;
use crate::state::{self, EditorState};
use crate::ui::UiState;

/// A field's text tidied: each run of spaces is one space, and no line
/// starts or ends with one. A text of several `lines` keeps its line
/// breaks, but none before its first line or after its last. Another text
/// is one line.
pub(crate) fn tidied(text: &str, lines: bool) -> String {
    let line = |line: &str| line.split_whitespace().collect::<Vec<_>>().join(" ");
    if lines {
        let tidy: Vec<String> = text.lines().map(line).collect();
        tidy.join("\n").trim_matches('\n').to_string()
    } else {
        line(text)
    }
}

/// A text field that keeps what is typed until the typing is done. The
/// text to change `now` to, once the field is left with another text.
///
/// A field of several rows keeps its line breaks, and both texts are
/// tidied alike before they are held against each other (`tidied`). Every
/// line break became a space, and only the typed text was tidied. So a
/// description could not have paragraphs, and a text that had a line break
/// or two spaces in a row counted as changed once its field was clicked
/// into and left again.
pub(crate) fn kept_text(
    ui: &mut egui::Ui,
    ui_state: &mut UiState,
    key: &str,
    now: &str,
    (width, rows): (f32, usize),
) -> Option<String> {
    let text = (ui_state.texts.entry(key.to_string())).or_insert_with(|| now.to_string());
    let edit = if rows > 1 {
        egui::TextEdit::multiline(text).desired_rows(rows)
    } else {
        egui::TextEdit::singleline(text)
    };
    let response = ui.add(edit.desired_width(width));
    if response.lost_focus() {
        let typed = tidied(&ui_state.texts.remove(key)?, rows > 1);
        return (typed != tidied(now, rows > 1)).then_some(typed);
    }
    if !response.has_focus() {
        ui_state.texts.remove(key);
    }
    None
}

/// A field of the window that stays as typed until its button is pressed.
pub(crate) fn new_text(
    ui: &mut egui::Ui,
    ui_state: &mut UiState,
    key: &str,
    hint: &str,
    width: f32,
) -> String {
    let text = ui_state.texts.entry(key.to_string()).or_default();
    ui.add(
        egui::TextEdit::singleline(text)
            .hint_text(hint)
            .desired_width(width),
    );
    text.trim().to_string()
}

/// The window of the project's own items and quests (`studio_core::items`,
/// `studio_core::item_props`, `studio_core::journal`). Each change is one of
/// the `edit item` and `edit quest` commands.
pub(crate) fn adventure_window(
    ctx: &egui::Context,
    state: &mut EditorState,
    ui_state: &mut UiState,
) {
    if !ui_state.adventure_open {
        return;
    }
    let mut open = true;
    let mut command: Vec<String> = Vec::new();
    egui::Window::new("Items & quests")
        .open(&mut open)
        .default_width(460.0)
        .default_height(520.0)
        .show(ctx, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| {
                ui.heading("Items");
                adventure_items(ui, state, ui_state, &mut command);
                ui.separator();
                ui.heading("Quests");
                crate::quests::adventure_quests(ui, state, ui_state, &mut command);
            });
        });
    ui_state.adventure_open = open;
    state.pending_commands.extend(command);
}

/// An item that a record of the mod makes, to be read.
fn item_of_record(
    ui: &mut egui::Ui,
    state: &EditorState,
    thing: &studio_core::Thing,
    item: &fmt_odyssey::gff::Gff,
) {
    let (shown, text) = studio_core::items::shown(item);
    let title = if shown.is_empty() {
        thing.name.clone()
    } else {
        format!("{shown} ({})", thing.name)
    };
    egui::CollapsingHeader::new(title)
        .id_salt(("item of a record", &thing.name))
        .default_open(true)
        .show(ui, |ui| {
            if !text.is_empty() {
                ui.label(text);
            }
            let cost = item.root.int("Cost").unwrap_or(0);
            ui.label(format!("Value: {cost} credits"));
            for property in state::properties_shown(state, item) {
                ui.label(property);
            }
            ui.label(egui::RichText::new(state::by_record("this item", &thing.file)).small());
        });
}

/// The items of the project in its window, and a new one.
pub(crate) fn adventure_items(
    ui: &mut egui::Ui,
    state: &EditorState,
    ui_state: &mut UiState,
    command: &mut Vec<String>,
) {
    let items: Vec<(String, studio_core::Template)> = (state.editor.project.templates.iter())
        .filter(|(_, made)| made.restype == ResType::UTI)
        .map(|(name, made)| (name.clone(), made.clone()))
        .collect();
    let of_records: Vec<studio_core::Thing> =
        state.setup.of_records(ResType::UTI).cloned().collect();
    if items.is_empty() && of_records.is_empty() {
        ui.label("No custom items yet.");
    }
    // What the selection can be given: a creature's, a store's or a
    // container's items.
    let holder = match state.editor.selected {
        Some(Target::Object(kind @ (Kind::Creature | Kind::Placeable | Kind::Store), index)) => {
            state
                .editor
                .entry(kind, index)
                .map(|entry| state.tag_of(&entry))
        }
        _ => None,
    };
    let few = items.len() <= 3;
    for (name, made) in items {
        let (shown, text) = studio_core::items::shown(&made.gff);
        let title = if shown.is_empty() {
            name.clone()
        } else {
            format!("{shown} ({name})")
        };
        egui::CollapsingHeader::new(title)
            .id_salt(("item", &name))
            .default_open(few)
            .show(ui, |ui| {
                ui.label(format!("Based on {}", made.from));
                ui.horizontal_wrapped(|ui| {
                    let give = match &holder {
                        Some(tag) => format!("Add to {tag}"),
                        None => "Add to selected object".to_string(),
                    };
                    if ui
                        .add_enabled(holder.is_some(), egui::Button::new(give))
                        .on_hover_text(
                            "Add this item to the selected creature, store, or placeable (enables \
                             container flag if needed).",
                        )
                        .on_disabled_hover_text("Select a creature, store, or placeable first.")
                        .clicked()
                    {
                        command.push(format!("item give {name}"));
                    }
                });
                ui.horizontal(|ui| {
                    ui.label("Name");
                    let key = format!("item name {name}");
                    if let Some(typed) = kept_text(ui, ui_state, &key, &shown, (260.0, 1))
                        && !typed.is_empty()
                    {
                        // Finding 54: route through typed_texts so edits commit before Save/Play.
                        ui_state
                            .typed_texts
                            .push((state::TypedText::ItemName(name.clone()), typed));
                    }
                });
                ui.label("Description");
                let key = format!("item text {name}");
                if let Some(typed) = kept_text(ui, ui_state, &key, &text, (400.0, 3)) {
                    (ui_state.typed_texts).push((state::TypedText::ItemText(name.clone()), typed));
                }
                ui.horizontal(|ui| {
                    ui.label("Value (credits)");
                    let cost = made.gff.root.int("Cost").unwrap_or(0).to_string();
                    let key = format!("item cost {name}");
                    if let Some(typed) = kept_text(ui, ui_state, &key, &cost, (80.0, 1)) {
                        // Finding 54: route through typed_texts so edits commit before Save/Play.
                        ui_state
                            .typed_texts
                            .push((state::TypedText::ItemCost(name.clone()), typed));
                    }
                });
                ui.label("Properties");
                let properties = state::properties_shown(state, &made.gff);
                if properties.is_empty() {
                    ui.label(egui::RichText::new("None").small());
                }
                for (at, property) in properties.iter().enumerate() {
                    ui.horizontal(|ui| {
                        if ui.small_button("Remove").clicked() {
                            command.push(format!("item property {name} remove {at}"));
                        }
                        ui.label(property);
                    });
                }
                new_property(ui, state, ui_state, &name, command);
                if ui
                    .button("Delete item")
                    .on_hover_text(
                        "Remove this item from the project. Existing inventory \
                                    references are not removed.",
                    )
                    .clicked()
                {
                    command.push(format!("item drop {name}"));
                }
            });
    }
    for thing in of_records {
        if let Some(gff) = state.template_gff(&thing.name, ResType::UTI) {
            item_of_record(ui, state, &thing, &gff);
        }
    }
    ui.add_space(4.0);
    ui.label("Create a custom item by copying a base game item:");
    egui::Grid::new("new item").num_columns(2).show(ui, |ui| {
        ui.label("Base item");
        let base = ui_state.texts.entry("new item base".into()).or_default();
        let picked =
            crate::choose::field(ui, "new item base", base, ("Energy Shield", 220.0), || {
                crate::choose::game_items(state).to_vec()
            });
        let base = base.trim().to_ascii_lowercase();
        let base_known = state.setup.items.binary_search(&base).is_ok();
        ui.end_row();
        // A base picked while the name is empty names the new item after
        // it, which the field can then change.
        if picked.picked.is_some()
            && ui_state
                .texts
                .get("new item name")
                .is_none_or(|name| name.trim().is_empty())
        {
            ui_state
                .texts
                .insert("new item name".into(), free_item_name(state, &base));
        }
        ui.label("Template ID");
        let name =
            new_text(ui, ui_state, "new item name", "kje_reward", 220.0).to_ascii_lowercase();
        ui.end_row();
        let problem = if base.is_empty() {
            Some("Select a base item.".to_string())
        } else if !base_known {
            Some(format!("Base item \"{base}\" not found."))
        } else if name.is_empty() {
            Some("Enter a template ID.".to_string())
        } else if let Some(problem) = studio_core::items::name_problem(&name) {
            Some(problem)
        } else if item_name_taken(state, &name) {
            Some(format!("Item \"{name}\" already exists."))
        } else {
            None
        };
        ui.label("");
        ui.horizontal(|ui| {
            if ui
                .add_enabled(problem.is_none(), egui::Button::new("Create item"))
                .clicked()
            {
                command.push(format!("item new {name} {base}"));
                ui_state.texts.remove("new item name");
                ui_state.texts.remove("new item base");
            }
            if let Some(problem) = problem {
                ui.label(egui::RichText::new(problem).small().weak());
            }
        });
        ui.end_row();
    });
}

/// Whether an item named `name` exists already: the project's or the
/// game's.
fn item_name_taken(state: &EditorState, name: &str) -> bool {
    state.editor.project.templates.contains_key(name)
        || state.setup.resolver.find(name, ResType::UTI).is_some()
}

/// A name for a new item copied from `base` that no item has: `p_` and
/// the base's name without its leading `g_`, with a number after it when
/// that is taken.
fn free_item_name(state: &EditorState, base: &str) -> String {
    let stem: String = base.trim_start_matches("g_").chars().take(11).collect();
    (0..100)
        .map(|n| {
            if n == 0 {
                format!("p_{stem}")
            } else {
                format!("p_{stem}_{n}")
            }
        })
        .find(|name| !item_name_taken(state, name))
        .unwrap_or_else(|| format!("p_{stem}"))
}

/// The pickers that choose a property for the item `name`, and the button
/// that adds it.
fn new_property(
    ui: &mut egui::Ui,
    state: &EditorState,
    ui_state: &mut UiState,
    name: &str,
    command: &mut Vec<String>,
) {
    let (kind, mut subtype, mut value, mut param) =
        (ui_state.new_property.get(name).copied()).unwrap_or((None, 0, 0, 0));
    let mut chosen = kind;
    ui.horizontal_wrapped(|ui| {
        let kinds = crate::details::table_rows(state, ui_state, "itempropdef");
        let shown = kind.map_or_else(|| "Add property…".to_string(), |row| row_name(&kinds, row));
        let id = format!("property kind {name}");
        if let Some(row) = crate::details::row_picker(ui, ui_state, &kinds, (&id, &shown), kind) {
            (chosen, subtype, value, param) = (Some(row), 0, 0, 0);
        }
        let Some(row) = chosen else {
            return;
        };
        let Some(of) = state::property_kind(state, row) else {
            return;
        };
        let mut pick = |ui: &mut egui::Ui, table: &str, what: &str, now: &mut u16| {
            let rows = crate::details::table_rows(state, ui_state, table);
            if rows.is_empty() {
                return;
            }
            let id = format!("property {what} {name}");
            if let Some(row) = crate::details::row_picker(
                ui,
                ui_state,
                &rows,
                (&id, &row_name(&rows, *now)),
                Some(*now),
            ) {
                *now = row;
            }
        };
        if let Some(table) = &of.subtypes {
            pick(ui, table, "subtype", &mut subtype);
        }
        if let Some((_, table)) = &of.values {
            pick(ui, table, "value", &mut value);
        }
        if let Some((_, table)) = state::param_table(state, &of, subtype) {
            pick(ui, &table, "parameter", &mut param);
        }
        if ui.button("Add").clicked() {
            command.push(format!(
                "item property {name} add {row} {subtype} {value} {param}"
            ));
        }
    });
    ui_state
        .new_property
        .insert(name.to_string(), (chosen, subtype, value, param));
}
