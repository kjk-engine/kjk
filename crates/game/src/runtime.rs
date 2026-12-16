//! The running game: a window, or a headless run that renders into an image.
//! Either way a run gets its own folder under `kjk-artifacts/runs/` with a
//! log, a manifest and whatever its commands produce. A player's build (no
//! `probes`) keeps its runs in the user's own folder instead, the last
//! [`KEPT_RUNS`] of them: the logs a bug report wants, and nothing written
//! where the program was started from.

use std::path::PathBuf;
use std::time::Duration;

use crate::display::game_window;
use crate::render_options::parse_vulkan_extra_exts;
use crate::run_files::create_run_folder;
use crate::scene::{FrameSize, Headless, SceneContent};
use crate::screens::{add_games, back_saves_up, screen_assets, take_or_start_screens};
use crate::spawn::ScenePlugin;
use crate::viewer::LoadedScene;
use bevy::app::ScheduleRunnerPlugin;
use bevy::log::{BoxedLayer, LogPlugin, tracing_subscriber};
use bevy::prelude::*;
use bevy::render::renderer::RenderAdapterInfo;
use bevy::window::{ExitCondition, WindowMode};
use bevy::winit::WinitPlugin;
use console::{CaptureTarget, Command, ConsolePlugin, DumpFacts, RunFolder};

