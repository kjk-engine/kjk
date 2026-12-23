//! Project and level picker for kjk Studio (decisions D10 and D13, findings
//! 58, 78, and 88).
//!
//! Remembers recent projects in any folder (`<kjk>/studio/recent-projects.toml`),
//! lists projects in the default `studio/projects/` folder, offers an Import
//! button for legacy `kjk-editor` 0.20.x projects / `override/kjk-*` exports,
//! and opens projects in-process without restarting the executable.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};

use bevy::prelude::*;
use bevy_egui::{EguiContexts, EguiPlugin, EguiPrimaryContextPass, egui};
use fmt_odyssey::ResType;
use kjk_game::scene::FlyControls;
use vfs::Game;

use crate::file::Closed;
use crate::theme;

struct Module {
    resref: String,
    name: Option<String>,
}

/// A Studio project discovered in `studio/projects/` or remembered in
/// `studio/recent-projects.toml` (decision D13).
#[derive(Debug, Clone)]
pub(crate) struct Found {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) folder: PathBuf,
    pub(crate) game: String,
    /// The level that opens first, when the mod's files name one.
    pub(crate) module: Option<String>,
    /// Whether Studio has nothing to show of the mod.
    nothing: bool,
    changed: Option<std::time::SystemTime>,
}

impl Found {
    /// Whether Studio opens it as a mod. The rooms cut from a level of Jedi
    /// Academy open in a view of their own.
    pub(crate) fn is_mod(&self) -> bool {
        self.game != Game::JediAcademy.key()
    }
}

/// What the picker opens.
enum Opening {
    /// A level of a game, for the project named so. With `base`, a new map
    /// that takes its light from that level.
    Level {
        game: Game,
        module: String,
        project: String,
        folder: Option<PathBuf>,
        base: Option<String>,
    },
    /// The mod in a folder.
    Mod(PathBuf),
}

/// Picker state when kjk Studio starts with no project/level arguments.
#[derive(Resource)]
pub(crate) struct Picker {
    games: Vec<(Game, Vec<Module>)>,
    tab: usize,
    projects: Vec<Found>,
    names: std::sync::Mutex<Receiver<(Game, String, String)>>,
    search: String,
    picked: Option<(Game, String)>,
    project: String,
    /// Tracks whether the user manually edited `project` so clicking another
    /// level row does not clobber a custom name (finding 88).
    project_edited: bool,
    new_map: String,
    new_map_open: bool,
    new_map_error: Option<String>,
    message: Option<String>,
    /// A mod that did not open, for the window about it.
    closed: Option<Closed>,
    fonts_set: bool,
}

fn recent_file() -> Option<PathBuf> {
    studio_core::studio_folder(|var| std::env::var(var).ok())
        .map(|dir| dir.join("recent-projects.toml"))
}

/// Persists `folder` at the top of `<kjk>/studio/recent-projects.toml`
/// atomically so Studio remembers projects in any folder (decision D13).
pub(crate) fn record_recent(folder: &Path) {
    let Some(path) = recent_file() else { return };
    let canon = folder
        .canonicalize()
        .unwrap_or_else(|_| folder.to_path_buf());
    let mut paths = load_recent_paths();
    paths.retain(|existing| existing != &canon);
    paths.insert(0, canon);
    paths.truncate(32);
    let mut out = String::from("# Recent kjk Studio project folders\nfolders = [\n");
    for p in &paths {
        out.push_str(&format!(
            "    {},\n",
            studio_core::quoted(&p.to_string_lossy())
        ));
    }
    out.push_str("]\n");
    let _ = crate::write_atomic(&path, out.as_bytes());
}

/// Loads all valid recent project folders recorded in `recent-projects.toml`.
pub(crate) fn load_recent_projects() -> Vec<Found> {
    let mut out = Vec::new();
    for folder in load_recent_paths() {
        if let Some(found) = read_project_found(&folder) {
            out.push(found);
        }
    }
    out
}

fn load_recent_paths() -> Vec<PathBuf> {
    let Some(path) = recent_file() else {
        return Vec::new();
    };
    let Ok(text) = std::fs::read_to_string(&path) else {
        return Vec::new();
    };
    let Ok(doc) = text.parse::<toml_edit::DocumentMut>() else {
        return Vec::new();
    };
    doc.get("folders")
        .and_then(toml_edit::Item::as_array)
        .map_or_else(Vec::new, |arr| {
            arr.iter()
                .filter_map(|v| v.as_str().map(PathBuf::from))
                .collect()
        })
}

