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
    /// Opens the mod in another folder in-process.
    OpenProject(PathBuf),
    /// Switches to (or adds) another level inside the current project.
    SwitchLevel { module: String },
    /// Creates a new map in the current project and switches to it.
    NewMap {
        name: String,
        base: String,
        title: String,
    },
}

/// A mod that Studio did not open.
#[derive(Debug, Clone)]
pub(crate) struct Closed {
    pub(crate) why: String,
    pub(crate) folder: PathBuf,
}

/// The name that the player knows for the game with the key `key`.
pub(crate) fn game_title(key: &str) -> &str {
    vfs::Game::from_key(key).map_or(key, |game| mod_manager::issues::game_name(game))
}

/// The window that says why Studio did not open a mod. It offers the mod's
/// folder, because the player can change the files there.
pub(crate) fn closed_dialog(ctx: &egui::Context, closed: &mut Option<Closed>) {
    let Some(mod_folder) = closed.as_ref() else {
        return;
    };
    let mut close = false;
    let modal = egui::Modal::new(egui::Id::new("mod not open")).show(ctx, |ui| {
        ui.set_width(440.0);
        ui.heading("kjk Studio could not open this mod");
        ui.add_space(4.0);
        ui.label(&mod_folder.why);
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if (mod_folder.folder.is_dir()).then(|| ui.button("Open folder").clicked())
                == Some(true)
            {
                kjk_game::report::open_folder(&mod_folder.folder);
                close = true;
            }
            close |= ui.button("Close").clicked();
        });
    });
    if close || modal.should_close() {
        *closed = None;
    }
}

/// The question "Save changes?", which only the player answers.
struct Asking {
    leave: Leave,
    /// How often the project was saved when Studio asked
    /// ([`EditorState::saves`]).
    saves: u64,
}

/// What Studio leaves the project for at the end of this frame.
struct Going {
    leave: Leave,
    /// Whether the player chose "Don't save".
    discards: bool,
}

/// What Studio does when somebody wants to leave the level.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Wish {
    /// Studio leaves at the end of this frame.
    Leaves,
    /// Studio asks the player about the unsaved changes first.
    Asks,
    /// Studio does nothing, because an earlier question still waits for the
    /// player's answer.
    Waits,
}

/// What the File menu and its dialogs hold.
#[derive(Default)]
pub(crate) struct FileState {
    asking: Option<Asking>,
    leaving: Option<Going>,
    /// The frames since the drawn scene was let go of for the level or
    /// project that `leaving` opens (`leave`), or `None`.
    released: Option<u8>,
    /// How the last attempt to leave the level ended.
    pub(crate) left: Option<Result<(), String>>,
    /// A mod that did not open, for the window about it.
    pub(crate) closed: Option<Closed>,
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

impl FileState {
    /// Whether the question about unsaved changes waits for the player.
    pub(crate) fn asks(&self) -> bool {
        self.asking.is_some()
    }

    /// Whether Studio leaves the project at the end of this frame. An edit
    /// that is made until then would be lost.
    pub(crate) fn leaves(&self) -> bool {
        self.leaving.is_some()
    }

    /// Decides whether Studio may leave the project of `state`. Every way out
    /// comes through here, also in the moment when Studio leaves.
    ///
    /// Studio leaves unsaved changes behind only when the player chose "Don't
    /// save". Otherwise the player is asked.
    fn may_go(&mut self, state: &EditorState, going: Going) -> Option<Going> {
        if going.discards || !state.unsaved() {
            return Some(going);
        }
        self.asking = Some(Asking {
            leave: going.leave,
            saves: state.saves,
        });
        None
    }

    /// Goes on with what the player was asked about, when somebody saved the
    /// project since and nothing unsaved is left.
    fn answered_by_save(&mut self, state: &EditorState) {
        let saved = |asking: &mut Asking| asking.saves != state.saves && !state.unsaved();
        if let Some(asking) = self.asking.take_if(saved) {
            self.leaving = Some(Going {
                leave: asking.leave,
                discards: false,
            });
        }
    }
}

/// Leaves the level for `leave`, or asks the player first. A question that
/// waits for the player stays as it is until the player answers it.
pub(crate) fn want(state: &EditorState, file: &mut FileState, leave: Leave) -> Wish {
    if file.asks() || file.leaves() {
        return Wish::Waits;
    }
    file.left = None;
    file.closed = None;
    let discards = false;
    file.leaving = file.may_go(state, Going { leave, discards });
    if file.leaves() {
        Wish::Leaves
    } else {
        Wish::Asks
    }
}

/// [`want`] for a command, which fails when another question waits.
fn command_wants(state: &EditorState, file: &mut FileState, leave: Leave) -> Result<(), String> {
    match want(state, file, leave) {
        Wish::Leaves | Wish::Asks => Ok(()),
        Wish::Waits => Err(
            "kjk Studio is still waiting for the answer to its question about unsaved changes. Answer it first.".into(),
        ),
    }
}

/// The level that `file level <module>` opens, or the map that
/// `file new <name>` makes. `words` are the words after `file`.
pub(crate) fn other_level(state: &EditorState, words: &[&str]) -> Result<Leave, String> {
    match words {
        ["level", module] => to_level(state, module),
        ["new", name] => validate_new_map(state, name),
        _ => Err(
            "Use `ui file open <mod>`, `ui file level <module>` or `ui file new <name>`.".into(),
        ),
    }
}

/// The switch to the level `module`, which the project or the game has.
fn to_level(state: &EditorState, module: &str) -> Result<Leave, String> {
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
    Ok(Leave::SwitchLevel { module })
}

/// Opens the level that the player picked in the File menu.
fn go_to_level(state: &mut EditorState, file: &mut FileState, module: &str) {
    let went = to_level(state, module).and_then(|leave| command_wants(state, file, leave));
    if let Err(why) = went {
        state.say(why);
    }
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
        ["file", "open"] => command_wants(state, file, Leave::Picker),
        ["file", "open", name] => {
            let named = |found: &crate::picker::Found| {
                found.name.eq_ignore_ascii_case(name) || found.id.eq_ignore_ascii_case(name)
            };
            let folder = match std::path::Path::new(name) {
                path if path.is_absolute() => Some(path.to_path_buf()),
                _ => (crate::picker::projects().into_iter())
                    .find(|found| found.is_mod() && named(found))
                    .map(|found| found.folder),
            };
            folder
                .ok_or_else(|| format!("Project \"{name}\" not found."))
                .and_then(|folder| command_wants(state, file, Leave::OpenProject(folder)))
        }
        ["file", rest @ ..] => {
            other_level(state, rest).and_then(|leave| command_wants(state, file, leave))
        }
        ["quit"] => command_wants(state, file, Leave::Quit),
        ["confirm", answer @ ("save" | "discard" | "cancel")] => answer_prompt(state, file, answer),
        _ => return None,
    })
}

