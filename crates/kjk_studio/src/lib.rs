//! kjk Studio, the visual editor of the kjk Modding SDK
//! (`docs/modding-sdk/studio/GUIDE.md`). Opens a KOTOR module, a new map
//! recipe, or a Jedi Academy level, edits it across the Scene, Scripts, and
//! Agent workspaces, and saves directly into a standard `engine_api = "0.4"`
//! mod folder. It never writes into a game install.
//!
//! The program `kjk-studio` (`src/kjk_studio.rs`) calls [`run`]. Studio is a
//! library so that a change in a crate below it compiles the small program
//! again, not all of Studio.

// `live.json` (`agent`) is one long `json!`.
#![recursion_limit = "256"]

mod agent;
mod agent_ws;
mod ai;
mod assets;
mod bake;
mod character;
mod child;
mod choose;
mod conversations;
mod details;
mod distance;
mod elsewhere;
mod engine;
mod far_haze;
mod file;
mod game_levels;
mod gizmos;
mod hearing;
mod items;
mod ja_rooms;
mod keys;
mod lamps;
mod lighting;
mod links;
mod listen;
mod look_tables;
mod markers;
mod memory;
mod nav_links;
mod new_mod;
mod outliner;
mod picker;
mod picture;
mod play_lighting;
mod problems;
mod quest_links;
mod quests;
mod recover;
mod rest;
mod run;
mod script_edit;
mod script_view;
mod scripts_ws;
mod sky;
mod stage;
mod state;
mod test_play;
mod theme;
mod thumbs;
mod ui;
mod vehicle;
mod viewport;
mod watch;
mod workspace;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;

use asset_odyssey::module::ModuleIr;
use clap::Parser;
use fmt_odyssey::ResType;
use game_render::runtime;
use kjk_game::installs::Install;
use kjk_game::viewer::ResolverSource;
use studio_core::Project;
use vfs::Game;
use vfs::resolver::{Resolver, TextureQuality};

use crate::ai::Ai;
use crate::game_levels::{Course, GameLevels};

/// The program's display name in window titles and bars.
pub(crate) const NAME: &str = "kjk Studio";
/// The window title while editing a level or Jedi Academy rooms.
const STUDIO_WINDOW: &str = "kjk Studio";

/// kjk Studio, the visual editor of the kjk Modding SDK. Edits KOTOR areas,
/// builds new maps from recipes, cuts Jedi Academy rooms, and authors scripts,
/// dialogues, quests, and items directly inside a mod folder.
#[derive(Parser)]
#[command(name = "kjk-studio")]
struct Cli {
    /// `k1`, `tsl`, `ja`, `vehicle` (the vehicle editor), or `import` (to convert
    /// an old `kjk-editor` 0.20.x project or `override/kjk-*` export into a mod
    /// folder). The folder of a mod alone opens that mod. Omit to open the
    /// project and level picker.
    #[arg(value_name = "GAME|FOLDER")]
    game: Option<String>,
    /// Module name (e.g. `ebo_m12aa`, or `course` for the install-free proving
    /// ground); for `ja`, a level such as `t1_sour`; for `import`, the source
    /// folder path; for `vehicle`, the folder of the mod.
    module: Option<String>,
    /// Project id or mod folder path (defaults to `studio/projects/<module>/`,
    /// created if missing).
    #[arg(long)]
    project: Option<String>,
    /// Destination folder for `kjk-studio import <folder>`.
    #[arg(long)]
    out: Option<PathBuf>,
    /// Optional mod id override for `kjk-studio import <folder>`.
    #[arg(long)]
    id: Option<String>,
    /// Create a new map named MODULE, inheriting lighting, fog, and audio from
    /// BASE.
    #[arg(long, value_name = "BASE")]
    new_map: Option<String>,
    /// In-game display title for a new map (defaults to MODULE).
    #[arg(long)]
    title: Option<String>,
    /// Commands to run, e.g. 'edit select MetalBox; dump; quit'.
    #[arg(long)]
    cmds: Option<String>,
    /// Run without a window, rendering into an off-screen image.
    #[arg(long)]
    headless: bool,
    /// Start in viewer mode: only the view, with no panel or editor
    /// overlay, as the `viewer on` command gives.
    #[arg(long)]
    viewer: bool,
    /// Headless frame size, e.g. `1600x900`.
    #[arg(long, value_parser = parse_size)]
    size: Option<(u32, u32)>,
    /// Take one picture of the view alone, without the panels, once it has
    /// settled, write it to this PNG file and quit. The file is written
    /// under a temporary name and renamed, so it is whole once it is there.
    #[arg(long, value_name = "FILE")]
    shot: Option<PathBuf>,
    /// Where the camera starts: X Y Z in metres, then yaw and pitch in
    /// degrees, as the command `camera` takes them.
    #[arg(long, num_args = 5, allow_negative_numbers = true, value_names = ["X", "Y", "Z", "YAW", "PITCH"])]
    camera: Option<Vec<f32>>,
    /// Watch mounted mod folder(s) for live asset hot-reload (`.mdl`/`.mdx`,
    /// `.tpc`/`.tga`/`.txi`, `models/*.toml`, `.2da`).
    #[arg(long)]
    watch: bool,
    /// Loose mod folder(s) to mount ephemerally in `kjk-studio character` mode. The
    /// vehicle editor uses the records and the models of these mods too.
    #[arg(long = "mod", value_name = "DIR")]
    mod_folders: Vec<PathBuf>,
    /// Profile `.toml` to mount in `kjk-studio character` mode.
    #[arg(long, value_name = "FILE")]
    profile: Option<PathBuf>,
    /// Canonical base mannequin preset (`female` or `male`; legacy `k1_*`/`tsl_*` aliases accepted).
    #[arg(long)]
    mannequin: Option<String>,
    /// `appearance.2da` row number for `kjk-studio character`.
    #[arg(long)]
    appearance: Option<u32>,
    /// Direct body `.mdl` resref override.
    #[arg(long)]
    body: Option<String>,
    /// Direct body texture resref override.
    #[arg(long)]
    body_tex: Option<String>,
    /// Head override (`heads.2da` row number or direct `.mdl` resref).
    #[arg(long)]
    head: Option<String>,
    /// Direct head texture resref override.
    #[arg(long)]
    head_tex: Option<String>,
    /// Armor/robe override (`.uti` resref or direct body `.mdl` resref).
    #[arg(long)]
    armor: Option<String>,
    /// Headgear override (`gogglehook`, `.uti` or `.mdl` resref).
    #[arg(long)]
    headgear: Option<String>,
    /// Right-hand weapon (`rhand`, `.uti` or `.mdl` resref).
    #[arg(long)]
    rhand: Option<String>,
    /// Left-hand weapon (`lhand`, `.uti` or `.mdl` resref).
    #[arg(long)]
    lhand: Option<String>,
    /// Stage for `kjk-studio character`: `neutral` (default) or a module name.
    #[arg(long, default_value = "neutral")]
    stage: String,
    /// Placement `X,Y,Z` or `X,Y,Z,YAW` (metres, degrees) for `kjk-studio character`.
    #[arg(long, allow_hyphen_values = true)]
    at: Option<String>,
    /// Initial animation clip name (e.g. `pause1`, `walk`, `tlknorm`, `rest`).
    #[arg(long)]
    clip: Option<String>,
    /// Lighting mode (`enhanced`, `classic`, or `baked`).
    #[arg(long)]
    lighting: Option<String>,
}

