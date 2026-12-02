//! What `kjk-level-editor` shows when it is started with no module: the
//! projects made so far, and every module of each KOTOR game installed,
//! with its entry area's name, to pick one to edit. When Jedi Academy is
//! installed, its levels are listed too, to cut into rooms (`ja_rooms`).
//! A project that keeps a Jedi Academy level's rooms is listed with that
//! level, beside its KOTOR level if it has one.
//!
//! A project is opened once in a process, before any install is read
//! (`level_edit::active`), so the picker does not load the level itself. It
//! starts the editor again, as a program of its own, on what was picked,
//! and closes.

use std::path::PathBuf;
use std::sync::mpsc::{Receiver, channel};

use bevy::prelude::*;
use bevy_egui::{EguiContexts, EguiPlugin, EguiPrimaryContextPass, egui};
use fmt_odyssey::ResType;
use vfs::Game;

use kjk_game::scene::FlyControls;

use crate::theme;

/// A module the picker lists.
struct Module {
    resref: String,
    /// Its entry area's name, once read (`names`); `None` until then, and
    /// for one that has none.
    name: Option<String>,
}

/// A project found in the projects' folder.
#[derive(Debug, Clone)]
pub(crate) struct Found {
    pub(crate) name: String,
    pub(crate) game: String,
    pub(crate) module: String,
    /// When its folder last changed, for the newest first.
    changed: Option<std::time::SystemTime>,
}

/// The picker's state.
#[derive(Resource)]
struct Picker {
    /// Each KOTOR game installed, with its modules.
    games: Vec<(Game, Vec<Module>)>,
    tab: usize,
    projects: Vec<Found>,
    /// The modules' names as the thread reads them.
    names: std::sync::Mutex<Receiver<(Game, String, String)>>,
    search: String,
    /// The module picked: its game and resref.
    picked: Option<(Game, String)>,
    project: String,
    /// The name of a new map to make from the picked level.
    new_map: String,
    /// Whether the New map dialog is open.
    new_map_open: bool,
    message: Option<String>,
    headless: bool,
    fonts_set: bool,
}

/// Adds the picker to the game's app.
pub fn install(app: &mut App, headless: bool) {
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
        let modules = vfs::resolver::Resolver::modules(&index)
            .into_iter()
            .map(|resref| Module { resref, name: None })
            .collect();
        games.push((game, modules));
        indexes.push((game, index));
    }
    // Jedi Academy's levels, to cut into rooms. A level is named as the
    // game names it: its path without `maps/` and `.bsp`.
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
        .expect("the names' thread starts");
    app.insert_resource(Picker {
        games,
        tab: 0,
        projects: projects(),
        names: std::sync::Mutex::new(names),
        search: String::new(),
        picked: None,
        project: String::new(),
        new_map: String::new(),
        new_map_open: false,
        message: None,
        headless,
        fonts_set: false,
    })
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
    .add_systems(Update, (crate::ui::attach_egui, take_names, commands))
    .add_systems(EguiPrimaryContextPass, window)
    .add_systems(Update, publish);
}

/// Each module's entry area's name (its ARE's `Name`), else the module's
/// own (its IFO's `Mod_Name`), sent as it is read.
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
            return Some(level_edit::game_text(own));
        }
        let line = talk.as_ref()?.text(loc.strref)?;
        (!line.is_empty()).then(|| level_edit::game_text(line))
    };
    for resref in vfs::resolver::Resolver::modules(index) {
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

/// The Jedi Academy levels the projects keep rooms of
/// (`level_edit::ja_rooms`), each as a project of the game `ja`.
fn ja_projects(folder: &std::path::Path) -> Vec<Found> {
    std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .flat_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            (level_edit::ja_rooms::kept(&entry.path()).into_iter()).map(move |(level, changed)| {
                Found {
                    name: name.clone(),
                    game: Game::JediAcademy.key().to_string(),
                    module: level_edit::ja_rooms::short(&level).to_string(),
                    changed,
                }
            })
        })
        .collect()
}

