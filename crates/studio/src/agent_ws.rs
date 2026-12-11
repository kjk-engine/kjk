//! Agent workspace: agent link toggle, permissions summary, and live command log.

#![allow(clippy::too_many_arguments)]
use bevy_egui::egui;

use crate::state::EditorState;
use crate::ui::UiState;

/// The Agent link box, at the menu bar's right end.
pub(crate) fn agent_link_box(ui: &mut egui::Ui, state: &mut EditorState, ui_state: &mut UiState) {
    let mut on = ui_state.link_on();
    let shown = match &ui_state.link {
        Some(link) => format!(
            "Active in {}: writes selection state to live.json and executes commands from \
             inbox.txt.",
            link.folder.display()
        ),
        None => "Share live editor state with a local AI agent via files and accept live \
                 commands through the Studio command bus."
            .to_string(),
    };
    if ui
        .checkbox(&mut on, "Agent link")
        .on_hover_text(shown)
        .changed()
    {
        ui_state.link = if on {
            match crate::agent::Link::open(false) {
                Ok(link) => {
                    state.say(format!("agent link on: {}", link.folder.display()));
                    Some(link)
                }
                Err(why) => {
                    state.say(format!("the agent link did not open: {why}"));
                    None
                }
            }
        } else {
            state.say("agent link off");
            None
        };
    }
}

/// Full-pane **Agent** workspace: agent link toggle, folder location,
/// permissions summary, active batch state, and live command log.
pub(crate) fn show_workspace(root: &mut egui::Ui, state: &mut EditorState, ui_state: &mut UiState) {
    egui::Panel::left("agent_ws_sidebar")
        .default_size(320.0)
        .resizable(true)
        .show(root, |ui| {
            ui.heading("Agent Link");
            ui.add_space(4.0);
            agent_link_box(ui, state, ui_state);
            ui.add_space(6.0);
            if let Some(link) = &ui_state.link {
                ui.label(
                    egui::RichText::new(format!("Folder: {}", link.folder.display())).monospace(),
                );
                ui.label(format!(
                    "Status: active ({} commands answered)",
                    link.answered_count()
                ));
                if link.batch_open() {
                    ui.label(
                        egui::RichText::new("Batch: open (edits collapse into one undo step)")
                            .color(egui::Color32::from_rgb(130, 220, 150)),
                    );
                }
            } else if let Some(folder) = crate::agent::Link::folder() {
                ui.label(
                    egui::RichText::new(format!("Link folder: {}", folder.display()))
                        .small()
                        .weak(),
                );
                ui.label(egui::RichText::new("Status: off (toggle above to enable).").weak());
            } else {
                ui.label(
                    egui::RichText::new("Set KJK_HOME to configure the agent link folder.").weak(),
                );
            }
            ui.separator();
            ui.strong("Permissions");
            ui.add_space(4.0);
            ui.label("Allowed through inbox.txt:");
            for item in [
                "• Scene edits (objects, props, panels, boxes, lights, lamps, nav links)",
                "• Scripts, conversations, items, quests, and templates",
                "• Batched undo (`begin` / `end`), camera framing, screenshots",
                "• Exporting to the Studio exports folder and saving",
            ] {
                ui.label(egui::RichText::new(item).small());
            }
            ui.add_space(4.0);
            ui.label("Refused for safety (window only):");
            for item in [
                "• Opening, closing, or switching projects without user approval",
                "• Taking or discarding crash recovery copies",
                "• Writing files outside the project, link, or exports folders",
            ] {
                ui.label(egui::RichText::new(item).small().weak());
            }
            ui.separator();
            if ui.button("Copy selection context to clipboard").clicked() {
                ui_state.copy_asked = true;
            }
        });
    egui::CentralPanel::default().show(root, |ui| {
        ui.heading("Live Agent Command Log");
        ui.separator();
        if let Some(link) = &ui_state.link {
            let entries = link.recent_answers();
            if entries.is_empty() {
                ui.label(
                    egui::RichText::new(
                        "No commands received yet. Write one command per line into inbox.txt.",
                    )
                    .weak(),
                );
            } else {
                egui::ScrollArea::vertical()
                    .stick_to_bottom(true)
                    .show(ui, |ui| {
                        for (num, cmd, reply) in entries {
                            ui.horizontal_wrapped(|ui| {
                                ui.label(egui::RichText::new(format!("#{num}")).monospace().weak());
                                ui.label(egui::RichText::new(cmd).monospace().strong());
                                ui.label("→");
                                ui.label(reply);
                            });
                        }
                    });
            }
        } else {
            ui.label(
                egui::RichText::new("Enable Agent link in the left panel to inspect live traffic.")
                    .weak(),
            );
        }
    });
}
