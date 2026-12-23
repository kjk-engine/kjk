//! The File menu, unsaved-changes prompt, New map dialog, and in-process
//! project and level switching (plan sections 5.6 and 5.12, findings 49, 58).
//!
//! Because kjk Studio keeps zero process-wide mod or project globals, opening
//! another project, switching levels, creating a new map, or returning to the
//! picker all happen in-process without restarting the executable.

use std::path::PathBuf;

use bevy::prelude::*;
use bevy::window::WindowCloseRequested;
use bevy_egui::egui;
use kjk_game::scene::set_primary_scene_commands;

use crate::state::EditorState;
use crate::ui::UiState;

/// What leaving the current level does (all handled in-process).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Leave {
    /// Closes kjk Studio.
    Quit,
    /// Returns to the project and level picker.
    Picker,
    /// Opens another project folder in-process.
    OpenProject {
        folder: PathBuf,
        game: String,
        module: String,
    },
    /// Switches to (or adds) another level inside the current project.
    SwitchLevel { module: String },
    /// Creates a new map in the current project and switches to it.
    NewMap {
        name: String,
        base: String,
        title: String,
    },
}

/// What the File menu and its dialogs hold.
#[derive(Default)]
pub(crate) struct FileState {
    /// Action waiting on the "Save changes?" prompt.
    pub(crate) asking: Option<Leave>,
    /// Action ready to execute once the frame completes.
    pub(crate) leaving: Option<Leave>,
    /// The frames since the drawn scene was let go of for the level or
    /// project that `leaving` opens (`leave`), or `None`.
    released: Option<u8>,
    /// Name typed for a new map while its dialog is open.
    pub(crate) new_map: Option<String>,
    /// Inline validation error shown inside the New map modal (finding 58).
    pub(crate) new_map_error: Option<String>,
    /// Cached list of recent projects.
    recent: Option<(std::time::Instant, Vec<crate::picker::Found>)>,
    /// Filter text inside the "Add level" submenu.
    level_filter: String,
}

const RECENT_AGE: std::time::Duration = std::time::Duration::from_secs(10);

/// Requests `leave`, prompting first when unsaved changes exist.
pub(crate) fn want(state: &EditorState, file: &mut FileState, leave: Leave) {
    if state.unsaved() {
        file.asking = Some(leave);
    } else {
        file.leaving = Some(leave);
    }
}

/// Validates and queues an in-process switch to `module` in the open project.
fn to_level(state: &EditorState, file: &mut FileState, module: &str) -> Result<(), String> {
    let module = module.to_ascii_lowercase();
    let project = &state.editor.project;
    if module == project.module {
        return Err(format!("{module} is already open."));
    }
    if !project
        .level_list()
        .iter()
        .any(|(level, _)| *level == module)
        && state.setup.modules.binary_search(&module).is_err()
    {
        return Err(format!("Module \"{module}\" not found in game install."));
    }
    want(state, file, Leave::SwitchLevel { module });
    Ok(())
}

/// Validates a new map name against the project's levels, `others` areas
/// (finding 58), and install modules.
fn validate_new_map(state: &EditorState, name: &str) -> Result<Leave, String> {
    let name = name.trim().to_ascii_lowercase();
    if let Some(problem) = studio_core::file_name_problem(&name) {
        return Err(problem);
    }
    if name.len() > 12 {
        return Err("Map name must be at most 12 characters.".into());
    }
    let project = &state.editor.project;
    if project.level_list().iter().any(|(level, _)| *level == name) || project.has_area(&name) {
        return Err(format!(
            "Project already has a level or area named \"{name}\"."
        ));
    }
    if project.others.contains_key(&name) {
        return Err(format!(
            "Project already modifies another area named \"{name}\"."
        ));
    }
    if state.setup.modules.binary_search(&name).is_ok() {
        return Err(format!(
            "Game install already has a module named \"{name}\"."
        ));
    }
    let base = project
        .map
        .as_ref()
        .map_or(project.module.clone(), |map| map.base.clone());
    Ok(Leave::NewMap {
        title: name.clone(),
        name,
        base,
    })
}