fn read_project_found(path: &Path) -> Option<Found> {
    let look = studio_core::Look::of(path).ok()?;
    // A save replaces the files, which changes the time of their folder.
    let changed = [
        studio_core::project::MOD_MANIFEST_FILE,
        studio_core::project::STUDIO_DIR,
        "areas",
        "maps",
        "override",
        "records",
    ]
    .iter()
    .filter_map(|file| {
        std::fs::metadata(path.join(file))
            .and_then(|m| m.modified())
            .ok()
    })
    .max();
    Some(Found {
        nothing: look.nothing().is_some(),
        id: look.id,
        name: look.name,
        folder: path.to_path_buf(),
        game: look.game,
        module: look.module,
        changed,
    })
}

fn ja_cut_projects(folder: &Path) -> Vec<Found> {
    let mut out = Vec::new();
    for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        let project_dir = entry.path();
        let cuts_dir = project_dir.join("ja").join("cuts");
        if !cuts_dir.is_dir() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        for cut_entry in std::fs::read_dir(&cuts_dir).into_iter().flatten().flatten() {
            let cut_path = cut_entry.path();
            if cut_path.extension().and_then(|e| e.to_str()) != Some("toml") {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(&cut_path) else {
                continue;
            };
            let Ok(cut) = level_data::cut::CutFile::parse(&text) else {
                continue;
            };
            let changed = std::fs::metadata(&cut_path).and_then(|m| m.modified()).ok();
            out.push(Found {
                id: name.clone(),
                name: name.clone(),
                folder: project_dir.clone(),
                game: Game::JediAcademy.key().to_string(),
                module: Some(level_data::cut::file_stem(&cut.level)),
                nothing: false,
                changed,
            });
        }
    }
    out
}

/// Discovers projects from recent folders (anywhere on disk, D13) and the
/// default `studio/projects/` directory, sorted newest first.
pub(crate) fn projects() -> Vec<Found> {
    let mut seen = BTreeSet::new();
    let mut found = Vec::new();
    for path in load_recent_paths() {
        let canon = path.canonicalize().unwrap_or_else(|_| path.clone());
        if seen.insert(canon)
            && let Some(item) = read_project_found(&path)
        {
            found.push(item);
        }
    }
    if let Some(folder) = studio_core::projects_folder(|var| std::env::var(var).ok()) {
        for entry in std::fs::read_dir(&folder).into_iter().flatten().flatten() {
            let path = entry.path();
            let canon = path.canonicalize().unwrap_or_else(|_| path.clone());
            if seen.insert(canon)
                && let Some(item) = read_project_found(&path)
            {
                found.push(item);
            }
        }
        found.extend(ja_cut_projects(&folder));
    }
    found.sort_by(|a, b| b.changed.cmp(&a.changed).then(a.name.cmp(&b.name)));
    found
}

