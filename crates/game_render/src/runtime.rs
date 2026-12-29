//! The running game: a window, or a headless run that renders into an image.
//! Either way a run gets its own folder under `kjk-artifacts/runs/` with a
//! log, a manifest and whatever its commands produce. A player's build (no
//! `probes`) keeps its runs in the user's own folder instead, the last
//! [`KEPT_RUNS`] of them: the logs a bug report wants, and nothing written
//! where the program was started from.

use std::path::PathBuf;
use std::time::Duration;

use crate::spawn::ScenePlugin;
use bevy::app::ScheduleRunnerPlugin;
use bevy::log::{BoxedLayer, LogPlugin, tracing_subscriber};
use bevy::prelude::*;
use bevy::render::renderer::RenderAdapterInfo;
use bevy::window::{ExitCondition, WindowMode};
use bevy::winit::WinitPlugin;
use console::{CaptureTarget, Command, DumpFacts, RunFolder};
use kjk_game::display::game_window;
use kjk_game::render_options::parse_vulkan_extra_exts;
use kjk_game::run_files::create_run_folder;
use kjk_game::scene::{FrameSize, Headless, set_primary_scene_world};
use kjk_game::screens::{add_elapsed, add_games, back_saves_up};
use kjk_game::viewer::LoadedScene;

/// Installs the program's rendering systems in crates of their own
/// (`systems::SystemCrate`), after the rendering hub's own entry (`HUB`). A
/// program calls it once, before it loads its first area. A test or a tool
/// that has no systems passes none.
///
/// Panics, naming the system, when the systems clash with the game or with
/// each other, or when a second call gives other systems
/// (`systems::install`).
pub fn install(systems: &'static [kjk_game::systems::SystemCrate]) {
    let all: Vec<&'static kjk_game::systems::SystemCrate> =
        std::iter::once(&HUB).chain(systems).collect();
    kjk_game::systems::install(&all);
}

/// What the rendering hub gives the game as a rendering system does: its
/// shaders, its area builders (the rain's map, its runoff, the fitted
/// lights and the fog's beam maps), the vertex attributes of its meshes
/// and its probe groups. The hub adds its plugins itself (`run`) and loads
/// each shader where its plugin is built, so its plugin here adds nothing.
pub static HUB: kjk_game::systems::SystemCrate = kjk_game::systems::SystemCrate {
    name: "the rendering hub",
    plugin: |_| {},
    shaders: &crate::shaders::SHADERS,
    area_builders: &[
        crate::rain::AREA_BUILDER,
        crate::rain_runoff::AREA_BUILDER,
        crate::fitted_lights::AREA_BUILDER,
        crate::fog_beams::AREA_BUILDER,
        crate::water_falls::AREA_BUILDER,
    ],
    vertex_attributes: &crate::warmup::ATTRIBUTES,
    probes: crate::shaders::PROBES,
};

pub struct RunOptions {
    pub commands: Vec<Command>,
    pub script: String,
    pub headless: bool,
    /// The headless frame size.
    pub size: (u32, u32),
    /// Facts about the machine for the manifest (games, fingerprints):
    /// gathered on a thread while the app runs (indexing every install
    /// took half a second and more before the app could start), and added
    /// to the manifest when the run ends.
    pub games: Box<dyn FnOnce() -> serde_json::Value + Send>,
    pub scene: Scene,
    /// What a program built on the game adds to its app (the level editor's
    /// plugins, `crates/level_editor`), after the game's own.
    pub plugins: Option<AddPlugins>,
    /// The program decides what a request to close the window does (the
    /// level editor asks first about changes not saved); without it the
    /// window closes.
    pub asks_before_closing: bool,
    /// The run opens a mixer even when its scene has no thunder to play.
    /// The level editor plays a level's music, its ambient sound and its
    /// sound objects through it, for its user to hear them.
    pub sound: bool,
    /// The title of a window opened by a tool, such as kjk Studio, which
    /// sets it from milestone M4 of its port. No command of `kjk` sets it.
    /// Such a window is never a player's run (`crash::PlayerRun`). It opens
    /// as a normal window,
    /// maximized, with a title bar and a close button, whatever display
    /// mode the game is set to. Without a title the run opens as the game
    /// does, in the player's display mode.
    pub tool_window: Option<&'static str>,
    /// Active `--profile` (path and loaded state) for main-menu and `--load` sessions.
    pub profile: Option<(PathBuf, std::sync::Arc<kjk_game::profile::LoadedProfile>)>,
    /// The mod manager's active profiles, one per game, that the run plays
    /// when `profile` is `None` (`kjk_game::profile::active_profiles`).
    pub active_profiles: Vec<(PathBuf, std::sync::Arc<kjk_game::profile::LoadedProfile>)>,
    /// Active `--bake <folder>` override for main-menu and `--load` sessions.
    pub bake: Option<PathBuf>,
    /// Built-in native combat modes compiled into this build.
    pub combat_modes: sim::CombatModeRegistry,
}