/// The projects in the projects' folder, the newest first.
pub(crate) fn projects() -> Vec<Found> {
    let Some(folder) = level_edit::projects_folder(|var| std::env::var(var).ok()) else {
        return Vec::new();
    };
    let mut found: Vec<Found> = std::fs::read_dir(&folder)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            let project = level_edit::Project::open(&path).ok()?;
            let changed = std::fs::metadata(path.join(level_edit::project::PROJECT_FILE))
                .and_then(|meta| meta.modified())
                .ok();
            let changed = [
                level_edit::project::AREA_FILE,
                &format!("{}.git", project.area),
            ]
            .iter()
            .filter_map(|file| {
                std::fs::metadata(path.join(file))
                    .and_then(|m| m.modified())
                    .ok()
            })
            .chain(changed)
            .max();
            Some(Found {
                name: project.name,
                game: project.game,
                module: project.module,
                changed,
            })
        })
        .collect();
    found.extend(ja_projects(&folder));
    found.sort_by(|a, b| b.changed.cmp(&a.changed).then(a.name.cmp(&b.name)));
    found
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

/// The editor started on `game`'s `module`, in project `project`, and the
/// picker closed; with `base`, on a new map named `module` whose area
/// starts from `base`'s. A Jedi Academy level is started in the rooms tool.
/// Any project keeps its rooms, whatever game the project edits. A
/// headless picker (a check) names what it would start.
fn open(
    picker: &mut Picker,
    exit: &mut MessageWriter<AppExit>,
    (game, module, project): (Game, &str, &str),
    base: Option<&str>,
) {
    if base.is_some() && game == Game::JediAcademy {
        picker.message =
            Some("Select a KOTOR 1 or KOTOR 2 level as the base for a new map.".to_string());
        return;
    }
    if base.is_some()
        && let Some(problem) = level_edit::map::name_problem(module)
    {
        picker.message = Some(format!("{problem}."));
        return;
    }
    let folder = match level_edit::folder_of(project, |var| std::env::var(var).ok()) {
        Ok(folder) => folder,
        Err(why) => {
            picker.message = Some(why);
            return;
        }
    };
    // A project of another game cannot take the level. Any other project
    // takes a level of its game beside the ones it has (`main::setup`).
    if game != Game::JediAcademy
        && let Ok(found) = level_edit::Project::open(&folder)
        && found.game != game.key()
    {
        picker.message = Some(format!(
            "Project \"{project}\" already uses {} {}. Choose another name.",
            found.game, found.module
        ));
        return;
    }
    // The names as `child::project_arg` says they are given.
    let mut args = vec![crate::child::project_arg(project)];
    args.extend(base.map(|base| format!("--new-map={base}")));
    args.extend(["--", game.key(), module].map(str::to_string));
    if picker.headless {
        let message = format!("would start kjk-level-editor {}", args.join(" "));
        info!(target: "editor", "{message}");
        picker.message = Some(message);
        return;
    }
    let me: Result<PathBuf, String> = std::env::current_exe().map_err(|error| error.to_string());
    match me.and_then(|me| {
        std::process::Command::new(me)
            .args(args)
            .spawn()
            .map_err(|error| error.to_string())
    }) {
        Ok(_) => {
            exit.write(AppExit::Success);
        }
        Err(why) => picker.message = Some(format!("Failed to launch editor: {why}")),
    }
}