/// Installs the picker UI into the Bevy app. `closed` is a mod that did not
/// open.
pub fn install(app: &mut App, headless: bool, closed: Option<Closed>) {
    let discovery = kjk_game::discover();
    let mut games = Vec::new();
    let mut indexes = Vec::new();
    for game in [Game::Kotor1, Game::Kotor2] {
        let Some(install) = discovery.get(game) else {
            continue;
        };
        let Ok(index) = vfs::DirIndex::of_install(install) else {
            continue;
        };
        let Ok(base) =
            vfs::resolver::Resolver::base(game, &index, vfs::resolver::TextureQuality::High)
        else {
            continue;
        };
        let modules = base
            .all_modules()
            .into_iter()
            .map(|resref| Module { resref, name: None })
            .collect();
        games.push((game, modules));
        indexes.push((game, index));
    }
    if let Ok(stack) = kjk_game::viewer_ja::stack(&discovery) {
        let files = kjk_game::viewer_ja::Files::new(&stack);
        let mut levels: Vec<Module> = (files.names())
            .filter_map(|name| name.strip_prefix("maps/")?.strip_suffix(".bsp"))
            .map(|level| Module {
                resref: level.to_string(),
                name: None,
            })
            .collect();
        levels.sort_by(|a, b| a.resref.cmp(&b.resref));
        if !levels.is_empty() {
            games.push((Game::JediAcademy, levels));
        }
    }
    let (send, names) = channel();
    std::thread::Builder::new()
        .name("module names".into())
        .spawn(move || {
            for (game, index) in indexes {
                read_names(game, &index, &send);
            }
        })
        .expect("module names thread starts");
    app.insert_resource(Picker {
        games,
        tab: 0,
        projects: projects(),
        names: std::sync::Mutex::new(names),
        search: String::new(),
        picked: None,
        project: String::new(),
        project_edited: false,
        new_map: String::new(),
        new_map_open: false,
        new_map_error: None,
        message: None,
        closed,
        fonts_set: false,
    })
    .insert_resource(crate::file::Headless(headless))
    .insert_resource(kjk_game::rolloff::LightingMode::Enhanced)
    .insert_resource(FlyControls {
        keys_need_look: true,
        paused: true,
        keys: None,
    })
    .insert_resource(bevy_egui::EguiGlobalSettings {
        auto_create_primary_context: false,
        ..default()
    })
    .add_plugins(EguiPlugin::default())
    .add_systems(Startup, crate::ui::egui_writes_gamma)
    .add_systems(Update, crate::ui::attach_egui)
    .add_systems(
        Update,
        // `commands` removes the picker when it opens a project, so each
        // system asks for it again.
        (take_names, commands, publish).distributive_run_if(resource_exists::<Picker>),
    )
    .add_systems(
        EguiPrimaryContextPass,
        window.run_if(resource_exists::<Picker>),
    )
    .add_systems(
        Update,
        close_without_editor.run_if(not(resource_exists::<crate::state::EditorState>)),
    );
    crate::ui::register_systems(app);
    crate::ja_rooms::register_systems(app);
}

fn close_without_editor(
    mut events: MessageReader<bevy::window::WindowCloseRequested>,
    mut exit: MessageWriter<AppExit>,
) {
    if events.read().next().is_some() {
        exit.write(AppExit::Success);
    }
}

fn read_names(
    game: Game,
    index: &vfs::DirIndex,
    send: &std::sync::mpsc::Sender<(Game, String, String)>,
) {
    let Ok(base) = vfs::resolver::Resolver::base(game, index, vfs::resolver::TextureQuality::High)
    else {
        return;
    };
    let talk = base.talk.get();
    let text = |loc: Option<&fmt_odyssey::gff::LocString>| -> Option<String> {
        let loc = loc?;
        if let Some((_, own)) = loc.strings.first()
            && !own.is_empty()
        {
            return Some(studio_core::game_text(own));
        }
        let line = talk.as_ref()?.text(loc.strref)?;
        (!line.is_empty()).then(|| studio_core::game_text(line))
    };
    for resref in base.all_modules() {
        let Ok(resolver) = base.with_module(index, &resref) else {
            continue;
        };
        let Some(ifo) = resolver
            .read("module", ResType::IFO)
            .and_then(|bytes| fmt_odyssey::gff::Gff::parse(&bytes).ok())
        else {
            continue;
        };
        let area = ifo.root.resref("Mod_Entry_Area").and_then(|area| {
            let bytes = resolver.read(&area, ResType::ARE)?;
            let are = fmt_odyssey::gff::Gff::parse(&bytes).ok()?;
            text(are.root.locstring("Name"))
        });
        let name = area.or_else(|| text(ifo.root.locstring("Mod_Name")));
        if let Some(name) = name
            && send.send((game, resref, name.trim().to_string())).is_err()
        {
            return;
        }
    }
}

fn take_names(mut picker: ResMut<Picker>) {
    let picker = &mut *picker;
    let names: Vec<(Game, String, String)> = match picker.names.lock() {
        Ok(receiver) => receiver.try_iter().collect(),
        Err(_) => Vec::new(),
    };
    for (game, resref, name) in names {
        if let Some((_, modules)) = picker.games.iter_mut().find(|(g, _)| *g == game)
            && let Some(module) = modules.iter_mut().find(|m| m.resref == resref)
        {
            module.name = Some(name);
        }
    }
}

fn has_game_module(picker: &Picker, game: Game, module: &str) -> bool {
    picker
        .games
        .iter()
        .find(|(g, _)| *g == game)
        .is_some_and(|(_, modules)| {
            modules
                .iter()
                .any(|m| m.resref.eq_ignore_ascii_case(module))
        })
}