/// Adds a program's own plugins to the game's app (`RunOptions::plugins`).
pub type AddPlugins = Box<dyn FnOnce(&mut App) + Send>;

/// What the run shows.
pub enum Scene {
    Empty,
    Loaded(Box<LoadedScene>),
    /// The sim's placeholder world, stepped live (`kjk sim view`).
    #[cfg_attr(not(feature = "probes"), allow(dead_code))]
    Sim(Box<kjk_game::sim_host::SimSetup>),
    /// A player on a stage, loading behind the window's loading screen
    /// (`kjk play`, `host`, `join`: `session_flow::launch`).
    Launch(kjk_game::session_flow::Launch),
    /// The first-run setup (`setup`): the games found or chosen, then
    /// imported; `start`: the import at once.
    Setup {
        start: bool,
    },
    /// A story of the UI catalogue on a virtual screen (`kjk gui
    /// catalogue`).
    Catalogue(Box<kjk_game::catalogue_view::Start>),
}

/// Keeps the Chrome trace writer alive until the app is dropped; dropping it
/// flushes `trace.json`.
#[derive(Resource)]
struct TraceGuard(#[allow(dead_code)] std::sync::Mutex<tracing_chrome::FlushGuard>);

#[derive(Resource)]
struct Manifest(serde_json::Value);

fn configure_vulkan_extra_exts(app: &mut App) {
    let Ok(raw) = std::env::var("KJK_VULKAN_EXTRA_EXTS") else {
        return;
    };
    let exts = parse_vulkan_extra_exts(&raw);
    if exts.is_empty() {
        return;
    }
    #[cfg(any(windows, target_os = "linux"))]
    {
        let leaked: Vec<&'static std::ffi::CStr> = exts
            .into_iter()
            .filter_map(|name| {
                std::ffi::CString::new(name)
                    .ok()
                    .map(|c| &*Box::leak(c.into_boxed_c_str()))
            })
            .collect();
        if leaked.is_empty() {
            return;
        }
        let mut raw_vulkan = app
            .world_mut()
            .get_resource_or_init::<bevy_render::renderer::raw_vulkan_init::RawVulkanInitSettings>(
        );
        // SAFETY: appends only supported Vulkan device extensions without disabling any features.
        unsafe {
            raw_vulkan.add_create_device_callback(move |args, adapter, _| {
                let caps = adapter.physical_device_capabilities();
                for &ext in &leaked {
                    if !caps.supports_extension(ext) {
                        bevy::log::warn!(
                            extension = ?ext,
                            "skipping unsupported extra Vulkan device extension"
                        );
                        continue;
                    }
                    if !args.extensions.contains(&ext) {
                        args.extensions.push(ext);
                        bevy::log::info!(
                            extension = ?ext,
                            "enabling extra Vulkan device extension"
                        );
                    }
                }
            });
        }
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = app;
        bevy::log::info!(
            ?exts,
            "KJK_VULKAN_EXTRA_EXTS ignored on builds without raw Vulkan init"
        );
    }
}

pub fn run(options: RunOptions) -> AppExit {
    let folder = match create_run_folder() {
        Ok(folder) => folder,
        Err(error) => {
            eprintln!("cannot create the run folder: {error}");
            return AppExit::error();
        }
    };
    eprintln!("run folder: {}", folder.display());
    kjk_game::crash::install_hook(folder.clone(), kjk_game::crash::facts());
    let player = kjk_game::crash::PlayerRun::of(
        options.headless,
        &options.script,
        options.tool_window.is_some(),
    );
    let mut backup = None;
    if player.0 {
        kjk_game::crash::mark(&folder, kjk_game::crash::PLAYER);
        backup = back_saves_up().err().map(kjk_game::crash::BackupFailed);
    }

    let games = std::thread::spawn(options.games);
    // While the game runs, the mod manager knows that kjk is running, so a
    // change to the mods says that it applies on the next start. A tool
    // window, such as kjk Studio, does not count as the game.
    let _running = options
        .tool_window
        .is_none()
        .then(kjk_game::profile::hold_running)
        .flatten();
    let started = std::time::Instant::now();
    let started_at = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_secs());
    let mut app = App::new();
    if let Some(backup) = backup {
        app.insert_resource(backup);
    }
    let combat_modes = options.combat_modes.clone();
    // Read before the plugins are added: the rain's material plugins are
    // added only when the profile has a look file with rain.
    let profiles: Vec<&kjk_game::profile::LoadedProfile> = match &options.profile {
        Some((_, loaded)) => vec![&**loaded],
        None => (options.active_profiles.iter())
            .map(|(_, loaded)| &**loaded)
            .collect(),
    };
    let rain = crate::atmosphere::rain_materials_wanted(
        &profiles,
        match &options.scene {
            Scene::Loaded(scene) => Some(&**scene),
            _ => None,
        },
        options.tool_window.is_some(),
    );
    app.insert_resource(crate::atmosphere::RainInProfile(rain));
    let mods =
        kjk_game::profile::run_mods(options.profile.as_ref().map(|(path, _)| path.as_path()));
    app.insert_resource(RunFolder(folder.clone()))
        .insert_resource(kjk_game::session_flow::RunContext {
            profile: options.profile,
            active: options.active_profiles,
            bake: options.bake,
            combat_modes: options.combat_modes,
        })
        .insert_resource(player)
        .insert_resource(Manifest(serde_json::json!({
            "run": folder.file_name().map(|name| name.to_string_lossy().into_owned()),
            "git": kjk_game::build_stamp().git_sha,
            "profile": if cfg!(debug_assertions) { "debug" } else { "release" },
            "headless": options.headless,
            "script": options.script,
            "started": started_at,
            "mods": mods,
            "games": serde_json::Value::Null,
            "perf": perf_enabled(),
        })))
        .insert_resource(Headless(options.headless))
        .insert_resource(FrameSize(options.size.0, options.size.1));
    // The game's screens: the main menu in an empty window, over the play
    // in a game.
    let screens = match &options.scene {
        Scene::Empty => Some(Some("main_menu")),
        Scene::Launch(_) => Some(None),
        _ => None,
    };
    let menu = matches!(options.scene, Scene::Empty);
    let setup = match &options.scene {
        Scene::Setup { start } => Some(kjk_game::setup::SetupPlugin { start: *start }),
        _ => None,
    };
    let catalogue = match &options.scene {
        Scene::Catalogue(start) => Some(kjk_game::catalogue_view::CataloguePlugin::<
            crate::render_hub::Hub,
        > {
            start: (**start).clone(),
            hub: std::marker::PhantomData,
        }),
        _ => None,
    };
    // A viewer whose scene has thunder to play hears it, and so does a run
    // that asks for sound.
    let thunder = options.sound
        || matches!(&options.scene, Scene::Loaded(scene)
        if scene.weather.lightning.as_ref().is_some_and(|lightning| !lightning.thunder.is_empty()));
    let mut launch = None;
    let sim = match options.scene {
        Scene::Empty | Scene::Setup { .. } | Scene::Catalogue(_) => None,
        Scene::Launch(launching) => {
            launch = Some(launching);
            None
        }
        Scene::Loaded(scene) => {
            set_primary_scene_world(app.world_mut(), scene);
            None
        }
        Scene::Sim(setup) => Some(setup),
    };

    let log = LogPlugin {
        custom_layer: run_layers,
        filter: log_filter(),
        ..default()
    };
    // `KJK_RAYS=off` makes the render device without ray queries, as on a
    // card that has none (`ray_structures`). `KJK_VIDEO_MEMORY_REFUSE_PERCENT`
    // makes wgpu refuse allocations as a full card does (`video_memory`).
    let mut wgpu_settings = bevy::render::settings::WgpuSettings::default();
    if kjk_game::render_options::asked() == Some(false) {
        wgpu_settings.disabled_features = Some(kjk_game::render_options::RAY_FEATURES);
    }
    wgpu_settings
        .instance_memory_budget_thresholds
        .for_resource_creation = kjk_game::video_memory::refuse_over();
    // wgpu's own choice is blocks of 128 to 256 MB on the graphics card. After a
    // change of area, one small texture that stays keeps a whole block, and
    // more than a gigabyte was held for nothing. Larger resources than a block
    // get memory of their own, which is freed with them.
    const MIB: u64 = 1024 * 1024;
    wgpu_settings.memory_hints = bevy::render::settings::MemoryHints::Manual {
        suballocated_device_memory_block_size: 32 * MIB..64 * MIB,
    };
    let render = bevy::render::RenderPlugin {
        render_creation: wgpu_settings.into(),
        ..default()
    };
    let mut laps = kjk_game::launch_times::Laps::new("app");
    // NVIDIA's runtime wants the project's id before the render device is
    // made (Bevy's DLSS panics without it).
    #[cfg(all(feature = "dlss", any(windows, target_os = "linux")))]
    app.insert_resource(kjk_game::temporal::dlss_project_id());
    configure_vulkan_extra_exts(&mut app);
    kjk_game::latency::configure_device(&mut app);
    // Balance Bevy's thread pools so `ComputeTaskPool` (culling, animations,
    // grass, physics) is never starved to 1 thread while `AsyncComputeTaskPool`
    // still has ample workers for parallel shader and Vulkan pipeline builds.
    let cores = std::thread::available_parallelism().map_or(8, std::num::NonZero::get);
    let compute_threads = (cores / 2).clamp(3, 8);
    let async_threads = (cores / 2).clamp(2, 6);
    let task_pools = bevy::app::TaskPoolPlugin {
        task_pool_options: bevy::app::TaskPoolOptions {
            compute: bevy::app::TaskPoolThreadAssignmentPolicy {
                min_threads: 2,
                max_threads: compute_threads,
                percent: 0.50,
                on_thread_spawn: None,
                on_thread_destroy: None,
            },
            async_compute: bevy::app::TaskPoolThreadAssignmentPolicy {
                min_threads: 2,
                max_threads: async_threads,
                percent: 0.30,
                on_thread_spawn: None,
                on_thread_destroy: None,
            },
            io: bevy::app::TaskPoolThreadAssignmentPolicy {
                min_threads: 1,
                max_threads: 4,
                percent: 0.20,
                on_thread_spawn: None,
                on_thread_destroy: None,
            },
            ..default()
        },
    };
    let base_plugins = DefaultPlugins
        .set(log)
        .set(render)
        .set(task_pools)
        // `kjk` renders forward-only; skipping Bevy's deferred lighting plugin
        // avoids loading and compiling unused deferred shaders/pipelines on
        // cold startup (especially impactful on low-power integrated GPUs).
        .set(bevy::pbr::PbrPlugin {
            add_default_deferred_lighting_plugin: false,
            ..default()
        });
    #[cfg(all(feature = "dlss", any(windows, target_os = "linux")))]
    let base_plugins = base_plugins.disable::<bevy::anti_alias::AntiAliasPlugin>();
    if options.headless {
        app.add_plugins(
            base_plugins
                .set(WindowPlugin {
                    primary_window: None,
                    exit_condition: ExitCondition::DontExit,
                    close_when_requested: false,
                    ..default()
                })
                .disable::<WinitPlugin>(),
        )
        .add_plugins(ScheduleRunnerPlugin::run_loop(
            if kjk_game::display::uncapped() {
                Duration::ZERO
            } else {
                Duration::from_secs_f64(1.0 / 60.0)
            },
        ));
    } else {
        let window = match options.tool_window {
            Some(title) => {
                let mut window = Window {
                    title: title.into(),
                    mode: WindowMode::Windowed,
                    ..game_window()
                };
                window.set_maximized(true);
                window
            }
            None => Window {
                mode: kjk_game::display::opening_mode(),
                ..game_window()
            },
        };
        app.add_plugins(base_plugins.set(WindowPlugin {
            primary_window: Some(window),
            close_when_requested: !options.asks_before_closing,
            ..default()
        }))
        .insert_resource(CaptureTarget::PrimaryWindow);
    }
    kjk_game::app_plugins::engine(
        &mut app,
        (!options.headless, &mut laps),
        ScenePlugin,
        crate::extract_gates::ExtractGatesPlugin,
    );
    kjk_game::app_plugins::extras(
        &mut app,
        kjk_game::app_plugins::Extras {
            thunder,
            setup,
            catalogue,
            sim: sim.map(|setup| *setup),
            // The menu's game in a window is the one friends join and are
            // joined from; a headless or scripted run never shows the
            // player in Steam.
            steam_menu: menu && !options.headless && options.script.is_empty(),
        },
    );
    // The menu and the loading screen fill the window's height; the sides
    // stay black.
    let black = menu || launch.is_some();
    if black {
        // The play waits, dormant, for a session the menu starts (or the
        // run's own, loading meanwhile).
        kjk_game::app_plugins::play::<crate::render_hub::Hub, _, _, _, _>(
            &mut app,
            kjk_game::app_plugins::Play {
                launch,
                menu,
                headless: options.headless,
            },
            kjk_game::app_plugins::PlayHub {
                near_cut: crate::near_cut::NearCutPlugin,
                blade_debug: crate::blade_debug::BladeDebugPlugin,
                made_view: crate::made_view::MadeViewPlugin,
                remote_view: crate::remote_view::RemoteViewPlugin,
            },
        );
    }
    if let Some(start) = screens {
        kjk_game::app_plugins::screens::<crate::render_hub::Hub, _>(
            &mut app,
            kjk_game::app_plugins::Screens {
                start,
                combat_modes: &combat_modes,
                black,
                non_blocking: menu && !options.headless && options.commands.is_empty(),
            },
            crate::menu_offers::MenuOffersPlugin,
        );
    }
    kjk_game::app_plugins::tools(&mut app, options.commands, options.headless);
    app.add_systems(
        Startup,
        (
            log_render_adapter,
            write_manifest,
            kjk_game::crash::refuse_software_adapter,
        )
            .chain(),
    );
    // The rendering systems in crates of their own, which the program
    // installed (`systems`), after every plugin and resource of the game.
    kjk_game::systems::add(&mut app);
    if let Some(plugins) = options.plugins {
        plugins(&mut app);
    }
    if menu {
        app.add_systems(Startup, kjk_game::crash::notice);
    }
    laps.lap("game plugins");
    kjk_game::launch_times::mark("app built");
    if player.0 {
        kjk_game::crash::start_watchdog(folder.clone());
    }
    let exit = app.run();
    kjk_game::crash::stop_watchdog();
    kjk_game::crash::mark(&folder, kjk_game::crash::ENDED);
    // A tool's window opens windowed and never tries the player's display
    // settings, so it cannot tell whether a display on trial works.
    if !options.headless && options.tool_window.is_none() && exit.is_success() {
        kjk_game::display::ended_well();
    }
    if let Ok(games) = games.join() {
        add_games(&folder.join("manifest.json"), games);
    }
    add_elapsed(&folder.join("manifest.json"), started.elapsed().as_secs());
    // The runner dropped the app, and with it the trace's writer, which
    // finished the file: the counters go in after.
    if perf_enabled() {
        kjk_game::perf::finish(&folder.join("trace.json"));
    }
    exit
}