/// `edit open GAME MODULE [PROJECT]`, `edit search TEXT` and `edit close`,
/// for checks.
fn commands(
    mut picker: ResMut<Picker>,
    mut requests: ResMut<console::EditRequests>,
    mut exit: MessageWriter<AppExit>,
) {
    for words in std::mem::take(&mut requests.0) {
        let words: Vec<&str> = words.iter().map(String::as_str).collect();
        match words.as_slice() {
            ["open", game, module, rest @ ..] => {
                let Some(game) = Game::from_key(game) else {
                    picker.message = Some(format!("{game} is not k1, tsl or ja"));
                    continue;
                };
                let project =
                    (rest.first()).map_or_else(|| project_for(module), |name| name.to_string());
                open(&mut picker, &mut exit, (game, module, &project), None);
            }
            ["new", game, base, name] => {
                let Some(game) = Game::from_key(game) else {
                    picker.message = Some(format!("{game} is not k1 or tsl"));
                    continue;
                };
                open(&mut picker, &mut exit, (game, name, name), Some(base));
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

/// The project's name a level starts with: the level's own, a folder in
/// it joined by `-` (`mp/ffa3` is `mp-ffa3`), since a project's name is a
/// folder's name.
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
    mut exit: MessageWriter<AppExit>,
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
    let mut opening: Option<(Game, String, String)> = None;
    // A new map to make: its game, the level it starts from and its name.
    let mut making: Option<(Game, String, String)> = None;
    let mut quit = ctx.input(|input| input.modifiers.command && input.key_pressed(egui::Key::Q));
    top_bar(&mut root, &mut quit);
    egui::Panel::left("projects")
        .resizable(true)
        .default_size(300.0)
        .frame(egui::Frame::new().fill(theme::PANEL).inner_margin(12))
        .show(&mut root, |ui| {
            theme::section(ui, "Projects");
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
                    // The level's name, once the thread has read it.
                    let level = picker
                        .games
                        .iter()
                        .find(|(g, _)| Some(*g) == game)
                        .and_then(|(_, modules)| {
                            modules.iter().find(|m| m.resref == project.module)
                        })
                        .and_then(|m| m.name.clone());
                    let under = format!(
                        "{}  ·  {}{}",
                        game.map_or(project.game.clone(), |game| game_label(game).to_string()),
                        level.map_or(String::new(), |name| format!("{name}, ")),
                        project.module
                    );
                    if theme::card_row(ui, &project.name, &under).clicked()
                        && let Some(game) = game
                    {
                        opening = Some((game, project.module.clone(), project.name.clone()));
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
                picker.project = project_for(&resref);
                picker.picked = Some((game, resref.clone()));
                if now {
                    opening = Some((game, resref.clone(), project_for(&resref)));
                }
            }
        });
    if picker.new_map_open {
        new_map_dialog(&ctx, picker, &mut making);
    }
    if quit {
        exit.write(AppExit::Success);
    }
    if let Some((game, base, name)) = making {
        open(picker, &mut exit, (game, &name, &name), Some(&base));
    }
    if let Some((game, module, project)) = opening {
        open(picker, &mut exit, (game, &module, &project), None);
    }
}

/// The picker's top bar: the program's name and Quit.
fn top_bar(root: &mut egui::Ui, quit: &mut bool) {
    egui::Panel::top("bar")
        .exact_size(theme::BAR)
        .frame(theme::bar_frame())
        .show(root, |ui| {
            ui.horizontal_centered(|ui| {
                ui.label(egui::RichText::new(crate::NAME).strong());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .button("Quit")
                        .on_hover_text(format!("Close {} (Ctrl+Q).", crate::NAME))
                        .clicked()
                    {
                        *quit = true;
                    }
                });
            });
        });
}

/// The bottom bar: the level selected, the picker's last message, New map,
/// the project's name and Open.
fn level_bar(ui: &mut egui::Ui, picker: &mut Picker, opening: &mut Option<(Game, String, String)>) {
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
        let ready = picker.picked.is_some() && level_edit::valid_name(&picker.project);
        if ui
            .add_enabled(ready, theme::primary_button("Open"))
            .on_hover_text("Open the level in the editor (double-click a level).")
            .on_disabled_hover_text("Select a level and enter a project name first.")
            .clicked()
            && let Some((game, module)) = picker.picked.clone()
        {
            *opening = Some((game, module, picker.project.clone()));
        }
        ui.add(
            egui::TextEdit::singleline(&mut picker.project)
                .hint_text("project_name")
                .desired_width(180.0),
        );
        ui.label(egui::RichText::new("Project").color(theme::TEXT_DIM));
        ui.add_space(12.0);
        if ui
            .button("New map…")
            .on_hover_text("Create a new map from game rooms.")
            .clicked()
        {
            picker.new_map_open = true;
        }
    });
}

/// The New map dialog: a name for the map, made from the rooms of the
/// selected KOTOR level's game, with that level's lighting, fog and audio.
fn new_map_dialog(
    ctx: &egui::Context,
    picker: &mut Picker,
    making: &mut Option<(Game, String, String)>,
) {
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
            let problem = level_edit::map::name_problem(&picker.new_map);
            match &problem {
                Some(problem) if !picker.new_map.is_empty() => {
                    ui.colored_label(theme::ERROR, format!("Invalid name: {problem}."));
                }
                _ => {
                    ui.label(
                        egui::RichText::new("1–12 characters: a–z, 0–9, and _.")
                            .color(theme::TEXT_DIM),
                    );
                }
            }
            ui.add_space(12.0);
            let ready = base.is_some() && problem.is_none();
            let enter = field.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let create = ui.add_enabled(ready, theme::primary_button("Create"));
                if (create.clicked() || (enter && ready))
                    && let Some((game, module)) = base
                {
                    *making = Some((game, module, picker.new_map.clone()));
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

/// The picker's facts for `dump`.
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
                "name": p.name, "game": p.game, "module": p.module,
            })).collect::<Vec<_>>(),
            "message": picker.message,
        }),
    );
}
