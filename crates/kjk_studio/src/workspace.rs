//! Workspace trait and the three shipped kjk Studio workspaces:
//! **Scene**, **Scripts**, and **Agent** (plan section 5.2).
//!
//! No empty stubs for future workspaces are shipped; adding a future workspace
//! (such as Dialogue or Mod Manifest) is a matter of implementing [`Workspace`]
//! and adding its tab here.

use bevy::prelude::*;
use bevy_egui::egui;
use console::CameraRequest;
use kjk_game::scene::FlyCamera;

use crate::state::EditorState;
use crate::ui::UiState;

/// The three shipped workspaces of kjk Studio.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub(crate) enum WorkspaceId {
    #[default]
    Scene,
    Scripts,
    Agent,
}

impl WorkspaceId {
    pub(crate) const ALL: [WorkspaceId; 3] =
        [WorkspaceId::Scene, WorkspaceId::Scripts, WorkspaceId::Agent];

    pub(crate) fn hint(self) -> &'static str {
        match self {
            WorkspaceId::Scene => "3D level viewport, outliner, details, assets, and lighting.",
            WorkspaceId::Scripts => {
                "Project NWScript sources, compilation errors, and headless runs."
            }
            WorkspaceId::Agent => "Local agent link toggle, permissions, and live command log.",
        }
    }
}

/// Shared interface implemented by every kjk Studio workspace.
pub(crate) trait Workspace {
    fn id(&self) -> WorkspaceId;
    fn title(&self) -> &'static str;
    fn has_unsaved(&self, state: &EditorState) -> bool;
    fn uses_viewport(&self) -> bool;
    #[allow(clippy::too_many_arguments)]
    fn show(
        &self,
        root: &mut egui::Ui,
        ctx: &egui::Context,
        state: &mut EditorState,
        ui_state: &mut UiState,
        cameras: &Query<(&Camera, &GlobalTransform), With<FlyCamera>>,
        camera_request: &mut CameraRequest,
        looking: bool,
    );
}

pub(crate) struct SceneWorkspace;
pub(crate) struct ScriptsWorkspace;
pub(crate) struct AgentWorkspace;

impl Workspace for SceneWorkspace {
    fn id(&self) -> WorkspaceId {
        WorkspaceId::Scene
    }

    fn title(&self) -> &'static str {
        "Scene"
    }

    fn has_unsaved(&self, state: &EditorState) -> bool {
        state.editor.unsaved() || state.rules_unsaved
    }

    fn uses_viewport(&self) -> bool {
        true
    }

    fn show(
        &self,
        root: &mut egui::Ui,
        ctx: &egui::Context,
        state: &mut EditorState,
        ui_state: &mut UiState,
        cameras: &Query<(&Camera, &GlobalTransform), With<FlyCamera>>,
        camera_request: &mut CameraRequest,
        looking: bool,
    ) {
        // Render details before outliner applies deferred clicks so any focused
        // inspector field commits on lost_focus() before the target swaps (finding 54).
        crate::details::details(root, state, ui_state, camera_request, cameras);
        crate::outliner::outliner(root, state, ui_state, camera_request, cameras);
        if let Some((target, add, frame)) = ui_state.pending_select.take() {
            state.editor.select(Some(target), add && !frame);
            if frame {
                crate::ui::frame_selection(state, camera_request, cameras);
            }
        }
        crate::assets::assets(root, state, ui_state, cameras);
        crate::viewport::viewport(root, state, ui_state, cameras, looking);
        crate::conversations::conversation_window(ctx, state, ui_state);
        crate::items::adventure_window(ctx, state, ui_state);
        crate::lighting::room_levels(ctx, state);
        crate::sky::window(ctx, state);
        crate::far_haze::window(ctx, state);
        crate::look_tables::windows(ctx, state);
    }
}

impl Workspace for ScriptsWorkspace {
    fn id(&self) -> WorkspaceId {
        WorkspaceId::Scripts
    }

    fn title(&self) -> &'static str {
        "Scripts"
    }

    fn has_unsaved(&self, state: &EditorState) -> bool {
        state.drafts.values().any(|draft| draft.text != draft.saved)
    }

    fn uses_viewport(&self) -> bool {
        false
    }

    fn show(
        &self,
        root: &mut egui::Ui,
        _ctx: &egui::Context,
        state: &mut EditorState,
        ui_state: &mut UiState,
        _cameras: &Query<(&Camera, &GlobalTransform), With<FlyCamera>>,
        _camera_request: &mut CameraRequest,
        _looking: bool,
    ) {
        ui_state.viewport = egui::Rect::NOTHING;
        crate::scripts_ws::show_workspace(root, state, ui_state);
    }
}