fn validate_open(
    picker: &Picker,
    game: Game,
    module: &str,
    project: &str,
    folder: Option<&Path>,
    base: Option<&str>,
) -> Result<PathBuf, String> {
    // Verify the game is installed before leaving the picker, except for the
    // built-in proving-ground `course` module which needs no install.
    let is_course =
        module.eq_ignore_ascii_case("course") && base.is_none() && game != Game::JediAcademy;
    if !is_course && !picker.games.iter().any(|(g, _)| *g == game) {
        return Err(format!(
            "{} is not installed on this computer.",
            game_label(game)
        ));
    }
    if base.is_some() {
        if game == Game::JediAcademy {
            return Err("Select a KOTOR 1 or KOTOR 2 level as the base for a new map.".to_string());
        }
        if let Some(problem) = studio_core::file_name_problem(module) {
            return Err(problem);
        }
        if module.len() > 12 {
            return Err("Map name must be at most 12 characters.".to_string());
        }
        // Finding 58: reject colliding with an existing install module.
        if has_game_module(picker, game, module) {
            return Err(format!(
                "{} already has a module named \"{module}\".",
                game_label(game)
            ));
        }
    }
    let folder = match folder {
        Some(f) => f.to_path_buf(),
        None => studio_core::folder_of(project, |var| std::env::var(var).ok())?,
    };
    if game != Game::JediAcademy
        && let Ok(found) = studio_core::Look::of(&folder)
        && found.game != game.key()
    {
        return Err(format!(
            "The project \"{project}\" is a mod for {}. Choose another name.",
            Game::from_key(&found.game).map_or(&*found.game, |game| game_label(game))
        ));
    }
    Ok(folder)
}

/// Opens the mod in `folder` in place of the picker, or says why Studio does
/// not open it. The picker shows that too.
pub(crate) fn open_mod(
    picker: &mut Picker,
    commands: &mut Commands,
    camera_request: &mut console::CameraRequest,
    folder: PathBuf,
) -> Result<(), String> {
    picker.closed = None;
    open(picker, commands, camera_request, Opening::Mod(folder));
    match &picker.closed {
        Some(closed) => Err(closed.why.clone()),
        None => Ok(()),
    }
}

fn open(
    picker: &mut Picker,
    commands: &mut Commands,
    camera_request: &mut console::CameraRequest,
    opening: Opening,
) {
    let (folder, is_mod, setup) = match opening {
        Opening::Mod(folder) => {
            let setup = crate::setup_folder(&folder);
            (folder, true, setup)
        }
        Opening::Level {
            game,
            module,
            project,
            folder,
            base,
        } => {
            let base = base.as_deref();
            let folder =
                match validate_open(picker, game, &module, &project, folder.as_deref(), base) {
                    Ok(folder) => folder,
                    Err(why) => {
                        picker.message = Some(why);
                        return;
                    }
                };
            if game == Game::JediAcademy {
                open_ja(
                    picker,
                    commands,
                    camera_request,
                    (&module, &project),
                    &folder,
                );
                return;
            }
            let new_map = base.map(|base| (base, module.as_str()));
            let setup = crate::setup(
                game.key(),
                &module,
                Some(&folder.to_string_lossy()),
                new_map,
            );
            (folder, false, setup)
        }
    };
    match setup.and_then(crate::state::EditorState::new) {
        Ok((state, scene)) => {
            record_recent(&folder);
            look_from_entry(camera_request, &scene);
            kjk_game::scene::set_primary_scene_commands(commands, Box::new(scene));
            commands.insert_resource(state);
            commands.insert_resource(crate::ui::UiState::default());
            commands.remove_resource::<Picker>();
        }
        Err(why) if is_mod => picker.closed = Some(Closed { why, folder }),
        Err(why) => picker.message = Some(format!("Failed to open project: {why}")),
    }
}

/// Opens the rooms of the project that are cut from the Jedi Academy level
/// `module`.
fn open_ja(
    picker: &mut Picker,
    commands: &mut Commands,
    camera_request: &mut console::CameraRequest,
    (module, project): (&str, &str),
    folder: &Path,
) {
    let name = (folder.file_name().and_then(|name| name.to_str())).unwrap_or(project);
    match crate::ja_rooms::Rooms::open(module, Some(name)) {
        Ok((rooms, scene)) => {
            look_from_entry(camera_request, &scene);
            kjk_game::scene::set_primary_scene_commands(commands, Box::new(scene));
            commands.insert_resource(rooms);
            commands.remove_resource::<Picker>();
        }
        Err(why) => picker.message = Some(format!("Failed to open Jedi Academy level: {why}")),
    }
}