/// `edit ui file ...`, `edit ui quit` and `edit ui confirm ...`.
pub(crate) fn command(
    state: &mut EditorState,
    file: &mut FileState,
    words: &[&str],
) -> Option<Result<(), String>> {
    Some(match words {
        ["file", "open"] => {
            want(state, file, Leave::Picker);
            Ok(())
        }
        ["file", "open", name] => {
            let ja = vfs::Game::JediAcademy.key();
            let named: Vec<crate::picker::Found> = (crate::picker::projects().into_iter())
                .filter(|found| {
                    found.name.eq_ignore_ascii_case(name) || found.id.eq_ignore_ascii_case(name)
                })
                .collect();
            (named.iter().find(|found| found.game != ja))
                .or(named.first())
                .map(|found| {
                    want(
                        state,
                        file,
                        Leave::OpenProject {
                            folder: found.folder.clone(),
                            game: found.game.clone(),
                            module: found.module.clone(),
                        },
                    )
                })
                .ok_or_else(|| format!("Project \"{name}\" not found."))
        }
        ["file", "level", module] => to_level(state, file, module),
        ["file", "new", name] => {
            validate_new_map(state, name).map(|leave| want(state, file, leave))
        }
        ["quit"] => {
            want(state, file, Leave::Quit);
            Ok(())
        }
        ["confirm", answer @ ("save" | "discard" | "cancel")] => answer_prompt(state, file, answer),
        _ => return None,
    })
}

fn answer_prompt(
    state: &mut EditorState,
    file: &mut FileState,
    answer: &str,
) -> Result<(), String> {
    let Some(leave) = file.asking.take() else {
        return Ok(());
    };
    match answer {
        "save" => {
            crate::state::save(state)
                .map_err(|why| format!("Save failed; level kept open: {why}"))?;
            file.leaving = Some(leave);
        }
        "discard" => file.leaving = Some(leave),
        _ => {}
    }
    Ok(())
}