fn answer_prompt(
    state: &mut EditorState,
    file: &mut FileState,
    answer: &str,
) -> Result<(), String> {
    let Some(Asking { leave, .. }) = file.asking.take() else {
        return Ok(());
    };
    let discards = match answer {
        "save" => {
            crate::state::save(state)
                .map_err(|why| format!("Save failed; level kept open: {why}"))?;
            false
        }
        "discard" => true,
        _ => return Ok(()),
    };
    file.leaving = file.may_go(state, Going { leave, discards });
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
            .button("Open mod…")
            .on_hover_text("Open the folder of any mod on this computer.")
            .clicked()
        {
            if let Some(folder) = rfd::FileDialog::new().pick_folder() {
                want(state, file, Leave::OpenProject(folder));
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
            .filter(|found| found.is_mod() && found.folder != current)
            .take(10)
            .cloned()
            .collect();
        ui.menu_button("Open recent", |ui| {
            if others.is_empty() {
                ui.label("No recent projects");
            }
            for found in others {
                let mut label = format!("{}   {}", found.name, game_title(&found.game));
                if let Some(level) = &found.module {
                    label = format!("{label} {level}");
                }
                if ui.button(label).clicked() {
                    want(state, file, Leave::OpenProject(found.folder));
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
                        go_to_level(state, file, &module);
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
                        go_to_level(state, file, &module);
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
            .button("Open folder")
            .on_hover_text(
                "Open the folder of this mod. Other players can add the folder, or a zip archive \
                 of it, on the Mods page of the kjk launcher.",
            )
            .clicked()
        {
            kjk_game::report::open_folder(&current);
            ui.close();
        }
        ui.separator();
        if ui
            .button("Keyboard shortcuts…")
            .on_hover_text("View and change the keyboard shortcuts of kjk Studio.")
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
    closed_dialog(ctx, &mut file.closed);
    if file.asks() {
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
    if requests.read().count() > 0 {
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
    ui_state.file.answered_by_save(&state);
    // The project can have new unsaved changes since somebody wanted to leave.
    let going =
        (ui_state.file.leaving.take()).and_then(|going| ui_state.file.may_go(&state, going));
    let Some(Going { leave, discards }) = going else {
        // The player is asked after the drawn scene was let go of.
        if ui_state.file.released.take().is_some() {
            state.reload_asked = true;
        }
        return;
    };
    // A level or project that opens is drawn after the drawn scene is let
    // go of, as an area drawn again is (`scene_build::redraw`): otherwise
    // both are held whole while the new one is made and uploaded.
    if matches!(
        leave,
        Leave::OpenProject(_) | Leave::SwitchLevel { .. } | Leave::NewMap { .. }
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
                ui_state.file.leaving = Some(Going { leave, discards });
                // The editor stays awake through the frames it waits.
                state.quiet = 0;
                return;
            }
            Some(frames) if frames < crate::state::RELEASE_FRAMES => {
                ui_state.file.released = Some(frames + 1);
                ui_state.file.leaving = Some(Going { leave, discards });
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
    let mut left = Ok(());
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
                state.say("Opened project picker.");
            }
        }
        Leave::OpenProject(folder) => {
            crate::child::stop_all();
            match crate::setup_folder(&folder).and_then(open) {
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
                    let project = &state.editor.project;
                    let said = format!(
                        "Opened project \"{}\" ({}, {}).",
                        project.name,
                        game_title(&project.game),
                        project.module
                    );
                    state.say(said);
                }
                Err(why) => {
                    crate::child::reset_stopped();
                    // The level's scene was let go of above.
                    state.reload_asked = true;
                    state.say(format!("Failed to open project: {why}"));
                    left = Err(why.clone());
                    ui_state.file.closed = Some(Closed { why, folder });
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
                    let why = format!("Failed to switch to level {module}: {why}");
                    state.say(why.clone());
                    left = Err(why);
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
                    let why = format!("Failed to create new map {name}: {why}");
                    state.say(why.clone());
                    left = Err(why);
                }
            }
        }
    }
    // A switch made the state of the window new, so this comes after it.
    ui_state.file.left = Some(left);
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
    crate::picker::look_from_entry(camera_request, &scene);
    set_primary_scene_commands(commands, Box::new(scene));
}

/// Whether the run has no window (`--headless`).
#[derive(Resource, Clone, Copy)]
pub(crate) struct Headless(pub(crate) bool);