impl Workspace for AgentWorkspace {
    fn id(&self) -> WorkspaceId {
        WorkspaceId::Agent
    }

    fn title(&self) -> &'static str {
        "Agent"
    }

    fn has_unsaved(&self, _state: &EditorState) -> bool {
        false
    }

    fn uses_viewport(&self) -> bool {
        false
    }

    fn show(
        &self,
        root: &mut egui::Ui,
        _ctx: &egui::Context,
        state: &mut EditorState,
        ui_state: &mut UiState,
        _cameras: &Query<(&Camera, &GlobalTransform), With<FlyCamera>>,
        _camera_request: &mut CameraRequest,
        _looking: bool,
    ) {
        ui_state.viewport = egui::Rect::NOTHING;
        crate::agent_ws::show_workspace(root, state, ui_state);
    }
}

/// Returns the active [`Workspace`] implementation for `id`.
pub(crate) fn active(id: WorkspaceId) -> &'static dyn Workspace {
    match id {
        WorkspaceId::Scene => &SceneWorkspace,
        WorkspaceId::Scripts => &ScriptsWorkspace,
        WorkspaceId::Agent => &AgentWorkspace,
    }
}

/// Returns cached project validation problems, recomputing only when
/// `state.editor.changes()` advances (finding 60).
fn cached_problems<'a>(
    state: &EditorState,
    ui_state: &'a mut UiState,
) -> &'a [studio_core::Problem] {
    let changes = state.editor.changes();
    let needs_refresh = ui_state
        .problems_cache
        .as_ref()
        .is_none_or(|(generation, _)| *generation != changes);
    if needs_refresh {
        let problems = state.editor.project.problems();
        ui_state.problems_cache = Some((changes, problems));
    }
    &ui_state
        .problems_cache
        .as_ref()
        .expect("problems cache populated")
        .1
}

/// What is wrong with the drawn area's sky: suns named twice, a file that
/// does not parse, and a bake made for another sky.
pub(crate) fn sky_problems(state: &EditorState) -> impl Iterator<Item = String> {
    let data = state.area_data.as_deref();
    let conflict = data
        .and_then(|data| data.sky_conflict())
        .map(str::to_string);
    let refused = (data.into_iter())
        .flat_map(kjk_game::area_data::AreaData::refused)
        .filter(|(system, _)| *system == kjk_game::area_data::System::Sky)
        .map(|(_, why)| format!("{why}. The last sky that parsed is kept"));
    let misfit = (state.bake_misfit.as_ref())
        .map(|why| format!("the bake no longer fits the sky: {why}. Bake the lighting again"));
    conflict.into_iter().chain(refused).chain(misfit)
}

/// Draws the workspace switcher tabs (`Scene | Scripts | Agent`) and Problems
/// toggle button inside the top bar.
pub(crate) fn switcher_bar(ui: &mut egui::Ui, state: &EditorState, ui_state: &mut UiState) {
    for ws_id in WorkspaceId::ALL {
        let ws = active(ws_id);
        let dirty = ws.has_unsaved(state);
        let label = if dirty {
            format!("{} *", ws.title())
        } else {
            ws.title().to_string()
        };
        let selected = ui_state.workspace == ws.id();
        if ui
            .selectable_label(selected, label)
            .on_hover_text(ws.id().hint())
            .clicked()
        {
            ui_state.workspace = ws.id();
        }
    }
    ui.separator();
    let problem_count = cached_problems(state, ui_state).len()
        + state.script_errors.len()
        + sky_problems(state).count();
    let label = if problem_count > 0 {
        format!("Problems ({problem_count})")
    } else {
        "Problems".to_string()
    };
    let text = if problem_count > 0 {
        egui::RichText::new(label).color(egui::Color32::from_rgb(255, 190, 90))
    } else {
        egui::RichText::new(label)
    };
    if ui
        .selectable_label(ui_state.show_problems, text)
        .on_hover_text("Show validation warnings and script compile errors.")
        .clicked()
    {
        ui_state.show_problems = !ui_state.show_problems;
    }
}

