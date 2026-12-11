//! Navigation links panel (jumps and drops between walkable islands).
//!
//! Note for M3 (after Phase 5 rebase): wire `collision::jumps::link_lands`
//! here to display minimum running speed warnings (> 4.0 m/s, decision D6).

#![allow(clippy::too_many_arguments)]
use bevy_egui::egui;
use studio_core::Edit;

use crate::state::EditorState;
use crate::ui::UiState;

/// The links between floors, under the navigation mesh's facts while it
/// is shown: each link, whether a walker crosses it, and why not; a jump or
/// a drop added by two clicks on the floor.
pub(crate) fn nav_links(ui: &mut egui::Ui, state: &mut EditorState, ui_state: &mut UiState) {
    use studio_core::LinkKind;
    if !state.show_nav {
        return;
    }
    ui.separator();
    ui.label(egui::RichText::new("Nav links").strong());
    ui.label(
        egui::RichText::new(
            "Connect disconnected floors with jump (two-way) or drop (one-way down) links.",
        )
        .small(),
    );
    let links = state.editor.project.area_file.links.clone();
    let checks = state.nav_facts.as_ref().map(|nav| nav.links.clone());
    let mut remove = None;
    for (at, link) in links.iter().enumerate() {
        ui.horizontal(|ui| {
            let kind = if link.kind == LinkKind::Jump {
                "Jump"
            } else {
                "Drop"
            };
            let rise = link.to[2] - link.from[2];
            ui.label(format!("{} {kind}, {rise:+.1} m", at + 1));
            match checks.as_ref().and_then(|checks| checks.get(at)) {
                Some(Ok(())) => {
                    ui.colored_label(crate::theme::OK, "Valid");
                }
                Some(Err(why)) => {
                    ui.colored_label(crate::theme::ERROR, "Blocked")
                        .on_hover_text(why);
                }
                None => {}
            }
            if ui.small_button("Remove").clicked() {
                remove = Some(at);
            }
        });
        if let Some(Err(why)) = checks.as_ref().and_then(|checks| checks.get(at)) {
            ui.label(egui::RichText::new(why).small());
        }
    }
    if let Some(at) = remove {
        state.apply(Edit::RemoveLink(at));
    }
    match ui_state.placing_link {
        Some((_, None)) => {
            ui.label("Click start point on floor (Esc to cancel).");
        }
        Some((_, Some(_))) => {
            ui.label("Click landing point on floor.");
        }
        None => {
            ui.horizontal(|ui| {
                if ui
                    .button("Add jump")
                    .on_hover_text("Click start floor, then landing floor (two-way).")
                    .clicked()
                {
                    ui_state.placing_link = Some((LinkKind::Jump, None));
                }
                if ui
                    .button("Add drop")
                    .on_hover_text("Click upper ledge, then lower landing floor (one-way).")
                    .clicked()
                {
                    ui_state.placing_link = Some((LinkKind::Drop, None));
                }
            });
        }
    }
}
