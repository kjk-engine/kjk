//! The Agent workspace: AI access, what an AI may do, and the Agent log.

use bevy_egui::egui;
use mod_manager::access::{Access, Mode};
use studio_core::table;

use crate::ai::Ai;
use crate::theme;
use crate::ui::UiState;

/// What an AI may do while AI access is on.
const ALLOWED: [&str; 4] = [
    "Change the level, the scripts, the conversations, the items and the quests of the open project. You can undo each change.",
    "Take pictures of the view.",
    "Save, bake, test, and start the game. With Ask first in the kjk launcher, only you can do these.",
    "Open another mod in My mods or another level, make a new map, and close kjk Studio. When there are unsaved changes, kjk Studio asks you first. With Ask first in the kjk launcher, only you can add a level or a map to the project.",
];

/// The files that an AI uses.
const FILES: &str =
    "An AI uses only files in the kjk folder and in the folder of the open project.";

/// The box that turns AI access on and off. It answers what the player chose.
pub(crate) fn access_box(ui: &mut egui::Ui, on: bool) -> Option<bool> {
    let mut wanted = on;
    ui.checkbox(&mut wanted, "AI access")
        .on_hover_text(
            "While this is on, an AI app such as Claude Code can use kjk Studio. It is off each \
             time kjk Studio starts.",
        )
        .changed()
        .then_some(wanted)
}

/// What the player's choice in the launcher means for AIs.
fn mode_text(access: Access) -> &'static str {
    match (access.paused, access.mode) {
        (true, _) => "AI is paused in the kjk launcher. An AI can only read the project.",
        (_, Mode::Off) => "AI access is off in the kjk launcher. An AI can only read the project.",
        (_, Mode::Ask) => {
            "You chose Ask first in the kjk launcher. An AI can change the open project, and only \
             you can save, bake, test, start the game, or add a level or a map."
        }
        (_, Mode::Allow) => {
            "You chose Allow in the kjk launcher. An AI can change and save the open project."
        }
    }
}

fn list<'a>(ui: &mut egui::Ui, title: &str, lines: impl IntoIterator<Item = &'a str>) {
    ui.add_space(8.0);
    theme::section(ui, title);
    for line in lines {
        ui.horizontal_top(|ui| {
            ui.label("•");
            // A label beside another one wraps only when it is told to. Without
            // that, a long line would make the log narrow.
            ui.add(egui::Label::new(line).wrap());
        });
    }
}

/// The whole workspace.
pub(crate) fn show_workspace(root: &mut egui::Ui, ui_state: &mut UiState) {
    egui::Panel::left("agent_ws_sidebar")
        .default_size(560.0)
        .resizable(true)
        .show(root, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| about(ui, ui_state));
        });
    egui::CentralPanel::default().show(root, |ui| log(ui, &ui_state.ai));
}

fn about(ui: &mut egui::Ui, ui_state: &mut UiState) {
    let ai = &mut ui_state.ai;
    if let Some(on) = access_box(ui, ai.on()) {
        ui_state.ai_wanted = Some(on);
    }
    if ai.on() {
        let clients = ai.clients();
        if clients.is_empty() {
            ui.label("No AI app is connected.");
        } else {
            ui.horizontal_wrapped(|ui| {
                ui.label("Connected:");
                ui.colored_label(theme::AI, clients.join(", "));
            });
        }
        match ai.access() {
            Ok(access) => ui.label(mode_text(access)),
            Err(why) => ui.colored_label(theme::ERROR, why),
        };
    } else {
        ui.label("AI apps cannot use kjk Studio while AI access is off.");
    }
    if let Some(why) = &ai.no_pipe {
        ui.colored_label(theme::WARN, why);
    }
    list(ui, "An AI may", ALLOWED);
    list(
        ui,
        "Commands that only you can run",
        table::for_the_player().map(|row| row.text),
    );
    ui.add_space(8.0);
    ui.label(FILES);
    ui.add_space(8.0);
    theme::section(ui, "Without an AI app");
    ui.label("You can also paste a description of your selection into any chat with an AI.");
    if ui.button("Copy context").clicked() {
        ui_state.copy_asked = true;
    }
    if let Some(folder) = crate::agent::link_folder() {
        ui.add_space(8.0);
        ui.label("A program without MCP writes its commands into a file in this folder, such as inbox-1.txt:");
        ui.label(
            egui::RichText::new(folder.display().to_string())
                .monospace()
                .color(theme::INK_MUTED),
        );
    }
}

/// What AIs did, the newest line last.
fn log(ui: &mut egui::Ui, ai: &Ai) {
    ui.heading("Agent log");
    ui.separator();
    if ai.log.entries().next().is_none() {
        ui.label(egui::RichText::new("No AI has done anything here yet.").weak());
        return;
    }
    egui::ScrollArea::vertical()
        .stick_to_bottom(true)
        .auto_shrink(false)
        .show(ui, |ui| {
            for entry in ai.log.entries() {
                let color = if entry.ok { theme::INK } else { theme::ERROR };
                theme::by_ai(ui, &entry.who, &entry.says, color);
                ui.indent(entry.n, |ui| {
                    let line = format!("{}   {}", entry.line, entry.answer);
                    ui.label(egui::RichText::new(line).small().color(theme::INK_MUTED));
                });
            }
        });
}