/// The version of this program.
pub(crate) fn version() -> &'static str {
    kjk_game::build_stamp().version
}

/// Whether `a` and `b` are the same folder on the disk.
pub(crate) fn same_folder(a: &Path, b: &Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    }
}

/// Ends this start of Studio, because the Studio that runs has its mod now.
fn handed_over(says: &str) -> ExitCode {
    println!("{says}");
    ExitCode::SUCCESS
}

pub(crate) fn parse_size(text: &str) -> Result<(u32, u32), String> {
    let (width, height) = text
        .split_once('x')
        .ok_or("use WIDTHxHEIGHT, e.g. 1600x900")?;
    let number = |part: &str| {
        part.parse::<u32>()
            .ok()
            .filter(|n| (16..=8192).contains(n))
            .ok_or_else(|| format!("{part}: a size from 16 to 8192"))
    };
    Ok((number(width)?, number(height)?))
}

/// Checks `--viewer`, `--shot` and `--camera`, which only a KOTOR level
/// opened as GAME MODULE takes. The picker and Jedi Academy levels would
/// ignore them, and a `--shot` run would then never end.
fn check_level_flags(cli: &Cli) -> Result<(), String> {
    let given: Vec<&str> = [
        (cli.viewer, "--viewer"),
        (cli.shot.is_some(), "--shot"),
        (cli.camera.is_some(), "--camera"),
    ]
    .into_iter()
    .filter_map(|(given, flag)| given.then_some(flag))
    .collect();
    let ja_level = (cli.game.as_deref()).is_none_or(|game| game.eq_ignore_ascii_case("ja"));
    if !given.is_empty() && ja_level {
        let works = if given.len() == 1 { "works" } else { "work" };
        return Err(format!(
            "{} only {works} with a KOTOR level, opened as GAME MODULE or as FOLDER.",
            given.join(", ")
        ));
    }
    if let Some(shot) = &cli.shot
        && !shot
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("png"))
    {
        return Err("--shot writes a PNG file, so its name must end in .png".into());
    }
    if let Some(camera) = &cli.camera
        && camera.iter().any(|number| !number.is_finite())
    {
        return Err("--camera takes five finite numbers".into());
    }
    Ok(())
}

/// Attaches to the parent terminal console on Windows ONLY when CLI or
/// headless flags are passed (finding 43: interactive GUI launches stay
/// detached so Ctrl+C in a terminal never kills an unsaved Studio window).
#[cfg(all(windows, not(debug_assertions)))]
fn attach_console() {
    use windows_sys::Win32::System::Console::{ATTACH_PARENT_PROCESS, AttachConsole};
    let cli_mode = std::env::args().skip(1).any(|arg| {
        matches!(
            arg.as_str(),
            "--help" | "-h" | "--version" | "-V" | "--headless" | "--cmds" | "--shot" | "import"
        ) || arg.starts_with("--cmds=")
            || arg.starts_with("--shot=")
    });
    if cli_mode {
        // SAFETY: AttachConsole takes a process id and fails harmlessly when no
        // parent console exists.
        unsafe { AttachConsole(ATTACH_PARENT_PROCESS) };
    }
}

/// The commit and the release a program was built from, which the program
/// hands to `run` (`crates/studio/build.rs`).
pub use kjk_game::BuildStamp;

/// Runs kjk Studio with the program's command line, its commit stamp and the
/// rendering systems in crates of their own that the program `kjk-studio`
/// hands in (`kjk_game::systems`), and returns its exit code. The program
/// stamps itself, because only its build sees every crate it is built from,
/// the rendering systems among them.
pub fn run(stamp: BuildStamp, systems: &'static [kjk_game::systems::SystemCrate]) -> ExitCode {
    run_with(stamp, systems, &[])
}