/// Installs the program's rendering systems in crates of their own
/// (`systems::SystemCrate`), with the game's own area builders (the rain's
/// map, its runoff, the fitted lights and the fog's beam maps). A program
/// calls it once, before it loads its first area. A test or a tool that
/// has no systems passes none.
///
/// Panics, naming the system, when the systems clash with the game or with
/// each other, or when a second call gives other systems
/// (`systems::install`).
pub fn install(systems: &'static [crate::systems::SystemCrate]) {
    let shaders: Vec<&str> = crate::shader_checks::SHADERS
        .iter()
        .map(|(file, _)| *file)
        .collect();
    crate::systems::install(
        systems,
        &crate::systems::GameNames {
            builders: &[
                crate::rain::AREA_BUILDER,
                crate::rain_runoff::AREA_BUILDER,
                crate::fitted_lights::AREA_BUILDER,
                crate::fog_beams::AREA_BUILDER,
            ],
            attributes: &crate::warmup::ATTRIBUTES,
            shaders: &shaders,
        },
    );
}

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
    pub profile: Option<(PathBuf, std::sync::Arc<crate::profile::LoadedProfile>)>,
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
    Sim(Box<crate::sim_host::SimSetup>),
    /// A player on a stage, loading behind the window's loading screen
    /// (`kjk play`, `host`, `join`: `session_flow::launch`).
    Launch(crate::session_flow::Launch),
    /// The first-run setup (`setup`): the games found or chosen, then
    /// imported; `start`: the import at once.
    Setup {
        start: bool,
    },
    /// A story of the UI catalogue on a virtual screen (`kjk gui
    /// catalogue`).
    Catalogue(Box<crate::catalogue_view::Start>),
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
    #[cfg(all(feature = "dlss", any(windows, target_os = "linux")))]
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
    #[cfg(not(all(feature = "dlss", any(windows, target_os = "linux"))))]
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
    crate::crash::install_hook(folder.clone(), crate::crash::facts());
    let player = crate::crash::PlayerRun::of(
        options.headless,
        &options.script,
        options.tool_window.is_some(),
    );
    let mut backup = None;
    if player.0 {
        crate::crash::mark(&folder, crate::crash::PLAYER);
        backup = back_saves_up().err().map(crate::crash::BackupFailed);
    }

    let games = std::thread::spawn(options.games);
    let mut app = App::new();
    if let Some(backup) = backup {
        app.insert_resource(backup);
    }
    let combat_modes = options.combat_modes.clone();
    // Read before the plugins are added: the rain's material plugins are
    // added only when the profile has a look file with rain.
    let rain = crate::atmosphere::rain_materials_wanted(
        options.profile.as_ref().map(|(_, loaded)| &**loaded),
        match &options.scene {
            Scene::Loaded(scene) => Some(&**scene),
            _ => None,
        },
        options.tool_window.is_some(),
    );
    app.insert_resource(crate::atmosphere::RainInProfile(rain));
    app.insert_resource(RunFolder(folder.clone()))
        .insert_resource(crate::session_flow::RunContext {
            profile: options.profile,
            bake: options.bake,
            combat_modes: options.combat_modes,
        })
        .insert_resource(player)
        .insert_resource(Manifest(serde_json::json!({
            "run": folder.file_name().map(|name| name.to_string_lossy().into_owned()),
            "git": crate::build_stamp().git_sha,
            "profile": if cfg!(debug_assertions) { "debug" } else { "release" },
            "headless": options.headless,
            "script": options.script,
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
        Scene::Setup { start } => Some(crate::setup::SetupPlugin { start: *start }),
        _ => None,
    };
    let catalogue = match &options.scene {
        Scene::Catalogue(start) => Some(crate::catalogue_view::CataloguePlugin::<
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
            app.insert_resource(SceneContent(scene));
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
    // card that has none (`ray_structures`).
    let render = bevy::render::RenderPlugin {
        render_creation: match crate::render_options::asked() {
            Some(false) => bevy::render::settings::WgpuSettings {
                disabled_features: Some(crate::render_options::RAY_FEATURES),
                ..default()
            }
            .into(),
            _ => default(),
        },
        ..default()
    };
    let mut laps = crate::launch_times::Laps::new("app");
    // NVIDIA's runtime wants the project's id before the render device is
    // made (Bevy's DLSS panics without it).
    #[cfg(dlss)]
    app.insert_resource(crate::temporal::dlss_project_id());
    configure_vulkan_extra_exts(&mut app);
    // Bevy caps `async_compute` at 4 threads by default, throttling parallel
    // shader & Vulkan pipeline compilation on multi-core CPUs while `compute`
    // threads sit idle (our schedules run single-threaded via `ExecutorsPlugin`).
    let async_threads = std::thread::available_parallelism()
        .map_or(4, |cores| cores.get().saturating_sub(2).clamp(2, 12));
    let task_pools = bevy::app::TaskPoolPlugin {
        task_pool_options: bevy::app::TaskPoolOptions {
            async_compute: bevy::app::TaskPoolThreadAssignmentPolicy {
                min_threads: 2,
                max_threads: async_threads,
                percent: 0.75,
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
    #[cfg(dlss)]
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
            if crate::display::uncapped() {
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
                mode: crate::display::opening_mode(),
                ..game_window()
            },
        };
        app.add_plugins(base_plugins.set(WindowPlugin {
            primary_window: Some(window),
            close_when_requested: !options.asks_before_closing,
            ..default()
        }))
        .add_plugins(crate::window_icon::WindowIconPlugin)
        .insert_resource(CaptureTarget::PrimaryWindow);
    }
    // Load the persistent wgpu pipeline cache before FSR and scene plugins so
    // both Bevy's `PipelineCache` and FSR's worker share it.
    app.add_plugins(crate::pipeline_disk_cache::PipelineDiskCachePlugin);
    #[cfg(dlss)]
    app.add_plugins((
        bevy::anti_alias::fxaa::FxaaPlugin,
        bevy::anti_alias::smaa::SmaaPlugin,
        bevy::anti_alias::taa::TemporalAntiAliasPlugin,
        bevy::anti_alias::contrast_adaptive_sharpening::CasPlugin,
        crate::dlss_pass::KjkDlssPlugin,
    ));
    #[cfg(feature = "fsr")]
    app.add_plugins(crate::fsr_pass::FsrPlugin);
    app.add_plugins(crate::frame_gen::FrameGenPlugin);
    app.add_plugins(crate::pass_times::PassTimesPlugin);
    laps.lap("engine (window, render device)");
    // After Bevy's render plugin, which makes the render device that loads
    // ReShade's Vulkan layer.
    app.add_plugins(crate::reshade::ReshadePlugin {
        window: !options.headless,
    });
    app.add_plugins((
        ScenePlugin,
        crate::executors::ExecutorsPlugin,
        crate::extract_gates::ExtractGatesPlugin,
    ));
    if thunder {
        // Its mixer first, so the plugin opens no menu one.
        crate::sound::install(app.world_mut(), crate::sound::Bank::default());
        app.add_plugins(crate::sound::SoundPlugin)
            .insert_resource(crate::sound::SceneClock);
    }
    if let Some(setup) = setup {
        app.add_plugins(setup);
    }
    if let Some(catalogue) = catalogue {
        app.add_plugins((crate::sound::SoundPlugin, catalogue));
    }
    if let Some(setup) = sim {
        app.add_plugins((
            crate::sim_host::SimHostPlugin::new(*setup),
            crate::sim_view::SimViewPlugin,
        ));
    }
    // The menu and the loading screen fill the window's height; the sides
    // stay black.
    let black = menu || launch.is_some();
    // The menu's game in a window is the one friends join and are joined
    // from; a headless or scripted run never shows the player in Steam.
    #[cfg(feature = "steam")]
    if menu && !options.headless && options.script.is_empty() {
        app.add_plugins(crate::steam_join::SteamJoinPlugin);
    }
    if black {
        // The play waits, dormant, for a session the menu starts (or the
        // run's own, loading meanwhile).
        let flow = launch.map_or_else(
            crate::session_flow::SessionFlowPlugin::default,
            crate::session_flow::SessionFlowPlugin::launching,
        );
        app.add_plugins((
            crate::sim_host::SimHostPlugin::dormant(),
            (
                crate::play_view::PlayViewPlugin::<crate::render_hub::Hub>::default(),
                crate::near_cut::NearCutPlugin,
            ),
            (
                crate::combat_fx::CombatFxPlugin,
                crate::ambient_fx::AmbientFxPlugin,
            ),
            crate::sound::SoundPlugin,
            (
                crate::blade_fx::BladeFxPlugin,
                crate::landing_fx::LandingFxPlugin,
            ),
            crate::body_marks::BodyMarksPlugin,
            crate::shot_fx::ShotFxPlugin,
            (crate::power_fx::PowerFxPlugin, crate::blasts::BlastsPlugin),
            crate::force_view::ForceViewPlugin,
            crate::lifecycle_view::LifecycleViewPlugin::<crate::render_hub::Hub>::default(),
            (
                crate::fade_view::FadeViewPlugin::<crate::material::OdysseyMaterial>::default(),
                crate::going_view::GoingViewPlugin::<crate::material::OdysseyMaterial>::default(),
                crate::camera_tune::BodyFadePlugin::<crate::material::OdysseyMaterial>::default(),
                crate::holo_view::HoloViewPlugin,
                crate::stealth_view::StealthViewPlugin,
                crate::severing::SeveringPlugin,
                crate::script_glow_view::ScriptGlowViewPlugin,
                crate::made_view::MadeViewPlugin,
            ),
            crate::video_effect::VideoEffectPlugin,
            crate::hud::HudPlugin::<crate::material::OdysseyMaterial>::default(),
            flow,
            (
                crate::ambience::AmbiencePlugin,
                crate::minigame_view::MinigameViewPlugin::<crate::render_hub::Hub>::default(),
                crate::script_fx::ScriptFxPlugin::<crate::render_hub::Hub>::default(),
                crate::blaster_view::BlasterViewPlugin::<crate::render_hub::Hub>::default(),
                crate::grenade_view::GrenadeViewPlugin::<crate::render_hub::Hub>::default(),
                crate::remote_view::RemoteViewPlugin,
                // KOTOR's own opening logo movies (`leclogo`, `biologo`,
                // `legal`) are skipped at startup; `SplashPlugin` plays kjk's
                // own Möbius splash screen instead.
                crate::movie_view::MovieViewPlugin::<crate::material::OdysseyMaterial>::new(
                    false,
                    crate::movie_view::played(options.headless),
                ),
                crate::splash::SplashPlugin {
                    enabled: menu
                        && !options.headless
                        && !crate::session_flow::skips_logos()
                        && !crate::splash::skipped(),
                },
            ),
        ))
        .init_resource::<crate::bolt_hits::BoltHits>();
    }
    if let Some(start) = screens {
        if !combat_modes.is_empty()
            && !app
                .world()
                .contains_resource::<crate::settings::ActiveModInputs>()
        {
            let initial_tsl = app
                .world()
                .get_resource::<crate::session_flow::RunContext>()
                .and_then(|ctx| ctx.profile.as_ref().map(|(_, loaded)| loaded.profile.game))
                .or_else(crate::menu_figure::newest_campaign)
                == Some(vfs::Game::Kotor2);
            let mut mod_inputs = session::mod_hooks::ModInputs::default();
            mod_inputs.merge_combat_modes(&combat_modes, initial_tsl);
            app.insert_resource(crate::settings::ActiveModInputs(mod_inputs));
        }
        app.add_plugins((
            crate::settings::SettingsPlugin,
            (
                crate::display::DisplayPlugin,
                crate::menu_offers::MenuOffersPlugin,
            ),
            crate::loot::LootPlugin,
            (
                crate::lock_view::LockViewPlugin,
                crate::ui_sounds::UiSoundsPlugin,
            ),
            crate::use_view::UseViewPlugin,
            (
                crate::target_view::TargetViewPlugin,
                crate::target_glow::TargetGlowPlugin,
                crate::stim_fx::StimFxPlugin,
            ),
            (
                crate::bark_view::BarkViewPlugin,
                crate::arena::ArenaPlugin,
                crate::console_view::ConsoleViewPlugin,
                crate::floaty_view::FloatyViewPlugin,
                crate::message_log::MessageLogPlugin,
            ),
            crate::party_calls::PartyCallsPlugin,
            (
                crate::leader_view::LeaderViewPlugin,
                crate::holster_view::HolsterViewPlugin,
                crate::weapon_set_view::WeaponSetViewPlugin,
                crate::form_view::FormViewPlugin,
            ),
            crate::merchant::MerchantPlugin,
            crate::pazaak_view::PazaakViewPlugin,
            crate::terminal::TerminalPlugin,
            crate::character::CharacterPlugin,
            crate::script_screens::ScriptScreensPlugin,
            (
                crate::save_view::SaveViewPlugin,
                crate::save_shot::SaveShotPlugin,
                crate::report::ReportPlugin,
                crate::photo_mode::PhotoModePlugin,
            ),
        ));
        app.add_plugins((
            crate::view_mods::ViewModPlugin,
            crate::combat_modes::CombatModesPlugin,
        ));
        if black {
            app.insert_resource(ClearColor(Color::BLACK));
        }
        let non_blocking_screens = menu && !options.headless && options.commands.is_empty();
        if non_blocking_screens {
            let pending =
                crate::launch_times::timed("app/game plugins/game screens", take_or_start_screens);
            let plugin = match pending {
                Ok(ready) => crate::ui_view::UiViewPlugin::<crate::render_hub::Hub>::new(
                    ready
                        .inspect_err(|error| warn!("the game's screens: {error}"))
                        .ok(),
                    start,
                ),
                Err(handle) => {
                    crate::ui_view::UiViewPlugin::<crate::render_hub::Hub>::pending(handle, start)
                }
            };
            app.add_plugins(plugin);
        } else {
            let assets = crate::launch_times::timed("app/game plugins/game screens", screen_assets)
                .inspect_err(|error| warn!("the game's screens: {error}"))
                .ok();
            app.add_plugins(crate::ui_view::UiViewPlugin::<crate::render_hub::Hub>::new(
                assets, start,
            ));
        }
    }
    app.insert_resource(crate::console_view::Scripted(!options.commands.is_empty()));
    let exit_when_done = options.headless && !options.commands.is_empty();
    app.add_plugins((
        ConsolePlugin {
            commands: options.commands,
            exit_when_done,
        },
        crate::launch_times::LaunchTimesPlugin,
        crate::crash::DeviceLostPlugin,
        crate::render_facts::RenderFactsPlugin,
        crate::perf_server::PerfServerPlugin,
        crate::frames_in_flight::FramesInFlightPlugin {
            headless: options.headless,
        },
        crate::picture::PicturePlugin,
    ))
    .add_systems(
        Startup,
        (
            log_render_adapter,
            write_manifest,
            crate::crash::refuse_software_adapter,
        )
            .chain(),
    );
    // The rendering systems in crates of their own, which the program
    // installed (`systems`), after every plugin and resource of the game.
    crate::systems::add(&mut app);
    if let Some(plugins) = options.plugins {
        plugins(&mut app);
    }
    if menu {
        app.add_systems(Startup, crate::crash::notice);
    }
    laps.lap("game plugins");
    crate::launch_times::mark("app built");
    if player.0 {
        crate::crash::start_watchdog(folder.clone());
    }
    let exit = app.run();
    crate::crash::stop_watchdog();
    crate::crash::mark(&folder, crate::crash::ENDED);
    // A tool's window opens windowed and never tries the player's display
    // settings, so it cannot tell whether a display on trial works.
    if !options.headless && options.tool_window.is_none() && exit.is_success() {
        crate::display::ended_well();
    }
    if let Ok(games) = games.join() {
        add_games(&folder.join("manifest.json"), games);
    }
    // The runner dropped the app, and with it the trace's writer, which
    // finished the file: the counters go in after.
    if perf_enabled() {
        crate::perf::finish(&folder.join("trace.json"));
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
/// trace is wanted (`RUST_LOG` still overrides it all).
fn log_filter() -> String {
    let mut filter = bevy::log::DEFAULT_FILTER.trim_end_matches(',').to_string();
    if !perf_enabled() {
        for target in SPANNING {
            filter.push_str(&format!(",{target}=warn"));
        }
    }
    filter
}

fn perf_enabled() -> bool {
    std::env::var("KJK_PERF").is_ok_and(|value| value == "1")
}

/// The run's log file, and with `KJK_PERF=1` a Chrome/Perfetto trace, as
/// extra layers beside the console output.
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
        crate::perf::start();
        layers.push(Box::new(chrome));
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
    crate::crash::set_adapter(&format!(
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