/// The engine's crates that open a span per system, per schedule, per
/// render pass and per parallel query, every frame. Logged from warnings
/// up, those spans are never made: at Bevy's `info`, the log's layers took
/// a sixth of each frame recording them (2026-11-07: Harbinger 141 to 160
/// fps). A trace (`KJK_PERF=1`) keeps them: they are what it shows.
const SPANNING: [&str; 6] = [
    "bevy_ecs",
    "bevy_render",
    "bevy_core_pipeline",
    "bevy_pbr",
    "bevy_app",
    "rapier3d",
];

/// The log's filter: Bevy's, and the spanning crates' spans off unless a
/// trace or the long spans are wanted (`RUST_LOG` still overrides it all).
fn log_filter() -> String {
    let mut filter = bevy::log::DEFAULT_FILTER.trim_end_matches(',').to_string();
    if !perf_enabled() && !perf_is("long") {
        for target in SPANNING {
            filter.push_str(&format!(",{target}=warn"));
        }
    }
    filter
}

fn perf_enabled() -> bool {
    perf_is("1")
}

fn perf_is(wanted: &str) -> bool {
    std::env::var("KJK_PERF").is_ok_and(|value| value == wanted)
}

/// The run's log file, and with `KJK_PERF=1` a Chrome/Perfetto trace, or with
/// `KJK_PERF=long` the long spans, as extra layers beside the console output.
fn run_layers(app: &mut App) -> Option<BoxedLayer> {
    let folder = app.world().resource::<RunFolder>().0.clone();
    let mut layers: Vec<BoxedLayer> = Vec::new();
    match std::fs::File::create(folder.join("kjk.log")) {
        Ok(file) => layers.push(Box::new(
            tracing_subscriber::fmt::layer()
                .with_ansi(false)
                .with_writer(std::sync::Mutex::new(file)),
        )),
        Err(error) => eprintln!("cannot create kjk.log: {error}"),
    }
    if perf_enabled() {
        let (chrome, guard) = tracing_chrome::ChromeLayerBuilder::new()
            .file(folder.join("trace.json"))
            .include_args(true)
            .build();
        app.insert_resource(TraceGuard(std::sync::Mutex::new(guard)));
        kjk_game::perf::start();
        layers.push(Box::new(chrome));
    }
    if perf_is("long") {
        match crate::long_spans::LongSpans::create(&folder.join("long.tsv")) {
            Ok(spans) => layers.push(Box::new(spans)),
            Err(error) => eprintln!("cannot create long.tsv: {error}"),
        }
    }
    Some(Box::new(layers))
}

fn log_render_adapter(adapter: Res<RenderAdapterInfo>, mut facts: ResMut<DumpFacts>) {
    info!(
        backend = ?adapter.backend,
        adapter = %adapter.name,
        driver = %adapter.driver_info,
        "render adapter"
    );
    kjk_game::crash::set_adapter(&format!(
        "{} {:?} ({})",
        adapter.name, adapter.backend, adapter.driver_info
    ));
    facts.0.insert(
        "render_adapter".into(),
        serde_json::json!({
            "backend": format!("{:?}", adapter.backend),
            "name": adapter.name,
            "driver": adapter.driver_info,
        }),
    );
}

fn write_manifest(manifest: Res<Manifest>, folder: Res<RunFolder>, facts: Res<DumpFacts>) {
    let mut manifest = manifest.0.clone();
    manifest["render_adapter"] = facts.0["render_adapter"].clone();
    let path = folder.0.join("manifest.json");
    let text = serde_json::to_string_pretty(&manifest).expect("json values serialize");
    if let Err(error) = std::fs::write(&path, text) {
        error!("cannot write {}: {error}", path.display());
    }
}