/// Puts the camera where `scene` starts, at the height of a person's eyes.
pub(crate) fn look_from_entry(
    camera_request: &mut console::CameraRequest,
    scene: &kjk_game::viewer::LoadedScene,
) {
    if let Some((position, direction)) = scene.entry {
        camera_request.0 = Some(console::CameraPose {
            position: [position[0], position[1], position[2] + 1.6],
            yaw: direction[1].atan2(direction[0]).to_degrees(),
            pitch: -5.0,
            fov: None,
        });
    }
}

fn commands(
    mut picker: ResMut<Picker>,
    mut requests: ResMut<console::EditRequests>,
    mut commands: Commands,
    mut camera_request: ResMut<console::CameraRequest>,
    mut exit: MessageWriter<AppExit>,
) {
    for words in std::mem::take(&mut requests.0) {
        let words: Vec<&str> = words.iter().map(String::as_str).collect();
        match words.as_slice() {
            ["open", folder] => {
                let opening = Opening::Mod(PathBuf::from(folder));
                open(&mut picker, &mut commands, &mut camera_request, opening);
            }
            ["open", game, module, rest @ ..] => {
                let Some(game) = Game::from_key(game) else {
                    picker.message = Some(format!("{game} is not k1, tsl or ja"));
                    continue;
                };
                let project =
                    (rest.first()).map_or_else(|| project_for(module), |name| name.to_string());
                let explicit_folder = Path::new(&project);
                let folder = (explicit_folder.is_absolute()
                    || project.contains(std::path::MAIN_SEPARATOR)
                    || project.contains('/'))
                .then(|| explicit_folder.to_path_buf());
                let opening = Opening::Level {
                    game,
                    module: (*module).to_string(),
                    project,
                    folder,
                    base: None,
                };
                open(&mut picker, &mut commands, &mut camera_request, opening);
            }
            ["new", game, base, name] => {
                let Some(game) = Game::from_key(game) else {
                    picker.message = Some(format!("{game} is not k1 or tsl"));
                    continue;
                };
                let opening = new_map_opening(game, base, name);
                open(&mut picker, &mut commands, &mut camera_request, opening);
            }
            ["search", rest @ ..] => picker.search = rest.join(" "),
            ["close"] => {
                exit.write(AppExit::Success);
            }
            ["tab", tab] => {
                if let Some(at) = picker.games.iter().position(|(game, _)| game.key() == *tab) {
                    picker.tab = at;
                }
            }
            _ => picker.message = Some(format!("edit {}: not a picker command", words.join(" "))),
        }
    }
}

/// The new map `name` in a project of that name.
fn new_map_opening(game: Game, base: &str, name: &str) -> Opening {
    Opening::Level {
        game,
        module: name.to_string(),
        project: name.to_string(),
        folder: None,
        base: Some(base.to_string()),
    }
}

fn project_for(level: &str) -> String {
    level.replace('/', "-")
}

fn game_label(game: Game) -> &'static str {
    match game {
        Game::Kotor1 => "KOTOR 1",
        Game::Kotor2 => "KOTOR 2",
        Game::JediAcademy => "Jedi Academy",
    }
}