/// The same for the program of a project. `parts` are its crates that take part in the
/// simulation, so Studio knows their handling models, records and generators
/// (`docs/modding-sdk/native/README.md`).
pub fn run_with(
    stamp: BuildStamp,
    systems: &'static [kjk_game::systems::SystemCrate],
    parts: &[sim::Register],
) -> ExitCode {
    if let Err(why) = engine::begin_with(parts) {
        eprintln!("this program cannot start: {why}");
        return ExitCode::from(2);
    }
    // The game reads the program's stamp for crash reports and run
    // manifests (`crates/studio/build.rs`).
    kjk_game::set_build_stamp(stamp);
    // The rendering systems and what rendering builds from an area while
    // it loads, before Studio loads its first.
    runtime::install(systems);
    // The vehicles and the star systems of the areas that Studio opens.
    kjk_game::installs::set_engine(engine::engine().clone());
    // Register the built-in stage plugins so sim worlds build without an unset plugin error.
    sim::set_default_stage_plugins(combat_builtin::stage_plugins());
    #[cfg(all(windows, not(debug_assertions)))]
    attach_console();
    let cli = Cli::parse();

    // `kjk-studio character <k1|tsl> [...]` — Character Preview & Hot-Reload Mode.
    if cli
        .game
        .as_deref()
        .is_some_and(|g| g.eq_ignore_ascii_case("character"))
    {
        return run_character(&cli);
    }

    // `kjk-studio vehicle <mod folder>`, the vehicle editor.
    if cli
        .game
        .as_deref()
        .is_some_and(|g| g.eq_ignore_ascii_case("vehicle"))
    {
        return run_vehicle(&cli);
    }

    // `kjk-studio import <folder> [--out <dest>] [--id <mod-id>]` (decision D10).
    if cli
        .game
        .as_deref()
        .is_some_and(|g| g.eq_ignore_ascii_case("import"))
    {
        return run_import(cli.module.as_deref(), cli.out.as_deref(), cli.id.as_deref());
    }

    if let Err(why) = check_level_flags(&cli) {
        eprintln!("kjk-studio: {why}");
        return ExitCode::from(2);
    }

    let commands = match console::parse_with_edits(cli.cmds.as_deref().unwrap_or("")) {
        Ok(commands) => commands,
        Err(error) => {
            eprintln!("--cmds: {error}");
            return ExitCode::from(2);
        }
    };
    for command in &commands {
        if let console::Command::Line(line) = command {
            eprintln!("kjk-studio: unknown command in --cmds: {line:?}");
            return ExitCode::from(2);
        }
    }
    let size = cli.size.unwrap_or(kjk_game::scene::HEADLESS_SIZE);
    let script = cli.cmds.clone().unwrap_or_else(String::new);
    let headless = cli.headless;
    let pick = |ai, closed: Option<file::Closed>, commands, script| {
        run_game(runtime::RunOptions {
            commands,
            script,
            headless,
            size,
            games: Box::new(|| serde_json::Value::Null),
            scene: runtime::Scene::Loaded(Box::default()),
            plugins: Some(Box::new(move |app| {
                picker::install(app, ai, headless, closed)
            })),
            asks_before_closing: true,
            sound: false,
            tool_window: Some(NAME),
            profile: None,
            active_profiles: Vec::new(),
            bake: None,
            combat_modes: sim::CombatModeRegistry::new(),
        })
    };
    // One Studio at a time shows what the player opens. A start with a level, a
    // picture or commands does its own work, so it hands nothing over.
    let own_work = cli.module.is_some() || cli.shot.is_some() || cli.cmds.is_some();
    let (Some(game), module) = (&cli.game, &cli.module) else {
        return match Ai::start(headless, (!own_work).then_some(None)) {
            Ok(ai) => pick(ai, None, commands, script),
            Err(says) => handed_over(&says),
        };
    };
    if module.is_none() && Game::from_key(game).is_some() {
        eprintln!(
            "kjk-studio: specify both GAME and MODULE, the FOLDER of a mod, `import FOLDER`, or \
             nothing to open the picker"
        );
        return ExitCode::from(2);
    }
    if let Some(module) = module
        && game.eq_ignore_ascii_case("ja")
    {
        let (rooms, scene) = match ja_rooms::Rooms::open(module, cli.project.as_deref()) {
            Ok(opened) => opened,
            Err(error) => {
                eprintln!("kjk-studio: {error}");
                return ExitCode::FAILURE;
            }
        };
        return run_game(runtime::RunOptions {
            commands,
            script,
            headless: cli.headless,
            size,
            games: Box::new(|| serde_json::Value::Null),
            scene: runtime::Scene::Loaded(Box::new(scene)),
            plugins: Some(Box::new(move |app| ja_rooms::install(app, rooms))),
            asks_before_closing: false,
            sound: false,
            tool_window: Some(STUDIO_WINDOW),
            profile: None,
            active_profiles: Vec::new(),
            bake: None,
            combat_modes: sim::CombatModeRegistry::new(),
        });
    }
    // The Studio that runs has another working folder, so it gets the whole
    // path. A folder that is not there opens nowhere, and this Studio says so.
    let folder = Path::new(game).canonicalize().ok().filter(|_| !own_work);
    let ai = match Ai::start(headless, folder.map(Some)) {
        Ok(ai) => ai,
        Err(says) => return handed_over(&says),
    };
    let setup = match module {
        Some(module) => {
            let new_map = (cli.new_map.as_deref())
                .map(|base| (base, cli.title.as_deref().unwrap_or(module.as_str())));
            setup(game, module, cli.project.as_deref(), new_map)
        }
        None => setup_folder(Path::new(game)),
    };
    // The player opened a mod from the launcher or from its folder, and sees
    // no terminal.
    let opened = (module.is_none() && !headless && cli.shot.is_none()).then(|| PathBuf::from(game));
    let setup = match setup {
        Ok(setup) => setup,
        Err(error) => {
            eprintln!("kjk-studio: {error}");
            if let Some(folder) = opened {
                let closed = file::Closed { why: error, folder };
                return pick(ai, Some(closed), commands, script);
            }
            return ExitCode::FAILURE;
        }
    };
    picker::record_recent(&setup.project.folder);
    let (viewer, shot) = (cli.viewer, cli.shot);
    let camera = cli.camera.map(|numbers| console::CameraPose {
        position: [numbers[0], numbers[1], numbers[2]],
        yaw: numbers[3],
        pitch: numbers[4],
        fov: None,
    });
    let watch_enabled = cli.watch;
    let watch_dirs = if watch_enabled {
        setup
            .install
            .as_ref()
            .map(|inst| {
                inst.mod_folder_paths()
                    .into_iter()
                    .map(|(_, p)| p)
                    .collect::<Vec<_>>()
            })
            .unwrap_or_else(|| vec![setup.project.folder.clone()])
    } else {
        Vec::new()
    };
    run_game(runtime::RunOptions {
        commands,
        script,
        headless,
        size,
        games: Box::new(|| serde_json::Value::Null),
        // The first draw puts its scene in place of this empty one. It runs
        // among the program's plugins because the logger exists only from
        // then on, and its lines name a stale wall bake.
        scene: runtime::Scene::Loaded(Box::default()),
        plugins: Some(Box::new(move |app| {
            let (mut state, scene) = match state::EditorState::new_viewing(setup, viewer) {
                Ok(drawn) => drawn,
                Err(error) => {
                    bevy::log::error!("kjk-studio: failed to render area: {error}");
                    if let Some(folder) = opened {
                        let closed = file::Closed { why: error, folder };
                        return picker::install(app, ai, headless, Some(closed));
                    }
                    // No window is open yet.
                    std::process::exit(1);
                }
            };
            if let Some(path) = shot {
                state.pictures_asked.push(picture::Asked {
                    request: console::PictureRequest {
                        path,
                        of: None,
                        size: None,
                        settle: console::Settle::View,
                    },
                    bare: true,
                    quit: true,
                    ticket: picture::Ticket::default(),
                });
            }
            kjk_game::scene::set_primary_scene_world(app.world_mut(), Box::new(scene));
            // A new bake is put in place of the shown one without spawning the
            // scene again (`game_render::bake_swap`).
            app.insert_resource(game_render::spawn::KeepBakeLitMeshes);
            ui::install(app, state, ai, headless);
            if watch_enabled {
                app.insert_resource(watch::AssetWatcher::start(watch_dirs, true));
            }
            if let Some(pose) = camera {
                app.add_systems(
                    bevy::app::Startup,
                    move |mut request: bevy::prelude::ResMut<console::CameraRequest>| {
                        request.0 = Some(pose);
                    },
                );
            }
        })),
        asks_before_closing: true,
        sound: true,
        tool_window: Some(STUDIO_WINDOW),
        profile: None,
        active_profiles: Vec::new(),
        bake: None,
        combat_modes: sim::CombatModeRegistry::new(),
    })
}

fn parse_at_arg(raw: &str) -> Result<([f32; 3], f32), String> {
    let parts: Vec<f32> = raw
        .split(',')
        .map(|p| p.trim().parse::<f32>())
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| format!("--at {raw:?}: expected X,Y,Z or X,Y,Z,YAW"))?;
    if !parts.iter().all(|n| n.is_finite()) {
        return Err("--at takes finite numbers".into());
    }
    match parts.as_slice() {
        [x, y, z] => Ok(([*x, *y, *z], 0.0)),
        [x, y, z, yaw] => Ok(([*x, *y, *z], *yaw)),
        _ => Err(format!("--at {raw:?}: expected X,Y,Z or X,Y,Z,YAW")),
    }
}