/// The File menu at the start of the menu bar.
pub(crate) fn menu(ui: &mut egui::Ui, state: &mut EditorState, ui_state: &mut UiState) {
    let file = &mut ui_state.file;
    ui.menu_button("File", |ui| {
        if ui
            .button("Back to picker")
            .on_hover_text("Close this level and open the project and level picker.")
            .clicked()
        {
            want(state, file, Leave::Picker);
            ui.close();
        }
        if ui
            .button("Open project folder…")
            .on_hover_text("Open any kjk Studio mod folder on disk.")
            .clicked()
        {
            if let Some(folder) = rfd::FileDialog::new().pick_folder() {
                match studio_core::Project::open(&folder) {
                    Ok(proj) => {
                        crate::picker::record_recent(&folder);
                        want(
                            state,
                            file,
                            Leave::OpenProject {
                                folder,
                                game: proj.game,
                                module: proj.module,
                            },
                        );
                    }
                    Err(why) => state.say(format!("Could not open project folder: {why}")),
                }
            }
            ui.close();
        }
        let current = state.editor.project.folder.clone();
        if (file.recent.as_ref()).is_none_or(|(read, _)| read.elapsed() > RECENT_AGE) {
            file.recent = Some((std::time::Instant::now(), crate::picker::projects()));
        }
        let recent = file.recent.as_ref().map_or(&[][..], |(_, found)| found);
        let others: Vec<crate::picker::Found> = recent
            .iter()
            .filter(|found| found.folder != current)
            .take(10)
            .cloned()
            .collect();
        ui.menu_button("Open recent", |ui| {
            if others.is_empty() {
                ui.label("No recent projects");
            }
            for found in others {
                if ui
                    .button(format!("{}   {} {}", found.name, found.game, found.module))
                    .clicked()
                {
                    want(
                        state,
                        file,
                        Leave::OpenProject {
                            folder: found.folder.clone(),
                            game: found.game.clone(),
                            module: found.module.clone(),
                        },
                    );
                    ui.close();
                }
            }
        });
        let project = &state.editor.project;
        {
            let levels = project.level_list();
            let editing = project.module.clone();
            ui.menu_button("Project levels", |ui| {
                for (module, area) in levels {
                    let label = format!("{module}   ({area})");
                    if module == editing {
                        ui.add_enabled(false, egui::Button::new(format!("{label} (current)")));
                    } else if ui
                        .button(label)
                        .on_hover_text("Switch to this level in-process.")
                        .clicked()
                    {
                        if let Err(why) = to_level(state, file, &module) {
                            state.say(why);
                        }
                        ui.close();
                    }
                }
                ui.separator();
                ui.menu_button("Add level", |ui| {
                    ui.label("Add an existing game level to this project:");
                    ui.add(
                        egui::TextEdit::singleline(&mut file.level_filter)
                            .hint_text("Filter (e.g. danm14)")
                            .desired_width(180.0),
                    );
                    let needle = file.level_filter.to_ascii_lowercase();
                    let mut picked = None;
                    egui::ScrollArea::vertical()
                        .max_height(300.0)
                        .show(ui, |ui| {
                            for module in state
                                .setup
                                .modules
                                .iter()
                                .filter(|module| needle.is_empty() || module.contains(&needle))
                                .take(200)
                            {
                                if ui.button(module).clicked() {
                                    picked = Some(module.clone());
                                }
                            }
                        });
                    if let Some(module) = picked {
                        if let Err(why) = to_level(state, file, &module) {
                            state.say(why);
                        }
                        ui.close();
                    }
                });
            });
        }
        if ui
            .button("New map…")
            .on_hover_text(
                "Create a new map in this project, inheriting lighting, fog, and audio from this \
                 level.",
            )
            .clicked()
        {
            file.new_map = Some(String::new());
            file.new_map_error = None;
            ui.close();
        }
        ui.separator();
        let save_keys = state.keys.map.shown(crate::keys::Action::Save);
        if ui.button(format!("Save    {save_keys}")).clicked() {
            state.pending_commands.push("save".into());
            ui.close();
        }
        if ui
            .button("Export .kjkmod…")
            .on_hover_text(
                "Check size and archive limits, then pack this project into a .kjkmod archive.",
            )
            .clicked()
        {
            state.pending_commands.push("export".into());
            ui.close();
        }
        ui.separator();
        if ui
            .button("Keyboard shortcuts…")
            .on_hover_text("View and customize Studio keybindings.")
            .clicked()
        {
            ui_state.keys_window.open = true;
            ui.close();
        }
        if ui.button("Quit").clicked() {
            want(state, file, Leave::Quit);
            ui.close();
        }
    });
}

