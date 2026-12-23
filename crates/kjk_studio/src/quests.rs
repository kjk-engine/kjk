//! Quest journal editor: the project's own quests, and the game's quests to
//! look at.

#![allow(clippy::too_many_arguments)]
use bevy_egui::egui;

use crate::state::{self, EditorState};
use crate::ui::{UiState, ViewTab};

/// The project's own quests in its window, a new one, and the game's quests to
/// look at.
pub(crate) fn adventure_quests(
    ui: &mut egui::Ui,
    state: &EditorState,
    ui_state: &mut UiState,
    command: &mut Vec<String>,
) {
    let journal = state::journal(state);
    let (own, of_game): (Vec<String>, Vec<String>) = studio_core::journal::tags(&journal)
        .into_iter()
        .partition(|tag| state::own_quest(state, tag));
    let quests: Vec<studio_core::journal::Shown> = (own.iter())
        .filter_map(|tag| state::shown_quest(state, &journal, tag))
        .collect();
    let other_files = (state.setup.of_records(fmt_odyssey::ResType::JRL))
        .filter(|thing| thing.file != studio_core::project::QUESTS_REC_REL);
    let mut elsewhere = false;
    for thing in other_files {
        elsewhere = true;
        ui.label(state::by_record("changes to the journal", &thing.file));
    }
    if quests.is_empty() && !elsewhere {
        ui.label("No custom quests yet.");
    }
    for (tag, name, entries) in quests {
        egui::CollapsingHeader::new(format!("{name} ({tag})"))
            .id_salt(("quest", &tag))
            .show(ui, |ui| {
                for (id, text, end) in &entries {
                    ui.horizontal(|ui| {
                        ui.label(entry_name(*id, *end));
                        let key = format!("quest entry {tag} {id}");
                        if let Some(typed) =
                            crate::items::kept_text(ui, ui_state, &key, text, (340.0, 2))
                            && !typed.is_empty()
                        {
                            let entry = state::TypedText::QuestEntry {
                                tag: tag.clone(),
                                id: *id,
                                end: *end,
                            };
                            ui_state.typed_texts.push((entry, typed));
                        }
                    });
                    let adders = ui_state.quest_adders.of(state, &tag, *id);
                    ui.indent(("quest adders", &tag, *id), |ui| {
                        quest_adders(ui, ui_state, (&tag, *id), &adders, command);
                    });
                }
                ui.label("Add journal entry (ID and text):");
                ui.horizontal(|ui| {
                    let id = crate::items::new_text(
                        ui,
                        ui_state,
                        &format!("new entry id {tag}"),
                        "10",
                        40.0,
                    );
                    let text = crate::items::new_text(
                        ui,
                        ui_state,
                        &format!("new entry text {tag}"),
                        "",
                        260.0,
                    );
                    let good = id.parse::<u32>().is_ok() && !text.is_empty();
                    for (button, verb) in [("Add entry", "entry"), ("Add final entry", "end")] {
                        if ui.add_enabled(good, egui::Button::new(button)).clicked() {
                            command.push(format!("quest {verb} {tag} {id} {text}"));
                            ui_state.texts.remove(&format!("new entry id {tag}"));
                            ui_state.texts.remove(&format!("new entry text {tag}"));
                        }
                    }
                });
                if ui.button("Delete quest").clicked() {
                    command.push(format!("quest drop {tag}"));
                }
            });
    }
    ui.add_space(4.0);
    ui.label("Create a new quest (script tag and journal title):");
    ui.horizontal(|ui| {
        let tag = crate::items::new_text(ui, ui_state, "new quest tag", "kje_quest", 110.0);
        let name = crate::items::new_text(ui, ui_state, "new quest name", "The Lost Tomb", 220.0);
        let good = studio_core::journal::tag_problem(&tag).is_none() && !name.is_empty();
        if ui
            .add_enabled(good, egui::Button::new("Create quest"))
            .clicked()
        {
            command.push(format!("quest new {tag} {name}"));
            ui_state.texts.remove("new quest tag");
            ui_state.texts.remove("new quest name");
        }
    });
    if !of_game.is_empty() {
        ui.add_space(4.0);
        game_quests(ui, state, &journal, &of_game);
    }
}

/// The quests `tags` of the game and of the mods that this mod needs. Studio
/// does not change them (`state::journal_to_change`), so their texts have no
/// fields.
fn game_quests(
    ui: &mut egui::Ui,
    state: &EditorState,
    journal: &fmt_odyssey::gff::Gff,
    tags: &[String],
) {
    egui::CollapsingHeader::new(format!("Quests of the game ({})", tags.len()))
        .id_salt("quests of the game")
        .show(ui, |ui| {
            ui.label("A mod cannot change these quests. It can add its own quests.");
            for tag in tags {
                let Some((tag, name, entries)) = state::shown_quest(state, journal, tag) else {
                    continue;
                };
                let title = if name.is_empty() {
                    tag.clone()
                } else {
                    format!("{name} ({tag})")
                };
                egui::CollapsingHeader::new(title)
                    .id_salt(("quest of the game", &tag))
                    .show(ui, |ui| {
                        for (id, text, end) in &entries {
                            ui.label(format!("{}: {text}", entry_name(*id, *end)));
                        }
                    });
            }
        });
}

/// The number of a quest's entry, and whether it completes the quest.
fn entry_name(id: u32, end: bool) -> String {
    let closes = if end { " (completes quest)" } else { "" };
    format!("{id}{closes}")
}

/// Under a quest's entry: what adds it, each with a button that opens it.
/// A script opens in the script viewer, and a conversation's line in the
/// conversation window. An entry that nothing adds offers a new script that
/// adds it.
pub(crate) fn quest_adders(
    ui: &mut egui::Ui,
    ui_state: &mut UiState,
    (tag, id): (&str, u32),
    adders: &[crate::quest_links::Adder],
    command: &mut Vec<String>,
) {
    use crate::quest_links::Adder;
    let small = |text: String| egui::RichText::new(text).small();
    if adders.is_empty() {
        ui.horizontal_wrapped(|ui| {
            ui.label(small(
                "Not triggered by any script or conversation yet.".into(),
            ));
            if ui
                .small_button("New script")
                .on_hover_text(
                    "Generate and open a script that adds this entry (assign it to an object or \
                     level event to trigger it).",
                )
                .clicked()
            {
                command.push(format!("quest script {tag} {id}"));
                ui_state.view_tab = ViewTab::Source;
            }
        });
        return;
    }
    for adder in adders {
        ui.horizontal_wrapped(|ui| {
            ui.label(small(crate::quest_links::sentences(adder)));
            match adder {
                Adder::Script { name, .. } => {
                    if ui
                        .small_button("Open")
                        .on_hover_text(format!("Open \"{name}\" in the Script editor."))
                        .clicked()
                    {
                        command.push(format!("script edit {name}"));
                        ui_state.view_tab = ViewTab::Source;
                    }
                }
                Adder::Line {
                    conversation,
                    side,
                    index,
                    ..
                } => {
                    if ui
                        .small_button("Open")
                        .on_hover_text(format!("Open \"{conversation}\" at this line."))
                        .clicked()
                    {
                        ui_state.dialog_open = Some(conversation.clone());
                        ui_state.dialog_selected = Some((*side, *index, None));
                    }
                }
            }
        });
    }
}