/// The vehicle editor with the mod in the folder that the command line names.
fn run_vehicle(cli: &Cli) -> ExitCode {
    let Some(folder) = cli.module.as_deref() else {
        eprintln!("kjk-studio vehicle: name the folder of a mod");
        return ExitCode::from(2);
    };
    let script = cli.cmds.clone().unwrap_or_else(String::new);
    let commands = match console::parse_with_edits(&script) {
        Ok(commands) => commands,
        Err(error) => {
            eprintln!("--cmds: {error}");
            return ExitCode::from(2);
        }
    };
    let folder = std::path::Path::new(folder);
    let workshop = match vehicle::Workshop::open(folder, cli.mod_folders.clone()) {
        Ok(workshop) => workshop,
        Err(says) => {
            eprintln!("kjk-studio vehicle: {says}");
            return ExitCode::FAILURE;
        }
    };
    let headless = cli.headless;
    run_game(runtime::RunOptions {
        commands,
        script,
        headless,
        size: cli.size.unwrap_or(kjk_game::scene::HEADLESS_SIZE),
        games: Box::new(|| serde_json::Value::Null),
        scene: runtime::Scene::Loaded(Box::default()),
        plugins: Some(Box::new(move |app| {
            vehicle::install(app, workshop, headless);
        })),
        asks_before_closing: true,
        sound: false,
        tool_window: Some(NAME),
        profile: None,
        active_profiles: Vec::new(),
        bake: None,
        combat_modes: sim::CombatModeRegistry::new(),
    })
}

fn run_character(cli: &Cli) -> ExitCode {
    let Some(game_arg) = cli.module.as_deref() else {
        eprintln!("kjk-studio character: specify game (`k1` or `tsl`)");
        return ExitCode::from(2);
    };
    let Some(game) = Game::from_key(game_arg).filter(|g| matches!(g, Game::Kotor1 | Game::Kotor2))
    else {
        eprintln!("kjk-studio character: expected `k1` or `tsl`, got {game_arg:?}");
        return ExitCode::from(2);
    };
    if let Some(shot) = &cli.shot
        && !shot
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("png"))
    {
        eprintln!("kjk-studio character: --shot must end in .png");
        return ExitCode::from(2);
    }
    let (at, yaw_deg) = match cli.at.as_deref() {
        Some(raw) => match parse_at_arg(raw) {
            Ok(parsed) => parsed,
            Err(why) => {
                eprintln!("kjk-studio character: {why}");
                return ExitCode::from(2);
            }
        },
        None => ([0.0, 0.0, 0.0], 0.0),
    };
    let mut spec = kjk_game::viewer::CharacterPreviewSpec {
        appearance: cli.appearance,
        body: cli.body.clone(),
        body_tex: cli.body_tex.clone(),
        head: cli.head.clone(),
        head_tex: cli.head_tex.clone(),
        armor: cli.armor.clone(),
        headgear: cli.headgear.clone(),
        rhand: cli.rhand.clone(),
        lhand: cli.lhand.clone(),
        custom_hooks: Vec::new(),
        clip: cli.clip.clone(),
    };
    if let Some(preset_name) = cli.mannequin.as_deref() {
        let Some(preset) = character::MannequinPreset::parse(preset_name) else {
            eprintln!(
                "kjk-studio character: unknown --mannequin {preset_name:?} (use female or male)"
            );
            return ExitCode::from(2);
        };
        preset.apply_to(&mut spec);
        // CLI overrides take precedence over mannequin preset defaults.
        if let Some(a) = cli.appearance {
            spec.appearance = Some(a);
        }
        if let Some(b) = &cli.body {
            spec.body = Some(b.clone());
        }
        if let Some(t) = &cli.body_tex {
            spec.body_tex = Some(t.clone());
        }
        if let Some(h) = &cli.head {
            spec.head = Some(h.clone());
        }
        if let Some(ht) = &cli.head_tex {
            spec.head_tex = Some(ht.clone());
        }
        if let Some(a) = &cli.armor {
            spec.armor = Some(a.clone());
        }
    }
    let ai = match Ai::start(cli.headless, None) {
        Ok(ai) => ai,
        Err(says) => return handed_over(&says),
    };
    let (install, watch_dirs) =
        match character::open_character_install(game, &cli.mod_folders, cli.profile.as_deref()) {
            Ok(opened) => opened,
            Err(why) => {
                eprintln!("kjk-studio character: {why}");
                return ExitCode::FAILURE;
            }
        };
    let resolver = match install.resolver(None) {
        Ok(r) => r,
        Err(why) => {
            eprintln!("kjk-studio character: {why}");
            return ExitCode::FAILURE;
        }
    };
    let (light_view, lighting_mode) = match cli
        .lighting
        .as_deref()
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("classic") => (
            kjk_game::light_mode::Mode::Off,
            kjk_game::rolloff::LightingMode::Classic,
        ),
        Some("baked") => (
            kjk_game::light_mode::Mode::Baked,
            kjk_game::rolloff::LightingMode::Baked,
        ),
        _ => (
            kjk_game::light_mode::Mode::Off,
            kjk_game::rolloff::LightingMode::Enhanced,
        ),
    };
    let mut char_state =
        character::CharacterState::new(game, spec, cli.stage.to_ascii_lowercase(), at, yaw_deg);
    let scene =
        match character::build_character_scene(&resolver, &install, &mut char_state, light_view) {
            Ok(scene) => scene,
            Err(why) => {
                eprintln!("kjk-studio character: {why}");
                return ExitCode::FAILURE;
            }
        };
    let ephemeral_folder = watch_dirs
        .first()
        .cloned()
        .unwrap_or_else(|| std::env::temp_dir().join("kjk-studio-character"));
    let project = match Project::new(
        "character-preview",
        "Character Preview",
        ephemeral_folder,
        game.key(),
        &char_state.stage,
        &char_state.stage,
        studio_core::git::empty(),
    ) {
        Ok(p) => p,
        Err(why) => {
            eprintln!("kjk-studio character: {why}");
            return ExitCode::FAILURE;
        }
    };
    let program = kjk_program().unwrap_or_else(|_| PathBuf::from("kjk"));
    let tools = has_tools(&program);
    let setup = state::EditSetup {
        project,
        game,
        resolver,
        install: Some(install),
        proving_ground: false,
        ja: None,
        placeables: Vec::new(),
        creatures: Vec::new(),
        models: Vec::new(),
        effects: Vec::new(),
        scripts: Vec::new(),
        catalog: None,
        notes: BTreeMap::new(),
        talk: None,
        items: Vec::new(),
        waypoints: Vec::new(),
        doors: Vec::new(),
        modules: Vec::new(),
        globals: Vec::new(),
        triggers: Vec::new(),
        sounds: Vec::new(),
        stores: Vec::new(),
        encounters: Vec::new(),
        rooms: Vec::new(),
        ja_skies: Vec::new(),
        light_data: light_data(),
        left_out: None,
        bakes: Vec::new(),
        program,
        tools,
        shown: studio_core::Shown::default(),
    };
    let mut state = state::EditorState::new_character(setup, cli.viewer, light_view);
    if let Some(path) = &cli.shot {
        state.pictures_asked.push(picture::Asked {
            request: console::PictureRequest {
                path: path.clone(),
                of: None,
                size: None,
                settle: console::Settle::View,
            },
            bare: true,
            quit: true,
            ticket: picture::Ticket::default(),
        });
    }
    let camera = cli
        .camera
        .as_ref()
        .map(|numbers| console::CameraPose {
            position: [numbers[0], numbers[1], numbers[2]],
            yaw: numbers[3],
            pitch: numbers[4],
            fov: None,
        })
        .or_else(|| {
            character::camera_preset_pose("front", char_state.at, char_state.yaw_deg)
                .map(|(pose, _, _, _, _)| pose)
        });
    let commands = match console::parse_with_edits(cli.cmds.as_deref().unwrap_or("")) {
        Ok(c) => c,
        Err(err) => {
            eprintln!("--cmds: {err}");
            return ExitCode::from(2);
        }
    };
    let script = cli.cmds.clone().unwrap_or_else(String::new);
    let size = cli.size.unwrap_or(kjk_game::scene::HEADLESS_SIZE);
    let headless = cli.headless;
    let viewer = cli.viewer;
    let watch_enabled = cli.watch || !watch_dirs.is_empty();
    let watcher = watch::AssetWatcher::start(watch_dirs, watch_enabled);
    run_game(runtime::RunOptions {
        commands,
        script,
        headless,
        size,
        games: Box::new(|| serde_json::Value::Null),
        scene: runtime::Scene::Loaded(Box::new(scene)),
        plugins: Some(Box::new(move |app| {
            ui::install(app, state, ai, headless);
            // Apply requested lighting mode (note: interactive GUI keeps HDR camera when egui panels are shown).
            if headless || viewer {
                app.insert_resource(lighting_mode);
            }
            app.insert_resource(char_state);
            app.insert_resource(watcher);
            if let Some(pose) = camera {
                app.add_systems(
                    bevy::app::Startup,
                    move |mut request: bevy::prelude::ResMut<console::CameraRequest>| {
                        request.0 = Some(pose);
                    },
                );
            }
        })),
        asks_before_closing: false,
        sound: true,
        tool_window: Some("kjk Studio — Character Preview"),
        profile: None,
        active_profiles: Vec::new(),
        bake: None,
        combat_modes: sim::CombatModeRegistry::new(),
    })
}