/// The unsaved-changes prompt and New map modal (finding 58: both handle
/// `modal.should_close()`, and New map displays validation errors inline).
pub(crate) fn dialogs(ctx: &egui::Context, state: &mut EditorState, file: &mut FileState) {
    if file.asking.is_some() {
        let mut answer = None;
        let modal = egui::Modal::new(egui::Id::new("unsaved")).show(ctx, |ui| {
            ui.heading("Save changes?");
            ui.label(format!(
                "Project \"{}\" has unsaved changes.",
                state.editor.project.name
            ));
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui.button("Save").clicked() {
                    answer = Some("save");
                }
                if ui.button("Don't save").clicked() {
                    answer = Some("discard");
                }
                if ui.button("Cancel").clicked() {
                    answer = Some("cancel");
                }
            });
        });
        if modal.should_close() && answer.is_none() {
            answer = Some("cancel");
        }
        if let Some(answer) = answer
            && let Err(why) = answer_prompt(state, file, answer)
        {
            state.say(why);
        }
    }
    let Some(name) = file.new_map.as_mut() else {
        return;
    };
    let mut close = false;
    let mut make = None;
    let modal = egui::Modal::new(egui::Id::new("new map")).show(ctx, |ui| {
        ui.heading("New map");
        ui.label(
            "Create a new map from game rooms and add it to this project. Inherits lighting, \
             fog, and audio from this level.",
        );
        ui.horizontal(|ui| {
            ui.label("Name");
            if ui
                .add(
                    egui::TextEdit::singleline(name)
                        .hint_text("my_map")
                        .desired_width(160.0),
                )
                .changed()
            {
                file.new_map_error = None;
            }
        });
        if let Some(err) = &file.new_map_error {
            ui.colored_label(crate::theme::ERROR, err);
        } else {
            ui.label(
                egui::RichText::new("1–12 chars: a–z, 0–9, _")
                    .small()
                    .weak(),
            );
        }
        ui.horizontal(|ui| {
            let ready = !name.trim().is_empty()
                && name.trim().len() <= 12
                && studio_core::file_name_problem(name.trim()).is_none();
            if ui.add_enabled(ready, egui::Button::new("Create")).clicked() {
                make = Some(name.clone());
            }
            if ui.button("Cancel").clicked() {
                close = true;
            }
        });
    });
    if modal.should_close() {
        close = true;
    }
    if let Some(name) = make {
        match validate_new_map(state, &name) {
            Ok(leave) => {
                file.new_map = None;
                file.new_map_error = None;
                want(state, file, leave);
            }
            Err(why) => {
                file.new_map_error = Some(why);
            }
        }
    } else if close {
        file.new_map = None;
        file.new_map_error = None;
    }
}

pub(crate) fn close_requests(
    mut requests: MessageReader<WindowCloseRequested>,
    state: Res<EditorState>,
    mut ui_state: ResMut<UiState>,
) {
    if requests.read().count() > 0 && ui_state.file.asking.is_none() {
        want(&state, &mut ui_state.file, Leave::Quit);
    }
}