fn window(
    mut contexts: EguiContexts,
    mut picker: ResMut<Picker>,
    mut commands: Commands,
    mut camera_request: ResMut<console::CameraRequest>,
    mut exit: MessageWriter<AppExit>,
    mut ai: ResMut<crate::ai::Ai>,
) {
    let Ok(ctx) = contexts.ctx_mut() else { return };
    let ctx = ctx.clone();
    let picker = &mut *picker;
    if !picker.fonts_set {
        picker.fonts_set = true;
        theme::apply(&ctx);
        if let Ok(fonts) = ::fonts::system() {
            crate::ui::use_fonts(&ctx, fonts);
        }
    }
    let mut root = egui::Ui::new(
        ctx.clone(),
        "picker".into(),
        egui::UiBuilder::new()
            .layer_id(egui::LayerId::background())
            .max_rect(ctx.viewport_rect()),
    );
    let mut opening: Option<Opening> = None;
    let mut quit = ctx.input(|input| input.modifiers.command && input.key_pressed(egui::Key::Q));
    if let Some(on) = top_bar(&mut root, &mut quit, ai.on()) {
        picker.message = Some(ai.switch(on));
    }
    egui::Panel::left("projects")
        .resizable(true)
        .default_size(320.0)
        .frame(egui::Frame::new().fill(theme::PANEL).inner_margin(12))
        .show(&mut root, |ui| {
            theme::section(ui, "Projects");
            ui.horizontal(|ui| {
                if ui
                    .button("Open folder…")
                    .on_hover_text("Open the folder of any mod on this computer.")
                    .clicked()
                    && let Some(folder) = rfd::FileDialog::new().pick_folder()
                {
                    opening = Some(Opening::Mod(folder));
                }
                if ui
                    .button("Import old project…")
                    .on_hover_text(
                        "Import a legacy kjk-editor 0.20.x project or override/kjk-* export into \
                         a kjk Studio mod folder.",
                    )
                    .clicked()
                    && let Some(src) = rfd::FileDialog::new().pick_folder()
                {
                    match import_folder_interactive(&src) {
                        Ok(report) => {
                            record_recent(&report.dest_folder);
                            picker.projects = projects();
                            picker.message = Some(format!(
                                "Imported \"{}\" to {}.",
                                report.mod_id,
                                report.dest_folder.display()
                            ));
                        }
                        Err(why) => {
                            picker.message = Some(format!("Import failed: {why}"));
                        }
                    }
                }
            });
            ui.add_space(6.0);
            if picker.projects.is_empty() {
                ui.label(
                    egui::RichText::new("No projects yet. Select a level to create one.")
                        .color(theme::TEXT_DIM),
                );
            }
            egui::ScrollArea::vertical().show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                for project in &picker.projects {
                    let game = Game::from_key(&project.game);
                    let level = picker
                        .games
                        .iter()
                        .find(|(g, _)| Some(*g) == game)
                        .and_then(|(_, modules)| {
                            modules
                                .iter()
                                .find(|m| Some(&m.resref) == project.module.as_ref())
                        })
                        .and_then(|m| m.name.clone());
                    let what = match (&project.module, level) {
                        _ if project.nothing => "Nothing to show in Studio".to_string(),
                        (Some(module), Some(level)) => format!("{level}, {module}"),
                        (Some(module), None) => module.clone(),
                        (None, _) => "No level".to_string(),
                    };
                    let under = format!(
                        "{}  ·  {what}",
                        game.map_or(project.game.clone(), |game| game_label(game).to_string()),
                    );
                    if theme::card_row(ui, &project.name, &under).clicked()
                        && let Some(game) = game
                    {
                        let folder = project.folder.clone();
                        opening = Some(match &project.module {
                            Some(module) if !project.is_mod() => Opening::Level {
                                game,
                                module: module.clone(),
                                project: project.name.clone(),
                                folder: Some(folder),
                                base: None,
                            },
                            _ => Opening::Mod(folder),
                        });
                    }
                }
            });
        });
    egui::Panel::bottom("open")
        .exact_size(56.0)
        .frame(theme::bar_frame())
        .show(&mut root, |ui| {
            ui.horizontal_centered(|ui| level_bar(ui, picker, &mut opening));
        });
    egui::CentralPanel::default()
        .frame(egui::Frame::new().fill(theme::PANEL).inner_margin(12))
        .show(&mut root, |ui| {
            ui.horizontal(|ui| {
                for at in 0..picker.games.len() {
                    let label = game_label(picker.games[at].0);
                    if theme::chip(ui, picker.tab == at, label).clicked() {
                        picker.tab = at;
                    }
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut picker.search)
                            .hint_text("Search levels")
                            .desired_width(280.0),
                    );
                });
            });
            ui.add_space(4.0);
            let Some((game, modules)) = picker.games.get(picker.tab) else {
                ui.label("No supported games found (KOTOR 1, KOTOR 2, or Jedi Academy).");
                return;
            };
            let game = *game;
            let search = picker.search.to_ascii_lowercase();
            let rows: Vec<(&str, &str)> = modules
                .iter()
                .map(|m| (m.resref.as_str(), m.name.as_deref().unwrap_or("")))
                .filter(|(resref, name)| {
                    search.is_empty()
                        || resref.contains(&search)
                        || name.to_ascii_lowercase().contains(&search)
                })
                .collect();
            let mut clicked: Option<(String, bool)> = None;
            ui.spacing_mut().item_spacing.y = 2.0;
            egui::ScrollArea::vertical().auto_shrink(false).show_rows(
                ui,
                theme::CONTROL,
                rows.len(),
                |ui, range| {
                    for (resref, name) in &rows[range] {
                        let picked = picker.picked.as_ref() == Some(&(game, resref.to_string()));
                        let row = if name.is_empty() {
                            theme::row(ui, picked, resref, "")
                        } else {
                            theme::row(ui, picked, name, resref)
                        };
                        if row.clicked() {
                            clicked = Some((resref.to_string(), false));
                        }
                        if row.double_clicked() {
                            clicked = Some((resref.to_string(), true));
                        }
                    }
                },
            );
            if let Some((resref, now)) = clicked {
                // Finding 88: preserve a custom project name once edited.
                if !picker.project_edited || picker.project.is_empty() {
                    picker.project = project_for(&resref);
                    picker.project_edited = false;
                }
                picker.picked = Some((game, resref.clone()));
                if now {
                    let project = if picker.project.is_empty() {
                        project_for(&resref)
                    } else {
                        picker.project.clone()
                    };
                    opening = Some(Opening::Level {
                        game,
                        module: resref,
                        project,
                        folder: None,
                        base: None,
                    });
                }
            }
        });
    if picker.new_map_open {
        new_map_dialog(&ctx, picker, &mut opening);
    }
    crate::file::closed_dialog(&ctx, &mut picker.closed);
    if quit {
        exit.write(AppExit::Success);
    }
    if let Some(opening) = opening {
        open(picker, &mut commands, &mut camera_request, opening);
    }
}