fn run_import(source: Option<&str>, out: Option<&Path>, id: Option<&str>) -> ExitCode {
    let Some(source) = source else {
        eprintln!("kjk-studio import: specify the legacy project or override folder to import");
        return ExitCode::from(2);
    };
    match new_mod::import(Path::new(source), out, id) {
        Ok(report) => {
            println!(
                "Imported mod \"{}\" into {} (redistributable = {}).",
                report.mod_id,
                report.dest_folder.display(),
                report.redistributable
            );
            for warning in &report.warnings {
                eprintln!("warning: {warning}");
            }
            if !report.removable_old_files.is_empty() {
                println!(
                    "Old files you can delete after verifying the imported mod ({}):",
                    report.removable_old_files.len()
                );
                for file in &report.removable_old_files {
                    println!("  {}", file.display());
                }
            }
            ExitCode::SUCCESS
        }
        Err(why) => {
            eprintln!("kjk-studio import: {why}");
            ExitCode::FAILURE
        }
    }
}

fn run_game(options: runtime::RunOptions) -> ExitCode {
    let exit = runtime::run(options);
    child::stop_all();
    match exit {
        bevy::app::AppExit::Success => ExitCode::SUCCESS,
        bevy::app::AppExit::Error(code) => ExitCode::from(code.get()),
    }
}

/// Locates the sibling `kjk` binary used for test play, bakes, audits, script
/// trials, and `kjk mod pack`.
pub(crate) fn kjk_program() -> Result<PathBuf, String> {
    let me = std::env::current_exe().map_err(|error| error.to_string())?;
    let name = format!("kjk{}", std::env::consts::EXE_SUFFIX);
    let beside = me.with_file_name(&name);
    if beside.is_file() {
        return Ok(beside);
    }
    let in_app = me
        .ancestors()
        .nth(4)
        .map(|folder| folder.join("kjk.app/Contents/MacOS").join(&name))
        .filter(|program| program.is_file());
    Ok(in_app.unwrap_or(beside))
}

/// Resolves a `--project` argument: if it looks like a path (contains a path
/// separator or already exists as a folder), use it directly (decision D13);
/// otherwise place it in the default `studio/projects/<id>/` folder.
pub(crate) fn resolve_project_folder(name_or_path: &str) -> Result<(String, PathBuf), String> {
    let candidate = PathBuf::from(name_or_path);
    if name_or_path.contains('/') || name_or_path.contains('\\') || candidate.is_dir() {
        let stem = candidate
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("studio-mod");
        let id = sanitize_id(stem);
        return Ok((id, candidate));
    }
    let id = sanitize_id(name_or_path);
    let folder = studio_core::folder_of(&id, |var| std::env::var(var).ok())?;
    Ok((id, folder))
}