/// Collapsible Problems panel listing project validation warnings and script
/// compile errors.
pub(crate) fn problems_panel(root: &mut egui::Ui, state: &EditorState, ui_state: &mut UiState) {
    if !ui_state.show_problems {
        return;
    }
    egui::Panel::bottom("studio_problems")
        .default_size(130.0)
        .resizable(true)
        .show(root, |ui| {
            ui.horizontal(|ui| {
                ui.strong("Problems");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.small_button("Close").clicked() {
                        ui_state.show_problems = false;
                    }
                });
            });
            ui.separator();
            let project_problems = cached_problems(state, ui_state).to_vec();
            if project_problems.is_empty()
                && state.script_errors.is_empty()
                && sky_problems(state).next().is_none()
            {
                ui.label(egui::RichText::new("No problems found.").weak());
                return;
            }
            egui::ScrollArea::vertical().show(ui, |ui| {
                for (name, err) in &state.script_errors {
                    ui.horizontal(|ui| {
                        ui.label(
                            egui::RichText::new(format!("[script {name}]"))
                                .color(egui::Color32::from_rgb(255, 110, 110))
                                .strong(),
                        );
                        ui.label(err);
                        if ui.small_button("Open").clicked() {
                            ui_state.viewing = Some(name.clone());
                            ui_state.workspace = WorkspaceId::Scripts;
                        }
                    });
                }
                for problem in sky_problems(state) {
                    ui.horizontal(|ui| {
                        ui.label(
                            egui::RichText::new("[sky]")
                                .color(egui::Color32::from_rgb(255, 110, 110))
                                .strong(),
                        );
                        ui.label(problem);
                    });
                }
                for problem in &project_problems {
                    ui.horizontal(|ui| {
                        ui.label(
                            egui::RichText::new("[project]")
                                .color(egui::Color32::from_rgb(255, 195, 95))
                                .strong(),
                        );
                        ui.label(&problem.message);
                    });
                }
            });
        });
}

/// In-process project switcher modal shown when the user picks
/// "Open project…" (`file::Leave::Picker`) without restarting the process.
pub(crate) fn picker_overlay(ctx: &egui::Context, state: &mut EditorState, ui_state: &mut UiState) {
    if !ui_state.show_picker_overlay {
        ui_state.picker_overlay_recents = None;
        ui_state.picker_overlay_error = None;
        return;
    }
    let recents = ui_state
        .picker_overlay_recents
        .get_or_insert_with(crate::picker::load_recent_projects)
        .clone();
    let mut open = true;
    let mut chosen: Option<crate::file::Leave> = None;
    egui::Window::new("Switch Project")
        .open(&mut open)
        .collapsible(false)
        .default_width(480.0)
        .show(ctx, |ui| {
            ui.label("Recent mod folders:");
            ui.add_space(4.0);
            if recents.is_empty() {
                ui.label(egui::RichText::new("No recent projects recorded yet.").weak());
            } else {
                egui::ScrollArea::vertical()
                    .max_height(240.0)
                    .show(ui, |ui| {
                        for entry in &recents {
                            let label = format!("{} — {}", entry.name, entry.folder.display());
                            if ui.button(label).clicked() {
                                chosen = Some(crate::file::Leave::OpenProject {
                                    folder: entry.folder.clone(),
                                    game: entry.game.clone(),
                                    module: entry.module.clone(),
                                });
                            }
                        }
                    });
            }
            if let Some(err) = &ui_state.picker_overlay_error {
                ui.add_space(4.0);
                ui.colored_label(crate::theme::ERROR, err);
            }
            ui.separator();
            ui.horizontal(|ui| {
                if ui.button("Open mod folder…").clicked()
                    && let Some(folder) = rfd::FileDialog::new().pick_folder()
                {
                    match studio_core::Project::open(&folder) {
                        Ok(project) => {
                            ui_state.picker_overlay_error = None;
                            crate::picker::record_recent(&folder);
                            chosen = Some(crate::file::Leave::OpenProject {
                                folder,
                                game: project.game,
                                module: project.module,
                            });
                        }
                        Err(why) => {
                            ui_state.picker_overlay_error = Some(format!(
                                "{} is not a valid mod folder: {why}",
                                folder.display()
                            ));
                        }
                    }
                }
                if ui.button("Cancel").clicked() {
                    ui_state.show_picker_overlay = false;
                }
            });
        });
    if !open {
        ui_state.show_picker_overlay = false;
    }
    if let Some(leave) = chosen {
        ui_state.show_picker_overlay = false;
        ui_state.picker_overlay_recents = None;
        ui_state.picker_overlay_error = None;
        crate::file::want(state, &mut ui_state.file, leave);
    }
}