/// Imports either a legacy 0.20.x project folder or an `override/kjk-*` export
/// folder into `<studio/projects>/<mod-id>/` (decision D10).
pub(crate) fn import_folder_interactive(
    src: &Path,
) -> Result<studio_core::import::ImportReport, String> {
    let default_root = studio_core::projects_folder(|var| std::env::var(var).ok())
        .ok_or("No projects folder found: set KJK_HOME or KJK_STUDIO_PROJECTS.")?;
    let stem = src
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("imported-mod");
    let dest = default_root.join(stem);
    if src.join("project.toml").is_file() {
        studio_core::import::import_old_project(src, &dest, None)
    } else {
        studio_core::import::import_override_export(src, &dest, "k1", None)
    }
}

/// The bar at the top. It answers what the player chose for AI access.
fn top_bar(root: &mut egui::Ui, quit: &mut bool, ai_on: bool) -> Option<bool> {
    let mut wanted = None;
    let quit_hint = if cfg!(target_os = "macos") {
        format!("Close {} (Cmd+Q).", crate::NAME)
    } else {
        format!("Close {} (Ctrl+Q).", crate::NAME)
    };
    egui::Panel::top("bar")
        .exact_size(theme::BAR)
        .frame(theme::bar_frame())
        .show(root, |ui| {
            ui.horizontal_centered(|ui| {
                ui.label(egui::RichText::new(crate::NAME).strong());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("Quit").on_hover_text(quit_hint).clicked() {
                        *quit = true;
                    }
                    ui.separator();
                    wanted = crate::agent_ws::access_box(ui, ai_on);
                });
            });
        });
    wanted
}

fn level_bar(ui: &mut egui::Ui, picker: &mut Picker, opening: &mut Option<Opening>) {
    let selected = picker.picked.as_ref().map(|(game, module)| {
        let name = picker
            .games
            .iter()
            .find(|(g, _)| g == game)
            .and_then(|(_, modules)| modules.iter().find(|m| &m.resref == module))
            .and_then(|m| m.name.clone());
        match name {
            Some(name) => format!("{name}  ({module})"),
            None => module.clone(),
        }
    });
    match &selected {
        Some(level) => ui.label(egui::RichText::new(level).strong()),
        None => ui.label(egui::RichText::new("No level selected").color(theme::TEXT_DIM)),
    };
    if let Some(message) = &picker.message {
        ui.label(egui::RichText::new(message).color(theme::TEXT_DIM));
    }
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        let ready = picker.picked.is_some() && studio_core::valid_name(&picker.project);
        if ui
            .add_enabled(ready, theme::primary_button("Open"))
            .on_hover_text("Open the level in kjk Studio (double-click a level).")
            .on_disabled_hover_text("Select a level and enter a project name first.")
            .clicked()
            && let Some((game, module)) = picker.picked.clone()
        {
            *opening = Some(Opening::Level {
                game,
                module,
                project: picker.project.clone(),
                folder: None,
                base: None,
            });
        }
        let field = ui.add(
            egui::TextEdit::singleline(&mut picker.project)
                .hint_text("project_name")
                .desired_width(180.0),
        );
        if field.changed() {
            picker.project_edited = !picker.project.is_empty();
        }
        ui.label(egui::RichText::new("Project").color(theme::TEXT_DIM));
        ui.add_space(12.0);
        if ui
            .button("New map…")
            .on_hover_text("Create a new map from game rooms.")
            .clicked()
        {
            picker.new_map_open = true;
            picker.new_map_error = None;
        }
    });
}