fn sanitize_id(raw: &str) -> String {
    let mut out = String::new();
    for ch in raw.chars() {
        let lower = ch.to_ascii_lowercase();
        if lower.is_ascii_alphanumeric() || lower == '-' || lower == '_' {
            out.push(lower);
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    let trimmed = out.trim_matches(['-', '_']);
    if trimmed.is_empty() {
        "studio-mod".to_string()
    } else {
        trimmed.chars().take(64).collect()
    }
}

fn project_exists(folder: &Path) -> bool {
    folder
        .join(studio_core::project::MOD_MANIFEST_FILE)
        .is_file()
}

/// The first area of `module` in the game itself, and the objects in it.
fn install_area(
    discovery: &vfs::Discovery,
    game: Game,
    module: &str,
) -> Result<(String, fmt_odyssey::gff::Gff), String> {
    let install = discovery
        .get(game)
        .ok_or_else(|| format!("{} is not installed", game.key()))?;
    let index = vfs::DirIndex::of_install(install).map_err(|error| error.to_string())?;
    let resolver = Resolver::open(game, &index, Some(module), TextureQuality::High)
        .map_err(|error| format!("{module}: {error:?}"))?;
    let ir = ModuleIr::build(module, &ResolverSource(&resolver))
        .map_err(|refusal| format!("{module}: {refusal:?}"))?;
    let area = ir
        .areas
        .iter()
        .find(|area| area.resref == ir.entry_area)
        .or(ir.areas.first())
        .ok_or_else(|| format!("{module}: no area"))?;
    let bytes = resolver
        .read(&area.resref, ResType::GIT)
        .ok_or_else(|| format!("{module}: no {}.git", area.resref))?;
    let git = fmt_odyssey::gff::Gff::parse(&bytes)
        .map_err(|error| format!("{}.git: {error}", area.resref))?;
    Ok((area.resref.clone(), git))
}

fn make(
    discovery: &vfs::Discovery,
    id: &str,
    folder: &Path,
    game: Game,
    module: &str,
) -> Result<Project, String> {
    let (area, git) = install_area(discovery, game, module)?;
    let project = Project::new(id, id, folder.to_path_buf(), game.key(), module, &area, git)?;
    new_mod::save(&project)?;
    Ok(project)
}

/// Saves a project that must be on the disk before Studio goes on. A file that
/// the save left alone is an error.
fn save_whole(project: &Project) -> Result<(), String> {
    studio_core::keep::all_saved(&project.save()?)
}

fn make_map(
    id: &str,
    folder: &Path,
    game: Game,
    module: &str,
    (base, title): (&str, &str),
    into: Option<Project>,
) -> Result<Project, String> {
    let discovery = kjk_game::discover();
    let install = discovery
        .get(game)
        .ok_or_else(|| format!("{} is not installed", game.key()))?;
    let index = vfs::DirIndex::of_install(install).map_err(|error| error.to_string())?;
    let base_res = Resolver::base(game, &index, TextureQuality::High)
        .map_err(|error| format!("{base}: {error:?}"))?;
    if base_res.all_modules().iter().any(|name| name == module) {
        return Err(format!("the install already has a module named {module}"));
    }
    let resolver = base_res
        .with_module(&index, base)
        .map_err(|error| format!("{base}: {error:?}"))?;
    let ir = ModuleIr::build(base, &ResolverSource(&resolver))
        .map_err(|refusal| format!("{base}: {refusal:?}"))?;
    let area = ir
        .areas
        .iter()
        .find(|area| area.resref == ir.entry_area)
        .or(ir.areas.first())
        .ok_or_else(|| format!("{base}: no area"))?;
    let gff = |restype| {
        let bytes = resolver
            .read(&area.resref, restype)
            .ok_or_else(|| format!("{base}: no {}.{restype}", area.resref))?;
        fmt_odyssey::gff::Gff::parse(&bytes)
            .map_err(|error| format!("{}.{restype}: {error}", area.resref))
    };
    let (are, git) = (gff(ResType::ARE)?, gff(ResType::GIT)?);
    let map = level_data::map::MapFile {
        module: module.to_ascii_lowercase(),
        title: title.to_string(),
        base: base.to_ascii_lowercase(),
        entry: [0.0; 3],
        entry_facing: 0.0,
        rooms: Vec::new(),
        module_scripts: BTreeMap::new(),
        ja_sky: None,
    };
    if let Some(mut project) = into {
        project.add_map(map, git, Some(are))?;
        save_whole(&project)?;
        return Ok(project);
    }
    let folder = folder.to_path_buf();
    let project = Project::new_map(id, id, folder, game.key(), map, git, Some(are))?;
    new_mod::save(&project)?;
    Ok(project)
}

fn light_data() -> Option<PathBuf> {
    if let Some(folder) = std::env::var_os("KJK_LIGHT_DATA").filter(|folder| !folder.is_empty()) {
        return Some(PathBuf::from(folder));
    }
    let me = std::env::current_exe().ok()?;
    me.ancestors()
        .map(|folder| folder.join("data").join("lights"))
        .find(|folder| folder.join("fittings.toml").is_file())
}

pub(crate) fn checkout_of(program: &Path) -> Option<PathBuf> {
    program
        .ancestors()
        .find(|folder| folder.join("Cargo.toml").is_file() && folder.join("data").is_dir())
        .map(Path::to_path_buf)
}

pub(crate) fn light_kinds_of(program: &Path) -> Option<PathBuf> {
    match checkout_of(program) {
        Some(root) => Some(root.join("target").join("light-kinds")),
        None => store::kjk_folder(|var| std::env::var(var).ok())
            .map(|folder| folder.join("light-kinds")),
    }
}

pub(crate) fn bakes_of(light_kinds: &Path, area: &str) -> Vec<PathBuf> {
    let games = light_kinds.join("game");
    let mut found: Vec<(std::time::SystemTime, PathBuf)> = Vec::new();
    for folder in std::fs::read_dir(games).into_iter().flatten().flatten() {
        for label in std::fs::read_dir(folder.path().join("bake"))
            .into_iter()
            .flatten()
            .flatten()
        {
            let bake = label.path().join(area).join("b");
            if bake.is_dir() {
                let when = std::fs::metadata(&bake)
                    .and_then(|meta| meta.modified())
                    .unwrap_or(std::time::SystemTime::UNIX_EPOCH);
                found.push((when, bake));
            }
        }
    }
    found.sort_by_key(|(when, _)| std::cmp::Reverse(*when));
    found.into_iter().map(|(_, bake)| bake).collect()
}

fn room_library(resolver: &Resolver) -> Vec<state::LibraryRoom> {
    let mut layouts = resolver.names(ResType::LYT);
    layouts.sort();
    layouts.dedup();
    let mut rooms: Vec<state::LibraryRoom> = Vec::new();
    for area in layouts {
        let Some(layout) = resolver
            .read(&area, ResType::LYT)
            .and_then(|bytes| fmt_odyssey::lyt::Layout::parse(&bytes).ok())
        else {
            continue;
        };
        for placed in layout.rooms {
            if fmt_odyssey::is_blank(placed.model.as_bytes())
                || rooms.iter().any(|room| room.model == placed.model)
                || resolver.find(&placed.model, ResType::MDL).is_none()
            {
                continue;
            }
            rooms.push(state::LibraryRoom {
                model: placed.model,
                from: placed.position,
                area: area.clone(),
                ja: None,
                ja_from: None,
            });
        }
    }
    rooms.sort_by(|a, b| a.model.cmp(&b.model));
    rooms
}

/// Discovers Jedi Academy cut rooms from the open project and sibling projects.
fn ja_cut_library(project_folder: &Path) -> Vec<state::LibraryRoom> {
    let mut rooms = Vec::new();
    let mut folders = vec![(project_folder.to_path_buf(), None)];
    if let Some(projects) = studio_core::projects_folder(|var| std::env::var(var).ok()) {
        for entry in std::fs::read_dir(projects).into_iter().flatten().flatten() {
            let p = entry.path();
            if p != project_folder && p.is_dir() {
                folders.push((p.clone(), Some(p)));
            }
        }
    }
    for (folder, ja_from) in folders {
        for (_, cut) in studio_core::project::cut_files(&folder) {
            let Ok(cut) = cut else {
                continue;
            };
            for room_name in &cut.rooms {
                let model = map_build::ja::room_resref(&cut.level, room_name);
                if rooms.iter().any(|r: &state::LibraryRoom| r.model == model) {
                    continue;
                }
                rooms.push(state::LibraryRoom {
                    model,
                    from: [0.0; 3],
                    area: cut.level.clone(),
                    ja: Some(state::JaCutRef {
                        level: cut.level.clone(),
                        room: room_name.clone(),
                    }),
                    ja_from: ja_from.clone(),
                });
            }
        }
    }
    rooms
}

/// Builds the temporary profile for `project`, loads it via
/// `kjk_game::profile::load_profile`, and opens the install through
/// `kjk_game::installs::open_with_profile_in_store_with_ja` so lower mods'
/// `LevelData` and caches are shared cleanly with the engine (section 5.6).
pub(crate) fn open_project_install(
    discovery: &vfs::Discovery,
    game: Game,
    project: &Project,
) -> Result<Arc<Install>, String> {
    open_profile(discovery, game, &test_play::write_work_profile(project)?)
}

fn open_profile(
    discovery: &vfs::Discovery,
    game: Game,
    profile: &Path,
) -> Result<Arc<Install>, String> {
    let loaded = kjk_game::profile::LoadedProfile::from_file(profile)?;
    let cache =
        store::Store::open().ok_or_else(|| "cannot open kjk store: set KJK_HOME".to_string())?;
    kjk_game::installs::open_with_profile_in_store_with_ja(
        discovery,
        game,
        &loaded,
        None,
        &cache,
        discovery.get(Game::JediAcademy),
    )
}

/// Builds an install-free synthetic proving-ground `EditSetup` when opening
/// `course` without a game install (used by `studio.yml`'s headless short demo
/// on Windows & Linux CI runners).
fn setup_proving_ground(
    game: Game,
    module: &str,
    id: &str,
    folder: PathBuf,
) -> Result<state::EditSetup, String> {
    let project = if project_exists(&folder) {
        let mut found = Project::open_with(&folder, Some(module), &Course)?;
        if found.game != game.key() {
            return Err(format!(
                "project {id} edits {}, not {}",
                found.game,
                game.key()
            ));
        }
        if !found.level_list().iter().any(|(lvl, _)| lvl == module) {
            found.switch_to(module, || {
                Ok((module.to_string(), studio_core::git::empty()))
            })?;
            save_whole(&found)?;
        }
        found
    } else {
        let proj = Project::new(
            id,
            id,
            folder,
            game.key(),
            module,
            module,
            studio_core::git::empty(),
        )?;
        new_mod::save(&proj)?;
        proj
    };
    let program = kjk_program()?;
    let tools = has_tools(&program);
    Ok(state::EditSetup {
        shown: shown_of(&project),
        project,
        game,
        resolver: Resolver {
            game,
            layers: Vec::new(),
            streams: Vec::new(),
            problems: Vec::new(),
            talk: vfs::resolver::TalkTable::default(),
            lent: None,
            rows: std::sync::Arc::default(),
            overlay_dirs: Vec::new(),
            mod_layers: Vec::new(),
            install_modules: std::sync::Arc::from([]),
            power_shapes: std::sync::Arc::from([]),
            saber_styles: std::sync::Arc::from([]),
            mod_names: Default::default(),
            provider: None,
            mounted_providers: Vec::new(),
        },
        install: None,
        proving_ground: true,
        ja: None,
        placeables: Vec::new(),
        creatures: Vec::new(),
        models: Vec::new(),
        effects: Vec::new(),
        scripts: Vec::new(),
        catalog: None,
        notes: BTreeMap::new(),
        talk: None,
        items: Vec::new(),
        waypoints: Vec::new(),
        doors: Vec::new(),
        modules: vec![module.to_string()],
        globals: Vec::new(),
        triggers: Vec::new(),
        sounds: Vec::new(),
        stores: Vec::new(),
        encounters: Vec::new(),
        rooms: Vec::new(),
        ja_skies: Vec::new(),
        light_data: light_data(),
        left_out: None,
        bakes: Vec::new(),
        program,
        tools,
    })
}

/// Opens or creates the project and gathers everything `EditorState::new` needs.
pub(crate) fn setup(
    game: &str,
    module: &str,
    project: Option<&str>,
    new_map: Option<(&str, &str)>,
) -> Result<state::EditSetup, String> {
    let game = Game::from_key(game)
        .filter(|game| matches!(game, Game::Kotor1 | Game::Kotor2))
        .ok_or("kjk Studio edits k1 or tsl")?;
    let module = module.to_ascii_lowercase();
    let name = project.unwrap_or(&module);
    let (id, folder) = resolve_project_folder(name)?;

    let discovery = kjk_game::discover();
    // Built-in proving-ground stage (no game install required; also works
    // when an install is present since KOTOR has no `course` module).
    if module == "course" && new_map.is_none() {
        return setup_proving_ground(game, &module, &id, folder);
    }

    let stock = GameLevels::new(&discovery, game);
    if project_exists(&folder) {
        // A mod without a level of its own opens on any level without a change
        // to its files.
        let any_level = new_map.is_none() && !studio_core::Look::of(&folder)?.has_level();
        let wanted = any_level.then_some(module.as_str());
        let mut found = Project::open_with(&folder, wanted, &stock)?;
        if found.game != game.key() {
            return Err(format!(
                "project {name} edits {}, not {}",
                found.game,
                game.key()
            ));
        }
        if !found.level_list().iter().any(|(level, _)| *level == module) {
            if let Some(new_map) = new_map {
                make_map(&id, &folder, game, &module, new_map, Some(found))?;
                eprintln!("added the new map {module} to project {name}");
            } else {
                found.switch_to(&module, || install_area(&discovery, game, &module))?;
                save_whole(&found)?;
                eprintln!("added the level {module} to project {name}");
            }
        }
    } else if let Some(new_map) = new_map {
        make_map(&id, &folder, game, &module, new_map, None)?;
        eprintln!("made the new map {module} in {}", folder.display());
    } else {
        make(&discovery, &id, &folder, game, &module)?;
        eprintln!("made project {name} in {}", folder.display());
    }

    let project = Project::open_with(&folder, Some(&module), &stock)?;
    gather(&discovery, game, project)
}

/// Opens the mod in `folder`, whoever made it, on the level that it was last
/// open on, or else on the level that its files change. It writes nothing into
/// the folder.
pub(crate) fn setup_folder(folder: &Path) -> Result<state::EditSetup, String> {
    let look = studio_core::Look::of(folder)?;
    if let Some(why) = look.nothing() {
        return Err(why);
    }
    let game = Game::from_key(&look.game)
        .filter(|game| matches!(game, Game::Kotor1 | Game::Kotor2))
        .ok_or("kjk Studio only opens mods for KOTOR and KOTOR II.")?;
    if look.module.as_deref() == Some("course") {
        return setup_proving_ground(game, "course", &look.id, folder.to_path_buf());
    }
    let discovery = kjk_game::discover();
    let project = Project::open_with(folder, None, &GameLevels::new(&discovery, game))?;
    gather(&discovery, game, project)
}

/// What Studio can show of the mod of `project`.
fn shown_of(project: &Project) -> studio_core::Shown {
    studio_core::Look::of(&project.folder)
        .map_or_else(|_| studio_core::Shown::default(), |look| look.shown)
}

/// Opens the game without what keeps `project` closed, for the reason `why`.
/// The files of the project can have a mistake. A mod that the project needs,
/// or the profile that the player chose for test play, can be missing or
/// damaged.
fn open_without(
    discovery: &vfs::Discovery,
    game: Game,
    project: &Project,
    why: String,
) -> Result<(Arc<Install>, state::LeftOut), String> {
    let mut alone = project.clone();
    alone.test_play = studio_core::TestPlayMode::CleanInstall;
    alone.requires_mods.clear();
    let lower = |project: &Project| test_play::write_lower_profile(project);
    let work = |project: &Project| test_play::write_work_profile(project);
    type Write<'a> = &'a dyn Fn(&Project) -> Result<PathBuf, String>;
    let tries: [(Write, &Project, bool, bool); 3] = [
        (&lower, project, true, false),
        (&work, &alone, false, true),
        (&lower, &alone, true, true),
    ];
    for (write, of, files, mods) in tries {
        let opened = write(of).and_then(|profile| open_profile(discovery, game, &profile));
        if let Ok(install) = opened {
            return Ok((install, state::LeftOut { why, files, mods }));
        }
    }
    Err(why)
}

/// Everything that `EditorState::new` needs of the game for `project`.
fn gather(
    discovery: &vfs::Discovery,
    game: Game,
    mut project: Project,
) -> Result<state::EditSetup, String> {
    // Open the install through the project's profile (no globals, section 5.6).
    // A mistake in a file, or a mod or a profile that is missing, must not keep
    // the project closed. Studio then opens the game without it.
    let (install, left_out) = match open_project_install(discovery, game, &project) {
        Ok(install) => (install, None),
        Err(why) => open_without(discovery, game, &project, why)
            .map(|(install, left_out)| (install, Some(left_out)))?,
    };

    // Populate read-only lower-mod entries from layers below the project
    // (finding 50, decision D19) by reading merged LevelData from lower layers
    // when the profile has required mods or a base profile.
    load_lower_mod_layers(discovery, game, &mut project);

    let resolver = install.resolver(Some(&project.module))?;
    let sorted = |restype| {
        let mut names = resolver.names(restype);
        names.sort();
        names.dedup();
        names
    };
    let placeables = sorted(ResType::UTP);
    let creatures = sorted(ResType::UTC);
    let scripts = sorted(ResType::NCS);
    let catalog = script_view::catalog(&resolver);
    let talk = resolver.talk.get();
    let mut notes = resolver
        .read("nwscript", ResType::NSS)
        .map(|bytes| bytes.into_iter().map(char::from).collect::<String>())
        .map_or_else(BTreeMap::new, |text| script_ncs::catalog::notes(&text));
    notes.extend(script_ncs::catalog::notes(script_ncs::kjk::SOURCE));
    let items = sorted(ResType::UTI);
    let waypoints = sorted(ResType::UTW);
    let doors = sorted(ResType::UTD);
    let globals = resolver.two_da("globalcat").map_or_else(Vec::new, |table| {
        let mut globals: Vec<(String, String)> = (0..table.row_labels.len())
            .filter_map(|row| {
                let name = table.text(row, "name")?;
                let kind = table.text(row, "type")?.to_ascii_lowercase();
                (!name.is_empty() && name != "****").then_some((name, kind))
            })
            .collect();
        globals.sort();
        globals
    });
    let mut modules = install
        .base()
        .map_or_else(|_| Vec::new(), |base| base.all_modules());
    modules
        .iter_mut()
        .for_each(|name| *name = name.to_ascii_lowercase());
    modules.extend(project.level_list().into_iter().map(|(m, _)| m));
    modules.sort();
    modules.dedup();

    let triggers = sorted(ResType::UTT);
    let sounds = sorted(ResType::UTS);
    let stores = sorted(ResType::UTM);
    let encounters = sorted(ResType::UTE);
    let mut rooms = room_library(&resolver);
    rooms.extend(ja_cut_library(&project.folder));
    let light_data = light_data();
    let program = kjk_program()?;
    let tools = has_tools(&program);
    let bakes =
        light_kinds_of(&program).map_or_else(Vec::new, |folder| bakes_of(&folder, &project.area));

    let ja = kjk_game::viewer_ja::stack(discovery).ok();
    let (models, effects, ja_skies) = match &ja {
        Some(stack) => {
            let files = kjk_game::viewer_ja::Files::base(stack);
            let mut models: Vec<String> = files
                .names()
                .filter(|n| n.starts_with("models/map_objects/") && n.ends_with(".md3"))
                .map(str::to_string)
                .collect();
            models.sort();
            let mut effects: Vec<String> = files
                .names()
                .filter(|n| n.starts_with("effects/") && n.ends_with(".efx"))
                .map(str::to_string)
                .collect();
            effects.sort();
            let skies = map_build::ja::sky_boxes(&files);
            (models, effects, skies)
        }
        None => (Vec::new(), Vec::new(), Vec::new()),
    };

    Ok(state::EditSetup {
        shown: shown_of(&project),
        project,
        game,
        resolver,
        install: Some(install),
        proving_ground: false,
        ja,
        placeables,
        creatures,
        models,
        effects,
        scripts,
        catalog,
        notes,
        talk,
        items,
        waypoints,
        doors,
        modules,
        globals,
        triggers,
        sounds,
        stores,
        encounters,
        rooms,
        ja_skies,
        light_data,
        left_out,
        bakes,
        program,
        tools,
    })
}

/// Loads read-only area entries and light kinds from lower mods in the
/// project's profile (decision D19, finding 50).
fn load_lower_mod_layers(discovery: &vfs::Discovery, game: Game, project: &mut Project) {
    let has_lower_mods = !project.requires_mods.is_empty()
        || matches!(project.test_play, studio_core::TestPlayMode::BaseProfile(_));
    if !has_lower_mods {
        project.lower_area = None;
        project.lower_kinds.clear();
        return;
    }
    if let Ok(lower) = test_play::write_lower_profile(project)
        && let Ok(inst) = open_profile(discovery, game, &lower)
    {
        let ld = inst.level_data();
        project.lower_area = ld.area(&project.module).cloned();
        project.lower_kinds = ld.kinds.clone();
    }
}

/// Checks whether the sibling `kjk` binary supports `detail-bake` / `editor_tools`,
/// hiding the console window on Windows (finding 43).
fn has_tools(program: &Path) -> bool {
    let mut cmd = std::process::Command::new(program);
    cmd.arg("--help");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd.output()
        .is_ok_and(|output| String::from_utf8_lossy(&output.stdout).contains("detail-bake"))
}

/// Atomically writes `bytes` to `path` via a temporary `.new` sibling file
/// (finding 75).
pub(crate) fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)
            .map_err(|err| format!("creating {}: {err}", parent.display()))?;
    }
    let tmp = path.with_extension(format!(
        "{}.new",
        path.extension().and_then(|e| e.to_str()).unwrap_or("tmp")
    ));
    std::fs::write(&tmp, bytes).map_err(|err| format!("writing {}: {err}", tmp.display()))?;
    std::fs::rename(&tmp, path).map_err(|err| {
        let _ = std::fs::remove_file(&tmp);
        format!("renaming {} to {}: {err}", tmp.display(), path.display())
    })
}