/// Executes pending in-process project/level switches or cleanly quits after
/// stopping running child processes (finding 49).
pub(crate) fn leave(
    mut state: ResMut<EditorState>,
    mut ui_state: ResMut<UiState>,
    mut commands: Commands,
    mut camera_request: ResMut<console::CameraRequest>,
    mut exit: MessageWriter<AppExit>,
    headless: Res<Headless>,
) {
    let Some(leave) = ui_state.file.leaving.take() else {
        return;
    };
    // A level or project that opens is drawn after the drawn scene is let
    // go of, as an area drawn again is (`scene_build::redraw`): otherwise
    // both are held whole while the new one is made and uploaded.
    if matches!(
        leave,
        Leave::OpenProject { .. } | Leave::SwitchLevel { .. } | Leave::NewMap { .. }
    ) {
        match ui_state.file.released {
            None => {
                let empty = kjk_game::viewer::LoadedScene {
                    name: state.editor.project.module.clone(),
                    game: Some(state.setup.game),
                    ..Default::default()
                };
                set_primary_scene_commands(&mut commands, Box::new(empty));
                ui_state.file.released = Some(0);
                ui_state.file.leaving = Some(leave);
                // The editor stays awake through the frames it waits.
                state.quiet = 0;
                return;
            }
            Some(frames) if frames < crate::state::RELEASE_FRAMES => {
                ui_state.file.released = Some(frames + 1);
                ui_state.file.leaving = Some(leave);
                state.quiet = 0;
                return;
            }
            Some(_) => ui_state.file.released = None,
        }
    }
    // Viewer mode holds across the change, and the new level is drawn once
    // in it, without the editor's outlines and boxes.
    let viewer = state.viewer;
    let open = |setup| EditorState::new_viewing(setup, viewer);
    match leave {
        Leave::Quit => {
            crate::child::stop_all();
            crate::recover::clear(&mut state);
            info!(target: "studio", "closing kjk Studio");
            exit.write(AppExit::Success);
        }
        Leave::Picker => {
            if headless.0 {
                crate::child::stop_all();
                crate::recover::clear(&mut state);
                info!(target: "studio", "returned to picker (headless)");
                exit.write(AppExit::Success);
            } else {
                ui_state.show_picker_overlay = true;
                ui_state.picker_overlay_recents = Some(crate::picker::load_recent_projects());
                ui_state.picker_overlay_error = None;
                state.say("Opened project picker.");
            }
        }
        Leave::OpenProject {
            folder,
            game,
            module,
        } => {
            crate::child::stop_all();
            let folder_str = folder.to_string_lossy().into_owned();
            match crate::setup(&game, &module, Some(&folder_str), None).and_then(open) {
                Ok((new_state, scene)) => {
                    crate::recover::clear(&mut state);
                    apply_switch(
                        &mut state,
                        &mut ui_state,
                        &mut commands,
                        &mut camera_request,
                        new_state,
                        scene,
                    );
                    crate::picker::record_recent(&folder);
                    let name = state.editor.project.name.clone();
                    state.say(format!("Opened project \"{name}\" ({game} {module})."));
                }
                Err(why) => {
                    crate::child::reset_stopped();
                    // The level's scene was let go of above.
                    state.reload_asked = true;
                    state.say(format!("Failed to open project: {why}"));
                }
            }
        }
        Leave::SwitchLevel { module } => {
            crate::child::stop_all();
            let game = state.editor.project.game.clone();
            let folder = state.editor.project.folder.to_string_lossy().into_owned();
            match crate::setup(&game, &module, Some(&folder), None).and_then(open) {
                Ok((new_state, scene)) => {
                    crate::recover::clear(&mut state);
                    apply_switch(
                        &mut state,
                        &mut ui_state,
                        &mut commands,
                        &mut camera_request,
                        new_state,
                        scene,
                    );
                    state.say(format!("Switched to level {module}."));
                }
                Err(why) => {
                    crate::child::reset_stopped();
                    // The level's scene was let go of above.
                    state.reload_asked = true;
                    state.say(format!("Failed to switch to level {module}: {why}"));
                }
            }
        }
        Leave::NewMap { name, base, title } => {
            crate::child::stop_all();
            let game = state.editor.project.game.clone();
            let folder = state.editor.project.folder.to_string_lossy().into_owned();
            match crate::setup(&game, &name, Some(&folder), Some((&base, &title)))
                .and_then(open)
            {
                Ok((new_state, scene)) => {
                    crate::recover::clear(&mut state);
                    apply_switch(
                        &mut state,
                        &mut ui_state,
                        &mut commands,
                        &mut camera_request,
                        new_state,
                        scene,
                    );
                    state.say(format!("Created new map {name} (base {base})."));
                }
                Err(why) => {
                    crate::child::reset_stopped();
                    // The level's scene was let go of above.
                    state.reload_asked = true;
                    state.say(format!("Failed to create new map {name}: {why}"));
                }
            }
        }
    }
}

fn apply_switch(
    state: &mut EditorState,
    ui_state: &mut UiState,
    commands: &mut Commands,
    camera_request: &mut console::CameraRequest,
    new_state: EditorState,
    scene: kjk_game::viewer::LoadedScene,
) {
    crate::child::reset_stopped();
    let keep_link = ui_state.link.take();
    let (clay, pose) = (state.clay, state.pose.take());
    let viewer_since = state.viewer_since;
    *state = new_state;
    if state.viewer {
        state.viewer_since = viewer_since;
    }
    // The clay view and the clip every creature loops hold across the
    // change, and the new level is drawn again with them.
    if clay || pose.is_some() {
        state.clay = clay;
        state.pose = pose;
        state.reload_asked = true;
    }
    *ui_state = UiState::default();
    ui_state.link = keep_link;
    if let Some((position, direction)) = scene.entry {
        camera_request.0 = Some(console::CameraPose {
            position: [position[0], position[1], position[2] + 1.6],
            yaw: direction[1].atan2(direction[0]).to_degrees(),
            pitch: -5.0,
            fov: None,
        });
    }
    set_primary_scene_commands(commands, Box::new(scene));
}

/// Whether the run has no window (`--headless`).
#[derive(Resource, Clone, Copy)]
pub(crate) struct Headless(pub(crate) bool);