fn new_map_dialog(ctx: &egui::Context, picker: &mut Picker, opening: &mut Option<Opening>) {
    let modal = egui::Modal::new(egui::Id::new("new map"))
        .frame(
            egui::Frame::new()
                .fill(theme::RAISED)
                .stroke(egui::Stroke::new(1.0, theme::BORDER))
                .corner_radius(8)
                .inner_margin(20),
        )
        .show(ctx, |ui| {
            ui.set_width(440.0);
            ui.heading("New map");
            ui.add_space(4.0);
            let base = picker
                .picked
                .clone()
                .filter(|(game, _)| *game != Game::JediAcademy);
            match &base {
                Some((game, module)) => ui.label(format!(
                    "The map starts with no rooms. Its lighting, fog, and audio start as those \
                     of {} {module}.",
                    game_label(*game)
                )),
                None => ui.colored_label(
                    theme::WARN,
                    "Select a KOTOR 1 or KOTOR 2 level first. The map takes its lighting, fog, \
                     and audio from that level.",
                ),
            };
            ui.add_space(8.0);
            ui.label("Name");
            let field = ui.add(
                egui::TextEdit::singleline(&mut picker.new_map)
                    .hint_text("my_map")
                    .desired_width(f32::INFINITY),
            );
            if field.changed() {
                picker.new_map_error = None;
            }
            let name = picker.new_map.trim();
            let problem = if name.len() > 12 {
                Some("Map name must be at most 12 characters.".to_string())
            } else {
                studio_core::file_name_problem(name).or_else(|| {
                    base.as_ref()
                        .filter(|(g, _)| has_game_module(picker, *g, name))
                        .map(|(g, _)| {
                            format!("{} already has a module named \"{name}\".", game_label(*g))
                        })
                })
            };
            if let Some(err) = &picker.new_map_error {
                ui.colored_label(theme::ERROR, err);
            } else if let Some(problem) = &problem
                && !picker.new_map.is_empty()
            {
                ui.colored_label(theme::ERROR, problem);
            } else {
                ui.label(
                    egui::RichText::new("1–12 characters: a–z, 0–9, and _.").color(theme::TEXT_DIM),
                );
            }
            ui.add_space(12.0);
            let ready = base.is_some() && problem.is_none();
            let enter = field.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let create = ui.add_enabled(ready, theme::primary_button("Create"));
                if (create.clicked() || (enter && ready))
                    && let Some((game, module)) = base
                {
                    *opening = Some(new_map_opening(game, &module, name));
                    picker.new_map_open = false;
                }
                if ui.button("Cancel").clicked() {
                    picker.new_map_open = false;
                }
            });
        });
    if modal.should_close() {
        picker.new_map_open = false;
    }
}

fn publish(picker: Res<Picker>, mut facts: ResMut<console::DumpFacts>) {
    if !facts.wanted() {
        return;
    }
    facts.0.insert(
        "picker".into(),
        serde_json::json!({
            "games": picker.games.iter().map(|(game, modules)| serde_json::json!({
                "game": game.key(),
                "modules": modules.len(),
                "named": modules.iter().filter(|m| m.name.is_some()).count(),
            })).collect::<Vec<_>>(),
            "projects": picker.projects.iter().map(|p| serde_json::json!({
                "id": p.id, "name": p.name, "folder": p.folder, "game": p.game, "module": p.module,
                "nothing": p.nothing,
            })).collect::<Vec<_>>(),
            "message": picker.message,
            "closed": picker.closed.as_ref().map(|closed| &closed.why),
        }),
    );
}
